import AppKit
import MacDraftCore
import SwiftUI

/// Finds objects, paths, walls, doors, terrain and lights in the packs, and writes texts (REQ-020,
/// REQ-023, REQ-024, REQ-025, REQ-027, REQ-028). A click on an object, door or light puts it at the
/// pointer, a click on a path or wall starts to draw, a click on terrain puts it into the chosen
/// slot. With Texts a click on the map opens a field for typing.
@MainActor
struct ObjectLibrary: View {
    @ObservedObject var model: MapModel
    @ObservedObject private var library = PackLibrary.shared

    @State private var kind = ElementKind.objects
    @State private var scope = ObjectScope.all
    @State private var search = ""
    @State private var pack: String?
    @State private var tag: String?
    @State private var showsTags = false
    @State private var found: TextureChoices?
    @State private var shown: [TextureChoice] = []
    /// What `found` belongs to.
    @State private var loaded: Request?

    private struct Request: Equatable {
        let kind: ElementKind
        let scope: ObjectScope
        let search: String
        let pack: String?
        let tag: String?
        let packs: [String]
        /// Counts what changes the lists, so that they are read again.
        var version: Int

        func isSameSearch(as other: Request?) -> Bool {
            var other = other
            other?.version = version
            return self == other
        }
    }

    init(model: MapModel) {
        self.model = model
    }

    private var request: Request {
        let version =
            switch scope {
            case .all: 0
            case .map, .recent: model.edits
            case .favorites: library.favorites.count
            }
        return Request(
            kind: kind, scope: scope, search: search, pack: pack, tag: tag,
            packs: library.packs.map(\.file), version: version)
    }

    var body: some View {
        VStack(spacing: 0) {
            kindPicker.padding([.horizontal, .top], 12)
            if kind == .texts {
                Spacer()
                ContentUnavailableView(
                    "Texts", systemImage: "textformat",
                    description: Text(
                        "Click beside the texts to write; Return keeps the text, Escape discards it. Click a text to choose and drag it, double-click it to type in it."
                    ))
                Spacer()
            } else {
                filters.padding([.horizontal, .bottom], 12).padding(.top, 8)
                Divider()
                results
            }
            Divider()
            BrushControls(model: model, kind: model.isPlacing ? model.brush.kind : kind)
        }
        .onChange(of: kind) {
            // Other kinds have other packs, and only objects have tags.
            pack = nil
            tag = nil
            model.stopPlacing()
            model.stopPainting()
            model.forceLighting(kind == .lights)
            model.isWriting = kind == .texts
        }
        .onAppear {
            model.forceLighting(kind == .lights)
            model.isWriting = kind == .texts
        }
        .onDisappear {
            model.forceLighting(false)
            model.isWriting = false
        }
        .task(id: request) { await load(request) }
    }

    private var kindPicker: some View {
        Picker("Kind", selection: $kind) {
            Text("Objects").tag(ElementKind.objects)
            Text("Paths").tag(ElementKind.paths)
            Text("Walls").tag(ElementKind.walls)
            Text("Doors").tag(ElementKind.portals)
            Text("Terrain").tag(ElementKind.terrain)
            Text("Lights").tag(ElementKind.lights)
            Text("Texts").tag(ElementKind.texts)
        }
        .pickerStyle(.segmented)
        .labelsHidden()
    }

    private var filters: some View {
        VStack(alignment: .leading, spacing: 8) {
            Picker("Show", selection: $scope) {
                Text("Everything").tag(ObjectScope.all)
                Text("On this map").tag(ObjectScope.map)
                Text("Recently used").tag(ObjectScope.recent)
                Text("Favorites").tag(ObjectScope.favorites)
            }
            TextField("Search by name, folder or pack", text: $search)
                .textFieldStyle(.roundedBorder)
            Picker("Pack", selection: $pack) {
                Text("All packs").tag(String?.none)
                ForEach(found?.packs() ?? [], id: \.id) { pack in
                    Text(verbatim: pack.name).tag(Optional(pack.id))
                }
            }
            if kind == .objects {
                tags
            }
        }
    }

