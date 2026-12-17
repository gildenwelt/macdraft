import MacDraftCore
import SwiftUI

@MainActor
struct MapWindow: View {
    @StateObject private var model: MapModel
    @ObservedObject private var library = PackLibrary.shared
    @State private var isChoosing = false

    init(content: MapContent) {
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
            }
            MapCanvas(model: model)
                .overlay { message }
            Divider()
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
                Toggle("Grid", systemImage: "grid", isOn: $model.grid)
                    .help("Show or hide the grid")
            }
        }
        .focusedSceneObject(model)
        .packFolderChooser(isPresented: $isChoosing)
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
            if !status.missing.isEmpty || !status.failed.isEmpty {
                let count = status.missing.count + status.failed.count
                Notice(title: "\(count) textures missing", image: "photo.badge.exclamationmark") {
                    ForEach(status.missing + status.failed, id: \.self) { Text($0) }
                }
            }
            if !status.notDrawn.isEmpty {
                let count = status.notDrawn.reduce(0) { $0 + Int($1.count) }
                Notice(title: "\(count) elements not displayed", image: "eye.slash") {
                    ForEach(status.notDrawn, id: \.kind) { element in
                        Text(verbatim: "\(Int(element.count)) × \(Self.name(of: element.kind))")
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

    /// Kinds without a translation keep their name from the Rust code.
    private static func name(of kind: String) -> String {
        let fallback = kind.replacingOccurrences(of: "_", with: " ")
        return Bundle.main.localizedString(forKey: "kind.\(kind)", value: fallback, table: nil)
    }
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
