//! The edge and corner trims of a panel outline: banding, corner features and edge bows.
//!
//! Each command resolves its material through the session catalogue once, validates the trimmed
//! record through `Project`, and then writes it; `enabled` runs the same validation without
//! mutating, so a disabled command is exactly one a run would reject.
//!
//! It refuses malformed parameters, a material the catalogue does not hold, a banding size outside
//! the panel's limit, a corner feature or an edge bow on a vertex or edge outside the rectangular
//! outline (vertices and edges `1..=4`), and a panel that is not in the project.
//!
//! Changes when: what a panel stores on one of its outline edges or corners changes.
//!
//! It does not do: derive the trimmed size, the outline ring or a mesh — `param` owns
//! that.

use catalog::{BandingView, Catalogue};

use model::{
    ContourSegmentId, CornerBanding, CornerFeature, CornerFeatureKind, EdgeBanding, EdgeBow, EdgeId, Id, ItemId,
    Operation, PanelBandingSet, Project, ProjectError, RectCorner, RectEdge, RingBanding, VertexId,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use units::Length;

use crate::class_rules::NodeRules;
use crate::commands::{CommandError, CommandOutcome, CommandSpec, Deps};
use crate::node_cmds::NodeSelector;
use crate::session::Session;
use text::Message;

/// Stable id of the edge-banding command.
pub const EDGE_BANDING_SET_ID: &str = "panel.edge_banding.set";

/// User-facing label of the edge-banding command.
pub const EDGE_BANDING_SET_LABEL: Message = Message::CmdSetEdgeBanding;

/// Parameters for `panel.edge_banding.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelEdgeBandingSet {
    /// Id of the panel whose edge is banded.
    pub panel: Id,
    /// Edge to cover.
    pub edge: EdgeId,
    /// Edge-banding material from the session catalogue.
    pub material: ItemId,
    /// Whether the banding thickness is taken out of the nominal size.
    pub included_in_size: bool,
}

impl PanelEdgeBandingSet {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: EDGE_BANDING_SET_ID, message: error.to_string() })
    }

    fn band(&self, catalog: &Catalogue) -> Option<EdgeBanding> {
        let material = catalog.banding(self.material)?;
        EdgeBanding::new(self.edge, self.material, self.included_in_size, material.thickness, material.width).ok()
    }
}

/// The `panel.edge_banding.set` command.
pub(crate) const EDGE_BANDING_SET: CommandSpec = CommandSpec::new::<PanelEdgeBandingSet>(
    EDGE_BANDING_SET_ID,
    EDGE_BANDING_SET_LABEL,
    edge_banding_set_enabled,
    edge_banding_set_run,
);

fn edge_banding_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelEdgeBandingSet::parse(params) else {
        return false;
    };
    let Some(band) = params.band(session.catalogue()) else {
        return false;
    };
    class_allows(session.project(), params.panel, EDGE_BANDING_SET_ID, Operation::EdgeBand).is_ok()
        && session.project().validate_edge_banding(params.panel, band).is_ok()
}

fn edge_banding_set_run(
    project: &mut Project,
    deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = PanelEdgeBandingSet::parse(params)?;
    class_allows(project, params.panel, EDGE_BANDING_SET_ID, Operation::EdgeBand)?;
    let Some(material) = deps.catalogue.banding(params.material) else {
        return Err(CommandError::UnknownMaterial { material: params.material });
    };
    let band =
        EdgeBanding::new(params.edge, params.material, params.included_in_size, material.thickness, material.width)
            .map_err(|error| CommandError::Model(ProjectError::PanelDimension(error)))?;
    project.set_edge_banding(params.panel, band)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the edge-banding clear command.
pub const EDGE_BANDING_CLEAR_ID: &str = "panel.edge_banding.clear";

/// User-facing label of the edge-banding clear command.
pub const EDGE_BANDING_CLEAR_LABEL: Message = Message::CmdClearEdgeBanding;

/// Parameters for `panel.edge_banding.clear`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelEdgeBandingClear {
    /// Id of the panel whose edge is cleared.
    pub panel: Id,
    /// Edge to clear.
    pub edge: EdgeId,
}

impl PanelEdgeBandingClear {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: EDGE_BANDING_CLEAR_ID, message: error.to_string() })
    }
}

