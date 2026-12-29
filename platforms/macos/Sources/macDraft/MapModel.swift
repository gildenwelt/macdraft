import Foundation
import MacDraftCore
import SwiftUI

/// A use of the sidebar, chosen in the toolbar (REQ-047).
enum Tool: Hashable {
    /// Show and change what is chosen.
    case selection
    /// Find elements of a kind and place them on the map.
    case library(ElementKind)

    /// In the order of the toolbar, with their names and system symbols. The names are tooltips
    /// and are read out (REQ-020).
    static let all: [(tool: Tool, name: LocalizedStringKey, symbol: String)] = [
        (.selection, "Selection", "slider.horizontal.3"),
        (.library(.objects), "Objects", "cube"),
        (.library(.paths), "Paths", "point.topleft.down.to.point.bottomright.curvepath"),
        (.library(.walls), "Walls", "square.split.bottomrightquarter"),
        (.library(.portals), "Doors", "door.left.hand.open"),
        (.library(.terrain), "Terrain", "mountain.2"),
        (.library(.lights), "Lights", "lightbulb"),
        (.library(.texts), "Texts", "textformat"),
        (.library(.buildings), "Buildings", "building.2"),
        (.library(.caves), "Caves", "circle.dashed"),
        (.library(.water), "Water", "drop"),
        (.library(.materials), "Materials", "paintbrush"),
        (.library(.patterns), "Patterns", "square.grid.3x3"),
        (.library(.roofs), "Roofs", "house"),
        (.library(.prefabs), "Prefabs", "square.on.square.dashed"),
        (.library(.trace), "Trace Image", "photo.on.rectangle"),
    ]

    static func name(of tool: Tool) -> LocalizedStringKey {
        all.first { $0.tool == tool }?.name ?? ""
    }
}

/// One open map. All logic is in the Rust code, this only makes it observable.
@MainActor
final class MapModel: ObservableObject {
    let session: MapSession
    /// Names of levels change with the map (REQ-046).
    @Published private(set) var info: MapInfo
    @Published private(set) var status: SessionStatus
    /// The chosen objects, paths and walls (REQ-018, REQ-022).
    @Published private(set) var selection: ChosenElements
    /// What new objects, paths and walls look like (REQ-020, REQ-023).
    @Published private(set) var brush: Brush
    /// The terrain of the shown level, if it has one (REQ-025).
    @Published private(set) var terrain: TerrainInfo?
    /// Grows with every change of the map.
    @Published private(set) var edits = 0
    /// The picture over the map to draw after (REQ-040).
    @Published private(set) var trace: TraceInfo
    /// Colours that the map offers for objects.
    let palette: [UInt32]
    /// Colours that the map offers for lights (REQ-027).
    let lightPalette: [UInt32]
    /// Gives the keyboard to the map.
    var focusMap: (() -> Void)?
    /// Cell below the pointer.
    @Published var pointer: CellPosition?
    /// Missing textures of the whole map.
    @Published private(set) var missing: [MissingGroup] = []
    /// Missing textures that are replaced by others.
    @Published private(set) var replaced: [ReplacedTexture] = []
    /// The missing texture for which another one is being chosen.
    @Published private(set) var replacing: String?
    /// What the map shows instead of it.
    @Published private(set) var chosen: String?
    /// The list next to the map, or the choice of a texture in its place.
    @Published var showsMissing = false {
        didSet {
            if showsMissing {
                showsSelection = false
                showsLibrary = false
                showsWizard = false
                showsSettings = false
            } else {
                cancelReplacing()
            }
        }
    }
    /// What is chosen, next to the map: the selection tool (REQ-047).
    @Published var showsSelection = false {
        didSet {
            if showsSelection {
                showsMissing = false
                showsLibrary = false
                showsWizard = false
                showsSettings = false
                lastWasSelection = true
            }
            rememberSidebar()
            markLights()
        }
    }
    /// New objects next to the map.
    @Published var showsLibrary = false {
        didSet {
            if showsLibrary {
                showsMissing = false
                showsSelection = false
                showsWizard = false
                showsSettings = false
                lastWasSelection = false
            } else {
                stopPlacing()
                stopPainting()
            }
            if showsLibrary != oldValue {
                applyLibraryKind()
            }
            rememberSidebar()
            markLights()
        }
    }
    /// What the library shows: one of the tools of the toolbar (REQ-047).
    @Published var libraryKind: ElementKind = .objects {
        didSet {
            guard libraryKind != oldValue else { return }
            Timing.mark("switch to \(libraryKind)")
            stopPlacing()
            stopPainting()
            applyLibraryKind()
            PackLibrary.shared.core.setLibraryTool(tool: libraryKind)
        }
    }
    /// Which tool the sidebar shows when it is shown again.
    private var lastWasSelection = false

