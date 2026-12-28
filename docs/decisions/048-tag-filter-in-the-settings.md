# DEC-048 The tag filter is kept in the settings

macDraft keeps the tags and the set by which the library filters objects in its settings, not in the map.

**Why:** the original keeps this choice in the editor state of the map, so that choosing a tag changes the map.
A map is only written when the user saves ([DEC-029](029-save-only-on-command.md)), and a filter of the library is no part of the drawing.
Kept in the settings, the filter stays when another map is opened, and choosing tags never marks a map as changed.

**How:**

- The settings hold `tags_mode` (`packs` or `own`) and `tag_filter` with `set` and `tags`.
- The editor state of maps is kept as it is (DEC-003), so the original still finds its own choice.

**Alternatives:**

- Writing the choice into the editor state of the map, as the original does, which changes the map without a drawing step.
- Keeping one filter per window, which is lost when the window closes.

**Consequences:** all windows share one filter.
A filter chosen in the original is not taken over by macDraft.
