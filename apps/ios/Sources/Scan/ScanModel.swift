import AVFoundation
import CoreImage
import CoreImage.CIFilterBuiltins
import SwiftUI
import UIKit

/// A scanned page as it'll look, made from its photo (Core Image: cut at its corners and
/// straightened, turned, grey for Text), off the main thread and kept small: thumbnails and the
/// review's page.
enum ScanImages {
    nonisolated(unsafe) private static let context = CIContext(options: [.cacheIntermediates: false])

    nonisolated static func render(_ url: URL, _ page: ScanPage, maxSide: CGFloat) -> UIImage? {
        guard var img = CIImage(contentsOf: url, options: [.applyOrientationProperty: true]) else { return nil }
        let e = img.extent
        // Core Image's origin is the bottom left.
        let p = page.corners.points.map { CGPoint(x: e.minX + $0.x * e.width, y: e.minY + (1 - $0.y) * e.height) }
        let warp = CIFilter.perspectiveCorrection()
        warp.inputImage = img
        (warp.topLeft, warp.topRight, warp.bottomRight, warp.bottomLeft) = (p[0], p[1], p[2], p[3])
        img = warp.outputImage ?? img
        if page.mode == .text {
            let grey = CIFilter.colorControls()
            grey.inputImage = img
            grey.saturation = 0
            grey.contrast = 1.5
            grey.brightness = 0.08
            img = grey.outputImage ?? img
        }
        for _ in 0..<(page.turns % 4) { img = img.oriented(.right) }
        let k = min(1, maxSide / max(img.extent.width, img.extent.height, 1))
        img = img.transformed(by: CGAffineTransform(scaleX: k, y: k))
        img = img.transformed(by: CGAffineTransform(translationX: -img.extent.minX, y: -img.extent.minY))
        return context.createCGImage(img, from: img.extent).map { UIImage(cgImage: $0) }
    }

    /// The photo itself, upright, at most `maxSide` (the corner editor's).
    nonisolated static func photo(_ url: URL, maxSide: CGFloat) -> UIImage? {
        guard let src = CGImageSourceCreateWithURL(url as CFURL, nil),
              let img = CGImageSourceCreateThumbnailAtIndex(src, 0, [kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true, kCGImageSourceThumbnailMaxPixelSize: maxSide] as CFDictionary)
        else { return nil }
        return UIImage(cgImage: img)
    }
}

/// The camera scanner: the source's frames to an outline, guidance and (Auto) a capture once the
/// page is held steady; captures kept in the draft; the review and the corner editor's state.
@MainActor
@Observable
final class ScanModel: Identifiable {
    enum Access { case asking, allowed, denied, failed }
    enum Guidance {
        case lineUp, holdSteady, found, closer, dark

        var text: String {
            switch self {
            case .lineUp: Strings.lineUpPage
            case .holdSteady: Strings.holdSteady
            case .found: Strings.pageFound
            case .closer: Strings.moveCloser
            case .dark: Strings.tooDark
            }
        }
    }

    let id = UUID()
    let draft: ScanDraft
    private(set) var access = Access.asking
    /// The page found, as drawn; locked once it's been held steady.
    private(set) var quad: Quad?
    private(set) var locked = false
    private(set) var guidance = Guidance.lineUp
    /// Auto's ring round the shutter, closing as the page is held (0...1).
    private(set) var ring: Double = 0
    var auto = true
    var torch = false {
        didSet { source?.setTorch(torch) }
    }
    var reviewing = false
    /// The page whose corners are being moved.
    var cropping: ScanPage?
    /// The page the next capture takes again.
    var retaking: Int?
    private(set) var capturing = false
    /// Thumbnails, and the review's larger page, by page.
    private(set) var thumbs: [UUID: UIImage] = [:]
    private(set) var pictures: [UUID: UIImage] = [:]
    @ObservationIgnored private(set) var source: ScanSource?
    @ObservationIgnored private var history: [(t: CFTimeInterval, q: Quad)] = []
    @ObservationIgnored private var steadySince: CFTimeInterval?
    @ObservationIgnored private var guidanceAt: CFTimeInterval = 0
    /// Auto waits for another page (the one taken moved away) before it takes again.
    @ObservationIgnored private var armed = true
    @ObservationIgnored private var taken: Quad?
    @ObservationIgnored private let onClose: (ScanModel) -> Void

    init(draft: ScanDraft, onClose: @escaping (ScanModel) -> Void) {
        self.draft = draft
        self.onClose = onClose
        for p in draft.pages { render(p) }
        // Resumed with pages: the review first.
        reviewing = !draft.pages.isEmpty
    }

    /// The camera, asked for once (the system's question); the frames start.
    func start() {
        #if DEBUG
        if StillSource.enabled { return run(StillSource()) }
        #endif
        switch AVCaptureDevice.authorizationStatus(for: .video) {
        case .authorized: run(CameraSource())
        case .notDetermined:
            AVCaptureDevice.requestAccess(for: .video) { ok in
                DispatchQueue.main.async { MainActor.assumeIsolated { if ok { self.run(CameraSource()) } else { self.access = .denied } } }
            }
        default: access = .denied
        }
    }

