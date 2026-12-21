//! The common ring of a loft: ordered closed planar sections connected into one closed shell.
//!
//! A loft carries two or more closed sections, each in its own plane and placed in the body's local
//! frame. Consecutive rings can have different vertex counts and different start corners, so this
//! module is the one definition of the correspondence: every ring is checked for area and
//! self-crossing, refused when it winds opposite to the first, resampled by uniform arc length to
//! [`RING_VERTICES`] points and rotated to the cyclic shift that minimizes the squared distance to
//! the previous ring. The side surface is the straight ruling between consecutive aligned rings,
//! and the ends either take the ring's own face (`Cap`) or close to its centroid (`Collapse`).
//!
//! Changes when: the ring sampling, the seam alignment, the shell winding or the end closure changes.

use thiserror::Error;

use crate::sweep::{SweepEnd, SweepEnds};
use crate::{DVec2, DVec3, Frame};

/// Number of vertices every section ring is resampled to.
pub const RING_VERTICES: usize = 64;

/// Smallest number of sections a loft accepts.
pub const MIN_SECTIONS: usize = 2;

/// Largest number of sections a loft accepts.
pub const MAX_SECTIONS: usize = 16;

/// Largest triangle count the closed shell of a loft may hold.
pub const MAX_TRIANGLES: usize = 16_384;

/// Smallest ring area accepted as a section, in square millimetres.
const MIN_RING_AREA_MM2: f64 = 1.0e-6;

/// Smallest shell volume accepted as a solid, in cubic millimetres.
const MIN_SHELL_VOLUME_MM3: f64 = 1.0e-6;

/// One closed planar section of a loft: its ring in the section's own `XY` plane and the frame that
/// places that plane in the body's local frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    /// The closed ring points in the section's local plane, in millimetres, not repeating the
    /// first point.
    pub points: Vec<DVec2>,
    /// The frame that places the section's local plane in the body's local frame.
    pub frame: Frame,
}

/// Why sections cannot become one closed loft shell.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum LoftError {
    /// Fewer than two sections were supplied.
    #[error("a loft needs at least {min} closed sections")]
    TooFewSections {
        /// The smallest accepted count.
        min: usize,
    },
    /// More sections than a loft may hold.
    #[error("a loft holds at most {max} sections")]
    TooManySections {
        /// The largest accepted count.
        max: usize,
    },
    /// A section's point is not a finite number.
    #[error("loft section {index} is not finite")]
    NonFinite {
        /// Position of the rejected section.
        index: usize,
    },
    /// A section holds fewer than three points.
    #[error("loft section {index} has fewer than three points")]
    RingTooFewPoints {
        /// Position of the rejected section.
        index: usize,
    },
    /// A section encloses no area or has no length to resample.
    #[error("loft section {index} encloses no area")]
    RingEmpty {
        /// Position of the rejected section.
        index: usize,
    },
    /// A section's ring crosses itself.
    #[error("loft section {index} crosses itself")]
    RingSelfCrossing {
        /// Position of the rejected section.
        index: usize,
    },
    /// A section winds opposite to the first section.
    #[error("loft section {second} winds opposite to section {first}")]
    Winding {
        /// Position of the first section, whose winding is the reference.
        first: usize,
        /// Position of the section that winds the other way.
        second: usize,
    },
    /// The shell has no volume (for example two coincident sections).
    #[error("the loft encloses no volume; its sections coincide or lie in one plane")]
    Empty,
    /// The shell holds more triangles than the kernel mesh body accepts.
    #[error("the loft shell holds {triangles} triangles, more than the {max} a solid accepts")]
    TooDetailed {
        /// The shell's triangle count.
        triangles: usize,
        /// The accepted maximum.
        max: usize,
    },
    /// A cap face could not be triangulated.
    #[error("loft end cap cannot be triangulated: {0}")]
    Cap(String),
}

/// The closed shell of a loft: positions in millimetres and outward-wound triangles.
#[derive(Clone, Debug, PartialEq)]
pub struct Shell {
    /// Vertex positions in the body's local frame, in millimetres.
    pub positions: Vec<DVec3>,
    /// Triangles of the closed, outward-wound surface.
    pub triangles: Vec<[u32; 3]>,
}

