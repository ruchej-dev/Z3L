//! Binary glTF (`.glb`): the file's JSON and the one buffer it carries, read into meshes.
//!
//! A `.glb` is a twelve-byte header and two chunks — the JSON document and the binary buffer — and
//! the geometry lives in the second: an accessor says where in a buffer view one attribute sits and
//! how it is spelled. This reader takes the one attribute a body is made of, `POSITION`, and the
//! index buffer beside it, in triangles only: a point cloud or a wire has no surface to give the
//! document.
//!
//! Two properties of glTF are not the document's and are settled here:
//!
//! - a glTF is **metres** and **Y-up**, so every vertex is turned once from `(x, y, z)` to
//!   `(x, -z, y)` and scaled to the document's micrometres ([`crate::scale`]);
//! - a mesh's placement is a **node transform** — a matrix or a translation, rotation and scale —
//!   which the document stores as a placement, not as geometry, so an imported model is baked: the
//!   node's world transform is applied to its vertices, and one object stands where the file put it.
//!
//! An instance is therefore not shared after the import: two nodes that draw one glTF mesh become
//! two objects with their own baked vertices, which is what the document's copy-on-write asset
//! model already says a second shape is ([ADR 0263]).
//!
//! [ADR 0263]: ../docs/decisions/0263-a-mesh-is-an-asset-the-scene-names.md

use std::collections::{BTreeMap, HashSet};

use geom::{DMat4, DQuat, DVec3};
use model::{MAX_MESH_FACES, MAX_MESH_VERTICES, Mesh, MeshError};
use units::Length;

use crate::error::ImportError;
use crate::scale::{self, MICROMETRES_PER_METRE};
use crate::{ImportedMesh, MAX_IMPORTED_MESHES};

/// The four bytes every binary glTF begins with.
const MAGIC: &[u8; 4] = b"glTF";

/// The version of the container this build reads.
const VERSION: u32 = 2;

/// The bytes of the container's header: the magic, the version and the file's length.
const HEADER_BYTES: usize = 12;

/// One chunk's header: its length and its kind.
const CHUNK_HEADER_BYTES: usize = 8;

/// The chunk that holds the JSON document.
const JSON_CHUNK: u32 = 0x4E4F_534A;

/// The chunk that holds the buffer.
const BIN_CHUNK: u32 = 0x004E_4942;

/// The glTF version this build reads.
const GLTF_VERSION: &str = "2.0";

/// How deep a node graph may nest before it is a file that meant a cycle.
const MAX_NODE_DEPTH: u32 = 32;

/// The primitive mode that draws triangles, which is the only one a body can be made of.
const TRIANGLES: u32 = 4;

/// The width of one `POSITION` element: three `f32`.
const POSITION_BYTES: usize = 12;

