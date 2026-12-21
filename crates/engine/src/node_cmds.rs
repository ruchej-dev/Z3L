//! Commands that create, rename, place, copy, group and remove scene nodes, edit their properties
//! and give a surface-bearing node the render material it wears.
//!
//! A panel is an atomic leaf: it owns its geometry and machining and is never split into child
//! nodes. A container is either an ordinary group or a furniture component; a component is marked
//! by a non-zero `class`, a `prototype.id` or `component = true`. These commands wrap siblings
//! into a new group and flatten an ordinary container back into its parent without moving any leaf
//! in world space. `node.ungroup` refuses a component; `node.component.convert_to_group` clears the
//! marker first.

use geom::Contact;
use std::collections::HashSet;

use model::{
    Appearance, ClassCode, ContactAttachment, ContactError, ContactPlane, DecorDirection, DecorMapping, FrameAnchor,
    GeometryKind, Id, MaterialRef, Node, PivotLocal, Placement, Project, ProjectError, PropertyChange, PropertyValue,
    SYSTEM_CLASS, SYSTEM_CUTAWAY, StructuralKind,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use units::Length;

use crate::class_rules::NodeRules;
use crate::commands::{CommandError, CommandOutcome, CommandSpec, Deps};
use crate::session::Session;
use text::Message;

/// Stable id of the component container creation command.
pub const ASSEMBLY_CREATE_ID: &str = "assembly.create";

/// User-facing label of the component container creation command.
pub const ASSEMBLY_CREATE_LABEL: Message = Message::CmdCreateAssembly;

/// Parameters for `assembly.create`.
///
/// The command creates a container marked as a furniture component.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AssemblyCreate {
    /// Id of the container that receives the new component.
    pub parent: Id,
    /// User-visible name; it must contain a non-whitespace character.
    pub name: String,
    /// Placement relative to the parent container.
    pub placement: Placement,
}

/// The `assembly.create` command.
pub(crate) const ASSEMBLY_CREATE: CommandSpec = CommandSpec::new::<AssemblyCreate>(
    ASSEMBLY_CREATE_ID,
    ASSEMBLY_CREATE_LABEL,
    assembly_create_enabled,
    assembly_create_run,
);

fn assembly_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<AssemblyCreate>(params, ASSEMBLY_CREATE_ID) else {
        return false;
    };
    valid_name(&params.name) && session.project().is_container(params.parent)
}

fn assembly_create_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<AssemblyCreate>(params, ASSEMBLY_CREATE_ID)?;
    validate_name(&params.name, ASSEMBLY_CREATE_ID)?;
    let id = project.add_component(params.parent, params.name, params.placement)?;
    Ok(CommandOutcome::created(id))
}

/// Stable id of the node rename command.
pub const NODE_RENAME_ID: &str = "node.rename";

/// User-facing label of the node rename command.
pub const NODE_RENAME_LABEL: Message = Message::CmdRename;

/// Parameters for `node.rename`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeRename {
    /// Panel or container to rename.
    pub node: Id,
    /// New user-visible name; it must contain a non-whitespace character.
    pub name: String,
}

/// The `node.rename` command.
pub(crate) const NODE_RENAME: CommandSpec =
    CommandSpec::new::<NodeRename>(NODE_RENAME_ID, NODE_RENAME_LABEL, node_rename_enabled, node_rename_run);

fn node_rename_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeRename>(params, NODE_RENAME_ID) else {
        return false;
    };
    valid_name(&params.name) && session.project().contains_node(params.node)
}

fn node_rename_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeRename>(params, NODE_RENAME_ID)?;
    validate_name(&params.name, NODE_RENAME_ID)?;
    if !project.contains_node(params.node) {
        return Err(ProjectError::NodeNotFound { id: params.node }.into());
    }
    project.rename_node(params.node, params.name)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the name-by-geometry command.
pub const NODE_NAME_AUTO_ID: &str = "node.name.auto";

/// User-facing label of the name-by-geometry command.
pub const NODE_NAME_AUTO_LABEL: Message = Message::CmdNameByGeometry;

/// Parameters for `node.name.auto` (U182).
///
/// One criterion names the nodes to rename: an explicit `nodes` list, a `pattern` over their
/// current names, or the placeholders an import wrote (`imported`). Every matched node takes the
/// name its geometry states — a panel, board, profile, frame, cylinder, sphere, cone or mesh with
/// its size — in one revision and one undo entry; a node already carrying that name is left alone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeNameAuto {
    /// The nodes to name by their geometry; empty when `pattern` or `imported` picks them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<Id>,
    /// A name pattern: a substring without case, or a glob where `*` stands for any run of
    /// characters (for example `Part *`); empty is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// Whether the nodes an import left with its own placeholder names (`Part N`, `Group N`,
    /// `Imported model`) are the targets instead of a pattern.
    #[serde(default)]
    pub imported: bool,
}

impl NodeNameAuto {
    /// The nodes this request renames, or the sentence that says why none are named.
    fn targets(&self, project: &Project) -> Result<Vec<Id>, String> {
        let criteria =
            usize::from(!self.nodes.is_empty()) + usize::from(self.pattern.is_some()) + usize::from(self.imported);
        if criteria == 0 {
            return Err("name `nodes`, a `pattern` or the import's `imported` placeholders".to_owned());
        }
        if criteria > 1 {
            return Err("name one of `nodes`, `pattern` or `imported`, not several".to_owned());
        }
        let root = project.root().id();
        if !self.nodes.is_empty() {
            for id in &self.nodes {
                if !project.contains_node(*id) {
                    return Err(format!("node {id} is not in this document"));
                }
                if *id == root {
                    return Err("the root names no geometry".to_owned());
                }
            }
            return Ok(self.nodes.clone());
        }
        let pattern = self.pattern.as_deref().map(|text| text.trim().to_lowercase());
        if let Some(pattern) = &pattern
            && pattern.is_empty()
        {
            return Err("`pattern` is empty; name a substring or a glob like `Part *`".to_owned());
        }
        let matched: Vec<Id> = project
            .node_entries()
            .into_iter()
            .filter(|entry| entry.id != root)
            .filter(|entry| {
                let name = project.node(entry.id).map(Node::name).unwrap_or_default();
                if self.imported {
                    import_placeholder(name)
                } else {
                    pattern.as_deref().is_some_and(|pattern| name_matches(name, pattern))
                }
            })
            .map(|entry| entry.id)
            .collect();
        if matched.is_empty() {
            return Err(if self.imported {
                "no node carries the import's placeholder name".to_owned()
            } else if let Some(pattern) = &self.pattern {
                format!("no node name matches `{pattern}`")
            } else {
                "no node was named".to_owned()
            });
        }
        Ok(matched)
    }
}

/// Whether `name` is one of the placeholder names the shell's import wrote for a node the file
/// left unnamed: `Part N`, `Group N`, `Imported model`, or the bare words.
fn import_placeholder(name: &str) -> bool {
    let name = name.trim();
    if matches!(name, "Imported model" | "Part" | "Group") {
        return true;
    }
    let numbered = |prefix: &str| {
        name.strip_prefix(prefix).is_some_and(|rest| !rest.is_empty() && rest.chars().all(|ch| ch.is_ascii_digit()))
    };
    numbered("Part ") || numbered("Group ")
}

/// Whether `name` matches a case-insensitive substring or a glob with `*` wildcards.
fn name_matches(name: &str, pattern: &str) -> bool {
    let name = name.to_lowercase();
    let pattern = pattern.to_lowercase();
    if !pattern.contains('*') {
        return name.contains(&pattern);
    }
    let name = name.as_bytes();
    let pattern = pattern.as_bytes();
    let (mut at, mut part) = (0usize, 0usize);
    let (mut star, mut mark) = (None::<usize>, 0usize);
    while at < name.len() {
        if pattern.get(part) == Some(&b'*') {
            star = Some(part);
            part = part.saturating_add(1);
            mark = at;
        } else if pattern.get(part) == Some(&name[at]) {
            at = at.saturating_add(1);
            part = part.saturating_add(1);
        } else if let Some(star_at) = star {
            part = star_at.saturating_add(1);
            mark = mark.saturating_add(1);
            at = mark;
        } else {
            return false;
        }
    }
    pattern.get(part..).is_none_or(|rest| rest.iter().all(|byte| *byte == b'*'))
}

/// The `node.name.auto` command.
pub(crate) const NODE_NAME_AUTO: CommandSpec = CommandSpec::new::<NodeNameAuto>(
    NODE_NAME_AUTO_ID,
    NODE_NAME_AUTO_LABEL,
    node_name_auto_enabled,
    node_name_auto_run,
);

fn node_name_auto_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeNameAuto>(params, NODE_NAME_AUTO_ID) else {
        return false;
    };
    params.targets(session.project()).is_ok()
}

fn node_name_auto_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeNameAuto>(params, NODE_NAME_AUTO_ID)?;
    let targets = params
        .targets(project)
        .map_err(|message| CommandError::InvalidParams { command: NODE_NAME_AUTO_ID, message })?;
    let renames: Vec<(Id, String)> = targets
        .into_iter()
        .filter_map(|id| {
            let derived = model::naming::of_node(project, id);
            let current = project.node(id).map(Node::name).unwrap_or_default();
            (derived != current).then_some((id, derived))
        })
        .collect();
    if !renames.is_empty() {
        project.rename_nodes(&renames)?;
    }
    Ok(CommandOutcome::changed())
}

/// Stable id of the node deletion command.
pub const NODE_DELETE_ID: &str = "node.delete";

/// User-facing label of the node deletion command.
pub const NODE_DELETE_LABEL: Message = Message::CmdDelete;

/// Parameters for `node.delete`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeDelete {
    /// Panel or container to remove with all of its children.
    pub node: Id,
}

