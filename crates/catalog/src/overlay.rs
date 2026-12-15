//! Stock on hand, which is not a property of a record.
//!
//! A price is slowly moving data a workshop owns, so it lives on the record (`crate::price`); stock on
//! hand is volatile, it arrives from another system, and it must not make the directory invalid when a
//! supplier's count is a day old. So it lives beside the directory in an **overlay**: a file a package
//! carries, naming items by `ItemId` only, with its own source and date
//! (`docs/domain/nomenclature.md` §2, §11).
//!
//! Removing an overlay leaves the directory complete: every query that does not ask for stock answers
//! exactly as before, and a record with no overlay answers `None` rather than a zero — a workshop may
//! know a material it does not stock.

use std::collections::BTreeMap;

use model::ItemId;

use crate::error::CatalogError;
use crate::item::ExternalSystemId;
use crate::property::Date;

/// One overlay's rows: stock on hand, measured by `source` on `date`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StockOverlay {
    name: String,
    source: ExternalSystemId,
    date: Date,
    rows: BTreeMap<ItemId, u64>,
}

impl StockOverlay {
    /// Builds an overlay, refusing one file that names an item twice.
    pub fn new(
        name: impl Into<String>,
        source: ExternalSystemId,
        date: Date,
        rows: impl IntoIterator<Item = (ItemId, u64)>,
    ) -> Result<Self, CatalogError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(CatalogError::Empty { row: "an overlay name" });
        }
        let mut counted: BTreeMap<ItemId, u64> = BTreeMap::new();
        for (id, on_hand) in rows {
            if counted.insert(id, on_hand).is_some() {
                return Err(CatalogError::DuplicateStock { overlay: name, item: id });
            }
        }
        Ok(Self { name, source, date, rows: counted })
    }

    /// The overlay's name, which is the file it came from without its extension.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The system that measured the counts.
    pub const fn source(&self) -> &ExternalSystemId {
        &self.source
    }

    /// The day the counts were measured.
    pub const fn date(&self) -> Date {
        self.date
    }

    /// The counts, in item id order.
    pub fn rows(&self) -> impl Iterator<Item = (ItemId, u64)> + '_ {
        self.rows.iter().map(|(id, on_hand)| (*id, *on_hand))
    }

    /// The count one item has on hand, when this overlay names it.
    pub fn on_hand(&self, id: ItemId) -> Option<u64> {
        self.rows.get(&id).copied()
    }

    /// How many records the overlay names.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether the overlay names no record.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// One overlay file: stock counts or price quotes, measured by a source on a date.
///
/// A price list is a volatile fact beside the record for the same reason stock is: two dealers may
/// quote one decor at once, and a quote must not make the directory invalid when it goes stale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Overlay {
    /// Counts on hand.
    Stock(StockOverlay),
    /// Quoted prices.
    Prices(PriceOverlay),
    /// A bought system's variant matrix (§11.1, O40).
    Variants(VariantMatrix),
}

impl Overlay {
    /// The overlay's file name without its extension.
    pub fn name(&self) -> &str {
        match self {
            Self::Stock(overlay) => overlay.name(),
            Self::Prices(overlay) => overlay.name(),
            Self::Variants(overlay) => overlay.name(),
        }
    }

    /// The system that measured the rows.
    pub fn source(&self) -> &ExternalSystemId {
        match self {
            Self::Stock(overlay) => overlay.source(),
            Self::Prices(overlay) => overlay.source(),
            Self::Variants(overlay) => overlay.source(),
        }
    }

    /// The day it measured them.
    pub fn date(&self) -> Date {
        match self {
            Self::Stock(overlay) => overlay.date(),
            Self::Prices(overlay) => overlay.date(),
            Self::Variants(overlay) => overlay.date(),
        }
    }
}

/// One price overlay's rows: a quote per record, in one currency, by `source` on `date`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PriceOverlay {
    name: String,
    source: ExternalSystemId,
    date: Date,
    currency: crate::money::Currency,
    rows: BTreeMap<ItemId, crate::money::Money>,
}

