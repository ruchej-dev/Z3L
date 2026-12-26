//! Commands for authored scene objects: cameras, lights and the room shell.
//!
//! A camera or a light is a scene object like any other node: it has a parent, a placement, typed
//! properties, selection and undo ([ADR 0036]). The built-in camera and key light are defaults,
//! not nodes, so these commands create or edit authored objects only. A room shell is the scene's
//! own set of boards — walls, floor, ceiling, and the frame and glass of its openings — created
//! without a catalogue board, with render material slots and every shell surface flagged for the camera rule (U211).
//! (U176).
//!
//! [ADR 0036]: ../docs/decisions/0036-cameras-and-lights-are-scene-objects.md

use geom::{DMat3, DQuat, DVec3};
use materials::{ROOM_CEILING, ROOM_FLOOR, ROOM_FRAME, ROOM_GLASS, ROOM_WALL};
use model::{
    Appearance, AreaShape, Boolean, BooleanOp, BooleanTool, CameraLens, CameraLook, CameraProjection, CameraSize,
    Constructive, Environment, Extrude, Feature, Id, IesProfile, LightDraft, LightKind, LightNode, LightSize,
    LightSpec, MaterialRef, ObjectDraft, Path as ModelPath, Placement, Project, ProjectError, ToolBody,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use units::{Degrees, Length};

use crate::commands::{CommandError, CommandOutcome, CommandSpec, Deps};
use crate::node_cmds::{parse, validate_name};
use crate::session::Session;
use text::Message;

/// Stable id of the camera creation command.
pub const CAMERA_CREATE_ID: &str = "camera.create";

/// User-facing label of the camera creation command.
pub const CAMERA_CREATE_LABEL: Message = Message::CmdCreateCamera;

/// Parameters for `camera.create`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CameraCreate {
    /// Id of the container that receives the new camera.
    pub parent: Id,
    /// User-visible name; it must contain a non-whitespace character.
    pub name: String,
    /// Placement relative to the parent container.
    pub placement: Placement,
    /// Projection parameters, validated on the way in.
    pub projection: CameraProjection,
    /// World point the camera is aimed at, in micrometres; when present the placement keeps its
    /// translation as the eye and takes the rotation whose local `-Z` points at this point (U177).
    /// When absent the camera takes the default level photographic aim (U212).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look_at: Option<[Length; 3]>,
}

/// The `camera.create` command.
pub(crate) const CAMERA_CREATE: CommandSpec =
    CommandSpec::new::<CameraCreate>(CAMERA_CREATE_ID, CAMERA_CREATE_LABEL, camera_create_enabled, camera_create_run);

fn camera_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<CameraCreate>(params, CAMERA_CREATE_ID) else {
        return false;
    };
    session.project().is_container(params.parent)
        && !params.name.trim().is_empty()
        && params.projection.is_valid()
        && aimed_placement(session.project(), params.parent, params.placement, params.look_at, CAMERA_CREATE_ID).is_ok()
}

fn camera_create_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<CameraCreate>(params, CAMERA_CREATE_ID)?;
    validate_name(&params.name, CAMERA_CREATE_ID)?;
    let placement = aimed_placement(project, params.parent, params.placement, params.look_at, CAMERA_CREATE_ID)?;
    let id = project.add_camera(params.parent, params.name, placement, params.projection)?;
    Ok(CommandOutcome::created(id))
}

/// Stable id of the light creation command.
pub const LIGHT_CREATE_ID: &str = "light.create";

/// User-facing label of the light creation command.
pub const LIGHT_CREATE_LABEL: Message = Message::CmdCreateLight;

/// Parameters for `light.create`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LightCreate {
    /// Id of the container that receives the new light.
    pub parent: Id,
    /// User-visible name; it must contain a non-whitespace character.
    pub name: String,
    /// Placement relative to the parent container.
    pub placement: Placement,
    /// Directional sun, point light, rectangular emitter or spot.
    pub kind: LightKind,
    /// Linear RGB colour, each component inside `0.0..=1.0`.
    pub color: [f32; 3],
    /// A sun's strength in W/m², or a point, area or spot light's radiant power in watts.
    pub intensity: f32,
    /// The face of a rectangular emitter; the kinds without a face carry the default and ignore it.
    pub size: LightSize,
    /// Blackbody temperature in kelvin, 1700..=25000; read when `use_temperature` is on.
    #[serde(default = "default_light_temperature")]
    pub temperature: f32,
    /// Whether the light emits its temperature's colour instead of its RGB colour.
    #[serde(default)]
    pub use_temperature: bool,
    /// Exposure trim in stops, -10..=10.
    #[serde(default)]
    pub exposure: f32,
    /// Whether the light casts shadows.
    #[serde(default = "default_true")]
    pub cast_shadow: bool,
    /// Scale on the diffuse lobe, 0..=1.
    #[serde(default = "default_one")]
    pub diffuse_factor: f32,
    /// Scale on the specular lobe, 0..=1.
    #[serde(default = "default_one")]
    pub specular_factor: f32,
    /// Scale on the volume-scattering lobe, 0..=1.
    #[serde(default = "default_one")]
    pub volume_factor: f32,
    /// Whether the light contributes to dust/volume scattering; off keeps surface lighting.
    #[serde(default = "default_true")]
    pub volume_scatter: bool,
    /// A sun's angular diameter in degrees, 0..=180; a new sun starts at 0.526 degrees.
    #[serde(default = "default_creation_angle")]
    pub angle: Degrees,
    /// A point or spot light's emitting radius; a new lamp starts at 250 mm.
    #[serde(default = "default_creation_radius")]
    pub radius: Length,
    /// A spot's full cone angle in degrees, 1..=180.
    #[serde(default = "default_spot_size")]
    pub spot_size: Degrees,
    /// A spot's cone edge blend, 0..=1.
    #[serde(default = "default_spot_blend")]
    pub spot_blend: f32,
    /// An area light's face shape.
    #[serde(default)]
    pub area_shape: AreaShape,
    /// An area light's spread in degrees, 0..=180.
    #[serde(default = "default_spread")]
    pub spread: Degrees,
    /// Whether an area light normalises its power by its face area.
    #[serde(default)]
    pub normalize: bool,
    /// Whether an area light is a manual portal.
    #[serde(default)]
    pub portal: bool,
    /// World point the light is aimed at, in micrometres; when present the placement keeps its
    /// translation as the eye and takes the rotation whose local `-Z` points at this point (U177).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look_at: Option<[Length; 3]>,
}

fn default_light_temperature() -> f32 {
    LightNode::DEFAULT_TEMPERATURE
}

fn default_true() -> bool {
    true
}

fn default_one() -> f32 {
    1.0
}

fn default_creation_angle() -> Degrees {
    LightNode::CREATION_ANGLE
}

fn default_creation_radius() -> Length {
    LightNode::CREATION_RADIUS
}

fn default_spot_size() -> Degrees {
    LightNode::DEFAULT_SPOT_SIZE
}

fn default_spot_blend() -> f32 {
    LightNode::DEFAULT_SPOT_BLEND
}

fn default_spread() -> Degrees {
    LightNode::DEFAULT_SPREAD
}

/// The spec a `light.create` request describes.
impl LightCreate {
    /// The validated light spec this creation request names.
    pub const fn spec(&self) -> LightSpec {
        LightSpec {
            kind: self.kind,
            color: self.color,
            intensity: self.intensity,
            size: self.size,
            temperature: self.temperature,
            use_temperature: self.use_temperature,
            exposure: self.exposure,
            cast_shadow: self.cast_shadow,
            diffuse_factor: self.diffuse_factor,
            specular_factor: self.specular_factor,
            volume_factor: self.volume_factor,
            volume_scatter: self.volume_scatter,
            angle: self.angle,
            radius: self.radius,
            spot_size: self.spot_size,
            spot_blend: self.spot_blend,
            area_shape: self.area_shape,
            spread: self.spread,
            normalize: self.normalize,
            portal: self.portal,
        }
    }
}

/// The `light.create` command.
pub(crate) const LIGHT_CREATE: CommandSpec =
    CommandSpec::new::<LightCreate>(LIGHT_CREATE_ID, LIGHT_CREATE_LABEL, light_create_enabled, light_create_run);

fn light_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<LightCreate>(params, LIGHT_CREATE_ID) else {
        return false;
    };
    session.project().is_container(params.parent)
        && !params.name.trim().is_empty()
        && params.spec().validate().is_ok()
        && aimed_placement(session.project(), params.parent, params.placement, params.look_at, LIGHT_CREATE_ID).is_ok()
}

fn light_create_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<LightCreate>(params, LIGHT_CREATE_ID)?;
    validate_name(&params.name, LIGHT_CREATE_ID)?;
    let spec = params.spec();
    if let Err(error) = spec.validate() {
        return Err(CommandError::InvalidParams { command: LIGHT_CREATE_ID, message: error.to_string() });
    }
    let placement = aimed_placement(project, params.parent, params.placement, params.look_at, LIGHT_CREATE_ID)?;
    let id = project.add_light(params.parent, params.name, placement, spec)?;
    Ok(CommandOutcome::created(id))
}

/// The world point a target of micrometre lengths names.
fn target_point(target: [Length; 3]) -> DVec3 {
    let [x, y, z] = target;
    DVec3::new(x.millimetres_f64(), y.millimetres_f64(), z.millimetres_f64())
}

/// The default aim of a newly created camera.
///
/// A camera looks along local `-Z` with local `+Y` up, so an identity placement looks straight down
/// at the floor. The default aim turns that rest pose about the right axis to look along world
/// `+Y` pitched 20 degrees down: local `-Z` runs along `(0, cos 20°, -sin 20°)`, local `+Y` stays
/// near world `+Z`, and local `+X` stays world `+X`, so the horizon is level and the camera is not
/// banked about its lens axis. A fresh camera at eye height thus frames a 2000 by 1600 millimetre
/// kitchen photographically instead of pointing at the floor (U212).
fn camera_default_aim() -> DQuat {
    let pitch = std::f64::consts::FRAC_PI_2 - 20.0_f64.to_radians();
    DQuat::from_axis_angle(DVec3::X, pitch)
}

/// The world rotation that aims local `-Z` from `eye` at `target`, refusing a target on the eye.
///
/// Both a camera and a light use this one convention: a camera looks and a light emits along local
/// `-Z` (U177).
fn aim_rotation(eye: DVec3, target: [Length; 3], command: &'static str, field: &str) -> Result<DQuat, CommandError> {
    let point = target_point(target);
    if (point - eye).length_squared() <= 1.0e-12 {
        return Err(CommandError::InvalidParams {
            command,
            message: format!(
                "`{field}` names the eye itself, so there is no direction to aim along; aim at another point"
            ),
        });
    }
    Placement::looking_at(eye, point)
        .map(|aimed| aimed.rotation())
        .map_err(|error| CommandError::InvalidParams { command, message: format!("`{field}`: {error}") })
}

/// The placement a create command stores: as given, or — with `look_at` — the same eye in the
/// parent frame carrying the rotation aimed at a world target (U177). A camera created without a
/// target also takes [`camera_default_aim`] in its own frame, so a fresh camera frames the scene
/// photographically instead of looking straight down (U212).
fn aimed_placement(
    project: &Project,
    parent: Id,
    placement: Placement,
    look_at: Option<[Length; 3]>,
    command: &'static str,
) -> Result<Placement, CommandError> {
    let Some(target) = look_at else {
        if command == CAMERA_CREATE_ID {
            return Placement::new(placement.translation(), placement.rotation() * camera_default_aim())
                .map_err(|error| CommandError::InvalidParams { command, message: error.to_string() });
        }
        return Ok(placement);
    };
    let parent_world = project.world_placement(parent).ok_or(ProjectError::NodeNotFound { id: parent })?;
    let eye = parent_world.transform_point(placement.translation());
    let world = aim_rotation(eye, target, command, "look_at")?;
    let local = parent_world.rotation().conjugate() * world;
    Placement::new(placement.translation(), local)
        .map_err(|error| CommandError::InvalidParams { command, message: error.to_string() })
}

/// The placement an existing camera or light takes when aimed at a world `target` (U177).
fn aimed_in_place(
    project: &Project,
    node: Id,
    target: [Length; 3],
    command: &'static str,
) -> Result<Placement, CommandError> {
    let Some(existing) = project.node(node) else {
        return Err(ProjectError::NodeNotFound { id: node }.into());
    };
    let parent = project.parent_of(node).ok_or(ProjectError::NodeNotFound { id: node })?;
    let parent_world = project.world_placement(parent).ok_or(ProjectError::NodeNotFound { id: parent })?;
    let eye = project.world_placement(node).ok_or(ProjectError::NodeNotFound { id: node })?.translation();
    let world = aim_rotation(eye, target, command, "target")?;
    let local = parent_world.rotation().conjugate() * world;
    Placement::new(existing.placement().translation(), local)
        .map_err(|error| CommandError::InvalidParams { command, message: error.to_string() })
}

/// Stable id of the camera aiming command.
pub const CAMERA_AIM_SET_ID: &str = "camera.aim.set";

/// User-facing label of the camera aiming command.
pub const CAMERA_AIM_SET_LABEL: Message = Message::CmdSetCameraAim;

/// Parameters for `camera.aim.set`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CameraAimSet {
    /// The camera to re-aim.
    pub camera: Id,
    /// World point the camera looks at, in micrometres.
    pub target: [Length; 3],
}

/// The `camera.aim.set` command.
pub(crate) const CAMERA_AIM_SET: CommandSpec = CommandSpec::new::<CameraAimSet>(
    CAMERA_AIM_SET_ID,
    CAMERA_AIM_SET_LABEL,
    camera_aim_set_enabled,
    camera_aim_set_run,
);

