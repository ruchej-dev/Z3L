//! A prototype record: a construction, a typed parameter card and a closed rule vocabulary
//! (`docs/domain/prototypes.md`, ADR 0315).
//!
//! A prototype is data, never a script: the engine expands it into commands, and the document keeps
//! only the materialised nodes plus the pinned `prototype.id`, `prototype.version` and
//! `prototype.parameters`. This module owns the format, its validation and its formula arithmetic;
//! it does no I/O and knows no catalogue record.
//!
//! Changes when: the closed rule vocabulary grows or a prototype field changes.

use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use units::Length;

use crate::{ClassCode, ItemId, PrototypeKind};

/// The schema this build reads and writes.
pub const PROTOTYPE_SCHEMA: u32 = 1;
/// The longest prototype id or parameter key, in characters.
pub const MAX_PROTOTYPE_KEY_CHARS: usize = 64;
/// The longest prototype name or step name, in characters.
pub const MAX_PROTOTYPE_NAME_CHARS: usize = 120;
/// The most parameters one prototype may declare.
pub const MAX_PROTOTYPE_PARAMETERS: usize = 128;
/// The most derived values one prototype may declare.
pub const MAX_PROTOTYPE_DERIVED: usize = 128;
/// The most steps one prototype may emit.
pub const MAX_PROTOTYPE_STEPS: usize = 128;
/// The deepest a formula may nest.
pub const MAX_FORMULA_DEPTH: usize = 32;
/// The largest number of leaves one formula may hold.
pub const MAX_FORMULA_NODES: usize = 256;
/// The deepest a step's parameters JSON may nest.
pub const MAX_PARAMS_DEPTH: usize = 32;
/// The largest magnitude a numeric value may carry.
pub const MAX_PROTOTYPE_NUMBER: i64 = 1_000_000_000_000;

/// Why a prototype or one of its values was refused.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum PrototypeError {
    /// The file is not JSON this build reads.
    #[error("{message}")]
    Json {
        /// The parser's own sentence.
        message: String,
    },
    /// The file declares another schema.
    #[error("prototype schema {found}, this build reads {PROTOTYPE_SCHEMA}")]
    Version {
        /// The version found.
        found: u32,
    },
    /// A key, name or label is empty or malformed.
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
    /// Two rows claim one key or name.
    #[error("{field} `{key}` is declared twice")]
    Duplicate {
        /// The field whose row repeated.
        field: &'static str,
        /// The repeated key.
        key: String,
    },
    /// A parameter's default or range does not match its type.
    #[error("parameter `{key}`: {reason}")]
    Parameter {
        /// The parameter that failed.
        key: String,
        /// What is wrong with it.
        reason: String,
    },
    /// A formula names something no parameter or earlier derived value declares.
    #[error("derived `{key}`: {reason}")]
    Formula {
        /// The derived value whose formula failed.
        key: String,
        /// What is wrong with the formula.
        reason: String,
    },
    /// A step is malformed or references a step that does not come before it.
    #[error("step `{step}`: {reason}")]
    Step {
        /// The step that failed.
        step: String,
        /// What is wrong with it.
        reason: String,
    },
    /// A value is outside the accepted range or has the wrong kind.
    #[error("{message}")]
    Value {
        /// The sentence describing the failure.
        message: String,
    },
}

/// One numeric value with its domain unit: a length in micrometres or a dimensionless number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Numeric {
    /// A physical length in micrometres.
    Length(i64),
    /// A dimensionless number or count.
    Number(i64),
}

impl Numeric {
    /// The raw base integer: micrometres for a length, the number itself otherwise.
    pub const fn value(self) -> i64 {
        match self {
            Self::Length(value) | Self::Number(value) => value,
        }
    }

    /// The value as a domain [`Length`], when it is one.
    pub const fn length(self) -> Option<Length> {
        match self {
            Self::Length(value) => Some(Length::from_micrometres(value)),
            Self::Number(_) => None,
        }
    }
}

/// What kind of value a parameter carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum PrototypeParameterType {
    /// A physical length in micrometres.
    Length,
    /// A signed number in its own base unit.
    Number,
    /// A non-negative count.
    Count,
    /// A flag.
    Bool,
    /// A short text.
    Text,
    /// A catalogue record id.
    Item,
}

/// A typed parameter value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", content = "value", rename_all = "kebab-case")]
pub enum PrototypeValue {
    /// A physical length in micrometres.
    Length(Length),
    /// A signed number.
    Number(i64),
    /// A non-negative count.
    Count(u64),
    /// A flag.
    Bool(bool),
    /// A text.
    Text(String),
    /// A catalogue record id.
    Item(ItemId),
}

