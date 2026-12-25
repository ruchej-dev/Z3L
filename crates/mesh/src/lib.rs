//! Triangle meshes derived from the document model.
//!
//! Turns a panel body into indexed geometry with normals. Coordinates stay in the body's local
//! frame; a placement is applied later by the scene. This crate owns no GPU state.
//!
//! [`EvaluationCache`] is the one evaluator the viewport and `object.collapse` share. A node is
//! re-evaluated only when the inputs its mesh was derived from change, so a move, a rename or an
//! unrelated edit rebuilds no mesh. The cache keeps the derivation inputs beside the mesh and
//! compares them; a global [`Revision`] alone would invalidate every node on every edit.
//!
//! The same entry also holds the **holes a panel receives** from the drilling objects that reach it
//! ([`model::derive_holes`]). They are derived from the panel, its world placement and those
//! objects, and compared on those three alone: a hinge that moves re-derives the holes and leaves
//! the panel's mesh alone, because a hole is not part of the body the mesh draws yet.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use geom::{Aabb, DVec3, MeshData, triangulate_face};
use kernel::{BodyId, KernelError, SolidKernel, TessOptions};
use model::{
    BandingSpec, BentForm, Constructive, CornerBanding, DerivedHoles, Drilling, EdgeBanding, EdgeBevel, EdgeProfile,
    HoleError, Id, ItemId, Machining, Mesh, Object, Panel, PanelGeometry, PanelNominalSize, PanelOutline, PanelTrims,
    Path, Placement, Primitive, ProfileMember, Revision, RingBanding, SegmentSource, derive_holes,
};
use param::{
    BandSource, ContentCache, ContentDigest, ContentHasher, EdgeBandProfile, ParamError, build_constructive_mesh,
    build_panel_parts_with, build_profile_member_mesh, deform_bent_mesh,
};
use serde::Serialize;
use thiserror::Error;
use units::Length;

/// The viewport's chord tolerance when a stored path becomes a line chain, in millimetres.
///
/// It matches the kernel profile tolerance, so the line the user sees follows the curve a later
/// extrusion is built from.
pub const PATH_SAMPLE_TOLERANCE_MM: f64 = 0.05;

/// An error raised while building a render mesh.
#[derive(Debug, Error)]
pub enum MeshError {
    /// The geometry kernel rejected or failed tessellation.
    #[error(transparent)]
    Kernel(#[from] KernelError),
    /// The parametric evaluation of a body failed.
    #[error(transparent)]
    Param(#[from] ParamError),
    /// The document rejected the derived polygon mesh.
    #[error("invalid primitive mesh: {0}")]
    Model(#[from] model::MeshError),
    /// The holes a panel receives could not be derived.
    #[error(transparent)]
    Holes(#[from] HoleError),
    /// The adapter returned a mesh that is not safe to render.
    #[error("invalid panel mesh: {0}")]
    Invalid(String),
}

/// Tessellates a panel body and checks the mesh before it reaches the renderer.
///
/// The returned positions and normals are in the body's local millimetres. The caller must keep
/// the body alive in the kernel for the duration of the call; the mesh itself owns no kernel
/// handle.
pub fn tessellate_panel(kernel: &dyn SolidKernel, body: BodyId, options: &TessOptions) -> Result<MeshData, MeshError> {
    let mesh = kernel.tessellate(body, options)?;
    validate_mesh(&mesh)?;
    Ok(mesh)
}

/// Evaluates a constructive object into its document mesh.
///
/// This is the one definition of the mesh a feature history produces: the viewport draws it and
/// `object.collapse` bakes it, so a collapsed object keeps exactly the shape the user saw.
///
/// A body whose outline carries a hole has no analytic mesh, exactly as a body with a step has
/// none: the caps are two rings of the same face, and answering with the outer one would bake a
/// solid block in place of the frame on screen (G5).
pub fn evaluate_constructive(constructive: &Constructive) -> Result<Mesh, MeshError> {
    if !constructive.holes().is_empty() {
        return Err(KernelError::Unsupported(
            "a body whose outline carries a hole is built by the geometry kernel, not from its outline",
        )
        .into());
    }
    Ok(build_constructive_mesh(constructive)?)
}

/// Evaluates a constructive object into flat-shaded render triangles.
pub fn constructive_mesh(constructive: &Constructive) -> Result<MeshData, MeshError> {
    object_mesh(&evaluate_constructive(constructive)?)
}

/// Evaluates a profile linear member into its document mesh.
///
/// This is the one definition of the swept section (ADR 0349): the viewport draws it and a collapse
/// bakes it. The parameters are document data, so the sweep and the trigonometry happen in `param`,
/// at the geometry boundary.
pub fn evaluate_profile_member(member: &ProfileMember) -> Result<Mesh, MeshError> {
    Ok(build_profile_member_mesh(member)?)
}

/// Evaluates a profile linear member into render triangles with smooth normals where the surface
/// is curved and sharp normals across a section corner.
///
/// The member compiles onto the shared sweep (N44, ADR 0354), so a bent guide and a round section
/// are curved bodies: the same per-corner smoothing a parametric primitive gets keeps an arc round
/// while a rectangular section keeps its four sharp corners.
pub fn profile_member_mesh(member: &ProfileMember) -> Result<MeshData, MeshError> {
    smooth_mesh(&evaluate_profile_member(member)?)
}

/// Evaluates a parametric primitive into its document mesh.
///
/// This is the one definition of the mesh a primitive's parameters produce: the viewport draws it
/// and `object.collapse` bakes it, so a collapsed primitive keeps exactly the shape the user saw
/// ([ADR 0054]). The parameters are document data, so the trigonometry happens in `param`, at the
/// geometry boundary — where the compile of a primitive body also needs it.
///
/// [ADR 0054]: ../docs/decisions/0054-a-primitive-keeps-the-parameters-that-built-it.md
pub fn evaluate_primitive(primitive: &Primitive) -> Result<Mesh, MeshError> {
    if !primitive.is_plain() {
        // A body with a step has no analytic mesh, exactly as a drawn body with a step has none:
        // answering with the plain shape would bake a body that is not the one on screen.
        return Err(KernelError::Unsupported(
            "a primitive with a boolean step is built by the geometry kernel, not from its parameters",
        )
        .into());
    }
    Ok(param::build_primitive_mesh(primitive)?)
}

/// Evaluates a primitive body into flat-shaded render triangles, through the kernel when it has steps.
///
/// A plain primitive is drawn from its parameters, which costs no kernel step. A body that carries a
/// boolean step has no analytic mesh at all, so the kernel builds it exactly as it builds a drawn
/// body with a step (W1, ADR 0197).
///
/// [ADR 0197]: ../docs/decisions/0197-a-body-boolean-is-a-step-that-names-its-tool.md
pub fn primitive_mesh_with(
    primitive: &Primitive,
    kernel: &mut dyn SolidKernel,
    options: &TessOptions,
) -> Result<MeshData, MeshError> {
    if primitive.is_plain() {
        return primitive_mesh(primitive);
    }
    let handle = param::evaluate_primitive_body(kernel, primitive)?;
    // The body is released even when tessellation refuses it: a node that cannot be built must not
    // leave a solid behind in the kernel for the rest of the session (W1).
    let data = tessellate_panel(&*kernel, handle, options);
    kernel.clear();
    data
}

/// Evaluates a parametric primitive into render triangles with smooth normals where the surface is
/// smooth, and sharp normals across a crease.
///
/// A primitive is a curved body — a ball, a vase — and flat-shading every facet made its silhouette
/// and its reflections read as a low-resolution polygon. The normals are averaged at a welded vertex
/// across the faces that belong to the same surface (within a crease angle), so a sphere is smooth
/// and a cone's rim stays sharp (U165).
pub fn primitive_mesh(primitive: &Primitive) -> Result<MeshData, MeshError> {
    smooth_mesh(&evaluate_primitive(primitive)?)
}

/// Triangulates a closed primitive mesh with per-corner smooth normals, split at creases sharper
/// than sixty degrees.
fn smooth_mesh(mesh: &Mesh) -> Result<MeshData, MeshError> {
    const CREASE_COS: f64 = 0.5;
    let positions: Vec<DVec3> = mesh
        .positions()
        .iter()
        .map(|point| DVec3::new(point[0].millimetres_f64(), point[1].millimetres_f64(), point[2].millimetres_f64()))
        .collect();
    // Weld by position at the document's micrometre, so two copies of one corner average together.
    let mut welded = HashMap::<[i64; 3], usize>::new();
    let mut owner: Vec<usize> = Vec::with_capacity(mesh.positions().len());
    for point in mesh.positions() {
        let key = [point[0].micrometres(), point[1].micrometres(), point[2].micrometres()];
        let next = welded.len();
        let id = *welded.entry(key).or_insert(next);
        owner.push(id);
    }
    let mut triangles: Vec<[u32; 3]> = Vec::new();
    let mut face_normals: Vec<DVec3> = Vec::new();
    let mut corner_points: Vec<[DVec3; 3]> = Vec::new();
    for face in mesh.faces() {
        let Some(first) = face.first().copied() else { continue };
        for corner in 1..face.len().saturating_sub(1) {
            let (second, third) = (face[corner], face[corner + 1]);
            let (Some(a), Some(b), Some(c)) = (
                positions.get(first as usize).copied(),
                positions.get(second as usize).copied(),
                positions.get(third as usize).copied(),
            ) else {
                continue;
            };
            let Some(normal) = (b - a).cross(c - a).try_normalize() else { continue };
            triangles.push([first, second, third]);
            face_normals.push(normal);
            corner_points.push([a, b, c]);
        }
    }
    let mut incident: Vec<Vec<usize>> = vec![Vec::new(); welded.len()];
    for (index, triangle) in triangles.iter().enumerate() {
        for vertex in triangle {
            if let Some(list) = owner.get(*vertex as usize).and_then(|weld| incident.get_mut(*weld)) {
                list.push(index);
            }
        }
    }
    let mut out_positions = Vec::with_capacity(triangles.len() * 3);
    let mut out_normals = Vec::with_capacity(triangles.len() * 3);
    let mut out_indices = Vec::with_capacity(triangles.len() * 3);
    for (index, triangle) in triangles.iter().enumerate() {
        let face_normal = face_normals.get(index).copied().unwrap_or(DVec3::Z);
        let points = corner_points.get(index).copied().unwrap_or([DVec3::ZERO; 3]);
        for (corner, vertex) in triangle.iter().enumerate() {
            let mut sum = DVec3::ZERO;
            let weld = owner.get(*vertex as usize).copied();
            if let Some(list) = weld.and_then(|weld| incident.get(weld)) {
                for other in list {
                    let Some(normal) = face_normals.get(*other).copied() else { continue };
                    if normal.dot(face_normal) >= CREASE_COS {
                        sum += normal;
                    }
                }
            }
            let normal = sum.try_normalize().unwrap_or(face_normal);
            let point = points.get(corner).copied().unwrap_or(DVec3::ZERO);
            out_positions.push([point.x as f32, point.y as f32, point.z as f32]);
            out_normals.push([normal.x as f32, normal.y as f32, normal.z as f32]);
            out_indices.push(out_positions.len().saturating_sub(1) as u32);
        }
    }
    let data = MeshData { positions: out_positions, normals: out_normals, indices: out_indices };
    validate_mesh(&data)?;
    Ok(data)
}

/// Triangulates a document mesh into flat-shaded renderable triangles.
///
/// Every face is ear-clipped in its own plane, so a concave cap keeps its triangles inside the
/// contour; a face that ear clipping rejects — a self-crossing one, which dragging a vertex can
/// make — falls back to a fan so the edited mesh still draws. Each face gets one normal, so the
/// object renders faceted without smoothing. Positions are converted from micrometres to local
/// millimetres here, at the render boundary, and a degenerate face is skipped rather than producing
/// a NaN normal.
pub fn object_mesh(mesh: &Mesh) -> Result<MeshData, MeshError> {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();
    for face in mesh.faces() {
        // A face of three points is a triangle already, and this function is what a baked mesh pays
        // per face: a K3 kitchen is 1.2 M faces, nearly every one of them three points, and the
        // general path below projected each one, checked that it was simple and picked an ear to
        // reach the same three vertices in the same order — 0.9 µs a face, 1.1 s of the rebuild
        // (`docs/performance.md` §1.1). The three-point case is the answer, not the work.
        if let [first, second, third] = face.as_slice() {
            let points = [face_point(mesh, *first)?, face_point(mesh, *second)?, face_point(mesh, *third)?];
            let Some(normal) = face_normal(&points) else { continue };
            push_triangle(
                &mut positions,
                &mut normals,
                &mut indices,
                points,
                [normal.x as f32, normal.y as f32, normal.z as f32],
            )?;
            continue;
        }
        let points = face_points(mesh, face)?;
        let Some(normal) = face_normal(&points) else {
            continue;
        };
        let normal = [normal.x as f32, normal.y as f32, normal.z as f32];
        let triangles = triangulate_face(&points).unwrap_or_else(|_| fan_triangles(points.len()));
        for triangle in triangles {
            let [Some(first), Some(second), Some(third)] = triangle.map(|index| points.get(index as usize).copied())
            else {
                return Err(MeshError::Invalid("a triangle refers to a missing vertex".into()));
            };
            push_triangle(&mut positions, &mut normals, &mut indices, [first, second, third], normal)?;
        }
    }
    let data = MeshData { positions, normals, indices };
    if data.is_empty() {
        // Every face was degenerate, so there is nothing to draw. An object must not fail the
        // whole frame because one of its faces has zero area.
        return Ok(data);
    }
    validate_mesh(&data)?;
    Ok(data)
}

/// Appends one flat triangle to the render mesh: three vertices carrying one face normal.
fn push_triangle(
    positions: &mut Vec<[f32; 3]>,
    normals: &mut Vec<[f32; 3]>,
    indices: &mut Vec<u32>,
    points: [DVec3; 3],
    normal: [f32; 3],
) -> Result<(), MeshError> {
    if positions.len() > (u32::MAX as usize).saturating_sub(3) {
        return Err(MeshError::Invalid("the object has too many vertices to index".into()));
    }
    let Ok(base) = u32::try_from(positions.len()) else {
        return Err(MeshError::Invalid("the object has too many vertices to index".into()));
    };
    for point in points {
        positions.push([point.x as f32, point.y as f32, point.z as f32]);
        normals.push(normal);
    }
    indices.extend([base, base + 1, base + 2]);
    Ok(())
}

/// Two triangles sharing an edge lie on one surface when their normals differ by less than about
/// 0.08 degrees. A quad's diagonal is exactly coplanar; a cube's edge turns by 90 degrees.
///
/// The margin guards rounding noise, not a display radius: a face normal is computed from positions
/// that are micrometres rounded to `f32` millimetres, so two triangles of one flat face disagree by
/// a few millionths of a degree rather than by zero. It must stay below the smallest fold a mesher
/// produces on a body the user calls curved, so that a finely tessellated ball keeps its
/// graticule: at 256 sides the meridian fold between two adjacent strips falls to about 0.001
/// degrees, and an opaque margin of 2.6 degrees erased every meridian of a fine ball and left its
/// poles bald while the latitude rings survived.
///
/// The comparison is on the absolute dot product: a tessellator may emit a coplanar pair with
/// opposite winding, and a fold of 180 degrees has no thickness to draw an edge on either.
const COPLANAR_COS: f64 = 0.999_999;

/// The display edges of a mesh: boundary and crease edges, two vertex indices per edge.
///
/// Vertices are matched by their position quantised to one micrometre, so a flat-shaded mesh that
/// stores one vertex per face still finds the edge a neighbouring triangle shares. An edge used by
/// one triangle is a boundary and is kept. An edge shared by two triangles is kept only when the
/// surface turns across it by more than the coplanar margin allows: a quad's diagonal and every
/// other coplanar triangulation edge is dropped, while a cube's twelve edges and a smooth body's
/// finer graticule survive. A degenerate triangle, a missing index and a
/// non-finite position contribute nothing, so the list is always safe to draw as a line list.
///
/// The list is derived beside the mesh and cached with it under the same inputs (ADR 0053), so the
/// edge pass never searches the mesh per frame. [`mesh_all_edges`] keeps the full triangulation for
/// the optional diagnostic style.
pub fn mesh_edges(mesh: &MeshData) -> Vec<u32> {
    struct Use {
        a: u32,
        b: u32,
        normal: DVec3,
        shared: bool,
        crease: bool,
    }

    let mut uses: Vec<Use> = Vec::with_capacity(mesh.indices.len());
    let mut lookup: HashMap<([i64; 3], [i64; 3]), usize> = HashMap::new();
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let (Some(a), Some(b), Some(c)) = (
            vertex_position(mesh, triangle[0]),
            vertex_position(mesh, triangle[1]),
            vertex_position(mesh, triangle[2]),
        ) else {
            continue;
        };
        let Some(normal) = (b - a).cross(c - a).try_normalize() else {
            continue;
        };
        for (start, end) in [(triangle[0], triangle[1]), (triangle[1], triangle[2]), (triangle[2], triangle[0])] {
            if start == end {
                continue;
            }
            let (Some(first), Some(second)) = (edge_key(mesh, start), edge_key(mesh, end)) else {
                continue;
            };
            if first == second {
                continue;
            }
            let key = if first <= second { (first, second) } else { (second, first) };
            match lookup.get(&key) {
                Some(index) => {
                    if let Some(record) = uses.get_mut(*index) {
                        record.shared = true;
                        if record.normal.dot(normal).abs() < COPLANAR_COS {
                            record.crease = true;
                        }
                    }
                }
                None => {
                    lookup.insert(key, uses.len());
                    uses.push(Use { a: start, b: end, normal, shared: false, crease: false });
                }
            }
        }
    }

    let mut edges = Vec::with_capacity(uses.len() * 2);
    for record in &uses {
        if !record.shared || record.crease {
            edges.extend_from_slice(&[record.a, record.b]);
        }
    }
    edges
}

/// Every unique triangle edge of a mesh, triangulation diagonals included.
///
/// This is the raw wireframe list behind the optional *all surface edges* setting. The default
/// [`mesh_edges`] is what a shaded view wants; this one is honest about the triangles the mesher
/// produced. It follows the same deduplication, skip and budget rules.
pub fn mesh_all_edges(mesh: &MeshData) -> Vec<u32> {
    let mut edges = Vec::with_capacity(mesh.indices.len());
    let mut seen = HashSet::new();
    for triangle in mesh.indices.as_chunks::<3>().0 {
        for (a, b) in [(triangle[0], triangle[1]), (triangle[1], triangle[2]), (triangle[2], triangle[0])] {
            if a == b {
                continue;
            }
            let (Some(first), Some(second)) = (edge_key(mesh, a), edge_key(mesh, b)) else {
                continue;
            };
            if first == second {
                continue;
            }
            let key = if first <= second { (first, second) } else { (second, first) };
            if seen.insert(key) {
                edges.extend_from_slice(&[a, b]);
            }
        }
    }
    edges
}

/// The finite local position of one vertex, or `None` for a missing or hostile one.
fn vertex_position(mesh: &MeshData, index: u32) -> Option<DVec3> {
    let position = mesh.positions.get(index as usize)?;
    let value = DVec3::new(f64::from(position[0]), f64::from(position[1]), f64::from(position[2]));
    value.is_finite().then_some(value)
}

/// The quantised position of one vertex, or `None` for a missing or non-finite one.
fn edge_key(mesh: &MeshData, index: u32) -> Option<[i64; 3]> {
    let position = mesh.positions.get(index as usize)?;
    let mut key = [0i64; 3];
    for (slot, value) in key.iter_mut().zip(position) {
        let scaled = f64::from(*value) * 1000.0;
        if !scaled.is_finite() || !(-9.0e18..=9.0e18).contains(&scaled) {
            return None;
        }
        *slot = scaled.round() as i64;
    }
    Some(key)
}

/// Samples a stored path into the local points the viewport draws as a line chain.
///
/// The chain is sampled as an open contour even when the path is closed, so the closing segment is
/// drawn; the joint rule is the document's own, so a large arc whose rounded end misses the next
/// point is still one chain (ADR 0072).
pub fn path_points(path: &Path) -> Result<Vec<DVec3>, MeshError> {
    let segments = path
        .segments()
        .map(|segment| segment.to_geom())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| MeshError::Invalid(error.to_string()))?;
    let chain = geom::Contour::new_with_joint_tolerance(segments, false, |first, next| {
        model::joint_tolerance_mm(*first, *next)
    })
    .map_err(|error| MeshError::Invalid(error.to_string()))?;
    let samples = chain.sample(PATH_SAMPLE_TOLERANCE_MM).map_err(|error| MeshError::Invalid(error.to_string()))?;
    Ok(samples.into_iter().map(|point| DVec3::new(point.x, point.y, 0.0)).collect())
}

/// The derived geometry of one node, in its local frame.
///
/// A panel contributes its body and one mesh per band, a geometry object contributes one mesh, and
/// a path contributes a line chain instead. The meshes are shared handles, so a cache hit and a
/// scene rebuild copy an [`Arc`], never vertex data. Each solid's local [`Aabb`] is measured once
/// here, which is what lets a scene walk turn eight corners into a world box instead of reading
/// every vertex (X56).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeGeometry {
    body: Option<Arc<MeshData>>,
    body_bounds: Option<Aabb>,
    body_edges: Option<Arc<[u32]>>,
    body_all_edges: Option<Arc<[u32]>>,
    bands: Vec<Arc<MeshData>>,
    band_bounds: Vec<Option<Aabb>>,
    band_edges: Vec<Arc<[u32]>>,
    band_all_edges: Vec<Arc<[u32]>>,
    band_materials: Vec<Option<ItemId>>,
    polylines: Vec<Arc<[DVec3]>>,
}

impl NodeGeometry {
    /// The panel body or the object mesh, when the node has a solid.
    pub const fn body(&self) -> Option<&Arc<MeshData>> {
        self.body.as_ref()
    }

