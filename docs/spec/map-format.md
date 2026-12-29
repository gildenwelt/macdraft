# Map file format (`.dungeondraft_map`)

This document describes the map format as macDraft reads it and, from M5 on, writes it.

Evidence levels:

- **C** (confirmed): observed in real map files.
- **D** (derived): known from behavioural analysis, not yet seen in a real file.
- **A** (assumed): plausible, needs a test map.

## 1. Container

A UTF-8 JSON object, tab-indented, with a trailing newline.
Empty objects and lists contain one empty line (C).

| Key | Type | Level | Meaning |
|---|---|---|---|
| `header` | object | C | Creation data, asset manifest, editor state |
| `world` | object | C | The map |
| `mod` | object | C | Data stored by mods, for example `.node_table`; absent in older files; preserve untouched |

### Value encodings

| Encoding | Example | Used for |
|---|---|---|
| Vector | `"Vector2( 10368, 11136 )"` | positions, scales, directions |
| Vector list | `"PoolVector2Array( 0, 0, 640, -384 )"` | points, flat x/y sequence |
| Byte list | `"PoolByteArray( 171, 0, 0, 83 )"` | terrain weights, bitmaps |
| Integer list | `"PoolIntArray( -1, -1 )"` | floor cells |
| Null in text | `"null"` | optional vectors |
| Colour | `"ff6b3834"` | hex, **alpha first** (AARRGGBB); six digits mean opaque |
| Id | `"5c"` | hexadecimal, lower case, no prefix |
| Texture | `"res://packs/<pack id>/textures/…"` | see section 7 |

Numbers may appear as integers or floats for the same field (`0`, `0.5`).
Readers accept both.
The original writes at most six significant digits, with an exponent from one million upwards (`1e+06`) and below 0.0001 (C for plain numbers, D for exponents).
Angles are radians unless stated otherwise.

### Coordinates

- Origin is the top left corner, x points right, y points down.
- One grid cell is **256 units**.
  At 256 PPI one unit is one pixel.
- Map size in units is `width * 256` by `height * 256`.

## 2. `header`

| Field | Level | Default if absent | Meaning |
|---|---|---|---|
| `creation_build` | C | – | Version string of the creating build |
| `creation_date` | C | – | `year`, `month`, `day`, `weekday`, `dst`, `hour`, `minute`, `second` |
| `uses_default_assets` | C | `false` | Whether built-in assets were enabled |
| `asset_manifest` | C | – | List of packs enabled for the map |
| `editor_state` | C | – | View and tool state |

Each `asset_manifest` entry has `name`, `id`, `version`, `author`, `keywords`, `allow_3rd_party_mapping_software_to_read` and `custom_color_overrides` (`enabled`, `min_redness`, `min_saturation`, `red_tolerance`).
`keywords` and the third-party flag are missing in older files.
Packs are matched by `id`.
A different `version` is a warning only, see [DEC-015](../decisions/015-choose-pack-version.md).
The manifest lists enabled packs, not used packs: it can be much longer than what the map needs.

`editor_state` contains `current_level`, `camera_position`, `camera_zoom`, `guide_position`, `trace_image`, `color_palettes`, `object_tags_memory`, `scatter_tags_memory`, `object_library_memory`, `scatter_library_memory`, `path_library_memory`, `sharpen_fonts`.

- `camera_zoom` is units per screen pixel: larger values show more of the map.
- `trace_image` is `null` or holds `image` (path), `scale`, `opacity`, `position` (D).
  `image` is a file path of the computer that wrote the map; `position` is the middle of the image in map units, and its size is its pixels times `scale`.
  The original offers scales from 0.1 to 10 and opacities from 0.01 to 1; a new image starts in the middle of the map with opacity 0.5 (D).
  It is drawn above the map in the editor and never exported.
  macDraft reads it but does not write it ([DEC-049](../decisions/049-trace-image-in-the-settings.md)).
