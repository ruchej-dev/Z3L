//! Builds the mesh of a profile linear member: a section swept along a straight or bent guide.
//!
//! This is the one definition of the shape (ADR 0349): the viewport draws it, the mesh cache keys
//! the member payload, and a collapse would bake exactly these triangles. The section is sampled
//! from its closed contour, placed in the local `XY` plane, swept along the guide's stations, and
//! capped at both ends with the cut planes. The mesh builder in `crates/model/src/profile_member.rs`
//! states the same guide formula for the measured box; the two must agree.

use geom::{DVec3, triangulate_face};
use model::{EndCut, MAX_SECTION_POINTS, ProfileGuide, ProfileMember, SECTION_TOLERANCE_UM, SectionPlacement};
use units::Length;

use crate::ParamError;

/// Largest arc step between two stations, in radians (5 degrees): the same station budget the bent
/// panel uses, so a curved profile reads round instead of faceted.
const MAX_ARC_STEP_RAD: f64 = 5.0 * std::f64::consts::PI / 180.0;

/// The guide frame at a station in millimetres: its origin and its three axes.
fn guide_frame(guide: ProfileGuide, station_mm: f64) -> (DVec3, DVec3, DVec3, DVec3) {
    let x_identity = DVec3::new(1.0, 0.0, 0.0);
    let y_identity = DVec3::new(0.0, 1.0, 0.0);
    let z_identity = DVec3::new(0.0, 0.0, 1.0);
    match guide {
        ProfileGuide::Straight { .. } => (DVec3::new(0.0, 0.0, station_mm), x_identity, y_identity, z_identity),
        ProfileGuide::Bent { length_x, length_y, radius } => {
            let first = length_x.millimetres_f64();
            let second = length_y.millimetres_f64();
            let signed = radius.millimetres_f64();
            let magnitude = signed.abs();
            let sign = if signed < 0.0 { -1.0 } else { 1.0 };
            let arc = magnitude * std::f64::consts::FRAC_PI_2;
            let arc_end = first + arc;
            let total = arc_end + second;
            let (origin, phi) = if station_mm <= first {
                (DVec3::new(0.0, 0.0, station_mm), 0.0)
            } else if station_mm <= arc_end && magnitude > 0.0 {
                let theta = (station_mm - first) / magnitude;
                let phi = sign * theta;
                (DVec3::new(sign * magnitude * (1.0 - theta.cos()), 0.0, first + magnitude * theta.sin()), phi)
            } else {
                let phi = sign * std::f64::consts::FRAC_PI_2;
                let end = DVec3::new(sign * magnitude, 0.0, first + magnitude);
                let tangent = DVec3::new(sign, 0.0, 0.0);
                let extra = if station_mm > total {
                    station_mm - total
                } else if station_mm > arc_end {
                    station_mm - arc_end
                } else {
                    0.0
                };
                (end + tangent * extra, phi)
            };
            let (sin, cos) = phi.sin_cos();
            (origin, DVec3::new(cos, 0.0, -sin), y_identity, DVec3::new(sin, 0.0, cos))
        }
    }
}

/// Rounds a millimetre coordinate into a document length, refusing a value outside the range.
fn coordinate(value: f64) -> Result<Length, ParamError> {
    if !value.is_finite() || value < -1.0e6 || value > 1.0e6 {
        return Err(ParamError::ProfileMesh("a profile member coordinate is out of the document's range".into()));
    }
    Length::from_millimetres_f64(value)
        .ok_or_else(|| ParamError::ProfileMesh("a profile member coordinate is not a representable length".into()))
}

/// The section points after the placement, in millimetres, counter-clockwise in the local plane.
fn placed_section(member: &ProfileMember) -> Result<Vec<(f64, f64)>, ParamError> {
    let contour = member.section().to_contour()?;
    let points = contour.sampled_points(SECTION_TOLERANCE_UM)?;
    if points.len() > MAX_SECTION_POINTS {
        return Err(ParamError::ProfileMesh(format!(
            "the profile section samples to more than {MAX_SECTION_POINTS} points"
        )));
    }
    let placement: SectionPlacement = member.placement();
    let turn = placement.turn.radians_f64();
    let (sin, cos) = turn.sin_cos();
    let mut placed = Vec::with_capacity(points.len());
    for point in points {
        let mut x = point[0].millimetres_f64();
        let mut y = point[1].millimetres_f64();
        if placement.mirror_x {
            x = -x;
        }
        if placement.mirror_y {
            y = -y;
        }
        placed.push((
            x * cos - y * sin + placement.offset_x.millimetres_f64(),
            x * sin + y * cos + placement.offset_y.millimetres_f64(),
        ));
    }
    // The sweep's outward winding assumes a counter-clockwise ring; a ring drawn the other way is
    // reversed here rather than producing an inside-out body.
    let mut twice_area = 0.0_f64;
    for (index, current) in placed.iter().enumerate() {
        let next = placed.get((index + 1) % placed.len()).copied().unwrap_or(*current);
        twice_area += current.0 * next.1 - next.0 * current.1;
    }
    if twice_area < 0.0 {
        placed.reverse();
    }
    if placed.len() < 3 || twice_area.abs() <= 1.0e-9 {
        return Err(ParamError::ProfileMesh("the profile section encloses no area".into()));
    }
    Ok(placed)
}

