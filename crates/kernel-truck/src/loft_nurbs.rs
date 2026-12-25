//! Smooth tensor-product NURBS lofting and Coons patches through section contours.
//!
//! Every section is resampled by uniform arc length and seam-aligned, then interpolated along the
//! section station `v` with either a quadratic (`C1`) or natural cubic (`C2`) clamped B-spline.
//! Closed contours are interpolated by a periodic cubic spline in `u` (wrapped control points keep
//! the seam `C2`), open contours by a clamped spline. The result is one standard [`NurbsSurface`].

use geom::{DVec3, MeshData};
use kernel::{
    CoonsBoundary, DEFAULT_LOFT_SAMPLES, KernelError, LoftContinuity, LoftContour, LoftOptions, LoftSurfaces,
    MAX_LOFT_CONTOURS, MIN_LOFT_CONTOURS, NurbsSurface, Result,
};

use crate::reparam;

/// Smallest section spacing accepted when measuring the loft's v parameterization, in millimetres.
const MIN_SECTION_SPACING: f64 = 1.0e-6;

/// Solves a dense linear system once and applies it to data rows.
struct Lu {
    size: usize,
    factors: Vec<Vec<f64>>,
    permutation: Vec<usize>,
}

impl Lu {
    fn decompose(mut matrix: Vec<Vec<f64>>) -> Result<Self> {
        let size = matrix.len();
        if size == 0 || matrix.iter().any(|row| row.len() != size) {
            return Err(KernelError::InvalidInput("an interpolation matrix is not square".into()));
        }
        let mut permutation: Vec<usize> = (0..size).collect();
        for pivot_column in 0..size {
            let mut pivot_row = pivot_column;
            let mut best = 0.0;
            for row in pivot_column..size {
                let value = matrix.get(row).and_then(|line| line.get(pivot_column)).copied().unwrap_or(0.0).abs();
                if value > best {
                    best = value;
                    pivot_row = row;
                }
            }
            if !best.is_finite() || best <= 1.0e-14 {
                return Err(KernelError::InvalidInput(
                    "the loft interpolation system is singular; sections may be degenerate".into(),
                ));
            }
            if pivot_row != pivot_column {
                matrix.swap(pivot_column, pivot_row);
                permutation.swap(pivot_column, pivot_row);
            }
            let pivot = matrix.get(pivot_column).and_then(|line| line.get(pivot_column)).copied().unwrap_or(0.0);
            let pivot_line = matrix.get(pivot_column).cloned().unwrap_or_default();
            for row in (pivot_column + 1)..size {
                let factor = matrix.get(row).and_then(|line| line.get(pivot_column)).copied().unwrap_or(0.0) / pivot;
                if let Some(line) = matrix.get_mut(row)
                    && let Some(slot) = line.get_mut(pivot_column)
                {
                    *slot = factor;
                }
                if factor == 0.0 {
                    continue;
                }
                if let Some(line) = matrix.get_mut(row) {
                    for (slot, pivot_value) in
                        line.iter_mut().skip(pivot_column + 1).zip(pivot_line.iter().skip(pivot_column + 1))
                    {
                        *slot -= factor * *pivot_value;
                    }
                }
            }
        }
        Ok(Self { size, factors: matrix, permutation })
    }

    fn solve(&self, rhs: &[Vec<f64>]) -> Result<Vec<Vec<f64>>> {
        let size = self.size;
        if rhs.len() != size {
            return Err(KernelError::InvalidInput("an interpolation right-hand side does not match its system".into()));
        }
        let columns = rhs.first().map_or(0, Vec::len);
        if rhs.iter().any(|row| row.len() != columns) {
            return Err(KernelError::InvalidInput("an interpolation right-hand side is ragged".into()));
        }
        let mut values = vec![vec![0.0_f64; columns]; size];
        for row in 0..size {
            let source = self.permutation.get(row).copied().unwrap_or(row);
            let source_row = rhs.get(source).map(Vec::as_slice).unwrap_or(&[]);
            let mut solved: Vec<f64> =
                (0..columns).map(|column| source_row.get(column).copied().unwrap_or(0.0)).collect();
            for previous in 0..row {
                let factor = self.factors.get(row).and_then(|line| line.get(previous)).copied().unwrap_or(0.0);
                if factor == 0.0 {
                    continue;
                }
                let previous_row = values.get(previous).cloned().unwrap_or_default();
                for (slot, value) in solved.iter_mut().zip(previous_row.iter()) {
                    *slot -= factor * *value;
                }
            }
            if let Some(slot) = values.get_mut(row) {
                *slot = solved;
            }
        }
        for row in (0..size).rev() {
            let mut solved = values.get(row).cloned().unwrap_or_default();
            for later in (row + 1)..size {
                let factor = self.factors.get(row).and_then(|line| line.get(later)).copied().unwrap_or(0.0);
                if factor == 0.0 {
                    continue;
                }
                let solved_later = values.get(later).cloned().unwrap_or_default();
                for (slot, value) in solved.iter_mut().zip(solved_later.iter()) {
                    *slot -= factor * *value;
                }
            }
            let diagonal = self.factors.get(row).and_then(|line| line.get(row)).copied().unwrap_or(0.0);
            if !diagonal.is_finite() || diagonal.abs() <= 1.0e-18 {
                return Err(KernelError::InvalidInput("an interpolation matrix is singular".into()));
            }
            for value in &mut solved {
                *value /= diagonal;
            }
            if let Some(slot) = values.get_mut(row) {
                *slot = solved;
            }
        }
        Ok(values)
    }
}

/// One directional B-spline interpolation operator.
struct Interpolator {
    degree: usize,
    knots: Vec<f64>,
    data_count: usize,
    control_count: usize,
    lu: Lu,
}

