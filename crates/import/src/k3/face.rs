//! Triangulating one face of a record: its outer contour and the holes inside it.
//!
//! K3 gives a face as flat contours — the first is the outer one and the rest are holes — and a body
//! needs triangles. Ear clipping takes one simple ring, so every hole is first bridged into the outer
//! ring with a zero-width channel: the ring is spliced through the hole's rightmost vertex and the
//! nearest outer vertex that can see it, which turns the ring with a hole into one ring with a cut in
//! it. The triangulator then cuts the ears, and the repeated channel vertices are dropped by it.
//!
//! Nothing here invents geometry: a face that cannot be bridged or cut is refused with the byte the
//! record starts at, because a hole covered with triangles is a board that cannot be drilled.

use geom::{DVec2, DVec3, triangulate_face};

use crate::error::ImportError;
use crate::k3::{malformed, pool::MeshRecord, topology::Loop};

/// Two bridge endpoints closer than this are the same point, in millimetres.
const TOUCH: f64 = 1.0e-9;

/// The triangles of one face, as indices into the record's own vertices.
pub(crate) fn face(record: &MeshRecord, loops: &[Loop]) -> Result<Vec<[u32; 3]>, ImportError> {
    let Some(outer) = loops.first() else {
        return Err(malformed(record.start, "a face holds no contour"));
    };
    let plane = Plane::of(record, outer)?;
    let glue = Glue { points: &record.vertices, plane };
    let mut ring: Vec<u32> = outer.vertices.iter().map(|vertex| u32::from(*vertex)).collect();
    let winding = area(&ring, &glue);
    let mut holes: Vec<Vec<u32>> = Vec::with_capacity(loops.len().saturating_sub(1));
    for hole in loops.iter().skip(1) {
        let mut ring_hole: Vec<u32> = hole.vertices.iter().map(|vertex| u32::from(*vertex)).collect();
        if ring_hole.len() < 3 {
            continue;
        }
        // A hole wound the same way as the outer ring is the file's own outline turning back on
        // itself; reversing it is what makes the channel a cut and not a crossing.
        if area(&ring_hole, &glue) * winding > 0.0 {
            ring_hole.reverse();
        }
        holes.push(ring_hole);
    }
    while let Some(hole) = holes.pop() {
        glue.bridge(&mut ring, &hole, &holes).map_err(|reason| malformed(record.start, reason))?;
    }
    let points: Vec<DVec3> = ring.iter().map(|vertex| point(record.vertices[*vertex as usize])).collect();
    let triangles = triangulate_face(&points)
        .map_err(|error| malformed(record.start, format!("a face is not a surface: {error}")))?;
    let triangles: Vec<[u32; 3]> =
        triangles.into_iter().map(|triangle| triangle.map(|index| ring[index as usize])).collect();
    Ok(stitch(&triangles, &ring, &record.vertices))
}

/// Splits a triangle's edge wherever the face has a vertex lying on it.
///
/// Ear clipping drops a point that sits on a straight boundary, which is right for a drawing and
/// wrong for a surface: the neighbouring face still ends at that point, and the two would meet at a
/// T-junction that shows as a crack. The vertex is put back by splitting the triangle that spans it,
/// so every point of every contour belongs to a triangle again.
fn stitch(triangles: &[[u32; 3]], ring: &[u32], vertices: &[[f64; 3]]) -> Vec<[u32; 3]> {
    let mut out = Vec::with_capacity(triangles.len());
    for triangle in triangles {
        let mut corners: Vec<u32> = Vec::with_capacity(6);
        for side in 0..3 {
            let from = triangle[side];
            let to = triangle[(side + 1) % 3];
            corners.push(from);
            let mut between: Vec<(f64, u32)> = ring
                .iter()
                .copied()
                .filter(|vertex| *vertex != from && *vertex != to)
                .filter_map(|vertex| {
                    let at = interior(vertices[from as usize], vertices[to as usize], vertices[vertex as usize])?;
                    Some((at, vertex))
                })
                .collect();
            between.sort_by(|left, right| left.0.total_cmp(&right.0));
            between.dedup_by_key(|(_, vertex)| *vertex);
            corners.extend(between.into_iter().map(|(_, vertex)| vertex));
        }
        // The corners now run around the triangle with the points that lie on its edges between its
        // own vertices; fanning from the first keeps the winding and adds the missing triangles.
        for index in 1..corners.len().saturating_sub(1) {
            out.push([corners[0], corners[index], corners[index + 1]]);
        }
    }
    out
}

