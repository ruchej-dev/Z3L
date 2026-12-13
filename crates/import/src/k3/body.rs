//! A block of records as one body: its sub-meshes welded along their seams, then triangulated.
//!
//! A part is not one record. A hinge is 120 sub-meshes, and each of them ends where the next begins:
//! the boundary side of one carries a reference to the record that owns the matching boundary side,
//! and the two are welded there — and only there. Welding by coincident position instead would join
//! two surfaces that merely touch, which is what a fillet between two plates looks like, and it would
//! close a shell the shop meant to keep open.
//!
//! The seams are references, so they are proved before they are used: a side that names a record the
//! block does not hold, and a side whose partner is missing, are refusals. A reference says *which
//! record* answers, and the corners say which of its sides: the nearest one wins, because two
//! contacts between the same pair of records can stand a micrometre apart in the file's own rounding
//! (ADR 0288). An open shell keeps its open boundary — nothing here caps a hole the source left open.
//!
//! The welded surface is also where a body's shape is measured: [`fitted`] answers the box, the ball
//! or the cone its own triangles are, so the shell can create the shape from numbers instead of
//! carrying a triangle soup (K15, ADR 0270).

use std::collections::HashMap;

use model::Mesh;
use units::Length;

use crate::error::ImportError;
use crate::k3::{Block, MeshRecord, face, malformed, topology};
use crate::plan::PlannedSolid;

/// Two seam ends closer than this are the same corner, in millimetres, before the coordinates' own
/// size is taken into account.
const SEAM_TOLERANCE: f64 = 1.0e-6;

/// The share of a corner's own coordinates a seam's rounding may move it by.
///
/// The file computes a seam through a chain of transforms and rounds the result, so the same corner
/// of two records is not bit-equal: the 8.0 kitchen's worst pair stands 5.0e-4 mm apart on a corner
/// 119 mm out, while every other measured file is exact to 1e-13 (K27). Five parts in a million of
/// the coordinate is twenty times that error and well under the gap between two real contacts.
const SEAM_ROUNDING: f64 = 5.0e-6;

/// The highest bit of a seam reference: the rest of the word is the neighbour's block-local id.
const SEAM_BIT: u16 = 0x7fff;

/// One block, welded and triangulated: the body the document stores.
pub struct Body {
    /// The surface, in the document's micrometres and the block's own frame.
    pub(crate) mesh: Mesh,
    /// How many mutual seams the weld joined.
    pub(crate) seams: usize,
}

impl Body {
    /// The surface, in the document's micrometres and the block's own frame.
    pub const fn mesh(&self) -> &Mesh {
        &self.mesh
    }

    /// How many mutual seams the weld joined.
    pub const fn seams(&self) -> usize {
        self.seams
    }
}

/// A body whose surface is a shape the editor builds from numbers, and where that shape's frame is.
pub(crate) struct Fitted {
    /// The shape the surface states, in the document's micrometres.
    pub(crate) shape: PlannedSolid,
    /// Where the shape's creation frame stands in the measured surface's own frame: a box's base
    /// corner, a ball's centre, a cone's base circle centre (K15).
    pub(crate) at: [Length; 3],
}

/// How far a face's normal may lean off the axis it belongs to, as the sine of the angle.
///
/// The rule refuses a box drawn with a two-degree skew, which leans by 0.035; a file's own rounded
/// arithmetic leans by less than a thousandth, so the bound sits between the two.
const AXIS_SINE: f64 = 1.0e-3;

/// How far apart two corners a file states as one plane may stand, in micrometres.
const PLANE_TOLERANCE: i64 = 1;

/// How far a face's triangles may fall short of covering it, as a share of its own area.
///
/// A hole in a face leaves it short and two overlapping triangles overshoot it, so the share is the
/// measurement's own noise, not a tolerance a shop ranges over.
const COVERAGE: f64 = 1.0e-3;

/// How far a corner or a face may stand off the circle a body states, in micrometres.
///
/// A corner is stored in whole micrometres, so a point on a circle is up to one out, and the centre
/// and the radius the measurement derives are each rounded by half of one.
const CIRCLE_TOLERANCE: f64 = 3.0;

/// How close to the centre a ball's own face may pass, as a share of its radius.
///
/// A ball read as triangles is inscribed, so its faces are chords that stand inside the surface: eight
/// longitudes and two bands put the shallowest at 0.68 of the radius, while a bore driven through the
/// ball meets it at the bore's own radius, far nearer than this.
const BALL_FACE_SHARE: f64 = 0.4;

