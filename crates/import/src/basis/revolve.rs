//! A `2002` revolution leaf as a baked surface: a profile turned about the local Y.
//!
//! A Basis revolution stores its `Contour` and nothing else — no axis and no turn — so the axis is
//! read from the geometry: in all five of the measured corpus the profile lies on one side of the
//! local Y axis and touches it, which is a solid of revolution about that axis and about no other
//! (`docs/domain/basis-file.md`).
//!
//! The document has no `Revolve` feature, and the filed decision takes the default
//! (`plan/questions.md`): a leaf this build has no parameter for is **baked** to the mesh the
//! document already owns, so a fitting arrives as the surface the file states and says in the report
//! that it was baked. A maker who needs to edit the profile is the one who asks for the feature.
//!
//! Two numbers are the reader's and are stated rather than hidden: the chord tolerance a sampled
//! profile is held to (the document's own 50 µm floor, `param::profile`'s rule) and the angular step
//! the same chord rule gives at the profile's own radius. Both are the *reading's*, so a scene copied
//! to another machine carries the baked triangles and never this module's arithmetic.

use model::{Contour, Mesh, MeshError};
use units::Length;

/// How far a chord may deviate from the curve it replaces, in micrometres.
///
/// Fifty micrometres is the floor the document's own ring sampler uses for an extrusion cap
/// (`param::profile`, ADR 0062), so a baked revolution is no coarser than a drawn body's cap.
const CHORD_MICROMETRES: f64 = 50.0;

/// The fewest and the most steps one turn is cut into.
///
/// Eight is the coarsest a small pin can be and still read as round; a hundred and forty-four is
/// past what a 200 mm fitting needs at 50 µm and keeps a hostile profile from filling the mesh.
const MIN_STEPS: usize = 8;
const MAX_STEPS: usize = 144;

/// The surface a profile sweeps when it is turned a whole turn about the local Y.
///
/// The profile is the ring as the file drew it, in the object's own frame; the surface is closed
/// (the profile is a ring and the turn is a whole one), so no cap is added and a point that sits on
/// the axis leaves the triangle the weld keeps rather than a face of no area.
pub(crate) fn surface(profile: &Contour, block: usize) -> Result<Mesh, crate::ImportError> {
    let points = profile.sampled_points(CHORD_MICROMETRES).map_err(|error| {
        crate::basis::malformed(block, 0, format!("a revolution's profile cannot be sampled: {error}"))
    })?;
    let radius = points.iter().map(|point| point[0].micrometres().unsigned_abs()).max().unwrap_or(0);
    if radius == 0 {
        return Err(crate::basis::malformed(block, 0, "a revolution's profile lies on its own axis"));
    }
    // A profile that straddles the axis is a surface a whole turn folds onto itself, and nothing in
    // the file says which half the program meant: it is refused by the caller with a sentence.
    if points.iter().any(|point| point[0].micrometres() > 0) && points.iter().any(|point| point[0].micrometres() < 0) {
        return Err(crate::basis::malformed(block, 0, "a revolution's profile crosses its own axis"));
    }
    let steps = steps_for(radius as f64);
    mesh(&points, steps)
        .map_err(|error| crate::basis::malformed(block, 0, format!("a revolution is no surface: {error}")))
}

/// How many steps one turn is cut into for a profile of this radius, by the chord rule.
fn steps_for(radius_micrometres: f64) -> usize {
    let ratio = (1.0 - CHORD_MICROMETRES / radius_micrometres).clamp(-1.0, 1.0);
    let step = ratio.acos();
    if !step.is_finite() || step <= 0.0 {
        return MAX_STEPS;
    }
    let count = (std::f64::consts::PI / step).ceil();
    if !count.is_finite() {
        return MAX_STEPS;
    }
    (count as usize).clamp(MIN_STEPS, MAX_STEPS)
}

/// The closed surface the sampled profile sweeps through `steps` turns of equal angle.
fn mesh(points: &[[Length; 2]], steps: usize) -> Result<Mesh, MeshError> {
    let rings = steps.saturating_add(1);
    let count = points.len();
    let mut positions = Vec::with_capacity(count.saturating_mul(rings));
    for step in 0..rings {
        let angle = std::f64::consts::TAU * step as f64 / steps as f64;
        let (sin, cos) = angle.sin_cos();
        for point in points {
            let x = point[0].micrometres() as f64;
            let y = point[1];
            positions.push([
                Length::from_micrometres((x * cos).round() as i64),
                y,
                Length::from_micrometres((-x * sin).round() as i64),
            ]);
        }
    }
    let index = |profile: usize, step: usize| -> u32 {
        let slot = step.saturating_mul(count).saturating_add(profile);
        u32::try_from(slot).unwrap_or(u32::MAX)
    };
    let mut faces = Vec::with_capacity(count.saturating_mul(steps));
    for profile in 0..count {
        let next = (profile + 1) % count;
        for step in 0..steps {
            faces.push(vec![index(profile, step), index(next, step), index(next, step + 1), index(profile, step + 1)]);
        }
    }
    // The turn's own seam is the same point stated twice, so the document's exact weld joins it and
    // drops the face a point on the axis leaves without area.
    let mesh = Mesh::new(positions, faces)?.welded()?;
    Ok(wound_outward(mesh))
}

