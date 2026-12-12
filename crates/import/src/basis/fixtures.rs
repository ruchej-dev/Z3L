//! Blocks and fields built in memory.
//!
//! A paid library sample is never checked in, so every test of this module writes the bytes it reads:
//! a block's dictionary, a field of each type, and the container around them. The builders state the
//! grammar of `docs/domain/basis-file.md` in the smallest form that exercises it.

#![allow(clippy::expect_used)]

use std::io::Write;

use flate2::Compression;
use flate2::write::ZlibEncoder;

use crate::basis::MAGIC;
use crate::basis::container::BLOCK;
use crate::basis::node::{BLOB, BYTE, FALSE, INT, OBJECT, REAL, TEXT, TICKS, TRUE};

/// One field: a name id, a zero child count, a type and its payload.
pub(crate) fn field(id: u32, kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.push(kind);
    out.extend_from_slice(payload);
    out
}

/// An object field holding `kids`.
pub(crate) fn object(id: u32, kids: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&u32::try_from(kids.len()).expect("few children").to_le_bytes());
    out.push(OBJECT);
    for kid in kids {
        out.extend_from_slice(kid);
    }
    out
}

/// A text field, which the file writes in little-endian UTF-16.
pub(crate) fn text(id: u32, value: &str) -> Vec<u8> {
    let units: Vec<u16> = value.encode_utf16().collect();
    let mut payload = Vec::new();
    payload.extend_from_slice(&u32::try_from(units.len()).expect("a short text").to_le_bytes());
    for unit in units {
        payload.extend_from_slice(&unit.to_le_bytes());
    }
    field(id, TEXT, &payload)
}

/// A blob field.
pub(crate) fn blob(id: u32, bytes: &[u8]) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&u32::try_from(bytes.len()).expect("a short blob").to_le_bytes());
    payload.extend_from_slice(bytes);
    field(id, BLOB, &payload)
}

/// A signed thirty-two-bit integer field.
pub(crate) fn int(id: u32, value: i32) -> Vec<u8> {
    field(id, INT, &value.to_le_bytes())
}

/// A byte field.
pub(crate) fn byte(id: u32, value: u8) -> Vec<u8> {
    field(id, BYTE, &[value])
}

/// A double field.
pub(crate) fn real(id: u32, value: f64) -> Vec<u8> {
    field(id, REAL, &value.to_le_bytes())
}

/// A flag field, which the file states as one of two types.
pub(crate) fn flag(id: u32, value: bool) -> Vec<u8> {
    field(id, if value { TRUE } else { FALSE }, &[])
}

/// A sixty-four-bit integer field, the type the file uses for a date.
pub(crate) fn ticks(id: u32, value: i64) -> Vec<u8> {
    field(id, TICKS, &value.to_le_bytes())
}

/// A block body: the name dictionary followed by the root fields.
pub(crate) fn body(names: &[&str], roots: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&u32::try_from(names.len()).expect("few names").to_le_bytes());
    for name in names {
        out.extend_from_slice(&u32::try_from(name.len()).expect("a short name").to_le_bytes());
        out.extend_from_slice(name.as_bytes());
    }
    for root in roots {
        out.extend_from_slice(root);
    }
    out
}

/// An uncompressed block around a body.
pub(crate) fn raw(body: &[u8]) -> Vec<u8> {
    let mut out = BLOCK.to_vec();
    out.push(0);
    out.extend_from_slice(body);
    out
}

/// A zlib block around a body.
pub(crate) fn zlib(body: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(body).expect("a small body");
    let stream = encoder.finish().expect("a zlib stream");
    let mut out = BLOCK.to_vec();
    out.push(1);
    out.extend_from_slice(&stream);
    out
}

/// A file of the magic and the blocks it is given.
pub(crate) fn file(blocks: &[Vec<u8>]) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    for block in blocks {
        out.extend_from_slice(block);
    }
    out
}

/// One record of a contour blob, for a test that writes a panel's ring by hand.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ContourRecord {
    /// A line: its start and its end.
    Line([f64; 2], [f64; 2]),
    /// An arc: its centre, its start, its end and whether it turns counter-clockwise.
    Arc([f64; 2], [f64; 2], [f64; 2], bool),
    /// A circle: its centre and its radius.
    Circle([f64; 2], f64),
}

/// A contour blob of `records`, with an optional per-segment tail.
pub(crate) fn contour(records: &[ContourRecord], tail: bool) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&u32::try_from(records.len()).expect("few records").to_le_bytes());
    for record in records {
        match record {
            ContourRecord::Line(start, end) => {
                out.push(0x10);
                for value in [start[0], start[1], end[0], end[1]] {
                    out.extend_from_slice(&value.to_le_bytes());
                }
            }
            ContourRecord::Arc(center, start, end, counter_clockwise) => {
                out.push(0x12);
                for value in [center[0], center[1], start[0], start[1], end[0], end[1]] {
                    out.extend_from_slice(&value.to_le_bytes());
                }
                out.push(u8::from(*counter_clockwise));
            }
            ContourRecord::Circle(center, radius) => {
                out.push(0x11);
                for value in [center[0], center[1], *radius] {
                    out.extend_from_slice(&value.to_le_bytes());
                }
            }
        }
    }
    if tail {
        for _ in records {
            out.extend_from_slice(&u32::MAX.to_le_bytes());
        }
    }
    out
}

/// One part of a `TriData` blob: its material and the corners of one triangle.
pub(crate) struct MeshPart(pub(crate) &'static str, pub(crate) [[f64; 3]; 3]);

/// A `TriData` blob of `parts`, each part one triangle, its matrix the identity.
pub(crate) fn tridata(parts: &[MeshPart]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&u32::try_from(parts.len()).expect("few parts").to_le_bytes());
    for MeshPart(material, corners) in parts {
        let units: Vec<u16> = material.encode_utf16().collect();
        out.extend_from_slice(&u32::try_from(units.len()).expect("a short material").to_le_bytes());
        for unit in units {
            out.extend_from_slice(&unit.to_le_bytes());
        }
        for row in 0..4 {
            for column in 0..4 {
                let value = if row == column { 1.0f64 } else { 0.0 };
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
        out.push(0);
        out.extend_from_slice(&1u32.to_le_bytes());
        // Twenty-seven floats — positions, vertex normals, a face normal and three UV pairs — and the
        // `u32` of edge flags that follows them. The flags are a mask and not a number, so the fixture
        // writes a mask: a reader that took them for a float would read a subnormal.
        let mut triangle = [0.0f32; 27];
        for (corner, point) in corners.iter().enumerate() {
            for (axis, value) in point.iter().enumerate() {
                if let Some(slot) = triangle.get_mut(corner.saturating_mul(3).saturating_add(axis)) {
                    *slot = *value as f32;
                }
            }
        }
        for value in triangle {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&3u32.to_le_bytes());
    }
    out
}
