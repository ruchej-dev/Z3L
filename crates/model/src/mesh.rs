//! Baked polygon meshes and their topology limits.
//!
//! A mesh is plain data: positions in micrometres and faces as index lists. Validation is total, so
//! a hostile file is a readable error and never an out-of-bounds index or an unbounded allocation.
//! The renderer and the geometry kernel consume this value; the document stores it once, as the
//! asset a mesh object names by its digest ([`MeshAsset`]), so two nodes that carry one mesh hold
//! one payload and a save writes it once.
//!
//! The places a pointer may snap to are a function of the payload and nothing else, so they are
//! derived from the mesh's own triangles and kept beside it, once per asset ([`MeshPlaces`],
//! ADR 0265).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

use geom::DVec3;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use units::Length;

use crate::asset::AssetHash;

/// Largest accepted number of vertices in one mesh.
pub const MAX_MESH_VERTICES: usize = 1_000_000;

/// Largest accepted number of polygon faces in one mesh.
pub const MAX_MESH_FACES: usize = 1_000_000;

/// Largest accepted number of vertices in one polygon face.
pub const MAX_FACE_VERTICES: usize = 1_024;

/// Most places one baked mesh offers a pointer before only the ones the eye sees are answered.
///
/// A place is a corner of the mesh, the middle of a triangle's edge, or the middle of a triangle:
/// four per triangle plus one per vertex ([`MeshPlaces::len`]). A supplier's hinge of a few thousand
/// triangles stays inside it; a scanned or finely tessellated body does not, and the pointer then
/// answers the triangles its ray reaches instead of walking a million points every frame (U130).
pub const MAX_SNAP_PLACES: usize = 20_000;

/// A rejected mesh.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum MeshError {
    /// The mesh has no vertices or no faces.
    #[error("a mesh must have at least one vertex and one face")]
    Empty,
    /// The mesh has more vertices than the limit allows.
    #[error("mesh has {count} vertices, the limit is {max}")]
    TooManyVertices {
        /// The supplied vertex count.
        count: usize,
        /// The supported maximum.
        max: usize,
    },
    /// The mesh has more faces than the limit allows.
    #[error("mesh has {count} faces, the limit is {max}")]
    TooManyFaces {
        /// The supplied face count.
        count: usize,
        /// The supported maximum.
        max: usize,
    },
    /// A face has too few or too many vertices.
    #[error("face {face} has {count} vertices, expected between 3 and {max}")]
    FaceVertexCount {
        /// The face index.
        face: usize,
        /// The supplied vertex count.
        count: usize,
        /// The supported maximum.
        max: usize,
    },
    /// A face names the same vertex twice.
    #[error("face {face} repeats vertex {vertex}")]
    FaceRepeatedVertex {
        /// The face index.
        face: usize,
        /// The repeated vertex index.
        vertex: u32,
    },
    /// A face names a vertex that does not exist.
    #[error("face {face} refers to vertex {vertex} of {vertices}")]
    FaceIndexOutOfBounds {
        /// The face index.
        face: usize,
        /// The rejected vertex index.
        vertex: u32,
        /// The vertex count of the mesh.
        vertices: usize,
    },
    /// A vertex index is outside the mesh.
    #[error("vertex {vertex} is outside the {count} vertices of the mesh")]
    VertexIndexOutOfBounds {
        /// The rejected vertex index.
        vertex: usize,
        /// The vertex count of the mesh.
        count: usize,
    },
    /// A box was asked for with a side that is not positive.
    #[error("box size must be positive, got {size} micrometres")]
    NonPositiveSize {
        /// The rejected side length in micrometres.
        size: i64,
    },
    /// An asset payload does not begin with the mesh magic.
    #[error("the asset is not a mesh payload")]
    AssetMagic,
    /// An asset payload carries a version this build does not read.
    #[error("unsupported mesh asset version {found}; this build reads {supported}")]
    AssetVersion {
        /// The version found in the payload.
        found: u8,
        /// The version this build writes.
        supported: u8,
    },
    /// An asset payload is shorter or longer than its own counts promise.
    #[error("the mesh asset is {found} bytes; its counts promise {expected}")]
    AssetLength {
        /// The length the payload has.
        found: usize,
        /// The length its header promises.
        expected: usize,
    },
    /// An asset's name does not hash its payload.
    #[error("the mesh asset is named {expected}, and its bytes hash to {found}")]
    AssetDigest {
        /// The name the document used.
        expected: AssetHash,
        /// The digest the payload actually has.
        found: AssetHash,
    },
}

