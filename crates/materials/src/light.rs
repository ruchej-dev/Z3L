//! The Light asset: an emission-only render material and the controls a tracer reads for it.
//!
//! A lamp in a scene is a light node (the document's own `LightSpec`, ADR 0036); a Light **material**
//! is an asset a workshop assigns to a panel or an object that emits light (ADR 0319). The type is
//! chosen at creation and never switched from a Surface.
//!
//! The controls are the ones a tracer reads and nothing else:
//!
//! - a colour, linear RGB, **or** a blackbody temperature in kelvin — one field at a time; a
//!   temperature becomes linear RGB through [`kelvin_rgb`] before it leaves the library;
//! - an intensity multiplier on the emitted radiance, `0..=1000`;
//! - an optional emission mask picture beside the library: white emits, black hides, and the mask's
//!   colour multiplies the emission (a glass front with a black emblem stops emitting where it is
//!   printed);
//! - a directionality `0..=1` — `0` is a diffuser emitting equally in every direction of its side,
//!   `1` is a column; the emitted radiance toward a direction is `((n+2)/2) cos^n` of the angle from
//!   the face normal with `n = 4·spread/(1−spread)`, so the total power stays the same as the beam
//!   narrows;
//! - a near fade: at a distance below the start nothing is cast, past the end the illumination is
//!   untouched, and between the two a smooth ramp removes the hot spot close to a light; the far
//!   inverse-square falloff is never changed;
//! - whether the emitter is two-sided: single-sided (the default) emits from the side its normal
//!   faces, two-sided from both.
//!
//! Every number is validated where it is built and a refusal names the field and the range, the way
//! [`crate::Base`] does.

use units::Length;

use crate::material::{MAX_EMISSION_STRENGTH, MAX_PICTURE_CHARS, MaterialError};

/// The lowest blackbody temperature a Light may name, in kelvin.
///
/// The Planckian-locus fit behind [`kelvin_rgb`] is published for 1667 K to 25000 K; the range is
/// rounded inward so every accepted temperature is one the approximation actually covers.
pub const MIN_TEMPERATURE: f32 = 1700.0;

/// The highest blackbody temperature a Light may name, in kelvin.
pub const MAX_TEMPERATURE: f32 = 25_000.0;

/// The longest near fade distance a Light may name: ten metres.
///
/// A fade longer than a room is a number that describes no picture; the record refuses it.
pub const MAX_NEAR_FADE: Length = Length::from_micrometres(10_000_000);

/// The directionality at which the beam becomes the column the shader clamps it to.
///
/// `n = 4·spread/(1−spread)`, so `spread = 1` is unbounded; the exponent stops at this value
/// instead, whose half-width is about two degrees.
pub const MAX_BEAM_EXPONENT: f32 = 4000.0;

/// How a Light names its emission colour: a linear RGB colour or a blackbody temperature.
///
/// "Colour or temperature, one field at a time" (ADR 0319): the mode is the value itself, so a
/// record cannot carry two disagreeing colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LightColour {
    /// A linear RGB colour inside `0..=1` on each channel.
    Colour([f32; 3]),
    /// A blackbody temperature in kelvin, [`MIN_TEMPERATURE`]`..=`[`MAX_TEMPERATURE`].
    Temperature(f32),
}

impl LightColour {
    /// The linear RGB colour this mode emits: the stored colour, or the temperature converted once.
    pub fn linear(self) -> [f32; 3] {
        match self {
            Self::Colour(colour) => colour,
            Self::Temperature(kelvin) => kelvin_rgb(kelvin),
        }
    }

    /// The stored RGB colour, when the Light names one.
    pub const fn colour(self) -> Option<[f32; 3]> {
        match self {
            Self::Colour(colour) => Some(colour),
            Self::Temperature(_) => None,
        }
    }

    /// The blackbody temperature in kelvin, when the Light names one.
    pub const fn kelvin(self) -> Option<f32> {
        match self {
            Self::Colour(_) => None,
            Self::Temperature(kelvin) => Some(kelvin),
        }
    }

    /// Whether this is the temperature mode.
    pub const fn is_temperature(self) -> bool {
        matches!(self, Self::Temperature(_))
    }
}

