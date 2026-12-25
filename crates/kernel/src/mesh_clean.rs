//! Triangle-mesh post-processing: sliver detection, edge flips and boundary-preserving
//! Laplacian smoothing.
//!
//! The kernel's tessellators and our own surface mesher both produce indexed triangle lists in
//! millimetres. A sliver is a triangle whose quality (normalised shape measure, 1 for an
//! equilateral triangle and 0 for a degenerate one) is below the requested threshold. An interior
//! smooth edge shared by two triangles is flipped to the other diagonal when that removes a sliver
//! without folding the surface or touching a boundary or crease edge. Laplacian smoothing then
//! relaxes only vertices that are not on a boundary or crease, with a displacement cap so the
//! surface cannot drift away from the geometry the caller asked for.
//!
//! The module is pure geometry: it knows no engine, no document and no renderer. Every loop is
//! bounded and every index read is checked, so hostile mesh data becomes a typed error.

use std::collections::{BTreeMap, HashSet};

use geom::DVec3;

use crate::{KernelError, Result};

/// Options for [`clean_triangles`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshCleanOptions {
    /// Maximum chordal deviation the mesh was tessellated at, in millimetres. The smoothing
    /// displacement of one vertex is capped by this value.
    pub deflection: f64,
    /// Cosine of the crease angle: two triangles whose unit normals dot below this value meet at
    /// a feature edge whose vertices are pinned. `0.5` is sixty degrees.
    pub crease_cos: f64,
    /// Triangles with a quality below this value count as slivers. `0.05` is roughly a minimum
    /// angle under three degrees.
    pub sliver_quality: f64,
    /// Number of Laplacian relaxation passes.
    pub smoothing_iterations: usize,
    /// Laplacian step factor in `0..=1`.
    pub smoothing_factor: f64,
    /// Maximum total displacement of one smoothed vertex from its original position, in
    /// millimetres. Zero disables smoothing.
    pub max_displacement: f64,
}

impl Default for MeshCleanOptions {
    fn default() -> Self {
        Self {
            deflection: 0.05,
            crease_cos: 0.5,
            sliver_quality: 0.05,
            smoothing_iterations: 2,
            smoothing_factor: 0.5,
            max_displacement: 0.05,
        }
    }
}

impl MeshCleanOptions {
    /// Builds options from a deflection, using the default quality and smoothing settings.
    pub fn new(deflection: f64) -> Result<Self> {
        let options = Self { deflection, max_displacement: deflection, ..Self::default() };
        options.validate()?;
        Ok(options)
    }

    /// Checks that every option lies in a meaningful finite range.
    pub fn validate(&self) -> Result<()> {
        if !self.deflection.is_finite() || self.deflection <= 0.0 {
            return Err(KernelError::InvalidInput("tessellation deflection must be positive and finite".into()));
        }
        if !self.crease_cos.is_finite() || !(-1.0..=1.0).contains(&self.crease_cos) {
            return Err(KernelError::InvalidInput("a crease cosine must lie in -1..=1".into()));
        }
        if !self.sliver_quality.is_finite() || !(0.0 < self.sliver_quality && self.sliver_quality <= 1.0) {
            return Err(KernelError::InvalidInput("a sliver quality threshold must lie in 0..=1".into()));
        }
        if !self.smoothing_factor.is_finite() || !(0.0..=1.0).contains(&self.smoothing_factor) {
            return Err(KernelError::InvalidInput("a Laplacian factor must lie in 0..=1".into()));
        }
        if !self.max_displacement.is_finite() || self.max_displacement < 0.0 {
            return Err(KernelError::InvalidInput(
                "a smoothing displacement cap must be finite and non-negative".into(),
            ));
        }
        Ok(())
    }
}

/// What [`clean_triangles`] changed, for tests and diagnostics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeshCleanReport {
    /// Sliver triangles before cleaning.
    pub slivers_before: usize,
    /// Sliver triangles after cleaning.
    pub slivers_after: usize,
    /// Number of edge flips applied.
    pub flips: usize,
    /// Number of distinct vertices moved by smoothing.
    pub smoothed_vertices: usize,
    /// Number of triangles removed because they covered no area.
    pub removed_triangles: usize,
}

