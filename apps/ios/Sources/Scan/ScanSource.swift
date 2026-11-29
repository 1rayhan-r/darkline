import AVFoundation
import ReaderFFI
import CoreImage
import ImageIO
import UIKit
import Vision

/// A frame's page as the detector found it, and whether the picture is too dark to find one.
struct Detection: Sendable {
    var quad: Quad?
    var dark = false
}

/// Where the camera's frames and photos come from: the camera itself, or (debug builds only) still
/// photos standing in for it in the simulator.
@MainActor
protocol ScanSource: AnyObject {
    var preview: UIView { get }
    var hasTorch: Bool { get }
    func setTorch(_ on: Bool)
    /// Starts the frames (each frame's detection to `frame`); `failed` if it can't.
    func start(frame: @escaping @MainActor (Detection) -> Void, failed: @escaping @MainActor () -> Void)
    func stop()
    /// A photo at full resolution (JPEG, its orientation in it); nil if it failed.
    func capture(_ done: @escaping @MainActor (Data?) -> Void)
}

/// Finding the page in a picture: Vision's document segmentation (in the simulator, where its model
/// doesn't run right, giving the whole frame or a strip of it, Vision's rectangle detection in its
/// place), then the core's detector where Vision finds none; the corners from the top left of the
/// picture turned upright.
enum ScanDetect {
    nonisolated static func vision(_ handler: VNImageRequestHandler) -> Quad? {
        #if targetEnvironment(simulator)
        let seg = VNDetectRectanglesRequest()
        seg.minimumAspectRatio = 0.3
        seg.minimumSize = 0.1
        seg.maximumObservations = 1
        #else
        let seg = VNDetectDocumentSegmentationRequest()
        #endif
        try? handler.perform([seg])
        guard let o = seg.results?.first, o.confidence > 0.6 else { return nil }
        let f = { (p: CGPoint) in CGPoint(x: p.x, y: 1 - p.y) }
        return Quad(points: [f(o.topLeft), f(o.topRight), f(o.bottomRight), f(o.bottomLeft)])
    }

    /// The page in a photo (or a still), upright, found at a size detection needs.
    nonisolated static func quad(jpeg: Data) -> Quad? {
        guard let src = CGImageSourceCreateWithData(jpeg as CFData, nil),
              let img = CGImageSourceCreateThumbnailAtIndex(src, 0, [kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true, kCGImageSourceThumbnailMaxPixelSize: 1600] as CFDictionary)
        else { return nil }
        if let q = vision(VNImageRequestHandler(cgImage: img, orientation: .up)) { return q }
        return PageDetector()?.look(img).quad
    }
}

/// The core's page detector (reader_detector_*): the luma plane of a frame about 640 × 480, its
/// smoothing across a camera's frames. One per camera; a fresh one for a single picture.
final class PageDetector: @unchecked Sendable {
    private let ptr: OpaquePointer

    init?() {
        var d: OpaquePointer?
        guard reader_detector_new(&d) == READER_STATUS_OK, let d else { return nil }
        ptr = d
    }

    deinit { reader_detector_free(ptr) }

    /// Forgets what it saw (a page taken: the next is another).
    func reset() { reader_detector_reset(ptr) }

    /// A frame's luma, turned `rotation` degrees from upright.
    func look(_ luma: UnsafePointer<UInt8>, len: Int, width: Int, height: Int, stride: Int, rotation: Int) -> Detection {
        var seen = ReaderSeen()
        guard reader_detector_look(ptr, luma, len, UInt32(width), UInt32(height), UInt32(stride), UInt32(rotation), &seen) == READER_STATUS_OK else { return Detection() }
        return Detection(quad: seen.found != 0 ? Quad(seen.quad) : nil, dark: seen.dark != 0)
    }

    /// A picture, upright: drawn grey at 480 × 640 (or its turn) first.
    func look(_ image: CGImage) -> Detection {
        let k = 640 / CGFloat(max(image.width, image.height))
        let w = max(Int(CGFloat(image.width) * k), 1), h = max(Int(CGFloat(image.height) * k), 1)
        var grey = [UInt8](repeating: 0, count: w * h)
        let drawn = grey.withUnsafeMutableBytes { b -> Bool in
            guard let ctx = CGContext(data: b.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue) else { return false }
            ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
            return true
        }
        guard drawn else { return Detection() }
        return grey.withUnsafeBufferPointer { look($0.baseAddress!, len: $0.count, width: w, height: h, stride: w, rotation: 0) }
    }
}

