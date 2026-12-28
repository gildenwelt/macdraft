import AppKit
import MacDraftCore
import QuartzCore
import SwiftUI

/// The area in which the Rust code draws the map.
struct MapCanvas: NSViewRepresentable {
    let model: MapModel

    func makeNSView(context: Context) -> CanvasView {
        CanvasView(model: model)
    }

    func updateNSView(_ view: CanvasView, context: Context) {}

    static func dismantleNSView(_ view: CanvasView, coordinator: ()) {
        view.disconnect()
    }
}

/// Passes size and input on. Everything is converted to screen pixels from the upper left corner.
final class CanvasView: NSView {
    private let model: MapModel
    private let session: MapSession
    private let metalLayer = CAMetalLayer()
    private var isConnected = false
    private var isSpaceDown = false
    /// Where the pointer was pressed to choose a part of the map.
    private var dragStart: CGPoint?
    /// The pointer chooses or changes objects, paths and walls.
    private var isEditing = false
    /// A rectangle or ellipse is being drawn, or a corner of a floor moved (REQ-029).
    private var isShaping = false
    /// A stroke of the cave brush is being painted (REQ-031).
    private var isCaving = false
    /// A stroke of the water brush, or a shape of water, is being drawn (REQ-032).
    private var isWatering = false
    /// A stroke of the material brush is being painted (REQ-033).
    private var isMaterializing = false
    /// A pattern shape is being dragged or a corner moved (REQ-034).
    private var isPatterning = false
    /// The box of a roof is being dragged (REQ-036).
    private var isRoofing = false
    /// Objects are being scattered (REQ-037).
    private var isScattering = false
    private var sizeLabel: NSTextField?
    private var isOverGrip = false
    /// Where the pointer is, while it is above the map.
    private var lastPoint: CGPoint?
    /// The current scrolling changes the new object, not the view.
    private var scrollsBrush = false
    /// Control and the wheel scale the trace image (REQ-040).
    private var scrollsTrace = false
    /// Movement on a trackpad that was too short for a step so far.
    private var scrolled: CGFloat = 0
    /// Paints where the pointer stays while it is pressed (REQ-025).
    private var holding: Timer?
    private var observers: [NSObjectProtocol] = []
    /// The field in which a text is typed.
    private var textInput: NSTextField?

    private var density: CGFloat { window?.backingScaleFactor ?? 1 }

    init(model: MapModel) {
        self.model = model
        session = model.session
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .never
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not used")
    }

    /// The layer must not be used any more when it goes away.
    deinit {
        session.detach()
    }

    override func makeBackingLayer() -> CALayer { metalLayer }
    override var isFlipped: Bool { true }
    override var isOpaque: Bool { true }
    override var acceptsFirstResponder: Bool { true }

    // MARK: Window

    override func viewWillMove(toWindow newWindow: NSWindow?) {
        super.viewWillMove(toWindow: newWindow)
        if newWindow == nil {
            disconnect()
        }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard let window else { return }
        updateSize()
        connect()
        window.makeFirstResponder(self)
        model.focusMap = { [weak self] in
            self?.window?.makeFirstResponder(self)
        }
        let center = NotificationCenter.default
        observers.append(
            center.addObserver(
                forName: NSWindow.didChangeOcclusionStateNotification, object: window, queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated { self?.becameVisible() }
            })
        observers.append(
            center.addObserver(
                forName: NSWindow.didResignKeyNotification, object: window, queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated { self?.releaseSpace() }
            })
    }

    private func connect() {
        guard !isConnected else { return }
        // The layer lives as long as this view, and the view disconnects before it goes away.
        let address = UInt64(UInt(bitPattern: Unmanaged.passUnretained(metalLayer).toOpaque()))
        do {
            try session.attach(layer: address)
            isConnected = true
        } catch {
            NSAlert(error: error).runModal()
        }
    }

    func disconnect() {
        observers.forEach { NotificationCenter.default.removeObserver($0) }
        observers = []
        if isConnected {
            session.detach()
            isConnected = false
        }
    }

    private func becameVisible() {
        if window?.occlusionState.contains(.visible) == true {
            session.redraw()
        }
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        updateSize()
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        updateSize()
    }

