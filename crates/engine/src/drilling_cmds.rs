//! Commands that author a drilling segment, and the sentences that refuse one.
//!
//! A segment is placed by hand — the person clicks where the bore starts and where it points — and
//! the card edits the two bores ([`DrillingSegment`], ADR 0272). This module is the gate between the
//! gesture and the document: it measures the panels the axis crosses before it stores anything, so a
//! segment that would drill nothing is a sentence instead of an invisible node.
//!
//! Two refusals live here and nowhere else, because they need geometry the model does not resolve:
//!
//! - **an axis that crosses no panel** names the segment, since a bore in the air is nothing a shop
//!   can make;
//! - **a blind bore deeper than the material it is aimed at** names both numbers, because the panel
//!   it would leave behind is not the one the person clicked on.
//!
//! What is *not* refused: a stored segment whose panels have since moved away. That is a document the
//! person edited, and the card reports it (`crates/engine/src/inspect.rs`) rather than deleting work.

use catalog::Catalogue;
use geom::DVec3;
use model::{AxisPanel, BlankId, Bore, BoreDepth, DrillingAt, DrillingSpec, Id, Placement, Project};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use units::Length;

use crate::commands::{CommandError, CommandOutcome, CommandSpec, Deps};
use crate::node_cmds::{parse, validate_name};
use crate::resolve::panel_geometry;
use crate::session::Session;
use text::Message;

/// Stable id of the drilling creation command.
pub const DRILLING_CREATE_ID: &str = "drilling.create";

/// User-facing label of the drilling creation command.
pub const DRILLING_CREATE_LABEL: Message = Message::CmdCreateDrilling;

/// Parameters for `drilling.create`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrillingCreate {
    /// Id of the container that receives the new segment.
    pub parent: Id,
    /// User-visible name; it must contain a non-whitespace character.
    pub name: String,
    /// The segment's frame: its origin is the start both bores are measured from and its `+Z` is the
    /// axis.
    pub placement: Placement,
    /// The response bore: the first panel behind the start receives it, when it is wanted.
    #[serde(default)]
    pub near: Option<Bore>,
    /// The main bore: the first panel the axis meets ahead of the start receives it, when it is
    /// wanted.
    #[serde(default)]
    pub far: Option<Bore>,
    /// How long the line is drawn, in millimetres from the position point.
    pub length: Length,
    /// Whether the machining is applied; a line with this off exists and drills nothing.
    ///
    /// A new line drills by default, because the card's numbers are the drilling a maker just named;
    /// a caller that authors the line first and the machining later says so here.
    #[serde(default = "drilled_by_default")]
    pub drilled: bool,
    /// Whether the line is measured against the document before it is stored.
    ///
    /// A line drawn by hand is measured: an axis that crosses no panel, and a blind bore deeper than
    /// the material it enters, are refusals because the person clicked a place and got it wrong. A
    /// line read from another program's file is that file's own statement — it may stand in a
    /// hardware document that holds no board at all, and the board it drills may stand later in the
    /// file than the line — so an importer says that it is not measured and the document derives
    /// whatever the line actually crosses (I4).
    #[serde(default = "measured_by_default")]
    pub measure: bool,
}

/// A line a caller authors without saying otherwise drills.
fn drilled_by_default() -> bool {
    true
}

/// A line a caller authors without saying otherwise is measured.
fn measured_by_default() -> bool {
    true
}

/// The `drilling.create` command.
pub(crate) const DRILLING_CREATE: CommandSpec = CommandSpec::new::<DrillingCreate>(
    DRILLING_CREATE_ID,
    DRILLING_CREATE_LABEL,
    drilling_create_enabled,
    drilling_create_run,
);

fn drilling_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<DrillingCreate>(params, DRILLING_CREATE_ID) else {
        return false;
    };
    session.project().is_container(params.parent)
        && !params.name.trim().is_empty()
        && has_a_bore(params.near, params.far)
}

fn drilling_create_run(project: &mut Project, deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<DrillingCreate>(params, DRILLING_CREATE_ID)?;
    validate_name(&params.name, DRILLING_CREATE_ID)?;
    if !has_a_bore(params.near, params.far) {
        return Err(CommandError::InvalidParams {
            command: DRILLING_CREATE_ID,
            message: "a drilling needs at least one bore".to_owned(),
        });
    }
    // A line whose machining is off is not measured: it is a segment the maker keeps, and it may well
    // point at nothing until the piece is settled. A line a file states is not measured either: the
    // file is the authority for its own numbers (I4).
    if params.drilled && params.measure {
        measure(project, deps, &params.name, params.placement, params.near, params.far, DRILLING_CREATE_ID)?;
    }
    let spec = DrillingSpec::new(params.near, params.far, params.length, params.drilled)
        .map_err(|error| CommandError::InvalidParams { command: DRILLING_CREATE_ID, message: error.to_string() })?;
    let id = project.add_drilling(params.parent, params.name, params.placement, spec)?;
    Ok(CommandOutcome::created(id))
}

/// Stable id of the drilling replacement command.
pub const DRILLING_REPLACE_ID: &str = "drilling.replace";