/// The linear RGB colour of a blackbody at `kelvin`, normalised so its brightest channel is one.
///
/// The chromaticity follows Kim et al.'s cubic approximation of the Planckian locus in CIE 1931
/// `xy` (the fit published for 1667 K to 25000 K), is taken to XYZ with `Y = 1`, and is converted
/// to linear sRGB with the standard matrix; negative channels clamp to zero and the result is
/// scaled so `max(r, g, b) = 1`. So 6500 K is a near-white, 2700 K a warm lamp and 10000 K a blue
/// sky. A value outside the accepted range is clamped to its end rather than refused here — the
/// record is where [`MIN_TEMPERATURE`] and [`MAX_TEMPERATURE`] refuse it.
pub fn kelvin_rgb(kelvin: f32) -> [f32; 3] {
    let temperature = if kelvin.is_finite() { kelvin.clamp(MIN_TEMPERATURE, MAX_TEMPERATURE) } else { 6500.0 };
    let t = f64::from(temperature);
    let x = if t <= 4000.0 {
        -0.2661239e9 / (t * t * t) - 0.2343589e6 / (t * t) + 0.8776956e3 / t + 0.179910
    } else {
        -3.0258469e9 / (t * t * t) + 2.1070379e6 / (t * t) + 0.2226347e3 / t + 0.240390
    };
    let y = if t <= 2222.0 {
        -1.1063814 * x * x * x - 1.34811020 * x * x + 2.18555832 * x - 0.20219683
    } else if t <= 4000.0 {
        -0.9549476 * x * x * x - 1.37418593 * x * x + 2.09137015 * x - 0.16748867
    } else {
        3.0817580 * x * x * x - 5.87338670 * x * x + 3.75112997 * x - 0.37001483
    };
    let (big_x, big_y, big_z) = (x / y, 1.0, (1.0 - x - y) / y);
    let red = 3.2406 * big_x - 1.5372 * big_y - 0.4986 * big_z;
    let green = -0.9689 * big_x + 1.8758 * big_y + 0.0415 * big_z;
    let blue = 0.0557 * big_x - 0.2040 * big_y + 1.0570 * big_z;
    let channels = [red.max(0.0), green.max(0.0), blue.max(0.0)];
    let peak = channels.iter().copied().fold(0.0f64, f64::max);
    let peak = if peak > 0.0 && peak.is_finite() { peak } else { 1.0 };
    [(channels[0] / peak) as f32, (channels[1] / peak) as f32, (channels[2] / peak) as f32]
}

/// The beam exponent an emitter of `spread` directionality has: `4·spread/(1−spread)` capped at
/// [`MAX_BEAM_EXPONENT`], `0` for a plain diffuser.
///
/// The shader transcribes this same formula where it weights an emitter's radiance; the Rust value
/// is what the tests and the report read.
pub fn beam_exponent(spread: f32) -> f32 {
    if !spread.is_finite() || spread <= 0.0 {
        return 0.0;
    }
    let clamped = spread.min(1.0);
    let raw = 4.0 * clamped / (1.0 - clamped).max(1.0 / MAX_BEAM_EXPONENT);
    raw.min(MAX_BEAM_EXPONENT)
}

/// The emission controls of a Light asset: colour or temperature, intensity, mask, directionality,
/// near fade and whether it emits from both sides (ADR 0319).
#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    colour: LightColour,
    intensity: f32,
    mask: Option<String>,
    spread: f32,
    near_fade: [Length; 2],
    two_sided: bool,
}

impl Light {
    /// A Light emitting `colour` (linear RGB, `0..=1` per channel) at `intensity` (`0..=1000`).
    ///
    /// It starts a plain diffuser: no mask, directionality zero, no near fade and single-sided.
    pub fn colour(colour: [f32; 3], intensity: f32) -> Result<Self, MaterialError> {
        for component in colour {
            if !component.is_finite() || !(0.0..=1.0).contains(&component) {
                return Err(MaterialError::Field { field: "light colour", value: component, min: 0.0, max: 1.0 });
            }
        }
        Ok(Self {
            colour: LightColour::Colour(colour),
            intensity: intensity_of(intensity)?,
            mask: None,
            spread: 0.0,
            near_fade: [Length::ZERO; 2],
            two_sided: false,
        })
    }

    /// A Light at a blackbody temperature in kelvin, `1700..=25000`, at `intensity` `0..=1000`.
    pub fn temperature(kelvin: f32, intensity: f32) -> Result<Self, MaterialError> {
        if !kelvin.is_finite() || !(MIN_TEMPERATURE..=MAX_TEMPERATURE).contains(&kelvin) {
            return Err(MaterialError::Field {
                field: "light temperature",
                value: kelvin,
                min: MIN_TEMPERATURE,
                max: MAX_TEMPERATURE,
            });
        }
        Ok(Self {
            colour: LightColour::Temperature(kelvin),
            intensity: intensity_of(intensity)?,
            mask: None,
            spread: 0.0,
            near_fade: [Length::ZERO; 2],
            two_sided: false,
        })
    }

    /// The default a new Light asset starts as: a warm white (`1, 0.9, 0.75`) at intensity 5.
    pub fn warm() -> Self {
        Self {
            colour: LightColour::Colour([1.0, 0.9, 0.75]),
            intensity: DEFAULT_INTENSITY,
            mask: None,
            spread: 0.0,
            near_fade: [Length::ZERO; 2],
            two_sided: false,
        }
    }

