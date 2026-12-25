//! Deterministic triangle-mesh export: binary glTF (`.glb`) and binary STL.
//!
//! The writer takes evaluated geometry only — local meshes in millimetres (Z-up), a rigid world
//! transform in millimetres and an optional basic PBR material — so it has no document, kernel or
//! window dependency and the same value always produces the same bytes.
//!
//! Two format conventions are fixed and converted once at this boundary:
//!
//! - **GLB** is binary glTF 2.0 in metres, Y-up. A local point `(x, y, z)` becomes
//!   `(x, z, -y) * 0.001`, and the node matrix carries the world transform conjugated into glTF
//!   space. Nodes keep their names, one mesh per part, always emit `NORMAL` and carry basic PBR
//!   colours (`baseColorFactor`, `metallicFactor`, `roughnessFactor`) from the render material
//!   library. Textures, images and samplers are never embedded: the file is a clean exchange model.
//! - **STL** is binary STL only, in millimetres and Z-up. World transforms are baked into the
//!   vertices, the 80-byte header is fixed and each facet normal is derived from the written
//!   triangle.
//!
//! Writing is atomic: the bytes are built in memory, written to a sibling temporary file, synced
//! and then linked or renamed into place. An existing file is refused readably unless the caller
//! explicitly asks to overwrite it.

use std::ffi::OsString;
use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use geom::{DMat4, DVec3, MeshData};

use crate::error::ExportError;

/// The mesh formats this writer can produce.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeshFormat {
    /// Binary glTF 2.0: metres, Y-up, embedded buffer, node names, transforms and basic materials.
    Glb,
    /// Binary STL: millimetres, Z-up, world transforms baked into triangle vertices.
    Stl,
}

impl MeshFormat {
    /// The file extension, without the dot, in lower case.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Glb => "glb",
            Self::Stl => "stl",
        }
    }

    /// The format a path's extension names, case-insensitively.
    pub fn from_path(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?;
        if extension.eq_ignore_ascii_case("glb") {
            Some(Self::Glb)
        } else if extension.eq_ignore_ascii_case("stl") {
            Some(Self::Stl)
        } else {
            None
        }
    }
}

/// The basic PBR surface a glTF material carries from the render library.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshMaterial {
    /// Linear RGBA base colour.
    pub color: [f32; 4],
    /// Microfacet roughness, `0..=1`.
    pub roughness: f32,
    /// Metalness, `0..=1`.
    pub metallic: f32,
}

/// One named triangle mesh: its local geometry, its world transform and its material.
#[derive(Clone, Debug)]
pub struct MeshPart {
    name: String,
    mesh: Arc<MeshData>,
    world_transform: DMat4,
    material: Option<MeshMaterial>,
}

impl MeshPart {
    /// A part with a name, local geometry in millimetres (Z-up), a world transform in millimetres
    /// and an optional basic PBR material.
    pub fn new(
        name: impl Into<String>,
        mesh: Arc<MeshData>,
        world_transform: DMat4,
        material: Option<MeshMaterial>,
    ) -> Self {
        Self { name: name.into(), mesh, world_transform, material }
    }

    /// The node name written to GLB (STL carries no names).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The local mesh in millimetres, Z-up.
    pub fn mesh(&self) -> &MeshData {
        &self.mesh
    }

    /// The local-to-world rigid transform in millimetres.
    pub const fn world_transform(&self) -> DMat4 {
        self.world_transform
    }

    /// The basic PBR material, when the part names one.
    pub const fn material(&self) -> Option<MeshMaterial> {
        self.material
    }
}

/// What a mesh export wrote: counts a caller can print without reopening the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeshSummary {
    /// The format written.
    pub format: MeshFormat,
    /// How many parts (GLB nodes) were written.
    pub parts: usize,
    /// How many vertices were written across all parts.
    pub vertices: usize,
    /// How many triangles were written across all parts.
    pub triangles: usize,
    /// The size of the written file in bytes.
    pub bytes: usize,
}

