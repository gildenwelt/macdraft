//! Draws a scene, piece by piece into images or as a whole for a window.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use macdraft_core::scene::{
    Assets as _, Batch, Effect, Falloff, GridStyle, Scene, ShoreDistance, Stage, TerrainScene, CELL,
};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::Vec2;
use rayon::prelude::*;
use wgpu::util::DeviceExt;

use crate::compose::{Composer, Composition, Filter, Layers, Place};
use crate::gpu::{Gpu, GpuVertex, SAMPLES, TARGET_FORMAT};
use crate::images::{Images, Pixels};
use crate::marks::{MarkPainter, Marks};
use crate::selection::{Selection, SelectionPainter};
use crate::textures::{Decoded, Key, Request, Textures};
use crate::trace::{Trace, TracePainter};

/// Stored colours around the map and below transparent parts of it.
const BACKGROUND: f64 = 0.16;
const PAPER: f32 = 0.8;

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("the graphics device failed: {0}")]
    Device(String),
}

#[derive(Debug, Clone, Copy)]
pub struct RendererOptions {
    /// Side of the largest piece that can be drawn at once, in pixels. Even.
    pub tile: u32,
    /// Memory for textures in bytes. A single larger texture is still loaded.
    pub budget: u64,
}

impl Default for RendererOptions {
    fn default() -> Self {
        Self { tile: 2048, budget: 2 << 30 }
    }
}

/// The part of the map that a window shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    /// Map position of the upper left corner.
    pub origin: Vec2,
    /// Pixels per map unit.
    pub scale: f64,
    /// Size of the window in pixels.
    pub width: u32,
    pub height: u32,
    /// Whether the grid is visible, if the scene has one.
    pub grid: bool,
    /// The part of the map that the user is choosing.
    pub selection: Option<Selection>,
}

/// A finished picture for a window, on the graphics card.
pub struct Frame<'a> {
    renderer: &'a Renderer,
    target: &'a Target,
    /// All textures have the needed resolution. Otherwise more are on their way.
    pub is_complete: bool,
}

impl Frame<'_> {
    pub fn size(&self) -> (u32, u32) {
        (self.target.width, self.target.height)
    }

    pub(crate) fn texture(&self) -> &wgpu::Texture {
        &self.target.resolved
    }

    /// Waits until the graphics card has finished the picture.
    pub fn finish(&self) -> Result<(), RenderError> {
        let wait = wgpu::PollType::wait_indefinitely();
        let result = self.renderer.gpu.device.poll(wait);
        result.map(drop).map_err(|e| RenderError::Device(e.to_string()))
    }

    /// Copies the picture into main memory, four bytes per pixel.
    pub fn read(&self) -> Result<Vec<u8>, RenderError> {
        self.renderer.read(self.target)
    }
}

/// Images to draw into.
struct Target {
    width: u32,
    height: u32,
    samples: wgpu::Texture,
    resolved: wgpu::Texture,
}

impl Target {
    fn new(gpu: &Gpu, width: u32, height: u32) -> Self {
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let samples = image(gpu, width, height, SAMPLES, usage);
        Self { width, height, samples, resolved: resolved_image(gpu, width, height) }
    }
}

fn resolved_image(gpu: &Gpu, width: u32, height: u32) -> wgpu::Texture {
    let readable = wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING;
    image(gpu, width, height, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | readable)
}

fn image(
    gpu: &Gpu,
    width: u32,
    height: u32,
    sample_count: u32,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count,
        dimension: wgpu::TextureDimension::D2,
        format: TARGET_FORMAT,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

/// Batches by the picture they belong to.
#[derive(Default)]
struct Parts {
    level: Vec<usize>,
    light: Vec<usize>,
    overlay: Vec<usize>,
}

/// What a pass draws besides the batches.
#[derive(Clone, Copy)]
enum Surroundings {
    /// Nothing: the picture stays transparent.
    None,
    /// Nothing, and only this part of the picture is used.
    Part([u32; 4]),
    /// Background around the map and paper below it. The map covers this part of the picture,
    /// given as left, top, width and height.
    Window([u32; 4]),
}

/// One of the pictures that a level consists of.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Picture {
    Level,
    Light,
    Overlay,
}

/// A part of the work for one picture.
struct Pass<'a> {
    geometry: &'a Geometry,
    batches: &'a [usize],
    is_first: bool,
    is_last: bool,
    picture: Picture,
    around: Surroundings,
    into: &'a wgpu::Texture,
}

/// Position of a geometry in the list of the renderer.
const ABOVE: usize = 0;
const BELOW: usize = 1;

/// Buffers made from a scene.
struct Geometry {
    scene: Arc<Scene>,
    /// For each batch.
    keys: Vec<Key>,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    /// Whether there is any light other than plain white.
    is_lit: bool,
    /// Largest size of an image pixel in map units decides how finely it is loaded.
    detail: HashMap<TextureRef, f64>,
    terrain: Option<Terrain>,
    water: Option<Water>,
}

/// Distances to the shore on the graphics card.
struct Water {
    uniform: wgpu::Buffer,
    distances: wgpu::TextureView,
}

struct Terrain {
    keys: Vec<Option<Key>>,
    uniform: wgpu::Buffer,
    weights: [wgpu::TextureView; 2],
    /// Stands for unused slots and for textures that are still being loaded.
    neutral: wgpu::TextureView,
    /// The bind group and the uploads it was made from.
    group: Option<(Vec<Option<u64>>, wgpu::BindGroup)>,
}

