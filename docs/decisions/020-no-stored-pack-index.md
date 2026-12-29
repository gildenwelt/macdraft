# DEC-020 The pack index is not stored

Packs are read again at every start of the app.
A later search in the same session takes over packs whose path, size and modification date are unchanged.
The app watches the folders and searches again two seconds after a change.

**Why:** only file tables and descriptions are read, which takes less than a second for almost 200 packs.
A stored index would save little and could be outdated or damaged.

**Consequences:** the first search is slow if the folders are on a slow network drive.
A search that finds nothing new does not disturb open maps.
If much larger collections appear, this decision should be reviewed.
