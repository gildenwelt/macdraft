# DEC-031 Documents, windows and menus belong to AppKit

A map is an `NSDocument`.
Windows and the menu bar are made with AppKit as well, their contents stay in SwiftUI.

**Why:** the document types of SwiftUI always save on their own.
They do not tell whether the user has asked for it, nor where the file lies, so a reliable backup is impossible.
`NSDocument` allows to switch this off, asks before closing, and notices changes by other programs.
It cannot be combined with the document windows of SwiftUI.

**Consequences:** menus are described in code, and their commands reach the map in front through the responder chain.
`Info.plist` names the class of the document.
Standard menu items need translations of our own.
