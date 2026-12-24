//! Renderer-facing environment types: a physical sky, an equirectangular HDRI picture and IES
//! photometric tables.
//!
//! These are the frame's and the tracer's own values, not the document's records (ADR 0351): the
//! shell maps a document's environment and a light's profile onto them in one place
//! (`app/src/scene_build.rs`). The analytic sky and the IES interpolation are written once here in
//! Rust and transcribed into `crates/final/src/gpu/shader.wgsl`; a device test keeps the two answers
//! beside each other.
//!
//! Refuses: an HDRI picture whose size or sample count exceeds the caps, a malformed Radiance file, a
//! non-finite or negative texel, a non-finite rotation, and a sky whose turbidity is outside its
//! range. Angles in this module are radians (the scene crate's convention), and a length or size is
//! a count of pixels.

use std::sync::Arc;

use thiserror::Error;

/// The largest side of an environment picture, in pixels.
pub const MAX_HDRI_SIDE: u32 = 16_384;
/// The largest number of texels an environment picture may hold.
pub const MAX_HDRI_PIXELS: u32 = 4_194_304;
/// The largest radiance a decoded texel channel may hold: a physical sun, not a hostile exponent.
pub const MAX_HDRI_RADIANCE: f32 = 1.0e7;

/// The physical sky model: a Preetham-style analytic dome and a directional sun.
///
/// The zenith luminance follows Preetham et al. (1999): the formula is
/// `Y_z = (4.0453 T - 4.9710) * tan((4/9 - T/120) * (pi - 2 theta_s)) - 0.2155 T + 2.4192` in
/// kcd/m², where `T` is turbidity and `theta_s` the sun's zenith angle. One renderer radiance unit
/// is twenty thousand cd/m², so the clear midday zenith is about one linear unit. The dome's shape
/// brightens towards the horizon and towards the sun, and its tint moves from Rayleigh blue to haze
/// as turbidity rises. The sun itself contributes a directional irradiance in the same linear
/// units, proportional to its elevation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sky {
    /// The sun's elevation above the horizon, in radians.
    pub sun_elevation: f32,
    /// The sun's azimuth anticlockwise from world `+X`, in radians.
    pub sun_azimuth: f32,
    /// The atmosphere's turbidity, `1..=20`.
    pub turbidity: f32,
    /// The radiance multiplier of the dome and the sun.
    pub intensity: f32,
}

impl Sky {
    /// A sky after checking its angles, turbidity and intensity.
    pub fn new(sun_elevation: f32, sun_azimuth: f32, turbidity: f32, intensity: f32) -> Result<Self, SkyError> {
        let sky = Self { sun_elevation, sun_azimuth, turbidity, intensity };
        sky.validate()?;
        Ok(sky)
    }

    /// Checks every field.
    pub fn validate(&self) -> Result<(), SkyError> {
        if !self.sun_elevation.is_finite() || !(-0.18..=1.58).contains(&self.sun_elevation) {
            return Err(SkyError::SunElevation);
        }
        if !self.sun_azimuth.is_finite() || !(0.0..=std::f32::consts::TAU + 1.0e-4).contains(&self.sun_azimuth) {
            return Err(SkyError::SunAzimuth);
        }
        if !self.turbidity.is_finite() || !(1.0..=20.0).contains(&self.turbidity) {
            return Err(SkyError::Turbidity);
        }
        if !self.intensity.is_finite() || !(0.0..=1000.0).contains(&self.intensity) {
            return Err(SkyError::Intensity);
        }
        Ok(())
    }

    /// The unit direction from a surface towards the sun, in world space (`+Z` up).
    pub fn sun_direction(&self) -> geom::DVec3 {
        let elevation = f64::from(self.sun_elevation);
        let azimuth = f64::from(self.sun_azimuth);
        geom::DVec3::new(elevation.cos() * azimuth.cos(), elevation.cos() * azimuth.sin(), elevation.sin())
            .try_normalize()
            .unwrap_or(geom::DVec3::Z)
    }

    /// The zenith luminance in renderer radiance units: one unit is 20 000 cd/m².
    ///
    /// The argument is the sun's zenith angle in radians; a sun below the horizon fades the dome
    /// out smoothly over ten degrees so there is no hard cliff at sunset.
    pub fn zenith_luminance(&self) -> f32 {
        let t = f64::from(self.turbidity);
        let theta_s = std::f64::consts::FRAC_PI_2 - f64::from(self.sun_elevation);
        let argument = (4.0 / 9.0 - t / 120.0) * (std::f64::consts::PI - 2.0 * theta_s);
        let kcd = if argument.is_finite() {
            let raw = (4.0453 * t - 4.9710) * argument.tan() - 0.2155 * t + 2.4192;
            if raw.is_finite() && raw > 0.0 { raw } else { 0.0 }
        } else {
            0.0
        };
        // A sun below the horizon fades to nothing by ten degrees under it.
        let sin_elevation = f64::from(self.sun_elevation).sin();
        let daylight = ((sin_elevation + 0.08) / 0.08).clamp(0.0, 1.0);
        // 20 kcd/m² is one renderer radiance unit.
        (kcd / 20.0 * daylight) as f32
    }

