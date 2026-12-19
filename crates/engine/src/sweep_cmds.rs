//! Commands that create and edit a swept body: a closed section carried along an ordered 3D guide
//! (F1, ADR 0353).
//!
//! `object.sweep.create` builds the constructive body from its section contour, guide stations,
//! tangent orientation and end closures. Six edit commands replace one part of the feature each —
//! the section, the guide, one station's scale, one station's twist, the tangent orientation and
//! the two end treatments — and every command is one revision and one undo entry. The section and
//! the guide are validated before the document changes, so a body that cannot be swept is a named
//! refusal and never an object that evaluates to nothing.

use model::{
    Constructive, Feature, Geometry, Id, Path, Placement, Project, ProjectError, Sweep, SweepEnds, SweepStation,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use units::Degrees;

use crate::commands::{CommandError, CommandOutcome, CommandSpec, Deps};
use crate::node_cmds::{parse, validate_name};
use crate::session::Session;
use text::Message;

/// Stable id of the sweep creation command.
pub const OBJECT_SWEEP_CREATE_ID: &str = "object.sweep.create";

/// User-facing label of the sweep creation command.
pub const OBJECT_SWEEP_CREATE_LABEL: Message = Message::CmdCreateSweep;

/// Stable id of the sweep section replacement command.
pub const OBJECT_SWEEP_SECTION_SET_ID: &str = "object.sweep.section.set";

/// User-facing label of the sweep section replacement command.
pub const OBJECT_SWEEP_SECTION_SET_LABEL: Message = Message::CmdSetSweepSection;

/// Stable id of the sweep guide replacement command.
pub const OBJECT_SWEEP_GUIDE_SET_ID: &str = "object.sweep.guide.set";

/// User-facing label of the sweep guide replacement command.
pub const OBJECT_SWEEP_GUIDE_SET_LABEL: Message = Message::CmdSetSweepGuide;

/// Stable id of the station scale edit command.
pub const OBJECT_SWEEP_SCALE_SET_ID: &str = "object.sweep.scale.set";

/// User-facing label of the station scale edit command.
pub const OBJECT_SWEEP_SCALE_SET_LABEL: Message = Message::CmdSetSweepScale;

/// Stable id of the station twist edit command.
pub const OBJECT_SWEEP_TWIST_SET_ID: &str = "object.sweep.twist.set";

/// User-facing label of the station twist edit command.
pub const OBJECT_SWEEP_TWIST_SET_LABEL: Message = Message::CmdSetSweepTwist;

/// Stable id of the sweep tangent orientation edit command.
pub const OBJECT_SWEEP_ORIENTATION_SET_ID: &str = "object.sweep.orientation.set";

/// User-facing label of the sweep tangent orientation edit command.
pub const OBJECT_SWEEP_ORIENTATION_SET_LABEL: Message = Message::CmdSetSweepOrientation;

/// Stable id of the sweep end treatments edit command.
pub const OBJECT_SWEEP_ENDS_SET_ID: &str = "object.sweep.ends.set";

/// User-facing label of the sweep end treatments edit command.
pub const OBJECT_SWEEP_ENDS_SET_LABEL: Message = Message::CmdSetSweepEnds;

/// Parameters for `object.sweep.create`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectSweepCreate {
    /// Id of the container that receives the new object.
    pub parent: Id,
    /// User-visible name; it must contain a non-whitespace character.
    pub name: String,
    /// Placement of the sweep's local frame.
    pub placement: Placement,
    /// Closed section contour in the object's local `XY` plane.
    pub section: Path,
    /// Ordered guide stations: at least two, the last carrying no arriving arc.
    pub stations: Vec<SweepStation>,
    /// Fixed angle of the section plane to the guide tangent; zero is perpendicular.
    #[serde(default)]
    pub orientation: Degrees,
    /// How the two ends close; both capped when absent.
    #[serde(default)]
    pub ends: SweepEnds,
}

/// The `object.sweep.create` command.
pub(crate) const OBJECT_SWEEP_CREATE: CommandSpec = CommandSpec::new::<ObjectSweepCreate>(
    OBJECT_SWEEP_CREATE_ID,
    OBJECT_SWEEP_CREATE_LABEL,
    object_sweep_create_enabled,
    object_sweep_create_run,
);

/// The constructive body a create request describes, validated before the document changes.
fn sweep_body(params: &ObjectSweepCreate) -> Result<Constructive, String> {
    let sweep =
        Sweep::new(params.stations.clone(), params.orientation, params.ends).map_err(|error| error.to_string())?;
    Constructive::new(params.section.clone(), Vec::new(), vec![Feature::Sweep(sweep)])
        .map_err(|error| error.to_string())
}

