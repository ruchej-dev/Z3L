//! Device capability probe and fallback for the final render (Y83).
//!
//! `wgpu` 30 offers hardware ray query behind `EXPERIMENTAL_RAY_QUERY`: an adapter advertises the
//! feature, the device is requested with it plus `ExperimentalFeatures::enabled()`, and the WGSL
//! compute pipeline can then trace BLAS/TLAS acceleration structures. Not every adapter offers it,
//! and an experimental driver path can still refuse the device, fail to build acceleration
//! structures or fail to compile the ray-query shader. This module is the one place that asks the
//! adapter, opts in only when it says yes, verifies the path with a one-triangle probe, and falls
//! back to a plain software-BVH device instead of failing the render.
//!
//! The software BVH in `crate::bvh` and `shader.wgsl` stays the renderer's fallback tracing path
//! (Y84/Y85 build and select the RT path by feature, never by vendor); this probe records which
//! capability the device carries so the integrator selects by feature and falls back on failure.

use std::sync::mpsc;

use wgpu::util::DeviceExt as _;

/// Which tracing path the device can take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TraceBackend {
    /// The software BVH traced in WGSL, available on every device.
    #[default]
    Software,
    /// Hardware ray query through wgpu's experimental API (Y83).
    RayQuery,
}

impl TraceBackend {
    /// The path the feature bits name, without asking a vendor or a driver string.
    pub fn for_features(features: wgpu::Features) -> Self {
        if ray_query_supported(features) { Self::RayQuery } else { Self::Software }
    }

    /// The word a log line or a test report prints.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Software => "software BVH",
            Self::RayQuery => "hardware ray query",
        }
    }
}

/// Whether a feature set offers wgpu's experimental ray query.
pub fn ray_query_supported(features: wgpu::Features) -> bool {
    features.contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY)
}

/// What one adapter and its opened device answered about hardware ray query (Y83).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceProbe {
    /// The adapter's own identity, backend and driver, as wgpu reports it.
    pub adapter: wgpu::AdapterInfo,
    /// Whether the adapter advertised `EXPERIMENTAL_RAY_QUERY`.
    pub ray_query_supported: bool,
    /// The tracing path the opened device carries.
    pub backend: TraceBackend,
    /// Why the device fell back to software BVH, when it did.
    pub fallback: Option<String>,
}

impl DeviceProbe {
    /// One line naming the adapter, vendor, backend, feature, smoke result and fallback that a log
    /// or a report reads (Y87).
    pub fn sentence(&self) -> String {
        let info = &self.adapter;
        let smoke = match (&self.fallback, self.backend) {
            (None, TraceBackend::RayQuery) => "ray query smoke passed".to_owned(),
            (Some(reason), _) => format!("ray query smoke not used: {reason}"),
            (None, TraceBackend::Software) => "ray query smoke not run".to_owned(),
        };
        format!(
            "{} [{:?}, vendor 0x{:04x}, device 0x{:04x}, driver {} {}], \
             EXPERIMENTAL_RAY_QUERY supported={}, {}, tracing path: {}",
            info.name,
            info.backend,
            info.vendor,
            info.device,
            info.driver,
            info.driver_info,
            self.ray_query_supported,
            smoke,
            self.backend.word()
        )
    }

    /// The deterministic device facts a saved render records (Y87).
    pub fn device_metadata(&self) -> crate::metadata::DeviceMetadata {
        crate::metadata::DeviceMetadata {
            backend: self.render_backend(),
            adapter: crate::metadata::AdapterMetadata::from_info(&self.adapter),
            ray_query_supported: self.ray_query_supported,
            ray_query_enabled: self.backend == TraceBackend::RayQuery,
        }
    }

    /// The saved-render backend word of the path the probe accepted.
    pub fn render_backend(&self) -> crate::metadata::RenderBackend {
        match self.backend {
            TraceBackend::RayQuery => crate::metadata::RenderBackend::GpuRt,
            TraceBackend::Software => crate::metadata::RenderBackend::GpuSoftware,
        }
    }
}

/// A device and queue opened with the capability probe, beside what the probe answered.
pub struct OpenedDevice {
    /// The opened device.
    pub device: wgpu::Device,
    /// The queue that belongs to it.
    pub queue: wgpu::Queue,
    /// The adapter and device capability result.
    pub probe: DeviceProbe,
}

/// One hit a ray-query smoke probe read back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmokeHit {
    /// Whether the ray hit a triangle.
    pub hit: bool,
    /// The hit distance along the unit ray.
    pub t: f32,
    /// The primitive index inside the BLAS.
    pub primitive_index: u32,
    /// The 24-bit instance custom data of the TLAS instance.
    pub instance_custom_data: u32,
}

