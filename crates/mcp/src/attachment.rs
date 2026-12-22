//! Image attachments a chat message may carry: limits, format sniffing and the data URL a
//! multimodal wire sends (J38).
//!
//! The bytes live only in the chat turn and its wire request: they never enter the document, the
//! undo history, the repository or a log line. The shell reads a file a person picked and hands the
//! bytes here, where the type and dimensions are checked before any message is built, so a hostile
//! or malformed file becomes one readable sentence instead of an allocation or a failed request.

use std::fmt;

use thiserror::Error;

use crate::preview::base64;

/// The most images one chat message may carry.
pub const MAX_ATTACHMENTS: usize = 4;

/// The largest encoded image file one attachment may hold, in bytes (8 MiB).
pub const MAX_ATTACHMENT_BYTES: usize = 8 * 1024 * 1024;

/// The longest side one attachment may have, in pixels.
pub const MAX_ATTACHMENT_SIDE: u32 = 4096;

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
    bytes: Vec<u8>,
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
        Ok(Self { name: name.into(), mime, width, height, bytes })
    }

    /// The image's encoded bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The data URL a multimodal `image_url` part carries.
    pub fn data_url(&self) -> String {
        format!("data:{};base64,{}", self.mime, base64(&self.bytes))
    }

    /// The file's name and pixel size, for a preview chip.
    pub fn summary(&self) -> String {
        format!("{} ({} x {})", self.name, self.width, self.height)
    }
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

    #[test]
    fn the_debug_form_never_prints_the_image_bytes() {
        let image = ImageAttachment::from_bytes("secret.png", png(1, 1)).expect("a PNG");
        let debug = format!("{image:?}");
        assert!(debug.contains("secret.png") && debug.contains("bytes: 29"), "{debug}");
        assert!(!debug.contains("89PNG"), "the bytes are not printed: {debug}");
    }
}