    /// The linear RGB zenith colour, normalised to unit luminance so the dome's tint adds no energy.
    pub fn zenith_color(&self) -> [f32; 3] {
        let t = f64::from(self.turbidity);
        let raw = [0.25 + 0.03 * t, 0.50 + 0.01 * t, (1.20 - 0.02 * t).max(0.05)];
        let luminance = 0.2126 * raw[0] + 0.7152 * raw[1] + 0.0722 * raw[2];
        let scale = if luminance > 0.0 { 1.0 / luminance } else { 1.0 };
        [(raw[0] * scale) as f32, (raw[1] * scale) as f32, (raw[2] * scale) as f32]
    }

    /// The radiance of the dome towards `direction`, in renderer linear units.
    ///
    /// The zenith radiance is `zenith_luminance * zenith_color * intensity`; the horizon brightens it
    /// by up to `1.35`, and the half of the sky nearest the sun by up to `1.6`. A direction below the
    /// horizon sees no sky (the ground of the model is black).
    pub fn radiance(&self, direction: geom::DVec3) -> [f32; 3] {
        let Some(unit) = direction.try_normalize() else { return [0.0; 3] };
        if unit.z <= 0.0 {
            return [0.0; 3];
        }
        let theta = unit.z.clamp(-1.0, 1.0).acos();
        let horizon = 1.0 + 0.35 * theta / std::f64::consts::FRAC_PI_2;
        let cos_gamma = unit.dot(self.sun_direction()).max(0.0);
        let sun_side = (1.0 + 0.6 * cos_gamma * cos_gamma) / 1.6;
        let shape = horizon * sun_side;
        let zenith = self.zenith_luminance();
        let color = self.zenith_color();
        let scale = (zenith * self.intensity) as f64 * shape;
        [
            (f64::from(color[0]) * scale) as f32,
            (f64::from(color[1]) * scale) as f32,
            (f64::from(color[2]) * scale) as f32,
        ]
    }

    /// The sun's direct irradiance on a surface facing it, in renderer linear units.
    ///
    /// The sun is a warm directional light whose strength follows the same zenith luminance and
    /// dims with its elevation; below the horizon it gives nothing.
    pub fn sun_irradiance(&self) -> [f32; 3] {
        let elevation = f64::from(self.sun_elevation).max(0.0);
        let azimuth = f64::from(self.sun_azimuth);
        let _ = azimuth;
        let strength = 3.0 * f64::from(self.zenith_luminance()) * f64::from(self.intensity) * elevation.sin();
        if !strength.is_finite() || strength <= 0.0 {
            return [0.0; 3];
        }
        [strength as f32, (strength * 0.93) as f32, (strength * 0.82) as f32]
    }
}

/// Why a physical sky was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum SkyError {
    /// The elevation is outside its range.
    #[error("the sun's elevation must be inside -10..=90 degrees")]
    SunElevation,
    /// The azimuth is outside its range.
    #[error("the sun's azimuth must be inside 0..=360 degrees")]
    SunAzimuth,
    /// The turbidity is outside its range.
    #[error("the sky's turbidity must be inside 1..=20")]
    Turbidity,
    /// The intensity is outside its range.
    #[error("the sky's intensity must be inside 0..=1000")]
    Intensity,
}

/// An IESNA type C photometric table in the scene's vocabulary.
///
/// The table is row-major over `vertical * horizontal`, vertical angles from nadir (`0`) to zenith
/// (`180`), horizontal angles anticlockwise from local `+X`. The final renderer interpolates the same
/// table bilinearly; the scene keeps its own copy because the renderer core does not depend on the
/// document crate (ADR 0351).
#[derive(Clone, Debug, PartialEq)]
pub struct IesProfile {
    /// Vertical angles in degrees, ascending from nadir.
    pub vertical_angles: Vec<f32>,
    /// Horizontal angles in degrees, ascending from local `+X`.
    pub horizontal_angles: Vec<f32>,
    /// Candela values, row-major `vertical * horizontal`.
    pub candela: Vec<f32>,
}

impl IesProfile {
    /// Checks the table sizes, ordering and candela values.
    pub fn validate(&self) -> Result<(), IesProfileError> {
        let nv = self.vertical_angles.len();
        let nh = self.horizontal_angles.len();
        if nv == 0 || nv > 256 || nh == 0 || nh > 256 {
            return Err(IesProfileError::Shape);
        }
        if self.candela.len() != nv.saturating_mul(nh) {
            return Err(IesProfileError::Shape);
        }
        for pair in self.vertical_angles.windows(2) {
            let [a, b] = pair else { continue };
            if !(a.is_finite() && b.is_finite() && *a >= 0.0 && *b <= 180.0 && *a < *b) {
                return Err(IesProfileError::Angles);
            }
        }
        for pair in self.horizontal_angles.windows(2) {
            let [a, b] = pair else { continue };
            if !(a.is_finite() && b.is_finite() && *a >= 0.0 && *b <= 360.0 && *a < *b) {
                return Err(IesProfileError::Angles);
            }
        }
        if self
            .vertical_angles
            .iter()
            .chain(&self.horizontal_angles)
            .chain(&self.candela)
            .any(|value| !value.is_finite() || *value < 0.0)
        {
            return Err(IesProfileError::Angles);
        }
        Ok(())
    }

