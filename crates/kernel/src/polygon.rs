//! Robust normalization of planar polygon profiles.
//!
//! The profile port receives polygons from documents, imports and generated cutters. A raw loop may
//! repeat a point, wind the wrong way, cross itself, cross a hole or list a hole that is wound like
//! an outer ring. Normalization builds the planar arrangement of every input edge: edges are split
//! at every crossing and endpoint contact, welded into shared vertices, and every atomic edge is
//! kept only when the fill rule differs on its two sides. The kept edges are chained into simple
//! rings, orientated with the material on the left (outer counter-clockwise, hole clockwise), and
//! paired into one [`Profile`] per connected component.
//!
//! Two fill rules are provided: [`FillRule::NonZero`] fills every region where the outer loop's
//! winding number is non-zero, and [`FillRule::EvenOdd`] fills odd crossings. A hole always removes
//! its own filled interior from the outer region, whichever way its points were wound.
//!
//! Coordinates are millimetres. The predicates are exact (`geom::predicates`), the welding and
//! side-probe tolerances are the same sub-micrometre scale the planar boolean uses.

use std::collections::HashMap;

use geom::predicates::{orient2d, polygon_orientation};
use geom::{DVec2, Frame};

use crate::{KernelError, Profile, Result, signed_area};

/// How overlapping or self-crossing loops decide which side is inside.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FillRule {
    /// A point is inside when the outer loop winds around it at least once (`winding != 0`).
    #[default]
    NonZero,
    /// A point is inside when a ray crosses an odd number of outer edges.
    EvenOdd,
}

/// Distance at which two split points are one vertex, in millimetres.
const WELD_TOLERANCE: f64 = 1.0e-6;
/// Distance from an edge at which its left and right sides are tested, in millimetres.
const SIDE_OFFSET: f64 = 1.0e-5;
/// Smallest edge length kept in the arrangement, in millimetres.
const MIN_EDGE: f64 = 1.0e-9;
/// Smallest signed area a normalized ring may have, in square millimetres.
const MIN_AREA: f64 = 1.0e-9;
/// Largest number of input segment pairs one normalization may test.
const MAX_SEGMENT_PAIRS: usize = 4_000_000;
/// Largest number of components one normalized profile may produce.
const MAX_COMPONENTS: usize = 256;
/// Angular coincidence for the chaining turn test, in radians.
const ANGLE_EPSILON: f64 = 1.0e-9;

/// Normalizes a profile into one or more simple outer-plus-hole profiles.
///
/// The input winding is ignored. Self-intersections are split at their crossings, overlapping
/// edges are merged, and each resulting connected component is returned with its outer ring
/// counter-clockwise and its holes clockwise. An input that contains no positive area is refused.
pub fn normalize_profile(profile: &Profile, rule: FillRule) -> Result<Vec<Profile>> {
    validate_points(&profile.outer, "outer")?;
    for (index, hole) in profile.holes.iter().enumerate() {
        validate_points(hole, &format!("hole {index}"))?;
    }
    let outer = clean_loop(&profile.outer, "outer")?;
    let mut holes = Vec::with_capacity(profile.holes.len());
    for (index, hole) in profile.holes.iter().enumerate() {
        holes.push(clean_loop(hole, &format!("hole {index}"))?);
    }
    let outer_count = outer.len();
    let hole_count = holes.len();
    let loops = Loops { outer, holes };
    let components = normalize_loops(&loops, rule)?;
    if components.is_empty() {
        return Err(KernelError::InvalidInput(format!(
            "the polygon covers no area (outer {outer_count} points, {hole_count} holes)"
        )));
    }
    Ok(components)
}

