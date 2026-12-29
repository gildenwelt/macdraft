import AppKit
import MacDraftCore
import SwiftUI
import UniformTypeIdentifiers

/// Builds packs from folders of raw assets (REQ-045). The build goes on when the window is closed.
@MainActor
final class PackBuilder: ObservableObject {
    static let shared = PackBuilder()

    @Published private(set) var folder: PackFolder?
    @Published private(set) var scan: PackScan?
    @Published private(set) var scanProblem: String?
    @Published var form = PackForm(
        name: "", version: "1", author: "", keywords: "", allowsThirdParty: false,
        overridesColor: false, minRedness: 0.1, redTolerance: 0.04, minSaturation: 0)
    @Published var thumbnails = true
    @Published private(set) var progress: PackProgress?
    @Published private(set) var target: URL?

    private var building: PackBuilding?
    private let relay = Relay()
    private var core: Core { PackLibrary.shared.core }

    private init() {
        let defaults = PackLibrary.shared.core.packBuildDefaults()
        thumbnails = defaults.thumbnails
        form.author = defaults.author
        relay.action = { [weak self] in
            guard let self, let building = self.building else { return }
            self.progress = building.progress()
            if case .finished = self.progress {
                // A pack in a pack folder is found at once.
                PackLibrary.shared.search()
            }
        }
        if let folder = defaults.folder {
            choose(PackLibrary.located(folder))
        }
    }

    var isRunning: Bool {
        if case .running = progress { return true }
        return false
    }

    var canBuild: Bool {
        scan != nil && !isRunning && !form.name.trimmingCharacters(in: .whitespaces).isEmpty
    }

    func choose(_ folder: PackFolder) {
        self.folder = folder
        scan = nil
        scanProblem = nil
        progress = nil
        let (core, path) = (core, folder.path)
        Task {
            let result = await Task.detached {
                Result(catching: { try core.scanPack(folder: path) })
            }.value
            guard self.folder?.path == path else { return }
            switch result {
            case .success(let scan):
                self.scan = scan
                // An earlier build fills the form; otherwise the author stays.
                if !scan.form.name.isEmpty {
                    let author = scan.form.author.isEmpty ? form.author : scan.form.author
                    form = scan.form
                    form.author = author
                }
            case .failure(let error):
                if let failure = error as? PackBuildError, case .Failed(let reason) = failure {
                    scanProblem = reason
                } else {
                    scanProblem = error.localizedDescription
                }
            }
            storeDefaults()
        }
    }

    func build(to target: URL) {
        guard let folder, canBuild else { return }
        storeDefaults()
        self.target = target
        building = core.buildPack(
            folder: folder.path, form: form, thumbnails: thumbnails, target: target.path,
            observer: relay)
        progress = building?.progress()
    }

    /// Ends a running build, leaves the file that was there, and reports when nothing is left.
    func cancel(then finish: @escaping @MainActor () -> Void = {}) {
        guard let building else { return finish() }
        building.cancel()
        Task {
            await Task.detached { building.wait() }.value
            finish()
        }
    }

    private func storeDefaults() {
        core.setPackBuildDefaults(
            defaults: PackBuildDefaults(folder: folder, author: form.author, thumbnails: thumbnails))
    }
}

@MainActor
struct PackBuilderWindow: View {
    @ObservedObject private var builder = PackBuilder.shared
    @ObservedObject private var library = PackLibrary.shared

