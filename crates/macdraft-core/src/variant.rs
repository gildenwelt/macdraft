//! Values that the map format stores as text: vectors, lists, colours and ids.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Color {
    pub a: u8,
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

/// Returns the text between the brackets of `name( … )`.
fn body<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.trim().strip_prefix(name)?.trim_start().strip_prefix('(')?.strip_suffix(')')
}

fn list<T>(text: &str, name: &str, item: impl Fn(&str) -> Option<T>) -> Option<Vec<T>> {
    let body = body(text, name)?.trim();
    if body.is_empty() {
        return Some(Vec::new());
    }
    body.split(',').map(|part| item(part.trim())).collect()
}

fn finite(text: &str) -> Option<f64> {
    text.parse::<f64>().ok().filter(|n| n.is_finite())
}

impl std::ops::Add for Vec2 {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y)
    }
}

impl std::ops::Sub for Vec2 {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y)
    }
}

impl std::ops::Mul<f64> for Vec2 {
    type Output = Self;
    fn mul(self, factor: f64) -> Self {
        Self::new(self.x * factor, self.y * factor)
    }
}

impl Vec2 {
    pub fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y
    }

    /// Positive if `other` points to the right of `self` on a screen, where y points down.
    pub fn cross(self, other: Self) -> f64 {
        self.x * other.y - self.y * other.x
    }

    pub fn length(self) -> f64 {
        self.x.hypot(self.y)
    }

    /// The vector with length 1, or zero for a zero vector.
    pub fn normalized(self) -> Self {
        let length = self.length();
        if length > 0.0 {
            self * (1.0 / length)
        } else {
            Self::default()
        }
    }

    /// Turned by a quarter to the left on a screen, where y points down.
    pub fn left(self) -> Self {
        Self::new(self.y, -self.x)
    }

    pub fn lerp(self, other: Self, weight: f64) -> Self {
        self * (1.0 - weight) + other * weight
    }

    pub fn rotated(self, angle: f64) -> Self {
        let (sin, cos) = angle.sin_cos();
        Self::new(self.x * cos - self.y * sin, self.x * sin + self.y * cos)
    }

    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match list(text, "Vector2", finite)?[..] {
            [x, y] => Some(Self { x, y }),
            _ => None,
        }
    }

    pub fn parse_list(text: &str) -> Option<Vec<Self>> {
        let numbers = list(text, "PoolVector2Array", finite)?;
        if numbers.len() % 2 != 0 {
            return None;
        }
        Some(numbers.chunks_exact(2).map(|p| Self { x: p[0], y: p[1] }).collect())
    }

    pub fn to_text(self) -> String {
        format!("Vector2( {}, {} )", number(self.x), number(self.y))
    }

    pub fn list_to_text(points: &[Self]) -> String {
        join("PoolVector2Array", points.iter().flat_map(|p| [number(p.x), number(p.y)]))
    }
}

pub fn parse_bytes(text: &str) -> Option<Vec<u8>> {
    list(text, "PoolByteArray", |s| s.parse().ok())
}

pub fn bytes_to_text(bytes: &[u8]) -> String {
    join("PoolByteArray", bytes.iter().map(u8::to_string))
}

pub fn parse_ints(text: &str) -> Option<Vec<i32>> {
    list(text, "PoolIntArray", |s| s.parse().ok())
}

pub fn ints_to_text(ints: &[i32]) -> String {
    join("PoolIntArray", ints.iter().map(i32::to_string))
}

fn join(name: &str, items: impl Iterator<Item = String>) -> String {
    format!("{name}( {} )", items.collect::<Vec<_>>().join(", "))
}

impl Color {
    pub const WHITE: Self = Self { a: 255, r: 255, g: 255, b: 255 };

    /// Eight digits are AARRGGBB, six digits are opaque.
    pub fn parse(text: &str) -> Option<Self> {
        let hex = text.strip_prefix('#').unwrap_or(text);
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let value = u32::from_str_radix(hex, 16).ok()?;
        let [a, r, g, b] = value.to_be_bytes();
        match hex.len() {
            8 => Some(Self { a, r, g, b }),
            6 => Some(Self { a: 255, r, g, b }),
            _ => None,
        }
    }

