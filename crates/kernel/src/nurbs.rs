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

/// A surface point with its first and second partial derivatives at one parameter.
///
/// The derivatives are with respect to the surface's own `u` and `v` parameters, so continuity,
/// tangency and curvature can be measured directly from the evaluated jet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceJet {
    /// The surface point `S(u, v)`.
    pub point: DVec3,
    /// The first partial derivative `∂S/∂u`.
    pub du: DVec3,
    /// The first partial derivative `∂S/∂v`.
    pub dv: DVec3,
    /// The second partial derivative `∂²S/∂u²`.
    pub duu: DVec3,
    /// The mixed partial derivative `∂²S/∂u∂v`.
    pub duv: DVec3,
    /// The second partial derivative `∂²S/∂v²`.
    pub dvv: DVec3,
}

impl SurfaceJet {
    /// The unit normal `∂u × ∂v`, or the zero vector on a degenerate point.
    pub fn normal(&self) -> DVec3 {
        normal_from_derivatives(self.du, self.dv)
    }

    /// The Gaussian and mean curvatures in one pair `(gaussian, mean)`, or `None` when the
    /// surface is degenerate at this point.
    pub fn curvature(&self) -> Option<(f64, f64)> {
        let normal = self.normal();
        if normal == DVec3::ZERO {
            return None;
        }
        let e = self.du.dot(self.du);
        let f = self.du.dot(self.dv);
        let g = self.dv.dot(self.dv);
        let l = normal.dot(self.duu);
        let m = normal.dot(self.duv);
        let n = normal.dot(self.dvv);
        let denominator = e * g - f * f;
        if !denominator.is_finite() || denominator.abs() <= 1.0e-18 {
            return None;
        }
        let gaussian = (l * n - m * m) / denominator;
        let mean = (e * n - 2.0 * f * m + g * l) / (2.0 * denominator);
        (gaussian.is_finite() && mean.is_finite()).then_some((gaussian, mean))
    }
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
        self.jet(u, v).normal()
    }

    /// Evaluates the point and both first partial derivatives at `(u, v)`.
    pub fn evaluate(&self, u: f64, v: f64) -> (DVec3, DVec3, DVec3) {
        let jet = self.jet(u, v);
        (jet.point, jet.du, jet.dv)
    }

    /// Evaluates the point, both first partial derivatives and all three second derivatives.
    ///
    /// The derivatives use the rational quotient rule on the homogeneous sums, so a curved
    /// non-rational loft and a rational circle patch both stay exact.
    pub fn jet(&self, u: f64, v: f64) -> SurfaceJet {
        let zero = SurfaceJet {
            point: DVec3::ZERO,
            du: DVec3::ZERO,
            dv: DVec3::ZERO,
            duu: DVec3::ZERO,
            duv: DVec3::ZERO,
            dvv: DVec3::ZERO,
        };
        let (u_min, u_max) = self.domain_u();
        let (v_min, v_max) = self.domain_v();
        let uc = clamp_parameter(u, u_min, u_max);
        let vc = clamp_parameter(v, v_min, v_max);
        let count_u = self.control.len();
        let count_v = self.control.first().map_or(0, Vec::len);
        if count_u == 0 || count_v == 0 {
            return zero;
        }
        let span_u = find_span(self.degree_u, &self.knots_u, count_u, uc);
        let span_v = find_span(self.degree_v, &self.knots_v, count_v, vc);
        let basis_u = basis_and_derivative(self.degree_u, &self.knots_u, span_u, uc);
        let basis_v = basis_and_derivative(self.degree_v, &self.knots_v, span_v, vc);
        let first_u = span_u.saturating_sub(self.degree_u);
        let first_v = span_v.saturating_sub(self.degree_v);
        let mut homogeneous = DVec3::ZERO;
        let mut weight_sum = 0.0;
        let mut homogeneous_u = DVec3::ZERO;
        let mut weight_u = 0.0;
        let mut homogeneous_v = DVec3::ZERO;
        let mut weight_v = 0.0;
        let mut homogeneous_uu = DVec3::ZERO;
        let mut weight_uu = 0.0;
        let mut homogeneous_uv = DVec3::ZERO;
        let mut weight_uv = 0.0;
        let mut homogeneous_vv = DVec3::ZERO;
        let mut weight_vv = 0.0;
        for i in 0..=self.degree_u {
            let Some(row) = self.control.get(first_u + i) else { continue };
            let Some(weight_row) = self.weights.get(first_u + i) else { continue };
            for j in 0..=self.degree_v {
                let Some(point) = row.get(first_v + j) else { continue };
                let Some(&weight) = weight_row.get(first_v + j) else { continue };
                let bu0 = basis_u.values[i];
                let bu1 = basis_u.first[i];
                let bu2 = basis_u.second[i];
                let bv0 = basis_v.values[j];
                let bv1 = basis_v.first[j];
                let bv2 = basis_v.second[j];
                let base = bu0 * bv0 * weight;
                homogeneous += *point * base;
                weight_sum += base;
                let base_u = bu1 * bv0 * weight;
                homogeneous_u += *point * base_u;
                weight_u += base_u;
                let base_v = bu0 * bv1 * weight;
                homogeneous_v += *point * base_v;
                weight_v += base_v;
                let base_uu = bu2 * bv0 * weight;
                homogeneous_uu += *point * base_uu;
                weight_uu += base_uu;
                let base_uv = bu1 * bv1 * weight;
                homogeneous_uv += *point * base_uv;
                weight_uv += base_uv;
                let base_vv = bu0 * bv2 * weight;
                homogeneous_vv += *point * base_vv;
                weight_vv += base_vv;
            }
        }
        if !weight_sum.is_finite() || weight_sum.abs() <= 1.0e-18 {
            return zero;
        }
        let point = homogeneous / weight_sum;
        let du = (homogeneous_u - point * weight_u) / weight_sum;
        let dv = (homogeneous_v - point * weight_v) / weight_sum;
        let duu = (homogeneous_uu - du * weight_u * 2.0 - point * weight_uu) / weight_sum;
        let duv = (homogeneous_uv - du * weight_v - dv * weight_u - point * weight_uv) / weight_sum;
        let dvv = (homogeneous_vv - dv * weight_v * 2.0 - point * weight_vv) / weight_sum;
        SurfaceJet { point, du, dv, duu, duv, dvv }
    }

    /// Triangulates the surface adaptively with curvature-sized Delaunay refinement and sliver
    /// post-processing.
    ///
    /// This is the curvature-adaptive counterpart of [`NurbsSurface::tessellate`]: a flat patch
    /// needs two triangles, while a curved region gains samples where its chordal deviation or
    /// directional curvature requires them. The boundary of the parameter domain stays exact.
    pub fn tessellate_adaptive(&self, deflection: f64) -> Result<MeshData> {
        let options = crate::AdaptiveMeshOptions::new(deflection)?;
        crate::tessellate_surface_adaptive(self, &options)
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

/// Basis values and first two derivatives at one span.
#[derive(Clone, Copy, Debug, Default)]
struct BasisValues {
    values: [f64; BASIS],
    first: [f64; BASIS],
    second: [f64; BASIS],
}

/// Evaluates the active B-spline basis functions and their first two derivatives at one span.
///
/// The values come from the standard Cox-de Boor triangle; the derivatives use the exact
/// identities `dN_{i,p}/du = p (N_{i,p-1}/Δ_i - N_{i+1,p-1}/Δ_{i+1})` and the same identity once
/// more for the second derivative.
fn basis_and_derivative(degree: usize, knots: &[f64], span: usize, u: f64) -> BasisValues {
    let mut out = BasisValues::default();
    let p = degree.min(MAX_NURBS_DEGREE);
    let values_p = basis_values(p, knots, span, u);
    out.values.copy_from_slice(&values_p);
    if p == 0 {
        return out;
    }
    let values_prev = basis_values(p - 1, knots, span, u);
    let values_prev2 = if p >= 2 { Some(basis_values(p - 2, knots, span, u)) } else { None };
    let first_of = |abs_index: usize, degree: usize, values: &[f64]| -> f64 {
        if degree == 0 {
            return 0.0;
        }
        let previous_degree = degree - 1;
        let lookup = |index: usize| -> f64 {
            // `values` holds the degree-1 basis functions for indices span-(degree-1)..=span.
            let first_index = span.saturating_sub(previous_degree);
            if index < first_index || index > span {
                return 0.0;
            }
            values.get(index - first_index).copied().unwrap_or(0.0)
        };
        let knot = |index: usize| knots.get(index).copied().unwrap_or(0.0);
        let denom_left = knot(abs_index + degree) - knot(abs_index);
        let term_left = if denom_left > 0.0 { lookup(abs_index) / denom_left } else { 0.0 };
        let denom_right = knot(abs_index + degree + 1) - knot(abs_index + 1);
        let term_right = if denom_right > 0.0 { lookup(abs_index + 1) / denom_right } else { 0.0 };
        degree as f64 * (term_left - term_right)
    };
    let first_index = span.saturating_sub(p);
    for local in 0..=p {
        let abs_index = first_index + local;
        out.first[local] = first_of(abs_index, p, &values_prev);
        if let Some(values_lower) = values_prev2 {
            // First derivatives of the degree p-1 functions at abs_index and abs_index+1.
            let lower = |index: usize| -> f64 {
                if p - 1 == 0 {
                    return 0.0;
                }
                // Degree p-2 values for indices span-(p-2)..=span.
                let first_lower = span.saturating_sub(p - 2);
                let lookup = |pos: usize| -> f64 {
                    if pos < first_lower || pos > span {
                        return 0.0;
                    }
                    values_lower.get(pos - first_lower).copied().unwrap_or(0.0)
                };
                let knot = |pos: usize| knots.get(pos).copied().unwrap_or(0.0);
                let q = p - 1;
                let denom_left = knot(index + q) - knot(index);
                let term_left = if denom_left > 0.0 { lookup(index) / denom_left } else { 0.0 };
                let denom_right = knot(index + q + 1) - knot(index + 1);
                let term_right = if denom_right > 0.0 { lookup(index + 1) / denom_right } else { 0.0 };
                q as f64 * (term_left - term_right)
            };
            let knot = |index: usize| knots.get(index).copied().unwrap_or(0.0);
            let denom_left = knot(abs_index + p) - knot(abs_index);
            let term_left = if denom_left > 0.0 { lower(abs_index) / denom_left } else { 0.0 };
            let denom_right = knot(abs_index + p + 1) - knot(abs_index + 1);
            let term_right = if denom_right > 0.0 { lower(abs_index + 1) / denom_right } else { 0.0 };
            out.second[local] = p as f64 * (term_left - term_right);
        }
    }
    out
}

/// Evaluates the at most `degree + 1` nonzero basis functions on one span using the stable
/// Cox-de Boor triangle; result entry `j` belongs to the control index `span - degree + j`.
fn basis_values(degree: usize, knots: &[f64], span: usize, u: f64) -> [f64; BASIS] {
    let mut values = [0.0_f64; BASIS];
    let p = degree.min(MAX_NURBS_DEGREE);
    if p == 0 {
        values[0] = 1.0;
        return values;
    }
    let mut ndu = [[0.0_f64; BASIS]; BASIS];
    let mut left = [0.0_f64; BASIS];
    let mut right = [0.0_f64; BASIS];
    ndu[0][0] = 1.0;
    for j in 1..=p {
        let Some(&left_knot) = knots.get(span + 1 - j.min(span)) else { return values };
        let Some(&right_knot) = knots.get(span + j) else { return values };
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
    values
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
    fn surface_jets_carry_exact_second_derivatives() {
        let bilinear = bilinear_surface();
        let jet = bilinear.jet(0.4, 0.7);
        assert!((jet.point - DVec3::new(4.0, 14.0, 0.0)).length() < 1.0e-9);
        assert!(jet.duu.length() < 1.0e-9 && jet.duv.length() < 1.0e-9 && jet.dvv.length() < 1.0e-9);
        assert!(jet.curvature().is_some_and(|(gaussian, mean)| gaussian.abs() < 1.0e-9 && mean.abs() < 1.0e-9));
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
            control,
            weights,
        )
        .expect("a cubic Bezier patch");
        let cubic = surface.jet(0.0, 0.0);
        // Second derivative of a cubic Bezier at its start is 6*(P2 - 2*P1 + P0).
        let expected = (DVec3::new(2.0, 1.0, 0.0) - DVec3::new(1.0, 0.0, 0.0) * 2.0 + DVec3::new(0.0, 0.0, 0.0)) * 6.0;
        assert!((cubic.duu - expected).length() < 1.0e-9, "duu {:?}", cubic.duu);
        assert!(cubic.duv.length() < 1.0e-9 && cubic.dvv.length() < 1.0e-9);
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