/// A complete mesh export: named parts in deterministic order.
#[derive(Clone, Debug, Default)]
pub struct MeshScene {
    parts: Vec<MeshPart>,
}

impl MeshScene {
    /// An empty export.
    pub const fn new() -> Self {
        Self { parts: Vec::new() }
    }

    /// Builds an export from parts in the order they should be written.
    pub fn from_parts(parts: Vec<MeshPart>) -> Self {
        Self { parts }
    }

    /// Adds one part.
    pub fn push(&mut self, part: MeshPart) {
        self.parts.push(part);
    }

    /// The parts in write order.
    pub fn parts(&self) -> &[MeshPart] {
        &self.parts
    }

    /// Whether no part was added.
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// How many parts the export holds.
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    /// Builds the binary glTF bytes without writing a file.
    pub fn to_glb_bytes(&self) -> Result<Vec<u8>, ExportError> {
        let ready = ready_parts(self)?;
        encode_glb(&ready)
    }

    /// Builds the binary STL bytes without writing a file.
    pub fn to_stl_bytes(&self) -> Result<Vec<u8>, ExportError> {
        let ready = ready_parts(self)?;
        encode_stl(&ready)
    }

    /// Builds the bytes of one format without writing a file.
    pub fn to_bytes(&self, format: MeshFormat) -> Result<Vec<u8>, ExportError> {
        match format {
            MeshFormat::Glb => self.to_glb_bytes(),
            MeshFormat::Stl => self.to_stl_bytes(),
        }
    }

    /// Writes one format atomically to `path`.
    ///
    /// An existing target is refused with [`ExportError::FileExists`] unless `overwrite` is true;
    /// there is no silent replacement.
    pub fn write(&self, path: &Path, format: MeshFormat, overwrite: bool) -> Result<MeshSummary, ExportError> {
        let ready = ready_parts(self)?;
        let (bytes, vertices, triangles) = match format {
            MeshFormat::Glb => {
                let (bytes, vertices, triangles) = encode_glb_counts(&ready)?;
                (bytes, vertices, triangles)
            }
            MeshFormat::Stl => {
                let (bytes, vertices, triangles) = encode_stl_counts(&ready)?;
                (bytes, vertices, triangles)
            }
        };
        write_atomic(path, &bytes, overwrite)?;
        Ok(MeshSummary { format, parts: ready.len(), vertices, triangles, bytes: bytes.len() })
    }

    /// Writes GLB atomically to `path`.
    pub fn write_glb(&self, path: &Path, overwrite: bool) -> Result<MeshSummary, ExportError> {
        self.write(path, MeshFormat::Glb, overwrite)
    }

    /// Writes binary STL atomically to `path`.
    pub fn write_stl(&self, path: &Path, overwrite: bool) -> Result<MeshSummary, ExportError> {
        self.write(path, MeshFormat::Stl, overwrite)
    }
}

/// A validated part with normals already resolved and degenerate triangles dropped.
struct ReadyPart<'a> {
    name: &'a str,
    positions: Vec<[f64; 3]>,
    normals: Option<Vec<[f64; 3]>>,
    triangles: Vec<[u32; 3]>,
    transform: DMat4,
    material: Option<MeshMaterial>,
}

impl ReadyPart<'_> {
    fn triangle_count(&self) -> usize {
        self.triangles.len()
    }
}

fn ready_parts(scene: &MeshScene) -> Result<Vec<ReadyPart<'_>>, ExportError> {
    if scene.parts.is_empty() {
        return Err(ExportError::NoGeometry);
    }
    let mut ready = Vec::with_capacity(scene.parts.len());
    for (index, part) in scene.parts.iter().enumerate() {
        ready.push(ready_part(index, part)?);
    }
    if ready.iter().all(|part| part.triangles.is_empty()) {
        return Err(ExportError::NoGeometry);
    }
    Ok(ready)
}