/// The `panel.edge_banding.clear` command.
pub(crate) const EDGE_BANDING_CLEAR: CommandSpec = CommandSpec::new::<PanelEdgeBandingClear>(
    EDGE_BANDING_CLEAR_ID,
    EDGE_BANDING_CLEAR_LABEL,
    edge_banding_clear_enabled,
    edge_banding_clear_run,
);

fn edge_banding_clear_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelEdgeBandingClear::parse(params) else {
        return false;
    };
    session
        .project()
        .panel(params.panel)
        .is_some_and(|panel| panel.edge_banding().iter().any(|band| band.edge() == params.edge))
}

fn edge_banding_clear_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = PanelEdgeBandingClear::parse(params)?;
    project.clear_edge_banding(params.panel, params.edge)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the bulk edge-banding command.
pub const EDGE_BANDING_SET_MANY_ID: &str = "panel.edge_banding.set_many";

/// User-facing label of the bulk edge-banding command.
pub const EDGE_BANDING_SET_MANY_LABEL: Message = Message::CmdSetEdgeBandingSelection;

/// Which segments of a matched panel receive the band.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum EdgeRule {
    /// Every rectangle edge of a rectangle panel and every corner that has a corner feature; every
    /// ring segment of a contour panel.
    All,
    /// One rectangle edge, ids 1..=4; corners keep their records and a contour panel has none.
    Edge {
        /// The rectangle edge to cover.
        edge: EdgeId,
    },
    /// Only the segments that already carry a banding record.
    Existing,
}

/// Parameters for `panel.edge_banding.set_many`.
///
/// The selector names a panel set the way the other bulk commands do (`NodeSelector`), and one
/// catalogue banding record replaces the banding of every matched panel in one revision and one
/// undo entry. `edges` decides which segments of each panel take the record: every rectangle edge
/// (and every chamfered corner, or every ring segment of a contour panel), one named edge, or only
/// the segments that already carry a band.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelEdgeBandingSetMany {
    /// The selector matching the panels to band.
    pub selector: NodeSelector,
    /// Edge-banding material from the session catalogue.
    pub material: ItemId,
    /// Whether the banding thickness is taken out of the nominal size.
    pub included_in_size: bool,
    /// Which segments of a matched panel receive the band.
    pub edges: EdgeRule,
}

impl PanelEdgeBandingSetMany {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone()).map_err(|error| CommandError::InvalidParams {
            command: EDGE_BANDING_SET_MANY_ID,
            message: error.to_string(),
        })
    }

    /// The records the command writes to every matched panel.
    fn batches(&self, project: &Project, catalog: &Catalogue) -> Result<Vec<PanelBandingSet>, CommandError> {
        let invalid = |message: String| CommandError::InvalidParams { command: EDGE_BANDING_SET_MANY_ID, message };
        if let EdgeRule::Edge { edge } = self.edges
            && !is_rect_edge(edge)
        {
            return Err(invalid(format!("edge {} is outside the rectangular outline", edge)));
        }
        self.selector.validate(project).map_err(invalid)?;
        let matches = self.selector.select(project);
        if matches.is_empty() {
            return Err(invalid("the selector matches no node".to_owned()));
        }
        let Some(material) = catalog.banding(self.material) else {
            return Err(CommandError::UnknownMaterial { material: self.material });
        };
        let panels: Vec<Id> = matches.into_iter().filter(|id| project.panel(*id).is_some()).collect();
        if panels.is_empty() {
            return Err(invalid("the selector matches no panel; only a panel carries edge banding".to_owned()));
        }
        let mut batches = Vec::new();
        for id in panels {
            let Some(panel) = project.panel(id) else {
                continue;
            };
            let mut batch = PanelBandingSet { panel: id, edges: Vec::new(), corners: Vec::new(), rings: Vec::new() };
            match self.edges {
                EdgeRule::All => {
                    if let Some(contour) = panel.outline_contour() {
                        for entry in contour.entries() {
                            batch.rings.push(self.ring_band(entry.id(), &material)?);
                        }
                    } else {
                        for edge in RectEdge::ALL {
                            batch.edges.push(self.edge_band(edge.id(), &material)?);
                        }
                        for corner in RectCorner::ALL {
                            if panel.corner_feature(corner.id()).is_some() {
                                batch.corners.push(self.corner_band(corner.id(), &material)?);
                            }
                        }
                    }
                }
                EdgeRule::Edge { edge } => {
                    if !panel.is_contour() {
                        batch.edges.push(self.edge_band(edge, &material)?);
                    }
                }
                EdgeRule::Existing => {
                    for band in panel.edge_banding() {
                        batch.edges.push(self.edge_band(band.edge(), &material)?);
                    }
                    for band in panel.corner_banding() {
                        batch.corners.push(self.corner_band(band.corner(), &material)?);
                    }
                    for band in panel.ring_banding() {
                        batch.rings.push(self.ring_band(band.segment(), &material)?);
                    }
                }
            }
            if !batch.is_empty() {
                batches.push(batch);
            }
        }
        if batches.is_empty() {
            return Err(invalid("the selector matches no segment to band".to_owned()));
        }
        Ok(batches)
    }

    fn edge_band(&self, edge: EdgeId, material: &BandingView) -> Result<EdgeBanding, CommandError> {
        EdgeBanding::new(edge, self.material, self.included_in_size, material.thickness, material.width)
            .map_err(|error| CommandError::Model(ProjectError::PanelDimension(error)))
    }

    fn corner_band(&self, corner: VertexId, material: &BandingView) -> Result<CornerBanding, CommandError> {
        CornerBanding::new(corner, self.material, self.included_in_size, material.thickness, material.width)
            .map_err(|error| CommandError::Model(ProjectError::PanelDimension(error)))
    }

    fn ring_band(&self, segment: ContourSegmentId, material: &BandingView) -> Result<RingBanding, CommandError> {
        RingBanding::new(segment, self.material, self.included_in_size, material.thickness, material.width)
            .map_err(|error| CommandError::Model(ProjectError::PanelDimension(error)))
    }
}