    /// The candela value at one azimuth and vertical angle in degrees.
    ///
    /// Outside the measured vertical span the profile gives zero; horizontally a table that reaches
    /// `360` wraps and a partial one clamps to its end columns.
    pub fn candela_at(&self, azimuth: f32, vertical: f32) -> f32 {
        let nv = self.vertical_angles.len();
        let nh = self.horizontal_angles.len();
        if nv == 0
            || nh == 0
            || self.candela.len() != nv.saturating_mul(nh)
            || !azimuth.is_finite()
            || !vertical.is_finite()
        {
            return 0.0;
        }
        let first_v = self.vertical_angles[0];
        let last_v = self.vertical_angles[nv - 1];
        let (v0, v1, tv) = if nv == 1 {
            if (vertical - first_v).abs() > 0.5 {
                return 0.0;
            }
            (0, 0, 0.0)
        } else {
            if vertical < first_v || vertical > last_v {
                return 0.0;
            }
            let upper = self.vertical_angles.partition_point(|angle| *angle <= vertical);
            if upper == 0 {
                (0, 1, 0.0)
            } else if upper >= nv {
                (nv - 2, nv - 1, 1.0)
            } else {
                let a = self.vertical_angles[upper - 1];
                let b = self.vertical_angles[upper];
                let t = if b > a { (vertical - a) / (b - a) } else { 0.0 };
                (upper - 1, upper, t.clamp(0.0, 1.0))
            }
        };
        let (h0, h1, th) = self.horizontal_bracket(azimuth, nh);
        let at = |v: usize, h: usize| -> f32 { self.candela.get(v * nh + h).copied().unwrap_or(0.0) };
        let low = at(v0, h0) * (1.0 - th) + at(v0, h1) * th;
        let high = at(v1, h0) * (1.0 - th) + at(v1, h1) * th;
        low * (1.0 - tv) + high * tv
    }

    fn horizontal_bracket(&self, azimuth: f32, nh: usize) -> (usize, usize, f32) {
        if nh == 1 {
            return (0, 0, 0.0);
        }
        let first = self.horizontal_angles[0];
        let last = self.horizontal_angles[nh - 1];
        let wraps = first <= 1.0e-4 && (last - 360.0).abs() <= 1.0e-3;
        let mut azimuth = azimuth.rem_euclid(360.0);
        if wraps {
            if azimuth < first {
                azimuth += 360.0;
            }
        } else if azimuth < first {
            return (0, 1, 0.0);
        } else if azimuth > last {
            return (nh - 2, nh - 1, 1.0);
        }
        let upper = self.horizontal_angles.partition_point(|angle| *angle <= azimuth);
        if upper == 0 {
            return (0, 1, 0.0);
        }
        if upper >= nh {
            if wraps {
                let a = last;
                let b = first + 360.0;
                let t = if b > a { ((azimuth - a) / (b - a)).clamp(0.0, 1.0) } else { 0.0 };
                return (nh - 1, 0, t);
            }
            return (nh - 2, nh - 1, 1.0);
        }
        let a = self.horizontal_angles[upper - 1];
        let b = self.horizontal_angles[upper];
        let t = if b > a { (azimuth - a) / (b - a) } else { 0.0 };
        (upper - 1, upper, t.clamp(0.0, 1.0))
    }

    /// The mean candela over the whole sphere, which normalises a point light's profile so its
    /// total emitted power in watts stays the same (Y32).
    ///
    /// The integral is taken with a fixed midpoint grid over the table's interpolated surface, so
    /// the answer is deterministic and a uniform table answers exactly its own value.
    pub fn mean_candela_sphere(&self) -> f32 {
        let (nt, np) = (64u32, 72u32);
        let dtheta = std::f64::consts::PI / f64::from(nt);
        let dphi = std::f64::consts::TAU / f64::from(np);
        let mut sum = 0.0f64;
        for i in 0..nt {
            let theta = (f64::from(i) + 0.5) * dtheta;
            let sin_theta = theta.sin();
            let vertical = theta.to_degrees() as f32;
            for j in 0..np {
                let azimuth = ((f64::from(j) + 0.5) * dphi).to_degrees() as f32;
                sum += f64::from(self.candela_at(azimuth, vertical)) * sin_theta * dtheta * dphi;
            }
        }
        (sum / (4.0 * std::f64::consts::PI)) as f32
    }

