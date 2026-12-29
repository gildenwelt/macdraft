# DEC-053 Own map wizard

macDraft generates floor plans with its own code, following the behaviour of the original but not its random numbers, noise or exact shapes.

**Why:** the original's numbers come from its engine's random generator and noise, which macDraft does not have and must not copy (DEC-004).
Nobody needs the same plan as the original from the same seed; what counts is that the plans are alike: rooms of the same sizes, connected the same way, caves of the same kind.

**How:**

- The core rolls the plan with a seeded generator of its own, so that tests can repeat it.
- A dungeon becomes buildings through the building tool's own code, a cave through the cave bitmap; one edit holds everything, so that one step takes it back.
- The passages of caves sway along a sum of sine waves instead of a noise function.

**Alternatives:**

- A step that cannot be taken back, as the original does for caves: needless, since every edit of macDraft can be taken back.

**Consequences:** plans of macDraft and the original differ in detail; the map file is the same kind.
