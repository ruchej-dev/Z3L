//! The look of a finished render: a curve, a look, and the lens that ends in a PNG.
//!
//! The tracer returns linear radiance (`Image`); everything a person recognises as the *photograph* —
//! the filmic curve, white balance, a little contrast and saturation, soft glare from the bright
//! windows and lamps, a vignette and a trace of fringing — happens here, after the trace and before
//! the eight-bit file (Y22). The defaults are exactly the picture the crate wrote before this module
//! existed: the Narkowicz ACES fit, neutral white balance, no glare and no lens. Every stage is
//! skipped when its number is neutral, and the default path calls the old map byte for byte, so a
//! render with no look named does not move a code value.
//!
//! The stages run in one order: white balance and exposure on linear radiance, glare added to linear
//! radiance, the curve, contrast and saturation in display-referred values, vignette and chromatic
//! fringing on the display picture, then the sRGB transfer function and the eight bits. The AgX-like
//! curve is an inset matrix, a base-2 log encoding clamped to a fixed range, a smoothstep contrast
//! and a 2.2 power before the outset matrix; it is monotone, bounded in zero to one, and it rolls
//! highlights off more slowly than the ACES fit.
//!
//! Refuses: a number that is not finite or outside its bound is a [`FinalError::Look`] sentence naming
//! the field and both ends, never a silently clamped look or a black image.
//!
//! Changes when: the curve, the look stages or their bounds change.

use crate::FinalError;
use crate::image::{Image, aces, srgb, to_byte};

/// The filmic curve that turns linear radiance into display-referred light.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Curve {
    /// Today's Narkowicz ACES fit, the curve the crate has always written.
    #[default]
    Filmic,
    /// An AgX-like curve: inset, base-2 log, smoothstep contrast, 2.2 power and outset.
    Agx,
}

impl Curve {
    /// Parses the CLI's word for a curve, refusing anything else rather than guessing.
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "filmic" => Some(Self::Filmic),
            "agx" => Some(Self::Agx),
            _ => None,
        }
    }

    /// The word the CLI and the metadata print.
    pub fn name(self) -> &'static str {
        match self {
            Self::Filmic => "filmic",
            Self::Agx => "agx",
        }
    }
}

/// The smallest white-balance temperature, in kelvin.
pub const MIN_TEMPERATURE: f32 = 2_000.0;
/// The largest white-balance temperature, in kelvin.
pub const MAX_TEMPERATURE: f32 = 12_000.0;
/// The temperature at which white balance is neutral, in kelvin.
pub const NEUTRAL_TEMPERATURE: f32 = 6_500.0;
/// The largest green-magenta tint either way, in percent.
pub const MAX_TINT: f32 = 100.0;
/// The largest glare threshold, in linear radiance.
pub const MAX_BLOOM_THRESHOLD: f32 = 16.0;
/// The smallest glare radius, in pixels.
pub const MIN_BLOOM_RADIUS: f32 = 1.0;
/// The largest glare radius, in pixels.
pub const MAX_BLOOM_RADIUS: f32 = 64.0;
/// The largest glare strength, in percent.
pub const MAX_BLOOM_PERCENT: f32 = 100.0;
/// The smallest contrast trim, in percent of today's value.
pub const MIN_CONTRAST_PERCENT: f32 = 50.0;
/// The largest contrast trim, in percent of today's value.
pub const MAX_CONTRAST_PERCENT: f32 = 150.0;
/// The largest saturation trim, in percent of today's value.
pub const MAX_SATURATION_PERCENT: f32 = 200.0;
/// The largest vignette, in percent.
pub const MAX_VIGNETTE_PERCENT: f32 = 100.0;
/// The largest chromatic aberration, in percent.
pub const MAX_ABERRATION_PERCENT: f32 = 100.0;
/// The smallest accepted coefficient of a camera look's colour matrix.
pub const MIN_LOOK_MATRIX: f32 = -2.0;
/// The largest accepted coefficient of a camera look's colour matrix.
pub const MAX_LOOK_MATRIX: f32 = 2.0;
/// The number of control points in a camera look's tone curve.
pub const LOOK_TONE_POINTS: usize = 5;
/// The largest accepted start radius of a camera look's vignette.
pub const MAX_LOOK_VIGNETTE_RADIUS: f32 = 0.95;
/// The smallest accepted falloff exponent of a camera look's vignette.
pub const MIN_LOOK_VIGNETTE_FALLOFF: f32 = 0.5;
/// The largest accepted falloff exponent of a camera look's vignette.
pub const MAX_LOOK_VIGNETTE_FALLOFF: f32 = 4.0;
/// The largest accepted luminance grain amplitude.
pub const MAX_LOOK_GRAIN_LUMINANCE: f32 = 0.2;
/// The largest accepted chroma grain amplitude.
pub const MAX_LOOK_GRAIN_CHROMA: f32 = 0.2;
/// The smallest accepted grain cell size.
pub const MIN_LOOK_GRAIN_SIZE: f32 = 0.25;
/// The largest accepted grain cell size.
pub const MAX_LOOK_GRAIN_SIZE: f32 = 4.0;

const IDENTITY_MATRIX: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
const IDENTITY_TONE: [f32; LOOK_TONE_POINTS] = [0.0, 0.25, 0.5, 0.75, 1.0];

