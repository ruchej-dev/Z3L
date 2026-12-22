//! The camera focus overlay and target gizmos (U227, U232).
//!
//! Focus is a camera lens property, so it is read from the document and written through
//! `camera.lens.set` like every other lens field. The viewport draws the focus target only while a
//! view looks through an authored camera: a reticle and a cube at the point the lens focuses on,
//! with the distance printed beside it, and no overlay at all in free view. Dragging the cube up
//! moves the focus plane away and down brings it nearer, one edit scope and one undo entry per drag;
//! the drag catches a solid surface the aim ray crosses rather than only bumping a number.
//!
//! When that camera is selected, a separate aim-target ring is shown around the centre handle. It
//! is dragged across the camera frame and focuses on the solid surface under it, through the same
//! `camera.lens.set` scope. Auto-focus and the viewport pick resolve a surface hit with the shared
//! frame ray cast and clamp the derived depth to the camera lens range before the shell dispatches
//! the lens command.

use eframe::egui::{self, FontId, Pos2, Rect, Response, Stroke, Ui, Vec2};
use egui::StrokeKind;
use engine::EditScope;
use geom::DVec3;
use model::{CameraLens, Id, Project};
use scene::{Camera, Ray, SceneFrame};
use text::Message;
use ui::{language, theme};
use units::Length;

use crate::gizmo_math::{ray_to, screen_point};

