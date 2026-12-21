//! Contact-plane mate candidates, scoring, hysteresis and magnetic orientation snapping (U217).
//!
//! One body may carry several contact planes and a host several target planes, so carrying or
//! turning a piece near a neighbour leaves several valid pairs. This module collects the valid
//! `(source, target)` pairs within a screen catch radius, scores each by the screen distance from the
//! pointer to the target plane plus the minimal rotation and translation the piece would need, and
//! chooses one with hysteresis so two close candidates do not flip-flop under a still hand.
//!
//! The module reads the document and computes placements; it never writes it. The gesture calls
//! [`crate::contact_mate::collect_candidates`] to preview a mate and dispatches the one
//! `node.contact.place` command on the confirm.

use std::collections::BTreeSet;

use eframe::egui::{Pos2, Rect};
use geom::DVec3;
use model::{ContactPlane, ContactPlaneId, Id, Placement, Project};
use scene::Camera;
use units::{Degrees, Length};

use crate::gizmo_math::{ray_to, screen_point};

/// How far from the pointer, in points, a target contact plane may be and stay a candidate.
pub(crate) const CONTACT_CATCH_RADIUS_POINTS: f32 = 48.0;

/// How much better a rival candidate must score before it takes over from the active one.
///
/// 28 % sits inside the task's 25 to 30 % hysteresis band: a hand hovering on the seam between two
/// faces keeps the pair it already showed instead of flickering between two.
pub(crate) const CONTACT_HYSTERESIS: f64 = 0.28;

/// Radius in points around a candidate's projected marker that counts as clicking the marker.
pub(crate) const CONTACT_MARKER_RADIUS_POINTS: f32 = 9.0;

/// Screen-distance weight, in points, of one degree of minimal mating rotation.
const ROTATION_WEIGHT: f64 = 0.25;

/// Screen-distance weight, in points, of one millimetre of minimal mating translation.
const TRANSLATION_WEIGHT: f64 = 0.05;

/// Scores closer than this are a tie: none snaps until the pointer rests over one plane.
const TIE_EPSILON: f64 = 1.0e-6;

/// Screen offset of a candidate's clickable marker badge from its plane origin, in points.
pub(crate) const MATE_MARKER_OFFSET: eframe::egui::Vec2 = eframe::egui::vec2(14.0, -14.0);

/// How close a source normal must be to opposing before a ring drag magnetically snaps it.
const MAGNET_TILT_DEGREES: f64 = 15.0;

/// How close to the target plane the source plane's origin must be for magnetic snapping, in mm.
const MAGNET_RADIUS_MM: f64 = 260.0;

/// How far along the target normal the source origin may sit for magnetic snapping, in mm.
const MAGNET_DEPTH_MM: f64 = 120.0;

/// The identity of one candidate pair: the host node and both named planes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct MateKey {
    /// The host node carrying the target plane.
    pub(crate) host: Id,
    /// The source plane on the moving body.
    pub(crate) source_plane: ContactPlaneId,
    /// The target plane on the host.
    pub(crate) target_plane: ContactPlaneId,
}

/// One valid pair of a source contact plane and a target contact plane, with its preview.
#[derive(Clone, Debug)]
pub(crate) struct MateCandidate {
    /// The pair's identity for hysteresis and cycling.
    pub(crate) key: MateKey,
    /// The moving node.
    pub(crate) node: Id,
    /// The host node.
    pub(crate) host: Id,
    /// The source plane on the moving node.
    pub(crate) source_plane: ContactPlaneId,
    /// The target plane on the host.
    pub(crate) target_plane: ContactPlaneId,
    /// The moving node's placement relative to its parent after the mate.
    pub(crate) local: Placement,
    /// The moving node's world placement after the mate.
    pub(crate) world: Placement,
    /// The one command parameters the confirm would dispatch.
    pub(crate) place: engine::NodeContactPlace,
    /// The world point on the target plane where the source origin lands.
    pub(crate) point: DVec3,
    /// The target face's outward world normal.
    pub(crate) normal: DVec3,
    /// The target plane's world origin, projected as its screen marker.
    pub(crate) marker: Option<Pos2>,
    /// The combined screen, rotation and translation score; lower wins.
    pub(crate) score: f64,
    /// Whether the pointer is inside the target plane's projected outline.
    pub(crate) inside: bool,
}

