//! Image attachments a chat message may carry: limits, format sniffing and the data URL a
//! multimodal wire sends (J38).
//!
//! The bytes live only in the chat turn and its wire request: they never enter the document, the
//! undo history, the repository or a log line. The shell reads a file a person picked and hands the
//! bytes here, where the type and dimensions are checked before any message is built, so a hostile
//! or malformed file becomes one readable sentence instead of an allocation or a failed request.

use std::fmt;
use std::io::Cursor;
use std::sync::Arc;

use image::ImageEncoder as _;
use thiserror::Error;

use crate::preview::base64;

/// The most images one chat message may carry.
pub const MAX_ATTACHMENTS: usize = 4;

/// The largest encoded image file one attachment may hold, in bytes (8 MiB).
pub const MAX_ATTACHMENT_BYTES: usize = 8 * 1024 * 1024;

/// The longest side one attachment may have, in pixels.
pub const MAX_ATTACHMENT_SIDE: u32 = 4096;

/// The longest side a crop may have, in pixels.
pub const MAX_CROP_SIDE: u32 = 1024;

/// The largest a crop may weigh once encoded as PNG, in bytes (1 MiB).
pub const MAX_CROP_BYTES: usize = 1024 * 1024;

/// The largest enlargement factor one crop request may ask for.
pub const MAX_CROP_ZOOM: f64 = 16.0;

/// Why an image could not be attached, in one sentence a person reads.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum AttachmentError {
    /// The file was empty or named no image.
    #[error("the attachment is empty or names no image")]
    Empty,
    /// The file is larger than [`MAX_ATTACHMENT_BYTES`].
    #[error("the image is {bytes} bytes; an attachment may be at most {MAX_ATTACHMENT_BYTES} bytes (8 MiB)")]
    TooLarge {
        /// The file's size in bytes.
        bytes: usize,
    },
    /// The bytes are not PNG, JPEG or WebP.
    #[error("the file is not a PNG, JPEG or WebP image this build can attach")]
    UnknownFormat,
    /// A side is zero or past [`MAX_ATTACHMENT_SIDE`].
    #[error("the image is {width} by {height} pixels; the longest side may be {MAX_ATTACHMENT_SIDE} pixels")]
    BadSize {
        /// The width read from the header.
        width: u32,
        /// The height read from the header.
        height: u32,
    },
    /// More than [`MAX_ATTACHMENTS`] images were attached to one message.
    #[error("a message may carry at most {MAX_ATTACHMENTS} images")]
    TooMany,
}

/// One image attached to a chat message.
#[derive(Clone, PartialEq, Eq)]
pub struct ImageAttachment {
    /// The file's own name, without a directory; the only part the wire and panel show.
    pub name: String,
    /// The media type: `image/png`, `image/jpeg` or `image/webp`.
    pub mime: &'static str,
    /// The image's width in pixels, read from its header.
    pub width: u32,
    /// The image's height in pixels, read from its header.
    pub height: u32,
    bytes: Arc<[u8]>,
}

/// The bytes are never printed: a debug line must not leak an image into a log.
impl fmt::Debug for ImageAttachment {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ImageAttachment")
            .field("name", &self.name)
            .field("mime", &self.mime)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

impl ImageAttachment {
    /// Checks the bytes and builds one attachment, reading the format and size from its header.
    pub fn from_bytes(name: impl Into<String>, bytes: Vec<u8>) -> Result<Self, AttachmentError> {
        if bytes.is_empty() {
            return Err(AttachmentError::Empty);
        }
        if bytes.len() > MAX_ATTACHMENT_BYTES {
            return Err(AttachmentError::TooLarge { bytes: bytes.len() });
        }
        let (mime, width, height) = sniff(&bytes).ok_or(AttachmentError::UnknownFormat)?;
        if width == 0 || height == 0 || width > MAX_ATTACHMENT_SIDE || height > MAX_ATTACHMENT_SIDE {
            return Err(AttachmentError::BadSize { width, height });
        }
        Ok(Self { name: name.into(), mime, width, height, bytes: bytes.into() })
    }

