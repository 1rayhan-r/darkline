//! `reader-render-gpu`: an optional GPU page renderer.
//!
//! It replays the core's display lists ([`reader_core::display`]) into a vello scene and
//! rasterises it on the GPU with wgpu. The CPU renderer stays the default; this crate depends
//! on the core and wgpu only, so the CLI, the desktop app and a mobile app can all use it.
//!
//! - [`PageScene`]: a page encoded once at a scale. Paths stay vectors (glyphs as outlines), so
//!   one scene draws sharp at any zoom; images keep the resolution they were decoded at.
//!   Pages the core can't record (soft masks, pattern stencils) are rendered by the CPU
//!   renderer into an image instead ([`PageScene::fallback`]).
//! - [`Renderer`]: draws placed scenes into a wgpu texture the host owns (Rgba8Unorm with
//!   storage binding, see [`target_texture`]); the host samples or blits it into its own pass.
//!   [`Renderer::render_bitmap`] reads pixels back for headless use.
//!
//! Coordinates: a placement maps page space (points, top-left origin) to target pixels.

pub mod compare;
mod encode;
mod present;

pub use present::Presenter;

use encode::{Encoder, Images};
use reader_core::display::ListOptions;
use reader_core::display::vello_cpu::kurbo::{Affine, Rect};
use reader_core::display::vello_cpu::peniko::{self, Color, Fill, ImageAlphaType, ImageBrush, ImageData, ImageFormat};
use reader_core::{Bitmap, CancelToken, Document, Error, ErrorKind, RenderRequest, Result, Transform};
use std::sync::Arc;

pub use wgpu;

/// A wgpu device and queue, from the host or made here.
#[derive(Clone)]
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// The adapter's name, for logs.
    pub adapter: String,
}

impl Gpu {
    /// A device of the system's default adapter, with no window (CLI, tests, benchmarks).
    pub fn headless() -> Result<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .map_err(|e| Error::new(ErrorKind::Unsupported, format!("no GPU adapter: {e}")))?;
        let limits = adapter.limits();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("reader-render-gpu"),
            required_limits: wgpu::Limits { max_storage_buffer_binding_size: limits.max_storage_buffer_binding_size, max_buffer_size: limits.max_buffer_size, ..Default::default() },
            ..Default::default()
        }))
        .map_err(|e| Error::new(ErrorKind::Unsupported, format!("no GPU device: {e}")))?;
        Ok(Self { device, queue, adapter: adapter.get_info().name })
    }
}

/// A page encoded for the GPU at one scale. `Send`: build it on a worker thread.
pub struct PageScene {
    scene: vello::Scene,
    page: usize,
    scale: f32,
    /// The page in points.
    size: (f32, f32),
    fallback: Option<&'static str>,
    bytes: usize,
    dropped: usize,
}

impl PageScene {
    /// Encode `page` from its display list at `scale` (device pixels per point; it decides
    /// glyph hinting and image resolution, not sharpness). A page that has no list is
    /// rendered whole by the CPU renderer at `scale` and kept as an image.
    pub fn build(doc: &Document, page: usize, scale: f32) -> Result<Self> {
        Self::build_with(doc, page, scale, ListOptions::default())
    }

    /// [`PageScene::build`] with list options: `vector_glyphs: false` draws glyphs from the
    /// CPU renderer's bitmaps, identical to its output at `scale` but soft at other scales.
    pub fn build_with(doc: &Document, page: usize, scale: f32, opts: ListOptions) -> Result<Self> {
        let size = doc.page_size(page)?;
        let (w, h) = RenderRequest::full_pixels(size, scale);
        let bounds = Rect::new(0.0, 0.0, w as f64, h as f64);
        let mut scene = vello::Scene::new();
        let mut images = Images::default();
        if let Some(list) = doc.display_list(page, scale, opts) {
            return Ok(Self::from_list(&list, page, (size.w, size.h)));
        }
        let _ = (bounds, &mut scene, &mut images);
        let bmp = doc.render(&RenderRequest::page(page, scale), &CancelToken::new())?;
        let mut s = Self::from_bitmap(page, scale, (size.w, size.h), bmp);
        s.fallback = Some("the page has no display list (soft masks or pattern stencils)");
        Ok(s)
    }