/// Resamples every section into one aligned ring in the body's frame.
pub fn loft_rings(sections: &[Section]) -> Result<Vec<Vec<DVec3>>, LoftError> {
    if sections.len() < MIN_SECTIONS {
        return Err(LoftError::TooFewSections { min: MIN_SECTIONS });
    }
    if sections.len() > MAX_SECTIONS {
        return Err(LoftError::TooManySections { max: MAX_SECTIONS });
    }
    let mut rings: Vec<Vec<DVec3>> = Vec::with_capacity(sections.len());
    let mut reference_winding: Option<bool> = None;
    for (index, section) in sections.iter().enumerate() {
        if section.points.iter().any(|point| !point.is_finite()) || !section.frame.is_orthonormal() {
            return Err(LoftError::NonFinite { index });
        }
        if section.points.len() < 3 {
            return Err(LoftError::RingTooFewPoints { index });
        }
        let area = signed_area(&section.points);
        if !area.is_finite() || area.abs() <= MIN_RING_AREA_MM2 {
            return Err(LoftError::RingEmpty { index });
        }
        if ring_crosses_itself(&section.points) {
            return Err(LoftError::RingSelfCrossing { index });
        }
        let positive = area > 0.0;
        match reference_winding {
            None => reference_winding = Some(positive),
            Some(reference) if reference != positive => {
                return Err(LoftError::Winding { first: 0, second: index });
            }
            Some(_) => {}
        }
        let mut local = section.points.clone();
        // Every ring is normalized to one winding before resampling, so the side quads of all
        // sections wind the same way around the body.
        if !positive {
            local.reverse();
        }
        let mut placed: Vec<DVec3> =
            resample_closed(&local)?.into_iter().map(|point| section.frame.point(point.x, point.y)).collect();
        if placed.iter().any(|point| !point.is_finite()) {
            return Err(LoftError::NonFinite { index });
        }
        if let Some(previous) = rings.last() {
            rotate_to_nearest(previous, &mut placed);
        }
        if let Some(previous) = rings.last()
            && coincident(previous, &placed)
        {
            return Err(LoftError::Empty);
        }
        rings.push(placed);
    }
    Ok(rings)
}

