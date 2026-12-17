# REQ-001 Open a map

The user opens a `.dungeondraft_map` file through the open dialog, the list of recent files, drag and drop, or a double click in Finder.

## Acceptance criteria

- The map appears on the level and view stored in the file, or as it was left, see [REQ-014](014-remember-settings.md).
- Each map has its own window.
- Files with an unknown newer format version are refused with a clear message.
  Older versions open with a warning.
- A damaged file gives a message with the reason and does not affect other windows.
- The file is not changed, see [DEC-011](../decisions/011-version-1-is-read-only.md).

Milestone: M3
