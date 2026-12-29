# DEC-051 Universal VTT with WebP and one file per level

macDraft writes Universal VTT files with a PNG or a WebP image inside, and one file for each chosen level.

**Why:** the original embeds only PNG files of the level that is shown.
PNG files of large maps make files of many megabytes, which some tabletops upload slowly or refuse; WebP is far smaller, and the user decides whether their tabletop reads it.
Several levels are exported like images (REQ-015), since each level has walls and lights of its own.

**How:**

- The image is encoded as for an image export and then written into the file as Base64; the file is written next to the target and takes its place when it is complete.
- The lines of sight come from the same calculation as the shadows of lights, so that the tabletop blocks what the window shades.
- Coordinates stay those of the whole map, with `map_origin` naming the part in the image, as in the original.

**Alternatives:**

- Only PNG, as in the original: always readable, but often too large.
- Only the shown level: simpler, but it would make several levels a chore.

**Consequences:** a file with WebP inside does not open everywhere; the sheet says so.
