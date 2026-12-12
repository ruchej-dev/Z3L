//! The typed tree a block holds: its name dictionary, its fields and the nine types of value.
//!
//! A block is a name dictionary followed by a run of fields that ends where the block does. A field
//! names itself by the dictionary entry its id points at, states a child count and a type, and
//! carries a payload only some types have. Nothing here is keyed to a schema: the names come from
//! the file, and a field the reader has no type for is refused rather than skipped, because a
//! skipped field moves every field after it (`docs/domain/basis-file.md`).

use crate::basis::malformed;
use crate::basis::reader::Reader;
use crate::error::ImportError;

/// The field type whose payload is its children.
pub(crate) const OBJECT: u8 = 0x00;
/// The field types that carry no payload at all: false, true and the empty value.
pub(crate) const FALSE: u8 = 0x01;
pub(crate) const TRUE: u8 = 0x02;
pub(crate) const EMPTY: u8 = 0x08;
/// The field types with a fixed payload: a byte, two integers and a double.
pub(crate) const BYTE: u8 = 0x03;
pub(crate) const INT: u8 = 0x04;
pub(crate) const REAL: u8 = 0x05;
/// The two variable-length types: characters and bytes.
pub(crate) const TEXT: u8 = 0x06;
pub(crate) const BLOB: u8 = 0x07;
/// The field type whose payload looks like a .NET date in ticks.
pub(crate) const TICKS: u8 = 0x09;

/// The bytes the smallest field takes: an id, a child count and a type.
const MIN_FIELD: usize = 9;

/// The most names one block's dictionary may state.
///
/// The largest dictionary in the owner's samples holds 291 names, and the field ids are indexes into
/// it, so a dictionary past this one is a broken file and not a large one.
pub(crate) const MAX_NAMES: usize = 4096;

/// How deep a field may nest.
///
/// A document nests an object, its block, its children and their geometry a handful of levels; the
/// limit only exists so a hostile file cannot exhaust the stack through a tree that is legal at every
/// level (§4.4).
pub(crate) const MAX_DEPTH: usize = 128;

/// The most fields one block may hold.
///
/// The largest of the owner's scenes holds 23 250 fields; a product an order larger still fits, and a
/// block that states more is refused before the tree costs more memory than the document can be worth.
pub(crate) const MAX_FIELDS: usize = 1 << 20;

/// One field of a document: its name, its value and, for an object, its children.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    name: String,
    at: usize,
    value: Value,
    kids: Vec<Node>,
}

/// What a field holds, as the type byte of the field says.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// A field whose payload is its children and which holds no value of its own (type `0x00`).
    Object,
    /// A flag, written as the types `0x01` (false) and `0x02` (true).
    Flag(bool),
    /// An unsigned byte (type `0x03`).
    Byte(u8),
    /// A signed thirty-two-bit integer (type `0x04`).
    Int(i32),
    /// A double (type `0x05`).
    Real(f64),
    /// Text, little-endian UTF-16 in the file (type `0x06`).
    Text(String),
    /// Bytes the reader keeps and does not decode (type `0x07`).
    Blob(Vec<u8>),
    /// The empty value (type `0x08`).
    Empty,
    /// A signed sixty-four-bit integer — a .NET date in ticks, by its values (type `0x09`).
    Ticks(i64),
}

impl Node {
    /// The field's name, as the block's dictionary spells it.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The byte the field's header starts at in the bytes the reader was given.
    ///
    /// For an uncompressed block that is an offset into the file, which a person can open; for a
    /// compressed one it is an offset into the decompressed body, which is the most a reader can
    /// say about a byte that is not in the file as written.
    pub const fn at(&self) -> usize {
        self.at
    }

    /// What the field holds.
    pub const fn value(&self) -> &Value {
        &self.value
    }

    /// The children of an object, in the order the file writes them.
    pub fn kids(&self) -> &[Node] {
        &self.kids
    }

    /// The first child of this name.
    pub fn child(&self, name: &str) -> Option<&Node> {
        self.kids.iter().find(|kid| kid.name == name)
    }

