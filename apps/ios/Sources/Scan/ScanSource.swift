import AVFoundation
import ImageIO
import ReaderFFI
import Synchronization
import UIKit

/// What the detector saw in a frame (the core's ReaderSeen): the page's corners, whether it has
/// been held steady long enough to take, how far towards that it is (0 to 1, for Auto's ring), and
/// why there's none (READER_TIP_*).
struct Detection: Equatable, Sendable {
    var quad: Quad?
    var steady = false
    var progress: Float = 0
    var tip = UInt32(READER_TIP_NO_PAGE)
}

/// Where the camera's frames and photos come from: the camera itself, or (debug builds only) still
/// photos standing in for it in the simulator.
@MainActor
protocol ScanSource: AnyObject {
    var preview: UIView { get }
    var hasTorch: Bool { get }
    func setTorch(_ on: Bool)
    /// Frames are looked at (the camera in view): off under the review and the corner editor, so no
    /// frame is analysed or handed over there.
    var looking: Bool { get set }
    /// Starts the frames (each frame's detection to `frame`); `failed` if it can't.
    func start(frame: @escaping @MainActor (Detection) -> Void, failed: @escaping @MainActor () -> Void)
    func stop()
    /// A page taken: the detector waits for the next (a page turned, or the camera moved).
    func taken()
    /// Sendable closure attaching the live detector's recent preview burst frames to a draft page.
    var burstAttacher: (@Sendable (OpaquePointer, UInt32) -> Void)? { get }
    /// A photo (JPEG, its orientation in it, near 12 MP); nil if it failed. `silent`: without the
    /// shutter's click, where iOS allows it.
    func capture(silent: Bool, _ done: @escaping @MainActor (Data?) -> Void)
}

/// Finding the page: the core's detector (the apps' one live detector) on the camera's frames, or
/// on a photo or still drawn grey at 480 × 640.
enum ScanDetect {
    /// The page in a photo (or a still), upright: a shutter pressed with none on screen.
    nonisolated static func quad(jpeg: Data) -> Quad? {
        guard let img = grey(jpeg) else { return nil }
        return PageDetector()?.look(img).quad
    }

    /// A JPEG upright, at most 640 pixels long.
    nonisolated static func grey(_ jpeg: Data) -> CGImage? {
        guard let src = CGImageSourceCreateWithData(jpeg as CFData, nil) else { return nil }
        return CGImageSourceCreateThumbnailAtIndex(src, 0, [kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true, kCGImageSourceThumbnailMaxPixelSize: 640] as CFDictionary)
    }
}

/// The core's page detector (reader_detector_*): a frame's luma, its smoothing, steadiness and tips
/// across a camera's frames (timed by the core). One per camera; a fresh one for a single picture.
final class PageDetector: @unchecked Sendable {
    private let ptr: OpaquePointer

    init?() {
        var d: OpaquePointer?
        guard reader_detector_new(&d) == READER_STATUS_OK, let d else { return nil }
        ptr = d
    }

    deinit { reader_detector_free(ptr) }

    /// A page was just taken: not steady again until a page turns or the camera moves.
    func taken() { reader_detector_taken(ptr) }

    /// Attach buffered preview burst frames to a draft page for automatic glare / low-light merging.
    func attachBurst(to scan: OpaquePointer, page: UInt32) { _ = reader_scan_attach_burst(scan, page, ptr) }

    /// A frame's luma, turned `rotation` degrees from upright.
    func look(_ luma: UnsafePointer<UInt8>, len: Int, width: Int, height: Int, stride: Int, rotation: Int) -> Detection {
        var seen = ReaderSeen()
        guard reader_detector_look(ptr, luma, len, UInt32(width), UInt32(height), UInt32(stride), UInt32(rotation), &seen) == READER_STATUS_OK else { return Detection() }
        return Detection(quad: seen.found != 0 ? Quad(seen.quad) : nil, steady: seen.steady != 0, progress: seen.progress, tip: seen.tip)
    }