fn camera_aim_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<CameraAimSet>(params, CAMERA_AIM_SET_ID) else {
        return false;
    };
    session.project().camera(params.camera).is_some()
        && aimed_in_place(session.project(), params.camera, params.target, CAMERA_AIM_SET_ID).is_ok()
}

fn camera_aim_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<CameraAimSet>(params, CAMERA_AIM_SET_ID)?;
    if project.camera(params.camera).is_none() {
        return Err(ProjectError::CameraNotFound { id: params.camera }.into());
    }
    let aimed = aimed_in_place(project, params.camera, params.target, CAMERA_AIM_SET_ID)?;
    project.set_node_placement(params.camera, aimed)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the light aiming command.
pub const LIGHT_AIM_SET_ID: &str = "light.aim.set";

/// User-facing label of the light aiming command.
pub const LIGHT_AIM_SET_LABEL: Message = Message::CmdSetLightAim;

/// Parameters for `light.aim.set`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LightAimSet {
    /// The light to re-aim.
    pub light: Id,
    /// World point the light emits towards, in micrometres.
    pub target: [Length; 3],
}

/// The `light.aim.set` command.
pub(crate) const LIGHT_AIM_SET: CommandSpec =
    CommandSpec::new::<LightAimSet>(LIGHT_AIM_SET_ID, LIGHT_AIM_SET_LABEL, light_aim_set_enabled, light_aim_set_run);

fn light_aim_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<LightAimSet>(params, LIGHT_AIM_SET_ID) else {
        return false;
    };
    session.project().light(params.light).is_some()
        && aimed_in_place(session.project(), params.light, params.target, LIGHT_AIM_SET_ID).is_ok()
}

fn light_aim_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<LightAimSet>(params, LIGHT_AIM_SET_ID)?;
    if project.light(params.light).is_none() {
        return Err(ProjectError::LightNotFound { id: params.light }.into());
    }
    let aimed = aimed_in_place(project, params.light, params.target, LIGHT_AIM_SET_ID)?;
    project.set_node_placement(params.light, aimed)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the light rig preset command.
pub const LIGHT_RIG_CREATE_ID: &str = "light.rig.create";

/// User-facing label of the light rig preset command.
pub const LIGHT_RIG_CREATE_LABEL: Message = Message::CmdCreateLightRig;

/// The named light rigs a caller may stage (U177).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LightRigPreset {
    /// The room rig: a key sun, a window area light, a fill area light, a warm ceiling point and a
    /// warm pendant point around a centre.
    Room,
}

/// Parameters for `light.rig.create`.
///
/// The rig is staged around `centre` (a world point, the origin when absent) with bounded default
/// positions, colours, powers and sizes: Key sun (sun, 2.5), Window (area, 40 W, 1200 x 1400 mm,
/// 0.90/0.95/1.0), Fill (area, 20 W, 1000 x 1000 mm, 1.0/0.98/0.95), Ceiling (point, 60 W,
/// 1.0/0.82/0.64) and Pendant (point, 40 W, 1.0/0.78/0.56). One call creates the whole rig in one
/// revision and one undo entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LightRigCreate {
    /// Container that receives the rig's lights.
    pub parent: Id,
    /// Which named rig to stage.
    pub preset: LightRigPreset,
    /// World point the rig is staged around, in micrometres; absent is the origin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub centre: Option<[Length; 3]>,
}

/// The `light.rig.create` command.
pub(crate) const LIGHT_RIG_CREATE: CommandSpec = CommandSpec::new::<LightRigCreate>(
    LIGHT_RIG_CREATE_ID,
    LIGHT_RIG_CREATE_LABEL,
    light_rig_create_enabled,
    light_rig_create_run,
);

fn light_rig_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<LightRigCreate>(params, LIGHT_RIG_CREATE_ID) else {
        return false;
    };
    session.project().is_container(params.parent) && rig_drafts(session.project(), &params).is_ok()
}

fn light_rig_create_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<LightRigCreate>(params, LIGHT_RIG_CREATE_ID)?;
    if !project.is_container(params.parent) {
        return Err(ProjectError::ContainerNotFound { id: params.parent }.into());
    }
    let drafts = rig_drafts(project, &params)?;
    let lights = project.add_lights(params.parent, &drafts)?;
    Ok(lights.first().copied().map_or(CommandOutcome::changed(), CommandOutcome::created))
}

/// A light name that no sibling or earlier draft of the same rig holds.
fn unique_light_name(taken: &mut Vec<String>, base: &str) -> String {
    if !taken.iter().any(|name| name == base) {
        taken.push(base.to_owned());
        return base.to_owned();
    }
    let bound = taken.len().saturating_add(2);
    for number in 2..=bound {
        let candidate = format!("{base} {number}");
        if !taken.contains(&candidate) {
            taken.push(candidate.clone());
            return candidate;
        }
    }
    base.to_owned()
}

/// The bounded default lights a preset rig stages around its centre, as drafts (U177).
fn rig_drafts(project: &Project, params: &LightRigCreate) -> Result<Vec<LightDraft>, CommandError> {
    let invalid = |message: String| CommandError::InvalidParams { command: LIGHT_RIG_CREATE_ID, message };
    let centre_lengths = params.centre.unwrap_or([Length::ZERO; 3]);
    let limit = model::MAX_CONTOUR_COORDINATE.micrometres();
    if centre_lengths.iter().any(|length| length.micrometres().unsigned_abs() > limit.unsigned_abs()) {
        return Err(invalid(format!("`centre` must lie within {limit} micrometres of the origin")));
    }
    let centre = target_point(centre_lengths);
    let parent_world =
        project.world_placement(params.parent).ok_or_else(|| invalid("the parent is not the document".to_owned()))?;
    let parent_inverse = parent_world.inverse().map_err(|error| invalid(error.to_string()))?;
    let place = |offset: [f64; 3], target: Option<DVec3>| -> Result<Placement, CommandError> {
        let eye = centre + DVec3::new(offset[0], offset[1], offset[2]);
        let rotation = match target {
            Some(point) => Placement::looking_at(eye, point)
                .map(|aimed| aimed.rotation())
                .map_err(|error| invalid(error.to_string()))?,
            None => DQuat::IDENTITY,
        };
        let world = Placement::new(eye, rotation).map_err(|error| invalid(error.to_string()))?;
        Placement::compose(parent_inverse, world).map_err(|error| invalid(error.to_string()))
    };
    let size = |width: i64, height: i64| {
        LightSize::new(
            Length::from_micrometres(width.saturating_mul(1_000)),
            Length::from_micrometres(height.saturating_mul(1_000)),
        )
        .map_err(|error| invalid(error.to_string()))
    };
    let mut taken: Vec<String> = project
        .container(params.parent)
        .map(|container| container.children().iter().map(|child| child.name().to_owned()).collect())
        .unwrap_or_default();
    let mut drafts = Vec::with_capacity(5);
    let mut push = |base: &str, placement: Placement, spec: LightSpec| {
        drafts.push(LightDraft { name: unique_light_name(&mut taken, base), placement, spec });
    };
    match params.preset {
        LightRigPreset::Room => {
            push("Key sun", place([1_500.0, 2_000.0, 2_200.0], Some(centre))?, LightSpec::sun([1.0, 0.96, 0.90], 2.5));
            push(
                "Window",
                place([-2_200.0, 500.0, 800.0], Some(centre))?,
                LightSpec::area([0.90, 0.95, 1.0], 40.0, size(1_200, 1_400)?),
            );
            push(
                "Fill",
                place([2_200.0, -1_200.0, 900.0], Some(centre))?,
                LightSpec::area([1.0, 0.98, 0.95], 20.0, size(1_000, 1_000)?),
            );
            push("Ceiling", place([0.0, 0.0, 1_400.0], None)?, LightSpec::point([1.0, 0.82, 0.64], 60.0));
            push("Pendant", place([0.0, 300.0, 900.0], None)?, LightSpec::point([1.0, 0.78, 0.56], 40.0));
        }
    }
    Ok(drafts)
}

/// Stable id of the active-camera command.
pub const SCENE_ACTIVE_CAMERA_SET_ID: &str = "scene.active_camera.set";

/// User-facing label of the active-camera command.
pub const SCENE_ACTIVE_CAMERA_SET_LABEL: Message = Message::CmdSetActiveCamera;

/// Parameters for `scene.active_camera.set`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SceneActiveCameraSet {
    /// The camera to render from, or `None` for the built-in camera.
    pub camera: Option<Id>,
}

/// The `scene.active_camera.set` command.
pub(crate) const SCENE_ACTIVE_CAMERA_SET: CommandSpec = CommandSpec::new::<SceneActiveCameraSet>(
    SCENE_ACTIVE_CAMERA_SET_ID,
    SCENE_ACTIVE_CAMERA_SET_LABEL,
    scene_active_camera_set_enabled,
    scene_active_camera_set_run,
);

fn scene_active_camera_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<SceneActiveCameraSet>(params, SCENE_ACTIVE_CAMERA_SET_ID) else {
        return false;
    };
    match params.camera {
        Some(id) => session.project().camera(id).is_some(),
        None => true,
    }
}

fn scene_active_camera_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<SceneActiveCameraSet>(params, SCENE_ACTIVE_CAMERA_SET_ID)?;
    project.set_active_camera(params.camera)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the camera lens command.
pub const CAMERA_LENS_SET_ID: &str = "camera.lens.set";

/// User-facing label of the camera lens command.
pub const CAMERA_LENS_SET_LABEL: Message = Message::CmdSetCameraLens;

/// Parameters for `camera.lens.set`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CameraLensSet {
    /// The camera whose lens changes.
    pub camera: Id,
    /// The aperture radius, the focus distance and the film height, validated on the way in.
    pub lens: CameraLens,
}

/// The `camera.lens.set` command.
pub(crate) const CAMERA_LENS_SET: CommandSpec = CommandSpec::new::<CameraLensSet>(
    CAMERA_LENS_SET_ID,
    CAMERA_LENS_SET_LABEL,
    camera_lens_set_enabled,
    camera_lens_set_run,
);

fn camera_lens_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<CameraLensSet>(params, CAMERA_LENS_SET_ID) else {
        return false;
    };
    session.project().camera(params.camera).is_some() && lens_is_valid(params.lens)
}

fn camera_lens_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<CameraLensSet>(params, CAMERA_LENS_SET_ID)?;
    if !lens_is_valid(params.lens) {
        return Err(CommandError::InvalidParams {
            command: CAMERA_LENS_SET_ID,
            message: "an aperture of 0 to 500 mm of radius, a focus of 1 mm to 1 km and a film height of 1 to 1000 mm"
                .to_owned(),
        });
    }
    project.set_camera_lens(params.camera, params.lens)?;
    Ok(CommandOutcome::changed())
}

/// Whether a lens is inside its ranges, which the document checks again.
fn lens_is_valid(lens: CameraLens) -> bool {
    let aperture = lens.aperture().micrometres();
    let focus = lens.focus().micrometres();
    let sensor = lens.sensor_height().micrometres();
    (0..=500_000).contains(&aperture)
        && (1_000..=1_000_000_000).contains(&focus)
        && (1_000..=1_000_000).contains(&sensor)
}

/// Stable id of the camera look command.
pub const CAMERA_LOOK_SET_ID: &str = "camera.look.set";

/// User-facing label of the camera look command.
pub const CAMERA_LOOK_SET_LABEL: Message = Message::CmdSetCameraLook;

/// Parameters for `camera.look.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CameraLookSet {
    /// The camera whose look changes.
    pub camera: Id,
    /// The physical look profile, validated on the way in.
    pub look: CameraLook,
}

/// The `camera.look.set` command.
pub(crate) const CAMERA_LOOK_SET: CommandSpec = CommandSpec::new::<CameraLookSet>(
    CAMERA_LOOK_SET_ID,
    CAMERA_LOOK_SET_LABEL,
    camera_look_set_enabled,
    camera_look_set_run,
);

fn camera_look_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<CameraLookSet>(params, CAMERA_LOOK_SET_ID) else {
        return false;
    };
    session.project().camera(params.camera).is_some() && params.look.is_valid()
}

fn camera_look_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<CameraLookSet>(params, CAMERA_LOOK_SET_ID)?;
    if !params.look.is_valid() {
        return Err(CommandError::InvalidParams {
            command: CAMERA_LOOK_SET_ID,
            message: "a camera look is outside its accepted range".to_owned(),
        });
    }
    project.set_camera_look(params.camera, Some(params.look))?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the camera look clear command.
pub const CAMERA_LOOK_CLEAR_ID: &str = "camera.look.clear";

/// User-facing label of the camera look clear command.
pub const CAMERA_LOOK_CLEAR_LABEL: Message = Message::CmdClearCameraLook;

/// Parameters for `camera.look.clear`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CameraLookClear {
    /// The camera whose look is cleared.
    pub camera: Id,
}

/// The `camera.look.clear` command.
pub(crate) const CAMERA_LOOK_CLEAR: CommandSpec = CommandSpec::new::<CameraLookClear>(
    CAMERA_LOOK_CLEAR_ID,
    CAMERA_LOOK_CLEAR_LABEL,
    camera_look_clear_enabled,
    camera_look_clear_run,
);

fn camera_look_clear_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<CameraLookClear>(params, CAMERA_LOOK_CLEAR_ID) else {
        return false;
    };
    session.project().camera(params.camera).is_some()
}

fn camera_look_clear_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<CameraLookClear>(params, CAMERA_LOOK_CLEAR_ID)?;
    project.set_camera_look(params.camera, None)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the camera frame-size command.
pub const CAMERA_SIZE_SET_ID: &str = "camera.size.set";

/// User-facing label of the camera frame-size command.
pub const CAMERA_SIZE_SET_LABEL: Message = Message::CmdSetCameraSize;

