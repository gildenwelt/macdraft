# REQ-003 Report missing assets

If a texture cannot be found, the user sees where and why.

## Acceptance criteria

- A clearly recognisable placeholder appears in the place and, if known, the size of the element.
- A list groups missing textures by pack, with name, version and number of uses.
  Built-in assets of the original form their own group.
- Selecting an entry shows the affected place on the map.
  Selecting it again shows the next place.
  If the element has no single position, only the level changes.
- Another texture can be chosen for a missing one, see [REQ-017](017-replace-missing-textures.md).
- Terrain slots without any weight are not reported.
- Packs that are listed in the map but not used are not reported as missing.
- After adding a pack the display updates by itself.
- Before an export with visible placeholders the user is warned and can continue.

Milestone: M3