    var body: some View {
        VStack(spacing: 0) {
            Form {
                folderSection
                Section("Description") {
                    TextField("Name", text: $builder.form.name)
                    TextField("Version", text: $builder.form.version)
                    TextField("Author", text: $builder.form.author)
                    TextField("Keywords", text: $builder.form.keywords)
                    Toggle(
                        "Allow other mapping software to read the pack",
                        isOn: $builder.form.allowsThirdParty)
                }
                Section {
                    Toggle("Embed Thumbnails", isOn: $builder.thumbnails)
                } footer: {
                    Text("Only the original program shows them; macDraft makes its own.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                Section {
                    Toggle("Own Thresholds for Custom Colours", isOn: $builder.form.overridesColor)
                    if builder.form.overridesColor {
                        threshold("Minimum Redness", $builder.form.minRedness)
                        threshold("Redness Tolerance", $builder.form.redTolerance)
                        threshold("Minimum Saturation", $builder.form.minSaturation)
                    }
                } footer: {
                    Text("They decide which parts of colourable objects take on a colour.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                if let notes = builder.scan?.notes, !notes.isEmpty {
                    Section("Notes") {
                        ForEach(notes, id: \.self) { note in
                            Label(note, systemImage: "exclamationmark.triangle")
                                .font(.caption)
                        }
                    }
                }
            }
            .formStyle(.grouped)
            .disabled(builder.isRunning)
            Divider()
            footer.padding(12)
        }
        .frame(minWidth: 520, minHeight: 480)
    }

    private var folderSection: some View {
        Section {
            LabeledContent("Folder") {
                HStack {
                    if let folder = builder.folder {
                        Text(verbatim: folder.path).lineLimit(1).truncationMode(.middle)
                    } else {
                        Text("None").foregroundStyle(.secondary)
                    }
                    Button("Choose Folder…") { chooseFolder() }
                }
            }
            if let problem = builder.scanProblem {
                Label(problem, systemImage: "exclamationmark.triangle").font(.caption)
            } else if let scan = builder.scan {
                let size = ByteCountFormatter.string(fromByteCount: Int64(scan.size), countStyle: .file)
                Text("\(Int(scan.fileCount)) files, \(size)").foregroundStyle(.secondary)
                if scan.hasId {
                    Text("The pack keeps the id of its earlier build, so maps keep finding it.")
                        .font(.caption).foregroundStyle(.secondary)
                }
            }
        } header: {
            Text("Raw Assets")
        } footer: {
            Text(
                "The folder holds textures and data as for the original. macDraft writes only pack.json into it, which keeps the id of the pack."
            )
            .font(.caption).foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func threshold(_ title: LocalizedStringKey, _ value: Binding<Double>) -> some View {
        TextField(title, value: value, format: .number.precision(.fractionLength(0...3)))
    }

    @ViewBuilder private var footer: some View {
        HStack {
            switch builder.progress {
            case .running(let writing, let done, let total):
                Text(writing ? LocalizedStringKey("Writing the pack") : LocalizedStringKey("Making thumbnails"))
                    .lineLimit(1)
                if total == 0 {
                    ProgressView().progressViewStyle(.linear)
                } else {
                    ProgressView(value: Double(done), total: Double(total))
                }
                Button("Cancel") { builder.cancel() }
            case .finished(_, let files, let notes):
                Label("Written with \(Int(files)) files", systemImage: "checkmark.circle")
                    .help(notes.joined(separator: "\n"))
                if !notes.isEmpty {
                    Image(systemName: "exclamationmark.triangle").help(notes.joined(separator: "\n"))
                }
                Spacer()
                if let target = builder.target {
                    Button("Show in Finder") {
                        NSWorkspace.shared.activateFileViewerSelecting([target])
                    }
                }
            case .cancelled:
                Text("Cancelled").foregroundStyle(.secondary)
                Spacer()
            case .failed(let reason):
                Label("The pack could not be written: \(reason)", systemImage: "exclamationmark.triangle")
                    .lineLimit(2)
                Spacer()
            case nil:
                Spacer()
            }
            if !builder.isRunning {
                Button("Create…") { create() }
                    .keyboardShortcut(.defaultAction)
                    .disabled(!builder.canBuild)
            }
        }
    }

    private func chooseFolder() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = false
        panel.message = String(localized: "Choose the folder with the raw assets of the pack.")
        if let folder = builder.folder {
            panel.directoryURL = URL(fileURLWithPath: folder.path)
        }
        guard panel.runModal() == .OK, let url = panel.url else { return }
        builder.choose(PackFolder(path: url.path, bookmark: PackLibrary.bookmark(of: url)))
    }

    private func create() {
        let panel = NSSavePanel()
        let name = builder.form.name.trimmingCharacters(in: .whitespaces)
        panel.nameFieldStringValue = "\(name).dungeondraft_pack"
        panel.allowedContentTypes = [
            UTType(filenameExtension: "dungeondraft_pack", conformingTo: .data) ?? .data
        ]
        if let first = library.folders.first {
            panel.directoryURL = URL(fileURLWithPath: first.path)
        }
        panel.message = String(localized: "Packs in a pack folder appear in the library at once.")
        guard panel.runModal() == .OK, let url = panel.url else { return }
        builder.build(to: url)
    }
}
