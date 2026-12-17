//! Draws a scene, piece by piece into images or as a whole for a window.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use macdraft_core::scene::{Batch, Effect, GridStyle, ImageSizes as _, Scene, TerrainScene, CELL};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::Vec2;
use rayon::prelude::*;
use wgpu::util::DeviceExt;

use crate::gpu::{Gpu, GpuVertex, SAMPLES, TARGET_FORMAT};
use crate::images::{Images, Pixels};
use crate::textures::{Decoded, Key, Request, Textures};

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
        let image = |sample_count, usage| {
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
        };
        let attachment = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let readable = wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING;
        Self {
            width,
            height,
            samples: image(SAMPLES, attachment),
            resolved: image(1, attachment | readable),
        }
    }
}

/// What a pass draws besides the batches.
#[derive(Clone, Copy)]
enum Surroundings {
    /// Nothing: the picture stays transparent.
    None,
    /// Background around the map and paper below it. The map covers this part of the picture,
    /// given as left, top, width and height.
    Window([u32; 4]),
}

/// Buffers made from a scene.
struct Geometry {
    scene: Arc<Scene>,
    /// For each batch.
    keys: Vec<Key>,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    /// Largest size of an image pixel in map units decides how finely it is loaded.
    detail: HashMap<TextureRef, f64>,
    terrain: Option<Terrain>,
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

type Arrival = (Key, Decoded);

pub struct Renderer {
    gpu: Arc<Gpu>,
    images: Arc<Images>,
    options: RendererOptions,
    geometry: Geometry,
    view: wgpu::Buffer,
    view_groups: [wgpu::BindGroup; 2],
    target: Option<Target>,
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
            view_groups: [view_group(&gpu.mesh), view_group(&gpu.terrain)],
            geometry: Geometry::new(&gpu, scene, &images),
            view,
            target: None,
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
        self.geometry = Geometry::new(&self.gpu, scene, &self.images);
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
        self.geometry.scene.size
    }

    pub fn tile(&self) -> u32 {
        self.options.tile
    }

