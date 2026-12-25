//! The final render's hardware-ray-tracing scene builder (Y84).
//!
//! A ray query needs the frame as acceleration structures: one opaque BLAS per unique geometry
//! template, one TLAS placing every instance with a rigid 3x4 transform and a 24-bit key, and an
//! explicit table from `(template, geometry, primitive)` to the face record the integrator reads.
//! The builder takes the same [`Bvh`] the software tracer and the CPU tests use, so both tracing
//! paths trace one set of triangles and a hit in one is the same face in the other.
//!
//! The cache keeps three independent answers: topology (the face ranges that shape the mapping
//! table), vertex positions (what the BLAS reads) and instances (what the TLAS places), beside the
//! material revision which neither acceleration structure reads. A transform-only move rebuilds
//! the TLAS and keeps every BLAS; a vertex move rebuilds the BLAS; a topology change also rebuilds
//! the mapping table; a material edit touches nothing here.
//!
//! Every geometry is `OPAQUE`: wgpu 30 offers no candidate intersection in WGSL, so glass is
//! handled by repeated closest-hit queries in Y86 rather than a transparent BLAS here.
//!
//! Refuses: a scene whose counts exceed what the acceleration structures or a 24-bit key can name
//! with [`FinalError::RtSceneLimit`]; a device or driver refusal with [`FinalError::Device`].

use geom::DMat4;
use wgpu::util::DeviceExt as _;

use crate::bvh::Bvh;
use crate::gpu::layout::GpuRtTemplate;
use crate::{FinalError, MAX_TRIANGLES};

/// The most instances a TLAS can carry: `custom_data` has 24 bits, so the last key is `2^24 - 1`.
pub(crate) const MAX_RT_INSTANCES: usize = 1 << 24;

/// The device buffers of one template's triangle geometry.
struct RtBuffers {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
}

/// One template's compact triangle-soup geometry, in the order its BLAS is built.
#[derive(Clone, Debug, Default, PartialEq)]
struct RtTemplatePlan {
    /// The first face id in the BVH's face list this template owns.
    face_start: u32,
    /// `Float32x3` vertices, three per face.
    vertices: Vec<[f32; 3]>,
    /// `Uint32` indices, `0,1,2` per face.
    indices: Vec<u32>,
}

impl RtTemplatePlan {
    fn face_count(&self) -> u32 {
        u32::try_from(self.indices.len() / 3).unwrap_or(u32::MAX)
    }
}

/// One rigid instance as the TLAS places it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RtInstancePlan {
    template: u32,
    transform: DMat4,
}

/// One template's entry in the mapping table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct RtTemplateMap {
    map_start: u32,
    primitive_count: u32,
    geometry_count: u32,
}

/// The explicit `(template, geometry, primitive_index) -> face_id` table (Y84).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RtFaceMap {
    templates: Vec<RtTemplateMap>,
    entries: Vec<u32>,
}

impl RtFaceMap {
    /// The face id a template primitive names, or `None` when the template, geometry or primitive
    /// is not in the table.
    #[cfg(test)]
    pub(crate) fn face_of(&self, template: u32, geometry: u32, primitive: u32) -> Option<u32> {
        if geometry != 0 {
            return None;
        }
        let info = self.templates.get(usize::try_from(template).ok()?)?;
        if primitive >= info.primitive_count {
            return None;
        }
        let index = info.map_start.checked_add(primitive)?;
        self.entries.get(usize::try_from(index).ok()?).copied()
    }

    /// How many templates the table describes.
    #[cfg(test)]
    pub(crate) fn template_count(&self) -> usize {
        self.templates.len()
    }

    /// How many primitive entries the table holds.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// The GPU-side descriptor table.
    fn gpu_templates(&self) -> Vec<GpuRtTemplate> {
        self.templates
            .iter()
            .map(|info| GpuRtTemplate {
                map_start: info.map_start,
                primitive_count: info.primitive_count,
                geometry_count: info.geometry_count,
                pad: 0,
            })
            .collect()
    }
}

/// The CPU half of one acceleration-structure scene build.
#[derive(Clone, Debug, Default, PartialEq)]
struct RtPlan {
    templates: Vec<RtTemplatePlan>,
    instances: Vec<RtInstancePlan>,
    mapping: RtFaceMap,
    material_revision: u64,
}

