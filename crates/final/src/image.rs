//! The pixels of a final image: linear radiance in, one PNG out.
//!
//! The tracer accumulates radiance as `f32` linear RGB, one triple per pixel, because that is what a
//! light-transport estimator produces and what a second render can be compared with. Everything a
//! person looks at happens here, in one place: the exposure, the filmic curve that turns radiance
//! into a display value, the sRGB transfer function and the eight bits a file carries. The curve is
//! Narkowicz's 2015 ACES fit, chosen for one reason — a 1000 W lamp and a sunlit panel have to share
//! one image without either going flat — and the transfer function is the sRGB standard.
//!
//! Why the encoding is ours and not `image`'s: this crate writes one 8-bit RGBA PNG and nothing else,
//! and the `png` crate is already in the workspace for the interface shots. A codec package for
//! every format a person might want would be a dependency nothing here reads (`AGENTS.md` §4.8).
//!
//! Refuses: a radiance buffer that is not one triple per pixel, a size of zero, a channel that is not
//! finite, and a path that cannot be written — each is a [`FinalError`] sentence with the field or
//! the path in it, never a silently black pixel or a half-written file. A file is written beside its
//! destination and renamed onto it, so a failure leaves the old image and no `.part` behind.
//!
//! Changes when: the curve, the transfer function or the channel order of the file changes.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::FinalError;
use crate::metadata::RenderMetadata;

/// One rendered image: linear RGB radiance per pixel, row-major, the first row at the top.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    width: u32,
    height: u32,
    radiance: Vec<[f32; 3]>,
}

impl Image {
    /// A black image of the given size, or a refusal when the size does not multiply out.
    pub fn new(width: u32, height: u32) -> Result<Self, FinalError> {
        let pixels = u64::from(width).checked_mul(u64::from(height)).filter(|pixels| *pixels > 0);
        let Some(pixels) = pixels else {
            return Err(FinalError::ImageSize { width, height });
        };
        let Ok(capacity) = usize::try_from(pixels) else {
            return Err(FinalError::ImageSize { width, height });
        };
        Ok(Self { width, height, radiance: vec![[0.0; 3]; capacity] })
    }

    /// The average radiance of a render, from the accumulator the device wrote back.
    ///
    /// The accumulator holds one `vec4` per pixel — three channels and the number of samples behind
    /// them — summed over every sample, so the division here is the only place a sample count is
    /// trusted. The count is per pixel and not per image: a converged pixel retires before the last
    /// sample (`crate::denoise::MIN_SAMPLES`), so its fourth channel is smaller than the request's own
    /// count, and dividing it by the request would darken exactly the pixels that were cheap.
    pub fn from_accumulation(
        width: u32,
        height: u32,
        accumulated: &[[f32; 4]],
        samples: u32,
    ) -> Result<Self, FinalError> {
        let expected = u64::from(width).checked_mul(u64::from(height));
        if expected != Some(accumulated.len() as u64) || samples == 0 {
            return Err(FinalError::Accumulation { pixels: accumulated.len(), width, height, samples });
        }
        let mut image = Self::new(width, height)?;
        let offered = samples as f32;
        for (pixel, sum) in image.radiance.iter_mut().zip(accumulated) {
            // A pixel that reported no weight was never sampled: it is black rather than a division.
            let count = if sum[3] > 0.0 { sum[3] } else { offered };
            *pixel = [sum[0] / count, sum[1] / count, sum[2] / count];
        }
        Ok(image)
    }

    /// The image a filter produced: linear radiance per pixel, already averaged and already denoised.
    ///
    /// The four channels of an accumulator are not here — this picture is finished, so the only thing
    /// checked is that there is one triple per pixel and that every value is a number.
    pub fn from_linear(width: u32, height: u32, radiance: &[[f32; 3]]) -> Result<Self, FinalError> {
        let expected = u64::from(width).checked_mul(u64::from(height));
        if expected != Some(radiance.len() as u64) {
            return Err(FinalError::Accumulation { pixels: radiance.len(), width, height, samples: 0 });
        }
        let mut image = Self::new(width, height)?;
        for (pixel, value) in image.radiance.iter_mut().zip(radiance) {
            let channel = |channel: f32| if channel.is_finite() { channel.max(0.0) } else { 0.0 };
            *pixel = [channel(value[0]), channel(value[1]), channel(value[2])];
        }
        Ok(image)
    }

    /// A diagnostic picture from signed linear values (Y40): every finite number is kept as it is.
    ///
    /// Radiance pictures go through [`Image::from_linear`], which clamps a negative sample to black.
    /// A normal guide's components are signed, so the AOV writer needs the same pixel storage
    /// without that clamp; the encoding maps the range, and this constructor keeps the signed
    /// value until then.
    pub fn from_signed(width: u32, height: u32, values: &[[f32; 3]]) -> Result<Self, FinalError> {
        let expected = u64::from(width).checked_mul(u64::from(height));
        if expected != Some(values.len() as u64) {
            return Err(FinalError::Accumulation { pixels: values.len(), width, height, samples: 0 });
        }
        let mut image = Self::new(width, height)?;
        for (pixel, value) in image.radiance.iter_mut().zip(values) {
            let channel = |channel: f32| if channel.is_finite() { channel } else { 0.0 };
            *pixel = [channel(value[0]), channel(value[1]), channel(value[2])];
        }
        Ok(image)
    }

    /// The image width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// The image height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The linear radiance of every pixel, row-major from the top.
    pub fn linear(&self) -> &[[f32; 3]] {
        &self.radiance
    }

    /// The linear radiance at one pixel, or `None` outside the image.
    pub fn radiance_at(&self, x: u32, y: u32) -> Option<[f32; 3]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let index =
            usize::try_from(u64::from(y).checked_mul(u64::from(self.width))?.checked_add(u64::from(x))?).ok()?;
        self.radiance.get(index).copied()
    }

    /// The rectangle `(x, y)` of `width` by `height` pixels, copied out as another image.
    ///
    /// A crop is a picture of the same light, not a new estimate: the radiance is copied unchanged,
    /// so the finished image can be cropped after the filter has run without touching a pixel.
    pub fn crop(&self, x: u32, y: u32, width: u32, height: u32) -> Result<Self, FinalError> {
        let right = x.checked_add(width);
        let bottom = y.checked_add(height);
        if width == 0
            || height == 0
            || right.is_none_or(|right| right > self.width)
            || bottom.is_none_or(|bottom| bottom > self.height)
        {
            return Err(FinalError::CropOutsideImage {
                x,
                y,
                width,
                height,
                image_width: self.width,
                image_height: self.height,
            });
        }
        let mut radiance = Vec::with_capacity((width as usize).saturating_mul(height as usize));
        for row in y..y + height {
            for column in x..x + width {
                let index = (row as usize).saturating_mul(self.width as usize).saturating_add(column as usize);
                radiance.push(self.radiance.get(index).copied().unwrap_or([0.0; 3]));
            }
        }
        Ok(Self { width, height, radiance })
    }

    /// Every pixel as eight-bit RGBA, row-major from the top.
    ///
    /// Alpha is opaque: a final image is a picture, and a transparent catalogue page is a later
    /// decision with its own command field.
    pub fn to_rgba8(&self, exposure: f32) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.radiance.len().saturating_mul(4));
        for pixel in &self.radiance {
            let [red, green, blue] = tone_map(*pixel, exposure).map(to_byte);
            bytes.extend_from_slice(&[red, green, blue, 255]);
        }
        bytes
    }

    /// Every pixel as eight-bit RGBA under a look (Y22): the neutral look is [`Image::to_rgba8`].
    pub fn to_rgba8_with(&self, exposure: f32, look: &crate::look::Look) -> Vec<u8> {
        look.to_rgba8(self, exposure)
    }

    /// Every pixel as sixteen-bit RGBA display values, row-major from the top, with alpha opaque.
    ///
    /// The picture is the same toned, display-referred image the eight-bit writer produces, only
    /// retained at sixteen bits: the transfer function and the look run as usual, then the channel
    /// is scaled to 0..=65535. The result is stored in native `u16` triples plus opaque alpha.
    pub fn to_rgba16(&self, exposure: f32, look: &crate::look::Look) -> Vec<u16> {
        let display = look.display(self, exposure);
        let mut values = Vec::with_capacity(display.len().saturating_mul(4));
        for pixel in display {
            let quantise = |channel: f32| -> u16 {
                let scaled = (channel.clamp(0.0, 1.0).max(0.0) * 65_535.0).round();
                if scaled.is_finite() { scaled.clamp(0.0, 65_535.0) as u16 } else { 0 }
            };
            values.extend_from_slice(&[
                quantise(srgb(pixel[0])),
                quantise(srgb(pixel[1])),
                quantise(srgb(pixel[2])),
                65_535,
            ]);
        }
        values
    }
}

