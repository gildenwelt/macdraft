# REQ-011 Report elements that are not displayed

If macDraft cannot draw an element, or not completely, it says so.

## Acceptance criteria

- On opening, a notice lists type and number of the elements not displayed.
  Empty lists are not mentioned.
- This includes elements that exceed a safety limit, and characters that no font contains.
- Fonts that are not installed are listed by name.
  Their texts appear in another font.
- The notice appears again before an export.
- Unknown fields and element types of newer files are included.

Milestones: M3, M4 (fonts)
