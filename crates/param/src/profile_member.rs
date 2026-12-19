//! Builds the mesh of a furniture profile: a section swept along a straight or bent guide.
//!
//! This is the one definition of the shape (ADR 0349, ADR 0354): the member compiles its guide,
//! section placement, tangent orientation, end trims and cut planes into one call of the shared
//! sweep — `model::placed_section_mm` is the placed section ring and `model::member_frames` the
//! sampled frames of the trimmed guide with each end's cut applied — and the closed shell comes from
//! `kernel::sweep_mesh`, the one sweep the viewport and the kernel share. No second guide or mesh
//! implementation lives here.

use geom::DVec2;
use kernel::{Profile, Sweep, SweepFrame};
use model::ProfileMember;

use crate::ParamError;

/// Builds the document mesh of one profile linear member.
pub fn build_profile_member_mesh(member: &ProfileMember) -> Result<model::Mesh, ParamError> {
    let section = model::placed_section_mm(member)?;
    if section.len() < 3 {
        return Err(ParamError::ProfileMesh("the profile section encloses no area".into()));
    }
    let profile = Profile::new(section.iter().map(|&(u, v)| DVec2::new(u, v)).collect(), Vec::new())?;
    let frames = model::member_frames(member)?;
    if frames.len() < 2 {
        return Err(ParamError::ProfileMesh("the trims leave no length to sweep".into()));
    }
    let frames: Vec<SweepFrame> = frames
        .iter()
        .map(|frame| SweepFrame { origin: frame.origin, x: frame.x * frame.scale, y: frame.y * frame.scale })
        .collect();
    let sweep = Sweep::new(frames, geom::sweep::SweepEnds::default())?;
    let shell = kernel::sweep_mesh(&profile, &sweep)?;
    crate::sweep::mesh_from_shell(&shell)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use geom::DVec3;
    use model::{EndCut, EndTreatment, Path, ProfileEnds, ProfileGuide, SectionPlacement};
    use units::{Degrees, Length};

    fn mm(value: i64) -> Length {
        Length::from_millimetres(value).expect("a length")
    }

    fn section() -> Path {
        Path::rectangle([Length::ZERO, Length::ZERO], [mm(40), mm(20)]).expect("rectangle")
    }

    fn member(guide: ProfileGuide, ends: ProfileEnds) -> ProfileMember {
        ProfileMember::new(section(), None, guide, SectionPlacement::IDENTITY, ends).expect("member")
    }

    /// The measured box of a document mesh in millimetres.
    fn bounds(mesh: &model::Mesh) -> ([f64; 3], [f64; 3]) {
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

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn a_section_sweeps_straight_along_z() {
        let mesh =
            build_profile_member_mesh(&member(ProfileGuide::straight(mm(600)).expect("guide"), ProfileEnds::NONE))
                .expect("mesh");
        let (min, max) = bounds(&mesh);
        assert!(close(min[0], 0.0) && close(max[0], 40.0), "x {min:?}..{max:?}");
        assert!(close(min[1], 0.0) && close(max[1], 20.0), "y {min:?}..{max:?}");
        assert!(close(min[2], 0.0) && close(max[2], 600.0), "z {min:?}..{max:?}");
    }

    #[test]
    fn a_positive_radius_bends_toward_plus_x_and_a_negative_one_toward_minus_x() {
        let ends = ProfileEnds::NONE;
        let guide = ProfileGuide::bent(mm(200), mm(100), mm(50)).expect("positive radius");
        let positive = build_profile_member_mesh(&member(guide, ends)).expect("mesh");
        let (min, max) = bounds(&positive);
        assert!(close(min[0], 0.0) && close(max[0], 150.0), "positive bend toward +X: {min:?}..{max:?}");
        assert!(close(min[2], 0.0) && close(max[2], 250.0), "z reaches the arc top: {min:?}..{max:?}");
        assert!(close(min[1], 0.0) && close(max[1], 20.0), "the section stays square to Y");

        let guide = ProfileGuide::bent(mm(200), mm(100), Length::from_micrometres(-50_000)).expect("negative radius");
        let negative = build_profile_member_mesh(&member(guide, ends)).expect("mesh");
        let (min, max) = bounds(&negative);
        assert!(close(min[0], -150.0), "negative bend runs toward −X: {min:?}..{max:?}");
        assert!(close(max[0], 40.0), "the section still stands on +X at the start: {min:?}..{max:?}");
        assert!(close(min[2], 0.0) && close(max[2], 290.0), "the end frame turns the section up: {min:?}..{max:?}");
    }

    #[test]
    fn an_end_cut_tilts_the_end_face_at_the_stated_plane_angle() {
        let ends = ProfileEnds {
            start: EndTreatment::default(),
            end: EndTreatment { trim: Length::ZERO, cut: EndCut::Width { angle: Degrees::from_millidegrees(45_000) } },
        };
        let mesh =
            build_profile_member_mesh(&member(ProfileGuide::straight(mm(100)).expect("guide"), ends)).expect("mesh");
        let (_, max) = bounds(&mesh);
        // The cut plane through the end station z = 100 tilts by 45° around X, so the far corner of
        // the 20 mm tall section reaches z = 120.
        assert!(close(max[2], 120.0), "the end reaches z=120: {max:?}");
        // Every end-cap vertex lies on the plane: normal (0, -sin45, cos45) through (0, 0, 100).
        let angle = std::f64::consts::FRAC_PI_4;
        let normal = DVec3::new(0.0, -(angle.sin()), angle.cos());
        let count = mesh.positions().len() / 2;
        let end_vertices: Vec<DVec3> = mesh.positions()[count..]
            .iter()
            .map(|p| DVec3::new(p[0].millimetres_f64(), p[1].millimetres_f64(), p[2].millimetres_f64()))
            .collect();
        assert_eq!(end_vertices.len(), 4);
        for point in &end_vertices {
            let distance = normal.dot(DVec3::new(point.x, point.y, point.z - 100.0));
            assert!(distance.abs() < 1e-2, "a cap vertex stands off the cut plane: {distance}");
        }

        let ends = ProfileEnds {
            start: EndTreatment::default(),
            end: EndTreatment { trim: Length::ZERO, cut: EndCut::Height { angle: Degrees::from_millidegrees(45_000) } },
        };
        let mesh =
            build_profile_member_mesh(&member(ProfileGuide::straight(mm(100)).expect("guide"), ends)).expect("mesh");
        let (_, max) = bounds(&mesh);
        // The height cut rotates around Y by +45°, pulling the x = 40 corner back to z = 60.
        assert!(close(max[2], 100.0), "no point passes z=100: {max:?}");
        let count = mesh.positions().len() / 2;
        let end_z: Vec<f64> = mesh.positions()[count..].iter().map(|p| p[2].millimetres_f64()).collect();
        let min_end = end_z.iter().copied().fold(f64::INFINITY, f64::min);
        let max_end = end_z.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        assert!(close(min_end, 60.0), "the x=40 corner is cut back to z=60, got {min_end}");
        assert!(close(max_end, 100.0), "the x=0 corner stays at z=100, got {max_end}");
    }

    #[test]
    fn trims_change_the_length_without_moving_the_guide_start_frame() {
        let untrimmed = member(ProfileGuide::straight(mm(100)).expect("guide"), ProfileEnds::NONE);
        let ends = ProfileEnds {
            start: EndTreatment { trim: mm(20), cut: EndCut::None },
            end: EndTreatment { trim: mm(10), cut: EndCut::None },
        };
        let trimmed = member(ProfileGuide::straight(mm(100)).expect("guide"), ends);
        assert_eq!(trimmed.developed_length(), mm(70));
        let (min, max) = bounds(&build_profile_member_mesh(&trimmed).expect("mesh"));
        assert!(close(min[2], 20.0) && close(max[2], 90.0), "body spans 20..90: {min:?}..{max:?}");
        // The trimmed body starts at the trim station, carrying the start station's frame: the
        // guide record itself is untouched, so station zero is still the local origin.
        let frames = model::member_frames(&trimmed).expect("the trimmed frames");
        let first = frames.first().expect("a first frame");
        assert_eq!(first.origin, DVec3::new(0.0, 0.0, 20.0), "the body starts at the trimmed station");
        assert_eq!(first.tangent, DVec3::new(0.0, 0.0, 1.0), "the start tangent is still +Z");
        assert_eq!(trimmed.guide(), untrimmed.guide(), "the guide record is untouched");
    }

    #[test]
    fn a_tangent_orientation_keeps_the_section_perpendicular_or_tilts_it_by_the_fixed_angle() {
        let straight = ProfileGuide::straight(mm(100)).expect("guide");
        let perpendicular = member(straight, ProfileEnds::NONE);
        let frames = model::member_frames(&perpendicular).expect("frames");
        for frame in &frames {
            assert!((frame.z.dot(frame.tangent) - 1.0).abs() < 1e-9, "the default plane is square to the tangent");
        }
        let (min, max) = bounds(&build_profile_member_mesh(&perpendicular).expect("mesh"));
        assert!(close(max[2], 100.0), "no point passes z=100: {max:?}");
        assert!(close(min[2], 0.0), "the section stands at z=0: {min:?}");

        let mut tilted = member(ProfileGuide::straight(mm(100)).expect("guide"), ProfileEnds::NONE);
        tilted.set_orientation(Degrees::from_millidegrees(30_000)).expect("a 30° tilt");
        let frames = model::member_frames(&tilted).expect("frames");
        for frame in &frames {
            let slant = frame.z.dot(frame.tangent);
            assert!((slant - 30.0_f64.to_radians().cos()).abs() < 1e-9, "the plane keeps one obliqueness");
        }
        let (_, max) = bounds(&build_profile_member_mesh(&tilted).expect("mesh"));
        // The 20 mm tall section tilts along the 30° plane at the far end: z = 100 + 20 sin 30°.
        assert!(close(max[2], 110.0), "the oblique section lifts the end to z=110: {max:?}");
        assert!(
            tilted.set_orientation(Degrees::from_millidegrees(90_000)).is_err(),
            "a right angle tilts the plane into the tangent and is refused"
        );
    }
}
