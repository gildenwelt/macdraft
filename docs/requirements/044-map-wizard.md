# REQ-044 Map wizard

The map wizard rolls the floor plan of a level, a dungeon of rooms and corridors or a cave, as in the original.

## Acceptance criteria

- The New dialog has a checkbox Map Wizard, which is remembered; when it is set, the new map opens with the wizard.
- Map Wizard… in the File menu opens the wizard for the shown level of any map.
- The wizard sits next to the map and offers the design, the boundary, the complexity and the density with the ranges and effects of [map-wizard.md](../spec/map-wizard.md); a dungeon also needs a floor and may have walls.
- Generate replaces the floors, the walls of buildings and the cave of the level with a new floor plan, shown at once.
  Everything else stays.
- Each Generate can be undone on its own.
- Rooms never overlap and lie within the boundary; all rooms can be reached through corridors.
- A cave is one connected area within the boundary.
- Finish closes the wizard.