    /// A camera frame's YUV 4:2:0 planes (luma + half-resolution Cb/Cr, `uvPx` = 2 for NV12).
    func lookYuv(
        _ luma: UnsafePointer<UInt8>, len: Int, width: Int, height: Int, stride: Int,
        cb: UnsafePointer<UInt8>?, cbLen: Int, cr: UnsafePointer<UInt8>?, crLen: Int, uvStride: Int, uvPx: Int,
        rotation: Int
    ) -> Detection {
        var seen = ReaderSeen()
        guard reader_detector_look_yuv(
            ptr, luma, len, UInt32(width), UInt32(height), UInt32(stride),
            cb, cbLen, cr, crLen, UInt32(uvStride), UInt32(uvPx), UInt32(rotation), &seen
        ) == READER_STATUS_OK else { return Detection() }
        return Detection(quad: seen.found != 0 ? Quad(seen.quad) : nil, steady: seen.steady != 0, progress: seen.progress, tip: seen.tip)
    }

    /// A picture, upright: drawn grey at most 640 long first.
    func look(_ image: CGImage) -> Detection {
        let l = Self.luma(image)
        return l.bytes.withUnsafeBufferPointer { look($0.baseAddress!, len: $0.count, width: l.width, height: l.height, stride: l.width, rotation: 0) }
    }

    static func luma(_ image: CGImage) -> (bytes: [UInt8], width: Int, height: Int) {
        let k = min(1, 640 / CGFloat(max(image.width, image.height)))
        let w = max(Int(CGFloat(image.width) * k), 1), h = max(Int(CGFloat(image.height) * k), 1)
        var grey = [UInt8](repeating: 0, count: w * h)
        grey.withUnsafeMutableBytes { b in
            let ctx = CGContext(data: b.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)
            ctx?.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
        }
        return (grey, w, h)
    }
}

/// The back camera: a portrait preview, frames for the detector while looking (about 15 a second,
/// late ones dropped), JPEG photos near 12 MP (the page comes out the same at 300 dpi as from 48 MP,
/// for a quarter of the work and memory), the torch. The session and its device live in a
/// CameraRig, used only on its own queue.
@MainActor
final class CameraSource: NSObject, ScanSource {
    private let view = PreviewView()
    var preview: UIView { view }
    private let rig = CameraRig()
    private let analyser = FrameAnalyser()
    private var takers: [PhotoTaker] = []
    private(set) var hasTorch = false

    var looking = true {
        didSet { analyser.looking.store(looking, ordering: .relaxed) }
    }

    func taken() { analyser.taken() }
    var burstAttacher: (@Sendable (OpaquePointer, UInt32) -> Void)? {
        let a = analyser
        return { scan, page in a.attachBurst(to: scan, page: page) }
    }

    func setTorch(_ on: Bool) {
        guard hasTorch else { return }
        let rig = self.rig
        rig.queue.async { rig.setTorch(on) }
    }

    func start(frame: @escaping @MainActor (Detection) -> Void, failed: @escaping @MainActor () -> Void) {
        analyser.onFrame = { d in DispatchQueue.main.async { MainActor.assumeIsolated { frame(d) } } }
        let rig = self.rig, analyser = self.analyser
        rig.queue.async {
            guard let torch = rig.configure(analyser) else {
                return DispatchQueue.main.async { MainActor.assumeIsolated { failed() } }
            }
            rig.start()
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    self.hasTorch = torch
                    rig.attach(self.view.layer)
                }
            }
        }
    }

    func stop() {
        let rig = self.rig
        rig.queue.async {
            rig.setTorch(false)
            rig.stop()
        }
    }

    func capture(silent: Bool, _ done: @escaping @MainActor (Data?) -> Void) {
        let taker = PhotoTaker { [weak self] data, taker in
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    self?.takers.removeAll { $0 === taker }
                    done(data)
                }
            }
        }
        takers.append(taker)
        let rig = self.rig
        rig.queue.async { rig.capture(taker, silent: silent) }
    }
}