impl PrototypeValue {
    /// The parameter type this value belongs to.
    pub const fn parameter_type(&self) -> PrototypeParameterType {
        match self {
            Self::Length(_) => PrototypeParameterType::Length,
            Self::Number(_) => PrototypeParameterType::Number,
            Self::Count(_) => PrototypeParameterType::Count,
            Self::Bool(_) => PrototypeParameterType::Bool,
            Self::Text(_) => PrototypeParameterType::Text,
            Self::Item(_) => PrototypeParameterType::Item,
        }
    }

    /// The value as a JSON scalar a command parameter can carry.
    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Self::Length(length) => serde_json::Value::from(length.micrometres()),
            Self::Number(number) => serde_json::Value::from(*number),
            Self::Count(count) => serde_json::Value::from(*count),
            Self::Bool(flag) => serde_json::Value::from(*flag),
            Self::Text(text) => serde_json::Value::from(text.clone()),
            Self::Item(item) => serde_json::Value::from(item.to_string()),
        }
    }

    /// The value as a numeric operand, when it is one.
    pub fn numeric(&self) -> Option<Numeric> {
        match self {
            Self::Length(length) => Some(Numeric::Length(length.micrometres())),
            Self::Number(number) => Some(Numeric::Number(*number)),
            Self::Count(count) => match i64::try_from(*count) {
                Ok(number) => Some(Numeric::Number(number)),
                Err(_) => None,
            },
            Self::Bool(_) | Self::Text(_) | Self::Item(_) => None,
        }
    }

    /// The value's range order key, for parameters of the same type.
    fn ordering(&self) -> Option<i64> {
        self.numeric().map(Numeric::value)
    }
}

/// The type of a formula's literal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FormulaUnit {
    /// A dimensionless number (the default).
    #[default]
    Number,
    /// A physical length in micrometres.
    Length,
}

/// A closed formula tree over named values: `+ − × ÷`, min/max and floor/ceil, nothing else.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Formula {
    /// A literal number; `unit = length` reads it as micrometres.
    Literal {
        /// The base integer value.
        value: i64,
        /// Whether the literal is a length or a dimensionless number.
        #[serde(default)]
        unit: FormulaUnit,
    },
    /// A named parameter, derived value, `mechanism.<property>` or `standard.<field>`.
    Name {
        /// The name to resolve.
        name: String,
    },
    /// Addition of two values of the same kind.
    Add {
        /// Left operand.
        left: Box<Formula>,
        /// Right operand.
        right: Box<Formula>,
    },
    /// Subtraction of two values of the same kind.
    Sub {
        /// Left operand.
        left: Box<Formula>,
        /// Right operand.
        right: Box<Formula>,
    },
    /// Multiplication; at most one operand is a length.
    Mul {
        /// Left operand.
        left: Box<Formula>,
        /// Right operand.
        right: Box<Formula>,
    },
    /// Division; a length divided by a number is a length, a length by a length a number.
    Div {
        /// Left operand.
        left: Box<Formula>,
        /// Right operand.
        right: Box<Formula>,
    },
    /// The smallest of the operands.
    Min {
        /// The operands.
        items: Vec<Formula>,
    },
    /// The largest of the operands.
    Max {
        /// The operands.
        items: Vec<Formula>,
    },
    /// Rounds toward negative infinity in the value's base unit.
    Floor {
        /// The operand.
        value: Box<Formula>,
    },
    /// Rounds toward positive infinity in the value's base unit.
    Ceil {
        /// The operand.
        value: Box<Formula>,
    },
}

impl Formula {
    /// Checks the tree's depth, size and reference names against `known`.
    fn validate(&self, key: &str, known: &BTreeSet<String>) -> Result<(), PrototypeError> {
        let mut nodes = 0usize;
        self.walk(0, &mut nodes, key, known)
    }

