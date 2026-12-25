//! Curvature-adaptive surface tessellation with Delaunay triangulation and mesh post-processing.
//!
//! A parametric surface is tessellated in its parameter domain: boundary samples follow the
//! surface's own curvature, a Bowyer-Watson Delaunay triangulation covers the rectangular domain,
//! and triangles are refined by inserting edge midpoints or centroids wherever the surface deviates
//! from the chord by more than the deflection or an edge is longer than the directional-curvature
//! limit. The limit is anisotropic: normal curvature is measured along the edge's own parameter
//! direction, so a cylindrical patch stays coarse along its axis and dense around its bend.
//!
//! After refinement the shared post-processor flips sliver diagonals, and a tangential Laplacian
//! pass relaxes interior vertices while projecting every moved point back onto the surface, so the
//! shape does not drift. Boundary vertices stay fixed on the domain boundary.

use std::collections::BTreeMap;

use geom::predicates::{incircle, orient2d};
use geom::{DVec2, DVec3, MeshData};

use crate::mesh_clean::{MeshCleanOptions, clean_triangles};
use crate::{KernelError, MAX_MESH_COORDINATE, NurbsSurface, Result, SurfaceJet};

/// Largest number of parameter samples one adaptive surface tessellation may create.
pub const MAX_ADAPTIVE_VERTICES: usize = 16_384;

/// Options for [`tessellate_surface_adaptive`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AdaptiveMeshOptions {
    /// Maximum chordal deviation from the surface, in millimetres.
    pub deflection: f64,
    /// Maximum number of vertices the adaptive tessellation may create.
    pub max_vertices: usize,
    /// Maximum number of refinement passes.
    pub max_passes: usize,
    /// Tangential Laplacian relaxation passes after refinement.
    pub smoothing_iterations: usize,
    /// Laplacian step factor in `0..=1`.
    pub smoothing_factor: f64,
    /// Sliver quality threshold below which an edge flip is attempted.
    pub sliver_quality: f64,
}

impl Default for AdaptiveMeshOptions {
    fn default() -> Self {
        Self {
            deflection: 0.05,
            max_vertices: 4096,
            max_passes: 32,
            smoothing_iterations: 2,
            smoothing_factor: 0.5,
            sliver_quality: 0.05,
        }
    }
}

impl AdaptiveMeshOptions {
    /// Builds options with the given deflection and the default budgets.
    pub fn new(deflection: f64) -> Result<Self> {
        let options = Self { deflection, ..Self::default() };
        options.validate()?;
        Ok(options)
    }

    /// Checks every option is in a meaningful finite range.
    pub fn validate(&self) -> Result<()> {
        if !self.deflection.is_finite() || self.deflection <= 0.0 {
            return Err(KernelError::InvalidInput(
                "adaptive tessellation deflection must be positive and finite".into(),
            ));
        }
        if self.max_vertices < 4 || self.max_vertices > MAX_ADAPTIVE_VERTICES {
            return Err(KernelError::InvalidInput(format!(
                "adaptive tessellation allows 4..={MAX_ADAPTIVE_VERTICES} vertices, got {}",
                self.max_vertices
            )));
        }
        if self.max_passes == 0 {
            return Err(KernelError::InvalidInput("adaptive tessellation needs at least one pass".into()));
        }
        if !self.smoothing_factor.is_finite() || !(0.0..=1.0).contains(&self.smoothing_factor) {
            return Err(KernelError::InvalidInput("a Laplacian factor must lie in 0..=1".into()));
        }
        if !self.sliver_quality.is_finite() || !(0.0 < self.sliver_quality && self.sliver_quality <= 1.0) {
            return Err(KernelError::InvalidInput("a sliver quality threshold must lie in 0..=1".into()));
        }
        Ok(())
    }
}

/// One parameter sample with its evaluated point and unit normal.
#[derive(Clone, Copy, Debug)]
struct Sample {
    parameter: DVec2,
    point: DVec3,
    normal: DVec3,
}

fn evaluate_sample(surface: &NurbsSurface, parameter: DVec2) -> Result<Sample> {
    let jet = surface.jet(parameter.x, parameter.y);
    if !jet.point.is_finite() || !jet.du.is_finite() || !jet.dv.is_finite() {
        return Err(KernelError::Failed("an adaptive surface sample is not finite".into()));
    }
    if jet.point.abs().max_element() > MAX_MESH_COORDINATE {
        return Err(KernelError::Failed("an adaptive surface sample lies outside the supported range".into()));
    }
    let normal = jet.normal();
    if !normal.is_finite() {
        return Err(KernelError::Failed("an adaptive surface normal is not finite".into()));
    }
    Ok(Sample { parameter, point: jet.point, normal })
}

