//! Tensor-product NURBS side surfaces for a trajectory sweep.
//!
//! Every normalized profile ring becomes one tensor-product rational B-spline surface: `u` runs
//! once around the closed ring (the first point repeats at the seam, so `u = max` and `u = min`
//! evaluate to the same point with the same normal) and `v` runs through the sampled frames.
//! Degree one in both directions is exact for the piecewise-ruled surface the frames describe, so
//! the analytic surface and the closed triangle shell meet at every sampled station without
//! approximation. A closed trajectory is the case where the last frame repeats the first; its two
//! v boundaries then meet with matching points and normals.

use geom::DVec2;
use kernel::{
    FillRule, KernelError, NurbsSurface, Profile, Result, Sweep, SweepFrame, SweepSurfaces, normalize_profile,
};

/// Smallest distance below which two frame origins count as the same station, in millimetres.
const SEAM_TOLERANCE: f64 = 1.0e-6;

/// Builds the NURBS side surfaces of `profile` carried along `sweep`'s sampled frames.
pub(crate) fn sweep_surfaces(profile: &Profile, sweep: &Sweep) -> Result<SweepSurfaces> {
    let components = normalize_profile(profile, FillRule::NonZero)?;
    let frames = sweep.frames();
    if frames.len() < 2 {
        return Err(KernelError::InvalidInput("a NURBS sweep needs at least two frames".into()));
    }
    let closed_path = is_closed_path(frames);
    let mut sides = Vec::new();
    for component in &components {
        for ring in std::iter::once(&component.outer).chain(component.holes.iter()) {
            sides.push(ring_surface(ring, frames)?);
        }
    }
    Ok(SweepSurfaces::new(components, sides, closed_path))
}

/// A path is closed when its last frame repeats its first origin and its axes agree.
fn is_closed_path(frames: &[SweepFrame]) -> bool {
    if frames.len() < 3 {
        return false;
    }
    let (Some(first), Some(last)) = (frames.first(), frames.last()) else {
        return false;
    };
    (first.origin - last.origin).length() <= SEAM_TOLERANCE
        && (first.x - last.x).length() <= SEAM_TOLERANCE
        && (first.y - last.y).length() <= SEAM_TOLERANCE
}

/// One tensor-product surface for one closed section ring along the frames.
fn ring_surface(ring: &[DVec2], frames: &[SweepFrame]) -> Result<NurbsSurface> {
    let ring_count = ring.len();
    if ring_count < 3 {
        return Err(KernelError::InvalidInput("a swept NURBS ring needs at least three points".into()));
    }
    // A closed ring repeats its first point as the last u control point so the clamped surface
    // reaches the seam exactly once with matching endpoint values.
    let rows = ring_count.checked_add(1).ok_or_else(|| KernelError::InvalidInput("ring overflow".into()))?;
    let columns = frames.len();
    let mut control = Vec::with_capacity(rows);
    for row in 0..rows {
        let point = ring[row % ring_count];
        if !point.is_finite() {
            return Err(KernelError::InvalidInput("a swept profile point is not finite".into()));
        }
        let mut column_points = Vec::with_capacity(columns);
        for frame in frames {
            let placed = frame.origin + frame.x * point.x + frame.y * point.y;
            if !placed.is_finite() || placed.abs().max_element() > kernel::MAX_MESH_COORDINATE {
                return Err(KernelError::InvalidInput(
                    "a swept NURBS control point is not finite inside the supported range".into(),
                ));
            }
            column_points.push(placed);
        }
        control.push(column_points);
    }
    let weights: Vec<Vec<f64>> = control.iter().map(|row| vec![1.0; row.len()]).collect();
    let knots_u = clamped_uniform_knots(rows, 1);
    let knots_v = clamped_uniform_knots(columns, 1);
    let surface = NurbsSurface::new(1, 1, knots_u, knots_v, control, weights)?;
    Ok(surface)
}