/// Returns the surfaces of one linear extrusion of a profile.
///
/// The profile is normalized first with [`FillRule::NonZero`], so a self-intersecting or wrongly
/// wound outline still produces the surfaces of the solid the kernel builds.
pub fn extrusion_surfaces(profile: &Profile, frame: &Frame, height: f64) -> Result<crate::ExtrusionSurfaces> {
    if !frame.is_orthonormal() {
        return Err(KernelError::InvalidInput("frame axes are not orthonormal".into()));
    }
    if !height.is_finite() || height <= 0.0 {
        return Err(KernelError::InvalidInput(format!("invalid extrusion height: {height}")));
    }
    let components = normalize_profile(profile, FillRule::NonZero)?;
    Ok(crate::ExtrusionSurfaces::of_components(components, *frame, height))
}

fn validate_points(points: &[DVec2], name: &str) -> Result<()> {
    if points.len() < 3 {
        return Err(KernelError::InvalidInput(format!("{name} needs at least three points")));
    }
    for (index, point) in points.iter().enumerate() {
        if !point.is_finite() {
            return Err(KernelError::InvalidInput(format!("{name} point {index} is not finite")));
        }
    }
    Ok(())
}

/// Removes repeated neighbours and collinear points, and leaves a non-degenerate ring.
fn clean_loop(points: &[DVec2], name: &str) -> Result<Vec<DVec2>> {
    let mut ring: Vec<DVec2> = Vec::with_capacity(points.len());
    for &point in points {
        if ring.last().is_some_and(|last| (*last - point).length() <= WELD_TOLERANCE) {
            continue;
        }
        ring.push(point);
    }
    while ring.len() > 1
        && ring.first().zip(ring.last()).is_some_and(|(first, last)| (*first - *last).length() <= WELD_TOLERANCE)
    {
        ring.pop();
    }
    simplify_ring(&mut ring);
    if ring.len() < 3 {
        return Err(KernelError::InvalidInput(format!("{name} has fewer than three distinct points")));
    }
    Ok(ring)
}

/// Drops points that lie on the straight segment between their neighbours.
fn simplify_ring(ring: &mut Vec<DVec2>) {
    let mut changed = true;
    let mut guard = 0usize;
    while changed && ring.len() > 3 && guard <= ring.len().saturating_mul(2) {
        changed = false;
        guard += 1;
        let mut index = 0usize;
        while index < ring.len() && ring.len() > 3 {
            let length = ring.len();
            let previous = ring.get((index + length - 1) % length).copied();
            let current = ring.get(index).copied();
            let next = ring.get((index + 1) % length).copied();
            if let (Some(previous), Some(current), Some(next)) = (previous, current, next) {
                let collinear = orient2d(previous, current, next) == 0.0;
                let between = (current - previous).dot(next - current) >= 0.0;
                let duplicate = (next - current).length() <= WELD_TOLERANCE;
                if collinear && (between || duplicate) {
                    ring.remove(index);
                    changed = true;
                    continue;
                }
            }
            index += 1;
        }
    }
}

/// The cleaned input loops, already orientated outer CCW and holes CW (where orientation exists).
struct Loops {
    outer: Vec<DVec2>,
    holes: Vec<Vec<DVec2>>,
}

impl Loops {
    fn oriented(outer: &[DVec2], holes: &[Vec<DVec2>]) -> (Vec<DVec2>, Vec<Vec<DVec2>>) {
        let mut outer = outer.to_vec();
        if polygon_orientation(&outer) < 0 {
            outer.reverse();
        }
        let holes = holes
            .iter()
            .map(|hole| {
                let mut hole = hole.clone();
                if polygon_orientation(&hole) > 0 {
                    hole.reverse();
                }
                hole
            })
            .collect();
        (outer, holes)
    }

    fn inside(&self, point: DVec2, rule: FillRule) -> bool {
        let outer_winding = loop_winding(&self.outer, point);
        if !filled(outer_winding, rule) {
            return false;
        }
        for hole in &self.holes {
            if filled(loop_winding(hole, point), rule) {
                return false;
            }
        }
        true
    }

    fn segments(&self) -> Vec<(DVec2, DVec2)> {
        let mut segments = Vec::new();
        append_segments(&self.outer, &mut segments);
        for hole in &self.holes {
            append_segments(hole, &mut segments);
        }
        segments
    }
}

