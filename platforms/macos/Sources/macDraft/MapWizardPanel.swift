import MacDraftCore
import SwiftUI

/// Rolls the floor plan of the shown level, a dungeon or a cave, as often as the user likes; each
/// roll is one step that can be taken back (REQ-044).
@MainActor
struct MapWizardPanel: View {
    @ObservedObject var model: MapModel

    @State private var design = MapDesign.dungeon
    @State private var boundary = 1.0
    @State private var complexity = 0.5
    @State private var density = 0.5
    @State private var tileset: String?
    @State private var wall: String?

    private static let largestBoundary = Double(wizardBoundaryLimit())

    init(model: MapModel) {
        self.model = model
        _wall = State(initialValue: model.brush.floorWall)
    }

    private var canGenerate: Bool { design == .cave || tileset != nil }

    var body: some View {
        VStack(spacing: 0) {
            Form {
                Text("Map Wizard").font(.headline)
                Picker("Design", selection: $design) {
                    Text("Dungeon").tag(MapDesign.dungeon)
                    Text("Cave").tag(MapDesign.cave)
                }
                .pickerStyle(.segmented)
                Slider(value: $boundary, in: 0...Self.largestBoundary, step: 1) {
                    Text("Boundary: \(Int(boundary)) cells")
                }
                Slider(value: $complexity, in: 0...1) { Text("Complexity") }
                Slider(value: $density, in: 0...1) { Text("Density") }
                Text(
                    "Generate replaces the floors, the walls of buildings and the cave of the level; everything else stays. Each result can be undone."
                )
                .font(.caption).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
                HStack {
                    if !canGenerate {
                        Text("Choose a floor below.").font(.caption).foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button("Finish") { model.showsWizard = false }
                    Button("Generate") { generate() }
                        .keyboardShortcut(.defaultAction)
                        .disabled(!canGenerate)
                }
            }
            .padding(12)
            if design == .dungeon {
                Divider()
                heading("Floor")
                TextureBrowser(model: model, kind: .buildings) {
                    EmptyView()
                } tile: { choice in
                    TextureTile(choice: choice, isChosen: choice.path == tileset) {
                        tileset = choice.path
                    }
                }
                Divider()
                heading("Walls")
                TextureBrowser(model: model, kind: .walls) {
                    Button("No Wall") { wall = nil }
                        .disabled(wall == nil)
                } tile: { choice in
                    TextureTile(choice: choice, isChosen: choice.path == wall) {
                        wall = choice.path
                    }
                }
            } else {
                Spacer()
            }
        }
    }

    private func heading(_ title: LocalizedStringKey) -> some View {
        Text(title).font(.headline)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding([.horizontal, .top], 12)
    }

    private func generate() {
        let (design, tileset, wall) = (design, tileset ?? "", wall)
        let (boundary, complexity, density) = (UInt32(boundary), complexity, density)
        model.edit {
            $0.generate(
                design: design, boundary: boundary, complexity: complexity, density: density,
                tileset: tileset, wall: wall)
        }
    }
}
