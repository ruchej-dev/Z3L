//! Units: what a measured value is read in, and the integer that stores it.
//!
//! A unit is data — a workshop declares `mm`, `kg/m³`, `m²`, a sheet — while the **quantity** a unit
//! measures (length, mass, density, …) is closed and lives in code, because a consumer asks for a
//! base integer and must know which one it is (`nomenclature.md` §5.4, ADR 0255).
//!
//! A value is always stored in the quantity's base integer: micrometres, square millimetres, grams
//! per cubic metre, a count. `scale` is the integer a person's unit multiplies by to reach it, so a
//! unit is a presentation and never a second storage — the reason no float physical size can enter a
//! property (`AGENTS.md` §4.3).

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::CatalogError;
use crate::slug::Slug;

/// The most decimals a field may show.
///
/// A field shows a number; it never stores one. The cap keeps a package from asking a card for a
/// thousand-character number.
pub const MAX_DECIMALS: u8 = 6;

/// A unit's code, allocated by the package that declares the row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct UnitCode(u16);

impl UnitCode {
    /// The smallest code: a constant table of our own rows falls back to it.
    pub const MIN: Self = Self(1);

    /// Creates a code from a non-zero number.
    pub const fn new(value: u16) -> Option<Self> {
        if value == 0 { None } else { Some(Self(value)) }
    }

    /// The number the package wrote.
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl fmt::Display for UnitCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

impl TryFrom<u16> for UnitCode {
    type Error = CatalogError;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        Self::new(value).ok_or(CatalogError::Empty { row: "a unit code" })
    }
}

impl From<UnitCode> for u16 {
    fn from(code: UnitCode) -> Self {
        code.0
    }
}

/// What a unit measures. Closed on purpose: a consumer asks for a base integer, so a new quantity is
/// a code change, while the units inside a quantity are rows a package writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Quantity {
    /// Micrometres at the base.
    Length,
    /// Square millimetres at the base.
    Area,
    /// Cubic millimetres at the base.
    Volume,
    /// Grams at the base.
    Mass,
    /// Grams per cubic metre at the base.
    Density,
    /// Millidegrees at the base, the document's own angle (`AGENTS.md` §4.3).
    Angle,
    /// A count, at the base.
    Count,
    /// Seconds at the base.
    Time,
}

impl Quantity {
    /// Every quantity, in the order a list shows them.
    pub const ALL: [Self; 8] =
        [Self::Length, Self::Area, Self::Volume, Self::Mass, Self::Density, Self::Angle, Self::Count, Self::Time];

    /// The quantity's slug, which is also its word in a file.
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Length => "length",
            Self::Area => "area",
            Self::Volume => "volume",
            Self::Mass => "mass",
            Self::Density => "density",
            Self::Angle => "angle",
            Self::Count => "count",
            Self::Time => "time",
        }
    }

    /// The quantity the slug names, when it names one.
    pub fn of_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|quantity| quantity.slug() == slug)
    }
}

/// One unit row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    code: UnitCode,
    slug: Slug,
    label: String,
    quantity: Quantity,
    scale: u32,
    decimals: u8,
}

impl Unit {
    /// Builds a unit row, refusing a zero scale or more decimals than a field may show.
    pub fn new(
        code: UnitCode,
        slug: Slug,
        label: impl Into<String>,
        quantity: Quantity,
        scale: u32,
        decimals: u8,
    ) -> Result<Self, CatalogError> {
        let label = label.into();
        if label.trim().is_empty() {
            return Err(CatalogError::Empty { row: "a unit label" });
        }
        if scale == 0 {
            return Err(CatalogError::UnitScale { slug: slug.to_string() });
        }
        if decimals > MAX_DECIMALS {
            return Err(CatalogError::TooManyDecimals { slug: slug.to_string(), decimals, limit: MAX_DECIMALS });
        }
        Ok(Self { code, slug, label, quantity, scale, decimals })
    }

    /// The row's code.
    pub const fn code(&self) -> UnitCode {
        self.code
    }

