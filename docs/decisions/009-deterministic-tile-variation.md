# DEC-009 Tile variation is deterministic

If several tiles of a tileset fit a cell, macDraft chooses by a hash of cell position and map seed.

**Why:** the original chooses at random and does not store the result, so it cannot be reproduced.
Screen, repeated exports and tiles of one export must still agree with each other.

**Consequences:** floors differ from the original in the arrangement of equivalent tiles.
