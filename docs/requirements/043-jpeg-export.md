# REQ-043 JPEG export

Maps are also exported as JPEG files, which are small and open everywhere.

## Acceptance criteria

- The export sheet offers JPEG beside PNG and WebP, with the same quality from 1 to 100 as WebP; the choice is remembered.
- The image shows the same as a PNG with the same settings (DEC-002), except for the loss of the format.
  Transparent parts become black, as JPEG has no transparency ([DEC-052](../decisions/052-jpeg-without-transparency.md)).
- The file has a JFIF header with the pixels per cell as dots per inch, like the PNG export.
- A side may have at most 65535 pixels; the sheet names the highest possible pixels per cell and offers it, as for WebP.
- Universal VTT files may hold a JPEG image (REQ-042).
- Several levels give files ending in `.jpg`.
- On the command line the output file ends in `.jpg` or `.jpeg`, or `--format jpeg` is given; `--quality` applies, `--lossless` does not.