/// The view, for each pipeline.
struct ViewGroups {
    mesh: wgpu::BindGroup,
    light: wgpu::BindGroup,
    water: wgpu::BindGroup,
    terrain: wgpu::BindGroup,
}

type Arrival = (Key, Decoded);

pub struct Renderer {
    gpu: Arc<Gpu>,
    images: Arc<Images>,
    options: RendererOptions,
    /// The level and, if there is one, the level below it.
    geometries: Vec<Geometry>,
    composition: Composition,
    /// Corners of the whole image in map units. Without them it is the map.
    frame: Option<[Vec2; 2]>,
    composer: Option<Composer>,
    selection: Option<SelectionPainter>,
    marks: Marks,
    mark_painter: Option<MarkPainter>,
    trace: Option<Trace>,
    trace_painter: Option<TracePainter>,
    layers: Option<Layers>,
    view: wgpu::Buffer,
    view_groups: ViewGroups,
    target: Option<Target>,
    /// The picture before water is added, if there is any.
    behind: Option<wgpu::Texture>,
    textures: Textures,
    /// Textures being decoded in the background.
    pending: HashSet<Key>,
    arrivals: (Sender<Arrival>, Receiver<Arrival>),
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Renderer {
    pub fn new(
        gpu: Arc<Gpu>,
        scene: Arc<Scene>,
        images: Arc<Images>,
        options: RendererOptions,
    ) -> Self {
        let view = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let view_group = |pipeline: &wgpu::RenderPipeline| {
            gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: view.as_entire_binding() }],
            })
        };
        Self {
            view_groups: ViewGroups {
                mesh: view_group(&gpu.mesh),
                light: view_group(&gpu.light),
                water: view_group(&gpu.water),
                terrain: view_group(&gpu.terrain),
            },
            geometries: vec![Geometry::new(&gpu, scene, &images)],
            composition: Composition::default(),
            frame: None,
            composer: None,
            selection: None,
            marks: Marks::default(),
            mark_painter: None,
            trace: None,
            trace_painter: None,
            layers: None,
            view,
            target: None,
            behind: None,
            textures: Textures::new(gpu.clone(), options.budget),
            pending: HashSet::new(),
            arrivals: channel(),
            wake: Arc::new(|| ()),
            gpu,
            images,
            options,
        }
    }

    /// Sets what is called, on any thread, when a texture for `show` has arrived.
    pub fn on_arrival(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        self.wake = Arc::new(wake);
    }

    /// Replaces the scene with another one of the same map. Textures stay loaded.
    pub fn set_scene(&mut self, scene: Arc<Scene>) {
        if !Arc::ptr_eq(&self.geometries[ABOVE].scene, &scene) {
            self.geometries[ABOVE] = Geometry::new(&self.gpu, scene, &self.images);
        }
    }

    /// Sets the level that is visible below the other one.
    pub fn set_below(&mut self, scene: Option<Arc<Scene>>) {
        let known = self.geometries.get(BELOW).map(|geometry| &geometry.scene);
        if known.map(Arc::as_ptr) == scene.as_ref().map(Arc::as_ptr) {
            return;
        }
        self.geometries.truncate(BELOW);
        self.geometries.extend(scene.map(|s| Geometry::new(&self.gpu, s, &self.images)));
    }

    /// Sets what `show` draws above the picture.
    pub fn set_marks(&mut self, marks: Marks) {
        self.marks = marks;
    }

    /// Sets the picture that `show` draws above the map, below the marks (REQ-040).
    pub fn set_trace(&mut self, trace: Option<Trace>) {
        self.trace = trace;
    }

    pub fn set_composition(&mut self, composition: Composition) {
        self.composition = composition.sanitized();
    }

    /// Sets the corners of the image of which `draw` returns pieces.
    pub(crate) fn set_frame(&mut self, frame: [Vec2; 2]) {
        self.frame = Some(frame);
    }

    /// Whether a picture needs more than one step.
    fn is_composed(&self) -> bool {
        self.geometries.len() > BELOW
            || self.composition.filter != Filter::None
            || self.is_lit(ABOVE)
    }

    /// Whether light changes the picture of a level.
    fn is_lit(&self, level: usize) -> bool {
        let Composition { light, light_below, .. } = self.composition;
        let is_wanted = if level == ABOVE { light } else { light_below };
        is_wanted && self.geometries.get(level).is_some_and(|geometry| geometry.is_lit)
    }

    pub fn set_budget(&mut self, budget: u64) {
        self.textures.budget = budget;
    }

    /// Bytes used by textures at the moment.
    pub fn memory(&self) -> u64 {
        self.textures.memory
    }

    /// Images that exist but could not be read, with the reason.
    pub fn failed(&self) -> &BTreeMap<TextureRef, String> {
        &self.textures.failed
    }

    /// Size of the map in map units.
    pub fn map_size(&self) -> Vec2 {
        self.geometries[ABOVE].scene.size
    }

    pub fn tile(&self) -> u32 {
        self.options.tile
    }

    fn resize(&mut self, width: u32, height: u32) {
        if self.target.as_ref().is_none_or(|t| (t.width, t.height) != (width, height)) {
            self.target = None;
            self.target = Some(Target::new(&self.gpu, width, height));
            self.behind = None;
        }
        if self.geometries.iter().all(|geometry| geometry.water.is_none()) {
            self.behind = None;
        } else if self.behind.is_none() {
            self.behind = Some(resolved_image(&self.gpu, width, height));
        }
        if !self.is_composed() {
            self.layers = None;
            return;
        }
        let is_lit = self.is_lit(ABOVE) || self.is_lit(BELOW);
        let wanted = (width, height, is_lit);
        if self.layers.as_ref().is_none_or(|l| (l.width, l.height, l.light.is_some()) != wanted) {
            self.layers = None;
            self.layers = Some(Layers::new(&self.gpu, width, height, is_lit));
        }
        if self.composer.is_none() {
            self.composer = Some(Composer::new(&self.gpu));
        }
    }

    fn set_view(&self, origin: Vec2, scale: f64, width: u32, height: u32) {
        let mut uniform = [0.0_f32; 8];
        uniform[..6].copy_from_slice(&[
            origin.x as f32,
            origin.y as f32,
            scale as f32,
            0.0,
            width as f32,
            height as f32,
        ]);
        self.gpu.queue.write_buffer(&self.view, 0, bytemuck::cast_slice(&uniform));
    }

    /// Draws a piece of the map at a number of pixels per cell. The position is given in these
    /// pixels from the corner of the map. Waits for all textures. Returns four bytes per pixel,
    /// not premultiplied.
    pub fn draw(
        &mut self,
        ppi: u32,
        [x, y]: [u32; 2],
        [width, height]: [u32; 2],
    ) -> Result<Vec<u8>, RenderError> {
        let tile = self.options.tile;
        assert!(width <= tile && height <= tile, "the piece is larger than a tile");
        let scale = f64::from(ppi) / CELL;
        // The blur needs the surroundings of the piece.
        let has_below = self.geometries.len() > BELOW;
        let margin = if has_below { self.composition.reach(scale) } else { 0 };
        let side = tile + 2 * margin;
        self.resize(side, side);
        let start = Vec2::new(f64::from(x), f64::from(y)) - Vec2::new(1.0, 1.0) * f64::from(margin);
        let origin = start * (1.0 / scale);
        self.set_view(origin, scale, side, side);
        let size = Vec2::new(f64::from(width), f64::from(height));
        let end = origin + (size + Vec2::new(2.0, 2.0) * f64::from(margin)) * (1.0 / scale);

        self.textures.begin();
        if !self.is_composed() {
            let visible = self.geometries[ABOVE].visible(origin, end, |b| b.stage != Stage::Light);
            self.draw_picture(ABOVE, &visible, scale, Picture::Level, |r| {
                r.target().resolved.clone()
            });
        } else {
            let mut has_overlay = false;
            for level in (0..self.geometries.len()).rev() {
                let visible = self.geometries[level]
                    .visible(origin, end, |batch| level == ABOVE || !is_grid(batch));
                let Parts { level: batches, light, overlay } = self.parts(level, &visible);
                let into = |r: &Self| r.layers().level(level == BELOW).clone();
                self.draw_picture(level, &batches, scale, Picture::Level, into);
                has_overlay = !overlay.is_empty();
                if has_overlay {
                    let into = |r: &Self| r.layers().overlay.clone();
                    self.draw_picture(level, &overlay, scale, Picture::Overlay, into);
                }
                if self.is_lit(level) {
                    let into = |r: &Self| r.layers().light().resolved.clone();
                    self.draw_picture(level, &light, scale, Picture::Light, into);
                    self.light(level, has_overlay);
                }
            }
            let map = self.map_size();
            let pixel = |value: f64| value.clamp(0.0, f64::from(side)) as f32;
            let place = Place {
                map: [
                    pixel(-origin.x * scale),
                    pixel(-origin.y * scale),
                    pixel((map.x - origin.x) * scale),
                    pixel((map.y - origin.y) * scale),
                ],
                frame: self.frame_at(origin, scale),
                scale,
                surroundings: None,
            };
            self.compose(has_overlay, &place);
        }
        let pixels = self.read(self.target())?;
        Ok(crop(pixels, side, margin, width, height))
    }

    /// Draws one of the pictures of a level, in as many steps as the memory requires.
    fn draw_picture(
        &mut self,
        level: usize,
        batches: &[usize],
        scale: f64,
        picture: Picture,
        into: impl Fn(&Self) -> wgpu::Texture,
    ) {
        if picture == Picture::Level {
            let requests: Vec<Request> = self.geometries[level].terrain_requests(scale).collect();
            self.load(requests);
            self.bind_terrain(level);
        }
        let mut rest = batches;
        let mut is_first = true;
        while is_first || !rest.is_empty() {
            let count = self.prepare(level, rest, scale);
            self.pass(Pass {
                geometry: &self.geometries[level],
                batches: &rest[..count],
                is_first,
                is_last: count == rest.len(),
                picture,
                around: Surroundings::None,
                into: &into(self),
            });
            // Frees the memory of textures that were dropped.
            _ = self.gpu.device.poll(wgpu::PollType::wait_indefinitely());
            rest = &rest[count..];
            is_first = false;
        }
    }

    fn target(&self) -> &Target {
        self.target.as_ref().expect("resize creates it")
    }

    fn layers(&self) -> &Layers {
        self.layers.as_ref().expect("resize creates them")
    }

    /// Position of the whole image in a picture: left, top, width and height in pixels.
    fn frame_at(&self, origin: Vec2, scale: f64) -> [f32; 4] {
        let [low, high] = self.frame.unwrap_or([Vec2::new(0.0, 0.0), self.map_size()]);
        let (start, size) = ((low - origin) * scale, (high - low) * scale);
        [start.x as f32, start.y as f32, size.x.max(1.0) as f32, size.y.max(1.0) as f32]
    }

    /// Divides batches by the picture they belong to.
    fn parts(&self, level: usize, batches: &[usize]) -> Parts {
        let is_lit = self.is_lit(level);
        let mut parts = Parts::default();
        for &index in batches {
            match self.geometries[level].scene.batches[index].stage {
                Stage::Level => parts.level.push(index),
                Stage::Light if is_lit => parts.light.push(index),
                Stage::Light => {}
                // Without light there is no need for a picture of its own.
                Stage::Overlay if level == BELOW && !is_lit => parts.level.push(index),
                Stage::Overlay => parts.overlay.push(index),
            }
        }
        parts
    }

    /// Lets the light fall on a finished level. Texts of the level below become part of it.
    fn light(&mut self, level: usize, has_overlay: bool) {
        let composer = self.composer.as_ref().expect("resize creates it");
        let layers = self.layers.as_mut().expect("resize creates them");
        let is_below = level == BELOW;
        composer.light(&self.gpu, layers, is_below, is_below && has_overlay);
    }

    fn compose(&self, has_overlay: bool, place: &Place) {
        let composer = self.composer.as_ref().expect("resize creates it");
        let used = (self.geometries.len() > BELOW, has_overlay);
        let into = &self.target().resolved;
        composer.run(&self.gpu, self.layers(), used, &self.composition, place, into);
    }

    /// Loads those textures that are not there or too coarse.
    fn load(&mut self, mut requests: Vec<Request>) {
        requests.retain(|r| self.textures.get(&r.key).is_none_or(|l| l.halvings > r.halvings));
        self.textures.load(&self.images, requests);
    }

    /// Loads textures for as many batches as fit into memory, at least for one.
    fn prepare(&mut self, level: usize, batches: &[usize], scale: f64) -> usize {
        self.textures.begin();
        let workers = rayon::current_num_threads().max(2);
        let mut ready = 0;
        while ready < batches.len() {
            // Decoded images need memory too, so only a few are decoded at the same time.
            let mut wanted: Vec<Request> = Vec::new();
            let mut seen = HashSet::new();
            let mut upto = ready;
            for &batch in &batches[ready..] {
                let request = self.geometries[level].request(batch, scale);
                let loaded = self.textures.get(&request.key);
                if loaded.is_none_or(|l| l.halvings > request.halvings)
                    && seen.insert(request.key.clone())
                {
                    if wanted.len() == workers {
                        break;
                    }
                    wanted.push(request);
                }
                upto += 1;
            }
            self.textures.load(&self.images, wanted);
            for &batch in &batches[ready..upto] {
                self.textures.touch(&self.geometries[level].keys[batch]);
            }
            ready = upto;
            if !self.textures.evict() {
                break;
            }
        }
        self.bind(level, &batches[..ready]);
        ready
    }

    fn bind(&mut self, level: usize, batches: &[usize]) {
        for &batch in batches {
            let geometry = &self.geometries[level];
            self.textures.bind(&geometry.keys[batch], geometry.scene.batches[batch].repeat);
        }
    }

    /// Draws the visible part for a window at once, with the textures that are there. Better ones
    /// are loaded in the background.
    pub fn show(&mut self, viewport: &Viewport) -> Frame<'_> {
        let limit = self.gpu.max_side();
        let (width, height) = (viewport.width.clamp(1, limit), viewport.height.clamp(1, limit));
        self.resize(width, height);
        let Viewport { origin, scale, grid, .. } = *viewport;
        self.set_view(origin, scale, width, height);
        while let Ok((key, decoded)) = self.arrivals.1.try_recv() {
            self.pending.remove(&key);
            self.textures.insert(key, decoded);
        }

        // Nothing is visible outside the map.
        let size = self.geometries[ABOVE].scene.size;
        let end = origin + Vec2::new(f64::from(width), f64::from(height)) * (1.0 / scale);
        let (low, high) = (
            Vec2::new(origin.x.max(0.0), origin.y.max(0.0)),
            Vec2::new(end.x.min(size.x), end.y.min(size.y)),
        );
        let is_visible = low.x < high.x && low.y < high.y;
        let is_composed = self.is_composed();
        let visible: Vec<Vec<usize>> = self
            .geometries
            .iter()
            .enumerate()
            .map(|(level, geometry)| match is_visible {
                true => geometry.visible(low, high, |batch| match batch.effect {
                    Effect::Grid(_) => grid && level == ABOVE,
                    _ => batch.stage != Stage::Light || self.is_lit(level),
                }),
                false => Vec::new(),
            })
            .collect();

        self.textures.begin();
        let mut requests: Vec<Request> = Vec::new();
        let mut known: HashMap<Key, usize> = HashMap::new();
        for (geometry, visible) in self.geometries.iter().zip(&visible) {
            let batches = visible.iter().map(|&batch| geometry.request(batch, scale));
            for request in geometry.terrain_requests(scale).chain(batches) {
                // Both levels may need the same texture, the finer one is right for both.
                let at = *known.entry(request.key.clone()).or_insert(requests.len());
                match requests.get_mut(at) {
                    Some(known) => known.halvings = known.halvings.min(request.halvings),
                    None => requests.push(request),
                }
            }
        }
        self.fit(&mut requests);
        let is_complete = self.request(&requests);

        let white = Request { key: Key::plain(None), effect: Effect::Plain, halvings: 0 };
        self.load(vec![white.clone()]);
        self.textures.bind(&white.key, false);
        for (level, visible) in visible.iter().enumerate() {
            self.bind(level, visible);
            self.bind_terrain(level);
        }
        let pixel = |value: f64, limit: u32| value.round().clamp(0.0, f64::from(limit)) as u32;
        let left = pixel((low.x - origin.x) * scale, width);
        let top = pixel((low.y - origin.y) * scale, height);
        let right = pixel((high.x - origin.x) * scale, width).max(left);
        let bottom = pixel((high.y - origin.y) * scale, height).max(top);
        let area = [left, top, right - left, bottom - top];
        let pass = |r: &Self, level: usize, batches: &[usize], picture, around, into: &_| {
            let (is_first, is_last) = (true, true);
            let geometry = &r.geometries[level];
            r.pass(Pass { geometry, batches, is_first, is_last, picture, around, into });
        };
        if !is_composed {
            let around = Surroundings::Window(area);
            pass(self, ABOVE, &visible[ABOVE], Picture::Level, around, &self.target().resolved);
        } else {
            let around = Surroundings::Part(area);
            let mut has_overlay = false;
            for (level, visible) in visible.iter().enumerate().rev() {
                let Parts { level: batches, light, overlay } = self.parts(level, visible);
                let layers = self.layers();
                let into = layers.level(level == BELOW);
                pass(self, level, &batches, Picture::Level, around, into);
                has_overlay = !overlay.is_empty();
                if has_overlay {
                    pass(self, level, &overlay, Picture::Overlay, around, &layers.overlay);
                }
                if self.is_lit(level) {
                    pass(self, level, &light, Picture::Light, around, &layers.light().resolved);
                    self.light(level, has_overlay);
                }
            }
            let place = Place {
                map: [left as f32, top as f32, right as f32, bottom as f32],
                frame: self.frame_at(origin, scale),
                scale,
                surroundings: Some((BACKGROUND as f32, PAPER)),
            };
            self.compose(has_overlay, &place);
        }
        if let Some(trace) = &self.trace {
            let painter = self.trace_painter.get_or_insert_with(|| TracePainter::new(&self.gpu));
            let target = self.target.as_ref().expect("resize creates it");
            painter.draw(&self.gpu, trace, origin, scale, &target.resolved);
        }
        if !(self.marks.lines.is_empty() && self.marks.handles.is_empty()) {
            let painter = self.mark_painter.get_or_insert_with(|| MarkPainter::new(&self.gpu));
            let target = self.target.as_ref().expect("resize creates it");
            painter.draw(&self.gpu, &self.marks, origin, scale, &target.resolved);
        }
        if let Some(Selection { corners: [start, end], line }) = viewport.selection {
            let (start, end) = ((start - origin) * scale, (end - origin) * scale);
            let round = |value: f64| value.round() as f32;
            let area = [round(start.x), round(start.y), round(end.x), round(end.y)];
            let map = [left as f32, top as f32, right as f32, bottom as f32];
            let painter = self.selection.get_or_insert_with(|| SelectionPainter::new(&self.gpu));
            let target = self.target.as_ref().expect("resize creates it");
            painter.draw(&self.gpu, area, map, line as f32, &target.resolved);
        }
        _ = self.gpu.device.poll(wgpu::PollType::Poll);
        let this: &Self = self;
        Frame { renderer: this, target: this.target(), is_complete }
    }

    /// Makes textures coarser until all that are visible fit into memory together.
    fn fit(&self, requests: &mut [Request]) {
        while requests.iter().map(|r| r.estimate(&self.images)).sum::<u64>() > self.textures.budget
            && requests.iter().any(|r| r.halvings < 14)
        {
            for request in &mut *requests {
                request.halvings += 1;
            }
        }
    }

    /// Asks for textures in the background. Returns whether everything is there already.
    fn request(&mut self, requests: &[Request]) -> bool {
        for request in requests {
            self.textures.touch(&request.key);
        }
        // If dropping the others is not enough, finer textures than necessary are replaced.
        let is_tight = !self.textures.evict();
        let workers = rayon::current_num_threads().max(2);
        let mut is_complete = true;
        for request in requests {
            let loaded = self.textures.get(&request.key).map(|l| l.halvings);
            let is_coarse = loaded.is_none_or(|halvings| halvings > request.halvings);
            let is_wasteful = loaded.is_some_and(|halvings| halvings < request.halvings);
            let is_needed = is_coarse || (is_tight && is_wasteful);
            if !is_needed {
                continue;
            }
            is_complete &= !is_coarse;
            // What is not requested now follows with the next picture, if it is still visible.
            if self.pending.len() < workers && self.pending.insert(request.key.clone()) {
                let (images, sender) = (self.images.clone(), self.arrivals.0.clone());
                let (request, wake) = (request.clone(), self.wake.clone());
                let max_side = self.gpu.max_side();
                rayon::spawn(move || {
                    let decoded = request.decode(&images, max_side);
                    // Nobody is interested any more if the window is closed.
                    if sender.send((request.key, decoded)).is_ok() {
                        wake();
                    }
                });
            }
        }
        is_complete
    }

    fn bind_terrain(&mut self, level: usize) {
        let Some(terrain) = &mut self.geometries[level].terrain else { return };
        let loaded: Vec<_> = terrain
            .keys
            .iter()
            .map(|key| key.as_ref().and_then(|key| self.textures.get(key)))
            .collect();
        let ids: Vec<Option<u64>> = loaded.iter().map(|l| l.map(|l| l.id)).collect();
        if terrain.group.as_ref().is_some_and(|(made_from, _)| *made_from == ids) {
            return;
        }
        let gpu = &self.gpu;
        let mut resources = vec![
            terrain.uniform.as_entire_binding(),
            wgpu::BindingResource::Sampler(&gpu.smooth),
            wgpu::BindingResource::Sampler(&gpu.repeat),
        ];
        let views = loaded.iter().map(|l| l.map_or(&terrain.neutral, |l| &l.views[0]));
        let views = views.chain(std::iter::repeat(&terrain.neutral)).take(8);
        resources
            .extend(terrain.weights.iter().chain(views).map(wgpu::BindingResource::TextureView));
        let entries: Vec<_> = resources
            .into_iter()
            .enumerate()
            .map(|(i, resource)| wgpu::BindGroupEntry { binding: i as u32, resource })
            .collect();
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &gpu.terrain.get_bind_group_layout(1),
            entries: &entries,
        });
        terrain.group = Some((ids, group));
    }

    fn pass(&self, pass: Pass) {
        // Water needs the picture below it.
        let is_water = |index: &usize| {
            matches!(pass.geometry.scene.batches[*index].effect, Effect::Water { .. })
        };
        let first = pass.batches.iter().position(is_water);
        let behind = self.behind.as_ref().filter(|_| pass.picture == Picture::Level);
        let (Some(first), Some(behind)) = (first, behind) else { return self.part(&pass, None) };
        let (before, after) = pass.batches.split_at(first);
        self.part(&Pass { batches: before, is_last: false, ..pass }, Some(behind));
        self.part(&Pass { batches: after, is_first: false, ..pass }, None);
    }

    /// `copy` receives the picture as it is after this part.
    fn part(&self, pass: &Pass, copy: Option<&wgpu::Texture>) {
        let Pass { geometry, batches, is_first, is_last, picture, around, into } = *pass;
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        let samples = match picture {
            Picture::Light => &self.layers().light().samples,
            _ => &self.target().samples,
        };
        let samples = samples.create_view(&Default::default());
        let resolved = copy.unwrap_or(into).create_view(&Default::default());
        let background = match (picture, around) {
            (Picture::Light, _) => {
                let [r, g, b] = geometry.scene.ambient.map(f64::from);
                wgpu::Color { r, g, b, a: 1.0 }
            }
            (_, Surroundings::None | Surroundings::Part(_)) => wgpu::Color::TRANSPARENT,
            (_, Surroundings::Window(_)) => {
                wgpu::Color { r: BACKGROUND, g: BACKGROUND, b: BACKGROUND, a: 1.0 }
            }
        };
        let water = batches
            .iter()
            .any(|&i| matches!(geometry.scene.batches[i].effect, Effect::Water { .. }))
            .then(|| self.water_group(geometry))
            .flatten();
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &samples,
                    depth_slice: None,
                    resolve_target: (is_last || copy.is_some()).then_some(&resolved),
                    ops: wgpu::Operations {
                        load: if is_first {
                            wgpu::LoadOp::Clear(background)
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: if is_last { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store },
                    },
                })],
                ..Default::default()
            });
            let use_mesh = |pass: &mut wgpu::RenderPass| {
                let (pipeline, view) = match picture {
                    Picture::Light => (&self.gpu.light, &self.view_groups.light),
                    _ => (&self.gpu.mesh, &self.view_groups.mesh),
                };
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, view, &[]);
                pass.set_vertex_buffer(0, geometry.vertices.slice(..));
                pass.set_index_buffer(geometry.indices.slice(..), wgpu::IndexFormat::Uint32);
            };
            if let Surroundings::Part([left, top, width, height]) = around {
                pass.set_scissor_rect(left, top, width, height);
            }
            if let Surroundings::Window([left, top, width, height]) = around {
                pass.set_scissor_rect(left, top, width, height);
                let white = self.textures.binding(&Key::plain(None), false);
                if let Some(white) = white.filter(|_| is_first) {
                    use_mesh(&mut pass);
                    pass.set_bind_group(1, white, &[]);
                    pass.draw_indexed(geometry.paper(), 0, 0..1);
                }
            }
            let group = geometry.terrain.as_ref().and_then(|t| t.group.as_ref());
            if let Some((_, group)) = group.filter(|_| picture == Picture::Level && is_first) {
                pass.set_pipeline(&self.gpu.terrain);
                pass.set_bind_group(0, &self.view_groups.terrain, &[]);
                pass.set_bind_group(1, group, &[]);
                pass.draw(0..4, 0..1);
            }
            use_mesh(&mut pass);
            for &index in batches {
                let batch = &geometry.scene.batches[index];
                if let Effect::Water { .. } = batch.effect {
                    let Some(group) = &water else { continue };
                    pass.set_pipeline(&self.gpu.water);
                    pass.set_bind_group(0, &self.view_groups.water, &[]);
                    pass.set_bind_group(1, group, &[]);
                    pass.draw_indexed(batch.indices.clone(), 0, 0..1);
                    use_mesh(&mut pass);
                } else if let Some(group) =
                    self.textures.binding(&geometry.keys[index], batch.repeat)
                {
                    pass.set_bind_group(1, group, &[]);
                    pass.draw_indexed(batch.indices.clone(), 0, 0..1);
                }
            }
        }
        self.gpu.queue.submit([encoder.finish()]);
    }

    fn water_group(&self, geometry: &Geometry) -> Option<wgpu::BindGroup> {
        let (water, behind) = (geometry.water.as_ref()?, self.behind.as_ref()?);
        let behind = behind.create_view(&Default::default());
        let resources = [
            water.uniform.as_entire_binding(),
            wgpu::BindingResource::TextureView(&water.distances),
            wgpu::BindingResource::TextureView(&behind),
        ];
        let entries: Vec<_> = (0..)
            .zip(resources)
            .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
            .collect();
        Some(self.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.gpu.water.get_bind_group_layout(1),
            entries: &entries,
        }))
    }

    fn read(&self, frame: &Target) -> Result<Vec<u8>, RenderError> {
        let failed = |error: String| RenderError::Device(error);
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        let Target { width, height, .. } = *frame;
        let stride = row_bytes(width);
        let readback = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(stride) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            frame.resolved.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        self.gpu.queue.submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        readback.slice(..).map_async(wgpu::MapMode::Read, move |result| {
            _ = sender.send(result);
        });
        let wait = wgpu::PollType::wait_indefinitely();
        self.gpu.device.poll(wait).map_err(|e| failed(e.to_string()))?;
        let mapped = receiver.recv().map_err(|e| failed(e.to_string()))?;
        mapped.map_err(|e| failed(e.to_string()))?;
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
        {
            let data = readback.slice(..).get_mapped_range().map_err(|e| failed(e.to_string()))?;
            for row in data.chunks_exact(stride as usize).take(height as usize) {
                pixels.extend_from_slice(&row[..width as usize * 4]);
            }
        }
        readback.unmap();
        pixels.par_chunks_exact_mut(4).for_each(|pixel| {
            let alpha = u32::from(pixel[3]);
            if alpha != 0 && alpha != 255 {
                for channel in &mut pixel[..3] {
                    *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
                }
            }
        });
        Ok(pixels)
    }
}

