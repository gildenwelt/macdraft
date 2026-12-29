# REQ-042 Universal VTT export

A level is exported as a Universal VTT file (`.dd2vtt`): the image with the walls, doors and lights, so that virtual tabletops know at once what blocks the sight.

## Acceptance criteria

- The export sheet offers Image or Universal VTT (.dd2vtt) as the file type; the choice is remembered like the format.
- The image inside is the same as an exported image with the same settings (DEC-002): level, level below, composition, grid, part of the map and pixels per cell.
  It is PNG or, if chosen, JPEG (REQ-043) or WebP ([DEC-051](../decisions/051-universal-vtt-with-webp-and-per-level.md)); the sheet says that not every tabletop reads WebP.
- The file holds the lines of sight of the walls with gaps at their doors, the cave walls and the paths and objects that block light, all doors with their state and all lights of the level, in the form of [vtt-format.md](../spec/vtt-format.md).
- Several chosen levels give one file each, named like images (REQ-015).
- A file appears only when it is complete; a cancelled or failed export leaves nothing behind.
- If there is too much that blocks the sight, the export fails with that reason.
- `macdraft map export --vtt` does the same on the command line; `--format` chooses the image inside, the file ends in `.dd2vtt`.