/// Builds the closed, outward-wound shell of a loft from its aligned rings.
pub fn loft_shell(rings: &[Vec<DVec3>], ends: SweepEnds) -> Result<Shell, LoftError> {
    if rings.len() < MIN_SECTIONS {
        return Err(LoftError::TooFewSections { min: MIN_SECTIONS });
    }
    let count = rings.first().map_or(0, Vec::len);
    if count < 3 {
        return Err(LoftError::RingTooFewPoints { index: 0 });
    }
    for (index, ring) in rings.iter().enumerate() {
        if ring.len() != count {
            return Err(LoftError::RingTooFewPoints { index });
        }
        if ring.iter().any(|point| !point.is_finite()) {
            return Err(LoftError::NonFinite { index });
        }
    }
    let last = rings.len().saturating_sub(1);
    let collapsed = |index: usize| {
        (index == 0 && ends.start == SweepEnd::Collapse) || (index == last && ends.end == SweepEnd::Collapse)
    };
    if rings.len() == 2 && collapsed(0) && collapsed(1) {
        return Err(LoftError::Empty);
    }
    let mut positions: Vec<DVec3> = Vec::new();
    let mut nodes: Vec<(usize, bool)> = Vec::with_capacity(rings.len());
    for (index, ring) in rings.iter().enumerate() {
        let base = positions.len();
        if collapsed(index) {
            positions.push(centroid(ring));
            nodes.push((base, true));
        } else {
            positions.extend_from_slice(ring);
            nodes.push((base, false));
        }
        if positions.len() > u32::MAX as usize {
            return Err(LoftError::TooDetailed { triangles: 0, max: MAX_TRIANGLES });
        }
    }
    let mut sides: Vec<[u32; 3]> =
        Vec::with_capacity((rings.len().saturating_sub(1)).saturating_mul(count).saturating_mul(2));
    let index = |base: usize, offset: usize| (base + offset) as u32;
    for pair in nodes.windows(2) {
        let (a_base, a_apex) = pair[0];
        let (b_base, b_apex) = pair[1];
        match (a_apex, b_apex) {
            (true, true) => return Err(LoftError::Empty),
            (false, false) => {
                for vertex in 0..count {
                    let next = (vertex + 1) % count;
                    let a = index(a_base, vertex);
                    let b = index(a_base, next);
                    let c = index(b_base, next);
                    let d = index(b_base, vertex);
                    sides.push([a, b, c]);
                    sides.push([a, c, d]);
                }
            }
            (true, false) => {
                let apex = a_base as u32;
                for vertex in 0..count {
                    let next = (vertex + 1) % count;
                    sides.push([apex, index(b_base, next), index(b_base, vertex)]);
                }
            }
            (false, true) => {
                let apex = b_base as u32;
                for vertex in 0..count {
                    let next = (vertex + 1) % count;
                    sides.push([index(a_base, vertex), index(a_base, next), apex]);
                }
            }
        }
    }
    let capped = |flag: SweepEnd| flag == SweepEnd::Cap;
    if capped(ends.start) {
        let (base, apex) = nodes[0];
        if apex {
            return Err(LoftError::Empty);
        }
        let ring: Vec<DVec3> = (0..count).map(|offset| positions[base + offset]).collect();
        add_cap(&ring, base, true, &mut positions, &mut sides)?;
    }
    if capped(ends.end) {
        let (base, apex) = nodes[nodes.len().saturating_sub(1)];
        if apex {
            return Err(LoftError::Empty);
        }
        let ring: Vec<DVec3> = (0..count).map(|offset| positions[base + offset]).collect();
        add_cap(&ring, base, false, &mut positions, &mut sides)?;
    }
    if sides.len() > MAX_TRIANGLES {
        return Err(LoftError::TooDetailed { triangles: sides.len(), max: MAX_TRIANGLES });
    }
    let volume = signed_volume(&positions, &sides);
    if !volume.is_finite() || volume.abs() <= MIN_SHELL_VOLUME_MM3 {
        return Err(LoftError::Empty);
    }
    // A section frame may be turned freely, so the shell is flipped whole when the rings wind
    // inward: the closed surface stays consistent and its normals point outward.
    let triangles = if volume < 0.0 { sides.into_iter().map(|[a, b, c]| [a, c, b]).collect() } else { sides };
    Ok(Shell { positions, triangles })
}