/// Whether the bytes begin as a binary glTF.
pub(crate) fn starts(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

/// Reads a `.glb` into one mesh per node that draws one.
pub(crate) fn read(bytes: &[u8]) -> Result<Vec<ImportedMesh>, ImportError> {
    let (json, binary) = container(bytes)?;
    let json: Gltf = serde_json::from_slice(json).map_err(|error| malformed(error.to_string()))?;
    check_asset(&json, binary)?;
    let roots = roots(&json);
    let mut meshes = Vec::new();
    if roots.is_empty() {
        // A file with no scene graph: every mesh of the document stands where it was written.
        for (index, mesh) in json.meshes.iter().enumerate() {
            meshes.push(draw(&json, binary, index, &DMat4::IDENTITY, mesh.name.clone())?);
            stop_if_too_many(&meshes)?;
        }
    } else {
        let mut open = HashSet::new();
        for root in roots {
            visit(&json, binary, root, &DMat4::IDENTITY, 0, &mut open, &mut meshes)?;
        }
    }
    Ok(meshes)
}

/// Splits the container into its JSON and its buffer.
fn container(bytes: &[u8]) -> Result<(&[u8], &[u8]), ImportError> {
    let header = bytes.get(..HEADER_BYTES).ok_or_else(|| malformed("the file is shorter than its header"))?;
    if header.get(..4) != Some(MAGIC) {
        return Err(malformed("the file does not begin with `glTF`"));
    }
    let version = u32::from_le_bytes(read_array(&header[4..8]));
    if version != VERSION {
        return Err(malformed(format!("the container is version {version}, and this build reads {VERSION}")));
    }
    let length = u32::from_le_bytes(read_array(&header[8..12])) as usize;
    if length != bytes.len() {
        return Err(malformed(format!("the header names {length} bytes and the file is {}", bytes.len())));
    }
    let mut json = None;
    let mut binary: &[u8] = &[];
    let mut at = HEADER_BYTES;
    while at < bytes.len() {
        let Some(chunk) = bytes.get(at..at.saturating_add(CHUNK_HEADER_BYTES)) else {
            return Err(malformed("the file ends inside a chunk's header"));
        };
        let chunk_length = u32::from_le_bytes(read_array(&chunk[0..4])) as usize;
        let kind = u32::from_le_bytes(read_array(&chunk[4..8]));
        let start = at.saturating_add(CHUNK_HEADER_BYTES);
        let body = bytes
            .get(start..start.saturating_add(chunk_length))
            .ok_or_else(|| malformed("a chunk runs past the end of the file"))?;
        match kind {
            JSON_CHUNK if json.is_none() => json = Some(body),
            BIN_CHUNK if binary.is_empty() => binary = body,
            JSON_CHUNK => return Err(malformed("the file carries two JSON chunks")),
            BIN_CHUNK => return Err(malformed("the file carries two buffers")),
            // The format allows a chunk a reader does not know; it holds nothing this one reads.
            _ => {}
        }
        // Chunks are aligned to four bytes and their own length already includes the padding.
        at = start.saturating_add(chunk_length);
    }
    let json = json.ok_or_else(|| malformed("the file carries no JSON chunk"))?;
    Ok((json, binary))
}

/// The two bytes of a `u16`, as a number.
fn read_u16(bytes: &[u8]) -> u16 {
    let mut value = [0u8; 2];
    for (slot, byte) in value.iter_mut().zip(bytes) {
        *slot = *byte;
    }
    u16::from_le_bytes(value)
}

/// The four bytes of a length or a kind, as a number.
fn read_array(bytes: &[u8]) -> [u8; 4] {
    let mut value = [0u8; 4];
    for (slot, byte) in value.iter_mut().zip(bytes) {
        *slot = *byte;
    }
    value
}

/// Refuses a document that is not the version this build reads, or whose buffer the file lost.
fn check_asset(json: &Gltf, binary: &[u8]) -> Result<(), ImportError> {
    let Some(asset) = &json.asset else {
        return Err(malformed("the model states no version"));
    };
    if asset.version != GLTF_VERSION {
        return Err(malformed(format!("the model is glTF {}, and this build reads {GLTF_VERSION}", asset.version)));
    }
    if let Some(buffer) = json.buffers.first()
        && buffer.byte_length > binary.len()
    {
        return Err(malformed(format!(
            "the model's buffer is {length} bytes and the file carries {carried}",
            length = buffer.byte_length,
            carried = binary.len()
        )));
    }
    Ok(())
}

/// The nodes the file's scene draws, or nothing when the file has no scene graph.
fn roots(json: &Gltf) -> Vec<usize> {
    if let Some(scene) = json.scene.and_then(|index| json.scenes.get(index)) {
        return scene.nodes.clone();
    }
    json.scenes.first().map(|scene| scene.nodes.clone()).unwrap_or_default()
}

/// Walks one node and its children, drawing every mesh under its own world transform.
fn visit(
    json: &Gltf,
    binary: &[u8],
    index: usize,
    parent: &DMat4,
    depth: u32,
    open: &mut HashSet<usize>,
    out: &mut Vec<ImportedMesh>,
) -> Result<(), ImportError> {
    if depth > MAX_NODE_DEPTH {
        return Err(malformed("the model's nodes nest deeper than a body may"));
    }
    let node = json
        .nodes
        .get(index)
        .ok_or_else(|| malformed(format!("the model names node {index}, which it does not carry")))?;
    if !open.insert(index) {
        return Err(malformed(format!("node {index} is its own ancestor")));
    }
    let world = *parent * node.transform(index)?;
    if let Some(mesh) = node.mesh {
        let definition = json
            .meshes
            .get(mesh)
            .ok_or_else(|| malformed(format!("the model names mesh {mesh}, which it does not carry")))?;
        let name = node.name.clone().or_else(|| definition.name.clone());
        out.push(draw(json, binary, mesh, &world, name)?);
        stop_if_too_many(out)?;
    }
    for child in &node.children {
        visit(json, binary, *child, &world, depth.saturating_add(1), open, out)?;
    }
    // The node is no longer on the path: a second node may draw the same subtree, a cycle may not.
    open.remove(&index);
    Ok(())
}

/// Refuses a file that would make more objects than an import does.
fn stop_if_too_many(meshes: &[ImportedMesh]) -> Result<(), ImportError> {
    if meshes.len() > MAX_IMPORTED_MESHES {
        return Err(ImportError::TooManyMeshes { count: meshes.len(), max: MAX_IMPORTED_MESHES });
    }
    Ok(())
}

/// Draws one mesh document under a world transform: every primitive's triangles, merged in order.
fn draw(
    json: &Gltf,
    binary: &[u8],
    index: usize,
    world: &DMat4,
    name: Option<String>,
) -> Result<ImportedMesh, ImportError> {
    let definition = json
        .meshes
        .get(index)
        .ok_or_else(|| malformed(format!("the model names mesh {index}, which it does not carry")))?;
    let mut positions: Vec<[Length; 3]> = Vec::new();
    let mut faces: Vec<Vec<u32>> = Vec::new();
    for (order, primitive) in definition.primitives.iter().enumerate() {
        if primitive.mode.unwrap_or(TRIANGLES) != TRIANGLES {
            return Err(ImportError::NotTriangles { mode: mode_name(primitive.mode.unwrap_or(TRIANGLES)) });
        }
        let Some(attribute) = primitive.attributes.get("POSITION") else {
            return Err(malformed(format!("primitive {order} of mesh {index} draws no position")));
        };
        let corners = read_positions(json, binary, *attribute, world)?;
        let base = u32::try_from(positions.len()).unwrap_or(u32::MAX);
        positions.extend(corners.iter().copied());
        if positions.len() > MAX_MESH_VERTICES {
            return Err(MeshError::TooManyVertices { count: positions.len(), max: MAX_MESH_VERTICES }.into());
        }
        match primitive.indices {
            Some(indices) => {
                let list = read_indices(json, binary, indices)?;
                if list.len() % 3 != 0 {
                    return Err(malformed(format!(
                        "primitive {order} of mesh {index} names {} indices, which is not a whole number of triangles",
                        list.len()
                    )));
                }
                for triangle in list.chunks(3) {
                    let mut face = Vec::with_capacity(3);
                    for corner in triangle {
                        if *corner as usize >= corners.len() {
                            return Err(malformed(format!(
                                "a triangle names vertex {corner} of the {count} in its primitive",
                                count = corners.len()
                            )));
                        }
                        face.push(corner.saturating_add(base));
                    }
                    push_face(&mut faces, face)?;
                }
            }
            // A primitive without indices draws its vertices in order, three to a triangle.
            None => {
                for triangle in 0..corners.len() / 3 {
                    let first = u32::try_from(triangle.saturating_mul(3)).unwrap_or(u32::MAX);
                    let face = vec![
                        first.saturating_add(base),
                        first.saturating_add(1).saturating_add(base),
                        first.saturating_add(2).saturating_add(base),
                    ];
                    push_face(&mut faces, face)?;
                }
            }
        }
    }
    Ok(ImportedMesh::new(name, Mesh::new(positions, faces)?))
}

/// Adds one triangle, skipping the ones that draw nothing and the ones past the face limit.
fn push_face(faces: &mut Vec<Vec<u32>>, face: Vec<u32>) -> Result<(), ImportError> {
    let distinct = face.first() != face.get(1) && face.get(1) != face.get(2) && face.first() != face.get(2);
    if !distinct {
        return Ok(());
    }
    if faces.len() >= MAX_MESH_FACES {
        return Err(MeshError::TooManyFaces { count: faces.len().saturating_add(1), max: MAX_MESH_FACES }.into());
    }
    faces.push(face);
    Ok(())
}

/// Reads one `POSITION` accessor, turning and placing every vertex.
fn read_positions(json: &Gltf, binary: &[u8], index: usize, world: &DMat4) -> Result<Vec<[Length; 3]>, ImportError> {
    let (accessor, view, stride) = elements(json, binary, index, "VEC3", Some(POSITION_BYTES), "a vertex")?;
    let mut positions = Vec::with_capacity(accessor.count);
    for element in 0..accessor.count {
        let at = accessor.byte_offset.saturating_add(element.saturating_mul(stride));
        let mut point = [0f32; 3];
        for (axis, slot) in point.iter_mut().enumerate() {
            let raw = view
                .get(
                    at.saturating_add(axis.saturating_mul(4))
                        ..at.saturating_add(axis.saturating_add(1).saturating_mul(4)),
                )
                .ok_or_else(|| malformed("a vertex runs past the buffer view it sits in"))?;
            *slot = f32::from_le_bytes(read_array(raw));
        }
        // glTF is metres and Y-up; the document is micrometres and Z-up, so the turn and the scale
        // happen here and nowhere else.
        let placed = world.transform_point3(DVec3::new(f64::from(point[0]), f64::from(point[1]), f64::from(point[2])));
        let z_up = [placed.x, -placed.z, placed.y];
        let mut vertex = [Length::ZERO; 3];
        for (slot, value) in vertex.iter_mut().zip(z_up) {
            *slot = scale::micrometres(value, MICROMETRES_PER_METRE)?;
        }
        positions.push(vertex);
    }
    Ok(positions)
}

/// Reads one index accessor.
fn read_indices(json: &Gltf, binary: &[u8], index: usize) -> Result<Vec<u32>, ImportError> {
    let Some(accessor) = json.accessors.get(index) else {
        return Err(malformed(format!("the model names accessor {index}, which it does not carry")));
    };
    let (width, read): (usize, fn(&[u8]) -> u32) = match accessor.component_type {
        5121 => (1, |bytes| u32::from(bytes[0])),
        5123 => (2, |bytes| u32::from(read_u16(bytes))),
        5125 => (4, |bytes| u32::from_le_bytes(read_array(bytes))),
        found => {
            return Err(ImportError::Component {
                what: "an index",
                found: found.to_string(),
                expected: "an unsigned integer",
            });
        }
    };
    let (accessor, view, stride) = elements(json, binary, index, "SCALAR", Some(width), "an index")?;
    let mut indices = Vec::with_capacity(accessor.count);
    for element in 0..accessor.count {
        let at = accessor.byte_offset.saturating_add(element.saturating_mul(stride));
        let raw =
            view.get(at..at.saturating_add(width)).ok_or_else(|| malformed("an index runs past its buffer view"))?;
        indices.push(read(raw));
    }
    Ok(indices)
}

/// Resolves an accessor to the bytes it sits in and the distance between its elements.
fn elements<'a>(
    json: &'a Gltf,
    binary: &'a [u8],
    index: usize,
    kind: &str,
    minimum: Option<usize>,
    what: &'static str,
) -> Result<(&'a Accessor, &'a [u8], usize), ImportError> {
    let accessor = json
        .accessors
        .get(index)
        .ok_or_else(|| malformed(format!("the model names accessor {index}, which it does not carry")))?;
    if accessor.kind != kind {
        return Err(ImportError::Component {
            what,
            found: format!("a {}", accessor.kind),
            expected: if kind == "VEC3" { "a vector of three" } else { "a number" },
        });
    }
    if accessor.component_type != 5126 && kind == "VEC3" {
        return Err(ImportError::Component {
            what,
            found: format!("component type {}", accessor.component_type),
            expected: "a 32-bit float",
        });
    }
    if accessor.count > MAX_MESH_VERTICES {
        return Err(MeshError::TooManyVertices { count: accessor.count, max: MAX_MESH_VERTICES }.into());
    }
    let Some(view_index) = accessor.buffer_view else {
        return Err(malformed("an attribute names no buffer view, and this build reads a sparse one only in a table"));
    };
    let buffer_view = json
        .buffer_views
        .get(view_index)
        .ok_or_else(|| malformed(format!("the model names buffer view {view_index}, which it does not carry")))?;
    if buffer_view.buffer != 0 {
        return Err(malformed(format!(
            "buffer view {view_index} sits in buffer {}, and a .glb carries one",
            buffer_view.buffer
        )));
    }
    if let Some(buffer) = json.buffers.first()
        && let Some(uri) = &buffer.uri
    {
        if uri.starts_with("data:") {
            return Err(malformed("the model carries its buffer as a data URI, and this build reads the binary chunk"));
        }
        return Err(ImportError::ExternalBuffer { uri: uri.clone() });
    }
    let start = buffer_view.byte_offset;
    let end = start.saturating_add(buffer_view.byte_length);
    let view = binary
        .get(start..end)
        .ok_or_else(|| malformed(format!("buffer view {view_index} runs past the buffer the file carries")))?;
    let width = minimum.unwrap_or(1);
    let stride = buffer_view.byte_stride.unwrap_or(width);
    if stride < width {
        return Err(malformed(format!("buffer view {view_index} steps {stride} bytes over {width}-byte elements")));
    }
    let last = accessor
        .byte_offset
        .saturating_add(accessor.count.saturating_sub(1).saturating_mul(stride))
        .saturating_add(width);
    if last > view.len() {
        return Err(malformed(format!("accessor {index} runs past buffer view {view_index}")));
    }
    Ok((accessor, view, stride))
}

