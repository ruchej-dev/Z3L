//! Commands that create free-form geometry objects.
//!
//! A primitive stores the parameters that built it, so a sphere is edited by its radius rather than
//! by rewriting its vertices; the mesh is derived and `object.collapse` bakes it ([ADR 0054]). A
//! constructive object starts from a contour extruded by one feature; its mesh is derived too, and
//! `object.collapse` bakes it ([ADR 0037]). Every command allocates the object id, builds the
//! payload in the object's local frame and places it under a container in one revision.
//!
//! [ADR 0037]: ../docs/decisions/0037-a-geometry-object-is-a-mesh-or-a-feature-history.md
//! [ADR 0054]: ../docs/decisions/0054-a-primitive-keeps-the-parameters-that-built-it.md

use mesh::{evaluate_constructive, evaluate_primitive, evaluate_profile_member};
use model::{
    Boolean, BooleanOp, BooleanTool, Constructive, Contour, FrameAnchor, Geometry, Id, Mesh, MeshAsset, Path,
    Placement, Primitive, PrimitiveShape, Project, ProjectError, ToolBody, rebase_origin_at,
};
use param::validate_extrusion_contour;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use units::Length;

use crate::commands::{CommandError, CommandOutcome, CommandSpec, Deps};
use crate::node_cmds::{parse, validate_name};
use crate::session::Session;
use text::Message;

/// Stable id of the primitive creation command.
pub const OBJECT_PRIMITIVE_CREATE_ID: &str = "object.primitive.create";

/// User-facing label of the primitive creation command.
pub const OBJECT_PRIMITIVE_CREATE_LABEL: Message = Message::CmdCreatePrimitive;

/// Stable id of the primitive parameter replacement command.
pub const OBJECT_PRIMITIVE_REPLACE_ID: &str = "object.primitive.replace";

/// User-facing label of the primitive parameter replacement command.
pub const OBJECT_PRIMITIVE_REPLACE_LABEL: Message = Message::CmdReplacePrimitive;

/// The primitive shapes the command can build, re-exported from the document payload.
pub use model::{MAX_PRIMITIVE_SIZE, PrimitiveKind};

/// Parameters for `object.primitive.create`.
///
/// The payload is the validated parameter set itself, not a kind and one extent: a box is drawn
/// with three independent sides, so the caller names the shape it built and the command stores it
/// as it stands (ADR 0101). A sphere, a cylinder and an equal-sided box are built from the creation
/// size by [`Primitive::from_kind`].
///
/// [ADR 0101]: ../docs/decisions/0101-a-frame-and-a-box-are-one-tool.md
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectPrimitiveCreate {
    /// Id of the container that receives the new object.
    pub parent: Id,
    /// User-visible name; it must contain a non-whitespace character.
    pub name: String,
    /// The validated shape and its parameters.
    pub primitive: PrimitiveShape,
    /// Placement relative to the parent container: the box's base corner sits on it.
    pub placement: Placement,
}

/// The `object.primitive.create` command.
pub(crate) const OBJECT_PRIMITIVE_CREATE: CommandSpec = CommandSpec::new::<ObjectPrimitiveCreate>(
    OBJECT_PRIMITIVE_CREATE_ID,
    OBJECT_PRIMITIVE_CREATE_LABEL,
    object_primitive_create_enabled,
    object_primitive_create_run,
);

fn object_primitive_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectPrimitiveCreate>(params, OBJECT_PRIMITIVE_CREATE_ID) else {
        return false;
    };
    !params.name.trim().is_empty() && session.project().is_container(params.parent)
}

fn object_primitive_create_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectPrimitiveCreate>(params, OBJECT_PRIMITIVE_CREATE_ID)?;
    validate_name(&params.name, OBJECT_PRIMITIVE_CREATE_ID)?;
    let body = Primitive::from_shape(params.primitive);
    let id = project.add_object(params.parent, params.name, params.placement, Geometry::Primitive(body))?;
    Ok(CommandOutcome::created(id))
}

/// Parameters for `object.primitive.replace`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectPrimitiveReplace {
    /// The parametric primitive whose parameters change.
    pub object: Id,
    /// The validated parameters to store; the shape kind is part of the payload.
    pub primitive: PrimitiveShape,
}

/// The `object.primitive.replace` command.
pub(crate) const OBJECT_PRIMITIVE_REPLACE: CommandSpec = CommandSpec::new::<ObjectPrimitiveReplace>(
    OBJECT_PRIMITIVE_REPLACE_ID,
    OBJECT_PRIMITIVE_REPLACE_LABEL,
    object_primitive_replace_enabled,
    object_primitive_replace_run,
);

fn object_primitive_replace_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectPrimitiveReplace>(params, OBJECT_PRIMITIVE_REPLACE_ID) else {
        return false;
    };
    session.project().object_primitive(params.object).is_ok()
}

fn object_primitive_replace_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectPrimitiveReplace>(params, OBJECT_PRIMITIVE_REPLACE_ID)?;
    project.set_object_primitive(params.object, params.primitive)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the extrusion creation command.
pub const OBJECT_EXTRUDE_CREATE_ID: &str = "object.extrude.create";

/// User-facing label of the extrusion creation command.
pub const OBJECT_EXTRUDE_CREATE_LABEL: Message = Message::CmdCreateExtrusion;

/// Parameters for `object.extrude.create`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectExtrudeCreate {
    /// Id of the container that receives the new object.
    pub parent: Id,
    /// User-visible name; it must contain a non-whitespace character.
    pub name: String,
    /// Closed flat contour in the frame of `placement`; the command moves it so its creation pivot
    /// becomes the object's local zero.
    pub contour: Contour,
    /// Positive extrusion height along `+Z`, in micrometres.
    pub height: Length,
    /// Placement relative to the parent container.
    pub placement: Placement,
}

/// The `object.extrude.create` command.
pub(crate) const OBJECT_EXTRUDE_CREATE: CommandSpec = CommandSpec::new::<ObjectExtrudeCreate>(
    OBJECT_EXTRUDE_CREATE_ID,
    OBJECT_EXTRUDE_CREATE_LABEL,
    object_extrude_create_enabled,
    object_extrude_create_run,
);

pub(crate) fn valid_extrusion_height(height: Length) -> bool {
    height.is_positive() && height.micrometres() <= model::MAX_CONTOUR_COORDINATE.micrometres()
}

fn object_extrude_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectExtrudeCreate>(params, OBJECT_EXTRUDE_CREATE_ID) else {
        return false;
    };
    !params.name.trim().is_empty()
        && valid_extrusion_height(params.height)
        && session.project().is_container(params.parent)
        && validate_extrusion_contour(&params.contour).is_ok()
}

fn object_extrude_create_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectExtrudeCreate>(params, OBJECT_EXTRUDE_CREATE_ID)?;
    validate_name(&params.name, OBJECT_EXTRUDE_CREATE_ID)?;
    if !valid_extrusion_height(params.height) {
        return Err(CommandError::InvalidParams {
            command: OBJECT_EXTRUDE_CREATE_ID,
            message: format!(
                "height must be positive and at most {} micrometres",
                model::MAX_CONTOUR_COORDINATE.micrometres()
            ),
        });
    }
    evaluate_contour(OBJECT_EXTRUDE_CREATE_ID, &params.contour)?;
    let rebased = rebase_origin_at(params.contour, params.placement, FrameAnchor::CreationOrigin).map_err(|error| {
        CommandError::InvalidParams { command: OBJECT_EXTRUDE_CREATE_ID, message: error.to_string() }
    })?;
    let constructive = Constructive::extrude(rebased.content.into(), params.height).map_err(ProjectError::from)?;
    let id = project.add_object(params.parent, params.name, rebased.placement, Geometry::Constructive(constructive))?;
    Ok(CommandOutcome::created(id))
}

/// Refuses a contour the render mesh cannot hold, before anything is stored.
///
/// A contour is valid as a ring but still too detailed for the one face its extrusion cap becomes;
/// storing it would leave an object that evaluates to an error and draws nothing.
fn evaluate_contour(command: &'static str, contour: &Contour) -> Result<(), CommandError> {
    validate_extrusion_contour(contour)
        .map_err(|error| CommandError::Evaluation { command, message: error.to_string() })
}

/// Stable id of the box creation command.
pub const OBJECT_CUBOID_CREATE_ID: &str = "object.cuboid.create";

/// User-facing label of the box creation command.
///
/// It is the ribbon cell's own message: a caller reading `command_list` finds the shape by the word
/// the button prints, and one word belongs to one id (X105).
pub const OBJECT_CUBOID_CREATE_LABEL: Message = Message::ToolBox;

/// Parameters for `object.cuboid.create`.
///
/// Three independent sides, because that is what a maker means by a box — the same three numbers the
/// retired cuboid carried (ADR 0138). The body is the constructive object a drawn box is, so the card,
/// the contour edit and a body boolean see one payload rather than a second way to store a box.
///
/// The placement puts the drawn box's minimum corner at its translation — a caller that measures a
/// body from the corner it was given keeps the number it computed. The ring itself is rebased to its
/// own centre, because a closed ring anchors at its bounds centre (ADR 0082), which is the anchor a
/// drawn box already has (ADR 0138): the node's local zero is the centre of the base face, so
/// `bounds` reports the body around it and the placement carries the difference.
///
/// [ADR 0082]: ../docs/decisions/0082-the-local-zero-is-the-creation-anchor.md
/// [ADR 0138]: ../docs/decisions/0138-a-solid-body-is-a-drawn-profile-swept-on-z.md
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectCuboidCreate {
    /// Id of the container that receives the new object.
    pub parent: Id,
    /// User-visible name; it must contain a non-whitespace character.
    pub name: String,
    /// Extent along the local `+X`, in micrometres.
    pub width: Length,
    /// Extent along the local `+Y`, in micrometres.
    pub depth: Length,
    /// Extent along the local `+Z`, which is the extrusion height, in micrometres.
    pub height: Length,
    /// Placement relative to the parent container.
    pub placement: Placement,
}

/// The `object.cuboid.create` command.
pub(crate) const OBJECT_CUBOID_CREATE: CommandSpec = CommandSpec::new::<ObjectCuboidCreate>(
    OBJECT_CUBOID_CREATE_ID,
    OBJECT_CUBOID_CREATE_LABEL,
    object_cuboid_create_enabled,
    object_cuboid_create_run,
);

/// Whether one side of a box can be stored.
///
/// A side is a box dimension, not a coordinate: the shortest one the gesture can draw is a micrometre
/// and the longest is the contour ceiling, so the command refuses exactly what a drawn ring would —
/// no side is negative, none is zero and none leaves the document's range.
fn valid_body_extent(side: Length) -> bool {
    side.is_positive() && side.micrometres() <= model::MAX_CONTOUR_COORDINATE.micrometres()
}

fn object_cuboid_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectCuboidCreate>(params, OBJECT_CUBOID_CREATE_ID) else {
        return false;
    };
    !params.name.trim().is_empty()
        && valid_body_extent(params.width)
        && valid_body_extent(params.depth)
        && valid_body_extent(params.height)
        && session.project().is_container(params.parent)
}

fn object_cuboid_create_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectCuboidCreate>(params, OBJECT_CUBOID_CREATE_ID)?;
    validate_name(&params.name, OBJECT_CUBOID_CREATE_ID)?;
    for (field, side) in [("width", params.width), ("depth", params.depth), ("height", params.height)] {
        if !valid_body_extent(side) {
            return Err(CommandError::InvalidParams {
                command: OBJECT_CUBOID_CREATE_ID,
                message: format!(
                    "{field} must be positive and at most {} micrometres",
                    model::MAX_CONTOUR_COORDINATE.micrometres()
                ),
            });
        }
    }
    // The base rectangle is the profile the gesture draws and the body is its one sweep, so a box made
    // by a command and a box drawn by hand are the same payload (ADR 0138). The ring is rebased to its
    // own centre, which is where a closed ring anchors, instead of restating that rule here.
    let path = Path::rectangle([Length::ZERO, Length::ZERO], [params.width, params.depth]).map_err(|error| {
        CommandError::InvalidParams { command: OBJECT_CUBOID_CREATE_ID, message: error.to_string() }
    })?;
    let rebased = rebase_origin_at(path, params.placement, FrameAnchor::CreationOrigin).map_err(|error| {
        CommandError::InvalidParams { command: OBJECT_CUBOID_CREATE_ID, message: error.to_string() }
    })?;
    let constructive = Constructive::extrude(rebased.content, params.height).map_err(ProjectError::from)?;
    let id = project.add_object(params.parent, params.name, rebased.placement, Geometry::Constructive(constructive))?;
    Ok(CommandOutcome::created(id))
}

/// Stable id of the cylinder creation command.
pub const OBJECT_CYLINDER_CREATE_ID: &str = "object.cylinder.create";

/// User-facing label of the cylinder creation command: the ribbon cylinder cell's own word.
pub const OBJECT_CYLINDER_CREATE_LABEL: Message = Message::ToolCylinder;

/// Parameters for `object.cylinder.create`.
///
/// The cylinder is the constructive body a drawn circle is: a closed polygonal base ring of
/// `segments` sides at `radius`, swept along local `+Z` by `height` (ADR 0138). The ring is rebased
/// to its bounds centre like every closed ring (ADR 0082), so the local zero is the centre of the
/// base and the placement puts that centre in the parent frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectCylinderCreate {
    /// Id of the container that receives the new object.
    pub parent: Id,
    /// User-visible name; it must contain a non-whitespace character.
    pub name: String,
    /// Base radius, in micrometres.
    pub radius: Length,
    /// Extent along the local `+Z`, which is the extrusion height, in micrometres.
    pub height: Length,
    /// Number of polygon sides in the base ring, from 3 to 128.
    pub segments: u32,
    /// Placement relative to the parent container.
    pub placement: Placement,
}

/// The `object.cylinder.create` command.
pub(crate) const OBJECT_CYLINDER_CREATE: CommandSpec = CommandSpec::new::<ObjectCylinderCreate>(
    OBJECT_CYLINDER_CREATE_ID,
    OBJECT_CYLINDER_CREATE_LABEL,
    object_cylinder_create_enabled,
    object_cylinder_create_run,
);

fn valid_cylinder_segments(segments: u32) -> bool {
    (model::MIN_POLYGON_SIDES..=model::MAX_POLYGON_SIDES).contains(&segments)
}

fn object_cylinder_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectCylinderCreate>(params, OBJECT_CYLINDER_CREATE_ID) else {
        return false;
    };
    !params.name.trim().is_empty()
        && valid_body_extent(params.radius)
        && valid_body_extent(params.height)
        && valid_cylinder_segments(params.segments)
        && session.project().is_container(params.parent)
}

