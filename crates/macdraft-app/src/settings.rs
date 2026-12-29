//! Settings of the user and the last view of each map, as JSON files in one folder (REQ-014,
//! DEC-025). Changes are written a moment later, so that moving a map does not write all the time.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use macdraft_core::edit::{usual_box, TextStyle, WaterStyle, BORDER_WIDTHS, FONT_SIZES};
use macdraft_core::map::{BoxShape, List, TextBox};
use macdraft_core::replace::Replacements;
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::Color;
use macdraft_render::{Composition, Filter};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::building::{BuildingBrush, BuildingShape};
use crate::material::MaterialStyle;
use crate::pattern::{PatternBrush, PatternShape};
use crate::roof::{RoofBrush, RoofMode, RoofType};
use crate::scatter::ScatterBrush;
use crate::water::{WaterBrush, WaterShape};
use crate::workspace::lock;

const SETTINGS: &str = "settings.json";
const MAPS: &str = "maps.json";
/// Larger files are not from this program.
const MAX_FILE: u64 = 16 << 20;
/// Of more maps the ones used last are kept.
const MAX_MAPS: usize = 500;
/// Of more objects, paths or walls the ones placed last are kept.
const MAX_RECENT: usize = 100;
/// Time between a change and writing it.
const DELAY: Duration = Duration::from_secs(1);

/// A folder with packs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackFolder {
    pub path: String,
    /// Finds the folder after it was moved. Its meaning is known to the app only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bookmark: Option<String>,
}

/// What the export dialog starts with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportDefaults {
    /// `png`, `jpeg` or `webp`.
    pub format: String,
    pub ppi: u32,
    pub quality: u8,
    pub lossless: bool,
    /// Universal VTT files instead of images (REQ-042).
    pub universal_vtt: bool,
}

impl Default for ExportDefaults {
    fn default() -> Self {
        Self { format: "png".into(), ppi: 256, quality: 90, lossless: false, universal_vtt: false }
    }
}

/// A size for new maps, under a name of the user (REQ-026).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SizeTemplate {
    pub name: String,
    pub width: u32,
    pub height: u32,
}

/// What the dialog for a new map starts with: the last choice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NewMapDefaults {
    pub width: u32,
    pub height: u32,
    pub wall_shadow: bool,
    pub object_shadow: bool,
    pub building_wear: bool,
    pub terrain: Option<TextureRef>,
    /// The user's own sizes, besides the fixed ones.
    pub templates: Vec<SizeTemplate>,
    /// Open the map wizard for the new map (REQ-044).
    pub map_wizard: bool,
}

impl Default for NewMapDefaults {
    fn default() -> Self {
        Self {
            width: 35,
            height: 20,
            wall_shadow: true,
            object_shadow: true,
            building_wear: true,
            terrain: None,
            templates: Vec::new(),
            map_wizard: false,
        }
    }
}

/// What new texts look like: the last choice (REQ-028). Colours are AARRGGBB texts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextDefaults {
    pub font: String,
    pub size: i32,
    pub color: String,
    pub text_box: bool,
    pub rounded: bool,
    pub border_width: i32,
    pub background: String,
    pub border: String,
}

impl Default for TextDefaults {
    fn default() -> Self {
        Self::from(&TextStyle::default())
    }
}

impl From<&TextStyle> for TextDefaults {
    fn from(style: &TextStyle) -> Self {
        let text_box = style.text_box.clone().unwrap_or_else(usual_box);
        Self {
            font: style.font.clone(),
            size: style.size,
            color: style.color.to_text(),
            text_box: style.text_box.is_some(),
            rounded: text_box.shape == BoxShape::Rounded,
            border_width: text_box.border_width as i32,
            background: text_box.background.to_text(),
            border: text_box.border.to_text(),
        }
    }
}

impl TextDefaults {
    /// Values that cannot be read are the usual ones.
    pub fn style(&self) -> TextStyle {
        let usual = TextStyle::default();
        let usual_box = usual_box();
        let color = |text: &str, usual: Color| Color::parse(text).unwrap_or(usual);
        let text_box = TextBox {
            shape: if self.rounded { BoxShape::Rounded } else { BoxShape::Square },
            border_width: f64::from(
                self.border_width.clamp(*BORDER_WIDTHS.start(), *BORDER_WIDTHS.end()),
            ),
            background: color(&self.background, usual_box.background),
            border: color(&self.border, usual_box.border),
        };
        TextStyle {
            font: if self.font.is_empty() { usual.font } else { self.font.clone() },
            size: self.size.clamp(*FONT_SIZES.start(), *FONT_SIZES.end()),
            color: color(&self.color, usual.color),
            text_box: self.text_box.then_some(text_box),
        }
    }
}

/// What new floors look like: the last choice (REQ-029). Colours are AARRGGBB texts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildingDefaults {
    pub shape: BuildingShape,
    pub floor_color: String,
    pub wall: Option<TextureRef>,
    pub wall_color: String,
    pub bevel: bool,
}

impl Default for BuildingDefaults {
    fn default() -> Self {
        Self::from(&BuildingBrush::default())
    }
}

impl From<&BuildingBrush> for BuildingDefaults {
    fn from(brush: &BuildingBrush) -> Self {
        Self {
            shape: brush.shape,
            floor_color: brush.floor_color.to_text(),
            wall: brush.wall.clone(),
            wall_color: brush.wall_color.to_text(),
            bevel: brush.bevel,
        }
    }
}

