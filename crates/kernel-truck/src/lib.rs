//! `truck` adapter for the Z3L geometry kernel port.
//!
//! This is the only crate allowed to depend on the third-party geometry engine. The rest of the
//! workspace sees only `kernel` types and traits. Every call into `truck` is wrapped
//! in a panic guard: a kernel bug must become a typed error, never a crashed application.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

use geom::{DVec3, Frame, MeshData};
use kernel::{
    BodyId, BooleanOp, CoonsBoundary, KernelError, Loft, LoftContinuity, LoftContour, LoftOptions, LoftSurfaces,
    Measure, MeshBody, NurbsSurface, Profile, Result, SolidKernel, Sweep, TessOptions, loft_mesh, sweep_mesh,
};
use truck_meshalgo::prelude::{MeshedShape, PolygonMesh, RobustMeshableShape, StandardVertex};
use truck_modeling as tm;
use truck_modeling::builder;

mod coplanar;
mod face_merge;
mod loft_nurbs;
mod predicates;
mod reparam;
mod rmf;
mod sweep_nurbs;
mod tolerance;

/// Maximum coordinate we accept from a caller, in millimetres (ten kilometres).
const MAX_COORDINATE: f64 = 1.0e7;

/// A solid geometry kernel backed by `truck`.
///
/// Bodies are owned by the kernel and addressed by [`BodyId`]. A body is consumed when it takes
/// part in a boolean operation; callers must use the returned handle from then on.
#[derive(Default)]
pub struct TruckKernel {
    /// Slot storage. Slots are never reused, so a stale handle cannot address a newer body.
    bodies: Vec<Option<tm::Solid>>,
}

impl TruckKernel {
    /// Creates an empty kernel.
    pub fn new() -> TruckKernel {
        TruckKernel::default()
    }

    /// Number of live bodies, for tests and diagnostics.
    pub fn body_count(&self) -> usize {
        self.bodies.iter().filter(|slot| slot.is_some()).count()
    }

    fn store(&mut self, solid: tm::Solid) -> Result<BodyId> {
        let index = u32::try_from(self.bodies.len()).map_err(|_| KernelError::Failed("body table overflow".into()))?;
        self.bodies.push(Some(solid));
        Ok(BodyId::from_raw(index))
    }

    fn body(&self, id: BodyId) -> Result<&tm::Solid> {
        self.bodies
            .get(id.index() as usize)
            .and_then(Option::as_ref)
            .ok_or_else(|| KernelError::InvalidInput(format!("unknown or consumed body {}", id.index())))
    }

    fn take_body(&mut self, id: BodyId) -> Result<tm::Solid> {
        self.bodies
            .get_mut(id.index() as usize)
            .and_then(Option::take)
            .ok_or_else(|| KernelError::InvalidInput(format!("unknown or consumed body {}", id.index())))
    }

    fn polygon(&self, id: BodyId, tolerance: f64) -> Result<PolygonMesh> {
        if !tolerance.is_finite() || tolerance < tolerance::MIN_TESSELLATION_TOLERANCE {
            return Err(KernelError::InvalidInput(format!(
                "tessellation deflection must be at least {} mm",
                tolerance::MIN_TESSELLATION_TOLERANCE
            )));
        }
        let solid = self.body(id)?;
        let coordinate = tolerance::SolidBounds::of(solid).magnitude();
        let effective = tolerance::TolerancePolicy::tessellation(tolerance, coordinate);
        guard("tessellate", || Ok(solid.robust_triangulation(effective).to_polygon()))
    }
}

impl SolidKernel for TruckKernel {
    fn extrude(&mut self, profile: &Profile, frame: &Frame, height: f64) -> Result<BodyId> {
        if !frame.is_orthonormal() {
            return Err(KernelError::InvalidInput("frame axes are not orthonormal".into()));
        }
        if !height.is_finite() || height <= 0.0 || height > MAX_COORDINATE {
            return Err(KernelError::InvalidInput(format!("invalid extrusion height: {height}")));
        }
        // The profile is normalized into closed, correctly wound components before the analytic
        // surfaces and the solid are built, so both read one outline.
        let surfaces = kernel::extrusion_surfaces(profile, frame, height)?;
        let solid = guard("extrude", || extrude_solid(&surfaces, *frame, height))?;
        let solid = guard("merge coplanar faces", || {
            Ok(face_merge::merge_coplanar_faces(&solid, tolerance::TolerancePolicy::for_solid(&solid)))
        })?;
        guard("check solid", || ensure_closed(&solid))?;
        self.store(solid)
    }

    fn boolean(&mut self, op: BooleanOp, target: BodyId, tool: BodyId) -> Result<BodyId> {
        if target == tool {
            return Err(KernelError::InvalidInput("a boolean needs two different bodies".into()));
        }
        let target_solid = self.take_body(target)?;
        let taken_tool = self.take_body(tool)?;
        let policy = tolerance::TolerancePolicy::for_pair(&target_solid, &taken_tool);
        let mut tool_solid = if coplanar::has_coplanar_contact(&target_solid, &taken_tool, policy) {
            coplanar::expand_outward(&taken_tool, policy.perturbation)
        } else {
            taken_tool
        };

        let result = guard("boolean", || {
            let result = match op {
                BooleanOp::Union => truck_shapeops::or(&target_solid, &tool_solid, policy.boolean),
                BooleanOp::Intersection => truck_shapeops::and(&target_solid, &tool_solid, policy.boolean),
                BooleanOp::Difference => {
                    tool_solid.not();
                    truck_shapeops::and(&target_solid, &tool_solid, policy.boolean)
                }
            };
            result.ok_or_else(|| KernelError::Failed(format!("{op:?} produced no solid")))
        })?;

        let result = guard("merge coplanar faces", || {
            Ok(face_merge::merge_coplanar_faces(&result, tolerance::TolerancePolicy::for_boolean_result(&result)))
        })?;
        guard("check solid", || ensure_closed(&result))?;
        self.store(result)
    }

    fn mesh(&mut self, body: &MeshBody) -> Result<BodyId> {
        let solid = guard("build from a mesh", || solid_from_mesh(body))?;
        guard("check solid", || ensure_closed(&solid))?;
        self.store(solid)
    }

    fn sweep(&mut self, profile: &Profile, sweep: &Sweep) -> Result<BodyId> {
        // The shell is our own closed surface (`kernel::sweep_mesh`), so the solid is built the
        // same way a mesh body is: one shared-topology shell and a check that it closes.
        let body = sweep_mesh(profile, sweep)?;
        let solid = guard("sweep", || solid_from_mesh(&body))?;
        guard("check solid", || ensure_closed(&solid))?;
        self.store(solid)
    }

    fn loft(&mut self, loft: &Loft) -> Result<BodyId> {
        // The loft shell is our own closed surface (`kernel::loft_mesh`), so the solid is built the
        // same way a sweep is: one shared-topology shell and a check that it closes.
        let body = loft_mesh(loft)?;
        let solid = guard("loft", || solid_from_mesh(&body))?;
        guard("check solid", || ensure_closed(&solid))?;
        self.store(solid)
    }

    fn bishop_frames(&self, path: &[DVec3], closed: bool) -> Result<Vec<kernel::BishopFrame>> {
        rmf::bishop_frames(path, closed)
    }

    fn sweep_surfaces(&self, profile: &Profile, sweep: &Sweep) -> Result<kernel::SweepSurfaces> {
        sweep_nurbs::sweep_surfaces(profile, sweep)
    }