/// User-facing label of the drilling replacement command.
pub const DRILLING_REPLACE_LABEL: Message = Message::CmdReplaceDrilling;

/// Parameters for `drilling.replace`.
///
/// The author draws the segment again and edits the card, and both are one entry: a moved axis and new
/// numbers describe one drilling, not two changes a person has to undo separately.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrillingReplace {
    /// The segment the author edits.
    pub segment: Id,
    /// Its frame: the origin is the start both bores are measured from and `+Z` is the axis.
    pub placement: Placement,
    /// The response bore: the first panel behind the start receives it, when it is wanted.
    #[serde(default)]
    pub near: Option<Bore>,
    /// The bore the second panel the axis crosses receives, when it is wanted.
    #[serde(default)]
    pub far: Option<Bore>,
    /// How long the line is drawn, in millimetres from the position point.
    pub length: Length,
}

/// The `drilling.replace` command.
pub(crate) const DRILLING_REPLACE: CommandSpec = CommandSpec::new::<DrillingReplace>(
    DRILLING_REPLACE_ID,
    DRILLING_REPLACE_LABEL,
    drilling_replace_enabled,
    drilling_replace_run,
);

fn drilling_replace_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<DrillingReplace>(params, DRILLING_REPLACE_ID) else {
        return false;
    };
    let project = session.project();
    project.drilling(params.segment).is_some() && has_a_bore(params.near, params.far)
}

fn drilling_replace_run(
    project: &mut Project,
    deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<DrillingReplace>(params, DRILLING_REPLACE_ID)?;
    let Some(segment) = project.drilling(params.segment) else {
        return Err(CommandError::InvalidParams {
            command: DRILLING_REPLACE_ID,
            message: format!("node {} is not a drilling segment", params.segment.get()),
        });
    };
    if !has_a_bore(params.near, params.far) {
        return Err(CommandError::InvalidParams {
            command: DRILLING_REPLACE_ID,
            message: "a drilling needs at least one bore".to_owned(),
        });
    }
    let name = segment.name().to_owned();
    // The blank is the numbers' provenance: editing a bore means the numbers are the author's now,
    // while moving the axis leaves them the blank's (O38).
    let blank =
        (segment.near() == params.near && segment.far() == params.far).then(|| segment.blank().cloned()).flatten();
    // The machining is measured only while it is applied: a line the maker removed drills nothing and
    // must be editable without a panel under it.
    if segment.drilled() {
        measure(project, deps, &name, params.placement, params.near, params.far, DRILLING_REPLACE_ID)?;
    }
    let spec = DrillingSpec::new(params.near, params.far, params.length, segment.drilled())
        .map_err(|error| CommandError::InvalidParams { command: DRILLING_REPLACE_ID, message: error.to_string() })?;
    project.replace_drilling(params.segment, params.placement, spec, blank)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the command that drills a segment with one of the workshop's blanks.
pub const DRILLING_BLANK_APPLY_ID: &str = "drilling.blank.apply";

/// User-facing label of the blank command.
pub const DRILLING_BLANK_APPLY_LABEL: Message = Message::CmdApplyBlank;

/// Parameters for `drilling.blank.apply`.
///
/// The command reads the blank out of the session's profile rather than trusting numbers a surface
/// resolved, so the bores a segment stores are always the bores the workshop's standards name
/// (O38).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrillingBlankApply {
    /// The segment that receives the blank's numbers.
    pub segment: Id,
    /// The factory's label of the blank to drill by.
    pub blank: BlankId,
}

/// The `drilling.blank.apply` command.
pub(crate) const DRILLING_BLANK_APPLY: CommandSpec = CommandSpec::new::<DrillingBlankApply>(
    DRILLING_BLANK_APPLY_ID,
    DRILLING_BLANK_APPLY_LABEL,
    drilling_blank_apply_enabled,
    drilling_blank_apply_run,
);

fn drilling_blank_apply_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<DrillingBlankApply>(params, DRILLING_BLANK_APPLY_ID) else {
        return false;
    };
    session.project().drilling(params.segment).is_some() && session.profile().blank(&params.blank).is_some()
}

