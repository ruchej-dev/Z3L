//! Expand a recorded prototype into document commands in one undo entry (Q3, ADR 0315).
//!
//! A prototype is data: its card parameters and derived formulas are evaluated here, the mechanism
//! record's numbers enter as `mechanism.<property>`, and each named step is dispatched in order
//! through the ordinary command registry on the same working copy. The session wraps the whole
//! command in one undo entry, so a refusal leaves nothing of the prototype in the document.

use std::collections::BTreeMap;

use catalog::{PrototypeLibrary, mechanism_numeric};
use model::{
    Formula, Id, ItemId, Numeric, Placement, Prototype, PrototypeParameterType, PrototypeValue, SYSTEM_PROTOTYPE_CARD,
    SYSTEM_PROTOTYPE_ID, SYSTEM_PROTOTYPE_KIND, SYSTEM_PROTOTYPE_PARAMETERS, SYSTEM_PROTOTYPE_VERSION,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use text::Message;

use crate::commands::{CommandError, CommandOutcome, CommandRegistry, CommandSpec, Deps};
use crate::node_cmds::parse;
use crate::session::Session;

/// Stable id of the prototype instantiation command.
pub const PROTOTYPE_INSTANTIATE_ID: &str = "prototype.instantiate";
/// User-facing label of the prototype instantiation command.
pub const PROTOTYPE_INSTANTIATE_LABEL: Message = Message::CmdInstantiatePrototype;
/// Stable id of the skill-card build command.
pub const SKILL_CARD_BUILD_ID: &str = "skill_card.build";
/// User-facing label of the skill-card build command.
pub const SKILL_CARD_BUILD_LABEL: Message = Message::CmdBuildSkillCard;

/// Parameters for `prototype.instantiate`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PrototypeInstantiate {
    /// Container that receives the prototype's root node.
    pub parent: Id,
    /// Stable id of the prototype record in the library.
    pub prototype: String,
    /// Optional pinned version; absent uses the library's current record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    /// The catalogue mechanism record that dictates the numbers, required when the prototype binds
    /// one (a runner for a drawer, a hinge for a door).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mechanism: Option<ItemId>,
    /// Card values that override the prototype's defaults.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parameters: BTreeMap<String, PrototypeValue>,
    /// Optional placement of the root node, replacing the first step's placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<Placement>,
    /// Optional name of the root node, replacing the first step's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Parameters for `skill_card.build`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillCardBuild {
    /// Container that receives the prototype's root node.
    pub parent: Id,
    /// Stable id of the skill card in the workshop library.
    pub card: String,
    /// Optional placement of the root node, replacing the first step's placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<Placement>,
    /// Optional name of the root node, replacing the first step's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// The refusal vocabulary of prototype expansion, rendered into the command error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrototypeInstantiateError {
    /// Unknown prototype id or pinned version.
    Missing(String),
    /// The prototype was refused by its own validation.
    Invalid(String),
    /// The mechanism record is missing or wrong.
    Mechanism(String),
    /// A parameter override was refused.
    Parameter(String),
    /// A formula or step could not be evaluated.
    Expand(String),
    /// One command step refused.
    Step(String),
}

impl std::fmt::Display for PrototypeInstantiateError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(message)
            | Self::Invalid(message)
            | Self::Mechanism(message)
            | Self::Parameter(message)
            | Self::Expand(message)
            | Self::Step(message) => formatter.write_str(message),
        }
    }
}

fn refusal(error: PrototypeInstantiateError) -> CommandError {
    CommandError::InvalidParams { command: PROTOTYPE_INSTANTIATE_ID, message: error.to_string() }
}

/// The `prototype.instantiate` command.
pub(crate) const INSTANTIATE: CommandSpec = CommandSpec::new::<PrototypeInstantiate>(
    PROTOTYPE_INSTANTIATE_ID,
    PROTOTYPE_INSTANTIATE_LABEL,
    instantiate_enabled,
    instantiate_run,
);

fn instantiate_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<PrototypeInstantiate>(params, PROTOTYPE_INSTANTIATE_ID) else {
        return false;
    };
    session.project().is_container(params.parent) && session.prototypes().get(&params.prototype).is_some()
}

/// The `skill_card.build` command: resolve a workshop card and instantiate its referenced prototype.
pub(crate) const SKILL_CARD_BUILD: CommandSpec =
    CommandSpec::new::<SkillCardBuild>(SKILL_CARD_BUILD_ID, SKILL_CARD_BUILD_LABEL, card_build_enabled, card_build_run);

fn card_build_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<SkillCardBuild>(params, SKILL_CARD_BUILD_ID) else {
        return false;
    };
    session.project().is_container(params.parent) && session.skill_cards().get(&params.card).is_some()
}

fn instantiate_run(
    project: &mut model::Project,
    deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<PrototypeInstantiate>(params, PROTOTYPE_INSTANTIATE_ID)?;
    if !project.is_container(params.parent) {
        return Err(refusal(PrototypeInstantiateError::Missing(format!(
            "parent {} is not a container in this document",
            params.parent
        ))));
    }
    let prototype = resolve_prototype(deps.prototypes, &params)?;
    let resolved = Resolved::build(&prototype, &params, deps, project)?;
    let root = expand(project, deps, &prototype, &resolved, &params)?;
    pin_root(project, root, &prototype, &resolved, None)?;
    Ok(CommandOutcome::created(root))
}

