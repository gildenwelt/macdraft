# REQ-019 Save a map and keep the previous version

## Acceptance criteria

- The file is only written when the user saves, see [DEC-029](../decisions/029-save-only-on-command.md).
- The window shows that there are unsaved changes.
  Closing it and quitting ask what to do with them.
- Before a map is replaced, the previous version is copied next to it, with `.bak` added to its name.
  An older copy is replaced.
  If the copy fails, the map is not saved, and the reason is shown.
- The new text is read again and compared with the map in the window before anything is written.
- The map is written to a temporary file, which then takes the place of the old one.
- If another program has changed the file in the meantime, macDraft asks first.
- "Save As…" creates another file, which takes over the view and the other settings of the map.
- Everything that was not edited is written as it was read.

Milestone: M5
