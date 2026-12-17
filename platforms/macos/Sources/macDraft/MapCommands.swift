import SwiftUI

/// Commands for the map in the front window (REQ-005 to REQ-007).
@MainActor
struct MapCommands: Commands {
    @FocusedObject private var model: MapModel?

    var body: some Commands {
        CommandGroup(after: .importExport) {
            Button("Export Image…") { model?.showsExport = true }
                .keyboardShortcut("e")
                .disabled(model == nil)
        }
        CommandGroup(before: .toolbar) {
            Group {
                Button("Zoom In") { model?.session.zoomBy(factor: 1.25) }
                    .keyboardShortcut("+")
                Button("Zoom Out") { model?.session.zoomBy(factor: 0.8) }
                    .keyboardShortcut("-")
                Button("Actual Size") { model?.session.actualSize() }
                    .keyboardShortcut("0")
                Button("Fit to Window") { model?.session.fit() }
                    .keyboardShortcut("9")
                Divider()
                Toggle(
                    "Grid",
                    isOn: Binding(get: { model?.grid ?? false }, set: { model?.grid = $0 })
                )
                .keyboardShortcut("g", modifiers: [])
                Divider()
                Button("Level Above") { model?.session.stepLevel(by: -1) }
                    .keyboardShortcut(.pageUp, modifiers: [])
                Button("Level Below") { model?.session.stepLevel(by: 1) }
                    .keyboardShortcut(.pageDown, modifiers: [])
                Divider()
            }
            .disabled(model == nil)
        }
    }
}