/// Collects every valid mate pair within the pointer's catch radius, sorted by score.
///
/// `source_filter` fixes the source plane for an explicit mate, while `None` lets every plane of the
/// moving body compete. `skip` excludes the binding the piece already has, so a bound piece can
/// re-mate to another plane without matching itself. `start_world` is where the moving body stands
/// before the mate, used for the minimal rotation and translation terms of the score.
#[allow(clippy::too_many_arguments)]
pub(crate) fn collect_candidates(
    project: &Project,
    camera: Camera,
    viewport: Rect,
    pointer: Pos2,
    node: Id,
    source_filter: Option<ContactPlaneId>,
    skip: Option<MateKey>,
    start_world: Placement,
) -> Vec<MateCandidate> {
    let Some(parent) = project
        .parent_of(node)
        .and_then(|parent| project.world_placement(parent))
        .or_else(|| Some(project.root().placement()))
    else {
        return Vec::new();
    };
    let Some(source_planes) = project.contact_planes(node) else { return Vec::new() };
    if source_planes.is_empty() {
        return Vec::new();
    }
    let ray = ray_to(pointer, viewport, camera);
    let mut found = Vec::new();
    for entry in project.node_entries() {
        let host = entry.id;
        if host == node || project.is_in_subtree(host, node) {
            continue;
        }
        let Some(target_planes) = project.contact_planes(host) else { continue };
        if target_planes.is_empty() {
            continue;
        }
        let Some(host_world) = project.world_placement(host) else { continue };
        let extent = host_extent(project, host);
        let host_box = project.world_box(host);
        for target in target_planes.planes() {
            let Some(target_normal) = (host_world.rotation() * target.normal()).try_normalize() else { continue };
            let target_origin = host_world.transform_point(target.origin_mm());
            let Some(point) = ray_plane_point(&ray, target_origin, target_normal) else { continue };
            // The pointer over the host body at a point on the target plane counts as over the
            // plane, even when the plane origin is offset on a large host face.
            let on_host = host_box.is_some_and(|(low, high)| {
                point.x >= low.x - 0.5
                    && point.x <= high.x + 0.5
                    && point.y >= low.y - 0.5
                    && point.y <= high.y + 0.5
                    && point.z >= low.z - 0.5
                    && point.z <= high.z + 0.5
            });
            let (screen_distance, inside) = if on_host {
                (0.0, true)
            } else {
                let Some(corners) = plane_world_corners(&host_world, target, extent) else { continue };
                let Some((screen_distance, inside)) = plane_screen_distance(camera, viewport, pointer, &corners) else {
                    continue;
                };
                (screen_distance, inside)
            };
            if screen_distance > CONTACT_CATCH_RADIUS_POINTS {
                continue;
            }
            let Some(target_u) = (host_world.rotation() * target.u()).try_normalize() else { continue };
            let Some(target_v) = (host_world.rotation() * target.v()).try_normalize() else { continue };
            let delta = point - target_origin;
            let (Some(su), Some(sv)) =
                (Length::from_millimetres_f64(delta.dot(target_u)), Length::from_millimetres_f64(delta.dot(target_v)))
            else {
                continue;
            };
            let slide = [su, sv];
            for source in source_planes.planes() {
                if let Some(wanted) = source_filter
                    && source.id() != wanted
                {
                    continue;
                }
                let key = MateKey { host, source_plane: source.id(), target_plane: target.id() };
                if skip == Some(key) {
                    continue;
                }
                let spin = Degrees::from_millidegrees(0);
                let Ok(attachment) = project.contact_attachment(node, source.id(), host, target.id(), slide, spin)
                else {
                    continue;
                };
                let Ok(world) = Placement::compose(parent, attachment.placement()) else { continue };
                let Some(source_normal) = (start_world.rotation() * source.normal()).try_normalize() else {
                    continue;
                };
                let wanted_normal = -target_normal;
                let cosine = source_normal.dot(wanted_normal).clamp(-1.0, 1.0);
                let rotation_degrees = cosine.acos().to_degrees();
                let source_origin = start_world.transform_point(source.origin_mm());
                let translation_mm = (point - source_origin).length();
                if !translation_mm.is_finite() || !rotation_degrees.is_finite() {
                    continue;
                }
                let score = f64::from(screen_distance)
                    + rotation_degrees * ROTATION_WEIGHT
                    + translation_mm * TRANSLATION_WEIGHT;
                if !score.is_finite() {
                    continue;
                }
                let marker = screen_point(camera, viewport, target_origin).map(|at| at + MATE_MARKER_OFFSET);
                found.push(MateCandidate {
                    key,
                    node,
                    host,
                    source_plane: source.id(),
                    target_plane: target.id(),
                    local: attachment.placement(),
                    world,
                    place: engine::NodeContactPlace {
                        node,
                        plane: source.id(),
                        host,
                        target_plane: target.id(),
                        slide,
                        spin,
                    },
                    point,
                    normal: target_normal,
                    marker,
                    score,
                    inside,
                });
            }
        }
    }
    found.sort_by(|a, b| a.score.total_cmp(&b.score).then_with(|| a.key.cmp(&b.key)));
    found
}