impl Interpolator {
    fn open(params: &[f64], continuity: LoftContinuity) -> Result<Self> {
        let data_count = params.len();
        if data_count < 2 {
            return Err(KernelError::InvalidInput("a loft needs at least two section stations".into()));
        }
        for (index, pair) in params.windows(2).enumerate() {
            if !pair[0].is_finite() || !pair[1].is_finite() || pair[1] <= pair[0] {
                return Err(KernelError::InvalidInput(format!(
                    "loft station parameters must increase strictly at section {index}"
                )));
            }
        }
        let first = params.first().copied().unwrap_or(0.0);
        let last = params.last().copied().unwrap_or(1.0);
        match continuity {
            LoftContinuity::C1 if data_count == 2 => {
                let knots = vec![first, first, last, last];
                let matrix =
                    vec![basis_row(1, &knots, data_count, first, 0), basis_row(1, &knots, data_count, last, 0)];
                Ok(Self { degree: 1, knots, data_count, control_count: data_count, lu: Lu::decompose(matrix)? })
            }
            LoftContinuity::C1 => {
                let degree = 2;
                let mut knots = vec![first; 3];
                for index in 0..data_count.saturating_sub(3) {
                    let left = params.get(index + 1).copied().unwrap_or(first);
                    let right = params.get(index + 2).copied().unwrap_or(last);
                    knots.push((left + right) * 0.5);
                }
                knots.extend(std::iter::repeat_n(last, 3));
                let control_count = data_count;
                let mut matrix = Vec::with_capacity(control_count);
                for &parameter in params {
                    matrix.push(basis_row(degree, &knots, control_count, parameter, 0));
                }
                Ok(Self { degree, knots, data_count, control_count, lu: Lu::decompose(matrix)? })
            }
            LoftContinuity::C2 => {
                let degree = 3;
                let control_count = data_count + 2;
                let mut knots = vec![first; 4];
                if data_count > 2
                    && let Some(interior) = params.get(1..data_count - 1)
                {
                    knots.extend_from_slice(interior);
                }
                knots.extend(std::iter::repeat_n(last, 4));
                let mut matrix = Vec::with_capacity(control_count);
                for &parameter in params {
                    matrix.push(basis_row(degree, &knots, control_count, parameter, 0));
                }
                // Natural end conditions: zero second derivative at both ends.
                matrix.push(basis_row(degree, &knots, control_count, first, 2));
                matrix.push(basis_row(degree, &knots, control_count, last, 2));
                Ok(Self { degree, knots, data_count, control_count, lu: Lu::decompose(matrix)? })
            }
        }
    }

    fn periodic_cubic(count: usize) -> Result<Self> {
        if count < 4 {
            return Err(KernelError::InvalidInput("a periodic cubic loft section needs at least four samples".into()));
        }
        let degree = 3;
        let extended_controls = count + 3;
        let knots: Vec<f64> = (0..=(count + 6)).map(|value| value as f64).collect();
        let mut matrix = Vec::with_capacity(count);
        for sample in 0..count {
            let parameter = 3.0 + sample as f64;
            let full = basis_row(degree, &knots, extended_controls, parameter, 0);
            let mut folded = vec![0.0_f64; count];
            for (index, value) in full.iter().enumerate() {
                let mapped = if index < count { index } else { (index - count) % count };
                if let Some(slot) = folded.get_mut(mapped) {
                    *slot += *value;
                }
            }
            matrix.push(folded);
        }
        Ok(Self { degree, knots, data_count: count, control_count: count, lu: Lu::decompose(matrix)? })
    }

    /// Applies the interpolation operator to rows of data (`data_count` rows, equal length).
    fn solve(&self, data_rows: &[Vec<f64>]) -> Result<Vec<Vec<f64>>> {
        if data_rows.len() != self.data_count {
            return Err(KernelError::InvalidInput("interpolation data rows do not match the section count".into()));
        }
        let columns = data_rows.first().map_or(0, Vec::len);
        if data_rows.iter().any(|row| row.len() != columns) {
            return Err(KernelError::InvalidInput("interpolation data rows are ragged".into()));
        }
        let mut rhs = vec![vec![0.0_f64; columns]; self.control_count];
        for (index, row) in data_rows.iter().enumerate() {
            if let Some(slot) = rhs.get_mut(index) {
                *slot = row.clone();
            }
        }
        self.lu.solve(&rhs)
    }
}

/// Finds the knot span containing `u` for a standard B-spline curve.
fn find_span(degree: usize, knots: &[f64], control_count: usize, u: f64) -> usize {
    if control_count == 0 || degree >= control_count {
        return 0;
    }
    let last = control_count - 1;
    let upper = knots.get(last + 1).copied().unwrap_or(u);
    if u >= upper {
        return last;
    }
    for span in degree..=last {
        let Some(&left) = knots.get(span) else { break };
        let Some(&right) = knots.get(span + 1) else { break };
        if u < right && left <= u && right > left {
            return span;
        }
    }
    last
}