impl RtPlan {
    /// Converts a BVH into acceleration-structure geometry, keeping template faces and instance
    /// transforms exactly as the software tracer sees them.
    fn from_bvh(bvh: &Bvh, material_revision: u64) -> Result<Self, FinalError> {
        let mut templates: Vec<RtTemplatePlan> = Vec::new();
        if bvh.is_instanced() {
            for template in bvh.templates() {
                let end = template.face_start.saturating_add(template.face_count);
                let Some(faces) = bvh.faces().get(template.face_start..end) else {
                    return Err(FinalError::Device {
                        reason: "a template face range lies outside the BVH's face list".to_owned(),
                    });
                };
                templates.push(template_plan(faces, template.face_start)?);
            }
        } else {
            templates.push(template_plan(bvh.faces(), 0)?);
        }
        // The explicit table is built template by template, in the same face order the BLAS uses.
        let mut mapping = RtFaceMap::default();
        for template in &templates {
            let map_start = u32::try_from(mapping.entries.len()).map_err(|_| FinalError::RtSceneLimit {
                what: "mapping entries",
                count: mapping.entries.len(),
                max: u32::MAX as usize,
            })?;
            let primitive_count = template.face_count();
            mapping.templates.push(RtTemplateMap { map_start, primitive_count, geometry_count: 1 });
            for primitive in 0..primitive_count {
                let face_id = template.face_start.checked_add(primitive).ok_or(FinalError::RtSceneLimit {
                    what: "mapping entries",
                    count: face_id_limit(template.face_start, primitive) as usize,
                    max: u32::MAX as usize,
                })?;
                mapping.entries.push(face_id);
            }
        }
        let mut instances: Vec<RtInstancePlan> = Vec::new();
        if bvh.is_instanced() {
            for instance in bvh.instances() {
                let template = u32::try_from(instance.template).map_err(|_| FinalError::RtSceneLimit {
                    what: "templates",
                    count: instance.template,
                    max: u32::MAX as usize,
                })?;
                if usize::try_from(template).map_or(true, |index| index >= templates.len()) {
                    return Err(FinalError::Device {
                        reason: "an instance names a template the BVH does not carry".to_owned(),
                    });
                }
                push_instance(&mut instances, RtInstancePlan { template, transform: instance.transform })?;
            }
        } else if !bvh.faces().is_empty() {
            push_instance(&mut instances, RtInstancePlan { template: 0, transform: DMat4::IDENTITY })?;
        }
        Ok(Self { templates, instances, mapping, material_revision })
    }

    fn same_topology(&self, next: &Self) -> bool {
        self.templates.len() == next.templates.len()
            && self
                .templates
                .iter()
                .zip(&next.templates)
                .all(|(old, new)| old.face_count() == new.face_count() && old.face_start == new.face_start)
    }

    fn same_vertices(&self, next: &Self) -> bool {
        self.templates.len() == next.templates.len()
            && self.templates.iter().zip(&next.templates).all(|(old, new)| {
                old.vertices.len() == new.vertices.len()
                    && old
                        .vertices
                        .iter()
                        .zip(&new.vertices)
                        .all(|(left, right)| left.iter().zip(right).all(|(a, b)| a.to_bits() == b.to_bits()))
            })
    }

    fn same_instances(&self, next: &Self) -> bool {
        self.instances.len() == next.instances.len()
            && self
                .instances
                .iter()
                .zip(&next.instances)
                .all(|(old, new)| old.template == new.template && same_transform(old.transform, new.transform))
    }

    fn same_instance_templates(&self, next: &Self) -> bool {
        self.instances.len() == next.instances.len()
            && self.instances.iter().zip(&next.instances).all(|(old, new)| old.template == new.template)
    }

    fn instance_templates(&self) -> Vec<u32> {
        self.instances.iter().map(|instance| instance.template).collect()
    }
}

/// The face-id sum one mapping entry would have needed, for a refusal sentence without a panic.
fn face_id_limit(face_start: u32, primitive: u32) -> u32 {
    face_start.saturating_add(primitive)
}

fn template_plan(faces: &[crate::soup::Face], face_start: usize) -> Result<RtTemplatePlan, FinalError> {
    if faces.len() > MAX_TRIANGLES {
        return Err(FinalError::TooManyTriangles { count: faces.len(), max: MAX_TRIANGLES });
    }
    let face_start = u32::try_from(face_start).map_err(|_| FinalError::RtSceneLimit {
        what: "faces",
        count: face_start,
        max: u32::MAX as usize,
    })?;
    let mut vertices = Vec::with_capacity(faces.len().saturating_mul(3));
    let mut indices = Vec::with_capacity(faces.len().saturating_mul(3));
    for face in faces {
        let base = u32::try_from(indices.len()).map_err(|_| FinalError::RtSceneLimit {
            what: "vertex indices",
            count: indices.len(),
            max: u32::MAX as usize,
        })?;
        for vertex in face.triangle.vertices() {
            vertices.push([vertex.x as f32, vertex.y as f32, vertex.z as f32]);
        }
        indices.extend_from_slice(&[base, base.saturating_add(1), base.saturating_add(2)]);
    }
    Ok(RtTemplatePlan { face_start, vertices, indices })
}