/// Serialized form of [`Mesh`]; validation happens in its `TryFrom` implementation.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MeshWire {
    positions: Vec<[Length; 3]>,
    faces: Vec<Vec<u32>>,
}

/// Serialized form of [`MeshAsset`]; validation happens in its `TryFrom` implementation.
///
/// The payload rides beside the name so a document value round-trips through `serde`: the scene
/// writer drops the two payload keys and keeps the name, so the file's document names the asset and
/// the container holds it ([`MeshAsset`]).
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MeshAssetWire {
    asset: AssetHash,
    positions: Vec<[Length; 3]>,
    faces: Vec<Vec<u32>>,
}

/// The magic that begins a mesh asset's payload.
const ASSET_MAGIC: &[u8; 7] = b"Z3LMESH";

/// The payload version this build writes and reads.
const ASSET_VERSION: u8 = 1;

/// A baked mesh as the scene stores it: one shared payload and the name that identifies it.
///
/// A scene stores each mesh once and names it by the SHA-256 of its payload, so ten nodes that draw
/// one hinge hold one hinge in memory and write one asset in the file. The name is the identity:
/// equality is the name, and an edit builds a new asset rather than changing the one another node
/// may still name (copy on write: [`crate::Geometry::set_mesh`]).
#[derive(Clone, Debug, Deserialize)]
#[serde(try_from = "MeshAssetWire")]
pub struct MeshAsset {
    hash: AssetHash,
    mesh: Arc<Mesh>,
    /// The places a pointer may capture, derived on the first ask and shared with every clone of
    /// this asset, so two doors that carry one hinge derive them once per session (U130).
    places: Arc<PlacesMemo>,
}

impl MeshAsset {
    /// Names the mesh by its own bytes.
    pub fn new(mesh: Mesh) -> Self {
        let hash = AssetHash::of_mesh(&mesh);
        Self { hash, mesh: Arc::new(mesh), places: Arc::new(PlacesMemo::default()) }
    }

    /// The places this mesh offers a snap, in its own frame and in millimetres.
    ///
    /// Derived from the mesh's own triangles on the first ask and kept beside the payload, which is
    /// what makes two nodes that carry one asset answer the same corners without reading a vertex
    /// twice: the derivation is a function of the mesh, and the mesh is named by its digest, so a
    /// moved node re-frames the same set and an edited one builds a new asset with a new name.
    pub fn places(&self) -> Arc<MeshPlaces> {
        self.places
            .places
            .get_or_init(|| {
                self.places.derivations.fetch_add(1, Ordering::Relaxed);
                Arc::new(MeshPlaces::of(&self.mesh))
            })
            .clone()
    }

    /// How many times this asset's places were derived: one, however many nodes asked.
    pub fn place_derivations(&self) -> u32 {
        self.places.derivations.load(Ordering::Relaxed)
    }

    /// Whether the two assets share one derivation of their places.
    ///
    /// A clone of an asset — the copy of a node, an undo snapshot — shares the memo, so the two
    /// doors that carry one hinge derive its places once between them (U130).
    pub fn shares_places_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.places, &other.places)
    }

    /// The asset's name.
    pub const fn hash(&self) -> AssetHash {
        self.hash
    }

    /// The payload.
    pub fn as_mesh(&self) -> &Mesh {
        &self.mesh
    }

    /// The payload, copied out.
    pub fn to_mesh(&self) -> Mesh {
        (*self.mesh).clone()
    }

    /// The bytes a scene stores for this asset.
    pub fn asset_bytes(&self) -> Vec<u8> {
        self.mesh.asset_bytes()
    }
}