impl Geometry {
    fn new(gpu: &Gpu, scene: Arc<Scene>, images: &Images) -> Self {
        let mut vertices: Vec<GpuVertex> = scene
            .vertices
            .iter()
            .map(|v| GpuVertex {
                position: v.position,
                uv: v.uv,
                color: v.color,
                effect: [0.0; 4],
                taper: v.taper,
            })
            .collect();
        for batch in &scene.batches {
            let effect = effect(&batch.effect);
            let range = batch.indices.start as usize..batch.indices.end as usize;
            for index in &scene.indices[range] {
                vertices[*index as usize].effect = effect;
            }
        }
        // The paper comes last.
        let first = vertices.len() as u32;
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            vertices.push(GpuVertex {
                position: [x * scene.size.x as f32, y * scene.size.y as f32],
                uv: [0.0; 2],
                color: [PAPER, PAPER, PAPER, 1.0],
                effect: [0.0; 4],
                taper: 1.0,
            });
        }
        let mut indices = scene.indices.clone();
        indices.extend([0, 1, 2, 2, 1, 3].map(|i| first + i));

        let mut detail: HashMap<TextureRef, f64> = HashMap::new();
        let mut note = |texture: &TextureRef, pixel_size: f64| {
            let largest = detail.entry(texture.clone()).or_default();
            *largest = largest.max(pixel_size);
        };
        for batch in &scene.batches {
            if let Some(texture) = &batch.texture {
                note(texture, batch.pixel_size);
            }
        }
        for texture in scene.terrain.iter().flat_map(|t| &t.textures).flatten() {
            note(texture, 1.0);
        }
        let buffer = |contents: &[u8], usage| {
            gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents,
                usage,
            })
        };
        Self {
            keys: scene.batches.iter().map(Key::new).collect(),
            vertices: buffer(bytemuck::cast_slice(&vertices), wgpu::BufferUsages::VERTEX),
            indices: buffer(bytemuck::cast_slice(&indices), wgpu::BufferUsages::INDEX),
            detail,
            terrain: scene.terrain.as_ref().map(|t| Terrain::new(gpu, t, scene.size, images)),
            water: scene.shore.as_ref().map(|shore| Water::new(gpu, shore)),
            is_lit: scene.ambient != [1.0; 3]
                || scene.batches.iter().any(|batch| batch.stage == Stage::Light),
            scene,
        }
    }

    /// Indices of the area below the map.
    fn paper(&self) -> std::ops::Range<u32> {
        let count = self.scene.indices.len() as u32;
        count..count + 6
    }

    /// Batches that touch a part of the map.
    fn visible(&self, low: Vec2, high: Vec2, wanted: impl Fn(&Batch) -> bool) -> Vec<usize> {
        let is_visible = |(_, batch): &(usize, &Batch)| {
            let [start, end] = batch.bounds;
            wanted(batch)
                && start.x <= high.x
                && end.x >= low.x
                && start.y <= high.y
                && end.y >= low.y
        };
        self.scene.batches.iter().enumerate().filter(is_visible).map(|(i, _)| i).collect()
    }

    /// Sizes larger than the output are never seen.
    fn halvings(&self, key: &Key, scale: f64) -> u32 {
        let detail = key.texture.as_ref().and_then(|t| self.detail.get(t)).copied().unwrap_or(1.0);
        let shown = detail * scale;
        if shown > 0.0 {
            (1.0 / shown).log2().floor().max(0.0) as u32
        } else {
            0
        }
    }

    fn request(&self, batch: usize, scale: f64) -> Request {
        let key = self.keys[batch].clone();
        let halvings = if key.texture.is_some() { self.halvings(&key, scale) } else { 0 };
        Request { key, effect: self.scene.batches[batch].effect, halvings }
    }

    fn terrain_requests(&self, scale: f64) -> impl Iterator<Item = Request> + '_ {
        let keys = self.terrain.iter().flat_map(|t| &t.keys).flatten();
        keys.map(move |key| Request {
            key: key.clone(),
            effect: Effect::Plain,
            halvings: self.halvings(key, scale),
        })
    }
}