    /// Every child of this name, in order — a document repeats a field for a list.
    pub fn children<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.kids.iter().filter(move |kid| kid.name == name)
    }

    /// The child `name` as an integer.
    ///
    /// The program writes a whole number in the narrowest of its two integer types that holds it, so
    /// the same field is a byte in one file and a thirty-two-bit number in the next: 1 is 1 either
    /// way, and a reader that insisted on one width would refuse a document for its spelling.
    pub fn int(&self, name: &str) -> Option<i32> {
        match self.child(name)?.value {
            Value::Int(value) => Some(value),
            Value::Byte(value) => Some(i32::from(value)),
            _ => None,
        }
    }

    /// The child `name` as a number, whether the file wrote it as an integer of either width or a
    /// double.
    pub fn number(&self, name: &str) -> Option<f64> {
        match self.child(name)?.value {
            Value::Real(value) => Some(value),
            Value::Int(value) => Some(f64::from(value)),
            Value::Byte(value) => Some(f64::from(value)),
            _ => None,
        }
    }

    /// The child `name` as text.
    pub fn text(&self, name: &str) -> Option<&str> {
        match &self.child(name)?.value {
            Value::Text(value) => Some(value),
            _ => None,
        }
    }

    /// The child `name` as the bytes the file wrote.
    pub fn blob(&self, name: &str) -> Option<&[u8]> {
        match &self.child(name)?.value {
            Value::Blob(value) => Some(value),
            _ => None,
        }
    }

    /// The child `name` as a flag.
    pub fn flag(&self, name: &str) -> Option<bool> {
        match self.child(name)?.value {
            Value::Flag(value) => Some(value),
            _ => None,
        }
    }

    /// An object with children, as the reader builds one it has not read from the file.
    pub(crate) fn object(name: String, at: usize, kids: Vec<Node>) -> Self {
        Self { name, at, value: Value::Object, kids }
    }

    /// The children, taken out, so a caller can hand them on without the field around them.
    pub(crate) fn into_kids(self) -> Vec<Node> {
        self.kids
    }

    /// A field holding a value and no children.
    fn leaf(name: String, at: usize, value: Value) -> Self {
        Self { name, at, value, kids: Vec::new() }
    }
}

/// Reads one block's dictionary and its run of root fields.
///
/// `start` is where the dictionary begins inside `data`: the file itself for an uncompressed block,
/// or the decompressed bytes of a compressed one. When `stop` is given, a root field that would begin
/// with those bytes ends the tree — that is how an uncompressed block ends where the next block's
/// marker stands, since a raw body states no length of its own. The answer is the roots and the byte
/// the tree ended at, so the container knows where the next block begins.
pub(crate) fn read(
    data: &[u8],
    start: usize,
    block: usize,
    stop: Option<&[u8]>,
) -> Result<(Vec<Node>, usize), ImportError> {
    let mut reader = Reader::new(data, block, start);
    let count = reader.u32("the name dictionary")?;
    let count = usize::try_from(count).unwrap_or(usize::MAX);
    if count > MAX_NAMES {
        return Err(malformed(
            block,
            start,
            format!("the name dictionary claims {count} names, and this reader frames {MAX_NAMES}"),
        ));
    }
    let mut names = Vec::with_capacity(count);
    for _ in 0..count {
        let length = reader.u32("a name's length")?;
        names.push(reader.name(length)?);
    }
    let mut roots = Vec::new();
    let mut budget = MAX_FIELDS;
    loop {
        if reader.remaining() == 0 {
            break;
        }
        if stop.is_some_and(|marker| data.get(reader.at()..).is_some_and(|rest| rest.starts_with(marker))) {
            break;
        }
        roots.push(field(&mut reader, &names, 0, &mut budget)?);
    }
    Ok((roots, reader.at()))
}

