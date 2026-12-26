//! The vertex builders: frame data in, GPU-ready vertices out.
//!
//! A builder reads a frame (`Drawable`, `Polyline`, `Grid`) and returns a
//! [`MeshVertex`] list — or a triangle list for the contact shadows — without a device, a queue or
//! a buffer. `gpu.rs` owns the device objects and the renderer decides when to call a builder, so
//! this module holds no wgpu type and can be tested without one.
//!
//! Inputs are scene-space data: world transforms and positions in millimetres, colours in
//! gamma-space `f32` RGB. The one conversion this module performs is millimetres to `f32` at the
//! vertex boundary, which is where physical sizes legitimately become floats (AGENTS.md §4.3). A
//! vertex's alpha is a weight the fragment shader reads: full at a shadow's centre and none at its
//! rim.
//!
//! Refuses: a malformed mesh, polyline or contact shadow is a [`RenderError`] naming the index of
//! the offender, and every builder stays inside [`MAX_VERTICES`] instead of allocating what a
//! hostile frame asks for. An edge that cannot be computed is skipped, because an edge is decoration
//! and a frame must not fail for one; an edge list past the budget is refused by name instead of
//! truncated, because a wireframe that quietly stops is a wrong picture (X60).
//!
//! Does not create GPU objects, choose which view or style draws what, or store anything: the
//! back-to-front order of translucent drawables and the stencil slot of each one are derived per
//! frame and handed to the renderer, never kept.
//!
//! Changes when: the CPU-side shape of a frame changes — a new primitive, a new vertex attribute,
//! or a new reason to refuse a mesh.

use bytemuck::{Pod, Zeroable};
use geom::{DMat4, DVec3, MeshData};
use scene::{Faced, Grid, Polyline, ProductEnvelope, ProductEnvelopeState};

use crate::RenderError;
use crate::pipelines::MAX_STENCIL_OWNERS;

/// Largest vertex count the renderer accepts for one uploaded primitive: a drawable's mesh or the
/// whole frame's line list.
pub(crate) const MAX_VERTICES: usize = 4_000_000;

/// Largest number of grid divisions on each side of the origin.
pub(crate) const MAX_GRID_DIVISIONS: i64 = 512;

/// The floor plate's four corners, in the order its two triangles read them.
///
/// Seen from `+Z` the winding runs counter-clockwise, which is what lets the plate's pipeline draw
/// it from above and cull it from below: a view from under the floor keeps the model instead of
/// losing it behind the ground.
const FLOOR_CORNERS: [(f32, f32); 4] = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
/// The plate's two triangles, as indices into [`FLOOR_CORNERS`].
const FLOOR_INDICES: [u32; 6] = [0, 1, 2, 0, 2, 3];

/// One dash cycle of a product envelope, as a fraction of its longest side.
///
/// A cycle tied to the piece instead of the zoom keeps every envelope about two dozen dashes per
/// side: a 600 mm cabinet and a 3 m wardrobe both read as a dashed box and neither turns into a
/// solid line at the far end of the room. The world-space pattern is the price; the camera never
/// re-uploads geometry, so a screen-space pattern would need a second shader entry.
const ENVELOPE_CYCLES_PER_SIDE: f64 = 24.0;
/// The shortest dash cycle an envelope may use, in millimetres; a tiny box still reads as dashes.
const MIN_ENVELOPE_DASH_MM: f64 = 6.0;
/// The painted fraction of one cycle: a dash and a gap about the same length.
const ENVELOPE_DASH_DUTY: f64 = 0.55;

/// The ink of the form outlines, in gamma space: black, on both theme variants.
///
/// The outline is a drawing line over a material face, and the faces are light in both variants, so
/// the ink no longer follows the background: a light ink made a panel look washed out, and the owner
/// asked for black in the dark theme (U108). One ink serves every display style, because the edge
/// buffers are built once and shared by all of them (ADR 0070) — which is why a wireframe, whose
/// lines stand on the background rather than on a face, is faint on the dark theme
/// (`plan/debt.md`).
pub(crate) const EDGE_INK: [f32; 4] = [0.06, 0.07, 0.08, 1.0];

