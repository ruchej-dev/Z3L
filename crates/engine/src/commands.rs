//! Command metadata, the static registry and dispatch errors.

use catalog::{Catalogue, InteriorLibrary, PrototypeLibrary, SkillCardLibrary};
use geom::Contact;
use materials::Catalog as RenderCatalog;
use model::{FillRefusal, Id, ItemId, Level, MachiningId, PanelMaterialDefaults, Project, ProjectError};
use schemars::JsonSchema;
use serde_json::{Value, json};
use text::Message;
use thiserror::Error;

use crate::area_cmds;
use crate::array_cmds;
use crate::catalogue_cmds;
use crate::class_rules::ClassRefusal;
use crate::connection_cmds;
use crate::contour_cmds;
use crate::drafting_cmds;
use crate::drilling_cmds;
use crate::loft_cmds;
use crate::mesh_cmds;
use crate::node_cmds;
use crate::object_cmds;
use crate::panel_cmds;
use crate::plinth_cmds;
use crate::product_cmds;
use crate::profile_cmds;
use crate::prototype_cmds;
use crate::scene_cmds;
use crate::session::Session;
use crate::sweep_cmds;

/// The result of a successful command.
#[derive(Clone, Debug)]
pub struct CommandOutcome {
    created_id: Option<Id>,
    created_machining: Option<MachiningId>,
    warnings: Vec<crate::inspect::Finding>,
}

impl CommandOutcome {
    /// A command that changed the document without creating a new entity.
    pub const fn changed() -> Self {
        Self { created_id: None, created_machining: None, warnings: Vec::new() }
    }

    /// A command that created a node.
    pub const fn created(id: Id) -> Self {
        Self { created_id: Some(id), created_machining: None, warnings: Vec::new() }
    }

    /// A command that created a machining record.
    pub const fn created_machining(id: MachiningId) -> Self {
        Self { created_id: None, created_machining: Some(id), warnings: Vec::new() }
    }

    /// The created node id, if the command created one.
    pub const fn created_id(&self) -> Option<Id> {
        self.created_id
    }

    /// The created machining id, if the command created one.
    pub const fn created_machining_id(&self) -> Option<MachiningId> {
        self.created_machining
    }

    /// The non-blocking warnings this command produced: the edit landed and the reader decides.
    pub fn warnings(&self) -> &[crate::inspect::Finding] {
        &self.warnings
    }

    /// Attaches the warnings the session derived after the command landed.
    pub fn with_warnings(mut self, warnings: Vec<crate::inspect::Finding>) -> Self {
        self.warnings = warnings;
        self
    }
}

impl PartialEq for CommandOutcome {
    fn eq(&self, other: &Self) -> bool {
        self.created_id == other.created_id && self.created_machining == other.created_machining
    }
}

impl Eq for CommandOutcome {}

/// What a creating command adds, as the word a discovery report prints.
///
/// The level is the class trait ADR 0098 names: a furniture part or fitting belongs to a piece,
/// while a free scene object belongs to the scene. It is a *description* of what the command
/// makes, not a gate: a command writes wherever its own parameters are valid, and whether a piece
/// is open is the interface's question, asked by the surfaces that offer the command (ADR 0226).
/// A command that creates nothing declares no [`Creation`].
#[derive(Clone, Copy, Debug)]
pub struct Creation {
    level: Level,
}

impl Creation {
    /// Declares the class level of the node the command creates.
    pub const fn new(level: Level) -> Self {
        Self { level }
    }

    /// The class level of the node the command creates.
    pub const fn level(self) -> Level {
        self.level
    }
}

/// The JSON Schema of one command's parameters, derived from the struct its `run` parses.
///
/// A function rather than a value, so the schema is built when a discovery surface asks for it and
/// costs nothing to a command dispatch or a frame (ADR 0185).
type ParamsSchema = fn() -> Value;

/// What a command may read besides the document it writes.
///
/// The directory, the instances the session resolved and the contact adapter are session state, not
/// document data, and a command reaches them through one value rather than three parameters: the
/// resolve is what `catalogue.detach` copies into the document, and a command that needs none of them
/// still names the same context (ADR 0149).
pub struct Deps<'a> {
    /// The catalogue snapshot the session holds.
    pub catalogue: &'a Catalogue,
    /// The workspace's interior asset library the session holds (N45).
    pub interior: &'a InteriorLibrary,
    /// The workshop's prototype library, built-ins and the user's versioned records (Q3).
    pub prototypes: &'a PrototypeLibrary,
    /// The workshop's skill cards, the validated data records a build names (J12).
    pub skill_cards: &'a SkillCardLibrary,
    /// What the session resolved its instances to, and `None` for a command that declares nothing.
    ///
    /// The resolve walks the whole document, so the session runs it for the commands that read the
    /// answer and for no others: a command that reads this field declares
    /// [`CommandSpec::reading_instances`], and one that does not is handed `None` rather than an
    /// answer that may be older than the document it is about (K18).
    pub instances: Option<&'a crate::parts::Resolve>,
    /// The session's contact adapter.
    pub contact: &'a dyn Contact,
    /// The session's shape provider: what measures a panel or constructive body by its real face.
    pub shapes: &'a dyn model::ShapeProvider,
    /// The session's geometry kernel service: what a body no parameter describes is cut with.
    ///
    /// A baked mesh has no feature history to append a step to, so the operation is applied once and
    /// the result becomes the body; that work needs the kernel, and the kernel is the service the
    /// shell installs beside the contact adapter (ADR 0266, W2).
    pub mesh_boolean: &'a dyn param::MeshBoolean,
    /// The workshop's numbers, as the workspace settings seed them.
    ///
    /// A factory's blank is a preset a command reads rather than a value it stores (O38): the numbers
    /// copied out of it enter the document, the profile does not.
    pub profile: &'a model::WorkshopProfile,
    /// The scene's factory choices for a newly created panel (U225, ADR 0391).
    pub panel_defaults: &'a PanelMaterialDefaults,
    /// The render material library, for validating a factory finish default (U225).
    pub materials: &'a RenderCatalog,
}

