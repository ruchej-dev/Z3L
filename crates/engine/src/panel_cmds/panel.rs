//! The panel itself: creation, stored outline, name, nominal size and body material.
//!
//! A panel is born from a nominal size or from another object's contour ring, and it stores its
//! outline as a ring once baked. Parameters are JSON objects with `deny_unknown_fields`; each
//! command validates through `Project` before it mutates and leaves the document untouched on
//! error, because the session runs it on a copy and swaps that copy in only on success.
//!
//! It refuses an empty name, a nominal size outside the panel's limit, a material the catalogue
//! does not hold or whose thickness the panel's geometry rejects, a source object without a
//! contour, and a panel that is not in the project.
//!
//! Changes when: a panel's creation, stored outline, name, nominal size or body material changes.
//!
//! It does not do: the edge and corner trims (`banding.rs`), the machining records
//! (`machining.rs`), or any geometry derivation.

use catalog::{BandingView, BoardView, Catalogue};
use geom::Contact;
use geom::DVec3;
use model::{
    Appearance, BentForm, ClassCode, Contour, EdgeBanding, EdgeBevel, EdgeId, EdgeProfile, EdgeProfileKind, EdgeRef,
    FillMode, FillMount, FillRequest, FinishSection, Id, ItemId, Level, MaterialRef, Operation, Panel,
    PanelMaterialDefaults, PanelNominalSize, PanelOutline, PanelTrims, PanelType, Placement, ProfileTarget, Project,
    ProjectError, PropertyValue, RectEdge, SYSTEM_CLASS, Sight, ThicknessShift,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use units::{Degrees, Length};

use crate::class_rules::{Dimension, NodeRules, allow_creation};
use crate::commands::{CommandError, CommandOutcome, CommandSpec, Creation, Deps};
use crate::session::Session;
use text::Message;

/// How far a part's own inner face is stepped to name the cell it stands over, in millimetres.
///
/// A front laid over the frame covers a void it is not in, so the point that measures that void is
/// its inner face moved one micrometre into the opening: the niche reads a point on a face as
/// outside it, and a micrometre is the document's own smallest step (ADR 0240).
const INTO_THE_VOID_MM: f64 = 1.0e-3;

/// Stable id of the panel creation command.
pub const CREATE_ID: &str = "panel.create";

/// User-facing label of the panel creation command.
pub const CREATE_LABEL: Message = Message::CmdCreatePanel;

/// Parameters for `panel.create`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelCreate {
    /// Id of the container that receives the panel.
    pub parent: Id,
    /// User-visible panel name; it must contain a non-whitespace character.
    pub name: String,
    /// Panel nominal length and width, the two sides the stance measures.
    ///
    /// The third side is the board's thickness, which the material's record carries: a panel's
    /// `length` runs along the stance's length axis, its `width` along the stance's width axis, and
    /// the thickness runs along the stance's thickness axis — the direction face `A` points. The
    /// guide's `stances` table is that frame written out for `shelf`, `post` and `wall`.
    pub nominal_size: PanelNominalSize,
    /// Panel-body material from the session catalogue.
    pub material: ItemId,
    /// The standard type of the board; a shelf when absent, which is the flat stance (U139).
    #[serde(default)]
    pub kind: PanelType,
    /// Placement of the node relative to the parent container; the type's stance is composed after
    /// it when the panel's local frame becomes the product frame (U139).
    pub placement: Placement,
    /// The furniture class the new part plays, when the tool that created it has one.
    ///
    /// A fill tool knows the class whose `fill` trait chose the axis pair, so the post or shelf is
    /// born classified instead of unclassified. A panel created by the plain panel tool carries
    /// none, which is the long-standing default (ADR 0034).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<ClassCode>,
    /// The outline the panel is born with, when the tool measured one.
    ///
    /// A ring makes the new panel a contour panel from its first revision (ADR 0042): the ring is
    /// the panel's own outline anchored at its zero corner, and `nominal_size` must be the size of
    /// its bounds. A rectangle outline may carry corner treatments — the fill tool's classifier
    /// hands over the chamfers or radii the walls leave — and keeps its nominal size. The
    /// empty-space tool creates a shaped part this way, in the same one command and one undo entry,
    /// so a click is never a create followed by a corner-feature change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<PanelOutline>,
    /// The end bevels the shaped fill measured, one per outline edge (ADR 0107).
    ///
    /// They travel with the same command as the outline, so a board that meets a leaned wall flush
    /// is one create and one undo entry rather than a create followed by a bevel per edge. Each
    /// record names a rectangle edge or a ring segment of the outline above; the model validates
    /// both against the candidate panel before it enters the tree.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bevels: Vec<EdgeBevel>,
    /// The end trims the part is born with, in outline-edge order (U124, ADR 0240).
    ///
    /// A fill that lays a board over the frame's face hands in the trims its plan measured, so the
    /// lap the maker sees on the ghost is the lap the part carries. Absent, every end is untrimmed,
    /// which is the ordinary board and the file of a scene that never had a front in it.
    #[serde(default, skip_serializing_if = "PanelTrims::is_zero")]
    pub trims: PanelTrims,
    /// The bend operation the panel is born with, if the construction method bends the body.
    ///
    /// A bent panel is a straight developed board with this bend applied; the developed
    /// `nominal_size` is the form's own size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bend: Option<BentForm>,
    /// The scene's default edge band applied to all four ends of a rectangle panel (U225).
    ///
    /// Absent leaves the ends bare. A contour panel keeps its ring ends bare: the ring banding
    /// records belong to individual segments and are not a factory default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge_band: Option<ItemId>,
    /// The scene's default render material for the new panel (U225, ADR 0391).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish: Option<MaterialRef>,
}

/// The board a newly created panel takes: the configured factory board when the catalogue still
/// holds it, otherwise the first board in catalogue id order (U225, ADR 0391).
///
/// The fallback is deterministic so two panels created from the same catalogue and scene settings
/// never disagree, and a scene opened on another machine with a smaller catalogue still creates a
/// board instead of refusing the act.
pub fn default_panel_board(catalog: &Catalogue, defaults: &PanelMaterialDefaults) -> Option<BoardView> {
    defaults.board.and_then(|id| catalog.board(id)).or_else(|| catalog.boards().min_by_key(|board| board.id))
}

/// The edge band a newly created rectangle panel takes, when the configured factory record still
/// exists; a stale or unset id leaves the ends bare (U225, ADR 0391).
pub fn default_panel_edge(catalog: &Catalogue, defaults: &PanelMaterialDefaults) -> Option<BandingView> {
    defaults.edge.and_then(|id| catalog.banding(id))
}

/// The render finish a newly created panel takes, when the configured factory record still exists in
/// the render library; a stale or unset id leaves the panel on the placeholder tone (U225, ADR 0391).
pub fn default_panel_finish(library: &materials::Catalog, defaults: &PanelMaterialDefaults) -> Option<MaterialRef> {
    let finish = defaults.finish?;
    let id = materials::MaterialId::new(finish.get())?;
    library.get(id).map(|_| finish)
}

impl PanelCreate {
    /// Default nominal length of a newly created panel, in millimetres.
    pub const DEFAULT_LENGTH_MM: i64 = 600;
    /// Default nominal width of a newly created panel, in millimetres.
    pub const DEFAULT_WIDTH_MM: i64 = 400;

    /// The nominal size a new panel starts with: 600 × 400 mm.
    ///
    /// The default belongs to the command, not to a caller (C7): the ribbon and the palette both
    /// build their `panel.create` parameters from this one function.
    ///
    /// Returns [`CommandError::InvalidParams`] when a default side is not a usable length or the
    /// pair is outside the panel's limit, which cannot happen for these constants and is still
    /// reported rather than assumed.
    pub fn default_nominal_size() -> Result<PanelNominalSize, CommandError> {
        let length = Length::from_millimetres(Self::DEFAULT_LENGTH_MM)
            .ok_or_else(|| invalid_default("the default panel length is out of range"))?;
        let width = Length::from_millimetres(Self::DEFAULT_WIDTH_MM)
            .ok_or_else(|| invalid_default("the default panel width is out of range"))?;
        PanelNominalSize::new(length, width).map_err(|error| invalid_default(&error.to_string()))
    }

    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: CREATE_ID, message: error.to_string() })
    }

    fn validate_name(&self) -> Result<(), CommandError> {
        if self.name.trim().is_empty() {
            return Err(CommandError::InvalidParams {
                command: CREATE_ID,
                message: "panel name must not be empty".to_owned(),
            });
        }
        Ok(())
    }
}

/// A default that the command's own constants failed to satisfy.
fn invalid_default(message: &str) -> CommandError {
    CommandError::InvalidParams { command: CREATE_ID, message: message.to_owned() }
}

/// The `panel.create` command.
pub(crate) const CREATE: CommandSpec =
    CommandSpec::new::<PanelCreate>(CREATE_ID, CREATE_LABEL, create_enabled, create_run)
        .creating(Creation::new(Level::Part));

/// Stable id of the contour-panel creation command.
pub const CONTOUR_CREATE_ID: &str = "panel.contour.create";

/// User-facing label of the contour-panel creation command.
pub const CONTOUR_CREATE_LABEL: Message = Message::CmdCreateContourPanel;

/// Parameters for `panel.contour.create`.
///
/// `source` is a constructive object in the scene: the new panel takes that object's contour ring
/// as its outline. The command always creates a panel; an existing panel never changes variant.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelContourCreate {
    /// Id of the container that receives the panel.
    pub parent: Id,
    /// User-visible panel name; it must contain a non-whitespace character.
    pub name: String,
    /// Constructive object whose contour becomes the panel outline.
    pub source: Id,
    /// Panel-body material from the session catalogue.
    pub material: ItemId,
    /// Offset composed on top of the source's frame, in the parent frame.
    ///
    /// The identity means "exactly over the source": the panel's local zero, its contour's base
    /// corner, is placed on the source's world corner (ADR 0083).
    pub placement: Placement,
}

impl PanelContourCreate {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: CONTOUR_CREATE_ID, message: error.to_string() })
    }

    fn validate_name(&self) -> Result<(), CommandError> {
        if self.name.trim().is_empty() {
            return Err(CommandError::InvalidParams {
                command: CONTOUR_CREATE_ID,
                message: "panel name must not be empty".to_owned(),
            });
        }
        Ok(())
    }
}

/// The `panel.contour.create` command.
pub(crate) const CONTOUR_CREATE: CommandSpec = CommandSpec::new::<PanelContourCreate>(
    CONTOUR_CREATE_ID,
    CONTOUR_CREATE_LABEL,
    contour_create_enabled,
    contour_create_run,
)
.creating(Creation::new(Level::Part));