/// The `panel.edge_banding.set_many` command.
///
/// The bulk twin of `panel.edge_banding.set`: one selector, one catalogue band and one revision for
/// a whole matched panel set. Every panel is validated before any record is written, so a band
/// that would empty one panel's core refuses the whole command and writes nothing.
pub(crate) const EDGE_BANDING_SET_MANY: CommandSpec = CommandSpec::new::<PanelEdgeBandingSetMany>(
    EDGE_BANDING_SET_MANY_ID,
    EDGE_BANDING_SET_MANY_LABEL,
    edge_banding_set_many_enabled,
    edge_banding_set_many_run,
);

fn edge_banding_set_many_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelEdgeBandingSetMany::parse(params) else {
        return false;
    };
    let Ok(batches) = params.batches(session.project(), session.catalogue()) else {
        return false;
    };
    let project = session.project();
    project.validate_panel_banding_many(&batches).is_ok()
        && batches
            .iter()
            .all(|batch| class_allows(project, batch.panel, EDGE_BANDING_SET_MANY_ID, Operation::EdgeBand).is_ok())
}

fn edge_banding_set_many_run(
    project: &mut Project,
    deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = PanelEdgeBandingSetMany::parse(params)?;
    let batches = params.batches(project, deps.catalogue)?;
    for batch in &batches {
        class_allows(project, batch.panel, EDGE_BANDING_SET_MANY_ID, Operation::EdgeBand)?;
    }
    project.set_panel_banding_many(&batches)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the corner-banding command.
pub const CORNER_BANDING_SET_ID: &str = "panel.corner_banding.set";

/// User-facing label of the corner-banding command.
pub const CORNER_BANDING_SET_LABEL: Message = Message::CmdSetCornerBanding;

/// Parameters for `panel.corner_banding.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelCornerBandingSet {
    /// Id of the panel whose chamfer is banded.
    pub panel: Id,
    /// Chamfer corner to cover.
    pub corner: VertexId,
    /// Edge-banding material from the session catalogue.
    pub material: ItemId,
    /// Whether the banding thickness is taken out of the nominal size.
    pub included_in_size: bool,
}

impl PanelCornerBandingSet {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: CORNER_BANDING_SET_ID, message: error.to_string() })
    }

    fn band(&self, catalog: &Catalogue) -> Option<CornerBanding> {
        let material = catalog.banding(self.material)?;
        CornerBanding::new(self.corner, self.material, self.included_in_size, material.thickness, material.width).ok()
    }
}