/// How far along `from..to` the point `at` lies, when it lies strictly inside it.
fn interior(from: [f64; 3], to: [f64; 3], at: [f64; 3]) -> Option<f64> {
    let length = [(to[0] - from[0]), (to[1] - from[1]), (to[2] - from[2])];
    let offset = [(at[0] - from[0]), (at[1] - from[1]), (at[2] - from[2])];
    let squared = length[0] * length[0] + length[1] * length[1] + length[2] * length[2];
    if squared <= 0.0 {
        return None;
    }
    let along = (offset[0] * length[0] + offset[1] * length[1] + offset[2] * length[2]) / squared;
    if !(TOUCH..=1.0 - TOUCH).contains(&along) {
        return None;
    }
    let miss = [offset[0] - length[0] * along, offset[1] - length[1] * along, offset[2] - length[2] * along];
    (miss[0] * miss[0] + miss[1] * miss[1] + miss[2] * miss[2] <= TOUCH * TOUCH).then_some(along)
}

/// The plane a face lies in.
struct Plane {
    origin: DVec3,
    across: DVec3,
    along: DVec3,
}

impl Plane {
    /// The plane of one face, from the Newell normal of its outer contour.
    fn of(record: &MeshRecord, outer: &Loop) -> Result<Self, ImportError> {
        let origin = point(record.vertices[outer.vertices[0] as usize]);
        let mut normal = DVec3::ZERO;
        for index in 0..outer.vertices.len() {
            let a = point(record.vertices[outer.vertices[index] as usize]) - origin;
            let next = outer.vertices[(index + 1) % outer.vertices.len()];
            let b = point(record.vertices[next as usize]) - origin;
            normal += a.cross(b);
        }
        if !normal.is_finite() || normal.length() <= TOUCH {
            return Err(malformed(record.start, "a face's outer contour covers no area"));
        }
        let normal = normal.normalize();
        let across = if normal.x.abs() < 0.9 { DVec3::X } else { DVec3::Y };
        let across = (across - normal * across.dot(normal)).normalize();
        Ok(Self { origin, across, along: normal.cross(across) })
    }

    /// One point of the record, flat in the face's plane.
    fn flat(&self, at: [f64; 3]) -> DVec2 {
        let local = point(at) - self.origin;
        DVec2::new(local.dot(self.across), local.dot(self.along))
    }
}

/// One vertex, as a point the geometry crate speaks.
fn point(vertex: [f64; 3]) -> DVec3 {
    DVec3::new(vertex[0], vertex[1], vertex[2])
}

/// The bridging work, which needs the plane and the record's own points.
struct Glue<'a> {
    points: &'a [[f64; 3]],
    plane: Plane,
}

