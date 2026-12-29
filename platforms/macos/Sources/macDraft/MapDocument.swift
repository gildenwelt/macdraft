import AppKit
import MacDraftCore
import SwiftUI

/// A map file and its window. The file is only written when the user saves (DEC-029). `Info.plist`
/// names this class.
@objc(MapDocument)
final class MapDocument: NSDocument {
    private var content: MapContent?
    private var model: MapModel?
    /// What is being written at the moment.
    private var text: Data?

    /// A new map without a file; it is written when it is saved (REQ-026).
    convenience init(content: MapContent) {
        self.init()
        self.content = content
        fileType = "net.macdraft.dungeondraft-map"
    }

    /// Without this, macOS would write changes into the file on its own.
    override class var autosavesInPlace: Bool { false }

    // MARK: Reading and writing

    override func read(from data: Data, ofType typeName: String) throws {
        let content: MapContent
        do {
            content = try MapContent(data: data)
        } catch let error as OpenError {
            throw MapOpenError(cause: error)
        }
        MainActor.assumeIsolated {
            self.content = content
            // There is a window already if the user reverts to the saved version.
            if !self.windowControllers.isEmpty {
                self.undoManager?.removeAllActions()
                self.showMap()
            }
        }
    }

    /// Checks the new text and copies the previous version before anything is replaced (REQ-019).
    override func writeSafely(
        to url: URL, ofType typeName: String, for saveOperation: NSDocument.SaveOperationType
    ) throws {
        do {
            let text = try currentText()
            try backUpMap(file: url.path)
            MainActor.assumeIsolated { self.text = text }
        } catch let error as SaveError {
            throw MapSaveError(cause: error)
        }
        defer {
            MainActor.assumeIsolated { self.text = nil }
        }
        try super.writeSafely(to: url, ofType: typeName, for: saveOperation)
        // A new map gets its file with its first save.
        let isNew = MainActor.assumeIsolated { self.fileURL == nil }
        if saveOperation == .saveAsOperation || isNew {
            MainActor.assumeIsolated { self.model?.session.setFile(file: url.path) }
        }
    }

    override func data(ofType typeName: String) throws -> Data {
        let text = MainActor.assumeIsolated { self.text }
        return try text ?? currentText()
    }

    private nonisolated func currentText() throws -> Data {
        let session = MainActor.assumeIsolated { self.model?.session }
        guard let session else { throw CocoaError(.fileWriteUnknown) }
        return try session.text()
    }

    // MARK: Window