/// The outline ink with the workspace's display strength as its opacity.
///
/// The strength is the ink's alpha: the line blends into the face it traces, so a strength of zero
/// leaves the fill alone instead of painting a second outline (U107).
pub(crate) fn edge_ink(strength: f32) -> [f32; 4] {
    let mut ink = EDGE_INK;
    ink[3] = if strength.is_finite() { strength.clamp(0.0, 1.0) } else { 1.0 };
    ink
}

/// A shaded vertex in world space.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub(crate) struct MeshVertex {
    pub(crate) position: [f32; 3],
    pub(crate) normal: [f32; 3],
    pub(crate) color: [f32; 4],
}

/// One depth-tested marker vertex in clip space, with its gamma-space ink.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub(crate) struct MarkerVertex {
    pub(crate) clip_position: [f32; 4],
    pub(crate) color: [f32; 4],
}

/// One triangle vertex: a [`MeshVertex`], the texture coordinate its decor is read at and the
/// emission its surface carries.
///
/// The coordinate and emission are the last two attributes and only the face pipelines read them,
/// so the lines, the grid and the plate keep the smaller vertex they had: an edge list is the
/// biggest buffer a dense frame holds, and bytes a vertex spends on fields no line samples would be
/// a third of the wireframe's memory for nothing.
///
/// `emission` is `rgb` = linear emission colour and `a` = the surface's emission strength. The
/// final tracer reads the same surface from the frame; the viewport needs it in the vertex because
/// a Light material is black in albedo and would otherwise draw as an invisible cone.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub(crate) struct FaceVertex {
    pub(crate) position: [f32; 3],
    pub(crate) normal: [f32; 3],
    pub(crate) color: [f32; 4],
    pub(crate) emission: [f32; 4],
    pub(crate) uv: [f32; 2],
}

/// Clamps an emission colour and strength to the finite range the viewport shader may multiply.
fn sanitize_emission(emission: [f32; 4]) -> [f32; 4] {
    let channel = |value: f32| if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
    let strength = if emission[3].is_finite() { emission[3].clamp(0.0, 1_000.0) } else { 0.0 };
    [channel(emission[0]), channel(emission[1]), channel(emission[2]), strength]
}

/// The world-space centre of a built face list, which is what orders translucent drawables.
///
/// The box is measured from the vertices the upload has already built, so a drawable never
/// transforms its positions a second time to learn where it is; a drawable with no vertex has no
/// centre to sort by and sorts at the origin.
pub(crate) fn faces_centre(vertices: &[FaceVertex]) -> DVec3 {
    centre(vertices.iter().map(|vertex| vertex.position))
}

fn centre(positions: impl Iterator<Item = [f32; 3]>) -> DVec3 {
    let mut min = DVec3::splat(f64::INFINITY);
    let mut max = DVec3::splat(f64::NEG_INFINITY);
    for position in positions {
        let position = vector(position);
        min = min.min(position);
        max = max.max(position);
    }
    if min.is_finite() && max.is_finite() { (min + max) * 0.5 } else { DVec3::ZERO }
}

