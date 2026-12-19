//! A bend applied to the finished body of a panel: K3's bent wall and wall-arc.
//!
//! The record is data about the deformation, never the deformed geometry (ADR 0346). The panel's
//! local frame is kept: the developed length runs along `X`, the bend axis is parallel to `Y` (the
//! panel's width) and the thickness along `Z`. A positive turn or sagitta bulges toward local `+Z`
//! (face `A`), a negative one toward `-Z`. The panel's nominal size stays the developed flat size.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use units::{Degrees, Length};

/// Smallest tolerance, in millimetres, a derived run must clear to count as a run.
const MIN_RUN_MM: f64 = 1.0e-6;

/// The largest absolute turn, in millidegrees, a wall bend may name: a whole circle folds the
/// board onto itself.
pub const MAX_BEND_MILLIDEGREES: i64 = 359_999;

/// How a panel is bent along its developed length.
///
/// Both kinds are K3-Mebel's own two constructions (`cargo xtask k3 "гнутые панели"`): a wall of
/// two straight runs joined by an arc, and a wall-arc over the whole developed length.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PanelBend {
    /// Two straight runs joined by an arc of a stated radius (K3's «Гнутая стенка»).
    Wall {
        /// Developed station along the panel length where the first straight run ends and the arc
        /// begins.
        start: Length,
        /// Signed turn of the arc between the two straight runs; positive turns toward `+Z`.
        angle: Degrees,
        /// Radius of the arc about its axis, which runs parallel to the panel's width.
        radius: Length,
    },
    /// One symmetric circular arc over the whole developed length (K3's «Стенка-дуга»).
    Arc {
        /// Signed sagitta: how far the mid-surface's middle stands off the chord; positive bulges
        /// toward `+Z`.
        sagitta: Length,
    },
}

/// Why a bend record does not describe a usable arc.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum BendError {
    /// The radius of a wall arc is zero or negative.
    #[error("bend radius must be positive, got {radius}")]
    RadiusNotPositive {
        /// The rejected radius.
        radius: Length,
    },
    /// The first straight run of a wall is zero or negative.
    #[error("bend start must be positive, got {start}")]
    StartNotPositive {
        /// The rejected start station.
        start: Length,
    },
    /// The turn is zero or a whole circle or more.
    #[error("bend angle must be between -360° and 360° and not zero, got {angle}")]
    AngleOutOfRange {
        /// The rejected angle.
        angle: Degrees,
    },
    /// The sagitta of an arc is zero, so the panel stays flat.
    #[error("bend sagitta must not be zero")]
    SagittaZero,
    /// The first run and the arc leave no positive second straight run on the panel.
    #[error("bend start {start} and arc length {arc} leave no room on the developed length {length}")]
    NoSecondRun {
        /// The first straight run.
        start: Length,
        /// The developed length of the arc.
        arc: Length,
        /// The panel's developed length.
        length: Length,
    },
    /// The sagitta is deeper than any arc of the panel's developed length reaches.
    #[error("bend sagitta {sagitta} is too deep for the developed length {length}; the deepest arc reaches {max}")]
    ArcTooDeep {
        /// The rejected sagitta magnitude.
        sagitta: Length,
        /// The panel's developed length.
        length: Length,
        /// The largest sagitta an arc of that developed length reaches (a semicircle).
        max: Length,
    },
}

/// The derived numbers of one bend against a panel's developed length.
///
/// Millimetres and radians are boundary values for the geometry layers; the model itself stores
/// integer micrometres and millidegrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BendShape {
    radius_mm: f64,
    turn_rad: f64,
    arc_length_mm: f64,
    first_run_mm: f64,
    second_run_mm: f64,
    chord_mm: f64,
}

impl BendShape {
    /// Radius of the arc in millimetres, positive.
    pub const fn radius_mm(self) -> f64 {
        self.radius_mm
    }

    /// Signed total turn of the arc in radians; positive bulges toward `+Z`.
    pub const fn turn_rad(self) -> f64 {
        self.turn_rad
    }

    /// Length of the arc along the developed mid-surface in millimetres.
    pub const fn arc_length_mm(self) -> f64 {
        self.arc_length_mm
    }

    /// Length of the straight run before the arc in millimetres.
    pub const fn first_run_mm(self) -> f64 {
        self.first_run_mm
    }

    /// Length of the straight run after the arc in millimetres.
    pub const fn second_run_mm(self) -> f64 {
        self.second_run_mm
    }

    /// Straight distance between the two ends of the developed mid-surface, in millimetres.
    pub const fn chord_mm(self) -> f64 {
        self.chord_mm
    }
}