/// The capture session, its outputs and the camera: made, set up, started, stopped and asked for
/// photos and the torch on `queue` only (as AVFoundation wants a session's work off the main
/// thread, in order). That confinement is what makes it Sendable; AVFoundation's own types aren't
/// marked so. The preview layer is the one thing given the session from the main thread
/// (`attach`), as AVFoundation documents.
final class CameraRig: @unchecked Sendable {
    let queue = DispatchQueue(label: "scan-session")
    private let session = AVCaptureSession()
    private let photos = AVCapturePhotoOutput()
    private let frames = AVCaptureVideoDataOutput()
    private let frameQueue = DispatchQueue(label: "scan-frames", qos: .userInitiated)
    private var device: AVCaptureDevice?

    /// On `queue`: the back camera and the outputs, once; whether it has a torch (nil: no camera).
    func configure(_ analyser: AVCaptureVideoDataOutputSampleBufferDelegate) -> Bool? {
        dispatchPrecondition(condition: .onQueue(queue))
        if let device { return device.hasTorch }
        session.beginConfiguration()
        defer { session.commitConfiguration() }
        session.sessionPreset = .photo
        guard let camera = AVCaptureDevice.default(.builtInWideAngleCamera, for: .video, position: .back),
              let input = try? AVCaptureDeviceInput(device: camera), session.canAddInput(input), session.canAddOutput(photos), session.canAddOutput(frames)
        else { return nil }
        session.addInput(input)
        session.addOutput(photos)
        photos.maxPhotoQualityPrioritization = .balanced
        photos.maxPhotoDimensions = Self.near12MP(camera.activeFormat.supportedMaxPhotoDimensions)
        frames.alwaysDiscardsLateVideoFrames = true
        // Full-range 4:2:0: its first plane is the luma the core's detector reads.
        frames.videoSettings = [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_420YpCbCr8BiPlanarFullRange]
        frames.setSampleBufferDelegate(analyser, queue: frameQueue)
        session.addOutput(frames)
        // Photos come upright (portrait); frames stay as the sensor gives them, the detector told.
        if let c = photos.connection(with: .video), c.isVideoRotationAngleSupported(90) { c.videoRotationAngle = 90 }
        device = camera
        return camera.hasTorch
    }

    /// The largest the camera offers up to about 12.6 MP (4032 × 3024 on most), else its smallest.
    static func near12MP(_ sizes: [CMVideoDimensions]) -> CMVideoDimensions {
        let px = { (d: CMVideoDimensions) in Int(d.width) * Int(d.height) }
        return sizes.filter { px($0) <= 12_600_000 }.max { px($0) < px($1) } ?? sizes.min { px($0) < px($1) } ?? CMVideoDimensions(width: 4032, height: 3024)
    }

    func start() {
        dispatchPrecondition(condition: .onQueue(queue))
        session.startRunning()
    }

    func stop() {
        dispatchPrecondition(condition: .onQueue(queue))
        session.stopRunning()
    }

    func setTorch(_ on: Bool) {
        dispatchPrecondition(condition: .onQueue(queue))
        guard let device, device.hasTorch, (try? device.lockForConfiguration()) != nil else { return }
        device.torchMode = on ? .on : .off
        device.unlockForConfiguration()
    }

    func capture(_ delegate: AVCapturePhotoCaptureDelegate, silent: Bool) {
        dispatchPrecondition(condition: .onQueue(queue))
        let settings = AVCapturePhotoSettings(format: [AVVideoCodecKey: AVVideoCodecType.jpeg])
        if silent, photos.isShutterSoundSuppressionSupported { settings.isShutterSoundSuppressionEnabled = true }
        settings.maxPhotoDimensions = photos.maxPhotoDimensions
        settings.photoQualityPrioritization = .balanced
        photos.capturePhoto(with: settings, delegate: delegate)
    }

    /// On the main thread: the preview shows the session, upright.
    @MainActor
    func attach(_ layer: AVCaptureVideoPreviewLayer) {
        layer.session = session
        layer.videoGravity = .resizeAspectFill
        if let c = layer.connection, c.isVideoRotationAngleSupported(90) { c.videoRotationAngle = 90 }
    }
}

/// The preview: the session's own layer.
final class PreviewView: UIView {
    override class var layerClass: AnyClass { AVCaptureVideoPreviewLayer.self }
    override var layer: AVCaptureVideoPreviewLayer { super.layer as! AVCaptureVideoPreviewLayer }
}

