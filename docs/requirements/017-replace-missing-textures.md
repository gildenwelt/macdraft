# REQ-017 Replace missing textures

For every missing texture another one from the asset packs can be chosen.

## Acceptance criteria

- The choice appears next to the map, so that the map stays visible and can be moved.
- A click on a texture shows it on the map at once, on all levels and in all places where the missing one is used.
- "Use Texture" keeps the choice, "Cancel" and Escape bring back the state before.
- Only textures that fit the place are offered, for example terrain for terrain.
  Smart floors can also be replaced by simple ones, which have no edges.
- Textures with a similar name come first.
  A search finds names, folders and packs, and the list can be limited to one pack.
- Wall ends, cave walls, borders of materials and parts of roofs are taken from the chosen texture.
  If only such a part is missing, it is reported but cannot be replaced by itself.
- Replaced textures have a list of their own, where the choice can be changed or reset.
  They no longer count as missing.
- The choice applies to this map only and is kept with its settings, see [REQ-014](014-remember-settings.md).
  The map file is not changed, see [DEC-027](../decisions/027-replace-textures-in-memory.md).
- "Write into Map" puts all replaced textures into the map and adds their packs to its list, as a change that can be taken back.
  Other programs see it once the map is saved.
- If the original texture becomes available, it is used again.
  If the chosen one disappears, the placeholder returns and the texture is reported as missing.
- Exports show the same as the window.
  On the command line `--replace` does this.

Milestone: M4