    fn resample_contour(&self, contour: &LoftContour, samples: usize) -> Result<Vec<DVec3>> {
        reparam::resample_contour(contour, samples)
    }

    fn align_contour(&self, reference: &[DVec3], contour: &mut [DVec3], closed: bool) -> Result<()> {
        reparam::align_contour(reference, contour, closed)
    }

    fn loft_surfaces(&self, sections: &[LoftContour], options: &LoftOptions) -> Result<LoftSurfaces> {
        loft_nurbs::loft_surfaces(sections, options)
    }

    fn coons_surface(&self, boundary: &CoonsBoundary, continuity: LoftContinuity) -> Result<NurbsSurface> {
        loft_nurbs::coons_surface(boundary, continuity)
    }

    fn tessellate(&self, body: BodyId, options: &TessOptions) -> Result<MeshData> {
        let polygon = self.polygon(body, options.deflection)?;
        polygon_to_mesh(&polygon, options.deflection)
    }

    fn measure(&self, body: BodyId) -> Result<Measure> {
        let polygon = self.polygon(body, 0.05)?;
        let volume = polygon_volume(&polygon)?.abs();
        Ok(Measure { volume })
    }

    fn clear(&mut self) {
        self.bodies.clear();
    }
}

/// Runs a `truck` operation and turns a panic into a typed error.
fn guard<T>(operation: &'static str, run: impl FnOnce() -> Result<T>) -> Result<T> {
    match catch_unwind(AssertUnwindSafe(run)) {
        Ok(result) => result,
        Err(payload) => {
            let message = if let Some(text) = payload.downcast_ref::<&str>() {
                (*text).to_owned()
            } else if let Some(text) = payload.downcast_ref::<String>() {
                text.clone()
            } else {
                "unknown panic payload".to_owned()
            };
            Err(KernelError::Internal(format!("{operation}: {message}")))
        }
    }
}

fn ensure_closed(solid: &tm::Solid) -> Result<()> {
    if solid.boundaries().iter().all(|shell| shell.shell_condition() == tm::ShellCondition::Closed) {
        Ok(())
    } else {
        Err(KernelError::Failed("the result is not a closed solid".into()))
    }
}

/// Builds one solid from a closed triangle mesh.
///
/// The port has already checked that every edge is used twice with opposite winding, so the mesh
/// bounds a volume. The shell is built with **shared** topology — one vertex per mesh vertex, one
/// edge per undirected pair, reused by both faces that meet along it — because `truck` decides a
/// shell is closed from the identity of its edges: a triangle soup that gives every triangle its
/// own copy of a shared edge is an open shell of loose faces, and a boolean of it is a broken
/// result, not an error.
fn solid_from_mesh(body: &MeshBody) -> Result<tm::Solid> {
    let positions = body.positions();
    let vertices: Vec<tm::Vertex> =
        positions.iter().map(|point| builder::vertex(tm::Point3::new(point.x, point.y, point.z))).collect();
    let mut edges: HashMap<(u32, u32), tm::Edge> = HashMap::with_capacity(body.triangle_count().saturating_mul(3));
    let mut faces: Vec<tm::Face> = Vec::with_capacity(body.triangle_count());
    for triangle in body.triangles() {
        let mut wire = Vec::with_capacity(3);
        for index in 0..3 {
            let front = triangle[index];
            let back = triangle[(index + 1) % 3];
            let (low, high) = if front < back { (front, back) } else { (back, front) };
            let Some(first) = vertices.get(low as usize) else {
                return Err(KernelError::InvalidInput("a mesh triangle names a vertex outside the mesh".into()));
            };
            let Some(second) = vertices.get(high as usize) else {
                return Err(KernelError::InvalidInput("a mesh triangle names a vertex outside the mesh".into()));
            };
            let edge = edges.entry((low, high)).or_insert_with(|| builder::line(first, second)).clone();
            wire.push(if low == front { edge } else { edge.inverse() });
        }
        let wire: tm::Wire = wire.into_iter().collect();
        let face = builder::try_attach_plane(&[wire])
            .map_err(|error| KernelError::Failed(format!("a mesh triangle has no plane: {error}")))?;
        faces.push(face);
    }
    let shell: tm::Shell = faces.into_iter().collect();
    if shell.shell_condition() != tm::ShellCondition::Closed {
        return Err(KernelError::Failed(format!(
            "a mesh body does not close: its shell is {:?}",
            shell.shell_condition()
        )));
    }
    let solid = tm::Solid::try_new(vec![shell])
        .map_err(|error| KernelError::Failed(format!("a mesh body is not a solid: {error}")))?;
    Ok(face_merge::merge_coplanar_faces(&solid, tolerance::TolerancePolicy::for_solid(&solid)))
}

/// Builds the closed solid of one extrusion from its analytical caps and ruled side surfaces.
///
/// Every vertex and edge is shared between the faces that meet along it: the cap wires use the same
/// bottom and top ring edges as the side quads, and neighbouring sides share their vertical edge.
/// The side faces are the planar exact ruled surfaces of the extrusion; the caps are the outer wire
/// and its holes on the two planes, so a hole stays an exact opening rather than a triangulated
/// approximation.
fn extrude_solid(surfaces: &kernel::ExtrusionSurfaces, frame: Frame, height: f64) -> Result<tm::Solid> {
    let offset = frame.z * height;
    let mut shells: Vec<tm::Shell> = Vec::with_capacity(surfaces.components().len());
    for component in surfaces.components() {
        struct Rings {
            bottom: Vec<tm::Edge>,
            top: Vec<tm::Edge>,
            vertical: Vec<tm::Edge>,
        }
        let mut faces: Vec<tm::Face> = Vec::new();
        let mut built: Vec<Rings> = Vec::new();
        for ring in std::iter::once(&component.outer).chain(component.holes.iter()) {
            let count = ring.len();
            let mut bottom_vertices = Vec::with_capacity(count);
            let mut top_vertices = Vec::with_capacity(count);
            for point in ring {
                let low = frame.point(point.x, point.y);
                let high = low + offset;
                bottom_vertices.push(builder::vertex(tm::Point3::new(low.x, low.y, low.z)));
                top_vertices.push(builder::vertex(tm::Point3::new(high.x, high.y, high.z)));
            }
            let mut bottom = Vec::with_capacity(count);
            let mut top = Vec::with_capacity(count);
            let mut vertical = Vec::with_capacity(count);
            for index in 0..count {
                let next = (index + 1) % count;
                let (Some(bottom_start), Some(bottom_end)) = (bottom_vertices.get(index), bottom_vertices.get(next))
                else {
                    return Err(KernelError::Internal("a normalized ring lost a vertex".into()));
                };
                let (Some(top_start), Some(top_end)) = (top_vertices.get(index), top_vertices.get(next)) else {
                    return Err(KernelError::Internal("a normalized ring lost a vertex".into()));
                };
                bottom.push(builder::line(bottom_start, bottom_end));
                top.push(builder::line(top_start, top_end));
                vertical.push(builder::line(bottom_start, top_start));
            }
            built.push(Rings { bottom, top, vertical });
        }
        // Both caps use the ring edges of their own plane; the bottom reverses every loop so its
        // normal faces down while the holes remain material-free.
        let top_wires: Vec<tm::Wire> =
            built.iter().map(|rings| rings.top.iter().cloned().collect::<tm::Wire>()).collect();
        let top_face = builder::try_attach_plane(&top_wires)
            .map_err(|error| KernelError::Failed(format!("cannot attach the top cap: {error}")))?;
        faces.push(top_face);
        let bottom_wires: Vec<tm::Wire> =
            built.iter().map(|rings| rings.bottom.iter().rev().map(tm::Edge::inverse).collect::<tm::Wire>()).collect();
        let bottom_face = builder::try_attach_plane(&bottom_wires)
            .map_err(|error| KernelError::Failed(format!("cannot attach the bottom cap: {error}")))?;
        faces.push(bottom_face);
        // One side face per boundary edge: bottom edge, right vertical, reversed top edge, reversed
        // left vertical. That order is outward from the material for outer and hole rings alike.
        for rings in &built {
            let count = rings.bottom.len();
            for index in 0..count {
                let next = (index + 1) % count;
                let (Some(bottom), Some(top), Some(right), Some(left)) = (
                    rings.bottom.get(index),
                    rings.top.get(index),
                    rings.vertical.get(next),
                    rings.vertical.get(index),
                ) else {
                    return Err(KernelError::Internal("a side face lost an edge".into()));
                };
                let wire: tm::Wire =
                    [bottom.clone(), right.clone(), top.inverse(), left.inverse()].into_iter().collect();
                let face = builder::try_attach_plane(&[wire])
                    .map_err(|error| KernelError::Failed(format!("cannot attach a side face: {error}")))?;
                faces.push(face);
            }
        }
        let shell: tm::Shell = faces.into_iter().collect();
        if shell.shell_condition() != tm::ShellCondition::Closed {
            return Err(KernelError::Failed(format!(
                "the extruded shell is not closed: {:?}",
                shell.shell_condition()
            )));
        }
        shells.push(shell);
    }
    tm::Solid::try_new(shells).map_err(|error| KernelError::Failed(format!("the extruded solid is invalid: {error}")))
}

