# Asset pack format (`.dungeondraft_pack`)

## 1. Archive

A pack is an unencrypted Godot 3 resource archive.
All numbers are little endian.

| Offset | Size | Content |
|---|---|---|
| 0 | 4 | Magic `GDPC` |
| 4 | 4 | Archive version, must be `1` |
| 8 | 12 | Engine version, three integers; not evaluated |
| 20 | 64 | Reserved |
| 84 | 4 | Number of files |
| 88 | – | File entries |

File entry: path length (4), path (padded with zero bytes), offset (8), size (8), MD5 (16).
Offsets count from the start of the file.

Readers treat archives as untrusted input: check every length and range against the file size, limit path length and file count, reject paths outside `res://packs/`.
Nothing is extracted to disk.
Entries may share the same offset.

## 2. Contents

| Path | Content |
|---|---|
| `res://packs/<id>.json` | Pack description, read first |
| `res://packs/<id>/pack.json` | Same content |
| `res://packs/<id>/preview.png` | Optional preview, 256 × 320 pixels recommended |
| `res://packs/<id>/data/` | Metadata |
| `res://packs/<id>/textures/` | Images |
| `res://packs/<id>/thumbnails/` | Optional; file name is the MD5 of the image path plus `.png` |

The id is an eight-character string and the identity of the pack.
Two files with the same id are a conflict: macDraft reports it and uses the one chosen by the user.

### Description

`name`, `id`, `version` (text), `author`, optional `keywords`, optional `allow_3rd_party_mapping_software_to_read`, optional `custom_color_overrides` with `enabled`, `min_redness`, `min_saturation`, `red_tolerance`.
The overrides apply only if `enabled` is true.

## 3. Texture folders

| Folder below `textures/` | Use | Companion files |
|---|---|---|
| `objects/` | Objects, any depth | – |
| `terrain/` | Seamless terrain, alpha is height | – |
| `paths/` | Paths, tile left to right | – |
| `walls/` | Walls, tile left to right | `<name>_end`, optional `<name>_pillar` |
| `portals/` | Doors and windows | – |
| `lights/` | Light shapes, greyscale | – |
| `materials/` | `<name>_tile` | `<name>_border` |
| `patterns/normal/`, `patterns/colorable/` | Seamless patterns | – |
| `tilesets/simple/` | 4 × 4 tiles of 256 pixels, only the upper left 1024 pixels count | metadata |
| `tilesets/smart/` | 4 × 8 tiles | metadata |
| `tilesets/smart_double/` | 8 × 8 tiles | metadata |
| `caves/<name>/` | `floor` | `wall` |
| `roofs/<name>/` | `tiles` | `edge`, `ridge`, `hip` |

- Image formats: PNG, WebP, JPEG.
  Companion files have the same extension as the main file.
- Native resolution is 256 pixels per grid cell.
- A path containing `colorable` marks a texture whose reddish parts can be recoloured.

## 4. Metadata

- `data/tilesets/*.dungeondraft_tileset`: `path`, `name`, `type` (`normal` or `custom_color`), `color`.
- `data/walls/*.dungeondraft_wall`: `path`, `color`.
- `data/default.dungeondraft_tags`: `tags` (tag → list of image paths) and `sets` (set → list of tags).
  Paths are relative to the pack.
  The tag `Colorable` marks recolourable objects.
  Some packs have surplus commas before closing brackets, see [DEC-032](../decisions/032-read-tags-leniently.md).
  The original keeps tags of the user in a file of the same format outside of packs, with full `res://packs/<id>/` paths; when used, it takes the place of the tags of all packs.
  Its lists are sorted and indented with tabs.
  Evidence level D (see [map-format.md](map-format.md)).
  macDraft keeps its own tags in such a file, `tags.dungeondraft_tags` next to its settings (REQ-039).
- `data/default.dungeondraft_biomes`: name → list of four terrain paths.

A broken metadata file disables only itself and is reported with the pack name.
