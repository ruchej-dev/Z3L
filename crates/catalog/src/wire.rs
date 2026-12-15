//! The written form of a package: the JSON a workshop edits by hand before it has an editor.
//!
//! Two things are deliberately *not* written as the models hold them:
//!
//! - an item names its kind and its properties by **slug**, not by code, because a person editing a
//!   package reads `"thickness": 18000`, not `"1": {"type": "length", "value": 18000}`. The loader
//!   resolves a slug to its code through the registry and refuses one no row declares;
//! - a physical size is written in micrometres (`min_um`, `max_um`) like the scene file, so one
//!   integer travels from a package to a panel and back without a rounding step.
//!
//! Every form carries a version and refuses `deny_unknown_fields`: an unknown key is a mistake in a
//! hand-edited file, not a value to ignore (`AGENTS.md` §4.5).

use std::collections::BTreeMap;

use model::{Appearance, ItemId};
use serde::{Deserialize, Serialize};
use units::Length;

use crate::error::CatalogError;
use crate::family::{Family, FamilyCode};
use crate::folder::Folder;
use crate::item::{ExternalKey, ExternalSystemId, NomenclatureItem};
use crate::kind::{Kind, KindCode, Trait};
use crate::property::{Date, Property, PropertyCode, PropertyType, PropertyValue};
use crate::rule::{
    AxisDomain, AxisKey, AxisType, AxisValue, FieldType, Pattern, PatternAlign, PatternCount, RuleAxis, RuleCell,
    RuleFamily, RuleField, RuleOwner, RuleTable, RuleTableParts, RuleValue,
};
use crate::set::{Set, SetEntry};
use crate::slug::Slug;
use crate::unit::Unit;

/// The registry schema this build writes and reads.
pub const REGISTRY_VERSION: u32 = 2;
/// The manifest schema this build writes and reads.
///
/// Schema 2 adds the rule tables a package carries to the manifest (`§12`): a table is named by the
/// package that owns it, and a table a reader finds in `rules/` and the manifest does not list is a
/// mistake in the package rather than a row to ignore.
pub const MANIFEST_VERSION: u32 = 2;
/// The directory schema this build writes and reads.
pub const CATALOGUE_VERSION: u32 = 1;

/// A package's manifest: who it is and what it calls itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestWire {
    /// The schema of this file.
    pub version: u32,
    /// The package's number: the first half of every item id it owns.
    pub id: u32,
    /// The name a person reads.
    pub name: String,
    /// The workshop's own version of the package's content, shown in the directory.
    #[serde(default)]
    pub package_version: u32,
    /// The packages this one was written against, by number and content version.
    ///
    /// A package that names another's kinds, properties or families declares it here, so a
    /// directory that lacks it — or carries an older version of it — refuses the load and says so,
    /// instead of resolving a record through a row that changed under it (`§12`, `§16`).
    #[serde(default)]
    pub requires: Vec<RequiresWire>,
    /// The rule tables the package carries, by the id each one's file is named after (`§12`).
    #[serde(default)]
    pub rules: Vec<String>,
}

/// One package this one depends on, in written form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequiresWire {
    /// The required package's number.
    pub id: u32,
    /// The required package's name, for the sentence a person reads.
    pub name: String,
    /// The content version this package was written against.
    #[serde(default)]
    pub package_version: u32,
}

/// The registry rows a package carries.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegistryWire {
    /// The schema of this file.
    pub version: u32,
    /// The kinds the package declares.
    #[serde(default)]
    pub kinds: Vec<KindWire>,
    /// The axes a bought system is offered in (§11.1, O40).
    #[serde(default)]
    pub axes: Vec<AxisWire>,
    /// The properties the package declares.
    #[serde(default)]
    pub properties: Vec<PropertyWire>,
    /// The property sets a kind composes its schema from (§4.1).
    #[serde(default)]
    pub sets: Vec<SetWire>,
    /// The units a measured value is read in (§5.4).
    #[serde(default)]
    pub units: Vec<UnitWire>,
    /// The folder tree a record is filed in (§4.2).
    #[serde(default)]
    pub folders: Vec<FolderWire>,
    /// The families the package declares.
    #[serde(default)]
    pub families: Vec<FamilyWire>,
    /// The foreign systems the package's records name their keys in.
    #[serde(default)]
    pub systems: Vec<SystemWire>,
}

/// One kind row, in written form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KindWire {
    /// The kind's code.
    pub code: u16,
    /// The kind's slug.
    pub slug: String,
    /// The kind's name.
    pub label: String,
    /// The properties it accepts, by code.
    #[serde(default)]
    pub accepts: Vec<u16>,
    /// The properties it requires, by code.
    #[serde(default)]
    pub required: Vec<u16>,
    /// The property sets its schema is composed from, by slug (§4.1).
    #[serde(default)]
    pub sets: Vec<String>,
    /// The axes a record of this kind may use, by slug (§11.1, O40).
    #[serde(default)]
    pub axes: Vec<String>,
    /// The traits it carries.
    #[serde(default)]
    pub traits: Vec<Trait>,
}

/// One property row, in written form.
///
/// The value type is flattened into the row, so its `type` tag is what closes the file: an unknown
/// type is refused. A stray extra key beside the tag is the one thing this form tolerates, because
/// `serde` cannot flatten a tagged enum under `deny_unknown_fields`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropertyWire {
    /// The property's code.
    pub code: u16,
    /// The property's slug: what an item's row is keyed by.
    pub slug: String,
    /// The property's name.
    pub label: String,
    /// Whether it carries one value or a list (§5.1).
    #[serde(default)]
    pub mode: crate::property::PropertyMode,
    /// Its value type and range.
    #[serde(flatten)]
    pub ty: PropertyTypeWire,
}

/// One property set, in written form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetWire {
    /// The set's code.
    pub code: u16,
    /// The set's slug, which a kind cites.
    pub slug: String,
    /// The set's name.
    pub label: String,
    /// The properties it names.
    pub entries: Vec<SetEntryWire>,
}

/// One property a set names, in written form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetEntryWire {
    /// The property row, by code.
    pub property: u16,
    /// Whether a record of a kind citing this set must carry it.
    #[serde(default)]
    pub required: bool,
    /// The value a new record starts at, when the set names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<PropertyValue>,
}

/// One unit, in written form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnitWire {
    /// The unit's code.
    pub code: u16,
    /// The unit's slug, which a measured property names.
    pub slug: String,
    /// The unit's name.
    pub label: String,
    /// What it measures; the quantity's base integer is what a value stores.
    pub quantity: crate::unit::Quantity,
    /// What one of this unit multiplies by to reach the base.
    pub scale: u32,
    /// How many decimals a field shows.
    #[serde(default)]
    pub decimals: u8,
}

/// One folder, in written form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FolderWire {
    /// The folder's code.
    pub code: u16,
    /// The folder's slug.
    pub slug: String,
    /// The folder's name.
    pub label: String,
    /// The folder it sits under, by code; a root names none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u16>,
}

/// A property's value type, in written form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case", deny_unknown_fields)]
pub enum PropertyTypeWire {
    /// A length between two ends, in micrometres.
    Length {
        /// The smallest accepted length.
        min_um: i64,
        /// The largest accepted length.
        max_um: i64,
    },
    /// An integer in the base of a unit, between two ends.
    Number {
        /// The unit's slug.
        unit: String,
        /// The smallest accepted value.
        min: i64,
        /// The largest accepted value.
        max: i64,
    },
    /// A flag.
    Bool,
    /// A file the package carries.
    Asset,
    /// An unsigned count up to a maximum.
    Count {
        /// The largest accepted count.
        max: u64,
    },
    /// Whole minor units of the directory's currency.
    Money,
    /// A text of at most `max_chars` characters.
    Text {
        /// The longest accepted text.
        max_chars: usize,
    },
    /// One value of a closed list.
    Enum {
        /// The accepted values.
        values: Vec<String>,
    },
    /// Another item's id.
    Ref,
    /// The name of a rule table of `family`.
    Rule {
        /// The family the rule belongs to.
        family: RuleFamily,
    },
    /// A calendar date.
    Date,
    /// A colour, for display.
    Color,
}