/// The experimental-feature opt-in token wgpu requires for its ray-query API.
///
/// # Safety
///
/// wgpu's token contract says experimental APIs may contain undefined-behaviour bugs and asks the
/// user of the API to report them. `final` has no other unsafe code: this is the single opt-in,
/// taken only after the adapter advertises `EXPERIMENTAL_RAY_QUERY` and accepted only after the
/// one-triangle probe passes (ADR 0418).
#[allow(unsafe_code)]
fn experimental_features() -> wgpu::ExperimentalFeatures {
    // SAFETY: the caller reached here through `open_device` only after checking the adapter's
    // feature bit, and the resulting device is verified by `smoke_ray_query` before acceptance.
    unsafe { wgpu::ExperimentalFeatures::enabled() }
}

/// Configures a base device descriptor to request hardware ray query when the adapter offers it.
///
/// The base descriptor is kept for its label, limits and memory hints; the accelerator-structure
/// limits are set to the minimum values wgpu guarantees when ray query is enabled. A caller that
/// cannot retry a refused device request (the window's own setup callback) still gets a descriptor
/// that never asks for a feature the adapter does not advertise.
pub fn with_ray_query(
    adapter: &wgpu::Adapter,
    base: wgpu::DeviceDescriptor<'static>,
) -> wgpu::DeviceDescriptor<'static> {
    let mut base = with_pipeline_cache(adapter, base);
    if ray_query_supported(adapter.features()) {
        base.required_features |= wgpu::Features::EXPERIMENTAL_RAY_QUERY;
        base.required_limits = base.required_limits.using_minimum_supported_acceleration_structure_values();
        base.experimental_features = experimental_features();
    }
    base
}

/// Adds `Features::PIPELINE_CACHE` when the adapter offers it (Y91).
///
/// The feature is a plain Vulkan capability, not an experimental token: it is requested beside
/// whatever the caller already needs, and an adapter without it keeps the unchanged descriptor and
/// a tracer that builds without a cache.
pub fn with_pipeline_cache(
    adapter: &wgpu::Adapter,
    mut base: wgpu::DeviceDescriptor<'static>,
) -> wgpu::DeviceDescriptor<'static> {
    if adapter.features().contains(wgpu::Features::PIPELINE_CACHE) {
        base.required_features |= wgpu::Features::PIPELINE_CACHE;
    }
    base
}

/// The plain software-BVH descriptor used as the fallback and when no ray query is offered.
fn software_descriptor() -> wgpu::DeviceDescriptor<'static> {
    wgpu::DeviceDescriptor { label: Some("Z3L final render device"), ..Default::default() }
}

/// Opens a device for `adapter`, opting into hardware ray query only when the adapter offers it,
/// verifying the path with a one-triangle probe, and falling back to a plain device on any refusal.
///
/// A device request with the experimental feature can be refused even when the adapter advertises
/// it, and a driver can compile the shader or build the one-triangle BLAS/TLAS and still fail. Both
/// paths are caught here: the failed device is dropped, a software-BVH device is requested, and the
/// [`DeviceProbe`] records the reason instead of failing the render.
pub fn open_device(adapter: &wgpu::Adapter) -> Result<OpenedDevice, wgpu::RequestDeviceError> {
    open_device_with(adapter, true)
}

/// The same open as [`open_device`], with `allow_ray_query` letting a caller or a test request the
/// software-BVH fallback path even on an adapter that advertises the feature.
pub fn open_device_with(
    adapter: &wgpu::Adapter,
    allow_ray_query: bool,
) -> Result<OpenedDevice, wgpu::RequestDeviceError> {
    let info = adapter.get_info();
    let supported = ray_query_supported(adapter.features());
    let mut fallback = if !supported {
        Some("adapter does not advertise EXPERIMENTAL_RAY_QUERY".to_owned())
    } else if !allow_ray_query {
        Some("hardware ray query disabled by the caller".to_owned())
    } else {
        None
    };
    if allow_ray_query && supported {
        let descriptor = with_ray_query(adapter, software_descriptor());
        match pollster::block_on(adapter.request_device(&descriptor)) {
            Ok((device, queue)) => {
                if !ray_query_supported(device.features()) {
                    fallback = Some("the device did not enable EXPERIMENTAL_RAY_QUERY".to_owned());
                } else {
                    match smoke_ray_query(&device, &queue) {
                        Ok(_) => {
                            let probe = DeviceProbe {
                                adapter: info,
                                ray_query_supported: true,
                                backend: TraceBackend::RayQuery,
                                fallback: None,
                            };
                            return Ok(OpenedDevice { device, queue, probe });
                        }
                        Err(reason) => {
                            fallback = Some(format!("ray query probe failed: {reason}"));
                        }
                    }
                }
                drop(device);
            }
            Err(error) => {
                fallback = Some(format!("the ray-query device request was refused: {error}"));
            }
        }
    }
    let (device, queue) =
        pollster::block_on(adapter.request_device(&with_pipeline_cache(adapter, software_descriptor())))?;
    let backend = TraceBackend::for_features(device.features());
    let probe = DeviceProbe {
        adapter: info,
        ray_query_supported: supported,
        backend,
        fallback: if backend == TraceBackend::Software {
            fallback.or_else(|| Some("hardware ray query was not requested".to_owned()))
        } else {
            None
        },
    };
    Ok(OpenedDevice { device, queue, probe })
}