/// Writes the prototype facts a node keeps, plus the skill card id when one built it (J12).
///
/// The card itself stays in the workshop library: the document stores the reference only.
fn pin_root(
    project: &mut model::Project,
    root: Id,
    prototype: &Prototype,
    resolved: &Resolved,
    card: Option<&str>,
) -> Result<(), CommandError> {
    let parameters = Value::Object(
        resolved.parameters.iter().map(|(key, value)| (key.clone(), value.to_json())).collect::<Map<String, Value>>(),
    );
    let mut changes = vec![
        model::PropertyChange {
            node: root,
            key: SYSTEM_PROTOTYPE_ID.to_owned(),
            value: model::PropertyValue::text(&prototype.id),
        },
        model::PropertyChange {
            node: root,
            key: SYSTEM_PROTOTYPE_VERSION.to_owned(),
            value: model::PropertyValue::integer(i64::from(prototype.version)),
        },
        model::PropertyChange {
            node: root,
            key: SYSTEM_PROTOTYPE_PARAMETERS.to_owned(),
            value: model::PropertyValue::structured(parameters),
        },
        model::PropertyChange {
            node: root,
            key: SYSTEM_PROTOTYPE_KIND.to_owned(),
            value: model::PropertyValue::text(prototype.kind.key()),
        },
    ];
    if let Some(card) = card {
        changes.push(model::PropertyChange {
            node: root,
            key: SYSTEM_PROTOTYPE_CARD.to_owned(),
            value: model::PropertyValue::text(card),
        });
    }
    project.set_properties(&changes)?;
    Ok(())
}

fn card_build_run(
    project: &mut model::Project,
    deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<SkillCardBuild>(params, SKILL_CARD_BUILD_ID)?;
    if !project.is_container(params.parent) {
        return Err(CommandError::InvalidParams {
            command: SKILL_CARD_BUILD_ID,
            message: format!("parent {} is not a container in this document", params.parent),
        });
    }
    let Some(card) = deps.skill_cards.get(&params.card) else {
        return Err(card_refusal(format!("skill card `{}` is not in the workshop library", params.card)));
    };
    card.validate().map_err(|error| card_refusal(format!("skill card `{}`: {error}", card.id)))?;
    let prototype = resolve_prototype(
        deps.prototypes,
        &PrototypeInstantiate {
            parent: params.parent,
            prototype: card.prototype.clone(),
            version: card.version,
            mechanism: None,
            parameters: BTreeMap::new(),
            placement: params.placement,
            name: params.name.clone(),
        },
    )
    .map_err(|error| card_refusal(error.to_string()))?;
    let mut request = PrototypeInstantiate {
        parent: params.parent,
        prototype: card.prototype.clone(),
        version: card.version,
        mechanism: None,
        parameters: BTreeMap::new(),
        placement: params.placement,
        name: params.name,
    };
    for material in &card.materials {
        if deps.catalogue.item(material.item).is_none() {
            return Err(card_refusal(format!(
                "skill card `{}` names material `{}` ({}) that the catalogue does not hold",
                card.id, material.name, material.item
            )));
        }
        if material.parameter == "mechanism" {
            if prototype.mechanism.is_none() {
                return Err(card_refusal(format!(
                    "skill card `{}` names a mechanism material `{}`, but prototype `{}` binds no mechanism",
                    card.id, material.name, prototype.id
                )));
            }
            request.mechanism = Some(material.item);
            continue;
        }
        let Some(parameter) = prototype.parameter(&material.parameter) else {
            return Err(card_refusal(format!(
                "skill card `{}` binds material `{}` to parameter `{}`, which prototype `{}` does not declare",
                card.id, material.name, material.parameter, prototype.id
            )));
        };
        if parameter.ty != PrototypeParameterType::Item {
            return Err(card_refusal(format!(
                "skill card `{}` binds material `{}` to parameter `{}`, which prototype `{}` declares as {} not item",
                card.id,
                material.name,
                material.parameter,
                prototype.id,
                type_name(parameter.ty)
            )));
        }
        request.parameters.insert(material.parameter.clone(), PrototypeValue::Item(material.item));
    }
    for binding in &card.standards {
        let Some(parameter) = prototype.parameter(&binding.parameter) else {
            return Err(card_refusal(format!(
                "skill card `{}` binds standard `{}` to parameter `{}`, which prototype `{}` does not declare",
                card.id, binding.standard, binding.parameter, prototype.id
            )));
        };
        if parameter.ty != PrototypeParameterType::Length {
            return Err(card_refusal(format!(
                "skill card `{}` binds standard `{}` to parameter `{}`, which prototype `{}` declares as {} not length",
                card.id,
                binding.standard,
                binding.parameter,
                prototype.id,
                type_name(parameter.ty)
            )));
        }
        let Some(length) = model::standard_length(deps.profile, &binding.standard) else {
            return Err(card_refusal(format!(
                "skill card `{}` names standard `{}`, which the workshop profile does not hold",
                card.id, binding.standard
            )));
        };
        request.parameters.insert(binding.parameter.clone(), PrototypeValue::Length(length));
    }
    let resolved = Resolved::build(&prototype, &request, deps, project)?;
    let root = expand(project, deps, &prototype, &resolved, &request)?;
    pin_root(project, root, &prototype, &resolved, Some(&card.id))?;
    Ok(CommandOutcome::created(root))
}