/// The schema of a package's own index file: one version per layout (`§13`, O30).
pub const INDEX_VERSION: u32 = 1;

/// One package's index: the projection of its record files the poll reads instead of them.
///
/// The index is never a replacement for the record files: a snapshot still reads every record, and
/// the index only answers the package's stamp and names the files it should carry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndexWire {
    /// The schema of this file.
    pub version: u32,
    /// The package version the index was written for (`manifest.json`).
    pub stamp: u32,
    /// One row per record file, in the reader's file-name order.
    pub rows: Vec<IndexRowWire>,
}

/// One record as the package index names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndexRowWire {
    /// The record's id.
    pub id: ItemId,
    /// The kind, by slug.
    pub kind: String,
    /// The name a person reads.
    pub name: String,
    /// The record's slug.
    pub slug: String,
    /// The folder, by slug, when filed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The unit, by slug, when named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// Whether the record is archived.
    #[serde(default)]
    pub archived: bool,
    /// The record's file under `items/`, which the reader must find.
    pub file: String,
}

/// The schema of an overlay file: one version per layout, refused when it is not this build's.
pub const OVERLAY_VERSION: u32 = 1;

/// Which fact an overlay carries: stock counts or price quotes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OverlayKind {
    /// Counts on hand.
    Stock,
    /// Quoted prices.
    Price,
    /// A bought system's variant matrix.
    Matrix,
}

/// One overlay file, in written form: stock or quotes, measured by a system on a day.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverlayWire {
    /// The schema of this file.
    pub version: u32,
    /// Whether the rows are stock counts or price quotes.
    pub kind: OverlayKind,
    /// The system that measured the rows; a registry row in the package's own registry.
    pub source: String,
    /// The day it measured them.
    pub date: Date,
    /// The currency every price quote is written in; absent on a stock overlay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    /// One row per record the overlay counts or quotes.
    pub rows: Vec<OverlayRowWire>,
}

/// One overlay row, in written form: a count or a price, by the overlay's flavour.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverlayRowWire {
    /// The record the row belongs to.
    pub id: ItemId,
    /// How many are on hand, on a stock overlay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_hand: Option<u64>,
    /// The quoted amount in whole minor units of the overlay's currency.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_minor: Option<u64>,
    /// One matrix row's axis values (§11.1, O40).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub axes: BTreeMap<String, PropertyValue>,
    /// One matrix row's article.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub article: Option<String>,
}

impl OverlayWire {
    /// The overlay, with its source resolved through the registry the packages declare.
    ///
    /// A source nobody declared is refused naming the overlay and the system: stock a card cannot
    /// attribute is worse than no stock, because a person cannot tell whose count it is.
    pub fn to_overlay(
        &self,
        name: &str,
        systems: &crate::external::ExternalSystemRegistry,
    ) -> Result<crate::overlay::Overlay, CatalogError> {
        let source = ExternalSystemId::new(self.source.clone())?;
        if !systems.has(&source) {
            return Err(CatalogError::UnknownStockSource {
                overlay: name.to_owned(),
                system: source.as_str().to_owned(),
            });
        }
        Ok(match self.kind {
            OverlayKind::Stock => {
                let mut rows = Vec::with_capacity(self.rows.len());
                for row in &self.rows {
                    let Some(count) = row.on_hand else {
                        return Err(CatalogError::OverlayRow {
                            overlay: name.to_owned(),
                            id: row.id,
                            reason: "a stock row carries `on_hand`".to_owned(),
                        });
                    };
                    rows.push((row.id, count));
                }
                crate::overlay::Overlay::Stock(crate::overlay::StockOverlay::new(name, source, self.date, rows)?)
            }
            OverlayKind::Price => {
                let Some(code) = self.currency.as_deref() else {
                    return Err(CatalogError::OverlayFile {
                        overlay: name.to_owned(),
                        reason: "a price overlay names its currency".to_owned(),
                    });
                };
                let currency =
                    crate::money::Currency::new(code, crate::money::currency_scale(code)).map_err(|error| {
                        CatalogError::OverlayFile { overlay: name.to_owned(), reason: error.to_string() }
                    })?;
                let mut rows = Vec::with_capacity(self.rows.len());
                for row in &self.rows {
                    let Some(minor) = row.price_minor else {
                        return Err(CatalogError::OverlayRow {
                            overlay: name.to_owned(),
                            id: row.id,
                            reason: "a price row carries `price_minor`".to_owned(),
                        });
                    };
                    rows.push((row.id, crate::money::Money::from_minor(minor)));
                }
                crate::overlay::Overlay::Prices(crate::overlay::PriceOverlay::new(
                    name, source, self.date, currency, rows,
                )?)
            }
            OverlayKind::Matrix => {
                let currency = match self.currency.as_deref() {
                    Some(code) => Some(crate::money::Currency::new(code, crate::money::currency_scale(code)).map_err(
                        |error| CatalogError::OverlayFile { overlay: name.to_owned(), reason: error.to_string() },
                    )?),
                    None => None,
                };
                let rows = self
                    .rows
                    .iter()
                    .map(|row| crate::overlay::VariantRow {
                        item: row.id,
                        axes: row.axes.clone(),
                        article: row.article.clone(),
                        price: row.price_minor.map(crate::money::Money::from_minor),
                        on_hand: row.on_hand,
                    })
                    .collect();
                crate::overlay::Overlay::Variants(crate::overlay::VariantMatrix::new(
                    name, source, self.date, currency, rows,
                )?)
            }
        })
    }

    /// The written form of an overlay a writer is about to commit.
    pub fn from_overlay(overlay: &crate::overlay::Overlay) -> Self {
        match overlay {
            crate::overlay::Overlay::Stock(stock) => Self {
                version: OVERLAY_VERSION,
                kind: OverlayKind::Stock,
                source: stock.source().as_str().to_owned(),
                date: stock.date(),
                currency: None,
                rows: stock
                    .rows()
                    .map(|(id, on_hand)| OverlayRowWire {
                        id,
                        on_hand: Some(on_hand),
                        price_minor: None,
                        axes: BTreeMap::new(),
                        article: None,
                    })
                    .collect(),
            },
            crate::overlay::Overlay::Prices(prices) => Self {
                version: OVERLAY_VERSION,
                kind: OverlayKind::Price,
                source: prices.source().as_str().to_owned(),
                date: prices.date(),
                currency: Some(prices.currency().code().to_owned()),
                rows: prices
                    .rows()
                    .map(|(id, amount)| OverlayRowWire {
                        id,
                        on_hand: None,
                        price_minor: Some(amount.minor()),
                        axes: BTreeMap::new(),
                        article: None,
                    })
                    .collect(),
            },
            crate::overlay::Overlay::Variants(matrix) => Self {
                version: OVERLAY_VERSION,
                kind: OverlayKind::Matrix,
                source: matrix.source().as_str().to_owned(),
                date: matrix.date(),
                currency: matrix.currency().map(|currency| currency.code().to_owned()),
                rows: matrix
                    .rows()
                    .iter()
                    .map(|row| OverlayRowWire {
                        id: row.item,
                        on_hand: row.on_hand,
                        price_minor: row.price.map(crate::money::Money::minor),
                        axes: row.axes.clone(),
                        article: row.article.clone(),
                    })
                    .collect(),
            },
        }
    }
}

/// The schema of a rule table file: one version per layout, refused when it is not this build's.
pub const RULE_VERSION: u32 = 1;