    private func updateSize() {
        guard window != nil, bounds.width > 0, bounds.height > 0 else { return }
        metalLayer.contentsScale = density
        session.resize(
            width: bounds.width * density, height: bounds.height * density, density: density)
    }

    // MARK: Pointer

    private func pixel(_ event: NSEvent) -> CGPoint {
        let point = convert(event.locationInWindow, from: nil)
        return CGPoint(x: point.x * density, y: point.y * density)
    }

    private func updatePointer(_ event: NSEvent) {
        let at = pixel(event)
        model.pointer = session.cell(x: at.x, y: at.y)
        lastPoint = at
        hover(event)
    }

    /// Whether the pointer paints caves (REQ-031).
    private var paintsCaves: Bool { model.focus == .caves }

    /// Whether the pointer paints water (REQ-032).
    private var drawsWater: Bool { model.focus == .water }

    /// Whether the pointer draws patterns (REQ-034).
    private var drawsPatterns: Bool { model.focus == .patterns }

    /// Whether the pointer draws roofs (REQ-036).
    private var drawsRoofs: Bool { model.focus == .roofs }

    /// Whether the pointer places prefabs (REQ-038).
    private var placesPrefabs: Bool { model.focus == .prefabs && model.prefab != nil }
    /// Whether the pointer moves the trace image (REQ-040).
    private var movesTrace: Bool { model.focus == .trace && model.trace.file != nil }
    private var isTracing = false

    /// The original refuses polygons that cross themselves; their points stay (REQ-034).
    private func warnOfRefusal() {
        guard session.takePatternRefusal(), let window else { return }
        let alert = NSAlert()
        alert.messageText = String(localized: "Bad Polygon")
        alert.informativeText = String(
            localized: "Please create a shape that does not intersect upon itself.")
        alert.beginSheetModal(for: window)
    }

    /// Whether the pointer paints a material (REQ-033).
    private var paintsMaterials: Bool {
        model.focus == .materials && model.isPlacing && model.brush.kind == .materials
    }

    /// Whether the pointer works on buildings: the library shows them, or a tileset is chosen.
    private var drawsFloors: Bool {
        model.focus == .buildings || (model.isPlacing && model.brush.kind == .buildings)
    }

    /// Grabs a corner, begins a shape or chooses a building (REQ-029). Returns whether the press
    /// was taken.
    private func pressBuilding(_ event: NSEvent) -> Bool {
        let at = pixel(event)
        session.setSubtracting(on: event.modifierFlags.contains(.option))
        return session.pressBuilding(x: at.x, y: at.y, invert: invertsSnapping(event))
    }

    /// Shows the size of the shape being dragged next to the pointer.
    private func showSize(at point: CGPoint) {
        guard let size = session.buildingSize() else { return }
        let label = sizeLabel ?? NSTextField(labelWithString: "")
        if sizeLabel == nil {
            label.font = .monospacedDigitSystemFont(ofSize: 12, weight: .medium)
            label.drawsBackground = true
            label.backgroundColor = NSColor.windowBackgroundColor.withAlphaComponent(0.8)
            addSubview(label)
            sizeLabel = label
        }
        label.stringValue = String(format: "%g × %g", size.columns, size.rows)
        label.sizeToFit()
        label.setFrameOrigin(CGPoint(x: point.x + 14, y: point.y + 14))
    }

    /// Command turns snapping on or off as long as it is held.
    private func invertsSnapping(_ event: NSEvent) -> Bool {
        event.modifierFlags.contains(.command)
    }

    private func hover(_ event: NSEvent) {
        if model.isPlacing || model.isPainting || drawsFloors || paintsCaves || drawsWater
            || drawsPatterns || drawsRoofs,
            let lastPoint
        {
            session.hover(x: lastPoint.x, y: lastPoint.y, invert: invertsSnapping(event))
        }
    }

    override func flagsChanged(with event: NSEvent) {
        if drawsFloors || drawsWater {
            session.setSubtracting(on: event.modifierFlags.contains(.option))
        }
        hover(event)
        super.flagsChanged(with: event)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach { removeTrackingArea($0) }
        let options: NSTrackingArea.Options = [
            .mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect,
        ]
        addTrackingArea(NSTrackingArea(rect: .zero, options: options, owner: self))
    }

