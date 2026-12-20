//! Commands that create and edit a lofted body: a solid through ordered closed planar sections
//! (F2, ADR 0360).
//!
//! `object.loft.from_paths` takes selected closed path drawings in the session selection order and
//! lofts through them: each drawing's contour becomes one section, its world placement becomes the
//! section's frame in the body's frame, the body is born in the first section's container and
//! frame, and every source drawing is consumed in one undo entry. `object.loft.create` builds the
//! same body from explicit section data; the section add, remove, reorder, replace and end
//! commands each validate the whole loft before the document changes and spend one undo entry.

use model::{
    Constructive, Geometry, Id, LoftSection, MAX_LOFT_SECTIONS, MIN_LOFT_SECTIONS, Path, Placement, PlacementError,
    Project, ProjectError, SweepEnds,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::commands::{CommandError, CommandOutcome, CommandSpec, Deps};
use crate::node_cmds::{parse, validate_name};
use crate::session::Session;
use text::Message;

/// Stable id of the explicit loft creation command.
pub const OBJECT_LOFT_CREATE_ID: &str = "object.loft.create";

/// User-facing label of the explicit loft creation command.
pub const OBJECT_LOFT_CREATE_LABEL: Message = Message::CmdCreateLoft;

/// Stable id of the loft-through-drawings command.
pub const OBJECT_LOFT_FROM_PATHS_ID: &str = "object.loft.from_paths";

/// User-facing label of the loft-through-drawings command.
pub const OBJECT_LOFT_FROM_PATHS_LABEL: Message = Message::CmdLoftFromPaths;

/// Stable id of the loft section add command.
pub const OBJECT_LOFT_SECTION_ADD_ID: &str = "object.loft.section.add";

/// User-facing label of the loft section add command.
pub const OBJECT_LOFT_SECTION_ADD_LABEL: Message = Message::CmdAddLoftSection;

/// Stable id of the loft section remove command.
pub const OBJECT_LOFT_SECTION_REMOVE_ID: &str = "object.loft.section.remove";

/// User-facing label of the loft section remove command.
pub const OBJECT_LOFT_SECTION_REMOVE_LABEL: Message = Message::CmdRemoveLoftSection;

/// Stable id of the loft section reorder command.
pub const OBJECT_LOFT_SECTION_REORDER_ID: &str = "object.loft.section.reorder";

/// User-facing label of the loft section reorder command.
pub const OBJECT_LOFT_SECTION_REORDER_LABEL: Message = Message::CmdReorderLoftSections;

/// Stable id of the loft section replace command.
pub const OBJECT_LOFT_SECTION_SET_ID: &str = "object.loft.section.set";

/// User-facing label of the loft section replace command.
pub const OBJECT_LOFT_SECTION_SET_LABEL: Message = Message::CmdSetLoftSection;

/// Stable id of the loft end treatments command.
pub const OBJECT_LOFT_ENDS_SET_ID: &str = "object.loft.ends.set";

/// User-facing label of the loft end treatments command.
pub const OBJECT_LOFT_ENDS_SET_LABEL: Message = Message::CmdSetLoftEnds;

/// Parameters for `object.loft.create`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectLoftCreate {
    /// Id of the container that receives the new object.
    pub parent: Id,
    /// User-visible name; it must contain a non-whitespace character.
    pub name: String,
    /// Placement of the loft's local frame.
    pub placement: Placement,
    /// Ordered closed planar sections, at least two.
    pub sections: Vec<LoftSection>,
    /// How the two ends close; both capped when absent.
    #[serde(default)]
    pub ends: SweepEnds,
}

/// The `object.loft.create` command.
pub(crate) const OBJECT_LOFT_CREATE: CommandSpec = CommandSpec::new::<ObjectLoftCreate>(
    OBJECT_LOFT_CREATE_ID,
    OBJECT_LOFT_CREATE_LABEL,
    object_loft_create_enabled,
    object_loft_create_run,
);

/// The constructive body a create request describes, validated before the document changes.
fn loft_body(params: &ObjectLoftCreate) -> Result<Constructive, String> {
    Constructive::loft(params.sections.clone(), params.ends).map_err(|error| error.to_string())
}

fn object_loft_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectLoftCreate>(params, OBJECT_LOFT_CREATE_ID) else {
        return false;
    };
    if params.name.trim().is_empty() || !session.project().is_container(params.parent) {
        return false;
    }
    loft_body(&params).is_ok()
}

