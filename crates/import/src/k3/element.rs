//! The element list: what the parts are called and how big they are.
//!
//! Section six opens with named chunks, and three of them are parallel arrays over one list of the
//! product's elements: `ElemName` holds the names, and `XUnit`, `YUnit` and `ZUnit` hold the size of
//! the same element on each axis. Entry `i` of the names belongs to entry `i` of the sizes — which is
//! what makes the list useful at all, because a scene node carries no name of its own.
//!
//! The list is also **one block per product**, in the shop's own stored order rather than the scene's:
//! a board is its blank, one `Кромка` per banded edge and then the part's own name, and the product's
//! own element closes its block. [`records`] reads the board records out of it, which is the only
//! content of a name a node can be matched on (K20, `docs/domain/k3-file.md` › *The element list*).
//!
//! **A size is paired with a name only when the pairing proves itself** (K29). The size columns are
//! ragged in most files — the cabinet lists 74 names against 36 sizes, the kitchen 2 230 against 626 —
//! and in a large file their rows do not run beside the names at all: a `Саморез` row carries a
//! board's box. A size is therefore kept only when the three columns have one length, that length
//! fits inside the name list, and every row the list itself anchors reads the way it must: a `Кромка`
//! entry carries one length on X and zeros on the other axes, a blank carries three positive sides,
//! and a complete board record's part agrees with its blank within the banding allowance. When any
//! row disagrees the list claims no size at all, so a reader can neither name a part after a shifted
//! row nor show a wrong size as the file's.
//!
//! The names are CP1251, so they are decoded here and nowhere else: a name that cannot be decoded is
//! kept as the bytes it was, because a part the shop called something is worth more than a blank.

use crate::k3::container::{self, Value};
use crate::k3::text;

/// What the element list calls a panel's blank, and what it calls one of its banded edges.
pub(crate) const BLANK: &str = "Полотно панели";
pub(crate) const BAND: &str = "Кромка";

/// How far a part's nominal size may sit from its blank's trimmed one, in millimetres (K29).
///
/// A blank is the saw-cut plate and the part is the nominal measure the bands bring it to; the two
/// fixtures whose size columns run beside their names differ by 0.8 mm at most.
const PART_TOLERANCE: f64 = 5.0;

/// What counts as a zero on a size axis whose entry states no extent.
const ZERO: f64 = 1.0e-9;

/// One element of the list: its name and the size the file gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    /// The element's name, decoded from CP1251.
    pub name: String,
    /// The size the file states for it, in millimetres, when the pairing is proved (K29).
    pub size: Option<[f64; 3]>,
}

/// One board as the element list writes it: its blank, its banded edges, then the part itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Record {
    /// How many `Кромка` entries stand between the blank and the part: the board's banded edges.
    pub bands: usize,
    /// The part's own name, at the end of the record.
    pub part: String,
}

/// Reads the board records out of the list, and answers which entries they spend.
///
/// A record is a blank, one `Кромка` per banded edge and a part's name; everything else in the list
/// — a group's name, a fixing, a product — is left to the caller. A blank with no part after it is
/// not a record: the list is a semantic layer, so a short record leaves its entries where they were
/// rather than inventing a name.
pub(crate) fn records(elements: &[Element]) -> (Vec<Record>, Vec<bool>) {
    let mut records = Vec::new();
    let mut spent = vec![false; elements.len()];
    let mut index = 0usize;
    while let Some(element) = elements.get(index) {
        if element.name != BLANK {
            index = index.saturating_add(1);
            continue;
        }
        let mut end = index.saturating_add(1);
        let mut bands = 0usize;
        while elements.get(end).is_some_and(|element| element.name == BAND) {
            bands = bands.saturating_add(1);
            end = end.saturating_add(1);
        }
        let Some(part) = elements.get(end).filter(|element| element.name != BLANK) else {
            index = index.saturating_add(1);
            continue;
        };
        records.push(Record { bands, part: part.name.clone() });
        for spent_entry in spent.iter_mut().take(end.saturating_add(1)).skip(index) {
            *spent_entry = true;
        }
        index = end.saturating_add(1);
    }
    (records, spent)
}

