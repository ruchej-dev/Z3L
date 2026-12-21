//! The camera focus overlay and target gizmo (U227).
//!
//! Focus is a camera lens property, so it is read from the document and written through
//! `camera.lens.set` like every other lens field. The viewport draws the focus target only while a
//! view looks through an authored camera: a reticle and a cube at the point the lens focuses on,
//! with the distance printed beside it, and no overlay at all in free view. Dragging the cube up
//! moves the focus plane away and down brings it nearer, one edit scope and one undo entry per drag.
//! Auto-focus and the viewport pick resolve a surface hit with the shared frame ray cast and clamp
//! the derived depth to the camera lens range before the shell dispatches the lens command.

use eframe::egui::{self, FontId, Pos2, Rect, Response, Stroke, Ui, Vec2};
use egui::StrokeKind;
use engine::EditScope;
use geom::DVec3;
use model::{CameraLens, Id, Project};
use scene::{Camera, Ray, SceneFrame};
use text::Message;
use ui::{language, theme};
use units::Length;

use crate::gizmo_math::screen_point;

/// Half-size of the drawn focus cube, in points.
const HANDLE_HALF: f32 = 7.0;
/// Pointer radius that grabs the cube, in points (a 28 pt target with slack).
const HANDLE_HIT_RADIUS: f32 = 14.0;
/// Half-length of the reticle arms around the focus point, in points.
const RETICLE_HALF: f32 = 20.0;
/// Gap between the cube and the distance label, in points.
const LABEL_OFFSET: Vec2 = Vec2::new(18.0, 10.0);
/// Padding inside the distance label, in points.
const LABEL_PADDING: Vec2 = Vec2::new(5.0, 3.0);
/// Focus multiplier per point of upward drag: a gentle exponential so zooming out never runs away.
const DRAG_RATE: f64 = 0.005;
/// Smallest focus distance the model accepts, in millimetres.
const MIN_FOCUS_MM: f64 = 1.0;
/// Largest focus distance the model accepts, in millimetres.
const MAX_FOCUS_MM: f64 = 1_000_000.0;

/// The screen geometry of the camera focus overlay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FocusOverlay {
    /// The authored camera this overlay belongs to.
    pub(crate) camera: Id,
    /// The world point the lens focuses on, on the camera's aim axis.
    pub(crate) target: DVec3,
    /// Where that point projects, in viewport points.
    pub(crate) target_screen: Pos2,
    /// The focus distance, in document units.
    pub(crate) distance: Length,
    /// The screen rectangle of the draggable cube.
    pub(crate) handle: Rect,
}

/// What one frame of the focus gizmo asks the shell to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum FocusUpdate {
    /// Nothing under the pointer and no drag live.
    Idle,
    /// A press landed on the cube: the shell mints one edit scope and calls [`FocusGizmo::begin`].
    Press {
        /// The camera whose focus the drag edits.
        camera: Id,
        /// The distance the drag starts from, in millimetres.
        focus_mm: f64,
        /// Where the press started, in viewport points.
        pointer: Pos2,
    },
    /// The live drag asks for this focus distance inside the edit scope.
    Edit {
        /// The camera whose focus changes.
        camera: Id,
        /// The validated focus distance to write.
        focus: Length,
        /// The drag's one undo scope.
        scope: EditScope,
    },
    /// The drag ended: the shell closes the edit scope.
    Release,
}

/// The drag in flight on the focus cube.
#[derive(Clone, Copy, Debug)]
struct FocusDrag {
    camera: Id,
    scope: EditScope,
    start_focus_mm: f64,
    start_y: f32,
    last: Option<Length>,
}

/// The focus target gizmo's pointer state.
#[derive(Debug, Default)]
pub(crate) struct FocusGizmo {
    drag: Option<FocusDrag>,
    hover: bool,
    consumed_click: bool,
}

impl FocusGizmo {
    /// Whether a focus drag owns the pointer, so no other gizmo may start.
    pub(crate) fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// The edit scope a live drag writes through, for Escape.
    pub(crate) fn scope(&self) -> Option<EditScope> {
        self.drag.map(|drag| drag.scope)
    }

    /// Whether the pointer rests on the focus cube.
    pub(crate) fn hovered(&self) -> bool {
        self.hover
    }

    /// Whether the last frame consumed the click on the focus cube.
    pub(crate) fn consumed_click(&self) -> bool {
        self.consumed_click
    }

    /// Starts a drag on the focus cube inside the scope the press minted.
    pub(crate) fn begin(&mut self, camera: Id, scope: EditScope, focus_mm: f64, pointer: Pos2) {
        self.drag = Some(FocusDrag { camera, scope, start_focus_mm: focus_mm, start_y: pointer.y, last: None });
    }