/// One field and its children, at the cursor.
///
/// `budget` is what is left of [`MAX_FIELDS`] for the whole document: it is spent by every field, so
/// a file cannot turn a body of a few bytes into a tree of a million nodes by nesting empty ones.
fn field(reader: &mut Reader<'_>, names: &[String], depth: usize, budget: &mut usize) -> Result<Node, ImportError> {
    let at = reader.at();
    if *budget == 0 {
        return Err(malformed(reader.block(), at, format!("the document holds more than {MAX_FIELDS} fields")));
    }
    *budget = budget.saturating_sub(1);
    let id = reader.u32("a field's name id")?;
    let count = reader.u32("a field's child count")?;
    let kind = reader.u8("a field's type")?;
    // A field names itself by its id, and two kinds of id are not names. `−1` (`0xFFFFFFFF`) marks an
    // array element — measured 3 003 of them, under `Elements`, `Objects`, `Materials`, `Operations`,
    // `Opers`, `ClipPlanes` and `IgnoredErrors` — and an id outside the dictionary is what the
    // program writes under `Undo`, where old objects stand under names the live dictionary has
    // dropped (measured: 421 such fields in one scene, every one of them inside the undo history).
    // Neither is guessed: the name says which entry the file pointed at.
    let name = names.get(usize::try_from(id).unwrap_or(usize::MAX)).cloned().unwrap_or_else(|| format!("#{id}"));
    let block = reader.block();

    let value = match kind {
        OBJECT => {
            if depth >= MAX_DEPTH {
                return Err(malformed(block, at, format!("`{name}` nests deeper than {MAX_DEPTH} levels")));
            }
            let children = usize::try_from(count).unwrap_or(usize::MAX);
            // Every child needs at least its header, so the block's own length bounds the count
            // before a byte is allocated for it — a file cannot ask for memory it does not carry.
            if children.checked_mul(MIN_FIELD).is_none_or(|needed| needed > reader.remaining()) {
                return Err(malformed(
                    block,
                    at,
                    format!("`{name}` claims {count} children and the block holds {} bytes", reader.remaining()),
                ));
            }
            let mut kids = Vec::with_capacity(children);
            for _ in 0..count {
                kids.push(field(reader, names, depth.saturating_add(1), budget)?);
            }
            return Ok(Node::object(name, at, kids));
        }
        FALSE | TRUE | EMPTY => {
            no_children(block, at, &name, count, kind)?;
            match kind {
                FALSE => Value::Flag(false),
                TRUE => Value::Flag(true),
                _ => Value::Empty,
            }
        }
        BYTE => {
            no_children(block, at, &name, count, kind)?;
            Value::Byte(reader.u8("a byte")?)
        }
        INT => {
            no_children(block, at, &name, count, kind)?;
            Value::Int(reader.i32("an integer")?)
        }
        REAL => {
            no_children(block, at, &name, count, kind)?;
            Value::Real(reader.f64("a double")?)
        }
        TEXT => {
            no_children(block, at, &name, count, kind)?;
            let chars = reader.u32("a text's length")?;
            Value::Text(reader.text(chars, "a text")?)
        }
        BLOB => {
            no_children(block, at, &name, count, kind)?;
            let bytes = reader.u32("a blob's length")?;
            let bytes = usize::try_from(bytes).unwrap_or(usize::MAX);
            Value::Blob(reader.take(bytes, "a blob")?.to_vec())
        }
        TICKS => {
            no_children(block, at, &name, count, kind)?;
            Value::Ticks(reader.i64("a date")?)
        }
        other => {
            return Err(malformed(
                block,
                at,
                format!("`{name}` uses the field type {other:#04x}, which this reader does not frame"),
            ));
        }
    };
    Ok(Node::leaf(name, at, value))
}