/// Measures the shape a welded body's surface is, or answers `None` when it is no shape we build.
///
/// This is the rule of ADR 0270, and the reason it is a measurement: a body becomes a primitive only
/// when its own triangles are that primitive's surface, compared at the document's tolerance. A box
/// drawn with a two-degree skew is not this editor's box and a ball with a bore through it is not a
/// ball, so both stay the meshes they are. Every number here is the document's own micrometre, in the
/// frame the surface was welded in, so a measurement is a parameter.
pub(crate) fn fitted(mesh: &Mesh) -> Option<Fitted> {
    cuboid(mesh).or_else(|| sphere(mesh)).or_else(|| cone(mesh))
}

/// The plane one triangle of a box lies in: which axis it is square to, which of the box's two faces
/// it is, and its area.
struct Plane {
    axis: usize,
    side: usize,
    area: f64,
}

/// A box: six axis-aligned planes that cover the body's own box, and no triangle off them.
///
/// The two numbers that decide it are the surface's own: a triangle is on the box only when one of
/// its three axes is the plane all three corners share and its normal is that axis, and a face counts
/// as covered only when its triangles add up to its own area. A hole, an inner wall, a lean or a
/// second surface therefore leaves a plane short or puts a triangle outside, and both are refusals.
fn cuboid(mesh: &Mesh) -> Option<Fitted> {
    let (min, max) = mesh.bounds_micrometres();
    let mut sides = [Length::ZERO; 3];
    for (axis, side) in sides.iter_mut().enumerate() {
        let extent = max.get(axis)?.checked_sub(*min.get(axis)?)?;
        *side = Length::from_micrometres(extent);
        if !box_side(*side) {
            return None;
        }
    }
    let mut covered = [[0.0f64; 2]; 3];
    for face in mesh.faces() {
        let mut corners = Vec::with_capacity(face.len());
        for index in face {
            corners.push(mesh.positions().get(*index as usize).copied()?);
        }
        // A face is fanned from its first corner, which is exact for the plane a box's face lies in.
        for index in 2..corners.len() {
            let plane = plane([*corners.first()?, *corners.get(1)?, *corners.get(index)?], min, max)?;
            *covered.get_mut(plane.axis)?.get_mut(plane.side)? += plane.area;
        }
    }
    for (axis, faces) in covered.iter().enumerate() {
        let across = sides.get((axis + 1) % 3)?.micrometres() as f64;
        let along = sides.get((axis + 2) % 3)?.micrometres() as f64;
        let area = across * along;
        for cover in faces {
            if (cover - area).abs() > COVERAGE * area {
                return None;
            }
        }
    }
    Some(Fitted {
        shape: PlannedSolid::Cuboid { width: sides[0], depth: sides[1], height: sides[2] },
        at: [min[0], min[1], min[2]].map(Length::from_micrometres),
    })
}

/// The plane one triangle lies in, or `None` when it is off the box's own surface.
fn plane(corners: [[Length; 3]; 3], min: [i64; 3], max: [i64; 3]) -> Option<Plane> {
    let [a, b, c] = corners.map(|corner| corner.map(|length| length.micrometres() as f64));
    let normal = cross(subtract(b, a), subtract(c, a));
    let length = norm(normal);
    if !length.is_finite() || length <= 0.0 {
        return None;
    }
    // The axis the normal leans on most, and how far off it the normal stands, as a sine.
    let axis = (0..3).max_by(|left, right| normal[*left].abs().total_cmp(&normal[*right].abs()))?;
    let along = normal.get(axis)?.abs();
    if (length * length - along * along).max(0.0).sqrt() > AXIS_SINE * length {
        return None;
    }
    // Every corner must stand in the one plane the axis names, and that plane must be a face of the
    // box the vertices occupy.
    let mut at: Option<i64> = None;
    for corner in corners {
        let value = corner.get(axis)?.micrometres();
        if at.is_some_and(|at| (value - at).abs() > PLANE_TOLERANCE) {
            return None;
        }
        at = Some(value);
    }
    let at = at?;
    let low = *min.get(axis)?;
    let high = *max.get(axis)?;
    let side = if (at - low).abs() <= PLANE_TOLERANCE {
        0
    } else if (at - high).abs() <= PLANE_TOLERANCE {
        1
    } else {
        return None;
    };
    Some(Plane { axis, side, area: length / 2.0 })
}

