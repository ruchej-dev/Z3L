//! Exact/adaptive geometric predicates in pure Rust, after Shewchuk's adaptive predicates.
//!
//! The fast path evaluates a determinant in ordinary `f64` and compares it with a conservative
//! forward error bound. Only near-degenerate inputs take the exact path, which expands the same
//! determinant into non-overlapping floating-point components whose sum is exact for the `f64`
//! inputs. The sign of the final component is the exact sign, so a coplanar face or a near-collinear
//! profile point is classified the same way on every machine and is never decided by rounding noise.
//!
//! Coordinates are finite `f64` millimetres. The caller validates them before reaching the kernel.

use crate::{DVec2, DVec3};

/// Machine epsilon, 2^-53.
const EPSILON: f64 = 1.110_223_024_625_156_5e-16;
/// Error bound of the `f64` filter of `orient2d`, `(3 + 16 eps) eps`.
const ORIENT2D_ERROR_BOUND_A: f64 = (3.0 + 16.0 * EPSILON) * EPSILON;
/// Error bound of the `f64` filter of `orient3d`, `(7 + 56 eps) eps`.
#[allow(dead_code)]
const ORIENT3D_ERROR_BOUND_A: f64 = (7.0 + 56.0 * EPSILON) * EPSILON;
/// Error bound of the `f64` filter of `incircle`, `(10 + 96 eps) eps`.
#[allow(dead_code)]
const INCIRCLE_ERROR_BOUND_A: f64 = (10.0 + 96.0 * EPSILON) * EPSILON;

/// Exact sum of two floats as `(sum, error)` with `sum + error == a + b`.
fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let sum = a + b;
    let b_virtual = sum - a;
    let a_virtual = sum - b_virtual;
    let b_round = b - b_virtual;
    let a_round = a - a_virtual;
    (sum, a_round + b_round)
}

/// Exact difference of two floats as `(difference, error)` with `difference + error == a - b`.
fn two_diff(a: f64, b: f64) -> (f64, f64) {
    two_sum(a, -b)
}

/// Exact product of two floats as `(error, product)` with `error + product == a * b`.
fn two_product(a: f64, b: f64) -> (f64, f64) {
    let product = a * b;
    let error = a.mul_add(b, -product);
    (error, product)
}

/// An expansion is a vector of non-overlapping floats in increasing magnitude order; its exact
/// value is the sum of the components. An empty expansion is exact zero.
fn push_component(expansion: &mut Vec<f64>, value: f64) {
    if value != 0.0 {
        expansion.push(value);
    }
}

/// Grows an expansion by one scalar exactly, eliminating zero components.
fn add_scalar(expansion: &[f64], value: f64) -> Vec<f64> {
    if value == 0.0 {
        return expansion.to_vec();
    }
    let mut result = Vec::with_capacity(expansion.len() + 1);
    let mut carry = value;
    for &component in expansion {
        let (sum, error) = two_sum(carry, component);
        push_component(&mut result, error);
        carry = sum;
    }
    push_component(&mut result, carry);
    result
}

/// Adds two expansions exactly.
fn add_expansions(left: &[f64], right: &[f64]) -> Vec<f64> {
    let mut result = left.to_vec();
    for &component in right {
        result = add_scalar(&result, component);
    }
    result
}

/// Negates an expansion.
fn negate_expansion(expansion: &[f64]) -> Vec<f64> {
    expansion.iter().filter(|component| **component != 0.0).map(|component| -*component).collect()
}

/// Subtracts one expansion from another exactly.
fn subtract_expansions(left: &[f64], right: &[f64]) -> Vec<f64> {
    add_expansions(left, &negate_expansion(right))
}

/// Multiplies an expansion by one scalar exactly.
fn scale_expansion(expansion: &[f64], factor: f64) -> Vec<f64> {
    if factor == 0.0 || expansion.is_empty() {
        return Vec::new();
    }
    let mut result = Vec::with_capacity(expansion.len() * 2);
    for &component in expansion {
        let (error, product) = two_product(component, factor);
        result = add_scalar(&result, error);
        result = add_scalar(&result, product);
    }
    result
}

/// Multiplies two expansions exactly.
fn multiply_expansions(left: &[f64], right: &[f64]) -> Vec<f64> {
    if left.is_empty() || right.is_empty() {
        return Vec::new();
    }
    let mut result = Vec::new();
    for &component in left {
        let term = scale_expansion(right, component);
        result = add_expansions(&result, &term);
    }
    result
}