/// Tessellates a NURBS surface adaptively in curvature and repairs sliver triangles.
///
/// The triangulation covers the whole parameter domain. `tessellate_surface_adaptive` is the
/// function behind [`NurbsSurface::tessellate_adaptive`], where the deflection alone selects the
/// default budgets.
pub fn tessellate_surface_adaptive(surface: &NurbsSurface, options: &AdaptiveMeshOptions) -> Result<MeshData> {
    options.validate()?;
    let (u_min, u_max) = surface.domain_u();
    let (v_min, v_max) = surface.domain_v();
    let width = u_max - u_min;
    let height = v_max - v_min;
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return Err(KernelError::InvalidInput("a surface tessellation needs a non-empty parameter domain".into()));
    }
    let domain = Domain { u_min, u_max, v_min, v_max, width, height };
    let tolerance = options.deflection * 0.85;

    // Boundary points first: corners and curvature-refined points along each side, never leaving
    // the parameter domain boundary.
    let mut samples: Vec<Sample> = Vec::new();
    let corners =
        [DVec2::new(u_min, v_min), DVec2::new(u_max, v_min), DVec2::new(u_max, v_max), DVec2::new(u_min, v_max)];
    let first = evaluate_sample(surface, corners[0])?;
    samples.push(first);
    for edge in 0..4 {
        let start = corners[edge];
        let end = corners[(edge + 1) % 4];
        let mut points = Vec::new();
        refine_boundary_segment(surface, start, end, tolerance, 0, options.max_vertices, &mut points)?;
        for parameter in points {
            if samples.len() >= options.max_vertices {
                return Err(KernelError::Failed(format!(
                    "adaptive tessellation needs more than {} boundary vertices",
                    options.max_vertices
                )));
            }
            if samples.iter().any(|sample| Sample::distance_parameter(sample, parameter) <= domain.separation_squared())
            {
                continue;
            }
            samples.push(evaluate_sample(surface, parameter)?);
        }
    }

    // Adaptive Delaunay refinement: insert where the surface leaves its linear triangle or an
    // edge outgrows its directional-curvature limit.
    let mut triangles: Vec<[u32; 3]> = Vec::new();
    let mut converged = false;
    for _ in 0..options.max_passes {
        let parameters: Vec<DVec2> = samples.iter().map(|sample| sample.parameter).collect();
        triangles = delaunay(&parameters)?;
        let mut additions: Vec<DVec2> = Vec::new();
        for triangle in &triangles {
            if let Some(parameter) = refine_candidate(surface, &samples, *triangle, tolerance)? {
                let far_from_samples = samples.iter().all(|sample| {
                    domain.parameter_distance_squared(sample.parameter, parameter) > domain.separation_squared()
                });
                let separated = far_from_samples
                    && additions.iter().all(|candidate| {
                        domain.parameter_distance_squared(*candidate, parameter) > domain.separation_squared()
                    });
                if separated {
                    additions.push(parameter);
                }
            }
        }
        if additions.is_empty() {
            converged = true;
            break;
        }
        if samples.len() + additions.len() > options.max_vertices {
            return Err(KernelError::Failed(format!(
                "adaptive tessellation reached {} vertices before meeting the {} mm deflection",
                options.max_vertices, options.deflection
            )));
        }
        for parameter in additions {
            if samples.iter().any(|sample| {
                domain.parameter_distance_squared(sample.parameter, parameter) <= domain.separation_squared()
            }) {
                continue;
            }
            samples.push(evaluate_sample(surface, parameter)?);
        }
    }
    if !converged {
        return Err(KernelError::Failed(format!(
            "adaptive tessellation did not converge within {} refinement passes",
            options.max_passes
        )));
    }
    if triangles.is_empty() {
        return Err(KernelError::Failed("adaptive tessellation produced no triangles".into()));
    }

    // Sliver flips through the shared post-processor; positions stay on the surface.
    let mut positions: Vec<DVec3> = samples.iter().map(|sample| sample.point).collect();
    let clean_options = MeshCleanOptions {
        deflection: options.deflection,
        crease_cos: 0.5,
        sliver_quality: options.sliver_quality,
        smoothing_iterations: 0,
        smoothing_factor: 0.0,
        max_displacement: 0.0,
    };
    clean_options.validate()?;
    let before_clean = triangles.clone();
    let report = clean_triangles(&mut positions, &mut triangles, &clean_options)?;
    for (sample, position) in samples.iter_mut().zip(positions.iter()) {
        sample.point = *position;
    }
    // A flip replaces one diagonal by the other; on a curved patch that new edge could deviate
    // more than the deflection the refinement guaranteed for the old one. Keep the cleaned
    // triangulation only when it still conforms.
    if max_surface_deviation(surface, &samples, &triangles)? > options.deflection * 1.001 {
        triangles.clone_from(&before_clean);
    }

    // Tangential Laplacian smoothing, projecting back onto the surface after each move.
    let before_smoothing = samples.clone();
    let before_smoothing_deviation = max_surface_deviation(surface, &samples, &triangles)?;
    smoothing_pass(surface, &domain, &mut samples, &triangles, options)?;
    let final_deviation = max_surface_deviation(surface, &samples, &triangles)?;
    if final_deviation > options.deflection * 1.001 {
        // Smoothing moved a vertex in a way that hurt conformity: keep the pre-smoothing points.
        samples.clone_from(&before_smoothing);
        if before_smoothing_deviation > options.deflection * 1.001 {
            return Err(KernelError::Failed(format!(
                "adaptive tessellation deviates by {before_smoothing_deviation} mm, above the {} mm deflection",
                options.deflection
            )));
        }
    }
    if report.flips == 0 {
        // Nothing was flipped; the variable is read to keep the report meaningful in tests.
    }
    build_mesh(&samples, &triangles)
}

