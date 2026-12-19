//! Commands that create and edit a swept body: a closed section carried along an ordered 3D guide
//! (F1, ADR 0353; F3, ADR 0358).
//!
//! `object.sweep.from_paths` takes two drawn paths — a closed profile and an open trajectory — and
//! sweeps the profile along the trajectory: the section is the profile's own contour in its local
//! `XY`, the stations are the trajectory's segments (a line leg is one station, an arc leg is a
//! station with a `via` point) read in the frame the body is born in, the body sits at the
//! trajectory's start with the profile's rotation, and both drawings are consumed in one undo
//! entry. `object.sweep.create` builds the same body from explicit data; six edit commands replace
//! one part of the feature each — the section, the guide, one station's scale, one station's twist,
//! the tangent orientation and the two end treatments — and every command is one revision and one
//! undo entry. The section and the guide are validated before the document changes, so a body that
//! cannot be swept is a named refusal and never an object that evaluates to nothing.

use geom::DVec3;
use model::{
    Constructive, ContourSegment, DEFAULT_SWEEP_SCALE, Feature, Geometry, Id, Path, Placement, PlacementError, Project,
    ProjectError, Sweep, SweepEnds, SweepStation,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use units::{Degrees, Length};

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

/// Stable id of the sweep-from-two-drawings command.
pub const OBJECT_SWEEP_FROM_PATHS_ID: &str = "object.sweep.from_paths";

/// User-facing label of the sweep-from-two-drawings command.
pub const OBJECT_SWEEP_FROM_PATHS_LABEL: Message = Message::CmdSweepFromPaths;

/// Parameters for `object.sweep.from_paths`.
///
/// The two drawings are the sweep's operands: the closed profile becomes the section contour and
/// the open trajectory becomes the guide. The result is born in the profile's container, sits at
/// the trajectory's start with the profile's rotation, and both drawings are consumed in one undo
/// entry (F3, ADR 0358).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectSweepFromPaths {
    /// Id of the closed profile drawing whose contour becomes the section.
    pub profile: Id,
    /// Id of the open trajectory drawing that becomes the guide.
    pub trajectory: Id,
    /// User-visible name of the sweep the command creates.
    pub name: String,
}

/// The `object.sweep.from_paths` command.
pub(crate) const OBJECT_SWEEP_FROM_PATHS: CommandSpec = CommandSpec::new::<ObjectSweepFromPaths>(
    OBJECT_SWEEP_FROM_PATHS_ID,
    OBJECT_SWEEP_FROM_PATHS_LABEL,
    object_sweep_from_paths_enabled,
    object_sweep_from_paths_run,
);

/// Whether `id` is a drawn path a sweep can take as its profile: a closed chain.
///
/// The armed mode, the palette and the command ask this one rule, so a node that offers itself as
/// a profile is the one the plan accepts; an open path or a body is not a profile.
pub fn is_sweep_profile(project: &Project, id: Id) -> bool {
    project
        .object(id)
        .and_then(|object| object.geometry().as_path())
        .is_some_and(|path| path.is_closed() && path.to_contour().is_ok())
}

/// Whether `id` is a drawn path a sweep can take as its trajectory: an open chain.
pub fn is_sweep_trajectory(project: &Project, id: Id) -> bool {
    project.object(id).and_then(|object| object.geometry().as_path()).is_some_and(|path| !path.is_closed())
}

