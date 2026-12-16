# DEC-007 Export in tiles

Exports are rendered in tiles of at most 4096 pixels with a margin and written row by row.

**Why:** graphics cards limit textures to 16384 pixels per side.
A map of 80 cells at 256 PPI has 20480.
One tile row at a time also keeps memory use low.

**Consequences:** effects that read neighbouring pixels (blur, water) need a sufficient margin.
The WebP encoder needs the complete image in memory; with at most 16383 pixels per side that is about 1 GB.
Effects relating to the whole image, such as darkened edges, are calculated from map coordinates.