/// A ball: three equal diameters, every corner on the sphere, every face near it, and no opening.
fn sphere(mesh: &Mesh) -> Option<Fitted> {
    let (min, max) = mesh.bounds_micrometres();
    let mut extents = [0i64; 3];
    for (axis, extent) in extents.iter_mut().enumerate() {
        *extent = max.get(axis)?.checked_sub(*min.get(axis)?)?;
    }
    // A ball's three diameters are one number. A hemisphere's or a cut ball's are not, and neither is
    // an ellipsoid's, which is what a scaled ball would be.
    if extents.iter().any(|extent| (*extent - extents[0]).abs() > PLANE_TOLERANCE.saturating_mul(2)) {
        return None;
    }
    let radius = Length::from_micrometres(extents[0] / 2);
    if !primitive_length(radius) {
        return None;
    }
    let centre = [midpoint(min[0], max[0]), midpoint(min[1], max[1]), midpoint(min[2], max[2])];
    let want = radius.micrometres() as f64;
    for position in mesh.positions() {
        if (apart(*position, centre) - want).abs() > CIRCLE_TOLERANCE {
            return None;
        }
    }
    // The way the first face points: a block's winding is its own, so the sign is read rather than
    // assumed, and every other face of the ball must agree with it.
    let mut facing = 0.0f64;
    for face in mesh.faces() {
        let mut corners = Vec::with_capacity(face.len());
        for index in face {
            corners.push(mesh.positions().get(*index as usize).copied()?);
        }
        for index in 2..corners.len() {
            let side = face_side([*corners.first()?, *corners.get(1)?, *corners.get(index)?], centre)?;
            // Every face of a ball stands at its radius from the centre and points the same way as the
            // others: a face nearer the centre is a wall inside the ball — the bore of a bead — and a
            // face that points the other way is a surface the ball does not have.
            if side.abs() < BALL_FACE_SHARE * want || (facing != 0.0 && side.signum() != facing) {
                return None;
            }
            facing = side.signum();
        }
    }
    closed(mesh)
        .then_some(())
        .map(|()| Fitted { shape: PlannedSolid::Sphere { radius }, at: centre.map(Length::from_micrometres) })
}

/// A cone: every corner on its base circle or its top one, the two of different radii, and no opening.
///
/// The axis is the node's own `+Z`, which is the axis the command builds along: a cone the block turned
/// inside its own frame stays the mesh it is. A surface whose two circles are one radius is a cylinder,
/// and no command here builds one (`plan/debt.md`, `[import]`).
fn cone(mesh: &Mesh) -> Option<Fitted> {
    let (min, max) = mesh.bounds_micrometres();
    let height = Length::from_micrometres(max.get(2)?.checked_sub(*min.get(2)?)?);
    if !primitive_length(height) {
        return None;
    }
    let low = *min.get(2)?;
    let high = *max.get(2)?;
    let centre = [midpoint(min[0], max[0]), midpoint(min[1], max[1])];
    // Each circle's radius is the widest corner standing in its own plane; the second pass then proves
    // that every corner is on that circle or on the axis, which is where a cap's own centre stands.
    let radius_at = |position: &[Length; 3]| -> Option<f64> {
        let z = position.get(2)?.micrometres();
        if (z - low).abs() <= PLANE_TOLERANCE || (z - high).abs() <= PLANE_TOLERANCE {
            Some(apart_flat(*position, centre))
        } else {
            None
        }
    };
    // Each circle's radius is the mean of the corners standing in its own plane — the widest would take
    // the file's own rounding up and never down — and the second pass proves every corner is on that
    // circle or on the axis, which is where a cap's own centre stands.
    let mut sums = [0.0f64; 2];
    let mut counts = [0u32; 2];
    for position in mesh.positions() {
        let radius = radius_at(position)?;
        // A corner on the axis states no radius: a cap's fan is drawn from it, and a sharp cone's apex
        // is one.
        if radius <= CIRCLE_TOLERANCE {
            continue;
        }
        let at = if position.get(2)?.micrometres() - low <= PLANE_TOLERANCE { 0 } else { 1 };
        if let Some(slot) = sums.get_mut(at) {
            *slot += radius;
        }
        if let Some(slot) = counts.get_mut(at) {
            *slot = slot.saturating_add(1);
        }
    }
    let mean = |at: usize| -> Option<f64> {
        let count = counts.get(at).copied()?;
        Some(sums.get(at).copied().unwrap_or_default() / f64::from(count.max(1)))
    };
    let (base, top) = (mean(0)?, mean(1)?);
    for position in mesh.positions() {
        let radius = radius_at(position)?;
        let want = if position.get(2)?.micrometres() - low <= PLANE_TOLERANCE { base } else { top };
        if radius > CIRCLE_TOLERANCE && (radius - want).abs() > CIRCLE_TOLERANCE {
            return None;
        }
    }
    // Two circles of one radius are a cylinder, which this editor has no shape for. An apex is the
    // sharp cone, whose top radius is the command's own zero.
    if top > CIRCLE_TOLERANCE && (base - top).abs() <= CIRCLE_TOLERANCE {
        return None;
    }
    let base_radius = crate::scale::micrometres(base, 1.0).ok()?;
    let top_radius = if top <= CIRCLE_TOLERANCE { Length::ZERO } else { crate::scale::micrometres(top, 1.0).ok()? };
    if !primitive_length(base_radius) || !(top_radius.is_zero() || primitive_length(top_radius)) {
        return None;
    }
    closed(mesh).then_some(()).map(|()| Fitted {
        shape: PlannedSolid::Cone { base_radius, top_radius, height },
        at: [Length::from_micrometres(centre[0]), Length::from_micrometres(centre[1]), Length::from_micrometres(low)],
    })
}