fn object_sweep_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectSweepCreate>(params, OBJECT_SWEEP_CREATE_ID) else {
        return false;
    };
    if params.name.trim().is_empty() || !session.project().is_container(params.parent) {
        return false;
    }
    sweep_body(&params).is_ok()
}

fn object_sweep_create_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectSweepCreate>(params, OBJECT_SWEEP_CREATE_ID)?;
    validate_name(&params.name, OBJECT_SWEEP_CREATE_ID)?;
    if !project.is_container(params.parent) {
        return Err(ProjectError::ContainerNotFound { id: params.parent }.into());
    }
    let invalid = |message: String| CommandError::InvalidParams { command: OBJECT_SWEEP_CREATE_ID, message };
    let body = sweep_body(&params).map_err(invalid)?;
    let id = project.add_object(params.parent, params.name, params.placement, Geometry::Constructive(body))?;
    Ok(CommandOutcome::created(id))
}

/// Parameters for `object.sweep.section.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectSweepSectionSet {
    /// The sweep body whose section contour changes.
    pub object: Id,
    /// The new closed section contour in the local `XY` plane.
    pub section: Path,
}

/// The `object.sweep.section.set` command.
pub(crate) const OBJECT_SWEEP_SECTION_SET: CommandSpec = CommandSpec::new::<ObjectSweepSectionSet>(
    OBJECT_SWEEP_SECTION_SET_ID,
    OBJECT_SWEEP_SECTION_SET_LABEL,
    object_sweep_section_set_enabled,
    object_sweep_section_set_run,
);

/// The constructive body of one object, cloned, when the node carries a sweep body.
fn sweep_constructive(session: &Session, id: Id) -> Option<Constructive> {
    let object = session.project().object(id)?;
    let constructive = object.geometry().as_constructive()?;
    constructive.sweep_feature()?;
    Some(constructive.clone())
}

fn object_sweep_section_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectSweepSectionSet>(params, OBJECT_SWEEP_SECTION_SET_ID) else {
        return false;
    };
    sweep_constructive(session, params.object).is_some_and(|mut body| body.set_path(params.section.clone()).is_ok())
}

fn object_sweep_section_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectSweepSectionSet>(params, OBJECT_SWEEP_SECTION_SET_ID)?;
    project.set_object_sweep_section(params.object, params.section)?;
    Ok(CommandOutcome::changed())
}

/// Parameters for `object.sweep.guide.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectSweepGuideSet {
    /// The sweep body whose guide changes.
    pub object: Id,
    /// The new ordered guide stations, at least two.
    pub stations: Vec<SweepStation>,
}

/// The `object.sweep.guide.set` command.
pub(crate) const OBJECT_SWEEP_GUIDE_SET: CommandSpec = CommandSpec::new::<ObjectSweepGuideSet>(
    OBJECT_SWEEP_GUIDE_SET_ID,
    OBJECT_SWEEP_GUIDE_SET_LABEL,
    object_sweep_guide_set_enabled,
    object_sweep_guide_set_run,
);

fn object_sweep_guide_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectSweepGuideSet>(params, OBJECT_SWEEP_GUIDE_SET_ID) else {
        return false;
    };
    sweep_constructive(session, params.object)
        .is_some_and(|mut body| body.set_sweep_stations(params.stations.clone()).is_ok())
}

fn object_sweep_guide_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectSweepGuideSet>(params, OBJECT_SWEEP_GUIDE_SET_ID)?;
    project.set_object_sweep_stations(params.object, params.stations)?;
    Ok(CommandOutcome::changed())
}

/// Parameters for `object.sweep.scale.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectSweepScaleSet {
    /// The sweep body whose station scale changes.
    pub object: Id,
    /// Position of the station in the guide.
    pub station: usize,
    /// Scale of the section at the station, in permille (1000 is 1:1).
    pub scale: u32,
}

/// The `object.sweep.scale.set` command.
pub(crate) const OBJECT_SWEEP_SCALE_SET: CommandSpec = CommandSpec::new::<ObjectSweepScaleSet>(
    OBJECT_SWEEP_SCALE_SET_ID,
    OBJECT_SWEEP_SCALE_SET_LABEL,
    object_sweep_scale_set_enabled,
    object_sweep_scale_set_run,
);

fn object_sweep_scale_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectSweepScaleSet>(params, OBJECT_SWEEP_SCALE_SET_ID) else {
        return false;
    };
    sweep_constructive(session, params.object)
        .is_some_and(|mut body| body.set_sweep_station_scale(params.station, params.scale).is_ok())
}