impl PriceOverlay {
    /// Builds a price overlay, refusing one file that quotes an item twice.
    pub fn new(
        name: impl Into<String>,
        source: ExternalSystemId,
        date: Date,
        currency: crate::money::Currency,
        rows: impl IntoIterator<Item = (ItemId, crate::money::Money)>,
    ) -> Result<Self, CatalogError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(CatalogError::Empty { row: "an overlay name" });
        }
        let mut quoted: BTreeMap<ItemId, crate::money::Money> = BTreeMap::new();
        for (id, amount) in rows {
            if quoted.insert(id, amount).is_some() {
                return Err(CatalogError::StockClaimed {
                    item: id,
                    overlay: name.clone(),
                    other: name,
                    system: source.as_str().to_owned(),
                });
            }
        }
        Ok(Self { name, source, date, currency, rows: quoted })
    }

    /// The overlay's name, which is the file it came from without its extension.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The system that quoted the prices.
    pub const fn source(&self) -> &ExternalSystemId {
        &self.source
    }

    /// The day the prices were quoted.
    pub const fn date(&self) -> Date {
        self.date
    }

    /// The currency every quote is written in.
    pub const fn currency(&self) -> &crate::money::Currency {
        &self.currency
    }

    /// The quotes, in item id order.
    pub fn rows(&self) -> impl Iterator<Item = (ItemId, crate::money::Money)> + '_ {
        self.rows.iter().map(|(id, amount)| (*id, *amount))
    }

    /// The quote one item has, when this overlay names it.
    pub fn price(&self, id: ItemId) -> Option<crate::money::Money> {
        self.rows.get(&id).copied()
    }

    /// How many records the overlay names.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether the overlay names no record.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// A quoted price as a consumer reads it: the amount, its currency and the overlay that quoted it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quote {
    amount: crate::money::Money,
    currency: crate::money::Currency,
    overlay: String,
    source: ExternalSystemId,
    date: Date,
}

impl Quote {
    /// The amount in whole minor units of the quote's currency.
    pub const fn amount(&self) -> crate::money::Money {
        self.amount
    }

    /// The currency the amount is written in.
    pub const fn currency(&self) -> &crate::money::Currency {
        &self.currency
    }

    /// The overlay the quote came from.
    pub fn overlay(&self) -> &str {
        &self.overlay
    }

    /// The system that quoted it.
    pub const fn source(&self) -> &ExternalSystemId {
        &self.source
    }

    /// The day it was quoted.
    pub const fn date(&self) -> Date {
        self.date
    }

    pub(crate) fn of(overlay: &PriceOverlay, amount: crate::money::Money) -> Self {
        Self {
            amount,
            currency: overlay.currency.clone(),
            overlay: overlay.name.clone(),
            source: overlay.source.clone(),
            date: overlay.date,
        }
    }
}

/// Stock on hand as a consumer reads it: the count, and the overlay that measured it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnHand {
    count: u64,
    overlay: String,
    source: ExternalSystemId,
    date: Date,
}

impl OnHand {
    /// The count the source measured.
    pub const fn count(&self) -> u64 {
        self.count
    }

    /// The overlay the count came from.
    pub fn overlay(&self) -> &str {
        &self.overlay
    }

    /// The system that measured it.
    pub const fn source(&self) -> &ExternalSystemId {
        &self.source
    }

    /// The day it was measured.
    pub const fn date(&self) -> Date {
        self.date
    }

    /// The overlay row, as a consumer asks for it.
    pub(crate) fn of(overlay: &StockOverlay, count: u64) -> Self {
        Self { count, overlay: overlay.name.clone(), source: overlay.source.clone(), date: overlay.date }
    }
}

/// One row of a variant matrix: the record, the axis values chosen, its article, price and stock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VariantRow {
    /// The record the cell belongs to.
    pub item: ItemId,
    /// The axis values of the cell.
    pub axes: BTreeMap<String, crate::property::PropertyValue>,
    /// The supplier's article for the cell.
    pub article: Option<String>,
    /// The price of one cell, in the matrix's currency, when the source prices it.
    pub price: Option<crate::money::Money>,
    /// How many are on hand, when the source counts them.
    pub on_hand: Option<u64>,
}

/// A bought system's variant matrix: one record and one cell per axis combination, from one source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VariantMatrix {
    name: String,
    source: ExternalSystemId,
    date: Date,
    currency: Option<crate::money::Currency>,
    rows: Vec<VariantRow>,
}