    /// Encode a list the caller got from [`Document::display_list`] (`size`: the page in
    /// points). Hosts that keep CPU tiles for pages without a list use this instead of
    /// [`PageScene::build`].
    pub fn from_list(list: &reader_core::display::PageList, page: usize, size: (f32, f32)) -> Self {
        let (w, h) = list.size();
        let bounds = Rect::new(0.0, 0.0, w as f64, h as f64);
        let mut scene = vello::Scene::new();
        let mut images = Images::default();
        let mut enc = Encoder::new(&mut scene, &mut images, Affine::IDENTITY, bounds);
        list.replay(&mut enc, None);
        let dropped = enc.dropped;
        let bytes = scene_bytes(&scene) + images.bytes;
        Self { scene, page, scale: list.scale(), size, fallback: None, bytes, dropped }
    }

    /// The page's size in points.
    pub fn size(&self) -> (f32, f32) {
        self.size
    }

    /// A page the CPU drew: `bmp` covers the whole page at `scale`.
    pub fn from_bitmap(page: usize, scale: f32, size: (f32, f32), bmp: Bitmap) -> Self {
        let (w, h) = (bmp.width, bmp.height);
        let bytes = bmp.data.len();
        let image = ImageData {
            data: peniko::Blob::new(Arc::new(bmp.data)),
            format: ImageFormat::Rgba8,
            alpha_type: ImageAlphaType::Alpha,
            width: w,
            height: h,
        };
        let mut scene = vello::Scene::new();
        let brush = peniko::Brush::Image(ImageBrush::new(image));
        scene.fill(Fill::NonZero, Affine::IDENTITY, &brush, None, &Rect::new(0.0, 0.0, w as f64, h as f64));
        Self { scene, page, scale, size, fallback: Some("drawn by the CPU renderer"), bytes, dropped: 0 }
    }

    pub fn page(&self) -> usize {
        self.page
    }
    pub fn scale(&self) -> f32 {
        self.scale
    }
    /// Why the CPU drew this page, if it did.
    pub fn fallback(&self) -> Option<&'static str> {
        self.fallback
    }
    /// Estimated CPU memory of the encoding (images are shared with the core's list).
    pub fn bytes(&self) -> usize {
        self.bytes
    }
    /// Drawing operations the GPU path couldn't do and left out.
    pub fn dropped(&self) -> usize {
        self.dropped
    }
}

fn scene_bytes(scene: &vello::Scene) -> usize {
    let e = scene.encoding();
    e.path_tags.len() + e.path_data.len() * 4 + e.draw_tags.len() * 4 + e.draw_data.len() * 4 + e.transforms.len() * 24 + e.styles.len() * 8
}

/// A scene placed in the target.
#[derive(Clone, Copy)]
pub struct Placement<'a> {
    pub scene: &'a PageScene,
    /// Page space (points) to target pixels.
    pub transform: Affine,
}

impl Placement<'_> {
    /// Where the page lands in the target, in pixels.
    pub fn bounds(&self) -> Rect {
        self.transform.transform_rect_bbox(Rect::new(0.0, 0.0, self.scene.size.0 as f64, self.scene.size.1 as f64))
    }
}

