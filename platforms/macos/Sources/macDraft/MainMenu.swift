import AppKit

/// The menus. Their actions go to whoever is responsible at the moment: what has the keyboard, the
/// document in front, or the app.
@MainActor
enum MainMenu {
    private static let recent = RecentMaps()

    static func install(in app: NSApplication) {
        let menu = NSMenu()
        let services = NSMenu()
        let window = windowMenu()
        let menus = [
            appMenu(services), fileMenu(), editMenu(), objectMenu(), mapMenu(), viewMenu(), window,
        ]
        for submenu in menus {
            let item = NSMenuItem()
            item.submenu = submenu
            menu.addItem(item)
        }
        app.mainMenu = menu
        app.servicesMenu = services
        app.windowsMenu = window
    }

    private static func item(
        _ title: String, _ action: Selector?, _ key: String = "",
        _ modifiers: NSEvent.ModifierFlags = .command
    ) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: action, keyEquivalent: key)
        item.keyEquivalentModifierMask = modifiers
        return item
    }

    private static func menu(_ title: String, _ items: [NSMenuItem]) -> NSMenu {
        let menu = NSMenu(title: title)
        for item in items {
            menu.addItem(item)
        }
        return menu
    }

    private static func key(_ code: Int) -> String {
        UnicodeScalar(UInt16(code)).map { String(Character($0)) } ?? ""
    }

    private static func appMenu(_ services: NSMenu) -> NSMenu {
        let servicesItem = item(String(localized: "Services"), nil)
        servicesItem.submenu = services
        return menu(
            "",
            [
                item(String(localized: "About macDraft"), #selector(AppDelegate.showAbout(_:))),
                .separator(),
                item(String(localized: "Settings…"), #selector(AppDelegate.showSettings(_:)), ","),
                .separator(),
                servicesItem,
                .separator(),
                item(String(localized: "Hide macDraft"), #selector(NSApplication.hide(_:)), "h"),
                item(
                    String(localized: "Hide Others"),
                    #selector(NSApplication.hideOtherApplications(_:)), "h", [.command, .option]),
                item(
                    String(localized: "Show All"), #selector(NSApplication.unhideAllApplications(_:))),
                .separator(),
                item(String(localized: "Quit macDraft"), #selector(NSApplication.terminate(_:)), "q"),
            ])
    }

    private static func fileMenu() -> NSMenu {
        let recentItem = item(String(localized: "Open Recent"), nil)
        recentItem.submenu = NSMenu()
        recentItem.submenu?.delegate = recent
        return menu(
            String(localized: "File"),
            [
                item(String(localized: "New…"), #selector(AppDelegate.newMap(_:)), "n"),
                item(
                    String(localized: "Open…"), #selector(NSDocumentController.openDocument(_:)), "o"),
                recentItem,
                .separator(),
                item(String(localized: "Close"), #selector(NSWindow.performClose(_:)), "w"),
                item(String(localized: "Save"), #selector(NSDocument.save(_:)), "s"),
                item(
                    String(localized: "Save As…"), #selector(NSDocument.saveAs(_:)), "s",
                    [.command, .shift]),
                item(String(localized: "Revert to Saved"), #selector(NSDocument.revertToSaved(_:))),
                .separator(),
                item(String(localized: "Export Image…"), #selector(MapDocument.exportImage(_:)), "e"),
            ])
    }

    /// Tags, packs and what changes the map as a whole.
    private static func mapMenu() -> NSMenu {
        menu(
            String(localized: "Map"),
            [
                item(String(localized: "Tags"), #selector(AppDelegate.showTags(_:))),
                .separator(),
                item(
                    String(localized: "Asset Packs"), #selector(AppDelegate.showPacks(_:)), "p",
                    [.command, .shift]),
                item(
                    String(localized: "Create Asset Pack…"),
                    #selector(AppDelegate.showPackBuilder(_:))),
                .separator(),
                item(
                    String(localized: "Change Map Size…"),
                    #selector(MapDocument.changeMapSize(_:))),
                item(
                    String(localized: "Map Wizard…"), #selector(MapDocument.showMapWizard(_:))),
                item(
                    String(localized: "Map Settings…"),
                    #selector(MapDocument.showMapSettings(_:))),
            ])
    }

    /// Delete has no key here, or it would be taken away from text fields. The map knows it.
    private static func editMenu() -> NSMenu {
        menu(
            String(localized: "Edit"),
            [
                item(String(localized: "Undo"), Selector(("undo:")), "z"),
                item(String(localized: "Redo"), Selector(("redo:")), "z", [.command, .shift]),
                .separator(),
                item(String(localized: "Cut"), #selector(NSText.cut(_:)), "x"),
                item(String(localized: "Copy"), #selector(NSText.copy(_:)), "c"),
                item(String(localized: "Paste"), #selector(NSText.paste(_:)), "v"),
                item(String(localized: "Delete"), #selector(NSText.delete(_:))),
                item(String(localized: "Select All"), #selector(NSText.selectAll(_:)), "a"),
            ])
    }

    private static func objectMenu() -> NSMenu {
        menu(
            String(localized: "Object"),
            [
                item(
                    String(localized: "Duplicate"), #selector(MapDocument.duplicateObjects(_:)), "d"),
                item(String(localized: "Mirror"), #selector(MapDocument.mirrorObjects(_:)), "m", []),
                item(
                    String(localized: "Turn Door Around"), #selector(MapDocument.turnAround(_:)), "f",
                    []),
                .separator(),
                item(String(localized: "Bring to Front"), #selector(MapDocument.bringToFront(_:))),
                item(String(localized: "Send to Back"), #selector(MapDocument.sendToBack(_:))),
                .separator(),
                item(
                    String(localized: "Sidebar"), #selector(MapDocument.toggleToolSidebar(_:)),
                    "o", []),
                item(
                    String(localized: "Selection Tool"),
                    #selector(MapDocument.chooseSelectionTool(_:)), "i"),
                .separator(),
                item(
                    String(localized: "Snap to Grid"), #selector(MapDocument.toggleSnapping(_:)), "s",
                    []),
            ])
    }

    private static func viewMenu() -> NSMenu {
        menu(
            String(localized: "View"),
            [
                item(String(localized: "Zoom In"), #selector(MapDocument.zoomIn(_:)), "+"),
                item(String(localized: "Zoom Out"), #selector(MapDocument.zoomOut(_:)), "-"),
                item(String(localized: "Actual Size"), #selector(MapDocument.actualSize(_:)), "0"),
                item(String(localized: "Fit to Window"), #selector(MapDocument.fitToWindow(_:)), "9"),
                .separator(),
                item(String(localized: "Grid"), #selector(MapDocument.toggleGrid(_:)), "g", []),
                item(String(localized: "Light"), #selector(MapDocument.toggleLight(_:)), "l", []),
                item(
                    String(localized: "Show Level Underneath"),
                    #selector(MapDocument.toggleBelow(_:)), "b", []),
                item(
                    String(localized: "Trace Image"), #selector(MapDocument.toggleTrace(_:)), "t",
                    []),
                .separator(),
                item(
                    String(localized: "Level Above"), #selector(MapDocument.levelAbove(_:)),
                    key(NSPageUpFunctionKey), []),
                item(
                    String(localized: "Level Below"), #selector(MapDocument.levelBelow(_:)),
                    key(NSPageDownFunctionKey), []),
                .separator(),
                item(
                    String(localized: "Show Performance"),
                    #selector(MapDocument.togglePerformance(_:))),
                .separator(),
                item(
                    String(localized: "Enter Full Screen"),
                    #selector(NSWindow.toggleFullScreen(_:)), "f", [.command, .control]),
            ])
    }

    private static func windowMenu() -> NSMenu {
        menu(
            String(localized: "Window"),
            [
                item(String(localized: "Minimize"), #selector(NSWindow.performMiniaturize(_:)), "m"),
                item(String(localized: "Zoom"), #selector(NSWindow.performZoom(_:))),
                .separator(),
                item(
                    String(localized: "Bring All to Front"),
                    #selector(NSApplication.arrangeInFront(_:))),
            ])
    }
}

/// The maps opened last.
@MainActor
private final class RecentMaps: NSObject, NSMenuDelegate {
    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        for url in NSDocumentController.shared.recentDocumentURLs {
            let item = NSMenuItem(
                title: url.deletingPathExtension().lastPathComponent, action: #selector(open(_:)),
                keyEquivalent: "")
            item.target = self
            item.representedObject = url
            item.toolTip = url.path
            menu.addItem(item)
        }
        if menu.numberOfItems > 0 {
            menu.addItem(.separator())
        }
        menu.addItem(
            NSMenuItem(
                title: String(localized: "Clear Menu"),
                action: #selector(NSDocumentController.clearRecentDocuments(_:)), keyEquivalent: ""))
    }

    @objc private func open(_ sender: NSMenuItem) {
        guard let url = sender.representedObject as? URL else { return }
        NSDocumentController.shared.openDocument(withContentsOf: url, display: true) { _, _, error in
            if let error {
                NSApplication.shared.presentError(error)
            }
        }
    }
}
