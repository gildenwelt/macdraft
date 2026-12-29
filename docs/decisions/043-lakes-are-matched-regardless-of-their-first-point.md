# DEC-043 Lakes are matched regardless of their first point

When water is joined or cut, a lake of the result keeps its look if it has the same points as a lake before in the same order, beginning at any point and running either way round, and its holes do as well.

**Why:** the original keeps the look of a lake whose outline and holes have exactly the same list of points as before.
Its clipping library puts the points in a fixed order, but macDraft uses another one ([DEC-041](041-building-outlines-are-joined-with-i-overlay.md)), which may begin an unchanged outline at another point.
Comparing exact lists would give unchanged lakes the look of the brush.

**How:**

- A lake of the result is compared with the areas of the file, in their order; each area is used once.
- A matching lake keeps everything it has in the file, its `ref` and unknown fields included, and the text of its outline.
  Its holes keep theirs as well.
- Matching lakes keep their order in the tree; new ones follow in the order of the result.
- In older files, the look next to the tree is written into every lake, and taken away there, because the original would lay it over every lake again.

**Alternatives:** exact lists as in the original, which would change the look of lakes that were not touched.

**Consequences:** a lake that was not touched keeps its bytes in the file.
