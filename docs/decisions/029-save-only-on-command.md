# DEC-029 Maps are only written when the user saves

macDraft never writes a map file on its own.
Saving needs the command of the user, and the previous version is kept next to the map.
This replaces [DEC-011](011-version-1-is-read-only.md).

**Why:** the usual way on macOS is to write changes into the file after a moment.
The maps also belong to another program, whose users expect that nothing changes without a command.
Our knowledge of the format is not complete, so an unwanted change must be easy to undo, even after the app was closed.

**Consequences:** automatic saving is switched off, see [DEC-031](031-appkit-documents.md).
After a crash, changes since the last save are lost.
There is exactly one previous version.
The app reads the new text again before it writes it, which takes a moment with large maps.