    /// The same Light with another colour or temperature, one field at a time.
    pub fn with_colour(mut self, colour: LightColour) -> Result<Self, MaterialError> {
        self.colour = match colour {
            LightColour::Colour(rgb) => Self::colour(rgb, self.intensity)?.colour,
            LightColour::Temperature(kelvin) => Self::temperature(kelvin, self.intensity)?.colour,
        };
        Ok(self)
    }

    /// The same Light at another intensity, `0..=1000`.
    pub fn with_intensity(mut self, intensity: f32) -> Result<Self, MaterialError> {
        self.intensity = intensity_of(intensity)?;
        Ok(self)
    }

    /// The same Light masked by the picture at `picture` (a path relative to the library), or with
    /// no mask when `picture` is `None` or blank.
    pub fn with_mask(mut self, picture: Option<impl Into<String>>) -> Result<Self, MaterialError> {
        self.mask = match picture {
            Some(picture) => Some(mask_path(picture.into())?),
            None => None,
        };
        Ok(self)
    }

    /// The same Light with another directionality, `0..=1`: `0` a diffuser, `1` a column.
    pub fn with_spread(mut self, spread: f32) -> Result<Self, MaterialError> {
        if !spread.is_finite() || !(0.0..=1.0).contains(&spread) {
            return Err(MaterialError::Field { field: "light directionality", value: spread, min: 0.0, max: 1.0 });
        }
        self.spread = spread;
        Ok(self)
    }

    /// The same Light with a near fade from `start` to `end`, both in `0..=10 m` of the emitter and
    /// `start <= end`; both zero is no fade.
    pub fn with_near_fade(mut self, start: Length, end: Length) -> Result<Self, MaterialError> {
        for distance in [start, end] {
            if distance.is_negative() || distance > MAX_NEAR_FADE {
                return Err(MaterialError::NearFade { start, end });
            }
        }
        if end < start {
            return Err(MaterialError::NearFade { start, end });
        }
        self.near_fade = [start, end];
        Ok(self)
    }

    /// The same Light emitting from both sides of its faces when `two_sided` is true.
    pub const fn with_two_sided(mut self, two_sided: bool) -> Self {
        self.two_sided = two_sided;
        self
    }

    /// How the Light names its colour: a linear RGB colour or a blackbody temperature.
    pub const fn colour_mode(&self) -> LightColour {
        self.colour
    }

    /// The linear RGB colour the Light emits: the stored colour, or the temperature converted once.
    pub fn linear_colour(&self) -> [f32; 3] {
        self.colour.linear()
    }

    /// The multiplier on the emitted radiance, `0..=1000`.
    pub const fn intensity(&self) -> f32 {
        self.intensity
    }

    /// The emission mask picture, relative to the library's folder, when the Light names one.
    pub fn mask(&self) -> Option<&str> {
        self.mask.as_deref()
    }

    /// The directionality, `0..=1`.
    pub const fn spread(&self) -> f32 {
        self.spread
    }

    /// The beam exponent the directionality stands for, as the shader computes it.
    pub fn beam_exponent(&self) -> f32 {
        beam_exponent(self.spread)
    }

    /// The near fade's start and end distances, both zero when the Light casts no fade.
    pub const fn near_fade(&self) -> [Length; 2] {
        self.near_fade
    }

    /// Whether the Light emits from both sides of its faces.
    pub const fn two_sided(&self) -> bool {
        self.two_sided
    }
}

/// The intensity a new Light defaults to in the material window.
pub const DEFAULT_INTENSITY: f32 = 5.0;

/// A validated intensity: finite and inside `0..=MAX_EMISSION_STRENGTH`.
fn intensity_of(intensity: f32) -> Result<f32, MaterialError> {
    if intensity.is_finite() && (0.0..=MAX_EMISSION_STRENGTH).contains(&intensity) {
        Ok(intensity)
    } else {
        Err(MaterialError::Field { field: "light intensity", value: intensity, min: 0.0, max: MAX_EMISSION_STRENGTH })
    }
}

