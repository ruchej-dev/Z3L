//! The K3 container: the header, the eight-section table, and the named chunks of section six.
//!
//! A K3 project is a container of eight sections, and two of them matter to a conversion: section 2
//! opens with the product's world box, and section 6 holds the attribute chunks, the geometry pool
//! and the scene tree. Everything else is kept, not decoded (`docs/domain/k3-file.md`).
//!
//! Two things this reader refuses to assume are worth naming. A section is read only after its
//! offset and length are checked against the file, because the table is a pair of numbers a hostile
//! file can point anywhere. And a section's chunks have **no declared length**: a chunk's payload
//! runs until the next chunk's name looks like a name, which is a heuristic, so the geometry pool is
//! found by its own framing and a chunk name is never treated as a boundary.

use std::ops::Range;

use crate::error::ImportError;
use crate::k3::{bytes, malformed};

/// The seven bytes every K3 project opens with: `0xCA` and the word `3Scene`.
const MAGIC: &[u8] = b"\xca3Scene";

/// The most sections the table declares.
const SECTIONS: usize = 8;

/// The tag whose value is the section table, and the length that value has.
const TABLE_TAG: u8 = 4;
const TABLE_LENGTH: u8 = 80;

/// Where the table keeps the section pairs.
const TABLE_SECTIONS: usize = 16;

/// The section that holds the world box, and the one that holds the geometry.
const WORLD_SECTION: usize = 2;
const SCENE_SECTION: usize = 6;

/// The most bytes a chunk name, or a chunk description, may take.
const MAX_NAME: usize = 60;
const MAX_DESCRIPTION: usize = 200;

/// The bytes a chunk payload spends before its records.
const CHUNK_HEADER: usize = 5;

/// A K3 project whose container has been read: where its sections are and what its box is.
#[derive(Clone, Debug)]
pub(crate) struct Container<'a> {
    data: &'a [u8],
    sections: [Option<Range<usize>>; SECTIONS],
    world_box: [f64; 6],
    title: String,
}

impl<'a> Container<'a> {
    /// Reads the header, the section table and section two's box.
    ///
    /// The tag that ends the header is one byte and carries no length: reading a length after it
    /// moves every following offset by one, which is how a whole file once decoded to noise.
    pub(crate) fn read(data: &'a [u8]) -> Result<Self, ImportError> {
        let Some(magic) = data.get(..MAGIC.len()) else {
            return Err(malformed(0, "the file ends inside its first seven bytes"));
        };
        if magic != MAGIC {
            return Err(malformed(0, "the file does not begin with 3Scene"));
        }
        let title_length =
            bytes::u8_at(data, 9).ok_or_else(|| malformed(9, "the file ends before its title length"))?;
        // The title is the only place the program writes its own version, and a file from another
        // version is the one refusal a person cannot work out from a byte offset.
        let title = container_title(data, title_length);
        let mut at = 10usize
            .checked_add(usize::from(title_length))
            .ok_or_else(|| malformed(10, "the title length overflows the file"))?;
        let table = header_table(data, &mut at)?;
        let table_end = table.end;
        let sections = section_table(data, table)?;
        let world = sections[WORLD_SECTION].clone().ok_or_else(|| malformed(table_end, "section 2 is missing"))?;
        let world_box = read_world_box(data, world.start)?;
        Ok(Self { data, sections, world_box, title })
    }

    /// The product's world box, `[xmin, ymin, zmin, xmax, ymax, zmax]` in millimetres.
    pub(crate) const fn world_box(&self) -> [f64; 6] {
        self.world_box
    }

    /// The title the file opens with — the sentence the program wrote, its version included.
    pub(crate) fn title(&self) -> &str {
        &self.title
    }

    /// The bytes a section holds, when the table names one.
    pub(crate) fn section(&self, index: usize) -> Option<&'a [u8]> {
        let range = self.sections.get(index)?.clone()?;
        self.data.get(range)
    }

    /// The bytes of section six, which hold the chunks, the pool and the tree.
    pub(crate) fn scene(&self) -> Result<&'a [u8], ImportError> {
        self.section(SCENE_SECTION).ok_or_else(|| malformed(0, "section 6 is missing"))
    }
}

/// The title bytes, decoded from CP1251 up to their terminator.
fn container_title(data: &[u8], length: u8) -> String {
    let start = 10usize;
    let end = start.saturating_add(usize::from(length)).min(data.len());
    let raw = data.get(start..end).unwrap_or_default();
    let text = raw.split(|byte| *byte == 0).next().unwrap_or_default();
    crate::k3::element::decode_cp1251(text)
}

