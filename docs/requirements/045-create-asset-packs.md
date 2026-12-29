# REQ-045 Create asset packs

macDraft builds a `.dungeondraft_pack` from a folder of raw assets, as the original does, so that authors need not switch programs.

## Acceptance criteria

- Create Asset Pack… in the Window menu and a button in the pack window open a window for new packs.
- The window takes a folder of raw assets and the description of the pack: name (required), version, author, keywords, whether other mapping software may read the pack, whether thumbnails are embedded, and optional own thresholds for custom colours.
- A `pack.json` already in the folder fills the form; its id is kept, so maps keep finding the pack; its unknown keys survive.
  Without one, the pack gets a new id of eight letters and digits that no known pack has.
- Before building, the window lists what the original would not use: no textures folder, files outside `textures/` and `data/`, images in unknown folders, walls without an end, materials without a border, metadata that cannot be read or names missing textures.
  Nothing is dropped because of these notes.
- Hidden files, links and the folder `thumbnails` are left out and named.
- The pack is written to a file chosen in a save panel, starting in the first pack folder.
  An existing file is replaced only when the whole new pack has been written; a failed or cancelled build leaves it as it was.
- The only file macDraft writes into the folder of raw assets is `pack.json`.
- Embedded thumbnails follow the rules of the original ([pack-format.md](../spec/pack-format.md)); images that cannot be read get none and are counted.
- The build runs in the background with progress and can be cancelled; quitting asks first.
- A pack written into a pack folder appears in the library.
- `macdraft pack create <folder> -o <file>` builds the same file from the command line, with options for the fields of the description.
