//! Double-reflection rotation-minimising (Bishop) frames along a path.
//!
//! The previous frame's `x` is carried to the next station by two reflections — first across the
//! plane normal to the chord, then across the plane normal to the difference between the next
//! tangent and the reflected previous tangent (Wang et al.'s double-reflection RMF). That avoids
//! the accumulated twist of a Frenet frame and keeps the section upright through inflections.
//!
//! A closed path is a loop with no repeated endpoint. After one traversal the transported `x` lands
//! rotated from the initial `x`; the algorithm distributes that holonomy evenly over every segment,
//! so the seam carries the same small twist as any other step rather than one large jump.

use geom::DVec3;
use kernel::{BishopFrame, KernelError, Result};

/// Smallest accepted segment length, in millimetres.
const MIN_SEGMENT: f64 = 1.0e-6;

/// Largest coordinate accepted, in millimetres.
const MAX_COORDINATE: f64 = 1.0e7;

/// Largest residual twist a closed loop may distribute, in radians.
const MAX_CLOSURE_TWIST: f64 = std::f64::consts::TAU;

/// Propagates Bishop frames along `path`.
///
/// An open path has at least two points and its segments run between consecutive points. A closed
/// path has at least three points and its last point connects back to the first; `path` must not
/// repeat the first point at the end.
pub(crate) fn bishop_frames(path: &[DVec3], closed: bool) -> Result<Vec<BishopFrame>> {
    let count = path.len();
    let minimum = if closed { 3 } else { 2 };
    if count < minimum {
        return Err(KernelError::InvalidInput(format!(
            "a {} path needs at least {minimum} points",
            if closed { "closed Bishop" } else { "Bishop" }
        )));
    }
    for (index, point) in path.iter().enumerate() {
        if !point.is_finite() || point.abs().max_element() > MAX_COORDINATE {
            return Err(KernelError::InvalidInput(format!(
                "Bishop path point {index} is not finite inside the supported range"
            )));
        }
    }
    let segment_count = if closed { count } else { count - 1 };
    let mut directions = Vec::with_capacity(segment_count);
    for index in 0..segment_count {
        let start = *path.get(index).unwrap_or(&DVec3::ZERO);
        let end = *path.get((index + 1) % count).unwrap_or(&DVec3::ZERO);
        let delta = end - start;
        let length = delta.length();
        if !length.is_finite() || length <= MIN_SEGMENT {
            return Err(KernelError::InvalidInput(format!("Bishop path segment {index} has no length")));
        }
        directions.push(delta / length);
    }
    let mut tangents = Vec::with_capacity(count);
    for index in 0..count {
        let tangent = if closed {
            let previous = *directions.get((index + count - 1) % count).unwrap_or(&DVec3::Z);
            let next = *directions.get(index % count).unwrap_or(&DVec3::Z);
            bisector(previous, next, index)?
        } else if index == 0 {
            *directions.first().unwrap_or(&DVec3::Z)
        } else if index + 1 == count {
            *directions.last().unwrap_or(&DVec3::Z)
        } else {
            let previous = *directions.get(index - 1).unwrap_or(&DVec3::Z);
            let next = *directions.get(index).unwrap_or(&DVec3::Z);
            bisector(previous, next, index)?
        };
        tangents.push(tangent);
    }
    let mut x = project_reference(tangents[0])
        .ok_or_else(|| KernelError::InvalidInput("the first Bishop tangent has no stable reference axis".into()))?;
    let mut xs = Vec::with_capacity(count);
    xs.push(x);
    for index in 1..count {
        let previous_point = *path.get(index - 1).unwrap_or(&DVec3::ZERO);
        let point = *path.get(index).unwrap_or(&DVec3::ZERO);
        let previous_tangent = *tangents.get(index - 1).unwrap_or(&DVec3::Z);
        let tangent = *tangents.get(index).unwrap_or(&DVec3::Z);
        x = double_reflect(x, previous_point, previous_tangent, point, tangent)
            .ok_or_else(|| KernelError::InvalidInput(format!("the Bishop frame degenerates at path point {index}")))?;
        xs.push(x);
    }
    let mut twist_step = 0.0;
    if closed {
        let last_point = *path.get(count - 1).unwrap_or(&DVec3::ZERO);
        let first_point = *path.first().unwrap_or(&DVec3::ZERO);
        let last_tangent = *tangents.get(count - 1).unwrap_or(&DVec3::Z);
        let first_tangent = *tangents.first().unwrap_or(&DVec3::Z);
        let last_x = *xs.get(count - 1).unwrap_or(&DVec3::X);
        let arrived = double_reflect(last_x, last_point, last_tangent, first_point, first_tangent)
            .ok_or_else(|| KernelError::InvalidInput("the closed Bishop frame does not close".into()))?;
        let first_x = *xs.first().unwrap_or(&DVec3::X);
        // Rotation from the transported axis to the starting axis around the first tangent: this
        // is the loop's holonomy, distributed as one equal step per segment.
        let holonomy = signed_angle_about(arrived, first_x, first_tangent);
        if !holonomy.is_finite() || holonomy.abs() > MAX_CLOSURE_TWIST {
            return Err(KernelError::InvalidInput("the closed Bishop path twists past a full turn".into()));
        }
        twist_step = holonomy / count as f64;
    }
    let mut frames = Vec::with_capacity(count);
    for index in 0..count {
        let tangent = *tangents.get(index).unwrap_or(&DVec3::Z);
        let base_x = *xs.get(index).unwrap_or(&DVec3::X);
        let x = if twist_step == 0.0 { base_x } else { rotate_about(base_x, tangent, twist_step * index as f64) };
        let x = (x - tangent * x.dot(tangent)).normalize_or_zero();
        if !x.is_finite() || x.length_squared() <= 0.5 {
            return Err(KernelError::InvalidInput(format!("the Bishop frame at point {index} is degenerate")));
        }
        let origin = *path.get(index).unwrap_or(&DVec3::ZERO);
        let y = tangent.cross(x);
        frames.push(BishopFrame { origin, tangent, x, y });
    }
    Ok(frames)
}

