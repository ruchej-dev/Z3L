//! The element list: what the parts are called and how big they are.
//!
//! Section six opens with named chunks, and three of them are parallel arrays over one list of the
//! product's elements: `ElemName` holds the names, and `XUnit`, `YUnit` and `ZUnit` hold the size of
//! the same element on each axis. Entry `i` of the names belongs to entry `i` of the sizes — which is
//! what makes the list useful at all, because a scene node carries no name of its own.
//!
//! The names are CP1251, so they are decoded here and nowhere else: a name that cannot be decoded is
//! kept as the bytes it was, because a part the shop called something is worth more than a blank.

use crate::k3::container::{self, Value};

/// One element of the list: its name and the size the file gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    /// The element's name, decoded from CP1251.
    pub name: String,
    /// The size the file states for it, in millimetres, when it states one.
    pub size: Option<[f64; 3]>,
}

/// Reads the element list out of section six.
///
/// A chunk that is missing, or a list whose sizes are shorter than its names, yields the names with
/// the sizes it could pair; the list is a semantic layer and never the geometry, so a fault in it is
/// a short list and not a refusal.
pub(crate) fn read(scene: &[u8]) -> Vec<Element> {
    let chunks = container::chunks(scene);
    let names = chunk_values(scene, &chunks, "ElemName");
    if names.is_empty() {
        return Vec::new();
    }
    let x = reals(scene, &chunks, "XUnit");
    let y = reals(scene, &chunks, "YUnit");
    let z = reals(scene, &chunks, "ZUnit");
    names
        .iter()
        .enumerate()
        .map(|(index, name)| Element {
            name: match name {
                Value::Text(bytes) => decode_cp1251(bytes),
                _ => String::new(),
            },
            size: size_at(&x, index).zip(size_at(&y, index)).zip(size_at(&z, index)).map(|((x, y), z)| [x, y, z]),
        })
        .collect()
}

/// The values of one named chunk.
fn chunk_values<'a>(scene: &'a [u8], chunks: &[container::Chunk<'a>], name: &str) -> Vec<Value<'a>> {
    let Some(index) = chunks.iter().position(|chunk| chunk.name == name) else {
        return Vec::new();
    };
    container::payload(scene, chunks, index).map(container::values).unwrap_or_default()
}

/// One size array, as the real numbers it holds.
///
/// A size chunk opens with a `type 2` service record and then holds one `f64` per element, which is
/// why the list is filtered rather than indexed: the service record is not a size, and counting it
/// would shift every element's pair by one.
fn reals(scene: &[u8], chunks: &[container::Chunk<'_>], name: &str) -> Vec<f64> {
    chunk_values(scene, chunks, name)
        .into_iter()
        .filter_map(|value| match value {
            Value::Real(real) if real.is_finite() => Some(real),
            _ => None,
        })
        .collect()
}

/// The real number at `index`, when the array has one there.
fn size_at(values: &[f64], index: usize) -> Option<f64> {
    values.get(index).copied()
}

/// Decodes a CP1251 string, keeping a byte's own character where the table has no letter.
pub fn decode_cp1251(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len());
    for byte in bytes {
        let character = match *byte {
            0x00..=0x7f => char::from(*byte),
            0x80..=0xbf => char::from_u32(u32::from(HIGH[*byte as usize - 0x80])).unwrap_or('\u{fffd}'),
            0xc0..=0xff => char::from_u32(0x0410 + u32::from(*byte) - 0xc0).unwrap_or('\u{fffd}'),
        };
        text.push(character);
    }
    text
}

/// The upper half of the CP1251 table, from `0x80` to `0xbf`, as Unicode code points.
///
/// A byte the standard leaves undefined maps to `0xFFFD` and reads as a replacement character rather
/// than as a wrong letter.
const HIGH: [u16; 64] = [
    0x0402, 0x0403, 0x201a, 0x0453, 0x201e, 0x2026, 0x2020, 0x2021, 0x20ac, 0x2030, 0x0409, 0x2039, 0x040a, 0x040c,
    0x040b, 0x040f, 0x0452, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014, 0xfffd, 0x2122, 0x0459, 0x203a,
    0x045a, 0x045c, 0x045b, 0x045f, 0x00a0, 0x040e, 0x045e, 0x0408, 0x00a4, 0x0490, 0x00a6, 0x00a7, 0x0401, 0x00a9,
    0x0404, 0x00ab, 0x00ac, 0x00ad, 0x00ae, 0x0407, 0x00b0, 0x00b1, 0x0406, 0x0456, 0x0491, 0x00b5, 0x00b6, 0x00b7,
    0x0451, 0x2116, 0x0454, 0x00bb, 0x0458, 0x0405, 0x0455, 0x0457,
];

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn the_list_pairs_a_name_with_its_size() {
        let names = decode_cp1251(b"\xcf\xee\xeb\xea\xe0");
        assert_eq!(names, "Полка");
        assert_eq!(decode_cp1251(b"Shelf"), "Shelf");
        assert_eq!(decode_cp1251(b"\xa8"), "Ё");
        assert_eq!(decode_cp1251(b"\xb8"), "ё");
        assert_eq!(decode_cp1251(b"\x98"), "\u{fffd}");
    }
}
