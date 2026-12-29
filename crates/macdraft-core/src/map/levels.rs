//! Creating, copying, deleting and ordering levels (REQ-046), as the original does: a new level
//! comes first, the others move down, and the level shown before stays the current one.
//!
//! Levels move as whole objects, so that everything in them stays as it is (DEC-003). The result
//! is a new map (DEC-055).

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::{MapError, MapFile};
use crate::edit::Counter;
use crate::json;
use crate::variant::{id_to_text, parse_id};

#[derive(Debug, thiserror::Error)]
pub enum LevelError {
    #[error("the map has no level {0}")]
    NoLevel(u32),
    #[error("the last level cannot be deleted")]
    LastLevel,
    #[error("the new order must name every level once")]
    Order,
    #[error("the levels cannot be read")]
    Unreadable,
    #[error("there are no more free element ids")]
    NoIds,
    #[error(transparent)]
    Map(#[from] MapError),
}

/// The map with a new level on top, as text, and the new index of the current level. The new level
/// has index 0. A copy takes everything of `copy_of`, with new ids.
pub fn with_new_level(
    map: &MapFile,
    label: &str,
    copy_of: Option<u32>,
) -> Result<(String, u32), LevelError> {
    let mut levels = levels(map)?;
    let mut world = Map::new();
    let mut level = match copy_of {
        Some(index) => {
            let level = levels.get(index as usize).ok_or(LevelError::NoLevel(index))?;
            copied(map, level, &mut world)?
        }
        None => super::new::level(map.world.width as usize, map.world.height as usize),
    };
    let label: String = label.trim().chars().take(crate::edit::MAX_LABEL).collect();
    if let Some(object) = level.as_object_mut() {
        object.insert("label".into(), label.into());
    }
    levels.insert(0, level);
    let current = current(map, levels.len() - 1).saturating_add(1);
    Ok((write(map, levels, current, world)?, current as u32))
}

/// The map without a level, and the new index of the current level. If the current level goes, the
/// one above it takes its place, or the next one if it was the first.
pub fn without_level(map: &MapFile, index: u32) -> Result<(String, u32), LevelError> {
    let mut levels = levels(map)?;
    let at = index as usize;
    if at >= levels.len() {
        return Err(LevelError::NoLevel(index));
    }
    if levels.len() == 1 {
        return Err(LevelError::LastLevel);
    }
    levels.remove(at);
    let current = current(map, levels.len() + 1);
    let current =
        if current > at || (current == at && current > 0) { current - 1 } else { current };
    Ok((write(map, levels, current, Map::new())?, current as u32))
}

/// The map with its levels in a new order, and the new index of the current level: `order` names
/// the present indices, the new first one first.
pub fn with_level_order(map: &MapFile, order: &[u32]) -> Result<(String, u32), LevelError> {
    let levels = levels(map)?;
    let mut sorted: Vec<u32> = order.to_vec();
    sorted.sort_unstable();
    if sorted != (0..levels.len() as u32).collect::<Vec<_>>() {
        return Err(LevelError::Order);
    }
    let current = current(map, levels.len()) as u32;
    let current = order.iter().position(|index| *index == current).unwrap_or(0);
    let moved = order.iter().map(|index| levels[*index as usize].clone()).collect();
    Ok((write(map, moved, current, Map::new())?, current as u32))
}

/// The level objects in the order of their indices.
fn levels(map: &MapFile) -> Result<Vec<Value>, LevelError> {
    let levels = map.document()["world"]["levels"].as_object().ok_or(LevelError::Unreadable)?;
    let mut numbered = BTreeMap::new();
    for (key, level) in levels {
        let index: u32 = key.parse().map_err(|_| LevelError::Unreadable)?;
        numbered.insert(index, level.clone());
    }
    // Indices without gaps, as the original writes them.
    if numbered.keys().copied().ne(0..numbered.len() as u32) {
        return Err(LevelError::Unreadable);
    }
    Ok(numbered.into_values().collect())
}

/// The current level, within `count` levels.
fn current(map: &MapFile, count: usize) -> usize {
    usize::try_from(map.header.current_level).ok().filter(|at| *at < count).unwrap_or(0)
}

fn write(
    map: &MapFile,
    levels: Vec<Value>,
    current: usize,
    world: Map<String, Value>,
) -> Result<String, LevelError> {
    let mut document = map.document().clone();
    let numbered: Map<String, Value> =
        levels.into_iter().enumerate().map(|(at, level)| (at.to_string(), level)).collect();
    document["world"]["levels"] = Value::Object(numbered);
    for (key, value) in world {
        document["world"][key] = value;
    }
    let state = document.pointer_mut("/header/editor_state").and_then(Value::as_object_mut);
    if let Some(state) = state {
        state.insert("current_level".into(), current.into());
    }
    let text = json::write(&document);
    // Whatever was written must be a map again.
    MapFile::from_bytes(text.as_bytes())?;
    Ok(text)
}

/// A copy of a level with new ids for its elements and groups; references to walls follow.
fn copied(
    map: &MapFile,
    level: &Value,
    world: &mut Map<String, Value>,
) -> Result<Value, LevelError> {
    let mut level = level.clone();
    let mut nodes = Counter::new(map, "next_node_id", "node_id");
    let mut prefabs = Counter::new(map, "next_prefab_id", "prefab_id");
    let mut walls = BTreeMap::new();
    let mut groups = BTreeMap::new();
    renumber(&mut level, &mut nodes, &mut prefabs, &mut walls, &mut groups)?;
    // Doors in walls, and floors with their walls.
    reconnect(&mut level, &walls);
    if let Some(ids) = level.pointer_mut("/shapes/walls").and_then(Value::as_array_mut) {
        for id in ids {
            let old = id.as_i64().and_then(|id| i32::try_from(id).ok());
            if let Some(new) = old.and_then(|old| walls.get(&old)) {
                *id = (*new).into();
            }
        }
    }
    for (key, counter) in [("next_node_id", nodes), ("next_prefab_id", prefabs)] {
        if let Some(next) = counter.finish() {
            world.insert(key.into(), next);
        }
    }
    Ok(level)
}

/// Gives every element a new `node_id` and every group a new `prefab_id`, and notes the old and
/// new ids.
fn renumber(
    value: &mut Value,
    nodes: &mut Counter,
    prefabs: &mut Counter,
    ids: &mut BTreeMap<i32, i32>,
    groups: &mut BTreeMap<String, Value>,
) -> Result<(), LevelError> {
    match value {
        Value::Array(list) => {
            for item in list {
                renumber(item, nodes, prefabs, ids, groups)?;
            }
        }
        Value::Object(object) => {
            if let Some(old) = object.get("node_id").and_then(Value::as_str).and_then(parse_id) {
                let new = nodes.next().ok_or(LevelError::NoIds)?;
                if let Some(id) = new.as_str().and_then(parse_id) {
                    ids.insert(old, id);
                }
                object.insert("node_id".into(), new);
            }
            if let Some(old) = object.get("prefab_id").and_then(Value::as_str).map(str::to_owned) {
                let new = match groups.get(&old) {
                    Some(new) => new.clone(),
                    None => {
                        let new = prefabs.next().ok_or(LevelError::NoIds)?;
                        groups.insert(old, new.clone());
                        new
                    }
                };
                object.insert("prefab_id".into(), new);
            }
            for (_, item) in object.iter_mut() {
                renumber(item, nodes, prefabs, ids, groups)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Points `wall_id`s at the new ids of their walls; free-standing doors keep `ffffffff`.
fn reconnect(value: &mut Value, walls: &BTreeMap<i32, i32>) {
    match value {
        Value::Array(list) => list.iter_mut().for_each(|item| reconnect(item, walls)),
        Value::Object(object) => {
            let old = object.get("wall_id").and_then(Value::as_str).and_then(parse_id);
            if let Some(new) = old.and_then(|old| walls.get(&old)) {
                object.insert("wall_id".into(), id_to_text(*new).into());
            }
            object.values_mut().for_each(|item| reconnect(item, walls));
        }
        _ => {}
    }
}