/// Whether a box's side is one the box command stores.
fn box_side(side: Length) -> bool {
    side.is_positive() && side.micrometres() <= model::MAX_CONTOUR_COORDINATE.micrometres()
}

/// Whether a curved solid's number is one the primitive command stores.
fn primitive_length(value: Length) -> bool {
    value >= model::MIN_PRIMITIVE_SIZE && value <= model::MAX_PRIMITIVE_SIZE
}

/// Whether every edge of the surface is in exactly two of its faces.
///
/// A ball or a cone read as triangles is a closed shell; one with a hole cut into it is not, and a
/// primitive has no field for the hole. A block whose records met without a seam names different
/// corners at one point and answers `false` here — the weld is what makes the shell closed, and it is
/// the only place the file says two surfaces meet.
fn closed(mesh: &Mesh) -> bool {
    let mut edges: HashMap<(u32, u32), u32> = HashMap::with_capacity(mesh.faces().len().saturating_mul(3));
    for face in mesh.faces() {
        let count = face.len();
        if count < 3 {
            return false;
        }
        for index in 0..count {
            let Some(from) = face.get(index).copied() else { return false };
            let Some(to) = face.get((index + 1) % count).copied() else { return false };
            if from == to {
                return false;
            }
            let edge = (from.min(to), from.max(to));
            *edges.entry(edge).or_default() = edges.get(&edge).copied().unwrap_or_default().saturating_add(1);
        }
    }
    !edges.is_empty() && edges.values().all(|count| *count == 2)
}

/// The midpoint of two corners, rounded to the document's micrometre.
fn midpoint(low: i64, high: i64) -> i64 {
    low.saturating_add(high) / 2
}

/// The distance from one corner to a centre, in micrometres.
fn apart(position: [Length; 3], centre: [i64; 3]) -> f64 {
    let mut sum = 0.0f64;
    for (axis, length) in position.iter().enumerate() {
        let delta = length.micrometres() as f64 - centre.get(axis).copied().unwrap_or_default() as f64;
        sum += delta * delta;
    }
    sum.sqrt()
}

/// The distance from one corner to a centre across the plane a cone's circles lie in, in micrometres.
fn apart_flat(position: [Length; 3], centre: [i64; 2]) -> f64 {
    let mut sum = 0.0f64;
    for (axis, length) in position.iter().take(2).enumerate() {
        let delta = length.micrometres() as f64 - centre.get(axis).copied().unwrap_or_default() as f64;
        sum += delta * delta;
    }
    sum.sqrt()
}

/// How far a triangle's own plane passes from a centre and which way it points, in micrometres.
///
/// The answer is positive when the triangle's normal points away from the centre and negative when it
/// points at it, so a wall inside a solid is told from its own surface by the sign alone.
fn face_side(corners: [[Length; 3]; 3], centre: [i64; 3]) -> Option<f64> {
    let [a, b, c] = corners.map(|corner| corner.map(|length| length.micrometres() as f64));
    let normal = cross(subtract(b, a), subtract(c, a));
    let length = norm(normal);
    if !length.is_finite() || length <= 0.0 {
        return None;
    }
    let from_centre = [
        a[0] - centre.first().copied().unwrap_or_default() as f64,
        a[1] - centre.get(1).copied().unwrap_or_default() as f64,
        a[2] - centre.get(2).copied().unwrap_or_default() as f64,
    ];
    Some(dot(normal, from_centre) / length)
}

/// The sum of two corners' differences.
fn subtract(left: [f64; 3], right: [f64; 3]) -> [f64; 3] {
    [left[0] - right[0], left[1] - right[1], left[2] - right[2]]
}

/// The cross product of two vectors.
fn cross(left: [f64; 3], right: [f64; 3]) -> [f64; 3] {
    [
        left[1] * right[2] - left[2] * right[1],
        left[2] * right[0] - left[0] * right[2],
        left[0] * right[1] - left[1] * right[0],
    ]
}