/// Appends the cap of one ring to `triangles`, adding an interior fan vertex for any cap triangle
/// whose rim carries collinear boundary points.
///
/// The ring is resampled by arc length, so a straight section side carries many collinear vertices;
/// a cap that dropped them would leave those boundary edges unpaired with the side surface. The
/// polygon is first simplified to its corners, ear-clipped, then every cap triangle that spans a
/// chain of collinear rim vertices is fanned from the triangle's own centroid so each rim edge is
/// paired and no triangle has zero area.
fn add_cap(
    ring: &[DVec3],
    base: usize,
    reverse: bool,
    positions: &mut Vec<DVec3>,
    triangles: &mut Vec<[u32; 3]>,
) -> Result<(), LoftError> {
    let count = ring.len();
    if count < 3 {
        return Err(LoftError::Cap("a cap ring needs at least three points".into()));
    }
    let order: Vec<usize> = if reverse { (0..count).rev().collect() } else { (0..count).collect() };
    let points: Vec<DVec3> = order.iter().map(|index| ring[*index]).collect();
    let normal = newell_normal(&points).ok_or_else(|| LoftError::Cap("the cap covers no area".into()))?;
    let axes = [normal.x.abs(), normal.y.abs(), normal.z.abs()];
    let dominant = axes.iter().enumerate().fold(0, |best, (index, value)| {
        if *value > axes.get(best).copied().unwrap_or(f64::NEG_INFINITY) { index } else { best }
    });
    let projected: Vec<DVec2> = points
        .iter()
        .map(|point| {
            let coordinates = [point.x, point.y, point.z];
            DVec2::new(
                coordinates.get((dominant + 1) % 3).copied().unwrap_or(0.0),
                coordinates.get((dominant + 2) % 3).copied().unwrap_or(0.0),
            )
        })
        .collect();
    let area = ring_area(&projected);
    if area.abs() <= 1.0e-12 {
        return Err(LoftError::Cap("the cap covers no area".into()));
    }
    let orientation = area.signum();
    // The corners of the rim: a vertex whose two rim edges are not collinear.
    let simple: Vec<usize> = (0..count)
        .filter(|index| {
            let previous = (*index + count - 1) % count;
            let next = (*index + 1) % count;
            let a = projected.get(previous).copied().unwrap_or(DVec2::ZERO);
            let b = projected.get(*index).copied().unwrap_or(DVec2::ZERO);
            let c = projected.get(next).copied().unwrap_or(DVec2::ZERO);
            let area2 = corner_area(a, b, c);
            let scale = ((b - a).length() * (c - b).length()).max(1.0);
            area2.abs() > 1.0e-9 * scale
        })
        .collect();
    if simple.len() < 3 {
        return Err(LoftError::Cap("the cap rim has fewer than three corners".into()));
    }
    let ears = ear_clip_corners(&projected, &simple, orientation)?;
    let chain = |from: usize, to: usize| -> Vec<usize> {
        let mut between = Vec::new();
        let mut current = (from + 1) % count;
        while current != to {
            between.push(current);
            current = (current + 1) % count;
            if between.len() > count {
                break;
            }
        }
        if (from + 1) % count == to || count <= 1 { Vec::new() } else { between }
    };
    for [a, b, c] in ears {
        let edges = [(a, b), (b, c), (c, a)];
        let mut expanded: Vec<usize> = Vec::new();
        let mut has_chain = false;
        for (from, to) in edges {
            let between = if simple_adjacent(&simple, from, to) { chain(from, to) } else { Vec::new() };
            if !between.is_empty() {
                has_chain = true;
            }
            if expanded.is_empty() {
                expanded.push(from);
            }
            expanded.extend(between);
            expanded.push(to);
        }
        if let Some(last) = expanded.last().copied()
            && expanded.len() > 1
            && expanded.first() == Some(&last)
        {
            expanded.pop();
        }
        let global = |index: usize| -> u32 { (base + order.get(index).copied().unwrap_or(0)) as u32 };
        if has_chain {
            let centre =
                (positions_of(points.get(a)) + positions_of(points.get(b)) + positions_of(points.get(c))) / 3.0;
            let centre_index =
                u32::try_from(positions.len()).map_err(|_| LoftError::Cap("the cap has too many vertices".into()))?;
            positions.push(centre);
            for pair in expanded.windows(2) {
                if let [p, q] = *pair {
                    triangles.push([centre_index, global(p), global(q)]);
                }
            }
            if let (Some(last), Some(first)) = (expanded.last().copied(), expanded.first().copied()) {
                triangles.push([centre_index, global(last), global(first)]);
            }
        } else {
            triangles.push([global(a), global(b), global(c)]);
        }
    }
    Ok(())
}

/// Whether `from -> to` is a forward edge of the simplified rim.
fn simple_adjacent(simple: &[usize], from: usize, to: usize) -> bool {
    simple
        .iter()
        .enumerate()
        .any(|(index, vertex)| *vertex == from && simple.get((index + 1) % simple.len()).copied() == Some(to))
}

/// The coordinates of one optional point, or the origin when it is missing.
fn positions_of(point: Option<&DVec3>) -> DVec3 {
    point.copied().unwrap_or(DVec3::ZERO)
}