fn append_segments(ring: &[DVec2], out: &mut Vec<(DVec2, DVec2)>) {
    if ring.len() < 3 {
        return;
    }
    for index in 0..ring.len() {
        let Some(&start) = ring.get(index) else { continue };
        let Some(&end) = ring.get((index + 1) % ring.len()) else { continue };
        if (end - start).length() > MIN_EDGE {
            out.push((start, end));
        }
    }
}

fn filled(winding: i32, rule: FillRule) -> bool {
    match rule {
        FillRule::NonZero => winding != 0,
        FillRule::EvenOdd => winding.rem_euclid(2) == 1,
    }
}

/// Winding number of one closed loop around `point`, using exact orientation on each crossing.
fn loop_winding(ring: &[DVec2], point: DVec2) -> i32 {
    let mut winding = 0i32;
    if ring.len() < 3 {
        return 0;
    }
    for index in 0..ring.len() {
        let Some(&a) = ring.get(index) else { continue };
        let Some(&b) = ring.get((index + 1) % ring.len()) else { continue };
        if a.y <= point.y {
            if b.y > point.y && orient2d(a, b, point) > 0.0 {
                winding = winding.saturating_add(1);
            }
        } else if b.y <= point.y && orient2d(a, b, point) < 0.0 {
            winding = winding.saturating_sub(1);
        }
    }
    winding
}

fn normalize_loops(input: &Loops, rule: FillRule) -> Result<Vec<Profile>> {
    let (outer, holes) = Loops::oriented(&input.outer, &input.holes);
    let loops = Loops { outer, holes };
    let segments = loops.segments();
    if segments.is_empty() {
        return Ok(Vec::new());
    }
    let pairs = segments.len().saturating_mul(segments.len().saturating_sub(1)) / 2;
    if pairs > MAX_SEGMENT_PAIRS {
        return Err(KernelError::InvalidInput(format!(
            "a polygon has too many edges to normalize: {} edges exceed the pair budget",
            segments.len()
        )));
    }
    let mut splits: Vec<Vec<DVec2>> = vec![Vec::new(); segments.len()];
    for first in 0..segments.len() {
        for second in (first + 1)..segments.len() {
            let (Some(&a), Some(&b)) = (segments.get(first), segments.get(second)) else { continue };
            if let Some(point) = intersection(a, b) {
                split_at(&mut splits, first, point, a);
                split_at(&mut splits, second, point, b);
            }
            for &endpoint in &[b.0, b.1] {
                split_at(&mut splits, first, endpoint, a);
            }
            for &endpoint in &[a.0, a.1] {
                split_at(&mut splits, second, endpoint, b);
            }
        }
    }

    let mut vertices = VertexSet::default();
    let mut edges: Vec<(usize, usize)> = Vec::new();
    let mut seen: HashMap<(usize, usize), ()> = HashMap::new();
    for (index, &(start, end)) in segments.iter().enumerate() {
        let length = (end - start).length();
        if length <= MIN_EDGE {
            continue;
        }
        let mut points: Vec<(f64, DVec2)> = Vec::new();
        points.push((0.0, start));
        points.push((1.0, end));
        let Some(list) = splits.get(index) else { continue };
        for &point in list {
            let parameter = (point - start).dot(end - start) / (length * length);
            if parameter * length > WELD_TOLERANCE && (1.0 - parameter) * length > WELD_TOLERANCE {
                points.push((parameter, point));
            }
        }
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut ids: Vec<usize> = Vec::with_capacity(points.len());
        for (_, point) in points {
            let id = vertices.insert(point);
            if ids.last().copied() != Some(id) {
                ids.push(id);
            }
        }
        for pair in ids.windows(2) {
            let (Some(&left), Some(&right)) = (pair.first(), pair.get(1)) else { continue };
            if left == right {
                continue;
            }
            let key = if left < right { (left, right) } else { (right, left) };
            if seen.insert(key, ()).is_none() {
                edges.push((left, right));
            }
        }
    }

    let mut kept: Vec<KeptEdge> = Vec::new();
    for &(first, second) in &edges {
        let (Some(&start), Some(&end)) = (vertices.points.get(first), vertices.points.get(second)) else { continue };
        let direction = end - start;
        let length = direction.length();
        if length <= MIN_EDGE {
            continue;
        }
        let tangent = direction / length;
        let normal = DVec2::new(-tangent.y, tangent.x);
        let middle = (start + end) * 0.5;
        let left = middle + normal * SIDE_OFFSET;
        let right = middle - normal * SIDE_OFFSET;
        let left_inside = loops.inside(left, rule);
        let right_inside = loops.inside(right, rule);
        if left_inside == right_inside {
            continue;
        }
        if left_inside {
            kept.push(KeptEdge { start: first, end: second, from: start, to: end });
        } else {
            kept.push(KeptEdge { start: second, end: first, from: end, to: start });
        }
    }
    if kept.is_empty() {
        return Ok(Vec::new());
    }

    let loops_found = chain_loops(&kept)?;
    let mut outers: Vec<(Vec<DVec2>, Vec<Vec<DVec2>>)> = Vec::new();
    let mut hole_rings: Vec<Vec<DVec2>> = Vec::new();
    for ring in loops_found {
        let mut ring = ring;
        simplify_ring(&mut ring);
        if ring.len() < 3 {
            continue;
        }
        let area = signed_area(&ring);
        if area.abs() <= MIN_AREA {
            continue;
        }
        if area > 0.0 {
            outers.push((ring, Vec::new()));
        } else {
            hole_rings.push(ring);
        }
    }
    for hole in hole_rings {
        let Some(probe) = ring_probe(&hole) else { continue };
        let mut best: Option<(f64, usize)> = None;
        for (index, (outer, _)) in outers.iter().enumerate() {
            if !ring_contains(outer, probe) {
                continue;
            }
            let area = signed_area(outer).abs();
            if best.is_none_or(|(current, _)| area < current) {
                best = Some((area, index));
            }
        }
        if let Some((_, index)) = best
            && let Some((_, holes)) = outers.get_mut(index)
        {
            holes.push(hole);
        }
    }
    if outers.len() > MAX_COMPONENTS {
        return Err(KernelError::InvalidInput(format!(
            "a polygon normalizes to more than {MAX_COMPONENTS} components"
        )));
    }
    let mut profiles = Vec::with_capacity(outers.len());
    for (outer, holes) in outers {
        profiles.push(Profile::new(outer, holes)?);
    }
    profiles.sort_by(compare_profiles);
    Ok(profiles)
}

