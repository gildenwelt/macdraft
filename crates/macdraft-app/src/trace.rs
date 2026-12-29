//! A picture over the map to draw after (REQ-040). It belongs to the window, not to the map: it is
//! kept with the other state of the map in the settings, and the map never changes because of it
//! (DEC-049). A trace image the original keeps in a map is taken over when there is none yet.

use std::fs;
use std::sync::Arc;

use macdraft_core::map::{MapFile, TRACE_OPACITIES, TRACE_SCALES};
use macdraft_core::scene::CELL;
use macdraft_core::variant::Vec2;
use macdraft_render::{decode_picture, Pixels, Trace};

use crate::session::{Session, Shared};
use crate::settings::StoredTrace;
use crate::workspace::lock;

/// Larger files are not read: the image could not be decoded anyway.
const MAX_TRACE_BYTES: u64 = 256 << 20;

/// The trace image of a window.
#[derive(Default)]
pub(crate) struct TraceState {
    stored: Option<StoredTrace>,
    pixels: Option<Arc<Pixels>>,
    problem: Option<String>,
    /// Counts the files being read, so that only the last one has an effect.
    reading: u64,
    is_loading: bool,
    /// What was shown before a new file, while it is being read.
    previous: Option<(Option<StoredTrace>, Option<Arc<Pixels>>)>,
    /// Where the image was grabbed, in map units.
    grabbed: Option<Vec2>,
}

impl TraceState {
    pub(crate) fn new(stored: Option<StoredTrace>) -> Self {
        Self { stored, ..Self::default() }
    }

    /// Moves the image with the elements of a resized map.
    pub(crate) fn shift(&mut self, offset: Vec2) {
        if let Some(stored) = &mut self.stored {
            (stored.x, stored.y) = (stored.x + offset.x, stored.y + offset.y);
        }
    }

    pub(crate) fn stored(&self) -> Option<StoredTrace> {
        self.stored.clone()
    }

    /// What the window draws above the map.
    pub(crate) fn shown(&self) -> Option<Trace> {
        let stored = self.stored.as_ref().filter(|stored| stored.visible)?;
        Some(Trace {
            pixels: self.pixels.clone()?,
            center: Vec2::new(stored.x, stored.y),
            scale: stored.scale,
            opacity: stored.opacity,
        })
    }
}

/// The trace image the original keeps in a map.
pub(crate) fn of_map(map: &MapFile) -> Option<StoredTrace> {
    let trace = map.header.trace_image.as_ref()?;
    Some(StoredTrace {
        file: trace.image.clone(),
        scale: trace.scale,
        opacity: trace.opacity,
        x: trace.position.x,
        y: trace.position.y,
        visible: map.world.trace_image_visible,
    })
}

/// What the library shows of the trace image.
#[derive(Debug, Clone, PartialEq)]
pub struct TraceInfo {
    /// Nothing without a trace image.
    pub file: Option<String>,
    pub scale: f64,
    pub opacity: f64,
    pub visible: bool,
    pub is_loading: bool,
    /// Why the image cannot be shown.
    pub problem: Option<String>,
}

fn read(file: &str) -> Result<Pixels, String> {
    let size = fs::metadata(file).map_err(|e| e.to_string())?.len();
    if size > MAX_TRACE_BYTES {
        return Err(format!("larger than {} MiB", MAX_TRACE_BYTES >> 20));
    }
    let bytes = fs::read(file).map_err(|e| e.to_string())?;
    decode_picture(&bytes).map_err(|e| e.to_string())
}

fn ranged(value: f64, (low, high): (f64, f64), default: f64) -> f64 {
    if value.is_finite() {
        value.clamp(low, high)
    } else {
        default
    }
}

impl Shared {
    /// Reads the file of the trace image in the background.
    pub(crate) fn load_trace(self: &Arc<Self>) {
        let (file, count) = {
            let mut state = lock(&self.state);
            let Some(file) = state.trace.stored.as_ref().map(|s| s.file.clone()) else { return };
            state.trace.reading += 1;
            state.trace.is_loading = true;
            (file, state.trace.reading)
        };
        let shared = Arc::downgrade(self);
        let work = move || {
            let read = read(&file);
            let Some(shared) = shared.upgrade() else { return };
            shared.change(|state| {
                if state.trace.reading != count {
                    return;
                }
                state.status.trace += 1;
                let trace = &mut state.trace;
                trace.is_loading = false;
                let previous = trace.previous.take();
                match read {
                    Ok(pixels) => {
                        trace.pixels = Some(Arc::new(pixels));
                        trace.problem = None;
                    }
                    Err(reason) => {
                        trace.problem = Some(format!("{file}: {reason}"));
                        // A new file that cannot be read leaves the one before; a known one stays,
                        // so that it can be found again.
                        if let Some((stored, pixels)) = previous {
                            (trace.stored, trace.pixels) = (stored, pixels);
                        } else {
                            trace.pixels = None;
                        }
                    }
                }
            });
        };
        if std::thread::Builder::new().name("macdraft-trace".into()).spawn(work).is_err() {
            let mut state = lock(&self.state);
            state.trace.is_loading = false;
            state.trace.problem = Some("the system refuses to start a thread".into());
        }
    }