    fn resize(&mut self, width: u32, height: u32) {
        if self.target.as_ref().is_none_or(|t| (t.width, t.height) != (width, height)) {
            self.target = None;
            self.target = Some(Target::new(&self.gpu, width, height));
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
        let side = self.options.tile;
        assert!(width <= side && height <= side, "the piece is larger than a tile");
        self.resize(side, side);
        let scale = f64::from(ppi) / CELL;
        let origin = Vec2::new(f64::from(x), f64::from(y)) * (1.0 / scale);
        self.set_view(origin, scale, side, side);

        self.textures.begin();
        let terrain: Vec<Request> = self.geometry.terrain_requests(scale).collect();
        self.load(terrain);
        self.bind_terrain();
        let end = origin + Vec2::new(f64::from(width), f64::from(height)) * (1.0 / scale);
        let visible = self.geometry.visible(origin, end, true);
        let mut rest = &visible[..];
        let mut is_first = true;
        while is_first || !rest.is_empty() {
            let count = self.prepare(rest, scale);
            self.pass(&rest[..count], is_first, count == rest.len(), Surroundings::None);
            // Frees the memory of textures that were dropped.
            _ = self.gpu.device.poll(wgpu::PollType::wait_indefinitely());
            rest = &rest[count..];
            is_first = false;
        }
        match &self.target {
            Some(target) => self.read(target).map(|pixels| crop(pixels, side, width, height)),
            None => Err(RenderError::Device("no image to draw into".into())),
        }
    }

    /// Loads those textures that are not there or too coarse.
    fn load(&mut self, mut requests: Vec<Request>) {
        requests.retain(|r| self.textures.get(&r.key).is_none_or(|l| l.halvings > r.halvings));
        self.textures.load(&self.images, requests);
    }

    /// Loads textures for as many batches as fit into memory, at least for one.
    fn prepare(&mut self, batches: &[usize], scale: f64) -> usize {
        self.textures.begin();
        let workers = rayon::current_num_threads().max(2);
        let mut ready = 0;
        while ready < batches.len() {
            // Decoded images need memory too, so only a few are decoded at the same time.
            let mut wanted: Vec<Request> = Vec::new();
            let mut seen = HashSet::new();
            let mut upto = ready;
            for &batch in &batches[ready..] {
                let request = self.geometry.request(batch, scale);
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
                self.textures.touch(&self.geometry.keys[batch]);
            }
            ready = upto;
            if !self.textures.evict() {
                break;
            }
        }
        self.bind(&batches[..ready]);
        ready
    }

    fn bind(&mut self, batches: &[usize]) {
        for &batch in batches {
            let repeat = self.geometry.scene.batches[batch].repeat;
            self.textures.bind(&self.geometry.keys[batch], repeat);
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
        let size = self.geometry.scene.size;
        let end = origin + Vec2::new(f64::from(width), f64::from(height)) * (1.0 / scale);
        let (low, high) = (
            Vec2::new(origin.x.max(0.0), origin.y.max(0.0)),
            Vec2::new(end.x.min(size.x), end.y.min(size.y)),
        );
        let is_visible = low.x < high.x && low.y < high.y;
        let visible = if is_visible { self.geometry.visible(low, high, grid) } else { Vec::new() };

        self.textures.begin();
        let mut requests: Vec<Request> = self.geometry.terrain_requests(scale).collect();
        let mut seen: HashSet<Key> = requests.iter().map(|r| r.key.clone()).collect();
        for &batch in &visible {
            if !seen.contains(&self.geometry.keys[batch]) {
                let request = self.geometry.request(batch, scale);
                seen.insert(request.key.clone());
                requests.push(request);
            }
        }
        self.fit(&mut requests);
        let is_complete = self.request(&requests);

        let white = Request { key: Key::plain(None), effect: Effect::Plain, halvings: 0 };
        self.load(vec![white.clone()]);
        self.textures.bind(&white.key, false);
        self.bind(&visible);
        self.bind_terrain();
        let pixel = |value: f64, limit: u32| value.round().clamp(0.0, f64::from(limit)) as u32;
        let left = pixel((low.x - origin.x) * scale, width);
        let top = pixel((low.y - origin.y) * scale, height);
        let right = pixel((high.x - origin.x) * scale, width).max(left);
        let bottom = pixel((high.y - origin.y) * scale, height).max(top);
        let area = [left, top, right - left, bottom - top];
        self.pass(&visible, true, true, Surroundings::Window(area));
        _ = self.gpu.device.poll(wgpu::PollType::Poll);
        let this: &Self = self;
        let target = this.target.as_ref().expect("resize creates it");
        Frame { renderer: this, target, is_complete }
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

    fn bind_terrain(&mut self) {
        let Some(terrain) = &mut self.geometry.terrain else { return };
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

    fn pass(&self, batches: &[usize], is_first: bool, is_last: bool, around: Surroundings) {
        let Some(target) = &self.target else { return };
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        let samples = target.samples.create_view(&Default::default());
        let resolved = target.resolved.create_view(&Default::default());
        let background = match around {
            Surroundings::None => wgpu::Color::TRANSPARENT,
            Surroundings::Window(_) => {
                wgpu::Color { r: BACKGROUND, g: BACKGROUND, b: BACKGROUND, a: 1.0 }
            }
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &samples,
                    depth_slice: None,
                    resolve_target: is_last.then_some(&resolved),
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
            let geometry = &self.geometry;
            let use_mesh = |pass: &mut wgpu::RenderPass| {
                pass.set_pipeline(&self.gpu.mesh);
                pass.set_bind_group(0, &self.view_groups[0], &[]);
                pass.set_vertex_buffer(0, geometry.vertices.slice(..));
                pass.set_index_buffer(geometry.indices.slice(..), wgpu::IndexFormat::Uint32);
            };
            if let Surroundings::Window([left, top, width, height]) = around {
                pass.set_scissor_rect(left, top, width, height);
                if let Some(white) = self.textures.binding(&Key::plain(None), false) {
                    use_mesh(&mut pass);
                    pass.set_bind_group(1, white, &[]);
                    pass.draw_indexed(geometry.paper(), 0, 0..1);
                }
            }
            let terrain = geometry.terrain.as_ref().and_then(|t| t.group.as_ref());
            if let Some((_, group)) = terrain.filter(|_| is_first) {
                pass.set_pipeline(&self.gpu.terrain);
                pass.set_bind_group(0, &self.view_groups[1], &[]);
                pass.set_bind_group(1, group, &[]);
                pass.draw(0..4, 0..1);
            }
            use_mesh(&mut pass);
            for &index in batches {
                let batch = &geometry.scene.batches[index];
                if let Some(group) = self.textures.binding(&geometry.keys[index], batch.repeat) {
                    pass.set_bind_group(1, group, &[]);
                    pass.draw_indexed(batch.indices.clone(), 0, 0..1);
                }
            }
        }
        self.gpu.queue.submit([encoder.finish()]);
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
            .map(|v| GpuVertex { position: v.position, uv: v.uv, color: v.color, effect: [0.0; 4] })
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
            scene,
        }
    }

    /// Indices of the area below the map.
    fn paper(&self) -> std::ops::Range<u32> {
        let count = self.scene.indices.len() as u32;
        count..count + 6
    }

    /// Batches that touch a part of the map.
    fn visible(&self, low: Vec2, high: Vec2, grid: bool) -> Vec<usize> {
        let is_visible = |(_, batch): &(usize, &Batch)| {
            let [start, end] = batch.bounds;
            (grid || !matches!(batch.effect, Effect::Grid(_)))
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

impl Terrain {
    fn new(gpu: &Gpu, terrain: &TerrainScene, size: Vec2, images: &Images) -> Self {
        let mut uniform = vec![
            size.x as f32,
            size.y as f32,
            terrain.textures.len() as f32,
            f32::from(u8::from(terrain.smooth_blending)),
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

/// The upper left part of a square picture.
fn crop(mut pixels: Vec<u8>, side: u32, width: u32, height: u32) -> Vec<u8> {
    let (stride, row) = (side as usize * 4, width as usize * 4);
    for y in 0..height as usize {
        pixels.copy_within(y * stride..y * stride + row, y * row);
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
        Effect::Recolor(_) | Effect::RecolorPattern => [2.0, 0.0, 0.0, 0.0],
        Effect::Tile { column, row, recolor, worn } => {
            let flags = u8::from(*recolor) + 2 * u8::from(*worn);
            [6.0, f32::from(*column), f32::from(*row), f32::from(flags)]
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
