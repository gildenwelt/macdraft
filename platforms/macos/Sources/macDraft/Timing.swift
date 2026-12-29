import Foundation

/// Measures where time goes, to find what makes the app slow. Only active if macDraft is started
/// with the environment variable `MACDRAFT_TIMING=1`; it writes to
/// `~/Library/Logs/macDraft/timing.log`. Names of kinds, counts and times only: no paths.
enum Timing {
    // Names, not texts for users: they are written so that they need no translation.
    static let isActive = ProcessInfo.processInfo.environment["macdraft_timing".uppercased()] == "1"

    private static let start = DispatchTime.now()
    private static let queue = DispatchQueue(label: "macDraft timing")
    private static let file: FileHandle? = {
        guard isActive else { return nil }
        let library = FileManager.default.urls(for: .libraryDirectory, in: .userDomainMask)
        guard let library = library.first else { return nil }
        let folder = library.appendingPathComponent("logs".capitalized, isDirectory: true)
            .appendingPathComponent("macDraft", isDirectory: true)
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let url = folder.appendingPathComponent("timing.log")
        FileManager.default.createFile(atPath: url.path, contents: nil)
        return try? FileHandle(forWritingTo: url)
    }()

    /// Milliseconds since the start.
    static func now() -> Double {
        // The start is set on first use; it must be read before the time that is measured.
        let begin = Double(start.uptimeNanoseconds)
        return (Double(DispatchTime.now().uptimeNanoseconds) - begin) / 1_000_000
    }

    static func mark(_ text: @autoclosure () -> String) {
        guard isActive else { return }
        let line = String(format: "%10.1f  ", now()) + text() + "\n"
        queue.async { file?.write(Data(line.utf8)) }
    }

    /// Runs `work` and writes how long it took, if at least `least` milliseconds.
    @discardableResult
    static func measure<T>(_ name: @autoclosure () -> String, least: Double = 0, _ work: () -> T)
        -> T
    {
        guard isActive else { return work() }
        let begin = now()
        let result = work()
        let took = now() - begin
        if took >= least {
            mark(name() + String(format: ": %.1f ms", took))
        }
        return result
    }

    private static let lock = NSLock()
    private static var listShown: Double?

    /// A list has been set; the next tile to appear is its first.
    static func awaitFirstTile() {
        guard isActive else { return }
        lock.withLock { listShown = now() }
    }

    static func tileAppeared() {
        guard isActive else { return }
        let shown = lock.withLock {
            defer { listShown = nil }
            return listShown
        }
        if let shown {
            mark(String(format: "first tile appeared %.1f ms after the list", now() - shown))
        }
    }

    /// Previews waiting or being made.
    private static var previews = (waiting: 0, running: 0)

    /// Writes how long a preview waited and took, and how many others there were.
    static func preview(waited: Double, took: Double?) {
        guard isActive else { return }
        let counts = lock.withLock { previews }
        let what = took.map { String(format: "took %.1f ms", $0) } ?? "cancelled"
        mark(
            String(format: "preview waited %.1f ms, ", waited) + what
                + " (\(counts.waiting) waiting, \(counts.running) running)")
    }

    static func previewQueued() {
        guard isActive else { return }
        lock.withLock { previews.waiting += 1 }
    }

    static func previewStarted() {
        guard isActive else { return }
        lock.withLock {
            previews.waiting -= 1
            previews.running += 1
        }
    }

    static func previewEnded(started: Bool) {
        guard isActive else { return }
        lock.withLock {
            if started { previews.running -= 1 } else { previews.waiting -= 1 }
        }
    }

    /// Writes when the main thread does not answer for more than 50 ms.
    static func startWatchdog() {
        guard isActive else { return }
        mark("timing started")
        let thread = Thread {
            while true {
                let asked = now()
                let answered = DispatchSemaphore(value: 0)
                DispatchQueue.main.async { answered.signal() }
                answered.wait()
                let waited = now() - asked
                if waited > 50 {
                    mark(String(format: "main thread blocked for %.0f ms", waited))
                }
                Thread.sleep(forTimeInterval: 0.02)
            }
        }
        thread.name = "macDraft watchdog"
        thread.start()
    }
}
