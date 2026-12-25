//! Typed properties on a node and the reserved system keys.
//!
//! Physical values use the domain units; a bare number is never a property value. A node's
//! properties are an ordered map, and the reserved system keys are validated on every write and on
//! every load, so a component marker or a prototype record cannot be coerced into the wrong kind.
//!
//! The semantic `class` key is stricter on assignment than on load: a code the registry does not
//! know is refused when it is written and kept when it arrives from a file, so a project opened
//! after a registry change still loads (ADR 0094).

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use units::{Degrees, Length};

use crate::{ArrayRecord, ClassCode, ContactHost, ContactPlanes, DerivedCutout, Id, ItemId};

/// The reserved system property keys of a node (ADR 0034).
pub const SYSTEM_COMPONENT: &str = "component";
/// The semantic class of a node; a non-zero value marks a container as a component (ADR 0035,
/// renamed by 0094).
pub const SYSTEM_CLASS: &str = "class";
/// The board's own name, when the maker authored a panel by thickness instead of by a catalogue
/// record (D8).
///
/// A panel either names a material — and its thickness is that record's — or names none and carries
/// the number the maker typed; in that second case this text property is the name a card, a parts
/// table and a status bar print where a record's name would stand. It is a property, not a field, so
/// the file layout does not move (ADR 0096).
pub const SYSTEM_MATERIAL_NAME: &str = "material.name";
/// The prototype a component was created from, when a user script exists.
pub const SYSTEM_PROTOTYPE_ID: &str = "prototype.id";
/// The version of the prototype parameters.
pub const SYSTEM_PROTOTYPE_VERSION: &str = "prototype.version";
/// The nested prototype parameter record, as a script wrote it.
pub const SYSTEM_PROTOTYPE_PARAMETERS: &str = "prototype.parameters";
/// The skill card a node was built through, by its id in the workshop library (J12).
///
/// A card is workspace data and never stored in the document: the root keeps only this reference
/// beside `prototype.id`, so a card edit never rewrites existing work.
pub const SYSTEM_PROTOTYPE_CARD: &str = "prototype.card";
/// Whether a container is a compartment — a section of a case (Q1).
///
/// A boolean, absent or false for an ordinary container. The prototype work needs the fact stored
/// on the document so a tree badge and a command read a section as a section.
pub const SYSTEM_COMPARTMENT: &str = "compartment";
/// The kind of prototype that built a node: `case`, `fitout` or `assembly` (Q1).
///
/// One stable word as text, stored on the instance so a command, a tree badge and a card group read
/// what built the node while the prototype library holding the recipe is missing.
pub const SYSTEM_PROTOTYPE_KIND: &str = "prototype.kind";
/// Whether a node is frozen by hand, so the parent's rebuild skips it (Q1).
///
/// A boolean, absent or false for an ordinary node: when true the parent must no longer rewrite
/// the released node, and a mismatch is a diagnostic rather than a silent edit.
pub const SYSTEM_MANUAL: &str = "manual";
/// A wall's saved cutaway flag (U175).
///
/// A boolean, absent or false for an ordinary node: when true the frame leaves the node and its
/// subtree out while the document's active camera stands on its outer side, which is its local
/// `+Z` beyond its own box. The flag is document data so a reopened scene keeps its cutaway; the
/// session's hidden flag stays view state and is never written (ADR 0065).
pub const SYSTEM_CUTAWAY: &str = "cutaway";

/// The set of node-local contact planes an asset, body or part document carries (H3, U215).
///
/// Stored as a structured [`PropertyValue`] validated as a [`ContactPlanes`] set; absent on a node
/// without a plane.
pub const SYSTEM_CONTACT_PLANES: &str = "contact.planes";
/// The optional binding of a scene node to a host face (H3, ADR 0362).
///
/// Stored as a structured [`PropertyValue`] validated as a [`ContactHost`]; absent on a free node.
pub const SYSTEM_CONTACT_HOST: &str = "contact.host";
/// The derived cutout a mounted contact cutline wrote on its host panel (H4, ADR 0365).
///
/// Stored as a structured [`PropertyValue`] validated as a [`DerivedCutout`]; absent on an item
/// without a derived cutout.
pub const SYSTEM_CONTACT_CUTOUT: &str = "contact.cutout";

/// The typed parametric array record of an array controller container (N48, ADR 0381).
///
/// Stored as a structured [`PropertyValue`] validated as an [`ArrayRecord`]; the controller's
/// children are the source node followed by the repeated members.
pub const SYSTEM_ARRAY: &str = "array";

