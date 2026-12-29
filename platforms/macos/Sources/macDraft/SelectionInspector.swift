import MacDraftCore
import SwiftUI

/// Shows and changes the chosen objects, paths, walls, doors, lights, texts, patterns and roofs
/// (REQ-018, REQ-022, REQ-024, REQ-027, REQ-028, REQ-035, REQ-036), and makes prefabs of them
/// (REQ-038).
@MainActor
struct SelectionInspector: View {
    @ObservedObject var model: MapModel

    @State private var showsTextures = false
    @State private var makesPrefab = false

    init(model: MapModel) {
        self.model = model
    }

    private var selection: ChosenElements { model.selection }
    private var hasPaths: Bool { selection.paths > 0 }
    private var hasWalls: Bool { selection.walls > 0 }
    private var hasLights: Bool { selection.lights > 0 }
    private var hasTexts: Bool { selection.texts > 0 }
    private var hasPatterns: Bool { selection.patterns > 0 }
    private var hasRoofs: Bool { selection.roofs > 0 }
    private var hasObjects: Bool {
        selection.count > selection.paths + selection.walls + selection.lights + selection.texts
            + selection.patterns + selection.roofs
    }
    private var onlyLights: Bool { selection.count == selection.lights }
    private var onlyPatterns: Bool { selection.count == selection.patterns }
    private var onlyRoofs: Bool { selection.count == selection.roofs }

    /// The kind of texture that all chosen elements can take.
    private var textureKind: ElementKind? {
        onlyLights ? .lights : onlyPatterns ? .patterns : onlyRoofs ? .roofs : lineKind
    }

    /// Only paths or only walls are chosen.
    private var lineKind: ElementKind? {
        if selection.count == selection.paths {
            return .paths
        }
        return selection.count == selection.walls ? .walls : nil
    }

    var body: some View {
        if let portal = selection.portal {
            portalForm(portal)
        } else if selection.count == 0 {
            ContentUnavailableView(
                "Nothing selected", systemImage: "cursorarrow",
                description: Text(
                    "Click an object, a path, a wall, a door, a pattern, a roof or the middle of a light on the map, or drag a frame around several."))
        } else {
            Form {
                titleSection
                if let column = selection.column, let row = selection.row {
                    placeSection(column: column, row: row)
                }
                looksSection
                if hasPaths {
                    pathSection
                }
                if hasWalls {
                    wallSection
                }
                if hasLights {
                    lightSection
                }
                if hasTexts {
                    textSection
                }
                if hasPatterns {
                    patternSection
                }
                if hasRoofs {
                    roofSection
                }
                if !selection.showsPoints && selection.count > selection.fixed {
                    actionSection
                }
            }
            .formStyle(.grouped)
        }
    }

