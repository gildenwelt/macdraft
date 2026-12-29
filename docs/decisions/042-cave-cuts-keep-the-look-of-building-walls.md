# DEC-042 Cave cuts keep the look of building walls

When digging or filling a cave cuts the walls of a building anew, every piece keeps the texture, colour and corners of the walls of its building.

**Why:** the original passes the look of an old wall only to a new piece with as many points, and gives every other piece the look that is set in its building tool, or no wall at all.
Digging through a wall nearly always changes the number of points, so walls would change their look or disappear by a stroke of another tool.
The maintainer chose the behaviour that is expected over the exact one.

**How:**

- A piece is matched to the generated walls that lie on the outline of its building.
- A piece that has the same points as an old wall keeps that wall with everything it has.
- Otherwise the new piece takes texture, colour and corners of the old wall of the same outline that shares most points with it, or of the first one.
- An outline without generated walls gets none.
- Drawing buildings keeps the rule of the original ([REQ-029](../requirements/029-draw-buildings.md)).

**Alternatives:** the rule of the original, with the look set for buildings; asking each time, which would interrupt painting.

**Consequences:** after a stroke of the cave brush, macDraft may write walls with another look than the original would.
The files stay valid for the original, which reads walls with any look.
