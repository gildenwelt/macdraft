import SwiftUI

@main
struct MacDraftApp: App {
    @NSApplicationDelegateAdaptor private var delegate: AppDelegate

    var body: some Scene {
        DocumentGroup(viewing: MapDocument.self) { file in
            MapWindow(
                content: file.document.content,
                name: file.fileURL?.deletingPathExtension().lastPathComponent ?? "map",
                file: file.fileURL?.path)
        }
        .commands {
            MapCommands()
        }
        Window("Asset Packs", id: "packs") {
            PackWindow()
        }
        .keyboardShortcut("p", modifiers: [.command, .shift])
        Settings {
            PackSettings()
        }
    }
}
