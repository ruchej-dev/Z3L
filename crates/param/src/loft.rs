//! Builds the mesh of a lofted constructive body: a solid through ordered closed planar sections
//! (F2, ADR 0360).
//!
//! The document's loft sections compile into the aligned rings of `geom::loft::loft_rings` and the
//! closed triangle shell of `kernel::loft_mesh`, the one definition the viewport mesh and the
//! geometry kernel's solid share. The shell is in millimetres and becomes the document mesh's whole
//! micrometres at this boundary.

use model::{Constructive, Loft, Mesh};

use crate::ParamError;

/// The kernel loft of a model loft: the aligned section rings and the end treatments.
pub(crate) fn kernel_loft(loft: &Loft) -> Result<kernel::Loft, ParamError> {
    let sections = loft.geom_sections()?;
    let rings = geom::loft::loft_rings(&sections).map_err(model::LoftError::from)?;
    Ok(kernel::Loft::new(rings, loft.geom_ends())?)
}

/// Builds the document mesh of one lofted constructive body.
pub fn build_loft_mesh(constructive: &Constructive) -> Result<Mesh, ParamError> {
    let loft = constructive
        .loft_feature()
        .ok_or_else(|| ParamError::LoftMesh("the constructive body is not built on a loft".into()))?;
    let body = kernel_loft(loft)?;
    let shell = kernel::loft_mesh(&body)?;
    crate::sweep::mesh_from_shell(&shell)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use geom::DVec3;
    use kernel::SolidKernel;
    use kernel_truck::TruckKernel;
    use model::{Constructive, LoftSection, Mesh, Path, Placement, SweepEnd, SweepEnds};
    use testkit::millimetres;
    use units::Length;

    use super::*;
    use crate::evaluate_constructive_body;

    fn square(size: i64) -> Path {
        Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(size), millimetres(size)]).expect("a square")
    }

    fn placed(z: i64) -> Placement {
        Placement::new(DVec3::new(0.0, 0.0, z as f64), geom::DQuat::IDENTITY).expect("a placement")
    }

    fn loft_body(ends: SweepEnds) -> Constructive {
        let sections =
            vec![LoftSection::new(square(20), Placement::IDENTITY), LoftSection::new(square(10), placed(100))];
        Constructive::loft(sections, ends).expect("a lofted body")
    }

    fn signed_volume(mesh: &Mesh) -> f64 {
        let point = |index: u32| {
            let position = mesh.positions()[index as usize];
            DVec3::new(position[0].millimetres_f64(), position[1].millimetres_f64(), position[2].millimetres_f64())
        };
        let mut total = 0.0;
        for face in mesh.faces() {
            for corner in 1..face.len().saturating_sub(1) {
                let a = point(face[0]);
                let b = point(face[corner]);
                let c = point(face[corner + 1]);
                total += a.dot(b.cross(c)) / 6.0;
            }
        }
        total
    }

    fn mesh_bounds(mesh: &Mesh) -> ([f64; 3], [f64; 3]) {
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for point in mesh.positions() {
            for axis in 0..3 {
                let value = point[axis].millimetres_f64();
                min[axis] = min[axis].min(value);
                max[axis] = max[axis].max(value);
            }
        }
        (min, max)
    }

    #[test]
    fn a_two_section_loft_is_a_closed_body_with_caps_and_the_kernel_builds_the_same_solid() {
        let body = loft_body(SweepEnds::NONE);
        let mesh = build_loft_mesh(&body).expect("the loft mesh");
        let (min, max) = mesh_bounds(&mesh);
        assert!((min[0] - 0.0).abs() < 1.0e-6 && (max[0] - 20.0).abs() < 1.0e-6, "x [{}, {}]", min[0], max[0]);
        assert!((min[2] - 0.0).abs() < 1.0e-6 && (max[2] - 100.0).abs() < 1.0e-6, "z [{}, {}]", min[2], max[2]);
        let volume = signed_volume(&mesh);
        let expected = 100.0 * (400.0 + 200.0 + 100.0) / 3.0;
        assert!((volume - expected).abs() < expected * 0.02, "a square frustum: {volume} vs {expected}");

        let mut kernel = TruckKernel::new();
        let handle = evaluate_constructive_body(&mut kernel, &body).expect("a kernel solid");
        let measured = kernel.measure(handle).expect("a measured body").volume;
        kernel.clear();
        assert!((measured - volume).abs() < volume.max(1.0) * 0.01, "kernel {measured} vs mesh {volume}");
    }

    #[test]
    fn a_collapsed_end_tapers_to_the_ring_centroid() {
        let body = loft_body(SweepEnds { start: SweepEnd::Cap, end: SweepEnd::Collapse });
        let mesh = build_loft_mesh(&body).expect("the loft mesh");
        let volume = signed_volume(&mesh);
        assert!(volume > 0.0 && volume < 30_000.0, "the pointed end leaves less than the prism: {volume}");
        let apex = [5.0, 5.0, 100.0];
        assert!(
            mesh.positions().iter().any(|point| (point[0].millimetres_f64() - apex[0]).abs() < 1.0e-6
                && (point[1].millimetres_f64() - apex[1]).abs() < 1.0e-6
                && (point[2].millimetres_f64() - apex[2]).abs() < 1.0e-6),
            "the collapsed end is the ring centroid"
        );
    }

    fn teardrop(scale: f64) -> Path {
        let points = [(0.0, -18.0), (10.0, -8.0), (8.0, 4.0), (0.0, 18.0), (-8.0, 4.0), (-10.0, -8.0)]
            .into_iter()
            .map(|(x, y)| [millimetres((x * scale) as i64), millimetres((y * scale) as i64)])
            .collect();
        Path::polyline(points, true).expect("a teardrop ring")
    }

    fn curved_spine() -> Vec<LoftSection> {
        let circle = Path::circle([Length::ZERO, Length::ZERO], millimetres(14)).expect("a circle");
        vec![
            LoftSection::new(teardrop(1.0), Placement::IDENTITY),
            LoftSection::new(
                circle,
                Placement::new(DVec3::new(15.0, 0.0, 50.0), geom::DQuat::from_rotation_y(0.3))
                    .expect("a bent middle section"),
            ),
            LoftSection::new(
                teardrop(0.5),
                Placement::new(
                    DVec3::new(0.0, 10.0, 100.0),
                    geom::DQuat::from_rotation_z(0.7) * geom::DQuat::from_rotation_y(-0.25),
                )
                .expect("a turned tip section"),
            ),
        ]
    }

    fn bounds_of(mesh: &Mesh) -> ([f64; 3], [f64; 3]) {
        mesh_bounds(mesh)
    }

    #[test]
    fn a_three_section_teardrop_and_circle_loft_along_a_curved_spine_is_one_closed_solid_with_caps() {
        let body = Constructive::loft(curved_spine(), SweepEnds::NONE).expect("a lofted body");
        let mesh = build_loft_mesh(&body).expect("the loft mesh");
        let volume = signed_volume(&mesh);
        assert!(volume > 0.0, "the closed shell is outward wound: {volume}");
        let (min, max) = bounds_of(&mesh);
        assert!(max[2] > 90.0, "the solid reaches the tip section along the curved spine: {min:?}..{max:?}");
        assert!(max[0] > 18.0, "and follows the bent middle section's origin: {min:?}..{max:?}");

        // The kernel builds the same shell into a measurable solid a boolean can cut.
        let mut kernel = TruckKernel::new();
        let handle = evaluate_constructive_body(&mut kernel, &body).expect("a kernel solid");
        let measured = kernel.measure(handle).expect("a measured body").volume;
        kernel.clear();
        assert!((measured - volume).abs() < volume.max(1.0) * 0.01, "kernel {measured} vs mesh {volume}");

        // Both ends are caps by default; a collapsed end closes the ring to its centroid and removes
        // that cap face, so the solid and its triangle count change.
        let both_caps = mesh.positions().len();
        let collapsed = Constructive::loft(curved_spine(), SweepEnds { start: SweepEnd::Cap, end: SweepEnd::Collapse })
            .expect("a pointed loft");
        let pointed = build_loft_mesh(&collapsed).expect("the pointed mesh");
        assert!(signed_volume(&pointed) > 0.0);
        assert_ne!(pointed.faces().len(), mesh.faces().len(), "the collapsed end is an apex, not a cap");
        assert!(both_caps > 0);
    }

    #[test]
    fn reversing_the_section_order_changes_the_solid() {
        let forward = Constructive::loft(curved_spine(), SweepEnds { start: SweepEnd::Cap, end: SweepEnd::Collapse })
            .expect("the forward loft");
        let mut reversed = forward.clone();
        reversed.reorder_loft_sections(&[2, 1, 0]).expect("reverse the order");
        let a = build_loft_mesh(&forward).expect("forward mesh");
        let b = build_loft_mesh(&reversed).expect("reversed mesh");
        let (volume_a, volume_b) = (signed_volume(&a), signed_volume(&b));
        assert!(volume_a > 0.0 && volume_b > 0.0);
        let (min_a, max_a) = bounds_of(&a);
        let (min_b, max_b) = bounds_of(&b);
        assert!(
            (volume_a - volume_b).abs() > volume_a.min(volume_b) * 1.0e-3 || min_a != min_b || max_a != max_b,
            "reversing the sections moves the collapsed end and changes the solid: {volume_a} vs {volume_b}"
        );
        assert_ne!(min_a, min_b, "the pointed end moved to the other section's place");
    }

    #[test]
    fn a_single_section_loft_is_refused_by_name() {
        let one = vec![LoftSection::new(teardrop(1.0), Placement::IDENTITY)];
        let error = Constructive::loft(one, SweepEnds::NONE).expect_err("a single section is no loft");
        assert!(error.to_string().contains("between 2 and 16"), "the refusal names the minimum: {error}");
    }

    #[test]
    fn a_loft_with_a_boolean_step_is_built_by_the_kernel_as_a_target() {
        let mut body = loft_body(SweepEnds::NONE);
        let block = Constructive::extrude(
            Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(30), millimetres(6)]).expect("a tool"),
            millimetres(20),
        )
        .expect("a block");
        let tool = model::BooleanTool::new(
            "Block",
            model::ToolBody::Constructive(block),
            Placement::new(DVec3::new(-5.0, -1.0, 30.0), geom::DQuat::IDENTITY).expect("a placement"),
        )
        .expect("a tool");
        body.push_boolean(model::Boolean::new(model::BooleanOp::Difference, tool)).expect("a step");
        let mut kernel = TruckKernel::new();
        let handle = evaluate_constructive_body(&mut kernel, &body).expect("the cut loft");
        let volume = kernel.measure(handle).expect("a measured body").volume;
        kernel.clear();
        let whole = 100.0 * (400.0 + 200.0 + 100.0) / 3.0;
        assert!(volume > 0.0 && volume < whole, "the block cut a channel: {volume} vs {whole}");
    }
}
