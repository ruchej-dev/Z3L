//! Commands that author and edit the document's fastener joints.
//!
//! A joint is not a node, so no surface selects it and nothing draws it in the tree: the commands here
//! are the record's only doors, and a panel's card reads the joints that name the panel to offer the
//! way to one. Every command is one act and one undo entry (`docs/domain/fasteners.md` §5, K13).
//!
//! Nothing here derives a line, a bore or a count. Those need the catalogue's rule and the part
//! model's own line, which live in [`crate::parts`] and [`crate::inspect`], so the command layer only
//! writes what a person authored.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use text::Message;

use crate::commands::{CommandError, CommandOutcome, CommandSpec, Deps};
use crate::node_cmds::parse;
use crate::session::Session;
use model::{
    ConnectionDraft, FastenSpan, Id, ItemId, Joint, MachiningId, Plug, Project, ProjectError, RuleName, check_joints,
};

/// Stable id of the command that authors a joint.
pub const CONNECTION_CREATE_ID: &str = "connection.create";

/// User-facing label of the command that authors a joint.
pub const CONNECTION_CREATE_LABEL: Message = Message::CmdCreateConnection;

/// Parameters for `connection.create`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectionCreate {
    /// The catalogue record the joint is bought as.
    pub fastener: ItemId,
    /// The panels it joins and the surface each contributes.
    pub joints: Vec<Joint>,
    /// The stretch of each host's end the run crosses.
    pub span: FastenSpan,
    /// The rule this joint is laid by; `None` is the record's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<RuleName>,
    /// What covers the fasteners on an exposed face.
    pub plug: Plug,
    /// Whether the run is measured over the stretch where the panels touch.
    #[serde(default)]
    pub patch: bool,
}

/// The `connection.create` command.
pub(crate) const CONNECTION_CREATE: CommandSpec =
    CommandSpec::new::<ConnectionCreate>(CONNECTION_CREATE_ID, CONNECTION_CREATE_LABEL, create_enabled, create_run);

fn create_enabled(_session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ConnectionCreate>(params, CONNECTION_CREATE_ID) else {
        return false;
    };
    ConnectionDraft {
        fastener: params.fastener,
        joints: params.joints.clone(),
        span: params.span,
        rule: params.rule.clone(),
        plug: params.plug,
        patch: params.patch,
    }
    .check()
    .is_ok()
}

fn create_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ConnectionCreate>(params, CONNECTION_CREATE_ID)?;
    let draft = ConnectionDraft {
        fastener: params.fastener,
        joints: params.joints,
        span: params.span,
        rule: params.rule,
        plug: params.plug,
        patch: params.patch,
    };
    draft.check().map_err(ProjectError::from)?;
    let id = project.add_connection(draft)?;
    Ok(CommandOutcome::created(id))
}

/// Stable id of the command that turns an authored fastener line into a joint.
pub const CONNECTION_JOIN_ID: &str = "connection.join";

/// User-facing label of the command that turns a fastener line into a joint.
pub const CONNECTION_JOIN_LABEL: Message = Message::CmdJoinConnection;

/// Parameters for `connection.join`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectionJoin {
    /// The panel whose end carries the line.
    pub panel: Id,
    /// The authored line that becomes a joint.
    pub machining: MachiningId,
    /// The panel it stands against, whose face the joint names.
    pub second: Id,
}

/// The `connection.join` command.
pub(crate) const CONNECTION_JOIN: CommandSpec =
    CommandSpec::new::<ConnectionJoin>(CONNECTION_JOIN_ID, CONNECTION_JOIN_LABEL, join_enabled, join_run);

fn join_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ConnectionJoin>(params, CONNECTION_JOIN_ID) else {
        return false;
    };
    if params.panel == params.second || session.project().panel(params.second).is_none() {
        return false;
    }
    session
        .project()
        .panel(params.panel)
        .and_then(|panel| panel.machining_by_id(params.machining))
        .is_some_and(|record| record.fastening().is_some() && record.anchor().as_edge().is_some())
}

fn join_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ConnectionJoin>(params, CONNECTION_JOIN_ID)?;
    let joint = project.join_fastening(params.panel, params.machining, params.second)?;
    Ok(CommandOutcome::created(joint))
}

/// Stable id of the command that changes the record a joint is bought as.
pub const CONNECTION_FASTENER_SET_ID: &str = "connection.fastener.set";

/// User-facing label of the command that changes a joint's record.
pub const CONNECTION_FASTENER_SET_LABEL: Message = Message::CmdSetConnectionFastener;

/// Parameters for `connection.fastener.set`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectionFastenerSet {
    /// The joint that changes.
    pub connection: Id,
    /// The record it is bought as from now on.
    pub fastener: ItemId,
}

