import MacDraftCore

/// What is entered in the export dialog. It outlives the dialog, which closes while a part of the
/// map is chosen (REQ-008, REQ-015).
struct ExportDraft {
    var level: UInt32
    var below: UInt32?
    /// Export all of `levels` instead of `level`.
    var hasSeveral = false
    var levels: Set<UInt32>
    /// Draw the levels underneath that are chosen in the window.
    var usesBelow = true
    var composition: Composition
    var grid: Bool
    var isCropped = false
    var area: MapArea

    init(info: MapInfo, status: SessionStatus) {
        level = status.level ?? 0
        below = status.below
        levels = Set(info.levels.map(\.index))
        composition = status.composition
        grid = status.grid
        area = MapArea(x: 0, y: 0, width: info.width, height: info.height)
    }
}