    /// The mean candela over the downward hemisphere a lamp radiates into, which normalises a
    /// rectangular light's profile so its emitted radiance keeps the same watts.
    pub fn mean_candela_hemisphere(&self) -> f32 {
        let (nt, np) = (48u32, 72u32);
        let dtheta = std::f64::consts::FRAC_PI_2 / f64::from(nt);
        let dphi = std::f64::consts::TAU / f64::from(np);
        let mut sum = 0.0f64;
        for i in 0..nt {
            let theta = (f64::from(i) + 0.5) * dtheta;
            let sin_theta = theta.sin();
            let vertical = theta.to_degrees() as f32;
            for j in 0..np {
                let azimuth = ((f64::from(j) + 0.5) * dphi).to_degrees() as f32;
                sum += f64::from(self.candela_at(azimuth, vertical)) * sin_theta * dtheta * dphi;
            }
        }
        (sum / (2.0 * std::f64::consts::PI)) as f32
    }

    /// The candela value towards a direction in the light's local frame.
    pub fn candela_toward(&self, direction: geom::DVec3) -> f32 {
        let Some(unit) = direction.try_normalize() else { return 0.0 };
        let vertical = (-unit.z).clamp(-1.0, 1.0).acos().to_degrees() as f32;
        let azimuth = unit.y.atan2(unit.x).to_degrees().rem_euclid(360.0) as f32;
        self.candela_at(azimuth, vertical)
    }
}

/// Why a scene IES table was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum IesProfileError {
    /// The angle counts or candela count are unusable.
    #[error("an IES profile needs 1 to 256 vertical and horizontal angles and one candela value per pair")]
    Shape,
    /// An angle or candela entry is not finite, ascending or non-negative.
    #[error("an IES profile's angles must ascend inside their ranges and its candela values be non-negative")]
    Angles,
}

/// A decoded equirectangular HDRI picture: linear RGB texels row-major from top to bottom.
#[derive(Clone, Debug, PartialEq)]
pub struct HdriImage {
    width: u32,
    height: u32,
    texels: Vec<[f32; 3]>,
}

impl HdriImage {
    /// Builds an image after checking its size and every texel.
    pub fn new(width: u32, height: u32, texels: Vec<[f32; 3]>) -> Result<Self, HdriError> {
        if width == 0 || height == 0 || width > MAX_HDRI_SIDE || height > MAX_HDRI_SIDE {
            return Err(HdriError::Size { width, height });
        }
        let pixels = u64::from(width) * u64::from(height);
        if pixels > u64::from(MAX_HDRI_PIXELS) {
            return Err(HdriError::TooManyPixels { width, height });
        }
        if texels.len() as u64 != pixels {
            return Err(HdriError::Length { width, height, found: texels.len() });
        }
        if let Some(index) = texels.iter().position(|texel| {
            texel.iter().any(|channel| !channel.is_finite() || *channel < 0.0 || *channel > MAX_HDRI_RADIANCE)
        }) {
            return Err(HdriError::Texel { index });
        }
        Ok(Self { width, height, texels })
    }

    /// The image width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// The image height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The row-major linear RGB texels.
    pub fn texels(&self) -> &[[f32; 3]] {
        &self.texels
    }

    /// The nearest texel of the equirectangular picture for `u` (longitude) and `v` (latitude).
    pub fn texel_at(&self, u: f32, v: f32) -> [f32; 3] {
        let x = ((u.rem_euclid(1.0) * self.width as f32).floor() as u32).min(self.width - 1);
        let y = ((v.clamp(0.0, 1.0) * self.height as f32).floor() as u32).min(self.height - 1);
        self.texels[(y * self.width + x) as usize]
    }
}

/// An environment map ready for the tracer: a decoded picture, its rotation and its intensity.
///
/// The decoded picture is shared, so cloning a map for another render request copies a pointer and
/// not a megabyte of texels (Y67); equality compares the shared picture by address first.
#[derive(Clone, Debug)]
pub struct EnvironmentMap {
    image: Arc<HdriImage>,
    rotation: f32,
    intensity: f32,
}

impl PartialEq for EnvironmentMap {
    fn eq(&self, other: &Self) -> bool {
        self.rotation.to_bits() == other.rotation.to_bits()
            && self.intensity.to_bits() == other.intensity.to_bits()
            && (Arc::ptr_eq(&self.image, &other.image) || self.image == other.image)
    }
}

impl EnvironmentMap {
    /// Wraps a decoded picture with the rotation about world `+Z` and the radiance multiplier.
    pub fn new(image: HdriImage, rotation: f32, intensity: f32) -> Result<Self, HdriError> {
        if !rotation.is_finite() {
            return Err(HdriError::Rotation);
        }
        if !intensity.is_finite() || !(0.0..=1000.0).contains(&intensity) {
            return Err(HdriError::Intensity);
        }
        Ok(Self { image: Arc::new(image), rotation, intensity })
    }

    /// The decoded picture.
    pub fn image(&self) -> &HdriImage {
        self.image.as_ref()
    }

    /// The rotation about world `+Z` in radians.
    pub fn rotation(&self) -> f32 {
        self.rotation
    }

    /// The radiance multiplier.
    pub fn intensity(&self) -> f32 {
        self.intensity
    }

