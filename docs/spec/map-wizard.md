# Map wizard

How the original generates floor plans, and how macDraft does it (REQ-044).
Everything about the original is **D** (derived from behavioural analysis); its random numbers and noise are not reproduced ([DEC-053](../decisions/053-own-map-wizard.md)).

## 1. Settings

| Setting | Range | Effect |
|---|---|---|
| Design | Dungeon, Cave | What is generated |
| Boundary | 0 to 16 cells, 1 at first | Cells along the edge of the map that stay free |
| Complexity | 0 to 1, 0.5 at first | Dungeon: chance of extra corridors, 0.1 to 0.9; cave: attempts for chambers, 10 to 50 |
| Density | 0 to 1, 0.5 at first | Dungeon: attempts for rooms, 10 to 100; cave: share of open rock at first, 25 to 35 % |
| Floor, wall | Textures | Only for dungeons: the look of the buildings |

The New dialog has a checkbox that opens the wizard for the new map; it is remembered.
Generate can be pressed again and again, Finish closes the wizard.

## 2. Dungeon

- The original first removes all floors and the cave of the level.
- Each attempt places a room of 4 to 10 by 4 to 10 cells at random inside the boundary and keeps it only if it overlaps no room kept before.
  On maps too small for the boundary, the boundary shrinks so that a room of 10 cells fits.
- The middles of the rooms are connected by a Delaunay triangulation.
  The shortest tree along these edges connects all rooms; other edges up to 25 cells long become corridors by chance.
- Corridors are one cell wide.
  Where two rooms overlap by more than two cells side by side, the corridor runs straight between them; otherwise it bends once.
- Rooms and corridors become buildings as if drawn with the building tool, with the chosen floor and walls.

## 3. Cave

- The original first removes all floors of the level and builds a new cave bitmap.
- Round chambers are placed at random where they fit the map and touch no other.
- The chambers are joined like the rooms of a dungeon, by passages that sway along a smooth noise curve.
- Inside the boundary each point of the cave grid is opened by chance.
  A majority vote over a wide square around every point turns this noise into rocks.
- The chambers and passages are opened, and a vote over a narrow square smooths the edges.
- Only what is connected to the first chamber remains; the entrances are empty.

## 4. macDraft

- Each Generate is one step that can be taken back; the original keeps one only for dungeons.
- Everything except floors, walls of buildings and the cave stays as it is.
- Floor and wall colours and bevelled corners come from the building brush.
- The same seed gives the same floor plan, which the tests use.
- Maps larger than 512 cells on a side are not generated.