impl Water {
    fn new(gpu: &Gpu, shore: &ShoreDistance) -> Self {
        let ShoreDistance { origin, spacing, width, height, pixels } = shore;
        let uniform = [origin.x as f32, origin.y as f32, *spacing as f32, 0.0];
        let pixels = Pixels { width: *width, height: *height, data: pixels.clone() };
        Self {
            uniform: gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(&uniform),
                usage: wgpu::BufferUsages::UNIFORM,
            }),
            distances: gpu.texture(&[pixels]).create_view(&Default::default()),
        }
    }
}

impl Terrain {
    fn new(gpu: &Gpu, terrain: &TerrainScene, size: Vec2, images: &Images) -> Self {
        let mut uniform = vec![
            size.x as f32,
            size.y as f32,
            terrain.textures.len() as f32,
            // 0 for smooth blending, else the width of the transition.
            if terrain.smooth_blending { 0.0 } else { terrain.transition.max(0.001) },
        ];
        for texture in &terrain.textures {
            // The size on the map is that of the original image.
            let full = texture.as_ref().and_then(|t| images.size(t));
            let (width, height) = full.unwrap_or((256, 256));
            let used = f32::from(u8::from(texture.is_some()));
            uniform.extend([width as f32, height as f32, used, 0.0]);
        }
        for _ in terrain.textures.len()..8 {
            uniform.extend([1.0, 1.0, 0.0, 0.0]);
        }
        let (width, height) = terrain.weight_size;
        let view = |pixels| gpu.texture(&[pixels]).create_view(&Default::default());
        let weights = |group: usize| {
            let data = terrain.weights.get(group).filter(|data| !data.is_empty());
            view(match data {
                Some(data) => Pixels { width, height, data: data.clone() },
                None => Pixels { width: 1, height: 1, data: vec![0; 4] },
            })
        };
        Self {
            keys: terrain.textures.iter().map(|t| t.clone().map(|t| Key::plain(Some(t)))).collect(),
            uniform: gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(&uniform),
                usage: wgpu::BufferUsages::UNIFORM,
            }),
            weights: [weights(0), weights(1)],
            neutral: view(Pixels { width: 1, height: 1, data: vec![150, 150, 150, 255] }),
            group: None,
        }
    }
}

