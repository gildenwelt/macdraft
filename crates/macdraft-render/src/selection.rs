//! The part of the map that the user is choosing, above a finished picture (DEC-026). Only windows
//! show it.

use macdraft_core::variant::Vec2;
use wgpu::util::DeviceExt;

use crate::gpu::{Gpu, TARGET_FORMAT};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Selection {
    /// Upper left and lower right corner in map units.
    pub corners: [Vec2; 2],
    /// Width of its frame in pixels.
    pub line: f64,
}

pub(crate) struct SelectionPainter {
    pipeline: wgpu::RenderPipeline,
}

impl SelectionPainter {
    pub fn new(gpu: &Gpu) -> Self {
        let shader = gpu.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("selection.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("selection.wgsl").into()),
        });
        let pipeline = gpu.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("selection"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("selection_vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("selection_fragment"),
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
        Self { pipeline }
    }

    /// `area` and `map` are left, top, right and bottom in pixels.
    pub fn draw(&self, gpu: &Gpu, area: [f32; 4], map: [f32; 4], line: f32, into: &wgpu::Texture) {
        let uniform: Vec<f32> = [area, map, [line, 0.0, 0.0, 0.0]].concat();
        let uniform = gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
        });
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
            pass.draw(0..3, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
    }
}