/// The format's name for a primitive mode, for the sentence that refuses one.
fn mode_name(mode: u32) -> &'static str {
    match mode {
        0 => "points",
        1 => "lines",
        2 => "a line loop",
        3 => "a line strip",
        5 => "a triangle strip",
        6 => "a triangle fan",
        _ => "a shape this build does not read",
    }
}

/// The one error a malformed document is.
fn malformed(reason: impl Into<String>) -> ImportError {
    ImportError::Gltf { reason: reason.into() }
}

/// The JSON document of a `.glb`, as much of it as a body needs.
///
/// Every field is optional: a glTF a model viewer writes carries a great deal this reader never
/// looks at, and a field it does not know is not an error — the file still says where its triangles
/// are.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Gltf {
    #[serde(default)]
    asset: Option<Asset>,
    #[serde(default)]
    scene: Option<usize>,
    #[serde(default)]
    scenes: Vec<SceneDef>,
    #[serde(default)]
    nodes: Vec<NodeDef>,
    #[serde(default)]
    meshes: Vec<MeshDef>,
    #[serde(default)]
    accessors: Vec<Accessor>,
    #[serde(default)]
    buffer_views: Vec<BufferView>,
    #[serde(default)]
    buffers: Vec<BufferDef>,
}

/// The `asset` block: which version of the format wrote the file.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asset {
    version: String,
}

