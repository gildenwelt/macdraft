# Universal VTT format (`.dd2vtt`)

This document describes the Universal VTT file as the original writes it and as macDraft writes it (REQ-042).
Virtual tabletops read it to get a map image with its walls, doors and lights.

Evidence levels as in [map-format.md](map-format.md); everything here is **D** (derived from behavioural analysis), as no file of the original was at hand.

## 1. Container

A UTF-8 JSON object, tab-indented, with a trailing newline (D).
The original writes the keys in this order:

| Key | Type | Meaning |
|---|---|---|
| `format` | number | Version of the format, `0.3` |
| `resolution` | object | Where the image lies on the map, see section 2 |
| `line_of_sight` | list | Lines that block the sight, see section 3 |
| `objects_line_of_sight` | list | Outlines of objects that block light, see section 3 |
| `portals` | list | Doors and windows, see section 4 |
| `environment` | object | `baked_lighting` (bool), whether the level shows its lights; `ambient_light`, a colour |
| `lights` | list | See section 5 |
| `image` | string | The image file, Base64 with padding |

Points are objects `{"x": …, "y": …}` in cells: map units divided by 256, from the corner of the whole map.
Colours are eight hexadecimal digits AARRGGBB, as in maps.

## 2. Resolution

| Key | Meaning |
|---|---|
| `map_origin` | Upper left corner of the image in cells; 0, 0 without a chosen part of the map |
| `map_size` | Width and height of the image in cells |
| `pixels_per_grid` | Pixels per cell |

Coordinates elsewhere in the file are not moved by `map_origin`; readers subtract it.

## 3. Lines of sight

Each entry of `line_of_sight` is a list of points:

- Walls, cut into pieces where they have doors; a closed wall without doors ends with its first point again.
- The walls of caves, open at their entrances.
- Paths whose `block_light` is set, in their smoothed form.

Each entry of `objects_line_of_sight` is the outline of the opaque part of an object whose `block_light` is set, as the light uses it for shadows.
macDraft closes these outlines with their first point.

## 4. Portals

| Key | Meaning |
|---|---|
| `position` | Middle of the door |
| `bounds` | Its two ends: the middle minus and plus `direction` × `radius` |
| `rotation` | In radians |
| `closed` | Whether the door is closed |
| `freestanding` | `false` for doors in walls, which come first; `true` for free-standing ones |

## 5. Lights

| Key | Meaning |
|---|---|
| `position` | Middle of the light |
| `range` | Radius in cells, as in the map |
| `intensity` | As in the map |
| `color` | As in the map |
| `shadows` | Whether the light casts shadows |

## 6. Image

The original always embeds a PNG file.
macDraft also allows WebP ([DEC-051](../decisions/051-universal-vtt-with-webp-and-per-level.md)) and JPEG (REQ-043); readers that only expect PNG cannot show them.
Readers recognise the format by its first bytes: `\x89PNG`, `RIFF`, or the JFIF header `FF D8 FF E0`.
