//! Frames and handles of selected elements, above a finished picture (DEC-026). Only windows show
//! them.

use macdraft_core::variant::Vec2;
use wgpu::util::DeviceExt;

use crate::gpu::{Gpu, TARGET_FORMAT};

/// Positions are in map units.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Marks {
    pub lines: Vec<[Vec2; 2]>,
    pub handles: Vec<Vec2>,
    /// The handle that stands out.
    pub chosen: Option<usize>,
    /// Pixels per point.
    pub density: f64,
}

/// Half widths in points: dark below, bright above.
const LINE: [(f64, [f32; 4]); 2] = [(1.5, DARK), (0.75, BRIGHT)];
const HANDLE: [(f64, [f32; 4]); 2] = [(6.0, DARK), (4.5, BRIGHT)];
const ACCENT: [f32; 4] = [1.0, 0.65, 0.0, 1.0];
const DARK: [f32; 4] = [0.0, 0.0, 0.0, 0.8];
const BRIGHT: [f32; 4] = [1.0, 1.0, 1.0, 1.0];

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    position: [f32; 2],
    at: [f32; 2],
    half_width: f32,
    color: [f32; 4],
}

pub(crate) struct MarkPainter {
    pipeline: wgpu::RenderPipeline,
}

impl MarkPainter {
    pub fn new(gpu: &Gpu) -> Self {
        let shader = gpu.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("marks.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("marks.wgsl").into()),
        });
        let attributes = wgpu::vertex_attr_array![
            0 => Float32x2, 1 => Float32x2, 2 => Float32, 3 => Float32x4
        ];
        let pipeline = gpu.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("marks"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("marks_vertex"),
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
                entry_point: Some("marks_fragment"),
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

    /// `origin` and `scale` are those of the picture.
    pub fn draw(&self, gpu: &Gpu, marks: &Marks, origin: Vec2, scale: f64, into: &wgpu::Texture) {
        let vertices = vertices(marks, origin, scale, (into.width(), into.height()));
        if vertices.is_empty() {
            return;
        }
        let buffer = gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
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
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..vertices.len() as u32, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
    }
}

fn vertices(marks: &Marks, origin: Vec2, scale: f64, (width, height): (u32, u32)) -> Vec<Vertex> {
    let (width, height) = (f64::from(width), f64::from(height));
    let pixel = |at: Vec2| (at - origin) * scale;
    let mut vertices = Vec::new();
    // A quad around the line from a to b, which may have no length.
    let mut quad = |a: Vec2, b: Vec2, is_round: bool, half: f64, color: [f32; 4]| {
        let reach = half + 1.0;
        let along = if is_round { Vec2::new(1.0, 0.0) } else { (b - a).normalized() };
        let across = along.left();
        let ends = if is_round { reach } else { half };
        let corner = |end: f64, side: f64| {
            let base = if end < 0.0 { a } else { b };
            let at = base + along * (end * ends) + across * (side * reach);
            Vertex {
                position: [(at.x / width * 2.0 - 1.0) as f32, (1.0 - at.y / height * 2.0) as f32],
                at: [if is_round { (end * reach) as f32 } else { 0.0 }, (side * reach) as f32],
                half_width: half as f32,
                color,
            }
        };
        let [p, q, r, s] =
            [corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)];
        vertices.extend([p, q, r, r, s, p]);
    };
    for (half, color) in LINE {
        for [a, b] in &marks.lines {
            quad(pixel(*a), pixel(*b), false, half * marks.density, color);
        }
    }
    for (number, handle) in marks.handles.iter().enumerate() {
        let is_chosen = marks.chosen == Some(number);
        for (half, color) in HANDLE {
            let color = if is_chosen && color == BRIGHT { ACCENT } else { color };
            quad(pixel(*handle), pixel(*handle), true, half * marks.density, color);
        }
    }
    vertices
}
