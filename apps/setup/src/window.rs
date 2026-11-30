//! The setup's one window, in the app's own look (the OpenCode kit's colours and Inter, as the
//! app draws them with Rune): the app's icon, its name, one line, and one button. Pressed, the
//! button becomes the progress bar in its place, with what's happening in it; when the install
//! is done the app opens and the window goes. Errors and "still open" show under the name until
//! the next try. The window appears complete in its first frame (drawn while cloaked).
//!
//! Direct2D and DirectWrite, not Rune: a bare Rune window is 24.1 MB and took 1.9-2.7 s to its
//! first frame from a new file on an Intel UHD 620 (Windows Defender checks a new exe in
//! proportion to its size), against 38-40 ms run again; this window adds about 1 MB. Drawn in
//! software: a window this small needs no Direct3D device, whose making took its first frame
//! from 58-75 to 72-110 ms after the process started.
// Win32, Direct2D, DirectWrite and WIC; each block says what it relies on.
#![allow(unsafe_code)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

use reader_i18n::t;
use windows::Win32::Foundation::{FILETIME, GENERIC_WRITE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_GAMMA_2_2, D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1CreateFactory, ID2D1Bitmap, ID2D1Factory,
    ID2D1HwndRenderTarget, ID2D1RenderTarget,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_FEATURE, DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_READING_DIRECTION_RIGHT_TO_LEFT, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_RANGE, DWriteCreateFactory, IDWriteFactory5,
    IDWriteFontCollection1, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_CLOAK, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, ValidateRect};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICBitmapCacheOnLoad, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache,
    WICBitmapPaletteTypeMedianCut, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE, VK_RETURN, VK_SPACE, VK_TAB};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, w};
use windows_numerics::Vector2;

use crate::install::{self, Failure, NAME, Step};

const W: f32 = 440.0;
const H: f32 = 216.0;
const PAD: f32 = 28.0;
const ICON: f32 = 56.0;
const BUTTON: D2D_RECT_F = D2D_RECT_F { left: PAD, top: H - PAD - 36.0, right: W - PAD, bottom: H - PAD };
const WM_STEP: u32 = WM_APP + 1;
/// The pointer left the window (`TrackMouseEvent`'s message, which `windows` keeps elsewhere).
const WM_MOUSELEAVE: u32 = 0x02A3;
/// A title bar with Close only (a minimize box brings a greyed-out maximize with it).
const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0);

static INTER: &[u8] = include_bytes!("../assets/InterVariable.ttf");
static ICON_PNG: &[u8] = include_bytes!("../../desktop/assets/icon/png/icon-256.png");
static EXIT: AtomicI32 = AtomicI32::new(0);

/// The kit's colours this window uses (`rune_theme_opencode::kit`: bg_base, text_strong,
/// text_muted, the primary button's fill, hover, pressed and ink (OpenCode's Submit, as the app's
/// Unlock and Done: near-black in light, near-white in dark), layer_01, border_base, border_focus,
/// danger).
struct Palette {
    bg: D2D1_COLOR_F,
    text: D2D1_COLOR_F,
    muted: D2D1_COLOR_F,
    button: D2D1_COLOR_F,
    hover: D2D1_COLOR_F,
    pressed: D2D1_COLOR_F,
    ink: D2D1_COLOR_F,
    track: D2D1_COLOR_F,
    border: D2D1_COLOR_F,
    focus: D2D1_COLOR_F,
    danger: D2D1_COLOR_F,
}

fn hex(h: u32) -> D2D1_COLOR_F {
    let c = |s: u32| ((h >> s) & 0xff) as f32 / 255.0;
    D2D1_COLOR_F { r: c(24), g: c(16), b: c(8), a: c(0) }
}

fn palette(dark: bool) -> Palette {
    if dark {
        Palette { bg: hex(0x161616ff), text: hex(0xedededff), muted: hex(0xaeaeaeff), button: hex(0xdbdbdbff), hover: hex(0x00000014), pressed: hex(0x0000002e), ink: hex(0x161616ff), track: hex(0x242424ff), border: hex(0xffffff1a), focus: hex(0xa2bcffff), danger: hex(0xf17471ff) }
    } else {
        Palette { bg: hex(0xffffffff), text: hex(0x171717ff), muted: hex(0x5c5c5cff), button: hex(0x242424ff), hover: hex(0xffffff1f), pressed: hex(0xffffff3d), ink: hex(0xffffffff), track: hex(0xfafafaff), border: hex(0x0000001a), focus: hex(0x7698fdff), danger: hex(0xb82d35ff) }
    }
}

