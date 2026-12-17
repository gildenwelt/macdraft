//! Changes of a map and their opposites (REQ-018, DEC-030). An edit replaces single values of the
//! document, everything else stays as it is in the file.

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{PI, TAU};

use serde_json::{Map, Number, Value};

use crate::library::Library;
use crate::map::{Level, MapFile, Object, Placement};
use crate::replace::Replaced;
use crate::texture::{Source, TextureRef};
use crate::variant::{self, Color, Vec2};

/// Places of objects in the list of their level.
pub type Places = Vec<usize>;

/// Farther away nothing can be found again.
const MAX_POSITION: f64 = 900_000.0;
const SCALES: std::ops::RangeInclusive<f64> = 0.01..=100.0;

#[derive(Debug, Clone, PartialEq)]
enum Change {
    /// An object is replaced, inserted or, without a new value, removed.
    Object { level: u32, at: usize, before: Option<Value>, after: Option<Value> },
    /// Any other value, with its keys from the top.
    Value { path: Vec<String>, before: Option<Value>, after: Option<Value> },
}

/// Changes that belong together, in order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Edit {
    changes: Vec<Change>,
}

impl Edit {
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    /// The edit that takes this one back.
    pub fn opposite(&self) -> Self {
        let changes = self.changes.iter().rev().cloned().map(|change| match change {
            Change::Object { level, at, before, after } => {
                Change::Object { level, at, before: after, after: before }
            }
            Change::Value { path, before, after } => {
                Change::Value { path, before: after, after: before }
            }
        });
        Self { changes: changes.collect() }
    }

    /// Whether the typed view of everything but objects stays the same.
    pub fn is_for_objects(&self) -> bool {
        self.changes.iter().all(|change| match change {
            Change::Object { .. } => true,
            Change::Value { path, .. } => {
                matches!(&path[..], [world, key] if world == "world" && COUNTERS.contains(&key.as_str()))
            }
        })
    }

    pub(crate) fn levels(&self) -> BTreeSet<u32> {
        let levels = self.changes.iter().filter_map(|change| match change {
            Change::Object { level, .. } => Some(*level),
            Change::Value { .. } => None,
        });
        levels.collect()
    }

    /// Returns `false` if the document is not the one the edit was made for. It may then be changed
    /// in part.
    pub(crate) fn apply_to(&self, document: &mut Value) -> bool {
        self.changes.iter().all(|change| match change {
            Change::Object { level, at, before, after } => {
                let level = document["world"]["levels"].get_mut(level.to_string());
                let list = level.and_then(|level| level.get_mut("objects")?.as_array_mut());
                let Some(list) = list else { return false };
                if before.is_some() && list.get(*at) != before.as_ref() || *at > list.len() {
                    return false;
                }
                match (before, after) {
                    (Some(_), Some(after)) => list[*at] = after.clone(),
                    (Some(_), None) => _ = list.remove(*at),
                    (None, Some(after)) => list.insert(*at, after.clone()),
                    (None, None) => {}
                }
                true
            }
            Change::Value { path, before, after } => {
                let Some((last, parents)) = path.split_last() else { return false };
                let parent =
                    parents.iter().try_fold(&mut *document, |value, key| child(value, key));
                match parent {
                    Some(Value::Object(object)) => {
                        if object.get(last) != before.as_ref() {
                            return false;
                        }
                        match after {
                            Some(after) => _ = object.insert(last.clone(), after.clone()),
                            None => _ = object.shift_remove(last),
                        }
                        true
                    }
                    // Lists only grow and shrink at their end.
                    Some(Value::Array(list)) => {
                        let Ok(at) = last.parse::<usize>() else { return false };
                        if list.get(at) != before.as_ref() || at > list.len() {
                            return false;
                        }
                        match after {
                            Some(after) if at == list.len() => list.push(after.clone()),
                            Some(after) => list[at] = after.clone(),
                            None => list.truncate(at),
                        }
                        true
                    }
                    _ => false,
                }
            }
        })
    }
}

