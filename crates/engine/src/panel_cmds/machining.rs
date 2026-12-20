//! The machining records of a panel: add, update, remove and reorder.
//!
//! A record is one anchored parameter set — a face or edge anchor plus tagged parameters — stored
//! in panel-local coordinates. The command validates the anchor and the parameters through
//! `Project`, and creation reports the new record id in [`CommandOutcome`]. Parameters are JSON
//! objects with `deny_unknown_fields`.
//!
//! It refuses an anchor outside the panel, parameters the anchor's kind does not accept, an
//! unknown machining id and a panel that is not in the project.
//!
//! Changes when: the shape or the order of a panel's machining records changes.
//!
//! It does not do: compute the machining effects or the outline they cut — `param`
//! owns that.

use model::{
    Cutout, CutoutDepth, CutoutShape, FaceSide, Id, MachiningAnchor, MachiningId, MachiningKind, MachiningParams, Path,
    Project,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::class_rules::{NodeRules, operation_of};
use crate::commands::{CommandError, CommandOutcome, CommandSpec, Deps};
use crate::session::Session;
use text::Message;

/// Stable id of the manual cut-by-contour command.
pub const PANEL_CUTOUT_CUT_ID: &str = "panel.cutout.cut";

/// User-facing label of the manual cut-by-contour command.
pub const PANEL_CUTOUT_CUT_LABEL: Message = Message::CmdCutPanelByContour;

/// Parameters for `panel.cutout.cut`: one closed contour cut into a panel face (H4, ADR 0363).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelCutoutCut {
    /// Id of the panel that receives the cutout.
    pub panel: Id,
    /// Closed contour in nominal panel-local coordinates.
    pub contour: Path,
    /// Depth of the cut: through the panel or blind from the entry face.
    #[serde(default = "default_cutout_depth")]
    pub depth: CutoutDepth,
    /// Large face the cut enters from.
    #[serde(default = "default_cutout_face")]
    pub face: FaceSide,
}

/// A through cutout is the default of the manual contour cut.
fn default_cutout_depth() -> CutoutDepth {
    CutoutDepth::Through
}

/// Face A is the default entry face of the manual contour cut.
fn default_cutout_face() -> FaceSide {
    FaceSide::A
}

impl PanelCutoutCut {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: PANEL_CUTOUT_CUT_ID, message: error.to_string() })
    }

    /// The cutout parameters the command validates and writes.
    fn cutout(&self) -> Result<MachiningParams, CommandError> {
        let ring =
            self.contour.to_contour().map_err(|error| CommandError::Model(model::ProjectError::CutoutPath(error)))?;
        Ok(MachiningParams::Cutout(Cutout::new(CutoutShape::Contour(ring), self.depth)))
    }
}

/// The `panel.cutout.cut` command.
pub(crate) const PANEL_CUTOUT_CUT: CommandSpec =
    CommandSpec::new::<PanelCutoutCut>(PANEL_CUTOUT_CUT_ID, PANEL_CUTOUT_CUT_LABEL, cutout_cut_enabled, cutout_cut_run);

fn cutout_cut_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelCutoutCut::parse(params) else {
        return false;
    };
    let Ok(cutout) = params.cutout() else {
        return false;
    };
    class_allows_machining(session.project(), params.panel, MachiningKind::Cutout, PANEL_CUTOUT_CUT_ID).is_ok()
        && session.project().validate_machining(params.panel, MachiningAnchor::face(params.face), &cutout).is_ok()
}

fn cutout_cut_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelCutoutCut::parse(params)?;
    class_allows_machining(project, params.panel, MachiningKind::Cutout, PANEL_CUTOUT_CUT_ID)?;
    let id = project.cut_panel_by_contour(
        params.panel,
        MachiningAnchor::face(params.face),
        params.depth,
        &params.contour,
    )?;
    Ok(CommandOutcome::created_machining(id))
}

/// Stable id of the machining creation command.
pub const MACHINING_ADD_ID: &str = "panel.machining.add";

/// User-facing label of the machining creation command.
pub const MACHINING_ADD_LABEL: Message = Message::CmdAddMachining;

/// Parameters for `panel.machining.add`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelMachiningAdd {
    /// Id of the panel that receives the operation.
    pub panel: Id,
    /// Face or edge the operation is anchored to.
    pub anchor: MachiningAnchor,
    /// What the operation does.
    pub params: MachiningParams,
}

impl PanelMachiningAdd {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: MACHINING_ADD_ID, message: error.to_string() })
    }
}

/// The `panel.machining.add` command.
pub(crate) const MACHINING_ADD: CommandSpec = CommandSpec::new::<PanelMachiningAdd>(
    MACHINING_ADD_ID,
    MACHINING_ADD_LABEL,
    machining_add_enabled,
    machining_add_run,
);

fn machining_add_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelMachiningAdd::parse(params) else {
        return false;
    };
    class_allows_machining(session.project(), params.panel, params.params.kind(), MACHINING_ADD_ID).is_ok()
        && session.project().validate_machining(params.panel, params.anchor, &params.params).is_ok()
}