/// The back camera: a portrait preview, frames for the detector (a frame at a time, late ones
/// dropped, at most 15 a second), full-resolution JPEG photos, the torch.
@MainActor
final class CameraSource: NSObject, ScanSource {
    private let view = PreviewView()
    var preview: UIView { view }
    private let session = AVCaptureSession()
    private let photos = AVCapturePhotoOutput()
    private let frames = AVCaptureVideoDataOutput()
    private let sessionQueue = DispatchQueue(label: "scan-session")
    private let frameQueue = DispatchQueue(label: "scan-frames", qos: .userInitiated)
    private let analyser = FrameAnalyser()

    /// A page taken: the detector starts over for the next.
    func taken() { analyser.reset() }
    private var device: AVCaptureDevice?
    private var takers: [PhotoTaker] = []

    var hasTorch: Bool { device?.hasTorch ?? false }

    func setTorch(_ on: Bool) {
        guard let device, device.hasTorch else { return }
        sessionQueue.async {
            guard (try? device.lockForConfiguration()) != nil else { return }
            device.torchMode = on ? .on : .off
            device.unlockForConfiguration()
        }
    }

    func start(frame: @escaping @MainActor (Detection) -> Void, failed: @escaping @MainActor () -> Void) {
        analyser.onFrame = { d in DispatchQueue.main.async { MainActor.assumeIsolated { frame(d) } } }
        let session = self.session, photos = self.photos, frames = self.frames, analyser = self.analyser, frameQueue = self.frameQueue
        sessionQueue.async {
            if session.inputs.isEmpty {
                session.beginConfiguration()
                session.sessionPreset = .photo
                guard let device = AVCaptureDevice.default(.builtInWideAngleCamera, for: .video, position: .back),
                      let input = try? AVCaptureDeviceInput(device: device), session.canAddInput(input), session.canAddOutput(photos), session.canAddOutput(frames)
                else {
                    session.commitConfiguration()
                    return DispatchQueue.main.async { MainActor.assumeIsolated { failed() } }
                }
                session.addInput(input)
                session.addOutput(photos)
                photos.maxPhotoQualityPrioritization = .quality
                if let largest = device.activeFormat.supportedMaxPhotoDimensions.last { photos.maxPhotoDimensions = largest }
                frames.alwaysDiscardsLateVideoFrames = true
                // Full-range 4:2:0: its first plane is the luma the core's detector reads.
                frames.videoSettings = [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_420YpCbCr8BiPlanarFullRange]
                frames.setSampleBufferDelegate(analyser, queue: frameQueue)
                session.addOutput(frames)
                // Photos come upright (portrait); frames stay as the sensor gives them, Vision told.
                if let c = photos.connection(with: .video), c.isVideoRotationAngleSupported(90) { c.videoRotationAngle = 90 }
                session.commitConfiguration()
                // Made here, configured here only after (the torch): handed to the main thread once.
                let found = Unchecked(device)
                DispatchQueue.main.async {
                    MainActor.assumeIsolated {
                        self.device = found.value
                        self.view.layer.session = self.session
                        self.view.layer.videoGravity = .resizeAspectFill
                        if let c = self.view.layer.connection, c.isVideoRotationAngleSupported(90) { c.videoRotationAngle = 90 }
                    }
                }
            }
            session.startRunning()
        }
    }

    func stop() {
        setTorch(false)
        let session = self.session
        sessionQueue.async { session.stopRunning() }
    }

    func capture(_ done: @escaping @MainActor (Data?) -> Void) {
        let settings = AVCapturePhotoSettings(format: [AVVideoCodecKey: AVVideoCodecType.jpeg])
        settings.maxPhotoDimensions = photos.maxPhotoDimensions
        settings.photoQualityPrioritization = .balanced
        let taker = PhotoTaker { [weak self] data, taker in
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    self?.takers.removeAll { $0 === taker }
                    done(data)
                }
            }
        }
        takers.append(taker)
        photos.capturePhoto(with: settings, delegate: taker)
    }
}

/// A value handed across threads where its type doesn't say it may be, and it's safe as used.
private struct Unchecked<T>: @unchecked Sendable {
    let value: T
    init(_ value: T) { self.value = value }
}