/// The look a finished render is toned with (Y22).
///
/// Every number is kept inside its bound by the constructors, so the tone map never meets a hostile
/// value; the defaults are neutral and reproduce the picture the crate wrote before the look existed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    curve: Curve,
    temperature: f32,
    tint: f32,
    bloom: f32,
    bloom_threshold: f32,
    bloom_radius: f32,
    contrast: f32,
    saturation: f32,
    vignette: f32,
    aberration: f32,
    color_matrix: [f32; 9],
    tone_curve: [f32; LOOK_TONE_POINTS],
    profile_vignette_strength: f32,
    profile_vignette_radius: f32,
    profile_vignette_falloff: f32,
    transmission: f32,
    grain_luminance: f32,
    grain_chroma: f32,
    grain_size: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self::new()
    }
}

impl Look {
    /// The neutral look: today's curve, neutral white balance, no glare, no lens and no trim.
    pub fn new() -> Self {
        Self {
            curve: Curve::Filmic,
            temperature: NEUTRAL_TEMPERATURE,
            tint: 0.0,
            bloom: 0.0,
            bloom_threshold: 1.0,
            bloom_radius: 16.0,
            contrast: 100.0,
            saturation: 100.0,
            vignette: 0.0,
            aberration: 0.0,
            color_matrix: IDENTITY_MATRIX,
            tone_curve: IDENTITY_TONE,
            profile_vignette_strength: 0.0,
            profile_vignette_radius: 0.5,
            profile_vignette_falloff: 2.0,
            transmission: 1.0,
            grain_luminance: 0.0,
            grain_chroma: 0.0,
            grain_size: 1.0,
        }
    }

    /// The same look with the filmic curve chosen.
    pub fn with_curve(mut self, curve: Curve) -> Self {
        self.curve = curve;
        self
    }

    /// The same look with white balance at `kelvin`, refused outside its range.
    pub fn with_temperature(mut self, kelvin: f32) -> Result<Self, FinalError> {
        self.temperature = bounded("temperature", kelvin, MIN_TEMPERATURE, MAX_TEMPERATURE)?;
        Ok(self)
    }

    /// The same look with a green-magenta trim, refused outside its range.
    pub fn with_tint(mut self, tint: f32) -> Result<Self, FinalError> {
        self.tint = bounded("tint", tint, -MAX_TINT, MAX_TINT)?;
        Ok(self)
    }

    /// The same look with glare strength in percent, refused outside its range.
    pub fn with_bloom(mut self, percent: f32) -> Result<Self, FinalError> {
        self.bloom = bounded("bloom", percent, 0.0, MAX_BLOOM_PERCENT)?;
        Ok(self)
    }

    /// The same look with a glare threshold in linear radiance, refused outside its range.
    pub fn with_bloom_threshold(mut self, threshold: f32) -> Result<Self, FinalError> {
        self.bloom_threshold = bounded("bloom threshold", threshold, 0.0, MAX_BLOOM_THRESHOLD)?;
        Ok(self)
    }

    /// The same look with a glare radius in pixels, refused outside its range.
    pub fn with_bloom_radius(mut self, radius: f32) -> Result<Self, FinalError> {
        self.bloom_radius = bounded("bloom radius", radius, MIN_BLOOM_RADIUS, MAX_BLOOM_RADIUS)?;
        Ok(self)
    }

    /// The same look with a contrast trim in percent, refused outside its range.
    pub fn with_contrast(mut self, percent: f32) -> Result<Self, FinalError> {
        self.contrast = bounded("contrast", percent, MIN_CONTRAST_PERCENT, MAX_CONTRAST_PERCENT)?;
        Ok(self)
    }

    /// The same look with a saturation trim in percent, refused outside its range.
    pub fn with_saturation(mut self, percent: f32) -> Result<Self, FinalError> {
        self.saturation = bounded("saturation", percent, 0.0, MAX_SATURATION_PERCENT)?;
        Ok(self)
    }

    /// The same look with a vignette in percent, refused outside its range.
    pub fn with_vignette(mut self, percent: f32) -> Result<Self, FinalError> {
        self.vignette = bounded("vignette", percent, 0.0, MAX_VIGNETTE_PERCENT)?;
        Ok(self)
    }

    /// The same look with chromatic aberration in percent, refused outside its range.
    pub fn with_aberration(mut self, percent: f32) -> Result<Self, FinalError> {
        self.aberration = bounded("aberration", percent, 0.0, MAX_ABERRATION_PERCENT)?;
        Ok(self)
    }

    /// The same look with a linear colour matrix (row-major), refused outside its bounds.
    pub fn with_color_matrix(mut self, matrix: [f32; 9]) -> Result<Self, FinalError> {
        for value in matrix {
            bounded("colour matrix", value, MIN_LOOK_MATRIX, MAX_LOOK_MATRIX)?;
        }
        self.color_matrix = matrix;
        Ok(self)
    }

    /// The same look with a five-point tone curve, refused when out of range or not monotone.
    pub fn with_tone_curve(mut self, tone: [f32; LOOK_TONE_POINTS]) -> Result<Self, FinalError> {
        for value in tone {
            bounded("tone curve", value, 0.0, 1.0)?;
        }
        if tone.windows(2).any(|pair| pair[1] < pair[0]) {
            return Err(FinalError::Look { field: "tone curve", value: tone[0], min: 0.0, max: 1.0 });
        }
        self.tone_curve = tone;
        Ok(self)
    }

