//! The render's volumetric dust (Y76, superseding Y72's homogeneous fog): light shafts in air that
//! is otherwise invisible, single scattering only, sampled by one jittered, stratified step along
//! the camera ray per sample with pdf compensation (Y77).
//!
//! There is no veil. The camera ray is not attenuated by the medium and nothing is added outside a
//! direct-light shaft: a surface outside the light leaves the picture the same as with the volume
//! off, and only dust inside the light's shadow-ray path scatters light into the camera.
//!
//! The medium's density is inhomogeneous: a deterministic static world-space 3D value-noise fBm
//! (three octaves) modulates the extinction per step into bands and empty gaps, and a smooth
//! spatial envelope fades the dust with distance from the camera/aperture and height above the
//! floor, so the shaft loses itself into the depth of the room. Shaft borders are soft through a
//! small deterministic spread of shadow directions (`VOLUME_PENUMBRA`) averaged per step.
//!
//! Direct light comes from the sun/key and point lamps, with the existing glass-aware shadow
//! transmittance so a shaft through a window is attenuated by Fresnel and Beer–Lambert absorption
//! exactly as the surface direct light is, and an opaque wall blocks it.
//!
//! Units: the document and uniform state extinction in `1/m` (matching the UI and validation
//! ranges), while every path length in the renderer is in millimetres. The CPU helpers and the
//! shader's volume block convert extinction once to `1/mm` before multiplying by a millimetre
//! distance. Noise scale and falloff are in metres in the uniform and converted once at the shader
//! boundary.
//!
//! Refuses: a non-finite or out-of-range parameter is a [`crate::FinalError::Volume`] naming the
//! field and its bounds, never a silent clamp. The default is OFF, so every existing scene and
//! render stays byte-for-byte unchanged.

use crate::FinalError;

/// The lowest extinction coefficient, `1/m`: off.
pub const MIN_DENSITY: f32 = 0.0;
/// The highest extinction coefficient, `1/m`.
pub const MAX_DENSITY: f32 = 2.0;
/// The default extinction coefficient, `1/m`: a light dust in a room.
pub const DEFAULT_DENSITY: f32 = 0.1;
/// The lowest in-scatter brightness multiplier.
pub const MIN_BRIGHTNESS: f32 = 0.0;
/// The highest in-scatter brightness multiplier.
pub const MAX_BRIGHTNESS: f32 = 4.0;
/// The default in-scatter brightness multiplier.
pub const DEFAULT_BRIGHTNESS: f32 = 2.0;
/// The most backward-scattering anisotropy (Henyey–Greenstein `g`).
pub const MIN_ANISOTROPY: f32 = -0.9;
/// The most forward-scattering anisotropy (Henyey–Greenstein `g`).
pub const MAX_ANISOTROPY: f32 = 0.9;
/// The default anisotropy: forward-ish scatter for visible shafts.
pub const DEFAULT_ANISOTROPY: f32 = 0.5;
/// The smallest world-space noise cell, in metres.
pub const MIN_NOISE_SCALE: f32 = 0.05;
/// The largest world-space noise cell, in metres.
pub const MAX_NOISE_SCALE: f32 = 5.0;
/// The default world-space noise cell, in metres.
pub const DEFAULT_NOISE_SCALE: f32 = 1.8;
/// The smallest band modulation depth.
pub const MIN_BAND_DEPTH: f32 = 0.0;
/// The largest band modulation depth.
pub const MAX_BAND_DEPTH: f32 = 1.0;
/// The default band modulation depth: strong bands with some empty gaps.
pub const DEFAULT_BAND_DEPTH: f32 = 0.85;
/// The shortest distance/height falloff, in metres.
pub const MIN_FALLOFF: f32 = 0.5;
/// The longest distance/height falloff, in metres.
pub const MAX_FALLOFF: f32 = 50.0;
/// The default distance/height falloff, in metres.
pub const DEFAULT_FALLOFF: f32 = 6.0;
/// The number of volumetric integration steps along one camera ray per sample: one jittered,
/// stratified step with pdf compensation (Y77).
pub const VOLUME_STEPS: u32 = 1;
/// The number of fBm octaves in the dust noise.
pub const VOLUME_OCTAVES: u32 = 3;
/// The half-angle of the deterministic shadow spread, in tangent units (about 2.3°).
pub const VOLUME_PENUMBRA: f32 = 0.04;
/// The longest camera segment the global medium integrates, in millimetres (100 m), so an escaped
/// ray has a finite integral instead of an infinite haze.
pub const MAX_VOLUME_DISTANCE_MM: f32 = 100_000.0;