fn object_cylinder_create_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectCylinderCreate>(params, OBJECT_CYLINDER_CREATE_ID)?;
    validate_name(&params.name, OBJECT_CYLINDER_CREATE_ID)?;
    for (field, value) in [("radius", params.radius), ("height", params.height)] {
        if !valid_body_extent(value) {
            return Err(CommandError::InvalidParams {
                command: OBJECT_CYLINDER_CREATE_ID,
                message: format!(
                    "{field} must be positive and at most {} micrometres",
                    model::MAX_CONTOUR_COORDINATE.micrometres()
                ),
            });
        }
    }
    if !valid_cylinder_segments(params.segments) {
        return Err(CommandError::InvalidParams {
            command: OBJECT_CYLINDER_CREATE_ID,
            message: format!("segments must be between {} and {}", model::MIN_POLYGON_SIDES, model::MAX_POLYGON_SIDES),
        });
    }
    let path =
        Path::regular_polygon([Length::ZERO, Length::ZERO], [params.radius, Length::ZERO], params.segments).map_err(
            |error| CommandError::InvalidParams { command: OBJECT_CYLINDER_CREATE_ID, message: error.to_string() },
        )?;
    let rebased = rebase_origin_at(path, params.placement, FrameAnchor::CreationOrigin).map_err(|error| {
        CommandError::InvalidParams { command: OBJECT_CYLINDER_CREATE_ID, message: error.to_string() }
    })?;
    let constructive = Constructive::extrude(rebased.content, params.height).map_err(ProjectError::from)?;
    let id = project.add_object(params.parent, params.name, rebased.placement, Geometry::Constructive(constructive))?;
    Ok(CommandOutcome::created(id))
}

/// Stable id of the contour replacement command.
pub const OBJECT_CONTOUR_REPLACE_ID: &str = "object.contour.replace";

/// User-facing label of the contour replacement command.
pub const OBJECT_CONTOUR_REPLACE_LABEL: Message = Message::CmdReplaceContour;

/// Parameters for `object.contour.replace`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectContourReplace {
    /// The constructive object whose path changes.
    pub object: Id,
    /// The new closed path the body owns.
    pub path: Path,
}

/// The `object.contour.replace` command.
pub(crate) const OBJECT_CONTOUR_REPLACE: CommandSpec = CommandSpec::new::<ObjectContourReplace>(
    OBJECT_CONTOUR_REPLACE_ID,
    OBJECT_CONTOUR_REPLACE_LABEL,
    object_contour_replace_enabled,
    object_contour_replace_run,
);

fn object_contour_replace_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectContourReplace>(params, OBJECT_CONTOUR_REPLACE_ID) else {
        return false;
    };
    session.project().object(params.object).is_some_and(|object| object.geometry().as_constructive().is_some())
        && extrusion_path_ready(&params.path).is_ok()
}

fn object_contour_replace_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectContourReplace>(params, OBJECT_CONTOUR_REPLACE_ID)?;
    // Validate the new ring before the document changes: a path that is not a ring or whose cap
    // the mesh cannot hold would leave a body that evaluates to an error and renders nothing.
    let contour = extrusion_path_ready(&params.path)?;
    evaluate_contour(OBJECT_CONTOUR_REPLACE_ID, &contour)?;
    project.set_object_body_path(params.object, params.path)?;
    Ok(CommandOutcome::changed())
}

/// The ring an extrudable path encloses, or the reason the command cannot store it.
///
/// An open chain has no ring, so the refusal names the path rather than a ring rule.
fn extrusion_path_ready(path: &Path) -> Result<Contour, CommandError> {
    path.to_contour().map_err(|error| CommandError::InvalidParams {
        command: OBJECT_CONTOUR_REPLACE_ID,
        message: format!("the body path must be a closed ring: {error}"),
    })
}

/// Stable id of the in-place path extrusion command.
pub const OBJECT_PATH_EXTRUDE_ID: &str = "object.path.extrude";

/// User-facing label of the path extrusion command.
pub const OBJECT_PATH_EXTRUDE_LABEL: Message = Message::CmdExtrudeDrawing;

/// Parameters for `object.path.extrude`.
///
/// The node is a drawing of one ring or of several: a path becomes one body in place, and a
/// contour set becomes one body per ring, the node itself keeping the first (X100).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectPathExtrude {
    /// The drawing node that becomes the body or the bodies.
    pub object: Id,
    /// Positive extrusion height along `+Z`, in micrometres.
    pub height: Length,
}

/// The `object.path.extrude` command.
pub(crate) const OBJECT_PATH_EXTRUDE: CommandSpec = CommandSpec::new::<ObjectPathExtrude>(
    OBJECT_PATH_EXTRUDE_ID,
    OBJECT_PATH_EXTRUDE_LABEL,
    object_path_extrude_enabled,
    object_path_extrude_run,
);

fn object_path_extrude_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectPathExtrude>(params, OBJECT_PATH_EXTRUDE_ID) else {
        return false;
    };
    // A set's every ring has to hold the one face its cap becomes, so a ring the mesh cannot carry
    // switches the cell off instead of leaving a body that evaluates to an error (X100).
    valid_extrusion_height(params.height)
        && extrusion_rings(session.project(), params.object)
            .is_ok_and(|rings| rings.iter().all(|ring| validate_extrusion_contour(ring).is_ok()))
}

fn object_path_extrude_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectPathExtrude>(params, OBJECT_PATH_EXTRUDE_ID)?;
    if !valid_extrusion_height(params.height) {
        return Err(CommandError::InvalidParams {
            command: OBJECT_PATH_EXTRUDE_ID,
            message: format!(
                "height must be positive and at most {} micrometres",
                model::MAX_CONTOUR_COORDINATE.micrometres()
            ),
        });
    }
    let rings = extrusion_rings(project, params.object)?;
    for ring in &rings {
        evaluate_contour(OBJECT_PATH_EXTRUDE_ID, ring)?;
    }
    // A set becomes one body per ring and a path becomes one body in place; one command, because
    // both are the same drawing and the cell that runs it does not ask which one it holds (X100).
    if project.object_contours(params.object).is_ok() {
        project.extrude_object_contours(params.object, params.height)?;
    } else {
        project.extrude_object_path(params.object, params.height)?;
    };
    Ok(CommandOutcome::changed())
}

/// The rings an extrudable drawing holds, one body each.
///
/// A path is one ring and a contour set is one ring per piece a boolean left, so the cell and the
/// command read both payloads the same way; a node with another payload is refused as a path, which
/// is the payload the command has always named.
fn extrusion_rings(project: &Project, id: Id) -> Result<Vec<Contour>, CommandError> {
    let ring = |path: &Path| {
        path.to_contour().map_err(|error| CommandError::InvalidParams {
            command: OBJECT_PATH_EXTRUDE_ID,
            message: format!("the path must be a closed ring: {error}"),
        })
    };
    let object = project.object(id).ok_or(ProjectError::NodeNotFound { id })?;
    let geometry = object.geometry();
    if let Some(path) = geometry.as_path() {
        return ring(path).map(|contour| vec![contour]);
    }
    if let Some(set) = geometry.as_contours() {
        return set.paths().iter().map(ring).collect();
    }
    Err(ProjectError::NotAPathObject { id }.into())
}

/// Stable id of the extrusion height command.
pub const OBJECT_EXTRUDE_HEIGHT_SET_ID: &str = "object.extrude.height.set";

/// User-facing label of the extrusion height command.
pub const OBJECT_EXTRUDE_HEIGHT_SET_LABEL: Message = Message::CmdSetExtrusionHeight;

/// Parameters for `object.extrude.height.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectExtrudeHeightSet {
    /// The constructive object whose extrusion height changes.
    pub object: Id,
    /// Positive extrusion height along `+Z`, in micrometres.
    pub height: Length,
}

/// The `object.extrude.height.set` command.
pub(crate) const OBJECT_EXTRUDE_HEIGHT_SET: CommandSpec = CommandSpec::new::<ObjectExtrudeHeightSet>(
    OBJECT_EXTRUDE_HEIGHT_SET_ID,
    OBJECT_EXTRUDE_HEIGHT_SET_LABEL,
    object_extrude_height_set_enabled,
    object_extrude_height_set_run,
);

fn object_extrude_height_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectExtrudeHeightSet>(params, OBJECT_EXTRUDE_HEIGHT_SET_ID) else {
        return false;
    };
    valid_extrusion_height(params.height)
        && session
            .project()
            .object(params.object)
            .is_some_and(|object| object.geometry().as_constructive().is_some_and(|body| body.height().is_some()))
}

fn object_extrude_height_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectExtrudeHeightSet>(params, OBJECT_EXTRUDE_HEIGHT_SET_ID)?;
    if !valid_extrusion_height(params.height) {
        return Err(CommandError::InvalidParams {
            command: OBJECT_EXTRUDE_HEIGHT_SET_ID,
            message: format!(
                "height must be positive and at most {} micrometres",
                model::MAX_CONTOUR_COORDINATE.micrometres()
            ),
        });
    }
    project.set_object_extrusion_height(params.object, params.height)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the boolean-step command.
pub const OBJECT_BOOLEAN_SET_ID: &str = "object.boolean.set";

/// User-facing label of the boolean-step command.
pub const OBJECT_BOOLEAN_SET_LABEL: Message = Message::CmdSetBoolean;

/// Parameters for `object.boolean.set`.
///
/// The step is appended to the target's history, so it applies to the body the previous features
/// built, and it freezes the cutter's shape at this moment: the result is a body of its own that a
/// later edit to the source never changes (ADR 0197).
///
/// The cutter is spent by the operation — it leaves the tree in the same revision and the same undo
/// entry, which is what leaves one body behind — unless the maker marked it as a tool, because a
/// tool is what a workshop owns and applies again ([`model::Object::is_tool`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectBooleanSet {
    /// The constructive body that gains the step.
    pub object: Id,
    /// The operation the step applies.
    pub op: BooleanOp,
    /// The constructive object whose solid is the second operand and, unless it is marked a tool,
    /// the object this command spends.
    pub tool: Id,
}

/// The `object.boolean.set` command.
pub(crate) const OBJECT_BOOLEAN_SET: CommandSpec = CommandSpec::new::<ObjectBooleanSet>(
    OBJECT_BOOLEAN_SET_ID,
    OBJECT_BOOLEAN_SET_LABEL,
    object_boolean_set_enabled,
    object_boolean_set_run,
);

fn object_boolean_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectBooleanSet>(params, OBJECT_BOOLEAN_SET_ID) else {
        return false;
    };
    let project = session.project();
    params.object != params.tool
        && is_solid_body(project, params.object)
        && is_solid_body(project, params.tool)
        && cutter_shape(project, params).is_ok()
}

/// Whether a node is a solid body: a drawn body, a primitive or a baked mesh, and nothing else.
///
/// All three are bodies: a drawn one is a ring swept on Z with a history of steps, a primitive is a
/// shape's parameters with the steps cut from it, and a mesh is a closed triangle surface — a
/// supplier's imported hinge among them — which is the application's own body like the other two
/// (ADR 0197, ADR 0208, ADR 0264). A panel is not one of them: it is a board with an outline,
/// banding and machining, and it never joins a boolean.
fn is_solid_body(project: &Project, id: Id) -> bool {
    project.object(id).is_some_and(|object| {
        let geometry = object.geometry();
        geometry.as_constructive().is_some() || geometry.as_primitive().is_some() || geometry.as_mesh().is_some()
    })
}

/// The body a boolean freezes as its tool, as the document stores it.
fn tool_body(project: &Project, id: Id) -> Option<ToolBody> {
    let geometry = project.object(id)?.geometry();
    if let Some(body) = geometry.as_constructive() {
        return Some(ToolBody::Constructive(body.clone()));
    }
    if let Some(body) = geometry.as_primitive() {
        return Some(ToolBody::Primitive(body.clone()));
    }
    geometry.as_mesh_asset().map(|asset| ToolBody::Mesh(asset.clone()))
}

/// The cutter's shape as the step freezes it, in the target's own frame, named as the source is.
///
/// The tool is resolved here and nowhere else: the step stores a value, so nothing downstream can
/// depend on a node that may be spent, moved or renamed a moment later (ADR 0197).
fn cutter_shape(project: &Project, params: ObjectBooleanSet) -> Result<BooleanTool, CommandError> {
    let invalid = |message: String| CommandError::InvalidParams { command: OBJECT_BOOLEAN_SET_ID, message };
    if params.object == params.tool {
        return Err(CommandError::Model(ProjectError::BooleanToolIsTheTarget { id: params.object }));
    }
    if !is_solid_body(project, params.object) {
        return Err(CommandError::Model(ProjectError::NotASolidBody { id: params.object }));
    }
    let tool = project
        .object(params.tool)
        .ok_or(CommandError::Model(ProjectError::BooleanToolNotABody { id: params.tool }))?;
    let Some(shape) = tool_body(project, params.tool) else {
        return Err(CommandError::Model(ProjectError::BooleanToolNotABody { id: params.tool }));
    };
    let world =
        project.world_placement(params.tool).ok_or_else(|| invalid("the cutter has no world frame".to_owned()))?;
    let placement = project.placement_in_parent(params.object, world).map_err(CommandError::Model)?;
    BooleanTool::new(tool.name(), shape, placement).map_err(|error| invalid(error.to_string()))
}

fn object_boolean_set_run(
    project: &mut Project,
    deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectBooleanSet>(params, OBJECT_BOOLEAN_SET_ID)?;
    let tool = cutter_shape(project, params)?;
    // A cutter the maker did not mark as a tool is spent by the operation, so the result is one
    // body rather than a body and the shape that cut it.
    let keep = project.object(params.tool).is_some_and(|object| object.is_tool());
    let consume = if keep { None } else { Some(params.tool) };
    let boolean = Boolean::new(params.op, tool);
    // A baked body has no history to append the step to: the operation is applied once through the
    // session's kernel service and the result becomes the body, so the document holds the cut
    // payload and no parameter (W2, ADR 0266). Every other body keeps the step.
    let baked =
        project.object(params.object).and_then(|object| object.geometry().as_mesh_asset()).map(|asset| asset.to_mesh());
    match baked {
        Some(base) => {
            let cut = deps.mesh_boolean.boolean(&base, &boolean).map_err(|error| CommandError::Evaluation {
                command: OBJECT_BOOLEAN_SET_ID,
                message: error.to_string(),
            })?;
            project.replace_mesh_body(params.object, cut, consume)?;
        }
        None => {
            project.apply_boolean(params.object, boolean, consume)?;
        }
    }
    Ok(CommandOutcome::changed())
}

/// Stable id of the tool-mark command.
pub const OBJECT_TOOL_SET_ID: &str = "object.tool.set";

/// User-facing label of the tool-mark command.
pub const OBJECT_TOOL_SET_LABEL: Message = Message::CmdSetToolMark;