fn ready_part(index: usize, part: &MeshPart) -> Result<ReadyPart<'_>, ExportError> {
    let mesh = &part.mesh;
    let invalid =
        |reason: &str| ExportError::InvalidMesh { part: index, name: part.name.clone(), reason: reason.to_owned() };
    if mesh.positions.is_empty() {
        return Err(invalid("the mesh has no vertices"));
    }
    if mesh.indices.is_empty() {
        return Err(invalid("the mesh has no triangles"));
    }
    if !mesh.indices.len().is_multiple_of(3) {
        return Err(invalid("the index buffer is not a whole number of triangles"));
    }
    if !mesh.normals.is_empty() && mesh.normals.len() != mesh.positions.len() {
        return Err(invalid("the normal buffer does not match the vertex buffer"));
    }
    if !part.world_transform.is_finite() {
        return Err(invalid("the world transform is not finite"));
    }
    let mut positions = Vec::with_capacity(mesh.positions.len());
    for position in &mesh.positions {
        let point = DVec3::new(f64::from(position[0]), f64::from(position[1]), f64::from(position[2]));
        if !point.is_finite() {
            return Err(invalid("a vertex position is not finite"));
        }
        positions.push(point.to_array());
    }
    let vertex_count = u32::try_from(positions.len())
        .map_err(|_| invalid("the mesh has more vertices than a 32-bit index can address"))?;
    let mut triangles = Vec::with_capacity(mesh.indices.len() / 3);
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = [triangle[0], triangle[1], triangle[2]];
        if a >= vertex_count || b >= vertex_count || c >= vertex_count {
            return Err(invalid("a triangle names a vertex outside the vertex buffer"));
        }
        if a == b || b == c || a == c {
            continue;
        }
        let (Some(pa), Some(pb), Some(pc)) = (
            positions.get(a as usize).copied(),
            positions.get(b as usize).copied(),
            positions.get(c as usize).copied(),
        ) else {
            return Err(invalid("a triangle names a vertex outside the vertex buffer"));
        };
        if face_normal(DVec3::from(pa), DVec3::from(pb), DVec3::from(pc)).is_none() {
            continue;
        }
        triangles.push([a, b, c]);
    }
    if triangles.is_empty() {
        return Err(ExportError::NoGeometry);
    }
    let normals = if mesh.normals.is_empty() {
        None
    } else {
        let mut normals = Vec::with_capacity(mesh.normals.len());
        for normal in &mesh.normals {
            let vector = DVec3::new(f64::from(normal[0]), f64::from(normal[1]), f64::from(normal[2]));
            if !vector.is_finite() {
                return Err(invalid("a vertex normal is not finite"));
            }
            let unit = vector.try_normalize().unwrap_or(DVec3::ZERO);
            normals.push(unit.to_array());
        }
        Some(normals)
    };
    Ok(ReadyPart {
        name: &part.name,
        positions,
        normals,
        triangles,
        transform: part.world_transform,
        material: part.material,
    })
}

/// The unit normal of a triangle, or `None` when its corners are collinear or coincident.
fn face_normal(a: DVec3, b: DVec3, c: DVec3) -> Option<DVec3> {
    let normal = (b - a).cross(c - a);
    if !normal.is_finite() {
        return None;
    }
    let length = normal.length();
    if length <= 1.0e-12 {
        return None;
    }
    Some(normal / length)
}

/// Document Z-up to glTF Y-up: `(x, y, z)` becomes `(x, z, -y)`.
fn z_up_to_gltf(point: DVec3) -> DVec3 {
    DVec3::new(point.x, point.z, -point.y)
}

/// glTF Y-up back to document Z-up: `(x, y, z)` becomes `(x, -z, y)`.
fn gltf_to_z_up(point: DVec3) -> DVec3 {
    DVec3::new(point.x, -point.z, point.y)
}