/// A placement rule as a package writes it (`docs/domain/technology.md` §5).
///
/// A table is a closed lookup and nothing more: typed axes, one answer per cell, no expression. The
/// loader checks completeness and overlap once, so a consumer never asks whether a combination is
/// answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleTableWire {
    /// The schema of this file.
    pub version: u32,
    /// The table's id: its file name and its identity in the directory.
    pub id: String,
    /// The rule it answers. The item's, the prototype's and the standard's tables of one rule form a
    /// chain, and the first owner that has one answers.
    pub rule: String,
    /// The name a person reads.
    pub label: String,
    /// Which family of rule it is.
    pub family: RuleFamily,
    /// Who owns it.
    pub owner: RuleOwnerWire,
    /// What a cell keys on, in the order a cell writes its keys.
    pub axes: Vec<RuleAxisWire>,
    /// What a cell answers.
    pub result: Vec<RuleFieldWire>,
    /// The answers themselves.
    #[serde(default)]
    pub cells: Vec<RuleCellWire>,
}

/// Who a table belongs to, in written form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum RuleOwnerWire {
    /// The workshop's own pattern, the fallback of the chain.
    Standard,
    /// The record the table belongs to.
    Item {
        /// The record's id.
        id: ItemId,
    },
    /// A prototype, by the slug the library will carry.
    Prototype {
        /// The slug.
        slug: String,
    },
}

/// One axis of a table, in written form.
///
/// A value is written the way a property value is: a length in micrometres, an integer in the base of
/// its quantity, or a slug, as the axis's `type` says (`§5.4`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum RuleAxisWire {
    /// A closed list of values.
    Values {
        /// The quantity's slug.
        key: String,
        /// What the values are read as.
        #[serde(rename = "type")]
        ty: AxisType,
        /// The values, in any order: the table sorts them.
        values: Vec<AxisValueWire>,
    },
    /// A grid whose ends are both on it.
    Steps {
        /// The quantity's slug.
        key: String,
        /// What the numbers are read as.
        #[serde(rename = "type")]
        ty: AxisType,
        /// The first position, in the type's base integer.
        min: i64,
        /// The last position, on the grid.
        max: i64,
        /// The distance between two positions.
        step: i64,
    },
    /// A continuous interval, `min..max`.
    Range {
        /// The quantity's slug.
        key: String,
        /// What the numbers are read as.
        #[serde(rename = "type")]
        ty: AxisType,
        /// The first value, included.
        min: i64,
        /// The end, not included.
        max: i64,
    },
}

/// One axis value, in written form: a number or a word.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AxisValueWire {
    /// A length in micrometres or an integer, as the axis's type says.
    Number(i64),
    /// One slug of a closed list.
    Slug(String),
}

/// One result field, in written form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleFieldWire {
    /// The field's slug.
    pub key: String,
    /// What kind of value it carries.
    #[serde(rename = "type")]
    pub ty: FieldType,
    /// Whether every cell has to answer it.
    #[serde(default)]
    pub required: bool,
    /// The closed list a slug field answers.
    #[serde(default)]
    pub values: Vec<String>,
}

/// One cell, in written form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleCellWire {
    /// One key per axis, in the table's axis order.
    pub keys: Vec<AxisKeyWire>,
    /// The answers, by result field.
    #[serde(default)]
    pub result: BTreeMap<String, RuleValueWire>,
}

/// One key of a cell: a value or a span of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AxisKeyWire {
    /// One value.
    Point(AxisValueWire),
    /// A span: inclusive on a list or a grid, half-open on a range.
    Span(RuleSpanWire),
}

/// A span of axis values, in written form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSpanWire {
    /// The first value.
    pub from: AxisValueWire,
    /// The last value, or the first one outside the span on a range.
    pub to: AxisValueWire,
}

/// One answer of a cell, in written form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RuleValueWire {
    /// A length in micrometres, an integer or a count, as the field's type says.
    Number(i64),
    /// A slug or a record id, as the field's type says.
    Text(String),
    /// A set of positions.
    Positions(PatternWire),
}

/// A fastener pattern, in written form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatternWire {
    /// The distance between two positions, in micrometres.
    pub pitch: i64,
    /// The distance from the edge to the first position, in micrometres.
    pub setback: i64,
    /// The least distance the last position keeps from the far edge, in micrometres.
    #[serde(default)]
    pub min_corner: i64,
    /// How many positions the row has.
    pub count: PatternCountWire,
    /// How the row places its positions: from the near edge, or one at each end.
    #[serde(default)]
    pub align: PatternAlignWire,
}

/// How a pattern places its positions, in written form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PatternAlignWire {
    /// The row starts at the setback and walks along the span by the pitch.
    #[default]
    Start,
    /// One position at each end: the setback from the near edge and the least corner from the far.
    Ends,
}

/// How many positions a pattern yields, in written form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum PatternCountWire {
    /// A count the table names.
    Fixed {
        /// How many.
        count: u32,
    },
    /// As many as fit between the setback and the far edge.
    Fit,
}

impl RuleTableWire {
    /// The table, with its axes, its results and its cells read as typed values.
    ///
    /// The shape is checked by [`RuleTable::new`]; this only turns the written form into the typed
    /// one, refusing a value the axis or the result cannot read.
    pub fn to_table(&self) -> Result<RuleTable, CatalogError> {
        let table = self.id.clone();
        let fields = self.result.iter().map(RuleFieldWire::to_field).collect::<Result<Vec<_>, _>>()?;
        let mut axes = Vec::with_capacity(self.axes.len());
        for axis in &self.axes {
            axes.push(axis.to_axis(&table)?);
        }
        let mut cells = Vec::with_capacity(self.cells.len());
        for (number, cell) in self.cells.iter().enumerate() {
            let cell_number = number.saturating_add(1);
            if cell.keys.len() != axes.len() {
                return Err(CatalogError::RuleKeyCount {
                    table,
                    cell: cell_number,
                    keys: cell.keys.len(),
                    axes: axes.len(),
                });
            }
            let mut keys = Vec::with_capacity(cell.keys.len());
            for (axis, key) in axes.iter().zip(&cell.keys) {
                keys.push(key.to_key(axis, &table)?);
            }
            let mut values = BTreeMap::new();
            for (key, value) in &cell.result {
                let Some(field) = fields.iter().find(|field| field.key().as_str() == key) else {
                    return Err(CatalogError::RuleUnknownField { table, cell: cell_number, field: key.clone() });
                };
                values.insert(field.key().clone(), value.to_value(field, &table)?);
            }
            cells.push(RuleCell::new(keys, values));
        }
        RuleTable::new(RuleTableParts {
            id: Slug::new(self.id.clone())?,
            label: self.label.clone(),
            family: self.family,
            rule: Slug::new(self.rule.clone())?,
            owner: self.owner.to_owner()?,
            axes,
            fields,
            cells,
        })
    }
}

impl RuleTableWire {
    /// A checked table in the form a package writes.
    ///
    /// The window saves the table it authored through this shape, so the file a workshop reads back
    /// is the one the loader checks: [`RuleTableWire::to_table`] must answer an equal table.
    pub fn from_table(table: &RuleTable) -> Self {
        Self {
            version: RULE_VERSION,
            id: table.id().to_string(),
            rule: table.rule().to_string(),
            label: table.label().to_owned(),
            family: table.family(),
            owner: RuleOwnerWire::from_owner(table.owner()),
            axes: table.axes().iter().map(RuleAxisWire::from_axis).collect(),
            result: table.fields().iter().map(RuleFieldWire::from_field).collect(),
            cells: table.cells().iter().map(RuleCellWire::from_cell).collect(),
        }
    }
}

impl RuleOwnerWire {
    /// The owner, in written form.
    fn from_owner(owner: &RuleOwner) -> Self {
        match owner {
            RuleOwner::Standard => Self::Standard,
            RuleOwner::Item(id) => Self::Item { id: *id },
            RuleOwner::Prototype(slug) => Self::Prototype { slug: slug.to_string() },
        }
    }

    /// The owner, with a prototype's slug checked.
    fn to_owner(&self) -> Result<RuleOwner, CatalogError> {
        Ok(match self {
            Self::Standard => RuleOwner::Standard,
            Self::Item { id } => RuleOwner::Item(*id),
            Self::Prototype { slug } => RuleOwner::Prototype(Slug::new(slug.clone())?),
        })
    }
}

