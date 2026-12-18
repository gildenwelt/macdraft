# DEC-039 The width of the terrain's transition is a field of its own in the map

Without smooth blending, the terrain shows only the strongest textures, with a narrow transition between them.
The width of this transition can be set per level, and the map keeps it in the field `macdraft_transition` of the level's terrain.

**Why:** the format knows only whether the terrain is blended smoothly, not how wide the transition is.
The width belongs to the map, like the other settings of the terrain, so that it is the same on every computer and in every export.
The prefix makes clear that the field is not part of the original format and keeps it apart from fields the original may add.

**Alternatives:** keeping the width in the settings of the app, per map, which would make the same map look different elsewhere; replacing the switch by a slider from hard to smooth, which the original could not show either.

**Consequences:** the width is 0.04 at first, as before, and limited to 0.01 to 0.5.
The usual width is not written, so maps that are not changed stay byte for byte as they are.
A value that is no number is reported and kept until the slider is moved.
The original does not know the field: it shows its own transition and probably drops the field when it saves.