/// The `connection.fastener.set` command.
pub(crate) const CONNECTION_FASTENER_SET: CommandSpec = CommandSpec::new::<ConnectionFastenerSet>(
    CONNECTION_FASTENER_SET_ID,
    CONNECTION_FASTENER_SET_LABEL,
    fastener_set_enabled,
    fastener_set_run,
);

fn fastener_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ConnectionFastenerSet>(params, CONNECTION_FASTENER_SET_ID) else {
        return false;
    };
    session.project().connection(params.connection).is_some()
}

fn fastener_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ConnectionFastenerSet>(params, CONNECTION_FASTENER_SET_ID)?;
    project.set_connection_fastener(params.connection, params.fastener)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the command that changes the panels a joint joins.
pub const CONNECTION_JOINTS_SET_ID: &str = "connection.joints.set";

/// User-facing label of the command that changes a joint's panels.
pub const CONNECTION_JOINTS_SET_LABEL: Message = Message::CmdSetConnectionJoints;

/// Parameters for `connection.joints.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectionJointsSet {
    /// The joint that changes.
    pub connection: Id,
    /// The panels it joins from now on.
    pub joints: Vec<Joint>,
}

/// The `connection.joints.set` command.
pub(crate) const CONNECTION_JOINTS_SET: CommandSpec = CommandSpec::new::<ConnectionJointsSet>(
    CONNECTION_JOINTS_SET_ID,
    CONNECTION_JOINTS_SET_LABEL,
    joints_set_enabled,
    joints_set_run,
);

fn joints_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ConnectionJointsSet>(params, CONNECTION_JOINTS_SET_ID) else {
        return false;
    };
    session.project().connection(params.connection).is_some() && check_joints(&params.joints).is_ok()
}

fn joints_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ConnectionJointsSet>(params, CONNECTION_JOINTS_SET_ID)?;
    check_joints(&params.joints).map_err(ProjectError::from)?;
    project.set_connection_joints(params.connection, params.joints)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the command that changes the stretch of a joint's ends.
pub const CONNECTION_SPAN_SET_ID: &str = "connection.span.set";

/// User-facing label of the command that changes a joint's run.
pub const CONNECTION_SPAN_SET_LABEL: Message = Message::CmdSetConnectionSpan;

/// Parameters for `connection.span.set`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectionSpanSet {
    /// The joint that changes.
    pub connection: Id,
    /// The stretch of each host's end the run crosses from now on.
    pub span: FastenSpan,
}

/// The `connection.span.set` command.
pub(crate) const CONNECTION_SPAN_SET: CommandSpec = CommandSpec::new::<ConnectionSpanSet>(
    CONNECTION_SPAN_SET_ID,
    CONNECTION_SPAN_SET_LABEL,
    span_set_enabled,
    span_set_run,
);

fn span_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ConnectionSpanSet>(params, CONNECTION_SPAN_SET_ID) else {
        return false;
    };
    session.project().connection(params.connection).is_some()
}

fn span_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ConnectionSpanSet>(params, CONNECTION_SPAN_SET_ID)?;
    project.set_connection_span(params.connection, params.span)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the command that changes the rule a joint is laid by.
pub const CONNECTION_RULE_SET_ID: &str = "connection.rule.set";

/// User-facing label of the command that changes a joint's rule.
pub const CONNECTION_RULE_SET_LABEL: Message = Message::CmdSetConnectionRule;

/// Parameters for `connection.rule.set`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectionRuleSet {
    /// The joint that changes.
    pub connection: Id,
    /// The rule it is laid by; `None` puts it back on the record's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<RuleName>,
}

/// The `connection.rule.set` command.
pub(crate) const CONNECTION_RULE_SET: CommandSpec = CommandSpec::new::<ConnectionRuleSet>(
    CONNECTION_RULE_SET_ID,
    CONNECTION_RULE_SET_LABEL,
    rule_set_enabled,
    rule_set_run,
);

fn rule_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ConnectionRuleSet>(params, CONNECTION_RULE_SET_ID) else {
        return false;
    };
    session.project().connection(params.connection).is_some()
}

fn rule_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ConnectionRuleSet>(params, CONNECTION_RULE_SET_ID)?;
    project.set_connection_rule(params.connection, params.rule.clone())?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the command that changes what covers a joint's fasteners.
pub const CONNECTION_PLUG_SET_ID: &str = "connection.plug.set";

/// User-facing label of the command that changes a joint's plug.
pub const CONNECTION_PLUG_SET_LABEL: Message = Message::CmdSetConnectionPlug;

/// Parameters for `connection.plug.set`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectionPlugSet {
    /// The joint that changes.
    pub connection: Id,
    /// What covers the fasteners from now on.
    pub plug: Plug,
}

