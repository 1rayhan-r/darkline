//! macOS: `NSPrintOperation` run as a sheet on the window, with the system print panel (its
//! preview, printer, copies, pages, paper, layout, two-sided, presets and PDF menu) and a small
//! accessory with our two options, Comments and Markups and Print as Image. A view draws each
//! page of the print-ready PDF with CoreGraphics (vector) where core's layout function places it
//! on the paper; Print as Image draws our own rendering of it instead. So the panel's preview
//! is what prints. macOS applies the range, copies, pages per sheet, odd or even, page order,
//! paper and the panel's Scale; the view applies shrink-oversized and auto-rotate.
//!
//! `READER_PRINT_TO=path.pdf` saves the job through the same operation without the panel
//! (the panel's "Save as PDF"), and `READER_PRINT_TO=printer:NAME` sends it to that queue, for
//! checking the output without paper; `READER_PRINT_RANGE=FIRST-LAST` (1-based) prints those
//! pages, as the panel's Pages field would.

use super::{Event, Events, Failure, Handoff, Job, PrintPath};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSButton, NSControlStateValueOff, NSControlStateValueOn, NSGraphicsContext, NSPrintInfo, NSPrintJobDisposition, NSPrintJobSavingURL, NSPrintOperation,
    NSPrintPanelAccessorizing, NSPrintPanelAccessorySummaryItemDescriptionKey, NSPrintPanelAccessorySummaryItemNameKey, NSPrintPanelOptions, NSPrintSaveJob,
    NSPrintAllPages, NSPrintFirstPage, NSPrintLastPage, NSPrinter, NSPrintingPaginationMode, NSStackView, NSUserInterfaceLayoutOrientation, NSView, NSViewController, NSWindow,
};
use objc2_core_foundation::{CFData, CFRetained, CFURL, CGAffineTransform, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGContext, CGDataProvider, CGImage, CGImageAlphaInfo, CGInterpolationQuality, CGPDFBox, CGPDFDocument, CGPDFPage,
};
use objc2_foundation::{NSArray, NSDictionary, NSEdgeInsets, NSInteger, NSNumber, NSPoint, NSRange, NSRect, NSSet, NSSize, NSString, NSURL, ns_string};
use reader_ops::print::{PrintOptions, PrintPermission, Sheet, place};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;

/// The print panel as a sheet.
pub struct Panel;

impl PrintPath for Panel {
    fn before_dialog(&self, job: &Job) -> Option<PrintOptions> {
        // Every page: the panel picks the range (and "Selection" maps to ours).
        Some(PrintOptions::all(job.doc.page_count()))
    }

    fn print(&self, job: Job, window: Option<&rune::WindowHandle>, events: Events) {
        let (title, path) = (job.title.clone(), job.path.clone());
        if let Err(e) = run(job, window, &events) {
            events.send(Event::Failed(Failure::new(format!("Can't print {title}"), e, &path)));
        }
    }
}

/// Print as image's resolution on paper, and in the panel's preview.
const IMAGE_DPI: f32 = reader_ops::print::IMAGE_DPI;
const PREVIEW_DPI: f32 = 144.0;

struct State {
    job: Job,
    /// What the view draws from (the job's PDF).
    handoff: Handoff,
    pdf: CFRetained<CGPDFDocument>,
    /// The job's page count (sizes are read per page as it is drawn).
    pages: usize,
    markups: bool,
    as_image: bool,
    /// The job in our renderer, for Print as image.
    raster: Option<reader_core::Document>,
}

impl State {
    /// How many of the job's pages this run prints: all, or the "Selection" (pages selected in
    /// the sidebar, else the current page).
    fn shown(&self, selection: bool) -> usize {
        match (selection, self.job.selected.len()) {
            (false, _) => self.pages,
            (true, 0) => 1,
            (true, n) => n,
        }
    }

    /// The job page the `k`th printed page (0-based) shows.
    fn shown_at(&self, selection: bool, k: usize) -> Option<usize> {
        let p = match (selection, self.job.selected.is_empty()) {
            (false, _) => k,
            (true, true) => self.job.current,
            (true, false) => *self.job.selected.get(k)?,
        };
        (p < self.pages).then_some(p)
    }