/// Flattens one drawable's edge list into world-space line-list vertices.
///
/// The edge list is derived data that `crates/mesh` cached beside the mesh (ADR 0053), so this is a
/// transform and a copy, never a search. A malformed edge or a non-finite vertex is skipped: an edge
/// is decoration and must never turn a whole frame into an error.
///
/// One list per drawable, so an unchanged drawable's lines are never transformed again and the
/// buffer belongs to the mesh instead of the frame (X57). A list that does not fit one buffer is
/// refused by name: a truncated wireframe would silently hide part of an object (X60).
///
/// The colour is the ink the caller derived from the background, so a theme switch rebuilds the
/// lines and leaves the faces alone.
pub(crate) fn edge_vertices(
    index: usize,
    mesh: &MeshData,
    edges: &[u32],
    transform: DMat4,
    color: [f32; 4],
) -> Result<Vec<MeshVertex>, RenderError> {
    // Two vertices per edge, checked against the budget before anything is allocated.
    let pairs = edges.len() / 2;
    if pairs.saturating_mul(2) > MAX_VERTICES {
        return Err(RenderError::EdgeListTooLarge { index });
    }
    let mut vertices = Vec::with_capacity(pairs.saturating_mul(2));
    if !transform.is_finite() {
        return Ok(vertices);
    }
    for edge in edges.as_chunks::<2>().0 {
        let (Some(a), Some(b)) = (position_at(mesh, edge[0]), position_at(mesh, edge[1])) else {
            continue;
        };
        let a = transform.transform_point3(a);
        let b = transform.transform_point3(b);
        if !a.is_finite() || !b.is_finite() {
            continue;
        }
        push_line(&mut vertices, [a.x, a.y, a.z], [b.x, b.y, b.z], color);
    }
    Ok(vertices)
}

/// The stencil value one drawable stamps, counted from one so zero keeps meaning "no surface".
///
/// The count wraps at [`MAX_STENCIL_OWNERS`], so a scene with more drawables than slots reuses the
/// low values. Two objects sharing a slot can show one inside the other at a pixel; no object can
/// appear where it is not, which is the property that matters.
pub(crate) fn stencil_slot(index: usize) -> u32 {
    (index % MAX_STENCIL_OWNERS) as u32 + 1
}

/// Light ink for a dark viewport and dark ink for a light one.
/// Rewrites `order` so far objects come first, which is the order a blended pass needs.
///
/// The comparison is on squared distance to the eye, so no square root is taken per pair. A
/// non-finite eye or centre sorts as the origin, which keeps the order total instead of panicking.
pub(crate) fn sort_back_to_front(centres: &[DVec3], eye: DVec3, order: &mut Vec<usize>) {
    order.clear();
    order.extend(0..centres.len());
    sort_subset_back_to_front(centres, eye, order);
}

/// The same order over the drawables already in `order`.
///
/// A blended pass may own only part of the visible list — the light sources are drawn in a pass of
/// their own — so the ordering has to take the subset as it stands instead of the whole frame.
pub(crate) fn sort_subset_back_to_front(centres: &[DVec3], eye: DVec3, order: &mut [usize]) {
    let eye = if eye.is_finite() { eye } else { DVec3::ZERO };
    // The distance is measured once per drawable rather than in every comparison.
    let mut keyed: Vec<(f64, usize)> = order
        .iter()
        .map(|&index| (centres.get(index).map_or(0.0, |centre| (centre - eye).length_squared()), index))
        .collect();
    keyed.sort_by(|&(far, a), &(near, b)| near.total_cmp(&far).then(a.cmp(&b)));
    for (slot, (_, index)) in order.iter_mut().zip(keyed) {
        *slot = index;
    }
}

/// Builds the floor plate: one quad on `z = 0` across the square the grid draws.
///
/// The plate is the surface the ground shadow falls on, so it is the one piece of the frame that is
/// neither lit nor a body: its colour arrives in the vertex colour, and the fragment shader mixes
/// the shadow into it. It writes no depth, so a body that stands under the floor draws over the
/// plate and stays visible while the shadow still falls on the floor (U108).
///
/// The corners are the grid's own square so the two never disagree, and the winding runs
/// counter-clockwise seen from `+Z` so a view from below culls the plate.
pub(crate) fn floor_vertices(extent_mm: f64, color: [f32; 4], z: f32) -> Vec<MeshVertex> {
    if !extent_mm.is_finite() || extent_mm <= 0.0 || !color.iter().all(|channel| channel.is_finite()) {
        return Vec::new();
    }
    let extent = extent_mm as f32;
    FLOOR_CORNERS
        .iter()
        .map(|(x, y)| MeshVertex { position: [x * extent, y * extent, z], normal: [0.0, 0.0, 1.0], color })
        .collect()
}