    /// The box around [`NodeGeometry::body`] in the node's local millimetres, or `None` when the
    /// body has no finite vertex.
    pub const fn body_bounds(&self) -> Option<Aabb> {
        self.body_bounds
    }

    /// The display edges of [`NodeGeometry::body`]: boundary and crease edges, two indices per edge.
    pub const fn body_edges(&self) -> Option<&Arc<[u32]>> {
        self.body_edges.as_ref()
    }

    /// Every triangle edge of [`NodeGeometry::body`], diagonals included.
    pub const fn body_all_edges(&self) -> Option<&Arc<[u32]>> {
        self.body_all_edges.as_ref()
    }

    /// One mesh per evaluated band, in application order.
    pub fn bands(&self) -> &[Arc<MeshData>] {
        &self.bands
    }

    /// The box around each band's mesh, in the same order as [`NodeGeometry::bands`].
    ///
    /// A band mesh is validated before it reaches here, so its box is always measured; the `Option`
    /// keeps this list aligned with the meshes rather than dropping an entry.
    pub fn band_bounds(&self) -> &[Option<Aabb>] {
        &self.band_bounds
    }

    /// The display edges of each evaluated band, in the same order as [`NodeGeometry::bands`].
    pub fn band_edges(&self) -> &[Arc<[u32]>] {
        &self.band_edges
    }

    /// Every triangle edge of each evaluated band, in the same order as [`NodeGeometry::bands`].
    pub fn band_all_edges(&self) -> &[Arc<[u32]>] {
        &self.band_all_edges
    }

    /// The catalogue record each evaluated band names, in the same order as [`NodeGeometry::bands`].
    ///
    /// A band's render appearance is the record's own, not the board's, so the frame needs this id
    /// beside the mesh. `None` is a band whose record vanished while the cache held its mesh.
    pub fn band_materials(&self) -> &[Option<ItemId>] {
        &self.band_materials
    }

    /// The line chains of a drawing object, when the node has no solid.
    ///
    /// A path is one chain and a contour set is one chain per ring, in the order the rings are
    /// stored. A node with a solid has none.
    pub fn polylines(&self) -> &[Arc<[DVec3]>] {
        &self.polylines
    }

    /// Whether the node has nothing to draw.
    pub fn is_empty(&self) -> bool {
        self.body.is_none() && self.bands.is_empty() && self.polylines.is_empty()
    }

    /// Copies this geometry into its own allocations, so a node that reuses a content-addressed
    /// derivation still owns the mesh a copies-mode array or an independent board expects
    /// ([`EvaluationCache`] shares the derivation, never the mutable identity of a copy).
    fn detached(&self) -> Self {
        Self {
            body: self.body.as_deref().map(|mesh| Arc::new(mesh.clone())),
            body_bounds: self.body_bounds,
            body_edges: self.body_edges.clone(),
            body_all_edges: self.body_all_edges.clone(),
            bands: self.bands.iter().map(|mesh| Arc::new(mesh.as_ref().clone())).collect(),
            band_bounds: self.band_bounds.clone(),
            band_edges: self.band_edges.clone(),
            band_all_edges: self.band_all_edges.clone(),
            band_materials: self.band_materials.clone(),
            polylines: self.polylines.iter().map(|points| Arc::from(points.as_ref().to_vec())).collect(),
        }
    }
}

/// The inputs a panel mesh was derived from.
///
/// The document keeps features, not geometry, so the cache records every feature the mesh depends
/// on and compares it on the next pass. The catalogue reaches the mesh through the resolved
/// thickness and the resolved band profiles, which are recorded by asking the same closure the
/// evaluation used, so a material swap rebuilds the panels that use it.
#[derive(Clone, Debug, PartialEq)]
struct PanelInputs {
    outline: PanelOutline,
    nominal_size: PanelNominalSize,
    trims: PanelTrims,
    machining: Vec<Machining>,
    edge_banding: Vec<EdgeBanding>,
    corner_banding: Vec<CornerBanding>,
    ring_banding: Vec<RingBanding>,
    band_order: Vec<SegmentSource>,
    bevels: Vec<EdgeBevel>,
    edge_profiles: Vec<EdgeProfile>,
    bend: Option<BentForm>,
    thickness: units::Length,
    profiles: Vec<(BandingSpec, EdgeBandProfile)>,
    cutters: Vec<(ItemId, Option<Length>)>,
}

impl PanelInputs {
    /// Captures the derivation inputs of a panel, resolving every band profile and every milling's
    /// cutter radius through the same closures the evaluation uses.
    fn capture(
        panel: &Panel,
        geometry: &PanelGeometry,
        bend: Option<BentForm>,
        profile: &dyn Fn(&BandingSpec) -> EdgeBandProfile,
        cutter: &dyn Fn(ItemId) -> Option<Length>,
    ) -> Self {
        let profiles = panel
            .edge_banding()
            .iter()
            .map(|band| band.spec())
            .chain(panel.corner_banding().iter().map(|band| band.spec()))
            .chain(panel.ring_banding().iter().map(|band| band.spec()))
            .map(|spec| (spec, profile(&spec)))
            .collect();
        // A milling names its cutter and the radius the part is trimmed by comes from the catalogue,
        // so a park whose bit changed its diameter rebuilds the panel without the panel changing.
        let mut cutters: Vec<(ItemId, Option<Length>)> = Vec::new();
        for milling in panel.machining().iter().filter_map(|record| record.milling()) {
            if !cutters.iter().any(|(cutter, _)| *cutter == milling.cutter()) {
                cutters.push((milling.cutter(), cutter(milling.cutter())));
            }
        }
        Self {
            outline: panel.outline().clone(),
            nominal_size: panel.nominal_size(),
            trims: panel.trims(),
            machining: panel.machining().to_vec(),
            edge_banding: panel.edge_banding().to_vec(),
            corner_banding: panel.corner_banding().to_vec(),
            ring_banding: panel.ring_banding().to_vec(),
            band_order: panel.band_order().to_vec(),
            bevels: panel.bevels().to_vec(),
            edge_profiles: panel.edge_profiles().to_vec(),
            bend,
            thickness: geometry.thickness(),
            profiles,
            cutters,
        }
    }

    /// Whether the panel still derives the same mesh as this capture.
    fn matches(
        &self,
        panel: &Panel,
        geometry: &PanelGeometry,
        bend: Option<BentForm>,
        profile: &dyn Fn(&BandingSpec) -> EdgeBandProfile,
        cutter: &dyn Fn(ItemId) -> Option<Length>,
    ) -> bool {
        self.outline == *panel.outline()
            && self.nominal_size == panel.nominal_size()
            && self.trims == panel.trims()
            && self.machining.as_slice() == panel.machining()
            && self.edge_banding.as_slice() == panel.edge_banding()
            && self.corner_banding.as_slice() == panel.corner_banding()
            && self.ring_banding.as_slice() == panel.ring_banding()
            && self.band_order.as_slice() == panel.band_order()
            && self.bevels.as_slice() == panel.bevels()
            && self.edge_profiles.as_slice() == panel.edge_profiles()
            && self.bend == bend
            && self.thickness == geometry.thickness()
            && self.profiles.iter().all(|(spec, known)| profile(spec) == *known)
            && self.cutters.iter().all(|(wanted, radius)| cutter(*wanted) == *radius)
    }

    /// The content digest of these inputs, computed from their canonical serialized form.
    ///
    /// A panel whose features describe the same body has the same digest whatever node carries it,
    /// so one cached mesh answers every equal board. Serialization failure falls back to a shared
    /// constant digest: the content cache verifies the full key either way, so a fallback only
    /// prices every such board into one bucket rather than returning a wrong body.
    fn content_digest(&self) -> ContentDigest {
        #[derive(Serialize)]
        struct Content<'a> {
            outline: &'a PanelOutline,
            nominal_size: PanelNominalSize,
            trims: PanelTrims,
            machining: &'a [Machining],
            edge_banding: &'a [EdgeBanding],
            corner_banding: &'a [CornerBanding],
            ring_banding: &'a [RingBanding],
            band_order: &'a [SegmentSource],
            bevels: &'a [EdgeBevel],
            edge_profiles: &'a [EdgeProfile],
            bend: Option<BentForm>,
            thickness: Length,
            profiles: Vec<(ItemId, bool, Length, Length, [Length; 2])>,
            cutters: &'a [(ItemId, Option<Length>)],
        }
        let content = Content {
            outline: &self.outline,
            nominal_size: self.nominal_size,
            trims: self.trims,
            machining: &self.machining,
            edge_banding: &self.edge_banding,
            corner_banding: &self.corner_banding,
            ring_banding: &self.ring_banding,
            band_order: &self.band_order,
            bevels: &self.bevels,
            edge_profiles: &self.edge_profiles,
            bend: self.bend,
            thickness: self.thickness,
            profiles: self
                .profiles
                .iter()
                .map(|(spec, profile)| {
                    (
                        spec.material(),
                        spec.included_in_size(),
                        spec.last_known_thickness(),
                        spec.last_known_width(),
                        [profile.thickness(), profile.width()],
                    )
                })
                .collect(),
            cutters: &self.cutters,
        };
        match serde_json::to_vec(&content) {
            Ok(bytes) => ContentDigest::of_bytes(&bytes),
            Err(_) => ContentDigest::of_bytes(b"panel-inputs"),
        }
    }
}

/// The document payload a derived mesh came from.
///
/// A panel's inputs are boxed: they carry every feature the derivation reads and are several times
/// the size of the next payload, and one store per rebuilt panel does not care about the allocation.
#[derive(Clone, Debug, PartialEq)]
enum Payload {
    Panel(Box<PanelInputs>),
    Mesh(model::MeshAsset),
    Constructive(Constructive),
    Primitive(Primitive),
    Profile(ProfileMember),
    Path(Path),
    Contours(model::Contours),
}

impl Payload {
    /// The payload of one object geometry, cloned for the cache key.
    fn of_geometry(geometry: &model::Geometry) -> Self {
        match geometry {
            model::Geometry::Mesh(mesh) => Self::Mesh(mesh.clone()),
            model::Geometry::Constructive(constructive) => Self::Constructive(constructive.clone()),
            model::Geometry::Primitive(primitive) => Self::Primitive(primitive.clone()),
            model::Geometry::Profile(member) => Self::Profile(member.clone()),
            model::Geometry::Path(path) => Self::Path(path.clone()),
            model::Geometry::Contours(contours) => Self::Contours(contours.clone()),
        }
    }

    /// The content digest of this payload, stable for equal content.
    ///
    /// A baked mesh is addressed by its own SHA-256 asset name, so a huge imported mesh is not
    /// serialized again; every other kind is serialized canonically and hashed. A serialization
    /// failure falls back to a kind-specific digest and the cache verifies the equality of the
    /// stored payload, so it can never return another body's geometry.
    fn content_digest(&self) -> ContentDigest {
        let mut hasher = ContentHasher::new();
        match self {
            Self::Panel(inputs) => return inputs.content_digest(),
            Self::Mesh(asset) => {
                hasher.write_byte(1);
                hasher.write(asset.hash().as_bytes());
            }
            Self::Constructive(body) => hasher.write(&serialized_bytes(2, body)),
            Self::Primitive(body) => hasher.write(&serialized_bytes(3, body)),
            Self::Profile(body) => hasher.write(&serialized_bytes(4, body)),
            Self::Path(path) => hasher.write(&serialized_bytes(5, path)),
            Self::Contours(contours) => hasher.write(&serialized_bytes(6, contours)),
        }
        hasher.finish()
    }
}

/// One payload's tag and canonical serialized bytes; a failed serialization keeps only the tag.
fn serialized_bytes<T: Serialize>(tag: u8, value: &T) -> Vec<u8> {
    let mut bytes = vec![tag];
    if let Ok(payload) = serde_json::to_vec(value) {
        bytes.extend_from_slice(&payload);
    }
    bytes
}

/// Evaluates one object payload into its cached geometry.
fn evaluate_payload(
    payload: &Payload,
    kernel: &mut dyn SolidKernel,
    options: &TessOptions,
) -> Result<NodeGeometry, MeshError> {
    match payload {
        Payload::Mesh(asset) => {
            let data = object_mesh(asset.as_mesh())?;
            Ok(solid_geometry(data))
        }
        Payload::Constructive(constructive) => {
            let data = constructive_mesh_with(constructive, kernel, options)?;
            Ok(solid_geometry(data))
        }
        Payload::Primitive(primitive) => {
            let data = primitive_mesh_with(primitive, kernel, options)?;
            Ok(solid_geometry(data))
        }
        Payload::Profile(member) => {
            let data = profile_member_mesh(member)?;
            Ok(solid_geometry(data))
        }
        Payload::Path(path) => {
            Ok(NodeGeometry { polylines: vec![Arc::from(path_points(path)?)], ..NodeGeometry::default() })
        }
        Payload::Contours(contours) => {
            let mut polylines = Vec::with_capacity(contours.paths().len());
            for path in contours.paths() {
                polylines.push(Arc::from(path_points(path)?));
            }
            Ok(NodeGeometry { polylines, ..NodeGeometry::default() })
        }
        Payload::Panel(_) => Err(MeshError::Invalid("a panel is evaluated by the panel path, not as an object".into())),
    }
}

/// Evaluates a batch of independent geometry payloads in parallel and keeps their input order.
///
/// Each worker owns a kernel from `make_kernel`, so no two bodies share one kernel's state while
/// they build. An error stays at its own index and never stops the rest of the batch; every
/// worker clears its kernel after each item, so no body outlives the call. The result is
/// deterministic: the indices are the input's own order, not the completion order.
pub fn evaluate_geometry_batch<K, F>(
    geometries: &[model::Geometry],
    make_kernel: F,
) -> Vec<Result<NodeGeometry, MeshError>>
where
    K: SolidKernel + Send,
    F: Fn() -> K + Send + Sync,
{
    use rayon::prelude::*;

    geometries
        .par_iter()
        .map_init(make_kernel, |kernel, geometry| {
            let payload = Payload::of_geometry(geometry);
            let options = TessOptions::default();
            let result = evaluate_payload(&payload, kernel, &options);
            kernel.clear();
            result
        })
        .collect()
}

