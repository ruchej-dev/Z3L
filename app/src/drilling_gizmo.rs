//! The drill's pointer: the snapped mouth under the cursor and the bore the two clicks would make.
//!
//! The tool takes two clicks and chooses no work plane (K10, ADR 0272): the first click is the hole's
//! centre on whatever face, edge or corner the resolver names, and the second is a point along the
//! axis. Both are the snap resolver's own world micrometres, so the mouth may stand on a face that is
//! not the ground and the axis is the direction between two places the maker pointed at. The draft is
//! the editor's; this module resolves the pointer, feeds the click and paints what the next one would
//! make.
//!
//! The painting reads the card's own numbers: the circle at the mouth is the near bore's own
//! diameter, set square on the axis the hand is drawing, so the picture before the click is the hole
//! after it (ADR 0122). Nothing writes: no document, no revision and no undo entry until the commit,
//! which is the editor's one command.
//!
//! Changes when: the drill's gesture gains a step, a preview or a refusal.

use eframe::egui::{Painter, Rect, Stroke, Ui};
use geom::DVec3;
use model::Project;
use scene::Camera;
use ui::{BoreKind, DrillingDraft, theme};
use units::Length;

use crate::gizmo_math::{Aim, length_from_millimetres, paint_snap_marker, ray_to, screen_point};
use crate::points_gizmo::PointsModifiers;
use crate::scene_snap::{self, ScenePoint, SceneSnap, world_point};

/// Radius of the placed mouth, in points.
const MOUTH_RADIUS: f32 = 3.5;

/// How many segments the bore's mouth circle is drawn with.
const CIRCLE_SEGMENTS: usize = 32;

/// The world axes the axis lock may take, in the order the hand's direction is measured against.
const WORLD_AXES: [DVec3; 3] = [DVec3::X, DVec3::Y, DVec3::Z];

/// The shortest distance along a locked axis a second click may name, in millimetres.
///
/// A click on the mouth itself names no direction, and the draft refuses it; the lock must not turn a
/// hand that has not moved yet into a point the axis cannot carry.
const LOCK_MIN_MM: f64 = 0.05;

/// What one pointer frame of the drill did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DrillingAction {
    /// Nothing was placed.
    #[default]
    Nothing,
    /// A point was placed and the tool waits for the next one.
    Point,
    /// The second click landed, so the caller commits the segment.
    Complete,
}

/// Everything one pointer frame of the drill carries besides the document.
#[derive(Clone, Copy)]
pub(crate) struct DrillingInput<'a> {
    /// The camera the points are resolved through.
    pub(crate) camera: Camera,
    /// The viewport rectangle the tool draws in.
    pub(crate) rect: Rect,
    /// Which snaps the workspace allows.
    pub(crate) kinds: model::SnapKinds,
    /// The adapter the probe measures the bodies the boxes cannot describe with.
    pub(crate) contact: &'a dyn geom::Contact,
    /// Whether the chrome owns the pointer this frame.
    pub(crate) pointer_over_widget: bool,
    /// The keyboard state a click carries.
    pub(crate) modifiers: PointsModifiers,
}

/// The pointer state of the drill; the points themselves are the editor's draft.
#[derive(Debug, Default)]
pub(crate) struct DrillingGizmo {
    hover: Option<ScenePoint>,
}

impl DrillingGizmo {
    /// A drill with no hover.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Drops the hover, for example when the tool ends.
    pub(crate) fn reset(&mut self) {
        self.hover = None;
    }

    /// What captured the pointer in the last frame, for the status bar's readout.
    pub(crate) fn snap_kind(&self) -> Option<model::SnapKind> {
        self.hover.and_then(|hover| hover.kind)
    }

    /// Whether the capture came from a body past the budget, which answered only what the eye sees.
    pub(crate) fn snap_coarse(&self) -> bool {
        self.hover.is_some_and(|hover| hover.coarse)
    }

    /// The point the next click would name, for a test that asks where the snap answered.
    #[cfg(test)]
    pub(crate) fn hover_point(&self) -> Option<[Length; 3]> {
        self.hover.map(|hover| hover.point)
    }