/// The floor plate's index list, in the winding [`floor_vertices`] builds.
pub(crate) fn floor_indices() -> [u32; 6] {
    FLOOR_INDICES
}

/// Flattens every frame polyline into one line-list vertex buffer.
///
/// Points are transformed into world space here, the same way a drawable's mesh is. A chain that
/// names no colour of its own is drawn in `line_ink`, the frame's own ink, so a theme switch
/// repaints it without rebuilding the frame. A malformed chain is an error instead of a silently
/// missing path, so the shell can report it.
pub(crate) fn polyline_vertices(polylines: &[Polyline], line_ink: [f32; 4]) -> Result<Vec<MeshVertex>, RenderError> {
    let mut vertices = Vec::new();
    for (index, polyline) in polylines.iter().enumerate() {
        push_polyline_vertices(index, polyline, line_ink, &mut vertices)?;
    }
    Ok(vertices)
}

/// Flattens the product envelopes into one dashed line list in world space.
///
/// Each envelope is the space its footprint reserves: the outline dashed on the base plane, the same
/// outline dashed at the height, and one dashed vertical at each corner of the shape. A line is not a
/// body, so the chain is dashed and the dashes are the renderer's promise that this space is
/// reserved, never a solid (ADR 0100, ADR 0159). The state chooses the ink: active for the open
/// product, inactive for a closed empty one, and nothing at all for a closed product whose parts
/// speak for themselves.
///
/// A malformed outline or transform is a [`RenderError`] naming the offender, so the shell can report
/// it; the vertex budget is checked before the dashes are pushed. The list is one flat buffer drawn
/// with the line pipeline, which writes no depth.
pub(crate) fn product_envelope_vertices(
    envelopes: &[ProductEnvelope],
    active: [f32; 4],
    inactive: [f32; 4],
) -> Result<Vec<MeshVertex>, RenderError> {
    let mut vertices = Vec::new();
    for (index, envelope) in envelopes.iter().enumerate() {
        push_product_envelope_vertices(index, envelope, active, inactive, &mut vertices)?;
    }
    Ok(vertices)
}

/// Appends one product envelope as dashed line-list vertices in world space.
fn push_product_envelope_vertices(
    index: usize,
    envelope: &ProductEnvelope,
    active: [f32; 4],
    inactive: [f32; 4],
    vertices: &mut Vec<MeshVertex>,
) -> Result<(), RenderError> {
    let state_color = match envelope.state {
        ProductEnvelopeState::Open => active,
        ProductEnvelopeState::ClosedEmpty => inactive,
        ProductEnvelopeState::ClosedWithParts => return Ok(()),
    };
    // A pick marks the envelope's own lines with the selection ink (X162); an unmarked frame keeps
    // the active or inactive ink its state names.
    let color = envelope.color.unwrap_or(state_color);
    let Some((min, max)) = envelope.local_bounds() else {
        return Err(RenderError::InvalidProductEnvelope { index });
    };
    if !envelope.world_transform.is_finite() {
        return Err(RenderError::InvalidProductEnvelope { index });
    }
    let color = sanitize_color(color);
    let longest = (max - min).max_element();
    let cycle = (longest / ENVELOPE_CYCLES_PER_SIDE).max(MIN_ENVELOPE_DASH_MM);
    let dash = cycle * ENVELOPE_DASH_DUTY;
    let capacity = envelope_vertex_count(envelope, cycle);
    if vertices.len().saturating_add(capacity) > MAX_VERTICES {
        return Err(RenderError::ProductEnvelopeTooLarge { index });
    }
    let outline = envelope.outline.iter().copied().collect::<Vec<_>>();
    let mut edges = Vec::with_capacity(outline.len());
    for (position, point) in outline.iter().enumerate() {
        let Some(next) = outline.get((position + 1) % outline.len()) else {
            continue;
        };
        edges.push((*point, *next));
    }
    for height in [0.0, envelope.height] {
        for (start, end) in &edges {
            let start = envelope.world_transform.transform_point3(DVec3::new(start.x, start.y, height));
            let end = envelope.world_transform.transform_point3(DVec3::new(end.x, end.y, height));
            if !start.is_finite() || !end.is_finite() {
                return Err(RenderError::InvalidProductEnvelope { index });
            }
            push_dashes(vertices, start, end, cycle, dash, color);
        }
    }
    for corner in envelope.corners.iter() {
        let base = envelope.world_transform.transform_point3(DVec3::new(corner.x, corner.y, 0.0));
        let top = envelope.world_transform.transform_point3(DVec3::new(corner.x, corner.y, envelope.height));
        if !base.is_finite() || !top.is_finite() {
            return Err(RenderError::InvalidProductEnvelope { index });
        }
        push_dashes(vertices, base, top, cycle, dash, color);
    }
    Ok(())
}

