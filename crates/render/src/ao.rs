//! The viewport's screen-space ambient occlusion preview (Y80).
//!
//! The scene pass writes one resolved colour target and one multisampled depth attachment. This
//! pass reads both, reconstructs the pixel's world position and normal from depth alone and
//! darkens concave contact areas inside the contact radius. It lives in `ao.wgsl`; this module owns
//! the pipeline, the scratch target and one uniform slot per view, in the same shape as the DoF
//! preview (`dof.rs`).
//!
//! Contract: the pass runs only for a view that draws opaque faces, lazily building its pipeline
//! and scratch target the first time one does, and adds no geometry pass or buffer upload. Its
//! result is multiplied in display space into the resolved colour, then copied back area for area
//! so a split workspace keeps each view's own region.
//!
//! Refuses: nothing at draw time. Background pixels and isolated slivers are left unoccluded, so an
//! empty frame is unchanged and a silhouette never grows a dark outline.

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt as _;

use crate::pipelines::pipeline_layout;
use crate::{COLOR_FORMAT, MAX_VIEWS, RenderTargets};

/// The uniform one view's AO gather reads.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct AoUniform {
    pub(crate) inv_view_projection: [[f32; 4]; 4],
    pub(crate) view_projection: [[f32; 4]; 4],
    /// `xyz` = eye, `w` unused.
    pub(crate) eye: [f32; 4],
    /// `xy` = region origin, `zw` = region size, in physical pixels.
    pub(crate) region: [f32; 4],
}

fn target() -> Option<wgpu::ColorTargetState> {
    Some(wgpu::ColorTargetState { format: COLOR_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })
}

/// The lazily created AO pipeline, scratch target and per-view bindings.
pub(crate) struct Ao {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    scratch_texture: wgpu::Texture,
    scratch_view: wgpu::TextureView,
    buffers: Vec<wgpu::Buffer>,
    groups: Vec<wgpu::BindGroup>,
}

impl Ao {
    pub(crate) fn new(device: &wgpu::Device, targets: &RenderTargets, size: [u32; 2]) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Z3L viewport AO shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("ao.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Z3L viewport AO layout"),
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
                        min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<AoUniform>() as u64),
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = pipeline_layout(device, "Z3L viewport AO pipeline layout", &[&layout]);
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Z3L viewport AO pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_ao"),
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
                entry_point: Some("fs_ao"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: std::slice::from_ref(&target()),
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Z3L viewport AO sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..wgpu::SamplerDescriptor::default()
        });
        let scratch_texture = Self::scratch(device, size);
        let scratch_view = scratch_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let buffers = (0..MAX_VIEWS)
            .map(|index| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(if index == 0 { "Z3L viewport AO" } else { "Z3L viewport AO view" }),
                    contents: bytemuck::bytes_of(&AoUniform::zeroed()),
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

    fn scratch(device: &wgpu::Device, size: [u32; 2]) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Z3L viewport AO scratch"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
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
            label: Some(if index == 0 { "Z3L viewport AO bind group" } else { "Z3L viewport AO view bind group" }),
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
        self.scratch_texture = Self::scratch(device, size);
        self.scratch_view = self.scratch_texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.groups = self
            .buffers
            .iter()
            .enumerate()
            .map(|(index, buffer)| Self::group(device, &self.layout, &self.sampler, targets, buffer, index))
            .collect();
    }

    pub(crate) fn write_uniform(&self, queue: &wgpu::Queue, view: usize, uniform: &AoUniform) {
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
