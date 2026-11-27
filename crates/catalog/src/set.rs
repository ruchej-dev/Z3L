//! Property sets: the schema a kind composes, and the defaults a new record starts at.
//!
//! A kind is a type, and its schema is the expansion of the sets it cites plus the rows it declares
//! itself (`nomenclature.md` §4.1, ADR 0255). A set is data, so a workshop composes its own from rows
//! the connected packages declare.
//!
//! A default is **copied** into a record when it is created and never resolved when it is read: no
//! query walks a chain, and a later edit to a set cannot change what a panel is made of.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::CatalogError;
use crate::property::{PropertyCode, PropertyValue};
use crate::slug::Slug;

/// How many properties one set may name.
pub const MAX_SET_ENTRIES: usize = 128;

/// A set's code, allocated by the package that declares the row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct SetCode(u16);

impl SetCode {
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

impl fmt::Display for SetCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

impl TryFrom<u16> for SetCode {
    type Error = CatalogError;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        Self::new(value).ok_or(CatalogError::Empty { row: "a set code" })
    }
}

impl From<SetCode> for u16 {
    fn from(code: SetCode) -> Self {
        code.0
    }
}

/// One property a set names, whether the kind requires it, and the value a new record starts at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetEntry {
    property: PropertyCode,
    required: bool,
    default: Option<PropertyValue>,
}

impl SetEntry {
    /// A required or optional entry with no default.
    pub fn new(property: PropertyCode, required: bool) -> Self {
        Self { property, required, default: None }
    }

    /// The same entry with the value a new record starts at.
    pub fn defaulting(mut self, value: PropertyValue) -> Self {
        self.default = Some(value);
        self
    }

    /// The property row the entry names.
    pub const fn property(&self) -> PropertyCode {
        self.property
    }

    /// Whether a record must carry the property.
    pub const fn is_required(&self) -> bool {
        self.required
    }

    /// The value a new record starts at, when the set names one.
    pub const fn default(&self) -> Option<&PropertyValue> {
        self.default.as_ref()
    }
}

/// One property set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Set {
    code: SetCode,
    slug: Slug,
    label: String,
    entries: Vec<SetEntry>,
}

impl Set {
    /// Builds a set, refusing an empty one and a property it names twice.
    pub fn new(
        code: SetCode,
        slug: Slug,
        label: impl Into<String>,
        entries: impl IntoIterator<Item = SetEntry>,
    ) -> Result<Self, CatalogError> {
        let label = label.into();
        if label.trim().is_empty() {
            return Err(CatalogError::Empty { row: "a set label" });
        }
        let entries: Vec<SetEntry> = entries.into_iter().collect();
        if entries.is_empty() {
            return Err(CatalogError::EmptySet { slug: slug.to_string() });
        }
        if entries.len() > MAX_SET_ENTRIES {
            return Err(CatalogError::TooLong {
                text: format!("set `{slug}`"),
                length: entries.len(),
                limit: MAX_SET_ENTRIES,
            });
        }
        let mut seen = BTreeSet::new();
        for entry in &entries {
            if !seen.insert(entry.property) {
                return Err(CatalogError::DuplicateSetProperty { slug: slug.to_string(), property: entry.property });
            }
        }
        Ok(Self { code, slug, label, entries })
    }

    /// The row's code.
    pub const fn code(&self) -> SetCode {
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

    /// Every entry, in the order the package wrote them.
    pub fn entries(&self) -> &[SetEntry] {
        &self.entries
    }
}

/// Every property set the connected packages declare.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetRegistry {
    rows: BTreeMap<SetCode, Set>,
    by_slug: BTreeMap<String, SetCode>,
}

impl SetRegistry {
    /// Builds the registry, refusing a code or a slug two rows claim.
    pub fn new(rows: impl IntoIterator<Item = Set>) -> Result<Self, CatalogError> {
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
    pub fn get(&self, code: SetCode) -> Option<&Set> {
        self.rows.get(&code)
    }

    /// The row with `slug`, when a package declares it.
    pub fn by_slug(&self, slug: &str) -> Option<&Set> {
        self.by_slug.get(slug).and_then(|code| self.rows.get(code))
    }

    /// Every row, in code order.
    pub fn iter(&self) -> impl Iterator<Item = &Set> {
        self.rows.values()
    }

    /// How many sets the directory declares.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether no package declares a set.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use units::Length;

    fn code(value: u16) -> SetCode {
        SetCode::new(value).expect("a non-zero set code")
    }

    fn property(value: u16) -> PropertyCode {
        PropertyCode::new(value).expect("a non-zero property code")
    }

    fn slug(text: &str) -> Slug {
        Slug::new(text).expect("a slug")
    }

    fn sheet() -> Set {
        Set::new(
            code(1),
            slug("sheet"),
            "Sheet",
            [
                SetEntry::new(property(1), true).defaulting(PropertyValue::Length(Length::from_micrometres(2_800_000))),
                SetEntry::new(property(2), true),
            ],
        )
        .expect("a set")
    }

    #[test]
    fn a_set_names_its_entries_and_their_defaults() {
        let set = sheet();
        assert_eq!(set.entries().len(), 2);
        assert!(set.entries()[0].is_required());
        assert_eq!(set.entries()[0].default(), Some(&PropertyValue::Length(Length::from_micrometres(2_800_000))));
        assert_eq!(set.entries()[1].default(), None);
    }

    #[test]
    fn a_property_named_twice_is_refused() {
        let refused = Set::new(
            code(1),
            slug("sheet"),
            "Sheet",
            vec![SetEntry::new(property(1), true), SetEntry::new(property(1), true)],
        );
        assert!(matches!(refused, Err(CatalogError::DuplicateSetProperty { .. })));
    }

    #[test]
    fn an_empty_set_is_refused() {
        let refused = Set::new(code(1), slug("sheet"), "Sheet", []);
        assert!(matches!(refused, Err(CatalogError::EmptySet { .. })));
    }

    #[test]
    fn a_set_is_found_by_code_and_by_slug() {
        let registry = SetRegistry::new([sheet()]).expect("a registry");
        assert_eq!(registry.get(code(1)).map(Set::label), Some("Sheet"));
        assert_eq!(registry.by_slug("sheet").map(Set::code), Some(code(1)));
    }
}