/// Cox-de Boor values of the active basis functions at `span`; entry `j` belongs to the control
/// index `span - degree + j`.
fn values_at_span(degree: usize, knots: &[f64], span: usize, u: f64) -> Vec<f64> {
    if degree == 0 {
        return vec![1.0];
    }
    let p = degree;
    let mut ndu = vec![vec![0.0_f64; p + 1]; p + 1];
    let mut left = vec![0.0_f64; p + 1];
    let mut right = vec![0.0_f64; p + 1];
    if let Some(entry) = ndu.get_mut(0).and_then(|row| row.get_mut(0)) {
        *entry = 1.0;
    }
    for j in 1..=p {
        let left_knot = knots.get(span + 1 - j).copied().unwrap_or(0.0);
        let right_knot = knots.get(span + j).copied().unwrap_or(0.0);
        if let Some(slot) = left.get_mut(j) {
            *slot = u - left_knot;
        }
        if let Some(slot) = right.get_mut(j) {
            *slot = right_knot - u;
        }
        let mut saved = 0.0;
        for r in 0..j {
            let right_next = right.get(r + 1).copied().unwrap_or(0.0);
            let left_back = left.get(j - r).copied().unwrap_or(0.0);
            let denominator = right_next + left_back;
            if let Some(slot) = ndu.get_mut(j).and_then(|row| row.get_mut(r)) {
                *slot = denominator;
            }
            let previous = ndu.get(r).and_then(|row| row.get(j - 1)).copied().unwrap_or(0.0);
            let temp = if denominator != 0.0 { previous / denominator } else { 0.0 };
            if let Some(slot) = ndu.get_mut(r).and_then(|row| row.get_mut(j)) {
                *slot = saved + right_next * temp;
            }
            saved = left_back * temp;
        }
        if let Some(slot) = ndu.get_mut(j).and_then(|row| row.get_mut(j)) {
            *slot = saved;
        }
    }
    let mut values = vec![0.0_f64; p + 1];
    for (j, value) in values.iter_mut().enumerate() {
        *value = ndu.get(j).and_then(|row| row.get(p)).copied().unwrap_or(0.0);
    }
    values
}

fn active_value(values: &[f64], degree: usize, span: usize, absolute_index: usize) -> f64 {
    let first = span.saturating_sub(degree);
    if absolute_index < first || absolute_index > span {
        return 0.0;
    }
    values.get(absolute_index - first).copied().unwrap_or(0.0)
}

fn first_derivative_of_basis(
    degree: usize,
    knots: &[f64],
    span: usize,
    values_previous: &[f64],
    absolute_index: usize,
) -> f64 {
    if degree == 0 {
        return 0.0;
    }
    let knot = |index: usize| knots.get(index).copied().unwrap_or(0.0);
    let denom_left = knot(absolute_index + degree) - knot(absolute_index);
    let term_left = if denom_left > 0.0 {
        active_value(values_previous, degree - 1, span, absolute_index) / denom_left
    } else {
        0.0
    };
    let denom_right = knot(absolute_index + degree + 1) - knot(absolute_index + 1);
    let term_right = if denom_right > 0.0 {
        active_value(values_previous, degree - 1, span, absolute_index + 1) / denom_right
    } else {
        0.0
    };
    degree as f64 * (term_left - term_right)
}

/// Basis values and derivatives of order `order` (0, 1 or 2) for active functions at `span`.
fn basis_orders(degree: usize, knots: &[f64], span: usize, u: f64, order: usize) -> Vec<f64> {
    let values = values_at_span(degree, knots, span, u);
    if order == 0 {
        return values;
    }
    if degree == 0 {
        return vec![0.0];
    }
    let values_previous = values_at_span(degree - 1, knots, span, u);
    let values_lower = if degree >= 2 { Some(values_at_span(degree - 2, knots, span, u)) } else { None };
    let first_index = span.saturating_sub(degree);
    let mut out = vec![0.0_f64; degree + 1];
    for (local, slot) in out.iter_mut().enumerate() {
        let absolute_index = first_index + local;
        if order == 1 {
            *slot = first_derivative_of_basis(degree, knots, span, &values_previous, absolute_index);
        } else {
            let first_of_previous = |index: usize| -> f64 {
                if let Some(lower) = &values_lower {
                    first_derivative_of_basis(degree - 1, knots, span, lower, index)
                } else {
                    0.0
                }
            };
            let knot = |index: usize| knots.get(index).copied().unwrap_or(0.0);
            let denom_left = knot(absolute_index + degree) - knot(absolute_index);
            let term_left = if denom_left > 0.0 { first_of_previous(absolute_index) / denom_left } else { 0.0 };
            let denom_right = knot(absolute_index + degree + 1) - knot(absolute_index + 1);
            let term_right = if denom_right > 0.0 { first_of_previous(absolute_index + 1) / denom_right } else { 0.0 };
            *slot = degree as f64 * (term_left - term_right);
        }
    }
    out
}

fn basis_row(degree: usize, knots: &[f64], control_count: usize, u: f64, order: usize) -> Vec<f64> {
    let span = find_span(degree, knots, control_count, u);
    let active = basis_orders(degree, knots, span, u, order);
    let first_index = span.saturating_sub(degree);
    let mut row = vec![0.0_f64; control_count];
    for (local, value) in active.into_iter().enumerate() {
        if let Some(slot) = row.get_mut(first_index + local) {
            *slot = value;
        }
    }
    row
}

