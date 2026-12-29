import AppKit
import MacDraftCore
import SwiftUI
import UniformTypeIdentifiers

/// Chooses what is exported and how (REQ-008, REQ-009, REQ-015, REQ-042, REQ-043).
@MainActor
struct ExportSheet: View {
    @ObservedObject var model: MapModel
    let name: String

    @Environment(\.dismiss) private var dismiss
    @State private var defaults: ExportDefaults

    private static let presets: [UInt32] = [256, 128, 300, 70, 54, 80]
    private static let (png, jpeg, webp) = ("png", "jpeg", "webp")

    init(model: MapModel, name: String) {
        self.model = model
        self.name = name
        var defaults = PackLibrary.shared.core.exportDefaults()
        if ![Self.webp, Self.jpeg].contains(defaults.format) {
            defaults.format = Self.png
        }
        _defaults = State(initialValue: defaults)
    }

    private var isWebp: Bool { defaults.format == Self.webp }
    private var isJpeg: Bool { defaults.format == Self.jpeg }
    private var isVtt: Bool { defaults.universalVtt }
    private var fileExtension: String { isVtt ? "dd2vtt" : isJpeg ? "jpg" : defaults.format }
    private var formatName: LocalizedStringKey { isVtt ? "Image Format" : "Format" }

    var body: some View {
        VStack(spacing: 0) {
            Form {
                Section {
                    levelControls
                    CompositionControls(
                        model: model, level: model.draft.level, below: $model.draft.below,
                        choosesBelow: !model.draft.hasSeveral,
                        hasBelow: levels.contains { $0.below != nil },
                        composition: $model.draft.composition)
                    Toggle("Grid", isOn: $model.draft.grid)
                }
                Section {
                    areaControls
                }
                Section {
                    fileControls
                    size
                }
                if missingCount > 0 || !notDrawn.isEmpty {
                    Section("Not everything will be visible") {
                        if missingCount > 0 {
                            Text("Textures replaced by placeholders: \(missingCount)")
                        }
                        ForEach(notDrawn, id: \.kind) { element in
                            Text(verbatim: "\(Int(element.count)) × \(elementName(element.kind))")
                        }
                    }
                }
            }
            .formStyle(.grouped)
            .onChange(of: model.draft.level) {
                if model.draft.below == model.draft.level {
                    model.draft.below = nil
                }
            }
            .onChange(of: defaults) {
                PackLibrary.shared.core.setExportDefaults(defaults: defaults)
            }
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Export…") { export() }
                    .keyboardShortcut(.defaultAction)
                    .disabled(!isPossible)
            }
            .padding()
        }
        .frame(width: 440)
        .frame(minHeight: 480, maxHeight: 720)
    }

    // MARK: Controls

    @ViewBuilder private var levelControls: some View {
        if model.info.levels.count > 1 {
            Picker("Export", selection: $model.draft.hasSeveral) {
                Text("One level").tag(false)
                Text("Several levels").tag(true)
            }
        }
        if model.draft.hasSeveral {
            ForEach(model.info.levels, id: \.index) { level in
                Toggle(isOn: isIncluded(level.index)) {
                    Text(verbatim: model.title(of: level))
                }
            }
            Toggle("Levels underneath as in the window", isOn: $model.draft.usesBelow)
        } else {
            Picker("Level", selection: $model.draft.level) {
                ForEach(model.info.levels, id: \.index) { level in
                    Text(model.title(of: level)).tag(level.index)
                }
            }
        }
    }

    private func isIncluded(_ level: UInt32) -> Binding<Bool> {
        Binding(
            get: { model.draft.levels.contains(level) },
            set: { isIncluded in
                if isIncluded {
                    model.draft.levels.insert(level)
                } else {
                    model.draft.levels.remove(level)
                }
            })
    }

    @ViewBuilder private var areaControls: some View {
        Picker("Area", selection: $model.draft.isCropped) {
            Text("Whole map").tag(false)
            Text("Part of the map").tag(true)
        }
        if model.draft.isCropped {
            TextField("Cells from the left", value: $model.draft.area.x, format: .number)
            TextField("Cells from the top", value: $model.draft.area.y, format: .number)
            TextField("Width in cells", value: $model.draft.area.width, format: .number)
            TextField("Height in cells", value: $model.draft.area.height, format: .number)
        }
        Button("Choose on the Map") { model.startChoosing() }
    }

    @ViewBuilder private var fileControls: some View {
        HStack {
            TextField("Pixels per cell", value: $defaults.ppi, format: .number.grouping(.never))
            Menu("Presets") {
                ForEach(Self.presets, id: \.self) { preset in
                    Button(String(preset)) { defaults.ppi = preset }
                }
            }
            .fixedSize()
        }
        Picker("File Type", selection: $defaults.universalVtt) {
            Text("Image").tag(false)
            Text("Universal VTT (.dd2vtt)").tag(true)
        }
        if isVtt {
            Text(
                "The file holds the image together with the walls, doors and lights of the level, for virtual tabletops."
            )
            .font(.caption).foregroundStyle(.secondary)
        }
        Picker(formatName, selection: $defaults.format) {
            Text(verbatim: "PNG").tag(Self.png)
            Text(verbatim: "JPEG").tag(Self.jpeg)
            Text(verbatim: "WebP").tag(Self.webp)
        }
        if isVtt && isWebp {
            Text("Not every virtual tabletop reads WebP inside a Universal VTT file.")
                .font(.caption).foregroundStyle(.secondary)
        }
        if isJpeg {
            Slider(value: quality, in: 1...100) {
                Text("Quality: \(Int(defaults.quality))")
            }
        }
        if isWebp {
            Toggle("Lossless", isOn: $defaults.lossless)
            if !defaults.lossless {
                Slider(value: quality, in: 1...100) {
                    Text("Quality: \(Int(defaults.quality))")
                }
            }
        }
    }

    private var quality: Binding<Double> {
        Binding(
            get: { Double(defaults.quality) },
            set: { defaults.quality = UInt8(min(max($0, 1), 100)) })
    }

    @ViewBuilder private var size: some View {
        switch check {
        case .possible(let width, let height):
            LabeledContent("Size") {
                Text("\(Int(width)) × \(Int(height)) pixels")
            }
        case .tooLargeForWebp(let highest):
            HStack {
                Label(
                    "Too large for WebP. At most \(Int(highest)) pixels per cell are possible.",
                    systemImage: "exclamationmark.triangle")
                Spacer()
                Button("Use \(Int(highest))") { defaults.ppi = highest }
            }
        case .tooLargeForJpeg(let highest):
            HStack {
                Label(
                    "Too large for JPEG. At most \(Int(highest)) pixels per cell are possible.",
                    systemImage: "exclamationmark.triangle")
                Spacer()
                Button("Use \(Int(highest))") { defaults.ppi = highest }
            }
        case .tooLarge:
            Label("The image would be too large.", systemImage: "exclamationmark.triangle")
        case .invalidArea:
            Label(
                "The area must lie on the map, with at least one pixel per cell.",
                systemImage: "exclamationmark.triangle")
        }
    }

    // MARK: Contents

    /// The levels to export, each with the one underneath.
    private var levels: [(level: UInt32, below: UInt32?)] {
        let draft = model.draft
        guard draft.hasSeveral else { return [(draft.level, draft.below)] }
        let chosen = model.info.levels.map(\.index).filter { draft.levels.contains($0) }
        return chosen.map { ($0, draft.usesBelow ? model.session.below(level: $0) : nil) }
    }

    private var visible: Set<UInt32> {
        Set(levels.flatMap { [$0.level] + ($0.below.map { [$0] } ?? []) })
    }

    private var missingCount: Int { model.missingCount(on: Array(visible)) }

    private var notDrawn: [ElementCount] {
        var counts: [String: UInt64] = [:]
        for element in visible.flatMap({ model.session.notDrawn(level: $0) }) {
            counts[element.kind, default: 0] += element.count
        }
        return counts.sorted { $0.key < $1.key }.map { ElementCount(kind: $0.key, count: $0.value) }
    }

    private var check: ExportCheck { model.session.checkExport(settings: settings) }

    private var isPossible: Bool {
        guard case .possible = check else { return false }
        return model.status.phase != .waitingForPacks && !levels.isEmpty
    }

    private var settings: ExportSettings {
        let format: ImageFormat =
            isWebp
            ? .webp(quality: defaults.lossless ? nil : defaults.quality)
            : isJpeg ? .jpeg(quality: defaults.quality) : .png
        let whole = MapArea(x: 0, y: 0, width: model.info.width, height: model.info.height)
        return ExportSettings(
            composition: model.draft.composition, grid: model.draft.grid, format: format,
            ppi: defaults.ppi, area: model.draft.isCropped ? model.draft.area : whole,
            universalVtt: isVtt)
    }

    // MARK: Files

    private func export() {
        let files = model.draft.hasSeveral ? chooseFolder() : chooseFile().map { [$0] }
        guard let files, files.count == levels.count else { return }
        let chosen = zip(levels, files).map {
            LevelFile(level: $0.level, below: $0.below, file: $1.path)
        }
        if ExportCenter.shared.start(settings, of: model.session, levels: chosen) {
            dismiss()
        }
    }

    private func title(of level: UInt32) -> String {
        model.info.levels.first { $0.index == level }.map { model.title(of: $0) } ?? ""
    }

    private func chooseFile() -> URL? {
        let panel = NSSavePanel()
        let vtt = UTType(filenameExtension: "dd2vtt", conformingTo: .json) ?? .json
        panel.allowedContentTypes = [isVtt ? vtt : isWebp ? .webP : isJpeg ? .jpeg : .png]
        panel.canCreateDirectories = true
        let suffix = model.info.levels.count > 1 ? " – " + title(of: model.draft.level) : ""
        panel.nameFieldStringValue = (name + suffix).replacingOccurrences(of: "/", with: "-")
        return panel.runModal() == .OK ? panel.url : nil
    }

    /// One file for each level in a folder. Asks before any is replaced.
    private func chooseFolder() -> [URL]? {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.canCreateDirectories = true
        panel.message =
            isVtt
            ? String(localized: "Choose the folder for the files.")
            : String(localized: "Choose the folder for the images.")
        panel.prompt = String(localized: "Export")
        guard panel.runModal() == .OK, let folder = panel.url else { return nil }
        let titles = levels.map { title(of: $0.level) }
        let names = exportFileNames(map: name, levels: titles, extension: fileExtension)
        let files = names.map { folder.appendingPathComponent($0) }
        let existingCount = files.filter { FileManager.default.fileExists(atPath: $0.path) }.count
        guard existingCount > 0 else { return files }
        let alert = NSAlert()
        alert.messageText =
            isVtt
            ? String(localized: "Files that already exist: \(existingCount)")
            : String(localized: "Images that already exist: \(existingCount)")
        alert.informativeText = String(localized: "They are replaced if you continue.")
        alert.addButton(withTitle: String(localized: "Replace"))
        alert.addButton(withTitle: String(localized: "Cancel"))
        return alert.runModal() == .alertFirstButtonReturn ? files : nil
    }
}