fn drilling_blank_apply_run(
    project: &mut Project,
    deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<DrillingBlankApply>(params, DRILLING_BLANK_APPLY_ID)?;
    let Some(segment) = project.drilling(params.segment) else {
        return Err(CommandError::InvalidParams {
            command: DRILLING_BLANK_APPLY_ID,
            message: format!("node {} is not a drilling segment", params.segment.get()),
        });
    };
    let name = segment.name().to_owned();
    let placement = segment.placement();
    let Some(blank) = deps.profile.blank(&params.blank) else {
        return Err(CommandError::UnknownBlank { command: DRILLING_BLANK_APPLY_ID, blank: params.blank.to_string() });
    };
    let (near, far) = blank.bores().map_err(|error| CommandError::InvalidParams {
        command: DRILLING_BLANK_APPLY_ID,
        message: error.to_string(),
    })?;
    if segment.drilled() {
        measure(project, deps, &name, placement, near, far, DRILLING_BLANK_APPLY_ID)?;
    }
    let spec = DrillingSpec::new(near, far, segment.length(), segment.drilled()).map_err(|error| {
        CommandError::InvalidParams { command: DRILLING_BLANK_APPLY_ID, message: error.to_string() }
    })?;
    project.replace_drilling(params.segment, placement, spec, Some(params.blank))?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the command that applies the machining of the lines a person selected.
pub const DRILLING_APPLY_ID: &str = "drilling.apply";

/// User-facing label of the apply command.
pub const DRILLING_APPLY_LABEL: Message = Message::CmdApplyDrilling;

/// Stable id of the command that removes the machining and leaves the lines.
pub const DRILLING_REMOVE_ID: &str = "drilling.remove";

/// User-facing label of the remove command.
pub const DRILLING_REMOVE_LABEL: Message = Message::CmdRemoveDrilling;

/// Parameters for `drilling.apply` and `drilling.remove`.
///
/// The set is the caller's: a surface passes the selected lines, or every line of the open product
/// when nothing is selected. The command walks ids and acts on the segments among them, so a
/// selection that mixes panels and lines acts on its lines and says nothing about the rest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrillingDrill {
    /// The nodes to apply or remove the machining of; a node that is no segment is skipped.
    pub segments: Vec<Id>,
}

/// The `drilling.apply` command.
pub(crate) const DRILLING_APPLY: CommandSpec = CommandSpec::new::<DrillingDrill>(
    DRILLING_APPLY_ID,
    DRILLING_APPLY_LABEL,
    drilling_apply_enabled,
    drilling_apply_run,
);

/// The `drilling.remove` command.
pub(crate) const DRILLING_REMOVE: CommandSpec = CommandSpec::new::<DrillingDrill>(
    DRILLING_REMOVE_ID,
    DRILLING_REMOVE_LABEL,
    drilling_apply_enabled,
    drilling_remove_run,
);

fn drilling_apply_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<DrillingDrill>(params, DRILLING_APPLY_ID) else {
        return false;
    };
    let project = session.project();
    params.segments.iter().any(|id| project.drilling(*id).is_some())
}

fn drilling_apply_run(project: &mut Project, deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    drill(project, deps, params, true, DRILLING_APPLY_ID)
}

fn drilling_remove_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<DrillingDrill>(params, DRILLING_REMOVE_ID)?;
    project.drill_drillings(&params.segments, false)?;
    Ok(CommandOutcome::changed())
}

/// Applies the machining of the segments, measuring every one of them first.
///
/// A line that would drill nothing is refused by name and nothing moves, so «Сверлить» is one answer
/// and not a half-applied document; removing the machining never measures, because it asks the panels
/// for nothing.
fn drill(
    project: &mut Project,
    deps: &Deps<'_>,
    params: &Value,
    drilled: bool,
    command: &'static str,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<DrillingDrill>(params, command)?;
    for id in &params.segments {
        let Some(segment) = project.drilling(*id) else {
            continue;
        };
        if segment.drilled() == drilled {
            continue;
        }
        let name = segment.name().to_owned();
        let placement = segment.placement();
        if drilled {
            measure(project, deps, &name, placement, segment.near(), segment.far(), command)?;
        }
    }
    project.drill_drillings(&params.segments, drilled)?;
    Ok(CommandOutcome::changed())
}

/// Whether one of the two bores is there at all.
fn has_a_bore(near: Option<Bore>, far: Option<Bore>) -> bool {
    near.is_some() || far.is_some()
}

/// Measures the panels the axis crosses and refuses a segment that would drill nothing, or a bore
/// deeper than the material it is aimed at.
///
/// The panels are ordered by their world boxes along the axis, exactly as the derivation orders them,
/// and each one's material is measured with the same clipping a hardware bore takes.
fn measure(
    project: &Project,
    deps: &Deps<'_>,
    name: &str,
    placement: Placement,
    near: Option<Bore>,
    far: Option<Bore>,
    command: &'static str,
) -> Result<Vec<AxisPanel>, CommandError> {
    let origin = placement.translation();
    let axis = placement.transform_vector(DVec3::Z);
    let mut resolve = |id: Id| panel_geometry(project, deps.catalogue, id).ok();
    // The two bores run in opposite directions from one start: the main forwards along the line and
    // the response backwards, so each is measured on its own ray (U131).
    let forward = project.axis_panels(origin, axis, &mut resolve)?;
    let backward = project.axis_panels(origin, -axis, &mut resolve)?;
    if let Some(bore) = far {
        let Some(panel) = forward.first() else {
            return Err(CommandError::AxisMissesEveryPanel { command, name: name.to_owned(), bore: "main" });
        };
        check_depth(command, name, panel, bore)?;
    }
    if let Some(bore) = near {
        let Some(panel) = backward.first() else {
            return Err(CommandError::AxisMissesEveryPanel { command, name: name.to_owned(), bore: "response" });
        };
        check_depth(command, name, panel, bore)?;
    }
    Ok(forward.into_iter().chain(backward).collect())
}

/// One hole a segment produces in one panel: the row the inspector lists for it.
///
/// The numbers are the derivation's own, not the segment's fields: a bore is clipped to the material
/// it meets, so a through bore carries the thickness of the panel it crosses and a blind one the
/// depth it was authored with (ADR 0150, ADR 0272).
#[derive(Clone, Debug, PartialEq)]
pub struct DrilledHole {
    panel: Id,
    name: String,
    diameter: Length,
    depth: Length,
    through: bool,
    start_mm: f64,
    forward: bool,
}

