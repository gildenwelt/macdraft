# REQ-046 Map settings and levels

The settings of the map and of its levels are changed next to the map, as in the original: grid, wear, ambient light, and the levels themselves.

## Acceptance criteria

- Map Settings… in the Map menu opens a panel next to the map; every change shows at once.
- The grid gets one of the styles Dashes, Dotted, Narrow Line and Thick Line, and a colour from the palette of the map or a free one.
- The wear of buildings and caves is None, Grime, Dust, Noise or Scratched.
- The ambient light of the shown level is a colour.
- A grid or wear texture the original does not offer is shown as Other and stays until another is chosen.
- Levels are renamed in the list; an empty name is refused.
- Changes of grid, wear, ambient light and names are steps that can be undone.
- A new level lies on top of the others; it is empty, as in a new map, or a copy of a level.
  The window shows it at once or keeps showing the level shown before, as the user chooses.
- In a copy every element has a new id and groups are new groups; doors and floors still belong to the copied walls.
- Levels are put in another order by dragging them in the list.
- A level is deleted after a question; the last level cannot be deleted.
- Adding, deleting and ordering levels give a new map: the steps before cannot be undone, as in the original, and nothing is written before the user saves.