    override func mouseMoved(with event: NSEvent) {
        updatePointer(event)
        guard !isSpaceDown else { return }
        if model.isChoosing {
            NSCursor.crosshair.set()
            return
        }
        if model.isPlacing || model.isPainting || placesPrefabs {
            NSCursor.crosshair.set()
            // The arrow comes back with the first movement afterwards.
            isOverGrip = true
            return
        }
        if movesTrace && model.trace.visible {
            NSCursor.openHand.set()
            isOverGrip = true
            return
        }
        let at = pixel(event)
        let isOver = session.grip(x: at.x, y: at.y) != .nothing
        if isOver {
            NSCursor.pointingHand.set()
        } else if isOverGrip {
            NSCursor.arrow.set()
        }
        isOverGrip = isOver
    }

    override func mouseExited(with event: NSEvent) {
        model.pointer = nil
        lastPoint = nil
        session.leave()
        if isOverGrip {
            NSCursor.arrow.set()
        }
    }

    /// Control changes the size of the object at the pointer or the width of the path, Option turns
    /// the object.
    private func scrollBrush(_ event: NSEvent) {
        let isPrecise = event.hasPreciseScrollingDeltas
        let steps: Double
        if isPrecise {
            if event.phase.contains(.began) {
                scrolled = 0
            }
            scrolled += event.scrollingDeltaY / 4
            steps = Double(scrolled.rounded(.towardZero))
            scrolled -= CGFloat(steps)
        } else {
            // One for each notch. The system reports more if the wheel is fast.
            let delta = event.scrollingDeltaY
            steps = delta > 0 ? 1 : delta < 0 ? -1 : 0
        }
        guard steps != 0 else { return }
        if paintsCaves || drawsWater || paintsMaterials {
            // Five sizes, as in the original.
            guard event.modifierFlags.contains(.control) else { return }
            model.changeBrush { brush in
                let change = steps > 0 ? 1 : -1
                if paintsMaterials {
                    brush.materialSize = UInt32(min(max(Int(brush.materialSize) + change, 0), 4))
                } else if drawsWater {
                    brush.waterSize = UInt32(min(max(Int(brush.waterSize) + change, 0), 4))
                } else {
                    brush.caveSize = UInt32(min(max(Int(brush.caveSize) + change, 0), 4))
                }
            }
            return
        }
        if event.modifierFlags.contains(.control) {
            let factor = pow(isPrecise ? 1.01 : 1.05, steps)
            /// In whole steps. Small sizes have to change as well.
            func scaled(_ value: Double) -> Double {
                let value = value.rounded()
                let change = value * (factor - 1)
                let visible = steps > 0 ? max(change, 1) : min(change, -1)
                return max((value + visible).rounded(), 1)
            }
            if model.isPainting {
                model.changeBrush { $0.terrainSize = scaled($0.terrainSize) }
                return
            }
            model.changeBrush { brush in
                switch brush.kind {
                case .objects: brush.scale = scaled(brush.scale * 100) / 100
                case .paths: brush.width = scaled(brush.width * 100) / 100
                case .lights: brush.lightRange = scaled(brush.lightRange * 10) / 10
                case .walls, .portals, .terrain, .texts, .buildings, .caves, .water, .materials,
                    .patterns, .roofs, .prefabs, .trace:
                    break
                }
            }
        } else {
            model.changeBrush { $0.rotation += steps * (isPrecise ? 1 : 5) }
        }
    }