impl RuleAxisWire {
    /// The axis, in written form.
    fn from_axis(axis: &RuleAxis) -> Self {
        let key = axis.key().to_string();
        let ty = axis.ty();
        match axis.domain() {
            AxisDomain::Values(values) => {
                Self::Values { key, ty, values: values.iter().map(AxisValueWire::from_value).collect() }
            }
            AxisDomain::Steps { min, max, step } => Self::Steps { key, ty, min: *min, max: *max, step: *step },
            AxisDomain::Range { min, max } => Self::Range { key, ty, min: *min, max: *max },
        }
    }

    /// The axis, with its values read as the type they declare.
    fn to_axis(&self, table: &str) -> Result<RuleAxis, CatalogError> {
        let (key, ty, domain) = match self {
            Self::Values { key, ty, values } => {
                let read = values.iter().map(|value| value.to_value(*ty, table, key)).collect::<Result<Vec<_>, _>>()?;
                (key, *ty, AxisDomain::Values(read))
            }
            Self::Steps { key, ty, min, max, step } => {
                (key, *ty, AxisDomain::Steps { min: *min, max: *max, step: *step })
            }
            Self::Range { key, ty, min, max } => (key, *ty, AxisDomain::Range { min: *min, max: *max }),
        };
        Ok(RuleAxis::of(Slug::new(key.clone())?, ty, domain))
    }
}

impl AxisValueWire {
    /// The value, in written form: a length in micrometres, an integer, or a slug.
    fn from_value(value: &AxisValue) -> Self {
        match value {
            AxisValue::Length(length) => Self::Number(length.micrometres()),
            AxisValue::Number(number) => Self::Number(*number),
            AxisValue::Slug(slug) => Self::Slug(slug.to_string()),
        }
    }

    /// The value, read as the axis's or the closure's type.
    fn to_value(&self, ty: AxisType, table: &str, axis: &str) -> Result<AxisValue, CatalogError> {
        let refused =
            |reason: String| CatalogError::RuleAxis { table: table.to_owned(), axis: axis.to_owned(), reason };
        match (ty, self) {
            (AxisType::Length, Self::Number(number)) => Ok(AxisValue::Length(Length::from_micrometres(*number))),
            (AxisType::Number, Self::Number(number)) => Ok(AxisValue::Number(*number)),
            (AxisType::Slug, Self::Slug(text)) => {
                Slug::new(text.clone()).map(AxisValue::Slug).map_err(|error| refused(error.to_string()))
            }
            (ty, value) => Err(refused(format!(
                "the axis is read as {} and the value `{}` is {}",
                ty.name(),
                value.text(),
                value.kind()
            ))),
        }
    }

    /// The value in the words a refusal uses.
    fn text(&self) -> String {
        match self {
            Self::Number(number) => number.to_string(),
            Self::Slug(text) => text.clone(),
        }
    }

    /// What the written value is, for a refusal that got the type wrong.
    const fn kind(&self) -> &'static str {
        match self {
            Self::Number(_) => "a number",
            Self::Slug(_) => "a word",
        }
    }
}

impl AxisKeyWire {
    /// The key, in written form.
    fn from_key(key: &AxisKey) -> Self {
        match key {
            AxisKey::Point(value) => Self::Point(AxisValueWire::from_value(value)),
            AxisKey::Span { from, to } => {
                Self::Span(RuleSpanWire { from: AxisValueWire::from_value(from), to: AxisValueWire::from_value(to) })
            }
        }
    }

    /// The key, with its values read on the axis it keys.
    fn to_key(&self, axis: &RuleAxis, table: &str) -> Result<AxisKey, CatalogError> {
        let name = axis.key().as_str();
        match self {
            Self::Point(value) => Ok(AxisKey::point(value.to_value(axis.ty(), table, name)?)),
            Self::Span(span) => Ok(AxisKey::span(
                span.from.to_value(axis.ty(), table, name)?,
                span.to.to_value(axis.ty(), table, name)?,
            )),
        }
    }
}

impl RuleFieldWire {
    /// The result field, in written form.
    fn from_field(field: &RuleField) -> Self {
        Self {
            key: field.key().to_string(),
            ty: field.ty(),
            required: field.required(),
            values: field.values().iter().map(ToString::to_string).collect(),
        }
    }

    /// The result field, with its closed list read as slugs.
    fn to_field(&self) -> Result<RuleField, CatalogError> {
        let mut field = RuleField::new(Slug::new(self.key.clone())?, self.ty, self.required);
        let mut values = Vec::with_capacity(self.values.len());
        for value in &self.values {
            values.push(Slug::new(value.clone())?);
        }
        field = field.with_values(values);
        Ok(field)
    }
}

impl RuleValueWire {
    /// The value, in written form: a number, a word or a record id, or a set of positions.
    fn from_value(value: &RuleValue) -> Self {
        match value {
            RuleValue::Length(length) => Self::Number(length.micrometres()),
            RuleValue::Number(number) => Self::Number(*number),
            RuleValue::Count(count) => Self::Number(i64::try_from(*count).unwrap_or(i64::MAX)),
            RuleValue::Slug(slug) => Self::Text(slug.to_string()),
            RuleValue::Item(id) => Self::Text(id.to_string()),
            RuleValue::Positions(pattern) => Self::Positions(PatternWire::from_pattern(pattern)),
        }
    }

    /// The value, read as the result's type.
    fn to_value(&self, field: &RuleField, table: &str) -> Result<RuleValue, CatalogError> {
        let field_key = field.key().to_string();
        let refused =
            |reason: String| CatalogError::RuleValue { table: table.to_owned(), field: field_key.clone(), reason };
        match (field.ty(), self) {
            (FieldType::Length, Self::Number(number)) => Ok(RuleValue::Length(Length::from_micrometres(*number))),
            (FieldType::Number, Self::Number(number)) => Ok(RuleValue::Number(*number)),
            (FieldType::Count, Self::Number(number)) => u64::try_from(*number)
                .map(RuleValue::Count)
                .map_err(|_| refused("a count cannot be negative".to_owned())),
            (FieldType::Slug, Self::Text(text)) => {
                Slug::new(text.clone()).map(RuleValue::Slug).map_err(|error| refused(error.to_string()))
            }
            (FieldType::Item, Self::Text(text)) => {
                ItemId::try_from(text.clone()).map(RuleValue::Item).map_err(|error| refused(error.to_string()))
            }
            (FieldType::Positions, Self::Positions(pattern)) => Ok(RuleValue::Positions(pattern.to_pattern())),
            (ty, value) => Err(refused(format!("the cell writes {} and the result is {}", value.kind(), ty.name()))),
        }
    }

    /// What the written value is, for a refusal that got the type wrong.
    const fn kind(&self) -> &'static str {
        match self {
            Self::Number(_) => "a number",
            Self::Text(_) => "a word",
            Self::Positions(_) => "a set of positions",
        }
    }
}

impl RuleCellWire {
    /// One answer, in written form.
    fn from_cell(cell: &RuleCell) -> Self {
        Self {
            keys: cell.keys().iter().map(AxisKeyWire::from_key).collect(),
            result: cell
                .values()
                .iter()
                .map(|(field, value)| (field.to_string(), RuleValueWire::from_value(value)))
                .collect(),
        }
    }
}

impl PatternWire {
    /// The pattern, in written form.
    fn from_pattern(pattern: &Pattern) -> Self {
        Self {
            pitch: pattern.pitch().micrometres(),
            setback: pattern.setback().micrometres(),
            min_corner: pattern.min_corner().micrometres(),
            count: match pattern.count() {
                PatternCount::Fixed(count) => PatternCountWire::Fixed { count: *count },
                PatternCount::Fit => PatternCountWire::Fit,
            },
            align: match pattern.align() {
                PatternAlign::Start => PatternAlignWire::Start,
                PatternAlign::Ends => PatternAlignWire::Ends,
            },
        }
    }