    /// The same look with a radial camera-look vignette, refused outside its bounds.
    pub fn with_profile_vignette(mut self, strength: f32, radius: f32, falloff: f32) -> Result<Self, FinalError> {
        self.profile_vignette_strength = bounded("vignette strength", strength, 0.0, 1.0)?;
        self.profile_vignette_radius = bounded("vignette radius", radius, 0.0, MAX_LOOK_VIGNETTE_RADIUS)?;
        self.profile_vignette_falloff =
            bounded("vignette falloff", falloff, MIN_LOOK_VIGNETTE_FALLOFF, MAX_LOOK_VIGNETTE_FALLOFF)?;
        Ok(self)
    }

    /// The same look with a lens transmission ratio `tau` in `(0, 1]`.
    pub fn with_transmission(mut self, tau: f32) -> Result<Self, FinalError> {
        if !tau.is_finite() || tau <= 0.0 || tau > 1.0 {
            return Err(FinalError::Look { field: "transmission", value: tau, min: 0.0, max: 1.0 });
        }
        self.transmission = tau;
        Ok(self)
    }

    /// The same look with deterministic display-referred grain, refused outside its bounds.
    pub fn with_grain(mut self, luminance: f32, chroma: f32, size: f32) -> Result<Self, FinalError> {
        self.grain_luminance = bounded("grain luminance", luminance, 0.0, MAX_LOOK_GRAIN_LUMINANCE)?;
        self.grain_chroma = bounded("grain chroma", chroma, 0.0, MAX_LOOK_GRAIN_CHROMA)?;
        self.grain_size = bounded("grain size", size, MIN_LOOK_GRAIN_SIZE, MAX_LOOK_GRAIN_SIZE)?;
        Ok(self)
    }

    /// The linear colour matrix, row-major.
    pub const fn color_matrix(&self) -> [f32; 9] {
        self.color_matrix
    }

    /// The five-point tone curve.
    pub const fn tone_curve(&self) -> [f32; LOOK_TONE_POINTS] {
        self.tone_curve
    }

    /// The camera-look vignette strength, radius and falloff.
    pub const fn profile_vignette(&self) -> (f32, f32, f32) {
        (self.profile_vignette_strength, self.profile_vignette_radius, self.profile_vignette_falloff)
    }

    /// The lens transmission ratio `tau`.
    pub const fn transmission(&self) -> f32 {
        self.transmission
    }

    /// The grain luminance, chroma and cell size.
    pub const fn grain(&self) -> (f32, f32, f32) {
        (self.grain_luminance, self.grain_chroma, self.grain_size)
    }

    /// The curve the look ends in.
    pub fn curve(&self) -> Curve {
        self.curve
    }

    /// White balance in kelvin.
    pub fn temperature(&self) -> f32 {
        self.temperature
    }

    /// Green-magenta tint in percent.
    pub fn tint(&self) -> f32 {
        self.tint
    }

    /// Glare strength in percent.
    pub fn bloom(&self) -> f32 {
        self.bloom
    }

    /// Glare threshold in linear radiance.
    pub fn bloom_threshold(&self) -> f32 {
        self.bloom_threshold
    }

    /// Glare reach in pixels.
    pub fn bloom_radius(&self) -> f32 {
        self.bloom_radius
    }

    /// Contrast trim in percent.
    pub fn contrast(&self) -> f32 {
        self.contrast
    }

    /// Saturation trim in percent.
    pub fn saturation(&self) -> f32 {
        self.saturation
    }

    /// Vignette in percent.
    pub fn vignette(&self) -> f32 {
        self.vignette
    }

    /// Chromatic aberration in percent.
    pub fn aberration(&self) -> f32 {
        self.aberration
    }

    /// Whether every stage is neutral, which is the path that writes today's picture unchanged.
    pub fn is_neutral(&self) -> bool {
        self.curve == Curve::Filmic
            && self.temperature == NEUTRAL_TEMPERATURE
            && self.tint == 0.0
            && self.bloom == 0.0
            && self.contrast == 100.0
            && self.saturation == 100.0
            && self.vignette == 0.0
            && self.aberration == 0.0
            && self.color_matrix == IDENTITY_MATRIX
            && self.tone_curve == IDENTITY_TONE
            && self.profile_vignette_strength == 0.0
            && self.transmission == 1.0
            && self.grain_luminance == 0.0
            && self.grain_chroma == 0.0
    }