/// The `connection.plug.set` command.
pub(crate) const CONNECTION_PLUG_SET: CommandSpec = CommandSpec::new::<ConnectionPlugSet>(
    CONNECTION_PLUG_SET_ID,
    CONNECTION_PLUG_SET_LABEL,
    plug_set_enabled,
    plug_set_run,
);

fn plug_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ConnectionPlugSet>(params, CONNECTION_PLUG_SET_ID) else {
        return false;
    };
    session.project().connection(params.connection).is_some()
}

fn plug_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ConnectionPlugSet>(params, CONNECTION_PLUG_SET_ID)?;
    project.set_connection_plug(params.connection, params.plug)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the command that changes whether a joint measures the contact patch.
pub const CONNECTION_PATCH_SET_ID: &str = "connection.patch.set";

/// User-facing label of the command that changes a joint's contact patch.
pub const CONNECTION_PATCH_SET_LABEL: Message = Message::CmdSetConnectionPatch;

/// Parameters for `connection.patch.set`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectionPatchSet {
    /// The joint that changes.
    pub connection: Id,
    /// Whether the run is measured over the stretch where the panels touch.
    pub patch: bool,
}

/// The `connection.patch.set` command.
pub(crate) const CONNECTION_PATCH_SET: CommandSpec = CommandSpec::new::<ConnectionPatchSet>(
    CONNECTION_PATCH_SET_ID,
    CONNECTION_PATCH_SET_LABEL,
    patch_set_enabled,
    patch_set_run,
);

fn patch_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ConnectionPatchSet>(params, CONNECTION_PATCH_SET_ID) else {
        return false;
    };
    session.project().connection(params.connection).is_some()
}

fn patch_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ConnectionPatchSet>(params, CONNECTION_PATCH_SET_ID)?;
    project.set_connection_patch(params.connection, params.patch)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the command that removes a joint.
pub const CONNECTION_REMOVE_ID: &str = "connection.remove";

/// User-facing label of the command that removes a joint.
pub const CONNECTION_REMOVE_LABEL: Message = Message::CmdRemoveConnection;

/// Parameters for `connection.remove`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectionRemove {
    /// The joint to remove.
    pub connection: Id,
}

/// The `connection.remove` command.
pub(crate) const CONNECTION_REMOVE: CommandSpec =
    CommandSpec::new::<ConnectionRemove>(CONNECTION_REMOVE_ID, CONNECTION_REMOVE_LABEL, remove_enabled, remove_run);

fn remove_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ConnectionRemove>(params, CONNECTION_REMOVE_ID) else {
        return false;
    };
    session.project().connection(params.connection).is_some()
}

