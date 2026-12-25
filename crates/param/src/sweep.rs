//! Builds the mesh of a swept constructive body: a section carried along a 3D guide (F1).
//!
//! This follows the extrusion's path: the document's model sweep compiles into the frames
//! `geom::sweep::sweep_frames` derives, the profile is the constructive body's own sampled ring,
//! and the closed triangle shell comes from `kernel::sweep_mesh`, the one definition the viewport
//! mesh and the geometry kernel's solid share (ADR 0353). The shell is in millimetres and becomes
//! the document mesh's whole micrometres at this boundary.

use kernel::{KernelError, MeshBody};
use model::{Constructive, Mesh, Sweep};

use crate::ParamError;

/// The kernel profile of a swept body's section: the constructive body's own ring, sampled.
///
/// A swept section carries no holes, so a body whose outline names one is refused rather than
/// swept without it.
pub(crate) fn sweep_profile(constructive: &Constructive) -> Result<kernel::Profile, ParamError> {
    let profile = crate::profile::profile_of_document_outline(constructive)?;
    if !profile.holes.is_empty() {
        return Err(ParamError::SweepMesh("a swept section carries no hole".into()));
    }
    Ok(profile)
}

/// The kernel sweep of a model sweep: the sampled frames placed as `origin + x*u + y*v` per
/// section point, with the scale folded into the frame's axes so a collapsed end lands on its
/// point.
pub(crate) fn kernel_sweep(sweep: &Sweep) -> Result<kernel::Sweep, ParamError> {
    let frames =
        geom::sweep::sweep_frames(&sweep.geom_stations(), sweep.orientation().radians_f64(), None, sweep.geom_ends())
            .map_err(model::SweepError::from)?;
    let frames: Vec<kernel::SweepFrame> = frames
        .iter()
        .map(|frame| kernel::SweepFrame { origin: frame.origin, x: frame.x * frame.scale, y: frame.y * frame.scale })
        .collect();
    Ok(kernel::Sweep::new(frames, sweep.geom_ends())?)
}

/// Builds the document mesh of one swept constructive body.
pub fn build_sweep_mesh(constructive: &Constructive) -> Result<Mesh, ParamError> {
    let sweep = constructive
        .sweep_feature()
        .ok_or_else(|| ParamError::SweepMesh("the constructive body is not built on a sweep".into()))?;
    let profile = sweep_profile(constructive)?;
    let body = kernel_sweep(sweep)?;
    let shell = kernel::sweep_mesh(&profile, &body)?;
    mesh_from_shell(&shell)
}

/// Turns a closed triangle shell in millimetres into a document mesh with whole micrometres.
pub(crate) fn mesh_from_shell(shell: &MeshBody) -> Result<Mesh, ParamError> {
    let mut positions = Vec::with_capacity(shell.positions().len());
    for point in shell.positions() {
        positions.push([coordinate(point.x)?, coordinate(point.y)?, coordinate(point.z)?]);
    }
    let faces: Vec<Vec<u32>> =
        shell.triangles().iter().map(|triangle| vec![triangle[0], triangle[1], triangle[2]]).collect();
    Mesh::new(positions, faces).map_err(ParamError::from)
}

/// Converts one shell coordinate in millimetres into a document length.
fn coordinate(value: f64) -> Result<units::Length, ParamError> {
    units::Length::from_millimetres_f64(value)
        .ok_or_else(|| ParamError::SweepMesh(format!("a swept body vertex {value} mm is not a document length")))
}