/// A validated emission mask path: a relative path inside the library's folder, the rule a decor
/// picture and a normal map already follow.
fn mask_path(picture: String) -> Result<String, MaterialError> {
    let trimmed = picture.trim();
    if trimmed.is_empty() {
        return Err(MaterialError::MaskEmpty);
    }
    if trimmed.chars().count() > MAX_PICTURE_CHARS {
        return Err(MaterialError::MaskTooLong { picture });
    }
    let path = std::path::Path::new(trimmed);
    if path.is_absolute()
        || path.components().any(|part| !matches!(part, std::path::Component::Normal(_) | std::path::Component::CurDir))
    {
        return Err(MaterialError::MaskOutside { picture });
    }
    Ok(trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn light_clone(light: &Light) -> Light {
        light.clone()
    }

    #[test]
    fn a_temperature_maps_to_the_expected_linear_rgb() {
        let white = kelvin_rgb(6500.0);
        assert!(white.iter().all(|channel| *channel > 0.9), "6500 K is a near white: {white:?}");
        assert!((white[0] - white[2]).abs() < 0.1, "and no strong tint: {white:?}");
        let warm = kelvin_rgb(2700.0);
        assert!(warm[0] > 0.95 && warm[1] < 0.6 && warm[2] < 0.25, "2700 K is a warm lamp: {warm:?}");
        let sky = kelvin_rgb(10_000.0);
        assert!(sky[2] >= sky[1] && sky[1] > sky[0], "10000 K is a blue sky: {sky:?}");
        let peak = |rgb: [f32; 3]| rgb.iter().copied().fold(0.0f32, f32::max);
        for kelvin in [1700.0, 2700.0, 4000.0, 6500.0, 10_000.0, 25_000.0] {
            let rgb = kelvin_rgb(kelvin);
            assert!((peak(rgb) - 1.0).abs() < 1.0e-4, "{kelvin} K is normalised: {rgb:?}");
            assert!(rgb.iter().all(|channel| (0.0..=1.0).contains(channel)), "{kelvin} K: {rgb:?}");
        }
    }

    #[test]
    fn a_light_names_one_colour_mode_and_refuses_a_range_by_field() {
        let warm = Light::colour([1.0, 0.8, 0.6], 4.0).expect("a light");
        assert_eq!(warm.colour_mode(), LightColour::Colour([1.0, 0.8, 0.6]));
        assert_eq!(warm.linear_colour(), [1.0, 0.8, 0.6]);
        let lamp = warm.clone().with_colour(LightColour::Temperature(3000.0)).expect("a temperature");
        assert_eq!(lamp.colour_mode(), LightColour::Temperature(3000.0));
        assert_eq!(lamp.linear_colour(), kelvin_rgb(3000.0), "the temperature becomes one linear colour");
        assert_eq!(lamp.colour_mode().kelvin(), Some(3000.0));
        assert_eq!(lamp.colour_mode().colour(), None, "one mode at a time");
        let refusal = Light::temperature(900.0, 1.0).expect_err("too cool");
        assert!(matches!(refusal, MaterialError::Field { field: "light temperature", .. }), "{refusal}");
        let refusal = Light::colour([0.5, 1.4, 0.5], 1.0).expect_err("a channel past one");
        assert!(matches!(refusal, MaterialError::Field { field: "light colour", .. }), "{refusal}");
        let refusal = light_clone(&warm).with_intensity(-1.0).expect_err("a negative intensity");
        assert!(matches!(refusal, MaterialError::Field { field: "light intensity", .. }), "{refusal}");
    }

    #[test]
    fn a_mask_is_a_relative_picture_and_a_near_fade_is_ordered() {
        let light = Light::warm().with_mask(Some("textures/emblem.png")).expect("a mask");
        assert_eq!(light.mask(), Some("textures/emblem.png"));
        assert!(Light::warm().with_mask(Some("  ")).is_err(), "a blank mask is refused");
        assert!(Light::warm().with_mask(Some("../outside.png")).is_err(), "and a path outside the library");
        let mm = |value: i64| Length::from_millimetres(value).expect("a length");
        let faded = Light::warm().with_near_fade(mm(20), mm(200)).expect("a fade");
        assert_eq!(faded.near_fade(), [mm(20), mm(200)]);
        let refusal = Light::warm().with_near_fade(mm(200), mm(20)).expect_err("an end before its start");
        assert!(matches!(refusal, MaterialError::NearFade { .. }), "{refusal}");
        assert!(Light::warm().with_near_fade(mm(-1), mm(0)).is_err(), "a negative distance");
        let spread = Light::warm().with_spread(0.75).expect("a directionality");
        assert!((spread.beam_exponent() - 12.0).abs() < 1.0e-4, "0.75 is n = 3·4: {}", spread.beam_exponent());
        assert_eq!(Light::warm().beam_exponent(), 0.0, "a diffuser has no beam");
        assert_eq!(Light::warm().with_spread(1.0).expect("a column").beam_exponent(), MAX_BEAM_EXPONENT);
        assert!(Light::warm().with_spread(1.1).is_err(), "past one is refused");
        let two = Light::warm().with_two_sided(true);
        assert!(two.two_sided());
        assert!(!light.two_sided());
    }
}
