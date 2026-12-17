import Foundation
import MacDraftCore

/// One open map. All logic is in the Rust code, this only makes it observable.
@MainActor
final class MapModel: ObservableObject {
    let session: MapSession
    let info: MapInfo
    @Published private(set) var status: SessionStatus
    /// Cell below the pointer.
    @Published var pointer: CellPosition?
    /// Missing textures of the whole map.
    @Published private(set) var missing: [MissingGroup] = []
    @Published var showsMissing = false
    @Published var showsExport = false
    /// Changes with every place that is shown, nothing when its mark has faded.
    @Published var mark: Int?

    private let relay: Relay

    init(content: MapContent) {
        let relay = Relay()
        let session = MapSession(
            core: PackLibrary.shared.core, content: content, observer: relay)
        self.relay = relay
        self.session = session
        info = session.info()
        status = session.status()
        relay.action = { [weak self] in
            guard let self else { return }
            let before = self.status.revision
            self.status = self.session.status()
            if self.status.revision != before {
                self.missing = self.session.missing()
            }
        }
    }

    var level: UInt32? {
        get { status.level }
        set {
            if let newValue {
                session.selectLevel(index: newValue)
            }
        }
    }

    var grid: Bool {
        get { status.grid }
        set { session.setGrid(grid: newValue) }
    }

    /// Missing and unreadable textures. The same one can be both.
    var missingCount: Int {
        missing.reduce(0) { $0 + $1.textures.count } + status.failed.count
    }

    /// Textures that an export of the level would replace by placeholders.
    func missingCount(on level: UInt32) -> Int {
        let textures = missing.flatMap(\.textures)
        return textures.filter { $0.places.contains { $0.level == level } }.count
    }

    func reveal(_ place: MissingPlace) {
        session.reveal(place: place)
        mark = place.position == nil ? nil : (mark ?? 0) + 1
    }

    func title(of level: LevelName) -> String {
        level.label.isEmpty ? String(localized: "Level \(Int(level.index))") : level.label
    }
}
