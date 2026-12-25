//! A workshop skill card: a validated record binding materials, methods and gaps to a prototype.
//!
//! A card is workspace data, never a document field (ADR 0192, J12). It names the catalogue records
//! its build uses, the workshop standards its numbers come from, the methods it applies and the
//! gaps it knowingly leaves, and it references one recorded prototype in the workshop library. The
//! engine resolves those bindings into `prototype.instantiate` values; the document keeps only the
//! card and prototype references the build wrote on its root node.
//!
//! Changes when: a card gains a binding kind or the workshop standards vocabulary grows.

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{ItemId, WorkshopProfile};

/// The schema this build reads and writes.
pub const SKILL_CARD_SCHEMA: u32 = 1;
/// The longest card id, material binding key or standard binding key, in characters.
pub const MAX_SKILL_CARD_KEY_CHARS: usize = 64;
/// The longest card name, material name, method or gap, in characters.
pub const MAX_SKILL_CARD_TEXT_CHARS: usize = 120;
/// The most material bindings one card may declare.
pub const MAX_SKILL_CARD_MATERIALS: usize = 64;
/// The most standard bindings one card may declare.
pub const MAX_SKILL_CARD_STANDARDS: usize = 64;
/// The most methods or gaps one card may declare.
pub const MAX_SKILL_CARD_NOTES: usize = 64;

/// Why a skill card or one of its bindings was refused.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum SkillCardError {
    /// The text is not JSON this build reads.
    #[error("{message}")]
    Json {
        /// The parser's own sentence.
        message: String,
    },
    /// The record declares another schema.
    #[error("skill card schema {found}, this build reads {SKILL_CARD_SCHEMA}")]
    Version {
        /// The version found.
        found: u32,
    },
    /// A key or identifier is empty or malformed.
    #[error("{field} `{value}` is not valid: {reason}")]
    InvalidKey {
        /// The field that failed.
        field: &'static str,
        /// The refused value.
        value: String,
        /// Why it failed.
        reason: &'static str,
    },
    /// A required text is empty or too long.
    #[error("{field} `{value}` must be 1..={limit} characters")]
    InvalidText {
        /// The field that failed.
        field: &'static str,
        /// The refused value.
        value: String,
        /// The longest accepted text.
        limit: usize,
    },
    /// A list is longer than its limit.
    #[error("{field} holds {count} rows, over the {limit} limit")]
    TooMany {
        /// The field that failed.
        field: &'static str,
        /// Its length.
        count: usize,
        /// The limit.
        limit: usize,
    },
    /// Two rows claim one key.
    #[error("{field} `{key}` is declared twice")]
    Duplicate {
        /// The field whose row repeated.
        field: &'static str,
        /// The repeated key.
        key: String,
    },
    /// A standard name is not one this build reads from the workshop profile.
    #[error("standard `{name}` is not a workshop profile field")]
    UnknownStandard {
        /// The refused standard name.
        name: String,
    },
}

/// One catalogue material a card binds to a prototype parameter or to its mechanism record.
///
/// `parameter` names a prototype parameter whose type is `item`, or the reserved word `mechanism`
/// for the mechanism record a prototype binds. `name` is the shop's word for the material and is
/// carried into a refusal when the catalogue does not hold `item`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillMaterial {
    /// The prototype parameter key, or `mechanism`.
    pub parameter: String,
    /// The catalogue record the build uses.
    pub item: ItemId,
    /// The workshop's name for the material, printed in a refusal.
    pub name: String,
}

/// One prototype parameter shown from a workshop profile standard.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillStandard {
    /// The prototype parameter key the number fills.
    pub parameter: String,
    /// The workshop standard name (`board-thickness`, `door-gap`, ...).
    pub standard: String,
}

/// A complete skill card record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillCard {
    /// The format schema this record carries.
    pub schema: u32,
    /// Stable card id (a lower-case kebab slug).
    pub id: String,
    /// User-visible card name.
    pub name: String,
    /// Stable id of the recorded prototype in the workshop library.
    pub prototype: String,
    /// Optional pinned prototype version; absent uses the library's current record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    /// Catalogue materials the build installs into prototype parameters.
    #[serde(default)]
    pub materials: Vec<SkillMaterial>,
    /// Prototype parameters whose numbers come from the workshop profile.
    #[serde(default)]
    pub standards: Vec<SkillStandard>,
    /// Construction methods the card applies, as the shop names them.
    #[serde(default)]
    pub methods: Vec<String>,
    /// Known gaps the card leaves open, as the shop names them.
    #[serde(default)]
    pub gaps: Vec<String>,
}