fn polygon_volume(mesh: &PolygonMesh) -> Result<f64> {
    let positions = mesh.positions();
    let mut volume = 0.0;
    for face in mesh.face_iter() {
        let points = face_points(positions, face)?;
        if points.len() < 3 {
            return Err(KernelError::Failed("a tessellated face has fewer than three points".into()));
        }
        let first = points[0];
        for index in 1..points.len() - 1 {
            volume += first.dot(points[index].cross(points[index + 1])) / 6.0;
        }
    }
    if volume.is_finite() { Ok(volume) } else { Err(KernelError::Failed("the measured volume is not finite".into())) }
}

fn polygon_to_mesh(mesh: &PolygonMesh, deflection: f64) -> Result<MeshData> {
    let positions = mesh.positions();
    let coordinate = positions
        .iter()
        .fold(0.0_f64, |largest, point| largest.max(point.x.abs()).max(point.y.abs()).max(point.z.abs()));
    let degenerate = tolerance::TolerancePolicy::degenerate_triangle_squared(coordinate);
    let weld_step = (coordinate.max(1.0) * 1.0e-9).max(1.0e-7);

    // Triangulate every face polygon into the shared-index list the cleaner needs: two faces of
    // one solid share their corners, so welding by a sub-document-resolution key restores the
    // adjacency that lets sliver flips and smoothing see across the face polygon boundary.
    let mut points: Vec<DVec3> = Vec::new();
    let mut triangles: Vec<[u32; 3]> = Vec::new();
    let mut welded: HashMap<(i64, i64, i64), u32> = HashMap::new();
    let mut weld_point = |point: DVec3| -> Result<u32> {
        let key = (
            (point.x / weld_step).round() as i64,
            (point.y / weld_step).round() as i64,
            (point.z / weld_step).round() as i64,
        );
        if let Some(index) = welded.get(&key) {
            return Ok(*index);
        }
        let index =
            u32::try_from(points.len()).map_err(|_| KernelError::Failed("the tessellated mesh is too large".into()))?;
        points.push(point);
        welded.insert(key, index);
        Ok(index)
    };
    for face in mesh.face_iter() {
        let face = face_points(positions, face)?;
        if face.len() < 3 {
            continue;
        }
        let first = face[0];
        for index in 1..face.len() - 1 {
            let second = face[index];
            let third = face[index + 1];
            let normal = (second - first).cross(third - first);
            if normal.length_squared() <= degenerate {
                continue;
            }
            let a = weld_point(first)?;
            let b = weld_point(second)?;
            let c = weld_point(third)?;
            if a == b || b == c || c == a {
                continue;
            }
            triangles.push([a, b, c]);
        }
    }
    if triangles.is_empty() {
        return Err(KernelError::Failed("tessellation produced no triangles".into()));
    }
    let clean_options =
        kernel::MeshCleanOptions { deflection, max_displacement: deflection, ..kernel::MeshCleanOptions::default() };
    kernel::clean_triangles(&mut points, &mut triangles, &clean_options)?;
    if triangles.is_empty() {
        return Err(KernelError::Failed("tessellation produced no triangles".into()));
    }

    let mut data = MeshData::default();
    for triangle in triangles {
        let (Some(a), Some(b), Some(c)) = (
            triangle.first().and_then(|index| points.get(*index as usize)),
            triangle.get(1).and_then(|index| points.get(*index as usize)),
            triangle.get(2).and_then(|index| points.get(*index as usize)),
        ) else {
            return Err(KernelError::Failed("a tessellated face refers to a missing vertex".into()));
        };
        let cross = (*b - *a).cross(*c - *a);
        let length = cross.length();
        if !length.is_finite() || length <= 0.0 {
            continue;
        }
        let normal = cross / length;
        if data.positions.len() > (u32::MAX as usize) - 3 {
            return Err(KernelError::Failed("the tessellated mesh is too large".into()));
        }
        let base = u32::try_from(data.positions.len())
            .map_err(|_| KernelError::Failed("the tessellated mesh is too large".into()))?;
        for point in [*a, *b, *c] {
            data.positions.push([to_f32(point.x)?, to_f32(point.y)?, to_f32(point.z)?]);
            data.normals.push([normal.x as f32, normal.y as f32, normal.z as f32]);
        }
        data.indices.extend([base, base + 1, base + 2]);
    }
    if data.is_empty() {
        return Err(KernelError::Failed("tessellation produced no triangles".into()));
    }
    Ok(data)
}

fn face_points(positions: &[tm::Point3], face: &[StandardVertex]) -> Result<Vec<DVec3>> {
    let mut points = Vec::with_capacity(face.len());
    for vertex in face {
        let point = positions
            .get(vertex.pos)
            .ok_or_else(|| KernelError::Failed("a tessellated face refers to a missing vertex".into()))?;
        if !point.x.is_finite() || !point.y.is_finite() || !point.z.is_finite() {
            return Err(KernelError::Failed("a tessellated vertex is not finite".into()));
        }
        points.push(DVec3::new(point.x, point.y, point.z));
    }
    Ok(points)
}