/// Normalizes the bisector of two consecutive segment directions, refusing a full reversal.
fn bisector(previous: DVec3, next: DVec3, index: usize) -> Result<DVec3> {
    let sum = previous + next;
    if !sum.is_finite() || sum.length() <= 1.0e-6 {
        return Err(KernelError::InvalidInput(format!("the Bishop path reverses at point {index}")));
    }
    Ok(sum.normalize())
}

/// Projects world `+X` (or `+Y` when the tangent runs along `±X`) perpendicular to `tangent`.
fn project_reference(tangent: DVec3) -> Option<DVec3> {
    let projected = DVec3::X - tangent * DVec3::X.dot(tangent);
    if projected.length() > 1.0e-6 {
        return Some(projected.normalize());
    }
    let projected = DVec3::Y - tangent * DVec3::Y.dot(tangent);
    if projected.length() > 1.0e-6 { Some(projected.normalize()) } else { None }
}

/// Carries `x` from one station to the next by the double-reflection rule.
fn double_reflect(
    x_previous: DVec3,
    previous_point: DVec3,
    previous_tangent: DVec3,
    point: DVec3,
    tangent: DVec3,
) -> Option<DVec3> {
    let chord = point - previous_point;
    let chord_squared = chord.dot(chord);
    let reflected_x = if chord_squared > 1.0e-18 {
        x_previous - chord * (2.0 * chord.dot(x_previous) / chord_squared)
    } else {
        x_previous
    };
    let reflected_tangent = if chord_squared > 1.0e-18 {
        previous_tangent - chord * (2.0 * chord.dot(previous_tangent) / chord_squared)
    } else {
        previous_tangent
    };
    let difference = tangent - reflected_tangent;
    let difference_squared = difference.dot(difference);
    let carried = if difference_squared > 1.0e-18 {
        reflected_x - difference * (2.0 * difference.dot(reflected_x) / difference_squared)
    } else {
        reflected_x
    };
    let projected = carried - tangent * carried.dot(tangent);
    let length = projected.length();
    if !length.is_finite() || length <= 1.0e-8 {
        return None;
    }
    Some(projected / length)
}

/// The signed rotation about the unit `axis` carrying `from` to `to`.
fn signed_angle_about(from: DVec3, to: DVec3, axis: DVec3) -> f64 {
    from.cross(to).dot(axis).atan2(from.dot(to))
}

/// Rotates `vector` about the unit `axis` by `angle` radians (Rodrigues' formula).
fn rotate_about(vector: DVec3, axis: DVec3, angle: f64) -> DVec3 {
    let (sin, cos) = angle.sin_cos();
    vector * cos + axis.cross(vector) * sin + axis * (axis.dot(vector) * (1.0 - cos))
}
