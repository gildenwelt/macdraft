import AppKit
import MacDraftCore
import SwiftUI
import UniformTypeIdentifiers

/// Chooses what is exported and how (REQ-008, REQ-009).
@MainActor
struct ExportSheet: View {
    @ObservedObject var model: MapModel
    let name: String

    private enum FileType: String {
        case png, webp
    }

    @Environment(\.dismiss) private var dismiss
    @AppStorage("exportType") private var type = FileType.png
    @AppStorage("exportPpi") private var ppi = 256
    @AppStorage("exportQuality") private var quality = 90.0
    @AppStorage("exportLossless") private var isLossless = false
    @State private var level: UInt32
    @State private var grid: Bool
    @State private var isCropped = false
    @State private var left = 0
    @State private var top = 0
    @State private var width: Int
    @State private var height: Int

    private static let presets = [256, 128, 300, 70, 54, 80]

    init(model: MapModel, name: String) {
        self.model = model
        self.name = name
        _level = State(initialValue: model.level ?? 0)
        _grid = State(initialValue: model.grid)
        _width = State(initialValue: Int(model.info.width))
        _height = State(initialValue: Int(model.info.height))
    }

    var body: some View {
        VStack(spacing: 0) {
            Form {
                Section {
                    Picker("Level", selection: $level) {
                        ForEach(model.info.levels, id: \.index) { level in
                            Text(model.title(of: level)).tag(level.index)
                        }
                    }
                    Picker("Area", selection: $isCropped) {
                        Text("Whole map").tag(false)
                        Text("Part of the map").tag(true)
                    }
                    if isCropped {
                        TextField("Cells from the left", value: $left, format: .number)
                        TextField("Cells from the top", value: $top, format: .number)
                        TextField("Width in cells", value: $width, format: .number)
                        TextField("Height in cells", value: $height, format: .number)
                    }
                    Toggle("Grid", isOn: $grid)
                }
                Section {
                    HStack {
                        TextField("Pixels per cell", value: $ppi, format: .number.grouping(.never))
                        Menu("Presets") {
                            ForEach(Self.presets, id: \.self) { preset in
                                Button(String(preset)) { ppi = preset }
                            }
                        }
                        .fixedSize()
                    }
                    Picker("Format", selection: $type) {
                        Text("PNG").tag(FileType.png)
                        Text("WebP").tag(FileType.webp)
                    }
                    if type == .webp {
                        Toggle("Lossless", isOn: $isLossless)
                        if !isLossless {
                            Slider(value: $quality, in: 1...100) {
                                Text("Quality: \(Int(quality))")
                            }
                        }
                    }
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
        .frame(minHeight: 420, maxHeight: 640)
    }

    private var missingCount: Int { model.missingCount(on: level) }
    private var notDrawn: [ElementCount] { model.session.notDrawn(level: level) }
    private var check: ExportCheck { model.session.checkExport(settings: settings) }

    private var isPossible: Bool {
        guard case .possible = check else { return false }
        return model.status.phase != .waitingForPacks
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
                Button("Use \(Int(highest))") { ppi = Int(highest) }
            }
        case .tooLarge:
            Label("The image would be too large.", systemImage: "exclamationmark.triangle")
        case .invalidArea:
            Label(
                "The area must lie on the map, with at least one pixel per cell.",
                systemImage: "exclamationmark.triangle")
        }
    }

    private var settings: ExportSettings {
        let format: ImageFormat
        switch type {
        case .png: format = .png
        case .webp: format = .webp(quality: isLossless ? nil : UInt8(clamping: Int(quality)))
        }
        return ExportSettings(
            level: level, grid: grid, format: format, ppi: UInt32(clamping: ppi),
            x: isCropped ? UInt32(clamping: left) : 0,
            y: isCropped ? UInt32(clamping: top) : 0,
            width: isCropped ? UInt32(clamping: width) : model.info.width,
            height: isCropped ? UInt32(clamping: height) : model.info.height)
    }

    private func export() {
        let panel = NSSavePanel()
        panel.allowedContentTypes = [type == .png ? .png : .webP]
        panel.canCreateDirectories = true
        let shown = model.info.levels.first { $0.index == level }
        let suffix = model.info.levels.count > 1 ? shown.map { " – " + model.title(of: $0) } : nil
        panel.nameFieldStringValue = (name + (suffix ?? "")).replacingOccurrences(of: "/", with: "-")
        guard panel.runModal() == .OK, let file = panel.url else { return }
        if ExportCenter.shared.start(settings, of: model.session, to: file) {
            dismiss()
        }
    }
}
