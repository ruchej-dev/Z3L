//! The drill's pointer: the face a click names and the bore the next click would make.
//!
//! One click on a panel is a whole plane (U132): the face under the hand is a plate or an end, the
//! document knows which, and the line runs into the material along that face's inward normal for the
//! main bore's depth. The hand then slides the mouth on that face — the card prints its offsets from
//! the two edges — and the second click is the commit. Ctrl keeps the free two-click segment whose
//! axis is the second clicked place, which is the angled hole (K10, ADR 0272).
//!
//! Both readings are the snap resolver's own world micrometres, so the mouth may stand on a face that
//! is not the ground. The draft is the editor's; this module resolves the pointer, feeds the click
//! and paints what the next one would make.
//!
//! The painting reads the card's own numbers: the circle at the mouth is the near bore's own
//! diameter, set square on the axis the hand is drawing, and a phantom draws its line with the main
//! bore's circle at the end, so the picture before the click is the hole after it (ADR 0122). Nothing writes: no document, no revision and no undo entry until the commit,
//! which is the editor's one command.
//!
//! Changes when: the drill's gesture gains a step, a preview or a refusal.

use eframe::egui::{Rect, Stroke, Ui};
use geom::DVec3;
use model::Project;
use scene::Camera;
use ui::{BoreKind, DrillingDraft, theme};
use units::Length;

use crate::gizmo_math::{Aim, length_from_millimetres, paint_snap_marker, ray_to, screen_point, surface_under};
use crate::points_gizmo::PointsModifiers;
use crate::scene_snap::{self, ScenePoint, SceneSnap, world_point};

/// Radius of the placed mouth, in points.
const MOUTH_RADIUS: f32 = 3.5;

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
    /// Ctrl keeps the free two-click segment instead of the face's phantom (U132).
    pub(crate) free_segment: bool,
    /// The keyboard state a click carries.
    pub(crate) modifiers: PointsModifiers,
}

/// The pointer state of the drill; the points themselves are the editor's draft.
#[derive(Debug, Default)]
pub(crate) struct DrillingGizmo {
    hover: Option<ScenePoint>,
    /// The greyed response bore the commit would leave in the panel behind, if any (U132).
    response: Option<ResponsePreview>,
}

/// The response bore before the commit: where it ends and how wide it is.
///
/// The response runs backwards from the mouth into the panel behind the face the click named, so the
/// maker sees the joint the two boards make before the click that stores it.
#[derive(Clone, Copy, Debug)]
struct ResponsePreview {
    /// The far end of the response bore, in world micrometres.
    far: [Length; 3],
    /// The bore's own diameter.
    diameter: Length,
}