    /// Ends a drag; a cancelled drag has already rolled its scope back.
    pub(crate) fn cancel(&mut self) {
        self.drag = None;
        self.hover = false;
    }

    /// Reads the pointer over the focus cube in a camera view.
    ///
    /// The overlay and hit test exist only when `look_through` names an authored camera that the
    /// project still holds; free view answers [`FocusUpdate::Idle`] and draws nothing.
    pub(crate) fn update(&mut self, input: FocusInput<'_>) -> FocusUpdate {
        let FocusInput { ui, response, viewport, camera, project, look_through, pointer_over_widget } = input;
        self.consumed_click = false;
        self.hover = false;
        if let Some(mut drag) = self.drag {
            self.consumed_click = true;
            if look_through != Some(drag.camera) || project.camera(drag.camera).is_none() {
                self.drag = None;
                return FocusUpdate::Release;
            }
            let down = ui.input(|input| input.pointer.primary_down());
            if !down {
                self.drag = None;
                return FocusUpdate::Release;
            }
            let Some(pointer) = ui.input(|input| input.pointer.latest_pos()) else {
                self.drag = Some(drag);
                return FocusUpdate::Idle;
            };
            let Some(focus) = focus_from_drag(drag.start_focus_mm, drag.start_y, pointer.y) else {
                self.drag = Some(drag);
                return FocusUpdate::Idle;
            };
            if drag.last == Some(focus) {
                self.drag = Some(drag);
                return FocusUpdate::Idle;
            }
            drag.last = Some(focus);
            let scope = drag.scope;
            let camera = drag.camera;
            self.drag = Some(drag);
            return FocusUpdate::Edit { camera, focus, scope };
        }
        if pointer_over_widget {
            return FocusUpdate::Idle;
        }
        let Some(overlay) = overlay(project, look_through, camera, viewport) else {
            return FocusUpdate::Idle;
        };
        let Some(pointer) = response.hover_pos().or_else(|| response.interact_pointer_pos()) else {
            return FocusUpdate::Idle;
        };
        if pointer.distance(overlay.target_screen) > HANDLE_HIT_RADIUS {
            return FocusUpdate::Idle;
        }
        self.hover = true;
        if !ui.input(|input| input.pointer.primary_pressed()) {
            return FocusUpdate::Idle;
        }
        self.consumed_click = true;
        FocusUpdate::Press { camera: overlay.camera, focus_mm: overlay.distance.millimetres_f64(), pointer }
    }
}

/// One frame of the focus gizmo's inputs.
pub(crate) struct FocusInput<'a> {
    /// The frame's UI, for input state and painting.
    pub(crate) ui: &'a Ui,
    /// The viewport response whose pointer is read.
    pub(crate) response: &'a Response,
    /// The viewport rectangle in points.
    pub(crate) viewport: Rect,
    /// The camera the view draws with.
    pub(crate) camera: Camera,
    /// The document's cameras and placements.
    pub(crate) project: &'a Project,
    /// The authored camera this view looks through, if any.
    pub(crate) look_through: Option<Id>,
    /// Whether the orientation widget or another chrome surface owns the pointer.
    pub(crate) pointer_over_widget: bool,
}

/// The focus overlay of a view, or `None` in free view, for a missing camera or without a projection.
pub(crate) fn overlay(
    project: &Project,
    look_through: Option<Id>,
    camera: Camera,
    viewport: Rect,
) -> Option<FocusOverlay> {
    if !viewport.is_positive() {
        return None;
    }
    let id = look_through?;
    project.camera(id)?;
    let distance = focus_from_depth(camera.focus())?;
    let target = camera.eye() + camera.forward() * distance.millimetres_f64();
    let target_screen = screen_point(camera, viewport, target)?;
    let handle = Rect::from_center_size(target_screen, Vec2::splat(HANDLE_HALF * 2.0));
    Some(FocusOverlay { camera: id, target, target_screen, distance, handle })
}