/// Ear-clips a simple polygon whose corners carry no collinear vertex, returning triangle positions
/// into the rim.
fn ear_clip_corners(projected: &[DVec2], simple: &[usize], orientation: f64) -> Result<Vec<[usize; 3]>, LoftError> {
    let mut ring: Vec<usize> = simple.to_vec();
    let mut triangles: Vec<[usize; 3]> = Vec::with_capacity(ring.len().saturating_sub(2));
    let limit = ring.len().saturating_mul(ring.len()).saturating_add(1);
    let mut guard = 0usize;
    while ring.len() > 3 {
        guard += 1;
        if guard > limit {
            return Err(LoftError::Cap("the cap rim crosses itself".into()));
        }
        let length = ring.len();
        let mut clipped = false;
        for position in 0..length {
            let previous = *ring.get((position + length - 1) % length).unwrap_or(&0);
            let current = *ring.get(position).unwrap_or(&0);
            let next = *ring.get((position + 1) % length).unwrap_or(&0);
            let (Some(a), Some(b), Some(c)) = (projected.get(previous), projected.get(current), projected.get(next))
            else {
                continue;
            };
            if corner_area(*a, *b, *c) * orientation <= 1.0e-12 {
                continue;
            }
            let mut blocked = false;
            for index in &ring {
                if *index == previous || *index == current || *index == next {
                    continue;
                }
                let Some(point) = projected.get(*index) else {
                    continue;
                };
                let ab = (b - a).perp_dot(*point - a) * orientation;
                let bc = (c - b).perp_dot(*point - b) * orientation;
                let ca = (a - c).perp_dot(*point - c) * orientation;
                if ab > 1.0e-9 && bc > 1.0e-9 && ca > 1.0e-9 {
                    blocked = true;
                    break;
                }
            }
            if blocked {
                continue;
            }
            triangles.push([previous, current, next]);
            ring.remove(position);
            clipped = true;
            break;
        }
        if !clipped {
            return Err(LoftError::Cap("the cap rim crosses itself".into()));
        }
    }
    let (Some(first), Some(second), Some(third)) = (ring.first(), ring.get(1), ring.get(2)) else {
        return Err(LoftError::Cap("the cap rim has fewer than three corners".into()));
    };
    triangles.push([*first, *second, *third]);
    Ok(triangles)
}

/// Newell's normal of a polygon, or `None` when it covers no area.
fn newell_normal(points: &[DVec3]) -> Option<DVec3> {
    let mut normal = DVec3::ZERO;
    for (index, current) in points.iter().enumerate() {
        let next = points.get((index + 1) % points.len())?;
        normal.x += (current.y - next.y) * (current.z + next.z);
        normal.y += (current.z - next.z) * (current.x + next.x);
        normal.z += (current.x - next.x) * (current.y + next.y);
    }
    let length = normal.length();
    (length.is_finite() && length > 1.0e-9).then(|| normal / length)
}

/// The signed shoelace area of a projected ring, in square millimetres.
fn ring_area(ring: &[DVec2]) -> f64 {
    let mut doubled = 0.0;
    for (index, current) in ring.iter().enumerate() {
        let next = ring.get((index + 1) % ring.len()).copied().unwrap_or(*current);
        doubled += current.perp_dot(next);
    }
    doubled * 0.5
}

/// Twice the signed area of the corner `previous`, `current`, `next`.
fn corner_area(previous: DVec2, current: DVec2, next: DVec2) -> f64 {
    (current - previous).perp_dot(next - current)
}

/// The signed volume enclosed by a triangle shell, through the divergence theorem.
pub fn signed_volume(positions: &[DVec3], triangles: &[[u32; 3]]) -> f64 {
    let mut total = 0.0;
    for triangle in triangles {
        let Some(a) = positions.get(triangle[0] as usize) else {
            continue;
        };
        let Some(b) = positions.get(triangle[1] as usize) else {
            continue;
        };
        let Some(c) = positions.get(triangle[2] as usize) else {
            continue;
        };
        total += a.dot(b.cross(*c)) / 6.0;
    }
    total
}

/// The average of a ring's points.
fn centroid(ring: &[DVec3]) -> DVec3 {
    let mut sum = DVec3::ZERO;
    for point in ring {
        sum += *point;
    }
    if ring.is_empty() { DVec3::ZERO } else { sum / ring.len() as f64 }
}