/// The `node.delete` command.
pub(crate) const NODE_DELETE: CommandSpec =
    CommandSpec::new::<NodeDelete>(NODE_DELETE_ID, NODE_DELETE_LABEL, node_delete_enabled, node_delete_run);

fn node_delete_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeDelete>(params, NODE_DELETE_ID) else {
        return false;
    };
    session.project().node(params.node).is_some()
}

fn node_delete_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeDelete>(params, NODE_DELETE_ID)?;
    project.remove_node(params.node)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the multi-node deletion command.
pub const NODE_DELETE_MANY_ID: &str = "node.delete.many";

/// User-facing label of the multi-node deletion command.
pub const NODE_DELETE_MANY_LABEL: Message = Message::CmdDeleteSelection;

/// The selector shared by the bulk node commands (U173).
///
/// One serializable criterion set over the node tree: a structural kind, an object's geometry kind,
/// the container subtree a node stands in, a world box its own box must lie inside, a size
/// threshold on its local box, its render material or the lack of one, and a substring of its name.
/// Every named key must hold; a selector that names no criterion is refused, and a key the selector
/// does not read is refused by name (`deny_unknown_fields`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeSelector {
    /// The structural kind a node must have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<StructuralKind>,
    /// The object geometry kind a node must have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry: Option<GeometryKind>,
    /// The container whose subtree the node must stand in; the container itself matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Id>,
    /// The world box a node's own box must lie inside, in document micrometres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds: Option<SelectorBox>,
    /// The largest local box side a node's box must be under, in micrometres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_under: Option<Length>,
    /// The base render material a node must wear.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<MaterialRef>,
    /// `true` keeps the panels and objects with no render material; `false` keeps the ones that wear one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing_material: Option<bool>,
    /// A substring of the node's name, compared without case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// A world-space box a [`NodeSelector`] keeps nodes inside, in document micrometres.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SelectorBox {
    /// Minimum corner of the world box.
    pub min: [Length; 3],
    /// Maximum corner of the world box.
    pub max: [Length; 3],
}

impl NodeSelector {
    /// Whether the selector names no criterion at all.
    pub fn is_empty(&self) -> bool {
        self.kind.is_none()
            && self.geometry.is_none()
            && self.group.is_none()
            && self.bounds.is_none()
            && self.size_under.is_none()
            && self.material.is_none()
            && self.missing_material.is_none()
            && self.name.is_none()
    }

    /// Checks the selector's own shape against the document, refusing a sentence that names the key.
    pub fn validate(&self, project: &Project) -> Result<(), String> {
        if self.is_empty() {
            return Err("the selector names no criterion; name at least one of kind, geometry, group, bounds, \
                 size_under, material, missing_material or name"
                .to_owned());
        }
        if let Some(bounds) = self.bounds
            && let Some(axis) =
                (0..3).find(|axis| bounds.min.get(*axis).zip(bounds.max.get(*axis)).is_some_and(|(min, max)| min > max))
        {
            let name = ["x", "y", "z"].get(axis).copied().unwrap_or("x");
            return Err(format!("`bounds` has its minimum above its maximum on the {name} axis"));
        }
        if let Some(group) = self.group {
            if !project.contains_node(group) {
                return Err(format!("`group` names node {group}, which is not in this document"));
            }
            if project.container(group).is_none() {
                return Err(format!("`group` names node {group}, which is not a container"));
            }
        }
        if let Some(size) = self.size_under
            && !size.is_positive()
        {
            return Err(format!("`size_under` must be a positive length, got {} micrometres", size.micrometres()));
        }
        Ok(())
    }

    /// The ids the selector matches below the root, in tree order.
    pub fn select(&self, project: &Project) -> Vec<Id> {
        let needle = self.name.as_ref().map(|name| name.to_lowercase());
        project
            .node_entries()
            .into_iter()
            .filter(|entry| self.matches(project, entry.id, entry.kind, needle.as_deref()))
            .map(|entry| entry.id)
            .collect()
    }

    /// Whether one node passes every criterion the selector names.
    fn matches(&self, project: &Project, id: Id, kind: StructuralKind, needle: Option<&str>) -> bool {
        if let Some(wanted) = self.kind
            && kind != wanted
        {
            return false;
        }
        if let Some(wanted) = self.geometry
            && project.geometry_kind(id) != Some(wanted)
        {
            return false;
        }
        if let Some(root) = self.group
            && !project.is_in_subtree(id, root)
        {
            return false;
        }
        if let Some(bounds) = self.bounds {
            let Some((low, high)) = project.bounds_world(id) else {
                return false;
            };
            let min =
                [bounds.min[0].millimetres_f64(), bounds.min[1].millimetres_f64(), bounds.min[2].millimetres_f64()];
            let max =
                [bounds.max[0].millimetres_f64(), bounds.max[1].millimetres_f64(), bounds.max[2].millimetres_f64()];
            if low.x < min[0]
                || low.y < min[1]
                || low.z < min[2]
                || high.x > max[0]
                || high.y > max[1]
                || high.z > max[2]
            {
                return false;
            }
        }
        if let Some(size) = self.size_under {
            let Some((min, max)) = project.bounds_local(id) else {
                return false;
            };
            let largest = (max.x - min.x).max(max.y - min.y).max(max.z - min.z);
            if largest >= size.millimetres_f64() {
                return false;
            }
        }
        if let Some(wanted) = self.material
            && project.node_render_material(id) != Some(wanted)
        {
            return false;
        }
        match self.missing_material {
            Some(true) if !project.takes_render_material(id) || project.node_render_material(id).is_some() => {
                return false;
            }
            Some(false) if project.node_render_material(id).is_none() => return false,
            Some(_) | None => {}
        }
        if let Some(needle) = needle {
            let name = project.node(id).map(|node| node.name()).unwrap_or_default();
            if !name.to_lowercase().contains(needle) {
                return false;
            }
        }
        true
    }
}

/// Parameters for `node.delete.many`.
///
/// The nodes to remove are named either by the explicit `nodes` list or by the shared [`NodeSelector`],
/// never both: one list, one selector, and a selector that matches nothing is refused with a sentence
/// instead of writing an empty batch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeDeleteMany {
    /// Panels and containers to remove; a node whose ancestor is listed too goes with that
    /// ancestor, and the root is never a target.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<Id>,
    /// The selector matching the nodes to remove, as the alternative to `nodes`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<NodeSelector>,
}

/// The `node.delete.many` command.
///
/// The whole batch is one document change: one revision bump and one undo entry, so a selection
/// removed with one gesture comes back with one undo. The shell dispatches it for the Delete key
/// (ADR 0112).
pub(crate) const NODE_DELETE_MANY: CommandSpec = CommandSpec::new::<NodeDeleteMany>(
    NODE_DELETE_MANY_ID,
    NODE_DELETE_MANY_LABEL,
    node_delete_many_enabled,
    node_delete_many_run,
);

fn node_delete_many_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeDeleteMany>(params, NODE_DELETE_MANY_ID) else {
        return false;
    };
    delete_selection(session.project(), &params.nodes, params.selector.as_ref()).is_ok()
}

fn node_delete_many_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeDeleteMany>(params, NODE_DELETE_MANY_ID)?;
    let targets = delete_selection(project, &params.nodes, params.selector.as_ref())
        .map_err(|message| CommandError::InvalidParams { command: NODE_DELETE_MANY_ID, message })?;
    project.remove_nodes(&targets)?;
    Ok(CommandOutcome::changed())
}

/// The nodes one bulk removal targets: the explicit list, or every node the selector matches.
fn delete_selection(project: &Project, nodes: &[Id], selector: Option<&NodeSelector>) -> Result<Vec<Id>, String> {
    match (nodes.is_empty(), selector) {
        (false, Some(_)) => Err("give either `nodes` or `selector`, not both".to_owned()),
        (true, None) => Err("give `nodes` or `selector` to name what to remove".to_owned()),
        (false, None) => {
            let targets = delete_targets(project, nodes);
            if targets.is_empty() { Err("no node below the root was given".to_owned()) } else { Ok(targets) }
        }
        (true, Some(selector)) => {
            selector.validate(project)?;
            let matches = selector.select(project);
            if matches.is_empty() { Err("the selector matches no node".to_owned()) } else { Ok(matches) }
        }
    }
}

/// The nodes a batch removal can take: the ones the tree holds, the root aside.
///
/// The root owns the document frame, so a selection that holds it as well as real nodes still
/// removes those nodes; a selection of only the root or of ids the tree no longer has is nothing to
/// do, and [`Project::remove_nodes`] reduces the rest to the top-most nodes.
fn delete_targets(project: &Project, nodes: &[Id]) -> Vec<Id> {
    let root = project.root().id();
    nodes.iter().copied().filter(|id| *id != root && project.contains_node(*id)).collect()
}

/// Stable id of the node duplication command.
pub const NODE_DUPLICATE_ID: &str = "node.duplicate";

/// User-facing label of the node duplication command.
pub const NODE_DUPLICATE_LABEL: Message = Message::CmdDuplicate;

/// Parameters for `node.duplicate`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeDuplicate {
    /// Panel or container to copy deeply.
    pub node: Id,
}

/// The `node.duplicate` command.
pub(crate) const NODE_DUPLICATE: CommandSpec = CommandSpec::new::<NodeDuplicate>(
    NODE_DUPLICATE_ID,
    NODE_DUPLICATE_LABEL,
    node_duplicate_enabled,
    node_duplicate_run,
);

fn node_duplicate_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeDuplicate>(params, NODE_DUPLICATE_ID) else {
        return false;
    };
    session.project().node(params.node).is_some()
}

fn node_duplicate_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeDuplicate>(params, NODE_DUPLICATE_ID)?;
    let id = project.duplicate_node(params.node)?;
    Ok(CommandOutcome::created(id))
}