/// The file format a finished render is written in (Y35).
///
/// Eight-bit PNG is the default and the picture earlier builds wrote byte for byte. Sixteen-bit PNG
/// and TIFF carry the same toned, display-referred picture at 65 536 levels per channel, so a grade
/// or a print does not band on the eight-bit grid. The parser names the three forms and refuses
/// anything else by name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    /// Eight-bit RGBA PNG, the default.
    #[default]
    Png8,
    /// Sixteen-bit RGBA PNG.
    Png16,
    /// Sixteen-bit RGB uncompressed baseline TIFF.
    Tiff16,
}

impl Format {
    /// Parses the CLI's word for a format, refusing anything else with the accepted names.
    pub fn parse(word: &str) -> Result<Self, FinalError> {
        match word {
            "png" | "png8" => Ok(Self::Png8),
            "png16" => Ok(Self::Png16),
            "tiff16" | "tiff" => Ok(Self::Tiff16),
            other => Err(FinalError::OutputFormat { name: other.to_owned() }),
        }
    }

    /// The word the CLI and a report print for this format.
    pub fn name(self) -> &'static str {
        match self {
            Self::Png8 => "png",
            Self::Png16 => "png16",
            Self::Tiff16 => "tiff16",
        }
    }
}

/// One diagnostic channel a final render can write beside the finished picture (Y40).
///
/// The pictures are linear data, not a document type and not an interface surface: each one is a
/// diagnostic file with a stated scale (`Aov::unit_value`) encoded as an eight-bit linear PNG, while
/// sixteen-bit display output stays with Y35. The order of this enum is the order the help and the
/// tests print it in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Aov {
    /// The samples' own mean linear radiance, before any filter.
    Raw,
    /// The direct-light part (emission and next-event direct light at bounce zero, plus specular
    /// first bounces).
    Direct,
    /// The diffuse indirect-light part, everything after a diffuse first bounce.
    Indirect,
    /// The linear albedo of the surface the primary ray met, or the studio where it met none.
    Albedo,
    /// The shading normal that faced the primary ray, or the ray's own direction on a miss.
    Normal,
    /// How far the primary ray travelled in millimetres, or [`crate::denoise::FAR_AWAY`].
    Distance,
    /// The variance of each pixel's mean per linear channel.
    Variance,
    /// The average visibility of primary-vertex shadow rays, zero blocked to one clear.
    Visibility,
}

/// The full-scale distance of the distance AOV, in millimetres: 10 000 mm maps to code 255.
pub const AOV_DISTANCE_FULL_SCALE_MM: f32 = 10_000.0;

/// The multiplier of the variance AOV before the eight-bit quantisation: a variance of 1/256 maps
/// to code 255.
pub const AOV_VARIANCE_SCALE: f32 = 256.0;

impl Aov {
    /// Every channel in the order the help names them.
    pub const ALL: [Self; 8] = [
        Self::Raw,
        Self::Direct,
        Self::Indirect,
        Self::Albedo,
        Self::Normal,
        Self::Distance,
        Self::Variance,
        Self::Visibility,
    ];

    /// The word the CLI, the path and a report print for this channel.
    pub fn name(self) -> &'static str {
        match self {
            Self::Raw => "raw",
            Self::Direct => "direct",
            Self::Indirect => "indirect",
            Self::Albedo => "albedo",
            Self::Normal => "normal",
            Self::Distance => "distance",
            Self::Variance => "variance",
            Self::Visibility => "visibility",
        }
    }

    /// Parses one channel name, refusing an unknown word by name.
    pub fn parse(word: &str) -> Result<Self, FinalError> {
        match word {
            "raw" => Ok(Self::Raw),
            "direct" => Ok(Self::Direct),
            "indirect" => Ok(Self::Indirect),
            "albedo" => Ok(Self::Albedo),
            "normal" => Ok(Self::Normal),
            "distance" => Ok(Self::Distance),
            "variance" => Ok(Self::Variance),
            "visibility" => Ok(Self::Visibility),
            other => Err(FinalError::AovName { name: other.to_owned() }),
        }
    }

    /// Parses a comma-separated list of names, with `all` expanding to [`Aov::ALL`]. A repeated
    /// channel is kept once in first-seen order so one file is written per named channel.
    pub fn parse_list(text: &str) -> Result<Vec<Self>, FinalError> {
        let mut channels = Vec::new();
        for word in text.split(',').map(str::trim) {
            if word.is_empty() {
                return Err(FinalError::AovName { name: String::new() });
            }
            if word == "all" {
                for channel in Self::ALL {
                    if !channels.contains(&channel) {
                        channels.push(channel);
                    }
                }
                continue;
            }
            let channel = Self::parse(word)?;
            if !channels.contains(&channel) {
                channels.push(channel);
            }
        }
        Ok(channels)
    }

    /// The linear value this AOV encodes, scaled so zero to one maps to code zero to 255.
    ///
    /// Radiance channels (`raw`, `direct`, `indirect`) and `albedo` use one linear radiance unit as
    /// full scale; `normal` maps `-1..1` to `0..1` by `0.5 + 0.5 n`; `distance` divides millimetres
    /// by [`AOV_DISTANCE_FULL_SCALE_MM`]; `variance` multiplies by [`AOV_VARIANCE_SCALE`]; and
    /// `visibility` is already zero to one.
    pub fn unit_value(self, value: [f32; 3]) -> [f32; 3] {
        match self {
            Self::Raw | Self::Direct | Self::Indirect | Self::Albedo | Self::Visibility => value,
            Self::Normal => value.map(|channel| 0.5 + 0.5 * channel),
            Self::Distance => value.map(|channel| channel / AOV_DISTANCE_FULL_SCALE_MM),
            Self::Variance => value.map(|channel| channel * AOV_VARIANCE_SCALE),
        }
    }

    /// The path a diagnostic AOV picture is written to beside `out`: `plate.png` becomes
    /// `plate.<name>.png` in the same folder.
    pub fn beside(self, out: &Path) -> PathBuf {
        let stem = out.file_stem().map_or_else(|| "image".into(), |stem| stem.to_os_string());
        let mut name = stem;
        name.push(format!(".{}.png", self.name()));
        out.with_file_name(name)
    }
}

/// The linear AOV pixels of `image` as eight-bit RGBA: no transfer curve, no exposure and no look.
///
/// A channel is clamped to zero to one after [`Aov::unit_value`], scaled to 255 and rounded. A
/// value that is not a number becomes zero, and alpha is opaque. This is the one encoder the AOV
/// files and their tests read back.
pub fn to_linear_aov8(image: &Image, aov: Aov) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(image.radiance.len().saturating_mul(4));
    for pixel in &image.radiance {
        let unit = aov.unit_value(*pixel);
        let quantise = |channel: f32| -> u8 {
            if !channel.is_finite() {
                return 0;
            }
            (channel.clamp(0.0, 1.0) * 255.0).round() as u8
        };
        bytes.extend_from_slice(&[quantise(unit[0]), quantise(unit[1]), quantise(unit[2]), 255]);
    }
    bytes
}

/// Encodes one linear AOV diagnostic picture as an eight-bit RGBA PNG.
pub fn encode_aov_png(image: &Image, aov: Aov) -> Result<Vec<u8>, FinalError> {
    let pixels = to_linear_aov8(image, aov);
    encode_rgba8(image.width, image.height, &pixels)
}

/// Writes one linear AOV diagnostic picture to `path` through the same atomic rename as `save`.
pub fn save_aov(image: &Image, aov: Aov, path: &Path) -> Result<(), FinalError> {
    let bytes = encode_aov_png(image, aov)?;
    write_atomic(path, &bytes)
}

/// The tone-mapped display value of one linear channel, quantised to sixteen bits.
pub fn display_u16(radiance: f32, exposure: f32) -> u16 {
    let display = display_channel(radiance, exposure).clamp(0.0, 1.0);
    let scaled = (display * 65_535.0).round();
    if scaled.is_finite() { scaled.clamp(0.0, 65_535.0) as u16 } else { 0 }
}

