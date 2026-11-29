import AVFoundation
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

/// Finding the page in a picture: Vision's document segmentation (rectangle detection where it
/// finds none, and in the simulator, where segmentation's model doesn't run right: it gives the
/// whole frame or a strip of it), the corners from the top left of the picture as shown.
enum ScanDetect {
    nonisolated static func quad(_ handler: VNImageRequestHandler) -> Quad? {
        let seg = VNDetectDocumentSegmentationRequest()
        let rect = VNDetectRectanglesRequest()
        rect.minimumAspectRatio = 0.3
        rect.minimumSize = 0.2
        rect.maximumObservations = 1
        rect.minimumConfidence = 0.6
        #if !targetEnvironment(simulator)
        try? handler.perform([seg])
        #endif
        let found = seg.results?.first.flatMap { $0.confidence > 0.6 ? $0 : nil } ?? {
            try? handler.perform([rect])
            return rect.results?.first
        }()
        guard let o = found else { return nil }
        let f = { (p: CGPoint) in CGPoint(x: p.x, y: 1 - p.y) }
        return Quad(points: [f(o.topLeft), f(o.topRight), f(o.bottomRight), f(o.bottomLeft)])
    }

    /// The page in a photo, upright, found at a size detection needs (not the full 12 MP).
    nonisolated static func quad(jpeg: Data) -> Quad? {
        guard let src = CGImageSourceCreateWithData(jpeg as CFData, nil),
              let img = CGImageSourceCreateThumbnailAtIndex(src, 0, [kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true, kCGImageSourceThumbnailMaxPixelSize: 1600] as CFDictionary)
        else { return nil }
        return quad(VNImageRequestHandler(cgImage: img, orientation: .up))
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

/// Runs the detector on the camera's frames, on their queue: at most 15 a second.
private final class FrameAnalyser: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate, @unchecked Sendable {
    var onFrame: (@Sendable (Detection) -> Void)?
    private var last: CFTimeInterval = 0

    func captureOutput(_ output: AVCaptureOutput, didOutput sample: CMSampleBuffer, from connection: AVCaptureConnection) {
        let now = CACurrentMediaTime()
        guard now - last > 1.0 / 15, let buffer = CMSampleBufferGetImageBuffer(sample) else { return }
        last = now
        // The sensor's frames lie on their side: Vision is told they're turned right (portrait).
        var d = Detection(quad: ScanDetect.quad(VNImageRequestHandler(cvPixelBuffer: buffer, orientation: .right)))
        if let exif = CMGetAttachment(sample, key: kCGImagePropertyExifDictionary, attachmentModeOut: nil) as? [String: Any],
           let b = exif[kCGImagePropertyExifBrightnessValue as String] as? Double {
            d.dark = b < -1.5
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