    /// The display-linear picture of `image` at `exposure`, after every look stage.
    ///
    /// Display-linear means after the curve and the trims, before the sRGB transfer function; the
    /// chromatic stage resamples this buffer, so it is a separate pass rather than an inline map.
    pub fn display(&self, image: &Image, exposure: f32) -> Vec<[f32; 3]> {
        let exposure = if exposure.is_finite() && exposure > 0.0 { exposure } else { 1.0 };
        let width = image.width() as usize;
        let height = image.height() as usize;
        let mut linear: Vec<[f32; 3]> = image.linear().to_vec();
        let matrix_active = self.color_matrix != IDENTITY_MATRIX;
        if matrix_active {
            let m = self.color_matrix;
            for pixel in &mut linear {
                let [r, g, b] = *pixel;
                *pixel = [
                    (m[0] * r + m[1] * g + m[2] * b).max(0.0),
                    (m[3] * r + m[4] * g + m[5] * b).max(0.0),
                    (m[6] * r + m[7] * g + m[8] * b).max(0.0),
                ];
            }
        }
        let transmission = self.transmission;
        let white = self.white_balance();
        let wb_active = white != [1.0; 3];
        for pixel in &mut linear {
            if wb_active {
                pixel[0] *= white[0];
                pixel[1] *= white[1];
                pixel[2] *= white[2];
            }
            let gain = exposure * transmission;
            pixel[0] *= gain;
            pixel[1] *= gain;
            pixel[2] *= gain;
        }
        if self.bloom > 0.0 && width > 0 && height > 0 {
            add_bloom(&mut linear, width, height, self.bloom_threshold, self.bloom_radius, self.bloom / 100.0);
        }
        let contrast = self.contrast / 100.0;
        let saturation = self.saturation / 100.0;
        let trims = contrast != 1.0 || saturation != 1.0;
        let mut display: Vec<[f32; 3]> = Vec::with_capacity(linear.len());
        for pixel in &linear {
            let mapped = match self.curve {
                Curve::Filmic => pixel.map(aces),
                Curve::Agx => agx(*pixel),
            };
            let mut value = [mapped[0].clamp(0.0, 1.0), mapped[1].clamp(0.0, 1.0), mapped[2].clamp(0.0, 1.0)];
            if self.tone_curve != IDENTITY_TONE {
                value = value.map(|channel| tone_curve(channel, &self.tone_curve));
            }
            if trims {
                if saturation != 1.0 {
                    let light = value[0] * 0.2126 + value[1] * 0.7152 + value[2] * 0.0722;
                    value = value.map(|channel| (light + (channel - light) * saturation).clamp(0.0, 1.0));
                }
                if contrast != 1.0 {
                    value = value.map(|channel| ((channel - 0.18) * contrast + 0.18).clamp(0.0, 1.0));
                }
            }
            display.push(value);
        }
        if self.vignette > 0.0 && width > 0 && height > 0 {
            let strength = self.vignette / 100.0;
            let cx = (width as f32 - 1.0) * 0.5;
            let cy = (height as f32 - 1.0) * 0.5;
            let reach = (cx * cx + cy * cy).sqrt().max(1.0);
            for y in 0..height {
                for x in 0..width {
                    let dx = x as f32 - cx;
                    let dy = y as f32 - cy;
                    let radius = (dx * dx + dy * dy).sqrt() / reach;
                    let t = ((radius - 0.35) / 0.65).clamp(0.0, 1.0);
                    let factor = 1.0 - strength * t * t * (3.0 - 2.0 * t);
                    if let Some(pixel) = display.get_mut(y * width + x) {
                        *pixel = [pixel[0] * factor, pixel[1] * factor, pixel[2] * factor];
                    }
                }
            }
        }
        if self.aberration > 0.0 && width > 1 && height > 1 && self.aberration <= MAX_ABERRATION_PERCENT {
            let amount = self.aberration / 100.0 * 0.01;
            let cx = (width as f32 - 1.0) * 0.5;
            let cy = (height as f32 - 1.0) * 0.5;
            let reach = (cx * cx + cy * cy).sqrt().max(1.0);
            let source = display.clone();
            for y in 0..height {
                for x in 0..width {
                    let dx = (x as f32 - cx) / reach;
                    let dy = (y as f32 - cy) / reach;
                    let r2 = dx * dx + dy * dy;
                    let shift = amount * r2;
                    let red = sample_bilinear(
                        &source,
                        width,
                        height,
                        x as f32 - dx * shift * reach,
                        y as f32 - dy * shift * reach,
                    );
                    let blue = sample_bilinear(
                        &source,
                        width,
                        height,
                        x as f32 + dx * shift * reach,
                        y as f32 + dy * shift * reach,
                    );
                    if let Some(pixel) = display.get_mut(y * width + x) {
                        pixel[0] = red[0];
                        pixel[2] = blue[2];
                    }
                }
            }
        }
        if self.profile_vignette_strength > 0.0 && width > 0 && height > 0 {
            let strength = self.profile_vignette_strength;
            let inner = self.profile_vignette_radius.clamp(0.0, MAX_LOOK_VIGNETTE_RADIUS);
            let falloff = self.profile_vignette_falloff;
            let cx = (width as f32 - 1.0) * 0.5;
            let cy = (height as f32 - 1.0) * 0.5;
            let reach = (cx * cx + cy * cy).sqrt().max(1.0);
            for y in 0..height {
                for x in 0..width {
                    let dx = x as f32 - cx;
                    let dy = y as f32 - cy;
                    let radius = (dx * dx + dy * dy).sqrt() / reach;
                    let t = ((radius - inner) / (1.0 - inner).max(1.0e-4)).clamp(0.0, 1.0);
                    let factor = 1.0 - strength * t.powf(falloff);
                    if let Some(pixel) = display.get_mut(y * width + x) {
                        *pixel = [pixel[0] * factor, pixel[1] * factor, pixel[2] * factor];
                    }
                }
            }
        }
        if (self.grain_luminance > 0.0 || self.grain_chroma > 0.0) && width > 0 && height > 0 {
            let size = self.grain_size.max(MIN_LOOK_GRAIN_SIZE);
            for y in 0..height {
                for x in 0..width {
                    let cell_x = (x as f32 / size).floor() as u32;
                    let cell_y = (y as f32 / size).floor() as u32;
                    let luma = hash_noise(cell_x, cell_y, 0) * self.grain_luminance;
                    let chroma_r = hash_noise(cell_x, cell_y, 1) * self.grain_chroma;
                    let chroma_g = hash_noise(cell_x, cell_y, 2) * self.grain_chroma;
                    let chroma_b = hash_noise(cell_x, cell_y, 3) * self.grain_chroma;
                    if let Some(pixel) = display.get_mut(y * width + x) {
                        pixel[0] = (pixel[0] + luma + chroma_r).clamp(0.0, 1.0);
                        pixel[1] = (pixel[1] + luma + chroma_g).clamp(0.0, 1.0);
                        pixel[2] = (pixel[2] + luma + chroma_b).clamp(0.0, 1.0);
                    }
                }
            }
        }
        display
    }

