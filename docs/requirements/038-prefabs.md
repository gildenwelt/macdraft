# REQ-038 Prefabs

Chosen elements are kept as a prefab and put into maps again, as often as wanted, as groups.

## Acceptance criteria

- Make Prefab in the inspector asks for a set and a name and writes the chosen objects, patterns, paths, lights and roofs into a prefab file in macDraft's own folder.
  A new set can be named; without a name it is Default.
  A name that exists in the set is refused, as are names that are empty, begin with a dot or a space, or contain a slash, backslash or colon.
  Walls and texts cannot be part of a prefab; the sheet says that they are left out.
  Make Prefab is not offered while an element of a group is chosen, as in the original.
- Afterwards the chosen elements are one group; this is one step that can be taken back, while the file stays.
- The library has the kind Prefabs with a menu of the sets and a list of their prefabs.
  Further folders with prefabs, such as that of the original, can be added in the settings; their prefabs are listed with a folder mark, and changes in them are noticed.
  Files directly in such a folder belong to the set named like the folder.
- A chosen prefab hangs at the pointer with the middle of the box around it, snapped to the grid if snapping is on.
  Each click puts a copy into the map as one step; each copy is a group of its own with new ids, and its packs are listed in the map.
  Escape, Stop Placing or another kind takes the prefab away from the pointer.
- Free-standing doors of a prefab cannot be placed yet; their number is shown.
  What cannot be read is shown as well, and a file that cannot be read at all is reported, not dropped.
- Forget deletes a prefab of macDraft's own folder after a question; copies in maps stay.
  Prefabs of further folders cannot be forgotten.
- Clicking an element of a group, or a frame or Select All that takes in one, chooses the whole group; it is moved, turned, copied and deleted together.
  Shift-click adds or removes the whole group.
  Separate in the inspector takes the chosen elements out of their groups, as one step.
- The further folders are kept in the settings (REQ-014).

## Notes

- The file format is described in [map-format.md](../spec/map-format.md), section 10.
- Prefab files are untrusted input: at most 16 MiB and 10,000 elements are read.
- Built-in prefabs of the original are not available ([DEC-004](../decisions/004-only-user-supplied-assets.md)).
- Copies of grouped elements form groups of their own.