impl BuildingDefaults {
    /// Colours that cannot be read are white.
    pub fn brush(&self) -> BuildingBrush {
        let color = |text: &str| Color::parse(text).unwrap_or(Color::WHITE);
        BuildingBrush {
            shape: self.shape,
            floor_color: color(&self.floor_color),
            wall: self.wall.clone(),
            wall_color: color(&self.wall_color),
            bevel: self.bevel,
        }
    }
}

/// How the cave brush paints (REQ-031). Colours and texture belong to the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaveStyle {
    /// 0 to 4.
    pub size: usize,
    /// Blasts walls open instead of digging.
    pub blast: bool,
    /// Marks the areas that are blasted open.
    pub shows_blasted: bool,
}

impl Default for CaveStyle {
    /// As in the original.
    fn default() -> Self {
        Self { size: 1, blast: false, shows_blasted: false }
    }
}

/// How water is painted and what it looks like: the last choice (REQ-032). Colours are AARRGGBB
/// texts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WaterDefaults {
    pub shape: WaterShape,
    /// 0 to 4.
    pub size: usize,
    pub deep_color: String,
    pub shallow_color: String,
    /// In cells.
    pub blend_distance: f64,
}

impl Default for WaterDefaults {
    fn default() -> Self {
        Self::from(&WaterBrush::default())
    }
}

impl From<&WaterBrush> for WaterDefaults {
    fn from(brush: &WaterBrush) -> Self {
        Self {
            shape: brush.shape,
            size: brush.size,
            deep_color: brush.style.deep_color.to_text(),
            shallow_color: brush.style.shallow_color.to_text(),
            blend_distance: brush.style.blend_distance,
        }
    }
}

impl WaterDefaults {
    /// Colours that cannot be read are those of the original.
    pub fn brush(&self) -> WaterBrush {
        let usual = WaterStyle::default();
        let color = |text: &str, usual| Color::parse(text).unwrap_or(usual);
        WaterBrush {
            shape: self.shape,
            size: self.size,
            style: WaterStyle {
                deep_color: color(&self.deep_color, usual.deep_color),
                shallow_color: color(&self.shallow_color, usual.shallow_color),
                blend_distance: self.blend_distance,
            },
        }
        .clamped()
    }
}

/// How objects are scattered: the last choice (REQ-037). Colours are AARRGGBB texts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScatterDefaults {
    pub on: bool,
    pub textures: Vec<String>,
    pub rotation: (f64, f64),
    pub scale: (f64, f64),
    pub spread: f64,
    pub colors: Vec<String>,
    pub under: bool,
}

impl Default for ScatterDefaults {
    fn default() -> Self {
        Self::from(&ScatterBrush::default())
    }
}

impl From<&ScatterBrush> for ScatterDefaults {
    fn from(brush: &ScatterBrush) -> Self {
        Self {
            on: brush.on,
            textures: brush.textures.iter().map(|texture| texture.path().to_owned()).collect(),
            rotation: brush.rotation,
            scale: brush.scale,
            spread: brush.spread,
            colors: brush.colors.iter().map(|color| color.to_text()).collect(),
            under: brush.under,
        }
    }
}

impl ScatterDefaults {
    /// Colours that cannot be read are left out.
    pub fn brush(&self) -> ScatterBrush {
        ScatterBrush {
            on: self.on,
            textures: self.textures.iter().cloned().map(TextureRef::new).collect(),
            rotation: self.rotation,
            scale: self.scale,
            spread: self.spread,
            colors: self.colors.iter().filter_map(|text| Color::parse(text)).collect(),
            under: self.under,
        }
        .clamped()
    }
}

/// How roofs are drawn and what they look like: the last choice (REQ-036).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoofDefaults {
    pub mode: RoofMode,
    pub under: bool,
    #[serde(rename = "type")]
    pub kind: RoofType,
    /// In cells.
    pub width: f64,
    pub texture: Option<String>,
}

impl Default for RoofDefaults {
    fn default() -> Self {
        Self::from(&RoofBrush::default())
    }
}

impl From<&RoofBrush> for RoofDefaults {
    fn from(brush: &RoofBrush) -> Self {
        Self {
            mode: brush.mode,
            under: brush.under,
            kind: brush.kind,
            width: brush.width,
            texture: brush.texture.as_ref().map(|texture| texture.path().to_owned()),
        }
    }
}

impl RoofDefaults {
    pub fn brush(&self) -> RoofBrush {
        RoofBrush {
            mode: self.mode,
            under: self.under,
            kind: self.kind,
            width: self.width,
            texture: self.texture.clone().map(TextureRef::new),
        }
        .clamped()
    }
}

/// How patterns are drawn and what they look like: the last choice (REQ-034). The colour is an
/// AARRGGBB text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PatternDefaults {
    pub shape: PatternShape,
    pub texture: Option<String>,
    pub color: String,
    /// Of the texture, in degrees.
    pub rotation: f64,
    pub outline: bool,
    pub layer: i32,
}

impl Default for PatternDefaults {
    fn default() -> Self {
        Self::from(&PatternBrush::default())
    }
}

impl From<&PatternBrush> for PatternDefaults {
    fn from(brush: &PatternBrush) -> Self {
        Self {
            shape: brush.shape,
            texture: brush.texture.as_ref().map(|texture| texture.path().to_owned()),
            color: brush.color.to_text(),
            rotation: brush.rotation,
            outline: brush.outline,
            layer: brush.layer,
        }
    }
}