impl PartialEq for MeshAsset {
    /// Two assets are one when their names are one: the name is the digest of the payload.
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash
    }
}

impl Eq for MeshAsset {}

impl From<MeshAsset> for Mesh {
    fn from(asset: MeshAsset) -> Self {
        asset.to_mesh()
    }
}

impl TryFrom<MeshAssetWire> for MeshAsset {
    type Error = MeshError;

    fn try_from(wire: MeshAssetWire) -> Result<Self, Self::Error> {
        let asset = Self::new(Mesh::new(wire.positions, wire.faces)?);
        if asset.hash != wire.asset {
            return Err(MeshError::AssetDigest { expected: wire.asset, found: asset.hash });
        }
        Ok(asset)
    }
}

impl Serialize for MeshAsset {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        MeshAssetWire { asset: self.hash, positions: self.mesh.positions().to_vec(), faces: self.mesh.faces().to_vec() }
            .serialize(serializer)
    }
}

/// The memo a mesh's places are derived into, once per asset and shared by every clone of it.
#[derive(Debug, Default)]
struct PlacesMemo {
    /// The places, once something has asked for them.
    places: OnceLock<Arc<MeshPlaces>>,
    /// How many times they were derived: the count the cache's own test reads (U130).
    derivations: AtomicU32,
}

/// The places a baked mesh offers a snap, in its own frame and in millimetres.
///
/// The mesh's own vertices and its own triangles: a corner is a vertex of the mesh, the middle of an
/// edge and the middle of a face are places on one of its triangles, and both keep the mesh's own
/// indices, so an answer names a place of the document and never an index into a list this
/// derivation happened to build (U130). A body that answers more places than [`MAX_SNAP_PLACES`] is
/// *coarse*: the pointer then takes the triangles its ray can see rather than every one (ADR 0265).
#[derive(Clone, Debug, PartialEq)]
pub struct MeshPlaces {
    /// The mesh's vertex positions, in its own order, in millimetres.
    corners: Vec<DVec3>,
    /// The mesh's triangles: three indices of [`MeshPlaces::corners`], in the order of the mesh's
    /// faces and of a fan inside each face.
    triangles: Vec<[u32; 3]>,
    /// How far each triangle stands from its own middle, in millimetres: the radius a pointer far
    /// from a triangle's middle uses to rule the whole triangle out (U130).
    radii: Vec<f64>,
}

impl MeshPlaces {
    /// Derives a mesh's places from its vertices and its own fan triangulation.
    ///
    /// A face of more than three corners is fanned from its first vertex: the places a pointer names
    /// are points of the surface, and a fan puts every one of them on the material the face covers.
    /// A polygon larger than a triangle also gains the middle of its fan's diagonal as an edge, which
    /// is a place on the same surface and never a place beside it.
    pub fn of(mesh: &Mesh) -> Self {
        let corners: Vec<DVec3> = mesh
            .positions()
            .iter()
            .map(|position| {
                DVec3::new(position[0].millimetres_f64(), position[1].millimetres_f64(), position[2].millimetres_f64())
            })
            .collect();
        let mut triangles = Vec::new();
        for face in mesh.faces() {
            let Some(&first) = face.first() else {
                continue;
            };
            let Some(rest) = face.get(1..) else {
                continue;
            };
            for pair in rest.windows(2) {
                let (Some(&left), Some(&right)) = (pair.first(), pair.get(1)) else {
                    continue;
                };
                triangles.push([first, left, right]);
            }
        }
        let radii = triangles
            .iter()
            .map(|[first, second, third]| {
                let corner = |index: u32| corners.get(index as usize).copied();
                let (Some(a), Some(b), Some(c)) = (corner(*first), corner(*second), corner(*third)) else {
                    return 0.0;
                };
                let middle = (a + b + c) / 3.0;
                let radius = (a - middle).length().max((b - middle).length()).max((c - middle).length());
                if radius.is_finite() { radius } else { 0.0 }
            })
            .collect();
        Self { corners, triangles, radii }
    }

