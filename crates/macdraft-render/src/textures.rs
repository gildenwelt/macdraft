//! Textures on the graphics card: prepared for their effect, only as fine as needed, and within a
//! memory limit.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use macdraft_core::scene::{Assets as _, Batch, Effect};
use macdraft_core::texture::TextureRef;
use rayon::prelude::*;

use crate::gpu::Gpu;
use crate::images::{ImageError, Images, Pixels, Recolorable};

/// A texture and how it is prepared.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Key {
    pub texture: Option<TextureRef>,
    preparation: Preparation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Preparation {
    None,
    /// All recoloured objects of a pack share the same limits.
    Object,
    Pattern,
    /// Only the used part of a tileset with its columns and rows, and whether it is recoloured.
    Tiles((u8, u8), bool),
}

impl Key {
    pub fn new(batch: &Batch) -> Self {
        let preparation = match batch.effect {
            Effect::Recolor { .. } => Preparation::Object,
            Effect::RecolorPattern => Preparation::Pattern,
            Effect::Tile { sheet, recolor, .. } => Preparation::Tiles(sheet, recolor),
            _ => Preparation::None,
        };
        Self { texture: batch.texture.clone(), preparation }
    }

    pub fn plain(texture: Option<TextureRef>) -> Self {
        Self { texture, preparation: Preparation::None }
    }
}

const TILE_SIDE: u32 = 256;

/// Size in pixels of the used part of a tileset.
fn sheet_size((columns, rows): (u8, u8)) -> (u32, u32) {
    (u32::from(columns) * TILE_SIDE, u32::from(rows) * TILE_SIDE)
}

/// A texture that is needed, and how often its size is halved before it is uploaded.
#[derive(Debug, Clone)]
pub(crate) struct Request {
    pub key: Key,
    pub effect: Effect,
    pub halvings: u32,
}

/// Prepared image sizes, the largest first; the second list is only for recolouring.
pub(crate) struct Decoded {
    levels: [Vec<Pixels>; 2],
    halvings: u32,
    problem: Option<ImageError>,
}

impl Request {
    pub fn decode(&self, images: &Images, max_side: u32) -> Decoded {
        let shrink = |image| levels(image, self.halvings, max_side);
        let empty = || vec![Pixels { width: 1, height: 1, data: vec![0; 4] }];
        let mut image = match &self.key.texture {
            None => {
                return Decoded {
                    levels: [vec![Pixels::white()], empty()],
                    halvings: 0,
                    problem: None,
                }
            }
            Some(texture) => match images.decode(texture) {
                Ok(image) => image,
                Err(problem) => {
                    let mut image = Pixels::placeholder();
                    if let Effect::Tile { sheet, .. } = self.effect {
                        image = image.window(sheet_size(sheet));
                    }
                    let levels = [shrink(image), empty()];
                    return Decoded { levels, halvings: self.halvings, problem: Some(problem) };
                }
            },
        };
        let is_recolored = match self.effect {
            Effect::Tile { sheet, recolor, .. } => {
                // Before shrinking, so that all sizes have the same borders between tiles.
                image = image.window(sheet_size(sheet));
                recolor
            }
            Effect::Recolor { .. } | Effect::RecolorPattern => true,
            _ => false,
        };
        let levels = if is_recolored {
            let Recolorable { base, share } = Recolorable::new(image, &self.effect);
            [shrink(base), shrink(share)]
        } else {
            [shrink(image), empty()]
        };
        Decoded { levels, halvings: self.halvings, problem: None }
    }

    /// Memory the texture will need, without decoding it.
    pub fn estimate(&self, images: &Images) -> u64 {
        let Some(texture) = &self.key.texture else { return 4 };
        let (mut width, mut height) = images.size(texture).unwrap_or((64, 64));
        let copies = match self.key.preparation {
            Preparation::None => 1,
            Preparation::Object | Preparation::Pattern => 2,
            Preparation::Tiles(sheet, recolor) => {
                (width, height) = sheet_size(sheet);
                1 + u64::from(recolor)
            }
        };
        let side = |length: u32| u64::from((length >> self.halvings.min(31)).max(1));
        // All smaller sizes together need another third.
        side(width) * side(height) * 4 * 4 / 3 * copies
    }
}

/// Returns all sizes of an image that are needed. Those larger than the output are never seen.
fn levels(mut image: Pixels, mut halvings: u32, max_side: u32) -> Vec<Pixels> {
    while halvings > 0 || image.width > max_side || image.height > max_side {
        if image.width == 1 && image.height == 1 {
            break;
        }
        image = image.halved();
        halvings = halvings.saturating_sub(1);
    }
    let mut levels = vec![image];
    while let Some(last) = levels.last().filter(|l| l.width > 1 || l.height > 1) {
        levels.push(last.halved());
    }
    levels
}

