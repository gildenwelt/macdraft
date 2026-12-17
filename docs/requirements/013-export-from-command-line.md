# REQ-013 Export maps on the command line

`macdraft map export` draws one level of a map and writes it as an image file.
It serves tests, comparisons and the processing of whole collections.

```
macdraft map export <map> --packs <folder> -o <image.png|image.webp>
    [--level N] [--ppi 256] [--crop X,Y,W,H] [--grid] [--quality 90 | --lossless] [--force]
```

## Acceptance criteria

- The extension of the output file decides about the format.
- Without `--level`, the level last edited is drawn.
  Without `--crop`, the whole map is drawn; the crop area is given in cells.
- An existing file is replaced only with `--force`.
- The file appears only when it is complete.
  A failed export leaves nothing behind.
- Impossible sizes are refused before drawing starts.
  For WebP the message names the highest possible PPI.
- Missing textures, unreadable images and elements that macDraft cannot draw yet are listed.
- The exit code is 0 if the image is complete, 1 if something is missing in it and 2 if no image was written.
- `--json` prints the same information as JSON.

Milestone: M2
