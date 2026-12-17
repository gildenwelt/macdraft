import SwiftUI

@main
struct MacDraftApp: App {
    var body: some Scene {
        DocumentGroup(viewing: MapDocument.self) { file in
            MapWindow(content: file.document.content)
        }
        .commands {
            MapCommands()
        }
        Settings {
            PackSettings()
        }
    }
}