    override func scrollWheel(with event: NSEvent) {
        // What follows after the fingers have left the trackpad belongs to the movement before.
        let isMomentum = !event.momentumPhase.isEmpty
        if !isMomentum {
            let modifiers = event.modifierFlags.intersection([.control, .option])
            let paints =
                (model.isPainting || paintsCaves || drawsWater) && modifiers.contains(.control)
            scrollsBrush = (model.isPlacing && !modifiers.isEmpty) || paints
            scrollsTrace = movesTrace && modifiers.contains(.control)
        }
        if scrollsTrace {
            if !isMomentum {
                let factor = exp(event.scrollingDeltaY * (event.hasPreciseScrollingDeltas ? 0.01 : 0.1))
                session.scaleTrace(factor: factor)
            }
            return
        }
        if scrollsBrush {
            if !isMomentum {
                scrollBrush(event)
            }
            return
        }
        let isPrecise = event.hasPreciseScrollingDeltas
        if event.modifierFlags.contains(.command) {
            let at = pixel(event)
            let factor = exp(event.scrollingDeltaY * (isPrecise ? 0.01 : 0.1))
            session.zoom(factor: factor, x: at.x, y: at.y)
        } else {
            // A wheel counts lines, not points.
            let step = density * (isPrecise ? 1 : 16)
            session.pan(x: event.scrollingDeltaX * step, y: event.scrollingDeltaY * step)
        }
        updatePointer(event)
    }

    private func startHolding() {
        stopHolding()
        let session = session
        holding = Timer.scheduledTimer(withTimeInterval: 1.0 / 30.0, repeats: true) { _ in
            session.hold()
        }
    }

    private func stopHolding() {
        holding?.invalidate()
        holding = nil
    }

    override func magnify(with event: NSEvent) {
        let at = pixel(event)
        session.zoom(factor: max(1 + event.magnification, 0.1), x: at.x, y: at.y)
    }

    private func drag(_ event: NSEvent) {
        session.pan(x: event.deltaX * density, y: event.deltaY * density)
    }

    override func mouseDown(with event: NSEvent) {
        if textInput != nil {
            // A click beside the field keeps what was typed.
            closeText(keep: true)
            return
        }
        window?.makeFirstResponder(self)
        if isSpaceDown {
            NSCursor.closedHand.set()
        } else if model.isChoosing {
            let at = pixel(event)
            dragStart = event.locationInWindow
            session.beginArea(x: at.x, y: at.y)
        } else if model.isPainting {
            let at = pixel(event)
            isEditing = true
            session.press(x: at.x, y: at.y, extend: false)
            startHolding()
        } else if paintsCaves {
            let at = pixel(event)
            let erases = event.modifierFlags.contains(.option)
            isCaving = session.pressCave(x: at.x, y: at.y, erases: erases)
        } else if paintsMaterials {
            let at = pixel(event)
            let erases = event.modifierFlags.contains(.option)
            isMaterializing = session.pressMaterial(x: at.x, y: at.y, erases: erases)
        } else if drawsWater {
            let at = pixel(event)
            let erases = event.modifierFlags.contains(.option)
            session.setSubtracting(on: erases)
            if model.brush.waterForm != .polygon {
                isWatering = session.pressWater(
                    x: at.x, y: at.y, erases: erases, invert: invertsSnapping(event))
            } else if event.clickCount > 1 && session.isDrawing() {
                // The first click has added the last corner.
                model.edit { $0.finishLine() }
            } else {
                model.edit { $0.addWaterPoint(x: at.x, y: at.y, invert: invertsSnapping(event)) }
            }
        } else if drawsPatterns {
            let at = pixel(event)
            let invert = invertsSnapping(event)
            if session.pressPattern(x: at.x, y: at.y, invert: invert) {
                // Rectangles and ellipses are dragged, corners are grabbed, patterns are chosen.
                isPatterning = true
            } else if model.brush.patternForm != .polygon {
                return
            } else if event.clickCount > 1 && session.isDrawing() {
                // The first click has added the last corner.
                model.edit { $0.finishLine() }
                warnOfRefusal()
            } else {
                model.edit { $0.addPatternPoint(x: at.x, y: at.y, invert: invert) }
                warnOfRefusal()
            }
        } else if placesPrefabs {
            let at = pixel(event)
            let invert = invertsSnapping(event)
            model.edit { $0.placePrefab(x: at.x, y: at.y, invert: invert) }
        } else if movesTrace {
            let at = pixel(event)
            isTracing = session.grabTrace(x: at.x, y: at.y)
            if isTracing {
                NSCursor.closedHand.set()
            }
        } else if drawsRoofs {
            let at = pixel(event)
            let invert = invertsSnapping(event)
            if session.pressRoof(x: at.x, y: at.y, invert: invert) {
                isRoofing = true
            } else if model.brush.roofDrawing != .ridge {
                return
            } else if event.clickCount > 1 && session.isDrawing() {
                // The first click has added the last point.
                model.edit { $0.finishLine() }
            } else {
                model.edit { $0.addRoofPoint(x: at.x, y: at.y, invert: invert) }
            }
        } else if model.isWriting && !model.isPlacing {
            // As in the original: a text is chosen and moved, typed in after a double-click, and
            // a click beside all texts writes a new one.
            let at = pixel(event)
            let extend = event.modifierFlags.contains(.shift)
            if event.clickCount == 2 && openText(at: at, create: false) {
                return
            }
            if extend || session.textAt(x: at.x, y: at.y) {
                isEditing = true
                session.press(x: at.x, y: at.y, extend: extend)
            } else {
                openText(at: at, create: true)
            }
        } else if drawsFloors && !session.isDrawing() && pressBuilding(event) {
            // Rectangles and ellipses are dragged, corners are grabbed, buildings are chosen
            // (REQ-029).
            isShaping = true
        } else if model.isPlacing && model.brush.scattering && model.brush.kind == .objects {
            let at = pixel(event)
            isScattering = session.pressScatter(x: at.x, y: at.y, invert: invertsSnapping(event))
        } else if model.isPlacing {
            let at = pixel(event)
            if drawsFloors {
                session.setSubtracting(on: event.modifierFlags.contains(.option))
            }
            if event.clickCount > 1 && model.brush.kind != .objects {
                // The first click has added the last point, or closed the line.
                model.edit { $0.finishLine() }
            } else {
                model.edit { $0.place(x: at.x, y: at.y, invert: invertsSnapping(event)) }
            }
        } else {
            let at = pixel(event)
            if event.clickCount == 2 && !event.modifierFlags.contains(.shift) {
                if openText(at: at, create: false) {
                    return
                }
                model.edit { $0.openPoints(x: at.x, y: at.y) }
                // A new point can be moved at once, but a press beside it would let go of it.
                if model.selection.showsPoints && session.grip(x: at.x, y: at.y) != .point {
                    return
                }
            }
            isEditing = true
            session.press(x: at.x, y: at.y, extend: event.modifierFlags.contains(.shift))
        }
    }