    fn walk(&self, depth: usize, nodes: &mut usize, key: &str, known: &BTreeSet<String>) -> Result<(), PrototypeError> {
        if depth > MAX_FORMULA_DEPTH {
            return Err(PrototypeError::Formula {
                key: key.to_owned(),
                reason: format!("the formula nests deeper than {MAX_FORMULA_DEPTH} levels"),
            });
        }
        *nodes = nodes.saturating_add(1);
        if *nodes > MAX_FORMULA_NODES {
            return Err(PrototypeError::Formula {
                key: key.to_owned(),
                reason: format!("the formula holds more than {MAX_FORMULA_NODES} nodes"),
            });
        }
        match self {
            Self::Literal { value, .. } => {
                if value.unsigned_abs() > MAX_PROTOTYPE_NUMBER.unsigned_abs() {
                    return Err(PrototypeError::Formula {
                        key: key.to_owned(),
                        reason: format!("the literal {value} is outside the prototype number range"),
                    });
                }
            }
            Self::Name { name } => {
                if !known.contains(name) {
                    return Err(PrototypeError::Formula {
                        key: key.to_owned(),
                        reason: format!(
                            "`{name}` is not a parameter, an earlier derived value, a mechanism property or a standard"
                        ),
                    });
                }
            }
            Self::Add { left, right }
            | Self::Sub { left, right }
            | Self::Mul { left, right }
            | Self::Div { left, right } => {
                left.walk(depth + 1, nodes, key, known)?;
                right.walk(depth + 1, nodes, key, known)?;
            }
            Self::Min { items } | Self::Max { items } => {
                if items.is_empty() {
                    return Err(PrototypeError::Formula {
                        key: key.to_owned(),
                        reason: "min/max needs at least one operand".to_owned(),
                    });
                }
                for item in items {
                    item.walk(depth + 1, nodes, key, known)?;
                }
            }
            Self::Floor { value } | Self::Ceil { value } => value.walk(depth + 1, nodes, key, known)?,
        }
        Ok(())
    }

    /// Evaluates the formula with `lookup` resolving every name.
    pub fn evaluate<F>(&self, lookup: &F) -> Result<Numeric, PrototypeError>
    where
        F: Fn(&str) -> Result<Numeric, String>,
    {
        match self {
            Self::Literal { value, unit } => Ok(match unit {
                FormulaUnit::Length => Numeric::Length(*value),
                FormulaUnit::Number => Numeric::Number(*value),
            }),
            Self::Name { name } => lookup(name).map_err(|reason| PrototypeError::Value { message: reason }),
            Self::Add { left, right } => {
                let (left, right) = (left.evaluate(lookup)?, right.evaluate(lookup)?);
                same_kind(left, right, |a, b| a.checked_add(b), "add")
            }
            Self::Sub { left, right } => {
                let (left, right) = (left.evaluate(lookup)?, right.evaluate(lookup)?);
                same_kind(left, right, |a, b| a.checked_sub(b), "subtract")
            }
            Self::Mul { left, right } => {
                let (left, right) = (left.evaluate(lookup)?, right.evaluate(lookup)?);
                match (left, right) {
                    (Numeric::Number(a), Numeric::Number(b)) => checked(a.checked_mul(b), Numeric::Number),
                    (Numeric::Length(a), Numeric::Number(b)) | (Numeric::Number(b), Numeric::Length(a)) => {
                        checked(a.checked_mul(b), Numeric::Length)
                    }
                    (Numeric::Length(_), Numeric::Length(_)) => {
                        Err(PrototypeError::Value { message: "cannot multiply a length by a length".to_owned() })
                    }
                }
            }
            Self::Div { left, right } => {
                let (left, right) = (left.evaluate(lookup)?, right.evaluate(lookup)?);
                if right.value() == 0 {
                    return Err(PrototypeError::Value { message: "division by zero in a formula".to_owned() });
                }
                match (left, right) {
                    (Numeric::Number(a), Numeric::Number(b)) => checked(a.checked_div(b), Numeric::Number),
                    (Numeric::Length(a), Numeric::Number(b)) => checked(a.checked_div(b), Numeric::Length),
                    (Numeric::Number(_), Numeric::Length(_)) => {
                        Err(PrototypeError::Value { message: "cannot divide a number by a length".to_owned() })
                    }
                    (Numeric::Length(a), Numeric::Length(b)) => checked(a.checked_div(b), Numeric::Number),
                }
            }
            Self::Min { items } => {
                let mut values = items.iter().map(|item| item.evaluate(lookup));
                let first = values
                    .next()
                    .transpose()?
                    .ok_or_else(|| PrototypeError::Value { message: "min needs at least one operand".to_owned() })?;
                let mut best = first;
                for value in values {
                    let value = value?;
                    if !same_kind_as(best, value) {
                        return Err(PrototypeError::Value { message: "min mixes a length and a number".to_owned() });
                    }
                    if value.value() < best.value() {
                        best = value;
                    }
                }
                Ok(best)
            }
            Self::Max { items } => {
                let mut values = items.iter().map(|item| item.evaluate(lookup));
                let first = values
                    .next()
                    .transpose()?
                    .ok_or_else(|| PrototypeError::Value { message: "max needs at least one operand".to_owned() })?;
                let mut best = first;
                for value in values {
                    let value = value?;
                    if !same_kind_as(best, value) {
                        return Err(PrototypeError::Value { message: "max mixes a length and a number".to_owned() });
                    }
                    if value.value() > best.value() {
                        best = value;
                    }
                }
                Ok(best)
            }
            Self::Floor { value } => {
                let value = value.evaluate(lookup)?;
                // Values are already whole base units: micrometres or integers.
                Ok(value)
            }
            Self::Ceil { value } => value.evaluate(lookup),
        }
    }
}