/// Stable id of the grouping command.
pub const NODE_GROUP_ID: &str = "node.group";

/// User-facing label of the grouping command.
pub const NODE_GROUP_LABEL: Message = Message::CmdGroup;

/// Parameters for `node.group`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeGroup {
    /// Sibling nodes to wrap in a new group.
    pub nodes: Vec<Id>,
    /// User-visible name of the new group.
    pub name: String,
}

/// The `node.group` command.
pub(crate) const NODE_GROUP: CommandSpec =
    CommandSpec::new::<NodeGroup>(NODE_GROUP_ID, NODE_GROUP_LABEL, node_group_enabled, node_group_run);

fn node_group_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeGroup>(params, NODE_GROUP_ID) else {
        return false;
    };
    valid_name(&params.name) && session.project().validate_group(&params.nodes).is_ok()
}

fn node_group_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeGroup>(params, NODE_GROUP_ID)?;
    validate_name(&params.name, NODE_GROUP_ID)?;
    let id = project.group_nodes(&params.nodes, params.name)?;
    Ok(CommandOutcome::created(id))
}

/// Stable id of the reparenting command.
pub const NODE_REPARENT_ID: &str = "node.reparent";

/// User-facing label of the reparenting command.
pub const NODE_REPARENT_LABEL: Message = Message::CmdReparent;

/// Parameters for `node.reparent`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeReparent {
    /// Nodes to move; each keeps its world placement and its own subtree.
    pub nodes: Vec<Id>,
    /// Container that receives them.
    pub parent: Id,
    /// Position among the target's children after the moved nodes leave; `None` appends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
}

/// The `node.reparent` command.
pub(crate) const NODE_REPARENT: CommandSpec =
    CommandSpec::new::<NodeReparent>(NODE_REPARENT_ID, NODE_REPARENT_LABEL, node_reparent_enabled, node_reparent_run);

fn node_reparent_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeReparent>(params, NODE_REPARENT_ID) else {
        return false;
    };
    let project = session.project();
    project.validate_reparent(&params.nodes, params.parent, params.index).is_ok()
        && reparent_allowed(project, params.parent, &params.nodes).is_ok()
}

fn node_reparent_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeReparent>(params, NODE_REPARENT_ID)?;
    project.validate_reparent(&params.nodes, params.parent, params.index)?;
    reparent_allowed(project, params.parent, &params.nodes)
        .map_err(|refusal| CommandError::class(NODE_REPARENT_ID, refusal))?;
    project.reparent_nodes(&params.nodes, params.parent, params.index)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the ungrouping command.
pub const NODE_UNGROUP_ID: &str = "node.ungroup";

/// User-facing label of the ungrouping command.
pub const NODE_UNGROUP_LABEL: Message = Message::CmdUngroup;

/// Parameters for `node.ungroup`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeUngroup {
    /// Ordinary container to flatten into its parent; a component is refused.
    pub node: Id,
}

/// The `node.ungroup` command.
pub(crate) const NODE_UNGROUP: CommandSpec =
    CommandSpec::new::<NodeUngroup>(NODE_UNGROUP_ID, NODE_UNGROUP_LABEL, node_ungroup_enabled, node_ungroup_run);

fn node_ungroup_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeUngroup>(params, NODE_UNGROUP_ID) else {
        return false;
    };
    let project = session.project();
    params.node != project.root().id()
        && project.container(params.node).is_some_and(|c| !c.is_component())
        && flatten_allowed(project, params.node).is_ok()
}

fn node_ungroup_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeUngroup>(params, NODE_UNGROUP_ID)?;
    flatten_allowed(project, params.node).map_err(|refusal| CommandError::class(NODE_UNGROUP_ID, refusal))?;
    project.ungroup_group(params.node)?;
    Ok(CommandOutcome::changed())
}

/// Why moving these nodes into `parent` would put one somewhere its class may not sit
/// (T22, ADR 0361): reparenting reads the same host rule the class assignment does.
fn reparent_allowed(project: &Project, parent: Id, nodes: &[Id]) -> Result<(), crate::ClassRefusal> {
    let host = project.class(parent).unwrap_or(ClassCode::UNCLASSIFIED);
    for node in project.top_most_nodes(nodes) {
        NodeRules::of(project, node).allow_host(host)?;
    }
    Ok(())
}

/// Why flattening `container` into its parent would put a child somewhere its class may not sit.
fn flatten_allowed(project: &Project, container: Id) -> Result<(), crate::ClassRefusal> {
    let Some(parent) = project.parent_of(container) else {
        return Ok(());
    };
    let Some(container) = project.container(container) else {
        return Ok(());
    };
    let children: Vec<Id> = container.children().iter().map(Node::id).collect();
    reparent_allowed(project, parent, &children)
}

/// Stable id of the contact-plane add command.
pub const NODE_CONTACT_PLANE_ADD_ID: &str = "node.contact_plane.add";

/// User-facing label of the contact-plane add command.
pub const NODE_CONTACT_PLANE_ADD_LABEL: Message = Message::CmdAddContactPlane;

/// Parameters for `node.contact_plane.add`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeContactPlaneAdd {
    /// Node whose set receives the contact plane.
    pub node: Id,
    /// The local contact plane record with its stable id.
    pub plane: ContactPlane,
}

/// The `node.contact_plane.add` command.
pub(crate) const NODE_CONTACT_PLANE_ADD: CommandSpec = CommandSpec::new::<NodeContactPlaneAdd>(
    NODE_CONTACT_PLANE_ADD_ID,
    NODE_CONTACT_PLANE_ADD_LABEL,
    node_contact_plane_add_enabled,
    node_contact_plane_add_run,
);

fn node_contact_plane_add_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeContactPlaneAdd>(params, NODE_CONTACT_PLANE_ADD_ID) else {
        return false;
    };
    let Some(set) = session.project().contact_planes(params.node) else {
        return session.project().properties(params.node).is_some();
    };
    set.get(params.plane.id()).is_none() && set.len() < model::MAX_CONTACT_PLANES
}

fn node_contact_plane_add_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeContactPlaneAdd>(params, NODE_CONTACT_PLANE_ADD_ID)?;
    project.add_contact_plane(params.node, params.plane)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the contact-plane set command.
pub const NODE_CONTACT_PLANE_SET_ID: &str = "node.contact_plane.set";

/// User-facing label of the contact-plane set command.
pub const NODE_CONTACT_PLANE_SET_LABEL: Message = Message::CmdSetContactPlane;

/// Parameters for `node.contact_plane.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeContactPlaneSet {
    /// Node whose contact plane set is edited.
    pub node: Id,
    /// The replacement contact plane record, named by its stable id.
    pub plane: ContactPlane,
}

/// The `node.contact_plane.set` command.
pub(crate) const NODE_CONTACT_PLANE_SET: CommandSpec = CommandSpec::new::<NodeContactPlaneSet>(
    NODE_CONTACT_PLANE_SET_ID,
    NODE_CONTACT_PLANE_SET_LABEL,
    node_contact_plane_set_enabled,
    node_contact_plane_set_run,
);

fn node_contact_plane_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeContactPlaneSet>(params, NODE_CONTACT_PLANE_SET_ID) else {
        return false;
    };
    session.project().contact_plane(params.node, params.plane.id()).is_some()
}

fn node_contact_plane_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeContactPlaneSet>(params, NODE_CONTACT_PLANE_SET_ID)?;
    project.set_contact_plane(params.node, params.plane)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the contact-plane remove command.
pub const NODE_CONTACT_PLANE_REMOVE_ID: &str = "node.contact_plane.remove";

/// User-facing label of the contact-plane remove command.
pub const NODE_CONTACT_PLANE_REMOVE_LABEL: Message = Message::CmdRemoveContactPlane;

/// Parameters for `node.contact_plane.remove`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeContactPlaneRemove {
    /// Node whose plane set is edited.
    pub node: Id,
    /// Stable id of the removed plane.
    pub plane: model::ContactPlaneId,
}

/// The `node.contact_plane.remove` command.
pub(crate) const NODE_CONTACT_PLANE_REMOVE: CommandSpec = CommandSpec::new::<NodeContactPlaneRemove>(
    NODE_CONTACT_PLANE_REMOVE_ID,
    NODE_CONTACT_PLANE_REMOVE_LABEL,
    node_contact_plane_remove_enabled,
    node_contact_plane_remove_run,
);

fn node_contact_plane_remove_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeContactPlaneRemove>(params, NODE_CONTACT_PLANE_REMOVE_ID) else {
        return false;
    };
    session.project().contact_plane(params.node, params.plane).is_some()
}

fn node_contact_plane_remove_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeContactPlaneRemove>(params, NODE_CONTACT_PLANE_REMOVE_ID)?;
    project.remove_contact_plane(params.node, params.plane)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the contact-plane primary command.
pub const NODE_CONTACT_PLANE_PRIMARY_ID: &str = "node.contact_plane.primary";

/// User-facing label of the contact-plane primary command.
pub const NODE_CONTACT_PLANE_PRIMARY_LABEL: Message = Message::CmdPrimaryContactPlane;

/// Parameters for `node.contact_plane.primary`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeContactPlanePrimary {
    /// Node whose plane set is edited.
    pub node: Id,
    /// Stable id of the plane to flag primary.
    pub plane: model::ContactPlaneId,
}

/// The `node.contact_plane.primary` command.
pub(crate) const NODE_CONTACT_PLANE_PRIMARY: CommandSpec = CommandSpec::new::<NodeContactPlanePrimary>(
    NODE_CONTACT_PLANE_PRIMARY_ID,
    NODE_CONTACT_PLANE_PRIMARY_LABEL,
    node_contact_plane_primary_enabled,
    node_contact_plane_primary_run,
);

fn node_contact_plane_primary_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeContactPlanePrimary>(params, NODE_CONTACT_PLANE_PRIMARY_ID) else {
        return false;
    };
    session.project().contact_plane(params.node, params.plane).is_some()
}