impl Sample {
    fn distance_parameter(&self, parameter: DVec2) -> f64 {
        (self.parameter - parameter).length_squared()
    }
}

#[derive(Clone, Copy)]
struct Domain {
    u_min: f64,
    u_max: f64,
    v_min: f64,
    v_max: f64,
    width: f64,
    height: f64,
}

impl Domain {
    fn separation_squared(&self) -> f64 {
        let diagonal = self.width.hypot(self.height);
        let scale = diagonal.max(1.0);
        let epsilon = scale * 1.0e-6;
        epsilon * epsilon
    }

    fn parameter_distance_squared(&self, a: DVec2, b: DVec2) -> f64 {
        let du = (a.x - b.x) / self.width;
        let dv = (a.y - b.y) / self.height;
        du * du + dv * dv
    }

    fn on_boundary(&self, parameter: DVec2) -> bool {
        let epsilon_u = self.width * 1.0e-9;
        let epsilon_v = self.height * 1.0e-9;
        (parameter.x - self.u_min).abs() <= epsilon_u
            || (parameter.x - self.u_max).abs() <= epsilon_u
            || (parameter.y - self.v_min).abs() <= epsilon_v
            || (parameter.y - self.v_max).abs() <= epsilon_v
    }

    fn clamp(&self, parameter: DVec2) -> DVec2 {
        DVec2::new(parameter.x.clamp(self.u_min, self.u_max), parameter.y.clamp(self.v_min, self.v_max))
    }
}

/// Recursively splits a boundary segment until its sagitta and directional curvature are within
/// tolerance. Pushes the sample points after `start` up to and including `end`.
#[allow(clippy::too_many_arguments)]
fn refine_boundary_segment(
    surface: &NurbsSurface,
    start: DVec2,
    end: DVec2,
    tolerance: f64,
    depth: usize,
    budget: usize,
    out: &mut Vec<DVec2>,
) -> Result<()> {
    const MAX_DEPTH: usize = 20;
    if out.len() >= budget {
        return Err(KernelError::Failed(format!("adaptive tessellation needs more than {budget} boundary vertices")));
    }
    if depth >= MAX_DEPTH || !edge_needs_split(surface, start, end, tolerance)? {
        out.push(end);
        return Ok(());
    }
    let mid = (start + end) * 0.5;
    refine_boundary_segment(surface, start, mid, tolerance, depth + 1, budget, out)?;
    refine_boundary_segment(surface, mid, end, tolerance, depth + 1, budget, out)?;
    Ok(())
}

