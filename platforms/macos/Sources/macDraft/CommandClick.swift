import AppKit
import SwiftUI

/// Takes a Command-click on the view below it, which a SwiftUI button does not report; other
/// clicks pass through (REQ-037).
struct CommandClick: NSViewRepresentable {
    let action: () -> Void

    func makeNSView(context: Context) -> Catcher {
        Catcher(action: action)
    }

    func updateNSView(_ view: Catcher, context: Context) {
        view.action = action
    }

    final class Catcher: NSView {
        var action: () -> Void

        init(action: @escaping () -> Void) {
            self.action = action
            super.init(frame: .zero)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) {
            fatalError("not used")
        }

        /// Only a press of the left button with Command is caught.
        override func hitTest(_ point: NSPoint) -> NSView? {
            guard let event = NSApp.currentEvent, event.type == .leftMouseDown,
                event.modifierFlags.contains(.command)
            else { return nil }
            return super.hitTest(point)
        }

        override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

        override func mouseDown(with event: NSEvent) {
            action()
        }
    }
}