/// How many line-list vertices the dashes of one envelope need, so the budget precedes the walk.
fn envelope_vertex_count(envelope: &ProductEnvelope, cycle: f64) -> usize {
    let dashes = |length: f64| -> usize {
        if !length.is_finite() || length <= 0.0 {
            return 0;
        }
        let count = (length / cycle).ceil().max(1.0) as usize;
        count.saturating_mul(2)
    };
    let outline = &envelope.outline;
    let mut total = 0usize;
    for (position, point) in outline.iter().enumerate() {
        let Some(next) = outline.get((position + 1) % outline.len()) else {
            continue;
        };
        total = total.saturating_add(dashes(point.distance(*next)));
    }
    // The base and the top ring of the same outline.
    total = total.saturating_mul(2);
    total = total.saturating_add(dashes(envelope.height).saturating_mul(envelope.corners.len()));
    total
}

/// Pushes one edge as dashes: a painted run, a gap, and so on to the end of the edge.
fn push_dashes(vertices: &mut Vec<MeshVertex>, start: DVec3, end: DVec3, cycle: f64, dash: f64, color: [f32; 4]) {
    let length = start.distance(end);
    if !length.is_finite() || length <= 0.0 {
        return;
    }
    let direction = (end - start) / length;
    let mut along = 0.0;
    while along < length && vertices.len().saturating_add(2) <= MAX_VERTICES {
        let dash_end = (along + dash).min(length);
        let a = start + direction * along;
        let b = start + direction * dash_end;
        if a.is_finite() && b.is_finite() {
            push_line(vertices, [a.x, a.y, a.z], [b.x, b.y, b.z], color);
        }
        along += cycle;
    }
}

/// Appends one polyline as pairs of line-list vertices in world space.
fn push_polyline_vertices(
    index: usize,
    polyline: &Polyline,
    line_ink: [f32; 4],
    vertices: &mut Vec<MeshVertex>,
) -> Result<(), RenderError> {
    let point_count = polyline.points.len();
    if point_count < 2 {
        return Err(RenderError::EmptyPolyline { index });
    }
    let needed = (point_count - 1).checked_mul(2).ok_or(RenderError::PolylineTooLarge { index })?;
    let total = vertices.len().checked_add(needed).ok_or(RenderError::PolylineTooLarge { index })?;
    if total > MAX_VERTICES {
        return Err(RenderError::PolylineTooLarge { index });
    }
    if !polyline.world_transform.is_finite() || polyline.points.iter().any(|point| !point.is_finite()) {
        return Err(RenderError::InvalidPolyline { index });
    }
    let color = sanitize_color(polyline.drawn_color(line_ink));
    let mut previous = None;
    for point in polyline.points.iter() {
        let world = polyline.world_transform.transform_point3(*point);
        if !world.is_finite() {
            return Err(RenderError::InvalidPolyline { index });
        }
        let position = to_array(world);
        if let Some(previous) = previous {
            vertices.push(MeshVertex { position: previous, normal: [0.0, 0.0, 1.0], color });
            vertices.push(MeshVertex { position, normal: [0.0, 0.0, 1.0], color });
        }
        previous = Some(position);
    }
    Ok(())
}