/// Parameters for `object.tool.set`.
///
/// The mark says what a body is for: a **tool** passes through parts, survives the boolean it takes
/// part in and may be applied again (ADR 0197). It is a property of the object and nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectToolSet {
    /// The geometry object whose mark changes.
    pub object: Id,
    /// Whether the body is a tool.
    pub tool: bool,
}

/// The `object.tool.set` command.
pub(crate) const OBJECT_TOOL_SET: CommandSpec = CommandSpec::new::<ObjectToolSet>(
    OBJECT_TOOL_SET_ID,
    OBJECT_TOOL_SET_LABEL,
    object_tool_set_enabled,
    object_tool_set_run,
);

fn object_tool_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectToolSet>(params, OBJECT_TOOL_SET_ID) else {
        return false;
    };
    session.project().object(params.object).is_some()
}

fn object_tool_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectToolSet>(params, OBJECT_TOOL_SET_ID)?;
    project.set_object_tool(params.object, params.tool)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the boolean-step removal command.
pub const OBJECT_BOOLEAN_REMOVE_ID: &str = "object.boolean.remove";

/// User-facing label of the boolean-step removal command.
pub const OBJECT_BOOLEAN_REMOVE_LABEL: Message = Message::CmdRemoveBoolean;

/// Parameters for `object.boolean.remove`.
///
/// The index is a position in the feature history; index zero is the body's own extrusion and is
/// refused, because removing it would leave a history with nothing to build.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectBooleanRemove {
    /// The constructive body whose history changes.
    pub object: Id,
    /// The position of the step in the history.
    pub index: usize,
}

/// The `object.boolean.remove` command.
pub(crate) const OBJECT_BOOLEAN_REMOVE: CommandSpec = CommandSpec::new::<ObjectBooleanRemove>(
    OBJECT_BOOLEAN_REMOVE_ID,
    OBJECT_BOOLEAN_REMOVE_LABEL,
    object_boolean_remove_enabled,
    object_boolean_remove_run,
);

fn object_boolean_remove_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectBooleanRemove>(params, OBJECT_BOOLEAN_REMOVE_ID) else {
        return false;
    };
    session
        .project()
        .object(params.object)
        .and_then(|object| object.geometry().as_constructive())
        .is_some_and(|body| matches!(body.features().get(params.index), Some(model::Feature::Boolean(_))))
}

fn object_boolean_remove_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectBooleanRemove>(params, OBJECT_BOOLEAN_REMOVE_ID)?;
    project.remove_object_boolean(params.object, params.index)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the path creation command.
pub const OBJECT_PATH_CREATE_ID: &str = "object.path.create";

/// User-facing label of the path creation command.
pub const OBJECT_PATH_CREATE_LABEL: Message = Message::CmdCreatePath;

/// Parameters for `object.path.create`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectPathCreate {
    /// Id of the container that receives the new object.
    pub parent: Id,
    /// User-visible name; it must contain a non-whitespace character.
    pub name: String,
    /// Open or closed chain of line and arc segments, in the frame of `placement`; the command moves
    /// it so its creation pivot becomes the object's local zero.
    pub path: Path,
    /// Placement relative to the parent container.
    pub placement: Placement,
}

/// The `object.path.create` command.
pub(crate) const OBJECT_PATH_CREATE: CommandSpec = CommandSpec::new::<ObjectPathCreate>(
    OBJECT_PATH_CREATE_ID,
    OBJECT_PATH_CREATE_LABEL,
    object_path_create_enabled,
    object_path_create_run,
);

fn object_path_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectPathCreate>(params, OBJECT_PATH_CREATE_ID) else {
        return false;
    };
    !params.name.trim().is_empty() && session.project().is_container(params.parent)
}

fn object_path_create_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectPathCreate>(params, OBJECT_PATH_CREATE_ID)?;
    validate_name(&params.name, OBJECT_PATH_CREATE_ID)?;
    let rebased = rebase_origin_at(params.path, params.placement, FrameAnchor::CreationOrigin)
        .map_err(|error| CommandError::InvalidParams { command: OBJECT_PATH_CREATE_ID, message: error.to_string() })?;
    let id = project.add_object(params.parent, params.name, rebased.placement, Geometry::Path(rebased.content))?;
    Ok(CommandOutcome::created(id))
}

/// Stable id of the path replacement command.
pub const OBJECT_PATH_REPLACE_ID: &str = "object.path.replace";

/// User-facing label of the path replacement command.
pub const OBJECT_PATH_REPLACE_LABEL: Message = Message::CmdReplacePath;

/// Parameters for `object.path.replace`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectPathReplace {
    /// The path object whose drawing changes.
    pub object: Id,
    /// The new open or closed chain.
    pub path: Path,
}

/// The `object.path.replace` command.
pub(crate) const OBJECT_PATH_REPLACE: CommandSpec = CommandSpec::new::<ObjectPathReplace>(
    OBJECT_PATH_REPLACE_ID,
    OBJECT_PATH_REPLACE_LABEL,
    object_path_replace_enabled,
    object_path_replace_run,
);

fn object_path_replace_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectPathReplace>(params, OBJECT_PATH_REPLACE_ID) else {
        return false;
    };
    session.project().object_path(params.object).is_ok()
}

fn object_path_replace_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectPathReplace>(params, OBJECT_PATH_REPLACE_ID)?;
    project.set_object_path(params.object, params.path)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the collapse command.
pub const OBJECT_COLLAPSE_ID: &str = "object.collapse";

/// User-facing label of the collapse command.
pub const OBJECT_COLLAPSE_LABEL: Message = Message::CmdCollapseToMesh;

/// Parameters for `object.collapse`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectCollapse {
    /// The constructive or primitive object to bake.
    pub object: Id,
}

/// The `object.collapse` command.
pub(crate) const OBJECT_COLLAPSE: CommandSpec = CommandSpec::new::<ObjectCollapse>(
    OBJECT_COLLAPSE_ID,
    OBJECT_COLLAPSE_LABEL,
    object_collapse_enabled,
    object_collapse_run,
);

/// Whether a geometry payload is derived from parameters and can be baked to a mesh.
fn is_derived(geometry: &Geometry) -> bool {
    matches!(geometry, Geometry::Constructive(_) | Geometry::Primitive(_) | Geometry::Profile(_))
}

fn object_collapse_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectCollapse>(params, OBJECT_COLLAPSE_ID) else {
        return false;
    };
    session.project().object(params.object).is_some_and(|object| is_derived(object.geometry()))
}

fn object_collapse_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectCollapse>(params, OBJECT_COLLAPSE_ID)?;
    let geometry = project
        .object(params.object)
        .map(|object| object.geometry())
        .ok_or(ProjectError::NodeNotFound { id: params.object })?;
    let evaluation = |message: String| CommandError::Evaluation { command: OBJECT_COLLAPSE_ID, message };
    let mesh = match geometry {
        Geometry::Constructive(constructive) => {
            evaluate_constructive(constructive).map_err(|error| evaluation(error.to_string()))?
        }
        Geometry::Primitive(primitive) => {
            evaluate_primitive(primitive).map_err(|error| evaluation(error.to_string()))?
        }
        Geometry::Profile(member) => evaluate_profile_member(member).map_err(|error| evaluation(error.to_string()))?,
        Geometry::Mesh(_) | Geometry::Path(_) | Geometry::Contours(_) => {
            return Err(ProjectError::NotDerivedObject { id: params.object }.into());
        }
    };
    project.collapse_object(params.object, mesh)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the imported mesh creation command.
pub const OBJECT_MESH_CREATE_ID: &str = "object.mesh.create";

/// User-facing label of the imported mesh creation command.
pub const OBJECT_MESH_CREATE_LABEL: Message = Message::CmdCreateMesh;

/// Parameters for `object.mesh.create`.
///
/// The payload is the mesh itself — its vertices and its polygons — and not a path: a document owns
/// its geometry, so a scene copied to another machine still holds the hinge it was built with
/// ([ADR 0262]). A reader of a supplier's file bakes it into this shape once
/// (`import::read`), and the command stores it as the one asset every node that names it shares
/// ([ADR 0263]).
///
/// The vertices are already in the object's local frame — an STL's own coordinates, or a glTF's
/// turned to Z-up and to the document's micrometres — so the placement is the node's, exactly as it
/// is for a primitive whose own origin is its local zero ([ADR 0082]).
///
/// [ADR 0082]: ../docs/decisions/0082-the-local-zero-is-the-creation-anchor.md
/// [ADR 0262]: ../docs/decisions/0262-a-scene-is-one-container-file.md
/// [ADR 0263]: ../docs/decisions/0263-a-mesh-is-an-asset-the-scene-names.md
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectMeshCreate {
    /// Id of the container that receives the new object.
    pub parent: Id,
    /// User-visible name; it must contain a non-whitespace character.
    pub name: String,
    /// The vertices, in the object's own frame.
    pub positions: Vec<[Length; 3]>,
    /// The polygons, as indices into `positions`, three or more to a face.
    pub faces: Vec<Vec<u32>>,
    /// Placement relative to the parent container.
    pub placement: Placement,
}

/// The `object.mesh.create` command.
pub(crate) const OBJECT_MESH_CREATE: CommandSpec = CommandSpec::new::<ObjectMeshCreate>(
    OBJECT_MESH_CREATE_ID,
    OBJECT_MESH_CREATE_LABEL,
    object_mesh_create_enabled,
    object_mesh_create_run,
);

/// Whether every vertex of a payload stands where the document can hold it.
fn vertices_in_range(positions: &[[Length; 3]]) -> bool {
    let max = model::MAX_CONTOUR_COORDINATE.micrometres();
    positions.iter().flatten().all(|coordinate| coordinate.micrometres().abs() <= max)
}

fn object_mesh_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectMeshCreate>(params, OBJECT_MESH_CREATE_ID) else {
        return false;
    };
    !params.name.trim().is_empty()
        && !params.positions.is_empty()
        && !params.faces.is_empty()
        && params.positions.len() <= model::MAX_MESH_VERTICES
        && params.faces.len() <= model::MAX_MESH_FACES
        && vertices_in_range(&params.positions)
        && session.project().is_container(params.parent)
}

fn object_mesh_create_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectMeshCreate>(params, OBJECT_MESH_CREATE_ID)?;
    validate_name(&params.name, OBJECT_MESH_CREATE_ID)?;
    if !vertices_in_range(&params.positions) {
        return Err(CommandError::InvalidParams {
            command: OBJECT_MESH_CREATE_ID,
            message: format!(
                "every vertex must stand within {} micrometres",
                model::MAX_CONTOUR_COORDINATE.micrometres()
            ),
        });
    }
    // The mesh's own rules are the document's: one vertex and one face at least, a bounded number of
    // both, no face that repeats a vertex and no index outside the vertices.
    let mesh = Mesh::new(params.positions, params.faces)
        .map_err(|error| CommandError::InvalidParams { command: OBJECT_MESH_CREATE_ID, message: error.to_string() })?;
    let id = project.add_object(params.parent, params.name, params.placement, Geometry::Mesh(MeshAsset::new(mesh)))?;
    Ok(CommandOutcome::created(id))
}

/// Stable id of the constructive-body creation command.
pub const OBJECT_CONSTRUCTIVE_CREATE_ID: &str = "object.constructive.create";

/// User-facing label of the constructive-body creation command.
pub const OBJECT_CONSTRUCTIVE_CREATE_LABEL: Message = Message::CmdCreateConstructive;

/// Parameters for `object.constructive.create`.
///
/// A reader of another program's file states a whole solid history at once — a profile, its holes and
/// the steps cut from it — and every step already names the shape it cut with as a value. So the
/// command takes that history as it stands, the way `object.mesh.create` takes a mesh: no node is
/// created for a cutter and none is spent, because there is no cutter node to name (I5, ADR 0197).
///
/// The profile and every step's shape are in the frame of the object the command creates; the
/// placement is the object's own, exactly as it is for a mesh or a primitive whose local zero is its
/// own origin ([ADR 0082]).
///
/// [ADR 0082]: ../docs/decisions/0082-the-local-zero-is-the-creation-anchor.md
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectConstructiveCreate {
    /// Id of the container that receives the new object.
    pub parent: Id,
    /// User-visible name; it must contain a non-whitespace character.
    pub name: String,
    /// Placement relative to the parent container.
    pub placement: Placement,
    /// The outer ring of the profile, in the object's own frame.
    pub path: Contour,
    /// The holes the profile leaves, each a closed ring inside the outer one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Contour>,
    /// Height the profile is swept by, along the object's `+Z`.
    pub height: Length,
    /// The steps the file states, applied to the body in this order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<ConstructiveStep>,
}

/// One step of a constructive body's history, as a file states it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConstructiveStep {
    /// The operation the step applies to the body built so far.
    pub op: BooleanOp,
    /// The cutter's name, kept so a card can say what cut the body.
    pub tool: String,
    /// The shape's placement in the frame of the object the step belongs to.
    pub placement: Placement,
    /// The shape it cuts with.
    pub body: ConstructiveTool,
}

/// The shape a step of an imported body cuts with.
///
/// The two kinds a file states are a profile swept by a height and a baked surface; both are what
/// [`ToolBody`] already stores, so the step freezes exactly what the file wrote and nothing is
/// derived twice.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ConstructiveTool {
    /// A profile swept along `+Z` by its own height.
    Extrude {
        /// The outer ring of the profile, in its own frame.
        path: Contour,
        /// The holes the profile leaves.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        holes: Vec<Contour>,
        /// Height the profile is swept by.
        height: Length,
    },
    /// A baked surface: the vertices and polygons a reader derived.
    Mesh {
        /// The vertices, in the cutter's own frame.
        positions: Vec<[Length; 3]>,
        /// The polygons, as indices into `positions`.
        faces: Vec<Vec<u32>>,
    },
}

/// The `object.constructive.create` command.
pub(crate) const OBJECT_CONSTRUCTIVE_CREATE: CommandSpec = CommandSpec::new::<ObjectConstructiveCreate>(
    OBJECT_CONSTRUCTIVE_CREATE_ID,
    OBJECT_CONSTRUCTIVE_CREATE_LABEL,
    object_constructive_create_enabled,
    object_constructive_create_run,
);

fn object_constructive_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectConstructiveCreate>(params, OBJECT_CONSTRUCTIVE_CREATE_ID) else {
        return false;
    };
    !params.name.trim().is_empty()
        && valid_extrusion_height(params.height)
        && session.project().is_container(params.parent)
        && constructive_body(&params).is_ok()
}