fn child<'a>(value: &'a mut Value, key: &str) -> Option<&'a mut Value> {
    match value {
        Value::Array(list) => list.get_mut(key.parse::<usize>().ok()?),
        _ => value.get_mut(key),
    }
}

/// Turns and scales around a centre, then shifts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    pub center: Vec2,
    pub shift: Vec2,
    pub angle: f64,
    pub factor: f64,
}

impl Motion {
    pub const NONE: Self = Self {
        center: Vec2 { x: 0.0, y: 0.0 },
        shift: Vec2 { x: 0.0, y: 0.0 },
        angle: 0.0,
        factor: 1.0,
    };

    pub fn shift(by: Vec2) -> Self {
        Self { shift: by, ..Self::NONE }
    }

    pub fn point(&self, point: Vec2) -> Vec2 {
        ((point - self.center) * self.factor).rotated(self.angle) + self.center + self.shift
    }

    /// Stays within sensible limits.
    pub fn placement(&self, placement: &Placement) -> Placement {
        let size = placement.scale.x.abs().max(placement.scale.y.abs());
        let factor = if size > 0.0 && self.factor.is_finite() {
            // Objects that are already beyond a limit may stay there.
            let (low, high) = (SCALES.start().min(size), SCALES.end().max(size));
            (size * self.factor.abs()).clamp(low, high) / size
        } else {
            1.0
        };
        let limit = |value: f64| value.clamp(-MAX_POSITION, MAX_POSITION);
        let position = self.point(placement.position);
        let is_finite = position.x.is_finite() && position.y.is_finite() && self.angle.is_finite();
        if !is_finite {
            return placement.clone();
        }
        Placement {
            position: Vec2::new(limit(position.x), limit(position.y)),
            rotation: if self.angle == 0.0 {
                placement.rotation
            } else {
                turn(placement.rotation + self.angle)
            },
            scale: placement.scale * factor,
        }
    }
}

/// The same angle between minus and plus half a turn.
fn turn(angle: f64) -> f64 {
    let angle = angle.rem_euclid(TAU);
    if angle > PI {
        angle - TAU
    } else {
        angle
    }
}

fn number(value: f64) -> Value {
    // The original writes no negative zero.
    let text = variant::number(value + 0.0);
    text.parse::<Number>().map_or(Value::Null, Value::Number)
}

fn vector(value: Vec2) -> Value {
    Value::String(Vec2::new(value.x + 0.0, value.y + 0.0).to_text())
}

/// Writes only what is different.
fn place(object: &mut Map<String, Value>, before: &Placement, after: &Placement) {
    let mut set = |key: &str, before: Value, after: Value| {
        if before != after {
            object.insert(key.to_owned(), after);
        }
    };
    set("position", vector(before.position), vector(after.position));
    set("rotation", number(before.rotation), number(after.rotation));
    set("scale", vector(before.scale), vector(after.scale));
}

/// An object that does not exist yet.
#[derive(Debug, Clone, PartialEq)]
pub struct NewObject {
    pub texture: TextureRef,
    pub placement: Placement,
    pub mirror: bool,
    pub layer: i32,
    pub shadow: bool,
    pub color: Option<Color>,
}

/// Builds edits for chosen objects of a level.
pub struct Editor<'a> {
    map: &'a MapFile,
    level: &'a Level,
    list: &'a [Value],
}

/// Order of objects within their layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Front,
    Back,
}

impl<'a> Editor<'a> {
    pub fn new(map: &'a MapFile, level: u32) -> Option<Self> {
        let list = map.document()["world"]["levels"].get(level.to_string())?;
        let list = list.get("objects")?.as_array()?;
        let level = map.world.levels.iter().find(|l| l.index == level)?;
        Some(Self { map, level, list })
    }