    /// Page `idx`'s size, points (its media box: core baked in crop and rotation).
    fn size(&self, idx: usize) -> Option<(f64, f64)> {
        let p = CGPDFDocument::page(Some(&self.pdf), idx + 1)?;
        let r = CGPDFPage::box_rect(Some(&p), CGPDFBox::MediaBox);
        Some((r.size.width, r.size.height))
    }

    /// Write the job again (comments and markups switched).
    fn rebuild(&mut self) -> Result<(), String> {
        let o = PrintOptions { markups: self.markups, ..PrintOptions::all(self.job.doc.page_count()) };
        let h = super::prepare(&self.job.doc, &o)?;
        let (pdf, pages) = load(h.path())?;
        std::mem::replace(&mut self.handoff, h).done();
        self.pdf = pdf;
        self.pages = pages;
        self.raster = None;
        Ok(())
    }
}

/// The job opened by CoreGraphics, and its page count. Pages are looked up only as they are
/// drawn: each lookup walks the page tree from its root.
fn load(path: &std::path::Path) -> Result<(CFRetained<CGPDFDocument>, usize), String> {
    let url = CFURL::from_file_path(path).ok_or("the job's path")?;
    let pdf = CGPDFDocument::with_url(Some(&url)).ok_or("CoreGraphics can't read the print job")?;
    let n = CGPDFDocument::number_of_pages(Some(&pdf));
    Ok((pdf, n))
}

fn current_info(mtm: MainThreadMarker) -> Option<Retained<NSPrintInfo>> {
    NSPrintOperation::currentOperation(mtm).map(|op| op.printInfo())
}

/// The paper, from the operation's print info: size, and the margins the printer can't print in.
fn sheet(info: &NSPrintInfo) -> Sheet {
    let paper = info.paperSize();
    let ib = info.imageablePageBounds();
    let mut s = Sheet::new(paper.width.max(1.0), paper.height.max(1.0));
    let (x0, y0, x1, y1) = (ib.origin.x, ib.origin.y, ib.origin.x + ib.size.width, ib.origin.y + ib.size.height);
    if ib.size.width > 1.0 && ib.size.height > 1.0 {
        s.margins = [x0.max(0.0), (paper.height - y1).max(0.0), (paper.width - x1).max(0.0), y0.max(0.0)];
    }
    s
}

/// The printable area's size: one page's rect in the view.
fn area(s: &Sheet) -> NSSize {
    let [_, _, w, h] = s.printable();
    NSSize::new(w, h)
}

pub struct ViewIvars {
    state: RefCell<State>,
}

define_class!(
    // SAFETY: NSView has no subclassing requirements we break; no Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "ReaderPrintView"]
    #[ivars = ViewIvars]
    struct PrintView;

    impl PrintView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> Bool {
            Bool::NO
        }

        /// One sheet per page printed; the view is a column of the paper's printable areas.
        /// AppKit places each page's rect at the printable area's corner whatever the margins
        /// say, so the margins are set to it too, and drawing shifts back to the paper's corner.
        #[unsafe(method(knowsPageRange:))]
        fn knows_page_range(&self, range: *mut NSRange) -> Bool {
            let mtm = self.mtm();
            let Some(info) = current_info(mtm) else { return Bool::NO };
            let n = self.ivars().state.borrow().shown(info.isSelectionOnly()).max(1);
            let s = sheet(&info);
            let [l, t, r, b] = s.margins;
            info.setLeftMargin(l);
            info.setTopMargin(t);
            info.setRightMargin(r);
            info.setBottomMargin(b);
            let area = area(&s);
            self.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(area.width, area.height * n as f64)));
            if !range.is_null() {
                // SAFETY: AppKit passes a valid out pointer.
                unsafe { *range = NSRange::new(1, n) };
            }
            Bool::YES
        }

        #[unsafe(method(rectForPage:))]
        fn rect_for_page(&self, page: NSInteger) -> NSRect {
            let mtm = self.mtm();
            let Some(info) = current_info(mtm) else { return NSRect::ZERO };
            let n = self.ivars().state.borrow().shown(info.isSelectionOnly()).max(1);
            let area = area(&sheet(&info));
            let k = (page.max(1) as usize).min(n);
            NSRect::new(NSPoint::new(0.0, area.height * (n - k) as f64), area)
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            self.draw_page();
        }
    }
);