fn checked(value: Option<i64>, wrap: fn(i64) -> Numeric) -> Result<Numeric, PrototypeError> {
    match value {
        Some(value) if value.unsigned_abs() <= MAX_PROTOTYPE_NUMBER.unsigned_abs() => Ok(wrap(value)),
        _ => Err(PrototypeError::Value {
            message: "formula arithmetic overflowed the prototype number range".to_owned(),
        }),
    }
}

fn same_kind(
    left: Numeric,
    right: Numeric,
    op: fn(i64, i64) -> Option<i64>,
    verb: &str,
) -> Result<Numeric, PrototypeError> {
    if !same_kind_as(left, right) {
        return Err(PrototypeError::Value { message: format!("cannot {verb} a length and a number") });
    }
    let wrap: fn(i64) -> Numeric = match left {
        Numeric::Length(_) => Numeric::Length,
        Numeric::Number(_) => Numeric::Number,
    };
    checked(op(left.value(), right.value()), wrap)
}

fn same_kind_as(left: Numeric, right: Numeric) -> bool {
    matches!((left, right), (Numeric::Length(_), Numeric::Length(_)) | (Numeric::Number(_), Numeric::Number(_)))
}

/// The mechanism record a prototype's numbers come from: a class the record must carry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MechanismBinding {
    /// The word the interface shows for the mechanism role (`runner`, `hinge`).
    pub role: String,
    /// The class the record in the directory must carry.
    #[serde(with = "class_text")]
    pub class: ClassCode,
    /// The record property slugs exposed as `mechanism.<slug>`; empty exposes every property.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<String>,
}

/// One typed parameter a card fills.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrototypeParameter {
    /// Stable key a formula and a step refer to.
    pub key: String,
    /// User-visible label.
    pub name: String,
    /// The value type.
    #[serde(rename = "type")]
    pub ty: PrototypeParameterType,
    /// Default value, used when the card leaves the field empty.
    pub default: PrototypeValue,
    /// Optional inclusive lower bound, matching the type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<PrototypeValue>,
    /// Optional inclusive upper bound, matching the type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<PrototypeValue>,
    /// Optional card group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

impl PrototypeParameter {
    /// Checks the default, the bounds and the group of one parameter.
    fn validate(&self) -> Result<(), PrototypeError> {
        validate_key("a parameter key", &self.key)?;
        validate_text("a parameter name", &self.name, MAX_PROTOTYPE_NAME_CHARS)?;
        if self.default.parameter_type() != self.ty {
            return Err(PrototypeError::Parameter {
                key: self.key.clone(),
                reason: format!(
                    "the default is {} but the type is {}",
                    type_name(self.default.parameter_type()),
                    type_name(self.ty)
                ),
            });
        }
        for (which, bound) in [("min", &self.min), ("max", &self.max)] {
            if let Some(bound) = bound {
                if bound.parameter_type() != self.ty {
                    return Err(PrototypeError::Parameter {
                        key: self.key.clone(),
                        reason: format!(
                            "`{which}` is {} but the type is {}",
                            type_name(bound.parameter_type()),
                            type_name(self.ty)
                        ),
                    });
                }
                if !self.ty_ordered() {
                    return Err(PrototypeError::Parameter {
                        key: self.key.clone(),
                        reason: format!("`{which}` is a range bound on a non-numeric parameter"),
                    });
                }
            }
        }
        if let (Some(min), Some(max)) = (&self.min, &self.max)
            && let (Some(low), Some(high)) = (min.ordering(), max.ordering())
            && low > high
        {
            return Err(PrototypeError::Parameter {
                key: self.key.clone(),
                reason: format!("`min` {low} is greater than `max` {high}"),
            });
        }
        if let (Some(value), Some(min), Some(max)) = (
            self.default.ordering(),
            self.min.as_ref().and_then(PrototypeValue::ordering),
            self.max.as_ref().and_then(PrototypeValue::ordering),
        ) {
            if value < min || value > max {
                return Err(PrototypeError::Parameter {
                    key: self.key.clone(),
                    reason: format!("the default {value} is outside {min}..={max}"),
                });
            }
        } else if let Some(value) = self.default.ordering() {
            if let Some(min) = self.min.as_ref().and_then(PrototypeValue::ordering)
                && value < min
            {
                return Err(PrototypeError::Parameter {
                    key: self.key.clone(),
                    reason: format!("the default {value} is below min {min}"),
                });
            }
            if let Some(max) = self.max.as_ref().and_then(PrototypeValue::ordering)
                && value > max
            {
                return Err(PrototypeError::Parameter {
                    key: self.key.clone(),
                    reason: format!("the default {value} is above max {max}"),
                });
            }
        }
        if let Some(group) = &self.group {
            validate_text("a parameter group", group, MAX_PROTOTYPE_NAME_CHARS)?;
        }
        Ok(())
    }

