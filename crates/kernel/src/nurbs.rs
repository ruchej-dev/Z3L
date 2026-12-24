//! Tensor-product NURBS surfaces: evaluation, exact normals and triangulation.
//!
//! A surface is a grid of control points with one positive weight each and a pair of knot
//! vectors, so a rational B-spline patch of any degree up to [`MAX_NURBS_DEGREE`] is represented
//! without third-party types. Evaluation is closed-form (de Boor basis functions), the normal is
//! the cross product of the two rational partial derivatives, and [`NurbsSurface::tessellate`]
//! samples the same evaluation into the shared [`MeshData`] shape.
//!
//! A swept surface built from a linearly sampled guide is the bilinear case: degree one in both
//! directions reproduces every ruling exactly, so the surface and the mesh agree at each station.
//! Rational weights are supported for exact conical and circular patches.

use geom::{DVec3, MeshData};

use crate::{KernelError, MAX_MESH_COORDINATE, Result};

/// Largest degree a surface may use in either direction.
pub const MAX_NURBS_DEGREE: usize = 8;

/// Largest number of divisions one tessellation may ask for in one direction.
pub const MAX_NURBS_DIVISIONS: usize = 1024;

/// Largest number of grid vertices one tessellation may produce.
pub const MAX_NURBS_GRID: usize = 1_048_576;

/// Basis array capacity: one more than the largest degree.
const BASIS: usize = MAX_NURBS_DEGREE + 1;

/// One tensor-product rational B-spline surface.
#[derive(Clone, Debug, PartialEq)]
pub struct NurbsSurface {
    degree_u: usize,
    degree_v: usize,
    knots_u: Vec<f64>,
    knots_v: Vec<f64>,
    control: Vec<Vec<DVec3>>,
    weights: Vec<Vec<f64>>,
}