fn contour_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelContourCreate::parse(params) else {
        return false;
    };
    params.validate_name().is_ok()
        && session.project().is_container(params.parent)
        && allow_creation(session.project(), params.parent, session.active_product()).is_ok()
        && session.catalogue().board(params.material).is_some()
        && session.project().validate_panel_contour(params.parent, params.source).is_ok()
}

fn contour_create_run(project: &mut Project, deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelContourCreate::parse(params)?;
    params.validate_name()?;
    let material =
        deps.catalogue.board(params.material).ok_or(CommandError::UnknownMaterial { material: params.material })?;
    let contour = project.object_contour(params.source)?.clone();
    let placement = over_source_placement(project, &params)?;
    let id = project.add_panel_contour(
        params.parent,
        params.name,
        &contour,
        Some(params.material),
        material.thickness,
        placement,
    )?;
    Ok(CommandOutcome::created(id))
}

/// Stable id of the end-bevel command.
pub const BEVEL_SET_ID: &str = "panel.bevel.set";

/// User-facing label of the end-bevel command.
pub const BEVEL_SET_LABEL: Message = Message::CmdSetBevel;

/// Parameters for `panel.bevel.set`.
///
/// The source is an outline edge — a rectangle edge or a ring segment — and the angle tilts the
/// end face across the thickness about that edge's line. A positive angle removes material; the
/// outline on face `B` is untouched, so the nominal size stays the stock size. The command follows
/// the class's contour trait, because a beveled end is an outline edit, and the card's shape section
/// is gated by the same trait.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelBevelSet {
    /// Id of the panel whose end is beveled.
    pub panel: Id,
    /// The outline edge the end face tilts about.
    pub source: EdgeRef,
    /// The tilt across the thickness, in millidegrees.
    pub angle: Degrees,
}

impl PanelBevelSet {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: BEVEL_SET_ID, message: error.to_string() })
    }

    fn bevel(&self) -> Result<EdgeBevel, CommandError> {
        EdgeBevel::new(self.source, self.angle)
            .map_err(|error| CommandError::InvalidParams { command: BEVEL_SET_ID, message: error.to_string() })
    }
}

/// The `panel.bevel.set` command.
pub(crate) const BEVEL_SET: CommandSpec =
    CommandSpec::new::<PanelBevelSet>(BEVEL_SET_ID, BEVEL_SET_LABEL, bevel_set_enabled, bevel_set_run);

fn bevel_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelBevelSet::parse(params) else {
        return false;
    };
    let Ok(bevel) = params.bevel() else {
        return false;
    };
    class_allows_contour(session.project(), params.panel, BEVEL_SET_ID).is_ok()
        && session.project().validate_panel_bevel(params.panel, bevel).is_ok()
}

fn bevel_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelBevelSet::parse(params)?;
    let bevel = params.bevel()?;
    class_allows_contour(project, params.panel, BEVEL_SET_ID)?;
    project.set_panel_bevel(params.panel, bevel)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the end-bevel clear command.
pub const BEVEL_CLEAR_ID: &str = "panel.bevel.clear";

/// User-facing label of the end-bevel clear command.
pub const BEVEL_CLEAR_LABEL: Message = Message::CmdClearBevel;

/// Parameters for `panel.bevel.clear`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelBevelClear {
    /// Id of the panel whose end bevel is removed.
    pub panel: Id,
    /// The outline edge to clear.
    pub source: EdgeRef,
}

impl PanelBevelClear {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: BEVEL_CLEAR_ID, message: error.to_string() })
    }
}

/// The `panel.bevel.clear` command.
pub(crate) const BEVEL_CLEAR: CommandSpec =
    CommandSpec::new::<PanelBevelClear>(BEVEL_CLEAR_ID, BEVEL_CLEAR_LABEL, bevel_clear_enabled, bevel_clear_run);

fn bevel_clear_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelBevelClear::parse(params) else {
        return false;
    };
    session.project().panel(params.panel).is_some_and(|panel| panel.bevel_at(params.source).is_some())
}

fn bevel_clear_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelBevelClear::parse(params)?;
    project.clear_panel_bevel(params.panel, params.source)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the bend-operation command.
pub const BEND_SET_ID: &str = "panel.bend.set";

/// User-facing label of the bend-operation command.
pub const BEND_SET_LABEL: Message = Message::CmdSetPanelBend;

/// Parameters for `panel.bend.set`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelBendSet {
    /// Id of the panel the bend is applied to.
    pub panel: Id,
    /// The validated bend form.
    pub form: BentForm,
}

impl PanelBendSet {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: BEND_SET_ID, message: error.to_string() })
    }
}

/// The `panel.bend.set` command.
pub(crate) const BEND_SET: CommandSpec =
    CommandSpec::new::<PanelBendSet>(BEND_SET_ID, BEND_SET_LABEL, bend_set_enabled, bend_set_run);

fn bend_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelBendSet::parse(params) else {
        return false;
    };
    session.project().validate_panel_bend(params.panel, params.form).is_ok()
}

fn bend_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelBendSet::parse(params)?;
    project.set_panel_bend(params.panel, params.form)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the bend-removal command.
pub const BEND_CLEAR_ID: &str = "panel.bend.clear";

/// User-facing label of the bend-removal command.
pub const BEND_CLEAR_LABEL: Message = Message::CmdClearPanelBend;

/// Parameters for `panel.bend.clear`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelBendClear {
    /// Id of the panel whose bend is removed.
    pub panel: Id,
}

impl PanelBendClear {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: BEND_CLEAR_ID, message: error.to_string() })
    }
}

/// The `panel.bend.clear` command.
pub(crate) const BEND_CLEAR: CommandSpec =
    CommandSpec::new::<PanelBendClear>(BEND_CLEAR_ID, BEND_CLEAR_LABEL, bend_clear_enabled, bend_clear_run);

fn bend_clear_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelBendClear::parse(params) else {
        return false;
    };
    session.project().panel(params.panel).is_some_and(|panel| panel.bend().is_some())
}

fn bend_clear_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelBendClear::parse(params)?;
    project.clear_panel_bend(params.panel)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the end-profile command.
pub const EDGE_PROFILE_SET_ID: &str = "panel.edge_profile.set";

/// User-facing label of the end-profile command.
pub const EDGE_PROFILE_SET_LABEL: Message = Message::CmdSetEdgeProfile;

/// Parameters for `panel.edge_profile.set`.
///
/// The target is an outline edge, the whole main contour or a cutout contour; the profile is the
/// section cut across the panel thickness, with K3's full roundover section fields: the top and
/// bottom radii, thickness shift, signed offset and length, and optional finish section.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelEdgeProfileSet {
    /// Id of the panel whose end is profiled.
    pub panel: Id,
    /// The outline edge, whole contour or cutout the profile belongs to.
    pub target: ProfileTarget,
    /// The profile kind and its radii.
    pub profile: EdgeProfileKind,
    /// The thickness shift coefficient, zero at face `A`.
    #[serde(default)]
    pub shift: ThicknessShift,
    /// The signed start offset along the edge.
    #[serde(default)]
    pub offset: Length,
    /// The signed treatment length; zero reaches the edge end.
    #[serde(default)]
    pub length: Length,
    /// The finish section the treatment is included in.
    #[serde(default)]
    pub finish: Option<FinishSection>,
}

impl PanelEdgeProfileSet {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: EDGE_PROFILE_SET_ID, message: error.to_string() })
    }

    fn profile(&self) -> Result<EdgeProfile, CommandError> {
        let mut profile = EdgeProfile::new(self.target, self.profile).map_err(|error| CommandError::InvalidParams {
            command: EDGE_PROFILE_SET_ID,
            message: error.to_string(),
        })?;
        profile = profile.with_shift(self.shift);
        profile = profile.with_span(self.offset, self.length).map_err(|error| CommandError::InvalidParams {
            command: EDGE_PROFILE_SET_ID,
            message: error.to_string(),
        })?;
        if let Some(finish) = self.finish {
            profile = profile.with_finish(finish);
        }
        Ok(profile)
    }
}

/// The `panel.edge_profile.set` command.
pub(crate) const EDGE_PROFILE_SET: CommandSpec = CommandSpec::new::<PanelEdgeProfileSet>(
    EDGE_PROFILE_SET_ID,
    EDGE_PROFILE_SET_LABEL,
    profile_set_enabled,
    profile_set_run,
);

fn profile_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelEdgeProfileSet::parse(params) else {
        return false;
    };
    let Ok(profile) = params.profile() else {
        return false;
    };
    class_allows_contour(session.project(), params.panel, EDGE_PROFILE_SET_ID).is_ok()
        && session.project().validate_panel_profile(params.panel, profile).is_ok()
}

fn profile_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelEdgeProfileSet::parse(params)?;
    let profile = params.profile()?;
    class_allows_contour(project, params.panel, EDGE_PROFILE_SET_ID)?;
    project.set_panel_profile(params.panel, profile)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the end-profile clear command.
pub const EDGE_PROFILE_CLEAR_ID: &str = "panel.edge_profile.clear";

/// User-facing label of the end-profile clear command.
pub const EDGE_PROFILE_CLEAR_LABEL: Message = Message::CmdClearEdgeProfile;

/// Parameters for `panel.edge_profile.clear`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelEdgeProfileClear {
    /// Id of the panel whose end profile is removed.
    pub panel: Id,
    /// The target to clear.
    pub target: ProfileTarget,
}

impl PanelEdgeProfileClear {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: EDGE_PROFILE_CLEAR_ID, message: error.to_string() })
    }
}

/// The `panel.edge_profile.clear` command.
pub(crate) const EDGE_PROFILE_CLEAR: CommandSpec = CommandSpec::new::<PanelEdgeProfileClear>(
    EDGE_PROFILE_CLEAR_ID,
    EDGE_PROFILE_CLEAR_LABEL,
    profile_clear_enabled,
    profile_clear_run,
);

fn profile_clear_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelEdgeProfileClear::parse(params) else {
        return false;
    };
    session.project().panel(params.panel).is_some_and(|panel| panel.profile_on(params.target).is_some())
}

fn profile_clear_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelEdgeProfileClear::parse(params)?;
    project.clear_panel_profile(params.panel, params.target)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the end-trim command.
pub const TRIM_SET_ID: &str = "panel.trim.set";

/// User-facing label of the end-trim command.
pub const TRIM_SET_LABEL: Message = Message::CmdSetPanelTrim;

