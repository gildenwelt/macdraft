import AppKit
import SwiftUI

/// Windows of which there is only one.
@MainActor
enum AppWindows {
    private static var packs: NSWindow?
    private static var settings: NSWindow?
    private static var tags: NSWindow?
    private static var packBuilder: NSWindow?

    /// New packs from folders (REQ-045).
    static func showPackBuilder() {
        let window =
            packBuilder ?? make(title: String(localized: "Create Asset Pack"), PackBuilderWindow())
        if packBuilder == nil {
            window.setContentSize(NSSize(width: 560, height: 640))
            window.center()
            window.setFrameAutosaveName("packBuilder")
        }
        packBuilder = window
        window.makeKeyAndOrderFront(nil)
    }

    /// Tags and sets of the library (REQ-039).
    static func showTags() {
        let window = tags ?? make(title: String(localized: "Tags"), TagWindow())
        if tags == nil {
            window.setContentSize(NSSize(width: 900, height: 600))
            window.center()
            window.setFrameAutosaveName("tags")
        }
        tags = window
        window.makeKeyAndOrderFront(nil)
    }

    static func showPacks() {
        let window = packs ?? make(title: String(localized: "Asset Packs"), PackWindow())
        if packs == nil {
            window.setContentSize(NSSize(width: 900, height: 560))
            window.center()
            window.setFrameAutosaveName("packs")
        }
        packs = window
        window.makeKeyAndOrderFront(nil)
    }

    static func showSettings() {
        let window = settings ?? make(title: String(localized: "Settings"), PackSettings())
        if settings == nil {
            window.styleMask.remove(.resizable)
            window.center()
        }
        settings = window
        window.makeKeyAndOrderFront(nil)
    }

    private static func make(title: String, _ content: some View) -> NSWindow {
        let controller = NSHostingController(rootView: content)
        controller.sceneBridgingOptions = [.toolbars]
        let window = NSWindow(contentViewController: controller)
        window.title = title
        window.isReleasedWhenClosed = false
        return window
    }
}