    /// Chosen objects that may be changed, in the order of the list.
    fn chosen(&self, places: &[usize]) -> impl Iterator<Item = (&'a Object, &'a Value)> + 'a {
        let places: BTreeSet<usize> = places.iter().copied().collect();
        let (level, list) = (self.level, self.list);
        let objects = level.objects.iter().filter(move |o| places.contains(&o.at));
        objects.filter(|o| !o.common.locked).filter_map(|o| Some((o, list.get(o.at)?)))
    }

    /// Changes the fields of every chosen object.
    fn each(&self, places: &[usize], change: impl Fn(&Object, &mut Map<String, Value>)) -> Edit {
        let mut changes = Vec::new();
        for (object, value) in self.chosen(places) {
            let mut after = value.clone();
            change(object, after.as_object_mut().expect("only objects can be read"));
            if after != *value {
                let (level, at) = (self.level.index, object.at);
                changes.push(Change::Object {
                    level,
                    at,
                    before: Some(value.clone()),
                    after: Some(after),
                });
            }
        }
        Edit { changes }
    }

    pub fn transform(&self, places: &[usize], motion: &Motion) -> Edit {
        self.each(places, |object, fields| {
            place(fields, &object.placement, &motion.placement(&object.placement));
        })
    }

    /// Mirrors left and right around a vertical line.
    pub fn mirror(&self, places: &[usize], line: f64) -> Edit {
        self.each(places, |object, fields| {
            let before = &object.placement;
            let mirror = !object.mirror;
            let width = before.scale.x.abs();
            let after = Placement {
                position: Vec2::new(2.0 * line - before.position.x, before.position.y),
                rotation: -before.rotation,
                // The sign says the same as `mirror`.
                scale: Vec2::new(if mirror { -width } else { width }, before.scale.y),
            };
            place(fields, before, &after);
            fields.insert("mirror".into(), mirror.into());
        })
    }

    pub fn set_layer(&self, places: &[usize], layer: i32) -> Edit {
        self.each(places, |object, fields| {
            if object.layer != layer {
                fields.insert("layer".into(), layer.into());
            }
        })
    }

    pub fn set_shadow(&self, places: &[usize], shadow: bool) -> Edit {
        self.each(places, |object, fields| {
            if object.shadow != shadow {
                fields.insert("shadow".into(), shadow.into());
            }
        })
    }

    pub fn set_color(&self, places: &[usize], color: Color) -> Edit {
        self.each(places, |object, fields| {
            if object.custom_color == Some(color) {
                return;
            }
            // Where the original has it.
            let end = fields.len();
            let at = fields.keys().position(|key| key == "custom_color" || key == "node_id");
            fields.shift_insert(at.unwrap_or(end), "custom_color".into(), color.to_text().into());
        })
    }

    /// Adds an object above all others on its layer, and its pack to the list of the map. Returns
    /// its place as well.
    pub fn insert(&self, library: &Library, object: &NewObject) -> (Edit, Places) {
        let mut ids = Counter::new(self.map, "next_node_id", "node_id");
        // Limits apply to new objects as well.
        let Placement { position, rotation, scale } = Motion::NONE.placement(&object.placement);
        let numbers = [position.x, position.y, rotation, scale.x, scale.y];
        let Some(id) = ids.next().filter(|_| numbers.iter().all(|n| n.is_finite())) else {
            return (Edit::default(), Vec::new());
        };
        let width = scale.x.abs() * if object.mirror { -1.0 } else { 1.0 };
        let mut fields = Map::new();
        let mut set = |key: &str, value: Value| _ = fields.insert(key.to_owned(), value);
        set("position", vector(position));
        set("rotation", number(rotation));
        set("scale", vector(Vec2::new(width, scale.y)));
        set("mirror", object.mirror.into());
        set("texture", object.texture.path().into());
        set("layer", object.layer.into());
        set("shadow", object.shadow.into());
        set("block_light", false.into());
        if let Some(color) = object.color {
            set("custom_color", color.to_text().into());
        }
        set("node_id", id);
        let (level, at) = (self.level.index, self.list.len());
        let after = Some(Value::Object(fields));
        let mut changes = vec![Change::Object { level, at, before: None, after }];
        changes.extend(ids.change());
        changes.extend(list_packs(self.map, library, [&object.texture]));
        (Edit { changes }, vec![at])
    }

    pub fn delete(&self, places: &[usize]) -> Edit {
        let mut changes: Vec<Change> = self
            .chosen(places)
            .map(|(object, value)| Change::Object {
                level: self.level.index,
                at: object.at,
                before: Some(value.clone()),
                after: None,
            })
            .collect();
        changes.reverse();
        Edit { changes }
    }

    /// Copies lie on top of everything on their layer. Returns their places as well.
    pub fn duplicate(&self, places: &[usize], shift: Vec2) -> (Edit, Places) {
        let mut ids = Counter::new(self.map, "next_node_id", "node_id");
        let mut groups = Counter::new(self.map, "next_prefab_id", "prefab_id");
        let mut copied_groups: BTreeMap<String, Value> = BTreeMap::new();
        let mut changes = Vec::new();
        for (object, value) in self.chosen(places) {
            let mut copy = value.clone();
            let fields = copy.as_object_mut().expect("only objects can be read");
            let moved = Motion::shift(shift).placement(&object.placement);
            place(fields, &object.placement, &moved);
            let Some(id) = ids.next() else { return (Edit::default(), Vec::new()) };
            fields.insert("node_id".into(), id);
            // Copies of a group form a group of their own.
            if let Some(group) = &object.common.prefab_id {
                if !copied_groups.contains_key(group) {
                    let Some(new) = groups.next() else { return (Edit::default(), Vec::new()) };
                    copied_groups.insert(group.clone(), new);
                }
                fields.insert("prefab_id".into(), copied_groups[group].clone());
            }
            let (level, at) = (self.level.index, self.list.len() + changes.len());
            changes.push(Change::Object { level, at, before: None, after: Some(copy) });
        }
        let places = (self.list.len()..self.list.len() + changes.len()).collect();
        if !changes.is_empty() {
            changes.extend(ids.change().into_iter().chain(groups.change()));
        }
        (Edit { changes }, places)
    }

    /// Moves objects above or below all others on their layer. Returns their new places as well.
    pub fn reorder(&self, places: &[usize], order: Order) -> (Edit, Places) {
        let chosen: Vec<(usize, &Value)> =
            self.chosen(places).map(|(object, value)| (object.at, value)).collect();
        let start = match order {
            Order::Front => self.list.len() - chosen.len(),
            Order::Back => 0,
        };
        let new: Places = (start..start + chosen.len()).collect();
        if chosen.iter().map(|(at, _)| *at).eq(new.iter().copied()) {
            return (Edit::default(), new);
        }
        let level = self.level.index;
        let remove = chosen.iter().rev().map(|(at, value)| Change::Object {
            level,
            at: *at,
            before: Some((*value).clone()),
            after: None,
        });
        let insert = chosen.iter().zip(&new).map(|((_, value), at)| Change::Object {
            level,
            at: *at,
            before: None,
            after: Some((*value).clone()),
        });
        (Edit { changes: remove.chain(insert).collect() }, new)
    }
}