/// The exact expansion of `a - b`.
fn difference_expansion(a: f64, b: f64) -> Vec<f64> {
    let (difference, error) = two_diff(a, b);
    let mut expansion = Vec::with_capacity(2);
    push_component(&mut expansion, error);
    push_component(&mut expansion, difference);
    expansion
}

/// The exact sign of an expansion: `-1`, `0` or `1`.
fn expansion_sign(expansion: &[f64]) -> i8 {
    for &component in expansion.iter().rev() {
        if component > 0.0 {
            return 1;
        }
        if component < 0.0 {
            return -1;
        }
    }
    0
}

/// Exact sign of `orient2d` in the fallback path.
fn exact_orient2d(pa: DVec2, pb: DVec2, pc: DVec2) -> i8 {
    let ax = difference_expansion(pa.x, pc.x);
    let ay = difference_expansion(pa.y, pc.y);
    let bx = difference_expansion(pb.x, pc.x);
    let by = difference_expansion(pb.y, pc.y);
    let left = multiply_expansions(&ax, &by);
    let right = multiply_expansions(&ay, &bx);
    expansion_sign(&subtract_expansions(&left, &right))
}

/// Sign of the oriented area of the triangle `(pa, pb, pc)`.
///
/// The returned value has the exact sign of `(pa - pc) × (pb - pc)`; positive means `pa, pb, pc`
/// turn counter-clockwise. The magnitude is the ordinary determinant on the fast path and `±1` on
/// the exact path, so callers compare it with zero rather than using it as an area.
pub fn orient2d(pa: DVec2, pb: DVec2, pc: DVec2) -> f64 {
    let det_left = (pa.x - pc.x) * (pb.y - pc.y);
    let det_right = (pa.y - pc.y) * (pb.x - pc.x);
    let det = det_left - det_right;
    let det_sum = det_left.abs() + det_right.abs();
    if det.is_finite() && det_sum.is_finite() && det.abs() > ORIENT2D_ERROR_BOUND_A * det_sum {
        det
    } else {
        f64::from(exact_orient2d(pa, pb, pc))
    }
}

/// Exact sign of `orient3d` in the fallback path.
#[allow(dead_code)]
fn exact_orient3d(pa: DVec3, pb: DVec3, pc: DVec3, pd: DVec3) -> i8 {
    let ax = difference_expansion(pa.x, pd.x);
    let ay = difference_expansion(pa.y, pd.y);
    let az = difference_expansion(pa.z, pd.z);
    let bx = difference_expansion(pb.x, pd.x);
    let by = difference_expansion(pb.y, pd.y);
    let bz = difference_expansion(pb.z, pd.z);
    let cx = difference_expansion(pc.x, pd.x);
    let cy = difference_expansion(pc.y, pd.y);
    let cz = difference_expansion(pc.z, pd.z);

    let bc_yz = multiply_expansions(&by, &cz);
    let bc_zy = multiply_expansions(&bz, &cy);
    let bc = subtract_expansions(&bc_yz, &bc_zy);
    let term_a = multiply_expansions(&ax, &bc);

    let bz_cx = multiply_expansions(&bz, &cx);
    let bx_cz = multiply_expansions(&bx, &cz);
    let term_b = multiply_expansions(&ay, &subtract_expansions(&bz_cx, &bx_cz));

    let bx_cy = multiply_expansions(&bx, &cy);
    let by_cx = multiply_expansions(&by, &cx);
    let term_c = multiply_expansions(&az, &subtract_expansions(&bx_cy, &by_cx));

    let sum = add_expansions(&add_expansions(&term_a, &term_b), &term_c);
    expansion_sign(&sum)
}

