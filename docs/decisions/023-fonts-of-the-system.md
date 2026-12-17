# DEC-023 Texts use the fonts of the system

Maps name a font but do not contain it.
macDraft looks for this name among the installed fonts and brings along none of its own.
A missing font is replaced by a similar one of the system and reported by name (REQ-011).

Letters are drawn as filled outlines, not as images.

**Why:** fonts of the original are third-party content (DEC-004), and users can install them themselves.
Outlines are sharp at every zoom, and need neither an atlas nor memory for textures.

**Consequences:** the same map can look different on two computers.
Fonts are searched once; a font installed later appears after a restart.
Right-to-left scripts and ligatures are not supported, and kerning only from the older table of a font (`kern`).
Characters without an outline in any font are reported.
Tests use a generated font and do not depend on the system.