/// The blend of the samples' own average and the filter's picture of them.
///
/// `raw + (filtered - raw) * strength`: zero is the samples as they averaged, one is the filter's
/// picture, and a midpoint is the share the page asks for (Y23). Both end points are copied exactly,
/// so the defaults stay the picture the render wrote before a strength existed. A strength outside
/// zero to one or not a number is a named refusal, and so is a pair of pictures of another size.
pub fn blend(raw: &Image, filtered: &Image, strength: f32) -> Result<Image, FinalError> {
    if !strength.is_finite() || !(0.0..=1.0).contains(&strength) {
        return Err(FinalError::DenoiseStrength { strength });
    }
    if (raw.width(), raw.height()) != (filtered.width(), filtered.height()) {
        return Err(FinalError::MismatchedPictures {
            width: raw.width(),
            height: raw.height(),
            other_width: filtered.width(),
            other_height: filtered.height(),
        });
    }
    if strength <= 0.0 {
        return Ok(raw.clone());
    }
    if strength >= 1.0 {
        return Ok(filtered.clone());
    }
    let mut radiance = Vec::with_capacity(raw.radiance.len());
    for (raw, filtered) in raw.radiance.iter().zip(&filtered.radiance) {
        let channel = |raw: f32, filtered: f32| {
            let value = raw + (filtered - raw) * strength;
            if value.is_finite() { value.max(0.0) } else { raw }
        };
        radiance.push([channel(raw[0], filtered[0]), channel(raw[1], filtered[1]), channel(raw[2], filtered[2])]);
    }
    Ok(Image { width: raw.width, height: raw.height, radiance })
}

/// The display value of one linear channel with the given exposure, in `0..=1`.
///
/// The exposure multiplies before the curve, so it is a photographic stop rather than a brightness
/// knob on the finished image; the ACES fit compresses what is left, and the sRGB transfer function
/// is the one every screen expects. A channel that is not finite or negative is black: a hostile
/// sample must not become a hole in the picture.
pub fn display_channel(radiance: f32, exposure: f32) -> f32 {
    let exposure = if exposure.is_finite() && exposure > 0.0 { exposure } else { 1.0 };
    let value = radiance * exposure;
    if !value.is_finite() || value <= 0.0 {
        return 0.0;
    }
    srgb(aces(value))
}

/// One linear RGB radiance as a display value per channel.
pub fn tone_map(radiance: [f32; 3], exposure: f32) -> [f32; 3] {
    radiance.map(|channel| display_channel(channel, exposure))
}

/// The eight-bit value a display channel lands on, with a rounding step.
pub(crate) fn to_byte(channel: f32) -> u8 {
    let scaled = (channel.clamp(0.0, 1.0) * 255.0).round();
    if scaled.is_finite() { scaled as u8 } else { 0 }
}

/// Narkowicz's ACES filmic fit: `(x(ax+b))/(x(cx+d)+e)`, linear in, linear out.
///
/// The published constants; the fit is one multiply-add chain, which is why it is used instead of the
/// full ACES RRT, and its error is below a percent over the usable range.
pub(crate) fn aces(x: f32) -> f32 {
    const A: f32 = 2.51;
    const B: f32 = 0.03;
    const C: f32 = 2.43;
    const D: f32 = 0.59;
    const E: f32 = 0.14;
    ((x * (A * x + B)) / (x * (C * x + D) + E)).clamp(0.0, 1.0)
}

/// The sRGB transfer function: linear light to the encoded value a file carries.
pub(crate) fn srgb(linear: f32) -> f32 {
    if linear <= 0.003_130_8 { linear * 12.92 } else { 1.055 * linear.powf(1.0 / 2.4) - 0.055 }
}

/// The image as the bytes of one PNG: eight-bit RGBA, no interlacing, no metadata.
pub fn encode_png(image: &Image, exposure: f32) -> Result<Vec<u8>, FinalError> {
    let pixels = image.to_rgba8(exposure);
    encode_rgba8(image.width, image.height, &pixels)
}

/// The image as the bytes of one PNG under a look (Y22).
pub fn encode_png_with(image: &Image, exposure: f32, look: &crate::look::Look) -> Result<Vec<u8>, FinalError> {
    let pixels = image.to_rgba8_with(exposure, look);
    encode_rgba8(image.width, image.height, &pixels)
}

/// The image as the bytes of one eight-bit PNG under a look with the render metadata block (Y47).
pub fn encode_png_with_metadata(
    image: &Image,
    exposure: f32,
    look: &crate::look::Look,
    metadata: &RenderMetadata,
) -> Result<Vec<u8>, FinalError> {
    if metadata.format != Format::Png8 {
        return Err(metadata_format_mismatch(metadata.format, Format::Png8));
    }
    let pixels = image.to_rgba8_with(exposure, look);
    encode_rgba8_inner(image.width, image.height, &pixels, Some(metadata))
}

/// The bytes of one PNG from pixels a caller already encoded: eight-bit RGBA, row-major, no
/// interlacing, no metadata.
///
/// The second caller is the agent's viewport preview (J10): `render` hands back the target's own
/// bytes, already gamma-corrected, so the tracer's curve must not run over them. One writer for the
/// one format keeps the preview and the final render from encoding two different pictures.
pub fn encode_rgba8(width: u32, height: u32, pixels: &[u8]) -> Result<Vec<u8>, FinalError> {
    encode_rgba8_inner(width, height, pixels, None)
}

/// The eight-bit PNG writer with an optional render metadata block (Y47).
fn encode_rgba8_inner(
    width: u32,
    height: u32,
    pixels: &[u8],
    metadata: Option<&RenderMetadata>,
) -> Result<Vec<u8>, FinalError> {
    let expected = (width as usize).checked_mul(height as usize).and_then(|pixels| pixels.checked_mul(4));
    if width == 0 || height == 0 || expected != Some(pixels.len()) {
        return Err(FinalError::ImageSize { width, height });
    }
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        if let Some(metadata) = metadata {
            add_png_metadata(&mut encoder, metadata)?;
        }
        let mut writer = encoder.write_header().map_err(|error| FinalError::Image { reason: error.to_string() })?;
        writer.write_image_data(pixels).map_err(|error| FinalError::Image { reason: error.to_string() })?;
        writer.finish().map_err(|error| FinalError::Image { reason: error.to_string() })?;
    }
    Ok(bytes)
}

/// Adds the canonical record and its human-readable keys as PNG `tEXt` chunks.
fn add_png_metadata<W: std::io::Write>(
    encoder: &mut png::Encoder<'_, W>,
    metadata: &RenderMetadata,
) -> Result<(), FinalError> {
    for (key, value) in crate::metadata::png_text_keys(metadata) {
        encoder
            .add_text_chunk(key.to_owned(), value)
            .map_err(|error| FinalError::Image { reason: error.to_string() })?;
    }
    Ok(())
}

/// The refusal for a metadata block that names another format than the encoder writes.
fn metadata_format_mismatch(metadata: Format, writer: Format) -> FinalError {
    FinalError::Metadata {
        reason: format!("the metadata names format {} and the writer writes {}", metadata.name(), writer.name()),
    }
}

/// Writes `image` to `path` as one PNG at `exposure`.
///
/// This is the save a surface performs: a run hands radiance back and the file is written when the
/// person says where (Y12), so the exposure applied is the one the page shows now rather than the one
/// the run began with. Encoding and the atomic rename stay here, so the crate owns the one format it
/// writes and no second encoder appears beside it.
pub fn save(image: &Image, exposure: f32, path: &Path) -> Result<(), FinalError> {
    let bytes = encode_png(image, exposure)?;
    write_atomic(path, &bytes)
}

/// Writes `image` to `path` as one PNG at `exposure` under a look (Y22).
pub fn save_with(image: &Image, exposure: f32, look: &crate::look::Look, path: &Path) -> Result<(), FinalError> {
    let bytes = encode_png_with(image, exposure, look)?;
    write_atomic(path, &bytes)
}

/// Writes `image` to `path` as one eight-bit PNG under a look with its render metadata (Y47).
pub fn save_with_metadata(
    image: &Image,
    exposure: f32,
    look: &crate::look::Look,
    metadata: &RenderMetadata,
    path: &Path,
) -> Result<(), FinalError> {
    let bytes = encode_png_with_metadata(image, exposure, look, metadata)?;
    write_atomic(path, &bytes)
}