fn node_contact_plane_primary_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeContactPlanePrimary>(params, NODE_CONTACT_PLANE_PRIMARY_ID)?;
    project.set_primary_contact_plane(params.node, params.plane)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the contact-plane clear command.
pub const NODE_CONTACT_PLANE_CLEAR_ID: &str = "node.contact_plane.clear";

/// User-facing label of the contact-plane clear command.
pub const NODE_CONTACT_PLANE_CLEAR_LABEL: Message = Message::CmdClearContactPlane;

/// Parameters for `node.contact_plane.clear`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeContactPlaneClear {
    /// Node whose contact planes are cleared.
    pub node: Id,
}

/// The `node.contact_plane.clear` command.
pub(crate) const NODE_CONTACT_PLANE_CLEAR: CommandSpec = CommandSpec::new::<NodeContactPlaneClear>(
    NODE_CONTACT_PLANE_CLEAR_ID,
    NODE_CONTACT_PLANE_CLEAR_LABEL,
    node_contact_plane_clear_enabled,
    node_contact_plane_clear_run,
);

fn node_contact_plane_clear_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeContactPlaneClear>(params, NODE_CONTACT_PLANE_CLEAR_ID) else {
        return false;
    };
    session.project().contact_planes(params.node).is_some_and(|set| !set.is_empty())
}

fn node_contact_plane_clear_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeContactPlaneClear>(params, NODE_CONTACT_PLANE_CLEAR_ID)?;
    project.clear_contact_planes(params.node)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the contact-place command.
pub const NODE_CONTACT_PLACE_ID: &str = "node.contact.place";

/// User-facing label of the contact-place command.
pub const NODE_CONTACT_PLACE_LABEL: Message = Message::CmdPlaceOnContact;

/// Parameters for `node.contact.place`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeContactPlace {
    /// Node carrying the source contact plane to attach.
    pub node: Id,
    /// Stable id of the source contact plane on `node`.
    pub plane: model::ContactPlaneId,
    /// Host node carrying the target contact plane.
    pub host: Id,
    /// Stable id of the target contact plane on `host`.
    pub target_plane: model::ContactPlaneId,
    /// In-plane slide along the target plane's `u`/`v` axes; zero when omitted.
    #[serde(default, skip_serializing_if = "slide_is_zero")]
    pub slide: [Length; 2],
    /// Spin about the mated normal; zero when omitted.
    #[serde(default)]
    pub spin: units::Degrees,
}

/// Whether a slide pair is the zero length, so the wire omits it.
fn slide_is_zero(slide: &[Length; 2]) -> bool {
    slide.iter().all(|value| value.is_zero())
}

/// The `node.contact.place` command.
pub(crate) const NODE_CONTACT_PLACE: CommandSpec = CommandSpec::new::<NodeContactPlace>(
    NODE_CONTACT_PLACE_ID,
    NODE_CONTACT_PLACE_LABEL,
    node_contact_place_enabled,
    node_contact_place_run,
);

/// The attachment a contact-place request computes without touching the document.
pub fn contact_place_attachment(
    project: &Project,
    params: &NodeContactPlace,
) -> Result<ContactAttachment, ContactError> {
    project.contact_attachment(params.node, params.plane, params.host, params.target_plane, params.slide, params.spin)
}

fn node_contact_place_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeContactPlace>(params, NODE_CONTACT_PLACE_ID) else {
        return false;
    };
    contact_place_attachment(session.project(), &params).is_ok()
}

fn node_contact_place_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeContactPlace>(params, NODE_CONTACT_PLACE_ID)?;
    project.attach_contact(params.node, params.plane, params.host, params.target_plane, params.slide, params.spin)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the contact detach command.
pub const NODE_CONTACT_DETACH_ID: &str = "node.contact.detach";

/// User-facing label of the contact detach command.
pub const NODE_CONTACT_DETACH_LABEL: Message = Message::CmdDetachContact;

/// Parameters for `node.contact.detach`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeContactDetach {
    /// Node to detach from its host.
    pub node: Id,
}

/// The `node.contact.detach` command.
pub(crate) const NODE_CONTACT_DETACH: CommandSpec = CommandSpec::new::<NodeContactDetach>(
    NODE_CONTACT_DETACH_ID,
    NODE_CONTACT_DETACH_LABEL,
    node_contact_detach_enabled,
    node_contact_detach_run,
);

fn node_contact_detach_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeContactDetach>(params, NODE_CONTACT_DETACH_ID) else {
        return false;
    };
    session.project().contact_host(params.node).is_some()
}

fn node_contact_detach_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeContactDetach>(params, NODE_CONTACT_DETACH_ID)?;
    project.detach_contact(params.node)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the node placement command.
pub const NODE_PLACEMENT_SET_ID: &str = "node.placement.set";

/// User-facing label of the node placement command.
pub const NODE_PLACEMENT_SET_LABEL: Message = Message::CmdPlace;

/// Parameters for `node.placement.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodePlacementSet {
    /// Panel or container to place relative to its parent.
    pub node: Id,
    /// The new rigid placement.
    pub placement: Placement,
    /// Whether this write is the maker's own hand rather than a measured placement.
    ///
    /// The free move and the rotation carry a body where the pointer puts it — through a neighbour and
    /// below the workspace's floor — so the write they ask for is not refused by the body rules. Every
    /// other writer, the inspector's fields included, leaves it false and keeps the refusal (ADR 0162,
    /// ADR 0180).
    #[serde(default)]
    pub unmeasured: bool,
}

/// The `node.placement.set` command.
pub(crate) const NODE_PLACEMENT_SET: CommandSpec = CommandSpec::new::<NodePlacementSet>(
    NODE_PLACEMENT_SET_ID,
    NODE_PLACEMENT_SET_LABEL,
    node_placement_set_enabled,
    node_placement_set_run,
);

fn node_placement_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodePlacementSet>(params, NODE_PLACEMENT_SET_ID) else {
        return false;
    };
    session.project().node(params.node).is_some()
}

fn node_placement_set_run(
    project: &mut Project,
    deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodePlacementSet>(params, NODE_PLACEMENT_SET_ID)?;
    if !params.unmeasured {
        refuse_resting(project, NODE_PLACEMENT_SET_ID, &[(params.node, params.placement)], deps.contact, deps.shapes)?;
    }
    project.set_node_placement(params.node, params.placement)?;
    Ok(CommandOutcome::changed())
}

/// Refuses a placement that would land a part inside one that stays behind (X72, ADR 0162).
///
/// The document answers this question itself (`Project::resting_conflict`), so the gesture that
/// previews the move and the write that records it read one rule: the drag stops at the neighbour,
/// and a typed distance, a palette command or the assistant is refused with a sentence naming the
/// part in the way instead of writing an overlap. Nothing has changed when this returns, so the
/// revision does not move and no undo entry is made.
pub(crate) fn refuse_resting(
    project: &Project,
    command: &'static str,
    placements: &[(Id, Placement)],
    contact: &dyn Contact,
    shapes: &dyn model::ShapeProvider,
) -> Result<(), CommandError> {
    match project.resting_conflict_with(placements, Some(contact), Some(shapes)) {
        Some(resting) => Err(CommandError::resting(command, project, resting)),
        None => Ok(()),
    }
}

/// Stable id of the world-zero placement command.
pub const NODE_PLACEMENT_WORLD_ZERO_ID: &str = "node.placement.world_zero";

/// User-facing label of the world-zero placement command.
pub const NODE_PLACEMENT_WORLD_ZERO_LABEL: Message = Message::CmdPlaceAtWorldZero;

/// Parameters for `node.placement.world_zero`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodePlacementWorldZero {
    /// Panel or container whose parent-relative translation becomes zero.
    pub node: Id,
}

/// The `node.placement.world_zero` command.
///
/// The translation is cleared in the parent frame and the rotation is kept bit-for-bit, so a node
/// inside a turned container lands on that container's origin without turning.
pub(crate) const NODE_PLACEMENT_WORLD_ZERO: CommandSpec = CommandSpec::new::<NodePlacementWorldZero>(
    NODE_PLACEMENT_WORLD_ZERO_ID,
    NODE_PLACEMENT_WORLD_ZERO_LABEL,
    node_placement_world_zero_enabled,
    node_placement_world_zero_run,
);

fn node_placement_world_zero_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodePlacementWorldZero>(params, NODE_PLACEMENT_WORLD_ZERO_ID) else {
        return false;
    };
    let project = session.project();
    params.node != project.root().id() && project.contains_node(params.node)
}

fn node_placement_world_zero_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodePlacementWorldZero>(params, NODE_PLACEMENT_WORLD_ZERO_ID)?;
    if params.node == project.root().id() {
        return Err(ProjectError::RootImmutable { id: params.node }.into());
    }
    let current =
        project.node(params.node).map(|node| node.placement()).ok_or(ProjectError::NodeNotFound { id: params.node })?;
    let placement = current.with_translation(Length::ZERO, Length::ZERO, Length::ZERO).map_err(|error| {
        CommandError::Evaluation { command: NODE_PLACEMENT_WORLD_ZERO_ID, message: error.to_string() }
    })?;
    project.set_node_placement(params.node, placement)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the multi-node placement command.
pub const NODE_PLACEMENT_SET_MANY_ID: &str = "node.placement.set_many";

/// User-facing label of the multi-node placement command.
pub const NODE_PLACEMENT_SET_MANY_LABEL: Message = Message::CmdPlaceSelection;

/// One node and the placement it receives.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodePlacement {
    /// Panel or container to place relative to its parent.
    pub node: Id,
    /// The new rigid placement.
    pub placement: Placement,
}