fn split_at(splits: &mut [Vec<DVec2>], index: usize, point: DVec2, segment: (DVec2, DVec2)) {
    let Some(list) = splits.get_mut(index) else { return };
    if !point_on_segment(point, segment) {
        return;
    }
    if list.iter().any(|existing| (*existing - point).length() <= WELD_TOLERANCE) {
        return;
    }
    list.push(point);
}

/// Whether `point` lies on the closed segment within the welding tolerance.
fn point_on_segment(point: DVec2, segment: (DVec2, DVec2)) -> bool {
    let (start, end) = segment;
    if !point.is_finite() || !start.is_finite() || !end.is_finite() {
        return false;
    }
    let direction = end - start;
    let length = direction.length();
    if length <= MIN_EDGE {
        return false;
    }
    // An intersection computed in `f64` is a few ulps off the supporting line; the perpendicular
    // distance compared with the weld tolerance accepts that rounding, while a genuinely unrelated
    // endpoint stays rejected.
    let offset = point - start;
    let perpendicular = offset.perp_dot(direction).abs() / length;
    if perpendicular > WELD_TOLERANCE {
        return false;
    }
    let along = offset.dot(direction) / length;
    along >= -WELD_TOLERANCE && along <= length + WELD_TOLERANCE
}

/// The crossing point of two segments, if they meet at a single point.
fn intersection(first: (DVec2, DVec2), second: (DVec2, DVec2)) -> Option<DVec2> {
    let (a, b) = first;
    let (c, d) = second;
    let o1 = orient2d(a, b, c);
    let o2 = orient2d(a, b, d);
    let o3 = orient2d(c, d, a);
    let o4 = orient2d(c, d, b);
    if !((o1 > 0.0 && o2 < 0.0) || (o1 < 0.0 && o2 > 0.0)) {
        return None;
    }
    if !((o3 > 0.0 && o4 < 0.0) || (o3 < 0.0 && o4 > 0.0)) {
        return None;
    }
    let r = b - a;
    let s = d - c;
    let denominator = r.perp_dot(s);
    if !denominator.is_finite() || denominator.abs() <= f64::EPSILON {
        return None;
    }
    let offset = c - a;
    let t = offset.perp_dot(s) / denominator;
    let u = offset.perp_dot(r) / denominator;
    if !t.is_finite() || !u.is_finite() || t <= 0.0 || t >= 1.0 || u <= 0.0 || u >= 1.0 {
        return None;
    }
    let point = a + r * t;
    point.is_finite().then_some(point)
}