    /// The eight-bit RGBA pixels of `image` at `exposure` under this look.
    pub fn to_rgba8(&self, image: &Image, exposure: f32) -> Vec<u8> {
        if self.is_neutral() {
            return image.to_rgba8(exposure);
        }
        let display = self.display(image, exposure);
        let mut bytes = Vec::with_capacity(display.len().saturating_mul(4));
        for pixel in display {
            let [red, green, blue] = pixel.map(srgb).map(to_byte);
            bytes.extend_from_slice(&[red, green, blue, 255]);
        }
        bytes
    }

    /// The RGB multipliers of white balance, exactly one at the neutral temperature and tint.
    fn white_balance(&self) -> [f32; 3] {
        if self.temperature == NEUTRAL_TEMPERATURE && self.tint == 0.0 {
            return [1.0; 3];
        }
        let neutral = kelvin_rgb(NEUTRAL_TEMPERATURE);
        let warm = kelvin_rgb(self.temperature);
        let mut scale =
            [neutral[0] / warm[0].max(1.0e-4), neutral[1] / warm[1].max(1.0e-4), neutral[2] / warm[2].max(1.0e-4)];
        if self.tint != 0.0 {
            let t = self.tint / MAX_TINT;
            scale[1] *= 1.0 - 0.3 * t;
            scale[0] *= 1.0 + 0.15 * t;
            scale[2] *= 1.0 + 0.15 * t;
        }
        scale
    }
}

/// One sample of a five-point tone curve at `value`, linear between the fixed knots.
fn tone_curve(value: f32, points: &[f32; LOOK_TONE_POINTS]) -> f32 {
    let x = value.clamp(0.0, 1.0) * (LOOK_TONE_POINTS - 1) as f32;
    let index = (x.floor() as usize).min(LOOK_TONE_POINTS - 2);
    let t = x - index as f32;
    let low = points[index];
    let high = points[index + 1];
    (low + (high - low) * t).clamp(0.0, 1.0)
}

/// A deterministic noise sample in `-1..=1` from a pixel cell and a channel salt.
fn hash_noise(x: u32, y: u32, salt: u32) -> f32 {
    let mut h = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA6B) ^ salt.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7FEB_352D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846C_A68B);
    h ^= h >> 16;
    (h as f32 / u32::MAX as f32) * 2.0 - 1.0
}

/// A bounded look number, refused by name when it is not finite or outside its range.
fn bounded(field: &'static str, value: f32, min: f32, max: f32) -> Result<f32, FinalError> {
    if !value.is_finite() || value < min || value > max {
        return Err(FinalError::Look { field, value, min, max });
    }
    Ok(value)
}

/// A black body's RGB at `kelvin`, from the published Tanner Helland fit, on zero to one.
fn kelvin_rgb(kelvin: f32) -> [f32; 3] {
    let t = (kelvin.clamp(1_000.0, 40_000.0)) / 100.0;
    let red = if t <= 66.0 { 255.0 } else { 329.698_73 * (t - 60.0).powf(-0.133_204_76) };
    let green = if t <= 66.0 { 99.470_8 * t.ln() - 161.119_57 } else { 288.122_16 * (t - 60.0).powf(-0.075_514_846) };
    let blue = if t >= 66.0 {
        255.0
    } else if t <= 19.0 {
        0.0
    } else {
        138.517_73 * (t - 10.0).ln() - 305.044_8
    };
    [red.clamp(0.0, 255.0) / 255.0, green.clamp(0.0, 255.0) / 255.0, blue.clamp(0.0, 255.0) / 255.0]
}

