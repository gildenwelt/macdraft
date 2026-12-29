# DEC-049 The trace image is kept in the settings

macDraft keeps the trace image of a map with the other state of the map in its settings, not in the map.
It reads the trace image the original keeps in a map, but never writes it.

**Why:** the original keeps the trace image in the editor state of the map, so that choosing or moving it changes the map.
A map is only written when the user saves ([DEC-029](029-save-only-on-command.md)), and a picture to draw after is no part of the drawing.
The path of the image points into the computer that wrote the map, which says nothing on another computer.
Like the tag filter ([DEC-048](048-tag-filter-in-the-settings.md)), the trace image is a matter of the window.

**How:**

- `MapState` holds `trace` with `file`, `scale`, `opacity`, `x`, `y` and `visible`.
- Without stored state, the map's `editor_state.trace_image` and `world.trace_image_visible` are taken over.
- Both fields stay in the map as they are (DEC-003).

**Alternatives:**

- Writing the trace image into the editor state of the map, as the original does, which changes the map without a drawing step.

**Consequences:** a trace image chosen in macDraft does not appear in the original, and one changed in the original is not taken over once macDraft has state for the map.