    /// The mesh's own vertex positions, in its own order, in millimetres.
    pub fn corners(&self) -> &[DVec3] {
        &self.corners
    }

    /// The mesh's own triangles, as indices of [`MeshPlaces::corners`].
    pub fn triangles(&self) -> &[[u32; 3]] {
        &self.triangles
    }

    /// How far triangle `index` stands from its own middle, in millimetres.
    pub fn radius(&self, index: usize) -> f64 {
        self.radii.get(index).copied().unwrap_or(0.0)
    }

    /// How many places the mesh offers a pointer: a corner, four places of every triangle.
    pub fn len(&self) -> usize {
        self.corners.len().saturating_add(self.triangles.len().saturating_mul(4))
    }

    /// Whether the mesh offers no place at all, which only a hostile asset can ask for.
    pub fn is_empty(&self) -> bool {
        self.corners.is_empty()
    }

    /// Whether the mesh offers more places than a pointer answers in full.
    pub fn is_coarse(&self) -> bool {
        self.len() > MAX_SNAP_PLACES
    }
}

/// A baked polygon mesh: the geometry payload of a mesh object.
///
/// Positions are local coordinates in the object's frame. Faces are polygons, not triangles: the
/// document keeps quads and larger faces so editing a box does not degrade it, and triangulation
/// happens only when the mesh is turned into a renderable drawable. A mesh is the source of truth;
/// it has no feature history, and undo is its only record ([ADR 0037]).
///
/// Validation is bounded and total: a hostile file cannot ask for an allocation it did not pay for,
/// and every index is checked before it is used.
///
/// [ADR 0037]: ../docs/decisions/0037-a-geometry-object-is-a-mesh-or-a-feature-history.md
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "MeshWire")]
pub struct Mesh {
    positions: Vec<[Length; 3]>,
    faces: Vec<Vec<u32>>,
}

impl Mesh {
    /// Validates and stores a mesh.
    pub fn new(positions: Vec<[Length; 3]>, faces: Vec<Vec<u32>>) -> Result<Self, MeshError> {
        if positions.is_empty() || faces.is_empty() {
            return Err(MeshError::Empty);
        }
        if positions.len() > MAX_MESH_VERTICES {
            return Err(MeshError::TooManyVertices { count: positions.len(), max: MAX_MESH_VERTICES });
        }
        if faces.len() > MAX_MESH_FACES {
            return Err(MeshError::TooManyFaces { count: faces.len(), max: MAX_MESH_FACES });
        }
        for (index, face) in faces.iter().enumerate() {
            if !(3..=MAX_FACE_VERTICES).contains(&face.len()) {
                return Err(MeshError::FaceVertexCount { face: index, count: face.len(), max: MAX_FACE_VERTICES });
            }
            let mut seen = HashSet::with_capacity(face.len());
            for vertex in face {
                if !seen.insert(*vertex) {
                    return Err(MeshError::FaceRepeatedVertex { face: index, vertex: *vertex });
                }
                if *vertex as usize >= positions.len() {
                    return Err(MeshError::FaceIndexOutOfBounds {
                        face: index,
                        vertex: *vertex,
                        vertices: positions.len(),
                    });
                }
            }
        }
        Ok(Self { positions, faces })
    }

    /// The local vertex positions.
    pub fn positions(&self) -> &[[Length; 3]] {
        &self.positions
    }