/// The stations of the guide between the two trimmed ends, in ascending order, in millimetres.
fn stations(member: &ProfileMember) -> Vec<f64> {
    let total = member.guide().developed_mm();
    let start = member.ends().start.trim.millimetres_f64();
    let end = total - member.ends().end.trim.millimetres_f64();
    let mut out = vec![start];
    if let ProfileGuide::Bent { length_x, radius, .. } = member.guide() {
        let first = length_x.millimetres_f64();
        let magnitude = radius.millimetres_f64().abs();
        let arc = magnitude * std::f64::consts::FRAC_PI_2;
        let arc_end = first + arc;
        let from = start.max(first);
        let to = end.min(arc_end);
        if to > from && magnitude > 0.0 {
            let sweep = (to - from) / magnitude;
            let steps = ((sweep / MAX_ARC_STEP_RAD).ceil() as usize).clamp(1, 72);
            for step in 0..=steps {
                let station = from + (to - from) * step as f64 / steps as f64;
                if station > start && station < end {
                    out.push(station);
                }
            }
        }
    }
    if end > start {
        out.push(end);
    }
    out.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    out.dedup_by(|a, b| (*a - *b).abs() <= 1.0e-9);
    out
}

/// Builds the document mesh of one profile linear member.
pub fn build_profile_member_mesh(member: &ProfileMember) -> Result<model::Mesh, ParamError> {
    let section = placed_section(member)?;
    let station_list = stations(member);
    if station_list.len() < 2 {
        return Err(ParamError::ProfileMesh("the trims leave no length to sweep".into()));
    }
    let count = section.len();
    let last = station_list.len().saturating_sub(1);
    let mut positions: Vec<DVec3> = Vec::with_capacity(station_list.len().saturating_mul(count));
    for (index, &station) in station_list.iter().enumerate() {
        let cut = if index == 0 {
            member.ends().start.cut
        } else if index == last {
            member.ends().end.cut
        } else {
            EndCut::None
        };
        let (origin, x_axis, y_axis, z_axis) = guide_frame(member.guide(), station);
        for &(u, v) in &section {
            let w = match cut {
                EndCut::None => 0.0,
                EndCut::Width { angle } => v * angle.radians_f64().tan(),
                EndCut::Height { angle } => -u * angle.radians_f64().tan(),
            };
            positions.push(origin + x_axis * u + y_axis * v + z_axis * w);
        }
    }
    let index_of =
        |ring: usize, vertex: usize| -> u32 { (ring.saturating_mul(count).saturating_add(vertex % count)) as u32 };
    let mut faces: Vec<Vec<u32>> = Vec::new();
    // Side quads: [A_j, A_{j+1}, B_{j+1}, B_j] winds outward for a CCW section swept along a frame
    // whose `x × y = z`.
    for ring in 0..last {
        for vertex in 0..count {
            let next = (vertex + 1) % count;
            faces.push(vec![
                index_of(ring, vertex),
                index_of(ring, next),
                index_of(ring + 1, next),
                index_of(ring + 1, vertex),
            ]);
        }
    }
    // End caps, triangulated in their own planes. The start cap faces backward, so its ring is
    // triangulated in reverse; the end cap keeps the ring's order.
    let ring_points = |ring: usize, reversed: bool| -> Vec<DVec3> {
        let mut points: Vec<DVec3> =
            (0..count).map(|vertex| positions.get(ring * count + vertex).copied().unwrap_or(DVec3::ZERO)).collect();
        if reversed {
            points.reverse();
        }
        points
    };
    for (ring, reversed) in [(0usize, true), (last, false)] {
        let points = ring_points(ring, reversed);
        let triangles = triangulate_face(&points)
            .map_err(|error| ParamError::ProfileMesh(format!("the profile end cap cannot be triangulated: {error}")))?;
        for triangle in triangles {
            let map = |local: u32| -> u32 {
                let local = local as usize;
                if reversed {
                    index_of(ring, count.saturating_sub(1).saturating_sub(local % count))
                } else {
                    index_of(ring, local)
                }
            };
            faces.push(vec![map(triangle[0]), map(triangle[1]), map(triangle[2])]);
        }
    }
    let mut document_positions: Vec<[Length; 3]> = Vec::with_capacity(positions.len());
    for point in positions {
        document_positions.push([coordinate(point.x)?, coordinate(point.y)?, coordinate(point.z)?]);
    }
    model::Mesh::new(document_positions, faces).map_err(ParamError::from)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use model::{EndTreatment, Path, ProfileEnds};
    use units::Degrees;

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
        let frame = guide_frame(trimmed.guide(), 0.0);
        assert_eq!(frame.0, DVec3::ZERO, "station zero is still the local origin");
        assert_eq!(frame.3, DVec3::new(0.0, 0.0, 1.0), "the start tangent is still +Z");
        assert_eq!(trimmed.guide(), untrimmed.guide(), "the guide record is untouched");
    }
}
