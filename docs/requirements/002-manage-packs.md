# REQ-002 Manage asset packs

The user chooses one or more folders with packs.
macDraft finds all packs in them, including subfolders.

## Acceptance criteria

- The list shows preview, name, author, version, size and number of textures, and can be searched.
- New, changed and removed files are noticed without a restart.
- Packs needed by a map are used automatically.
  Nothing has to be enabled per map.
- Two packs with the same id are shown as a conflict, and the user can choose one.
  Without a choice, [DEC-015](../decisions/015-choose-pack-version.md) applies.
- A note of the author on third-party software is displayed and does not block the pack, see [DEC-005](../decisions/005-third-party-note-is-informational.md).
- Damaged packs are listed with the reason.
- If the chosen folders contain no packs, the map window says so.

Milestone: M3