/// The same surface wound so its own volume is positive, which is what makes its faces outward.
///
/// The turn's direction and the profile's own direction decide the winding, and a profile may be
/// drawn either way; the sign of the closed surface's volume decides both at once, and a surface
/// that encloses nothing is left as it is rather than flipped on a zero.
fn wound_outward(mesh: Mesh) -> Mesh {
    let volume = signed_volume(&mesh);
    if volume >= 0.0 {
        return mesh;
    }
    let positions = mesh.positions().to_vec();
    let faces: Vec<Vec<u32>> = mesh.faces().iter().map(|face| face.iter().rev().copied().collect()).collect();
    Mesh::new(positions, faces).unwrap_or_else(|_| mesh.clone())
}

/// Six times the volume the surface encloses, as the sum of its per-triangle tetrahedra.
fn signed_volume(mesh: &Mesh) -> f64 {
    let point = |index: u32| -> [f64; 3] {
        mesh.positions()
            .get(index as usize)
            .map(|position| {
                [position[0].micrometres() as f64, position[1].micrometres() as f64, position[2].micrometres() as f64]
            })
            .unwrap_or([0.0; 3])
    };
    let mut total = 0.0;
    for face in mesh.faces() {
        let Some(first) = face.first().copied() else { continue };
        let a = point(first);
        for pair in face.windows(2).skip(1) {
            let (Some(b), Some(c)) = (pair.first().copied(), pair.get(1).copied()) else { continue };
            let (b, c) = (point(b), point(c));
            total += a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0]);
        }
    }
    total
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use model::{ContourSegment, Mesh};
    use units::Length;

    fn millimetres(value: i64) -> Length {
        Length::from_millimetres(value).expect("a length")
    }

    fn line(start: [Length; 2], end: [Length; 2]) -> ContourSegment {
        ContourSegment::line(start, end).expect("a segment")
    }

    /// A rectangle 4 mm out from the axis, 20 mm along it: the profile of a plain pin.
    fn pin() -> Contour {
        let corner = |x: i64, y: i64| [millimetres(x), millimetres(y)];
        Contour::new(vec![
            line(corner(-4, 0), corner(-4, 20)),
            line(corner(-4, 20), corner(-6, 20)),
            line(corner(-6, 20), corner(-6, 0)),
            line(corner(-6, 0), corner(-4, 0)),
        ])
        .expect("a ring")
    }

    #[test]
    fn a_profile_turned_a_whole_turn_is_a_closed_surface_around_its_own_axis() {
        let mesh = surface(&pin(), 0).expect("a surface");
        let reach = |axis: usize| {
            mesh.positions().iter().map(|point| point[axis].micrometres().unsigned_abs()).max().unwrap_or(0)
        };
        assert_eq!(reach(0), 6_000, "the widest point is the outer radius");
        // The turn's own grid never lands exactly on 90°, so the depth is within one step's chord of
        // the width: the chord rule, not a second number.
        assert!(reach(2).abs_diff(6_000) <= 50, "the surface is as wide across as it is deep: {}", reach(2));
        let along = mesh.positions().iter().map(|point| point[1].micrometres()).collect::<Vec<_>>();
        assert_eq!(along.iter().copied().min(), Some(0), "the profile's own y is the surface's y");
        assert_eq!(along.iter().copied().max(), Some(20_000));
        // A tube of an outer radius 6 and an inner 4 over 20 mm: π(36 − 16)·20 = 1 257 mm³, which the
        // turn's own polygon undershoots by the chord rule's share and no more.
        let volume = signed_volume(&mesh) / 6.0 / 1.0e9;
        assert!((volume - 1_256.6).abs() < 20.0, "{volume}");
        assert!(volume > 0.0, "the faces are wound outward, so the volume is positive");
    }

    #[test]
    fn a_step_count_follows_the_chord_rule_and_stays_inside_its_bounds() {
        assert_eq!(steps_for(1.0), MIN_STEPS, "a radius of a micrometre needs no more than the floor");
        assert_eq!(steps_for(1.0e9), MAX_STEPS, "a radius of a kilometre cannot ask for more than the cap");
        let small = steps_for(5_000.0);
        let big = steps_for(50_000.0);
        assert!(small < big, "a wider profile needs more steps: {small} against {big}");
        let chord = 50_000.0 * (1.0 - (std::f64::consts::PI / big as f64).cos());
        assert!(chord <= CHORD_MICROMETRES + 1.0e-6, "the chord of {big} steps is {chord} µm");
    }

    #[test]
    fn a_profile_that_straddles_the_axis_is_refused_rather_than_folded() {
        let corner = |x: i64, y: i64| [millimetres(x), millimetres(y)];
        let crossing = Contour::new(vec![
            line(corner(-4, 0), corner(0, 0)),
            line(corner(0, 0), corner(4, 10)),
            line(corner(4, 10), corner(-4, 10)),
            line(corner(-4, 10), corner(-4, 0)),
        ])
        .expect("a ring");
        assert!(surface(&crossing, 0).is_err());
    }

    #[test]
    fn a_profile_that_lies_on_the_axis_is_not_a_solid() {
        let corner = |x: i64, y: i64| [millimetres(x), millimetres(y)];
        let flat = Contour::new(vec![line(corner(0, 0), corner(0, 10)), line(corner(0, 10), corner(0, 0))]);
        assert!(flat.as_ref().is_err() || surface(flat.as_ref().expect("a ring"), 0).is_err());
    }

    #[test]
    fn a_mesh_whose_volume_is_negative_is_wound_the_other_way() {
        let mesh = surface(&pin(), 0).expect("a surface");
        let flipped: Vec<Vec<u32>> = mesh.faces().iter().map(|face| face.iter().rev().copied().collect()).collect();
        let inward = Mesh::new(mesh.positions().to_vec(), flipped).expect("a mesh");
        assert!(signed_volume(&inward) < 0.0);
        assert!(signed_volume(&wound_outward(inward)) > 0.0);
    }
}