/// Paints the focus marker and its readable distance, answering the overlay it drew.
///
/// The caller passes the camera mode's `look_through`; `None` paints nothing, so free view has no
/// overlay. The distance label is a localized message with the length in document units.
pub(crate) fn paint(
    ui: &Ui,
    project: &Project,
    look_through: Option<Id>,
    camera: Camera,
    viewport: Rect,
    hovered: bool,
) -> Option<FocusOverlay> {
    let overlay = overlay(project, look_through, camera, viewport)?;
    let painter = ui.painter().with_clip_rect(viewport);
    let accent = theme::accent(ui);
    let stroke = Stroke::new(if hovered { 2.0 } else { 1.5 }, accent);
    let at = overlay.target_screen;
    painter.line_segment([egui::pos2(at.x - RETICLE_HALF, at.y), egui::pos2(at.x - HANDLE_HALF - 2.0, at.y)], stroke);
    painter.line_segment([egui::pos2(at.x + HANDLE_HALF + 2.0, at.y), egui::pos2(at.x + RETICLE_HALF, at.y)], stroke);
    painter.line_segment([egui::pos2(at.x, at.y - RETICLE_HALF), egui::pos2(at.x, at.y - HANDLE_HALF - 2.0)], stroke);
    painter.line_segment([egui::pos2(at.x, at.y + HANDLE_HALF + 2.0), egui::pos2(at.x, at.y + RETICLE_HALF)], stroke);
    let fill = theme::at_opacity(accent, if hovered { 60 } else { 32 });
    painter.rect_filled(overlay.handle, 2.0, fill);
    painter.rect_stroke(overlay.handle, 2.0, Stroke::new(2.0, accent), StrokeKind::Inside);
    let lang = language(ui.ctx());
    let label = Message::FocusDistance.with(lang, [overlay.distance.to_string()]);
    paint_label(&painter, viewport, at, &label, ui);
    Some(overlay)
}

/// The nearest solid surface along the camera's aim ray, converted to a valid focus distance.
pub(crate) fn nearest_focus(camera: Camera, frame: &SceneFrame) -> Option<Length> {
    let ray = Ray::new(camera.eye(), camera.forward())?;
    let distance = frame.solid_hit_distance(ray)?;
    focus_from_depth(distance)
}

/// The focus depth of a picked world point: its distance along the camera's aim axis.
pub(crate) fn focus_from_point(camera: Camera, point: DVec3) -> Option<Length> {
    focus_from_depth((point - camera.eye()).dot(camera.forward()))
}

/// The nearest surface hit by a viewport ray, measured as depth along the camera's aim axis.
pub(crate) fn focus_from_ray_hit(camera: Camera, ray: Ray, frame: &SceneFrame) -> Option<Length> {
    let distance = frame.solid_hit_distance(ray)?;
    focus_from_point(camera, ray.origin() + ray.direction() * distance)
}

/// Clamps a positive depth in millimetres to the model's lens range and stores it as a length.
pub(crate) fn focus_from_depth(depth_mm: f64) -> Option<Length> {
    if !depth_mm.is_finite() || depth_mm <= 0.0 {
        return None;
    }
    Length::from_millimetres_f64(depth_mm.clamp(MIN_FOCUS_MM, MAX_FOCUS_MM))
}

/// The focus distance a vertical cube drag asks for, clamped to the lens range.
pub(crate) fn focus_from_drag(start_focus_mm: f64, start_y: f32, current_y: f32) -> Option<Length> {
    if !start_focus_mm.is_finite() || start_focus_mm <= 0.0 || !start_y.is_finite() || !current_y.is_finite() {
        return None;
    }
    let value = start_focus_mm * (f64::from(start_y - current_y) * DRAG_RATE).exp();
    if value.is_nan() {
        return None;
    }
    let millimetres = if value.is_infinite() {
        if value > 0.0 { MAX_FOCUS_MM } else { MIN_FOCUS_MM }
    } else {
        value.clamp(MIN_FOCUS_MM, MAX_FOCUS_MM)
    };
    Length::from_millimetres_f64(millimetres)
}

/// The same lens with its focus distance replaced, keeping aperture and film height.
pub(crate) fn lens_with_focus(lens: CameraLens, focus: Length) -> Option<CameraLens> {
    CameraLens::with_sensor_height(lens.aperture(), focus, lens.sensor_height()).ok()
}

