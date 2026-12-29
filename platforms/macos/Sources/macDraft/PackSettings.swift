import SwiftUI

/// Chooses the folders with packs.
@MainActor
struct PackSettings: View {
    @ObservedObject private var library = PackLibrary.shared
    @State private var isChoosing = false
    @ObservedObject private var prefabs = PrefabLibrary.shared
    @State private var isChoosingPrefabs = false

    var body: some View {
        Form {
            Section("Folders with asset packs") {
                if library.folders.isEmpty {
                    Text("No folder chosen").foregroundStyle(.secondary)
                }
                ForEach(library.folders, id: \.path) { folder in
                    HStack {
                        Image(systemName: "folder")
                        Text(folder.path).truncationMode(.middle).lineLimit(1)
                        Spacer()
                        Button("Remove", systemImage: "minus.circle") { library.remove(folder) }
                            .labelStyle(.iconOnly)
                            .buttonStyle(.borderless)
                    }
                }
                HStack {
                    Button("Add Folder…") { isChoosing = true }
                    Button("Search Again") { library.search() }
                        .disabled(library.status.isScanning)
                    Spacer()
                    if library.status.isScanning {
                        ProgressView().controlSize(.small)
                    } else {
                        Text("\(Int(library.status.packs)) packs found")
                            .foregroundStyle(.secondary)
                    }
                }
            }
            Section("Further folders with prefabs") {
                if prefabs.folders.isEmpty {
                    Text("Only macDraft's own folder").foregroundStyle(.secondary)
                }
                ForEach(prefabs.folders, id: \.path) { folder in
                    HStack {
                        Image(systemName: "folder")
                        Text(folder.path).truncationMode(.middle).lineLimit(1)
                        Spacer()
                        Button("Remove", systemImage: "minus.circle") { prefabs.remove(folder) }
                            .labelStyle(.iconOnly)
                            .buttonStyle(.borderless)
                    }
                }
                HStack {
                    Button("Add Folder…") { isChoosingPrefabs = true }
                    Spacer()
                    Text("\(prefabs.shelf.prefabs.count) prefabs found")
                        .foregroundStyle(.secondary)
                }
            }
            if !library.settingsProblems.isEmpty {
                Section("Settings That Cannot Be Read or Saved") {
                    ForEach(library.settingsProblems, id: \.self) { problem in
                        Text(verbatim: problem).textSelection(.enabled)
                    }
                }
            }
            if !library.status.problems.isEmpty {
                Section("Problems") {
                    ForEach(library.status.problems, id: \.self) { problem in
                        Text(problem).textSelection(.enabled)
                    }
                }
            }
        }
        .formStyle(.grouped)
        .frame(width: 560, height: 500)
        .packFolderChooser(isPresented: $isChoosing)
        .background {
            // Two choosers on one view would not both work.
            Color.clear.fileImporter(
                isPresented: $isChoosingPrefabs, allowedContentTypes: [.folder],
                allowsMultipleSelection: true
            ) { result in
                if case .success(let urls) = result {
                    PrefabLibrary.shared.add(urls)
                }
            }
        }
        .onAppear { library.checkSettings() }
    }
}

extension View {
    @MainActor
    func packFolderChooser(isPresented: Binding<Bool>) -> some View {
        fileImporter(
            isPresented: isPresented, allowedContentTypes: [.folder], allowsMultipleSelection: true
        ) { result in
            if case .success(let urls) = result {
                PackLibrary.shared.add(urls)
            }
        }
    }
}