/// One-triangle hardware ray query over a BLAS/TLAS, reading back the committed triangle hit.
///
/// This is the capability check the device probe runs before accepting a ray-query device and the
/// smoke test an opt-in GPU test drives on its own. Any refusal in shader compilation, acceleration
/// structure build, dispatch or read-back comes back as a sentence, never a panic.
pub fn smoke_ray_query(device: &wgpu::Device, queue: &wgpu::Queue) -> Result<SmokeHit, String> {
    #[repr(C)]
    #[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
    struct SmokeGpu {
        t: f32,
        primitive_index: u32,
        instance_custom_data: u32,
        hit: u32,
    }

    const VERTICES: [[f32; 3]; 3] = [[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [0.0, 1.0, 0.0]];
    const INDICES: [u32; 3] = [0, 1, 2];
    const CUSTOM_DATA: u32 = 7;

    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Z3L ray query probe vertices"),
        contents: bytemuck::cast_slice(&VERTICES),
        usage: wgpu::BufferUsages::BLAS_INPUT,
    });
    let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Z3L ray query probe indices"),
        contents: bytemuck::cast_slice(&INDICES),
        usage: wgpu::BufferUsages::BLAS_INPUT,
    });
    let size = wgpu::BlasTriangleGeometrySizeDescriptor {
        vertex_format: wgpu::VertexFormat::Float32x3,
        vertex_count: VERTICES.len() as u32,
        index_format: Some(wgpu::IndexFormat::Uint32),
        index_count: Some(INDICES.len() as u32),
        flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
    };
    let blas = device.create_blas(
        &wgpu::CreateBlasDescriptor {
            label: Some("Z3L ray query probe BLAS"),
            flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
            update_mode: wgpu::AccelerationStructureUpdateMode::Build,
        },
        wgpu::BlasGeometrySizeDescriptors::Triangles { descriptors: vec![size.clone()] },
    );
    let geometry = wgpu::BlasTriangleGeometry {
        size: &size,
        vertex_buffer: &vertex_buffer,
        first_vertex: 0,
        vertex_stride: 12,
        index_buffer: Some(&index_buffer),
        first_index: Some(0),
        transform_buffer: None,
        transform_buffer_offset: None,
    };
    let blas_entry =
        wgpu::BlasBuildEntry { blas: &blas, geometry: wgpu::BlasGeometries::TriangleGeometries(vec![geometry]) };
    let mut tlas = device.create_tlas(&wgpu::CreateTlasDescriptor {
        label: Some("Z3L ray query probe TLAS"),
        max_instances: 1,
        flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
        update_mode: wgpu::AccelerationStructureUpdateMode::Build,
    });
    // Column-major 3x4 identity: the triangle stands on z = 0 and the ray comes from +z.
    let transform = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    tlas[0] = Some(wgpu::TlasInstance::new(&blas, transform, CUSTOM_DATA, 0xFF));
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Z3L ray query probe output"),
        size: std::mem::size_of::<SmokeGpu>() as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Z3L ray query probe readback"),
        size: std::mem::size_of::<SmokeGpu>() as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Z3L ray query probe shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("ray_query_smoke.wgsl").into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("Z3L ray query probe pipeline"),
        layout: None,
        module: &shader,
        entry_point: Some("main"),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Z3L ray query probe bindings"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: tlas.as_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: output.as_entire_binding() },
        ],
    });
    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("Z3L ray query probe commands") });
    encoder.build_acceleration_structures(std::iter::once(&blas_entry), std::iter::once(&tlas));
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Z3L ray query probe dispatch"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }
    let bytes = std::mem::size_of::<SmokeGpu>() as u64;
    encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, bytes);
    queue.submit([encoder.finish()]);
    if let Some(error) = pollster::block_on(scope.pop()) {
        return Err(format!("the ray-query probe was refused by validation: {error}"));
    }

    let slice = readback.slice(..);
    let (sender, receiver) = mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|error| format!("the ray-query probe could not wait for the device: {error}"))?;
    let map = receiver.recv().map_err(|error| format!("the ray-query read-back signalled nothing: {error}"))?;
    map.map_err(|error| format!("the ray-query read-back could not be mapped: {error}"))?;
    let view =
        slice.get_mapped_range().map_err(|error| format!("the ray-query read-back range was unavailable: {error}"))?;
    let parsed = bytemuck::try_from_bytes::<SmokeGpu>(&view).copied();
    drop(view);
    readback.unmap();
    let value = parsed.map_err(|error| format!("the ray-query read-back had the wrong shape: {error}"))?;
    Ok(SmokeHit {
        hit: value.hit == 1,
        t: value.t,
        primitive_index: value.primitive_index,
        instance_custom_data: value.instance_custom_data,
    })
}