    override func mouseDragged(with event: NSEvent) {
        if isTracing {
            let at = pixel(event)
            session.dragTrace(x: at.x, y: at.y)
            updatePointer(event)
        } else if isMaterializing {
            let at = pixel(event)
            session.dragMaterial(x: at.x, y: at.y)
            updatePointer(event)
        } else if isScattering {
            let at = pixel(event)
            session.dragScatter(x: at.x, y: at.y, invert: invertsSnapping(event))
            updatePointer(event)
        } else if isRoofing {
            let at = pixel(event)
            session.dragRoof(x: at.x, y: at.y, invert: invertsSnapping(event))
            showSize(at: convert(event.locationInWindow, from: nil))
            updatePointer(event)
        } else if isPatterning {
            let at = pixel(event)
            session.dragPattern(x: at.x, y: at.y, invert: invertsSnapping(event))
            showSize(at: convert(event.locationInWindow, from: nil))
            updatePointer(event)
        } else if isWatering {
            let at = pixel(event)
            session.dragWater(x: at.x, y: at.y, invert: invertsSnapping(event))
            showSize(at: convert(event.locationInWindow, from: nil))
            updatePointer(event)
        } else if isCaving {
            let at = pixel(event)
            session.dragCave(x: at.x, y: at.y)
            updatePointer(event)
        } else if isShaping {
            let at = pixel(event)
            session.dragBuilding(x: at.x, y: at.y, invert: invertsSnapping(event))
            showSize(at: convert(event.locationInWindow, from: nil))
            updatePointer(event)
        } else if isEditing {
            let at = pixel(event)
            session.drag(
                x: at.x, y: at.y, steps: event.modifierFlags.contains(.shift),
                invert: invertsSnapping(event))
            updatePointer(event)
        } else if isSpaceDown {
            drag(event)
        } else if dragStart != nil {
            let at = pixel(event)
            _ = session.extendArea(x: at.x, y: at.y)
            updatePointer(event)
        } else {
            updatePointer(event)
        }
    }