/// Chooses the active candidate, keeping the previous one unless a rival beats it by the hysteresis.
///
/// When the best score is shared by several pairs and the pointer is not inside any of them, no
/// pair snaps: a tie without a pointer over one plane is resolved by the hand, not by break order.
pub(crate) fn select_candidate(candidates: &[MateCandidate], active: Option<MateKey>) -> Option<MateKey> {
    let best = best_scoring(candidates)?;
    let Some(active) = active else { return Some(best.key) };
    let Some(current) = candidates.iter().find(|candidate| candidate.key == active) else {
        return Some(best.key);
    };
    if current.key == best.key {
        return Some(current.key);
    }
    if best.score < current.score * (1.0 - CONTACT_HYSTERESIS) { Some(best.key) } else { Some(current.key) }
}

/// The best-scoring candidate, or `None` on a tie the pointer does not resolve.
fn best_scoring(candidates: &[MateCandidate]) -> Option<&MateCandidate> {
    let best = candidates.first()?;
    let mut tied: Vec<&MateCandidate> =
        candidates.iter().take_while(|candidate| candidate.score - best.score <= TIE_EPSILON).collect();
    if tied.len() <= 1 {
        return Some(best);
    }
    let inside: Vec<&MateCandidate> = tied.iter().copied().filter(|candidate| candidate.inside).collect();
    if inside.len() == 1 {
        return inside.first().copied();
    }
    if inside.len() > 1 {
        tied = inside;
    } else {
        return None;
    }
    tied.into_iter().min_by(|a, b| a.key.cmp(&b.key))
}

/// Cycles the active candidate by `step` through the sorted candidates.
pub(crate) fn cycle_candidate(candidates: &[MateCandidate], active: Option<MateKey>, step: i32) -> Option<MateKey> {
    if candidates.is_empty() {
        return None;
    }
    let len = candidates.len() as i32;
    let current = active
        .and_then(|key| candidates.iter().position(|candidate| candidate.key == key))
        .map_or(0, |index| index as i32);
    let next = (current + step).rem_euclid(len) as usize;
    candidates.get(next).map(|candidate| candidate.key)
}

/// Whether `pointer` lies on any candidate's screen marker.
pub(crate) fn marker_hit(candidates: &[MateCandidate], pointer: Pos2) -> bool {
    candidates.iter().any(|candidate| {
        candidate.marker.is_some_and(|marker| marker.distance(pointer) <= CONTACT_MARKER_RADIUS_POINTS)
    })
}

/// The candidate with `key`, when the list still holds it.
pub(crate) fn candidate_for(candidates: &[MateCandidate], key: MateKey) -> Option<&MateCandidate> {
    candidates.iter().find(|candidate| candidate.key == key)
}