/// Parameters for `node.placement.set_many`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodePlacementSetMany {
    /// The nodes to place; at least one, each listed once, none the root.
    pub placements: Vec<NodePlacement>,
    /// Whether this write is the maker's own hand rather than a measured placement.
    ///
    /// A finished free move or rotation sets it: the body goes where the gesture put it and the write
    /// is not refused by the body rules. A drag of the object tool leaves it false (ADR 0162, ADR 0180).
    #[serde(default)]
    pub unmeasured: bool,
}

/// The `node.placement.set_many` command.
///
/// The whole batch is one document change: one revision bump and one undo entry, so a gizmo drag
/// that moves a selection is undone in one step.
pub(crate) const NODE_PLACEMENT_SET_MANY: CommandSpec = CommandSpec::new::<NodePlacementSetMany>(
    NODE_PLACEMENT_SET_MANY_ID,
    NODE_PLACEMENT_SET_MANY_LABEL,
    node_placement_set_many_enabled,
    node_placement_set_many_run,
);

fn node_placement_set_many_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodePlacementSetMany>(params, NODE_PLACEMENT_SET_MANY_ID) else {
        return false;
    };
    valid_placement_batch(session.project(), &params.placements)
}

fn node_placement_set_many_run(
    project: &mut Project,
    deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodePlacementSetMany>(params, NODE_PLACEMENT_SET_MANY_ID)?;
    let placements: Vec<(Id, Placement)> =
        params.placements.iter().map(|entry| (entry.node, entry.placement)).collect();
    if !params.unmeasured {
        refuse_resting(project, NODE_PLACEMENT_SET_MANY_ID, &placements, deps.contact, deps.shapes)?;
    }
    project.set_node_placements(&placements)?;
    Ok(CommandOutcome::changed())
}

fn valid_placement_batch(project: &Project, placements: &[NodePlacement]) -> bool {
    if placements.is_empty() {
        return false;
    }
    let root = project.root().id();
    let mut seen = HashSet::new();
    placements.iter().all(|entry| seen.insert(entry.node) && entry.node != root && project.contains_node(entry.node))
}

/// Stable id of the pivot edit command.
pub const NODE_PIVOT_SET_ID: &str = "node.pivot.set";

/// User-facing label of the pivot edit command.
pub const NODE_PIVOT_SET_LABEL: Message = Message::CmdSetPivot;

/// Parameters for `node.pivot.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodePivotSet {
    /// Node whose pivot moves; a panel's pivot is derived and is refused.
    pub node: Id,
    /// The new pivot in the node's own frame, in exact micrometres.
    pub pivot: PivotLocal,
}

/// The `node.pivot.set` command.
pub(crate) const NODE_PIVOT_SET: CommandSpec = CommandSpec::new::<NodePivotSet>(
    NODE_PIVOT_SET_ID,
    NODE_PIVOT_SET_LABEL,
    node_pivot_set_enabled,
    node_pivot_set_run,
);

fn node_pivot_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodePivotSet>(params, NODE_PIVOT_SET_ID) else {
        return false;
    };
    let project = session.project();
    project.node(params.node).is_some() && project.panel(params.node).is_none()
}

fn node_pivot_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodePivotSet>(params, NODE_PIVOT_SET_ID)?;
    project.set_node_pivot(params.node, params.pivot)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the saved cutaway flag command.
pub const NODE_CUTAWAY_SET_ID: &str = "node.cutaway.set";

/// User-facing label of the saved cutaway flag command.
pub const NODE_CUTAWAY_SET_LABEL: Message = Message::CmdSetCutaway;

/// Parameters for `node.cutaway.set`.
///
/// A wall panel, an object or a room group carries the saved `cutaway` flag: when true the viewport
/// omits the node and its subtree while the camera stands on its outer side, its local `+Z` beyond
/// its own box (U175), and the final render keeps every face for shadows and secondary bounces while
/// declining them on camera rays alone (U211). The flag is document data and survives a reopen and
/// an undo; the session's hidden flag stays view state and is never written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeCutawaySet {
    /// The panel, object or container that carries the flag; the root is refused.
    pub node: Id,
    /// Whether the node hides from the camera on its outer side while staying solid for light.
    pub cutaway: bool,
}

/// The `node.cutaway.set` command.
pub(crate) const NODE_CUTAWAY_SET: CommandSpec = CommandSpec::new::<NodeCutawaySet>(
    NODE_CUTAWAY_SET_ID,
    NODE_CUTAWAY_SET_LABEL,
    node_cutaway_set_enabled,
    node_cutaway_set_run,
);

/// Whether a node can carry the saved cutaway flag: any node that draws or holds a box.
fn takes_cutaway(project: &Project, id: Id) -> bool {
    id != project.root().id() && matches!(project.node(id), Some(Node::Panel(_) | Node::Object(_) | Node::Container(_)))
}

fn node_cutaway_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeCutawaySet>(params, NODE_CUTAWAY_SET_ID) else {
        return false;
    };
    takes_cutaway(session.project(), params.node)
}

fn node_cutaway_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeCutawaySet>(params, NODE_CUTAWAY_SET_ID)?;
    if !takes_cutaway(project, params.node) {
        return Err(CommandError::InvalidParams {
            command: NODE_CUTAWAY_SET_ID,
            message: format!(
                "node {} is not a wall panel, object or group; only a node that draws or holds a box can be cut away",
                params.node
            ),
        });
    }
    project.set_property(params.node, SYSTEM_CUTAWAY, PropertyValue::bool(params.cutaway))?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the decor placement command.
pub const NODE_DECOR_SET_ID: &str = "node.decor.set";

/// User-facing label of the decor placement command.
pub const NODE_DECOR_SET_LABEL: Message = Message::CmdSetDecor;

/// Parameters for `node.decor.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeDecorSet {
    /// Node whose picture placement changes; a panel and an object draw a surface, and a container,
    /// a camera and a light are refused.
    pub node: Id,
    /// The placement to store, or `None` to fall back to the record's own coverage and turn.
    ///
    /// Every field is required when a mapping is given: a scale in micrometres of board per picture
    /// width, an offset in two axes of the node's own frame, and a quarter-turn count.
    #[serde(default)]
    pub mapping: Option<DecorMapping>,
}

/// The `node.decor.set` command.
pub(crate) const NODE_DECOR_SET: CommandSpec = CommandSpec::new::<NodeDecorSet>(
    NODE_DECOR_SET_ID,
    NODE_DECOR_SET_LABEL,
    node_decor_set_enabled,
    node_decor_set_run,
);

fn node_decor_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeDecorSet>(params, NODE_DECOR_SET_ID) else {
        return false;
    };
    let project = session.project();
    let id = params.node;
    id != project.root().id() && (project.panel(id).is_some() || project.object(id).is_some())
}

fn node_decor_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeDecorSet>(params, NODE_DECOR_SET_ID)?;
    project.set_node_decor(params.node, params.mapping)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the panel texture direction command.
pub const NODE_DECOR_DIRECTION_SET_ID: &str = "node.decor_direction.set";

/// User-facing label of the panel texture direction command.
pub const NODE_DECOR_DIRECTION_SET_LABEL: Message = Message::CmdSetTextureDirection;

/// Parameters for `node.decor_direction.set` (U183).
///
/// Names how a panel's material picture is oriented on it: along its length, along its width, or
/// at an angle in degrees from its length (0 up to, not including, 360). `None` clears the
/// direction, so the frame falls back to the record's default and then to the quarter-turn
/// mapping. Only a panel carries a texture direction.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeDecorDirectionSet {
    /// Panel whose texture direction changes.
    pub node: Id,
    /// The direction to store, or `None` for the record's default.
    #[serde(default)]
    pub direction: Option<DecorDirection>,
}

/// The `node.decor_direction.set` command.
pub(crate) const NODE_DECOR_DIRECTION_SET: CommandSpec = CommandSpec::new::<NodeDecorDirectionSet>(
    NODE_DECOR_DIRECTION_SET_ID,
    NODE_DECOR_DIRECTION_SET_LABEL,
    node_decor_direction_set_enabled,
    node_decor_direction_set_run,
);

fn node_decor_direction_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeDecorDirectionSet>(params, NODE_DECOR_DIRECTION_SET_ID) else {
        return false;
    };
    let project = session.project();
    params.node != project.root().id() && project.panel(params.node).is_some()
}

fn node_decor_direction_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeDecorDirectionSet>(params, NODE_DECOR_DIRECTION_SET_ID)?;
    project.set_node_decor_direction(params.node, params.direction)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the render material assignment command.
pub const NODE_MATERIAL_SET_ID: &str = "node.material.set";

/// User-facing label of the render material assignment command.
pub const NODE_MATERIAL_SET_LABEL: Message = Message::CmdSetMaterial;

/// Parameters for `node.material.set`.
///
/// The command gives a panel or an object the base record of the workshop's render library that
/// every surface of it wears, and optionally the finish laid over it, or clears the slot so the
/// frame draws the placeholder tone (ADR 0245, O18). The two records compose into one surface.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeMaterialSet {
    /// Node that wears the material; a panel and an object draw a surface, and a container, a
    /// camera and a light are refused.
    pub node: Id,
    /// The base record to wear, or `None` to keep no material at all.
    ///
    /// A reference the workshop's library does not hold is accepted: a scene travels between
    /// workshops with the numbers it named, and the frame draws that node in the placeholder tone
    /// (ADR 0245).
    #[serde(default)]
    pub material: Option<MaterialRef>,
    /// The finish laid over the base, or `None` for the base alone (O18).
    ///
    /// A finish without a base is refused by name: a coat has nothing to be seen through.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish: Option<MaterialRef>,
}

impl NodeMaterialSet {
    /// The appearance the parameters name, refusing a finish with no base.
    fn appearance(&self) -> Result<Option<Appearance>, ProjectError> {
        match (self.material, self.finish) {
            (Some(base), finish) => Ok(Some(Appearance::new(base, finish))),
            (None, None) => Ok(None),
            (None, Some(finish)) => Err(ProjectError::FinishWithoutBase { id: self.node, finish }),
        }
    }
}