/// The body the parameters describe, validated exactly as the run validates it.
///
/// The pure half of the command, so `enabled` and `run` answer the same question: a step whose tool
/// is not a body, a profile the extrusion cap cannot hold, or a height no document length can carry
/// switches the cell off instead of failing a dispatch.
fn constructive_body(params: &ObjectConstructiveCreate) -> Result<Constructive, CommandError> {
    let invalid = |message: String| CommandError::InvalidParams { command: OBJECT_CONSTRUCTIVE_CREATE_ID, message };
    let profile = |path: &Contour, holes: &[Contour], height: Length| {
        if !valid_extrusion_height(height) {
            return Err(invalid("a step's height must be positive and finite".to_owned()));
        }
        validate_extrusion_contour(path).map_err(|error| invalid(error.to_string()))?;
        for hole in holes {
            validate_extrusion_contour(hole).map_err(|error| invalid(error.to_string()))?;
        }
        Constructive::extrude_profile(path.clone().into(), holes.iter().cloned().map(Path::from).collect(), height)
            .map_err(|error| invalid(error.to_string()))
    };
    let mut body = profile(&params.path, &params.holes, params.height)?;
    for step in &params.steps {
        let shape = match &step.body {
            ConstructiveTool::Extrude { path, holes, height } => ToolBody::Constructive(profile(path, holes, *height)?),
            ConstructiveTool::Mesh { positions, faces } => {
                if positions.is_empty() || faces.is_empty() || !vertices_in_range(positions) {
                    return Err(invalid("a baked cutter states no surface the document holds".to_owned()));
                }
                let mesh = Mesh::new(positions.clone(), faces.clone()).map_err(|error| invalid(error.to_string()))?;
                ToolBody::Mesh(MeshAsset::new(mesh))
            }
        };
        let tool =
            BooleanTool::new(step.tool.clone(), shape, step.placement).map_err(|error| invalid(error.to_string()))?;
        body.push_boolean(Boolean::new(step.op, tool)).map_err(|error| invalid(error.to_string()))?;
    }
    Ok(body)
}