- `color_palettes` holds lists of colours: `object_custom_colors`, `scatter_custom_colors`, `light_colors`, `grid_colors`, `deep_water_colors`, `shallow_water_colors`, `cave_ground_colors`, `cave_wall_colors`.
- `object_tags_memory` and `scatter_tags_memory` hold `set` and `tags`.
- The library memories hold `mode`, `scroll`, `selected`, `search_strictness`.

macDraft uses only `current_level`, the camera, the two palettes and `trace_image`, and preserves the rest.

## 3. `world`

| Field | Level | Default | Meaning |
|---|---|---|---|
| `format` | C | – | Format version, currently `3` |
| `width`, `height` | C | – | Size in grid cells |
| `next_node_id` | C | – | Next free element id (hex) |
| `next_prefab_id` | C | – | Next free prefab id (hex) |
| `msi` | C | – | Parameters of the organic outline distortion, section 6 |
| `grid` | C | – | `color`, `texture` |
| `building_wear` | C | built-in wear | Texture multiplied onto floors, walls and caves; `null` means none |
| `wall_shadow` | C | `true` | Shadow default for new walls; cave walls never have a shadow |
| `object_shadow` | C | `true` | Shadow default for new objects |
| `trace_image_visible` | C | `true` | Whether the trace image is shown; editor only |
| `embedded` | C | empty | Embedded images by name |
| `levels` | C | – | Levels by index `"0"`, `"1"`, …; index 0 is the topmost list entry |

How the original changes the size of a map (D):

- It adds cells at the top, bottom, left and right, or takes them away; width and height stay between 8 and 128 cells.
- Every element moves by the cells added on the left and at the top, times 256 units, and is kept even outside of the map.
- Floor cells and their colours, terrain weights and the bitmaps of caves and materials are copied into grids of the new size at that shift; what lies outside is lost, new terrain samples belong to the first slot.
- Afterwards its undo history is empty.

How the original changes settings and levels (D):

- The grid textures are `res://textures/grid/dashes.png`, `dotted_line.png`, `narrow_line.png` and `thick_line.png`, offered as Dashes, Dotted, Narrow Line and Thick Line.
- The wear textures are `res://textures/wear/grime.png`, `dust.png`, `noise.png` and `scratched.png`, or none.
- A new level is inserted first in the list, so it gets index 0 and every other level moves down by one; the level shown before stays the current one.
  It is empty as in a new map, or a copy of a level whose elements all get new ids, with the references to walls following them.
- Deleting a level is not possible for the last one; the current level is then the one above, or the next one if the first was deleted.
  Afterwards its undo history is empty.
- Levels are reordered by dragging; the current level stays the same level.
- How macDraft does this is described in [DEC-055](../decisions/055-level-changes-rebuild-the-map.md).

An `embedded` entry (D) has `width`, `height`, `format` (`raw` = RGBA8 pixels, `png`; default `raw`) and `data` (Base64).
Elements refer to it as `embedded://<name>`.

**Older formats:** below format 3 the `wall_id` of a portal is decimal instead of hexadecimal (D).
Other differences are unknown.
macDraft opens older files with a warning and refuses files with a higher `format` than it knows.

## 4. Level

| Field | Level | Section |
|---|---|---|
| `label` | C | Display name |
| `environment` | C | `baked_lighting` (bool), `ambient_light` (colour) |
| `layers` | C | User layers: number → name |
| `shapes` | C | 5.1 |
| `tiles` | C | 5.1 |
| `patterns` | C (empty) | 5.2, optional |
| `walls` | C | 5.3 |
| `portals` | C (empty) | 5.4, free-standing only |
| `cave` | C | 5.5 |
| `terrain` | C | 5.6 |
| `water` | C | 5.7 |
| `materials` | C (empty) | 5.8 |
| `paths` | C | 5.9 |
| `objects` | C | 5.10 |
| `lights` | C (empty) | 5.11 |
| `roofs` | C | 5.12, optional |
| `texts` | C (empty) | 5.13, optional |
| `texts_vis` | D | Whether texts are visible, optional, default `true`; only in newer maps |

`ambient_light` is authoritative on load.
`baked_lighting` records whether lights were visible and is not evaluated on load.

### Layers