fn remove_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ConnectionRemove>(params, CONNECTION_REMOVE_ID)?;
    project.remove_connection(params.connection)?;
    Ok(CommandOutcome::changed())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use model::{EdgeId, EdgeRef, FaceSide, MachiningAnchor};
    use testkit::{millimetres, sample_catalog, sample_project};

    use super::*;

    fn edge(edge: u32) -> MachiningAnchor {
        MachiningAnchor::Edge { edge: EdgeRef::Rect { edge: EdgeId::new(edge).expect("a test edge") } }
    }

    fn session() -> (Session, Id, Id) {
        let project = sample_project();
        let shelf = Id::new(2).expect("the fixture's shelf");
        let front = Id::new(4).expect("the fixture's front");
        (Session::with_directory(project, sample_catalog()), shelf, front)
    }

    fn create_params(shelf: Id, front: Id) -> Value {
        serde_json::to_value(ConnectionCreate {
            fastener: ItemId::FIRST,
            joints: vec![Joint::new(shelf, edge(2)), Joint::new(front, MachiningAnchor::Face { side: FaceSide::B })],
            span: FastenSpan::Cleared {
                from: model::FastenEnd::Start,
                inset: millimetres(50),
                clearance: millimetres(50),
            },
            rule: None,
            plug: Plug::Auto,
            patch: false,
        })
        .expect("the parameters serialize")
    }

    #[test]
    fn a_joint_is_authored_edited_and_removed_through_the_registry() {
        let (mut session, shelf, front) = session();
        let outcome = session.dispatch(CONNECTION_CREATE_ID, &create_params(shelf, front)).expect("a joint");
        let joint = outcome.created_id().expect("the joint's id");
        assert_eq!(session.project().connection(joint).map(model::Connection::fastener), Some(ItemId::FIRST));

        let rule = RuleName::new("wide-pitch").expect("a rule name");
        session
            .dispatch(
                CONNECTION_RULE_SET_ID,
                &serde_json::to_value(ConnectionRuleSet { connection: joint, rule: Some(rule.clone()) })
                    .expect("the parameters serialize"),
            )
            .expect("a rule on a joint");
        assert_eq!(session.project().connection(joint).and_then(model::Connection::rule), Some(&rule));

        session
            .dispatch(
                CONNECTION_PLUG_SET_ID,
                &serde_json::to_value(ConnectionPlugSet { connection: joint, plug: Plug::Never })
                    .expect("the parameters serialize"),
            )
            .expect("no plug");
        assert_eq!(session.project().connection(joint).map(model::Connection::plug), Some(Plug::Never));

        session
            .dispatch(
                CONNECTION_REMOVE_ID,
                &serde_json::to_value(ConnectionRemove { connection: joint }).expect("the parameters serialize"),
            )
            .expect("a removed joint");
        assert!(session.project().connection(joint).is_none());
        let registry = crate::CommandRegistry::new();
        let remove = registry.get(CONNECTION_REMOVE_ID).expect("connection.remove is registered");
        assert!(!remove.enabled(&session, &Value::Null), "a gone joint disables the button");
    }

    #[test]
    fn a_fastener_line_is_joined_to_a_board_in_one_undo_entry() {
        let (mut session, shelf, front) = session();
        let edge = MachiningAnchor::Edge { edge: EdgeRef::Rect { edge: EdgeId::new(1).expect("a test edge") } };
        let outcome = session
            .dispatch(
                crate::panel_cmds::MACHINING_ADD_ID,
                &serde_json::to_value(crate::PanelMachiningAdd {
                    panel: shelf,
                    anchor: edge,
                    params: model::MachiningParams::Fasten(model::Fastening::new(ItemId::FIRST, FastenSpan::Whole)),
                })
                .expect("the row serializes"),
            )
            .expect("a fastener line");
        let row = outcome.created_machining_id().expect("the row's id");

        let params = serde_json::to_value(ConnectionJoin { panel: shelf, machining: row, second: front })
            .expect("the parameters serialize");
        let outcome = session.dispatch(CONNECTION_JOIN_ID, &params).expect("the line becomes a joint");
        let joint = outcome.created_id().expect("the joint's id");
        let connection = session.project().connection(joint).expect("the joint");
        assert_eq!(connection.fastener(), ItemId::FIRST);
        assert_eq!(connection.hosts().next().map(model::Joint::panel), Some(shelf));
        assert!(
            session.project().panel(shelf).is_none_or(|panel| panel.machining_by_id(row).is_none()),
            "the line is gone in the same act"
        );

        // One press takes the whole act back: the joint goes and the line returns.
        let _ = session.undo();
        assert!(session.project().connection(joint).is_none());
        assert!(
            session.project().panel(shelf).is_some_and(|panel| panel.machining_by_id(row).is_some()),
            "undo brings the authored line back"
        );
    }

    #[test]
    fn joining_a_row_that_is_not_a_fastener_line_is_refused() {
        let (mut session, shelf, front) = session();
        let params = serde_json::to_value(ConnectionJoin {
            panel: shelf,
            machining: model::MachiningId::new(1).expect("a machining id"),
            second: front,
        })
        .expect("the parameters serialize");
        let registry = crate::CommandRegistry::new();
        let join = registry.get(CONNECTION_JOIN_ID).expect("connection.join is registered");
        assert!(!join.enabled(&session, &params), "a row that is not a fastener line disables the command");
        assert!(session.dispatch(CONNECTION_JOIN_ID, &params).is_err(), "and dispatching it changes nothing");
    }

    #[test]
    fn one_joint_is_one_undo_entry() {
        let (mut session, shelf, front) = session();
        session.dispatch(CONNECTION_CREATE_ID, &create_params(shelf, front)).expect("a joint");
        let joint = session.project().connections()[0].id();
        assert!(session.can_undo());
        let _ = session.undo();
        assert!(session.project().connection(joint).is_none(), "one press takes the joint away");
        let _ = session.redo();
        assert!(session.project().connection(joint).is_some(), "and one brings it back");
    }

    #[test]
    fn a_joint_that_names_no_end_is_refused_and_nothing_is_written() {
        let (mut session, shelf, front) = session();
        let before = session.project().clone();
        let mut params: Value = create_params(shelf, front);
        params["joints"] = serde_json::to_value(vec![
            Joint::new(shelf, MachiningAnchor::Face { side: FaceSide::A }),
            Joint::new(front, MachiningAnchor::Face { side: FaceSide::B }),
        ])
        .expect("the joints serialize");
        let error = session.dispatch(CONNECTION_CREATE_ID, &params).expect_err("faces alone carry no run");
        assert!(error.to_string().contains("panel end"), "error was {error}");
        assert_eq!(session.project(), &before, "a refused joint writes nothing");
    }
}
