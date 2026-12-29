# REQ-014 Remember settings

## Acceptance criteria

- A map appears as it was left: level, visible part, grid, light, level below, brightness, blur, opacity, filter and replaced textures.
- A map opened for the first time uses what is stored in its file.
- The map file is not changed for this, see [DEC-029](../decisions/029-save-only-on-command.md).
- On another screen and in a window of another size, the same place is in the middle at the same size.
- Levels that no longer exist and impossible numbers are ignored.
- Pack folders, preferred packs and the values of the export dialog are kept as well.
- Favourite objects, the objects placed last and snapping are kept too.
- A map opens with the list next to it that was used last: the library, the selection or none; at first the library.
- The files lie in `~/.config/macdraft`, see [DEC-025](../decisions/025-settings-as-json-files.md).
- Files that cannot be read or written are named in the settings window.

Milestone: M4
