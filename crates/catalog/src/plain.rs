//! The program's own plain boards: one impersonal board per thickness, outside any package.
//!
//! A workshop's directory holds the materials it *buys*: a decor, a sheet, a price and a stock group.
//! A maker also names a board nobody has bought yet, and an imported project states a thickness long
//! before a decor is chosen, so the program ships a set of plain boards of its own — chipboard 10,
//! 16, 18, 22 and 25 mm, MDF 10, 16 and 18, HDF 3, fibreboard 4 and plywood 4, 6, 8 and 10
//! (`plan/BACKLOG.md` O36, the owner's decision of 2026-12-04).
//!
//! A plain board has no decor, no price and no stock, so it can never be sold, priced, ordered or
//! written into a package, and its records travel in the reserved package number
//! [`ItemId::BUILT_IN_PACKAGE`], which no manifest may claim. The set speaks the directory's own
//! vocabulary: a board is offered for a material and a thickness the connected packages can express
//! — the kind is looked up by its slug and the thickness by its own property — so a workshop that
//! calls its board something else is offered its own word rather than a kind nobody declared.
//!
//! Nothing here is a constant a consumer reads: [`Catalogue::plain_boards`](crate::Catalogue) answers
//! the rows, exactly as `Catalogue::boards` answers the directory's, and
//! [`Catalogue::with_plain_boards`](crate::Catalogue) is the one place the set is installed.

use std::collections::BTreeMap;

use model::ItemId;
use units::Length;

use crate::catalogue::Catalogue;
use crate::item::NomenclatureItem;
use crate::property::PropertyValue;
use crate::slug::Slug;
use crate::starter::MATERIAL_SLUG;
use crate::view::THICKNESS_SLUG;

/// One plain board: what it is made of and how thick it is.
///
/// The material is both the kind's slug and the word written in the record's `material` property,
/// because the starter package names its kinds after what they are made of (`chipboard`, `mdf`). A
/// row whose kind the connected packages do not declare is not offered at all, which is why the set
/// is data read against a directory rather than a constant list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlainBoard {
    /// The serial the record's id carries inside the reserved package.
    ///
    /// The rows are numbered in thickness order, so a catalogue that holds them by id lists them the
    /// way a maker looks at a pile of boards. A test holds the two orders to one another.
    pub serial: u32,
    /// The word for what the board is made of, and the kind's slug: `chipboard`, `mdf`, `plywood`.
    pub material: &'static str,
    /// The word a person reads, which the record's name starts with: `Chipboard`, `MDF`.
    pub label: &'static str,
    /// The board's nominal thickness, in whole millimetres.
    pub thickness_mm: i64,
}

impl PlainBoard {
    /// The record's id: its serial in the program's own package.
    pub fn id(self) -> Option<ItemId> {
        ItemId::new(ItemId::BUILT_IN_PACKAGE, self.serial)
    }

    /// The board's nominal thickness.
    pub fn thickness(self) -> Length {
        Length::from_micrometres(self.thickness_mm.saturating_mul(1_000))
    }

    /// The name a person reads: what the board is and how thick it is, and nothing else.
    pub fn name(self) -> String {
        format!("{} {} mm", self.label, self.thickness_mm)
    }

    /// The record's slug: the material and the thickness, `chipboard-16`.
    ///
    /// The slug is inside the reserved package's own id space, so it may repeat a workshop record's
    /// slug without either of them being ambiguous: an id names a record and a slug never does.
    pub fn slug(self) -> String {
        format!("{}-{}", self.material, self.thickness_mm)
    }

    /// The record read against the directory whose words it speaks, or `None` when it has none.
    ///
    /// A plain board carries its thickness, what it is made of, and the package it belongs to: it has
    /// no decor, no sheet, no price, no stock group and no folder, because a workshop files and buys
    /// its own materials. The row is answered only when the directory declares the kind by that slug
    /// and the kind accepts a `thickness`; the `material` row is written when the kind accepts one and
    /// left out otherwise, so a workshop's own sheet kind is read by its own schema.
    pub(crate) fn record(self, directory: &Catalogue) -> Option<NomenclatureItem> {
        let kind = directory.kinds().by_slug(self.material)?;
        let thickness = directory.property_code(kind, THICKNESS_SLUG)?;
        let mut props = BTreeMap::from([(thickness, PropertyValue::Length(self.thickness()))]);
        if let Some(material) = directory.property_code(kind, MATERIAL_SLUG) {
            props.insert(material, PropertyValue::Text(self.material.to_owned()));
        }
        let item =
            NomenclatureItem::new(self.id()?, kind.code(), self.name(), Slug::new(self.slug()).ok()?, props).ok()?;
        // A row the directory itself would refuse is not a row a person may pick: the record is read
        // by the same check a package's record is, and a set that fails it offers nothing.
        item.check(directory).ok()?;
        Some(item)
    }
}

