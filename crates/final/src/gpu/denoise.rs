//! The device side of the final render's edge-avoiding filter: the GPU passes of `denoise.wgsl`.
//!
//! The CPU filter in `crate::denoise` stays the measured reference for headless tests and the
//! fallback when a diagnostic needs its live progress hook. An ordinary final render prepares the
//! direct and demodulated-indirect frames from the traced band accumulator on the GPU, guards
//! fireflies with the 3x3 median, computes the distance gradients, runs the à-trous levels and
//! combines the blended split picture before the learned pass sees it.

use wgpu::util::DeviceExt as _;

use crate::FinalError;
use crate::gpu::{Band, layout::GpuPixel};

const SIGMA_RADIANCE: f32 = crate::denoise::SIGMA_RADIANCE;
const DEMODULATED_SIGNAL_SIGMA: f32 = crate::denoise::DEMODULATED_SIGNAL_SIGMA;
const SIGMA_VARIANCE: f32 = crate::denoise::SIGMA_VARIANCE;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct DenoiseUniform {
    size: [u32; 4],
    params: [f32; 4],
    selects: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CompactUniform {
    size: [u32; 4],
    params: [f32; 4],
}

/// The compiled compute pipelines of `denoise.wgsl`; one bind-group layout serves every pass.
pub(crate) struct GpuDenoise {
    layout: wgpu::BindGroupLayout,
    prepare: wgpu::ComputePipeline,
    firefly: wgpu::ComputePipeline,
    gradient: wgpu::ComputePipeline,
    atrous: wgpu::ComputePipeline,
    combine: wgpu::ComputePipeline,
    compact_layout: wgpu::BindGroupLayout,
    compact: wgpu::ComputePipeline,
}

impl GpuDenoise {
    pub(crate) fn new(
        device: &wgpu::Device,
        cache: Option<&wgpu::PipelineCache>,
        phases: &mut crate::gpu::pipeline_cache::BuildPhases,
    ) -> Result<Self, FinalError> {
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = phases.timed_shader(|| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Z3L final render GPU denoise"),
                source: wgpu::ShaderSource::Wgsl(include_str!("denoise.wgsl").into()),
            })
        });
        let storage = |read_only: bool| wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let mut entries = Vec::with_capacity(8);
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<DenoiseUniform>() as u64),
            },
            count: None,
        });
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: storage(true),
            count: None,
        });
        for binding in 2..8u32 {
            entries.push(wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: storage(false),
                count: None,
            });
        }
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Z3L final render GPU denoise layout"),
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Z3L final render GPU denoise pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let mut pipeline = |entry: &str| -> Result<wgpu::ComputePipeline, FinalError> {
            Ok(phases.timed_pipeline(|| {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("Z3L final render GPU denoise pipeline"),
                    layout: Some(&pipeline_layout),
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    cache,
                })
            }))
        };
        let prepare = pipeline("prepare")?;
        let firefly = pipeline("firefly")?;
        let gradient = pipeline("gradient")?;
        let atrous = pipeline("atrous")?;
        let combine = pipeline("combine")?;
        let compact_shader = phases.timed_shader(|| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Z3L final render convergence compaction"),
                source: wgpu::ShaderSource::Wgsl(include_str!("compact.wgsl").into()),
            })
        });
        let compact_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Z3L final render convergence compaction layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: storage(true),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: storage(false),
                    count: None,
                },
            ],
        });
        let compact_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Z3L final render convergence compaction pipeline layout"),
            bind_group_layouts: &[Some(&compact_layout)],
            immediate_size: 0,
        });
        let compact = phases.timed_pipeline(|| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Z3L final render convergence compaction pipeline"),
                layout: Some(&compact_pipeline_layout),
                module: &compact_shader,
                entry_point: Some("main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache,
            })
        });
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(FinalError::Device { reason: format!("the GPU denoise shader does not compile: {error}") });
        }
        Ok(Self { layout, prepare, firefly, gradient, atrous, combine, compact_layout, compact })
    }

    /// Denoises one band's padded frame on the device and returns the linear picture for every
    /// padded row (width × rows), row-major from the top of the padded slice.
    ///
    /// The caller passes the band slice `start_row .. start_row + rows` in full-image coordinates
    /// and the band's own first row; the rows are gathered from all bands' accumulators with GPU
    /// copies into one padded buffer so a band seam sees its real neighbours.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn denoise_band(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bands: &[Band],
        width: u32,
        start_row: u32,
        rows: u32,
        band_first_row: u32,
        band_rows: u32,
        levels: u32,
    ) -> Result<Vec<[f32; 3]>, FinalError> {
        let pixels = u64::from(width).saturating_mul(u64::from(rows));
        let pixel_bytes = pixels.saturating_mul(std::mem::size_of::<GpuPixel>() as u64).max(16);
        let work_bytes = pixels.saturating_mul(16).max(16);
        let padded = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Z3L GPU denoise padded pixels"),
            size: pixel_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let work = |label: &str| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: work_bytes,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            })
        };
        let work_a = work("Z3L GPU denoise work A");
        let work_b = work("Z3L GPU denoise work B");
        let work_c = work("Z3L GPU denoise work C");
        let work_d = work("Z3L GPU denoise work D");
        let gradients = work("Z3L GPU denoise gradients");
        let output = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Z3L GPU denoise output"),
            size: work_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Z3L GPU denoise staging"),
            size: work_bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("Z3L GPU denoise") });
        // Copy the padded slice out of the bands' accumulators into one contiguous frame.
        let bytes_per_row = u64::from(width).saturating_mul(std::mem::size_of::<GpuPixel>() as u64);
        let end = start_row.saturating_add(rows);
        for band in bands {
            let from = band.first_row.max(start_row);
            let to = band.first_row.saturating_add(band.rows).min(end);
            if to <= from {
                continue;
            }
            encoder.copy_buffer_to_buffer(
                &band.accumulator,
                u64::from(from - band.first_row) * bytes_per_row,
                &padded,
                u64::from(from - start_row) * bytes_per_row,
                u64::from(to - from) * bytes_per_row,
            );
        }

        // Each pass owns its tiny uniform and bind group so one command buffer can hold them all.
        let mut keep: Vec<(wgpu::Buffer, wgpu::BindGroup)> = Vec::new();
        let make = |uniform: DenoiseUniform, keep: &mut Vec<(wgpu::Buffer, wgpu::BindGroup)>| {
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Z3L GPU denoise uniform"),
                contents: bytemuck::bytes_of(&uniform),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Z3L GPU denoise bind group"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: padded.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: work_a.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: work_b.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: work_c.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 5, resource: work_d.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 6, resource: gradients.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 7, resource: output.as_entire_binding() },
                ],
            });
            keep.push((buffer, bind));
        };
        let groups = (u64::from(width).div_ceil(8).max(1), u64::from(rows).div_ceil(8).max(1));
        let size = [width, rows, band_rows, band_first_row.saturating_sub(start_row)];
        let mut passes: Vec<(usize, usize, u32, u32)> = Vec::new(); // pipeline, bind, x, y
        let base = |selects: [u32; 4], params: [f32; 4]| DenoiseUniform { size, params, selects };
        if levels > 0 {
            // gradient pass
            make(base([0, 0, 0, 0], [0.0; 4]), &mut keep);
            passes.push((2, keep.len() - 1, groups.0 as u32, groups.1 as u32));
            // direct: prepare, firefly, à-trous levels
            make(base([0, 0, 0, 0], [0.0; 4]), &mut keep);
            passes.push((0, keep.len() - 1, groups.0 as u32, groups.1 as u32));
            make(base([0, 0, 1, 0], [0.0; 4]), &mut keep);
            passes.push((1, keep.len() - 1, groups.0 as u32, groups.1 as u32));
            for level in 0..levels {
                let step = 1u32 << level;
                let src = 1 - (level % 2);
                let dst = level % 2;
                make(base([0, src, dst, 0], [SIGMA_RADIANCE, SIGMA_VARIANCE, step as f32, 0.0]), &mut keep);
                passes.push((3, keep.len() - 1, groups.0 as u32, groups.1 as u32));
            }
            let direct_final = (levels - 1) % 2;
            // indirect demodulated: prepare, firefly, à-trous levels
            make(base([0, 2, 0, 1], [0.0; 4]), &mut keep);
            passes.push((0, keep.len() - 1, groups.0 as u32, groups.1 as u32));
            make(base([0, 2, 3, 1], [0.0; 4]), &mut keep);
            passes.push((1, keep.len() - 1, groups.0 as u32, groups.1 as u32));
            for level in 0..levels {
                let step = 1u32 << level;
                let src = 2 + (1 - (level % 2));
                let dst = 2 + (level % 2);
                make(base([0, src, dst, 1], [DEMODULATED_SIGNAL_SIGMA, SIGMA_VARIANCE, step as f32, 0.0]), &mut keep);
                passes.push((3, keep.len() - 1, groups.0 as u32, groups.1 as u32));
            }
            let indirect_final = 2 + ((levels - 1) % 2);
            make(base([0, direct_final, indirect_final, 0], [0.0; 4]), &mut keep);
            passes.push((4, keep.len() - 1, groups.0 as u32, groups.1 as u32));
        } else {
            // Zero levels is the samples themselves: combine with zero blend of the raw sums.
            make(base([0, 0, 0, 0], [0.0; 4]), &mut keep);
            passes.push((4, keep.len() - 1, groups.0 as u32, groups.1 as u32));
        }
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Z3L GPU denoise passes"),
                timestamp_writes: None,
            });
            for (index, bind_index, x, y) in &passes {
                let bind = &keep[*bind_index].1;
                match *index {
                    0 => pass.set_pipeline(&self.prepare),
                    1 => pass.set_pipeline(&self.firefly),
                    2 => pass.set_pipeline(&self.gradient),
                    3 => pass.set_pipeline(&self.atrous),
                    _ => pass.set_pipeline(&self.combine),
                }
                pass.set_bind_group(0, bind, &[]);
                pass.dispatch_workgroups(*x, *y, 1);
            }
        }
        encoder.copy_buffer_to_buffer(&output, 0, &staging, 0, work_bytes);
        queue.submit([encoder.finish()]);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| FinalError::Device { reason: format!("the GPU denoise did not finish: {error}") })?;
        let slice = staging.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| FinalError::Device { reason: format!("the GPU denoise map did not finish: {error}") })?;
        receiver
            .recv()
            .map_err(|_| FinalError::Device { reason: "the GPU denoise read-back never answered".to_owned() })?
            .map_err(|error| FinalError::Device { reason: format!("the GPU denoise output maps: {error}") })?;
        let mut picture = Vec::with_capacity(usize::try_from(pixels).unwrap_or(0));
        {
            let mapped = slice
                .get_mapped_range()
                .map_err(|error| FinalError::Device { reason: format!("the GPU denoise output reads: {error}") })?;
            let values: &[[f32; 4]] = bytemuck::cast_slice(&mapped);
            for value in values {
                picture.push([value[0], value[1], value[2]]);
            }
        }
        staging.unmap();
        Ok(picture)
    }

    /// How many 8x8 blocks of one band are still active after `MIN_SAMPLES`, one word per block.
    ///
    /// One compute dispatch compacts the block activity into a flags array; the host reads this
    /// small array once and skips tiles whose overlap is entirely converged.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn active_blocks(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        band: &Band,
        width: u32,
        min_samples: u32,
        retire: bool,
    ) -> Result<(u32, Vec<u32>), FinalError> {
        let blocks_x = width.div_ceil(8).max(1);
        let blocks_y = band.rows.div_ceil(8).max(1);
        let blocks = blocks_x.saturating_mul(blocks_y).max(1);
        let uniform = CompactUniform {
            size: [width, band.rows, blocks_x, u32::from(retire)],
            params: [min_samples as f32, crate::denoise::LIGHT_FLOOR, crate::denoise::RETIRE_ERROR_BAR, 0.0],
        };
        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Z3L compaction uniform"),
            contents: bytemuck::bytes_of(&uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let flags_bytes = u64::from(blocks).saturating_mul(4).max(16);
        let flags = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Z3L compaction flags"),
            size: flags_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Z3L compaction staging"),
            size: flags_bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Z3L compaction bind group"),
            layout: &self.compact_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: band.accumulator.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: flags.as_entire_binding() },
            ],
        });
        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("Z3L compaction") });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Z3L compaction"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.compact);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(blocks.div_ceil(64).max(1), 1, 1);
        }
        encoder.copy_buffer_to_buffer(&flags, 0, &staging, 0, flags_bytes);
        queue.submit([encoder.finish()]);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| FinalError::Device { reason: format!("the compaction pass did not finish: {error}") })?;
        let slice = staging.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| FinalError::Device { reason: format!("the compaction map did not finish: {error}") })?;
        receiver
            .recv()
            .map_err(|_| FinalError::Device { reason: "the compaction read-back never answered".to_owned() })?
            .map_err(|error| FinalError::Device { reason: format!("the compaction flags map: {error}") })?;
        let mut values = Vec::new();
        {
            let mapped = slice
                .get_mapped_range()
                .map_err(|error| FinalError::Device { reason: format!("the compaction flags read: {error}") })?;
            values.extend_from_slice(bytemuck::cast_slice::<u8, u32>(&mapped));
        }
        staging.unmap();
        values.truncate(blocks as usize);
        Ok((blocks_x, values))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_gpu_denoise_and_compaction_shaders_parse_and_validate() {
        for (name, source) in [("denoise", include_str!("denoise.wgsl")), ("compact", include_str!("compact.wgsl"))] {
            let module = naga::front::wgsl::parse_str(source).unwrap_or_else(|error| panic!("{name}: {error}"));
            let mut validator =
                naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
            validator.validate(&module).unwrap_or_else(|error| panic!("{name}: {error}"));
        }
    }
}
