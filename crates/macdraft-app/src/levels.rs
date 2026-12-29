//! Settings of the map and its levels (REQ-046). Grid, wear, ambient light and names are steps to
//! take back; new, deleted and reordered levels give a new map, as a change of size does (DEC-055).

use macdraft_core::edit::{
    set_ambient_light, set_building_wear, set_grid_color, set_grid_style, set_level_label, Edit,
    GridStyle, Wear,
};
use macdraft_core::map::{
    with_level_order, with_new_level, without_level, LevelError, MapFile, GRID_COLORS,
};
use macdraft_core::variant::Color;

use crate::session::Session;
use crate::workspace::lock;

/// The look of the whole map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapLook {
    /// None for a grid texture the original does not offer.
    pub grid_style: Option<GridStyle>,
    pub grid_color: Color,
    /// None for a wear texture the original does not offer; `Some(None)` for no wear.
    pub wear: Option<Option<Wear>>,
}

impl Session {
    pub fn map_look(&self) -> MapLook {
        let map = self.shared.map();
        let world = &map.world;
        MapLook {
            grid_style: world.grid_texture.as_ref().and_then(|t| GridStyle::of(t.path())),
            grid_color: world.grid_color,
            wear: match &world.building_wear {
                None => Some(None),
                Some(texture) => Wear::of(texture.path()).map(Some),
            },
        }
    }

    /// Colours the map offers for the grid, or those of a new map if it has none.
    pub fn grid_palette(&self) -> Vec<Color> {
        let map = self.shared.map();
        let colors = map.document().pointer("/header/editor_state/color_palettes/grid_colors");
        let Some(colors) = colors.and_then(serde_json::Value::as_array) else {
            return GRID_COLORS.iter().filter_map(|color| Color::parse(color)).collect();
        };
        colors.iter().filter_map(|color| Color::parse(color.as_str()?)).collect()
    }

    /// Of the level shown.
    pub fn ambient_light(&self) -> Option<Color> {
        let level = lock(&self.shared.state).status.level?;
        let map = self.shared.map();
        map.world.levels.iter().find(|l| l.index == level).map(|level| level.ambient_light)
    }

    pub fn set_grid_style(&self, style: GridStyle) -> bool {
        self.perform_setting(|map, _| set_grid_style(map, style))
    }

    pub fn set_grid_color(&self, color: Color) -> bool {
        self.perform_setting(|map, _| set_grid_color(map, color))
    }

    pub fn set_building_wear(&self, wear: Option<Wear>) -> bool {
        self.perform_setting(|map, _| set_building_wear(map, wear))
    }

    /// Of the level shown.
    pub fn set_ambient_light(&self, color: Color) -> bool {
        self.perform_setting(|map, level| set_ambient_light(map, level, color))
    }

    pub fn rename_level(&self, index: u32, label: &str) -> bool {
        self.perform_setting(|map, _| set_level_label(map, index, label))
    }

    /// One step; what is chosen stays chosen.
    fn perform_setting(&self, build: impl FnOnce(&MapFile, u32) -> Edit) -> bool {
        let (level, chosen) = {
            let state = lock(&self.shared.state);
            (state.status.level, state.editing.chosen.clone())
        };
        let Some(level) = level else { return false };
        let edit = build(&self.shared.map(), level);
        self.shared.perform(edit, chosen)
    }

    /// The map with a new level on top, as text, and the level the next window shows: the new one
    /// with `switch_to`, otherwise the one shown now. This window keeps showing the old map.
    pub fn with_new_level(
        &self,
        label: &str,
        copy_of: Option<u32>,
        switch_to: bool,
    ) -> Result<(String, u32), LevelError> {
        let (text, current) = with_new_level(&self.shown_current(), label, copy_of)?;
        Ok(self.moved(text, if switch_to { 0 } else { current }))
    }

    pub fn without_level(&self, index: u32) -> Result<(String, u32), LevelError> {
        let (text, current) = without_level(&self.shown_current(), index)?;
        Ok(self.moved(text, current))
    }

    /// `order` names the present indices, the new first one first.
    pub fn with_level_order(&self, order: &[u32]) -> Result<(String, u32), LevelError> {
        let (text, current) = with_level_order(&self.shown_current(), order)?;
        Ok(self.moved(text, current))
    }

    /// The map with the level shown as its current one, which the new map keeps showing.
    fn shown_current(&self) -> MapFile {
        let mut map = MapFile::clone(&self.shared.map());
        if let Some(level) = lock(&self.shared.state).status.level {
            map.header.current_level = i32::try_from(level).unwrap_or(0);
        }
        map
    }

    fn moved(&self, text: String, level: u32) -> (String, u32) {
        self.shared.change(|state| state.moved_level = Some(level));
        (text, level)
    }
}