/// The `node.material.set` command.
pub(crate) const NODE_MATERIAL_SET: CommandSpec = CommandSpec::new::<NodeMaterialSet>(
    NODE_MATERIAL_SET_ID,
    NODE_MATERIAL_SET_LABEL,
    node_material_set_enabled,
    node_material_set_run,
);

fn node_material_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeMaterialSet>(params, NODE_MATERIAL_SET_ID) else {
        return false;
    };
    let project = session.project();
    let id = params.node;
    params.appearance().is_ok()
        && id != project.root().id()
        && (project.panel(id).is_some() || project.object(id).is_some())
}

fn node_material_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeMaterialSet>(params, NODE_MATERIAL_SET_ID)?;
    let appearance = params.appearance()?;
    project.set_node_material(params.node, appearance)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the bulk render material assignment command.
pub const NODE_MATERIAL_SET_MANY_ID: &str = "node.material.set_many";

/// User-facing label of the bulk render material assignment command.
pub const NODE_MATERIAL_SET_MANY_LABEL: Message = Message::CmdSetMaterialSelection;

/// Parameters for `node.material.set_many`.
///
/// The selector names the nodes to paint; every matched panel and object receives the base record
/// and the optional finish in one revision and one undo entry, through the same project mutation
/// `node.material.set` uses (U173). A container the selector also matched draws no surface and is
/// left alone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeMaterialSetMany {
    /// The selector matching the nodes to paint.
    pub selector: NodeSelector,
    /// The base record to wear, or `None` to clear the render material of every match.
    #[serde(default)]
    pub material: Option<MaterialRef>,
    /// The finish laid over the base, or `None` for the base alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish: Option<MaterialRef>,
}

impl NodeMaterialSetMany {
    /// The appearance the parameters name, refusing a finish with no base.
    fn appearance(&self) -> Result<Option<Appearance>, CommandError> {
        match (self.material, self.finish) {
            (Some(base), finish) => Ok(Some(Appearance::new(base, finish))),
            (None, None) => Ok(None),
            (None, Some(_)) => Err(CommandError::InvalidParams {
                command: NODE_MATERIAL_SET_MANY_ID,
                message: "`finish` needs a `material` base to sit over".to_owned(),
            }),
        }
    }

    /// The panels and objects the selector paints; refuses a selector that matches no surface.
    fn targets(&self, project: &Project) -> Result<Vec<Id>, CommandError> {
        let invalid = |message: String| CommandError::InvalidParams { command: NODE_MATERIAL_SET_MANY_ID, message };
        self.selector.validate(project).map_err(invalid)?;
        let matches = self.selector.select(project);
        if matches.is_empty() {
            return Err(invalid("the selector matches no node".to_owned()));
        }
        let targets: Vec<Id> = matches.into_iter().filter(|id| project.takes_render_material(*id)).collect();
        if targets.is_empty() {
            return Err(invalid(
                "the selector matches no panel or object; only a panel and an object wear a render material".to_owned(),
            ));
        }
        Ok(targets)
    }
}

/// The `node.material.set_many` command.
///
/// One command paints every node a selector matches, in one revision and one undo entry: the bulk
/// twin of `node.material.set` for a whole cabinet group the U170 cleanup had to enumerate by hand.
pub(crate) const NODE_MATERIAL_SET_MANY: CommandSpec = CommandSpec::new::<NodeMaterialSetMany>(
    NODE_MATERIAL_SET_MANY_ID,
    NODE_MATERIAL_SET_MANY_LABEL,
    node_material_set_many_enabled,
    node_material_set_many_run,
);

fn node_material_set_many_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeMaterialSetMany>(params, NODE_MATERIAL_SET_MANY_ID) else {
        return false;
    };
    params.appearance().is_ok() && params.targets(session.project()).is_ok()
}

fn node_material_set_many_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeMaterialSetMany>(params, NODE_MATERIAL_SET_MANY_ID)?;
    let appearance = params.appearance()?;
    let targets = params.targets(project)?;
    let changes: Vec<(Id, Option<Appearance>)> = targets.into_iter().map(|id| (id, appearance)).collect();
    project.set_nodes_material(&changes)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the pivot centring command.
pub const NODE_PIVOT_CENTER_ID: &str = "node.pivot.center";

/// User-facing label of the pivot centring command.
pub const NODE_PIVOT_CENTER_LABEL: Message = Message::CmdCenterPivot;

/// Parameters for `node.pivot.center`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodePivotCenter {
    /// Node whose pivot moves to its local bounds centre; a panel's pivot is derived and is refused.
    pub node: Id,
}

/// The `node.pivot.center` command.
pub(crate) const NODE_PIVOT_CENTER: CommandSpec = CommandSpec::new::<NodePivotCenter>(
    NODE_PIVOT_CENTER_ID,
    NODE_PIVOT_CENTER_LABEL,
    node_pivot_center_enabled,
    node_pivot_center_run,
);

fn node_pivot_center_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodePivotCenter>(params, NODE_PIVOT_CENTER_ID) else {
        return false;
    };
    let project = session.project();
    project.node(params.node).is_some() && project.panel(params.node).is_none()
}

fn node_pivot_center_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodePivotCenter>(params, NODE_PIVOT_CENTER_ID)?;
    project.center_node_pivot(params.node)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the origin re-base command.
pub const NODE_ORIGIN_REBASE_ID: &str = "node.origin.rebase";

/// User-facing label of the origin re-base command.
pub const NODE_ORIGIN_REBASE_LABEL: Message = Message::CmdRebaseOrigin;

/// Parameters for `node.origin.rebase`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeOriginRebase {
    /// Node whose local zero moves; the panel, primitive, camera and light frames are fixed.
    pub node: Id,
    /// The content point that becomes the new local zero.
    pub strategy: FrameAnchor,
}

/// The `node.origin.rebase` command.
pub(crate) const NODE_ORIGIN_REBASE: CommandSpec = CommandSpec::new::<NodeOriginRebase>(
    NODE_ORIGIN_REBASE_ID,
    NODE_ORIGIN_REBASE_LABEL,
    node_origin_rebase_enabled,
    node_origin_rebase_run,
);

fn node_origin_rebase_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeOriginRebase>(params, NODE_ORIGIN_REBASE_ID) else {
        return false;
    };
    let project = session.project();
    params.node != project.root().id() && project.contains_node(params.node)
}

fn node_origin_rebase_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeOriginRebase>(params, NODE_ORIGIN_REBASE_ID)?;
    project.rebase_origin(params.node, params.strategy)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the property edit command.
pub const NODE_PROPERTY_SET_ID: &str = "node.property.set";

/// User-facing label of the property edit command.
pub const NODE_PROPERTY_SET_LABEL: Message = Message::CmdSetProperty;

/// Stable id of the multi-node property edit command.
pub const NODE_PROPERTY_SET_MANY_ID: &str = "node.property.set_many";

/// User-facing label of the multi-node property edit command.
pub const NODE_PROPERTY_SET_MANY_LABEL: Message = Message::CmdSetProperties;

/// Stable id of the property removal command.
pub const NODE_PROPERTY_CLEAR_ID: &str = "node.property.clear";

/// User-facing label of the property removal command.
pub const NODE_PROPERTY_CLEAR_LABEL: Message = Message::CmdClearProperty;

/// Stable id of the component-to-group conversion command.
pub const NODE_COMPONENT_CONVERT_TO_GROUP_ID: &str = "node.component.convert_to_group";

/// User-facing label of the component-to-group conversion command.
pub const NODE_COMPONENT_CONVERT_TO_GROUP_LABEL: Message = Message::CmdConvertToGroup;

/// Parameters for `node.property.set`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodePropertySet {
    /// Panel or container that receives the property.
    pub node: Id,
    /// Property key; a reserved system key requires its documented value type.
    pub key: String,
    /// The typed value to store.
    pub value: PropertyValue,
}

/// The `node.property.set` command.
pub(crate) const NODE_PROPERTY_SET: CommandSpec = CommandSpec::new::<NodePropertySet>(
    NODE_PROPERTY_SET_ID,
    NODE_PROPERTY_SET_LABEL,
    property_set_enabled,
    property_set_run,
);

fn property_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodePropertySet>(params, NODE_PROPERTY_SET_ID) else {
        return false;
    };
    let project = session.project();
    params.node != project.root().id()
        && project.contains_node(params.node)
        && class_allows_parent(project, params.node, &params.key, &params.value, NODE_PROPERTY_SET_ID).is_ok()
}

fn property_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodePropertySet>(params, NODE_PROPERTY_SET_ID)?;
    class_allows_parent(project, params.node, &params.key, &params.value, NODE_PROPERTY_SET_ID)?;
    project.set_property(params.node, &params.key, params.value)?;
    Ok(CommandOutcome::changed())
}

/// One property change in a batch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeProperty {
    /// Panel or container that receives the value.
    pub node: Id,
    /// Property key.
    pub key: String,
    /// The typed value to store.
    pub value: PropertyValue,
}

/// Parameters for `node.property.set_many`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodePropertySetMany {
    /// The changes; at least one, each node and key listed once, none the root.
    pub properties: Vec<NodeProperty>,
}

/// The `node.property.set_many` command.
///
/// The whole batch is one document change: one revision bump and one undo entry, so editing a
/// selection's properties is undone in one step.
pub(crate) const NODE_PROPERTY_SET_MANY: CommandSpec = CommandSpec::new::<NodePropertySetMany>(
    NODE_PROPERTY_SET_MANY_ID,
    NODE_PROPERTY_SET_MANY_LABEL,
    property_set_many_enabled,
    property_set_many_run,
);