Fixed layers are not stored: -500 Terrain, -300 Caves, -200 Floor, 0 Water, 500 Portals, 600 Walls, 800 Roofs.
Default user layers: -400 Below Ground, -100 Below Water, 100 to 400 User Layer 1 to 4, 700 Above Walls, 900 Above Roofs.

### Fields shared by placed elements

| Field | Meaning |
|---|---|
| `node_id` | Hex id, unique in the map; missing or duplicate: assign a new one |
| `prefab_id` | Optional hex id; groups elements placed as one prefab, see section 10 |
| `locked` | Optional bool; protects against editing |

List order is drawing order within a layer: later entries are on top.

## 5. Elements

### 5.1 Building floors: `shapes` and `tiles`

`shapes.polygons` is a list of vector lists: the outlines of all floors after merging.
Areas run clockwise on the screen (y points down), holes in the opposite direction, in any order.
A floor can lie inside the hole of another one.
`shapes.walls` lists the ids of the walls generated from them, as **decimal** integers (D), unlike every other id.

`tiles` describes the floor texture per cell, row by row:

| Field | Meaning |
|---|---|
| `cells` | `width * height` integers; `-1` is empty, others are keys of `lookup` |
| `colors` | `width * height` colours; absent: default colour of the tileset |
| `lookup` | Number → texture path |

Numbers in `cells` are only valid together with the `lookup` of the same file.
`tiles` may be a plain integer-list string in very old files (D).
Cells are visible only inside the polygons.

How the original changes floors (D):

- Outlines are whole numbers; new points are cut to whole numbers.
  A new shape is joined with all outlines, or taken away from them, by the non-zero rule.
  A moved corner changes only its own outline, without joining.
- An ellipse in a rectangle of width `w` and height `h` has `4 * round(0.24 * n)` corners, with `n = max(24, floor((w + h) / 64))`, and `n / 2 + 16` instead if `n` is below 32.
  Its first corner lies on the right, the next ones follow at equal angles.
- Cells are 256 units.
  In the rectangle around the change, a cell gets the tileset when an edge of an outline crosses a side of the cell, shrunk by half a unit on every side, or the upper left corner of the shrunk cell lies inside an outline.
  Holes count as outlines of their own here.
  Every cell of the rectangle gets the colour of the brush, also an empty one.
- `cells` is written as `PoolIntArray( … )`, `colors` as a list of AARRGGBB texts for every cell, and `lookup` names every tileset the original has loaded, not only those in use.
- Walls run along every outline, closed, and are cut where the cave of the level lies.
  For each such line the original looks for the first generated wall with as many points that shares a point with it:
  if all points are the same, the wall stays; otherwise a new wall gets its texture and colour.
  Without such a wall a new one gets the texture and colour of the tool, but after drawing a shape only where it touches that shape.
  Walls that are not kept are removed; their doors move to the nearest fitting place on the walls, within 64 units, and keep their ids.
- Generated walls have `type` 0, `normalize_uv` true, `shadow` as `wall_shadow` of the map and `joint` from the tool.

### 5.2 `patterns` (D)

`position`, `shape_rotation`, `scale` (default `1, 1`), `points`, `layer`, `color`, `outline` (bool), `texture`, `rotation`.
`shape_rotation` turns the shape, `rotation` only the texture.

How the original draws and changes patterns (D unless marked):

- A new pattern has `position` `0, 0`, `shape_rotation` 0 and `scale` `1, 1`; its points are those on the map.
  Its fields are written in the order above, followed by `node_id`.
- `rotation` is in radians; the tool offers −180° to 180° in tenths of a degree.
- A pattern without a texture is a plain colour and has neither `texture` nor `rotation`.
- The usual colour of a texture is white for patterns, `6b3834` for colourable patterns and that of the tileset for simple tiles.
  The colour button starts with `6b5b51`; that a plain pattern starts with it is C.
- The patterns of a level are kept by layer: saving writes the layers in ascending order, and a new pattern comes last in its layer.
- A polygon that cannot be divided into triangles, because it crosses itself, is refused with a warning.
- Corners are grabbed within 16 points; dragging an edge adds a corner there.
  Deleting a corner of a pattern with three removes the pattern.

