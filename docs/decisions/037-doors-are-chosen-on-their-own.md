# DEC-037 Doors are chosen on their own

A door, window or opening is chosen alone, with its own address: the place of its wall in the list of walls and its place in the list of that wall.
It never belongs to a selection of other elements.

**Why:** a door is stored inside its wall and only exists on it.
Moving, turning, scaling or mirroring a selection would have no clear meaning for a door: it cannot leave its wall that way, and the wall itself may be chosen as well.
Every change of a door replaces its wall in the file, as for other changes of walls, so unknown fields stay and taking back is exact.

**Alternatives:** a fourth list next to paths, objects and walls would have made every edit of a selection handle doors, mostly by refusing them.

**Consequences:** Shift, ⌘A and frames do not choose doors.
Doors still go along when their wall is moved or changed ([REQ-022](../requirements/022-edit-paths-and-walls.md)).
