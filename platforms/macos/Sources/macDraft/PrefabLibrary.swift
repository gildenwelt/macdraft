import Foundation
import MacDraftCore
import SwiftUI

/// The prefabs of macDraft's folder and of further folders, which all windows share (REQ-038).
@MainActor
final class PrefabLibrary: ObservableObject {
    static let shared = PrefabLibrary()

    @Published private(set) var shelf = PrefabShelf(prefabs: [], problems: [])
    @Published private(set) var folders: [PackFolder]

    private var core: Core { PackLibrary.shared.core }
    private let watcher = FolderWatcher()

    private init() {
        let core = PackLibrary.shared.core
        let known = core.prefabFolders()
        let located = known.map(PackLibrary.located)
        folders = located
        if located != known {
            core.setPrefabFolders(folders: located)
        }
        watcher.action = { [weak self] in self?.reload() }
        watcher.watch(folders.map(\.path))
        reload()
    }

    /// The sets in their order.
    var sets: [String] {
        var seen = Set<String>()
        return shelf.prefabs.map(\.set).filter { seen.insert($0).inserted }
    }

    func prefabs(in set: String) -> [PrefabEntry] {
        shelf.prefabs.filter { $0.set == set }
    }

    /// Whether macDraft's folder has a prefab of this name in the set.
    func has(set: String, name: String) -> Bool {
        shelf.prefabs.contains { $0.isOwn && $0.set == set && $0.name == name }
    }

    func reload() {
        shelf = core.prefabs()
    }

    func add(_ urls: [URL]) {
        for url in urls where !folders.contains(where: { $0.path == url.path }) {
            folders.append(PackFolder(path: url.path, bookmark: PackLibrary.bookmark(of: url)))
        }
        store()
    }

    func remove(_ folder: PackFolder) {
        folders.removeAll { $0 == folder }
        store()
    }

    /// Deletes a prefab of macDraft's folder. Copies placed in maps stay.
    func forget(_ entry: PrefabEntry) throws {
        try core.forgetPrefab(file: entry.file)
        reload()
    }

    private func store() {
        watcher.watch(folders.map(\.path))
        core.setPrefabFolders(folders: folders)
        reload()
    }
}

/// Says why a prefab cannot be made, read or forgotten.
func prefabMessage(_ error: Error) -> String {
    guard let error = error as? PrefabError else { return error.localizedDescription }
    switch error {
    case .NoFolder:
        return String(localized: "There is no folder for prefabs.")
    case .BadName:
        return String(
            localized:
                "The name cannot be used: it must not be empty, begin with a dot or a space, or contain a slash, backslash or colon.")
    case .Exists:
        return String(localized: "A prefab of this name exists in the set.")
    case .Nothing:
        return String(
            localized: "Nothing chosen can be part of a prefab: walls and texts cannot.")
    case .File(let reason):
        return reason
    }
}

/// The prefabs by set; the chosen one hangs at the pointer, and each click on the map places it.
@MainActor
struct PrefabList: View {
    @ObservedObject var model: MapModel
    @ObservedObject private var library = PrefabLibrary.shared

    @AppStorage("prefabSet") private var set = ""
    @State private var forgotten: PrefabEntry?
    @State private var problem: String?

    private var shownSet: String {
        library.sets.contains(set) ? set : library.sets.first ?? ""
    }