fn object_sweep_scale_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectSweepScaleSet>(params, OBJECT_SWEEP_SCALE_SET_ID)?;
    project.set_object_sweep_station_scale(params.object, params.station, params.scale)?;
    Ok(CommandOutcome::changed())
}

/// Parameters for `object.sweep.twist.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectSweepTwistSet {
    /// The sweep body whose station twist changes.
    pub object: Id,
    /// Position of the station in the guide.
    pub station: usize,
    /// Twist of the section about the guide tangent at the station.
    pub twist: Degrees,
}

/// The `object.sweep.twist.set` command.
pub(crate) const OBJECT_SWEEP_TWIST_SET: CommandSpec = CommandSpec::new::<ObjectSweepTwistSet>(
    OBJECT_SWEEP_TWIST_SET_ID,
    OBJECT_SWEEP_TWIST_SET_LABEL,
    object_sweep_twist_set_enabled,
    object_sweep_twist_set_run,
);

fn object_sweep_twist_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectSweepTwistSet>(params, OBJECT_SWEEP_TWIST_SET_ID) else {
        return false;
    };
    sweep_constructive(session, params.object)
        .is_some_and(|mut body| body.set_sweep_station_twist(params.station, params.twist).is_ok())
}

fn object_sweep_twist_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectSweepTwistSet>(params, OBJECT_SWEEP_TWIST_SET_ID)?;
    project.set_object_sweep_station_twist(params.object, params.station, params.twist)?;
    Ok(CommandOutcome::changed())
}

/// Parameters for `object.sweep.orientation.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectSweepOrientationSet {
    /// The sweep body whose tangent orientation changes.
    pub object: Id,
    /// Fixed angle of the section plane to the guide tangent, below ±90°.
    pub orientation: Degrees,
}

/// The `object.sweep.orientation.set` command.
pub(crate) const OBJECT_SWEEP_ORIENTATION_SET: CommandSpec = CommandSpec::new::<ObjectSweepOrientationSet>(
    OBJECT_SWEEP_ORIENTATION_SET_ID,
    OBJECT_SWEEP_ORIENTATION_SET_LABEL,
    object_sweep_orientation_set_enabled,
    object_sweep_orientation_set_run,
);

fn object_sweep_orientation_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectSweepOrientationSet>(params, OBJECT_SWEEP_ORIENTATION_SET_ID) else {
        return false;
    };
    sweep_constructive(session, params.object)
        .is_some_and(|mut body| body.set_sweep_orientation(params.orientation).is_ok())
}

fn object_sweep_orientation_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectSweepOrientationSet>(params, OBJECT_SWEEP_ORIENTATION_SET_ID)?;
    project.set_object_sweep_orientation(params.object, params.orientation)?;
    Ok(CommandOutcome::changed())
}

/// Parameters for `object.sweep.ends.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectSweepEndsSet {
    /// The sweep body whose end treatments change.
    pub object: Id,
    /// The treatment of the guide's first and last station.
    pub ends: SweepEnds,
}

/// The `object.sweep.ends.set` command.
pub(crate) const OBJECT_SWEEP_ENDS_SET: CommandSpec = CommandSpec::new::<ObjectSweepEndsSet>(
    OBJECT_SWEEP_ENDS_SET_ID,
    OBJECT_SWEEP_ENDS_SET_LABEL,
    object_sweep_ends_set_enabled,
    object_sweep_ends_set_run,
);

fn object_sweep_ends_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectSweepEndsSet>(params, OBJECT_SWEEP_ENDS_SET_ID) else {
        return false;
    };
    sweep_constructive(session, params.object).is_some()
}