fn property_set_many_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodePropertySetMany>(params, NODE_PROPERTY_SET_MANY_ID) else {
        return false;
    };
    let project = session.project();
    let root = project.root().id();
    let mut seen = HashSet::new();
    !params.properties.is_empty()
        && params.properties.iter().all(|entry| {
            seen.insert((entry.node, entry.key.as_str()))
                && entry.node != root
                && project.contains_node(entry.node)
                && class_allows_parent(project, entry.node, &entry.key, &entry.value, NODE_PROPERTY_SET_MANY_ID).is_ok()
        })
}

fn property_set_many_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodePropertySetMany>(params, NODE_PROPERTY_SET_MANY_ID)?;
    for entry in &params.properties {
        class_allows_parent(project, entry.node, &entry.key, &entry.value, NODE_PROPERTY_SET_MANY_ID)?;
    }
    let changes: Vec<PropertyChange> = params
        .properties
        .into_iter()
        .map(|entry| PropertyChange { node: entry.node, key: entry.key, value: entry.value })
        .collect();
    project.set_properties(&changes)?;
    Ok(CommandOutcome::changed())
}

/// Parameters for `node.property.clear`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodePropertyClear {
    /// Panel or container whose property is removed.
    pub node: Id,
    /// Property key to remove.
    pub key: String,
}

/// The `node.property.clear` command.
pub(crate) const NODE_PROPERTY_CLEAR: CommandSpec = CommandSpec::new::<NodePropertyClear>(
    NODE_PROPERTY_CLEAR_ID,
    NODE_PROPERTY_CLEAR_LABEL,
    property_clear_enabled,
    property_clear_run,
);

fn property_clear_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodePropertyClear>(params, NODE_PROPERTY_CLEAR_ID) else {
        return false;
    };
    let project = session.project();
    params.node != project.root().id()
        && project.properties(params.node).is_some_and(|properties| properties.contains_key(&params.key))
}

fn property_clear_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodePropertyClear>(params, NODE_PROPERTY_CLEAR_ID)?;
    project.clear_property(params.node, &params.key)?;
    Ok(CommandOutcome::changed())
}

/// Parameters for `node.component.convert_to_group`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeComponentConvertToGroup {
    /// Component container to demote and flatten.
    pub node: Id,
}

/// The `node.component.convert_to_group` command.
pub(crate) const NODE_COMPONENT_CONVERT_TO_GROUP: CommandSpec = CommandSpec::new::<NodeComponentConvertToGroup>(
    NODE_COMPONENT_CONVERT_TO_GROUP_ID,
    NODE_COMPONENT_CONVERT_TO_GROUP_LABEL,
    component_convert_to_group_enabled,
    component_convert_to_group_run,
);

fn component_convert_to_group_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeComponentConvertToGroup>(params, NODE_COMPONENT_CONVERT_TO_GROUP_ID) else {
        return false;
    };
    let project = session.project();
    params.node != project.root().id()
        && project.is_component(params.node)
        && flatten_allowed(project, params.node).is_ok()
}

fn component_convert_to_group_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeComponentConvertToGroup>(params, NODE_COMPONENT_CONVERT_TO_GROUP_ID)?;
    flatten_allowed(project, params.node)
        .map_err(|refusal| CommandError::class(NODE_COMPONENT_CONVERT_TO_GROUP_ID, refusal))?;
    project.convert_to_group(params.node)?;
    Ok(CommandOutcome::changed())
}

/// The mounting gate: a class may only be assigned where its row says the object may sit.
///
/// The class arrives after the node, so assignment is the moment the host rule becomes checkable:
/// a sink is assigned under a worktop and a hinge under a door, and a row that names no such host
/// is refused with the reason. They key is read before the value, so an edit of any other property
/// is untouched, and an unclassified or unknown host never refuses (see [`NodeRules`]).
fn class_allows_parent(
    project: &Project,
    node: Id,
    key: &str,
    value: &PropertyValue,
    command: &'static str,
) -> Result<(), CommandError> {
    if key != SYSTEM_CLASS {
        return Ok(());
    }
    let PropertyValue::Class { value: class } = value else {
        return Ok(());
    };
    let Some(parent) = project.parent_of(node) else {
        return Ok(());
    };
    let host = project.class(parent).unwrap_or(ClassCode::UNCLASSIFIED);
    NodeRules::of_code(*class).allow_host(host).map_err(|refusal| CommandError::class(command, refusal))
}

pub(crate) fn parse<T: serde::de::DeserializeOwned>(params: &Value, command: &'static str) -> Result<T, CommandError> {
    T::deserialize(params).map_err(|error| CommandError::InvalidParams { command, message: error.to_string() })
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
}

pub(crate) fn validate_name(name: &str, command: &'static str) -> Result<(), CommandError> {
    if valid_name(name) {
        Ok(())
    } else {
        Err(CommandError::InvalidParams { command, message: "name must not be empty".to_owned() })
    }
}

#[cfg(test)]
mod contact_tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::commands::CommandRegistry;
    use geom::DVec3;
    use model::{ContactPlaneId, ContactPlanes, Geometry, Mesh, Placement, Project, PropertyValue, SYSTEM_CLASS};
    use testkit::{millimetres, sample_catalog, sample_project};
    use units::Length;

    fn box_node(project: &mut Project, name: &str, class: &str) -> Id {
        let size = |value: i64| Length::from_millimetres(value).expect("a length");
        let vertices = vec![
            [size(0), size(0), size(0)],
            [size(100), size(0), size(0)],
            [size(100), size(100), size(0)],
            [size(0), size(100), size(0)],
            [size(0), size(0), size(100)],
            [size(100), size(0), size(100)],
            [size(100), size(100), size(100)],
            [size(0), size(100), size(100)],
        ];
        let mesh = Mesh::new(
            vertices,
            vec![
                vec![0, 3, 2, 1],
                vec![4, 5, 6, 7],
                vec![0, 1, 5, 4],
                vec![1, 2, 6, 5],
                vec![2, 3, 7, 6],
                vec![3, 0, 4, 7],
            ],
        )
        .expect("box");
        let root = project.root().id();
        let id = project.add_object(root, name, Placement::IDENTITY, Geometry::mesh(mesh)).expect("box node");
        let code: ClassCode = class.parse().expect("class");
        project.set_property(id, SYSTEM_CLASS, PropertyValue::class(code)).expect("class");
        id
    }

    fn point(x: i64, y: i64, z: i64) -> [Length; 3] {
        [millimetres(x), millimetres(y), millimetres(z)]
    }

    fn pid(value: u32) -> ContactPlaneId {
        ContactPlaneId::new(value).expect("plane id")
    }

    #[test]
    fn a_contact_place_command_previews_then_writes_one_undo_entry_and_rehosts_once() {
        let mut project = sample_project();
        let host_one = box_node(&mut project, "Panel One", "10.11");
        let host_two = box_node(&mut project, "Panel Two", "10.11");
        let worktop = box_node(&mut project, "Worktop", "20.01");
        let pendant = box_node(&mut project, "Pendant", "85.01");
        let plane = ContactPlane::new(pid(1), [Length::ZERO; 3], DVec3::Z).expect("plane");
        let host_one_plane = ContactPlane::new(pid(1), point(10, 20, 100), -DVec3::Z).expect("host one plane");
        let host_two_plane = ContactPlane::new(pid(1), point(40, 50, 100), -DVec3::Z).expect("host two plane");
        let worktop_plane = ContactPlane::new(pid(1), point(0, 0, 900), -DVec3::Z).expect("worktop plane");
        let mut session = Session::with_directory(project, sample_catalog());
        let registry = CommandRegistry::new();

        let add_plane = registry.get(NODE_CONTACT_PLANE_ADD_ID).expect("plane add registered");
        let add_params =
            serde_json::to_value(NodeContactPlaneAdd { node: pendant, plane: plane.clone() }).expect("params");
        assert!(add_plane.enabled(&session, &add_params));
        session.dispatch(NODE_CONTACT_PLANE_ADD_ID, &add_params).expect("add the plane by command");
        assert_eq!(session.project().contact_plane(pendant, pid(1)), Some(plane.clone().with_primary(true)));
        session.undo().expect("one undo clears the command's plane");
        assert!(session.project().contact_planes(pendant).is_none());
        session.redo().expect("redo restores the plane");
        let clear = registry.get(NODE_CONTACT_PLANE_CLEAR_ID).expect("plane clear registered");
        session.dispatch(NODE_CONTACT_PLANE_CLEAR_ID, &serde_json::json!({"node": pendant})).expect("clear");
        assert!(session.project().contact_planes(pendant).is_none());
        session.undo().expect("undo restores the plane");
        assert!(clear.enabled(&session, &serde_json::json!({"node": pendant})));
        // Re-add the target planes on the hosts (the earlier undo only touched the pendant).
        for (host, target) in [(host_one, host_one_plane), (host_two, host_two_plane), (worktop, worktop_plane)] {
            let params = serde_json::to_value(NodeContactPlaneAdd { node: host, plane: target }).expect("params");
            session.dispatch(NODE_CONTACT_PLANE_ADD_ID, &params).expect("add host target plane");
        }

        let first = NodeContactPlace {
            node: pendant,
            plane: pid(1),
            host: host_one,
            target_plane: pid(1),
            slide: [Length::ZERO; 2],
            spin: units::Degrees::from_millidegrees(0),
        };
        let first_value = serde_json::to_value(&first).expect("params");
        let place = registry.get(NODE_CONTACT_PLACE_ID).expect("contact place registered");
        assert!(place.enabled(&session, &first_value));

        // A preview computes the attachment without changing the document.
        let revision = session.project().revision();
        let preview = contact_place_attachment(session.project(), &first).expect("preview attachment");
        assert_eq!(session.project().revision(), revision, "a preview is not an edit");
        assert_eq!(session.project().contact_host(pendant), None, "no binding before the command");
        assert!((preview.placement().translation() - DVec3::new(10.0, 20.0, 100.0)).length() < 1.0e-6);

        // The command stores placement and binding in one undo entry.
        session.dispatch(NODE_CONTACT_PLACE_ID, &first_value).expect("place on the host");
        let binding = session.project().contact_host(pendant).expect("bound");
        assert_eq!(binding.host(), host_one);
        assert_eq!(binding.target_plane(), pid(1));
        assert_eq!(binding.face(), -DVec3::Z);
        session.undo().expect("one undo removes the binding");
        assert!(session.project().contact_host(pendant).is_none());
        session.redo().expect("redo restores the binding");
        assert_eq!(session.project().contact_host(pendant).map(|binding| binding.host()), Some(host_one));

        // A second valid host produces a preview, then one command moves the item; one undo returns it.
        let second = NodeContactPlace {
            node: pendant,
            plane: pid(1),
            host: host_two,
            target_plane: pid(1),
            slide: [Length::ZERO; 2],
            spin: units::Degrees::from_millidegrees(0),
        };
        let second_value = serde_json::to_value(&second).expect("params");
        assert!(place.enabled(&session, &second_value));
        let revision = session.project().revision();
        let preview = contact_place_attachment(session.project(), &second).expect("second preview");
        assert!((preview.placement().translation() - DVec3::new(40.0, 50.0, 100.0)).length() < 1.0e-6);
        assert_eq!(session.project().revision(), revision, "the preview moved nothing");
        session.dispatch(NODE_CONTACT_PLACE_ID, &second_value).expect("rehost");
        assert_eq!(session.project().contact_host(pendant).map(|binding| binding.host()), Some(host_two));
        session.undo().expect("one undo returns to the first host");
        assert_eq!(session.project().contact_host(pendant).map(|binding| binding.host()), Some(host_one));

        // A forbidden host class and a missing target plane are refused by name.
        let forbidden = NodeContactPlace {
            node: pendant,
            plane: pid(1),
            host: worktop,
            target_plane: pid(1),
            slide: [Length::ZERO; 2],
            spin: units::Degrees::from_millidegrees(0),
        };
        assert!(!place.enabled(&session, &serde_json::to_value(&forbidden).expect("params")));
        let missing = NodeContactPlace {
            node: pendant,
            plane: pid(1),
            host: host_one,
            target_plane: pid(9),
            slide: [Length::ZERO; 2],
            spin: units::Degrees::from_millidegrees(0),
        };
        assert!(!place.enabled(&session, &serde_json::to_value(&missing).expect("params")));
        let _ = ContactPlanes::new(Vec::new()).expect("empty set");
    }
}