    private var chosen: PrefabEntry? {
        library.shelf.prefabs.first { $0.file == model.prefab }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if library.shelf.prefabs.isEmpty {
                Spacer()
                ContentUnavailableView(
                    "No Prefabs", systemImage: "square.on.square.dashed",
                    description: Text(
                        "Choose elements on the map and click Make Prefab in the inspector. Further folders with prefabs can be added in the settings."
                    ))
                Spacer()
            } else {
                Picker("Set", selection: Binding(get: { shownSet }, set: { set = $0 })) {
                    ForEach(library.sets, id: \.self) { name in
                        Text(verbatim: name).tag(name)
                    }
                }
                List(
                    library.prefabs(in: shownSet), id: \.file,
                    selection: Binding(
                        get: { model.prefab },
                        set: { file in model.choosePrefab(file) })
                ) { entry in
                    HStack {
                        Text(verbatim: entry.name)
                        Spacer()
                        if !entry.isOwn {
                            Image(systemName: "folder")
                                .foregroundStyle(.secondary)
                                .help(Text(verbatim: entry.file))
                        }
                    }
                    .tag(entry.file)
                }
                .listStyle(.bordered)
                HStack {
                    Button("Forget…") { forgotten = chosen }
                        .disabled(chosen?.isOwn != true)
                        .help("Deletes the prefab; copies placed in maps stay.")
                    Spacer()
                    Button("Reload") { library.reload() }
                }
            }
            notes
        }
        .padding(12)
        .onAppear { library.reload() }
        .confirmationDialog(
            "Forget this prefab forever?",
            isPresented: Binding(get: { forgotten != nil }, set: { if !$0 { forgotten = nil } }),
            presenting: forgotten
        ) { entry in
            Button("Forget", role: .destructive) {
                do {
                    if model.prefab == entry.file {
                        model.choosePrefab(nil)
                    }
                    try library.forget(entry)
                } catch {
                    problem = prefabMessage(error)
                }
            }
        } message: { _ in
            Text("Copies placed in maps stay and can be separated.")
        }
    }

    /// What cannot be placed or read.
    @ViewBuilder private var notes: some View {
        let lines = noteLines
        if !lines.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(lines, id: \.self) { line in
                    Text(verbatim: line)
                }
            }
            .font(.caption)
            .foregroundStyle(.secondary)
            .textSelection(.enabled)
        }
    }

    private var noteLines: [String] {
        var lines: [String] = []
        if let problem {
            lines.append(problem)
        }
        if let problem = model.prefabProblem {
            lines.append(problem)
        }
        if let notes = model.prefabNotes, model.prefab != nil {
            if notes.doors > 0 {
                lines.append(
                    String(
                        localized: "\(Int(notes.doors)) free-standing doors of the prefab cannot be placed yet."))
            }
            if !notes.issues.isEmpty {
                lines.append(
                    String(
                        localized: "\(notes.issues.count) parts of the prefab are not understood; they are kept as they are or left out:"))
                lines.append(contentsOf: notes.issues.prefix(20))
            }
        }
        lines.append(contentsOf: library.shelf.problems)
        return lines
    }
}

/// Asks for a set and a name, and makes a prefab of the chosen elements.
@MainActor
struct MakePrefabSheet: View {
    @ObservedObject var model: MapModel
    @ObservedObject private var library = PrefabLibrary.shared
    @Environment(\.dismiss) private var dismiss

    @AppStorage("prefabSet") private var set = ""
    @State private var newSet = ""
    @State private var isNewSet = false
    @State private var name = ""
    @State private var problem: String?

    /// Sets of macDraft's folder.
    private var ownSets: [String] {
        var seen = Set<String>()
        let own = library.shelf.prefabs.filter(\.isOwn).map(\.set)
        return own.filter { seen.insert($0).inserted }
    }

    private var chosenSet: String {
        let trimmed = newSet.trimmingCharacters(in: .whitespaces)
        if isNewSet || ownSets.isEmpty {
            return trimmed.isEmpty ? String(localized: "Default") : trimmed
        }
        return ownSets.contains(set) ? set : ownSets[0]
    }

    private var exists: Bool { library.has(set: chosenSet, name: name) }

    private var leavesOut: Bool { model.selection.walls > 0 || model.selection.texts > 0 }

    var body: some View {
        Form {
            if !ownSets.isEmpty {
                Picker(
                    "Set",
                    selection: Binding(
                        get: { isNewSet ? "" : chosenSet },
                        set: { value in
                            isNewSet = value.isEmpty
                            if !value.isEmpty {
                                set = value
                            }
                        })
                ) {
                    ForEach(ownSets, id: \.self) { name in
                        Text(verbatim: name).tag(name)
                    }
                    Divider()
                    Text("New Set").tag("")
                }
            }
            if isNewSet || ownSets.isEmpty {
                TextField("New Set", text: $newSet, prompt: Text("Default"))
            }
            TextField("Name", text: $name)
            if exists {
                Text("A prefab of this name exists in the set.")
                    .foregroundStyle(.red)
            }
            if leavesOut {
                Text("Walls and texts cannot be part of a prefab; they are left out.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            if let problem {
                Text(verbatim: problem).foregroundStyle(.red).textSelection(.enabled)
            }
        }
        .formStyle(.grouped)
        .frame(width: 380)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button("Cancel") { dismiss() }
            }
            ToolbarItem(placement: .confirmationAction) {
                Button("Make Prefab") { make() }
                    .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty || exists)
            }
        }
        .onAppear { library.reload() }
    }

    private func make() {
        let set = chosenSet
        do {
            _ = try model.makePrefab(
                set: set, name: name.trimmingCharacters(in: .whitespaces))
            self.set = set
            dismiss()
        } catch {
            problem = prefabMessage(error)
        }
    }
}