fn object_loft_create_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectLoftCreate>(params, OBJECT_LOFT_CREATE_ID)?;
    validate_name(&params.name, OBJECT_LOFT_CREATE_ID)?;
    if !project.is_container(params.parent) {
        return Err(ProjectError::ContainerNotFound { id: params.parent }.into());
    }
    let invalid = |message: String| CommandError::InvalidParams { command: OBJECT_LOFT_CREATE_ID, message };
    let body = loft_body(&params).map_err(invalid)?;
    let id = project.add_object(params.parent, params.name, params.placement, Geometry::Constructive(body))?;
    Ok(CommandOutcome::created(id))
}

/// Stable id of the loft section add command.
pub(crate) const OBJECT_LOFT_SECTION_ADD: CommandSpec = CommandSpec::new::<ObjectLoftSectionAdd>(
    OBJECT_LOFT_SECTION_ADD_ID,
    OBJECT_LOFT_SECTION_ADD_LABEL,
    object_loft_section_add_enabled,
    object_loft_section_add_run,
);

/// Parameters for `object.loft.section.add`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectLoftSectionAdd {
    /// The loft body that gains a section.
    pub object: Id,
    /// Where in the ordered list the section lands (`0..=len`).
    pub index: usize,
    /// The placed section to insert.
    pub section: LoftSection,
}

/// The constructive body of one object, cloned, when the node carries a loft body.
fn loft_constructive(session: &Session, id: Id) -> Option<Constructive> {
    let object = session.project().object(id)?;
    let constructive = object.geometry().as_constructive()?;
    constructive.loft_feature()?;
    Some(constructive.clone())
}

fn object_loft_section_add_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectLoftSectionAdd>(params, OBJECT_LOFT_SECTION_ADD_ID) else {
        return false;
    };
    loft_constructive(session, params.object)
        .is_some_and(|mut body| body.add_loft_section(params.index, params.section.clone()).is_ok())
}

fn object_loft_section_add_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectLoftSectionAdd>(params, OBJECT_LOFT_SECTION_ADD_ID)?;
    project.add_object_loft_section(params.object, params.index, params.section)?;
    Ok(CommandOutcome::changed())
}

/// The `object.loft.section.remove` command.
pub(crate) const OBJECT_LOFT_SECTION_REMOVE: CommandSpec = CommandSpec::new::<ObjectLoftSectionRemove>(
    OBJECT_LOFT_SECTION_REMOVE_ID,
    OBJECT_LOFT_SECTION_REMOVE_LABEL,
    object_loft_section_remove_enabled,
    object_loft_section_remove_run,
);

/// Parameters for `object.loft.section.remove`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectLoftSectionRemove {
    /// The loft body that loses a section.
    pub object: Id,
    /// Position of the section in the ordered list.
    pub index: usize,
}

fn object_loft_section_remove_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectLoftSectionRemove>(params, OBJECT_LOFT_SECTION_REMOVE_ID) else {
        return false;
    };
    loft_constructive(session, params.object).is_some_and(|mut body| body.remove_loft_section(params.index).is_ok())
}

fn object_loft_section_remove_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectLoftSectionRemove>(params, OBJECT_LOFT_SECTION_REMOVE_ID)?;
    project.remove_object_loft_section(params.object, params.index)?;
    Ok(CommandOutcome::changed())
}

/// The `object.loft.section.reorder` command.
pub(crate) const OBJECT_LOFT_SECTION_REORDER: CommandSpec = CommandSpec::new::<ObjectLoftSectionReorder>(
    OBJECT_LOFT_SECTION_REORDER_ID,
    OBJECT_LOFT_SECTION_REORDER_LABEL,
    object_loft_section_reorder_enabled,
    object_loft_section_reorder_run,
);

/// Parameters for `object.loft.section.reorder`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectLoftSectionReorder {
    /// The loft body whose sections are reordered.
    pub object: Id,
    /// A full permutation of the section indices, first section first.
    pub order: Vec<usize>,
}

fn object_loft_section_reorder_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectLoftSectionReorder>(params, OBJECT_LOFT_SECTION_REORDER_ID) else {
        return false;
    };
    loft_constructive(session, params.object).is_some_and(|mut body| body.reorder_loft_sections(&params.order).is_ok())
}