impl SkillCard {
    /// Parses JSON into a validated skill card.
    pub fn from_json(text: &str) -> Result<Self, SkillCardError> {
        let card: Self =
            serde_json::from_str(text).map_err(|error| SkillCardError::Json { message: error.to_string() })?;
        card.validate()?;
        Ok(card)
    }

    /// Serializes the card as stable pretty JSON.
    pub fn to_json(&self) -> Result<String, SkillCardError> {
        serde_json::to_string_pretty(self).map_err(|error| SkillCardError::Json { message: error.to_string() })
    }

    /// Validates the schema, identifiers, bindings and notes.
    pub fn validate(&self) -> Result<(), SkillCardError> {
        if self.schema != SKILL_CARD_SCHEMA {
            return Err(SkillCardError::Version { found: self.schema });
        }
        validate_key("a skill card id", &self.id)?;
        validate_text("a skill card name", &self.name)?;
        validate_key("a skill card prototype id", &self.prototype)?;
        if self.version == Some(0) {
            return Err(SkillCardError::InvalidKey {
                field: "a skill card prototype version",
                value: "0".to_owned(),
                reason: "must be at least 1",
            });
        }
        check_count("materials", self.materials.len(), MAX_SKILL_CARD_MATERIALS)?;
        check_count("standards", self.standards.len(), MAX_SKILL_CARD_STANDARDS)?;
        check_count("methods", self.methods.len(), MAX_SKILL_CARD_NOTES)?;
        check_count("gaps", self.gaps.len(), MAX_SKILL_CARD_NOTES)?;
        let mut keys = BTreeSet::new();
        for material in &self.materials {
            validate_key("a material parameter", &material.parameter)?;
            validate_text("a material name", &material.name)?;
            if !keys.insert(material.parameter.clone()) {
                return Err(SkillCardError::Duplicate {
                    field: "a material parameter",
                    key: material.parameter.clone(),
                });
            }
        }
        for binding in &self.standards {
            validate_key("a standard parameter", &binding.parameter)?;
            if !keys.insert(binding.parameter.clone()) {
                return Err(SkillCardError::Duplicate { field: "a parameter binding", key: binding.parameter.clone() });
            }
            if !is_standard_field(&binding.standard) {
                return Err(SkillCardError::UnknownStandard { name: binding.standard.clone() });
            }
        }
        validate_notes("a method", &self.methods)?;
        validate_notes("a gap", &self.gaps)?;
        Ok(())
    }
}

/// Whether `name` names a field of [`WorkshopProfile`] this build exposes as a standard.
///
/// Both spellings a card or a prototype formula may use are accepted: `board-thickness` and
/// `board_thickness`.
pub fn is_standard_field(name: &str) -> bool {
    standard_length(&WorkshopProfile::default(), name).is_some()
}

/// Reads one workshop standard by name from `profile`, for a length-valued standard.
pub fn standard_length(profile: &WorkshopProfile, name: &str) -> Option<units::Length> {
    match name {
        "board-thickness" | "board_thickness" => Some(profile.board_thickness),
        "shelf-gap" | "shelf_gap" => Some(profile.shelf_gap),
        "shelf-loose" | "shelf_loose" => Some(profile.shelf_loose),
        "door-gap" | "door_gap" => Some(profile.door_gap),
        "door-tolerance" | "door_tolerance" => Some(profile.door_tolerance),
        "rail-drop" | "rail_drop" => Some(profile.rail_drop),
        "rail-tolerance" | "rail_tolerance" => Some(profile.rail_tolerance),
        "rail-clearance" | "rail_clearance" => Some(profile.rail_clearance),
        "sheet-length" | "sheet_length" => Some(profile.sheet.length),
        "sheet-width" | "sheet_width" => Some(profile.sheet.width),
        _ => None,
    }
}

