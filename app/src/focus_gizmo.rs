//! The camera focus overlay and target gizmos (U227, U232, U235, U236, U237, U238).
//!
//! Focus is a camera lens property, so it is read from the document and written through
//! `camera.lens.set` like every other lens field. A view looking through an authored camera always
//! draws the focus target for that camera (X173): a reticle and the aim-target cube at the point the
//! lens focuses on and the distance printed beside it. A free/ordinary view draws the same aim-target
//! cube and a visible eye ray only for the selected camera (U242), projected into the view's own
//! camera. Dragging the cube makes its target follow the cursor 1:1 in the free view; in the
//! look-through view the pointer travel is damped so a close surface does not whip the camera. The
//! camera aims from its eye through that point through `camera.aim.set`, and the focus distance
//! follows the target along the new aim ray through `camera.lens.set`, all in the same one edit
//! scope and one undo entry per drag.
//!
//! In the camera view, a separate aim-target ring is shown around the centre handle for the
//! looked-through camera. It is dragged across the camera frame and focuses on the solid surface
//! under the pointer without rotating the camera, through the same `camera.lens.set` scope; after
//! release the ring stays at the chosen screen point as view state until the camera or view changes.
//! The card's *Focus under cursor* button and the camera view's `F` key focus the surface under the
//! pointer through the same pick. Auto-focus and the viewport pick resolve a surface hit with the
//! shared frame ray cast and clamp the derived depth to the camera lens range before the shell
//! dispatches the lens command.

use eframe::egui::{self, FontId, Pos2, Rect, Response, Ui, Vec2};
use engine::EditScope;
use geom::DVec3;
use model::{CameraLens, Id, Project};
use render::{Marker, MarkerShape};
use scene::{Camera, Ray, SceneFrame};
use text::Message;
use ui::{language, theme};
use units::Length;

use crate::gizmo_math::{plane_point, ray_to, screen_point};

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
/// Closest a cursor target may sit to the authored camera eye, in millimetres.
const MIN_AIM_RANGE_MM: f64 = 1.0;
/// Farthest a cursor target may sit from the authored camera eye, in millimetres.
const MAX_AIM_RANGE_MM: f64 = 1_000_000.0;
/// Share of pointer travel the look-through aim cube takes, so a close surface turns gently (U238).
const LOOK_THROUGH_AIM_DAMPING: f32 = 0.4;
/// Largest world coordinate a cursor target may take, matching the placement ceiling, in millimetres.
const MAX_AIM_COORDINATE_MM: f64 = 1_000_000.0;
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
        /// The validated focus distance to write, when the drag followed a target.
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
    /// The centre cube: the target follows the cursor on a solid or the current target's plane.
    Aim {
        anchor: Option<DVec3>,
        start_anchor: Option<DVec3>,
        start_pointer: Pos2,
        look_through: bool,
        last_target: Option<[Length; 3]>,
        last_focus: Option<Length>,
    },
    /// The aim-target ring: focus on the solid surface under the pointer.
    Target { pointer: Pos2, last: Option<Length> },
}

/// The screen point a completed ring focus pick left behind, view state of this view (U238).
#[derive(Clone, Copy, Debug, PartialEq)]
struct PickedTarget {
    camera: Id,
    pointer: Pos2,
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
    picked: Option<PickedTarget>,
    target_key: Option<(Id, bool)>,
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

    /// Where the aim-target ring is drawn: under a live target drag, else at the last picked point.
    pub(crate) fn target_pointer(&self) -> Option<Pos2> {
        match self.drag.as_ref().map(|drag| &drag.kind) {
            Some(DragKind::Target { pointer, .. }) => Some(*pointer),
            _ => self.picked.map(|picked| picked.pointer),
        }
    }

    /// Clears the picked ring screen point on a view or camera reset (U238).
    pub(crate) fn reset_pick(&mut self) {
        self.picked = None;
    }

    /// Keeps the ring at a chosen screen point after a quick focus pick (U238).
    pub(crate) fn set_pick(&mut self, camera: Id, pointer: Pos2) {
        self.picked = Some(PickedTarget { camera, pointer });
    }

    /// Whether the last frame consumed the click on a focus handle.
    pub(crate) fn consumed_click(&self) -> bool {
        self.consumed_click
    }