const COUNTERS: &[&str] = &["next_node_id", "next_prefab_id"];

/// Hands out ids that are not used anywhere in the map.
struct Counter {
    key: &'static str,
    stored: Option<Value>,
    next: i64,
    is_used: bool,
}

impl Counter {
    fn new(map: &MapFile, key: &'static str, field: &str) -> Self {
        let stored = map.document()["world"].get(key).cloned();
        let number = |value: &Value| variant::parse_id(value.as_str()?).map(i64::from);
        let mut highest = -1;
        let mut open = vec![&map.document()["world"]["levels"]];
        while let Some(value) = open.pop() {
            match value {
                Value::Array(list) => open.extend(list),
                Value::Object(object) => {
                    highest = highest.max(object.get(field).and_then(number).unwrap_or(-1));
                    open.extend(object.values());
                }
                _ => {}
            }
        }
        let next = stored.as_ref().and_then(number).unwrap_or(0).max(highest + 1);
        Self { key, stored, next, is_used: false }
    }

    fn next(&mut self) -> Option<Value> {
        let id = i32::try_from(self.next).ok()?;
        self.next += 1;
        self.is_used = true;
        Some(variant::id_to_text(id).into())
    }

    fn change(self) -> Option<Change> {
        let after = variant::id_to_text(i32::try_from(self.next).ok()?).into();
        let path = vec!["world".into(), self.key.into()];
        self.is_used.then_some(Change::Value { path, before: self.stored, after: Some(after) })
    }
}

