# DEC-046 Patterns stay sorted by layer

When chosen patterns get a new layer, are brought to the front or sent to the back, or are copied, macDraft writes the whole list of patterns of the level again, sorted by layer.

**Why:** the original keeps the patterns of a level sorted by layer, and a new pattern comes last in its layer.
Other elements are moved to the end or start of their list; for patterns that would mix the layers, and the original would sort them on its own the next time it saves.

**How:**

- The list is sorted stably by layer, so that the order within a layer stays.
- Changed and new patterns go in front of the others of their layer, or behind them for Send to Back.
- The places of the chosen patterns afterwards come back with the edit, so that they stay chosen.
- Moving, mirroring and changes of the look change single patterns, as for the other elements.

**Alternatives:**

- Changing single elements and leaving the order as it comes, which does not match the original.
- Sorting the patterns when the map is saved, which would change the file in places the user did not touch.

**Consequences:** such an edit replaces the whole list of patterns, which reads all floors of the level again.
Patterns that a file has in another order are sorted the first time one of them is changed in this way.
