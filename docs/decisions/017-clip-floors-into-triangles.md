# DEC-017 Floors are divided into triangles per cell

The outlines of a floor are divided into triangles and these are cut along the borders of the cells.
Each piece belongs to one cell and is drawn with the tile of that cell.

**Why:** every cell can have its own tile and colour, so the pieces must not cross a border.
The alternative is to draw the floor into a separate image and cut it out with a mask.
It needs a second image per tile of the export and gives no smooth edges.

**Consequences:** floors use the same drawing path as all other elements.
Tiles are cut out of the tileset before it is shrunk, so that neighbouring tiles do not shine through.
Damaged outlines that overlap themselves many times could produce very many pieces; above about one million the floor is not drawn and reported (REQ-011).