fn to_f32(value: f64) -> Result<f32> {
    if value.is_finite() && value.abs() <= f32::MAX as f64 {
        Ok(value as f32)
    } else {
        Err(KernelError::Failed(format!("coordinate {value} does not fit a render mesh")))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use geom::DVec2;

    fn frame_for_x_extrusion() -> Frame {
        Frame::from_origin_axes(DVec3::new(-10.0, 0.0, 0.0), DVec3::Y, DVec3::Z).expect("a valid X extrusion frame")
    }

    #[test]
    fn extruded_panel_has_the_expected_volume_and_mesh() {
        let mut kernel = TruckKernel::new();
        let profile = Profile::rectangle(700.0, 500.0).expect("panel profile");
        let panel = kernel.extrude(&profile, &Frame::WORLD, 18.0).expect("panel");

        let measure = kernel.measure(panel).expect("measure");
        assert!((measure.volume - 6_300_000.0).abs() < 1.0, "volume was {}", measure.volume);

        let mesh = kernel.tessellate(panel, &TessOptions::default()).expect("mesh");
        assert!(mesh.triangle_count() >= 12, "triangles: {}", mesh.triangle_count());
        assert_eq!(mesh.positions.len(), mesh.normals.len());
        assert_eq!(mesh.indices.len(), mesh.triangle_count() * 3);
    }

    #[test]
    fn panel_with_a_rectangular_hole_keeps_the_hole_open() {
        let mut kernel = TruckKernel::new();
        let outer = Profile::rectangle(100.0, 100.0).expect("outer profile");
        let hole = vec![DVec2::new(40.0, 40.0), DVec2::new(60.0, 40.0), DVec2::new(60.0, 60.0), DVec2::new(40.0, 60.0)];
        let profile = Profile::new(outer.outer, vec![hole]).expect("profile with a hole");
        let body = kernel.extrude(&profile, &Frame::WORLD, 18.0).expect("panel");
        let measure = kernel.measure(body).expect("measure");
        let expected = 100.0 * 100.0 * 18.0 - 20.0 * 20.0 * 18.0;
        assert!((measure.volume - expected).abs() < 1.0, "volume was {}, expected {expected}", measure.volume);
    }

    #[test]
    fn panel_groove_and_chamfer_match_analytic_volume() {
        let mut kernel = TruckKernel::new();
        let panel_profile = Profile::rectangle(700.0, 500.0).expect("panel profile");
        let mut body = kernel.extrude(&panel_profile, &Frame::WORLD, 18.0).expect("panel");

        // A dovetail groove along X: 12 mm wide at the top, 8 mm at the bottom, 6 mm deep.
        // The cutter is extended above the panel so its top face is not coplanar with the
        // panel's top face. Inside the panel the section is exactly the trapezoid.
        let groove = Profile::new(
            vec![
                DVec2::new(243.666_666_666_7, 19.0),
                DVec2::new(256.333_333_333_3, 19.0),
                DVec2::new(254.0, 12.0),
                DVec2::new(246.0, 12.0),
            ],
            Vec::new(),
        )
        .expect("groove profile");
        let groove_body = kernel.extrude(&groove, &frame_for_x_extrusion(), 720.0).expect("groove tool");
        body = kernel.boolean(BooleanOp::Difference, body, groove_body).expect("subtract groove");

        // A 3 mm chamfer at the top front edge. The cutter extends 1 mm outside the panel
        // so no cutter face is coplanar with a panel face; the intersection is a 3x3 prism.
        let chamfer =
            Profile::new(vec![DVec2::new(-1.0, 19.0), DVec2::new(4.0, 19.0), DVec2::new(-1.0, 14.0)], Vec::new())
                .expect("chamfer profile");
        let chamfer_body = kernel.extrude(&chamfer, &frame_for_x_extrusion(), 720.0).expect("chamfer tool");
        body = kernel.boolean(BooleanOp::Difference, body, chamfer_body).expect("subtract chamfer");

        let measure = kernel.measure(body).expect("measure");
        let expected = 6_300_000.0 - 42_000.0 - 3_150.0;
        assert!((measure.volume - expected).abs() < 10.0, "volume was {}, expected {expected}", measure.volume);

        let mesh = kernel.tessellate(body, &TessOptions::new(0.01).expect("tessellation")).expect("mesh");
        assert!(mesh.triangle_count() > 12, "triangles: {}", mesh.triangle_count());
        assert!(mesh.positions.iter().flatten().all(|value| value.is_finite()));
    }

    #[test]
    fn self_intersecting_and_wrongly_wound_profiles_extrude_their_normalized_solid() {
        // A bow tie with zero signed area would be refused before normalization; the arrangement
        // splits it into two triangular prisms of 25 mm^2 each.
        let bow_tie = Profile {
            outer: vec![DVec2::new(0.0, 0.0), DVec2::new(10.0, 10.0), DVec2::new(10.0, 0.0), DVec2::new(0.0, 10.0)],
            holes: Vec::new(),
        };
        let mut kernel = TruckKernel::new();
        let body = kernel.extrude(&bow_tie, &Frame::WORLD, 10.0).expect("bow tie extrudes");
        let volume = kernel.measure(body).expect("measure").volume;
        assert!((volume - 500.0).abs() < 0.5, "two 25 mm^2 triangles 10 mm high, got {volume}");
        let mesh = kernel.tessellate(body, &TessOptions::default()).expect("tessellate");
        assert!(mesh.positions.iter().flatten().all(|value| value.is_finite()));
        assert!(mesh.normals.iter().flatten().all(|value| value.is_finite()));

        // A clockwise outer and a hole wound the same way still subtract exactly.
        let mut outer = Profile::rectangle(100.0, 100.0).expect("outer").outer;
        outer.reverse();
        let hole = vec![DVec2::new(40.0, 40.0), DVec2::new(60.0, 40.0), DVec2::new(60.0, 60.0), DVec2::new(40.0, 60.0)];
        let mixed = Profile { outer, holes: vec![hole] };
        let mut kernel = TruckKernel::new();
        let body = kernel.extrude(&mixed, &Frame::WORLD, 18.0).expect("mixed winding extrudes");
        let volume = kernel.measure(body).expect("measure").volume;
        let expected = 100.0 * 100.0 * 18.0 - 20.0 * 20.0 * 18.0;
        assert!((volume - expected).abs() < 1.0, "volume was {volume}, expected {expected}");
    }

    #[test]
    fn extrusion_surfaces_match_the_tessellated_solid_normals_and_uvs() {
        let profile = Profile::rectangle(100.0, 50.0).expect("profile");
        let frame =
            Frame::from_origin_axes(DVec3::new(5.0, 7.0, 3.0), DVec3::new(1.0, 1.0, 0.0), DVec3::new(0.0, 0.0, 1.0))
                .expect("a tilted frame");
        let surfaces = kernel::extrusion_surfaces(&profile, &frame, 18.0).expect("surfaces");
        assert_eq!(surfaces.sides().len(), 4);
        assert_eq!(surfaces.components().len(), 1);
        for side in surfaces.sides() {
            let (low, high) = side.ruling(0.3);
            assert!((high - low).length() - 18.0 < 1.0e-9, "every ruling is the extrusion height");
            assert!((side.point(0.3, 0.5) - (low + high) * 0.5).length() < 1.0e-12);
            let normal = side.normal(0.3, 0.5);
            assert!((normal.length() - 1.0).abs() < 1.0e-12);
            assert!(normal.dot(high - low).abs() < 1.0e-12, "side normal is perpendicular to its ruling");
            let uv = side.uv(0.3, 0.5);
            assert!((uv.x - 0.3 * side_length(side.bottom_start(), side.bottom_end())).abs() < 1.0e-9);
            assert!((uv.y - 9.0).abs() < 1.0e-9);
        }
        assert!((surfaces.top().normal() - frame.z).length() < 1.0e-12);
        assert!((surfaces.bottom().normal() + frame.z).length() < 1.0e-12);
        let corner = frame.point(100.0, 50.0);
        let uv = surfaces.top().uv_at(corner);
        assert!((uv.x - 100.0).abs() < 1.0e-9 && (uv.y - 50.0).abs() < 1.0e-9);

        // Every tessellated face normal is one of the exact cap or side normals.
        let mut kernel = TruckKernel::new();
        let body = kernel.extrude(&profile, &frame, 18.0).expect("body");
        let mesh = kernel.tessellate(body, &TessOptions::new(0.01).expect("tess")).expect("mesh");
        for normal in &mesh.normals {
            let normal = DVec3::new(normal[0] as f64, normal[1] as f64, normal[2] as f64);
            let matches_cap = (normal - surfaces.top().normal()).length() < 1.0e-5
                || (normal - surfaces.bottom().normal()).length() < 1.0e-5;
            let matches_side = surfaces.sides().iter().any(|side| (normal - side.normal(0.5, 0.5)).length() < 1.0e-5);
            assert!(matches_cap || matches_side, "tessellated normal {normal:?} is not an analytic face normal");
        }
    }

    fn side_length(start: DVec3, end: DVec3) -> f64 {
        (end - start).length()
    }

    #[test]
    fn invalid_input_is_reported_not_panicked() {
        let mut kernel = TruckKernel::new();
        let profile = Profile::rectangle(10.0, 10.0).expect("profile");
        assert!(kernel.extrude(&profile, &Frame::WORLD, 0.0).is_err());
        assert!(kernel.extrude(&profile, &Frame::WORLD, f64::NAN).is_err());

        let body = kernel.extrude(&profile, &Frame::WORLD, 1.0).expect("body");
        assert!(kernel.boolean(BooleanOp::Difference, body, body).is_err());
        assert!(kernel.tessellate(body, &TessOptions { deflection: 0.0 }).is_err());
    }

    /// A uv sphere as a closed triangle mesh, the shape a primitive evaluates to.
    fn sphere_mesh(radius: f64, segments: u32, bands: u32, centre: DVec3) -> MeshBody {
        let mut positions = vec![centre + DVec3::new(0.0, 0.0, -radius)];
        for band in 1..bands {
            let latitude = std::f64::consts::PI * band as f64 / bands as f64;
            let (sin_lat, cos_lat) = latitude.sin_cos();
            for segment in 0..segments {
                let angle = std::f64::consts::TAU * segment as f64 / segments as f64;
                let (sin, cos) = angle.sin_cos();
                positions.push(centre + DVec3::new(radius * sin_lat * cos, radius * sin_lat * sin, -radius * cos_lat));
            }
        }
        let top = u32::try_from(positions.len()).expect("an index");
        positions.push(centre + DVec3::new(0.0, 0.0, radius));
        let ring = |band: u32, segment: u32| 1 + (band - 1) * segments + segment % segments;
        let mut triangles = Vec::new();
        for segment in 0..segments {
            let next = (segment + 1) % segments;
            triangles.push([0, ring(1, next), ring(1, segment)]);
        }
        for band in 1..bands - 1 {
            for segment in 0..segments {
                let next = (segment + 1) % segments;
                triangles.push([ring(band, segment), ring(band, next), ring(band + 1, next)]);
                triangles.push([ring(band, segment), ring(band + 1, next), ring(band + 1, segment)]);
            }
        }
        for segment in 0..segments {
            let next = (segment + 1) % segments;
            triangles.push([top, ring(bands - 1, segment), ring(bands - 1, next)]);
        }
        MeshBody::new(positions, triangles).expect("a closed sphere")
    }

    #[test]
    fn a_mesh_body_cuts_and_is_cut() {
        // The owner's two cases: a ball cuts a board — a void with a round edge — and a block cuts a
        // ball, which leaves a rectangular notch in it.
        let mut kernel = TruckKernel::new();
        let board =
            kernel.extrude(&Profile::rectangle(100.0, 100.0).expect("board"), &Frame::WORLD, 18.0).expect("board");
        let ball = kernel.mesh(&sphere_mesh(10.0, 32, 16, DVec3::new(50.0, 50.0, -1.0))).expect("a ball body");

        let cut = kernel.boolean(BooleanOp::Difference, board, ball).expect("the board minus the ball");
        let volume = kernel.measure(cut).expect("measure").volume;
        // The ball's centre stands one millimetre below the board's bottom face, so the void is a
        // cap of height 9 mm. The mesh is inscribed, so it is a little smaller than the ideal solid.
        let cap = std::f64::consts::PI * 81.0 * 21.0 / 3.0;
        let expected = 180_000.0 - cap;
        assert!((volume - expected).abs() < expected * 0.01, "volume was {volume}, expected about {expected}");

        let mut kernel = TruckKernel::new();
        let ball_body = kernel.mesh(&sphere_mesh(10.0, 32, 16, DVec3::ZERO)).expect("a ball body");
        let frame = Frame { origin: DVec3::new(-6.0, -6.0, -20.0), ..Frame::WORLD };
        let block = kernel.extrude(&Profile::rectangle(12.0, 12.0).expect("block"), &frame, 40.0).expect("block");

        let notch = kernel.boolean(BooleanOp::Difference, ball_body, block).expect("the ball minus the block");
        let volume = kernel.measure(notch).expect("measure").volume;
        let sphere = 4.0 / 3.0 * std::f64::consts::PI * 1_000.0;
        assert!(volume > 0.0 && volume < sphere, "a notch of a ball is less than the ball, got {volume}");
    }

    #[test]
    fn a_mesh_body_reaches_the_engine_and_a_broken_one_does_not() {
        let mut kernel = TruckKernel::new();
        // Four corners and their four outward faces close a tetrahedron, which the engine accepts.
        let corners = vec![DVec3::ZERO, DVec3::X * 10.0, DVec3::Y * 10.0, DVec3::Z * 10.0];
        let tetrahedron =
            MeshBody::new(corners, vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]]).expect("a closed tetrahedron");
        let body = kernel.mesh(&tetrahedron).expect("the engine takes a mesh body");
        let volume = kernel.measure(body).expect("measure").volume;
        assert!((volume - 1_000.0 / 6.0).abs() < 1.0, "volume was {volume}");
        assert!(kernel.mesh(&sphere_mesh(10.0, 8, 4, DVec3::ZERO)).is_ok());
    }

    #[test]
    fn clear_drops_bodies() {
        let mut kernel = TruckKernel::new();
        let profile = Profile::rectangle(10.0, 10.0).expect("profile");
        let body = kernel.extrude(&profile, &Frame::WORLD, 1.0).expect("body");
        assert_eq!(kernel.body_count(), 1);
        kernel.clear();
        assert_eq!(kernel.body_count(), 0);
        assert!(kernel.measure(body).is_err());
    }

    fn sweep_frames_of(stations: &[geom::sweep::SweepStation], ends: geom::sweep::SweepEnds) -> Sweep {
        let frames = geom::sweep::sweep_frames(stations, 0.0, None, ends).expect("frames");
        let frames: Vec<kernel::SweepFrame> = frames
            .iter()
            .map(|frame| kernel::SweepFrame {
                origin: frame.origin,
                x: frame.x * frame.scale,
                y: frame.y * frame.scale,
            })
            .collect();
        Sweep::new(frames, ends).expect("a sweep")
    }

    #[test]
    fn a_straight_sweep_builds_the_same_solid_as_an_extrusion() {
        use geom::sweep::{GuideLeg, SweepEnds, SweepStation};
        let mut kernel = TruckKernel::new();
        let profile = Profile::rectangle(40.0, 20.0).expect("profile");
        let stations = [
            SweepStation { at: DVec3::ZERO, scale: 1.0, twist: 0.0, leg: Some(GuideLeg::Line) },
            SweepStation { at: DVec3::new(0.0, 0.0, 100.0), scale: 1.0, twist: 0.0, leg: None },
        ];
        let sweep = sweep_frames_of(&stations, SweepEnds::default());
        let body = kernel.sweep(&profile, &sweep).expect("swept body");
        let volume = kernel.measure(body).expect("measure").volume;
        assert!((volume - 40.0 * 20.0 * 100.0).abs() < 1.0, "volume was {volume}");
        let mesh = kernel.tessellate(body, &TessOptions::default()).expect("tessellated");
        assert!(mesh.triangle_count() >= 4);
    }

    #[test]
    fn a_curved_sweep_with_a_twist_and_a_collapsed_tip_is_one_closed_solid() {
        use geom::sweep::{GuideLeg, SweepEnd, SweepEnds, SweepStation};
        let mut kernel = TruckKernel::new();
        let profile = Profile::rectangle(10.0, 6.0).expect("section");
        // A quarter arc in the XZ plane of radius 50 mm, twisting a quarter turn and shrinking to a
        // point at its tip.
        let radius = 50.0;
        let via =
            DVec3::new(radius * (1.0 - std::f64::consts::FRAC_1_SQRT_2), 0.0, radius * std::f64::consts::FRAC_1_SQRT_2);
        let stations = [
            SweepStation { at: DVec3::ZERO, scale: 1.0, twist: 0.0, leg: Some(GuideLeg::Arc { via }) },
            SweepStation {
                at: DVec3::new(radius, 0.0, radius),
                scale: 1.0,
                twist: std::f64::consts::FRAC_PI_2,
                leg: None,
            },
        ];
        let ends = SweepEnds { start: SweepEnd::Cap, end: SweepEnd::Collapse };
        let sweep = sweep_frames_of(&stations, ends);
        let body = kernel.sweep(&profile, &sweep).expect("swept body");
        let volume = kernel.measure(body).expect("measure").volume;
        // The centroid of the 10 x 6 rectangle sits at (5, 3) in the section plane; the taper
        // halves the section by the tip, so the volume is well below the untwisted prism and well
        // above nothing.
        let full = 10.0 * 6.0 * radius * std::f64::consts::FRAC_PI_2;
        assert!(volume > full * 0.2 && volume < full * 0.8, "volume was {volume}, full sweep {full}");

        // A sweep is a boolean operand: a block cuts a notch out of it.
        let mut kernel = TruckKernel::new();
        let sweep = sweep_frames_of(&stations, SweepEnds::default());
        let body = kernel.sweep(&profile, &sweep).expect("swept body");
        let frame = Frame { origin: DVec3::new(-5.0, -5.0, -5.0), ..Frame::WORLD };
        let block = kernel.extrude(&Profile::rectangle(10.0, 12.0).expect("block"), &frame, 10.0).expect("block");
        let cut = kernel.boolean(BooleanOp::Difference, body, block).expect("the sweep minus the block");
        let cut_volume = kernel.measure(cut).expect("measure").volume;
        assert!(cut_volume > 0.0, "a block cut the sweep down to {cut_volume}");
    }
    fn box_body(kernel: &mut TruckKernel, x: f64, y: f64, z: f64, size_x: f64, size_y: f64, size_z: f64) -> BodyId {
        let profile = Profile::rectangle(size_x, size_y).expect("box profile");
        let frame = Frame { origin: DVec3::new(x, y, z), ..Frame::WORLD };
        kernel.extrude(&profile, &frame, size_z).expect("box body")
    }

    fn assert_volume(kernel: &TruckKernel, body: BodyId, expected: f64, tolerance: f64) {
        let volume = kernel.measure(body).expect("measure").volume;
        assert!((volume - expected).abs() <= tolerance, "volume was {volume}, expected {expected}");
    }

    #[test]
    fn coplanar_faces_resolve_in_every_boolean_op() {
        // A cutter that shares every side plane with the target and ends halfway up.
        let mut kernel = TruckKernel::new();
        let target = box_body(&mut kernel, 0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
        let tool = box_body(&mut kernel, 0.0, 0.0, 0.0, 10.0, 10.0, 5.0);
        let cut = kernel.boolean(BooleanOp::Difference, target, tool).expect("flush difference");
        assert_volume(&kernel, cut, 500.0, 0.05);

        // Two boxes overlapping with coplanar faces in the other two axes.
        let mut kernel = TruckKernel::new();
        let target = box_body(&mut kernel, 0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
        let tool = box_body(&mut kernel, 5.0, 0.0, 0.0, 10.0, 10.0, 10.0);
        let union = kernel.boolean(BooleanOp::Union, target, tool).expect("overlapping union");
        assert_volume(&kernel, union, 1500.0, 0.05);

        let mut kernel = TruckKernel::new();
        let target = box_body(&mut kernel, 0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
        let tool = box_body(&mut kernel, 5.0, 0.0, 0.0, 10.0, 10.0, 10.0);
        let cut = kernel.boolean(BooleanOp::Difference, target, tool).expect("overlapping difference");
        assert_volume(&kernel, cut, 500.0, 0.05);

        let mut kernel = TruckKernel::new();
        let target = box_body(&mut kernel, 0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
        let tool = box_body(&mut kernel, 5.0, 0.0, 0.0, 10.0, 10.0, 10.0);
        let intersection = kernel.boolean(BooleanOp::Intersection, target, tool).expect("overlapping intersection");
        assert_volume(&kernel, intersection, 500.0, 0.05);
    }

    #[test]
    fn shared_plane_union_merges_two_touching_boxes() {
        let mut kernel = TruckKernel::new();
        let left = box_body(&mut kernel, 0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
        let right = box_body(&mut kernel, 10.0, 0.0, 0.0, 10.0, 10.0, 10.0);
        let merged = kernel.boolean(BooleanOp::Union, left, right).expect("adjacent union");
        assert_volume(&kernel, merged, 2000.0, 0.05);
    }

    #[test]
    fn small_coplanar_pocket_keeps_its_depth() {
        for width in [0.1, 0.01, 0.002] {
            let mut kernel = TruckKernel::new();
            let target = box_body(&mut kernel, 0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
            let pocket = box_body(&mut kernel, 5.0, 5.0, 9.99, width, width, 0.01);
            let cut = kernel.boolean(BooleanOp::Difference, target, pocket).expect("small pocket");
            let expected = 1000.0 - width * width * 0.01;
            assert_volume(&kernel, cut, expected, 0.001);
        }
    }

    #[test]
    fn near_coplanar_and_sliver_inputs_resolve() {
        // The pocket top stands 0.1 nm above the target top: the pair is treated as coplanar.
        let mut kernel = TruckKernel::new();
        let target = box_body(&mut kernel, 0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
        let pocket = box_body(&mut kernel, 5.0, 5.0, 9.99 + 1.0e-7, 1.0, 1.0, 0.01);
        let cut = kernel.boolean(BooleanOp::Difference, target, pocket).expect("near-coplanar pocket");
        assert_volume(&kernel, cut, 999.99, 0.001);

        // A triangular prism one micrometre thick, flush with the target's side face.
        let mut kernel = TruckKernel::new();
        let target = box_body(&mut kernel, 0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
        let sliver = Profile::new(vec![DVec2::new(0.0, 0.0), DVec2::new(5.0, 0.0), DVec2::new(2.5, 0.001)], Vec::new())
            .expect("sliver profile");
        let frame = Frame { origin: DVec3::new(0.0, 0.0, 5.0), ..Frame::WORLD };
        let tool = kernel.extrude(&sliver, &frame, 10.0).expect("sliver tool");
        let cut = kernel.boolean(BooleanOp::Difference, target, tool).expect("sliver cut");
        assert_volume(&kernel, cut, 999.9875, 0.01);
    }

    #[test]
    fn large_coordinate_coplanar_cut_keeps_its_volume() {
        let mut kernel = TruckKernel::new();
        let target = box_body(&mut kernel, 1.0e5, 1.0e5, 0.0, 10.0, 10.0, 10.0);
        let tool = box_body(&mut kernel, 1.0e5, 1.0e5, 0.0, 10.0, 10.0, 5.0);
        let cut = kernel.boolean(BooleanOp::Difference, target, tool).expect("far coplanar cut");
        assert_volume(&kernel, cut, 500.0, 0.1);
    }

    fn face_count(kernel: &TruckKernel, body: BodyId) -> usize {
        kernel.body(body).map(|solid| solid.face_iter().count()).unwrap_or(0)
    }

    fn assert_closed(kernel: &TruckKernel, body: BodyId) {
        ensure_closed(kernel.body(body).expect("a body")).expect("a closed solid");
    }

    fn prism_mesh(profile: &[DVec2], height: f64) -> MeshBody {
        let count = profile.len();
        let mut positions = Vec::with_capacity(count * 2);
        for point in profile {
            positions.push(DVec3::new(point.x, point.y, 0.0));
        }
        for point in profile {
            positions.push(DVec3::new(point.x, point.y, height));
        }
        let bottom = |index: usize| index as u32;
        let top = |index: usize| (count + index) as u32;
        let mut triangles = Vec::new();
        for index in 1..count - 1 {
            triangles.push([bottom(0), bottom(index + 1), bottom(index)]);
            triangles.push([top(0), top(index), top(index + 1)]);
        }
        for index in 0..count {
            let next = (index + 1) % count;
            triangles.push([bottom(index), bottom(next), top(next)]);
            triangles.push([bottom(index), top(next), top(index)]);
        }
        MeshBody::new(positions, triangles).expect("a closed prism")
    }

    fn plate_with_hole_mesh() -> MeshBody {
        let outer = [(0.0, 0.0), (20.0, 0.0), (20.0, 20.0), (0.0, 20.0)];
        let inner = [(6.0, 6.0), (14.0, 6.0), (14.0, 14.0), (6.0, 14.0)];
        let mut positions = Vec::new();
        for z in [0.0, 10.0] {
            for (x, y) in outer {
                positions.push(DVec3::new(x, y, z));
            }
            for (x, y) in inner {
                positions.push(DVec3::new(x, y, z));
            }
        }
        let b_out = |index: usize| index as u32;
        let b_in = |index: usize| (4 + index) as u32;
        let t_out = |index: usize| (8 + index) as u32;
        let t_in = |index: usize| (12 + index) as u32;
        let mut triangles = Vec::new();
        for index in 0..4 {
            let next = (index + 1) % 4;
            // Top annulus, counter-clockwise seen from +Z; the bottom is the same face reversed.
            triangles.push([t_out(index), t_out(next), t_in(next)]);
            triangles.push([t_out(index), t_in(next), t_in(index)]);
            triangles.push([b_out(index), b_in(next), b_out(next)]);
            triangles.push([b_out(index), b_in(index), b_in(next)]);
            // Outer wall outward and the hole wall pointing into the opening.
            triangles.push([b_out(index), b_out(next), t_out(next)]);
            triangles.push([b_out(index), t_out(next), t_out(index)]);
            triangles.push([b_in(index), t_in(index), t_in(next)]);
            triangles.push([b_in(index), t_in(next), b_in(next)]);
        }
        MeshBody::new(positions, triangles).expect("a closed plate with a rectangular hole")
    }

    #[test]
    fn rectangle_to_hexagon_loft_merges_its_planar_caps() {
        use geom::loft::{Section, loft_rings};
        let rectangle = Section {
            points: vec![
                DVec2::new(-10.0, -5.0),
                DVec2::new(10.0, -5.0),
                DVec2::new(10.0, 5.0),
                DVec2::new(-10.0, 5.0),
            ],
            frame: Frame::WORLD,
        };
        let hexagon: Vec<DVec2> = (0..6)
            .map(|index| {
                let angle = std::f64::consts::TAU * index as f64 / 6.0;
                DVec2::new(5.0 * angle.cos(), 5.0 * angle.sin())
            })
            .collect();
        let top = Section { points: hexagon, frame: Frame { origin: DVec3::new(0.0, 0.0, 30.0), ..Frame::WORLD } };
        let rings = loft_rings(&[rectangle, top]).expect("aligned rings");
        let loft = Loft::new(rings, kernel::SweepEnds::default()).expect("a loft");
        let shell = loft_mesh(&loft).expect("the shell");
        let shell_triangles = shell.triangle_count();
        let mut kernel = TruckKernel::new();
        let body = kernel.loft(&loft).expect("lofted solid");
        assert_closed(&kernel, body);
        let faces = face_count(&kernel, body);
        assert!(faces < shell_triangles / 2, "a loft of {shell_triangles} triangles kept {faces} faces");
        let solid = kernel.body(body).expect("a body");
        let mut caps = 0usize;
        for face in solid.face_iter() {
            let plane = match face.surface() {
                tm::Surface::Plane(plane) => plane,
                _ => panic!("a loft from a triangle shell carries only planar faces"),
            };
            let normal = plane.normal();
            if normal.z.abs() > 0.999 {
                caps += 1;
                assert_eq!(
                    face.boundaries()[0].edge_iter().count(),
                    64,
                    "a cap is one face bounded by the whole resampled ring"
                );
            }
        }
        assert_eq!(caps, 2, "the rectangle bottom and the hexagon top are one face each");
        let volume = kernel.measure(body).expect("measure").volume;
        assert!(volume > 0.0, "the loft encloses a volume");
        println!("rectangle-to-hexagon loft: {faces} faces from {shell_triangles} triangles, volume {volume:.1}");
    }

    #[test]
    fn rounded_profile_prism_keeps_whole_planar_faces_and_curved_facets() {
        // A 100 x 60 rounded rectangle with radius 10 sampled at 6 segments per corner: the two
        // caps are whole faces, each straight side is one face, and every arc facet is one planar
        // quad rather than two triangles, while adjacent arc facets stay separate.
        let mut ring = Vec::new();
        let radius = 10.0;
        let (width, height) = (100.0, 60.0);
        let corners = [
            (width - radius, radius, -90.0_f64),
            (width - radius, height - radius, 0.0),
            (radius, height - radius, 90.0),
            (radius, radius, 180.0),
        ];
        for (cx, cy, start_degrees) in corners {
            for step in 0..=6 {
                let angle = (start_degrees + 90.0 * step as f64 / 6.0).to_radians();
                ring.push(DVec2::new(cx + radius * angle.cos(), cy + radius * angle.sin()));
            }
        }
        let body = prism_mesh(&ring, 12.0);
        let triangle_count = body.triangle_count();
        let mut kernel = TruckKernel::new();
        let solid = kernel.mesh(&body).expect("a rounded prism");
        assert_closed(&kernel, solid);
        let faces = face_count(&kernel, solid);
        // 28 distinct boundary points, but the first and last of each corner loop coincide, so the
        // ring has 24 arc points plus 4 corner joins; after merge there are 2 caps, 4 sides and 24
        // arc facets.
        assert_eq!(faces, 2 + 4 + 24, "faces: {faces} from {triangle_count} triangles");
        let mut expected_area = 0.0;
        for index in 0..ring.len() {
            let current = ring[index];
            let next = ring[(index + 1) % ring.len()];
            expected_area += current.perp_dot(next) * 0.5;
        }
        let volume = kernel.measure(solid).expect("measure").volume;
        assert!(
            (volume - expected_area.abs() * 12.0).abs() < 1.0,
            "volume was {volume}, expected {}",
            expected_area.abs() * 12.0
        );
        println!("rounded profile prism: {faces} faces from {triangle_count} triangles, volume {volume:.1}");
    }

    fn split_top_box_solid() -> tm::Solid {
        let coords = [
            (0.0, 0.0, 0.0),
            (10.0, 0.0, 0.0),
            (10.0, 10.0, 0.0),
            (0.0, 10.0, 0.0),
            (0.0, 0.0, 10.0),
            (5.0, 0.0, 10.0),
            (5.0, 10.0, 10.0),
            (10.0, 0.0, 10.0),
            (10.0, 10.0, 10.0),
            (0.0, 10.0, 10.0),
        ];
        let vertices: Vec<tm::Vertex> =
            coords.iter().map(|&(x, y, z)| builder::vertex(tm::Point3::new(x, y, z))).collect();
        let mut edges: HashMap<(u32, u32), tm::Edge> = HashMap::new();
        let mut face = |indices: &[u32]| -> tm::Face {
            let mut wire = Vec::with_capacity(indices.len());
            for index in 0..indices.len() {
                let a = indices[index];
                let b = indices[(index + 1) % indices.len()];
                let (low, high) = if a < b { (a, b) } else { (b, a) };
                let edge = edges
                    .entry((low, high))
                    .or_insert_with(|| builder::line(&vertices[low as usize], &vertices[high as usize]))
                    .clone();
                wire.push(if low == a { edge } else { edge.inverse() });
            }
            let wire: tm::Wire = wire.into_iter().collect();
            builder::try_attach_plane(&[wire]).expect("a planar face")
        };
        let faces = vec![
            face(&[0, 3, 2, 1]),
            face(&[4, 5, 6, 9]),
            face(&[5, 7, 8, 6]),
            face(&[0, 1, 7, 5, 4]),
            face(&[1, 2, 8, 7]),
            face(&[2, 3, 9, 6, 8]),
            face(&[3, 0, 4, 9]),
        ];
        let shell: tm::Shell = faces.into_iter().collect();
        tm::Solid::try_new(vec![shell]).expect("a closed box")
    }

    #[test]
    fn boolean_union_merges_coplanar_operand_faces() {
        let split = split_top_box_solid();
        assert_eq!(split.face_iter().count(), 7, "the crafted box has a split top");
        let mut kernel = TruckKernel::new();
        kernel.bodies.push(Some(split));
        let target = BodyId::from_raw(0);
        let tool = box_body(&mut kernel, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0);
        let merged = kernel.boolean(BooleanOp::Union, target, tool).expect("union with an inner tool");
        assert_closed(&kernel, merged);
        assert_eq!(face_count(&kernel, merged), 6, "the union result merges the two coplanar top faces into one");
        assert_volume(&kernel, merged, 1000.0, 0.05);
    }

    #[test]
    fn blind_pocket_boolean_merges_split_planar_faces() {
        let mut kernel = TruckKernel::new();
        let target = box_body(&mut kernel, 0.0, 0.0, 0.0, 100.0, 100.0, 18.0);
        let tool = box_body(&mut kernel, 40.0, 40.0, 10.0, 20.0, 20.0, 20.0);
        let cut = kernel.boolean(BooleanOp::Difference, target, tool).expect("pocket");
        assert_closed(&kernel, cut);
        assert_eq!(face_count(&kernel, cut), 11, "a blind pocket leaves one face per wall and holed top");
        assert_volume(&kernel, cut, 100.0 * 100.0 * 18.0 - 20.0 * 20.0 * 8.0, 0.5);
    }

    #[test]
    fn mesh_plate_with_a_hole_merges_caps_and_keeps_the_hole() {
        let body = plate_with_hole_mesh();
        let triangles = body.triangle_count();
        let mut kernel = TruckKernel::new();
        let solid = kernel.mesh(&body).expect("a plate with a hole");
        assert_closed(&kernel, solid);
        assert_eq!(face_count(&kernel, solid), 10, "2 holed caps, 4 outer walls and 4 hole walls");
        assert_volume(&kernel, solid, 3_360.0, 0.5);
        let faces = kernel.body(solid).expect("a body");
        let holed = faces.face_iter().filter(|face| face.boundaries().len() == 2).count();
        assert_eq!(holed, 2, "the top and bottom caps each carry the hole as a second wire");
        println!("holed plate: 10 faces from {triangles} triangles");
    }

    /// Timing probe for the boolean pipeline (W3): best of five runs of 100 panel groove+chamfer
    /// cuts, in the development profile. Run with
    /// `cargo test -p kernel-truck --lib boolean_cost_probe -- --ignored --nocapture`.
    #[test]
    #[ignore = "timing probe; run with `cargo test -p kernel-truck --lib boolean_cost_probe -- --ignored --nocapture`"]
    fn boolean_cost_probe() {
        fn once() -> f64 {
            let mut kernel = TruckKernel::new();
            let panel = Profile::rectangle(700.0, 500.0).expect("panel");
            let mut body = kernel.extrude(&panel, &Frame::WORLD, 18.0).expect("panel body");
            let groove = Profile::new(
                vec![
                    DVec2::new(243.666_666_666_7, 19.0),
                    DVec2::new(256.333_333_333_3, 19.0),
                    DVec2::new(254.0, 12.0),
                    DVec2::new(246.0, 12.0),
                ],
                Vec::new(),
            )
            .expect("groove");
            let tool = kernel.extrude(&groove, &frame_for_x_extrusion(), 720.0).expect("groove body");
            body = kernel.boolean(BooleanOp::Difference, body, tool).expect("subtract groove");
            let chamfer =
                Profile::new(vec![DVec2::new(-1.0, 19.0), DVec2::new(4.0, 19.0), DVec2::new(-1.0, 14.0)], Vec::new())
                    .expect("chamfer");
            let tool = kernel.extrude(&chamfer, &frame_for_x_extrusion(), 720.0).expect("chamfer body");
            body = kernel.boolean(BooleanOp::Difference, body, tool).expect("subtract chamfer");
            kernel.measure(body).expect("measure").volume
        }
        let mut best = f64::INFINITY;
        let mut checksum = 0.0;
        for _ in 0..5 {
            let started = std::time::Instant::now();
            for _ in 0..100 {
                checksum += once();
            }
            best = best.min(started.elapsed().as_secs_f64() * 1000.0);
        }
        assert!(checksum > 0.0);
        println!("boolean_cost_probe: best of 5 x100 groove+chamfer = {best:.2} ms ({:.3} ms/op)", best / 100.0);
    }
}
