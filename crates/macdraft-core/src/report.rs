//! What a map contains, needs and lacks (REQ-003, REQ-011).

use std::collections::BTreeMap;

use serde::Serialize;

use crate::library::{Library, Missing};
use crate::map::{Issue, Level, MapFile};
use crate::texture::{Source, TextureRef};
use crate::variant::Vec2;

/// One place where a map needs a texture.
#[derive(Debug, Clone, PartialEq)]
pub struct TextureUse {
    pub texture: TextureRef,
    pub level: u32,
    pub element: &'static str,
    /// Nothing for elements that cover an area, such as terrain.
    pub position: Option<Vec2>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MapReport {
    pub creation_build: Option<String>,
    pub format: i32,
    pub width: u32,
    pub height: u32,
    pub levels: Vec<LevelReport>,
    pub packs: Vec<UsedPack>,
    /// Nothing if no library was given.
    pub missing: Option<Vec<MissingGroup>>,
    pub issues: Vec<Issue>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LevelReport {
    pub index: u32,
    pub label: String,
    /// Only kinds that occur.
    pub elements: BTreeMap<&'static str, usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UsedPack {
    pub id: String,
    pub name: String,
    /// Version the map was made with.
    pub version: String,
    /// Version in the library.
    pub available_version: Option<String>,
    pub uses: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MissingGroup {
    #[serde(flatten)]
    pub origin: Origin,
    pub textures: Vec<MissingTexture>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(tag = "origin", rename_all = "snake_case")]
pub enum Origin {
    MissingPack { id: String, name: String, version: String },
    IncompletePack { id: String, name: String, version: String },
    BuiltIn,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MissingTexture {
    pub path: TextureRef,
    pub uses: usize,
    pub places: Vec<Place>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Place {
    pub level: u32,
    pub element: &'static str,
    pub position: Option<Vec2>,
}

/// All textures that are visible on the map, including required companion files. Textures that
/// are only listed but not used are left out.
pub fn texture_uses(map: &MapFile) -> Vec<TextureUse> {
    map.world.levels.iter().flat_map(level_uses).collect()
}

fn level_uses(level: &Level) -> Vec<TextureUse> {
    let mut uses = Vec::new();
    let mut add = |element, texture: Option<TextureRef>, position| {
        // An empty path means "no texture", for example a portal that is only an opening.
        if let Some(texture) = texture.filter(|t| !t.path().is_empty()) {
            uses.push(TextureUse { texture, level: level.index, element, position });
        }
    };
    if let Some(terrain) = level.terrain.as_ref().filter(|t| t.enabled) {
        for slot in terrain.slots.iter().filter(|slot| slot.used) {
            add("terrain", slot.texture.clone(), None);
        }
    }
    if let Some(cave) = level.cave.as_ref().filter(|c| !c.bitmap.is_empty()) {
        add("cave", cave.texture.clone(), None);
        add("cave", cave.texture.as_ref().and_then(TextureRef::cave_wall), None);
    }
    for (number, texture) in &level.tiles.lookup {
        if level.tiles.cells.contains(number) {
            add("floor", Some(texture.clone()), None);
        }
    }
    for pattern in &level.patterns {
        add("pattern", pattern.texture.clone(), Some(pattern.position));
    }
    for material in level.materials.iter().filter(|m| !m.bitmap.is_empty()) {
        add("material", material.texture.clone(), None);
        add("material", material.texture.as_ref().and_then(TextureRef::material_border), None);
    }
    for path in &level.paths {
        add("path", path.texture.clone(), Some(path.placement.position));
    }
    for object in &level.objects {
        add("object", object.texture.clone(), Some(object.placement.position));
    }
    for wall in &level.walls {
        add("wall", wall.texture.clone(), wall.points.first().copied());
    }
    for portal in level.walls.iter().flat_map(|w| &w.portals).chain(&level.portals) {
        add("portal", portal.texture.clone(), Some(portal.placement.position));
    }
    for roof in &level.roofs.roofs {
        let position = Some(roof.placement.position);
        add("roof", roof.texture.clone(), position);
        for part in ["edge", "ridge", "hip"] {
            add("roof", roof.texture.as_ref().and_then(|t| t.roof_part(part)), position);
        }
    }
    for light in &level.lights {
        add("light", light.texture.clone(), Some(light.position));
    }
    uses
}

/// Describes a map. Missing textures are only known if a library is given.
pub fn describe(map: &MapFile, library: Option<&Library>) -> MapReport {
    let uses = texture_uses(map);
    MapReport {
        creation_build: map.header.creation_build.clone(),
        format: map.world.format,
        width: map.world.width,
        height: map.world.height,
        levels: map.world.levels.iter().map(describe_level).collect(),
        packs: used_packs(map, library, &uses),
        missing: library.map(|library| missing(map, library, &uses)),
        issues: map.issues.clone(),
    }
}

fn describe_level(level: &Level) -> LevelReport {
    let portals = level.walls.iter().map(|w| w.portals.len()).sum::<usize>() + level.portals.len();
    let counts = [
        ("terrain", usize::from(level.terrain.as_ref().is_some_and(|t| t.enabled))),
        ("caves", usize::from(level.cave.as_ref().is_some_and(|c| !c.bitmap.is_empty()))),
        ("floor_shapes", level.shapes.polygons.len()),
        ("water", level.water.count()),
        ("patterns", level.patterns.len()),
        ("materials", level.materials.iter().filter(|m| !m.bitmap.is_empty()).count()),
        ("paths", level.paths.len()),
        ("objects", level.objects.len()),
        ("walls", level.walls.len()),
        ("portals", portals),
        ("roofs", level.roofs.roofs.len()),
        ("lights", level.lights.len()),
        ("texts", level.texts.len()),
    ];
    LevelReport {
        index: level.index,
        label: level.label.clone(),
        elements: counts.into_iter().filter(|(_, count)| *count > 0).collect(),
    }
}

/// Name and version as noted in the map.
fn noted(map: &MapFile, id: &str) -> (String, String) {
    let entry = map.header.packs.iter().find(|pack| pack.id == id);
    entry.map_or_else(Default::default, |pack| (pack.name.clone(), pack.version.clone()))
}

fn used_packs(map: &MapFile, library: Option<&Library>, uses: &[TextureUse]) -> Vec<UsedPack> {
    let mut counts = BTreeMap::new();
    for usage in uses {
        if let Source::Pack(id) = usage.texture.source() {
            *counts.entry(id).or_insert(0) += 1;
        }
    }
    let describe = |(id, uses): (&str, usize)| {
        let (name, version) = noted(map, id);
        let available_version =
            library.and_then(|l| l.pack(id)).map(|pack| pack.description.version.clone());
        UsedPack { id: id.to_owned(), name, version, available_version, uses }
    };
    counts.into_iter().map(describe).collect()
}

fn missing(map: &MapFile, library: &Library, uses: &[TextureUse]) -> Vec<MissingGroup> {
    let mut groups: BTreeMap<Origin, BTreeMap<&TextureRef, Vec<Place>>> = BTreeMap::new();
    for usage in uses {
        let source = usage.texture.source();
        if matches!(source, Source::Embedded(name) if map.world.embedded.contains_key(name)) {
            continue;
        }
        let Err(reason) = library.resolve(&usage.texture) else { continue };
        let origin = match (reason, source) {
            (Missing::Pack | Missing::File, Source::Pack(id)) => {
                let ((name, version), id) = (noted(map, id), id.to_owned());
                if reason == Missing::Pack {
                    Origin::MissingPack { id, name, version }
                } else {
                    Origin::IncompletePack { id, name, version }
                }
            }
            (Missing::BuiltIn, _) => Origin::BuiltIn,
            _ => Origin::Unknown,
        };
        let place = Place { level: usage.level, element: usage.element, position: usage.position };
        groups.entry(origin).or_default().entry(&usage.texture).or_default().push(place);
    }
    let texture = |(path, places): (&TextureRef, Vec<Place>)| MissingTexture {
        path: path.clone(),
        uses: places.len(),
        places,
    };
    let group = |(origin, textures): (Origin, BTreeMap<_, _>)| MissingGroup {
        origin,
        textures: textures.into_iter().map(texture).collect(),
    };
    groups.into_iter().map(group).collect()
}
