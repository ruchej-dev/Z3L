//! Coplanar-face handling for the `truck` boolean adapter.
//!
//! `truck-shapeops` intersects triangulated shells and treats faces lying in one plane as
//! non-interfering, so a flush cut, a shared plane or a face merely touching another face leaves a
//! degenerate wire and the boolean either refuses or returns a broken solid. The adapter keeps the
//! vendor source untouched and works around it: when the target and the tool have a coplanar
//! overlapping face pair, the tool is expanded outward by a sub-micrometre nudge about its centroid
//! before the boolean. The faces are then separated by more than the engine's point clustering and
//! the result differs from the exact one only by a physically negligible sliver.

use geom::{DVec2, DVec3};
use truck_modeling as tm;

use crate::predicates::orient2d;
use crate::tolerance::{SolidBounds, TolerancePolicy};

/// A planar face of a solid, ready for a coplanar pair test.
struct FacePlane {
    normal: DVec3,
    offset: f64,
    vertices: Vec<DVec3>,
    min: [f64; 3],
    max: [f64; 3],
}

/// Whether the two solids have faces that lie in one plane and overlap.
pub(crate) fn has_coplanar_contact(target: &tm::Solid, tool: &tm::Solid, policy: TolerancePolicy) -> bool {
    if !bounds_overlap(policy.target_bounds, policy.tool_bounds, policy.coplanar_distance) {
        return false;
    }
    let target_faces = face_planes(target);
    let tool_faces = face_planes(tool);
    if target_faces.is_empty() || tool_faces.is_empty() {
        return false;
    }
    let mut order: Vec<usize> = (0..tool_faces.len()).collect();
    order.sort_by(|&left, &right| {
        let a = tool_faces.get(left).map_or(0.0, |face| face.min[0]);
        let b = tool_faces.get(right).map_or(0.0, |face| face.min[0]);
        a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
    });
    for face in &target_faces {
        for &index in &order {
            let Some(other) = tool_faces.get(index) else { continue };
            if other.min[0] > face.max[0] + policy.coplanar_distance {
                break;
            }
            if other.max[0] < face.min[0] - policy.coplanar_distance
                || other.min[1] > face.max[1] + policy.coplanar_distance
                || other.max[1] < face.min[1] - policy.coplanar_distance
                || other.min[2] > face.max[2] + policy.coplanar_distance
                || other.max[2] < face.min[2] - policy.coplanar_distance
            {
                continue;
            }
            if faces_are_coplanar(face, other, policy) && projected_faces_overlap(face, other, policy) {
                return true;
            }
        }
    }
    false
}

/// Expands a solid outward about its bounding-box centre by `nudge` millimetres on every axis,
/// leaving a solid whose faces are separated from their coplanar counterparts.
pub(crate) fn expand_outward(tool: &tm::Solid, nudge: f64) -> tm::Solid {
    use tm::{Transform, Transformed};
    let bounds = SolidBounds::of(tool);
    let centre = DVec3::new(
        (bounds.min[0] + bounds.max[0]) * 0.5,
        (bounds.min[1] + bounds.max[1]) * 0.5,
        (bounds.min[2] + bounds.max[2]) * 0.5,
    );
    let mut scale = [1.0; 3];
    for axis in 0..3 {
        let (Some(low), Some(high)) = (bounds.min.get(axis), bounds.max.get(axis)) else { continue };
        let extent = high - low;
        if extent > 0.0
            && let Some(slot) = scale.get_mut(axis)
        {
            *slot = (extent + 2.0 * nudge) / extent;
        }
    }
    let translation = tm::Matrix4::from_translation(tm::Vector3::new(centre.x, centre.y, centre.z));
    let inverse = tm::Matrix4::from_translation(tm::Vector3::new(-centre.x, -centre.y, -centre.z));
    let linear = tm::Matrix4::from_nonuniform_scale(scale[0], scale[1], scale[2]);
    let matrix = translation * linear * inverse;
    tool.mapped(
        |point| matrix.transform_point(*point),
        |curve| curve.transformed(matrix),
        |surface| surface.transformed(matrix),
    )
}

