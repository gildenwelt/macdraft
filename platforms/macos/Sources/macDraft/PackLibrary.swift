import Foundation
import MacDraftCore

/// The folders with packs, and what all windows share (REQ-002).
@MainActor
final class PackLibrary: ObservableObject {
    static let shared = PackLibrary()

    let core: Core
    @Published private(set) var folders: [PackFolder]
    @Published private(set) var status: PackStatus
    @Published private(set) var packs: [PackInfo] = []
    /// Files with settings that cannot be read or written.
    @Published private(set) var settingsProblems: [String] = []
    /// Objects that the user wants to find again.
    @Published private(set) var favorites: Set<String> = []
    /// Whether objects snap to the grid (REQ-021).
    @Published var snaps = false {
        didSet {
            if snaps != oldValue {
                core.setSnaps(snaps: snaps)
            }
        }
    }
    /// Pack id to the file that the user has chosen for it.
    private var preferred: [String: String]

    private let watcher = FolderWatcher()
    private let relay: Relay

    private init() {
        let relay = Relay()
        let core = Core(
            physicalMemory: ProcessInfo.processInfo.physicalMemory,
            settingsFolder: settingsFolder(), observer: relay)
        if core.hasNewSettings() {
            OldSettings.move(to: core)
        }
        self.relay = relay
        self.core = core
        status = core.packStatus()
        let known = core.packFolders()
        let located = known.map(Self.located)
        folders = located
        preferred = core.preferredPacks()
        settingsProblems = core.settingsProblems()
        favorites = Set(core.favoriteObjects())
        snaps = core.snaps()
        if located != known {
            core.setPackFolders(folders: located)
        }
        relay.action = { [weak self] in
            guard let self else { return }
            self.status = self.core.packStatus()
            if !self.status.isScanning {
                self.packs = self.core.packs()
            }
        }
        watcher.action = { [weak self] in self?.search() }
        watcher.watch(folders.map(\.path))
        search()
    }

    func add(_ urls: [URL]) {
        for url in urls where !folders.contains(where: { $0.path == url.path }) {
            folders.append(PackFolder(path: url.path, bookmark: Self.bookmark(of: url)))
        }
        store()
        search()
    }

    func remove(_ folder: PackFolder) {
        folders.removeAll { $0 == folder }
        store()
        search()
    }

    /// The folders are known, but there is nothing in them.
    var isEmpty: Bool {
        !folders.isEmpty && !status.isScanning && status.packs == 0
    }

    /// Uses this file first for its pack id, or lets the program decide again.
    func prefer(_ pack: PackInfo, _ isPreferred: Bool) {
        preferred[pack.id] = isPreferred ? pack.file : nil
        core.setPreferredPacks(preferred: preferred)
        search()
    }

    /// Looks for new and changed packs. Open maps follow.
    func search() {
        core.setPacks(folders: folders.map(\.path), preferred: Array(preferred.values))
    }

    private func store() {
        watcher.watch(folders.map(\.path))
        core.setPackFolders(folders: folders)
    }

    func setFavorite(_ path: String, _ isFavorite: Bool) {
        core.setFavoriteObject(path: path, isFavorite: isFavorite)
        favorites = Set(core.favoriteObjects())
    }

    func checkSettings() {
        settingsProblems = core.settingsProblems()
    }

    private static func bookmark(of url: URL) -> String? {
        try? url.bookmarkData().base64EncodedString()
    }

    private static func located(_ folder: PackFolder) -> PackFolder {
        var isStale = false
        guard let bookmark = folder.bookmark.flatMap({ Data(base64Encoded: $0) }),
            let url = try? URL(
                resolvingBookmarkData: bookmark, options: [.withoutUI, .withoutMounting],
                bookmarkDataIsStale: &isStale)
        else { return folder }
        return PackFolder(
            path: url.path, bookmark: isStale ? Self.bookmark(of: url) : folder.bookmark)
    }
}

/// Settings that earlier versions kept with those of the system. They are taken over once.
private enum OldSettings {
    private struct Folder: Codable {
        var path: String
        var bookmark: Data?
    }

    static func move(to core: Core) {
        let defaults = UserDefaults.standard
        let stored = defaults.data(forKey: "packFolders")
        if let folders = stored.flatMap({ try? JSONDecoder().decode([Folder].self, from: $0) }) {
            core.setPackFolders(
                folders: folders.map {
                    PackFolder(path: $0.path, bookmark: $0.bookmark?.base64EncodedString())
                })
        }
        if let preferred = defaults.dictionary(forKey: "preferredPacks") as? [String: String] {
            core.setPreferredPacks(preferred: preferred)
        }
        var export = core.exportDefaults()
        if let format = defaults.string(forKey: "exportType") {
            export.format = format
        }
        if let ppi = defaults.object(forKey: "exportPpi") as? Int {
            export.ppi = UInt32(clamping: ppi)
        }
        if let quality = defaults.object(forKey: "exportQuality") as? Double {
            export.quality = UInt8(min(max(quality, 1), 100))
        }
        if let isLossless = defaults.object(forKey: "exportLossless") as? Bool {
            export.lossless = isLossless
        }
        core.setExportDefaults(defaults: export)
    }
}