/// The contact plane whose projected outline is nearest the pointer, for the explicit source pick.
pub(crate) fn nearest_source_plane(
    project: &Project,
    camera: Camera,
    viewport: Rect,
    pointer: Pos2,
    node: Id,
) -> Option<ContactPlaneId> {
    let world = project.world_placement(node)?;
    let planes = project.contact_planes(node)?;
    let extent = host_extent(project, node);
    let mut best: Option<(f32, bool, ContactPlaneId)> = None;
    for plane in planes.planes() {
        let Some(corners) = plane_world_corners(&world, plane, extent) else { continue };
        let Some((distance, inside)) = plane_screen_distance(camera, viewport, pointer, &corners) else { continue };
        if distance > CONTACT_CATCH_RADIUS_POINTS {
            continue;
        }
        let better = match best {
            None => true,
            Some((nearest, nearest_inside, _)) => match (inside, nearest_inside) {
                (true, false) => true,
                (false, true) => false,
                _ => distance < nearest,
            },
        };
        if better {
            best = Some((distance, inside, plane.id()));
        }
    }
    best.map(|(_, _, id)| id)
}

/// A magnetic snap a ring drag would apply: the target pair and the corrected ring angle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MagneticSnap {
    /// The moving node.
    pub(crate) node: Id,
    /// The host node whose plane it opposes.
    pub(crate) host: Id,
    /// The source plane on the moving node.
    pub(crate) source_plane: ContactPlaneId,
    /// The target plane on the host.
    pub(crate) target_plane: ContactPlaneId,
    /// The corrected total ring angle, in radians.
    pub(crate) angle: f64,
}

/// Finds the nearest target plane a ring drag's source plane is becoming opposing to (U217).
///
/// The drag's hand angle is `angle` about `axis` around `pivot`, applied to the moving node's
/// `start_world` placement. A target plane qualifies when the rotated source normal is within the
/// contact tilt of exact opposition and the source plane's origin is within the magnet radius.
/// The answer is the exact ring angle that puts the source normal anti-parallel to the target.
#[allow(clippy::too_many_arguments)]
pub(crate) fn magnetic_snap(
    project: &Project,
    node: Id,
    start_world: Placement,
    pivot: DVec3,
    axis: DVec3,
    angle: f64,
) -> Option<MagneticSnap> {
    let axis = axis.try_normalize()?;
    if !angle.is_finite() || angle.abs() > std::f64::consts::TAU * 2.0 {
        return None;
    }
    let source_planes = project.contact_planes(node)?;
    if source_planes.is_empty() {
        return None;
    }
    let turn = geom::DQuat::from_axis_angle(axis, angle);
    let translation = pivot + turn * (start_world.translation() - pivot);
    let rotation = (turn * start_world.rotation()).normalize();
    let current = Placement::new(translation, rotation).ok()?;
    let tilt_cos = MAGNET_TILT_DEGREES.to_radians().cos();
    let mut best: Option<(f64, MagneticSnap)> = None;
    for entry in project.node_entries() {
        let host = entry.id;
        if host == node || project.is_in_subtree(host, node) {
            continue;
        }
        let Some(target_planes) = project.contact_planes(host) else { continue };
        if target_planes.is_empty() {
            continue;
        }
        let Some(host_world) = project.world_placement(host) else { continue };
        for target in target_planes.planes() {
            let Some(target_normal) = (host_world.rotation() * target.normal()).try_normalize() else { continue };
            let wanted = -target_normal;
            let target_origin = host_world.transform_point(target.origin_mm());
            for source in source_planes.planes() {
                let Some(source_normal) = (current.rotation() * source.normal()).try_normalize() else {
                    continue;
                };
                if source_normal.dot(wanted) < tilt_cos {
                    continue;
                }
                let source_origin = current.transform_point(source.origin_mm());
                let delta = target_origin - source_origin;
                if delta.length() > MAGNET_RADIUS_MM || delta.dot(target_normal).abs() > MAGNET_DEPTH_MM {
                    continue;
                }
                // The correction is a turn about the ring axis that lands the source normal on the
                // target's anti-parallel direction. The normal's axial component about the ring
                // axis cannot change, so a target off that cone is not reachable by this ring.
                let axial = source_normal.dot(axis);
                if (axial - wanted.dot(axis)).abs() > 1.0e-3 {
                    continue;
                }
                let Some(v) = (source_normal - axis * axial).try_normalize() else { continue };
                let Some(w) = (wanted - axis * wanted.dot(axis)).try_normalize() else { continue };
                let correction = axis.dot(v.cross(w)).atan2(v.dot(w));
                if !correction.is_finite() {
                    continue;
                }
                let snapped = angle + correction;
                let score = correction.abs() + delta.length() * 1.0e-4;
                let snap =
                    MagneticSnap { node, host, source_plane: source.id(), target_plane: target.id(), angle: snapped };
                if best.as_ref().is_none_or(|(nearest, _)| score < *nearest) {
                    best = Some((score, snap));
                }
            }
        }
    }
    best.map(|(_, snap)| snap)
}