impl PatternDefaults {
    /// A colour that cannot be read is the usual one.
    pub fn brush(&self) -> PatternBrush {
        let usual = PatternBrush::default();
        PatternBrush {
            shape: self.shape,
            texture: self.texture.as_deref().map(TextureRef::new),
            color: Color::parse(&self.color).unwrap_or(usual.color),
            rotation: self.rotation,
            outline: self.outline,
            layer: self.layer,
        }
        .clamped()
    }
}

/// Where a window looks at.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// Map position in the middle of the window.
    pub x: f64,
    pub y: f64,
    /// Points per map unit, the same on every screen.
    pub scale: f64,
}

/// How a map was left.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MapState {
    pub level: Option<u32>,
    /// Nothing if the whole map was visible.
    pub place: Option<Place>,
    pub grid: bool,
    /// The level below, for each level.
    pub below: BTreeMap<u32, u32>,
    pub composition: StoredComposition,
    /// Missing textures and those that are drawn instead (REQ-017).
    pub replacements: Replacements,
    /// The picture over the map to draw after (REQ-040).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace: Option<StoredTrace>,
}

/// A trace image as it is kept: the file, and where and how it is shown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredTrace {
    pub file: String,
    pub scale: f64,
    pub opacity: f64,
    /// The middle of the image in map units.
    pub x: f64,
    pub y: f64,
    pub visible: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoredComposition {
    brightness: f64,
    blur: f64,
    opacity: f64,
    filter: String,
    light: bool,
    light_below: bool,
}

impl Default for StoredComposition {
    fn default() -> Self {
        Composition::default().into()
    }
}

impl From<Composition> for StoredComposition {
    fn from(composition: Composition) -> Self {
        let Composition { brightness, blur, opacity, filter, light, light_below } = composition;
        let filter = match filter {
            Filter::None => "none",
            Filter::Printer => "printer",
            Filter::Sepia => "sepia",
        };
        Self { brightness, blur, opacity, filter: filter.into(), light, light_below }
    }
}

impl From<StoredComposition> for Composition {
    fn from(stored: StoredComposition) -> Self {
        let StoredComposition { brightness, blur, opacity, filter, light, light_below } = stored;
        let filter = match filter.as_str() {
            "printer" => Filter::Printer,
            "sepia" => Filter::Sepia,
            _ => Filter::None,
        };
        Self { brightness, blur, opacity, filter, light, light_below }.sanitized()
    }
}

/// What the window for new packs starts with (REQ-045).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PackBuildDefaults {
    /// The folder of raw assets used last.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<PackFolder>,
    /// For packs without a description of their own.
    pub author: String,
    pub thumbnails: bool,
}

impl Default for PackBuildDefaults {
    fn default() -> Self {
        Self { folder: None, author: String::new(), thumbnails: true }
    }
}

/// What is shown next to a map when it is opened: the one used last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sidebar {
    #[default]
    Library,
    Selection,
    None,
}

/// Whose tags the library uses (REQ-039).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TagsMode {
    /// Those of the packs.
    #[default]
    Packs,
    /// The user's own book, which takes their place.
    Own,
}

/// The tags by which the library filters objects: those of a set and further ones (REQ-039).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TagFilter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

impl TagFilter {
    pub fn is_empty(&self) -> bool {
        self.set.is_none() && self.tags.is_empty()
    }
}

#[derive(Default)]
struct State {
    folders: Vec<PackFolder>,
    /// Further folders with prefabs (REQ-038).
    prefab_folders: Vec<PackFolder>,
    preferred: BTreeMap<String, String>,
    export: ExportDefaults,
    /// Newest first, as the next ones.
    favorites: Vec<TextureRef>,
    recent: Vec<TextureRef>,
    snaps: bool,
    sidebar: Sidebar,
    /// The library tool used last, by its name; empty for the first one (REQ-047).
    library_tool: String,
    tags_mode: TagsMode,
    tag_filter: TagFilter,
    new_map: NewMapDefaults,
    pack_build: PackBuildDefaults,
    text: TextDefaults,
    building: BuildingDefaults,
    cave: CaveStyle,
    water: WaterDefaults,
    material: MaterialStyle,
    pattern: PatternDefaults,
    roof: RoofDefaults,
    scatter: ScatterDefaults,
    maps: HashMap<String, MapState>,
    /// Values that the files do not have yet, by key.
    changed: Map<String, Value>,
    changed_maps: Map<String, Value>,
    is_scheduled: bool,
    is_new: bool,
    problems: BTreeMap<&'static str, String>,
}

struct Inner {
    /// Without a folder nothing is kept.
    folder: Option<PathBuf>,
    state: Mutex<State>,
    /// Held while files are written.
    writing: Mutex<()>,
}

#[derive(Clone)]
pub struct Settings {
    inner: Arc<Inner>,
}

impl Settings {
    /// `$XDG_CONFIG_HOME/macdraft`, usually `~/.config/macdraft`.
    pub fn default_folder() -> Option<PathBuf> {
        let absolute = |name| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
        let base = absolute("XDG_CONFIG_HOME").or_else(|| Some(absolute("HOME")?.join(".config")));
        Some(base?.join("macdraft"))
    }

