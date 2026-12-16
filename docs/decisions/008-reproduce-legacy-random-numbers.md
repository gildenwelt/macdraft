# DEC-008 Reproduce the legacy random number generator

The distortion table of caves and materials is filled with the subtractive generator that .NET traditionally uses for seeded `System.Random` instances.
macDraft implements this published algorithm itself.

Table order: row by row, per entry first x, then y.
Each value is `random * 2 * max - max` in single precision with `max` = `max_offset_distance`.
A point looks up the table with its doubled grid position, cut to whole numbers, modulo the table size.

**Why:** only the seed is stored in the map.
With other random numbers, cave walls would run differently and no longer fit objects placed next to them.

**Consequences:** test vectors for several seeds belong to the fixtures.