/// Why two drawings cannot become one sweep.
#[derive(Clone, Debug, Error)]
pub enum SweepPathsError {
    /// A named node is not a drawn path.
    #[error("node {id} is not a drawn path, so a sweep cannot take it")]
    NotADrawing {
        /// The node that was named.
        id: Id,
    },
    /// The profile is an open chain, so it encloses no section.
    #[error("profile {id} is open; a sweep needs a closed contour")]
    OpenProfile {
        /// The profile that was named.
        id: Id,
    },
    /// The trajectory is a closed ring, so it has no open path to sweep along.
    #[error("trajectory {id} is closed; a sweep needs an open path")]
    ClosedTrajectory {
        /// The trajectory that was named.
        id: Id,
    },
    /// The same node was named as both operands.
    #[error("the profile and the trajectory must be two different drawings")]
    SameDrawing,
    /// A trajectory point does not fit the document's length range.
    #[error("a trajectory point lies outside the supported coordinate range")]
    CoordinateOutOfRange,
    /// A segment's own endpoints cannot be read.
    #[error("the trajectory segment cannot be read: {0}")]
    Segment(String),
    /// The document refused a node or a placement.
    #[error(transparent)]
    Project(#[from] ProjectError),
    /// A placement between the two drawings is not a real frame.
    #[error(transparent)]
    Placement(#[from] PlacementError),
    /// The sweep the two drawings describe is not a body the document can store.
    #[error(transparent)]
    Body(#[from] model::ConstructiveError),
    /// The sweep feature itself refused the guide or the section.
    #[error(transparent)]
    Sweep(#[from] model::SweepError),
}

/// What one sweep-from-two-drawings operation would write, computed without touching the document.
///
/// A preview and the command read this one value, so the body the viewport draws and the object the
/// check stores cannot disagree (ADR 0093). The plan carries the frame, the constructive body and
/// the two drawings the command consumes.
#[derive(Clone, Debug, PartialEq)]
pub struct SweepPathsPlan {
    profile: Id,
    trajectory: Id,
    parent: Id,
    placement: Placement,
    body: Constructive,
    consumed: Vec<Id>,
}

impl SweepPathsPlan {
    /// Reads the two drawings, converts the trajectory into stations and validates the body.
    pub fn new(project: &Project, params: &ObjectSweepFromPaths) -> Result<Self, SweepPathsError> {
        if params.profile == params.trajectory {
            return Err(SweepPathsError::SameDrawing);
        }
        let profile = project.object(params.profile).ok_or(ProjectError::NodeNotFound { id: params.profile })?;
        let trajectory =
            project.object(params.trajectory).ok_or(ProjectError::NodeNotFound { id: params.trajectory })?;
        let profile_path =
            profile.geometry().as_path().ok_or(SweepPathsError::NotADrawing { id: params.profile })?.clone();
        if !profile_path.is_closed() {
            return Err(SweepPathsError::OpenProfile { id: params.profile });
        }
        let trajectory_path =
            trajectory.geometry().as_path().ok_or(SweepPathsError::NotADrawing { id: params.trajectory })?.clone();
        if trajectory_path.is_closed() {
            return Err(SweepPathsError::ClosedTrajectory { id: params.trajectory });
        }
        let parent = project.parent_of(params.profile).ok_or(ProjectError::NodeNotFound { id: params.profile })?;
        let profile_world =
            project.world_placement(params.profile).ok_or(ProjectError::NodeNotFound { id: params.profile })?;
        let trajectory_world =
            project.world_placement(params.trajectory).ok_or(ProjectError::NodeNotFound { id: params.trajectory })?;

        let segments: Vec<ContourSegment> = trajectory_path.segments().collect();
        let first = segments.first().ok_or(SweepPathsError::Segment("the trajectory has no segment".into()))?;
        let first_start = first.start().map_err(|error| SweepPathsError::Segment(error.to_string()))?;
        let first_local = plane_point_mm(first_start);
        // The body is born in the profile's own frame — the frame the preview replaces in place —
        // so the section keeps the in-plane orientation it was drawn with and the guide's points
        // are the trajectory's world points read in that frame (ADR 0358).
        let inverse = profile_world.inverse()?;
        let to_local = |local: DVec3| inverse.transform_point(trajectory_world.transform_point(local));

        let mut stations = Vec::with_capacity(segments.len().saturating_add(1));
        stations.push(SweepStation::at(lengths_of(to_local(first_local))?));
        for segment in &segments {
            let end = segment.end().map_err(|error| SweepPathsError::Segment(error.to_string()))?;
            let at = lengths_of(to_local(plane_point_mm(end)))?;
            let via = match arc_midpoint(segment) {
                Some(mid) => Some(lengths_of(to_local(mid))?),
                None => None,
            };
            stations.push(SweepStation { at, via, scale: DEFAULT_SWEEP_SCALE, twist: Degrees::ZERO });
        }
        let sweep = Sweep::new(stations, Degrees::ZERO, SweepEnds::NONE)?;
        let body = Constructive::new(profile_path, Vec::new(), vec![Feature::Sweep(sweep)])?;
        let placement = profile.placement();

        let mut consumed = Vec::with_capacity(2);
        for (id, object) in [(params.profile, profile), (params.trajectory, trajectory)] {
            if !object.is_tool() {
                consumed.push(id);
            }
        }
        Ok(Self { profile: params.profile, trajectory: params.trajectory, parent, placement, body, consumed })
    }

    /// The geometry the new object carries: the constructive sweep body.
    pub fn geometry(&self) -> Geometry {
        Geometry::Constructive(self.body.clone())
    }

    /// The constructive body the plan holds.
    pub fn body(&self) -> &Constructive {
        &self.body
    }

    /// The container the new object lands in: the profile's own.
    pub const fn parent(&self) -> Id {
        self.parent
    }

    /// The placement of the new object relative to its parent.
    pub const fn placement(&self) -> Placement {
        self.placement
    }

    /// The profile drawing the section came from.
    pub const fn profile(&self) -> Id {
        self.profile
    }

    /// The trajectory drawing the guide came from.
    pub const fn trajectory(&self) -> Id {
        self.trajectory
    }

    /// The source drawings the command consumes, profile first.
    pub fn consumed(&self) -> &[Id] {
        &self.consumed
    }
}

/// One point of a drawn path in its own plane, in millimetres.
fn plane_point_mm(point: [Length; 2]) -> DVec3 {
    DVec3::new(point[0].millimetres_f64(), point[1].millimetres_f64(), 0.0)
}

/// A point in millimetres as the document's whole micrometre triple.
fn lengths_of(point: DVec3) -> Result<[Length; 3], SweepPathsError> {
    let length = |value: f64| Length::from_millimetres_f64(value).ok_or(SweepPathsError::CoordinateOutOfRange);
    Ok([length(point.x)?, length(point.y)?, length(point.z)?])
}

/// The midpoint of an arc segment in its own plane, in millimetres; `None` for a line.
///
/// The midpoint is off the chord for every arc the path accepts, so the sweep's arc solver reads
/// the same circle the drawing stored.
fn arc_midpoint(segment: &ContourSegment) -> Option<DVec3> {
    let ContourSegment::Arc { center, radius, start_angle, sweep } = segment else {
        return None;
    };
    let middle = start_angle.radians_f64() + sweep.radians_f64() * 0.5;
    let radius = radius.millimetres_f64();
    Some(DVec3::new(
        center[0].millimetres_f64() + radius * middle.cos(),
        center[1].millimetres_f64() + radius * middle.sin(),
        0.0,
    ))
}

fn object_sweep_from_paths_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectSweepFromPaths>(params, OBJECT_SWEEP_FROM_PATHS_ID) else {
        return false;
    };
    !params.name.trim().is_empty() && SweepPathsPlan::new(session.project(), &params).is_ok()
}

fn object_sweep_from_paths_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectSweepFromPaths>(params, OBJECT_SWEEP_FROM_PATHS_ID)?;
    validate_name(&params.name, OBJECT_SWEEP_FROM_PATHS_ID)?;
    let plan = SweepPathsPlan::new(project, &params).map_err(|error| CommandError::InvalidParams {
        command: OBJECT_SWEEP_FROM_PATHS_ID,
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
    use crate::object_cmds;
    use geom::DQuat;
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

    fn rectangle_profile(project: &mut Project, name: &str) -> Id {
        let path = Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(20), millimetres(10)]).expect("profile");
        project.add_object(project.root().id(), name, Placement::IDENTITY, Geometry::Path(path)).expect("profile node")
    }

    /// An XZ-plane placement: local XY maps to world XZ with +Z up, so a path drawn in its own plane
    /// stands upright as a trajectory over a floor profile.
    fn upright_placement(translation: [f64; 3]) -> Placement {
        Placement::new(
            DVec3::new(translation[0], translation[1], translation[2]),
            DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
        )
        .expect("upright placement")
    }

    fn straight_trajectory(project: &mut Project, name: &str, placement: Placement) -> Id {
        let path = Path::polyline(vec![[Length::ZERO, Length::ZERO], [Length::ZERO, millimetres(120)]], false)
            .expect("a straight trajectory");
        project.add_object(project.root().id(), name, placement, Geometry::Path(path)).expect("trajectory node")
    }

    #[test]
    fn a_drawn_profile_and_a_straight_trajectory_become_one_sweep_and_consume_both() {
        let mut project = sample_project();
        let profile = rectangle_profile(&mut project, "Profile");
        let trajectory = straight_trajectory(&mut project, "Spine", upright_placement([10.0, 0.0, 0.0]));
        let mut session = Session::with_directory(project, sample_catalog());
        assert!(is_sweep_profile(session.project(), profile));
        assert!(is_sweep_trajectory(session.project(), trajectory));
        assert!(!is_sweep_profile(session.project(), trajectory));
        assert!(!is_sweep_trajectory(session.project(), profile));

        let params = ObjectSweepFromPaths { profile, trajectory, name: "Sweep".to_owned() };
        let plan = SweepPathsPlan::new(session.project(), &params).expect("a plan");
        assert_eq!(plan.parent(), session.project().root().id());
        assert_eq!(plan.profile(), profile);
        assert_eq!(plan.trajectory(), trajectory);
        assert_eq!(plan.consumed(), &[profile, trajectory]);

        let value = serde_json::to_value(&params).expect("params serialize");
        let spec = CommandRegistry::new().get(OBJECT_SWEEP_FROM_PATHS_ID).expect("registered");
        assert!(spec.enabled(&session, &value));
        let before = session.project().revision();
        let id = session
            .dispatch(OBJECT_SWEEP_FROM_PATHS_ID, &value)
            .expect("create the sweep")
            .created_id()
            .expect("the created id");
        assert!(session.project().revision() != before, "the command moves the revision");
        assert!(session.project().object(profile).is_none(), "the profile drawing is consumed");
        assert!(session.project().object(trajectory).is_none(), "the trajectory drawing is consumed");
        let world = session.project().world_placement(id).expect("a world frame");
        assert!(world.translation().length() < 1.0e-9, "the body keeps the profile's frame");
        let sweep = session.project().object_sweep(id).expect("a sweep body");
        assert_eq!(sweep.stations().len(), 2, "a straight leg is two stations");
        assert_eq!(sweep.stations()[0].at, [millimetres(10), Length::ZERO, Length::ZERO], "at the path's start");
        assert_eq!(sweep.stations()[1].at, [millimetres(10), Length::ZERO, millimetres(120)]);
        assert!(sweep.stations()[1].via.is_none());
        assert_eq!(sweep.stations()[1].scale, DEFAULT_SWEEP_SCALE, "the section as drawn");
        assert_eq!(sweep.stations()[1].twist, Degrees::ZERO, "no twist");
        assert_eq!(sweep.ends(), SweepEnds::NONE, "both ends capped");
        assert_eq!(sweep.orientation(), Degrees::ZERO);
        let body = session.project().object(id).expect("object").geometry().as_constructive().expect("body");
        let mesh = mesh::evaluate_constructive(body).expect("the swept mesh");
        let (min, max) = mesh.bounds_micrometres();
        assert_eq!(max[2] - min[2], 120_000, "the body runs the path's length");
        assert_eq!(max[0] - min[0], 20_000, "the section width is the profile's");
        assert_eq!(max[1] - min[1], 10_000, "the section depth is the profile's");

        session.undo().expect("undo removes the sweep and restores both drawings");
        assert!(session.project().object(id).is_none(), "the body is gone");
        assert!(session.project().object(profile).is_some(), "the profile is back");
        assert!(session.project().object(trajectory).is_some(), "the trajectory is back");
        session.redo().expect("redo brings the sweep back");
        assert!(session.project().object_sweep(id).is_ok());
    }

    #[test]
    fn an_arc_trajectory_becomes_a_via_station_and_refusals_are_named() {
        let mut project = sample_project();
        let profile = rectangle_profile(&mut project, "Profile");
        // Quarter arc centred at (0, 50) in the path's own plane: (0, 0) -> (50, 50) through the
        // 45-degree point, placed upright so it rises from the profile's origin toward +X/+Z.
        let arc = Path::new(
            vec![
                ContourSegment::arc(
                    [Length::ZERO, millimetres(50)],
                    millimetres(50),
                    Degrees::from_millidegrees(-90_000),
                    Degrees::from_millidegrees(90_000),
                )
                .expect("an arc"),
            ],
            false,
        )
        .expect("a one-arc path");
        let trajectory = project
            .add_object(project.root().id(), "Arc", upright_placement([0.0; 3]), Geometry::Path(arc))
            .expect("arc node");
        let mut session = Session::with_directory(project, sample_catalog());
        let params = ObjectSweepFromPaths { profile, trajectory, name: "Arc sweep".to_owned() };
        let id = session
            .dispatch(OBJECT_SWEEP_FROM_PATHS_ID, &serde_json::to_value(&params).expect("params"))
            .expect("create the arc sweep")
            .created_id()
            .expect("id");
        let sweep = session.project().object_sweep(id).expect("sweep");
        assert_eq!(sweep.stations().len(), 2);
        let via = sweep.stations()[1].via.expect("the arc leg carries a via point");
        assert!(via[1].micrometres() == 0, "the arc lies in the XZ plane: {via:?}");
        assert!(via[0].micrometres() > 0 && via[2].micrometres() > 0, "the via bows between the ends: {via:?}");
        let mesh = mesh::evaluate_constructive(
            session.project().object(id).expect("object").geometry().as_constructive().expect("body"),
        )
        .expect("the arc mesh");
        assert!(!mesh.faces().is_empty());

        // A closed path cannot be a trajectory; an open path cannot be a profile; a body is neither.
        let closed = Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(5), millimetres(5)]).expect("ring");
        let ring = session
            .dispatch(
                object_cmds::OBJECT_PATH_CREATE_ID,
                &serde_json::json!({
                    "parent": session.project().root().id(),
                    "name": "Ring",
                    "placement": Placement::IDENTITY,
                    "path": closed,
                }),
            )
            .expect("ring node")
            .created_id()
            .expect("ring id");
        let open =
            Path::polyline(vec![[Length::ZERO, Length::ZERO], [Length::ZERO, millimetres(10)]], false).expect("open");
        let open_path = session
            .dispatch(
                object_cmds::OBJECT_PATH_CREATE_ID,
                &serde_json::json!({
                    "parent": session.project().root().id(),
                    "name": "Open",
                    "placement": Placement::IDENTITY,
                    "path": open,
                }),
            )
            .expect("open node")
            .created_id()
            .expect("open id");
        let body = session
            .dispatch(
                object_cmds::OBJECT_CUBOID_CREATE_ID,
                &serde_json::json!({
                    "parent": session.project().root().id(),
                    "name": "Block",
                    "width": millimetres(5),
                    "depth": millimetres(5),
                    "height": millimetres(5),
                    "placement": Placement::IDENTITY,
                }),
            )
            .expect("cuboid node")
            .created_id()
            .expect("cuboid id");
        let ring2 = session
            .dispatch(
                object_cmds::OBJECT_PATH_CREATE_ID,
                &serde_json::json!({
                    "parent": session.project().root().id(),
                    "name": "Ring 2",
                    "placement": Placement::IDENTITY,
                    "path": closed,
                }),
            )
            .expect("ring 2 node")
            .created_id()
            .expect("ring 2 id");
        let check = |profile: Id, trajectory: Id| {
            SweepPathsPlan::new(session.project(), &ObjectSweepFromPaths { profile, trajectory, name: "x".to_owned() })
                .map(|_| ())
        };
        assert!(check(open_path, ring).unwrap_err().to_string().contains("open"), "an open profile is refused");
        assert!(check(ring, ring).unwrap_err().to_string().contains("different"));
        assert!(check(ring, body).unwrap_err().to_string().contains("drawn path"));
        assert!(check(body, ring).unwrap_err().to_string().contains("drawn path"));
        assert!(check(ring, ring2).unwrap_err().to_string().contains("closed"), "a closed trajectory is refused");
        assert!(check(ring, open_path).is_ok(), "a closed profile with an open path is a valid pair");

        // A trajectory that crosses itself is a named refusal.
        let crossed = Path::polyline(
            vec![
                [Length::ZERO, Length::ZERO],
                [millimetres(10), Length::ZERO],
                [millimetres(10), millimetres(10)],
                [Length::ZERO, millimetres(10)],
                [Length::ZERO, millimetres(-5)],
            ],
            false,
        )
        .expect("a crossing path");
        let cross_node = session
            .dispatch(
                object_cmds::OBJECT_PATH_CREATE_ID,
                &serde_json::json!({
                    "parent": session.project().root().id(),
                    "name": "Crossed",
                    "placement": upright_placement([0.0; 3]),
                    "path": crossed,
                }),
            )
            .expect("cross node")
            .created_id()
            .expect("cross id");
        let crossing = SweepPathsPlan::new(
            session.project(),
            &ObjectSweepFromPaths { profile: ring, trajectory: cross_node, name: "x".to_owned() },
        )
        .expect_err("a crossing guide is refused");
        assert!(crossing.to_string().contains("crosses itself"), "{crossing}");

        // A trajectory with more segments than the 16-station budget is refused by name too.
        let mut points = Vec::new();
        for step in 0..=16 {
            points.push([millimetres(step), Length::ZERO]);
        }
        let long = Path::polyline(points, false).expect("a long path");
        let long_node = session
            .dispatch(
                object_cmds::OBJECT_PATH_CREATE_ID,
                &serde_json::json!({
                    "parent": session.project().root().id(),
                    "name": "Long",
                    "placement": Placement::IDENTITY,
                    "path": long,
                }),
            )
            .expect("long node")
            .created_id()
            .expect("long id");
        let too_long = SweepPathsPlan::new(
            session.project(),
            &ObjectSweepFromPaths { profile: ring, trajectory: long_node, name: "x".to_owned() },
        )
        .expect_err("too many stations is refused");
        assert!(too_long.to_string().contains("stations"), "{too_long}");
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