#[cfg(test)]
mod reparent_tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::commands::CommandRegistry;
    use geom::{DQuat, DVec3};
    use model::{Envelope, Geometry, PropertyValue, SYSTEM_CLASS};
    use testkit::{millimetres, sample_catalog, sample_project};

    fn value(node: Vec<Id>, parent: Id, index: Option<usize>) -> Value {
        serde_json::to_value(NodeReparent { nodes: node, parent, index }).expect("params json")
    }

    #[test]
    fn node_reparent_moves_panels_preserving_world_bounds_and_undo_order() {
        let mut project = sample_project();
        let root = project.root().id();
        let shelf = Id::new(2).expect("shelf");
        let drawer = Id::new(3).expect("drawer");
        let front = Id::new(4).expect("front");
        let target_placement =
            Placement::new(DVec3::new(120.0, -40.0, 30.0), DQuat::from_rotation_z(0.6)).expect("target frame");
        let target = project.add_component(root, "Target", target_placement).expect("target group");
        let source_placement =
            Placement::new(DVec3::new(15.0, 25.0, 35.0), DQuat::from_rotation_x(0.25)).expect("source frame");
        project.set_node_placement(drawer, source_placement).expect("turn the source group");
        let shelf_before = project.bounds_world(shelf).expect("shelf bounds before");
        let front_before = project.bounds_world(front).expect("front bounds before");
        let old_parents = (project.parent_of(shelf), project.parent_of(front));
        let old_order: Vec<Id> = project.container(drawer).expect("drawer").children().iter().map(Node::id).collect();

        let mut session = Session::with_directory(project, sample_catalog());
        let registry = CommandRegistry::new();
        let spec = registry.get(NODE_REPARENT_ID).expect("node.reparent is registered");
        let params = value(vec![shelf, front], target, None);
        assert!(spec.enabled(&session, &params), "the reparent is valid");
        let revision = session.project().revision();

        session.dispatch(NODE_REPARENT_ID, &params).expect("dispatch node.reparent");
        assert_eq!(session.project().revision().get(), revision.get() + 1, "one undo entry, one revision");
        assert_eq!(session.project().parent_of(shelf), Some(target));
        assert_eq!(session.project().parent_of(front), Some(target));
        let moved: Vec<Id> =
            session.project().container(target).expect("target").children().iter().map(Node::id).collect();
        assert_eq!(moved, vec![shelf, front], "input order is kept when appended");

        let same_box = |after: Option<(DVec3, DVec3)>, before: (DVec3, DVec3), what: &str| {
            let (min, max) = after.expect("bounds after");
            assert!((min - before.0).length() < 1.1e-3, "{what}: min {min:?} against {:?}", before.0);
            assert!((max - before.1).length() < 1.1e-3, "{what}: max {max:?} against {:?}", before.1);
        };
        same_box(session.project().bounds_world(shelf), shelf_before, "shelf");
        same_box(session.project().bounds_world(front), front_before, "front");

        session.undo().expect("one undo restores the old parents and order");
        assert_eq!((session.project().parent_of(shelf), session.project().parent_of(front)), old_parents);
        let order: Vec<Id> =
            session.project().container(drawer).expect("drawer").children().iter().map(Node::id).collect();
        assert_eq!(order, old_order);
        same_box(session.project().bounds_world(shelf), shelf_before, "shelf after undo");
        same_box(session.project().bounds_world(front), front_before, "front after undo");
        session.redo().expect("redo restores the move");
        assert_eq!(session.project().parent_of(front), Some(target));
    }

    #[test]
    fn node_reparent_refuses_root_descendant_and_a_host_class_and_writes_nothing() {
        let mut project = sample_project();
        let root = project.root().id();
        let shelf = Id::new(2).expect("shelf");
        let drawer = Id::new(3).expect("drawer");
        let front = Id::new(4).expect("front");
        let nested = project.add_component(drawer, "Inner", Placement::IDENTITY).expect("nested group");
        let envelope = Envelope::new(millimetres(600), millimetres(500), millimetres(720)).expect("envelope");
        let product = project
            .add_product(root, "Cabinet", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
            .expect("product");
        let sink = project
            .add_object(
                root,
                "Sink",
                Placement::IDENTITY,
                Geometry::mesh(
                    model::Mesh::cuboid([millimetres(0); 3], [millimetres(500), millimetres(400), millimetres(200)])
                        .expect("box"),
                ),
            )
            .expect("object");
        project
            .set_property(sink, SYSTEM_CLASS, PropertyValue::class("60.01".parse().expect("sink class")))
            .expect("a sink class on the root child");

        let mut session = Session::with_directory(project, sample_catalog());
        let registry = CommandRegistry::new();
        let spec = registry.get(NODE_REPARENT_ID).expect("node.reparent is registered");
        let revision = session.project().revision();

        for (bad, what) in [
            (value(vec![root], drawer, None), "root"),
            (value(vec![drawer], nested, None), "own descendant"),
            (value(vec![drawer], drawer, None), "itself"),
            (value(vec![shelf], Id::new(999).expect("missing"), None), "missing target"),
        ] {
            assert!(!spec.enabled(&session, &bad), "{what} is refused by enabled");
            assert!(session.dispatch(NODE_REPARENT_ID, &bad).is_err(), "{what} is refused by run");
        }
        let host_refusal = value(vec![sink], product, None);
        assert!(!spec.enabled(&session, &host_refusal), "the class host gate refuses a sink in a cabinet");
        let error = session.dispatch(NODE_REPARENT_ID, &host_refusal).expect_err("the host gate is in run too");
        assert!(matches!(error, CommandError::ClassRefused { .. }), "the refusal carries the class reason: {error:?}");
        assert_eq!(session.project().revision(), revision, "a refused reparent writes nothing");
        assert_eq!(session.project().parent_of(front), Some(drawer));
        assert_eq!(session.project().parent_of(sink), Some(root));

        // A missing container or empty list is refused with a readable error, not a panic.
        assert!(session.dispatch(NODE_REPARENT_ID, &value(vec![shelf], Id::new(999).expect("missing"), None)).is_err());
        assert!(session.dispatch(NODE_REPARENT_ID, &value(Vec::new(), drawer, None)).is_err());
        assert!(
            session
                .dispatch(NODE_REPARENT_ID, &serde_json::json!({"nodes": [shelf], "parent": drawer, "bogus": 1}))
                .is_err()
        );
    }

    #[test]
    fn a_reparent_parameter_round_trips_with_and_without_index() {
        let shelf = Id::new(2).expect("shelf");
        let drawer = Id::new(3).expect("drawer");
        for params in [
            NodeReparent { nodes: vec![shelf], parent: drawer, index: None },
            NodeReparent { nodes: vec![shelf], parent: drawer, index: Some(2) },
        ] {
            let json = serde_json::to_string(&params).expect("serialize");
            assert_eq!(serde_json::from_str::<NodeReparent>(&json).expect("deserialize"), params);
        }
        // A plain id list without the optional index parses as append.
        let parsed: NodeReparent =
            serde_json::from_value(serde_json::json!({"nodes": [2], "parent": 3})).expect("default index");
        assert_eq!(parsed.index, None);
    }
}
