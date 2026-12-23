//! The viewport depth-of-field preview (U240): one optional gather pass per view that asks for it.
//!
//! The final renderer traces physical thin-lens depth of field per sample (`final::view`). The
//! viewport is a raster frame, so its preview takes the same lens numbers through
//! [`scene::confusion_scale`] and blurs the resolved image by the circle of confusion at each
//! pixel's own depth. It is view state: no document field, no final-render input and no extra pass
//! or GPU resource until a view actually asks for it.
//!
//! The pass reads the scene's resolved colour and its multisampled depth attachment directly, so it
//! adds no geometry pass and no second upload. One fixed-radius gather (16 deterministic taps, capped
//! at [`DepthOfField::MAX_RADIUS_PX`]) keeps the cost bounded. The scene overlays — the U213 dashed
//! camera frame, focus handles, selection outlines and every piece of chrome — are painted after
//! this pass and stay sharp.

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt as _;

use crate::pipelines::pipeline_layout;
use crate::{COLOR_FORMAT, MAX_VIEWS, RenderTargets};

/// The viewport depth-of-field request of one view.
///
/// A value keeps the blur radius bounded in physical pixels: the shell hands `12 pt × pixels per
/// point`, clamped to [`Self::MAX_RADIUS_PX`]. No value means no pass at all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DepthOfField {
    max_radius_px: f32,
}

impl DepthOfField {
    /// The most the preview blur radius may reach, in physical pixels (12 logical points at 200 %).
    pub const MAX_RADIUS_PX: f32 = 24.0;

    /// The request with its radius in physical pixels, clamped to `0..=MAX_RADIUS_PX`.
    pub fn new(max_radius_px: f32) -> Self {
        let max_radius_px = if max_radius_px.is_finite() { max_radius_px.clamp(0.0, Self::MAX_RADIUS_PX) } else { 0.0 };
        Self { max_radius_px }
    }

    /// The blur radius cap this request carries, in physical pixels.
    pub const fn max_radius_px(self) -> f32 {
        self.max_radius_px
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct DofUniform {
    pub(crate) inv_view_projection: [[f32; 4]; 4],
    pub(crate) eye: [f32; 4],
    pub(crate) forward: [f32; 4],
    pub(crate) lens: [f32; 4],
    pub(crate) region: [f32; 4],
}

fn target() -> Option<wgpu::ColorTargetState> {
    Some(wgpu::ColorTargetState { format: COLOR_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })
}

/// The lazily created DoF pipeline, scratch target and per-view bindings.
pub(crate) struct Dof {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    scratch_texture: wgpu::Texture,
    scratch_view: wgpu::TextureView,
    buffers: Vec<wgpu::Buffer>,
    groups: Vec<wgpu::BindGroup>,
}

impl Dof {
    pub(crate) fn new(device: &wgpu::Device, targets: &RenderTargets, size: [u32; 2]) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Z3L viewport DoF shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("dof.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Z3L viewport DoF layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: true,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<DofUniform>() as u64),
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = pipeline_layout(device, "Z3L viewport DoF pipeline layout", &[&layout]);
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Z3L viewport DoF pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_dof"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_dof"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: std::slice::from_ref(&target()),
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Z3L viewport DoF sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..wgpu::SamplerDescriptor::default()
        });
        let size_extent = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
        let scratch_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Z3L viewport DoF scratch"),
            size: size_extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let scratch_view = scratch_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let buffers = (0..MAX_VIEWS)
            .map(|index| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(if index == 0 { "Z3L viewport DoF" } else { "Z3L viewport DoF view" }),
                    contents: bytemuck::bytes_of(&DofUniform::zeroed()),
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                })
            })
            .collect::<Vec<_>>();
        let groups = buffers
            .iter()
            .enumerate()
            .map(|(index, buffer)| Self::group(device, &layout, &sampler, targets, buffer, index))
            .collect();
        Self { pipeline, layout, sampler, scratch_texture, scratch_view, buffers, groups }
    }

    fn group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        targets: &RenderTargets,
        buffer: &wgpu::Buffer,
        index: usize,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(if index == 0 { "Z3L viewport DoF bind group" } else { "Z3L viewport DoF view bind group" }),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&targets.color_view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&targets.depth_dof_view),
                },
                wgpu::BindGroupEntry { binding: 3, resource: buffer.as_entire_binding() },
            ],
        })
    }

    /// Recreates the scratch target and rebinds the colour and depth views after a resize.
    pub(crate) fn rebuild(&mut self, device: &wgpu::Device, targets: &RenderTargets, size: [u32; 2]) {
        let scratch_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Z3L viewport DoF scratch"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        self.scratch_view = scratch_texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.scratch_texture = scratch_texture;
        self.groups = self
            .buffers
            .iter()
            .enumerate()
            .map(|(index, buffer)| Self::group(device, &self.layout, &self.sampler, targets, buffer, index))
            .collect();
    }

    pub(crate) fn write_uniform(&self, queue: &wgpu::Queue, view: usize, uniform: &DofUniform) {
        if let Some(buffer) = self.buffers.get(view) {
            queue.write_buffer(buffer, 0, bytemuck::bytes_of(uniform));
        }
    }

    pub(crate) fn bind_group(&self, view: usize) -> Option<&wgpu::BindGroup> {
        self.groups.get(view)
    }

    pub(crate) fn pipeline(&self) -> &wgpu::RenderPipeline {
        &self.pipeline
    }

    pub(crate) fn scratch_texture(&self) -> &wgpu::Texture {
        &self.scratch_texture
    }

    pub(crate) fn scratch_view(&self) -> &wgpu::TextureView {
        &self.scratch_view
    }
}
