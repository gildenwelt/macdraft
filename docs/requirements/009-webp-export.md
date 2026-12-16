# REQ-009 Export as WebP

Same options as [REQ-008](008-png-export.md), plus quality.

## Acceptance criteria

- Lossless or lossy with quality 1 to 100, default 90.
- If a side exceeds 16383 pixels, the dialog says so before the export, names the highest possible PPI and offers to use it.
- Transparency is preserved in both modes.

Milestone: M3