/// Runs the core's detector on the camera's frames, on their queue, about 15 a second, only while
/// looking; a frame's result goes to the main thread only when it differs from the last one.
private final class FrameAnalyser: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate, @unchecked Sendable {
    var onFrame: (@Sendable (Detection) -> Void)?
    let looking = Atomic<Bool>(true)
    /// The last frame looked at, and the last frame, by their own times.
    private var last = CMTime.invalid
    private var previous = CMTime.invalid
    private var sent: Detection?
    private let detector = PageDetector()

    func taken() { detector?.taken() }
    func attachBurst(to scan: OpaquePointer, page: UInt32) { detector?.attachBurst(to: scan, page: page) }

    /// About 15 frames a second whatever the camera's rate: one is due once 1/15 s less half a frame
    /// has passed since the last looked at (at 30 fps every other frame; a plain 1/15 s gate lets
    /// the smallest jitter make it every third, 10 a second).
    static func due(since: Double, frame: Double) -> Bool { since >= 1.0 / 15 - frame / 2 }

    func captureOutput(_ output: AVCaptureOutput, didOutput sample: CMSampleBuffer, from connection: AVCaptureConnection) {
        let t = CMSampleBufferGetPresentationTimeStamp(sample)
        let frame = previous.isValid ? (t - previous).seconds : 1.0 / 30
        previous = t
        guard looking.load(ordering: .relaxed) else { return }
        guard !last.isValid || Self.due(since: (t - last).seconds, frame: frame), let detector, let buffer = CMSampleBufferGetImageBuffer(sample), CVPixelBufferGetPlaneCount(buffer) > 0 else { return }
        last = t
        CVPixelBufferLockBaseAddress(buffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
        guard let base0 = CVPixelBufferGetBaseAddressOfPlane(buffer, 0) else { return }
        let stride0 = CVPixelBufferGetBytesPerRowOfPlane(buffer, 0), w0 = CVPixelBufferGetWidthOfPlane(buffer, 0), h0 = CVPixelBufferGetHeightOfPlane(buffer, 0)
        // Full-range NV12: plane 0 is Y, plane 1 is interleaved CbCr (uvPx = 2).
        let d: Detection
        if CVPixelBufferGetPlaneCount(buffer) >= 2, let base1 = CVPixelBufferGetBaseAddressOfPlane(buffer, 1) {
            let stride1 = CVPixelBufferGetBytesPerRowOfPlane(buffer, 1), h1 = CVPixelBufferGetHeightOfPlane(buffer, 1)
            let uvLen = stride1 * h1
            let cb = base1.assumingMemoryBound(to: UInt8.self)
            d = detector.lookYuv(base0.assumingMemoryBound(to: UInt8.self), len: stride0 * h0, width: w0, height: h0, stride: stride0, cb: cb, cbLen: uvLen, cr: uvLen > 1 ? cb.advanced(by: 1) : nil, crLen: max(0, uvLen - 1), uvStride: stride1, uvPx: 2, rotation: 90)
        } else {
            d = detector.look(base0.assumingMemoryBound(to: UInt8.self), len: stride0 * h0, width: w0, height: h0, stride: stride0, rotation: 90)
        }
        guard d != sent else { return }
        sent = d
        onFrame?(d)
    }
}

/// One photo's delegate: its JPEG, then let go.
private final class PhotoTaker: NSObject, AVCapturePhotoCaptureDelegate, @unchecked Sendable {
    private let done: (Data?, PhotoTaker) -> Void

    init(done: @escaping (Data?, PhotoTaker) -> Void) {
        self.done = done
    }

    func photoOutput(_ output: AVCapturePhotoOutput, didFinishProcessingPhoto photo: AVCapturePhoto, error: Error?) {
        done(error == nil ? photo.fileDataRepresentation() : nil, self)
    }
}

#if DEBUG
/// Debug builds only, never shipped: still photos standing in for the camera (the simulator has
/// none), with -ScanStills: the JPEGs in Documents/ScanStills, one at a time, fed to the core's
/// detector about 15 times a second as the camera's frames are, and as the photo a capture takes;
/// each capture moves to the next, with no page in view for half a second (and six frames at
/// least) between, as a person swapping pages has.
@MainActor
final class StillSource: ScanSource {
    static var enabled: Bool { ProcessInfo.processInfo.arguments.contains("-ScanStills") }