/// The preview: the session's own layer.
final class PreviewView: UIView {
    override class var layerClass: AnyClass { AVCaptureVideoPreviewLayer.self }
    override var layer: AVCaptureVideoPreviewLayer { super.layer as! AVCaptureVideoPreviewLayer }
}

/// Runs the detectors on the camera's frames, on their queue: at most 15 a second.
private final class FrameAnalyser: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate, @unchecked Sendable {
    var onFrame: (@Sendable (Detection) -> Void)?
    private var last: CFTimeInterval = 0
    private let detector = PageDetector()

    func reset() { detector?.reset() }

    func captureOutput(_ output: AVCaptureOutput, didOutput sample: CMSampleBuffer, from connection: AVCaptureConnection) {
        let now = CACurrentMediaTime()
        guard now - last > 1.0 / 15, let buffer = CMSampleBufferGetImageBuffer(sample) else { return }
        last = now
        // The sensor's frames lie on their side: they're turned right (portrait).
        var d = Detection(quad: ScanDetect.vision(VNImageRequestHandler(cvPixelBuffer: buffer, orientation: .right)))
        if d.quad == nil, let detector, CVPixelBufferGetPlaneCount(buffer) > 0 {
            CVPixelBufferLockBaseAddress(buffer, .readOnly)
            if let base = CVPixelBufferGetBaseAddressOfPlane(buffer, 0) {
                let stride = CVPixelBufferGetBytesPerRowOfPlane(buffer, 0), h = CVPixelBufferGetHeightOfPlane(buffer, 0)
                d = detector.look(base.assumingMemoryBound(to: UInt8.self), len: stride * h, width: CVPixelBufferGetWidthOfPlane(buffer, 0), height: h, stride: stride, rotation: 90)
            }
            CVPixelBufferUnlockBaseAddress(buffer, .readOnly)
        }
        if let exif = CMGetAttachment(sample, key: kCGImagePropertyExifDictionary, attachmentModeOut: nil) as? [String: Any],
           let b = exif[kCGImagePropertyExifBrightnessValue as String] as? Double {
            d.dark = d.dark || b < -1.5
        }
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
/// none), with -ScanStills: the JPEGs in Documents/ScanStills, one at a time, as frames (detected
/// as the camera's are) and as the photo a capture takes; each capture moves to the next, with no
/// page in view for half a second between, as a person swapping pages has.
@MainActor
final class StillSource: ScanSource {
    static var enabled: Bool { ProcessInfo.processInfo.arguments.contains("-ScanStills") }

    private let view = UIImageView()
    var preview: UIView { view }
    var hasTorch: Bool { false }
    private let stills: [URL]
    private var index = 0
    private var timer: Timer?
    private var detected: [Int: Quad?] = [:]
    private var swapUntil: CFTimeInterval = 0

    init() {
        let dir = URL.documentsDirectory.appending(path: "ScanStills")
        stills = ((try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil)) ?? []).filter { $0.pathExtension.lowercased() == "jpg" }.sorted { $0.lastPathComponent < $1.lastPathComponent }
        view.contentMode = .scaleAspectFill
        view.clipsToBounds = true
    }

    func setTorch(_ on: Bool) {}

    func start(frame: @escaping @MainActor (Detection) -> Void, failed: @escaping @MainActor () -> Void) {
        guard !stills.isEmpty else { return failed() }
        show()
        timer = Timer.scheduledTimer(withTimeInterval: 1.0 / 15, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                if CACurrentMediaTime() < self.swapUntil { return frame(Detection(quad: nil)) }
                let i = self.index % self.stills.count
                if let q = self.detected[i] { return frame(Detection(quad: q)) }
                self.detected[i] = .some(nil)
                let url = self.stills[i]
                DispatchQueue.global(qos: .userInitiated).async {
                    let q = (try? Data(contentsOf: url)).flatMap { ScanDetect.quad(jpeg: $0) }
                    DispatchQueue.main.async { MainActor.assumeIsolated { self.detected[i] = q } }
                }
            }
        }
    }

    func stop() {
        timer?.invalidate()
        timer = nil
    }

    func capture(_ done: @escaping @MainActor (Data?) -> Void) {
        let data = try? Data(contentsOf: stills[index % stills.count])
        index += 1
        swapUntil = CACurrentMediaTime() + 0.5
        show()
        done(data)
    }

    private func show() {
        view.image = UIImage(contentsOfFile: stills[index % stills.count].path)
    }
}
#endif