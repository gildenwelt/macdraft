# REQ-013 Export maps on the command line

`macdraft map export` draws one level of a map and writes it as an image file.
It serves tests, comparisons and the processing of whole collections.

```
macdraft map export <map> --packs <folder> -o <image.png|image.jpg|image.webp>
    [--level N] [--ppi 256] [--crop X,Y,W,H] [--grid] [--quality 90 | --lossless] [--force]
    [--below N [--brightness 50] [--blur 0] [--opacity 100]] [--filter none|printer|sepia]
    [--no-light] [--no-light-below]
macdraft map export <map> --packs <folder> --all-levels [--format png|jpeg|webp] -o <folder>
macdraft map export <map> --packs <folder> --vtt [--format png|jpeg|webp] -o <map.dd2vtt>
```

## Acceptance criteria

- The extension of the output file decides about the format.
- Without `--level`, the level last edited is drawn.
  Without `--crop`, the whole map is drawn; the crop area is given in cells.
- `--below` draws another level below, see [REQ-010](010-export-composition.md).
  Brightness, blur and opacity are given in percent and need `--below`.
- `--no-light` draws the level without lighting, `--no-light-below` does the same for the level below and needs `--below`.
- `--all-levels` writes one image per level into an existing folder, see [REQ-015](015-export-several-levels.md).
  With `--json` it prints a list.
- `--vtt` writes Universal VTT files instead of images, see [REQ-042](042-universal-vtt-export.md); `--format` then chooses the image inside, PNG if not given.
  `--format` is only allowed with `--all-levels` or `--vtt`.
- `--replace <missing>=<texture>` draws another texture instead of a missing one, see [REQ-017](017-replace-missing-textures.md).
  Both are complete `res://` paths, and the option can be repeated.
  It is an error if the first is not missing or the second does not exist.
- An existing file is replaced only with `--force`.
- The file appears only when it is complete.
  A failed export leaves nothing behind.
- Impossible sizes are refused before drawing starts.
  For WebP the message names the highest possible PPI.
- Missing textures, unreadable images, replaced fonts and elements that macDraft cannot draw completely are listed.
- The exit code is 0 if the image is complete, 1 if something is missing in it and 2 if no image was written.
- `--json` prints the same information as JSON.

Milestone: M2