    /// The image's encoded bytes.
    pub fn bytes(&self) -> &[u8] {
        self.bytes.as_ref()
    }

    /// The data URL a multimodal `image_url` part carries.
    pub fn data_url(&self) -> String {
        format!("data:{};base64,{}", self.mime, base64(self.bytes.as_ref()))
    }

    /// Decodes one `image_url` data URL into a checked attachment (J58).
    pub fn from_data_url(name: impl Into<String>, url: &str) -> Result<Self, AttachmentError> {
        let rest = url.strip_prefix("data:").ok_or(AttachmentError::UnknownFormat)?;
        let (meta, payload) = rest.split_once(',').ok_or(AttachmentError::UnknownFormat)?;
        let mime = meta.strip_suffix(";base64").ok_or(AttachmentError::UnknownFormat)?;
        if !matches!(mime, "image/png" | "image/jpeg" | "image/webp") {
            return Err(AttachmentError::UnknownFormat);
        }
        let max_encoded = MAX_ATTACHMENT_BYTES.div_ceil(3).saturating_mul(4);
        if payload.len() > max_encoded {
            return Err(AttachmentError::TooLarge { bytes: payload.len() });
        }
        let bytes = decode_base64(payload).ok_or(AttachmentError::UnknownFormat)?;
        Self::from_bytes(name, bytes)
    }