fn bounds_overlap(a: SolidBounds, b: SolidBounds, margin: f64) -> bool {
    (0..3).all(|axis| {
        let (Some(a_min), Some(a_max), Some(b_min), Some(b_max)) =
            (a.min.get(axis), a.max.get(axis), b.min.get(axis), b.max.get(axis))
        else {
            return false;
        };
        *a_min <= *b_max + margin && *b_min <= *a_max + margin
    })
}

fn face_planes(solid: &tm::Solid) -> Vec<FacePlane> {
    let mut faces = Vec::new();
    for face in solid.face_iter() {
        let boundaries = face.boundaries();
        let Some(boundary) = boundaries.first() else { continue };
        let mut vertices: Vec<DVec3> = boundary
            .edge_iter()
            .map(|edge| {
                let point = edge.absolute_front().point();
                DVec3::new(point.x, point.y, point.z)
            })
            .collect();
        if vertices.len() < 3 {
            continue;
        }
        // Newell's normal is stable on a planar loop and needs no special case for a collinear start.
        let mut normal = DVec3::ZERO;
        for index in 0..vertices.len() {
            let Some(current) = vertices.get(index) else { continue };
            let Some(next) = vertices.get((index + 1) % vertices.len()) else { continue };
            normal.x += (current.y - next.y) * (current.z + next.z);
            normal.y += (current.z - next.z) * (current.x + next.x);
            normal.z += (current.x - next.x) * (current.y + next.y);
        }
        if !normal.is_finite() || normal.length_squared() <= 1.0e-24 {
            continue;
        }
        let normal = normal.normalize();
        let offset = normal.dot(vertices[0]);
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for point in &vertices {
            for (axis, value) in [point.x, point.y, point.z].into_iter().enumerate() {
                if let Some(slot) = min.get_mut(axis) {
                    *slot = slot.min(value);
                }
                if let Some(slot) = max.get_mut(axis) {
                    *slot = slot.max(value);
                }
            }
        }
        vertices.shrink_to_fit();
        faces.push(FacePlane { normal, offset, vertices, min, max });
    }
    faces
}

fn faces_are_coplanar(first: &FacePlane, second: &FacePlane, policy: TolerancePolicy) -> bool {
    let cross = first.normal.cross(second.normal);
    let sine = cross.length();
    if sine > policy.coplanar_angle {
        return false;
    }
    let dot = first.normal.dot(second.normal);
    let sign = if dot < 0.0 { -1.0 } else { 1.0 };
    (first.offset - sign * second.offset).abs() <= policy.coplanar_distance
}

fn projected_faces_overlap(first: &FacePlane, second: &FacePlane, policy: TolerancePolicy) -> bool {
    let helper = if first.normal.x.abs() < 0.9 { DVec3::X } else { DVec3::Y };
    let Some(u) = orthogonal_unit(first.normal, helper) else { return false };
    let v = first.normal.cross(u);
    let a = project(&first.vertices, u, v);
    let b = project(&second.vertices, u, v);
    if !boxes_overlap(&a, &b, policy.coplanar_distance) {
        return false;
    }
    polygons_overlap(&a, &b)
}

fn orthogonal_unit(normal: DVec3, helper: DVec3) -> Option<DVec3> {
    let cross = normal.cross(helper);
    let length = cross.length();
    if length <= 1.0e-12 { None } else { Some(cross / length) }
}

fn project(vertices: &[DVec3], u: DVec3, v: DVec3) -> Vec<DVec2> {
    vertices.iter().map(|point| DVec2::new(point.dot(u), point.dot(v))).collect()
}