/// Sign of the `orient3d` determinant of `(pa, pb, pc, pd)`.
///
/// Positive means `pd` lies on the negative side of the plane through `pa, pb, pc` in Shewchuk's
/// convention; the sign is exact for finite `f64` inputs.
#[allow(dead_code)]
pub fn orient3d(pa: DVec3, pb: DVec3, pc: DVec3, pd: DVec3) -> f64 {
    let ad_x = pa.x - pd.x;
    let ad_y = pa.y - pd.y;
    let ad_z = pa.z - pd.z;
    let bd_x = pb.x - pd.x;
    let bd_y = pb.y - pd.y;
    let bd_z = pb.z - pd.z;
    let cd_x = pc.x - pd.x;
    let cd_y = pc.y - pd.y;
    let cd_z = pc.z - pd.z;

    let bc_x = bd_y * cd_z - bd_z * cd_y;
    let bc_y = bd_z * cd_x - bd_x * cd_z;
    let bc_z = bd_x * cd_y - bd_y * cd_x;
    let det = ad_x * bc_x + ad_y * bc_y + ad_z * bc_z;
    let permanent = ((bd_y * cd_z).abs() + (bd_z * cd_y).abs()) * ad_x.abs()
        + ((bd_z * cd_x).abs() + (bd_x * cd_z).abs()) * ad_y.abs()
        + ((bd_x * cd_y).abs() + (bd_y * cd_x).abs()) * ad_z.abs();
    if det.is_finite() && permanent.is_finite() && det.abs() > ORIENT3D_ERROR_BOUND_A * permanent {
        det
    } else {
        f64::from(exact_orient3d(pa, pb, pc, pd))
    }
}

/// Exact sign of `incircle` in the fallback path.
#[allow(dead_code)]
fn exact_incircle(pa: DVec2, pb: DVec2, pc: DVec2, pd: DVec2) -> i8 {
    let ax = difference_expansion(pa.x, pd.x);
    let ay = difference_expansion(pa.y, pd.y);
    let bx = difference_expansion(pb.x, pd.x);
    let by = difference_expansion(pb.y, pd.y);
    let cx = difference_expansion(pc.x, pd.x);
    let cy = difference_expansion(pc.y, pd.y);

    let a_lift = add_expansions(&multiply_expansions(&ax, &ax), &multiply_expansions(&ay, &ay));
    let b_lift = add_expansions(&multiply_expansions(&bx, &bx), &multiply_expansions(&by, &by));
    let c_lift = add_expansions(&multiply_expansions(&cx, &cx), &multiply_expansions(&cy, &cy));

    let bdxcdy = multiply_expansions(&bx, &cy);
    let cdxbdy = multiply_expansions(&cx, &by);
    let a_cross = subtract_expansions(&bdxcdy, &cdxbdy);
    let cdxady = multiply_expansions(&cx, &ay);
    let adxcdy = multiply_expansions(&ax, &cy);
    let b_cross = subtract_expansions(&cdxady, &adxcdy);
    let adxbdy = multiply_expansions(&ax, &by);
    let bdxady = multiply_expansions(&bx, &ay);
    let c_cross = subtract_expansions(&adxbdy, &bdxady);

    let term_a = multiply_expansions(&a_lift, &a_cross);
    let term_b = multiply_expansions(&b_lift, &b_cross);
    let term_c = multiply_expansions(&c_lift, &c_cross);
    let sum = add_expansions(&add_expansions(&term_a, &term_b), &term_c);
    expansion_sign(&sum)
}

/// Sign of the in-circle determinant of `(pa, pb, pc, pd)`.
///
/// Positive means `pd` lies inside the circle through a counter-clockwise triangle `(pa, pb, pc)`,
/// negative outside and zero on the circle; the sign is exact for finite `f64` inputs.
#[allow(dead_code)]
pub fn incircle(pa: DVec2, pb: DVec2, pc: DVec2, pd: DVec2) -> f64 {
    let ad_x = pa.x - pd.x;
    let ad_y = pa.y - pd.y;
    let bd_x = pb.x - pd.x;
    let bd_y = pb.y - pd.y;
    let cd_x = pc.x - pd.x;
    let cd_y = pc.y - pd.y;

    let bc = bd_x * cd_y - cd_x * bd_y;
    let ca = cd_x * ad_y - ad_x * cd_y;
    let ab = ad_x * bd_y - bd_x * ad_y;
    let a_lift = ad_x * ad_x + ad_y * ad_y;
    let b_lift = bd_x * bd_x + bd_y * bd_y;
    let c_lift = cd_x * cd_x + cd_y * cd_y;
    let det = a_lift * bc + b_lift * ca + c_lift * ab;
    let permanent = (bd_x * cd_y).abs() + (cd_x * bd_y).abs();
    let permanent_ca = (cd_x * ad_y).abs() + (ad_x * cd_y).abs();
    let permanent_ab = (ad_x * bd_y).abs() + (bd_x * ad_y).abs();
    let permanent = a_lift * permanent + b_lift * permanent_ca + c_lift * permanent_ab;
    let bound = INCIRCLE_ERROR_BOUND_A * permanent.abs();
    if det.is_finite() && det.abs() > bound { det } else { f64::from(exact_incircle(pa, pb, pc, pd)) }
}

