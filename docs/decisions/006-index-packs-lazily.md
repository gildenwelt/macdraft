# DEC-006 Packs are indexed, images decoded on demand

On scanning, only the file table and metadata are read.
Images are decoded when they are visible or needed for an export, at a resolution that fits the view.

**Why:** collections can be many gigabytes in size, while a map uses a small part of them.

**Consequences:** images appear with a short delay.
The memory limit needs its own tests.
