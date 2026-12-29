import MacDraftCore
import SwiftUI

/// The grid, the wear and the ambient light of the map, and its levels (REQ-046). Every change shows
/// at once; creating, deleting and ordering levels gives a new map without steps to take back.
@MainActor
struct MapSettingsPanel: View {
    @ObservedObject var model: MapModel

    @State private var chosenLevel: UInt32?
    @State private var asksForNewLevel = false
    @State private var asksToDelete = false
    @State private var problem: String?

    private var look: MapLook { model.session.mapLook() }

    var body: some View {
        VStack(spacing: 0) {
            Form {
                mapSection
                levelSection
                levelsSection
            }
            .formStyle(.grouped)
            HStack {
                if let problem {
                    Label(problem, systemImage: "exclamationmark.triangle").font(.caption)
                }
                Spacer()
                Button("Done") { model.showsSettings = false }
            }
            .padding(12)
        }
        .sheet(isPresented: $asksForNewLevel) {
            NewLevelSheet(levels: model.info.levels) { label, copyOf, switchTo in
                asksForNewLevel = false
                problem = model.changeLevels {
                    try $0.withNewLevel(label: label, copyOf: copyOf, switchTo: switchTo)
                }
            } cancel: {
                asksForNewLevel = false
            }
        }
        .alert("Delete the level?", isPresented: $asksToDelete) {
            Button("Delete", role: .destructive) { deleteLevel() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Deleting a level cannot be undone and clears the steps to take back.")
        }
    }

    // MARK: Map

    private var mapSection: some View {
        Section("Map") {
            Picker("Grid", selection: gridStyle) {
                Text("Dashes").tag(GridStyle?.some(.dashes))
                Text("Dotted").tag(GridStyle?.some(.dotted))
                Text("Narrow Line").tag(GridStyle?.some(.narrowLine))
                Text("Thick Line").tag(GridStyle?.some(.thickLine))
                if look.gridStyle == nil {
                    Text("Other").tag(GridStyle?.none)
                }
            }
            ColorField(
                "Grid Color", palette: model.session.gridPalette(), color: look.gridColor
            ) { color in
                model.edit { $0.setGridColor(color: color) }
            }
            Picker("Wear", selection: wear) {
                Text("None").tag(WearChoice.none)
                Text("Grime").tag(WearChoice.grime)
                Text("Dust").tag(WearChoice.dust)
                Text("Noise").tag(WearChoice.noise)
                Text("Scratched").tag(WearChoice.scratched)
                if look.wear == .other {
                    Text("Other").tag(WearChoice.other)
                }
            }
        }
    }

    private var gridStyle: Binding<GridStyle?> {
        Binding(
            get: { look.gridStyle },
            set: { style in
                guard let style else { return }
                model.edit { $0.setGridStyle(style: style) }
            })
    }

    private var wear: Binding<WearChoice> {
        Binding(
            get: { look.wear },
            set: { wear in model.edit { $0.setBuildingWear(wear: wear) } })
    }

    // MARK: Level

    private var levelSection: some View {
        Section {
            ColorField(
                "Ambient Light", palette: [], color: model.session.ambientLight()
            ) { color in
                model.edit { $0.setAmbientLight(color: color) }
            }
        } header: {
            Text("Level \(shownTitle)")
        } footer: {
            Text("The light where no light source shines, as it appears with lighting on.")
                .font(.caption).foregroundStyle(.secondary)
        }
    }

    private var shownTitle: String {
        model.info.levels.first { $0.index == model.status.level }.map { model.title(of: $0) } ?? ""
    }

    // MARK: Levels

    private var levelsSection: some View {
        Section {
            List(selection: $chosenLevel) {
                ForEach(model.info.levels, id: \.index) { level in
                    LevelRow(level: level) { label in
                        model.edit { $0.renameLevel(index: level.index, label: label) }
                    }
                    .tag(level.index)
                }
                .onMove(perform: move)
            }
            .frame(minHeight: 120)
            HStack {
                Button("Add Level…") { asksForNewLevel = true }
                Button("Delete Level…") { asksToDelete = true }
                    .disabled(model.info.levels.count < 2 || levelToDelete == nil)
            }
        } header: {
            Text("Levels")
        } footer: {
            Text(
                "The first level lies on top. Adding, deleting and moving levels clear the steps to take back."
            )
            .font(.caption).foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var levelToDelete: UInt32? { chosenLevel ?? model.status.level }

    private func move(from source: IndexSet, to destination: Int) {
        var order = model.info.levels.map(\.index)
        order.move(fromOffsets: source, toOffset: destination)
        guard order != model.info.levels.map(\.index) else { return }
        problem = model.changeLevels { try $0.withLevelOrder(order: order) }
    }

    private func deleteLevel() {
        guard let index = levelToDelete else { return }
        problem = model.changeLevels { try $0.withoutLevel(index: index) }
    }
}

/// The name of a level, changed in place.
@MainActor
private struct LevelRow: View {
    let level: LevelName
    let rename: (String) -> Void

    @State private var label = ""

    var body: some View {
        TextField("Name", text: $label)
            .labelsHidden()
            .onSubmit {
                let trimmed = label.trimmingCharacters(in: .whitespaces)
                if trimmed.isEmpty {
                    label = level.label
                } else if trimmed != level.label {
                    rename(trimmed)
                }
            }
            .onAppear { label = level.label }
            .onChange(of: level.label) { label = level.label }
    }
}

/// Name, an optional level to copy and whether to switch to the new level.
@MainActor
private struct NewLevelSheet: View {
    let levels: [LevelName]
    let create: (String, UInt32?, Bool) -> Void
    let cancel: () -> Void

    @State private var label = String(localized: "New Level")
    @State private var copyOf: UInt32?
    @State private var switchTo = true

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("New Level").font(.headline)
            Form {
                TextField("Name", text: $label)
                Picker("Copy of", selection: $copyOf) {
                    Text("None").tag(UInt32?.none)
                    ForEach(levels, id: \.index) { level in
                        Text(verbatim: level.label).tag(UInt32?.some(level.index))
                    }
                }
                Toggle("Switch to the new level", isOn: $switchTo)
            }
            Text("The new level lies on top of the others.")
                .font(.caption).foregroundStyle(.secondary)
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { cancel() }
                    .keyboardShortcut(.cancelAction)
                Button("Add") { create(label, copyOf, switchTo) }
                    .keyboardShortcut(.defaultAction)
                    .disabled(label.trimmingCharacters(in: .whitespaces).isEmpty)
            }
        }
        .padding(20)
        .frame(width: 360)
    }
}