/// Converts a local mesh into world-space vertices and indices.
///
/// A mesh without normals is expanded into flat-shaded triangles. The fallback matters because
/// the geometry port allows normals to be absent; panels normally arrive with per-face normals.
pub(crate) fn world_vertices(
    index: usize,
    mesh: &MeshData,
    transform: DMat4,
    color: [f32; 4],
    emission: [f32; 4],
    faced: Option<Faced<'_>>,
) -> Result<(Vec<FaceVertex>, Vec<u32>), RenderError> {
    if mesh.positions.is_empty() || mesh.indices.is_empty() || !mesh.indices.len().is_multiple_of(3) {
        return Err(RenderError::EmptyMesh { index });
    }
    if mesh.positions.len() > MAX_VERTICES {
        return Err(RenderError::MeshTooLarge { index });
    }
    if !transform.is_finite()
        || mesh.positions.iter().flatten().any(|value| !value.is_finite())
        || mesh.normals.iter().flatten().any(|value| !value.is_finite())
        || (!mesh.normals.is_empty() && mesh.normals.len() != mesh.positions.len())
    {
        return Err(RenderError::InvalidMesh { index });
    }
    let vertex_count = u32::try_from(mesh.positions.len()).map_err(|_| RenderError::MeshTooLarge { index })?;
    if mesh.indices.iter().any(|vertex| *vertex >= vertex_count) {
        return Err(RenderError::InvalidMesh { index });
    }
    let color = sanitize_color(color);
    let emission = sanitize_emission(emission);

    if mesh.normals.is_empty() {
        return flat_vertices(index, mesh, transform, color, emission, faced);
    }

    let mut vertices = Vec::with_capacity(mesh.positions.len());
    for (position, normal) in mesh.positions.iter().zip(&mesh.normals) {
        let local = vector(*position);
        let local_normal = vector(*normal);
        let position = transform.transform_point3(local);
        if !position.is_finite() {
            return Err(RenderError::InvalidMesh { index });
        }
        let normal = transform.transform_vector3(local_normal).try_normalize().unwrap_or(DVec3::Z);
        vertices.push(FaceVertex {
            position: to_array(position),
            normal: to_array(normal),
            color,
            emission,
            uv: face_uv(faced, local, local_normal),
        });
    }
    Ok((vertices, mesh.indices.clone()))
}

fn flat_vertices(
    index: usize,
    mesh: &MeshData,
    transform: DMat4,
    color: [f32; 4],
    emission: [f32; 4],
    faced: Option<Faced<'_>>,
) -> Result<(Vec<FaceVertex>, Vec<u32>), RenderError> {
    let triangle_count = mesh.indices.len() / 3;
    let capacity = triangle_count.checked_mul(3).ok_or(RenderError::MeshTooLarge { index })?;
    if capacity > MAX_VERTICES {
        return Err(RenderError::MeshTooLarge { index });
    }
    let mut vertices = Vec::with_capacity(capacity);
    let mut indices = Vec::with_capacity(capacity);
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let a = position_at(mesh, triangle[0]);
        let b = position_at(mesh, triangle[1]);
        let c = position_at(mesh, triangle[2]);
        let (Some(a), Some(b), Some(c)) = (a, b, c) else {
            return Err(RenderError::InvalidMesh { index });
        };
        let (a_local, b_local, c_local) = (a, b, c);
        let a = transform.transform_point3(a);
        let b = transform.transform_point3(b);
        let c = transform.transform_point3(c);
        if !a.is_finite() || !b.is_finite() || !c.is_finite() {
            return Err(RenderError::InvalidMesh { index });
        }
        let local_normal = (b_local - a_local).cross(c_local - a_local).try_normalize().unwrap_or(DVec3::Z);
        let normal = (b - a).cross(c - a).try_normalize().unwrap_or(DVec3::Z);
        let base = u32::try_from(vertices.len()).map_err(|_| RenderError::MeshTooLarge { index })?;
        for (position, local) in [(a, a_local), (b, b_local), (c, c_local)] {
            vertices.push(FaceVertex {
                position: to_array(position),
                normal: to_array(normal),
                color,
                emission,
                uv: face_uv(faced, local, local_normal),
            });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2]);
    }
    Ok((vertices, indices))
}

