//! Adaptive tolerance policy for the `truck` adapter.
//!
//! A single absolute tolerance is wrong at both ends of the furniture range: 1e-3 mm is a thousandth
//! of a millimetre on a 700 mm panel (comfortable) and the whole size of a 1 µm feature (it erases
//! it), while a scene at 10 m has rounding noise far below the same constant. The policy scales the
//! boolean, coplanarity and tessellation tolerances with the coordinate magnitude and the smallest
//! feature extent, and keeps them inside the safe envelope of the engine (its own general tolerance
//! is 1e-6 mm, and its tessellator refuses anything below 1e-4 mm).

use truck_modeling as tm;

/// Smallest boolean tolerance the engine accepts, in millimetres (its own general tolerance).
pub(crate) const MIN_BOOLEAN_TOLERANCE: f64 = 1.0e-6;
/// Largest boolean tolerance, in millimetres: the old fixed value, kept as the ceiling.
pub(crate) const MAX_BOOLEAN_TOLERANCE: f64 = 1.0e-3;
/// Smallest tessellation deflection, in millimetres (the engine's tessellator limit).
pub(crate) const MIN_TESSELLATION_TOLERANCE: f64 = 1.0e-4;
/// Relative coordinate tolerance: 1e-6 of the scene magnitude, bounded by the constants above.
const RELATIVE_BOOLEAN_TOLERANCE: f64 = 1.0e-6;
/// A tolerance never exceeds 1e-4 of the smallest feature extent, so a small feature survives.
const FEATURE_TOLERANCE_FRACTION: f64 = 1.0e-4;
/// Perturbation of a coplanar tool face, in millimetres (0.04 µm, far below the 1 µm document
/// resolution). A smaller nudge is lost by the engine's own 1e-6 mm point clustering.
const BASE_PERTURBATION: f64 = 4.0e-5;
/// The perturbation also never exceeds this share of the smallest feature extent.
const FEATURE_PERTURBATION_FRACTION: f64 = 0.02;
/// Floor of the perturbation: the amount the engine needs even for a tiny tool.
const MIN_PERTURBATION: f64 = 2.0e-5;

/// The tolerance policy of one operation between two solids.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TolerancePolicy {
    /// Tolerance passed to `truck-shapeops` for tessellation and intersections.
    pub(crate) boolean: f64,
    /// Distance below which two faces are treated as coplanar.
    pub(crate) coplanar_distance: f64,
    /// Sine of the angle below which two face normals are treated as parallel.
    pub(crate) coplanar_angle: f64,
    /// Outward expansion applied to a tool that has a coplanar face with its target.
    pub(crate) perturbation: f64,
    /// Bounds of the target solid.
    pub(crate) target_bounds: SolidBounds,
    /// Bounds of the tool solid.
    pub(crate) tool_bounds: SolidBounds,
}

impl TolerancePolicy {
    /// Builds the policy of a boolean between two solids from their bounds.
    pub(crate) fn for_pair(target: &tm::Solid, tool: &tm::Solid) -> Self {
        let target_stats = SolidBounds::of(target);
        let tool_stats = SolidBounds::of(tool);
        let coordinate = target_stats.magnitude().max(tool_stats.magnitude());
        let feature = target_stats.smallest_extent().min(tool_stats.smallest_extent()).max(MIN_BOOLEAN_TOLERANCE);
        let mut policy = Self::from_metrics(coordinate, feature);
        policy.target_bounds = target_stats;
        policy.tool_bounds = tool_stats;
        policy
    }

    fn from_metrics(coordinate: f64, feature: f64) -> Self {
        let coordinate = coordinate.max(1.0);
        let relative = coordinate * RELATIVE_BOOLEAN_TOLERANCE;
        let feature_cap = (feature * FEATURE_TOLERANCE_FRACTION).max(MIN_BOOLEAN_TOLERANCE);
        let boolean = relative.min(feature_cap).clamp(MIN_BOOLEAN_TOLERANCE, MAX_BOOLEAN_TOLERANCE);
        let perturbation = BASE_PERTURBATION.min(feature * FEATURE_PERTURBATION_FRACTION).max(MIN_PERTURBATION);
        let coplanar_angle = (boolean / coordinate).max(1.0e-9);
        Self {
            boolean,
            coplanar_distance: boolean,
            coplanar_angle,
            perturbation,
            target_bounds: SolidBounds { min: [0.0; 3], max: [0.0; 3] },
            tool_bounds: SolidBounds { min: [0.0; 3], max: [0.0; 3] },
        }
    }