fn is_grid(batch: &Batch) -> bool {
    matches!(batch.effect, Effect::Grid(_))
}

/// A part of a square picture, with the same distance from the left and from the top.
fn crop(mut pixels: Vec<u8>, side: u32, start: u32, width: u32, height: u32) -> Vec<u8> {
    let (stride, row) = (side as usize * 4, width as usize * 4);
    let start = start as usize;
    for y in 0..height as usize {
        let from = (start + y) * stride + start * 4;
        pixels.copy_within(from..from + row, y * row);
    }
    pixels.truncate(row * height as usize);
    pixels
}

/// Rows in buffers start at multiples of 256 bytes.
fn row_bytes(width: u32) -> u32 {
    (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
}

/// Number of the effect in the shader and its parameters.
fn effect(effect: &Effect) -> [f32; 4] {
    match effect {
        Effect::Plain => [0.0; 4],
        Effect::Silhouette => [1.0, 0.0, 0.0, 0.0],
        Effect::Recolor { opacity, .. } => [2.0, *opacity, 0.0, 0.0],
        Effect::RecolorPattern => [2.0, 1.0, 0.0, 0.0],
        Effect::Tile { column, row, sheet, recolor, worn } => {
            let flags = u8::from(*recolor) + 2 * u8::from(*worn);
            [6.0, f32::from(column + 16 * sheet.0), f32::from(row + 16 * sheet.1), f32::from(flags)]
        }
        Effect::Water { deep, blend, ripple } => {
            let pack = |high: u8, low: u8| f32::from(high) * 256.0 + f32::from(low);
            let ripple = f32::from(u8::from(*ripple));
            [pack(deep.r, deep.g), pack(deep.b, deep.a), *blend as f32, ripple]
        }
        Effect::Light(falloff) => {
            let number = match falloff {
                Falloff::Image => 0.0,
                Falloff::Soft => 1.0,
                Falloff::Point => 2.0,
                Falloff::Fragments => 3.0,
            };
            [0.0, number, 0.0, 0.0]
        }
        Effect::WallShadow => [3.0, 0.0, 0.0, 0.0],
        Effect::Outline => [4.0, 0.0, 0.0, 0.0],
        Effect::Grid(style) => {
            let number = match style {
                GridStyle::Narrow => 0.0,
                GridStyle::Thick => 1.0,
                GridStyle::Dashes => 2.0,
                GridStyle::Dots => 3.0,
            };
            [5.0, number, 0.0, 0.0]
        }
    }
}
