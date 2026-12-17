//! Other textures in place of missing ones (REQ-017). The map itself does not change (DEC-027).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use crate::library::Library;
use crate::map::{Level, MapFile};
use crate::pack::Category;
use crate::report::{self, Place};
use crate::texture::TextureRef;

/// Missing textures and what is drawn instead.
pub type Replacements = BTreeMap<TextureRef, TextureRef>;

/// A missing texture that is replaced at the moment.
#[derive(Debug, Clone, PartialEq)]
pub struct Replaced {
    pub missing: TextureRef,
    pub chosen: TextureRef,
    pub places: Vec<Place>,
}

/// The replacements that have an effect: the map uses the texture, it is missing, and the chosen
/// one is there.
pub fn replaced(map: &MapFile, library: &Library, replacements: &Replacements) -> Vec<Replaced> {
    if replacements.is_empty() {
        return Vec::new();
    }
    let mut places: BTreeMap<&TextureRef, Vec<Place>> = BTreeMap::new();
    let uses = report::texture_uses(map);
    for usage in uses.iter().filter(|usage| usage.is_main) {
        if replacements.contains_key(&usage.texture) {
            let (level, element) = (usage.level, usage.element);
            let place = Place { level, element, position: usage.position };
            places.entry(&usage.texture).or_default().push(place);
        }
    }
    let found = places.into_iter().filter_map(|(missing, places)| {
        let chosen = &replacements[missing];
        let is_active =
            report::is_missing(map, library, missing) && !report::is_missing(map, library, chosen);
        is_active.then(|| Replaced { missing: missing.clone(), chosen: chosen.clone(), places })
    });
    found.collect()
}

/// The map as it is drawn. Its document stays that of the file.
pub fn apply(map: &Arc<MapFile>, replaced: &[Replaced]) -> Arc<MapFile> {
    if replaced.is_empty() {
        return map.clone();
    }
    let chosen: BTreeMap<&TextureRef, &TextureRef> =
        replaced.iter().map(|r| (&r.missing, &r.chosen)).collect();
    let mut map = MapFile::clone(map);
    for level in &mut map.world.levels {
        change_textures(level, |element, texture| {
            // Without a texture only walls show something.
            if texture.is_null() && element != "wall" {
                return;
            }
            if let Some(chosen) = chosen.get(texture) {
                *texture = (*chosen).clone();
            }
        });
    }
    Arc::new(map)
}

