# DEC-055 Level changes rebuild the map

Adding, deleting and ordering levels give a new map that takes the place of the old one in the window, as a change of size does (DEC-050).

**Why:** levels are known by their index.
The steps to take back, the level below, the prepared levels and the remembered view all name levels by index, and these indices change when a level is added on top, deleted or moved.
The original clears its undo history when it deletes a level.

**How:**

- The level objects move as a whole, so that everything in them stays (DEC-003); the indices are written anew without gaps.
- `editor_state.current_level` follows the level shown in the window, which the new window shows again; the level below is forgotten.
- A copy gives every object with a `node_id` a new id from `next_node_id`, and every `prefab_id` a new one from `next_prefab_id`.
  `wall_id`s of doors and the decimal ids in `shapes.walls` follow the new ids of their walls.
- Grid, wear, ambient light and names are ordinary steps that can be taken back.

**Alternatives:**

- Steps that can be taken back for levels as well: every step and every setting would have to follow the moved indices.

**Consequences:** after adding, deleting or ordering levels, the steps before are gone; Revert to Saved stays possible.