/// Half-size of the drawn focus cube, in points.
const HANDLE_HALF: f32 = 7.0;
/// Pointer radius that grabs the cube, in points (a 28 pt target with slack).
const HANDLE_HIT_RADIUS: f32 = 14.0;
/// Half-length of the reticle arms around the focus point, in points.
const RETICLE_HALF: f32 = 20.0;
/// Radius of the separate aim-target ring drawn only for the selected camera, in points.
const TARGET_RING_RADIUS: f32 = 25.0;
/// Outer pointer radius that grabs the aim-target ring, in points.
const TARGET_HIT_RADIUS: f32 = 36.0;
/// Half-length of the tick marks around the aim-target ring, in points.
const TARGET_TICK_HALF: f32 = 4.0;
/// Gap between the cube and the distance label, in points.
const LABEL_OFFSET: Vec2 = Vec2::new(18.0, 10.0);
/// Padding inside the distance label, in points.
const LABEL_PADDING: Vec2 = Vec2::new(5.0, 3.0);
/// Focus multiplier per point of upward drag: a gentle exponential so zooming out never runs away.
const DRAG_RATE: f64 = 0.005;
/// Share of the focus distance within which a drag catches a solid surface along the aim ray.
const SNAP_CATCH_SHARE: f64 = 0.04;
/// Smallest catch band in millimetres, so a very near focus still catches a nearby surface.
const SNAP_CATCH_MIN_MM: f64 = 4.0;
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
    /// A press landed on the centre cube: the shell mints one edit scope and begins a centre drag.
    Press {
        /// The camera whose focus the drag edits.
        camera: Id,
        /// The distance the drag starts from, in millimetres.
        focus_mm: f64,
        /// Where the press started, in viewport points.
        pointer: Pos2,
    },
    /// A press landed on the aim-target ring: the shell mints one edit scope and begins a target drag.
    PressTarget {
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

/// Which handle the live drag is moving.
#[derive(Clone, Debug)]
enum DragKind {
    /// The centre cube: vertical drag along the aim axis with a surface catch.
    Centre { start_focus_mm: f64, start_y: f32, last: Option<Length>, surfaces: Vec<f64> },
    /// The aim-target ring: focus on the solid surface under the pointer.
    Target { pointer: Pos2, last: Option<Length> },
}

/// The drag in flight on a focus handle.
#[derive(Clone, Debug)]
struct FocusDrag {
    camera: Id,
    scope: EditScope,
    kind: DragKind,
}

/// The focus target gizmo's pointer state.
#[derive(Debug, Default)]
pub(crate) struct FocusGizmo {
    drag: Option<FocusDrag>,
    hover: bool,
    target_hover: bool,
    consumed_click: bool,
}

impl FocusGizmo {
    /// Whether a focus drag owns the pointer, so no other gizmo may start.
    pub(crate) fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// The edit scope a live drag writes through, for Escape.
    pub(crate) fn scope(&self) -> Option<EditScope> {
        self.drag.as_ref().map(|drag| drag.scope)
    }

    /// Whether the pointer rests on the centre cube.
    pub(crate) fn hovered(&self) -> bool {
        self.hover
    }

    /// Whether the pointer rests on the aim-target ring.
    pub(crate) fn target_hovered(&self) -> bool {
        self.target_hover
    }

    /// Where the aim-target ring is drawn while its drag is live, or `None` when idle.
    pub(crate) fn target_pointer(&self) -> Option<Pos2> {
        self.drag.as_ref().and_then(|drag| match drag.kind {
            DragKind::Target { pointer, .. } => Some(pointer),
            DragKind::Centre { .. } => None,
        })
    }

    /// Whether the last frame consumed the click on a focus handle.
    pub(crate) fn consumed_click(&self) -> bool {
        self.consumed_click
    }

    /// Starts a drag on the centre cube inside the scope the press minted.
    pub(crate) fn begin(&mut self, camera: Id, scope: EditScope, focus_mm: f64, pointer: Pos2, surfaces: Vec<f64>) {
        self.drag = Some(FocusDrag {
            camera,
            scope,
            kind: DragKind::Centre { start_focus_mm: focus_mm, start_y: pointer.y, last: None, surfaces },
        });
    }

    /// Starts a drag on the aim-target ring inside the scope the press minted.
    pub(crate) fn begin_target(&mut self, camera: Id, scope: EditScope, pointer: Pos2) {
        self.drag = Some(FocusDrag { camera, scope, kind: DragKind::Target { pointer, last: None } });
    }

    /// Ends a drag; a cancelled drag has already rolled its scope back.
    pub(crate) fn cancel(&mut self) {
        self.drag = None;
        self.hover = false;
        self.target_hover = false;
    }

    /// Reads the pointer over the focus handles in a camera view.
    ///
    /// The overlay and hit tests exist only when `look_through` names an authored camera that the
    /// project still holds; free view answers [`FocusUpdate::Idle`] and draws nothing. The target
    /// ring is offered only while that camera is selected.
    pub(crate) fn update(&mut self, input: FocusInput<'_>) -> FocusUpdate {
        let FocusInput {
            ui,
            response,
            viewport,
            camera,
            project,
            look_through,
            pointer_over_widget,
            frame,
            camera_selected,
        } = input;
        self.consumed_click = false;
        self.hover = false;
        self.target_hover = false;
        if let Some(mut drag) = self.drag.take() {
            self.consumed_click = true;
            if look_through != Some(drag.camera) || project.camera(drag.camera).is_none() {
                return FocusUpdate::Release;
            }
            let down = ui.input(|input| input.pointer.primary_down());
            if !down {
                return FocusUpdate::Release;
            }
            let Some(pointer) = ui.input(|input| input.pointer.latest_pos()) else {
                self.drag = Some(drag);
                return FocusUpdate::Idle;
            };
            let next = match &mut drag.kind {
                DragKind::Centre { start_focus_mm, start_y, last, surfaces } => {
                    let Some(raw) = focus_from_drag(*start_focus_mm, *start_y, pointer.y) else {
                        self.drag = Some(drag);
                        return FocusUpdate::Idle;
                    };
                    let focus = snap_focus_to_surface(raw, surfaces).unwrap_or(raw);
                    if *last == Some(focus) {
                        self.drag = Some(drag);
                        return FocusUpdate::Idle;
                    }
                    *last = Some(focus);
                    Some(focus)
                }
                DragKind::Target { pointer: marker, last } => {
                    *marker = pointer;
                    let Some(focus) = target_focus_from_pointer(camera, viewport, pointer, frame) else {
                        self.drag = Some(drag);
                        return FocusUpdate::Idle;
                    };
                    if *last == Some(focus) {
                        self.drag = Some(drag);
                        return FocusUpdate::Idle;
                    }
                    *last = Some(focus);
                    Some(focus)
                }
            };
            let Some(focus) = next else {
                self.drag = Some(drag);
                return FocusUpdate::Idle;
            };
            let (camera, scope) = (drag.camera, drag.scope);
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
        let distance = pointer.distance(overlay.target_screen);
        if distance <= HANDLE_HIT_RADIUS {
            self.hover = true;
            if !ui.input(|input| input.pointer.primary_pressed()) {
                return FocusUpdate::Idle;
            }
            self.consumed_click = true;
            return FocusUpdate::Press {
                camera: overlay.camera,
                focus_mm: overlay.distance.millimetres_f64(),
                pointer,
            };
        }
        if camera_selected && distance <= TARGET_HIT_RADIUS {
            self.target_hover = true;
            if !ui.input(|input| input.pointer.primary_pressed()) {
                return FocusUpdate::Idle;
            }
            self.consumed_click = true;
            return FocusUpdate::PressTarget {
                camera: overlay.camera,
                focus_mm: overlay.distance.millimetres_f64(),
                pointer,
            };
        }
        FocusUpdate::Idle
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
    /// The drawn scene, for the surface catch and the aim-target pick.
    pub(crate) frame: &'a SceneFrame,
    /// Whether the look-through camera is the selected node, which shows the target ring.
    pub(crate) camera_selected: bool,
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

/// Paints the focus marker, the optional aim-target ring and its readable distance.
///
/// `target_pointer` is where the aim-target ring follows a live drag; `None` draws it around the
/// focus centre. `selected_camera` gates the ring so it appears only with a selected camera.
#[allow(clippy::too_many_arguments, reason = "one overlay's view, paints and pointer state")]
pub(crate) fn paint(
    ui: &Ui,
    project: &Project,
    look_through: Option<Id>,
    camera: Camera,
    viewport: Rect,
    hovered: bool,
    selected_camera: bool,
    target_hovered: bool,
    target_pointer: Option<Pos2>,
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
    if selected_camera {
        let marker = target_pointer.unwrap_or(at);
        let ring_stroke = Stroke::new(if target_hovered || target_pointer.is_some() { 2.5 } else { 2.0 }, accent);
        painter.circle_stroke(marker, TARGET_RING_RADIUS, ring_stroke);
        if target_pointer.is_some() || target_hovered {
            painter.circle_filled(marker, TARGET_RING_RADIUS, theme::at_opacity(accent, 24));
        }
        for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            let inner = egui::pos2(marker.x + dx * TARGET_RING_RADIUS, marker.y + dy * TARGET_RING_RADIUS);
            let outer = egui::pos2(
                marker.x + dx * (TARGET_RING_RADIUS + TARGET_TICK_HALF),
                marker.y + dy * (TARGET_RING_RADIUS + TARGET_TICK_HALF),
            );
            painter.line_segment([inner, outer], ring_stroke);
        }
    }
    let lang = language(ui.ctx());
    let label = Message::FocusDistance.with(lang, [overlay.distance.to_string()]);
    let anchor = if let Some(pointer) = target_pointer { pointer } else { at };
    paint_label(&painter, viewport, anchor, &label, ui);
    Some(overlay)
}

/// The nearest solid surface along the camera's aim ray, converted to a valid focus distance.
pub(crate) fn nearest_focus(camera: Camera, frame: &SceneFrame) -> Option<Length> {
    let ray = Ray::new(camera.eye(), camera.forward())?;
    let distance = frame.solid_hit_distance(ray)?;
    focus_from_depth(distance)
}

/// Every solid surface crossing the camera's aim ray, nearest first, in millimetres from the eye.
pub(crate) fn surface_depths(camera: Camera, frame: &SceneFrame) -> Vec<f64> {
    let Some(ray) = Ray::new(camera.eye(), camera.forward()) else {
        return Vec::new();
    };
    frame.solid_hit_depths(ray)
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

/// The focus depth of the solid surface under `pointer` in the camera frame.
pub(crate) fn target_focus_from_pointer(
    camera: Camera,
    viewport: Rect,
    pointer: Pos2,
    frame: &SceneFrame,
) -> Option<Length> {
    if !viewport.is_positive() {
        return None;
    }
    let ray = ray_to(pointer, viewport, camera);
    focus_from_ray_hit(camera, ray, frame)
}

/// Catches the focus on a solid surface the aim ray crosses when the drag is close to it.
///
/// A drag within [`SNAP_CATCH_SHARE`] of its own distance keeps the surface's exact depth, so
/// passing over an object catches it instead of only changing a number (U232). Moving beyond the
/// band leaves the surface again.
pub(crate) fn snap_focus_to_surface(focus: Length, surfaces: &[f64]) -> Option<Length> {
    let value = focus.millimetres_f64();
    if !value.is_finite() || value <= 0.0 {
        return None;
    }
    let band = (value * SNAP_CATCH_SHARE).max(SNAP_CATCH_MIN_MM);
    let candidate = surfaces
        .iter()
        .copied()
        .filter(|hit| hit.is_finite() && *hit > 0.0)
        .filter(|hit| (*hit - value).abs() <= band)
        .min_by(|a, b| (*a - value).abs().total_cmp(&(*b - value).abs()))?;
    focus_from_depth(candidate)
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

/// Draws the distance next to the focus marker on a quiet plate, kept inside the view.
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
    use model::{CameraProjection, Container, Geometry, Placement, Project};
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

    /// A camera above a 100 mm cube with the frame the viewport would draw.
    fn focus_scene() -> (Project, Id, Camera, SceneFrame) {
        let root = Container::new(Id::new(1).expect("root id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        let cube_mesh = testkit::cube_mesh(testkit::millimetres(100));
        project.add_object(root, "Cube", Placement::IDENTITY, Geometry::mesh(cube_mesh)).expect("cube");
        let placement =
            Placement::new(DVec3::new(0.0, 0.0, 1_000.0), DQuat::IDENTITY).expect("a camera above the origin");
        let camera = project.add_camera(root, "Camera", placement, CameraProjection::DEFAULT).expect("camera");
        let lens = CameraLens::new(
            Length::from_millimetres(45).expect("aperture"),
            Length::from_millimetres(1_200).expect("focus"),
        )
        .expect("lens");
        project.set_camera_lens(camera, lens).expect("lens set");
        let session = engine::Session::with_directory(project.clone(), testkit::sample_catalog());
        let mut cache = mesh::EvaluationCache::new();
        let mut kernel = kernel_truck::TruckKernel::new();
        let frame = crate::scene_build::evaluate(&mut cache, &mut kernel, &session, &ui::ViewFlags::default(), None)
            .expect("the scene evaluates")
            .frame;
        let scene_camera = crate::scene_build::camera_by_id(session.project(), camera).expect("camera by id");
        (project, camera, scene_camera, frame)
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
                let _ = paint(ui, &project, look_through, camera, viewport(), false, false, false, None);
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
    fn the_centre_drag_catches_a_surface_the_aim_ray_crosses() {
        let raw = Length::from_millimetres(1_850).expect("raw focus");
        let surfaces = [950.0, 1_900.0];
        assert_eq!(
            snap_focus_to_surface(raw, &surfaces),
            Some(Length::from_millimetres(1_900).expect("the surface")),
            "within the catch band the drag lands on the surface's exact depth"
        );
        assert_eq!(
            snap_focus_to_surface(Length::from_millimetres(1_400).expect("raw"), &surfaces),
            None,
            "well away from every surface the drag stays continuous"
        );
        assert_eq!(snap_focus_to_surface(raw, &[f64::NAN, 0.0, -4.0]), None);

        let (_, _, camera, frame) = focus_scene();
        let depths = surface_depths(camera, &frame);
        assert_eq!(depths.len(), 2, "the aim ray crosses the cube's near and far faces: {depths:?}");
        assert!((depths[0] - 950.0).abs() < 0.01, "the near face is 950 mm from the eye at z=1000");
        assert!((depths[1] - 1_050.0).abs() < 0.01, "the far face is 1050 mm away");
    }

    #[test]
    fn a_pick_derives_focus_from_the_point_depth_not_its_euclidean_distance() {
        let (_, _, camera) = camera_project();
        let straight = focus_from_point(camera, DVec3::new(0.0, 0.0, -1_000.0)).expect("on axis");
        assert_eq!(straight, Length::from_millimetres(2_000).expect("2 m"));
        let side = focus_from_point(camera, DVec3::new(500.0, 0.0, -1_000.0)).expect("beside the axis");
        assert_eq!(side, straight, "an off-axis surface keeps its depth along the aim axis");
        assert!(focus_from_point(camera, DVec3::new(0.0, 0.0, 2_000.0)).is_none());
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

        let (project, camera_id, camera, frame) = focus_scene();
        let mut session = Session::with_directory(project.clone(), testkit::sample_catalog());
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let view = viewport();
        let centre = view.center();
        let mut gizmo = FocusGizmo::default();
        let frame_of = |events: Vec<egui::Event>, gizmo: &mut FocusGizmo| {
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
                    frame: &frame,
                    camera_selected: true,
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
        assert_eq!(frame_of(Vec::new(), &mut gizmo), FocusUpdate::Idle, "the first frame registers the viewport");
        assert_eq!(frame_of(vec![egui::Event::PointerMoved(centre)], &mut gizmo), FocusUpdate::Idle);
        assert!(gizmo.hovered(), "the pointer rests on the cube");
        let started = frame_of(vec![egui::Event::PointerMoved(centre), press(centre, true)], &mut gizmo);
        let FocusUpdate::Press { camera: pressed_camera, focus_mm, pointer } = started else {
            panic!("a press on the cube must start a drag: {started:?}");
        };
        assert_eq!((pressed_camera, focus_mm), (camera_id, 1_200.0));
        let scope = session.edit_scope();
        gizmo.begin(camera_id, scope, focus_mm, pointer, surface_depths(camera, &frame));
        // Dragging down 40 pt asks for 982 mm raw, within the catch band of the cube's near face at
        // 950 mm, so the drag lands on the surface's exact depth.
        let down = centre + Vec2::new(0.0, 40.0);
        let update = frame_of(vec![egui::Event::PointerMoved(down)], &mut gizmo);
        let FocusUpdate::Edit { camera: edited, focus, scope: edited_scope } = update else {
            panic!("a live drag must ask for a new focus: {update:?}");
        };
        assert_eq!(edited, camera_id);
        assert_eq!(edited_scope, scope, "every frame writes inside the press's one scope");
        assert_eq!(focus.millimetres_f64(), 950.0, "the drag catches the cube's near face");
        let lens = lens_with_focus(camera_lens(), focus).expect("a valid lens");
        let params = serde_json::to_value(engine::CameraLensSet { camera: camera_id, lens }).expect("params");
        session.dispatch_in(scope, CAMERA_LENS_SET_ID, &params).expect("the drag writes");
        // Moving well beyond the catch band stays continuous and pushes the focus farther away.
        let up = centre - Vec2::new(0.0, 120.0);
        let update = frame_of(vec![egui::Event::PointerMoved(up)], &mut gizmo);
        let FocusUpdate::Edit { focus, scope: edited_scope, .. } = update else {
            panic!("a live drag must ask for a new focus: {update:?}");
        };
        assert_eq!(edited_scope, scope);
        assert!(focus.millimetres_f64() > 1_500.0, "lifting the cube pushes the focus away: {focus:?}");
        let lens = lens_with_focus(camera_lens(), focus).expect("a valid lens");
        let params = serde_json::to_value(engine::CameraLensSet { camera: camera_id, lens }).expect("params");
        session.dispatch_in(scope, CAMERA_LENS_SET_ID, &params).expect("the drag writes");
        let release = frame_of(vec![press(up, false)], &mut gizmo);
        assert_eq!(release, FocusUpdate::Release, "the release closes the drag");
        session.end_edit();
        assert!(session.project().camera(camera_id).expect("camera").lens().focus().millimetres_f64() > 1_500.0);
        session.undo().expect("one undo returns the whole drag");
        assert_eq!(
            session.project().camera(camera_id).expect("camera").lens().focus(),
            Length::from_millimetres(1_200).expect("the original focus is back")
        );
    }

    #[test]
    fn the_aim_target_ring_exists_only_for_a_selected_camera_and_focuses_under_the_pointer() {
        use engine::scene_cmds::CAMERA_LENS_SET_ID;

        let (project, camera_id, camera, frame) = focus_scene();
        let mut session = engine::Session::with_directory(project.clone(), testkit::sample_catalog());
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let view = viewport();
        let centre = view.center();
        let ring = centre + Vec2::new(0.0, TARGET_RING_RADIUS);
        let mut gizmo = FocusGizmo::default();
        let frame_of = |events: Vec<egui::Event>, selected: bool, gizmo: &mut FocusGizmo| {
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
                    frame: &frame,
                    camera_selected: selected,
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
        assert_eq!(frame_of(Vec::new(), true, &mut gizmo), FocusUpdate::Idle);
        // The ring is offered only for the selected camera.
        assert_eq!(
            frame_of(vec![egui::Event::PointerMoved(ring), press(ring, true)], false, &mut gizmo),
            FocusUpdate::Idle,
            "an unselected camera shows no target ring and takes no press on it"
        );
        assert!(!gizmo.target_hovered());
        let started = frame_of(vec![egui::Event::PointerMoved(ring), press(ring, true)], true, &mut gizmo);
        let FocusUpdate::PressTarget { camera: pressed_camera, focus_mm, pointer } = started else {
            panic!("a press on the selected camera's target ring must start a target drag: {started:?}");
        };
        assert_eq!((pressed_camera, focus_mm), (camera_id, 1_200.0));
        let scope = session.edit_scope();
        gizmo.begin_target(camera_id, scope, pointer);
        // Move the marker off centre over the cube face at z=50, 950 mm down the aim axis.
        let off_centre = centre + Vec2::new(20.0, -10.0);
        let update = frame_of(vec![egui::Event::PointerMoved(off_centre)], true, &mut gizmo);
        let FocusUpdate::Edit { camera: edited, focus, scope: edited_scope } = update else {
            panic!("a target drag over the cube must write its depth: {update:?}");
        };
        assert_eq!((edited, edited_scope), (camera_id, scope));
        assert_eq!(focus, Length::from_millimetres(950).expect("the cube face depth"));
        let lens = lens_with_focus(camera_lens(), focus).expect("a valid lens");
        let params = serde_json::to_value(engine::CameraLensSet { camera: camera_id, lens }).expect("params");
        session.dispatch_in(scope, CAMERA_LENS_SET_ID, &params).expect("the target drag writes");
        assert_eq!(gizmo.target_pointer(), Some(off_centre), "the ring follows the pointer while dragging");
        // Empty space above the cube leaves the focus where it was.
        let empty = egui::pos2(off_centre.x, view.top() + 20.0);
        assert_eq!(frame_of(vec![egui::Event::PointerMoved(empty)], true, &mut gizmo), FocusUpdate::Idle);
        assert_eq!(gizmo.target_pointer(), Some(empty));
        let release = frame_of(vec![press(empty, false)], true, &mut gizmo);
        assert_eq!(release, FocusUpdate::Release);
        session.end_edit();
        assert_eq!(
            session.project().camera(camera_id).expect("camera").lens().focus(),
            Length::from_millimetres(950).expect("the target drag wrote one focus")
        );
        session.undo().expect("one undo returns the whole target drag");
        assert_eq!(
            session.project().camera(camera_id).expect("camera").lens().focus(),
            Length::from_millimetres(1_200).expect("the original focus is back")
        );
    }
}