/// Reads the element list out of section six.
///
/// A chunk that is missing, or a list whose size columns do not prove their rows, yields the names
/// with no size; the list is a semantic layer and never the geometry, so a fault in it is a short
/// list and not a refusal.
pub(crate) fn read(scene: &[u8]) -> Vec<Element> {
    let chunks = container::chunks(scene);
    let names: Vec<String> = chunk_values(scene, &chunks, "ElemName")
        .into_iter()
        .map(|value| match value {
            Value::Text(bytes) => text::first(bytes),
            _ => String::new(),
        })
        .collect();
    if names.is_empty() {
        return Vec::new();
    }
    let x = reals(scene, &chunks, "XUnit");
    let y = reals(scene, &chunks, "YUnit");
    let z = reals(scene, &chunks, "ZUnit");
    let sizes = paired_sizes(&names, &x, &y, &z);
    names
        .into_iter()
        .enumerate()
        .map(|(index, name)| Element {
            name,
            size: sizes.as_ref().and_then(|sizes| sizes.get(index).copied().flatten()),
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
/// A size chunk opens with a `type 2` service record and then holds one `f64` per row, which is why
/// the list is filtered rather than indexed: the service record is not a size, and counting it would
/// shift every row by one. Non-finite values are kept here so the guard refuses the pairing rather
/// than dropping one number and shifting every row after it.
fn reals(scene: &[u8], chunks: &[container::Chunk<'_>], name: &str) -> Vec<f64> {
    chunk_values(scene, chunks, name)
        .into_iter()
        .filter_map(|value| match value {
            Value::Real(real) => Some(real),
            _ => None,
        })
        .collect()
}

/// The sizes paired with the names, when the three columns prove their rows (K29).
///
/// Answers `None` when the columns are ragged in a way the list cannot resolve: one size array a
/// different length from another, more sizes than names, a non-finite number, or a row that does not
/// read as the element it is paired with. `Some` is the list with one slot per name, sized or not.
fn paired_sizes(names: &[String], x: &[f64], y: &[f64], z: &[f64]) -> Option<Vec<Option<[f64; 3]>>> {
    if x.len() != y.len() || x.len() != z.len() || x.len() > names.len() {
        return None;
    }
    let mut sizes = vec![None; names.len()];
    for (index, slot) in sizes.iter_mut().enumerate().take(x.len()) {
        let size = [x[index], y[index], z[index]];
        if !size.iter().all(|value| value.is_finite()) {
            return None;
        }
        *slot = Some(size);
    }
    sizes_agree_with_names(names, &sizes).then_some(sizes)
}

/// Whether every row the element list anchors reads as the element it is paired with (K29).
///
/// Two kinds of row state their own shape: a banded edge (`Кромка`) carries one length on X and no
/// extent on the other axes, and a blank (`Полотно панели`) is a plate with three positive sides. A
/// board record is the list's own sentence — blank, bands, part — so a complete record's part is
/// close to its blank's sides up to the banding allowance, whichever axes the part turns them onto.
/// A file whose size columns run beside a different list fails one of these on its shifted rows; one
/// whose columns are the names' own passes all of them.
fn sizes_agree_with_names(names: &[String], sizes: &[Option<[f64; 3]>]) -> bool {
    for (index, name) in names.iter().enumerate() {
        let Some(Some(size)) = sizes.get(index) else { continue };
        if name == BAND && !(size[0] > ZERO && size[1].abs() <= ZERO && size[2].abs() <= ZERO) {
            return false;
        }
        if name == BLANK && !size.iter().all(|side| *side > ZERO) {
            return false;
        }
    }
    let mut index = 0usize;
    while let Some(name) = names.get(index) {
        if name != BLANK {
            index = index.saturating_add(1);
            continue;
        }
        let blank = sizes.get(index).copied().flatten();
        let mut end = index.saturating_add(1);
        while names.get(end).is_some_and(|name| name == BAND) {
            end = end.saturating_add(1);
        }
        let part = sizes.get(end).copied().flatten().filter(|_| names.get(end).is_some_and(|name| name != BLANK));
        if let (Some(blank), Some(part)) = (blank, part)
            && !agrees_as_part(blank, part)
        {
            return false;
        }
        index = end.saturating_add(1);
    }
    true
}

/// Whether two sides triples are the same board up to the banding allowance, in any order.
fn agrees_as_part(blank: [f64; 3], part: [f64; 3]) -> bool {
    let mut blank = blank;
    let mut part = part;
    blank.sort_by(f64::total_cmp);
    part.sort_by(f64::total_cmp);
    blank.iter().zip(&part).all(|(blank, part)| (blank - part).abs() <= PART_TOLERANCE)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn element(name: &str) -> Element {
        Element { name: name.to_owned(), size: None }
    }

    #[test]
    fn a_board_record_is_its_blank_its_bands_and_its_part() {
        let list = vec![
            element(BLANK),
            element(BAND),
            element(BAND),
            element("Стойка"),
            element("Корпус прямой"),
            element(BLANK),
            element("Задняя стенка"),
        ];
        let (records, spent) = records(&list);
        assert_eq!(
            records,
            vec![Record { bands: 2, part: "Стойка".to_owned() }, Record { bands: 0, part: "Задняя стенка".to_owned() },],
            "the part is the name after the bands, and a bare blank is a board with no band"
        );
        assert_eq!(spent, vec![true, true, true, true, false, true, true], "a group's name is not spent");
    }

    #[test]
    fn a_blank_with_no_part_is_not_a_record() {
        // A list this build cannot read to the end leaves its entries alone: a record without a part
        // names nothing, and inventing a part would name a board after its own blank.
        let list = vec![element(BLANK), element(BAND)];
        let (records, spent) = records(&list);
        assert!(records.is_empty());
        assert_eq!(spent, vec![false, false]);
    }

    #[test]
    fn size_columns_that_run_beside_the_names_keep_their_rows() {
        // K29: a band is one length on X, a blank is a plate and its part agrees with it — the shape
        // every aligned list states, so each name keeps the size on its own row.
        let names = vec![
            BLANK.to_owned(),
            BAND.to_owned(),
            "Стойка".to_owned(),
            BLANK.to_owned(),
            "Задняя стенка".to_owned(),
            "Петля".to_owned(),
        ];
        let x = vec![263.2, 270.0, 264.0, 703.0, 703.0, 0.0];
        let y = vec![269.2, 0.0, 270.0, 283.0, 283.0, 0.0];
        let z = vec![16.0, 0.0, 16.0, 3.0, 3.0, 0.0];
        let sizes = paired_sizes(&names, &x, &y, &z).expect("the rows prove themselves");
        assert_eq!(sizes.len(), names.len());
        assert_eq!(sizes[0], Some([263.2, 269.2, 16.0]), "the blank keeps its size");
        assert_eq!(sizes[2], Some([264.0, 270.0, 16.0]), "the part keeps its size");
        assert_eq!(sizes[5], Some([0.0, 0.0, 0.0]), "an unsized fixing still states zero");
    }

    #[test]
    fn a_shifted_size_column_claims_no_size_at_all() {
        // K29: the kitchen's size columns hold 626 rows beside 2 230 names and a `Саморез` row gets a
        // board's box. A band whose row states three sides is the proof the pairing slipped, so the
        // list keeps its names and drops every size rather than naming a part after a shifted row.
        let names = vec![BLANK.to_owned(), BAND.to_owned(), "Стойка".to_owned()];
        let x = vec![100.0, 149.0, 150.0];
        let y = vec![50.0, 548.0, 550.0];
        let z = vec![16.0, 16.0, 16.0];
        let sizes = paired_sizes(&names, &x, &y, &z);
        assert!(sizes.is_none(), "a band with three sides is not a band's size");

        // A part that is nothing like its blank proves the same slip even when every band is zero.
        let names = vec![BLANK.to_owned(), BAND.to_owned(), "Стойка".to_owned()];
        let x = vec![100.0, 100.0, 500.0];
        let y = vec![50.0, 0.0, 400.0];
        let z = vec![16.0, 0.0, 16.0];
        assert!(paired_sizes(&names, &x, &y, &z).is_none(), "the part must be its blank's size");
    }

    #[test]
    fn a_ragged_size_column_claims_no_size() {
        // K29: the three columns disagree with each other, or hold more rows than there are names, so
        // no row can be pinned to a name.
        let names = vec![BLANK.to_owned(), BAND.to_owned()];
        assert!(paired_sizes(&names, &[100.0], &[50.0, 0.0], &[16.0]).is_none(), "the axes are ragged");
        let names = vec![BLANK.to_owned()];
        assert!(paired_sizes(&names, &[100.0, 100.0], &[50.0, 0.0], &[16.0, 0.0]).is_none(), "more sizes than names");
        let names = vec![BLANK.to_owned(), BAND.to_owned()];
        assert!(
            paired_sizes(&names, &[f64::NAN, 100.0], &[50.0, 0.0], &[16.0, 0.0]).is_none(),
            "a non-finite number refuses the pairing rather than shifting the row after it"
        );
    }
}
