//! The floor plans of the map wizard written into a level (REQ-044).

use super::building::{joined, rectangle};
use super::{BuildingStyle, Edit, Editor};
use crate::generate::{cave, dungeon, CellRect, Design, Wizard};
use crate::library::Library;
use crate::map::{BitGrid, MapFile};
use crate::variant::Vec2;

use super::building::FLOOR_CELL;

/// Rolls a floor plan for `level` and replaces its floors, generated walls and cave with it.
/// Everything else stays. One edit, so that it is taken back in one step. Nothing if the level
/// does not exist or its floors or cave cannot be changed.
pub fn generate(
    map: &MapFile,
    level: u32,
    library: &Library,
    wizard: &Wizard,
    style: &BuildingStyle,
) -> Option<Edit> {
    let (width, height) = (map.world.width, map.world.height);
    let mut steps = Steps { map: map.clone(), level, edit: Edit::default() };
    match wizard.design {
        Design::Dungeon => {
            let plan = dungeon(width, height, wizard);
            let has_cave =
                steps.editor()?.level.cave.as_ref().is_some_and(|c| !c.bitmap.is_empty());
            if has_cave {
                let (columns, rows) = (width * 4 + 3, height * 4 + 3);
                let bytes = (u64::from(columns) * u64::from(rows) / 8 + 1) as usize;
                let empty = BitGrid::new(columns, rows, vec![0; bytes])?;
                steps.step(|editor| editor.replace_cave(&empty))?;
            }
            steps.step(|editor| editor.replace_buildings(library, Vec::new(), style))?;
            let shapes: Vec<Vec<Vec2>> =
                plan.rooms.iter().chain(&plan.corridors).map(shape).collect();
            let outlines = joined(&shapes)?;
            steps.step(|editor| editor.replace_buildings(library, outlines.clone(), style))?;
        }
        Design::Cave => {
            let grid = cave(width, height, wizard);
            steps.step(|editor| editor.replace_buildings(library, Vec::new(), style))?;
            steps.step(|editor| editor.replace_cave(&grid))?;
        }
    }
    Some(steps.edit)
}

fn shape(rect: &CellRect) -> Vec<Vec2> {
    let corner = |x: u32, y: u32| Vec2::new(f64::from(x), f64::from(y)) * FLOOR_CELL;
    let end = corner(rect.x + rect.width, rect.y + rect.height);
    rectangle(corner(rect.x, rect.y), end)
}

/// Edits one after the other, each made for the map as the ones before left it.
struct Steps {
    map: MapFile,
    level: u32,
    edit: Edit,
}

impl Steps {
    fn editor(&self) -> Option<Editor<'_>> {
        Editor::new(&self.map, self.level)
    }

    fn step(&mut self, make: impl FnOnce(&Editor) -> Edit) -> Option<()> {
        let edit = make(&self.editor()?);
        if edit.is_empty() {
            return Some(());
        }
        if !self.map.apply(&edit) {
            return None;
        }
        self.edit.changes.extend(edit.changes);
        Some(())
    }
}