    /// Reads the files of a folder. It is created with the first change. Without a folder the
    /// settings last until the program ends.
    pub fn open(folder: Option<PathBuf>) -> Self {
        let mut state = State { is_new: true, ..State::default() };
        if let Some(folder) = &folder {
            match read(&folder.join(SETTINGS)) {
                Ok(values) => {
                    state.is_new = values.is_none();
                    let mut values = values.unwrap_or_default();
                    let mut wrong = Vec::new();
                    take(&mut values, "pack_folders", &mut state.folders, &mut wrong);
                    let prefab_folders = &mut state.prefab_folders;
                    take(&mut values, "prefab_folders", prefab_folders, &mut wrong);
                    take(&mut values, "preferred_packs", &mut state.preferred, &mut wrong);
                    take(&mut values, "export", &mut state.export, &mut wrong);
                    take(&mut values, "favorite_objects", &mut state.favorites, &mut wrong);
                    take(&mut values, "recent_objects", &mut state.recent, &mut wrong);
                    take(&mut values, "snap", &mut state.snaps, &mut wrong);
                    take(&mut values, "sidebar", &mut state.sidebar, &mut wrong);
                    take(&mut values, "library_tool", &mut state.library_tool, &mut wrong);
                    take(&mut values, "tags_mode", &mut state.tags_mode, &mut wrong);
                    take(&mut values, "tag_filter", &mut state.tag_filter, &mut wrong);
                    take(&mut values, "new_map", &mut state.new_map, &mut wrong);
                    take(&mut values, "pack_build", &mut state.pack_build, &mut wrong);
                    take(&mut values, "text", &mut state.text, &mut wrong);
                    take(&mut values, "building", &mut state.building, &mut wrong);
                    take(&mut values, "cave", &mut state.cave, &mut wrong);
                    take(&mut values, "water", &mut state.water, &mut wrong);
                    take(&mut values, "material", &mut state.material, &mut wrong);
                    take(&mut values, "pattern", &mut state.pattern, &mut wrong);
                    take(&mut values, "roof", &mut state.roof, &mut wrong);
                    take(&mut values, "scatter", &mut state.scatter, &mut wrong);
                    if !wrong.is_empty() {
                        let text = format!("{SETTINGS}: {} cannot be used", wrong.join(", "));
                        state.problems.insert(SETTINGS, text);
                    }
                }
                Err(problem) => {
                    state.is_new = false;
                    state.problems.insert(SETTINGS, problem);
                }
            }
            match read(&folder.join(MAPS)) {
                Ok(values) => {
                    // A single unusable entry only loses the view of this map.
                    let entries = values.unwrap_or_default().into_iter();
                    let usable = entries.filter_map(|(map, v)| Some((map, from_value(v)?)));
                    state.maps = usable.collect();
                }
                Err(problem) => {
                    state.problems.insert(MAPS, problem);
                }
            }
        }
        let (state, writing) = (Mutex::new(state), Mutex::new(()));
        Self { inner: Arc::new(Inner { folder, state, writing }) }
    }

    /// There were no settings before.
    pub fn is_new(&self) -> bool {
        lock(&self.inner.state).is_new
    }

    /// Files that cannot be read or written.
    pub fn problems(&self) -> Vec<String> {
        lock(&self.inner.state).problems.values().cloned().collect()
    }

    /// Where the settings are kept, if anywhere.
    pub fn folder(&self) -> Option<&Path> {
        self.inner.folder.as_deref()
    }

    /// Folders with prefabs besides that of macDraft (REQ-038).
    pub fn prefab_folders(&self) -> Vec<PackFolder> {
        lock(&self.inner.state).prefab_folders.clone()
    }

    pub fn set_prefab_folders(&self, folders: Vec<PackFolder>) {
        self.change(|state| {
            state.changed.insert("prefab_folders".into(), json!(folders));
            state.prefab_folders = folders;
        });
    }

    pub fn pack_folders(&self) -> Vec<PackFolder> {
        lock(&self.inner.state).folders.clone()
    }

    pub fn set_pack_folders(&self, folders: Vec<PackFolder>) {
        self.change(|state| {
            state.changed.insert("pack_folders".into(), json!(folders));
            state.folders = folders;
        });
    }

    /// Pack id to the file that the user has chosen for it.
    pub fn preferred_packs(&self) -> BTreeMap<String, String> {
        lock(&self.inner.state).preferred.clone()
    }

    pub fn set_preferred_packs(&self, preferred: BTreeMap<String, String>) {
        self.change(|state| {
            state.changed.insert("preferred_packs".into(), json!(preferred));
            state.preferred = preferred;
        });
    }

    pub fn export(&self) -> ExportDefaults {
        lock(&self.inner.state).export.clone()
    }

    pub fn set_export(&self, export: ExportDefaults) {
        if self.export() != export {
            self.change(|state| {
                state.changed.insert("export".into(), json!(export));
                state.export = export;
            });
        }
    }

    pub fn new_map(&self) -> NewMapDefaults {
        lock(&self.inner.state).new_map.clone()
    }

    pub fn pack_build(&self) -> PackBuildDefaults {
        lock(&self.inner.state).pack_build.clone()
    }

    pub fn set_pack_build(&self, defaults: PackBuildDefaults) {
        if self.pack_build() != defaults {
            self.change(|state| {
                state.changed.insert("pack_build".into(), json!(defaults));
                state.pack_build = defaults;
            });
        }
    }

    pub fn text(&self) -> TextStyle {
        lock(&self.inner.state).text.style()
    }

    pub fn building(&self) -> BuildingBrush {
        lock(&self.inner.state).building.brush()
    }