fn object_constructive_create_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectConstructiveCreate>(params, OBJECT_CONSTRUCTIVE_CREATE_ID)?;
    validate_name(&params.name, OBJECT_CONSTRUCTIVE_CREATE_ID)?;
    let body = constructive_body(&params)?;
    let id = project.add_object(params.parent, params.name, params.placement, Geometry::Constructive(body))?;
    Ok(CommandOutcome::created(id))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use model::{
        ContourSegment, Contours, DEFAULT_BANDS, DEFAULT_SEGMENTS, EulerAngles, Extrude, Feature, PivotLocal, Revision,
    };
    use testkit::{cube_mesh, millimetres, open_path, sample_catalog, sample_project};
    use units::Degrees;

    use crate::CommandRegistry;

    use super::*;

    /// A sphere 100 mm across at the scene root.
    fn sphere_params(session: &Session) -> Value {
        let size = Length::from_millimetres(100).expect("size");
        let primitive = Primitive::from_kind(PrimitiveKind::Sphere, size).expect("a sphere").base();
        serde_json::to_value(ObjectPrimitiveCreate {
            parent: session.project().root().id(),
            name: "Sphere".to_owned(),
            primitive,
            placement: Placement::IDENTITY,
        })
        .expect("params serialize")
    }

    /// Three constructive bodies at the scene root: two slabs 100 x 100 x 18, one above the other,
    /// and a cutter 50 x 50 x 200 that passes through both, so a difference leaves a square hole.
    fn boolean_scene() -> (Session, Id, Id, Id) {
        let slab = Constructive::extrude(
            Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(100), millimetres(100)]).expect("a slab"),
            millimetres(18),
        )
        .expect("a slab");
        let second = slab.clone();
        let cutter = Constructive::extrude(
            Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(50), millimetres(50)]).expect("a cutter"),
            millimetres(200),
        )
        .expect("a cutter");
        let cutter_at =
            Placement::new(geom::DVec3::new(25.0, 25.0, -10.0), geom::DQuat::IDENTITY).expect("a cutter placement");
        let root = model::Container::new(
            Id::new(1).expect("id"),
            "Root",
            Placement::IDENTITY,
            vec![
                model::Object::new(
                    Id::new(3).expect("id"),
                    "Slab",
                    Placement::IDENTITY,
                    Geometry::Constructive(slab.clone()),
                )
                .into(),
                model::Object::new(Id::new(4).expect("id"), "Cutter", cutter_at, Geometry::Constructive(cutter)).into(),
                model::Object::new(
                    Id::new(5).expect("id"),
                    "Second slab",
                    Placement::new(geom::DVec3::new(0.0, 0.0, 100.0), geom::DQuat::IDENTITY).expect("a placement"),
                    Geometry::Constructive(second.clone()),
                )
                .into(),
            ],
        );
        let project = Project::new(root).expect("a valid project");
        (
            Session::with_directory(project, sample_catalog()),
            Id::new(3).expect("id"),
            Id::new(5).expect("id"),
            Id::new(4).expect("id"),
        )
    }

    fn boolean_params(object: Id, op: &str, tool: Id) -> Value {
        serde_json::json!({ "object": object.get(), "op": op, "tool": tool.get() })
    }

    #[test]
    fn a_boolean_step_spends_its_cutter_in_one_revision_and_one_undo_entry() {
        let (mut session, slab, _other, cutter) = boolean_scene();

        let outcome = session
            .dispatch(OBJECT_BOOLEAN_SET_ID, &boolean_params(slab, "difference", cutter))
            .expect("the step is stored");

        assert_eq!(outcome, CommandOutcome::changed());
        assert_eq!(session.project().revision().get(), 1, "one command, one revision");
        let body = session.project().object(slab).expect("the slab").geometry().as_constructive().expect("a body");
        let step = body.booleans().next().expect("one step");
        assert_eq!(step.tool().name(), "Cutter", "the step froze the cutter's shape and its name");
        assert_eq!(step.tool().placement().translation(), geom::DVec3::new(25.0, 25.0, -10.0));
        assert!(session.project().object(cutter).is_none(), "the cutter is spent by the operation");
        assert!(session.can_undo());

        session.undo().expect("undo");
        assert_eq!(session.project().revision().get(), 2, "undo advances the revision to invalidate caches");
        let body = session.project().object(slab).expect("the slab").geometry().as_constructive().expect("a body");
        assert_eq!(body.booleans().count(), 0);
        assert!(session.project().object(cutter).is_some(), "undo brings the cutter back");
    }

    /// A drawn slab, a drawn cutter through it, and two balls: every pairing a body boolean has.
    fn primitive_scene() -> (Session, Id, Id, Id) {
        let slab = Constructive::extrude(
            Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(100), millimetres(100)]).expect("a slab"),
            millimetres(18),
        )
        .expect("a slab");
        let cutter = Constructive::extrude(
            Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(50), millimetres(50)]).expect("a cutter"),
            millimetres(200),
        )
        .expect("a cutter");
        let cutter_at =
            Placement::new(geom::DVec3::new(25.0, 25.0, -10.0), geom::DQuat::IDENTITY).expect("a cutter placement");
        let ball = Primitive::sphere(millimetres(20), 16, 8).expect("a ball");
        let small = Primitive::sphere(millimetres(10), 16, 8).expect("a smaller ball");
        let slab_id = Id::new(3).expect("id");
        let cutter_id = Id::new(4).expect("id");
        let ball_id = Id::new(5).expect("id");
        let root = model::Container::new(
            Id::new(1).expect("id"),
            "Root",
            Placement::IDENTITY,
            vec![
                model::Object::new(slab_id, "Slab", Placement::IDENTITY, Geometry::Constructive(slab)).into(),
                model::Object::new(cutter_id, "Cutter", cutter_at, Geometry::Constructive(cutter)).into(),
                model::Object::new(ball_id, "Ball", Placement::IDENTITY, Geometry::Primitive(ball)).into(),
                model::Object::new(
                    Id::new(6).expect("id"),
                    "Cutter ball",
                    Placement::IDENTITY,
                    Geometry::Primitive(small),
                )
                .into(),
            ],
        );
        let project = Project::new(root).expect("a valid project");
        (Session::with_directory(project, sample_catalog()), slab_id, cutter_id, ball_id)
    }

    #[test]
    fn a_primitive_is_a_body_in_both_directions() {
        // The owner's case: a sphere is a solid, so a block cuts it and it cuts a block. The step is
        // stored on whichever body is the target, and the ✓ leaves one body behind (ADR 0197).
        let (mut session, slab, cutter, sphere) = primitive_scene();
        let spec = CommandRegistry::new().get(OBJECT_BOOLEAN_SET_ID).expect("registered");

        // A block cuts the ball: the target is the primitive, the tool a drawn body.
        let params = boolean_params(sphere, "difference", cutter);
        assert!(spec.enabled(&session, &params), "a primitive is a target");
        session.dispatch(OBJECT_BOOLEAN_SET_ID, &params).expect("the step is stored on the ball");
        let body = session.project().object(sphere).expect("the ball").geometry().as_primitive().expect("a primitive");
        assert_eq!(body.steps().len(), 1, "the ball carries the step");
        assert_eq!(body.base().kind(), PrimitiveKind::Sphere, "and keeps its parameters");
        assert!(session.project().object(cutter).is_none(), "the cutter is spent");

        // A ball cuts the slab: the tool is the primitive.
        let cutter_ball = session.project().root().children().iter().find_map(|node| match node {
            model::Node::Object(object) if object.name() == "Cutter ball" => Some(object.id()),
            _ => None,
        });
        let Some(cutter_ball) = cutter_ball else {
            return;
        };
        let params = boolean_params(slab, "difference", cutter_ball);
        assert!(spec.enabled(&session, &params), "a primitive is a tool");
        session.dispatch(OBJECT_BOOLEAN_SET_ID, &params).expect("the step is stored on the slab");
        let body = session.project().object(slab).expect("the slab").geometry().as_constructive().expect("a body");
        let step = body.booleans().next().expect("one step");
        assert!(matches!(step.tool().body(), model::ToolBody::Primitive(_)), "the step froze the ball's parameters");

        // Neither is a solid: a panel is not a boolean operand, and the command says so.
        let panel = session.project().root().children().iter().find_map(|node| match node {
            model::Node::Panel(panel) => Some(panel.id()),
            _ => None,
        });
        if let Some(panel) = panel {
            let params = boolean_params(panel, "difference", sphere);
            assert!(!spec.enabled(&session, &params), "a panel is not a body");
        }
    }

    #[test]
    fn collapsing_a_primitive_with_a_step_is_refused_in_words() {
        // A ball with a notch has no analytic mesh, so baking it is an error the maker can read
        // rather than a mesh of the plain ball — the same refusal a drawn body with a step has.
        let (mut session, _slab, cutter, sphere) = primitive_scene();
        session
            .dispatch(OBJECT_BOOLEAN_SET_ID, &boolean_params(sphere, "difference", cutter))
            .expect("a step on the ball");

        let value = serde_json::to_value(ObjectCollapse { object: sphere }).expect("params");
        assert!(session.dispatch(OBJECT_COLLAPSE_ID, &value).is_err(), "a body with a step does not bake");
        assert!(
            session.project().object(sphere).is_some_and(|object| object.geometry().as_primitive().is_some()),
            "the body is untouched"
        );
    }

    #[test]
    fn a_marked_cutter_is_kept_and_cuts_a_second_body() {
        let (mut session, slab, other, cutter) = boolean_scene();
        session
            .dispatch(OBJECT_TOOL_SET_ID, &serde_json::json!({ "object": cutter.get(), "tool": true }))
            .expect("mark the cutter as a tool");

        session.dispatch(OBJECT_BOOLEAN_SET_ID, &boolean_params(slab, "difference", cutter)).expect("the first step");
        let after_first = session.project().revision();
        assert!(session.project().object(cutter).is_some(), "a marked tool survives the operation");
        session.dispatch(OBJECT_BOOLEAN_SET_ID, &boolean_params(other, "difference", cutter)).expect("the second step");

        assert_eq!(session.project().revision().get(), after_first.get() + 1, "one step, one revision");
        for body in [slab, other] {
            let constructive = session.project().object(body).expect("a body").geometry().as_constructive();
            assert!(
                constructive
                    .is_some_and(|body| body.booleans().next().is_some_and(|step| step.tool().name() == "Cutter")),
                "both bodies carry the shape they cut with"
            );
        }
        assert!(session.project().object(cutter).is_some(), "one tool, two bodies");
        session.undo().expect("undo the second step");
        let first = session.project().object(slab).expect("the slab").geometry().as_constructive().expect("a body");
        assert_eq!(first.booleans().count(), 1, "the first step survives");
        let second =
            session.project().object(other).expect("the second slab").geometry().as_constructive().expect("a body");
        assert_eq!(second.booleans().count(), 0, "the second step is undone");
    }

    #[test]
    fn a_refused_boolean_names_the_reason_and_writes_nothing() {
        let (mut session, slab, _other, cutter) = boolean_scene();
        let root = Id::new(1).expect("id");

        // A body cannot be cut with itself.
        assert_eq!(
            session.dispatch(OBJECT_BOOLEAN_SET_ID, &boolean_params(slab, "union", slab)),
            Err(CommandError::Model(ProjectError::BooleanToolIsTheTarget { id: slab }))
        );
        // The cutter must be a constructive body: id 1 is the root container.
        assert_eq!(
            session.dispatch(OBJECT_BOOLEAN_SET_ID, &boolean_params(slab, "union", root)),
            Err(CommandError::Model(ProjectError::BooleanToolNotABody { id: root }))
        );
        // A baked mesh is a body but not a constructive one: it has no ring to sweep.
        let revision = session.project().revision();
        session.dispatch(OBJECT_BOOLEAN_SET_ID, &boolean_params(slab, "difference", cutter)).expect("a step");
        assert_eq!(session.project().revision().get(), revision.get() + 1, "the accepted step wrote once");
        assert_eq!(session.project().object(cutter), None, "and spent its cutter");
    }

    #[test]
    fn a_boolean_step_is_removed_by_its_position() {
        let (mut session, slab, _other, cutter) = boolean_scene();
        session.dispatch(OBJECT_BOOLEAN_SET_ID, &boolean_params(slab, "difference", cutter)).expect("a step");

        let remove = serde_json::json!({ "object": slab.get(), "index": 1 });
        let outcome = session.dispatch(OBJECT_BOOLEAN_REMOVE_ID, &remove).expect("the step is removed");
        assert_eq!(outcome, CommandOutcome::changed());
        let body = session.project().object(slab).expect("the slab").geometry().as_constructive().expect("a body");
        assert_eq!(body.features().len(), 1, "the extrusion stays");
        assert!(session.project().object(cutter).is_none(), "the spent cutter does not return");

        let extrusion = serde_json::json!({ "object": slab.get(), "index": 0 });
        assert_eq!(
            session.dispatch(OBJECT_BOOLEAN_REMOVE_ID, &extrusion),
            Err(CommandError::Model(ProjectError::NoSuchBoolean { id: slab, index: 0 }))
        );
        assert_eq!(
            session.dispatch(OBJECT_BOOLEAN_REMOVE_ID, &serde_json::json!({ "object": slab.get(), "index": 4 })),
            Err(CommandError::Model(ProjectError::NoSuchBoolean { id: slab, index: 4 }))
        );
    }

    #[test]
    fn dispatch_stores_the_recipe_in_one_revision() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let params = sphere_params(&session);

        let outcome = session.dispatch(OBJECT_PRIMITIVE_CREATE_ID, &params).expect("create sphere");

        let id = outcome.created_id().expect("the command returns the new object id");
        assert_eq!(session.project().revision().get(), 1);
        let object = session.project().object(id).expect("object");
        assert_eq!(object.name(), "Sphere");
        let size = Length::from_millimetres(100).expect("size");
        let primitive = object.geometry().as_primitive().expect("a parametric payload");
        assert_eq!(primitive, &Primitive::from_kind(PrimitiveKind::Sphere, size).expect("a sphere"));
        assert!(object.geometry().as_mesh().is_none(), "the mesh is derived, not stored");
        assert!(session.can_undo());

        session.undo().expect("undo");
        assert_eq!(session.project().revision().get(), 2, "undo advances the revision to invalidate caches");
        assert!(session.project().object(id).is_none());
    }

    #[test]
    fn every_primitive_kind_stores_its_parameters() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        assert_eq!(session.active_product(), None, "a primitive is a scene object, not a furniture part");
        let size = Length::from_millimetres(100).expect("length");
        let cases = [(Primitive::from_kind(PrimitiveKind::Sphere, size).expect("sphere"), ([-50_000; 3], [50_000; 3]))];
        for (primitive, bounds) in cases {
            let kind = primitive.kind();
            let params = serde_json::to_value(ObjectPrimitiveCreate {
                parent: session.project().root().id(),
                name: "Primitive".to_owned(),
                primitive: primitive.base(),
                placement: Placement::IDENTITY,
            })
            .expect("params serialize");
            let outcome = session.dispatch(OBJECT_PRIMITIVE_CREATE_ID, &params).expect("create the primitive");
            let id = outcome.created_id().expect("an id");
            let object = session.project().object(id).expect("object");
            let stored = object.geometry().as_primitive().expect("a parametric payload");
            assert_eq!(stored, &primitive, "{kind:?} keeps its parameters");
            assert_eq!(stored.bounds_micrometres(), bounds, "{kind:?} bounds");
        }
        assert_eq!(session.project().revision().get(), 1, "one command per primitive");
        assert_eq!(
            Primitive::from_kind(PrimitiveKind::Sphere, size).expect("sphere").mesh_counts(),
            (
                2 + DEFAULT_SEGMENTS as usize * (DEFAULT_BANDS as usize - 1),
                DEFAULT_SEGMENTS as usize * DEFAULT_BANDS as usize
            )
        );
    }

    #[test]
    fn a_side_outside_the_limit_is_rejected_without_mutating() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let too_large = MAX_PRIMITIVE_SIZE.checked_add(Length::from_micrometres(1)).expect("sum");
        // The parameters are hostile JSON, not a value this build can build: a shape asks for a
        // side outside the document's limit and the command refuses to read it at all.
        for size in [0, 1, too_large.micrometres()] {
            let mut params = sphere_params(&session);
            params["primitive"]["radius"] = Value::from(size);
            let spec = CommandRegistry::new().get(OBJECT_PRIMITIVE_CREATE_ID).expect("registered");
            assert!(!spec.enabled(&session, &params), "radius {size} is not creatable");
            assert!(session.dispatch(OBJECT_PRIMITIVE_CREATE_ID, &params).is_err(), "radius {size} is refused");
        }
        assert_eq!(session.project().revision(), Revision::ZERO);
        assert!(!session.can_undo());
    }

    #[test]
    fn a_blank_name_is_rejected_without_mutating() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let mut value = sphere_params(&session);
        value["name"] = Value::from("  ");
        assert!(session.dispatch(OBJECT_PRIMITIVE_CREATE_ID, &value).is_err());
        assert_eq!(session.project().revision(), Revision::ZERO);
    }

    #[test]
    fn an_unknown_parent_is_rejected_without_mutating() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let mut value = sphere_params(&session);
        value["parent"] = Value::from(99);
        assert!(session.dispatch(OBJECT_PRIMITIVE_CREATE_ID, &value).is_err());
        assert_eq!(session.project().revision(), Revision::ZERO);
    }

    #[test]
    fn replacing_the_parameters_is_one_revision_and_one_undo() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let id = session
            .dispatch(OBJECT_PRIMITIVE_CREATE_ID, &sphere_params(&session))
            .expect("create")
            .created_id()
            .expect("id");
        let size = Length::from_millimetres(100).expect("size");
        let original = Primitive::from_kind(PrimitiveKind::Sphere, size).expect("a sphere");
        assert_eq!(session.project().object_primitive(id), Ok(&original));

        let smoother = Primitive::sphere(Length::from_millimetres(60).expect("radius"), 24, 12).expect("sphere");
        let value = serde_json::to_value(ObjectPrimitiveReplace { object: id, primitive: smoother.base() })
            .expect("params serialize");
        let spec = CommandRegistry::new().get(OBJECT_PRIMITIVE_REPLACE_ID).expect("registered");
        assert!(spec.enabled(&session, &value));
        let before = session.project().revision();
        session.dispatch(OBJECT_PRIMITIVE_REPLACE_ID, &value).expect("replace the parameters");
        assert_eq!(session.project().revision(), before.checked_next().expect("revision"), "one revision per edit");
        let object = session.project().object(id).expect("object");
        assert_eq!(object.name(), "Sphere", "only the parameters change");
        assert_eq!(object.geometry().as_primitive(), Some(&smoother));

        session.undo().expect("one undo restores the parameters");
        assert_eq!(session.project().object_primitive(id), Ok(&original));
        assert!(session.can_undo(), "the creation is still one entry below");
    }

    #[test]
    fn a_primitive_collapses_to_exactly_the_mesh_the_evaluator_produces() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let size = Length::from_millimetres(80).expect("size");
        let value = serde_json::to_value(ObjectPrimitiveCreate {
            parent: session.project().root().id(),
            name: "Ball".to_owned(),
            primitive: Primitive::from_kind(PrimitiveKind::Sphere, size).expect("a sphere").base(),
            placement: Placement::IDENTITY,
        })
        .expect("params serialize");
        let id = session.dispatch(OBJECT_PRIMITIVE_CREATE_ID, &value).expect("create").created_id().expect("id");
        let primitive = session.project().object_primitive(id).expect("the parameters").clone();
        let evaluated = mesh::evaluate_primitive(&primitive).expect("evaluated mesh");

        let value = serde_json::to_value(ObjectCollapse { object: id }).expect("params");
        let spec = CommandRegistry::new().get(OBJECT_COLLAPSE_ID).expect("registered");
        assert!(spec.enabled(&session, &value));
        session.dispatch(OBJECT_COLLAPSE_ID, &value).expect("collapse");
        let baked = session.project().object(id).expect("object").geometry().as_mesh().expect("a baked mesh").clone();
        assert_eq!(baked, evaluated, "the viewport and the collapse share one evaluator");
        assert_eq!(session.project().object(id).expect("object").name(), "Ball", "collapse keeps every other field");
        assert!(session.project().object_primitive(id).is_err(), "a baked mesh has no parameters to edit");

        let replacement = Primitive::sphere(Length::from_millimetres(10).expect("radius"), 8, 4).expect("sphere");
        let value =
            serde_json::to_value(ObjectPrimitiveReplace { object: id, primitive: replacement.base() }).expect("params");
        let spec = CommandRegistry::new().get(OBJECT_PRIMITIVE_REPLACE_ID).expect("registered");
        assert!(!spec.enabled(&session, &value), "a baked mesh has no parameters");
        assert!(session.dispatch(OBJECT_PRIMITIVE_REPLACE_ID, &value).is_err());
    }

    #[test]
    fn a_primitive_replace_on_another_payload_is_refused_without_mutating() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let id = session
            .dispatch(
                OBJECT_EXTRUDE_CREATE_ID,
                &extrude_params(&session, "Top", Length::from_millimetres(18).expect("height")),
            )
            .expect("create extrusion")
            .created_id()
            .expect("id");
        let before = session.project().revision();
        let value = serde_json::to_value(ObjectPrimitiveReplace {
            object: id,
            primitive: Primitive::sphere(millimetres(20), DEFAULT_SEGMENTS, DEFAULT_BANDS).expect("a sphere").base(),
        })
        .expect("params");
        let spec = CommandRegistry::new().get(OBJECT_PRIMITIVE_REPLACE_ID).expect("registered");
        assert!(!spec.enabled(&session, &value));
        assert!(session.dispatch(OBJECT_PRIMITIVE_REPLACE_ID, &value).is_err());
        assert_eq!(session.project().revision(), before);
        assert!(session.project().object(id).expect("object").geometry().as_constructive().is_some());
    }

    fn rectangle(width: i64, height: i64) -> Contour {
        let millimetres = |value| Length::from_millimetres(value).expect("length");
        Contour::from_polygon(vec![
            [millimetres(0), millimetres(0)],
            [millimetres(width), millimetres(0)],
            [millimetres(width), millimetres(height)],
            [millimetres(0), millimetres(height)],
        ])
        .expect("rectangle")
    }
    fn extrude_params(session: &Session, name: &str, height: Length) -> Value {
        serde_json::to_value(ObjectExtrudeCreate {
            parent: session.project().root().id(),
            name: name.to_owned(),
            contour: rectangle(100, 50),
            height,
            placement: Placement::IDENTITY,
        })
        .expect("params serialize")
    }

    /// A "C" band: an outer and an inner arc joined by two radial lines.
    ///
    /// The ring is valid and simple and its arcs are metres long, which is the shape that used to
    /// sample past one extrusion cap (X2).
    fn band_contour() -> Contour {
        let centre = [Length::ZERO, Length::ZERO];
        let start = Degrees::from_millidegrees(0);
        let sweep = Degrees::from_millidegrees(350_000);
        let outer = ContourSegment::arc(centre, Length::from_millimetres(5_000).expect("radius"), start, sweep)
            .expect("outer arc");
        let inner = ContourSegment::arc(
            centre,
            Length::from_millimetres(4_000).expect("radius"),
            sweep,
            Degrees::from_millidegrees(-350_000),
        )
        .expect("inner arc");
        let inward = ContourSegment::line(outer.end().expect("outer end"), inner.start().expect("inner start"))
            .expect("inward line");
        let outward = ContourSegment::line(inner.end().expect("inner end"), outer.start().expect("outer start"))
            .expect("outward line");
        Contour::new(vec![outer, inward, inner, outward]).expect("a simple band")
    }

    #[test]
    fn a_large_legal_ring_is_created_replaced_and_drawn() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let registry = CommandRegistry::new();
        let height = Length::from_millimetres(18).expect("height");
        let value = serde_json::to_value(ObjectExtrudeCreate {
            parent: session.project().root().id(),
            name: "Band".to_owned(),
            contour: band_contour(),
            height,
            placement: Placement::IDENTITY,
        })
        .expect("params serialize");
        let create = registry.get(OBJECT_EXTRUDE_CREATE_ID).expect("registered");
        assert!(create.enabled(&session, &value), "a legal ring is creatable whatever its radius");
        let id = session.dispatch(OBJECT_EXTRUDE_CREATE_ID, &value).expect("create the band").created_id().expect("id");

        let replace = serde_json::to_value(ObjectContourReplace { object: id, path: band_contour().into() })
            .expect("params serialize");
        let spec = registry.get(OBJECT_CONTOUR_REPLACE_ID).expect("registered");
        assert!(spec.enabled(&session, &replace), "the replacement ring is buildable too");
        session.dispatch(OBJECT_CONTOUR_REPLACE_ID, &replace).expect("replace the contour");

        // The object draws: the viewport evaluator builds it and the cap is one face inside the
        // document limit.
        let object = session.project().object(id).expect("the band exists");
        let constructive = object.geometry().as_constructive().expect("a constructive object");
        let mesh = param::build_constructive_mesh(constructive).expect("the band draws");
        let cap = mesh.faces().first().expect("a cap");
        assert!(cap.len() > 3 && cap.len() <= model::MAX_FACE_VERTICES, "cap holds {}", cap.len());
    }

    #[test]
    fn a_contour_replacement_is_one_revision_and_one_undo() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let id = session
            .dispatch(
                OBJECT_EXTRUDE_CREATE_ID,
                &extrude_params(&session, "Top", Length::from_millimetres(18).expect("height")),
            )
            .expect("create extrusion")
            .created_id()
            .expect("a new object id");
        let contour = |session: &Session| {
            session
                .project()
                .object(id)
                .and_then(|object| object.geometry().as_constructive())
                .and_then(|body| body.contour().ok())
        };
        let original = contour(&session).expect("the stored ring");
        let wider = rectangle(120, 50);
        let value = serde_json::to_value(ObjectContourReplace { object: id, path: wider.clone().into() })
            .expect("params serialize");
        let spec = CommandRegistry::new().get(OBJECT_CONTOUR_REPLACE_ID).expect("registered");
        assert!(spec.enabled(&session, &value));
        let before = session.project().revision();
        session.dispatch(OBJECT_CONTOUR_REPLACE_ID, &value).expect("replace the contour");
        assert_eq!(session.project().revision(), before.checked_next().expect("revision"));
        assert_eq!(contour(&session), Some(wider), "the new ring is stored");
        session.undo().expect("one undo restores the old ring");
        assert_eq!(contour(&session), Some(original));
        session.undo().expect("the replacement was one entry");
        assert!(session.project().object(id).is_none());
        assert!(!session.can_undo());
    }

    #[test]
    fn an_extrusion_is_created_rebuilt_and_collapsed_one_revision_at_a_time() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let height = Length::from_millimetres(18).expect("height");
        let id = session
            .dispatch(OBJECT_EXTRUDE_CREATE_ID, &extrude_params(&session, "Top", height))
            .expect("create extrusion")
            .created_id()
            .expect("a new object id");
        assert_eq!(session.project().revision().get(), 1);
        let object = session.project().object(id).expect("object");
        assert_eq!(object.name(), "Top");
        let constructive = object.geometry().as_constructive().expect("a constructive payload");
        assert_eq!(constructive.height(), Some(height));
        assert!(object.geometry().as_mesh().is_none(), "a constructive object has no mesh in the document");

        let wider = rectangle(120, 50);
        let value =
            serde_json::to_value(ObjectContourReplace { object: id, path: wider.clone().into() }).expect("params");
        session.dispatch(OBJECT_CONTOUR_REPLACE_ID, &value).expect("replace the contour");
        assert_eq!(session.project().revision().get(), 2);
        let object = session.project().object(id).expect("object");
        assert_eq!(
            object.geometry().as_constructive().expect("constructive").contour(),
            Ok(wider.clone()),
            "the name, placement and height survive a contour edit"
        );

        let value = serde_json::to_value(ObjectCollapse { object: id }).expect("params");
        session.dispatch(OBJECT_COLLAPSE_ID, &value).expect("collapse");
        assert_eq!(session.project().revision().get(), 3);
        let object = session.project().object(id).expect("object");
        let mesh = object.geometry().as_mesh().expect("the collapsed payload is a mesh");
        assert_eq!(mesh.positions().len(), 8);
        assert_eq!(mesh.faces().len(), 6);
        assert!(object.geometry().as_constructive().is_none());
        assert_eq!(object.name(), "Top", "collapse keeps every other field");

        assert!(session.dispatch(OBJECT_COLLAPSE_ID, &value).is_err(), "a mesh object cannot collapse again");
        session.undo().expect("undo the collapse");
        assert!(
            session.project().object(id).expect("object").geometry().as_constructive().is_some(),
            "undo restores the history"
        );
    }

    #[test]
    fn a_collapse_bakes_exactly_the_mesh_the_evaluator_produces() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let height = Length::from_millimetres(18).expect("height");
        let id = session
            .dispatch(OBJECT_EXTRUDE_CREATE_ID, &extrude_params(&session, "Top", height))
            .expect("create extrusion")
            .created_id()
            .expect("a new object id");
        let constructive = session
            .project()
            .object(id)
            .expect("object")
            .geometry()
            .as_constructive()
            .expect("a constructive payload")
            .clone();
        let evaluated = mesh::evaluate_constructive(&constructive).expect("evaluated mesh");

        let value = serde_json::to_value(ObjectCollapse { object: id }).expect("params");
        session.dispatch(OBJECT_COLLAPSE_ID, &value).expect("collapse");
        let baked = session.project().object(id).expect("object").geometry().as_mesh().expect("a baked mesh").clone();
        assert_eq!(baked, evaluated, "the viewport and the collapse share one evaluator");
    }

    /// A box 200 × 300 × 600 mm at the scene root, with three independent sides (X105).
    fn cuboid_params(session: &Session, sides: [Length; 3]) -> Value {
        let [width, depth, height] = sides;
        serde_json::to_value(ObjectCuboidCreate {
            parent: session.project().root().id(),
            name: "Block".to_owned(),
            width,
            depth,
            height,
            placement: Placement::IDENTITY,
        })
        .expect("params serialize")
    }

    #[test]
    fn a_box_is_one_body_from_three_sides() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let sides = [
            Length::from_millimetres(200).expect("width"),
            Length::from_millimetres(300).expect("depth"),
            Length::from_millimetres(600).expect("height"),
        ];
        let value = cuboid_params(&session, sides);
        let spec = CommandRegistry::new().get(OBJECT_CUBOID_CREATE_ID).expect("registered");
        assert!(spec.enabled(&session, &value), "three sides and a container is a box");
        assert_eq!(spec.label(), Message::ToolBox, "the command prints the word on the ribbon cell");
        let id = session.dispatch(OBJECT_CUBOID_CREATE_ID, &value).expect("create the box").created_id().expect("id");
        assert_eq!(session.project().revision().get(), 1, "one command, one revision");
        let object = session.project().object(id).expect("the box");
        let constructive = object.geometry().as_constructive().expect("a body, not a parameter set");
        assert_eq!(
            constructive.contour().expect("the base ring").bounds_micrometres(),
            ([-100_000, -150_000], [100_000, 150_000]),
            "the local zero is the centre of the base face"
        );
        assert_eq!(
            constructive.extrude_feature().map(model::Extrude::height),
            Some(sides[2]),
            "the third side is the sweep"
        );
        let mesh = mesh::evaluate_constructive(constructive).expect("the derived mesh");
        assert_eq!((mesh.positions().len(), mesh.faces().len()), (8, 6), "one box, not four walls");
        assert_eq!(
            mesh.bounds_micrometres(),
            ([-100_000, -150_000, 0], [100_000, 150_000, 600_000]),
            "the body spans the three sides it was given"
        );
        session.undo().expect("undo the box");
        assert!(session.project().object(id).is_none(), "one undo entry holds the whole create");
        assert!(!session.can_undo(), "there is nothing behind the create");
    }

    #[test]
    fn a_box_side_outside_the_range_is_refused_without_mutating() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let side = Length::from_millimetres(100).expect("a side");
        let cases = [
            [Length::ZERO, side, side],
            [Length::from_millimetres(-100).expect("a negative side"), side, side],
            [side, side, Length::from_micrometres(model::MAX_CONTOUR_COORDINATE.micrometres() + 1)],
        ];
        let spec = CommandRegistry::new().get(OBJECT_CUBOID_CREATE_ID).expect("registered");
        for sides in cases {
            let value = cuboid_params(&session, sides);
            assert!(!spec.enabled(&session, &value), "{sides:?} cannot be a box");
            let refusal = session.dispatch(OBJECT_CUBOID_CREATE_ID, &value).expect_err("a bad side is refused");
            assert!(
                refusal.to_string().contains("width") || refusal.to_string().contains("height"),
                "the refusal names the side: {refusal}"
            );
        }
        assert_eq!(session.project().revision(), Revision::ZERO, "a refusal writes nothing");
        assert!(!session.can_undo());
    }

    /// A cylinder 100 mm radius × 600 mm tall with 48 sides at the scene root.
    fn cylinder_params(session: &Session, radius: Length, height: Length, segments: u32) -> Value {
        serde_json::to_value(ObjectCylinderCreate {
            parent: session.project().root().id(),
            name: "Cylinder".to_owned(),
            radius,
            height,
            segments,
            placement: Placement::IDENTITY,
        })
        .expect("params serialize")
    }

    #[test]
    fn a_cylinder_is_one_body_from_radius_height_and_segments() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let radius = Length::from_millimetres(100).expect("radius");
        let height = Length::from_millimetres(600).expect("height");
        let value = cylinder_params(&session, radius, height, 48);
        let spec = CommandRegistry::new().get(OBJECT_CYLINDER_CREATE_ID).expect("registered");
        assert!(spec.enabled(&session, &value), "radius, height, segments and a container is a cylinder");
        assert_eq!(spec.label(), Message::ToolCylinder, "the command prints the ribbon cylinder cell's word");
        let id =
            session.dispatch(OBJECT_CYLINDER_CREATE_ID, &value).expect("create the cylinder").created_id().expect("id");
        assert_eq!(session.project().revision().get(), 1, "one command, one revision");
        let constructive = session
            .project()
            .object(id)
            .expect("the cylinder")
            .geometry()
            .as_constructive()
            .expect("a constructive body, not a parameter set");
        assert_eq!(constructive.path().shape(), Some(model::PathShape::RegularPolygon));
        assert_eq!(constructive.path().segments().count(), 48, "the base ring carries the requested segments");
        assert_eq!(constructive.extrude_feature().map(model::Extrude::height), Some(height));
        let bounds = constructive.contour().expect("the base ring").bounds_micrometres();
        let width_mm = (bounds.1[0] - bounds.0[0]) as f64 / 1_000.0;
        let depth_mm = (bounds.1[1] - bounds.0[1]) as f64 / 1_000.0;
        assert!((width_mm - 200.0).abs() < 0.1, "the ring spans the diameter: {width_mm}");
        assert!((depth_mm - 200.0).abs() < 0.1, "the ring is round: {depth_mm}");
        let mesh = mesh::evaluate_constructive(constructive).expect("the derived mesh");
        assert!(mesh.positions().len() > 48, "the curved side is tessellated");
        let ([_, _, min_z], [_, _, max_z]) = mesh.bounds_micrometres();
        assert_eq!((min_z, max_z), (0, 600_000), "the sweep rises to the height");
        session.undo().expect("undo the cylinder");
        assert!(session.project().object(id).is_none(), "one undo entry holds the whole create");
        assert!(!session.can_undo(), "there is nothing behind the create");
    }

    #[test]
    fn a_cylinder_outside_the_range_is_refused_without_mutating() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let side = Length::from_millimetres(100).expect("a side");
        let cases = [
            (Length::ZERO, side, 32),
            (Length::from_millimetres(-100).expect("negative radius"), side, 32),
            (side, Length::from_micrometres(model::MAX_CONTOUR_COORDINATE.micrometres() + 1), 32),
            (side, side, model::MIN_POLYGON_SIDES - 1),
            (side, side, model::MAX_POLYGON_SIDES + 1),
        ];
        let spec = CommandRegistry::new().get(OBJECT_CYLINDER_CREATE_ID).expect("registered");
        for (radius, height, segments) in cases {
            let value = cylinder_params(&session, radius, height, segments);
            assert!(!spec.enabled(&session, &value), "({radius:?}, {height:?}, {segments}) cannot be a cylinder");
            assert!(session.dispatch(OBJECT_CYLINDER_CREATE_ID, &value).is_err(), "a bad cylinder is refused");
        }
        assert_eq!(session.project().revision(), Revision::ZERO, "a refusal writes nothing");
        assert!(!session.can_undo());
    }

    #[test]
    fn a_bad_height_or_a_mesh_object_is_refused_without_mutating() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let value = extrude_params(&session, "Top", Length::ZERO);
        assert!(session.dispatch(OBJECT_EXTRUDE_CREATE_ID, &value).is_err(), "a zero height is not a solid");
        assert_eq!(session.project().revision(), Revision::ZERO);
        assert!(!session.can_undo());

        let sphere = session
            .dispatch(OBJECT_PRIMITIVE_CREATE_ID, &sphere_params(&session))
            .expect("a sphere to compare kinds")
            .created_id()
            .expect("id");
        let value = serde_json::to_value(ObjectContourReplace { object: sphere, path: rectangle(10, 10).into() })
            .expect("params");
        assert!(session.dispatch(OBJECT_CONTOUR_REPLACE_ID, &value).is_err());
        let value = serde_json::to_value(ObjectCollapse { object: sphere }).expect("params");
        session.dispatch(OBJECT_COLLAPSE_ID, &value).expect("a primitive collapses to its derived mesh");
        assert!(session.dispatch(OBJECT_COLLAPSE_ID, &value).is_err(), "a baked mesh cannot collapse again");

        let id = session
            .dispatch(
                OBJECT_EXTRUDE_CREATE_ID,
                &extrude_params(&session, "Top", Length::from_millimetres(5).expect("height")),
            )
            .expect("create extrusion")
            .created_id()
            .expect("id");
        let value = serde_json::to_value(crate::MeshVerticesMove {
            object: id,
            moves: vec![crate::MeshVertexMove { vertex: 0, position: [Length::ZERO, Length::ZERO, Length::ZERO] }],
        })
        .expect("params");
        assert!(
            session.dispatch(crate::MESH_VERTICES_MOVE_ID, &value).is_err(),
            "a constructive object has no editable mesh before collapse"
        );
    }

    /// An open two-segment drawing, so replacing it is visible in the stored value.
    fn l_path(end: i64) -> Path {
        open_path(vec![
            [millimetres(0), millimetres(0)],
            [millimetres(end), millimetres(0)],
            [millimetres(end), millimetres(40)],
        ])
    }

    fn path_create_params(session: &Session, name: &str, path: Path) -> Value {
        serde_json::to_value(ObjectPathCreate {
            parent: session.project().root().id(),
            name: name.to_owned(),
            path,
            placement: Placement::IDENTITY,
        })
        .expect("params serialize")
    }

    #[test]
    fn a_path_is_created_in_one_revision_and_undone_in_one_step() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let path = l_path(100);
        let value = path_create_params(&session, "Sketch", path.clone());
        let spec = CommandRegistry::new().get(OBJECT_PATH_CREATE_ID).expect("registered");
        assert!(spec.enabled(&session, &value));

        let id = session
            .dispatch(OBJECT_PATH_CREATE_ID, &value)
            .expect("create the drawing")
            .created_id()
            .expect("a new object id");
        assert_eq!(session.project().revision().get(), 1);
        let object = session.project().object(id).expect("object");
        assert_eq!(object.name(), "Sketch");
        assert_eq!(session.project().object_path(id), Ok(&path));
        assert!(object.geometry().as_mesh().is_none(), "a path is not a solid");

        session.undo().expect("undo the creation");
        assert!(session.project().object(id).is_none());
        assert!(!session.can_undo());
    }

    #[test]
    fn a_path_replacement_is_one_revision_and_one_undo() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let original = l_path(100);
        let id = session
            .dispatch(OBJECT_PATH_CREATE_ID, &path_create_params(&session, "Sketch", original.clone()))
            .expect("create the drawing")
            .created_id()
            .expect("id");

        let replacement = l_path(120);
        let value = serde_json::to_value(ObjectPathReplace { object: id, path: replacement.clone() })
            .expect("params serialize");
        let spec = CommandRegistry::new().get(OBJECT_PATH_REPLACE_ID).expect("registered");
        assert!(spec.enabled(&session, &value));

        let before = session.project().revision();
        session.dispatch(OBJECT_PATH_REPLACE_ID, &value).expect("replace the drawing");
        assert_eq!(session.project().revision(), before.checked_next().expect("revision"));
        assert_eq!(session.project().object_path(id), Ok(&replacement));
        assert_eq!(session.project().object(id).expect("object").name(), "Sketch", "only the drawing changes");

        session.undo().expect("one undo restores the first drawing");
        assert_eq!(session.project().object_path(id), Ok(&original));
        assert!(session.can_undo(), "the creation is still one entry below the replacement");
    }

    #[test]
    fn extruding_a_path_turns_the_node_into_the_body_in_one_revision() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let millimetres = |value| Length::from_millimetres(value).expect("length");
        let closed =
            Path::rectangle([millimetres(0), millimetres(0)], [millimetres(100), millimetres(50)]).expect("rectangle");
        let id = session
            .dispatch(OBJECT_PATH_CREATE_ID, &path_create_params(&session, "Plate", closed.clone()))
            .expect("create the drawing")
            .created_id()
            .expect("id");
        let stored = session.project().object_path(id).expect("the drawn path").clone();
        let frame =
            session.project().object(id).map(|object| (object.placement(), object.pivot_local())).expect("object");
        let children = session.project().root().children().len();

        let value =
            serde_json::to_value(ObjectPathExtrude { object: id, height: millimetres(18) }).expect("params serialize");
        let spec = CommandRegistry::new().get(OBJECT_PATH_EXTRUDE_ID).expect("registered");
        assert!(spec.enabled(&session, &value));
        let before = session.project().revision();
        session.dispatch(OBJECT_PATH_EXTRUDE_ID, &value).expect("extrude in place");

        assert_eq!(session.project().revision(), before.checked_next().expect("revision"));
        let object = session.project().object(id).expect("the node stays");
        assert_eq!(object.name(), "Plate", "the node keeps its name");
        let body = object.geometry().as_constructive().expect("the drawing is the body now");
        assert_eq!(body.path(), &stored, "the body owns the path that was drawn");
        assert_eq!(body.height(), Some(millimetres(18)));
        assert_eq!((object.placement(), object.pivot_local()), frame, "extruding in place leaves the frame alone");
        assert_eq!(session.project().root().children().len(), children, "no sibling body appears");
        assert!(session.project().object_path(id).is_err(), "the drawing is gone");
        assert!(!spec.enabled(&session, &value), "a body is not extruded a second time");

        session.undo().expect("one undo restores the drawing");
        assert_eq!(session.project().object_path(id), Ok(&stored));
    }

    #[test]
    fn a_contour_set_is_extruded_one_body_per_ring_in_one_revision_and_one_undo() {
        let mut project = sample_project();
        let root = project.root().id();
        let left = Path::rectangle([millimetres(0), millimetres(0)], [millimetres(40), millimetres(20)]).expect("ring");
        let right =
            Path::rectangle([millimetres(60), millimetres(0)], [millimetres(100), millimetres(20)]).expect("ring");
        let set = Contours::new(vec![left.clone(), right.clone()]).expect("a contour set");
        let id = project.add_object(root, "Union", Placement::IDENTITY, Geometry::Contours(set)).expect("a set object");
        let children = project.root().children().len();
        let mut session = Session::with_directory(project, sample_catalog());

        let value =
            serde_json::to_value(ObjectPathExtrude { object: id, height: millimetres(18) }).expect("params serialize");
        let spec = CommandRegistry::new().get(OBJECT_PATH_EXTRUDE_ID).expect("registered");
        assert!(spec.enabled(&session, &value), "the cell runs on a drawing of several rings");
        let before = session.project().revision();
        session.dispatch(OBJECT_PATH_EXTRUDE_ID, &value).expect("both rings become bodies");

        assert_eq!(session.project().revision(), before.checked_next().expect("revision"), "one revision");
        assert_eq!(session.project().root().children().len(), children + 1, "the set became two bodies");
        let first = session.project().object(id).expect("the node stays");
        assert_eq!(first.name(), "Union", "the first body keeps the drawing's name");
        let body = first.geometry().as_constructive().expect("the drawing is a body now");
        assert_eq!(body.path(), &left, "the first body owns the first ring");
        assert_eq!(body.height(), Some(millimetres(18)), "each body carries the typed height");
        let sibling = session
            .project()
            .root()
            .children()
            .iter()
            .filter_map(|child| child.as_object())
            .find(|object| object.name() == "Union 2")
            .expect("the second body");
        let body = sibling.geometry().as_constructive().expect("a constructive body");
        assert_eq!(body.path(), &right, "the second body owns the second ring");
        assert_eq!(body.height(), Some(millimetres(18)));
        assert!(session.project().object_contours(id).is_err(), "the set is consumed");
        assert!(!spec.enabled(&session, &value), "a body is not extruded a second time");

        session.undo().expect("one undo restores the whole drawing");
        assert_eq!(session.project().object_contours(id).map(Contours::len), Ok(2), "the set is back, whole");
        assert_eq!(session.project().root().children().len(), children, "and the second body is gone");
        assert!(!session.can_undo(), "the whole expansion was one entry");
    }

    #[test]
    fn an_open_path_cannot_be_extruded() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let id = session
            .dispatch(OBJECT_PATH_CREATE_ID, &path_create_params(&session, "Sketch", l_path(100)))
            .expect("create the drawing")
            .created_id()
            .expect("id");
        let value = serde_json::to_value(ObjectPathExtrude {
            object: id,
            height: Length::from_millimetres(18).expect("height"),
        })
        .expect("params serialize");
        let spec = CommandRegistry::new().get(OBJECT_PATH_EXTRUDE_ID).expect("registered");
        assert!(!spec.enabled(&session, &value), "an open chain encloses no ring");
        let before = session.project().revision();
        assert!(session.dispatch(OBJECT_PATH_EXTRUDE_ID, &value).is_err());
        assert_eq!(session.project().revision(), before);
        assert!(session.project().object_path(id).is_ok(), "the drawing is untouched");
    }

    #[test]
    fn the_extrusion_height_command_keeps_the_path() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let id = session
            .dispatch(
                OBJECT_EXTRUDE_CREATE_ID,
                &extrude_params(&session, "Top", Length::from_millimetres(18).expect("height")),
            )
            .expect("create extrusion")
            .created_id()
            .expect("id");
        let path = session
            .project()
            .object(id)
            .and_then(|object| object.geometry().as_constructive())
            .map(|body| body.path().clone());
        let path = path.expect("the body owns a path");

        let value = serde_json::to_value(ObjectExtrudeHeightSet {
            object: id,
            height: Length::from_millimetres(30).expect("height"),
        })
        .expect("params serialize");
        let spec = CommandRegistry::new().get(OBJECT_EXTRUDE_HEIGHT_SET_ID).expect("registered");
        assert!(spec.enabled(&session, &value));
        let before = session.project().revision();
        session.dispatch(OBJECT_EXTRUDE_HEIGHT_SET_ID, &value).expect("raise the body");

        assert_eq!(session.project().revision(), before.checked_next().expect("revision"));
        let body = session.project().object(id).and_then(|object| object.geometry().as_constructive()).expect("a body");
        assert_eq!(body.height(), Some(Length::from_millimetres(30).expect("height")));
        assert_eq!(body.path(), &path, "the height change keeps the path");

        let bad = serde_json::to_value(ObjectExtrudeHeightSet { object: id, height: Length::ZERO }).expect("params");
        assert!(!spec.enabled(&session, &bad), "a height must be positive");
    }

    #[test]
    fn a_body_path_replacement_keeps_every_other_field() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let id = session
            .dispatch(
                OBJECT_EXTRUDE_CREATE_ID,
                &extrude_params(&session, "Top", Length::from_millimetres(18).expect("height")),
            )
            .expect("create extrusion")
            .created_id()
            .expect("id");
        let wider = Path::rectangle(
            [Length::ZERO, Length::ZERO],
            [Length::from_millimetres(120).expect("length"), Length::from_millimetres(50).expect("length")],
        )
        .expect("rectangle");
        let value = serde_json::to_value(ObjectContourReplace { object: id, path: wider.clone() }).expect("params");
        session.dispatch(OBJECT_CONTOUR_REPLACE_ID, &value).expect("replace the path");

        let body = session.project().object(id).and_then(|object| object.geometry().as_constructive()).expect("a body");
        assert_eq!(body.path(), &wider, "the body stores the new path");
        assert_eq!(body.height(), Some(Length::from_millimetres(18).expect("height")), "the height survives");
        assert_eq!(
            body.contour().expect("ring").bounds_micrometres(),
            ([0, 0], [120_000, 50_000]),
            "the body draws the new ring"
        );
    }

    #[test]
    fn a_created_drawing_is_born_at_its_own_zero() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let millimetres = |value| Length::from_millimetres(value).expect("length");

        let closed = Path::rectangle([millimetres(600), millimetres(400)], [millimetres(700), millimetres(500)])
            .expect("rectangle");
        let id = session
            .dispatch(OBJECT_PATH_CREATE_ID, &path_create_params(&session, "Frame", closed))
            .expect("create the drawing")
            .created_id()
            .expect("id");
        let object = session.project().object(id).expect("object");
        assert_eq!(object.placement().translation().x, 650.0, "the ring's centre is the translation");
        assert_eq!(object.placement().translation().y, 450.0);
        assert_eq!(session.project().pivot_local(id), Some(PivotLocal::ZERO), "the creation pivot is the local zero");
        assert_eq!(
            session.project().object_path(id).expect("path").bounds_micrometres(),
            ([-50_000, -50_000], [50_000, 50_000]),
            "a closed ring straddles its own zero"
        );

        let open =
            Path::polyline(vec![[millimetres(600), millimetres(400)], [millimetres(700), millimetres(450)]], false)
                .expect("open chain");
        let id = session
            .dispatch(OBJECT_PATH_CREATE_ID, &path_create_params(&session, "Line", open))
            .expect("create the line")
            .created_id()
            .expect("id");
        let object = session.project().object(id).expect("object");
        assert_eq!(object.placement().translation().x, 600.0, "the first point is the translation");
        assert_eq!(object.placement().translation().y, 400.0);
        assert_eq!(session.project().pivot_local(id), Some(PivotLocal::ZERO));
        assert_eq!(
            session.project().object_path(id).expect("path").bounds_micrometres().0,
            [0, 0],
            "an open chain's first point is the local zero"
        );
    }

    #[test]
    fn an_extruded_body_is_born_at_its_rings_centre() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let id = session
            .dispatch(
                OBJECT_EXTRUDE_CREATE_ID,
                &extrude_params(&session, "Top", Length::from_millimetres(18).expect("height")),
            )
            .expect("create extrusion")
            .created_id()
            .expect("id");
        let object = session.project().object(id).expect("object");
        assert_eq!(object.placement().translation().x, 50.0, "the ring's centre is the translation");
        assert_eq!(object.placement().translation().y, 25.0);
        assert_eq!(session.project().pivot_local(id), Some(PivotLocal::ZERO), "the creation pivot is the local zero");
        let body = object.geometry().as_constructive().expect("a body");
        assert_eq!(
            body.contour().expect("ring").bounds_micrometres(),
            ([-50_000, -25_000], [50_000, 25_000]),
            "the body's ring straddles the local zero"
        );
    }

    #[test]
    fn a_drawing_in_a_moved_container_lands_where_it_was_clicked() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let root = session.project().root().id();
        let millimetres = |value| Length::from_millimetres(value).expect("length");
        // A container turned about Z and moved, so a parent-frame placement is not a world one.
        let parent_world = Placement::IDENTITY
            .with_translation(millimetres(-320), millimetres(150), millimetres(700))
            .expect("translation")
            .with_rotation_euler(EulerAngles { z: Degrees::from_millidegrees(40_000), ..EulerAngles::default() })
            .expect("rotation");
        let parent = {
            let params = serde_json::to_value(crate::AssemblyCreate {
                parent: root,
                name: "Frame".to_owned(),
                placement: parent_world,
            })
            .expect("params serialize");
            session
                .dispatch(crate::node_cmds::ASSEMBLY_CREATE_ID, &params)
                .expect("create the container")
                .created_id()
                .expect("the container id")
        };
        // The shell hands over the work plane's world frame; the command must receive the parent-frame one.
        let world = Placement::IDENTITY
            .with_translation(millimetres(200), millimetres(100), millimetres(900))
            .expect("work plane");
        let local = Placement::compose(parent_world.inverse().expect("inverse"), world).expect("parent frame");
        let line =
            Path::polyline(vec![[millimetres(600), millimetres(400)], [millimetres(700), millimetres(450)]], false)
                .expect("open chain");
        let value =
            serde_json::to_value(ObjectPathCreate { parent, name: "Line".to_owned(), path: line, placement: local })
                .expect("params serialize");

        let revision = session.project().revision();
        let id = session.dispatch(OBJECT_PATH_CREATE_ID, &value).expect("create the drawing").created_id().expect("id");

        assert_eq!(session.project().revision(), revision.checked_next().expect("revision"));
        let object = session.project().object(id).expect("object");
        assert!(!object.placement().same_transform(world), "the stored placement is relative to the parent");
        let world_placement = session.project().world_placement(id).expect("world placement");
        let clicked = Placement::IDENTITY
            .with_translation(millimetres(800), millimetres(500), millimetres(900))
            .expect("the clicked point in world space");
        assert!(
            (world_placement.translation() - clicked.translation()).length() < 1e-9,
            "the first clicked point is still on the pointer: {:?}",
            world_placement.translation()
        );
        assert!(world_placement.rotation().dot(Placement::IDENTITY.rotation()).abs() >= 1.0 - 1e-12);
        assert_eq!(session.project().pivot_local(id), Some(PivotLocal::ZERO));
        assert_eq!(session.project().object_path(id).expect("path").bounds_micrometres().0, [0, 0]);

        session.undo().expect("one undo removes the drawing");
        assert!(session.project().object(id).is_none());
        assert!(session.project().container(parent).is_some(), "the container is its own undo entry");
    }

    #[test]
    fn a_geometry_replacement_leaves_the_creation_origin_alone() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let millimetres = |value| Length::from_millimetres(value).expect("length");

        let closed =
            Path::rectangle([millimetres(100), millimetres(50)], [millimetres(0), millimetres(0)]).expect("rectangle");
        let path_id = session
            .dispatch(OBJECT_PATH_CREATE_ID, &path_create_params(&session, "Frame", closed))
            .expect("create the drawing")
            .created_id()
            .expect("id");
        let path_pivot = session.project().pivot_local(path_id).expect("pivot");
        let replacement = Path::polyline(
            vec![[millimetres(1_000), millimetres(1_000)], [millimetres(2_000), millimetres(1_000)]],
            false,
        )
        .expect("open chain");
        let value =
            serde_json::to_value(ObjectPathReplace { object: path_id, path: replacement }).expect("params serialize");
        session.dispatch(OBJECT_PATH_REPLACE_ID, &value).expect("replace the drawing");
        assert_eq!(session.project().pivot_local(path_id), Some(path_pivot), "a path edit never moves the pivot");

        let body_id = session
            .dispatch(
                OBJECT_EXTRUDE_CREATE_ID,
                &extrude_params(&session, "Top", Length::from_millimetres(18).expect("height")),
            )
            .expect("create extrusion")
            .created_id()
            .expect("id");
        let body_pivot = session.project().pivot_local(body_id).expect("pivot");
        let value = serde_json::to_value(ObjectContourReplace { object: body_id, path: rectangle(200, 100).into() })
            .expect("params serialize");
        session.dispatch(OBJECT_CONTOUR_REPLACE_ID, &value).expect("replace the contour");
        assert_eq!(session.project().pivot_local(body_id), Some(body_pivot), "a contour edit never moves the pivot");
    }

    #[test]
    fn a_blank_name_or_an_unknown_parent_is_refused_without_mutating() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let registry = CommandRegistry::new();
        let spec = registry.get(OBJECT_PATH_CREATE_ID).expect("registered");

        let blank = path_create_params(&session, "  ", l_path(100));
        assert!(!spec.enabled(&session, &blank));
        assert!(session.dispatch(OBJECT_PATH_CREATE_ID, &blank).is_err());

        let unknown = serde_json::to_value(ObjectPathCreate {
            parent: Id::new(99).expect("id"),
            name: "Sketch".to_owned(),
            path: l_path(100),
            placement: Placement::IDENTITY,
        })
        .expect("params");
        assert!(!spec.enabled(&session, &unknown));
        assert!(session.dispatch(OBJECT_PATH_CREATE_ID, &unknown).is_err());

        assert_eq!(session.project().revision(), Revision::ZERO);
        assert!(!session.can_undo(), "a refused create leaves no undo entry");
    }

    #[test]
    fn a_path_replace_on_a_mesh_object_is_refused_without_mutating() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let sphere = session
            .dispatch(OBJECT_PRIMITIVE_CREATE_ID, &sphere_params(&session))
            .expect("a sphere")
            .created_id()
            .expect("id");
        let value =
            serde_json::to_value(ObjectPathReplace { object: sphere, path: l_path(100) }).expect("params serialize");
        let spec = CommandRegistry::new().get(OBJECT_PATH_REPLACE_ID).expect("registered");
        assert!(!spec.enabled(&session, &value));
        assert!(session.dispatch(OBJECT_PATH_REPLACE_ID, &value).is_err());

        assert_eq!(session.project().revision().get(), 1, "the sphere's own revision is the only one");
        assert!(session.project().object_path(sphere).is_err(), "a primitive object stores no drawing");
    }
    /// A rectangle `width` by `height` millimetres at the origin, as the closed ring a profile is.
    fn ring(width: i64, height: i64) -> Contour {
        let corner = |x: i64, y: i64| [millimetres(x), millimetres(y)];
        Contour::new(vec![
            ContourSegment::line(corner(0, 0), corner(width, 0)).expect("a line"),
            ContourSegment::line(corner(width, 0), corner(width, height)).expect("a line"),
            ContourSegment::line(corner(width, height), corner(0, height)).expect("a line"),
            ContourSegment::line(corner(0, height), corner(0, 0)).expect("a line"),
        ])
        .expect("a ring")
    }

    /// A body the way a reader of another program's file plans one: a profile with a hole, and a
    /// difference whose cutter is a second profile.
    fn constructive_params(session: &Session) -> Value {
        serde_json::to_value(ObjectConstructiveCreate {
            parent: session.project().root().id(),
            name: "Bracket".to_owned(),
            placement: Placement::IDENTITY,
            path: ring(100, 60),
            holes: vec![ring(10, 10)],
            height: millimetres(12),
            steps: vec![ConstructiveStep {
                op: BooleanOp::Difference,
                tool: "Profiler2".to_owned(),
                placement: Placement::IDENTITY,
                body: ConstructiveTool::Extrude { path: ring(20, 20), holes: Vec::new(), height: millimetres(12) },
            }],
        })
        .expect("params serialize")
    }

    #[test]
    fn a_body_read_from_a_file_is_one_object_with_its_hole_and_its_frozen_step() {
        // I5: a file states a whole solid history — a profile, its holes and the steps already cut —
        // and the command stores it as one body in one revision, with no cutter node on the way.
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let revision = session.project().revision();
        let value = constructive_params(&session);
        let id = session
            .dispatch(OBJECT_CONSTRUCTIVE_CREATE_ID, &value)
            .expect("the body is stored")
            .created_id()
            .expect("the command created an object");
        assert_eq!(session.project().revision().get(), revision.get() + 1, "one command, one revision");
        let object = session.project().object(id).expect("the object is in the document");
        let body = object.geometry().as_constructive().expect("the payload is a constructive body");
        assert_eq!(body.holes().len(), 1, "the profile keeps the hole the file states");
        assert_eq!(body.extrude_feature().map(Extrude::height), Some(millimetres(12)), "its height is the file's");
        let features: Vec<&Feature> = body.features().iter().skip(1).collect();
        assert_eq!(features.len(), 1);
        let Some(Feature::Boolean(step)) = features.first().copied() else { panic!("a boolean step") };
        assert_eq!(step.op(), BooleanOp::Difference);
        assert!(matches!(step.tool().body(), ToolBody::Constructive(_)));
    }

    #[test]
    fn a_step_whose_height_is_no_height_switches_the_command_off() {
        // The cell is off before the dispatch, which is what leaves the import one edit: a body whose
        // step cannot be built is refused by `enabled` before it is run.
        let session = Session::with_directory(sample_project(), sample_catalog());
        let mut value = constructive_params(&session);
        if let Some(steps) = value.get_mut("steps").and_then(Value::as_array_mut)
            && let Some(body) = steps.first_mut().and_then(|step| step.get_mut("body"))
        {
            body["height"] = Value::from(0);
        }
        let spec = CommandRegistry::new().get(OBJECT_CONSTRUCTIVE_CREATE_ID).expect("registered");
        assert!(!spec.enabled(&session, &value));
    }

    /// Two triangles of a hinge as a reader hands them over: a 40 x 30 mm plate, in micrometres.
    fn hinge_params(session: &Session, name: &str) -> Value {
        serde_json::to_value(ObjectMeshCreate {
            parent: session.project().root().id(),
            name: name.to_owned(),
            positions: vec![
                [Length::ZERO, Length::ZERO, Length::ZERO],
                [millimetres(40), Length::ZERO, Length::ZERO],
                [millimetres(40), millimetres(30), Length::ZERO],
                [Length::ZERO, millimetres(30), Length::ZERO],
            ],
            faces: vec![vec![0, 1, 2], vec![0, 2, 3]],
            placement: Placement::IDENTITY,
        })
        .expect("params serialize")
    }

    #[test]
    fn an_imported_mesh_becomes_one_object_and_two_nodes_share_one_asset() {
        // The clause the task turns on: a supplier's hinge is one object in the document, and the
        // second door that carries it holds the same payload rather than a second copy (K8).
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let params = hinge_params(&session, "Hinge");
        let revision = session.project().revision();
        let id = session
            .dispatch(OBJECT_MESH_CREATE_ID, &params)
            .expect("the mesh is stored")
            .created_id()
            .expect("the command created an object");
        assert_eq!(session.project().revision().get(), revision.get() + 1, "one command, one revision");
        let object = session.project().object(id).expect("the object is in the document");
        assert_eq!(object.name(), "Hinge");
        let mesh = object.geometry().as_mesh().expect("the payload is a mesh");
        assert_eq!(mesh.faces().len(), 2, "both triangles are stored");
        let asset = object.geometry().as_mesh_asset().expect("an asset");
        assert_eq!(asset.hash(), model::AssetHash::of_mesh(mesh), "the asset is named by its own bytes");

        let second = session
            .dispatch(OBJECT_MESH_CREATE_ID, &hinge_params(&session, "Hinge again"))
            .expect("the same mesh under another name")
            .created_id()
            .expect("the second object");
        let first_asset =
            session.project().object(id).and_then(|object| object.geometry().as_mesh_asset()).expect("an asset");
        let second_asset =
            session.project().object(second).and_then(|object| object.geometry().as_mesh_asset()).expect("an asset");
        assert_eq!(first_asset.hash(), second_asset.hash(), "one payload, two nodes");

        session.undo().expect("undo the second object");
        assert!(session.project().object(second).is_none());
        assert!(session.project().object(id).is_some(), "the first object stays");
    }

    #[test]
    fn a_mesh_the_document_cannot_hold_is_refused_in_words() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        // A face that repeats a vertex is the document's own refusal, said by its own sentence.
        let mut params = hinge_params(&session, "Broken");
        params["faces"] = serde_json::json!([[0, 0, 1]]);
        let refusal = session.dispatch(OBJECT_MESH_CREATE_ID, &params).expect_err("a folded face is not a mesh");
        assert!(refusal.to_string().contains("repeats vertex"), "{refusal}");
        // A coordinate past the document's range is refused before the mesh is built, and neither
        // refusal writes a node or moves the revision.
        let revision = session.project().revision();
        let children = session.project().root().children().len();
        let mut params = hinge_params(&session, "Far");
        params["positions"][0] = serde_json::json!([2_000_000_000i64, 0, 0]);
        assert!(session.dispatch(OBJECT_MESH_CREATE_ID, &params).is_err(), "two kilometres is not a hinge");
        assert_eq!(session.project().revision(), revision, "a refusal writes nothing");
        assert_eq!(session.project().root().children().len(), children, "and creates no node");
    }

    /// A kernel service that answers a fixed body.
    ///
    /// What these tests measure is the command's own rule — that a baked body is replaced rather
    /// than given a history, that its cutter is spent, that undo is one entry — so the kernel is a
    /// stub. The real engine is measured where the shell installs it (`app/src/mesh_boolean.rs`).
    #[derive(Debug)]
    struct StubKernel {
        answer: Mesh,
    }

    impl param::MeshBoolean for StubKernel {
        fn boolean(&self, _base: &Mesh, _boolean: &Boolean) -> Result<Mesh, param::ParamError> {
            Ok(self.answer.clone())
        }
    }

    /// A scene of two baked cubes, one drawn slab and one panel, with a kernel service that
    /// answers `answer`.
    ///
    /// The panel is the fourth node because the rule being measured is a pair: a baked body takes a
    /// boolean and a board beside it does not.
    fn baked_scene(answer: Mesh) -> (Session, Id, Id, Id) {
        let panel = model::Panel::new(
            Id::new(2).expect("id"),
            "Shelf",
            model::PanelNominalSize::new(millimetres(700), millimetres(500)).expect("a legal panel"),
            None,
            millimetres(18),
            Placement::IDENTITY,
        )
        .expect("a valid panel");
        let hinge = Id::new(3).expect("id");
        let other = Id::new(4).expect("id");
        let slab = Id::new(5).expect("id");
        let slab_body = Constructive::extrude(
            Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(100), millimetres(100)]).expect("a slab"),
            millimetres(18),
        )
        .expect("a slab");
        let root = model::Container::new(
            Id::new(1).expect("id"),
            "Root",
            Placement::IDENTITY,
            vec![
                model::Object::new(hinge, "Hinge", Placement::IDENTITY, Geometry::mesh(cube_mesh(millimetres(20))))
                    .into(),
                model::Object::new(
                    other,
                    "Cutter mesh",
                    Placement::new(geom::DVec3::new(5.0, 5.0, 0.0), geom::DQuat::IDENTITY).expect("a placement"),
                    Geometry::mesh(cube_mesh(millimetres(10))),
                )
                .into(),
                model::Object::new(slab, "Slab", Placement::IDENTITY, Geometry::Constructive(slab_body)).into(),
                panel.into(),
            ],
        );
        let project = Project::new(root).expect("a valid project");
        let session = Session::with_directory(project, sample_catalog())
            .with_mesh_boolean(std::sync::Arc::new(StubKernel { answer }));
        (session, hinge, other, slab)
    }

    #[test]
    fn a_boolean_on_a_baked_body_replaces_the_mesh_in_one_revision_and_one_undo_entry() {
        // W2: a baked body has no history to append the step to, so the operation is applied once
        // and the result is the body. The document keeps the cut payload and no parameter.
        let answer = cube_mesh(millimetres(15));
        let (mut session, hinge, cutter, _slab) = baked_scene(answer.clone());
        let before = session
            .project()
            .object(hinge)
            .and_then(|object| object.geometry().as_mesh_asset())
            .map(|asset| asset.hash())
            .expect("a baked body");

        session.dispatch(OBJECT_BOOLEAN_SET_ID, &boolean_params(hinge, "difference", cutter)).expect("the cut");

        assert_eq!(session.project().revision().get(), 1, "one command, one revision");
        let cut = session.project().object(hinge).expect("the hinge").geometry().clone();
        let asset = cut.as_mesh_asset().expect("the body is still one baked mesh");
        assert_eq!(asset.as_mesh(), &answer, "the document holds the operation's own result");
        assert!(cut.as_constructive().is_none(), "and no history");
        assert_ne!(asset.hash(), before, "a new asset, so a node that shared the old one keeps it");
        assert!(session.project().object(cutter).is_none(), "the cutter is spent by the operation");

        session.undo().expect("undo");
        let restored = session
            .project()
            .object(hinge)
            .and_then(|object| object.geometry().as_mesh_asset())
            .map(|asset| asset.hash())
            .expect("a baked body");
        assert_eq!(restored, before, "one undo takes the whole cut back");
        assert!(session.project().object(cutter).is_some(), "and brings the cutter with it");
    }

    #[test]
    fn union_and_intersection_of_two_baked_bodies_each_leave_one_body() {
        for op in ["union", "intersection"] {
            let answer = cube_mesh(millimetres(25));
            let (mut session, hinge, cutter, _slab) = baked_scene(answer.clone());
            session.dispatch(OBJECT_BOOLEAN_SET_ID, &boolean_params(hinge, op, cutter)).expect("the operation");
            assert!(session.project().object(cutter).is_none(), "{op} spends its cutter");
            assert_eq!(
                session.project().object(hinge).and_then(|object| object.geometry().as_mesh()),
                Some(&answer),
                "{op} leaves one body: the target, holding the result"
            );
        }
    }

    #[test]
    fn a_baked_body_cuts_a_drawn_one_and_is_frozen_into_the_step() {
        // The other direction: a mesh is a cutter for a drawn body, and the step stores the mesh
        // itself so a later edit to the source changes nothing (ADR 0197).
        let (mut session, hinge, _other, slab) = baked_scene(cube_mesh(millimetres(25)));
        session.dispatch(OBJECT_BOOLEAN_SET_ID, &boolean_params(slab, "difference", hinge)).expect("the step");
        let body = session.project().object(slab).expect("the slab").geometry().as_constructive().expect("a body");
        let step = body.booleans().next().expect("one step");
        assert!(
            matches!(step.tool().body(), ToolBody::Mesh(_)),
            "the step froze the baked body, not a parameter: {:?}",
            step.tool().body()
        );
        assert!(session.project().object(hinge).is_none(), "the cutter is spent like any other");
    }

    #[test]
    fn a_panel_is_refused_as_a_body_and_the_same_rule_names_the_mesh() {
        // A panel is a board with an outline, banding and machining, and it never joins a boolean;
        // a baked mesh does, which is what the two tests above show.
        let (mut session, hinge, cutter, _slab) = baked_scene(cube_mesh(millimetres(25)));
        let panel = Id::new(2).expect("id");
        assert!(session.project().panel(panel).is_some(), "the fixture holds a board");
        let refused = session.dispatch(OBJECT_BOOLEAN_SET_ID, &boolean_params(panel, "difference", hinge));
        assert!(refused.is_err(), "a panel takes no step");
        assert_eq!(session.project().revision(), Revision::ZERO, "a refusal writes nothing");
        let set = CommandRegistry::new().get(OBJECT_BOOLEAN_SET_ID).expect("the command");
        assert!(!set.enabled(&session, &boolean_params(panel, "difference", hinge)));
        assert!(set.enabled(&session, &boolean_params(hinge, "difference", cutter)), "a baked body is a target");
    }
}
