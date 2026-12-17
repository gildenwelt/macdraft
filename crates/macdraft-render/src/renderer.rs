//! Draws a scene, piece by piece, into images.

use std::collections::{BTreeMap, HashMap, HashSet};

use macdraft_core::scene::{Batch, Effect, GridStyle, Scene, TerrainScene, CELL};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::Vec2;
use rayon::prelude::*;
use wgpu::util::DeviceExt;

use crate::gpu::{Gpu, GpuVertex, SAMPLES, TARGET_FORMAT};
use crate::images::{ImageError, Images, Pixels, Recolorable};

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("the graphics device failed: {0}")]
    Device(String),
}

#[derive(Debug, Clone, Copy)]
pub struct RendererOptions {
    /// Pixels per cell.
    pub ppi: u32,
    /// Side of the largest piece that can be drawn at once, in pixels. Even.
    pub tile: u32,
    /// Memory for textures in bytes. A single larger texture is still loaded.
    pub budget: u64,
}

impl RendererOptions {
    pub fn new(ppi: u32) -> Self {
        Self { ppi, tile: 2048, budget: 2 << 30 }
    }
}

/// A texture and how it is prepared.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Key {
    texture: Option<TextureRef>,
    preparation: Preparation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Preparation {
    None,
    /// All recoloured objects of a pack share the same limits.
    Object,
    Pattern,
    /// Only the used part of a tileset, and whether it is recoloured.
    Tiles(bool),
}

impl Key {
    fn new(batch: &Batch) -> Self {
        let preparation = match batch.effect {
            Effect::Recolor(_) => Preparation::Object,
            Effect::RecolorPattern => Preparation::Pattern,
            Effect::Tile { recolor, .. } => Preparation::Tiles(recolor),
            _ => Preparation::None,
        };
        Self { texture: batch.texture.clone(), preparation }
    }
}

/// Four tiles of 256 pixels.
const TILESET_SIDE: u32 = 1024;

/// Prepared image sizes, the largest first; the second list is only for recolouring.
type Decoded = ([Vec<Pixels>; 2], Option<ImageError>);

struct Loaded {
    size: u64,
    used: u64,
    views: [wgpu::TextureView; 2],
    /// Bind groups with clamped and with repeated edges.
    bindings: [Option<wgpu::BindGroup>; 2],
}

struct TerrainBinding {
    group: wgpu::BindGroup,
}

pub struct Renderer<'a> {
    gpu: &'a Gpu,
    scene: &'a Scene,
    images: &'a Images<'a>,
    options: RendererOptions,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    view: wgpu::Buffer,
    view_groups: [wgpu::BindGroup; 2],
    target: wgpu::Texture,
    resolved: wgpu::Texture,
    readback: wgpu::Buffer,
    /// Smallest size of an image pixel in output pixels decides how finely it is loaded.
    detail: HashMap<TextureRef, f64>,
    textures: HashMap<Key, Loaded>,
    memory: u64,
    clock: u64,
    terrain: Option<TerrainBinding>,
    /// Images that exist but could not be read, with the reason.
    pub failed: BTreeMap<TextureRef, String>,
}