    private var tags: some View {
        HStack {
            Text("Tag")
            Button {
                showsTags = true
            } label: {
                if let tag {
                    Text(verbatim: tag).lineLimit(1)
                } else {
                    Text("All tags")
                }
            }
            .popover(isPresented: $showsTags, arrowEdge: .bottom) {
                TagList(pack: pack, tag: $tag)
            }
            if tag != nil {
                Button("Remove Tag", systemImage: "xmark.circle.fill") { tag = nil }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.borderless)
            }
        }
    }

    @ViewBuilder private var results: some View {
        if let found {
            let count = Int(found.count())
            let lostCount = Int(found.unavailable())
            VStack(spacing: 0) {
                if kind == .portals {
                    openingButton
                }
                if kind == .terrain {
                    TerrainSlots(model: model)
                    Divider()
                }
                if shown.isEmpty {
                    ContentUnavailableView(
                        "No fitting textures", systemImage: "photo.on.rectangle.angled")
                } else {
                    TextureGrid(title: "\(count) textures", choices: found, shown: $shown) { choice in
                        ObjectTile(model: model, choice: choice, kind: kind)
                    }
                }
                if lostCount > 0 {
                    Label("\(lostCount) textures not available", systemImage: "exclamationmark.triangle")
                        .font(.caption)
                        .help("No pack in your folders contains them.")
                        .padding(8)
                }
            }
        } else {
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    /// An opening has no image, so it is not among the textures.
    private var openingButton: some View {
        let opening = openingTexture()
        return Toggle(
            isOn: Binding(
                get: { model.brush.texture == opening },
                set: { on in on ? model.startPlacing(opening) : model.stopPlacing() })
        ) {
            Label("Opening without a Door", systemImage: "rectangle.split.3x1")
                .frame(maxWidth: .infinity)
        }
        .toggleStyle(.button)
        .padding(8)
    }

    private func load(_ request: Request) async {
        // Not for every letter.
        if found != nil {
            try? await Task.sleep(for: .milliseconds(200))
        }
        guard !Task.isCancelled else { return }
        let session = model.session
        let result = await Task.detached {
            session.textures(
                kind: request.kind, scope: request.scope, search: request.search,
                pack: request.pack, tag: request.tag)
        }.value
        guard !Task.isCancelled else { return }
        // The same list must not jump back to its start.
        let known = request.isSameSearch(as: loaded) ? shown.count : 0
        found = result
        loaded = request
        shown = result.part(start: 0, count: UInt64(max(known, textureGridPart)))
    }
}

/// A texture and whether it is a favourite.
@MainActor
private struct ObjectTile: View {
    @ObservedObject var model: MapModel
    @ObservedObject private var library = PackLibrary.shared
    let choice: TextureChoice
    let kind: ElementKind

    @State private var isHovered = false

    init(model: MapModel, choice: TextureChoice, kind: ElementKind) {
        self.model = model
        self.choice = choice
        self.kind = kind
    }

    private var isFavorite: Bool { library.favorites.contains(choice.path) }

    /// Terrain: the texture of the slot being painted.
    private var isChosen: Bool {
        guard kind == .terrain else { return choice.path == model.brush.texture }
        guard let terrain = model.terrain, let slot = terrain.painting.map(Int.init) else {
            return false
        }
        return terrain.slots.indices.contains(slot) && terrain.slots[slot].texture == choice.path
    }

    var body: some View {
        TextureTile(choice: choice, isChosen: isChosen) {
            if kind == .terrain {
                let path = choice.path
                model.edit { $0.paintWith(texture: path) }
                model.focusMap?()
            } else {
                model.startPlacing(choice.path)
            }
        }
        .overlay(alignment: .topTrailing) {
            Button("Favorite", systemImage: isFavorite ? "star.fill" : "star") {
                library.setFavorite(choice.path, !isFavorite)
            }
            .labelStyle(.iconOnly)
            .buttonStyle(.borderless)
            .foregroundStyle(isFavorite ? Color.yellow : Color.secondary)
            .padding(4)
            .opacity(isFavorite || isHovered ? 1 : 0)
        }
        .onHover { isHovered = $0 }
        .contextMenu {
            Button(isFavorite ? "Remove from Favorites" : "Add to Favorites") {
                library.setFavorite(choice.path, !isFavorite)
            }
        }
    }
}

/// There are too many tags for a menu.
@MainActor
private struct TagList: View {
    let pack: String?
    @Binding var tag: String?

    @State private var search = ""
    @State private var tags: [ObjectTag]?
    @Environment(\.dismiss) private var dismiss

    private var fitting: [ObjectTag] {
        let tags = tags ?? []
        return search.isEmpty
            ? tags : tags.filter { $0.name.localizedCaseInsensitiveContains(search) }
    }

    var body: some View {
        VStack(spacing: 0) {
            TextField("Search Tags", text: $search)
                .textFieldStyle(.roundedBorder)
                .padding(8)
            if tags == nil {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                List(fitting, id: \.name) { entry in
                    Button {
                        tag = entry.name
                        dismiss()
                    } label: {
                        HStack {
                            Text(verbatim: entry.name)
                            Spacer()
                            Text(verbatim: "\(entry.count)").foregroundStyle(.secondary)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        .frame(width: 280, height: 360)
        .task(id: pack) {
            let (core, id) = (PackLibrary.shared.core, pack)
            let found = await Task.detached { core.objectTags(pack: id) }.value
            if !Task.isCancelled {
                tags = found
            }
        }
    }
}

/// What the next objects, paths or walls look like.
@MainActor
private struct BrushControls: View {
    @ObservedObject var model: MapModel
    @ObservedObject private var library = PackLibrary.shared
    let kind: ElementKind

    init(model: MapModel, kind: ElementKind) {
        self.model = model
        self.kind = kind
    }

    private var brush: Brush { model.brush }

    var body: some View {
        Form {
            switch kind {
            case .objects: objectControls
            case .paths: pathControls
            case .walls: wallControls
            case .portals: portalControls
            case .terrain: terrainControls
            case .lights: lightControls
            case .texts: textControls
            }
            if kind != .terrain && kind != .texts {
                Toggle("Snap to Grid", isOn: $library.snaps)
            }
            if model.isPlacing {
                HStack {
                    hint.font(.caption).foregroundStyle(.secondary)
                    Spacer()
                    Button("Stop Placing") { model.stopPlacing() }
                }
            }
            if model.isPainting {
                HStack {
                    Text(
                        "Choose a brush, or click a texture to put it into a free one. Hold and drag on the map to paint; Control and the mouse wheel change the size."
                    )
                        .font(.caption).foregroundStyle(.secondary)
                    Spacer()
                    Button("Stop Painting") { model.stopPainting() }
                }
            }
        }
        .padding(12)
    }

    @ViewBuilder private var objectControls: some View {
        NumberField(title: "Angle in degrees", value: brush.rotation, digits: 1, step: 5) { value in
            model.changeBrush { $0.rotation = value }
        }
        NumberField(title: "Size in percent", value: brush.scale * 100, digits: 1, step: 5) { value in
            model.changeBrush { $0.scale = max(value, 1) / 100 }
        }
        layerPicker
        Toggle("Mirrored", isOn: value(\.mirror))
        Toggle("Shadow", isOn: value(\.shadow))
        if brush.isColorable {
            ColorField(palette: model.palette, color: brush.color) { color in
                model.changeBrush { $0.color = color }
            }
        }
    }

    @ViewBuilder private var pathControls: some View {
        NumberField(title: "Width in cells", value: brush.width, digits: 2, step: 0.1) { value in
            model.changeBrush { $0.width = value }
        }
        NumberField(
            title: "Smoothness in percent", value: brush.smoothness * 100, digits: 0, step: 10
        ) { value in
            model.changeBrush { $0.smoothness = value / 100 }
        }
        layerPicker
        Toggle("Fade In at the Start", isOn: value(\.fadeIn))
        Toggle("Fade Out at the End", isOn: value(\.fadeOut))
        Toggle("Narrow at the Start", isOn: value(\.grow))
        Toggle("Narrow at the End", isOn: value(\.shrink))
    }

    @ViewBuilder private var wallControls: some View {
        Picker("Corners", selection: value(\.joint)) { jointOptions { $0 } }
        Toggle("Shadow", isOn: value(\.wallShadow))
        ColorField(palette: model.palette, color: brush.wallColor) { color in
            model.changeBrush { $0.wallColor = color }
        }
    }

    @ViewBuilder private var portalControls: some View {
        Toggle("Closed, Blocks Light", isOn: value(\.portalClosed))
        Toggle("Turned Around", isOn: value(\.portalFlip))
        if brush.texture == openingTexture() {
            NumberField(title: "Width in cells", value: brush.openingWidth, digits: 2, step: 0.5) {
                value in
                model.changeBrush { $0.openingWidth = value }
            }
        }
    }

    @ViewBuilder private var lightControls: some View {
        NumberField(title: "Range in cells", value: brush.lightRange, digits: 1, step: 0.5) { value in
            model.changeBrush { $0.lightRange = value }
        }
        NumberField(title: "Intensity", value: brush.lightIntensity, digits: 1, step: 0.1) { value in
            model.changeBrush { $0.lightIntensity = value }
        }
        NumberField(title: "Angle in degrees", value: brush.rotation, digits: 1, step: 5) { value in
            model.changeBrush { $0.rotation = value }
        }
        Toggle("Casts Shadows", isOn: value(\.lightShadows))
        ColorField(palette: model.lightPalette, color: brush.lightColor) { color in
            model.changeBrush { $0.lightColor = color }
        }
    }

    /// Chosen texts show their values here and take the changes, as in the original. The next
    /// texts look the same.
    private var choosesTexts: Bool {
        let selection = model.selection
        return selection.count > 0 && selection.texts == selection.count
    }

    @ViewBuilder private var textControls: some View {
        let selection = model.selection
        let chosen = choosesTexts
        FontPicker(model: model, font: chosen ? selection.font : brush.textFont) { name in
            if chosen {
                model.edit { $0.setText(change: .font(name: name)) }
            }
            model.changeBrush { $0.textFont = name }
        }
        let size = chosen ? selection.fontSize.map(Double.init) : Double(brush.textSize)
        NumberField(title: "Font size", value: size ?? 32, digits: 0, step: 1) { value in
            let points = Int32(max(8, min(256, value.rounded())))
            if chosen {
                model.edit { $0.setText(change: .size(points: points)) }
            }
            model.changeBrush { $0.textSize = points }
        }
        ColorField(palette: model.palette, color: chosen ? selection.color : brush.textColor) {
            color in
            if chosen {
                model.edit { $0.setColor(color: color) }
            }
            model.changeBrush { $0.textColor = color }
        }
        TextBoxFields(
            palette: model.palette,
            hasBox: chosen ? selection.hasBox : brush.textBox,
            rounded: chosen ? selection.boxRounded : brush.textBoxRounded,
            width: chosen ? selection.boxWidth : brush.textBoxWidth,
            background: chosen ? selection.boxBackground : brush.textBackground,
            border: chosen ? selection.boxBorder : brush.textBorder
        ) { values in
            if chosen {
                let change: TextChange =
                    if let values {
                        .box(
                            rounded: values.rounded, width: values.width,
                            background: values.background, border: values.border)
                    } else {
                        .noBox
                    }
                model.edit { $0.setText(change: change) }
            }
            model.changeBrush { brush in
                brush.textBox = values != nil
                if let values {
                    brush.textBoxRounded = values.rounded
                    brush.textBoxWidth = values.width
                    brush.textBackground = values.background
                    brush.textBorder = values.border
                }
            }
        }
    }

    @ViewBuilder private var terrainControls: some View {
        NumberField(title: "Brush size in cells", value: brush.terrainSize, digits: 0, step: 1) {
            value in
            model.changeBrush { $0.terrainSize = value }
        }
        NumberField(title: "Strength", value: brush.terrainStrength, digits: 1, step: 0.5) { value in
            model.changeBrush { $0.terrainStrength = value }
        }
        if let terrain = model.terrain {
            Toggle("Eight Brushes", isOn: terrainSwitch(.eight, terrain.slots.count == 8))
            Toggle("Smooth Blending", isOn: terrainSwitch(.smooth, terrain.smooth))
            TransitionSlider(model: model, width: terrain.transition)
                .disabled(terrain.smooth)
            Toggle("Terrain Visible", isOn: terrainSwitch(.visible, terrain.visible))
            Button("Fill Level") {
                let slot = UInt32(terrain.painting ?? 0)
                model.edit { $0.fillTerrain(slot: slot) }
            }
            .help("Gives the whole level to the active brush, or to the first one.")
        }
    }

    private func terrainSwitch(_ which: TerrainSwitch, _ isOn: Bool) -> Binding<Bool> {
        Binding(
            get: { isOn },
            set: { on in model.edit { $0.setTerrainSwitch(which: which, on: on) } })
    }

    private var layerPicker: some View {
        Picker("Layer", selection: value(\.layer)) {
            ForEach(model.layers, id: \.number) { layer in
                Text(verbatim: layerTitle(layer)).tag(layer.number)
            }
        }
    }

    private var hint: Text {
        switch kind {
        case .objects:
            Text(
                "Click to place. Control and the mouse wheel change the size, Option and the wheel the angle."
            )
        case .portals:
            Text("Point at a wall and click to place. F turns it around.")
        case .texts:
            Text("Click beside the texts to write; Return keeps the text, Escape discards it. Click a text to choose and drag it, double-click it to type in it.")
        case .lights:
            Text(
                "Click to place. Control and the mouse wheel change the range, Option and the wheel the angle."
            )
        case .paths, .walls, .terrain:
            Text(
                "Each click adds a point. Double-click or Return finishes, a click on the first point closes, Delete removes the last point."
            )
        }
    }

    private func value<Value>(_ path: WritableKeyPath<Brush, Value>) -> Binding<Value> {
        Binding(
            get: { brush[keyPath: path] },
            set: { new in model.changeBrush { $0[keyPath: path] = new } })
    }
}

/// The brushes of the terrain of the shown level (REQ-025). A click activates one; a texture goes into
/// the active brush, or into a free one.
@MainActor
private struct TerrainSlots: View {
    @ObservedObject var model: MapModel

    init(model: MapModel) {
        self.model = model
    }

    var body: some View {
        if let terrain = model.terrain {
            VStack(alignment: .leading, spacing: 2) {
                // Brushes 5 to 8 stand next to 1 to 4, so that the textures keep their room.
                HStack(alignment: .top, spacing: 4) {
                    column(terrain, 0..<min(4, terrain.slots.count))
                    if terrain.slots.count > 4 {
                        column(terrain, 4..<terrain.slots.count)
                    }
                }
                if terrain.isFull && terrain.painting == nil {
                    Text("All brushes are taken. Choose one to replace its texture.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                if !terrain.visible {
                    Text("The terrain of this level is hidden. Show it to paint.")
                        .font(.caption).foregroundStyle(.secondary)
                } else if !terrain.isReadable {
                    Label(
                        "The weights of this level cannot be read. Fill the level to start anew.",
                        systemImage: "exclamationmark.triangle"
                    )
                    .font(.caption)
                }
            }
            .padding(8)
        } else {
            Text("This level has no terrain.")
                .font(.caption).foregroundStyle(.secondary)
                .padding(8)
        }
    }

    private func column(_ terrain: TerrainInfo, _ slots: Range<Int>) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            ForEach(slots, id: \.self) { slot in
                TerrainSlotRow(
                    model: model, slot: slot, entry: terrain.slots[slot],
                    isChosen: terrain.painting.map(Int.init) == slot)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

@MainActor
private struct TerrainSlotRow: View {
    @ObservedObject var model: MapModel
    let slot: Int
    let entry: TerrainSlot
    let isChosen: Bool

    @State private var image: NSImage?

    init(model: MapModel, slot: Int, entry: TerrainSlot, isChosen: Bool) {
        self.model = model
        self.slot = slot
        self.entry = entry
        self.isChosen = isChosen
    }

    var body: some View {
        Button {
            if isChosen {
                model.stopPainting()
            } else {
                model.startPainting(slot)
            }
        } label: {
            HStack(spacing: 8) {
                Group {
                    if let image {
                        Image(nsImage: image).resizable().interpolation(.medium)
                    } else {
                        Rectangle().fill(.quaternary)
                    }
                }
                .frame(width: 28, height: 28)
                .clipShape(RoundedRectangle(cornerRadius: 4))
                VStack(alignment: .leading, spacing: 0) {
                    Text("Brush \(Int(slot + 1))").lineLimit(1)
                    Group {
                        if let texture = entry.texture {
                            Text(verbatim: fileName(texture))
                        } else {
                            Text("No texture")
                        }
                    }
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    if !entry.used && entry.texture != nil {
                        Text("Unused").font(.caption2).foregroundStyle(.tertiary)
                    }
                }
                .layoutPriority(-1)
                Spacer(minLength: 0)
                if isChosen {
                    Image(systemName: "paintbrush.pointed.fill").foregroundStyle(Color.accentColor)
                }
            }
            .padding(.vertical, 2)
            .padding(.horizontal, 6)
            .background(
                isChosen ? Color.accentColor.opacity(0.25) : .clear,
                in: RoundedRectangle(cornerRadius: 5)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(Text(verbatim: entry.texture ?? ""))
        .task(id: entry.texture) {
            image = nil
            guard let path = entry.texture else { return }
            let core = PackLibrary.shared.core
            let data = await Task.detached { core.texturePreview(path: path) }.value
            guard !Task.isCancelled else { return }
            image = data.flatMap(NSImage.init(data:))
        }
    }
}

/// The width of the transition between the strongest textures without smooth blending (DEC-039).
/// While the slider moves, the map only shows it; letting go makes one step.
@MainActor
private struct TransitionSlider: View {
    @ObservedObject var model: MapModel
    let width: Float

    @State private var moved: Double?

    init(model: MapModel, width: Float) {
        self.model = model
        self.width = width
    }

    var body: some View {
        let value = Binding(
            get: { moved ?? Double(width) },
            set: { value in
                moved = value
                model.session.tryTerrainTransition(width: Float(value))
            })
        LabeledContent("Transition") {
            Slider(value: value, in: 0.01...0.5) { isEditing in
                guard !isEditing, let moved else { return }
                model.edit { $0.setTerrainTransition(width: Float(moved)) }
                self.moved = nil
            }
        }
        .help("How far the textures mix where they meet, without smooth blending")
    }
}