    /// Checks one value against this parameter's type and inclusive range.
    pub fn check_value(&self, value: &PrototypeValue) -> Result<(), PrototypeError> {
        if value.parameter_type() != self.ty {
            return Err(PrototypeError::Parameter {
                key: self.key.clone(),
                reason: format!(
                    "the value is {} but the parameter is {}",
                    type_name(value.parameter_type()),
                    type_name(self.ty)
                ),
            });
        }
        if let Some(number) = value.ordering() {
            if let Some(min) = self.min.as_ref().and_then(PrototypeValue::ordering)
                && number < min
            {
                return Err(PrototypeError::Parameter {
                    key: self.key.clone(),
                    reason: format!("{number} is below min {min}"),
                });
            }
            if let Some(max) = self.max.as_ref().and_then(PrototypeValue::ordering)
                && number > max
            {
                return Err(PrototypeError::Parameter {
                    key: self.key.clone(),
                    reason: format!("{number} is above max {max}"),
                });
            }
        }
        Ok(())
    }

    const fn ty_ordered(&self) -> bool {
        matches!(
            self.ty,
            PrototypeParameterType::Length | PrototypeParameterType::Number | PrototypeParameterType::Count
        )
    }
}

/// A derived value: a named formula the steps and other derivations read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrototypeDerived {
    /// Stable key the steps and later derivations refer to.
    pub key: String,
    /// The formula.
    pub formula: Formula,
}

/// One named command step of the construction.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrototypeStep {
    /// Unique step name a later step refers to as `{"$step": "<name>"}`.
    pub name: String,
    /// Stable id of the engine command this step dispatches.
    pub command: String,
    /// The command's parameters, with values bound by `{"$param": ...}`, `{"$formula": ...}`
    /// or `{"$step": ...}`.
    pub params: serde_json::Value,
}

/// A complete prototype record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prototype {
    /// The format schema this record carries.
    pub schema: u32,
    /// Stable prototype id (a lower-case kebab slug).
    pub id: String,
    /// The prototype's own version, pinned by every instance.
    pub version: u32,
    /// Case, fit-out or assembly unit.
    pub kind: PrototypeKind,
    /// User-visible name.
    pub name: String,
    /// The catalogue mechanism record that dictates some of the numbers, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mechanism: Option<MechanismBinding>,
    /// The typed card fields.
    #[serde(default)]
    pub parameters: Vec<PrototypeParameter>,
    /// The derived values in evaluation order.
    #[serde(default)]
    pub derived: Vec<PrototypeDerived>,
    /// The command steps in execution order.
    pub steps: Vec<PrototypeStep>,
}

impl Prototype {
    /// Parses JSON into a validated prototype.
    pub fn from_json(text: &str) -> Result<Self, PrototypeError> {
        let prototype: Self =
            serde_json::from_str(text).map_err(|error| PrototypeError::Json { message: error.to_string() })?;
        prototype.validate()?;
        Ok(prototype)
    }

    /// Serializes the prototype as stable pretty JSON.
    pub fn to_json(&self) -> Result<String, PrototypeError> {
        serde_json::to_string_pretty(self).map_err(|error| PrototypeError::Json { message: error.to_string() })
    }

