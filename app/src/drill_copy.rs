//! The copy of a drilling line that follows the hand, and the one edit that writes it (U132).
//!
//! Alt+drag on a line carries a copy of it: nothing is written while the hand moves, so Escape costs
//! nothing and undo never sees a half-copied line. The ghost is drawn where the drop would put it,
//! Shift keeps it on the face's plane — the plane the mouth stands on, square to the line's own axis —
//! and the plate beside the hand prints the pitch from the original, which a typed number sets. The
//! release writes the duplicate and its place inside one edit scope, so the operation is one undo
//! entry: a copy is one thing a person does, not two.
//!
//! The copy keeps every attribute the original had, because it *is* the original duplicated: bores,
//! line length, the drilled switch and the properties travel with it, and this module only chooses
//! where it stands.
//!
//! Changes when: the copy gesture gains a step, a modifier, a preview or a refusal.

use eframe::egui::{self, Rect, Stroke, Ui};
use geom::DVec3;
use model::{Id, Placement, Project};
use scene::Camera;
use units::Length;

use crate::gizmo_math::screen_point;
use crate::scene_snap::world_point;

/// How near the pitch must be to zero for the gesture to be a click and not a copy, in millimetres.
const CLICK_MM: f64 = 0.001;

/// What the copy is made of and where it stands this frame.
#[derive(Clone, Copy, Debug)]
struct Carry {
    /// The line being copied.
    line: Id,
    /// Where the original stands, in the world.
    world: Placement,
    /// Where the hand pressed, in world micrometres.
    from: [Length; 3],
    /// How far the copy has travelled from the original, in world millimetres.
    delta: DVec3,
    /// The line's own axis in the world: the face's plane is square to it.
    axis: DVec3,
}

/// The copy gesture: the line in hand, or nothing.
#[derive(Debug, Default)]
pub(crate) struct DrillCopy {
    carry: Option<Carry>,
}

impl DrillCopy {
    /// A copy gesture holding nothing.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Whether a copy is in hand, which the shell asks before it reads the pointer its own way.
    pub(crate) fn is_active(&self) -> bool {
        self.carry.is_some()
    }

    /// Takes a copy of `line` from the place the hand pressed, or refuses a node that is not a line.
    pub(crate) fn start(&mut self, project: &Project, line: Id, from: [Length; 3]) -> bool {
        let Some(world) = project.world_placement(line) else {
            return false;
        };
        let axis = world.transform_vector(DVec3::Z).try_normalize().unwrap_or(DVec3::Z);
        self.carry = Some(Carry { line, world, from, delta: DVec3::ZERO, axis });
        true
    }

    /// Moves the copy to the place the hand names; Shift (`lateral`) keeps it on the face's plane.
    ///
    /// The plane is the one the mouth stands on and the line's own axis is square to, so a copied row
    /// of holes stays on the board instead of drifting into or out of the material.
    pub(crate) fn follow(&mut self, point: [Length; 3], lateral: bool) -> bool {
        let Some(carry) = self.carry.as_mut() else {
            return false;
        };
        let mut delta = world_point(point) - world_point(carry.from);
        if lateral {
            delta -= carry.axis * delta.dot(carry.axis);
        }
        if !delta.is_finite() {
            return false;
        }
        carry.delta = delta;
        true
    }

    /// Sets the pitch from the original, which the plate's typed number names.
    ///
    /// The direction the hand has already given is kept; a copy that has not moved yet moves along
    /// the first edge of the face's plane, because a number with no direction still needs one.
    pub(crate) fn set_pitch(&mut self, pitch: Length) -> bool {
        let Some(carry) = self.carry.as_mut() else {
            return false;
        };
        let direction = carry.delta.try_normalize().unwrap_or_else(|| edge_of(carry.axis));
        carry.delta = direction * pitch.millimetres_f64();
        carry.delta.is_finite()
    }

    /// Drops the copy; nothing was written, so undo has nothing to take back.
    pub(crate) fn cancel(&mut self) {
        self.carry = None;
    }

    /// The pitch from the original, in the millimetres the plate prints.
    pub(crate) fn pitch(&self) -> Length {
        self.carry.and_then(|carry| Length::from_millimetres_f64(carry.delta.length())).unwrap_or_default()
    }

