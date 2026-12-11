//! The text a K3 file writes, and the two ways it spells it.
//!
//! A 7.x project writes its text in CP1251 with one byte per character; an 8.x project writes the
//! same strings in UTF-16LE, two bytes per character, in the chunk headers and in the text records
//! alike (`plan/notes/K26.md`). A chunk header's length counts **characters**, so the same number
//! means eleven bytes in one build and twenty-two in the other, and the pool or the tree behind the
//! chunk stands at a different offset because of that. The title the file opens with is CP1251 in
//! every build measured, the 8.x ones included, and the container reads it as such.
//!
//! Nothing here is keyed to a version number: a run says its own encoding by its own bytes. The
//! first character of a K3 name or description is a letter, a digit or `$`, so a first code unit of
//! `0x0500` or more means the bytes are not UTF-16 at all (`П` as two CP1251 bytes reads as one unit
//! above that line), and a UTF-16 run is one whose units all decode and whose terminator is `00 00`.
//! Text is decoded here and nowhere else, so a CP1251 byte the standard leaves undefined is one
//! replacement character rather than a wrong letter.

use std::borrow::Cow;

/// How one run of a K3 file writes its characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Encoding {
    /// One byte per character, the encoding of every 7.x build.
    Cp1251,
    /// Two bytes per character, little-endian, the encoding of the 8.x builds measured.
    Utf16,
}

/// The largest code unit K3 text opens with: ASCII and Cyrillic are what its strings begin with.
///
/// A name starts with a letter or `$` and a description with a letter, so a unit at or above this
/// line is the signature of CP1251 bytes read two at a time rather than of text.
const FIRST_UNIT: u16 = 0x0500;

/// One text field as a chunk header states it: its characters, where it ends and how it is written.
pub(crate) struct Field<'a> {
    /// The characters, without their terminator. A UTF-16 field still carries them two bytes each.
    text: &'a [u8],
    /// The byte after the field, relative to the section it was read from.
    pub(crate) end: usize,
    /// How the text is written.
    encoding: Encoding,
}

impl<'a> Field<'a> {
    /// The field's text, decoded, with its terminator already off.
    ///
    /// A CP1251 field whose bytes are already UTF-8 — a name, which is ASCII — borrows them, so the
    /// scan that finds a chunk name allocates only where the build writes two bytes per character.
    pub(crate) fn text(&self) -> Cow<'a, str> {
        match self.encoding {
            Encoding::Cp1251 => match std::str::from_utf8(self.text) {
                Ok(text) => Cow::Borrowed(text),
                Err(_) => Cow::Owned(decode_cp1251(self.text)),
            },
            Encoding::Utf16 => Cow::Owned(decode_utf16(self.text)),
        }
    }

    /// The field's characters as the file wrote them, so a caller can judge the bytes themselves.
    pub(crate) fn raw(&self) -> &'a [u8] {
        self.text
    }

    /// How the text is written, which only the tests read: the reader matches the field's own.
    #[cfg(test)]
    pub(crate) const fn encoding(&self) -> Encoding {
        self.encoding
    }
}

/// Reads a text field the file states as `characters` characters ending in a terminator.
///
/// A run whose UTF-16 reading holds is UTF-16; otherwise the same `characters` bytes are read as
/// CP1251, where one character is one byte. A run that fits neither is `None`: the caller is
/// scanning for a chunk name, and a field that does not read is not one.
pub(crate) fn field(section: &[u8], at: usize, characters: usize) -> Option<Field<'_>> {
    let doubled = at.checked_add(characters.checked_mul(2)?)?;
    if let Some(bytes) = section.get(at..doubled)
        && is_utf16(bytes)
    {
        let text = bytes.get(..bytes.len().checked_sub(2)?)?;
        return Some(Field { text, end: doubled, encoding: Encoding::Utf16 });
    }
    let end = at.checked_add(characters)?;
    let bytes = section.get(at..end)?;
    let (terminator, text) = bytes.split_last()?;
    if *terminator != 0 {
        return None;
    }
    Some(Field { text, end, encoding: Encoding::Cp1251 })
}

/// Decodes one text run whose length the file states in bytes, not in characters.
///
/// A text record states a byte length and may hold several `\0`-separated fields, so the run is
/// decoded whole and its separators survive: the encoding is the one [`field`] reads.
pub(crate) fn decode(bytes: &[u8]) -> String {
    if is_utf16(bytes) { decode_utf16(bytes) } else { decode_cp1251(bytes) }
}

/// The first `\0`-separated field of a text record, decoded.
///
/// A name, a code and a size are stated one per record and the record's own terminator closes them,
/// so the field is what a reader wants of such a record; a recipe, which holds several fields, reads
/// them from [`decode`] instead.
pub(crate) fn first(bytes: &[u8]) -> String {
    match utf16_text(bytes) {
        Some(text) => {
            let end = units(text).position(|unit| unit == 0).map_or(text.len(), |index| index.saturating_mul(2));
            decode_utf16(text.get(..end).unwrap_or(text))
        }
        None => {
            let end = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
            decode_cp1251(bytes.get(..end).unwrap_or(bytes))
        }
    }
}