/// Cleans a triangle mesh in place: removes zero-area triangles, flips sliver diagonals and
/// relaxes interior vertices while pinning boundaries and creases.
///
/// `positions` and `triangles` index the same vertex list. Triangles are expected to be
/// consistently oriented; a flip keeps the orientation of both triangles it replaces. The caller
/// recomputes any normals it stores after a successful call.
pub fn clean_triangles(
    positions: &mut Vec<DVec3>,
    triangles: &mut Vec<[u32; 3]>,
    options: &MeshCleanOptions,
) -> Result<MeshCleanReport> {
    options.validate()?;
    if positions.iter().any(|point| !point.is_finite()) {
        return Err(KernelError::InvalidInput("a mesh vertex is not finite".into()));
    }
    let scale = positions.iter().fold(1.0_f64, |largest, point| largest.max(point.abs().max_element()));
    let area_epsilon = (scale * 1.0e-10).max(1.0e-12);
    let area_epsilon_squared = area_epsilon * area_epsilon;

    // Validate indices and drop triangles that repeat a vertex or cover no area.
    let mut kept: Vec<[u32; 3]> = Vec::with_capacity(triangles.len());
    for triangle in triangles.iter() {
        if triangle.iter().any(|index| *index as usize >= positions.len()) {
            return Err(KernelError::InvalidInput("a triangle index is outside the vertex list".into()));
        }
        if triangle[0] == triangle[1] || triangle[1] == triangle[2] || triangle[2] == triangle[0] {
            continue;
        }
        let Some((a, b, c)) = triangle_points(positions, *triangle) else {
            continue;
        };
        let cross = (b - a).cross(c - a);
        if !cross.is_finite() || cross.length_squared() <= area_epsilon_squared {
            continue;
        }
        kept.push(*triangle);
    }
    let removed_triangles = triangles.len().saturating_sub(kept.len());
    *triangles = kept;

    let mut report = MeshCleanReport { removed_triangles, ..MeshCleanReport::default() };
    report.slivers_before = count_slivers(positions, triangles, options.sliver_quality);

    report.flips = flip_slivers(positions, triangles, options)?;
    smooth_vertices(positions, triangles, options, &mut report)?;

    report.slivers_after = count_slivers(positions, triangles, options.sliver_quality);
    Ok(report)
}

/// The three points of a triangle, or `None` when an index is out of range.
pub(crate) fn triangle_points(positions: &[DVec3], triangle: [u32; 3]) -> Option<(DVec3, DVec3, DVec3)> {
    let a = *positions.get(triangle[0] as usize)?;
    let b = *positions.get(triangle[1] as usize)?;
    let c = *positions.get(triangle[2] as usize)?;
    Some((a, b, c))
}

/// Unit normal and quality of one triangle.
pub(crate) fn triangle_normal_and_quality(a: DVec3, b: DVec3, c: DVec3) -> Option<(DVec3, f64)> {
    let ab = b - a;
    let ac = c - a;
    let cross = ab.cross(ac);
    let cross_length = cross.length();
    if !cross_length.is_finite() || cross_length <= 1.0e-30 {
        return None;
    }
    let sum = ab.length_squared() + (c - b).length_squared() + ac.length_squared();
    if !sum.is_finite() || sum <= 1.0e-30 {
        return None;
    }
    let quality = (2.0 * 3.0_f64.sqrt() * cross_length / sum).clamp(0.0, 1.0);
    Some((cross / cross_length, quality))
}

fn count_slivers(positions: &[DVec3], triangles: &[[u32; 3]], threshold: f64) -> usize {
    triangles
        .iter()
        .filter(|triangle| {
            let Some((a, b, c)) = triangle_points(positions, **triangle) else { return false };
            match triangle_normal_and_quality(a, b, c) {
                Some((_, quality)) => quality < threshold,
                None => true,
            }
        })
        .count()
}

fn edge_key(a: u32, b: u32) -> (u32, u32) {
    if a <= b { (a, b) } else { (b, a) }
}

fn edge_incidence(triangles: &[[u32; 3]]) -> BTreeMap<(u32, u32), Vec<usize>> {
    let mut edges: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
    for (index, triangle) in triangles.iter().enumerate() {
        for corner in 0..3 {
            let a = triangle[corner];
            let b = triangle[(corner + 1) % 3];
            edges.entry(edge_key(a, b)).or_default().push(index);
        }
    }
    edges
}