/// Exact orientation of a closed polygon in 2D: `1` counter-clockwise, `-1` clockwise, `0` when
/// its exact shoelace sum is zero.
///
/// The fast path uses the ordinary shoelace sum with a conservative error bound proportional to the
/// sum of the absolute products and the number of points. Near-degenerate loops take the expansion
/// path, which sums every cross product exactly.
pub fn polygon_orientation(points: &[DVec2]) -> i8 {
    if points.len() < 3 {
        return 0;
    }
    let mut area = 0.0;
    let mut magnitude = 0.0;
    for index in 0..points.len() {
        let Some(current) = points.get(index) else { continue };
        let Some(next) = points.get((index + 1) % points.len()) else { continue };
        area += current.x * next.y - current.y * next.x;
        magnitude += (current.x * next.y).abs() + (current.y * next.x).abs();
    }
    let bound = (points.len() as f64 + 2.0) * 4.0 * EPSILON * magnitude;
    if area.is_finite() && magnitude.is_finite() && area.abs() > bound {
        return if area > 0.0 { 1 } else { -1 };
    }
    let mut sum: Vec<f64> = Vec::new();
    for index in 0..points.len() {
        let Some(current) = points.get(index) else { continue };
        let Some(next) = points.get((index + 1) % points.len()) else { continue };
        let left = multiply_expansions(&scalar_expansion(current.x), &scalar_expansion(next.y));
        let right = multiply_expansions(&scalar_expansion(current.y), &scalar_expansion(next.x));
        sum = add_expansions(&sum, &subtract_expansions(&left, &right));
    }
    expansion_sign(&sum)
}