/// Builds one tensor-product surface from a grid indexed `[u_sample][v_sample]`.
fn surface_through_grid(
    grid: &[Vec<DVec3>],
    u_interpolator: &Interpolator,
    u_closed: bool,
    v_interpolator: &Interpolator,
) -> Result<NurbsSurface> {
    let u_samples = grid.len();
    let v_samples = grid.first().map_or(0, Vec::len);
    if u_samples != u_interpolator.data_count || v_samples != v_interpolator.data_count {
        return Err(KernelError::InvalidInput("a loft grid does not match its interpolation".into()));
    }
    if grid.iter().any(|row| row.len() != v_samples) {
        return Err(KernelError::InvalidInput("a loft grid is ragged".into()));
    }
    // Interpolate along u: one column triple per v sample.
    let mut u_data = Vec::with_capacity(u_samples);
    for row in grid {
        let mut packed = Vec::with_capacity(v_samples * 3);
        for point in row {
            packed.extend_from_slice(&[point.x, point.y, point.z]);
        }
        u_data.push(packed);
    }
    let u_solved = u_interpolator.solve(&u_data)?;
    let u_control_count = u_solved.len();
    let mut u_controls = vec![vec![DVec3::ZERO; v_samples]; u_control_count];
    for (k, row) in u_solved.iter().enumerate() {
        for j in 0..v_samples {
            let x = row.get(j * 3).copied().unwrap_or(0.0);
            let y = row.get(j * 3 + 1).copied().unwrap_or(0.0);
            let z = row.get(j * 3 + 2).copied().unwrap_or(0.0);
            if let Some(slot) = u_controls.get_mut(k).and_then(|line| line.get_mut(j)) {
                *slot = DVec3::new(x, y, z);
            }
        }
    }
    // Interpolate along v: one column triple per u control row.
    let mut v_data = Vec::with_capacity(v_samples);
    for j in 0..v_samples {
        let mut packed = Vec::with_capacity(u_control_count * 3);
        for k in 0..u_control_count {
            let point = u_controls.get(k).and_then(|row| row.get(j)).copied().unwrap_or(DVec3::ZERO);
            packed.extend_from_slice(&[point.x, point.y, point.z]);
        }
        v_data.push(packed);
    }
    let v_solved = v_interpolator.solve(&v_data)?;
    let v_control_count = v_solved.len();
    let mut controls = vec![vec![DVec3::ZERO; v_control_count]; u_control_count];
    for (l, row) in v_solved.iter().enumerate() {
        for k in 0..u_control_count {
            let x = row.get(k * 3).copied().unwrap_or(0.0);
            let y = row.get(k * 3 + 1).copied().unwrap_or(0.0);
            let z = row.get(k * 3 + 2).copied().unwrap_or(0.0);
            if let Some(slot) = controls.get_mut(k).and_then(|line| line.get_mut(l)) {
                *slot = DVec3::new(x, y, z);
            }
        }
    }
    let (control, knots_u, degree_u) = if u_closed {
        if u_control_count < 3 {
            return Err(KernelError::InvalidInput("a closed loft section needs at least three controls".into()));
        }
        let mut extended = controls.clone();
        for repeat in 0..3 {
            if let Some(row) = controls.get(repeat).cloned() {
                extended.push(row);
            }
        }
        (extended, u_interpolator.knots.clone(), u_interpolator.degree)
    } else {
        (controls, u_interpolator.knots.clone(), u_interpolator.degree)
    };
    let weights = control.iter().map(|row| vec![1.0_f64; row.len()]).collect();
    NurbsSurface::new(degree_u, v_interpolator.degree, knots_u, v_interpolator.knots.clone(), control, weights)
}

/// Builds the smooth loft surface and end caps through ordered sections.
pub(crate) fn loft_surfaces(sections: &[LoftContour], options: &LoftOptions) -> Result<LoftSurfaces> {
    if sections.len() < MIN_LOFT_CONTOURS {
        return Err(KernelError::InvalidInput(format!("a loft surface needs at least {MIN_LOFT_CONTOURS} sections")));
    }
    if sections.len() > MAX_LOFT_CONTOURS {
        return Err(KernelError::InvalidInput(format!("a loft surface holds at most {MAX_LOFT_CONTOURS} sections")));
    }
    let _ = LoftOptions::new(options.samples, options.continuity)?;
    let closed = sections.first().is_some_and(LoftContour::is_closed);
    if sections.iter().any(|section| section.is_closed() != closed) {
        return Err(KernelError::InvalidInput("a loft surface cannot mix open and closed section contours".into()));
    }
    let mut resolved: Vec<Vec<DVec3>> = Vec::with_capacity(sections.len());
    for section in sections {
        let samples = reparam::resample_contour(section, options.samples)?;
        let mut aligned = samples;
        if let Some(previous) = resolved.last() {
            reparam::align_contour(previous, &mut aligned, closed)?;
        }
        resolved.push(aligned);
    }
    let section_count = resolved.len();
    let sample_count = resolved.first().map_or(0, Vec::len);
    // Grid indexed [u_sample][v_section].
    let mut grid = vec![vec![DVec3::ZERO; section_count]; sample_count];
    for (section_index, ring) in resolved.iter().enumerate() {
        for (sample_index, point) in ring.iter().enumerate() {
            if let Some(slot) = grid.get_mut(sample_index).and_then(|row| row.get_mut(section_index)) {
                *slot = *point;
            }
        }
    }
    let mut spacing = Vec::with_capacity(section_count.saturating_sub(1));
    for index in 1..section_count {
        let previous = resolved.get(index - 1);
        let current = resolved.get(index);
        let mut sum = 0.0;
        for sample in 0..sample_count {
            let a = previous.and_then(|ring| ring.get(sample)).copied().unwrap_or(DVec3::ZERO);
            let b = current.and_then(|ring| ring.get(sample)).copied().unwrap_or(DVec3::ZERO);
            sum += (b - a).length_squared();
        }
        let distance = (sum / sample_count.max(1) as f64).sqrt();
        if !distance.is_finite() || distance <= MIN_SECTION_SPACING {
            return Err(KernelError::InvalidInput(format!("loft sections {} and {index} coincide", index - 1)));
        }
        spacing.push(distance);
    }
    let total: f64 = spacing.iter().sum();
    if !total.is_finite() || total <= MIN_SECTION_SPACING {
        return Err(KernelError::InvalidInput("the loft sections have no separation".into()));
    }
    let mut v_params = Vec::with_capacity(section_count);
    let mut cumulative = 0.0;
    v_params.push(0.0);
    for distance in &spacing {
        cumulative += *distance;
        v_params.push(cumulative / total);
    }
    let u_interpolator = if closed {
        Interpolator::periodic_cubic(sample_count)?
    } else {
        let denominator = (sample_count - 1).max(1) as f64;
        let params: Vec<f64> = (0..sample_count).map(|index| index as f64 / denominator).collect();
        Interpolator::open(&params, options.continuity)?
    };
    let v_interpolator = Interpolator::open(&v_params, options.continuity)?;
    let surface = surface_through_grid(&grid, &u_interpolator, closed, &v_interpolator)?;
    let caps = if closed {
        let start = cap_mesh(&resolved, 0, true, &surface)?;
        let end_index = section_count.saturating_sub(1);
        let end = cap_mesh(&resolved, end_index, false, &surface)?;
        vec![start, end]
    } else {
        Vec::new()
    };
    Ok(LoftSurfaces::new(resolved, surface, closed, options.continuity, caps))
}

