//! Axis rows: the ordered values a bought system is offered in (O40, `nomenclature.md` §11.1).
//!
//! An axis is data a package declares (a nominal length, a box height, a design); a kind cites
//! the axes its records may use, and a record lists the values it offers on each axis. The matrix
//! overlay answers one cell per chosen value of every axis.

use std::collections::BTreeMap;
use std::fmt;

use crate::error::CatalogError;
use crate::property::PropertyValue;
use crate::slug::Slug;

/// An axis's code, allocated by the package that declares the row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct AxisCode(u16);

impl AxisCode {
    /// The smallest code.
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

impl fmt::Display for AxisCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

impl TryFrom<u16> for AxisCode {
    type Error = CatalogError;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        Self::new(value).ok_or(CatalogError::Empty { row: "an axis code" })
    }
}

impl From<AxisCode> for u16 {
    fn from(code: AxisCode) -> Self {
        code.0
    }
}

/// One axis row: a slug, a label and the ordered values it offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Axis {
    code: AxisCode,
    slug: Slug,
    label: String,
    values: Vec<PropertyValue>,
}

impl Axis {
    /// Builds an axis row, refusing an empty label, an empty list or a repeated value.
    pub fn new(
        code: AxisCode,
        slug: Slug,
        label: impl Into<String>,
        values: Vec<PropertyValue>,
    ) -> Result<Self, CatalogError> {
        let label = label.into();
        if label.trim().is_empty() {
            return Err(CatalogError::Empty { row: "an axis label" });
        }
        if values.is_empty() {
            return Err(CatalogError::Empty { row: "an axis value list" });
        }
        for (index, value) in values.iter().enumerate() {
            if values[..index].contains(value) {
                return Err(CatalogError::RuleAxis {
                    table: slug.to_string(),
                    axis: slug.to_string(),
                    reason: "it lists one value twice".to_owned(),
                });
            }
        }
        Ok(Self { code, slug, label, values })
    }

    /// The row's code.
    pub const fn code(&self) -> AxisCode {
        self.code
    }

    /// The row's slug, which a kind cites and a record names.
    pub const fn slug(&self) -> &Slug {
        &self.slug
    }

    /// The name a person reads.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// The values the axis offers, in the order the package wrote them.
    pub fn values(&self) -> &[PropertyValue] {
        &self.values
    }

    /// Whether the axis offers `value`.
    pub fn offers(&self, value: &PropertyValue) -> bool {
        self.values.contains(value)
    }
}

/// Every axis row the connected packages declare.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AxisRegistry {
    rows: BTreeMap<AxisCode, Axis>,
    by_slug: BTreeMap<String, AxisCode>,
}

impl AxisRegistry {
    /// Builds the registry, refusing a code or a slug two rows claim.
    pub fn new(rows: impl IntoIterator<Item = Axis>) -> Result<Self, CatalogError> {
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
    pub fn get(&self, code: AxisCode) -> Option<&Axis> {
        self.rows.get(&code)
    }

    /// The row with `slug`.
    pub fn by_slug(&self, slug: &str) -> Option<&Axis> {
        self.by_slug.get(slug).and_then(|code| self.rows.get(code))
    }

    /// Every row, in code order.
    pub fn iter(&self) -> impl Iterator<Item = &Axis> {
        self.rows.values()
    }

    /// How many rows the directory declares.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether no package declares an axis.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}