/// The render's volumetric dust (Y72, reworked by Y76). Off by default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volume {
    enabled: bool,
    density: f32,
    color: [f32; 3],
    brightness: f32,
    anisotropy: f32,
    noise_scale: f32,
    band_depth: f32,
    falloff: f32,
    emitters: bool,
    environment: bool,
}

impl Default for Volume {
    fn default() -> Self {
        Self {
            enabled: false,
            density: DEFAULT_DENSITY,
            color: [1.0; 3],
            brightness: DEFAULT_BRIGHTNESS,
            anisotropy: DEFAULT_ANISOTROPY,
            noise_scale: DEFAULT_NOISE_SCALE,
            band_depth: DEFAULT_BAND_DEPTH,
            falloff: DEFAULT_FALLOFF,
            emitters: true,
            environment: true,
        }
    }
}

impl Volume {
    /// Builds a volume after checking every base number against its range. The banding and falloff
    /// fields open at their defaults; [`Volume::with_shape`] sets them with the same validation.
    pub fn new(
        enabled: bool,
        density: f32,
        color: [f32; 3],
        brightness: f32,
        anisotropy: f32,
    ) -> Result<Self, FinalError> {
        let volume = Self { enabled, density, color, brightness, anisotropy, ..Self::default() };
        volume.validate()?;
        Ok(volume)
    }

    /// Sets the banding and falloff controls, validated by name like every other field.
    pub fn with_shape(mut self, noise_scale: f32, band_depth: f32, falloff: f32) -> Result<Self, FinalError> {
        self.noise_scale = noise_scale;
        self.band_depth = band_depth;
        self.falloff = falloff;
        self.validate()?;
        Ok(self)
    }

    /// Sets whether emitting faces and the environment/HDRI contribute to the dust.
    ///
    /// These are the world controls beside the per-light Volume Scatter switch; an authored point,
    /// sun or rectangular light has its own `volume_scatter` in the document and is not affected.
    pub const fn with_sources(mut self, emitters: bool, environment: bool) -> Self {
        self.emitters = emitters;
        self.environment = environment;
        self
    }