fn newell_normal(points: &[DVec3]) -> Option<DVec3> {
    let count = points.len();
    if count < 3 {
        return None;
    }
    let mut normal = DVec3::ZERO;
    for (index, current) in points.iter().enumerate() {
        let next = points.get((index + 1) % count)?;
        normal.x += (current.y - next.y) * (current.z + next.z);
        normal.y += (current.z - next.z) * (current.x + next.x);
        normal.z += (current.x - next.x) * (current.y + next.y);
    }
    let length = normal.length();
    (length.is_finite() && length > 1.0e-12).then(|| normal / length)
}

fn cap_mesh(sections: &[Vec<DVec3>], index: usize, start: bool, surface: &NurbsSurface) -> Result<MeshData> {
    let ring = sections
        .get(index)
        .ok_or_else(|| KernelError::InvalidInput("a loft cap is missing its section ring".into()))?;
    if ring.len() < 3 {
        return Err(KernelError::InvalidInput("a loft cap ring needs at least three points".into()));
    }
    let ring_normal =
        newell_normal(ring).ok_or_else(|| KernelError::InvalidInput("a loft cap ring covers no area".into()))?;
    let (u_min, _) = surface.domain_u();
    let (v_min, v_max) = surface.domain_v();
    let v_parameter = if start { v_min } else { v_max };
    let jet = surface.jet(u_min, v_parameter);
    let v_direction = if jet.dv.length_squared() > 1.0e-18 { jet.dv } else { jet.duv };
    if v_direction.length_squared() <= 1.0e-18 {
        return Err(KernelError::InvalidInput("the loft surface is degenerate at a cap".into()));
    }
    let outward = if start {
        if ring_normal.dot(v_direction) > 0.0 { -ring_normal } else { ring_normal }
    } else if ring_normal.dot(v_direction) > 0.0 {
        ring_normal
    } else {
        -ring_normal
    };
    let mut triangles = geom::triangulate_face(ring)
        .map_err(|error| KernelError::InvalidInput(format!("a loft cap cannot be triangulated: {error}")))?;
    let flip = ring_normal.dot(outward) < 0.0;
    let mut indices = Vec::with_capacity(triangles.len() * 3);
    for triangle in &mut triangles {
        if flip {
            *triangle = [triangle[0], triangle[2], triangle[1]];
        }
        indices.extend_from_slice(triangle);
    }
    let positions: Vec<[f32; 3]> = ring.iter().map(|point| [point.x as f32, point.y as f32, point.z as f32]).collect();
    let normals = vec![[outward.x as f32, outward.y as f32, outward.z as f32]; ring.len()];
    Ok(MeshData { positions, normals, indices })
}