    override func mouseUp(with event: NSEvent) {
        if isSpaceDown {
            NSCursor.openHand.set()
        }
        if isTracing {
            isTracing = false
            session.releaseTrace()
            NSCursor.openHand.set()
            return
        }
        if isCaving {
            isCaving = false
            model.edit { $0.releaseCave() }
            return
        }
        if isMaterializing {
            isMaterializing = false
            model.edit { $0.releaseMaterial() }
            return
        }
        if isScattering {
            isScattering = false
            model.edit { $0.releaseScatter() }
            return
        }
        if isRoofing {
            isRoofing = false
            sizeLabel?.removeFromSuperview()
            sizeLabel = nil
            model.edit { $0.releaseRoof() }
            return
        }
        if isPatterning {
            isPatterning = false
            sizeLabel?.removeFromSuperview()
            sizeLabel = nil
            model.edit { $0.releasePattern() }
            return
        }
        if isWatering {
            isWatering = false
            sizeLabel?.removeFromSuperview()
            sizeLabel = nil
            model.edit { $0.releaseWater() }
            return
        }
        if isShaping {
            isShaping = false
            sizeLabel?.removeFromSuperview()
            sizeLabel = nil
            model.edit { $0.releaseBuilding() }
            return
        }
        if isEditing {
            isEditing = false
            stopHolding()
            model.edit { $0.endDrag() }
            return
        }
        guard let start = dragStart else { return }
        dragStart = nil
        guard model.isChoosing else { return }
        let end = event.locationInWindow
        // A click without moving is no choice.
        guard hypot(end.x - start.x, end.y - start.y) > 3 else { return }
        let at = pixel(event)
        if let area = session.extendArea(x: at.x, y: at.y) {
            NSCursor.arrow.set()
            model.finishChoosing(area)
        }
    }