    /// Applies the pointer to the live draft and reports what the click did.
    ///
    /// A click the draft refuses is reported as its own error, and the draft keeps the mouth it
    /// already placed, so the maker corrects the point instead of starting over.
    pub(crate) fn update(
        &mut self,
        response: &eframe::egui::Response,
        project: &Project,
        editor: &mut ui::Editor,
        input: DrillingInput<'_>,
    ) -> Result<DrillingAction, ui::DrillingDraftError> {
        let Some(draft) = editor.drilling() else {
            self.reset();
            return Ok(DrillingAction::Nothing);
        };
        let pointer = response.hover_pos().or_else(|| response.interact_pointer_pos());
        let Some(pointer) = pointer else {
            self.hover = None;
            return Ok(DrillingAction::Nothing);
        };
        // The mouth is the axis lock's anchor: the second click keeps one axis, as the sketch's does.
        let first = draft.points().last().copied();
        let snap = SceneSnap {
            kinds: input.kinds,
            contact: Some(input.contact),
            first,
            axis_lock: input.modifiers.axis_lock,
            ignore_snaps: input.modifiers.ignore_snaps,
            sight: editor.flags().sight(),
        };
        let aim = Aim { camera: input.camera, rect: input.rect, pointer };
        let Some(mut point) = scene_snap::resolve(project, aim, snap) else {
            self.hover = None;
            return Ok(DrillingAction::Nothing);
        };
        // Shift is the axis lock: a drilling's axis is a world direction, so the lock keeps the click
        // on the world axis through the mouth nearest the hand and not on the work plane's two axes.
        if input.modifiers.axis_lock
            && let Some(mouth) = draft.points().first().copied()
            && let Some(locked) = lock_to_world_axis(input.camera, input.rect, pointer, mouth, point)
        {
            point = locked;
        }
        self.hover = Some(point);
        if input.pointer_over_widget || !response.clicked_by(eframe::egui::PointerButton::Primary) {
            return Ok(DrillingAction::Nothing);
        }
        editor.drilling_push(point.point)?;
        let complete = editor.drilling().is_some_and(DrillingDraft::is_finished);
        Ok(if complete { DrillingAction::Complete } else { DrillingAction::Point })
    }

    /// Paints the mouth, the axis the hand is drawing, the bore it would leave and the snap marker.
    pub(crate) fn paint(&self, ui: &Ui, rect: Rect, camera: Camera, draft: &DrillingDraft) {
        let painter = ui.painter().with_clip_rect(rect);
        let ink = theme::accent(ui);
        let ghost = theme::text_dim(ui);
        if let Some(mouth) = draft.points().first().and_then(|point| screen_point(camera, rect, world_point(*point))) {
            painter.circle_filled(mouth, MOUTH_RADIUS, ink);
        }
        // With one point placed the hand names the axis: the line runs from the mouth to it and the
        // near bore's own diameter is set square on that line, so the hand sees the hole it is aiming.
        if let (1, Some(mouth), Some(hover)) = (draft.points().len(), draft.points().first(), self.hover)
            && let Some(from) = screen_point(camera, rect, world_point(*mouth))
        {
            painter.line_segment([from, hover.screen], Stroke::new(2.0, ink));
            if let Some(bore) = bore_circle(*mouth, hover.point, draft.near().diameter()) {
                outline(&painter, camera, rect, &bore, Stroke::new(1.2, ghost));
            }
        }
        // An absent near bore still says where the mouth is; the far one is not drawn at all,
        // because its panel is a question the engine answers when the segment is committed.
        if draft.near().kind() == BoreKind::Absent
            && let Some(mouth) =
                draft.points().first().and_then(|point| screen_point(camera, rect, world_point(*point)))
        {
            painter.circle_stroke(mouth, MOUTH_RADIUS + 2.0, Stroke::new(1.2, ghost));
        }
        if let Some(hover) = self.hover {
            paint_snap_marker(&painter, hover.screen, hover.kind, hover.locked, ink);
        }
    }
}