/// The dot product of two vectors.
fn dot(left: [f64; 3], right: [f64; 3]) -> f64 {
    left[0] * right[0] + left[1] * right[1] + left[2] * right[2]
}

/// The length of a vector.
fn norm(vector: [f64; 3]) -> f64 {
    dot(vector, vector).max(0.0).sqrt()
}

/// One external side: the direction it runs in its own record, and whose seam it asks for.
#[derive(Clone, Copy, Debug)]
struct External {
    mesh: usize,
    from: u16,
    to: u16,
    neighbour: u16,
}

/// Builds the one body a prototype block stands for.
pub(crate) fn build(block: &Block) -> Result<Body, ImportError> {
    let records = block.records();
    let starts = offsets(records);
    let mut weld = Weld::new(records.iter().map(|record| record.vertices.len()).sum());
    let seams = join(block, &starts, &mut weld)?;
    let mut builder = Builder::default();
    for (index, record) in records.iter().enumerate() {
        for loops in by_face(record)? {
            for triangle in face::face(record, &loops)? {
                let mut corners = [0u32; 3];
                for (slot, vertex) in corners.iter_mut().zip(triangle) {
                    let root = weld.find(starts[index].saturating_add(vertex as usize));
                    *slot = builder.index(root, record.vertices[vertex as usize])?;
                }
                builder.triangles.push(corners);
            }
        }
    }
    let faces = builder.triangles.into_iter().map(|triangle| triangle.to_vec()).collect();
    let mesh = Mesh::new(builder.positions, faces)?;
    Ok(Body { mesh, seams })
}

/// Where each record's vertices begin in the block's flat vertex list.
fn offsets(records: &[MeshRecord]) -> Vec<usize> {
    let mut starts = Vec::with_capacity(records.len());
    let mut at = 0usize;
    for record in records {
        starts.push(at);
        at = at.saturating_add(record.vertices.len());
    }
    starts
}

/// Every external side of the block, in record order.
fn externals(block: &Block) -> Vec<External> {
    let mut found = Vec::new();
    for (index, record) in block.records().iter().enumerate() {
        for (edge, side) in record.sides.iter().enumerate() {
            let Ok(number) = i16::try_from(edge.saturating_add(1)) else { continue };
            let outer = number.saturating_neg();
            if side.plus == outer {
                found.push(External {
                    mesh: index,
                    from: record.edges[edge].0,
                    to: record.edges[edge].1,
                    neighbour: (side.next_plus as u16) & SEAM_BIT,
                });
            }
            if side.minus == outer {
                found.push(External {
                    mesh: index,
                    from: record.edges[edge].1,
                    to: record.edges[edge].0,
                    neighbour: (side.next_minus as u16) & SEAM_BIT,
                });
            }
        }
    }
    found
}

/// Welds every pair of external sides that name each other, and answers how many pairs it joined.
///
/// The nearest partner wins: a record may answer the same neighbour on two sides a micrometre apart,
/// and refusing that as ambiguous would refuse a real drawing (ADR 0288).
fn join(block: &Block, starts: &[usize], weld: &mut Weld) -> Result<usize, ImportError> {
    let records = block.records();
    let sides = externals(block);
    let mut pairs = 0usize;
    for side in &sides {
        let source = &records[side.mesh];
        let target = block.find(side.neighbour).ok_or_else(|| {
            malformed(source.start, format!("a seam names mesh {} which this block does not hold", side.neighbour))
        })?;
        let other = &records[target];
        let from = source.vertices[side.from as usize];
        let to = source.vertices[side.to as usize];
        let within = seam_tolerance(from, to);
        let mut partner: Option<(&External, f64)> = None;
        for candidate in sides.iter().filter(|candidate| candidate.mesh == target && candidate.neighbour == source.id) {
            let delta =
                corner_delta(from, to, other.vertices[candidate.to as usize], other.vertices[candidate.from as usize]);
            if delta <= within && partner.is_none_or(|(_, best)| delta < best) {
                partner = Some((candidate, delta));
            }
        }
        let Some((partner, _)) = partner else {
            return Err(malformed(
                source.start,
                format!("a seam of mesh {} names mesh {} and no side answers it", source.id, side.neighbour),
            ));
        };
        let near = |vertex: u16| starts[side.mesh].saturating_add(vertex as usize);
        let far = |vertex: u16| starts[partner.mesh].saturating_add(vertex as usize);
        weld.join(near(side.from), far(partner.to));
        weld.join(near(side.to), far(partner.from));
        pairs = pairs.saturating_add(1);
    }
    Ok(pairs / 2)
}