/// Parameters for `camera.size.set`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CameraSizeSet {
    /// The camera whose frame changes.
    pub camera: Id,
    /// The frame's width and height in pixels, validated on the way in.
    pub size: CameraSize,
}

/// The `camera.size.set` command.
pub(crate) const CAMERA_SIZE_SET: CommandSpec = CommandSpec::new::<CameraSizeSet>(
    CAMERA_SIZE_SET_ID,
    CAMERA_SIZE_SET_LABEL,
    camera_size_set_enabled,
    camera_size_set_run,
);

fn camera_size_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<CameraSizeSet>(params, CAMERA_SIZE_SET_ID) else {
        return false;
    };
    session.project().camera(params.camera).is_some() && params.size.is_valid()
}

fn camera_size_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<CameraSizeSet>(params, CAMERA_SIZE_SET_ID)?;
    if !params.size.is_valid() {
        return Err(CommandError::InvalidParams {
            command: CAMERA_SIZE_SET_ID,
            message: "a frame takes sides of 16 to 8192 pixels and at most 16 megapixels".to_owned(),
        });
    }
    project.set_camera_size(params.camera, params.size)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the camera projection command.
pub const CAMERA_PROJECTION_SET_ID: &str = "camera.projection.set";

/// User-facing label of the camera projection command.
pub const CAMERA_PROJECTION_SET_LABEL: Message = Message::CmdSetCameraProjection;

/// Parameters for `camera.projection.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CameraProjectionSet {
    /// The camera whose projection changes.
    pub camera: Id,
    /// The new projection, validated on the way in.
    pub projection: CameraProjection,
}

/// The `camera.projection.set` command.
pub(crate) const CAMERA_PROJECTION_SET: CommandSpec = CommandSpec::new::<CameraProjectionSet>(
    CAMERA_PROJECTION_SET_ID,
    CAMERA_PROJECTION_SET_LABEL,
    camera_projection_set_enabled,
    camera_projection_set_run,
);

fn camera_projection_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<CameraProjectionSet>(params, CAMERA_PROJECTION_SET_ID) else {
        return false;
    };
    session.project().camera(params.camera).is_some() && params.projection.is_valid()
}

fn camera_projection_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<CameraProjectionSet>(params, CAMERA_PROJECTION_SET_ID)?;
    project.set_camera_projection(params.camera, params.projection)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the scene environment command.
pub const SCENE_ENVIRONMENT_SET_ID: &str = "scene.environment.set";

/// User-facing label of the scene environment command.
pub const SCENE_ENVIRONMENT_SET_LABEL: Message = Message::CmdSetSceneEnvironment;

/// Parameters for `scene.environment.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SceneEnvironmentSet {
    /// None, an equirectangular HDRI picture or a physical sky, validated on the way in.
    pub environment: Environment,
}

/// The `scene.environment.set` command.
pub(crate) const SCENE_ENVIRONMENT_SET: CommandSpec = CommandSpec::new::<SceneEnvironmentSet>(
    SCENE_ENVIRONMENT_SET_ID,
    SCENE_ENVIRONMENT_SET_LABEL,
    scene_environment_set_enabled,
    scene_environment_set_run,
);

fn scene_environment_set_enabled(_session: &Session, params: &Value) -> bool {
    parse::<SceneEnvironmentSet>(params, SCENE_ENVIRONMENT_SET_ID)
        .is_ok_and(|params| params.environment.validate().is_ok())
}

fn scene_environment_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<SceneEnvironmentSet>(params, SCENE_ENVIRONMENT_SET_ID)?;
    params.environment.validate().map_err(|error| CommandError::InvalidParams {
        command: SCENE_ENVIRONMENT_SET_ID,
        message: error.to_string(),
    })?;
    project.set_environment(params.environment)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the light photometry command.
pub const LIGHT_IES_SET_ID: &str = "light.ies.set";

/// User-facing label of the light photometry command.
pub const LIGHT_IES_SET_LABEL: Message = Message::CmdSetLightIes;

/// Parameters for `light.ies.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LightIesSet {
    /// The light whose photometric profile changes.
    pub light: Id,
    /// The IESNA type C profile, or `null` to clear it.
    pub ies: Option<IesProfile>,
}

/// The `light.ies.set` command.
pub(crate) const LIGHT_IES_SET: CommandSpec =
    CommandSpec::new::<LightIesSet>(LIGHT_IES_SET_ID, LIGHT_IES_SET_LABEL, light_ies_set_enabled, light_ies_set_run);

fn light_ies_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<LightIesSet>(params, LIGHT_IES_SET_ID) else {
        return false;
    };
    session.project().light(params.light).is_some()
        && params.ies.as_ref().is_none_or(|profile| profile.validate().is_ok())
}

fn light_ies_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<LightIesSet>(params, LIGHT_IES_SET_ID)?;
    if let Some(profile) = &params.ies {
        profile
            .validate()
            .map_err(|error| CommandError::InvalidParams { command: LIGHT_IES_SET_ID, message: error.to_string() })?;
    }
    project.set_light_ies(params.light, params.ies.clone())?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the light parameter command.
pub const LIGHT_PARAMS_SET_ID: &str = "light.params.set";

/// User-facing label of the light parameter command.
pub const LIGHT_PARAMS_SET_LABEL: Message = Message::CmdSetLightParameters;

/// Parameters for `light.params.set`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LightParamsSet {
    /// The light whose parameters change.
    pub light: Id,
    /// Directional sun, point light, rectangular emitter or spot.
    pub kind: LightKind,
    /// Linear RGB colour, each component inside `0.0..=1.0`.
    pub color: [f32; 3],
    /// A sun's strength in W/m², or a point, area or spot light's radiant power in watts.
    pub intensity: f32,
    /// The face of a rectangular emitter; the kinds without a face carry the default and ignore it.
    pub size: LightSize,
    /// Blackbody temperature in kelvin, 1700..=25000; read when `use_temperature` is on.
    #[serde(default = "default_light_temperature")]
    pub temperature: f32,
    /// Whether the light emits its temperature's colour instead of its RGB colour.
    #[serde(default)]
    pub use_temperature: bool,
    /// Exposure trim in stops, -10..=10.
    #[serde(default)]
    pub exposure: f32,
    /// Whether the light casts shadows.
    #[serde(default = "default_true")]
    pub cast_shadow: bool,
    /// Scale on the diffuse lobe, 0..=1.
    #[serde(default = "default_one")]
    pub diffuse_factor: f32,
    /// Scale on the specular lobe, 0..=1.
    #[serde(default = "default_one")]
    pub specular_factor: f32,
    /// Scale on the volume-scattering lobe, 0..=1.
    #[serde(default = "default_one")]
    pub volume_factor: f32,
    /// Whether the light contributes to dust/volume scattering; off keeps surface lighting.
    #[serde(default = "default_true")]
    pub volume_scatter: bool,
    /// A sun's angular diameter in degrees, 0..=180; zero is today's exact delta sun.
    #[serde(default)]
    pub angle: Degrees,
    /// A point or spot light's emitting radius; zero is today's exact delta lamp.
    #[serde(default)]
    pub radius: Length,
    /// A spot's full cone angle in degrees, 1..=180.
    #[serde(default = "default_spot_size")]
    pub spot_size: Degrees,
    /// A spot's cone edge blend, 0..=1.
    #[serde(default = "default_spot_blend")]
    pub spot_blend: f32,
    /// An area light's face shape.
    #[serde(default)]
    pub area_shape: AreaShape,
    /// An area light's spread in degrees, 0..=180.
    #[serde(default = "default_spread")]
    pub spread: Degrees,
    /// Whether an area light normalises its power by its face area.
    #[serde(default)]
    pub normalize: bool,
    /// Whether an area light is a manual portal.
    #[serde(default)]
    pub portal: bool,
}

impl LightParamsSet {
    /// The validated light spec this parameter request names.
    pub const fn spec(&self) -> LightSpec {
        LightSpec {
            kind: self.kind,
            color: self.color,
            intensity: self.intensity,
            size: self.size,
            temperature: self.temperature,
            use_temperature: self.use_temperature,
            exposure: self.exposure,
            cast_shadow: self.cast_shadow,
            diffuse_factor: self.diffuse_factor,
            specular_factor: self.specular_factor,
            volume_factor: self.volume_factor,
            volume_scatter: self.volume_scatter,
            angle: self.angle,
            radius: self.radius,
            spot_size: self.spot_size,
            spot_blend: self.spot_blend,
            area_shape: self.area_shape,
            spread: self.spread,
            normalize: self.normalize,
            portal: self.portal,
        }
    }
}

/// The `light.params.set` command.
pub(crate) const LIGHT_PARAMS_SET: CommandSpec = CommandSpec::new::<LightParamsSet>(
    LIGHT_PARAMS_SET_ID,
    LIGHT_PARAMS_SET_LABEL,
    light_params_set_enabled,
    light_params_set_run,
);

fn light_params_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<LightParamsSet>(params, LIGHT_PARAMS_SET_ID) else {
        return false;
    };
    session.project().light(params.light).is_some() && params.spec().validate().is_ok()
}

fn light_params_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<LightParamsSet>(params, LIGHT_PARAMS_SET_ID)?;
    let spec = params.spec();
    if let Err(error) = spec.validate() {
        return Err(CommandError::InvalidParams { command: LIGHT_PARAMS_SET_ID, message: error.to_string() });
    }
    project.set_light_params(params.light, spec)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the room shell creation command.
pub const SCENE_ROOM_CREATE_ID: &str = "scene.room.create";

/// User-facing label of the room shell creation command.
pub const SCENE_ROOM_CREATE_LABEL: Message = Message::CmdCreateRoom;

/// Which side of a room box a wall stands on.
///
/// The words name the sides of the box in the parent frame: `left` is `-X`, `right` is `+X`,
/// `back` is `-Y` and `front` is `+Y`. A wall's local `+Z`, its outer side for the saved cutaway
/// flag (U175), points away from the room on every side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoomSide {
    /// The `-X` wall.
    Left,
    /// The `+X` wall.
    Right,
    /// The `-Y` wall.
    Back,
    /// The `+Y` wall.
    Front,
}

impl RoomSide {
    /// Every side, in the order a refusal and a help text list them.
    pub const ALL: [Self; 4] = [Self::Left, Self::Right, Self::Back, Self::Front];

    /// The word the wire form and a refusal print.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Back => "back",
            Self::Front => "front",
        }
    }
}

/// The box a room shell fills, in the parent container's frame, in micrometres.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoomBounds {
    /// Minimum corner.
    pub min: [Length; 3],
    /// Maximum corner.
    pub max: [Length; 3],
}

/// One rectangular opening in a room wall.
///
/// `across` is the horizontal offset from the room's minimum corner along the wall's horizontal
/// axis — X for the back and front walls, Y for the left and right walls — and `sill` is the
/// height of the opening's bottom above the floor's top face. The frame, when present, is a ring
/// of jamb, sill and head bars of that face width, as deep as the wall; the glass, when present,
/// sits centred in the wall thickness inside the frame's inner opening (or the opening itself),
/// so neither shares a plane with a wall face.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoomOpening {
    /// The wall the opening stands in.
    pub side: RoomSide,
    /// Horizontal offset from the room's minimum corner along the wall's horizontal axis.
    pub across: Length,
    /// Width of the opening along that axis, in micrometres.
    pub width: Length,
    /// Height of the opening's bottom above the floor's top face, in micrometres.
    pub sill: Length,
    /// Height of the opening, in micrometres.
    pub height: Length,
    /// Face width of the jamb, sill and head bars, in micrometres; `None` for no frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<Length>,
    /// Thickness of the glass pane, in micrometres; `None` for no glass.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glass: Option<Length>,
}

/// Parameters for `scene.room.create`.
///
/// One command builds a room group: the floor, the ceiling and four walls of `wall_thickness` as
/// constructive extrusion bodies, with each opening cut out of its wall by a boolean difference
/// step against an opening box, plus the openings' frame bars and glass as bodies of their own.
/// Every piece is an object with no catalogue material and a render material slot filled from the
/// standard library's room records, so a scene with an empty catalogue still builds a painted
/// room; every shell surface — walls, floor, ceiling, frame bars and glass — carries the saved
/// cutaway flag, so the viewport hides the shell from outside while light stays solid (U211).
/// The whole shell is one revision and one undo entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SceneRoomCreate {
    /// Container that receives the new room group.
    pub parent: Id,
    /// Name of the room group; every piece is named after it.
    pub name: String,
    /// The room box in the parent frame.
    pub bounds: RoomBounds,
    /// Thickness of the walls, floor and ceiling, in micrometres.
    pub wall_thickness: Length,
    /// Rectangular openings cut into the walls.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub openings: Vec<RoomOpening>,
}

/// The `scene.room.create` command.
pub(crate) const SCENE_ROOM_CREATE: CommandSpec = CommandSpec::new::<SceneRoomCreate>(
    SCENE_ROOM_CREATE_ID,
    SCENE_ROOM_CREATE_LABEL,
    scene_room_create_enabled,
    scene_room_create_run,
);

fn scene_room_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<SceneRoomCreate>(params, SCENE_ROOM_CREATE_ID) else {
        return false;
    };
    !params.name.trim().is_empty() && session.project().is_container(params.parent) && room_objects(&params).is_ok()
}

fn scene_room_create_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<SceneRoomCreate>(params, SCENE_ROOM_CREATE_ID)?;
    if params.name.trim().is_empty() {
        return Err(CommandError::InvalidParams {
            command: SCENE_ROOM_CREATE_ID,
            message: "room name must not be empty".to_owned(),
        });
    }
    if !project.is_container(params.parent) {
        return Err(CommandError::Model(ProjectError::ContainerNotFound { id: params.parent }));
    }
    let drafts = room_objects(&params)
        .map_err(|message| CommandError::InvalidParams { command: SCENE_ROOM_CREATE_ID, message })?;
    let (group, _objects) =
        project.add_group_with_objects(params.parent, params.name.clone(), Placement::IDENTITY, &drafts)?;
    Ok(CommandOutcome::created(group))
}