/// The image as the bytes of one sixteen-bit RGBA PNG under a look (Y35).
pub fn encode_png16(image: &Image, exposure: f32, look: &crate::look::Look) -> Result<Vec<u8>, FinalError> {
    encode_png16_inner(image, exposure, look, None)
}

/// The image as the bytes of one sixteen-bit RGBA PNG with its render metadata block (Y47).
pub fn encode_png16_with_metadata(
    image: &Image,
    exposure: f32,
    look: &crate::look::Look,
    metadata: &RenderMetadata,
) -> Result<Vec<u8>, FinalError> {
    if metadata.format != Format::Png16 {
        return Err(metadata_format_mismatch(metadata.format, Format::Png16));
    }
    encode_png16_inner(image, exposure, look, Some(metadata))
}

/// The sixteen-bit PNG writer with an optional render metadata block (Y47).
fn encode_png16_inner(
    image: &Image,
    exposure: f32,
    look: &crate::look::Look,
    metadata: Option<&RenderMetadata>,
) -> Result<Vec<u8>, FinalError> {
    let values = image.to_rgba16(exposure, look);
    let mut pixels = Vec::with_capacity(values.len().saturating_mul(2));
    for value in values {
        pixels.extend_from_slice(&value.to_be_bytes());
    }
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, image.width(), image.height());
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Sixteen);
        if let Some(metadata) = metadata {
            add_png_metadata(&mut encoder, metadata)?;
        }
        let mut writer = encoder.write_header().map_err(|error| FinalError::Image { reason: error.to_string() })?;
        writer.write_image_data(&pixels).map_err(|error| FinalError::Image { reason: error.to_string() })?;
        writer.finish().map_err(|error| FinalError::Image { reason: error.to_string() })?;
    }
    Ok(bytes)
}

/// The image as an uncompressed sixteen-bit RGB baseline TIFF under a look (Y35).
///
/// The encoder writes the little-endian baseline: one strip, three samples per pixel, RGB, no
/// compression, tag values in one ten-entry IFD, or an eleventh entry for the `ImageDescription`
/// metadata block when one is supplied (Y47). Sixteen bits per channel keep the toned picture at
/// the depth the task asks for without a dependency or a codec stack.
pub fn encode_tiff16(image: &Image, exposure: f32, look: &crate::look::Look) -> Result<Vec<u8>, FinalError> {
    encode_tiff16_inner(image, exposure, look, None)
}

/// The image as the bytes of one sixteen-bit RGB baseline TIFF with its render metadata block (Y47).
pub fn encode_tiff16_with_metadata(
    image: &Image,
    exposure: f32,
    look: &crate::look::Look,
    metadata: &RenderMetadata,
) -> Result<Vec<u8>, FinalError> {
    if metadata.format != Format::Tiff16 {
        return Err(metadata_format_mismatch(metadata.format, Format::Tiff16));
    }
    encode_tiff16_inner(image, exposure, look, Some(metadata))
}

/// The sixteen-bit TIFF writer with an optional `ImageDescription` metadata block (Y47).
fn encode_tiff16_inner(
    image: &Image,
    exposure: f32,
    look: &crate::look::Look,
    metadata: Option<&RenderMetadata>,
) -> Result<Vec<u8>, FinalError> {
    let width = image.width();
    let height = image.height();
    if width == 0 || height == 0 {
        return Err(FinalError::ImageSize { width, height });
    }
    let values = image.to_rgba16(exposure, look);
    if values.len() != (width as usize).saturating_mul(height as usize).saturating_mul(4) {
        return Err(FinalError::ImageSize { width, height });
    }
    let pixel_bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(6))
        .ok_or(FinalError::ImageSize { width, height })?;
    let description = metadata.map(RenderMetadata::encode);
    let entries = if description.is_some() { 11u32 } else { 10u32 };
    let ifd_offset = 8u32;
    let ifd_bytes = 2u32
        .checked_add(
            entries
                .checked_mul(12)
                .ok_or_else(|| FinalError::Image { reason: "the TIFF directory is too large".to_owned() })?,
        )
        .and_then(|size| size.checked_add(4))
        .ok_or_else(|| FinalError::Image { reason: "the TIFF directory is too large".to_owned() })?;
    let bits_offset = ifd_offset
        .checked_add(ifd_bytes)
        .ok_or_else(|| FinalError::Image { reason: "the TIFF directory is too large".to_owned() })?;
    let description_offset = bits_offset
        .checked_add(6)
        .ok_or_else(|| FinalError::Image { reason: "the TIFF offsets are too large".to_owned() })?;
    let description_bytes = description.as_ref().map(|text| text.as_bytes().to_vec());
    let description_count = match description_bytes.as_ref() {
        Some(bytes) => Some(
            bytes
                .len()
                .checked_add(1)
                .and_then(|count| u32::try_from(count).ok())
                .ok_or_else(|| FinalError::Image { reason: "the TIFF description is too long".to_owned() })?,
        ),
        None => None,
    };
    let raw_pixel_offset = match description_count {
        Some(count) => description_offset
            .checked_add(count)
            .ok_or_else(|| FinalError::Image { reason: "the TIFF offsets are too large".to_owned() })?,
        None => description_offset,
    };
    // Keep the sixteen-bit pixel strip on an even offset after the ASCII description.
    let pixel_offset = raw_pixel_offset
        .checked_add(raw_pixel_offset % 2)
        .ok_or_else(|| FinalError::Image { reason: "the TIFF offsets are too large".to_owned() })?;
    let total = (pixel_offset as usize)
        .checked_add(pixel_bytes)
        .ok_or_else(|| FinalError::Image { reason: "the TIFF is too large".to_owned() })?;
    let mut bytes = Vec::with_capacity(total);
    bytes.extend_from_slice(b"II");
    bytes.extend_from_slice(&42u16.to_le_bytes());
    bytes.extend_from_slice(&ifd_offset.to_le_bytes());
    bytes.extend_from_slice(&(entries as u16).to_le_bytes());
    let entry = |bytes: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32| {
        bytes.extend_from_slice(&tag.to_le_bytes());
        bytes.extend_from_slice(&kind.to_le_bytes());
        bytes.extend_from_slice(&count.to_le_bytes());
        bytes.extend_from_slice(&value.to_le_bytes());
    };
    entry(&mut bytes, 256, 3, 1, width);
    entry(&mut bytes, 257, 3, 1, height);
    entry(&mut bytes, 258, 3, 3, bits_offset);
    entry(&mut bytes, 259, 3, 1, 1);
    entry(&mut bytes, 262, 3, 1, 2);
    if let Some(count) = description_count {
        entry(&mut bytes, 270, 2, count, description_offset);
    }
    entry(&mut bytes, 273, 4, 1, pixel_offset);
    entry(&mut bytes, 277, 3, 1, 3);
    entry(&mut bytes, 278, 4, 1, height);
    entry(&mut bytes, 279, 4, 1, u32::try_from(pixel_bytes).unwrap_or(u32::MAX));
    entry(&mut bytes, 284, 3, 1, 1);
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    if let Some(description) = description_bytes {
        bytes.extend_from_slice(&description);
        bytes.push(0);
        while bytes.len() < pixel_offset as usize {
            bytes.push(0);
        }
    }
    for pixel in values.as_chunks::<4>().0 {
        bytes.extend_from_slice(&pixel[0].to_le_bytes());
        bytes.extend_from_slice(&pixel[1].to_le_bytes());
        bytes.extend_from_slice(&pixel[2].to_le_bytes());
    }
    Ok(bytes)
}

/// Encodes `image` in `format` under `look` at `exposure`.
pub fn encode_with(
    image: &Image,
    exposure: f32,
    look: &crate::look::Look,
    format: Format,
) -> Result<Vec<u8>, FinalError> {
    match format {
        Format::Png8 => encode_png_with(image, exposure, look),
        Format::Png16 => encode_png16(image, exposure, look),
        Format::Tiff16 => encode_tiff16(image, exposure, look),
    }
}

/// Writes `image` to `path` in `format` under `look` at `exposure` (Y35).
pub fn save_with_format(
    image: &Image,
    exposure: f32,
    look: &crate::look::Look,
    format: Format,
    path: &Path,
) -> Result<(), FinalError> {
    let bytes = encode_with(image, exposure, look, format)?;
    write_atomic(path, &bytes)
}