How macDraft changes chosen patterns (REQ-035, C):

- Moving, turning and scaling change `position`, `shape_rotation` and `scale`; `points` stay.
- Mirroring mirrors `points` in the frame of the pattern, mirrors `position` and negates `shape_rotation`, so that `scale` stays positive; the texture keeps its `rotation`.
- A new layer, front and back, and copies keep the patterns sorted by layer (DEC-046).

### 5.3 `walls`

| Field | Meaning |
|---|---|
| `points` | Absolute map coordinates |
| `texture`, `color` | Texture and tint |
| `loop` | Closed outline |
| `type` | `0` generated by a building, `1` drawn manually, `2` cave (never stored) |
| `joint` | `0` sharp, `1` bevel, `2` round |
| `normalize_uv` | Texture coordinates follow the line length |
| `shadow` | Default `true` |
| `portals` | Portals anchored in this wall |

### 5.4 Portals

Same fields for anchored and free-standing portals: `position`, `rotation`, `scale`, `direction`, `texture`, `radius`, `point_index`, `wall_id`, `wall_distance`, `closed`.

- `direction` is the unit vector along the wall.
  The opening spans `position ± direction * radius`.
- `point_index` is the wall segment; many files leave it out (C).
  `wall_distance` is that index plus the fraction along the segment.
- `rotation` is the angle of `direction`, or differs from it by half a turn (C).
- `closed` means the portal blocks light.
- For free-standing portals `wall_id` is the hex form of -1 (`ffffffff`).
- The original makes the opening as wide as the image, so `radius` is half its width; without an image the width is 256 (D).
- A portal that is turned around has `rotation` half a turn away from the angle of `direction`; nothing else marks it (D).
- The original places no portal near a bend of its wall, and none overlapping another one on the same wall (D).
- New portals have their fields in this order: `position`, `rotation`, `scale`, `direction`, `texture`, `radius`, `point_index`, `wall_id`, `wall_distance`, `closed`, `node_id`; an opening has the texture `res://textures/ui/null.png` (D).

### 5.5 `cave`

`bitmap`, `entrance_bitmap` (optional), `ground_color`, `wall_color`, `texture` (floor; the wall texture is the file with `floor` replaced by `wall`).

Both bitmaps have `(4*width + 3) * (4*height + 3)` bits, row by row, least significant bit first.
Byte length is `floor(bits / 8) + 1`.
An `entrance_bitmap` of the wrong length is ignored with a warning.
The grid has a margin of one cell on each side; the cell size is 64 units.

Bit `(x, y)` is the point `((x - 1) * 64, (y - 1) * 64)` of the map.

How the original changes caves (D unless marked):

- Its cave brush has five sizes.
  For digging they are discs of 3, 4, 5, 6 and 11 points, for blasting of 3, 4, 5, 6 and 7 points; the outline at the pointer has a radius of the size times 64 units.
- The brush sets the points of `bitmap` when digging and of `entrance_bitmap` when blasting; with Alt held it clears them.
- While the button is held, it paints again only when the pointer has moved at least 32 units.
- Where exactly the disc lies at the pointer is decided by the engine; macDraft puts its middle on the pointer (C).
- A stroke is one step to take back.
  After digging, the walls of the buildings are cut anew by the cave, matched to the old ones as when buildings are drawn (section 5.1), in the same step.
- New caves have the colour `ff7f7e71` for ground and walls and the texture `res://textures/caves/colorable/floor.png`.

### 5.6 `terrain`

| Field | Default | Meaning |
|---|---|---|
| `enabled` | `false` | Off means the level is transparent here |
| `expand_slots` | `false` | Eight instead of four textures |
| `smooth_blending` | `false` | Linear blend instead of height blend |
| `texture_1` … `texture_4` | – | Slots 1 to 4 |
| `texture_5` … `texture_8` | – | Only with `expand_slots` |
| `splat` | – | Weights of slots 1 to 4 |
| `splat2` | – | Weights of slots 5 to 8, only with `expand_slots` |
| `macdraft_transition` | `0.04` | Width of the transition without smooth blending; a field of macDraft's own (DEC-039), not known to the original |