    pub fn set_building(&self, brush: &BuildingBrush) {
        let building = BuildingDefaults::from(brush);
        if lock(&self.inner.state).building != building {
            self.change(|state| {
                state.changed.insert("building".into(), json!(building));
                state.building = building;
            });
        }
    }

    pub fn material(&self) -> MaterialStyle {
        lock(&self.inner.state).material.clamped()
    }

    pub fn set_material(&self, style: MaterialStyle) {
        let style = style.clamped();
        if lock(&self.inner.state).material != style {
            self.change(|state| {
                state.changed.insert("material".into(), json!(style));
                state.material = style;
            });
        }
    }

    pub fn pattern(&self) -> PatternBrush {
        lock(&self.inner.state).pattern.brush()
    }

    pub fn set_pattern(&self, brush: &PatternBrush) {
        let pattern = PatternDefaults::from(&brush.clone().clamped());
        if lock(&self.inner.state).pattern != pattern {
            self.change(|state| {
                state.changed.insert("pattern".into(), json!(pattern));
                state.pattern = pattern;
            });
        }
    }

    pub fn roof(&self) -> RoofBrush {
        lock(&self.inner.state).roof.brush()
    }

    pub fn set_roof(&self, brush: &RoofBrush) {
        let roof = RoofDefaults::from(&brush.clone().clamped());
        if lock(&self.inner.state).roof != roof {
            self.change(|state| {
                state.changed.insert("roof".into(), json!(roof));
                state.roof = roof;
            });
        }
    }

    pub fn scatter(&self) -> ScatterBrush {
        lock(&self.inner.state).scatter.brush()
    }

    pub fn set_scatter(&self, brush: &ScatterBrush) {
        let scatter = ScatterDefaults::from(&brush.clone().clamped());
        if lock(&self.inner.state).scatter != scatter {
            self.change(|state| {
                state.changed.insert("scatter".into(), json!(scatter));
                state.scatter = scatter;
            });
        }
    }

    pub fn water(&self) -> WaterBrush {
        lock(&self.inner.state).water.brush()
    }

    pub fn set_water(&self, brush: &WaterBrush) {
        let water = WaterDefaults::from(brush);
        if lock(&self.inner.state).water != water {
            self.change(|state| {
                state.changed.insert("water".into(), json!(water));
                state.water = water;
            });
        }
    }

    pub fn cave(&self) -> CaveStyle {
        lock(&self.inner.state).cave
    }

    pub fn set_cave(&self, style: CaveStyle) {
        if lock(&self.inner.state).cave != style {
            self.change(|state| {
                state.changed.insert("cave".into(), json!(style));
                state.cave = style;
            });
        }
    }

    pub fn set_text(&self, style: &TextStyle) {
        let text = TextDefaults::from(style);
        if lock(&self.inner.state).text != text {
            self.change(|state| {
                state.changed.insert("text".into(), json!(text));
                state.text = text;
            });
        }
    }

    pub fn set_new_map(&self, new_map: NewMapDefaults) {
        if self.new_map() != new_map {
            self.change(|state| {
                state.changed.insert("new_map".into(), json!(new_map));
                state.new_map = new_map;
            });
        }
    }

    /// Objects that the user wants to find again, newest first.
    pub fn favorite_objects(&self) -> Vec<TextureRef> {
        lock(&self.inner.state).favorites.clone()
    }

    pub fn set_favorite_object(&self, texture: TextureRef, is_favorite: bool) {
        self.change(|state| {
            state.favorites.retain(|known| *known != texture);
            if is_favorite {
                state.favorites.insert(0, texture);
            }
            state.changed.insert("favorite_objects".into(), json!(state.favorites));
        });
    }

    /// Objects placed last, on any map.
    pub fn recent_objects(&self) -> Vec<TextureRef> {
        lock(&self.inner.state).recent.clone()
    }

    pub fn add_recent_object(&self, texture: TextureRef) {
        if lock(&self.inner.state).recent.first() == Some(&texture) {
            return;
        }
        self.change(|state| {
            state.recent.retain(|known| *known != texture);
            state.recent.insert(0, texture);
            // Objects must not push out the few walls.
            let mut counts: HashMap<Option<List>, usize> = HashMap::new();
            state.recent.retain(|known| {
                let count = counts.entry(List::of(known)).or_default();
                *count += 1;
                *count <= MAX_RECENT
            });
            state.changed.insert("recent_objects".into(), json!(state.recent));
        });
    }

    /// Whether objects snap to the grid (REQ-021).
    pub fn snaps(&self) -> bool {
        lock(&self.inner.state).snaps
    }

    pub fn set_snaps(&self, snaps: bool) {
        self.change(|state| {
            state.snaps = snaps;
            state.changed.insert("snap".into(), json!(snaps));
        });
    }

    /// What is shown next to a map that is opened.
    pub fn tags_mode(&self) -> TagsMode {
        lock(&self.inner.state).tags_mode
    }

    pub fn set_tags_mode(&self, mode: TagsMode) {
        if self.tags_mode() != mode {
            self.change(|state| {
                state.tags_mode = mode;
                state.changed.insert("tags_mode".into(), json!(mode));
            });
        }
    }

    pub fn tag_filter(&self) -> TagFilter {
        lock(&self.inner.state).tag_filter.clone()
    }

    pub fn set_tag_filter(&self, filter: TagFilter) {
        if self.tag_filter() != filter {
            self.change(|state| {
                state.changed.insert("tag_filter".into(), json!(filter));
                state.tag_filter = filter;
            });
        }
    }