    /// The direction's equirectangular coordinates `(u, v)` after the map's rotation.
    ///
    /// `u` runs from `0` to `1` around the horizon and `v` from `0` at the zenith (`+Z`) to `1` at
    /// nadir. The rotation turns the picture anticlockwise seen from above.
    pub fn uv(&self, direction: geom::DVec3) -> (f32, f32) {
        let Some(unit) = direction.try_normalize() else { return (0.5, 0.5) };
        let (sin_r, cos_r) = self.rotation.sin_cos();
        let x = unit.x * f64::from(cos_r) - unit.y * f64::from(sin_r);
        let y = unit.x * f64::from(sin_r) + unit.y * f64::from(cos_r);
        let z = unit.z;
        let u = 0.5 + y.atan2(x) / std::f64::consts::TAU;
        let v = z.clamp(-1.0, 1.0).acos() / std::f64::consts::PI;
        (u as f32, v as f32)
    }

    /// The bilinearly filtered radiance scale of the picture towards `direction`, without intensity.
    pub fn texel_radiance(&self, direction: geom::DVec3) -> [f32; 3] {
        let (u, v) = self.uv(direction);
        self.image.bilinear(u, v)
    }

    /// The radiance of the environment towards `direction`, with the map's intensity applied.
    pub fn radiance(&self, direction: geom::DVec3) -> [f32; 3] {
        let texel = self.texel_radiance(direction);
        let scale = self.intensity;
        [texel[0] * scale, texel[1] * scale, texel[2] * scale]
    }
}

impl HdriImage {
    /// The bilinearly filtered texel at equirectangular coordinates `u` (wrapping around) and `v`.
    pub fn bilinear(&self, u: f32, v: f32) -> [f32; 3] {
        let width = self.width as f32;
        let height = self.height as f32;
        let x = u.rem_euclid(1.0) * width - 0.5;
        let y = v.clamp(0.0, 1.0) * height - 0.5;
        let x0 = x.floor();
        let y0 = y.floor();
        let tx = x - x0;
        let ty = y - y0;
        let at = |ix: u32, iy: u32| -> [f32; 3] {
            let index = (iy.min(self.height - 1) * self.width + ix.min(self.width - 1)) as usize;
            self.texels.get(index).copied().unwrap_or([0.0; 3])
        };
        // A non-power-of-two width wraps by remainder, not by masking.
        let wrap_index = |value: i64| -> u32 { value.rem_euclid(i64::from(self.width)) as u32 };
        let clamp_y = |value: f32| -> u32 { value.clamp(0.0, height - 1.0) as u32 };
        let (x0w, x1w) = (wrap_index(x0 as i64), wrap_index(x0 as i64 + 1));
        let (y0c, y1c) = (clamp_y(y0), clamp_y(y0 + 1.0));
        let mut out = [0.0f32; 3];
        for (channel, slot) in out.iter_mut().enumerate() {
            let p00 = at(x0w, y0c)[channel];
            let p10 = at(x1w, y0c)[channel];
            let p01 = at(x0w, y1c)[channel];
            let p11 = at(x1w, y1c)[channel];
            let top = p00 * (1.0 - tx) + p10 * tx;
            let bottom = p01 * (1.0 - tx) + p11 * tx;
            *slot = top * (1.0 - ty) + bottom * ty;
        }
        out
    }
}

/// Why a Radiance `.hdr` picture or an environment map was refused.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum HdriError {
    /// The Radiance header is not one we read.
    #[error("the HDRI file has no Radiance header")]
    MissingHeader,
    /// The format line is not 32-bit RGBE.
    #[error("the HDRI file names `{found}`; only 32-bit_rle_rgbe is read")]
    UnsupportedFormat {
        /// The format line the file carried.
        found: String,
    },
    /// The resolution line is missing or not `-Y height +X width`.
    #[error("the HDRI resolution line is not `-Y height +X width`: `{found}`")]
    Resolution {
        /// The line the file carried.
        found: String,
    },
    /// The picture's width or height is zero or beyond the cap.
    #[error("the HDRI picture is {width} by {height} pixels; each side is 1 to {MAX_HDRI_SIDE}")]
    Size {
        /// The width the file declared.
        width: u32,
        /// The height the file declared.
        height: u32,
    },
    /// The picture holds more texels than the cap allows.
    #[error("the HDRI picture is {width} by {height} pixels, over the {MAX_HDRI_PIXELS}-texel cap")]
    TooManyPixels {
        /// The width the file declared.
        width: u32,
        /// The height the file declared.
        height: u32,
    },
    /// The number of texels disagrees with the declared size.
    #[error("the HDRI picture is {width} by {height} but holds {found} texels")]
    Length {
        /// The declared width.
        width: u32,
        /// The declared height.
        height: u32,
        /// The number of texels found.
        found: usize,
    },
    /// A texel channel is not finite, is negative or is beyond the radiance cap.
    #[error("the HDRI texel {index} carries a radiance outside 0..={MAX_HDRI_RADIANCE}")]
    Texel {
        /// The texel's row-major index.
        index: usize,
    },
    /// The file ends before a scanline or its run-length data.
    #[error("the HDRI file ends inside a scanline")]
    Truncated,
    /// A run-length code repeats more bytes than a scanline holds.
    #[error("the HDRI scanline's run-length code runs past the row")]
    BadRun,
    /// The map's rotation is not finite.
    #[error("an HDRI map's rotation must be a finite angle")]
    Rotation,
    /// The map's intensity is outside its range.
    #[error("an HDRI map's intensity must be finite and inside 0..=1000")]
    Intensity,
}

