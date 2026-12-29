# DEC-034 Walls of buildings keep their shape

Walls that were generated from a building can change their looks, but they cannot be moved, reshaped, copied or deleted.

**Why:** a building has its shape, and the list of its walls, in other places of the map.
A moved wall would no longer fit the floor, and the original may generate the walls again and discard the change.

**Alternatives:** turning such a wall into a manual one would leave a building without this wall.
Changing building and wall together belongs to the building tool (M6).

**Consequences:** in a mixed selection these walls stay where they are.
The list next to the map tells this.
