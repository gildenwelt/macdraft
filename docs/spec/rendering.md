# Rendering

This document describes what a map looks like, independent of any implementation.
Evidence levels as in [map-format.md](map-format.md).
Everything marked D is verified against reference images before the milestone that implements it is accepted.
Section 7 lists what has been compared so far.

## 1. Drawing order

Elements are sorted by layer number, then by kind, then by list order:

1. terrain
2. caves
3. building floors
4. water
5. patterns
6. materials
7. paths
8. objects
9. portals
10. walls
11. roofs

| Layer | Fixed content |
|---|---|
| -500 | Terrain |
| -300 | Cave floor |
| -200 | Building floors |
| 0 | Water |
| 500 | Free-standing portals |
| 599 | Manual walls, cave walls, shadows of building and manual walls |
| 600 | Building walls, anchored portals |
| 800 | Roofs |
| 900 | Grid, below user content on the same layer |
| 1000 | Lighting |
| above all | Texts, not affected by lighting |

On export the grid lies above the whole source level and is not lit.
On screen it is lit.
macDraft uses the export behaviour in both places, so the screen matches the exported image.

## 2. Sampling and colour

- Blending happens on the stored sRGB values, without conversion to linear light.
- Seamless textures repeat: terrain, paths, walls, caves, roofs, materials, patterns.
  Others clamp.
- The original filters bilinearly, and recoloured objects not at all.
  It shrinks without mipmaps and does not smooth edges.
  macDraft adds mipmaps and smooth edges (four samples per pixel) to avoid flicker.
  This is an intended difference: small exports look softer than those of the original.
- Recolouring is decided per pixel of the original image, before it is filtered or shrunk.

## 3. Elements

### Terrain

Each texture is tiled at native size from the map origin.
Weights are interpolated bilinearly across the map.

- **Height blend** (default): the height of a slot is texture alpha times weight.
  Only slots within 0.04 of the greatest height contribute, in proportion to how far they exceed that threshold.
- **Smooth blend**: sum of colour times weight.
  With eight slots the result is divided by the sum of the weights.

The result is opaque.
Terrain alpha is height, never transparency.

### Objects

The image is centred on `position`, then mirrored, scaled and rotated.
`mirror` alone decides about mirroring; a negative horizontal scale says the same and is not applied again.
The shadow is the same silhouette in black at 18 % opacity, directly below its object.
It is larger than the image by 32 image pixels per axis in total, before the scale of the object is applied.

**Recolouring** applies only to objects with `custom_color`.
A pixel is recoloured if green and blue differ by at most `red_tolerance`, the value `1 - (green + blue) / 2` is at least `min_saturation`, and `red - (green + blue) / 2` is greater than `min_redness`.
The new colour is the custom colour times the red value.
If the perceived brightness of the original exceeds one third, the excess is mixed in as white.
Custom alpha multiplies the pixel alpha.
Defaults: tolerance 0.04, saturation 0, redness 0.1, unless the pack overrides them.

### Paths

1. With exactly two control points, insert their midpoint.
2. Smooth by corner cutting.
   Cut distance is `0.05 + 0.2 * smoothness` of each segment.
   Number of rounds by control point count: 4 up to 10, 3 up to 30, 2 up to 100, 1 above.
   End points of open paths stay fixed.
3. Draw a textured strip of the given width.
   The texture repeats along the length and keeps its aspect ratio relative to the width.
   Its position is measured along the centre line.
   Points beside the line count from their foot on it, so the texture is not distorted at bends, and parts of it are covered on the inner side.

Fades run over the first and last tenth of the length.
They are calculated at the points of the strip and interpolated between them.
`grow` and `shrink` taper the width to zero over one third of the points, at most 50 points, with an ease-in-out curve.

### Walls

A strip as wide as the texture is high, tinted with `color` and multiplied by the wear texture of the map.
Without a wear texture nothing is multiplied.
The texture repeats at its native length from the first point.
This is verified for `normalize_uv` = `true`.
No map with `false` is known; macDraft draws both the same way.
Corners are sharp, bevelled or round according to `joint`.
A sharp corner that would be too long is bevelled.
Portals cut openings; wall points inside an opening are skipped.
Open ends and both sides of an opening get the end texture, mirrored at the start.
The shadow is a strip of twice the width, drawn only if `shadow` is set.
It is black with an opacity of 22 % in the middle 45 % of its width and 15 % outside.
Cave walls have neither shadow nor end texture.

### Portals

The image is centred on `position` and rotated.
A portal without image is only an opening.

### Building floors

Cells are drawn with their tileset, tinted with the cell colour, multiplied by the wear texture at double size, and clipped to the floor polygons.
Without a wear texture in the map nothing is multiplied.
Floors are opaque.
Polygons that run in the opposite direction are holes, see [map-format.md](map-format.md).

A simple tileset has 4 × 4 tiles of 256 pixels in the upper left corner of its image.
The rest of a larger image is not used.
The original picks one of the 16 tiles at random for every cell, also at the edge of a floor.
Tilesets of type `custom_color` recolour only reddish pixels, with a soft transition.

Smart tilesets choose the tile by its neighbours of the same tileset.
With bits for up 2, left 8, centre 16, right 32 and down 128, the lower half of the image is laid out as follows:

| Row | Column 0 | Column 1 | Column 2 | Column 3 |
|---|---|---|---|---|
| 3 | full | full | full | 186 |
| 4 | 176 | 56 | 184 | 152 |
| 5 | 178 | 24 | 18 | 146 |
| 6 | 146 | 144 | 48 | 154 |
| 7 | 50 | 58 | 56 | 26 |