    /// Crops a pixel or normalized rectangle, enlarges it by `zoom` and answers one bounded PNG
    /// (J58).
    ///
    /// The rectangle has a top-left origin and an exclusive right and bottom edge. A request past
    /// the image, degenerate, non-finite or with an unusable zoom is refused with a sentence; the
    /// output scale is reduced uniformly when an enlargement would pass [`MAX_CROP_SIDE`], and a
    /// picture that still encodes above [`MAX_CROP_BYTES`] is refused rather than sent.
    pub fn crop(&self, rect: [f64; 4], normalized: bool, zoom: Option<f64>) -> Result<CropResult, CropError> {
        let [rx0, ry0, rx1, ry1] = rect;
        if ![rx0, ry0, rx1, ry1].iter().all(|value| value.is_finite()) {
            return Err(CropError::Rect("the crop rectangle coordinates must be finite numbers".to_owned()));
        }
        let zoom = zoom.unwrap_or(1.0);
        if !zoom.is_finite() || zoom <= 0.0 || zoom > MAX_CROP_ZOOM {
            return Err(CropError::Zoom(zoom));
        }
        let width = self.width as f64;
        let height = self.height as f64;
        let (x0, y0, x1, y1) = if normalized {
            if [rx0, ry0, rx1, ry1].iter().any(|value| *value < 0.0 || *value > 1.0) {
                return Err(CropError::Rect(format!(
                    "a normalized crop rectangle must keep every coordinate between 0 and 1, not {}",
                    rect.iter().map(|value| value.to_string()).collect::<Vec<_>>().join(", ")
                )));
            }
            (
                (rx0 * width).floor() as i64,
                (ry0 * height).floor() as i64,
                (rx1 * width).ceil() as i64,
                (ry1 * height).ceil() as i64,
            )
        } else {
            let values = [rx0, ry0, rx1, ry1];
            if values.iter().any(|value| value.fract().abs() > 1e-6) {
                return Err(CropError::Rect(
                    "a pixel crop rectangle must use whole pixel coordinates; set `normalized` for fractions"
                        .to_owned(),
                ));
            }
            if rx1 < 0.0 || ry1 < 0.0 || rx0 > width || ry0 > height {
                return Err(CropError::OutOfBounds {
                    x0: rx0 as i64,
                    y0: ry0 as i64,
                    x1: rx1 as i64,
                    y1: ry1 as i64,
                    width: self.width,
                    height: self.height,
                });
            }
            (rx0 as i64, ry0 as i64, rx1 as i64, ry1 as i64)
        };
        let width_i = i64::from(self.width);
        let height_i = i64::from(self.height);
        if x0 < 0 || y0 < 0 || x1 > width_i || y1 > height_i {
            return Err(CropError::OutOfBounds { x0, y0, x1, y1, width: self.width, height: self.height });
        }
        if x1 <= x0 || y1 <= y0 {
            return Err(CropError::Degenerate { x0, y0, x1, y1 });
        }
        let format = match self.mime {
            "image/png" => image::ImageFormat::Png,
            "image/jpeg" => image::ImageFormat::Jpeg,
            "image/webp" => image::ImageFormat::WebP,
            _ => {
                return Err(CropError::Decode {
                    name: self.name.clone(),
                    reason: "unsupported image format".to_owned(),
                });
            }
        };
        let decoded = image::load_from_memory_with_format(self.bytes.as_ref(), format)
            .map_err(|error| CropError::Decode { name: self.name.clone(), reason: error.to_string() })?;
        if decoded.width() != self.width || decoded.height() != self.height {
            return Err(CropError::Decode {
                name: self.name.clone(),
                reason: format!(
                    "the header states {} by {} pixels but the picture decodes as {} by {}",
                    self.width,
                    self.height,
                    decoded.width(),
                    decoded.height()
                ),
            });
        }
        let rgba = decoded.to_rgba8();
        let (x0, y0, x1, y1) = (x0 as u32, y0 as u32, x1 as u32, y1 as u32);
        let crop_w = x1 - x0;
        let crop_h = y1 - y0;
        let requested_w = f64::from(crop_w) * zoom;
        let requested_h = f64::from(crop_h) * zoom;
        let fit = (f64::from(MAX_CROP_SIDE) / requested_w).min(f64::from(MAX_CROP_SIDE) / requested_h).min(1.0);
        let effective = zoom * fit;
        let out_w = (f64::from(crop_w) * effective).round().clamp(1.0, f64::from(MAX_CROP_SIDE)) as u32;
        let out_h = (f64::from(crop_h) * effective).round().clamp(1.0, f64::from(MAX_CROP_SIDE)) as u32;
        let cropped = image::imageops::crop_imm(&rgba, x0, y0, crop_w, crop_h).to_image();
        let out = if (out_w, out_h) == (crop_w, crop_h) {
            cropped
        } else {
            image::imageops::resize(&cropped, out_w, out_h, image::imageops::FilterType::Nearest)
        };
        let mut png = Vec::new();
        let mut cursor = Cursor::new(&mut png);
        image::codecs::png::PngEncoder::new(&mut cursor)
            .write_image(out.as_raw(), out_w, out_h, image::ExtendedColorType::Rgba8)
            .map_err(|error| CropError::Decode { name: self.name.clone(), reason: error.to_string() })?;
        if png.len() > MAX_CROP_BYTES {
            return Err(CropError::TooLarge { bytes: png.len() });
        }
        Ok(CropResult {
            source_width: self.width,
            source_height: self.height,
            rect: [x0, y0, x1, y1],
            width: out_w,
            height: out_h,
            zoom: effective,
            png,
        })
    }

