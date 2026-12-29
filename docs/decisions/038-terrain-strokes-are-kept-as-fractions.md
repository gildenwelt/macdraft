# DEC-038 Terrain strokes are kept as fractions until they end

While the terrain is painted, the app keeps the weights of the level as fractions and shows them; the map gets the bytes once, when the pointer is released.

**Why:** the brush works with the time, in small steps many times a second.
Rounded to bytes after each step, small changes would be lost, and slow brushes would do nothing.
Writing the weights into the document at every step would also turn hundreds of thousands of bytes into text many times a second.

**Alternatives:** writing the document at every step and keeping only the first and the last state for taking back.

**Consequences:** one stroke is one step to take back.
The brush is a soft circle of our own; the original uses an image of its own files, which is not used here (DEC-004).
Steps that can be taken back hold whole weight maps, so the app keeps them within 512 MiB together and drops the oldest beyond that.
Changes of the terrain only read the terrain of their level again, not the whole map.