    /// The same surface with every corner that is the same point named once.
    ///
    /// A reader and a tessellator both spell a shared corner once per face: an STL has no index
    /// buffer at all, and the geometry kernel triangulates every face on its own. Two faces that
    /// meet then name two different vertices at one point, so the shell is *open* to any test that
    /// pairs its edges by index, and a body that no boolean can take is what the document would
    /// store. This joins exactly the spellings that agree — no tolerance — and drops a face it
    /// leaves without area, because such a face draws nothing and the mesh refuses a repeated
    /// vertex. A workpiece whose corners are out by more than the document's own resolution is the
    /// reader's weld, not this one (W2).
    pub fn welded(self) -> Result<Mesh, MeshError> {
        let mut slots: HashMap<[Length; 3], u32> = HashMap::with_capacity(self.positions.len());
        let mut positions: Vec<[Length; 3]> = Vec::with_capacity(self.positions.len());
        let mut remap: Vec<u32> = Vec::with_capacity(self.positions.len());
        for point in &self.positions {
            match slots.get(point) {
                Some(index) => remap.push(*index),
                None => {
                    let index = u32::try_from(positions.len())
                        .map_err(|_| MeshError::TooManyVertices { count: positions.len(), max: MAX_MESH_VERTICES })?;
                    slots.insert(*point, index);
                    positions.push(*point);
                    remap.push(index);
                }
            }
        }
        let mut faces = Vec::with_capacity(self.faces.len());
        for face in &self.faces {
            let mut ring: Vec<u32> = Vec::with_capacity(face.len());
            for corner in face {
                let Some(named) = remap.get(*corner as usize).copied() else {
                    continue;
                };
                if ring.last() != Some(&named) {
                    ring.push(named);
                }
            }
            while ring.len() > 1 && ring.first() == ring.last() {
                ring.pop();
            }
            if ring.len() >= 3 {
                faces.push(ring);
            }
        }
        Mesh::new(positions, faces)
    }

    /// The polygon faces, as vertex indices.
    pub fn faces(&self) -> &[Vec<u32>] {
        &self.faces
    }

