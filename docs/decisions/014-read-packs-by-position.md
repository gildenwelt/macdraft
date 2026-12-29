# DEC-014 Packs are read by position, not memory-mapped

File contents are read from the archive by offset and size when they are needed.
Packs are neither mapped into memory nor kept open.

**Why:** if a mapped file is replaced, shortened or on a drive that is disconnected, the program crashes and cannot prevent it.
With ordinary reading this is an error that can be handled.
Mapping would also require `unsafe` code, which is forbidden outside the bridge to Swift, see [DEC-018](018-unsafe-only-in-the-bridge.md).
The number of open files per process is limited, and collections can have hundreds of packs.

**Consequences:** each image is copied once, which hardly matters compared to decoding.
Before reading, size and modification date are compared with the index.
If they differ, the pack must be indexed again.