fn object_sweep_ends_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectSweepEndsSet>(params, OBJECT_SWEEP_ENDS_SET_ID)?;
    project.set_object_sweep_ends(params.object, params.ends)?;
    Ok(CommandOutcome::changed())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::commands::CommandRegistry;
    use model::{SweepEnd, SweepEnds, SweepStation};
    use testkit::{millimetres, sample_catalog, sample_project};
    use units::Length;

    fn section() -> Path {
        Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(20), millimetres(10)]).expect("a section")
    }

    fn stations() -> Vec<SweepStation> {
        vec![
            SweepStation::at([Length::ZERO, Length::ZERO, Length::ZERO]),
            SweepStation::at([Length::ZERO, Length::ZERO, millimetres(100)]),
        ]
    }

    fn create_params(session: &Session, name: &str) -> Value {
        serde_json::to_value(ObjectSweepCreate {
            parent: session.project().root().id(),
            name: name.to_owned(),
            placement: Placement::IDENTITY,
            section: section(),
            stations: stations(),
            orientation: Degrees::ZERO,
            ends: SweepEnds::NONE,
        })
        .expect("params serialize")
    }

    #[test]
    fn creating_a_sweep_is_one_undo_entry_and_a_derived_body() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let params = create_params(&session, "Flame");
        let spec = CommandRegistry::new().get(OBJECT_SWEEP_CREATE_ID).expect("registered");
        assert!(spec.enabled(&session, &params));
        let before = session.project().revision();
        let id = session
            .dispatch(OBJECT_SWEEP_CREATE_ID, &params)
            .expect("create the sweep")
            .created_id()
            .expect("the created id");
        assert_eq!(session.project().revision(), before.checked_next().expect("one revision"));
        let stored = session.project().object_sweep(id).expect("a sweep body");
        assert_eq!(stored.stations().len(), 2);
        assert_eq!(stored.orientation(), Degrees::ZERO);
        // The derived mesh is the one the viewport draws: 20 x 10 section over 100 mm.
        let object = session.project().object(id).expect("the object");
        let body = object.geometry().as_constructive().expect("a constructive body");
        let mesh = mesh::evaluate_constructive(body).expect("the swept mesh");
        assert!(!mesh.faces().is_empty(), "the sweep has a mesh");
        let (min, max) = mesh.bounds_micrometres();
        assert_eq!(max[2] - min[2], 100_000, "the body runs the guide's length");
        session.undo().expect("undo removes the object");
        assert!(session.project().object(id).is_none(), "the object is gone");
        session.redo().expect("redo brings it back");
        assert!(session.project().object_sweep(id).is_ok(), "the sweep is back");
    }

    #[test]
    fn every_sweep_edit_is_one_undo_entry_and_refuses_what_cannot_sweep() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let id = session
            .dispatch(OBJECT_SWEEP_CREATE_ID, &create_params(&session, "Flame"))
            .expect("create")
            .created_id()
            .expect("id");
        let registry = CommandRegistry::new();

        let guide_spec = registry.get(OBJECT_SWEEP_GUIDE_SET_ID).expect("registered");
        let bent = vec![
            SweepStation::at([Length::ZERO, Length::ZERO, Length::ZERO]),
            SweepStation {
                at: [millimetres(10), Length::ZERO, millimetres(80)],
                via: Some([millimetres(8), Length::ZERO, millimetres(40)]),
                scale: 600,
                twist: Degrees::from_millidegrees(45_000),
            },
        ];
        let guide_params =
            serde_json::to_value(ObjectSweepGuideSet { object: id, stations: bent.clone() }).expect("params");
        assert!(guide_spec.enabled(&session, &guide_params));
        let before = session.project().revision();
        session.dispatch(OBJECT_SWEEP_GUIDE_SET_ID, &guide_params).expect("set the guide");
        assert_eq!(session.project().revision(), before.checked_next().expect("one revision"));
        assert_eq!(session.project().object_sweep(id).expect("sweep").stations(), bent.as_slice());
        session.undo().expect("one undo restores the straight guide");
        assert_eq!(session.project().object_sweep(id).expect("sweep").stations(), stations().as_slice());

        let scale_spec = registry.get(OBJECT_SWEEP_SCALE_SET_ID).expect("registered");
        let scale_params =
            serde_json::to_value(ObjectSweepScaleSet { object: id, station: 1, scale: 500 }).expect("params");
        assert!(scale_spec.enabled(&session, &scale_params));
        session.dispatch(OBJECT_SWEEP_SCALE_SET_ID, &scale_params).expect("taper the body");
        assert_eq!(session.project().object_sweep(id).expect("sweep").stations()[1].scale, 500);
        session.undo().expect("undo the scale");
        assert_eq!(session.project().object_sweep(id).expect("sweep").stations()[1].scale, 1_000);

        let twist_spec = registry.get(OBJECT_SWEEP_TWIST_SET_ID).expect("registered");
        let twist = Degrees::from_millidegrees(90_000);
        let twist_params = serde_json::to_value(ObjectSweepTwistSet { object: id, station: 1, twist }).expect("params");
        assert!(twist_spec.enabled(&session, &twist_params));
        session.dispatch(OBJECT_SWEEP_TWIST_SET_ID, &twist_params).expect("twist the section");
        assert_eq!(session.project().object_sweep(id).expect("sweep").stations()[1].twist, twist);
        session.undo().expect("undo the twist");

        let orientation_spec = registry.get(OBJECT_SWEEP_ORIENTATION_SET_ID).expect("registered");
        let orientation = Degrees::from_millidegrees(30_000);
        let orientation_params =
            serde_json::to_value(ObjectSweepOrientationSet { object: id, orientation }).expect("params");
        assert!(orientation_spec.enabled(&session, &orientation_params));
        session.dispatch(OBJECT_SWEEP_ORIENTATION_SET_ID, &orientation_params).expect("tilt the section plane");
        assert_eq!(session.project().object_sweep(id).expect("sweep").orientation(), orientation);
        session.undo().expect("undo the orientation");

        let ends_spec = registry.get(OBJECT_SWEEP_ENDS_SET_ID).expect("registered");
        let ends = SweepEnds { start: SweepEnd::Cap, end: SweepEnd::Collapse };
        let ends_params = serde_json::to_value(ObjectSweepEndsSet { object: id, ends }).expect("params");
        assert!(ends_spec.enabled(&session, &ends_params));
        session.dispatch(OBJECT_SWEEP_ENDS_SET_ID, &ends_params).expect("collapse the tip");
        assert_eq!(session.project().object_sweep(id).expect("sweep").ends(), ends);
        session.undo().expect("undo the ends");

        let section_spec = registry.get(OBJECT_SWEEP_SECTION_SET_ID).expect("registered");
        let round = Path::circle([Length::ZERO, Length::ZERO], millimetres(8)).expect("a round section");
        let section_params =
            serde_json::to_value(ObjectSweepSectionSet { object: id, section: round.clone() }).expect("params");
        assert!(section_spec.enabled(&session, &section_params));
        session.dispatch(OBJECT_SWEEP_SECTION_SET_ID, &section_params).expect("replace the section");
        let body = session.project().object(id).expect("object").geometry().as_constructive().expect("body");
        assert_eq!(body.path(), &round);
        session.undo().expect("undo the section");
        assert_eq!(session.project().object_sweep(id).expect("sweep").stations(), stations().as_slice());

        // Refusals: a tangent angle at 90°, a zero-length leg and an open section write nothing.
        let refused_tangent = serde_json::to_value(ObjectSweepOrientationSet {
            object: id,
            orientation: Degrees::from_millidegrees(90_000),
        })
        .expect("params");
        assert!(!orientation_spec.enabled(&session, &refused_tangent));
        assert!(session.dispatch(OBJECT_SWEEP_ORIENTATION_SET_ID, &refused_tangent).is_err());
        assert_eq!(session.project().object_sweep(id).expect("sweep").orientation(), Degrees::ZERO);

        let zero_length = vec![SweepStation::at([Length::ZERO; 3]), SweepStation::at([Length::ZERO; 3])];
        let refused_guide =
            serde_json::to_value(ObjectSweepGuideSet { object: id, stations: zero_length }).expect("params");
        assert!(!guide_spec.enabled(&session, &refused_guide));
        assert!(session.dispatch(OBJECT_SWEEP_GUIDE_SET_ID, &refused_guide).is_err());
        assert_eq!(session.project().object_sweep(id).expect("sweep").stations(), stations().as_slice());

        let open =
            Path::polyline(vec![[Length::ZERO, Length::ZERO], [millimetres(10), Length::ZERO]], false).expect("open");
        let refused_section =
            serde_json::to_value(ObjectSweepSectionSet { object: id, section: open }).expect("params");
        assert!(!section_spec.enabled(&session, &refused_section));
        assert!(session.dispatch(OBJECT_SWEEP_SECTION_SET_ID, &refused_section).is_err());

        let bad_station =
            serde_json::to_value(ObjectSweepScaleSet { object: id, station: 9, scale: 500 }).expect("params");
        assert!(!scale_spec.enabled(&session, &bad_station));
        assert!(session.dispatch(OBJECT_SWEEP_SCALE_SET_ID, &bad_station).is_err());
        assert_eq!(session.project().object_sweep(id).expect("sweep").stations()[0].scale, 1_000);
    }

    #[test]
    fn a_non_sweep_node_is_refused_by_the_sweep_commands() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = session.project().root().children().iter().find_map(|node| match node {
            model::Node::Panel(panel) => Some(panel.id()),
            _ => None,
        });
        let panel = panel.expect("the sample scene has a shelf");
        let params =
            serde_json::to_value(ObjectSweepScaleSet { object: panel, station: 1, scale: 500 }).expect("params");
        let spec = CommandRegistry::new().get(OBJECT_SWEEP_SCALE_SET_ID).expect("registered");
        assert!(!spec.enabled(&session, &params));
        assert!(session.dispatch(OBJECT_SWEEP_SCALE_SET_ID, &params).is_err());
        assert!(session.project().object_sweep(panel).is_err(), "a panel is not a sweep body");
    }
}