/// A vertex welded to its neighbours within [`WELD_TOLERANCE`].
#[derive(Default)]
struct VertexSet {
    points: Vec<DVec2>,
    cells: HashMap<(i64, i64), Vec<usize>>,
}

impl VertexSet {
    fn insert(&mut self, point: DVec2) -> usize {
        let key = vertex_key(point);
        for step_x in -1..=1 {
            for step_y in -1..=1 {
                let Some(ids) = self.cells.get(&(key.0 + step_x, key.1 + step_y)) else { continue };
                for &id in ids {
                    let Some(existing) = self.points.get(id) else { continue };
                    if (existing.x - point.x).abs() <= WELD_TOLERANCE && (existing.y - point.y).abs() <= WELD_TOLERANCE
                    {
                        return id;
                    }
                }
            }
        }
        let id = self.points.len();
        self.points.push(point);
        self.cells.entry(key).or_default().push(id);
        id
    }
}

fn vertex_key(point: DVec2) -> (i64, i64) {
    ((point.x / WELD_TOLERANCE).round() as i64, (point.y / WELD_TOLERANCE).round() as i64)
}

#[derive(Clone, Copy)]
struct KeptEdge {
    start: usize,
    end: usize,
    from: DVec2,
    to: DVec2,
}

fn chain_loops(edges: &[KeptEdge]) -> Result<Vec<Vec<DVec2>>> {
    let mut outgoing: HashMap<usize, Vec<usize>> = HashMap::new();
    for (index, edge) in edges.iter().enumerate() {
        outgoing.entry(edge.start).or_default().push(index);
    }
    let mut used = vec![false; edges.len()];
    let mut rings: Vec<Vec<DVec2>> = Vec::new();
    for start in 0..edges.len() {
        if used.get(start).copied().unwrap_or(true) {
            continue;
        }
        let Some(first) = edges.get(start) else { continue };
        let start_vertex = first.start;
        let mut path = Vec::new();
        let mut current = start;
        let mut guard = 0usize;
        loop {
            path.push(current);
            if let Some(slot) = used.get_mut(current) {
                *slot = true;
            }
            let Some(at) = edges.get(current).map(|edge| edge.end) else { break };
            if at == start_vertex {
                break;
            }
            guard += 1;
            if guard > edges.len() {
                break;
            }
            let Some(next) = next_edge(at, edges[current], &outgoing, edges, &used) else { break };
            current = next;
        }
        if edges.get(current).map(|edge| edge.end) == Some(start_vertex) && !path.is_empty() {
            for simple in split_touching(path, edges) {
                if let Some(ring) = ring_of_path(&simple, edges) {
                    rings.push(ring);
                }
            }
        }
    }
    Ok(rings)
}

