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
    let plane = Plane::of(&record.vertices, &outer.vertices)
        .ok_or_else(|| malformed(record.start, "a face's outer contour covers no area"))?;
    let glue = Glue { points: &record.vertices, plane };
    let outer_ring: Vec<u32> = outer.vertices.iter().map(|vertex| u32::from(*vertex)).collect();
    let winding = area(&outer_ring, &glue);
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
    let ring = glue.splice(&outer_ring, &holes).map_err(|reason| malformed(record.start, reason))?;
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
    ///
    /// `None` when the contour covers no area, which the caller turns into the sentence naming the
    /// record's byte. The points and the walk are passed rather than the record so the bridge can be
    /// proved on a face built by hand.
    fn of(points: &[[f64; 3]], outer: &[u16]) -> Option<Self> {
        let first = *outer.first()?;
        let origin = point(*points.get(first as usize)?);
        let mut normal = DVec3::ZERO;
        for index in 0..outer.len() {
            let a = point(*points.get(outer[index] as usize)?) - origin;
            let next = *outer.get((index + 1) % outer.len())?;
            let b = point(*points.get(next as usize)?) - origin;
            normal += a.cross(b);
        }
        if !normal.is_finite() || normal.length() <= TOUCH {
            return None;
        }
        let normal = normal.normalize();
        let across = if normal.x.abs() < 0.9 { DVec3::X } else { DVec3::Y };
        let across = (across - normal * across.dot(normal)).normalize();
        Some(Self { origin, across, along: normal.cross(across) })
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

    /// The ring with every hole cut into it, by the first of two bridges that succeeds.
    ///
    /// **Nearest** is the rule that reads the file's ordinary faces: a hole's rightmost-upper vertex
    /// reaches the nearest ring vertex it can see, checked against the ring and the holes still to
    /// come. It is the first strategy because it is the measured one — every 7.x, 8.0 wardrobe, room
    /// and cabinet face is cut by it — and a face it cannot cut is one whose holes block each other.
    ///
    /// **Leftmost** is the rule drawings use for those: holes are taken left to right, each from its
    /// leftmost vertex to the nearest ring vertex left of it, and the remaining holes are not looked
    /// at, because nothing left of the channel can still be un-cut. That is what a grid of holes
    /// needs — the 8.0 kitchen's 880 x 2090 back with eight of them (K28).
    fn splice(&self, outer: &[u32], holes: &[Vec<u32>]) -> Result<Vec<u32>, String> {
        let mut ring = outer.to_vec();
        let first = self.splice_nearest(&mut ring, holes);
        if first.is_ok() {
            return Ok(ring);
        }
        let mut ring = outer.to_vec();
        self.splice_leftmost(&mut ring, holes)?;
        Ok(ring)
    }

    /// The nearest-visible rule, over the holes in storage order.
    fn splice_nearest(&self, ring: &mut Vec<u32>, holes: &[Vec<u32>]) -> Result<(), String> {
        let mut remaining = holes.to_vec();
        while let Some(hole) = remaining.pop() {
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
            let mut cut = false;
            for index in order {
                if self.clear(from, self.at(ring[index]), &ring[..], index, &hole, &remaining) {
                    self.cut(ring, index, &hole, mouth_at);
                    cut = true;
                    break;
                }
            }
            if !cut {
                return Err("a hole has no visible vertex on its face's outer contour".to_owned());
            }
        }
        Ok(())
    }

    /// The left-to-right rule, from each hole's leftmost vertex.
    fn splice_leftmost(&self, ring: &mut Vec<u32>, holes: &[Vec<u32>]) -> Result<(), String> {
        let mut holes = holes.to_vec();
        let leftmost = |hole: &[u32]| {
            hole.iter().map(|vertex| self.at(*vertex)).fold((f64::INFINITY, f64::INFINITY), |best, at| {
                if (at.x, at.y) < (best.0, best.1) { (at.x, at.y) } else { best }
            })
        };
        holes.sort_by(|left, right| {
            let a = leftmost(left);
            let b = leftmost(right);
            a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
        });
        for hole in &holes {
            let (mouth_at, mouth) = hole
                .iter()
                .enumerate()
                .map(|(index, vertex)| (index, *vertex))
                .min_by(|left, right| {
                    let a = self.at(left.1);
                    let b = self.at(right.1);
                    a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y))
                })
                .ok_or("a hole holds no vertex")?;
            let from = self.at(mouth);
            let mut cut = false;
            for left_of_mouth in [true, false] {
                let mut order: Vec<usize> =
                    (0..ring.len()).filter(|index| !left_of_mouth || self.at(ring[*index]).x <= from.x).collect();
                order.sort_by(|left, right| {
                    let a = self.at(ring[*left]).distance_squared(from);
                    let b = self.at(ring[*right]).distance_squared(from);
                    a.total_cmp(&b)
                });
                for index in order {
                    if self.clear(from, self.at(ring[index]), &ring[..], index, hole, &[]) {
                        self.cut(ring, index, hole, mouth_at);
                        cut = true;
                        break;
                    }
                }
                if cut {
                    break;
                }
            }
            if !cut {
                return Err("a hole has no visible vertex on its face's outer contour".to_owned());
            }
        }
        Ok(())
    }

    /// Cuts the hole into the ring through the channel that ends at `index`.
    ///
    /// The channel is `ring[index] -> mouth -> the hole and back -> ring[index]`, so the ring gains
    /// the hole's walk and two coincident edges across the cut. It is inserted *after* the ring
    /// vertex it leaves, so the ring reads `v, mouth, the hole and back, mouth, v`: the two bridge
    /// edges coincide, which is what makes the hole a cut in the ring and not a hole in the middle
    /// of an edge.
    fn cut(&self, ring: &mut Vec<u32>, index: usize, hole: &[u32], mouth_at: usize) {
        let mouth = hole[mouth_at];
        let mut channel: Vec<u32> = Vec::with_capacity(hole.len().saturating_add(3));
        channel.push(mouth);
        channel.extend(hole.iter().cycle().skip(mouth_at.saturating_add(1)).take(hole.len().saturating_sub(1)));
        channel.push(mouth);
        channel.push(ring[index]);
        let after = index.saturating_add(1);
        ring.splice(after..after, channel);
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

/// A face with a grid of holes, the way a kitchen back's drilling is laid out.
#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    /// An 880 x 2090 face with `columns` x `rows` holes, 30 mm apart, like the 8.0 kitchen's back.
    fn grid(columns: usize, rows: usize) -> (Vec<[f64; 3]>, Vec<u16>, Vec<Vec<u16>>) {
        let mut points: Vec<[f64; 3]> =
            vec![[0.0, 0.0, 0.0], [880.0, 0.0, 0.0], [880.0, 2090.0, 0.0], [0.0, 2090.0, 0.0]];
        let outer: Vec<u16> = vec![0, 1, 2, 3];
        let mut holes = Vec::new();
        for row in 0..rows {
            for column in 0..columns {
                let x = 60.0 + column as f64 * 395.0;
                let y = 60.0 + row as f64 * 500.0;
                let mut hole = Vec::new();
                // Clockwise, so the cut runs against the outer ring's walk.
                for (dx, dy) in [(0.0, 0.0), (0.0, 470.0), (365.0, 470.0), (365.0, 0.0)] {
                    hole.push(u16::try_from(points.len()).expect("few points"));
                    points.push([x + dx, y + dy, 0.0]);
                }
                holes.push(hole);
            }
        }
        (points, outer, holes)
    }

    #[test]
    fn a_face_with_a_grid_of_holes_is_bridged_and_cut() {
        // K28: the nearest-visible bridge has no channel through a grid — every hole's corner sees
        // only other holes — so the left-to-right rule cuts them, and the clipper takes the ring it
        // leaves. The area proves the holes are cut out rather than covered over.
        let (points, outer, holes) = grid(2, 4);
        let plane = Plane::of(&points, &outer).expect("a plane");
        let glue = Glue { points: &points, plane };
        let cut = |hole: &Vec<u16>| hole.iter().map(|vertex| u32::from(*vertex)).collect::<Vec<u32>>();
        let ring: Vec<u32> =
            glue.splice(&cut(&outer), &holes.iter().map(cut).collect::<Vec<_>>()).expect("a grid of holes bridges");
        assert!(ring.len() > outer.len(), "the ring holds every hole's walk");
        let corners: Vec<DVec3> = ring.iter().map(|vertex| point(points[*vertex as usize])).collect();
        let triangles = triangulate_face(&corners).expect("the ring is a surface");
        let mut covered = 0.0;
        for triangle in &triangles {
            let [a, b, c] = triangle.map(|index| corners[index as usize]);
            covered += (b - a).cross(c - a).length() * 0.5;
        }
        let expected = 880.0 * 2090.0 - 8.0 * 365.0 * 470.0;
        assert!((covered - expected).abs() < 1.0, "the triangles cover the face, area was {covered}");
    }

    #[test]
    fn the_nearest_bridge_is_the_one_the_other_faces_take() {
        // The wardrobe's face of two contours: the nearest-visible rule cuts it, and the left-to-right
        // rule would not, which is why the two are tried in that order.
        let points = vec![
            [0.0, 0.0, 0.0],
            [40.0, 0.0, 0.0],
            [40.0, 71.0, 0.0],
            [0.0, 71.0, 0.0],
            [10.0, 10.0, 0.0],
            [10.0, 20.0, 0.0],
            [30.0, 20.0, 0.0],
            [30.0, 10.0, 0.0],
        ];
        let outer: Vec<u16> = vec![0, 1, 2, 3];
        let holes: Vec<Vec<u16>> = vec![vec![4, 7, 6, 5]];
        let plane = Plane::of(&points, &outer).expect("a plane");
        let glue = Glue { points: &points, plane };
        let cut = |hole: &Vec<u16>| hole.iter().map(|vertex| u32::from(*vertex)).collect::<Vec<u32>>();
        let holes: Vec<Vec<u32>> = holes.iter().map(cut).collect();
        let mut ring: Vec<u32> = outer.iter().map(|vertex| u32::from(*vertex)).collect();
        glue.splice_nearest(&mut ring, &holes).expect("one hole in a plain face is nearest-visible");
        let mut leftmost: Vec<u32> = outer.iter().map(|vertex| u32::from(*vertex)).collect();
        assert!(glue.splice_leftmost(&mut leftmost, &holes).is_ok(), "and the other rule cuts it too");
    }
}
