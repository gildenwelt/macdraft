//! Which part of the map a window shows (REQ-005). Lengths of the window are in screen pixels.

use macdraft_core::scene::CELL;
use macdraft_core::variant::Vec2;

/// Pixels per map unit. At 1 an image pixel of a pack fills one screen pixel.
const MAX_SCALE: f64 = 8.0;
/// Share of the window that the whole map fills.
const FILL: f64 = 0.96;

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    map: Vec2,
    window: Vec2,
    /// Map position in the middle of the window.
    center: Vec2,
    scale: f64,
    /// The map stays fitted to the window until the user moves it.
    is_fitted: bool,
}

impl View {
    /// Shows the whole map.
    pub fn new(map: Vec2) -> Self {
        let mut view = Self {
            map,
            window: Vec2::new(1.0, 1.0),
            center: map * 0.5,
            scale: 1.0,
            is_fitted: true,
        };
        view.fit();
        view
    }

    pub fn scale(&self) -> f64 {
        self.scale
    }

    pub fn window(&self) -> Vec2 {
        self.window
    }

    /// The middle of the window and the scale, or nothing if the whole map is fitted to the window.
    pub fn place(&self) -> Option<(Vec2, f64)> {
        (!self.is_fitted).then_some((self.center, self.scale))
    }

    /// Map position of the upper left corner.
    pub fn origin(&self) -> Vec2 {
        self.center - self.window * (0.5 / self.scale)
    }

    pub fn map_position(&self, at: Vec2) -> Vec2 {
        self.origin() + at * (1.0 / self.scale)
    }

    /// Position in cells, or nothing outside the map.
    pub fn cell(&self, at: Vec2) -> Option<Vec2> {
        let position = self.map_position(at);
        let is_inside =
            (0.0..self.map.x).contains(&position.x) && (0.0..self.map.y).contains(&position.y);
        is_inside.then(|| position * (1.0 / CELL))
    }

    fn fitting_scale(&self) -> f64 {
        let scale = (self.window.x / self.map.x).min(self.window.y / self.map.y) * FILL;
        if scale.is_finite() && scale > 0.0 {
            scale.min(MAX_SCALE)
        } else {
            1.0
        }
    }

    pub fn fit(&mut self) {
        self.center = self.map * 0.5;
        self.scale = self.fitting_scale();
        self.is_fitted = true;
    }

    pub fn resize(&mut self, width: f64, height: f64) {
        if !(width.is_finite() && height.is_finite()) {
            return;
        }
        self.window = Vec2::new(width.max(1.0), height.max(1.0));
        if self.is_fitted {
            self.fit();
        } else {
            self.limit();
        }
    }

    /// Restores a position, for example the one stored in a map.
    pub fn show(&mut self, center: Vec2, scale: f64) {
        if center.x.is_finite() && center.y.is_finite() && scale.is_finite() && scale > 0.0 {
            (self.center, self.scale, self.is_fitted) = (center, scale, false);
            self.limit();
        }
    }

    /// Moves the map by a distance in the window.
    pub fn pan(&mut self, by: Vec2) {
        self.show(self.center - by * (1.0 / self.scale), self.scale);
    }

    /// Changes the scale. The map stays in place at a point of the window.
    pub fn zoom(&mut self, factor: f64, at: Vec2) {
        self.zoom_to(self.scale * factor, at);
    }

    pub fn zoom_to(&mut self, scale: f64, at: Vec2) {
        if !(scale.is_finite() && scale > 0.0) {
            return;
        }
        let fixed = self.map_position(at);
        let scale = self.allowed(scale);
        self.show(fixed + (self.window * 0.5 - at) * (1.0 / scale), scale);
    }

    /// From half the size of the whole map in the window up to the maximum.
    fn allowed(&self, scale: f64) -> f64 {
        scale.clamp((self.fitting_scale() * 0.5).min(1.0), MAX_SCALE)
    }

    /// The middle of the window stays on the map, so the map cannot be lost.
    fn limit(&mut self) {
        self.scale = self.allowed(self.scale);
        self.center.x = self.center.x.clamp(0.0, self.map.x.max(0.0));
        self.center.y = self.center.y.clamp(0.0, self.map.y.max(0.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> View {
        let mut view = View::new(Vec2::new(2560.0, 1280.0));
        view.resize(1000.0, 800.0);
        view
    }

    fn assert_near(a: Vec2, b: Vec2) {
        assert!((a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() < 1e-6, "{a:?} {b:?}");
    }

    #[test]
    fn the_whole_map_fits_at_first_and_after_resizing() {
        let mut view = view();
        for (width, height) in [(1000.0, 800.0), (200.0, 900.0), (3.0, 1.0)] {
            view.resize(width, height);
            let (low, high) = (view.origin(), view.map_position(Vec2::new(width, height)));
            assert!(low.x <= 0.0 && low.y <= 0.0 && high.x >= 2560.0 && high.y >= 1280.0);
            assert_near(view.map_position(Vec2::new(width / 2.0, height / 2.0)), view.map * 0.5);
        }
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let mut view = view();
        let pointer = Vec2::new(620.0, 333.0);
        let before = view.map_position(pointer);
        for factor in [1.5, 2.0, 1.01, 0.5, 1.7] {
            view.zoom(factor, pointer);
            assert_near(view.map_position(pointer), before);
        }
    }

    #[test]
    fn the_scale_has_limits() {
        let mut view = view();
        let middle = Vec2::new(500.0, 400.0);
        view.zoom(1e9, middle);
        assert!(view.scale() >= 4.0);
        let largest = view.scale();
        view.zoom(1e-9, middle);
        assert!(view.scale() < 1000.0 / 2560.0);
        view.zoom_to(1.0, middle);
        assert_eq!(view.scale(), 1.0);
        assert!(largest.is_finite());
    }

    #[test]
    fn panning_follows_the_pointer_and_never_loses_the_map() {
        let mut view = view();
        view.zoom_to(1.0, Vec2::new(500.0, 400.0));
        let under = view.map_position(Vec2::new(100.0, 100.0));
        view.pan(Vec2::new(30.0, -20.0));
        assert_near(view.map_position(Vec2::new(130.0, 80.0)), under);
        view.pan(Vec2::new(1e12, -1e12));
        assert_near(view.map_position(Vec2::new(500.0, 400.0)), Vec2::new(0.0, 1280.0));
    }

    #[test]
    fn resizing_keeps_the_middle_after_moving() {
        let mut view = view();
        view.show(Vec2::new(700.0, 300.0), 2.0);
        view.resize(400.0, 100.0);
        assert_near(view.map_position(Vec2::new(200.0, 50.0)), Vec2::new(700.0, 300.0));
        assert_eq!(view.scale(), 2.0);
    }

    #[test]
    fn useless_numbers_change_nothing() {
        let mut view = view();
        let before = view.clone();
        view.zoom(f64::NAN, Vec2::new(1.0, 1.0));
        view.zoom(0.0, Vec2::new(1.0, 1.0));
        view.zoom(2.0, Vec2::new(f64::NAN, 1.0));
        view.pan(Vec2::new(f64::INFINITY, 0.0));
        view.show(Vec2::new(0.0, 0.0), -1.0);
        view.resize(f64::NAN, 5.0);
        assert_eq!(view, before);
    }

    #[test]
    fn positions_are_shown_in_cells() {
        let mut view = view();
        view.show(Vec2::new(512.0, 384.0), 1.0);
        assert_near(view.cell(Vec2::new(500.0, 400.0)).unwrap(), Vec2::new(2.0, 1.5));
        assert_eq!(view.cell(Vec2::new(-500.0, 400.0)), None);
    }
}