/// The element list of the K3 project a product was imported from, as the file stated it.
///
/// One line per element of the file's own list — `name;length;width;thickness`, in whole millimetres,
/// with an empty field where the file states no size — in the order the file keeps them. A banded
/// edge, a bought hinge and a shelf are all elements, and the list is what names them, so keeping it
/// with the import is what makes a scene traceable back to the file it came from (K11, ADR 0096: a
/// file's own words are data, and the import never rewrites them).
pub const K3_ELEMENTS: &str = "k3.elements";

/// The name the source file gave a node whose geometry contradicted it, or which had no usable
/// name of its own (I8).
///
/// It is recorded as text beside the geometry-derived name the node took, so the shop's own word
/// is kept in the node card and the scene data while the node's identity says what the geometry
/// is. The import writes it once and a person may edit or clear it.
pub const SOURCE_NAME: &str = "source.name";

/// The kind of prototype that built a node (`docs/domain/prototypes.md` §17.1).
///
/// Stored in the reserved [`SYSTEM_PROTOTYPE_KIND`] key as one stable word, so the document names
/// the role of the instance without the prototype library that holds its recipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PrototypeKind {
    /// Builds the case, its named planes, its sections and its front layout.
    Case,
    /// Fills one section: shelves, a rod, a row of drawers, a basket.
    Fitout,
    /// A reusable sub-assembly: a drawer, a door, a basket, a set of legs.
    Assembly,
}

impl PrototypeKind {
    /// Every kind, in the documented order.
    pub const ALL: [Self; 3] = [Self::Case, Self::Fitout, Self::Assembly];

    /// The stable key stored in the `prototype.kind` property.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Case => "case",
            Self::Fitout => "fitout",
            Self::Assembly => "assembly",
        }
    }

    /// Parses the stable key; `None` for any other text.
    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }
}

impl std::fmt::Display for PrototypeKind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.key())
    }
}

/// A typed property value attached to a node.
///
/// Physical values use the domain units; a bare number is never a property value. `Structured` is
/// the escape hatch for nested prototype parameters, which are free-form by design.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PropertyValue {
    /// A boolean flag.
    Bool {
        /// The flag value.
        value: bool,
    },
    /// A signed integer count.
    Integer {
        /// The integer value.
        value: i64,
    },
    /// A physical length in micrometres.
    Length {
        /// The length value.
        value: Length,
    },
    /// An angle in millidegrees.
    Angle {
        /// The angle value.
        value: Degrees,
    },
    /// User-visible text.
    Text {
        /// The text value.
        value: String,
    },
    /// A choice between labelled options.
    Choice {
        /// The stable option key.
        key: String,
        /// The user-visible option label.
        label: String,
    },
    /// A reference to another document id.
    Reference {
        /// The referenced id.
        id: Id,
    },
    /// A reference to a nomenclature record: the plug a person chose, the board a part is cut from.
    ///
    /// A catalogue id is not a document id (`§4.10`, ADR 0148): the record lives in the directory and
    /// survives the scene, so the two are different value kinds and a reader never confuses them.
    Item {
        /// The referenced record.
        id: ItemId,
    },
    /// A semantic class code.
    Class {
        /// The class.
        value: ClassCode,
    },
    /// A nested, free-form structured record, usually prototype parameters.
    Structured {
        /// The nested value.
        value: Value,
    },
}

impl PropertyValue {
    /// Builds a boolean property value.
    pub const fn bool(value: bool) -> Self {
        Self::Bool { value }
    }

    /// Builds an integer property value.
    pub const fn integer(value: i64) -> Self {
        Self::Integer { value }
    }

    /// Builds a length property value.
    pub const fn length(value: Length) -> Self {
        Self::Length { value }
    }

    /// Builds an angle property value.
    pub const fn angle(value: Degrees) -> Self {
        Self::Angle { value }
    }

    /// Builds a text property value.
    pub fn text(value: &str) -> Self {
        Self::Text { value: value.to_owned() }
    }

    /// Builds a choice property value.
    pub fn choice(key: &str, label: &str) -> Self {
        Self::Choice { key: key.to_owned(), label: label.to_owned() }
    }

    /// Builds a reference property value.
    pub const fn reference(id: Id) -> Self {
        Self::Reference { id }
    }

    /// Builds a catalogue-record reference property value.
    pub const fn item(id: ItemId) -> Self {
        Self::Item { id }
    }

