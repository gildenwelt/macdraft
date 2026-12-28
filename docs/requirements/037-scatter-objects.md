# REQ-037 Scatter objects

Several objects are scattered over the map in one stroke, each with a random look.

## Acceptance criteria

- The Objects kind of the library has the modes Place and Scatter.
- In Scatter mode a click on an object chooses it alone; its plus button or Command-click adds it to the chosen objects or takes it away.
  The library shows how many objects are chosen.
  The chosen objects are marked.
- The object at the pointer is a random one of the chosen objects, with a random angle and size from the ranges of the library, and for colourable objects a random one of the chosen colours.
  Without chosen colours they take the colour of the object brush.
  After each placed object the next is drawn.
- Pressing on the map puts the object at the pointer into the stroke.
  While the pointer is held, an object is added wherever its box touches none of the boxes of the objects of the same stroke, grown by the spread.
  Objects outside of the map are not placed.
- Letting go puts the whole stroke into the map as one step that can be taken back; Escape discards it.
- Sorting Over puts the stroke above the other objects of the level, Under below them.
- Layer and shadow are those of placed objects.
- The ranges are as in the original: angle −180 to 180 degrees, at first the whole range; size 0.1 to 4, at first 1; spread −1 to 4 cells, at first 0.5.
- Mode, chosen objects, ranges, spread, colours and sorting are kept in the settings (REQ-014).
- New objects have the fields of placed objects and ids of their own; their packs are listed in the map.

## Notes

- Scattered objects are ordinary objects ([map-format.md](../spec/map-format.md), section 5).
- A stroke has at most 10,000 objects.
