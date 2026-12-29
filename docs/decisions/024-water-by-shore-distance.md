# DEC-024 Water is coloured by the distance to its shore

For each body of water a small image holds the distance to the nearest shore, one value every 16 units or coarser for very large areas.
The colour gradient and the ripple line follow from it in the shader.
The outline itself is drawn as a polygon and is exact.

**Why:** the gradient must follow bays and islands.
Distances change slowly, so a coarse image is enough and does not depend on zoom or PPI.

**Consequences:** the picture drawn so far is copied before the water, because dark ground darkens it.
Maps without water do not pay for this.
The ripple is a fixed pattern of macDraft (DEC-004) and does not move, so exports are reproducible.