    /// The tool whose content the sidebar shows; none while it is closed or shows something else.
    var tool: Tool? {
        showsSelection ? .selection : showsLibrary ? .library(libraryKind) : nil
    }

    /// Shows the sidebar with a tool.
    func choose(_ tool: Tool) {
        switch tool {
        case .selection:
            showsSelection = true
        case .library(let kind):
            libraryKind = kind
            showsLibrary = true
        }
    }

    /// The toolbar button: shows the sidebar with the tool used last, or hides whatever it shows.
    var showsSidebar: Bool {
        get { showsInspector }
        set {
            if newValue {
                choose(lastWasSelection ? .selection : .library(libraryKind))
            } else {
                showsInspector = false
            }
        }
    }

    /// Lights are lit while they are placed, a click writes while texts are chosen, and only
    /// elements of the kind of the library are chosen (REQ-028, REQ-030).
    private func applyLibraryKind() {
        let kind: ElementKind? = showsLibrary ? libraryKind : nil
        forceLighting(kind == .lights)
        isWriting = kind == .texts
        setFocus(kind)
    }

    /// The map wizard next to the map (REQ-044).
    @Published var showsWizard = false {
        didSet {
            if showsWizard {
                showsMissing = false
                showsSelection = false
                showsLibrary = false
                showsSettings = false
            }
        }
    }
    /// Settings of the map and its levels next to the map (REQ-046).
    @Published var showsSettings = false {
        didSet {
            if showsSettings {
                showsMissing = false
                showsSelection = false
                showsLibrary = false
                showsWizard = false
            }
        }
    }
    /// Texts are chosen in the library: a click on the map writes one (REQ-028).
    @Published var isWriting = false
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
    /// Whether the buttons for taking back and repeating work.
    @Published private(set) var canUndo = false
    @Published private(set) var canRedo = false
    private let relay: Relay
    private weak var document: MapDocument?

    /// With the path of its file a map appears as it was left.
    init(content: MapContent, file: String?, document: MapDocument) {
        let relay = Relay()
        let session = MapSession(
            core: PackLibrary.shared.core, content: content, file: file, observer: relay)
        self.relay = relay
        self.session = session
        self.document = document
        selection = session.chosen()
        brush = session.brush()
        terrain = session.terrain()
        cave = session.cave()
        water = session.water()
        roofLook = session.roofLook()
        usedMaterials = session.usedMaterials()
        materialSmooth = session.materialSmooth()
        palette = session.palette()
        lightPalette = session.lightPalette()
        trace = session.trace()
        let (info, status) = (session.info(), session.status())
        self.info = info
        self.status = status
        draft = ExportDraft(info: info, status: status)
        relay.action = { [weak self] in
            self?.refresh()
        }
        // The map opens with the tool next to it that was used last.
        libraryKind = PackLibrary.shared.core.libraryTool()
        switch PackLibrary.shared.core.sidebar() {
        case .library: showsLibrary = true
        case .selection:
            showsSelection = true
            lastWasSelection = true
        case .none: break
        }
        applyLibraryKind()
        markLights()
    }

    /// Lights are marked while they can be chosen or placed.
    private func markLights() {
        session.showLights(shown: showsLibrary || showsSelection)
    }

    /// Shows the level lit while lights are being placed, whatever the composition says.
    func forceLighting(_ forced: Bool) {
        session.forceLighting(forced: forced)
    }

    /// After the undo manager has finished with a step.
    func updateUndo() {
        canUndo = document?.undoManager?.canUndo ?? false
        canRedo = document?.undoManager?.canRedo ?? false
    }

    func undo() {
        document?.undoManager?.undo()
    }

    func redo() {
        document?.undoManager?.redo()
    }

    /// Opening and closing the list of missing textures is not remembered.
    private func rememberSidebar() {
        guard !showsMissing else { return }
        let sidebar: Sidebar = showsLibrary ? .library : showsSelection ? .selection : Sidebar.none
        PackLibrary.shared.core.setSidebar(sidebar: sidebar)
    }

    private func refresh() {
        Timing.measure("refresh", least: 5) { refreshNow() }
    }

