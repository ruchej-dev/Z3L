//! The camera focus overlay and target gizmos (U227, U232, U235, U236).
//!
//! Focus is a camera lens property, so it is read from the document and written through
//! `camera.lens.set` like every other lens field. A view looking through an authored camera draws
//! the focus target for that camera: a reticle and the aim-target cube at the point the lens focuses
//! on, a visual ray from the eye, and the distance printed beside it. A free/ordinary view draws the
//! same aim-target cube and ray for the selected camera (or the active render camera when none is
//! selected), projected into the view's own camera. Dragging the cube pans/tilts that camera around
//! its eye through `camera.aim.set`, and the drag catches focus on the nearest solid surface along
//! the new aim ray through the same one edit scope and one undo entry per drag.
//!
//! In the camera view, a separate aim-target ring is shown around the centre handle when that
//! camera is selected. It is dragged across the camera frame and focuses on the solid surface under
//! the pointer without rotating the camera, through the same `camera.lens.set` scope. Auto-focus and
//! the viewport pick resolve a surface hit with the shared frame ray cast and clamp the derived
//! depth to the camera lens range before the shell dispatches the lens command.

use eframe::egui::{self, FontId, Pos2, Rect, Response, Stroke, Ui, Vec2};
use egui::StrokeKind;
use engine::EditScope;
use geom::{DQuat, DVec3};
use model::{CameraLens, Id, Project};
use scene::{Camera, Ray, SceneFrame};
use text::Message;
use ui::{language, theme};
use units::Length;

use crate::gizmo_math::{ray_to, screen_point};

/// Bottom edge of the camera badge painted at the top of an authored-camera view, in points.
const CAMERA_BADGE_BOTTOM: f32 = 30.0;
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
/// Pan/tilt angle per point of aim-cube drag, in radians.
const AIM_RADIANS_PER_POINT: f64 = 0.005;
/// Distance along the new aim ray used as the non-coincident target the aim command names.
const AIM_TARGET_MM: f64 = 1_000.0;
/// Closest a tilt may come to looking straight up or down, so the aim keeps a level up vector.
const MAX_AIM_PITCH: f64 = std::f64::consts::FRAC_PI_2 - 0.02;
/// Smallest focus distance the model accepts, in millimetres.
const MIN_FOCUS_MM: f64 = 1.0;
/// Largest focus distance the model accepts, in millimetres.
const MAX_FOCUS_MM: f64 = 1_000_000.0;

/// The authored camera a view offers its aim marker for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FocusTarget {
    /// The camera whose aim and focus the marker edits.
    pub(crate) camera: Id,
    /// Whether the view looks through this camera (its U235 camera view), or is a free view.
    pub(crate) look_through: bool,
}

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
    /// The camera eye the aim ray leaves from, in world millimetres.
    pub(crate) eye: DVec3,
}

/// What one frame of the focus gizmo asks the shell to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum FocusUpdate {
    /// Nothing under the pointer and no drag live.
    Idle,
    /// A press landed on the aim cube: the shell mints one edit scope and begins an aim drag.
    Press {
        /// The camera whose aim and focus the drag edits.
        camera: Id,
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
    /// The live drag asks for this aim target and/or focus distance inside the edit scope.
    Edit {
        /// The camera whose aim or focus changes.
        camera: Id,
        /// The world aim target to write, when the aim cube turned the camera.
        aim: Option<[Length; 3]>,
        /// The validated focus distance to write, when the drag caught a surface.
        focus: Option<Length>,
        /// The drag's one undo scope.
        scope: EditScope,
    },
    /// The drag ended: the shell closes the edit scope.
    Release,
}