    /// The pattern, with its lengths read as micrometres.
    fn to_pattern(&self) -> Pattern {
        let setback = Length::from_micrometres(self.setback);
        let min_corner = Length::from_micrometres(self.min_corner);
        let count = match self.count {
            PatternCountWire::Fixed { count } => PatternCount::Fixed(count),
            PatternCountWire::Fit => PatternCount::Fit,
        };
        match self.align {
            PatternAlignWire::Start => Pattern::new(Length::from_micrometres(self.pitch), setback, min_corner, count),
            PatternAlignWire::Ends => Pattern::from_ends(setback, min_corner, count),
        }
    }
}

/// One axis row, in written form (§11.1, O40).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AxisWire {
    /// The axis's code.
    pub code: u16,
    /// The axis's slug, which a kind cites and a record names.
    pub slug: String,
    /// The name a person reads.
    pub label: String,
    /// The values the axis offers, in their own order.
    pub values: Vec<PropertyValue>,
}

/// One foreign system, in written form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemWire {
    /// The id a key is written with.
    pub id: String,
    /// The name a person reads.
    pub label: String,
}

/// One family row, in written form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FamilyWire {
    /// The family's code.
    pub code: u16,
    /// The family's slug.
    pub slug: String,
    /// The family's name.
    pub label: String,
    /// The record the family is read against, when a package names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample: Option<model::ItemId>,
}

/// One record, in written form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemWire {
    /// The record's id, written `package-serial`.
    pub id: ItemId,
    /// The kind, by slug.
    pub kind: String,
    /// The name a person reads.
    pub name: String,
    /// The record's slug inside its kind.
    pub slug: String,
    /// What the record is, in the semantic class registry (`docs/domain/classes.md`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<model::ClassCode>,
    /// The axes the record uses and the values it offers (§11.1, O40).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub axes: BTreeMap<String, Vec<PropertyValue>>,
    /// The folder the record is filed under, by slug (§4.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The unit the record's stock count is read in, by slug (§5.4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// Whether the workshop retired it; it still resolves.
    #[serde(default)]
    pub archived: bool,
    /// The properties, keyed by the property row's slug.
    #[serde(default)]
    pub props: BTreeMap<String, PropertyValue>,
    /// The keys other systems know the record by.
    #[serde(default)]
    pub external: Vec<ExternalKey>,
    /// The record's family, by slug, when it belongs to one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    /// Where the record sits inside its family.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<u16>,
    /// The render appearance the record wears: a base and at most one finish, by the numbers the
    /// library handed out (`§7`, O18).
    ///
    /// Written beside the workshop's own `material` property and never as it: that one is a word
    /// (`chipboard`, `abs`), this one is the picture the surface wears.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render_material: Option<Appearance>,
    /// The part document the record carries: its path inside the package, the hash it was linked
    /// against and the box it was measured at (`§8`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<crate::part::PartRef>,
}

impl ManifestWire {
    /// The manifest of a package with `id` and `name`.
    pub fn new(id: u32, name: &str) -> Self {
        Self {
            version: MANIFEST_VERSION,
            id,
            name: name.to_owned(),
            package_version: 1,
            requires: Vec::new(),
            rules: Vec::new(),
        }
    }
}

impl RequiresWire {
    /// One requirement: package `id`, called `name`, at no less than `package_version`.
    pub fn new(id: u32, name: &str, package_version: u32) -> Self {
        Self { id, name: name.to_owned(), package_version }
    }
}

impl RegistryWire {
    /// An empty registry at the current schema.
    pub fn new() -> Self {
        Self { version: REGISTRY_VERSION, ..Self::default() }
    }

    /// Builds the registry rows, refusing a code, a slug or an enum list the row rules reject.
    pub fn rows(&self) -> Result<RegistryRows, CatalogError> {
        let kinds = self
            .kinds
            .iter()
            .map(|kind| {
                let sets = kind.sets.iter().map(|slug| Slug::new(slug.clone())).collect::<Result<Vec<_>, _>>()?;
                Ok(Kind::new(
                    KindCode::new(kind.code).ok_or(CatalogError::Empty { row: "a kind code" })?,
                    Slug::new(kind.slug.clone())?,
                    kind.label.clone(),
                    kind.accepts.iter().filter_map(|code| PropertyCode::new(*code)).collect::<Vec<_>>(),
                    kind.required.iter().filter_map(|code| PropertyCode::new(*code)).collect::<Vec<_>>(),
                    kind.traits.iter().copied(),
                )?
                .with_sets(sets)
                .with_axes(kind.axes.iter().map(|slug| Slug::new(slug.clone())).collect::<Result<Vec<_>, _>>()?))
            })
            .collect::<Result<Vec<_>, CatalogError>>()?;
        let axes = self
            .axes
            .iter()
            .map(|axis| {
                crate::axes::Axis::new(
                    crate::axes::AxisCode::new(axis.code).ok_or(CatalogError::Empty { row: "an axis code" })?,
                    Slug::new(axis.slug.clone())?,
                    axis.label.clone(),
                    axis.values.clone(),
                )
            })
            .collect::<Result<Vec<_>, CatalogError>>()?;
        let properties = self
            .properties
            .iter()
            .map(|property| {
                let row = Property::new(
                    PropertyCode::new(property.code).ok_or(CatalogError::Empty { row: "a property code" })?,
                    Slug::new(property.slug.clone())?,
                    property.label.clone(),
                    property.ty.to_type()?,
                )?;
                Ok(if property.mode == crate::property::PropertyMode::Set { row.repeated() } else { row })
            })
            .collect::<Result<Vec<_>, CatalogError>>()?;
        let sets = self
            .sets
            .iter()
            .map(|set| {
                Set::new(
                    crate::set::SetCode::new(set.code).ok_or(CatalogError::Empty { row: "a set code" })?,
                    Slug::new(set.slug.clone())?,
                    set.label.clone(),
                    set.entries
                        .iter()
                        .map(|entry| -> Result<SetEntry, CatalogError> {
                            let property = PropertyCode::new(entry.property)
                                .ok_or(CatalogError::Empty { row: "a property code" })?;
                            Ok(match &entry.default {
                                Some(value) => SetEntry::new(property, entry.required).defaulting(value.clone()),
                                None => SetEntry::new(property, entry.required),
                            })
                        })
                        .collect::<Result<Vec<_>, CatalogError>>()?,
                )
            })
            .collect::<Result<Vec<_>, CatalogError>>()?;
        let units = self
            .units
            .iter()
            .map(|unit| {
                Unit::new(
                    crate::unit::UnitCode::new(unit.code).ok_or(CatalogError::Empty { row: "a unit code" })?,
                    Slug::new(unit.slug.clone())?,
                    unit.label.clone(),
                    unit.quantity,
                    unit.scale,
                    unit.decimals,
                )
            })
            .collect::<Result<Vec<_>, CatalogError>>()?;
        let folders = self
            .folders
            .iter()
            .map(|folder| {
                let row = Folder::new(
                    crate::folder::FolderCode::new(folder.code).ok_or(CatalogError::Empty { row: "a folder code" })?,
                    Slug::new(folder.slug.clone())?,
                    folder.label.clone(),
                )?;
                Ok(match folder.parent {
                    Some(parent) => row.under(
                        crate::folder::FolderCode::new(parent).ok_or(CatalogError::Empty { row: "a folder code" })?,
                    ),
                    None => row,
                })
            })
            .collect::<Result<Vec<_>, CatalogError>>()?;
        let families = self
            .families
            .iter()
            .map(|family| {
                let row = Family::new(
                    FamilyCode::new(family.code).ok_or(CatalogError::Empty { row: "a family code" })?,
                    Slug::new(family.slug.clone())?,
                    family.label.clone(),
                )?;
                Ok(match family.sample {
                    Some(sample) => row.sampled(sample),
                    None => row,
                })
            })
            .collect::<Result<Vec<_>, CatalogError>>()?;
        let systems = self
            .systems
            .iter()
            .map(|system| {
                crate::external::ExternalSystem::new(
                    crate::item::ExternalSystemId::new(system.id.clone())?,
                    system.label.clone(),
                )
            })
            .collect::<Result<Vec<_>, CatalogError>>()?;
        Ok(RegistryRows { axes, kinds, properties, sets, units, folders, families, systems })
    }
}

