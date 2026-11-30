import Foundation
import QuartzCore
import os

/// What the app measures about itself, as signposts and one-line logs (subsystem: the bundle id,
/// category "perf") for the bench repo to read: launch and open to first page, each scroll's hitch
/// ratio, and the memory footprint. With READER_PERF=1 the lines go to stderr too.
@MainActor
enum Perf {
    nonisolated static let subsystem = Bundle.main.bundleIdentifier ?? "reader"
    private static let logger = Logger(subsystem: subsystem, category: "perf")
    private static let signposter = OSSignposter(subsystem: subsystem, category: "perf")
    private static let toStderr = ProcessInfo.processInfo.environment["READER_PERF"] == "1"
    private static var launch: OSSignpostIntervalState?
    private static var launchReported = false

    static func appInit() {
        launch = signposter.beginInterval("launch")
    }

    /// The first page of a document is on screen: its first pixels, then its sharp tiles.
    static func firstPage(sharp: Bool, opened: ContinuousClock.Instant, pages: Int) {
        let open = ms(ContinuousClock.now - opened)
        let kind = sharp ? "sharp" : "pixels"
        signposter.emitEvent("first-page", "\(kind) open \(open) ms")
        var line = "first-page \(kind) open-ms=\(String(format: "%.1f", open)) pages=\(pages)"
        if !launchReported, let start = processStart() {
            let sinceLaunch = (Date().timeIntervalSince1970 - start) * 1000
            line += " launch-ms=\(String(format: "%.1f", sinceLaunch))"
            if sharp {
                launchReported = true
                if let launch { signposter.endInterval("launch", launch) }
            }
        }
        report(line)
    }

    /// Main-thread time the pages' own work took during the scroll being measured, and its longest
    /// single piece (`HitchMeter` reports them).
    static var busy: CFTimeInterval = 0
    static var busiest: CFTimeInterval = 0
    /// Frames of the scroll being measured that showed a page with nothing on it yet.
    static var blankFrames = 0

    /// Runs `f`, counting its time as the pages' main-thread work.
    static func measure<R>(_ f: () -> R) -> R {
        let t0 = CACurrentMediaTime()
        defer {
            let d = CACurrentMediaTime() - t0
            busy += d
            busiest = max(busiest, d)
        }
        return f()
    }

    static func memory(_ label: String) {
        report("memory \(label) footprint-mb=\(String(format: "%.1f", Double(footprint()) / 1_048_576)) threads=\(threads()) cpu-s=\(String(format: "%.2f", cpuSeconds()))")
    }

    /// The process's CPU time so far, user and system.
    static func cpuSeconds() -> Double {
        var u = rusage()
        getrusage(RUSAGE_SELF, &u)
        let t = { (v: timeval) in Double(v.tv_sec) + Double(v.tv_usec) / 1e6 }
        return t(u.ru_utime) + t(u.ru_stime)
    }

    /// The process's threads (render workers that outlive their document show here).
    static func threads() -> Int {
        var list: thread_act_array_t?
        var count: mach_msg_type_number_t = 0
        guard task_threads(mach_task_self_, &list, &count) == KERN_SUCCESS, let list else { return 0 }
        for i in 0..<Int(count) { mach_port_deallocate(mach_task_self_, list[i]) }
        vm_deallocate(mach_task_self_, vm_address_t(UInt(bitPattern: list)), vm_size_t(Int(count) * MemoryLayout<thread_t>.stride))
        return Int(count)
    }

    static func report(_ line: String) {
        logger.log("\(line, privacy: .public)")
        DebugLog.write(line)
        if toStderr { FileHandle.standardError.write(Data((line + "\n").utf8)) }
    }

    private static func ms(_ d: Duration) -> Double {
        Double(d.components.seconds) * 1000 + Double(d.components.attoseconds) / 1e15
    }

    /// When the process started (seconds since 1970), from the kernel.
    private static func processStart() -> Double? {
        var info = kinfo_proc()
        var size = MemoryLayout<kinfo_proc>.stride
        var mib: [Int32] = [CTL_KERN, KERN_PROC, KERN_PROC_PID, getpid()]
        guard sysctl(&mib, 4, &info, &size, nil, 0) == 0 else { return nil }
        let t = info.kp_proc.p_un.__p_starttime
        return Double(t.tv_sec) + Double(t.tv_usec) / 1e6
    }

    /// The process's physical footprint (what the system counts against the app), bytes.
    static func footprint() -> UInt64 {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<integer_t>.size)
        let r = withUnsafeMutablePointer(to: &info) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count) }
        }
        return r == KERN_SUCCESS ? info.phys_footprint : 0
    }
}

/// Measures one scroll gesture (drag and its coast): the hitch ratio, milliseconds of late frames
/// a second, as Apple counts it (each frame's lateness past its target timestamp).
@MainActor
final class HitchMeter {
    private var link: CADisplayLink?
    private var started: CFTimeInterval = 0
    private var lastTarget: CFTimeInterval = 0
    private var hitch: CFTimeInterval = 0
    private var frames = 0
    private var late = 0
    private let signposter = OSSignposter(subsystem: Perf.subsystem, category: "perf")
    private var interval: OSSignpostIntervalState?

    func start() {
        guard link == nil else { return }
        let l = CADisplayLink(target: self, selector: #selector(frame(_:)))
        l.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
        l.add(to: .main, forMode: .common)
        link = l
        started = CACurrentMediaTime()
        lastTarget = 0
        hitch = 0
        frames = 0
        late = 0
        interval = signposter.beginInterval("scroll")
        Perf.busy = 0
        Perf.busiest = 0
        Perf.blankFrames = 0
    }

    @objc private func frame(_ l: CADisplayLink) {
        if lastTarget > 0, l.timestamp > lastTarget + 0.001 {
            hitch += l.timestamp - lastTarget
            late += 1
        }
        lastTarget = l.targetTimestamp
        frames += 1
    }

    func stop(_ label: String) {
        guard let l = link else { return }
        l.invalidate()
        link = nil
        if let interval { signposter.endInterval("scroll", interval) }
        let seconds = CACurrentMediaTime() - started
        guard seconds > 0.2 else { return }
        let ratio = hitch * 1000 / seconds
        Perf.report("scroll \(label) hitch-ms-per-s=\(String(format: "%.2f", ratio)) seconds=\(String(format: "%.2f", seconds)) frames=\(frames) late=\(late) main-ms-per-s=\(String(format: "%.2f", Perf.busy * 1000 / seconds)) main-max-ms=\(String(format: "%.2f", Perf.busiest * 1000)) blank-frames=\(Perf.blankFrames)")
    }
}
