//! The render's global fog/haze volume (Y72): one homogeneous participating medium, single
//! scattering only, sampled by a fixed small number of stratified steps along the camera ray.
//!
//! The medium is air only: extinction `density` (1/m), scattering albedo `color` and an artistic
//! `brightness` multiplier on the in-scattered radiance. Direct light comes from the sun/key and
//! point lamps, with the existing glass-aware shadow transmittance so a shaft through a window is
//! attenuated by Fresnel and Beer–Lambert absorption exactly as the surface direct light is.
//!
//! Units: the document and uniform state extinction in `1/m` (matching the UI and validation
//! ranges), while every path length in the renderer is in millimetres. The CPU helpers and the
//! shader's volume block convert extinction once to `1/mm` before multiplying by a millimetre
//! distance, so a default 0.05 `1/m` haze over a 3000 mm room has optical depth 0.15 and
//! transmittance `exp(-0.15) ≈ 0.861` rather than an opaque wall.
//!
//! The first version is deliberately cheap and deterministic: [`VOLUME_STEPS`] fixed steps per
//! camera sample, analytic homogeneous transmittance over each step, jitter from the existing
//! sampler, and no multiple scattering. The module also names the extension points a later task
//! can grow without changing the MVP contract:
//!
//! - **Height falloff** — a density profile `density_at_height(y)` scaling extinction per sample.
//! - **Bounded volume box** — clipping the camera and shadow intervals to an AABB; the integral
//!   already takes a finite distance and per-step positions.
//! - **Multiple scattering** — a second-order term, ambient estimate or precomputed lookup.
//! - **Denoise** — a split volume channel or variance guide; [`inscatter`] stays a separate addend
//!   so the estimator can be split out later.
//!
//! Refuses: a non-finite or out-of-range parameter is a [`crate::FinalError::Volume`] naming the
//! field and its bounds, never a silent clamp. The default is OFF, so every existing scene and
//! render stays byte-for-byte unchanged.

use crate::FinalError;

/// The lowest extinction coefficient, `1/m`: off.
pub const MIN_DENSITY: f32 = 0.0;
/// The highest extinction coefficient, `1/m`.
pub const MAX_DENSITY: f32 = 2.0;
/// The default extinction coefficient, `1/m`: a light haze in a room.
pub const DEFAULT_DENSITY: f32 = 0.05;
/// The lowest in-scatter brightness multiplier.
pub const MIN_BRIGHTNESS: f32 = 0.0;
/// The highest in-scatter brightness multiplier.
pub const MAX_BRIGHTNESS: f32 = 4.0;
/// The default in-scatter brightness multiplier.
pub const DEFAULT_BRIGHTNESS: f32 = 1.0;
/// The most backward-scattering anisotropy (Henyey–Greenstein `g`).
pub const MIN_ANISOTROPY: f32 = -0.9;
/// The most forward-scattering anisotropy (Henyey–Greenstein `g`).
pub const MAX_ANISOTROPY: f32 = 0.9;
/// The default anisotropy: isotropic haze.
pub const DEFAULT_ANISOTROPY: f32 = 0.0;
/// The fixed number of stratified samples along one camera ray.
pub const VOLUME_STEPS: u32 = 4;
/// The longest camera segment the global medium integrates, in millimetres (100 m), so an escaped
/// ray has a finite integral instead of an infinite haze.
pub const MAX_VOLUME_DISTANCE_MM: f32 = 100_000.0;

/// The render's global fog/haze volume (Y72). Off by default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volume {
    enabled: bool,
    density: f32,
    color: [f32; 3],
    brightness: f32,
    anisotropy: f32,
}

impl Default for Volume {
    fn default() -> Self {
        Self {
            enabled: false,
            density: DEFAULT_DENSITY,
            color: [1.0; 3],
            brightness: DEFAULT_BRIGHTNESS,
            anisotropy: DEFAULT_ANISOTROPY,
        }
    }
}

impl Volume {
    /// Builds a volume after checking every number against its range.
    pub fn new(
        enabled: bool,
        density: f32,
        color: [f32; 3],
        brightness: f32,
        anisotropy: f32,
    ) -> Result<Self, FinalError> {
        let volume = Self { enabled, density, color, brightness, anisotropy };
        volume.validate()?;
        Ok(volume)
    }