/// Parameters for `panel.trim.set`.
///
/// The end is one nominal outline edge and the number is that end's own trim: positive cuts it in,
/// negative lets the board out past its size, which is where a front's lap over the frame comes from.
/// The number belongs to the end and never accumulates, so asking for the same one twice moves
/// nothing and the first one puts the end back (ADR 0240).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelTrimSet {
    /// Id of the rectangle panel whose end moves.
    pub panel: Id,
    /// The outline edge the number names, 1 to 4.
    pub edge: EdgeId,
    /// The end's trim, positive cutting in and negative letting out.
    pub trim: Length,
}

impl PanelTrimSet {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: TRIM_SET_ID, message: error.to_string() })
    }
}

/// The `panel.trim.set` command.
pub(crate) const TRIM_SET: CommandSpec =
    CommandSpec::new::<PanelTrimSet>(TRIM_SET_ID, TRIM_SET_LABEL, trim_set_enabled, trim_set_run);

fn trim_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelTrimSet::parse(params) else {
        return false;
    };
    session.project().validate_panel_trim(params.panel, params.edge, params.trim).is_ok()
}

fn trim_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelTrimSet::parse(params)?;
    project.set_panel_trim(params.panel, params.edge, params.trim)?;
    Ok(CommandOutcome::changed())
}

/// The parent-frame placement that puts the new panel exactly over its source.
///
/// A node stores a placement relative to its parent and a panel's local zero is its contour's base
/// corner, so `offset ∘ inverse(parent_world) ∘ source_world` is the pre-rebase frame: the model
/// then appends the base corner in the source frame, and no world point moves (ADR 0083).
fn over_source_placement(project: &Project, params: &PanelContourCreate) -> Result<Placement, CommandError> {
    let invalid = |error: model::PlacementError| CommandError::InvalidParams {
        command: CONTOUR_CREATE_ID,
        message: error.to_string(),
    };
    let parent_world =
        project.world_placement(params.parent).ok_or(ProjectError::ContainerNotFound { id: params.parent })?;
    let source_world =
        project.world_placement(params.source).ok_or(ProjectError::NodeNotFound { id: params.source })?;
    let parent_inverse = parent_world.inverse().map_err(invalid)?;
    let over_source = Placement::compose(parent_inverse, source_world).map_err(invalid)?;
    Placement::compose(params.placement, over_source).map_err(invalid)
}

/// Stable id of the contour-outline replacement command.
pub const OUTLINE_SET_ID: &str = "panel.outline.set";

/// User-facing label of the contour-outline replacement command.
pub const OUTLINE_SET_LABEL: Message = Message::CmdSetPanelOutline;

/// Parameters for `panel.outline.set`.
///
/// The ring is in the panel-local plane and may sit anywhere; the command anchors it at the
/// panel-local zero and moves the panel frame with it, so the world-space shape stays fixed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelOutlineSet {
    /// Id of the contour panel whose outline changes.
    pub panel: Id,
    /// The new closed ring.
    pub contour: Contour,
}

impl PanelOutlineSet {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: OUTLINE_SET_ID, message: error.to_string() })
    }
}

/// The `panel.outline.set` command.
pub(crate) const OUTLINE_SET: CommandSpec =
    CommandSpec::new::<PanelOutlineSet>(OUTLINE_SET_ID, OUTLINE_SET_LABEL, outline_set_enabled, outline_set_run);

fn outline_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelOutlineSet::parse(params) else {
        return false;
    };
    class_allows_contour(session.project(), params.panel, OUTLINE_SET_ID).is_ok()
        && session.project().validate_panel_outline(params.panel, &params.contour).is_ok()
}

fn outline_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelOutlineSet::parse(params)?;
    class_allows_contour(project, params.panel, OUTLINE_SET_ID)?;
    project.set_panel_outline(params.panel, params.contour)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the outline-bake command.
pub const OUTLINE_CONTOUR_ID: &str = "panel.outline.to_contour";

/// User-facing label of the outline-bake command.
pub const OUTLINE_CONTOUR_LABEL: Message = Message::CmdBakePanelOutline;

/// Parameters for `panel.outline.to_contour`.
///
/// The command bakes a rectangle outline into the ring it draws, in one revision and one undo
/// entry, so *Edit contour* can reach a panel that is not a ring yet. Corner and bow parameters are
/// replaced by their curve segments; undo restores them (ADR 0061).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelOutlineToContour {
    /// Id of the rectangle panel whose outline is baked.
    pub panel: Id,
}

impl PanelOutlineToContour {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: OUTLINE_CONTOUR_ID, message: error.to_string() })
    }
}

/// The `panel.outline.to_contour` command.
pub(crate) const OUTLINE_CONTOUR: CommandSpec = CommandSpec::new::<PanelOutlineToContour>(
    OUTLINE_CONTOUR_ID,
    OUTLINE_CONTOUR_LABEL,
    outline_contour_enabled,
    outline_contour_run,
);

fn outline_contour_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelOutlineToContour::parse(params) else {
        return false;
    };
    class_allows_contour(session.project(), params.panel, OUTLINE_CONTOUR_ID).is_ok()
        && session.project().validate_panel_contour_conversion(params.panel).is_ok()
}

fn outline_contour_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = PanelOutlineToContour::parse(params)?;
    class_allows_contour(project, params.panel, OUTLINE_CONTOUR_ID)?;
    project.convert_panel_to_contour(params.panel)?;
    Ok(CommandOutcome::changed())
}

fn create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelCreate::parse(params) else {
        return false;
    };
    params.validate_name().is_ok()
        && session.project().is_container(params.parent)
        && allow_creation(session.project(), params.parent, session.active_product()).is_ok()
        && session.catalogue().board(params.material).is_some()
        && params.bend.is_none_or(|form| form.nominal_size().is_ok_and(|size| size == params.nominal_size))
}

/// Stable id of the typed panel creation command.
pub const CREATE_STANDARD_ID: &str = "panel.create.standard";

/// User-facing label of the typed panel creation command.
pub const CREATE_STANDARD_LABEL: Message = Message::CmdCreateStandardPanel;

/// The typed panel creation command's parameters: a maker's word instead of a quaternion.
///
/// A panel's local frame is the same for every type — `X` is the length, `Y` the width and `Z` the
/// thickness, which the material carries — so the caller names the type and the base corner and the
/// command answers the rotation (X117). A type is a class and a stance, not a second kind of part:
/// anything else is drawn by the contour and points commands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelCreateStandard {
    /// Id of the container that receives the panel.
    pub parent: Id,
    /// User-visible panel name; it must contain a non-whitespace character.
    pub name: String,
    /// Panel-body material from the session catalogue; its record carries the thickness.
    pub material: ItemId,
    /// The type: `shelf`, `post` or `wall`, which fixes the part's frame and its class.
    #[serde(rename = "type")]
    pub kind: PanelType,
    /// Where the panel's own zero corner stands: the base corner nearest the product's origin, in
    /// the parent's frame, millimetres.
    pub at: [f64; 3],
    /// Length: the panel's own `X`, in the type's frame.
    pub length: Length,
    /// Width: the panel's own `Y`, in the type's frame.
    pub width: Length,
}

impl PanelCreateStandard {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: CREATE_STANDARD_ID, message: error.to_string() })
    }

    /// The request `panel.create` would take for this panel, so the two store a board one way.
    fn into_create(self) -> Result<PanelCreate, CommandError> {
        let class = self.kind.class().ok_or_else(|| CommandError::InvalidParams {
            command: CREATE_STANDARD_ID,
            message: format!("the class registry does not carry the code of a {}", self.kind.word()),
        })?;
        let nominal_size = PanelNominalSize::new(self.length, self.width)
            .map_err(|error| CommandError::InvalidParams { command: CREATE_STANDARD_ID, message: error.to_string() })?;
        let placement = Placement::new(DVec3::from_array(self.at), geom::DQuat::IDENTITY)
            .map_err(|error| CommandError::InvalidParams { command: CREATE_STANDARD_ID, message: error.to_string() })?;
        Ok(PanelCreate {
            parent: self.parent,
            name: self.name,
            nominal_size,
            material: self.material,
            kind: self.kind,
            placement,
            class: Some(class),
            outline: None,
            bevels: Vec::new(),
            trims: PanelTrims::ZERO,
            bend: None,
            edge_band: None,
            finish: None,
        })
    }
}

/// The `panel.create.standard` command.
pub(crate) const CREATE_STANDARD: CommandSpec = CommandSpec::new::<PanelCreateStandard>(
    CREATE_STANDARD_ID,
    CREATE_STANDARD_LABEL,
    create_standard_enabled,
    create_standard_run,
)
.creating(Creation::new(Level::Part));

/// Whether the typed create may run: the same conditions as `panel.create`.
fn create_standard_enabled(session: &Session, params: &Value) -> bool {
    PanelCreateStandard::parse(params).is_ok_and(|params| {
        !params.name.trim().is_empty()
            && session.project().is_container(params.parent)
            && allow_creation(session.project(), params.parent, session.active_product()).is_ok()
            && session.catalogue().board(params.material).is_some()
    })
}

/// Creates one typed panel.
fn create_standard_run(project: &mut Project, deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let create = PanelCreateStandard::parse(params)?.into_create()?;
    let id = create_panel(project, deps.catalogue, create)?;
    Ok(CommandOutcome::created(id))
}

fn create_run(project: &mut Project, deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelCreate::parse(params)?;
    let id = create_panel(project, deps.catalogue, params)?;
    Ok(CommandOutcome::created(id))
}