/// Metadata and implementation of one document command.
///
/// The id is lowercase `<area>.<verb>` and stable forever. The label is a [`Message`], so the
/// palette, a CLI and the assistant print the same words in the user's language. The parameter
/// schema is derived from the typed struct the command parses, so what a model is told it may send
/// and what the parser accepts cannot drift apart.
#[derive(Clone, Copy, Debug)]
pub struct CommandSpec {
    id: &'static str,
    label: Message,
    schema: ParamsSchema,
    enabled_fn: fn(&Session, &Value) -> bool,
    run_fn: fn(&mut Project, &Deps<'_>, &Value) -> Result<CommandOutcome, CommandError>,
    creation: Option<Creation>,
    reads_instances: bool,
}

impl CommandSpec {
    /// Defines a command from its metadata and implementation.
    ///
    /// `P` is the typed parameter struct the command's `run` parses. Naming it here is what makes
    /// the published schema a description of the parser instead of a second, hand-written table:
    /// one accessor serves the CLI, the documentation and the assistant (ADR 0185).
    pub const fn new<P: JsonSchema>(
        id: &'static str,
        label: Message,
        enabled_fn: fn(&Session, &Value) -> bool,
        run_fn: fn(&mut Project, &Deps<'_>, &Value) -> Result<CommandOutcome, CommandError>,
    ) -> Self {
        Self { id, label, schema: params_schema::<P>, enabled_fn, run_fn, creation: None, reads_instances: false }
    }

    /// Declares that this command reads [`Deps::instances`], so the session resolves them first.
    ///
    /// A command that reads the field must say so here: the session resolves the instances for the
    /// commands that declared it and hands every other one `None`, because the resolve walks the
    /// whole document and a command that never looks at the answer must not pay for it (K18,
    /// `docs/performance.md` §1.1). The declaration is per command and not per dispatch, so a
    /// command cannot be handed a stale answer by a caller that forgot to ask.
    #[must_use]
    pub const fn reading_instances(mut self) -> Self {
        self.reads_instances = true;
        self
    }

    /// Whether this command declared that it reads [`Deps::instances`].
    pub const fn reads_instances(self) -> bool {
        self.reads_instances
    }

    /// The JSON Schema of the parameters this command takes.
    ///
    /// It is the schema of the struct the command parses, so a caller can build a request without
    /// reading our source: every required field, every optional one and the closed set of names
    /// (`additionalProperties: false`, because every parameter struct denies unknown fields).
    pub fn params_schema(self) -> Value {
        (self.schema)()
    }

    /// Echoes one parameter object with the units its schema names, and the unit problems found.
    ///
    /// The schema is the source of the unit, so a new command cannot forget the echo: a field's
    /// `unit` annotation is what the dry run prints and what the physical-bound refusal reads.
    pub fn param_echo(self, params: &Value) -> crate::param_echo::ParamEcho {
        crate::param_echo::echo_params(&self, params)
    }

    /// Declares what the command creates, so a discovery surface can say which level it builds.
    pub const fn creating(mut self, creation: Creation) -> Self {
        self.creation = Some(creation);
        self
    }

    /// The stable command id.
    pub const fn id(self) -> &'static str {
        self.id
    }

    /// The user-facing command label.
    pub const fn label(self) -> Message {
        self.label
    }

    /// The class level of the node the command creates, or `None` when it creates none.
    ///
    /// A discovery surface reads it — the command line's `commands --json` and the assistant — so a
    /// caller knows whether an id builds something before it dispatches it. It says nothing about
    /// where the command may write and nothing about the parameters.
    pub const fn creation_level(self) -> Option<Level> {
        match self.creation {
            Some(creation) => Some(creation.level()),
            None => None,
        }
    }

    /// The word a report prints for what this command creates, or `None` when it creates nothing.
    ///
    /// The four words are English because they are a wire contract read by a machine, not a
    /// sentence the interface translates — the same reading [`CommandError`]'s display takes. The
    /// command line's discovery report and the tool list a model reads print this one word, so the
    /// two cannot name one level differently.
    pub const fn creation_word(self) -> Option<&'static str> {
        match self.creation_level() {
            Some(Level::Product) => Some("product"),
            Some(Level::Component) => Some("component"),
            Some(Level::Part) => Some("part"),
            Some(Level::Fitting) => Some("fitting"),
            None => None,
        }
    }

    /// Whether the command applies to this session and these parameters.
    ///
    /// This is a pure check for menus, toolbars and enabled state. It never mutates the document,
    /// and it is where a surface keeps its own rule — the open product among a creation command's
    /// parameters, for instance — because a command writes wherever its parameters are valid
    /// (ADR 0226).
    pub fn enabled(self, session: &Session, params: &Value) -> bool {
        (self.enabled_fn)(session, params)
    }

    /// Runs the command on a working copy of the document.
    ///
    /// `deps` is what the session knows besides the document: the directory, the contact adapter —
    /// the placement guard measures a body by its own surface through it, and the drag's rule is
    /// handed the same one, so a release never refuses a place the preview showed (ADR 0166,
    /// ADR 0179) — and the instances it resolved.
    pub(crate) fn run(
        self,
        project: &mut Project,
        deps: &Deps<'_>,
        params: &Value,
    ) -> Result<CommandOutcome, CommandError> {
        (self.run_fn)(project, deps, params)
    }
}

/// The schema of `P`, in the JSON Schema dialect [`schemars`] emits.
///
/// A pure function of the type: no session, no document and no failure path, because the value is
/// built from a derive over a `serde` type rather than serialized from a running document. The one
/// thing the derive cannot say is a unit — a field's own doc comment shadows the type's, so a length
/// described as "side along +X" arrives without its micrometres (X115, J19) — and the pass below
/// states it from [`UNITS`] instead of from a hundred field comments.
fn params_schema<P: JsonSchema>() -> Value {
    let mut schema = schemars::schema_for!(P).to_value();
    annotate_units(&mut schema);
    schema
}

/// The unit every number of a type is in, as the schema annotation a caller reads.
///
/// The rows are the types whose numbers a caller sends, not a table of fields: a new command that
/// takes a [`units::Length`] is annotated by name, so a unit cannot be forgotten. The words are the
/// guide's (`engine::guide().units`) and the type's own doc comment, so one vocabulary serves both.
const UNITS: [(&str, &str); 3] = [("Length", "micrometres"), ("Degrees", "millidegrees"), ("Placement", "millimetres")];