fn machining_add_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelMachiningAdd::parse(params)?;
    class_allows_machining(project, params.panel, params.params.kind(), MACHINING_ADD_ID)?;
    let id = project.add_machining(params.panel, params.anchor, params.params)?;
    Ok(CommandOutcome::created_machining(id))
}

/// Stable id of the machining update command.
pub const MACHINING_UPDATE_ID: &str = "panel.machining.update";

/// User-facing label of the machining update command.
pub const MACHINING_UPDATE_LABEL: Message = Message::CmdUpdateMachining;

/// Parameters for `panel.machining.update`.
///
/// The record keeps its id and its position in the list; the anchor and parameters are replaced as
/// one validated unit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelMachiningUpdate {
    /// Id of the panel that owns the operation.
    pub panel: Id,
    /// Stable id of the record to replace.
    pub machining: MachiningId,
    /// Face or edge the operation is anchored to.
    pub anchor: MachiningAnchor,
    /// What the operation does.
    pub params: MachiningParams,
}

impl PanelMachiningUpdate {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: MACHINING_UPDATE_ID, message: error.to_string() })
    }
}

/// The `panel.machining.update` command.
pub(crate) const MACHINING_UPDATE: CommandSpec = CommandSpec::new::<PanelMachiningUpdate>(
    MACHINING_UPDATE_ID,
    MACHINING_UPDATE_LABEL,
    machining_update_enabled,
    machining_update_run,
);

fn machining_update_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelMachiningUpdate::parse(params) else {
        return false;
    };
    class_allows_machining(session.project(), params.panel, params.params.kind(), MACHINING_UPDATE_ID).is_ok()
        && session
            .project()
            .validate_machining_update(params.panel, params.machining, params.anchor, &params.params)
            .is_ok()
}

fn machining_update_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = PanelMachiningUpdate::parse(params)?;
    class_allows_machining(project, params.panel, params.params.kind(), MACHINING_UPDATE_ID)?;
    project.update_machining(params.panel, params.machining, params.anchor, params.params)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the machining removal command.
pub const MACHINING_REMOVE_ID: &str = "panel.machining.remove";

/// User-facing label of the machining removal command.
pub const MACHINING_REMOVE_LABEL: Message = Message::CmdRemoveMachining;

/// Parameters for `panel.machining.remove`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelMachiningRemove {
    /// Id of the panel that owns the operation.
    pub panel: Id,
    /// Stable id of the record to remove.
    pub machining: MachiningId,
}

impl PanelMachiningRemove {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: MACHINING_REMOVE_ID, message: error.to_string() })
    }
}

/// The `panel.machining.remove` command.
pub(crate) const MACHINING_REMOVE: CommandSpec = CommandSpec::new::<PanelMachiningRemove>(
    MACHINING_REMOVE_ID,
    MACHINING_REMOVE_LABEL,
    machining_remove_enabled,
    machining_remove_run,
);

fn machining_remove_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelMachiningRemove::parse(params) else {
        return false;
    };
    session.project().panel(params.panel).is_some_and(|panel| panel.machining_by_id(params.machining).is_some())
}

fn machining_remove_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = PanelMachiningRemove::parse(params)?;
    project.remove_machining(params.panel, params.machining)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the machining reorder command.
pub const MACHINING_MOVE_ID: &str = "panel.machining.move";

/// User-facing label of the machining reorder command.
pub const MACHINING_MOVE_LABEL: Message = Message::CmdMoveMachining;

/// Parameters for `panel.machining.move`.
///
/// `index` is the position after the move, in `0..len`. The record keeps its id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelMachiningMove {
    /// Id of the panel that owns the operation.
    pub panel: Id,
    /// Stable id of the record to move.
    pub machining: MachiningId,
    /// Final zero-based position in the list.
    pub index: usize,
}

impl PanelMachiningMove {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: MACHINING_MOVE_ID, message: error.to_string() })
    }
}

/// The `panel.machining.move` command.
pub(crate) const MACHINING_MOVE: CommandSpec = CommandSpec::new::<PanelMachiningMove>(
    MACHINING_MOVE_ID,
    MACHINING_MOVE_LABEL,
    machining_move_enabled,
    machining_move_run,
);

fn machining_move_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelMachiningMove::parse(params) else {
        return false;
    };
    session.project().panel(params.panel).is_some_and(|panel| {
        panel.machining_by_id(params.machining).is_some() && params.index < panel.machining().len()
    })
}

fn machining_move_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelMachiningMove::parse(params)?;
    project.move_machining(params.panel, params.machining, params.index)?;
    Ok(CommandOutcome::changed())
}

/// The class gate of one machining change: the class states which operations it admits.
///
/// A kind with no operation is not gated: a fastener line places a fitting on the panel, and any
/// panel may take one — a shelf pin goes into glass as into a board (X150).
fn class_allows_machining(
    project: &Project,
    panel: Id,
    kind: MachiningKind,
    command: &'static str,
) -> Result<(), CommandError> {
    let Some(operation) = operation_of(kind) else {
        return Ok(());
    };
    NodeRules::of(project, panel).allow_operation(operation).map_err(|refusal| CommandError::class(command, refusal))
}