/// The `panel.corner_banding.set` command.
pub(crate) const CORNER_BANDING_SET: CommandSpec = CommandSpec::new::<PanelCornerBandingSet>(
    CORNER_BANDING_SET_ID,
    CORNER_BANDING_SET_LABEL,
    corner_banding_set_enabled,
    corner_banding_set_run,
);

fn corner_banding_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelCornerBandingSet::parse(params) else {
        return false;
    };
    let Some(band) = params.band(session.catalogue()) else {
        return false;
    };
    class_allows(session.project(), params.panel, CORNER_BANDING_SET_ID, Operation::EdgeBand).is_ok()
        && session.project().validate_corner_banding(params.panel, band).is_ok()
}

fn corner_banding_set_run(
    project: &mut Project,
    deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = PanelCornerBandingSet::parse(params)?;
    class_allows(project, params.panel, CORNER_BANDING_SET_ID, Operation::EdgeBand)?;
    let Some(material) = deps.catalogue.banding(params.material) else {
        return Err(CommandError::UnknownMaterial { material: params.material });
    };
    let band =
        CornerBanding::new(params.corner, params.material, params.included_in_size, material.thickness, material.width)
            .map_err(|error| CommandError::Model(ProjectError::PanelDimension(error)))?;
    project.set_corner_banding(params.panel, band)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the corner-banding clear command.
pub const CORNER_BANDING_CLEAR_ID: &str = "panel.corner_banding.clear";

/// User-facing label of the corner-banding clear command.
pub const CORNER_BANDING_CLEAR_LABEL: Message = Message::CmdClearCornerBanding;

/// Parameters for `panel.corner_banding.clear`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelCornerBandingClear {
    /// Id of the panel whose corner is cleared.
    pub panel: Id,
    /// Chamfer corner to clear.
    pub corner: VertexId,
}

impl PanelCornerBandingClear {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone()).map_err(|error| CommandError::InvalidParams {
            command: CORNER_BANDING_CLEAR_ID,
            message: error.to_string(),
        })
    }
}

/// The `panel.corner_banding.clear` command.
pub(crate) const CORNER_BANDING_CLEAR: CommandSpec = CommandSpec::new::<PanelCornerBandingClear>(
    CORNER_BANDING_CLEAR_ID,
    CORNER_BANDING_CLEAR_LABEL,
    corner_banding_clear_enabled,
    corner_banding_clear_run,
);

fn corner_banding_clear_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelCornerBandingClear::parse(params) else {
        return false;
    };
    session.project().panel(params.panel).is_some_and(|panel| panel.corner_banding_at(params.corner).is_some())
}

fn corner_banding_clear_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = PanelCornerBandingClear::parse(params)?;
    project.clear_corner_banding(params.panel, params.corner)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the ring-banding command.
pub const RING_BANDING_SET_ID: &str = "panel.ring_banding.set";

/// User-facing label of the ring-banding command.
pub const RING_BANDING_SET_LABEL: Message = Message::CmdSetContourBanding;

/// Parameters for `panel.ring_banding.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelRingBandingSet {
    /// Id of the contour panel whose ring segment is banded.
    pub panel: Id,
    /// Stable id of the ring segment to cover.
    pub segment: ContourSegmentId,
    /// Edge-banding material from the session catalogue.
    pub material: ItemId,
    /// Whether the banding thickness is taken out of the nominal size.
    pub included_in_size: bool,
}

impl PanelRingBandingSet {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: RING_BANDING_SET_ID, message: error.to_string() })
    }

    fn band(&self, catalog: &Catalogue) -> Option<RingBanding> {
        let material = catalog.banding(self.material)?;
        RingBanding::new(self.segment, self.material, self.included_in_size, material.thickness, material.width).ok()
    }
}

/// The `panel.ring_banding.set` command.
pub(crate) const RING_BANDING_SET: CommandSpec = CommandSpec::new::<PanelRingBandingSet>(
    RING_BANDING_SET_ID,
    RING_BANDING_SET_LABEL,
    ring_banding_set_enabled,
    ring_banding_set_run,
);

fn ring_banding_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelRingBandingSet::parse(params) else {
        return false;
    };
    let Some(band) = params.band(session.catalogue()) else {
        return false;
    };
    class_allows(session.project(), params.panel, RING_BANDING_SET_ID, Operation::EdgeBand).is_ok()
        && session.project().validate_ring_banding(params.panel, band).is_ok()
}