/// The glTF node matrix of a world transform: `C_m · W · C_m⁻¹`, where `C_m` turns millimetres Z-up
/// into metres Y-up.
fn gltf_node_matrix(world: DMat4) -> DMat4 {
    let column = |axis: DVec3| {
        let ours = gltf_to_z_up(axis);
        z_up_to_gltf(world.transform_vector3(ours))
    };
    let x = column(DVec3::X);
    let y = column(DVec3::Y);
    let z = column(DVec3::Z);
    let translation = z_up_to_gltf(world.transform_point3(DVec3::ZERO)) * 0.001;
    DMat4::from_cols(x.extend(0.0), y.extend(0.0), z.extend(0.0), translation.extend(1.0))
}

/// One prepared glTF mesh: positions and normals in glTF metres/Y-up, and indices.
struct GltfMeshData {
    name: String,
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    indices: Vec<u32>,
    matrix: [f64; 16],
    material: Option<usize>,
}

fn gltf_part(index: usize, part: &ReadyPart<'_>) -> Result<GltfMeshData, ExportError> {
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let invalid = || ExportError::InvalidMesh {
        part: index,
        name: part.name.to_owned(),
        reason: "a triangle names a vertex outside the vertex buffer".to_owned(),
    };
    if let Some(source_normals) = &part.normals {
        positions.reserve(part.positions.len());
        normals.reserve(part.positions.len());
        for (position, normal) in part.positions.iter().zip(source_normals) {
            let p = z_up_to_gltf(DVec3::from(*position)) * 0.001;
            positions.push([p.x as f32, p.y as f32, p.z as f32]);
            let n = z_up_to_gltf(DVec3::from(*normal)).try_normalize().unwrap_or(DVec3::Z);
            normals.push([n.x as f32, n.y as f32, n.z as f32]);
        }
        for triangle in &part.triangles {
            for vertex in triangle {
                indices.push(*vertex);
            }
        }
    } else {
        // No source normals: emit flat-shaded corners, one triangle at a time, so every `NORMAL`
        // accessor value is the true face normal rather than a renderer's fallback.
        for triangle in &part.triangles {
            let mut corners = [DVec3::ZERO; 3];
            for (slot, index) in corners.iter_mut().zip(triangle) {
                let point = part.positions.get(*index as usize).ok_or_else(invalid)?;
                *slot = DVec3::from(*point);
            }
            let [a, b, c] = corners;
            let Some(local_normal) = face_normal(a, b, c) else { continue };
            let normal = z_up_to_gltf(local_normal).try_normalize().unwrap_or(DVec3::Y);
            let normal = [normal.x as f32, normal.y as f32, normal.z as f32];
            let base = u32::try_from(positions.len()).unwrap_or(u32::MAX);
            for point in corners {
                let p = z_up_to_gltf(point) * 0.001;
                positions.push([p.x as f32, p.y as f32, p.z as f32]);
                normals.push(normal);
            }
            indices.extend([base, base.saturating_add(1), base.saturating_add(2)]);
        }
    }
    Ok(GltfMeshData {
        name: part.name.to_owned(),
        positions,
        normals,
        indices,
        matrix: gltf_node_matrix(part.transform).to_cols_array(),
        material: None,
    })
}

/// The JSON document of a `.glb`, written in a fixed field order so the bytes are deterministic.
#[derive(serde::Serialize)]
struct GltfJson {
    asset: GltfAsset,
    scene: usize,
    scenes: Vec<GltfScene>,
    nodes: Vec<GltfNode>,
    meshes: Vec<GltfMesh>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    materials: Vec<GltfMaterial>,
    accessors: Vec<GltfAccessor>,
    #[serde(rename = "bufferViews")]
    buffer_views: Vec<GltfBufferView>,
    buffers: Vec<GltfBuffer>,
}

#[derive(serde::Serialize)]
struct GltfAsset {
    version: &'static str,
    generator: &'static str,
}

