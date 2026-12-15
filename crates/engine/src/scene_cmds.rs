//! Commands for authored cameras and lights.
//!
//! A camera or a light is a scene object like any other node: it has a parent, a placement, typed
//! properties, selection and undo ([ADR 0036]). The built-in camera and key light are defaults,
//! not nodes, so these commands create or edit authored objects only.
//!
//! [ADR 0036]: ../docs/decisions/0036-cameras-and-lights-are-scene-objects.md

use model::{
    CameraLens, CameraProjection, CameraSize, Id, LightKind, LightNode, LightSize, LightSpec, Placement, Project,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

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
}

/// The `camera.create` command.
pub(crate) const CAMERA_CREATE: CommandSpec =
    CommandSpec::new::<CameraCreate>(CAMERA_CREATE_ID, CAMERA_CREATE_LABEL, camera_create_enabled, camera_create_run);

fn camera_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<CameraCreate>(params, CAMERA_CREATE_ID) else {
        return false;
    };
    session.project().is_container(params.parent) && !params.name.trim().is_empty() && params.projection.is_valid()
}

fn camera_create_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<CameraCreate>(params, CAMERA_CREATE_ID)?;
    validate_name(&params.name, CAMERA_CREATE_ID)?;
    let id = project.add_camera(params.parent, params.name, params.placement, params.projection)?;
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
    /// Directional sun, point light or rectangular emitter.
    pub kind: LightKind,
    /// Linear RGB colour, each component inside `0.0..=1.0`.
    pub color: [f32; 3],
    /// A sun's irradiance multiplier, or a point or area light's radiant power in watts.
    pub intensity: f32,
    /// The face of a rectangular emitter; the two other kinds carry the default and ignore it.
    pub size: LightSize,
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
        && valid_color(params.color)
        && valid_intensity(params.intensity)
        && valid_size(params.size)
}

fn light_create_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<LightCreate>(params, LIGHT_CREATE_ID)?;
    validate_name(&params.name, LIGHT_CREATE_ID)?;
    if !valid_color(params.color) {
        return Err(CommandError::InvalidParams {
            command: LIGHT_CREATE_ID,
            message: "colour must be finite and inside 0.0..=1.0".to_owned(),
        });
    }
    if !valid_intensity(params.intensity) {
        return Err(CommandError::InvalidParams {
            command: LIGHT_CREATE_ID,
            message: "intensity must be finite and non-negative".to_owned(),
        });
    }
    if !valid_size(params.size) {
        return Err(CommandError::InvalidParams { command: LIGHT_CREATE_ID, message: size_message() });
    }
    let spec = LightSpec { kind: params.kind, color: params.color, intensity: params.intensity, size: params.size };
    let id = project.add_light(params.parent, params.name, params.placement, spec)?;
    Ok(CommandOutcome::created(id))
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
    /// The aperture radius and the focus distance, validated on the way in.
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
            message: "an aperture of 0 to 500 mm of radius and a focus of 1 mm to 1 km".to_owned(),
        });
    }
    project.set_camera_lens(params.camera, params.lens)?;
    Ok(CommandOutcome::changed())
}

/// Whether a lens is inside both of its ranges, which the document checks again.
fn lens_is_valid(lens: CameraLens) -> bool {
    let aperture = lens.aperture().micrometres();
    let focus = lens.focus().micrometres();
    (0..=500_000).contains(&aperture) && (1_000..=1_000_000_000).contains(&focus)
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
    /// Directional sun, point light or rectangular emitter.
    pub kind: LightKind,
    /// Linear RGB colour, each component inside `0.0..=1.0`.
    pub color: [f32; 3],
    /// A sun's irradiance multiplier, or a point or area light's radiant power in watts.
    pub intensity: f32,
    /// The face of a rectangular emitter; the two other kinds carry the default and ignore it.
    pub size: LightSize,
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
    session.project().light(params.light).is_some()
        && valid_color(params.color)
        && valid_intensity(params.intensity)
        && valid_size(params.size)
}

fn light_params_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<LightParamsSet>(params, LIGHT_PARAMS_SET_ID)?;
    if !valid_color(params.color) {
        return Err(CommandError::InvalidParams {
            command: LIGHT_PARAMS_SET_ID,
            message: "colour must be finite and inside 0.0..=1.0".to_owned(),
        });
    }
    if !valid_intensity(params.intensity) {
        return Err(CommandError::InvalidParams {
            command: LIGHT_PARAMS_SET_ID,
            message: "intensity must be finite and non-negative".to_owned(),
        });
    }
    if !valid_size(params.size) {
        return Err(CommandError::InvalidParams { command: LIGHT_PARAMS_SET_ID, message: size_message() });
    }
    let spec = LightSpec { kind: params.kind, color: params.color, intensity: params.intensity, size: params.size };
    project.set_light_params(params.light, spec)?;
    Ok(CommandOutcome::changed())
}

fn valid_color(color: [f32; 3]) -> bool {
    color.iter().all(|value| value.is_finite() && (0.0..=1.0).contains(value))
}

fn valid_intensity(intensity: f32) -> bool {
    intensity.is_finite() && (0.0..=LightNode::MAX_INTENSITY).contains(&intensity)
}

/// Whether a rectangle's two sides are inside the document's own range.
fn valid_size(size: LightSize) -> bool {
    let side = |value: units::Length| (LightSize::MIN..=LightSize::MAX).contains(&value);
    side(size.width()) && side(size.height())
}

/// The sentence a face outside the range is refused with.
fn size_message() -> String {
    format!(
        "a light's face must be at least {} mm and at most {} mm a side",
        LightSize::MIN.micrometres() / 1_000,
        LightSize::MAX.micrometres() / 1_000
    )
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
        let root = session.project().root().id();
        let wrong = serde_json::to_value(CameraLensSet { camera: root, lens }).expect("params");
        assert!(session.dispatch(CAMERA_LENS_SET_ID, &wrong).is_err(), "a container has no lens");
        assert_eq!(session.project().camera(camera).expect("camera").lens(), lens, "a refusal writes nothing");
        assert_eq!(session.project().revision(), before.checked_next().expect("one revision"));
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
        assert_eq!(session.project().camera(camera).expect("camera").placement(), Placement::IDENTITY);
    }
}