impl NurbsSurface {
    /// Builds a rational tensor-product B-spline surface.
    ///
    /// `control[u][v]` and `weights[u][v]` are rectangular grids; each knot vector holds
    /// `control_count + degree + 1` non-decreasing finite values with a positive parameter range.
    /// Every weight must be finite and positive and every control point finite inside the
    /// supported coordinate range.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        degree_u: usize,
        degree_v: usize,
        knots_u: Vec<f64>,
        knots_v: Vec<f64>,
        control: Vec<Vec<DVec3>>,
        weights: Vec<Vec<f64>>,
    ) -> Result<Self> {
        if degree_u == 0 || degree_u > MAX_NURBS_DEGREE {
            return Err(KernelError::InvalidInput(format!(
                "a NURBS surface degree must be 1..={MAX_NURBS_DEGREE}, got {degree_u}"
            )));
        }
        if degree_v == 0 || degree_v > MAX_NURBS_DEGREE {
            return Err(KernelError::InvalidInput(format!(
                "a NURBS surface degree must be 1..={MAX_NURBS_DEGREE}, got {degree_v}"
            )));
        }
        let count_u = control.len();
        let count_v = control.first().map_or(0, Vec::len);
        if count_u <= degree_u || count_v <= degree_v {
            return Err(KernelError::InvalidInput(
                "a NURBS surface needs more control points than its degree in each direction".into(),
            ));
        }
        if control.iter().any(|row| row.len() != count_v) {
            return Err(KernelError::InvalidInput("a NURBS surface control grid is not rectangular".into()));
        }
        if weights.len() != count_u || weights.iter().any(|row| row.len() != count_v) {
            return Err(KernelError::InvalidInput(
                "a NURBS surface weight grid does not match its control grid".into(),
            ));
        }
        if knots_u.len() != count_u + degree_u + 1 || knots_v.len() != count_v + degree_v + 1 {
            return Err(KernelError::InvalidInput("a NURBS surface knot vector has the wrong length".into()));
        }
        validate_knots("u", &knots_u, degree_u, count_u)?;
        validate_knots("v", &knots_v, degree_v, count_v)?;
        for row in &control {
            for point in row {
                if !point.is_finite() || point.abs().max_element() > MAX_MESH_COORDINATE {
                    return Err(KernelError::InvalidInput(
                        "a NURBS surface control point is not finite inside the supported range".into(),
                    ));
                }
            }
        }
        for row in &weights {
            for &weight in row {
                if !weight.is_finite() || weight <= 0.0 {
                    return Err(KernelError::InvalidInput("a NURBS surface weight must be positive and finite".into()));
                }
            }
        }
        Ok(Self { degree_u, degree_v, knots_u, knots_v, control, weights })
    }

    /// Degree in the first parameter.
    pub const fn degree_u(&self) -> usize {
        self.degree_u
    }

    /// Degree in the second parameter.
    pub const fn degree_v(&self) -> usize {
        self.degree_v
    }

    /// The first knot vector.
    pub fn knots_u(&self) -> &[f64] {
        &self.knots_u
    }

    /// The second knot vector.
    pub fn knots_v(&self) -> &[f64] {
        &self.knots_v
    }

    /// The control-point grid, indexed `[u][v]`.
    pub fn control_points(&self) -> &[Vec<DVec3>] {
        &self.control
    }

    /// The weight grid, indexed `[u][v]`.
    pub fn weights(&self) -> &[Vec<f64>] {
        &self.weights
    }

    /// The valid parameter range in the first direction.
    pub fn domain_u(&self) -> (f64, f64) {
        let start = self.knots_u.get(self.degree_u).copied().unwrap_or(0.0);
        let end = self.knots_u.get(self.control.len()).copied().unwrap_or(start);
        (start, end)
    }

    /// The valid parameter range in the second direction.
    pub fn domain_v(&self) -> (f64, f64) {
        let start = self.knots_v.get(self.degree_v).copied().unwrap_or(0.0);
        let end = self.knots_v.get(self.control.first().map_or(0, Vec::len)).copied().unwrap_or(start);
        (start, end)
    }

    /// Evaluates the surface point at `(u, v)`; a parameter outside the domain clamps to its edge.
    pub fn point(&self, u: f64, v: f64) -> DVec3 {
        self.evaluate(u, v).0
    }

    /// Evaluates the unit normal at `(u, v)` as the cross product of the rational partial
    /// derivatives; returns the zero vector on a degenerate patch point.
    pub fn normal(&self, u: f64, v: f64) -> DVec3 {
        let (_, du, dv) = self.evaluate(u, v);
        normal_from_derivatives(du, dv)
    }

    /// Evaluates the point and both first partial derivatives at `(u, v)`.
    pub fn evaluate(&self, u: f64, v: f64) -> (DVec3, DVec3, DVec3) {
        let (u_min, u_max) = self.domain_u();
        let (v_min, v_max) = self.domain_v();
        let uc = clamp_parameter(u, u_min, u_max);
        let vc = clamp_parameter(v, v_min, v_max);
        let count_u = self.control.len();
        let count_v = self.control.first().map_or(0, Vec::len);
        if count_u == 0 || count_v == 0 {
            return (DVec3::ZERO, DVec3::ZERO, DVec3::ZERO);
        }
        let span_u = find_span(self.degree_u, &self.knots_u, count_u, uc);
        let span_v = find_span(self.degree_v, &self.knots_v, count_v, vc);
        let (basis_u, deriv_u) = basis_and_derivative(self.degree_u, &self.knots_u, span_u, uc);
        let (basis_v, deriv_v) = basis_and_derivative(self.degree_v, &self.knots_v, span_v, vc);
        let first_u = span_u.saturating_sub(self.degree_u);
        let first_v = span_v.saturating_sub(self.degree_v);
        let mut homogeneous = DVec3::ZERO;
        let mut weight_sum = 0.0;
        let mut homogeneous_u = DVec3::ZERO;
        let mut weight_u = 0.0;
        let mut homogeneous_v = DVec3::ZERO;
        let mut weight_v = 0.0;
        for i in 0..=self.degree_u {
            let Some(row) = self.control.get(first_u + i) else { continue };
            let Some(weight_row) = self.weights.get(first_u + i) else { continue };
            for j in 0..=self.degree_v {
                let Some(point) = row.get(first_v + j) else { continue };
                let Some(&weight) = weight_row.get(first_v + j) else { continue };
                let bu = basis_u[i];
                let bv = basis_v[j];
                let du = deriv_u[i];
                let dv = deriv_v[j];
                let base = bu * bv * weight;
                homogeneous += *point * base;
                weight_sum += base;
                let base_u = du * bv * weight;
                homogeneous_u += *point * base_u;
                weight_u += base_u;
                let base_v = bu * dv * weight;
                homogeneous_v += *point * base_v;
                weight_v += base_v;
            }
        }
        if !weight_sum.is_finite() || weight_sum.abs() <= 1.0e-18 {
            return (DVec3::ZERO, DVec3::ZERO, DVec3::ZERO);
        }
        let point = homogeneous / weight_sum;
        let du = (homogeneous_u - point * weight_u) / weight_sum;
        let dv = (homogeneous_v - point * weight_v) / weight_sum;
        (point, du, dv)
    }

    /// Triangulates the surface over a regular `(u_divisions, v_divisions)` grid.
    ///
    /// The grid covers the whole parameter domain; triangles follow the surface's own orientation
    /// (`∂u × ∂v`). Divisions are bounded so hostile input cannot allocate without limit.
    pub fn tessellate(&self, u_divisions: usize, v_divisions: usize) -> Result<MeshData> {
        if u_divisions == 0 || v_divisions == 0 {
            return Err(KernelError::InvalidInput("a surface tessellation needs at least one division".into()));
        }
        if u_divisions > MAX_NURBS_DIVISIONS || v_divisions > MAX_NURBS_DIVISIONS {
            return Err(KernelError::InvalidInput(format!(
                "a surface tessellation allows at most {MAX_NURBS_DIVISIONS} divisions per direction"
            )));
        }
        let columns = v_divisions.checked_add(1).ok_or_else(|| KernelError::InvalidInput("grid overflow".into()))?;
        let rows = u_divisions.checked_add(1).ok_or_else(|| KernelError::InvalidInput("grid overflow".into()))?;
        let vertices = rows.checked_mul(columns).ok_or_else(|| KernelError::InvalidInput("grid overflow".into()))?;
        if vertices > MAX_NURBS_GRID {
            return Err(KernelError::InvalidInput(format!(
                "a surface tessellation allows at most {MAX_NURBS_GRID} grid vertices, got {vertices}"
            )));
        }
        let (u_min, u_max) = self.domain_u();
        let (v_min, v_max) = self.domain_v();
        let mut positions = Vec::with_capacity(vertices);
        let mut normals = Vec::with_capacity(vertices);
        for row in 0..rows {
            let u = if u_divisions == 0 { u_min } else { u_min + (u_max - u_min) * (row as f64 / u_divisions as f64) };
            for column in 0..columns {
                let v = if v_divisions == 0 {
                    v_min
                } else {
                    v_min + (v_max - v_min) * (column as f64 / v_divisions as f64)
                };
                let (point, du, dv) = self.evaluate(u, v);
                let normal = normal_from_derivatives(du, dv);
                if !point.is_finite() || !normal.is_finite() {
                    return Err(KernelError::Failed("a NURBS surface evaluated to a non-finite point".into()));
                }
                positions.push([point.x as f32, point.y as f32, point.z as f32]);
                normals.push([normal.x as f32, normal.y as f32, normal.z as f32]);
            }
        }
        let mut indices = Vec::with_capacity(u_divisions.saturating_mul(v_divisions).saturating_mul(6));
        for row in 0..u_divisions {
            for column in 0..v_divisions {
                let top_left = row * columns + column;
                let top_right = top_left + 1;
                let bottom_left = top_left + columns;
                let bottom_right = bottom_left + 1;
                let Some([a, b, c, d]) = u32::try_from(top_left)
                    .ok()
                    .zip(u32::try_from(top_right).ok())
                    .zip(u32::try_from(bottom_left).ok())
                    .zip(u32::try_from(bottom_right).ok())
                    .map(|(((a, b), c), d)| [a, b, c, d])
                else {
                    return Err(KernelError::InvalidInput(
                        "a tessellated surface has more vertices than an index can address".into(),
                    ));
                };
                indices.extend([a, c, d, a, d, b]);
            }
        }
        Ok(MeshData { positions, normals, indices })
    }
}

