import MacDraftCore
import SwiftUI

@MainActor
struct MapWindow: View {
    @ObservedObject var model: MapModel
    @ObservedObject private var library = PackLibrary.shared
    @State private var isChoosing = false
    @State private var showsComposition = false

    init(model: MapModel) {
        self.model = model
    }

    var body: some View {
        VStack(spacing: 0) {
            if library.folders.isEmpty {
                HStack {
                    Label(
                        "Choose the folder with your asset packs to see all textures.",
                        systemImage: "shippingbox")
                    Spacer()
                    Button("Choose Folder…") { isChoosing = true }
                }
                .padding(8)
                Divider()
            } else if library.isEmpty {
                HStack {
                    Label(
                        "The chosen folders contain no asset packs.",
                        systemImage: "exclamationmark.triangle")
                    Spacer()
                    Button("Open Settings…") { AppWindows.showSettings() }
                }
                .padding(8)
                Divider()
            }
            if model.isChoosing {
                HStack {
                    Label(
                        "Drag over the part of the map that you want to export.",
                        systemImage: "crop")
                    Spacer()
                    Button("Cancel") { model.finishChoosing(nil) }
                        .keyboardShortcut(.cancelAction)
                }
                .padding(8)
                Divider()
            }
            MapCanvas(model: model)
                .overlay { message }
                .overlay { mark }
            Divider()
            ExportList()
            StatusBar(model: model)
        }
        .frame(minWidth: 480, minHeight: 320)
        .toolbar {
            ToolbarItem {
                Button("Undo", systemImage: "arrow.uturn.backward") { model.undo() }
                    .disabled(!model.canUndo)
                    .help("Take back the last change")
            }
            ToolbarItem {
                Button("Redo", systemImage: "arrow.uturn.forward") { model.redo() }
                    .disabled(!model.canRedo)
                    .help("Repeat the change taken back")
            }
            ToolbarItem {
                Picker("Level", selection: $model.level) {
                    ForEach(model.info.levels, id: \.index) { level in
                        Text(model.title(of: level)).tag(Optional(level.index))
                    }
                }
                .help("Shown level")
            }
            ToolbarItem {
                Button("Level Underneath", systemImage: "square.3.layers.3d") {
                    showsComposition = true
                }
                .help("Show another level underneath, or use a camera filter")
                .popover(isPresented: $showsComposition, arrowEdge: .bottom) {
                    Form {
                        CompositionControls(
                            model: model, level: model.level, below: $model.below,
                            hasBelow: model.below != nil, composition: $model.composition)
                    }
                    .formStyle(.grouped)
                    .frame(width: 400)
                    .fixedSize(horizontal: false, vertical: true)
                }
            }
            ToolbarItem {
                Button("Export", systemImage: "square.and.arrow.up") { model.startExport() }
                    .help("Save the map as an image")
            }
            ToolbarItem {
                Toggle("Grid", systemImage: "grid", isOn: $model.grid)
                    .help("Show or hide the grid")
            }
            ToolbarItem {
                Toggle("Light", systemImage: "lightbulb", isOn: $model.light)
                    .help("Show the level with or without its light")
            }
            ToolbarItem {
                Toggle("Library", systemImage: "books.vertical", isOn: $model.showsLibrary)
                    .help("Find objects, paths and walls and place them on the map")
            }
            ToolbarItem {
                Toggle("Selection", systemImage: "slider.horizontal.3", isOn: $model.showsSelection)
                    .help("Show and change what is selected")
            }
        }
        .inspector(isPresented: $model.showsInspector) {
            Group {
                if model.showsSettings {
                    MapSettingsPanel(model: model)
                } else if model.showsWizard {
                    MapWizardPanel(model: model)
                } else if model.showsSelection {
                    SelectionInspector(model: model)
                } else if model.showsLibrary {
                    ObjectLibrary(model: model)
                } else if let path = model.replacing {
                    TexturePicker(model: model, path: path).id(path)
                } else {
                    MissingList(model: model)
                }
            }
            .inspectorColumnWidth(min: 260, ideal: 340, max: 720)
        }
        .sheet(isPresented: $model.showsExport) {
            ExportSheet(model: model, name: model.name)
        }
        .sheet(isPresented: $model.showsResize) {
            ResizeSheet(model: model)
        }
        .packFolderChooser(isPresented: $isChoosing)
    }

    /// Points at the place that was chosen in the list. It is in the middle of the window.
    @ViewBuilder private var mark: some View {
        if let mark = model.mark {
            Circle()
                .stroke(.yellow, lineWidth: 4)
                .shadow(radius: 3)
                .frame(width: 72, height: 72)
                .allowsHitTesting(false)
                .task(id: mark) {
                    try? await Task.sleep(for: .seconds(1.5))
                    if !Task.isCancelled {
                        model.mark = nil
                    }
                }
        }
    }

