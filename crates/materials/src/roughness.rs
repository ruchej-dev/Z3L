//! The procedural variation of a surface's roughness.
//!
//! A real board, a brushed metal or a painted wall is not equally rough everywhere: the sheen shifts
//! in pores, along grain and across the brushed lines. The library stores the one base roughness and,
//! when a material names one, a pattern, a strength and the physical size of its cells; the tracer
//! derives the value per hit from a procedural noise at the surface's world position (ADR 0305).
//!
//! No picture is needed for this channel: a roughness map would be a second decor, and the renderer
//! already knows how to evaluate a cheap value noise in the shading frame.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use units::Length;

use crate::material::MaterialError;

/// The smallest cell one procedural roughness pattern may span: one millimetre.
pub const MIN_NOISE_SCALE: Length = Length::from_micrometres(1_000);

/// The largest cell one procedural roughness pattern may span: ten metres.
pub const MAX_NOISE_SCALE: Length = Length::from_micrometres(10_000_000);

/// Which procedural noise a roughness variation is built from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoughnessPattern {
    /// Fine isotropic grain: paint, plastic, lacquer.
    #[default]
    Fine,
    /// Long parallel lines: brushed or anodised metal.
    Brushed,
    /// Elongated strands along the board's grain: wood and laminate.
    Grain,
    /// Small round pits: paper, wallpaper, a cast surface.
    Pores,
    /// Broad soft patches: a matte wall, a ceiling, frosted glass.
    Cloud,
}

/// The procedural variation of a base's roughness.
///
/// `strength` is the share of the base roughness the noise moves it by, `0..=1`: a concrete board of
/// roughness `0.8` with strength `0.2` shades between `0.64` and `0.96` across the pattern. `scale`
/// is the physical size of one noise cell, in micrometres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoughnessNoise {
    pattern: RoughnessPattern,
    strength: f32,
    scale: Length,
}

impl RoughnessNoise {
    /// A variation with every channel stated, validated against the crate's ranges.
    pub fn new(pattern: RoughnessPattern, strength: f32, scale: Length) -> Result<Self, MaterialError> {
        if !strength.is_finite() || !(0.0..=1.0).contains(&strength) {
            return Err(MaterialError::Field {
                field: "roughness noise strength",
                value: strength,
                min: 0.0,
                max: 1.0,
            });
        }
        if scale < MIN_NOISE_SCALE || scale > MAX_NOISE_SCALE {
            return Err(MaterialError::LengthField {
                field: "roughness noise scale",
                value: scale.micrometres(),
                min: MIN_NOISE_SCALE.micrometres(),
                max: MAX_NOISE_SCALE.micrometres(),
            });
        }
        Ok(Self { pattern, strength, scale })
    }

    /// The shape of the noise.
    pub const fn pattern(&self) -> RoughnessPattern {
        self.pattern
    }

    /// The share of the base roughness the noise moves it by, `0..=1`.
    pub const fn strength(&self) -> f32 {
        self.strength
    }

    /// The physical size of one noise cell.
    pub const fn scale(&self) -> Length {
        self.scale
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn a_scale_refusal_speaks_the_micrometres_the_wire_carries() {
        let refusal = RoughnessNoise::new(RoughnessPattern::Fine, 0.2, Length::from_micrometres(400))
            .expect_err("400 um is below the one millimetre minimum");
        assert!(
            matches!(
                refusal,
                MaterialError::LengthField { field: "roughness noise scale", value: 400, min: 1_000, max: 10_000_000 }
            ),
            "{refusal:?}"
        );
        let text = refusal.to_string();
        assert!(text.contains("400 µm"), "the value carries its unit: {text}");
        assert!(text.contains("1000..=10000000 µm"), "and so do both bounds: {text}");
    }
}
