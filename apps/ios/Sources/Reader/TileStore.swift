import CoreGraphics
import Foundation
import os

/// Renders page images on a few worker threads, the most urgent first, and keeps them under a byte
/// budget (least recently used out first). Results reach their callbacks on the main thread.
final class TileStore: @unchecked Sendable {
    struct Key: Hashable, Sendable {
        let page: Int
        /// The render scale in 1/64 pixels a point; `TileStore.preview` for a page's preview.
        let level: Int
        let x: Int
        let y: Int
    }

    static let preview = -1

    typealias Done = @MainActor @Sendable (RenderedImage) -> Void

    private struct Job {
        let key: Key
        var priority: Double
        let seq: UInt64
        let work: @Sendable (Cancel) -> RenderedImage?
        var done: [Done]
    }

    private let cond = NSCondition()
    private var pending: [Key: Job] = [:]
    private var running: [Key: (cancel: Cancel, done: [Done])] = [:]
    private var cache: [Key: (image: RenderedImage, used: UInt64)] = [:]
    private var bytes = 0
    private var tick: UInt64 = 0
    private let budget: Int
    private let signposter = OSSignposter(subsystem: Perf.subsystem, category: "render")

    init(budget: Int, workers: Int, name: String) {
        self.budget = budget
        for i in 0..<workers {
            let t = Thread { [weak self] in self?.loop() }
            t.name = "\(name) \(i)"
            t.qualityOfService = .userInitiated
            t.start()
        }
    }

    /// The image for `key` if it's kept (and marks it used).
    func cached(_ key: Key) -> CGImage? {
        cond.lock()
        defer { cond.unlock() }
        guard var e = cache[key] else { return nil }
        tick += 1
        e.used = tick
        cache[key] = e
        return e.image.image
    }

    /// Renders `key` with `work` unless it's kept or already asked for; `priority` lower is sooner
    /// (asking again updates it).
    func request(_ key: Key, priority: Double, work: @escaping @Sendable (Cancel) -> RenderedImage?, done: @escaping Done) {
        cond.lock()
        defer { cond.unlock() }
        if let e = cache[key] {
            let image = e.image
            DispatchQueue.main.async { MainActor.assumeIsolated { done(image) } }
            return
        }
        if running[key] != nil {
            running[key]!.done.append(done)
            return
        }
        tick += 1
        if var j = pending[key] {
            j.priority = priority
            j.done.append(done)
            pending[key] = j
        } else {
            pending[key] = Job(key: key, priority: priority, seq: tick, work: work, done: [done])
            cond.signal()
        }
    }

    /// Drops the work asked for that `keep` no longer wants, and stops it if it's running.
    func cancel(unless keep: (Key) -> Bool) {
        cond.lock()
        defer { cond.unlock() }
        pending = pending.filter { keep($0.key) }
        for (k, r) in running where !keep(k) { r.cancel.cancel() }
    }

    /// Lets go of every kept image `keep` doesn't want (a memory warning).
    func purge(keeping keep: (Key) -> Bool) {
        cond.lock()
        defer { cond.unlock() }
        cache = cache.filter { keep($0.key) }
        bytes = cache.values.reduce(0) { $0 + $1.image.bytes }
    }

    var keptBytes: Int {
        cond.lock()
        defer { cond.unlock() }
        return bytes
    }

    private func loop() {
        while true {
            cond.lock()
            while pending.isEmpty { cond.wait() }
            let job = pending.values.min { ($0.priority, $0.seq) < ($1.priority, $1.seq) }!
            pending[job.key] = nil
            let cancel = Cancel()
            running[job.key] = (cancel, job.done)
            cond.unlock()

            let state = signposter.beginInterval("tile", "page \(job.key.page) level \(job.key.level)")
            let image = job.work(cancel)
            signposter.endInterval("tile", state)

            cond.lock()
            let done = running.removeValue(forKey: job.key)?.done ?? []
            if let image, !cancel.isCancelled {
                tick += 1
                cache[job.key] = (image, tick)
                bytes += image.bytes
                while bytes > budget, let old = cache.min(by: { $0.value.used < $1.value.used }) {
                    cache[old.key] = nil
                    bytes -= old.value.image.bytes
                }
            }
            cond.unlock()
            if let image, !cancel.isCancelled {
                DispatchQueue.main.async { MainActor.assumeIsolated { for d in done { d(image) } } }
            }
        }
    }
}