/// Normalizes the cross product of the surface partial derivatives.
fn normal_from_derivatives(du: DVec3, dv: DVec3) -> DVec3 {
    let normal = du.cross(dv);
    let length = normal.length();
    if length.is_finite() && length > 1.0e-12 { normal / length } else { DVec3::ZERO }
}

/// Validates one knot vector: finite, non-decreasing, enough knots and a positive range on the
/// valid domain.
fn validate_knots(name: &str, knots: &[f64], degree: usize, count: usize) -> Result<()> {
    if knots.iter().any(|knot| !knot.is_finite()) {
        return Err(KernelError::InvalidInput(format!("a NURBS surface {name} knot is not finite")));
    }
    if knots.windows(2).any(|pair| pair[1] < pair[0]) {
        return Err(KernelError::InvalidInput(format!("a NURBS surface {name} knot vector decreases")));
    }
    let Some(&start) = knots.get(degree) else {
        return Err(KernelError::InvalidInput(format!("a NURBS surface {name} knot vector is too short")));
    };
    let Some(&end) = knots.get(count) else {
        return Err(KernelError::InvalidInput(format!("a NURBS surface {name} knot vector is too short")));
    };
    if end <= start {
        return Err(KernelError::InvalidInput(format!("a NURBS surface {name} parameter range is empty")));
    }
    Ok(())
}