/// The texture coordinate of a point in the drawable's own frame, or the origin of the picture.
///
/// A drawable with no decor is sampled at one place, which the white texel it is bound to answers
/// with the same value everywhere: the fragment multiplies its colour by that texel and the picture
/// changes nothing. Keeping the coordinate finite is what a shader requires; the projection itself
/// belongs to [`Decor::uv`], where the grain, the size and the node's own placement live (Y15).
fn face_uv(faced: Option<Faced<'_>>, local: DVec3, normal: DVec3) -> [f32; 2] {
    match faced {
        Some(faced) => faced.uv3(local, normal),
        None => [0.0, 0.0],
    }
}

fn position_at(mesh: &MeshData, index: u32) -> Option<DVec3> {
    let position = mesh.positions.get(index as usize)?;
    Some(vector(*position))
}

pub(crate) fn grid_vertices(grid: &Grid) -> Vec<MeshVertex> {
    if !grid.visible {
        return Vec::new();
    }
    let spacing = if grid.spacing_mm.is_finite() && grid.spacing_mm >= 1.0 {
        grid.spacing_mm.min(scene::MAX_DISTANCE_MM)
    } else {
        100.0
    };
    let requested_extent =
        if grid.extent_mm.is_finite() { grid.extent_mm.clamp(spacing, scene::MAX_DISTANCE_MM) } else { 5000.0 };
    let divisions = ((requested_extent / spacing).floor() as i64).clamp(0, MAX_GRID_DIVISIONS);
    let extent = divisions as f64 * spacing;
    let major_every = i64::from(grid.major_every.max(1));
    let mut vertices = Vec::with_capacity((2 * divisions as usize + 1) * 4);

    // The inks keep their hue and lose opacity, so the grid fades into the floor plate instead of
    // changing colour (the display strength, U107).
    let strength = if grid.ink_strength.is_finite() { grid.ink_strength.clamp(0.0, 1.0) } else { 1.0 };
    let ink = |color: [f32; 4]| {
        let mut color = sanitize_color(color);
        color[3] *= strength;
        color
    };
    for step in -divisions..=divisions {
        let offset = step as f64 * spacing;
        let x_color = if step == 0 {
            ink(grid.axis_x_color)
        } else if step % major_every == 0 {
            ink(grid.major_color)
        } else {
            ink(grid.minor_color)
        };
        let y_color = if step == 0 {
            ink(grid.axis_y_color)
        } else if step % major_every == 0 {
            ink(grid.major_color)
        } else {
            ink(grid.minor_color)
        };
        // Lift the grid a fraction of a millimetre above the floor so a panel resting at z = 0
        // does not z-fight with it.
        push_line(&mut vertices, [-extent, offset, 0.02], [extent, offset, 0.02], x_color);
        push_line(&mut vertices, [offset, -extent, 0.02], [offset, extent, 0.02], y_color);
    }

    vertices
}

fn push_line(vertices: &mut Vec<MeshVertex>, start: [f64; 3], end: [f64; 3], color: [f32; 4]) {
    for point in [start, end] {
        vertices.push(MeshVertex {
            position: [point[0] as f32, point[1] as f32, point[2] as f32],
            normal: [0.0, 0.0, 1.0],
            color,
        });
    }
}

fn vector(value: [f32; 3]) -> DVec3 {
    DVec3::new(f64::from(value[0]), f64::from(value[1]), f64::from(value[2]))
}

fn to_array(value: DVec3) -> [f32; 3] {
    [value.x as f32, value.y as f32, value.z as f32]
}

pub(crate) fn sanitize_color(color: [f32; 4]) -> [f32; 4] {
    if color.iter().all(|component| component.is_finite()) { color } else { [0.8, 0.8, 0.8, 1.0] }
}