/// Walks the header's TLV records and answers the section table's value.
fn header_table(data: &[u8], at: &mut usize) -> Result<Range<usize>, ImportError> {
    loop {
        let tag = bytes::u8_at(data, *at).ok_or_else(|| malformed(*at, "the file ends inside its header"))?;
        if tag == 0 {
            // A terminator is one byte, and the sections follow it.
            *at = at.saturating_add(1);
            return Err(malformed(*at, "the header carries no section table"));
        }
        let length = usize::from(
            bytes::u8_at(data, at.saturating_add(1)).ok_or_else(|| malformed(*at, "the file ends in a tag"))?,
        );
        let start = at.checked_add(2).ok_or_else(|| malformed(*at, "the header offset overflows the file"))?;
        let value = bytes::run(data, start, 1, length)
            .map(|_| start..start.saturating_add(length))
            .ok_or_else(|| malformed(start, "a header record runs past the end of the file"))?;
        if tag == TABLE_TAG && length == usize::from(TABLE_LENGTH) {
            return Ok(value);
        }
        *at = value.end;
    }
}

/// The eight sections of the table, each checked against the file it points into.
fn section_table(data: &[u8], table: Range<usize>) -> Result<[Option<Range<usize>>; SECTIONS], ImportError> {
    let mut sections = [const { None }; SECTIONS];
    for (index, slot) in sections.iter_mut().enumerate() {
        let at = table
            .start
            .checked_add(TABLE_SECTIONS)
            .and_then(|base| base.checked_add(index.saturating_mul(8)))
            .ok_or_else(|| malformed(table.start, "the section table runs past the file"))?;
        let offset = bytes::u32_at(data, at).ok_or_else(|| malformed(at, "a section offset is missing"))?;
        let length =
            bytes::u32_at(data, at.saturating_add(4)).ok_or_else(|| malformed(at, "a section length is missing"))?;
        let (Ok(offset), Ok(length)) = (usize::try_from(offset), usize::try_from(length)) else {
            return Err(malformed(at, "a section offset does not fit this machine"));
        };
        if length == 0 {
            continue;
        }
        let end = offset.checked_add(length).ok_or_else(|| malformed(at, "a section length overflows the file"))?;
        if end > data.len() {
            return Err(malformed(
                at,
                format!("section {index} claims bytes {offset}..{end} of a {}-byte file", data.len()),
            ));
        }
        *slot = Some(offset..end);
    }
    Ok(sections)
}

/// The six doubles section two opens with.
fn read_world_box(data: &[u8], at: usize) -> Result<[f64; 6], ImportError> {
    let mut box_ = [0.0f64; 6];
    for (index, slot) in box_.iter_mut().enumerate() {
        let offset = at.saturating_add(index.saturating_mul(8));
        let value =
            bytes::f64_at(data, offset).ok_or_else(|| malformed(offset, "section 2 ends inside its world box"))?;
        if !value.is_finite() {
            return Err(malformed(offset, "the world box holds a number that is not finite"));
        }
        *slot = value;
    }
    Ok(box_)
}

/// One named chunk of section six.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Chunk<'a> {
    /// The byte the chunk's name starts at, relative to the section.
    pub(crate) start: usize,
    /// The byte the chunk's records start at, relative to the section.
    pub(crate) payload: usize,
    /// The chunk's name, ASCII, without its terminator.
    pub(crate) name: &'a str,
}

/// Every chunk section six opens with, in storage order.
///
/// The scan asks of a candidate what the grammar asks of a name: printable ASCII that ends in a
/// terminator, then a description that is text. A chunk that fails is not a chunk and the scan moves
/// one byte on. Nothing here decides where a chunk *ends*: a payload's length is not written down,
/// so the geometry is located by its own framing and these names only say where to start looking.
pub(crate) fn chunks(section: &[u8]) -> Vec<Chunk<'_>> {
    let mut found = Vec::new();
    for at in 0..section.len() {
        let Some((name_length, name)) = name_at(section, at) else { continue };
        let description = at.saturating_add(1).saturating_add(name_length);
        let Some(description_length) = description_at(section, description) else { continue };
        let payload = description.saturating_add(1).saturating_add(description_length);
        if payload <= section.len() {
            found.push(Chunk { start: at, payload, name });
        }
    }
    found
}

/// The length and the text of a chunk name at `at`, when the bytes there are a name.
fn name_at(section: &[u8], at: usize) -> Option<(usize, &str)> {
    let length = usize::from(bytes::u8_at(section, at)?);
    if !(3..=MAX_NAME).contains(&length) {
        return None;
    }
    let end = at.checked_add(1)?.checked_add(length)?;
    let (terminator, text) = section.get(at.saturating_add(1)..end)?.split_last()?;
    if *terminator != 0 || !text.iter().all(|byte| byte.is_ascii_graphic()) {
        return None;
    }
    Some((length, std::str::from_utf8(text).ok()?))
}

