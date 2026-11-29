import AVFoundation
import ImageIO
import SwiftUI
import UIKit
import Vision

/// A page's words, read by Vision (accurate, the languages it finds), each word's box from the
/// line's: normalised to the page as shown, y down. Off the main thread.
enum ScanText {
    nonisolated static func words(_ image: CGImage) -> [ScanWord] {
        let r = VNRecognizeTextRequest()
        r.recognitionLevel = .accurate
        r.usesLanguageCorrection = true
        r.automaticallyDetectsLanguage = true
        try? VNImageRequestHandler(cgImage: image, orientation: .up).perform([r])
        var out: [ScanWord] = []
        for line in r.results ?? [] {
            guard let c = line.topCandidates(1).first else { continue }
            let s = c.string
            var i = s.startIndex
            // Words as the text has them, split at spaces (their punctuation with them).
            while i < s.endIndex {
                guard let start = s[i...].firstIndex(where: { !$0.isWhitespace }) else { break }
                let end = s[start...].firstIndex(where: \.isWhitespace) ?? s.endIndex
                if let box = try? c.boundingBox(for: start..<end) {
                    let f = { (p: CGPoint) in CGPoint(x: p.x, y: 1 - p.y) }
                    out.append(ScanWord(text: String(s[start..<end]), quad: Quad(points: [f(box.topLeft), f(box.topRight), f(box.bottomRight), f(box.bottomLeft)])))
                }
                i = end
            }
        }
        return out
    }
}

/// A photo for the corner editor.
enum ScanImages {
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
    /// Thumbnails, and the review's larger page, by page: as the core makes them.
    private(set) var thumbs: [UUID: UIImage] = [:]
    private(set) var pictures: [UUID: UIImage] = [:]
    /// Pages whose words are being recognised.
    private(set) var recognising: Set<UUID> = []
    /// Saving: waiting for the last pages' words, then putting them in.
    private(set) var saving = false
    /// Saving failed: the pages are kept.
    var saveFailed = false
    /// A page or a change couldn't be written to the device (said where the guidance is, and in the
    /// review, for a few seconds).
    private(set) var problem = false
    @ObservationIgnored private var problemAt: CFTimeInterval = 0
    @ObservationIgnored private var afterWords: (() -> Void)?
    @ObservationIgnored private let reading = DispatchQueue(label: "scan-words", qos: .utility)
    @ObservationIgnored private(set) var source: ScanSource?
    @ObservationIgnored private var history: [(t: CFTimeInterval, q: Quad)] = []
    @ObservationIgnored private var steadySince: CFTimeInterval?
    @ObservationIgnored private var guidanceAt: CFTimeInterval = 0
    /// Auto waits for another page (the one taken moved away) before it takes again.
    @ObservationIgnored private var armed = true
    @ObservationIgnored private var taken: Quad?
    @ObservationIgnored private let onClose: () -> Void
    @ObservationIgnored private let onSave: (ScanModel, @escaping @MainActor (Bool) -> Void) -> Void

    /// onSave puts the pages where they go (the window: a new document, or into one, open or
    /// opened); its answer says whether they went.
    init(draft: ScanDraft, onClose: @escaping () -> Void, onSave: @escaping (ScanModel, @escaping @MainActor (Bool) -> Void) -> Void) {
        self.draft = draft
        self.onClose = onClose
        self.onSave = onSave
        draft.onFailure = { [weak self] in self?.report() }
        for p in draft.pages { process(p, recognise: p.words == 0) }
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
        if draft.pages.isEmpty { draft.discard() } else { draft.close() }
        onClose()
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
        (source as? CameraSource)?.taken()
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
        draft.add(data, quad: q, exif: ScanDraft.exif(data), replacing: replacing) { [weak self] page in
            guard let self else { return }
            self.capturing = false
            guard let page else { return self.failed() }
            UINotificationFeedbackGenerator().notificationOccurred(.success)
            self.process(page, recognise: true)
            if replacing != nil {
                self.retaking = nil
                self.reviewing = true
            }
        }
    }

    private func failed() {
        capturing = false
        report()
    }

    /// Something wasn't kept: said, with the warning haptic, for four seconds.
    private func report() {
        UINotificationFeedbackGenerator().notificationOccurred(.warning)
        UIAccessibility.post(notification: .announcement, argument: Strings.scanWriteFailed)
        problem = true
        let at = CACurrentMediaTime()
        problemAt = at
        DispatchQueue.main.asyncAfter(deadline: .now() + 4) { if self.problemAt == at { self.problem = false } }
    }

    // MARK: Saving

    /// The pages into their document (one step to undo), or a new PDF in Scans: once the words of
    /// the pages still being read are in (the line under the button counts them).
    func save() {
        guard !saving, !draft.pages.isEmpty else { return }
        saving = true
        saveFailed = false
        whenRead { [weak self] in
            guard let self else { return }
            self.onSave(self) { ok in
                self.saving = false
                // Let go of by the window once the pages are kept for certain (reader.h).
                if !ok {
                    self.saveFailed = true
                    UINotificationFeedbackGenerator().notificationOccurred(.warning)
                }
            }
        }
    }

    /// Of the pages, which is being made searchable now (counted from the first not read yet).
    var readingPage: Int { draft.pages.count - recognising.count + 1 }

    private func whenRead(_ then: @escaping () -> Void) {
        if recognising.isEmpty { then() } else { afterWords = then }
    }

    // MARK: Pages

    func update(_ page: ScanPage) {
        let words = draft.pages.first { $0.id == page.id }.map { $0.corners != page.corners || $0.turns != page.turns } ?? true
        draft.update(page)
        // Cut or turned otherwise, its words are read again.
        process(page, recognise: words)
    }

    func remove(_ page: ScanPage) {
        draft.remove(page.id)
        thumbs[page.id] = nil
        pictures[page.id] = nil
        finishedReading(page.id)
        if draft.pages.isEmpty { reviewing = false }
    }

    func retake(_ page: ScanPage) {
        retaking = draft.pages.firstIndex { $0.id == page.id }
        reviewing = false
    }

    /// The page as it'll go in (the core's processing, off the main thread): its sizes, thumbnail
    /// and larger picture; then (recognise) its words read by Vision, behind, and kept with it.
    private func process(_ page: ScanPage, recognise: Bool) {
        if recognise { recognising.insert(page.id) }
        draft.process(page.id) { [weak self] p, thumb, picture, text in
            guard let self else { return }
            self.thumbs[p.id] = thumb
            self.pictures[p.id] = picture
            guard recognise else { return }
            guard let text else { return self.finishedReading(p.id) }
            let image = Unsendable(text)
            self.reading.async {
                let words = ScanText.words(image.value)
                DispatchQueue.main.async {
                    MainActor.assumeIsolated {
                        self.draft.setWords(p.id, words)
                        self.finishedReading(p.id)
                    }
                }
            }
        }
    }

    private func finishedReading(_ id: UUID) {
        recognising.remove(id)
        if recognising.isEmpty, let then = afterWords {
            afterWords = nil
            then()
        }
    }

    /// The line at the top of the camera: where the pages go.
    var destination: String {
        if let name = draft.target.name, let after = draft.target.after { Strings.scanAfterPage(after + 1, name) } else { Strings.scanNewPdf }
    }
}