    pub fn sidebar(&self) -> Sidebar {
        lock(&self.inner.state).sidebar
    }

    pub fn set_sidebar(&self, sidebar: Sidebar) {
        if self.sidebar() == sidebar {
            return;
        }
        self.change(|state| {
            state.sidebar = sidebar;
            state.changed.insert("sidebar".into(), json!(sidebar));
        });
    }

    /// The library tool used last, by its name; empty if none was used yet (REQ-047).
    pub fn library_tool(&self) -> String {
        lock(&self.inner.state).library_tool.clone()
    }

    pub fn set_library_tool(&self, tool: &str) {
        if self.library_tool() == tool {
            return;
        }
        self.change(|state| {
            state.library_tool = tool.to_owned();
            state.changed.insert("library_tool".into(), json!(tool));
        });
    }

    pub fn map(&self, file: &str) -> Option<MapState> {
        lock(&self.inner.state).maps.get(file).cloned()
    }

    pub fn set_map(&self, file: &str, map: MapState) {
        if lock(&self.inner.state).maps.get(file) == Some(&map) {
            return;
        }
        self.change(|state| {
            let mut value = json!(map);
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
            value["used"] = now.as_secs().into();
            state.changed_maps.insert(file.to_owned(), value);
            state.maps.insert(file.to_owned(), map);
        });
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        let is_first = {
            let mut state = lock(&self.inner.state);
            change(&mut state);
            !std::mem::replace(&mut state.is_scheduled, true)
        };
        if is_first && self.inner.folder.is_some() {
            let settings = self.clone();
            std::thread::spawn(move || {
                std::thread::sleep(DELAY);
                settings.save();
            });
        }
    }

    /// Writes all changes at once.
    pub fn save(&self) {
        let Some(folder) = &self.inner.folder else { return };
        let _writing = lock(&self.inner.writing);
        let (changed, changed_maps) = {
            let mut state = lock(&self.inner.state);
            state.is_scheduled = false;
            (std::mem::take(&mut state.changed), std::mem::take(&mut state.changed_maps))
        };
        for (name, changed, limit) in
            [(SETTINGS, changed, usize::MAX), (MAPS, changed_maps, MAX_MAPS)]
        {
            if changed.is_empty() {
                continue;
            }
            let result = update(folder, name, changed.clone(), limit);
            let mut state = lock(&self.inner.state);
            match result {
                Ok(()) => _ = state.problems.remove(name),
                Err(problem) => {
                    state.problems.insert(name, problem);
                    // The next change tries again. Newer values win.
                    let waiting =
                        if name == MAPS { &mut state.changed_maps } else { &mut state.changed };
                    let newer = std::mem::replace(waiting, changed);
                    waiting.extend(newer);
                }
            }
        }
    }
}

fn from_value<T: DeserializeOwned>(value: Value) -> Option<T> {
    serde_json::from_value(value).ok()
}

/// Takes over a value if it is there. The names of unusable ones are collected.
fn take<T: DeserializeOwned>(
    values: &mut Map<String, Value>,
    key: &'static str,
    into: &mut T,
    wrong: &mut Vec<&'static str>,
) {
    if let Some(value) = values.remove(key) {
        match from_value(value) {
            Some(value) => *into = value,
            None => wrong.push(key),
        }
    }
}

/// The values of a file, nothing if it does not exist. A damaged file is put aside.
fn read(path: &Path) -> Result<Option<Map<String, Value>>, String> {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    let failed = |e: std::io::Error| format!("{}: {e}", path.display());
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if matches!(error.kind(), NotFound | NotADirectory) => return Ok(None),
        Err(error) => return Err(failed(error)),
    };
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut bytes).map_err(failed)?;
    if bytes.len() as u64 <= MAX_FILE {
        if let Ok(values) = serde_json::from_slice(&bytes) {
            return Ok(Some(values));
        }
    }
    let aside = path.with_extension("damaged.json");
    fs::rename(path, &aside).map_err(failed)?;
    Err(format!("{} was damaged and is now {}", path.display(), aside.display()))
}