/// The AgX-like filmic curve: inset, base-2 log over a fixed range, smoothstep contrast, 2.2 power
/// and outset. Linear in, display-linear out in zero to one and monotone in every channel.
fn agx(rgb: [f32; 3]) -> [f32; 3] {
    const INSET: [[f32; 3]; 3] = [
        [0.842_479_06, 0.078_433_6, 0.079_223_75],
        [0.042_328_24, 0.878_468_64, 0.079_166_13],
        [0.042_375_65, 0.078_433_6, 0.879_143],
    ];
    const OUTSET: [[f32; 3]; 3] = [
        [1.196_879_8, -0.098_020_81, -0.099_005_37],
        [-0.052_896_14, 1.151_302_7, -0.098_386_29],
        [-0.052_896_14, -0.098_020_81, 1.151_518_2],
    ];
    let apply = |matrix: &[[f32; 3]; 3], value: [f32; 3]| -> [f32; 3] {
        [
            matrix[0][0] * value[0] + matrix[0][1] * value[1] + matrix[0][2] * value[2],
            matrix[1][0] * value[0] + matrix[1][1] * value[1] + matrix[1][2] * value[2],
            matrix[2][0] * value[0] + matrix[2][1] * value[1] + matrix[2][2] * value[2],
        ]
    };
    let inset = apply(&INSET, rgb);
    let encoded = inset.map(|channel| {
        let t = ((channel.max(1.0e-10).log2() + 10.0) / 16.5).clamp(0.0, 1.0);
        let smooth = t * t * (3.0 - 2.0 * t);
        smooth.powf(2.2)
    });
    let out = apply(&OUTSET, encoded);
    [out[0].clamp(0.0, 1.0), out[1].clamp(0.0, 1.0), out[2].clamp(0.0, 1.0)]
}

/// Adds the glare of the bright pixels to `linear`: thresholded luminance, a coarse Gaussian reach
/// and a bilinear upsampling. A pixel at or below the threshold contributes nothing, so blacks stay
/// black and no constant is ever added to the picture.
fn add_bloom(linear: &mut [[f32; 3]], width: usize, height: usize, threshold: f32, radius: f32, strength: f32) {
    let longest = width.max(height).max(1);
    let mut stride = 1usize;
    while longest.div_ceil(stride) > 256 {
        stride = stride.saturating_mul(2);
    }
    let coarse_width = width.div_ceil(stride);
    let coarse_height = height.div_ceil(stride);
    let mut bright = vec![[0.0f32; 3]; coarse_width.saturating_mul(coarse_height)];
    for y in 0..height {
        let row = y * width;
        let coarse_row = (y / stride) * coarse_width;
        for x in 0..width {
            let Some(pixel) = linear.get(row + x).copied() else { continue };
            let light = pixel[0] * 0.2126 + pixel[1] * 0.7152 + pixel[2] * 0.0722;
            if light > threshold && light > 1.0e-6 {
                let share = 1.0 - threshold / light;
                let area = (stride * stride) as f32;
                if let Some(slot) = bright.get_mut(coarse_row + x / stride) {
                    slot[0] += pixel[0] * share / area;
                    slot[1] += pixel[1] * share / area;
                    slot[2] += pixel[2] * share / area;
                }
            }
        }
    }
    let sigma = (radius / stride as f32).max(0.5);
    let reach = ((sigma * 3.0).ceil() as usize).min(96);
    let mut kernel = vec![0.0f32; reach * 2 + 1];
    let mut total = 0.0f32;
    for (index, weight) in kernel.iter_mut().enumerate() {
        let offset = index as f32 - reach as f32;
        let value = (-(offset * offset) / (2.0 * sigma * sigma)).exp();
        *weight = value;
        total += value;
    }
    if total > 0.0 {
        for weight in &mut kernel {
            *weight /= total;
        }
    }
    let mut horizontal = vec![[0.0f32; 3]; bright.len()];
    for y in 0..coarse_height {
        for x in 0..coarse_width {
            let mut sum = [0.0f32; 3];
            for (index, weight) in kernel.iter().enumerate() {
                let sx = (x as isize + index as isize - reach as isize).clamp(0, coarse_width as isize - 1) as usize;
                if let Some(pixel) = bright.get(y * coarse_width + sx) {
                    sum[0] += pixel[0] * weight;
                    sum[1] += pixel[1] * weight;
                    sum[2] += pixel[2] * weight;
                }
            }
            horizontal[y * coarse_width + x] = sum;
        }
    }
    let mut blurred = vec![[0.0f32; 3]; bright.len()];
    for y in 0..coarse_height {
        for x in 0..coarse_width {
            let mut sum = [0.0f32; 3];
            for (index, weight) in kernel.iter().enumerate() {
                let sy = (y as isize + index as isize - reach as isize).clamp(0, coarse_height as isize - 1) as usize;
                if let Some(pixel) = horizontal.get(sy * coarse_width + x) {
                    sum[0] += pixel[0] * weight;
                    sum[1] += pixel[1] * weight;
                    sum[2] += pixel[2] * weight;
                }
            }
            blurred[y * coarse_width + x] = sum;
        }
    }
    let scale = stride as f32;
    for y in 0..height {
        let gy = (y as f32 + 0.5) / scale - 0.5;
        for x in 0..width {
            let gx = (x as f32 + 0.5) / scale - 0.5;
            let glow = sample_coarse(&blurred, coarse_width, coarse_height, gx, gy);
            if let Some(pixel) = linear.get_mut(y * width + x) {
                pixel[0] += glow[0] * strength;
                pixel[1] += glow[1] * strength;
                pixel[2] += glow[2] * strength;
            }
        }
    }
}

