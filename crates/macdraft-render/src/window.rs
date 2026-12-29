//! Shows finished pictures in a window.

use std::sync::Arc;

use crate::gpu::{Gpu, GpuError};
use crate::renderer::Frame;

/// What became of a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presented {
    Shown,
    /// The system was not ready. Another attempt soon makes sense.
    Again,
    /// The window cannot be seen.
    Hidden,
}

pub struct Window {
    gpu: Arc<Gpu>,
    surface: wgpu::Surface<'static>,
    copy: Copy,
    configuration: wgpu::SurfaceConfiguration,
}

impl Window {
    /// The surface must come from `gpu.instance()`.
    pub fn new(gpu: Arc<Gpu>, surface: wgpu::Surface<'static>) -> Result<Self, GpuError> {
        let mut configuration =
            surface.get_default_config(&gpu.adapter, 1, 1).ok_or(GpuError::NoWindow)?;
        // Colours are stored values already, a format that converts them would be wrong.
        let formats = surface.get_capabilities(&gpu.adapter).formats;
        let plain = formats.iter().find(|format| **format == wgpu::TextureFormat::Bgra8Unorm);
        let plain =
            plain.or_else(|| formats.iter().find(|format| format.remove_srgb_suffix() == **format));
        configuration.format = *plain.ok_or(GpuError::NoWindow)?;
        configuration.present_mode = wgpu::PresentMode::Fifo;
        // Zero, so that the first picture sets it up.
        (configuration.width, configuration.height) = (0, 0);
        let copy = Copy::new(&gpu, configuration.format);
        Ok(Self { gpu, surface, copy, configuration })
    }

    pub fn present(&mut self, frame: &Frame) -> Presented {
        use wgpu::CurrentSurfaceTexture as Current;
        let (width, height) = frame.size();
        if (self.configuration.width, self.configuration.height) != (width, height) {
            (self.configuration.width, self.configuration.height) = (width, height);
            self.surface.configure(&self.gpu.device, &self.configuration);
        }
        let texture = match self.surface.get_current_texture() {
            Current::Success(texture) | Current::Suboptimal(texture) => texture,
            Current::Occluded => return Presented::Hidden,
            Current::Timeout => return Presented::Again,
            Current::Outdated | Current::Lost | Current::Validation => {
                self.surface.configure(&self.gpu.device, &self.configuration);
                return Presented::Again;
            }
        };
        self.copy.run(&self.gpu, frame.texture(), &texture.texture);
        self.gpu.queue.present(texture);
        Presented::Shown
    }
}

struct Copy {
    pipeline: wgpu::RenderPipeline,
}

impl Copy {
    fn new(gpu: &Gpu, format: wgpu::TextureFormat) -> Self {
        let shader = gpu.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("window.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("window.wgsl").into()),
        });
        let pipeline = gpu.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("window"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("window_vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("window_fragment"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline }
    }

    fn run(&self, gpu: &Gpu, from: &wgpu::Texture, to: &wgpu::Texture) {
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &from.create_view(&Default::default()),
                ),
            }],
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &to.create_view(&Default::default()),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::images::Pixels;

    #[test]
    fn a_picture_is_copied_unchanged() {
        let gpu = Gpu::new().expect("a Vulkan or Metal driver");
        let data: Vec<u8> = (0..64 * 3).flat_map(|i| [i as u8, 255 - i as u8, 7, 255]).collect();
        let picture = gpu.texture(&[Pixels { width: 64, height: 3, data: data.clone() }]);
        let size = picture.size();
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let window = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        Copy::new(&gpu, format).run(&gpu, &picture, &window);
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 256 * 3,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let layout = wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(256),
            rows_per_image: None,
        };
        let target = wgpu::TexelCopyBufferInfo { buffer: &buffer, layout };
        encoder.copy_texture_to_buffer(window.as_image_copy(), target, size);
        gpu.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |result| result.unwrap());
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let shown = buffer.slice(..).get_mapped_range().unwrap();
        let shown: Vec<u8> = shown.chunks(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
        assert!(shown == data);
    }
}