/// Refuses a count on a field whose type holds a value and no children.
///
/// Every sample states a zero there, and a field that states anything else is a layout this reader
/// cannot follow: ignoring the number would read the next field at the wrong place.
fn no_children(block: usize, at: usize, name: &str, count: u32, kind: u8) -> Result<(), ImportError> {
    if count == 0 {
        return Ok(());
    }
    Err(malformed(
        block,
        at,
        format!("`{name}` states {count} children for the field type {kind:#04x}, which holds no children"),
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::basis::container::BLOCK;
    use crate::basis::fixtures::{blob, body, byte, field, int, object, real, text, ticks};

    #[test]
    fn the_names_come_from_the_file_so_the_same_field_reads_in_any_order() {
        // Two blocks state the same two fields with the dictionary in the opposite order: a reader
        // that walked the field numbers instead of the names would swap them.
        let first = body(&["", "Width", "Depth"], &[real(1, 297.0), real(2, 18.0)]);
        let second = body(&["", "Depth", "Width"], &[real(2, 297.0), real(1, 18.0)]);
        for body in [first, second] {
            let (roots, end) = read(&body, 0, 0, None).expect("a block");
            assert_eq!(end, body.len(), "the tree ends where the block does");
            assert_eq!(roots[0].name(), "Width");
            assert_eq!(roots[0].value(), &Value::Real(297.0));
            assert_eq!(roots[1].name(), "Depth");
            assert_eq!(roots[1].value(), &Value::Real(18.0));
        }
    }

    #[test]
    fn a_field_type_this_reader_does_not_frame_is_refused_with_its_byte() {
        let body = body(&["", "Type"], &[field(1, 0x0a, &[0, 0, 0, 0])]);
        let error = read(&body, 0, 2, None).expect_err("an unknown type");
        assert!(matches!(error, ImportError::Basis { block: 2, .. }), "{error}");
        assert!(error.to_string().contains("0x0a"), "the refusal names the type: {error}");
        assert!(error.to_string().contains("block 2"), "and the block: {error}");
    }

    #[test]
    fn a_child_count_the_block_cannot_hold_is_refused_before_it_is_allocated() {
        let mut too_many = Vec::new();
        too_many.extend_from_slice(&1u32.to_le_bytes());
        too_many.extend_from_slice(&u32::MAX.to_le_bytes());
        too_many.push(OBJECT);
        let body = body(&["", "Objs"], &[too_many]);
        let error = read(&body, 0, 0, None).expect_err("an impossible count");
        assert!(error.to_string().contains("claims"), "{error}");
    }

    #[test]
    fn a_value_field_that_states_children_is_refused_rather_than_skipped() {
        let mut one_child = Vec::new();
        one_child.extend_from_slice(&1u32.to_le_bytes());
        one_child.extend_from_slice(&1u32.to_le_bytes());
        one_child.push(INT);
        one_child.extend_from_slice(&7i32.to_le_bytes());
        let body = body(&["", "Type"], &[one_child]);
        let error = read(&body, 0, 0, None).expect_err("a count on a value");
        assert!(error.to_string().contains("holds no children"), "{error}");
    }

    #[test]
    fn nesting_past_the_limit_is_a_refusal_rather_than_a_deep_stack() {
        // One object inside the next, `MAX_DEPTH + 1` times: every level is legal on its own.
        let depth = MAX_DEPTH + 1;
        let mut nested = Vec::new();
        for _ in 0..depth {
            nested.extend_from_slice(&1u32.to_le_bytes());
            nested.extend_from_slice(&1u32.to_le_bytes());
            nested.push(OBJECT);
        }
        for _ in 0..depth {
            nested.extend_from_slice(&byte(0, 0));
        }
        let body = body(&["", "Objs"], &[nested]);
        let error = read(&body, 0, 0, None).expect_err("too deep");
        assert!(error.to_string().contains("nests deeper"), "{error}");
    }

    #[test]
    fn an_uncompressed_tree_ends_at_the_next_blocks_marker_and_keeps_a_marker_inside_a_blob() {
        // A blob whose payload is exactly a block marker is payload: a marker ends a block only at
        // the start of a field, which is where the next block really stands.
        let mut body = body(&["", "Header", "Thumbnail"], &[object(1, &[blob(2, BLOCK)])]);
        let marker_at = body.len();
        body.extend_from_slice(BLOCK);
        let (roots, end) = read(&body, 0, 0, Some(BLOCK)).expect("a block");
        assert_eq!(end, marker_at);
        assert_eq!(roots[0].blob("Thumbnail"), Some(BLOCK));
    }

    #[test]
    fn every_value_type_reads_back_as_the_file_wrote_it() {
        let body = body(
            &["", "Article", "Name", "TriData", "Saved", "Type", "Thick", "Hole"],
            &[object(1, &[text(2, "Петля\rF069"), blob(3, &[1, 2, 3]), ticks(4, 7), int(5, 4002), real(6, 18.0)])],
        );
        let (roots, _) = read(&body, 0, 0, None).expect("a block");
        let root = &roots[0];
        assert_eq!(root.value(), &Value::Object);
        assert_eq!(root.text("Name"), Some("Петля\rF069"));
        assert_eq!(root.blob("TriData"), Some(&[1u8, 2, 3][..]));
        assert_eq!(root.child("Saved").map(Node::value), Some(&Value::Ticks(7)));
        assert_eq!(root.int("Type"), Some(4002));
        assert_eq!(root.number("Thick"), Some(18.0));
        assert_eq!(root.flag("Hole"), None, "an absent child is no value");
        let at = root.child("Type").map(Node::at).expect("the field");
        assert!(at > 0 && at < body.len(), "a field knows the byte it starts at: {at}");
    }

    #[test]
    fn a_whole_number_reads_from_either_integer_width_the_file_states_it_in() {
        // The same two fields in the two widths the program uses: a byte where the value fits one and
        // a thirty-two-bit integer where it does not. Both are numbers to a reader.
        let body = body(&["", "Article", "Version", "Type"], &[object(1, &[byte(2, 14), int(3, 4002)])]);
        let (roots, _) = read(&body, 0, 0, None).expect("a block");
        let root = &roots[0];
        assert_eq!(root.int("Version"), Some(14));
        assert_eq!(root.int("Type"), Some(4002));
        assert_eq!(root.number("Version"), Some(14.0));
        assert_eq!(root.text("Version"), None, "a number is not its own text");
    }

    #[test]
    fn a_field_whose_name_id_is_outside_the_dictionary_keeps_the_number() {
        // The undo history points at names its own dictionary no longer holds; the field is still
        // framed, and its name says which entry the file meant instead of inventing a word.
        let body = body(&["", "Width"], &[real(2, 297.0), real(u32::MAX, 1.0)]);
        let (roots, _) = read(&body, 0, 0, None).expect("a block");
        assert_eq!(roots[0].name(), "#2");
        assert_eq!(roots[1].name(), "#4294967295");
        assert_eq!(roots[1].value(), &Value::Real(1.0));
    }
}
