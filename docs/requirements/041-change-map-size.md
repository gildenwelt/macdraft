# REQ-041 Change the map size

A map gets larger or smaller after it was made, on every side.

## Acceptance criteria

- Change Map Size… in the File menu opens a sheet with the current size and fields for the cells to add at the top, bottom, left and right; negative numbers take cells away.
  The new size is shown; width and height stay between 8 and 128 cells, as in the original, and a size outside of that cannot be chosen.
- All elements of all levels move by the cells added on the left and at the top: objects, paths, walls with their doors, free-standing doors, lights, texts, patterns, roofs, the outlines of buildings and water.
  Elements are kept even when they end up outside of the map.
- Floor cells with their colours, terrain weights, caves with their entrances and materials are copied into grids of the new size at the same place; what is taken away is lost, new terrain belongs to the first slot, new floor cells, caves and materials are empty.
- Everything else of the map stays as it was (DEC-003).
- The window then shows the new map as a whole, marked as changed; the steps before cannot be taken back, as in the original ([DEC-050](../decisions/050-resized-maps-are-rebuilt.md)).
  Revert to Saved brings the saved map back.
- The trace image moves with the elements, and the window shows the whole new map.
- A map whose values cannot be moved is not changed at all, and the reason is shown.

## Notes

- How the original changes the size is described in [map-format.md](../spec/map-format.md), section 3.