/// Whether two aligned rings are the same points within a micrometre.
fn coincident(a: &[DVec3], b: &[DVec3]) -> bool {
    a.len() == b.len() && a.iter().zip(b.iter()).all(|(first, second)| (*first - *second).length() <= 1.0e-3)
}

/// Samples a closed ring into `RING_VERTICES` points at equal arc length, starting at its first
/// point.
fn resample_closed(ring: &[DVec2]) -> Result<Vec<DVec2>, LoftError> {
    let count = ring.len();
    let mut lengths: Vec<f64> = Vec::with_capacity(count);
    let mut total = 0.0;
    for (index, point) in ring.iter().enumerate() {
        let next = ring.get((index + 1) % count).copied().unwrap_or(*point);
        let length = (next - *point).length();
        if !length.is_finite() {
            return Err(LoftError::RingEmpty { index: 0 });
        }
        lengths.push(length);
        total += length;
    }
    if !total.is_finite() || total <= 1.0e-9 {
        return Err(LoftError::RingEmpty { index: 0 });
    }
    let mut points = Vec::with_capacity(RING_VERTICES);
    for step in 0..RING_VERTICES {
        let target = total * step as f64 / RING_VERTICES as f64;
        let mut travelled = 0.0;
        let mut placed = *ring.last().unwrap_or(&DVec2::ZERO);
        for (index, length) in lengths.iter().enumerate() {
            if *length <= 0.0 {
                continue;
            }
            if travelled + *length >= target {
                let fraction = (target - travelled) / *length;
                let from = ring.get(index).copied().unwrap_or(DVec2::ZERO);
                let to = ring.get((index + 1) % count).copied().unwrap_or(from);
                placed = from + (to - from) * fraction;
                break;
            }
            travelled += *length;
        }
        points.push(placed);
    }
    Ok(points)
}

/// Rotates `ring` so its start vertex is the cyclic shift closest to `previous`.
fn rotate_to_nearest(previous: &[DVec3], ring: &mut [DVec3]) {
    let count = ring.len();
    if previous.len() != count || count == 0 {
        return;
    }
    let mut best_shift = 0usize;
    let mut best_cost = f64::INFINITY;
    for shift in 0..count {
        let mut cost = 0.0;
        for index in 0..count {
            let other = previous.get(index).copied().unwrap_or(DVec3::ZERO);
            let point = ring.get((index + shift) % count).copied().unwrap_or(DVec3::ZERO);
            cost += (other - point).length_squared();
        }
        if cost < best_cost - 1.0e-9 {
            best_cost = cost;
            best_shift = shift;
        }
    }
    ring.rotate_left(best_shift);
}

/// The signed area of a closed ring in square millimetres; positive for counter-clockwise.
fn signed_area(ring: &[DVec2]) -> f64 {
    let mut twice = 0.0;
    for (index, point) in ring.iter().enumerate() {
        let next = ring.get((index + 1) % ring.len()).copied().unwrap_or(*point);
        twice += point.x * next.y - next.x * point.y;
    }
    twice * 0.5
}

/// Whether two non-adjacent edges of a closed ring meet.
fn ring_crosses_itself(ring: &[DVec2]) -> bool {
    let count = ring.len();
    if count < 4 {
        return false;
    }
    let edge = |index: usize| (ring[index], ring[(index + 1) % count]);
    let boxes =
        |(a, b): (DVec2, DVec2)| (DVec2::new(a.x.min(b.x), a.y.min(b.y)), DVec2::new(a.x.max(b.x), a.y.max(b.y)));
    for i in 0..count {
        let first = edge(i);
        let (first_min, first_max) = boxes(first);
        for j in i + 1..count {
            if j == i + 1 || (i == 0 && j + 1 == count) {
                continue;
            }
            let second = edge(j);
            let (second_min, second_max) = boxes(second);
            if first_max.x < second_min.x
                || second_max.x < first_min.x
                || first_max.y < second_min.y
                || second_max.y < first_min.y
            {
                continue;
            }
            if segments_intersect(first.0, first.1, second.0, second.1) {
                return true;
            }
        }
    }
    false
}