/// Draws the distance next to the focus cube on a quiet plate, kept inside the view.
fn paint_label(painter: &egui::Painter, rect: Rect, anchor: Pos2, label: &str, ui: &Ui) {
    let galley = painter.layout_no_wrap(label.to_owned(), FontId::proportional(12.0), theme::text(ui));
    let size = galley.size() + LABEL_PADDING * 2.0;
    let mut at = anchor + LABEL_OFFSET;
    if at.x + size.x > rect.right() {
        at.x = anchor.x - size.x - LABEL_OFFSET.x;
    }
    if at.y + size.y > rect.bottom() {
        at.y = anchor.y - size.y - LABEL_OFFSET.y;
    }
    let at = egui::pos2(at.x.max(rect.left()), at.y.max(rect.top()));
    let background = theme::at_opacity(theme::chrome(ui), 82);
    painter.rect_filled(Rect::from_min_size(at, size), 3.0, background);
    painter.galley(at + LABEL_PADDING, galley, theme::text(ui));
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use eframe::egui;
    use egui::{Pos2, RawInput, Rect, Vec2};
    use geom::{DQuat, DVec3};
    use model::{CameraProjection, Placement};
    use testkit::sample_project;

    use super::*;

    fn viewport() -> Rect {
        Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))
    }

    fn camera_project() -> (Project, Id, Camera) {
        let mut project = sample_project();
        let root = project.root().id();
        let placement =
            Placement::new(DVec3::new(0.0, 0.0, 1_000.0), DQuat::IDENTITY).expect("a camera above the origin");
        let camera = project.add_camera(root, "Camera", placement, CameraProjection::DEFAULT).expect("camera");
        let lens = CameraLens::new(
            Length::from_millimetres(45).expect("aperture"),
            Length::from_millimetres(2_000).expect("focus"),
        )
        .expect("lens");
        project.set_camera_lens(camera, lens).expect("lens set");
        let scene_camera = crate::scene_build::camera_by_id(&project, camera).expect("camera by id");
        (project, camera, scene_camera)
    }

    #[test]
    fn the_overlay_is_drawn_only_looking_through_an_authored_camera() {
        let (project, camera_id, camera) = camera_project();
        assert!(overlay(&project, None, camera, viewport()).is_none(), "free view draws no focus overlay");
        let shown = overlay(&project, Some(camera_id), camera, viewport()).expect("camera view draws the focus");
        assert_eq!(shown.camera, camera_id);
        assert_eq!(shown.distance, Length::from_millimetres(2_000).expect("the stored focus"));
        let centre = viewport().center();
        assert!(
            (shown.target_screen - centre).length() < 1.0e-3,
            "the aim point projects to the centre: {:?}",
            shown.target_screen
        );
        assert_eq!(shown.target, DVec3::new(0.0, 0.0, -1_000.0), "2 m along -Z from the eye at z=1 m");

        // The painted frame draws the distance text in camera view and nothing in free view.
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        ui::set_language(&ctx, text::Lang::En);
        let draw = |look_through| {
            let mut output = ctx.run_ui(RawInput { screen_rect: Some(viewport()), ..Default::default() }, |ui| {
                let _ = paint(ui, &project, look_through, camera, viewport(), false);
            });
            let words = crate::test_support::drawn_text(&output.shapes);
            output.textures_delta.clear();
            words
        };
        assert!(draw(None).is_empty(), "free view paints no label");
        let words = draw(Some(camera_id));
        assert!(
            words.iter().any(|word| word == &Message::FocusDistance.with(text::Lang::En, ["2000 mm"])),
            "camera view paints the readable distance: {words:?}"
        );
    }

    #[test]
    fn the_drag_pushes_focus_farther_up_and_clamps_to_the_lens_range() {
        let start = 1_200.0;
        let up = focus_from_drag(start, 300.0, 200.0).expect("upward drag");
        let down = focus_from_drag(start, 200.0, 300.0).expect("downward drag");
        assert!(up.millimetres_f64() > start, "dragging up moves the focus away");
        assert!(down.millimetres_f64() < start, "dragging down brings it nearer");
        assert_eq!(
            focus_from_drag(start, 200.0, 200.0).expect("still"),
            Length::from_millimetres(1_200).expect("1200")
        );

        let far = focus_from_drag(start, 100_000.0, -100_000.0).expect("far drag");
        assert_eq!(far.millimetres_f64(), MAX_FOCUS_MM, "the far end clamps to one kilometre");
        let near = focus_from_drag(start, -100_000.0, 100_000.0).expect("near drag");
        assert_eq!(near.millimetres_f64(), MIN_FOCUS_MM, "the near end clamps to one millimetre");
        assert!(focus_from_drag(f64::NAN, 0.0, 1.0).is_none());
        assert!(focus_from_drag(start, f32::NAN, 1.0).is_none());
        assert!(focus_from_depth(0.0).is_none() && focus_from_depth(f64::NAN).is_none());
    }

    #[test]
    fn a_pick_derives_focus_from_the_point_depth_not_its_euclidean_distance() {
        let (_, _, camera) = camera_project();
        // Directly on the aim axis 2 m ahead.
        let straight = focus_from_point(camera, DVec3::new(0.0, 0.0, -1_000.0)).expect("on axis");
        assert_eq!(straight, Length::from_millimetres(2_000).expect("2 m"));
        // Off to the side at the same depth: the focus plane is perpendicular to the aim axis.
        let side = focus_from_point(camera, DVec3::new(500.0, 0.0, -1_000.0)).expect("beside the axis");
        assert_eq!(side, straight, "an off-axis surface keeps its depth along the aim axis");
        // Behind the camera is not a focus distance.
        assert!(focus_from_point(camera, DVec3::new(0.0, 0.0, 2_000.0)).is_none());
        // Closer than the lens minimum clamps to 1 mm, not to zero.
        let close = focus_from_point(camera, DVec3::new(0.0, 0.0, 999.5)).expect("just ahead");
        assert_eq!(close.millimetres_f64(), MIN_FOCUS_MM);
        assert_eq!(
            lens_with_focus(camera_lens(), Length::from_millimetres(3_000).expect("focus")),
            Some(
                CameraLens::with_sensor_height(
                    Length::from_millimetres(45).expect("aperture"),
                    Length::from_millimetres(3_000).expect("focus"),
                    Length::from_millimetres(24).expect("sensor")
                )
                .expect("lens")
            )
        );
    }

    fn camera_lens() -> CameraLens {
        CameraLens::new(
            Length::from_millimetres(45).expect("aperture"),
            Length::from_millimetres(2_000).expect("focus"),
        )
        .expect("lens")
    }

    #[test]
    fn a_drag_on_the_cube_edits_focus_inside_one_scope_until_release() {
        use engine::Session;
        use engine::scene_cmds::CAMERA_LENS_SET_ID;

        let (project, camera_id, camera) = camera_project();
        let mut session = Session::with_directory(project.clone(), testkit::sample_catalog());
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let view = viewport();
        let centre = view.center();
        let mut gizmo = FocusGizmo::default();
        let frame = |events: Vec<egui::Event>, gizmo: &mut FocusGizmo| {
            let mut update = FocusUpdate::Idle;
            let mut output = ctx.run_ui(RawInput { screen_rect: Some(view), events, ..Default::default() }, |ui| {
                let (_, response) = ui.allocate_exact_size(view.size(), egui::Sense::click_and_drag());
                update = gizmo.update(FocusInput {
                    ui,
                    response: &response,
                    viewport: view,
                    camera,
                    project: &project,
                    look_through: Some(camera_id),
                    pointer_over_widget: false,
                });
            });
            output.textures_delta.clear();
            update
        };
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        assert_eq!(frame(Vec::new(), &mut gizmo), FocusUpdate::Idle, "the first frame registers the viewport");
        assert_eq!(frame(vec![egui::Event::PointerMoved(centre)], &mut gizmo), FocusUpdate::Idle);
        assert!(gizmo.hovered(), "the pointer rests on the cube");
        let started = frame(vec![egui::Event::PointerMoved(centre), press(centre, true)], &mut gizmo);
        let FocusUpdate::Press { camera: pressed_camera, focus_mm, pointer } = started else {
            panic!("a press on the cube must start a drag: {started:?}");
        };
        assert_eq!((pressed_camera, focus_mm), (camera_id, 2_000.0));
        let scope = session.edit_scope();
        gizmo.begin(camera_id, scope, focus_mm, pointer);
        let mut last = Length::from_millimetres(2_000).expect("initial focus");
        for lift in [60.0_f32, 120.0_f32] {
            let moved = centre - Vec2::new(0.0, lift);
            let update = frame(vec![egui::Event::PointerMoved(moved)], &mut gizmo);
            let FocusUpdate::Edit { camera: edited, focus, scope: edited_scope } = update else {
                panic!("a live drag must ask for a new focus: {update:?}");
            };
            assert_eq!(edited, camera_id);
            assert_eq!(edited_scope, scope, "every frame writes inside the press's one scope");
            assert!(focus.millimetres_f64() > last.millimetres_f64(), "lifting the cube pushes the focus away");
            last = focus;
            let lens = lens_with_focus(camera_lens(), focus).expect("a valid lens");
            let params = serde_json::to_value(engine::CameraLensSet { camera: camera_id, lens }).expect("params");
            session.dispatch_in(scope, CAMERA_LENS_SET_ID, &params).expect("the drag writes");
        }
        let release = frame(vec![press(centre - Vec2::new(0.0, 120.0), false)], &mut gizmo);
        assert_eq!(release, FocusUpdate::Release, "the release closes the drag");
        session.end_edit();
        assert!(session.project().camera(camera_id).expect("camera").lens().focus().millimetres_f64() > 2_000.0);
        session.undo().expect("one undo returns the whole drag");
        assert_eq!(
            session.project().camera(camera_id).expect("camera").lens().focus(),
            Length::from_millimetres(2_000).expect("the original focus is back")
        );
    }
}