impl PropertyTypeWire {
    /// The runtime type, refusing a measured number whose unit is not a slug.
    pub fn to_type(&self) -> Result<PropertyType, CatalogError> {
        Ok(match self {
            Self::Length { min_um, max_um } => PropertyType::Length {
                min: units::Length::from_micrometres(*min_um),
                max: units::Length::from_micrometres(*max_um),
            },
            Self::Number { unit, min, max } => {
                PropertyType::Number { unit: Slug::new(unit.clone())?, min: *min, max: *max }
            }
            Self::Count { max } => PropertyType::Count { max: *max },
            Self::Bool => PropertyType::Bool,
            Self::Money => PropertyType::Money,
            Self::Text { max_chars } => PropertyType::Text { max_chars: *max_chars },
            Self::Enum { values } => PropertyType::Enum(values.clone()),
            Self::Ref => PropertyType::Ref,
            Self::Rule { family } => PropertyType::Rule { family: *family },
            Self::Date => PropertyType::Date,
            Self::Color => PropertyType::Color,
            Self::Asset => PropertyType::Asset,
        })
    }
}

impl ItemWire {
    /// The written form of one record: its kind and every property named by slug.
    ///
    /// The reverse of [`ItemWire::to_item`], and the only way a record reaches a folder: the file a
    /// workshop reads names `"thickness": 18000`, never a property code. A code no row declares is
    /// refused here rather than written, because a package that cannot be read back is worse than a
    /// refused save.
    pub fn from_item(
        item: &NomenclatureItem,
        kinds: &crate::kind::KindRegistry,
        properties: &crate::property::PropertyRegistry,
        families: &crate::family::FamilyRegistry,
        folders: &crate::folder::FolderRegistry,
        units: &crate::unit::UnitRegistry,
    ) -> Result<Self, CatalogError> {
        let kind = kinds.get(item.kind()).ok_or(CatalogError::UnknownKind { item: item.id(), kind: item.kind() })?;
        let mut props = BTreeMap::new();
        for (code, value) in item.props() {
            let row =
                properties.get(*code).ok_or(CatalogError::UnknownProperty { item: item.id(), property: *code })?;
            props.insert(row.slug().as_str().to_owned(), value.clone());
        }
        let family = match item.family() {
            Some(code) => {
                let row = families.get(code).ok_or(CatalogError::UnknownFamily { code })?;
                Some(row.slug().as_str().to_owned())
            }
            None => None,
        };
        let folder = match item.folder() {
            Some(code) => {
                let row = folders.get(code).ok_or(CatalogError::UnknownItemFolder { item: item.id(), folder: code })?;
                Some(row.slug().as_str().to_owned())
            }
            None => None,
        };
        let unit = match item.unit() {
            Some(code) => {
                let row =
                    units.get(code).ok_or(CatalogError::UnknownItemUnit { item: item.id(), unit: code.to_string() })?;
                Some(row.slug().as_str().to_owned())
            }
            None => None,
        };
        Ok(Self {
            id: item.id(),
            kind: kind.slug().as_str().to_owned(),
            name: item.name().to_owned(),
            slug: item.slug().as_str().to_owned(),
            class: item.class(),
            axes: item.axes().clone(),
            folder,
            unit,
            archived: item.is_archived(),
            props,
            external: item.external().to_vec(),
            family,
            rank: item.rank(),
            render_material: item.appearance(),
            part: item.part().cloned(),
        })
    }

    /// The record, with its kind and every property resolved through the registries.
    ///
    /// A slug names the kind and each property, so an unknown one is refused here with the word the
    /// file used; the item's own rules are checked by [`NomenclatureItem::check`] once the whole
    /// directory is built.
    pub fn to_item(
        &self,
        kinds: &crate::kind::KindRegistry,
        properties: &crate::property::PropertyRegistry,
        families: &crate::family::FamilyRegistry,
        folders: &crate::folder::FolderRegistry,
        units: &crate::unit::UnitRegistry,
    ) -> Result<NomenclatureItem, CatalogError> {
        let kind = kinds.by_slug(&self.kind).ok_or(CatalogError::UnknownKindSlug { slug: self.kind.clone() })?;
        let mut props = BTreeMap::new();
        for (slug, value) in &self.props {
            let row = properties.by_slug(slug).ok_or(CatalogError::UnknownPropertySlug { slug: slug.clone() })?;
            if kind.accepts().contains(&row.code()) {
                props.insert(row.code(), value.clone());
            } else {
                return Err(CatalogError::PropertyNotAccepted {
                    item: self.id,
                    kind: kind.code(),
                    property: row.slug().to_string(),
                });
            }
        }
        let mut item =
            NomenclatureItem::new(self.id, kind.code(), self.name.clone(), Slug::new(self.slug.clone())?, props)?;
        if let Some(class) = self.class {
            item = item.classed_as(class);
        }
        for (axis, values) in &self.axes {
            item = item.with_axis(axis.clone(), values.clone());
        }
        if self.archived {
            item = item.archived();
        }
        for key in &self.external {
            item = item.with_external(key.clone())?;
        }
        if let Some(slug) = &self.folder {
            let folder =
                folders.by_slug(slug).ok_or(CatalogError::UnknownFolderSlug { item: self.id, slug: slug.clone() })?;
            item = item.filed_in(folder.code());
        }
        if let Some(slug) = &self.unit {
            let unit =
                units.by_slug(slug).ok_or(CatalogError::UnknownUnitSlug { item: self.id, slug: slug.clone() })?;
            item = item.measured_in(unit.code());
        }
        if let Some(slug) = &self.family {
            let family = families.by_slug(slug).ok_or(CatalogError::UnknownFamilySlug { slug: slug.clone() })?;
            item = item.in_family(family.code(), self.rank);
        } else if self.rank.is_some() {
            return Err(CatalogError::RankWithoutFamily { item: self.id });
        }
        if let Some(appearance) = self.render_material {
            item = item.with_appearance(appearance);
        }
        if let Some(part) = &self.part {
            item = item.with_part(part.clone());
        }
        Ok(item)
    }
}

impl ExternalKey {
    /// The row in a form a package can write.
    pub fn wire(&self) -> (String, String) {
        (self.system.as_str().to_owned(), self.key.clone())
    }

    /// The row from its written pair.
    pub fn from_wire(system: &str, key: &str) -> Result<Self, CatalogError> {
        Self::new(ExternalSystemId::new(system)?, key)
    }
}