impl PanelBend {
    /// Creates a wall bend with a positive start and radius and a turn inside one circle.
    pub fn wall(start: Length, angle: Degrees, radius: Length) -> Result<Self, BendError> {
        if !radius.is_positive() {
            return Err(BendError::RadiusNotPositive { radius });
        }
        if !start.is_positive() {
            return Err(BendError::StartNotPositive { start });
        }
        if !valid_turn(angle) {
            return Err(BendError::AngleOutOfRange { angle });
        }
        Ok(Self::Wall { start, angle, radius })
    }

    /// Creates an arc bend with a non-zero sagitta.
    pub fn arc(sagitta: Length) -> Result<Self, BendError> {
        if sagitta.is_zero() {
            return Err(BendError::SagittaZero);
        }
        Ok(Self::Arc { sagitta })
    }

    /// The wall record's parameters, or `None` for an arc.
    pub const fn wall_parts(self) -> Option<(Length, Degrees, Length)> {
        match self {
            Self::Wall { start, angle, radius } => Some((start, angle, radius)),
            Self::Arc { .. } => None,
        }
    }

    /// The arc record's sagitta, or `None` for a wall.
    pub const fn sagitta(self) -> Option<Length> {
        match self {
            Self::Arc { sagitta } => Some(sagitta),
            Self::Wall { .. } => None,
        }
    }

    /// Validates the record against a developed length and derives its numbers.
    ///
    /// The developed length is the panel's nominal length: it is preserved, so an arc that leaves
    /// no room or a sagitta deeper than a semicircle is a typed refusal.
    pub fn shape(self, developed_length: Length) -> Result<BendShape, BendError> {
        if !developed_length.is_positive() {
            let arc = self.arc_length_estimate();
            return Err(match self {
                Self::Wall { start, .. } => BendError::NoSecondRun { start, arc, length: developed_length },
                Self::Arc { sagitta } => BendError::ArcTooDeep {
                    sagitta: Length::from_micrometres(sagitta.micrometres().saturating_abs()),
                    length: developed_length,
                    max: Length::ZERO,
                },
            });
        }
        let length_mm = developed_length.millimetres_f64();
        match self {
            Self::Wall { start, angle, radius } => {
                if !radius.is_positive() {
                    return Err(BendError::RadiusNotPositive { radius });
                }
                if !start.is_positive() {
                    return Err(BendError::StartNotPositive { start });
                }
                if !valid_turn(angle) {
                    return Err(BendError::AngleOutOfRange { angle });
                }
                let turn_rad = angle.radians_f64();
                let radius_mm = radius.millimetres_f64();
                let arc_mm = radius_mm * turn_rad.abs();
                let first_mm = start.millimetres_f64();
                let second_mm = length_mm - first_mm - arc_mm;
                if second_mm <= MIN_RUN_MM {
                    return Err(BendError::NoSecondRun {
                        start,
                        arc: length_from_mm(arc_mm),
                        length: developed_length,
                    });
                }
                let sin = turn_rad.sin().abs();
                let cos = turn_rad.cos();
                let arc_end_x = first_mm + radius_mm * sin;
                let arc_end_z = turn_rad.signum() * radius_mm * (1.0 - cos);
                let end_x = arc_end_x + second_mm * cos;
                let end_z = arc_end_z + second_mm * turn_rad.sin();
                let chord_mm = (end_x * end_x + end_z * end_z).sqrt();
                Ok(BendShape {
                    radius_mm,
                    turn_rad,
                    arc_length_mm: arc_mm,
                    first_run_mm: first_mm,
                    second_run_mm: second_mm,
                    chord_mm,
                })
            }
            Self::Arc { sagitta } => {
                if sagitta.is_zero() {
                    return Err(BendError::SagittaZero);
                }
                let sagitta_mm = sagitta.millimetres_f64().abs();
                let limit_mm = length_mm / std::f64::consts::PI;
                if sagitta_mm >= limit_mm - MIN_RUN_MM {
                    return Err(BendError::ArcTooDeep {
                        sagitta: length_from_mm(sagitta_mm),
                        length: developed_length,
                        max: length_from_mm(limit_mm),
                    });
                }
                let half_angle = solve_arc_half_angle(sagitta_mm / length_mm);
                let radius_mm = length_mm / (2.0 * half_angle);
                let turn_rad = if sagitta.is_negative() { -2.0 * half_angle } else { 2.0 * half_angle };
                Ok(BendShape {
                    radius_mm,
                    turn_rad,
                    arc_length_mm: length_mm,
                    first_run_mm: 0.0,
                    second_run_mm: 0.0,
                    chord_mm: 2.0 * radius_mm * half_angle.sin(),
                })
            }
        }
    }

    /// The arc length alone, for an error sentence before a shape is known.
    fn arc_length_estimate(self) -> Length {
        match self {
            Self::Wall { radius, angle, .. } => length_from_mm(radius.millimetres_f64() * angle.radians_f64().abs()),
            Self::Arc { .. } => Length::ZERO,
        }
    }