    /// Builds a class property value.
    pub const fn class(value: ClassCode) -> Self {
        Self::Class { value }
    }

    /// Builds a structured property value.
    pub const fn structured(value: Value) -> Self {
        Self::Structured { value }
    }

    /// The property kind name used in serialized form and diagnostics.
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Bool { .. } => "bool",
            Self::Integer { .. } => "integer",
            Self::Length { .. } => "length",
            Self::Angle { .. } => "angle",
            Self::Text { .. } => "text",
            Self::Choice { .. } => "choice",
            Self::Reference { .. } => "reference",
            Self::Item { .. } => "item",
            Self::Class { .. } => "class",
            Self::Structured { .. } => "structured",
        }
    }
}

/// An ordered map of property keys to typed values on one node.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Properties(BTreeMap<String, PropertyValue>);

impl<'de> Deserialize<'de> for Properties {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let stored = BTreeMap::<String, PropertyValue>::deserialize(deserializer)?;
        for (key, value) in &stored {
            validate_property_value(key, value).map_err(de::Error::custom)?;
        }
        Ok(Self(stored))
    }
}

impl Properties {
    /// Creates an empty property bag.
    pub fn new() -> Self {
        Self(BTreeMap::new())
    }

    /// The value stored under `key`, or `None` when the key is unknown.
    pub fn get(&self, key: &str) -> Option<&PropertyValue> {
        self.0.get(key)
    }

    /// The mutable value stored under `key`, or `None` when the key is unknown.
    pub fn get_mut(&mut self, key: &str) -> Option<&mut PropertyValue> {
        self.0.get_mut(key)
    }

    /// Whether any property is stored.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether `key` is present.
    pub fn contains_key(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    /// Stores or replaces the value under `key`, returning the previous value.
    ///
    /// Reserved system keys are validated here: a reserved key with the wrong value type is
    /// rejected instead of coerced, and a class code the registry does not assign is refused.
    pub fn insert(&mut self, key: &str, value: PropertyValue) -> Result<Option<PropertyValue>, PropertyError> {
        validate_property_value(key, &value)?;
        validate_class_assignment(key, &value)?;
        Ok(self.0.insert(key.to_owned(), value))
    }

    /// Removes the value under `key`, returning it when present.
    pub fn remove(&mut self, key: &str) -> Option<PropertyValue> {
        self.0.remove(key)
    }

    /// Removes every property.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// The stored keys in sorted order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    /// Whether the saved cutaway flag is set (U175).
    ///
    /// It reads the reserved [`SYSTEM_CUTAWAY`] boolean: a wall the frame omits when the active
    /// camera stands on its outer side. An absent flag is `false`.
    pub fn cutaway(&self) -> bool {
        matches!(self.0.get(SYSTEM_CUTAWAY), Some(PropertyValue::Bool { value: true }))
    }

    /// Whether the container is marked as a compartment — a section of a case (Q1).
    ///
    /// It reads the reserved [`SYSTEM_COMPARTMENT`] boolean; an absent flag is `false`.
    pub fn compartment(&self) -> bool {
        matches!(self.0.get(SYSTEM_COMPARTMENT), Some(PropertyValue::Bool { value: true }))
    }

    /// Whether the node is frozen by hand (Q1).
    ///
    /// It reads the reserved [`SYSTEM_MANUAL`] boolean; an absent flag is `false`.
    pub fn manual(&self) -> bool {
        matches!(self.0.get(SYSTEM_MANUAL), Some(PropertyValue::Bool { value: true }))
    }

    /// The kind of prototype that built the node, read from the reserved [`SYSTEM_PROTOTYPE_KIND`]
    /// key (Q1); `None` when the key is absent.
    pub fn prototype_kind(&self) -> Option<PrototypeKind> {
        match self.0.get(SYSTEM_PROTOTYPE_KIND) {
            Some(PropertyValue::Text { value }) => PrototypeKind::parse(value),
            _ => None,
        }
    }

    /// The stored entries in key order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &PropertyValue)> {
        self.0.iter().map(|(key, value)| (key.as_str(), value))
    }

    /// The stored entries for mutation inside the crate.
    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = (&str, &mut PropertyValue)> {
        self.0.iter_mut().map(|(key, value)| (key.as_str(), value))
    }