Rows 0 to 2 are full tiles.
"Full" means all eight neighbours are present; 186 is the tile for four straight neighbours with at least one corner missing.
Corners count only if both adjacent straight neighbours are present.
Double smart tilesets repeat the layout in columns 4 to 7.
macDraft does not evaluate the neighbours yet: it draws full tiles everywhere and reports the cells.
If several tiles fit, the original picks one at random and does not store it, see [DEC-009](../decisions/009-deterministic-tile-variation.md).

### Patterns

The texture is tiled at native size in the local space of the shape and turned by `rotation`.
Colour tints the whole pattern, or only reddish pixels for colourable textures.
Wear does not apply to patterns, not even to simple tilesets used as patterns.
`outline` adds a thin border line.

### Caves and materials

The outline follows from the bitmap: each group of four neighbouring points forms a cell whose shape depends on which points are set, with cuts at the middle of the edges.
Points are then moved by the distortion table, caves fully and materials by half.
Adjacent cells are merged.

- Caves: tiled floor with `ground_color`, times wear.
  Walls run along the outline with `wall_color`, except where the entrance bitmap opens them or building floors cover them.
  At entrances the floor fades out.
- Materials: tiled texture with a border strip along the outline.
  `smooth` rounds the outline once.
- Colours apply only to colourable cave textures.

### Water

Colour runs from `shallow_color` at the shore to `deep_color` at `blend_distance` cells from it.
Alpha of both colours makes water transparent.
The ground below is slightly distorted, and dark ground darkens the water.
The original animates the distortion; macDraft draws one fixed state so that exports are reproducible.
Unless disabled, the shore has a border line and a ripple line 96 units further in.

### Roofs

Along the ridge line each segment has two sloping sides of `width`, joined at bends.
Hip roofs shorten the ridge by `width` at both ends and close it with triangles.
Dormers are open at one end.
Order: sides, hip faces, ridge, eave edge, hip lines.
With `shade`, the brightness of a side is `1 - contrast * (1 - s) / 2`.
Here `s` is the cosine of the angle between the sun direction and the downhill direction.
A side facing the sun stays as it is and the opposite side is darkened by the full `shade_contrast`.
The eave edge is always darkened by the full contrast, even without `shade`.

### Grid

Lines of 8 units on every cell border, including the outer ones, tinted with `grid.color`.
The pattern is chosen by the name of the grid texture: `dashes`, `dotted_line`, `narrow_line`, `thick_line`.
Narrow lines fill a quarter of the 8 units and thick lines half of them.

### Texts

Drawn at four times `font_size` in map units.
Missing fonts fall back to a system font and are reported.

## 4. Lighting

The finished image of a level is multiplied by the sum of ambient light and all lights.
A light contributes colour times intensity times its image.
The image covers `512 * range` units.
Lights with `shadows` are blocked by walls (centre line), closed portals, and objects and paths with `block_light`.

## 5. Helper textures

Wear, wall shadow, water border, ripple, outline and grid patterns are built-in assets of the original.
macDraft generates its own replacements: see [DEC-004](../decisions/004-only-user-supplied-assets.md).
The wear replacement is a uniform tone, the average of the default wear texture: 0.85 red, 0.83 green, 0.81 blue.
It applies if the map names a wear texture, whichever it is.
The brightness of walls therefore matches, but the fine stains are missing.

## 6. Export

- Image size is cells times PPI, or the chosen crop area.
- Presets: 256 best quality, 128 half, 300 commercial print, 70 Roll20, 54 TV 40", 80 TV 55".
- The image is rendered in tiles and written row by row.
  Tile borders must not be visible.
  Tiles are not identical bit by bit to an image drawn in one piece: rounding changes colours by one step, and rarely one of the four samples at an edge.
- PNG stores the physical resolution.
  Areas without content stay transparent.
- WebP allows at most **16383 pixels** per side.
  The largest possible PPI is `floor(16383 / cells of the longer side)`, for example 204 for 80 cells and 195 for 84 cells.
- Export composition, in this order: source level with its lighting, brightness and blur, overlay level with opacity and its own lighting, grid, texts, camera filter.
- Camera filters: none; printer-friendly (brightened greyscale); sepia (tinted greyscale with darkened edges).

## 7. Comparison with the original

Exports of the original were compared with those of macDraft.
Both images were blurred slightly first, because the original shrinks without filtering.
A pixel counts as different if a channel differs by more than 16 of 255.

| Compared | Result |
|---|---|
| Maps with only elements of M2 and all textures available | Usually below 3 % different pixels, in the best cases below 0.1 % |
| Position and shape of terrain, objects, paths, walls, portals, patterns and roofs | No difference found |
| Brightness of patterns | Equal |
| Outline of floors and their average colour per map | Outline equal, colour mostly within 1 %, at most 8 % in single channels of dark floors with wear |
| Arrangement of tiles in floors | Different, because the original does not store it |
| Roof shading | Equal if the export was made with the settings stored in the map |
| Grid | Not compared, no reference image available |

Known causes of larger differences:

- Elements of M4 are not drawn.
- The export contains a second level below or above the drawn one.
- Floors are darker although the map names no wear texture.
  This was seen only in exports made shortly after the map was created; the original seems to apply its default wear until the map is opened again.
- Built-in textures of the original are placeholders.
- The map was changed after its export.
- Another variant of a pack was used, see [DEC-015](../decisions/015-choose-pack-version.md).
- Fine details are softer, and wear has no stains, as described above.
