# DEC-050 Resized maps are rebuilt

Changing the size of a map gives a new map, which takes the place of the old one in the window, without a step to take back.

**Why:** the original clears its undo history after a change of size, too.
macDraft keeps the size of a map fixed while a window shows it: the view, the prepared levels, the pictures and the controls depend on it.
A new map as a whole is simple and safe; Revert to Saved stays possible, and nothing is written before the user saves (DEC-029).

**How:**

- The core changes the document field by field: positions and points move, the grids are copied, and the result is read again as a check.
- The window takes the new map like a reverted one: a new model, an empty undo history, and the document marked as changed.
- The stored view of the map is forgotten and the trace image moves along.

**Alternatives:**

- A step that can be taken back, which needs a window whose map can change its size.

**Consequences:** the steps before a change of size are gone.