/// One scene: the nodes it draws.
#[derive(Debug, serde::Deserialize)]
struct SceneDef {
    #[serde(default)]
    nodes: Vec<usize>,
}

/// One node: where it stands, what it draws and what hangs under it.
#[derive(Debug, serde::Deserialize)]
struct NodeDef {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    mesh: Option<usize>,
    #[serde(default)]
    children: Vec<usize>,
    #[serde(default)]
    matrix: Option<[f64; 16]>,
    #[serde(default)]
    translation: Option<[f64; 3]>,
    #[serde(default)]
    rotation: Option<[f64; 4]>,
    #[serde(default)]
    scale: Option<[f64; 3]>,
}

impl NodeDef {
    /// The node's transform, as the placement of everything it draws.
    ///
    /// A node states either a matrix — sixteen numbers in column order, the format's own spelling —
    /// or a translation, a rotation as a quaternion and a scale, which are composed in that order.
    fn transform(&self, index: usize) -> Result<DMat4, ImportError> {
        let matrix = match self.matrix {
            Some(numbers) => DMat4::from_cols_array(&numbers),
            None => {
                let translation = self.translation.unwrap_or([0.0; 3]);
                let rotation = self.rotation.unwrap_or([0.0, 0.0, 0.0, 1.0]);
                let scale = self.scale.unwrap_or([1.0; 3]);
                let quaternion = DQuat::from_xyzw(rotation[0], rotation[1], rotation[2], rotation[3]);
                if !quaternion.is_finite() || quaternion.length() <= f64::EPSILON {
                    return Err(malformed(format!("node {index} turns by a quaternion that is not a rotation")));
                }
                DMat4::from_scale_rotation_translation(
                    DVec3::from(scale),
                    quaternion.normalize(),
                    DVec3::from(translation),
                )
            }
        };
        if !matrix.is_finite() {
            return Err(malformed(format!("node {index} is placed by a number that is not finite")));
        }
        Ok(matrix)
    }
}