/// Clamped uniform knot vector for `control_count` control points of the given degree.
fn clamped_uniform_knots(control_count: usize, degree: usize) -> Vec<f64> {
    let span = control_count.saturating_sub(degree);
    let mut knots = Vec::with_capacity(control_count + degree + 1);
    knots.extend(std::iter::repeat_n(0.0, degree + 1));
    knots.extend((1..span).map(|index| index as f64));
    knots.extend(std::iter::repeat_n(span as f64, degree + 1));
    knots
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::TruckKernel;
    use geom::DVec3;
    use kernel::{Profile, SolidKernel, TessOptions, sweep_mesh};

    fn rectangle(width: f64, height: f64) -> Profile {
        Profile::rectangle(width, height).expect("rectangle")
    }

    fn straight_sweep(length: f64) -> Sweep {
        let frames = vec![
            SweepFrame { origin: DVec3::ZERO, x: DVec3::X, y: DVec3::Y },
            SweepFrame { origin: DVec3::new(0.0, 0.0, length), x: DVec3::X, y: DVec3::Y },
        ];
        Sweep::new(frames, kernel::SweepEnds::default()).expect("straight sweep")
    }

    #[test]
    fn a_straight_sweep_surface_is_exact_and_closes_its_profile_seam() {
        let profile = rectangle(20.0, 10.0);
        let sweep = straight_sweep(100.0);
        let kernel = TruckKernel::new();
        let surfaces = kernel.sweep_surfaces(&profile, &sweep).expect("surfaces");
        assert_eq!(surfaces.components().len(), 1);
        assert_eq!(surfaces.sides().len(), 1);
        assert!(!surfaces.is_closed_path());
        let side = surfaces.sides().first().expect("one side");
        let (u0, u1) = side.domain_u();
        let (v0, v1) = side.domain_v();
        // At the first and last frames the surface reproduces the placed rectangle.
        for (v, z) in [(v0, 0.0), (v1, 100.0)] {
            let seam_start = side.point(u0, v);
            let seam_end = side.point(u1, v);
            assert!((seam_start - seam_end).length() < 1.0e-9, "profile seam closes: {seam_start:?} vs {seam_end:?}");
            assert!((seam_start - DVec3::new(0.0, 0.0, z)).length() < 1.0e-9);
        }
        // A point halfway around the first edge and halfway up sits on the bottom outer face.
        let middle = side.point((u0 + u1) * 0.25, (v0 + v1) * 0.5);
        assert!((middle.z - 50.0).abs() < 1.0e-9);
        // The normal follows the surface orientation; all normals are unit and finite.
        for index in 0..=8 {
            let u = u0 + (u1 - u0) * index as f64 / 8.0;
            let normal = side.normal(u, (v0 + v1) * 0.5);
            assert!(normal.is_finite());
            assert!((normal.length() - 1.0).abs() < 1.0e-9);
        }
        // The mesh shell still builds alongside the analytic surface.
        let mesh = sweep_mesh(&profile, &sweep).expect("sweep mesh");
        assert!(mesh.triangle_count() > 0);
        let mut kernel = TruckKernel::new();
        let body = kernel.sweep(&profile, &sweep).expect("body");
        assert!(kernel.tessellate(body, &TessOptions::default()).is_ok());
    }

    #[test]
    fn tessellation_of_a_sweep_surface_has_positions_normals_and_triangles() {
        let profile = rectangle(20.0, 10.0);
        let sweep = straight_sweep(100.0);
        let surfaces = TruckKernel::new().sweep_surfaces(&profile, &sweep).expect("surfaces");
        let side = surfaces.sides().first().expect("one side");
        let (u0, u1) = side.domain_u();
        let (v0, v1) = side.domain_v();
        let divisions_u = 8usize;
        let divisions_v = 4usize;
        let mesh = side.tessellate(divisions_u, divisions_v).expect("tessellation");
        assert_eq!(mesh.vertex_count(), (divisions_u + 1) * (divisions_v + 1));
        assert_eq!(mesh.triangle_count(), divisions_u * divisions_v * 2);
        // Every grid position matches the analytic surface within f32 precision.
        for row in 0..=divisions_u {
            let u = u0 + (u1 - u0) * row as f64 / divisions_u as f64;
            for column in 0..=divisions_v {
                let v = v0 + (v1 - v0) * column as f64 / divisions_v as f64;
                let vertex = mesh.positions[row * (divisions_v + 1) + column];
                let expected = side.point(u, v);
                assert!(
                    (vertex[0] as f64 - expected.x).abs() < 2.0e-4
                        && (vertex[1] as f64 - expected.y).abs() < 2.0e-4
                        && (vertex[2] as f64 - expected.z).abs() < 2.0e-4,
                    "vertex {vertex:?} vs {expected:?}"
                );
            }
        }
        assert!(mesh.normals.iter().all(|normal| {
            let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
            (length - 1.0).abs() < 1.0e-3
        }));
    }

    #[test]
    fn a_closed_profile_ring_and_a_closed_trajectory_meet_at_their_seams() {
        let profile = rectangle(20.0, 10.0);
        // Four stations around a closed square loop; the first frame repeats at the end.
        // The seam sits in the middle of one straight run with an identical frame on both of its
        // neighbours, so the closed trajectory meets with one value and one normal.
        let loop_frames = [
            (DVec3::new(20.0, 0.0, 0.0), DVec3::Y, DVec3::Z),
            (DVec3::new(30.0, 0.0, 0.0), DVec3::Y, DVec3::Z),
            (DVec3::new(40.0, 0.0, 0.0), DVec3::Y, DVec3::Z),
            (DVec3::new(40.0, 0.0, 40.0), DVec3::Y, -DVec3::X),
            (DVec3::new(0.0, 0.0, 40.0), DVec3::Y, -DVec3::Z),
            (DVec3::new(0.0, 0.0, 0.0), DVec3::Y, DVec3::X),
            (DVec3::new(10.0, 0.0, 0.0), DVec3::Y, DVec3::Z),
            (DVec3::new(20.0, 0.0, 0.0), DVec3::Y, DVec3::Z),
        ];
        let frames: Vec<SweepFrame> =
            loop_frames.iter().map(|(origin, x, y)| SweepFrame { origin: *origin, x: *x, y: *y }).collect();
        let sweep = Sweep::new(frames, kernel::SweepEnds::default()).expect("loop sweep");
        let surfaces = TruckKernel::new().sweep_surfaces(&profile, &sweep).expect("surfaces");
        assert!(surfaces.is_closed_path());
        let side = surfaces.sides().first().expect("one side");
        let (u0, u1) = side.domain_u();
        let (v0, v1) = side.domain_v();
        for u in [u0, (u0 + u1) * 0.5, u1] {
            let start = side.point(u, v0);
            let end = side.point(u, v1);
            assert!((start - end).length() < 1.0e-6, "closed trajectory seam: {start:?} vs {end:?}");
            let normal_start = side.normal(u, v0);
            let normal_end = side.normal(u, v1);
            assert!(
                (normal_start - normal_end).length() < 1.0e-6,
                "seam normals agree: {normal_start:?} vs {normal_end:?}"
            );
        }
        // The profile seam meets in one point; at a polygon corner the two sides of the seam are
        // the two faces that meet there, so both normals stay finite, unit and distinct, while an
        // interior edge keeps one normal along its whole length.
        for v in [v0, (v0 + v1) * 0.5, v1] {
            let start = side.point(u0, v);
            let end = side.point(u1, v);
            assert!((start - end).length() < 1.0e-9);
            for normal in [side.normal(u0, v), side.normal(u1, v)] {
                assert!(normal.is_finite());
                assert!((normal.length() - 1.0).abs() < 1.0e-9);
            }
        }
        let edge_u = (u0 + u1) * 0.125;
        let edge_normal = side.normal(edge_u, (v0 + v1) * 0.5);
        for offset in [-0.01, 0.0, 0.01] {
            let normal = side.normal(edge_u + offset, (v0 + v1) * 0.5);
            assert!(
                (normal - edge_normal).length() < 1.0e-6,
                "an edge keeps one normal: {normal:?} vs {edge_normal:?}"
            );
        }
        // A hole becomes its own side surface, wound the opposite way.
        let hole = vec![DVec2::new(4.0, 2.0), DVec2::new(4.0, 8.0), DVec2::new(8.0, 8.0), DVec2::new(8.0, 2.0)];
        let profile_with_hole = Profile::new(
            vec![DVec2::new(0.0, 0.0), DVec2::new(20.0, 0.0), DVec2::new(20.0, 10.0), DVec2::new(0.0, 10.0)],
            vec![hole],
        )
        .expect("profile with a hole");
        let simple =
            TruckKernel::new().sweep_surfaces(&profile_with_hole, &straight_sweep(20.0)).expect("holed surfaces");
        assert_eq!(simple.components().len(), 1);
        assert_eq!(simple.sides().len(), 2, "outer ring and hole ring are both surfaces");
        for surface in simple.sides() {
            let (u_min, u_max) = surface.domain_u();
            assert!((surface.point(u_min, 0.0) - surface.point(u_max, 0.0)).length() < 1.0e-9);
        }
    }

    #[test]
    fn bishop_frames_on_a_curved_path_never_flip_and_keep_unit_orthonormal_frames() {
        // A helical path with an inflection-like change of curvature.
        let path: Vec<DVec3> = (0..=24)
            .map(|index| {
                let t = index as f64 / 24.0 * std::f64::consts::PI * 1.5;
                DVec3::new(60.0 * (t * 0.5).sin(), 35.0 * (t).sin(), 120.0 * t / std::f64::consts::PI)
            })
            .collect();
        let kernel = TruckKernel::new();
        let frames = kernel.bishop_frames(&path, false).expect("Bishop frames");
        assert_eq!(frames.len(), path.len());
        let mut previous_x: Option<DVec3> = None;
        for frame in &frames {
            assert!((frame.tangent.length() - 1.0).abs() < 1.0e-9);
            assert!((frame.x.length() - 1.0).abs() < 1.0e-9);
            assert!(frame.x.dot(frame.tangent).abs() < 1.0e-9);
            assert!((frame.y - frame.tangent.cross(frame.x)).length() < 1.0e-9);
            if let Some(previous) = previous_x {
                // Parallel transport never flips the carried axis along a smooth path.
                assert!(previous.dot(frame.x) > 0.0, "frame flipped: {previous:?} -> {:?}", frame.x);
            }
            previous_x = Some(frame.x);
        }
        // The double-reflection rule keeps the frame twist within the path's own turning.
        let total_turn: f64 = frames.windows(2).map(|pair| pair[0].x.dot(pair[1].x).clamp(-1.0, 1.0).acos()).sum();
        assert!(total_turn < std::f64::consts::PI, "accumulated twist {total_turn}");
    }

    #[test]
    fn bishop_frames_on_a_closed_loop_close_without_a_seam_jump() {
        let count = 32usize;
        let path: Vec<DVec3> = (0..count)
            .map(|index| {
                let angle = index as f64 / count as f64 * std::f64::consts::TAU;
                DVec3::new(50.0 * angle.cos(), 50.0 * angle.sin(), 15.0 * angle.sin())
            })
            .collect();
        let kernel = TruckKernel::new();
        let frames = kernel.bishop_frames(&path, true).expect("closed Bishop frames");
        assert_eq!(frames.len(), count);
        // Every step, including the closing step from the last station to the first, turns the
        // carried axis by the same residual twist; none is a seam jump.
        let mut step_twists = Vec::with_capacity(count);
        for index in 0..count {
            let current = &frames[index];
            let next = &frames[(index + 1) % count];
            let expected_x = transport_in_plane(current.x, current.tangent, next.tangent);
            let angle = signed_angle(expected_x, next.x, next.tangent);
            step_twists.push(angle);
        }
        let first = step_twists[0];
        for (index, angle) in step_twists.iter().enumerate() {
            assert!((angle - first).abs() < 1.0e-5, "closed loop seam step {index} differs: {angle} vs {first}");
        }
        // The seam point meets itself through the closing step too.
        let last = frames.last().expect("last frame");
        let first_frame = frames.first().expect("first frame");
        let closing = transport_in_plane(last.x, last.tangent, first_frame.tangent);
        assert!(signed_angle(closing, first_frame.x, first_frame.tangent).abs() < 0.2);
    }

    /// Minimal parallel transport of `x` between two tangents, for the closure test's reference.
    fn transport_in_plane(x: DVec3, from: DVec3, to: DVec3) -> DVec3 {
        let axis = from.cross(to);
        let sin = axis.length();
        if sin <= 1.0e-12 {
            return (x - to * x.dot(to)).normalize_or_zero();
        }
        let axis = axis / sin;
        let angle = sin.clamp(-1.0, 1.0).atan2(from.dot(to));
        let (s, c) = angle.sin_cos();
        (x * c + axis.cross(x) * s + axis * (axis.dot(x) * (1.0 - c))
            - to * (x * c + axis.cross(x) * s + axis * (axis.dot(x) * (1.0 - c))).dot(to))
        .normalize_or_zero()
    }

    /// Signed angle about `axis` from `from` to `to`.
    fn signed_angle(from: DVec3, to: DVec3, axis: DVec3) -> f64 {
        from.cross(to).dot(axis).atan2(from.dot(to))
    }
}