/// Builds a smooth bilinearly blended Coons surface through four boundary curves.
pub(crate) fn coons_surface(boundary: &CoonsBoundary, continuity: LoftContinuity) -> Result<NurbsSurface> {
    let samples_u = DEFAULT_LOFT_SAMPLES;
    let samples_v = DEFAULT_LOFT_SAMPLES;
    let bottom = reparam::resample_points(&boundary.bottom, false, samples_u)?;
    let top = reparam::resample_points(&boundary.top, false, samples_u)?;
    let left = reparam::resample_points(&boundary.left, false, samples_v)?;
    let right = reparam::resample_points(&boundary.right, false, samples_v)?;
    let (Some(&p00), Some(&p10), Some(&p01), Some(&p11)) = (bottom.first(), bottom.last(), top.first(), top.last())
    else {
        return Err(KernelError::InvalidInput("a Coons boundary curve has no endpoints".into()));
    };
    let u_denominator = (samples_u - 1).max(1) as f64;
    let v_denominator = (samples_v - 1).max(1) as f64;
    let mut grid = vec![vec![DVec3::ZERO; samples_v]; samples_u];
    for i in 0..samples_u {
        let u = i as f64 / u_denominator;
        let bottom_point = bottom.get(i).copied().unwrap_or(p00);
        let top_point = top.get(i).copied().unwrap_or(p01);
        for j in 0..samples_v {
            let v = j as f64 / v_denominator;
            let left_point = left.get(j).copied().unwrap_or(p00);
            let right_point = right.get(j).copied().unwrap_or(p10);
            let along_u = bottom_point * (1.0 - v) + top_point * v;
            let along_v = left_point * (1.0 - u) + right_point * u;
            let corners = p00 * ((1.0 - u) * (1.0 - v)) + p10 * (u * (1.0 - v)) + p01 * ((1.0 - u) * v) + p11 * (u * v);
            if let Some(slot) = grid.get_mut(i).and_then(|row| row.get_mut(j)) {
                *slot = along_u + along_v - corners;
            }
        }
    }
    let u_params: Vec<f64> = (0..samples_u).map(|index| index as f64 / u_denominator).collect();
    let v_params: Vec<f64> = (0..samples_v).map(|index| index as f64 / v_denominator).collect();
    let u_interpolator = Interpolator::open(&u_params, continuity)?;
    let v_interpolator = Interpolator::open(&v_params, continuity)?;
    surface_through_grid(&grid, &u_interpolator, false, &v_interpolator)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::TruckKernel;
    use kernel::SolidKernel;

    fn square(size: f64, z: f64, start_corner: usize) -> LoftContour {
        let mut points = vec![
            DVec3::new(0.0, 0.0, z),
            DVec3::new(size, 0.0, z),
            DVec3::new(size, size, z),
            DVec3::new(0.0, size, z),
        ];
        let shift = start_corner % points.len();
        points.rotate_left(shift);
        LoftContour::closed(points).expect("a square section")
    }

    fn square_with_center(size: f64, cx: f64, z: f64) -> LoftContour {
        LoftContour::closed(vec![
            DVec3::new(cx, 0.0, z),
            DVec3::new(cx + size, 0.0, z),
            DVec3::new(cx + size, size, z),
            DVec3::new(cx, size, z),
        ])
        .expect("an offset square section")
    }

    fn assert_jet_matches(left: kernel::SurfaceJet, right: kernel::SurfaceJet, tolerance: f64, label: &str) {
        for (name, difference) in [
            ("point", (left.point - right.point).length()),
            ("du", (left.du - right.du).length()),
            ("dv", (left.dv - right.dv).length()),
            ("duu", (left.duu - right.duu).length()),
            ("duv", (left.duv - right.duv).length()),
            ("dvv", (left.dvv - right.dvv).length()),
        ] {
            assert!(difference <= tolerance, "{label}: {name} differs by {difference}");
        }
    }

    fn assert_derivatives_match(left: kernel::SurfaceJet, right: kernel::SurfaceJet, tolerance: f64, label: &str) {
        for (name, difference) in [
            ("du", (left.du - right.du).length()),
            ("dv", (left.dv - right.dv).length()),
            ("duu", (left.duu - right.duu).length()),
            ("duv", (left.duv - right.duv).length()),
            ("dvv", (left.dvv - right.dvv).length()),
        ] {
            assert!(difference <= tolerance, "{label}: {name} differs by {difference}");
        }
    }

    #[test]
    fn a_two_section_loft_interpolates_both_rings_seals_the_seam_and_builds_caps() {
        let sections = vec![square(20.0, 0.0, 0), square(20.0, 100.0, 1)];
        let options = LoftOptions::new(16, LoftContinuity::C2).expect("options");
        let kernel = TruckKernel::new();
        let loft = kernel.loft_surfaces(&sections, &options).expect("loft surfaces");
        assert!(loft.is_closed());
        assert_eq!(loft.continuity(), LoftContinuity::C2);
        assert_eq!(loft.sections().len(), 2);
        assert_eq!(loft.sections()[0].len(), 16);
        assert_eq!(loft.caps().len(), 2);
        let surface = loft.surface();
        let (u_min, u_max) = surface.domain_u();
        let (v_min, v_max) = surface.domain_v();
        assert!((u_max - u_min - 16.0).abs() < 1.0e-9, "u domain {u_min}..{u_max}");
        assert!((v_min - 0.0).abs() < 1.0e-9 && (v_max - 1.0).abs() < 1.0e-9);
        // The surface passes through every resampled point of both sections.
        for (index, ring) in loft.sections().iter().enumerate() {
            let v = if index == 0 { v_min } else { v_max };
            for (sample, expected) in ring.iter().enumerate() {
                let u = u_min + sample as f64;
                let point = surface.point(u, v);
                assert!(
                    (*expected - point).length() < 1.0e-6,
                    "section {index} sample {sample}: {expected:?} vs {point:?}"
                );
            }
        }
        // The periodic u seam has matching value and derivatives.
        let middle_v = (v_min + v_max) * 0.5;
        let left = surface.jet(u_min, middle_v);
        let right = surface.jet(u_max, middle_v);
        assert_jet_matches(left, right, 1.0e-6, "closed contour seam");
        // Normals are unit and bounded.
        for sample in 0..=8 {
            let u = u_min + (u_max - u_min) * sample as f64 / 8.0;
            let normal = surface.normal(u, middle_v);
            assert!(normal.is_finite());
            assert!((normal.length() - 1.0).abs() < 1.0e-6);
        }
        // Caps face outward: the bottom one down, the top one up.
        let start_cap = &loft.caps()[0];
        let end_cap = &loft.caps()[1];
        assert!(start_cap.positions.len() == 16 && start_cap.normals.len() == 16);
        assert!(start_cap.triangle_count() > 0 && end_cap.triangle_count() > 0);
        assert!(start_cap.normals[0][2] < -0.9, "start cap normal {:?}", start_cap.normals[0]);
        assert!(end_cap.normals[0][2] > 0.9, "end cap normal {:?}", end_cap.normals[0]);
        // Tessellation returns positions, unit normals and the expected triangle count.
        let mesh = surface.tessellate(8, 6).expect("tessellation");
        assert_eq!(mesh.vertex_count(), 9 * 7);
        assert_eq!(mesh.triangle_count(), 8 * 6 * 2);
        assert!(mesh.normals.iter().all(|normal| {
            let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
            (length - 1.0).abs() < 1.0e-3
        }));
    }

    #[test]
    fn a_three_section_cubic_loft_passes_through_every_section_with_c2_continuity() {
        let sections = vec![square(20.0, 0.0, 0), square_with_center(12.0, 5.0, 50.0), square(6.0, 110.0, 1)];
        let options = LoftOptions::new(16, LoftContinuity::C2).expect("options");
        let loft = TruckKernel::new().loft_surfaces(&sections, &options).expect("loft");
        let surface = loft.surface();
        assert_eq!(surface.degree_v(), 3);
        let (u_min, _) = surface.domain_u();
        let knots_v = surface.knots_v().to_vec();
        let interior: Vec<f64> = knots_v
            .iter()
            .enumerate()
            .filter(|(_, value)| **value > 0.0 && **value < 1.0)
            .map(|(_, value)| *value)
            .collect();
        assert_eq!(interior.len(), 1, "three sections have one interior station knot: {knots_v:?}");
        let station_v = interior[0];
        for (sample, expected) in loft.sections()[1].iter().enumerate() {
            let u = u_min + sample as f64;
            let point = surface.point(u, station_v);
            assert!((*expected - point).length() < 1.0e-5, "middle section sample {sample}: {expected:?} vs {point:?}");
        }
        let epsilon = 1.0e-5;
        let u = u_min + 5.3;
        let left = surface.jet(u, station_v - epsilon);
        let right = surface.jet(u, station_v + epsilon);
        assert_derivatives_match(left, right, 1.0e-2, "C2 section station");
        let (gaussian_left, mean_left) = left.curvature().expect("curvature left");
        let (gaussian_right, mean_right) = right.curvature().expect("curvature right");
        assert!((gaussian_left - gaussian_right).abs() < 1.0e-4, "Gaussian curvature jumps");
        assert!((mean_left - mean_right).abs() < 1.0e-4, "mean curvature jumps");
    }

    #[test]
    fn a_quadratic_c1_loft_is_tangent_continuous_and_uses_degree_two_in_v() {
        let sections = vec![square(20.0, 0.0, 0), square(16.0, 30.0, 0), square(11.0, 70.0, 0), square(6.0, 120.0, 0)];
        let options = LoftOptions::new(16, LoftContinuity::C1).expect("options");
        let loft = TruckKernel::new().loft_surfaces(&sections, &options).expect("loft");
        let surface = loft.surface();
        assert_eq!(surface.degree_v(), 2);
        let (u_min, _) = surface.domain_u();
        let knots_v = surface.knots_v().to_vec();
        let interior: Vec<f64> = knots_v
            .iter()
            .enumerate()
            .filter(|(_, value)| **value > 0.0 && **value < 1.0)
            .map(|(_, value)| *value)
            .collect();
        assert!(!interior.is_empty(), "quadratic loft has a section knot: {knots_v:?}");
        let knot = interior[0];
        let epsilon = 1.0e-5;
        let u = u_min + 4.4;
        let left = surface.jet(u, knot - epsilon);
        let right = surface.jet(u, knot + epsilon);
        assert!((left.point - right.point).length() < 0.05, "C1 loft point jump");
        assert!((left.dv - right.dv).length() < 1.0e-2, "C1 loft tangent jump");
        // The end sections are still interpolated exactly at v = 0 and v = 1.
        for (index, v) in [(0usize, 0.0), (3usize, 1.0)] {
            for (sample, expected) in loft.sections()[index].iter().enumerate() {
                let point = surface.point(u_min + sample as f64, v);
                assert!((*expected - point).length() < 1.0e-5, "end section {index} sample {sample}");
            }
        }
    }

    #[test]
    fn open_contours_loft_to_an_open_surface_without_caps_and_align_direction() {
        let first = LoftContour::open(vec![
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(3.0, 1.0, 0.0),
            DVec3::new(7.0, 2.0, 0.0),
            DVec3::new(10.0, 0.0, 0.0),
        ])
        .expect("open first");
        let second = LoftContour::open(vec![
            DVec3::new(10.0, 0.0, 80.0),
            DVec3::new(7.0, 2.0, 80.0),
            DVec3::new(3.0, 1.0, 80.0),
            DVec3::new(0.0, 0.0, 80.0),
        ])
        .expect("open second, drawn backwards");
        let options = LoftOptions::new(12, LoftContinuity::C2).expect("options");
        let loft = TruckKernel::new().loft_surfaces(&[first.clone(), second.clone()], &options).expect("open loft");
        assert!(!loft.is_closed());
        assert!(loft.caps().is_empty());
        assert_eq!(loft.sections().len(), 2);
        assert_eq!(loft.sections()[0].len(), 12);
        for (index, (a, b)) in loft.sections()[0].iter().zip(loft.sections()[1].iter()).enumerate() {
            assert!(
                (a.x - b.x).abs() < 1.0e-6 && (a.y - b.y).abs() < 1.0e-6 && (b.z - 80.0).abs() < 1.0e-6,
                "open contour {index} was not aligned: {a:?} vs {b:?}"
            );
        }
        let surface = loft.surface();
        let (u_min, u_max) = surface.domain_u();
        assert!((u_min - 0.0).abs() < 1.0e-12 && (u_max - 1.0).abs() < 1.0e-12);
        let (v_min, v_max) = surface.domain_v();
        for (sample, expected) in loft.sections()[0].iter().enumerate() {
            let u = sample as f64 / 11.0;
            let point = surface.point(u, v_min);
            assert!((*expected - point).length() < 1.0e-5, "open first sample {sample}");
        }
        for (sample, expected) in loft.sections()[1].iter().enumerate() {
            let u = sample as f64 / 11.0;
            let point = surface.point(u, v_max);
            assert!((*expected - point).length() < 1.0e-5, "open second sample {sample}");
        }
    }

    #[test]
    fn a_coons_patch_matches_bilinear_and_curved_boundaries_with_unit_normals() {
        let bottom = vec![DVec3::new(0.0, 0.0, 0.0), DVec3::new(2.0, 0.0, 0.0), DVec3::new(10.0, 0.0, 0.0)];
        let right = vec![DVec3::new(10.0, 0.0, 0.0), DVec3::new(10.0, 5.0, 2.0), DVec3::new(10.0, 10.0, 4.0)];
        let top = vec![DVec3::new(0.0, 10.0, 4.0), DVec3::new(4.0, 10.0, 4.0), DVec3::new(10.0, 10.0, 4.0)];
        let left = vec![DVec3::new(0.0, 0.0, 0.0), DVec3::new(0.0, 10.0, 4.0)];
        let boundary = CoonsBoundary::new(bottom, top, left, right).expect("boundary");
        let samples_u = DEFAULT_LOFT_SAMPLES;
        let surface = TruckKernel::new().coons_surface(&boundary, LoftContinuity::C2).expect("coons surface");
        let middle = surface.point(0.5, 0.5);
        assert!((middle - DVec3::new(5.0, 5.0, 2.0)).length() < 1.0e-5, "bilinear Coons midpoint: {middle:?}");
        let normal = surface.normal(0.5, 0.5);
        let expected_normal = DVec3::new(0.0, -40.0, 100.0).normalize();
        assert!((normal - expected_normal).length() < 1.0e-5, "normal {normal:?}");
        // A curved top boundary is met exactly and the interior stays regular.
        let curved_top = vec![DVec3::new(0.0, 10.0, 4.0), DVec3::new(5.0, 10.0, 8.0), DVec3::new(10.0, 10.0, 4.0)];
        let curved = CoonsBoundary::new(
            vec![DVec3::new(0.0, 0.0, 0.0), DVec3::new(10.0, 0.0, 0.0)],
            curved_top,
            vec![DVec3::new(0.0, 0.0, 0.0), DVec3::new(0.0, 10.0, 4.0)],
            vec![DVec3::new(10.0, 0.0, 0.0), DVec3::new(10.0, 10.0, 4.0)],
        )
        .expect("curved boundary");
        let curved_surface = TruckKernel::new().coons_surface(&curved, LoftContinuity::C1).expect("curved coons");
        let top_samples = reparam::resample_points(&curved.top, false, samples_u).expect("top samples");
        for (sample, expected) in top_samples.iter().enumerate() {
            let u = sample as f64 / (samples_u - 1) as f64;
            let point = curved_surface.point(u, 1.0);
            assert!((*expected - point).length() < 1.0e-5, "curved top sample {sample}: {expected:?} vs {point:?}");
        }
        let curved_mid = curved_surface.point(0.5, 1.0);
        assert!((curved_mid.y - 10.0).abs() < 1.0e-6, "curved top midpoint {curved_mid:?}");
        assert!(curved_mid.z > 7.5 && curved_mid.z <= 8.0, "curved top midpoint {curved_mid:?}");
        for u in [0.0, 0.25, 0.5, 0.75, 1.0] {
            for v in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let normal = curved_surface.normal(u, v);
                assert!(normal.is_finite());
                assert!((normal.length() - 1.0).abs() < 1.0e-4, "normal at ({u}, {v}) = {normal:?}");
            }
        }
        assert!(curved_surface.point(0.0, 0.0).is_finite());
    }

    #[test]
    fn hostile_loft_and_coons_input_is_refused_without_panicking() {
        let kernel = TruckKernel::new();
        let options = LoftOptions::default();
        let square_a = square(10.0, 0.0, 0);
        let square_b = square(10.0, 20.0, 0);
        assert!(kernel.loft_surfaces(&[], &options).is_err());
        assert!(kernel.loft_surfaces(std::slice::from_ref(&square_a), &options).is_err());
        let open = LoftContour::open(vec![DVec3::ZERO, DVec3::new(10.0, 0.0, 0.0)]).expect("open");
        assert!(kernel.loft_surfaces(&[square_a.clone(), open], &options).is_err());
        let coincident = square(10.0, 0.0, 0);
        assert!(kernel.loft_surfaces(&[square_a.clone(), coincident], &options).is_err());
        let too_many: Vec<LoftContour> =
            (0..=MAX_LOFT_CONTOURS).map(|index| square(10.0, index as f64 * 20.0, 0)).collect();
        assert!(kernel.loft_surfaces(&too_many, &options).is_err());
        let bad_options = LoftOptions { samples: 3, continuity: LoftContinuity::C2 };
        assert!(kernel.loft_surfaces(&[square_a.clone(), square_b], &bad_options).is_err());
        let bad_samples = LoftOptions { samples: kernel::MAX_LOFT_SAMPLES + 1, continuity: LoftContinuity::C2 };
        assert!(kernel.loft_surfaces(&[square_a, square(10.0, 20.0, 0)], &bad_samples).is_err());
        let bad_corners = CoonsBoundary::new(
            vec![DVec3::ZERO, DVec3::new(10.0, 0.0, 0.0)],
            vec![DVec3::new(0.0, 10.0, 0.0), DVec3::new(10.0, 10.0, 0.0)],
            vec![DVec3::ZERO, DVec3::new(0.0, 10.0, 0.0)],
            vec![DVec3::new(9.0, 0.0, 0.0), DVec3::new(10.0, 10.0, 0.0)],
        );
        assert!(bad_corners.is_err());
        assert!(CoonsBoundary::new(Vec::new(), Vec::new(), Vec::new(), Vec::new()).is_err());
    }
}
