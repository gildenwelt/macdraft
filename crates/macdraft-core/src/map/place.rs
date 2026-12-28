//! Elements that can be edited, whatever their kind.

use super::{Common, Level, Light, Object, Path, Pattern, Portal, Text, Wall, WallKind};
use crate::pack::Category;
use crate::texture::TextureRef;

/// Lists of a level whose elements can be edited. Patterns lie below everything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum List {
    Patterns,
    Paths,
    Objects,
    Walls,
    Lights,
    Texts,
}

impl List {
    pub const ALL: [Self; 6] =
        [Self::Patterns, Self::Paths, Self::Objects, Self::Walls, Self::Lights, Self::Texts];

    /// Name in the file.
    pub fn key(self) -> &'static str {
        match self {
            Self::Patterns => "patterns",
            Self::Paths => "paths",
            Self::Objects => "objects",
            Self::Walls => "walls",
            Self::Lights => "lights",
            Self::Texts => "texts",
        }
    }

    /// Textures for these elements. Texts have none. Patterns also take colourable patterns and
    /// simple tilesets.
    pub fn category(self) -> Option<Category> {
        match self {
            Self::Patterns => Some(Category::Patterns),
            Self::Paths => Some(Category::Paths),
            Self::Objects => Some(Category::Objects),
            Self::Walls => Some(Category::Walls),
            Self::Lights => Some(Category::Lights),
            Self::Texts => None,
        }
    }

    /// The list for elements with a texture.
    pub fn of(texture: &TextureRef) -> Option<Self> {
        let category = texture.inner().and_then(Category::of)?;
        Self::ALL.into_iter().find(|list| list.category() == Some(category))
    }
}

/// Where an element is in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Place {
    pub list: List,
    pub at: usize,
}

impl Place {
    pub fn new(list: List, at: usize) -> Self {
        Self { list, at }
    }
}

/// Where a door or window is in the file: the place of its wall in the list of walls, and its own
/// place in the list of the wall (DEC-037).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PortalPlace {
    pub wall: usize,
    pub at: usize,
}

/// Whether a texture shows a door or window.
pub fn is_portal(texture: &TextureRef) -> bool {
    texture.inner().and_then(Category::of) == Some(Category::Portals)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Element<'a> {
    Pattern(&'a Pattern),
    Path(&'a Path),
    Object(&'a Object),
    Wall(&'a Wall),
    Light(&'a Light),
    Text(&'a Text),
}

impl<'a> Element<'a> {
    pub fn place(&self) -> Place {
        match self {
            Self::Pattern(pattern) => Place::new(List::Patterns, pattern.at),
            Self::Path(path) => Place::new(List::Paths, path.at),
            Self::Object(object) => Place::new(List::Objects, object.at),
            Self::Wall(wall) => Place::new(List::Walls, wall.at),
            Self::Light(light) => Place::new(List::Lights, light.at),
            Self::Text(text) => Place::new(List::Texts, text.at),
        }
    }

    pub fn common(&self) -> &'a Common {
        match self {
            Self::Pattern(pattern) => &pattern.common,
            Self::Path(path) => &path.common,
            Self::Object(object) => &object.common,
            Self::Wall(wall) => &wall.common,
            Self::Light(light) => &light.common,
            Self::Text(text) => &text.common,
        }
    }

    pub fn texture(&self) -> Option<&'a TextureRef> {
        match self {
            Self::Pattern(pattern) => pattern.texture.as_ref(),
            Self::Path(path) => path.texture.as_ref(),
            Self::Object(object) => object.texture.as_ref(),
            Self::Wall(wall) => wall.texture.as_ref(),
            Self::Light(light) => light.texture.as_ref(),
            Self::Text(_) => None,
        }
    }

    /// Walls have none of their own.
    pub fn layer(&self) -> Option<i32> {
        match self {
            Self::Pattern(pattern) => Some(pattern.layer),
            Self::Path(path) => Some(path.layer),
            Self::Object(object) => Some(object.layer),
            Self::Wall(_) | Self::Light(_) | Self::Text(_) => None,
        }
    }

    /// The shape of walls of buildings belongs to their floor (DEC-034).
    pub fn is_fixed(&self) -> bool {
        matches!(self, Self::Wall(wall) if wall.kind != WallKind::Manual)
    }
}

impl Level {
    /// Everything that can be edited, in the order of the places.
    pub fn elements(&self) -> impl DoubleEndedIterator<Item = Element<'_>> {
        let patterns = self.patterns.iter().map(Element::Pattern);
        let paths = self.paths.iter().map(Element::Path);
        let objects = self.objects.iter().map(Element::Object);
        let walls = self.walls.iter().map(Element::Wall);
        let lights = self.lights.iter().map(Element::Light);
        patterns
            .chain(paths)
            .chain(objects)
            .chain(walls)
            .chain(lights)
            .chain(self.texts.iter().map(Element::Text))
    }

    pub fn wall(&self, at: usize) -> Option<&Wall> {
        self.walls.iter().find(|wall| wall.at == at)
    }

    pub fn portal(&self, place: PortalPlace) -> Option<(&Wall, &Portal)> {
        let wall = self.wall(place.wall)?;
        Some((wall, wall.portals.iter().find(|portal| portal.at == place.at)?))
    }

    pub fn element(&self, place: Place) -> Option<Element<'_>> {
        let at = place.at;
        match place.list {
            List::Patterns => self.patterns.iter().find(|e| e.at == at).map(Element::Pattern),
            List::Paths => self.paths.iter().find(|e| e.at == at).map(Element::Path),
            List::Objects => self.objects.iter().find(|e| e.at == at).map(Element::Object),
            List::Walls => self.walls.iter().find(|e| e.at == at).map(Element::Wall),
            List::Lights => self.lights.iter().find(|e| e.at == at).map(Element::Light),
            List::Texts => self.texts.iter().find(|e| e.at == at).map(Element::Text),
        }
    }
}
