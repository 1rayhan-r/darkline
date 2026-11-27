// Watch one app's window with ScreenCaptureKit and log when frames with new content reach the
// screen: the same external measure for every reader (ours included), for scrolling and zoom.
// Needs Screen Recording permission for the process that runs it. JSON lines on stdout, times in
// epoch ms:
//   {"event":"window","at":...,"w":...,"h":...,"title":"..."}
//   {"event":"frame","at":...,"status":"complete","sig":"..."}   status from SCFrameStatus;
//        sig hashes exact pixels on a fine grid, so content changes can be told from repaints
//   {"event":"snap","path":"..."}                                 the last frame as PNG (--snap)
//   observe (--pid PID | --owner NAME) [--seconds S] [--wait S] [--snap FILE.png] [--region X0,Y0,X1,Y1]
import AppKit
import CoreImage
import CoreMedia
import Foundation
import ScreenCaptureKit

func now() -> Double { Date().timeIntervalSince1970 * 1000 }
func emit(_ d: [String: Any]) {
    let data = try! JSONSerialization.data(withJSONObject: d, options: [.sortedKeys])
    FileHandle.standardOutput.write(data)
    FileHandle.standardOutput.write("\n".data(using: .utf8)!)
}

var args = Array(CommandLine.arguments.dropFirst())
var pid: pid_t? = nil
var owner: String? = nil
var seconds = 10.0
var wait = 10.0
var snap: String? = nil
// The part of the window whose pixels the signature covers, as fractions (x0 y0 x1 y1): the
// document area, so sidebars and toolbars repainting don't count as content.
var region: [Double] = [0, 0, 1, 1]
// Stop early once this file exists (the driver's input is done).
var stopFile: String? = nil
while !args.isEmpty {
    let a = args.removeFirst()
    switch a {
    case "--pid": pid = pid_t(args.removeFirst())
    case "--owner": owner = args.removeFirst()
    case "--seconds": seconds = Double(args.removeFirst())!
    case "--wait": wait = Double(args.removeFirst())!
    case "--snap": snap = args.removeFirst()
    case "--stop": stopFile = args.removeFirst()
    case "--region": region = args.removeFirst().split(separator: ",").map { Double($0)! }
    default: break
    }
}

// mach_absolute_time (SCStreamFrameInfo.displayTime) to epoch ms.
var tb = mach_timebase_info_data_t()
mach_timebase_info(&tb)
let machToMs = Double(tb.numer) / Double(tb.denom) / 1e6
let epochAtMach0 = now() - Double(mach_absolute_time()) * machToMs

final class Out: NSObject, SCStreamOutput {
    var last: CVPixelBuffer?
    let ctx = CIContext()
    func stream(_ stream: SCStream, didOutputSampleBuffer sb: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .screen,
              let atts = CMSampleBufferGetSampleAttachmentsArray(sb, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
              let info = atts.first,
              let raw = info[.status] as? Int, let status = SCFrameStatus(rawValue: raw) else { return }
        var at = now()
        if let t = info[.displayTime] as? UInt64 { at = epochAtMach0 + Double(t) * machToMs }
        let name: String
        switch status {
        case .complete: name = "complete"
        case .idle: name = "idle"
        case .blank: name = "blank"
        case .suspended: name = "suspended"
        case .started: name = "started"
        case .stopped: name = "stopped"
        @unknown default: name = "other"
        }
        var sig = ""
        if status == .complete, let pb = CMSampleBufferGetImageBuffer(sb) {
            last = pb
            sig = signature(pb)
        }
        emit(["event": "frame", "at": at, "status": name, "sig": sig])
    }
    func signature(_ pb: CVPixelBuffer) -> String {
        // FNV-1a over exact pixels on a 192x144 grid: a blurry tile turning sharp changes it,
        // an unchanged repaint does not.
        CVPixelBufferLockBaseAddress(pb, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(pb, .readOnly) }
        guard let base = CVPixelBufferGetBaseAddress(pb) else { return "" }
        let w = CVPixelBufferGetWidth(pb), h = CVPixelBufferGetHeight(pb), row = CVPixelBufferGetBytesPerRow(pb)
        let p = base.assumingMemoryBound(to: UInt32.self)
        var hash: UInt64 = 0xcbf29ce484222325
        let (x0, y0) = (Int(region[0] * Double(w)), Int(region[1] * Double(h)))
        let (rw, rh) = (max(1, Int((region[2] - region[0]) * Double(w))), max(1, Int((region[3] - region[1]) * Double(h))))
        for gy in 0..<144 {
            let y = min(h - 1, y0 + (gy * rh + rh / 288) / 144)
            for gx in 0..<192 {
                let x = min(w - 1, x0 + (gx * rw + rw / 384) / 192)
                hash = (hash ^ UInt64(p[y * row / 4 + x] & 0x00ffffff)) &* 0x100000001b3
            }
        }
        return String(hash, radix: 16)
    }
}

let sem = DispatchSemaphore(value: 0)
var window: SCWindow? = nil
let t0 = now()
while window == nil && now() - t0 < wait * 1000 {
    SCShareableContent.getExcludingDesktopWindows(true, onScreenWindowsOnly: true) { content, err in
        if let ws = content?.windows {
            let mine = ws.filter { w in
                guard let app = w.owningApplication, w.frame.width > 300, w.frame.height > 200, w.windowLayer == 0 else { return false }
                if let pid { return app.processID == pid }
                if let owner { return app.applicationName == owner || app.bundleIdentifier == owner }
                return false
            }
            window = mine.max { $0.frame.width * $0.frame.height < $1.frame.width * $1.frame.height }
        } else if let err {
            FileHandle.standardError.write("shareable content: \(err)\n".data(using: .utf8)!)
        }
        sem.signal()
    }
    sem.wait()
    if window == nil { usleep(20_000) }
}
guard let win = window else { emit(["event": "error", "at": now(), "text": "no window"]); exit(1) }
emit(["event": "window", "at": now(), "w": win.frame.width, "h": win.frame.height, "title": win.title ?? ""])

let scale = NSScreen.screens.first { $0.frame.intersects(win.frame) }?.backingScaleFactor ?? 2
let cfg = SCStreamConfiguration()
cfg.width = Int(win.frame.width * scale)
cfg.height = Int(win.frame.height * scale)
cfg.minimumFrameInterval = CMTime(value: 1, timescale: 240)
cfg.queueDepth = 8
cfg.showsCursor = false
cfg.pixelFormat = kCVPixelFormatType_32BGRA
let filter = SCContentFilter(desktopIndependentWindow: win)
let out = Out()
let stream = SCStream(filter: filter, configuration: cfg, delegate: nil)
try! stream.addStreamOutput(out, type: .screen, sampleHandlerQueue: DispatchQueue(label: "frames"))
stream.startCapture { err in
    if let err { emit(["event": "error", "at": now(), "text": "\(err)"]); exit(1) }
}
let until = Date().addingTimeInterval(seconds)
while Date() < until {
    if let f = stopFile, FileManager.default.fileExists(atPath: f) { break }
    Thread.sleep(forTimeInterval: 0.05)
}
stream.stopCapture { _ in sem.signal() }
sem.wait()
if let snap, let pb = out.last {
    let ci = CIImage(cvPixelBuffer: pb)
    if let cg = out.ctx.createCGImage(ci, from: ci.extent) {
        let rep = NSBitmapImageRep(cgImage: cg)
        try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: snap))
        emit(["event": "snap", "path": snap])
    }
}