    /// Starts a drag on the aim cube inside the scope the press minted.
    pub(crate) fn begin_aim(&mut self, camera: Id, scope: EditScope, pointer: Pos2, look_through: bool) {
        self.drag = Some(FocusDrag {
            camera,
            scope,
            kind: DragKind::Aim {
                anchor: None,
                start_anchor: None,
                start_pointer: pointer,
                look_through,
                last_target: None,
                last_focus: None,
            },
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

    /// Reads the pointer over the focus handles of the view's target camera.
    ///
    /// A look-through view always offers the aim cube and target ring for the camera it looks
    /// through (X173); a free view offers the aim cube only while that camera is selected (U242).
    /// Without a visible marker nothing is hovered, pressed or dragged, and a live drag releases.
    pub(crate) fn update(&mut self, input: FocusInput<'_>) -> FocusUpdate {
        let FocusInput { ui, response, viewport, camera, project, target, pointer_over_widget, frame, marker_visible } =
            input;
        self.consumed_click = false;
        self.hover = false;
        self.target_hover = false;
        let target_key = target.map(|target| (target.camera, target.look_through));
        if self.target_key != target_key {
            self.target_key = target_key;
            self.picked = None;
        }
        if target_key.is_none_or(|(_, look_through)| !look_through) {
            self.picked = None;
        }
        if target_key.is_none() || !marker_visible {
            self.picked = None;
            if self.drag.take().is_some() {
                self.consumed_click = true;
                return FocusUpdate::Release;
            }
            return FocusUpdate::Idle;
        }
        if let Some(mut drag) = self.drag.take() {
            self.consumed_click = true;
            let Some(view_target) = target else {
                return FocusUpdate::Release;
            };
            let view_camera = camera;
            let Some(aim_camera) = aim_camera(project, view_target, view_camera) else {
                return FocusUpdate::Release;
            };
            if view_target.camera != drag.camera {
                return FocusUpdate::Release;
            }
            let down = ui.input(|input| input.pointer.primary_down());
            if !down {
                if view_target.look_through
                    && let DragKind::Target { pointer: marker, .. } = &drag.kind
                {
                    self.picked = Some(PickedTarget { camera: drag.camera, pointer: *marker });
                }
                return FocusUpdate::Release;
            }
            let Some(pointer) = ui.input(|input| input.pointer.latest_pos()) else {
                self.drag = Some(drag);
                return FocusUpdate::Idle;
            };
            let (aim, focus) = match &mut drag.kind {
                DragKind::Aim { anchor, start_anchor, start_pointer, look_through, last_target, last_focus } => {
                    let anchor_point = match *anchor {
                        Some(point) => point,
                        None => {
                            let Some(shown) = overlay(project, Some(view_target), view_camera, viewport) else {
                                self.drag = Some(drag);
                                return FocusUpdate::Idle;
                            };
                            *anchor = Some(shown.target);
                            *start_anchor = Some(shown.target);
                            shown.target
                        }
                    };
                    let plane_anchor = if *look_through { start_anchor.unwrap_or(anchor_point) } else { anchor_point };
                    let effective_pointer = if *look_through {
                        *start_pointer + (pointer - *start_pointer) * LOOK_THROUGH_AIM_DAMPING
                    } else {
                        pointer
                    };
                    let Some(edit) =
                        aim_edit(aim_camera, view_camera, viewport, effective_pointer, plane_anchor, frame)
                    else {
                        self.drag = Some(drag);
                        return FocusUpdate::Idle;
                    };
                    if !*look_through {
                        *anchor = Some(aim_target_point(edit.target));
                    }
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
        // The aim cube stays at the axis centre, but the target ring hits where it is drawn: at
        // the picked screen point after a quick focus, until the view or camera resets it (X172).
        let ring_anchor = if view_target.look_through {
            self.target_pointer().unwrap_or(overlay.target_screen)
        } else {
            overlay.target_screen
        };
        if view_target.look_through && marker_visible && pointer.distance(ring_anchor) <= TARGET_HIT_RADIUS {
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
    /// Whether the target camera's marker is shown and hit: a look-through camera always, a free
    /// view camera only while it is selected (X173, U242).
    pub(crate) marker_visible: bool,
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

/// Converts an egui colour to the straight gamma ink a depth-tested marker draws with.
fn marker_ink(color: egui::Color32) -> [f32; 4] {
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, f32::from(a) / 255.0]
}

/// The depth-tested scene markers of the focus overlay for one view.
///
/// The aim cube, reticle, eye ray and look-through ring are 3D scene marks now: each screen-space
/// point is unprojected onto the plane through the focus target facing the view, so the renderer
/// draws and depth-tests them and a body in front hides them. The readable distance stays egui text
/// (`paint`).
#[allow(clippy::too_many_arguments, reason = "one overlay's view, paints, pointer state and render scale")]
pub(crate) fn markers(
    ui: &Ui,
    project: &Project,
    target: Option<FocusTarget>,
    camera: Camera,
    viewport: Rect,
    hovered: bool,
    marker_visible: bool,
    target_hovered: bool,
    target_pointer: Option<Pos2>,
    points_per_pixel: f32,
    view_index: u8,
) -> Vec<Marker> {
    let Some(target) = target else { return Vec::new() };
    if !marker_visible {
        return Vec::new();
    }
    let Some(overlay) = overlay(project, Some(target), camera, viewport) else { return Vec::new() };
    let accent = theme::accent(ui);
    let stroke_width = if hovered { 2.0 } else { 1.5 } * points_per_pixel;
    let at = overlay.target_screen;
    let anchor = overlay.target;
    let to_world = |point: Pos2| plane_point(point, viewport, camera, anchor, camera.forward());
    let mut markers = Vec::new();
    let segment = |from: Pos2, to: Pos2, color: egui::Color32, width: f32| -> Option<Marker> {
        let (from, to) = (to_world(from)?, to_world(to)?);
        Some(Marker::segment(from, to, marker_ink(color), width).in_view(view_index))
    };
    macro_rules! push_segment {
        ($from:expr, $to:expr, $color:expr, $width:expr $(,)?) => {
            if let Some(marker) = segment($from, $to, $color, $width) {
                markers.push(marker);
            }
        };
    }
    if !target.look_through && (overlay.eye - anchor).length() > 1.0e-6 {
        markers.push(
            Marker::segment(overlay.eye, anchor, marker_ink(theme::at_opacity(accent, 160)), 1.5 * points_per_pixel)
                .in_view(view_index),
        );
    }
    let stroke = accent;
    push_segment!(
        egui::pos2(at.x - RETICLE_HALF, at.y),
        egui::pos2(at.x - HANDLE_HALF - 2.0, at.y),
        stroke,
        stroke_width,
    );
    push_segment!(
        egui::pos2(at.x + HANDLE_HALF + 2.0, at.y),
        egui::pos2(at.x + RETICLE_HALF, at.y),
        stroke,
        stroke_width,
    );
    push_segment!(
        egui::pos2(at.x, at.y - RETICLE_HALF),
        egui::pos2(at.x, at.y - HANDLE_HALF - 2.0),
        stroke,
        stroke_width,
    );
    push_segment!(
        egui::pos2(at.x, at.y + HANDLE_HALF + 2.0),
        egui::pos2(at.x, at.y + RETICLE_HALF),
        stroke,
        stroke_width,
    );
    let fill = theme::at_opacity(accent, if hovered { 60 } else { 32 });
    markers.push(Marker {
        shape: MarkerShape::Point { at: anchor },
        color: marker_ink(fill),
        width_px: overlay.handle.width() * points_per_pixel,
        view: Some(view_index),
    });
    let corners = [
        overlay.handle.left_top(),
        overlay.handle.right_top(),
        overlay.handle.right_bottom(),
        overlay.handle.left_bottom(),
    ];
    for index in 0..4 {
        push_segment!(corners[index], corners[(index + 1) % 4], accent, 2.0 * points_per_pixel);
    }
    if target.look_through {
        let marker = target_pointer.unwrap_or(at);
        let ring_color = accent;
        let ring_width = if target_hovered || target_pointer.is_some() { 2.5 } else { 2.0 } * points_per_pixel;
        let steps = 32;
        for step in 0..steps {
            let first = std::f32::consts::TAU * step as f32 / steps as f32;
            let second = std::f32::consts::TAU * (step + 1) as f32 / steps as f32;
            push_segment!(
                egui::pos2(marker.x + first.cos() * TARGET_RING_RADIUS, marker.y + first.sin() * TARGET_RING_RADIUS),
                egui::pos2(marker.x + second.cos() * TARGET_RING_RADIUS, marker.y + second.sin() * TARGET_RING_RADIUS),
                ring_color,
                ring_width,
            );
        }
        for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            let inner = egui::pos2(marker.x + dx * TARGET_RING_RADIUS, marker.y + dy * TARGET_RING_RADIUS);
            let outer = egui::pos2(
                marker.x + dx * (TARGET_RING_RADIUS + TARGET_TICK_HALF),
                marker.y + dy * (TARGET_RING_RADIUS + TARGET_TICK_HALF),
            );
            push_segment!(inner, outer, accent, ring_width);
        }
    }
    markers
}

/// Paints the focus distance label, the only part of the focus overlay that stays 2D chrome.
///
/// `target_pointer` is where the aim-target ring sits (live drag or picked point); `None` draws it
/// around the focus centre. `marker_visible` gates the whole marker: it paints nothing unless the
/// target camera's marker is shown (look-through always, free view while selected; X173, U242).
#[allow(clippy::too_many_arguments, reason = "one overlay's view, paints and pointer state")]
pub(crate) fn paint(
    ui: &Ui,
    project: &Project,
    target: Option<FocusTarget>,
    camera: Camera,
    viewport: Rect,
    marker_visible: bool,
    target_pointer: Option<Pos2>,
) -> Option<FocusOverlay> {
    let target = target?;
    if !marker_visible {
        return None;
    }
    let overlay = overlay(project, Some(target), camera, viewport)?;
    let painter = ui.painter().with_clip_rect(viewport);
    let lang = language(ui.ctx());
    let label = Message::FocusDistance.with(lang, [overlay.distance.to_string()]);
    let anchor = if let Some(pointer) = target_pointer { pointer } else { overlay.target_screen };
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

/// The world point encoded by a stored aim target, in millimetres.
fn aim_target_point(target: [Length; 3]) -> DVec3 {
    DVec3::new(target[0].millimetres_f64(), target[1].millimetres_f64(), target[2].millimetres_f64())
}

/// Moves the aim target under `pointer` on the current target's screen plane (U237).
///
/// The view camera's cursor ray first meets a solid surface under the pointer, or the
/// screen-parallel plane through `anchor` on empty space, at one world point; `camera` aims from
/// its own eye through that point and focus takes that target's distance along the new aim ray, so
/// the cube stays under the pointer 1:1. A non-finite, near-coincident, behind-view or out-of-range
/// target is ignored instead of flying away.
fn aim_edit(
    camera: Camera,
    view_camera: Camera,
    viewport: Rect,
    pointer: Pos2,
    anchor: DVec3,
    frame: &SceneFrame,
) -> Option<AimEdit> {
    let eye = camera.eye();
    if !viewport.is_positive()
        || !eye.is_finite()
        || !anchor.is_finite()
        || !pointer.x.is_finite()
        || !pointer.y.is_finite()
    {
        return None;
    }
    let view_ray = ray_to(pointer, viewport, view_camera);
    let point = match frame.solid_hit_distance(view_ray) {
        Some(depth) => view_ray.origin() + view_ray.direction() * depth,
        None => plane_point(pointer, viewport, view_camera, anchor, view_camera.forward())?,
    };
    if !point.is_finite()
        || point.x.abs() > MAX_AIM_COORDINATE_MM
        || point.y.abs() > MAX_AIM_COORDINATE_MM
        || point.z.abs() > MAX_AIM_COORDINATE_MM
    {
        return None;
    }
    let distance = (point - eye).length();
    if !distance.is_finite() || !(MIN_AIM_RANGE_MM..=MAX_AIM_RANGE_MM).contains(&distance) {
        return None;
    }
    let target = [
        Length::from_millimetres_f64(point.x)?,
        Length::from_millimetres_f64(point.y)?,
        Length::from_millimetres_f64(point.z)?,
    ];
    // The cube sits at the aim target on the new eye ray, so the focus distance is that target's
    // distance: the surface under the cursor when there is one, else its plane depth.
    let focus = focus_from_depth(distance);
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
                let _ = paint(ui, &project, target, camera, viewport(), true, None);
            });
            let words = crate::test_support::drawn_text(&output.shapes);
            output.textures_delta.clear();
            words
        };
        assert!(draw(None).is_empty(), "no target paints no label");
        // A hidden marker paints neither the marker nor its label.
        let mut hidden_marker = false;
        let mut output = ctx.run_ui(RawInput { screen_rect: Some(viewport()), ..Default::default() }, |ui| {
            hidden_marker = paint(ui, &project, Some(look_through), camera, viewport(), false, None).is_some();
        });
        let hidden = crate::test_support::drawn_text(&output.shapes);
        output.textures_delta.clear();
        assert!(!hidden_marker && hidden.is_empty(), "a hidden marker paints neither marker nor label: {hidden:?}");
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
            painted = paint(ui, &project, Some(target), view_camera, viewport(), true, None);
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
    fn the_aim_cube_follows_the_cursor_and_aims_the_camera_through_the_pointer_target() {
        let (project, camera_id, frame) = aim_scene();
        let authored = crate::scene_build::camera_by_id(&project, camera_id).expect("camera");
        let view_camera = free_view_camera();
        let view = viewport();
        let start_point = authored.eye() + authored.forward() * authored.focus();
        let start_screen = screen_point(view_camera, view, start_point).expect("the aim cube projects");
        let mut anchor = start_point;
        let mut aimed = authored;
        let mut focus = Length::from_millimetres_f64(authored.focus()).expect("authored focus");
        // Several cursor positions across the viewport all keep the cube under the pointer and the
        // camera eye looking through the pointer's world target.
        for offset in [Vec2::new(60.0, 0.0), Vec2::new(-45.0, 40.0), Vec2::new(20.0, -70.0), Vec2::new(110.0, 85.0)] {
            let pointer = start_screen + offset;
            let edit = aim_edit(aimed, view_camera, view, pointer, anchor, &frame).expect("a cursor target");
            anchor = aim_target_point(edit.target);
            let placement = Placement::looking_at(aimed.eye(), anchor).expect("the camera aims");
            aimed = scene_camera_at(aimed.eye(), placement.rotation());
            if let Some(caught) = edit.focus {
                focus = caught;
            }
            let cube = aimed.eye() + aimed.forward() * focus.millimetres_f64();
            let screen = screen_point(view_camera, view, cube).expect("the moved cube projects");
            assert!(
                screen.distance(pointer) < 1.0e-3,
                "the cube follows the cursor 1:1 at {pointer:?}, got {screen:?} (offset {offset:?})"
            );
            assert!(
                (target_dir(aimed, edit.target) - aimed.forward()).length() < 1.0e-6,
                "the new aim target lies on the camera eye ray"
            );
        }
        // A pointer over the cube face catches the face just behind the original focus.
        let on_cube = screen_point(view_camera, view, DVec3::new(0.0, -50.0, 0.0)).expect("cube face projects");
        let hit = aim_edit(
            authored,
            view_camera,
            view,
            on_cube,
            authored.eye() + authored.forward() * authored.focus(),
            &frame,
        )
        .expect("the face target");
        assert!(
            hit.focus.is_some_and(|distance| (distance.millimetres_f64() - 950.0).abs() < 2.0),
            "the cursor over the cube face catches its depth: {:?}",
            hit.focus
        );

        // A pointer whose plane target leaves the sane range is ignored rather than flying away.
        let far_anchor = DVec3::new(0.0, 2_000_000.0, 0.0);
        assert!(aim_edit(authored, view_camera, view, start_screen, far_anchor, &frame).is_none());
        let behind = view_camera.eye() - view_camera.forward() * 1_000.0;
        assert!(aim_edit(authored, view_camera, view, start_screen, behind, &frame).is_none());
        let at_eye = screen_point(view_camera, view, authored.eye()).expect("the eye projects");
        assert!(
            aim_edit(authored, view_camera, view, at_eye, authored.eye(), &frame).is_none(),
            "a coincident target is ignored"
        );
        assert!(aim_edit(authored, view_camera, view, Pos2::new(f32::NAN, 1.0), start_point, &frame).is_none());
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
                    marker_visible: true,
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
        assert!(gizmo.hovered(), "the pointer rests on the aim cube of the selected camera");
        let started = frame_of(vec![egui::Event::PointerMoved(centre), press(centre, true)], &mut gizmo, &session);
        let FocusUpdate::Press { camera: pressed_camera, pointer } = started else {
            panic!("a press on the aim cube must start a drag: {started:?}");
        };
        assert_eq!(pressed_camera, camera_id);
        let scope = session.edit_scope();
        gizmo.begin_aim(camera_id, scope, pointer, true);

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
        assert!(turned.forward().x > before_forward.x + 1.0e-3, "dragging right turned the camera right");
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
    fn a_free_view_drag_on_the_aim_cube_follows_the_cursor_and_catches_focus_in_one_scope() {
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
                    marker_visible: true,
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
        gizmo.begin_aim(camera_id, scope, pointer, false);

        let face = screen_point(view_camera, view, DVec3::new(0.0, -50.0, 0.0)).expect("the cube face projects");
        let mut caught_face = false;
        for moved in [cube + Vec2::new(4.0, 0.0), face, cube + Vec2::new(-36.0, 24.0), cube + Vec2::new(52.0, -40.0)] {
            let update = frame_of(vec![egui::Event::PointerMoved(moved)], &mut gizmo, &session);
            let FocusUpdate::Edit { camera: edited, aim, focus, scope: edited_scope } = update else {
                panic!("a live free-view aim drag must ask for aim and focus: {update:?}");
            };
            assert_eq!((edited, edited_scope), (camera_id, scope));
            let target = aim.expect("the cube drag turns the selected camera");
            let aim_params = serde_json::to_value(engine::CameraAimSet { camera: camera_id, target }).expect("params");
            session.dispatch_in(scope, CAMERA_AIM_SET_ID, &aim_params).expect("the aim writes");
            if let Some(focus) = focus {
                let lens = lens_with_focus(camera_lens(), focus).expect("a valid lens");
                let lens_params =
                    serde_json::to_value(engine::CameraLensSet { camera: camera_id, lens }).expect("params");
                session.dispatch_in(scope, CAMERA_LENS_SET_ID, &lens_params).expect("the focus writes");
                if (focus.millimetres_f64() - 950.0).abs() < 2.0 {
                    caught_face = true;
                }
            }
            let turned = crate::scene_build::camera_by_id(session.project(), camera_id).expect("camera");
            assert_eq!(turned.eye(), before.eye(), "aiming keeps the authored camera eye fixed");
            assert!(
                (target_dir(turned, target) - turned.forward()).length() < 1.0e-4,
                "the camera looks at the target"
            );
            let now = turned.eye() + turned.forward() * turned.focus();
            let on_screen = screen_point(view_camera, view, now).expect("the dragged cube projects");
            assert!(on_screen.distance(moved) < 0.05, "the cube follows the cursor at {moved:?}, got {on_screen:?}");
        }
        assert!(caught_face, "one of the pointer positions caught the cube face about 950 mm away");
        let moved = cube + Vec2::new(52.0, -40.0);
        let release = frame_of(vec![press(moved, false)], &mut gizmo, &session);
        assert_eq!(release, FocusUpdate::Release);
        session.end_edit();
        let turned = crate::scene_build::camera_by_id(session.project(), camera_id).expect("camera");
        assert!(turned.forward().dot(before.forward()) < 0.999, "the drag turned the camera");
        session.undo().expect("one undo returns the whole free-view aim drag");
        let restored = crate::scene_build::camera_by_id(session.project(), camera_id).expect("camera");
        assert!((restored.forward() - before.forward()).length() < 1.0e-6, "undo restores the aim");
        assert_eq!(
            session.project().camera(camera_id).expect("camera").lens().focus(),
            Length::from_millimetres(1_200).expect("the original focus is back")
        );
    }

    #[test]
    fn the_aim_target_ring_is_hidden_with_the_marker_and_focuses_under_the_pointer() {
        use engine::scene_cmds::CAMERA_LENS_SET_ID;

        let (project, camera_id, camera, frame) = focus_scene();
        let mut session = engine::Session::with_directory(project.clone(), testkit::sample_catalog());
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let view = viewport();
        let centre = view.center();
        let ring = centre + Vec2::new(0.0, TARGET_RING_RADIUS);
        let mut gizmo = FocusGizmo::default();
        let frame_of = |events: Vec<egui::Event>, visible: bool, gizmo: &mut FocusGizmo| {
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
                    marker_visible: visible,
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
        // The ring is offered only while the marker is visible.
        assert_eq!(
            frame_of(vec![egui::Event::PointerMoved(ring), press(ring, true)], false, &mut gizmo),
            FocusUpdate::Idle,
            "a hidden marker shows no target ring and takes no press on it"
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
        assert_eq!(
            gizmo.target_pointer(),
            Some(empty),
            "the ring stays at the chosen screen point after release (U238)"
        );
        gizmo.reset_pick();
        assert_eq!(gizmo.target_pointer(), None, "a view reset clears the picked ring point");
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
    #[test]
    fn a_picked_ring_far_from_the_axis_centre_hovers_presses_and_drags_where_it_is_drawn() {
        use engine::Session;
        use engine::scene_cmds::CAMERA_LENS_SET_ID;

        let (mut project, camera_id, camera, frame) = focus_scene();
        let root = project.root().id();
        let second_camera = project
            .add_camera(
                root,
                "Camera 2",
                Placement::new(DVec3::new(0.0, 0.0, 500.0), DQuat::IDENTITY).expect("a second camera placement"),
                CameraProjection::DEFAULT,
            )
            .expect("a second camera");
        let mut session = Session::with_directory(project.clone(), testkit::sample_catalog());
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let view = viewport();
        let centre = view.center();
        let shown = overlay(&project, Some(FocusTarget { camera: camera_id, look_through: true }), camera, view)
            .expect("the camera view overlay");
        let picked = centre + Vec2::new(120.0, 0.0);
        assert!(picked.distance(shown.target_screen) > TARGET_HIT_RADIUS);
        let mut gizmo = FocusGizmo::default();
        let frame_of =
            |events: Vec<egui::Event>, target: Option<FocusTarget>, visible: bool, gizmo: &mut FocusGizmo| {
                let mut update = FocusUpdate::Idle;
                let mut output = ctx.run_ui(RawInput { screen_rect: Some(view), events, ..Default::default() }, |ui| {
                    let (_, response) = ui.allocate_exact_size(view.size(), egui::Sense::click_and_drag());
                    update = gizmo.update(FocusInput {
                        ui,
                        response: &response,
                        viewport: view,
                        camera,
                        project: &project,
                        target,
                        pointer_over_widget: false,
                        frame: &frame,
                        marker_visible: visible,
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
        let look_through = Some(FocusTarget { camera: camera_id, look_through: true });
        assert_eq!(frame_of(Vec::new(), look_through, true, &mut gizmo), FocusUpdate::Idle);
        gizmo.set_pick(camera_id, picked);
        assert_eq!(gizmo.target_pointer(), Some(picked));
        assert_eq!(
            frame_of(vec![egui::Event::PointerMoved(picked)], look_through, true, &mut gizmo),
            FocusUpdate::Idle
        );
        assert!(gizmo.target_hovered(), "hovering the drawn ring highlights it");
        assert!(!gizmo.hovered(), "the cube is at the axis centre, not at the ring");
        // The old axis-centre ring spot no longer grabs the moved ring.
        let old_ring = centre + Vec2::new(0.0, TARGET_RING_RADIUS);
        assert_eq!(
            frame_of(vec![egui::Event::PointerMoved(old_ring), press(old_ring, true)], look_through, true, &mut gizmo),
            FocusUpdate::Idle,
            "a point at the old ring position around the axis centre no longer presses the ring"
        );
        assert!(!gizmo.target_hovered());
        assert!(!gizmo.consumed_click());
        let _ = frame_of(vec![press(old_ring, false)], look_through, true, &mut gizmo);
        // The aim cube keeps its centre hit-test and precedence over the ring.
        let cube =
            frame_of(vec![egui::Event::PointerMoved(centre), press(centre, true)], look_through, true, &mut gizmo);
        assert!(
            matches!(cube, FocusUpdate::Press { camera, pointer } if camera == camera_id && pointer == centre),
            "the aim cube still presses at the axis centre: {cube:?}"
        );
        assert!(gizmo.hovered() && !gizmo.target_hovered());
        let _ = frame_of(vec![press(centre, false)], look_through, true, &mut gizmo);
        // A press on the moved ring starts a target drag there, and the drag edits focus.
        let started =
            frame_of(vec![egui::Event::PointerMoved(picked), press(picked, true)], look_through, true, &mut gizmo);
        let FocusUpdate::PressTarget { camera: pressed_camera, focus_mm, pointer } = started else {
            panic!("a press on the moved ring starts a target drag: {started:?}");
        };
        assert_eq!((pressed_camera, pointer), (camera_id, picked));
        assert_eq!(focus_mm, 1_200.0, "the press carries the focus captured by the quick pick");
        let scope = session.edit_scope();
        gizmo.begin_target(camera_id, scope, pointer);
        let off_centre = centre + Vec2::new(20.0, -10.0);
        let update = frame_of(vec![egui::Event::PointerMoved(off_centre)], look_through, true, &mut gizmo);
        let FocusUpdate::Edit { camera: edited, aim, focus, scope: edited_scope } = update else {
            panic!("the dragged ring writes the surface focus: {update:?}");
        };
        assert_eq!((edited, edited_scope), (camera_id, scope));
        assert!(aim.is_none(), "the focus ring never turns the camera");
        let focus = focus.expect("the pointer surface gives a focus");
        assert_eq!(focus, Length::from_millimetres(950).expect("the cube face depth"));
        let lens = lens_with_focus(camera_lens(), focus).expect("a valid lens");
        let params = serde_json::to_value(engine::CameraLensSet { camera: camera_id, lens }).expect("params");
        session.dispatch_in(scope, CAMERA_LENS_SET_ID, &params).expect("the moved ring drag writes");
        assert_eq!(gizmo.target_pointer(), Some(off_centre), "the ring follows the pointer during the drag");
        let release = frame_of(vec![press(off_centre, false)], look_through, true, &mut gizmo);
        assert_eq!(release, FocusUpdate::Release);
        assert_eq!(gizmo.target_pointer(), Some(off_centre), "the ring stays where the drag left it");
        session.end_edit();
        // The view, selection and camera changes clear the picked point.
        gizmo.set_pick(camera_id, picked);
        let free = Some(FocusTarget { camera: camera_id, look_through: false });
        assert_eq!(frame_of(Vec::new(), free, true, &mut gizmo), FocusUpdate::Idle);
        assert_eq!(gizmo.target_pointer(), None, "leaving look-through clears the picked ring");
        gizmo.set_pick(camera_id, picked);
        let _ = frame_of(Vec::new(), look_through, false, &mut gizmo);
        assert_eq!(gizmo.target_pointer(), None, "an unselected camera clears the picked ring");
        gizmo.set_pick(camera_id, picked);
        let other = Some(FocusTarget { camera: second_camera, look_through: true });
        let _ = frame_of(Vec::new(), other, true, &mut gizmo);
        assert_eq!(gizmo.target_pointer(), None, "changing camera clears the picked ring");
    }

    #[test]
    fn the_look_through_cube_drag_is_damped_while_the_free_cube_stays_one_to_one() {
        use engine::Session;
        use engine::scene_cmds::CAMERA_AIM_SET_ID;

        let (project, camera_id, frame) = aim_scene();
        let authored = crate::scene_build::camera_by_id(&project, camera_id).expect("camera");
        let view = viewport();
        let centre = view.center();
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        // Same authored view camera in both runs, so the only difference is the damping flag.
        let turn = |look_through: bool| -> f64 {
            let mut session = Session::with_directory(project.clone(), testkit::sample_catalog());
            let mut gizmo = FocusGizmo::default();
            let frame_of = |events: Vec<egui::Event>, gizmo: &mut FocusGizmo, session: &Session| {
                let mut update = FocusUpdate::Idle;
                let mut output = ctx.run_ui(RawInput { screen_rect: Some(view), events, ..Default::default() }, |ui| {
                    let (_, response) = ui.allocate_exact_size(view.size(), egui::Sense::click_and_drag());
                    update = gizmo.update(FocusInput {
                        ui,
                        response: &response,
                        viewport: view,
                        camera: authored,
                        project: session.project(),
                        target: Some(FocusTarget { camera: camera_id, look_through }),
                        pointer_over_widget: false,
                        frame: &frame,
                        marker_visible: true,
                    });
                });
                output.textures_delta.clear();
                update
            };
            assert_eq!(frame_of(Vec::new(), &mut gizmo, &session), FocusUpdate::Idle);
            let started = frame_of(vec![egui::Event::PointerMoved(centre), press(centre, true)], &mut gizmo, &session);
            let FocusUpdate::Press { camera, pointer } = started else {
                panic!("a press on the cube starts an aim drag: {started:?}");
            };
            let scope = session.edit_scope();
            gizmo.begin_aim(camera, scope, pointer, look_through);
            let moved = centre + Vec2::new(120.0, 0.0);
            let update = frame_of(vec![egui::Event::PointerMoved(moved)], &mut gizmo, &session);
            let FocusUpdate::Edit { aim: Some(target), .. } = update else {
                panic!("a live aim drag writes the target: {update:?}");
            };
            let aim_params = serde_json::to_value(engine::CameraAimSet { camera, target }).expect("params");
            session.dispatch_in(scope, CAMERA_AIM_SET_ID, &aim_params).expect("the aim writes");
            let turned = crate::scene_build::camera_by_id(session.project(), camera_id).expect("camera");
            let dot = turned.forward().dot(authored.forward()).clamp(-1.0, 1.0);
            dot.acos()
        };
        let free = turn(false);
        let look = turn(true);
        assert!(free > 1.0e-3, "the free cube still turns the camera with the cursor: {free}");
        assert!(look > 1.0e-4, "the look-through cube still turns the camera: {look}");
        assert!(
            look < free * 0.7,
            "the look-through drag is damped well below the 1:1 free turn: look {look}, free {free}"
        );
    }

    #[test]
    fn the_look_through_overlay_draws_no_dashed_guide_above_the_cube() {
        let (project, camera_id, camera) = camera_project();
        let target = FocusTarget { camera: camera_id, look_through: true };
        let shown = overlay(&project, Some(target), camera, viewport()).expect("camera view overlay");
        let at = shown.target_screen;
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        ui::set_language(&ctx, text::Lang::En);
        let mut drawn_markers = Vec::new();
        let mut output = ctx.run_ui(RawInput { screen_rect: Some(viewport()), ..Default::default() }, |ui| {
            drawn_markers = markers(ui, &project, Some(target), camera, viewport(), false, true, false, None, 1.0, 0);
        });
        output.textures_delta.clear();
        // Ignore the selected-camera ring's own top tick just above the reticle; a guide from the
        // camera badge to the cube would reach well above the ring (U238, U242).
        let ring_top = at.y - TARGET_RING_RADIUS - TARGET_TICK_HALF - 0.5;
        let mut segments = Vec::new();
        for marker in drawn_markers {
            match marker.shape {
                MarkerShape::Segment { from, to } => {
                    if let (Some(a), Some(b)) = (
                        crate::gizmo_math::screen_point(camera, viewport(), from),
                        crate::gizmo_math::screen_point(camera, viewport(), to),
                    ) {
                        segments.push((a, b));
                    }
                }
                MarkerShape::Point { .. } => {}
            }
        }
        let guide = segments
            .iter()
            .any(|(a, b)| (a.x - at.x).abs() < 0.5 && (b.x - at.x).abs() < 0.5 && a.y.max(b.y) < ring_top);
        assert!(!guide, "the look-through reticle draws no dashed guide above the cube (U238)");
    }
}