fn validate_key(field: &'static str, value: &str) -> Result<(), SkillCardError> {
    if value.is_empty() || value.chars().count() > MAX_SKILL_CARD_KEY_CHARS {
        return Err(SkillCardError::InvalidKey { field, value: value.to_owned(), reason: "must be 1..=64 characters" });
    }
    let valid = value.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        && value.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    if !valid {
        return Err(SkillCardError::InvalidKey {
            field,
            value: value.to_owned(),
            reason: "use lower-case ASCII letters, digits, `-` or `_`",
        });
    }
    Ok(())
}

fn validate_text(field: &'static str, value: &str) -> Result<(), SkillCardError> {
    if value.trim().is_empty() || value.chars().count() > MAX_SKILL_CARD_TEXT_CHARS {
        return Err(SkillCardError::InvalidText { field, value: value.to_owned(), limit: MAX_SKILL_CARD_TEXT_CHARS });
    }
    Ok(())
}

fn check_count(field: &'static str, count: usize, limit: usize) -> Result<(), SkillCardError> {
    if count > limit {
        return Err(SkillCardError::TooMany { field, count, limit });
    }
    Ok(())
}

fn validate_notes(field: &'static str, notes: &[String]) -> Result<(), SkillCardError> {
    let mut seen = BTreeSet::new();
    for note in notes {
        validate_text(field, note)?;
        if !seen.insert(note.as_str()) {
            return Err(SkillCardError::Duplicate { field, key: note.clone() });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use serde_json::json;

    use super::*;

    fn card() -> serde_json::Value {
        json!({
            "schema": 1,
            "id": "drawer-shop",
            "name": "Shop drawer",
            "prototype": "drawer-box",
            "materials": [
                {"parameter": "board", "item": "1-2", "name": "White melamine 18 mm"},
                {"parameter": "mechanism", "item": "1-305", "name": "Runner 450"}
            ],
            "standards": [
                {"parameter": "thickness", "standard": "board-thickness"}
            ],
            "methods": ["A drawer box from the shop's runner"],
            "gaps": ["No back grooving yet"]
        })
    }

    #[test]
    fn a_skill_card_round_trips_and_validates() {
        let text = card().to_string();
        let parsed = SkillCard::from_json(&text).expect("a valid card");
        assert_eq!(parsed.id, "drawer-shop");
        assert_eq!(parsed.materials.len(), 2);
        assert_eq!(parsed.standards.len(), 1);
        assert_eq!(parsed.methods.len(), 1);
        assert_eq!(parsed.gaps.len(), 1);
        let again = SkillCard::from_json(&parsed.to_json().expect("serialize")).expect("round trip");
        assert_eq!(parsed, again);
    }

    #[test]
    fn an_unknown_schema_unknown_field_and_unknown_standard_are_refused() {
        let mut wrong = card();
        wrong["schema"] = json!(2);
        assert!(SkillCard::from_json(&wrong.to_string()).expect_err("schema").to_string().contains("schema 2"));
        let mut unknown = card();
        unknown["mystery"] = json!(true);
        assert!(SkillCard::from_json(&unknown.to_string()).expect_err("unknown field").to_string().contains("mystery"));
        let mut standard = card();
        standard["standards"][0]["standard"] = json!("magic-width");
        let error = SkillCard::from_json(&standard.to_string()).expect_err("unknown standard");
        assert!(error.to_string().contains("magic-width"), "{error}");
    }

    #[test]
    fn duplicate_bindings_and_empty_names_are_refused() {
        let mut twice = card();
        twice["materials"][1]["parameter"] = json!("board");
        let error = SkillCard::from_json(&twice.to_string()).expect_err("duplicate");
        assert!(error.to_string().contains("board"), "{error}");
        let mut empty = card();
        empty["name"] = json!("  ");
        assert!(SkillCard::from_json(&empty.to_string()).is_err());
        let mut clash = card();
        clash["standards"][0]["parameter"] = json!("board");
        assert!(SkillCard::from_json(&clash.to_string()).is_err());
    }

    #[test]
    fn profile_standards_read_the_board_thickness_and_existing_gaps() {
        let profile =
            WorkshopProfile { board_thickness: units::Length::from_micrometres(25_000), ..WorkshopProfile::default() };
        assert_eq!(standard_length(&profile, "board-thickness"), Some(units::Length::from_micrometres(25_000)));
        assert_eq!(standard_length(&profile, "door_gap"), Some(profile.door_gap));
        assert_eq!(standard_length(&profile, "missing"), None);
        assert!(is_standard_field("board_thickness"));
    }
}
