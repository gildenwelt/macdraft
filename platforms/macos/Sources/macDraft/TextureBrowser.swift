import MacDraftCore
import SwiftUI

/// Finds textures of one kind in the packs: filters, and below them a grid of tiles. Each browser
/// keeps its own filters, so that the library can show tilesets and walls one above the other
/// (REQ-020, REQ-029).
@MainActor
struct TextureBrowser<Header: View, Tile: View>: View {
    @ObservedObject var model: MapModel
    @ObservedObject private var library = PackLibrary.shared
    @ObservedObject private var tagLibrary = TagLibrary.shared
    let kind: ElementKind
    /// Shown above the grid, for example the opening of the doors.
    @ViewBuilder let header: () -> Header
    @ViewBuilder let tile: (TextureChoice) -> Tile

    @State private var scope = ObjectScope.all
    @State private var search = ""
    @State private var pack: String?
    @State private var showsTags = false
    @State private var found: TextureChoices?
    @State private var shown: [TextureChoice] = []
    /// What `found` belongs to.
    @State private var loaded: Request?

    init(
        model: MapModel, kind: ElementKind, @ViewBuilder header: @escaping () -> Header,
        @ViewBuilder tile: @escaping (TextureChoice) -> Tile
    ) {
        self.model = model
        self.kind = kind
        self.header = header
        self.tile = tile
    }

    private struct Request: Equatable {
        let kind: ElementKind
        let scope: ObjectScope
        let search: String
        let pack: String?
        /// Only for objects (REQ-039).
        let tags: TagFilter?
        let tagVersion: Int
        let packs: [String]
        /// Counts what changes the lists, so that they are read again.
        var version: Int

        /// Only the search text differs: the user is typing.
        func isRetyped(from other: Request?) -> Bool {
            guard let other else { return false }
            return other.search != search && other.kind == kind && other.scope == scope
                && other.pack == pack && other.tags == tags
                && other.tagVersion == tagVersion && other.packs == packs
        }

        func isSameSearch(as other: Request?) -> Bool {
            var other = other
            other?.version = version
            return self == other
        }
    }

    private var request: Request {
        let version =
            switch scope {
            case .all: 0
            case .map, .recent: model.edits
            case .favorites: library.favorites.count
            }
        return Request(
            kind: kind, scope: scope, search: search, pack: pack,
            tags: kind == .objects && !isEmpty(tagLibrary.filter) ? tagLibrary.filter : nil,
            tagVersion: kind == .objects ? tagLibrary.version : 0, packs: library.packs.map(\.file), version: version)
    }

    var body: some View {
        VStack(spacing: 0) {
            filters.padding([.horizontal, .bottom], 12).padding(.top, 8)
            Divider()
            results
        }
        .onChange(of: kind) {
            // Other kinds have other packs.
            pack = nil
        }
        .task(id: request) { await load(request) }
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
            let filter = tagLibrary.filter
            Button {
                showsTags = true
            } label: {
                if let set = filter.set, filter.tags.isEmpty {
                    Text(verbatim: set).lineLimit(1)
                } else if filter.set == nil, filter.tags.count == 1 {
                    Text(verbatim: filter.tags[0]).lineLimit(1)
                } else if isEmpty(filter) {
                    Text("All tags")
                } else {
                    let tagCount = filter.tags.count + (filter.set == nil ? 0 : 1)
                    Text("\(tagCount) tags chosen")
                }
            }
            .popover(isPresented: $showsTags, arrowEdge: .bottom) {
                TagFilterView(pack: pack)
            }
            if !isEmpty(filter) {
                Button("Remove Tag", systemImage: "xmark.circle.fill") {
                    tagLibrary.filter = TagFilter(set: nil, tags: [])
                }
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
                header()
                if shown.isEmpty {
                    ContentUnavailableView(
                        "No fitting textures", systemImage: "photo.on.rectangle.angled")
                } else {
                    TextureGrid(title: "\(count) textures", choices: found, shown: $shown) { choice in
                        tile(choice)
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

    private func load(_ request: Request) async {
        Timing.mark("list \(request.kind): asked")
        // Not for every letter, but at once for another kind or filter.
        if request.isRetyped(from: loaded) {
            try? await Task.sleep(for: .milliseconds(200))
        }
        guard !Task.isCancelled else {
            Timing.mark("list \(request.kind): cancelled while waiting")
            return
        }
        Timing.mark("list \(request.kind): waited")
        let session = model.session
        let result = await Task.detached {
            Timing.measure("list \(request.kind): textures") {
                session.textures(
                    kind: request.kind, scope: request.scope, search: request.search,
                    pack: request.pack, tags: request.tags)
            }
        }.value
        guard !Task.isCancelled else {
            Timing.mark("list \(request.kind): cancelled after loading")
            return
        }
        Timing.mark("list \(request.kind): \(result.count()) textures shown")
        Timing.awaitFirstTile()
        // The same list must not jump back to its start.
        let known = request.isSameSearch(as: loaded) ? shown.count : 0
        found = result
        loaded = request
        shown = result.part(start: 0, count: UInt64(max(known, textureGridPart)))
    }
}

/// A filter that lets every object through.
func isEmpty(_ filter: TagFilter) -> Bool {
    filter.set == nil && filter.tags.isEmpty
}
