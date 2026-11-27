//! GPU page drawing (cargo feature `gpu`; on unless `READER_GPU=0`).
//!
//! The first time a build runs on a machine its GPU pipelines aren't compiled yet: CPU tiles show
//! while they compile in the background, then pages switch to the GPU once and a marker in the
//! cache folder says they're compiled. After that the GPU draws from the first frame.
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
    use reader_render_gpu::{Gpu, PageScene, Placement, Presenter, Renderer, target_texture, wgpu};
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

    /// Where the "pipelines compiled" marker lives, and what it says for this build (the
    /// executable's size and time, so an update counts as not compiled).
    fn marker() -> Option<(std::path::PathBuf, String)> {
        let dirs = rune::dirs::AppDirs::new(brand::BUNDLE_ID)?;
        let meta = std::fs::metadata(std::env::current_exe().ok()?).ok()?;
        let time = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
        Some((dirs.cache().join("gpu-pipelines"), format!("{} {time}", meta.len())))
    }

    /// This build's GPU pipelines were compiled on this machine before.
    fn compiled_before() -> bool {
        marker().is_some_and(|(path, key)| std::fs::read_to_string(path).is_ok_and(|s| s.split(' ').take(2).eq(key.split(' '))))
    }

    fn mark_compiled(adapter: &str) {
        if let Some((path, key)) = marker() {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(path, format!("{key} {adapter}"));
        }
    }

    #[derive(Default)]
    struct Entry {
        scene: Option<Arc<PageScene>>,
        /// The scale asked for last (built or not).
        wanted: f32,
        /// The page has no list: the CPU draws it.
        cpu_only: bool,
        tick: u64,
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
        /// The GPU renderer is (or will be by the first frame) ready to draw pages; until then
        /// CPU tiles draw them.
        ready: AtomicBool,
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
            Some(Self { shared, landed, trace, ready: AtomicBool::new(compiled_before()) })
        }

        /// The renderer finished compiling: pages switch to the GPU.
        fn set_ready(&self) {
            self.ready.store(true, Ordering::Release);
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
            let scale = TileKey::quantize(scale.min(MAX_SCALE)) as f32 / 256.0;
            let (lock, cv) = &*self.shared;
            let mut st = lock.lock().unwrap();
            st.tick += 1;
            let tick = st.tick;
            let id = doc.id();
            let mut queue = Vec::new();
            for page in pages {
                let building = st.building.contains(&(id, page, scale.to_bits()));
                let e = st.map.entry((id, page)).or_default();
                e.tick = tick;
                if e.cpu_only || building || (e.wanted == scale && e.scene.as_ref().is_some_and(|s| s.scale() == scale)) {
                    continue;
                }
                e.wanted = scale;
                queue.push(Job { doc: doc.clone(), page, scale });
            }
            st.queue = queue;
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

        /// The page's scene, when the GPU draws it.
        pub fn get(&self, doc: u64, page: usize) -> Option<Arc<PageScene>> {
            if FAILED.load(Ordering::Relaxed) || !self.ready.load(Ordering::Acquire) {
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
            if FAILED.load(Ordering::Relaxed) || !self.ready.load(Ordering::Acquire) {
                return false;
            }
            let st = self.shared.0.lock().unwrap();
            !st.failed.contains(&doc) && !st.map.get(&(doc, page)).is_some_and(|e| e.cpu_only)
        }

        /// The GPU failed drawing \`docs\`: they draw with CPU tiles from now on.
        pub fn fail(&self, docs: &[u64], why: &str) {
            let waker = {
                let mut st = self.shared.0.lock().unwrap();
                st.failed.extend(docs.iter().copied());
                st.waker.clone()
            };
            eprintln!("GPU pages failed ({why}); drawing {} document(s) with the CPU", docs.len());
            self.landed.store(true, Ordering::Release);
            if let Some(w) = waker {
                w();
            }
        }

        pub fn has(&self, doc: u64, page: usize) -> bool {
            self.get(doc, page).is_some()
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
                        None => e.cpu_only = true,
                    }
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
        /// The pipelines were compiled on this machine before: build the renderer in the frame.
        compiled: bool,
        /// A renderer compiling on a background thread, and when it started.
        pending: Option<(Compiling, std::time::Instant)>,
    }

    /// The renderer and presenter a background thread is compiling.
    type Compiling = std::sync::mpsc::Receiver<reader_core::Result<(Renderer, Presenter)>>;

    pub fn compositor(trace: bool) -> Compositor {
        Compositor { trace, compiled: compiled_before(), ..Default::default() }
    }

    impl Compositor {
        fn install(&mut self, gpu: Gpu, built: reader_core::Result<(Renderer, Presenter)>, scenes: Option<&Scenes>) {
            match built {
                Ok((renderer, presenter)) => {
                    if !self.compiled {
                        mark_compiled(&gpu.adapter);
                        self.compiled = true;
                    }
                    self.eng = Some(Engine { gpu, renderer, presenter, target: None, drawn: Vec::new(), unchecked: false });
                    if let Some(s) = scenes {
                        s.set_ready();
                    }
                }
                Err(e) => {
                    eprintln!("GPU page renderer unavailable, using the CPU: {e}");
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
                let g = gpu();
                if self.compiled {
                    // Compiled before: the system's shader cache makes this quick; draw now.
                    let t = std::time::Instant::now();
                    let built = Renderer::new(&g.device).map(|r| (r, Presenter::new(&g.device)));
                    if self.trace {
                        eprintln!("trace: gpu: renderer on {} in {:.0} ms", g.adapter, t.elapsed().as_secs_f64() * 1e3);
                    }
                    self.install(g, built, f.rt.state.gpu.as_ref());
                } else {
                    // First run of this build: CPU tiles show while the pipelines compile.
                    let (tx, rx) = std::sync::mpsc::channel();
                    let device = g.device.clone();
                    std::thread::Builder::new()
                        .name("gpu-compile".into())
                        .spawn(move || {
                            let _ = tx.send(Renderer::new(&device).map(|r| (r, Presenter::new(&device))));
                        })
                        .expect("spawn gpu compile");
                    self.pending = Some((rx, std::time::Instant::now()));
                }
                f.restore_device_callbacks();
            }
            if let Some((rx, started)) = &self.pending
                && let Ok(built) = rx.try_recv()
            {
                if self.trace {
                    eprintln!("trace: {:>7.1} ms gpu: renderer compiled in the background in {:.0} ms; pages switch to the GPU", crate::app::process_ms(), started.elapsed().as_secs_f64() * 1e3);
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
                    Ok(unchecked) => eng.unchecked = unchecked,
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
            let rects: Vec<[f32; 4]> = sites.iter().map(|(_, r, _, _)| [r[0], r[1], r[0] + r[2], r[1] + r[3]]).collect();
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
            if self.losses >= 2 {
                eprintln!("GPU device lost again: drawing pages with the CPU");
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
        pub fn draws(&self, _doc: u64, _page: usize) -> bool {
            false
        }
        pub fn has(&self, _doc: u64, _page: usize) -> bool {
            false
        }
        pub fn wait_idle(&self, _timeout: std::time::Duration) {}
    }

    pub fn effect(_doc: u64, _page: usize) -> El {
        rune::el()
    }
}