/// Converts a shell into the kernel error a backend answers with.
pub(crate) fn shell_error(error: ParamError) -> KernelError {
    KernelError::InvalidInput(error.to_string())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use geom::DVec3;
    use kernel::SolidKernel;
    use kernel_truck::TruckKernel;
    use model::{Constructive, Feature, Mesh, Path, Sweep, SweepEnd, SweepEnds, SweepStation};
    use testkit::millimetres;
    use units::{Degrees, Length};

    use super::*;
    use crate::evaluate_constructive_body;

    fn point(x: i64, y: i64, z: i64) -> [Length; 3] {
        [millimetres(x), millimetres(y), millimetres(z)]
    }

    fn section() -> Path {
        Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(20), millimetres(10)]).expect("a section")
    }

    fn sweep_body(stations: Vec<SweepStation>, orientation: Degrees, ends: SweepEnds) -> Constructive {
        let sweep = Sweep::new(stations, orientation, ends).expect("a sweep");
        Constructive::new(section(), Vec::new(), vec![Feature::Sweep(sweep)]).expect("a swept body")
    }

    fn straight() -> Vec<SweepStation> {
        vec![SweepStation::at(point(0, 0, 0)), SweepStation::at(point(0, 0, 100))]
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
    fn a_straight_sweep_is_a_closed_body_over_its_guide_length() {
        let body = sweep_body(straight(), Degrees::ZERO, SweepEnds::NONE);
        let mesh = build_sweep_mesh(&body).expect("the swept mesh");
        let (min, max) = mesh_bounds(&mesh);
        assert!((min[0] - 0.0).abs() < 1e-6 && (max[0] - 20.0).abs() < 1e-6, "x [{}, {}]", min[0], max[0]);
        assert!((min[1] - 0.0).abs() < 1e-6 && (max[1] - 10.0).abs() < 1e-6, "y [{}, {}]", min[1], max[1]);
        assert!((min[2] - 0.0).abs() < 1e-6 && (max[2] - 100.0).abs() < 1e-6, "z [{}, {}]", min[2], max[2]);
        assert!((signed_volume(&mesh) - 20.0 * 10.0 * 100.0).abs() < 1.0, "volume {}", signed_volume(&mesh));
        // The caps are triangulated, the sides are quads: 4 side quads (8 triangles) and two caps
        // of two triangles each.
        assert_eq!(mesh.faces().len(), 12, "closed caps and four sides");
        assert_eq!(mesh.positions().len(), 8);
    }

    #[test]
    fn a_tapered_twisted_arc_is_one_closed_solid_and_keeps_the_oblique_plane() {
        let stations = vec![
            SweepStation::at(point(0, 0, 0)),
            SweepStation {
                at: point(40, 0, 80),
                via: Some(point(28, 0, 40)),
                scale: 500,
                twist: Degrees::from_millidegrees(90_000),
            },
        ];
        let ends = SweepEnds { start: SweepEnd::Cap, end: SweepEnd::Collapse };
        let body = sweep_body(stations.clone(), Degrees::from_millidegrees(20_000), ends);
        let mesh = build_sweep_mesh(&body).expect("the swept mesh");
        let volume = signed_volume(&mesh);
        assert!(volume > 0.0, "the mesh is wound outward, volume {volume}");
        assert!(volume < 20.0 * 10.0 * 100.0, "the taper and the shorter curved length leave less: {volume}");
        let (min, max) = mesh_bounds(&mesh);
        assert!((max[2] - 80.0).abs() < 15.0, "the arc ends near z=80: {min:?}..{max:?}");
        // A collapsed end has no cap: its last triangle fans to the apex at the last station.
        let apex = [40.0, 0.0, 80.0];
        assert!(
            mesh.positions().iter().any(|p| (p[0].millimetres_f64() - apex[0]).abs() < 1e-6
                && p[1].millimetres_f64().abs() < 1e-6
                && (p[2].millimetres_f64() - apex[2]).abs() < 1e-6),
            "the collapsed tip is an apex vertex"
        );

        // The kernel builds the same shell into a measurable solid a boolean can cut.
        let mut kernel = TruckKernel::new();
        let handle = evaluate_constructive_body(&mut kernel, &body).expect("a kernel solid");
        let measured = kernel.measure(handle).expect("a measured body").volume;
        kernel.clear();
        assert!((measured - volume).abs() < volume.max(1.0) * 0.01, "kernel {measured} vs mesh {volume}");
    }

    #[test]
    fn a_twist_turns_the_section_and_a_scale_tapers_it() {
        let plain = sweep_body(
            vec![SweepStation::at(point(0, 0, 0)), SweepStation::at(point(0, 0, 100))],
            Degrees::ZERO,
            SweepEnds::NONE,
        );
        let tapered = sweep_body(
            vec![
                SweepStation::at(point(0, 0, 0)),
                SweepStation { at: point(0, 0, 100), via: None, scale: 500, twist: Degrees::ZERO },
            ],
            Degrees::ZERO,
            SweepEnds::NONE,
        );
        let twisted = sweep_body(
            vec![
                SweepStation::at(point(0, 0, 0)),
                SweepStation {
                    at: point(0, 0, 100),
                    via: None,
                    scale: 1_000,
                    twist: Degrees::from_millidegrees(90_000),
                },
            ],
            Degrees::ZERO,
            SweepEnds::NONE,
        );
        let plain_volume = signed_volume(&build_sweep_mesh(&plain).expect("mesh"));
        let tapered_volume = signed_volume(&build_sweep_mesh(&tapered).expect("mesh"));
        let twisted_volume = signed_volume(&build_sweep_mesh(&twisted).expect("mesh"));
        // A linear taper from scale 1.0 to 0.5 leaves a frustum: mean area factor (1 + 0.5 + 0.25)/3.
        let expected = plain_volume * (1.0 + 0.5 + 0.25) / 3.0;
        assert!((tapered_volume - expected).abs() < plain_volume * 0.01, "tapered {tapered_volume} vs {expected}");
        // A twist keeps the area, so the volume is the plain one; the bounds swap x and y at the ends.
        assert!(
            (twisted_volume - plain_volume).abs() < plain_volume * 0.05,
            "twisted {twisted_volume} vs {plain_volume}"
        );
        let (min, max) = mesh_bounds(&build_sweep_mesh(&twisted).expect("mesh"));
        assert!(min[0] <= -10.0 + 1e-6, "the quarter-turned end turns x 10 into −10: {min:?}..{max:?}");
        assert!(max[1] >= 20.0 - 1e-6, "and the section's width 20 stands along y: {min:?}..{max:?}");
    }

    #[test]
    fn a_sweep_with_a_boolean_step_is_built_by_the_kernel_as_a_cutter_and_target() {
        let mut body = sweep_body(straight(), Degrees::ZERO, SweepEnds::NONE);
        // A block cuts a notch through the sweep's side; the step freezes the block's body.
        let block = Constructive::extrude(
            Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(30), millimetres(5)]).expect("a tool"),
            millimetres(20),
        )
        .expect("a block");
        let tool = model::BooleanTool::new(
            "Block",
            model::ToolBody::Constructive(block),
            model::Placement::new(DVec3::new(-5.0, -1.0, 30.0), geom::DQuat::IDENTITY).expect("a placement"),
        )
        .expect("a tool");
        body.push_boolean(model::Boolean::new(model::BooleanOp::Difference, tool)).expect("a step");

        let mut kernel = TruckKernel::new();
        let handle = evaluate_constructive_body(&mut kernel, &body).expect("the cut sweep");
        let volume = kernel.measure(handle).expect("a measured body").volume;
        kernel.clear();
        let whole = 20.0 * 10.0 * 100.0;
        assert!(volume > 0.0 && volume < whole, "the notch removed material: {volume} vs {whole}");
    }

    #[test]
    fn a_document_sweep_exposes_tensor_product_nurbs_sides_through_the_port() {
        let body = sweep_body(straight(), Degrees::ZERO, SweepEnds::NONE);
        let sweep = body.sweep_feature().expect("the sweep feature");
        let profile = sweep_profile(&body).expect("the section profile");
        let frames = kernel_sweep(sweep).expect("the kernel sweep frames");
        let kernel = TruckKernel::new();
        let surfaces = kernel.sweep_surfaces(&profile, &frames).expect("the sweep side surfaces");
        assert!(!surfaces.is_closed_path());
        let side = surfaces.sides().first().expect("one side surface");
        let (u0, u1) = side.domain_u();
        let (v0, v1) = side.domain_v();
        let start = side.point(u0, (v0 + v1) * 0.5);
        let end = side.point(u1, (v0 + v1) * 0.5);
        assert!((start - end).length() < 1.0e-9, "the closed profile seam meets: {start:?} vs {end:?}");
        for index in 0..=4 {
            let v = v0 + (v1 - v0) * index as f64 / 4.0;
            let normal = side.normal((u0 + u1) * 0.125, v);
            assert!(normal.is_finite() && (normal.length() - 1.0).abs() < 1.0e-9, "normal {normal:?}");
        }
        let mesh = side.tessellate(4, 2).expect("the tessellated side surface");
        assert_eq!(mesh.vertex_count(), 5 * 3);
        assert_eq!(mesh.triangle_count(), 4 * 2 * 2);

        // The curvature-adaptive tessellation of the same sweep surface returns a valid mesh
        // whose vertices stay on the surface and whose indices are all in range.
        let adaptive = side.tessellate_adaptive(0.05).expect("adaptive side surface");
        assert!(adaptive.triangle_count() >= 2);
        assert_eq!(adaptive.positions.len(), adaptive.normals.len());
        assert_eq!(adaptive.indices.len(), adaptive.triangle_count() * 3);
        let vertices = u32::try_from(adaptive.positions.len()).expect("vertex count fits");
        assert!(adaptive.indices.iter().all(|index| *index < vertices));
        assert!(adaptive.positions.iter().flatten().all(|value| value.is_finite()));
        assert!(adaptive.normals.iter().flatten().all(|value| value.is_finite()));
        for (u, v) in [(u0, v0), (u1, v0), (u1, v1), (u0, v1)] {
            let expected = side.point(u, v);
            assert!(
                adaptive.positions.iter().any(|position| {
                    (f64::from(position[0]) - expected.x).abs() < 1.0e-3
                        && (f64::from(position[1]) - expected.y).abs() < 1.0e-3
                        && (f64::from(position[2]) - expected.z).abs() < 1.0e-3
                }),
                "the domain corner ({u}, {v}) is a mesh vertex"
            );
        }

        // Bishop frames are available through the same port for a curved trajectory.
        let curved = vec![
            geom::DVec3::ZERO,
            geom::DVec3::new(10.0, 0.0, 30.0),
            geom::DVec3::new(0.0, 10.0, 60.0),
            geom::DVec3::new(-10.0, 0.0, 90.0),
        ];
        let bishop = kernel.bishop_frames(&curved, false).expect("Bishop frames");
        assert_eq!(bishop.len(), curved.len());
        assert!(bishop.windows(2).all(|pair| pair[0].x.dot(pair[1].x) > 0.0), "no frame flip");
    }

    #[test]
    fn a_section_that_cannot_be_swept_is_a_named_refusal() {
        let open =
            Path::polyline(vec![[Length::ZERO, Length::ZERO], [millimetres(10), Length::ZERO]], false).expect("open");
        let sweep = Sweep::new(straight(), Degrees::ZERO, SweepEnds::NONE).expect("sweep");
        assert!(matches!(
            Constructive::new(open, Vec::new(), vec![Feature::Sweep(sweep.clone())]),
            Err(model::ConstructiveError::OpenPath)
        ));
        let hole = Path::rectangle([millimetres(4), millimetres(2)], [millimetres(8), millimetres(6)]).expect("hole");
        assert!(matches!(
            Constructive::new(section(), vec![hole], vec![Feature::Sweep(sweep.clone())]),
            Err(model::ConstructiveError::Sweep(model::SweepError::SectionHole))
        ));
        // A zero-length leg is refused when the sweep is stored.
        assert!(
            Sweep::new(
                vec![SweepStation::at(point(0, 0, 0)), SweepStation::at(point(0, 0, 0))],
                Degrees::ZERO,
                SweepEnds::NONE
            )
            .is_err()
        );
        assert!(Sweep::new(straight(), Degrees::from_millidegrees(90_000), SweepEnds::NONE).is_err());
    }
}
