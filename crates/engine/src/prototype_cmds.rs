//! Expand a recorded prototype into document commands in one undo entry (Q3, ADR 0315).
//!
//! A prototype is data: its card parameters and derived formulas are evaluated here, the mechanism
//! record's numbers enter as `mechanism.<property>`, and each named step is dispatched in order
//! through the ordinary command registry on the same working copy. The session wraps the whole
//! command in one undo entry, so a refusal leaves nothing of the prototype in the document.

use std::collections::BTreeMap;

use catalog::{PrototypeLibrary, mechanism_numeric};
use model::{
    Formula, Id, ItemId, Numeric, Placement, Prototype, PrototypeValue, SYSTEM_PROTOTYPE_ID, SYSTEM_PROTOTYPE_KIND,
    SYSTEM_PROTOTYPE_PARAMETERS, SYSTEM_PROTOTYPE_VERSION,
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
    // Pin what built the root in one property write: id, version, card values and kind.
    let parameters = Value::Object(
        resolved.parameters.iter().map(|(key, value)| (key.clone(), value.to_json())).collect::<Map<String, Value>>(),
    );
    project.set_properties(&[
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
    ])?;
    Ok(CommandOutcome::created(root))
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
            let Some(class) = record.class() else {
                return Err(refusal(PrototypeInstantiateError::Mechanism(format!(
                    "prototype `{}` ({}) needs {} record {item} `{}` of class {}; the record carries no class",
                    prototype.id,
                    prototype.name,
                    binding.role,
                    record.name(),
                    binding.class
                ))));
            };
            if class != binding.class {
                return Err(refusal(PrototypeInstantiateError::Mechanism(format!(
                    "prototype `{}` ({}) needs {} record {item} `{}` of class {}; the record carries class {class}",
                    prototype.id,
                    prototype.name,
                    binding.role,
                    record.name(),
                    binding.class
                ))));
            }
            for slug in &binding.properties {
                let Some(value) = deps.catalogue.property_value(record, slug) else {
                    return Err(refusal(PrototypeInstantiateError::Mechanism(format!(
                        "prototype `{}` ({}) needs {}.{slug} from {} record {item} `{}`, which the record does not carry",
                        prototype.id,
                        prototype.name,
                        binding.role,
                        binding.role,
                        record.name()
                    ))));
                };
                let Some(number) = mechanism_numeric(value) else {
                    return Err(refusal(PrototypeInstantiateError::Mechanism(format!(
                        "prototype `{}` ({}) reads {}.{slug} from {item} `{}`, which is not a number",
                        prototype.id,
                        prototype.name,
                        binding.role,
                        record.name()
                    ))));
                };
                mechanism.insert(format!("mechanism.{slug}"), number);
            }
        }
        let mut derived = BTreeMap::new();
        for row in &prototype.derived {
            let lookup = |name: &str| -> Result<Numeric, String> {
                lookup_name(name, &parameters, &derived, &mechanism, deps, project)
            };
            let value = row.formula.evaluate(&lookup).map_err(|error| {
                refusal(PrototypeInstantiateError::Expand(format!(
                    "prototype `{}` derived `{}`: {error}",
                    prototype.id, row.key
                )))
            })?;
            derived.insert(row.key.clone(), value);
        }
        Ok(Self { parameters, derived, mechanism })
    }

    fn lookup(&self, name: &str, deps: &Deps<'_>, project: &model::Project) -> Result<Numeric, String> {
        lookup_name(name, &self.parameters, &self.derived, &self.mechanism, deps, project)
    }
}

fn lookup_name(
    name: &str,
    parameters: &BTreeMap<String, PrototypeValue>,
    derived: &BTreeMap<String, Numeric>,
    mechanism: &BTreeMap<String, Numeric>,
    deps: &Deps<'_>,
    project: &model::Project,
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
        let profile = deps.profile;
        let length = match suffix {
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
        };
        if let Some(length) = length {
            return Ok(Numeric::Length(length.micrometres()));
        }
        return Err(format!("unknown workshop standard `{suffix}`"));
    }
    if name.starts_with("mechanism.") {
        return Err(format!("the mechanism record carries no numeric `{name}`"));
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
    }
}
