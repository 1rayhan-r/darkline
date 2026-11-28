//! GPU page drawing (cargo feature `gpu`; on unless `READER_GPU=0`).
//!
//! The GPU pipelines build on a worker from the first frame, through a pipeline cache saved in the
//! cache folder (milliseconds when it's valid). If they're ready within `FIRST_WAIT` pages draw
//! on the GPU from that frame; otherwise (first run, an update, an evicted shader cache) CPU tiles
//! draw until they are, then pages switch to the GPU once and the cache is saved.
//!
//! Pages with a display list are encoded once (`reader-render-gpu`) on background threads and
//! drawn by the GPU inside Rune's frame, at whatever size they are shown: a pinch redraws them
//! sharp every frame instead of scaling tiles. Pages the core can't record (soft masks,
//! pattern stencils) keep the CPU tiles, as does everything when the GPU path fails.

pub use imp::*;

#[cfg(feature = "gpu")]
mod imp {
    use crate::app::App;
    use crate::brand;
    use reader_core::display::ListOptions;
    use reader_core::{Document, TileKey};
    use reader_render_gpu::{Clip, Gpu, PageScene, Placement, Presenter, Renderer, target_texture, wgpu};
    use rune::{El, Waker};
    use std::collections::{HashMap, HashSet};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Condvar, Mutex};
    use reader_core::display::vello_cpu::kurbo::Affine;
    use reader_core::display::vello_cpu::peniko::Color;

    /// Effect slot tags: `MARK | page`.
    const MARK: u32 = 0x7000_0000;
    /// Scenes record at most at this scale: vectors stay sharp past it, images stop gaining
    /// detail (and a page past 65 k pixels can't be recorded).
    const MAX_SCALE: f32 = 8.0;
    /// Scenes kept, most recently wanted first.
    const KEEP: usize = 24;
    const WORKERS: usize = 2;

    /// The GPU path failed (no adapter, shaders that don't build): pages fall back to tiles.
    static FAILED: AtomicBool = AtomicBool::new(false);

    pub fn enabled() -> bool {
        std::env::var(brand::env_var("GPU")).map_or(true, |v| v != "0")
    }

    /// The saved pipeline cache.
    fn cache_file() -> Option<std::path::PathBuf> {
        Some(crate::app::app_dirs()?.cache().join("gpu-pipelines.bin"))
    }

    /// How long the first frame waits for the pipelines (from a valid cache they take 7-8 ms).
    const FIRST_WAIT: std::time::Duration = std::time::Duration::from_millis(50);

    /// The scale a page's scene records at for render scale `rs` (also used to record ahead).
    pub fn scene_scale(rs: f32) -> f32 {
        TileKey::quantize(rs.min(MAX_SCALE)) as f32 / 256.0
    }

    /// Build the scenes of `pages` ahead (at boot, before the window) and hand them to the UI's
    /// scenes, so the first view already has their GPU slots.
    pub fn prerecord(doc: &Document, pages: std::ops::Range<usize>, rs: f32) {
        let (doc, scale) = (doc.clone(), scene_scale(rs));
        let _ = std::thread::Builder::new().name("gpu-prerecord".into()).spawn(move || {
            reader_core::memtag::set(reader_core::memtag::Tag::Record);
            for page in pages {
                let size = doc.page_size(page).map(|s| (s.w, s.h)).unwrap_or((1.0, 1.0));
                if let Some(list) = doc.display_list(page, scale, ListOptions::default()) {
                    deliver(doc.id(), page, scale, Arc::new(PageScene::from_list(&list, page, size)));
                }
            }
        });
    }

    /// Scenes built before the UI's `Scenes` existed, and the store once it does.
    struct Early {
        /// (document, page, scale, scene) built before the store existed.
        scenes: Vec<(u64, usize, f32, Arc<PageScene>)>,
        store: Option<std::sync::Weak<(Mutex<State>, Condvar)>>,
        landed: Option<Arc<AtomicBool>>,
    }

    static EARLY: Mutex<Early> = Mutex::new(Early { scenes: Vec::new(), store: None, landed: None });

    fn deliver(doc: u64, page: usize, scale: f32, scene: Arc<PageScene>) {
        let mut early = EARLY.lock().unwrap();
        match early.store.as_ref().and_then(|w| w.upgrade()) {
            Some(shared) => {
                let waker = {
                    let mut st = shared.0.lock().unwrap();
                    let e = st.map.entry((doc, page)).or_default();
                    if e.scene.is_none() {
                        e.scene = Some(scene);
                        e.wanted = scale;
                    }
                    st.waker.clone()
                };
                if let Some(l) = &early.landed {
                    l.store(true, Ordering::Release);
                }
                if let Some(w) = waker {
                    w();
                }
            }
            None => early.scenes.push((doc, page, scale, scene)),
        }
    }

    /// Whether pages draw on the GPU yet.
    const UNDECIDED: u8 = 0;
    const CPU_FOR_NOW: u8 = 1;
    const READY: u8 = 2;

    #[derive(Clone, Default)]
    struct Entry {
        scene: Option<Arc<PageScene>>,
        /// The scale asked for last (built or not).
        wanted: f32,
        /// The page has no list: the CPU draws it.
        cpu_only: bool,
        tick: u64,
        /// The page changed (an edit) since `scene` was built: it's still drawn, so the page never
        /// goes blank, until the rebuilt scene replaces it.
        stale: bool,
    }

    struct Job {
        doc: Document,
        page: usize,
        scale: f32,
    }

    #[derive(Default)]
    struct State {
        map: HashMap<(u64, usize), Entry>,
        queue: Vec<Job>,
        /// Being built now: (doc, page, scale).
        building: HashSet<(u64, usize, u32)>,
        tick: u64,
        waker: Option<Waker>,
        /// Documents the GPU failed on (a frame that didn't finish, a render error): CPU tiles.
        failed: HashSet<u64>,
    }

    /// Page scenes for the GPU, built on background threads.
    pub struct Scenes {
        shared: Arc<(Mutex<State>, Condvar)>,
        landed: Arc<AtomicBool>,
        trace: bool,
        /// `UNDECIDED` until the first frame (no CPU tiles yet, previews only), then `READY`, or
        /// `CPU_FOR_NOW` while the pipelines still compile.
        ready: std::sync::atomic::AtomicU8,
    }

    impl Scenes {
        /// `None` unless the GPU path is switched on.
        pub fn new(trace: bool) -> Option<Self> {
            if !enabled() {
                return None;
            }
            let shared: Arc<(Mutex<State>, Condvar)> = Default::default();
            let landed = Arc::new(AtomicBool::new(false));
            for n in 0..WORKERS {
                let (shared, landed) = (shared.clone(), landed.clone());
                std::thread::Builder::new()
                    .name(format!("gpu-scenes-{n}"))
                    .spawn(move || worker(shared, landed, trace))
                    .expect("spawn gpu scene worker");
            }
            {
                // Take the scenes boot built, and receive the rest as they finish.
                let mut early = EARLY.lock().unwrap();
                let mut st = shared.0.lock().unwrap();
                for (doc, page, scale, scene) in early.scenes.drain(..) {
                    st.map.insert((doc, page), Entry { scene: Some(scene), wanted: scale, ..Default::default() });
                }
                early.store = Some(Arc::downgrade(&shared));
                early.landed = Some(landed.clone());
            }
            Some(Self { shared, landed, trace, ready: std::sync::atomic::AtomicU8::new(UNDECIDED) })
        }

        fn set_ready(&self, state: u8) {
            self.ready.store(state, Ordering::Release);
            self.landed.store(true, Ordering::Release);
            if let Some(w) = self.shared.0.lock().unwrap().waker.clone() {
                w();
            }
        }

        pub fn set_waker(&self, w: Waker) {
            self.shared.0.lock().unwrap().waker = Some(w);
        }

        /// A scene landed since the last call.
        pub fn take_landed(&self) -> bool {
            self.landed.swap(false, Ordering::AcqRel)
        }

        /// Ask for `pages` of `doc` at render scale `scale`, in priority order; replaces what
        /// was queued. Pages keep their current scene until the new one lands.
        pub fn want(&self, doc: &Document, pages: impl IntoIterator<Item = usize>, scale: f32) {
            self.want_in(doc, pages, scale, true);
        }

        /// `want`, after what's queued: the other pane of a split. Pages the last `want` asked
        /// for stay at its scale.
        pub fn want_more(&self, doc: &Document, pages: impl IntoIterator<Item = usize>, scale: f32) {
            self.want_in(doc, pages, scale, false);
        }

        fn want_in(&self, doc: &Document, pages: impl IntoIterator<Item = usize>, scale: f32, fresh: bool) {
            let scale = scene_scale(scale);
            let (lock, cv) = &*self.shared;
            let mut st = lock.lock().unwrap();
            if fresh {
                st.tick += 1;
            }
            let tick = st.tick;
            let id = doc.id();
            let mut queue = Vec::new();
            for page in pages {
                let building = st.building.contains(&(id, page, scale.to_bits()));
                let e = st.map.entry((id, page)).or_default();
                // A page the focused pane wants too keeps its scale: both panes draw that scene,
                // rather than each pane's want rebuilding it at its own.
                if !fresh && e.tick == tick {
                    continue;
                }
                e.tick = tick;
                if e.cpu_only || building || (!e.stale && e.wanted == scale && e.scene.as_ref().is_some_and(|s| s.scale() == scale)) {
                    continue;
                }
                e.wanted = scale;
                queue.push(Job { doc: doc.clone(), page, scale });
            }
            if fresh {
                st.queue = queue;
            } else {
                st.queue.extend(queue);
            }
            // Forget the least recently wanted pages past the limit.
            if st.map.len() > KEEP {
                let mut ticks: Vec<((u64, usize), u64)> = st.map.iter().map(|(k, e)| (*k, e.tick)).collect();
                ticks.sort_by_key(|(_, t)| std::cmp::Reverse(*t));
                for (k, _) in ticks.into_iter().skip(KEEP) {
                    st.map.remove(&k);
                }
            }
            if self.trace && !st.queue.is_empty() {
                eprintln!("trace: gpu: want {} page scene(s) at {scale}", st.queue.len());
            }
            cv.notify_all();
        }

        /// The page's scene, when the GPU draws it. Before the first frame decides (`UNDECIDED`)
        /// pages already get their slot, so that frame can draw them once its pipelines are in.
        /// The tab's document changed (an edit, or the file reopened after a save): pages `pairs`
        /// (old page, new page) kept their content, so their scenes move to the new document and
        /// aren't built again; pages `redrawn` changed in place and keep drawing their old scene
        /// until the rebuilt one lands, swapped in one frame. The old document keeps its scenes
        /// (an undo comes back to it), until the least recently wanted go past `KEEP`.
        pub fn replace_doc(&self, old: u64, new: u64, pairs: &[(usize, usize)], redrawn: &HashSet<usize>) {
            let (lock, cv) = &*self.shared;
            let mut st = lock.lock().unwrap();
            let olds: HashMap<usize, Entry> = st.map.iter().filter(|((d, _), _)| *d == old).map(|((_, p), e)| (*p, e.clone())).collect();
            for &(p, j) in pairs {
                if let Some(e) = olds.get(&p) {
                    st.map.insert((new, j), e.clone());
                }
            }
            for &j in redrawn {
                match olds.get(&j) {
                    // A page the CPU draws (no display list) stays the CPU's: its old tiles stay up
                    // until the new ones land, as with the GPU off.
                    Some(e) if e.cpu_only => {
                        st.map.entry((new, j)).or_insert(Entry { scene: None, ..e.clone() });
                    }
                    Some(e) if e.scene.is_some() => {
                        st.map.entry((new, j)).or_insert(Entry { stale: true, ..e.clone() });
                    }
                    _ => {}
                }
            }
            st.queue.retain(|j| j.doc.id() != old);
            if st.failed.remove(&old) {
                st.failed.insert(new);
            }
            drop(st);
            cv.notify_all();
        }

        /// Drop a closed document's scenes and queued builds, and wake the builders to let go of
        /// its render caches.
        pub fn forget(&self, doc: u64) {
            let (lock, cv) = &*self.shared;
            let mut st = lock.lock().unwrap();
            st.map.retain(|(d, _), _| *d != doc);
            st.queue.retain(|j| j.doc.id() != doc);
            drop(st);
            cv.notify_all();
        }

        pub fn get(&self, doc: u64, page: usize) -> Option<Arc<PageScene>> {
            if FAILED.load(Ordering::Relaxed) || self.ready.load(Ordering::Acquire) == CPU_FOR_NOW {
                return None;
            }
            let st = self.shared.0.lock().unwrap();
            if st.failed.contains(&doc) {
                return None;
            }
            st.map.get(&(doc, page)).and_then(|e| e.scene.clone())
        }

        /// Whether the GPU draws this page (or will once its scene lands): the CPU skips its
        /// sharp tiles.
        pub fn draws(&self, doc: u64, page: usize) -> bool {
            if FAILED.load(Ordering::Relaxed) || self.ready.load(Ordering::Acquire) == CPU_FOR_NOW {
                return false;
            }
            let st = self.shared.0.lock().unwrap();
            !st.failed.contains(&doc) && !st.map.get(&(doc, page)).is_some_and(|e| e.cpu_only)
        }

        /// The GPU failed drawing `docs`: they draw with CPU tiles from now on.
        pub fn fail(&self, docs: &[u64], why: &str) {
            let waker = {
                let mut st = self.shared.0.lock().unwrap();
                st.failed.extend(docs.iter().copied());
                st.waker.clone()
            };
            tracing::warn!("GPU pages failed ({why}); drawing {} document(s) with the CPU", docs.len());
            self.landed.store(true, Ordering::Release);
            if let Some(w) = waker {
                w();
            }
        }

        pub fn has(&self, doc: u64, page: usize) -> bool {
            self.get(doc, page).is_some()
        }

        /// Whether the GPU draws this page from the document as it is now: false while it's still
        /// the scene from before an edit (or none yet), until the rebuilt one lands; none when the
        /// CPU draws it.
        pub fn current(&self, doc: u64, page: usize) -> Option<bool> {
            if FAILED.load(Ordering::Relaxed) || self.ready.load(Ordering::Acquire) == CPU_FOR_NOW {
                return None;
            }
            let st = self.shared.0.lock().unwrap();
            if st.failed.contains(&doc) {
                return None;
            }
            match st.map.get(&(doc, page)) {
                Some(e) if e.cpu_only => None,
                Some(e) => Some(!e.stale && e.scene.is_some()),
                None => Some(false),
            }
        }

        /// Block until nothing is queued or building (headless snapshots), at most `timeout`.
        pub fn wait_idle(&self, timeout: std::time::Duration) {
            let t = std::time::Instant::now();
            while t.elapsed() < timeout {
                let st = self.shared.0.lock().unwrap();
                if st.queue.is_empty() && st.building.is_empty() {
                    return;
                }
                drop(st);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
    }

    fn worker(shared: Arc<(Mutex<State>, Condvar)>, landed: Arc<AtomicBool>, trace: bool) {
        reader_core::memtag::set(reader_core::memtag::Tag::Scene);
        let (lock, cv) = &*shared;
        loop {
            let job = {
                let mut st = lock.lock().unwrap();
                loop {
                    if !st.queue.is_empty() {
                        let job = st.queue.remove(0);
                        st.building.insert((job.doc.id(), job.page, job.scale.to_bits()));
                        break job;
                    }
                    // Idle: let go of closed documents' render caches (`forget` wakes us).
                    drop(st);
                    reader_core::trim_thread_caches();
                    st = lock.lock().unwrap();
                    if !st.queue.is_empty() {
                        continue;
                    }
                    st = cv.wait(st).unwrap();
                }
            };
            let id = job.doc.id();
            let key = (id, job.page, job.scale.to_bits());
            let t = std::time::Instant::now();
            let size = job.doc.page_size(job.page).map(|s| (s.w, s.h)).unwrap_or((1.0, 1.0));
            let list = job.doc.display_list(job.page, job.scale, ListOptions::default());
            let scene = list.as_ref().map(|l| Arc::new(PageScene::from_list(l, job.page, size)));
            if trace {
                eprintln!(
                    "trace: gpu: page {} scene at {} in {:.1} ms{}",
                    job.page + 1,
                    job.scale,
                    t.elapsed().as_secs_f64() * 1e3,
                    if scene.is_none() { " (no display list: CPU tiles)" } else { "" }
                );
            }
            let waker = {
                let mut st = lock.lock().unwrap();
                st.building.remove(&key);
                if let Some(e) = st.map.get_mut(&(id, job.page)) {
                    match scene {
                        Some(s) => e.scene = Some(s),
                        // A changed page the GPU can't draw any more: CPU tiles, not its old scene.
                        None if e.stale => (e.cpu_only, e.scene) = (true, None),
                        None => e.cpu_only = true,
                    }
                    e.stale = false;
                }
                st.waker.clone()
            };
            landed.store(true, Ordering::Release);
            if let Some(w) = waker {
                w();
            }
        }
    }

    /// The slot a page's GPU drawing goes in; size it like the page.
    pub fn effect(doc: u64, page: usize) -> El {
        rune::effect(MARK | page as u32).effect_data([doc as f32, page as f32, 0.0, 0.0])
    }

    struct Engine {
        gpu: Gpu,
        renderer: Renderer,
        presenter: Presenter,
        target: Option<(wgpu::Texture, wgpu::TextureView)>,
        /// What the target shows: scene and device rect per page.
        drawn: Vec<(usize, [f32; 4])>,
        /// The last render hasn't reported whether it fit.
        unchecked: bool,
    }

    /// Draws the GPU pages into Rune's frame at their effect slots.
    #[derive(Default)]
    pub struct Compositor {
        key: Option<rune::compose::DeviceKey>,
        eng: Option<Engine>,
        trace: bool,
        /// Devices lost so far; after the second the GPU path is off.
        losses: u32,
        /// The renderer building on a worker.
        pending: Option<Compiling>,
    }

    /// The renderer and presenter a background thread is compiling.
    type Compiling = std::sync::mpsc::Receiver<reader_core::Result<(Renderer, Presenter)>>;

    /// The pipeline build started on Rune's prewarmed device before the first frame, with the key
    /// of that device.
    static PREWARMED: Mutex<Option<(rune::compose::DeviceKey, Compiling)>> = Mutex::new(None);

    /// Start the pipeline build as soon as Rune's prewarmed device exists (`rune::prewarm_gpu_with`,
    /// ~14 ms after start on macOS), so the first frame finds it done.
    pub fn prewarm(handle: rune::compose::GpuHandle) {
        let trace = std::env::var_os(brand::env_var("TRACE")).is_some();
        let key = handle.key();
        if trace {
            eprintln!("trace: {:>7.1} ms gpu: pipeline build starts on the prewarmed device {key:?}", crate::app::process_ms());
        }
        *PREWARMED.lock().unwrap() = Some((key, build(handle, trace)));
    }

    pub fn compositor(trace: bool) -> Compositor {
        Compositor { trace, ..Default::default() }
    }

    /// Build the renderer on a worker through Rune's device handle and the saved pipeline cache;
    /// save the cache again when it didn't hold the pipelines.
    fn build(handle: rune::compose::GpuHandle, trace: bool) -> Compiling {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("gpu-pipelines".into())
            .spawn(move || {
                let file = cache_file();
                let bytes = file.as_ref().and_then(|f| std::fs::read(f).ok());
                let t = std::time::Instant::now();
                let Some((built, cache)) = handle.with(|device, _| {
                    let cache = reader_render_gpu::pipeline_cache(device, bytes.as_deref());
                    (Renderer::with_cache(device, cache.clone()).map(|r| (r, Presenter::new(device))), cache)
                }) else {
                    return;
                };
                let ms = t.elapsed().as_secs_f64() * 1e3;
                let ok = built.is_ok();
                if trace {
                    eprintln!("trace: {:>7.1} ms gpu: pipelines built in {ms:.0} ms ({} cache)", crate::app::process_ms(), if bytes.is_some() { "saved" } else { "no" });
                }
                let _ = tx.send(built);
                // A cache that didn't hold them (none, stale, foreign): save what was compiled.
                if ok
                    && (bytes.is_none() || ms > 50.0)
                    && let (Some(cache), Some(file)) = (cache, file)
                    && let Some(data) = cache.get_data()
                {
                    if let Some(dir) = file.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    let tmp = file.with_extension("tmp");
                    if std::fs::write(&tmp, &data).is_ok() {
                        let _ = std::fs::rename(&tmp, &file);
                    }
                }
            })
            .expect("spawn gpu pipelines");
        rx
    }

    impl Compositor {
        fn install(&mut self, gpu: Gpu, built: reader_core::Result<(Renderer, Presenter)>, scenes: Option<&Scenes>) {
            match built {
                Ok((renderer, presenter)) => {
                    tracing::info!("pages drawn on the GPU: {}", gpu.adapter);
                    self.eng = Some(Engine { gpu, renderer, presenter, target: None, drawn: Vec::new(), unchecked: false });
                    if let Some(s) = scenes {
                        s.set_ready(READY);
                    }
                }
                Err(e) => {
                    tracing::warn!("GPU page renderer unavailable, using the CPU: {e}");
                    FAILED.store(true, Ordering::Relaxed);
                    if let Some(s) = scenes {
                        s.landed.store(true, Ordering::Release);
                    }
                }
            }
        }
    }

    impl rune::Compositor<App> for Compositor {
        fn render(&mut self, f: &mut rune::Frame<'_, App>) {
            let gpu = || Gpu { device: f.device.clone(), queue: f.queue.clone(), adapter: f.adapter().map(|a| a.get_info().name).unwrap_or_default() };
            if self.key != Some(f.device_key()) && !FAILED.load(Ordering::Relaxed) {
                self.key = Some(f.device_key());
                self.eng = None;
                // The build started on the prewarmed device, if this frame draws on that device;
                // else (another device, or the handle was lost) one on this frame's device.
                let prewarmed = PREWARMED.lock().unwrap().take();
                if self.trace {
                    eprintln!("trace: {:>7.1} ms gpu: first frame on device {:?}; prewarmed build: {:?}", crate::app::process_ms(), f.device_key(), prewarmed.as_ref().map(|(k, _)| *k));
                }
                let early = prewarmed.filter(|(key, _)| *key == f.device_key()).map(|(_, rx)| rx);
                let trace = self.trace;
                let start = |f: &rune::Frame<'_, App>| {
                    if trace {
                        eprintln!("trace: {:>7.1} ms gpu: pipeline build starts in the frame", crate::app::process_ms());
                    }
                    f.gpu_handle().map(|h| build(h, trace))
                };
                let mut rx = early.or_else(|| start(f));
                // A valid cache builds them in milliseconds: draw this frame on the GPU. A snapshot
                // takes this one frame and planned it for GPU pages, so it waits for the build
                // (a first launch compiles the shaders: blank pages otherwise).
                let snapshot = f.rt.state.headless && !f.rt.state.bench;
                let wait = if snapshot { std::time::Duration::from_secs(30) } else { FIRST_WAIT };
                let mut first = rx.as_ref().map(|rx| rx.recv_timeout(wait));
                if matches!(first, Some(Err(std::sync::mpsc::RecvTimeoutError::Disconnected))) {
                    rx = start(f);
                    first = rx.as_ref().map(|rx| rx.recv_timeout(wait));
                }
                match (rx, first) {
                    (Some(rx), Some(first)) => {
                        match first {
                            Ok(built) => self.install(gpu(), built, f.rt.state.gpu.as_ref()),
                            Err(_) => {
                                if self.trace {
                                    eprintln!("trace: {:>7.1} ms gpu: pipelines not ready; CPU tiles until they are", crate::app::process_ms());
                                }
                                if let Some(s) = &f.rt.state.gpu {
                                    s.set_ready(CPU_FOR_NOW);
                                }
                                self.pending = Some(rx);
                            }
                        }
                    }
                    _ => self.install(gpu(), Err(reader_core::Error::new(reader_core::ErrorKind::Unsupported, "no GPU handle")), f.rt.state.gpu.as_ref()),
                }
                f.restore_device_callbacks();
            }
            if let Some(rx) = &self.pending
                && let Ok(built) = rx.try_recv()
            {
                if self.trace {
                    eprintln!("trace: {:>7.1} ms gpu: pages switch to the GPU", crate::app::process_ms());
                }
                self.pending = None;
                self.install(gpu(), built, f.rt.state.gpu.as_ref());
            }
            let Some(eng) = self.eng.as_mut() else {
                f.draw_ui();
                return;
            };
            // The page slots in this frame, with their scenes.
            let mut sites: Vec<(u32, [f32; 4], Arc<PageScene>, u64)> = Vec::new();
            if let Some(scenes) = &f.rt.state.gpu {
                for (i, inst) in f.rt.instances.iter().enumerate() {
                    if inst.params[1] != rune::render::KIND_EFFECT {
                        continue;
                    }
                    let mark = inst.border[0] as u32 | ((inst.border[1] as u32) << 16);
                    if mark & 0xFFFF_0000 != MARK {
                        continue;
                    }
                    if let Some(scene) = scenes.get(inst.uv[0] as u64, inst.uv[1] as usize) {
                        sites.push((i as u32, inst.rect, scene, inst.uv[0] as u64));
                    }
                }
            }
            if sites.is_empty() {
                f.draw_ui();
                return;
            }
            let (w, h) = (f.size.0.max(1), f.size.1.max(1));
            if eng.target.as_ref().is_none_or(|(t, _)| t.width() != w || t.height() != h) {
                let t = target_texture(&eng.gpu.device, w, h);
                let v = t.create_view(&Default::default());
                eng.target = Some((t, v));
                eng.drawn.clear();
            }
            // Watchdog: a frame the GPU hasn't finished in time sends these documents to the CPU.
            if eng.unchecked && eng.renderer.stalled() {
                let docs: Vec<u64> = sites.iter().map(|s| s.3).collect();
                if let Some(scenes) = &f.rt.state.gpu {
                    scenes.fail(&docs, "a frame didn't finish in time");
                }
                eng.unchecked = false;
                eng.drawn.clear();
                f.draw_ui();
                return;
            }
            // A render that ran out of GPU memory draws again with more.
            let mut again = false;
            if eng.unchecked
                && let Some(ok) = eng.renderer.last_frame_ok(&eng.gpu, false) {
                    eng.unchecked = false;
                    again = !ok;
                }
            let drawn: Vec<(usize, [f32; 4])> = sites.iter().map(|(_, r, s, _)| (Arc::as_ptr(s) as usize, *r)).collect();
            let view = &eng.target.as_ref().unwrap().1;
            if drawn != eng.drawn || again {
                let t = std::time::Instant::now();
                let placements: Vec<Placement<'_>> = sites
                    .iter()
                    .map(|(_, r, s, _)| Placement { scene: s, transform: Affine::translate((r[0] as f64, r[1] as f64)) * Affine::scale(r[2] as f64 / s.size().0 as f64) })
                    .collect();
                // New pages wait for the GPU so a frame that ran out of room is never shown;
                // moving ones (scroll, pinch) don't, and redraw if it happens.
                let new_scene = drawn.iter().any(|(p, _)| !eng.drawn.iter().any(|(q, _)| q == p));
                let res = if new_scene {
                    eng.renderer.render_complete(&eng.gpu, view, w, h, Color::TRANSPARENT, &placements).map(|_| false)
                } else {
                    eng.renderer.render(&eng.gpu, view, w, h, Color::TRANSPARENT, &placements).map(|_| true)
                };
                match res {
                    Ok(unchecked) => {
                        eng.unchecked = unchecked;
                        // The view is sharp once every page shown has its scene at this zoom (the
                        // same "view sharp" mark CPU tiles give, for comparing the two).
                        let app = &mut f.rt.state;
                        if let Some(zoom) = app.tab().map(|t| t.view.layout.zoom) {
                            let rs = zoom * app.scale;
                            let key = (sites[0].3, TileKey::quantize(rs));
                            if app.sharp != Some(key) && sites.iter().all(|s| s.2.scale() == scene_scale(rs)) {
                                app.sharp = Some(key);
                                if self.trace {
                                    let ms = app.sharp_since.map_or(0.0, |(_, t)| t.elapsed().as_secs_f64() * 1000.0);
                                    eprintln!("trace: {:>7.1} ms view sharp at {:.0}% (GPU), {} page(s), {ms:.1} ms after the scale changed", crate::app::process_ms(), zoom * 100.0, sites.len());
                                }
                                crate::frames::mark("view sharp");
                            }
                        }
                    }
                    Err(e) => {
                        let docs: Vec<u64> = sites.iter().map(|s| s.3).collect();
                        if let Some(scenes) = &f.rt.state.gpu {
                            scenes.fail(&docs, &e.to_string());
                        }
                        eng.unchecked = false;
                        eng.drawn.clear();
                        f.draw_ui();
                        return;
                    }
                }
                if self.trace {
                    eprintln!("trace: {:>7.1} ms gpu: {} page(s) at {}x{} in {:.1} ms{}", crate::app::process_ms(), sites.len(), w, h, t.elapsed().as_secs_f64() * 1e3, if new_scene { " (waited)" } else { "" });
                }
                eng.drawn = drawn;
            }
            // Each page cut to its slot's rounded clip (the panel's corners, `chrome::frame`);
            // Rune scissors the slot to its rectangular clips, and leaves the corners to us.
            let rects: Vec<([f32; 4], Clip)> = sites
                .iter()
                .map(|(i, r, _, _)| {
                    let inst = &f.rt.instances[*i as usize];
                    let clip = Clip { rect: inst.clip, radii: rune::render::unpack_clip_radii(inst.fade[3]) };
                    ([r[0], r[1], r[0] + r[2], r[1] + r[3]], clip)
                })
                .collect();
            eng.presenter.prepare(&eng.gpu.device, &eng.gpu.queue, view, &rects, (w, h), [0.0, 0.0], !f.srgb_blend());
            let index: HashMap<u32, usize> = sites.iter().enumerate().map(|(n, (i, _, _, _))| (*i, n)).collect();
            let clear = f.rt.clear_color();
            f.ui.set_fade_stops(f.rt.fade_stops());
            f.ui.prepare(f.device, f.queue, &mut f.rt.text.atlas, &f.rt.instances, f.size);
            let device = &eng.gpu.device;
            let presenter = &mut eng.presenter;
            f.ui.draw_with(f.encoder, f.target, clear, &mut |pass, site| {
                // Inside an isolated layer the pass has another origin; pages aren't drawn in one.
                if site.in_layer {
                    return;
                }
                if let Some(&n) = index.get(&site.index) {
                    presenter.draw(device, pass, site.format, n);
                }
            });
        }

        fn release_gpu(&mut self) {
            // The device was lost (Rune makes a new one). Draw on the new one; a second loss
            // turns the GPU path off for the session.
            self.eng = None;
            self.key = None;
            self.losses += 1;
            tracing::warn!("GPU device lost ({} time(s) this session)", self.losses);
            if self.losses >= 2 {
                tracing::warn!("GPU device lost again: drawing pages with the CPU");
                FAILED.store(true, Ordering::Relaxed);
            }
        }

        fn animating(&self) -> bool {
            // Keep frames coming while a frame's report or the background compile is due.
            self.pending.is_some() || self.eng.as_ref().is_some_and(|e| e.unchecked)
        }
    }
}