/// Writes one panel from a typed request, and answers the id of the node it made.
///
/// This is the one creation path: `panel.create` parses its parameters into [`PanelCreate`] and a
/// command that plans a part — a fill of a measured niche — builds the same value and writes it
/// here, so the two cannot store a board differently.
pub(super) fn create_panel(
    project: &mut Project,
    catalog: &Catalogue,
    params: PanelCreate,
) -> Result<Id, CommandError> {
    params.validate_name()?;
    if let Some(form) = params.bend {
        let size = form
            .nominal_size()
            .map_err(|error| CommandError::InvalidParams { command: CREATE_ID, message: error.to_string() })?;
        if size != params.nominal_size {
            return Err(CommandError::InvalidParams {
                command: CREATE_ID,
                message: "the bend form and the nominal size do not describe the same panel".to_owned(),
            });
        }
    }
    let material = catalog.board(params.material).ok_or(CommandError::UnknownMaterial { material: params.material })?;
    let edge_band = match params.edge_band {
        Some(id) => {
            let banding = catalog.banding(id).ok_or(CommandError::UnknownMaterial { material: id })?;
            Some((id, banding))
        }
        None => None,
    };
    let thickness = material.thickness;
    let before = project.revision();
    let id = match params.outline.as_ref() {
        Some(PanelOutline::Contour { contour }) => {
            let anchored = Panel::anchored_contour(contour).map_err(ProjectError::from)?;
            let measured = Panel::contour_size(&anchored).map_err(ProjectError::from)?;
            if measured != params.nominal_size {
                return Err(CommandError::InvalidParams {
                    command: CREATE_ID,
                    message: "the outline and the nominal size do not describe the same panel".to_owned(),
                });
            }
            project.add_panel_contour_with_bevels_of_kind(
                params.parent,
                params.name,
                &anchored,
                &params.bevels,
                Some(params.material),
                thickness,
                params.placement,
                params.kind,
            )?
        }
        Some(outline) => project.add_panel_with_outline_of_kind(
            params.parent,
            params.name,
            params.nominal_size,
            outline.clone(),
            &params.bevels,
            Some(params.material),
            thickness,
            params.placement,
            params.kind,
        )?,
        None => {
            if params.bevels.is_empty() {
                project.add_panel_of_kind(
                    params.parent,
                    params.name,
                    params.nominal_size,
                    Some(params.material),
                    thickness,
                    params.placement,
                    params.kind,
                )?
            } else {
                // A bevel list with no outline still names rectangle edges, so the plain rectangle is
                // created through the same path rather than dropping the records.
                project.add_panel_with_outline_of_kind(
                    params.parent,
                    params.name,
                    params.nominal_size,
                    PanelOutline::default(),
                    &params.bevels,
                    Some(params.material),
                    thickness,
                    params.placement,
                    params.kind,
                )?
            }
        }
    };
    if let Some(class) = params.class {
        project.set_property(id, SYSTEM_CLASS, PropertyValue::class(class))?;
        // The role is part of the act of making the part, not a second change to it: the class is
        // written by the same command, so the document moves one revision and one undo entry covers
        // the board and its role — a create that took a class was two revisions before this
        // (ADR 0238, ADR 0234's rule applied to a creation rather than a batch).
        project.settle_revision(before);
    }
    if let Some(form) = params.bend {
        // The bend is the operation applied to the straight developed body, in the same revision
        // and the same undo entry as the panel's creation. It runs after the class so a bent panel
        // always carries its bent furnType `10.16`, never an explicit class passed beside the form.
        project.set_panel_bend(id, form)?;
        project.settle_revision(before);
    }
    if let Some(trims) = (!params.trims.is_zero()).then_some(params.trims) {
        // The trims belong to the act of making the part: the plan's board already has the size and
        // the placement its ends describe, so the record rides in the same revision and the same
        // undo entry (ADR 0240).
        project.set_panel_trims(id, trims)?;
        project.settle_revision(before);
    }
    if let Some((material, banding)) = edge_band
        && project.panel(id).is_some_and(|panel| !panel.is_contour())
    {
        for edge in RectEdge::ALL {
            let band = EdgeBanding::new(edge.id(), material, false, banding.thickness, banding.width)
                .map_err(|error| CommandError::Model(ProjectError::PanelDimension(error)))?;
            project.set_edge_banding(id, band)?;
        }
        project.settle_revision(before);
    }
    if let Some(finish) = params.finish {
        project.set_node_material(id, Some(Appearance::base_only(finish)))?;
        project.settle_revision(before);
    }
    Ok(id)
}

/// Stable id of the build-change command.
pub const BUILD_SET_ID: &str = "panel.build.set";

/// User-facing label of the build-change command.
///
/// The row a board's own menu carries is named after the build it makes, not after the act, so the
/// label names the two builds rather than a verb: «По форме ниши» / «Прямоугольник» (U123).
pub const BUILD_SET_LABEL: Message = Message::CmdSetPanelBuild;

/// Parameters for `panel.build.set`.
///
/// A class is not among them: a created part keeps the role it was born with (the owner, 2026-11-24),
/// so the build is the only thing a part's own menu rewrites.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelBuildSet {
    /// Id of the panel whose build changes.
    pub panel: Id,
    /// How the part reads the section the walls leave; the largest rectangle when absent.
    #[serde(default)]
    pub mode: FillMode,
}

impl PanelBuildSet {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: BUILD_SET_ID, message: error.to_string() })
    }
}

/// The `panel.build.set` command.
pub(crate) const BUILD_SET: CommandSpec =
    CommandSpec::new::<PanelBuildSet>(BUILD_SET_ID, BUILD_SET_LABEL, build_set_enabled, build_set_run);

fn build_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelBuildSet::parse(params) else {
        return false;
    };
    build_plan(session.project(), params, session.contact()).is_ok()
}

fn build_set_run(project: &mut Project, deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelBuildSet::parse(params)?;
    let before = project.revision();
    let plan = build_plan(project, params, deps.contact)?;
    // The part keeps its id, its name, its material and its class: the plan moves it into the section
    // it fills and cuts it the way the other build reads that section (U123).
    project.set_panel_kind(params.panel, plan.kind)?;
    project.set_node_placement(params.panel, plan.placement)?;
    project.set_panel_shape(params.panel, plan.nominal_size, plan.outline, &plan.bevels, plan.trims)?;
    project.settle_revision(before);
    Ok(CommandOutcome::changed())
}

/// The shape a part takes when it reads its void the other way.
///
/// The void is measured on a copy of the document with the part taken out of it: a board fills the
/// space it stands in, so measuring through it would stop at the board itself. The copy is thrown
/// away — a command runs on the document the caller owns, and this one reads before it writes.
/// The part a build change writes: the type, the stored placement and the shape in one value.
struct PanelBuild {
    kind: PanelType,
    placement: Placement,
    nominal_size: PanelNominalSize,
    outline: PanelOutline,
    bevels: Vec<EdgeBevel>,
    trims: PanelTrims,
}

fn build_plan(project: &Project, params: PanelBuildSet, contact: &dyn Contact) -> Result<PanelBuild, CommandError> {
    let refused = |message: &str| CommandError::InvalidParams { command: BUILD_SET_ID, message: message.to_owned() };
    let panel = project.panel(params.panel).ok_or_else(|| refused("the node is not a panel"))?;
    let class = project
        .class(params.panel)
        .ok_or_else(|| refused("the part carries no class, so no pair of the void's sides names its section"))?;
    let fill =
        class.traits().and_then(|traits| traits.fill()).ok_or_else(|| refused("this class does not fill a void"))?;
    let parent = project.parent_of(params.panel).ok_or_else(|| refused("the part has no parent"))?;
    let size = panel.nominal_size();
    let thickness = panel.last_known_thickness();
    let trims = panel.trims();
    let frame = project.world_placement(params.panel).ok_or_else(|| refused("the part has no frame"))?;
    let centre = frame.transform_point(DVec3::new(
        size.length().millimetres_f64() * 0.5,
        size.width().millimetres_f64() * 0.5,
        thickness.millimetres_f64() * 0.5,
    ));
    let mut probe = project.clone();
    probe.remove_node(params.panel)?;
    // Which board this is, read from where it stands rather than from a stored form: a part inside
    // the void measures at its own centre, and a front laid over the frame's face stands outside it,
    // so its cell is measured from its inner face stepped one micrometre into the opening. The ends a
    // front already carries are the laps it asks for, so a frame that lost a neighbour does not
    // silently widen a front the person sized (ADR 0240).
    let (point, mount) = match probe.niche(centre, Sight::none(), Some(contact)) {
        Ok(_) => (centre, FillMount::Inset),
        Err(_) if !trims.is_zero() => {
            let inner = frame.transform_point(DVec3::new(
                size.length().millimetres_f64() * 0.5,
                size.width().millimetres_f64() * 0.5,
                thickness.millimetres_f64(),
            ));
            let into = frame.transform_vector(DVec3::Z);
            let mut laps = [Length::ZERO; 4];
            for (index, trim) in trims.as_array().into_iter().enumerate() {
                if let Some(slot) = laps.get_mut(index) {
                    *slot = Length::from_micrometres(
                        trim.micrometres()
                            .checked_neg()
                            .ok_or_else(|| refused("an end trim is not a usable number"))?,
                    );
                }
            }
            (inner + into * INTO_THE_VOID_MM, FillMount::Overlay { laps })
        }
        Err(refusal) => {
            return Err(CommandError::NoNiche { message: crate::read::no_niche_sentence(centre.to_array(), refusal) });
        }
    };
    let niche = probe.niche(point, Sight::none(), Some(contact)).map_err(|refusal| CommandError::NoNiche {
        message: crate::read::no_niche_sentence(point.to_array(), refusal),
    })?;
    let request = FillRequest::new(point, fill, params.mode, thickness, None).with_mount(mount);
    let plan = probe
        .fill_plan_in(&niche, parent, request, Sight::none())
        .map_err(|refusal| CommandError::FillRefused { command: BUILD_SET_ID, refusal })?;
    // A board that fills the opening keeps the ends it was trimmed with; a front takes the laps the
    // plan measured again.
    let trims = if mount.is_overlay() { plan.trims } else { trims };
    Ok(PanelBuild {
        kind: plan.kind,
        placement: plan.placement,
        nominal_size: plan.nominal_size,
        outline: plan.outline,
        bevels: plan.bevels,
        trims,
    })
}

/// Stable id of the panel rename command.
pub const RENAME_ID: &str = "panel.rename";

/// User-facing label of the panel rename command.
pub const RENAME_LABEL: Message = Message::CmdRenamePanel;

/// Parameters for `panel.rename`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelRename {
    /// Id of the panel to rename.
    pub panel: Id,
    /// New user-visible panel name; it must contain a non-whitespace character.
    pub name: String,
}

impl PanelRename {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: RENAME_ID, message: error.to_string() })
    }

    fn validate_name(&self) -> Result<(), CommandError> {
        if self.name.trim().is_empty() {
            return Err(CommandError::InvalidParams {
                command: RENAME_ID,
                message: "panel name must not be empty".to_owned(),
            });
        }
        Ok(())
    }
}

/// The `panel.rename` command.
pub(crate) const RENAME: CommandSpec =
    CommandSpec::new::<PanelRename>(RENAME_ID, RENAME_LABEL, rename_enabled, rename_run);

fn rename_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelRename::parse(params) else {
        return false;
    };
    params.validate_name().is_ok() && session.project().panel(params.panel).is_some()
}

fn rename_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelRename::parse(params)?;
    params.validate_name()?;
    project.rename_panel(params.panel, params.name)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the panel resize command.
pub const RESIZE_ID: &str = "panel.resize";

/// User-facing label of the panel resize command.
pub const RESIZE_LABEL: Message = Message::CmdResizePanel;