    /// The file's name and pixel size, for a preview chip.
    pub fn summary(&self) -> String {
        format!("{} ({} x {})", self.name, self.width, self.height)
    }
}

/// One crop the tool produced: the bounded PNG and the geometry it read (J58).
#[derive(Clone, Debug, PartialEq)]
pub struct CropResult {
    /// The source attachment's width in pixels.
    pub source_width: u32,
    /// The source attachment's height in pixels.
    pub source_height: u32,
    /// The crop rectangle in source pixels, `[x0, y0, x1, y1]`, top-left origin, exclusive edges.
    pub rect: [u32; 4],
    /// The output PNG's width in pixels.
    pub width: u32,
    /// The output PNG's height in pixels.
    pub height: u32,
    /// The enlargement factor actually used, after the side cap reduced the request.
    pub zoom: f64,
    /// The encoded PNG bytes, never larger than [`MAX_CROP_BYTES`].
    pub png: Vec<u8>,
}

/// Why a crop could not be produced, in one sentence a person reads.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum CropError {
    /// The rectangle is malformed, non-finite or not made of whole pixels.
    #[error("the crop rectangle is invalid: {0}")]
    Rect(String),
    /// The rectangle reaches past the image.
    #[error("the crop rectangle [{x0}, {y0}, {x1}, {y1}] is outside the {width} by {height} image")]
    OutOfBounds {
        /// Left edge requested.
        x0: i64,
        /// Top edge requested.
        y0: i64,
        /// Right edge requested.
        x1: i64,
        /// Bottom edge requested.
        y1: i64,
        /// Source width in pixels.
        width: u32,
        /// Source height in pixels.
        height: u32,
    },
    /// The rectangle covers no pixels.
    #[error(
        "the crop rectangle [{x0}, {y0}, {x1}, {y1}] is degenerate: its right edge must be past its left edge and its bottom edge past its top edge"
    )]
    Degenerate {
        /// Left edge.
        x0: i64,
        /// Top edge.
        y0: i64,
        /// Right edge.
        x1: i64,
        /// Bottom edge.
        y1: i64,
    },
    /// The enlargement factor is not a usable positive factor within [`MAX_CROP_ZOOM`].
    #[error("the zoom {0} is not a finite positive factor no larger than {MAX_CROP_ZOOM}")]
    Zoom(f64),
    /// The attachment's bytes could not be decoded.
    #[error("the attachment `{name}` could not be decoded: {reason}")]
    Decode {
        /// The attachment's name.
        name: String,
        /// What the decoder said.
        reason: String,
    },
    /// The encoded PNG is larger than [`MAX_CROP_BYTES`].
    #[error(
        "the cropped picture encodes to {bytes} bytes, over the {MAX_CROP_BYTES}-byte cap; request a smaller rectangle or zoom"
    )]
    TooLarge {
        /// The encoded byte count.
        bytes: usize,
    },
}

/// One image in a chat's history, ready to crop or carrying why a restored URL could not be read
/// (J58).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatImage {
    name: String,
    state: Result<ImageAttachment, String>,
}

impl ChatImage {
    /// An image from the live conversation.
    pub fn ready(image: ImageAttachment) -> Self {
        Self { name: image.name.clone(), state: Ok(image) }
    }

    /// An image rebuilt from one wire `image_url` part, numbered from one in history order.
    pub fn from_data_url(ordinal: usize, url: &str) -> Self {
        let extension = if url.starts_with("data:image/jpeg;") {
            "jpg"
        } else if url.starts_with("data:image/webp;") {
            "webp"
        } else {
            "png"
        };
        let name = format!("image-{ordinal}.{extension}");
        match ImageAttachment::from_data_url(&name, url) {
            Ok(image) => Self { name, state: Ok(image) },
            Err(error) => Self { name, state: Err(format!("image attachment {ordinal} cannot be read: {error}")) },
        }
    }

    /// An image part that carried no usable URL.
    pub fn unreadable(ordinal: usize, reason: impl Into<String>) -> Self {
        Self {
            name: format!("image-{ordinal}.png"),
            state: Err(format!("image attachment {ordinal} cannot be read: {}", reason.into())),
        }
    }

    /// The attachment's display name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The attachment, or the readable sentence that says why it is unavailable.
    pub fn attachment(&self) -> Result<&ImageAttachment, &str> {
        self.state.as_ref().map_err(String::as_str)
    }
}

/// Decodes standard padded base64, refusing any other shape (J58).
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for (index, chunk) in bytes.chunks(4).enumerate() {
        let last = index + 1 == bytes.len() / 4;
        let value = |byte: u8| -> Option<u32> {
            match byte {
                b'A'..=b'Z' => Some(u32::from(byte - b'A')),
                b'a'..=b'z' => Some(u32::from(byte - b'a') + 26),
                b'0'..=b'9' => Some(u32::from(byte - b'0') + 52),
                b'+' => Some(62),
                b'/' => Some(63),
                _ => None,
            }
        };
        let first = value(*chunk.first()?)?;
        let second = value(*chunk.get(1)?)?;
        let third = chunk.get(2).copied().unwrap_or(b'=');
        let fourth = chunk.get(3).copied().unwrap_or(b'=');
        let triple = (first << 18) | (second << 12);
        match (third, fourth) {
            (b'=', b'=') if last => {
                out.push(((triple >> 16) & 0xff) as u8);
            }
            (b'=', _) => return None,
            (third, b'=') if last => {
                let third = value(third)?;
                let triple = triple | (third << 6);
                out.push(((triple >> 16) & 0xff) as u8);
                out.push(((triple >> 8) & 0xff) as u8);
            }
            (_, b'=') => return None,
            (third, fourth) => {
                let third = value(third)?;
                let fourth = value(fourth)?;
                let triple = triple | (third << 6) | fourth;
                out.push(((triple >> 16) & 0xff) as u8);
                out.push(((triple >> 8) & 0xff) as u8);
                out.push((triple & 0xff) as u8);
            }
        }
    }
    Some(out)
}