#[cfg(not(feature = "gpu"))]
mod imp {
    use reader_core::Document;
    use rune::{El, Waker};

    pub fn enabled() -> bool {
        false
    }

    pub struct Scenes;

    impl Scenes {
        pub fn new(_trace: bool) -> Option<Self> {
            None
        }
        pub fn set_waker(&self, _w: Waker) {}
        pub fn take_landed(&self) -> bool {
            false
        }
        pub fn want(&self, _doc: &Document, _pages: impl IntoIterator<Item = usize>, _scale: f32) {}
        pub fn want_more(&self, _doc: &Document, _pages: impl IntoIterator<Item = usize>, _scale: f32) {}
        pub fn forget(&self, _doc: u64) {}
        pub fn replace_doc(&self, _old: u64, _new: u64, _pairs: &[(usize, usize)], _redrawn: &std::collections::HashSet<usize>) {}
        pub fn draws(&self, _doc: u64, _page: usize) -> bool {
            false
        }
        pub fn has(&self, _doc: u64, _page: usize) -> bool {
            false
        }
        pub fn current(&self, _doc: u64, _page: usize) -> Option<bool> {
            None
        }
        pub fn wait_idle(&self, _timeout: std::time::Duration) {}
    }

    pub fn prerecord(_doc: &Document, _pages: std::ops::Range<usize>, _rs: f32) {}

    pub fn prewarm(_handle: rune::compose::GpuHandle) {}

    pub fn effect(_doc: u64, _page: usize) -> El {
        rune::el()
    }
}