# DEC-033 Turning and scaling a path changes its points

When a path is turned, scaled or mirrored, macDraft writes new points and a new width.
The fields `rotation` and `scale` of the path stay as they are.

**Why:** every path of the analysed maps has a rotation of 0 and a scale of 1, so it is not known whether the original handles other values everywhere.
Walls do not have such fields at all, and both kinds should behave alike.

**Alternatives:** writing `rotation` and `scale` would need fewer changed numbers, but points would then be harder to edit and to snap.

**Consequences:** points are rounded to six digits with every change.
Taking a change back is still exact, because the old values are kept (DEC-030).