    private func portalForm(_ portal: ChosenPortal) -> some View {
        Form {
            Section {
                if let texture = portal.texture {
                    Text(verbatim: texture.split(separator: "/").last.map(String.init) ?? "")
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .help(Text(verbatim: texture))
                } else {
                    Text("Opening without a Door")
                }
                Button("Other Image…") { showsTextures = true }
                    .popover(isPresented: $showsTextures, arrowEdge: .leading) {
                        LineTextures(model: model, kind: .portals)
                    }
                Text("Drag it along its wall or onto another wall. F turns it around.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Section {
                Toggle(
                    "Closed, Blocks Light",
                    isOn: Binding(
                        get: { portal.closed },
                        set: { on in model.edit { $0.setPortal(change: .closed(on: on)) } }))
                Toggle(
                    "Turned Around",
                    isOn: Binding(
                        get: { portal.flip },
                        set: { on in model.edit { $0.setPortal(change: .flip(on: on)) } }))
                if portal.texture == nil {
                    NumberField(title: "Width in cells", value: portal.width, digits: 2, step: 0.5) {
                        value in
                        model.edit { $0.setPortal(change: .width(cells: value)) }
                    }
                }
            }
            Section {
                Button("Delete", role: .destructive) { model.edit { $0.deleteChosen() } }
            }
        }
        .formStyle(.grouped)
    }

    private var titleSection: some View {
        Section {
            if selection.count > 1 {
                Text("\(Int(selection.count)) elements selected")
            }
            if let texture = selection.texture {
                Text(verbatim: texture.split(separator: "/").last.map(String.init) ?? "")
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help(Text(verbatim: texture))
            }
            if let textureKind {
                Button("Other Texture…") { showsTextures = true }
                    .popover(isPresented: $showsTextures, arrowEdge: .leading) {
                        LineTextures(model: model, kind: textureKind)
                    }
            }
            if selection.showsPoints {
                Text(
                    "Drag a point to move it. Double-click the line to add one, Delete removes the chosen one."
                )
                .font(.caption)
                .foregroundStyle(.secondary)
                Button("Finish Points") {
                    model.session.closePoints()
                    model.focusMap?()
                }
            } else if lineKind != nil && selection.count == 1 && selection.fixed == 0 {
                Text("Double-click it on the map to change its points.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            if selection.fixed > 0 {
                Text("Walls of buildings keep their place and shape. Only their looks can be changed.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
    }

    private func placeSection(column: Double, row: Double) -> some View {
        Section {
            NumberField(title: "Column", value: column, digits: 3) { value in
                place(at: CellPosition(column: value, row: row))
            }
            NumberField(title: "Row", value: row, digits: 3) { value in
                place(at: CellPosition(column: column, row: value))
            }
            if let rotation = selection.rotation {
                NumberField(title: "Angle in degrees", value: rotation, digits: 1, step: 5) { value in
                    place(rotation: value)
                }
            }
            if let scale = selection.scale {
                NumberField(title: "Size in percent", value: scale * 100, digits: 1, step: 5) { value in
                    place(scale: max(value, 1) / 100)
                }
            }
        }
    }

    private var looksSection: some View {
        Section {
            if hasObjects || hasPaths || hasPatterns {
                Picker("Layer", selection: layer) {
                    if selection.layer == nil {
                        Text("Various").tag(Int32?.none)
                    }
                    ForEach(model.layers, id: \.number) { layer in
                        Text(verbatim: layerTitle(layer)).tag(Optional(layer.number))
                    }
                }
            }
            if hasObjects || hasWalls || hasLights {
                Toggle("Shadow", isOn: shadow)
            }
            if selection.isColorable {
                let palette = onlyLights ? model.lightPalette : model.palette
                ColorField(palette: palette, color: selection.color) { color in
                    model.edit { $0.setColor(color: color) }
                }
            }
            if hasPaths || selection.walls > selection.fixed {
                Toggle("Closed", isOn: toggle(selection.closed) { .closed(on: $0) })
            }
        }
    }

    private var pathSection: some View {
        Section {
            // Several paths with different values start from a usual one.
            NumberField(title: "Width in cells", value: selection.width ?? 1, digits: 2, step: 0.1) {
                value in
                setLine(.width(cells: value))
            }
            NumberField(
                title: "Smoothness in percent", value: (selection.smoothness ?? 1) * 100, digits: 0,
                step: 10
            ) { value in
                setLine(.smoothness(share: value / 100))
            }
            Toggle("Fade In at the Start", isOn: toggle(selection.fadeIn) { .fadeIn(on: $0) })
            Toggle("Fade Out at the End", isOn: toggle(selection.fadeOut) { .fadeOut(on: $0) })
            Toggle("Narrow at the Start", isOn: toggle(selection.grow) { .grow(on: $0) })
            Toggle("Narrow at the End", isOn: toggle(selection.shrink) { .shrink(on: $0) })
        }
    }

    private var wallSection: some View {
        Section {
            Picker("Corners", selection: joint) {
                if selection.joint == nil {
                    Text("Various").tag(WallJoint?.none)
                }
                jointOptions { Optional($0) }
            }
        }
    }

    private var lightSection: some View {
        Section {
            // Several lights with different values start from a usual one.
            NumberField(title: "Range in cells", value: selection.range ?? 5, digits: 1, step: 0.5) {
                value in
                setLight(.range(cells: value))
            }
            NumberField(title: "Intensity", value: selection.intensity ?? 1, digits: 1, step: 0.1) {
                value in
                setLight(.intensity(strength: value))
            }
            NumberField(
                title: "Angle in degrees", value: selection.lightRotation ?? 0, digits: 1, step: 5
            ) { value in
                setLight(.rotation(degrees: value))
            }
        }
    }

    private var textSection: some View {
        Section {
            ContentField(content: selection.content) { line in
                model.edit { $0.setText(change: .content(line: line)) }
            }
            FontPicker(model: model, font: selection.font) { name in
                model.edit { $0.setText(change: .font(name: name)) }
            }
            NumberField(
                title: "Font size", value: Double(selection.fontSize ?? 32), digits: 0, step: 1
            ) { value in
                let points = Int32(max(8, min(256, value.rounded())))
                model.edit { $0.setText(change: .size(points: points)) }
            }
            TextBoxFields(
                palette: model.palette, hasBox: selection.hasBox, rounded: selection.boxRounded,
                width: selection.boxWidth, background: selection.boxBackground,
                border: selection.boxBorder
            ) { values in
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
            Text("Double-click a text on the map to type in it.")
                .font(.caption)
                .foregroundStyle(.secondary)
        }
    }

    /// The colour is in the looks; the texture is chosen with "Other Texture…" when only patterns
    /// are chosen.
    private var patternSection: some View {
        Section {
            if onlyPatterns && selection.plain != true {
                Button("No Texture") { model.edit { $0.setPattern(change: .plainColor) } }
            }
            if selection.plain == false {
                // Several patterns with different values start from none.
                NumberField(
                    title: "Rotation", value: selection.textureRotation ?? 0, digits: 1, step: 5
                ) { value in
                    let degrees = max(-180, min(180, value))
                    model.edit { $0.setPattern(change: .rotation(degrees: degrees)) }
                }
            }
            Toggle(
                "Outline",
                isOn: Binding(
                    get: { selection.outline ?? false },
                    set: { on in model.edit { $0.setPattern(change: .outline(on: on)) } }))
            Text("Choose Patterns in the library to change the corners.")
                .font(.caption)
                .foregroundStyle(.secondary)
        }
    }

    /// The style is chosen with "Other Texture…" when only roofs are chosen; the shading belongs
    /// to the level and is changed in the library.
    private var roofSection: some View {
        Section {
            Picker(
                "Type",
                selection: Binding(
                    get: { selection.roofShape },
                    set: { shape in
                        if let shape {
                            model.edit { $0.setRoof(change: .shape(shape: shape)) }
                        }
                    })
            ) {
                if selection.roofShape == nil {
                    Text("Mixed").tag(RoofShape?.none)
                }
                Text("Gable").tag(RoofShape?.some(.gable))
                Text("Hip").tag(RoofShape?.some(.hip))
                Text("Dormer").tag(RoofShape?.some(.dormer))
            }
            NumberField(title: "Width", value: selection.roofWidth ?? 3, digits: 1, step: 0.5) {
                value in
                let cells = max(0.1, min(16, value))
                model.edit { $0.setRoof(change: .width(cells: cells)) }
            }
            Text("Choose Roofs in the library to change the shading of the level.")
                .font(.caption)
                .foregroundStyle(.secondary)
        }
    }

    private var actionSection: some View {
        Section {
            HStack {
                Button("Bring to Front") { model.edit { $0.bringToFront() } }
                Button("Send to Back") { model.edit { $0.sendToBack() } }
            }
            HStack {
                Button("Mirror") { model.edit { $0.mirrorChosen() } }
                Button("Duplicate") { model.edit { $0.duplicateChosen() } }
                Button("Delete", role: .destructive) { model.edit { $0.deleteChosen() } }
            }
            HStack {
                // As in the original, elements of a group are not made into another prefab.
                Button("Make Prefab…") { makesPrefab = true }
                    .disabled(selection.grouped || !hasPrefabParts)
                Button("Separate") { model.edit { $0.separateChosen() } }
                    .disabled(!selection.grouped)
                    .help("Takes the chosen elements out of their group.")
            }
        }
        .sheet(isPresented: $makesPrefab) {
            MakePrefabSheet(model: model)
        }
    }

    /// Walls and texts cannot be part of a prefab.
    private var hasPrefabParts: Bool {
        selection.count > selection.walls + selection.texts
    }

    private var layer: Binding<Int32?> {
        Binding(
            get: { selection.layer },
            set: { layer in
                if let layer {
                    model.edit { $0.setLayer(layer: layer) }
                }
            })
    }

    private var shadow: Binding<Bool> {
        Binding(
            get: { selection.shadow ?? false },
            set: { shadow in model.edit { $0.setShadow(shadow: shadow) } })
    }

    private var joint: Binding<WallJoint?> {
        Binding(
            get: { selection.joint },
            set: { joint in
                if let joint {
                    setLine(.joint(joint: joint))
                }
            })
    }

    private func toggle(_ value: Bool?, _ property: @escaping (Bool) -> LineProperty) -> Binding<Bool> {
        Binding(get: { value ?? false }, set: { setLine(property($0)) })
    }

    private func setLine(_ property: LineProperty) {
        model.edit { $0.setProperty(property: property) }
    }

    private func setLight(_ change: LightChange) {
        model.edit { $0.setLight(change: change) }
    }

    private func place(
        at position: CellPosition? = nil, rotation: Double? = nil, scale: Double? = nil
    ) {
        model.edit { $0.placeChosen(at: position, rotation: rotation, scale: scale) }
    }
}

/// Another texture for the chosen paths, walls, door or lights.
@MainActor
private struct LineTextures: View {
    @ObservedObject var model: MapModel
    let kind: ElementKind

    @State private var search = ""
    @State private var found: TextureChoices?
    @State private var shown: [TextureChoice] = []

    init(model: MapModel, kind: ElementKind) {
        self.model = model
        self.kind = kind
    }

    var body: some View {
        VStack(spacing: 0) {
            TextField("Search by name, folder or pack", text: $search)
                .textFieldStyle(.roundedBorder)
                .padding(12)
            Divider()
            if let found {
                if shown.isEmpty {
                    ContentUnavailableView(
                        "No fitting textures", systemImage: "photo.on.rectangle.angled")
                } else {
                    let count = Int(found.count())
                    TextureGrid(title: "\(count) textures", choices: found, shown: $shown) { choice in
                        TextureTile(choice: choice, isChosen: choice.path == model.selection.texture) {
                            model.edit { $0.setTexture(texture: choice.path) }
                        }
                    }
                }
            } else {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .frame(width: 360, height: 460)
        .task(id: search) { await load() }
    }

    private func load() async {
        // Not for every letter.
        if found != nil {
            try? await Task.sleep(for: .milliseconds(200))
        }
        guard !Task.isCancelled else { return }
        let (session, kind, words) = (model.session, self.kind, search)
        let result = await Task.detached {
            session.textures(kind: kind, scope: .all, search: words, pack: nil, tags: nil)
        }.value
        guard !Task.isCancelled else { return }
        found = result
        shown = result.part(start: 0, count: UInt64(textureGridPart))
    }
}

/// The line of the chosen texts, changed when it is confirmed.
@MainActor
private struct ContentField: View {
    /// Nothing if the texts differ.
    let content: String?
    let change: (String) -> Void

    @State private var draft = ""

    init(content: String?, change: @escaping (String) -> Void) {
        self.content = content
        self.change = change
    }

    var body: some View {
        TextField("Text", text: $draft, prompt: content == nil ? Text("Various") : nil)
            .onSubmit {
                if !draft.trimmingCharacters(in: .whitespaces).isEmpty && draft != content {
                    change(draft)
                }
            }
            .onAppear { draft = content ?? "" }
            .onChange(of: content) { draft = content ?? "" }
    }
}