fn push_instance(instances: &mut Vec<RtInstancePlan>, instance: RtInstancePlan) -> Result<(), FinalError> {
    if instances.len() >= MAX_RT_INSTANCES {
        return Err(FinalError::RtSceneLimit {
            what: "instances",
            count: instances.len().saturating_add(1),
            max: MAX_RT_INSTANCES,
        });
    }
    instances.push(instance);
    Ok(())
}

/// The 24-bit key one TLAS instance carries, or a refusal past its range.
pub(crate) fn instance_custom_data(index: usize) -> Result<u32, FinalError> {
    if index >= MAX_RT_INSTANCES {
        return Err(FinalError::RtSceneLimit {
            what: "instances",
            count: index.saturating_add(1),
            max: MAX_RT_INSTANCES,
        });
    }
    u32::try_from(index).map_err(|_| FinalError::RtSceneLimit {
        what: "instances",
        count: index,
        max: MAX_RT_INSTANCES,
    })
}

fn same_transform(left: DMat4, right: DMat4) -> bool {
    left.to_cols_array().iter().zip(right.to_cols_array().iter()).all(|(a, b)| a.to_bits() == b.to_bits())
}

/// The row-major 3x4 affine transform wgpu's TLAS instance expects from a rigid `DMat4`.
pub(crate) fn transform_3x4_row_major(transform: DMat4) -> [f32; 12] {
    // glam stores columns, so column c row r is `cols[c * 4 + r]`; the TLAS stores rows.
    let c = transform.to_cols_array();
    [
        c[0] as f32,
        c[4] as f32,
        c[8] as f32,
        c[12] as f32,
        c[1] as f32,
        c[5] as f32,
        c[9] as f32,
        c[13] as f32,
        c[2] as f32,
        c[6] as f32,
        c[10] as f32,
        c[14] as f32,
    ]
}

/// What one `prepare` changed, so the tracer can count builds and uploaded bytes (Y84).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RtUpdate {
    /// Bytes uploaded into vertex, index, mapping or instance-key buffers.
    pub(crate) bytes: u64,
    /// How many BLAS objects were built in this update.
    pub(crate) blas_builds: usize,
    /// Whether the TLAS was rebuilt in this update (zero or one).
    pub(crate) tlas_builds: usize,
    /// Whether the mapping table was rebuilt in this update (zero or one).
    pub(crate) mapping_builds: usize,
}

/// The device-resident acceleration structures built from one BVH and an explicit face map.
pub(crate) struct RtScene {
    plan: Option<RtPlan>,
    blas: Vec<Option<wgpu::Blas>>,
    buffers: Vec<Option<RtBuffers>>,
    tlas: Option<wgpu::Tlas>,
    /// The one storage buffer the RT shader reads (Y85): mapping entries, template descriptors and
    /// instance-template keys, in that order, at the word offsets in `layout`.
    tables_buffer: Option<wgpu::Buffer>,
    /// `[template_base, template_count, instance_base, instance_count]` in `tables_buffer`.
    layout: [u32; 4],
    blas_dirty: bool,
    tlas_dirty: bool,
    blas_builds: usize,
    tlas_builds: usize,
    mapping_builds: usize,
    uploaded_bytes: u64,
}

impl RtScene {
    /// A scene with no plans or GPU resources yet.
    pub(crate) fn new() -> Self {
        Self {
            plan: None,
            blas: Vec::new(),
            buffers: Vec::new(),
            tlas: None,
            tables_buffer: None,
            layout: [0; 4],
            blas_dirty: false,
            tlas_dirty: false,
            blas_builds: 0,
            tlas_builds: 0,
            mapping_builds: 0,
            uploaded_bytes: 0,
        }
    }