/// Whether a description's field is prose, as opposed to bytes that merely fit its length.
///
/// The CP1251 share is lenient because a description may name a trademark sign the table holds; a
/// UTF-16 description is judged by its characters, which must be text and not control bytes.
pub(crate) fn is_description(field: &Field<'_>) -> bool {
    match field.encoding {
        Encoding::Utf16 => field.raw().is_empty() || field.text().chars().all(|character| !character.is_control()),
        Encoding::Cp1251 => {
            field.raw().iter().filter(|byte| is_cp1251_text(**byte)).count().saturating_mul(100)
                >= field.raw().len().saturating_mul(85)
        }
    }
}

/// Whether a field is a chunk name: graphic ASCII and nothing else, in either encoding.
pub(crate) fn is_name(field: &Field<'_>) -> bool {
    match field.encoding {
        Encoding::Cp1251 => !field.raw().is_empty() && field.raw().iter().all(u8::is_ascii_graphic),
        Encoding::Utf16 => !field.raw().is_empty() && units(field.raw()).all(|unit| (0x21..=0x7e).contains(&unit)),
    }
}

/// Whether one byte of a CP1251 string is text: ASCII, a Cyrillic letter, the two marks or a space.
pub(crate) const fn is_cp1251_text(byte: u8) -> bool {
    matches!(byte, 0x20..=0x7e | 0xa8 | 0xb8 | 0xc0..=0xff)
}

/// The UTF-16 characters of a whole run, when the run is one.
fn utf16_text(bytes: &[u8]) -> Option<&[u8]> {
    if !is_utf16(bytes) {
        return None;
    }
    bytes.get(..bytes.len().checked_sub(2)?)
}

/// Whether `bytes` is UTF-16LE text: a terminator pair, units that all decode, and a first unit in
/// the range K3's own alphabet covers.
fn is_utf16(bytes: &[u8]) -> bool {
    let Some(first) = bytes.first_chunk::<2>() else {
        return false;
    };
    if !bytes.len().is_multiple_of(2) || !bytes.ends_with(&[0, 0]) || u16::from_le_bytes(*first) >= FIRST_UNIT {
        return false;
    }
    char::decode_utf16(units(bytes)).all(|unit| unit.is_ok())
}

/// The code units of a little-endian UTF-16 run, two bytes each.
fn units(bytes: &[u8]) -> impl Iterator<Item = u16> + '_ {
    bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair))
}

/// Decodes little-endian UTF-16, one replacement character for a unit that is not text.
fn decode_utf16(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() / 2);
    for unit in char::decode_utf16(units(bytes)) {
        text.push(unit.unwrap_or('\u{fffd}'));
    }
    text
}

/// Decodes a CP1251 string, keeping a byte's own character where the table has no letter.
pub(crate) fn decode_cp1251(bytes: &[u8]) -> String {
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

    /// The 7.6 cabinet: its first chunk is `$ProtoInfo`, one CP1251 byte per character.
    const CABINET: &[u8] = include_bytes!("../../tests/fixtures/k3/214.k3");
    /// An 8.0 wardrobe: its first chunk is `$Material`, two bytes per character.
    const PROJECT: &[u8] = include_bytes!("../../tests/fixtures/k3/80_7.k3");

    fn section(file: &[u8]) -> &[u8] {
        let container = crate::k3::container::Container::read(file).expect("a container");
        container.scene().expect("section six")
    }

    #[test]
    fn one_name_reads_in_both_encodings_and_ends_where_its_characters_do() {
        let cabinet = section(CABINET);
        let field = self::field(cabinet, 1, 11).expect("a CP1251 name");
        assert_eq!(field.encoding(), Encoding::Cp1251);
        assert_eq!(field.text(), "$ProtoInfo");
        assert_eq!(field.end, 12, "eleven characters are eleven bytes");

        let project = section(PROJECT);
        let field = self::field(project, 1, 10).expect("a UTF-16 name");
        assert_eq!(field.encoding(), Encoding::Utf16);
        assert_eq!(field.text(), "$Material");
        assert_eq!(field.end, 21, "ten characters are twenty bytes");
    }

    #[test]
    fn a_text_record_is_decoded_whole_so_its_fields_survive() {
        // An 8.0 recipe states its code and then `key=value` fields, each `\0`-terminated, in UTF-16.
        let mut text = Vec::new();
        for unit in "\u{1}010100\0W=297\0".encode_utf16() {
            text.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(decode(&text), "\u{1}010100\u{0}W=297\u{0}");
        assert_eq!(first(&text), "\u{1}010100");
    }

    #[test]
    fn a_cp1251_run_is_not_mistaken_for_utf16() {
        // `Полка` in CP1251: read two bytes at a time its units are far above K3's own alphabet.
        let field = self::field(b"\xcf\xee\xeb\xea\xe0\0", 0, 6).expect("a CP1251 word");
        assert_eq!(field.encoding(), Encoding::Cp1251);
        assert_eq!(field.text(), "Полка");
    }

    #[test]
    fn a_field_that_fits_neither_encoding_is_not_a_field() {
        assert!(self::field(b"\x01\x02", 0, 5).is_none(), "the run ends inside itself");
        assert!(self::field(b"name_x", 0, 6).is_none(), "no terminator");
    }

    #[test]
    fn a_cp1251_byte_outside_the_table_is_one_replacement_character() {
        assert_eq!(decode_cp1251(b"\xcf\xee\xeb\xea\xe0"), "Полка");
        assert_eq!(decode_cp1251(b"Shelf"), "Shelf");
        assert_eq!(decode_cp1251(b"\xa8"), "Ё");
        assert_eq!(decode_cp1251(b"\x98"), "\u{fffd}");
    }
}