impl PrintView {
    fn new(mtm: MainThreadMarker, state: State) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ViewIvars { state: RefCell::new(state) });
        // SAFETY: NSView's designated initialiser.
        unsafe { msg_send![super(this), initWithFrame: NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(612.0, 792.0))] }
    }

    fn draw_page(&self) {
        let mtm = self.mtm();
        let Some(op) = NSPrintOperation::currentOperation(mtm) else { return };
        let Some(gc) = NSGraphicsContext::currentContext() else { return };
        let info = op.printInfo();
        let mut st = self.ivars().state.borrow_mut();
        let selection = info.isSelectionOnly();
        let shown = st.shown(selection);
        let k = (op.currentPage().max(1) as usize).min(shown.max(1));
        let Some(idx) = st.shown_at(selection, k - 1) else { return };
        let Some(size) = st.size(idx) else { return };
        let sheet = sheet(&info);
        let p = place(size, &sheet);
        super::trace(&format!(
            "print page {} of the job ({}) on {:.2}x{:.2} pt, margins {:?}, scale {:.4}{}",
            idx + 1,
            if gc.isDrawingToScreen() { "preview" } else { "printing" },
            sheet.width,
            sheet.height,
            sheet.margins,
            p.scale,
            if p.rotated { ", turned" } else { "" }
        ));
        let cg = gc.CGContext();
        let c = Some(&*cg);
        let a = area(&sheet);
        CGContext::save_g_state(c);
        // This page's rect in the view, then the paper's corner from the printable area's.
        CGContext::translate_ctm(c, 0.0, a.height * (shown - k) as f64);
        CGContext::clip_to_rect(c, CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(a.width, a.height)));
        CGContext::translate_ctm(c, -sheet.margins[0], -sheet.margins[3]);
        let m = p.matrix();
        CGContext::concat_ctm(c, CGAffineTransform { a: m[0], b: m[1], c: m[2], d: m[3], tx: m[4], ty: m[5] });
        CGContext::clip_to_rect(c, CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(size.0, size.1)));
        if st.as_image && st.job.permission == PrintPermission::Allowed {
            let dpi = if gc.isDrawingToScreen() { PREVIEW_DPI } else { IMAGE_DPI };
            if let Some(img) = st.image(idx, dpi * p.scale as f32) {
                CGContext::set_interpolation_quality(c, CGInterpolationQuality::High);
                CGContext::draw_image(c, CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(size.0, size.1)), Some(&img));
            }
        } else {
            let page = CGPDFDocument::page(Some(&st.pdf), idx + 1);
            CGContext::draw_pdf_page(c, page.as_deref());
        }
        CGContext::restore_g_state(c);
    }
}

impl State {
    /// Page `idx` of the job drawn by our renderer at `dpi` (on the paper), as a CoreGraphics image.
    fn image(&mut self, idx: usize, dpi: f32) -> Option<CFRetained<CGImage>> {
        if self.raster.is_none() {
            self.raster = reader_core::Document::open(self.handoff.path()).ok();
        }
        let doc = self.raster.as_ref()?;
        let req = reader_core::RenderRequest::page(idx, (dpi / 72.0).clamp(0.1, 12.0)).threads(4);
        let b = doc.render(&req, &reader_core::CancelToken::new()).ok()?;
        let data = CFData::from_bytes(&b.data);
        let provider = CGDataProvider::with_cf_data(Some(&data))?;
        let rgb = CGColorSpace::new_device_rgb()?;
        // SAFETY: the provider holds width * height * 4 bytes, rows of width * 4.
        unsafe {
            CGImage::new(
                b.width as usize,
                b.height as usize,
                8,
                32,
                b.width as usize * 4,
                Some(&rgb),
                CGBitmapInfo(CGImageAlphaInfo::NoneSkipLast.0),
                Some(&provider),
                std::ptr::null(),
                true,
                CGColorRenderingIntent::RenderingIntentDefault,
            )
        }
    }
}

