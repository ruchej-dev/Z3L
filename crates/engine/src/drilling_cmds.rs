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
use model::{AxisPanel, Bore, BoreDepth, Id, Placement, Project};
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
    /// The segment's frame: its origin is the mouth of the near bore and its `+Z` is the axis.
    pub placement: Placement,
    /// The bore the first panel the axis crosses receives, when it is wanted.
    #[serde(default)]
    pub near: Option<Bore>,
    /// The bore the second panel the axis crosses receives, when it is wanted.
    #[serde(default)]
    pub far: Option<Bore>,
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
    measure(project, deps, &params.name, params.placement, params.near, params.far, DRILLING_CREATE_ID)?;
    let id = project.add_drilling(params.parent, params.name, params.placement, params.near, params.far)?;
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
    /// Its frame: the origin is the mouth of the near bore and `+Z` is the axis.
    pub placement: Placement,
    /// The bore the first panel the axis crosses receives, when it is wanted.
    #[serde(default)]
    pub near: Option<Bore>,
    /// The bore the second panel the axis crosses receives, when it is wanted.
    #[serde(default)]
    pub far: Option<Bore>,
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
    measure(project, deps, &name, params.placement, params.near, params.far, DRILLING_REPLACE_ID)?;
    project.replace_drilling(params.segment, params.placement, params.near, params.far)?;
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
    let stack = project.axis_panels(origin, axis, &mut resolve)?;
    let first = stack.first();
    if first.is_none() {
        return Err(CommandError::AxisMissesEveryPanel { command, name: name.to_owned() });
    }
    if let Some(bore) = near {
        let Some(panel) = first else {
            return Err(CommandError::AxisMissesEveryPanel { command, name: name.to_owned() });
        };
        check_depth(command, panel, bore)?;
    }
    if let Some(bore) = far {
        let Some(panel) = stack.get(1) else {
            return Err(CommandError::NoPanelBehindTheFirst { command, name: name.to_owned() });
        };
        check_depth(command, panel, bore)?;
    }
    Ok(stack)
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
}

/// The holes one segment produces, in the order its axis crosses the panels.
///
/// This is what the inspector lists after a segment exists, and it comes from the same derivation the
/// panel receives ([`Project::holes`]), so the list and the geometry cannot disagree: the first panel
/// the axis reaches carries the near bore and the second one the far bore, exactly as the command
/// measured them. A segment whose panels have moved away since answers fewer rows or none; that is a
/// document the person edited, not an error.
pub fn drilled_holes(project: &Project, catalogue: &Catalogue, segment: Id) -> Vec<DrilledHole> {
    let Some(at) = project.drillings().into_iter().find(|at| at.id() == segment) else {
        return Vec::new();
    };
    let mut resolve = |id: Id| panel_geometry(project, catalogue, id).ok();
    let Ok(stack) = project.axis_panels(at.origin(), at.axis(), &mut resolve) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for (index, panel) in stack.iter().take(2).enumerate() {
        let bore = if index == 0 { at.near() } else { at.far() };
        let Some(bore) = bore else {
            continue;
        };
        let Some(geometry) = panel_geometry(project, catalogue, panel.panel()).ok() else {
            continue;
        };
        let Ok(derived) = project.holes(panel.panel(), &geometry) else {
            continue;
        };
        // The hole this segment makes: a hardware drilling that crosses the same panel names itself
        // as the source, so the list never borrows another object's bore.
        let Some(hole) = derived.holes().iter().copied().find(|hole| hole.source() == segment) else {
            continue;
        };
        found.push(DrilledHole {
            panel: panel.panel(),
            name: panel.name().to_owned(),
            diameter: hole.diameter(),
            depth: hole.depth(),
            through: bore.depth().is_through(),
        });
    }
    found
}

