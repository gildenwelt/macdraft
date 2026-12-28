# REQ-039 Tags and tag sets

Objects are found by tags and tag sets, and the user keeps tags of their own that take the place of those of the packs.

## Acceptance criteria

- The library offers a tag filter for objects, when placing and when scattering.
  It chooses a tag set and any number of further tags; every object that has one of the tags, or one of the tags of the set, is shown.
  Every tag is listed with the number of its objects in the packs, optionally of the chosen pack only, and tags without such objects are left out.
  Clear takes the whole filter away.
- The filter is kept in the settings (REQ-014) and shared by all windows ([DEC-048](../decisions/048-tag-filter-in-the-settings.md)).
- The window Tags, opened from the Window menu and from the filter, shows either the tags of the packs or the own tags, as in the original.
  The tags of the packs are the union of the tags and sets of all packs; they can be looked at but not changed.
  Choosing the own tags while there are none asks whether to copy those of the packs or to start empty.
- With the own tags, tags and sets are added and removed.
  Removing a tag takes it out of every set as well.
  A chosen tag marks its objects in a grid of all objects of the packs, which can be searched; a click gives an object the tag or takes it away.
  A chosen set lists all tags with checkmarks.
- The own tags are kept in a file of the original's format next to the settings and written after every change, through a temporary file.
  Import makes the tags of a file the own ones, such as the file the original keeps; Export writes the own tags into a file.
- A file that cannot be read, wrong entries in it and a file that cannot be written are shown in the window, not dropped.
- Recolourable objects stay those the packs mark, whichever tags are used.

## Notes

- The format of the tag file is described in [pack-format.md](../spec/pack-format.md), section 4.
- Tag files are untrusted input: at most 16 MiB and 100,000 entries are read, leniently as those of packs ([DEC-032](../decisions/032-read-tags-leniently.md)).
- Tag names are at most 100 characters long and must not be empty or begin or end with a space.