    private let view = UIImageView()
    var preview: UIView { view }
    var hasTorch: Bool { false }
    /// Not looking, its clock stops (nothing runs under the review).
    var looking = true {
        didSet {
            guard looking != oldValue else { return }
            if looking { tick() } else { timer?.invalidate(); timer = nil }
        }
    }
    private let stills: [URL]
    private var index = 0
    private var timer: Timer?
    private var onFrame: (@MainActor (Detection) -> Void)?
    private let lumas = Lumas()
    private let detector = PageDetector()
    private let queue = DispatchQueue(label: "scan-still-frames", qos: .userInitiated)
    private var swapUntil: CFTimeInterval = 0
    /// Blank frames still to look at in a swap (however slow the frames are, the detector sees the
    /// page go).
    private var swapFrames = 0
    private var busy = false
    private var sent: Detection?

    /// The stills' luma, made once each, used on the frames' queue.
    private final class Lumas: @unchecked Sendable {
        var made: [Int: (bytes: [UInt8], width: Int, height: Int)] = [:]
        let blank = (bytes: [UInt8](repeating: 0, count: 480 * 640), width: 480, height: 640)
    }

    init() {
        let dir = URL.documentsDirectory.appending(path: "ScanStills")
        stills = ((try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil)) ?? []).filter { $0.pathExtension.lowercased() == "jpg" }.sorted { $0.lastPathComponent < $1.lastPathComponent }
        view.contentMode = .scaleAspectFill
        view.clipsToBounds = true
    }

    func setTorch(_ on: Bool) {}
    func taken() { detector?.taken() }
    var burstAttacher: (@Sendable (OpaquePointer, UInt32) -> Void)? {
        guard let d = detector else { return nil }
        return { scan, page in d.attachBurst(to: scan, page: page) }
    }

    func start(frame: @escaping @MainActor (Detection) -> Void, failed: @escaping @MainActor () -> Void) {
        guard !stills.isEmpty, detector != nil else { return failed() }
        onFrame = frame
        show()
        if looking { tick() }
    }

    /// About 15 frames a second, each looked at off the main thread as the camera's are.
    private func tick() {
        guard timer == nil, onFrame != nil else { return }
        timer = Timer.scheduledTimer(withTimeInterval: 1.0 / 15, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, self.looking, !self.busy, let detector = self.detector else { return }
                self.busy = true
                if self.swapFrames > 0 { self.swapFrames -= 1 }
                let swapping = CACurrentMediaTime() < self.swapUntil || self.swapFrames > 0, i = self.index % self.stills.count, url = self.stills[i], lumas = self.lumas
                self.queue.async {
                    if lumas.made[i] == nil, let data = try? Data(contentsOf: url), let img = ScanDetect.grey(data) { lumas.made[i] = PageDetector.luma(img) }
                    let l = swapping ? lumas.blank : (lumas.made[i] ?? lumas.blank)
                    let d = l.bytes.withUnsafeBufferPointer { detector.look($0.baseAddress!, len: $0.count, width: l.width, height: l.height, stride: l.width, rotation: 0) }
                    DispatchQueue.main.async {
                        MainActor.assumeIsolated {
                            self.busy = false
                            guard self.looking, d != self.sent else { return }
                            self.sent = d
                            self.onFrame?(d)
                        }
                    }
                }
            }
        }
    }

    func stop() {
        timer?.invalidate()
        timer = nil
    }

    func capture(silent _: Bool, _ done: @escaping @MainActor (Data?) -> Void) {
        let data = try? Data(contentsOf: stills[index % stills.count])
        index += 1
        swapUntil = CACurrentMediaTime() + 0.5
        swapFrames = 6
        show()
        done(data)
    }

    private func show() {
        view.image = UIImage(contentsOfFile: stills[index % stills.count].path)
    }
}
#endif