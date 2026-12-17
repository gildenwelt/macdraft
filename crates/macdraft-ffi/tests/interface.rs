//! The interface as the app uses it, as far as this is possible without a window.

use std::sync::Arc;

use macdraft_ffi::{ChangeObserver, Core, MapContent, MapSession, OpenError, SessionPhase};
use macdraft_fixtures as fixtures;

struct Silent;

impl ChangeObserver for Silent {
    fn changed(&self) {}
}

fn content(map: &str) -> Result<Arc<MapContent>, OpenError> {
    MapContent::new(map.as_bytes().to_vec())
}

#[test]
fn unusable_files_have_typed_errors() {
    assert!(matches!(content("no JSON"), Err(OpenError::Damaged { .. })));
    assert!(matches!(content("{}"), Err(OpenError::NotAMap)));
    let mut map = fixtures::empty_map();
    map["world"]["format"] = 99.into();
    let error = content(&map.to_string()).err();
    assert!(matches!(error, Some(OpenError::NewerFormat { found: 99, .. })));
}

#[test]
fn a_session_describes_its_map() {
    let core = Core::new(1 << 30, Arc::new(Silent));
    let map = content(&fixtures::sample_map().to_string()).unwrap();
    let session = MapSession::new(core, map, Arc::new(Silent));
    let info = session.info();
    assert!(info.width > 0 && info.height > 0 && !info.levels.is_empty());
    assert_eq!(session.status().level, Some(info.levels[0].index));
    assert!(matches!(session.status().phase, SessionPhase::WaitingForPacks));
    assert!(session.attach(0).is_err());
    session.detach();
}