    /// Checks every field; an invalid value is named rather than clamped.
    pub fn validate(&self) -> Result<(), FinalError> {
        check_range("density", self.density, MIN_DENSITY, MAX_DENSITY)?;
        check_range("brightness", self.brightness, MIN_BRIGHTNESS, MAX_BRIGHTNESS)?;
        check_range("anisotropy", self.anisotropy, MIN_ANISOTROPY, MAX_ANISOTROPY)?;
        check_range("noise_scale", self.noise_scale, MIN_NOISE_SCALE, MAX_NOISE_SCALE)?;
        check_range("band_depth", self.band_depth, MIN_BAND_DEPTH, MAX_BAND_DEPTH)?;
        check_range("falloff", self.falloff, MIN_FALLOFF, MAX_FALLOFF)?;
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

    /// The world-space noise cell size in metres.
    pub const fn noise_scale(&self) -> f32 {
        self.noise_scale
    }

    /// The band modulation depth in `0..=1`.
    pub const fn band_depth(&self) -> f32 {
        self.band_depth
    }

    /// The distance/height falloff in metres.
    pub const fn falloff(&self) -> f32 {
        self.falloff
    }

    /// Whether emitting faces contribute dust shafts.
    pub const fn emitters(&self) -> bool {
        self.emitters
    }

    /// Whether the environment/HDRI and sky dome contribute dust shafts.
    pub const fn environment(&self) -> bool {
        self.environment
    }

    /// The three uniform words the shader reads: `(enabled, density, brightness, anisotropy)`,
    /// `(colour.r, colour.g, colour.b, environment on)` and
    /// `(noise_scale_m, band_depth, falloff_m, emitters on)`.
    pub(crate) fn uniform(&self) -> ([f32; 4], [f32; 4], [f32; 4]) {
        (
            [if self.enabled { 1.0 } else { 0.0 }, self.density, self.brightness, self.anisotropy],
            [self.color[0], self.color[1], self.color[2], if self.environment { 1.0 } else { 0.0 }],
            [self.noise_scale, self.band_depth, self.falloff, if self.emitters { 1.0 } else { 0.0 }],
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

/// One lattice-corner hash of the dust noise, identical to the shader's `noise_hash`.
fn noise_hash(p: [f32; 3]) -> f32 {
    let mut q = [fract(p[0] * 0.1031), fract(p[1] * 0.1030), fract(p[2] * 0.0973)];
    let dot = q[0] * (q[1] + 33.33) + q[1] * (q[0] + 33.33) + q[2] * (q[2] + 33.33);
    q[0] += dot;
    q[1] += dot;
    q[2] += dot;
    fract((q[0] + q[1]) * q[2])
}

fn fract(value: f32) -> f32 {
    value - value.floor()
}

fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    let t = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Trilinear value noise in `0..=1`, the shader's `value_noise`.
fn value_noise(p: [f32; 3]) -> f32 {
    let i = [p[0].floor(), p[1].floor(), p[2].floor()];
    let f = [fract(p[0]), fract(p[1]), fract(p[2])];
    let u = [f[0] * f[0] * (3.0 - 2.0 * f[0]), f[1] * f[1] * (3.0 - 2.0 * f[1]), f[2] * f[2] * (3.0 - 2.0 * f[2])];
    let hash = |dx: f32, dy: f32, dz: f32| noise_hash([i[0] + dx, i[1] + dy, i[2] + dz]);
    let x00 = hash(0.0, 0.0, 0.0) * (1.0 - u[0]) + hash(1.0, 0.0, 0.0) * u[0];
    let x10 = hash(0.0, 1.0, 0.0) * (1.0 - u[0]) + hash(1.0, 1.0, 0.0) * u[0];
    let x01 = hash(0.0, 0.0, 1.0) * (1.0 - u[0]) + hash(1.0, 0.0, 1.0) * u[0];
    let x11 = hash(0.0, 1.0, 1.0) * (1.0 - u[0]) + hash(1.0, 1.0, 1.0) * u[0];
    let y0 = x00 * (1.0 - u[1]) + x10 * u[1];
    let y1 = x01 * (1.0 - u[1]) + x11 * u[1];
    y0 * (1.0 - u[2]) + y1 * u[2]
}

/// The deterministic static world-space 3D fBm in `0..=1` (three octaves) the shader computes.
/// `point` is world millimetres and `noise_scale` the cell size in metres; the Z coordinate is
/// stretched for horizontal striations.
pub fn noise(point: [f32; 3], noise_scale: f32) -> f32 {
    if !point.iter().all(|value| value.is_finite()) || !noise_scale.is_finite() || noise_scale <= 0.0 {
        return 0.0;
    }
    let scale_mm = noise_scale * 1000.0;
    let q = [point[0] / scale_mm, point[1] / scale_mm, point[2] / scale_mm * 1.7];
    let mut sum = 0.0f32;
    let mut amplitude = 0.5f32;
    let mut frequency = 1.0f32;
    let mut norm = 0.0f32;
    for octave in 0..VOLUME_OCTAVES {
        let shift = octave as f32 * 17.0;
        sum += amplitude * value_noise([q[0] * frequency + shift, q[1] * frequency + shift, q[2] * frequency + shift]);
        norm += amplitude;
        amplitude *= 0.5;
        frequency *= 2.0;
    }
    if norm > 0.0 { (sum / norm).clamp(0.0, 1.0) } else { 0.0 }
}

/// The band factor the shader's `volume_density_factor` computes: at `band_depth = 0` it is one
/// (a uniform medium); at `band_depth = 1` the shaped noise runs from empty gaps (0) to twice the
/// base density (2).
pub fn density_factor(noise_value: f32, band_depth: f32) -> f32 {
    let n = if noise_value.is_finite() { noise_value.clamp(0.0, 1.0) } else { 0.0 };
    let depth = if band_depth.is_finite() { band_depth.clamp(0.0, 1.0) } else { 0.0 };
    let shaped = smoothstep(0.25, 0.75, n);
    (1.0 - depth) + depth * 2.0 * shaped
}

/// The smooth spatial envelope in `0..=1`: fades with distance from the camera/aperture and with
/// height above the floor (`+Z` is world up), both at `falloff` metres (height at half that
/// scale). Monotone non-increasing in both distance and height; one at the aperture and floor.
pub fn envelope(distance_mm: f32, height_mm: f32, falloff: f32) -> f32 {
    if !falloff.is_finite() || falloff <= 0.0 {
        return 0.0;
    }
    let scale_mm = falloff.max(MIN_FALLOFF) * 1000.0;
    let distance = if distance_mm.is_finite() { distance_mm.max(0.0) } else { 0.0 };
    let height = if height_mm.is_finite() { height_mm.max(0.0) } else { 0.0 };
    let value = (-distance / scale_mm).exp() * (-height / (0.5 * scale_mm)).exp();
    if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 }
}

/// The dimensionless local density multiplier one step's point receives: bands times envelope.
pub fn density_scale(point: [f32; 3], distance_mm: f32, noise_scale: f32, band_depth: f32, falloff: f32) -> f32 {
    let bands = density_factor(noise(point, noise_scale), band_depth);
    let env = envelope(distance_mm, point[2], falloff);
    if bands.is_finite() && env.is_finite() { (bands * env).max(0.0) } else { 0.0 }
}

/// One step's single-scattered radiance: span (millimetres) × scattering coefficient (`1/mm`,
/// converted from an `extinction` in `1/m`) × brightness × phase × incident light. The extinction
/// passed here is the local density times the base extinction, so the product is dimensionless.
/// Kept as a separate addend and mirrored by the shader.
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
        assert_eq!(volume.noise_scale(), DEFAULT_NOISE_SCALE);
        assert_eq!(volume.band_depth(), DEFAULT_BAND_DEPTH);
        assert_eq!(volume.falloff(), DEFAULT_FALLOFF);
        assert_eq!(volume.validate(), Ok(()));
        assert_eq!(
            volume.uniform(),
            (
                [0.0, 0.1, 2.0, 0.5],
                [1.0, 1.0, 1.0, 1.0],
                [DEFAULT_NOISE_SCALE, DEFAULT_BAND_DEPTH, DEFAULT_FALLOFF, 1.0],
            )
        );

        for (field, volume) in [
            ("density", Volume { density: -0.01, ..volume }),
            ("density", Volume { density: MAX_DENSITY + 0.1, ..volume }),
            ("density", Volume { density: f32::NAN, ..volume }),
            ("brightness", Volume { brightness: -1.0, ..volume }),
            ("brightness", Volume { brightness: MAX_BRIGHTNESS + 0.1, ..volume }),
            ("anisotropy", Volume { anisotropy: MIN_ANISOTROPY - 0.01, ..volume }),
            ("anisotropy", Volume { anisotropy: MAX_ANISOTROPY + 0.01, ..volume }),
            ("noise_scale", Volume { noise_scale: MIN_NOISE_SCALE - 0.01, ..volume }),
            ("noise_scale", Volume { noise_scale: MAX_NOISE_SCALE + 0.1, ..volume }),
            ("band_depth", Volume { band_depth: -0.01, ..volume }),
            ("band_depth", Volume { band_depth: MAX_BAND_DEPTH + 0.01, ..volume }),
            ("falloff", Volume { falloff: MIN_FALLOFF - 0.01, ..volume }),
            ("falloff", Volume { falloff: f32::INFINITY, ..volume }),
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
        let shaped = Volume::new(true, 0.1, [1.0; 3], 1.0, 0.2)
            .expect("a legal base")
            .with_shape(1.5, 0.6, 12.0)
            .expect("legal shaping values");
        assert_eq!((shaped.noise_scale(), shaped.band_depth(), shaped.falloff()), (1.5, 0.6, 12.0));
        let refused = Volume::default().with_shape(0.01, 0.5, 6.0).expect_err("scale below floor");
        assert!(matches!(refused, FinalError::Volume { field: "noise_scale", .. }), "{refused}");
    }

    #[test]
    fn the_noise_field_is_deterministic_bounded_and_banded() {
        let first = noise([1234.5, -678.0, 910.0], DEFAULT_NOISE_SCALE);
        let again = noise([1234.5, -678.0, 910.0], DEFAULT_NOISE_SCALE);
        assert_eq!(first, again, "the noise is static and deterministic");
        let mut minimum = f32::MAX;
        let mut maximum = f32::MIN;
        let mut values = Vec::new();
        for ix in 0..16 {
            for iy in 0..16 {
                for iz in 0..16 {
                    let point = [ix as f32 * 170.0, iy as f32 * 170.0, iz as f32 * 210.0];
                    let value = noise(point, DEFAULT_NOISE_SCALE);
                    minimum = minimum.min(value);
                    maximum = maximum.max(value);
                    values.push(value);
                }
            }
        }
        assert!(minimum >= 0.0 && maximum <= 1.0, "range {minimum}..{maximum}");
        assert!(maximum - minimum > 0.35, "the field varies: {minimum}..{maximum}");
        let mean = values.iter().sum::<f32>() / values.len() as f32;
        let variance = values.iter().map(|value| (value - mean).powi(2)).sum::<f32>() / values.len() as f32;
        assert!(variance > 0.002, "the field has spatial banding: variance {variance}");
        assert_ne!(noise([500.0, 300.0, 200.0], 0.8), noise([500.0, 300.0, 200.0], 0.4), "scale changes the pattern");
        assert_eq!(noise([f32::NAN, 0.0, 0.0], 0.8), 0.0, "hostile positions fall back to zero");
        assert_eq!(noise([0.0, 0.0, 0.0], 0.0), 0.0, "a zero scale is refused as zero noise");

        assert_eq!(density_factor(0.5, 0.0), 1.0, "depth zero is a uniform medium");
        assert!((density_factor(0.0, 1.0) - 0.0).abs() < 1.0e-6, "low noise is an empty gap at full depth");
        assert!((density_factor(1.0, 1.0) - 2.0).abs() < 1.0e-6, "high noise doubles density at full depth");
        assert!(density_factor(0.9, 0.75) > density_factor(0.1, 0.75) * 3.0, "the depth bands the density");
        assert_eq!(density_factor(0.5, 0.0), 1.0);
        assert!(density_factor(f32::NAN, 0.75).is_finite());
    }

    #[test]
    fn the_envelope_falls_smoothly_with_distance_and_height() {
        let falloff = DEFAULT_FALLOFF;
        assert_eq!(envelope(0.0, 0.0, falloff), 1.0, "one at the aperture and floor");
        let mut previous = 1.0f32;
        for step in 0..20 {
            let distance = step as f32 * 500.0;
            let value = envelope(distance, 0.0, falloff);
            assert!(value <= previous + 1.0e-7, "distance monotone at {distance}: {value} > {previous}");
            assert!((0.0..=1.0).contains(&value));
            previous = value;
        }
        let mut previous = envelope(0.0, 0.0, falloff);
        for step in 1..20 {
            let height = step as f32 * 300.0;
            let value = envelope(0.0, height, falloff);
            assert!(value <= previous + 1.0e-7, "height monotone at {height}: {value} > {previous}");
            previous = value;
        }
        assert!(envelope(3000.0, 0.0, falloff) < 1.0, "depth loses density");
        assert!(envelope(0.0, 3000.0, falloff) < 1.0, "height loses density");
        assert!(envelope(3000.0, 3000.0, falloff) < envelope(3000.0, 0.0, falloff));
        let near = envelope(0.0, 0.0, 6.0);
        let far = envelope(0.0, 0.0, 12.0);
        assert!((near - 1.0).abs() < 1.0e-6 && (far - 1.0).abs() < 1.0e-6);
        assert!(envelope(6000.0, 0.0, 6.0) < envelope(6000.0, 0.0, 12.0));
        assert_eq!(envelope(0.0, 0.0, 0.0), 0.0, "a zero falloff contributes nothing");
        assert_eq!(envelope(f32::NAN, 0.0, falloff), envelope(0.0, 0.0, falloff));
        let scale = density_scale([500.0, 500.0, 200.0], 1000.0, DEFAULT_NOISE_SCALE, DEFAULT_BAND_DEPTH, falloff);
        assert!(scale > 0.0 && scale.is_finite());
    }

    #[test]
    fn off_and_zero_density_are_identity_for_the_cpu_helpers() {
        assert_eq!(inscatter(3000.0, 0.0, [1.0; 3], 1.0, phase(0.0, 0.0), [10.0; 3]), [0.0; 3]);
        assert_eq!(inscatter(0.0, DEFAULT_DENSITY, [1.0; 3], 1.0, phase(0.0, 0.0), [10.0; 3]), [0.0; 3]);
        let off = Volume::default();
        assert!(!off.enabled());
        assert_eq!(
            off.uniform(),
            (
                [0.0, DEFAULT_DENSITY, DEFAULT_BRIGHTNESS, DEFAULT_ANISOTROPY],
                [1.0, 1.0, 1.0, 1.0],
                [DEFAULT_NOISE_SCALE, DEFAULT_BAND_DEPTH, DEFAULT_FALLOFF, 1.0],
            )
        );
        assert_eq!(
            envelope(0.0, 0.0, off.falloff()) * density_factor(noise([0.0; 3], off.noise_scale()), 0.0),
            1.0,
            "depth zero and the aperture envelope leave a plain span"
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
    fn single_scattering_scales_with_albedo_brightness_and_local_density_without_a_veil() {
        let extinction = 0.12f32;
        let span = 750.0f32;
        let light = [3.0f32, 2.5, 2.0];
        let color = [0.8f32, 0.9, 1.0];
        let phase_value = phase(0.7, DEFAULT_ANISOTROPY);
        let base = inscatter(span, extinction, color, 1.0, phase_value, light);
        let expected_scale = span * extinction * 1.0e-3 * phase_value;
        for channel in 0..3 {
            let expected = expected_scale * color[channel] * light[channel];
            assert!((base[channel] - expected).abs() < 1.0e-6, "channel {channel}: {} vs {expected}", base[channel]);
        }
        let brighter = inscatter(span, extinction, color, 2.0, phase_value, light);
        for channel in 0..3 {
            assert!((brighter[channel] - 2.0 * base[channel]).abs() < 1.0e-6);
        }
        let dimmer = inscatter(span, extinction * 0.5, color, 1.0, phase_value, light);
        for channel in 0..3 {
            assert!((dimmer[channel] - 0.5 * base[channel]).abs() < 1.0e-6);
        }
        assert_eq!(inscatter(0.0, extinction, color, 1.0, phase_value, light), [0.0; 3]);
        assert_eq!(inscatter(span, 0.0, color, 1.0, phase_value, light), [0.0; 3]);
        // Room scale: the base extinction over three metres stays a light dust, never an opaque veil.
        let optical = extinction * 3000.0 * 1.0e-3;
        assert!((optical - 0.36).abs() < 1.0e-6);
        let absorbed = 1.0 - (-optical).exp();
        assert!(absorbed < 0.35, "single-scatter fraction {absorbed} is a dust, not a wall");
    }
}