/// Parses a Radiance RGBE `.hdr` picture into linear RGB texels.
///
/// The reader handles the standard `#?RADIANCE` header, `FORMAT=32-bit_rle_rgbe`, a `-Y height +X
/// width` resolution line, flat scanlines and the new-style run-length scanlines. Every size and
/// value is checked against the caps before an allocation is made.
pub fn parse_hdr(bytes: &[u8]) -> Result<HdriImage, HdriError> {
    let (header, rest) = split_header(bytes).ok_or(HdriError::MissingHeader)?;
    let Some(newline) = rest.iter().position(|byte| *byte == b'\n') else {
        return Err(HdriError::Resolution { found: String::new() });
    };
    let resolution_line = std::str::from_utf8(&rest[..newline]).unwrap_or("").trim_end_matches('\r').to_owned();
    let pixels = &rest[newline + 1..];
    let text = std::str::from_utf8(header).map_err(|_| HdriError::MissingHeader)?;
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let Some(first) = lines.next() else { return Err(HdriError::MissingHeader) };
    if !(first.starts_with("#?RADIANCE") || first.starts_with("#?RGBE")) {
        return Err(HdriError::MissingHeader);
    }
    let mut format: Option<String> = None;
    for line in lines {
        if let Some(value) = line.strip_prefix("FORMAT=") {
            format = Some(value.trim().to_owned());
        }
    }
    if let Some(found) = &format
        && !found.eq_ignore_ascii_case("32-bit_rle_rgbe")
    {
        return Err(HdriError::UnsupportedFormat { found: found.clone() });
    }
    let resolution = if resolution_line.starts_with("-Y ") || resolution_line.starts_with("+Y ") {
        resolution_line
    } else {
        return Err(HdriError::Resolution { found: resolution_line });
    };
    let (width, height, flipped) = parse_resolution(&resolution)?;
    if width == 0 || height == 0 || width > MAX_HDRI_SIDE || height > MAX_HDRI_SIDE {
        return Err(HdriError::Size { width, height });
    }
    if u64::from(width) * u64::from(height) > u64::from(MAX_HDRI_PIXELS) {
        return Err(HdriError::TooManyPixels { width, height });
    }
    let pixel_count = (width as usize).saturating_mul(height as usize);
    let mut rows: Vec<Vec<[f32; 3]>> = Vec::with_capacity(height as usize);
    let mut cursor = 0usize;
    let mut row_bytes = vec![0u8; width as usize * 4];
    for row in 0..height as usize {
        let start = cursor;
        let new_rle = (8..=32_767).contains(&width)
            && pixels.get(cursor..cursor + 4).is_some_and(|head| head[0] == 2 && head[1] == 2 && (head[2] & 0x80) == 0);
        if new_rle {
            let head_hi = pixels[cursor + 2] as u32;
            let head_lo = pixels[cursor + 3] as u32;
            if (head_hi << 8 | head_lo) != width {
                return Err(HdriError::BadRun);
            }
            cursor += 4;
            for channel in 0..4 {
                let mut x = 0usize;
                while x < width as usize {
                    let Some(&count) = pixels.get(cursor) else { return Err(HdriError::Truncated) };
                    cursor += 1;
                    if count > 128 {
                        let run = (count - 128) as usize;
                        let Some(&value) = pixels.get(cursor) else { return Err(HdriError::Truncated) };
                        cursor += 1;
                        if x + run > width as usize {
                            return Err(HdriError::BadRun);
                        }
                        for offset in 0..run {
                            row_bytes[(x + offset) * 4 + channel] = value;
                        }
                        x += run;
                    } else {
                        let run = count as usize;
                        if run == 0 || x + run > width as usize {
                            return Err(HdriError::BadRun);
                        }
                        let Some(data) = pixels.get(cursor..cursor + run) else { return Err(HdriError::Truncated) };
                        cursor += run;
                        for (offset, &value) in data.iter().enumerate() {
                            row_bytes[(x + offset) * 4 + channel] = value;
                        }
                        x += run;
                    }
                }
            }
        } else {
            let Some(flat) = pixels.get(start..start + width as usize * 4) else {
                return Err(HdriError::Truncated);
            };
            row_bytes.copy_from_slice(flat);
            cursor = start + width as usize * 4;
        }
        rows.push(decode_scanline(&row_bytes, width as usize, row * width as usize)?);
    }
    if flipped {
        rows.reverse();
    }
    let mut texels = Vec::with_capacity(pixel_count);
    for row in rows {
        texels.extend(row);
    }
    HdriImage::new(width, height, texels)
}