    private func refreshNow() {
        let before = status
        status = Timing.measure("  status", least: 5) { session.status() }
        if status.revision != before.revision {
            let fresh = session.info()
            if fresh != info {
                info = fresh
            }
            missing = Timing.measure("  missing", least: 5) { session.missing() }
            replaced = Timing.measure("  replaced", least: 5) { session.replaced() }
        }
        if status.revision != before.revision || status.selection != before.selection {
            cave = Timing.measure("  cave", least: 5) { session.cave() }
            water = Timing.measure("  water", least: 5) { session.water() }
            roofLook = Timing.measure("  roofLook", least: 5) { session.roofLook() }
            usedMaterials = Timing.measure("  usedMaterials", least: 5) { session.usedMaterials() }
            materialSmooth = Timing.measure("  materialSmooth", least: 5) {
                session.materialSmooth()
            }
        }
        if status.trace != before.trace {
            trace = session.trace()
        }
        // Escape takes the prefab away without a new selection.
        let prefab = session.chosenPrefab()
        if prefab != self.prefab {
            self.prefab = prefab
        }
        if status.selection != before.selection {
            selection = Timing.measure("  chosen", least: 5) { session.chosen() }
            brush = Timing.measure("  brush", least: 5) { session.brush() }
            terrain = Timing.measure("  terrain", least: 5) { session.terrain() }
        }
    }

    /// Changes the map. If that makes a difference, it can be taken back.
    func edit(_ change: (MapSession) -> Bool) {
        if !isChoosing && change(session) {
            document?.registerChange()
            edits += 1
        }
        // Controls must not jump back until the observer is called.
        refresh()
    }

    /// An object or door is at the pointer, or a path or wall is being drawn.
    var isPlacing: Bool { brush.texture != nil }

    func startPlacing(_ texture: String) {
        guard !isChoosing else { return }
        session.startPlacing(texture: texture)
        refresh()
        focusMap?()
    }

    func stopPlacing() {
        guard isPlacing else { return }
        session.stopPlacing()
        refresh()
    }

    /// The pointer paints a slot of the terrain.
    var isPainting: Bool { terrain?.painting != nil }

    func startPainting(_ slot: Int) {
        guard !isChoosing else { return }
        _ = session.startPainting(slot: UInt32(slot))
        refresh()
        focusMap?()
    }

    func stopPainting() {
        guard isPainting else { return }
        _ = session.stopPainting()
        refresh()
    }

    func changeBrush(_ change: (inout Brush) -> Void) {
        var brush = session.brush()
        change(&brush)
        session.setBrush(brush: brush)
        refresh()
    }

    /// Changes the look of floors, and that of the chosen building (REQ-029).
    func changeFloors(_ change: (inout Brush) -> Void) {
        changeBrush(change)
        edit { $0.restyleBuilding() }
    }

    /// The cave of the shown level (REQ-031).
    @Published private(set) var cave: CaveLook?

    /// The water of the shown level (REQ-032).
    @Published private(set) var water: WaterLook?

    /// The shading of the roofs of the shown level (REQ-036).
    @Published private(set) var roofLook: RoofLook?

    /// Turns scattering of objects on or off (REQ-037).
    func setScattering(_ on: Bool) {
        session.setScattering(on: on)
        refresh()
    }

    /// Chooses an object to scatter, alone or with `add` in addition; `add` takes a chosen one
    /// away.
    func chooseScattered(_ texture: String, add: Bool) {
        session.chooseScattered(texture: texture, add: add)
        refresh()
    }

    /// The file of the prefab at the pointer, and what is known of it (REQ-038).
    @Published private(set) var prefab: String?
    @Published private(set) var prefabNotes: PrefabNotes?
    /// Why the chosen prefab cannot be placed.
    @Published private(set) var prefabProblem: String?

    /// Hangs a prefab at the pointer, or none.
    func choosePrefab(_ file: String?) {
        guard !isChoosing else { return }
        do {
            prefabNotes = try session.choosePrefab(file: file)
            prefabProblem = nil
        } catch {
            prefabNotes = nil
            prefabProblem = prefabMessage(error)
        }
        refresh()
        if file != nil {
            focusMap?()
        }
    }

    /// Makes a prefab of the chosen elements. Returns how many were left out.
    func makePrefab(set: String, name: String) throws -> UInt64 {
        let leftOut = try session.makePrefab(set: set, name: name)
        document?.registerChange()
        edits += 1
        refresh()
        PrefabLibrary.shared.reload()
        return leftOut
    }