/// Writes `unit` beside every `$ref` to a type [`UNITS`] names, through the whole schema.
///
/// A JSON Schema annotation is an open object, so an unknown key is legal and a validator ignores it;
/// this one is what a caller reads to know that `2400000` is 2.4 m and `2400.0` is 2.4 m in a
/// placement. A field description is left alone: the unit is a property of the type, so it is
/// written once per occurrence from one table rather than restated in prose that can drift.
fn annotate_units(value: &mut Value) {
    match value {
        Value::Object(map) => {
            let named = map.get("$ref").and_then(Value::as_str).and_then(|reference| reference.rsplit('/').next());
            if let Some(name) = named
                && let Some((_, unit)) = UNITS.iter().find(|(type_name, _)| *type_name == name)
            {
                map.insert("unit".to_owned(), Value::from(*unit));
            }
            for (key, inner) in map.iter_mut() {
                if key != "unit" {
                    annotate_units(inner);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                annotate_units(item);
            }
        }
        _ => {}
    }
}

/// The commands compiled into this build.
static COMMANDS: &[CommandSpec] = &[
    panel_cmds::CREATE,
    panel_cmds::CREATE_STANDARD,
    panel_cmds::FILL,
    panel_cmds::CONTOUR_CREATE,
    panel_cmds::OUTLINE_SET,
    panel_cmds::BUILD_SET,
    panel_cmds::OUTLINE_CONTOUR,
    node_cmds::ASSEMBLY_CREATE,
    product_cmds::PRODUCT_CREATE,
    product_cmds::PRODUCT_ENVELOPE_SET,
    panel_cmds::RENAME,
    node_cmds::NODE_RENAME,
    node_cmds::NODE_NAME_AUTO,
    panel_cmds::RESIZE,
    panel_cmds::TRIM_SET,
    panel_cmds::MATERIAL_SET,
    panel_cmds::THICKNESS_SET,
    panel_cmds::EDGE_BANDING_SET,
    panel_cmds::EDGE_BANDING_SET_MANY,
    panel_cmds::EDGE_BANDING_CLEAR,
    panel_cmds::CORNER_BANDING_SET,
    panel_cmds::CORNER_BANDING_CLEAR,
    panel_cmds::RING_BANDING_SET,
    panel_cmds::RING_BANDING_CLEAR,
    panel_cmds::CORNER_SET,
    panel_cmds::CORNER_CLEAR,
    panel_cmds::BOW_SET,
    panel_cmds::BOW_CLEAR,
    panel_cmds::BEVEL_SET,
    panel_cmds::BEVEL_CLEAR,
    panel_cmds::BEND_SET,
    panel_cmds::BEND_CLEAR,
    plinth_cmds::OBJECT_PLINTH_CREATE,
    plinth_cmds::OBJECT_PLINTH_TYPE_SET,
    panel_cmds::EDGE_PROFILE_SET,
    panel_cmds::EDGE_PROFILE_CLEAR,
    panel_cmds::MACHINING_ADD,
    panel_cmds::PANEL_CUTOUT_CUT,
    panel_cmds::MACHINING_UPDATE,
    panel_cmds::MACHINING_REMOVE,
    panel_cmds::MACHINING_MOVE,
    node_cmds::NODE_DELETE,
    node_cmds::NODE_DELETE_MANY,
    node_cmds::NODE_DUPLICATE,
    array_cmds::NODE_ARRAY_CREATE,
    array_cmds::NODE_ARRAY_SET,
    array_cmds::NODE_ARRAY_CONVERT_TO_OBJECTS,
    node_cmds::NODE_GROUP,
    node_cmds::NODE_REPARENT,
    node_cmds::NODE_UNGROUP,
    node_cmds::NODE_CONTACT_PLANE_ADD,
    node_cmds::NODE_CONTACT_PLANE_SET,
    node_cmds::NODE_CONTACT_PLANE_REMOVE,
    node_cmds::NODE_CONTACT_PLANE_PRIMARY,
    node_cmds::NODE_CONTACT_PLANE_CLEAR,
    node_cmds::NODE_CONTACT_PLACE,
    node_cmds::NODE_CONTACT_DETACH,
    node_cmds::NODE_PLACEMENT_SET,
    node_cmds::NODE_PLACEMENT_WORLD_ZERO,
    node_cmds::NODE_PLACEMENT_SET_MANY,
    node_cmds::NODE_CUTAWAY_SET,
    node_cmds::NODE_DECOR_SET,
    node_cmds::NODE_DECOR_DIRECTION_SET,
    node_cmds::NODE_MATERIAL_SET,
    node_cmds::NODE_MATERIAL_SET_MANY,
    node_cmds::NODE_PIVOT_SET,
    node_cmds::NODE_PIVOT_CENTER,
    node_cmds::NODE_ORIGIN_REBASE,
    node_cmds::NODE_PROPERTY_SET,
    node_cmds::NODE_PROPERTY_SET_MANY,
    node_cmds::NODE_PROPERTY_CLEAR,
    node_cmds::NODE_COMPONENT_CONVERT_TO_GROUP,
    object_cmds::OBJECT_PRIMITIVE_CREATE,
    object_cmds::OBJECT_PRIMITIVE_REPLACE,
    object_cmds::OBJECT_EXTRUDE_CREATE,
    object_cmds::OBJECT_CUBOID_CREATE,
    object_cmds::OBJECT_CYLINDER_CREATE,
    object_cmds::OBJECT_EXTRUDE_HEIGHT_SET,
    object_cmds::OBJECT_CONTOUR_REPLACE,
    object_cmds::OBJECT_PATH_CREATE,
    object_cmds::OBJECT_PATH_EXTRUDE,
    object_cmds::OBJECT_PATH_REPLACE,
    object_cmds::OBJECT_TOOL_SET,
    object_cmds::OBJECT_BOOLEAN_SET,
    object_cmds::OBJECT_BOOLEAN_REMOVE,
    object_cmds::OBJECT_COLLAPSE,
    object_cmds::OBJECT_MESH_CREATE,
    object_cmds::OBJECT_CONSTRUCTIVE_CREATE,
    profile_cmds::OBJECT_PROFILE_CREATE,
    profile_cmds::OBJECT_PROFILE_GUIDE_SET,
    profile_cmds::OBJECT_PROFILE_CONTOUR_SET,
    profile_cmds::OBJECT_PROFILE_SECTION_SET,
    profile_cmds::OBJECT_PROFILE_ENDS_SET,
    profile_cmds::OBJECT_PROFILE_ORIENTATION_SET,
    sweep_cmds::OBJECT_SWEEP_CREATE,
    sweep_cmds::OBJECT_SWEEP_FROM_PATHS,
    sweep_cmds::OBJECT_SWEEP_SECTION_SET,
    sweep_cmds::OBJECT_SWEEP_GUIDE_SET,
    sweep_cmds::OBJECT_SWEEP_SCALE_SET,
    sweep_cmds::OBJECT_SWEEP_TWIST_SET,
    sweep_cmds::OBJECT_SWEEP_ORIENTATION_SET,
    sweep_cmds::OBJECT_SWEEP_ENDS_SET,
    loft_cmds::OBJECT_LOFT_CREATE,
    loft_cmds::OBJECT_LOFT_FROM_PATHS,
    loft_cmds::OBJECT_LOFT_SECTION_ADD,
    loft_cmds::OBJECT_LOFT_SECTION_REMOVE,
    loft_cmds::OBJECT_LOFT_SECTION_REORDER,
    loft_cmds::OBJECT_LOFT_SECTION_SET,
    loft_cmds::OBJECT_LOFT_ENDS_SET,
    area_cmds::OBJECT_AREA_EXTRUDE,
    contour_cmds::CONTOUR_UNION,
    contour_cmds::CONTOUR_SUBTRACT,
    contour_cmds::CONTOUR_INTERSECT,
    mesh_cmds::MESH_VERTICES_MOVE,
    drilling_cmds::DRILLING_CREATE,
    drilling_cmds::DRILLING_REPLACE,
    drilling_cmds::DRILLING_BLANK_APPLY,
    drilling_cmds::DRILLING_APPLY,
    drilling_cmds::DRILLING_REMOVE,
    scene_cmds::CAMERA_CREATE,
    scene_cmds::CAMERA_AIM_SET,
    scene_cmds::LIGHT_AIM_SET,
    scene_cmds::LIGHT_CREATE,
    scene_cmds::LIGHT_RIG_CREATE,
    scene_cmds::SCENE_ACTIVE_CAMERA_SET,
    scene_cmds::CAMERA_PROJECTION_SET,
    scene_cmds::CAMERA_LENS_SET,
    scene_cmds::CAMERA_LOOK_SET,
    scene_cmds::CAMERA_LOOK_CLEAR,
    scene_cmds::CAMERA_SIZE_SET,
    scene_cmds::SCENE_ROOM_CREATE,
    scene_cmds::SCENE_ENVIRONMENT_SET,
    scene_cmds::LIGHT_IES_SET,
    scene_cmds::LIGHT_PARAMS_SET,
    connection_cmds::CONNECTION_CREATE,
    connection_cmds::CONNECTION_JOIN,
    connection_cmds::CONNECTION_FASTENER_SET,
    connection_cmds::CONNECTION_JOINTS_SET,
    connection_cmds::CONNECTION_SPAN_SET,
    connection_cmds::CONNECTION_RULE_SET,
    connection_cmds::CONNECTION_PLUG_SET,
    connection_cmds::CONNECTION_PATCH_SET,
    connection_cmds::CONNECTION_REMOVE,
    drafting_cmds::DIMENSION_CREATE,
    drafting_cmds::DIMENSION_SET,
    drafting_cmds::DIMENSION_REMOVE,
    drafting_cmds::DIMENSION_CONVERT,
    drafting_cmds::ANNOTATION_CREATE,
    drafting_cmds::ANNOTATION_SET,
    drafting_cmds::ANNOTATION_REMOVE,
    drafting_cmds::ANNOTATION_CONVERT,
    catalogue_cmds::INSERT,
    catalogue_cmds::FITTING_CREATE,
    catalogue_cmds::DETACH,
    catalogue_cmds::RELINK,
    catalogue_cmds::INSTANCE_DRILL_SET,
    prototype_cmds::INSTANTIATE,
    prototype_cmds::SKILL_CARD_BUILD,
];

/// A worked minimal example of one command's parameters, with the units its fields carry.
///
/// The example is the one a person copies into a recipe after `z3l command <id> --example`: its
/// ids are the sample scene's (panel 2, camera 5, light 6), its fields are the required ones and
/// its `units` map names every physical field from the schema's own annotation.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandExample {
    /// The stable command id.
    pub id: &'static str,
    /// A minimal parameters object that parses and dispatches on the sample scene.
    pub params: Value,
    /// The unit name by parameter path, from the schema's `unit` annotations.
    pub units: serde_json::Map<String, Value>,
    /// One sentence naming the command's unit rule.
    pub says: &'static str,
}

