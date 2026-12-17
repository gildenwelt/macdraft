//! Graphics device and everything that does not depend on a map.

use crate::images::Pixels;

pub const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Smooths the edges of areas and strips.
pub const SAMPLES: u32 = 4;
/// Light may be stronger than 1.
pub const LIGHT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[derive(Debug, thiserror::Error)]
pub enum GpuError {
    #[error("no suitable graphics device was found: {0}")]
    NoAdapter(#[from] wgpu::RequestAdapterError),
    #[error("the graphics device cannot be used: {0}")]
    NoDevice(#[from] wgpu::RequestDeviceError),
    #[error("the graphics device cannot draw into this window")]
    NoWindow,
}

pub struct Gpu {
    instance: wgpu::Instance,
    pub(crate) adapter: wgpu::Adapter,
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    pub(crate) mesh: wgpu::RenderPipeline,
    pub(crate) terrain: wgpu::RenderPipeline,
    pub(crate) water: wgpu::RenderPipeline,
    /// Adds up light. Accepts the same textures as `mesh`.
    pub(crate) light: wgpu::RenderPipeline,
    pub(crate) repeat: wgpu::Sampler,
    pub(crate) clamp: wgpu::Sampler,
    /// Without mipmaps, for terrain weights.
    pub(crate) smooth: wgpu::Sampler,
    pub name: String,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuVertex {
    pub position: [f32; 2],
    pub uv: [f32; 2],
    pub color: [f32; 4],
    pub effect: [f32; 4],
    pub taper: f32,
}

impl Gpu {
    /// Opens the best device that needs no window.
    pub fn new() -> Result<Self, GpuError> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL | wgpu::Backends::VULKAN,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                required_limits: adapter.limits(),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                ..Default::default()
            }))?;
        let [red, green, blue] = macdraft_core::scene::WEAR;
        let wear = format!("const WEAR = vec3f({red}, {green}, {blue});\n");
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shader.wgsl"),
            source: wgpu::ShaderSource::Wgsl((wear + include_str!("shader.wgsl")).into()),
        });
        let sampler = |address, mipmap_filter| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                address_mode_u: address,
                address_mode_v: address,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter,
                ..Default::default()
            })
        };
        let (repeat, clamp) = (wgpu::AddressMode::Repeat, wgpu::AddressMode::ClampToEdge);
        let linear = wgpu::MipmapFilterMode::Linear;
        let attributes = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4, 4 => Float32];
        let vertices = wgpu::VertexBufferLayout {
            array_stride: size_of::<GpuVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &attributes,
        };
        let triangles = wgpu::PrimitiveTopology::TriangleList;
        let strip = wgpu::PrimitiveTopology::TriangleStrip;
        let vertices = [Some(vertices)];
        let layout = mesh_layout(&device);
        let pipeline = |name, vertex, buffers, topology, layout| {
            pipeline(&device, &shader, (name, vertex), buffers, topology, layout)
        };
        Ok(Self {
            mesh: pipeline("mesh", "mesh", &vertices[..], triangles, Some(&layout)),
            light: pipeline("light", "mesh", &vertices[..], triangles, Some(&layout)),
            water: pipeline("water", "mesh", &vertices[..], triangles, None),
            terrain: pipeline("terrain", "terrain", &[], strip, None),
            repeat: sampler(repeat, linear),
            clamp: sampler(clamp, linear),
            smooth: sampler(clamp, wgpu::MipmapFilterMode::Nearest),
            name: adapter.get_info().name,
            instance,
            adapter,
            device,
            queue,
        })
    }

    /// Creates the surfaces for `Window`.
    pub fn instance(&self) -> &wgpu::Instance {
        &self.instance
    }

    pub(crate) fn max_side(&self) -> u32 {
        self.device.limits().max_texture_dimension_2d
    }

    /// Uploads an image with the given sizes, the largest first.
    pub(crate) fn texture(&self, levels: &[Pixels]) -> wgpu::Texture {
        let size = |p: &Pixels| wgpu::Extent3d {
            width: p.width,
            height: p.height,
            depth_or_array_layers: 1,
        };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: size(&levels[0]),
            mip_level_count: levels.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TARGET_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        for (level, pixels) in levels.iter().enumerate() {
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo { mip_level: level as u32, ..texture.as_image_copy() },
                &pixels.data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pixels.width * 4),
                    rows_per_image: None,
                },
                size(pixels),
            );
        }
        texture
    }
}

/// View, then image, sampler and shares for recolouring.
fn mesh_layout(device: &wgpu::Device) -> wgpu::PipelineLayout {
    let group = |entries: &[(wgpu::ShaderStages, wgpu::BindingType)]| {
        let entries: Vec<_> = (0..)
            .zip(entries)
            .map(|(binding, (visibility, ty))| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: *visibility,
                ty: *ty,
                count: None,
            })
            .collect();
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &entries,
        })
    };
    let view = wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Uniform,
        has_dynamic_offset: false,
        min_binding_size: None,
    };
    let image = wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: true },
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    };
    let sampler = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
    let fragment = wgpu::ShaderStages::FRAGMENT;
    let views = group(&[(wgpu::ShaderStages::VERTEX_FRAGMENT, view)]);
    let images = group(&[(fragment, image), (fragment, sampler), (fragment, image)]);
    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(&views), Some(&images)],
        ..Default::default()
    })
}

fn pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    (name, vertex): (&str, &str),
    buffers: &[Option<wgpu::VertexBufferLayout>],
    topology: wgpu::PrimitiveTopology,
    layout: Option<&wgpu::PipelineLayout>,
) -> wgpu::RenderPipeline {
    let is_light = name == "light";
    let add = |factor| wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: factor,
        operation: wgpu::BlendOperation::Add,
    };
    let over =
        add(if is_light { wgpu::BlendFactor::One } else { wgpu::BlendFactor::OneMinusSrcAlpha });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(name),
        layout,
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(&format!("{vertex}_vertex")),
            compilation_options: Default::default(),
            buffers,
        },
        primitive: wgpu::PrimitiveState { topology, ..Default::default() },
        depth_stencil: None,
        multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(&format!("{name}_fragment")),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: if is_light { LIGHT_FORMAT } else { TARGET_FORMAT },
                blend: Some(wgpu::BlendState { color: over, alpha: over }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}