/// Which handle the live drag is moving.
#[derive(Clone, Debug)]
enum DragKind {
    /// The centre cube: pan/tilt around the eye, catching the nearest surface on the new aim ray.
    Aim { last_pointer: Pos2, last_target: Option<[Length; 3]>, last_focus: Option<Length> },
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
            DragKind::Aim { .. } => None,
        })
    }

    /// Whether the last frame consumed the click on a focus handle.
    pub(crate) fn consumed_click(&self) -> bool {
        self.consumed_click
    }

    /// Starts a drag on the aim cube inside the scope the press minted.
    pub(crate) fn begin_aim(&mut self, camera: Id, scope: EditScope, pointer: Pos2) {
        self.drag = Some(FocusDrag {
            camera,
            scope,
            kind: DragKind::Aim { last_pointer: pointer, last_target: None, last_focus: None },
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
        let FocusInput { ui, response, viewport, camera, project, target, pointer_over_widget, frame, camera_selected } =
            input;
        self.consumed_click = false;
        self.hover = false;
        self.target_hover = false;
        if let Some(mut drag) = self.drag.take() {
            self.consumed_click = true;
            let Some(view_target) = target else {
                return FocusUpdate::Release;
            };
            let Some(aim_camera) = aim_camera(project, view_target, camera) else {
                return FocusUpdate::Release;
            };
            if view_target.camera != drag.camera {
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
            let (aim, focus) = match &mut drag.kind {
                DragKind::Aim { last_pointer: last, last_target, last_focus } => {
                    let delta = pointer - *last;
                    if !delta.x.is_finite() || !delta.y.is_finite() || (delta.x == 0.0 && delta.y == 0.0) {
                        self.drag = Some(drag);
                        return FocusUpdate::Idle;
                    }
                    *last = pointer;
                    let Some(edit) = aim_edit(aim_camera, delta.x, delta.y, frame) else {
                        self.drag = Some(drag);
                        return FocusUpdate::Idle;
                    };
                    if *last_target == Some(edit.target) && *last_focus == edit.focus {
                        self.drag = Some(drag);
                        return FocusUpdate::Idle;
                    }
                    *last_target = Some(edit.target);
                    *last_focus = edit.focus;
                    (Some(edit.target), edit.focus)
                }
                DragKind::Target { pointer: marker, last } => {
                    *marker = pointer;
                    let Some(focus) = target_focus_from_pointer(aim_camera, viewport, pointer, frame) else {
                        self.drag = Some(drag);
                        return FocusUpdate::Idle;
                    };
                    if *last == Some(focus) {
                        self.drag = Some(drag);
                        return FocusUpdate::Idle;
                    }
                    *last = Some(focus);
                    (None, Some(focus))
                }
            };
            let (camera, scope) = (drag.camera, drag.scope);
            self.drag = Some(drag);
            return FocusUpdate::Edit { camera, aim, focus, scope };
        }
        if pointer_over_widget {
            return FocusUpdate::Idle;
        }
        let Some(overlay) = overlay(project, target, camera, viewport) else {
            return FocusUpdate::Idle;
        };
        let Some(view_target) = target else {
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
            return FocusUpdate::Press { camera: overlay.camera, pointer };
        }
        if view_target.look_through && camera_selected && distance <= TARGET_HIT_RADIUS {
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
    /// The authored camera this view offers its aim marker for, if any.
    pub(crate) target: Option<FocusTarget>,
    /// Whether the orientation widget or another chrome surface owns the pointer.
    pub(crate) pointer_over_widget: bool,
    /// The drawn scene, for the surface catch and the aim-target pick.
    pub(crate) frame: &'a SceneFrame,
    /// Whether the look-through camera is the selected node, which shows the target ring.
    pub(crate) camera_selected: bool,
}

/// The authored camera a target names, using the view camera in its own look-through view.
fn aim_camera(project: &Project, target: FocusTarget, view_camera: Camera) -> Option<Camera> {
    project.camera(target.camera)?;
    if target.look_through { Some(view_camera) } else { crate::scene_build::camera_by_id(project, target.camera) }
}

/// The focus overlay of a view, or `None` without a target, for a missing camera or projection.
pub(crate) fn overlay(
    project: &Project,
    target: Option<FocusTarget>,
    camera: Camera,
    viewport: Rect,
) -> Option<FocusOverlay> {
    if !viewport.is_positive() {
        return None;
    }
    let target = target?;
    let aim = aim_camera(project, target, camera)?;
    let distance = focus_from_depth(aim.focus())?;
    let target_point = aim.eye() + aim.forward() * distance.millimetres_f64();
    let target_screen = screen_point(camera, viewport, target_point)?;
    let handle = Rect::from_center_size(target_screen, Vec2::splat(HANDLE_HALF * 2.0));
    Some(FocusOverlay { camera: target.camera, target: target_point, target_screen, distance, handle, eye: aim.eye() })
}

/// Paints the focus marker, the optional aim-target ring and its readable distance.
///
/// `target_pointer` is where the aim-target ring follows a live drag; `None` draws it around the
/// focus centre. `selected_camera` gates the ring so it appears only with a selected camera.
#[allow(clippy::too_many_arguments, reason = "one overlay's view, paints and pointer state")]
pub(crate) fn paint(
    ui: &Ui,
    project: &Project,
    target: Option<FocusTarget>,
    camera: Camera,
    viewport: Rect,
    hovered: bool,
    selected_camera: bool,
    target_hovered: bool,
    target_pointer: Option<Pos2>,
) -> Option<FocusOverlay> {
    let target = target?;
    let overlay = overlay(project, Some(target), camera, viewport)?;
    let painter = ui.painter().with_clip_rect(viewport);
    let accent = theme::accent(ui);
    let stroke = Stroke::new(if hovered { 2.0 } else { 1.5 }, accent);
    let at = overlay.target_screen;
    // The aim ray runs from the camera eye to the target cube. In a look-through view the eye is
    // the viewer, so the world ray collapses to the reticle point; draw the same ray as a quiet
    // dashed guide from the camera badge at the top of the view down to the cube, and use the
    // projected eye origin whenever another view ever paints the overlay.
    let ray_ink = Stroke::new(1.0, theme::at_opacity(accent, 120));
    if target.look_through {
        if let Some(eye) = crate::gizmo_math::screen_point(camera, viewport, overlay.eye)
            && (eye - at).length() > 1.0
        {
            for (start, end) in crate::scene_gizmo::dashed(eye, at) {
                painter.line_segment([start, end], ray_ink);
            }
        } else if at.y > viewport.top() + CAMERA_BADGE_BOTTOM + 4.0 {
            let start = egui::pos2(at.x, viewport.top() + CAMERA_BADGE_BOTTOM + 2.0);
            let end = egui::pos2(at.x, at.y - HANDLE_HALF - 3.0);
            for (dash_start, dash_end) in crate::scene_gizmo::dashed(start, end) {
                painter.line_segment([dash_start, dash_end], ray_ink);
            }
        }
    } else if let Some(eye) = crate::gizmo_math::screen_point(camera, viewport, overlay.eye)
        && (eye - at).length() > 1.0
    {
        painter.line_segment([eye, at], Stroke::new(1.5, theme::at_opacity(accent, 160)));
    }
    painter.line_segment([egui::pos2(at.x - RETICLE_HALF, at.y), egui::pos2(at.x - HANDLE_HALF - 2.0, at.y)], stroke);
    painter.line_segment([egui::pos2(at.x + HANDLE_HALF + 2.0, at.y), egui::pos2(at.x + RETICLE_HALF, at.y)], stroke);
    painter.line_segment([egui::pos2(at.x, at.y - RETICLE_HALF), egui::pos2(at.x, at.y - HANDLE_HALF - 2.0)], stroke);
    painter.line_segment([egui::pos2(at.x, at.y + HANDLE_HALF + 2.0), egui::pos2(at.x, at.y + RETICLE_HALF)], stroke);
    let fill = theme::at_opacity(accent, if hovered { 60 } else { 32 });
    painter.rect_filled(overlay.handle, 2.0, fill);
    painter.rect_stroke(overlay.handle, 2.0, Stroke::new(2.0, accent), StrokeKind::Inside);
    if target.look_through && selected_camera {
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

/// Clamps a positive depth in millimetres to the model's lens range and stores it as a length.
pub(crate) fn focus_from_depth(depth_mm: f64) -> Option<Length> {
    if !depth_mm.is_finite() || depth_mm <= 0.0 {
        return None;
    }
    Length::from_millimetres_f64(depth_mm.clamp(MIN_FOCUS_MM, MAX_FOCUS_MM))
}

/// One aim-cube drag step: the new world target and the focus caught on the surface it points at.
#[derive(Clone, Copy, Debug, PartialEq)]
struct AimEdit {
    target: [Length; 3],
    focus: Option<Length>,
}

/// Pans/tilts `camera` around its eye by `(dx, dy)` points and catches the aimed surface.
///
/// Horizontal drag turns about world up; vertical drag tilts about the camera's right axis,
/// clamped short of the poles. The aim target sits [`AIM_TARGET_MM`] along the new forward ray.
/// Focus is the nearest solid crossing that new ray, or `None` when the ray meets nothing (the
/// focus distance stays where it was).
fn aim_edit(camera: Camera, dx: f32, dy: f32, frame: &SceneFrame) -> Option<AimEdit> {
    if !dx.is_finite() || !dy.is_finite() || !camera.eye().is_finite() {
        return None;
    }
    let eye = camera.eye();
    let pan = DQuat::from_axis_angle(DVec3::Z, -f64::from(dx) * AIM_RADIANS_PER_POINT);
    let panned = pan * camera.forward();
    let panned = panned.try_normalize()?;
    let pitch = panned.z.clamp(-1.0, 1.0).asin();
    let next_pitch = (pitch - f64::from(dy) * AIM_RADIANS_PER_POINT).clamp(-MAX_AIM_PITCH, MAX_AIM_PITCH);
    let right = panned.cross(DVec3::Z).try_normalize().or_else(|| camera.right().try_normalize())?;
    let tilt = DQuat::from_axis_angle(right, next_pitch - pitch);
    let forward = (tilt * panned).try_normalize()?;
    let point = eye + forward * AIM_TARGET_MM;
    let target = [
        Length::from_millimetres_f64(point.x)?,
        Length::from_millimetres_f64(point.y)?,
        Length::from_millimetres_f64(point.z)?,
    ];
    let ray = Ray::new(eye, forward)?;
    let focus = frame.solid_hit_distance(ray).and_then(focus_from_depth);
    Some(AimEdit { target, focus })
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
    fn the_overlay_is_drawn_for_a_target_camera_and_absent_without_one() {
        let (project, camera_id, camera) = camera_project();
        let look_through = FocusTarget { camera: camera_id, look_through: true };
        assert!(overlay(&project, None, camera, viewport()).is_none(), "no target draws no focus overlay");
        let shown = overlay(&project, Some(look_through), camera, viewport()).expect("camera view draws the focus");
        assert_eq!(shown.camera, camera_id);
        assert_eq!(shown.distance, Length::from_millimetres(2_000).expect("the stored focus"));
        let centre = viewport().center();
        assert!(
            (shown.target_screen - centre).length() < 1.0e-3,
            "the aim point projects to the centre: {:?}",
            shown.target_screen
        );
        assert_eq!(shown.target, DVec3::new(0.0, 0.0, -1_000.0), "2 m along -Z from the eye at z=1 m");

        // The painted frame draws the distance text for a target and nothing without one.
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        ui::set_language(&ctx, text::Lang::En);
        let draw = |target| {
            let mut output = ctx.run_ui(RawInput { screen_rect: Some(viewport()), ..Default::default() }, |ui| {
                let _ = paint(ui, &project, target, camera, viewport(), false, false, false, None);
            });
            let words = crate::test_support::drawn_text(&output.shapes);
            output.textures_delta.clear();
            words
        };
        assert!(draw(None).is_empty(), "no target paints no label");
        let words = draw(Some(look_through));
        assert!(
            words.iter().any(|word| word == &Message::FocusDistance.with(text::Lang::En, ["2000 mm"])),
            "camera view paints the readable distance: {words:?}"
        );
    }

    #[test]
    fn a_free_view_target_projects_the_authored_cameras_aim_cube_and_ray() {
        let (project, camera_id, _) = camera_project();
        let target = FocusTarget { camera: camera_id, look_through: false };
        let view_camera = free_view_camera();
        let shown =
            overlay(&project, Some(target), view_camera, viewport()).expect("free view draws the selected camera");
        assert_eq!(shown.camera, camera_id);
        assert_eq!(shown.eye, DVec3::new(0.0, 0.0, 1_000.0), "the ray starts at the camera apex");
        assert_eq!(shown.target, DVec3::new(0.0, 0.0, -1_000.0), "2 m down its own axis");
        assert_eq!(shown.distance, Length::from_millimetres(2_000).expect("the stored focus"));
        assert!(
            shown.target_screen.distance(viewport().center()) > 1.0,
            "the marker is projected through the free view camera, not the authored one"
        );

        // The free-view paint draws the readable label and never the selected-camera ring.
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        ui::set_language(&ctx, text::Lang::En);
        let mut painted = None;
        let mut output = ctx.run_ui(RawInput { screen_rect: Some(viewport()), ..Default::default() }, |ui| {
            painted = paint(ui, &project, Some(target), view_camera, viewport(), false, true, false, None);
        });
        let words = crate::test_support::drawn_text(&output.shapes);
        output.textures_delta.clear();
        assert!(painted.is_some());
        assert!(
            words.iter().any(|word| word == &Message::FocusDistance.with(text::Lang::En, ["2000 mm"])),
            "free view paints the readable distance: {words:?}"
        );
    }

    fn free_view_camera() -> Camera {
        let eye = DVec3::new(2_200.0, -2_600.0, 1_400.0);
        let forward = (DVec3::ZERO - eye).try_normalize().expect("a forward axis");
        let right = forward.cross(DVec3::Z).try_normalize().expect("a right axis");
        let up = right.cross(forward).try_normalize().expect("an up axis");
        Camera::new(DVec3::ZERO, 4_000.0).expect("a free view camera").looked_from(eye, right, up, forward)
    }

    #[test]
    fn the_aim_cube_pans_and_tilts_around_the_eye_and_clamps_pitch() {
        let eye = DVec3::new(0.0, -1_000.0, 0.0);
        let placement = Placement::looking_at(eye, DVec3::ZERO).expect("a level camera looking +Y");
        let camera = scene_camera_at(eye, placement.rotation());
        let frame = focus_scene().3;
        let right = aim_edit(camera, 4.0, 0.0, &frame).expect("a right drag aims right");
        let up = aim_edit(camera, 0.0, -4.0, &frame).expect("an upward drag tilts up");
        assert!(target_dir(camera, right.target).x > 0.01, "dragging right turns toward camera right");
        assert!(target_dir(camera, up.target).z > 0.01, "dragging up raises the aim toward camera up");
        let near = |focus: Option<Length>| focus.map(|value| (value.millimetres_f64() - 950.0).abs() < 2.0);
        assert_eq!(near(right.focus), Some(true), "the small turn still catches the cube face");
        assert_eq!(near(up.focus), Some(true), "and the tilt catches it too");

        // A drag that turns past the cube keeps the aim but has no surface to catch.
        let miss = aim_edit(camera, 100.0, 0.0, &frame).expect("the aim still turns");
        assert!(miss.focus.is_none(), "no solid on the new aim ray leaves focus alone");
        assert!((target_dir(camera, miss.target) - camera.eye()).length() > 1.0, "the target stays a usable point");

        // Repeated upward tilt stops short of the pole instead of flipping the up vector.
        let mut tilted = camera;
        for _ in 0..200 {
            let step = aim_edit(tilted, 0.0, -40.0, &frame).expect("a tilt step");
            let dir = target_dir(tilted, step.target);
            tilted = scene_camera_at(
                camera.eye(),
                Placement::looking_at(camera.eye(), camera.eye() + dir).expect("aim").rotation(),
            );
        }
        let pole = tilted.forward();
        assert!(pole.z <= MAX_AIM_PITCH.sin() + 1.0e-6, "the pitch clamps short of straight up: {pole:?}");
        assert!(aim_edit(camera, f32::NAN, 1.0, &frame).is_none());
        assert!(aim_edit(camera, 1.0, f32::INFINITY, &frame).is_none());
        assert!(focus_from_depth(0.0).is_none() && focus_from_depth(f64::NAN).is_none());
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

    fn scene_camera_at(eye: DVec3, rotation: DQuat) -> Camera {
        scene::Camera::default().looked_from(eye, rotation * DVec3::X, rotation * DVec3::Y, rotation * -DVec3::Z)
    }

    fn target_dir(camera: Camera, target: [Length; 3]) -> DVec3 {
        let point = DVec3::new(target[0].millimetres_f64(), target[1].millimetres_f64(), target[2].millimetres_f64());
        (point - camera.eye()).normalize()
    }

    /// A level camera 1 m south of the cube, looking +Y at its near face.
    fn aim_scene() -> (Project, Id, SceneFrame) {
        let root = Container::new(Id::new(1).expect("root id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        project
            .add_object(
                root,
                "Cube",
                Placement::IDENTITY,
                Geometry::mesh(testkit::cube_mesh(testkit::millimetres(100))),
            )
            .expect("cube");
        let eye = DVec3::new(0.0, -1_000.0, 0.0);
        let placed = Placement::looking_at(eye, DVec3::ZERO).expect("a level camera looking +Y");
        let camera = project.add_camera(root, "Camera", placed, CameraProjection::DEFAULT).expect("camera");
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
        (project, camera, frame)
    }

    #[test]
    fn a_drag_on_the_aim_cube_turns_the_camera_and_catches_focus_in_one_scope() {
        use engine::Session;
        use engine::scene_cmds::{CAMERA_AIM_SET_ID, CAMERA_LENS_SET_ID};

        let (project, camera_id, frame) = aim_scene();
        let mut session = Session::with_directory(project.clone(), testkit::sample_catalog());
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let view = viewport();
        let centre = view.center();
        let mut gizmo = FocusGizmo::default();
        let frame_of = |events: Vec<egui::Event>, gizmo: &mut FocusGizmo, session: &Session| {
            let current = crate::scene_build::camera_by_id(session.project(), camera_id).expect("camera");
            let mut update = FocusUpdate::Idle;
            let mut output = ctx.run_ui(RawInput { screen_rect: Some(view), events, ..Default::default() }, |ui| {
                let (_, response) = ui.allocate_exact_size(view.size(), egui::Sense::click_and_drag());
                update = gizmo.update(FocusInput {
                    ui,
                    response: &response,
                    viewport: view,
                    camera: current,
                    project: session.project(),
                    target: Some(FocusTarget { camera: camera_id, look_through: true }),
                    pointer_over_widget: false,
                    frame: &frame,
                    camera_selected: false,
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
        let before_eye = crate::scene_build::camera_by_id(session.project(), camera_id).expect("camera").eye();
        let before_forward = crate::scene_build::camera_by_id(session.project(), camera_id).expect("camera").forward();
        assert_eq!(frame_of(Vec::new(), &mut gizmo, &session), FocusUpdate::Idle, "first frame registers viewport");
        assert_eq!(frame_of(vec![egui::Event::PointerMoved(centre)], &mut gizmo, &session), FocusUpdate::Idle);
        assert!(gizmo.hovered(), "the pointer rests on the aim cube even without camera selection");
        let started = frame_of(vec![egui::Event::PointerMoved(centre), press(centre, true)], &mut gizmo, &session);
        let FocusUpdate::Press { camera: pressed_camera, pointer } = started else {
            panic!("a press on the aim cube must start a drag: {started:?}");
        };
        assert_eq!(pressed_camera, camera_id);
        let scope = session.edit_scope();
        gizmo.begin_aim(camera_id, scope, pointer);

        let moved = centre + Vec2::new(4.0, 0.0);
        let update = frame_of(vec![egui::Event::PointerMoved(moved)], &mut gizmo, &session);
        let FocusUpdate::Edit { camera: edited, aim, focus, scope: edited_scope } = update else {
            panic!("a live aim drag must ask for aim and focus: {update:?}");
        };
        assert_eq!((edited, edited_scope), (camera_id, scope));
        let target = aim.expect("the cube drag turns the camera");
        let focus = focus.expect("the new aim ray catches the cube face");
        assert!(
            (focus.millimetres_f64() - 950.0).abs() < 2.0,
            "the cube face is about 950 mm along the turned aim ray: {focus:?}"
        );
        let aim_params = serde_json::to_value(engine::CameraAimSet { camera: camera_id, target }).expect("params");
        session.dispatch_in(scope, CAMERA_AIM_SET_ID, &aim_params).expect("the aim writes");
        let lens = lens_with_focus(camera_lens(), focus).expect("a valid lens");
        let lens_params = serde_json::to_value(engine::CameraLensSet { camera: camera_id, lens }).expect("params");
        session.dispatch_in(scope, CAMERA_LENS_SET_ID, &lens_params).expect("the focus writes");
        let turned = crate::scene_build::camera_by_id(session.project(), camera_id).expect("camera");
        assert_eq!(turned.eye(), before_eye, "pan/tilt keeps the eye fixed");
        assert!(turned.forward().x > before_forward.x + 0.01, "dragging right turned the camera right");
        assert!(
            (session.project().camera(camera_id).expect("camera").lens().focus().millimetres_f64()
                - focus.millimetres_f64())
            .abs()
                < 1.0e-6
        );

        let release = frame_of(vec![press(moved, false)], &mut gizmo, &session);
        assert_eq!(release, FocusUpdate::Release, "the release closes the drag");
        session.end_edit();
        session.undo().expect("one undo returns the whole aim drag");
        let restored = crate::scene_build::camera_by_id(session.project(), camera_id).expect("camera");
        assert!((restored.forward() - before_forward).length() < 1.0e-6, "undo restores the aim");
        assert_eq!(
            session.project().camera(camera_id).expect("camera").lens().focus(),
            Length::from_millimetres(1_200).expect("the original focus is back")
        );
    }

    #[test]
    fn a_free_view_drag_on_the_aim_cube_turns_the_camera_and_catches_focus_in_one_scope() {
        use engine::Session;
        use engine::scene_cmds::{CAMERA_AIM_SET_ID, CAMERA_LENS_SET_ID};

        let (project, camera_id, frame) = aim_scene();
        let view_camera = free_view_camera();
        let view = viewport();
        let authored = crate::scene_build::camera_by_id(&project, camera_id).expect("camera");
        let target_point = authored.eye() + authored.forward() * authored.focus();
        let cube = screen_point(view_camera, view, target_point).expect("the aim cube projects in the free view");
        let mut session = Session::with_directory(project, testkit::sample_catalog());
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let mut gizmo = FocusGizmo::default();
        let frame_of = |events: Vec<egui::Event>, gizmo: &mut FocusGizmo, session: &Session| {
            let mut update = FocusUpdate::Idle;
            let mut output = ctx.run_ui(RawInput { screen_rect: Some(view), events, ..Default::default() }, |ui| {
                let (_, response) = ui.allocate_exact_size(view.size(), egui::Sense::click_and_drag());
                update = gizmo.update(FocusInput {
                    ui,
                    response: &response,
                    viewport: view,
                    camera: view_camera,
                    project: session.project(),
                    target: Some(FocusTarget { camera: camera_id, look_through: false }),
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
        let before = crate::scene_build::camera_by_id(session.project(), camera_id).expect("camera");
        assert_eq!(frame_of(Vec::new(), &mut gizmo, &session), FocusUpdate::Idle);
        assert_eq!(
            frame_of(vec![egui::Event::PointerMoved(cube + Vec2::new(0.0, TARGET_RING_RADIUS))], &mut gizmo, &session),
            FocusUpdate::Idle,
            "the selected-camera focus ring is not offered in the free view"
        );
        assert!(!gizmo.target_hovered());
        let started = frame_of(vec![egui::Event::PointerMoved(cube), press(cube, true)], &mut gizmo, &session);
        let FocusUpdate::Press { camera: pressed_camera, pointer } = started else {
            panic!("a press on the free-view aim cube must start a drag: {started:?}");
        };
        assert_eq!(pressed_camera, camera_id);
        let scope = session.edit_scope();
        gizmo.begin_aim(camera_id, scope, pointer);

        let moved = cube + Vec2::new(4.0, 0.0);
        let update = frame_of(vec![egui::Event::PointerMoved(moved)], &mut gizmo, &session);
        let FocusUpdate::Edit { camera: edited, aim, focus, scope: edited_scope } = update else {
            panic!("a live free-view aim drag must ask for aim and focus: {update:?}");
        };
        assert_eq!((edited, edited_scope), (camera_id, scope));
        let target = aim.expect("the cube drag turns the selected camera");
        let focus = focus.expect("the new aim ray catches the cube face");
        assert!(
            (focus.millimetres_f64() - 950.0).abs() < 2.0,
            "the cube face is about 950 mm along the turned aim ray: {focus:?}"
        );
        let aim_params = serde_json::to_value(engine::CameraAimSet { camera: camera_id, target }).expect("params");
        session.dispatch_in(scope, CAMERA_AIM_SET_ID, &aim_params).expect("the aim writes");
        let lens = lens_with_focus(camera_lens(), focus).expect("a valid lens");
        let lens_params = serde_json::to_value(engine::CameraLensSet { camera: camera_id, lens }).expect("params");
        session.dispatch_in(scope, CAMERA_LENS_SET_ID, &lens_params).expect("the focus writes");
        let turned = crate::scene_build::camera_by_id(session.project(), camera_id).expect("camera");
        assert_eq!(turned.eye(), before.eye(), "pan/tilt keeps the authored camera eye fixed");
        assert!(turned.forward().x > before.forward().x + 0.01, "dragging right turned the camera right");
        let release = frame_of(vec![press(moved, false)], &mut gizmo, &session);
        assert_eq!(release, FocusUpdate::Release);
        session.end_edit();
        session.undo().expect("one undo returns the whole free-view aim drag");
        let restored = crate::scene_build::camera_by_id(session.project(), camera_id).expect("camera");
        assert!((restored.forward() - before.forward()).length() < 1.0e-6, "undo restores the aim");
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
                    target: Some(FocusTarget { camera: camera_id, look_through: true }),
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
        let FocusUpdate::Edit { camera: edited, aim, focus, scope: edited_scope } = update else {
            panic!("a target drag over the cube must write its depth: {update:?}");
        };
        assert_eq!((edited, edited_scope), (camera_id, scope));
        assert!(aim.is_none(), "the focus ring never rotates the camera");
        let focus = focus.expect("the pointer surface gives a focus");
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