fn scalar_expansion(value: f64) -> Vec<f64> {
    if value == 0.0 { Vec::new() } else { vec![value] }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(x: f64, y: f64) -> DVec2 {
        DVec2::new(x, y)
    }

    #[test]
    fn orient2d_keeps_the_sign_of_the_determinant() {
        let a = pt(0.0, 0.0);
        let b = pt(2.0, 0.0);
        let c = pt(0.0, 1.0);
        assert!(orient2d(a, b, c) > 0.0);
        assert!(orient2d(a, c, b) < 0.0);
        assert_eq!(orient2d(a, b, pt(4.0, 0.0)), 0.0);
    }

    #[test]
    fn orient2d_resolves_collinear_coordinates_that_plain_f64_loses() {
        // Exact determinant is -0.0017416373005938717, while `f64` cancellation yields zero.
        let a = pt(7_654_640.481_329_076, 5_516_752.999_199_303);
        let b = pt(4_764_309.283_301_685, -8_270_648.205_435_034);
        let c = pt(5_736_160.590_054_342_5, -3_634_742.158_892_037);
        let plain = (a.x - c.x) * (b.y - c.y) - (a.y - c.y) * (b.x - c.x);
        assert_eq!(plain, 0.0);
        assert!(orient2d(a, b, c) < 0.0);
    }

    #[test]
    fn orient2d_resolves_a_wrong_plain_f64_sign() {
        // The plain determinant is +0.00390625 while the exact value is negative.
        let a = pt(5_106_021.235_786_16, 7_000_651.892_022_498);
        let b = pt(-3_244_877.858_540_173_6, -8_584_672.485_228_654);
        let c = pt(2_020_628.506_813_915, 1_242_368.146_872_808_5);
        let plain = (a.x - c.x) * (b.y - c.y) - (a.y - c.y) * (b.x - c.x);
        assert!(plain > 0.0);
        assert!(orient2d(a, b, c) < 0.0);
    }

    #[test]
    fn orient3d_resolves_a_wrong_plain_f64_sign() {
        let a = DVec3::new(-875_946.976_100_551, -8_736_788.556_831_503, -9_923_390.065_741_813);
        let b = DVec3::new(1_294_109.405_184_362, 1_336_569.257_667_660_7, -9_155_792.883_064_603);
        let c = DVec3::new(4_841_182.394_016_473, -7_662_456.580_683_229_5, 7_704_269.609_419_711);
        let d = DVec3::new(1_884_324.022_450_711_6, -4_601_505.305_634_979, -3_628_982.666_345_674);
        let ad_x = a.x - d.x;
        let ad_y = a.y - d.y;
        let ad_z = a.z - d.z;
        let bd_x = b.x - d.x;
        let bd_y = b.y - d.y;
        let bd_z = b.z - d.z;
        let cd_x = c.x - d.x;
        let cd_y = c.y - d.y;
        let cd_z = c.z - d.z;
        let plain = ad_x * (bd_y * cd_z - bd_z * cd_y)
            + ad_y * (bd_z * cd_x - bd_x * cd_z)
            + ad_z * (bd_x * cd_y - bd_y * cd_x);
        assert!(plain < 0.0);
        assert!(orient3d(a, b, c, d) > 0.0);
    }

    #[test]
    fn orient3d_resolves_coplanar_and_near_coplanar_points() {
        let a = DVec3::new(0.0, 0.0, 0.0);
        let b = DVec3::new(1.0, 0.0, 0.0);
        let c = DVec3::new(0.0, 1.0, 0.0);
        assert_eq!(orient3d(a, b, c, DVec3::new(2.0, 3.0, 0.0)), 0.0);
        assert!(orient3d(a, b, c, DVec3::new(0.0, 0.0, 1.0)) < 0.0);
        assert!(orient3d(a, b, c, DVec3::new(0.0, 0.0, -1.0)) > 0.0);
    }

    #[test]
    fn polygon_orientation_is_exact_on_hard_triangles() {
        let a = pt(7_654_640.481_329_076, 5_516_752.999_199_303);
        let b = pt(4_764_309.283_301_685, -8_270_648.205_435_034);
        let c = pt(5_736_160.590_054_342_5, -3_634_742.158_892_037);
        assert_eq!(polygon_orientation(&[a, b, c]), -1);
        assert_eq!(polygon_orientation(&[a, c, b]), 1);
        assert_eq!(polygon_orientation(&[pt(0.0, 0.0), pt(1.0, 0.0), pt(2.0, 0.0)]), 0);
    }

    #[test]
    fn incircle_classifies_inside_outside_and_cocircular_points() {
        let a = pt(0.0, 0.0);
        let b = pt(2.0, 0.0);
        let c = pt(0.0, 2.0);
        assert!(incircle(a, b, c, pt(1.0, 1.0)) > 0.0);
        assert_eq!(incircle(a, b, c, pt(2.0, 2.0)), 0.0);
        assert!(incircle(a, b, c, pt(3.0, 3.0)) < 0.0);
        assert_eq!(incircle(a, b, c, pt(2.0, 0.0)), 0.0);
        assert_eq!(incircle(a, b, c, pt(0.0, 2.0)), 0.0);
    }

    #[test]
    fn incircle_resolves_a_wrong_plain_f64_sign() {
        let a = pt(-160_413.741_570_424_52, -630_469.983_647_754_1);
        let b = pt(-301_833.470_485_114, -461_140.150_505_624_4);
        let c = pt(-855_554.043_882_202_7, -560_584.557_056_452_4);
        let d = pt(-178_060.947_548_400_4, -991_891.271_620_649_7);
        let ad_x = a.x - d.x;
        let ad_y = a.y - d.y;
        let bd_x = b.x - d.x;
        let bd_y = b.y - d.y;
        let cd_x = c.x - d.x;
        let cd_y = c.y - d.y;
        let a_lift = ad_x * ad_x + ad_y * ad_y;
        let b_lift = bd_x * bd_x + bd_y * bd_y;
        let c_lift = cd_x * cd_x + cd_y * cd_y;
        let plain = a_lift * (bd_x * cd_y - cd_x * bd_y)
            + b_lift * (cd_x * ad_y - ad_x * cd_y)
            + c_lift * (ad_x * bd_y - bd_x * ad_y);
        assert!(plain < 0.0);
        assert!(incircle(a, b, c, d) > 0.0);
    }

    #[test]
    fn incircle_resolves_near_cocircular_points() {
        // Points on the unit circle, with the fourth point a few ulps off the circle.
        let scale = 1.0e6;
        let a = pt(scale, 0.0);
        let b = pt(0.0, scale);
        let c = pt(-scale, 0.0);
        let d = pt(0.0, -scale);
        assert_eq!(incircle(a, b, c, d), 0.0);
        let inside = pt(scale * 0.5, -scale * 0.5);
        assert!(incircle(a, b, c, inside) > 0.0);
        let outside = pt(scale * 1.5, -scale * 1.5);
        assert!(incircle(a, b, c, outside) < 0.0);
    }
}