    /// Validates every field, key, parameter, formula reference and step reference.
    pub fn validate(&self) -> Result<(), PrototypeError> {
        if self.schema != PROTOTYPE_SCHEMA {
            return Err(PrototypeError::Version { found: self.schema });
        }
        validate_key("a prototype id", &self.id)?;
        if self.version == 0 {
            return Err(PrototypeError::InvalidKey {
                field: "a prototype version",
                value: "0".to_owned(),
                reason: "must be at least 1",
            });
        }
        validate_text("a prototype name", &self.name, MAX_PROTOTYPE_NAME_CHARS)?;
        if self.parameters.len() > MAX_PROTOTYPE_PARAMETERS {
            return Err(PrototypeError::TooMany {
                field: "parameters",
                count: self.parameters.len(),
                limit: MAX_PROTOTYPE_PARAMETERS,
            });
        }
        if self.derived.len() > MAX_PROTOTYPE_DERIVED {
            return Err(PrototypeError::TooMany {
                field: "derived",
                count: self.derived.len(),
                limit: MAX_PROTOTYPE_DERIVED,
            });
        }
        if self.steps.is_empty() || self.steps.len() > MAX_PROTOTYPE_STEPS {
            return Err(PrototypeError::TooMany {
                field: "steps",
                count: self.steps.len(),
                limit: MAX_PROTOTYPE_STEPS,
            });
        }
        if let Some(mechanism) = &self.mechanism {
            validate_key("a mechanism role", &mechanism.role)?;
            if !mechanism.class.is_assignable() {
                return Err(PrototypeError::InvalidKey {
                    field: "a mechanism class",
                    value: mechanism.class.to_string(),
                    reason: "is not an assignable class of this build",
                });
            }
            let mut seen = BTreeSet::new();
            for property in &mechanism.properties {
                validate_key("a mechanism property", property)?;
                if !seen.insert(property.clone()) {
                    return Err(PrototypeError::Duplicate { field: "a mechanism property", key: property.clone() });
                }
            }
        }
        let mut param_keys = BTreeSet::new();
        for parameter in &self.parameters {
            parameter.validate()?;
            if !param_keys.insert(parameter.key.clone()) {
                return Err(PrototypeError::Duplicate { field: "a parameter", key: parameter.key.clone() });
            }
        }
        let mut known: BTreeSet<String> = param_keys.clone();
        if let Some(mechanism) = &self.mechanism {
            if mechanism.properties.is_empty() {
                // Any mechanism property is a legal name, checked against the record at expansion.
            } else {
                for property in &mechanism.properties {
                    known.insert(format!("mechanism.{property}"));
                }
            }
        }
        let mut derived_keys = BTreeSet::new();
        for derived in &self.derived {
            validate_key("a derived key", &derived.key)?;
            if !derived_keys.insert(derived.key.clone()) || param_keys.contains(&derived.key) {
                return Err(PrototypeError::Duplicate { field: "a derived key", key: derived.key.clone() });
            }
            derived.formula.validate(&derived.key, &known)?;
            known.insert(derived.key.clone());
        }
        let mut step_names = BTreeSet::new();
        for step in &self.steps {
            validate_text("a step name", &step.name, MAX_PROTOTYPE_NAME_CHARS)?;
            if !step_names.insert(step.name.clone()) {
                return Err(PrototypeError::Duplicate { field: "a step name", key: step.name.clone() });
            }
            if !valid_command(&step.command) {
                return Err(PrototypeError::Step {
                    step: step.name.clone(),
                    reason: format!("command `{}` is not a command id", step.command),
                });
            }
            if !step.params.is_object() {
                return Err(PrototypeError::Step {
                    step: step.name.clone(),
                    reason: "params must be a JSON object".to_owned(),
                });
            }
            let mut depth = 0usize;
            validate_params(&step.params, &step.name, &known, &derived_keys, &step_names, true, &mut depth)?;
        }
        Ok(())
    }

    /// The default parameter values of the card.
    pub fn defaults(&self) -> BTreeMap<String, PrototypeValue> {
        self.parameters.iter().map(|parameter| (parameter.key.clone(), parameter.default.clone())).collect()
    }

    /// Looks up one parameter declaration.
    pub fn parameter(&self, key: &str) -> Option<&PrototypeParameter> {
        self.parameters.iter().find(|parameter| parameter.key == key)
    }
}