/// The setup's language reads right to left (Arabic): text, the icon's side and the bar mirror.
fn rtl() -> bool {
    reader_i18n::Language::current().rtl()
}

/// Windows' app mode (Settings ▸ Personalisation ▸ Colours).
fn dark_mode() -> bool {
    windows_registry::CURRENT_USER.open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize").and_then(|k| k.get_u32("AppsUseLightTheme")).is_ok_and(|v| v == 0)
}

enum Phase {
    Idle,
    Working(Step),
    Failed(String),
    Removed,
}

enum Event {
    Step(Step),
    Done(Result<(), Failure>),
}

struct Ui {
    hwnd: HWND,
    root: PathBuf,
    uninstall: bool,
    pal: Palette,
    phase: Phase,
    hover: bool,
    pressed: bool,
    keyboard: bool,
    since: Instant,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    d2d: ID2D1Factory,
    rt: Option<ID2D1HwndRenderTarget>,
    /// `--snap`'s offscreen target, drawn on instead of the window's.
    snap: Option<ID2D1RenderTarget>,
    dw: IDWriteFactory5,
    fonts: IDWriteFontCollection1,
    family: HSTRING,
    wic: IWICImagingFactory,
    icon: Option<ID2D1Bitmap>,
}

/// Shows the window and runs it to the end; the exit code.
pub fn run(root: &std::path::Path, uninstall: bool) -> i32 {
    match open(root, uninstall) {
        Ok(()) => EXIT.load(Ordering::Relaxed),
        Err(e) => {
            // No window (no Direct2D, a server without a desktop): install without one.
            install::log(&format!("no window: {e}"));
            let r = if uninstall { install::uninstall(root, &|_| {}) } else { install::install(root, &|_| {}) };
            match r {
                Ok(()) => {
                    if !uninstall {
                        install::launch(root);
                    }
                    0
                }
                Err(e) => {
                    install::log(&e.message());
                    1
                }
            }
        }
    }
}

/// `--snap <png>`: the window as it looks in `state` (idle, closing, copying, finishing, checking, failed;
/// uninstall, removing, removed), drawn offscreen at `scale` into a PNG, for reviews and checks.
/// No window, nothing installed or removed.
pub fn snap(path: &std::path::Path, state: &str, dark: bool, scale: f32) -> windows::core::Result<()> {
    let uninstall = matches!(state, "uninstall" | "removing" | "removed");
    // SAFETY: COM for this thread (WIC); an offscreen target over a WIC bitmap this function
    // made, then that bitmap written to `path` through WIC's PNG encoder.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let mut ui = Ui::new(std::path::Path::new(""), uninstall)?;
        ui.pal = palette(dark);
        ui.phase = match state {
            "closing" => Phase::Working(Step::Closing),
            "copying" => Phase::Working(Step::Copying(0.42)),
            "finishing" | "checking" => Phase::Working(Step::Finishing),
            "removing" => Phase::Working(Step::Removing),
            "failed" => Phase::Failed(Failure::StillRunning.message()),
            "removed" => Phase::Removed,
            _ => Phase::Idle,
        };
        if state == "checking" {
            ui.since = Instant::now().checked_sub(std::time::Duration::from_secs(9)).unwrap_or(ui.since);
        }
        let (w, h) = ((W * scale).round() as u32, (H * scale).round() as u32);
        let bitmap = ui.wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0 * scale,
            dpiY: 96.0 * scale,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let rt = ui.d2d.CreateWicBitmapRenderTarget(&bitmap, &props)?;
        ui.icon = Some(ui.load_icon(&rt)?);
        ui.snap = Some(rt);
        ui.draw()?;
        let stream = ui.wic.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(path.as_os_str()), GENERIC_WRITE.0)?;
        let encoder = ui.wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        frame.Initialize(None)?;
        frame.SetSize(w, h)?;
        let mut format = GUID_WICPixelFormat32bppPBGRA;
        frame.SetPixelFormat(&mut format)?;
        frame.WriteSource(&bitmap, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()
    }
}