pub struct OptionsIvars {
    view: Retained<PrintView>,
    markups: Cell<Option<Retained<NSButton>>>,
    image: Cell<Option<Retained<NSButton>>>,
    /// Bumped on every change: the panel watches it to redraw its preview.
    generation: Cell<i64>,
}

define_class!(
    // SAFETY: NSViewController has no subclassing requirements we break; no Drop.
    #[unsafe(super(NSViewController))]
    #[thread_kind = MainThreadOnly]
    #[name = "ReaderPrintOptions"]
    #[ivars = OptionsIvars]
    struct Options;

    unsafe impl NSObjectProtocol for Options {}

    unsafe impl NSPrintPanelAccessorizing for Options {
        #[unsafe(method_id(localizedSummaryItems))]
        fn localized_summary_items(&self) -> Retained<NSArray<NSDictionary<NSString, NSString>>> {
            let st = self.ivars().view.ivars().state.borrow();
            let item = |name: &str, on: bool| {
                // SAFETY: the keys are AppKit's statics.
                let keys: [&NSString; 2] = unsafe { [NSPrintPanelAccessorySummaryItemNameKey, NSPrintPanelAccessorySummaryItemDescriptionKey] };
                let values = [NSString::from_str(name), NSString::from_str(if on { "On" } else { "Off" })];
                NSDictionary::from_retained_objects(&keys, &values)
            };
            NSArray::from_retained_slice(&[item("Comments and Markups", st.markups), item("Print as Image", st.as_image || st.job.permission == PrintPermission::LowQuality)])
        }

        #[unsafe(method_id(keyPathsForValuesAffectingPreview))]
        fn key_paths(&self) -> Retained<NSSet<NSString>> {
            NSSet::from_retained_slice(&[NSString::from_str("generation")])
        }
    }

    impl Options {
        #[unsafe(method(generation))]
        fn generation(&self) -> NSInteger {
            self.ivars().generation.get() as NSInteger
        }

        #[unsafe(method(toggle:))]
        fn toggle(&self, _sender: Option<&AnyObject>) {
            let on = |b: &Cell<Option<Retained<NSButton>>>| {
                let v = b.take();
                let s = v.as_ref().is_some_and(|b| b.state() == NSControlStateValueOn);
                b.set(v);
                s
            };
            let (markups, image) = (on(&self.ivars().markups), on(&self.ivars().image));
            let view = &self.ivars().view;
            {
                let mut st = view.ivars().state.borrow_mut();
                st.as_image = image;
                if st.markups != markups {
                    st.markups = markups;
                    if let Err(e) = st.rebuild() {
                        // Cold path: the job keeps its old setting; the preview shows that.
                        reader_log::error!("printing: rewriting {} with comments and markups {}: {e}", st.job.path.display(), if markups { "on" } else { "off" });
                    }
                }
            }
            // The panel observes `generation` (`keyPathsForValuesAffectingPreview`).
            let key = ns_string!("generation");
            // SAFETY: KVO change notifications for our own key.
            unsafe {
                let _: () = msg_send![self, willChangeValueForKey: key];
                self.ivars().generation.set(self.ivars().generation.get() + 1);
                let _: () = msg_send![self, didChangeValueForKey: key];
            }
        }
    }
);