fn validate_params(
    value: &serde_json::Value,
    step: &str,
    known: &BTreeSet<String>,
    derived: &BTreeSet<String>,
    steps: &BTreeSet<String>,
    current_is_new: bool,
    depth: &mut usize,
) -> Result<(), PrototypeError> {
    *depth = depth.saturating_add(1);
    if *depth > MAX_PARAMS_DEPTH {
        return Err(PrototypeError::Step { step: step.to_owned(), reason: "params nest too deeply".to_owned() });
    }
    let fail = |reason: String| PrototypeError::Step { step: step.to_owned(), reason };
    match value {
        serde_json::Value::Object(map) => {
            if map.len() == 1 {
                if let Some(flag) = map.get("$root") {
                    if *flag != serde_json::Value::Bool(true) {
                        return Err(fail("`$root` must be `true`".to_owned()));
                    }
                    *depth -= 1;
                    return Ok(());
                }
                if let Some(flag) = map.get("$parent") {
                    if *flag != serde_json::Value::Bool(true) {
                        return Err(fail("`$parent` must be `true`".to_owned()));
                    }
                    *depth -= 1;
                    return Ok(());
                }
                if let Some(name) = map.get("$param").and_then(serde_json::Value::as_str) {
                    if !known.contains(name)
                        && !derived.contains(name)
                        && !name.starts_with("mechanism.")
                        && !name.starts_with("standard.")
                    {
                        return Err(fail(format!(
                            "`$param` names `{name}`, which no parameter or earlier derived value declares"
                        )));
                    }
                    *depth -= 1;
                    return Ok(());
                }
                if let Some(step_name) = map.get("$step").and_then(serde_json::Value::as_str) {
                    if !steps.contains(step_name) || (current_is_new && step_name == step) {
                        return Err(fail(format!("`$step` names `{step_name}`, which is not an earlier step")));
                    }
                    *depth -= 1;
                    return Ok(());
                }
                if let Some(formula) = map.get("$formula") {
                    let formula: Formula = serde_json::from_value(formula.clone())
                        .map_err(|error| fail(format!("`$formula` is not a formula: {error}")))?;
                    formula.validate(step, known)?;
                    *depth -= 1;
                    return Ok(());
                }
            }
            for inner in map.values() {
                validate_params(inner, step, known, derived, steps, current_is_new, depth)?;
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                validate_params(item, step, known, derived, steps, current_is_new, depth)?;
            }
        }
        _ => {}
    }
    *depth -= 1;
    Ok(())
}

/// Reads and writes a class as its dotted code (`50.03.02`) rather than its raw integer.
mod class_text {
    use std::str::FromStr;

    use serde::{Deserialize, Deserializer, Serializer};

    use crate::ClassCode;

    pub fn serialize<S: Serializer>(class: &ClassCode, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&class.to_string())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<ClassCode, D::Error> {
        let text = String::deserialize(deserializer)?;
        ClassCode::from_str(&text).map_err(serde::de::Error::custom)
    }
}

fn validate_key(field: &'static str, value: &str) -> Result<(), PrototypeError> {
    if value.is_empty() || value.chars().count() > MAX_PROTOTYPE_KEY_CHARS {
        return Err(PrototypeError::InvalidKey { field, value: value.to_owned(), reason: "must be 1..=64 characters" });
    }
    let valid = value.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        && value.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    if !valid {
        return Err(PrototypeError::InvalidKey {
            field,
            value: value.to_owned(),
            reason: "use lower-case ASCII letters, digits, `-` or `_`",
        });
    }
    Ok(())
}

fn validate_text(field: &'static str, value: &str, limit: usize) -> Result<(), PrototypeError> {
    let length = value.chars().count();
    if value.trim().is_empty() || length > limit {
        return Err(PrototypeError::InvalidText { field, value: value.to_owned(), limit });
    }
    Ok(())
}

fn valid_command(command: &str) -> bool {
    !command.is_empty()
        && command.len() <= 128
        && command.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '_' || c == '-')
}

