import AppKit
import MacDraftCore
import SwiftUI

/// The tags of the library, which all windows share (REQ-039): those of the packs, or the own
/// ones, which take their place.
@MainActor
final class TagLibrary: ObservableObject {
    static let shared = TagLibrary()

    @Published private(set) var mode: TagsMode
    /// The tags the library filters objects by, kept in the settings.
    @Published var filter: TagFilter {
        didSet {
            if filter != oldValue {
                core.setTagFilter(filter: filter)
            }
        }
    }
    /// The book the library uses.
    @Published private(set) var book = TagBookInfo(tags: [], sets: [])
    @Published private(set) var hasOwn = false
    @Published private(set) var problems: [String] = []
    /// Counts changes, so that lists are read again.
    @Published private(set) var version = 0

    private var core: Core { PackLibrary.shared.core }

    private init() {
        let core = PackLibrary.shared.core
        mode = core.tagsMode()
        filter = core.tagFilter()
        reload()
    }

    /// Reads the books again, for example after the packs have changed.
    /// The book can be large: it is read in the background, and the latest reading wins.
    func reload() {
        reading += 1
        let (core, count) = (core, reading)
        Task {
            let (read, own, found) = await Task.detached {
                (core.tagBook(), core.ownTags() != nil, core.tagProblems())
            }.value
            guard count == reading else { return }
            hasOwn = own
            problems = found
            if read != book {
                book = read
                version += 1
            }
        }
    }

    private var reading = 0

    func setMode(_ mode: TagsMode) {
        self.mode = mode
        core.setTagsMode(mode: mode)
        // The counts of the same tags differ between the books.
        version += 1
        reload()
    }

    /// Makes the tags of the packs the own ones and uses them.
    func copyPackTags() {
        do {
            try core.copyPackTags()
        } catch {
            problems = [tagMessage(error)]
        }
        setMode(.own)
    }

    func change(_ change: TagChange) {
        do {
            _ = try core.changeOwnTags(change: change)
        } catch {
            problems = [tagMessage(error)]
            return
        }
        reload()
    }

    func importTags(from url: URL) {
        do {
            // What could not be used comes with the problems.
            _ = try core.importTags(file: url.path)
            setMode(.own)
        } catch {
            problems = [tagMessage(error)]
        }
    }

    func exportTags(to url: URL) {
        do {
            try core.exportTags(file: url.path)
        } catch {
            problems = [tagMessage(error)]
        }
    }

    func tags(of set: String) -> [String] {
        book.sets.first { $0.name == set }?.tags ?? []
    }
}

private func tagMessage(_ error: Error) -> String {
    guard let error = error as? TagsError else { return error.localizedDescription }
    switch error {
    case .File(let reason): return reason
    }
}

/// Chooses the tags the library filters objects by: a set, and further tags with checkmarks.
@MainActor
struct TagFilterView: View {
    let pack: String?
    @ObservedObject private var library = TagLibrary.shared

    @State private var search = ""
    @State private var tags: [ObjectTag]?

    private var fitting: [ObjectTag] {
        let tags = tags ?? []
        return search.isEmpty
            ? tags : tags.filter { $0.name.localizedCaseInsensitiveContains(search) }
    }

    var body: some View {
        VStack(spacing: 8) {
            Picker(
                "Tag Set",
                selection: Binding(get: { library.filter.set }, set: { library.filter = TagFilter(set: $0, tags: library.filter.tags) })
            ) {
                Text(verbatim: "—").tag(String?.none)
                ForEach(library.book.sets, id: \.name) { set in
                    Text(verbatim: set.name).tag(Optional(set.name))
                }
            }
            TextField("Search Tags", text: $search)
                .textFieldStyle(.roundedBorder)
            if tags == nil {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                List(fitting, id: \.name) { entry in
                    Toggle(isOn: chosen(entry.name)) {
                        HStack {
                            Text(verbatim: entry.name)
                            Spacer()
                            Text(verbatim: "\(entry.count)").foregroundStyle(.secondary)
                        }
                    }
                    .toggleStyle(.checkbox)
                }
            }
            HStack {
                Button("Clear") { library.filter = TagFilter(set: nil, tags: []) }
                    .disabled(library.filter.set == nil && library.filter.tags.isEmpty)
                Spacer()
                Button("Edit Tags…") { AppWindows.showTags() }
            }
        }
        .padding(8)
        .frame(width: 300, height: 420)
        // The packs may have changed since.
        .onAppear { library.reload() }
        .task(id: TagRequest(pack: pack, version: library.version)) {
            let (core, id) = (PackLibrary.shared.core, pack)
            let found = await Task.detached { core.objectTags(pack: id) }.value
            if !Task.isCancelled {
                tags = found
            }
        }
    }

