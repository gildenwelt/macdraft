# DEC-047 Made prefabs are groups in the map

After a prefab was made of chosen elements, macDraft writes a new `prefab_id` into them, as one step that can be taken back.

**Why:** the original groups those elements as well, but only in memory: it does not save the group, so it is gone when the map is opened again.
A group that comes and goes with closing the map is surprising, and macDraft keeps the state of a map only in the map.
The original reads a `prefab_id` of any element as a group, so it shows the same group.

**How:**

- The new id comes from `next_prefab_id`, like that of a placed prefab, and the counter moves on.
- Walls and texts get none, as they are not part of the prefab.
- Undo takes the group away; the prefab file stays.

**Alternatives:**

- Keeping the group only while the map is open, as the original does, which would need state outside of the map.
- Not grouping the elements at all, which differs from the original while the map is open.

**Consequences:** making a prefab changes the map and marks it as changed.
Separate takes the group away again.