fn card_refusal(message: String) -> CommandError {
    CommandError::InvalidParams { command: SKILL_CARD_BUILD_ID, message }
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

fn resolve_prototype(library: &PrototypeLibrary, params: &PrototypeInstantiate) -> Result<Prototype, CommandError> {
    let Some(found) = library.get(&params.prototype) else {
        return Err(refusal(PrototypeInstantiateError::Missing(format!(
            "prototype `{}` is not in the workshop library",
            params.prototype
        ))));
    };
    if let Some(version) = params.version
        && found.version != version
    {
        return Err(refusal(PrototypeInstantiateError::Missing(format!(
            "prototype `{}` version {version} is not in the workshop library; it carries version {}",
            params.prototype, found.version
        ))));
    }
    found
        .validate()
        .map_err(|error| refusal(PrototypeInstantiateError::Invalid(format!("prototype `{}`: {error}", found.id))))?;
    Ok(found.clone())
}

/// The values resolved for one instantiation: card parameters, mechanism numbers and derived values.
struct Resolved {
    parameters: BTreeMap<String, PrototypeValue>,
    derived: BTreeMap<String, Numeric>,
    mechanism: BTreeMap<String, Numeric>,
    mechanism_role: Option<String>,
    mechanism_record: Option<String>,
}

impl Resolved {
    fn build(
        prototype: &Prototype,
        params: &PrototypeInstantiate,
        deps: &Deps<'_>,
        project: &model::Project,
    ) -> Result<Self, CommandError> {
        let mut parameters = prototype.defaults();
        for (key, value) in &params.parameters {
            let Some(parameter) = prototype.parameter(key) else {
                return Err(refusal(PrototypeInstantiateError::Parameter(format!(
                    "prototype `{}` has no parameter `{key}`",
                    prototype.id
                ))));
            };
            parameter.check_value(value).map_err(|error| {
                refusal(PrototypeInstantiateError::Parameter(format!("prototype `{}`: {error}", prototype.id)))
            })?;
            parameters.insert(key.clone(), value.clone());
        }
        let mut mechanism = BTreeMap::new();
        let mut mechanism_role = None;
        let mut mechanism_record = None;
        if let Some(binding) = &prototype.mechanism {
            let Some(item) = params.mechanism else {
                return Err(refusal(PrototypeInstantiateError::Mechanism(format!(
                    "prototype `{}` ({}) needs a {} record, but none was given",
                    prototype.id, prototype.name, binding.role
                ))));
            };
            let Some(record) = deps.catalogue.item(item) else {
                return Err(refusal(PrototypeInstantiateError::Mechanism(format!(
                    "prototype `{}` ({}) needs {} record {item}, which the catalogue does not hold",
                    prototype.id, prototype.name, binding.role
                ))));
            };
            // A classed record must carry the class the prototype binds. An unclassed workshop
            // record (the K3 catalogue carries none) is accepted and its numbers are read by slug
            // with the width/extension fallback below.
            if let Some(class) = record.class()
                && class != binding.class
            {
                return Err(refusal(PrototypeInstantiateError::Mechanism(format!(
                    "prototype `{}` ({}) needs {} record {item} `{}` of class {}; the record carries class {class}",
                    prototype.id,
                    prototype.name,
                    binding.role,
                    record.name(),
                    binding.class
                ))));
            }
            mechanism_role = Some(binding.role.clone());
            mechanism_record = Some(format!("{} record {item} `{}`", binding.role, record.name()));
            for slug in &binding.properties {
                let direct = deps.catalogue.property_value(record, slug).and_then(mechanism_numeric);
                let fallback = if slug == "extension" {
                    ["width", "length", "depth"]
                        .iter()
                        .find_map(|alternative| deps.catalogue.property_value(record, alternative))
                        .and_then(mechanism_numeric)
                } else {
                    None
                };
                if let Some(number) = direct.or(fallback) {
                    mechanism.insert(format!("mechanism.{slug}"), number);
                }
            }
        }
        let mut derived = BTreeMap::new();
        for row in &prototype.derived {
            let lookup = |name: &str| -> Result<Numeric, String> {
                lookup_name(
                    name,
                    &parameters,
                    &derived,
                    &mechanism,
                    deps,
                    project,
                    mechanism_role.as_deref(),
                    mechanism_record.as_deref(),
                )
            };
            let value = row.formula.evaluate(&lookup).map_err(|error| {
                refusal(PrototypeInstantiateError::Expand(format!(
                    "prototype `{}` derived `{}`: {error}",
                    prototype.id, row.key
                )))
            })?;
            derived.insert(row.key.clone(), value);
        }
        Ok(Self { parameters, derived, mechanism, mechanism_role, mechanism_record })
    }

    fn lookup(&self, name: &str, deps: &Deps<'_>, project: &model::Project) -> Result<Numeric, String> {
        lookup_name(
            name,
            &self.parameters,
            &self.derived,
            &self.mechanism,
            deps,
            project,
            self.mechanism_role.as_deref(),
            self.mechanism_record.as_deref(),
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn lookup_name(
    name: &str,
    parameters: &BTreeMap<String, PrototypeValue>,
    derived: &BTreeMap<String, Numeric>,
    mechanism: &BTreeMap<String, Numeric>,
    deps: &Deps<'_>,
    project: &model::Project,
    mechanism_role: Option<&str>,
    mechanism_record: Option<&str>,
) -> Result<Numeric, String> {
    if let Some(value) = derived.get(name) {
        return Ok(*value);
    }
    if let Some(value) = mechanism.get(name) {
        return Ok(*value);
    }
    if let Some(value) = parameters.get(name) {
        return value.numeric().ok_or_else(|| format!("parameter `{name}` is not numeric"));
    }
    if let Some(suffix) = name.strip_prefix("standard.") {
        if let Some(length) = model::standard_length(deps.profile, suffix) {
            return Ok(Numeric::Length(length.micrometres()));
        }
        return Err(format!("unknown workshop standard `{suffix}`"));
    }
    if let Some(suffix) = name.strip_prefix("mechanism.") {
        if let Some(role) = mechanism_role {
            let fallback = format!("{role}_{suffix}");
            if let Some(value) = parameters.get(&fallback).and_then(PrototypeValue::numeric) {
                return Ok(value);
            }
        }
        return Err(format!(
            "{} carries no numeric `{name}` and the card has no fallback parameter `{}_{suffix}`",
            mechanism_record.unwrap_or("the mechanism record"),
            mechanism_role.unwrap_or("mechanism")
        ));
    }
    let _ = project;
    Err(format!("`{name}` is not a parameter, a derived value, a mechanism property or a standard"))
}

fn expand(
    project: &mut model::Project,
    deps: &Deps<'_>,
    prototype: &Prototype,
    resolved: &Resolved,
    params: &PrototypeInstantiate,
) -> Result<Id, CommandError> {
    let registry = CommandRegistry::new();
    let mut made: BTreeMap<String, Option<Id>> = BTreeMap::new();
    let mut root: Option<Id> = None;
    for (index, step) in prototype.steps.iter().enumerate() {
        if step.command == PROTOTYPE_INSTANTIATE_ID || step.command.starts_with("prototype.") {
            return Err(refusal(PrototypeInstantiateError::Step(format!(
                "step `{}` dispatches `{}`; a prototype step may not instantiate another prototype",
                step.name, step.command
            ))));
        }
        let mut resolved_params = resolve_params(&step.params, deps, project, resolved, &made, root, params.parent)
            .map_err(|reason| {
                refusal(PrototypeInstantiateError::Expand(format!(
                    "prototype `{}` step `{}`: {reason}",
                    prototype.id, step.name
                )))
            })?;
        if index == 0
            && let Some(map) = resolved_params.as_object_mut()
        {
            if let Some(placement) = params.placement {
                map.insert(
                    "placement".to_owned(),
                    serde_json::to_value(placement)
                        .map_err(|error| refusal(PrototypeInstantiateError::Expand(format!("placement: {error}"))))?,
                );
            }
            if let Some(name) = &params.name {
                map.insert("name".to_owned(), Value::from(name.clone()));
            }
        }
        let spec = registry.get(&step.command).ok_or_else(|| {
            refusal(PrototypeInstantiateError::Step(format!(
                "prototype `{}` step `{}` names unknown command `{}`",
                prototype.id, step.name, step.command
            )))
        })?;
        let outcome = spec.run(project, deps, &resolved_params).map_err(|error| {
            refusal(PrototypeInstantiateError::Step(format!(
                "prototype `{}` step `{}` (`{}`) refused: {error}",
                prototype.id, step.name, step.command
            )))
        })?;
        let created = outcome.created_id();
        if index == 0 {
            root = created;
        }
        made.insert(step.name.clone(), created);
    }
    root.ok_or_else(|| {
        refusal(PrototypeInstantiateError::Expand(format!("prototype `{}` created no root node", prototype.id)))
    })
}

fn resolve_params(
    value: &Value,
    deps: &Deps<'_>,
    project: &model::Project,
    resolved: &Resolved,
    made: &BTreeMap<String, Option<Id>>,
    root: Option<Id>,
    parent: Id,
) -> Result<Value, String> {
    match value {
        Value::Object(map) => {
            if map.len() == 1 {
                if map.get("$parent") == Some(&Value::Bool(true)) {
                    return Ok(Value::from(parent.get()));
                }
                if map.get("$root") == Some(&Value::Bool(true)) {
                    return root
                        .map(|id| Value::from(id.get()))
                        .ok_or_else(|| "$root is used before the first step made it".to_owned());
                }
                if let Some(name) = map.get("$step").and_then(Value::as_str) {
                    return made
                        .get(name)
                        .and_then(|id| *id)
                        .map(|id| Value::from(id.get()))
                        .ok_or_else(|| format!("`$step` names `{name}`, which made no node or has not run yet"));
                }
                if let Some(name) = map.get("$param").and_then(Value::as_str) {
                    if let Some(parameter) = resolved.parameters.get(name) {
                        return Ok(parameter.to_json());
                    }
                    if let Ok(number) = resolved.lookup(name, deps, project) {
                        return Ok(Value::from(number.value()));
                    }
                    return Err(format!("`$param` names `{name}`, which no value resolves"));
                }
                if let Some(formula) = map.get("$formula") {
                    let formula: Formula = serde_json::from_value(formula.clone())
                        .map_err(|error| format!("`$formula` is not a formula: {error}"))?;
                    let lookup = |name: &str| resolved.lookup(name, deps, project);
                    let number = formula.evaluate(&lookup).map_err(|error| error.to_string())?;
                    return Ok(Value::from(number.value()));
                }
            }
            let mut out = Map::new();
            for (key, inner) in map {
                out.insert(key.clone(), resolve_params(inner, deps, project, resolved, made, root, parent)?);
            }
            Ok(Value::Object(out))
        }
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(resolve_params(item, deps, project, resolved, made, root, parent)?);
            }
            Ok(Value::Array(out))
        }
        other => Ok(other.clone()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use catalog::{DRAWER_PROTOTYPE_ID, PrototypeLibrary, Starter};
    use model::{ItemId, Node, PanelNominalSize};
    use serde_json::json;
    use units::Length;

    use crate::Session;

    fn empty_project() -> model::Project {
        let root = model::Id::new(1).expect("a root id");
        let container = model::Container::new(root, "Root", model::Placement::IDENTITY, Vec::new());
        model::Project::new(container).expect("an empty project")
    }

    fn millimetres(value: i64) -> Length {
        Length::from_micrometres(value.saturating_mul(1_000))
    }

    /// The starter subset the drawer needs: a board plus two runners with different extensions.
    fn catalogue_with_two_runners(first_mm: i64, second_mm: i64) -> catalog::Catalogue {
        Starter::new()
            .board("chipboard", 2, "White melamine chipboard", "chipboard", millimetres(18))
            .component(305, "Runner 450", (millimetres(450), millimetres(45), millimetres(12)), "50.03.02")
            .extension(millimetres(first_mm))
            .component(307, "Runner 500", (millimetres(500), millimetres(45), millimetres(12)), "50.03.02")
            .extension(millimetres(second_mm))
            .catalogue()
            .expect("the runner catalogue builds")
    }

    fn runner(serial: u32) -> ItemId {
        ItemId::new(1, serial).expect("an item id")
    }

    fn panel_sizes(session: &Session, root: model::Id) -> Vec<(String, PanelNominalSize)> {
        let container = session.project().container(root).expect("the drawer assembly");
        container
            .children()
            .iter()
            .filter_map(|node| match node {
                Node::Panel(panel) => Some((panel.name().to_owned(), panel.nominal_size())),
                _ => None,
            })
            .collect()
    }

    /// The world-space bounds of one panel child of `root`, measured from its nominal box.
    fn panel_box(session: &Session, root: model::Id, name: &str) -> (geom::DVec3, geom::DVec3) {
        let container = session.project().container(root).expect("the assembly");
        let panel = container
            .children()
            .iter()
            .find_map(|node| match node {
                Node::Panel(panel) if panel.name() == name => Some(panel),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the panel `{name}` is a child of the assembly"));
        let world = session.project().world_placement(panel.id()).expect("the panel has a world frame");
        let size = panel.nominal_size();
        let length = size.length().millimetres_f64();
        let width = size.width().millimetres_f64();
        let thickness = panel.last_known_thickness().millimetres_f64();
        let mut min = geom::DVec3::splat(f64::INFINITY);
        let mut max = geom::DVec3::splat(f64::NEG_INFINITY);
        for x in [0.0, length] {
            for y in [0.0, width] {
                for z in [0.0, thickness] {
                    let point = world.transform_point(geom::DVec3::new(x, y, z));
                    min = min.min(point);
                    max = max.max(point);
                }
            }
        }
        (min, max)
    }

    fn assert_box(session: &Session, root: model::Id, name: &str, min: [f64; 3], max: [f64; 3]) {
        let (actual_min, actual_max) = panel_box(session, root, name);
        let expected_min = geom::DVec3::from_array(min);
        let expected_max = geom::DVec3::from_array(max);
        assert!(
            (actual_min - expected_min).length() < 1.0e-3,
            "`{name}` starts at {actual_min:?}, expected {expected_min:?}"
        );
        assert!(
            (actual_max - expected_max).length() < 1.0e-3,
            "`{name}` ends at {actual_max:?}, expected {expected_max:?}"
        );
    }

    fn instantiate(session: &mut Session, mechanism: ItemId) -> Result<model::Id, crate::CommandError> {
        let parent = session.project().root().id();
        let params = json!({
            "parent": parent,
            "prototype": DRAWER_PROTOTYPE_ID,
            "mechanism": mechanism,
            "parameters": {"width": {"type": "length", "value": 600_000}, "height": {"type": "length", "value": 150_000}}
        });
        session.dispatch("prototype.instantiate", &params).map(|outcome| outcome.created_id().expect("a created root"))
    }

    #[test]
    fn a_drawer_prototype_follows_each_runner_record_s_extension_not_a_constant() {
        let catalogue = catalogue_with_two_runners(450, 520);
        let mut session =
            Session::with_directory(empty_project(), catalogue).with_prototypes(PrototypeLibrary::built_in());
        let first = instantiate(&mut session, runner(305)).expect("first drawer");
        let second = instantiate(&mut session, runner(307)).expect("second drawer");
        let first_sizes = panel_sizes(&session, first);
        let second_sizes = panel_sizes(&session, second);
        assert_eq!(first_sizes.len(), 4, "two sides, bottom and back");
        assert_eq!(second_sizes.len(), 4);
        let side_len = |sizes: &[(String, PanelNominalSize)]| {
            sizes
                .iter()
                .find(|(name, _)| name == "Drawer side L")
                .map(|(_, size)| size.length())
                .expect("the left side panel")
        };
        assert_eq!(side_len(&first_sizes), millimetres(450), "the first runner's extension");
        assert_eq!(side_len(&second_sizes), millimetres(520), "the second runner's extension");
        let bottom_len = |sizes: &[(String, PanelNominalSize)]| {
            sizes
                .iter()
                .find(|(name, _)| name == "Drawer bottom")
                .map(|(_, size)| size.length())
                .expect("the bottom panel")
        };
        assert_eq!(bottom_len(&first_sizes), millimetres(564), "width minus two 18 mm sides");
        assert_eq!(bottom_len(&second_sizes), millimetres(564));

        // The whole prototype is one undo entry: undo removes every panel and the assembly.
        let children_after = session.project().container(session.project().root().id()).expect("root").children().len();
        assert_eq!(children_after, 2, "two drawer assemblies on the root");
        session.undo().expect("one undo takes the last drawer back");
        let children_before =
            session.project().container(session.project().root().id()).expect("root").children().len();
        assert_eq!(children_before, 1, "the first drawer stays, the second is gone");
        session.undo().expect("one more undo takes the first drawer back");
        assert_eq!(session.project().container(session.project().root().id()).expect("root").children().len(), 0);
    }

    #[test]
    fn the_built_in_drawer_box_stands_as_four_panels_of_one_three_dimensional_box() {
        // The owner's report: the built-in drawer example put its four boards in one plane because
        // every step carried the identity rotation and the origin translation. The box now spans
        // the product frame along all three axes: sides upright across the width, bottom flat
        // between them, back upright at the rear, touching but never sharing volume.
        let catalogue = catalogue_with_two_runners(450, 520);
        let mut session =
            Session::with_directory(empty_project(), catalogue).with_prototypes(PrototypeLibrary::built_in());
        let root = instantiate(&mut session, runner(305)).expect("a drawer");
        assert_box(&session, root, "Drawer side L", [0.0, 0.0, 0.0], [18.0, 450.0, 150.0]);
        assert_box(&session, root, "Drawer side R", [582.0, 0.0, 0.0], [600.0, 450.0, 150.0]);
        assert_box(&session, root, "Drawer bottom", [18.0, 18.0, 0.0], [582.0, 450.0, 18.0]);
        assert_box(&session, root, "Drawer back", [18.0, 0.0, 0.0], [582.0, 18.0, 150.0]);
        let boxes: Vec<(&str, geom::DVec3, geom::DVec3)> =
            ["Drawer side L", "Drawer side R", "Drawer bottom", "Drawer back"]
                .into_iter()
                .map(|name| {
                    let (min, max) = panel_box(&session, root, name);
                    (name, min, max)
                })
                .collect();
        for i in 0..boxes.len() {
            for j in (i + 1)..boxes.len() {
                let (a_name, a_min, a_max) = boxes[i];
                let (b_name, b_min, b_max) = boxes[j];
                let overlap = a_max.min(b_max) - a_min.max(b_min);
                assert!(
                    overlap.x <= 1.0e-6 || overlap.y <= 1.0e-6 || overlap.z <= 1.0e-6,
                    "`{a_name}` and `{b_name}` share volume by {overlap:?}"
                );
            }
        }
    }

    #[test]
    fn a_missing_runner_record_is_refused_with_the_prototype_and_record_named() {
        let catalogue = catalogue_with_two_runners(450, 520);
        let mut session =
            Session::with_directory(empty_project(), catalogue).with_prototypes(PrototypeLibrary::built_in());
        let error = instantiate(&mut session, runner(999)).expect_err("the runner is missing");
        let sentence = error.to_string();
        assert!(sentence.contains("drawer-box"), "names the prototype: {sentence}");
        assert!(sentence.contains("1-999"), "names the missing runner record: {sentence}");
        assert_eq!(session.project().container(session.project().root().id()).expect("root").children().len(), 0);
    }

    #[test]
    fn a_door_prototype_binds_a_hinge_record_and_writes_its_pinned_facts() {
        let mut session =
            Session::with_directory(empty_project(), catalog::default_catalogue().expect("starter catalogue"))
                .with_prototypes(PrototypeLibrary::built_in());
        let parent = session.project().root().id();
        let hinge = ItemId::new(1, 304).expect("the hinge id");
        let outcome = session
            .dispatch(
                "prototype.instantiate",
                &json!({"parent": parent, "prototype": "hinged-door", "mechanism": hinge}),
            )
            .expect("the door instantiates from the starter hinge");
        let root = outcome.created_id().expect("a created door assembly");
        assert_eq!(
            session.project().prototype_kind(root),
            Some(model::PrototypeKind::Assembly),
            "the node stores its prototype kind"
        );
        let container = session.project().container(root).expect("door assembly");
        let panels = container.children().iter().filter(|node| matches!(node, Node::Panel(_))).count();
        let fittings = container.children().iter().filter(|node| matches!(node, Node::Instance(_))).count();
        assert_eq!(panels, 1, "one door leaf");
        assert_eq!(fittings, 2, "two hinges from the mechanism record");
        assert_box(&session, root, "Door leaf", [0.0, 0.0, 0.0], [400.0, 18.0, 700.0]);
    }
    fn shop_card(id: &str, prototype: &str, board: ItemId, board_name: &str) -> model::SkillCard {
        model::SkillCard {
            schema: model::SKILL_CARD_SCHEMA,
            id: id.to_owned(),
            name: "Shop card secret name".to_owned(),
            prototype: prototype.to_owned(),
            version: None,
            materials: vec![
                model::SkillMaterial { parameter: "board".to_owned(), item: board, name: board_name.to_owned() },
                model::SkillMaterial {
                    parameter: "mechanism".to_owned(),
                    item: runner(305),
                    name: "Runner 450".to_owned(),
                },
            ],
            standards: vec![model::SkillStandard {
                parameter: "thickness".to_owned(),
                standard: "board-thickness".to_owned(),
            }],
            methods: vec!["Secret card method".to_owned()],
            gaps: vec!["Secret card gap".to_owned()],
        }
    }

    /// A small K3-like workshop catalogue: every record has no class and a runner carries `width`
    /// instead of the starter's `extension`; the board is not the starter's `1-2`.
    fn k3_like_catalogue() -> catalog::Catalogue {
        Starter::new()
            .board("chipboard", 7897, "ЛДСП Дуб", "chipboard", millimetres(18))
            .component(4816, "Направляющая левая", (millimetres(46), millimetres(397), millimetres(44)), "")
            .component(487, "Петля", (millimetres(37), millimetres(70), millimetres(62)), "")
            .catalogue()
            .expect("the K3-like catalogue builds")
    }

    fn k3_board() -> ItemId {
        ItemId::new(1, 7897).expect("the K3 board id")
    }

    #[test]
    fn an_unclassified_k3_runner_builds_a_drawer_from_its_width_and_a_real_board() {
        let mut session =
            Session::with_directory(empty_project(), k3_like_catalogue()).with_prototypes(PrototypeLibrary::built_in());
        let parent = session.project().root().id();
        let root = session
            .dispatch(
                "prototype.instantiate",
                &json!({
                    "parent": parent,
                    "prototype": DRAWER_PROTOTYPE_ID,
                    "mechanism": runner(4816),
                    "parameters": {
                        "board": {"type": "item", "value": k3_board()},
                        "width": {"type": "length", "value": 600_000},
                        "height": {"type": "length", "value": 150_000}
                    }
                }),
            )
            .expect("the unclassified runner builds")
            .created_id()
            .expect("a created root");
        let sizes = panel_sizes(&session, root);
        let side = sizes
            .iter()
            .find(|(name, _)| name == "Drawer side L")
            .map(|(_, size)| size.length())
            .expect("the left side panel");
        assert_eq!(side, millimetres(397), "the K3 runner's width is the extension fallback");
    }

    #[test]
    fn a_drawer_falls_back_to_the_card_extension_when_the_record_has_no_width_or_extension() {
        let mut session =
            Session::with_directory(empty_project(), k3_like_catalogue()).with_prototypes(PrototypeLibrary::built_in());
        let parent = session.project().root().id();
        // The board record has no width or extension property, so the card fallback decides.
        let root = session
            .dispatch(
                "prototype.instantiate",
                &json!({
                    "parent": parent,
                    "prototype": DRAWER_PROTOTYPE_ID,
                    "mechanism": k3_board(),
                    "parameters": {
                        "board": {"type": "item", "value": k3_board()},
                        "runner_extension": {"type": "length", "value": 333_000}
                    }
                }),
            )
            .expect("the explicit card extension builds")
            .created_id()
            .expect("a created root");
        let side = panel_sizes(&session, root)
            .into_iter()
            .find(|(name, _)| name == "Drawer side L")
            .map(|(_, size)| size.length())
            .expect("the left side panel");
        assert_eq!(side, millimetres(333));
    }

    #[test]
    fn a_missing_mechanism_number_is_a_readable_refusal_naming_the_record_and_property() {
        let mut custom = catalog::drawer_box();
        custom.id = "no-fallback-drawer".to_owned();
        custom.parameters.retain(|parameter| parameter.key != "runner_extension");
        let prototypes =
            PrototypeLibrary::from_parts(catalog::built_in_prototypes(), vec![custom]).expect("prototype library");
        let mut session = Session::with_directory(empty_project(), k3_like_catalogue()).with_prototypes(prototypes);
        let parent = session.project().root().id();
        let error = session
            .dispatch(
                "prototype.instantiate",
                &json!({
                    "parent": parent,
                    "prototype": "no-fallback-drawer",
                    "mechanism": k3_board(),
                    "parameters": {"board": {"type": "item", "value": k3_board()}}
                }),
            )
            .expect_err("no usable number is refused");
        let sentence = error.to_string();
        assert!(sentence.contains("no-fallback-drawer"), "names the prototype: {sentence}");
        assert!(sentence.contains("1-7897"), "names the mechanism record: {sentence}");
        assert!(sentence.contains("mechanism.extension"), "names the missing number: {sentence}");
    }

    #[test]
    fn an_unclassified_k3_hinge_builds_a_door_with_two_hinge_instances() {
        let mut session =
            Session::with_directory(empty_project(), k3_like_catalogue()).with_prototypes(PrototypeLibrary::built_in());
        let parent = session.project().root().id();
        let root = session
            .dispatch(
                "prototype.instantiate",
                &json!({
                    "parent": parent,
                    "prototype": "hinged-door",
                    "mechanism": runner(487),
                    "parameters": {
                        "board": {"type": "item", "value": k3_board()},
                        "hinge": {"type": "item", "value": runner(487)}
                    }
                }),
            )
            .expect("the unclassified hinge builds")
            .created_id()
            .expect("a created root");
        let container = session.project().container(root).expect("door assembly");
        let panels = container.children().iter().filter(|node| matches!(node, Node::Panel(_))).count();
        let fittings = container.children().iter().filter(|node| matches!(node, Node::Instance(_))).count();
        assert_eq!(panels, 1, "one door leaf");
        assert_eq!(fittings, 2, "two hinge instances from the unclassified record");
    }

    #[test]
    fn a_card_build_uses_the_profile_board_and_instantiates_its_recorded_prototype() {
        let catalogue = catalogue_with_two_runners(450, 520);
        let mut custom = catalog::drawer_box();
        custom.id = "shop-drawer".to_owned();
        custom.version = 2;
        custom.name = "Shop drawer record".to_owned();
        let prototypes =
            PrototypeLibrary::from_parts(catalog::built_in_prototypes(), vec![custom]).expect("prototype library");
        let board = ItemId::new(1, 2).expect("the starter board");
        let cards = catalog::SkillCardLibrary::from_parts(vec![shop_card(
            "drawer-shop",
            "shop-drawer",
            board,
            "White melamine",
        )])
        .expect("card library");
        let profile = model::WorkshopProfile { board_thickness: millimetres(18), ..model::WorkshopProfile::default() };
        let mut session = Session::with_directory(empty_project(), catalogue)
            .with_prototypes(prototypes)
            .with_skill_cards(cards)
            .with_profile(profile);
        let parent = session.project().root().id();
        let root = session
            .dispatch("skill_card.build", &json!({"parent": parent, "card": "drawer-shop"}))
            .expect("the card builds")
            .created_id()
            .expect("a created root");
        let properties = session.project().properties(root).expect("root properties");
        assert_eq!(
            properties.get(model::SYSTEM_PROTOTYPE_ID),
            Some(&model::PropertyValue::text("shop-drawer")),
            "the referenced prototype record was instantiated without a code change"
        );
        assert_eq!(
            properties.get(model::SYSTEM_PROTOTYPE_VERSION),
            Some(&model::PropertyValue::integer(2)),
            "the card instantiates the library record's version"
        );
        assert_eq!(
            properties.get(model::SYSTEM_PROTOTYPE_CARD),
            Some(&model::PropertyValue::text("drawer-shop")),
            "the document keeps the card reference"
        );
        let sizes = panel_sizes(&session, root);
        let bottom = sizes
            .iter()
            .find(|(name, _)| name == "Drawer bottom")
            .map(|(_, size)| size.length())
            .expect("the bottom panel");
        assert_eq!(bottom, millimetres(564), "600 mm width minus two 18 mm profile boards");
        let stored = properties.get(model::SYSTEM_PROTOTYPE_PARAMETERS).expect("stored parameters");
        assert!(
            serde_json::to_string(stored).expect("parameters serialize").contains("18000"),
            "the pinned parameters carry the profile's 18 mm number: {stored:?}"
        );
        let scene = serde_json::to_string(session.project()).expect("scene serializes");
        assert!(scene.contains("prototype.card"), "the scene carries the card reference key");
        assert!(!scene.contains("Secret card method"), "the scene does not store the card's methods");
        assert!(!scene.contains("Secret card gap"), "the scene does not store the card's gaps");
        assert!(!scene.contains("Shop card secret name"), "the scene does not store the card's name");

        // The same card reads a different workshop board with no edit to the card or the prototype.
        session.set_profile(model::WorkshopProfile {
            board_thickness: millimetres(25),
            ..model::WorkshopProfile::default()
        });
        let second = session
            .dispatch("skill_card.build", &json!({"parent": parent, "card": "drawer-shop"}))
            .expect("the card builds with another profile")
            .created_id()
            .expect("a second root");
        let bottom = panel_sizes(&session, second)
            .into_iter()
            .find(|(name, _)| name == "Drawer bottom")
            .map(|(_, size)| size.length())
            .expect("the second bottom panel");
        assert_eq!(bottom, millimetres(550), "600 mm width minus two 25 mm profile boards");
    }

    #[test]
    fn a_card_naming_a_missing_material_is_refused_with_the_material_named() {
        let catalogue = catalogue_with_two_runners(450, 520);
        let missing = ItemId::new(1, 999).expect("an absent catalogue id");
        let cards = catalog::SkillCardLibrary::from_parts(vec![shop_card(
            "drawer-missing",
            DRAWER_PROTOTYPE_ID,
            missing,
            "Oak veneer missing",
        )])
        .expect("card library");
        let mut session = Session::with_directory(empty_project(), catalogue)
            .with_prototypes(PrototypeLibrary::built_in())
            .with_skill_cards(cards);
        let parent = session.project().root().id();
        let error = session
            .dispatch("skill_card.build", &json!({"parent": parent, "card": "drawer-missing"}))
            .expect_err("the missing material refuses the build");
        let sentence = error.to_string();
        assert!(sentence.contains("Oak veneer missing"), "the refusal names the material: {sentence}");
        assert!(sentence.contains("1-999"), "the refusal names the missing record: {sentence}");
        assert_eq!(
            session.project().container(parent).expect("root").children().len(),
            0,
            "a refused card build writes nothing"
        );
    }
}