    /// Builds the arc record and the developed length from K3's wall-arc parameters: the chord
    /// between its two ends and the sagitta of the bulge.
    pub fn arc_from_chord(chord: Length, sagitta: Length) -> Result<(Self, Length), BendError> {
        if sagitta.is_zero() {
            return Err(BendError::SagittaZero);
        }
        if !chord.is_positive() {
            return Err(BendError::StartNotPositive { start: chord });
        }
        let half_chord = chord.millimetres_f64() * 0.5;
        let sagitta_mm = sagitta.millimetres_f64().abs();
        if sagitta_mm >= half_chord {
            return Err(BendError::ArcTooDeep {
                sagitta: length_from_mm(sagitta_mm),
                length: chord,
                max: length_from_mm(half_chord),
            });
        }
        let radius = (half_chord * half_chord + sagitta_mm * sagitta_mm) / (2.0 * sagitta_mm);
        let half_angle = half_chord.atan2(radius - sagitta_mm);
        let developed_mm = 2.0 * radius * half_angle;
        let developed = length_from_mm(developed_mm);
        if !developed.is_positive() {
            return Err(BendError::StartNotPositive { start: chord });
        }
        Ok((Self::Arc { sagitta }, developed))
    }

    /// Builds the wall record and the developed length from K3's bent-wall parameters: the first
    /// straight run, the signed turn between the two directions, the radius and the second
    /// straight run.
    pub fn wall_from_runs(
        first: Length,
        angle: Degrees,
        radius: Length,
        second: Length,
    ) -> Result<(Self, Length), BendError> {
        let bend = Self::wall(first, angle, radius)?;
        if !second.is_positive() {
            let arc = length_from_mm(radius.millimetres_f64() * angle.radians_f64().abs());
            return Err(BendError::NoSecondRun { start: first, arc, length: Length::ZERO });
        }
        let arc_mm = radius.millimetres_f64() * angle.radians_f64().abs();
        let total_mm = first.millimetres_f64() + arc_mm + second.millimetres_f64();
        let developed = length_from_mm(total_mm);
        if !developed.is_positive() {
            return Err(BendError::StartNotPositive { start: first });
        }
        Ok((bend, developed))
    }
}

/// Whether a wall turn is inside one full circle and not zero.
fn valid_turn(angle: Degrees) -> bool {
    let millidegrees = angle.millidegrees();
    millidegrees != 0 && (-MAX_BEND_MILLIDEGREES..=MAX_BEND_MILLIDEGREES).contains(&millidegrees)
}

/// Converts a non-negative millimetre measure to a length, or zero when it overflows the type.
fn length_from_mm(value: f64) -> Length {
    if value.is_finite() { Length::from_millimetres_f64(value).unwrap_or(Length::ZERO) } else { Length::ZERO }
}