/// How far two faces of one corner are apart, as the widest of their three axes, in millimetres.
///
/// Both ends of the side must agree, so this is the larger of the two ends' deltas.
fn corner_delta(from: [f64; 3], to: [f64; 3], a: [f64; 3], b: [f64; 3]) -> f64 {
    let end = |p: [f64; 3], q: [f64; 3]| (p[0] - q[0]).abs().max((p[1] - q[1]).abs()).max((p[2] - q[2]).abs());
    end(from, a).max(end(to, b))
}

/// How far a seam may stand from the corner it names: the floor, and a share of the coordinates.
fn seam_tolerance(from: [f64; 3], to: [f64; 3]) -> f64 {
    let scale = from.into_iter().chain(to).map(f64::abs).fold(0.0f64, f64::max);
    SEAM_TOLERANCE + SEAM_ROUNDING * scale
}

impl Block {
    /// The record whose block-local id is `id`, and where it sits in storage order.
    fn find(&self, id: u16) -> Option<usize> {
        self.records().iter().position(|record| record.id == id)
    }
}

/// The loops of a record, gathered by the face they belong to, outer first.
pub(crate) fn by_face(record: &MeshRecord) -> Result<Vec<Vec<topology::Loop>>, ImportError> {
    let mut faces: Vec<Vec<topology::Loop>> = Vec::with_capacity(record.faces.len());
    for contour in topology::loops(record)? {
        let index = contour.face.saturating_sub(1);
        if faces.len() <= index {
            faces.resize_with(index.saturating_add(1), Vec::new);
        }
        faces[index].push(contour);
    }
    faces.retain(|face| !face.is_empty());
    Ok(faces)
}

/// The vertices and triangles of one body, as they are gathered.
#[derive(Default)]
struct Builder {
    positions: Vec<[Length; 3]>,
    triangles: Vec<[u32; 3]>,
    seen: HashMap<usize, u32>,
}

impl Builder {
    /// The body's index of one welded corner, adding it the first time it is seen.
    fn index(&mut self, root: usize, position: [f64; 3]) -> Result<u32, ImportError> {
        if let Some(index) = self.seen.get(&root) {
            return Ok(*index);
        }
        let mut converted = [Length::ZERO; 3];
        for (slot, value) in converted.iter_mut().zip(position) {
            *slot = crate::scale::micrometres(value, crate::scale::MICROMETRES_PER_MILLIMETRE)?;
        }
        let index = u32::try_from(self.positions.len())
            .map_err(|_| malformed(0, "a body holds more corners than one index can name"))?;
        self.positions.push(converted);
        self.seen.insert(root, index);
        Ok(index)
    }
}

/// The union-find a block's seams are welded with.
struct Weld {
    parent: Vec<usize>,
}

impl Weld {
    /// A weld over `count` vertices, each its own set.
    fn new(count: usize) -> Self {
        Self { parent: (0..count).collect() }
    }

    /// The representative of `at`.
    fn find(&mut self, at: usize) -> usize {
        let mut root = at;
        while let Some(parent) = self.parent.get(root).copied() {
            if parent == root {
                break;
            }
            root = parent;
        }
        let mut walk = at;
        while let Some(parent) = self.parent.get(walk).copied() {
            if parent == walk {
                break;
            }
            if let Some(slot) = self.parent.get_mut(walk) {
                *slot = root;
            }
            walk = parent;
        }
        root
    }

