# REQ-015 Export several levels at once

## Acceptance criteria

- Any number of levels can be chosen, each becomes an image of its own in a folder.
- Files are named after the map and the level.
  Equal names get a number, characters that are not allowed become a hyphen.
- Before existing files are replaced, the user is asked once.
- The level below is the one that was chosen in the window for each level, or none.
- There is one progress bar and one button to cancel.
  Images that are already finished stay.
- If an image fails, the export stops and names it.
- `macdraft map export --all-levels` does the same on the command line.

Milestone: M4
