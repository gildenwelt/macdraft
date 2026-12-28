# Working rules for macDraft

Read `docs/spec/overview.md`, the affected requirement and the related decisions before any change.

## Language

Conversation with the maintainer is in German.
Code, comments, documentation and commit messages are in English.

## Invariants

- The core has no UI and no GPU dependency (DEC-001).
- Screen and export use the same renderer (DEC-002).
- Maps are kept lossless: unknown fields survive (DEC-003).
- A map file is only written when the user saves, after the previous version was copied (DEC-029).
- No third-party artwork, code or shaders in the repository (DEC-004, DEC-010).
- New dependencies need a licence that fits that of macDraft; a test checks it (DEC-028).
- Maps and packs are untrusted input: no panics, checked ranges, bounded memory.
- No `unsafe` code in the crates (DEC-014), except in marked places of `macdraft-ffi` (DEC-018).
- Anything that cannot be displayed is reported, never dropped silently (REQ-003, REQ-011).

## Documentation

- Every functional change has a file in `docs/requirements/`, every non-obvious technical choice one in `docs/decisions/`.
  Numbers are consecutive.
  Next free: **REQ-041**, **DEC-050**.
- Markdown files have one sentence per line: a line break after every full stop that ends a sentence, none within a sentence, no limit on line length.
  Further sentences of a list item are indented to stay in that item.
  Table cells use a semicolon instead of a full stop between sentences.
- New knowledge about the formats goes into `docs/spec/` with its evidence level.
- Never mention private reference material, its names or its location in code, tests, documents or commit messages.

## Tests

- `make lint` and `make test` must pass without warnings before a change is finished.
- Fixtures in the repository are synthetic (DEC-013).
- Renderer tests need a Vulkan or Metal driver; on Linux a software driver is enough (Mesa lavapipe).
- Tests against real files use the directory in `MACDRAFT_CORPUS`.
  They are ignored by default and run with `make test-corpus`.