/// The bounding extent of a body used to draw a support-less contact plane.
fn host_extent(project: &Project, node: Id) -> f64 {
    project
        .bounds_local(node)
        .map(|(min, max)| (max - min).abs().max_element())
        .filter(|extent| extent.is_finite() && *extent > 1.0)
        .unwrap_or(120.0)
}

/// The world corners of a contact plane's outline: its support outline or a square fitted to the body.
fn plane_world_corners(world: &Placement, plane: &ContactPlane, body_extent: f64) -> Option<Vec<DVec3>> {
    let u = plane.u();
    let v = plane.v();
    let origin = plane.origin_mm();
    let corners = match plane.support() {
        Some(support) if support.len() >= 3 => support
            .iter()
            .map(|point| origin + u * point[0].millimetres_f64() + v * point[1].millimetres_f64())
            .collect::<Vec<_>>(),
        _ => {
            let half = (body_extent * 0.35).clamp(35.0, 220.0);
            vec![
                origin - u * half - v * half,
                origin + u * half - v * half,
                origin + u * half + v * half,
                origin - u * half + v * half,
            ]
        }
    };
    Some(corners.into_iter().map(|corner| world.transform_point(corner)).collect())
}

/// Projects a plane outline and measures the distance from `pointer` to it, and whether it is inside.
fn plane_screen_distance(camera: Camera, viewport: Rect, pointer: Pos2, corners: &[DVec3]) -> Option<(f32, bool)> {
    let mut polygon: Vec<Pos2> = Vec::with_capacity(corners.len());
    for corner in corners {
        let point = screen_point(camera, viewport, *corner)?;
        polygon.push(point);
    }
    if polygon.len() < 3 {
        return None;
    }
    let mut inside = true;
    let mut sign = 0.0_f32;
    for index in 0..polygon.len() {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        let edge = b - a;
        let to = pointer - a;
        let cross = edge.x * to.y - edge.y * to.x;
        if cross.abs() > 1.0e-3 {
            if sign == 0.0 {
                sign = cross.signum();
            } else if cross.signum() != sign {
                inside = false;
            }
        }
    }
    if inside {
        return Some((0.0, true));
    }
    let mut nearest = f32::INFINITY;
    for index in 0..polygon.len() {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        let distance = distance_to_segment(pointer, a, b);
        if distance < nearest {
            nearest = distance;
        }
    }
    nearest.is_finite().then_some((nearest, false))
}

/// The distance from `point` to the segment `a`–`b`, in points.
fn distance_to_segment(point: Pos2, a: Pos2, b: Pos2) -> f32 {
    let edge = b - a;
    let length = edge.length_sq();
    if length <= f32::EPSILON {
        return point.distance(a);
    }
    let t = ((point - a).dot(edge) / length).clamp(0.0, 1.0);
    point.distance(a + edge * t)
}