/// The media type and pixel size of a PNG, JPEG or WebP image, read from its header.
fn sniff(bytes: &[u8]) -> Option<(&'static str, u32, u32)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        if bytes.len() < 24 || &bytes[12..16] != b"IHDR" {
            return None;
        }
        let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return Some(("image/png", width, height));
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        let (width, height) = jpeg_size(bytes)?;
        return Some(("image/jpeg", width, height));
    }
    if bytes.len() >= 16 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        let (width, height) = webp_size(bytes)?;
        return Some(("image/webp", width, height));
    }
    None
}

/// The width and height from a JPEG's Start-Of-Frame segment.
fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2usize;
    while i + 1 < bytes.len() {
        while i < bytes.len() && bytes[i] == 0xFF {
            i += 1;
        }
        let marker = *bytes.get(i)?;
        i += 1;
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        let len = usize::from(u16::from_be_bytes([*bytes.get(i)?, *bytes.get(i + 1)?]));
        if len < 2 {
            break;
        }
        let is_sof = matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF);
        if is_sof {
            let height = u32::from(u16::from_be_bytes([*bytes.get(i + 3)?, *bytes.get(i + 4)?]));
            let width = u32::from(u16::from_be_bytes([*bytes.get(i + 5)?, *bytes.get(i + 6)?]));
            return Some((width, height));
        }
        i = i.checked_add(len)?;
    }
    None
}