fn open(root: &std::path::Path, uninstall: bool) -> windows::core::Result<()> {
    // SAFETY: COM for this thread (WIC); everything below is plain Win32 window setup, with
    // pointers to locals that outlive each call.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            hIcon: LoadIconW(Some(instance.into()), PCWSTR(1 as _)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: w!("ReaderSetup"),
            ..Default::default()
        };
        RegisterClassExW(&class);
        let ui = Box::into_raw(Box::new(Ui::new(root, uninstall)?));
        // On the monitor the pointer is on (where the setup was double-clicked), at its scale.
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTOPRIMARY);
        let (mut dpi, mut _y) = (96u32, 96u32);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut _y);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let s = dpi as f32 / 96.0;
        let mut r = RECT { left: 0, top: 0, right: (W * s).round() as i32, bottom: (H * s).round() as i32 };
        let _ = AdjustWindowRectExForDpi(&mut r, STYLE, false, WINDOW_EX_STYLE::default(), dpi);
        let (ww, wh) = (r.right - r.left, r.bottom - r.top);
        let work = info.rcWork;
        let (x, y) = (work.left + (work.right - work.left - ww) / 2, work.top + (work.bottom - work.top - wh) / 2);
        let title = HSTRING::from(t::setup_title(NAME));
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE::default(), w!("ReaderSetup"), &title, STYLE, x, y, ww, wh, None, None, Some(instance.into()), Some(ui as *const _))?;
        let dark = BOOL::from(dark_mode());
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
        // Windows 11: the title bar in the window's own colour, so it's one surface.
        let rgb = |c: D2D1_COLOR_F| ((c.b * 255.0) as u32) << 16 | ((c.g * 255.0) as u32) << 8 | (c.r * 255.0) as u32;
        let (caption, text) = (rgb((*ui).pal.bg), rgb((*ui).pal.text));
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &caption as *const _ as _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_TEXT_COLOR, &text as *const _ as _, 4);
        // Complete in its first frame: drawn while cloaked, then shown.
        let cloak = BOOL::from(true);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, &cloak as *const _ as _, 4);
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        (*ui).paint();
        let _ = ValidateRect(Some(hwnd), None);
        let uncloak = BOOL::from(false);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, &uncloak as *const _ as _, 4);
        let _ = SetForegroundWindow(hwnd);
        install::log(&format!("window on screen {} ms after the process started", since_start()));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let ui = Box::from_raw(ui);
        if ui.uninstall && matches!(ui.phase, Phase::Removed) {
            install::remove_later(&ui.root);
        }
    }
    Ok(())
}

/// Milliseconds since this process was created.
fn since_start() -> u64 {
    let ft = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    // SAFETY: this process's own times into locals.
    unsafe {
        let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let _ = GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u);
        ft(GetSystemTimeAsFileTime()).saturating_sub(ft(c)) / 10_000
    }
}