#[derive(serde::Serialize)]
struct GltfScene {
    name: &'static str,
    nodes: Vec<usize>,
}

#[derive(serde::Serialize)]
struct GltfNode {
    name: String,
    mesh: usize,
    matrix: [f64; 16],
}

#[derive(serde::Serialize)]
struct GltfMesh {
    name: String,
    primitives: Vec<GltfPrimitive>,
}

#[derive(serde::Serialize)]
struct GltfPrimitive {
    attributes: GltfAttributes,
    indices: usize,
    mode: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    material: Option<usize>,
}

#[derive(serde::Serialize)]
struct GltfAttributes {
    #[serde(rename = "POSITION")]
    position: usize,
    #[serde(rename = "NORMAL")]
    normal: usize,
}

fn gltf_material(index: usize, material: MeshMaterial) -> GltfMaterial {
    let alpha = clamp_unit(material.color[3]);
    GltfMaterial {
        name: format!("Material {index}"),
        pbr_metallic_roughness: GltfPbr {
            base_color_factor: [
                clamp_unit(material.color[0]),
                clamp_unit(material.color[1]),
                clamp_unit(material.color[2]),
                alpha,
            ],
            metallic_factor: clamp_unit(material.metallic),
            roughness_factor: clamp_unit(material.roughness),
        },
        alpha_mode: if alpha < 0.999 { Some("BLEND") } else { None },
    }
}

fn clamp_unit(value: f32) -> f32 {
    if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 }
}

#[derive(serde::Serialize)]
struct GltfMaterial {
    name: String,
    #[serde(rename = "pbrMetallicRoughness")]
    pbr_metallic_roughness: GltfPbr,
    #[serde(rename = "alphaMode", skip_serializing_if = "Option::is_none")]
    alpha_mode: Option<&'static str>,
}

#[derive(serde::Serialize)]
struct GltfPbr {
    #[serde(rename = "baseColorFactor")]
    base_color_factor: [f32; 4],
    #[serde(rename = "metallicFactor")]
    metallic_factor: f32,
    #[serde(rename = "roughnessFactor")]
    roughness_factor: f32,
}

#[derive(serde::Serialize)]
struct GltfAccessor {
    #[serde(rename = "bufferView")]
    buffer_view: usize,
    #[serde(rename = "byteOffset", skip_serializing_if = "is_zero")]
    byte_offset: usize,
    #[serde(rename = "componentType")]
    component_type: u32,
    count: usize,
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    min: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max: Option<[f32; 3]>,
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}

#[derive(serde::Serialize)]
struct GltfBufferView {
    buffer: usize,
    #[serde(rename = "byteOffset")]
    byte_offset: usize,
    #[serde(rename = "byteLength")]
    byte_length: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    target: Option<u32>,
}

#[derive(serde::Serialize)]
struct GltfBuffer {
    #[serde(rename = "byteLength")]
    byte_length: usize,
}

const GLB_MAGIC: &[u8; 4] = b"glTF";
const GLB_VERSION: u32 = 2;
const GLB_HEADER_BYTES: usize = 12;
const GLB_CHUNK_HEADER_BYTES: usize = 8;
const GLB_JSON_CHUNK: u32 = 0x4E4F_534A;
const GLB_BIN_CHUNK: u32 = 0x004E_4942;
const GLTF_ARRAY_BUFFER: u32 = 34962;
const GLTF_ELEMENT_ARRAY_BUFFER: u32 = 34963;
const GLTF_FLOAT: u32 = 5126;
const GLTF_UNSIGNED_INT: u32 = 5125;
const GLTF_TRIANGLES: u32 = 4;

