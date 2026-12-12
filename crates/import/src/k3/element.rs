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
//! The names are CP1251, so they are decoded here and nowhere else: a name that cannot be decoded is
//! kept as the bytes it was, because a part the shop called something is worth more than a blank.

use crate::k3::container::{self, Value};
use crate::k3::text;

/// What the element list calls a panel's blank, and what it calls one of its banded edges.
pub(crate) const BLANK: &str = "Полотно панели";
pub(crate) const BAND: &str = "Кромка";

/// One element of the list: its name and the size the file gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    /// The element's name, decoded from CP1251.
    pub name: String,
    /// The size the file states for it, in millimetres, when it states one.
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
                Value::Text(bytes) => text::first(bytes),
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
}
