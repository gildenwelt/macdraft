import AppKit

/// Windows and menus belong to AppKit, what is in the windows to SwiftUI (DEC-031).
@main
@MainActor
enum MacDraftApp {
    /// The application does not keep it alive.
    private static let delegate = AppDelegate()

    static func main() {
        let app = NSApplication.shared
        app.delegate = delegate
        MainMenu.install(in: app)
        Timing.startWatchdog()
        app.run()
    }
}