    private struct TagRequest: Equatable {
        let pack: String?
        let version: Int
    }

    private func chosen(_ tag: String) -> Binding<Bool> {
        Binding(
            get: { library.filter.tags.contains(tag) },
            set: { on in
                var tags = library.filter.tags.filter { $0 != tag }
                if on {
                    tags.append(tag)
                }
                library.filter = TagFilter(set: library.filter.set, tags: tags)
            })
    }
}

/// Edits the own tags and sets; those of the packs can only be looked at (REQ-039).
@MainActor
struct TagWindow: View {
    @ObservedObject private var library = TagLibrary.shared
    @ObservedObject private var packs = PackLibrary.shared

    @State private var showsSets = false
    @State private var tag: String?
    @State private var set: String?
    @State private var newName = ""
    @State private var asksToCopy = false
    @State private var search = ""
    @State private var onlyTagged = false
    @State private var objects: [TextureChoice] = []
    @State private var objectCount = 0

    /// Shown at most; a search narrows them down.
    private static let most = 600

    private var isEditable: Bool { library.mode == .own }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Picker(
                    "Tags",
                    selection: Binding(
                        get: { library.mode },
                        set: { mode in
                            if mode == .own && !library.hasOwn {
                                asksToCopy = true
                            } else {
                                library.setMode(mode)
                            }
                        })
                ) {
                    Text("Tags of the Packs").tag(TagsMode.packs)
                    Text("Own Tags").tag(TagsMode.own)
                }
                .pickerStyle(.segmented)
                .fixedSize()
                Picker("Show", selection: $showsSets) {
                    Text("Tags").tag(false)
                    Text("Tag Sets").tag(true)
                }
                .pickerStyle(.segmented)
                .fixedSize()
                Spacer()
                Button("Import…") { importTags() }
                Button("Export…") { exportTags() }.disabled(!library.hasOwn)
            }
            .padding(12)
            if !isEditable {
                Text(
                    "The tags of the packs cannot be changed. Choose Own Tags to change a copy of them, which takes their place."
                )
                .font(.caption).foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding([.horizontal, .bottom], 12)
            }
            Divider()
            HSplitView {
                names.frame(minWidth: 200, idealWidth: 240, maxWidth: 360)
                if showsSets {
                    setTags.frame(minWidth: 300, maxWidth: .infinity)
                } else {
                    taggedObjects.frame(minWidth: 400, maxWidth: .infinity)
                }
            }
            if !library.problems.isEmpty {
                Divider()
                VStack(alignment: .leading) {
                    ForEach(library.problems, id: \.self) { problem in
                        Text(verbatim: problem)
                    }
                }
                .font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(12)
            }
        }
        .frame(minWidth: 760, minHeight: 480)
        .onAppear { library.reload() }
        .onChange(of: packs.packs.map(\.file)) { library.reload() }
        .confirmationDialog("Copy the tags of the packs?", isPresented: $asksToCopy) {
            Button("Copy") { library.copyPackTags() }
            Button("Start Empty") {
                library.change(.addTag(name: String(localized: "New Tag")))
                library.setMode(.own)
            }
        } message: {
            Text("Own tags take the place of those of the packs. A copy keeps the tags you know.")
        }
        .task(id: ObjectRequest(search: search, version: library.version, packs: packs.packs.count)) {
            let (core, text) = (PackLibrary.shared.core, search)
            let found = await Task.detached { core.objects(search: text, pack: nil) }.value
            if !Task.isCancelled {
                objectCount = Int(found.count())
                objects = found.part(start: 0, count: UInt64(Self.most))
            }
        }
    }

    private struct ObjectRequest: Equatable {
        let search: String
        let version: Int
        let packs: Int
    }

    /// The tags or sets, with a field for a new one.
    private var names: some View {
        VStack(spacing: 0) {
            let entries = showsSets ? library.book.sets.map(\.name) : library.book.tags.map(\.name)
            List(entries, id: \.self, selection: showsSets ? $set : $tag) { name in
                Text(verbatim: name).tag(name)
            }
            if isEditable {
                HStack {
                    TextField(showsSets ? "New Set" : "New Tag", text: $newName)
                        .textFieldStyle(.roundedBorder)
                        .onSubmit(add)
                    Button("Add", systemImage: "plus", action: add)
                        .labelStyle(.iconOnly)
                        .disabled(newName.trimmingCharacters(in: .whitespaces).isEmpty)
                    Button("Remove", systemImage: "minus") { remove() }
                        .labelStyle(.iconOnly)
                        .disabled((showsSets ? set : tag) == nil)
                }
                .padding(8)
            }
        }
    }

    /// The objects with checkmarks for the chosen tag.
    @ViewBuilder private var taggedObjects: some View {
        let tagged = Set(library.book.tags.first { $0.name == tag }?.textures ?? [])
        VStack(spacing: 0) {
            HStack {
                TextField("Search by name, folder or pack", text: $search)
                    .textFieldStyle(.roundedBorder)
                Toggle("Only Tagged", isOn: $onlyTagged).disabled(tag == nil)
            }
            .padding(8)
            if tag == nil {
                ContentUnavailableView(
                    "Choose a Tag", systemImage: "tag",
                    description: Text("Its objects are marked; a click on an object gives it the tag or takes it away."))
            } else {
                let shown = onlyTagged ? objects.filter { tagged.contains($0.path) } : objects
                ScrollView {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 100))], spacing: 8) {
                        ForEach(shown, id: \.path) { choice in
                            TextureTile(choice: choice, isChosen: tagged.contains(choice.path)) {
                                guard isEditable, let tag else { return }
                                let on = !tagged.contains(choice.path)
                                library.change(.tag(tag: tag, texture: choice.path, on: on))
                            }
                        }
                    }
                    .padding(8)
                }
                if objectCount > objects.count {
                    Text("Showing \(objects.count) of \(objectCount) objects; search to narrow them down.")
                        .font(.caption).foregroundStyle(.secondary).padding(4)
                }
            }
        }
    }

    /// The tags with checkmarks for the chosen set.
    @ViewBuilder private var setTags: some View {
        if let set {
            let inSet = Set(library.tags(of: set))
            List(library.book.tags, id: \.name) { entry in
                Toggle(
                    isOn: Binding(
                        get: { inSet.contains(entry.name) },
                        set: { on in library.change(.inSet(set: set, tag: entry.name, on: on)) })
                ) {
                    Text(verbatim: entry.name)
                }
                .toggleStyle(.checkbox)
                .disabled(!isEditable)
            }
        } else {
            ContentUnavailableView(
                "Choose a Tag Set", systemImage: "tag.square",
                description: Text("The library shows the objects of all its tags."))
        }
    }

    private func add() {
        let name = newName.trimmingCharacters(in: .whitespaces)
        guard !name.isEmpty else { return }
        library.change(showsSets ? .addSet(name: name) : .addTag(name: name))
        if showsSets {
            set = name
        } else {
            tag = name
        }
        newName = ""
    }

    private func remove() {
        if showsSets, let set {
            library.change(.removeSet(name: set))
            self.set = nil
        } else if !showsSets, let tag {
            library.change(.removeTag(name: tag))
            self.tag = nil
        }
    }

    private func importTags() {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.message = String(localized: "The tags of the file take the place of your own tags.")
        if panel.runModal() == .OK, let url = panel.url {
            library.importTags(from: url)
        }
    }

    private func exportTags() {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "override.dungeondraft_tags"
        if panel.runModal() == .OK, let url = panel.url {
            library.exportTags(to: url)
        }
    }
}
