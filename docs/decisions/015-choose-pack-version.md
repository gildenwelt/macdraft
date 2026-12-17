# DEC-015 Choice between packs with the same id

Maps refer to packs by id, and users often have several files with the same id.
For every texture the first of these files that contains it is used:

1. the file chosen by the user,
2. files with the name and the version noted in the map,
3. files with only the same version,
4. files with only the same name, newest version first,
5. all others, newest version first.

Versions are compared number by number, with a full stop or a comma as separator.
If this leaves several files, the one with the shorter file name comes first.

**Why:** textures are added and removed between versions, so a single file per id leaves textures missing although the user has them.
The version noted in the map is the one its author saw.
Some packs exist in variants with the same id and the same version, for example with brighter colours.
The map notes the name of the variant that was used.
Other packs have the version in their name, so the name alone must not decide.

**Consequences:** one map can use several files of the same pack.
The report names the version used if it differs from the one noted in the map.
If the variant noted in the map is not available, another one is used and colours can differ; the user can choose the file (REQ-002).
