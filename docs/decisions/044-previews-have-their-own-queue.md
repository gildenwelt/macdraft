# DEC-044 Previews have their own queue

Previews of textures and packs are made on a queue of their own, at most three at a time, and kept in memory by last use.
Lists of textures read only the folder of their category in each pack.

**Why:** packs hold thousands of pattern and tileset textures of 1024 to 4096 pixels.
A preview of one takes about 17 ms to decode and shrink, nine times as long as one of an object.
Made on Swift's shared threads, these previews held up everything else, such as the list of the next kind in the library, and they could not be stopped once begun.
The memory for previews was emptied completely when it was full, so that a visit to the patterns made all other kinds slow again.
Each list of textures looked at every file of every pack, about 130 ms with large packs, and patterns need three lists.

**How:**

- An `OperationQueue` with at most three operations makes the previews.
  When the task of a tile is cancelled, because the tile has gone or the kind has changed, its preview is not made if it has not begun.
- The memory for previews keeps 64 MB.
  When that is exceeded, the previews used longest ago are forgotten until a quarter is free.
  Other packs still empty it.
- A pack lists the textures of one category from the range of its sorted files that begins with the folder of the category.

**Alternatives:**

- Previews on disk, which would also help after a restart but write files outside the map.
- Decoding smaller images, which the image formats of the packs do not allow.

**Consequences:** a list of patterns takes a few milliseconds instead of about 400.
Previews still take as long each, but only those of visible tiles are made, and they no longer delay other work.
Measured on a Mac, they wait less than 80 ms in the queue; the hang on switching to the patterns came from a slider with 3,601 tick marks, which now has none (DEC-045).