    pub fn to_text(self) -> String {
        format!("{:02x}{:02x}{:02x}{:02x}", self.a, self.r, self.g, self.b)
    }
}

/// Reads a hexadecimal id. `ffffffff` is -1.
pub fn parse_id(text: &str) -> Option<i32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(text, 16).ok().map(u32::cast_signed)
}

pub fn id_to_text(id: i32) -> String {
    format!("{id:x}")
}

/// Formats a number with six significant digits, as the original does.
pub fn number(value: f64) -> String {
    if value == 0.0 || !value.is_finite() {
        return if value.is_sign_negative() && value == 0.0 {
            "-0".into()
        } else {
            value.to_string()
        };
    }
    let scientific = format!("{value:.5e}");
    let (mantissa, exponent) = scientific.split_once('e').expect("always contains an exponent");
    let exponent: i32 = exponent.parse().expect("always a number");
    if (-4..6).contains(&exponent) {
        trim_zeros(&format!("{value:.*}", (5 - exponent) as usize)).to_string()
    } else {
        let sign = if exponent < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", trim_zeros(mantissa), exponent.abs())
    }
}

fn trim_zeros(text: &str) -> &str {
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn vectors() {
        assert_eq!(Vec2::parse("Vector2( 10368, -0.5 )"), Some(Vec2::new(10368.0, -0.5)));
        for bad in ["", "Vector2", "Vector2( 1 )", "Vector2( 1, nan )", "Vector3( 1, 2 )", "null"] {
            assert_eq!(Vec2::parse(bad), None, "{bad}");
        }
        assert_eq!(Vec2::parse_list("PoolVector2Array(  )"), Some(vec![]));
        assert_eq!(Vec2::parse_list("PoolVector2Array( 1, 2, 3 )"), None);
        let text = "PoolVector2Array( 0, 0, 640.25, -384 )";
        assert_eq!(Vec2::list_to_text(&Vec2::parse_list(text).unwrap()), text);
    }

    #[test]
    fn lists() {
        assert_eq!(parse_bytes("PoolByteArray( 0, 255 )"), Some(vec![0, 255]));
        assert_eq!(parse_bytes("PoolByteArray( 256 )"), None);
        assert_eq!(parse_ints("PoolIntArray( -1, 7 )"), Some(vec![-1, 7]));
    }

    #[test]
    fn colours_have_alpha_first() {
        let c = Color::parse("7f010203").unwrap();
        assert_eq!((c.a, c.r, c.g, c.b), (0x7f, 1, 2, 3));
        assert_eq!(Color::parse("010203").unwrap().to_text(), "ff010203");
        assert_eq!(Color::parse("+1020304"), None);
        assert_eq!(Color::parse("123"), None);
    }

    #[test]
    fn ids() {
        assert_eq!(parse_id("5c"), Some(92));
        assert_eq!(parse_id("ffffffff"), Some(-1));
        assert_eq!(id_to_text(-1), "ffffffff");
        assert_eq!(parse_id("-1"), None);
    }

    #[test]
    fn numbers_have_six_digits() {
        for (value, text) in [
            (0.480545, "0.480545"),
            (7573.333, "7573.33"),
            (20480.0, "20480"),
            (1_000_000.0, "1e+06"),
            (0.00001234, "1.234e-05"),
            (999_999.9, "1e+06"),
            (-0.0, "-0"),
        ] {
            assert_eq!(number(value), text);
        }
    }

    proptest! {
        #[test]
        fn arbitrary_text_never_panics(text in "(Vector2|PoolVector2Array|PoolByteArray|PoolIntArray)?[( ,.0-9a-fé)-]{0,40}") {
            let _ = (Vec2::parse(&text), Vec2::parse_list(&text), parse_bytes(&text));
            let _ = (parse_ints(&text), Color::parse(&text), parse_id(&text));
        }

        #[test]
        fn byte_lists_round_trip(bytes: Vec<u8>) {
            prop_assert_eq!(parse_bytes(&bytes_to_text(&bytes)), Some(bytes));
        }

        #[test]
        fn numbers_stay_close(value in -1e9f64..1e9) {
            let back: f64 = number(value).parse().unwrap();
            prop_assert!((back - value).abs() <= value.abs() * 1e-5);
        }
    }
}
