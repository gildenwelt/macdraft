# DEC-027 Textures are replaced in a copy of the map in memory

Before a level is prepared, the missing textures in a copy of the map are exchanged for the chosen ones.
The scene, the list of missing textures and the export work with this copy.

**Why:** everything that depends on a texture follows by itself: companion images, size, recolouring, and the tiles of smart floors.
A translation inside the renderer would need an exception at each of these places.

**Consequences:** the copy shares the document of the file and never changes it, so a replacement cannot get into a saved map by accident (DEC-003, DEC-029).
The decoded images stay when another texture is tried, only the new one is loaded.
Writing a replacement into the map is an edit of its own, which the user has to ask for (REQ-017).