    /// Builds the cleanup policy of one solid from its own bounds.
    pub(crate) fn for_solid(solid: &tm::Solid) -> Self {
        let stats = SolidBounds::of(solid);
        let coordinate = stats.magnitude();
        let feature = stats.smallest_extent().max(MIN_BOOLEAN_TOLERANCE);
        let mut policy = Self::from_metrics(coordinate, feature);
        // Face cleanup needs a far tighter plane test than the boolean's own tolerance: two truly
        // coplanar faces agree to floating noise, while a curved faceted surface (a grown sphere's
        // rings) is only nearly coplanar and must stay faceted. The distance stays two thousand
        // times below the document's micrometre resolution.
        policy.coplanar_distance = (coordinate * 1.0e-9).clamp(1.0e-9, 1.0e-4);
        policy.coplanar_angle = 1.0e-9;
        policy.target_bounds = stats;
        policy.tool_bounds = stats;
        policy
    }

    /// Builds the cleanup policy of one boolean result.
    ///
    /// A boolean that touched coplanar faces leaves the tool expanded by `perturbation`; its planar
    /// pieces stand beside the target's within that nudge and must still merge into one face. The
    /// distance stays far below the document's micrometre resolution.
    pub(crate) fn for_boolean_result(solid: &tm::Solid) -> Self {
        let mut policy = Self::for_solid(solid);
        policy.coplanar_distance = policy.coplanar_distance.max(policy.boolean).max(policy.perturbation * 2.0);
        policy
    }

    /// Effective tessellation deflection for a requested one and the coordinate magnitude.
    pub(crate) fn tessellation(deflection: f64, coordinate: f64) -> f64 {
        let floor = (coordinate.max(1.0) * 1.0e-9).max(MIN_TESSELLATION_TOLERANCE);
        deflection.max(floor)
    }

    /// Cross-product squared threshold below which a triangle is too small to keep, scaled to the
    /// coordinate magnitude.
    pub(crate) fn degenerate_triangle_squared(coordinate: f64) -> f64 {
        let length = (coordinate.max(1.0) * 1.0e-12).max(1.0e-10);
        length * length
    }
}

/// Axis-aligned bounds of a solid's vertices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SolidBounds {
    pub(crate) min: [f64; 3],
    pub(crate) max: [f64; 3],
}

impl SolidBounds {
    pub(crate) fn of(solid: &tm::Solid) -> Self {
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for vertex in solid.vertex_iter() {
            let point = vertex.point();
            for (axis, value) in [point.x, point.y, point.z].into_iter().enumerate() {
                let Some(slot) = min.get_mut(axis) else { continue };
                *slot = slot.min(value);
                let Some(slot) = max.get_mut(axis) else { continue };
                *slot = slot.max(value);
            }
        }
        if min.iter().any(|value| !value.is_finite()) {
            Self { min: [0.0; 3], max: [0.0; 3] }
        } else {
            Self { min, max }
        }
    }

    pub(crate) fn magnitude(&self) -> f64 {
        self.min.iter().chain(self.max.iter()).fold(0.0_f64, |largest, value| largest.max(value.abs()))
    }

    pub(crate) fn smallest_extent(&self) -> f64 {
        let mut smallest = f64::INFINITY;
        for axis in 0..3 {
            let Some(low) = self.min.get(axis) else { continue };
            let Some(high) = self.max.get(axis) else { continue };
            let extent = high - low;
            if extent > 0.0 {
                smallest = smallest.min(extent);
            }
        }
        if smallest.is_finite() { smallest } else { 0.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tolerance_grows_with_coordinates_and_shrinks_with_features() {
        let panel = TolerancePolicy::from_metrics(700.0, 18.0);
        assert!(panel.boolean > 1.0e-5 && panel.boolean < MAX_BOOLEAN_TOLERANCE);
        let small = TolerancePolicy::from_metrics(10.0, 10.0);
        assert!(small.boolean <= panel.boolean);
        let tiny = TolerancePolicy::from_metrics(10.0, 0.001);
        assert_eq!(tiny.boolean, MIN_BOOLEAN_TOLERANCE);
        let far = TolerancePolicy::from_metrics(1.0e6, 2.0);
        assert!(far.boolean > small.boolean);
        assert!(far.boolean <= MAX_BOOLEAN_TOLERANCE);
    }

    #[test]
    fn perturbation_stays_below_the_document_resolution() {
        let panel = TolerancePolicy::from_metrics(700.0, 18.0);
        assert!(panel.perturbation > 0.0 && panel.perturbation <= BASE_PERTURBATION);
        let tiny = TolerancePolicy::from_metrics(10.0, 0.001);
        assert_eq!(tiny.perturbation, MIN_PERTURBATION);
        assert!(tiny.perturbation < 0.001 * 0.05);
    }

    #[test]
    fn tessellation_never_drops_below_the_engine_limit() {
        assert_eq!(TolerancePolicy::tessellation(0.05, 700.0), 0.05);
        assert_eq!(TolerancePolicy::tessellation(MIN_TESSELLATION_TOLERANCE, 1.0), MIN_TESSELLATION_TOLERANCE);
        assert!(TolerancePolicy::tessellation(MIN_TESSELLATION_TOLERANCE, 1.0e7) > MIN_TESSELLATION_TOLERANCE);
    }
}