fn boxes_overlap(a: &[DVec2], b: &[DVec2], margin: f64) -> bool {
    let Some(a_box) = box_of(a) else { return false };
    let Some(b_box) = box_of(b) else { return false };
    a_box.0.x <= b_box.1.x + margin
        && b_box.0.x <= a_box.1.x + margin
        && a_box.0.y <= b_box.1.y + margin
        && b_box.0.y <= a_box.1.y + margin
}

fn box_of(points: &[DVec2]) -> Option<(DVec2, DVec2)> {
    let mut iter = points.iter();
    let first = *iter.next()?;
    let mut min = first;
    let mut max = first;
    for point in iter {
        min.x = min.x.min(point.x);
        min.y = min.y.min(point.y);
        max.x = max.x.max(point.x);
        max.y = max.y.max(point.y);
    }
    Some((min, max))
}

fn polygons_overlap(a: &[DVec2], b: &[DVec2]) -> bool {
    if a.len() < 3 || b.len() < 3 {
        return false;
    }
    for (index, point) in a.iter().enumerate() {
        let next = a.get((index + 1) % a.len());
        let Some(next) = next else { continue };
        for (other_index, other) in b.iter().enumerate() {
            let other_next = b.get((other_index + 1) % b.len());
            let Some(other_next) = other_next else { continue };
            if segments_touch(*point, *next, *other, *other_next) {
                return true;
            }
        }
    }
    a.iter().any(|point| point_in_polygon(*point, b)) || b.iter().any(|point| point_in_polygon(*point, a))
}

fn segments_touch(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
    let o1 = orient2d(a, b, c);
    let o2 = orient2d(a, b, d);
    let o3 = orient2d(c, d, a);
    let o4 = orient2d(c, d, b);
    if ((o1 > 0.0 && o2 < 0.0) || (o1 < 0.0 && o2 > 0.0)) && ((o3 > 0.0 && o4 < 0.0) || (o3 < 0.0 && o4 > 0.0)) {
        return true;
    }
    (o1 == 0.0 && on_segment(a, b, c))
        || (o2 == 0.0 && on_segment(a, b, d))
        || (o3 == 0.0 && on_segment(c, d, a))
        || (o4 == 0.0 && on_segment(c, d, b))
}

fn on_segment(a: DVec2, b: DVec2, point: DVec2) -> bool {
    point.x >= a.x.min(b.x) && point.x <= a.x.max(b.x) && point.y >= a.y.min(b.y) && point.y <= a.y.max(b.y)
}

fn point_in_polygon(point: DVec2, polygon: &[DVec2]) -> bool {
    let mut inside = false;
    for index in 0..polygon.len() {
        let Some(a) = polygon.get(index) else { continue };
        let Some(b) = polygon.get((index + 1) % polygon.len()) else { continue };
        if (a.y > point.y) != (b.y > point.y) {
            let orientation = orient2d(*a, *b, point);
            let crossing = if b.y > a.y { orientation > 0.0 } else { orientation < 0.0 };
            if crossing || orientation == 0.0 {
                inside = !inside;
            }
        }
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: f64, y: f64, size: f64) -> Vec<DVec2> {
        vec![DVec2::new(x, y), DVec2::new(x + size, y), DVec2::new(x + size, y + size), DVec2::new(x, y + size)]
    }

    #[test]
    fn overlapping_squares_are_detected_and_disjoint_ones_are_not() {
        assert!(polygons_overlap(&square(0.0, 0.0, 10.0), &square(5.0, 5.0, 10.0)));
        assert!(polygons_overlap(&square(0.0, 0.0, 10.0), &square(2.0, 2.0, 2.0)));
        assert!(!polygons_overlap(&square(0.0, 0.0, 10.0), &square(20.0, 0.0, 10.0)));
    }

    #[test]
    fn touching_at_one_edge_counts_as_overlap() {
        assert!(polygons_overlap(&square(0.0, 0.0, 10.0), &square(10.0, 0.0, 10.0)));
    }
}