impl DrilledHole {
    /// The panel the bore crosses.
    pub const fn panel(&self) -> Id {
        self.panel
    }

    /// The panel's stored name, which the inspector row prints.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The bore's diameter.
    pub const fn diameter(&self) -> Length {
        self.diameter
    }

    /// How far the bore travels from the material it enters.
    pub const fn depth(&self) -> Length {
        self.depth
    }

    /// Whether the bore leaves the material it crosses.
    pub const fn is_through(&self) -> bool {
        self.through
    }

    /// How far from the line's start the material the bore enters begins, in millimetres.
    ///
    /// The distance is measured along the bore's own direction, so the start may stand in the air — a
    /// fastener's line hangs above the board it drills — and the picture draws the bore from here and
    /// never from the axis' own zero.
    pub const fn start_mm(&self) -> f64 {
        self.start_mm
    }

    /// Whether the bore runs forward along the line: the main one does, the response runs backwards.
    pub const fn is_forward(&self) -> bool {
        self.forward
    }
}

/// The holes one segment produces, in the order its axis crosses the panels.
///
/// This is what the inspector lists after a segment exists, and it comes from the same derivation the
/// panel receives ([`Project::holes`]), so the list and the geometry cannot disagree: the main bore
/// runs forward into the first panel the axis meets and the response backwards into the first panel
/// behind the start, exactly as the command measured them, and the list prints the main one first as
/// a shop reads a card. A segment whose panels have moved away since answers fewer rows or none; that
/// is a document the person edited, not an error.
pub fn drilled_holes(project: &Project, catalogue: &Catalogue, segment: Id) -> Vec<DrilledHole> {
    let Some(at) = project.drillings().into_iter().find(|at| at.id() == segment) else {
        return Vec::new();
    };
    drilled_holes_of(project, catalogue, at)
}

/// The holes one line of drilling produces, wherever the line came from.
///
/// A segment of the document is one source; a panel's fastener row is another, because the record's
/// rule places the fasteners and its model's line drills them (U134). Both are the same kind of line
/// once it is in the scene's frame, so both are listed the same way.
pub fn drilled_holes_of(project: &Project, catalogue: &Catalogue, at: DrillingAt) -> Vec<DrilledHole> {
    let mut resolve = |id: Id| panel_geometry(project, catalogue, id).ok();
    let (Ok(forward), Ok(backward)) = (
        project.axis_panels(at.origin(), at.axis(), &mut resolve),
        project.axis_panels(at.origin(), -at.axis(), &mut resolve),
    ) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    // The main bore runs forward and the response backwards, and the list names the main one first,
    // the way a shop reads a card (U131).
    for (panel, bore, forward) in [(forward.first(), at.far(), true), (backward.first(), at.near(), false)] {
        let (Some(panel), Some(bore)) = (panel, bore) else {
            continue;
        };
        let Some(geometry) = panel_geometry(project, catalogue, panel.panel()).ok() else {
            continue;
        };
        // A line of the document is already in the derivation; a fastener line a panel's row places
        // is not, so it is handed in as the one extra line (U134).
        let extra = if project.drilling(at.id()).is_some() { Vec::new() } else { vec![at] };
        let Ok(derived) = project.holes_with(panel.panel(), &geometry, &extra) else {
            continue;
        };
        // The hole this segment makes: a hardware drilling that crosses the same panel names itself
        // as the source, so the list never borrows another object's bore.
        let Some(hole) = derived.holes().iter().copied().find(|hole| hole.source() == at.id()) else {
            continue;
        };
        found.push(DrilledHole {
            panel: panel.panel(),
            name: panel.name().to_owned(),
            diameter: hole.diameter(),
            depth: hole.depth(),
            through: bore.depth().is_through(),
            start_mm: panel.distance_mm(),
            forward,
        });
    }
    found
}