/// The curated examples for the commands a unit trap is easiest to fall into.
///
/// The sample ids are the starter scene's: panel 2 (and 4 inside the group 3), camera 5 and
/// light 6. Each object includes only the required parameters, so it is the minimal request the
/// command accepts.
fn worked_example(id: &str) -> Option<(Value, &'static str)> {
    match id {
        "node.placement.set" => Some((
            json!({
                "node": 2,
                "placement": {
                    "translation": [100.0, 0.0, 500.0],
                    "rotation": [0.0, 0.0, 0.0, 1.0]
                }
            }),
            "`placement.translation` is in millimetres (100 is 0.1 m, 500 is 500 mm) and \
             `placement.rotation` is a unit quaternion [x, y, z, w], not degrees; every `Length` \
             field elsewhere — a panel's nominal size, an aim target, a profile radius — is in \
             micrometres, 1000× a millimetre number. Id 2 is the sample shelf.",
        )),
        "camera.aim.set" => Some((
            json!({
                "camera": 5,
                "target": [0, 0, 500000]
            }),
            "`target` is a world point in micrometres (500000 is 500 mm = 0.5 m), while a \
             placement's translation is in millimetres; the camera keeps its position and only its \
             rotation is aimed at the point. Id 5 is the sample scene's camera.",
        )),
        "light.params.set" => Some((
            json!({
                "light": 6,
                "kind": "area",
                "color": [1.0, 0.98, 0.95],
                "intensity": 40.0,
                "size": {"width": 1_200_000, "height": 1_400_000}
            }),
            "`size.width` and `size.height` are micrometres (1200000 is 1200 mm), while a \
             placement translation is millimetres; `color` is linear RGB inside 0.0..=1.0, and \
             `intensity` is watts for an area or point light or a sun's multiplier. Id 6 is the \
             sample scene's light.",
        )),
        "panel.edge_profile.set" => Some((
            json!({
                "panel": 2,
                "target": {"kind": "edge", "source": {"kind": "rect", "edge": 1}},
                "profile": {"kind": "roundover", "top_radius": 3000, "bottom_radius": 0}
            }),
            "`profile.top_radius`, `profile.bottom_radius`, `offset` and `length` are micrometres \
             (3000 is 3 mm), while a placement translation is in millimetres; `target` names an \
             outline edge by its id or a ring segment, never a coordinate. Id 2 is the sample \
             shelf and edge 1 is its first straight outline edge.",
        )),
        _ => None,
    }
}

/// A lookup table for the compiled command specs.
#[derive(Clone, Copy, Debug, Default)]
pub struct CommandRegistry;

impl CommandRegistry {
    /// Creates a registry handle. The specs themselves are static.
    pub const fn new() -> Self {
        Self
    }

    /// All registered commands, in display order.
    pub const fn specs(&self) -> &'static [CommandSpec] {
        COMMANDS
    }

    /// Finds a command by its stable id.
    pub fn get(&self, id: &str) -> Option<&'static CommandSpec> {
        COMMANDS.iter().find(|spec| spec.id == id)
    }

    /// The worked example of `id`, when the command has one.
    pub fn example(&self, id: &str) -> Option<CommandExample> {
        let spec = self.get(id)?;
        let (params, says) = worked_example(id)?;
        let units = (*spec).param_echo(&params).units();
        Some(CommandExample { id: spec.id(), params, units, says })
    }

    /// Every worked example in registry order.
    pub fn examples(&self) -> Vec<CommandExample> {
        self.specs().iter().filter_map(|spec| self.example(spec.id())).collect()
    }
}

