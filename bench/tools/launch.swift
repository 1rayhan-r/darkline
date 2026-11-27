// External launch timer for bench/run.py. Spawns a command, then watches the window server for
// the child's first on-screen window (CGWindowListCopyWindowInfo needs no Screen Recording
// permission for this) and timestamps every line the child writes to stderr. Prints JSON lines on
// stdout, all times in epoch milliseconds from the same clock:
//   {"event":"spawn","at":...,"pid":...}
//   {"event":"window","at":...,"w":...,"h":...}          first on-screen window of the child
//   {"event":"line","at":...,"text":"..."}               each stderr line as it arrives
//   {"event":"exit","at":...,"status":...}
// stdout and stderr are read together. It kills the child after --timeout seconds, or once a line
// containing each --until (repeatable) has arrived.
//   launch [--timeout S] [--until TEXT]... -- COMMAND ARGS...
import CoreGraphics
import Foundation

func now() -> Double { Date().timeIntervalSince1970 * 1000 }
func emit(_ d: [String: Any]) {
    let data = try! JSONSerialization.data(withJSONObject: d, options: [.sortedKeys])
    FileHandle.standardOutput.write(data)
    FileHandle.standardOutput.write("\n".data(using: .utf8)!)
}

var args = Array(CommandLine.arguments.dropFirst())
var timeout = 5.0
var until: [String] = []
while let a = args.first, a != "--" {
    args.removeFirst()
    if a == "--timeout" { timeout = Double(args.removeFirst())! }
    if a == "--until" { until.append(args.removeFirst()) }
}
if args.first == "--" { args.removeFirst() }
let waitsForever = until.isEmpty

let proc = Process()
proc.executableURL = URL(fileURLWithPath: args[0])
proc.arguments = Array(args.dropFirst())
let err = Pipe()
proc.standardError = err
proc.standardOutput = err
let lock = NSLock()
var done = false
var buffer = Data()
err.fileHandleForReading.readabilityHandler = { h in
    let chunk = h.availableData
    let at = now()
    if chunk.isEmpty { return }
    lock.lock()
    buffer.append(chunk)
    while let nl = buffer.firstIndex(of: 10) {
        let line = String(decoding: buffer[buffer.startIndex..<nl], as: UTF8.self)
        buffer.removeSubrange(buffer.startIndex...nl)
        emit(["event": "line", "at": at, "text": line])
        until.removeAll { line.contains($0) }
        if until.isEmpty && !waitsForever { done = true }
    }
    lock.unlock()
}
let t0 = now()
try! proc.run()
emit(["event": "spawn", "at": t0, "pid": Int(proc.processIdentifier)])
let pid = proc.processIdentifier
var seen = false
while proc.isRunning {
    let t = now()
    if !seen, let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] {
        for w in list where (w[kCGWindowOwnerPID as String] as? Int32) == pid {
            let b = w[kCGWindowBounds as String] as? [String: Any] ?? [:]
            let alpha = w[kCGWindowAlpha as String] as? Double ?? 1
            let width = b["Width"] as? Double ?? 0
            if width > 100 && alpha > 0 {
                emit(["event": "window", "at": t, "w": width, "h": b["Height"] as? Double ?? 0, "layer": w[kCGWindowLayer as String] as? Int ?? 0])
                seen = true
                break
            }
        }
    }
    lock.lock(); let stop = done; lock.unlock()
    if stop || t - t0 > timeout * 1000 { break }
    if seen { usleep(2000) }
}
if proc.isRunning {
    usleep(150_000) // let the last lines arrive
    proc.terminate()
}
proc.waitUntilExit()
emit(["event": "exit", "at": now(), "status": Int(proc.terminationStatus)])