    /// Points every document reference at the id its node was copied to.
    ///
    /// A copied subtree is the same graph under new numbers, so a reference that named a node of the
    /// copy names the new node: the prototype a group carries, the part a groove points at. A
    /// reference that names nothing in the map is left alone — it may belong to the document the copy
    /// was made from, and a dangling number is a validator's finding, not a silent rewrite.
    pub(crate) fn remap_references(&mut self, map: &std::collections::BTreeMap<Id, Id>) {
        for (key, value) in self.iter_mut() {
            if key == SYSTEM_ARRAY {
                if let PropertyValue::Structured { value } = value
                    && let Ok(mut record) = serde_json::from_value::<ArrayRecord>(value.clone())
                {
                    record.remap_source(map);
                    if let Ok(updated) = serde_json::to_value(&record) {
                        *value = updated;
                    }
                }
                continue;
            }
            if let PropertyValue::Reference { id } = value
                && let Some(new) = map.get(id)
            {
                *id = *new;
            }
        }
    }
}

/// Why a property key or value is not valid for the document.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum PropertyError {
    /// The key or value violates the document property rules.
    #[error("invalid property `{key}`: {message}")]
    Invalid {
        /// The rejected property key.
        key: String,
        /// A human-readable reason.
        message: String,
    },
}

/// Validates a property value against the reserved system keys.
pub(crate) fn validate_property_value(key: &str, value: &PropertyValue) -> Result<(), PropertyError> {
    match key {
        SYSTEM_COMPONENT | SYSTEM_CUTAWAY | SYSTEM_COMPARTMENT | SYSTEM_MANUAL => match value {
            PropertyValue::Bool { .. } => Ok(()),
            _ => Err(PropertyError::Invalid { key: key.to_owned(), message: "must be a boolean".to_owned() }),
        },
        SYSTEM_PROTOTYPE_KIND => match value {
            PropertyValue::Text { value } if PrototypeKind::parse(value).is_some() => Ok(()),
            _ => Err(PropertyError::Invalid {
                key: key.to_owned(),
                message: "must be one of case, fitout or assembly".to_owned(),
            }),
        },
        SYSTEM_CLASS => match value {
            PropertyValue::Class { .. } => Ok(()),
            _ => Err(PropertyError::Invalid { key: key.to_owned(), message: "must be a class code".to_owned() }),
        },
        "contact.plane" => Err(PropertyError::Invalid {
            key: key.to_owned(),
            message: "the singular contact plane property was replaced by contact.planes".to_owned(),
        }),
        SYSTEM_CONTACT_PLANES => match value {
            PropertyValue::Structured { value } if serde_json::from_value::<ContactPlanes>(value.clone()).is_ok() => {
                Ok(())
            }
            _ => Err(PropertyError::Invalid {
                key: key.to_owned(),
                message: "must be a set of contact plane records".to_owned(),
            }),
        },
        SYSTEM_CONTACT_HOST => match value {
            PropertyValue::Structured { value } if serde_json::from_value::<ContactHost>(value.clone()).is_ok() => {
                Ok(())
            }
            _ => {
                Err(PropertyError::Invalid { key: key.to_owned(), message: "must be a contact host record".to_owned() })
            }
        },
        SYSTEM_CONTACT_CUTOUT => match value {
            PropertyValue::Structured { value } if serde_json::from_value::<DerivedCutout>(value.clone()).is_ok() => {
                Ok(())
            }
            _ => Err(PropertyError::Invalid {
                key: key.to_owned(),
                message: "must be a derived cutout record".to_owned(),
            }),
        },
        SYSTEM_ARRAY => match value {
            PropertyValue::Structured { value } => match serde_json::from_value::<ArrayRecord>(value.clone()) {
                Ok(record) => ArrayRecord::validate_settings(record.counts(), record.spacing())
                    .map_err(|error| PropertyError::Invalid { key: key.to_owned(), message: error.to_string() }),
                Err(error) => Err(PropertyError::Invalid {
                    key: key.to_owned(),
                    message: format!("must be an array record: {error}"),
                }),
            },
            _ => Err(PropertyError::Invalid { key: key.to_owned(), message: "must be an array record".to_owned() }),
        },
        SYSTEM_MATERIAL_NAME => match value {
            PropertyValue::Text { .. } => Ok(()),
            _ => Err(PropertyError::Invalid {
                key: key.to_owned(),
                message: "must be the board's name as text".to_owned(),
            }),
        },
        SYSTEM_PROTOTYPE_ID => match value {
            PropertyValue::Text { value } if !value.trim().is_empty() => Ok(()),
            _ => Err(PropertyError::Invalid {
                key: key.to_owned(),
                message: "must be the prototype's non-empty id as text".to_owned(),
            }),
        },
        SYSTEM_PROTOTYPE_VERSION => match value {
            PropertyValue::Integer { .. } => Ok(()),
            _ => Err(PropertyError::Invalid {
                key: key.to_owned(),
                message: "must be an integer prototype version".to_owned(),
            }),
        },
        SYSTEM_PROTOTYPE_PARAMETERS => match value {
            PropertyValue::Structured { .. } => Ok(()),
            _ => Err(PropertyError::Invalid {
                key: key.to_owned(),
                message: "must be a structured prototype parameter record".to_owned(),
            }),
        },
        SYSTEM_PROTOTYPE_CARD => match value {
            PropertyValue::Text { value } if !value.trim().is_empty() => Ok(()),
            _ => Err(PropertyError::Invalid {
                key: key.to_owned(),
                message: "must be the skill card's non-empty id as text".to_owned(),
            }),
        },
        K3_ELEMENTS => match value {
            PropertyValue::Text { .. } => Ok(()),
            _ => Err(PropertyError::Invalid {
                key: key.to_owned(),
                message: "must be the file's element list as text".to_owned(),
            }),
        },
        SOURCE_NAME => match value {
            PropertyValue::Text { .. } => Ok(()),
            _ => Err(PropertyError::Invalid {
                key: key.to_owned(),
                message: "must be the source's own name as text".to_owned(),
            }),
        },
        _ => Ok(()),
    }
}