    /// Checks every field; an invalid value is named rather than clamped.
    pub fn validate(&self) -> Result<(), FinalError> {
        check_range("density", self.density, MIN_DENSITY, MAX_DENSITY)?;
        check_range("brightness", self.brightness, MIN_BRIGHTNESS, MAX_BRIGHTNESS)?;
        check_range("anisotropy", self.anisotropy, MIN_ANISOTROPY, MAX_ANISOTROPY)?;
        for (channel, value) in ["red", "green", "blue"].into_iter().zip(self.color) {
            check_range("colour", value, 0.0, 1.0).map_err(|error| match error {
                FinalError::Volume { field: _, value, min, max } => FinalError::Volume {
                    field: match channel {
                        "red" => "colour.red",
                        "green" => "colour.green",
                        _ => "colour.blue",
                    },
                    value,
                    min,
                    max,
                },
                other => other,
            })?;
        }
        Ok(())
    }

    /// Whether the volume is enabled.
    pub const fn enabled(&self) -> bool {
        self.enabled
    }

    /// The extinction coefficient in `1/m`.
    pub const fn density(&self) -> f32 {
        self.density
    }

    /// The linear RGB scattering albedo.
    pub const fn color(&self) -> [f32; 3] {
        self.color
    }

    /// The in-scatter brightness multiplier.
    pub const fn brightness(&self) -> f32 {
        self.brightness
    }

    /// The Henyey–Greenstein anisotropy `g`.
    pub const fn anisotropy(&self) -> f32 {
        self.anisotropy
    }

    /// The two uniform words the shader reads: `(enabled, density, brightness, anisotropy)` and
    /// `(colour.r, colour.g, colour.b, unused)`.
    pub(crate) fn uniform(&self) -> ([f32; 4], [f32; 4]) {
        (
            [if self.enabled { 1.0 } else { 0.0 }, self.density, self.brightness, self.anisotropy],
            [self.color[0], self.color[1], self.color[2], 0.0],
        )
    }
}

/// Converts an extinction coefficient from `1/m` (the setting and uniform unit) to `1/mm` (the
/// renderer's millimetre path-length unit) once, before it multiplies a distance.
fn extinction_per_millimetre(extinction: f32) -> f32 {
    extinction * 1.0e-3
}

/// Checks one named field inside its inclusive range.
fn check_range(field: &'static str, value: f32, min: f32, max: f32) -> Result<(), FinalError> {
    if !value.is_finite() || !(min..=max).contains(&value) {
        return Err(FinalError::Volume { field, value, min, max });
    }
    Ok(())
}

/// The Henyey–Greenstein phase function at `cosine` between the outgoing and incoming directions.
///
/// `g = 0` is isotropic (`1 / 4π`); positive `g` scatters forward. The WGSL shader transcribes
/// this same expression, and the CPU tests check its normalization over the sphere.
pub fn phase(cosine: f32, anisotropy: f32) -> f32 {
    let cos = if cosine.is_finite() { cosine.clamp(-1.0, 1.0) } else { 0.0 };
    let g = if anisotropy.is_finite() { anisotropy.clamp(MIN_ANISOTROPY, MAX_ANISOTROPY) } else { 0.0 };
    let denominator = 1.0 + g * g - 2.0 * g * cos;
    if !denominator.is_finite() || denominator <= 0.0 {
        return 0.0;
    }
    (1.0 - g * g) / (4.0 * core::f32::consts::PI * denominator * denominator.sqrt())
}

/// The analytic homogeneous transmittance `exp(-σ d)` over `distance` millimetres, with
/// `extinction` given in `1/m` and converted once to `1/mm`.
pub fn transmittance(extinction: f32, distance: f32) -> f32 {
    if !extinction.is_finite() || extinction <= 0.0 || !distance.is_finite() || distance <= 0.0 {
        return 1.0;
    }
    (-extinction_per_millimetre(extinction) * distance).exp()
}