impl Options {
    fn new(mtm: MainThreadMarker, view: &Retained<PrintView>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(OptionsIvars { view: view.clone(), markups: Cell::new(None), image: Cell::new(None), generation: Cell::new(0) });
        // SAFETY: NSViewController's designated initialiser, without a nib.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithNibName: std::ptr::null::<NSString>(), bundle: std::ptr::null::<AnyObject>()] };
        let st = view.ivars().state.borrow();
        let target: &AnyObject = &this;
        // SAFETY: `toggle:` is ours and `this` outlives the buttons (the panel holds both).
        let check = |title: &str, on: bool| unsafe {
            let b = NSButton::checkboxWithTitle_target_action(&NSString::from_str(title), Some(target), Some(sel!(toggle:)), mtm);
            b.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
            b
        };
        let markups = check("Comments and Markups", st.markups);
        let image = check("Print as Image", st.as_image);
        if st.job.permission == PrintPermission::LowQuality {
            // The document allows only low-quality printing: always images (core writes them).
            image.setState(NSControlStateValueOn);
            image.setEnabled(false);
        }
        let views: [Retained<NSView>; 2] = [Retained::into_super(Retained::into_super(markups.clone())), Retained::into_super(Retained::into_super(image.clone()))];
        let stack = NSStackView::stackViewWithViews(&NSArray::from_retained_slice(&views), mtm);
        stack.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        stack.setAlignment(objc2_app_kit::NSLayoutAttribute::Leading);
        stack.setSpacing(8.0);
        stack.setEdgeInsets(NSEdgeInsets { top: 12.0, left: 20.0, bottom: 12.0, right: 20.0 });
        // The panel shows the accessory at its frame's size.
        stack.setFrameSize(stack.fittingSize());
        this.setView(&stack);
        this.setTitle(Some(&NSString::from_str(crate::brand::NAME)));
        drop(st);
        this.ivars().markups.set(Some(markups));
        this.ivars().image.set(Some(image));
        this
    }
}

pub struct DelegateIvars {
    view: Retained<PrintView>,
    events: Events,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ReaderPrintDelegate"]
    #[ivars = DelegateIvars]
    struct Delegate;

    impl Delegate {
        #[unsafe(method(printOperationDidRun:success:contextInfo:))]
        fn did_run(&self, _op: &NSPrintOperation, success: Bool, _info: *mut std::ffi::c_void) {
            super::trace(&format!("print operation done (printed: {})", success.as_bool()));
            // The delegate and accessory are let go from the app's poll (`release`), not here
            // inside the delegate's own call.
            finish(&self.ivars().view, &self.ivars().events);
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker, view: &Retained<PrintView>, events: Events) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DelegateIvars { view: view.clone(), events });
        // SAFETY: NSObject's initialiser.
        unsafe { msg_send![super(this), init] }
    }
}

thread_local! {
    /// The running operation's delegate and accessory (AppKit doesn't retain a delegate).
    static KEEP: RefCell<Option<(Retained<Delegate>, Retained<Options>)>> = const { RefCell::new(None) };
}

/// Let go of the finished operation's delegate and accessory (from the app's poll).
pub fn release() {
    KEEP.with(|k| k.borrow_mut().take());
}

fn finish(view: &PrintView, events: &Events) {
    view.ivars().state.borrow().handoff.done();
    events.send(Event::Done);
}

/// The window's `NSWindow`, from Rune's raw handle (its `NSView`).
fn ns_window(w: &rune::WindowHandle) -> Option<Retained<NSWindow>> {
    use rune::raw_window_handle::RawWindowHandle;
    w.with_raw_handle(|h| match h.as_raw() {
        RawWindowHandle::AppKit(a) => {
            // SAFETY: Rune's live window view, used on the UI thread inside the callback.
            let view: &NSView = unsafe { a.ns_view.cast::<NSView>().as_ref() };
            view.window()
        }
        _ => None,
    })
    .ok()
    .flatten()
}