/// Why a command could not be dispatched or a history operation failed.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum CommandError {
    /// No command with this id is registered.
    #[error("unknown command `{id}`")]
    UnknownCommand {
        /// The id that was requested.
        id: String,
    },
    /// The parameters do not match the command's typed parameter struct.
    #[error("invalid parameters for `{command}`: {message}")]
    InvalidParams {
        /// The stable command id.
        command: &'static str,
        /// A human-readable parse or validation message.
        message: String,
    },
    /// The command reads the resolved instances without declaring it, so the session handed none.
    #[error(
        "`{command}` reads the instances the session resolved and does not declare it: a command \
         says `CommandSpec::reading_instances` when it reads `Deps::instances`"
    )]
    UndeclaredResolve {
        /// The stable command id.
        command: &'static str,
    },
    /// The instance's part document is not resolved, so there is nothing to copy.
    #[error("`{command}` cannot detach node {node}: its record or its part document is not there")]
    Unresolved {
        /// The stable command id.
        command: &'static str,
        /// The instance that names a record the session could not resolve.
        node: Id,
    },
    /// The record carries no model and the caller asked for one.
    #[error(
        "`{command}` cannot place record {item}: the library holds no model for it, so there is no shape \
         to draw — the record's own dimensions can stand in when a phantom is asked for"
    )]
    MissingModel {
        /// The stable command id.
        command: &'static str,
        /// The record that names no model.
        item: model::ItemId,
    },
    /// The document rejected the change.
    #[error(transparent)]
    Model(#[from] ProjectError),
    /// The node's class forbids what the command would do.
    #[error("`{command}` is not allowed for this object: {refusal}")]
    ClassRefused {
        /// The stable command id.
        command: &'static str,
        /// What the class forbids.
        refusal: ClassRefusal,
    },
    /// Deriving geometry for the command failed.
    #[error("cannot evaluate `{command}`: {message}")]
    Evaluation {
        /// The stable command id.
        command: &'static str,
        /// A human-readable evaluation message.
        message: String,
    },
    /// The point a command measured names no niche, in the query's own sentence.
    #[error("{message}")]
    NoNiche {
        /// The sentence the query prints for the same point.
        message: String,
    },
    /// The void a fill measured leaves no part the board can make.
    #[error("`{command}` cannot fill the void: {refusal}")]
    FillRefused {
        /// The stable command id.
        command: &'static str,
        /// Why the measured void has no part in it.
        refusal: FillRefusal,
    },
    /// The workshop's catalogue holds no material the part could be cut from.
    #[error("`{command}` needs a board: the catalogue holds no panel material")]
    NoMaterial {
        /// The stable command id.
        command: &'static str,
    },
    /// The catalogue does not contain the requested material.
    #[error("unknown material {material}")]
    UnknownMaterial {
        /// The missing material id.
        material: ItemId,
    },
    /// The catalogue does not contain the record a command was handed.
    #[error("unknown catalogue record {item}")]
    UnknownRecord {
        /// The missing record id.
        item: ItemId,
    },
    /// The record a fitting command was handed is not classed as a fitting.
    #[error("`{command}` cannot place catalogue record {item} ({name}) as a fitting: {reason}")]
    NotFitting {
        /// The stable command id.
        command: &'static str,
        /// The record that was refused.
        item: ItemId,
        /// The record's name.
        name: String,
        /// Why its class is not a fitting class.
        reason: String,
    },
    /// The placement would put a part inside one that stays behind.
    #[error("`{command}`: `{moved}` would come to rest inside `{standing}`")]
    RestingInTheWay {
        /// The stable command id.
        command: &'static str,
        /// The part the placement moves or creates.
        moved: String,
        /// The part that stays behind and is in the way.
        standing: String,
    },
    /// One of a drilling's bores points at no panel, so it would drill nothing.
    #[error("`{command}`: the {bore} bore of the drilling \"{name}\" crosses no panel, so it would drill nothing")]
    AxisMissesEveryPanel {
        /// The stable command id.
        command: &'static str,
        /// The segment's name, as the person gave it.
        name: String,
        /// Which of the two bores: the main one runs forward and the response backwards.
        bore: &'static str,
    },
    /// A drilling's axis lies in the plane of a panel's face, so its bore would run along the surface.
    #[error(
        "`{command}`: the drilling \"{name}\" runs along the face of \"{panel}\", so its bore would cut the \
         surface and not the material"
    )]
    AxisLiesInAFace {
        /// The stable command id.
        command: &'static str,
        /// The segment's name, as the person gave it.
        name: String,
        /// The panel whose face the axis lies in, which is the one the person must move away from.
        panel: String,
    },
    /// The workshop's standards hold no blank under the label a command was handed.
    #[error("`{command}`: this workshop's standards hold no blank called \"{blank}\"")]
    UnknownBlank {
        /// The stable command id.
        command: &'static str,
        /// The label the command was handed.
        blank: String,
    },
    /// A blind bore is deeper than the material the panel holds where the axis meets it.
    #[error("`{command}`: a blind bore of {depth} is deeper than the {stack} the axis crosses in \"{panel}\"")]
    DepthBeyondStack {
        /// The stable command id.
        command: &'static str,
        /// The depth the author typed.
        depth: units::Length,
        /// The material the axis crosses there.
        stack: units::Length,
        /// The panel's name.
        panel: String,
    },
    /// There is no earlier document state to restore.
    #[error("nothing to undo")]
    NothingToUndo,
    /// There is no undone command to reapply.
    #[error("nothing to redo")]
    NothingToRedo,
}

