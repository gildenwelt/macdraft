# REQ-025 Paint terrain

The terrain of a level is painted with a soft round brush, filled, and its brushes and switches are changed.

## Acceptance criteria

- The library ([REQ-020](020-insert-objects.md)) has terrain as a fifth kind.
  The textures are found by search, pack, textures of this map, recently used ones and favourites.
- Above the textures the library lists the slots of the shown level as Brush 1 to Brush 4, each with a preview and the name of its texture.
  Brush 5 to Brush 8 stand in a second column next to them, so that the textures keep their room.
  A click on a brush activates it, a second click deactivates it; the active brush is marked with a brush symbol.
- A click on a texture:
  - With an active brush, the texture replaces that of the brush.
    The picture changes where the brush is painted.
  - Without an active brush, a brush that holds the texture already becomes active.
    Otherwise the texture goes into the next free brush, first one without a texture, then one painted nowhere, and that brush becomes active.
    If all four brushes are taken, Brush 5 to Brush 8 are added and the texture goes into Brush 5.
    If all eight are taken, nothing happens and the library says so.
  - Each change of the map is one step to take back.
- While a brush is active, a circle at the pointer shows the brush.
  Pressing and dragging paints; where the pointer stays, the brush gets stronger with time.
  The weights move towards the active brush, the others lose as much as it gains.
- The size of the brush is given in cells across, 8 at first; Control and the mouse wheel change it.
  The strength says how fast the brush takes over, 4 at first.
- Fill Level gives the whole level to the active brush, or to the first one.
- Eight Brushes adds four empty brushes; switching it off drops Brush 5 to Brush 8 and their weights, as the original does when it saves.
- Smooth Blending and Terrain Visible switch the blend and the terrain of the level.
- Without smooth blending, the slider Transition sets how wide the strongest textures mix where they meet, from 0.01 to 0.5, 0.04 at first.
  While it moves the map only shows the width; letting go makes one step to take back.
  The map keeps the width in a field of macDraft's own (DEC-039).
  Hidden terrain is not painted.
- Escape stops painting.
- A stroke, filling, a texture and every switch are each one step to take back, byte by byte.
- The pack of a new texture is added to the list of the map.
- If the weights of a level cannot be read, it is not painted and the library says so.
  Filling makes new weights.
- During a stroke only the picture changes; the map changes when the pointer is released.

Not included: biomes, other brush shapes.

Milestone: M5