/// The length of the description at `at`, when the bytes there are one.
fn description_at(section: &[u8], at: usize) -> Option<usize> {
    let length = usize::from(bytes::u8_at(section, at)?);
    if !(1..=MAX_DESCRIPTION).contains(&length) {
        return None;
    }
    let end = at.checked_add(1)?.checked_add(length)?;
    let (terminator, text) = section.get(at.saturating_add(1)..end)?.split_last()?;
    if *terminator != 0 {
        return None;
    }
    // The text is CP1251, so it is judged by what it cannot be: bytes that are neither ASCII nor in
    // the Cyrillic range are not this program's text.
    let readable = text.iter().filter(|byte| is_cp1251_text(**byte)).count();
    if readable.saturating_mul(100) < text.len().saturating_mul(85) {
        return None;
    }
    Some(length)
}

/// Whether one byte of a CP1251 string is text: ASCII, a Cyrillic letter, the two marks or a space.
const fn is_cp1251_text(byte: u8) -> bool {
    matches!(byte, 0x20..=0x7e | 0xa8 | 0xb8 | 0xc0..=0xff)
}

/// One value of a chunk's record list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Value<'a> {
    /// A `type 1` record of eight bytes: a real number.
    Real(f64),
    /// A `type 1` record of another length: text, up to its terminator.
    Text(&'a [u8]),
    /// A `type 2` record of eight bytes: a service integer, kept rather than read.
    Integer(i64),
    /// A record of a shape this build does not read, kept whole.
    Raw(&'a [u8]),
}

/// The bytes one chunk's payload holds.
///
/// A payload has no declared length, so what bounds it is the next chunk's name — the same guess the
/// original research made, and the reason the geometry is located by its own framing instead. A
/// chunk followed by nothing runs to the end of the section.
pub(crate) fn payload<'a>(section: &'a [u8], chunks: &[Chunk<'a>], index: usize) -> Option<&'a [u8]> {
    let chunk = chunks.get(index)?;
    let end = chunks.get(index.saturating_add(1)).map_or(section.len(), |next| next.start);
    section.get(chunk.payload..end)
}

/// The records of a chunk payload, in storage order.
///
/// A payload spends five bytes on a header whose meaning is not decoded, then repeats
/// `u8 type, u32 length, length bytes`. A record that would leave the payload stops the list: a
/// truncated tail is the end of what the chunk says, not a reason to refuse the whole file.
pub(crate) fn values(payload: &[u8]) -> Vec<Value<'_>> {
    records(payload).into_iter().map(|(kind, record)| decode(kind, record)).collect()
}

/// The records of a chunk payload, whole: their type byte and every byte the length declares.
///
/// [`values`] reads a record as one value and a text record stops at its first terminator, which is
/// right for a name and wrong for a record whose fields are terminated strings — a recipe states its
/// code and then its parameters, and each is a field of the same record.
pub(crate) fn records(payload: &[u8]) -> Vec<(u8, &[u8])> {
    let mut records = Vec::new();
    let mut at = CHUNK_HEADER;
    while let (Some(kind), Some(length)) = (bytes::u8_at(payload, at), bytes::u32_at(payload, at.saturating_add(1))) {
        let Ok(length) = usize::try_from(length) else { break };
        let Some(start) = at.checked_add(CHUNK_HEADER) else { break };
        let Some(record) = bytes::run(payload, start, 1, length) else { break };
        records.push((kind, record));
        let Some(next) = start.checked_add(length) else { break };
        at = next;
    }
    records
}

/// One record, read as its type says.
fn decode(kind: u8, record: &[u8]) -> Value<'_> {
    match (kind, record.len()) {
        (1, 8) => bytes::f64_at(record, 0).map_or(Value::Raw(record), Value::Real),
        (1, _) => Value::Text(trim_nul(record)),
        (2, 8) => match (bytes::u32_at(record, 0), bytes::u32_at(record, 4)) {
            (Some(low), Some(high)) => Value::Integer(i64::from(low) | (i64::from(high) << 32)),
            _ => Value::Raw(record),
        },
        _ => Value::Raw(record),
    }
}

/// A string field without its terminator or anything after it.
fn trim_nul(bytes: &[u8]) -> &[u8] {
    match bytes.iter().position(|byte| *byte == 0) {
        Some(end) => &bytes[..end],
        None => bytes,
    }
}