/// Refuses a bore on an axis that only grazes a panel, or a blind bore deeper than the material the
/// panel holds where the axis meets it.
///
/// The graze comes first: a ray lying in a face's plane drills nothing at all, whatever depth the
/// card names, and the sentence has to say which panel it runs along (X148).
fn check_depth(command: &'static str, name: &str, panel: &AxisPanel, bore: Bore) -> Result<(), CommandError> {
    if panel.grazes() {
        return Err(CommandError::AxisLiesInAFace { command, name: name.to_owned(), panel: panel.name().to_owned() });
    }
    let BoreDepth::Blind(depth) = bore.depth() else {
        return Ok(());
    };
    if depth.micrometres() > panel.material().micrometres() {
        return Err(CommandError::DepthBeyondStack {
            command,
            depth,
            stack: panel.material(),
            panel: panel.name().to_owned(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use geom::DQuat;
    use model::{Blank, BlankBore, Container, ItemId, Panel, PanelNominalSize, WorkshopProfile};
    use testkit::{millimetres, sample_catalog};

    use super::*;
    use crate::session::Session;

    /// Two boards stacked on `Z` with a 2 mm gap: the shelf `0..16` and the cover `18..36`.
    fn stacked() -> (Session, Id, Id) {
        let size = PanelNominalSize::new(millimetres(700), millimetres(500)).expect("a valid size");
        let shelf = Panel::new(Id::new(2).expect("id"), "Shelf", size, None, millimetres(16), Placement::IDENTITY)
            .expect("a shelf");
        let cover_at = Placement::new(DVec3::new(0.0, 0.0, 18.0), DQuat::IDENTITY).expect("a placed cover");
        let cover =
            Panel::new(Id::new(5).expect("id"), "Cover", size, None, millimetres(18), cover_at).expect("a cover");
        let root =
            Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, vec![shelf.into(), cover.into()]);
        let project = Project::new(root).expect("a project");
        let session = Session::with_directory(project, sample_catalog());
        (session, Id::new(2).expect("shelf"), Id::new(5).expect("cover"))
    }

    /// The segment's mouth five millimetres under the shelf, pointing up through both boards.
    fn from_below() -> Placement {
        Placement::new(DVec3::new(100.0, 100.0, -5.0), DQuat::IDENTITY).expect("a placed segment")
    }

    /// A line's start in the gap between the boards, facing `+Z`.
    ///
    /// The main bore runs forward from here into the cover and the response backward into the shelf,
    /// which is the one start that drills both boards of the fixture (U131).
    fn in_the_gap() -> Placement {
        Placement::new(DVec3::new(100.0, 100.0, 17.0), DQuat::IDENTITY).expect("a placed segment")
    }

    /// A line whose mouth is on the shelf's top face, its axis along it and `tilt` into the material.
    ///
    /// `+Z` is turned to `+X`, so the ray runs in the plane of the face at `z = 16`; a positive `tilt`
    /// leans it down into the 16 mm shelf, which is the same gesture one degree inside the board.
    fn along_the_face(tilt: f64) -> Placement {
        let turn = DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2 + tilt);
        Placement::new(DVec3::new(100.0, 100.0, 16.0), turn).expect("a placed segment")
    }

    fn blind(diameter: i64, depth: i64) -> Bore {
        Bore::new(millimetres(diameter), BoreDepth::Blind(millimetres(depth))).expect("a blind bore")
    }

    fn create(session: &Session, placement: Placement, near: Option<Bore>, far: Option<Bore>) -> Value {
        serde_json::to_value(DrillingCreate {
            parent: session.project().root().id(),
            name: "Drilling".to_owned(),
            placement,
            near,
            far,
            length: millimetres(30),
            drilled: true,
            measure: true,
        })
        .expect("params serialize")
    }

    #[test]
    fn a_segment_is_stored_in_one_revision_and_its_two_panels_derive_a_hole_each() {
        let (mut session, shelf, cover) = stacked();
        let id = session
            .dispatch(
                DRILLING_CREATE_ID,
                &create(
                    &session,
                    in_the_gap(),
                    Some(blind(8, 10)),
                    Some(Bore::through(millimetres(5)).expect("a through bore")),
                ),
            )
            .expect("create the segment")
            .created_id()
            .expect("a segment id");
        assert_eq!(session.project().revision().get(), 1, "one revision");
        assert_eq!(session.project().drilling(id).expect("the segment").name(), "Drilling");
        assert!(session.can_undo());

        for (panel, diameter, through) in [(shelf, 8, false), (cover, 5, true)] {
            let geometry = panel_geometry(session.project(), session.catalogue(), panel).expect("the panel's geometry");
            let holes = session.project().holes(panel, &geometry).expect("the holes");
            assert_eq!(holes.holes().len(), 1, "one bore per panel");
            assert_eq!(holes.holes()[0].diameter(), millimetres(diameter));
            assert_eq!(holes.holes()[0].is_through(), through);
        }
    }

    #[test]
    fn an_axis_that_crosses_no_panel_is_refused_by_name_and_writes_nothing() {
        let (mut session, _shelf, _cover) = stacked();
        let far_away = Placement::new(DVec3::new(5_000.0, 5_000.0, 40.0), DQuat::IDENTITY).expect("a segment");
        let error = session
            .dispatch(DRILLING_CREATE_ID, &create(&session, far_away, Some(blind(8, 10)), None))
            .expect_err("an axis in the air is refused");
        assert!(error.to_string().contains("Drilling"), "{error}");
        assert!(error.to_string().contains("crosses no panel"), "{error}");
        assert_eq!(session.project().revision().get(), 0, "nothing was written");
        assert!(!session.can_undo());
    }

    #[test]
    fn an_axis_that_lies_in_a_face_is_refused_by_name_and_a_degree_into_it_drills() {
        // X148: a mouth on the shelf's top face and a second place along that same face used to store
        // a segment that drilled 600 mm along the surface. The command refuses it and names the board;
        // the same axis tilted one degree into the material stores and drills the shelf.
        let (mut session, shelf, _cover) = stacked();
        let blind = Bore::new(millimetres(5), BoreDepth::Blind(millimetres(10))).expect("a blind bore");
        let graze = create(&session, along_the_face(0.0), None, Some(blind));
        let error = session.dispatch(DRILLING_CREATE_ID, &graze).expect_err("an axis in a face is refused");
        let sentence = error.to_string();
        assert!(sentence.contains("Shelf"), "the sentence names the board it runs along: {sentence}");
        assert!(sentence.contains("runs along the face"), "{sentence}");
        assert_eq!(session.project().revision().get(), 0, "nothing was written");
        assert!(!session.can_undo(), "and no undo entry");

        let tilted = create(&session, along_the_face(1.0_f64.to_radians()), None, Some(blind));
        let id = session
            .dispatch(DRILLING_CREATE_ID, &tilted)
            .expect("a degree into the material drills")
            .created_id()
            .expect("a segment id");
        let geometry = panel_geometry(session.project(), session.catalogue(), shelf).expect("the panel's geometry");
        let holes = session.project().holes(shelf, &geometry).expect("the holes");
        assert_eq!(holes.holes().len(), 1, "the shelf receives the bore");
        assert_eq!(holes.holes()[0].source(), id, "and names the line that made it");
    }

    #[test]
    fn a_bore_deeper_than_the_material_is_refused_naming_both_numbers() {
        let (mut session, _shelf, _cover) = stacked();
        let error = session
            .dispatch(DRILLING_CREATE_ID, &create(&session, from_below(), None, Some(blind(8, 40))))
            .expect_err("a bore deeper than the shelf is refused");
        let sentence = error.to_string();
        assert!(sentence.contains("40 mm"), "{sentence}");
        assert!(sentence.contains("16 mm"), "{sentence}");
        assert!(sentence.contains("Shelf"), "{sentence}");
        assert_eq!(session.project().revision().get(), 0);
    }

    #[test]
    fn a_main_bore_that_points_at_no_panel_is_refused_by_name() {
        let (mut session, _shelf, _cover) = stacked();
        // A start above both boards: the main bore runs forward into the air.
        let above = Placement::new(DVec3::new(100.0, 100.0, 60.0), DQuat::IDENTITY).expect("a placed segment");
        let error = session
            .dispatch(DRILLING_CREATE_ID, &create(&session, above, None, Some(blind(5, 8))))
            .expect_err("a main bore in the air is refused");
        assert!(error.to_string().contains("main bore"), "{error}");
        assert!(error.to_string().contains("crosses no panel"), "{error}");
    }

    #[test]
    fn removing_the_machining_leaves_the_line_and_applying_it_drills_again() {
        // The two buttons of the common panel: the line stays through both, and each press is one
        // undo entry (K3's «Сверловка изделия» / «Удалить сверловку»).
        let (mut session, shelf, _cover) = stacked();
        let id = session
            .dispatch(DRILLING_CREATE_ID, &create(&session, from_below(), None, Some(blind(8, 10))))
            .expect("create the segment")
            .created_id()
            .expect("a segment id");
        let holes = |session: &Session| {
            let geometry = panel_geometry(session.project(), session.catalogue(), shelf).expect("the geometry");
            session.project().holes(shelf, &geometry).expect("the holes").holes().len()
        };
        assert_eq!(holes(&session), 1, "a drilled line makes its hole");

        let remove = serde_json::to_value(DrillingDrill { segments: vec![id] }).expect("params");
        let before = session.project().revision();
        session.dispatch(DRILLING_REMOVE_ID, &remove).expect("the machining is removed");
        assert_eq!(session.project().revision(), before.checked_next().expect("revision"), "one entry");
        assert_eq!(holes(&session), 0, "the panel receives nothing");
        let line = session.project().drilling(id).expect("the line stays");
        assert!(!line.drilled(), "and says so");
        assert_eq!(line.far().map(Bore::diameter), Some(millimetres(8)), "its numbers stay on the card");

        session.undo().expect("one undo puts the machining back");
        assert_eq!(holes(&session), 1, "the hole is back with the line");

        session.dispatch(DRILLING_REMOVE_ID, &remove).expect("removed again");
        let apply = serde_json::to_value(DrillingDrill { segments: vec![id] }).expect("params");
        session.dispatch(DRILLING_APPLY_ID, &apply).expect("the machining is applied");
        assert_eq!(holes(&session), 1, "and drills again");
        assert!(session.project().drilling(id).expect("the line").drilled());
    }

    #[test]
    fn a_line_authored_with_its_machining_off_is_not_measured_and_stores() {
        // A line may point at nothing until the piece is settled: the maker draws it, and «Сверлить»
        // is what refuses an axis that crosses no panel.
        let (mut session, _shelf, _cover) = stacked();
        let far_away = Placement::new(DVec3::new(5_000.0, 5_000.0, 40.0), DQuat::IDENTITY).expect("a segment");
        let mut params = create(&session, far_away, Some(blind(8, 10)), None);
        params["drilled"] = Value::Bool(false);
        let id = session
            .dispatch(DRILLING_CREATE_ID, &params)
            .expect("a line in the air stores while its machining is off")
            .created_id()
            .expect("a segment id");
        assert!(!session.project().drilling(id).expect("the line").drilled());

        let apply = serde_json::to_value(DrillingDrill { segments: vec![id] }).expect("params");
        let error = session.dispatch(DRILLING_APPLY_ID, &apply).expect_err("applying it is refused");
        assert!(error.to_string().contains("crosses no panel"), "{error}");
        assert!(!session.project().drilling(id).expect("the line").drilled(), "and nothing moved");
    }

    #[test]
    fn a_moved_axis_and_new_numbers_are_one_entry_and_undo_restores_the_mouth() {
        let (mut session, _shelf, _cover) = stacked();
        let id = session
            .dispatch(DRILLING_CREATE_ID, &create(&session, from_below(), None, Some(blind(8, 10))))
            .expect("create the segment")
            .created_id()
            .expect("a segment id");
        let moved = Placement::new(DVec3::new(300.0, 200.0, -5.0), DQuat::IDENTITY).expect("a moved segment");
        let params = serde_json::to_value(DrillingReplace {
            segment: id,
            placement: moved,
            near: None,
            far: Some(blind(5, 8)),
            length: millimetres(30),
        })
        .expect("params serialize");
        session.dispatch(DRILLING_REPLACE_ID, &params).expect("replace the segment");
        let segment = session.project().drilling(id).expect("the segment");
        assert_eq!(segment.placement().translation(), DVec3::new(300.0, 200.0, -5.0));
        assert_eq!(segment.far().map(Bore::diameter), Some(millimetres(5)));

        session.undo().expect("one undo restores the mouth");
        let segment = session.project().drilling(id).expect("the segment");
        assert_eq!(segment.placement().translation(), DVec3::new(100.0, 100.0, -5.0));
        assert_eq!(segment.far().map(Bore::diameter), Some(millimetres(8)));
    }

    #[test]
    fn the_report_lists_one_hole_per_panel_in_the_order_the_axis_crosses_them() {
        // The inspector's list is the derivation's own answer, so it names the panels a segment
        // drills in the order the axis meets them and the depth each bore really travels.
        let (mut session, shelf, cover) = stacked();
        let id = session
            .dispatch(
                DRILLING_CREATE_ID,
                &create(
                    &session,
                    in_the_gap(),
                    Some(blind(8, 10)),
                    Some(Bore::through(millimetres(5)).expect("a through bore")),
                ),
            )
            .expect("create the segment")
            .created_id()
            .expect("a segment id");
        let holes = drilled_holes(session.project(), session.catalogue(), id);
        assert_eq!(holes.len(), 2, "two panels, two holes");
        // The main bore is the one the line runs forward into, so the list names it first.
        assert_eq!(holes[0].panel(), cover);
        assert_eq!(holes[0].name(), "Cover");
        assert_eq!(holes[0].diameter(), millimetres(5));
        assert_eq!(holes[0].depth(), millimetres(18), "a through bore takes the crossed panel's thickness");
        assert!(holes[0].is_through());
        assert!(holes[0].is_forward(), "and it runs forward along the line");
        assert_eq!(holes[1].panel(), shelf);
        assert_eq!(holes[1].diameter(), millimetres(8));
        assert_eq!(holes[1].depth(), millimetres(10), "a blind bore keeps its number");
        assert!(!holes[1].is_through());
        assert!(!holes[1].is_forward(), "the response bore runs backwards");
        assert!(drilled_holes(session.project(), session.catalogue(), Id::new(99).expect("id")).is_empty());
    }

    /// A profile holding the one blank these tests drill by: `Ø7` through the first panel.
    fn profile_with_a_blank() -> WorkshopProfile {
        WorkshopProfile {
            blanks: vec![Blank {
                label: BlankId::new("Наколка"),
                tool: ItemId::new(1, 202).expect("a drill"),
                tool_diameter: millimetres(7),
                near: Some(BlankBore { diameter: millimetres(7), depth: BoreDepth::Through }),
                far: None,
            }],
            ..WorkshopProfile::default()
        }
    }

    /// The parameters that apply the profile's one blank to `segment`.
    fn apply(segment: Id) -> Value {
        serde_json::to_value(DrillingBlankApply { segment, blank: BlankId::new("Наколка") }).expect("params serialize")
    }

    #[test]
    fn choosing_a_blank_writes_its_numbers_and_its_label_as_one_entry() {
        let (mut session, shelf, _cover) = stacked();
        let id = session
            .dispatch(DRILLING_CREATE_ID, &create(&session, in_the_gap(), None, Some(blind(8, 10))))
            .expect("create the segment")
            .created_id()
            .expect("a segment id");
        session.set_profile(profile_with_a_blank());
        let revision = session.project().revision();
        session.dispatch(DRILLING_BLANK_APPLY_ID, &apply(id)).expect("the blank applies");
        assert_eq!(session.project().revision(), revision.checked_next().expect("revision"), "one revision");

        let segment = session.project().drilling(id).expect("the segment");
        assert_eq!(segment.blank().map(BlankId::as_str), Some("Наколка"), "the segment carries the reference");
        assert_eq!(segment.near().map(Bore::diameter), Some(millimetres(7)), "the blank's diameter");
        assert!(segment.near().is_some_and(|bore| bore.depth().is_through()), "and its through flag");
        assert!(segment.far().is_none(), "the blank states one bore");

        let geometry = panel_geometry(session.project(), session.catalogue(), shelf).expect("the panel's geometry");
        let holes = session.project().holes(shelf, &geometry).expect("the holes");
        assert_eq!(holes.holes().len(), 1, "the shelf derives the blank's one hole");
        assert_eq!(holes.holes()[0].diameter(), millimetres(7));
        assert!(holes.holes()[0].is_through());

        session.undo().expect("one undo takes the blank back");
        let segment = session.project().drilling(id).expect("the segment");
        assert_eq!(segment.blank(), None, "the reference is gone with the numbers it came with");
        assert_eq!(segment.far().map(Bore::diameter), Some(millimetres(8)), "and the typed number is back");
    }

    #[test]
    fn a_blank_the_standards_lost_leaves_the_numbers_it_stored() {
        let (mut session, shelf, _cover) = stacked();
        let id = session
            .dispatch(DRILLING_CREATE_ID, &create(&session, in_the_gap(), None, Some(blind(8, 10))))
            .expect("create the segment")
            .created_id()
            .expect("a segment id");
        session.set_profile(profile_with_a_blank());
        session.dispatch(DRILLING_BLANK_APPLY_ID, &apply(id)).expect("the blank applies");
        // The standards move under the document: the blank is gone, the segment is not.
        session.set_profile(WorkshopProfile::default());
        let segment = session.project().drilling(id).expect("the segment");
        assert_eq!(segment.blank().map(BlankId::as_str), Some("Наколка"), "the label it was made by stays");
        let geometry = panel_geometry(session.project(), session.catalogue(), shelf).expect("the panel's geometry");
        let holes = session.project().holes(shelf, &geometry).expect("the holes");
        assert_eq!(holes.holes().len(), 1, "and the numbers it resolved still drill");
        assert_eq!(holes.holes()[0].diameter(), millimetres(7));
    }

    #[test]
    fn a_blank_this_workshop_does_not_hold_is_refused_by_name_and_writes_nothing() {
        let (mut session, _shelf, _cover) = stacked();
        let id = session
            .dispatch(DRILLING_CREATE_ID, &create(&session, in_the_gap(), None, Some(blind(8, 10))))
            .expect("create the segment")
            .created_id()
            .expect("a segment id");
        let revision = session.project().revision();
        let error = session
            .dispatch(DRILLING_BLANK_APPLY_ID, &apply(id))
            .expect_err("a blank the standards do not hold is refused");
        assert!(error.to_string().contains("Наколка"), "the sentence names the blank: {error}");
        assert_eq!(session.project().revision(), revision, "nothing was written");
        assert_eq!(session.project().drilling(id).expect("the segment").blank(), None);
    }

    #[test]
    fn typing_a_bore_after_a_blank_drops_the_reference_and_moving_the_axis_keeps_it() {
        let (mut session, _shelf, _cover) = stacked();
        let id = session
            .dispatch(DRILLING_CREATE_ID, &create(&session, in_the_gap(), None, Some(blind(8, 10))))
            .expect("create the segment")
            .created_id()
            .expect("a segment id");
        session.set_profile(profile_with_a_blank());
        session.dispatch(DRILLING_BLANK_APPLY_ID, &apply(id)).expect("the blank applies");

        // The axis moves and the numbers stay the blank's.
        let moved = Placement::new(DVec3::new(300.0, 200.0, 17.0), DQuat::IDENTITY).expect("a moved segment");
        let same = serde_json::to_value(DrillingReplace {
            segment: id,
            placement: moved,
            near: Some(Bore::through(millimetres(7)).expect("a through bore")),
            far: None,
            length: millimetres(30),
        })
        .expect("params serialize");
        session.dispatch(DRILLING_REPLACE_ID, &same).expect("the segment moves");
        assert_eq!(
            session.project().drilling(id).expect("the segment").blank().map(BlankId::as_str),
            Some("Наколка"),
            "a moved axis keeps the blank the numbers are"
        );

        // A typed diameter is the author's own number, so the reference goes.
        let retyped = serde_json::to_value(DrillingReplace {
            segment: id,
            placement: moved,
            near: Some(Bore::through(millimetres(9)).expect("a through bore")),
            far: None,
            length: millimetres(30),
        })
        .expect("params serialize");
        session.dispatch(DRILLING_REPLACE_ID, &retyped).expect("the bore changes");
        assert_eq!(
            session.project().drilling(id).expect("the segment").blank(),
            None,
            "a retyped bore is no longer the blank's"
        );
    }

    #[test]
    fn a_segment_survives_undo_and_redo_as_one_object() {
        let (mut session, _shelf, _cover) = stacked();
        let id = session
            .dispatch(DRILLING_CREATE_ID, &create(&session, in_the_gap(), None, Some(blind(8, 10))))
            .expect("create the segment")
            .created_id()
            .expect("a segment id");
        session.undo().expect("undo the segment");
        assert!(session.project().drilling(id).is_none(), "the segment is gone");
        session.redo().expect("redo the segment");
        assert!(session.project().drilling(id).is_some(), "the segment is back");
        assert_eq!(session.project().drillings().len(), 1);
    }
}