impl Ui {
    fn new(root: &std::path::Path, uninstall: bool) -> windows::core::Result<Ui> {
        let (tx, rx) = channel();
        // SAFETY: factories, and a font file over `INTER`, which is static.
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let loader = dw.CreateInMemoryFontFileLoader()?;
            dw.RegisterFontFileLoader(&loader)?;
            let file = loader.CreateInMemoryFontFileReference(&dw, INTER.as_ptr() as _, INTER.len() as u32, None)?;
            let builder = dw.CreateFontSetBuilder()?;
            builder.AddFontFile(&file)?;
            let fonts = dw.CreateFontCollectionFromFontSet(&builder.CreateFontSet()?)?;
            let names = fonts.GetFontFamily(0)?.GetFamilyNames()?;
            let mut buf = vec![0u16; names.GetStringLength(0)? as usize + 1];
            names.GetString(0, &mut buf)?;
            let family = HSTRING::from_wide(&buf[..buf.len() - 1]);
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            Ok(Ui {
                hwnd: HWND::default(),
                root: root.to_path_buf(),
                uninstall,
                pal: palette(dark_mode()),
                phase: Phase::Idle,
                hover: false,
                pressed: false,
                keyboard: false,
                since: Instant::now(),
                tx,
                rx,
                d2d,
                rt: None,
                snap: None,
                dw,
                fonts,
                family,
                wic,
                icon: None,
            })
        }
    }

    fn dpi(&self) -> f32 {
        // SAFETY: this window's scale.
        unsafe { GetDpiForWindow(self.hwnd) as f32 }
    }

    /// The render target, made once per window (and again if the device was lost); `--snap`'s
    /// when there is one.
    fn target(&mut self) -> windows::core::Result<ID2D1RenderTarget> {
        if let Some(rt) = &self.snap {
            return Ok(rt.clone());
        }
        if let Some(rt) = &self.rt {
            return rt.cast();
        }
        let dpi = self.dpi();
        let mut r = RECT::default();
        // SAFETY: the window's client size into a local; then a target over it, and the icon decoded
        // from `ICON_PNG`, which is static.
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: dpi,
                dpiY: dpi,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let hwnd = D2D1_HWND_RENDER_TARGET_PROPERTIES { hwnd: self.hwnd, pixelSize: D2D_SIZE_U { width: r.right as u32, height: r.bottom as u32 }, presentOptions: D2D1_PRESENT_OPTIONS_NONE };
            let rt = self.d2d.CreateHwndRenderTarget(&props, &hwnd)?;
            let base: ID2D1RenderTarget = rt.cast()?;
            self.icon = Some(self.load_icon(&base)?);
            self.rt = Some(rt);
            Ok(base)
        }
    }

    /// The app's icon, decoded from `ICON_PNG` for `rt`.
    fn load_icon(&self, rt: &ID2D1RenderTarget) -> windows::core::Result<ID2D1Bitmap> {
        // SAFETY: WIC objects over `ICON_PNG`, which is static.
        unsafe {
            let stream = self.wic.CreateStream()?;
            stream.InitializeFromMemory(ICON_PNG)?;
            let decoder = self.wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
            let conv = self.wic.CreateFormatConverter()?;
            conv.Initialize(&decoder.GetFrame(0)?, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut)?;
            rt.CreateBitmapFromWicBitmap(&conv, None)
        }
    }

    /// `text` laid out in `width` x `height`, reading right to left in a right-to-left language
    /// (leading alignment is then the right edge). `tabular`: figures of one width, for the
    /// percentage that changes (only there: Inter's tabular set spaces out dashes and ellipses).
    fn layout(&self, text: &str, size: f32, weight: i32, width: f32, height: f32, tabular: bool) -> windows::core::Result<IDWriteTextLayout> {
        let wide: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: DirectWrite objects over `wide`, which outlives the call that copies it.
        unsafe {
            let format = self.dw.CreateTextFormat(&self.family, &self.fonts, DWRITE_FONT_WEIGHT(weight), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!(""))?;
            if rtl() {
                format.SetReadingDirection(DWRITE_READING_DIRECTION_RIGHT_TO_LEFT)?;
            }
            let layout = self.dw.CreateTextLayout(&wide, &format, width, height)?;
            if tabular {
                let typo = self.dw.CreateTypography()?;
                typo.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 })?;
                // On each run of digits only.
                let mut i = 0;
                while i < wide.len() {
                    let digit = |c: u16| (b'0' as u16..=b'9' as u16).contains(&c);
                    if !digit(wide[i]) {
                        i += 1;
                        continue;
                    }
                    let start = i;
                    while i < wide.len() && digit(wide[i]) {
                        i += 1;
                    }
                    layout.SetTypography(&typo, DWRITE_TEXT_RANGE { startPosition: start as u32, length: (i - start) as u32 })?;
                }
            }
            Ok(layout)
        }
    }

    /// What the button says, when it's a button.
    fn label(&self) -> Option<String> {
        match &self.phase {
            Phase::Idle if self.uninstall => Some(t::setup_uninstall().to_string()),
            Phase::Idle => Some(t::setup_install().to_string()),
            Phase::Failed(_) => Some(t::setup_try_again().to_string()),
            Phase::Removed => Some(t::setup_close().to_string()),
            Phase::Working(_) => None,
        }
    }

    fn paint(&mut self) {
        if let Err(e) = self.draw() {
            // A lost device: the next paint makes a new target.
            install::log(&format!("drawing: {e}"));
            self.rt = None;
        }
    }

    fn draw(&mut self) -> windows::core::Result<()> {
        let rt = self.target()?;
        let p = &self.pal;
        let rr = |r: D2D_RECT_F, radius: f32| D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius };
        // SAFETY: drawing on this window's own target, between BeginDraw and EndDraw.
        unsafe {
            let brush = |c: D2D1_COLOR_F| rt.CreateSolidColorBrush(&c, None);
            rt.BeginDraw();
            rt.Clear(Some(&p.bg));
            // The icon at the leading edge, the name and its line beside it (mirrored right to left).
            let icon_x = if rtl() { W - PAD - ICON } else { PAD };
            if let Some(icon) = &self.icon {
                rt.DrawBitmap(icon, Some(&D2D_RECT_F { left: icon_x, top: PAD, right: icon_x + ICON, bottom: PAD + ICON }), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            }
            let text_w = W - 2.0 * PAD - ICON - 16.0;
            let x = if rtl() { PAD } else { PAD + ICON + 16.0 };
            let name = self.layout(NAME, 20.0, 600, text_w, 28.0, false)?;
            rt.DrawTextLayout(Vector2 { X: x, Y: PAD + 4.0 }, &name, &brush(p.text)?, D2D1_DRAW_TEXT_OPTIONS_NONE);
            // Removed: the message below says it, so the note doesn't say it again.
            let line = match self.phase {
                Phase::Removed => None,
                _ if self.uninstall => Some(t::setup_uninstall_note().to_string()),
                _ => Some(t::setup_tagline().to_string()),
            };
            if let Some(line) = line {
                let line = self.layout(&line, 13.0, 400, text_w, 20.0, false)?;
                rt.DrawTextLayout(Vector2 { X: x, Y: PAD + 32.0 }, &line, &brush(p.muted)?, D2D1_DRAW_TEXT_OPTIONS_NONE);
            }
            // What went wrong, or that it's done, between the name and the button (two lines' room).
            let message = match &self.phase {
                Phase::Failed(m) => Some((m.clone(), p.danger)),
                Phase::Removed => Some((t::setup_removed(NAME), p.text)),
                _ => None,
            };
            if let Some((m, color)) = message {
                let l = self.layout(&m, 13.0, 400, W - 2.0 * PAD, 40.0, false)?;
                rt.DrawTextLayout(Vector2 { X: PAD, Y: PAD + ICON + 14.0 }, &l, &brush(color)?, D2D1_DRAW_TEXT_OPTIONS_NONE);
            }
            let b = BUTTON;
            let (bw, bh) = (b.right - b.left, b.bottom - b.top);
            match (&self.phase, self.label()) {
                (_, Some(label)) => {
                    // The kit's primary button: its fill, a soft shadow, a sheen, and hover or press.
                    let shadow = D2D_RECT_F { top: b.top + 1.0, bottom: b.bottom + 1.0, ..b };
                    rt.FillRoundedRectangle(&rr(shadow, 8.0), &brush(D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.16 })?);
                    rt.FillRoundedRectangle(&rr(b, 8.0), &brush(p.button)?);
                    let stops = rt.CreateGradientStopCollection(
                        &[D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.14 } }, D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } }],
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    )?;
                    let sheen = rt.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: 0.0, Y: b.top }, endPoint: Vector2 { X: 0.0, Y: b.top + bh * 0.6 } }, None, &stops)?;
                    rt.FillRoundedRectangle(&rr(b, 8.0), &sheen);
                    if self.pressed && self.hover {
                        rt.FillRoundedRectangle(&rr(b, 8.0), &brush(p.pressed)?);
                    } else if self.hover {
                        rt.FillRoundedRectangle(&rr(b, 8.0), &brush(p.hover)?);
                    }
                    let l = self.layout(&label, 13.0, 500, bw, bh, false)?;
                    l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                    l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                    rt.DrawTextLayout(Vector2 { X: b.left, Y: b.top }, &l, &brush(p.ink)?, D2D1_DRAW_TEXT_OPTIONS_NONE);
                    if self.keyboard {
                        let ring = D2D_RECT_F { left: b.left - 3.0, top: b.top - 3.0, right: b.right + 3.0, bottom: b.bottom + 3.0 };
                        rt.DrawRoundedRectangle(&rr(ring, 11.0), &brush(p.focus)?, 2.0, None);
                    }
                }
                (Phase::Working(step), None) => {
                    // The button, become its progress: the track, what's filled, the words in it
                    // (ink on the fill, text on the track).
                    rt.FillRoundedRectangle(&rr(b, 8.0), &brush(p.track)?);
                    rt.DrawRoundedRectangle(&rr(D2D_RECT_F { left: b.left + 0.5, top: b.top + 0.5, right: b.right - 0.5, bottom: b.bottom - 0.5 }, 7.5), &brush(p.border)?, 1.0, None);
                    let filled = match step.fraction() {
                        Some(f) => D2D_RECT_F { right: b.left + bw * f.clamp(0.0, 1.0), ..b },
                        None => {
                            // Not known how long: a segment moving linearly across, again and again.
                            let seg = bw * 0.28;
                            let phase = (self.since.elapsed().as_secs_f32() % 1.6) / 1.6;
                            let left = b.left - seg + (bw + seg) * phase;
                            D2D_RECT_F { left: left.max(b.left), right: (left + seg).min(b.right), ..b }
                        }
                    };
                    // Right to left, it fills from the right.
                    let filled = if rtl() { D2D_RECT_F { left: b.left + b.right - filled.right, right: b.left + b.right - filled.left, ..filled } } else { filled };
                    let words = self.layout(&step.words(self.since.elapsed().as_secs_f32()), 13.0, 500, bw, bh, true)?;
                    words.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                    words.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                    rt.DrawTextLayout(Vector2 { X: b.left, Y: b.top }, &words, &brush(p.text)?, D2D1_DRAW_TEXT_OPTIONS_NONE);
                    if filled.right > filled.left {
                        rt.PushAxisAlignedClip(&filled, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                        rt.FillRoundedRectangle(&rr(b, 8.0), &brush(p.button)?);
                        rt.DrawTextLayout(Vector2 { X: b.left, Y: b.top }, &words, &brush(p.ink)?, D2D1_DRAW_TEXT_OPTIONS_NONE);
                        rt.PopAxisAlignedClip();
                    }
                }
                _ => {}
            }
            rt.EndDraw(None, None)
        }
    }

    /// The button was pressed (click, Enter or Space).
    fn press(&mut self) -> bool {
        match self.phase {
            Phase::Removed => return true,
            Phase::Working(_) => return false,
            Phase::Idle | Phase::Failed(_) => {}
        }
        self.phase = Phase::Working(if self.uninstall { Step::Removing } else { Step::Copying(0.0) });
        self.since = Instant::now();
        let (tx, root, uninstall, hwnd) = (self.tx.clone(), self.root.clone(), self.uninstall, self.hwnd.0 as isize);
        let post = move || {
            // SAFETY: wakes the window's thread; a window that's gone just fails the call.
            let _ = unsafe { PostMessageW(Some(HWND(hwnd as _)), WM_STEP, WPARAM(0), LPARAM(0)) };
        };
        std::thread::spawn(move || {
            let step = |s| {
                let _ = tx.send(Event::Step(s));
                post();
            };
            let r = if uninstall { install::uninstall(&root, &step) } else { install::install(&root, &step) };
            let _ = tx.send(Event::Done(r));
            post();
        });
        // SAFETY: a timer on this window for the moving segment; killed when the work ends.
        unsafe { SetTimer(Some(self.hwnd), 1, 16, None) };
        false
    }

    /// Events from the work; true when the window should close.
    fn events(&mut self) -> bool {
        while let Ok(e) = self.rx.try_recv() {
            match e {
                Event::Step(s) => {
                    if !matches!(self.phase, Phase::Working(prev) if prev.fraction().is_none() == s.fraction().is_none()) {
                        self.since = Instant::now();
                    }
                    self.phase = Phase::Working(s);
                }
                Event::Done(r) => {
                    // SAFETY: the timer this window set.
                    let _ = unsafe { KillTimer(Some(self.hwnd), 1) };
                    match r {
                        Ok(()) if !self.uninstall => {
                            install::launch(&self.root);
                            return true;
                        }
                        Ok(()) => self.phase = Phase::Removed,
                        Err(e) => {
                            EXIT.store(1, Ordering::Relaxed);
                            install::log(&e.message());
                            self.phase = Phase::Failed(e.message());
                        }
                    }
                    if matches!(self.phase, Phase::Removed) {
                        EXIT.store(0, Ordering::Relaxed);
                    }
                }
            }
        }
        false
    }

    fn over_button(&self, lparam: LPARAM) -> bool {
        let s = self.dpi() / 96.0;
        let (x, y) = ((lparam.0 & 0xffff) as i16 as f32 / s, ((lparam.0 >> 16) & 0xffff) as i16 as f32 / s);
        (BUTTON.left..=BUTTON.right).contains(&x) && (BUTTON.top..=BUTTON.bottom).contains(&y)
    }

    fn redraw(&self) {
        // SAFETY: asks for a paint of this window.
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: the window's `Ui`, set at creation from the pointer `open` passed, and freed only
    // after the message loop ends; windows calls this on the window's own thread.
    unsafe {
        if msg == WM_NCCREATE {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            let ui = cs.lpCreateParams as *mut Ui;
            (*ui).hwnd = hwnd;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, ui as isize);
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let ui = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Ui;
        if ui.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let mut close = false;
        let handled = {
            let ui = &mut *ui;
            match msg {
                WM_PAINT => {
                    ui.paint();
                    let _ = ValidateRect(Some(hwnd), None);
                    true
                }
                WM_ERASEBKGND => return LRESULT(1),
                WM_TIMER => {
                    if matches!(ui.phase, Phase::Working(s) if s.fraction().is_none()) {
                        ui.redraw();
                    }
                    true
                }
                WM_STEP => {
                    close = ui.events();
                    ui.redraw();
                    true
                }
                WM_MOUSEMOVE => {
                    let over = ui.over_button(lparam) && ui.label().is_some();
                    if over != ui.hover || ui.keyboard {
                        ui.hover = over;
                        ui.keyboard = false;
                        ui.redraw();
                    }
                    let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                    let _ = TrackMouseEvent(&mut track);
                    true
                }
                WM_MOUSELEAVE => {
                    ui.hover = false;
                    ui.redraw();
                    true
                }
                WM_LBUTTONDOWN => {
                    if ui.over_button(lparam) && ui.label().is_some() {
                        ui.pressed = true;
                        SetCapture(hwnd);
                        ui.redraw();
                    }
                    true
                }
                WM_LBUTTONUP => {
                    if ui.pressed {
                        ui.pressed = false;
                        let _ = ReleaseCapture();
                        if ui.over_button(lparam) {
                            close = ui.press();
                        }
                        ui.redraw();
                    }
                    true
                }
                WM_KEYDOWN => {
                    let key = wparam.0 as u16;
                    if key == VK_RETURN.0 || key == VK_SPACE.0 {
                        ui.keyboard = true;
                        close = ui.press();
                        ui.redraw();
                    } else if key == VK_TAB.0 {
                        ui.keyboard = true;
                        ui.redraw();
                    } else if key == VK_ESCAPE.0 && !matches!(ui.phase, Phase::Working(_)) {
                        close = true;
                    }
                    true
                }
                WM_CLOSE => {
                    // Not while files are moving: the work finishes, or fails, first.
                    close = !matches!(ui.phase, Phase::Working(_));
                    true
                }
                WM_DPICHANGED => {
                    let r = &*(lparam.0 as *const RECT);
                    let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                    ui.rt = None;
                    ui.redraw();
                    true
                }
                WM_SIZE => {
                    if let Some(rt) = &ui.rt {
                        let _ = rt.Resize(&D2D_SIZE_U { width: (lparam.0 & 0xffff) as u32, height: ((lparam.0 >> 16) & 0xffff) as u32 });
                    }
                    false
                }
                WM_DESTROY => {
                    PostQuitMessage(0);
                    true
                }
                _ => false,
            }
        };
        if close {
            let _ = DestroyWindow(hwnd);
            return LRESULT(0);
        }
        if handled { LRESULT(0) } else { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}
