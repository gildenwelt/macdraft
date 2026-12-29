//! Changing the size of a map (REQ-041). As in the original the map is built anew: the window
//! takes the new map as a whole, without a step to take back (DEC-050).

use macdraft_core::map::{resized, ResizeError, Sides};
use macdraft_core::scene::CELL;
use macdraft_core::variant::Vec2;

use crate::session::Session;

impl Session {
    /// The map with another size, as text. This window keeps showing the old map. The trace image
    /// moves with the elements, and the next window of the map starts with the whole map.
    pub fn resized(&self, sides: Sides) -> Result<String, ResizeError> {
        let text = resized(&self.shared.map(), sides)?;
        let offset = Vec2::new(f64::from(sides.left), f64::from(sides.top)) * CELL;
        self.shared.change(|state| {
            state.forget_place = true;
            state.trace.shift(offset);
            state.status.trace += 1;
        });
        Ok(text)
    }
}