    /// Chooses the style of new roofs (REQ-036).
    func setRoofTexture(_ texture: String?) {
        session.setRoofTexture(texture: texture)
        refresh()
    }

    /// Materials of the chosen layer of the shown level, and whether the chosen one is smooth
    /// there (REQ-033).
    @Published private(set) var usedMaterials: [String] = []
    @Published private(set) var materialSmooth: Bool?

    /// Changes the look of new water, and that of the chosen lake (REQ-032).
    func changeWater(_ change: (inout Brush) -> Void) {
        changeBrush(change)
        edit { $0.restyleWater() }
    }

    /// Changes the look of new patterns, and that of the chosen pattern (REQ-034).
    func changePatterns(_ change: (inout Brush) -> Void) {
        changeBrush(change)
        edit { $0.restylePattern() }
    }

    /// The kind the library shows; only elements of that kind are chosen (REQ-030).
    @Published private(set) var focus: ElementKind?

    func setFocus(_ kind: ElementKind?) {
        focus = kind
        session.setFocus(kind: kind)
        refresh()
    }

    /// After a step was taken back or repeated.
    func steppedBack() {
        edits += 1
    }

    var canEdit: Bool { !isChoosing && (selection.count > 0 || selection.portal != nil) }

    /// A door, window or opening is at the pointer.
    var isPlacingPortal: Bool { isPlacing && brush.kind == .portals }

    /// Turns the next door or the chosen one around (REQ-024).
    func turnPortalAround() {
        if isPlacingPortal {
            changeBrush { $0.portalFlip.toggle() }
        } else if let portal = selection.portal {
            edit { $0.setPortal(change: .flip(on: !portal.flip)) }
        }
    }

    var layers: [LayerName] { session.layers() }

    /// For the names of exported images.
    var name: String {
        document?.fileURL?.deletingPathExtension().lastPathComponent ?? "map"
    }

    var showsInspector: Bool {
        get { showsMissing || showsSelection || showsLibrary || showsWizard || showsSettings }
        set {
            if !newValue {
                showsMissing = false
                showsSelection = false
                showsLibrary = false
                showsWizard = false
                showsSettings = false
            }
        }
    }

    /// Starts to choose a texture for a missing one.
    func startReplacing(_ path: String) {
        chosen = replaced.first { $0.path == path }?.chosen
        replacing = path
    }

    /// Shows a texture on the map. It is not kept yet.
    func choose(_ texture: String) {
        guard let replacing else { return }
        chosen = texture
        session.tryReplacement(missing: replacing, chosen: texture)
    }

    func finishReplacing() {
        session.keepReplacement()
        replacing = nil
    }

    func cancelReplacing() {
        guard replacing != nil else { return }
        session.discardReplacement()
        replacing = nil
    }

    /// Shows the placeholder again.
    func resetReplacement(_ path: String) {
        session.tryReplacement(missing: path, chosen: nil)
        session.keepReplacement()
    }

    /// Opens the export dialog with what the window shows.
    /// The sheet for changing the size of the map (REQ-041).
    @Published var showsResize = false

    /// Gives the map another size. The window then shows the new map. Returns why not, if not.
    func resize(top: Int, bottom: Int, left: Int, right: Int) -> String? {
        let content: MapContent
        do {
            content = try session.resized(
                top: Int32(top), bottom: Int32(bottom), left: Int32(left), right: Int32(right))
        } catch ResizeError.Size(let width, let height) {
            return String(localized: "The new size \(Int(width)) × \(Int(height)) cells is not possible.")
        } catch ResizeError.Map(let reason) {
            return reason
        } catch {
            return error.localizedDescription
        }
        showsResize = false
        // The sheet closes first; the window then gets a new model.
        let document = self.document
        DispatchQueue.main.async {
            document?.replaceMap(with: content)
        }
        return nil
    }

    /// Creates, deletes or orders levels; the window then gets the new map (REQ-046). Returns why
    /// it failed.
    func changeLevels(_ change: (MapSession) throws -> ChangedLevels) -> String? {
        let changed: ChangedLevels
        do {
            changed = try change(session)
        } catch LevelChangeError.Failed(let reason) {
            return reason
        } catch {
            return error.localizedDescription
        }
        let document = self.document
        DispatchQueue.main.async {
            document?.replaceLevels(with: changed)
        }
        return nil
    }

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