/// Textures named by the map itself, not those that belong to them.
fn change_textures(level: &mut Level, mut change: impl FnMut(&'static str, &mut TextureRef)) {
    let mut each = |element, texture: &mut Option<TextureRef>| {
        if let Some(texture) = texture {
            change(element, texture);
        }
    };
    if let Some(terrain) = &mut level.terrain {
        terrain.slots.iter_mut().for_each(|slot| each("terrain", &mut slot.texture));
    }
    if let Some(cave) = &mut level.cave {
        each("cave", &mut cave.texture);
    }
    level.patterns.iter_mut().for_each(|e| each("pattern", &mut e.texture));
    level.materials.iter_mut().for_each(|e| each("material", &mut e.texture));
    level.paths.iter_mut().for_each(|e| each("path", &mut e.texture));
    level.objects.iter_mut().for_each(|e| each("object", &mut e.texture));
    for wall in &mut level.walls {
        each("wall", &mut wall.texture);
        wall.portals.iter_mut().for_each(|e| each("portal", &mut e.texture));
    }
    level.portals.iter_mut().for_each(|e| each("portal", &mut e.texture));
    level.roofs.roofs.iter_mut().for_each(|e| each("roof", &mut e.texture));
    level.lights.iter_mut().for_each(|e| each("light", &mut e.texture));
    level.tiles.lookup.values_mut().for_each(|texture| change("floor", texture));
}

/// Kinds of textures that fit where the map uses one.
pub fn fitting(map: &MapFile, texture: &TextureRef) -> BTreeSet<Category> {
    let uses = report::texture_uses(map);
    let uses = uses.iter().filter(|usage| usage.is_main && usage.texture == *texture);
    let mut kinds: BTreeSet<Category> = uses
        .flat_map(|usage| match usage.element {
            "terrain" => [Category::Terrain].as_slice(),
            "cave" => &[Category::Caves],
            "floor" => {
                &[Category::SimpleTilesets, Category::SmartTilesets, Category::DoubleSmartTilesets]
            }
            "pattern" => &[Category::Patterns, Category::ColorablePatterns],
            "material" => &[Category::Materials],
            "path" => &[Category::Paths],
            "object" => &[Category::Objects],
            "wall" => &[Category::Walls],
            "portal" => &[Category::Portals],
            "roof" => &[Category::Roofs],
            "light" => &[Category::Lights],
            _ => &[],
        })
        .copied()
        .collect();
    // Maps may use a texture for something else than its folder says.
    kinds.extend(texture.inner().and_then(Category::of).filter(|_| !kinds.is_empty()));
    kinds
}

#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub texture: TextureRef,
    /// Name of its pack.
    pub pack: Arc<str>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Choices {
    /// The most similar ones first.
    pub textures: Vec<Choice>,
    /// Ids and names of all packs with textures of these kinds, by name.
    pub packs: Vec<(String, String)>,
}

/// Textures of the given kinds whose path or pack contains every word of the search.
pub fn choices(
    library: &Library,
    kinds: &BTreeSet<Category>,
    missing: &TextureRef,
    search: &str,
    pack: Option<&str>,
) -> Choices {
    let search = search.to_lowercase();
    let search: Vec<&str> = search.split_whitespace().collect();
    let missing_name = file_name(missing.path());
    let words = words(&missing_name);
    let mut packs = BTreeMap::new();
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for pack_file in library.packs() {
        let (id, name) = (pack_file.id(), pack_file.description.name.as_str());
        let shared_name: Arc<str> = name.into();
        let lower_name = name.to_lowercase();
        let is_wanted = pack.is_none_or(|wanted| wanted == id);
        for (_, texture) in pack_file.textures().filter(|(kind, _)| kinds.contains(kind)) {
            packs.entry(id).or_insert(name);
            if !is_wanted {
                break;
            }
            let path = texture.inner().unwrap_or_default().to_lowercase();
            if !search.iter().all(|word| path.contains(word) || lower_name.contains(word)) {
                continue;
            }
            // Several versions of a pack have the same textures.
            if !seen.insert(texture.clone()) {
                continue;
            }
            let file = file_name(&path);
            let similar = words.iter().filter(|word| file.contains(*word)).count();
            let rank = (Reverse(file == missing_name), Reverse(similar));
            found.push((rank, Choice { texture, pack: shared_name.clone() }));
        }
    }
    found.sort_by(|(a, x), (b, y)| (a, &x.pack, &x.texture).cmp(&(b, &y.pack, &y.texture)));
    let mut packs: Vec<(String, String)> =
        packs.into_iter().map(|(id, name)| (id.to_owned(), name.to_owned())).collect();
    packs.sort_by_key(|(_, name)| name.to_lowercase());
    Choices { textures: found.into_iter().map(|(_, choice)| choice).collect(), packs }
}

/// Without folder and extension, in lower case.
fn file_name(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or_default();
    file.rsplit_once('.').map_or(file, |(stem, _)| stem).to_lowercase()
}

/// The words of a name that say something about the picture.
fn words(name: &str) -> Vec<&str> {
    const KINDS: &[&str] = &[
        "terrain", "tileset", "tiles", "tile", "wall", "walls", "path", "paths", "pattern",
        "light", "floor", "texture", "the", "and",
    ];
    let parts = name.split(|c: char| !c.is_alphabetic());
    parts.filter(|part| part.chars().count() > 2 && !KINDS.contains(part)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_telling_words_count() {
        assert_eq!(words(&file_name("res://textures/terrain/Terrain_Dirt_02.png")), ["dirt"]);
        assert_eq!(words("tileset_wood_vertical"), ["wood", "vertical"]);
    }
}