/// Parameters for `panel.resize`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelResize {
    /// Id of the panel to resize.
    pub panel: Id,
    /// New nominal panel length and width.
    pub nominal_size: PanelNominalSize,
}

impl PanelResize {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: RESIZE_ID, message: error.to_string() })
    }
}

/// The `panel.resize` command.
pub(crate) const RESIZE: CommandSpec =
    CommandSpec::new::<PanelResize>(RESIZE_ID, RESIZE_LABEL, resize_enabled, resize_run);

fn resize_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelResize::parse(params) else {
        return false;
    };
    class_allows_resize(session.project(), params.panel, params.nominal_size).is_ok()
        && session.project().validate_panel_resize(params.panel, params.nominal_size).is_ok()
}

fn resize_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelResize::parse(params)?;
    class_allows_resize(project, params.panel, params.nominal_size)?;
    project.set_panel_nominal_size(params.panel, params.nominal_size)?;
    Ok(CommandOutcome::changed())
}

/// The class gate of a nominal-size change: only the dimensions the class leaves free may move.
///
/// A no-op resize is always allowed, so a field that reports the current size does not fail. An
/// unclassified panel is free, and the model still checks the geometry and the machining.
fn class_allows_resize(project: &Project, panel: Id, nominal_size: PanelNominalSize) -> Result<(), CommandError> {
    let Some(current) = project.panel(panel) else {
        return Ok(());
    };
    let rules = NodeRules::of(project, panel);
    let changes = [
        (Dimension::Length, nominal_size.length() != current.nominal_size().length()),
        (Dimension::Width, nominal_size.width() != current.nominal_size().width()),
    ];
    for (dimension, changed) in changes {
        if changed {
            rules.allow_resize(dimension).map_err(|refusal| CommandError::class(RESIZE_ID, refusal))?;
        }
    }
    Ok(())
}

/// The class gate of a panel outline edit: a class that admits no contour admits no reshaping.
fn class_allows_contour(project: &Project, panel: Id, command: &'static str) -> Result<(), CommandError> {
    NodeRules::of(project, panel)
        .allow_operation(Operation::Contour)
        .map_err(|refusal| CommandError::class(command, refusal))
}

/// Stable id of the panel material command.
pub const MATERIAL_SET_ID: &str = "panel.material.set";

/// User-facing label of the panel material command.
pub const MATERIAL_SET_LABEL: Message = Message::CmdSetPanelMaterial;

/// Parameters for `panel.material.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelMaterialSet {
    /// Id of the panel whose material changes.
    pub panel: Id,
    /// Panel-body material from the session catalogue.
    pub material: ItemId,
}

impl PanelMaterialSet {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: MATERIAL_SET_ID, message: error.to_string() })
    }
}

/// The `panel.material.set` command.
pub(crate) const MATERIAL_SET: CommandSpec =
    CommandSpec::new::<PanelMaterialSet>(MATERIAL_SET_ID, MATERIAL_SET_LABEL, material_set_enabled, material_set_run);

fn material_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelMaterialSet::parse(params) else {
        return false;
    };
    let Some(material) = session.catalogue().board(params.material) else {
        return false;
    };
    session.project().panel(params.panel).is_some_and(|panel| panel.geometry(material.thickness).is_ok())
}

fn material_set_run(project: &mut Project, deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelMaterialSet::parse(params)?;
    let material =
        deps.catalogue.board(params.material).ok_or(CommandError::UnknownMaterial { material: params.material })?;
    project.set_panel_material(params.panel, params.material, material.thickness)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the panel thickness command.
pub const THICKNESS_SET_ID: &str = "panel.thickness.set";

/// User-facing label of the panel thickness command.
pub const THICKNESS_SET_LABEL: Message = Message::CmdSetPanelThickness;

/// Parameters for `panel.thickness.set`.
///
/// The number is the board's third side and the name is what the maker calls the board; both are
/// written in one revision, and the catalogue material is cleared in the same write, because a panel
/// carries either a record's thickness or its own and never both (D8).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelThicknessSet {
    /// Id of the panel whose thickness changes.
    pub panel: Id,
    /// The board's thickness; it must be inside the panel's two ends.
    pub thickness: Length,
    /// The name the maker gives the board, or empty to leave it unnamed.
    ///
    /// It is stored trimmed as the `material.name` property; empty (or blank) stores none.
    #[serde(default)]
    pub name: String,
}

impl PanelThicknessSet {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: THICKNESS_SET_ID, message: error.to_string() })
    }
}

/// The `panel.thickness.set` command.
pub(crate) const THICKNESS_SET: CommandSpec = CommandSpec::new::<PanelThicknessSet>(
    THICKNESS_SET_ID,
    THICKNESS_SET_LABEL,
    thickness_set_enabled,
    thickness_set_run,
);

fn thickness_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelThicknessSet::parse(params) else {
        return false;
    };
    session.project().validate_panel_thickness(params.panel, params.thickness).is_ok()
}