fn type_name(ty: PrototypeParameterType) -> &'static str {
    match ty {
        PrototypeParameterType::Length => "length",
        PrototypeParameterType::Number => "number",
        PrototypeParameterType::Count => "count",
        PrototypeParameterType::Bool => "bool",
        PrototypeParameterType::Text => "text",
        PrototypeParameterType::Item => "item",
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use serde_json::json;

    use super::*;

    fn drawer() -> serde_json::Value {
        json!({
            "schema": 1,
            "id": "drawer-box",
            "version": 1,
            "kind": "assembly",
            "name": "Drawer box",
            "mechanism": {"role": "runner", "class": "50.03.02", "properties": ["extension", "width", "depth"]},
            "parameters": [
                {"key": "width", "name": "Width", "type": "length", "default": {"type": "length", "value": 600000}, "min": {"type": "length", "value": 150000}},
                {"key": "thickness", "name": "Board thickness", "type": "length", "default": {"type": "length", "value": 18000}}
            ],
            "derived": [
                {"key": "length", "formula": {"op": "name", "name": "mechanism.extension"}},
                {"key": "inner", "formula": {"op": "sub", "left": {"op": "name", "name": "width"}, "right": {"op": "mul", "left": {"op": "literal", "value": 2}, "right": {"op": "name", "name": "thickness"}}}}
            ],
            "steps": [
                {"name": "box", "command": "assembly.create", "params": {"parent": 1, "name": "Drawer", "placement": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]}}},
                {"name": "side", "command": "panel.create", "params": {"parent": {"$step": "box"}, "name": "Side", "nominal_size": {"length": {"$param": "length"}, "width": {"$param": "thickness"}}}}
            ]
        })
    }

    #[test]
    fn a_valid_prototype_round_trips_and_validates() {
        let text = serde_json::to_string(&drawer()).expect("json");
        let prototype = Prototype::from_json(&text).expect("valid prototype");
        assert_eq!(prototype.id, "drawer-box");
        assert_eq!(prototype.kind, PrototypeKind::Assembly);
        assert_eq!(prototype.defaults().len(), 2);
        let again = Prototype::from_json(&prototype.to_json().expect("serialize")).expect("round trip");
        assert_eq!(prototype, again);
    }

    #[test]
    fn an_unknown_schema_and_unknown_field_are_readable_refusals() {
        let mut wrong = drawer();
        wrong["schema"] = json!(2);
        let err = Prototype::from_json(&wrong.to_string()).expect_err("schema");
        assert!(err.to_string().contains("schema 2"), "{err}");
        let mut unknown = drawer();
        unknown["mystery"] = json!(true);
        let err = Prototype::from_json(&unknown.to_string()).expect_err("unknown field");
        assert!(err.to_string().contains("mystery"), "{err}");
    }

    #[test]
    fn a_formula_reference_must_name_a_parameter_or_earlier_derived_value() {
        let mut later = drawer();
        later["derived"][0]["formula"]["name"] = json!("later");
        let err = Prototype::from_json(&later.to_string()).expect_err("reference");
        assert!(err.to_string().contains("later"), "{err}");
        let mut missing = drawer();
        missing["derived"][1]["formula"] = json!({"op": "name", "name": "missing"});
        let err = Prototype::from_json(&missing.to_string()).expect_err("reference");
        assert!(err.to_string().contains("missing"), "{err}");
    }

    #[test]
    fn a_parameter_default_outside_its_range_is_refused() {
        let mut wrong = drawer();
        wrong["parameters"][0]["default"]["value"] = json!(100000);
        let err = Prototype::from_json(&wrong.to_string()).expect_err("range");
        assert!(err.to_string().contains("width"), "{err}");
    }

    #[test]
    fn a_step_reference_must_point_to_an_earlier_step() {
        let mut wrong = drawer();
        wrong["steps"][1]["params"]["parent"] = json!({"$step": "later"});
        let err = Prototype::from_json(&wrong.to_string()).expect_err("step ref");
        assert!(err.to_string().contains("later"), "{err}");
    }

    #[test]
    fn formula_arithmetic_keeps_lengths_and_numbers_apart() {
        let lookup = |name: &str| -> Result<Numeric, String> {
            match name {
                "width" => Ok(Numeric::Length(600_000)),
                "thickness" => Ok(Numeric::Length(2_000)),
                "extension" => Ok(Numeric::Length(450_000)),
                "count" => Ok(Numeric::Number(2)),
                _ => Err(format!("unknown `{name}`")),
            }
        };
        let formula: Formula = serde_json::from_value(json!({
            "op": "sub",
            "left": {"op": "name", "name": "width"},
            "right": {"op": "mul", "left": {"op": "literal", "value": 2}, "right": {"op": "name", "name": "thickness"}}
        }))
        .expect("formula");
        assert_eq!(formula.evaluate(&lookup).expect("evaluate"), Numeric::Length(596_000));
        let mixed: Formula = serde_json::from_value(
            json!({"op": "add", "left": {"op": "name", "name": "width"}, "right": {"op": "name", "name": "count"}}),
        )
        .expect("formula");
        assert!(mixed.evaluate(&lookup).is_err());
        let div: Formula = serde_json::from_value(
            json!({"op": "div", "left": {"op": "name", "name": "width"}, "right": {"op": "literal", "value": 2}}),
        )
        .expect("formula");
        assert_eq!(div.evaluate(&lookup).expect("length / number"), Numeric::Length(300_000));
    }
}
