# REQ-008 Export as PNG

## Acceptance criteria

- Level, area (whole map or a crop snapped to cells), PPI, grid and lighting can be chosen.
- A part of the map can be typed in or drawn on the map with the pointer.
  It snaps to cells, everything else is darkened, and Escape cancels.
  The dialog keeps its other entries meanwhile.
- The presets 256, 128, 300, 70, 54 and 80 PPI are offered, others can be typed in.
- Size in pixels is shown before the export.
- Sizes beyond the texture limit of the graphics card work, for example 80 × 80 cells at 300 PPI.
- Areas without content are transparent.
- Progress is shown, and the export can be cancelled.
  A cancelled or failed export leaves no incomplete file.
- The map can be used while it is exported, and its window can be closed.
  Before the app quits, it asks whether to wait for running exports.
- The physical resolution is stored in the file.

Milestone: M3