fn run(job: Job, window: Option<&rune::WindowHandle>, events: &Events) -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("printing must start on the main thread")?;
    let mut job = job;
    let handoff = job.handoff.take().ok_or("the print job wasn't prepared")?;
    let t0 = std::time::Instant::now();
    let (pdf, pages) = load(handoff.path())?;
    super::trace(&format!("print job opened by CoreGraphics in {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0));
    let title = job.title.clone();
    // Print as Image starts off (`READER_PRINT_AS_IMAGE=1`: on, for checks and until settings have it).
    let as_image = std::env::var_os(crate::brand::env_var("PRINT_AS_IMAGE")).is_some();
    let view = PrintView::new(mtm, State { job, handoff, pdf, pages, markups: true, as_image, raster: None });
    // A copy of the app's print info: the panel's last choices (printer, paper) carry over.
    // SAFETY: NSPrintInfo implements NSCopying.
    let info: Retained<NSPrintInfo> = unsafe { msg_send![&*NSPrintInfo::sharedPrintInfo(), copy] };
    // Our view lays each page out on the paper itself: no margins, no pagination of AppKit's.
    info.setTopMargin(0.0);
    info.setBottomMargin(0.0);
    info.setLeftMargin(0.0);
    info.setRightMargin(0.0);
    info.setHorizontallyCentered(false);
    info.setVerticallyCentered(false);
    info.setHorizontalPagination(NSPrintingPaginationMode::Clip);
    info.setVerticalPagination(NSPrintingPaginationMode::Clip);
    let to = std::env::var(crate::brand::env_var("PRINT_TO")).ok();
    let printer = to.as_deref().and_then(|t| t.strip_prefix("printer:")).map(str::to_string);
    let save_to = to.filter(|_| printer.is_none()).map(PathBuf::from);
    if let Some(name) = &printer {
        let p = NSPrinter::printerWithName(&NSString::from_str(name)).ok_or_else(|| format!("no printer {name}"))?;
        info.setPrinter(&p);
    }
    if let Some((a, b)) = std::env::var(crate::brand::env_var("PRINT_RANGE")).ok().and_then(|r| {
        let (a, b) = r.split_once('-')?;
        Some((a.trim().parse::<NSInteger>().ok()?, b.trim().parse::<NSInteger>().ok()?))
    }) {
        // SAFETY: the documented keys and value types.
        unsafe {
            let d = info.dictionary();
            d.setObject_forKey(&NSNumber::numberWithBool(false), ProtocolObject::from_ref(NSPrintAllPages));
            d.setObject_forKey(&NSNumber::numberWithInteger(a), ProtocolObject::from_ref(NSPrintFirstPage));
            d.setObject_forKey(&NSNumber::numberWithInteger(b), ProtocolObject::from_ref(NSPrintLastPage));
        }
    }
    if let Some(to) = &save_to {
        // SAFETY: the documented keys and value types.
        unsafe {
            let d = info.dictionary();
            let url = NSURL::fileURLWithPath(&NSString::from_str(&to.to_string_lossy()));
            d.setObject_forKey(NSPrintSaveJob, ProtocolObject::from_ref(NSPrintJobDisposition));
            d.setObject_forKey(&url, ProtocolObject::from_ref(NSPrintJobSavingURL));
        }
    }
    let op = NSPrintOperation::printOperationWithView_printInfo(&view, &info);
    op.setJobTitle(Some(&NSString::from_str(&title)));
    let panel = op.printPanel();
    panel.setOptions(
        panel.options()
            | NSPrintPanelOptions::ShowsCopies
            | NSPrintPanelOptions::ShowsPageRange
            | NSPrintPanelOptions::ShowsPaperSize
            | NSPrintPanelOptions::ShowsOrientation
            | NSPrintPanelOptions::ShowsScaling
            | NSPrintPanelOptions::ShowsPrintSelection
            | NSPrintPanelOptions::ShowsPreview,
    );
    let options = Options::new(mtm, &view);
    // SAFETY: `Options` implements NSPrintPanelAccessorizing.
    unsafe { panel.addAccessoryController(&options) };
    let delegate = Delegate::new(mtm, &view, events.clone());
    let win = window.and_then(ns_window);
    let unattended = save_to.is_some() || printer.is_some();
    match (unattended, win) {
        (false, Some(w)) => {
            KEEP.with(|k| *k.borrow_mut() = Some((delegate.clone(), options)));
            // SAFETY: the selector matches the delegate method's signature.
            unsafe { op.runOperationModalForWindow_delegate_didRunSelector_contextInfo(&w, Some(&delegate), Some(sel!(printOperationDidRun:success:contextInfo:)), std::ptr::null_mut()) };
            super::trace(&format!("print sheet attached: {}", w.attachedSheet().is_some()));
        }
        _ => {
            // Saving to a file (checks), or no window to hang a sheet on: a modal run.
            op.setShowsPrintPanel(!unattended);
            op.setShowsProgressPanel(false);
            let ok = op.runOperation();
            super::trace(&format!("print operation done (printed: {ok})"));
            finish(&view, events);
        }
    }
    Ok(())
}