fn ring_banding_set_run(
    project: &mut Project,
    deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = PanelRingBandingSet::parse(params)?;
    class_allows(project, params.panel, RING_BANDING_SET_ID, Operation::EdgeBand)?;
    let Some(material) = deps.catalogue.banding(params.material) else {
        return Err(CommandError::UnknownMaterial { material: params.material });
    };
    let band =
        RingBanding::new(params.segment, params.material, params.included_in_size, material.thickness, material.width)
            .map_err(|error| CommandError::Model(ProjectError::PanelDimension(error)))?;
    project.set_ring_banding(params.panel, band)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the ring-banding clear command.
pub const RING_BANDING_CLEAR_ID: &str = "panel.ring_banding.clear";

/// User-facing label of the ring-banding clear command.
pub const RING_BANDING_CLEAR_LABEL: Message = Message::CmdClearContourBanding;

/// Parameters for `panel.ring_banding.clear`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelRingBandingClear {
    /// Id of the contour panel whose ring segment is cleared.
    pub panel: Id,
    /// Stable id of the ring segment to clear.
    pub segment: ContourSegmentId,
}

impl PanelRingBandingClear {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: RING_BANDING_CLEAR_ID, message: error.to_string() })
    }
}

/// The `panel.ring_banding.clear` command.
pub(crate) const RING_BANDING_CLEAR: CommandSpec = CommandSpec::new::<PanelRingBandingClear>(
    RING_BANDING_CLEAR_ID,
    RING_BANDING_CLEAR_LABEL,
    ring_banding_clear_enabled,
    ring_banding_clear_run,
);

fn ring_banding_clear_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelRingBandingClear::parse(params) else {
        return false;
    };
    session.project().panel(params.panel).is_some_and(|panel| panel.ring_banding_at(params.segment).is_some())
}

fn ring_banding_clear_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = PanelRingBandingClear::parse(params)?;
    project.clear_ring_banding(params.panel, params.segment)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the corner-feature command.
pub const CORNER_SET_ID: &str = "panel.corner.set";

/// User-facing label of the corner-feature command.
pub const CORNER_SET_LABEL: Message = Message::CmdSetCornerFeature;

/// Parameters for `panel.corner.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelCornerSet {
    /// Id of the panel whose corner changes.
    pub panel: Id,
    /// Corner vertex to treat.
    pub corner: VertexId,
    /// Radius or chamfer dimensions.
    pub feature: CornerFeatureKind,
}

impl PanelCornerSet {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: CORNER_SET_ID, message: error.to_string() })
    }

    fn feature(&self) -> Result<CornerFeature, CommandError> {
        if !is_rect_corner(self.corner) {
            return Err(CommandError::InvalidParams {
                command: CORNER_SET_ID,
                message: format!("corner {} is outside the rectangular outline", self.corner),
            });
        }
        CornerFeature::new(self.corner, self.feature)
            .map_err(|error| CommandError::Model(ProjectError::PanelDimension(error)))
    }
}

/// The `panel.corner.set` command.
pub(crate) const CORNER_SET: CommandSpec =
    CommandSpec::new::<PanelCornerSet>(CORNER_SET_ID, CORNER_SET_LABEL, corner_set_enabled, corner_set_run);

fn corner_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelCornerSet::parse(params) else {
        return false;
    };
    let Ok(feature) = params.feature() else {
        return false;
    };
    class_allows(session.project(), params.panel, CORNER_SET_ID, Operation::Contour).is_ok()
        && session.project().validate_corner_feature(params.panel, feature).is_ok()
}

fn corner_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelCornerSet::parse(params)?;
    class_allows(project, params.panel, CORNER_SET_ID, Operation::Contour)?;
    project.set_corner_feature(params.panel, params.feature()?)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the corner-feature clear command.
pub const CORNER_CLEAR_ID: &str = "panel.corner.clear";

/// User-facing label of the corner-feature clear command.
pub const CORNER_CLEAR_LABEL: Message = Message::CmdClearCornerFeature;

/// Parameters for `panel.corner.clear`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelCornerClear {
    /// Id of the panel whose corner changes.
    pub panel: Id,
    /// Corner vertex to clear.
    pub corner: VertexId,
}

impl PanelCornerClear {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: CORNER_CLEAR_ID, message: error.to_string() })
    }
}