fn encode_glb(ready: &[ReadyPart<'_>]) -> Result<Vec<u8>, ExportError> {
    encode_glb_counts(ready).map(|(bytes, _, _)| bytes)
}

fn encode_glb_counts(ready: &[ReadyPart<'_>]) -> Result<(Vec<u8>, usize, usize), ExportError> {
    let mut meshes = Vec::with_capacity(ready.len());
    let mut materials = Vec::new();
    let mut material_slots: Vec<(MeshMaterialBits, usize)> = Vec::new();
    for (index, part) in ready.iter().enumerate() {
        let mut data = gltf_part(index, part)?;
        if let Some(material) = part.material {
            let bits = MeshMaterialBits::of(material);
            let index = match material_slots.iter().find(|(existing, _)| *existing == bits) {
                Some((_, index)) => *index,
                None => {
                    let index = materials.len();
                    materials.push(gltf_material(index, material));
                    material_slots.push((bits, index));
                    index
                }
            };
            data.material = Some(index);
        }
        meshes.push(data);
    }

    let mut binary: Vec<u8> = Vec::new();
    let mut accessors = Vec::new();
    let mut buffer_views = Vec::new();
    let mut nodes = Vec::with_capacity(meshes.len());
    let mut gltf_meshes = Vec::with_capacity(meshes.len());
    let mut total_vertices = 0_usize;
    let mut total_triangles = 0_usize;

    for (ordinal, mesh) in meshes.iter().enumerate() {
        let vertex_count = mesh.positions.len();
        let triangle_count = mesh.indices.len() / 3;
        if vertex_count == 0 || triangle_count == 0 {
            return Err(ExportError::NoGeometry);
        }
        total_vertices = total_vertices.saturating_add(vertex_count);
        total_triangles = total_triangles.saturating_add(triangle_count);
        let position_view = buffer_views.len();
        let position_offset = binary.len();
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for point in &mesh.positions {
            for axis in 0..3 {
                min[axis] = min[axis].min(point[axis]);
                max[axis] = max[axis].max(point[axis]);
            }
            for value in point {
                binary.extend_from_slice(&value.to_le_bytes());
            }
        }
        let position_length = binary.len().saturating_sub(position_offset);
        buffer_views.push(GltfBufferView {
            buffer: 0,
            byte_offset: position_offset,
            byte_length: position_length,
            target: Some(GLTF_ARRAY_BUFFER),
        });
        let position_accessor = accessors.len();
        accessors.push(GltfAccessor {
            buffer_view: position_view,
            byte_offset: 0,
            component_type: GLTF_FLOAT,
            count: vertex_count,
            kind: "VEC3",
            min: Some(min),
            max: Some(max),
        });

        let normal_view = buffer_views.len();
        let normal_offset = binary.len();
        for normal in &mesh.normals {
            for value in normal {
                binary.extend_from_slice(&value.to_le_bytes());
            }
        }
        let normal_length = binary.len().saturating_sub(normal_offset);
        buffer_views.push(GltfBufferView {
            buffer: 0,
            byte_offset: normal_offset,
            byte_length: normal_length,
            target: Some(GLTF_ARRAY_BUFFER),
        });
        let normal_accessor = accessors.len();
        accessors.push(GltfAccessor {
            buffer_view: normal_view,
            byte_offset: 0,
            component_type: GLTF_FLOAT,
            count: mesh.normals.len(),
            kind: "VEC3",
            min: None,
            max: None,
        });

        let index_view = buffer_views.len();
        let index_offset = binary.len();
        for index in &mesh.indices {
            binary.extend_from_slice(&index.to_le_bytes());
        }
        let index_length = binary.len().saturating_sub(index_offset);
        buffer_views.push(GltfBufferView {
            buffer: 0,
            byte_offset: index_offset,
            byte_length: index_length,
            target: Some(GLTF_ELEMENT_ARRAY_BUFFER),
        });
        let index_accessor = accessors.len();
        accessors.push(GltfAccessor {
            buffer_view: index_view,
            byte_offset: 0,
            component_type: GLTF_UNSIGNED_INT,
            count: mesh.indices.len(),
            kind: "SCALAR",
            min: None,
            max: None,
        });

        nodes.push(GltfNode { name: mesh.name.clone(), mesh: ordinal, matrix: mesh.matrix });
        gltf_meshes.push(GltfMesh {
            name: mesh.name.clone(),
            primitives: vec![GltfPrimitive {
                attributes: GltfAttributes { position: position_accessor, normal: normal_accessor },
                indices: index_accessor,
                mode: GLTF_TRIANGLES,
                material: mesh.material,
            }],
        });
    }

    while !binary.len().is_multiple_of(4) {
        binary.push(0);
    }
    let byte_length = binary.len();
    let document = GltfJson {
        asset: GltfAsset { version: "2.0", generator: "Z3L" },
        scene: 0,
        scenes: vec![GltfScene { name: "Scene", nodes: (0..meshes.len()).collect() }],
        nodes,
        meshes: gltf_meshes,
        materials,
        accessors,
        buffer_views,
        buffers: vec![GltfBuffer { byte_length }],
    };
    let mut json = serde_json::to_vec(&document)?;
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let total = GLB_HEADER_BYTES
        .checked_add(GLB_CHUNK_HEADER_BYTES)
        .and_then(|value| value.checked_add(json.len()))
        .and_then(|value| value.checked_add(GLB_CHUNK_HEADER_BYTES))
        .and_then(|value| value.checked_add(binary.len()))
        .ok_or(ExportError::TooManyTriangles { count: total_triangles })?;
    let total_u32 = u32::try_from(total).map_err(|_| ExportError::TooManyTriangles { count: total_triangles })?;
    let json_len = u32::try_from(json.len()).map_err(|_| ExportError::TooManyTriangles { count: total_triangles })?;
    let bin_len = u32::try_from(binary.len()).map_err(|_| ExportError::TooManyTriangles { count: total_triangles })?;
    let mut bytes = Vec::with_capacity(total);
    bytes.extend_from_slice(GLB_MAGIC);
    bytes.extend_from_slice(&GLB_VERSION.to_le_bytes());
    bytes.extend_from_slice(&total_u32.to_le_bytes());
    bytes.extend_from_slice(&json_len.to_le_bytes());
    bytes.extend_from_slice(&GLB_JSON_CHUNK.to_le_bytes());
    bytes.extend_from_slice(&json);
    bytes.extend_from_slice(&bin_len.to_le_bytes());
    bytes.extend_from_slice(&GLB_BIN_CHUNK.to_le_bytes());
    bytes.extend_from_slice(&binary);
    Ok((bytes, total_vertices, total_triangles))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MeshMaterialBits([u32; 4], u32, u32);

impl MeshMaterialBits {
    fn of(material: MeshMaterial) -> Self {
        Self(
            [
                clamp_unit(material.color[0]).to_bits(),
                clamp_unit(material.color[1]).to_bits(),
                clamp_unit(material.color[2]).to_bits(),
                clamp_unit(material.color[3]).to_bits(),
            ],
            clamp_unit(material.metallic).to_bits(),
            clamp_unit(material.roughness).to_bits(),
        )
    }
}

const STL_HEADER: &[u8] = b"Z3L binary STL: millimetres, Z-up";

fn encode_stl(ready: &[ReadyPart<'_>]) -> Result<Vec<u8>, ExportError> {
    encode_stl_counts(ready).map(|(bytes, _, _)| bytes)
}

fn encode_stl_counts(ready: &[ReadyPart<'_>]) -> Result<(Vec<u8>, usize, usize), ExportError> {
    let triangles: usize = ready.iter().map(ReadyPart::triangle_count).sum();
    let triangle_count = u32::try_from(triangles).map_err(|_| ExportError::TooManyTriangles { count: triangles })?;
    let bytes_len = 80_usize
        .checked_add(4)
        .and_then(|value| value.checked_add(triangles.checked_mul(50)?))
        .ok_or(ExportError::TooManyTriangles { count: triangles })?;
    let mut bytes = Vec::with_capacity(bytes_len);
    let mut header = [b' '; 80];
    for (slot, byte) in header.iter_mut().zip(STL_HEADER) {
        *slot = *byte;
    }
    bytes.extend_from_slice(&header);
    bytes.extend_from_slice(&triangle_count.to_le_bytes());
    let mut vertices = 0_usize;
    for part in ready {
        for triangle in &part.triangles {
            let mut corners = [DVec3::ZERO; 3];
            for (slot, index) in corners.iter_mut().zip(triangle) {
                let Some(position) = part.positions.get(*index as usize) else { continue };
                *slot = part.transform.transform_point3(DVec3::from(*position));
            }
            let [a, b, c] = corners;
            let Some(normal) = face_normal(a, b, c) else { continue };
            vertices = vertices.saturating_add(3);
            for value in [normal.x, normal.y, normal.z] {
                bytes.extend_from_slice(&(value as f32).to_le_bytes());
            }
            for point in [a, b, c] {
                for value in [point.x, point.y, point.z] {
                    bytes.extend_from_slice(&(value as f32).to_le_bytes());
                }
            }
            bytes.extend_from_slice(&0_u16.to_le_bytes());
        }
    }
    Ok((bytes, vertices, triangles))
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` to a sibling temporary file, syncs it, then puts it at `path` without a silent
/// replacement: `hard_link` makes the no-overwrite case race-free, and rename replaces when asked.
fn write_atomic(path: &Path, bytes: &[u8], overwrite: bool) -> Result<(), ExportError> {
    if !overwrite && path.exists() {
        return Err(ExportError::FileExists { path: path.to_path_buf() });
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let file_name = path.file_name().ok_or_else(|| ExportError::InvalidPath { path: path.to_path_buf() })?;
    let mut temp_path = None;
    let mut file = None;
    for _ in 0..32 {
        let serial = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut name = OsString::from(".");
        name.push(file_name);
        name.push(format!(".{}.{serial}.tmp", std::process::id()));
        let candidate = path.with_file_name(name);
        match fs::OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(opened) => {
                temp_path = Some(candidate);
                file = Some(opened);
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    let Some(temp_path) = temp_path else {
        return Err(ExportError::InvalidPath { path: path.to_path_buf() });
    };
    let Some(mut file) = file else {
        return Err(ExportError::InvalidPath { path: path.to_path_buf() });
    };
    let write_result = (|| -> Result<(), ExportError> {
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    drop(file);
    if let Err(error) = write_result {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }
    if overwrite {
        match fs::rename(&temp_path, path) {
            Ok(()) => Ok(()),
            Err(_error) if path.exists() => {
                // Windows refuses to rename over an existing file; remove and rename in that case.
                fs::remove_file(path)?;
                match fs::rename(&temp_path, path) {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        let _ = fs::remove_file(&temp_path);
                        Err(error.into())
                    }
                }
            }
            Err(error) => {
                let _ = fs::remove_file(&temp_path);
                Err(error.into())
            }
        }
    } else {
        // A hard link creates the final name only when it does not exist yet, atomically.
        match fs::hard_link(&temp_path, path) {
            Ok(()) => {
                let _ = fs::remove_file(&temp_path);
                Ok(())
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let _ = fs::remove_file(&temp_path);
                Err(ExportError::FileExists { path: path.to_path_buf() })
            }
            Err(_) => {
                // Filesystems without hard links fall back to rename after a fresh existence check.
                if path.exists() {
                    let _ = fs::remove_file(&temp_path);
                    return Err(ExportError::FileExists { path: path.to_path_buf() });
                }
                match fs::rename(&temp_path, path) {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        let _ = fs::remove_file(&temp_path);
                        Err(error.into())
                    }
                }
            }
        }
    }
}
