//! What the app does behind its windows: open maps, shared packs and the view of each window.

mod building;
mod cave;
mod editing;
mod export_job;
mod file_names;
mod generate;
mod levels;
mod material;
mod pack_build;
mod pattern;
mod placing;
mod prefab;
mod resize;
mod roof;
mod save;
mod scatter;
mod session;
mod settings;
mod tags;
mod terrain;
mod trace;
mod view;
mod water;
mod workspace;
mod writing;

pub use building::{BuildingBrush, BuildingShape};
pub use cave::CaveInfo;
pub use editing::{Chosen, ChosenPortal, Grip};
pub use export_job::{ExportJob, ExportRequest, ExportState, LevelExport};
pub use file_names::file_names;
pub use levels::MapLook;
pub use material::MaterialStyle;
pub use pack_build::{build_pack, PackBuild, PackJob, PackOutcome, PackPhase, PackState};
pub use pattern::{PatternBrush, PatternShape};
pub use placing::{Brush, Kind, LightStyle, PortalStyle, Scope};
pub use prefab::{PrefabEntry, PrefabNotes, PrefabProblem, PrefabShelf};
pub use roof::{RoofBrush, RoofLook, RoofMode, RoofType};
pub use save::{back_up, backup_file};
pub use scatter::{ScatterBrush, Scattered, SCATTER_ROTATIONS, SCATTER_SCALES, SCATTER_SPREADS};
pub use session::{LevelName, MapInfo, Output, Performance, Phase, Session, Status};
pub use settings::{
    CaveStyle, ExportDefaults, MapState, NewMapDefaults, PackBuildDefaults, PackFolder, Place,
    Settings, Sidebar, SizeTemplate, StoredTrace, TagFilter, TagsMode, WaterDefaults,
};
pub use terrain::{TerrainInfo, TerrainSlotInfo, TerrainStyle};
pub use trace::TraceInfo;
pub use view::View;
pub use water::{WaterBrush, WaterInfo, WaterShape};
pub use workspace::{PackInfo, PackStatus, Workspace};
pub use writing::TextField;