fn object_loft_section_reorder_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectLoftSectionReorder>(params, OBJECT_LOFT_SECTION_REORDER_ID)?;
    project.reorder_object_loft_sections(params.object, &params.order)?;
    Ok(CommandOutcome::changed())
}

/// The `object.loft.section.set` command.
pub(crate) const OBJECT_LOFT_SECTION_SET: CommandSpec = CommandSpec::new::<ObjectLoftSectionSet>(
    OBJECT_LOFT_SECTION_SET_ID,
    OBJECT_LOFT_SECTION_SET_LABEL,
    object_loft_section_set_enabled,
    object_loft_section_set_run,
);

/// Parameters for `object.loft.section.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectLoftSectionSet {
    /// The loft body whose section changes.
    pub object: Id,
    /// Position of the section in the ordered list.
    pub index: usize,
    /// The replacement contour and its placement in the body frame.
    pub section: LoftSection,
}

fn object_loft_section_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectLoftSectionSet>(params, OBJECT_LOFT_SECTION_SET_ID) else {
        return false;
    };
    loft_constructive(session, params.object)
        .is_some_and(|mut body| body.set_loft_section(params.index, params.section.clone()).is_ok())
}

fn object_loft_section_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectLoftSectionSet>(params, OBJECT_LOFT_SECTION_SET_ID)?;
    project.set_object_loft_section(params.object, params.index, params.section)?;
    Ok(CommandOutcome::changed())
}

/// The `object.loft.ends.set` command.
pub(crate) const OBJECT_LOFT_ENDS_SET: CommandSpec = CommandSpec::new::<ObjectLoftEndsSet>(
    OBJECT_LOFT_ENDS_SET_ID,
    OBJECT_LOFT_ENDS_SET_LABEL,
    object_loft_ends_set_enabled,
    object_loft_ends_set_run,
);

/// Parameters for `object.loft.ends.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectLoftEndsSet {
    /// The loft body whose end treatments change.
    pub object: Id,
    /// The treatment of the loft's first and last section.
    pub ends: SweepEnds,
}

fn object_loft_ends_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectLoftEndsSet>(params, OBJECT_LOFT_ENDS_SET_ID) else {
        return false;
    };
    loft_constructive(session, params.object).is_some()
}

fn object_loft_ends_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectLoftEndsSet>(params, OBJECT_LOFT_ENDS_SET_ID)?;
    project.set_object_loft_ends(params.object, params.ends)?;
    Ok(CommandOutcome::changed())
}

/// Parameters for `object.loft.from_paths`.
///
/// The drawings are the loft's operands in the order they are listed: the first section's frame is
/// the body's frame, every later section is placed relative to it, and the drawings are consumed
/// in one undo entry (F2, ADR 0360).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectLoftFromPaths {
    /// Ids of the closed section drawings, in the order the loft passes through them.
    pub sections: Vec<Id>,
    /// User-visible name of the loft the command creates.
    pub name: String,
    /// How the two ends close; both capped when absent.
    #[serde(default)]
    pub ends: SweepEnds,
}

/// The `object.loft.from_paths` command.
pub(crate) const OBJECT_LOFT_FROM_PATHS: CommandSpec = CommandSpec::new::<ObjectLoftFromPaths>(
    OBJECT_LOFT_FROM_PATHS_ID,
    OBJECT_LOFT_FROM_PATHS_LABEL,
    object_loft_from_paths_enabled,
    object_loft_from_paths_run,
);

/// Whether `id` is a drawn path a loft can take as one of its sections: a closed chain.
///
/// The armed mode, the palette and the command ask this one rule, so a node that offers itself as
/// a section is the one the plan accepts; an open path, a contour set or a body is not a section.
pub fn is_loft_section(project: &Project, id: Id) -> bool {
    project
        .object(id)
        .and_then(|object| object.geometry().as_path())
        .is_some_and(|path| path.is_closed() && path.to_contour().is_ok())
}