/// The point Shift names: the world axis through the mouth the hand points along, and the click's
/// place on it.
///
/// The maker states the lock, so it beats whatever surface the pointer rests on: the hand's direction
/// on screen is read as a world direction through the camera's own right and up, the nearest of the
/// three axes takes it with the hand's sign, and the click lands where the pointer's ray comes closest
/// to that axis through the mouth. A hand that points along an axis the eye cannot see — a top view
/// asking for `Z` — has no direction of its own there, and the ray answers the point nearest the eye
/// instead, so the marker never disappears under a held Shift (K10).
fn lock_to_world_axis(
    camera: Camera,
    rect: Rect,
    pointer: eframe::egui::Pos2,
    mouth: [Length; 3],
    answered: ScenePoint,
) -> Option<ScenePoint> {
    let mouth = world_point(mouth);
    let from = screen_point(camera, rect, mouth)?;
    let hand = pointer - from;
    let direction = camera.right() * f64::from(hand.x) - camera.up() * f64::from(hand.y);
    let direction = direction.try_normalize().filter(|direction| direction.is_finite())?;
    let axis = WORLD_AXES
        .into_iter()
        .max_by(|first, second| first.dot(direction).abs().total_cmp(&second.dot(direction).abs()))?;
    let axis = if axis.dot(direction) < 0.0 { -axis } else { axis };
    let along = ray_to(pointer, rect, camera)
        .closest_parameter_on_line(mouth, axis)
        .unwrap_or_else(|| (world_point(answered.point) - mouth).dot(axis));
    if !along.is_finite() || along.abs() * axis.length() <= LOCK_MIN_MM {
        return None;
    }
    let world = mouth + axis * along;
    let point =
        [length_from_millimetres(world.x)?, length_from_millimetres(world.y)?, length_from_millimetres(world.z)?];
    let screen = screen_point(camera, rect, world)?;
    Some(ScenePoint { point, screen, kind: None, locked: true, coarse: answered.coarse })
}

/// The circle of a bore's diameter at `mouth`, set square on the axis towards `towards`.
///
/// The plane needs one direction across the axis; the world's own up wins unless the axis is that
/// direction, where the second axis takes its place. A zero-length axis has no circle, which is the
/// draft's own refusal rather than a picture made up here.
fn bore_circle(mouth: [Length; 3], towards: [Length; 3], diameter: Length) -> Option<Vec<DVec3>> {
    let centre = world_point(mouth);
    let axis = world_point(towards) - centre;
    if !axis.is_finite() || axis.length() <= 1.0e-6 {
        return None;
    }
    let axis = axis.normalize();
    let reference = if axis.z.abs() > 0.99 { DVec3::X } else { DVec3::Z };
    let across = axis.cross(reference).normalize();
    let up = axis.cross(across).normalize();
    let radius = diameter.millimetres_f64() / 2.0;
    if !radius.is_finite() || radius <= 0.0 {
        return None;
    }
    Some(
        (0..CIRCLE_SEGMENTS)
            .map(|step| {
                let turn = std::f64::consts::TAU * (step as f64) / (CIRCLE_SEGMENTS as f64);
                centre + across * (radius * turn.cos()) + up * (radius * turn.sin())
            })
            .collect(),
    )
}

/// Draws a closed world ring as one stroke, point by point.
fn outline(painter: &Painter, camera: Camera, rect: Rect, ring: &[DVec3], stroke: Stroke) {
    for index in 0..ring.len() {
        let (Some(from), Some(to)) = (
            ring.get(index).and_then(|point| screen_point(camera, rect, *point)),
            ring.get((index + 1) % ring.len()).and_then(|point| screen_point(camera, rect, *point)),
        ) else {
            continue;
        };
        painter.line_segment([from, to], stroke);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn point(x: i64, y: i64, z: i64) -> [Length; 3] {
        [x, y, z].map(|value| Length::from_millimetres(value).unwrap_or_default())
    }

    #[test]
    fn the_bore_circle_is_set_square_on_the_axis_the_hand_draws() {
        let circle = bore_circle(point(100, 100, 0), point(100, 100, 40), Length::from_millimetres(8).expect("8 mm"))
            .expect("a bore along Z");
        assert_eq!(circle.len(), CIRCLE_SEGMENTS);
        for corner in &circle {
            assert!((corner.z - 0.0).abs() < 1.0e-9, "the circle lies on the mouth's plane: {corner:?}");
            let radius = (corner.x - 100.0).hypot(corner.y - 100.0);
            assert!((radius - 4.0).abs() < 1.0e-9, "the circle is the bore's radius: {radius}");
        }
        assert!(bore_circle(point(0, 0, 0), point(0, 0, 0), Length::from_millimetres(8).expect("8 mm")).is_none());
    }
}