A weight map has `4*width` by `4*height` samples with four bytes each, row by row.
Byte length is `width * height * 64`.
A slot may name a texture that has no weight anywhere; a missing texture is only a problem if its slot is used.

How the original changes the terrain (D):

- Sample `i` of a row lies at `(i + 0.5) * 64` units, so there are four samples per cell.
- Its brush is a soft circle; its size setting is 8 at first and the radius is the size times 128 units.
- While the button is held, each weight under the brush moves towards the chosen slot alone, by four times the brush value per second.
  With eight slots this goes across both weight maps.
- A stroke is one step to take back.
- Filling gives every sample to one slot.
- Switching to eight slots creates `splat2` with zeros everywhere.
  Without eight slots, `texture_5` to `texture_8` and `splat2` are not saved.
- Empty slots have no `texture_N` key.
- `enabled` hides the terrain of the level; hidden terrain is not painted.

### 5.7 `water` (contents D)

`disable_border` (bool, default `false`) and optionally `tree`.
A tree node has `ref`, `polygon`, `join`, `end`, `is_open`, `deep_color`, `shallow_color`, `blend_distance` (in cells) and `children`.
The root has no polygon.
Children alternate between areas and holes.
Older files keep the two colours and the distance once, next to `tree`; the original then lays them over every area when it reads the file (D).

How the original writes the tree (D unless marked):

- Polygons are those of its clipping library, in whole map units: areas run clockwise on the screen, holes the other way round, and an island in a hole is a child of the hole.
- `ref` is a number of the running program without meaning in the file; `join` and `end` are 0 and `is_open` is `false`.
- Holes and the root have no look of their own; the original writes the colour `00000000` and the distance 0 for them (C).
- Its water brush paints a bitmap with a margin of four cells of 64 units around the map, with discs of 3, 4, 5, 6 and 11 points; the outline at the pointer has a radius of the size times 64 units.
  While the button is held, it paints again only when the pointer has moved at least 32 units.
  The outline of the bitmap is moved by the offsets of section 6, like that of a cave.
- When the button is released, or a rectangle, ellipse or polygon is finished, the new area is joined with all water of the level, or cut out of it with Alt held, with the non-zero rule.
- An area of the result whose outline and holes have the same points as before keeps its look; every other one gets the colours and distance set in the tool.

### 5.8 `materials` (D)

Layer number → list of `bitmap`, `texture`, `smooth`.
The bitmap has `(2*width + 3) * (2*height + 3)` bits, encoded like caves, with a cell size of 128 units.
The border texture is the file with `_tile` replaced by `_border`.

How the original changes materials (D unless marked):

- Its material brush paints one material of one layer, chosen by its texture; with Alt held it erases it.
  Its five sizes are discs of 3, 4, 5, 6 and 7 points; the outline at the pointer has a radius of the size plus one, times 128 units.
  While the button is held, it paints again only when the pointer has moved at least 32 units.
- Where exactly the disc lies at the pointer is decided by the engine; macDraft puts its middle on the pointer (C).
- An entry is written as `bitmap`, `texture`, `smooth`.
  Each layer keeps a material only once; a new one comes at the end of its list, a new layer at the end of `materials`.
- Entries whose bitmap is empty are not saved; a layer without entries is written as an empty list.
- Moving a material to the front of its layer changes only the running program, not the file.

### 5.9 `paths`

| Field | Meaning |
|---|---|
| `position`, `rotation`, `scale` | Placement |
| `edit_points` | Control points relative to `position` |
| `smoothness` | 0 to 1 |
| `texture`, `width`, `layer` | Appearance; width in units |
| `fade_in`, `fade_out` | Transparent ends |
| `grow`, `shrink` | Width tapers at start or end |
| `block_light` | Default `false` |
| `loop` | Closed path |

Paths with fewer than two points are ignored.
In all analysed files `rotation` is 0 and `scale` is `1, 1`, and the first point is usually `0, 0` (C).

