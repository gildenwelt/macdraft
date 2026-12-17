import AppKit
import SwiftUI

/// Commands for the map in the front window (REQ-005 to REQ-007).
@MainActor
struct MapCommands: Commands {
    @FocusedObject private var model: MapModel?

    var body: some Commands {
        CommandGroup(replacing: .appInfo) {
            Button("About macDraft") { showAbout() }
        }
        CommandGroup(after: .importExport) {
            Button("Export Image…") { model?.startExport() }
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
                Toggle(
                    "Light",
                    isOn: Binding(get: { model?.light ?? false }, set: { model?.light = $0 })
                )
                .keyboardShortcut("l", modifiers: [])
                Toggle(
                    "Show Level Underneath",
                    isOn: Binding(
                        get: { model?.showsBelow ?? false }, set: { model?.showsBelow = $0 })
                )
                .keyboardShortcut("b", modifiers: [])
                .disabled((model?.info.levels.count ?? 0) < 2)
                Divider()
                Button("Level Above") { model?.session.stepLevel(by: -1) }
                    .keyboardShortcut(.pageUp, modifiers: [])
                Button("Level Below") { model?.session.stepLevel(by: 1) }
                    .keyboardShortcut(.pageDown, modifiers: [])
                Divider()
                Toggle(
                    "Show Performance",
                    isOn: Binding(
                        get: { model?.showsPerformance ?? false },
                        set: { model?.showsPerformance = $0 })
                )
                Divider()
            }
            .disabled(model == nil)
        }
    }

    /// The usual window, with the licence of macDraft and those of everything that is built in.
    private func showAbout() {
        let files = [
            Bundle.main.url(forResource: "macdraft-license", withExtension: "txt"),
            Bundle.main.url(forResource: "licenses", withExtension: "txt"),
        ]
        let texts = files.compactMap { $0 }.compactMap { try? String(contentsOf: $0, encoding: .utf8) }
        let text = texts.joined(separator: "\n\n")
        let attributes: [NSAttributedString.Key: Any] = [
            .font: NSFont.systemFont(ofSize: NSFont.smallSystemFontSize),
            .foregroundColor: NSColor.labelColor,
        ]
        let credits = NSAttributedString(string: text, attributes: attributes)
        NSApplication.shared.orderFrontStandardAboutPanel(options: [.credits: credits])
        NSApplication.shared.activate()
    }
}