/// The intersection of `ray` with the plane through `origin` along `normal`.
fn ray_plane_point(ray: &scene::Ray, origin: DVec3, normal: DVec3) -> Option<DVec3> {
    let denominator = ray.direction().dot(normal);
    if denominator.abs() < 1.0e-9 {
        return None;
    }
    let t = (origin - ray.origin()).dot(normal) / denominator;
    if !t.is_finite() || t <= 0.0 {
        return None;
    }
    let point = ray.origin() + ray.direction() * t;
    point.is_finite().then_some(point)
}

/// The distinct planes a slider preview should draw from a candidate list, active first.
///
/// Returns `(node, plane, is_active)` pairs: every candidate target plane and its source plane once,
/// in deterministic order, so a caller can build depth-tested outlines without duplicates.
pub(crate) fn candidate_planes(
    candidates: &[MateCandidate],
    active: Option<MateKey>,
) -> Vec<(Id, ContactPlaneId, bool)> {
    let mut seen = BTreeSet::new();
    let mut planes = Vec::new();
    if let Some(active) = active.and_then(|key| candidate_for(candidates, key)) {
        for (node, plane) in [(active.host, active.target_plane), (active.node, active.source_plane)] {
            if seen.insert((node, plane)) {
                planes.push((node, plane, true));
            }
        }
    }
    for candidate in candidates {
        if seen.insert((candidate.host, candidate.target_plane)) {
            planes.push((candidate.host, candidate.target_plane, false));
        }
    }
    planes
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn key(host: u64, source: u32, target: u32) -> MateKey {
        MateKey {
            host: Id::new(host).expect("host"),
            source_plane: ContactPlaneId::new(source).expect("source"),
            target_plane: ContactPlaneId::new(target).expect("target"),
        }
    }

    fn candidate(key: MateKey, score: f64, inside: bool) -> MateCandidate {
        let node = Id::new(1).expect("node");
        let placement = Placement::IDENTITY;
        MateCandidate {
            key,
            node,
            host: key.host,
            source_plane: key.source_plane,
            target_plane: key.target_plane,
            local: placement,
            world: placement,
            place: engine::NodeContactPlace {
                node,
                plane: key.source_plane,
                host: key.host,
                target_plane: key.target_plane,
                slide: [Length::ZERO; 2],
                spin: Degrees::default(),
            },
            point: DVec3::ZERO,
            normal: DVec3::Z,
            marker: None,
            score,
            inside,
        }
    }

    #[test]
    fn hysteresis_keeps_the_active_candidate_until_a_rival_beats_it_by_the_band() {
        let first = key(2, 1, 1);
        let second = key(3, 1, 1);
        let list = vec![candidate(second, 8.0, false), candidate(first, 10.0, false)];
        // The active candidate wins by 20%, inside the 28% band: it stays.
        assert_eq!(select_candidate(&list, Some(first)), Some(first));
        // A candidate 30% better crosses the band and takes over.
        let list = vec![candidate(second, 6.5, false), candidate(first, 10.0, false)];
        assert_eq!(select_candidate(&list, Some(first)), Some(second));
    }

    #[test]
    fn a_tie_without_the_pointer_over_one_plane_snaps_to_nothing() {
        let first = key(2, 1, 1);
        let second = key(3, 1, 1);
        let tied = vec![candidate(first, 5.0, false), candidate(second, 5.0, false)];
        assert_eq!(select_candidate(&tied, None), None, "a tie waits for the pointer");
        let over = vec![candidate(first, 5.0, false), candidate(second, 5.0, true)];
        assert_eq!(select_candidate(&over, None), Some(second), "a pointer over one resolves the tie");
    }

    #[test]
    fn cycling_walks_the_remaining_candidates_in_order() {
        let first = key(2, 1, 1);
        let second = key(3, 1, 1);
        let third = key(4, 1, 1);
        let list = vec![candidate(first, 1.0, false), candidate(second, 2.0, false), candidate(third, 3.0, false)];
        assert_eq!(cycle_candidate(&list, Some(first), 1), Some(second));
        assert_eq!(cycle_candidate(&list, Some(second), 1), Some(third));
        assert_eq!(cycle_candidate(&list, Some(third), 1), Some(first), "forward wraps");
        assert_eq!(cycle_candidate(&list, Some(first), -1), Some(third), "backward walks the other way");
    }
}