/// Encodes `image` in `format` under `look` with the render metadata block (Y47).
pub fn encode_with_metadata(
    image: &Image,
    exposure: f32,
    look: &crate::look::Look,
    format: Format,
    metadata: &RenderMetadata,
) -> Result<Vec<u8>, FinalError> {
    match format {
        Format::Png8 => encode_png_with_metadata(image, exposure, look, metadata),
        Format::Png16 => encode_png16_with_metadata(image, exposure, look, metadata),
        Format::Tiff16 => encode_tiff16_with_metadata(image, exposure, look, metadata),
    }
}

/// Writes `image` to `path` in `format` under `look` with its render metadata block (Y47).
pub fn save_with_format_metadata(
    image: &Image,
    exposure: f32,
    look: &crate::look::Look,
    format: Format,
    metadata: &RenderMetadata,
    path: &Path,
) -> Result<(), FinalError> {
    let bytes = encode_with_metadata(image, exposure, look, format, metadata)?;
    write_atomic(path, &bytes)
}

/// Writes encoded bytes to `path`, through a temporary file beside it.
///
/// The rename is what makes a cancelled or failed render leave the previous image untouched: a
/// person either has the new picture or the old one, never half of each. The temporary file shares
/// the directory with the destination, because a rename across filesystems is a copy and a copy is
/// another way to leave half a file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), FinalError> {
    let mut temporary = path.to_path_buf();
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| "render".to_owned());
    temporary.set_file_name(format!(".{name}.part"));
    let fail = |reason: std::io::Error| FinalError::Write { path: path.to_path_buf(), reason: reason.to_string() };
    if let Err(error) = write_file(&temporary, bytes) {
        // A partial file is not the user's picture; take it away and report the destination.
        let _ = std::fs::remove_file(&temporary);
        return Err(fail(error));
    }
    std::fs::rename(&temporary, path).map_err(|error| {
        let _ = std::fs::remove_file(&temporary);
        fail(error)
    })
}

/// Writes bytes and flushes them, so the rename cannot publish a buffer the disk has not seen.
fn write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let file = std::fs::File::create(path)?;
    let mut writer = std::io::BufWriter::new(file);
    writer.write_all(bytes)?;
    writer.flush()?;
    writer.get_ref().sync_all()
}

/// Writes display-ready RGBA pixels to `path` as one PNG, through the same atomic rename as `save`.
pub fn save_rgba8(width: u32, height: u32, pixels: &[u8], path: &Path) -> Result<(), FinalError> {
    let bytes = encode_rgba8(width, height, pixels)?;
    write_atomic(path, &bytes)
}

/// One variant on a contact sheet: its rendered image and the exposure it is shown at.
#[derive(Clone, Copy)]
pub struct ContactCell<'a> {
    /// The rendered picture in linear radiance.
    pub image: &'a Image,
    /// The exposure stops applied before the filmic curve.
    pub exposure: f32,
    /// The look the cell is toned with (Y22).
    pub look: crate::look::Look,
}

/// The background colour of one empty part of a contact-sheet cell, as eight-bit RGBA.
const CONTACT_BACKGROUND: [u8; 4] = [24, 24, 28, 255];

/// One contact-sheet cell of `cell_width` by `cell_height` pixels: `image` fitted inside it, centred,
/// and tone-mapped at `exposure`.
///
/// The fit preserves the picture's aspect ratio and never stretches it; a picture whose shape leaves
/// a strip of the cell empty shows the dark sheet behind it. The scaling is nearest-neighbour on
/// purpose: a contact sheet is an index of variants, not a second render, and the full image is
/// beside it.
pub fn fit_cell(image: &Image, exposure: f32, cell_width: u32, cell_height: u32) -> Result<Vec<u8>, FinalError> {
    fit_cell_with(image, exposure, &crate::look::Look::new(), cell_width, cell_height)
}

