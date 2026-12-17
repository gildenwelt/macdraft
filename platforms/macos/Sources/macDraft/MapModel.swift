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
            self.status = self.session.status()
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

    func title(of level: LevelName) -> String {
        level.label.isEmpty ? String(localized: "Level \(Int(level.index))") : level.label
    }
}