impl DrillingGizmo {
    /// A drill with no hover.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Drops the hover, for example when the tool ends.
    pub(crate) fn reset(&mut self) {
        self.hover = None;
        self.response = None;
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
        let plane = draft.plane();
        let pointer = response.hover_pos().or_else(|| response.interact_pointer_pos());
        let Some(pointer) = pointer else {
            self.hover = None;
            return Ok(DrillingAction::Nothing);
        };
        let clicked = !input.pointer_over_widget && response.clicked_by(eframe::egui::PointerButton::Primary);
        let sight = editor.flags().sight();
        let aim = Aim { camera: input.camera, rect: input.rect, pointer };
        // A live phantom: the first click named the face, so the hand slides the mouth on that face
        // and the next click commits at the place it stands (U132).
        if let Some(plane) = plane {
            let named = {
                let snap = SceneSnap {
                    kinds: input.kinds,
                    contact: Some(input.contact),
                    first: None,
                    axis_lock: false,
                    ignore_snaps: input.modifiers.ignore_snaps,
                    sight,
                };
                scene_snap::resolve(project, aim, snap)
            };
            if let Some(named) = named
                && let Some(mouth) = plane.mouth(world_point(named.point))
            {
                let response = response_behind(project, mouth, plane, editor.drilling().map(|draft| draft.near()));
                if let Some(draft) = editor.drilling_mut() {
                    draft.follow(mouth);
                }
                self.response = response;
                self.hover = Some(ScenePoint { point: mouth, ..named });
            }
            return Ok(if clicked { DrillingAction::Complete } else { DrillingAction::Nothing });
        }
        // The mouth is the axis lock's anchor: the second click keeps one axis, as the sketch's does.
        let first = editor.drilling().and_then(|draft| draft.points().last().copied());
        let snap = SceneSnap {
            kinds: input.kinds,
            contact: Some(input.contact),
            first,
            axis_lock: input.modifiers.axis_lock,
            ignore_snaps: input.modifiers.ignore_snaps,
            sight,
        };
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
        // The first click on a panel names the plane it will drill into and the maker is asked
        // nothing; Ctrl keeps the free two-click segment for an angled hole (U132).
        if first.is_none()
            && !input.free_segment
            && let Some((plane, mouth)) = clicked_plane(project, input.contact, pointer, aim, sight)
        {
            if let Some(draft) = editor.drilling_mut() {
                draft.start_phantom(mouth, plane);
            }
            return Ok(DrillingAction::Point);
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
        // A phantom has its axis already: the line runs from the mouth into the material for the main
        // bore's depth, and the circle at its end is the hole the next click leaves (U132).
        if let (Some(mouth), Some(end)) = (draft.points().first(), draft.points().get(1))
            && draft.plane().is_some()
        {
            if let (Some(from), Some(to)) =
                (screen_point(camera, rect, world_point(*mouth)), screen_point(camera, rect, world_point(*end)))
            {
                painter.line_segment([from, to], Stroke::new(2.0, ink));
            }
            if let Some(bore) = bore_circle(*end, *mouth, draft.far().diameter()) {
                crate::drilling_paint::outline(&painter, camera, rect, &bore, Stroke::new(1.2, ghost));
            }
            // The response bore is greyed on the panel behind: the joint is seen before the click
            // that stores it (U132).
            if let (Some(response), Some(mouth_screen)) =
                (self.response, screen_point(camera, rect, world_point(*mouth)))
            {
                if let Some(far) = screen_point(camera, rect, world_point(response.far)) {
                    painter.line_segment([mouth_screen, far], Stroke::new(1.0, ghost));
                }
                if let Some(bore) = bore_circle(response.far, *mouth, response.diameter) {
                    crate::drilling_paint::outline(&painter, camera, rect, &bore, Stroke::new(1.0, ghost));
                }
            }
        }
        // With one point placed the hand names the axis: the line runs from the mouth to it and the
        // near bore's own diameter is set square on that line, so the hand sees the hole it is aiming.
        if let (1, Some(mouth), Some(hover)) = (draft.points().len(), draft.points().first(), self.hover)
            && let Some(from) = screen_point(camera, rect, world_point(*mouth))
        {
            painter.line_segment([from, hover.screen], Stroke::new(2.0, ink));
            if let Some(bore) = bore_circle(*mouth, hover.point, draft.near().diameter()) {
                crate::drilling_paint::outline(&painter, camera, rect, &bore, Stroke::new(1.2, ghost));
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

/// The plane a click on a panel names, and the mouth on that face (U132).
///
/// The probe answers the first face the ray meets; when it belongs to a panel, the panel's own frame
/// says whether the hand is on a plate or an end, which is the question the maker is not asked: the
/// normal turns into the material, and the two other local axes are the edges the offsets are
/// measured from. A click that meets a body, a frame or nothing names no plane, so the tool falls
/// back to the free two-click segment.
fn clicked_plane(
    project: &Project,
    contact: &dyn geom::Contact,
    pointer: eframe::egui::Pos2,
    aim: Aim,
    sight: model::Sight<'_>,
) -> Option<(ui::DrillPlane, [Length; 3])> {
    let ray = ray_to(pointer, aim.rect, aim.camera);
    let probe = surface_under(project, contact, ray.origin(), ray.direction(), sight)?;
    if probe.hit.kind != model::SurfaceKind::Panel {
        return None;
    }
    let panel = project.panel(probe.hit.id)?;
    let placement = project.world_placement(probe.hit.id)?;
    let inverse = placement.inverse().ok()?;
    let geometry = panel.geometry(panel.last_known_thickness()).ok()?;
    let face = dominant_axis(inverse.transform_vector(probe.face.normal))?;
    let local = inverse.transform_point(probe.face.point).to_array();
    let mut corner = [geometry.core_x().millimetres_f64(), geometry.core_y().millimetres_f64(), 0.0];
    corner[face] = *local.get(face)?;
    let other: Vec<usize> = (0..3).filter(|axis| *axis != face).collect();
    let first = *other.first()?;
    let second = *other.get(1)?;
    let corner = placement.transform_point(DVec3::from(corner));
    let across = placement.transform_vector(unit_axis(first));
    let along = placement.transform_vector(unit_axis(second));
    let plane = ui::DrillPlane::new(-probe.face.normal, across, along, corner, [first, second])?;
    let mouth = plane.mouth(probe.face.point)?;
    Some((plane, mouth))
}

/// The greyed response bore: how far it runs backwards into the panel behind the clicked face.
///
/// The response is the bore behind the mouth, so it goes where the main one came from: the first panel
/// the reversed normal meets. Its reach is its own blind depth, or the material of that panel when it
/// is a through bore; a bore that is not wanted, and a line with nothing behind it, draw nothing
/// (U132).
fn response_behind(
    project: &Project,
    mouth: [Length; 3],
    plane: ui::DrillPlane,
    bore: Option<ui::BoreDraft>,
) -> Option<ResponsePreview> {
    let bore = bore?;
    if bore.kind() == ui::BoreKind::Absent {
        return None;
    }
    let mut resolve =
        |id: model::Id| project.panel(id).and_then(|panel| panel.geometry(panel.last_known_thickness()).ok());
    let panels = project.axis_panels(world_point(mouth), -plane.normal(), &mut resolve).ok()?;
    let behind = panels.into_iter().find(|panel| !panel.grazes())?;
    let reach = match bore.kind() {
        ui::BoreKind::Blind => bore.depth(),
        ui::BoreKind::Through => behind.material(),
        ui::BoreKind::Absent => return None,
    };
    if !reach.is_positive() {
        return None;
    }
    let far = plane.flipped().end(mouth, reach)?;
    Some(ResponsePreview { far, diameter: bore.diameter() })
}

/// The local axis a face's normal lies on, or nothing when it lies on none of them.
fn dominant_axis(vector: DVec3) -> Option<usize> {
    let parts = vector.abs().to_array();
    let (axis, value) = parts.iter().enumerate().max_by(|first, second| first.1.total_cmp(second.1))?;
    (value.is_finite() && *value >= 0.5).then_some(axis)
}

/// One of the world's three axes, for a local index 0 to 2.
fn unit_axis(axis: usize) -> DVec3 {
    match axis {
        1 => DVec3::Y,
        2 => DVec3::Z,
        _ => DVec3::X,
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
    crate::drilling_paint::ring(centre, axis, diameter.millimetres_f64() / 2.0)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use geom::DQuat;
    use model::Placement;

    fn point(x: i64, y: i64, z: i64) -> [Length; 3] {
        [x, y, z].map(|value| Length::from_millimetres(value).unwrap_or_default())
    }

    #[test]
    fn the_response_bore_is_drawn_in_the_panel_behind_the_face() {
        // The confirmat's joint: the mouth sits on the post's end, the main bore runs into the post and
        // the response goes backwards into the board behind it, greyed before the commit (U132).
        let board = |id: u64, x: f64| {
            let id = model::Id::new(id).expect("an id");
            let size = model::PanelNominalSize::new(
                Length::from_millimetres(700).expect("700"),
                Length::from_millimetres(500).expect("500"),
            )
            .expect("a size");
            let at = Placement::new(DVec3::new(x, 0.0, 0.0), DQuat::IDENTITY).expect("a placement");
            model::Panel::new(id, "Board", size, None, Length::from_millimetres(18).expect("18"), at).expect("a board")
        };
        let root = model::Container::new(
            model::Id::new(1).expect("an id"),
            "Root",
            Placement::IDENTITY,
            vec![board(2, 0.0).into(), board(3, 700.0).into()],
        );
        let project = Project::new(root).expect("a project");
        let plane = ui::DrillPlane::new(DVec3::NEG_X, DVec3::Y, DVec3::Z, DVec3::new(700.0, 0.0, 0.0), [1, 2])
            .expect("an end's plane");
        let mut response = ui::BoreDraft::new(ui::BoreKind::Blind);
        response.set_depth(Length::from_millimetres(14).expect("14")).expect("a depth");
        let preview = response_behind(&project, point(700, 120, 9), plane, Some(response)).expect("the board behind");
        assert_eq!(world_point(preview.far), DVec3::new(714.0, 120.0, 9.0), "fourteen millimetres backwards");
        assert_eq!(preview.diameter, Length::from_millimetres(5).expect("5"), "the card's own bore");

        // A bore that is not wanted draws nothing, and so does a line with no panel behind it.
        let absent = ui::BoreDraft::new(ui::BoreKind::Absent);
        assert!(response_behind(&project, point(700, 120, 9), plane, Some(absent)).is_none());
        let alone = Project::new(model::Container::new(
            model::Id::new(1).expect("an id"),
            "Root",
            Placement::IDENTITY,
            vec![board(2, 0.0).into()],
        ))
        .expect("a project");
        assert!(response_behind(&alone, point(700, 120, 9), plane, Some(response)).is_none());
    }

    #[test]
    fn the_bore_circle_is_set_square_on_the_axis_the_hand_draws() {
        let circle = bore_circle(point(100, 100, 0), point(100, 100, 40), Length::from_millimetres(8).expect("8 mm"))
            .expect("a bore along Z");
        assert_eq!(circle.len(), crate::drilling_paint::RING_SEGMENTS);
        for corner in &circle {
            assert!((corner.z - 0.0).abs() < 1.0e-9, "the circle lies on the mouth's plane: {corner:?}");
            let radius = (corner.x - 100.0).hypot(corner.y - 100.0);
            assert!((radius - 4.0).abs() < 1.0e-9, "the circle is the bore's radius: {radius}");
        }
        assert!(bore_circle(point(0, 0, 0), point(0, 0, 0), Length::from_millimetres(8).expect("8 mm")).is_none());
    }
}
