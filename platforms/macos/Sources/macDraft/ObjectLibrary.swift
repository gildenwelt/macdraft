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

    @State private var kind = ElementKind.objects

    init(model: MapModel) {
        self.model = model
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
            } else if kind == .water {
                // Water has no textures: it is painted (REQ-032).
                Spacer()
                ContentUnavailableView(
                    "Water", systemImage: "drop",
                    description: Text(
                        "Paint water with the brush or draw it with a shape. Click a lake to choose it and change its look."
                    ))
                Spacer()
            } else if kind == .prefabs {
                // Prefabs are files of their own, not textures (REQ-038).
                PrefabList(model: model)
            } else {
                TextureBrowser(model: model, kind: kind) {
                    if kind == .portals {
                        openingButton
                    }
                    if kind == .terrain {
                        TerrainSlots(model: model)
                        Divider()
                    }
                    if kind == .patterns {
                        noTextureButton
                    }
                } tile: { choice in
                    ObjectTile(model: model, choice: choice, kind: kind)
                }
                if kind == .buildings {
                    // The walls of new floors, and of the chosen building (REQ-029).
                    Divider()
                    Text("Walls").font(.headline)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding([.horizontal, .top], 12)
                    TextureBrowser(model: model, kind: .walls) {
                        noWallButton
                    } tile: { choice in
                        ObjectTile(model: model, choice: choice, kind: .walls, forFloors: true)
                    }
                }
            }
            Divider()
            BrushControls(model: model, kind: model.isPlacing ? model.brush.kind : kind)
        }
        .onChange(of: kind) {
            Timing.mark("switch to \(kind)")
            Timing.measure("  stopPlacing") { model.stopPlacing() }
            Timing.measure("  stopPainting") { model.stopPainting() }
            Timing.measure("  forceLighting") { model.forceLighting(kind == .lights) }
            model.isWriting = kind == .texts
            Timing.measure("  setFocus") { model.setFocus(kind) }
            Timing.mark("switch handled")
        }
        .onAppear {
            model.forceLighting(kind == .lights)
            model.isWriting = kind == .texts
            model.setFocus(kind)
        }
        .onDisappear {
            model.forceLighting(false)
            model.isWriting = false
            model.setFocus(nil)
        }
    }

    /// The kinds with their names and system symbols. The names are tooltips and are read out
    /// (REQ-020).
    private static let kinds: [(kind: ElementKind, name: LocalizedStringKey, symbol: String)] = [
        (.objects, "Objects", "cube"),
        (.paths, "Paths", "point.topleft.down.to.point.bottomright.curvepath"),
        (.walls, "Walls", "square.split.bottomrightquarter"),
        (.portals, "Doors", "door.left.hand.open"),
        (.terrain, "Terrain", "mountain.2"),
        (.lights, "Lights", "lightbulb"),
        (.texts, "Texts", "textformat"),
        (.buildings, "Buildings", "building.2"),
        (.caves, "Caves", "circle.dashed"),
        (.water, "Water", "drop"),
        (.materials, "Materials", "paintbrush"),
        (.patterns, "Patterns", "square.grid.3x3"),
        (.roofs, "Roofs", "house"),
        (.prefabs, "Prefabs", "square.on.square.dashed"),
    ]

    /// Symbols only, so that every kind fits the sidebar; the shown kind is named below.
    private var kindPicker: some View {
        VStack(spacing: 4) {
            Picker("Kind", selection: $kind) {
                ForEach(Self.kinds, id: \.kind) { entry in
                    Label(entry.name, systemImage: entry.symbol)
                        .labelStyle(.iconOnly)
                        .help(entry.name)
                        .tag(entry.kind)
                }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            if let entry = Self.kinds.first(where: { $0.kind == kind }) {
                Text(entry.name)
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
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

    /// Patterns of a plain colour (REQ-034).
    private var noTextureButton: some View {
        Toggle(
            isOn: Binding(
                get: { model.brush.patternTexture == nil },
                set: { on in
                    if on {
                        model.edit { $0.setPatternTexture(texture: nil) }
                    }
                })
        ) {
            Label("No Texture", systemImage: "square.fill").frame(maxWidth: .infinity)
        }
        .toggleStyle(.button)
        .padding(8)
    }

    /// Floors without walls (REQ-029).
    private var noWallButton: some View {
        Toggle(
            isOn: Binding(
                get: { model.brush.floorWall == nil },
                set: { on in
                    if on {
                        model.changeFloors { $0.floorWall = nil }
                    }
                })
        ) {
            Label("No Wall", systemImage: "nosign").frame(maxWidth: .infinity)
        }
        .toggleStyle(.button)
        .padding(8)
    }
}

/// A texture and whether it is a favourite.
@MainActor
private struct ObjectTile: View {
    @ObservedObject var model: MapModel
    @ObservedObject private var library = PackLibrary.shared
    let choice: TextureChoice
    let kind: ElementKind
    /// A wall for floors, which does not start drawing walls (REQ-029).
    let forFloors: Bool

    @State private var isHovered = false

    init(model: MapModel, choice: TextureChoice, kind: ElementKind, forFloors: Bool = false) {
        self.model = model
        self.choice = choice
        self.kind = kind
        self.forFloors = forFloors
    }

    private var isFavorite: Bool { library.favorites.contains(choice.path) }

    /// Materials the chosen layer of the level has (REQ-033).
    private var isMarked: Bool {
        kind == .materials && model.usedMaterials.contains(choice.path)
    }

    /// Objects are scattered (REQ-037).
    private var scatters: Bool { kind == .objects && model.brush.scattering && !forFloors }

    /// Terrain: the texture of the slot being painted.
    private var isChosen: Bool {
        if forFloors {
            return choice.path == model.brush.floorWall
        }
        if kind == .caves {
            return choice.path == model.cave?.texture
        }
        if kind == .patterns {
            return choice.path == model.brush.patternTexture
        }
        if kind == .roofs {
            return choice.path == model.brush.roofTexture
        }
        if kind == .objects && model.brush.scattering {
            return model.brush.scatterTextures.contains(choice.path)
        }
        guard kind == .terrain else { return choice.path == model.brush.texture }
        guard let terrain = model.terrain, let slot = terrain.painting.map(Int.init) else {
            return false
        }
        return terrain.slots.indices.contains(slot) && terrain.slots[slot].texture == choice.path
    }

    var body: some View {
        TextureTile(choice: choice, isChosen: isChosen, isMarked: isMarked) {
            if forFloors {
                let path = choice.path
                model.changeFloors { $0.floorWall = path }
            } else if kind == .caves {
                // Caves are painted; a texture is that of the cave of the level (REQ-031).
                let path = choice.path
                model.edit { $0.setCaveTexture(texture: path) }
            } else if kind == .patterns {
                // Patterns are drawn; a chosen one takes on the texture (REQ-034).
                let path = choice.path
                model.edit { $0.setPatternTexture(texture: path) }
            } else if kind == .roofs {
                // Roofs are drawn with the chosen style (REQ-036).
                model.setRoofTexture(choice.path)
            } else if kind == .objects && model.brush.scattering {
                // A click scatters this object alone (REQ-037).
                model.chooseScattered(choice.path, add: false)
            } else if kind == .terrain {
                let path = choice.path
                model.edit { $0.paintWith(texture: path) }
                model.focusMap?()
            } else {
                model.startPlacing(choice.path)
                if kind == .buildings {
                    // A chosen building takes on the tileset.
                    model.edit { $0.restyleBuilding() }
                }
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
        .overlay(alignment: .topLeading) {
            if scatters {
                // Adds the object to those scattered, or takes it away (REQ-037).
                Button(
                    isChosen ? "Do Not Scatter" : "Scatter Too",
                    systemImage: isChosen ? "checkmark.circle.fill" : "plus.circle"
                ) {
                    model.chooseScattered(choice.path, add: true)
                }
                .labelStyle(.iconOnly)
                .buttonStyle(.borderless)
                .foregroundStyle(isChosen ? Color.accentColor : Color.secondary)
                .padding(4)
            }
        }
        .overlay {
            if scatters {
                let (model, path) = (model, choice.path)
                CommandClick { model.chooseScattered(path, add: true) }
            }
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
struct TagList: View {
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
    /// The shading of roofs while a slider moves.
    @State private var roofDraft: RoofLook?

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
            case .buildings: buildingControls
            case .caves: caveControls
            case .water: waterControls
            case .materials: materialControls
            case .patterns: patternControls
            case .roofs: roofControls
            case .prefabs: EmptyView()
            }
            if kind != .terrain && kind != .texts && kind != .caves && kind != .materials {
                Toggle("Snap to Grid", isOn: $library.snaps)
            }
            if model.isPlacing || [.buildings, .caves, .water, .patterns, .roofs, .prefabs].contains(kind) {
                HStack {
                    hint.font(.caption).foregroundStyle(.secondary)
                    Spacer()
                    if model.isPlacing {
                        Button("Stop Placing") { model.stopPlacing() }
                    } else if kind == .prefabs && model.prefab != nil {
                        Button("Stop Placing") { model.choosePrefab(nil) }
                    }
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
        Picker(
            "Mode",
            selection: Binding(get: { brush.scattering }, set: { on in model.setScattering(on) })
        ) {
            Text("Place").tag(false)
            Text("Scatter").tag(true)
        }
        .pickerStyle(.segmented)
        if brush.scattering {
            scatterControls
        } else {
            placeControls
        }
    }

    /// Ranges, spread and colours are kept; layer and shadow are those of placed objects
    /// (REQ-037).
    @ViewBuilder private var scatterControls: some View {
        let count = brush.scatterTextures.count
        Text("\(count) objects chosen")
            .font(.caption)
            .foregroundStyle(.secondary)
        Picker("Sorting", selection: value(\.scatterUnder)) {
            Text("Over").tag(false)
            Text("Under").tag(true)
        }
        .pickerStyle(.segmented)
        rangeField("Angle", from: \.scatterRotationFrom, to: \.scatterRotationTo, in: -180...180)
        rangeField("Size", from: \.scatterScaleFrom, to: \.scatterScaleTo, in: 0.1...4)
        LabeledContent("Spread") {
            let spread = Binding(
                get: { brush.scatterSpread },
                set: { new in model.changeBrush { $0.scatterSpread = (new * 100).rounded() / 100 } })
            // No step: a step becomes a tick mark each (DEC-045).
            Slider(value: spread, in: -1...4)
            Text(verbatim: String(format: "%.2f", brush.scatterSpread))
                .monospacedDigit()
        }
        layerPicker
        Toggle("Shadow", isOn: value(\.shadow))
        ColorField("Add or Remove a Color", palette: model.palette, color: nil) { color in
            model.changeBrush { brush in
                if let at = brush.scatterColors.firstIndex(of: color) {
                    brush.scatterColors.remove(at: at)
                } else {
                    brush.scatterColors.append(color)
                }
            }
        }
        if !brush.scatterColors.isEmpty {
            HStack(spacing: 4) {
                ForEach(Array(brush.scatterColors.enumerated()), id: \.offset) { _, color in
                    RoundedRectangle(cornerRadius: 3)
                        .fill(ColorField.color(color))
                        .frame(width: 18, height: 18)
                }
                Spacer()
                Button("Clear Colors") { model.changeBrush { $0.scatterColors = [] } }
            }
        }
    }

    /// Two numbers that a random value lies between.
    private func rangeField(
        _ title: LocalizedStringKey, from: WritableKeyPath<Brush, Double>,
        to: WritableKeyPath<Brush, Double>, in range: ClosedRange<Double>
    ) -> some View {
        LabeledContent(title) {
            HStack {
                NumberField(title: "From", value: brush[keyPath: from], digits: 2, step: 0.1) {
                    value in
                    model.changeBrush { $0[keyPath: from] = min(max(value, range.lowerBound), range.upperBound) }
                }
                NumberField(title: "To", value: brush[keyPath: to], digits: 2, step: 0.1) {
                    value in
                    model.changeBrush { $0[keyPath: to] = min(max(value, range.lowerBound), range.upperBound) }
                }
            }
        }
    }

    @ViewBuilder private var placeControls: some View {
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

    /// The chosen building takes every change but that of the shape.
    @ViewBuilder private var buildingControls: some View {
        Picker("Shape", selection: value(\.floorShape)) {
            Text("Rectangle").tag(FloorShape.rectangle)
            Text("Ellipse").tag(FloorShape.ellipse)
            Text("Polygon").tag(FloorShape.polygon)
        }
        .pickerStyle(.segmented)
        ColorField("Floor Color", palette: model.palette, color: brush.floorColor) { color in
            model.changeFloors { $0.floorColor = color }
        }
        if brush.floorWall != nil {
            ColorField("Wall Color", palette: model.palette, color: brush.floorWallColor) { color in
                model.changeFloors { $0.floorWallColor = color }
            }
            Toggle(
                "Bevelled Corners",
                isOn: Binding(
                    get: { brush.floorBevel },
                    set: { on in model.changeFloors { $0.floorBevel = on } }))
        }
    }

    /// The size and mode of the brush are kept; the colours are those of the cave of the level.
    @ViewBuilder private var caveControls: some View {
        Picker("Size", selection: value(\.caveSize)) {
            ForEach(0..<5) { size in
                Text(verbatim: "\(size + 1)").tag(UInt32(size))
            }
        }
        .pickerStyle(.segmented)
        Picker("Mode", selection: value(\.caveBlast)) {
            Text("Dig").tag(false)
            Text("Blast Open").tag(true)
        }
        .pickerStyle(.segmented)
        if let cave = model.cave {
            ColorField("Ground Color", palette: model.palette, color: cave.groundColor) { color in
                model.edit { $0.setCaveColors(ground: color, wall: cave.wallColor) }
            }
            ColorField("Wall Color", palette: model.palette, color: cave.wallColor) { color in
                model.edit { $0.setCaveColors(ground: cave.groundColor, wall: color) }
            }
        }
        Toggle("Show Blasted Areas", isOn: value(\.caveShowsBlasted))
    }

    /// Size and layer are kept. Smooth is that of the material in the layer if it has it, and
    /// that of new ones otherwise (REQ-033).
    @ViewBuilder private var materialControls: some View {
        Picker("Size", selection: value(\.materialSize)) {
            ForEach(0..<5) { size in
                Text(verbatim: "\(size + 1)").tag(UInt32(size))
            }
        }
        .pickerStyle(.segmented)
        Picker("Layer", selection: value(\.materialLayer)) {
            ForEach(model.layers, id: \.number) { layer in
                Text(verbatim: layerTitle(layer)).tag(layer.number)
            }
        }
        Toggle(
            "Smooth",
            isOn: Binding(
                get: { model.materialSmooth ?? brush.materialSmooth },
                set: { on in model.edit { $0.setMaterialSmooth(on: on) } }))
    }

    /// Everything is kept; the chosen pattern takes every change of the look, but not the shape
    /// and the layer (REQ-034).
    @ViewBuilder private var patternControls: some View {
        Picker("Shape", selection: value(\.patternForm)) {
            Text("Rectangle").tag(PatternForm.rectangle)
            Text("Ellipse").tag(PatternForm.ellipse)
            Text("Polygon").tag(PatternForm.polygon)
        }
        .pickerStyle(.segmented)
        ColorField(palette: model.palette, color: brush.patternColor) { color in
            model.changePatterns { $0.patternColor = color }
        }
        LabeledContent("Rotation") {
            // While the slider moves only the brush changes; letting go changes the chosen pattern.
            let rotation = Binding(
                get: { brush.patternRotation },
                set: { new in model.changeBrush { $0.patternRotation = (new * 10).rounded() / 10 } })
            // No step: on macOS a step becomes a tick mark each, and 3,601 of them took
            // seconds to lay out. The binding rounds to tenths instead.
            Slider(value: rotation, in: -180...180) { isEditing in
                if !isEditing {
                    model.edit { $0.restylePattern() }
                }
            }
            Text(verbatim: String(format: "%.1f°", brush.patternRotation))
                .monospacedDigit()
        }
        .disabled(brush.patternTexture == nil)
        Toggle(
            "Outline",
            isOn: Binding(
                get: { brush.patternOutline },
                set: { on in model.changePatterns { $0.patternOutline = on } }))
        Picker("Layer", selection: value(\.patternLayer)) {
            ForEach(model.layers, id: \.number) { layer in
                Text(verbatim: layerTitle(layer)).tag(layer.number)
            }
        }
    }

    /// Everything is kept. The shading belongs to the level: it changes all of its roofs, and
    /// letting go of a slider is one step that can be taken back (REQ-036).
    @ViewBuilder private var roofControls: some View {
        Picker("Mode", selection: value(\.roofDrawing)) {
            Text("Box").tag(RoofDrawing.box)
            Text("Ridge").tag(RoofDrawing.ridge)
        }
        .pickerStyle(.segmented)
        Picker("Sorting", selection: value(\.roofUnder)) {
            Text("Over").tag(false)
            Text("Under").tag(true)
        }
        .pickerStyle(.segmented)
        Picker("Type", selection: value(\.roofShape)) {
            Text("Gable").tag(RoofShape.gable)
            Text("Hip").tag(RoofShape.hip)
            Text("Dormer").tag(RoofShape.dormer)
        }
        .pickerStyle(.segmented)
        if brush.roofDrawing == .ridge {
            LabeledContent("Width") {
                let width = Binding(
                    get: { brush.roofWidth },
                    set: { new in model.changeBrush { $0.roofWidth = (new * 10).rounded() / 10 } })
                // No step, as with the rotation of patterns: the binding rounds to tenths.
                Slider(value: width, in: 0.1...16)
                Text(verbatim: String(format: "%.1f", brush.roofWidth))
                    .monospacedDigit()
            }
        }
        if let look = model.roofLook {
            Section("Shading") {
                Toggle(
                    "Shade",
                    isOn: Binding(
                        get: { look.shade },
                        set: { on in
                            let changed = RoofLook(
                                shade: on, sunDirection: look.sunDirection,
                                contrast: look.contrast)
                            model.edit { $0.setRoofLook(look: changed) }
                        }))
                LabeledContent("Sun Direction") {
                    Slider(
                        value: shading(look: look, rounded: 10, get: \.sunDirection) {
                            RoofLook(shade: $0.shade, sunDirection: $1, contrast: $0.contrast)
                        }, in: -180...180
                    ) { isEditing in
                        if !isEditing { commitShading() }
                    }
                    Text(verbatim: String(format: "%.1f°", (roofDraft ?? look).sunDirection))
                        .monospacedDigit()
                }
                LabeledContent("Contrast") {
                    let contrast = shading(look: look, rounded: 20, get: \.contrast) {
                        RoofLook(shade: $0.shade, sunDirection: $0.sunDirection, contrast: $1)
                    }
                    Slider(value: contrast, in: 0...1) {
                        isEditing in
                        if !isEditing { commitShading() }
                    }
                    Text(verbatim: String(format: "%.2f", (roofDraft ?? look).contrast))
                        .monospacedDigit()
                }
                .disabled(!look.shade)
            }
        }
    }

    /// A value of the shading while its slider moves; the map changes when it is let go.
    private func shading(
        look: RoofLook, rounded: Double, get: KeyPath<RoofLook, Double>,
        set: @escaping (RoofLook, Double) -> RoofLook
    ) -> Binding<Double> {
        Binding(
            get: { (roofDraft ?? look)[keyPath: get] },
            set: { new in
                roofDraft = set(roofDraft ?? look, (new * rounded).rounded() / rounded)
            })
    }

    private func commitShading() {
        guard let draft = roofDraft else { return }
        roofDraft = nil
        model.edit { $0.setRoofLook(look: draft) }
    }

    /// Shape, size and look are kept; the chosen lake takes every change of the look. The border
    /// belongs to the level (REQ-032).
    @ViewBuilder private var waterControls: some View {
        Picker("Shape", selection: value(\.waterForm)) {
            Text("Brush").tag(WaterForm.brush)
            Text("Rectangle").tag(WaterForm.rectangle)
            Text("Ellipse").tag(WaterForm.ellipse)
            Text("Polygon").tag(WaterForm.polygon)
        }
        .pickerStyle(.segmented)
        if brush.waterForm == .brush {
            Picker("Size", selection: value(\.waterSize)) {
                ForEach(0..<5) { size in
                    Text(verbatim: "\(size + 1)").tag(UInt32(size))
                }
            }
            .pickerStyle(.segmented)
        }
        ColorField("Deep Color", palette: model.palette, color: brush.waterDeepColor) { color in
            model.changeWater { $0.waterDeepColor = color }
        }
        ColorField("Shallow Color", palette: model.palette, color: brush.waterShallowColor) {
            color in
            model.changeWater { $0.waterShallowColor = color }
        }
        LabeledContent("Blend Distance") {
            // While the slider moves only the brush changes; letting go changes the chosen lake.
            let distance = Binding(
                get: { brush.waterBlendDistance },
                set: { new in model.changeBrush { $0.waterBlendDistance = (new * 10).rounded() / 10 } })
            // No step, as with the rotation of patterns: the binding rounds to tenths.
            Slider(value: distance, in: 0.5...4) { isEditing in
                if !isEditing {
                    model.edit { $0.restyleWater() }
                }
            }
            Text(verbatim: String(format: "%.1f", brush.waterBlendDistance))
                .monospacedDigit()
        }
        Toggle(
            "Disable Border",
            isOn: Binding(
                get: { model.water?.disableBorder ?? false },
                set: { on in model.edit { $0.setWaterBorder(disabled: on) } }))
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
            if brush.scattering {
                Text(
                    "Click an object to scatter it alone; its plus or Command-click adds or removes one. Hold and drag on the map: the objects of a stroke keep their distance, and a stroke is one step."
                )
            } else {
                Text(
                    "Click to place. Control and the mouse wheel change the size, Option and the wheel the angle."
                )
            }
        case .portals:
            Text("Point at a wall and click to place. F turns it around.")
        case .texts:
            Text("Click beside the texts to write; Return keeps the text, Escape discards it. Click a text to choose and drag it, double-click it to type in it.")
        case .lights:
            Text(
                "Click to place. Control and the mouse wheel change the range, Option and the wheel the angle."
            )
        case .buildings:
            switch brush.floorShape {
            case .rectangle, .ellipse:
                Text(
                    "Choose a tileset and drag on the map to draw a floor; hold Option to take the shape away. Click a building to choose it and take on its look, then drag its corners and edges; Delete removes the corner under the pointer."
                )
            case .polygon:
                Text(
                    "Each click adds a corner. Double-click or a click on the first corner finishes the floor; hold Option to take it away. Delete removes the last corner. A click on a building chooses it."
                )
            }
        case .caves:
            Text(
                "Drag on the map to dig a cave, or to blast its walls open; hold Option to fill it or to close them. Control and the mouse wheel change the size."
            )
        case .materials:
            Text(
                "Choose a material and drag on the map to paint it into the layer; hold Option to erase it. Control and the mouse wheel change the size. Marked materials are already in the layer."
            )
        case .roofs:
            switch brush.roofDrawing {
            case .box:
                Text(
                    "Choose a style and drag a box on the map: the ridge runs along its longer side. Choose roofs without a kind in the library to move or change them."
                )
            case .ridge:
                Text(
                    "Choose a style; each click adds a point of the ridge. Double-click or Return finishes the roof. Delete removes the last point."
                )
            }
        case .patterns:
            switch brush.patternForm {
            case .rectangle, .ellipse:
                Text(
                    "Choose a texture or a plain color and drag on the map to draw a pattern. Click a pattern to choose it and take on its look, then drag its corners and edges; Delete removes the corner under the pointer."
                )
            case .polygon:
                Text(
                    "Each click adds a corner. Double-click or a click on the first corner finishes the pattern. Delete removes the last corner. A click on a pattern chooses it."
                )
            }
        case .water:
            switch brush.waterForm {
            case .brush:
                Text(
                    "Drag on the map to paint water; hold Option to take it away. Control and the mouse wheel change the size. Click a lake to choose it and change its look."
                )
            case .rectangle, .ellipse:
                Text(
                    "Drag on the map to draw water; hold Option to take the shape away. Click a lake to choose it and change its look."
                )
            case .polygon:
                Text(
                    "Each click adds a corner. Double-click or a click on the first corner finishes the water; hold Option to take it away. Delete removes the last corner. A click on a lake chooses it."
                )
            }
        case .prefabs:
            if model.prefab != nil {
                Text(
                    "Click on the map to place the prefab; each copy is a group of its own. Escape stops."
                )
            } else {
                Text(
                    "Choose a prefab. A click on an element of a group chooses the whole group; Separate in the inspector takes it apart."
                )
            }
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
            let data = await PreviewQueue.shared.preview { core.texturePreview(path: path) }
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