    /// Updates the scene resources from `bvh` under the cache keys topology/vertex/instances and
    /// the material revision. GPU build commands are recorded lazily until [`Self::submit`].
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        bvh: &Bvh,
        material_revision: u64,
    ) -> Result<RtUpdate, FinalError> {
        if !device.features().contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY) {
            return Err(FinalError::Device { reason: "the device does not enable EXPERIMENTAL_RAY_QUERY".to_owned() });
        }
        let plan = RtPlan::from_bvh(bvh, material_revision)?;
        let first = self.plan.is_none();
        let topology_same = !first && self.plan.as_ref().is_some_and(|old| old.same_topology(&plan));
        let vertex_same = !first && self.plan.as_ref().is_some_and(|old| old.same_vertices(&plan));
        let instances_same = !first && self.plan.as_ref().is_some_and(|old| old.same_instances(&plan));
        let material_same =
            !first && self.plan.as_ref().is_some_and(|old| old.material_revision == plan.material_revision);
        if topology_same && vertex_same && instances_same {
            if !material_same && let Some(old) = self.plan.as_mut() {
                old.material_revision = plan.material_revision;
            }
            return Ok(RtUpdate::default());
        }
        let blas_rebuild = first || !topology_same || !vertex_same;
        let tlas_rebuild = first || blas_rebuild || !instances_same;
        let mapping_rebuild = first || !topology_same;
        let instance_keys_rebuild = first || !self.plan.as_ref().is_some_and(|old| old.same_instance_templates(&plan));
        let mapping_data = plan.mapping.entries.clone();
        let template_data = plan.mapping.gpu_templates();
        let instance_templates = plan.instance_templates();
        let template_base = u32::try_from(mapping_data.len()).map_err(|_| FinalError::RtSceneLimit {
            what: "mapping entries",
            count: mapping_data.len(),
            max: u32::MAX as usize,
        })?;
        let template_count = u32::try_from(template_data.len()).map_err(|_| FinalError::RtSceneLimit {
            what: "templates",
            count: template_data.len(),
            max: u32::MAX as usize,
        })?;
        let template_words = template_count.checked_mul(4).ok_or(FinalError::RtSceneLimit {
            what: "template table words",
            count: template_count as usize,
            max: u32::MAX as usize / 4,
        })?;
        let instance_base = template_base.checked_add(template_words).ok_or(FinalError::RtSceneLimit {
            what: "instance keys",
            count: template_base as usize + template_words as usize,
            max: u32::MAX as usize,
        })?;
        let instance_count = u32::try_from(instance_templates.len()).map_err(|_| FinalError::RtSceneLimit {
            what: "instances",
            count: instance_templates.len(),
            max: MAX_RT_INSTANCES,
        })?;
        let layout = [template_base, template_count, instance_base, instance_count];
        let tables_rebuild = mapping_rebuild || instance_keys_rebuild;
        let mut table_words = Vec::new();
        if tables_rebuild {
            table_words.reserve(
                mapping_data
                    .len()
                    .saturating_add(template_data.len().saturating_mul(4))
                    .saturating_add(instance_templates.len()),
            );
            table_words.extend_from_slice(&mapping_data);
            for template in &template_data {
                table_words.extend_from_slice(&[
                    template.map_start,
                    template.primitive_count,
                    template.geometry_count,
                    template.pad,
                ]);
            }
            table_words.extend_from_slice(&instance_templates);
        }
        let old_blas = &self.blas;
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let pending = (|| -> Result<PendingRt, FinalError> {
            let mut pending = PendingRt::default();
            if mapping_rebuild {
                pending.mapping_builds = 1;
            }
            if tables_rebuild {
                let tables_buffer = storage_buffer(device, "Z3L RT scene tables", &table_words);
                pending.bytes = pending.bytes.saturating_add(u32_bytes(&table_words));
                pending.tables_buffer = Some(tables_buffer);
            }
            if blas_rebuild {
                let mut blas = Vec::with_capacity(plan.templates.len());
                let mut buffers = Vec::with_capacity(plan.templates.len());
                for template in &plan.templates {
                    if template.face_count() == 0 {
                        blas.push(None);
                        buffers.push(None);
                        continue;
                    }
                    let vertex_count =
                        u32::try_from(template.vertices.len()).map_err(|_| FinalError::RtSceneLimit {
                            what: "vertices",
                            count: template.vertices.len(),
                            max: u32::MAX as usize,
                        })?;
                    let index_count = u32::try_from(template.indices.len()).map_err(|_| FinalError::RtSceneLimit {
                        what: "indices",
                        count: template.indices.len(),
                        max: u32::MAX as usize,
                    })?;
                    let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("Z3L RT template vertices"),
                        contents: bytemuck::cast_slice(&template.vertices),
                        usage: wgpu::BufferUsages::BLAS_INPUT,
                    });
                    let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("Z3L RT template indices"),
                        contents: bytemuck::cast_slice(&template.indices),
                        usage: wgpu::BufferUsages::BLAS_INPUT,
                    });
                    let size = wgpu::BlasTriangleGeometrySizeDescriptor {
                        vertex_format: wgpu::VertexFormat::Float32x3,
                        vertex_count,
                        index_format: Some(wgpu::IndexFormat::Uint32),
                        index_count: Some(index_count),
                        flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
                    };
                    let blas_object = device.create_blas(
                        &wgpu::CreateBlasDescriptor {
                            label: Some("Z3L RT template BLAS"),
                            flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                            update_mode: wgpu::AccelerationStructureUpdateMode::Build,
                        },
                        wgpu::BlasGeometrySizeDescriptors::Triangles { descriptors: vec![size] },
                    );
                    pending.bytes = pending
                        .bytes
                        .saturating_add(vertex_bytes(&template.vertices))
                        .saturating_add(u32_bytes(&template.indices));
                    pending.blas_builds = pending.blas_builds.saturating_add(1);
                    blas.push(Some(blas_object));
                    buffers.push(Some(RtBuffers { vertices: vertex_buffer, indices: index_buffer }));
                }
                pending.blas = Some(blas);
                pending.buffers = Some(buffers);
            }
            if tlas_rebuild {
                let max_instances = u32::try_from(plan.instances.len().max(1)).map_err(|_| {
                    FinalError::RtSceneLimit { what: "instances", count: plan.instances.len(), max: MAX_RT_INSTANCES }
                })?;
                let mut tlas = device.create_tlas(&wgpu::CreateTlasDescriptor {
                    label: Some("Z3L RT scene TLAS"),
                    max_instances,
                    flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                    update_mode: wgpu::AccelerationStructureUpdateMode::Build,
                });
                let blas_source = pending.blas.as_deref().unwrap_or(old_blas.as_slice());
                for (index, instance) in plan.instances.iter().enumerate() {
                    let template_index = usize::try_from(instance.template).map_err(|_| FinalError::RtSceneLimit {
                        what: "templates",
                        count: instance.template as usize,
                        max: u32::MAX as usize,
                    })?;
                    let Some(Some(blas)) = blas_source.get(template_index) else {
                        return Err(FinalError::Device {
                            reason: format!("the ray-tracing scene has an instance of an empty template at {index}"),
                        });
                    };
                    let Some(slot) = tlas.get_mut_single(index) else {
                        return Err(FinalError::Device {
                            reason: "the TLAS does not hold the slot its instance count asked for".to_owned(),
                        });
                    };
                    *slot = Some(wgpu::TlasInstance::new(
                        blas,
                        transform_3x4_row_major(instance.transform),
                        instance_custom_data(index)?,
                        0xFF,
                    ));
                }
                pending.tlas = Some(tlas);
                pending.tlas_builds = 1;
            }
            Ok(pending)
        })();
        let refusal = pollster::block_on(scope.pop());
        if let Some(error) = refusal {
            return Err(FinalError::Device { reason: format!("the ray-tracing scene could not be created: {error}") });
        }
        let pending = pending?;
        if let Some(tables_buffer) = pending.tables_buffer {
            self.tables_buffer = Some(tables_buffer);
        }
        if let Some(blas) = pending.blas {
            self.blas = blas;
            self.blas_dirty = true;
        }
        if let Some(buffers) = pending.buffers {
            self.buffers = buffers;
        }
        if let Some(tlas) = pending.tlas {
            self.tlas = Some(tlas);
            self.tlas_dirty = true;
        }
        self.mapping_builds = self.mapping_builds.saturating_add(pending.mapping_builds);
        self.blas_builds = self.blas_builds.saturating_add(pending.blas_builds);
        self.tlas_builds = self.tlas_builds.saturating_add(pending.tlas_builds);
        self.uploaded_bytes = self.uploaded_bytes.saturating_add(pending.bytes);
        self.layout = layout;
        self.plan = Some(plan);
        Ok(RtUpdate {
            bytes: pending.bytes,
            blas_builds: pending.blas_builds,
            tlas_builds: pending.tlas_builds,
            mapping_builds: pending.mapping_builds,
        })
    }

    /// Records and submits the pending BLAS/TLAS builds, if any.
    pub(crate) fn submit(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> Result<(), FinalError> {
        if !self.blas_dirty && !self.tlas_dirty {
            return Ok(());
        }
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let submitted = (|| -> Result<bool, FinalError> {
            let Some(plan) = self.plan.as_ref() else {
                return Ok(false);
            };
            let mut sizes: Vec<wgpu::BlasTriangleGeometrySizeDescriptor> = Vec::new();
            let mut geometry_templates: Vec<usize> = Vec::new();
            if self.blas_dirty {
                for (index, template) in plan.templates.iter().enumerate() {
                    if template.face_count() == 0 {
                        continue;
                    }
                    let vertex_count =
                        u32::try_from(template.vertices.len()).map_err(|_| FinalError::RtSceneLimit {
                            what: "vertices",
                            count: template.vertices.len(),
                            max: u32::MAX as usize,
                        })?;
                    let index_count = u32::try_from(template.indices.len()).map_err(|_| FinalError::RtSceneLimit {
                        what: "indices",
                        count: template.indices.len(),
                        max: u32::MAX as usize,
                    })?;
                    sizes.push(wgpu::BlasTriangleGeometrySizeDescriptor {
                        vertex_format: wgpu::VertexFormat::Float32x3,
                        vertex_count,
                        index_format: Some(wgpu::IndexFormat::Uint32),
                        index_count: Some(index_count),
                        flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
                    });
                    geometry_templates.push(index);
                }
            }
            let mut entries: Vec<wgpu::BlasBuildEntry<'_>> = Vec::with_capacity(sizes.len());
            for (size_index, template_index) in geometry_templates.iter().copied().enumerate() {
                let Some(size) = sizes.get(size_index) else { continue };
                let Some(Some(blas)) = self.blas.get(template_index) else { continue };
                let Some(Some(buffers)) = self.buffers.get(template_index) else { continue };
                entries.push(wgpu::BlasBuildEntry {
                    blas,
                    geometry: wgpu::BlasGeometries::TriangleGeometries(vec![wgpu::BlasTriangleGeometry {
                        size,
                        vertex_buffer: &buffers.vertices,
                        first_vertex: 0,
                        vertex_stride: 12,
                        index_buffer: Some(&buffers.indices),
                        first_index: Some(0),
                        transform_buffer: None,
                        transform_buffer_offset: None,
                    }]),
                });
            }
            let build_tlas = self.tlas_dirty;
            let tlas_refs: Vec<&wgpu::Tlas> = if build_tlas { self.tlas.iter().collect() } else { Vec::new() };
            if entries.is_empty() && tlas_refs.is_empty() {
                return Ok(false);
            }
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Z3L RT scene acceleration build"),
            });
            encoder.build_acceleration_structures(entries.iter(), tlas_refs);
            queue.submit([encoder.finish()]);
            Ok(true)
        })();
        let refusal = pollster::block_on(scope.pop());
        if let Some(error) = refusal {
            return Err(FinalError::Device {
                reason: format!("the ray-tracing acceleration build was refused: {error}"),
            });
        }
        submitted?;
        self.blas_dirty = false;
        self.tlas_dirty = false;
        Ok(())
    }

    /// The explicit mapping table of the current plan.
    #[cfg(test)]
    pub(crate) fn mapping(&self) -> Option<&RtFaceMap> {
        self.plan.as_ref().map(|plan| &plan.mapping)
    }

    /// The table word offsets the RT integrator's uniform carries (Y85):
    /// `[template_base, template_count, instance_base, instance_count]`.
    pub(crate) fn layout(&self) -> [u32; 4] {
        self.layout
    }

    /// The built top-level acceleration structure, for binding group 2 of the integrator (Y85).
    pub(crate) fn tlas(&self) -> Option<&wgpu::Tlas> {
        self.tlas.as_ref()
    }

    /// The combined mapping/template/instance-key storage buffer (Y85).
    pub(crate) fn tables_buffer(&self) -> Option<&wgpu::Buffer> {
        self.tables_buffer.as_ref()
    }

    /// Probes one batch of rays against the built TLAS and returns each hit's raw ray-query
    /// fields plus the face the mapping table resolves (Y84 test contract).
    #[cfg(test)]
    pub(crate) fn probe(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rays: &[(geom::DVec3, geom::DVec3)],
        t_min: f32,
        t_max: f32,
    ) -> Result<Vec<RtProbeHit>, FinalError> {
        if rays.is_empty() {
            return Ok(Vec::new());
        }
        let Some(tlas) = self.tlas.as_ref() else {
            return Err(FinalError::Device { reason: "the RT scene has no TLAS to probe".to_owned() });
        };
        let Some(tables_buffer) = self.tables_buffer.as_ref() else {
            return Err(FinalError::Device { reason: "the RT scene has no table buffer".to_owned() });
        };
        let params = storage_buffer(device, "Z3L RT probe params", &self.layout);
        if t_min < 0.0 || t_max <= t_min {
            return Err(FinalError::Device {
                reason: format!("a probe ray needs t_min < t_max, got {t_min}..{t_max}"),
            });
        }
        let inputs: Vec<RtProbeRay> = rays
            .iter()
            .map(|(origin, direction)| RtProbeRay {
                origin: [origin.x as f32, origin.y as f32, origin.z as f32],
                t_max,
                direction: [direction.x as f32, direction.y as f32, direction.z as f32],
                pad: 0,
            })
            .collect();
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let ray_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Z3L RT probe rays"),
            contents: bytemuck::cast_slice(&inputs),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let output_bytes = (rays.len() as u64).saturating_mul(std::mem::size_of::<RtProbeHit>() as u64);
        let output = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Z3L RT probe output"),
            size: output_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Z3L RT probe readback"),
            size: output_bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Z3L RT probe shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("rt_probe.wgsl").into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Z3L RT probe pipeline"),
            layout: None,
            module: &shader,
            entry_point: Some("main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Z3L RT probe bindings"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: tlas.as_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: ray_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: output.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: tables_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: params.as_entire_binding() },
            ],
        });
        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("Z3L RT probe") });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Z3L RT probe dispatch"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.dispatch_workgroups((rays.len() as u32).div_ceil(64).max(1), 1, 1);
        }
        encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, output_bytes);
        queue.submit([encoder.finish()]);
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(FinalError::Device {
                reason: format!("the ray-query probe was refused by validation: {error}"),
            });
        }
        let slice = readback.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| FinalError::Device { reason: format!("the probe could not wait: {error}") })?;
        receiver
            .recv()
            .map_err(|error| FinalError::Device { reason: format!("the probe read-back signalled nothing: {error}") })?
            .map_err(|error| FinalError::Device { reason: format!("the probe read-back did not map: {error}") })?;
        let view = slice
            .get_mapped_range()
            .map_err(|error| FinalError::Device { reason: format!("the probe range was unavailable: {error}") })?;
        let hits: Vec<RtProbeHit> = bytemuck::cast_slice::<u8, RtProbeHit>(&view).to_vec();
        drop(view);
        readback.unmap();
        if hits.len() != rays.len() {
            return Err(FinalError::Device {
                reason: format!("the probe returned {} hits for {} rays", hits.len(), rays.len()),
            });
        }
        Ok(hits)
    }
}