/// Refuses a blind bore deeper than the material the panel holds where the axis meets it.
fn check_depth(command: &'static str, panel: &AxisPanel, bore: Bore) -> Result<(), CommandError> {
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
    use model::{Bore, BoreDepth, Container, Panel, PanelNominalSize};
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

    /// A mouth in the gap between the boards, pointing down through the shelf alone.
    fn in_the_gap() -> Placement {
        let turn = DQuat::from_rotation_x(std::f64::consts::PI);
        Placement::new(DVec3::new(100.0, 100.0, 17.0), turn).expect("a placed segment")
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
                    from_below(),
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
    fn a_bore_deeper_than_the_material_is_refused_naming_both_numbers() {
        let (mut session, _shelf, _cover) = stacked();
        let error = session
            .dispatch(DRILLING_CREATE_ID, &create(&session, from_below(), Some(blind(8, 40)), None))
            .expect_err("a bore deeper than the shelf is refused");
        let sentence = error.to_string();
        assert!(sentence.contains("40 mm"), "{sentence}");
        assert!(sentence.contains("16 mm"), "{sentence}");
        assert!(sentence.contains("Shelf"), "{sentence}");
        assert_eq!(session.project().revision().get(), 0);
    }

    #[test]
    fn a_far_bore_with_no_panel_behind_the_first_is_refused() {
        let (mut session, _shelf, _cover) = stacked();
        // The axis enters the cover first and leaves it into the air beneath the shelf.
        let error = session
            .dispatch(DRILLING_CREATE_ID, &create(&session, in_the_gap(), Some(blind(5, 10)), Some(blind(5, 8))))
            .expect_err("a far bore with no panel behind is refused");
        assert!(error.to_string().contains("no second panel"), "{error}");
    }

    #[test]
    fn a_moved_axis_and_new_numbers_are_one_entry_and_undo_restores_the_mouth() {
        let (mut session, _shelf, _cover) = stacked();
        let id = session
            .dispatch(DRILLING_CREATE_ID, &create(&session, from_below(), Some(blind(8, 10)), None))
            .expect("create the segment")
            .created_id()
            .expect("a segment id");
        let moved = Placement::new(DVec3::new(300.0, 200.0, -5.0), DQuat::IDENTITY).expect("a moved segment");
        let params =
            serde_json::to_value(DrillingReplace { segment: id, placement: moved, near: Some(blind(5, 8)), far: None })
                .expect("params serialize");
        session.dispatch(DRILLING_REPLACE_ID, &params).expect("replace the segment");
        let segment = session.project().drilling(id).expect("the segment");
        assert_eq!(segment.placement().translation(), DVec3::new(300.0, 200.0, -5.0));
        assert_eq!(segment.near().map(Bore::diameter), Some(millimetres(5)));

        session.undo().expect("one undo restores the mouth");
        let segment = session.project().drilling(id).expect("the segment");
        assert_eq!(segment.placement().translation(), DVec3::new(100.0, 100.0, -5.0));
        assert_eq!(segment.near().map(Bore::diameter), Some(millimetres(8)));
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
                    from_below(),
                    Some(blind(8, 10)),
                    Some(Bore::through(millimetres(5)).expect("a through bore")),
                ),
            )
            .expect("create the segment")
            .created_id()
            .expect("a segment id");
        let holes = drilled_holes(session.project(), session.catalogue(), id);
        assert_eq!(holes.len(), 2, "two panels, two holes");
        assert_eq!(holes[0].panel(), shelf);
        assert_eq!(holes[0].name(), "Shelf");
        assert_eq!(holes[0].diameter(), millimetres(8));
        assert_eq!(holes[0].depth(), millimetres(10), "a blind bore keeps its number");
        assert!(!holes[0].is_through());
        assert_eq!(holes[1].panel(), cover);
        assert_eq!(holes[1].diameter(), millimetres(5));
        assert_eq!(holes[1].depth(), millimetres(18), "a through bore takes the crossed panel's thickness");
        assert!(holes[1].is_through());
        assert!(drilled_holes(session.project(), session.catalogue(), Id::new(99).expect("id")).is_empty());
    }

    #[test]
    fn a_segment_survives_undo_and_redo_as_one_object() {
        let (mut session, _shelf, _cover) = stacked();
        let id = session
            .dispatch(DRILLING_CREATE_ID, &create(&session, from_below(), Some(blind(8, 10)), None))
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
