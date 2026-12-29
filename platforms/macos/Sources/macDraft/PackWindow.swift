import AppKit
import MacDraftCore
import SwiftUI

/// The id of a pack is not unique, its file is.
private struct PackRow: Identifiable {
    let pack: PackInfo

    var id: String { pack.file }
    var name: String { pack.name }
    var author: String { pack.author }
    var version: String { pack.version }
    var size: UInt64 { pack.size }
    var textures: UInt64 { pack.textures }

    func matches(_ search: String) -> Bool {
        search.isEmpty
            || [pack.name, pack.author, pack.id, pack.file].contains {
                $0.localizedCaseInsensitiveContains(search)
            }
    }
}

/// All packs in the chosen folders (REQ-002).
@MainActor
struct PackWindow: View {
    @ObservedObject private var library = PackLibrary.shared
    @State private var search = ""
    @State private var showsConflicts = false
    @State private var selection: String?
    @State private var order = [KeyPathComparator(\PackRow.name)]

    private var rows: [PackRow] {
        library.packs.map(PackRow.init)
            .filter { $0.matches(search) && (!showsConflicts || $0.pack.isConflict) }
            .sorted(using: order)
    }

    var body: some View {
        HSplitView {
            table.frame(minWidth: 460, maxWidth: .infinity, maxHeight: .infinity)
            Group {
                if let pack = library.packs.first(where: { $0.file == selection }) {
                    PackDetails(pack: pack)
                } else {
                    ContentUnavailableView("No pack selected", systemImage: "shippingbox")
                }
            }
            .frame(minWidth: 260, idealWidth: 300, maxWidth: 420, maxHeight: .infinity)
        }
        .frame(minWidth: 760, minHeight: 420)
        .searchable(text: $search)
        .toolbar {
            ToolbarItem {
                Toggle("Only Conflicts", isOn: $showsConflicts)
                    .help("Show only packs of which there are several files")
            }
            ToolbarItem {
                Button("Folders", systemImage: "folder") { AppWindows.showSettings() }
                    .help("Choose the folders with packs")
            }
            ToolbarItem {
                Button("Create Pack", systemImage: "shippingbox.and.arrow.backward") {
                    AppWindows.showPackBuilder()
                }
                .help("Build a pack from a folder of raw assets")
            }
        }
    }

    private var table: some View {
        Table(rows, selection: $selection, sortOrder: $order) {
            TableColumn("Name", value: \.name) { row in
                HStack(spacing: 4) {
                    Text(verbatim: row.name)
                    if row.pack.isConflict {
                        Image(systemName: row.pack.isPreferred ? "star.fill" : "square.on.square")
                            .foregroundStyle(.secondary)
                            .help("There are several files of this pack.")
                    }
                    if !row.pack.problems.isEmpty {
                        Image(systemName: "exclamationmark.triangle").foregroundStyle(.orange)
                    }
                }
            }
            TableColumn("Author", value: \.author)
            TableColumn("Version", value: \.version).width(ideal: 60)
            TableColumn("Textures", value: \.textures) { row in
                Text(Int(row.textures), format: .number)
            }
            .width(ideal: 60)
            TableColumn("File Size", value: \.size) { row in
                Text(Int64(clamping: row.size), format: .byteCount(style: .file))
            }
            .width(ideal: 80)
        }
    }
}

@MainActor
private struct PackDetails: View {
    let pack: PackInfo
    @State private var preview: NSImage?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                if let preview {
                    Image(nsImage: preview).resizable().scaledToFit().frame(maxHeight: 260)
                }
                Text(verbatim: pack.name).font(.title2)
                Text(verbatim: pack.file).font(.caption).foregroundStyle(.secondary)
                    .textSelection(.enabled)
                Button("Show in Finder") {
                    NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: pack.file)])
                }
                if pack.isConflict {
                    Toggle(
                        "Prefer this file",
                        isOn: Binding(
                            get: { pack.isPreferred },
                            set: { PackLibrary.shared.prefer(pack, $0) }))
                    Text(
                        "There are several files of this pack. Without a choice, the one that fits the map best is used."
                    )
                    .font(.caption)
                    .foregroundStyle(.secondary)
                }
                if pack.allowsThirdParty == false {
                    Label(
                        "According to its author, other programs should not read this pack.",
                        systemImage: "info.circle")
                }
                if !pack.problems.isEmpty {
                    Text("Problems").font(.headline)
                    ForEach(Array(pack.problems.enumerated()), id: \.offset) { _, problem in
                        Text(verbatim: problem).font(.caption).textSelection(.enabled)
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding()
        }
        .task(id: pack.file) {
            preview = nil
            let (core, file) = (PackLibrary.shared.core, pack.file)
            let data = await PreviewQueue.shared.preview { core.preview(file: file) }
            if !Task.isCancelled {
                preview = data.flatMap(NSImage.init(data:))
            }
        }
    }
}