fn split_header(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let mut index = 0usize;
    while index + 1 < bytes.len() {
        if bytes[index] == b'\n' && bytes[index + 1] == b'\n' {
            return Some((&bytes[..index], &bytes[index + 2..]));
        }
        if index + 3 < bytes.len()
            && bytes[index] == b'\r'
            && bytes[index + 1] == b'\n'
            && bytes[index + 2] == b'\r'
            && bytes[index + 3] == b'\n'
        {
            return Some((&bytes[..index], &bytes[index + 4..]));
        }
        index += 1;
    }
    None
}

fn parse_resolution(line: &str) -> Result<(u32, u32, bool), HdriError> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let error = || HdriError::Resolution { found: line.to_owned() };
    if tokens.len() != 4 {
        return Err(error());
    }
    let height: u32 = tokens[1].parse().map_err(|_| error())?;
    let width: u32 = tokens[3].parse().map_err(|_| error())?;
    match (tokens[0], tokens[2]) {
        ("-Y", "+X") => Ok((width, height, false)),
        ("+Y", "+X") => Ok((width, height, true)),
        _ => Err(error()),
    }
}

fn decode_scanline(row: &[u8], width: usize, first_index: usize) -> Result<Vec<[f32; 3]>, HdriError> {
    let mut out = Vec::with_capacity(width);
    for x in 0..width {
        let base = x * 4;
        let (r, g, b, e) = (row[base], row[base + 1], row[base + 2], row[base + 3]);
        let texel = if e == 0 {
            [0.0f32, 0.0, 0.0]
        } else {
            let scale = 2.0f32.powi(i32::from(e) - 136);
            [f32::from(r) * scale, f32::from(g) * scale, f32::from(b) * scale]
        };
        if texel.iter().any(|channel| !channel.is_finite() || *channel > MAX_HDRI_RADIANCE) {
            return Err(HdriError::Texel { index: first_index + x });
        }
        out.push(texel);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn the_sky_zenith_matches_the_preetham_luminance_and_brightens_towards_the_sun() {
        let sky = Sky::new(90.0f32.to_radians(), 0.0, 2.5, 1.0).expect("a midday sky");
        let zenith = sky.zenith_luminance();
        // The analytic Preetham zenith luminance at T=2.5 and the sun at the zenith.
        let t = 2.5f64;
        let argument = (4.0 / 9.0 - t / 120.0) * std::f64::consts::PI;
        let expected = ((4.0453 * t - 4.9710) * argument.tan() - 0.2155 * t + 2.4192) / 20.0;
        assert!((f64::from(zenith) - expected).abs() < 1.0e-4, "zenith {zenith} vs {expected}");
        let up = sky.radiance(geom::DVec3::Z);
        assert!((up[0] - zenith * sky.zenith_color()[0]).abs() < 1.0e-5);
        let luminance = 0.2126 * up[0] + 0.7152 * up[1] + 0.0722 * up[2];
        assert!((luminance - zenith).abs() < 1.0e-4, "the zenith colour adds no energy: {luminance} vs {zenith}");

        let afternoon = Sky::new(45.0f32.to_radians(), 0.0, 2.5, 1.0).expect("an afternoon sky");
        let side = afternoon.radiance(geom::DVec3::new(1.0, 0.0, 0.35).normalize());
        let away = afternoon.radiance(geom::DVec3::new(-1.0, 0.0, 0.35).normalize());
        assert!(side[0] > away[0] * 1.15, "the sun side is brighter: {side:?} vs {away:?}");
        assert!(side[0] > afternoon.radiance(geom::DVec3::Z)[0], "the horizon is brighter than the zenith");
        assert_eq!(sky.radiance(-geom::DVec3::Z), [0.0; 3], "the ground of the sky is black");
        assert!(sky.sun_irradiance()[0] > 0.5, "the midday sun gives a direct beam");
        let night = Sky::new((-8.0f32).to_radians(), 0.0, 2.5, 1.0).expect("a twilight sky");
        assert_eq!(night.radiance(geom::DVec3::Z), [0.0, 0.0, 0.0]);
        assert_eq!(night.sun_irradiance(), [0.0; 3]);
    }

    #[test]
    fn a_higher_turbidity_warm_the_sky_and_a_hostile_sky_is_refused() {
        let clear = Sky::new(0.8, 0.0, 1.5, 1.0).expect("clear");
        let hazy = Sky::new(0.8, 0.0, 15.0, 1.0).expect("haze");
        let ratio = |sky: &Sky| sky.zenith_color()[0] / sky.zenith_color()[2];
        assert!(ratio(&hazy) > ratio(&clear), "haze is warmer than a clear sky");
        assert!(Sky::new(f32::NAN, 0.0, 2.0, 1.0).is_err());
        assert!(Sky::new(0.5, 0.0, 0.5, 1.0).is_err());
        assert!(Sky::new(0.5, 0.0, 2.0, -1.0).is_err());
        assert!(Sky::new(2.0, 0.0, 2.0, 1.0).is_err());
    }

    #[test]
    fn an_ies_table_interpolates_bilinearly_and_matches_its_axis() {
        let table = IesProfile {
            vertical_angles: vec![0.0, 45.0, 90.0],
            horizontal_angles: vec![0.0, 90.0],
            candela: vec![100.0, 60.0, 50.0, 30.0, 0.0, 0.0],
        };
        assert_eq!(table.validate(), Ok(()));
        assert!((table.candela_at(0.0, 0.0) - 100.0).abs() < 1.0e-5);
        assert!((table.candela_at(45.0, 0.0) - 80.0).abs() < 1.0e-5);
        assert!((table.candela_at(0.0, 22.5) - 75.0).abs() < 1.0e-5);
        assert!((table.candela_toward(geom::DVec3::NEG_Z) - 100.0).abs() < 1.0e-4);
        assert_eq!(table.candela_toward(geom::DVec3::NEG_Z * -1.0), 0.0);
        assert_eq!(table.candela_at(0.0, 100.0), 0.0);
        let uniform = IesProfile {
            vertical_angles: vec![0.0, 90.0, 180.0],
            horizontal_angles: vec![0.0, 360.0],
            candela: vec![100.0, 100.0, 100.0, 100.0, 100.0, 100.0],
        };
        assert!((uniform.mean_candela_sphere() - 100.0).abs() < 0.05, "{}", uniform.mean_candela_sphere());
        assert!((uniform.mean_candela_hemisphere() - 100.0).abs() < 0.05, "{}", uniform.mean_candela_hemisphere());
        let downward = IesProfile {
            vertical_angles: vec![0.0, 90.0, 180.0],
            horizontal_angles: vec![0.0],
            candela: vec![100.0, 0.0, 0.0],
        };
        let mean = downward.mean_candela_hemisphere();
        let expected = 100.0 * (1.0 - 2.0 / std::f32::consts::PI); // linear in theta, weighted by sin(theta)
        assert!((mean - expected).abs() < 0.2, "hemisphere mean {mean} near {expected}");
        assert!(downward.mean_candela_sphere() > 0.0);
        let bad =
            IesProfile { vertical_angles: vec![45.0, 0.0], horizontal_angles: vec![0.0], candela: vec![1.0, 2.0] };
        assert_eq!(bad.validate(), Err(IesProfileError::Angles));
    }

    #[test]
    fn a_radiance_picture_decodes_flat_and_rle_and_hostile_sizes_are_named() {
        // Flat 2 x 1 picture: red at 1.0 (128,0,0,129) and green at 0.5.
        let mut flat = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
        flat.extend_from_slice(&[128, 0, 0, 129, 0, 128, 0, 128]);
        let image = parse_hdr(&flat).expect("flat RGBE");
        assert_eq!((image.width(), image.height()), (2, 1));
        assert!((image.texels()[0][0] - 1.0).abs() < 1.0e-3, "{:?}", image.texels()[0]);
        assert!((image.texels()[1][1] - 0.5).abs() < 1.0e-3, "{:?}", image.texels()[1]);

        // New-style RLE 8 x 1, all channels run-length encoded.
        let mut rle = b"#?RGBE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 8\n".to_vec();
        rle.extend_from_slice(&[2, 2, 0, 8]);
        for channel in 0..4u8 {
            rle.push(128 + 8);
            rle.push(if channel == 3 { 129 } else { 128 });
        }
        let image = parse_hdr(&rle).expect("RLE RGBE");
        assert_eq!(image.texels().len(), 8);
        assert!(image.texels()[0].iter().all(|channel| (*channel - 1.0).abs() < 1.0e-3));

        assert_eq!(parse_hdr(b"not a radiance file").expect_err("header"), HdriError::MissingHeader);
        let unsupported = b"#?RADIANCE\nFORMAT=32-bit_rle_xyze\n\n-Y 1 +X 1\n".to_vec();
        assert!(matches!(parse_hdr(&unsupported), Err(HdriError::UnsupportedFormat { .. })));
        let huge = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 20000 +X 20000\n".to_vec();
        let error = parse_hdr(&huge).expect_err("huge picture");
        assert!(error.to_string().contains("20000"), "{error}");
        let big = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 8192 +X 8192\n".to_vec();
        let error = parse_hdr(&big).expect_err("too many pixels");
        assert!(error.to_string().contains("texel cap"), "{error}");
        let truncated = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n\x80\x00".to_vec();
        assert_eq!(parse_hdr(&truncated), Err(HdriError::Truncated));
    }

    #[test]
    fn an_environment_map_rotates_its_uv_and_scales_its_radiance() {
        let image = HdriImage::new(4, 2, vec![[1.0, 0.0, 0.0]; 8]).expect("an image");
        let map = EnvironmentMap::new(image, std::f32::consts::FRAC_PI_2, 2.0).expect("a map");
        let (u, v) = map.uv(geom::DVec3::X);
        assert!((u - 0.75).abs() < 1.0e-5, "a quarter turn moves +X to u = 0.75: {u}");
        assert!((v - 0.5).abs() < 1.0e-5);
        assert_eq!(map.radiance(geom::DVec3::X), [2.0, 0.0, 0.0]);
        assert!(EnvironmentMap::new(HdriImage::new(1, 1, vec![[0.0; 3]]).expect("a texel"), f32::NAN, 1.0).is_err());
    }
}