/// Clamps a parameter to the supplied domain, mapping a non-finite value to the lower edge.
fn clamp_parameter(value: f64, low: f64, high: f64) -> f64 {
    if !value.is_finite() || value <= low {
        low
    } else if value >= high {
        high
    } else {
        value
    }
}

/// Finds the knot span `span` with `degree <= span < count` holding `u`.
fn find_span(degree: usize, knots: &[f64], count: usize, u: f64) -> usize {
    let last = count.saturating_sub(1);
    if degree >= count {
        return 0;
    }
    let upper = knots.get(last + 1).copied().unwrap_or(u);
    if u >= upper {
        return last;
    }
    for span in degree..=last {
        let Some(&right) = knots.get(span + 1) else { break };
        let Some(&left) = knots.get(span) else { break };
        if u < right && left <= u && right > left {
            return span;
        }
    }
    last
}

/// Non-zero B-spline basis functions and their first derivatives at one span (The NURBS Book
/// A2.2/A2.3), in the active order `i = 0..=degree`.
fn basis_and_derivative(degree: usize, knots: &[f64], span: usize, u: f64) -> ([f64; BASIS], [f64; BASIS]) {
    let mut values = [0.0_f64; BASIS];
    let mut derivatives = [0.0_f64; BASIS];
    let p = degree.min(MAX_NURBS_DEGREE);
    let mut ndu = [[0.0_f64; BASIS]; BASIS];
    let mut left = [0.0_f64; BASIS];
    let mut right = [0.0_f64; BASIS];
    ndu[0][0] = 1.0;
    for j in 1..=p {
        let Some(&left_knot) = knots.get(span + 1 - j.min(span)) else { return (values, derivatives) };
        let Some(&right_knot) = knots.get(span + j) else { return (values, derivatives) };
        left[j] = u - left_knot;
        right[j] = right_knot - u;
        let mut saved = 0.0;
        for r in 0..j {
            ndu[j][r] = right[r + 1] + left[j - r];
            let denom = ndu[j][r];
            let temp = if denom != 0.0 { ndu[r][j - 1] / denom } else { 0.0 };
            ndu[r][j] = saved + right[r + 1] * temp;
            saved = left[j - r] * temp;
        }
        ndu[j][j] = saved;
    }
    for j in 0..=p {
        values[j] = ndu[j][p];
    }
    if p == 0 {
        return (values, derivatives);
    }
    // First derivatives: A2.3 with derivative order n = 1.
    for r in 0..=p {
        let mut a0 = [0.0_f64; BASIS];
        a0[0] = 1.0;
        let mut d = 0.0;
        // First term of the derivative: r - 1 (when r >= 1).
        if r >= 1 {
            let denom = ndu[p][r - 1];
            if denom != 0.0 {
                let value = a0[0] / denom;
                d += value * ndu[r - 1][p - 1];
            }
        }
        // Second term of the derivative: r + 1 (when r <= p - 1).
        if r < p {
            let denom = ndu[p][r];
            if denom != 0.0 {
                let value = -a0[0] / denom;
                d += value * ndu[r][p - 1];
            }
        }
        // The factor p! / (p - 1)! = p converts the divided difference to the derivative.
        derivatives[r] = d * p as f64;
    }
    (values, derivatives)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn bilinear_surface() -> NurbsSurface {
        // A 10 x 20 rectangle in the XY plane, linear in both parameters.
        let control = vec![
            vec![DVec3::new(0.0, 0.0, 0.0), DVec3::new(0.0, 20.0, 0.0)],
            vec![DVec3::new(10.0, 0.0, 0.0), DVec3::new(10.0, 20.0, 0.0)],
        ];
        let weights = vec![vec![1.0; 2]; 2];
        NurbsSurface::new(1, 1, vec![0.0, 0.0, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0], control, weights)
            .expect("a bilinear patch")
    }

    #[test]
    fn corners_and_edges_hit_the_control_points() {
        let surface = bilinear_surface();
        assert!((surface.point(0.0, 0.0) - DVec3::new(0.0, 0.0, 0.0)).length() < 1.0e-12);
        assert!((surface.point(1.0, 0.0) - DVec3::new(10.0, 0.0, 0.0)).length() < 1.0e-12);
        assert!((surface.point(0.0, 1.0) - DVec3::new(0.0, 20.0, 0.0)).length() < 1.0e-12);
        assert!((surface.point(1.0, 1.0) - DVec3::new(10.0, 20.0, 0.0)).length() < 1.0e-12);
    }

    #[test]
    fn derivatives_match_the_analytic_bilinear_patch() {
        let surface = bilinear_surface();
        let (point, du, dv) = surface.evaluate(0.4, 0.7);
        assert!((point - DVec3::new(4.0, 14.0, 0.0)).length() < 1.0e-9, "point {point:?}");
        // Both directions are linear over the rectangle.
        assert!((du - DVec3::new(10.0, 0.0, 0.0)).length() < 1.0e-9, "du {du:?}");
        assert!((dv - DVec3::new(0.0, 20.0, 0.0)).length() < 1.0e-9, "dv {dv:?}");
        let normal = surface.normal(0.4, 0.7);
        assert!((normal - DVec3::Z).length() < 1.0e-9, "normal {normal:?}");
        assert!(du.dot(normal).abs() < 1.0e-9 && dv.dot(normal).abs() < 1.0e-9);
    }

    #[test]
    fn a_cubic_bezier_patch_reaches_its_control_corners_and_derivatives() {
        let control = vec![
            vec![DVec3::new(0.0, 0.0, 0.0), DVec3::new(0.0, 2.0, 1.0)],
            vec![DVec3::new(1.0, 0.0, 0.0), DVec3::new(1.0, 2.0, 1.0)],
            vec![DVec3::new(2.0, 1.0, 0.0), DVec3::new(2.0, 3.0, 1.0)],
            vec![DVec3::new(3.0, 0.0, 0.0), DVec3::new(3.0, 2.0, 1.0)],
        ];
        let weights = vec![vec![1.0; 2]; 4];
        let surface = NurbsSurface::new(
            3,
            1,
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
            control.clone(),
            weights,
        )
        .expect("a cubic Bezier patch");
        assert!((surface.point(0.0, 0.0) - control[0][0]).length() < 1.0e-12);
        assert!((surface.point(1.0, 0.0) - control[3][0]).length() < 1.0e-12);
        // The cubic B-spline evaluates to its exact Bezier midpoint.
        let expected = (DVec3::new(0.0, 0.0, 0.0)
            + DVec3::new(1.0, 0.0, 0.0) * 3.0
            + DVec3::new(2.0, 1.0, 0.0) * 3.0
            + DVec3::new(3.0, 0.0, 0.0))
            / 8.0;
        assert!((surface.point(0.5, 0.0) - expected).length() < 1.0e-12);
        let (_, du, _) = surface.evaluate(0.0, 0.0);
        // First derivative at the start of a cubic Bezier is 3*(P1-P0).
        assert!((du - DVec3::new(3.0, 0.0, 0.0)).length() < 1.0e-12, "du {du:?}");
    }

    #[test]
    fn a_rational_quarter_circle_has_unit_radius_and_analytic_normals() {
        // Standard quadratic rational Bezier quarter circle in the XY plane.
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let control = vec![
            vec![DVec3::new(1.0, 0.0, 0.0), DVec3::new(1.0, 0.0, 4.0)],
            vec![DVec3::new(1.0, 1.0, 0.0), DVec3::new(1.0, 1.0, 4.0)],
            vec![DVec3::new(0.0, 1.0, 0.0), DVec3::new(0.0, 1.0, 4.0)],
        ];
        let weights = vec![vec![1.0, 1.0], vec![w, w], vec![1.0, 1.0]];
        let surface =
            NurbsSurface::new(2, 1, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0], control, weights)
                .expect("a quarter cylinder");
        for index in 0..=8 {
            let u = index as f64 / 8.0;
            let point = surface.point(u, 0.5);
            let radius = (point.x * point.x + point.y * point.y).sqrt();
            assert!((radius - 1.0).abs() < 1.0e-9, "u={u}: radius {radius}");
            let normal = surface.normal(u, 0.5);
            // The outward normal is radial, with no z component: a rational circle is exact.
            assert!((normal.z).abs() < 1.0e-9, "normal {normal:?}");
            assert!((normal.x * point.x + normal.y * point.y - 1.0).abs() < 1.0e-9);
        }
    }

    #[test]
    fn tessellation_returns_a_grid_with_surface_normals() {
        let surface = bilinear_surface();
        let mesh = surface.tessellate(4, 3).expect("mesh");
        assert_eq!(mesh.vertex_count(), 5 * 4);
        assert_eq!(mesh.triangle_count(), 4 * 3 * 2);
        assert_eq!(mesh.normals.len(), mesh.vertex_count());
        assert!(mesh.normals.iter().all(|normal| {
            let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
            (length - 1.0).abs() < 1.0e-4
        }));
    }

    #[test]
    fn invalid_surfaces_and_hostile_tessellations_are_refused() {
        let control = vec![vec![DVec3::ZERO, DVec3::Y], vec![DVec3::X, DVec3::new(1.0, 1.0, 0.0)]];
        let weights = vec![vec![1.0; 2]; 2];
        let knots = vec![0.0, 0.0, 1.0, 1.0];
        assert!(NurbsSurface::new(1, 1, knots.clone(), knots.clone(), control.clone(), weights.clone()).is_ok());
        assert!(NurbsSurface::new(0, 1, knots.clone(), knots.clone(), control.clone(), weights.clone()).is_err());
        assert!(NurbsSurface::new(1, 1, vec![0.0, 1.0], knots.clone(), control.clone(), weights.clone()).is_err());
        let mut bad_weights = weights.clone();
        bad_weights[0][0] = 0.0;
        assert!(NurbsSurface::new(1, 1, knots.clone(), knots.clone(), control.clone(), bad_weights).is_err());
        let surface = NurbsSurface::new(1, 1, knots.clone(), knots.clone(), control, weights).expect("surface");
        assert!(surface.tessellate(0, 2).is_err());
        assert!(surface.tessellate(MAX_NURBS_DIVISIONS + 1, 1).is_err());
        // Non-finite parameters clamp instead of panicking.
        assert!(surface.point(f64::NAN, f64::INFINITY).is_finite());
    }
}
