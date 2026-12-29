//! The map wizard (REQ-044): each floor plan it rolls is one step that can be taken back.

use std::time::{SystemTime, UNIX_EPOCH};

use macdraft_core::edit::{generate, BuildingStyle};
use macdraft_core::generate::{Design, Wizard};
use macdraft_core::texture::TextureRef;

use crate::session::Session;
use crate::workspace::lock;

impl Session {
    /// Replaces the floors, the walls of the buildings and the cave of the shown level with a new
    /// floor plan. Floors get `tileset`, walls `wall`, with the colours of the building brush.
    /// Returns whether the map has changed.
    pub fn generate(
        &self,
        design: Design,
        boundary: u32,
        complexity: f64,
        density: f64,
        tileset: TextureRef,
        wall: Option<TextureRef>,
    ) -> bool {
        let seed = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_nanos() as u64);
        let wizard = Wizard { design, boundary, complexity, density, seed };
        self.generate_with(wizard, tileset, wall)
    }

    /// Like [`Self::generate`], with a given seed.
    pub fn generate_with(
        &self,
        wizard: Wizard,
        tileset: TextureRef,
        wall: Option<TextureRef>,
    ) -> bool {
        let brush = self.brush().building;
        let style = BuildingStyle {
            tileset,
            floor_color: brush.floor_color,
            wall,
            wall_color: brush.wall_color,
            bevel: brush.bevel,
        };
        let map = self.shared.map();
        let Some(level) = lock(&self.shared.state).status.level else { return false };
        let library = self.shared.workspace.library().unwrap_or_default();
        let Some(edit) = generate(&map, level, &library, &wizard, &style) else { return false };
        self.shared.perform(edit, Vec::new())
    }
}