    /// The bytes a scene stores for this mesh, and the bytes its asset is named by.
    ///
    /// The payload is the model's own: a magic, a version, the two counts, then every position as
    /// three little-endian `i64` micrometres and every face as its `u32` indices. It is canonical —
    /// one mesh has exactly one spelling — so the SHA-256 of these bytes names the mesh, and it is
    /// binary because a scene of imported hardware would otherwise write its vertices as decimal
    /// text ([ADR 0263])
    ///
    /// [ADR 0263]: ../docs/decisions/0263-a-mesh-is-an-asset-the-scene-names.md
    pub fn asset_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(
            ASSET_MAGIC.len().saturating_add(9).saturating_add(self.positions.len().saturating_mul(24)).saturating_add(
                self.faces.iter().map(|face| face.len().saturating_mul(4).saturating_add(4)).sum::<usize>(),
            ),
        );
        bytes.extend_from_slice(ASSET_MAGIC);
        bytes.push(ASSET_VERSION);
        bytes.extend_from_slice(&u32::try_from(self.positions.len()).unwrap_or(u32::MAX).to_le_bytes());
        bytes.extend_from_slice(&u32::try_from(self.faces.len()).unwrap_or(u32::MAX).to_le_bytes());
        for position in &self.positions {
            for coordinate in position {
                bytes.extend_from_slice(&coordinate.micrometres().to_le_bytes());
            }
        }
        for face in &self.faces {
            bytes.extend_from_slice(&u32::try_from(face.len()).unwrap_or(u32::MAX).to_le_bytes());
            for vertex in face {
                bytes.extend_from_slice(&vertex.to_le_bytes());
            }
        }
        bytes
    }

    /// Reads the payload a scene stores for a mesh ([`Mesh::asset_bytes`]).
    ///
    /// Every count is checked against the payload's own length before an allocation is made from it,
    /// and the topology is validated by [`Mesh::new`], so a hostile asset is a readable error and
    /// never an out-of-bounds read or an unbounded allocation.
    pub fn from_asset_bytes(bytes: &[u8]) -> Result<Self, MeshError> {
        let Some(magic) = bytes.get(..ASSET_MAGIC.len()) else {
            return Err(MeshError::AssetMagic);
        };
        if magic != ASSET_MAGIC {
            return Err(MeshError::AssetMagic);
        }
        let version = bytes.get(ASSET_MAGIC.len()).copied().ok_or(MeshError::AssetMagic)?;
        if version != ASSET_VERSION {
            return Err(MeshError::AssetVersion { found: version, supported: ASSET_VERSION });
        }
        let header = ASSET_MAGIC.len().saturating_add(1);
        let vertex_count = read_le_u32(bytes, header).ok_or(MeshError::AssetMagic)? as usize;
        let face_count = read_le_u32(bytes, header.saturating_add(4)).ok_or(MeshError::AssetMagic)? as usize;
        if vertex_count > MAX_MESH_VERTICES {
            return Err(MeshError::TooManyVertices { count: vertex_count, max: MAX_MESH_VERTICES });
        }
        if face_count > MAX_MESH_FACES {
            return Err(MeshError::TooManyFaces { count: face_count, max: MAX_MESH_FACES });
        }

        let mut cursor = header.saturating_add(8);
        let vertices_at = cursor
            .checked_add(vertex_count.saturating_mul(24))
            .ok_or(MeshError::AssetLength { found: bytes.len(), expected: usize::MAX })?;
        // The face block's length is the sum of its own counts, so it is measured before it is read.
        let mut at = vertices_at;
        for face in 0..face_count {
            let count =
                read_le_u32(bytes, at).ok_or(MeshError::AssetLength { found: bytes.len(), expected: at })? as usize;
            at = at.saturating_add(4);
            if !(3..=MAX_FACE_VERTICES).contains(&count) {
                return Err(MeshError::FaceVertexCount { face, count, max: MAX_FACE_VERTICES });
            }
            at = at.saturating_add(count.saturating_mul(4));
        }
        if at != bytes.len() {
            return Err(MeshError::AssetLength { found: bytes.len(), expected: at });
        }

        let mut positions = Vec::with_capacity(vertex_count);
        for _ in 0..vertex_count {
            let mut point = [Length::ZERO; 3];
            for slot in &mut point {
                let value = read_le_i64(bytes, cursor)
                    .ok_or(MeshError::AssetLength { found: bytes.len(), expected: cursor })?;
                *slot = Length::from_micrometres(value);
                cursor = cursor.saturating_add(8);
            }
            positions.push(point);
        }
        let mut faces = Vec::with_capacity(face_count);
        for _ in 0..face_count {
            let count = read_le_u32(bytes, cursor)
                .ok_or(MeshError::AssetLength { found: bytes.len(), expected: cursor })?
                as usize;
            cursor = cursor.saturating_add(4);
            let mut face = Vec::with_capacity(count);
            for _ in 0..count {
                let vertex = read_le_u32(bytes, cursor)
                    .ok_or(MeshError::AssetLength { found: bytes.len(), expected: cursor })?;
                face.push(vertex);
                cursor = cursor.saturating_add(4);
            }
            faces.push(face);
        }
        Self::new(positions, faces)
    }

    /// Replaces one vertex position; returns an error for an unknown index.
    pub fn set_position(&mut self, index: usize, position: [Length; 3]) -> Result<(), MeshError> {
        let Some(slot) = self.positions.get_mut(index) else {
            return Err(MeshError::VertexIndexOutOfBounds { vertex: index, count: self.positions.len() });
        };
        *slot = position;
        Ok(())
    }

    /// The minimum and maximum local corners of the vertex cloud, in micrometres.
    pub fn bounds_micrometres(&self) -> ([i64; 3], [i64; 3]) {
        let mut min = [i64::MAX; 3];
        let mut max = [i64::MIN; 3];
        for position in &self.positions {
            for (axis, value) in position.iter().enumerate() {
                let value = value.micrometres();
                min[axis] = min[axis].min(value);
                max[axis] = max[axis].max(value);
            }
        }
        (min, max)
    }

    /// Builds a box between two opposite corners, `min` and `max`.
    ///
    /// The six quads are counter-clockwise seen from outside, whichever corner the caller calls
    /// `min`, so a box built from its base corner and one built around the origin have the same
    /// faces. A box whose sides are not all positive is refused: a flat or inside-out box is a
    /// shape the document cannot hold ([ADR 0054]).
    ///
    /// [ADR 0054]: ../docs/decisions/0054-a-primitive-keeps-the-parameters-that-built-it.md
    pub fn cuboid(min: [Length; 3], max: [Length; 3]) -> Result<Self, MeshError> {
        let mut sides = [0i64; 3];
        for (axis, side) in sides.iter_mut().enumerate() {
            let start = min[axis].micrometres();
            let end = max[axis].micrometres();
            *side = end.checked_sub(start).ok_or(MeshError::NonPositiveSize { size: end })?;
            if *side <= 0 {
                return Err(MeshError::NonPositiveSize { size: *side });
            }
        }
        let corner = |x: i64, y: i64, z: i64| {
            let steps = [x, y, z];
            let mut point = [Length::ZERO; 3];
            for (axis, step) in steps.iter().enumerate() {
                let offset = sides[axis].saturating_mul(*step);
                point[axis] = Length::from_micrometres(min[axis].micrometres().saturating_add(offset));
            }
            point
        };
        let positions = vec![
            corner(0, 0, 0),
            corner(1, 0, 0),
            corner(1, 1, 0),
            corner(0, 1, 0),
            corner(0, 0, 1),
            corner(1, 0, 1),
            corner(1, 1, 1),
            corner(0, 1, 1),
        ];
        Self::new(
            positions,
            vec![
                vec![0, 3, 2, 1],
                vec![4, 5, 6, 7],
                vec![0, 1, 5, 4],
                vec![1, 2, 6, 5],
                vec![2, 3, 7, 6],
                vec![3, 0, 4, 7],
            ],
        )
    }
}