### 5.10 `objects`

`position` (centre), `rotation`, `scale`, `mirror` (flip x, decides alone), `texture`, `layer`, `shadow` (default `true`), `block_light` (default `false`), `custom_color` (optional).

The original writes the fields in this order, followed by `node_id`.
Every object that can be recoloured has a `custom_color` (C).
Most objects are on layer 100.

### 5.11 `lights` (D)

`position` (centre), `rotation` (radians), `range` (radius in cells), `intensity`, `color`, `texture`, `shadows`.

The original writes the fields in this order, followed by `node_id`, and `prefab_id` for lights of a group (D).
Its light tool offers a range from 0.5 to 20 cells in steps of 0.1, at first 5, and an intensity from 0.5 to 3 in steps of 0.1, at first 1 (D).
New lights cast shadows, have the colour `ffeccd8b` and the shape `res://textures/lights/fragments.png` at first (D).
The colours offered for lights are the palette `light_colors` of the header (C).
The built-in shapes are `soft`, `point` and `fragments` in `res://textures/lights/`; packs bring others in `textures/lights/` (D).
None of the analysed maps contains a light.

### 5.12 `roofs`

`shade` (bool), `shade_contrast` (0 to 1), `sun_direction` (**degrees**) and the list `roofs` with `position`, `rotation`, `scale`, `points` (ridge line), `texture` (the `tiles` file), `width` (ridge to eave) and `type` (`0` gable, `1` hip, `2` dormer).

The original writes the settings in the order `shade`, `shade_contrast`, `sun_direction`, `roofs`, and a roof in the order `position`, `rotation`, `scale`, `points`, `texture`, `width`, `type`, followed by `node_id` (D).
`width` is in map units (D).
A level without roofs is written with shading on, a contrast of 0.5 and a sun direction of 45 (D).
The roof tool of the original starts with shading on, a contrast of 0.3 and a sun direction of 45; it offers −180 to 180 for the sun and 0 to 1 for the contrast (D).
Its shading applies at once to all roofs of the level (D).
A new roof has no offset, rotation or scaling: its ridge is in map coordinates (D).
It is drawn as a dragged box, whose ridge runs through the middle along the longer side, from the side where dragging began, with half the shorter side as width; or point by point, with a width of 3 cells at first, from about 0 to 16 (D).
New roofs go last in the list, or first when sorted under the others (D).
Roofs are chosen, moved, turned, scaled, copied and deleted with the other elements; mirroring negates the x scale and the rotation and mirrors the position (D).

### 5.13 `texts` (D)

`text`, `position` (upper left corner), `font_name`, `font_size`, `font_color`, `box_shape` (`0` none, `1` square, `2` rounded).
With a box also `box_border_width`, `box_background_color`, `box_border_color`.

The original writes the fields in this order, followed by `node_id` (D).
`font_size` and `box_border_width` are whole numbers; the original reads them as such (D).
A text is a single line (D).
Its text tool offers sizes from 8 to 256, at first 32, and border widths from 0 to 16, at first 4 (D).
New texts are black, without a box, in the font Libre Baskerville; a new box is white with a black border (D).
`font_name` is the family of the font, followed by its style unless that is Regular (D).
None of the analysed maps contains a text.

## 6. Organic outline distortion (`msi`)

`offset_map_size` (512), `max_offset_distance` (0.2), `cell_size` (64), `seed` (hex).
Caves, materials and water brushes move their outline points by offsets from a square table filled with pseudo-random vectors, measured in cells of the bitmap.
The table must be reproduced exactly, otherwise cave outlines differ from the original: see [DEC-008](../decisions/008-reproduce-legacy-random-numbers.md).

## 7. Texture references

| Prefix | Source | Handling |
|---|---|---|
| `res://packs/<id>/` | Asset pack | Look up in the pack library |
| `res://textures/` | Built-in asset | Not available, see [DEC-004](../decisions/004-only-user-supplied-assets.md) |
| `res://textures/ui/null.png`, `null_min.png` | No texture | Nothing is drawn; a portal is only an opening. On a wall it counts as a missing built-in texture, because the original draws its default wall there |
| `embedded://` | `world.embedded` | Decode from the map |