/// Evaluates a constructive body into flat-shaded render triangles.
///
/// A history with one extrusion is answered analytically and exactly, without touching the kernel;
/// a history with a boolean step is compiled to a plan and built by the kernel, then tessellated by
/// the same call the panel path uses.
fn constructive_mesh_with(
    body: &Constructive,
    kernel: &mut dyn SolidKernel,
    options: &TessOptions,
) -> Result<MeshData, MeshError> {
    if body.features().len() == 1 && body.holes().is_empty() {
        return object_mesh(&build_constructive_mesh(body)?);
    }
    let handle = param::evaluate_constructive_body(kernel, body)?;
    // The body is released even when tessellation refuses it: a node that cannot be built must not
    // leave a solid behind in the kernel for the rest of the session (W1).
    let data = tessellate_panel(&*kernel, handle, options);
    kernel.clear();
    data
}

/// A panel's own body surface for the contact port, in panel-local millimetres (H4, ADR 0365).
///
/// The shape is the body the panel's machining plan builds — its outline, its through and blind
/// cutouts and its bevels — tessellated by the kernel the caller owns. The kernel is cleared before
/// this returns, so no solid outlives the answer. `None` is the world-box reading.
pub fn panel_shape(panel: &Panel, kernel: &mut dyn SolidKernel) -> Option<geom::Shape> {
    panel_shape_with(panel, kernel, param::NO_CUTTERS)
}

/// A panel's own body surface with the catalogue's cutter radii for its milling records (U249).
///
/// The same build as [`panel_shape`], and the caller hands a resolver that answers each cutter's
/// radius so a milling pass cuts the band it would cut on the machine.
pub fn panel_shape_with(
    panel: &Panel,
    kernel: &mut dyn SolidKernel,
    cutters: &dyn Fn(ItemId) -> Option<Length>,
) -> Option<geom::Shape> {
    let geometry = panel.geometry_with_fallbacks().ok()?;
    let built = param::build_panel(kernel, panel, &geometry, cutters);
    let mut data = built.ok().and_then(|body| tessellate_panel(&*kernel, body, &TessOptions::default()).ok());
    kernel.clear();
    if let Some(bend) = panel.bend() {
        let data = data.as_mut()?;
        let developed = bend.developed_length().ok()?;
        param::deform_bent_mesh(data, bend, developed, geometry.thickness()).ok()?;
    }
    shape_from_mesh(&data?)
}

/// A constructive body's own surface for the contact port, in its local millimetres (H4, ADR 0365).
///
/// A single extrusion without a hole is answered analytically, exactly as the viewport builds it; a
/// history with a boolean step or a hole is built by the kernel and tessellated. The kernel is
/// cleared before this returns. `None` is the world-box reading.
pub fn constructive_shape(constructive: &Constructive, kernel: &mut dyn SolidKernel) -> Option<geom::Shape> {
    if constructive.features().len() == 1 && constructive.holes().is_empty() {
        let data = constructive_mesh(constructive).ok()?;
        return shape_from_mesh(&data);
    }
    let built = param::evaluate_constructive_body(kernel, constructive);
    let data = built.ok().and_then(|body| tessellate_panel(&*kernel, body, &TessOptions::default()).ok());
    kernel.clear();
    shape_from_mesh(&data?)
}

/// A tessellated body as the contact port's closed triangle surface.
///
/// The render mesh stores single-precision positions in millimetres; a workshop coordinate stays
/// well inside the micrometre the document stores, so the surface is the body the kernel built.
fn shape_from_mesh(data: &MeshData) -> Option<geom::Shape> {
    if data.positions.is_empty() || data.indices.len() < 3 {
        return None;
    }
    let vertices: Vec<DVec3> = data
        .positions
        .iter()
        .map(|point| DVec3::new(f64::from(point[0]), f64::from(point[1]), f64::from(point[2])))
        .collect();
    let mut triangles: Vec<[u32; 3]> = Vec::with_capacity(data.indices.len() / 3);
    for [a, b, c] in data.indices.as_chunks::<3>().0 {
        triangles.push([*a, *b, *c]);
    }
    geom::Shape::mesh(vertices, triangles).ok()
}

/// One panel to evaluate: the node, its resolved geometry and the inputs its derivation reads.
///
/// A panel's mesh needs its own features and the catalogue's band profiles; its holes need the
/// panel's world placement and the drilling objects that reach it. The request carries all four, so
/// a caller states what a panel depends on once and the cache decides what to rebuild.
pub struct PanelEval<'a> {
    panel: &'a Panel,
    geometry: &'a PanelGeometry,
    placement: Placement,
    drillings: &'a [Drilling],
    profile: &'a dyn Fn(&BandingSpec) -> EdgeBandProfile,
    cutter: &'a dyn Fn(ItemId) -> Option<Length>,
    bend: Option<BentForm>,
}

impl<'a> PanelEval<'a> {
    /// Builds one request from a resolved panel.
    ///
    /// `profile` resolves a band's cross-section and `cutter` resolves a milling's cutter radius;
    /// both come from the session catalogue, because the mesh never reads one.
    pub const fn new(
        panel: &'a Panel,
        geometry: &'a PanelGeometry,
        placement: Placement,
        drillings: &'a [Drilling],
        profile: &'a dyn Fn(&BandingSpec) -> EdgeBandProfile,
        cutter: &'a dyn Fn(ItemId) -> Option<Length>,
    ) -> Self {
        Self { panel, geometry, placement, drillings, profile, cutter, bend: panel.bend() }
    }

    /// Replaces the bend form this request evaluates, for a test or a caller that previews one.
    pub const fn with_bend(mut self, bend: Option<BentForm>) -> Self {
        self.bend = bend;
        self
    }
}

/// The inputs a panel's holes were derived from.
///
/// A hole depends on the material the panel has, on where the panel sits in the world and on the
/// drilling objects that reach it — not on its banding. The catalogue reaches the holes through the
/// resolved drilling objects themselves, so a directory revision that moves a hinge's part document
/// re-derives the holes of the panels that hinge reaches and no others.
#[derive(Clone, Debug, PartialEq)]
struct HoleInputs {
    outline: PanelOutline,
    nominal_size: PanelNominalSize,
    trims: PanelTrims,
    machining: Vec<Machining>,
    bevels: Vec<EdgeBevel>,
    edge_profiles: Vec<EdgeProfile>,
    thickness: units::Length,
    placement: Placement,
    drillings: Vec<Drilling>,
}

impl HoleInputs {
    /// Captures the derivation inputs of one panel, which a miss stores beside the holes.
    fn capture(request: &PanelEval<'_>) -> Self {
        Self {
            outline: request.panel.outline().clone(),
            nominal_size: request.panel.nominal_size(),
            trims: request.panel.trims(),
            machining: request.panel.machining().to_vec(),
            bevels: request.panel.bevels().to_vec(),
            edge_profiles: request.panel.edge_profiles().to_vec(),
            thickness: request.geometry.thickness(),
            placement: request.placement,
            drillings: request.drillings.to_vec(),
        }
    }

    /// Whether the panel still receives the same holes as this capture.
    ///
    /// It compares without copying, so a frame that derives nothing allocates nothing.
    fn matches(&self, request: &PanelEval<'_>) -> bool {
        self.outline == *request.panel.outline()
            && self.nominal_size == request.panel.nominal_size()
            && self.trims == request.panel.trims()
            && self.machining.as_slice() == request.panel.machining()
            && self.bevels.as_slice() == request.panel.bevels()
            && self.edge_profiles.as_slice() == request.panel.edge_profiles()
            && self.thickness == request.geometry.thickness()
            && self.placement.same_transform(request.placement)
            && self.drillings.as_slice() == request.drillings
    }
}

/// Which document a cached node belongs to.
///
/// The scene's own nodes are keyed by their id; a part document's nodes are keyed by the record that
/// brings them and their own id, because two part documents may use the same numbers and one record
/// is one mesh however many instances place it (ADR 0149). A catalogue record is the owner and not
/// the instance, so two doors with the same hinge share the evaluation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CacheOwner {
    /// The document the frame is drawing.
    #[default]
    Scene,
    /// A catalogue record's part document.
    Part(ItemId),
}

/// One node on its way into the cache: what it was derived from and what came out.
struct Derived {
    payload: Payload,
    geometry: NodeGeometry,
    holes: DerivedHoles,
    hole_inputs: Option<HoleInputs>,
}

/// One cached node: the payload it was derived from, the mesh, the holes and the pass that last saw it.
#[derive(Clone, Debug)]
struct Entry {
    revision: Revision,
    payload: Payload,
    digest: Option<ContentDigest>,
    geometry: NodeGeometry,
    holes: DerivedHoles,
    hole_inputs: Option<HoleInputs>,
    holes_revision: Revision,
    pass: u64,
}

/// A revision-tagged cache of evaluated node geometry.
///
/// The cache is a pure derivation store: it never mutates the document and never owns a kernel
/// body. Each entry remembers the revision that built it and the inputs it was built from, so a
/// rebuild walks the tree once, reuses every node whose inputs are unchanged, and drops the entries
/// of nodes that no longer exist.
///
/// A caller brackets a walk with [`EvaluationCache::start`] and [`EvaluationCache::finish`]; the
/// second call prunes every entry the walk did not visit, which is how a deleted node releases its
/// mesh.
#[derive(Debug, Default)]
pub struct EvaluationCache {
    nodes: HashMap<(CacheOwner, Id), Entry>,
    /// Derived geometry keyed by the content of the payload, so two equal boards or bodies share
    /// one derivation however many nodes carry them.
    content: ContentCache<Payload, NodeGeometry>,
    pass: u64,
}

impl EvaluationCache {
    /// An empty cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts one evaluation pass and marks every existing entry unseen.
    pub fn start(&mut self) {
        self.pass = match self.pass.checked_add(1) {
            Some(next) => next,
            None => {
                self.nodes.clear();
                self.content.clear();
                1
            }
        };
    }

    /// Ends the pass, dropping every node the walk did not visit.
    pub fn finish(&mut self) {
        let pass = self.pass;
        self.nodes.retain(|_, entry| entry.pass == pass);
        let live: HashSet<ContentDigest> = self.nodes.values().filter_map(|entry| entry.digest).collect();
        self.content.retain(|digest| live.contains(&digest));
    }

    /// Drops every entry, for a new session or a failed evaluation that invalidated the kernel.
    pub fn clear(&mut self) {
        self.nodes.clear();
        self.content.clear();
    }

    /// Number of cached nodes.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Whether no node is cached.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// The revision that produced the cached mesh of one node.
    ///
    /// A node whose inputs did not change keeps the earlier revision, which is what "a rebuild
    /// touches only changed nodes" means in observable terms.
    pub fn built_at(&self, id: Id) -> Option<Revision> {
        self.nodes.get(&(CacheOwner::Scene, id)).map(|entry| entry.revision)
    }

    /// The cached geometry of one node, without evaluating it.
    pub fn cached(&self, id: Id) -> Option<&NodeGeometry> {
        self.nodes.get(&(CacheOwner::Scene, id)).map(|entry| &entry.geometry)
    }

    /// The holes one panel received in its last evaluation.
    ///
    /// A node that is not a panel answers an empty set. The value is read by the panel card, the
    /// report, the drawing and the CNC program — one list, so they cannot disagree (ADR 0150).
    pub fn holes(&self, id: Id) -> Option<&DerivedHoles> {
        self.nodes.get(&(CacheOwner::Scene, id)).map(|entry| &entry.holes)
    }

    /// The revision that last derived one panel's holes.
    ///
    /// A panel whose mesh was reused but whose holes were re-derived — a hinge that moved — keeps
    /// its old mesh revision and reports this one. A frame that derives nothing advances neither.
    pub fn holes_built_at(&self, id: Id) -> Option<Revision> {
        self.nodes.get(&(CacheOwner::Scene, id)).map(|entry| entry.holes_revision)
    }

    /// Evaluates one panel, reusing the cached mesh and holes when their inputs are unchanged.
    ///
    /// The holes are derived first, because they are cheap and independent of the mesh: a hinge that
    /// moved re-derives them and leaves the body alone. The profile closure resolves band dimensions
    /// from the session catalogue; it is called again only to compare banding with the cached
    /// inputs. The kernel is touched only on a mesh miss, and every body it builds is released
    /// before the call returns.
    pub fn panel(
        &mut self,
        revision: Revision,
        request: &PanelEval<'_>,
        kernel: &mut dyn SolidKernel,
        options: &TessOptions,
    ) -> Result<NodeGeometry, MeshError> {
        self.panel_of(CacheOwner::Scene, revision, request, kernel, options)
    }

    /// Evaluates one panel of `owner` — the scene, or the part document of a catalogue record.
    ///
    /// A part document's panel is cached under its record, not the id alone: two part documents may
    /// name the same node number, and one hinge's boards are one evaluation however many doors place
    /// them (ADR 0149, O13).
    pub fn panel_of(
        &mut self,
        owner: CacheOwner,
        revision: Revision,
        request: &PanelEval<'_>,
        kernel: &mut dyn SolidKernel,
        options: &TessOptions,
    ) -> Result<NodeGeometry, MeshError> {
        let panel = request.panel;
        let geometry = request.geometry;
        let id = (owner, panel.id());
        let pass = self.pass;

        // The holes are a second derivation with a second key, so a moved hinge costs a clip and no
        // tessellation. `None` means the stored holes are still the right ones and nothing is built.
        let holes = match self.nodes.get(&id) {
            Some(entry) if entry.hole_inputs.as_ref().is_some_and(|inputs| inputs.matches(request)) => None,
            _ => Some(derive_holes(panel, geometry, request.placement, request.drillings)?),
        };

        if let Some(entry) = self.nodes.get_mut(&id)
            && let Payload::Panel(inputs) = &entry.payload
            && inputs.matches(panel, geometry, request.bend, request.profile, request.cutter)
        {
            entry.pass = pass;
            if let Some(holes) = holes {
                entry.holes = holes;
                entry.hole_inputs = Some(HoleInputs::capture(request));
                entry.holes_revision = revision;
            }
            return Ok(entry.geometry.clone());
        }

        let holes = match holes {
            Some(holes) => holes,
            None => self.nodes.get(&id).map(|entry| entry.holes.clone()).unwrap_or_default(),
        };
        let inputs = PanelInputs::capture(panel, geometry, request.bend, request.profile, request.cutter);
        let payload = Payload::Panel(Box::new(inputs));
        let digest = payload.content_digest();
        if let Some(geometry) = self.content.get(digest, &payload) {
            let geometry = geometry.detached();
            self.store(
                id.0,
                id.1,
                revision,
                Some(digest),
                Derived { payload, geometry: geometry.clone(), holes, hole_inputs: Some(HoleInputs::capture(request)) },
            );
            return Ok(geometry);
        }
        let parts = build_panel_parts_with(kernel, panel, geometry, request.profile, request.cutter)?;
        let mut body = tessellate_panel(&*kernel, parts.body(), options)?;
        if let Some(bend) = request.bend {
            let developed = bend.developed_length().map_err(ParamError::from)?;
            deform_bent_mesh(&mut body, bend, developed, geometry.thickness())?;
        }
        let body_bounds = body.local_bounds();
        let body_edges: Arc<[u32]> = mesh_edges(&body).into();
        let body_all_edges: Arc<[u32]> = mesh_all_edges(&body).into();
        let mut bands = Vec::with_capacity(parts.bands().len());
        let mut band_bounds = Vec::with_capacity(parts.bands().len());
        let mut band_edges = Vec::with_capacity(parts.bands().len());
        let mut band_all_edges = Vec::with_capacity(parts.bands().len());
        let mut band_materials = Vec::with_capacity(parts.bands().len());
        for part in parts.bands() {
            let mut mesh = tessellate_panel(&*kernel, part.body(), options)?;
            if let Some(bend) = request.bend {
                let developed = bend.developed_length().map_err(ParamError::from)?;
                deform_bent_mesh(&mut mesh, bend, developed, geometry.thickness())?;
            }
            band_edges.push(Arc::from(mesh_edges(&mesh)));
            band_all_edges.push(Arc::from(mesh_all_edges(&mesh)));
            if let Some(bounds) = mesh.local_bounds() {
                band_bounds.push(Some(bounds));
            } else {
                band_bounds.push(None);
            }
            let material = match part.source() {
                BandSource::Edge(edge) => {
                    panel.edge_banding().iter().find(|band| band.edge() == edge).map(EdgeBanding::material)
                }
                BandSource::Corner(corner) => panel.corner_banding_at(corner).map(|band| band.material()),
                BandSource::Ring(segment) => panel.ring_banding_at(segment).map(|band| band.material()),
            };
            band_materials.push(material);
            bands.push(Arc::new(mesh));
        }
        kernel.clear();
        let geometry = NodeGeometry {
            body: Some(Arc::new(body)),
            body_bounds,
            body_edges: Some(body_edges),
            body_all_edges: Some(body_all_edges),
            bands,
            band_bounds,
            band_edges,
            band_all_edges,
            band_materials,
            polylines: Vec::new(),
        };
        self.store(
            id.0,
            id.1,
            revision,
            Some(digest),
            Derived { payload, geometry: geometry.clone(), holes, hole_inputs: Some(HoleInputs::capture(request)) },
        );
        Ok(geometry)
    }

    /// Evaluates one geometry object, reusing the cached mesh when its payload is unchanged.
    ///
    /// A baked mesh is triangulated, a constructive payload is evaluated through the same function
    /// `object.collapse` bakes, a primitive is built from its parameters by the same function the
    /// viewport draws and the collapse bakes, and a path becomes a line chain. A constructive body
    /// that names a boolean step leaves the analytic path and is built by the kernel.
    pub fn object(
        &mut self,
        revision: Revision,
        object: &Object,
        kernel: &mut dyn SolidKernel,
        options: &TessOptions,
    ) -> Result<NodeGeometry, MeshError> {
        self.object_in(CacheOwner::Scene, revision, object, kernel, options)
    }

    /// Evaluates one object of `owner`, reusing its cached mesh while its payload is unchanged.
    pub fn object_in(
        &mut self,
        owner: CacheOwner,
        revision: Revision,
        object: &Object,
        kernel: &mut dyn SolidKernel,
        options: &TessOptions,
    ) -> Result<NodeGeometry, MeshError> {
        self.object_with_in(owner, revision, object.id(), object.geometry(), kernel, options)
    }