/// The analytic extinction-weighted length of the interval `[start, end]` in millimetres:
/// `∫ exp(-σ t) dt = exp(-σ start) (1 - exp(-σ span)) / σ`, with a stable small-`σ span` branch
/// and the `σ = 0` limit `span`. `extinction` is in `1/m` and is converted once to `1/mm` so the
/// weight is in millimetres; the shader writes the same formula with `σ` already per millimetre.
pub fn step_weight(extinction: f32, start: f32, end: f32) -> f32 {
    let span = (end - start).max(0.0);
    if !span.is_finite() || !extinction.is_finite() || extinction <= 0.0 || start < 0.0 {
        return if span.is_finite() { span } else { 0.0 };
    }
    let sigma = extinction_per_millimetre(extinction);
    let decay = (-sigma * start).exp();
    let optical = sigma * span;
    if optical < 1.0e-3 {
        return decay * span * (1.0 - 0.5 * optical + optical * optical / 6.0);
    }
    decay * (1.0 - (-optical).exp()) / sigma
}

/// One step's single-scattered radiance: extinction weight (millimetres) × scattering coefficient
/// (`1/mm`, converted from an `extinction` in `1/m`) × brightness × phase × incident light, so the
/// product of weight and coefficient is the dimensionless optical depth. Kept as a separate addend
/// (the extension point for a volume split channel or a denoise guide) and mirrored by the shader.
pub fn inscatter(
    weight: f32,
    extinction: f32,
    color: [f32; 3],
    brightness: f32,
    phase_value: f32,
    light: [f32; 3],
) -> [f32; 3] {
    let scale = weight * extinction_per_millimetre(extinction) * brightness * phase_value;
    if !scale.is_finite() || scale <= 0.0 {
        return [0.0; 3];
    }
    let mut out = [0.0f32; 3];
    for channel in 0..3 {
        let value = scale * color[channel] * light[channel];
        out[channel] = if value.is_finite() { value.max(0.0) } else { 0.0 };
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn the_volume_defaults_off_and_refuses_out_of_range_fields_by_name() {
        let volume = Volume::default();
        assert!(!volume.enabled());
        assert_eq!(volume.density(), DEFAULT_DENSITY);
        assert_eq!(volume.color(), [1.0; 3]);
        assert_eq!(volume.brightness(), DEFAULT_BRIGHTNESS);
        assert_eq!(volume.anisotropy(), DEFAULT_ANISOTROPY);
        assert_eq!(volume.validate(), Ok(()));
        assert_eq!(volume.uniform(), ([0.0, 0.05, 1.0, 0.0], [1.0, 1.0, 1.0, 0.0]));

        for (field, volume) in [
            ("density", Volume { density: -0.01, ..volume }),
            ("density", Volume { density: MAX_DENSITY + 0.1, ..volume }),
            ("density", Volume { density: f32::NAN, ..volume }),
            ("brightness", Volume { brightness: -1.0, ..volume }),
            ("brightness", Volume { brightness: MAX_BRIGHTNESS + 0.1, ..volume }),
            ("anisotropy", Volume { anisotropy: MIN_ANISOTROPY - 0.01, ..volume }),
            ("anisotropy", Volume { anisotropy: MAX_ANISOTROPY + 0.01, ..volume }),
            ("colour.red", Volume { color: [-0.1, 1.0, 1.0], ..volume }),
            ("colour.green", Volume { color: [1.0, 1.1, 1.0], ..volume }),
            ("colour.blue", Volume { color: [1.0, 1.0, f32::INFINITY], ..volume }),
        ] {
            let error = volume.validate().expect_err("an out-of-range volume field is refused");
            match error {
                FinalError::Volume { field: named, .. } => assert_eq!(named, field),
                other => panic!("{field} gave {other:?}"),
            }
        }
        assert!(Volume::new(true, 0.25, [0.8, 0.9, 1.0], 1.5, 0.4).is_ok(), "the endpoints and interior are legal");
    }

    #[test]
    fn the_step_weight_sums_to_the_analytic_transmittance_integral() {
        for (extinction, distance) in [(0.0, 5000.0), (1.0e-7, 5000.0), (0.02, 3000.0), (0.5, 100_000.0)] {
            let steps = 64u32;
            let span = distance / steps as f32;
            let mut sum = 0.0f32;
            for step in 0..steps {
                let start = step as f32 * span;
                sum += step_weight(extinction, start, start + span);
            }
            let expected = if extinction <= 0.0 {
                distance
            } else {
                let sigma = f64::from(extinction) / 1000.0;
                let length = f64::from(distance);
                ((1.0 - (-sigma * length).exp()) / sigma) as f32
            };
            let relative = (sum - expected).abs() / expected.max(1.0);
            assert!(relative < 2.0e-5, "{extinction} 1/m over {distance} mm: {sum} vs {expected}");
        }
        assert_eq!(step_weight(0.0, 0.0, 100.0), 100.0, "zero extinction is the plain span");
        assert_eq!(step_weight(0.1, 50.0, 10.0), 0.0, "a reversed interval contributes nothing");
        assert_eq!(transmittance(0.0, 100.0), 1.0);
        assert!((transmittance(1.0, 1000.0) - 0.367_879_4).abs() < 1.0e-5);
        assert!((transmittance(0.1, 10.0) - 0.999_000_5).abs() < 1.0e-5);
    }

    #[test]
    fn room_scale_extinction_in_per_metre_is_a_light_haze_not_an_opaque_wall() {
        let extinction = 0.05f32; // 1/m, the default
        let distance = 3000.0f32; // mm, a room
        let optical_depth = f64::from(extinction) * f64::from(distance) / 1000.0;
        let expected = (-optical_depth).exp();
        let through = transmittance(extinction, distance);
        assert!((f64::from(through) - expected).abs() < 1.0e-6, "T = {through}, expected {expected}");
        assert!((through - 0.860_708).abs() < 1.0e-5, "T = {through}, expected ≈0.8607");
        let scattered_fraction = 1.0 - f64::from(through);
        assert!(
            (scattered_fraction - 0.139_292).abs() < 1.0e-5,
            "single-scatter fraction ≈14%, got {scattered_fraction}"
        );

        let sigma = f64::from(extinction) / 1000.0;
        let expected_integral = ((1.0 - expected) / sigma) as f32;
        let steps = VOLUME_STEPS;
        let span = distance / steps as f32;
        let mut weight_sum = 0.0f32;
        for step in 0..steps {
            let start = step as f32 * span;
            weight_sum += step_weight(extinction, start, start + span);
        }
        let relative = (weight_sum - expected_integral).abs() / expected_integral;
        assert!(relative < 1.0e-5, "four-step weight {weight_sum} mm vs analytic integral {expected_integral} mm");

        let light = [1.0f32; 3];
        let color = [1.0f32; 3];
        let phase_value = phase(0.0, 0.0);
        let mut scattered = [0.0f32; 3];
        for step in 0..steps {
            let start = step as f32 * span;
            let add =
                inscatter(step_weight(extinction, start, start + span), extinction, color, 1.0, phase_value, light);
            for (total, added) in scattered.iter_mut().zip(add) {
                *total += added;
            }
        }
        let expected_scattered = ((1.0 - expected) * f64::from(phase_value)) as f32;
        for (channel, &value) in scattered.iter().enumerate() {
            assert!(
                (value - expected_scattered).abs() < 1.0e-7,
                "channel {channel}: {value} vs closed form {expected_scattered}"
            );
            assert!(value < 0.2, "a haze, not an opaque wall: {value}");
        }
    }

    #[test]
    fn off_and_zero_density_are_identity_for_the_cpu_helpers_at_room_scale() {
        let distance = 3000.0f32;
        assert_eq!(transmittance(0.0, distance), 1.0);
        assert_eq!(transmittance(DEFAULT_DENSITY, 0.0), 1.0);
        let span = distance / VOLUME_STEPS as f32;
        let mut sum = 0.0f32;
        for step in 0..VOLUME_STEPS {
            let start = step as f32 * span;
            let weight = step_weight(0.0, start, start + span);
            assert_eq!(weight, span);
            sum += weight;
        }
        assert_eq!(sum, distance);
        assert_eq!(step_weight(0.0, 0.0, distance), distance);
        let phase_value = phase(0.0, DEFAULT_ANISOTROPY);
        assert_eq!(inscatter(distance, 0.0, [1.0; 3], 1.0, phase_value, [10.0; 3]), [0.0; 3]);
        let off = Volume::default();
        assert!(!off.enabled());
        assert_eq!(
            off.uniform(),
            ([0.0, DEFAULT_DENSITY, DEFAULT_BRIGHTNESS, DEFAULT_ANISOTROPY], [1.0, 1.0, 1.0, 0.0])
        );
    }

    #[test]
    fn the_henyey_greenstein_phase_is_normalized_and_prefers_forward_scatter() {
        // Numerical integral over the sphere: ∫ p(cosθ) dω = 2π ∫_{-1}^{1} p(c) dc = 1.
        for g in [MIN_ANISOTROPY, -0.5, 0.0, 0.5, MAX_ANISOTROPY] {
            let samples = 4096u32;
            let width = 2.0 / samples as f32;
            let mut sum = 0.0f64;
            for index in 0..samples {
                let c = -1.0 + (index as f64 + 0.5) * f64::from(width);
                sum += f64::from(phase(c as f32, g)) * f64::from(width);
            }
            let total = 2.0 * core::f64::consts::PI * sum;
            assert!((total - 1.0).abs() < 0.002, "g={g} integrates to {total}");
        }
        assert!((phase(0.0, 0.0) - 1.0 / (4.0 * core::f32::consts::PI)).abs() < 1.0e-7);
        assert!(phase(0.9, 0.7) > phase(-0.9, 0.7), "positive g scatters forward");
        assert!(phase(0.9, -0.7) < phase(-0.9, -0.7), "negative g scatters backward");
        assert_eq!(phase(f32::NAN, f32::NAN), phase(0.0, 0.0), "hostile numbers fall back to isotropic");
    }

    #[test]
    fn the_analytic_slab_matches_a_fine_quadrature_and_scales_with_albedo_and_brightness() {
        let extinction = 0.12f32;
        let distance = 2500.0f32;
        let light = [3.0f32, 2.5, 2.0];
        let color = [0.8f32, 0.9, 1.0];
        let anisotropy = 0.35f32;
        let phase_value = phase(0.7, anisotropy);
        let steps = VOLUME_STEPS;
        let span = distance / steps as f32;
        let mut four = [0.0f32; 3];
        for step in 0..steps {
            let start = step as f32 * span;
            let weight = step_weight(extinction, start, start + span);
            let add = inscatter(weight, extinction, color, 1.0, phase_value, light);
            for c in 0..3 {
                four[c] += add[c];
            }
        }
        let fine_steps = 4096u32;
        let fine_span = distance / fine_steps as f32;
        let mut fine = [0.0f32; 3];
        for step in 0..fine_steps {
            let start = step as f32 * fine_span;
            let weight = step_weight(extinction, start, start + fine_span);
            let add = inscatter(weight, extinction, color, 1.0, phase_value, light);
            for c in 0..3 {
                fine[c] += add[c];
            }
        }
        // A constant light is analytic: (1 - exp(-σD)) × albedo × brightness × phase × light,
        // with σ = extinction / 1000 per millimetre and D in millimetres.
        let sigma = extinction / 1000.0;
        let analytic = 1.0 - (-sigma * distance).exp();
        for c in 0..3 {
            assert!((four[c] - fine[c]).abs() < 1.0e-6, "channel {c}: {} vs {}", four[c], fine[c]);
            let expected = analytic * color[c] * phase_value * light[c];
            assert!((four[c] - expected).abs() < 1.0e-6, "channel {c} matches the closed form");
        }
        let brighter = inscatter(100.0, extinction, color, 2.0, phase_value, light);
        let base = inscatter(100.0, extinction, color, 1.0, phase_value, light);
        for c in 0..3 {
            assert!((brighter[c] - 2.0 * base[c]).abs() < 1.0e-6);
        }
        assert_eq!(inscatter(0.0, extinction, color, 1.0, phase_value, light), [0.0; 3]);
        assert_eq!(inscatter(1.0, 0.0, color, 1.0, phase_value, light), [0.0; 3]);
    }
}
