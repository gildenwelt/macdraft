# DEC-007 Export in tiles

Exports are rendered in tiles of 2048 pixels and written row by row.

**Why:** graphics cards limit textures to 16384 pixels per side.
A map of 80 cells at 256 PPI has 20480.
One tile row at a time also keeps memory use low.

**Consequences:** a map of 90 cells at 256 PPI (23040 pixels) needs less than 1 GB of memory.
Effects that read neighbouring pixels (blur, water) will need a margin around each tile.
The WebP encoder needs the complete image in memory; with at most 16383 pixels per side that is about 1 GB.
Effects relating to the whole image, such as darkened edges, are calculated from map coordinates.
