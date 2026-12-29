# DEC-054 Writing packs

macDraft writes packs itself, in the archive format it already reads, and touches the folder of raw assets only for `pack.json`.

**Why:** the original writes its description and its thumbnails into the folder of raw assets; the folder belongs to the author, and thumbnails there would only be packed again later.
The id in `pack.json` must stay, otherwise maps that use the pack lose it.

**How:**

- The archive is written to `<target>.part` next to the target and renamed when complete, so a pack in use is never half replaced.
- The file table is written first with empty checksums; the files are streamed into the archive and the MD5 of each is filled in at the end.
  Memory stays small for packs of any size.
- MD5 comes from the `md-5` crate (MIT or Apache-2.0), also for the names of thumbnails, which the original derives from the MD5 of the inner path.
- Thumbnails are made by macDraft's own image code after the rules of the original, side by side; macDraft itself does not read them.
- Hidden files (names starting with a dot), links and an earlier `thumbnails` folder are left out and named in the notes.
- Paths that are longer than readers accept or are not valid UTF-8 are left out and named.
- The description is written with tabs, as the original does; keys macDraft does not know stay.

**Alternatives:**

- Writing thumbnails into the source folder as the original does: refused by the user.
- An own MD5: a small dependency with a fitting licence is less risk.

**Consequences:** packs built by macDraft and by the original from the same folder hold the same files, apart from thumbnails and hidden files.