/// Changes single values of a file and keeps all others, also those that another version or the
/// user has added meanwhile.
fn update(
    folder: &Path,
    name: &str,
    changed: Map<String, Value>,
    limit: usize,
) -> Result<(), String> {
    let path = folder.join(name);
    let failed = |e: std::io::Error| format!("{}: {e}", path.display());
    fs::create_dir_all(folder).map_err(failed)?;
    // Whoever keeps the file elsewhere and links to it wants the link to survive.
    let path = fs::canonicalize(&path).unwrap_or(path.clone());
    let mut values = match read(&path) {
        Ok(values) => values.unwrap_or_default(),
        // It was put aside, unless it is still there.
        Err(problem) if path.exists() => return Err(problem),
        Err(_) => Map::new(),
    };
    values.extend(changed);
    if values.len() > limit {
        let used = |value: &Value| value["used"].as_u64().unwrap_or(0);
        let mut times: Vec<u64> = values.values().map(used).collect();
        times.sort_unstable_by(|a, b| b.cmp(a));
        let oldest = times[limit - 1];
        values.retain(|_, value| used(value) >= oldest);
        // Many of the same second.
        let surplus = values.len() - limit;
        let same = values.iter().filter(|(_, v)| used(v) == oldest).map(|(k, _)| k.clone());
        for key in same.take(surplus).collect::<Vec<_>>() {
            values.remove(&key);
        }
    }
    let mut text = serde_json::to_string_pretty(&values).map_err(|e| e.to_string())?;
    text.push('\n');
    let into = path.parent().unwrap_or(folder);
    let mut file =
        tempfile::Builder::new().prefix(".macdraft-").tempfile_in(into).map_err(failed)?;
    file.write_all(text.as_bytes()).map_err(failed)?;
    file.persist(&path).map(drop).map_err(|e| failed(e.error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use macdraft_core::texture::TextureRef;

    fn folder() -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config/macdraft");
        (folder, path)
    }

    fn state(level: u32) -> MapState {
        let place = Some(Place { x: 1.5, y: -2.0, scale: 0.25 });
        let composition = Composition { blur: 0.5, filter: Filter::Sepia, ..Default::default() };
        let below = [(level, 7)].into();
        let path = |name: &str| TextureRef::new(format!("res://{name}"));
        let replacements = [(path("old.png"), path("new.png"))].into();
        let (level, composition) = (Some(level), composition.into());
        let trace = Some(StoredTrace {
            file: "/sketch.png".into(),
            scale: 2.0,
            opacity: 0.25,
            x: 10.0,
            y: -3.5,
            visible: false,
        });
        MapState { level, place, grid: true, below, composition, replacements, trace }
    }

    #[test]
    fn everything_is_found_again() {
        let (_folder, path) = folder();
        let settings = Settings::open(Some(path.clone()));
        assert!(settings.is_new() && settings.problems().is_empty());
        assert!(!path.exists(), "nothing is written without a change");
        let folders = vec![PackFolder { path: "/a ü".into(), bookmark: Some("AA==".into()) }];
        settings.set_pack_folders(folders.clone());
        let prefab_folders = vec![PackFolder { path: "/prefabs".into(), bookmark: None }];
        settings.set_prefab_folders(prefab_folders.clone());
        settings.set_tags_mode(TagsMode::Own);
        let filter = TagFilter { set: Some("Forest".into()), tags: vec!["Trees".into()] };
        settings.set_tag_filter(filter.clone());
        settings.set_preferred_packs([("id".into(), "/file".into())].into());
        let export = ExportDefaults {
            format: "webp".into(),
            ppi: 70,
            quality: 5,
            lossless: true,
            universal_vtt: true,
        };
        settings.set_export(export.clone());
        assert!(settings.pack_build().thumbnails);
        let pack_build = PackBuildDefaults {
            folder: Some(PackFolder { path: "/raw".into(), bookmark: Some("b".into()) }),
            author: "Someone".into(),
            thumbnails: false,
        };
        settings.set_pack_build(pack_build.clone());
        let object = |number: usize| TextureRef::new(format!("res://{number}.png"));
        for number in (0..150).chain([100]) {
            settings.add_recent_object(object(number));
        }
        settings.set_favorite_object(object(1), true);
        settings.set_favorite_object(object(2), true);
        settings.set_favorite_object(object(1), false);
        settings.set_snaps(true);
        assert_eq!(settings.sidebar(), Sidebar::Library);
        settings.set_sidebar(Sidebar::Selection);
        assert_eq!(settings.library_tool(), "");
        settings.set_library_tool("lights");
        let template = SizeTemplate { name: "Hall".into(), width: 7, height: 9 };
        let new_map = NewMapDefaults {
            width: 48,
            object_shadow: false,
            terrain: Some(object(7)),
            templates: vec![template],
            map_wizard: true,
            ..NewMapDefaults::default()
        };
        settings.set_new_map(new_map.clone());
        let text = TextStyle {
            font: "Courier".into(),
            size: 48,
            text_box: Some(usual_box()),
            ..TextStyle::default()
        };
        settings.set_text(&text);
        let building = BuildingBrush {
            shape: BuildingShape::Ellipse,
            floor_color: Color { a: 255, r: 1, g: 2, b: 3 },
            wall: Some(object(8)),
            wall_color: Color { a: 255, r: 4, g: 5, b: 6 },
            bevel: false,
        };
        settings.set_building(&building);
        let cave = CaveStyle { size: 4, blast: true, shows_blasted: true };
        settings.set_cave(cave);
        let water = WaterBrush {
            shape: WaterShape::Ellipse,
            size: 3,
            style: WaterStyle {
                deep_color: Color { a: 255, r: 1, g: 2, b: 3 },
                shallow_color: Color { a: 128, r: 4, g: 5, b: 6 },
                blend_distance: 2.5,
            },
        };
        settings.set_water(&water);
        let material = MaterialStyle { size: 3, layer: 700, smooth: true };
        settings.set_material(material);
        let pattern = PatternBrush {
            shape: PatternShape::Polygon,
            texture: Some(object(9)),
            color: Color { a: 200, r: 7, g: 8, b: 9 },
            rotation: -45.5,
            outline: true,
            layer: -100,
        };
        settings.set_pattern(&pattern);
        let roof = RoofBrush {
            mode: RoofMode::Ridge,
            under: true,
            kind: RoofType::Dormer,
            width: 4.5,
            texture: Some(object(8)),
        };
        settings.set_roof(&roof);
        let scatter = ScatterBrush {
            on: true,
            textures: vec![object(5), object(6)],
            rotation: (-90.0, 45.0),
            scale: (0.5, 2.0),
            spread: 1.5,
            colors: vec![Color { a: 255, r: 1, g: 2, b: 3 }],
            under: true,
        };
        settings.set_scatter(&scatter);
        settings.set_map("/map", state(3));
        settings.save();

        let again = Settings::open(Some(path));
        assert!(!again.is_new() && again.problems().is_empty());
        assert_eq!(again.pack_folders(), folders);
        assert_eq!(again.prefab_folders(), prefab_folders);
        assert_eq!(again.tags_mode(), TagsMode::Own);
        assert_eq!(again.tag_filter(), filter);
        assert_eq!(again.preferred_packs()["id"], "/file");
        assert_eq!(again.export(), export);
        let recent = again.recent_objects();
        assert_eq!((recent.len(), &recent[..2]), (100, &[object(100), object(149)][..]));
        assert!(again.snaps() && again.favorite_objects() == [object(2)]);
        assert_eq!(again.sidebar(), Sidebar::Selection);
        assert_eq!(again.library_tool(), "lights");
        assert_eq!(again.new_map(), new_map);
        assert_eq!(again.pack_build(), pack_build);
        assert_eq!(again.text(), text);
        assert_eq!(again.building(), building);
        assert_eq!(again.cave(), cave);
        assert_eq!(again.water(), water);
        assert_eq!(again.material(), material);
        assert_eq!(again.pattern(), pattern);
        assert_eq!(again.roof(), roof);
        assert_eq!(again.scatter(), scatter);
        assert_eq!(again.map("/map"), Some(state(3)));
        assert_eq!(again.map("/other"), None);
    }

    #[test]
    fn the_former_way_of_moving_corners_is_read_as_rectangle() {
        let (_folder, path) = folder();
        fs::create_dir_all(&path).unwrap();
        let text = r#"{"building": {"shape": "points", "floor_color": "ffffffff", "wall": null, "wall_color": "ffffffff", "bevel": true}}"#;
        fs::write(path.join(SETTINGS), text).unwrap();
        let settings = Settings::open(Some(path));
        assert!(settings.problems().is_empty(), "{:?}", settings.problems());
        assert_eq!(settings.building().shape, BuildingShape::Rectangle);
    }

    #[test]
    fn changes_are_written_by_themselves() {
        let (_folder, path) = folder();
        Settings::open(Some(path.clone())).set_map("/map", state(1));
        let start = std::time::Instant::now();
        while Settings::open(Some(path.clone())).map("/map").is_none() {
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn unknown_values_survive() {
        let (_folder, path) = folder();
        fs::create_dir_all(&path).unwrap();
        let file = path.join(SETTINGS);
        let text =
            r#"{"future": [1], "export": {"ppi": 70}, "pack_folders": 5, "sidebar": "left"}"#;
        fs::write(&file, text).unwrap();
        let settings = Settings::open(Some(path));
        assert_eq!(settings.export(), ExportDefaults { ppi: 70, ..Default::default() });
        assert!(settings.problems()[0].contains("pack_folders"));
        assert!(settings.problems()[0].contains("sidebar"));
        assert_eq!(settings.sidebar(), Sidebar::Library, "the usual one");
        settings.set_export(ExportDefaults::default());
        settings.save();
        let written: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
        assert_eq!((&written["future"][0], &written["pack_folders"]), (&json!(1), &json!(5)));
        assert_eq!(written["export"]["ppi"], 256);
    }

    #[test]
    fn damaged_files_are_put_aside() {
        let (_folder, path) = folder();
        fs::create_dir_all(&path).unwrap();
        for name in [SETTINGS, MAPS] {
            fs::write(path.join(name), "{broken").unwrap();
        }
        let settings = Settings::open(Some(path.clone()));
        assert_eq!(settings.problems().len(), 2);
        assert!(!settings.is_new() && settings.pack_folders().is_empty());
        assert_eq!(fs::read(path.join("settings.damaged.json")).unwrap(), b"{broken");
        settings.set_map("/map", state(1));
        settings.save();
        assert_eq!(Settings::open(Some(path)).map("/map"), Some(state(1)));
    }

    #[test]
    fn a_folder_that_cannot_be_used_is_reported() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("file");
        fs::write(&file, "").unwrap();
        let settings = Settings::open(Some(file.join("macdraft")));
        settings.set_export(ExportDefaults { ppi: 1, ..Default::default() });
        settings.save();
        assert!(!settings.problems().is_empty());
        // As soon as it works, nothing is lost.
        fs::remove_file(&file).unwrap();
        settings.save();
        assert!(settings.problems().is_empty());
        assert_eq!(Settings::open(Some(file.join("macdraft"))).export().ppi, 1);

        let nowhere = Settings::open(None);
        nowhere.set_map("/map", state(2));
        nowhere.save();
        assert_eq!(nowhere.map("/map"), Some(state(2)));
    }

    #[test]
    fn only_the_latest_maps_are_kept() {
        let (_folder, path) = folder();
        fs::create_dir_all(&path).unwrap();
        let old: Map<String, Value> =
            (0..MAX_MAPS).map(|i| (format!("/{i}"), json!({"used": i, "level": 1}))).collect();
        fs::write(path.join(MAPS), json!(old).to_string()).unwrap();
        let settings = Settings::open(Some(path.clone()));
        settings.set_map("/new", state(1));
        settings.set_map("/newer", state(2));
        settings.save();
        let again = Settings::open(Some(path));
        assert_eq!(lock(&again.inner.state).maps.len(), MAX_MAPS);
        assert!(again.map("/new").is_some() && again.map("/newer").is_some());
        assert!(
            again.map("/0").is_none() && again.map("/1").is_none() && again.map("/2").is_some()
        );
    }
}