/// One validated opening in wall-plane room coordinates, in micrometres.
#[derive(Clone, Copy, Debug)]
struct SideOpening {
    u0: i64,
    u1: i64,
    z0: i64,
    z1: i64,
    frame: Option<i64>,
    glass: Option<i64>,
}

const fn side_index(side: RoomSide) -> usize {
    match side {
        RoomSide::Left => 0,
        RoomSide::Right => 1,
        RoomSide::Back => 2,
        RoomSide::Front => 3,
    }
}

/// The render appearance a default standard record names, or `None` when zero.
fn base_appearance(id: materials::MaterialId) -> Option<Appearance> {
    MaterialRef::new(id.get()).map(Appearance::base_only)
}

/// The largest wall thickness a room accepts: one metre, the document's own ceiling.
const MAX_ROOM_THICKNESS: Length = Length::from_micrometres(1_000_000);

/// A box frame in the room group's frame: the local origin and the world directions of local
/// X, Y and Z. Every axis is one world axis with a sign, so local coordinates stay whole
/// micrometres and the rotation is a signed permutation.
#[derive(Clone, Copy, Debug)]
struct RoomFrame {
    origin: [i64; 3],
    x: DVec3,
    y: DVec3,
    z: DVec3,
}

impl RoomFrame {
    fn rotation(self) -> DQuat {
        DQuat::from_mat3(&DMat3::from_cols(self.x, self.y, self.z)).normalize()
    }

    /// The placement of a sub-box at a local offset inside this frame, in the room group's frame.
    fn sub_placement(self, local: [i64; 3]) -> Result<Placement, String> {
        let mm = |value: i64| Length::from_micrometres(value).millimetres_f64();
        let base = DVec3::new(mm(self.origin[0]), mm(self.origin[1]), mm(self.origin[2]));
        let origin = base + self.x * mm(local[0]) + self.y * mm(local[1]) + self.z * mm(local[2]);
        Placement::new(origin, self.rotation()).map_err(|error| error.to_string())
    }
}

/// One constructive rectangular box: its local XY rectangle extruded along local +Z, with
/// optional rectangular through cuts in the local XY face.
fn room_box(size: [i64; 3], cuts: &[(i64, i64, i64, i64)], label: &str) -> Result<Constructive, String> {
    let [dx, dy, dz] = size;
    if dx <= 0 || dy <= 0 || dz <= 0 {
        return Err(format!("a room piece `{label}` has no positive extent"));
    }
    let length = |value: i64| Length::from_micrometres(value);
    let path = ModelPath::rectangle([Length::ZERO, Length::ZERO], [length(dx), length(dy)])
        .map_err(|error| error.to_string())?;
    let mut features = vec![Feature::Extrude(Extrude::new(length(dz)).map_err(|error| error.to_string())?)];
    for (index, &(x0, x1, y0, y1)) in cuts.iter().enumerate() {
        let (width, height) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
        if width <= 0 || height <= 0 {
            continue;
        }
        let cutter = Constructive::extrude(
            ModelPath::rectangle([Length::ZERO, Length::ZERO], [length(width), length(height)])
                .map_err(|error| error.to_string())?,
            length(dz),
        )
        .map_err(|error| error.to_string())?;
        let placement = Placement::new(
            DVec3::new(length(x0).millimetres_f64(), length(y0).millimetres_f64(), 0.0),
            DQuat::IDENTITY,
        )
        .map_err(|error| error.to_string())?;
        let tool = BooleanTool::new(
            format!("{label} opening {}", index.saturating_add(1)),
            ToolBody::Constructive(cutter),
            placement,
        )
        .map_err(|error| error.to_string())?;
        features.push(Feature::Boolean(Boolean::new(BooleanOp::Difference, tool)));
    }
    Constructive::new(path, Vec::new(), features).map_err(|error| error.to_string())
}

/// One room wall's local frame: horizontal `u` along the wall, vertical `z` in room coordinates,
/// and the wall thickness outward along local +Z so the saved cutaway reads the same outer side.
#[derive(Clone, Copy, Debug)]
struct WallFrame {
    frame: RoomFrame,
    u_start: i64,
    u_len: i64,
    z_bottom: i64,
    z_top: i64,
    height: i64,
    down: bool,
}

impl WallFrame {
    fn of(side: RoomSide, min: [i64; 3], max: [i64; 3], t: i64) -> Result<Self, String> {
        let overflow = || "the room bounds overflow".to_owned();
        let [min_x, min_y, min_z] = min;
        let [max_x, max_y, max_z] = max;
        let z_bottom = min_z.checked_add(t).ok_or_else(overflow)?;
        let z_top = max_z.checked_sub(t).ok_or_else(overflow)?;
        let (u_start, u_end, origin, x, y, z, down) = match side {
            RoomSide::Front => (
                min_x.checked_add(t).ok_or_else(overflow)?,
                max_x.checked_sub(t).ok_or_else(overflow)?,
                [min_x.checked_add(t).ok_or_else(overflow)?, max_y.checked_sub(t).ok_or_else(overflow)?, z_top],
                DVec3::X,
                -DVec3::Z,
                DVec3::Y,
                true,
            ),
            RoomSide::Back => (
                min_x.checked_add(t).ok_or_else(overflow)?,
                max_x.checked_sub(t).ok_or_else(overflow)?,
                [min_x.checked_add(t).ok_or_else(overflow)?, min_y.checked_add(t).ok_or_else(overflow)?, z_bottom],
                DVec3::X,
                DVec3::Z,
                -DVec3::Y,
                false,
            ),
            RoomSide::Left => (
                min_y,
                max_y,
                [min_x.checked_add(t).ok_or_else(overflow)?, min_y, z_top],
                DVec3::Y,
                -DVec3::Z,
                -DVec3::X,
                true,
            ),
            RoomSide::Right => (
                min_y,
                max_y,
                [max_x.checked_sub(t).ok_or_else(overflow)?, min_y, z_bottom],
                DVec3::Y,
                DVec3::Z,
                DVec3::X,
                false,
            ),
        };
        let u_len =
            u_end.checked_sub(u_start).filter(|value| *value > 0).ok_or("a room wall has no horizontal extent")?;
        let height = z_top.checked_sub(z_bottom).filter(|value| *value > 0).ok_or("a room wall has no height")?;
        Ok(Self { frame: RoomFrame { origin, x, y, z }, u_start, u_len, z_bottom, z_top, height, down })
    }

    fn local_x(&self, u: i64) -> i64 {
        u.saturating_sub(self.u_start)
    }

    fn local_y_range(&self, z0: i64, z1: i64) -> (i64, i64) {
        if self.down {
            (self.z_top.saturating_sub(z1), self.z_top.saturating_sub(z0))
        } else {
            (z0.saturating_sub(self.z_bottom), z1.saturating_sub(self.z_bottom))
        }
    }
}

/// One box a room is built from, in the room group's frame.
struct RoomPiece {
    name: String,
    frame: RoomFrame,
    local_offset: [i64; 3],
    size: [i64; 3],
    cuts: Vec<(i64, i64, i64, i64)>,
    render_material: Option<Appearance>,
}

/// Builds one room piece's constructive body and placement.
fn piece_draft(piece: RoomPiece) -> Result<ObjectDraft, String> {
    let body = room_box(piece.size, &piece.cuts, &piece.name)?;
    let placement = piece.frame.sub_placement(piece.local_offset)?;
    Ok(ObjectDraft {
        name: piece.name,
        placement,
        geometry: model::Geometry::Constructive(body),
        render_material: piece.render_material,
        cutaway: true,
    })
}