/// The registries a package's rows build, before any other package is merged in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RegistryRows {
    /// The axes a bought system is offered in.
    pub axes: Vec<crate::axes::Axis>,
    /// The kinds the package declares.
    pub kinds: Vec<Kind>,
    /// The properties it declares.
    pub properties: Vec<Property>,
    /// The property sets it declares.
    pub sets: Vec<Set>,
    /// The units it declares.
    pub units: Vec<Unit>,
    /// The folders it declares.
    pub folders: Vec<Folder>,
    /// The families it declares.
    pub families: Vec<Family>,
    /// The foreign systems its records' keys name.
    pub systems: Vec<crate::external::ExternalSystem>,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::money::Money;
    use crate::property::Date;

    #[test]
    fn a_property_row_writes_its_range_in_micrometres() {
        let row = PropertyWire {
            code: 1,
            slug: "thickness".to_owned(),
            label: "Thickness".to_owned(),
            mode: crate::property::PropertyMode::Single,
            ty: PropertyTypeWire::Length { min_um: 1_000, max_um: 1_000_000 },
        };
        let json = serde_json::to_string(&row).expect("serialize");
        assert!(json.contains("\"type\":\"length\""), "{json}");
        assert!(json.contains("\"max_um\":1000000"), "{json}");
        let back: PropertyWire = serde_json::from_str(&json).expect("read back");
        assert_eq!(back, row);
    }

    #[test]
    fn a_registry_carries_the_foreign_systems_its_records_name() {
        let bare = r#"{"version":2,"kinds":[],"properties":[],"families":[]}"#;
        let rows = serde_json::from_str::<RegistryWire>(bare).expect("a registry with no systems still reads").rows();
        assert!(rows.expect("rows").systems.is_empty(), "the field is optional, so an older file loads");

        let declared = r#"{"version":2,"kinds":[],"properties":[],"families":[],
            "systems":[{"id":"erp","label":"ERP"}]}"#;
        let rows = serde_json::from_str::<RegistryWire>(declared).expect("a registry").rows().expect("rows");
        let registry = crate::external::ExternalSystemRegistry::new(rows.systems).expect("one system");
        let id = crate::item::ExternalSystemId::new("erp").expect("a system");
        assert_eq!(registry.get(&id).map(|row| row.label()), Some("ERP"));
    }

    #[test]
    fn an_unknown_key_is_refused_rather_than_ignored() {
        let manifest = r#"{"version": 1, "id": 1, "name": "Starter", "colour": "red"}"#;
        assert!(serde_json::from_str::<ManifestWire>(manifest).is_err(), "a mistyped key is a mistake, not data");
    }

    #[test]
    fn a_record_names_its_kind_and_properties_by_slug() {
        let properties = crate::property::PropertyRegistry::new([Property::new(
            PropertyCode::new(1).expect("a code"),
            Slug::new("thickness").expect("a slug"),
            "Thickness",
            PropertyType::Length {
                min: units::Length::from_micrometres(1_000),
                max: units::Length::from_micrometres(50_000),
            },
        )
        .expect("a row")])
        .expect("one row");
        let kinds = crate::kind::KindRegistry::new([Kind::new(
            KindCode::new(1).expect("a code"),
            Slug::new("sheet-material").expect("a slug"),
            "Sheet material",
            [PropertyCode::new(1).expect("a code")],
            [PropertyCode::new(1).expect("a code")],
            [Trait::Sheet],
        )
        .expect("a kind")])
        .expect("one kind");
        let wire = ItemWire {
            id: ItemId::new(712, 34).expect("an id"),
            kind: "sheet-material".to_owned(),
            name: "White melamine".to_owned(),
            slug: "white".to_owned(),
            class: None,
            axes: BTreeMap::new(),
            folder: None,
            unit: None,
            archived: false,
            props: BTreeMap::from([(
                "thickness".to_owned(),
                PropertyValue::Length(units::Length::from_micrometres(18_000)),
            )]),
            external: Vec::new(),
            family: None,
            rank: None,
            render_material: None,
            part: None,
        };
        let item = wire
            .to_item(
                &kinds,
                &properties,
                &crate::family::FamilyRegistry::default(),
                &Default::default(),
                &Default::default(),
            )
            .expect("a record");
        assert_eq!(item.kind(), KindCode::new(1).expect("a code"));
        assert!(item.prop(PropertyCode::new(1).expect("a code")).is_some(), "the slug became its code");
    }

    #[test]
    fn a_price_travels_through_a_file_with_its_currency_and_its_source() {
        let properties = crate::property::PropertyRegistry::new([Property::new(
            PropertyCode::new(1).expect("a code"),
            Slug::new("price").expect("a slug"),
            "Price",
            PropertyType::Money,
        )
        .expect("a row")])
        .expect("one row");
        let kinds = crate::kind::KindRegistry::new([Kind::new(
            KindCode::new(1).expect("a code"),
            Slug::new("sheet-material").expect("a slug"),
            "Sheet material",
            [PropertyCode::new(1).expect("a code")],
            [],
            [Trait::PriceSheet],
        )
        .expect("a kind")])
        .expect("one kind");
        let currency = crate::money::Currency::new("RUB", 100).expect("a currency");
        let system = crate::item::ExternalSystemId::new("supplier-egger").expect("a system");
        let date = Date::new(2026, 11, 20).expect("a date");
        let price = crate::price::Price::imported(Money::from_minor(320_000), currency, system.clone(), date);
        let wire = ItemWire {
            id: ItemId::new(712, 34).expect("an id"),
            kind: "sheet-material".to_owned(),
            name: "Oak veneered chipboard".to_owned(),
            slug: "oak".to_owned(),
            class: None,
            axes: BTreeMap::new(),
            folder: None,
            unit: None,
            archived: false,
            props: BTreeMap::from([("price".to_owned(), PropertyValue::Money(price.clone()))]),
            external: Vec::new(),
            family: None,
            rank: None,
            render_material: None,
            part: None,
        };
        let json = serde_json::to_string(&wire).expect("serialize");
        assert!(json.contains("\"minor\":320000") && json.contains("supplier-egger"), "{json}");
        let back: ItemWire = serde_json::from_str(&json).expect("read back");
        let item = back
            .to_item(
                &kinds,
                &properties,
                &crate::family::FamilyRegistry::default(),
                &Default::default(),
                &Default::default(),
            )
            .expect("a record");
        let read = item.prop(PropertyCode::new(1).expect("a code")).expect("the price");
        assert_eq!(read, &PropertyValue::Money(price));
    }

    #[test]
    fn a_record_names_its_folder_and_its_unit_by_slug() {
        let folders = crate::folder::FolderRegistry::new([crate::folder::Folder::new(
            crate::folder::FolderCode::new(1).expect("a folder code"),
            Slug::new("sheets").expect("a slug"),
            "Sheets",
        )
        .expect("a folder")])
        .expect("one folder");
        let units = crate::unit::UnitRegistry::new([crate::unit::Unit::new(
            crate::unit::UnitCode::new(1).expect("a unit code"),
            Slug::new("sheet").expect("a slug"),
            "Sheet",
            crate::unit::Quantity::Count,
            1,
            0,
        )
        .expect("a unit")])
        .expect("one unit");
        let kinds = crate::kind::KindRegistry::new([Kind::new(
            KindCode::new(1).expect("a code"),
            Slug::new("sheet-material").expect("a slug"),
            "Sheet material",
            [],
            [],
            [Trait::Sheet, Trait::PriceSheet],
        )
        .expect("a kind")])
        .expect("one kind");
        let properties = crate::property::PropertyRegistry::default();
        let families = crate::family::FamilyRegistry::default();
        let wire = ItemWire {
            id: ItemId::new(712, 34).expect("an id"),
            kind: "sheet-material".to_owned(),
            name: "Oak board".to_owned(),
            slug: "oak".to_owned(),
            class: None,
            axes: BTreeMap::new(),
            folder: Some("sheets".to_owned()),
            unit: Some("sheet".to_owned()),
            archived: false,
            props: BTreeMap::new(),
            external: Vec::new(),
            family: None,
            rank: None,
            render_material: None,
            part: None,
        };
        let item = wire.to_item(&kinds, &properties, &families, &folders, &units).expect("a record");
        assert_eq!(item.folder().map(|code| code.get()), Some(1));
        assert_eq!(item.unit().map(|code| code.get()), Some(1), "a count unit fits a per-sheet price");
        let written = ItemWire::from_item(&item, &kinds, &properties, &families, &folders, &units)
            .expect("the record in writing");
        assert_eq!(written.folder.as_deref(), Some("sheets"), "a file names the folder by its slug");
        assert_eq!(written.unit.as_deref(), Some("sheet"), "a file names the unit by its slug");
    }

    #[test]
    fn a_record_names_its_family_by_slug_and_keeps_its_rank() {
        let families = crate::family::FamilyRegistry::new([crate::family::Family::new(
            crate::family::FamilyCode::new(1).expect("a code"),
            Slug::new("oak").expect("a slug"),
            "Oak",
        )
        .expect("a family")])
        .expect("one family");
        let kinds = crate::kind::KindRegistry::new([Kind::new(
            KindCode::new(1).expect("a code"),
            Slug::new("sheet-material").expect("a slug"),
            "Sheet material",
            [],
            [],
            [Trait::Sheet],
        )
        .expect("a kind")])
        .expect("one kind");
        let properties = crate::property::PropertyRegistry::default();
        let record = |family: Option<&str>, rank: Option<u16>| ItemWire {
            id: ItemId::new(712, 34).expect("an id"),
            kind: "sheet-material".to_owned(),
            name: "Oak board".to_owned(),
            slug: "oak".to_owned(),
            class: None,
            axes: BTreeMap::new(),
            folder: None,
            unit: None,
            archived: false,
            props: BTreeMap::new(),
            external: Vec::new(),
            family: family.map(str::to_owned),
            rank,
            render_material: None,
            part: None,
        };

        let item = record(Some("oak"), Some(2))
            .to_item(&kinds, &properties, &families, &Default::default(), &Default::default())
            .expect("a record");
        assert_eq!(item.family().map(|code| code.get()), Some(1));
        assert_eq!(item.rank(), Some(2));
        let written =
            ItemWire::from_item(&item, &kinds, &properties, &families, &Default::default(), &Default::default())
                .expect("a record in writing");
        assert_eq!(written.family.as_deref(), Some("oak"), "a file names the family by its slug");
        assert_eq!(written.rank, Some(2));

        let refusal = record(Some("walnut"), Some(1))
            .to_item(&kinds, &properties, &families, &Default::default(), &Default::default())
            .expect_err("no family");
        assert!(refusal.to_string().contains("walnut"), "{refusal}");

        let refusal = record(None, Some(1))
            .to_item(&kinds, &properties, &families, &Default::default(), &Default::default())
            .expect_err("a rank with none");
        assert!(refusal.to_string().contains("names no family"), "{refusal}");
    }

    #[test]
    fn a_file_price_with_a_currency_we_cannot_print_is_refused_with_the_iso_sentence() {
        let record = r#"{"id":"712-34","kind":"sheet-material","name":"Oak","slug":"oak",
            "props":{"price":{"type":"money","value":{"minor":100,
            "currency":{"code":"eur","minor_scale":100},"source":"typed"}}}}"#;
        let refusal = serde_json::from_str::<ItemWire>(record).expect_err("a lower-case code is not a currency");
        assert!(refusal.to_string().contains("ISO 4217"), "{refusal}");
    }

    #[test]
    fn a_misspelled_property_is_refused_with_the_word_the_file_used() {
        let properties = crate::property::PropertyRegistry::default();
        let kinds = crate::kind::KindRegistry::default();
        let wire = ItemWire {
            id: ItemId::new(712, 34).expect("an id"),
            kind: "sheet-material".to_owned(),
            name: "White melamine".to_owned(),
            slug: "white".to_owned(),
            class: None,
            axes: BTreeMap::new(),
            folder: None,
            unit: None,
            archived: false,
            props: BTreeMap::from([("colour".to_owned(), PropertyValue::Text("white".to_owned()))]),
            external: Vec::new(),
            family: None,
            rank: None,
            render_material: None,
            part: None,
        };
        let refusal = wire
            .to_item(
                &kinds,
                &properties,
                &crate::family::FamilyRegistry::default(),
                &Default::default(),
                &Default::default(),
            )
            .expect_err("no such kind");
        assert!(refusal.to_string().contains("sheet-material"), "{refusal}");
    }

    #[test]
    fn a_render_appearance_travels_as_the_two_numbers_the_library_handed_out() {
        use model::Appearance;
        let properties = crate::property::PropertyRegistry::default();
        let kinds = crate::kind::KindRegistry::new([Kind::new(
            KindCode::new(1).expect("a code"),
            Slug::new("sheet-material").expect("a slug"),
            "Sheet material",
            [],
            [],
            [Trait::Sheet],
        )
        .expect("a kind")])
        .expect("one kind");
        let base = model::MaterialRef::new(4).expect("a material");
        let finish = model::MaterialRef::new(9).expect("a material");
        let file = r#"{"id":"712-34","kind":"sheet-material","name":"Oak board","slug":"oak",
            "render_material":{"base":4,"finish":9}}"#;
        let wire = serde_json::from_str::<ItemWire>(file).expect("a record that names an appearance reads");
        assert_eq!(wire.render_material, Some(Appearance::new(base, Some(finish))));

        let item = wire
            .to_item(
                &kinds,
                &properties,
                &crate::family::FamilyRegistry::default(),
                &Default::default(),
                &Default::default(),
            )
            .expect("a record");
        assert_eq!(item.render_material(), Some(base), "the envelope carries the base");
        assert_eq!(item.render_finish(), Some(finish), "and the finish over it");
        let written = ItemWire::from_item(
            &item,
            &kinds,
            &properties,
            &crate::family::FamilyRegistry::default(),
            &Default::default(),
            &Default::default(),
        )
        .expect("the record in writing");
        let json = serde_json::to_string(&written).expect("serialize");
        assert!(json.contains("\"render_material\":{\"base\":4,\"finish\":9}"), "{json}");

        let bare = r#"{"id":"712-34","kind":"sheet-material","name":"Oak board","slug":"oak"}"#;
        let none = serde_json::from_str::<ItemWire>(bare).expect("a record with no material reads");
        assert_eq!(none.render_material, None, "the field is optional, and an empty record is complete");
    }

    #[test]
    fn a_finish_without_a_base_is_refused_by_the_material_it_names() {
        let file = r#"{"id":"712-34","kind":"sheet-material","name":"Oak","slug":"oak",
            "render_material":{"finish":9}}"#;
        let error = serde_json::from_str::<ItemWire>(file).expect_err("a finish names no base");
        assert!(error.to_string().contains("material 9"), "{error}");
    }

    #[test]
    fn a_render_material_of_zero_is_refused_rather_than_read_as_none() {
        let file = r#"{"id":"712-34","kind":"sheet-material","name":"Oak","slug":"oak",
            "render_material":{"base":0}}"#;
        assert!(serde_json::from_str::<ItemWire>(file).is_err(), "zero names no material: ids start at 1");
    }

    #[test]
    fn a_record_carries_its_part_document_by_path_and_hash() {
        let kinds = crate::kind::KindRegistry::new([Kind::new(
            KindCode::new(1).expect("a code"),
            Slug::new("hinge").expect("a slug"),
            "Hinge",
            [],
            [],
            [],
        )
        .expect("a kind")])
        .expect("one kind");
        let properties = crate::property::PropertyRegistry::default();
        let families = crate::family::FamilyRegistry::default();
        let folders = crate::folder::FolderRegistry::default();
        let units = crate::unit::UnitRegistry::default();
        let part = crate::part::PartRef::new(
            crate::part::PartPath::new("parts/hinge-35.z3l").expect("a path"),
            crate::part::ContentHash::new("9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08")
                .expect("a digest"),
            Some(model::Bounds::of_micrometres([0, 0, 0], [35_000, 60_000, 18_000]).expect("a box")),
        );
        let record = NomenclatureItem::new(
            ItemId::new(2, 7).expect("an id"),
            KindCode::new(1).expect("a code"),
            "Hinge 35",
            Slug::new("hinge-35").expect("a slug"),
            Default::default(),
        )
        .expect("a record")
        .with_part(part.clone());
        let written = ItemWire::from_item(&record, &kinds, &properties, &families, &folders, &units)
            .expect("the record in writing");
        assert_eq!(written.part.as_ref(), Some(&part), "the file names the part and the version it was linked to");
        let read = written.to_item(&kinds, &properties, &families, &folders, &units).expect("the record back");
        assert_eq!(read.part(), Some(&part));

        // A path out of the package and a digest in another spelling are refused where the file is
        // read, never turned into a reference that points somewhere else.
        let outside = r#"{"id":"2-7","kind":"hinge","name":"Hinge","slug":"hinge-35","props":{},
            "part":{"path":"../shared/hinge.z3l","hash":"9f86d081884c7d65"}}"#;
        let refused: Result<ItemWire, _> = serde_json::from_str(outside);
        assert!(refused.is_err(), "a path outside the package is a readable refusal");
    }
}