pub(crate) struct Loaded {
    /// Different for every upload.
    pub id: u64,
    pub halvings: u32,
    size: u64,
    used: u64,
    pub views: [wgpu::TextureView; 2],
    /// Bind groups with clamped and with repeated edges.
    bindings: [Option<wgpu::BindGroup>; 2],
}

pub(crate) struct Textures {
    gpu: Arc<Gpu>,
    pub budget: u64,
    loaded: HashMap<Key, Loaded>,
    pub memory: u64,
    clock: u64,
    last_id: u64,
    /// Images that exist but could not be read, with the reason.
    pub failed: BTreeMap<TextureRef, String>,
}

impl Textures {
    pub fn new(gpu: Arc<Gpu>, budget: u64) -> Self {
        Self {
            gpu,
            budget,
            loaded: HashMap::new(),
            memory: 0,
            clock: 0,
            last_id: 0,
            failed: BTreeMap::new(),
        }
    }

    /// Starts a new pass. Textures used in it are not dropped.
    pub fn begin(&mut self) {
        self.clock += 1;
    }

    pub fn get(&self, key: &Key) -> Option<&Loaded> {
        self.loaded.get(key)
    }

    pub fn touch(&mut self, key: &Key) {
        if let Some(loaded) = self.loaded.get_mut(key) {
            loaded.used = self.clock;
        }
    }

    /// Decodes the textures at the same time and waits for them.
    pub fn load(&mut self, images: &Images, requests: Vec<Request>) {
        let max_side = self.gpu.max_side();
        let decoded: Vec<_> =
            requests.par_iter().map(|request| request.decode(images, max_side)).collect();
        for (request, decoded) in requests.into_iter().zip(decoded) {
            self.insert(request.key, decoded);
        }
    }

    /// Uploads a texture, instead of a coarser or finer one that may be present.
    pub fn insert(&mut self, key: Key, decoded: Decoded) {
        let Decoded { levels, halvings, problem } = decoded;
        // Missing images are already known from the scene.
        if let (Some(texture), Some(problem)) = (&key.texture, problem) {
            if !matches!(problem, ImageError::Missing) {
                self.failed.insert(texture.clone(), problem.to_string());
            }
        }
        let size = levels.iter().flatten().map(|level| level.data.len() as u64).sum();
        let view = |levels: &Vec<Pixels>| self.gpu.texture(levels).create_view(&Default::default());
        let views = [view(&levels[0]), view(&levels[1])];
        self.memory += size;
        self.last_id += 1;
        let loaded = Loaded {
            id: self.last_id,
            halvings,
            size,
            used: self.clock,
            views,
            bindings: [None, None],
        };
        if let Some(old) = self.loaded.insert(key, loaded) {
            self.memory -= old.size;
        }
    }

    /// Drops textures that the current pass does not need, the oldest first, until the rest fits.
    /// Returns whether it does.
    pub fn evict(&mut self) -> bool {
        if self.memory <= self.budget {
            return true;
        }
        let mut old: Vec<(u64, Key)> = self
            .loaded
            .iter()
            .filter(|(_, loaded)| loaded.used < self.clock)
            .map(|(key, loaded)| (loaded.used, key.clone()))
            .collect();
        old.sort();
        for (_, key) in old {
            if self.memory <= self.budget {
                break;
            }
            self.memory -= self.loaded.remove(&key).map_or(0, |loaded| loaded.size);
        }
        self.memory <= self.budget
    }

    /// Makes sure that `binding` finds something, if the texture is loaded.
    pub fn bind(&mut self, key: &Key, repeat: bool) {
        let Some(loaded) = self.loaded.get_mut(key) else { return };
        let gpu = &self.gpu;
        let sampler = if repeat { &gpu.repeat } else { &gpu.clamp };
        let Loaded { views, bindings, .. } = loaded;
        bindings[usize::from(repeat)].get_or_insert_with(|| {
            let view = |i: usize| wgpu::BindingResource::TextureView(&views[i]);
            let sampler = wgpu::BindingResource::Sampler(sampler);
            gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &gpu.mesh.get_bind_group_layout(1),
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: view(0) },
                    wgpu::BindGroupEntry { binding: 1, resource: sampler },
                    wgpu::BindGroupEntry { binding: 2, resource: view(1) },
                ],
            })
        });
    }

    pub fn binding(&self, key: &Key, repeat: bool) -> Option<&wgpu::BindGroup> {
        self.loaded.get(key)?.bindings[usize::from(repeat)].as_ref()
    }
}
