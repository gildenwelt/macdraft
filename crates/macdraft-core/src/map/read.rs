//! Reading typed values out of JSON objects. Problems are collected with their location and
//! never stop the rest of the map from loading.

use std::cell::RefCell;
use std::collections::HashSet;

use serde::Serialize;
use serde_json::{Map, Value};

use crate::texture::TextureRef;
use crate::variant::{self, Color, Vec2};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Issue {
    /// Location in the file, for example `world/levels/0/walls/3/points`.
    pub path: String,
    #[serde(flatten)]
    pub kind: IssueKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IssueKind {
    MissingField,
    InvalidValue { expected: &'static str },
    UnknownField,
    WrongSize { expected: u64, found: u64 },
    DuplicateId { id: i32 },
    OlderFormat { found: i32 },
}

impl std::fmt::Display for Issue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: ", self.path)?;
        match &self.kind {
            IssueKind::MissingField => write!(f, "field is missing"),
            IssueKind::InvalidValue { expected } => write!(f, "expected {expected}"),
            IssueKind::UnknownField => write!(f, "unknown field"),
            IssueKind::WrongSize { expected, found } => {
                write!(f, "expected {expected} values, found {found}")
            }
            IssueKind::DuplicateId { id } => write!(f, "id {id:x} is used more than once"),
            IssueKind::OlderFormat { found } => write!(f, "older map format {found}"),
        }
    }
}

pub(super) type Issues = RefCell<Vec<Issue>>;

pub(super) trait FromJson: Sized {
    const EXPECTED: &'static str;
    fn from_json(value: &Value) -> Option<Self>;
}

macro_rules! from_json {
    ($type:ty, $expected:literal, $read:expr) => {
        impl FromJson for $type {
            const EXPECTED: &'static str = $expected;
            fn from_json(value: &Value) -> Option<Self> {
                let read: fn(&Value) -> Option<Self> = $read;
                read(value)
            }
        }
    };
}

/// Hexadecimal id.
#[derive(Debug, Clone, Copy)]
pub(super) struct Id(pub i32);
/// Text list of bytes.
pub(super) struct Bytes(pub Vec<u8>);

from_json!(bool, "true or false", Value::as_bool);
from_json!(f64, "a number", |v| v.as_f64().filter(|n| n.is_finite()));
from_json!(i32, "an integer", |v| {
    let n = v.as_f64()?;
    (n.fract() == 0.0 && n >= f64::from(i32::MIN) && n <= f64::from(i32::MAX)).then_some(n as i32)
});
from_json!(String, "text", |v| v.as_str().map(str::to_owned));
from_json!(TextureRef, "a texture path", |v| v.as_str().map(TextureRef::new));
from_json!(Color, "a colour", |v| Color::parse(v.as_str()?));
from_json!(Vec<Color>, "a list of colours", |v| {
    v.as_array()?.iter().map(Color::from_json).collect()
});
from_json!(Vec2, "a vector", |v| Vec2::parse(v.as_str()?));
from_json!(Vec<Vec2>, "a list of vectors", |v| Vec2::parse_list(v.as_str()?));
from_json!(Vec<i32>, "a list of integers", |v| match v {
    Value::String(text) => variant::parse_ints(text),
    _ => v.as_array()?.iter().map(i32::from_json).collect(),
});
from_json!(Bytes, "a list of bytes", |v| variant::parse_bytes(v.as_str()?).map(Bytes));
from_json!(Id, "a hexadecimal id", |v| variant::parse_id(v.as_str()?).map(Id));

/// One JSON object while it is being read. Fields that nobody asked for are reported by
/// [`Reader::finish`].
pub(super) struct Reader<'a> {
    object: &'a Map<String, Value>,
    path: String,
    /// Position in the list that contains the object.
    pub index: usize,
    seen: RefCell<HashSet<&'a str>>,
    issues: &'a Issues,
}

impl<'a> Reader<'a> {
    pub fn new(value: &'a Value, path: String, issues: &'a Issues) -> Option<Self> {
        match value.as_object() {
            Some(object) => Some(Self { object, path, index: 0, seen: RefCell::default(), issues }),
            None => {
                issues
                    .borrow_mut()
                    .push(Issue { path, kind: IssueKind::InvalidValue { expected: "an object" } });
                None
            }
        }
    }

    pub fn issue(&self, key: &str, kind: IssueKind) {
        let path = if key.is_empty() { self.path.clone() } else { self.at(key) };
        self.issues.borrow_mut().push(Issue { path, kind });
    }

    fn at(&self, key: &str) -> String {
        if self.path.is_empty() {
            key.to_owned()
        } else {
            format!("{}/{key}", self.path)
        }
    }

    /// The raw value. Null counts as absent.
    pub fn raw(&self, key: &str) -> Option<&'a Value> {
        let (key, value) = self.object.get_key_value(key)?;
        self.seen.borrow_mut().insert(key);
        (!value.is_null()).then_some(value)
    }

    pub fn keys(&self) -> impl Iterator<Item = &'a str> {
        self.object.keys().map(String::as_str)
    }

    /// Fields that are known but not needed.
    pub fn known(&self, keys: &[&str]) {
        for key in keys {
            self.raw(key);
        }
    }

    pub fn opt<T: FromJson>(&self, key: &str) -> Option<T> {
        let value = self.raw(key)?;
        let read = T::from_json(value);
        if read.is_none() {
            self.issue(key, IssueKind::InvalidValue { expected: T::EXPECTED });
        }
        read
    }

    pub fn req<T: FromJson>(&self, key: &str) -> Option<T> {
        if self.raw(key).is_none() {
            self.issue(key, IssueKind::MissingField);
            return None;
        }
        self.opt(key)
    }

    pub fn or<T: FromJson>(&self, key: &str, default: T) -> T {
        self.opt(key).unwrap_or(default)
    }

    pub fn child<T>(&self, key: &str, read: impl FnOnce(&Reader<'a>) -> Option<T>) -> Option<T> {
        let child = Reader::new(self.raw(key)?, self.at(key), self.issues)?;
        child.finish(read(&child))
    }

    /// Reads a list of objects. Unreadable entries are reported and left out.
    pub fn list<T>(&self, key: &str, read: impl Fn(&Reader<'a>) -> Option<T>) -> Vec<T> {
        let Some(value) = self.raw(key) else { return Vec::new() };
        let Some(items) = value.as_array() else {
            self.issue(key, IssueKind::InvalidValue { expected: "a list" });
            return Vec::new();
        };
        let base = self.at(key);
        items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                let mut child = Reader::new(item, format!("{base}/{i}"), self.issues)?;
                child.index = i;
                child.finish(read(&child))
            })
            .collect()
    }

    /// Reports unknown fields. An element that could not be read was abandoned early, so its
    /// remaining fields say nothing.
    fn finish<T>(&self, result: Option<T>) -> Option<T> {
        if result.is_some() {
            let seen = self.seen.borrow();
            for key in self.object.keys().filter(|key| !seen.contains(key.as_str())) {
                self.issue(key, IssueKind::UnknownField);
            }
        }
        result
    }
}

/// Reads the top object and reports its unknown fields.
pub(super) fn root<'a, T>(
    value: &'a Value,
    issues: &'a Issues,
    read: impl FnOnce(&Reader<'a>) -> Option<T>,
) -> Option<T> {
    let reader = Reader::new(value, String::new(), issues)?;
    reader.finish(read(&reader))
}
