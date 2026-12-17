//! Puts two levels, the grid and a filter together (REQ-010, DEC-021).

use wgpu::util::DeviceExt;

use crate::gpu::{Gpu, LIGHT_FORMAT, SAMPLES, TARGET_FORMAT};
use crate::images::Pixels;

/// Standard deviation of the strongest blur in map units, 1/32 of a cell.
const MAX_BLUR: f64 = 8.0;
/// Samples on each side of a pixel. More are not visible, they only cost time.
const MAX_SAMPLES: f64 = 32.0;

/// Changes the colours of the whole picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    None,
    /// Bright shades of grey.
    Printer,
    /// Brown shades with darker edges.
    Sepia,
}

/// How a picture is put together. All numbers are shares from 0 to 1. They have an effect only with
/// a second level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Composition {
    /// Of the level below.
    pub brightness: f64,
    /// Of the level below.
    pub blur: f64,
    /// Of the level above, as a whole.
    pub opacity: f64,
    pub filter: Filter,
    /// Whether the level is lit by its lights and its ambient light (REQ-007).
    pub light: bool,
    /// The same for the level below.
    pub light_below: bool,
}

impl Default for Composition {
    fn default() -> Self {
        Self {
            brightness: 0.5,
            blur: 0.0,
            opacity: 1.0,
            filter: Filter::None,
            light: true,
            light_below: true,
        }
    }
}

impl Composition {
    /// Replaces impossible numbers.
    pub fn sanitized(self) -> Self {
        let share = |value: f64, default: f64| {
            if value.is_finite() {
                value.clamp(0.0, 1.0)
            } else {
                default
            }
        };
        let usual = Self::default();
        Self {
            brightness: share(self.brightness, usual.brightness),
            blur: share(self.blur, usual.blur),
            opacity: share(self.opacity, usual.opacity),
            ..self
        }
    }

    /// Standard deviation of the blur in pixels, nothing if it would not be visible.
    fn deviation(&self, scale: f64) -> Option<f64> {
        Some(self.blur * MAX_BLUR * scale).filter(|deviation| *deviation > 0.05)
    }

    /// Distance in pixels from which the blur takes colours.
    pub(crate) fn reach(&self, scale: f64) -> u32 {
        self.deviation(scale).map_or(0, |deviation| (3.0 * deviation).ceil() as u32 + 1)
    }
}

/// Where a picture lies. Lengths are in pixels.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Place {
    /// Left, top, right and bottom of the part that shows the map.
    pub map: [f32; 4],
    /// Left, top, width and height of the whole image.
    pub frame: [f32; 4],
    pub scale: f64,
    /// Colours around and below the map for a window.
    pub surroundings: Option<(f32, f32)>,
}

/// Pictures of the single levels, all of the same size.
pub(crate) struct Layers {
    pub width: u32,
    pub height: u32,
    pub above: wgpu::Texture,
    pub below: wgpu::Texture,
    /// What lies above the level and is not lit.
    pub overlay: wgpu::Texture,
    scratch: wgpu::Texture,
    pub light: Option<Light>,
}

/// Light that falls on a level.
pub(crate) struct Light {
    pub samples: wgpu::Texture,
    pub resolved: wgpu::Texture,
}

impl Layers {
    pub fn new(gpu: &Gpu, width: u32, height: u32, is_lit: bool) -> Self {
        let create = |format, sample_count, usage| {
            gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let readable = wgpu::TextureUsages::TEXTURE_BINDING;
        let image = || create(TARGET_FORMAT, 1, readable);
        let light = is_lit.then(|| Light {
            samples: create(LIGHT_FORMAT, SAMPLES, wgpu::TextureUsages::empty()),
            resolved: create(LIGHT_FORMAT, 1, readable),
        });
        Self {
            width,
            height,
            above: image(),
            below: image(),
            overlay: image(),
            scratch: image(),
            light,
        }
    }
}

impl Layers {
    pub fn level(&self, is_below: bool) -> &wgpu::Texture {
        if is_below {
            &self.below
        } else {
            &self.above
        }
    }

