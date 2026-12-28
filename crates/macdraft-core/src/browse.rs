//! Finds objects, paths, walls and lights in the packs (REQ-020, REQ-023, REQ-027).

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use crate::edit::LIGHT_SHAPES;
use crate::library::Library;
use crate::pack::{Category, Pack};
use crate::replace::{Choice, Choices};
use crate::tags::TagBook;
use crate::texture::{Source, TextureRef};

/// What the shapes of lights that macDraft draws itself show as their pack.
pub const BUILT_IN: &str = "Built in";

/// What the user is looking for. Everything has to apply.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Query {
    /// Words from the path or from the name of the pack.
    pub search: String,
    pub pack: Option<String>,
    /// Only objects with these texture paths: those of the chosen tags (REQ-039).
    pub tagged: Option<Arc<BTreeSet<String>>>,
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
        let fits = query.pack.is_none() && query.tagged.is_none();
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
            let has_tag = query.tagged.as_ref().is_none_or(|files| files.contains(texture.path()));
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
        match &query.tagged {
            Some(files) => {
                let root = pack_root(pack.id());
                let files = files.range(root.clone()..).take_while(|f| f.starts_with(&root));
                files.filter_map(|file| tagged(pack, file, kind)).for_each(&mut add);
            }
            None => {
                // Ends belong to their wall and are no walls themselves.
                let textures = pack.textures_of(kind);
                let textures = textures.filter(|t| kind != Category::Walls || !t.is_wall_end());
                textures.for_each(add);
            }
        }
    }
    choices
}

fn has(pack: &Pack, kind: Category) -> bool {
    pack.textures_of(kind).next().is_some()
}

/// Tags may name files that do not exist or are of another kind.
fn tagged(pack: &Pack, file: &str, kind: Category) -> Option<TextureRef> {
    let texture = TextureRef::new(file);
    let is_of_kind = texture.inner().and_then(Category::of) == Some(kind);
    (is_of_kind && pack.contains(file)).then_some(texture)
}

fn pack_root(id: &str) -> String {
    format!("res://packs/{id}/")
}

/// The tags of a book with the number of objects of the packs that have them, by name. Optionally
/// of one pack only. Tags without such objects are left out.
pub fn tags(library: &Library, book: &TagBook, pack: Option<&str>) -> Vec<(String, usize)> {
    let exists = |path: &String| {
        let id = path.strip_prefix("res://packs/").and_then(|rest| rest.split_once('/'));
        let Some((id, _)) = id.filter(|(id, _)| pack.is_none_or(|wanted| wanted == *id)) else {
            return false;
        };
        library.pack(id).is_some_and(|file| tagged(file, path, Category::Objects).is_some())
    };
    let counted =
        book.tags.iter().map(|(tag, files)| (tag, files.iter().filter(|f| exists(f)).count()));
    let used = counted.filter(|(_, count)| *count > 0);
    let mut tags: Vec<_> = used.map(|(tag, count)| (tag.clone(), count)).collect();
    tags.sort_by_cached_key(|(tag, _)| tag.to_lowercase());
    tags
}

/// Whether an object gets a colour of its own.
pub fn is_colorable(library: &Library, texture: &TextureRef) -> bool {
    library.resolve(texture, None).is_ok_and(|pack| pack.is_colorable(texture.path()))
}