/// Every plain board the program ships, in thickness order.
///
/// The five materials are the ones the starter package names and the ones a workshop's own directory
/// is expected to name, so the set is offered wherever the directory can express it. A thickness
/// added here is a line, and the test below holds the order and the serials to one another.
pub const PLAIN_BOARDS: &[PlainBoard] = &[
    PlainBoard { serial: 1, material: "hdf", label: "HDF", thickness_mm: 3 },
    PlainBoard { serial: 2, material: "fibreboard", label: "Fibreboard", thickness_mm: 4 },
    PlainBoard { serial: 3, material: "plywood", label: "Plywood", thickness_mm: 4 },
    PlainBoard { serial: 4, material: "plywood", label: "Plywood", thickness_mm: 6 },
    PlainBoard { serial: 5, material: "plywood", label: "Plywood", thickness_mm: 8 },
    PlainBoard { serial: 6, material: "chipboard", label: "Chipboard", thickness_mm: 10 },
    PlainBoard { serial: 7, material: "mdf", label: "MDF", thickness_mm: 10 },
    PlainBoard { serial: 8, material: "plywood", label: "Plywood", thickness_mm: 10 },
    PlainBoard { serial: 9, material: "chipboard", label: "Chipboard", thickness_mm: 16 },
    PlainBoard { serial: 10, material: "mdf", label: "MDF", thickness_mm: 16 },
    PlainBoard { serial: 11, material: "chipboard", label: "Chipboard", thickness_mm: 18 },
    PlainBoard { serial: 12, material: "mdf", label: "MDF", thickness_mm: 18 },
    PlainBoard { serial: 13, material: "chipboard", label: "Chipboard", thickness_mm: 22 },
    PlainBoard { serial: 14, material: "chipboard", label: "Chipboard", thickness_mm: 25 },
];

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn the_rows_are_numbered_in_thickness_order_and_each_id_is_in_the_program_s_own_package() {
        let mut last = 0;
        for (index, row) in PLAIN_BOARDS.iter().enumerate() {
            assert_eq!(row.serial, index as u32 + 1, "the serials are the row numbers, so no id is reused");
            assert!(row.thickness_mm >= last, "a row is never thinner than the one before it");
            last = row.thickness_mm;
            assert_eq!(row.id().map(ItemId::package), Some(ItemId::BUILT_IN_PACKAGE));
            assert_eq!(row.name(), format!("{} {} mm", row.label, row.thickness_mm));
        }
        assert_eq!(PLAIN_BOARDS.len(), 14, "five materials, fourteen thicknesses");
        assert_eq!(PLAIN_BOARDS[0].name(), "HDF 3 mm");
        assert_eq!(PLAIN_BOARDS[8].slug(), "chipboard-16");
    }

    #[test]
    fn a_board_is_offered_only_for_a_material_and_a_thickness_the_directory_declares() {
        let directory = crate::starter::default_catalogue().expect("the starter package");
        let chipboard = PlainBoard { serial: 9, material: "chipboard", label: "Chipboard", thickness_mm: 16 };
        let item = chipboard.record(&directory).expect("the starter declares a 16 mm chipboard");
        assert_eq!(item.name(), "Chipboard 16 mm");
        assert_eq!(Some(item.id()), chipboard.id(), "the record carries the program's own id");
        assert_eq!(item.slug().as_str(), "chipboard-16");
        assert_eq!(directory.length(&item, THICKNESS_SLUG), Some(chipboard.thickness()));
        assert_eq!(directory.text(&item, MATERIAL_SLUG), Some("chipboard"));
        assert_eq!(directory.board(item.id()).map(|board| board.thickness), Some(chipboard.thickness()));
        // A material the directory names none of offers nothing rather than a kind nobody declared.
        let plain_bench = PlainBoard { serial: 99, material: "unobtainium", label: "Unobtainium", thickness_mm: 12 };
        assert!(plain_bench.record(&directory).is_none());
    }
}
