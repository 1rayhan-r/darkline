// External launch timer for bench/run.py. Spawns a command, then watches the window server for
// the child's first on-screen window (CGWindowListCopyWindowInfo needs no Screen Recording
// permission for this) and timestamps every line the child writes to stderr. Prints JSON lines on
// stdout, all times in epoch milliseconds from the same clock:
//   {"event":"spawn","at":...,"pid":...}
//   {"event":"window","at":...,"w":...,"h":...}          first on-screen window of the child
//   {"event":"line","at":...,"text":"..."}               each stderr line as it arrives
//   {"event":"exit","at":...,"status":...}
//   {"event":"tree","busy_until":...,"cpu_ms":...,"footprint_mb":...,"procs":[...]}   with --tree
// --tree samples CPU time (proc_pid_rusage) of the child, its descendants and processes named
// with --also that started after the spawn (XPC render services such as CGPDFService), every 10
// ms; busy_until is the last moment that tree used more than 25% of a core over 50 ms, a proxy
// for "finished drawing" in apps that report nothing. footprint_mb is their summed physical
// footprint just before the child is stopped. --window-owner NAME watches windows of a process
// with that name instead of the child (for apps started through open(1)).
// stdout and stderr are read together. It kills the child after --timeout seconds, or once a line
// containing each --until (repeatable) has arrived.
//   launch [--timeout S] [--until TEXT]... -- COMMAND ARGS...
import CoreGraphics
import Foundation

func now() -> Double { Date().timeIntervalSince1970 * 1000 }
// One line per event, whole: the stderr reader and the main loop both emit.
let emitLock = NSLock()
func emit(_ d: [String: Any]) {
    var data = try! JSONSerialization.data(withJSONObject: d, options: [.sortedKeys])
    data.append(10)
    emitLock.lock()
    FileHandle.standardOutput.write(data)
    emitLock.unlock()
}

var args = Array(CommandLine.arguments.dropFirst())
var timeout = 5.0
var until: [String] = []
var tree = false
var also: [String] = []
var owner: String? = nil
var killAlso = false
while let a = args.first, a != "--" {
    args.removeFirst()
    if a == "--timeout" { timeout = Double(args.removeFirst())! }
    if a == "--until" { until.append(args.removeFirst()) }
    if a == "--tree" { tree = true }
    if a == "--also" { also.append(args.removeFirst()) }
    if a == "--window-owner" { owner = args.removeFirst() }
    if a == "--kill-also" { killAlso = true }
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

func name(_ p: pid_t) -> String {
    var buf = [CChar](repeating: 0, count: 256)
    proc_name(p, &buf, 256)
    return String(cString: buf)
}
func usage(_ p: pid_t) -> rusage_info_v4? {
    var info = rusage_info_v4()
    let ok = withUnsafeMutablePointer(to: &info) { ptr in
        ptr.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { proc_pid_rusage(p, RUSAGE_INFO_V4, $0) }
    }
    return ok == 0 ? info : nil
}
func children(_ p: pid_t) -> [pid_t] {
    var buf = [pid_t](repeating: 0, count: 512)
    let n = proc_listchildpids(p, &buf, Int32(buf.count * MemoryLayout<pid_t>.size))
    return n > 0 ? Array(buf.prefix(Int(n))) : []
}
var timebase = mach_timebase_info_data_t()
mach_timebase_info(&timebase)
let startAbs = mach_absolute_time()
var extra = Set<pid_t>()
func members() -> [pid_t] {
    var out = [pid]
    var i = 0
    while i < out.count { out += children(out[i]); i += 1 }
    if !also.isEmpty {
        var buf = [pid_t](repeating: 0, count: 8192)
        let n = proc_listallpids(&buf, Int32(buf.count * MemoryLayout<pid_t>.size))
        for p in buf.prefix(Int(max(n, 0))) where !extra.contains(p) && also.contains(name(p)) {
            // Only those started after the spawn.
            if let u = usage(p), u.ri_proc_start_abstime >= startAbs { extra.insert(p) }
        }
        out += extra
    }
    return out
}
func cpuNs(_ ps: [pid_t]) -> Double {
    ps.reduce(0.0) { acc, p in
        guard let u = usage(p) else { return acc }
        return acc + Double(u.ri_user_time + u.ri_system_time) * Double(timebase.numer) / Double(timebase.denom)
    }
}
var samples: [(Double, Double)] = []
var lastSample = 0.0
var lastFoot = 0.0
var peakFoot = 0.0
var footSeries: [(Double, Double)] = []
func footprintMB(_ ps: [pid_t]) -> Double {
    ps.reduce(0.0) { $0 + Double(usage($1)?.ri_phys_footprint ?? 0) } / 1048576
}
while proc.isRunning {
    let t = now()
    if tree && t - lastSample >= 10 {
        lastSample = t
        let ps = members()
        samples.append((t, cpuNs(ps)))
        if t - lastFoot >= 100 {
            lastFoot = t
            let f = footprintMB(ps)
            peakFoot = max(peakFoot, f)
            footSeries.append((t - t0, f))
        }
    }
    if !seen, let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] {
        for w in list where owner != nil ? ((w[kCGWindowOwnerName as String] as? String) == owner && (owner == nil || extra.contains(w[kCGWindowOwnerPID as String] as? Int32 ?? -1) || also.isEmpty)) : (w[kCGWindowOwnerPID as String] as? Int32) == pid {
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
    if seen { usleep(tree ? 5000 : 2000) }
}
if proc.isRunning {
    usleep(150_000) // let the last lines arrive
}
var treeEvent: [String: Any]? = nil
if tree {
    let ps = members()
    let foot = footprintMB(ps)
    // The last 50 ms window in which the tree used more than 25% of a core.
    var busy = t0
    var j = 0
    for i in samples.indices {
        while samples[i].0 - samples[j].0 > 50 { j += 1 }
        let dt = samples[i].0 - samples[j].0
        if dt > 0 && (samples[i].1 - samples[j].1) / 1e6 / dt > 0.25 { busy = samples[i].0 }
    }
    treeEvent = ["event": "tree", "busy_until": busy, "cpu_ms": (samples.last?.1 ?? 0) / 1e6, "footprint_mb": foot,
                 "peak_footprint_mb": max(peakFoot, foot), "footprint_series": footSeries.map { [$0.0, $0.1] },
                 "procs": ps.map { name($0) }]
}
if proc.isRunning { proc.terminate() }
// Apps started through open(1): stop exactly the instances that started after the spawn.
if killAlso { for p in extra { kill(p, SIGTERM) } }
proc.waitUntilExit()
if let e = treeEvent { emit(e) }
emit(["event": "exit", "at": now(), "status": Int(proc.terminationStatus)])
