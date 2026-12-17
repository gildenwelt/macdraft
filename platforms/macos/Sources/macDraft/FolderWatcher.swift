import CoreServices
import Foundation

/// Reports changes in folders and their subfolders.
@MainActor
final class FolderWatcher {
    var action: (() -> Void)?
    private var stream: FSEventStreamRef?

    /// Several changes within this time are reported once. Copying a pack takes a moment.
    private static let delay: CFTimeInterval = 2

    /// Watches these folders instead of the ones before.
    func watch(_ paths: [String]) {
        stop()
        guard !paths.isEmpty else { return }
        // The stream is stopped before this object goes away.
        var context = FSEventStreamContext(
            version: 0, info: Unmanaged.passUnretained(self).toOpaque(),
            retain: nil, release: nil, copyDescription: nil)
        let callback: FSEventStreamCallback = { _, info, _, _, _, _ in
            guard let info else { return }
            let watcher = Unmanaged<FolderWatcher>.fromOpaque(info).takeUnretainedValue()
            // The stream reports on the main queue, see below.
            MainActor.assumeIsolated { watcher.action?() }
        }
        let start = FSEventStreamEventId(kFSEventStreamEventIdSinceNow)
        let flags = FSEventStreamCreateFlags(kFSEventStreamCreateFlagWatchRoot)
        guard
            let stream = FSEventStreamCreate(
                nil, callback, &context, paths as CFArray, start, Self.delay, flags)
        else { return }
        FSEventStreamSetDispatchQueue(stream, .main)
        FSEventStreamStart(stream)
        self.stream = stream
    }

    private func stop() {
        guard let stream else { return }
        FSEventStreamStop(stream)
        FSEventStreamInvalidate(stream)
        FSEventStreamRelease(stream)
        self.stream = nil
    }
}