/// The width and height from a WebP VP8X, VP8 or VP8L chunk.
fn webp_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let fourcc = bytes.get(12..16)?;
    match fourcc {
        b"VP8X" => {
            let payload = bytes.get(20..)?;
            if payload.len() < 10 {
                return None;
            }
            let width = 1 + (u32::from(payload[4]) | (u32::from(payload[5]) << 8) | (u32::from(payload[6]) << 16));
            let height = 1 + (u32::from(payload[7]) | (u32::from(payload[8]) << 8) | (u32::from(payload[9]) << 16));
            Some((width, height))
        }
        b"VP8 " => {
            if bytes.get(23..26)? != [0x9D, 0x01, 0x2A] {
                return None;
            }
            let width = u32::from(u16::from_le_bytes([*bytes.get(26)?, *bytes.get(27)?]) & 0x3FFF);
            let height = u32::from(u16::from_le_bytes([*bytes.get(28)?, *bytes.get(29)?]) & 0x3FFF);
            Some((width, height))
        }
        b"VP8L" => {
            if *bytes.get(20)? != 0x2F {
                return None;
            }
            let bits = u32::from_le_bytes([*bytes.get(21)?, *bytes.get(22)?, *bytes.get(23)?, *bytes.get(24)?]);
            let width = 1 + (bits & 0x3FFF);
            let height = 1 + ((bits >> 14) & 0x3FFF);
            Some((width, height))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
        bytes
    }

    #[test]
    fn png_jpeg_and_webp_headers_give_the_type_and_size() {
        let png = ImageAttachment::from_bytes("cabinet.png", png(640, 480)).expect("a PNG");
        assert_eq!(png.mime, "image/png");
        assert_eq!((png.width, png.height), (640, 480));
        assert!(png.data_url().starts_with("data:image/png;base64,iVBORw0KGgo"));
        assert_eq!(png.bytes().len(), 29);

        // Minimal JPEG: SOI, APP0 segment, SOF0 with 32 x 24.
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00, 0xFF, 0xC0, 0x00, 0x08, 0x08];
        jpeg.extend_from_slice(&24u16.to_be_bytes());
        jpeg.extend_from_slice(&32u16.to_be_bytes());
        jpeg.extend_from_slice(&[0x01, 0x01, 0x11, 0x00]);
        let jpeg = ImageAttachment::from_bytes("photo.jpg", jpeg).expect("a JPEG");
        assert_eq!(jpeg.mime, "image/jpeg");
        assert_eq!((jpeg.width, jpeg.height), (32, 24));

        // Minimal WebP VP8X chunk: 100 x 50.
        let mut webp = b"RIFF\x00\x00\x00\x00WEBPVP8X\x0A\x00\x00\x00".to_vec();
        webp.extend_from_slice(&[0, 0, 0, 0]);
        webp.extend_from_slice(&[99, 0, 0, 49, 0, 0]);
        let webp = ImageAttachment::from_bytes("shot.webp", webp).expect("a WebP");
        assert_eq!(webp.mime, "image/webp");
        assert_eq!((webp.width, webp.height), (100, 50));
    }

    #[test]
    fn a_bad_format_empty_large_or_wide_file_is_a_readable_refusal() {
        assert_eq!(ImageAttachment::from_bytes("empty.png", Vec::new()), Err(AttachmentError::Empty));
        assert_eq!(
            ImageAttachment::from_bytes("text.txt", b"hello world".to_vec()),
            Err(AttachmentError::UnknownFormat)
        );
        let huge = vec![0u8; MAX_ATTACHMENT_BYTES + 1];
        assert!(matches!(ImageAttachment::from_bytes("huge.png", huge), Err(AttachmentError::TooLarge { .. })));
        let wide = png(MAX_ATTACHMENT_SIDE + 1, 1);
        assert!(matches!(ImageAttachment::from_bytes("wide.png", wide), Err(AttachmentError::BadSize { .. })));
        let zero = png(0, 10);
        assert!(matches!(ImageAttachment::from_bytes("zero.png", zero), Err(AttachmentError::BadSize { .. })));
    }

    fn generated_png(width: u32, height: u32, mut pixel: impl FnMut(u32, u32) -> [u8; 4]) -> Vec<u8> {
        use image::ImageEncoder as _;
        use std::io::Cursor;
        let image = image::RgbaImage::from_fn(width, height, |x, y| image::Rgba(pixel(x, y)));
        let mut png = Vec::new();
        let mut cursor = Cursor::new(&mut png);
        image::codecs::png::PngEncoder::new(&mut cursor)
            .write_image(image.as_raw(), width, height, image::ExtendedColorType::Rgba8)
            .expect("the test picture encodes");
        png
    }

    #[test]
    fn a_crop_returns_the_requested_region_enlarged_and_a_normalized_rect_maps_to_pixels() {
        let source = ImageAttachment::from_bytes(
            "grid.png",
            generated_png(8, 8, |x, y| [(x * 20) as u8, (y * 30) as u8, 7, 255]),
        )
        .expect("a PNG");
        let cropped = source.crop([2.0, 1.0, 6.0, 5.0], false, Some(2.0)).expect("an in-bounds crop");
        assert_eq!(cropped.rect, [2, 1, 6, 5]);
        assert_eq!((cropped.source_width, cropped.source_height), (8, 8));
        assert_eq!((cropped.width, cropped.height), (8, 8));
        assert_eq!(cropped.zoom, 2.0);
        let decoded = image::load_from_memory(&cropped.png).expect("a PNG").to_rgba8();
        assert_eq!(decoded.dimensions(), (8, 8));
        assert_eq!(decoded.get_pixel(0, 0).0, [40, 30, 7, 255], "the region starts at the requested corner");
        assert_eq!(decoded.get_pixel(1, 1).0, [40, 30, 7, 255], "nearest enlargement keeps the pixel sharp");
        assert_eq!(decoded.get_pixel(7, 7).0, [100, 120, 7, 255], "the region ends at the requested corner");

        let normalized = source.crop([0.25, 0.25, 0.75, 0.75], true, None).expect("a normalized crop");
        assert_eq!(normalized.rect, [2, 2, 6, 6]);
        assert_eq!((normalized.width, normalized.height), (4, 4));
        assert_eq!(normalized.zoom, 1.0);

        let restored = ImageAttachment::from_data_url("restored.png", &source.data_url()).expect("the URL decodes");
        assert_eq!(restored.bytes(), source.bytes());
        assert_eq!((restored.width, restored.height), (8, 8));
    }

    #[test]
    fn invalid_rectangles_zooms_and_unsupported_attachments_are_readable_refusals() {
        let source =
            ImageAttachment::from_bytes("grid.png", generated_png(8, 8, |_, _| [1, 2, 3, 255])).expect("a PNG");
        let out = source.crop([0.0, 0.0, 9.0, 4.0], false, None).expect_err("past the right edge");
        assert!(out.to_string().contains("outside") && out.to_string().contains("8 by 8"), "{out}");
        let negative = source.crop([-1.0, 0.0, 4.0, 4.0], false, None).expect_err("a negative edge");
        assert!(negative.to_string().contains("outside"), "{negative}");
        let degenerate = source.crop([4.0, 0.0, 4.0, 4.0], false, None).expect_err("an empty region");
        assert!(degenerate.to_string().contains("degenerate"), "{degenerate}");
        let fractional = source.crop([1.5, 0.0, 4.0, 4.0], false, None).expect_err("half a pixel");
        assert!(fractional.to_string().contains("whole pixel"), "{fractional}");
        let bad_normalized = source.crop([0.0, 0.0, 1.2, 1.0], true, None).expect_err("over 1");
        assert!(bad_normalized.to_string().contains("between 0 and 1"), "{bad_normalized}");
        for zoom in [0.0, -2.0, MAX_CROP_ZOOM + 1.0, f64::NAN] {
            let refused = source.crop([0.0, 0.0, 4.0, 4.0], false, Some(zoom)).expect_err("a bad zoom");
            assert!(refused.to_string().contains("zoom"), "{refused}");
        }
        let unsupported = ChatImage::from_data_url(1, "data:image/gif;base64,R0lGODlhAQABAAAAACw=");
        let sentence = unsupported.attachment().expect_err("GIF is not an attachable format");
        assert!(sentence.contains("attachment 1") && sentence.contains("PNG, JPEG or WebP"), "{sentence}");
    }

    #[test]
    fn the_side_cap_shrinks_a_large_zoom_and_the_byte_cap_refuses_a_heavy_picture() {
        let flat =
            ImageAttachment::from_bytes("flat.png", generated_png(400, 400, |_, _| [10, 20, 30, 255])).expect("a PNG");
        let capped = flat.crop([0.0, 0.0, 400.0, 400.0], false, Some(8.0)).expect("a capped crop");
        assert_eq!((capped.width, capped.height), (MAX_CROP_SIDE, MAX_CROP_SIDE));
        assert!(capped.zoom < 8.0 && capped.zoom > 2.5, "the scale was reduced uniformly: {}", capped.zoom);
        assert!(capped.png.len() <= MAX_CROP_BYTES);

        let mut state = 0x1234_5678u32;
        let noise = generated_png(1024, 1024, |_, _| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            [state as u8, (state >> 8) as u8, (state >> 16) as u8, 255]
        });
        let heavy = ImageAttachment::from_bytes("noise.png", noise).expect("a PNG");
        let refused = heavy.crop([0.0, 0.0, 1024.0, 1024.0], false, None).expect_err("over the byte cap");
        assert!(matches!(refused, CropError::TooLarge { .. }), "{refused}");
        assert!(refused.to_string().contains(&MAX_CROP_BYTES.to_string()), "{refused}");
    }

    #[test]
    fn the_debug_form_never_prints_the_image_bytes() {
        let image = ImageAttachment::from_bytes("secret.png", png(1, 1)).expect("a PNG");
        let debug = format!("{image:?}");
        assert!(debug.contains("secret.png") && debug.contains("bytes: 29"), "{debug}");
        assert!(!debug.contains("89PNG"), "the bytes are not printed: {debug}");
    }
}