/// Finds the ordered pair of edge vertices as they appear in a triangle and the opposite vertex.
fn ordered_edge(triangle: [u32; 3], edge: (u32, u32)) -> Option<(u32, u32, u32)> {
    for corner in 0..3 {
        let a = triangle[corner];
        let b = triangle[(corner + 1) % 3];
        if edge_key(a, b) == edge {
            return Some((a, b, triangle[(corner + 2) % 3]));
        }
    }
    None
}

/// Marks vertices on a boundary, non-manifold edge or crease edge as pinned.
fn pinned_vertices(positions: &[DVec3], triangles: &[[u32; 3]], crease_cos: f64) -> Vec<bool> {
    let mut pinned = vec![false; positions.len()];
    let edges = edge_incidence(triangles);
    let mut normals: Vec<Option<DVec3>> = Vec::with_capacity(triangles.len());
    for triangle in triangles {
        normals.push(
            triangle_points(positions, *triangle)
                .and_then(|(a, b, c)| triangle_normal_and_quality(a, b, c).map(|n| n.0)),
        );
    }
    for ((a, b), incident) in edges {
        let feature = if incident.len() == 2 {
            let first = incident.first().and_then(|index| normals.get(*index)).copied().flatten();
            let second = incident.get(1).and_then(|index| normals.get(*index)).copied().flatten();
            match (first, second) {
                (Some(first), Some(second)) => first.dot(second) < crease_cos,
                _ => true,
            }
        } else {
            // A boundary edge has one incident triangle; more than two is non-manifold.
            true
        };
        if feature {
            if let Some(slot) = pinned.get_mut(a as usize) {
                *slot = true;
            }
            if let Some(slot) = pinned.get_mut(b as usize) {
                *slot = true;
            }
        }
    }
    pinned
}

fn flip_slivers(positions: &mut [DVec3], triangles: &mut [[u32; 3]], options: &MeshCleanOptions) -> Result<usize> {
    let mut flips = 0usize;
    let max_passes = 16usize;
    for _ in 0..max_passes {
        let edges = edge_incidence(triangles);
        let mut normals: Vec<Option<DVec3>> = Vec::with_capacity(triangles.len());
        let mut qualities: Vec<f64> = Vec::with_capacity(triangles.len());
        for triangle in triangles.iter() {
            match triangle_points(positions, *triangle).and_then(|(a, b, c)| triangle_normal_and_quality(a, b, c)) {
                Some((normal, quality)) => {
                    normals.push(Some(normal));
                    qualities.push(quality);
                }
                None => {
                    normals.push(None);
                    qualities.push(0.0);
                }
            }
        }
        let mut touched = vec![false; triangles.len()];
        let mut changed = 0usize;
        for ((a, b), incident) in edges {
            let (Some(&first), Some(&second)) = (incident.first(), incident.get(1)) else {
                continue;
            };
            if incident.len() != 2
                || touched.get(first).copied().unwrap_or(true)
                || touched.get(second).copied().unwrap_or(true)
            {
                continue;
            }
            let (Some(first_normal), Some(second_normal)) =
                (normals.get(first).copied().flatten(), normals.get(second).copied().flatten())
            else {
                continue;
            };
            if first_normal.dot(second_normal) < options.crease_cos {
                continue;
            }
            let Some(first_triangle) = triangles.get(first).copied() else { continue };
            let Some(second_triangle) = triangles.get(second).copied() else { continue };
            let Some((a1, b1, c)) = ordered_edge(first_triangle, edge_key(a, b)) else { continue };
            let Some((a2, b2, d)) = ordered_edge(second_triangle, edge_key(a, b)) else { continue };
            if a1 != b2 || b1 != a2 || c == d {
                continue;
            }
            let old_worst =
                qualities.get(first).copied().unwrap_or(0.0).min(qualities.get(second).copied().unwrap_or(0.0));
            if old_worst >= options.sliver_quality {
                continue;
            }
            let Some((p_a, p_b, p_c, p_d)) = points_at(positions, [a1, b1, c, d]) else {
                continue;
            };
            let Some((new_normal_one, quality_one)) = triangle_normal_and_quality(p_a, p_d, p_c) else {
                continue;
            };
            let Some((new_normal_two, quality_two)) = triangle_normal_and_quality(p_b, p_c, p_d) else {
                continue;
            };
            let average_normal = first_normal + second_normal;
            if average_normal.length_squared() <= 1.0e-18 {
                continue;
            }
            if new_normal_one.dot(average_normal) <= 0.0 || new_normal_two.dot(average_normal) <= 0.0 {
                continue;
            }
            let new_worst = quality_one.min(quality_two);
            if new_worst <= old_worst + 1.0e-3 {
                continue;
            }
            // Replace the shared diagonal `a-b` with `c-d`.
            if let Some(slot) = triangles.get_mut(first) {
                *slot = [a1, d, c];
            }
            if let Some(slot) = triangles.get_mut(second) {
                *slot = [b1, c, d];
            }
            if let Some(slot) = touched.get_mut(first) {
                *slot = true;
            }
            if let Some(slot) = touched.get_mut(second) {
                *slot = true;
            }
            flips += 1;
            changed += 1;
        }
        if changed == 0 {
            break;
        }
    }
    Ok(flips)
}