    /// Evaluates one object's geometry, which the caller may have substituted.
    ///
    /// A previewing operation draws a node the document does not hold yet — the body at the height
    /// the pull shows — so the evaluator takes the geometry it is handed rather than reading it off
    /// the node. The entry is keyed by the node id and compared with the payload it was built from,
    /// so a preview and the document cannot both be cached under one id: whichever is evaluated
    /// next re-derives the node once.
    ///
    /// A boolean step carries the shape it cuts with, so an object's payload is everything its mesh
    /// depends on: no second node can change the result (ADR 0197).
    pub fn object_with(
        &mut self,
        revision: Revision,
        id: Id,
        geometry: &model::Geometry,
        kernel: &mut dyn SolidKernel,
        options: &TessOptions,
    ) -> Result<NodeGeometry, MeshError> {
        self.object_with_in(CacheOwner::Scene, revision, id, geometry, kernel, options)
    }

    /// Evaluates one object's geometry of `owner`, which the caller may have substituted.
    pub fn object_with_in(
        &mut self,
        owner: CacheOwner,
        revision: Revision,
        id: Id,
        geometry: &model::Geometry,
        kernel: &mut dyn SolidKernel,
        options: &TessOptions,
    ) -> Result<NodeGeometry, MeshError> {
        let id = (owner, id);
        let pass = self.pass;
        if let Some(entry) = self.nodes.get_mut(&id) {
            let unchanged = match (&entry.payload, geometry) {
                (Payload::Mesh(cached), model::Geometry::Mesh(current)) => cached == current,
                (Payload::Constructive(cached), model::Geometry::Constructive(current)) => cached == current,
                (Payload::Primitive(cached), model::Geometry::Primitive(current)) => cached == current,
                (Payload::Profile(cached), model::Geometry::Profile(current)) => cached == current,
                (Payload::Path(cached), model::Geometry::Path(current)) => cached == current,
                (Payload::Contours(cached), model::Geometry::Contours(current)) => cached == current,
                _ => false,
            };
            if unchanged {
                entry.pass = pass;
                return Ok(entry.geometry.clone());
            }
        }

        let payload = Payload::of_geometry(geometry);
        let digest = payload.content_digest();
        if let Some(evaluated) = self.content.get(digest, &payload) {
            let evaluated = evaluated.detached();
            self.store(
                id.0,
                id.1,
                revision,
                Some(digest),
                Derived { payload, geometry: evaluated.clone(), holes: DerivedHoles::default(), hole_inputs: None },
            );
            return Ok(evaluated);
        }
        let evaluated = evaluate_payload(&payload, kernel, options)?;
        self.store(
            id.0,
            id.1,
            revision,
            Some(digest),
            Derived { payload, geometry: evaluated.clone(), holes: DerivedHoles::default(), hole_inputs: None },
        );
        Ok(evaluated)
    }

    /// Stores one freshly derived node, tagged with the current pass.
    ///
    /// The content cache also receives the derived geometry under the payload's content digest,
    /// so a second node with the same parameters reuses this derivation instead of rebuilding it.
    fn store(
        &mut self,
        owner: CacheOwner,
        id: Id,
        revision: Revision,
        digest: Option<ContentDigest>,
        derived: Derived,
    ) {
        if let Some(digest) = digest {
            self.content.insert(digest, derived.payload.clone(), derived.geometry.clone());
        }
        self.nodes.insert(
            (owner, id),
            Entry {
                revision,
                payload: derived.payload,
                digest,
                geometry: derived.geometry,
                holes: derived.holes,
                hole_inputs: derived.hole_inputs,
                holes_revision: revision,
                pass: self.pass,
            },
        );
    }
}

/// The derived geometry of one solid: the render mesh, its local box and its feature and full edge
/// lists.
fn solid_geometry(data: MeshData) -> NodeGeometry {
    let bounds = data.local_bounds();
    let edges: Arc<[u32]> = mesh_edges(&data).into();
    let all_edges: Arc<[u32]> = mesh_all_edges(&data).into();
    NodeGeometry {
        body: Some(Arc::new(data)),
        body_bounds: bounds,
        body_edges: Some(edges),
        body_all_edges: Some(all_edges),
        ..NodeGeometry::default()
    }
}

/// The face's vertices in local millimetres, in face order.
fn face_points(mesh: &Mesh, face: &[u32]) -> Result<Vec<DVec3>, MeshError> {
    let mut points = Vec::with_capacity(face.len());
    for index in face {
        points.push(face_point(mesh, *index)?);
    }
    Ok(points)
}

/// One vertex of a face in local millimetres, refused when the face names no such vertex.
fn face_point(mesh: &Mesh, index: u32) -> Result<DVec3, MeshError> {
    let Some(position) = mesh.positions().get(index as usize) else {
        return Err(MeshError::Invalid(format!("face refers to missing vertex {index}")));
    };
    let point = DVec3::new(
        position[0].micrometres() as f64 / 1000.0,
        position[1].micrometres() as f64 / 1000.0,
        position[2].micrometres() as f64 / 1000.0,
    );
    if !point.is_finite() {
        return Err(MeshError::Invalid("a vertex is not finite".into()));
    }
    Ok(point)
}

/// The fan fallback: triangles from the first vertex, valid only while the face is convex.
fn fan_triangles(len: usize) -> Vec<[u32; 3]> {
    let mut triangles = Vec::with_capacity(len.saturating_sub(2));
    for index in 1..len.saturating_sub(1) {
        let (Ok(current), Ok(next)) = (u32::try_from(index), u32::try_from(index + 1)) else {
            break;
        };
        triangles.push([0, current, next]);
    }
    triangles
}

/// Newell's normal of a polygon, or `None` when it is degenerate.
fn face_normal(points: &[DVec3]) -> Option<DVec3> {
    let mut normal = DVec3::ZERO;
    for (index, current) in points.iter().enumerate() {
        let next = points.get((index + 1) % points.len())?;
        normal.x += (current.y - next.y) * (current.z + next.z);
        normal.y += (current.z - next.z) * (current.x + next.x);
        normal.z += (current.x - next.x) * (current.y + next.y);
    }
    let length = normal.length();
    (length.is_finite() && length > f64::EPSILON).then(|| normal / length)
}