impl<'a> Renderer<'a> {
    pub fn new(
        gpu: &'a Gpu,
        scene: &'a Scene,
        images: &'a Images<'a>,
        options: RendererOptions,
    ) -> Self {
        let device = &gpu.device;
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
        let buffer = |contents: &[u8], usage| {
            // Empty buffers are not allowed.
            let contents = if contents.is_empty() { &[0; 64] } else { contents };
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents,
                usage,
            })
        };
        let view = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let view_group = |pipeline: &wgpu::RenderPipeline| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: view.as_entire_binding() }],
            })
        };
        let side = options.tile;
        let image = |sample_count, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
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
        let mut detail: HashMap<TextureRef, f64> = HashMap::new();
        for batch in &scene.batches {
            if let Some(texture) = &batch.texture {
                let largest = detail.entry(texture.clone()).or_default();
                *largest = largest.max(batch.pixel_size);
            }
        }
        for texture in scene.terrain.iter().flat_map(|t| &t.textures).flatten() {
            let largest = detail.entry(texture.clone()).or_default();
            *largest = largest.max(1.0);
        }
        let mut renderer = Self {
            gpu,
            scene,
            images,
            options,
            vertices: buffer(bytemuck::cast_slice(&vertices), wgpu::BufferUsages::VERTEX),
            indices: buffer(bytemuck::cast_slice(&scene.indices), wgpu::BufferUsages::INDEX),
            view_groups: [view_group(&gpu.mesh), view_group(&gpu.terrain)],
            view,
            target: image(SAMPLES, attachment),
            resolved: image(1, attachment | wgpu::TextureUsages::COPY_SRC),
            readback: device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: u64::from(row_bytes(side)) * u64::from(side),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
            detail,
            textures: HashMap::new(),
            memory: 0,
            clock: 0,
            terrain: None,
            failed: BTreeMap::new(),
        };
        renderer.terrain = scene.terrain.as_ref().map(|terrain| renderer.bind_terrain(terrain));
        renderer
    }

    /// Size of the map in map units.
    pub fn map_size(&self) -> Vec2 {
        self.scene.size
    }

    pub fn tile(&self) -> u32 {
        self.options.tile
    }

    /// Output pixels per map unit.
    fn scale(&self) -> f64 {
        f64::from(self.options.ppi) / CELL
    }

    /// Draws a piece of the map. The position is given in output pixels from the corner of the
    /// map. Returns four bytes per pixel, not premultiplied.
    pub fn draw(
        &mut self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, RenderError> {
        let side = self.options.tile;
        assert!(width <= side && height <= side, "the piece is larger than a tile");
        let scale = self.scale();
        let origin = Vec2::new(f64::from(x), f64::from(y)) * (1.0 / scale);
        let view = [origin.x as f32, origin.y as f32, scale as f32, 0.0, side as f32, side as f32];
        let mut uniform = [0.0_f32; 8];
        uniform[..6].copy_from_slice(&view);
        self.gpu.queue.write_buffer(&self.view, 0, bytemuck::cast_slice(&uniform));

        let end = origin + Vec2::new(f64::from(width), f64::from(height)) * (1.0 / scale);
        let is_visible = |batch: &&Batch| {
            let [low, high] = batch.bounds;
            low.x <= end.x && high.x >= origin.x && low.y <= end.y && high.y >= origin.y
        };
        let visible: Vec<&Batch> = self.scene.batches.iter().filter(is_visible).collect();
        let mut rest = &visible[..];
        let mut is_first = true;
        while is_first || !rest.is_empty() {
            let count = self.prepare(rest);
            self.pass(&rest[..count], is_first, count == rest.len());
            rest = &rest[count..];
            is_first = false;
        }
        self.read(width, height)
    }

    /// Loads textures for as many batches as fit into memory, at least for one.
    fn prepare(&mut self, batches: &[&Batch]) -> usize {
        self.clock += 1;
        let workers = rayon::current_num_threads().max(2);
        let mut ready = 0;
        while ready < batches.len() {
            // Decoded images need memory too, so only a few are decoded at the same time.
            let mut wanted: Vec<(Key, &Batch)> = Vec::new();
            let mut seen = HashSet::new();
            let mut upto = ready;
            for batch in &batches[ready..] {
                let key = Key::new(batch);
                if !self.textures.contains_key(&key) && seen.insert(key.clone()) {
                    if wanted.len() == workers {
                        break;
                    }
                    wanted.push((key, batch));
                }
                upto += 1;
            }
            let decoded: Vec<_> =
                wanted.par_iter().map(|(_, batch)| self.decode_for(batch)).collect();
            for ((key, _), (levels, problem)) in wanted.into_iter().zip(decoded) {
                if let (Some(texture), Some(problem)) = (&key.texture, problem) {
                    self.note(texture, &problem);
                }
                self.insert(key, &levels);
            }
            for batch in &batches[ready..upto] {
                if let Some(loaded) = self.textures.get_mut(&Key::new(batch)) {
                    loaded.used = self.clock;
                }
            }
            ready = upto;
            if self.memory > self.options.budget {
                self.evict();
                if self.memory > self.options.budget {
                    break;
                }
            }
        }
        for batch in &batches[..ready] {
            self.bind(batch);
        }
        ready
    }

    /// Drops textures that the current pass does not need, the oldest first.
    fn evict(&mut self) {
        let mut old: Vec<(u64, Key)> = self
            .textures
            .iter()
            .filter(|(_, loaded)| loaded.used < self.clock)
            .map(|(key, loaded)| (loaded.used, key.clone()))
            .collect();
        old.sort();
        for (_, key) in old {
            if self.memory <= self.options.budget {
                break;
            }
            self.memory -= self.textures.remove(&key).map_or(0, |loaded| loaded.size);
        }
    }

    fn decode_for(&self, batch: &Batch) -> Decoded {
        let (mut image, problem) = self.load(batch.texture.as_ref());
        let is_recolored = match batch.effect {
            Effect::Tile { recolor, .. } => {
                // Before shrinking, so that all sizes have the same borders between tiles.
                image = image.window(TILESET_SIDE);
                recolor
            }
            Effect::Recolor(_) | Effect::RecolorPattern => true,
            _ => false,
        };
        let levels = if is_recolored && problem.is_none() {
            let Recolorable { base, share } = Recolorable::new(image, &batch.effect);
            let texture = batch.texture.as_ref();
            [self.levels(texture, base), self.levels(texture, share)]
        } else {
            let empty = Pixels { width: 1, height: 1, data: vec![0; 4] };
            [self.levels(batch.texture.as_ref(), image), vec![empty]]
        };
        (levels, problem)
    }

    /// Remembers why an image cannot be read. Missing ones are already known from the scene.
    fn note(&mut self, texture: &TextureRef, problem: &ImageError) {
        if !matches!(problem, ImageError::Missing) {
            self.failed.insert(texture.clone(), problem.to_string());
        }
    }

    fn load(&self, texture: Option<&TextureRef>) -> (Pixels, Option<ImageError>) {
        let Some(texture) = texture else { return (Pixels::white(), None) };
        match self.images.decode(texture) {
            Ok(image) => (image, None),
            Err(error) => (Pixels::placeholder(), Some(error)),
        }
    }

    /// Returns all sizes of an image that are needed.
    fn levels(&self, texture: Option<&TextureRef>, mut image: Pixels) -> Vec<Pixels> {
        // Sizes larger than the output are never seen.
        let shown = texture.and_then(|t| self.detail.get(t)).copied().unwrap_or(1.0) * self.scale();
        let mut spare =
            if shown > 0.0 { (1.0 / shown).log2().floor().max(0.0) } else { 0.0 } as u32;
        let limit = self.gpu.max_side();
        while spare > 0 || image.width > limit || image.height > limit {
            if image.width == 1 && image.height == 1 {
                break;
            }
            image = image.halved();
            spare = spare.saturating_sub(1);
        }
        let mut levels = vec![image];
        while let Some(last) = levels.last().filter(|l| l.width > 1 || l.height > 1) {
            levels.push(last.halved());
        }
        levels
    }

    fn insert(&mut self, key: Key, levels: &[Vec<Pixels>; 2]) {
        let size = levels.iter().flatten().map(|level| level.data.len() as u64).sum();
        let view = |levels: &Vec<Pixels>| self.gpu.texture(levels).create_view(&Default::default());
        let views = [view(&levels[0]), view(&levels[1])];
        self.memory += size;
        let loaded = Loaded { size, used: self.clock, views, bindings: [None, None] };
        self.textures.insert(key, loaded);
    }

    fn bind(&mut self, batch: &Batch) {
        let Some(loaded) = self.textures.get_mut(&Key::new(batch)) else { return };
        let gpu = self.gpu;
        let sampler = if batch.repeat { &gpu.repeat } else { &gpu.clamp };
        loaded.bindings[usize::from(batch.repeat)].get_or_insert_with(|| {
            gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &gpu.mesh.get_bind_group_layout(1),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&loaded.views[0]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&loaded.views[1]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                ],
            })
        });
    }

    fn pass(&self, batches: &[&Batch], is_first: bool, is_last: bool) {
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        let target = self.target.create_view(&Default::default());
        let resolved = self.resolved.create_view(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
                    depth_slice: None,
                    resolve_target: is_last.then_some(&resolved),
                    ops: wgpu::Operations {
                        load: if is_first {
                            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: if is_last { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store },
                    },
                })],
                ..Default::default()
            });
            if let Some(terrain) = self.terrain.as_ref().filter(|_| is_first) {
                pass.set_pipeline(&self.gpu.terrain);
                pass.set_bind_group(0, &self.view_groups[1], &[]);
                pass.set_bind_group(1, &terrain.group, &[]);
                pass.draw(0..4, 0..1);
            }
            pass.set_pipeline(&self.gpu.mesh);
            pass.set_bind_group(0, &self.view_groups[0], &[]);
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
            for batch in batches {
                let loaded = self.textures.get(&Key::new(batch));
                let binding = loaded.and_then(|l| l.bindings[usize::from(batch.repeat)].as_ref());
                if let Some(binding) = binding {
                    pass.set_bind_group(1, binding, &[]);
                    pass.draw_indexed(batch.indices.clone(), 0, 0..1);
                }
            }
        }
        self.gpu.queue.submit([encoder.finish()]);
        // Frees the memory of textures that were dropped.
        _ = self.gpu.device.poll(wgpu::PollType::wait_indefinitely());
    }

    fn read(&self, width: u32, height: u32) -> Result<Vec<u8>, RenderError> {
        let failed = |error: String| RenderError::Device(error);
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        let stride = row_bytes(self.options.tile);
        encoder.copy_texture_to_buffer(
            self.resolved.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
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
        self.readback.slice(..).map_async(wgpu::MapMode::Read, move |result| {
            _ = sender.send(result);
        });
        let wait = wgpu::PollType::wait_indefinitely();
        self.gpu.device.poll(wait).map_err(|e| failed(e.to_string()))?;
        let mapped = receiver.recv().map_err(|e| failed(e.to_string()))?;
        mapped.map_err(|e| failed(e.to_string()))?;
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
        {
            let data =
                self.readback.slice(..).get_mapped_range().map_err(|e| failed(e.to_string()))?;
            for row in data.chunks_exact(stride as usize).take(height as usize) {
                pixels.extend_from_slice(&row[..width as usize * 4]);
            }
        }
        self.readback.unmap();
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

    /// Terrain textures stay loaded: they are visible almost everywhere.
    fn bind_terrain(&mut self, terrain: &TerrainScene) -> TerrainBinding {
        let gpu = self.gpu;
        let decoded: Vec<_> = terrain
            .textures
            .par_iter()
            .map(|texture| {
                let (image, problem) = self.load(texture.as_ref());
                (self.levels(texture.as_ref(), image), problem)
            })
            .collect();
        let mut views = Vec::new();
        let mut uniform = vec![
            self.scene.size.x as f32,
            self.scene.size.y as f32,
            terrain.textures.len() as f32,
            f32::from(u8::from(terrain.smooth_blending)),
        ];
        for (texture, (levels, problem)) in terrain.textures.iter().zip(decoded) {
            // The size on the map is that of the original image.
            let full = texture
                .as_ref()
                .and_then(|t| macdraft_core::scene::ImageSizes::size(self.images, t));
            let (width, height) = full.unwrap_or((256, 256));
            let used = f32::from(u8::from(texture.is_some()));
            uniform.extend([width as f32, height as f32, used, 0.0]);
            views.push(gpu.texture(&levels).create_view(&Default::default()));
            if let (Some(texture), Some(problem)) = (texture, problem) {
                self.note(texture, &problem);
            }
        }
        while views.len() < 8 {
            uniform.extend([1.0, 1.0, 0.0, 0.0]);
            views.push(gpu.texture(&[Pixels::white()]).create_view(&Default::default()));
        }
        let (width, height) = terrain.weight_size;
        let weights = |group: usize| {
            let data = terrain.weights.get(group).filter(|data| !data.is_empty());
            let pixels = match data {
                Some(data) => Pixels { width, height, data: data.clone() },
                None => Pixels { width: 1, height: 1, data: vec![0; 4] },
            };
            gpu.texture(&[pixels]).create_view(&Default::default())
        };
        let weights = [weights(0), weights(1)];
        let buffer = gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let mut resources = vec![
            buffer.as_entire_binding(),
            wgpu::BindingResource::Sampler(&gpu.smooth),
            wgpu::BindingResource::Sampler(&gpu.repeat),
        ];
        resources.extend(weights.iter().chain(&views).map(wgpu::BindingResource::TextureView));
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
        TerrainBinding { group }
    }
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
