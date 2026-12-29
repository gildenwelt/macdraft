# REQ-001 Open a map

The user opens a `.dungeondraft_map` file through the open dialog, the list of recent files, drag and drop, or a double click in Finder.

## Acceptance criteria

- The map appears on the level and view stored in the file, or as it was left, see [REQ-014](014-remember-settings.md).
- Each map has its own window.
- Files with an unknown newer format version are refused with a clear message.
  Older versions open with a warning.
- A damaged file gives a message with the reason and does not affect other windows.
- Opening does not change the file, see [DEC-029](../decisions/029-save-only-on-command.md).

Milestone: M3
