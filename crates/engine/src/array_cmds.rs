//! Commands that create, edit and convert a parametric array (N48, N49).
//!
//! The commands wrap the model's array operations in the registry contract: a typed parameter
//! struct derived into the schema, a pure enabled check, one revision and one undo entry. The
//! session runs the linked-member synchronisation after each command, so a source edit and the
//! members that follow it land in the same history step.

use model::{ArrayMode, ArrayRecord, Id, Project};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use units::Length;

use crate::commands::{CommandError, CommandOutcome, CommandSpec, Deps};
use crate::node_cmds::parse;
use crate::session::Session;
use text::Message;

/// Stable id of the array creation command.
pub const NODE_ARRAY_CREATE_ID: &str = "node.array.create";

/// User-facing label of the array creation command.
pub const NODE_ARRAY_CREATE_LABEL: Message = Message::CmdCreateArray;

/// Parameters for `node.array.create`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeArrayCreate {
    /// The source node the array repeats.
    pub node: Id,
    /// Member counts on the controller's x, y and z axes, each at least one.
    pub counts: [u32; 3],
    /// Spacing along the controller's x, y and z axes, in micrometres.
    pub spacing: [Length; 3],
    /// Copies keep their own content; linked members follow the source.
    pub mode: ArrayMode,
}

/// The `node.array.create` command.
pub(crate) const NODE_ARRAY_CREATE: CommandSpec = CommandSpec::new::<NodeArrayCreate>(
    NODE_ARRAY_CREATE_ID,
    NODE_ARRAY_CREATE_LABEL,
    node_array_create_enabled,
    node_array_create_run,
);

fn node_array_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeArrayCreate>(params, NODE_ARRAY_CREATE_ID) else {
        return false;
    };
    ArrayRecord::validate_settings(params.counts, params.spacing).is_ok()
        && session.project().can_create_array(params.node)
}

fn node_array_create_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeArrayCreate>(params, NODE_ARRAY_CREATE_ID)?;
    let id = project.create_array(params.node, params.counts, params.spacing, params.mode)?;
    Ok(CommandOutcome::created(id))
}

/// Stable id of the array edit command.
pub const NODE_ARRAY_SET_ID: &str = "node.array.set";

/// User-facing label of the array edit command.
pub const NODE_ARRAY_SET_LABEL: Message = Message::CmdSetArray;

/// Parameters for `node.array.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeArraySet {
    /// The array controller whose grid is edited.
    pub node: Id,
    /// Member counts on the controller's x, y and z axes, each at least one.
    pub counts: [u32; 3],
    /// Spacing along the controller's x, y and z axes, in micrometres.
    pub spacing: [Length; 3],
    /// Copies keep their own content; linked members follow the source.
    pub mode: ArrayMode,
}

/// The `node.array.set` command.
pub(crate) const NODE_ARRAY_SET: CommandSpec = CommandSpec::new::<NodeArraySet>(
    NODE_ARRAY_SET_ID,
    NODE_ARRAY_SET_LABEL,
    node_array_set_enabled,
    node_array_set_run,
);

fn node_array_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeArraySet>(params, NODE_ARRAY_SET_ID) else {
        return false;
    };
    ArrayRecord::validate_settings(params.counts, params.spacing).is_ok()
        && session.project().array_record(params.node).is_some()
}

fn node_array_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeArraySet>(params, NODE_ARRAY_SET_ID)?;
    project.set_array(params.node, params.counts, params.spacing, params.mode)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the array convert-to-objects command.
pub const NODE_ARRAY_CONVERT_TO_OBJECTS_ID: &str = "node.array.convert_to_objects";

/// User-facing label of the array convert-to-objects command.
pub const NODE_ARRAY_CONVERT_TO_OBJECTS_LABEL: Message = Message::CmdConvertArrayToObjects;

/// Parameters for `node.array.convert_to_objects`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeArrayConvertToObjects {
    /// The array object to dissolve into ordinary member nodes.
    pub node: Id,
}