/// Writes replaced textures into the map and lists their packs in it (REQ-017).
pub fn write_replacements(map: &MapFile, library: &Library, replaced: &[Replaced]) -> Edit {
    let mut changes = Vec::new();
    let Some(levels) = map.document()["world"]["levels"].as_object() else {
        return Edit::default();
    };
    for (key, level) in levels {
        let path = vec!["world".to_owned(), "levels".to_owned(), key.clone()];
        find_textures(level, path, replaced, &mut changes);
    }
    if changes.is_empty() {
        return Edit::default();
    }
    changes.extend(list_packs(map, library, replaced.iter().map(|r| &r.chosen)));
    Edit { changes }
}

/// Adds the packs of textures to the list of the map, as far as they are not there yet.
fn list_packs<'a>(
    map: &MapFile,
    library: &Library,
    textures: impl IntoIterator<Item = &'a TextureRef>,
) -> Vec<Change> {
    let mut changes = Vec::new();
    let listed: BTreeSet<&str> = map.header.packs.iter().map(|pack| pack.id.as_str()).collect();
    let new: BTreeSet<&str> = textures
        .into_iter()
        .filter_map(|texture| match texture.source() {
            Source::Pack(id) if !listed.contains(id) => Some(id),
            _ => None,
        })
        .collect();
    let path = |keys: &[&str]| keys.iter().map(|key| (*key).to_owned()).collect();
    let manifest = map.document()["header"].get("asset_manifest");
    let known = manifest.and_then(Value::as_array).map(Vec::len);
    if known.is_none() && !new.is_empty() {
        changes.push(Change::Value {
            path: path(&["header", "asset_manifest"]),
            before: manifest.cloned(),
            after: Some(Value::Array(Vec::new())),
        });
    }
    let entries = new.iter().filter_map(|id| library.pack(id)?.manifest_entry());
    for (number, entry) in entries.enumerate() {
        let at = (known.unwrap_or(0) + number).to_string();
        changes.push(Change::Value {
            path: path(&["header", "asset_manifest", &at]),
            before: None,
            after: Some(entry),
        });
    }
    changes
}

/// Every place in a level that names one of the textures.
fn find_textures(value: &Value, path: Vec<String>, replaced: &[Replaced], out: &mut Vec<Change>) {
    let with = |key: &str| {
        let mut path = path.clone();
        path.push(key.to_owned());
        path
    };
    match value {
        Value::Array(list) => {
            for (at, item) in list.iter().enumerate() {
                find_textures(item, with(&at.to_string()), replaced, out);
            }
        }
        Value::Object(object) => {
            let (parent, above) = (path.last(), path.iter().rev().nth(1));
            let is_lookup = parent.is_some_and(|key| key == "lookup");
            let is_wall = above.is_some_and(|key| key == "walls");
            for (key, item) in object {
                let Value::String(text) = item else {
                    find_textures(item, with(key), replaced, out);
                    continue;
                };
                if key != "texture" && !key.starts_with("texture_") && !is_lookup {
                    continue;
                }
                // Without a texture only walls show something.
                let found = replaced
                    .iter()
                    .find(|r| r.missing.path() == text && (is_wall || !r.missing.is_null()));
                if let Some(found) = found {
                    out.push(Change::Value {
                        path: with(key),
                        before: Some(item.clone()),
                        after: Some(found.chosen.path().into()),
                    });
                }
            }
        }
        _ => {}
    }
}
