//! A picture over the map to draw after (REQ-040), above a finished picture like the marks
//! (DEC-026). Only windows show it, exports never do.

use std::sync::Arc;

use macdraft_core::variant::Vec2;
use wgpu::util::DeviceExt;

use crate::gpu::{Gpu, TARGET_FORMAT};
use crate::images::Pixels;

/// Sizes of the picture for drawing it smaller, down to this side.
const SMALLEST_SIDE: u32 = 64;

#[derive(Debug, Clone, PartialEq)]
pub struct Trace {
    pub pixels: Arc<Pixels>,
    /// Where the middle of the picture is, in map units.
    pub center: Vec2,
    /// Map units per pixel of the picture.
    pub scale: f64,
    pub opacity: f64,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    position: [f32; 2],
    at: [f32; 2],
    opacity: f32,
}

pub(crate) struct TracePainter {
    pipeline: wgpu::RenderPipeline,
    /// The picture that was uploaded last.
    uploaded: Option<(Arc<Pixels>, wgpu::BindGroup)>,
}

impl TracePainter {
    pub fn new(gpu: &Gpu) -> Self {
        let shader = gpu.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("trace.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("trace.wgsl").into()),
        });
        let attributes = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32];
        let pipeline = gpu.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("trace"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("trace_vertex"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                })],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("trace_fragment"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: TARGET_FORMAT,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline, uploaded: None }
    }

    fn group(&mut self, gpu: &Gpu, pixels: &Arc<Pixels>) -> &wgpu::BindGroup {
        let is_known = self.uploaded.as_ref().is_some_and(|(known, _)| Arc::ptr_eq(known, pixels));
        if !is_known {
            let mut levels = vec![(**pixels).clone()];
            while levels.last().is_some_and(|p| p.width.max(p.height) > gpu.max_side()) {
                let smaller = levels.remove(0).halved();
                levels.push(smaller);
            }
            while let Some(last) = levels.last().filter(|p| p.width.min(p.height) > SMALLEST_SIDE) {
                let smaller = last.halved();
                levels.push(smaller);
            }
            let texture = gpu.texture(&levels);
            let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(
                            &texture.create_view(&Default::default()),
                        ),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&gpu.clamp),
                    },
                ],
            });
            self.uploaded = Some((pixels.clone(), group));
        }
        &self.uploaded.as_ref().expect("uploaded above").1
    }

    /// `origin` and `scale` are those of the picture.
    pub fn draw(
        &mut self,
        gpu: &Gpu,
        trace: &Trace,
        origin: Vec2,
        scale: f64,
        into: &wgpu::Texture,
    ) {
        let (width, height) = (f64::from(into.width()), f64::from(into.height()));
        let half = Vec2::new(f64::from(trace.pixels.width), f64::from(trace.pixels.height))
            * (trace.scale * 0.5);
        let corner = |x: f64, y: f64| {
            let at = (trace.center + Vec2::new(half.x * (x * 2.0 - 1.0), half.y * (y * 2.0 - 1.0))
                - origin)
                * scale;
            Vertex {
                position: [(at.x / width * 2.0 - 1.0) as f32, (1.0 - at.y / height * 2.0) as f32],
                at: [x as f32, y as f32],
                opacity: trace.opacity.clamp(0.0, 1.0) as f32,
            }
        };
        let [p, q, r, s] = [corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0)];
        let vertices = [p, q, r, r, s, p];
        let buffer = gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let group = self.group(gpu, &trace.pixels).clone();
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &into.create_view(&Default::default()),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..6, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
    }
}