/// The `node.array.convert_to_objects` command.
pub(crate) const NODE_ARRAY_CONVERT_TO_OBJECTS: CommandSpec = CommandSpec::new::<NodeArrayConvertToObjects>(
    NODE_ARRAY_CONVERT_TO_OBJECTS_ID,
    NODE_ARRAY_CONVERT_TO_OBJECTS_LABEL,
    node_array_convert_enabled,
    node_array_convert_run,
);

fn node_array_convert_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<NodeArrayConvertToObjects>(params, NODE_ARRAY_CONVERT_TO_OBJECTS_ID) else {
        return false;
    };
    session.project().is_array(params.node)
}

fn node_array_convert_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<NodeArrayConvertToObjects>(params, NODE_ARRAY_CONVERT_TO_OBJECTS_ID)?;
    project.convert_array_to_objects(params.node)?;
    Ok(CommandOutcome::changed())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use serde_json::json;
    use testkit::{millimetres, sample_catalog, sample_project};

    use super::*;

    fn session() -> (Session, Id) {
        let project = sample_project();
        let shelf = Id::new(2).expect("shelf");
        (Session::with_directory(project, sample_catalog()), shelf)
    }

    fn create(session: &mut Session, source: Id, counts: [u32; 3], mode: ArrayMode) -> Id {
        let spacing = [millimetres(800), millimetres(600), Length::ZERO];
        let params = serde_json::to_value(NodeArrayCreate { node: source, counts, spacing, mode }).expect("params");
        session.dispatch(NODE_ARRAY_CREATE_ID, &params).expect("create array").created_id().expect("controller")
    }

    #[test]
    fn a_2x3_array_lands_in_one_undo_entry_and_edits_its_grid_in_one_more() {
        let (mut session, shelf) = session();
        let controller = create(&mut session, shelf, [2, 3, 1], ArrayMode::Copies);
        assert_eq!(session.project().container(controller).expect("controller").children().len(), 6);
        assert_eq!(session.project().revision().get(), 1);
        assert!(session.can_undo());

        let params = serde_json::to_value(NodeArraySet {
            node: controller,
            counts: [3, 1, 1],
            spacing: [millimetres(700), millimetres(600), Length::ZERO],
            mode: ArrayMode::Copies,
        })
        .expect("params");
        session.dispatch(NODE_ARRAY_SET_ID, &params).expect("edit array");
        assert_eq!(session.project().container(controller).expect("controller").children().len(), 3);
        assert_eq!(session.project().revision().get(), 2, "one revision for the edit");
        session.undo().expect("undo the edit");
        assert_eq!(
            session.project().container(controller).expect("controller").children().len(),
            6,
            "one undo restores the whole grid"
        );
        session.undo().expect("undo the creation");
        assert!(session.project().array_record(controller).is_none());
        assert!(!session.can_undo(), "the creation was one entry, the edit one more");
    }

    #[test]
    fn linked_members_follow_a_source_resize_while_copies_stand_still() {
        let mut project = sample_project();
        let shelf = Id::new(2).expect("shelf");
        let root = project.root().id();
        let second = project
            .add_panel(
                root,
                "Second",
                testkit::sample_panel_nominal_size(),
                None,
                testkit::sample_panel_thickness(),
                model::Placement::new(geom::DVec3::new(2_500.0, 0.0, 0.0), geom::DQuat::IDENTITY).expect("place"),
            )
            .expect("second panel");
        let mut session = Session::with_directory(project, sample_catalog());
        let linked = create(&mut session, shelf, [2, 1, 1], ArrayMode::Linked);
        let linked_member = session.project().container(linked).expect("linked").children()[1].id();
        let copies = create(&mut session, second, [2, 1, 1], ArrayMode::Copies);
        let copies_member = session.project().container(copies).expect("copies").children()[1].id();

        let resized = model::PanelNominalSize::new(millimetres(600), millimetres(450)).expect("size");
        let params = serde_json::to_value(engine_panel_resize(shelf, resized)).expect("params");
        session.dispatch(crate::panel_cmds::RESIZE_ID, &params).expect("resize linked source");
        assert_eq!(
            session.project().panel(linked_member).expect("linked member").nominal_size(),
            resized,
            "linked member follows a source edit inside the same command"
        );
        let params = serde_json::to_value(engine_panel_resize(second, resized)).expect("params");
        session.dispatch(crate::panel_cmds::RESIZE_ID, &params).expect("resize copies source");
        assert_eq!(
            session.project().panel(copies_member).expect("copies member").nominal_size(),
            testkit::sample_panel_nominal_size(),
            "copies member does not follow the source edit"
        );
    }

    fn engine_panel_resize(panel: Id, nominal_size: model::PanelNominalSize) -> crate::PanelResize {
        crate::PanelResize { panel, nominal_size }
    }

    #[test]
    fn zero_negative_and_hostile_counts_are_refused_without_history_or_ids() {
        let (mut session, shelf) = session();
        let before = session.project().clone();
        for (counts, spacing) in [
            ([0, 1, 1], [Length::ZERO; 3]),
            ([100, 100, 1], [Length::ZERO; 3]),
            (
                [1, 1, 1],
                [
                    Length::from_micrometres(model::MAX_ARRAY_SPACING.micrometres().saturating_add(1)),
                    Length::ZERO,
                    Length::ZERO,
                ],
            ),
        ] {
            let params =
                serde_json::to_value(NodeArrayCreate { node: shelf, counts, spacing, mode: ArrayMode::Copies })
                    .expect("params");
            assert!(session.dispatch(NODE_ARRAY_CREATE_ID, &params).is_err(), "{counts:?} is refused");
            assert_eq!(session.project().revision(), before.revision());
            assert_eq!(session.project().next_id(), before.next_id());
            assert!(!session.can_undo());
        }
        let negative = json!({
            "node": shelf,
            "counts": [-1, 1, 1],
            "spacing": [0, 0, 0],
            "mode": "copies"
        });
        assert!(session.dispatch(NODE_ARRAY_CREATE_ID, &negative).is_err(), "a negative count is refused");
        assert!(!session.can_undo());
    }

    #[test]
    fn create_set_and_bake_are_typed_commands_with_round_tripping_params() {
        let (mut session, shelf) = session();
        let create = NodeArrayCreate {
            node: shelf,
            counts: [2, 2, 1],
            spacing: [millimetres(800), millimetres(600), Length::ZERO],
            mode: ArrayMode::Linked,
        };
        let value = serde_json::to_value(&create).expect("params");
        let back: NodeArrayCreate = serde_json::from_value(value).expect("round trip");
        assert_eq!(back, create);
        let controller = session
            .dispatch(NODE_ARRAY_CREATE_ID, &serde_json::to_value(&create).expect("params"))
            .expect("create")
            .created_id()
            .expect("controller");
        let convert = NodeArrayConvertToObjects { node: controller };
        let value = serde_json::to_value(&convert).expect("params");
        let back: NodeArrayConvertToObjects = serde_json::from_value(value).expect("round trip");
        assert_eq!(back, convert);
        session
            .dispatch(NODE_ARRAY_CONVERT_TO_OBJECTS_ID, &serde_json::to_value(&convert).expect("params"))
            .expect("convert");
        assert!(session.project().array_record(controller).is_none());
        assert!(session.project().container(controller).is_none(), "the array object is dissolved");
        session.undo().expect("one undo restores the array");
        assert!(session.project().array_record(controller).is_some());
        let registry = crate::CommandRegistry::new();
        let spec = registry.get(NODE_ARRAY_SET_ID).expect("set is registered");
        assert!(
            spec.enabled(
                &session,
                &serde_json::to_value(NodeArraySet {
                    node: controller,
                    counts: [1, 1, 1],
                    spacing: [Length::ZERO; 3],
                    mode: ArrayMode::Copies,
                })
                .expect("params")
            )
        );
        let missing = registry.get("node.array.missing");
        assert!(missing.is_none());
    }
}