/// One mesh of the document: the primitives it draws.
#[derive(Debug, serde::Deserialize)]
struct MeshDef {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    primitives: Vec<Primitive>,
}

/// One primitive: which attribute is the position, which accessor is the index and how it is drawn.
#[derive(Debug, serde::Deserialize)]
struct Primitive {
    #[serde(default)]
    attributes: BTreeMap<String, usize>,
    #[serde(default)]
    indices: Option<usize>,
    #[serde(default)]
    mode: Option<u32>,
}

/// One accessor: where an attribute sits, how many it holds and how each is spelled.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Accessor {
    #[serde(default)]
    buffer_view: Option<usize>,
    #[serde(default)]
    byte_offset: usize,
    component_type: u32,
    count: usize,
    #[serde(rename = "type")]
    kind: String,
}

/// One buffer view: a window of the buffer, and the distance between its elements.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct BufferView {
    #[serde(default)]
    buffer: usize,
    #[serde(default)]
    byte_offset: usize,
    byte_length: usize,
    #[serde(default)]
    byte_stride: Option<usize>,
}

/// One buffer: the bytes the file carries beside its JSON, or a place outside it.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct BufferDef {
    #[serde(default)]
    uri: Option<String>,
    #[serde(default)]
    byte_length: usize,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use serde_json::{Value, json};
    use units::Length;

    use super::*;

    /// A model with one mesh of one triangle, and the nodes `nodes` places it by.
    fn triangle(nodes: Value) -> Value {
        json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": nodes,
            "meshes": [{
                "name": "hinge",
                "primitives": [{ "attributes": { "POSITION": 0 }, "indices": 1 }]
            }],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
                { "bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR" }
            ],
            "bufferViews": [
                { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
                { "buffer": 0, "byteOffset": 36, "byteLength": 6 }
            ],
            "buffers": [{ "byteLength": 42 }]
        })
    }

    /// The buffer `triangle` reads: three metres in Y-up and three `u16` indices.
    fn triangle_bin() -> Vec<u8> {
        let mut bytes = Vec::new();
        for point in [[0f32, 0.0, 0.0], [0.04, 0.0, 0.0], [0.0, 0.03, 0.0]] {
            for value in point {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        for index in 0..3u16 {
            bytes.extend_from_slice(&index.to_le_bytes());
        }
        bytes
    }

    /// Packs a document and its buffer the way a `.glb` is laid out, padding both to four bytes.
    fn glb(json: &Value, mut bin: Vec<u8>) -> Vec<u8> {
        let mut text = serde_json::to_vec(json).expect("the test's own document");
        while !text.len().is_multiple_of(4) {
            text.push(b' ');
        }
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let mut bytes = Vec::new();
        bytes.extend_from_slice(MAGIC);
        let length = HEADER_BYTES + CHUNK_HEADER_BYTES * 2 + text.len() + bin.len();
        bytes.extend_from_slice(&VERSION.to_le_bytes());
        bytes.extend_from_slice(&(u32::try_from(length).expect("a small file")).to_le_bytes());
        bytes.extend_from_slice(&(u32::try_from(text.len()).expect("a small chunk")).to_le_bytes());
        bytes.extend_from_slice(&JSON_CHUNK.to_le_bytes());
        bytes.extend_from_slice(&text);
        bytes.extend_from_slice(&(u32::try_from(bin.len()).expect("a small chunk")).to_le_bytes());
        bytes.extend_from_slice(&BIN_CHUNK.to_le_bytes());
        bytes.extend_from_slice(&bin);
        bytes
    }

    #[test]
    fn a_gltf_in_metres_and_y_up_becomes_a_mesh_in_micrometres_and_z_up() {
        // The file says 40 mm along X and 30 mm up its own Y; the document's up is Z, so the model
        // stands and the size is the one the supplier's model actually has. Its own +Z is the
        // document's -Y: the turn keeps the handedness and leaves the front facing `+Y`.
        let bytes = glb(&triangle(json!([{ "mesh": 0 }])), triangle_bin());
        let imported = crate::read(&bytes).expect("the model reads");
        assert_eq!(imported.len(), 1);
        let mesh = imported.meshes().first().expect("one object").mesh();
        assert_eq!(mesh.faces(), &[vec![0, 1, 2]]);
        let points: Vec<[i64; 3]> = mesh.positions().iter().map(|point| point.map(Length::micrometres)).collect();
        assert_eq!(
            points,
            vec![[0, 0, 0], [40_000, 0, 0], [0, 0, 30_000]],
            "metres become micrometres and the file's Y becomes the document's Z"
        );
        assert_eq!(imported.meshes().first().and_then(|mesh| mesh.name()), Some("hinge"), "the file's own name");
    }

    #[test]
    fn a_node_places_the_mesh_it_draws() {
        // A hinge is modelled once and placed by its node: the import bakes the placement into the
        // vertices, because the document's own placement is the object's, not the file's graph.
        let bytes = glb(&triangle(json!([{ "mesh": 0, "translation": [0.1, 0.0, 0.0] }])), triangle_bin());
        let imported = crate::read(&bytes).expect("the model reads");
        let mesh = imported.meshes().first().expect("one object").mesh();
        let first = mesh.positions().first().expect("a vertex").map(Length::micrometres);
        assert_eq!(first, [100_000, 0, 0], "the node's 100 mm reaches the vertices");
    }

    #[test]
    fn two_nodes_drawing_one_mesh_become_two_objects() {
        // A `.glb` instances a mesh; the document does not instance geometry, so each node is its own
        // baked object at the place the file put it (ADR 0263).
        let nodes = json!([{ "children": [1, 2] }, { "mesh": 0 }, { "mesh": 0, "translation": [0.2, 0.0, 0.0] }]);
        let bytes = glb(&triangle(nodes), triangle_bin());
        let imported = crate::read(&bytes).expect("the model reads");
        assert_eq!(imported.len(), 2);
        let far = imported.meshes().get(1).expect("the second object").mesh();
        assert_eq!(far.positions().first().map(|point| point.map(Length::micrometres)), Some([200_000, 0, 0]));
    }

    #[test]
    fn a_buffer_the_file_keeps_outside_itself_is_refused_by_its_address() {
        let mut document = triangle(json!([{ "mesh": 0 }]));
        document["buffers"] = json!([{ "byteLength": 42, "uri": "hinge.bin" }]);
        let refusal = crate::read(&glb(&document, triangle_bin())).expect_err("a path is refused");
        assert_eq!(refusal, ImportError::ExternalBuffer { uri: "hinge.bin".to_owned() });
    }

    #[test]
    fn a_primitive_that_draws_lines_is_a_sentence_and_not_a_body() {
        let mut document = triangle(json!([{ "mesh": 0 }]));
        document["meshes"][0]["primitives"][0]["mode"] = json!(1);
        let refusal = crate::read(&glb(&document, triangle_bin())).expect_err("lines hold no surface");
        assert_eq!(refusal, ImportError::NotTriangles { mode: "lines" });
    }

    #[test]
    fn a_file_the_header_does_not_measure_is_refused_before_a_chunk_is_read() {
        let mut bytes = glb(&triangle(json!([{ "mesh": 0 }])), triangle_bin());
        bytes.extend_from_slice(&[0, 0, 0, 0]);
        let refusal = crate::read(&bytes).expect_err("the header lies about the length");
        assert!(matches!(refusal, ImportError::Gltf { .. }), "{refusal:?}");
    }

    #[test]
    fn a_node_graph_that_turns_back_on_itself_is_refused_by_the_node_it_names() {
        let nodes = json!([{ "children": [1] }, { "children": [0] }]);
        let refusal = crate::read(&glb(&triangle(nodes), triangle_bin())).expect_err("a cycle draws nothing");
        assert!(matches!(refusal, ImportError::Gltf { .. }), "{refusal:?}");
    }

    #[test]
    fn a_model_whose_accessor_runs_past_its_view_is_refused() {
        let mut document = triangle(json!([{ "mesh": 0 }]));
        document["accessors"][0]["count"] = json!(30);
        let refusal = crate::read(&glb(&document, triangle_bin())).expect_err("30 vertices do not fit");
        assert!(matches!(refusal, ImportError::Gltf { .. }), "{refusal:?}");
    }
}