fn read_le_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let end = at.checked_add(4)?;
    <[u8; 4]>::try_from(bytes.get(at..end)?).ok().map(u32::from_le_bytes)
}

fn read_le_i64(bytes: &[u8], at: usize) -> Option<i64> {
    let end = at.checked_add(8)?;
    <[u8; 8]>::try_from(bytes.get(at..end)?).ok().map(i64::from_le_bytes)
}

impl TryFrom<MeshWire> for Mesh {
    type Error = MeshError;

    fn try_from(wire: MeshWire) -> Result<Self, Self::Error> {
        Self::new(wire.positions, wire.faces)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::*;
    use crate::*;

    #[test]
    fn mesh_rejects_bad_topology() {
        let p = millimetres;
        let square = vec![[p(0), p(0), p(0)], [p(1), p(0), p(0)], [p(1), p(1), p(0)]];
        assert_eq!(Mesh::new(Vec::new(), vec![vec![0, 1, 2]]), Err(MeshError::Empty));
        assert_eq!(Mesh::new(square.clone(), Vec::new()), Err(MeshError::Empty));
        assert_eq!(
            Mesh::new(square.clone(), vec![vec![0, 1]]),
            Err(MeshError::FaceVertexCount { face: 0, count: 2, max: MAX_FACE_VERTICES })
        );
        assert_eq!(
            Mesh::new(square.clone(), vec![vec![0, 1, 1]]),
            Err(MeshError::FaceRepeatedVertex { face: 0, vertex: 1 })
        );
        assert_eq!(
            Mesh::new(square, vec![vec![0, 1, 3]]),
            Err(MeshError::FaceIndexOutOfBounds { face: 0, vertex: 3, vertices: 3 })
        );
    }

    #[test]
    fn mesh_caps_the_vertices_of_one_face() {
        let p = millimetres;
        let positions: Vec<[Length; 3]> = (0..=MAX_FACE_VERTICES).map(|index| [p(index as i64), p(0), p(0)]).collect();
        let face: Vec<u32> = (0..=MAX_FACE_VERTICES as u32).collect();
        assert_eq!(
            Mesh::new(positions, vec![face]),
            Err(MeshError::FaceVertexCount { face: 0, count: MAX_FACE_VERTICES + 1, max: MAX_FACE_VERTICES })
        );
    }

    #[test]
    fn a_box_needs_three_positive_sides() {
        let cases = [
            ([Length::ZERO, millimetres(10), millimetres(10)], 0),
            ([millimetres(10), Length::from_micrometres(-1), millimetres(10)], -1),
            ([millimetres(10), millimetres(10), Length::ZERO], 0),
        ];
        for (sides, size) in cases {
            assert_eq!(Mesh::cuboid([Length::ZERO; 3], sides), Err(MeshError::NonPositiveSize { size }));
        }
    }

    #[test]
    fn a_box_spans_the_two_corners_it_was_given() {
        let min = [millimetres(-10), millimetres(5), millimetres(0)];
        let max = [millimetres(90), millimetres(45), millimetres(18)];
        let box_mesh = Mesh::cuboid(min, max).expect("a box");
        assert_eq!(box_mesh.positions().len(), 8);
        assert_eq!(box_mesh.faces().len(), 6);
        assert_eq!(box_mesh.bounds_micrometres(), ([-10_000, 5_000, 0], [90_000, 45_000, 18_000]));
        assert!(
            box_mesh.positions().contains(&min) && box_mesh.positions().contains(&max),
            "both corners are vertices"
        );
    }

    #[test]
    fn a_mesh_asset_round_trips_its_own_bytes() {
        let mesh =
            Mesh::cuboid([Length::ZERO; 3], [millimetres(40), millimetres(20), millimetres(120)]).expect("a beam");
        let bytes = mesh.asset_bytes();
        assert_eq!(Mesh::from_asset_bytes(&bytes).expect("the payload reads"), mesh);
    }

    #[test]
    fn a_hostile_mesh_asset_is_a_readable_error_and_never_a_read_past_its_end() {
        let mesh = Mesh::cuboid([Length::ZERO; 3], [millimetres(10); 3]).expect("a box");
        let bytes = mesh.asset_bytes();

        let mut foreign = bytes.clone();
        foreign[0] = b'X';
        assert_eq!(Mesh::from_asset_bytes(&foreign), Err(MeshError::AssetMagic));

        let mut version = bytes.clone();
        version[ASSET_MAGIC.len()] = ASSET_VERSION + 1;
        assert!(matches!(Mesh::from_asset_bytes(&version), Err(MeshError::AssetVersion { .. })));

        for cut in [0, 4, 8, bytes.len() - 1] {
            let short = bytes.get(..cut).unwrap_or_default();
            assert!(Mesh::from_asset_bytes(short).is_err(), "a payload cut to {cut} bytes is refused");
        }
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(matches!(Mesh::from_asset_bytes(&longer), Err(MeshError::AssetLength { .. })));
    }

    #[test]
    fn an_asset_whose_name_is_not_its_digest_is_refused() {
        let mesh = Mesh::cuboid([Length::ZERO; 3], [millimetres(10); 3]).expect("a box");
        let mut value = serde_json::to_value(MeshAsset::new(mesh.clone())).expect("the asset serializes");
        assert_eq!(
            value.get("asset").and_then(serde_json::Value::as_str),
            Some(AssetHash::of_mesh(&mesh).to_string().as_str())
        );
        value["asset"] = serde_json::Value::String(AssetHash::of_bytes(b"other").to_string());
        let refused = serde_json::from_value::<MeshAsset>(value).expect_err("a lying name is refused");
        assert!(refused.to_string().contains("hash to"), "the sentence names the digest: {refused}");
    }
}