/// One bilinear sample of the coarse glare buffer, clamped to its edge.
fn sample_coarse(buffer: &[[f32; 3]], width: usize, height: usize, x: f32, y: f32) -> [f32; 3] {
    if width == 0 || height == 0 {
        return [0.0; 3];
    }
    let fx = x.clamp(0.0, (width - 1) as f32);
    let fy = y.clamp(0.0, (height - 1) as f32);
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(width - 1);
    let y1 = (y0 + 1).min(height - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let at = |px: usize, py: usize| buffer.get(py * width + px).copied().unwrap_or([0.0; 3]);
    let a = at(x0, y0);
    let b = at(x1, y0);
    let c = at(x0, y1);
    let d = at(x1, y1);
    let mut out = [0.0f32; 3];
    for channel in 0..3 {
        let top = a[channel] * (1.0 - tx) + b[channel] * tx;
        let bottom = c[channel] * (1.0 - tx) + d[channel] * tx;
        out[channel] = top * (1.0 - ty) + bottom * ty;
    }
    out
}

/// One bilinear sample of a full-resolution display buffer, clamped to its edge.
fn sample_bilinear(buffer: &[[f32; 3]], width: usize, height: usize, x: f32, y: f32) -> [f32; 3] {
    sample_coarse(buffer, width, height, x, y)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn picture() -> Image {
        Image::from_linear(
            3,
            3,
            &[
                [0.0, 0.0, 0.0],
                [0.5, 0.5, 0.5],
                [40.0, 10.0, 1.0],
                [0.02, 0.04, 0.08],
                [0.18, 0.18, 0.18],
                [2.0, 0.5, 0.1],
                [0.0, 0.0, 0.0],
                [1.0, 1.0, 1.0],
                [0.3, 0.2, 0.1],
            ],
        )
        .expect("a small picture")
    }

    #[test]
    fn the_default_look_is_the_picture_of_today_byte_for_byte() {
        let image = picture();
        for exposure in [0.5, 1.0, 4.0] {
            assert_eq!(Look::new().to_rgba8(&image, exposure), image.to_rgba8(exposure));
        }
        assert!(Look::new().is_neutral());
    }

    #[test]
    fn every_look_number_refuses_a_hostile_value_by_name() {
        let cases: [(&str, Result<Look, FinalError>); 8] = [
            ("temperature", Look::new().with_temperature(100.0)),
            ("temperature", Look::new().with_temperature(f32::NAN)),
            ("tint", Look::new().with_tint(101.0)),
            ("bloom", Look::new().with_bloom(-1.0)),
            ("bloom threshold", Look::new().with_bloom_threshold(99.0)),
            ("bloom radius", Look::new().with_bloom_radius(0.0)),
            ("contrast", Look::new().with_contrast(10.0)),
            ("saturation", Look::new().with_saturation(300.0)),
        ];
        for (field, result) in cases {
            let error = result.expect_err("a hostile look number is refused");
            assert!(matches!(error, FinalError::Look { .. }), "{field}: {error}");
            assert!(error.to_string().contains(field), "the sentence names the field: {error}");
        }
        assert!(Look::new().with_vignette(100.0).is_ok());
        assert!(Look::new().with_aberration(100.0).is_ok());
        assert!(Look::new().with_aberration(101.0).is_err());
    }

    #[test]
    fn the_two_curves_are_monotone_and_bounded() {
        let image = picture();
        for curve in [Curve::Filmic, Curve::Agx] {
            let look = Look::new().with_curve(curve);
            let pixels = look.to_rgba8(&image, 1.0);
            assert_eq!(pixels.len(), 3 * 3 * 4);
            // A ramp of radiance stays inside the display range and never goes backwards.
            let mut previous = -1.0f32;
            for step in 0..200 {
                let value = step as f32 * 0.08;
                let ramp = Image::from_linear(1, 1, &[[value, value, value]]).expect("a pixel");
                let byte = look.to_rgba8(&ramp, 1.0)[0];
                let as_float = f32::from(byte);
                assert!(as_float >= previous - 0.5, "{curve:?} went backwards at {value}: {as_float} < {previous}");
                previous = as_float;
            }
        }
        assert_ne!(
            Look::new().to_rgba8(&image, 1.0),
            Look::new().with_curve(Curve::Agx).to_rgba8(&image, 1.0),
            "the AgX-like curve is its own picture"
        );
    }

    #[test]
    fn bloom_lifts_bright_haloes_and_never_lifts_blacks() {
        let black = Image::from_linear(4, 4, &[[0.0, 0.0, 0.0]; 16]).expect("a black picture");
        let bloom = Look::new().with_bloom(100.0).expect("glare").with_bloom_threshold(0.0).expect("threshold");
        assert!(
            bloom.to_rgba8(&black, 1.0).iter().step_by(4).all(|byte| *byte == 0),
            "a black picture stays black with glare on"
        );
        // A single bright pixel in a dark field lights its neighbours, while pixels below the
        // threshold alone would light nothing.
        let mut radiance = vec![[0.0f32; 3]; 32 * 32];
        radiance[16 * 32 + 16] = [100.0, 100.0, 100.0];
        let bright = Image::from_linear(32, 32, &radiance).expect("one bright pixel");
        let plain = Look::new().to_rgba8(&bright, 1.0);
        let glowed = Look::new()
            .with_bloom(100.0)
            .expect("glare")
            .with_bloom_threshold(2.0)
            .expect("threshold")
            .to_rgba8(&bright, 1.0);
        let neighbour = (16 * 32 + 17) * 4;
        assert!(glowed[neighbour] > plain[neighbour], "the halo reaches the neighbour");
        // A dim field below the threshold is untouched by glare.
        let dim = Image::from_linear(4, 4, &[[0.2, 0.2, 0.2]; 16]).expect("a dim picture");
        let thresholded = Look::new().with_bloom(100.0).expect("glare").with_bloom_threshold(1.0).expect("threshold");
        assert_eq!(thresholded.to_rgba8(&dim, 1.0), Look::new().to_rgba8(&dim, 1.0));
    }

    #[test]
    fn camera_look_stages_start_from_identity_and_change_only_their_own_channel() {
        let image = picture();
        let base = Look::new();
        assert_eq!(base.color_matrix(), IDENTITY_MATRIX);
        assert_eq!(base.tone_curve(), IDENTITY_TONE);
        assert_eq!(base.profile_vignette(), (0.0, 0.5, 2.0));
        assert_eq!(base.transmission(), 1.0);
        assert_eq!(base.grain(), (0.0, 0.0, 1.0));
        // Every identity builder is a no-op byte for byte.
        let identity = base
            .with_color_matrix(IDENTITY_MATRIX)
            .expect("identity matrix")
            .with_tone_curve(IDENTITY_TONE)
            .expect("identity tone")
            .with_profile_vignette(0.0, 0.5, 2.0)
            .expect("no vignette")
            .with_transmission(1.0)
            .expect("unit transmission")
            .with_grain(0.0, 0.0, 1.0)
            .expect("no grain");
        assert!(identity.is_neutral());
        for exposure in [0.5, 1.0, 4.0] {
            assert_eq!(identity.to_rgba8(&image, exposure), image.to_rgba8(exposure));
        }
        // A warm matrix, a lifted curve, a vignette, half transmission and grain all change the picture.
        let matrix = base.with_color_matrix([1.1, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.85]).expect("matrix");
        assert_ne!(matrix.to_rgba8(&image, 1.0), base.to_rgba8(&image, 1.0));
        let tone = base.with_tone_curve([0.05, 0.27, 0.5, 0.73, 0.95]).expect("tone");
        assert_ne!(tone.to_rgba8(&image, 1.0), base.to_rgba8(&image, 1.0));
        let vignette = base.with_profile_vignette(0.6, 0.4, 2.0).expect("vignette");
        assert_ne!(vignette.to_rgba8(&image, 1.0), base.to_rgba8(&image, 1.0));
        let half = base.with_transmission(0.5).expect("transmission");
        assert_ne!(half.to_rgba8(&image, 1.0), base.to_rgba8(&image, 1.0));
        let grain = base.with_grain(0.05, 0.02, 1.0).expect("grain");
        let first = grain.to_rgba8(&image, 1.0);
        assert_ne!(first, base.to_rgba8(&image, 1.0));
        assert_eq!(first, grain.to_rgba8(&image, 1.0), "grain is deterministic");
    }

    #[test]
    fn camera_look_bounds_refuse_hostile_values_and_a_non_monotone_curve() {
        let base = Look::new();
        assert!(base.with_color_matrix([2.1; 9]).is_err());
        assert!(base.with_tone_curve([0.0, 0.6, 0.5, 0.75, 1.0]).is_err());
        assert!(base.with_tone_curve([0.0, 0.25, 0.5, 0.75, 1.2]).is_err());
        assert!(base.with_profile_vignette(1.1, 0.5, 2.0).is_err());
        assert!(base.with_profile_vignette(0.2, 0.96, 2.0).is_err());
        assert!(base.with_profile_vignette(0.2, 0.5, 4.1).is_err());
        assert!(base.with_transmission(0.0).is_err());
        assert!(base.with_transmission(1.01).is_err());
        assert!(base.with_grain(0.21, 0.0, 1.0).is_err());
        assert!(base.with_grain(0.0, 0.21, 1.0).is_err());
        assert!(base.with_grain(0.0, 0.0, 0.2).is_err());
    }

    #[test]
    fn trims_warmth_lens_and_vignette_each_change_their_own_picture() {
        let image = picture();
        let base = Look::new().to_rgba8(&image, 1.0);
        let warm = Look::new().with_temperature(9_000.0).expect("warm").to_rgba8(&image, 1.0);
        let cool = Look::new().with_temperature(4_000.0).expect("cool").to_rgba8(&image, 1.0);
        assert_ne!(warm, base);
        assert_ne!(cool, base);
        assert_ne!(Look::new().with_tint(80.0).expect("tint").to_rgba8(&image, 1.0), base);
        assert_ne!(Look::new().with_contrast(140.0).expect("contrast").to_rgba8(&image, 1.0), base);
        assert_ne!(Look::new().with_saturation(160.0).expect("saturation").to_rgba8(&image, 1.0), base);
        assert_ne!(Look::new().with_vignette(80.0).expect("vignette").to_rgba8(&image, 1.0), base);
        assert_ne!(Look::new().with_aberration(100.0).expect("aberration").to_rgba8(&image, 1.0), base);
    }
}