/// Solves `(1 - cos θ) / (2 θ) = ratio` for the half-angle θ in `(0, π)` by bisection.
///
/// The left side is strictly increasing on `(0, π]` from `0` to `1 / π`, so a ratio below that
/// limit has exactly one root.
fn solve_arc_half_angle(ratio: f64) -> f64 {
    let mut low = 0.0_f64;
    let mut high = std::f64::consts::PI;
    for _ in 0..64 {
        let middle = 0.5 * (low + high);
        let value = (1.0 - middle.cos()) / (2.0 * middle);
        if value < ratio {
            low = middle;
        } else {
            high = middle;
        }
    }
    0.5 * (low + high)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::{Id, Panel, PanelNominalSize, Placement};
    use std::f64::consts::PI;

    fn millimetres(value: i64) -> Length {
        Length::from_millimetres(value).expect("a length")
    }

    #[test]
    fn k3_bent_wall_keeps_its_developed_length() {
        let (bend, developed) = PanelBend::wall_from_runs(
            millimetres(300),
            Degrees::from_millidegrees(90_000),
            millimetres(200),
            millimetres(414),
        )
        .expect("K3's bent wall");
        let shape = bend.shape(developed).expect("the wall fits its developed length");
        assert_eq!(shape.first_run_mm(), 300.0);
        assert!((shape.arc_length_mm() - 200.0 * PI / 2.0).abs() < 0.01);
        assert_eq!(shape.radius_mm(), 200.0);
        assert!((shape.turn_rad() - PI / 2.0).abs() < 1e-9);
        assert!((shape.second_run_mm() - 414.0).abs() < 0.01);
        let total = shape.first_run_mm() + shape.arc_length_mm() + shape.second_run_mm();
        assert!((total - developed.millimetres_f64()).abs() < 1e-6, "the developed length is the flat panel's");
        let expected = 300_000.0 + 200_000.0 * PI / 2.0 + 414_000.0;
        assert!(
            (developed.micrometres() as f64 - expected).abs() < 1.0,
            "the runs and the arc total to the micrometre"
        );
    }

    #[test]
    fn k3_wall_arc_keeps_the_sagitta_and_the_developed_length() {
        let (bend, developed) = PanelBend::arc_from_chord(millimetres(800), millimetres(150)).expect("a wall arc");
        let shape = bend.shape(developed).expect("the arc fits");
        assert_eq!(bend.sagitta(), Some(millimetres(150)));
        assert!((shape.chord_mm() - 800.0).abs() < 0.01, "the chord comes back: {}", shape.chord_mm());
        assert!((shape.arc_length_mm() - developed.millimetres_f64()).abs() < 1e-9);
        let radius: f64 = (400.0 * 400.0 + 150.0 * 150.0) / (2.0 * 150.0);
        let expected = 2.0 * radius * (400.0_f64 / radius).asin();
        assert!((developed.millimetres_f64() - expected).abs() < 0.01, "the arc length follows K3's formula");
        assert!(shape.turn_rad() > 0.0, "a positive sagitta bulges toward +Z");
        let negative = PanelBend::arc(Length::from_micrometres(-150_000)).expect("a negative sagitta");
        let neg_shape = negative.shape(developed).expect("fits");
        assert!(neg_shape.turn_rad() < 0.0);
        assert!((neg_shape.chord_mm() - shape.chord_mm()).abs() < 1e-9);
    }

    #[test]
    fn an_impossible_bend_is_a_named_refusal() {
        assert!(matches!(
            PanelBend::wall(millimetres(0), Degrees::from_millidegrees(90_000), millimetres(100)),
            Err(BendError::StartNotPositive { .. })
        ));
        assert!(matches!(
            PanelBend::wall(millimetres(100), Degrees::from_millidegrees(90_000), millimetres(0)),
            Err(BendError::RadiusNotPositive { .. })
        ));
        assert!(matches!(
            PanelBend::wall(millimetres(100), Degrees::ZERO, millimetres(100)),
            Err(BendError::AngleOutOfRange { .. })
        ));
        assert!(matches!(
            PanelBend::wall(millimetres(100), Degrees::from_millidegrees(360_000), millimetres(100)),
            Err(BendError::AngleOutOfRange { .. })
        ));
        assert!(matches!(PanelBend::arc(Length::ZERO), Err(BendError::SagittaZero)));

        let bend =
            PanelBend::wall(millimetres(300), Degrees::from_millidegrees(90_000), millimetres(100)).expect("valid");
        let error = bend.shape(millimetres(400)).expect_err("no room for the second run");
        assert!(matches!(error, BendError::NoSecondRun { .. }), "{error}");
        assert!(error.to_string().contains("leave no room"), "{error}");

        // The deepest arc of a developed length L is a semicircle, sagitta L / pi.
        let deep = PanelBend::arc(millimetres(320)).expect("valid sagitta");
        let error = deep.shape(millimetres(1000)).expect_err("320 mm is deeper than 1000 / pi");
        assert!(matches!(error, BendError::ArcTooDeep { .. }), "{error}");
        assert!(error.to_string().contains("too deep"), "{error}");
        let fine = PanelBend::arc(millimetres(300)).expect("valid sagitta");
        let shape = fine.shape(millimetres(1000)).expect("300 mm fits under 1000 / pi");
        assert_eq!(shape.arc_length_mm(), 1000.0);
    }

    #[test]
    fn a_bend_round_trips_through_the_panel_wire() {
        let size = PanelNominalSize::new(millimetres(1000), millimetres(500)).expect("size");
        let mut panel = Panel::new(Id::new(2).expect("id"), "Bent", size, None, millimetres(18), Placement::IDENTITY)
            .expect("panel");
        assert!(panel.bend().is_none());
        let bend =
            PanelBend::wall(millimetres(300), Degrees::from_millidegrees(90_000), millimetres(150)).expect("bend");
        bend.shape(size.length()).expect("fits the panel");
        panel.set_bend(Some(bend));
        let text = serde_json::to_string(&panel).expect("serialize panel");
        assert!(text.contains("\"bend\":{\"kind\":\"wall\""), "{text}");
        let decoded: Panel = serde_json::from_str(&text).expect("deserialize panel");
        assert_eq!(decoded.bend(), Some(bend));

        let bad = text.replace("\"radius\":150000", "\"radius\":900000");
        assert_ne!(bad, text);
        let error = serde_json::from_str::<Panel>(&bad).expect_err("the bend overruns the length");
        assert!(error.to_string().contains("leave no room"), "{error}");
    }
}
