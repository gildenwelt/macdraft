import AppKit
import MacDraftCore
import SwiftUI

/// Finds objects in the packs (REQ-020). A click on one puts it at the pointer.
@MainActor
struct ObjectLibrary: View {
    @ObservedObject var model: MapModel
    @ObservedObject private var library = PackLibrary.shared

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
            scope: scope, search: search, pack: pack, tag: tag,
            packs: library.packs.map(\.file), version: version)
    }

    var body: some View {
        VStack(spacing: 0) {
            filters.padding(12)
            Divider()
            results
            Divider()
            BrushControls(model: model)
        }
        .task(id: request) { await load(request) }
    }

    private var filters: some View {
        VStack(alignment: .leading, spacing: 8) {
            Picker("Show", selection: $scope) {
                Text("All objects").tag(ObjectScope.all)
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
    }

    @ViewBuilder private var results: some View {
        if let found {
            let count = Int(found.count())
            let lostCount = Int(found.unavailable())
            VStack(spacing: 0) {
                if shown.isEmpty {
                    ContentUnavailableView(
                        "No fitting objects", systemImage: "photo.on.rectangle.angled")
                } else {
                    TextureGrid(title: "\(count) objects", choices: found, shown: $shown) { choice in
                        ObjectTile(model: model, choice: choice)
                    }
                }
                if lostCount > 0 {
                    Label("\(lostCount) objects not available", systemImage: "exclamationmark.triangle")
                        .font(.caption)
                        .help("No pack in your folders contains them.")
                        .padding(8)
                }
            }
        } else {
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private func load(_ request: Request) async {
        // Not for every letter.
        if found != nil {
            try? await Task.sleep(for: .milliseconds(200))
        }
        guard !Task.isCancelled else { return }
        let session = model.session
        let result = await Task.detached {
            session.objects(
                scope: request.scope, search: request.search, pack: request.pack, tag: request.tag)
        }.value
        guard !Task.isCancelled else { return }
        // The same list must not jump back to its start.
        let known = request.isSameSearch(as: loaded) ? shown.count : 0
        found = result
        loaded = request
        shown = result.part(start: 0, count: UInt64(max(known, textureGridPart)))
    }
}

/// An object and whether it is a favourite.
@MainActor
private struct ObjectTile: View {
    @ObservedObject var model: MapModel
    @ObservedObject private var library = PackLibrary.shared
    let choice: TextureChoice

    @State private var isHovered = false

    init(model: MapModel, choice: TextureChoice) {
        self.model = model
        self.choice = choice
    }

    private var isFavorite: Bool { library.favorites.contains(choice.path) }

    var body: some View {
        TextureTile(choice: choice, isChosen: choice.path == model.brush.texture) {
            model.startPlacing(choice.path)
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

/// What the next objects look like.
@MainActor
private struct BrushControls: View {
    @ObservedObject var model: MapModel
    @ObservedObject private var library = PackLibrary.shared

    init(model: MapModel) {
        self.model = model
    }

    private var brush: Brush { model.brush }

    var body: some View {
        Form {
            NumberField(title: "Angle in degrees", value: brush.rotation, digits: 1, step: 5) { value in
                model.changeBrush { $0.rotation = value }
            }
            NumberField(title: "Size in percent", value: brush.scale * 100, digits: 1, step: 5) {
                value in
                model.changeBrush { $0.scale = max(value, 1) / 100 }
            }
            Picker("Layer", selection: value(\.layer)) {
                ForEach(model.layers, id: \.number) { layer in
                    Text(verbatim: layerTitle(layer)).tag(layer.number)
                }
            }
            Toggle("Mirrored", isOn: value(\.mirror))
            Toggle("Shadow", isOn: value(\.shadow))
            if brush.isColorable {
                ColorField(palette: model.palette, color: brush.color) { color in
                    model.changeBrush { $0.color = color }
                }
            }
            Toggle("Snap to Grid", isOn: $library.snaps)
            if model.isPlacing {
                HStack {
                    Text("Click to place. Control and the mouse wheel change the size, Option and the wheel the angle.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Spacer()
                    Button("Stop Placing") { model.stopPlacing() }
                }
            }
        }
        .padding(12)
    }

    private func value<Value>(_ path: WritableKeyPath<Brush, Value>) -> Binding<Value> {
        Binding(
            get: { brush[keyPath: path] },
            set: { new in model.changeBrush { $0[keyPath: path] = new } })
    }
}