impl VariantMatrix {
    /// Builds a matrix overlay, refusing two rows of one source with the same key.
    pub fn new(
        name: impl Into<String>,
        source: ExternalSystemId,
        date: Date,
        currency: Option<crate::money::Currency>,
        rows: Vec<VariantRow>,
    ) -> Result<Self, CatalogError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(CatalogError::Empty { row: "an overlay name" });
        }
        let mut seen: BTreeMap<(ItemId, String), ()> = BTreeMap::new();
        for row in &rows {
            let key = (row.item, variant_key(&row.axes));
            if seen.insert(key, ()).is_some() {
                return Err(CatalogError::StockClaimed {
                    item: row.item,
                    overlay: name.clone(),
                    other: name.clone(),
                    system: source.as_str().to_owned(),
                });
            }
        }
        Ok(Self { name, source, date, currency, rows })
    }

    /// The overlay's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The source the cells came from.
    pub const fn source(&self) -> &ExternalSystemId {
        &self.source
    }

    /// The day the source measured them.
    pub const fn date(&self) -> Date {
        self.date
    }

    /// The currency the cells are priced in, when they carry prices.
    pub const fn currency(&self) -> Option<&crate::money::Currency> {
        self.currency.as_ref()
    }

    /// Every row.
    pub fn rows(&self) -> &[VariantRow] {
        &self.rows
    }

    /// The row for one record and one axis choice.
    pub fn cell(&self, item: ItemId, axes: &BTreeMap<String, crate::property::PropertyValue>) -> Option<&VariantRow> {
        let wanted = variant_key(axes);
        self.rows.iter().find(|row| row.item == item && variant_key(&row.axes) == wanted)
    }

    /// Whether the matrix names any cell of `item`.
    pub fn names(&self, item: ItemId) -> bool {
        self.rows.iter().any(|row| row.item == item)
    }
}

/// The canonical key of one axis choice: the axis slugs in order with their values.
pub(crate) fn variant_key(axes: &BTreeMap<String, crate::property::PropertyValue>) -> String {
    let mut text = String::new();
    for (axis, value) in axes {
        text.push_str(axis);
        text.push('=');
        text.push_str(&axis_value_text(value));
        text.push(';');
    }
    text
}

/// One axis value in the words a refusal and a key use.
pub(crate) fn axis_value_text(value: &crate::property::PropertyValue) -> String {
    match value {
        crate::property::PropertyValue::Length(length) => {
            format!("{} mm", length.millimetres_f64())
        }
        crate::property::PropertyValue::Number(number) => number.to_string(),
        crate::property::PropertyValue::Count(count) => count.to_string(),
        crate::property::PropertyValue::Text(text) | crate::property::PropertyValue::Enum(text) => text.clone(),
        other => format!("{other:?}"),
    }
}

/// One cell of a variant matrix as a consumer reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VariantCell {
    /// The supplier article.
    pub article: Option<String>,
    /// The price of one cell, with its currency and time when the matrix answers it.
    pub price: Option<crate::price::Price>,
    /// How many are on hand.
    pub on_hand: Option<u64>,
    /// The source that answered.
    pub source: Option<ExternalSystemId>,
    /// The day it was measured.
    pub date: Option<Date>,
    /// The overlay that answered, when it was an overlay.
    pub overlay: Option<String>,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn id(serial: u32) -> ItemId {
        ItemId::new(712, serial).expect("an item id")
    }

    fn system() -> ExternalSystemId {
        ExternalSystemId::new("erp").expect("a system")
    }

    #[test]
    fn an_overlay_names_a_count_per_item_with_its_source_and_date() {
        let date = Date::new(2026, 11, 20).expect("a date");
        let overlay = StockOverlay::new("erp-stock", system(), date, [(id(34), 12), (id(35), 0)]).expect("an overlay");
        assert_eq!(overlay.name(), "erp-stock");
        assert_eq!(overlay.date(), date);
        assert_eq!(overlay.on_hand(id(34)), Some(12));
        assert_eq!(overlay.on_hand(id(36)), None, "a record the overlay does not name has no count");
        assert_eq!(overlay.rows().count(), 2);
    }

    #[test]
    fn an_overlay_that_names_one_item_twice_is_refused() {
        let date = Date::new(2026, 11, 20).expect("a date");
        let refusal = StockOverlay::new("erp-stock", system(), date, [(id(34), 12), (id(34), 8)])
            .expect_err("one file, one count per item");
        assert!(refusal.to_string().contains("712-34") && refusal.to_string().contains("erp-stock"), "{refusal}");
        assert!(
            StockOverlay::new(" ", system(), date, []).is_err(),
            "an overlay a person cannot name in a refusal is not a row"
        );
    }
}