Derived files (wall end, cave wall, roof parts, material border) are never stored in the map.

## 8. Rules for writing

1. Unknown fields, field order and number notation stay as read.
2. Elements that were not edited are written unchanged.
3. Unresolvable texture paths are kept.
   The original drops such objects when loading; macDraft must not.
4. Write to a temporary file, then replace the target.
   Keep a backup of the previous version.
5. New elements get the next free ids, and `next_node_id` and `next_prefab_id` move on.
   Ids that are in use are never given out, even if these counters lag behind.
6. Numbers of edited values have at most six significant digits.
7. When an object is mirrored, `mirror` and the sign of the width are written so that they say the same.
8. Packs of new textures are added to `asset_manifest`.

## 9. New maps

What the original writes into a new map, as macDraft writes it too ([REQ-026](../requirements/026-create-new-maps.md)):

- `header`: `uses_default_assets` is `false` in macDraft, and `asset_manifest` lists only the packs of the textures in use.
  `creation_build` names the creating program; the original only notes a different build in its log (D).
- `editor_state`: `guide_position` is `"null"`, `trace_image` and the three library memories are `null`, both tag memories are `{"set": 0, "tags": []}`, `sharpen_fonts` is `true` (C).
  `color_palettes` holds the same lists in every map that has not changed them (C); macDraft writes those.
- `world`: `next_node_id` and `next_prefab_id` are `"0"`; `msi` has `offset_map_size` 512, `max_offset_distance` 0.2, `cell_size` 64 and a random eight-digit hex `seed` (C).
  `grid` is colour `7f000000` with `res://textures/grid/dotted_line.png`; `building_wear` is `res://textures/wear/grime.png`, or `null` without wear (C).
- A new level is called `Ground` and has all default user layers, white `ambient_light`, `baked_lighting` on, empty lists and an empty `materials` object (C).
  `roofs` is `{"shade": true, "shade_contrast": 0.5, "sun_direction": 45, "roofs": []}` and `water` is `{"disable_border": false}` (C).
- `tiles` has `-1` in every cell, `ffffffff` as every colour and an empty `lookup` (D).
- `cave` has empty `bitmap` and `entrance_bitmap`, ground and wall colour `ff7f7e71` and `res://textures/caves/colorable/floor.png` (C).
- `terrain` is enabled with four slots, `res://textures/terrain/terrain_dirt.png`, `…_gravel.png`, `…_sand.png` and `…_snow.png`, and every sample belongs to slot 1 (D).

## 10. Prefab files (`.dungeondraft_prefab`) (D)

A prefab keeps chosen elements in a file of its own, outside of any map.
The original keeps it as `prefabs/<set>/<name>.dungeondraft_prefab` in its user folder; a set is a folder, and a name is unique within its set.

The file is a JSON object with up to six lists, each only if it is not empty, in this order: `objects`, `pattern_shapes`, `portals` (free-standing doors), `pathways`, `lights`, `roofs`.
Each entry has the fields of the element in a map (sections 5.2, 5.4, 5.9 to 5.12), without `node_id`, at its position on the map it was made from.
The original writes it with tabs; text copied to its clipboard has the same lists and the field `dungeondraft_clipboard`.
Walls and texts cannot be part of a prefab.

When a prefab is placed, all its elements get new ids and one new `prefab_id`, and the middle of the box around them lies at the pointer, snapped to the grid if snapping is on.
In the map, elements with the same `prefab_id` form a group: choosing one chooses all of them, and they are moved together.
Separating them removes their `prefab_id`.
The original also groups the elements a prefab was made of, but only until the map is closed; macDraft writes that group into the map ([DEC-047](../decisions/047-made-prefabs-are-groups-in-the-map.md)).

macDraft reads prefab files of at most 16 MiB with at most 10,000 elements.
It cannot place free-standing doors yet; it reports them, and what it cannot read, when the prefab is chosen.