impl CommandError {
    /// A class gate's refusal, tagged with the command that asked it.
    pub(crate) fn class(command: &'static str, refusal: ClassRefusal) -> Self {
        Self::ClassRefused { command, refusal }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use text::Lang;

    #[test]
    fn the_unit_trap_examples_parse_and_dispatch_on_the_sample_scene() {
        // U193: the four commands whose units the kitchen session confused carry a minimal
        // request that parses and dispatches on the sample scene (panels 2 and 4, camera 5 and
        // light 6). The examples name their units, so a caller copying one sees both scales.
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let root = session.project().root().id();
        session
            .dispatch(
                "camera.create",
                &json!({
                    "parent": root,
                    "name": "Camera",
                    "placement": {"translation": [0.0, -2300.0, 1600.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
                    "projection": {"kind": "perspective", "fov_y": 50000}
                }),
            )
            .expect("the sample camera is created");
        session
            .dispatch(
                "light.create",
                &json!({
                    "parent": root,
                    "name": "Window",
                    "placement": {"translation": [0.0, -2000.0, 2000.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
                    "kind": "area",
                    "color": [1.0, 1.0, 1.0],
                    "intensity": 40.0,
                    "size": {"width": 1200000, "height": 1400000}
                }),
            )
            .expect("the sample light is created");
        assert!(session.project().camera(model::Id::new(5).expect("an id")).is_some());
        assert!(session.project().light(model::Id::new(6).expect("an id")).is_some());

        let registry = CommandRegistry::new();
        assert_eq!(registry.examples().len(), 4, "the four unit-trap examples");
        for id in ["panel.edge_profile.set", "node.placement.set", "camera.aim.set", "light.params.set"] {
            let example = registry.example(id).expect("a curated example exists");
            assert!(example.params.is_object(), "{id}: the example is a parameter object");
            assert!(!example.units.is_empty(), "{id}: the example names its units");
            assert!(
                example.says.contains("micrometres") && example.says.contains("millimetres"),
                "{id}: the sentence names both units: {}",
                example.says
            );
            session.dispatch(id, &example.params).unwrap_or_else(|error| panic!("{id} example refused: {error}"));
        }
    }

    #[test]
    fn only_a_command_that_reads_the_instances_declares_it() {
        // The session resolves the instances, and walks the whole document to do it, for the
        // commands whose spec says they read `Deps::instances` — and for no others (K18). A command
        // that reads the field without declaring it is handed `None` and refuses with
        // `UndeclaredResolve`, so this list is the inventory the compiler cannot check.
        let declared: Vec<&str> =
            CommandRegistry::new().specs().iter().filter(|spec| spec.reads_instances()).map(|spec| spec.id()).collect();
        assert_eq!(declared, ["catalogue.detach"], "the commands that read `Deps::instances`");
    }

    #[test]
    fn every_schema_that_takes_a_length_says_which_unit_it_is_in() {
        // A model built the first wardrobe a thousand times its size because a field's own doc comment
        // ("side along +X") shadowed the type's, so nothing on the surface said micrometres (X115,
        // J19). The unit is a property of the type, so it is annotated on every occurrence from one
        // table; this test is what stops a new field from arriving without one.
        let registry = CommandRegistry::new();
        let mut seen: Vec<String> = Vec::new();
        for spec in registry.specs() {
            let schema = spec.params_schema();
            let mut refs: Vec<(String, Option<String>)> = Vec::new();
            collect_units(&schema, &mut refs);
            for (name, unit) in refs {
                let Some((_, expected)) = UNITS.iter().find(|(type_name, _)| *type_name == name) else {
                    continue;
                };
                assert_eq!(
                    unit.as_deref(),
                    Some(*expected),
                    "{} takes `{name}`, so its schema must say `{expected}`",
                    spec.id()
                );
                seen.push(name);
            }
        }
        for (name, _) in UNITS {
            assert!(
                seen.iter().any(|seen| seen == name),
                "no command schema references `{name}`, so the table row is stale"
            );
        }
    }

    /// Every `$ref` in a schema with the `unit` written beside it, through the whole object.
    fn collect_units(value: &Value, found: &mut Vec<(String, Option<String>)>) {
        match value {
            Value::Object(map) => {
                if let Some(name) = map.get("$ref").and_then(Value::as_str).and_then(|schema| schema.rsplit('/').next())
                {
                    let unit = map.get("unit").and_then(Value::as_str).map(str::to_owned);
                    found.push((name.to_owned(), unit));
                }
                for (key, inner) in map {
                    if key != "unit" {
                        collect_units(inner, found);
                    }
                }
            }
            Value::Array(items) => {
                for item in items {
                    collect_units(item, found);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn registry_exposes_panel_commands() {
        let registry = CommandRegistry::new();
        let create = registry.get("panel.create").expect("panel.create is registered");
        assert_eq!(create.id(), "panel.create");
        assert_eq!(create.label().text(Lang::En), "Create panel");
        let rename = registry.get("panel.rename").expect("panel.rename is registered");
        assert_eq!(rename.id(), "panel.rename");
        assert_eq!(rename.label().text(Lang::En), "Rename panel");
        let resize = registry.get("panel.resize").expect("panel.resize is registered");
        assert_eq!(resize.id(), "panel.resize");
        assert_eq!(resize.label().text(Lang::En), "Resize panel");
        let material = registry.get("panel.material.set").expect("panel.material.set is registered");
        assert_eq!(material.id(), "panel.material.set");
        assert_eq!(material.label().text(Lang::En), "Set panel material");
        let band = registry.get("panel.edge_banding.set").expect("panel.edge_banding.set is registered");
        assert_eq!(band.id(), "panel.edge_banding.set");
        assert_eq!(band.label().text(Lang::En), "Set edge banding");
        let clear = registry.get("panel.edge_banding.clear").expect("panel.edge_banding.clear is registered");
        assert_eq!(clear.id(), "panel.edge_banding.clear");
        assert_eq!(clear.label().text(Lang::En), "Clear edge banding");
        let band_many = registry.get("panel.edge_banding.set_many").expect("panel.edge_banding.set_many is registered");
        assert_eq!(band_many.id(), "panel.edge_banding.set_many");
        assert_eq!(band_many.label().text(Lang::En), "Assign edge banding to selection");
        let corner_band_set = registry.get("panel.corner_banding.set").expect("panel.corner_banding.set is registered");
        assert_eq!(corner_band_set.id(), "panel.corner_banding.set");
        assert_eq!(corner_band_set.label().text(Lang::En), "Set corner banding");
        let corner_band_clear =
            registry.get("panel.corner_banding.clear").expect("panel.corner_banding.clear is registered");
        assert_eq!(corner_band_clear.id(), "panel.corner_banding.clear");
        assert_eq!(corner_band_clear.label().text(Lang::En), "Clear corner banding");
        let corner_set = registry.get("panel.corner.set").expect("panel.corner.set is registered");
        assert_eq!(corner_set.id(), "panel.corner.set");
        assert_eq!(corner_set.label().text(Lang::En), "Set corner feature");
        let corner_clear = registry.get("panel.corner.clear").expect("panel.corner.clear is registered");
        assert_eq!(corner_clear.id(), "panel.corner.clear");
        assert_eq!(corner_clear.label().text(Lang::En), "Clear corner feature");
        let bow_set = registry.get("panel.bow.set").expect("panel.bow.set is registered");
        assert_eq!(bow_set.id(), "panel.bow.set");
        assert_eq!(bow_set.label().text(Lang::En), "Set edge bow");
        let bow_clear = registry.get("panel.bow.clear").expect("panel.bow.clear is registered");
        assert_eq!(bow_clear.id(), "panel.bow.clear");
        assert_eq!(bow_clear.label().text(Lang::En), "Clear edge bow");
        let bevel_set = registry.get("panel.bevel.set").expect("panel.bevel.set is registered");
        assert_eq!(bevel_set.id(), "panel.bevel.set");
        assert_eq!(bevel_set.label().text(Lang::En), "Set end bevel");
        let bevel_clear = registry.get("panel.bevel.clear").expect("panel.bevel.clear is registered");
        assert_eq!(bevel_clear.id(), "panel.bevel.clear");
        assert_eq!(bevel_clear.label().text(Lang::En), "Clear end bevel");
        let add = registry.get("panel.machining.add").expect("panel.machining.add is registered");
        assert_eq!(add.id(), "panel.machining.add");
        assert_eq!(add.label().text(Lang::En), "Add machining");
        let update = registry.get("panel.machining.update").expect("panel.machining.update is registered");
        assert_eq!(update.id(), "panel.machining.update");
        assert_eq!(update.label().text(Lang::En), "Update machining");
        let remove = registry.get("panel.machining.remove").expect("panel.machining.remove is registered");
        assert_eq!(remove.id(), "panel.machining.remove");
        assert_eq!(remove.label().text(Lang::En), "Remove machining");
        let reposition = registry.get("panel.machining.move").expect("panel.machining.move is registered");
        assert_eq!(reposition.id(), "panel.machining.move");
        assert_eq!(reposition.label().text(Lang::En), "Move machining");
        let outline_set = registry.get("panel.outline.set").expect("panel.outline.set is registered");
        assert_eq!(outline_set.id(), "panel.outline.set");
        assert_eq!(outline_set.label().text(Lang::En), "Set panel outline");
        let outline_contour = registry.get("panel.outline.to_contour").expect("panel.outline.to_contour is registered");
        assert_eq!(outline_contour.id(), "panel.outline.to_contour");
        assert_eq!(outline_contour.label().text(Lang::En), "Bake panel outline into a contour");
        let assembly_create = registry.get("assembly.create").expect("assembly.create is registered");
        assert_eq!(assembly_create.id(), "assembly.create");
        assert_eq!(assembly_create.label().text(Lang::En), "Create assembly");
        let product_create = registry.get("product.create").expect("product.create is registered");
        assert_eq!(product_create.id(), "product.create");
        assert_eq!(product_create.label().text(Lang::En), "Create product frame");
        let envelope_set = registry.get("product.envelope.set").expect("product.envelope.set is registered");
        assert_eq!(envelope_set.id(), "product.envelope.set");
        assert_eq!(envelope_set.label().text(Lang::En), "Set product frame size");
        let node_rename = registry.get("node.rename").expect("node.rename is registered");
        assert_eq!(node_rename.id(), "node.rename");
        assert_eq!(node_rename.label().text(Lang::En), "Rename");
        let delete = registry.get("node.delete").expect("node.delete is registered");
        assert_eq!(delete.id(), "node.delete");
        assert_eq!(delete.label().text(Lang::En), "Delete");
        let delete_many = registry.get("node.delete.many").expect("node.delete.many is registered");
        assert_eq!(delete_many.id(), "node.delete.many");
        assert_eq!(delete_many.label().text(Lang::En), "Delete selection");
        let duplicate = registry.get("node.duplicate").expect("node.duplicate is registered");
        assert_eq!(duplicate.id(), "node.duplicate");
        assert_eq!(duplicate.label().text(Lang::En), "Duplicate");
        let group = registry.get("node.group").expect("node.group is registered");
        assert_eq!(group.id(), "node.group");
        assert_eq!(group.label().text(Lang::En), "Group");
        let reparent = registry.get("node.reparent").expect("node.reparent is registered");
        assert_eq!(reparent.id(), "node.reparent");
        assert_eq!(reparent.label().text(Lang::En), "Move to group");
        let ungroup = registry.get("node.ungroup").expect("node.ungroup is registered");
        assert_eq!(ungroup.id(), "node.ungroup");
        assert_eq!(ungroup.label().text(Lang::En), "Ungroup");
        let placement = registry.get("node.placement.set").expect("node.placement.set is registered");
        assert_eq!(placement.id(), "node.placement.set");
        assert_eq!(placement.label().text(Lang::En), "Place");
        let placement_world_zero =
            registry.get("node.placement.world_zero").expect("node.placement.world_zero is registered");
        assert_eq!(placement_world_zero.id(), "node.placement.world_zero");
        assert_eq!(placement_world_zero.label().text(Lang::En), "Place at world zero");
        let placement_many = registry.get("node.placement.set_many").expect("node.placement.set_many is registered");
        assert_eq!(placement_many.id(), "node.placement.set_many");
        assert_eq!(placement_many.label().text(Lang::En), "Place selection");
        let pivot_set = registry.get("node.pivot.set").expect("node.pivot.set is registered");
        assert_eq!(pivot_set.id(), "node.pivot.set");
        assert_eq!(pivot_set.label().text(Lang::En), "Set pivot");
        let pivot_center = registry.get("node.pivot.center").expect("node.pivot.center is registered");
        assert_eq!(pivot_center.id(), "node.pivot.center");
        assert_eq!(pivot_center.label().text(Lang::En), "Center pivot");
        let origin_rebase = registry.get("node.origin.rebase").expect("node.origin.rebase is registered");
        assert_eq!(origin_rebase.id(), "node.origin.rebase");
        assert_eq!(origin_rebase.label().text(Lang::En), "Rebase origin");
        let property_set = registry.get("node.property.set").expect("node.property.set is registered");
        assert_eq!(property_set.id(), "node.property.set");
        assert_eq!(property_set.label().text(Lang::En), "Set property");
        let property_many = registry.get("node.property.set_many").expect("node.property.set_many is registered");
        assert_eq!(property_many.id(), "node.property.set_many");
        assert_eq!(property_many.label().text(Lang::En), "Set properties");
        let property_clear = registry.get("node.property.clear").expect("node.property.clear is registered");
        assert_eq!(property_clear.id(), "node.property.clear");
        assert_eq!(property_clear.label().text(Lang::En), "Clear property");
        let convert =
            registry.get("node.component.convert_to_group").expect("node.component.convert_to_group is registered");
        assert_eq!(convert.id(), "node.component.convert_to_group");
        assert_eq!(convert.label().text(Lang::En), "Convert to group");
        let create_object = registry.get("object.primitive.create").expect("object.primitive.create is registered");
        assert_eq!(create_object.id(), "object.primitive.create");
        assert_eq!(create_object.label().text(Lang::En), "Create primitive");
        let replace_primitive =
            registry.get("object.primitive.replace").expect("object.primitive.replace is registered");
        assert_eq!(replace_primitive.id(), "object.primitive.replace");
        assert_eq!(replace_primitive.label().text(Lang::En), "Replace primitive parameters");
        let create_path = registry.get("object.path.create").expect("object.path.create is registered");
        assert_eq!(create_path.id(), "object.path.create");
        assert_eq!(create_path.label().text(Lang::En), "Create path");
        let replace_path = registry.get("object.path.replace").expect("object.path.replace is registered");
        assert_eq!(replace_path.id(), "object.path.replace");
        assert_eq!(replace_path.label().text(Lang::En), "Replace path");
        let move_vertices = registry.get("mesh.vertices.move").expect("mesh.vertices.move is registered");
        assert_eq!(move_vertices.id(), "mesh.vertices.move");
        assert_eq!(move_vertices.label().text(Lang::En), "Move vertices");
        assert!(registry.get("missing.command").is_none());
        // The three contour booleans are one family: one command per membership rule, one label
        // each, so the toolbar, the palette and a CLI name the same operations (G3).
        for (id, label) in [
            ("contour.boolean.union", "Union"),
            ("contour.boolean.subtract", "Subtract"),
            ("contour.boolean.intersect", "Intersect"),
        ] {
            let spec = registry.get(id).expect("a contour boolean is registered");
            assert_eq!(spec.label().text(Lang::En), label);
        }
        // A body boolean appends a step and removes one; the tool is a node reference that the
        // command checks, so the arm and the ✓ ask the same question.
        let set = registry.get("object.boolean.set").expect("object.boolean.set is registered");
        assert_eq!(set.label().text(Lang::En), "Set boolean");
        let remove = registry.get("object.boolean.remove").expect("object.boolean.remove is registered");
        assert_eq!(remove.label().text(Lang::En), "Remove boolean");
        let mark = registry.get("object.tool.set").expect("object.tool.set is registered");
        assert_eq!(mark.label().text(Lang::En), "Set tool mark");
        // A pulled area is a body born from a drawing, so it creates one and names its own area.
        let area = registry.get("object.area.extrude").expect("object.area.extrude is registered");
        assert_eq!(area.label().text(Lang::En), "Extrude area");
        // A niche is filled by one command the three ribbon cells and any caller share (N37).
        let fill = registry.get("panel.fill").expect("panel.fill is registered");
        assert_eq!(fill.label().text(Lang::En), "Fill a niche");
        assert_eq!(fill.creation_word(), Some("part"));
        // A typed create names the maker's word instead of a quaternion (X117).
        let typed = registry.get("panel.create.standard").expect("panel.create.standard is registered");
        assert_eq!(typed.label().text(Lang::En), "Create standard panel");
        // A part's build is rewritten by one command, and no class travels with it (U123).
        let build = registry.get("panel.build.set").expect("panel.build.set is registered");
        assert_eq!(build.label().text(Lang::En), "Build the part another way");
        // An end trim is its own command: the number belongs to the end, not to a delta (U124).
        let trim = registry.get("panel.trim.set").expect("panel.trim.set is registered");
        assert_eq!(trim.label().text(Lang::En), "Set an end trim");
        // A camera's lens is its own command, because the number is the camera's and not the render's
        // (Y11, ADR 0249).
        let lens = registry.get("camera.lens.set").expect("camera.lens.set is registered");
        assert_eq!(lens.label().text(Lang::En), "Set camera lens");
        let look = registry.get("camera.look.set").expect("camera.look.set is registered");
        assert_eq!(look.label().text(Lang::En), "Set camera look");
        let clear = registry.get("camera.look.clear").expect("camera.look.clear is registered");
        assert_eq!(clear.label().text(Lang::En), "Clear camera look");
        // A camera's frame size is its own field and command too (U167).
        let frame = registry.get("camera.size.set").expect("camera.size.set is registered");
        assert_eq!(frame.label().text(Lang::En), "Set camera frame size");
        // A node's own picture placement is its own command: the numbers belong to the board, not
        // to the record the library holds (Y15).
        let decor = registry.get("node.decor.set").expect("node.decor.set is registered");
        assert_eq!(decor.label().text(Lang::En), "Place the material's picture");
        // A wall's saved cutaway flag is its own command, so the frame follows the active camera
        // without rewriting the document (U175).
        let cutaway = registry.get("node.cutaway.set").expect("node.cutaway.set is registered");
        assert_eq!(cutaway.label().text(Lang::En), "Cut away from the camera");
        // A room shell is one scene-family command: walls, floor, ceiling, frame and glass with
        // render materials and no catalogue board (U176).
        let room = registry.get("scene.room.create").expect("scene.room.create is registered");
        assert_eq!(room.label().text(Lang::En), "Create room shell");
        // Aiming is its own pair of commands and the room rig is one preset command (U177).
        let aim_camera = registry.get("camera.aim.set").expect("camera.aim.set is registered");
        assert_eq!(aim_camera.label().text(Lang::En), "Aim camera");
        let aim_light = registry.get("light.aim.set").expect("light.aim.set is registered");
        assert_eq!(aim_light.label().text(Lang::En), "Aim light");
        let rig = registry.get("light.rig.create").expect("light.rig.create is registered");
        assert_eq!(rig.label().text(Lang::En), "Stage a light rig");
        // The slot the frame reads is written by its own command, so the card, the palette and the
        // assistant all take one undo entry per assignment (U129, ADR 0245).
        let slot = registry.get("node.material.set").expect("node.material.set is registered");
        assert_eq!(slot.label().text(Lang::En), "Assign material");
        // A bend is a geometric operation applied to a panel body (U220, ADR 0387).
        let bend = registry.get("panel.bend.set").expect("panel.bend.set is registered");
        assert_eq!(bend.label().text(Lang::En), "Bend panel");
        let clear_bend = registry.get("panel.bend.clear").expect("panel.bend.clear is registered");
        assert_eq!(clear_bend.label().text(Lang::En), "Remove bend");
        // The bulk twin of the slot: one selector, one revision, one undo entry for a whole group
        // (U173).
        let slots = registry.get("node.material.set_many").expect("node.material.set_many is registered");
        assert_eq!(slots.label().text(Lang::En), "Assign material to selection");
        // An imported model becomes a mesh object of its own: the payload is the file's triangles,
        // which the shell bakes once and one command stores (H1).
        let mesh = registry.get("object.mesh.create").expect("object.mesh.create is registered");
        assert_eq!(mesh.label().text(Lang::En), "Create mesh object");
        // A record becomes a node of its own: the insert names the record and the place, and the
        // node stores the reference rather than a copy (O14, ADR 0149).
        let insert = registry.get("catalogue.insert").expect("catalogue.insert is registered");
        assert_eq!(insert.label().text(Lang::En), "Insert from the catalogue");
        // A file states a whole solid history — a profile, its holes and the steps already cut — and
        // one command stores it as one body, the way the mesh beside it is stored (I5).
        let solid = registry.get("object.constructive.create").expect("object.constructive.create is registered");
        assert_eq!(solid.label().text(Lang::En), "Create solid body");
        // A fastener joint is a record of the document and not a node, so authoring one is a command
        // of its own rather than a machining row on one panel (K13).
        let joint = registry.get("connection.create").expect("connection.create is registered");
        assert_eq!(joint.label().text(Lang::En), "Create joint");
        // Naming the board a fastener line stands against turns the line into the joint the document
        // records, and the line goes with it in the same act (U159).
        let join = registry.get("connection.join").expect("connection.join is registered");
        assert_eq!(join.label().text(Lang::En), "Join the fastener to a board");
        // A name derived from geometry, applied by pattern, impersonation of the import's
        // placeholders or an explicit list (U182).
        let name = registry.get("node.name.auto").expect("node.name.auto is registered");
        assert_eq!(name.label().text(Lang::En), "Name by geometry");
        // The scene's own environment and a lamp's photometric profile are document data (Y32).
        let environment = registry.get("scene.environment.set").expect("scene.environment.set is registered");
        assert_eq!(environment.label().text(Lang::En), "Set scene environment");
        let ies = registry.get("light.ies.set").expect("light.ies.set is registered");
        assert_eq!(ies.label().text(Lang::En), "Set light photometry");
        // A manual cutout by a closed contour is its own command, reused by the card's drawn tool
        // (H4, ADR 0365).
        let cut = registry.get("panel.cutout.cut").expect("panel.cutout.cut is registered");
        assert_eq!(cut.label().text(Lang::En), "Cut the panel by contour");
        // Relinking a promoted interior asset moves the scene's instances to the commodity (N45).
        let relink = registry.get("catalogue.relink").expect("catalogue.relink is registered");
        assert_eq!(relink.label().text(Lang::En), "Use the catalogue item");
        let fitting = registry.get("catalogue.fitting.create").expect("catalogue.fitting.create is registered");
        assert_eq!(fitting.label().text(Lang::En), "Create fitting");
        // V7 adds the parameterised cylinder alias beside the box alias.
        let cylinder = registry.get("object.cylinder.create").expect("object.cylinder.create is registered");
        assert_eq!(cylinder.label().text(Lang::En), "Cylinder");
        assert_eq!(registry.specs().len(), 158);
    }

    #[test]
    fn every_command_publishes_a_schema_of_its_parameters() {
        let registry = CommandRegistry::new();
        for spec in registry.specs() {
            let schema = spec.params_schema();
            assert_eq!(schema["type"], "object", "{} takes one parameter object", spec.id());
            assert_eq!(
                schema["additionalProperties"],
                false,
                "{} denies unknown fields, so the schema must say so",
                spec.id()
            );
            let properties = schema["properties"].as_object().expect("a parameter struct has named fields");
            assert!(!properties.is_empty(), "{} describes no field", spec.id());
            for name in schema["required"].as_array().into_iter().flatten() {
                let name = name.as_str().expect("a required entry is a field name");
                assert!(
                    properties.contains_key(name),
                    "{} requires `{name}`, which is not one of its properties",
                    spec.id()
                );
            }
        }
    }

    #[test]
    fn a_schema_marks_an_optional_field_optional() {
        // `panel.create` carries three fields a tool may leave out — the class, the outline and the
        // bevels — and five that a request must name. The schema is the derive's reading of the same
        // `serde` attributes the parser reads, so a field that becomes required changes this list:
        // a hand-written schema would silently keep describing the old shape.
        let registry = CommandRegistry::new();
        let schema = registry.get("panel.create").expect("panel.create is registered").params_schema();
        let mut required: Vec<&str> = schema["required"]
            .as_array()
            .expect("required is a list")
            .iter()
            .filter_map(|name| name.as_str())
            .collect();
        required.sort_unstable();
        assert_eq!(required, ["material", "name", "nominal_size", "parent", "placement"]);
        for optional in ["class", "outline", "bevels"] {
            assert!(schema["properties"][optional].is_object(), "{optional} is described");
            assert!(!required.contains(&optional), "{optional} is optional, so a caller may omit it");
        }
    }

    #[test]
    fn a_schema_refuses_the_type_a_placements_frame_needs() {
        // A nested model type is described through its own wire form, not as an opaque value: a
        // placement is a translation and a quaternion, and a caller that sends millimetres as a
        // float is told the field's type instead of guessing (`Placement`, ADR 0024).
        let registry = CommandRegistry::new();
        let schema = registry.get("node.placement.set").expect("node.placement.set is registered").params_schema();
        assert!(
            schema["properties"]["placement"].is_object(),
            "the placement is described as an object, got {}",
            schema["properties"]["placement"]
        );
        let defs = schema["$defs"].as_object().expect("a nested struct is defined once");
        assert!(defs.contains_key("Placement"), "the placement's own definition is in the report");
    }

    #[test]
    fn every_command_label_resolves_in_every_language() {
        let registry = CommandRegistry::new();
        for spec in registry.specs() {
            for lang in Lang::ALL {
                assert!(!spec.label().text(lang).trim().is_empty(), "{} has no label in {lang:?}", spec.id());
            }
        }
    }
}
