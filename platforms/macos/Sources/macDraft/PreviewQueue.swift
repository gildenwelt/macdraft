import Foundation

/// Makes previews of textures and packs on threads of its own, a few at a time (DEC-044).
/// Decoding a large texture takes long; on Swift's shared threads it would hold up everything
/// else, such as the list of the next kind in the library. A preview whose task is cancelled
/// before it starts, because its tile has gone, is not made at all.
final class PreviewQueue: @unchecked Sendable {
    static let shared = PreviewQueue()

    private let queue: OperationQueue = {
        let queue = OperationQueue()
        queue.name = "macDraft previews"
        queue.maxConcurrentOperationCount = 3
        queue.qualityOfService = .userInitiated
        return queue
    }()

    /// The result of `load`, or nothing if the task was cancelled before it started.
    func preview(_ load: @escaping @Sendable () -> Data?) async -> Data? {
        let operation = PreviewOperation(load)
        Timing.previewQueued()
        return await withTaskCancellationHandler {
            await withCheckedContinuation { continuation in
                // Also called for operations that are cancelled before they start.
                operation.completionBlock = { [weak operation] in
                    if let operation {
                        let started = operation.started
                        Timing.previewEnded(started: started != nil)
                        let waited = (started ?? Timing.now()) - operation.queued
                        let took = started.flatMap { start in operation.ended.map { $0 - start } }
                        Timing.preview(waited: waited, took: took)
                    }
                    continuation.resume(returning: operation?.result)
                }
                queue.addOperation(operation)
            }
        } onCancel: {
            operation.cancel()
        }
    }
}

private final class PreviewOperation: Operation, @unchecked Sendable {
    private let load: @Sendable () -> Data?
    /// Written before the operation finishes, read after.
    private(set) var result: Data?

    init(_ load: @escaping @Sendable () -> Data?) {
        self.load = load
    }

    /// For measuring (`Timing`).
    let queued = Timing.now()
    private(set) var started: Double?
    private(set) var ended: Double?

    override func main() {
        if !isCancelled {
            started = Timing.now()
            Timing.previewStarted()
            result = load()
            ended = Timing.now()
        }
    }
}