fn points_at(positions: &[DVec3], indices: [u32; 4]) -> Option<(DVec3, DVec3, DVec3, DVec3)> {
    Some((
        *positions.get(indices[0] as usize)?,
        *positions.get(indices[1] as usize)?,
        *positions.get(indices[2] as usize)?,
        *positions.get(indices[3] as usize)?,
    ))
}

fn smooth_vertices(
    positions: &mut Vec<DVec3>,
    triangles: &[[u32; 3]],
    options: &MeshCleanOptions,
    report: &mut MeshCleanReport,
) -> Result<()> {
    if options.smoothing_iterations == 0 || options.smoothing_factor <= 0.0 || options.max_displacement <= 0.0 {
        return Ok(());
    }
    let pinned = pinned_vertices(positions, triangles, options.crease_cos);
    let mut neighbours: Vec<HashSet<u32>> = vec![HashSet::new(); positions.len()];
    for triangle in triangles {
        for corner in 0..3 {
            let a = triangle[corner];
            let b = triangle[(corner + 1) % 3];
            let c = triangle[(corner + 2) % 3];
            if let Some(set) = neighbours.get_mut(a as usize) {
                set.insert(b);
                set.insert(c);
            }
        }
    }
    let original = positions.clone();
    let mut moved = vec![false; positions.len()];
    let area_epsilon = {
        let scale = original.iter().fold(1.0_f64, |largest, point| largest.max(point.abs().max_element()));
        (scale * 1.0e-10).max(1.0e-12)
    };
    for _ in 0..options.smoothing_iterations {
        let old_normals: Vec<Option<DVec3>> = triangles
            .iter()
            .map(|triangle| {
                triangle_points(positions, *triangle)
                    .and_then(|(a, b, c)| triangle_normal_and_quality(a, b, c).map(|n| n.0))
            })
            .collect();
        let mut candidates = positions.clone();
        for (index, point) in positions.iter().enumerate() {
            if pinned.get(index).copied().unwrap_or(true) {
                continue;
            }
            let Some(set) = neighbours.get(index) else { continue };
            if set.len() < 2 {
                continue;
            }
            let mut sum = DVec3::ZERO;
            let mut count = 0usize;
            for neighbour in set {
                if let Some(other) = positions.get(*neighbour as usize) {
                    sum += *other;
                    count += 1;
                }
            }
            if count == 0 {
                continue;
            }
            let average = sum / count as f64;
            let delta = (average - *point) * options.smoothing_factor;
            let mut target = *point + delta;
            if let Some(origin) = original.get(index) {
                let total = target - *origin;
                let length = total.length();
                if length > options.max_displacement {
                    target = *origin + total * (options.max_displacement / length);
                }
            }
            if let Some(slot) = candidates.get_mut(index) {
                *slot = target;
            }
        }
        let mut valid = true;
        for (triangle, old_normal) in triangles.iter().zip(old_normals.iter()) {
            let Some((a, b, c)) = triangle_points(&candidates, *triangle) else {
                valid = false;
                break;
            };
            let cross = (b - a).cross(c - a);
            if !cross.is_finite() || cross.length() <= area_epsilon {
                valid = false;
                break;
            }
            let normal = cross / cross.length();
            match old_normal {
                Some(old) if normal.dot(*old) > 0.0 => {}
                _ => {
                    valid = false;
                    break;
                }
            }
        }
        if !valid {
            break;
        }
        for (index, candidate) in candidates.iter().enumerate() {
            if let Some(current) = positions.get(index)
                && (*candidate - *current).length_squared() > 1.0e-24
                && let Some(flag) = moved.get_mut(index)
            {
                *flag = true;
            }
        }
        positions.clone_from(&candidates);
    }
    report.smoothed_vertices = moved.into_iter().filter(|flag| *flag).count();
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn square_with_sliver() -> (Vec<DVec3>, Vec<[u32; 3]>) {
        // A unit square triangulated with a thin sliver fan: vertices 4 and 5 sit almost on the
        // diagonal from (0,0) to (1,1), producing quality well below the sliver threshold.
        let positions = vec![
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(1.0, 0.0, 0.0),
            DVec3::new(1.0, 1.0, 0.0),
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::new(0.5, 0.5, 0.0),
            DVec3::new(0.5001, 0.5, 0.0),
        ];
        let triangles = vec![[0, 1, 4], [1, 2, 4], [2, 3, 5], [3, 0, 5], [4, 2, 5]];
        (positions, triangles)
    }

    #[test]
    fn options_reject_hostile_values() {
        assert!(MeshCleanOptions::new(0.0).is_err());
        assert!(MeshCleanOptions::new(f64::NAN).is_err());
        let bad = MeshCleanOptions { sliver_quality: 0.0, ..MeshCleanOptions::default() };
        assert!(bad.validate().is_err());
        let bad = MeshCleanOptions { smoothing_factor: 2.0, ..MeshCleanOptions::default() };
        assert!(bad.validate().is_err());
    }

    #[test]
    fn a_flat_surface_keeps_its_boundary_and_corners() {
        let (mut positions, mut triangles) = square_with_sliver();
        let boundary: Vec<u32> = vec![0, 1, 2, 3];
        let original: Vec<DVec3> =
            boundary.iter().filter_map(|index| positions.get(*index as usize).copied()).collect();
        let mut options = MeshCleanOptions::new(1.0).expect("options");
        options.crease_cos = 0.5;
        let report = clean_triangles(&mut positions, &mut triangles, &options).expect("clean");
        assert_eq!(report.removed_triangles, 0);
        for (index, expected) in boundary.iter().zip(original.iter()) {
            let actual = positions.get(*index as usize).expect("corner");
            assert!((*actual - *expected).length() <= 1.0e-12, "boundary vertex moved");
        }
        assert!(report.slivers_after <= report.slivers_before);
    }

    #[test]
    fn a_sliver_quad_flips_to_a_well_shaped_diagonal() {
        // A kite whose short diagonal sits just below the long one: the long diagonal makes one
        // good triangle and one needle-thin sliver, while the short diagonal makes two healthy
        // triangles.
        let mut positions = vec![
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(10.0, 0.0, 0.0),
            DVec3::new(5.0, 10.0, 0.0),
            DVec3::new(5.0, -0.01, 0.0),
        ];
        let mut triangles = vec![[0, 1, 2], [0, 3, 1]];
        let mut options = MeshCleanOptions::new(1.0).expect("options");
        options.smoothing_iterations = 0;
        options.sliver_quality = 0.05;
        let report = clean_triangles(&mut positions, &mut triangles, &options).expect("clean");
        assert!(report.flips >= 1, "the long diagonal should flip: {report:?}");
        assert!(report.slivers_after < report.slivers_before);
        assert_eq!(triangles.len(), 2);
        assert_eq!(report.slivers_after, 0);
    }

    #[test]
    fn smoothing_moves_an_interior_sliver_vertex_but_not_a_boundary() {
        let mut positions = vec![
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(1.0, 0.0, 0.0),
            DVec3::new(1.0, 1.0, 0.0),
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::new(0.5, 0.1, 0.0),
        ];
        let mut triangles = vec![[0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4]];
        let mut options = MeshCleanOptions::new(1.0).expect("options");
        options.smoothing_iterations = 4;
        options.max_displacement = 0.5;
        let report = clean_triangles(&mut positions, &mut triangles, &options).expect("clean");
        assert!(report.smoothed_vertices >= 1);
        for (corner, point) in positions.iter().enumerate().take(4) {
            let expected = match corner {
                0 => DVec3::new(0.0, 0.0, 0.0),
                1 => DVec3::new(1.0, 0.0, 0.0),
                2 => DVec3::new(1.0, 1.0, 0.0),
                _ => DVec3::new(0.0, 1.0, 0.0),
            };
            assert!((*point - expected).length() <= 1.0e-12);
        }
        assert!(positions[4].y > 0.1);
    }
}
