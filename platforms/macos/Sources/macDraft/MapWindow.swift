import MacDraftCore
import SwiftUI

@MainActor
struct MapWindow: View {
    private let name: String
    @StateObject private var model: MapModel
    @ObservedObject private var library = PackLibrary.shared
    @State private var isChoosing = false

    init(content: MapContent, name: String) {
        self.name = name
        _model = StateObject(wrappedValue: MapModel(content: content))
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
                    SettingsLink { Text("Open Settings…") }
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
                Picker("Level", selection: $model.level) {
                    ForEach(model.info.levels, id: \.index) { level in
                        Text(model.title(of: level)).tag(Optional(level.index))
                    }
                }
                .help("Shown level")
            }
            ToolbarItem {
                Button("Export", systemImage: "square.and.arrow.up") { model.showsExport = true }
                    .help("Save the map as an image")
            }
            ToolbarItem {
                Toggle("Grid", systemImage: "grid", isOn: $model.grid)
                    .help("Show or hide the grid")
            }
        }
        .inspector(isPresented: $model.showsMissing) {
            MissingList(model: model)
        }
        .sheet(isPresented: $model.showsExport) {
            ExportSheet(model: model, name: name)
        }
        .focusedSceneObject(model)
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
            if !status.notDrawn.isEmpty {
                let count = status.notDrawn.reduce(0) { $0 + Int($1.count) }
                Notice(title: "\(count) elements not displayed", image: "eye.slash") {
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
