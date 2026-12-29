//! References to textures, as they appear in maps and packs.

use serde::{Deserialize, Serialize};

const PACKS: &str = "res://packs/";

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TextureRef(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source<'a> {
    /// A file of the pack with this id.
    Pack(&'a str),
    /// An image stored in the map under this name.
    Embedded(&'a str),
    /// Artwork of the original program (DEC-004).
    BuiltIn,
    Unknown,
}

impl TextureRef {
    pub fn new(path: impl Into<String>) -> Self {
        Self(path.into())
    }

    pub fn path(&self) -> &str {
        &self.0
    }

    pub fn source(&self) -> Source<'_> {
        if let Some(rest) = self.0.strip_prefix(PACKS) {
            match rest.split_once('/') {
                Some((id, file)) if !id.is_empty() && !file.is_empty() => Source::Pack(id),
                _ => Source::Unknown,
            }
        } else if let Some(name) = self.0.strip_prefix("embedded://") {
            Source::Embedded(name)
        } else if self.0.starts_with("res://") {
            Source::BuiltIn
        } else {
            Source::Unknown
        }
    }

    /// The path within its pack, or within the original program.
    pub fn inner(&self) -> Option<&str> {
        match self.source() {
            Source::Pack(id) => self.0[PACKS.len() + id.len()..].strip_prefix('/'),
            Source::BuiltIn => self.0.strip_prefix("res://"),
            Source::Embedded(_) | Source::Unknown => None,
        }
    }

    /// `true` if the path stands for "no texture".
    pub fn is_null(&self) -> bool {
        ["", "res://textures/ui/null.png", "res://textures/ui/null_min.png"].contains(&self.path())
    }

    /// The file with the same folder and extension but another stem.
    fn with_stem(&self, change: impl Fn(&str) -> String) -> Option<Self> {
        let (folder, file) = self.0.rsplit_once('/')?;
        let (stem, extension) = file.rsplit_once('.')?;
        Some(Self(format!("{folder}/{}.{extension}", change(stem))))
    }

    /// Image drawn at the open ends of a wall. Optional.
    pub fn wall_end(&self) -> Option<Self> {
        self.with_stem(|stem| format!("{stem}_end"))
    }

    /// Whether the file is the end of another wall.
    pub fn is_wall_end(&self) -> bool {
        let stem = self.0.rsplit_once('.').map_or(&*self.0, |(stem, _)| stem);
        stem.ends_with("_end")
    }

    /// Wall belonging to a cave floor.
    pub fn cave_wall(&self) -> Option<Self> {
        self.with_stem(|stem| stem.replace("floor", "wall"))
    }

    /// Border belonging to a material.
    pub fn material_border(&self) -> Option<Self> {
        self.with_stem(|stem| stem.replace("_tile", "_border"))
    }

    /// `edge`, `ridge` or `hip` of a roof.
    pub fn roof_part(&self, part: &str) -> Option<Self> {
        self.with_stem(|stem| stem.replace("tiles", part))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources() {
        let source = |s: &str| format!("{:?}", TextureRef::new(s).source());
        assert_eq!(source("res://packs/AbC/textures/a.png"), "Pack(\"AbC\")");
        assert_eq!(source("res://textures/a.png"), "BuiltIn");
        assert_eq!(source("embedded://x"), "Embedded(\"x\")");
        for unknown in ["", "res://packs/", "res://packs/a", "C:\\a.png"] {
            assert_eq!(source(unknown), "Unknown", "{unknown}");
        }
    }

    #[test]
    fn companions_only_change_the_file_name() {
        let t = TextureRef::new("res://packs/a/textures/caves/floor_x/floor.png");
        assert_eq!(t.cave_wall().unwrap().path(), "res://packs/a/textures/caves/floor_x/wall.png");
        let t = TextureRef::new("res://packs/a/textures/walls/w.webp");
        assert_eq!(t.wall_end().unwrap().path(), "res://packs/a/textures/walls/w_end.webp");
        assert_eq!(TextureRef::new("nothing").wall_end(), None);
    }
}
