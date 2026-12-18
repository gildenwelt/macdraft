# DEC-036 The fill of a crowded bend of a path starts on the centre line

Where the inner sides of two segments of a path do not meet, a single slice of the texture fills the gap on the outer side.
This slice reaches from the point on the centre line to the outer side, so it shows the outer half of the texture.

**Why:** the original lets the slice start on the inner side of the segment before.
In tight bends of wide paths that point lies far away, and the slice lays the whole width of the texture across the path.
With a texture that has an opaque edge, such as a cliff, this shows as a thin splinter beside the bend.
Compared with an exported image of the original, the new fill deviates less from it than the old one.

**Alternatives:** a round fill on the outer side made no difference in that comparison.
Cutting off the loop that the inner side forms in such a bend did not work reliably and was dropped.

**Consequences:** only crowded bends of paths change.
The shape of the path, its centre line and the file stay the same.
Short pieces of the inner edge can still show inside very tight bends.