    pub fn light(&self) -> &Light {
        self.light.as_ref().expect("made for lit levels")
    }
}

pub(crate) struct Composer {
    blur: wgpu::RenderPipeline,
    light: wgpu::RenderPipeline,
    compose: wgpu::RenderPipeline,
    /// Stands for images that are not used.
    empty: wgpu::Texture,
}

impl Composer {
    pub fn new(gpu: &Gpu) -> Self {
        let shader = gpu.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("compose.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("compose.wgsl").into()),
        });
        let pipeline = |name| {
            gpu.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(name),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("compose_vertex"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(name),
                    compilation_options: Default::default(),
                    targets: &[Some(TARGET_FORMAT.into())],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            blur: pipeline("blur_fragment"),
            light: pipeline("light_fragment"),
            compose: pipeline("compose_fragment"),
            empty: gpu.texture(&[Pixels { width: 1, height: 1, data: vec![0; 4] }]),
        }
    }

    /// Lets the light fall on one of the levels. What lies above it is added without light.
    pub fn light(&self, gpu: &Gpu, layers: &mut Layers, is_below: bool, has_overlay: bool) {
        let Some(light) = &layers.light else { return };
        let level = layers.level(is_below);
        let overlay = if has_overlay { &layers.overlay } else { &self.empty };
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let images = [level, &light.resolved, overlay];
        draw(gpu, &mut encoder, &self.light, &[], &images, None, &layers.scratch);
        gpu.queue.submit([encoder.finish()]);
        let level = if is_below { &mut layers.below } else { &mut layers.above };
        std::mem::swap(level, &mut layers.scratch);
    }

    /// Writes the complete picture. The level below and the overlay are optional.
    pub fn run(
        &self,
        gpu: &Gpu,
        layers: &Layers,
        (has_below, has_overlay): (bool, bool),
        composition: &Composition,
        place: &Place,
        into: &wgpu::Texture,
    ) {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        if let Some(deviation) = composition.deviation(place.scale).filter(|_| has_below) {
            let reach = (3.0 * deviation).ceil();
            let step = (reach / MAX_SAMPLES).max(1.0);
            let count = (reach / step).ceil();
            let directions = [
                ([step as f32, 0.0], &layers.below, &layers.scratch),
                ([0.0, step as f32], &layers.scratch, &layers.below),
            ];
            for (direction, from, to) in directions {
                let mut uniform = place.map.to_vec();
                uniform.extend(direction);
                uniform.extend([count as f32, (deviation / step) as f32]);
                let sampler = wgpu::BindingResource::Sampler(&gpu.smooth);
                draw(gpu, &mut encoder, &self.blur, &uniform, &[from], Some(sampler), to);
            }
        }
        let opaque = |value: f32| [value, value, value, 1.0];
        let (background, paper) = match place.surroundings {
            Some((background, paper)) => (opaque(background), opaque(paper)),
            None => ([0.0; 4], [0.0; 4]),
        };
        let mut uniform = [place.map, place.frame, background, paper].concat();
        uniform.extend([
            composition.brightness as f32,
            // A single level is always complete.
            if has_below { composition.opacity as f32 } else { 1.0 },
            match composition.filter {
                Filter::None => 0.0,
                Filter::Printer => 1.0,
                Filter::Sepia => 2.0,
            },
            0.0,
        ]);
        let images = [
            if has_below { &layers.below } else { &self.empty },
            &layers.above,
            if has_overlay { &layers.overlay } else { &self.empty },
        ];
        draw(gpu, &mut encoder, &self.compose, &uniform, &images, None, into);
        gpu.queue.submit([encoder.finish()]);
    }
}

/// Fills a picture. First comes the uniform, if there is one, then the images and the sampler.
fn draw(
    gpu: &Gpu,
    encoder: &mut wgpu::CommandEncoder,
    pipeline: &wgpu::RenderPipeline,
    uniform: &[f32],
    images: &[&wgpu::Texture],
    sampler: Option<wgpu::BindingResource>,
    into: &wgpu::Texture,
) {
    let uniform = (!uniform.is_empty()).then(|| {
        gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        })
    });
    let views: Vec<_> = images.iter().map(|i| i.create_view(&Default::default())).collect();
    let mut resources: Vec<_> = uniform.iter().map(|u| u.as_entire_binding()).collect();
    resources.extend(views.iter().map(wgpu::BindingResource::TextureView));
    resources.extend(sampler);
    let entries: Vec<_> = resources
        .into_iter()
        .enumerate()
        .map(|(i, resource)| wgpu::BindGroupEntry { binding: i as u32, resource })
        .collect();
    let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
    });
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &into.create_view(&Default::default()),
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, &group, &[]);
    pass.draw(0..3, 0..1);
}
