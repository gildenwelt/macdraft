# REQ-040 Trace image

A picture, such as a sketch or a scanned map, lies over the map so that it can be drawn after.

## Acceptance criteria

- The library has the kind Trace Image.
  Choose Image… takes a PNG or JPEG file; the image appears in the middle of the map, half transparent, with the scale used before or 1.
  Other Image… replaces it, Center puts it into the middle of the map again, Remove takes it away.
- The image is centred on its position; its size in map units is its pixels times the scale, between 0.1 and 10.
  A slider changes the scale, another the opacity between 1 and 100 percent.
- With the kind Trace Image, dragging on the map moves the image, and Control with the mouse wheel changes its scale.
- T, and Trace Image in the View menu, shows or hides the image; the switch in the library does the same.
- The image lies above the map and below the frames and handles of chosen elements; exports never show it.
- The image belongs to the window: it is kept with the other state of the map in the settings (REQ-014) and taken up again when the map is opened ([DEC-049](../decisions/049-trace-image-in-the-settings.md)).
  Choosing, moving and changing it are no steps and never mark the map as changed.
- A map that has no state in the settings yet shows the trace image the original keeps in it, with its file, position, scale, opacity and visibility.
- A file that is missing or cannot be read is reported in the library, not dropped; a newly chosen file that cannot be read leaves the image before.

## Notes

- The fields of the original are described in [map-format.md](../spec/map-format.md), section 2.
- Image files are untrusted input: at most 256 MiB are read and 16384 pixels a side are decoded.
