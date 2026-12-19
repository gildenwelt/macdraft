//! Finds objects, paths, walls and lights in the packs (REQ-020, REQ-023, REQ-027).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use crate::edit::LIGHT_SHAPES;
use crate::library::Library;
use crate::pack::{Category, Pack};
use crate::replace::{Choice, Choices};
use crate::texture::{Source, TextureRef};

/// What the shapes of lights that macDraft draws itself show as their pack.
pub const BUILT_IN: &str = "Built in";

/// What the user is looking for. Everything has to apply.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Query {
    /// Words from the path or from the name of the pack.
    pub search: String,
    pub pack: Option<String>,
    pub tag: Option<String>,
    /// Only these, in this order.
    pub only: Option<Vec<TextureRef>>,
}

/// The words of a search, in lower case.
pub(crate) struct Words(Vec<String>);

impl Words {
    pub fn new(search: &str) -> Self {
        Self(search.to_lowercase().split_whitespace().map(str::to_owned).collect())
    }

    /// `pack` is the name of the pack in lower case.
    pub fn fit(&self, texture: &TextureRef, pack: &str) -> bool {
        if self.0.is_empty() {
            return true;
        }
        let path = texture.inner().unwrap_or_default().to_lowercase();
        self.0.iter().all(|word| path.contains(word) || pack.contains(word))
    }
}

/// Textures that were found already. Only packs with the same id can have the same textures.
#[derive(Default)]
pub(crate) struct Known<'a> {
    ids: HashSet<&'a str>,
    shared: HashSet<TextureRef>,
}

impl<'a> Known<'a> {
    pub fn new(library: &'a Library) -> Self {
        let ids = library.conflicts().filter_map(|group| Some(group.first()?.id())).collect();
        Self { ids, shared: HashSet::new() }
    }

    pub fn is_new(&mut self, pack: &Pack, texture: &TextureRef) -> bool {
        !self.ids.contains(pack.id()) || self.shared.insert(texture.clone())
    }
}

/// Textures of one kind by the name of their pack and by path, or in the order of the given list.
pub fn textures(library: &Library, kind: Category, query: &Query) -> Choices {
    let words = Words::new(&query.search);
    let mut packs: Vec<(String, &Pack)> =
        library.packs().iter().map(|p| (p.description.name.to_lowercase(), &**p)).collect();
    packs.sort_by(|(a, x), (b, y)| (a, x.id()).cmp(&(b, y.id())));
    let mut ids = HashSet::new();
    let fitting = packs.iter().filter(|(_, pack)| has(pack, kind) && ids.insert(pack.id()));
    let names =
        fitting.map(|(_, pack)| (pack.id().to_owned(), pack.description.name.clone())).collect();
    let is_wanted = |pack: &Pack| query.pack.as_deref().is_none_or(|id| id == pack.id());
    let mut choices = Choices { packs: names, ..Choices::default() };
    // The shapes of lights need no pack, and come first.
    let built_in = |texture: &TextureRef| {
        let is_shape = kind == Category::Lights && LIGHT_SHAPES.contains(&texture.path());
        let fits = query.pack.is_none() && query.tag.is_none();
        (is_shape && fits && words.fit(texture, &BUILT_IN.to_lowercase()))
            .then(|| Choice { texture: texture.clone(), pack: BUILT_IN.into() })
    };

    if let Some(only) = &query.only {
        let of_kind = |t: &&TextureRef| t.inner().and_then(Category::of) == Some(kind);
        for texture in only.iter().filter(of_kind) {
            if matches!(texture.source(), Source::BuiltIn) {
                choices.textures.extend(built_in(texture));
                continue;
            }
            let Ok(pack) = library.resolve(texture, None) else {
                choices.unavailable += 1;
                continue;
            };
            let name = &pack.description.name;
            let has_tag = query.tag.as_ref().is_none_or(|tag| {
                pack.tags.get(tag).is_some_and(|files| files.iter().any(|f| f == texture.path()))
            });
            if is_wanted(pack) && has_tag && words.fit(texture, &name.to_lowercase()) {
                let choice = Choice { texture: texture.clone(), pack: name.as_str().into() };
                choices.textures.push(choice);
            }
        }
        return choices;
    }

    let shapes = LIGHT_SHAPES.map(TextureRef::new);
    choices.textures.extend(shapes.iter().filter_map(built_in));
    let mut known = Known::new(library);
    for (lower_name, pack) in packs.iter().filter(|(_, pack)| is_wanted(pack)) {
        let name: Arc<str> = pack.description.name.as_str().into();
        let mut add = |texture: TextureRef| {
            if words.fit(&texture, lower_name) && known.is_new(pack, &texture) {
                choices.textures.push(Choice { texture, pack: name.clone() });
            }
        };
        match &query.tag {
            Some(tag) => {
                let files: BTreeSet<&String> = pack.tags.get(tag).into_iter().flatten().collect();
                files.into_iter().filter_map(|file| tagged(pack, file, kind)).for_each(&mut add);
            }
            None => {
                let textures = pack.textures().filter(|(known, _)| *known == kind);
                // Ends belong to their wall and are no walls themselves.
                let textures =
                    textures.filter(|(_, t)| kind != Category::Walls || !t.is_wall_end());
                textures.for_each(|(_, texture)| add(texture));
            }
        }
    }
    choices
}

fn has(pack: &Pack, kind: Category) -> bool {
    pack.textures().any(|(known, _)| known == kind)
}

/// Tags may name files that do not exist or are of another kind.
fn tagged(pack: &Pack, file: &str, kind: Category) -> Option<TextureRef> {
    let texture = TextureRef::new(file);
    let is_of_kind = texture.inner().and_then(Category::of) == Some(kind);
    (is_of_kind && pack.contains(file)).then_some(texture)
}

/// All tags of objects with the number of these, by name. Optionally of one pack only.
pub fn tags(library: &Library, pack: Option<&str>) -> Vec<(String, usize)> {
    let mut tags: BTreeMap<&str, HashSet<&str>> = BTreeMap::new();
    for file in library.packs().iter().filter(|p| pack.is_none_or(|id| id == p.id())) {
        for (tag, files) in &file.tags {
            let objects =
                files.iter().filter(|path| tagged(file, path, Category::Objects).is_some());
            tags.entry(tag).or_default().extend(objects.map(String::as_str));
        }
    }
    let used = tags.into_iter().filter(|(_, files)| !files.is_empty());
    let mut tags: Vec<_> = used.map(|(tag, files)| (tag.to_owned(), files.len())).collect();
    tags.sort_by_cached_key(|(tag, _)| tag.to_lowercase());
    tags
}

/// Whether an object gets a colour of its own.
pub fn is_colorable(library: &Library, texture: &TextureRef) -> bool {
    library.resolve(texture, None).is_ok_and(|pack| pack.is_colorable(texture.path()))
}