fn next_edge(
    at: usize,
    incoming: KeptEdge,
    outgoing: &HashMap<usize, Vec<usize>>,
    edges: &[KeptEdge],
    used: &[bool],
) -> Option<usize> {
    let candidates = outgoing.get(&at)?;
    let reverse = incoming.from - incoming.to;
    let reverse_angle = reverse.y.atan2(reverse.x);
    let mut best: Option<(f64, usize)> = None;
    for &index in candidates {
        if used.get(index).copied().unwrap_or(true) {
            continue;
        }
        let Some(edge) = edges.get(index) else { continue };
        let tangent = edge.to - edge.from;
        let angle = tangent.y.atan2(tangent.x);
        let mut turn = (angle - reverse_angle) % std::f64::consts::TAU;
        if turn < 0.0 {
            turn += std::f64::consts::TAU;
        }
        let turn = if turn <= ANGLE_EPSILON { std::f64::consts::TAU } else { turn };
        if best.is_none_or(|(current, _)| turn > current) {
            best = Some((turn, index));
        }
    }
    best.map(|(_, index)| index)
}

fn split_touching(path: Vec<usize>, edges: &[KeptEdge]) -> Vec<Vec<usize>> {
    let mut pending = vec![path];
    let mut simple = Vec::new();
    while let Some(path) = pending.pop() {
        let Some(first) = path.first().and_then(|&index| edges.get(index)) else { continue };
        let mut vertices = Vec::with_capacity(path.len() + 1);
        vertices.push(first.start);
        for &index in &path {
            if let Some(edge) = edges.get(index) {
                vertices.push(edge.end);
            }
        }
        let mut seen: HashMap<usize, usize> = HashMap::new();
        let mut repeat = None;
        for (index, vertex) in vertices.iter().enumerate().take(vertices.len().saturating_sub(1)) {
            if let Some(&earlier) = seen.get(vertex) {
                repeat = Some((earlier, index));
                break;
            }
            seen.insert(*vertex, index);
        }
        let Some((earlier, later)) = repeat else {
            simple.push(path);
            continue;
        };
        let cycle = path.get(earlier..later).map(<[usize]>::to_vec).unwrap_or_default();
        let mut rest = path.get(..earlier).map(<[usize]>::to_vec).unwrap_or_default();
        if let Some(tail) = path.get(later..) {
            rest.extend_from_slice(tail);
        }
        if !cycle.is_empty() {
            pending.push(cycle);
        }
        if !rest.is_empty() {
            pending.push(rest);
        }
    }
    simple
}

fn ring_of_path(path: &[usize], edges: &[KeptEdge]) -> Option<Vec<DVec2>> {
    let first = path.first().and_then(|&index| edges.get(index))?;
    let mut points = Vec::with_capacity(path.len());
    points.push(first.from);
    for &index in path {
        let edge = edges.get(index)?;
        points.push(edge.to);
    }
    if let (Some(&last), Some(&start)) = (points.last(), points.first())
        && (last - start).length() <= WELD_TOLERANCE
    {
        points.pop();
    }
    (points.len() >= 3).then_some(points)
}

fn ring_probe(ring: &[DVec2]) -> Option<DVec2> {
    for index in 0..ring.len() {
        let start = *ring.get(index)?;
        let end = *ring.get((index + 1) % ring.len())?;
        let direction = end - start;
        let length = direction.length();
        if length <= MIN_EDGE {
            continue;
        }
        let left = DVec2::new(-direction.y, direction.x) / length;
        return Some((start + end) * 0.5 + left * SIDE_OFFSET);
    }
    None
}

fn ring_contains(ring: &[DVec2], point: DVec2) -> bool {
    let mut inside = false;
    for index in 0..ring.len() {
        let Some(&a) = ring.get(index) else { continue };
        let Some(&b) = ring.get((index + 1) % ring.len()) else { continue };
        if (a.y > point.y) != (b.y > point.y) {
            let x = (b.x - a.x) * (point.y - a.y) / (b.y - a.y) + a.x;
            if point.x < x {
                inside = !inside;
            }
        }
    }
    inside
}