    /// The row's slug.
    pub const fn slug(&self) -> &Slug {
        &self.slug
    }

    /// The name a person reads.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// What the unit measures.
    pub const fn quantity(&self) -> Quantity {
        self.quantity
    }

    /// What one of this unit multiplies by to reach the quantity's base integer.
    pub const fn scale(&self) -> u32 {
        self.scale
    }

    /// How many decimals a field shows.
    pub const fn decimals(&self) -> u8 {
        self.decimals
    }
}

/// Every unit the connected packages declare.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnitRegistry {
    rows: BTreeMap<UnitCode, Unit>,
    by_slug: BTreeMap<String, UnitCode>,
}

impl UnitRegistry {
    /// Builds the registry, refusing a code or a slug two rows claim.
    pub fn new(rows: impl IntoIterator<Item = Unit>) -> Result<Self, CatalogError> {
        let mut registry = Self::default();
        for row in rows {
            if registry.rows.contains_key(&row.code) {
                return Err(CatalogError::DuplicateCode { code: row.code.to_string() });
            }
            if registry.by_slug.contains_key(row.slug.as_str()) {
                return Err(CatalogError::DuplicateSlug { slug: row.slug.to_string() });
            }
            registry.by_slug.insert(row.slug.to_string(), row.code);
            registry.rows.insert(row.code, row);
        }
        Ok(registry)
    }

    /// The row with `code`.
    pub fn get(&self, code: UnitCode) -> Option<&Unit> {
        self.rows.get(&code)
    }

    /// The row with `slug`, when a package declares it.
    pub fn by_slug(&self, slug: &str) -> Option<&Unit> {
        self.by_slug.get(slug).and_then(|code| self.rows.get(code))
    }

    /// Every row, in code order.
    pub fn iter(&self) -> impl Iterator<Item = &Unit> {
        self.rows.values()
    }

    /// How many units the directory declares.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether no package declares a unit.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn code(value: u16) -> UnitCode {
        UnitCode::new(value).expect("a non-zero unit code")
    }

    fn slug(text: &str) -> Slug {
        Slug::new(text).expect("a slug")
    }

    fn millimetre() -> Unit {
        Unit::new(code(1), slug("mm"), "Millimetre", Quantity::Length, 1_000, 1).expect("a unit")
    }

    #[test]
    fn a_unit_scales_to_its_quantity_s_base_integer() {
        let unit = millimetre();
        assert_eq!(unit.scale(), 1_000);
        assert_eq!(unit.quantity(), Quantity::Length);
        assert_eq!(unit.decimals(), 1);
    }

    #[test]
    fn a_quantity_is_found_by_the_slug_a_file_writes() {
        assert_eq!(Quantity::of_slug("density"), Some(Quantity::Density));
        assert_eq!(Quantity::of_slug("weight"), None);
    }

    #[test]
    fn a_zero_scale_is_refused() {
        let refused = Unit::new(code(1), slug("mm"), "Millimetre", Quantity::Length, 0, 1);
        assert!(matches!(refused, Err(CatalogError::UnitScale { .. })));
    }

    #[test]
    fn too_many_decimals_are_refused() {
        let refused = Unit::new(code(1), slug("mm"), "Millimetre", Quantity::Length, 1_000, 9);
        assert!(matches!(refused, Err(CatalogError::TooManyDecimals { .. })));
    }

    #[test]
    fn one_code_and_one_slug_name_one_unit() {
        let twice = UnitRegistry::new([millimetre(), millimetre()]).expect_err("one code, one row");
        assert!(matches!(twice, CatalogError::DuplicateCode { .. }));
    }

    #[test]
    fn a_unit_is_found_by_code_and_by_slug() {
        let registry = UnitRegistry::new([millimetre()]).expect("a registry");
        assert_eq!(registry.get(code(1)).map(Unit::label), Some("Millimetre"));
        assert_eq!(registry.by_slug("mm").map(Unit::code), Some(code(1)));
        assert_eq!(registry.len(), 1);
    }
}