    /// Without a call to `super`, which would look for a context menu.
    override func rightMouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
    }

    override func rightMouseDragged(with event: NSEvent) {
        NSCursor.closedHand.set()
        drag(event)
        updatePointer(event)
    }

    override func rightMouseUp(with event: NSEvent) {
        if isSpaceDown {
            NSCursor.openHand.set()
        } else if model.isChoosing || model.isPlacing {
            NSCursor.crosshair.set()
        } else {
            NSCursor.arrow.set()
        }
    }

    override func otherMouseDragged(with event: NSEvent) {
        if event.buttonNumber == 2 {
            drag(event)
        } else {
            super.otherMouseDragged(with: event)
        }
    }

    // MARK: Texts (REQ-028)

    /// Opens a field for typing at a point: for the text there, or a new one. Returns whether it
    /// is open.
    @discardableResult
    private func openText(at: CGPoint, create: Bool) -> Bool {
        guard let field = session.openText(x: at.x, y: at.y, create: create) else { return false }
        let size = max(field.size / density, 6)
        let font = Self.font(named: field.font, size: size)
        let input = NSTextField(string: field.content)
        input.font = font
        input.isBordered = false
        input.drawsBackground = true
        input.backgroundColor = NSColor.textBackgroundColor.withAlphaComponent(0.85)
        input.usesSingleLineMode = true
        input.cell?.isScrollable = true
        input.cell?.wraps = false
        input.delegate = self
        let height = ceil(font.ascender - font.descender + font.leading) + 4
        let width = max(size * 10, 160)
        input.frame = NSRect(x: field.x / density, y: field.y / density, width: width, height: height)
        addSubview(input)
        textInput = input
        window?.makeFirstResponder(input)
        return true
    }

    /// Closes the field, and puts what was typed into the map if `keep`.
    fileprivate func closeText(keep: Bool) {
        guard let input = textInput else { return }
        textInput = nil
        let content = input.stringValue
        input.delegate = nil
        input.removeFromSuperview()
        window?.makeFirstResponder(self)
        if keep {
            model.edit { $0.finishText(content: content) }
        } else {
            session.cancelText()
        }
    }

    /// The font as maps name it: its family and style. The system font if it is not installed.
    private static func font(named name: String, size: CGFloat) -> NSFont {
        if let font = NSFont(name: name, size: size) {
            return font
        }
        let manager = NSFontManager.shared
        for family in manager.availableFontFamilies where name.hasPrefix(family) {
            let style = name.dropFirst(family.count).trimmingCharacters(in: .whitespaces)
            let members = manager.availableMembers(ofFontFamily: family) ?? []
            let wanted = style.isEmpty ? "regular" : style.lowercased()
            let member = members.first { ($0[1] as? String)?.lowercased() == wanted } ?? members.first
            if let postScript = member?[0] as? String, let font = NSFont(name: postScript, size: size) {
                return font
            }
        }
        return NSFont.systemFont(ofSize: size)
    }

    // MARK: Keyboard

    private static let space: UInt16 = 49
    private static let escape: UInt16 = 53
    private static let deleteKeys: Set<UInt16> = [51, 117]
    private static let enterKeys: Set<UInt16> = [36, 76]
    /// In degrees.
    private static let turns: [String: Double] = [",": -15, ".": 15]
    /// Columns and rows for left, right, down and up.
    private static let arrows: [UInt16: (Double, Double)] = [
        123: (-1, 0), 124: (1, 0), 125: (0, 1), 126: (0, -1),
    ]

    override func keyDown(with event: NSEvent) {
        let modifiers = event.modifierFlags.intersection([.command, .control, .option])
        if event.keyCode == Self.space {
            if !event.isARepeat {
                isSpaceDown = true
                NSCursor.openHand.set()
            }
        } else if model.isChoosing || !modifiers.isEmpty {
            super.keyDown(with: event)
        } else if event.keyCode == Self.escape {
            session.cancelEditing()
        } else if Self.deleteKeys.contains(event.keyCode) {
            delete(nil)
        } else if Self.enterKeys.contains(event.keyCode), session.isDrawing() {
            model.edit { $0.finishLine() }
            warnOfRefusal()
        } else if model.isPlacing, let turn = Self.turns[event.charactersIgnoringModifiers ?? ""] {
            model.changeBrush { $0.rotation += turn }
        } else if let (columns, rows) = Self.arrows[event.keyCode] {
            let step = event.modifierFlags.contains(.shift) ? 1 : 0.125
            model.edit { $0.shiftChosen(columns: columns * step, rows: rows * step) }
        } else {
            super.keyDown(with: event)
        }
    }

    @objc func delete(_ sender: Any?) {
        if session.isDrawing() {
            session.removeLastPoint()
        } else if drawsFloors && session.hasChosenBuilding(), let lastPoint {
            model.edit { $0.removeBuildingCorner(x: lastPoint.x, y: lastPoint.y) }
        } else if drawsPatterns && session.hasChosenPattern(), let lastPoint {
            model.edit { $0.removePatternCorner(x: lastPoint.x, y: lastPoint.y) }
        } else {
            model.edit { $0.deleteChosen() }
        }
    }

    override func selectAll(_ sender: Any?) {
        if !model.isChoosing {
            session.chooseAll()
        }
    }

    override func keyUp(with event: NSEvent) {
        if event.keyCode == Self.space {
            releaseSpace()
        } else {
            super.keyUp(with: event)
        }
    }

    private func releaseSpace() {
        if isSpaceDown {
            isSpaceDown = false
            NSCursor.arrow.set()
        }
    }
}

extension CanvasView: NSMenuItemValidation {
    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        item.action == #selector(delete(_:)) ? model.canEdit : !model.isChoosing
    }
}

extension CanvasView: NSTextFieldDelegate {
    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        switch selector {
        case #selector(NSResponder.insertNewline(_:)):
            closeText(keep: true)
            return true
        case #selector(NSResponder.cancelOperation(_:)):
            closeText(keep: false)
            return true
        default:
            return false
        }
    }

    /// The field has lost the keyboard.
    func controlTextDidEndEditing(_ notification: Notification) {
        closeText(keep: true)
    }
}
