# DEC-032 Surplus commas in the metadata of packs are accepted

If a metadata file of a pack is not valid JSON, commas directly before a closing bracket are removed, and it is read once more.
Commas inside of texts stay.
If that fails as well, the file is reported with its first error.

**Why:** about a tenth of the packs with tags have such commas.
Without their tags, objects cannot be found, and those that can be recoloured are not recognised.

**Alternatives:** a parser for a more generous dialect of JSON would be a new dependency and would accept more than is needed.

**Consequences:** only packs are read this way.
Maps stay strict, because they are written back (DEC-003).