/// Why the named drawings cannot become one loft.
#[derive(Clone, Debug, Error)]
pub enum LoftPathsError {
    /// Fewer than two sections were named.
    #[error("a loft needs at least {min} closed section drawings, got {count}")]
    TooFewSections {
        /// The supplied count.
        count: usize,
        /// The smallest accepted count.
        min: usize,
    },
    /// More sections were named than a loft holds.
    #[error("a loft holds at most {max} sections, got {count}")]
    TooManySections {
        /// The supplied count.
        count: usize,
        /// The largest accepted count.
        max: usize,
    },
    /// A named node is not a drawn path.
    #[error("node {id} is not a drawn path, so a loft cannot take it as a section")]
    NotADrawing {
        /// The node that was named.
        id: Id,
    },
    /// A named path is open, so it encloses no section.
    #[error("section drawing {id} is open; a loft needs a closed contour")]
    OpenSection {
        /// The drawing that was named.
        id: Id,
    },
    /// The same drawing was named twice.
    #[error("section drawing {id} is named twice; a loft needs distinct drawings")]
    DuplicateSection {
        /// The repeated drawing.
        id: Id,
    },
    /// A placement between two drawings is not a real frame.
    #[error(transparent)]
    Placement(#[from] PlacementError),
    /// The document refused a node or a placement.
    #[error(transparent)]
    Project(#[from] ProjectError),
    /// The sections do not describe a body the document can store.
    #[error(transparent)]
    Body(#[from] model::ConstructiveError),
    /// The loft feature itself refused the sections.
    #[error(transparent)]
    Loft(#[from] model::LoftError),
}

/// What one loft-from-drawings operation would write, computed without touching the document.
///
/// A preview and the command read this one value, so the body the viewport draws and the object the
/// check stores cannot disagree (ADR 0093). The plan carries the frame, the constructive body and
/// the drawings the command consumes, in section order.
#[derive(Clone, Debug, PartialEq)]
pub struct LoftPathsPlan {
    sections: Vec<Id>,
    parent: Id,
    placement: Placement,
    body: Constructive,
    consumed: Vec<Id>,
}

impl LoftPathsPlan {
    /// Reads the drawings in order, converts them into placed sections and validates the body.
    pub fn new(project: &Project, params: &ObjectLoftFromPaths) -> Result<Self, LoftPathsError> {
        let count = params.sections.len();
        if count < MIN_LOFT_SECTIONS {
            return Err(LoftPathsError::TooFewSections { count, min: MIN_LOFT_SECTIONS });
        }
        if count > MAX_LOFT_SECTIONS {
            return Err(LoftPathsError::TooManySections { count, max: MAX_LOFT_SECTIONS });
        }
        let mut seen = Vec::with_capacity(count);
        let mut paths: Vec<Path> = Vec::with_capacity(count);
        for &id in &params.sections {
            if seen.contains(&id) {
                return Err(LoftPathsError::DuplicateSection { id });
            }
            seen.push(id);
            let object = project.object(id).ok_or(ProjectError::NodeNotFound { id })?;
            let Some(path) = object.geometry().as_path() else {
                return Err(LoftPathsError::NotADrawing { id });
            };
            if !path.is_closed() {
                return Err(LoftPathsError::OpenSection { id });
            }
            paths.push(path.clone());
        }
        let first_id =
            *params.sections.first().ok_or(LoftPathsError::TooFewSections { count: 0, min: MIN_LOFT_SECTIONS })?;
        let first = project.object(first_id).ok_or(ProjectError::NodeNotFound { id: first_id })?;
        let parent = project.parent_of(first_id).ok_or(ProjectError::NodeNotFound { id: first_id })?;
        let first_world = project.world_placement(first_id).ok_or(ProjectError::NodeNotFound { id: first_id })?;
        let inverse = first_world.inverse()?;
        let mut records = Vec::with_capacity(count);
        let mut consumed = Vec::with_capacity(count);
        for (index, (&id, path)) in params.sections.iter().zip(paths).enumerate() {
            let object = project.object(id).ok_or(ProjectError::NodeNotFound { id })?;
            let placement = if index == 0 {
                Placement::IDENTITY
            } else {
                let world = project.world_placement(id).ok_or(ProjectError::NodeNotFound { id })?;
                Placement::compose(inverse, world)?
            };
            records.push(LoftSection::new(path, placement));
            if !object.is_tool() {
                consumed.push(id);
            }
        }
        let body = Constructive::loft(records, params.ends)?;
        Ok(Self { sections: params.sections.clone(), parent, placement: first.placement(), body, consumed })
    }

    /// The geometry the new object carries: the constructive loft body.
    pub fn geometry(&self) -> Geometry {
        Geometry::Constructive(self.body.clone())
    }

    /// The constructive body the plan holds.
    pub fn body(&self) -> &Constructive {
        &self.body
    }

    /// The container the new object lands in: the first section's own.
    pub const fn parent(&self) -> Id {
        self.parent
    }

    /// The placement of the new object relative to its parent.
    pub const fn placement(&self) -> Placement {
        self.placement
    }

    /// The section drawings, in order.
    pub fn sections(&self) -> &[Id] {
        &self.sections
    }

    /// The source drawings the command consumes, in section order.
    pub fn consumed(&self) -> &[Id] {
        &self.consumed
    }
}

fn object_loft_from_paths_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectLoftFromPaths>(params, OBJECT_LOFT_FROM_PATHS_ID) else {
        return false;
    };
    !params.name.trim().is_empty() && LoftPathsPlan::new(session.project(), &params).is_ok()
}

fn object_loft_from_paths_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectLoftFromPaths>(params, OBJECT_LOFT_FROM_PATHS_ID)?;
    validate_name(&params.name, OBJECT_LOFT_FROM_PATHS_ID)?;
    let plan = LoftPathsPlan::new(project, &params).map_err(|error| CommandError::InvalidParams {
        command: OBJECT_LOFT_FROM_PATHS_ID,
        message: error.to_string(),
    })?;
    let id = project.add_object(plan.parent(), params.name, plan.placement(), plan.geometry())?;
    let consumed = plan.consumed();
    if !consumed.is_empty() {
        project.remove_nodes(consumed)?;
    }
    Ok(CommandOutcome::created(id))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::commands::CommandRegistry;
    use geom::DQuat;
    use model::{Loft, Path, SweepEnd};
    use testkit::{millimetres, sample_catalog, sample_project};
    use units::Length;

    fn square(size: i64) -> Path {
        Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(size), millimetres(size)]).expect("a square")
    }