/// The room's constructive pieces as drafts: validated bounds, openings and bodies, before the
/// tree moves.
fn room_objects(params: &SceneRoomCreate) -> Result<Vec<ObjectDraft>, String> {
    let name = params.name.trim();
    let min: [i64; 3] =
        std::array::from_fn(|axis| params.bounds.min.get(axis).map_or(0, |length| length.micrometres()));
    let max: [i64; 3] =
        std::array::from_fn(|axis| params.bounds.max.get(axis).map_or(0, |length| length.micrometres()));
    let limit = model::MAX_CONTOUR_COORDINATE.micrometres();
    if min.iter().chain(max.iter()).any(|value| value.unsigned_abs() > limit.unsigned_abs()) {
        return Err(format!("the room's bounds must lie within {limit} micrometres of the origin"));
    }
    let t = params.wall_thickness.micrometres();
    if t <= 0 {
        return Err("wall_thickness must be positive".to_owned());
    }
    if t > MAX_ROOM_THICKNESS.micrometres() {
        return Err(format!("wall_thickness must be at most {} micrometres", MAX_ROOM_THICKNESS.micrometres()));
    }
    let axis_name = |axis: usize| ["x", "y", "z"].get(axis).copied().unwrap_or("x");
    let mut spans = [0_i64; 3];
    for (axis, slot) in spans.iter_mut().enumerate() {
        let low = min.get(axis).copied().unwrap_or(0);
        let high = max.get(axis).copied().unwrap_or(0);
        let span = high
            .checked_sub(low)
            .filter(|span| *span > 0)
            .ok_or_else(|| format!("the room's {} bounds must have max above min", axis_name(axis)))?;
        if span <= t.saturating_mul(2) {
            return Err(format!(
                "the room's {} side must be longer than twice wall_thickness so the walls leave an interior",
                axis_name(axis)
            ));
        }
        *slot = span;
    }
    let [span_x, span_y, _] = spans;
    let [min_x, min_y, min_z] = min;
    let [max_x, max_y, max_z] = max;
    let wall_bottom = min_z.checked_add(t).ok_or("the room's z bounds overflow")?;
    let wall_top = max_z.checked_sub(t).ok_or("the room's z bounds overflow")?;

    let mut sides: [Vec<SideOpening>; 4] = std::array::from_fn(|_| Vec::new());
    for (index, opening) in params.openings.iter().enumerate() {
        let number = index.saturating_add(1);
        let width = opening.width.micrometres();
        let height = opening.height.micrometres();
        let across = opening.across.micrometres();
        let sill = opening.sill.micrometres();
        if width <= 0 || height <= 0 {
            return Err(format!("opening {number} needs a positive width and height"));
        }
        if across < 0 || sill < 0 {
            return Err(format!("opening {number} must sit inside the room: across and sill start at zero"));
        }
        let (axis_min, wall_start, wall_end) = match opening.side {
            RoomSide::Left | RoomSide::Right => (min_y, min_y, max_y),
            RoomSide::Back | RoomSide::Front => (
                min_x,
                min_x.checked_add(t).ok_or("the room bounds overflow")?,
                max_x.checked_sub(t).ok_or("the room bounds overflow")?,
            ),
        };
        let u0 = axis_min.checked_add(across).ok_or("the opening bounds overflow")?;
        let u1 = u0.checked_add(width).ok_or("the opening bounds overflow")?;
        if u0 < wall_start || u1 > wall_end {
            return Err(format!(
                "opening {number} leaves the {} wall: across {across} plus width {width} must fit inside {}..{} micrometres from the room's minimum corner",
                opening.side.word(),
                wall_start.saturating_sub(axis_min),
                wall_end.saturating_sub(axis_min)
            ));
        }
        let z0 = wall_bottom.checked_add(sill).ok_or("the opening bounds overflow")?;
        let z1 = z0.checked_add(height).ok_or("the opening bounds overflow")?;
        if z1 > wall_top {
            return Err(format!(
                "opening {number} leaves the {} wall's height: sill {sill} plus height {height} must fit inside 0..{} micrometres above the floor",
                opening.side.word(),
                wall_top.saturating_sub(wall_bottom)
            ));
        }
        if let Some(frame) = opening.frame {
            let bar = frame.micrometres();
            if bar <= 0 || bar.saturating_mul(2) >= width || bar.saturating_mul(2) >= height {
                return Err(format!(
                    "opening {number} needs a positive frame narrower than half its width and height (width {width}, height {height} micrometres)"
                ));
            }
        }
        if let Some(glass) = opening.glass {
            let pane = glass.micrometres();
            if pane <= 0 || pane >= t {
                return Err(format!(
                    "opening {number} glass must be thicker than zero and thinner than the wall thickness ({t} micrometres)"
                ));
            }
        }
        let list = sides.get_mut(side_index(opening.side)).ok_or("the room side is unknown")?;
        list.push(SideOpening {
            u0,
            u1,
            z0,
            z1,
            frame: opening.frame.map(Length::micrometres),
            glass: opening.glass.map(Length::micrometres),
        });
    }
    for (side, list) in RoomSide::ALL.iter().zip(sides.iter()) {
        for (first_index, first) in list.iter().enumerate() {
            for second in list.iter().skip(first_index.saturating_add(1)) {
                if first.u0 < second.u1 && second.u0 < first.u1 && first.z0 < second.z1 && second.z0 < first.z1 {
                    return Err(format!(
                        "two openings on the {} wall overlap: {}..{} x {}..{} and {}..{} x {}..{} micrometres",
                        side.word(),
                        first.u0,
                        first.u1,
                        first.z0,
                        first.z1,
                        second.u0,
                        second.u1,
                        second.z0,
                        second.z1
                    ));
                }
            }
        }
    }

    let wall_paint = base_appearance(ROOM_WALL);
    let floor_finish = base_appearance(ROOM_FLOOR);
    let ceiling_finish = base_appearance(ROOM_CEILING);
    let frame_finish = base_appearance(ROOM_FRAME);
    let glass_finish = base_appearance(ROOM_GLASS);
    let mut pieces = Vec::new();
    let floor_frame = RoomFrame {
        origin: [min_x, max_y, min_z.checked_add(t).ok_or("the room's z bounds overflow")?],
        x: DVec3::X,
        y: -DVec3::Y,
        z: -DVec3::Z,
    };
    pieces.push(piece_draft(RoomPiece {
        name: format!("{name} floor"),
        frame: floor_frame,
        local_offset: [0, 0, 0],
        size: [span_x, span_y, t],
        cuts: Vec::new(),
        render_material: floor_finish,
    })?);
    let ceiling_frame = RoomFrame {
        origin: [min_x, min_y, max_z.checked_sub(t).ok_or("the room's z bounds overflow")?],
        x: DVec3::X,
        y: DVec3::Y,
        z: DVec3::Z,
    };
    pieces.push(piece_draft(RoomPiece {
        name: format!("{name} ceiling"),
        frame: ceiling_frame,
        local_offset: [0, 0, 0],
        size: [span_x, span_y, t],
        cuts: Vec::new(),
        render_material: ceiling_finish,
    })?);
    for side in RoomSide::ALL {
        let wall = WallFrame::of(side, min, max, t)?;
        let list = sides.get(side_index(side)).map(Vec::as_slice).unwrap_or(&[]);
        let cuts: Vec<(i64, i64, i64, i64)> = list
            .iter()
            .map(|opening| {
                let (y0, y1) = wall.local_y_range(opening.z0, opening.z1);
                (wall.local_x(opening.u0), wall.local_x(opening.u1), y0, y1)
            })
            .collect();
        pieces.push(piece_draft(RoomPiece {
            name: format!("{name} {} wall", side.word()),
            frame: wall.frame,
            local_offset: [0, 0, 0],
            size: [wall.u_len, wall.height, t],
            cuts,
            render_material: wall_paint,
        })?);
        for (index, opening) in list.iter().enumerate() {
            let base = if list.len() > 1 {
                format!("{name} {} window {}", side.word(), index.saturating_add(1))
            } else {
                format!("{name} {} window", side.word())
            };
            let lx0 = wall.local_x(opening.u0);
            let lx1 = wall.local_x(opening.u1);
            let (ly0, ly1) = wall.local_y_range(opening.z0, opening.z1);
            if let Some(bar) = opening.frame {
                let (sill_y, head_y) = if wall.down {
                    ((ly1.saturating_sub(bar), ly1), (ly0, ly0.saturating_add(bar)))
                } else {
                    ((ly0, ly0.saturating_add(bar)), (ly1.saturating_sub(bar), ly1))
                };
                let bars = [
                    ("sill", lx0, lx1, sill_y.0, sill_y.1),
                    ("head", lx0, lx1, head_y.0, head_y.1),
                    ("jamb left", lx0, lx0.saturating_add(bar), ly0.saturating_add(bar), ly1.saturating_sub(bar)),
                    ("jamb right", lx1.saturating_sub(bar), lx1, ly0.saturating_add(bar), ly1.saturating_sub(bar)),
                ];
                for (part, x0, x1, y0, y1) in bars {
                    pieces.push(piece_draft(RoomPiece {
                        name: format!("{base} {part}"),
                        frame: wall.frame,
                        local_offset: [x0, y0, 0],
                        size: [x1.saturating_sub(x0), y1.saturating_sub(y0), t],
                        cuts: Vec::new(),
                        render_material: frame_finish,
                    })?);
                }
            }
            if let Some(pane) = opening.glass {
                let (x0, x1, y0, y1) = match opening.frame {
                    Some(bar) => (
                        lx0.saturating_add(bar),
                        lx1.saturating_sub(bar),
                        ly0.saturating_add(bar),
                        ly1.saturating_sub(bar),
                    ),
                    None => (lx0, lx1, ly0, ly1),
                };
                let margin = t.saturating_sub(pane) / 2;
                pieces.push(piece_draft(RoomPiece {
                    name: format!("{base} glass"),
                    frame: wall.frame,
                    local_offset: [x0, y0, margin],
                    size: [x1.saturating_sub(x0), y1.saturating_sub(y0), pane],
                    cuts: Vec::new(),
                    render_material: glass_finish,
                })?);
            }
        }
    }
    Ok(pieces)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use model::Revision;
    use testkit::{sample_catalog, sample_project};

    use super::*;

    fn camera_params(session: &Session, name: &str) -> Value {
        serde_json::to_value(CameraCreate {
            parent: session.project().root().id(),
            name: name.to_owned(),
            placement: Placement::IDENTITY,
            projection: CameraProjection::DEFAULT,
            look_at: None,
        })
        .expect("params serialize")
    }

    fn light_params(session: &Session, name: &str) -> Value {
        serde_json::to_value(LightCreate {
            parent: session.project().root().id(),
            name: name.to_owned(),
            placement: Placement::IDENTITY,
            kind: LightKind::Sun,
            color: [1.0, 0.9, 0.8],
            intensity: 2.0,
            size: LightSize::DEFAULT,
            look_at: None,
            temperature: LightNode::DEFAULT_TEMPERATURE,
            use_temperature: false,
            exposure: 0.0,
            cast_shadow: true,
            diffuse_factor: 1.0,
            specular_factor: 1.0,
            volume_factor: 1.0,
            volume_scatter: true,
            angle: LightNode::CREATION_ANGLE,
            radius: LightNode::CREATION_RADIUS,
            spot_size: LightNode::DEFAULT_SPOT_SIZE,
            spot_blend: LightNode::DEFAULT_SPOT_BLEND,
            area_shape: AreaShape::Rectangle,
            spread: LightNode::DEFAULT_SPREAD,
            normalize: false,
            portal: false,
        })
        .expect("params serialize")
    }

    #[test]
    fn camera_and_light_creation_take_one_revision_each() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let camera = session
            .dispatch(CAMERA_CREATE_ID, &camera_params(&session, "Camera"))
            .expect("create camera")
            .created_id()
            .expect("a camera id");
        assert_eq!(session.project().revision().get(), 1);
        assert_eq!(session.project().camera(camera).expect("camera").name(), "Camera");

        let light = session
            .dispatch(LIGHT_CREATE_ID, &light_params(&session, "Key"))
            .expect("create light")
            .created_id()
            .expect("a light id");
        assert_eq!(session.project().revision().get(), 2);
        assert_eq!(session.project().light(light).expect("light").intensity(), 2.0);
        assert!(session.can_undo());
    }

    #[test]
    fn creation_rejects_a_bad_parent_name_or_value_without_mutating() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let missing = Id::new(99).expect("id");

        let mut bad_parent = CameraCreate {
            parent: missing,
            name: "Camera".to_owned(),
            placement: Placement::IDENTITY,
            projection: CameraProjection::DEFAULT,
            look_at: None,
        };
        let value = serde_json::to_value(&bad_parent).expect("params");
        assert!(session.dispatch(CAMERA_CREATE_ID, &value).is_err());

        bad_parent.parent = session.project().root().id();
        bad_parent.name = "  ".to_owned();
        let value = serde_json::to_value(&bad_parent).expect("params");
        assert!(session.dispatch(CAMERA_CREATE_ID, &value).is_err());

        bad_parent.name = "Camera".to_owned();
        bad_parent.projection = CameraProjection::Perspective { fov_y: units::Degrees::ZERO };
        let value = serde_json::to_value(&bad_parent).expect("params");
        assert!(session.dispatch(CAMERA_CREATE_ID, &value).is_err());

        let bad_light = LightCreate {
            parent: session.project().root().id(),
            name: "Key".to_owned(),
            placement: Placement::IDENTITY,
            kind: LightKind::Point,
            color: [2.0, 0.0, 0.0],
            intensity: 1.0,
            size: LightSize::DEFAULT,
            look_at: None,
            temperature: LightNode::DEFAULT_TEMPERATURE,
            use_temperature: false,
            exposure: 0.0,
            cast_shadow: true,
            diffuse_factor: 1.0,
            specular_factor: 1.0,
            volume_factor: 1.0,
            volume_scatter: true,
            angle: LightNode::CREATION_ANGLE,
            radius: LightNode::CREATION_RADIUS,
            spot_size: LightNode::DEFAULT_SPOT_SIZE,
            spot_blend: LightNode::DEFAULT_SPOT_BLEND,
            area_shape: AreaShape::Rectangle,
            spread: LightNode::DEFAULT_SPREAD,
            normalize: false,
            portal: false,
        };
        let value = serde_json::to_value(&bad_light).expect("params");
        assert!(session.dispatch(LIGHT_CREATE_ID, &value).is_err());

        assert_eq!(session.project().revision(), Revision::ZERO);
        assert!(!session.can_undo());
    }

    #[test]
    fn the_active_camera_only_accepts_a_camera_and_clears_with_none() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let camera = session
            .dispatch(CAMERA_CREATE_ID, &camera_params(&session, "Camera"))
            .expect("create camera")
            .created_id()
            .expect("a camera id");
        let root = session.project().root().id();

        let value = serde_json::to_value(SceneActiveCameraSet { camera: Some(root) }).expect("params");
        assert!(session.dispatch(SCENE_ACTIVE_CAMERA_SET_ID, &value).is_err());

        let value = serde_json::to_value(SceneActiveCameraSet { camera: Some(camera) }).expect("params");
        session.dispatch(SCENE_ACTIVE_CAMERA_SET_ID, &value).expect("activate");
        assert_eq!(session.project().active_camera(), Some(camera));

        let value = serde_json::to_value(SceneActiveCameraSet { camera: None }).expect("params");
        session.dispatch(SCENE_ACTIVE_CAMERA_SET_ID, &value).expect("clear");
        assert_eq!(session.project().active_camera(), None);
        assert!(session.can_undo(), "each change is one undo entry");
    }

    #[test]
    fn projection_and_light_parameter_commands_write_one_revision() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let camera = session
            .dispatch(CAMERA_CREATE_ID, &camera_params(&session, "Camera"))
            .expect("create camera")
            .created_id()
            .expect("a camera id");
        let light = session
            .dispatch(LIGHT_CREATE_ID, &light_params(&session, "Key"))
            .expect("create light")
            .created_id()
            .expect("a light id");
        let before = session.project().revision();

        let orthographic =
            CameraProjection::Orthographic { height: units::Length::from_millimetres(2_000).expect("height") };
        let value = serde_json::to_value(CameraProjectionSet { camera, projection: orthographic }).expect("params");
        session.dispatch(CAMERA_PROJECTION_SET_ID, &value).expect("projection");
        assert_eq!(session.project().revision(), before.checked_next().expect("revision"));
        assert_eq!(session.project().camera(camera).expect("camera").projection(), orthographic);

        let value = serde_json::to_value(LightParamsSet {
            light,
            kind: LightKind::Point,
            color: [0.2, 0.3, 0.4],
            intensity: 3.0,
            size: LightSize::DEFAULT,
            temperature: LightNode::DEFAULT_TEMPERATURE,
            use_temperature: false,
            exposure: 0.0,
            cast_shadow: true,
            diffuse_factor: 1.0,
            specular_factor: 1.0,
            volume_factor: 1.0,
            volume_scatter: true,
            angle: Degrees::ZERO,
            radius: Length::ZERO,
            spot_size: LightNode::DEFAULT_SPOT_SIZE,
            spot_blend: LightNode::DEFAULT_SPOT_BLEND,
            area_shape: AreaShape::Rectangle,
            spread: LightNode::DEFAULT_SPREAD,
            normalize: false,
            portal: false,
        })
        .expect("params");
        session.dispatch(LIGHT_PARAMS_SET_ID, &value).expect("light params");
        assert_eq!(session.project().light(light).expect("light").kind(), LightKind::Point);

        let refusal = serde_json::to_value(LightParamsSet {
            light: camera,
            kind: LightKind::Point,
            color: [1.0; 3],
            intensity: 1.0,
            size: LightSize::DEFAULT,
            temperature: LightNode::DEFAULT_TEMPERATURE,
            use_temperature: false,
            exposure: 0.0,
            cast_shadow: true,
            diffuse_factor: 1.0,
            specular_factor: 1.0,
            volume_factor: 1.0,
            volume_scatter: true,
            angle: Degrees::ZERO,
            radius: Length::ZERO,
            spot_size: LightNode::DEFAULT_SPOT_SIZE,
            spot_blend: LightNode::DEFAULT_SPOT_BLEND,
            area_shape: AreaShape::Rectangle,
            spread: LightNode::DEFAULT_SPREAD,
            normalize: false,
            portal: false,
        })
        .expect("params");
        assert!(session.dispatch(LIGHT_PARAMS_SET_ID, &refusal).is_err());
        let revision = session.project().revision();
        assert_eq!(revision, before.checked_next().and_then(|r| r.checked_next()).expect("revisions"));
    }

    #[test]
    fn a_camera_s_lens_is_one_revision_and_its_own_command() {
        // The lens is the camera's, not the render's (Y11, ADR 0249): one command writes both numbers
        // as one undo entry, and a value outside the range is a sentence that writes nothing.
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let camera = session
            .dispatch(CAMERA_CREATE_ID, &camera_params(&session, "Camera"))
            .expect("create camera")
            .created_id()
            .expect("a camera id");
        let lens = CameraLens::new(
            units::Length::from_millimetres(45).expect("a radius"),
            units::Length::from_millimetres(2_000).expect("a focus"),
        )
        .expect("a lens");
        let before = session.project().revision();
        let value = serde_json::to_value(CameraLensSet { camera, lens }).expect("params");
        session.dispatch(CAMERA_LENS_SET_ID, &value).expect("a lens on a camera");
        assert_eq!(session.project().revision(), before.checked_next().expect("revision"));
        assert_eq!(session.project().camera(camera).expect("camera").lens(), lens);
        assert!(session.can_undo(), "a lens is an edit of the document");

        // A hostile radius, a focus of no distance and an id that is not a camera are all refused.
        let mut broken = serde_json::to_value(CameraLensSet { camera, lens }).expect("params");
        broken["lens"]["aperture"] = serde_json::json!(600_000_000);
        assert!(session.dispatch(CAMERA_LENS_SET_ID, &broken).is_err());
        let mut bad_film = serde_json::to_value(CameraLensSet { camera, lens }).expect("params");
        bad_film["lens"]["sensor_height"] = serde_json::json!(0);
        assert!(session.dispatch(CAMERA_LENS_SET_ID, &bad_film).is_err(), "a zero film height is refused");
        let root = session.project().root().id();
        let wrong = serde_json::to_value(CameraLensSet { camera: root, lens }).expect("params");
        assert!(session.dispatch(CAMERA_LENS_SET_ID, &wrong).is_err(), "a container has no lens");
        assert_eq!(session.project().camera(camera).expect("camera").lens(), lens, "a refusal writes nothing");
        assert_eq!(session.project().revision(), before.checked_next().expect("one revision"));
    }

    #[test]
    fn a_camera_s_look_is_one_revision_and_clears_back_to_the_identity() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let camera = session
            .dispatch(CAMERA_CREATE_ID, &camera_params(&session, "Camera"))
            .expect("create camera")
            .created_id()
            .expect("a camera id");
        assert!(session.project().camera(camera).expect("camera").look().is_none());
        let look = model::look_preset("warm-print").expect("a profile").look().expect("a look");
        let before = session.project().revision();
        let value = serde_json::to_value(CameraLookSet { camera, look: look.clone() }).expect("params");
        session.dispatch(CAMERA_LOOK_SET_ID, &value).expect("a look on a camera");
        assert_eq!(session.project().revision(), before.checked_next().expect("one revision"));
        assert_eq!(session.project().camera(camera).expect("camera").look(), Some(&look));
        assert!(session.can_undo(), "a look is one undo entry");
        // The optical fields are untouched by the look.
        assert_eq!(session.project().camera(camera).expect("camera").lens(), CameraLens::PINHOLE);

        let mut broken = serde_json::to_value(CameraLookSet { camera, look: look.clone() }).expect("params");
        broken["look"]["transmission"] = serde_json::json!(2.0);
        assert!(session.dispatch(CAMERA_LOOK_SET_ID, &broken).is_err(), "transmission above one is refused");
        let root = session.project().root().id();
        let wrong = serde_json::to_value(CameraLookSet { camera: root, look: look.clone() }).expect("params");
        assert!(session.dispatch(CAMERA_LOOK_SET_ID, &wrong).is_err(), "a container has no look");
        assert_eq!(session.project().camera(camera).expect("camera").look(), Some(&look));

        let clear = serde_json::to_value(CameraLookClear { camera }).expect("params");
        session.dispatch(CAMERA_LOOK_CLEAR_ID, &clear).expect("clear the look");
        assert!(session.project().camera(camera).expect("camera").look().is_none());
        session.undo().expect("undo the clear");
        assert_eq!(session.project().camera(camera).expect("camera").look(), Some(&look));
        session.undo().expect("undo the set");
        assert!(session.project().camera(camera).expect("camera").look().is_none());
    }

    #[test]
    fn a_camera_s_frame_size_is_one_revision_and_its_own_command() {
        // U167: the camera's frame is document data, written by its own command as one undo entry;
        // the render place resets its picture size to it.
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let camera = session
            .dispatch(CAMERA_CREATE_ID, &camera_params(&session, "Camera"))
            .expect("create camera")
            .created_id()
            .expect("a camera id");
        let size = CameraSize::new(2560, 1440).expect("a frame");
        let before = session.project().revision();
        let value = serde_json::to_value(CameraSizeSet { camera, size }).expect("params");
        session.dispatch(CAMERA_SIZE_SET_ID, &value).expect("a frame on a camera");
        assert_eq!(session.project().revision(), before.checked_next().expect("revision"));
        assert_eq!(session.project().camera(camera).expect("camera").size(), size);
        assert!(session.can_undo());

        let mut broken = serde_json::to_value(CameraSizeSet { camera, size }).expect("params");
        broken["size"]["width"] = serde_json::json!(2);
        assert!(session.dispatch(CAMERA_SIZE_SET_ID, &broken).is_err(), "a tiny side is refused");
        let root = session.project().root().id();
        let wrong = serde_json::to_value(CameraSizeSet { camera: root, size }).expect("params");
        assert!(session.dispatch(CAMERA_SIZE_SET_ID, &wrong).is_err(), "a container has no frame");
        assert_eq!(session.project().camera(camera).expect("camera").size(), size, "a refusal writes nothing");
    }

    #[test]
    fn a_rectangular_emitter_is_created_resized_and_refused_at_its_ends() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let window = LightSize::new(
            units::Length::from_millimetres(1_200).expect("a side"),
            units::Length::from_millimetres(1_400).expect("a side"),
        )
        .expect("a window");
        let create = serde_json::to_value(LightCreate {
            parent: session.project().root().id(),
            name: "Window".to_owned(),
            placement: Placement::IDENTITY,
            kind: LightKind::Area,
            color: [1.0, 0.98, 0.96],
            intensity: 40.0,
            size: window,
            look_at: None,
            temperature: LightNode::DEFAULT_TEMPERATURE,
            use_temperature: false,
            exposure: 0.0,
            cast_shadow: true,
            diffuse_factor: 1.0,
            specular_factor: 1.0,
            volume_factor: 1.0,
            volume_scatter: true,
            angle: LightNode::CREATION_ANGLE,
            radius: LightNode::CREATION_RADIUS,
            spot_size: LightNode::DEFAULT_SPOT_SIZE,
            spot_blend: LightNode::DEFAULT_SPOT_BLEND,
            area_shape: AreaShape::Rectangle,
            spread: LightNode::DEFAULT_SPREAD,
            normalize: false,
            portal: false,
        })
        .expect("params");
        let light = session.dispatch(LIGHT_CREATE_ID, &create).expect("create").created_id().expect("a light id");
        let node = session.project().light(light).expect("the light");
        assert_eq!(node.kind(), LightKind::Area);
        assert_eq!(node.size(), window);
        assert_eq!(node.intensity(), 40.0);

        // One resize is one revision, and the face is the one that was asked for.
        let before = session.project().revision();
        let wider = LightSize::new(
            units::Length::from_millimetres(1_800).expect("a side"),
            units::Length::from_millimetres(1_400).expect("a side"),
        )
        .expect("a wider window");
        let resize = serde_json::to_value(LightParamsSet {
            light,
            kind: LightKind::Area,
            color: [1.0, 0.98, 0.96],
            intensity: 40.0,
            size: wider,
            temperature: LightNode::DEFAULT_TEMPERATURE,
            use_temperature: false,
            exposure: 0.0,
            cast_shadow: true,
            diffuse_factor: 1.0,
            specular_factor: 1.0,
            volume_factor: 1.0,
            volume_scatter: true,
            angle: Degrees::ZERO,
            radius: Length::ZERO,
            spot_size: LightNode::DEFAULT_SPOT_SIZE,
            spot_blend: LightNode::DEFAULT_SPOT_BLEND,
            area_shape: AreaShape::Rectangle,
            spread: LightNode::DEFAULT_SPREAD,
            normalize: false,
            portal: false,
        })
        .expect("params");
        session.dispatch(LIGHT_PARAMS_SET_ID, &resize).expect("resize");
        assert_eq!(session.project().light(light).expect("the light").size(), wider);
        assert_eq!(session.project().revision(), before.checked_next().expect("one revision"));

        // A face below the smallest side is refused, and the document keeps the face it had.
        let shortest = LightSize::new(LightSize::MIN, LightSize::MIN).expect("the smallest face");
        assert_eq!(shortest.width().micrometres(), 10_000);
        let mut broken = serde_json::to_value(LightParamsSet {
            light,
            kind: LightKind::Area,
            color: [1.0; 3],
            intensity: 40.0,
            size: shortest,
            temperature: LightNode::DEFAULT_TEMPERATURE,
            use_temperature: false,
            exposure: 0.0,
            cast_shadow: true,
            diffuse_factor: 1.0,
            specular_factor: 1.0,
            volume_factor: 1.0,
            volume_scatter: true,
            angle: Degrees::ZERO,
            radius: Length::ZERO,
            spot_size: LightNode::DEFAULT_SPOT_SIZE,
            spot_blend: LightNode::DEFAULT_SPOT_BLEND,
            area_shape: AreaShape::Rectangle,
            spread: LightNode::DEFAULT_SPREAD,
            normalize: false,
            portal: false,
        })
        .expect("params");
        broken["size"]["width"] = serde_json::json!(1_000);
        assert!(session.dispatch(LIGHT_PARAMS_SET_ID, &broken).is_err(), "a 1 mm face is refused");
        assert_eq!(session.project().light(light).expect("the light").size(), wider, "a refusal writes nothing");
        assert_eq!(session.project().revision(), before.checked_next().expect("one revision"));
    }

    #[test]
    fn a_camera_and_a_light_rename_move_and_hold_properties() {
        use crate::node_cmds::{NODE_PLACEMENT_SET_MANY_ID, NODE_PROPERTY_SET_ID, NODE_RENAME_ID};
        use crate::{NodePlacement, NodePlacementSetMany, NodePropertySet, NodeRename};
        use model::PropertyValue;

        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let camera = session
            .dispatch(CAMERA_CREATE_ID, &camera_params(&session, "Camera"))
            .expect("create camera")
            .created_id()
            .expect("a camera id");
        let light = session
            .dispatch(LIGHT_CREATE_ID, &light_params(&session, "Key"))
            .expect("create light")
            .created_id()
            .expect("a light id");
        // A fresh camera takes the default aim, so its created placement is the angled one, not
        // the identity (U212).
        let created_camera = session.project().camera(camera).expect("camera").placement();

        let value = serde_json::to_value(NodeRename { node: camera, name: "Presentation".to_owned() }).expect("params");
        session.dispatch(NODE_RENAME_ID, &value).expect("rename the camera");
        assert_eq!(session.project().camera(camera).expect("camera").name(), "Presentation");

        let value = serde_json::to_value(NodeRename { node: light, name: "Fill".to_owned() }).expect("params");
        session.dispatch(NODE_RENAME_ID, &value).expect("rename the light");
        assert_eq!(session.project().light(light).expect("light").name(), "Fill");

        let value = serde_json::to_value(NodePropertySet {
            node: light,
            key: "shot".to_owned(),
            value: PropertyValue::Bool { value: true },
        })
        .expect("params");
        session.dispatch(NODE_PROPERTY_SET_ID, &value).expect("a light holds properties");

        let moved: Placement = serde_json::from_value(serde_json::json!({
            "translation": [100.0, 0.0, 0.0],
            "rotation": [0.0, 0.0, 0.0, 1.0],
        }))
        .expect("placement");
        let before = session.project().revision();
        let value = serde_json::to_value(NodePlacementSetMany {
            unmeasured: false,
            placements: vec![
                NodePlacement { node: camera, placement: moved },
                NodePlacement { node: light, placement: moved },
            ],
        })
        .expect("params");
        session.dispatch(NODE_PLACEMENT_SET_MANY_ID, &value).expect("move the camera and the light");
        assert_eq!(session.project().revision(), before.checked_next().expect("revision"));
        assert_eq!(session.project().camera(camera).expect("camera").placement(), moved);
        assert_eq!(session.project().light(light).expect("light").placement(), moved);

        session.undo().expect("undo the batch");
        assert_eq!(
            session.project().camera(camera).expect("camera").placement(),
            created_camera,
            "undo restores the created placement"
        );
    }

    fn room_params(parent: Id, name: &str) -> SceneRoomCreate {
        let mm = |value: i64| Length::from_millimetres(value).expect("a length");
        SceneRoomCreate {
            parent,
            name: name.to_owned(),
            bounds: RoomBounds { min: [mm(0), mm(0), mm(0)], max: [mm(4000), mm(3000), mm(2500)] },
            wall_thickness: mm(100),
            openings: vec![RoomOpening {
                side: RoomSide::Front,
                across: mm(1500),
                width: mm(1000),
                sill: mm(900),
                height: mm(1100),
                frame: Some(mm(60)),
                glass: Some(mm(8)),
            }],
        }
    }

    fn empty_session() -> Session {
        let root = model::Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        Session::new(Project::new(root).expect("a project"))
    }

    #[test]
    fn a_room_shell_is_constructive_bodies_with_a_framed_window_and_no_panel_semantics() {
        let mut session = empty_session();
        assert!(session.catalogue().items().next().is_none(), "the fixture has no catalogue rows at all");
        let before = session.project().revision();
        let params = serde_json::to_value(room_params(Id::new(1).expect("id"), "Room")).expect("params");
        let outcome = session.dispatch(SCENE_ROOM_CREATE_ID, &params).expect("the room builds");
        let group = outcome.created_id().expect("the room group id");
        let project = session.project();
        assert_eq!(project.container(group).map(model::Container::name), Some("Room"), "the group names the room");
        let children: Vec<Id> =
            project.container(group).expect("the room group").children().iter().map(|child| child.id()).collect();
        assert_eq!(children.len(), 11, "floor, ceiling, four walls, four frame bars and one glass pane");
        assert_eq!(project.revision().get(), before.get() + 1, "one revision for the whole room");
        for id in &children {
            assert!(project.panel(*id).is_none(), "a room piece is no furniture panel: {id}");
            let object = project.object(*id).unwrap_or_else(|| panic!("every room piece is an object: {id}"));
            let model::Geometry::Constructive(body) = object.geometry() else {
                panic!("a room piece is a constructive body: {}", object.name());
            };
            assert!(!body.features().is_empty(), "the body has its base extrusion");
            assert!(object.render_appearance().is_some(), "every surface carries a render-material slot");
        }

        let find = |name: &str| {
            children
                .iter()
                .copied()
                .find(|id| project.object(*id).is_some_and(|object| object.name() == name))
                .unwrap_or_else(|| panic!("the room holds {name}"))
        };
        let floor = find("Room floor");
        let ceiling = find("Room ceiling");
        let left_wall = find("Room left wall");
        let right_wall = find("Room right wall");
        let back_wall = find("Room back wall");
        let front_wall = find("Room front wall");
        let frame_bar = find("Room front window sill");
        let glass = find("Room front window glass");
        let bounds = |id: Id| {
            let (min, max) = project.bounds_world(id).expect("the piece has bounds");
            [min.x, min.y, min.z, max.x, max.y, max.z]
        };
        let assert_bounds = |id: Id, expected: [f64; 6]| {
            let got = bounds(id);
            for (axis, (a, b)) in got.iter().zip(expected.iter()).enumerate() {
                assert!((a - b).abs() < 1.0e-3, "axis {axis}: expected {expected:?}, got {got:?}");
            }
        };
        assert_bounds(floor, [0.0, 0.0, 0.0, 4000.0, 3000.0, 100.0]);
        assert_bounds(ceiling, [0.0, 0.0, 2400.0, 4000.0, 3000.0, 2500.0]);
        assert_bounds(left_wall, [0.0, 0.0, 100.0, 100.0, 3000.0, 2400.0]);
        assert_bounds(right_wall, [3900.0, 0.0, 100.0, 4000.0, 3000.0, 2400.0]);
        assert_bounds(back_wall, [100.0, 0.0, 100.0, 3900.0, 100.0, 2400.0]);
        assert_bounds(front_wall, [100.0, 2900.0, 100.0, 3900.0, 3000.0, 2400.0]);
        assert_bounds(frame_bar, [1500.0, 2900.0, 1000.0, 2500.0, 3000.0, 1060.0]);
        assert_bounds(glass, [1560.0, 2946.0, 1060.0, 2440.0, 2954.0, 2040.0]);

        // The front wall carries one opening cut: a difference step against an opening box.
        let front_body =
            project.object(front_wall).and_then(|object| object.geometry().as_constructive()).expect("a body");
        assert_eq!(front_body.features().len(), 2, "the base extrusion plus one opening cut");
        let model::Feature::Boolean(step) = &front_body.features()[1] else { panic!("the opening is a boolean step") };
        assert_eq!(step.op(), model::BooleanOp::Difference);
        let left_body =
            project.object(left_wall).and_then(|object| object.geometry().as_constructive()).expect("a body");
        assert_eq!(left_body.features().len(), 1, "a wall without an opening is one extrusion");
        // The cut wall builds through the kernel with its hole: the same path the viewport renders.
        let mut kernel = kernel_truck::TruckKernel::new();
        assert!(mesh::constructive_shape(front_body, &mut kernel).is_some(), "the cut wall builds through the kernel");

        assert_eq!(project.node_render_material(floor), MaterialRef::new(materials::ROOM_FLOOR.get()));
        assert_eq!(project.node_render_material(ceiling), MaterialRef::new(materials::ROOM_CEILING.get()));
        assert_eq!(project.node_render_material(left_wall), MaterialRef::new(materials::ROOM_WALL.get()));
        assert_eq!(project.node_render_material(frame_bar), MaterialRef::new(materials::ROOM_FRAME.get()));
        assert_eq!(project.node_render_material(glass), MaterialRef::new(materials::ROOM_GLASS.get()));

        // Every piece of the shell carries the saved cutaway flag (U211): the viewport hides the shell from its outer side while light stays solid.
        let flagged: Vec<Id> = children.iter().copied().filter(|id| project.cutaway(*id)).collect();
        assert_eq!(flagged.len(), children.len(), "every shell surface is marked");
        assert!(project.cutaway(floor), "the floor carries the flag");
        assert!(project.cutaway(ceiling), "the ceiling carries it");
        // No coplanar overlapping face and no import leftover: the inspector has nothing to say.
        let findings = session.inspect();
        assert!(
            findings.is_empty(),
            "a fresh room shell is clean: {:?}",
            findings.iter().map(|finding| (finding.code.id(), finding.text(text::Lang::En))).collect::<Vec<_>>()
        );

        // The room exports: its pieces are node rows and no furniture panel row is written.
        let options = export::ExportOptions {
            timestamp: None,
            document: export::DocumentMeta { file: None, revision: project.revision().get(), hash: None },
            order: None,
            price_max_age_days: None,
        };
        let package =
            export::OrderPackage::build(project, &catalog::Catalogue::default(), options).expect("the room exports");
        let nodes = package.table("nodes").expect("the nodes table");
        assert!(
            nodes
                .rows()
                .iter()
                .any(|row| matches!(row.first(), Some(export::Cell::Integer(id)) if *id == front_wall.get() as i64))
        );
        assert!(package.table("parts").expect("the parts table").rows().is_empty(), "no panel rows");

        // The room round-trips through the scene file.
        let bytes = project::SceneFile::new(project.clone()).to_bytes().expect("the room saves");
        let reloaded = project::SceneFile::parse(&bytes).expect("the room reads").into_document();
        assert_eq!(reloaded.root().children().len(), 1, "one room group survives the round trip");

        session.undo().expect("one undo removes the whole shell");
        assert!(session.project().container(group).is_none(), "the room group and all its pieces are gone");
        assert!(session.project().root().children().is_empty(), "nothing of the shell is left");
        assert!(!session.can_undo(), "the shell was one undo entry");
    }

    #[test]
    fn a_room_window_outside_the_wall_or_a_bad_room_is_refused_by_bounds_name() {
        type Change = Box<dyn Fn(&mut SceneRoomCreate)>;
        let cases: Vec<(&str, Change)> = vec![
            (
                "leaves the back wall",
                Box::new(|room| {
                    room.openings = vec![RoomOpening {
                        side: RoomSide::Back,
                        across: Length::from_millimetres(3500).expect("mm"),
                        width: Length::from_millimetres(500).expect("mm"),
                        sill: Length::from_millimetres(900).expect("mm"),
                        height: Length::from_millimetres(1000).expect("mm"),
                        frame: None,
                        glass: None,
                    }];
                }),
            ),
            (
                "wall's height",
                Box::new(|room| {
                    if let Some(opening) = room.openings.first_mut() {
                        opening.sill = Length::from_millimetres(2100).expect("mm");
                        opening.height = Length::from_millimetres(300).expect("mm");
                    }
                }),
            ),
            (
                "overlap",
                Box::new(|room| {
                    let opening = room.openings.first().cloned().expect("an opening");
                    room.openings.push(opening);
                }),
            ),
            (
                "twice wall_thickness",
                Box::new(|room| {
                    room.wall_thickness = Length::from_millimetres(600).expect("mm");
                    room.bounds.max[0] = Length::from_millimetres(1_000).expect("mm");
                }),
            ),
            (
                "frame narrower",
                Box::new(|room| {
                    if let Some(opening) = room.openings.first_mut() {
                        opening.frame = Some(Length::from_millimetres(500).expect("mm"));
                    }
                }),
            ),
            (
                "glass must be thicker",
                Box::new(|room| {
                    if let Some(opening) = room.openings.first_mut() {
                        opening.glass = Some(Length::from_millimetres(100).expect("mm"));
                    }
                }),
            ),
        ];
        for (expected, change) in cases {
            let mut session = empty_session();
            let before = session.project().revision();
            let mut room = room_params(Id::new(1).expect("id"), "Room");
            change(&mut room);
            let params = serde_json::to_value(&room).expect("params");
            let error = session.dispatch(SCENE_ROOM_CREATE_ID, &params).expect_err("the room is refused");
            let message = error.to_string();
            assert!(message.contains(expected), "`{expected}` is missing from: {message}");
            assert_eq!(session.project().revision(), before, "a refusal writes nothing");
            assert!(session.project().root().children().is_empty(), "and creates no group");
        }

        let mut session = empty_session();
        let mut blank = room_params(Id::new(1).expect("id"), "   ");
        blank.name = "   ".to_owned();
        let error = session
            .dispatch(SCENE_ROOM_CREATE_ID, &serde_json::to_value(&blank).expect("params"))
            .expect_err("a blank name is refused");
        assert!(error.to_string().contains("room name"), "{error}");
    }

    fn mm(value: i64) -> Length {
        Length::from_millimetres(value).expect("a length")
    }

    #[test]
    fn a_camera_created_with_look_at_looks_at_the_target_and_aim_set_re_aims_it() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let root = session.project().root().id();
        let eye = DVec3::new(2_000.0, 3_000.0, 2_000.0);
        let target = [mm(1_000), mm(1_000), mm(1_000)];
        let params = serde_json::to_value(CameraCreate {
            parent: root,
            name: "Camera".to_owned(),
            placement: Placement::new(eye, DQuat::IDENTITY).expect("a placement"),
            projection: CameraProjection::DEFAULT,
            look_at: Some(target),
        })
        .expect("params");
        let camera =
            session.dispatch(CAMERA_CREATE_ID, &params).expect("the camera is created").created_id().expect("an id");
        let world = session.project().world_placement(camera).expect("the world placement");
        assert_eq!(world.translation(), eye, "the eye stays the placement's translation");
        let forward = world.transform_vector(-DVec3::Z);
        let wanted = (DVec3::new(1_000.0, 1_000.0, 1_000.0) - eye).normalize();
        assert!(forward.dot(wanted) > 1.0 - 1.0e-9, "the camera's local -Z points at the target");
        let up = world.transform_vector(DVec3::Y);
        assert!(up.z > 0.0, "the camera's local +Y is up: {up:?}");

        // camera.aim.set re-aims the same camera at another world point in one undo entry.
        let revision = session.project().revision();
        let other = [mm(3_000), mm(0), mm(500)];
        let aim = serde_json::to_value(CameraAimSet { camera, target: other }).expect("params");
        session.dispatch(CAMERA_AIM_SET_ID, &aim).expect("the camera re-aims");
        assert_eq!(session.project().revision().get(), revision.get() + 1);
        let world = session.project().world_placement(camera).expect("the world placement");
        assert_eq!(world.translation(), eye, "aiming keeps the eye where it was");
        let forward = world.transform_vector(-DVec3::Z);
        let wanted = (DVec3::new(3_000.0, 0.0, 500.0) - eye).normalize();
        assert!(forward.dot(wanted) > 1.0 - 1.0e-9);
        session.undo().expect("undo the aim");
        let backward = session.project().world_placement(camera).expect("world").transform_vector(-DVec3::Z);
        assert!(backward.dot((DVec3::new(1_000.0, 1_000.0, 1_000.0) - eye).normalize()) > 1.0 - 1.0e-9);

        // A target at the eye is refused with a sentence, for create and for aim.
        let coincident = serde_json::to_value(CameraCreate {
            parent: root,
            name: "Bad".to_owned(),
            placement: Placement::new(eye, DQuat::IDENTITY).expect("a placement"),
            projection: CameraProjection::DEFAULT,
            look_at: Some([mm(2_000), mm(3_000), mm(2_000)]),
        })
        .expect("params");
        let error = session.dispatch(CAMERA_CREATE_ID, &coincident).expect_err("a coincident target is refused");
        assert!(error.to_string().contains("look_at"), "{error}");
        let error = session
            .dispatch(
                CAMERA_AIM_SET_ID,
                &serde_json::to_value(CameraAimSet { camera, target: [mm(2_000), mm(3_000), mm(2_000)] })
                    .expect("params"),
            )
            .expect_err("a coincident aim is refused");
        assert!(error.to_string().contains("target"), "{error}");
    }

    #[test]
    fn a_camera_created_without_a_target_takes_the_level_default_aim() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let camera = session
            .dispatch(CAMERA_CREATE_ID, &camera_params(&session, "Camera"))
            .expect("create camera")
            .created_id()
            .expect("a camera id");
        let world = session.project().world_placement(camera).expect("the world placement");
        // The default aim looks along +Y pitched 20 degrees down about the right axis: level, with
        // no yaw and no bank about the lens normal (U212).
        let forward = world.transform_vector(-DVec3::Z);
        let wanted = DVec3::new(0.0, 20.0_f64.to_radians().cos(), -20.0_f64.to_radians().sin());
        assert!((forward - wanted).length() < 1.0e-9, "the camera looks 20 degrees down: {forward:?}");
        let right = world.transform_vector(DVec3::X);
        assert!((right - DVec3::X).length() < 1.0e-9, "the right axis is horizontal: {right:?}");
        let up = world.transform_vector(DVec3::Y);
        assert!(up.z > 0.9, "the horizon stays level: {up:?}");
    }

    #[test]
    fn a_light_created_with_look_at_and_aimed_by_command_emits_towards_the_target() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let root = session.project().root().id();
        let eye = DVec3::new(-2_000.0, 500.0, 800.0);
        let params = serde_json::to_value(LightCreate {
            parent: root,
            name: "Window".to_owned(),
            placement: Placement::new(eye, DQuat::IDENTITY).expect("a placement"),
            kind: LightKind::Area,
            color: [0.9, 0.95, 1.0],
            intensity: 40.0,
            size: LightSize::DEFAULT,
            look_at: Some([mm(0), mm(0), mm(0)]),
            temperature: LightNode::DEFAULT_TEMPERATURE,
            use_temperature: false,
            exposure: 0.0,
            cast_shadow: true,
            diffuse_factor: 1.0,
            specular_factor: 1.0,
            volume_factor: 1.0,
            volume_scatter: true,
            angle: LightNode::CREATION_ANGLE,
            radius: LightNode::CREATION_RADIUS,
            spot_size: LightNode::DEFAULT_SPOT_SIZE,
            spot_blend: LightNode::DEFAULT_SPOT_BLEND,
            area_shape: AreaShape::Rectangle,
            spread: LightNode::DEFAULT_SPREAD,
            normalize: false,
            portal: false,
        })
        .expect("params");
        let light =
            session.dispatch(LIGHT_CREATE_ID, &params).expect("the light is created").created_id().expect("an id");
        let world = session.project().world_placement(light).expect("world");
        let forward = world.transform_vector(-DVec3::Z);
        assert!(forward.dot(-eye.normalize()) > 1.0 - 1.0e-9, "the light emits along its local -Z towards the target");
        assert_eq!(world.translation(), eye);

        let other = [mm(1_000), mm(2_000), mm(0)];
        let aim = serde_json::to_value(LightAimSet { light, target: other }).expect("params");
        session.dispatch(LIGHT_AIM_SET_ID, &aim).expect("the light re-aims");
        let world = session.project().world_placement(light).expect("world");
        let forward = world.transform_vector(-DVec3::Z);
        let wanted = (DVec3::new(1_000.0, 2_000.0, 0.0) - eye).normalize();
        assert!(forward.dot(wanted) > 1.0 - 1.0e-9);

        let bad = serde_json::to_value(LightCreate {
            parent: root,
            name: "Bad".to_owned(),
            placement: Placement::new(eye, DQuat::IDENTITY).expect("a placement"),
            kind: LightKind::Sun,
            color: [1.0; 3],
            intensity: 1.0,
            size: LightSize::DEFAULT,
            look_at: Some([mm(-2_000), mm(500), mm(800)]),
            temperature: LightNode::DEFAULT_TEMPERATURE,
            use_temperature: false,
            exposure: 0.0,
            cast_shadow: true,
            diffuse_factor: 1.0,
            specular_factor: 1.0,
            volume_factor: 1.0,
            volume_scatter: true,
            angle: LightNode::CREATION_ANGLE,
            radius: LightNode::CREATION_RADIUS,
            spot_size: LightNode::DEFAULT_SPOT_SIZE,
            spot_blend: LightNode::DEFAULT_SPOT_BLEND,
            area_shape: AreaShape::Rectangle,
            spread: LightNode::DEFAULT_SPREAD,
            normalize: false,
            portal: false,
        })
        .expect("params");
        let error = session.dispatch(LIGHT_CREATE_ID, &bad).expect_err("a coincident light target is refused");
        assert!(error.to_string().contains("look_at"), "{error}");
    }

    #[test]
    fn a_spot_is_created_with_the_creation_defaults_and_every_setting_edits_in_one_revision() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let root = session.project().root().id();
        // A recipe written before the settings existed names only the four basic fields: the
        // creation command fills the rest with the documented creation defaults.
        let bare = serde_json::json!({
            "parent": root,
            "name": "Downlight",
            "placement": {"translation": [0, 0, 0], "rotation": [0, 0, 0, 1]},
            "kind": "spot",
            "color": [1.0, 0.95, 0.85],
            "intensity": 120.0,
            "size": {"width": 1000000, "height": 1000000}
        });
        let light = session.dispatch(LIGHT_CREATE_ID, &bare).expect("a spot").created_id().expect("an id");
        let node = session.project().light(light).expect("the light");
        assert_eq!(node.kind(), LightKind::Spot);
        assert_eq!(node.angle(), LightNode::CREATION_ANGLE, "a new sun-like default is 0.526 deg");
        assert_eq!(node.radius(), LightNode::CREATION_RADIUS, "a new lamp radius is 250 mm");
        assert_eq!(node.spot_size(), LightNode::DEFAULT_SPOT_SIZE);
        assert_eq!(node.spot_blend(), LightNode::DEFAULT_SPOT_BLEND);
        assert_eq!(node.temperature(), LightNode::DEFAULT_TEMPERATURE);
        assert!(!node.use_temperature() && node.cast_shadow());
        assert_eq!((node.diffuse_factor(), node.specular_factor(), node.volume_factor()), (1.0, 1.0, 1.0));
        assert!(node.volume_scatter(), "a new light scatters in dust by default");
        assert_eq!(node.area_shape(), AreaShape::Rectangle);
        assert_eq!(node.spread(), LightNode::DEFAULT_SPREAD);
        assert!(!node.normalize() && !node.portal());

        let before = session.project().revision();
        let edit = serde_json::json!({
            "light": light,
            "kind": "spot",
            "color": [1.0, 0.9, 0.8],
            "intensity": 200.0,
            "size": {"width": 1000000, "height": 1000000},
            "temperature": 3000.0,
            "use_temperature": true,
            "exposure": 1.25,
            "cast_shadow": false,
            "diffuse_factor": 0.7,
            "specular_factor": 0.6,
            "volume_factor": 0.5,
            "volume_scatter": false,
            "angle": 5000,
            "radius": 150000,
            "spot_size": 30000,
            "spot_blend": 0.35,
            "area_shape": "disk",
            "spread": 90000,
            "normalize": true,
            "portal": true
        });
        session.dispatch(LIGHT_PARAMS_SET_ID, &edit).expect("the settings land");
        let node = session.project().light(light).expect("the light");
        assert_eq!(session.project().revision(), before.checked_next().expect("one revision"));
        assert_eq!(node.temperature(), 3000.0);
        assert!(node.use_temperature());
        assert_eq!(node.exposure(), 1.25);
        assert!(!node.cast_shadow());
        assert_eq!(node.diffuse_factor(), 0.7);
        assert_eq!(node.specular_factor(), 0.6);
        assert_eq!(node.volume_factor(), 0.5);
        assert!(!node.volume_scatter());
        assert_eq!(node.angle().millidegrees(), 5_000);
        assert_eq!(node.radius().micrometres(), 150_000);
        assert_eq!(node.spot_size().millidegrees(), 30_000);
        assert_eq!(node.spot_blend(), 0.35);
        assert_eq!(node.area_shape(), AreaShape::Disk);
        assert_eq!(node.spread().millidegrees(), 90_000);
        assert!(node.normalize() && node.portal());

        // Each field outside its range is refused by name and writes nothing.
        for (key, value, word) in [
            ("temperature", serde_json::json!(100.0), "temperature"),
            ("exposure", serde_json::json!(99.0), "exposure"),
            ("diffuse_factor", serde_json::json!(2.0), "diffuse"),
            ("angle", serde_json::json!(-1), "angle"),
            ("radius", serde_json::json!(-1), "radius"),
            ("spot_size", serde_json::json!(0), "spot"),
            ("spot_blend", serde_json::json!(2.0), "blend"),
            ("spread", serde_json::json!(200000), "spread"),
        ] {
            let mut broken = edit.clone();
            broken[key] = value;
            let error = session.dispatch(LIGHT_PARAMS_SET_ID, &broken).expect_err("out of range");
            assert!(error.to_string().contains(word), "{key}: {error}");
        }
        assert_eq!(session.project().light(light).expect("the light").spot_size().millidegrees(), 30_000);
        session.undo().expect("one undo");
        assert_eq!(session.project().light(light).expect("the light").kind(), LightKind::Spot);
        assert_eq!(session.project().light(light).expect("the light").exposure(), 0.0);
    }

    #[test]
    fn the_room_preset_stages_five_named_lights_and_one_undo_takes_the_rig_back() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let root = session.project().root().id();
        let before = session.project().revision();
        let children = session.project().root().children().len();
        let params = serde_json::to_value(LightRigCreate {
            parent: root,
            preset: LightRigPreset::Room,
            centre: Some([mm(1_000), mm(1_000), mm(0)]),
        })
        .expect("params");
        let first = session
            .dispatch(LIGHT_RIG_CREATE_ID, &params)
            .expect("the rig is staged")
            .created_id()
            .expect("a light id");
        assert_eq!(session.project().revision().get(), before.get() + 1, "the whole rig is one revision");
        let lights = session.project().query(&model::NodeQuery::any().with_kind(model::StructuralKind::Light));
        assert_eq!(lights.len(), 5, "the room rig stages five lights");
        assert!(lights.contains(&first), "the outcome names the first light");
        let id_of = |name: &str| -> Id {
            lights
                .iter()
                .copied()
                .find(|id| session.project().light(*id).is_some_and(|light| light.name() == name))
                .expect("the named light")
        };
        let sun = session.project().light(id_of("Key sun")).expect("key sun");
        assert_eq!(sun.kind(), LightKind::Sun);
        assert_eq!(sun.intensity(), 2.5);
        let window = session.project().light(id_of("Window")).expect("window");
        assert_eq!(window.kind(), LightKind::Area);
        assert_eq!(window.intensity(), 40.0);
        assert_eq!(window.size().width().micrometres(), 1_200_000);
        assert_eq!(window.size().height().micrometres(), 1_400_000);
        let fill = session.project().light(id_of("Fill")).expect("fill");
        assert_eq!(fill.kind(), LightKind::Area);
        assert_eq!(fill.intensity(), 20.0);
        let ceiling = session.project().light(id_of("Ceiling")).expect("ceiling");
        assert_eq!(ceiling.kind(), LightKind::Point);
        assert_eq!(ceiling.intensity(), 60.0);
        let pendant = session.project().light(id_of("Pendant")).expect("pendant");
        assert_eq!(pendant.kind(), LightKind::Point);
        assert_eq!(pendant.intensity(), 40.0);

        // The window is aimed at the centre from its offset.
        let world = session.project().world_placement(id_of("Window")).expect("world");
        let eye = world.translation();
        assert!(
            (eye - DVec3::new(-1_200.0, 1_500.0, 800.0)).length() < 1.0e-9,
            "centre [1000, 1000, 0] plus offset [-2200, 500, 800]: {eye:?}"
        );
        let centre = DVec3::new(1_000.0, 1_000.0, 0.0);
        let forward = world.transform_vector(-DVec3::Z);
        assert!(forward.dot((centre - eye).normalize()) > 1.0 - 1.0e-9, "the window light faces the centre");

        session.undo().expect("one undo takes the rig back");
        assert!(session.project().query(&model::NodeQuery::any().with_kind(model::StructuralKind::Light)).is_empty());
        assert_eq!(session.project().root().children().len(), children, "every light is gone");
        assert!(!session.can_undo(), "the rig was one undo entry");
    }

    #[test]
    fn the_environment_and_a_lights_ies_are_commands_with_one_undo_entry_each() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let revision = session.project().revision();
        let sky = Environment::sky(
            units::Degrees::from_millidegrees(30_000),
            units::Degrees::from_millidegrees(90_000),
            2.0,
            1.0,
        )
        .expect("a sky");
        let params = serde_json::to_value(SceneEnvironmentSet { environment: sky.clone() }).expect("params");
        session.dispatch(SCENE_ENVIRONMENT_SET_ID, &params).expect("the environment command lands");
        assert_eq!(session.project().environment(), &sky);
        assert_eq!(session.project().revision().get(), revision.get() + 1);
        session.undo().expect("one undo entry");
        assert_eq!(session.project().environment(), &Environment::None);
        assert_eq!(session.project().revision().get(), revision.get() + 2, "undo moves the revision once");

        // A hostile environment is refused by name and writes nothing.
        let bad = serde_json::json!({
            "environment": {"kind": "hdri", "path": "studio.hdr", "rotation": 0, "intensity": -2.0}
        });
        let error = session.dispatch(SCENE_ENVIRONMENT_SET_ID, &bad).expect_err("a negative intensity");
        assert!(error.to_string().contains("intensity"), "{error}");
        assert_eq!(session.project().environment(), &Environment::None);

        // The light's IES profile is its own command and its own undo entry.
        let create = serde_json::to_value(LightCreate {
            parent: session.project().root().id(),
            name: "Lamp".to_owned(),
            placement: Placement::IDENTITY,
            kind: LightKind::Point,
            color: [1.0; 3],
            intensity: 100.0,
            size: LightSize::DEFAULT,
            look_at: None,
            temperature: LightNode::DEFAULT_TEMPERATURE,
            use_temperature: false,
            exposure: 0.0,
            cast_shadow: true,
            diffuse_factor: 1.0,
            specular_factor: 1.0,
            volume_factor: 1.0,
            volume_scatter: true,
            angle: LightNode::CREATION_ANGLE,
            radius: LightNode::CREATION_RADIUS,
            spot_size: LightNode::DEFAULT_SPOT_SIZE,
            spot_blend: LightNode::DEFAULT_SPOT_BLEND,
            area_shape: AreaShape::Rectangle,
            spread: LightNode::DEFAULT_SPREAD,
            normalize: false,
            portal: false,
        })
        .expect("params");
        let light = session.dispatch(LIGHT_CREATE_ID, &create).expect("a lamp").created_id().expect("an id");
        let profile = IesProfile::new(vec![0.0, 90.0], vec![0.0], vec![120.0, 0.0]).expect("a profile");
        let set = serde_json::to_value(LightIesSet { light, ies: Some(profile.clone()) }).expect("params");
        session.dispatch(LIGHT_IES_SET_ID, &set).expect("the profile lands");
        assert_eq!(session.project().light(light).and_then(LightNode::ies), Some(&profile));
        let cleared = serde_json::to_value(LightIesSet { light, ies: None }).expect("params");
        session.dispatch(LIGHT_IES_SET_ID, &cleared).expect("the profile clears");
        assert!(session.project().light(light).and_then(LightNode::ies).is_none());
        session.undo().expect("undo clears");
        assert_eq!(session.project().light(light).and_then(LightNode::ies), Some(&profile));
    }
}