    override func makeWindowControllers() {
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1100, height: 760),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.center()
        let controller = NSWindowController(window: window)
        addWindowController(controller)
        // As many as the Rust code keeps.
        undoManager?.levelsOfUndo = 500
        showMap()
        controller.windowFrameAutosaveName = "map"
    }

    private func showMap() {
        guard let content, let window = windowControllers.first?.window else { return }
        let model = MapModel(content: content, file: fileURL?.path, document: self)
        self.model = model
        let controller = NSHostingController(rootView: MapWindow(model: model))
        controller.sceneBridgingOptions = [.toolbars]
        controller.sizingOptions = [.minSize]
        // The window would take the size of its content.
        let frame = window.frame
        window.contentViewController = controller
        window.setFrame(frame, display: true)
    }

    override func close() {
        let window = windowControllers.first?.window
        super.close()
        // Ends the drawing while the layer still exists.
        window?.contentViewController = nil
        model = nil
    }

    // MARK: Changes

    /// The map has changed. The steps themselves are kept by the Rust code (DEC-030).
    func registerChange() {
        register(undoes: true)
    }

    private func register(undoes: Bool) {
        undoManager?.registerUndo(withTarget: self) { document in
            MainActor.assumeIsolated { document.step(undoes: undoes) }
        }
        // The buttons in the toolbar, once the undo manager is done.
        DispatchQueue.main.async { [weak self] in self?.model?.updateUndo() }
    }

    private func step(undoes: Bool) {
        if undoes {
            _ = model?.session.undo()
        } else {
            _ = model?.session.redo()
        }
        model?.steppedBack()
        // While something is taken back, this goes to the list of steps to repeat.
        register(undoes: !undoes)
    }

    // MARK: Menu

    @objc func exportImage(_ sender: Any?) { model?.startExport() }
    @objc func changeMapSize(_ sender: Any?) { model?.showsResize = true }
    @objc func showMapWizard(_ sender: Any?) { model?.showsWizard = true }
    @objc func showMapSettings(_ sender: Any?) { model?.showsSettings = true }

    /// Levels were created, deleted or ordered anew (REQ-046): the new map takes the place of the
    /// old one, on the level it names, with the settings still open.
    func replaceLevels(with changed: ChangedLevels) {
        replaceMap(with: changed.content)
        model?.session.selectLevel(index: changed.level)
        model?.showsSettings = true
    }

    /// The map with another size takes the place of the old one as a whole (REQ-041). As in the
    /// original, the steps before cannot be taken back; Revert to Saved still can.
    func replaceMap(with content: MapContent) {
        self.content = content
        undoManager?.removeAllActions()
        showMap()
        updateChangeCount(.changeDone)
    }
    @objc func duplicateObjects(_ sender: Any?) { model?.edit { $0.duplicateChosen() } }
    @objc func mirrorObjects(_ sender: Any?) {
        if model?.isPlacing == true {
            model?.changeBrush { $0.mirror.toggle() }
        } else {
            model?.edit { $0.mirrorChosen() }
        }
    }
    @objc func turnAround(_ sender: Any?) { model?.turnPortalAround() }
    @objc func bringToFront(_ sender: Any?) { model?.edit { $0.bringToFront() } }
    @objc func sendToBack(_ sender: Any?) { model?.edit { $0.sendToBack() } }
    @objc func toggleToolSidebar(_ sender: Any?) { model?.showsSidebar.toggle() }
    @objc func toggleSnapping(_ sender: Any?) { PackLibrary.shared.snaps.toggle() }
    @objc func chooseSelectionTool(_ sender: Any?) { model?.choose(.selection) }
    @objc func zoomIn(_ sender: Any?) { model?.session.zoomBy(factor: 1.25) }
    @objc func zoomOut(_ sender: Any?) { model?.session.zoomBy(factor: 0.8) }
    @objc func actualSize(_ sender: Any?) { model?.session.actualSize() }
    @objc func fitToWindow(_ sender: Any?) { model?.session.fit() }
    @objc func toggleGrid(_ sender: Any?) { model?.grid.toggle() }
    @objc func toggleLight(_ sender: Any?) { model?.light.toggle() }
    @objc func toggleBelow(_ sender: Any?) { model?.showsBelow.toggle() }
    @objc func toggleTrace(_ sender: Any?) { _ = model?.session.toggleTrace() }
    @objc func levelAbove(_ sender: Any?) { model?.session.stepLevel(by: -1) }
    @objc func levelBelow(_ sender: Any?) { model?.session.stepLevel(by: 1) }
    @objc func togglePerformance(_ sender: Any?) { model?.showsPerformance.toggle() }

    override func validateUserInterfaceItem(_ item: NSValidatedUserInterfaceItem) -> Bool {
        guard let model else { return super.validateUserInterfaceItem(item) }
        func mark(_ isOn: Bool) {
            (item as? NSMenuItem)?.state = isOn ? .on : .off
        }
        switch item.action {
        case #selector(mirrorObjects(_:)):
            return model.canEdit || model.isPlacing
        case #selector(turnAround(_:)):
            return model.isPlacingPortal || model.selection.portal != nil
        case #selector(duplicateObjects(_:)),
            #selector(bringToFront(_:)), #selector(sendToBack(_:)):
            return model.canEdit
        case #selector(exportImage(_:)), #selector(changeMapSize(_:)), #selector(showMapWizard(_:)),
            #selector(showMapSettings(_:)):
            return !model.isChoosing
        case #selector(toggleToolSidebar(_:)):
            mark(model.showsSidebar)
        case #selector(toggleSnapping(_:)):
            mark(PackLibrary.shared.snaps)
        case #selector(chooseSelectionTool(_:)):
            mark(model.showsSelection)
        case #selector(toggleGrid(_:)):
            mark(model.grid)
        case #selector(toggleLight(_:)):
            mark(model.light)
        case #selector(toggleBelow(_:)):
            mark(model.showsBelow)
            return model.info.levels.count > 1
        case #selector(toggleTrace(_:)):
            mark(model.trace.file != nil && model.trace.visible)
            return model.trace.file != nil
        case #selector(togglePerformance(_:)):
            mark(model.showsPerformance)
        default:
            return super.validateUserInterfaceItem(item)
                || (item.action.map { Self.always.contains($0) } ?? false)
        }
        return true
    }

    private static let always: [Selector] = [
        #selector(zoomIn(_:)), #selector(zoomOut(_:)), #selector(actualSize(_:)),
        #selector(fitToWindow(_:)), #selector(levelAbove(_:)), #selector(levelBelow(_:)),
    ]
}

/// Explains in the language of the user why a map cannot be opened.
struct MapOpenError: LocalizedError {
    let cause: OpenError

    var errorDescription: String? {
        switch cause {
        case .NotAMap:
            return String(localized: "The file is not a battle map.")
        case .NewerFormat(let found, let supported):
            return String(
                localized: "The map uses the newer format \(Int(found)). macDraft knows formats up to \(Int(supported)).")
        case .Damaged(let reason):
            return String(localized: "The map is damaged: \(reason)")
        }
    }
}

/// Explains why a map was not saved. The file is still as it was.
struct MapSaveError: LocalizedError {
    let cause: SaveError

    var errorDescription: String? {
        switch cause {
        case .Backup(let reason):
            return String(localized: "The map was not saved because the backup copy failed: \(reason)")
        case .Map(let reason):
            return String(localized: "The map was not saved because it could not be checked: \(reason)")
        }
    }
}
