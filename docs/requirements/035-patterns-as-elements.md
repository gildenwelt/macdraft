# REQ-035 Patterns as elements

Patterns are chosen, moved, turned, mirrored, copied, reordered, deleted and changed in the inspector like the other elements.

## Acceptance criteria

- Without a kind in the library, a click chooses the topmost element under the pointer by layer, patterns included: inside the pattern or within the tolerance of its outline.
  Patterns with a plain colour can be chosen as well, locked ones cannot.
- A frame chooses patterns that lie completely inside it, as objects, paths and walls.
- Like paths and walls, a pattern that is not chosen yet is chosen by a click and only moved by dragging once it is chosen, because patterns often lie below everything else.
- Moving, turning and scaling change the frame of the pattern; its points keep their own frame.
  Mirroring keeps its scale positive and the rotation of its texture.
- Duplicate puts the copies half a cell further, in front of the other patterns of their layer, and chooses them.
- A new layer puts the patterns in front of the others of that layer; Bring to Front and Send to Back act within their layer.
  The patterns of a level stay sorted by layer, as in the original ([DEC-046](../decisions/046-patterns-stay-sorted-by-layer.md)).
- Delete removes the chosen patterns.
- The inspector shows for chosen patterns:
  - the layer and the colour with those of the other elements;
  - Other Texture… with the textures of the Patterns kind, and No Texture for a plain colour, when only patterns are chosen;
  - the rotation of the texture, if all have a texture, and Outline.
  Values that differ are shown as such, and a change applies to all.
- A single pattern shows its column, row and angle; changing them moves and turns it.
- Every change is one step that can be taken back.
  Fields that macDraft does not know survive.
- With the Patterns kind of the library, a click still chooses a pattern to change its corners ([REQ-034](034-draw-patterns.md)); the inspector points there.

## Notes

- How the fields change is in [map-format.md](../spec/map-format.md), section 5.2.