    fn middle(&self) -> Vec2 {
        let world = &self.map().world;
        Vec2::new(f64::from(world.width), f64::from(world.height)) * (CELL * 0.5)
    }

    /// Changes the stored trace image, if there is one.
    fn change_trace(&self, change: impl FnOnce(&mut StoredTrace)) {
        self.change(|state| {
            if let Some(stored) = &mut state.trace.stored {
                change(stored);
                state.status.trace += 1;
            }
        });
    }
}

impl Session {
    pub fn trace(&self) -> TraceInfo {
        let state = lock(&self.shared.state);
        let trace = &state.trace;
        let stored = trace.stored.as_ref();
        TraceInfo {
            file: stored.map(|s| s.file.clone()),
            scale: stored.map_or(1.0, |s| s.scale),
            opacity: stored.map_or(0.5, |s| s.opacity),
            visible: stored.is_none_or(|s| s.visible),
            is_loading: trace.is_loading,
            problem: trace.problem.clone(),
        }
    }

    /// Shows a picture over the map, in its middle, with the scale and opacity used before.
    pub fn set_trace_file(&self, file: &str) {
        let middle = self.shared.middle();
        {
            let mut state = lock(&self.shared.state);
            let trace = &mut state.trace;
            if trace.previous.is_none() {
                trace.previous = Some((trace.stored.clone(), trace.pixels.clone()));
            }
            let known = trace.stored.as_ref();
            trace.stored = Some(StoredTrace {
                file: file.to_owned(),
                scale: known.map_or(1.0, |s| s.scale),
                opacity: known.map_or(0.5, |s| s.opacity),
                x: middle.x,
                y: middle.y,
                visible: true,
            });
        }
        self.shared.load_trace();
        self.shared.change(|state| state.status.trace += 1);
    }

    /// Between 0.1 and 10 map units per pixel of the image.
    pub fn set_trace_scale(&self, scale: f64) {
        self.shared.change_trace(|s| s.scale = ranged(scale, TRACE_SCALES, s.scale));
    }

    /// Changes the scale by a factor, around the middle of the image.
    pub fn scale_trace(&self, factor: f64) {
        self.shared.change_trace(|s| s.scale = ranged(s.scale * factor, TRACE_SCALES, s.scale));
    }

    pub fn set_trace_opacity(&self, opacity: f64) {
        self.shared.change_trace(|s| s.opacity = ranged(opacity, TRACE_OPACITIES, s.opacity));
    }

    /// Puts the image into the middle of the map.
    pub fn center_trace(&self) {
        let middle = self.shared.middle();
        self.shared.change_trace(|s| (s.x, s.y) = (middle.x, middle.y));
    }

    pub fn set_trace_visible(&self, visible: bool) {
        self.shared.change_trace(|s| s.visible = visible);
    }

    /// Shows or hides the image. Returns whether there is one.
    pub fn toggle_trace(&self) -> bool {
        let mut has_trace = false;
        self.shared.change_trace(|s| {
            s.visible = !s.visible;
            has_trace = true;
        });
        has_trace
    }

    pub fn remove_trace(&self) {
        self.shared.change(|state| {
            state.trace = TraceState { reading: state.trace.reading + 1, ..TraceState::default() };
            state.status.trace += 1;
        });
    }

    /// Takes hold of the image at a point of the window. Returns whether there is one to move.
    pub fn grab_trace(&self, at: Vec2) -> bool {
        let mut state = lock(&self.shared.state);
        let position = state.view.map_position(at);
        let trace = &mut state.trace;
        let is_shown = trace.stored.as_ref().is_some_and(|s| s.visible);
        trace.grabbed = is_shown.then_some(position);
        is_shown
    }

    /// Moves the grabbed image with the pointer.
    pub fn drag_trace(&self, at: Vec2) {
        self.shared.change(|state| {
            let position = state.view.map_position(at);
            let trace = &mut state.trace;
            let (Some(grabbed), Some(stored)) = (trace.grabbed, &mut trace.stored) else { return };
            let shift = position - grabbed;
            (stored.x, stored.y) = (stored.x + shift.x, stored.y + shift.y);
            trace.grabbed = Some(position);
        });
    }

    pub fn release_trace(&self) {
        lock(&self.shared.state).trace.grabbed = None;
    }
}