    @ViewBuilder private var message: some View {
        switch model.status.phase {
        case .waitingForPacks:
            ProgressView("Reading asset packs…")
                .padding()
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 8))
        case .failed(let reason):
            ContentUnavailableView {
                Label("The map cannot be displayed", systemImage: "exclamationmark.triangle")
            } description: {
                Text(reason)
            }
            .background(.regularMaterial)
        case .preparing, .ready:
            EmptyView()
        }
    }
}

/// Problems on the left (REQ-003, REQ-011), position and scale on the right (REQ-005).
@MainActor
struct StatusBar: View {
    @ObservedObject var model: MapModel

    private var status: SessionStatus { model.status }

    var body: some View {
        HStack(spacing: 16) {
            if model.info.isOldFormat {
                Label("Older map format", systemImage: "clock")
                    .help("The map was written by an older version. Some things may look different.")
            }
            if model.missingCount > 0 {
                Button {
                    model.showsMissing.toggle()
                } label: {
                    Label(
                        "\(model.missingCount) textures missing",
                        systemImage: "photo.badge.exclamationmark")
                }
                .buttonStyle(.borderless)
            }
            if !model.replaced.isEmpty {
                let count = model.replaced.count
                Button {
                    model.showsMissing.toggle()
                } label: {
                    Label("\(count) textures replaced", systemImage: "photo.on.rectangle")
                }
                .buttonStyle(.borderless)
            }
            if model.replacedFontCount > 0 {
                Button {
                    model.showsMissing.toggle()
                } label: {
                    Label("\(model.replacedFontCount) fonts replaced", systemImage: "textformat")
                }
                .buttonStyle(.borderless)
            }
            if !status.notDrawn.isEmpty {
                let count = status.notDrawn.reduce(0) { $0 + Int($1.count) }
                Notice(title: "\(count) elements incomplete", image: "eye.slash") {
                    ForEach(status.notDrawn, id: \.kind) { element in
                        Text(verbatim: "\(Int(element.count)) × \(elementName(element.kind))")
                    }
                }
            }
            if model.info.issues > 0 {
                Label("\(Int(model.info.issues)) unknown entries", systemImage: "questionmark.circle")
                    .help("The file contains things that macDraft does not know.")
            }
            Spacer()
            if model.showsPerformance {
                TimelineView(.periodic(from: .now, by: 0.5)) { _ in
                    performance(model.session.performance())
                }
            }
            if status.isLoading {
                ProgressView().controlSize(.mini)
            }
            if let cell = model.pointer {
                Text(verbatim: "\(Self.number(cell.column)) : \(Self.number(cell.row))")
                    .help("Position in cells")
            }
            Text(status.scale, format: .percent.precision(.fractionLength(0)))
                .frame(width: 52, alignment: .trailing)
        }
        .font(.callout.monospacedDigit())
        .lineLimit(1)
        .padding(.horizontal, 10)
        .frame(height: 26)
    }

    /// In milliseconds. At 60 pictures per second there are 16.7 for each.
    private func performance(_ times: Performance) -> some View {
        let opening = times.opening.map { String(format: "%.0f", $0) } ?? "–"
        let mean = times.pictures > 0 ? String(format: "%.1f", times.mean) : "–"
        let longest = times.pictures > 0 ? String(format: "%.1f", times.longest) : "–"
        return Text("Opened in \(opening) ms, drawn in \(mean) ms, at most \(longest) ms")
            .help("Opening counts from when the packs are known. Drawing covers the last two seconds.")
    }

    private static func number(_ value: Double) -> String {
        value.formatted(.number.precision(.fractionLength(1)))
    }
}

/// Kinds without a translation keep their name from the Rust code.
func elementName(_ kind: String) -> String {
    let fallback = kind.replacingOccurrences(of: "_", with: " ")
    return Bundle.main.localizedString(forKey: "kind.\(kind)", value: fallback, table: nil)
}

/// A short text in the status bar that shows details on demand.
private struct Notice<Details: View>: View {
    let title: LocalizedStringKey
    let image: String
    @ViewBuilder let details: () -> Details
    @State private var isOpen = false

    var body: some View {
        Button {
            isOpen = true
        } label: {
            Label(title, systemImage: image)
        }
        .buttonStyle(.borderless)
        .popover(isPresented: $isOpen) {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 4) {
                    details()
                }
                .textSelection(.enabled)
                .padding()
            }
            .frame(width: 440)
            .frame(maxHeight: 320)
        }
    }
}