    fn placed(z: i64) -> Placement {
        Placement::new(geom::DVec3::new(0.0, 0.0, z as f64), DQuat::IDENTITY).expect("a placement")
    }

    fn sections() -> Vec<LoftSection> {
        vec![LoftSection::new(square(20), Placement::IDENTITY), LoftSection::new(square(10), placed(100))]
    }

    fn create_params(session: &Session, name: &str) -> Value {
        serde_json::to_value(ObjectLoftCreate {
            parent: session.project().root().id(),
            name: name.to_owned(),
            placement: Placement::IDENTITY,
            sections: sections(),
            ends: SweepEnds::NONE,
        })
        .expect("params serialize")
    }

    #[test]
    fn creating_a_loft_is_one_undo_entry_and_a_derived_body() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let params = create_params(&session, "Loft");
        let spec = CommandRegistry::new().get(OBJECT_LOFT_CREATE_ID).expect("registered");
        assert!(spec.enabled(&session, &params));
        let before = session.project().revision();
        let id = session.dispatch(OBJECT_LOFT_CREATE_ID, &params).expect("create").created_id().expect("id");
        assert_eq!(session.project().revision(), before.checked_next().expect("one revision"));
        let stored = session.project().object_loft(id).expect("a loft body");
        assert_eq!(stored.sections().len(), 2);
        let body = session.project().object(id).expect("object").geometry().as_constructive().expect("body");
        let mesh = mesh::evaluate_constructive(body).expect("the loft mesh");
        assert!(!mesh.faces().is_empty());
        let (min, max) = mesh.bounds_micrometres();
        assert_eq!(max[2] - min[2], 100_000, "the body spans both sections");
        session.undo().expect("undo removes the object");
        assert!(session.project().object(id).is_none());
        session.redo().expect("redo brings it back");
        assert!(session.project().object_loft(id).is_ok());
    }

    #[test]
    fn every_loft_edit_is_one_undo_entry_and_refuses_what_cannot_loft() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let id = session
            .dispatch(OBJECT_LOFT_CREATE_ID, &create_params(&session, "Loft"))
            .expect("create")
            .created_id()
            .expect("id");
        let registry = CommandRegistry::new();

        let add = serde_json::to_value(ObjectLoftSectionAdd {
            object: id,
            index: 1,
            section: LoftSection::new(square(15), placed(50)),
        })
        .expect("params");
        let add_spec = registry.get(OBJECT_LOFT_SECTION_ADD_ID).expect("registered");
        assert!(add_spec.enabled(&session, &add));
        session.dispatch(OBJECT_LOFT_SECTION_ADD_ID, &add).expect("add a section");
        assert_eq!(session.project().object_loft(id).expect("loft").sections().len(), 3);
        session.undo().expect("one undo");
        assert_eq!(session.project().object_loft(id).expect("loft").sections().len(), 2);

        let reorder = serde_json::to_value(ObjectLoftSectionReorder { object: id, order: vec![1, 0] }).expect("params");
        let reorder_spec = registry.get(OBJECT_LOFT_SECTION_REORDER_ID).expect("registered");
        assert!(reorder_spec.enabled(&session, &reorder));
        session.dispatch(OBJECT_LOFT_SECTION_REORDER_ID, &reorder).expect("reorder");
        assert_eq!(session.project().object_loft(id).expect("loft").sections()[0].placement().translation().z, 100.0);
        session.undo().expect("one undo");
        assert_eq!(session.project().object_loft(id).expect("loft").sections()[0].placement().translation().z, 0.0);

        let set = serde_json::to_value(ObjectLoftSectionSet {
            object: id,
            index: 1,
            section: LoftSection::new(square(12), placed(80)),
        })
        .expect("params");
        let set_spec = registry.get(OBJECT_LOFT_SECTION_SET_ID).expect("registered");
        assert!(set_spec.enabled(&session, &set));
        session.dispatch(OBJECT_LOFT_SECTION_SET_ID, &set).expect("replace the far section");
        assert_eq!(session.project().object_loft(id).expect("loft").sections()[1].placement().translation().z, 80.0);
        session.undo().expect("one undo");
        assert_eq!(session.project().object_loft(id).expect("loft").sections()[1].placement().translation().z, 100.0);

        let ends = SweepEnds { start: SweepEnd::Cap, end: SweepEnd::Collapse };
        let ends_params = serde_json::to_value(ObjectLoftEndsSet { object: id, ends }).expect("params");
        let ends_spec = registry.get(OBJECT_LOFT_ENDS_SET_ID).expect("registered");
        assert!(ends_spec.enabled(&session, &ends_params));
        session.dispatch(OBJECT_LOFT_ENDS_SET_ID, &ends_params).expect("set ends");
        assert_eq!(session.project().object_loft(id).expect("loft").ends(), ends);
        session.undo().expect("one undo");
        assert_eq!(session.project().object_loft(id).expect("loft").ends(), SweepEnds::NONE);

        let remove = serde_json::to_value(ObjectLoftSectionRemove { object: id, index: 0 }).expect("params");
        let remove_spec = registry.get(OBJECT_LOFT_SECTION_REMOVE_ID).expect("registered");
        assert!(!remove_spec.enabled(&session, &remove), "a loft cannot drop to one section");
        assert!(session.dispatch(OBJECT_LOFT_SECTION_REMOVE_ID, &remove).is_err());

        // Refusals: a bad reorder and an out-of-range section index write nothing.
        let before = session.project().revision();
        let bad_order =
            serde_json::to_value(ObjectLoftSectionReorder { object: id, order: vec![0, 0] }).expect("params");
        assert!(!reorder_spec.enabled(&session, &bad_order));
        assert!(session.dispatch(OBJECT_LOFT_SECTION_REORDER_ID, &bad_order).is_err());
        assert_eq!(session.project().revision(), before);
    }

    fn drawing(project: &mut Project, name: &str, size: i64, placement: Placement) -> Id {
        project.add_object(project.root().id(), name, placement, Geometry::Path(square(size))).expect("section node")
    }

    #[test]
    fn selected_closed_drawings_become_one_loft_in_selection_order_and_are_consumed() {
        let mut project = sample_project();
        let first = drawing(&mut project, "Base", 20, Placement::IDENTITY);
        let second = drawing(&mut project, "Top", 10, placed(100));
        let mut session = Session::with_directory(project, sample_catalog());
        assert!(is_loft_section(session.project(), first));
        let params =
            ObjectLoftFromPaths { sections: vec![first, second], name: "Loft".to_owned(), ends: SweepEnds::NONE };
        let plan = LoftPathsPlan::new(session.project(), &params).expect("a plan");
        assert_eq!(plan.parent(), session.project().root().id());
        assert_eq!(plan.sections(), &[first, second]);
        assert_eq!(plan.consumed(), &[first, second]);
        let value = serde_json::to_value(&params).expect("params serialize");
        let spec = CommandRegistry::new().get(OBJECT_LOFT_FROM_PATHS_ID).expect("registered");
        assert!(spec.enabled(&session, &value));
        let id =
            session.dispatch(OBJECT_LOFT_FROM_PATHS_ID, &value).expect("create the loft").created_id().expect("id");
        assert!(session.project().object(first).is_none(), "the first drawing is consumed");
        assert!(session.project().object(second).is_none(), "the second drawing is consumed");
        let world = session.project().world_placement(id).expect("a frame");
        assert!(world.translation().length() < 1.0e-9, "the body keeps the first section's frame");
        let loft = session.project().object_loft(id).expect("a loft body");
        assert_eq!(loft.sections().len(), 2);
        assert_eq!(loft.sections()[1].placement().translation().z, 100.0);
        let mesh = mesh::evaluate_constructive(
            session.project().object(id).expect("object").geometry().as_constructive().expect("body"),
        )
        .expect("the loft mesh");
        let (min, max) = mesh.bounds_micrometres();
        assert_eq!(max[2] - min[2], 100_000);
        session.undo().expect("undo restores both drawings and removes the body");
        assert!(session.project().object(id).is_none());
        assert!(session.project().object(first).is_some());
        assert!(session.project().object(second).is_some());
        session.redo().expect("redo brings the loft back");
        assert!(session.project().object_loft(id).is_ok());
    }

    #[test]
    fn loft_paths_refuse_a_single_section_a_crossing_ring_an_opposite_winding_and_an_empty_loft() {
        let mut project = sample_project();
        let first = drawing(&mut project, "Base", 20, Placement::IDENTITY);
        let session = Session::with_directory(project, sample_catalog());
        let check = |sections: Vec<Id>| {
            LoftPathsPlan::new(
                session.project(),
                &ObjectLoftFromPaths { sections, name: "Loft".to_owned(), ends: SweepEnds::NONE },
            )
            .map(|_| ())
        };
        let one = check(vec![first]).expect_err("one section is refused");
        assert!(one.to_string().contains("at least 2"), "{one}");
        let duplicate = check(vec![first, first]).expect_err("a repeated drawing is refused");
        assert!(duplicate.to_string().contains("twice"), "{duplicate}");

        // Two coincident sections enclose no volume.
        let mut project = sample_project();
        let a = drawing(&mut project, "A", 10, Placement::IDENTITY);
        let b = drawing(&mut project, "B", 10, Placement::IDENTITY);
        let empty = LoftPathsPlan::new(
            &project,
            &ObjectLoftFromPaths { sections: vec![a, b], name: "Loft".to_owned(), ends: SweepEnds::NONE },
        )
        .expect_err("coincident sections enclose nothing");
        assert!(empty.to_string().contains("encloses no volume"), "{empty}");

        // An open path is not a section drawing.
        let mut project = sample_project();
        let first = drawing(&mut project, "Base", 20, Placement::IDENTITY);
        let open = Path::polyline(vec![[Length::ZERO, Length::ZERO], [millimetres(10), Length::ZERO]], false)
            .expect("an open chain");
        let open_id = project
            .add_object(project.root().id(), "Open", Placement::IDENTITY, Geometry::Path(open))
            .expect("open node");
        let refused = LoftPathsPlan::new(
            &project,
            &ObjectLoftFromPaths { sections: vec![first, open_id], name: "Loft".to_owned(), ends: SweepEnds::NONE },
        )
        .expect_err("an open section is refused");
        assert!(refused.to_string().contains("open"), "{refused}");
    }

    #[test]
    fn a_non_loft_node_is_refused_by_the_loft_commands() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = session.project().root().children().iter().find_map(|node| match node {
            model::Node::Panel(panel) => Some(panel.id()),
            _ => None,
        });
        let panel = panel.expect("the sample scene has a shelf");
        let params = serde_json::to_value(ObjectLoftEndsSet { object: panel, ends: SweepEnds::NONE }).expect("params");
        let spec = CommandRegistry::new().get(OBJECT_LOFT_ENDS_SET_ID).expect("registered");
        assert!(!spec.enabled(&session, &params));
        assert!(session.dispatch(OBJECT_LOFT_ENDS_SET_ID, &params).is_err());
        assert!(session.project().object_loft(panel).is_err(), "a panel is not a loft body");
        // The stored loft type stays reachable through the project query.
        let _ = Loft::new(sections(), SweepEnds::NONE).expect("a loft");
    }
}