    /// Joins the sets of two vertices.
    fn join(&mut self, left: usize, right: usize) {
        let left = self.find(left);
        let right = self.find(right);
        if left != right
            && let Some(slot) = self.parent.get_mut(left.max(right))
        {
            *slot = left.min(right);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    /// One point in millimetres as the document stores it.
    fn point(x: f64, y: f64, z: f64) -> [Length; 3] {
        [x, y, z]
            .map(|value| crate::scale::micrometres(value, crate::scale::MICROMETRES_PER_MILLIMETRE).expect("a point"))
    }

    /// One length in millimetres.
    fn length(millimetres: f64) -> Length {
        Length::from_millimetres_f64(millimetres).expect("a length")
    }

    /// A box between two opposite corners, in millimetres.
    fn box_at(low: [f64; 3], high: [f64; 3]) -> Mesh {
        Mesh::cuboid(low.map(length), high.map(length)).expect("a box")
    }

    /// Pushes one ring of corners, counter-clockwise seen from `+Z`, and answers where it starts.
    fn ring_at(positions: &mut Vec<[Length; 3]>, radius: f64, z: f64, segments: usize) -> u32 {
        let start = positions.len() as u32;
        for index in 0..segments {
            let theta = std::f64::consts::TAU * index as f64 / segments as f64;
            positions.push(point(radius * theta.cos(), radius * theta.sin(), z));
        }
        start
    }

    /// The two triangles of the quad between one corner of an upper ring and the corner below it.
    fn quad(faces: &mut Vec<Vec<u32>>, upper: u32, lower: u32, segments: usize, outward: bool) {
        for index in 0..segments {
            let next = (index + 1) % segments;
            let (up, up_next) = (upper + index as u32, upper + next as u32);
            let (low, low_next) = (lower + index as u32, lower + next as u32);
            let triangles = if outward {
                [(up, low, low_next), (up, low_next, up_next)]
            } else {
                [(up, low_next, low), (up, up_next, low_next)]
            };
            for (a, b, c) in triangles {
                faces.push(vec![a, b, c]);
            }
        }
    }

    /// A ball of one radius on the document's origin, as a file tessellates it.
    fn ball(radius: f64, segments: usize, bands: usize) -> Mesh {
        let bands = bands.max(2);
        let rings = bands.saturating_sub(1);
        let mut positions = Vec::new();
        let mut starts = Vec::with_capacity(rings);
        for band in 1..bands {
            let phi = std::f64::consts::PI * band as f64 / bands as f64;
            starts.push(ring_at(&mut positions, radius * phi.sin(), radius * phi.cos(), segments));
        }
        let north = positions.len() as u32;
        positions.push(point(0.0, 0.0, radius));
        let south = positions.len() as u32;
        positions.push(point(0.0, 0.0, -radius));
        let mut faces: Vec<Vec<u32>> = Vec::new();
        for index in 0..segments {
            let next = (index + 1) % segments;
            faces.push(vec![north, index as u32, next as u32]);
        }
        let mut lower = None;
        for start in &starts {
            if let Some(upper) = lower.replace(*start) {
                quad(&mut faces, upper, *start, segments, true);
            }
        }
        let last = starts.last().copied().unwrap_or_default();
        for index in 0..segments {
            let next = (index + 1) % segments;
            faces.push(vec![south, last + next as u32, last + index as u32]);
        }
        Mesh::new(positions, faces).expect("a ball")
    }

    /// A bead: the surface of a ball with a bore driven through its poles, the way a cord-hole is.
    ///
    /// The two polar caps are gone and the two rings they left are joined by the straight wall of the
    /// bore, so every corner is still on the ball and only the wall inside it tells the two apart.
    fn bead(radius: f64, segments: usize, bands: usize) -> Mesh {
        let bands = bands.max(4);
        let mut positions = Vec::new();
        let mut starts = Vec::with_capacity(bands.saturating_sub(1));
        for band in 1..bands {
            let phi = std::f64::consts::PI * band as f64 / bands as f64;
            starts.push(ring_at(&mut positions, radius * phi.sin(), radius * phi.cos(), segments));
        }
        let mut faces: Vec<Vec<u32>> = Vec::new();
        let mut lower = None;
        for start in &starts {
            if let Some(upper) = lower.replace(*start) {
                quad(&mut faces, upper, *start, segments, true);
            }
        }
        // The wall of the bore faces the axis, and that is what makes it not a ball's surface.
        let first = starts.first().copied().unwrap_or_default();
        let last = starts.last().copied().unwrap_or_default();
        quad(&mut faces, first, last, segments, false);
        Mesh::new(positions, faces).expect("a bead")
    }

    /// A cone standing on its base circle at `z = 0`, its axis along `+Z`.
    fn cone(base: f64, top: f64, height: f64, segments: usize) -> Mesh {
        let mut positions = Vec::new();
        let base_ring = ring_at(&mut positions, base, 0.0, segments);
        let top_ring = (top > 0.0).then(|| ring_at(&mut positions, top, height, segments));
        let mut faces: Vec<Vec<u32>> = Vec::new();
        // The base cap faces down and its centre closes the fan.
        let middle = positions.len() as u32;
        positions.push(point(0.0, 0.0, 0.0));
        for index in 0..segments {
            let next = (index + 1) % segments;
            faces.push(vec![middle, base_ring + next as u32, base_ring + index as u32]);
        }
        match top_ring {
            Some(top_ring) => {
                let middle = positions.len() as u32;
                positions.push(point(0.0, 0.0, height));
                for index in 0..segments {
                    let next = (index + 1) % segments;
                    faces.push(vec![middle, top_ring + index as u32, top_ring + next as u32]);
                }
                quad(&mut faces, top_ring, base_ring, segments, true);
            }
            None => {
                let apex = positions.len() as u32;
                positions.push(point(0.0, 0.0, height));
                for index in 0..segments {
                    let next = (index + 1) % segments;
                    faces.push(vec![apex, base_ring + index as u32, base_ring + next as u32]);
                }
            }
        }
        Mesh::new(positions, faces).expect("a cone")
    }

    #[test]
    fn a_box_is_measured_by_its_three_sides_and_its_base_corner() {
        // ADR 0270's own part: a 70 × 483 × 16 plinth, standing away from its frame's origin.
        let fitted = fitted(&box_at([5.0, 3.0, 2.0], [75.0, 486.0, 18.0])).expect("a box");
        assert_eq!(
            fitted.shape,
            PlannedSolid::Cuboid { width: length(70.0), depth: length(483.0), height: length(16.0) },
            "the three sides are the file's own numbers"
        );
        assert_eq!(fitted.at, [length(5.0), length(3.0), length(2.0)], "the box is built from its base corner");
    }

    #[test]
    fn a_box_drawn_with_a_two_degree_skew_is_no_box() {
        // The ruler one clause of the ADR states: the fit is measured, never assumed.
        let mesh = box_at([0.0, 0.0, 0.0], [600.0, 400.0, 300.0]);
        let lean = 300.0 * 2.0f64.to_radians().tan();
        let mut positions = mesh.positions().to_vec();
        for position in &mut positions {
            if position.get(2).map(|value| value.micrometres()) == Some(300_000) {
                position[0] = length(position[0].millimetres_f64() + lean);
            }
        }
        let skewed = Mesh::new(positions, mesh.faces().to_vec()).expect("a skew is still a mesh");
        assert!(fitted(&skewed).is_none(), "two degrees off an axis is the mesh it is");
    }

    #[test]
    fn a_box_missing_a_face_stays_a_mesh() {
        let mesh = box_at([0.0, 0.0, 0.0], [100.0, 100.0, 100.0]);
        let mut faces = mesh.faces().to_vec();
        faces.truncate(faces.len().saturating_sub(1));
        let open = Mesh::new(mesh.positions().to_vec(), faces).expect("an open box");
        assert!(fitted(&open).is_none(), "a surface with a hole is not the box it nearly is");
    }

    #[test]
    fn a_ball_is_measured_by_its_radius_and_its_centre() {
        let fitted = fitted(&ball(20.0, 16, 8)).expect("a ball");
        assert_eq!(fitted.shape, PlannedSolid::Sphere { radius: length(20.0) });
        assert_eq!(fitted.at, [length(0.0), length(0.0), length(0.0)], "a ball is built around its centre");
    }

    #[test]
    fn a_bead_is_no_ball() {
        // Every corner of a bead is still on the ball; the wall of the bore inside it is what makes it
        // not a ball, and a primitive has no field for the bore.
        assert!(fitted(&bead(20.0, 16, 8)).is_none(), "a bore through a ball is not a ball");
    }

    #[test]
    fn a_cone_is_measured_by_its_two_circles() {
        let fitted = fitted(&cone(20.0, 5.0, 30.0, 16)).expect("a cone");
        assert_eq!(
            fitted.shape,
            PlannedSolid::Cone { base_radius: length(20.0), top_radius: length(5.0), height: length(30.0) }
        );
    }

    #[test]
    fn a_sharp_cone_has_no_top_circle() {
        let fitted = fitted(&cone(20.0, 0.0, 30.0, 16)).expect("a sharp cone");
        assert_eq!(
            fitted.shape,
            PlannedSolid::Cone { base_radius: length(20.0), top_radius: Length::ZERO, height: length(30.0) },
            "the apex is the command's own zero, not a ring too small to see"
        );
    }

    #[test]
    fn a_cylinder_is_no_shape_this_editor_builds() {
        assert!(fitted(&cone(10.0, 10.0, 40.0, 16)).is_none(), "a cylinder stays the mesh it is (K15)");
    }

    #[test]
    fn a_cone_turned_in_its_own_frame_stays_a_mesh() {
        // The command builds a cone along the node's own `+Z`, so a cone the block turned is no cone
        // this editor can carry.
        let mesh = cone(20.0, 5.0, 30.0, 16);
        let mut positions = mesh.positions().to_vec();
        for position in &mut positions {
            let [x, y, z] = position.map(Length::micrometres);
            *position = [x, z, y.saturating_neg()].map(Length::from_micrometres);
        }
        let turned = Mesh::new(positions, mesh.faces().to_vec()).expect("a turn is still a mesh");
        assert!(fitted(&turned).is_none());
    }
}