fn thickness_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelThicknessSet::parse(params)?;
    project.set_panel_thickness(params.panel, params.thickness, Some(&params.name))?;
    Ok(CommandOutcome::changed())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use model::{RectEdge, Revision};
    use serde_json::Value;
    use testkit::{sample_catalog, sample_project};

    use crate::commands::{CommandError, CommandRegistry};
    use crate::session::Session;

    use super::*;

    fn session() -> Session {
        Session::with_directory(sample_project(), sample_catalog())
    }

    fn params<T: serde::Serialize>(value: &T) -> Value {
        serde_json::to_value(value).expect("params serialize")
    }

    fn panel_id() -> Id {
        Id::new(2).expect("the sample panel")
    }

    fn set(angle: i64) -> PanelBevelSet {
        PanelBevelSet {
            panel: panel_id(),
            source: EdgeRef::Rect { edge: RectEdge::Bottom.id() },
            angle: Degrees::from_millidegrees(angle),
        }
    }

    #[test]
    fn an_end_trim_moves_one_side_and_is_one_undo_entry() {
        // U124, ADR 0240: the card's number is the end's own, and the command moves that side by the
        // difference — so the same number twice writes nothing and undo takes the change back whole.
        let mut session = session();
        let panel = panel_id();
        let before = session.project().panel(panel).expect("the sample panel").nominal_size();
        let request =
            PanelTrimSet { panel, edge: RectEdge::Left.id(), trim: Length::from_millimetres(-14).expect("a lap") };
        let asked = params(&request);
        let spec = CommandRegistry::new().get(TRIM_SET_ID).expect("registered");
        assert!(spec.enabled(&session, &asked), "a rectangle panel takes an end trim");
        let revision = session.project().revision();
        session.dispatch(TRIM_SET_ID, &asked).expect("the end is let out");
        // The frame — the size and the origin a person controls the position by — did not move.
        let panel_now = session.project().panel(panel).expect("the panel");
        assert_eq!(panel_now.nominal_size(), before, "the nominal frame is where it was");
        assert_eq!(panel_now.placement(), Placement::IDENTITY, "and the origin never moved");
        let grown = panel_now.geometry_with_fallbacks().expect("the board resolves").core_length();
        assert_eq!(
            grown,
            before.length().checked_add(Length::from_millimetres(14).expect("a lap")).expect("a length"),
            "the material laps 14 mm past the frame"
        );
        assert_eq!(
            session.project().panel(panel).expect("the panel").trims().get(RectEdge::Left.id()),
            Length::from_millimetres(-14).expect("a lap")
        );
        assert_eq!(session.project().revision(), revision.checked_next().expect("revision"), "one revision");

        session.undo().expect("one undo step");
        assert_eq!(
            session.project().panel(panel).expect("the panel").nominal_size(),
            before,
            "one entry takes it back"
        );
        assert!(!session.can_undo(), "the trim was one entry");
    }

    #[test]
    fn a_panel_on_a_plain_board_is_that_thick_and_reopens_with_the_same_record() {
        // O36: the program ships its own plain boards, and a panel's thickness is its material's, so
        // a 16 mm plain board makes a 16 mm panel. The scene keeps the record's id and nothing else,
        // and a machine whose workshop directory is empty resolves the same board out of the set, so
        // a project imported where nobody had bought a 16 mm sheet still opens a 16 mm board.
        let sixteen = Length::from_micrometres(16_000);
        let directory = catalog::default_catalogue().expect("the starter package");
        let board = directory.plain_board(sixteen).expect("the plain 16 mm board");
        assert!(board.built_in, "the row is the program's own");
        let (project, product) = testkit::sample_product_project();
        let mut session = Session::with_directory(project, directory);
        assert!(session.open_product(product), "the sample product opens");
        let request = PanelCreateStandard {
            parent: product,
            name: "Shelf".to_owned(),
            material: board.id,
            kind: PanelType::Shelf,
            at: [0.0, 0.0, 0.0],
            length: Length::from_millimetres(600).expect("a length"),
            width: Length::from_millimetres(400).expect("a width"),
        };
        let created = session
            .dispatch(CREATE_STANDARD_ID, &params(&request))
            .expect("the plain board makes a panel")
            .created_id()
            .expect("a panel id");
        assert_eq!(session.panel_geometry(created).expect("the board resolves").thickness(), sixteen);

        // The scene is the document: what a file keeps of a material is the record's id.
        let text = serde_json::to_string(session.project()).expect("the document serializes");
        let reopened: Project = serde_json::from_str(&text).expect("the document reads back");
        let panel = reopened.panel(created).expect("the panel is in the reopened document");
        assert_eq!(panel.material(), Some(board.id), "the scene names the record and no number of its own");
        let reopened = Session::with_directory(
            reopened,
            catalog::default_catalogue().expect("a machine whose directory is empty"),
        );
        assert_eq!(reopened.panel_geometry(created).expect("it resolves").thickness(), sixteen);
        let record = reopened.catalogue().item(board.id).expect("the board is the program's own");
        assert_eq!(record.slug().as_str(), "chipboard-16", "the parts table names the board's own slug");
        assert!(reopened.catalogue().price(record).is_none(), "a plain board is never priced");
    }

    #[test]
    fn a_typed_panel_is_born_on_its_base_corner_and_never_turned_upside_down() {
        // X117: the maker names a type and a base corner instead of a quaternion, so a build cannot
        // hang a board's origin above its geometry. Every type keeps its local zero corner at `at`
        // and its lowest point on that corner's height.
        for kind in PanelType::ALL {
            let (project, product) = testkit::sample_product_project();
            let mut session = Session::with_directory(project, sample_catalog());
            assert!(session.open_product(product), "the sample product opens");
            let request = PanelCreateStandard {
                parent: product,
                name: format!("{} panel", kind.word()),
                material: ItemId::new(1, 1).expect("the sample board"),
                kind,
                at: [100.0, 200.0, 300.0],
                length: Length::from_millimetres(600).expect("a length"),
                width: Length::from_millimetres(400).expect("a width"),
            };
            let asked = params(&request);
            let spec = CommandRegistry::new().get(CREATE_STANDARD_ID).expect("registered");
            assert!(spec.enabled(&session, &asked), "{} is offered", kind.word());

            let created = session
                .dispatch(CREATE_STANDARD_ID, &asked)
                .expect("the typed create runs")
                .created_id()
                .expect("a panel id");
            let panel = session.project().panel(created).expect("a panel");
            assert_eq!(panel.kind(), kind, "{} stores its type as document data", kind.word());
            let stored = panel.placement();
            assert_eq!(stored.rotation(), geom::DQuat::IDENTITY, "{} is born at 0/0/0", kind.word());
            let angles = stored.rotation_euler();
            assert_eq!(angles.x, Degrees::ZERO, "{}: X is zero", kind.word());
            assert_eq!(angles.y, Degrees::ZERO, "{}: Y is zero", kind.word());
            assert_eq!(angles.z, Degrees::ZERO, "{}: Z is zero", kind.word());
            assert_eq!(
                stored.translation(),
                DVec3::new(100.0, 200.0, 300.0),
                "{}: the node sits at its corner",
                kind.word()
            );
            let placement = session.project().world_placement(created).expect("a placement");
            assert!(
                (placement.translation() - DVec3::new(100.0, 200.0, 300.0)).length() < 1.0e-9,
                "{} puts its zero corner at the point: {placement:?}",
                kind.word()
            );
            let size = session.project().panel(created).expect("a panel").nominal_size();
            assert_eq!(size.length(), Length::from_millimetres(600).expect("a length"), "{}", kind.word());
            assert_eq!(size.width(), Length::from_millimetres(400).expect("a width"), "{}", kind.word());
            let born = session.project().class(created);
            assert_eq!(born, kind.class(), "{} is born classified as its type", kind.word());
            let boxed = session.project().world_box(created).expect("a box");
            assert!((boxed.0.z - 300.0).abs() < 1.0e-9, "{} stands on its base corner: {boxed:?}", kind.word());
        }
    }

    #[test]
    fn a_typed_panel_at_the_origin_has_an_identity_placement() {
        // U139: every type created through the typed command stores the identity placement, so the
        // inspector reads 0/0/0 and the type's stance is what stands the board in the product.
        for kind in PanelType::ALL {
            let (project, product) = testkit::sample_product_project();
            let mut session = Session::with_directory(project, sample_catalog());
            assert!(session.open_product(product), "the sample product opens");
            let request = PanelCreateStandard {
                parent: product,
                name: format!("{} panel", kind.word()),
                material: ItemId::new(1, 1).expect("the sample board"),
                kind,
                at: [0.0, 0.0, 0.0],
                length: Length::from_millimetres(600).expect("a length"),
                width: Length::from_millimetres(400).expect("a width"),
            };
            let created = session
                .dispatch(CREATE_STANDARD_ID, &params(&request))
                .expect("the typed create runs")
                .created_id()
                .expect("a panel id");
            let panel = session.project().panel(created).expect("a panel");
            assert_eq!(panel.placement(), Placement::IDENTITY, "{}: identity placement", kind.word());
            assert_eq!(panel.kind(), kind, "{}: kind stored", kind.word());
            let angles = panel.placement().rotation_euler();
            assert_eq!((angles.x, angles.y, angles.z), (Degrees::ZERO, Degrees::ZERO, Degrees::ZERO));
        }
    }

    #[test]
    fn one_bevel_command_is_one_undo_entry() {
        let mut session = session();
        let registry = CommandRegistry::new();
        let request = set(45_000);
        let spec = registry.get(BEVEL_SET_ID).expect("registered");
        assert!(spec.enabled(&session, &params(&request)), "the sample panel takes a bevel");
        assert_eq!(session.project().revision(), Revision::ZERO);

        session.dispatch(BEVEL_SET_ID, &params(&request)).expect("set the bevel");
        assert_eq!(session.project().revision().get(), 1);
        let panel = session.project().panel(panel_id()).expect("panel");
        assert_eq!(panel.bevels().len(), 1);

        session.undo().expect("undo the bevel");
        assert!(session.project().panel(panel_id()).expect("panel").bevels().is_empty());
        session.redo().expect("redo the bevel");
        assert_eq!(session.project().panel(panel_id()).expect("panel").bevels().len(), 1);

        let clear = PanelBevelClear { panel: panel_id(), source: request.source };
        assert!(
            registry.get(BEVEL_CLEAR_ID).expect("registered").enabled(&session, &params(&clear)),
            "a beveled edge can be cleared"
        );
        session.dispatch(BEVEL_CLEAR_ID, &params(&clear)).expect("clear the bevel");
        assert!(session.project().panel(panel_id()).expect("panel").bevels().is_empty());
        assert!(!registry.get(BEVEL_CLEAR_ID).expect("registered").enabled(&session, &params(&clear)));
        assert_eq!(
            session.dispatch(BEVEL_CLEAR_ID, &params(&clear)),
            Err(CommandError::Model(ProjectError::BevelNotFound { panel: panel_id(), on: request.source }))
        );
    }

    #[test]
    fn a_command_refuses_an_impossible_angle_a_banded_edge_and_a_missing_panel() {
        let mut session = session();
        let registry = CommandRegistry::new();
        let spec = registry.get(BEVEL_SET_ID).expect("registered");

        // The cap is a parameter error, not a model refusal: the record cannot hold the value.
        for angle in [0, 89_000, -10_000] {
            let request = set(angle);
            assert!(!spec.enabled(&session, &params(&request)), "angle {angle} is not a bevel");
            assert!(matches!(
                session.dispatch(BEVEL_SET_ID, &params(&request)),
                Err(CommandError::InvalidParams { command: BEVEL_SET_ID, .. })
            ));
        }

        // A banded edge has no square face left, and the band is what says so.
        session
            .dispatch(
                "panel.edge_banding.set",
                &params(&crate::panel_cmds::PanelEdgeBandingSet {
                    panel: panel_id(),
                    edge: RectEdge::Bottom.id(),
                    material: testkit::sample_edge_material_id(),
                    included_in_size: false,
                }),
            )
            .expect("band the bottom edge");
        let request = set(45_000);
        assert!(!spec.enabled(&session, &params(&request)));
        assert_eq!(
            session.dispatch(BEVEL_SET_ID, &params(&request)),
            Err(CommandError::Model(ProjectError::BevelOnBandedEdge { panel: panel_id(), on: request.source }))
        );

        // A panel that is not in the project is refused before anything else.
        let missing = PanelBevelSet { panel: Id::new(99).expect("id"), ..set(45_000) };
        assert_eq!(
            session.dispatch(BEVEL_SET_ID, &params(&missing)),
            Err(CommandError::Model(ProjectError::PanelNotFound { id: missing.panel }))
        );
    }

    #[test]
    fn one_edge_profile_command_is_one_undo_entry_and_refuses_impossible_shapes() {
        let mut session = session();
        let registry = CommandRegistry::new();
        let source = EdgeRef::Rect { edge: RectEdge::Bottom.id() };
        let target = ProfileTarget::Edge { source };
        let request = PanelEdgeProfileSet {
            panel: panel_id(),
            target,
            profile: EdgeProfileKind::Roundover {
                top_radius: Length::from_millimetres(3).expect("radius"),
                bottom_radius: Length::ZERO,
            },
            shift: ThicknessShift::ZERO,
            offset: Length::ZERO,
            length: Length::ZERO,
            finish: None,
        };
        let asked = params(&request);
        let spec = registry.get(EDGE_PROFILE_SET_ID).expect("registered");
        assert!(spec.enabled(&session, &asked), "the sample panel takes a profile");
        session.dispatch(EDGE_PROFILE_SET_ID, &asked).expect("set the profile");
        let panel = session.project().panel(panel_id()).expect("panel");
        assert_eq!(
            panel.profile_at(source).map(EdgeProfile::top_radius),
            Some(Length::from_millimetres(3).expect("3 mm"))
        );
        session.undo().expect("undo the profile");
        assert!(session.project().panel(panel_id()).expect("panel").edge_profiles().is_empty());
        session.redo().expect("redo the profile");
        assert_eq!(session.project().panel(panel_id()).expect("panel").edge_profiles().len(), 1);

        let clear = PanelEdgeProfileClear { panel: panel_id(), target };
        assert!(registry.get(EDGE_PROFILE_CLEAR_ID).expect("registered").enabled(&session, &params(&clear)));
        session.dispatch(EDGE_PROFILE_CLEAR_ID, &params(&clear)).expect("clear the profile");
        assert!(session.project().panel(panel_id()).expect("panel").edge_profiles().is_empty());
        assert_eq!(
            session.dispatch(EDGE_PROFILE_CLEAR_ID, &params(&clear)),
            Err(CommandError::Model(ProjectError::ProfileNotFound { panel: panel_id(), on: target }))
        );

        let too_large = PanelEdgeProfileSet {
            panel: panel_id(),
            target,
            profile: EdgeProfileKind::Roundover {
                top_radius: Length::from_millimetres(10).expect("10 mm"),
                bottom_radius: Length::from_millimetres(10).expect("10 mm"),
            },
            shift: ThicknessShift::ZERO,
            offset: Length::ZERO,
            length: Length::ZERO,
            finish: None,
        };
        assert!(!spec.enabled(&session, &params(&too_large)), "20 mm of radii exceed the 18 mm sample");
        assert!(matches!(
            session.dispatch(EDGE_PROFILE_SET_ID, &params(&too_large)),
            Err(CommandError::Model(ProjectError::ProfileRadiusTooLarge { .. }))
        ));
        let adjacent = PanelEdgeProfileSet {
            panel: panel_id(),
            target: ProfileTarget::Edge { source: EdgeRef::Rect { edge: RectEdge::Right.id() } },
            profile: EdgeProfileKind::Roundover {
                top_radius: Length::from_millimetres(3).expect("radius"),
                bottom_radius: Length::ZERO,
            },
            shift: ThicknessShift::ZERO,
            offset: Length::ZERO,
            length: Length::ZERO,
            finish: None,
        };
        session.dispatch(EDGE_PROFILE_SET_ID, &asked).expect("set bottom");
        assert!(spec.enabled(&session, &params(&adjacent)), "adjacent edges now take profiles together");
        session.dispatch(EDGE_PROFILE_SET_ID, &params(&adjacent)).expect("the adjacent edge takes the profile");
        assert_eq!(session.project().panel(panel_id()).expect("panel").edge_profiles().len(), 2);
    }

    #[test]
    fn a_cutout_profile_command_is_refused_before_the_document_changes() {
        // X177, owner Q5: a cutout end profile cannot be built yet, so the command reports it
        // disabled and its run refuses with a readable error, leaving revision and profiles alone.
        let mut session = session();
        let panel = panel_id();
        let rect = model::PanelRect::new(
            Length::from_millimetres(20).expect("x"),
            Length::from_millimetres(15).expect("y"),
            Length::from_millimetres(30).expect("width"),
            Length::from_millimetres(10).expect("height"),
        )
        .expect("rect");
        let add = crate::panel_cmds::PanelMachiningAdd {
            panel,
            anchor: model::MachiningAnchor::face(model::FaceSide::A),
            params: model::MachiningParams::Cutout(model::Cutout::new(
                model::CutoutShape::Rectangle(rect),
                model::CutoutDepth::Through,
            )),
        };
        let machining = session
            .dispatch(crate::panel_cmds::MACHINING_ADD_ID, &params(&add))
            .expect("the cutout lands")
            .created_machining_id()
            .expect("a machining id");
        let target = ProfileTarget::Cutout { machining };
        let request = PanelEdgeProfileSet {
            panel,
            target,
            profile: EdgeProfileKind::Roundover {
                top_radius: Length::from_millimetres(3).expect("radius"),
                bottom_radius: Length::ZERO,
            },
            shift: ThicknessShift::ZERO,
            offset: Length::ZERO,
            length: Length::ZERO,
            finish: None,
        };
        let asked = params(&request);
        let spec = CommandRegistry::new().get(EDGE_PROFILE_SET_ID).expect("registered");
        assert!(!spec.enabled(&session, &asked), "the command is disabled for a cutout target");
        let revision = session.project().revision();
        let error = session.dispatch(EDGE_PROFILE_SET_ID, &asked).expect_err("the cutout profile is refused");
        assert_eq!(error, CommandError::Model(ProjectError::ProfileCutoutUnsupported { panel, on: target }));
        let sentence = error.to_string();
        assert!(sentence.contains("cutout") && sentence.contains("not supported"), "{sentence}");
        assert_eq!(session.project().revision(), revision, "a refusal writes no revision");
        assert!(
            session.project().panel(panel).expect("panel").edge_profiles().is_empty(),
            "no cutout profile was stored"
        );
    }

    #[test]
    fn a_bottom_only_profile_command_normalizes_its_shift_to_face_b() {
        let mut session = session();
        let source = EdgeRef::Rect { edge: RectEdge::Bottom.id() };
        let target = ProfileTarget::Edge { source };
        let request = PanelEdgeProfileSet {
            panel: panel_id(),
            target,
            profile: EdgeProfileKind::Roundover {
                top_radius: Length::ZERO,
                bottom_radius: Length::from_millimetres(3).expect("3 mm"),
            },
            shift: ThicknessShift::ZERO,
            offset: Length::ZERO,
            length: Length::ZERO,
            finish: None,
        };
        session.dispatch(EDGE_PROFILE_SET_ID, &params(&request)).expect("the bottom-only profile lands");
        let panel = session.project().panel(panel_id()).expect("panel");
        assert_eq!(
            panel.profile_on(target).map(EdgeProfile::shift),
            Some(ThicknessShift::ONE),
            "the command stores face B although the caller sent zero"
        );
    }

    #[test]
    fn a_profile_trims_the_band_on_its_edge_in_one_undo_entry() {
        let mut session = session();
        let top = EdgeRef::Rect { edge: RectEdge::Top.id() };
        session
            .dispatch(
                "panel.edge_banding.set",
                &params(&crate::panel_cmds::PanelEdgeBandingSet {
                    panel: panel_id(),
                    edge: RectEdge::Top.id(),
                    material: testkit::sample_edge_material_id(),
                    included_in_size: false,
                }),
            )
            .expect("band the top edge");
        assert!(session.project().panel(panel_id()).expect("panel").has_band_on(top));
        let before = session.project().revision();
        let request = PanelEdgeProfileSet {
            panel: panel_id(),
            target: ProfileTarget::Edge { source: top },
            profile: EdgeProfileKind::Roundover {
                top_radius: Length::from_millimetres(3).expect("radius"),
                bottom_radius: Length::ZERO,
            },
            shift: ThicknessShift::ZERO,
            offset: Length::ZERO,
            length: Length::ZERO,
            finish: None,
        };
        assert!(
            CommandRegistry::new().get(EDGE_PROFILE_SET_ID).expect("registered").enabled(&session, &params(&request)),
            "a banded edge takes the profile and trims its band"
        );
        session.dispatch(EDGE_PROFILE_SET_ID, &params(&request)).expect("profile the banded edge");
        assert_eq!(session.project().revision().get(), before.get() + 1, "one command, one revision");
        let panel = session.project().panel(panel_id()).expect("panel");
        assert!(panel.profile_at(top).is_some(), "the profile is stored");
        assert!(!panel.has_band_on(top), "the band on that edge is trimmed away");
        session.undo().expect("one undo takes back both writes");
        let panel = session.project().panel(panel_id()).expect("panel");
        assert!(panel.profile_at(top).is_none(), "no profile after undo");
        assert!(panel.has_band_on(top), "and the band is back");
        session.redo().expect("redo repeats the trim");
        let panel = session.project().panel(panel_id()).expect("panel");
        assert!(panel.profile_at(top).is_some() && !panel.has_band_on(top));
    }

    #[test]
    fn a_whole_contour_profile_on_a_round_ring_panel_is_one_undo_entry() {
        let mut session = session();
        let point = |x: i64, y: i64| [Length::from_micrometres(x), Length::from_micrometres(y)];
        let ring = Contour::new(vec![
            model::ContourSegment::line(point(0, 0), point(90_000, 0)).expect("line"),
            model::ContourSegment::arc(
                point(90_000, 10_000),
                Length::from_micrometres(10_000),
                Degrees::from_millidegrees(-90_000),
                Degrees::from_millidegrees(90_000),
            )
            .expect("arc"),
            model::ContourSegment::line(point(100_000, 10_000), point(100_000, 50_000)).expect("line"),
            model::ContourSegment::line(point(100_000, 50_000), point(0, 50_000)).expect("line"),
            model::ContourSegment::line(point(0, 50_000), point(0, 0)).expect("line"),
        ])
        .expect("a rounded ring");
        let anchored = Panel::anchored_contour(&ring).expect("anchored ring");
        let size = Panel::contour_size(&anchored).expect("ring size");
        let request = PanelCreate {
            parent: session.project().root().id(),
            name: "Rounded top".to_owned(),
            nominal_size: size,
            material: testkit::sample_material_id(),
            kind: PanelType::Shelf,
            placement: Placement::IDENTITY,
            class: None,
            outline: Some(PanelOutline::Contour { contour: anchored }),
            bevels: Vec::new(),
            trims: PanelTrims::ZERO,
            bend: None,
            edge_band: None,
            finish: None,
        };
        let panel = session
            .dispatch(CREATE_ID, &params(&request))
            .expect("the ring panel is created")
            .created_id()
            .expect("an id");
        assert!(session.project().panel(panel).expect("panel").is_contour());
        let request = PanelEdgeProfileSet {
            panel,
            target: ProfileTarget::WholeContour,
            profile: EdgeProfileKind::Roundover {
                top_radius: Length::from_millimetres(3).expect("radius"),
                bottom_radius: Length::ZERO,
            },
            shift: ThicknessShift::ZERO,
            offset: Length::ZERO,
            length: Length::ZERO,
            finish: None,
        };
        session.dispatch(EDGE_PROFILE_SET_ID, &params(&request)).expect("the whole contour takes the profile");
        assert!(session.project().panel(panel).expect("panel").profile_on(ProfileTarget::WholeContour).is_some());
        session.undo().expect("one undo");
        assert!(
            session.project().panel(panel).expect("panel").profile_on(ProfileTarget::WholeContour).is_none(),
            "undo restores the square ring edge"
        );
        session.redo().expect("one redo");
        assert!(session.project().panel(panel).expect("panel").profile_on(ProfileTarget::WholeContour).is_some());
    }

    #[test]
    fn a_typed_thickness_is_one_undo_entry_and_displaces_the_record() {
        // D8: a board is either the record's thickness or the number the maker typed, never both,
        // and one undo returns the record with its own number.
        let mut session = session();
        let panel = panel_id();
        let record = testkit::sample_material_id();
        session
            .dispatch(MATERIAL_SET_ID, &params(&PanelMaterialSet { panel, material: record }))
            .expect("the record lands");
        let record_thickness = session.catalogue().board(record).expect("the record").thickness;

        let request =
            PanelThicknessSet { panel, thickness: Length::from_micrometres(15_800), name: "  Birch ".to_owned() };
        let asked = params(&request);
        let spec = CommandRegistry::new().get(THICKNESS_SET_ID).expect("registered");
        assert!(spec.enabled(&session, &asked), "15.8 mm is inside the board's two ends");
        session.dispatch(THICKNESS_SET_ID, &asked).expect("the thickness lands");

        let after = session.project().panel(panel).expect("the panel");
        assert_eq!(after.material(), None, "the record is not kept beside the typed number");
        assert_eq!(after.last_known_thickness(), Length::from_micrometres(15_800));
        assert_eq!(after.material_name(), Some("Birch"), "the name is stored trimmed");
        assert_eq!(
            session.panel_geometry(panel).expect("geometry").thickness(),
            Length::from_micrometres(15_800),
            "the resolved board and every hole clipped against it follow the new side"
        );
        assert!(session.panel_holes(panel).is_ok());
        session.undo().expect("the change is one entry");
        let back = session.project().panel(panel).expect("the panel");
        assert_eq!(back.material(), Some(record), "undo returns the material");
        assert_eq!(back.last_known_thickness(), record_thickness, "and the record's own thickness");
        assert_eq!(back.material_name(), None, "and no typed name");
        assert_eq!(
            session.panel_geometry(panel).expect("geometry").thickness(),
            record_thickness,
            "the board is the record's thickness again"
        );

        // A number outside the two ends is refused with both of them, and nothing is written.
        let revision = session.project().revision();
        let error = session
            .dispatch(
                THICKNESS_SET_ID,
                &params(&PanelThicknessSet { panel, thickness: Length::ZERO, name: String::new() }),
            )
            .expect_err("zero is not a board");
        let CommandError::Model(ProjectError::PanelThicknessOutOfRange { min, max, .. }) = error else {
            panic!("a thickness refusal: {error:?}");
        };
        assert_eq!((min, max), (Panel::MIN_THICKNESS, Panel::MAX_THICKNESS));
        assert_eq!(session.project().revision(), revision, "a refused write is no change");
        assert_eq!(session.project().panel(panel).expect("the panel").material(), Some(record));
    }

    #[test]
    fn a_three_millimetre_hdf_back_is_created_linked_to_its_catalogue_record_in_one_command() {
        // U252, O52: the starter catalogue carries the 3 mm HDF row, so panel.create names it
        // directly, keeps the material link and takes the record's thickness in one undo entry.
        let directory = catalog::default_catalogue().expect("the starter package");
        let board =
            directory.boards().find(|board| board.name == "HDF back sheet 3 mm").expect("the O52 3 mm HDF record");
        assert_eq!(board.thickness, Length::from_millimetres(3).expect("3 mm"));
        let (project, product) = testkit::sample_product_project();
        let mut session = Session::with_directory(project, directory);
        assert!(session.open_product(product), "the product opens");
        let request = PanelCreate {
            parent: product,
            name: "Back".to_owned(),
            nominal_size: testkit::sample_panel_nominal_size(),
            material: board.id,
            kind: PanelType::Shelf,
            placement: Placement::IDENTITY,
            class: None,
            outline: None,
            bevels: Vec::new(),
            trims: PanelTrims::ZERO,
            bend: None,
            edge_band: None,
            finish: None,
        };
        let before = session.project().revision();
        let created = session
            .dispatch(CREATE_ID, &params(&request))
            .expect("the 3 mm HDF back creates")
            .created_id()
            .expect("a panel id");
        assert_eq!(session.project().revision().get(), before.get() + 1, "the create is one entry");
        let panel = session.project().panel(created).expect("the panel");
        assert_eq!(panel.material(), Some(board.id), "the catalogue material link is kept");
        assert_eq!(panel.last_known_thickness(), Length::from_millimetres(3).expect("3 mm"));
        assert_eq!(
            session.panel_geometry(created).expect("the board resolves").thickness(),
            Length::from_millimetres(3).expect("3 mm"),
            "the resolved board is the record's 3 mm"
        );
        session.undo().expect("one undo removes the back");
        assert!(session.project().panel(created).is_none());
    }

    #[test]
    fn a_bend_gives_the_panel_the_bent_furniture_type_in_the_same_undo_entry() {
        // U223: a bent panel always carries `10.16` bent-panel, even when a create passes another
        // class beside the form; a conversion on a flat panel sets it, and clearing removes it, in
        // the same revision and undo entry.
        let (project, product) = testkit::sample_product_project();
        let mut session = Session::with_directory(project, sample_catalog());
        assert!(session.open_product(product), "the sample product opens");
        let leg = Length::from_millimetres(200).expect("leg");
        let angle = Degrees::from_millidegrees(90_000);
        let width = Length::from_millimetres(500).expect("width");
        let form = BentForm::Wall {
            leg_a: leg,
            leg_b: leg,
            angle,
            radius: Length::from_millimetres(150).expect("radius"),
            width,
            symmetric: true,
            axis: model::BendAxis::Y,
            concave: false,
        };
        let size = form.nominal_size().expect("developed size");
        let request = PanelCreate {
            parent: product,
            name: "Bent panel".to_owned(),
            nominal_size: size,
            material: testkit::sample_material_id(),
            kind: PanelType::Shelf,
            placement: Placement::IDENTITY,
            class: Some(ClassCode::HORIZONTAL_PANEL),
            outline: None,
            bevels: Vec::new(),
            trims: PanelTrims::ZERO,
            bend: Some(form),
            edge_band: None,
            finish: None,
        };
        let before = session.project().revision();
        let created =
            session.dispatch(CREATE_ID, &params(&request)).expect("a bent panel creates").created_id().expect("an id");
        assert_eq!(session.project().revision().get(), before.get() + 1, "the create is one entry");
        assert_eq!(
            session.project().class(created),
            Some(ClassCode::BENT_PANEL),
            "the bend wins the bent furnType over an explicit class"
        );

        // Applying a second form on the same panel keeps the bent class in the same undo entry.
        let wider = BentForm::Wall {
            leg_a: leg,
            leg_b: leg,
            angle,
            radius: Length::from_millimetres(180).expect("radius"),
            width,
            symmetric: true,
            axis: model::BendAxis::Y,
            concave: false,
        };
        session
            .dispatch(BEND_SET_ID, &params(&PanelBendSet { panel: created, form: wider }))
            .expect("replace the form");
        assert_eq!(session.project().class(created), Some(ClassCode::BENT_PANEL));
        // Clearing the bend removes the class in the same entry and undo restores both.
        session.dispatch(BEND_CLEAR_ID, &params(&PanelBendClear { panel: created })).expect("clear the bend");
        assert!(
            session.project().class(created).is_none_or(ClassCode::is_unclassified),
            "a flat panel loses the bent class"
        );
        session.undo().expect("undo clear");
        assert_eq!(session.project().class(created), Some(ClassCode::BENT_PANEL), "undo restores bend and class");
        assert_eq!(session.project().panel(created).and_then(Panel::bend), Some(wider));

        // Converting a flat panel through the command sets the bent class in one revision.
        let flat = params(&PanelCreate {
            parent: product,
            name: "Flat".to_owned(),
            nominal_size: size,
            material: testkit::sample_material_id(),
            kind: PanelType::Shelf,
            placement: Placement::IDENTITY,
            class: None,
            outline: None,
            bevels: Vec::new(),
            trims: PanelTrims::ZERO,
            bend: None,
            edge_band: None,
            finish: None,
        });
        let flat_id = session.dispatch(CREATE_ID, &flat).expect("flat create").created_id().expect("id");
        let revision = session.project().revision();
        session
            .dispatch(BEND_SET_ID, &params(&PanelBendSet { panel: flat_id, form }))
            .expect("bend the flat panel through the command");
        assert_eq!(session.project().revision().get(), revision.get() + 1, "one revision for form and class");
        assert_eq!(session.project().class(flat_id), Some(ClassCode::BENT_PANEL));
    }
    #[test]
    fn panel_creation_uses_the_scene_defaults_and_falls_back_deterministically_when_stale() {
        // U225, ADR 0391: a created panel takes the scene's board, edge band and render finish in one
        // revision; a stale setting falls back to the first catalogue board by id, bare edges and no
        // render appearance instead of picking an arbitrary record or refusing the act.
        let mm = |value: i64| Length::from_millimetres(value).expect("a length");
        let directory = catalog::Starter::new()
            .board("chipboard", 1, "First board", "chipboard", mm(16))
            .board("chipboard", 2, "Second board", "chipboard", mm(18))
            .decor("white")
            .banding(101, "PVC edge", "pvc", mm(2), mm(22))
            .decor("white")
            .currency(catalog::Currency::new("RUB", 100).ok())
            .catalogue()
            .expect("two boards and one band");
        let (project, product) = testkit::sample_product_project();
        let mut session = Session::with_directory(project, directory);
        assert!(session.open_product(product), "the fixture product opens");
        let base = materials::Base::matte([0.6, 0.4, 0.2]).expect("a matte finish");
        let record =
            materials::Material::of_base(materials::MaterialId::new(1).expect("finish id"), "Oak finish", base)
                .expect("a finish record");
        session.set_materials(std::sync::Arc::new(materials::Catalog::from(
            materials::Library::new([record]).expect("one finish"),
        )));
        let boards: Vec<_> = session.catalogue().boards().collect();
        assert_eq!(boards.len(), 2, "two boards are offered");
        let first = boards[0].id;
        let second = boards[1].id;
        let edge = session.catalogue().bandings().next().expect("the edge band").id;
        let finish = MaterialRef::new(1).expect("render material");
        session.set_panel_defaults(model::PanelMaterialDefaults {
            board: Some(second),
            edge: Some(edge),
            finish: Some(finish),
        });
        assert_eq!(session.default_panel_board().map(|board| board.id), Some(second));
        assert_eq!(session.default_panel_edge().map(|band| band.id), Some(edge));
        assert_eq!(session.default_panel_finish(), Some(finish));

        let parent = session.active_product().expect("open product");
        let request = PanelCreate {
            parent,
            name: "With defaults".to_owned(),
            nominal_size: testkit::sample_panel_nominal_size(),
            material: second,
            kind: PanelType::Shelf,
            placement: Placement::IDENTITY,
            class: None,
            outline: None,
            bevels: Vec::new(),
            trims: PanelTrims::ZERO,
            bend: None,
            edge_band: Some(edge),
            finish: Some(finish),
        };
        let before = session.project().revision();
        let id =
            session.dispatch(CREATE_ID, &params(&request)).expect("the panel lands").created_id().expect("panel id");
        let panel = session.project().panel(id).expect("created panel");
        assert_eq!(panel.material(), Some(second), "the configured board is used");
        assert_eq!(panel.edge_banding().len(), 4, "the configured edge covers all four rectangle ends");
        assert!(panel.edge_banding().iter().all(|band| band.material() == edge));
        assert_eq!(panel.render_material(), Some(finish), "the configured finish is assigned");
        assert_eq!(
            session.project().revision().get(),
            before.get() + 1,
            "board, bands and finish are one creation revision"
        );
        session.undo().expect("one undo takes the whole panel");
        assert!(session.project().panel(id).is_none());

        session.set_panel_defaults(model::PanelMaterialDefaults {
            board: Some(ItemId::new(1, 999).expect("missing board")),
            edge: Some(ItemId::new(1, 998).expect("missing edge")),
            finish: Some(MaterialRef::new(999).expect("missing finish")),
        });
        assert_eq!(session.default_panel_board().map(|board| board.id), Some(first), "deterministic board fallback");
        assert_eq!(session.default_panel_edge(), None, "a stale edge leaves the ends bare");
        assert_eq!(session.default_panel_finish(), None, "a stale finish leaves the placeholder tone");
        let fallback =
            PanelCreate { name: "Fallback".to_owned(), material: first, edge_band: None, finish: None, ..request };
        let fallback_id = session
            .dispatch(CREATE_ID, &params(&fallback))
            .expect("fallback panel lands")
            .created_id()
            .expect("panel id");
        let panel = session.project().panel(fallback_id).expect("fallback panel");
        assert_eq!(panel.material(), Some(first));
        assert!(panel.edge_banding().is_empty());
        assert_eq!(panel.render_material(), None);
    }
}
