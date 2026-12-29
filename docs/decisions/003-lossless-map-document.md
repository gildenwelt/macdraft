# DEC-003 Maps are kept as a lossless document

The JSON is kept with field order, unknown fields and the original notation of numbers.
Typed elements are a view of it.
Edits change only the affected places, see [DEC-030](030-edits-with-opposites.md).

**Why:** the format has no public description and can contain data of mods and newer versions.
Anything else would lose data on saving without anyone noticing.

**Consequences:** somewhat more memory.
The decision must be made in M1, as adding it later would be expensive.