/// The texture format and usages [`Renderer::render`] needs.
pub const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub fn target_texture(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("reader-render-gpu target"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: TARGET_FORMAT,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// Draws placed page scenes. One per device; not `Sync`.
pub struct Renderer {
    vello: vello::Renderer,
    frame: vello::Scene,
    /// vello's GPU work buffers, grown when a frame runs out of room and shrunk when they stay
    /// mostly empty. (Upstream vello sizes them once, by hand; a USGS map needs several times
    /// that. See `vendor/README.md`.)
    sizes: BumpAllocators,
    max_elems: u32,
    quiet_frames: u32,
    /// The last frame ran out of room: its output is incomplete.
    failed: bool,
}

use vello::BumpAllocators;

/// vello's hand-picked sizes, the floor.
const DEFAULT_SIZES: BumpAllocators = BumpAllocators { failed: 0, binning: 1 << 18, ptcl: 1 << 23, tile: 1 << 21, seg_counts: 1 << 21, segments: 1 << 21, blend: 0, lines: 1 << 21 };
/// Retries of a frame that ran out of room, when the caller waits for the result.
const RETRIES: usize = 6;

impl Renderer {
    pub fn new(device: &wgpu::Device) -> Result<Self> {
        let vello = vello::Renderer::new(
            device,
            vello::RendererOptions { antialiasing_support: vello::AaSupport::area_only(), ..Default::default() },
        )
        .map_err(|e| Error::new(ErrorKind::Render, format!("GPU renderer: {e}")))?;
        // The largest element is 24 bytes (a line); stay inside one binding.
        let max_elems = (device.limits().max_storage_buffer_binding_size / 24).min(1 << 28) as u32;
        Ok(Self { vello, frame: vello::Scene::new(), sizes: DEFAULT_SIZES, max_elems, quiet_frames: 0, failed: false })
    }

    /// Fold the GPU's report on a frame into the buffer sizes. True when the frame fit.
    fn account(&mut self, used: BumpAllocators) -> bool {
        let s = &mut self.sizes;
        let max = self.max_elems;
        let fit = used.failed == 0;
        let pairs = [(&mut s.lines, used.lines), (&mut s.binning, used.binning), (&mut s.tile, used.tile), (&mut s.seg_counts, used.seg_counts), (&mut s.segments, used.segments), (&mut s.ptcl, used.ptcl)];
        if !fit {
            // A stage that overflowed stops the ones after it counting, so grow every buffer
            // that ran out (or near it) and retry.
            for (size, used) in pairs {
                if used as u64 * 4 >= *size as u64 * 3 {
                    *size = (used.max(*size) as u64 * 2).min(max as u64) as u32;
                }
            }
            self.quiet_frames = 0;
        } else if pairs.iter().all(|(size, used)| (*used as u64) * 4 < **size as u64) {
            self.quiet_frames += 1;
            if self.quiet_frames > 120 {
                for ((size, _), floor) in pairs.into_iter().zip([DEFAULT_SIZES.lines, DEFAULT_SIZES.binning, DEFAULT_SIZES.tile, DEFAULT_SIZES.seg_counts, DEFAULT_SIZES.segments, DEFAULT_SIZES.ptcl]) {
                    *size = (*size / 2).max(floor);
                }
                self.quiet_frames = 0;
            }
        } else {
            self.quiet_frames = 0;
        }
        fit
    }

    /// Whether the last frame was complete: `Some(false)` when it ran out of room (draw it
    /// again; the buffers have grown). `None` while the GPU hasn't reported (`wait`: block
    /// until it has).
    pub fn last_frame_ok(&mut self, gpu: &Gpu, wait: bool) -> Option<bool> {
        let used = self.vello.bump_usage(&gpu.device, wait)?;
        let ok = self.account(used);
        self.failed = !ok;
        Some(ok)
    }

    /// Bytes of GPU work buffers the next frame will use.
    pub fn work_bytes(&self) -> u64 {
        let s = &self.sizes;
        s.lines as u64 * 24 + s.binning as u64 * 4 + s.tile as u64 * 8 + s.seg_counts as u64 * 8 + s.segments as u64 * 24 + s.ptcl as u64 * 4
    }

    /// Draw `pages` over `background` into `target` (a view of a [`target_texture`] of
    /// `width` x `height`). Each page is clipped to its bounds and drawn on white, as the CPU
    /// renderer does. Submits the work; it hasn't finished when this returns.
    pub fn render(&mut self, gpu: &Gpu, target: &wgpu::TextureView, width: u32, height: u32, background: Color, pages: &[Placement<'_>]) -> Result<()> {
        self.frame.reset();
        let white = peniko::Brush::Solid(peniko::color::palette::css::WHITE);
        for p in pages {
            let page = Rect::new(0.0, 0.0, p.scene.size.0 as f64, p.scene.size.1 as f64);
            // White paper, then the page in an isolated group over it: a PDF page group is
            // isolated, so blend modes at its top level blend with transparency, not the paper.
            self.frame.fill(Fill::NonZero, p.transform, &white, None, &page);
            self.frame.push_layer(Fill::NonZero, peniko::BlendMode::default(), 1.0, p.transform, &page);
            self.frame.append(&p.scene.scene, Some(p.transform * Affine::scale(1.0 / p.scene.scale as f64)));
            self.frame.pop_layer();
        }
        // Learn from the previous frame first, if its report is in.
        self.last_frame_ok(gpu, false);
        let params = vello::RenderParams { base_color: background, width, height, antialiasing_method: vello::AaConfig::Area };
        self.vello
            .render_to_texture_sized(&gpu.device, &gpu.queue, &self.frame, target, &params, &self.sizes)
            .map_err(|e| Error::new(ErrorKind::Render, format!("GPU render: {e}")))
    }

    /// [`Renderer::render`], then wait for the GPU and draw again (with larger work
    /// buffers) until the frame is complete.
    pub fn render_complete(&mut self, gpu: &Gpu, target: &wgpu::TextureView, width: u32, height: u32, background: Color, pages: &[Placement<'_>]) -> Result<()> {
        for _ in 0..RETRIES {
            self.render(gpu, target, width, height, background, pages)?;
            if self.last_frame_ok(gpu, true) != Some(false) {
                return Ok(());
            }
        }
        Err(Error::new(ErrorKind::Render, "the page needs more GPU memory than the device allows"))
    }

    /// Render one page region at `scale` and read it back, like [`Document::render`] does
    /// on the CPU: `region` is in the page's pixel grid at `scale` (`None`: whole page).
    pub fn render_page(&mut self, gpu: &Gpu, scene: &PageScene, scale: f32, region: Option<reader_core::PixelRect>) -> Result<Bitmap> {
        let req = RenderRequest { region, ..RenderRequest::page(scene.page, scale) };
        let r = req.resolved_region(reader_core::Size::new(scene.size.0, scene.size.1));
        let transform = Affine::translate((-(r.x as f64), -(r.y as f64))) * Affine::scale(scale as f64);
        let mut bmp = self.render_bitmap(gpu, r.w, r.h, peniko::color::palette::css::WHITE, &[Placement { scene, transform }])?;
        bmp.page_to_pixel = Transform::scale(scale).then(&Transform::translate(-(r.x as f32), -(r.y as f32)));
        Ok(bmp)
    }

    /// [`Renderer::render`] into a new texture, then read it back.
    pub fn render_bitmap(&mut self, gpu: &Gpu, width: u32, height: u32, background: Color, pages: &[Placement<'_>]) -> Result<Bitmap> {
        let tex = target_texture(&gpu.device, width, height);
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        self.render_complete(gpu, &view, width, height, background, pages)?;
        Ok(Bitmap { width, height, data: read_back(gpu, &tex), page_to_pixel: Transform::scale(1.0), truncated: false, provisional: false })
    }
}

/// Copy an Rgba8 texture to the CPU (blocks until the GPU is done).
pub fn read_back(gpu: &Gpu, tex: &wgpu::Texture) -> Vec<u8> {
    let (w, h) = (tex.width(), tex.height());
    let bpr = (w * 4).next_multiple_of(256);
    let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: bpr as u64 * h as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    let mut enc = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture: tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: None } },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    gpu.queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let mut out = Vec::with_capacity(w as usize * h as usize * 4);
    for row in buf.slice(..).get_mapped_range().unwrap().chunks_exact(bpr as usize) {
        out.extend_from_slice(&row[..w as usize * 4]);
    }
    out
}

/// Wait for submitted GPU work (benchmarks).
pub fn wait(gpu: &Gpu) {
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
}