impl Glue<'_> {
    /// The flat position of one vertex of the record.
    fn at(&self, vertex: u32) -> DVec2 {
        self.plane.flat(self.points[vertex as usize])
    }

    /// Splices one hole into the ring through a channel, or says why it cannot.
    fn bridge(&self, ring: &mut Vec<u32>, hole: &[u32], others: &[Vec<u32>]) -> Result<(), String> {
        let (mouth_at, mouth) = hole
            .iter()
            .enumerate()
            .map(|(index, vertex)| (index, *vertex))
            .max_by(|left, right| {
                let a = self.at(left.1);
                let b = self.at(right.1);
                a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y))
            })
            .ok_or("a hole holds no vertex")?;
        let from = self.at(mouth);
        let mut order: Vec<usize> = (0..ring.len()).collect();
        order.sort_by(|left, right| {
            let a = self.at(ring[*left]).distance_squared(from);
            let b = self.at(ring[*right]).distance_squared(from);
            a.total_cmp(&b)
        });
        for index in order {
            if self.clear(from, self.at(ring[index]), ring, index, hole, others) {
                // The channel is `ring[index] -> mouth -> the hole and back -> ring[index]`, so the
                // ring gains the hole's walk and two coincident edges across the cut.
                let mut channel: Vec<u32> = Vec::with_capacity(hole.len().saturating_add(3));
                channel.push(mouth);
                channel.extend(hole.iter().cycle().skip(mouth_at.saturating_add(1)).take(hole.len().saturating_sub(1)));
                channel.push(mouth);
                channel.push(ring[index]);
                // The channel is inserted *after* the ring vertex it leaves, so the ring reads
                // `v, mouth, the hole and back, mouth, v`: the two bridge edges coincide, which is
                // what makes the hole a cut in the ring and not a hole in the middle of an edge.
                let after = index.saturating_add(1);
                ring.splice(after..after, channel);
                return Ok(());
            }
        }
        Err("a hole has no visible vertex on its face's outer contour".to_owned())
    }

    /// Whether the channel from `from` to `to` crosses nothing but the edges it starts and ends on.
    fn clear(&self, from: DVec2, to: DVec2, ring: &[u32], index: usize, hole: &[u32], others: &[Vec<u32>]) -> bool {
        for (at, vertex) in ring.iter().enumerate() {
            let next = ring[(at + 1) % ring.len()];
            // The two ring edges the channel touches at its own end are not crossings.
            if at == index || (at + 1) % ring.len() == index {
                continue;
            }
            if crosses(from, to, self.at(*vertex), self.at(next)) {
                return false;
            }
        }
        for other in std::iter::once(hole).chain(others.iter().map(Vec::as_slice)) {
            for (at, vertex) in other.iter().enumerate() {
                let next = other[(at + 1) % other.len()];
                if crosses(from, to, self.at(*vertex), self.at(next)) {
                    return false;
                }
            }
        }
        true
    }
}

/// Whether two segments cross, or touch anywhere but at a shared end.
fn crosses(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
    let first = orient(a, b, c);
    let second = orient(a, b, d);
    let third = orient(c, d, a);
    let fourth = orient(c, d, b);
    if first * second < -TOUCH && third * fourth < -TOUCH {
        return true;
    }
    let touches = (first.abs() <= TOUCH && on_segment(a, b, c))
        || (second.abs() <= TOUCH && on_segment(a, b, d))
        || (third.abs() <= TOUCH && on_segment(c, d, a))
        || (fourth.abs() <= TOUCH && on_segment(c, d, b));
    touches && !(near(a, c) || near(a, d) || near(b, c) || near(b, d))
}

/// Twice the signed area of the triangle `a, b, c`.
fn orient(a: DVec2, b: DVec2, c: DVec2) -> f64 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

/// Whether `p`, known to lie on the line `a..b`, is inside the segment.
fn on_segment(a: DVec2, b: DVec2, p: DVec2) -> bool {
    p.x >= a.x.min(b.x) - TOUCH
        && p.x <= a.x.max(b.x) + TOUCH
        && p.y >= a.y.min(b.y) - TOUCH
        && p.y <= a.y.max(b.y) + TOUCH
}

/// Whether two points are the same place.
fn near(a: DVec2, b: DVec2) -> bool {
    a.distance_squared(b) <= TOUCH * TOUCH
}

/// Twice the signed area of a ring, in the face's plane.
fn area(ring: &[u32], glue: &Glue<'_>) -> f64 {
    let mut sum = 0.0;
    for index in 0..ring.len() {
        let a = glue.at(ring[index]);
        let b = glue.at(ring[(index + 1) % ring.len()]);
        sum += a.x * b.y - b.x * a.y;
    }
    sum
}