#[derive(Default)]
struct PendingRt {
    bytes: u64,
    blas_builds: usize,
    tlas_builds: usize,
    mapping_builds: usize,
    tables_buffer: Option<wgpu::Buffer>,
    blas: Option<Vec<Option<wgpu::Blas>>>,
    buffers: Option<Vec<Option<RtBuffers>>>,
    tlas: Option<wgpu::Tlas>,
}

fn storage_buffer<T: bytemuck::Pod>(device: &wgpu::Device, label: &str, values: &[T]) -> wgpu::Buffer {
    let bytes = bytemuck::cast_slice(values);
    let contents = if bytes.is_empty() { vec![0u8; std::mem::size_of::<T>().max(1)] } else { bytes.to_vec() };
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: &contents,
        usage: wgpu::BufferUsages::STORAGE,
    })
}

fn u32_bytes(values: &[u32]) -> u64 {
    (values.len().max(1) as u64).saturating_mul(4)
}

fn vertex_bytes(values: &[[f32; 3]]) -> u64 {
    (values.len() as u64).saturating_mul(12).max(12)
}

/// One probe ray as the test shader reads it.
#[cfg(test)]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct RtProbeRay {
    origin: [f32; 3],
    t_max: f32,
    direction: [f32; 3],
    pad: u32,
}