    /// Where the drop would put the copy, in the world.
    pub(crate) fn ghost(&self) -> Option<Placement> {
        let carry = self.carry?;
        Placement::new(carry.world.translation() + carry.delta, carry.world.rotation()).ok()
    }

    /// Writes the copy and its place as one edit, or refuses and leaves the document as it was.
    ///
    /// The duplicate is the command's own, so every attribute travels with it; the placement is the
    /// only thing this gesture decides. A refusal of either step rolls the whole edit back, so a
    /// refused copy leaves no line behind and no undo entry.
    pub(crate) fn finish(&mut self, session: &mut engine::Session) -> Result<Option<Id>, String> {
        let Some(carry) = self.carry.take() else {
            return Ok(None);
        };
        let Some(ghost) = self.ghost_of(&carry) else {
            return Ok(None);
        };
        if carry.delta.length() <= CLICK_MM {
            // A press that did not travel is a click on the line, not a copy of it.
            return Ok(None);
        }
        let parent = session
            .project()
            .parent_of(carry.line)
            .ok_or_else(|| "The line has no parent to place its copy in.".to_owned())?;
        let placement = session.project().placement_in_parent(parent, ghost).map_err(|error| error.to_string())?;
        let duplicate = serde_json::to_value(engine::NodeDuplicate { node: carry.line })
            .map_err(|error| format!("could not encode the copy: {error}"))?;
        let scope = session.begin_edit();
        let created = match session.dispatch_in(scope, engine::node_cmds::NODE_DUPLICATE_ID, &duplicate) {
            Ok(outcome) => outcome.created_id(),
            Err(error) => {
                session.cancel_edit(scope);
                return Err(error.to_string());
            }
        };
        let Some(copy) = created else {
            session.cancel_edit(scope);
            return Err("The copy command created no line.".to_owned());
        };
        // The second step names the line the first one made, which exists only inside the edit.
        let placed = serde_json::to_value(engine::NodePlacementSet { node: copy, placement, unmeasured: true })
            .map_err(|error| format!("could not encode the copy's place: {error}"))?;
        if let Err(error) = session.dispatch_in(scope, engine::node_cmds::NODE_PLACEMENT_SET_ID, &placed) {
            session.cancel_edit(scope);
            return Err(error.to_string());
        }
        session.end_edit();
        Ok(Some(copy))
    }

    /// The ghost of a carry that is already out of the gesture.
    fn ghost_of(&self, carry: &Carry) -> Option<Placement> {
        Placement::new(carry.world.translation() + carry.delta, carry.world.rotation()).ok()
    }

    /// Paints the ghost and the pitch plate beside the hand; a typed pitch is the answer.
    ///
    /// Nothing here writes: the plate reports the number it committed and the shell hands it back to
    /// [`Self::set_pitch`], so the field and the hand name one place.
    pub(crate) fn paint(&self, ui: &mut Ui, rect: Rect, camera: Camera, project: &Project) -> Option<Length> {
        let carry = self.carry?;
        let ghost = self.ghost()?;
        let segment = project.drilling(carry.line)?;
        let painter = ui.painter().with_clip_rect(rect);
        let ink = ui::theme::accent(ui);
        let dim = ui::theme::text_dim(ui);
        let mouth = ghost.translation();
        let end = mouth + ghost.transform_vector(DVec3::Z) * segment.length().millimetres_f64();
        let (Some(from), Some(to)) = (screen_point(camera, rect, mouth), screen_point(camera, rect, end)) else {
            return None;
        };
        painter.line_segment([from, to], Stroke::new(2.0, ink));
        painter.circle_filled(from, 3.5, ink);
        if let Some(diameter) = segment.far().map(model::Bore::diameter)
            && let Some(ring) = ghost_ring(mouth, end, diameter.millimetres_f64() / 2.0)
        {
            let corners: Vec<_> = ring.iter().filter_map(|corner| screen_point(camera, rect, *corner)).collect();
            if corners.len() >= 3 {
                painter.add(egui::Shape::closed_line(corners, Stroke::new(1.2, dim)));
            }
        }
        if let Some(original) = screen_point(camera, rect, carry.world.translation()) {
            painter.line_segment([original, from], Stroke::new(1.0, dim));
        }
        // The plate carries the pitch from the original: a row of holes is a few clicks (U132).
        let mut row = pitch_row(self.pitch());
        let at = to + egui::vec2(0.0, 18.0);
        let (outcome, _) =
            ui::tool_card::plate(ui, rect, at, egui::Id::unique("drill_copy_pitch"), &mut row, false, false, 100);
        outcome
            .edits
            .iter()
            .find(|edit| edit.param == ui::ToolParam::Pitch)
            .and_then(|edit| Length::from_millimetres(edit.value.round() as i64))
    }
}

