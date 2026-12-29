import Foundation
import MacDraftCore

/// Brings messages of the Rust code to the main thread. Many at once become one.
final class Relay: ChangeObserver, @unchecked Sendable {
    /// Is called on the main thread.
    @MainActor var action: (() -> Void)?
    private let lock = NSLock()
    private var isScheduled = false

    func changed() {
        lock.lock()
        let isFirst = !isScheduled
        isScheduled = true
        lock.unlock()
        guard isFirst else { return }
        DispatchQueue.main.async {
            self.lock.lock()
            self.isScheduled = false
            self.lock.unlock()
            MainActor.assumeIsolated {
                self.action?()
            }
        }
    }
}