/// Whether two 2D segments cross or overlap.
fn segments_intersect(a0: DVec2, a1: DVec2, b0: DVec2, b1: DVec2) -> bool {
    let cross = |u: DVec2, v: DVec2| u.x * v.y - u.y * v.x;
    let r = a1 - a0;
    let s = b1 - b0;
    let denominator = cross(r, s);
    let offset = b0 - a0;
    if denominator.abs() <= 1.0e-12 {
        if cross(offset, r).abs() > 1.0e-9 {
            return false;
        }
        let r_length = r.length_squared();
        if r_length <= 1.0e-18 {
            return false;
        }
        let t0 = offset.dot(r) / r_length;
        let t1 = (b1 - a0).dot(r) / r_length;
        let (low, high) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
        return high > 1.0e-9 && low < 1.0 - 1.0e-9;
    }
    let t = cross(offset, s) / denominator;
    let u = cross(offset, r) / denominator;
    (-1.0e-9..=1.0 + 1.0e-9).contains(&t) && (-1.0e-9..=1.0 + 1.0e-9).contains(&u)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::f64::consts::TAU;

    use super::*;

    fn square(size: f64) -> Vec<DVec2> {
        vec![DVec2::new(0.0, 0.0), DVec2::new(size, 0.0), DVec2::new(size, size), DVec2::new(0.0, size)]
    }

    fn circle(radius: f64, count: usize) -> Vec<DVec2> {
        (0..count)
            .map(|index| {
                let angle = TAU * index as f64 / count as f64;
                DVec2::new(radius * angle.cos(), radius * angle.sin())
            })
            .collect()
    }

    fn section(points: Vec<DVec2>, origin: DVec3) -> Section {
        Section { points, frame: Frame { origin, ..Frame::WORLD } }
    }

    #[test]
    fn a_two_section_loft_is_a_closed_outward_shell_with_caps() {
        let sections = vec![section(square(20.0), DVec3::ZERO), section(square(20.0), DVec3::new(0.0, 0.0, 100.0))];
        let rings = loft_rings(&sections).expect("rings");
        assert_eq!(rings.len(), 2);
        assert_eq!(rings[0].len(), RING_VERTICES);
        let shell = loft_shell(&rings, SweepEnds::default()).expect("shell");
        let volume = signed_volume(&shell.positions, &shell.triangles);
        assert!((volume - 40_000.0).abs() < volume * 0.01, "volume was {volume}");
        assert!(volume > 0.0, "the shell is outward");
        let min = shell.positions.iter().fold(DVec3::splat(f64::INFINITY), |a, b| a.min(*b));
        let max = shell.positions.iter().fold(DVec3::splat(f64::NEG_INFINITY), |a, b| a.max(*b));
        assert!((min.z).abs() < 1.0e-9 && (max.z - 100.0).abs() < 1.0e-9);
    }

    #[test]
    fn sections_of_different_vertex_counts_are_corresponded_without_twisting() {
        let sections =
            vec![section(circle(20.0, 12), DVec3::ZERO), section(circle(10.0, 31), DVec3::new(0.0, 0.0, 80.0))];
        let rings = loft_rings(&sections).expect("rings");
        assert_eq!(rings[0].len(), RING_VERTICES);
        assert_eq!(rings[1].len(), RING_VERTICES);
        // Every vertex of the second ring pairs near the same angle of the first: no twisted quad
        // reaches across the body.
        for (a, b) in rings[0].iter().zip(rings[1].iter()) {
            let angle_a = a.y.atan2(a.x);
            let angle_b = b.y.atan2(b.x);
            let mut delta = angle_b - angle_a;
            while delta > std::f64::consts::PI {
                delta -= TAU;
            }
            while delta < -std::f64::consts::PI {
                delta += TAU;
            }
            assert!(delta.abs() < 0.2, "correspondence twisted by {delta}");
        }
        let shell = loft_shell(&rings, SweepEnds::default()).expect("shell");
        let volume = signed_volume(&shell.positions, &shell.triangles);
        let expected = std::f64::consts::PI * 80.0 * (20.0_f64.powi(2) + 20.0 * 10.0 + 10.0_f64.powi(2)) / 3.0;
        assert!(volume > expected * 0.5 && volume < expected * 1.3, "volume {volume} vs about {expected}");
    }

    #[test]
    fn a_single_section_a_crossing_ring_an_opposite_winding_and_coincident_sections_are_refused() {
        let one = vec![section(square(10.0), DVec3::ZERO)];
        assert!(matches!(loft_rings(&one), Err(LoftError::TooFewSections { .. })));

        let bow = vec![DVec2::new(0.0, 0.0), DVec2::new(20.0, 10.0), DVec2::new(20.0, 0.0), DVec2::new(0.0, 6.0)];
        let crossing = vec![section(square(10.0), DVec3::ZERO), section(bow, DVec3::new(0.0, 0.0, 50.0))];
        assert!(matches!(loft_rings(&crossing), Err(LoftError::RingSelfCrossing { index: 1 })));

        let mut reversed = square(10.0);
        reversed.reverse();
        let opposite = vec![section(square(10.0), DVec3::ZERO), section(reversed, DVec3::new(0.0, 0.0, 50.0))];
        assert!(matches!(loft_rings(&opposite), Err(LoftError::Winding { first: 0, second: 1 })));

        let coincident = vec![section(square(10.0), DVec3::ZERO), section(square(10.0), DVec3::ZERO)];
        assert!(matches!(loft_rings(&coincident), Err(LoftError::Empty)));

        let flat = vec![
            section(square(10.0), DVec3::ZERO),
            section(square(10.0), DVec3::new(0.0, 0.0, 50.0)),
            section(square(10.0), DVec3::new(0.0, 0.0, 100.0)),
        ];
        let rings = loft_rings(&flat).expect("rings");
        let both_collapsed = SweepEnds { start: SweepEnd::Collapse, end: SweepEnd::Collapse };
        let shell = loft_shell(&rings, both_collapsed).expect("three rings close at both ends");
        assert!(signed_volume(&shell.positions, &shell.triangles) > 0.0);
    }

    #[test]
    fn a_collapsed_end_closes_to_the_ring_centroid() {
        let sections = vec![section(square(20.0), DVec3::ZERO), section(square(10.0), DVec3::new(0.0, 0.0, 100.0))];
        let rings = loft_rings(&sections).expect("rings");
        let ends = SweepEnds { start: SweepEnd::Cap, end: SweepEnd::Collapse };
        let shell = loft_shell(&rings, ends).expect("shell");
        let volume = signed_volume(&shell.positions, &shell.triangles);
        assert!(volume > 0.0 && volume < 40_000.0, "the pointed end leaves less than a prism: {volume}");
        let apex = DVec3::new(5.0, 5.0, 100.0);
        assert!(
            shell.positions.iter().any(|point| (*point - apex).length() < 1.0e-6),
            "the collapsed end is the ring's centroid"
        );
    }

    #[test]
    fn a_curved_spine_of_three_sections_builds_one_closed_shell() {
        let sections = vec![
            section(square(20.0), DVec3::ZERO),
            Section {
                points: square(16.0),
                frame: Frame {
                    origin: DVec3::new(10.0, 0.0, 50.0),
                    x: DVec3::X,
                    y: (DVec3::Y + DVec3::Z).normalize(),
                    z: DVec3::new(0.0, -1.0, 1.0).normalize(),
                },
            },
            Section {
                points: square(10.0),
                frame: Frame {
                    origin: DVec3::new(20.0, 0.0, 100.0),
                    x: DVec3::X,
                    y: (DVec3::Y + DVec3::Z).normalize(),
                    z: DVec3::new(0.0, -1.0, 1.0).normalize(),
                },
            },
        ];
        let rings = loft_rings(&sections).expect("rings");
        let shell = loft_shell(&rings, SweepEnds::default()).expect("curved shell");
        let volume = signed_volume(&shell.positions, &shell.triangles);
        assert!(volume > 1000.0, "a curved loft encloses volume: {volume}");
        assert!(shell.triangles.len() > 4);
    }
}
