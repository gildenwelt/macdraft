//! The Universal VTT format (REQ-042): the image of a level with what blocks the sight, its
//! doors and lights, for virtual tabletops. See `docs/spec/vtt-format.md`.

use serde_json::{json, Map, Number, Value};

use crate::map::{Level, MapFile, Portal};
use crate::scene::SightLines;
use crate::variant::Vec2;

/// The version of the format that the original writes.
const FORMAT: f64 = 0.3;
/// Map units per cell.
const CELL: f64 = 256.0;

/// The part of the map in the image, in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VttArea {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// The file for `level` of `map`, whose image of `area` with `ppi` pixels per cell is `image`.
pub fn universal_vtt(
    map: &MapFile,
    level: &Level,
    sight: &SightLines,
    area: VttArea,
    ppi: u32,
    image: &[u8],
) -> String {
    let lines = sight.lines.iter().map(|(points, closed)| line(points, *closed));
    let objects = sight.objects.iter().map(|points| line(points, true));
    let wall_portals = level.walls.iter().flat_map(|wall| &wall.portals);
    let portals = wall_portals
        .map(|portal| door(portal, false))
        .chain(level.portals.iter().map(|portal| door(portal, true)));
    let lights = level.lights.iter().map(|light| {
        json!({
            "position": cells(light.position),
            "range": number(light.range),
            "intensity": number(light.intensity),
            "color": light.color.to_text(),
            "shadows": light.shadows,
        })
    });
    let value = json!({
        "format": number(FORMAT),
        "resolution": {
            "map_origin": {"x": area.x, "y": area.y},
            "map_size": {"x": area.width, "y": area.height},
            "pixels_per_grid": ppi,
        },
        "line_of_sight": lines.collect::<Vec<_>>(),
        "objects_line_of_sight": objects.collect::<Vec<_>>(),
        "portals": portals.collect::<Vec<_>>(),
        "environment": {
            "baked_lighting": baked_lighting(map, level),
            "ambient_light": level.ambient_light.to_text(),
        },
        "lights": lights.collect::<Vec<_>>(),
        "image": base64(image),
    });
    crate::json::write(&value)
}

/// Whether the level shows its lights, as the map says. Shown if it does not say.
fn baked_lighting(map: &MapFile, level: &Level) -> bool {
    let levels = map.document().get("world").and_then(|world| world.get("levels"));
    let environment = levels.and_then(|levels| levels.get(level.index.to_string()));
    let environment = environment.and_then(|level| level.get("environment"));
    let baked = environment.and_then(|environment| environment.get("baked_lighting"));
    baked.and_then(Value::as_bool).unwrap_or(true)
}

/// A line of points; a closed one ends with its first point again.
fn line(points: &[Vec2], closed: bool) -> Value {
    let closing = points.first().filter(|_| closed && points.len() > 2);
    Value::Array(points.iter().chain(closing).map(|point| cells(*point)).collect())
}

fn door(portal: &Portal, freestanding: bool) -> Value {
    let position = portal.placement.position;
    let reach = portal.direction * portal.radius;
    json!({
        "position": cells(position),
        "bounds": [cells(position - reach), cells(position + reach)],
        "rotation": number(portal.placement.rotation),
        "closed": portal.closed,
        "freestanding": freestanding,
    })
}

fn cells(point: Vec2) -> Value {
    let mut map = Map::new();
    map.insert("x".into(), number(point.x / CELL));
    map.insert("y".into(), number(point.y / CELL));
    Value::Object(map)
}

/// Numbers that are not finite become 0, which JSON can hold.
fn number(value: f64) -> Value {
    Value::Number(Number::from_f64(value).unwrap_or_else(|| 0.into()))
}

/// Standard Base64 with padding.
fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let [a, b, c] = [0, 1, 2].map(|i| chunk.get(i).copied().unwrap_or(0));
        let group = u32::from(a) << 16 | u32::from(b) << 8 | u32::from(c);
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            if i <= chunk.len() {
                out.push(char::from(DIGITS[(group >> shift & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::base64;

    #[test]
    fn base64_is_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[255, 254, 253]), "//79");
    }
}