    private func run(_ s: ScanSource) {
        source = s
        access = .allowed
        s.start(frame: { [weak self] in self?.frame($0) }, failed: { [weak self] in self?.access = .failed })
    }

    /// The frames stop (the app in the background, the scanner closed); the draft stays.
    func pause() {
        torch = false
        source?.stop()
    }

    func resume() {
        guard let source else { return }
        source.start(frame: { [weak self] in self?.frame($0) }, failed: { [weak self] in self?.access = .failed })
    }

    func close() {
        pause()
        if draft.pages.isEmpty { draft.discard() }
        onClose(self)
    }

    // MARK: Frames

    private func frame(_ d: Detection) {
        let now = CACurrentMediaTime()
        guard let q = d.quad else {
            withAnimation(.linear(duration: 0.1)) { quad = nil }
            history.removeAll()
            steady(nil)
            armed = true
            return guide(d.dark ? .dark : .lineUp, now)
        }
        withAnimation(.linear(duration: 0.07)) { quad = q }
        history.append((now, q))
        history.removeAll { now - $0.t > 0.5 }
        if let taken, q.distance(to: taken) > 0.12 { armed = true }
        guard q.area > 0.3 else {
            steady(nil)
            return guide(.closer, now)
        }
        let held = history.count >= 4 && history.allSatisfy { $0.q.distance(to: q) < 0.02 }
        steady(held ? (steadySince ?? now) : nil)
        guide(locked ? .found : .holdSteady, now)
        guard auto, armed, !capturing, reviewing == false, let since = steadySince else { return ring = 0 }
        ring = min(1, (now - since) / 0.8)
        if ring >= 1 { capture() }
    }

    private func steady(_ since: CFTimeInterval?) {
        steadySince = since
        if since != nil, !locked {
            locked = true
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
        } else if since == nil {
            locked = false
            ring = 0
        }
    }

    /// One line of guidance, changed at most every 0.7 s, said to VoiceOver as it changes.
    private func guide(_ g: Guidance, _ now: CFTimeInterval) {
        guard g != guidance, now - guidanceAt > 0.7 else { return }
        guidance = g
        guidanceAt = now
        UIAccessibility.post(notification: .announcement, argument: g.text)
    }

    // MARK: Capture

    /// The shutter (always live) or Auto: a photo, its page found again at full resolution (else
    /// the outline's, else most of the photo), kept in the draft before its thumbnail shows.
    func capture() {
        guard !capturing, let source else { return }
        capturing = true
        ring = 0
        armed = false
        taken = quad
        let shown = quad
        source.capture { [weak self] data in
            guard let self else { return }
            guard let data else { return self.failed() }
            DispatchQueue.global(qos: .userInitiated).async {
                let q = ScanDetect.quad(jpeg: data) ?? shown ?? .inset
                DispatchQueue.main.async { MainActor.assumeIsolated { self.keep(data, q) } }
            }
        }
    }

    private func keep(_ data: Data, _ q: Quad) {
        let replacing = retaking
        draft.add(data, quad: q, replacing: replacing) { [weak self] page in
            guard let self else { return }
            self.capturing = false
            guard let page else { return self.failed() }
            UINotificationFeedbackGenerator().notificationOccurred(.success)
            self.render(page)
            if replacing != nil {
                self.retaking = nil
                self.reviewing = true
            }
        }
    }

    private func failed() {
        capturing = false
        UINotificationFeedbackGenerator().notificationOccurred(.warning)
    }

    // MARK: Saving

    /// The pages into their document (one step to undo), or a new PDF in Scans: the core's scan
    /// calls (mobile-scan-ffi), wired when its header lands.
    func save() {}

    // MARK: Pages

    func update(_ page: ScanPage) {
        draft.update(page)
        render(page)
    }

    func remove(_ page: ScanPage) {
        draft.remove(page.id)
        thumbs[page.id] = nil
        pictures[page.id] = nil
        if draft.pages.isEmpty { reviewing = false }
    }

    func retake(_ page: ScanPage) {
        retaking = draft.pages.firstIndex { $0.id == page.id }
        reviewing = false
    }

    /// The page's thumbnail and larger picture, from its photo, off the main thread.
    private func render(_ page: ScanPage) {
        let url = draft.photoURL(page)
        DispatchQueue.global(qos: .userInitiated).async {
            let thumb = ScanImages.render(url, page, maxSide: 240), picture = ScanImages.render(url, page, maxSide: 1400)
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    // Still this page as it is (not one changed since, or gone).
                    guard self.draft.pages.contains(page) else { return }
                    self.thumbs[page.id] = thumb
                    self.pictures[page.id] = picture
                }
            }
        }
    }

    /// The line at the top of the camera: where the pages go.
    var destination: String {
        if let name = draft.target.name, let after = draft.target.after { Strings.scanAfterPage(after + 1, name) } else { Strings.scanNewPdf }
    }
}