/// One contact-sheet cell under a look (Y22).
pub fn fit_cell_with(
    image: &Image,
    exposure: f32,
    look: &crate::look::Look,
    cell_width: u32,
    cell_height: u32,
) -> Result<Vec<u8>, FinalError> {
    if cell_width == 0 || cell_height == 0 || image.width == 0 || image.height == 0 {
        return Err(FinalError::ImageSize { width: cell_width, height: cell_height });
    }
    let cell_pixels = (cell_width as usize)
        .checked_mul(cell_height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or(FinalError::ImageSize { width: cell_width, height: cell_height })?;
    let mut cell = CONTACT_BACKGROUND.repeat((cell_width as usize).saturating_mul(cell_height as usize));
    let source = image.to_rgba8_with(exposure, look);
    // A small margin keeps a board's edge from touching the cell's own border.
    let margin = if cell_width > 8 && cell_height > 8 { 4u32 } else { 0 };
    let available_width = cell_width.saturating_sub(margin.saturating_mul(2)).max(1);
    let available_height = cell_height.saturating_sub(margin.saturating_mul(2)).max(1);
    let scale = (f64::from(available_width) / f64::from(image.width))
        .min(f64::from(available_height) / f64::from(image.height));
    let draw_width = ((f64::from(image.width) * scale).floor() as u32).clamp(1, available_width);
    let draw_height = ((f64::from(image.height) * scale).floor() as u32).clamp(1, available_height);
    let left = margin + (available_width - draw_width) / 2;
    let top = margin + (available_height - draw_height) / 2;
    for dy in 0..draw_height {
        let sy = ((u64::from(dy) * u64::from(image.height)) / u64::from(draw_height)) as u32;
        for dx in 0..draw_width {
            let sx = ((u64::from(dx) * u64::from(image.width)) / u64::from(draw_width)) as u32;
            let source_index =
                (sy as usize).saturating_mul(image.width as usize).saturating_add(sx as usize).saturating_mul(4);
            let target_index = ((top + dy) as usize)
                .saturating_mul(cell_width as usize)
                .saturating_add((left + dx) as usize)
                .saturating_mul(4);
            if let (Some(source_pixel), Some(target_pixel)) =
                (source.get(source_index..source_index + 4), cell.get_mut(target_index..target_index + 4))
            {
                target_pixel.copy_from_slice(source_pixel);
            }
        }
    }
    if cell.len() != cell_pixels {
        return Err(FinalError::ImageSize { width: cell_width, height: cell_height });
    }
    Ok(cell)
}

/// Composes already-fitted RGBA cells into one grid, row-major, `columns` cells wide.
///
/// Every cell must hold exactly `cell_width * cell_height * 4` bytes. The sheet has no extra border
/// of its own: the grid is exactly the cells' own size.
pub fn compose_cells(
    cells: &[Vec<u8>],
    columns: u32,
    cell_width: u32,
    cell_height: u32,
) -> Result<(u32, u32, Vec<u8>), FinalError> {
    if cells.is_empty() || columns == 0 || cell_width == 0 || cell_height == 0 {
        return Err(FinalError::Image {
            reason: "a contact sheet needs at least one cell, a column and a positive cell size".to_owned(),
        });
    }
    let cell_bytes = (cell_width as usize)
        .checked_mul(cell_height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or(FinalError::ImageSize { width: cell_width, height: cell_height })?;
    if cells.iter().any(|cell| cell.len() != cell_bytes) {
        return Err(FinalError::Image {
            reason: format!("a contact-sheet cell is not {cell_width} by {cell_height} pixels"),
        });
    }
    let rows = (cells.len() as u32).div_ceil(columns);
    let width = columns.checked_mul(cell_width).ok_or(FinalError::ImageSize { width: columns, height: rows })?;
    let height = rows.checked_mul(cell_height).ok_or(FinalError::ImageSize { width, height: rows })?;
    let sheet_bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or(FinalError::ImageSize { width, height })?;
    if u64::from(width) * u64::from(height) > crate::MAX_PIXELS {
        return Err(FinalError::TooManyPixels { pixels: u64::from(width) * u64::from(height), max: crate::MAX_PIXELS });
    }
    let mut sheet = vec![0u8; sheet_bytes];
    for (index, cell) in cells.iter().enumerate() {
        let column = index as u32 % columns;
        let row = index as u32 / columns;
        for y in 0..cell_height {
            let source = (y as usize).saturating_mul(cell_width as usize).saturating_mul(4);
            let target = ((row * cell_height + y) as usize)
                .saturating_mul(width as usize)
                .saturating_add((column * cell_width) as usize)
                .saturating_mul(4);
            let length = (cell_width as usize).saturating_mul(4);
            if let (Some(from), Some(to)) = (cell.get(source..source + length), sheet.get_mut(target..target + length))
            {
                to.copy_from_slice(from);
            }
        }
    }
    Ok((width, height, sheet))
}

/// Composes `cells` into a contact sheet of `columns` cells, each `cell_width` by `cell_height`
/// pixels, tone-mapping each picture at its own exposure.
pub fn contact_sheet(
    cells: &[ContactCell<'_>],
    columns: u32,
    cell_width: u32,
    cell_height: u32,
) -> Result<(u32, u32, Vec<u8>), FinalError> {
    let mut fitted = Vec::with_capacity(cells.len());
    for cell in cells {
        fitted.push(fit_cell_with(cell.image, cell.exposure, &cell.look, cell_width, cell_height)?);
    }
    compose_cells(&fitted, columns, cell_width, cell_height)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use testkit::scratch_dir;

    use super::*;

    fn image() -> Image {
        let mut image = Image::new(2, 2).expect("a two by two image");
        image.radiance = vec![[0.0, 0.0, 0.0], [0.18, 0.18, 0.18], [1.0, 1.0, 1.0], [40.0, 4.0, 0.4]];
        image
    }

    #[test]
    fn the_curve_is_monotonic_and_never_leaves_the_display_range() {
        let mut previous = -1.0f32;
        for step in 0..200 {
            let radiance = step as f32 * 0.1;
            let value = display_channel(radiance, 1.0);
            assert!(value >= previous, "the curve turned back at {radiance}: {value} after {previous}");
            assert!((0.0..=1.0).contains(&value), "{radiance} gave {value}");
            previous = value;
        }
        // A highlight past white is white, not a wrap.
        assert!(display_channel(10_000.0, 1.0) > 0.999, "{}", display_channel(10_000.0, 1.0));
        // A mid grey stays a mid grey: 0.18 linear is about the middle of the sRGB range.
        let middle = display_channel(0.18, 1.0);
        assert!((0.4..0.6).contains(&middle), "0.18 linear became {middle}");
    }

    #[test]
    fn exposure_is_a_stop_and_a_hostile_channel_is_black() {
        let dim = display_channel(0.05, 1.0);
        let bright = display_channel(0.05, 4.0);
        assert!(bright > dim, "four stops brighter is brighter: {bright} against {dim}");
        for hostile in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0] {
            assert_eq!(display_channel(hostile, 1.0), 0.0, "{hostile} became a pixel");
        }
        // A broken exposure falls back to one stop rather than darkening the image to nothing.
        assert_eq!(display_channel(0.18, f32::NAN), display_channel(0.18, 1.0));
        assert_eq!(display_channel(0.18, 0.0), display_channel(0.18, 1.0));
    }

    #[test]
    fn the_transfer_function_matches_the_standard_at_its_own_knee() {
        // The two branches of the sRGB curve meet at the standard's knee (0.0031308).
        let knee = srgb(0.003_130_8);
        assert!((knee - 0.040_45).abs() < 1e-4, "{knee}");
        assert_eq!(srgb(0.0), 0.0);
        assert!((srgb(1.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_accumulator_is_divided_by_its_own_sample_count() {
        let accumulated = vec![[4.0, 2.0, 1.0, 0.0], [0.0, 0.0, 0.0, 0.0]];
        let image = Image::from_accumulation(2, 1, &accumulated, 4).expect("a two-pixel render");
        assert_eq!(image.radiance_at(0, 0), Some([1.0, 0.5, 0.25]));
        assert_eq!(image.radiance_at(1, 0), Some([0.0, 0.0, 0.0]));
        assert_eq!(image.radiance_at(2, 0), None, "past the last column there is no pixel");
        assert_eq!(image.radiance_at(0, 1), None, "and past the last row");

        // A pixel that retired early carries its own smaller count, and it is divided by that: the
        // same light taken by eight samples is not a quarter of it.
        let retired = vec![[4.0, 2.0, 1.0, 2.0], [8.0, 4.0, 2.0, 8.0]];
        let image = Image::from_accumulation(2, 1, &retired, 8).expect("a two-pixel render");
        assert_eq!(image.radiance_at(0, 0), Some([2.0, 1.0, 0.5]), "two samples, not eight");
        assert_eq!(image.radiance_at(1, 0), Some([1.0, 0.5, 0.25]), "eight samples, as offered");

        let short = Image::from_accumulation(2, 2, &accumulated, 4).expect_err("two pixels are not four");
        assert!(matches!(short, FinalError::Accumulation { pixels: 2, .. }), "{short}");
        let zero = Image::from_accumulation(2, 1, &accumulated, 0).expect_err("a sample count of zero divides nothing");
        assert!(matches!(zero, FinalError::Accumulation { samples: 0, .. }), "{zero}");
        assert!(Image::new(0, 10).is_err());
    }

    #[test]
    fn a_filtered_picture_keeps_its_light_and_refuses_what_is_not_a_number() {
        let radiance = vec![[0.25, 0.5, 1.0], [f32::NAN, -1.0, f32::INFINITY]];
        let image = Image::from_linear(2, 1, &radiance).expect("two pixels of a finished picture");
        assert_eq!(image.radiance_at(0, 0), Some([0.25, 0.5, 1.0]), "a finished picture is not divided again");
        assert_eq!(image.radiance_at(1, 0), Some([0.0, 0.0, 0.0]), "a broken pixel is black, not a hole");
        let short = Image::from_linear(2, 2, &radiance).expect_err("two pixels are not four");
        assert!(matches!(short, FinalError::Accumulation { pixels: 2, .. }), "{short}");
    }

    #[test]
    fn a_written_png_reads_back_with_its_size_and_its_pixels() {
        let image = image();
        let bytes = encode_png(&image, 1.0).expect("the image encodes");
        let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        let mut reader = decoder.read_info().expect("the bytes are a PNG");
        let mut buffer = vec![0u8; reader.output_buffer_size().expect("a bounded image")];
        let info = reader.next_frame(&mut buffer).expect("the frame decodes");
        assert_eq!((info.width, info.height), (2, 2));
        assert_eq!(info.color_type, png::ColorType::Rgba);
        let expected = image.to_rgba8(1.0);
        assert_eq!(buffer.get(..expected.len()), Some(expected.as_slice()), "the file carries the tone-mapped pixels");
        // The top-left pixel is black, its neighbour a mid grey and the bottom-right a hot highlight.
        assert_eq!(buffer.get(0..4), Some([0, 0, 0, 255].as_slice()));
        let middle = buffer.get(4).copied().unwrap_or(0);
        assert!((100..160).contains(&middle), "0.18 linear encoded as {middle}");
        // The bottom-right pixel is a hot orange: its red channel is past white and its blue is dark.
        let highlight = buffer.get(12..15).expect("four pixels");
        assert_eq!(highlight[0], 255, "a hot red is white in its own channel");
        assert!(highlight[2] < 220, "the blue channel keeps the colour: {highlight:?}");
    }

    #[test]
    fn a_png_written_from_ready_pixels_keeps_them_and_refuses_a_short_buffer() {
        // What the viewport preview hands over: the target's own bytes, already display-ready (J10).
        let pixels: Vec<u8> = vec![10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 100, 110, 120, 255];
        let bytes = encode_rgba8(2, 2, &pixels).expect("ready pixels encode");
        let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        let mut reader = decoder.read_info().expect("the bytes are a PNG");
        let mut buffer = vec![0u8; reader.output_buffer_size().expect("a bounded image")];
        let info = reader.next_frame(&mut buffer).expect("the frame decodes");
        assert_eq!((info.width, info.height), (2, 2));
        assert_eq!(buffer, pixels, "no curve runs over pixels that are already display values");

        // A buffer that is not four bytes per pixel of the size is a picture that does not exist.
        assert!(matches!(encode_rgba8(2, 2, &pixels[..12]), Err(FinalError::ImageSize { .. })));
        assert!(matches!(encode_rgba8(0, 2, &[]), Err(FinalError::ImageSize { .. })));
    }

    #[test]
    fn a_save_writes_the_png_the_exposure_names_and_a_second_save_writes_another() {
        let directory = scratch_dir("final-save");
        let picture = image();
        let first = directory.join("one.png");
        let second = directory.join("two.png");
        save(&picture, 1.0, &first).expect("the picture is saved");
        save(&picture, 4.0, &second).expect("a second save writes another file");
        assert!(first.is_file() && second.is_file(), "two saves, two files");
        // The file is the curve the exposure names, not the one the image was made with.
        assert_eq!(std::fs::read(&first).expect("the first file"), encode_png(&picture, 1.0).expect("encoded"));
        assert_eq!(std::fs::read(&second).expect("the second file"), encode_png(&picture, 4.0).expect("encoded"));
        assert_ne!(
            std::fs::read(&first).expect("the first file"),
            std::fs::read(&second).expect("the second file"),
            "a stop of exposure is another picture"
        );
        // A second save onto the same name replaces it rather than adding a suffix.
        save(&picture, 1.0, &second).expect("the same name again");
        assert_eq!(std::fs::read(&second).expect("the replaced file"), std::fs::read(&first).expect("the first"));
    }

    #[test]
    fn a_write_leaves_the_old_file_or_the_new_one_and_never_a_partial() {
        let directory = scratch_dir("final-write");
        let path = directory.join("image.png");
        let bytes = encode_png(&image(), 1.0).expect("the image encodes");
        write_atomic(&path, &bytes).expect("the first write lands");
        assert_eq!(std::fs::read(&path).expect("the file is there"), bytes);

        let replacement = encode_png(&Image::new(1, 1).expect("a pixel"), 1.0).expect("the image encodes");
        write_atomic(&path, &replacement).expect("the second write replaces it");
        assert_eq!(std::fs::read(&path).expect("the file is there"), replacement);

        // A destination that cannot be written is a sentence naming it, and no `.part` is left.
        let broken = directory.join("no-such-folder").join("image.png");
        let error = write_atomic(&broken, &bytes).expect_err("a missing directory is not writable");
        assert!(error.to_string().contains("image.png"), "{error}");
        let leftovers: Vec<_> = std::fs::read_dir(&directory)
            .expect("the scratch directory")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".part"))
            .collect();
        assert!(leftovers.is_empty(), "a failed write left {leftovers:?}");
    }

    #[test]
    fn a_crop_copies_the_radiance_and_refuses_a_rectangle_outside() {
        let picture = image();
        let cropped = picture.crop(1, 0, 1, 2).expect("the right column crops");
        assert_eq!((cropped.width(), cropped.height()), (1, 2));
        assert_eq!(cropped.radiance_at(0, 0), Some([0.18, 0.18, 0.18]));
        assert_eq!(cropped.radiance_at(0, 1), Some([40.0, 4.0, 0.4]));
        let outside = picture.crop(1, 0, 2, 2).expect_err("the crop leaves the image");
        assert!(matches!(outside, FinalError::CropOutsideImage { .. }), "{outside}");
    }

    #[test]
    fn the_blend_is_exact_at_both_ends_and_refuses_a_hostile_strength() {
        let raw = Image::from_linear(2, 1, &[[0.2, 0.4, 0.6], [0.0, 0.1, 0.2]]).expect("a raw picture");
        let filtered = Image::from_linear(2, 1, &[[0.6, 0.4, 0.2], [0.4, 0.5, 0.6]]).expect("a filtered picture");
        assert_eq!(blend(&raw, &filtered, 0.0).expect("raw"), raw, "zero is the samples exactly");
        assert_eq!(blend(&raw, &filtered, 1.0).expect("filtered"), filtered, "one is the filter exactly");
        let half = blend(&raw, &filtered, 0.5).expect("a midpoint");
        let close = |got: [f32; 3], want: [f32; 3]| got.iter().zip(want).all(|(got, want)| (got - want).abs() < 1.0e-6);
        assert!(close(half.radiance_at(0, 0).expect("a pixel"), [0.4, 0.4, 0.4]), "{:?}", half.radiance_at(0, 0));
        assert!(close(half.radiance_at(1, 0).expect("a pixel"), [0.2, 0.3, 0.4]), "{:?}", half.radiance_at(1, 0));
        for hostile in [-0.1, 1.1, f32::NAN, f32::INFINITY] {
            let error = blend(&raw, &filtered, hostile).expect_err("a hostile strength is refused");
            assert!(matches!(error, FinalError::DenoiseStrength { .. }), "{hostile} was accepted");
            assert!(error.to_string().contains("denoise"), "the sentence names the field: {error}");
        }
        let small = Image::from_linear(1, 1, &[[0.0, 0.0, 0.0]]).expect("one pixel");
        let size = blend(&raw, &small, 0.5).expect_err("two sizes do not blend");
        assert!(matches!(size, FinalError::MismatchedPictures { .. }), "{size}");
    }

    #[test]
    fn sixteen_bit_output_round_trips_linear_values_at_the_expected_bit_depth() {
        let image = Image::from_linear(2, 1, &[[0.18, 0.5, 0.9], [0.18001, 0.50001, 0.90001]]).expect("two pixels");
        let look = crate::look::Look::new();
        let expected = image.to_rgba16(1.0, &look);
        // Two linear values that the eight-bit grid collapses stay distinct at sixteen bits.
        let eight = image.to_rgba8(1.0);
        assert_eq!(eight[0], eight[4], "the eight-bit picture bands these two samples");
        assert_ne!(expected[0], expected[4], "the sixteen-bit picture keeps them apart");

        let bytes = encode_png16(&image, 1.0, &look).expect("a sixteen-bit PNG encodes");
        let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        let mut reader = decoder.read_info().expect("the bytes are a PNG");
        let mut buffer = vec![0u8; reader.output_buffer_size().expect("a bounded image")];
        let info = reader.next_frame(&mut buffer).expect("the frame decodes");
        assert_eq!((info.width, info.height), (2, 1));
        assert_eq!(info.bit_depth, png::BitDepth::Sixteen);
        assert_eq!(info.color_type, png::ColorType::Rgba);
        let decoded: Vec<u16> = buffer.as_chunks::<2>().0.iter().map(|pair| u16::from_be_bytes(*pair)).collect();
        assert_eq!(decoded, expected, "the PNG carries the sixteen-bit pixel values exactly");

        let tiff = encode_tiff16(&image, 1.0, &look).expect("a sixteen-bit TIFF encodes");
        assert_eq!(&tiff[0..2], b"II", "little-endian TIFF header");
        assert_eq!(u16::from_le_bytes([tiff[2], tiff[3]]), 42);
        let ifd = u32::from_le_bytes([tiff[4], tiff[5], tiff[6], tiff[7]]) as usize;
        let entries = u16::from_le_bytes([tiff[ifd], tiff[ifd + 1]]) as usize;
        let mut pixel_offset = 0usize;
        for index in 0..entries {
            let at = ifd + 2 + index * 12;
            let tag = u16::from_le_bytes([tiff[at], tiff[at + 1]]);
            let value = u32::from_le_bytes([tiff[at + 8], tiff[at + 9], tiff[at + 10], tiff[at + 11]]) as usize;
            if tag == 273 {
                pixel_offset = value;
            }
        }
        assert!(pixel_offset > 0, "the TIFF names its strip data");
        let pixels = &tiff[pixel_offset..];
        let mut decoded_tiff = Vec::new();
        for pixel in pixels.as_chunks::<6>().0 {
            for channel in pixel.as_chunks::<2>().0 {
                decoded_tiff.push(u16::from_le_bytes(*channel));
            }
        }
        let expected_rgb: Vec<u16> =
            expected.as_chunks::<4>().0.iter().flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect();
        assert_eq!(decoded_tiff, expected_rgb, "the TIFF carries the sixteen-bit RGB values exactly");
        assert_eq!(display_u16(0.18, 1.0), expected[0], "the quantiser is the image's own");
    }

    #[test]
    fn every_render_format_embeds_one_deterministic_metadata_block_that_reads_back() {
        // Y47: PNG 8-bit, PNG 16-bit and TIFF 16-bit carry the same canonical record as a text
        // chunk or ImageDescription, the string is deterministic and the reader round-trips it.
        let picture = image();
        let look = crate::look::Look::new();
        let directory = scratch_dir("final-metadata");
        for (format, extension) in
            [(Format::Png8, "png"), (Format::Png16, "png16.png"), (Format::Tiff16, "tiff16.tiff")]
        {
            let request = crate::Request::new(16, 16, 16).expect("a request");
            let settings = crate::Settings::new(request, 1.0).expect("settings");
            let mut metadata = crate::RenderMetadata::from_settings(&settings, 16, format, &look)
                .with_app("0.1.0", "abc123")
                .with_camera(scene::Camera::new(geom::DVec3::new(10.0, 20.0, 30.0), 1200.0).expect("camera"), "fit")
                .with_area("crop", Some([0, 0, 2, 2]), None)
                .with_scene_revision(9);
            metadata.width = picture.width();
            metadata.height = picture.height();
            metadata.frame_width = picture.width();
            metadata.frame_height = picture.height();
            let bytes = encode_with_metadata(&picture, 1.0, &look, format, &metadata).expect("encodes");
            let again = encode_with_metadata(&picture, 1.0, &look, format, &metadata).expect("encodes again");
            assert_eq!(bytes, again, "{extension}: the same render writes byte-identical bytes");
            let path = directory.join(format!("plate.{extension}"));
            save_with_format_metadata(&picture, 1.0, &look, format, &metadata, &path).expect("saves");
            assert_eq!(
                std::fs::read(&path).expect("the saved file"),
                bytes,
                "{extension}: the save is the encoder's bytes"
            );
            let read = crate::read_image_metadata(&path).expect("reads").expect("the record is present");
            assert_eq!(read, metadata, "{extension}: every field round-trips");
            assert_eq!(read.encode(), metadata.encode(), "{extension}: the block is canonical");
        }
        // A plain PNG without the record says so rather than inventing one.
        let plain = directory.join("plain.png");
        save(&picture, 1.0, &plain).expect("a plain PNG saves");
        assert_eq!(crate::read_image_metadata(&plain).expect("reads"), None);
        // A metadata block naming another format than the writer is refused by name.
        let wrong = crate::RenderMetadata::from_settings(
            &crate::Settings::new(crate::Request::new(16, 16, 1).expect("request"), 1.0).expect("settings"),
            1,
            Format::Png16,
            &look,
        );
        let refusal = encode_with_metadata(&picture, 1.0, &look, Format::Png8, &wrong).expect_err("mismatch");
        assert!(matches!(refusal, FinalError::Metadata { .. }), "{refusal}");
        assert!(refusal.to_string().contains("png16") && refusal.to_string().contains("png"), "{refusal}");
    }

    #[test]
    fn a_hostile_image_format_is_a_named_refusal_and_a_save_writes_the_chosen_one() {
        for word in ["exr", "jpg", "tiff32", "PNG16"] {
            let error = Format::parse(word).expect_err("an unknown format is refused");
            assert!(matches!(error, FinalError::OutputFormat { .. }), "{word}: {error}");
            assert!(error.to_string().contains(word), "the sentence names the word: {error}");
            assert!(error.to_string().contains("png16") && error.to_string().contains("tiff16"));
        }
        assert_eq!(Format::parse("png").expect("png"), Format::Png8);
        assert_eq!(Format::parse("png16").expect("png16"), Format::Png16);
        assert_eq!(Format::parse("tiff16").expect("tiff16"), Format::Tiff16);

        let directory = scratch_dir("final-format-save");
        let picture = image();
        let look = crate::look::Look::new();
        let png16 = directory.join("picture-16.png");
        let tiff16 = directory.join("picture-16.tiff");
        save_with_format(&picture, 1.0, &look, Format::Png16, &png16).expect("the PNG saves");
        save_with_format(&picture, 1.0, &look, Format::Tiff16, &tiff16).expect("the TIFF saves");
        assert_eq!(std::fs::read(&png16).expect("the PNG reads"), encode_png16(&picture, 1.0, &look).expect("encoded"));
        assert_eq!(
            std::fs::read(&tiff16).expect("the TIFF reads"),
            encode_tiff16(&picture, 1.0, &look).expect("encoded")
        );
        let small = Image::from_linear(1, 1, &[[0.0, 0.0, 0.0]]).expect("one pixel");
        assert!(encode_with(&small, 1.0, &look, Format::Png8).is_ok());
        assert!(matches!(Image::new(0, 1), Err(FinalError::ImageSize { .. })));
    }

    #[test]
    fn a_contact_sheet_is_a_grid_of_toned_cells_and_refuses_a_bad_shape() {
        let picture = image();
        let sheet = contact_sheet(
            &[
                ContactCell { image: &picture, exposure: 1.0, look: crate::look::Look::new() },
                ContactCell { image: &picture, exposure: 4.0, look: crate::look::Look::new() },
            ],
            2,
            8,
            8,
        )
        .expect("a two-cell sheet");
        assert_eq!((sheet.0, sheet.1), (16, 8));
        assert_eq!(sheet.2.len(), 16 * 8 * 4);
        assert_ne!(sheet.2, vec![0; 16 * 8 * 4], "the cells carry pixels");
        // The same picture at a brighter exposure is a brighter cell.
        let dim = fit_cell(&picture, 1.0, 8, 8).expect("one cell");
        let bright = fit_cell(&picture, 4.0, 8, 8).expect("one cell");
        assert_ne!(dim, bright, "the cell's own exposure is applied");
        assert!(compose_cells(&[], 2, 8, 8).is_err(), "an empty sheet is refused");
        assert!(compose_cells(&[vec![0; 4]], 2, 8, 8).is_err(), "a short cell is refused");
    }
    #[test]
    fn every_aov_name_parses_and_linear_encoding_rounds_its_unit_value() {
        for aov in Aov::ALL {
            assert_eq!(Aov::parse(aov.name()).expect("a named channel"), aov);
        }
        assert_eq!(Aov::parse_list("raw,direct,raw").expect("a list"), vec![Aov::Raw, Aov::Direct]);
        assert_eq!(Aov::parse_list("all").expect("all channels"), Aov::ALL.to_vec());
        for bad in ["depth", "raw,", "RAW", ""] {
            let error = Aov::parse_list(bad).expect_err("an unknown channel is refused");
            assert!(matches!(error, FinalError::AovName { .. }), "{bad}: {error}");
        }
        assert!(FinalError::AovName { name: "depth".to_owned() }.to_string().contains("depth"));
        let sample = Image::from_linear(2, 1, &[[0.5, 0.25, 1.0], [-0.5, 0.0, 0.5]]).expect("two pixels");
        // Each channel's scale is the one its own doc states.
        assert_eq!(Aov::Normal.unit_value([-1.0, 0.0, 1.0]), [0.0, 0.5, 1.0]);
        assert_eq!(Aov::Distance.unit_value([10_000.0, 0.0, 5_000.0]), [1.0, 0.0, 0.5]);
        assert_eq!(
            Aov::Variance.unit_value([1.0 / AOV_VARIANCE_SCALE, 0.0, 2.0]),
            [1.0, 0.0, 2.0 * AOV_VARIANCE_SCALE]
        );
        assert_eq!(Aov::Raw.unit_value([0.5, 2.0, 0.25]), [0.5, 2.0, 0.25]);
        assert!(Aov::Raw.unit_value([f32::NAN, 0.0, 0.0])[0].is_nan());
        for aov in Aov::ALL {
            let bytes = to_linear_aov8(&sample, aov);
            assert_eq!(bytes.len(), 2 * 4);
            for (pixel, rgba) in sample.linear().iter().zip(bytes.as_chunks::<4>().0) {
                let unit = aov.unit_value(*pixel);
                for (channel, code) in unit.into_iter().zip(&rgba[..3]) {
                    let expected =
                        if channel.is_finite() { (channel.clamp(0.0, 1.0) * 255.0).round() as u8 } else { 0 };
                    assert_eq!(*code, expected, "{aov:?} channel {channel} encoded as {code}");
                }
                assert_eq!(rgba[3], 255, "an AOV is opaque");
            }
            let encoded = encode_aov_png(&sample, aov).expect("the linear AOV encodes");
            let decoder = png::Decoder::new(std::io::Cursor::new(encoded));
            let mut reader = decoder.read_info().expect("the bytes are a PNG");
            let mut buffer = vec![0u8; reader.output_buffer_size().expect("a bounded image")];
            let info = reader.next_frame(&mut buffer).expect("the frame decodes");
            assert_eq!((info.width, info.height), (2, 1));
            assert_eq!(info.bit_depth, png::BitDepth::Eight);
            assert_eq!(&buffer[..8], &to_linear_aov8(&sample, aov), "linear data has no transfer curve");
        }
        let directory = scratch_dir("final-aov-save");
        let out = directory.join("plate.png");
        assert_eq!(Aov::Raw.beside(&out), directory.join("plate.raw.png"));
        save_aov(&sample, Aov::Raw, &Aov::Raw.beside(&out)).expect("the AOV saves");
        assert_eq!(
            std::fs::read(Aov::Raw.beside(&out)).expect("the file reads"),
            encode_aov_png(&sample, Aov::Raw).expect("encoded")
        );
    }
}
