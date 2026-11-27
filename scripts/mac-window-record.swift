// Every frame the window server composites for one window, recorded with ScreenCaptureKit (that
// window only, never the screen): each frame's BGRA bytes, copied out at once so no frame is
// dropped, as <out>/f<index>-<ms since start>-<w>x<h>.bgra. ScreenCaptureKit sends a frame only
// when the window changes, so the files are the frames as shown. Used by flicker-check.sh.
//   mac-window-record <window-id> <seconds> <out-dir> [scale, default 0.5 of the backing size]
import AppKit
import CoreImage
import ScreenCaptureKit

let args = CommandLine.arguments
guard args.count >= 4, let wid = UInt32(args[1]), let secs = Double(args[2]) else {
    FileHandle.standardError.write("usage: winrec <window-id> <seconds> <out-dir> [scale]\n".data(using: .utf8)!)
    exit(2)
}
// ScreenCaptureKit needs the window server connection set up first.
_ = NSApplication.shared
let out = URL(fileURLWithPath: args[3])
let scale = args.count > 4 ? Double(args[4]) ?? 0.5 : 0.5
try? FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)

final class Rec: NSObject, SCStreamOutput {
    // Each frame's BGRA bytes are copied out at once (so the capture buffer goes back to the
    // pool) and written raw on another queue: f<index>-<ms>-<w>x<h>.bgra.
    let queue = DispatchQueue(label: "write")
    var n = 0
    let t0 = Date()
    func stream(_ stream: SCStream, didOutputSampleBuffer sb: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .screen, sb.isValid,
              let att = CMSampleBufferGetSampleAttachmentsArray(sb, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
              let raw = att.first?[.status] as? Int, SCFrameStatus(rawValue: raw) == .complete,
              let px = CMSampleBufferGetImageBuffer(sb) else { return }
        let ms = Date().timeIntervalSince(t0) * 1000
        let i = n
        n += 1
        CVPixelBufferLockBaseAddress(px, .readOnly)
        let w = CVPixelBufferGetWidth(px), h = CVPixelBufferGetHeight(px), row = CVPixelBufferGetBytesPerRow(px)
        var data = Data(count: w * h * 4)
        if let base = CVPixelBufferGetBaseAddress(px) {
            data.withUnsafeMutableBytes { dst in
                for y in 0..<h { memcpy(dst.baseAddress! + y * w * 4, base + y * row, w * 4) }
            }
        }
        CVPixelBufferUnlockBaseAddress(px, .readOnly)
        queue.async {
            let url = out.appendingPathComponent(String(format: "f%04d-%08.1f-%dx%d.bgra", i, ms, w, h))
            try? data.write(to: url)
        }
    }
}

let rec = Rec()
let done = DispatchSemaphore(value: 0)
Task {
    do {
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        guard let w = content.windows.first(where: { $0.windowID == wid }) else {
            FileHandle.standardError.write("window \(wid) not on screen\n".data(using: .utf8)!)
            exit(1)
        }
        let filter = SCContentFilter(desktopIndependentWindow: w)
        let cfg = SCStreamConfiguration()
        cfg.width = Int(w.frame.width * 2 * scale)
        cfg.height = Int(w.frame.height * 2 * scale)
        cfg.minimumFrameInterval = CMTime(value: 1, timescale: 120)
        cfg.showsCursor = false
        cfg.queueDepth = 8
        cfg.pixelFormat = kCVPixelFormatType_32BGRA
        let stream = SCStream(filter: filter, configuration: cfg, delegate: nil)
        try stream.addStreamOutput(rec, type: .screen, sampleHandlerQueue: DispatchQueue(label: "frames"))
        try await stream.startCapture()
        try await Task.sleep(nanoseconds: UInt64(secs * 1e9))
        try await stream.stopCapture()
        rec.queue.sync {}
        print("\(rec.n) frames")
        done.signal()
    } catch {
        FileHandle.standardError.write("winrec: \(error)\n".data(using: .utf8)!)
        exit(1)
    }
}
done.wait()