/// One row of the pitch plate: a distance in millimetres, named by the word a shop uses for it.
fn pitch_row(value: Length) -> ui::ToolRow {
    ui::ToolRow {
        param: ui::ToolParam::Pitch,
        label: Some(ui::FieldLabel::Word(text::Message::DrillingPitch)),
        value: value.millimetres_f64(),
        unit: "mm",
        range: 0.0..=model::MAX_LINE_LENGTH.millimetres_f64(),
        decimals: 1,
        locked: false,
        disabled: false,
        centre: false,
    }
}

/// The first edge of the face's plane: the world axis least aligned with the line's own axis.
fn edge_of(axis: DVec3) -> DVec3 {
    let sphere = [DVec3::X, DVec3::Y, DVec3::Z];
    sphere
        .into_iter()
        .min_by(|first, second| first.dot(axis).abs().total_cmp(&second.dot(axis).abs()))
        .unwrap_or(DVec3::X)
}

/// The circle a bore of `radius` cuts at `centre`, set square on the axis towards `towards`.
fn ghost_ring(centre: DVec3, towards: DVec3, radius: f64) -> Option<Vec<DVec3>> {
    crate::drilling_paint::ring(centre, towards - centre, radius)
}

#[cfg(test)]
mod tests {
    use super::*;
    use geom::DQuat;
    use units::Length;

    fn mm(value: i64) -> Length {
        Length::from_millimetres(value).unwrap_or_default()
    }

    /// A line whose mouth is at `at` and whose axis is the world's own.
    fn line(at: DVec3, axis: DVec3) -> Carry {
        let rotation = DQuat::from_rotation_arc(DVec3::Z, axis);
        let world = Placement::new(at, rotation).expect("a placement");
        Carry { line: Id::new(2).expect("an id"), world, from: [mm(0), mm(0), mm(0)], delta: DVec3::ZERO, axis }
    }

    #[test]
    fn a_lateral_copy_stays_on_the_face_and_a_free_one_follows_the_hand() {
        let mut carried = line(DVec3::new(100.0, 100.0, 18.0), DVec3::NEG_Z);
        carried.from = [mm(100), mm(100), mm(18)];
        let mut copy = DrillCopy { carry: Some(carried) };
        let hand = [mm(140), mm(100), mm(58)];
        assert!(copy.follow(hand, false));
        let ghost = copy.ghost().expect("a ghost");
        assert_eq!(ghost.translation(), DVec3::new(140.0, 100.0, 58.0), "the hand names the place");

        // Shift keeps the copy on the face: the drift along the line's own axis is taken out.
        assert!(copy.follow(hand, true));
        let ghost = copy.ghost().expect("a ghost");
        assert_eq!(ghost.translation(), DVec3::new(140.0, 100.0, 18.0), "the face's plane only");
        assert_eq!(copy.pitch(), mm(40), "the pitch from the original");
    }

    #[test]
    fn a_typed_pitch_keeps_the_direction_the_hand_gave() {
        let mut copy = DrillCopy { carry: Some(line(DVec3::ZERO, DVec3::NEG_Z)) };
        copy.follow([mm(10), mm(0), mm(0)], true);
        assert!(copy.set_pitch(mm(32)));
        let ghost = copy.ghost().expect("a ghost");
        assert_eq!(ghost.translation(), DVec3::new(32.0, 0.0, 0.0), "thirty-two along the hand's own way");

        // A copy that has not moved yet takes the face's first edge.
        let mut fresh = DrillCopy { carry: Some(line(DVec3::ZERO, DVec3::NEG_Z)) };
        assert!(fresh.set_pitch(mm(32)));
        assert_eq!(fresh.ghost().expect("a ghost").translation().x.abs(), 32.0, "a number with a direction");
    }
}