/// Whether an edge's chordal sagitta or its directional-curvature limit requires a split.
fn edge_needs_split(surface: &NurbsSurface, start: DVec2, end: DVec2, tolerance: f64) -> Result<bool> {
    let p0 = surface.point(start.x, start.y);
    let p1 = surface.point(end.x, end.y);
    if !p0.is_finite() || !p1.is_finite() {
        return Err(KernelError::Failed("a surface edge evaluates to a non-finite point".into()));
    }
    let chord = p1 - p0;
    let chord_squared = chord.length_squared();
    if chord_squared <= 1.0e-24 {
        return Ok(false);
    }
    let mid = (start + end) * 0.5;
    let jet = surface.jet(mid.x, mid.y);
    let sagitta = point_segment_distance(jet.point, p0, p1);
    if sagitta > tolerance {
        return Ok(true);
    }
    let direction = DVec2::new(end.x - start.x, end.y - start.y);
    let curvature = normal_curvature(&jet, direction).abs();
    if curvature > 1.0e-14 {
        let limit = (8.0 * tolerance / curvature).sqrt();
        if limit.is_finite() && chord.length() > limit {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The normal curvature of the surface at `jet` along the parameter direction `direction`.
fn normal_curvature(jet: &SurfaceJet, direction: DVec2) -> f64 {
    let normal = jet.normal();
    if normal == DVec3::ZERO {
        return 0.0;
    }
    let e = jet.du.dot(jet.du);
    let f = jet.du.dot(jet.dv);
    let g = jet.dv.dot(jet.dv);
    let l = normal.dot(jet.duu);
    let m = normal.dot(jet.duv);
    let n = normal.dot(jet.dvv);
    let du = direction.x;
    let dv = direction.y;
    let denominator = e * du * du + 2.0 * f * du * dv + g * dv * dv;
    let numerator = l * du * du + 2.0 * m * du * dv + n * dv * dv;
    if !denominator.is_finite() || !numerator.is_finite() || denominator.abs() <= 1.0e-24 {
        0.0
    } else {
        numerator / denominator
    }
}

/// Chooses one insertion point for a triangle whose edge or interior deviation is too large.
fn refine_candidate(
    surface: &NurbsSurface,
    samples: &[Sample],
    triangle: [u32; 3],
    tolerance: f64,
) -> Result<Option<DVec2>> {
    let Some(a) = triangle.first().and_then(|index| samples.get(*index as usize)).copied() else {
        return Ok(None);
    };
    let Some(b) = triangle.get(1).and_then(|index| samples.get(*index as usize)).copied() else {
        return Ok(None);
    };
    let Some(c) = triangle.get(2).and_then(|index| samples.get(*index as usize)).copied() else {
        return Ok(None);
    };
    for (start, end) in [(a.parameter, b.parameter), (b.parameter, c.parameter), (c.parameter, a.parameter)] {
        if edge_needs_split(surface, start, end, tolerance)? {
            return Ok(Some((start + end) * 0.5));
        }
    }
    // Sample the triangle interior at the centroid and at three off-centre barycentric points, so
    // a bump inside a triangle cannot hide between edge midpoints.
    let tests = [(1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0), (0.6, 0.2, 0.2), (0.2, 0.6, 0.2), (0.2, 0.2, 0.6)];
    for (wa, wb, wc) in tests {
        let parameter = a.parameter * wa + b.parameter * wb + c.parameter * wc;
        let actual = evaluate_sample(surface, parameter)?;
        if point_triangle_distance(actual.point, a.point, b.point, c.point) > tolerance {
            return Ok(Some((a.parameter + b.parameter + c.parameter) / 3.0));
        }
    }
    Ok(None)
}

/// A Bowyer-Watson Delaunay triangulation of points in one rectangular parameter domain.
///
/// The domain's convex hull is the rectangle, so every boundary point is on the hull and the hull
/// edges are preserved by the triangulation. Collinear boundary points split a hull edge into two
/// segments; the zero-area triangle that would sit on it is skipped.
fn delaunay(points: &[DVec2]) -> Result<Vec<[u32; 3]>> {
    if points.len() < 3 {
        return Err(KernelError::InvalidInput("a Delaunay triangulation needs at least three points".into()));
    }
    if points.len() > MAX_ADAPTIVE_VERTICES {
        return Err(KernelError::InvalidInput("too many points for a Delaunay triangulation".into()));
    }
    let mut min = DVec2::new(f64::INFINITY, f64::INFINITY);
    let mut max = DVec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
    for point in points {
        if !point.is_finite() {
            return Err(KernelError::InvalidInput("a Delaunay point is not finite".into()));
        }
        min = DVec2::new(min.x.min(point.x), min.y.min(point.y));
        max = DVec2::new(max.x.max(point.x), max.y.max(point.y));
    }
    let centre = (min + max) * 0.5;
    let radius = ((max.x - min.x).powi(2) + (max.y - min.y).powi(2)).sqrt() * 0.5;
    if !radius.is_finite() || radius <= 1.0e-12 {
        return Err(KernelError::InvalidInput("the Delaunay point set covers no area".into()));
    }
    let scale = radius * 30.0;
    let super_points = [
        DVec2::new(centre.x - scale, centre.y - scale),
        DVec2::new(centre.x + scale, centre.y - scale),
        DVec2::new(centre.x, centre.y + scale),
    ];
    let base = u32::try_from(points.len()).map_err(|_| KernelError::InvalidInput("too many Delaunay points".into()))?;
    let mut all = Vec::with_capacity(points.len() + 3);
    all.extend_from_slice(points);
    all.extend_from_slice(&super_points);
    let mut triangles: Vec<[u32; 3]> = vec![[base, base + 1, base + 2]];
    if orient2d(super_points[0], super_points[1], super_points[2]) < 0.0 {
        triangles = vec![[base, base + 2, base + 1]];
    }
    for point_index in 0..points.len() {
        let index =
            u32::try_from(point_index).map_err(|_| KernelError::InvalidInput("too many Delaunay points".into()))?;
        let point =
            *points.get(point_index).ok_or_else(|| KernelError::InvalidInput("missing Delaunay point".into()))?;
        let mut bad: Vec<bool> = Vec::with_capacity(triangles.len());
        let mut any_bad = false;
        for triangle in &triangles {
            let (Some(&a), Some(&b), Some(&c)) = (triangle.first(), triangle.get(1), triangle.get(2)) else {
                bad.push(false);
                continue;
            };
            let (Some(pa), Some(pb), Some(pc)) = (all.get(a as usize), all.get(b as usize), all.get(c as usize)) else {
                bad.push(false);
                continue;
            };
            let inside = if orient2d(*pa, *pb, *pc) >= 0.0 {
                incircle(*pa, *pb, *pc, point) > 0.0
            } else {
                incircle(*pb, *pa, *pc, point) > 0.0
            };
            if inside {
                any_bad = true;
            }
            bad.push(inside);
        }
        if !any_bad {
            // A point on an existing hull edge is still found by an adjacent circumcircle; if no
            // triangle claims it the point is a duplicate or outside the super triangle.
            continue;
        }
        let mut boundary: BTreeMap<(u32, u32), (u32, u32)> = BTreeMap::new();
        for (triangle, is_bad) in triangles.iter().zip(bad.iter()) {
            if !is_bad {
                continue;
            }
            let (a, b, c) = (triangle[0], triangle[1], triangle[2]);
            for (from, to) in [(a, b), (b, c), (c, a)] {
                let key = if from <= to { (from, to) } else { (to, from) };
                if boundary.remove(&key).is_none() {
                    boundary.insert(key, (from, to));
                }
            }
        }
        let mut retained: Vec<[u32; 3]> = Vec::with_capacity(triangles.len() + boundary.len());
        for (triangle, is_bad) in triangles.iter().zip(bad.iter()) {
            if !is_bad {
                retained.push(*triangle);
            }
        }
        for (from, to) in boundary.values() {
            let (Some(pf), Some(pt)) = (all.get(*from as usize), all.get(*to as usize)) else {
                continue;
            };
            let area = orient2d(*pf, *pt, point);
            if area > 0.0 {
                retained.push([*from, *to, index]);
            } else if area < 0.0 {
                retained.push([*to, *from, index]);
            }
        }
        triangles = retained;
    }
    let count =
        u32::try_from(points.len()).map_err(|_| KernelError::InvalidInput("too many Delaunay points".into()))?;
    let mut result: Vec<[u32; 3]> = Vec::with_capacity(triangles.len());
    for triangle in triangles {
        if triangle.iter().any(|index| *index >= count) {
            continue;
        }
        let (Some(&a), Some(&b), Some(&c)) = (triangle.first(), triangle.get(1), triangle.get(2)) else {
            continue;
        };
        let (Some(pa), Some(pb), Some(pc)) = (all.get(a as usize), all.get(b as usize), all.get(c as usize)) else {
            continue;
        };
        if orient2d(*pa, *pb, *pc) > 0.0 {
            result.push([a, b, c]);
        }
    }
    if result.is_empty() {
        return Err(KernelError::Failed("the Delaunay triangulation produced no triangles".into()));
    }
    Ok(result)
}

/// Tangential Laplacian smoothing: every interior vertex moves toward its neighbours' average and
/// is projected back onto the surface. A pass that would invert any triangle is discarded.
fn smoothing_pass(
    surface: &NurbsSurface,
    domain: &Domain,
    samples: &mut [Sample],
    triangles: &[[u32; 3]],
    options: &AdaptiveMeshOptions,
) -> Result<()> {
    if options.smoothing_iterations == 0 || options.smoothing_factor <= 0.0 || triangles.is_empty() {
        return Ok(());
    }
    let mut edges: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for triangle in triangles {
        for corner in 0..3 {
            let a = triangle[corner];
            let b = triangle[(corner + 1) % 3];
            let key = if a <= b { (a, b) } else { (b, a) };
            *edges.entry(key).or_insert(0) += 1;
        }
    }
    let mut pinned = vec![false; samples.len()];
    for ((a, b), count) in edges {
        if count != 2 {
            for index in [a, b] {
                if let Some(slot) = pinned.get_mut(index as usize) {
                    *slot = true;
                }
            }
        }
    }
    for (index, sample) in samples.iter().enumerate() {
        if domain.on_boundary(sample.parameter)
            && let Some(slot) = pinned.get_mut(index)
        {
            *slot = true;
        }
    }
    let mut neighbours: Vec<Vec<u32>> = vec![Vec::new(); samples.len()];
    for triangle in triangles {
        for corner in 0..3 {
            let a = triangle[corner];
            let b = triangle[(corner + 1) % 3];
            let c = triangle[(corner + 2) % 3];
            if let Some(list) = neighbours.get_mut(a as usize) {
                list.extend([b, c]);
            }
        }
    }
    for list in &mut neighbours {
        list.sort_unstable();
        list.dedup();
    }
    for _ in 0..options.smoothing_iterations {
        let old_points: Vec<DVec3> = samples.iter().map(|sample| sample.point).collect();
        let old_normals: Vec<Option<DVec3>> = triangles
            .iter()
            .map(|triangle| {
                let (Some(a), Some(b), Some(c)) = (
                    triangle.first().and_then(|i| old_points.get(*i as usize)),
                    triangle.get(1).and_then(|i| old_points.get(*i as usize)),
                    triangle.get(2).and_then(|i| old_points.get(*i as usize)),
                ) else {
                    return None;
                };
                let cross = (*b - *a).cross(*c - *a);
                let length = cross.length();
                (length.is_finite() && length > 1.0e-18).then(|| cross / length)
            })
            .collect();
        let mut candidates = samples.to_vec();
        for (index, sample) in samples.iter().enumerate() {
            if pinned.get(index).copied().unwrap_or(true) {
                continue;
            }
            let Some(list) = neighbours.get(index) else { continue };
            if list.len() < 3 {
                continue;
            }
            let mut sum = DVec3::ZERO;
            let mut count = 0usize;
            for neighbour in list {
                if let Some(point) = old_points.get(*neighbour as usize) {
                    sum += *point;
                    count += 1;
                }
            }
            if count == 0 {
                continue;
            }
            let average = sum / count as f64;
            let target = sample.point + (average - sample.point) * options.smoothing_factor;
            let projected = project_to_surface(surface, sample.parameter, target, domain);
            let new_point = surface.point(projected.x, projected.y);
            if !new_point.is_finite() {
                continue;
            }
            let normal = surface.normal(projected.x, projected.y);
            if let Some(slot) = candidates.get_mut(index) {
                *slot = Sample { parameter: projected, point: new_point, normal };
            }
        }
        let candidate_points: Vec<DVec3> = candidates.iter().map(|sample| sample.point).collect();
        let mut valid = true;
        for (triangle, old_normal) in triangles.iter().zip(old_normals.iter()) {
            let (Some(a), Some(b), Some(c)) = (
                triangle.first().and_then(|i| candidate_points.get(*i as usize)),
                triangle.get(1).and_then(|i| candidate_points.get(*i as usize)),
                triangle.get(2).and_then(|i| candidate_points.get(*i as usize)),
            ) else {
                valid = false;
                break;
            };
            let cross = (*b - *a).cross(*c - *a);
            let length = cross.length();
            if !length.is_finite() || length <= 1.0e-18 {
                valid = false;
                break;
            }
            let normal = cross / length;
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
        samples.clone_from_slice(&candidates);
    }
    Ok(())
}

/// Gauss-Newton closest-point projection of a target point onto the surface near `initial`.
fn project_to_surface(surface: &NurbsSurface, initial: DVec2, target: DVec3, domain: &Domain) -> DVec2 {
    let mut parameter = initial;
    for _ in 0..8 {
        let jet = surface.jet(parameter.x, parameter.y);
        if !jet.point.is_finite() || !jet.du.is_finite() || !jet.dv.is_finite() {
            break;
        }
        let residual = jet.point - target;
        let g1 = residual.dot(jet.du);
        let g2 = residual.dot(jet.dv);
        let a = jet.du.dot(jet.du);
        let b = jet.du.dot(jet.dv);
        let c = jet.dv.dot(jet.dv);
        let determinant = a * c - b * b;
        if !determinant.is_finite() || determinant.abs() <= 1.0e-18 {
            break;
        }
        let du = (c * g1 - b * g2) / determinant;
        let dv = (a * g2 - b * g1) / determinant;
        if !du.is_finite() || !dv.is_finite() {
            break;
        }
        parameter = domain.clamp(DVec2::new(parameter.x - du, parameter.y - dv));
        if du.abs() <= 1.0e-12 && dv.abs() <= 1.0e-12 {
            break;
        }
    }
    parameter
}

/// Maximum sampled deviation of the final triangulation from the surface.
fn max_surface_deviation(surface: &NurbsSurface, samples: &[Sample], triangles: &[[u32; 3]]) -> Result<f64> {
    let mut worst = 0.0_f64;
    for triangle in triangles {
        let (Some(a), Some(b), Some(c)) = (
            triangle.first().and_then(|index| samples.get(*index as usize)),
            triangle.get(1).and_then(|index| samples.get(*index as usize)),
            triangle.get(2).and_then(|index| samples.get(*index as usize)),
        ) else {
            continue;
        };
        for (wa, wb, wc) in [(0.5, 0.5, 0.0), (0.0, 0.5, 0.5), (0.5, 0.0, 0.5), (1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0)] {
            let parameter = a.parameter * wa + b.parameter * wb + c.parameter * wc;
            let actual = evaluate_sample(surface, parameter)?;
            worst = worst.max(point_triangle_distance(actual.point, a.point, b.point, c.point));
        }
    }
    Ok(worst)
}

/// Distance from a point to a closed segment, in millimetres.
fn point_segment_distance(point: DVec3, start: DVec3, end: DVec3) -> f64 {
    let edge = end - start;
    let length_squared = edge.length_squared();
    if !length_squared.is_finite() || length_squared <= 1.0e-24 {
        return (point - start).length();
    }
    let t = ((point - start).dot(edge) / length_squared).clamp(0.0, 1.0);
    (point - (start + edge * t)).length()
}

/// Distance from a point to a closed triangle, in millimetres.
fn point_triangle_distance(point: DVec3, a: DVec3, b: DVec3, c: DVec3) -> f64 {
    let normal_cross = (b - a).cross(c - a);
    let normal_length = normal_cross.length();
    if !normal_length.is_finite() || normal_length <= 1.0e-18 {
        return point_segment_distance(point, a, b)
            .min(point_segment_distance(point, b, c))
            .min(point_segment_distance(point, c, a));
    }
    let normal = normal_cross / normal_length;
    let signed = (point - a).dot(normal);
    let projected = point - normal * signed;
    let inside = (b - a).cross(projected - a).dot(normal) >= -1.0e-12
        && (c - b).cross(projected - b).dot(normal) >= -1.0e-12
        && (a - c).cross(projected - c).dot(normal) >= -1.0e-12;
    if inside {
        signed.abs()
    } else {
        point_segment_distance(point, a, b)
            .min(point_segment_distance(point, b, c))
            .min(point_segment_distance(point, c, a))
    }
}

fn build_mesh(samples: &[Sample], triangles: &[[u32; 3]]) -> Result<MeshData> {
    let mut positions = Vec::with_capacity(samples.len());
    let mut normals = Vec::with_capacity(samples.len());
    for sample in samples {
        let point = sample.point;
        let normal = sample.normal;
        positions.push([to_f32(point.x)?, to_f32(point.y)?, to_f32(point.z)?]);
        normals.push([to_f32(normal.x)?, to_f32(normal.y)?, to_f32(normal.z)?]);
    }
    let mut indices = Vec::with_capacity(triangles.len() * 3);
    for triangle in triangles {
        indices.extend_from_slice(triangle);
    }
    Ok(MeshData { positions, normals, indices })
}

fn to_f32(value: f64) -> Result<f32> {
    if value.is_finite() && value.abs() <= f32::MAX as f64 {
        Ok(value as f32)
    } else {
        Err(KernelError::Failed(format!("coordinate {value} does not fit a render mesh")))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::NurbsSurface;

    /// A bilinear patch over `width` × `height` in the XY plane.
    fn plane(width: f64, height: f64) -> NurbsSurface {
        let control = vec![
            vec![DVec3::new(0.0, 0.0, 0.0), DVec3::new(0.0, height, 0.0)],
            vec![DVec3::new(width, 0.0, 0.0), DVec3::new(width, height, 0.0)],
        ];
        let weights = vec![vec![1.0, 1.0], vec![1.0, 1.0]];
        NurbsSurface::new(1, 1, vec![0.0, 0.0, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0], control, weights)
            .expect("plane surface")
    }

    /// A tent-like patch: flat on `u in [0, 1]`, a smooth bump in the middle and flat again on
    /// `u in [5, 6]`, linear in `v`.
    fn bumpy() -> NurbsSurface {
        let z = [0.0, 0.0, 0.0, 0.0, 8.0, 0.0, 0.0, 0.0, 0.0];
        // Greville abscissae of the clamped cubic knot vector: the linear x control grid makes
        // `x == u`, so tests can read a vertex's parameter directly from its position.
        let x = [0.0, 1.0 / 3.0, 1.0, 2.0, 3.0, 4.0, 5.0, 17.0 / 3.0, 6.0];
        let control: Vec<Vec<DVec3>> = x
            .iter()
            .zip(z.iter())
            .map(|(x, height)| vec![DVec3::new(*x, 0.0, 0.0), DVec3::new(*x, 10.0, *height)])
            .collect();
        let weights = control.iter().map(|_row| vec![1.0, 1.0]).collect();
        let knots_u = vec![0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 6.0, 6.0, 6.0];
        let knots_v = vec![0.0, 0.0, 1.0, 1.0];
        NurbsSurface::new(3, 1, knots_u, knots_v, control, weights).expect("bump surface")
    }

    #[test]
    fn a_flat_surface_needs_only_two_triangles() {
        let surface = plane(100.0, 50.0);
        let mesh = surface.tessellate_adaptive(0.05).expect("adaptive");
        assert_eq!(mesh.triangle_count(), 2, "a flat rectangle stays two triangles");
        assert_eq!(mesh.vertex_count(), 4);
        let uniform = surface.tessellate(64, 32).expect("uniform");
        assert!(mesh.triangle_count() < uniform.triangle_count() / 1000);
    }

    #[test]
    fn curvature_density_follows_the_surface_curvature() {
        let surface = bumpy();
        let mesh = surface.tessellate_adaptive(0.05).expect("adaptive");
        let lines = mesh.indices.chunks(3).map(|tri| [tri[0], tri[1], tri[2]]).collect::<Vec<_>>();
        let mut flat_triangles = 0usize;
        let mut curved_triangles = 0usize;
        for triangle in &lines {
            // The bumpy surface is linear in v and placed at x = u, so the triangle's mean x is
            // its parameter u.
            let mean_x = triangle
                .iter()
                .map(|vertex| {
                    let position = mesh.positions.get(*vertex as usize).expect("vertex");
                    f64::from(position[0])
                })
                .sum::<f64>()
                / 3.0;
            if mean_x < 0.9 {
                flat_triangles += 1;
            } else if (2.0..=5.0).contains(&mean_x) {
                curved_triangles += 1;
            }
        }
        assert!(flat_triangles <= 8, "flat end should stay coarse, got {flat_triangles} triangles");
        assert!(
            curved_triangles > flat_triangles * 4,
            "curved region should be denser: flat {flat_triangles}, curved {curved_triangles}, total {}",
            lines.len()
        );
        // The mesh conforms to the surface: sample deviation is inside the deflection.
        let parameters: Vec<DVec2> = mesh
            .positions
            .iter()
            .map(|position| {
                let u = f64::from(position[0]);
                let v = f64::from(position[1]) / 10.0;
                DVec2::new(u, v)
            })
            .collect();
        let samples: Vec<Sample> =
            parameters.iter().map(|parameter| evaluate_sample(&surface, *parameter).expect("sample")).collect();
        let deviation = max_surface_deviation(&surface, &samples, &lines).expect("deviation");
        assert!(deviation <= 0.05 * 1.001, "deviation {deviation} exceeds deflection");
    }

    #[test]
    fn the_boundary_of_the_domain_is_preserved() {
        let surface = bumpy();
        let mesh = surface.tessellate_adaptive(0.05).expect("adaptive");
        let (u_min, u_max) = surface.domain_u();
        let (v_min, v_max) = surface.domain_v();
        let mut boundary_vertices = 0usize;
        for position in &mesh.positions {
            let u = f64::from(position[0]);
            let v = f64::from(position[1]) / 10.0 * (v_max - v_min) + v_min;
            if u <= u_min + 1.0e-5 || u >= u_max - 1.0e-5 || v <= v_min + 1.0e-5 || v >= v_max - 1.0e-5 {
                boundary_vertices += 1;
                let expected = surface.point(u, v);
                let actual = DVec3::new(f64::from(position[0]), f64::from(position[1]), f64::from(position[2]));
                assert!((actual - expected).length() < 1.0e-3, "boundary vertex left the surface");
            }
        }
        assert!(boundary_vertices >= 4, "the four corners survive");
    }

    /// Triangle counts and timing for the adaptive tessellation (F7). Run with
    /// `cargo test -p kernel --lib adaptive_tessellation_cost_probe -- --ignored --nocapture`.
    #[test]
    #[ignore = "timing probe; run with `cargo test -p kernel --lib adaptive_tessellation_cost_probe -- --ignored --nocapture`"]
    fn adaptive_tessellation_cost_probe() {
        use std::time::Instant;
        let bumpy = bumpy();
        let flat = plane(100.0, 50.0);
        let uniform = bumpy.tessellate(64, 16).expect("uniform");
        let adaptive = bumpy.tessellate_adaptive(0.05).expect("adaptive");
        let flat_adaptive = flat.tessellate_adaptive(0.05).expect("flat adaptive");
        let started = Instant::now();
        for _ in 0..10 {
            let _ = bumpy.tessellate_adaptive(0.05).expect("adaptive");
        }
        let adaptive_ms = started.elapsed().as_secs_f64() * 100.0;
        let started = Instant::now();
        for _ in 0..10 {
            let _ = bumpy.tessellate(64, 16).expect("uniform");
        }
        let uniform_ms = started.elapsed().as_secs_f64() * 100.0;
        eprintln!(
            "adaptive bumpy triangles={} vertices={} uniform 64x16 triangles={} vertices={} flat adaptive triangles={} adaptive_ms={adaptive_ms:.2} uniform_ms={uniform_ms:.2}",
            adaptive.triangle_count(),
            adaptive.vertex_count(),
            uniform.triangle_count(),
            uniform.vertex_count(),
            flat_adaptive.triangle_count(),
        );
    }

    #[test]
    fn hostile_options_and_budgets_are_refused() {
        assert!(AdaptiveMeshOptions::new(0.0).is_err());
        assert!(AdaptiveMeshOptions::new(f64::NAN).is_err());
        let mut options = AdaptiveMeshOptions::new(0.05).expect("options");
        options.max_vertices = 3;
        assert!(options.validate().is_err());
        options.max_vertices = 4;
        let surface = bumpy();
        let refusal = tessellate_surface_adaptive(&surface, &options).expect_err("budget too small");
        assert!(refusal.to_string().contains("vertices") || refusal.to_string().contains("boundary"), "{refusal}");
    }
}
