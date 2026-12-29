# DEC-004 Only assets supplied by the user

macDraft neither contains nor imports artwork of the original.
Textures come only from packs and from images embedded in the map.
Built-in references count as missing (REQ-003).

Some helper textures of the original are needed for drawing but are not content: wear, wall shadow, water border and ripple, outline, grid patterns.
macDraft generates its own for these.
Wear is a uniform tone with the average brightness of the original.

**Why:** the artwork is protected by copyright.
Most maps use packs for all visible content.

**Consequences:** maps with built-in textures show placeholders there until M5 allows replacing them.
Small differences in floors, walls and shores are accepted.