/// Refuses an assignment of a class code the registry does not assign.
///
/// Loading goes through [`validate_property_value`] alone, so an unknown number from a file is kept
/// and the node reads as *not in the registry*; writing the key goes through this check, so the
/// registry stays the only assigner (ADR 0094). A family heading is not assignable and unclassified
/// is, because it is the default of every node.
fn validate_class_assignment(key: &str, value: &PropertyValue) -> Result<(), PropertyError> {
    if key != SYSTEM_CLASS {
        return Ok(());
    }
    match value {
        PropertyValue::Class { value } if !value.is_assignable() => Err(PropertyError::Invalid {
            key: key.to_owned(),
            message: format!("class {value} is not an assignable registry class"),
        }),
        _ => Ok(()),
    }
}

/// One property change applied to one node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PropertyChange {
    /// The node that receives the value.
    pub node: Id,
    /// The property key.
    pub key: String,
    /// The new typed value.
    pub value: PropertyValue,
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::fixtures::{class, millimetres};

    #[test]
    fn property_values_round_trip_by_kind() {
        let values = [
            PropertyValue::bool(true),
            PropertyValue::integer(-7),
            PropertyValue::length(millimetres(600)),
            PropertyValue::angle(Degrees::from_millidegrees(45_000)),
            PropertyValue::text("oak"),
            PropertyValue::choice("left", "Left"),
            PropertyValue::reference(Id::new(9).expect("id")),
            PropertyValue::class(class("10.11")),
            PropertyValue::structured(serde_json::json!({"width": 600})),
        ];
        for value in values {
            let json = serde_json::to_value(&value).expect("serialize property");
            assert_eq!(json["kind"], value.kind());
            let decoded: PropertyValue = serde_json::from_value(json).expect("deserialize property");
            assert_eq!(decoded, value);
        }
    }

    #[test]
    fn reserved_property_keys_reject_the_wrong_value_kind() {
        assert!(SYSTEM_COMPONENT.starts_with("component"));
        for key in [
            SYSTEM_COMPONENT,
            SYSTEM_CUTAWAY,
            SYSTEM_COMPARTMENT,
            SYSTEM_MANUAL,
            SYSTEM_CLASS,
            SYSTEM_PROTOTYPE_KIND,
            SYSTEM_PROTOTYPE_VERSION,
            SYSTEM_PROTOTYPE_PARAMETERS,
        ] {
            assert!(Properties::new().insert(key, PropertyValue::text("wrong")).is_err(), "{key} accepted text");
        }
        // `prototype.id` is the prototype's own slug as non-empty text (ADR 0315, Q3).
        assert!(Properties::new().insert(SYSTEM_PROTOTYPE_ID, PropertyValue::text("drawer-box")).is_ok());
        assert!(Properties::new().insert(SYSTEM_PROTOTYPE_CARD, PropertyValue::text("drawer-shop")).is_ok());
        assert!(
            Properties::new().insert(SYSTEM_PROTOTYPE_CARD, PropertyValue::integer(1)).is_err(),
            "prototype.card refuses a non-text value"
        );
        assert!(
            Properties::new().insert(SYSTEM_PROTOTYPE_ID, PropertyValue::integer(1)).is_err(),
            "prototype.id refuses a non-text value"
        );
        // `prototype.kind` is a reserved key whose value is text, and only three words fit.
        for kind in PrototypeKind::ALL {
            let mut properties = Properties::new();
            properties.insert(SYSTEM_PROTOTYPE_KIND, PropertyValue::text(kind.key())).expect("a prototype kind");
            assert_eq!(properties.prototype_kind(), Some(kind));
        }
        assert!(
            Properties::new().insert(SYSTEM_PROTOTYPE_KIND, PropertyValue::text("drawer")).is_err(),
            "a word outside the three kinds is refused"
        );
        let wrong = Properties::new().insert(SYSTEM_PROTOTYPE_KIND, PropertyValue::integer(1)).expect_err("an integer");
        assert!(wrong.to_string().contains("prototype.kind"), "the refusal names the key: {wrong}");
        let wrong = Properties::new().insert(SYSTEM_MANUAL, PropertyValue::text("yes")).expect_err("text");
        assert!(wrong.to_string().contains("must be a boolean"), "the refusal names the kind: {wrong}");
        let mut flags = Properties::new();
        assert!(!flags.compartment() && !flags.manual(), "absent flags are false");
        flags.insert(SYSTEM_COMPARTMENT, PropertyValue::bool(true)).expect("a compartment flag");
        flags.insert(SYSTEM_MANUAL, PropertyValue::bool(true)).expect("a manual flag");
        assert!(flags.compartment() && flags.manual());
        let mut flags = Properties::new();
        assert!(!flags.cutaway(), "an absent cutaway flag is false");
        flags.insert(SYSTEM_CUTAWAY, PropertyValue::bool(true)).expect("a cutaway flag");
        assert!(flags.cutaway());
        flags.insert(SYSTEM_CUTAWAY, PropertyValue::bool(false)).expect("a cleared flag");
        assert!(!flags.cutaway());
        // The import's two keys and a source alias are text, and nothing else.
        assert!(
            Properties::new().insert(K3_ELEMENTS, PropertyValue::text("Полка;264;270;16")).is_ok(),
            "the file's element list is kept as text"
        );
        assert!(
            Properties::new().insert(K3_ELEMENTS, PropertyValue::integer(1)).is_err(),
            "and an integer is not the list"
        );
        assert!(
            Properties::new().insert(SOURCE_NAME, PropertyValue::text("81_1")).is_ok(),
            "the source's own name is kept as text"
        );
        assert!(
            Properties::new().insert(SOURCE_NAME, PropertyValue::integer(1)).is_err(),
            "and an integer is not a source name"
        );
        let mut properties = Properties::new();
        properties.insert(SYSTEM_COMPONENT, PropertyValue::bool(false)).expect("component flag");
        properties.insert(SYSTEM_CLASS, PropertyValue::class(class("10.11"))).expect("class");
        properties.insert(SYSTEM_PROTOTYPE_ID, PropertyValue::text("drawer-box")).expect("prototype id");
        properties.insert(SYSTEM_PROTOTYPE_VERSION, PropertyValue::integer(1)).expect("prototype version");
        properties
            .insert(SYSTEM_PROTOTYPE_PARAMETERS, PropertyValue::structured(serde_json::json!({})))
            .expect("prototype parameters");
        assert_eq!(properties.keys().count(), 5);
    }

    #[test]
    fn an_unknown_class_is_refused_on_assignment_and_kept_on_load() {
        let unknown = class("20.01.09");
        assert!(!unknown.is_registered());
        assert!(Properties::new().insert(SYSTEM_CLASS, PropertyValue::class(unknown)).is_err());
        assert!(Properties::new().insert(SYSTEM_CLASS, PropertyValue::class(class("10"))).is_err(), "a family");

        let stored = serde_json::json!({ SYSTEM_CLASS: PropertyValue::class(unknown) });
        let loaded = Properties::deserialize(stored).expect("an unknown class still loads");
        assert_eq!(loaded.get(SYSTEM_CLASS), Some(&PropertyValue::class(unknown)));

        let family = serde_json::json!({ SYSTEM_CLASS: PropertyValue::class(class("10")) });
        Properties::deserialize(family).expect("a family code loads and reads as not assignable");
    }
}
