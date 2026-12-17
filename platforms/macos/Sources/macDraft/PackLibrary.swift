import Foundation
import MacDraftCore

/// The folders with packs, and what all windows share (REQ-002).
@MainActor
final class PackLibrary: ObservableObject {
    static let shared = PackLibrary()

    struct Folder: Codable, Identifiable, Equatable {
        var path: String
        /// Finds the folder again after it was moved or renamed.
        var bookmark: Data?

        var id: String { path }
    }

    let core: Core
    @Published private(set) var folders: [Folder]
    @Published private(set) var status: PackStatus

    private static let key = "packFolders"
    private let relay: Relay

    private init() {
        let relay = Relay()
        let core = Core(physicalMemory: ProcessInfo.processInfo.physicalMemory, observer: relay)
        self.relay = relay
        self.core = core
        status = core.packStatus()
        let stored = UserDefaults.standard.data(forKey: Self.key)
        let known = stored.flatMap { try? JSONDecoder().decode([Folder].self, from: $0) } ?? []
        folders = known.map(Self.located)
        relay.action = { [weak self] in
            guard let self else { return }
            self.status = self.core.packStatus()
        }
        search()
    }

    func add(_ urls: [URL]) {
        for url in urls where !folders.contains(where: { $0.path == url.path }) {
            folders.append(Folder(path: url.path, bookmark: try? url.bookmarkData()))
        }
        store()
        search()
    }

    func remove(_ folder: Folder) {
        folders.removeAll { $0 == folder }
        store()
        search()
    }

    /// Reads all packs again. Open maps follow.
    func search() {
        core.setPackFolders(folders: folders.map(\.path))
    }

    private func store() {
        UserDefaults.standard.set(try? JSONEncoder().encode(folders), forKey: Self.key)
    }

    private static func located(_ folder: Folder) -> Folder {
        var isStale = false
        guard let bookmark = folder.bookmark,
            let url = try? URL(
                resolvingBookmarkData: bookmark, options: [.withoutUI, .withoutMounting],
                bookmarkDataIsStale: &isStale)
        else { return folder }
        return Folder(path: url.path, bookmark: isStale ? try? url.bookmarkData() : bookmark)
    }
}