/// The `panel.corner.clear` command.
pub(crate) const CORNER_CLEAR: CommandSpec =
    CommandSpec::new::<PanelCornerClear>(CORNER_CLEAR_ID, CORNER_CLEAR_LABEL, corner_clear_enabled, corner_clear_run);

fn corner_clear_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelCornerClear::parse(params) else {
        return false;
    };
    session.project().panel(params.panel).is_some_and(|panel| panel.corner_feature(params.corner).is_some())
}

fn corner_clear_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelCornerClear::parse(params)?;
    project.clear_corner_feature(params.panel, params.corner)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the edge-bow command.
pub const BOW_SET_ID: &str = "panel.bow.set";

/// User-facing label of the edge-bow command.
pub const BOW_SET_LABEL: Message = Message::CmdSetEdgeBow;

/// Parameters for `panel.bow.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelBowSet {
    /// Id of the panel whose edge changes.
    pub panel: Id,
    /// Edge to bow.
    pub edge: EdgeId,
    /// Signed sagitta in micrometres: positive outward, negative inward.
    pub sagitta: Length,
}

impl PanelBowSet {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: BOW_SET_ID, message: error.to_string() })
    }

    fn bow(&self) -> Result<EdgeBow, CommandError> {
        if !is_rect_edge(self.edge) {
            return Err(CommandError::InvalidParams {
                command: BOW_SET_ID,
                message: format!("edge {} is outside the rectangular outline", self.edge),
            });
        }
        EdgeBow::new(self.edge, self.sagitta).map_err(|error| CommandError::Model(ProjectError::PanelDimension(error)))
    }
}

/// The `panel.bow.set` command.
pub(crate) const BOW_SET: CommandSpec =
    CommandSpec::new::<PanelBowSet>(BOW_SET_ID, BOW_SET_LABEL, bow_set_enabled, bow_set_run);

fn bow_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelBowSet::parse(params) else {
        return false;
    };
    let Ok(bow) = params.bow() else {
        return false;
    };
    class_allows(session.project(), params.panel, BOW_SET_ID, Operation::Contour).is_ok()
        && session.project().validate_edge_bow(params.panel, bow).is_ok()
}

fn bow_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelBowSet::parse(params)?;
    class_allows(project, params.panel, BOW_SET_ID, Operation::Contour)?;
    project.set_edge_bow(params.panel, params.bow()?)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the edge-bow clear command.
pub const BOW_CLEAR_ID: &str = "panel.bow.clear";

/// User-facing label of the edge-bow clear command.
pub const BOW_CLEAR_LABEL: Message = Message::CmdClearEdgeBow;

/// Parameters for `panel.bow.clear`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelBowClear {
    /// Id of the panel whose edge changes.
    pub panel: Id,
    /// Edge to clear.
    pub edge: EdgeId,
}

impl PanelBowClear {
    fn parse(params: &Value) -> Result<Self, CommandError> {
        serde_json::from_value(params.clone())
            .map_err(|error| CommandError::InvalidParams { command: BOW_CLEAR_ID, message: error.to_string() })
    }
}

/// The `panel.bow.clear` command.
pub(crate) const BOW_CLEAR: CommandSpec =
    CommandSpec::new::<PanelBowClear>(BOW_CLEAR_ID, BOW_CLEAR_LABEL, bow_clear_enabled, bow_clear_run);

fn bow_clear_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = PanelBowClear::parse(params) else {
        return false;
    };
    session.project().panel(params.panel).is_some_and(|panel| panel.edge_bow(params.edge).is_some())
}

fn bow_clear_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = PanelBowClear::parse(params)?;
    project.clear_edge_bow(params.panel, params.edge)?;
    Ok(CommandOutcome::changed())
}

fn is_rect_corner(corner: VertexId) -> bool {
    (1..=4).contains(&corner.get())
}

fn is_rect_edge(edge: EdgeId) -> bool {
    (1..=4).contains(&edge.get())
}

/// The class gate of one trim change: the class states which machining it admits.
///
/// Only the set commands ask; clearing a trim is always allowed, because taking a band off never
/// contradicts the class and a hostile file may hold a trim the row no longer admits.
fn class_allows(project: &Project, panel: Id, command: &'static str, operation: Operation) -> Result<(), CommandError> {
    NodeRules::of(project, panel).allow_operation(operation).map_err(|refusal| CommandError::class(command, refusal))
}