fn compare_profiles(first: &Profile, second: &Profile) -> std::cmp::Ordering {
    let key = |profile: &Profile| {
        let mut min = DVec2::new(f64::INFINITY, f64::INFINITY);
        for point in &profile.outer {
            min.x = min.x.min(point.x);
            min.y = min.y.min(point.y);
        }
        (min.x, min.y, profile.outer.len())
    };
    let a = key(first);
    let b = key(second);
    a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Vec<DVec2> {
        vec![DVec2::new(x, y), DVec2::new(x + width, y), DVec2::new(x + width, y + height), DVec2::new(x, y + height)]
    }

    fn raw(outer: Vec<DVec2>, holes: Vec<Vec<DVec2>>) -> Profile {
        Profile { outer, holes }
    }

    fn area(profile: &Profile) -> f64 {
        profile.area()
    }

    #[test]
    fn a_clockwise_outer_is_normalized_to_counter_clockwise() {
        let mut outer = rect(0.0, 0.0, 10.0, 10.0);
        outer.reverse();
        let profiles = normalize_profile(&raw(outer, Vec::new()), FillRule::NonZero).expect("normalize");
        assert_eq!(profiles.len(), 1);
        assert!(signed_area(&profiles[0].outer) > 0.0, "outer is counter-clockwise");
        assert!((area(&profiles[0]) - 100.0).abs() < 1.0e-9);
    }

    #[test]
    fn a_hole_wound_like_the_outer_ring_becomes_clockwise_and_subtracts() {
        let profiles = normalize_profile(
            &raw(rect(0.0, 0.0, 100.0, 100.0), vec![rect(20.0, 20.0, 20.0, 20.0)]),
            FillRule::NonZero,
        )
        .expect("normalize");
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].holes.len(), 1);
        assert!(signed_area(&profiles[0].outer) > 0.0);
        assert!(signed_area(&profiles[0].holes[0]) < 0.0, "hole reversed to clockwise");
        assert!((area(&profiles[0]) - (10_000.0 - 400.0)).abs() < 1.0e-9);
    }

    #[test]
    fn a_bow_tie_self_intersection_splits_into_two_valid_components() {
        let bow_tie = vec![DVec2::new(0.0, 0.0), DVec2::new(10.0, 10.0), DVec2::new(10.0, 0.0), DVec2::new(0.0, 10.0)];
        let profiles = normalize_profile(&raw(bow_tie, Vec::new()), FillRule::NonZero).expect("normalize bow tie");
        assert_eq!(profiles.len(), 2, "two triangles meeting at the crossing");
        let total: f64 = profiles.iter().map(area).sum();
        assert!((total - 50.0).abs() < 1.0e-6, "two 25 mm^2 triangles, got {total}");
        for profile in &profiles {
            assert!(signed_area(&profile.outer) > 0.0);
            assert_eq!(profile.outer.len(), 3);
        }
    }

    #[test]
    fn a_figure_eight_touching_at_a_corner_stays_two_components() {
        // Two squares drawn as one self-touching loop at their shared corner: the arrangement splits
        // the repeated vertex and keeps two simple rings.
        let outer = vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(10.0, 0.0),
            DVec2::new(10.0, 10.0),
            DVec2::new(20.0, 10.0),
            DVec2::new(20.0, 20.0),
            DVec2::new(10.0, 20.0),
            DVec2::new(10.0, 10.0),
            DVec2::new(0.0, 10.0),
        ];
        let profiles = normalize_profile(&raw(outer, Vec::new()), FillRule::NonZero).expect("normalize");
        let total: f64 = profiles.iter().map(area).sum();
        assert!((total - 200.0).abs() < 1.0e-6, "two 100 squares touching at a corner, got {total}");
        assert_eq!(profiles.len(), 2, "corner contact stays two components");
    }

    #[test]
    fn overlapping_holes_are_subtracted_once_and_the_hole_rule_is_consistent() {
        let profiles = normalize_profile(
            &raw(rect(0.0, 0.0, 100.0, 100.0), vec![rect(10.0, 10.0, 30.0, 30.0), rect(20.0, 20.0, 30.0, 30.0)]),
            FillRule::NonZero,
        )
        .expect("normalize");
        assert_eq!(profiles.len(), 1);
        // Each 30 x 30 hole removes 900 mm^2; the 20 x 20 overlap is removed once, not twice.
        let expected = 10_000.0 - (900.0 + 900.0 - 400.0);
        assert!((area(&profiles[0]) - expected).abs() < 1.0e-6, "area {}", area(&profiles[0]));
        assert_eq!(profiles[0].holes.len(), 1, "the overlapping holes become one hole");
        assert!((signed_area(&profiles[0].holes[0]).abs() - 1400.0).abs() < 1.0e-6);
    }

    #[test]
    fn a_double_wound_loop_follows_the_fill_rule() {
        // A small square traversed twice: non-zero fills it once, even-odd leaves nothing.
        let double = vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(10.0, 0.0),
            DVec2::new(10.0, 10.0),
            DVec2::new(0.0, 10.0),
            DVec2::new(0.0, 0.0),
            DVec2::new(10.0, 0.0),
            DVec2::new(10.0, 10.0),
            DVec2::new(0.0, 10.0),
        ];
        let nonzero = normalize_profile(&raw(double.clone(), Vec::new()), FillRule::NonZero).expect("nonzero");
        assert_eq!(nonzero.len(), 1);
        assert!((area(&nonzero[0]) - 100.0).abs() < 1.0e-6);
        let even_odd = normalize_profile(&raw(double, Vec::new()), FillRule::EvenOdd);
        assert!(even_odd.is_err(), "even-odd leaves no positive area");
    }

    #[test]
    fn a_hole_crossing_the_outer_boundary_opens_a_notch_and_a_hole_outside_is_ignored() {
        let profiles = normalize_profile(
            &raw(rect(0.0, 0.0, 100.0, 100.0), vec![rect(40.0, 80.0, 40.0, 40.0), rect(200.0, 200.0, 10.0, 10.0)]),
            FillRule::NonZero,
        )
        .expect("normalize");
        assert_eq!(profiles.len(), 1);
        assert!(profiles[0].holes.is_empty(), "the hole crossing the edge is a notch, the outside one vanishes");
        let expected = 10_000.0 - 40.0 * 20.0;
        assert!((area(&profiles[0]) - expected).abs() < 1.0e-6, "area {}", area(&profiles[0]));
        assert!(profiles[0].outer.len() > 4, "the notch adds corners to the outer ring");
    }

    #[test]
    fn surfaces_and_extrusion_share_exact_rulings_normals_and_uvs() {
        let profile = Profile::rectangle(100.0, 50.0).expect("rectangle");
        let frame = Frame { origin: DVec3::new(5.0, 7.0, 3.0), ..Frame::WORLD };
        let surfaces = crate::extrusion_surfaces(&profile, &frame, 18.0).expect("surfaces");
        assert_eq!(surfaces.sides().len(), 4);
        assert_eq!(surfaces.components().len(), 1);
        let side = surfaces.sides()[0];
        let (bottom, top) = side.ruling(0.25);
        assert!((side.point(0.25, 0.0) - bottom).length() < 1.0e-12);
        assert!((side.point(0.25, 1.0) - top).length() < 1.0e-12);
        assert!((top - bottom).length() - 18.0 < 1.0e-12);
        let normal = side.normal(0.5, 0.5);
        assert!((normal.length() - 1.0).abs() < 1.0e-12);
        let dv = side.point(0.5, 0.5) - side.point(0.5, 0.25);
        assert!(normal.dot(dv).abs() < 1.0e-12, "normal is perpendicular to the ruling");
        assert_eq!(side.uv(0.25, 0.5), DVec2::new(0.25 * 100.0, 0.5 * 18.0));
        assert!((surfaces.top().normal() - frame.z).length() < 1.0e-12);
        assert!((surfaces.bottom().normal() + frame.z).length() < 1.0e-12);
    }

    use geom::DVec3;
}