/// One committed triangle hit read back from the probe.
#[cfg(test)]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct RtProbeHit {
    pub(crate) t: f32,
    pub(crate) instance: u32,
    pub(crate) instance_index: u32,
    pub(crate) template: u32,
    pub(crate) geometry: u32,
    pub(crate) primitive: u32,
    pub(crate) face: u32,
    pub(crate) front_face: u32,
    pub(crate) bary_u: f32,
    pub(crate) bary_v: f32,
    pub(crate) hit: u32,
    pub(crate) pad: u32,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use geom::{DQuat, DVec3};

    use super::*;
    use crate::bvh::Bvh;
    use crate::ray::Triangle;
    use crate::soup::{Face, Instance as SoupInstance, Soup, Template as SoupTemplate};

    fn face(origin: DVec3) -> Face {
        Face::matte(
            Triangle::new(origin, origin + DVec3::new(10.0, 0.0, 0.0), origin + DVec3::new(0.0, 10.0, 0.0)),
            [0.5; 3],
        )
    }

    #[test]
    fn the_mapping_table_maps_template_geometry_primitive_to_face_id() {
        let mut soup = Soup::default();
        soup.faces.push(face(DVec3::ZERO));
        soup.faces.push(face(DVec3::new(0.0, 0.0, 1.0)));
        soup.faces.push(face(DVec3::new(20.0, 0.0, 0.0)));
        soup.templates.push(SoupTemplate { faces: 0..2 });
        soup.templates.push(SoupTemplate { faces: 2..3 });
        soup.instances.push(SoupInstance { template: 0, transform: DMat4::IDENTITY });
        soup.instances
            .push(SoupInstance { template: 1, transform: DMat4::from_translation(DVec3::new(0.0, 50.0, 0.0)) });
        let tree = Bvh::from_soup(&soup);
        let plan = RtPlan::from_bvh(&tree, 1).expect("a plan from the soup");
        assert_eq!(plan.mapping.template_count(), 2);
        assert_eq!(plan.mapping.len(), 3);
        assert_eq!(plan.mapping.face_of(0, 0, 0), Some(0));
        assert_eq!(plan.mapping.face_of(0, 0, 1), Some(1));
        assert_eq!(plan.mapping.face_of(1, 0, 0), Some(2));
        assert_eq!(plan.mapping.face_of(0, 0, 2), None, "a primitive past the template is unmapped");
        assert_eq!(plan.mapping.face_of(0, 1, 0), None, "there is one geometry per template");
        assert_eq!(plan.mapping.face_of(2, 0, 0), None, "an unknown template is unmapped");
    }

    #[test]
    fn the_row_major_transform_places_translation_in_the_last_column() {
        let rotation = DMat4::from_quat(DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2));
        let transform = DMat4::from_translation(DVec3::new(120.0, -35.0, 7.0)) * rotation;
        let matrix = transform_3x4_row_major(transform);
        assert_eq!(matrix[3], 120.0, "row 0, column 3 is X translation");
        assert_eq!(matrix[7], -35.0, "row 1, column 3 is Y translation");
        assert_eq!(matrix[11], 7.0, "row 2, column 3 is Z translation");
        let point = DVec3::new(10.0, 20.0, 30.0);
        let expected = transform.transform_point3(point);
        let [px, py, pz] = [point.x as f32, point.y as f32, point.z as f32];
        let mapped = [
            matrix[0] * px + matrix[1] * py + matrix[2] * pz + matrix[3],
            matrix[4] * px + matrix[5] * py + matrix[6] * pz + matrix[7],
            matrix[8] * px + matrix[9] * py + matrix[10] * pz + matrix[11],
        ];
        for axis in 0..3 {
            assert!((mapped[axis] - expected[axis] as f32).abs() < 1.0e-3, "{matrix:?}");
        }
    }

    #[test]
    fn an_instance_key_is_a_24_bit_value_and_the_boundary_is_refused() {
        assert_eq!(instance_custom_data(0).expect("zero"), 0);
        let max_index = MAX_RT_INSTANCES - 1;
        assert_eq!(instance_custom_data(max_index).expect("the last key"), (1 << 24) - 1);
        let error = instance_custom_data(MAX_RT_INSTANCES).expect_err("one past the 24-bit range is refused");
        assert!(matches!(error, FinalError::RtSceneLimit { what: "instances", .. }), "{error}");
    }

    #[test]
    fn an_empty_bvh_builds_an_empty_plan_without_templates_or_instances() {
        let tree = Bvh::build(Vec::new());
        let plan = RtPlan::from_bvh(&tree, 4).expect("an empty plan");
        assert_eq!(plan.templates.len(), 1, "an ordinary tree carries one empty template");
        assert!(plan.instances.is_empty());
        assert_eq!(plan.mapping.len(), 0);
        assert_eq!(plan.mapping.face_of(0, 0, 0), None);
    }
}