fn validate_mesh(mesh: &MeshData) -> Result<(), MeshError> {
    if mesh.positions.is_empty() {
        return Err(MeshError::Invalid("the mesh has no vertices".into()));
    }
    if mesh.indices.is_empty() {
        return Err(MeshError::Invalid("the mesh has no triangles".into()));
    }
    if !mesh.indices.len().is_multiple_of(3) {
        return Err(MeshError::Invalid("the index buffer is not a whole number of triangles".into()));
    }
    if !mesh.normals.is_empty() && mesh.normals.len() != mesh.positions.len() {
        return Err(MeshError::Invalid("the normal buffer does not match the vertex buffer".into()));
    }
    if mesh.positions.iter().flatten().any(|value| !value.is_finite()) {
        return Err(MeshError::Invalid("the mesh has a non-finite vertex position".into()));
    }
    if mesh.normals.iter().flatten().any(|value| !value.is_finite()) {
        return Err(MeshError::Invalid("the mesh has a non-finite normal".into()));
    }

    let vertex_count = u32::try_from(mesh.positions.len())
        .map_err(|_| MeshError::Invalid("the mesh has more vertices than an index can address".into()))?;
    if mesh.indices.iter().any(|index| *index >= vertex_count) {
        return Err(MeshError::Invalid("the mesh has an index outside the vertex buffer".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    /// Evaluates one object through the cache, with a kernel of its own.
    fn evaluated(cache: &mut EvaluationCache, revision: Revision, object: &Object) -> Result<NodeGeometry, MeshError> {
        let mut kernel = TruckKernel::new();
        cache.object(revision, object, &mut kernel, &TessOptions::default())
    }

    use kernel::{BooleanOp, Measure, Profile};
    use kernel_truck::TruckKernel;
    use model::{Contour, EdgeBevel, EdgeId, EdgeRef, Id, Panel, PanelNominalSize, Placement, RectEdge};
    use param::build_panel;
    use testkit::millimetres;
    use units::{Degrees, Length};

    use super::*;

    struct StaticKernel {
        mesh: Option<MeshData>,
    }

    impl SolidKernel for StaticKernel {
        fn extrude(&mut self, _profile: &Profile, _frame: &geom::Frame, _height: f64) -> kernel::Result<BodyId> {
            Err(KernelError::Unsupported("static kernel does not implement extrusion"))
        }

        fn boolean(&mut self, _op: BooleanOp, _target: BodyId, _tool: BodyId) -> kernel::Result<BodyId> {
            Err(KernelError::Unsupported("static kernel does not implement booleans"))
        }

        fn sweep(&mut self, _profile: &Profile, _sweep: &kernel::Sweep) -> kernel::Result<BodyId> {
            Err(KernelError::Unsupported("static kernel does not build swept bodies"))
        }

        fn loft(&mut self, _loft: &kernel::Loft) -> kernel::Result<BodyId> {
            Err(KernelError::Unsupported("static kernel does not build lofted bodies"))
        }

        fn mesh(&mut self, _body: &kernel::MeshBody) -> kernel::Result<BodyId> {
            Err(KernelError::Unsupported("static kernel does not build mesh bodies"))
        }
        fn bishop_frames(&self, _path: &[geom::DVec3], _closed: bool) -> kernel::Result<Vec<kernel::BishopFrame>> {
            Err(KernelError::Unsupported("static kernel does not propagate Bishop frames"))
        }

        fn sweep_surfaces(&self, _profile: &Profile, _sweep: &kernel::Sweep) -> kernel::Result<kernel::SweepSurfaces> {
            Err(KernelError::Unsupported("static kernel does not build sweep surfaces"))
        }

        fn resample_contour(
            &self,
            _contour: &kernel::LoftContour,
            _samples: usize,
        ) -> kernel::Result<Vec<geom::DVec3>> {
            Err(KernelError::Unsupported("static kernel does not resample contours"))
        }

        fn align_contour(
            &self,
            _reference: &[geom::DVec3],
            _contour: &mut [geom::DVec3],
            _closed: bool,
        ) -> kernel::Result<()> {
            Err(KernelError::Unsupported("static kernel does not align contours"))
        }

        fn loft_surfaces(
            &self,
            _sections: &[kernel::LoftContour],
            _options: &kernel::LoftOptions,
        ) -> kernel::Result<kernel::LoftSurfaces> {
            Err(KernelError::Unsupported("static kernel does not build loft surfaces"))
        }

        fn coons_surface(
            &self,
            _boundary: &kernel::CoonsBoundary,
            _continuity: kernel::LoftContinuity,
        ) -> kernel::Result<kernel::NurbsSurface> {
            Err(KernelError::Unsupported("static kernel does not build Coons surfaces"))
        }

        fn tessellate(&self, _body: BodyId, _options: &TessOptions) -> kernel::Result<MeshData> {
            self.mesh.clone().ok_or(KernelError::Unsupported("static kernel has no mesh"))
        }

        fn measure(&self, _body: BodyId) -> kernel::Result<Measure> {
            Err(KernelError::Unsupported("static kernel does not implement measurement"))
        }

        fn clear(&mut self) {
            self.mesh = None;
        }
    }

    fn triangle() -> MeshData {
        MeshData {
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            indices: vec![0, 1, 2],
        }
    }

    #[test]
    fn tessellate_panel_returns_a_valid_mesh() {
        let expected = triangle();
        let kernel = StaticKernel { mesh: Some(expected.clone()) };
        let mesh = tessellate_panel(&kernel, BodyId::from_raw(1), &TessOptions::default()).expect("valid mesh");
        assert_eq!(mesh, expected);
    }

    #[test]
    fn tessellate_panel_propagates_kernel_errors() {
        let kernel = StaticKernel { mesh: None };
        let error = tessellate_panel(&kernel, BodyId::from_raw(1), &TessOptions::default()).expect_err("kernel error");
        assert!(matches!(error, MeshError::Kernel(KernelError::Unsupported(_))));
    }

    #[test]
    fn invalid_meshes_are_rejected() {
        let mut mesh = triangle();
        mesh.positions.clear();
        assert!(matches!(validate_mesh(&mesh), Err(MeshError::Invalid(_))));

        let mut mesh = triangle();
        mesh.indices.clear();
        assert!(matches!(validate_mesh(&mesh), Err(MeshError::Invalid(_))));

        let mut mesh = triangle();
        mesh.indices.pop();
        assert!(matches!(validate_mesh(&mesh), Err(MeshError::Invalid(_))));

        let mut mesh = triangle();
        mesh.normals.pop();
        assert!(matches!(validate_mesh(&mesh), Err(MeshError::Invalid(_))));

        let mut mesh = triangle();
        mesh.positions[0][0] = f32::NAN;
        assert!(matches!(validate_mesh(&mesh), Err(MeshError::Invalid(_))));

        let mut mesh = triangle();
        mesh.indices[2] = 3;
        assert!(matches!(validate_mesh(&mesh), Err(MeshError::Invalid(_))));

        let mut mesh = triangle();
        mesh.normals.clear();
        assert!(validate_mesh(&mesh).is_ok());
    }

    #[test]
    fn object_mesh_triangulates_a_cube_into_twelve_flat_triangles() {
        let cube = testkit::cube_mesh(millimetres(100));
        let mesh = object_mesh(&cube).expect("render mesh");
        assert_eq!(mesh.triangle_count(), 12);
        assert_eq!(mesh.vertex_count(), 36, "flat shading duplicates vertices per face");
        for normal in &mesh.normals {
            let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
            assert!((length - 1.0).abs() < 1.0e-5, "normal was {normal:?}");
            let axes = normal.iter().filter(|value| value.abs() > 0.5).count();
            assert_eq!(axes, 1, "a cube normal points along one axis, was {normal:?}");
        }
        let half = 50.0f32;
        for position in &mesh.positions {
            assert_eq!(position[0].abs(), half);
            assert_eq!(position[1].abs(), half);
            assert_eq!(position[2].abs(), half);
        }
    }

    #[test]
    fn a_three_point_face_keeps_its_winding_and_its_face_normal() {
        // A K3 board arrives as thousands of three-point faces, and that case has its own way
        // through the conversion (K18): the face's three points in the order it states them, one
        // normal for the face, so a shortcut that picked another winding would turn the surface
        // inside out without changing its triangle count.
        let triangle = model::Mesh::new(
            vec![
                [millimetres(0), millimetres(0), millimetres(0)],
                [millimetres(10), millimetres(0), millimetres(0)],
                [millimetres(0), millimetres(10), millimetres(0)],
            ],
            vec![vec![1, 2, 0]],
        )
        .expect("a triangle");
        let mesh = object_mesh(&triangle).expect("render mesh");
        assert_eq!(mesh.triangle_count(), 1);
        assert_eq!(mesh.indices, [0, 1, 2], "the face's own order, not the mesh's");
        assert_eq!(mesh.positions, [[10.0, 0.0, 0.0], [0.0, 10.0, 0.0], [0.0, 0.0, 0.0]]);
        assert!(mesh.normals.iter().all(|normal| *normal == [0.0, 0.0, 1.0]), "{:?}", mesh.normals);
    }

    #[test]
    fn object_mesh_skips_degenerate_faces_without_failing() {
        let collinear = model::Mesh::new(
            vec![
                [millimetres(0), millimetres(0), millimetres(0)],
                [millimetres(10), millimetres(0), millimetres(0)],
                [millimetres(20), millimetres(0), millimetres(0)],
                [millimetres(0), millimetres(10), millimetres(0)],
            ],
            vec![vec![0, 1, 2], vec![0, 1, 3]],
        )
        .expect("the model accepts a geometrically degenerate face");
        let mesh = object_mesh(&collinear).expect("render mesh");
        assert_eq!(mesh.triangle_count(), 1, "only the triangle with area survives");
        assert!(mesh.positions.iter().flatten().all(|value| value.is_finite()));
    }

    #[test]
    fn object_mesh_with_only_degenerate_faces_is_empty() {
        let collinear = model::Mesh::new(
            vec![
                [millimetres(0), millimetres(0), millimetres(0)],
                [millimetres(10), millimetres(0), millimetres(0)],
                [millimetres(20), millimetres(0), millimetres(0)],
            ],
            vec![vec![0, 1, 2]],
        )
        .expect("valid mesh");
        let mesh = object_mesh(&collinear).expect("render mesh");
        assert!(mesh.is_empty());
    }

    /// A 100 x 100 contour with a 20 x 60 notch cut into its top edge, in millimetres.
    fn notched_contour() -> Contour {
        let points = [[0, 0], [100, 0], [100, 100], [60, 100], [60, 40], [40, 40], [40, 100], [0, 100]]
            .map(|[x, y]| [millimetres(x), millimetres(y)]);
        Contour::from_polygon(points.to_vec()).expect("a simple contour")
    }

    fn inside_notched_contour(point: [f32; 2]) -> bool {
        let ring = notched_contour();
        let points = ring.sampled_points(1.0).expect("sampled contour");
        let mut inside = false;
        for (index, current) in points.iter().enumerate() {
            let Some(next) = points.get((index + 1) % points.len()) else {
                continue;
            };
            let (ax, ay) = (current[0].millimetres_f64() as f32, current[1].millimetres_f64() as f32);
            let (bx, by) = (next[0].millimetres_f64() as f32, next[1].millimetres_f64() as f32);
            if (ay > point[1]) != (by > point[1]) {
                let at = (bx - ax) * (point[1] - ay) / (by - ay) + ax;
                if point[0] < at {
                    inside = !inside;
                }
            }
        }
        inside
    }

    #[test]
    fn a_coplanar_quad_drops_its_diagonal_and_keeps_the_boundary() {
        // Two triangles of a square, each with its own copy of the shared corners, exactly as a
        // flat-shaded mesh stores them. The diagonal is a triangulation artefact, not a form edge.
        let mesh = MeshData {
            positions: vec![
                [0.0, 0.0, 0.0],
                [10.0, 0.0, 0.0],
                [10.0, 10.0, 0.0],
                [0.0, 0.0, 0.0],
                [10.0, 10.0, 0.0],
                [0.0, 10.0, 0.0],
            ],
            normals: Vec::new(),
            indices: vec![0, 1, 2, 3, 4, 5],
        };
        let edges = mesh_edges(&mesh);
        assert_eq!(edges.len() / 2, 4, "a flat quad shows four boundary edges");
        assert!(edges.len().is_multiple_of(2));

        let pairs = edges.as_chunks::<2>().0;
        let same = |pair: &[u32; 2], a: [f32; 3], b: [f32; 3]| {
            let first = mesh.positions[pair[0] as usize];
            let second = mesh.positions[pair[1] as usize];
            (first == a && second == b) || (first == b && second == a)
        };
        let diagonal = pairs.iter().filter(|pair| same(pair, [0.0, 0.0, 0.0], [10.0, 10.0, 0.0])).count();
        assert_eq!(diagonal, 0, "the coplanar diagonal is not a display edge");
        let boundary = pairs.iter().filter(|pair| same(pair, [0.0, 0.0, 0.0], [10.0, 0.0, 0.0])).count();
        assert_eq!(boundary, 1, "a boundary edge is kept");

        let all = mesh_all_edges(&mesh);
        assert_eq!(all.len() / 2, 5, "the diagnostic list still carries the diagonal");
    }

    /// A flat cap cut into a grid of coplanar triangles: the form edges are the outline only.
    #[test]
    fn a_subdivided_flat_cap_shows_no_inner_edge() {
        let side = 4usize;
        let step = 10.0_f32;
        let mut positions = Vec::with_capacity(side * side);
        for row in 0..side {
            for column in 0..side {
                positions.push([column as f32 * step, row as f32 * step, 0.0]);
            }
        }
        let vertex = |row: usize, column: usize| (row * side + column) as u32;
        let mut indices = Vec::new();
        for row in 0..side - 1 {
            for column in 0..side - 1 {
                let (a, b) = (vertex(row, column), vertex(row, column + 1));
                let (c, d) = (vertex(row + 1, column + 1), vertex(row + 1, column));
                indices.extend([a, b, c, a, c, d]);
            }
        }
        let mesh = MeshData { positions, normals: Vec::new(), indices };
        let outline = 4 * (side as u32 - 1);
        assert_eq!(mesh_edges(&mesh).len() / 2, outline as usize, "a flat cap shows its outline and no inner edge");
        // The diagnostic list keeps every triangulation edge: one diagonal per cell, plus the grid.
        let grid = 2 * (side as u32 - 1) * side as u32 + (side as u32 - 1) * (side as u32 - 1);
        assert_eq!(mesh_all_edges(&mesh).len() / 2, grid as usize);
    }

    /// The display edges of a sphere mesh, sorted the way a person reads the graticule: latitude
    /// rings by height, the two pole-cap fans, and the meridian strips between two neighbouring
    /// rings.
    struct Graticule {
        rings: std::collections::BTreeMap<i64, usize>,
        poles: usize,
        strips: std::collections::BTreeMap<(i64, i64), usize>,
    }

    fn graticule(mesh: &MeshData) -> Graticule {
        let key = |value: f32| (f64::from(value) * 1000.0).round() as i64;
        let is_pole = |point: &[f32; 3]| key(point[0]) == 0 && key(point[1]) == 0;
        let mut graticule = Graticule { rings: Default::default(), poles: 0, strips: Default::default() };
        for pair in mesh_edges(mesh).as_chunks::<2>().0 {
            let (Some(a), Some(b)) = (mesh.positions.get(pair[0] as usize), mesh.positions.get(pair[1] as usize))
            else {
                continue;
            };
            if key(a[2]) == key(b[2]) {
                *graticule.rings.entry(key(a[2])).or_default() += 1;
            } else if is_pole(a) || is_pole(b) {
                graticule.poles += 1;
            } else {
                let low = key(a[2]).min(key(b[2]));
                let high = key(a[2]).max(key(b[2]));
                *graticule.strips.entry((low, high)).or_default() += 1;
            }
        }
        graticule
    }

    #[test]
    fn a_fine_sphere_keeps_a_meridian_at_every_band_and_a_ring_at_every_latitude() {
        // The observed defect: raising the side count removed meridians instead of adding them, so
        // a 50 mm ball read bald at the poles from about 160 sides. The margin used to be 2.6
        // degrees, which is wider than the meridian fold of a finely tessellated smooth surface.
        let segments = 256usize;
        let bands = 16usize;
        let primitive = Primitive::sphere(millimetres(50), segments as u32, bands as u32).expect("a 50 mm ball");
        let mesh = primitive_mesh(&primitive).expect("render mesh");
        let graticule = graticule(&mesh);
        assert_eq!(graticule.rings.len(), bands - 1, "one latitude ring at every band boundary");
        assert!(
            graticule.rings.values().all(|count| *count == segments),
            "every ring runs all the way round: {:?}",
            graticule.rings
        );
        assert_eq!(graticule.strips.len(), bands - 2, "a meridian strip between every pair of rings");
        assert!(
            graticule.strips.values().all(|count| *count == segments),
            "every meridian strip runs pole to pole: {:?}",
            graticule.strips
        );
        assert_eq!(graticule.poles, 2 * segments, "each pole keeps the fan that draws its meridians");
    }

    #[test]
    fn the_default_sphere_wireframe_is_still_the_whole_graticule() {
        let segments = model::DEFAULT_SEGMENTS as usize;
        let bands = model::DEFAULT_BANDS as usize;
        let primitive = Primitive::sphere(millimetres(50), model::DEFAULT_SEGMENTS, model::DEFAULT_BANDS)
            .expect("the default ball");
        let mesh = primitive_mesh(&primitive).expect("render mesh");
        let graticule = graticule(&mesh);
        assert_eq!(graticule.rings.len(), bands - 1);
        assert!(graticule.rings.values().all(|count| *count == segments));
        assert_eq!(graticule.strips.len(), bands - 2);
        assert!(graticule.strips.values().all(|count| *count == segments));
        assert_eq!(graticule.poles, 2 * segments);
        // 15 rings, 14 strips and 2 pole fans of 32 edges each; the ring and strip edges are what
        // the old margin already drew, the pole fan is the part it erased.
        assert_eq!(mesh_edges(&mesh).len() / 2, (2 * bands - 1) * segments);
    }

    #[test]
    fn a_crease_edge_survives_between_two_faces() {
        // Two triangles folded by 90 degrees around the edge (0,0,0)-(10,0,0). The shared edge is
        // a real form edge and must survive, unlike a coplanar diagonal.
        let mesh = MeshData {
            positions: vec![
                [0.0, 0.0, 0.0],
                [10.0, 0.0, 0.0],
                [0.0, 10.0, 0.0],
                [0.0, 0.0, 0.0],
                [10.0, 0.0, 0.0],
                [0.0, 0.0, 10.0],
            ],
            normals: Vec::new(),
            indices: vec![0, 1, 2, 3, 4, 5],
        };
        let edges = mesh_edges(&mesh);
        assert_eq!(edges.len() / 2, 5, "four boundary edges and the crease");
        let pairs = edges.as_chunks::<2>().0;
        let shared = pairs
            .iter()
            .filter(|pair| {
                let first = mesh.positions[pair[0] as usize];
                let second = mesh.positions[pair[1] as usize];
                (first == [0.0, 0.0, 0.0] && second == [10.0, 0.0, 0.0])
                    || (first == [10.0, 0.0, 0.0] && second == [0.0, 0.0, 0.0])
            })
            .count();
        assert_eq!(shared, 1, "the fold edge is drawn once");
    }

    #[test]
    fn a_cube_edge_list_is_the_twelve_box_edges_without_diagonals() {
        let cube = testkit::cube_mesh(millimetres(100));
        let mesh = object_mesh(&cube).expect("render mesh");
        assert_eq!(mesh_edges(&mesh).len() / 2, 12, "a cube shows its twelve box edges");
        assert_eq!(mesh_all_edges(&mesh).len() / 2, 18, "the diagnostic list adds six face diagonals");
    }

    #[test]
    fn a_triangular_prism_keeps_its_three_cap_edges_and_side_seams() {
        // A three-sided prism: two triangular caps and three rectangular sides. Every cap edge is a
        // real form edge, and each short side face shares one with the next, so a triangular body
        // shows nine edges — not the triangulation of its caps.
        let positions = vec![
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [5.0, 8.0, 0.0],
            [0.0, 0.0, 10.0],
            [10.0, 0.0, 10.0],
            [5.0, 8.0, 10.0],
        ];
        let mesh = MeshData {
            positions,
            normals: Vec::new(),
            // Two caps and three sides, each quad split into two coplanar triangles.
            indices: vec![
                0, 2, 1, // bottom cap (one triangle, no diagonal)
                3, 4, 5, // top cap
                0, 1, 4, 0, 4, 3, // front side
                1, 2, 5, 1, 5, 4, // right side
                2, 0, 3, 2, 3, 5, // left side
            ],
        };
        let edges = mesh_edges(&mesh);
        assert_eq!(edges.len() / 2, 9, "three cap edges on each cap and three vertical seams");
        let all = mesh_all_edges(&mesh);
        assert_eq!(all.len() / 2, 9 + 3, "the diagnostic list adds one diagonal per quad side");
    }

    #[test]
    fn mesh_edges_skip_degenerate_and_malformed_edges() {
        let mesh = MeshData {
            positions: vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]],
            normals: Vec::new(),
            indices: vec![0, 1, 1, 0, 2, 9],
        };
        assert!(mesh_edges(&mesh).is_empty(), "a degenerate and a missing triangle produce no form edge");
        assert_eq!(mesh_all_edges(&mesh), vec![0, 1, 0, 2], "a repeated vertex and a missing one produce no line");
    }

    #[test]
    fn a_concave_extrusion_cap_keeps_its_triangles_inside_the_contour() {
        let constructive =
            Constructive::extrude(notched_contour().into(), millimetres(18)).expect("a constructive object");
        let mesh = evaluate_constructive(&constructive).expect("document mesh");
        let data = object_mesh(&mesh).expect("render mesh");
        let mut caps = 0;
        for triangle in data.indices.as_chunks::<3>().0 {
            let corners: Vec<[f32; 3]> =
                triangle.iter().filter_map(|index| data.positions.get(*index as usize).copied()).collect();
            let [Some(a), Some(b), Some(c)] = [corners.first(), corners.get(1), corners.get(2)] else {
                continue;
            };
            if a[2] != b[2] || b[2] != c[2] {
                continue;
            }
            caps += 1;
            let centroid = [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0];
            assert!(
                inside_notched_contour(centroid),
                "a cap triangle at {centroid:?} left the contour: {triangle:?} of {corners:?}"
            );
        }
        assert_eq!(caps, 12, "each cap of an eight-point ring has six triangles");
    }

    #[test]
    fn truck_kernel_tessellates_a_panel_in_local_coordinates() {
        let mut kernel = TruckKernel::new();
        let size = PanelNominalSize::new(millimetres(700), millimetres(500)).expect("valid panel size");
        let panel = Panel::new(Id::new(1).expect("id"), "Panel", size, None, millimetres(18), Placement::IDENTITY)
            .expect("valid panel");
        let geometry = panel.geometry_with_fallbacks().expect("resolved geometry");
        let body = build_panel(&mut kernel, &panel, &geometry, &no_cutter).expect("panel body");
        let mesh = tessellate_panel(&kernel, body, &TessOptions::default()).expect("panel mesh");

        assert!(mesh.triangle_count() >= 12, "triangles: {}", mesh.triangle_count());
        assert_eq!(mesh.positions.len(), mesh.normals.len());
        assert_eq!(mesh.indices.len(), mesh.triangle_count() * 3);
        for position in &mesh.positions {
            assert!((-1.0e-3_f32..=700.0_f32 + 1.0e-3_f32).contains(&position[0]));
            assert!((-1.0e-3_f32..=500.0_f32 + 1.0e-3_f32).contains(&position[1]));
            assert!((-1.0e-3_f32..=18.0_f32 + 1.0e-3_f32).contains(&position[2]));
        }
    }

    #[test]
    fn a_blind_cutout_meshes_a_pocket_and_a_through_cutout_opens_the_board() {
        let rect = model::PanelRect::new(millimetres(100), millimetres(100), millimetres(100), millimetres(50))
            .expect("a cutout rectangle");
        for (depth, removed) in [
            (model::CutoutDepth::Through, 100.0 * 50.0 * 18.0),
            (model::CutoutDepth::Blind { depth: millimetres(8) }, 100.0 * 50.0 * 8.0),
        ] {
            let mut project = testkit::sample_project();
            let panel_id = Id::new(2).expect("the sample panel");
            project
                .add_cutout(panel_id, model::CutoutShape::Rectangle(rect), depth, model::FaceSide::A)
                .expect("the cutout lands on the panel");
            let panel = project.panel(panel_id).expect("panel").clone();
            let geometry = panel.geometry_with_fallbacks().expect("geometry");
            let mut kernel = TruckKernel::new();
            let body = build_panel(&mut kernel, &panel, &geometry, &no_cutter).expect("panel body");
            let mesh = tessellate_panel(&kernel, body, &TessOptions::default()).expect("panel mesh");
            let volume = mesh_volume(&mesh);
            let expected = 700.0 * 500.0 * 18.0 - removed;
            assert!(
                (volume - expected).abs() < 1.0,
                "{depth:?}: the mesh volume was {volume}, expected {expected} (blind pocket, not a through opening)"
            );
        }
    }

    #[test]
    fn a_bent_panel_deforms_its_body_cutout_and_band_along_the_arc() {
        let thickness = millimetres(18);
        let width = millimetres(400);
        let wall = model::BentForm::Wall {
            leg_a: millimetres(200),
            leg_b: millimetres(200),
            angle: Degrees::from_millidegrees(90_000),
            radius: millimetres(100),
            width,
            symmetric: true,
            axis: model::BendAxis::Y,
            concave: false,
        };
        let developed = wall.developed_length().expect("developed length");
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let root = model::Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = model::Project::new(root).expect("project");
        let root_id = project.root().id();
        let panel_id = project
            .add_panel_with_bend(root_id, "Bent", wall, None, thickness, Placement::IDENTITY)
            .expect("bent panel");
        assert_eq!(
            project.class(panel_id).and_then(model::ClassCode::slug),
            Some("bent-panel"),
            "a bent panel is born class 10.16"
        );
        let rect = model::PanelRect::new(millimetres(240), millimetres(150), millimetres(120), millimetres(100))
            .expect("a cutout");
        project
            .add_machining(
                panel_id,
                model::MachiningAnchor::face(model::FaceSide::A),
                model::MachiningParams::Cutout(model::Cutout::new(
                    model::CutoutShape::Rectangle(rect),
                    model::CutoutDepth::Through,
                )),
            )
            .expect("a through cutout crossing the arc");
        project
            .set_edge_banding(
                panel_id,
                EdgeBanding::new(
                    RectEdge::Bottom.id(),
                    model::ItemId::new(1, 101).expect("material"),
                    false,
                    millimetres(2),
                    millimetres(22),
                )
                .expect("band"),
            )
            .expect("a band");
        let panel = project.panel(panel_id).expect("panel").clone();
        assert_eq!(panel.bend(), Some(wall), "the panel carries the bend operation");
        let geometry = panel.geometry_with_fallbacks().expect("geometry");
        assert_eq!(geometry.core_length(), developed, "the developed length is the flat panel's");
        cache.start();
        let request = PanelEval::new(&panel, &geometry, Placement::IDENTITY, &[], &panel_profile, &no_cutter);
        let node = cache.panel(Revision::ZERO, &request, &mut kernel, &TessOptions::default()).expect("bent mesh");
        cache.finish();
        let body = node.body().expect("the body mesh");
        let bounds = node.body_bounds().expect("bounds");
        let half = thickness.millimetres_f64() * 0.5;
        let shape = wall.shape().expect("shape");
        let r = shape.radius_mm();
        let expected_end_z = half + r + shape.second_run_mm();
        assert!(
            (bounds.max().z - expected_end_z).abs() < 0.5,
            "the second run bends out of the flat plane: {bounds:?} vs {expected_end_z}"
        );
        assert!(
            bounds.max().x < shape.first_run_mm() + r + half + 0.5,
            "the bent panel spans less along X than its developed length: {bounds:?}"
        );
        let cx = shape.first_run_mm();
        let cz = half + r;
        let on_arc = body
            .positions
            .iter()
            .filter(|position| {
                let x = f64::from(position[0]);
                let z = f64::from(position[2]);
                let distance = ((x - cx).powi(2) + (z - cz).powi(2)).sqrt();
                distance >= r - half - 0.8 && distance <= r + half + 0.8
            })
            .count();
        assert!(on_arc >= 6, "the body mesh follows the arc: {on_arc} vertices");
        assert_eq!(node.bands().len(), 1, "one band follows the bent edge");
        let band_bounds = node.band_bounds().first().copied().flatten().expect("band bounds");
        assert!(
            band_bounds.max().z > half + 20.0,
            "the band follows the curved edge out of the plane: {band_bounds:?}"
        );

        // Changing the form rebuilds the bent panel; the cache keys on the form.
        let other = model::BentForm::Arc {
            chord: millimetres(600),
            sagitta: millimetres(60),
            width,
            shift: Length::ZERO,
            axis: model::BendAxis::Y,
            concave: false,
        };
        project.set_panel_bend(panel_id, other).expect("a new form");
        let changed = project.panel(panel_id).expect("panel").clone();
        let changed_geometry = changed.geometry_with_fallbacks().expect("geometry");
        let revision = project.revision();
        let request = PanelEval::new(&changed, &changed_geometry, Placement::IDENTITY, &[], &panel_profile, &no_cutter);
        let node = cache.panel(revision, &request, &mut kernel, &TessOptions::default()).expect("arc mesh");
        assert_eq!(cache.built_at(panel_id), Some(revision), "the changed form rebuilt the panel");
        let arc_bounds = node.body_bounds().expect("bounds");
        let expected_top = 60.0 + thickness.millimetres_f64();
        assert!(
            (arc_bounds.max().z - expected_top).abs() < 0.5,
            "the arc reaches the sagitta above the base plane: {arc_bounds:?} vs {expected_top}"
        );
    }

    fn sample_panel() -> Panel {
        let size = PanelNominalSize::new(millimetres(700), millimetres(500)).expect("valid panel size");
        Panel::new(Id::new(1).expect("id"), "Panel", size, None, millimetres(18), Placement::IDENTITY)
            .expect("valid panel")
    }

    /// The four support-joint bands of a rectangle, resolved from the stored fallbacks.
    fn panel_profile(spec: &BandingSpec) -> EdgeBandProfile {
        EdgeBandProfile::from_spec(spec)
    }

    /// No cutter is resolved: the mesh tests carry no milling.
    fn no_cutter(_cutter: ItemId) -> Option<Length> {
        None
    }

    /// A request for one panel at the world origin, with no drilling object reaching it.
    fn plain<'a>(panel: &'a Panel, geometry: &'a PanelGeometry) -> PanelEval<'a> {
        PanelEval::new(panel, geometry, Placement::IDENTITY, &[], &panel_profile, &no_cutter)
    }

    fn band(material: u64, thickness: i64, width: i64) -> EdgeBanding {
        EdgeBanding::new(
            EdgeId::new(1).expect("edge"),
            model::ItemId::new(1, u32::try_from(material).unwrap_or(u32::MAX)).expect("material"),
            false,
            millimetres(thickness),
            millimetres(width),
        )
        .expect("band")
    }

    #[test]
    fn a_panel_is_rebuilt_when_the_park_changes_the_cutter_it_is_trimmed_by() {
        // The document stores the cutter, not its radius, so the cache must remember the radius it
        // derived with: a workshop that edits the bit's diameter changes the part without touching it.
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let root = model::Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = model::Project::new(root).expect("project");
        let root_id = project.root().id();
        let cutter = ItemId::new(1, 202).expect("a cutter");
        let panel_id = project
            .add_panel(
                root_id,
                "Front",
                PanelNominalSize::new(millimetres(700), millimetres(500)).expect("size"),
                None,
                millimetres(18),
                Placement::IDENTITY,
            )
            .expect("panel");
        project
            .add_machining(
                panel_id,
                model::MachiningAnchor::face(model::FaceSide::A),
                model::MachiningParams::Milling(model::Milling::new(cutter, Length::ZERO)),
            )
            .expect("a milling");
        let panel = project.panel(panel_id).expect("panel").clone();
        let geometry = panel.geometry_with_fallbacks().expect("geometry");

        let three = |id: ItemId| (id == cutter).then(|| millimetres(3));
        let six = |id: ItemId| (id == cutter).then(|| millimetres(6));
        cache.start();
        cache
            .panel(
                Revision::ZERO,
                &PanelEval::new(&panel, &geometry, Placement::IDENTITY, &[], &panel_profile, &three),
                &mut kernel,
                &TessOptions::default(),
            )
            .expect("panel");
        cache.finish();
        assert_eq!(cache.built_at(panel.id()), Some(Revision::ZERO));

        // The same document against the same radius is reused.
        let later = Revision::ZERO.checked_next().expect("revision");
        cache.start();
        cache
            .panel(
                later,
                &PanelEval::new(&panel, &geometry, Placement::IDENTITY, &[], &panel_profile, &three),
                &mut kernel,
                &TessOptions::default(),
            )
            .expect("panel");
        cache.finish();
        assert_eq!(cache.built_at(panel.id()), Some(Revision::ZERO), "an unchanged park rebuilds nothing");

        // A 6 mm bit trims six millimetres off every side instead of three, so the panel is rebuilt.
        let wider = later.checked_next().expect("revision");
        cache.start();
        cache
            .panel(
                wider,
                &PanelEval::new(&panel, &geometry, Placement::IDENTITY, &[], &panel_profile, &six),
                &mut kernel,
                &TessOptions::default(),
            )
            .expect("panel");
        cache.finish();
        assert_eq!(cache.built_at(panel.id()), Some(wider), "a wider cutter rebuilds the panel");
    }

    #[test]
    fn two_documents_hold_their_own_node_number_and_the_scene_reports_only_its_own() {
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let panel = sample_panel();
        let geometry = panel.geometry_with_fallbacks().expect("geometry");
        let item = ItemId::new(2, 7).expect("an item");

        // The scene's panel and a catalogue record's panel carry one number and are two nodes.
        cache.start();
        cache
            .panel(Revision::ZERO, &plain(&panel, &geometry), &mut kernel, &TessOptions::default())
            .expect("the scene's panel");
        cache
            .panel_of(
                CacheOwner::Part(item),
                Revision::ZERO,
                &plain(&panel, &geometry),
                &mut kernel,
                &TessOptions::default(),
            )
            .expect("the record's panel");
        cache.finish();
        assert_eq!(cache.len(), 2, "one entry per document, not one per number");
        assert_eq!(cache.built_at(panel.id()), Some(Revision::ZERO), "the scene answers its own node");
        assert!(cache.cached(panel.id()).is_some());

        // The record's entry is pruned with the rest when nothing visits it: a part no instance
        // places this frame holds no mesh.
        cache.start();
        cache
            .panel(Revision::ZERO, &plain(&panel, &geometry), &mut kernel, &TessOptions::default())
            .expect("the scene's panel");
        cache.finish();
        assert_eq!(cache.len(), 1, "the record's entry left with the pass that visited it");
    }

    #[test]
    fn a_panel_is_evaluated_once_and_reused_while_its_inputs_hold() {
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let panel = sample_panel();
        let geometry = panel.geometry_with_fallbacks().expect("geometry");

        cache.start();
        let first = cache
            .panel(Revision::ZERO, &plain(&panel, &geometry), &mut kernel, &TessOptions::default())
            .expect("panel mesh");
        cache.finish();
        assert!(!first.is_empty());
        assert_eq!(cache.built_at(panel.id()), Some(Revision::ZERO));
        assert_eq!(kernel.body_count(), 0, "a cached panel releases every kernel body");

        // A later revision with the same panel reuses the mesh instead of tessellating again.
        cache.start();
        let second = cache
            .panel(
                Revision::ZERO.checked_next().expect("revision"),
                &plain(&panel, &geometry),
                &mut kernel,
                &TessOptions::default(),
            )
            .expect("panel mesh");
        cache.finish();
        assert!(Arc::ptr_eq(first.body().expect("body"), second.body().expect("body")), "the mesh is shared");
        assert_eq!(cache.built_at(panel.id()), Some(Revision::ZERO), "an unchanged node keeps its revision");
    }

    #[test]
    fn a_hinge_on_a_door_is_derived_once_and_an_untouched_panel_is_not_rebuilt() {
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let panel = sample_panel();
        let geometry = panel.geometry_with_fallbacks().expect("geometry");
        let placement =
            Placement::new(DVec3::new(1_200.0, 400.0, 300.0), geom::DQuat::IDENTITY).expect("a placed door");
        let cup = |x: f64| {
            Drilling::blind(
                Id::new(11).expect("id"),
                placement.transform_point(DVec3::new(x, 22.0, 18.0)),
                placement.transform_vector(-DVec3::Z),
                millimetres(35),
                millimetres(13),
            )
            .expect("a cup bore")
        };
        let first_drillings = [cup(350.0)];

        cache.start();
        let first = cache
            .panel(
                Revision::ZERO,
                &PanelEval::new(&panel, &geometry, placement, &first_drillings, &panel_profile, &no_cutter),
                &mut kernel,
                &TessOptions::default(),
            )
            .expect("panel");
        cache.finish();
        let holes = cache.holes(panel.id()).expect("holes").holes();
        assert_eq!(holes.len(), 1);
        assert_eq!(holes[0].entry(), [millimetres(350), millimetres(22), millimetres(18)]);
        assert_eq!(cache.built_at(panel.id()), Some(Revision::ZERO));
        assert_eq!(cache.holes_built_at(panel.id()), Some(Revision::ZERO));

        // The next frame moves the document but touches neither the panel nor the hinge: the mesh
        // keeps its revision and the holes are not derived again.
        let second_revision = Revision::ZERO.checked_next().expect("revision");
        cache.start();
        let second = cache
            .panel(
                second_revision,
                &PanelEval::new(&panel, &geometry, placement, &first_drillings, &panel_profile, &no_cutter),
                &mut kernel,
                &TessOptions::default(),
            )
            .expect("panel");
        cache.finish();
        assert_eq!(cache.built_at(panel.id()), Some(Revision::ZERO), "an untouched panel is not rebuilt");
        assert_eq!(cache.holes_built_at(panel.id()), Some(Revision::ZERO), "and its holes are not derived again");
        assert_eq!(cache.holes(panel.id()).expect("holes").holes()[0].entry()[0], millimetres(350));
        assert!(Arc::ptr_eq(first.body().expect("body"), second.body().expect("body")));

        // A hinge that moved re-derives the holes by itself: the body is unchanged, so its mesh keeps
        // both the Arc and the revision the first pass gave it.
        let third_revision = second_revision.checked_next().expect("revision");
        let moved_drillings = [cup(400.0)];
        cache.start();
        let third = cache
            .panel(
                third_revision,
                &PanelEval::new(&panel, &geometry, placement, &moved_drillings, &panel_profile, &no_cutter),
                &mut kernel,
                &TessOptions::default(),
            )
            .expect("panel");
        cache.finish();
        assert_eq!(cache.holes(panel.id()).expect("holes").holes()[0].entry()[0], millimetres(400));
        assert_eq!(cache.holes_built_at(panel.id()), Some(third_revision), "the moved hinge is re-derived");
        assert_eq!(cache.built_at(panel.id()), Some(Revision::ZERO), "but the body it drills is not rebuilt");
        assert!(Arc::ptr_eq(first.body().expect("body"), third.body().expect("body")));
    }

    #[test]
    fn a_panel_that_no_drilling_object_reaches_has_no_holes() {
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let panel = sample_panel();
        let geometry = panel.geometry_with_fallbacks().expect("geometry");
        cache.start();
        cache.panel(Revision::ZERO, &plain(&panel, &geometry), &mut kernel, &TessOptions::default()).expect("panel");
        cache.finish();
        assert!(cache.holes(panel.id()).expect("a panel has a hole set").is_empty());
    }

    #[test]
    fn a_changed_band_rebuilds_only_that_panel() {
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let mut project = crate::tests::project_with_two_panels();
        let first = Id::new(1).expect("id");
        let second = Id::new(2).expect("id");
        let first_panel = project.panel(first).expect("panel").clone();
        let second_panel = project.panel(second).expect("panel").clone();
        let first_geometry = first_panel.geometry_with_fallbacks().expect("geometry");
        let second_geometry = second_panel.geometry_with_fallbacks().expect("geometry");

        let revision = Revision::ZERO;
        cache.start();
        let before = cache
            .panel(revision, &plain(&first_panel, &first_geometry), &mut kernel, &TessOptions::default())
            .expect("first");
        let untouched = cache
            .panel(revision, &plain(&second_panel, &second_geometry), &mut kernel, &TessOptions::default())
            .expect("second");
        cache.finish();

        project.set_edge_banding(first, band(1, 2, 22)).expect("banding");
        let revision = project.revision();
        let first_panel = project.panel(first).expect("panel").clone();
        let second_panel = project.panel(second).expect("panel").clone();
        let first_geometry = first_panel.geometry_with_fallbacks().expect("geometry");
        let second_geometry = second_panel.geometry_with_fallbacks().expect("geometry");

        cache.start();
        let after = cache
            .panel(revision, &plain(&first_panel, &first_geometry), &mut kernel, &TessOptions::default())
            .expect("first");
        let untouched_after = cache
            .panel(revision, &plain(&second_panel, &second_geometry), &mut kernel, &TessOptions::default())
            .expect("second");
        cache.finish();

        assert!(!Arc::ptr_eq(before.body().expect("body"), after.body().expect("body")));
        assert!(
            Arc::ptr_eq(untouched.body().expect("body"), untouched_after.body().expect("body")),
            "a band on one panel leaves the other panel's mesh alone"
        );
        assert_eq!(cache.built_at(first), Some(revision));
        assert_eq!(cache.built_at(second), Some(Revision::ZERO));
    }

    #[test]
    fn a_changed_bevel_angle_rebuilds_the_panel() {
        // A bevel is a body feature folded after the extrusion, so the cache must compare it like
        // the outline and the banding. Without it the document revision moved but the old mesh was
        // reused, and the card's angle changed nothing on screen.
        use model::Project;

        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let mut project: Project = crate::tests::project_with_two_panels();
        let id = Id::new(1).expect("id");
        let source = EdgeRef::Rect { edge: RectEdge::Bottom.id() };
        let bevel = |millidegrees| EdgeBevel::new(source, Degrees::from_millidegrees(millidegrees)).expect("a bevel");
        project.set_panel_bevel(id, bevel(20_000)).expect("the first bevel");

        let panel = project.panel(id).expect("panel").clone();
        let geometry = panel.geometry_with_fallbacks().expect("geometry");
        cache.start();
        let before = cache
            .panel(project.revision(), &plain(&panel, &geometry), &mut kernel, &TessOptions::default())
            .expect("the first body");
        cache.finish();

        project.set_panel_bevel(id, bevel(40_000)).expect("the second angle");
        let panel = project.panel(id).expect("panel").clone();
        let geometry = panel.geometry_with_fallbacks().expect("geometry");
        cache.start();
        let after = cache
            .panel(project.revision(), &plain(&panel, &geometry), &mut kernel, &TessOptions::default())
            .expect("the second body");
        cache.finish();

        assert!(
            !Arc::ptr_eq(before.body().expect("first"), after.body().expect("second")),
            "the new angle is a new body"
        );
    }

    #[test]
    fn a_changed_edge_profile_rebuilds_the_panel() {
        use model::{EdgeProfile, Project};

        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let mut project: Project = crate::tests::project_with_two_panels();
        let id = Id::new(1).expect("id");
        let source = EdgeRef::Rect { edge: RectEdge::Bottom.id() };
        let profile = |radius| {
            EdgeProfile::roundover(source, units::Length::from_millimetres(radius).expect("mm")).expect("profile")
        };
        project.set_panel_profile(id, profile(3)).expect("first profile");

        let panel = project.panel(id).expect("panel").clone();
        let geometry = panel.geometry_with_fallbacks().expect("geometry");
        cache.start();
        let before = cache
            .panel(project.revision(), &plain(&panel, &geometry), &mut kernel, &TessOptions::default())
            .expect("the first body");
        cache.finish();

        project.set_panel_profile(id, profile(5)).expect("second radius");
        let panel = project.panel(id).expect("panel").clone();
        let geometry = panel.geometry_with_fallbacks().expect("geometry");
        cache.start();
        let after = cache
            .panel(project.revision(), &plain(&panel, &geometry), &mut kernel, &TessOptions::default())
            .expect("the second body");
        cache.finish();

        assert!(
            !Arc::ptr_eq(before.body().expect("first"), after.body().expect("second")),
            "a changed roundover radius is a new body"
        );
    }

    #[test]
    fn a_both_radii_profile_keeps_the_panel_in_the_evaluated_mesh() {
        // X184: a both-radii edge profile opens a shelf and slides its corner joint along the
        // unprofiled neighbour; the evaluated panel stays a closed mesh instead of disappearing.
        use model::{EdgeProfile, Project, ThicknessShift};

        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let mut project: Project = crate::tests::project_with_two_panels();
        let id = Id::new(1).expect("id");
        let source = EdgeRef::Rect { edge: RectEdge::Bottom.id() };
        let profile = EdgeProfile::postform(
            model::ProfileTarget::Edge { source },
            millimetres(3),
            millimetres(3),
            ThicknessShift::ZERO,
        )
        .expect("both radii");
        project.set_panel_profile(id, profile).expect("profile");
        let panel = project.panel(id).expect("panel").clone();
        let geometry = panel.geometry_with_fallbacks().expect("geometry");
        cache.start();
        let built = cache
            .panel(project.revision(), &plain(&panel, &geometry), &mut kernel, &TessOptions::default())
            .expect("the both-radii panel builds");
        cache.finish();
        assert!(
            !built.body().expect("the panel body").positions.is_empty(),
            "the profiled panel keeps its body instead of disappearing"
        );
    }

    #[test]
    fn a_changed_profile_radius_rebuilds_a_contour_ring_panel() {
        use model::{Container, Contour, ContourSegment, Project};

        let ring = Contour::new(vec![
            ContourSegment::line([millimetres(0), millimetres(0)], [millimetres(90), millimetres(0)]).expect("line"),
            ContourSegment::arc(
                [millimetres(90), millimetres(10)],
                millimetres(10),
                Degrees::from_millidegrees(-90_000),
                Degrees::from_millidegrees(90_000),
            )
            .expect("quarter arc"),
            ContourSegment::line([millimetres(100), millimetres(10)], [millimetres(100), millimetres(50)])
                .expect("line"),
            ContourSegment::line([millimetres(100), millimetres(50)], [millimetres(0), millimetres(50)]).expect("line"),
            ContourSegment::line([millimetres(0), millimetres(50)], [millimetres(0), millimetres(0)]).expect("line"),
        ])
        .expect("a rounded ring");
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let id = project
            .add_panel_contour(project.root().id(), "Ring", &ring, None, millimetres(18), Placement::IDENTITY)
            .expect("contour panel");
        let profile = |radius| {
            EdgeProfile::postform(
                model::ProfileTarget::WholeContour,
                millimetres(radius),
                Length::ZERO,
                model::ThicknessShift::ZERO,
            )
            .expect("profile")
        };
        project.set_panel_profile(id, profile(3)).expect("first radius");
        let panel = project.panel(id).expect("panel").clone();
        let geometry = panel.geometry_with_fallbacks().expect("geometry");
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        cache.start();
        let before = cache
            .panel(project.revision(), &plain(&panel, &geometry), &mut kernel, &TessOptions::default())
            .expect("the ring body");
        cache.finish();

        project.set_panel_profile(id, profile(5)).expect("second radius");
        let panel = project.panel(id).expect("panel").clone();
        let geometry = panel.geometry_with_fallbacks().expect("geometry");
        cache.start();
        let after = cache
            .panel(project.revision(), &plain(&panel, &geometry), &mut kernel, &TessOptions::default())
            .expect("the second ring body");
        cache.finish();
        assert!(
            !Arc::ptr_eq(before.body().expect("first"), after.body().expect("second")),
            "a changed ring profile radius is a new body"
        );
    }

    #[test]
    fn a_roundover_profile_meshes_a_smooth_arc_not_two_chords() {
        // X159: the worktop's 6 mm roundover must show a sampled curve in the mesh, not the two
        // tangent chords of N38. Count the distinct vertices along the quarter-circle section on
        // the profiled edge of a 38 mm x 1704 mm worktop.
        use model::Project;

        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let mut project: Project = crate::tests::project_with_two_panels();
        let id = Id::new(1).expect("id");
        let profile =
            EdgeProfile::roundover(EdgeRef::Rect { edge: RectEdge::Bottom.id() }, millimetres(6)).expect("profile");
        project.set_panel_profile(id, profile).expect("profile");
        let panel = project.panel(id).expect("panel").clone();
        let geometry = panel.geometry_with_fallbacks().expect("geometry");
        cache.start();
        let built = cache
            .panel(project.revision(), &plain(&panel, &geometry), &mut kernel, &TessOptions::default())
            .expect("the profiled panel");
        cache.finish();
        let mesh = built.body().expect("the panel body");
        let thickness = geometry.thickness().millimetres_f64();
        let radius = 6.0;
        let mut arc: std::collections::BTreeSet<(i64, i64)> = std::collections::BTreeSet::new();
        for position in &mesh.positions {
            let (y, z) = (f64::from(position[1]), f64::from(position[2]));
            if y > 0.05 && y < radius - 0.05 && z > thickness - radius + 0.05 && z < thickness - 0.05 {
                let distance = (y - radius).hypot(z - (thickness - radius));
                if (distance - radius).abs() < 0.02 {
                    arc.insert(((y * 1000.0).round() as i64, (z * 1000.0).round() as i64));
                }
            }
        }
        assert!(arc.len() >= 10, "the roundover section is a sampled arc, not two chords: {} arc points", arc.len());
    }

    #[test]
    fn a_trim_moves_one_end_and_rebuilds_the_board_it_shortens() {
        // A trim is document data the panel's ring reads, so it changes the body the cache holds:
        // without it in the key the document revision moved, the mesh was reused, and the card's
        // number moved nothing on screen (N31, ADR 0240).
        use model::Project;

        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let mut project: Project = crate::tests::project_with_two_panels();
        let id = Id::new(1).expect("id");

        let panel = project.panel(id).expect("panel").clone();
        let geometry = panel.geometry_with_fallbacks().expect("geometry");
        cache.start();
        let before = cache
            .panel(project.revision(), &plain(&panel, &geometry), &mut kernel, &TessOptions::default())
            .expect("the untrimmed body");
        cache.finish();

        project.set_panel_trim(id, RectEdge::Top.id(), millimetres(-14)).expect("a lap on the far end");
        let panel = project.panel(id).expect("panel").clone();
        let geometry = panel.geometry_with_fallbacks().expect("geometry");
        cache.start();
        let after = cache
            .panel(project.revision(), &plain(&panel, &geometry), &mut kernel, &TessOptions::default())
            .expect("the lapped body");
        cache.finish();

        assert!(!Arc::ptr_eq(before.body().expect("first"), after.body().expect("second")), "a new board");
        let untrimmed = before.body_bounds().expect("the box of the frame");
        let lapped = after.body_bounds().expect("the box of the board");
        let span = |bounds: &Aabb| bounds.max() - bounds.min();
        assert!((span(&untrimmed).y - 500.0).abs() < 1.0e-3, "the frame is 500 wide: {:?}", span(&untrimmed));
        assert!((span(&lapped).y - 514.0).abs() < 1.0e-3, "the board runs 14 mm past it: {:?}", span(&lapped));
        assert_eq!(panel.manufactured_size().expect("the cut size").width(), millimetres(514));
    }

    #[test]
    fn a_deleted_node_releases_its_cached_mesh() {
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let panel = sample_panel();
        let geometry = panel.geometry_with_fallbacks().expect("geometry");

        cache.start();
        cache
            .panel(Revision::ZERO, &plain(&panel, &geometry), &mut kernel, &TessOptions::default())
            .expect("panel mesh");
        cache.finish();
        assert_eq!(cache.len(), 1);

        cache.start();
        cache.finish();
        assert!(cache.is_empty(), "a pass that visits no node drops every entry");
    }

    #[test]
    fn an_object_is_reused_until_its_payload_changes() {
        let cube = testkit::cube_mesh(millimetres(100));
        let object =
            Object::new(Id::new(3).expect("id"), "Cube", Placement::IDENTITY, model::Geometry::mesh(cube.clone()));
        let mut cache = EvaluationCache::new();
        cache.start();
        let first = evaluated(&mut cache, Revision::ZERO, &object).expect("cube mesh");
        cache.finish();
        assert_eq!(first.body().expect("body").triangle_count(), 12);

        cache.start();
        let second =
            evaluated(&mut cache, Revision::ZERO.checked_next().expect("revision"), &object).expect("cube mesh");
        cache.finish();
        assert!(Arc::ptr_eq(first.body().expect("body"), second.body().expect("body")));

        let scaled = testkit::cube_mesh(millimetres(200));
        let changed = Object::new(object.id(), "Cube", Placement::IDENTITY, model::Geometry::mesh(scaled));
        cache.start();
        let third =
            evaluated(&mut cache, Revision::ZERO.checked_next().expect("revision"), &changed).expect("cube mesh");
        cache.finish();
        assert!(!Arc::ptr_eq(first.body().expect("body"), third.body().expect("body")));
    }

    /// A scene with a 100 x 100 x 18 slab at the origin and a 50 x 50 x 200 cutter that passes
    /// through it from end to end, both constructive. The cutter overshoots the slab on every side
    /// and stands strictly inside its outline, so the difference has no coincident faces to resolve
    /// and leaves one body with a square hole.
    fn project_with_a_cutter() -> model::Project {
        use model::{Boolean, BooleanOp, BooleanTool, Constructive, Container, Path, Project};

        let slab = Constructive::extrude(
            Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(100), millimetres(100)]).expect("a slab"),
            millimetres(18),
        )
        .expect("a slab");
        let cutter = Constructive::extrude(
            Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(50), millimetres(50)]).expect("a cutter"),
            millimetres(200),
        )
        .expect("a cutter");
        let cutter_at =
            Placement::new(geom::DVec3::new(25.0, 25.0, -10.0), geom::DQuat::IDENTITY).expect("a cutter placement");
        let step =
            BooleanTool::new("Cutter", model::ToolBody::Constructive(cutter.clone()), cutter_at).expect("a tool");
        let root = Container::new(
            Id::new(1).expect("id"),
            "Root",
            Placement::IDENTITY,
            vec![
                Object::new(Id::new(3).expect("id"), "Slab", Placement::IDENTITY, model::Geometry::Constructive(slab))
                    .into(),
                // The cutter the maker kept: its shape is already frozen in the step, so what happens
                // to this node afterwards changes nothing.
                Object::new(Id::new(4).expect("id"), "Cutter", cutter_at, model::Geometry::Constructive(cutter)).into(),
            ],
        );
        let mut project = Project::new(root).expect("a project");
        project.apply_boolean(id(3), Boolean::new(BooleanOp::Difference, step), None).expect("the slab is cut");
        project
    }

    fn id(value: u64) -> Id {
        Id::new(value).expect("id")
    }

    /// The volume a render mesh encloses, through the divergence theorem.
    fn mesh_volume(mesh: &MeshData) -> f64 {
        let point = |index: u32| {
            let p = mesh.positions[index as usize];
            geom::DVec3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2]))
        };
        let mut total = 0.0;
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let (a, b, c) = (point(triangle[0]), point(triangle[1]), point(triangle[2]));
            total += a.dot(b.cross(c)) / 6.0;
        }
        total
    }

    /// Evaluates one node of a project through the cache.
    fn evaluate_bodies(cache: &mut EvaluationCache, project: &model::Project, node: Id) -> NodeGeometry {
        let object = project.object(node).expect("the node is an object");
        let mut kernel = TruckKernel::new();
        cache
            .object_with(project.revision(), node, object.geometry(), &mut kernel, &TessOptions::default())
            .expect("the body draws")
    }

    #[test]
    fn a_boolean_body_draws_the_cut_its_tool_makes() {
        let project = project_with_a_cutter();
        let mut cache = EvaluationCache::new();
        cache.start();
        let geometry = evaluate_bodies(&mut cache, &project, id(3));
        cache.finish();

        // A 50 x 50 square is taken through the slab: 100 x 100 x 18 less 50 x 50 x 18.
        let volume = mesh_volume(geometry.body().expect("a body"));
        assert!((volume - 135_000.0).abs() < 1.0, "volume was {volume}, expected 135000");
    }

    #[test]
    fn a_body_whose_outline_has_a_hole_draws_the_frame_and_never_the_block() {
        use model::{Constructive, Container, Path, Project};

        // A 100 x 100 frame with a 40 x 40 opening, one extrusion and no step: the shape a maker
        // pulls out of a drawing of two nested rings (G5).
        let body = Constructive::extrude_profile(
            Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(100), millimetres(100)]).expect("a frame"),
            vec![
                Path::rectangle([millimetres(30), millimetres(30)], [millimetres(70), millimetres(70)])
                    .expect("a hole"),
            ],
            millimetres(18),
        )
        .expect("a frame");
        let root = Container::new(
            Id::new(1).expect("id"),
            "Root",
            Placement::IDENTITY,
            vec![Object::new(id(3), "Frame", Placement::IDENTITY, model::Geometry::Constructive(body.clone())).into()],
        );
        let project = Project::new(root).expect("a project");

        let mut cache = EvaluationCache::new();
        cache.start();
        let geometry = evaluate_bodies(&mut cache, &project, id(3));
        cache.finish();
        let volume = mesh_volume(geometry.body().expect("the frame draws"));
        assert!((volume - 151_200.0).abs() < 1.0, "the frame's material, opening taken out: {volume}");

        // A collapse bakes through the analytic backend, which has no cap with a hole: it says so
        // in words instead of baking the block the outline encloses.
        let error = evaluate_constructive(&body).expect_err("no analytic cap for a hole");
        assert!(error.to_string().contains("hole"), "the sentence names the hole: {error}");
    }

    #[test]
    fn a_boolean_body_is_reused_until_its_own_history_changes_and_ignores_the_source() {
        let mut project = project_with_a_cutter();
        let mut cache = EvaluationCache::new();
        cache.start();
        let first = evaluate_bodies(&mut cache, &project, id(3));
        cache.finish();

        // Nothing changed: the entry is reused even though the revision moved.
        project.bump_revision().expect("a revision");
        cache.start();
        let again = evaluate_bodies(&mut cache, &project, id(3));
        cache.finish();
        assert!(Arc::ptr_eq(first.body().expect("body"), again.body().expect("body")));

        // The cutter node moves and is even reshaped: the step froze the shape it cut with, so the
        // body it cut is untouched (ADR 0197).
        let moved = Placement::new(geom::DVec3::new(35.0, 35.0, -10.0), geom::DQuat::IDENTITY).expect("a placement");
        project.set_node_placement(id(4), moved).expect("move the cutter");
        project.set_object_extrusion_height(id(4), millimetres(300)).expect("a taller cutter");
        cache.start();
        let after_source = evaluate_bodies(&mut cache, &project, id(3));
        cache.finish();
        assert!(
            Arc::ptr_eq(first.body().expect("body"), after_source.body().expect("body")),
            "the frozen step does not follow the source"
        );
        let volume = mesh_volume(after_source.body().expect("a body"));
        assert!((volume - 135_000.0).abs() < 1.0, "the cut is unchanged: {volume}");

        // The body's own history is the key: dropping the step re-derives it into a solid slab.
        project.remove_object_boolean(id(3), 1).expect("the step goes");
        cache.start();
        let after_history = evaluate_bodies(&mut cache, &project, id(3));
        cache.finish();
        assert!(!Arc::ptr_eq(first.body().expect("body"), after_history.body().expect("body")));
        let solid = mesh_volume(after_history.body().expect("a body"));
        assert!((solid - 180_000.0).abs() < 1.0, "the slab is whole again: {solid}");
    }

    #[test]
    fn one_cutter_shape_cuts_two_bodies_and_the_source_edits_neither() {
        use model::{Boolean, BooleanOp, BooleanTool, Constructive, Geometry, Path};

        let mut project = project_with_a_cutter();
        let slab = project.object(id(3)).expect("the slab").geometry().clone();
        let Geometry::Constructive(body) = slab else {
            panic!("the slab is constructive");
        };
        let second = project
            .add_object(
                id(1),
                "Second slab",
                Placement::new(geom::DVec3::new(0.0, 0.0, 100.0), geom::DQuat::IDENTITY).expect("a placement"),
                Geometry::Constructive(body),
            )
            .expect("a second slab");
        assert_eq!(
            project.object(second).expect("the copy").geometry(),
            project.object(id(3)).expect("the slab").geometry(),
            "a copied body carries the same frozen step"
        );

        let mut cache = EvaluationCache::new();
        cache.start();
        let first_slab = evaluate_bodies(&mut cache, &project, id(3));
        let second_slab = evaluate_bodies(&mut cache, &project, second);
        cache.finish();
        for body in [&first_slab, &second_slab] {
            let volume = mesh_volume(body.body().expect("a body"));
            assert!((volume - 135_000.0).abs() < 1.0, "both are cut once: {volume}");
        }

        // Editing the source of the frozen step changes neither body; a fresh step would.
        project.set_object_extrusion_height(id(4), millimetres(300)).expect("a taller cutter");
        cache.start();
        let again = evaluate_bodies(&mut cache, &project, id(3));
        cache.finish();
        assert!(Arc::ptr_eq(first_slab.body().expect("body"), again.body().expect("body")));

        // A body made now from the taller source carries the taller shape, so the two results are
        // one decision apart: the step is a snapshot, taken when it was applied.
        let mut fresh = Constructive::extrude(
            Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(100), millimetres(100)]).expect("a ring"),
            millimetres(18),
        )
        .expect("a slab");
        let source = project.object(id(4)).expect("the source").geometry().as_constructive().expect("a body");
        let taller = BooleanTool::new(
            "Taller",
            model::ToolBody::Constructive(source.clone()),
            Placement::new(geom::DVec3::new(25.0, 25.0, -10.0), geom::DQuat::IDENTITY).expect("a placement"),
        )
        .expect("a tool");
        fresh.push_boolean(Boolean::new(BooleanOp::Difference, taller)).expect("a step");
        let third = project
            .add_object(
                id(1),
                "Third slab",
                Placement::new(geom::DVec3::new(0.0, 0.0, 200.0), geom::DQuat::IDENTITY).expect("a placement"),
                Geometry::Constructive(fresh),
            )
            .expect("a third slab");
        cache.start();
        let taller_cut = evaluate_bodies(&mut cache, &project, third);
        cache.finish();
        let volume = mesh_volume(taller_cut.body().expect("a body"));
        assert!(
            (volume - 135_000.0).abs() < 1.0,
            "a 300 mm cutter through an 18 mm slab cuts the same square: {volume}"
        );
    }

    /// The box a scene walk reads: measured once with the mesh, kept beside it, and copied on every
    /// cache hit, so a rebuild costs eight corners per drawable instead of one transform per vertex
    /// (X56).
    #[test]
    fn a_cached_mesh_carries_the_box_it_was_measured_with() {
        let cube = testkit::cube_mesh(millimetres(100));
        let object = Object::new(Id::new(3).expect("id"), "Cube", Placement::IDENTITY, model::Geometry::mesh(cube));
        let mut cache = EvaluationCache::new();
        cache.start();
        let first = evaluated(&mut cache, Revision::ZERO, &object).expect("cube mesh");
        cache.finish();

        let body = first.body().expect("body");
        let expected = body.local_bounds().expect("the cube has vertices");
        let measured = first.body_bounds().expect("the entry keeps the box of its mesh");
        assert_eq!(measured, expected, "the box is the one the mesh itself measures");
        assert!((measured.max() - measured.min() - geom::DVec3::splat(100.0)).length() < 1.0e-6, "a 100 mm cube");

        // A hit copies the entry, so the box arrives without touching the vertices again.
        cache.start();
        let second =
            evaluated(&mut cache, Revision::ZERO.checked_next().expect("revision"), &object).expect("cube mesh");
        cache.finish();
        assert_eq!(second.body_bounds(), first.body_bounds());
        assert!(Arc::ptr_eq(first.body().expect("body"), second.body().expect("body")));
    }

    #[test]
    fn a_body_is_rebuilt_when_the_path_inside_it_changes() {
        let body = Constructive::extrude(notched_contour().into(), millimetres(18)).expect("a body");
        let object = Object::new(
            Id::new(9).expect("id"),
            "Body",
            Placement::IDENTITY,
            model::Geometry::Constructive(body.clone()),
        );
        let mut cache = EvaluationCache::new();
        cache.start();
        let first = evaluated(&mut cache, Revision::ZERO, &object).expect("body mesh");
        cache.finish();

        cache.start();
        let second =
            evaluated(&mut cache, Revision::ZERO.checked_next().expect("revision"), &object).expect("body mesh");
        cache.finish();
        assert!(Arc::ptr_eq(first.body().expect("body"), second.body().expect("body")), "an unchanged path is reused");

        let mut edited = body.clone();
        edited
            .set_path(
                Path::rectangle([millimetres(0), millimetres(0)], [millimetres(200), millimetres(100)])
                    .expect("rectangle"),
            )
            .expect("replace the path");
        let changed = Object::new(object.id(), "Body", Placement::IDENTITY, model::Geometry::Constructive(edited));
        cache.start();
        let third =
            evaluated(&mut cache, Revision::ZERO.checked_next().expect("revision"), &changed).expect("body mesh");
        cache.finish();
        assert!(
            !Arc::ptr_eq(first.body().expect("body"), third.body().expect("body")),
            "the body keys on the path it owns"
        );
    }

    #[test]
    fn editing_one_sweep_rebuilds_only_that_mesh_cache_entry() {
        let section = || {
            Path::rectangle([millimetres(0), millimetres(0)], [millimetres(20), millimetres(10)]).expect("a section")
        };
        let sweep = || {
            model::Sweep::new(
                vec![
                    model::SweepStation::at([millimetres(0), millimetres(0), millimetres(0)]),
                    model::SweepStation::at([millimetres(0), millimetres(0), millimetres(100)]),
                ],
                units::Degrees::ZERO,
                model::SweepEnds::NONE,
            )
            .expect("a sweep")
        };
        let body =
            || Constructive::new(section(), Vec::new(), vec![model::Feature::Sweep(sweep())]).expect("a swept body");
        let first =
            Object::new(Id::new(31).expect("id"), "Flame", Placement::IDENTITY, model::Geometry::Constructive(body()));
        let second =
            Object::new(Id::new(32).expect("id"), "Match", Placement::IDENTITY, model::Geometry::Constructive(body()));
        let mut cache = EvaluationCache::new();
        cache.start();
        let first_mesh = evaluated(&mut cache, Revision::ZERO, &first).expect("the first swept mesh");
        let second_mesh = evaluated(&mut cache, Revision::ZERO, &second).expect("the second swept mesh");
        cache.finish();
        assert!(!first_mesh.body().is_none() && !second_mesh.body().is_none(), "a sweep has a derived mesh");

        let changed_revision = Revision::ZERO.checked_next().expect("a revision");
        let mut edited = body();
        edited.set_sweep_station_scale(1, 500).expect("taper the first sweep");
        let edited_object =
            Object::new(first.id(), "Flame", Placement::IDENTITY, model::Geometry::Constructive(edited));
        cache.start();
        let rebuilt = evaluated(&mut cache, changed_revision, &edited_object).expect("the tapered mesh");
        let untouched = evaluated(&mut cache, changed_revision, &second).expect("the second mesh");
        cache.finish();
        assert_eq!(cache.built_at(first.id()), Some(changed_revision), "the edited sweep rebuilt");
        assert_eq!(cache.built_at(second.id()), Some(Revision::ZERO), "the other sweep kept its entry");
        assert!(Arc::ptr_eq(second_mesh.body().expect("body"), untouched.body().expect("body")));
        assert!(!Arc::ptr_eq(first_mesh.body().expect("body"), rebuilt.body().expect("body")));
        // The tapered end ring is half the section: its furthest x falls from 20 mm to 10 mm.
        let top_extent = |mesh: &geom::MeshData| {
            let mut max = f64::NEG_INFINITY;
            for point in &mesh.positions {
                if point[2] > 99.0 {
                    max = max.max(f64::from(point[0]));
                }
            }
            max
        };
        let before = top_extent(first_mesh.body().expect("body"));
        let after = top_extent(rebuilt.body().expect("body"));
        assert!((before - 20.0).abs() < 1e-3, "the plain end spans 20 mm, got {before}");
        assert!((after - 10.0).abs() < 1e-3, "the tapered end spans 10 mm, got {after}");
    }

    #[test]
    fn editing_one_loft_rebuilds_only_that_mesh_cache_entry() {
        let square = |size: i64| {
            Path::rectangle([millimetres(0), millimetres(0)], [millimetres(size), millimetres(size)]).expect("a square")
        };
        let placed =
            |z: i64| Placement::new(geom::DVec3::new(0.0, 0.0, z as f64), geom::DQuat::IDENTITY).expect("a placement");
        let body = || {
            Constructive::loft(
                vec![
                    model::LoftSection::new(square(20), Placement::IDENTITY),
                    model::LoftSection::new(square(10), placed(100)),
                ],
                model::SweepEnds::NONE,
            )
            .expect("a lofted body")
        };
        let first =
            Object::new(Id::new(41).expect("id"), "Neck", Placement::IDENTITY, model::Geometry::Constructive(body()));
        let second =
            Object::new(Id::new(42).expect("id"), "Bottle", Placement::IDENTITY, model::Geometry::Constructive(body()));
        let mut cache = EvaluationCache::new();
        cache.start();
        let first_mesh = evaluated(&mut cache, Revision::ZERO, &first).expect("the first loft mesh");
        let second_mesh = evaluated(&mut cache, Revision::ZERO, &second).expect("the second loft mesh");
        cache.finish();
        assert!(!first_mesh.body().is_none() && !second_mesh.body().is_none(), "a loft has a derived mesh");

        let changed_revision = Revision::ZERO.checked_next().expect("a revision");
        let mut edited = body();
        edited
            .set_loft_section(1, model::LoftSection::new(square(10), placed(60)))
            .expect("shorten the second section");
        let edited_object = Object::new(first.id(), "Neck", Placement::IDENTITY, model::Geometry::Constructive(edited));
        cache.start();
        let rebuilt = evaluated(&mut cache, changed_revision, &edited_object).expect("the shortened mesh");
        let untouched = evaluated(&mut cache, changed_revision, &second).expect("the second mesh");
        cache.finish();
        assert_eq!(cache.built_at(first.id()), Some(changed_revision), "the edited loft rebuilt");
        assert_eq!(cache.built_at(second.id()), Some(Revision::ZERO), "the other loft kept its entry");
        assert!(Arc::ptr_eq(second_mesh.body().expect("body"), untouched.body().expect("body")));
        assert!(!Arc::ptr_eq(first_mesh.body().expect("body"), rebuilt.body().expect("body")));
        let height = |mesh: &geom::MeshData| {
            let mut max = f64::NEG_INFINITY;
            for point in &mesh.positions {
                max = max.max(f64::from(point[2]));
            }
            max
        };
        assert!((height(first_mesh.body().expect("body")) - 100.0).abs() < 1e-3);
        assert!((height(rebuilt.body().expect("body")) - 60.0).abs() < 1e-3);
    }

    #[test]
    fn a_primitive_is_drawn_from_its_parameters_and_rebuilt_when_they_change() {
        let primitive = Primitive::sphere(millimetres(50), 16, 8).expect("sphere");
        let object = Object::new(
            Id::new(5).expect("id"),
            "Ball",
            Placement::IDENTITY,
            model::Geometry::Primitive(primitive.clone()),
        );
        let mut cache = EvaluationCache::new();
        cache.start();
        let first = evaluated(&mut cache, Revision::ZERO, &object).expect("sphere mesh");
        cache.finish();
        let body = first.body().expect("a solid");
        assert_eq!(body.triangle_count(), 2 * 16 + 16 * 6 * 2, "two pole rings and two triangles per band quad");

        cache.start();
        let second =
            evaluated(&mut cache, Revision::ZERO.checked_next().expect("revision"), &object).expect("sphere mesh");
        cache.finish();
        assert!(
            Arc::ptr_eq(first.body().expect("body"), second.body().expect("body")),
            "an unchanged primitive is reused"
        );

        let smoother = Primitive::sphere(millimetres(50), 32, 16).expect("sphere");
        let changed = Object::new(object.id(), "Ball", Placement::IDENTITY, model::Geometry::Primitive(smoother));
        cache.start();
        let third =
            evaluated(&mut cache, Revision::ZERO.checked_next().expect("revision"), &changed).expect("sphere mesh");
        cache.finish();
        assert!(!Arc::ptr_eq(first.body().expect("body"), third.body().expect("body")), "more sides rebuild the mesh");
    }

    #[test]
    fn a_path_is_drawn_as_a_line_chain_without_a_solid() {
        use model::ContourSegment;

        let path = Path::new(
            vec![
                ContourSegment::line([millimetres(0), millimetres(0)], [millimetres(600), millimetres(0)])
                    .expect("line"),
                ContourSegment::line([millimetres(600), millimetres(0)], [millimetres(600), millimetres(400)])
                    .expect("line"),
            ],
            false,
        )
        .expect("path");
        let object = Object::new(Id::new(4).expect("id"), "Sketch", Placement::IDENTITY, model::Geometry::Path(path));
        let mut cache = EvaluationCache::new();
        cache.start();
        let geometry = evaluated(&mut cache, Revision::ZERO, &object).expect("path chain");
        cache.finish();
        assert!(geometry.body().is_none());
        assert_eq!(geometry.polylines().first().expect("chain").len(), 3);
    }

    #[test]
    fn a_contour_set_is_drawn_as_one_chain_per_ring() {
        let ring = |x: i64| {
            Path::rectangle([millimetres(x), millimetres(0)], [millimetres(x + 100), millimetres(60)]).expect("a ring")
        };
        let set = model::Contours::new(vec![ring(0), ring(200)]).expect("two rings");
        let object = Object::new(Id::new(4).expect("id"), "Union", Placement::IDENTITY, model::Geometry::Contours(set));
        let mut cache = EvaluationCache::new();
        cache.start();
        let geometry = evaluated(&mut cache, Revision::ZERO, &object).expect("the rings draw");
        cache.finish();
        assert!(geometry.body().is_none(), "a set has no solid");
        assert_eq!(geometry.polylines().len(), 2, "one chain per ring");
        assert_eq!(
            geometry.polylines().first().expect("chain").len(),
            5,
            "a closed chain repeats its first point, so a rectangle samples five"
        );

        // The set is a payload like any other: an unchanged one is reused, a changed one re-derives.
        let revision = Revision::ZERO.checked_next().expect("revision");
        cache.start();
        let again = evaluated(&mut cache, revision, &object).expect("the same set");
        cache.finish();
        assert!(Arc::ptr_eq(&geometry.polylines()[0], &again.polylines()[0]), "an unchanged set is reused");
    }

    /// A project whose root holds two panels with distinct ids, for the invalidation tests.
    fn project_with_two_panels() -> model::Project {
        use model::{Container, Project};

        let size = PanelNominalSize::new(millimetres(700), millimetres(500)).expect("valid panel size");
        let first = Panel::new(Id::new(1).expect("id"), "First", size, None, millimetres(18), Placement::IDENTITY)
            .expect("first panel");
        let second = Panel::new(Id::new(2).expect("id"), "Second", size, None, millimetres(18), Placement::IDENTITY)
            .expect("second panel");
        let root = Container::new(
            Id::new(3).expect("id"),
            "Root",
            Placement::IDENTITY,
            vec![model::Node::Panel(first), model::Node::Panel(second)],
        );
        Project::new(root).expect("project")
    }

    #[test]
    fn a_path_closed_by_a_rounded_arc_samples_as_one_chain() {
        // The document accepts a 5 µm miss at a 600 mm arc end (ADR 0072); the preview and the
        // scene must judge the same joint the document did, or the ring is not drawn at all.
        use model::{ContourSegment, Path};
        use units::Degrees;

        let arc = ContourSegment::arc(
            [Length::ZERO, Length::ZERO],
            millimetres(600),
            Degrees::ZERO,
            Degrees::from_millidegrees(60_000),
        )
        .expect("a 60 degree arc of 600 mm");
        let end = arc.end().expect("a derived end");
        let start = [Length::from_micrometres(end[0].micrometres() + 5), end[1]];
        let path = Path::new(
            vec![
                arc,
                ContourSegment::line(start, [Length::ZERO, Length::ZERO]).expect("the chord"),
                ContourSegment::line([Length::ZERO, Length::ZERO], [millimetres(600), Length::ZERO]).expect("the base"),
            ],
            true,
        )
        .expect("the rounded arc end closes the ring");
        let points = path_points(&path).expect("one chain despite the rounded end");
        assert!(points.len() > 3, "the arc is sampled into the chain");
    }

    #[test]
    fn a_ring_of_one_full_arc_samples_as_its_circle() {
        // A union that meets a whole circle leaves one 360° arc, and the viewport draws it as the
        // circle it is rather than refusing the path (X104).
        use model::{Contour, ContourSegment, Path};
        use units::Degrees;

        let circle = ContourSegment::arc(
            [millimetres(50), Length::ZERO],
            millimetres(40),
            Degrees::ZERO,
            Degrees::from_millidegrees(360_000),
        )
        .expect("a full turn is a sweep an arc may carry");
        let path = Path::from(Contour::new(vec![circle]).expect("one full arc is a ring"));
        let points = path_points(&path).expect("the circle samples as a chain");
        assert!(points.len() > 3, "the arc is sampled into the chain");
        for point in &points {
            let radial = (*point - DVec3::new(50.0, 0.0, 0.0)).length();
            assert!((radial - 40.0).abs() < 0.1, "every sample lies on the circle: {radial}");
            assert!(point.z.abs() < f64::EPSILON, "a drawing is flat");
        }
    }

    #[test]
    fn equal_panels_share_one_content_addressed_derivation_and_changed_content_does_not() {
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let project = project_with_two_panels();
        let first = project.panel(Id::new(1).expect("id")).expect("the first panel").clone();
        let second = project.panel(Id::new(2).expect("id")).expect("the second panel").clone();
        let first_geometry = first.geometry_with_fallbacks().expect("first geometry");
        let second_geometry = second.geometry_with_fallbacks().expect("second geometry");
        let same_size = PanelNominalSize::new(millimetres(700), millimetres(500)).expect("size");
        // A distinct size changes the panel's content, so it must derive its own body.
        let changed_size = PanelNominalSize::new(millimetres(710), millimetres(500)).expect("changed size");
        let changed =
            Panel::new(Id::new(4).expect("id"), "Changed", changed_size, None, millimetres(18), Placement::IDENTITY)
                .expect("changed panel");
        let changed_geometry = changed.geometry_with_fallbacks().expect("changed geometry");
        let twin = Panel::new(Id::new(5).expect("id"), "Twin", same_size, None, millimetres(18), Placement::IDENTITY)
            .expect("twin panel");
        let twin_geometry = twin.geometry_with_fallbacks().expect("twin geometry");

        cache.start();
        let one = cache
            .panel(Revision::ZERO, &plain(&first, &first_geometry), &mut kernel, &TessOptions::default())
            .expect("first panel");
        let two = cache
            .panel(Revision::ZERO, &plain(&second, &second_geometry), &mut kernel, &TessOptions::default())
            .expect("second panel");
        let other = cache
            .panel(Revision::ZERO, &plain(&changed, &changed_geometry), &mut kernel, &TessOptions::default())
            .expect("changed panel");
        let later_twin = cache
            .panel(Revision::ZERO, &plain(&twin, &twin_geometry), &mut kernel, &TessOptions::default())
            .expect("twin panel");
        cache.finish();

        assert_eq!(one.body(), two.body(), "two equal panels answer the same body");
        assert!(
            !Arc::ptr_eq(one.body().expect("first body"), two.body().expect("second body")),
            "each node keeps its own mesh allocation"
        );
        assert_eq!(one.body(), later_twin.body(), "a later equal panel reuses the same entry");
        assert!(one.body() != other.body(), "a changed parameter derives a different body");
        assert_eq!(cache.content.len(), 2, "equal payloads reach one content-addressed derivation");
        assert_eq!(cache.len(), 4, "each node still has its own cache entry");
    }

    #[test]
    fn a_parallel_batch_is_deterministic_and_matches_the_sequential_order() {
        let geometries: Vec<model::Geometry> = [12, 18, 24]
            .into_iter()
            .map(|radius| {
                let primitive = Primitive::sphere(millimetres(radius), 12, 6).expect("a sphere");
                model::Geometry::Primitive(primitive)
            })
            .collect();
        let first = evaluate_geometry_batch(&geometries, TruckKernel::new);
        let second = evaluate_geometry_batch(&geometries, TruckKernel::new);
        let first_geometry: Vec<NodeGeometry> =
            first.into_iter().map(|result| result.expect("a parallel body")).collect();
        let second_geometry: Vec<NodeGeometry> =
            second.into_iter().map(|result| result.expect("a parallel body")).collect();
        assert_eq!(first_geometry, second_geometry, "two batch runs answer the same geometry in the same order");

        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        cache.start();
        let mut sequential = Vec::new();
        for (index, geometry) in geometries.iter().enumerate() {
            let object = Object::new(
                Id::new(u64::try_from(index + 1).expect("small index")).expect("id"),
                "Body",
                Placement::IDENTITY,
                geometry.clone(),
            );
            sequential
                .push(cache.object(Revision::ZERO, &object, &mut kernel, &TessOptions::default()).expect("an object"));
        }
        cache.finish();
        assert_eq!(first_geometry.len(), sequential.len());
        for (parallel, serial) in first_geometry.into_iter().zip(sequential) {
            assert_eq!(parallel, serial, "the batch keeps its input's order");
        }
    }

    #[test]
    fn an_empty_parallel_batch_is_empty() {
        let results = evaluate_geometry_batch::<TruckKernel, _>(&[], TruckKernel::new);
        assert!(results.is_empty());
    }

    #[test]
    #[ignore = "performance probe: run with --ignored --nocapture"]
    fn parallel_bodies_are_measured_against_the_sequential_loop() {
        use std::time::Instant;

        let geometries: Vec<model::Geometry> = (0..32)
            .map(|index| {
                let radius = millimetres(8 + index);
                model::Geometry::Primitive(Primitive::sphere(radius, 64, 32).expect("a sphere"))
            })
            .collect();
        // Warm the kernel path once.
        let _ = evaluate_geometry_batch(&geometries[..1], TruckKernel::new);

        let sequential_start = Instant::now();
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        cache.start();
        for (index, geometry) in geometries.iter().enumerate() {
            let object = Object::new(
                Id::new(u64::try_from(index + 1).expect("small index")).expect("id"),
                "Body",
                Placement::IDENTITY,
                geometry.clone(),
            );
            let _ = cache.object(Revision::ZERO, &object, &mut kernel, &TessOptions::default()).expect("body");
        }
        cache.finish();
        let sequential = sequential_start.elapsed();

        let parallel_start = Instant::now();
        let parallel = evaluate_geometry_batch(&geometries, TruckKernel::new);
        let elapsed = parallel_start.elapsed();
        assert!(parallel.iter().all(Result::is_ok));
        println!(
            "M73 parallel batch: sequential {:?}, parallel {:?} for {} bodies ({} workers)",
            sequential,
            elapsed,
            geometries.len(),
            rayon::current_num_threads()
        );
    }

    #[test]
    fn the_cache_reports_an_empty_state() {
        let cache = EvaluationCache::new();
        assert!(cache.is_empty());
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.built_at(Id::new(1).expect("id")), None);
        assert!(cache.cached(Id::new(1).expect("id")).is_none());
    }
}
