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
    /// The entries of the export dialog.
    @Published var draft: ExportDraft
    /// A part of the map is being chosen for the export.
    @Published private(set) var isChoosing = false
    @Published var showsPerformance = false {
        didSet { session.setMeasuring(isMeasuring: showsPerformance) }
    }
    /// Changes with every place that is shown, nothing when its mark has faded.
    @Published var mark: Int?

    /// The last choice for each level, so that it can be switched off and on.
    private var lastBelow: [UInt32: UInt32] = [:]
    private let relay: Relay

    /// With the path of its file a map appears as it was left.
    init(content: MapContent, file: String?) {
        let relay = Relay()
        let session = MapSession(
            core: PackLibrary.shared.core, content: content, file: file, observer: relay)
        self.relay = relay
        self.session = session
        let (info, status) = (session.info(), session.status())
        self.info = info
        self.status = status
        draft = ExportDraft(info: info, status: status)
        relay.action = { [weak self] in
            self?.refresh()
        }
    }

    private func refresh() {
        let before = status.revision
        status = session.status()
        if status.revision != before {
            missing = session.missing()
        }
    }

    /// Opens the export dialog with what the window shows.
    func startExport() {
        guard !isChoosing else { return }
        draft = ExportDraft(info: info, status: status)
        showsExport = true
    }

    /// Closes the export dialog until a part of the map is chosen.
    func startChoosing() {
        showsExport = false
        isChoosing = true
        session.startChoosing(area: draft.isCropped ? draft.area : nil)
    }

    /// Back to the dialog. Without an area nothing changes.
    func finishChoosing(_ area: MapArea?) {
        guard isChoosing else { return }
        session.stopChoosing()
        isChoosing = false
        if let area {
            draft.area = area
            draft.isCropped = true
        }
        showsExport = true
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

    /// The level that is visible below the current one.
    var below: UInt32? {
        get { status.below }
        set {
            if let level, let newValue {
                lastBelow[level] = newValue
            }
            session.setBelow(level: newValue)
            // Controls must not jump back until the observer is called.
            refresh()
        }
    }

    var composition: Composition {
        get { status.composition }
        set {
            session.setComposition(composition: newValue)
            refresh()
        }
    }

    /// Whether the current level is lit.
    var light: Bool {
        get { composition.light }
        set { composition.light = newValue }
    }

    /// The level that appears below the current one if the user has not chosen any: the next one in
    /// the list, which starts at the top.
    private var usualBelow: UInt32? {
        guard let at = info.levels.firstIndex(where: { $0.index == level }) else { return nil }
        let others = info.levels[(at + 1)...] + info.levels[..<at].reversed()
        return others.first?.index
    }

    var showsBelow: Bool {
        get { below != nil }
        set { below = newValue ? level.flatMap { lastBelow[$0] } ?? usualBelow : nil }
    }

    /// Missing and unreadable textures. The same one can be both.
    var missingCount: Int {
        missing.reduce(0) { $0 + $1.textures.count } + status.failed.count
    }

    var replacedFontCount: Int { status.missingFonts.count }

    /// Textures that an export of these levels would replace by placeholders.
    func missingCount(on levels: [UInt32]) -> Int {
        let textures = missing.flatMap(\.textures)
        return textures.filter { $0.places.contains { levels.contains($0.level) } }.count
    }

    func reveal(_ place: MissingPlace) {
        session.reveal(place: place)
        mark = place.position == nil ? nil : (mark ?? 0) + 1
    }

    func title(of level: LevelName) -> String {
        level.label.isEmpty ? String(localized: "Level \(Int(level.index))") : level.label
    }
}
