//! The selected camera card.
//!
//! A camera is a scene object ([ADR 0036]): the card renames it, edits its projection and its lens,
//! and can make it the camera the viewport renders from. The projection is a perspective focal length
//! in millimetres or an orthographic height; the lens is an f-stop, a sensor height and a focus
//! distance. Focal length and f-stop are read against the stored aperture radius and field of view,
//! so the document keeps the physics (ADR 0249) and the maker reads photographic numbers (ADR 0350).
//! Each field commits as a scrub: focal length, f-stop, sensor height and focus follow the drag live
//! in the viewport inside one edit scope (Escape rolls the gesture back, release keeps one undo
//! entry), while the orthographic height, the pixel frame and the aim field settle on release; typed
//! text lands after a short debounce.
//! The active-camera toggle is a single command of its own.
//!
//! The lens is saved with the camera ([ADR 0249]), so a scene renders the picture its author framed
//! from the window, the command line and the assistant alike.
//!
//! [ADR 0036]: ../docs/decisions/0036-cameras-and-lights-are-scene-objects.md
//! [ADR 0249]: ../docs/decisions/0249-a-cameras-lens-is-document-data.md
//! [ADR 0350]: ../docs/decisions/0350-a-camera-lens-is-read-in-photographic-numbers.md

use egui::Ui;
use engine::scene_cmds::{
    CAMERA_AIM_SET_ID, CAMERA_LENS_SET_ID, CAMERA_LOOK_CLEAR_ID, CAMERA_LOOK_SET_ID, CAMERA_PROJECTION_SET_ID,
    CAMERA_SIZE_SET_ID, SCENE_ACTIVE_CAMERA_SET_ID,
};
use engine::{
    CameraAimSet, CameraLensSet, CameraLookClear, CameraLookSet, CameraProjectionSet, CameraSizeSet, EditScope,
    SceneActiveCameraSet, Session,
};
use geom::DVec3;
use model::{
    CAMERA_PRESETS, CameraLens, CameraLook, CameraLookPreset, CameraPreset, CameraProjection, CameraSize, Id,
    LOOK_PRESETS, Placement,
};
use text::{Lang, Message};
use units::{Degrees, Length};

use crate::command::{dispatch, json};
use crate::scrub::{self, CommitPolicy, Scrub};
use crate::section::section;
use crate::theme;

/// The field of view a perspective camera starts from when the draft has no perspective value.
const DEFAULT_FOV_DEGREES: f64 = 50.0;

/// The focal length a camera starts from when the draft has no perspective value, in millimetres.
const DEFAULT_FOCAL_MILLIMETRES: f64 = 50.0;

/// The height an orthographic camera starts from when the draft has no orthographic value.
const DEFAULT_HEIGHT_MILLIMETRES: f64 = 2_000.0;

/// The distance along the camera's local `-Z` where the Aim section's target point sits, in mm.
const AIM_TARGET_DISTANCE_MM: f64 = 1_000.0;

/// The largest target coordinate the Aim fields accept, in millimetres.
const AIM_LIMIT_MM: f64 = model::MAX_CONTOUR_COORDINATE.micrometres() as f64 / 1_000.0;

/// Persistent state of the camera card.
#[derive(Debug, Default)]
pub struct CameraCard {
    draft: Option<Draft>,
    error: Option<String>,
    /// The search text of the camera preset list (U228); view state, not document data.
    preset_search: String,
}

/// The active view's camera state, read by the camera card (U184, U227).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewCameraState {
    /// The authored camera the active view looks through, or `None` in free view.
    pub camera: Option<Id>,
    /// Whether navigation keeps that camera (a pinned view).
    pub pinned: bool,
    /// The camera whose next viewport click picks the focus distance, when pick mode is armed.
    pub focus_pick: Option<Id>,
    /// Whether the active view's depth-of-field preview is on (U240).
    pub dof_preview: bool,
    /// Whether this card is the viewport inspector's card, where the preview switch lives. The
    /// Render place's camera settings draw the same lens fields without it (U240).
    pub dof_preview_available: bool,
}

/// What the camera card asks the shell to do to a camera's focus (U227).
///
/// Unlike [`ViewCameraRequest`], these touch the document through `camera.lens.set`: auto-focus
/// finds the nearest solid along the camera's aim ray, and pick arms the next viewport click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraFocusRequest {
    /// Focus on the nearest solid surface along the camera's aim ray.
    Auto {
        /// The camera whose focus changes.
        camera: Id,
    },
    /// Arm or disarm a viewport surface pick for this camera's focus.
    Pick {
        /// The camera whose focus the click writes.
        camera: Id,
    },
    /// Focus the surface under the pointer last seen in the active view (U238).
    Cursor {
        /// The camera whose focus changes.
        camera: Id,
    },
}

/// What one draw of the camera card asks of the shell (U227).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CameraCardOutcome {
    /// A view-camera change (look through, pin, free view).
    pub view: Option<ViewCameraRequest>,
    /// A focus action from the Lens section.
    pub focus: Option<CameraFocusRequest>,
    /// The depth-of-field preview switch's new value (U240), view state only.
    pub dof_preview: Option<bool>,
}

/// What the camera card asks the shell to do to the active view's camera mode (U184).
///
/// This is view state, not a document command: applying it moves no revision and leaves no undo
/// entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewCameraRequest {
    /// Look through this authored camera; `pinned` locks navigation to it.
    LookFrom {
        /// The camera node to look through.
        camera: Id,
        /// Whether the view is pinned to that camera.
        pinned: bool,
    },
    /// Return the active view to its own navigable camera.
    Free,
}

/// The values being edited and the projection they were read from.
///
/// The numbers are the field's own units — degrees and millimetres — because that is what a scrub
/// moves; the document keeps [`Degrees`] and [`Length`], and the card converts at the command edge.
#[derive(Clone, Debug, PartialEq)]
struct Draft {
    camera: Id,
    base: (CameraProjection, CameraLens, CameraSize, Placement),
    perspective: bool,
    fov: f64,
    focal_mm: f64,
    fstop: f64,
    height: f64,
    sensor_mm: f64,
    aperture_mm: f64,
    focus_mm: f64,
    width: u32,
    height_px: u32,
    target: [f64; 3],
}

impl Draft {
    fn new(camera: Id, projection: CameraProjection, lens: CameraLens, size: CameraSize, world: Placement) -> Self {
        let (fov, height) = match projection {
            CameraProjection::Perspective { fov_y } => (fov_y.degrees_f64(), DEFAULT_HEIGHT_MILLIMETRES),
            CameraProjection::Orthographic { height } => (DEFAULT_FOV_DEGREES, height.millimetres_f64()),
        };
        let perspective = matches!(projection, CameraProjection::Perspective { .. });
        let sensor_mm = lens.sensor_height().millimetres_f64();
        let aperture_mm = lens.aperture().millimetres_f64();
        let focal_mm = focal_from_fov(fov, sensor_mm).unwrap_or(DEFAULT_FOCAL_MILLIMETRES);
        Self {
            camera,
            base: (projection, lens, size, world),
            perspective,
            fov,
            focal_mm,
            fstop: f_number(aperture_mm, focal_mm),
            height,
            sensor_mm,
            aperture_mm,
            focus_mm: lens.focus().millimetres_f64(),
            width: size.width(),
            height_px: size.height(),
            target: aim_point(world),
        }
    }
}

/// The focal length, in millimetres, a perspective camera of `fov_deg` vertical degrees has on a
/// film `sensor_mm` high: `f = (sensor / 2) / tan(fov / 2)`.
fn focal_from_fov(fov_deg: f64, sensor_mm: f64) -> Option<f64> {
    if !fov_deg.is_finite() || !sensor_mm.is_finite() || fov_deg <= 0.0 || fov_deg >= 180.0 || sensor_mm <= 0.0 {
        return None;
    }
    let focal = sensor_mm * 0.5 / (fov_deg.to_radians() * 0.5).tan();
    (focal.is_finite() && focal > 0.0).then_some(focal)
}

/// The vertical field of view, in degrees, of a `focal_mm` lens on a film `sensor_mm` high:
/// `fov = 2 atan(sensor / (2 f))`.
fn fov_from_focal(focal_mm: f64, sensor_mm: f64) -> Option<f64> {
    if !focal_mm.is_finite() || !sensor_mm.is_finite() || focal_mm <= 0.0 || sensor_mm <= 0.0 {
        return None;
    }
    let fov = 2.0 * (sensor_mm * 0.5 / focal_mm).atan().to_degrees();
    fov.is_finite().then_some(fov)
}

/// The f-stop a lens has: `N = f / (2 a)`, and zero when the aperture is closed (a pinhole).
fn f_number(aperture_mm: f64, focal_mm: f64) -> f64 {
    if aperture_mm.is_finite() && focal_mm.is_finite() && aperture_mm > 0.0 && focal_mm > 0.0 {
        focal_mm / (2.0 * aperture_mm)
    } else {
        0.0
    }
}

/// The aperture radius, in millimetres, an f-stop opens to: `a = f / (2 N)`, and zero for f/0.
fn aperture_from_fstop(fstop: f64, focal_mm: f64) -> f64 {
    if fstop.is_finite() && focal_mm.is_finite() && fstop > 0.0 && focal_mm > 0.0 {
        focal_mm / (2.0 * fstop)
    } else {
        0.0
    }
}

/// The world target an aim shows: one metre along the node's local `-Z` from its eye.
fn aim_point(world: Placement) -> [f64; 3] {
    let point = world.translation() + world.transform_vector(-DVec3::Z) * AIM_TARGET_DISTANCE_MM;
    [point.x, point.y, point.z]
}

impl CameraCard {
    /// Draws the camera card and dispatches accepted edits, answering a view-camera request.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        session: &mut Session,
        camera_id: Id,
        view: ViewCameraState,
    ) -> CameraCardOutcome {
        // One token per frame for the two projection fields: the edit that takes it is one undo entry.
        let fresh = session.edit_scope();
        let Some(camera) = session.project().camera(camera_id) else {
            self.draft = None;
            self.error = None;
            return CameraCardOutcome::default();
        };
        crate::targets::register_at(
            ui.ctx(),
            "ui.camera_card",
            camera.name(),
            crate::targets::TargetKind::Surface,
            ui.available_rect_before_wrap(),
        );
        let world = session.project().world_placement(camera_id).unwrap_or(camera.placement());
        let project = (camera.projection(), camera.lens(), camera.size(), world);
        let camera_look = camera.look().cloned();
        if self.draft.as_ref().is_none_or(|draft| draft.camera != camera_id || draft.base != project) {
            self.error = None;
            self.draft = Some(Draft::new(camera_id, project.0, project.1, project.2, project.3));
        }
        let lang = crate::language(ui.ctx());
        let current_preset =
            CAMERA_PRESETS.iter().find(|preset| preset_matches_values(preset, project.0, project.1, project.2));
        let mut preset_choice = None;
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(Message::SectionPresets.text(lang));
            let current_name = current_preset
                .map_or_else(|| Message::PresetCustom.text(lang).to_owned(), |preset| preset.name.to_owned());
            egui::ComboBox::from_id_salt("camera.presets")
                .selected_text(egui::RichText::new(current_name).color(theme::text(ui)))
                .width(180.0)
                .show_ui(ui, |ui| {
                    ui.set_min_width(260.0);
                    if ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                        self.preset_search.clear();
                    }
                    let search = ui.add(
                        egui::TextEdit::singleline(&mut self.preset_search)
                            .hint_text(Message::PresetSearch.text(lang))
                            .desired_width(f32::INFINITY),
                    );
                    // The search field takes the keyboard when the dropdown opens, so a maker can
                    // type a camera name straight away without a second click (U232).
                    if !search.has_focus() && !ui.ctx().text_edit_focused() {
                        search.request_focus();
                    }
                    let matched: Vec<&CameraPreset> = CAMERA_PRESETS
                        .iter()
                        .filter(|preset| preset_matches_query(preset, &self.preset_search))
                        .collect();
                    if matched.is_empty() {
                        ui.label(Message::PresetEmpty.text(lang));
                    } else {
                        egui::ScrollArea::vertical().max_height(160.0).auto_shrink([false, true]).show(ui, |ui| {
                            for preset in matched {
                                let selected = current_preset.is_some_and(|current| current.id == preset.id);
                                let focal = preset.focal_length.millimetres_f64().round() as i64;
                                let sensor = preset.sensor_height.millimetres_f64().round() as i64;
                                let fstop = format_fstop(preset.fstop);
                                let summary =
                                    Message::PresetSummary.with(lang, [focal.to_string(), fstop, sensor.to_string()]);
                                if ui.selectable_label(selected, preset.name).on_hover_text(summary).clicked() {
                                    preset_choice = Some(*preset);
                                    ui.close();
                                }
                            }
                        });
                    }
                });
        });
        if let Some(preset) = preset_choice {
            match apply_preset(session, camera_id, &preset, lang) {
                Ok(()) => {
                    self.error = None;
                    self.draft = None;
                }
                Err(error) => self.error = Some(error),
            }
            ui.ctx().request_repaint();
            return CameraCardOutcome::default();
        }
        let Some(draft) = self.draft.as_mut() else {
            return CameraCardOutcome::default();
        };
        let mut switched = false;
        let mut commit = None;
        // The lens takes its own token: the two commands write two fields of one camera, and a frame
        // that edits only the focus must not rewrite the projection beside it (Y11).
        let mut lens_commit = None;
        // Whether the commit belongs to a live drag still in flight (U239): the card keeps its draft
        // baseline in step instead of rebuilding the field text from the quantised document.
        let mut projection_dragging = false;
        let mut lens_dragging = false;
        let mut settled_drag = false;
        let mut size_commit = None;
        let mut aim_commit = None;
        let mut focus_request = None;
        let mut dof_request = None;
        let aim_fresh = session.edit_scope();
        let mut cancelled = Vec::new();
        let mut refused = None;
        let (focal_before, fstop_before, sensor_before) = (draft.focal_mm, draft.fstop, draft.sensor_mm);
        ui.separator();
        section(ui, "camera.projection", Message::SectionProjection.text(lang), false, |ui| {
            ui.horizontal(|ui| {
                switched |= ui.radio_value(&mut draft.perspective, true, Message::Perspective.text(lang)).changed();
                switched |= ui.radio_value(&mut draft.perspective, false, Message::Orthographic.text(lang)).changed();
            });
            if draft.perspective {
                ui.horizontal(|ui| {
                    ui.label(Message::LensFocalLength.text(lang));
                    let outcome = Scrub::new(&mut draft.focal_mm)
                        .speed(1.0)
                        .range(1.0..=100_000.0)
                        .decimals(1)
                        .unit("mm")
                        .policy(CommitPolicy::Live)
                        .edit(fresh)
                        .show(ui);
                    settled_drag |= outcome.response.drag_stopped();
                    if outcome.commit {
                        commit = outcome.scope;
                        projection_dragging = outcome.response.dragged() && !outcome.response.drag_stopped();
                    }
                    refused = refused.or(outcome.error);
                    cancelled.extend(outcome.cancelled);
                });
                ui.label(Message::LensFocalRange.text(lang));
            } else {
                ui.horizontal(|ui| {
                    ui.label(Message::FieldHeight.text(lang));
                    let outcome = Scrub::new(&mut draft.height)
                        .speed(5.0)
                        .range(0.001..=1_000_000.0)
                        .decimals(3)
                        .unit("mm")
                        .parse(scrub::parse_millimetres)
                        .policy(CommitPolicy::OnRelease)
                        .edit(fresh)
                        .show(ui);
                    if outcome.commit {
                        commit = outcome.scope;
                    }
                    refused = refused.or(outcome.error);
                    cancelled.extend(outcome.cancelled);
                });
                ui.label(Message::PositiveAtMost.with(lang, [CameraProjectionBounds::MAX_HEIGHT]));
            }
        });

        // The lens: the f-stop, the film height and the focus distance, read in photographic numbers
        // while the document keeps the aperture radius and the focus (ADR 0249, ADR 0350). The same
        // rows stand in both projections; an orthographic view has no lens to focus, so the f-stop
        // row is shown disabled with a sentence instead of vanishing.
        ui.separator();
        section(ui, "camera.lens", Message::SectionLens.text(lang), false, |ui| {
            ui.add_enabled_ui(draft.perspective, |ui| {
                ui.horizontal(|ui| {
                    ui.label(Message::LensFStop.text(lang));
                    let outcome = Scrub::new(&mut draft.fstop)
                        .speed(0.1)
                        .range(0.0..=1_000_000.0)
                        .decimals(2)
                        .policy(CommitPolicy::Live)
                        .edit(fresh)
                        .show(ui);
                    settled_drag |= outcome.response.drag_stopped();
                    if outcome.commit {
                        lens_commit = outcome.scope;
                        lens_dragging = outcome.response.dragged() && !outcome.response.drag_stopped();
                    }
                    refused = refused.or(outcome.error);
                    cancelled.extend(outcome.cancelled);
                });
            });
            ui.horizontal(|ui| {
                ui.label(Message::LensSensor.text(lang));
                let outcome = Scrub::new(&mut draft.sensor_mm)
                    .speed(0.5)
                    .range(CameraLensBounds::MIN_SENSOR_MM..=CameraLensBounds::MAX_SENSOR_MM)
                    .decimals(1)
                    .unit("mm")
                    .policy(CommitPolicy::Live)
                    .edit(fresh)
                    .show(ui);
                settled_drag |= outcome.response.drag_stopped();
                if outcome.commit {
                    lens_commit = outcome.scope;
                    lens_dragging = outcome.response.dragged() && !outcome.response.drag_stopped();
                }
                refused = refused.or(outcome.error);
                cancelled.extend(outcome.cancelled);
            });
            ui.horizontal(|ui| {
                ui.label(Message::LensFocus.text(lang));
                let outcome = Scrub::new(&mut draft.focus_mm)
                    .speed(20.0)
                    .range(CameraLensBounds::MIN_FOCUS_MM..=CameraLensBounds::MAX_FOCUS_MM)
                    .decimals(0)
                    .unit("mm")
                    .policy(CommitPolicy::Live)
                    .edit(fresh)
                    .show(ui);
                settled_drag |= outcome.response.drag_stopped();
                if outcome.commit {
                    lens_commit = outcome.scope;
                    lens_dragging = outcome.response.dragged() && !outcome.response.drag_stopped();
                }
                refused = refused.or(outcome.error);
                cancelled.extend(outcome.cancelled);
            });
            ui.horizontal(|ui| {
                let auto = ui.button(Message::FocusAuto.text(lang));
                crate::targets::register_control(
                    ui.ctx(),
                    "ui.camera_card.focus_auto",
                    Message::FocusAuto.text(lang),
                    true,
                    None,
                    &auto,
                );
                if auto.clicked() {
                    focus_request = Some(CameraFocusRequest::Auto { camera: camera_id });
                }
                let armed = view.focus_pick == Some(camera_id);
                let pick = ui.selectable_label(armed, Message::FocusPick.text(lang));
                crate::targets::register(
                    ui.ctx(),
                    crate::targets::Target::new(
                        "ui.camera_card.focus_pick",
                        Message::FocusPick.text(lang),
                        crate::targets::TargetKind::Control,
                    )
                    .value(if armed { "armed" } else { "idle" })
                    .rect(pick.rect.is_positive().then_some(pick.rect)),
                );
                if pick.clicked() {
                    focus_request = Some(CameraFocusRequest::Pick { camera: camera_id });
                }
                let cursor =
                    ui.button(Message::FocusCursor.text(lang)).on_hover_text(Message::FocusCursorHint.text(lang));
                crate::targets::register_control(
                    ui.ctx(),
                    "ui.camera_card.focus_cursor",
                    Message::FocusCursor.text(lang),
                    true,
                    Some(Message::FocusCursorHint.text(lang).to_owned()),
                    &cursor,
                );
                if cursor.clicked() {
                    focus_request = Some(CameraFocusRequest::Cursor { camera: camera_id });
                }
            });
            if view.focus_pick == Some(camera_id) {
                ui.label(Message::FocusPickHint.text(lang));
            }
            ui.label(Message::FocusCursorHint.text(lang));
            ui.label(if draft.perspective {
                Message::LensRange.text(lang)
            } else {
                Message::LensOrthographic.text(lang)
            });
            if view.dof_preview_available {
                ui.separator();
                let looking = view.camera == Some(camera_id);
                let enabled = looking && draft.perspective;
                let mut preview = view.dof_preview;
                let response =
                    ui.add_enabled(enabled, egui::Checkbox::new(&mut preview, Message::DepthOfFieldPreview.text(lang)));
                if enabled && response.changed() {
                    dof_request = Some(preview);
                }
                if !looking {
                    ui.label(
                        egui::RichText::new(Message::DepthOfFieldLookThrough.text(lang))
                            .small()
                            .color(theme::text_dim(ui)),
                    );
                } else if !draft.perspective {
                    ui.label(
                        egui::RichText::new(Message::DepthOfFieldPerspective.text(lang))
                            .small()
                            .color(theme::text_dim(ui)),
                    );
                } else if draft.aperture_mm <= 0.0 {
                    ui.label(
                        egui::RichText::new(Message::DepthOfFieldPinhole.text(lang)).small().color(theme::text_dim(ui)),
                    );
                } else if !preview {
                    ui.label(
                        egui::RichText::new(Message::DepthOfFieldRenderHint.text(lang))
                            .small()
                            .color(theme::text_dim(ui)),
                    );
                    if ui.button(Message::DepthOfFieldEnablePreview.text(lang)).clicked() {
                        dof_request = Some(true);
                    }
                }
            }
        });

        // Keep the derived photographic numbers in step with the canonical ones: a typed focal
        // length moves the field of view, an f-stop opens or closes the stored aperture radius, and
        // a new sensor height rescales the focal length of the same field of view.
        if draft.focal_mm != focal_before {
            if let Some(fov) = fov_from_focal(draft.focal_mm, draft.sensor_mm) {
                draft.fov = fov;
            }
            draft.fstop = f_number(draft.aperture_mm, draft.focal_mm);
        } else if draft.fstop != fstop_before {
            draft.aperture_mm = aperture_from_fstop(draft.fstop, draft.focal_mm);
        } else if draft.sensor_mm != sensor_before
            && let Some(focal) = focal_from_fov(draft.fov, draft.sensor_mm)
        {
            draft.focal_mm = focal;
            draft.fstop = f_number(draft.aperture_mm, draft.focal_mm);
        }

        // The frame size: the pixel rectangle the render place resets its picture size to (U167).
        // Like the projection and the lens, it is the camera's own field and one command of its own.
        ui.separator();
        section(ui, "camera.size", Message::SectionCameraSize.text(lang), false, |ui| {
            ui.horizontal(|ui| {
                ui.label(Message::CameraWidth.text(lang));
                let outcome = Scrub::new(&mut draft.width)
                    .speed(1.0)
                    .range(CameraSize::MIN_SIDE..=CameraSize::MAX_SIDE)
                    .decimals(0)
                    .unit("px")
                    .policy(CommitPolicy::OnRelease)
                    .edit(fresh)
                    .show(ui);
                if outcome.commit {
                    size_commit = outcome.scope;
                }
                refused = refused.or(outcome.error);
                cancelled.extend(outcome.cancelled);
            });
            ui.horizontal(|ui| {
                ui.label(Message::CameraHeight.text(lang));
                let outcome = Scrub::new(&mut draft.height_px)
                    .speed(1.0)
                    .range(CameraSize::MIN_SIDE..=CameraSize::MAX_SIDE)
                    .decimals(0)
                    .unit("px")
                    .policy(CommitPolicy::OnRelease)
                    .edit(fresh)
                    .show(ui);
                if outcome.commit {
                    size_commit = outcome.scope;
                }
                refused = refused.or(outcome.error);
                cancelled.extend(outcome.cancelled);
            });
            ui.label(Message::CameraSizeRange.text(lang));
        });

        // The optional physical look profile: one combo row, a readout and a short hint; the
        // numeric channels stay out of the card and live in the document's look value (U241).
        let mut look_choice: Option<Option<&CameraLookPreset>> = None;
        let mut clear_look = false;
        ui.separator();
        section(ui, "camera.look", Message::SectionLook.text(lang), false, |ui| {
            let current_profile = camera_look
                .as_ref()
                .and_then(|look| LOOK_PRESETS.iter().find(|preset| look_matches_preset(preset, look)));
            let current_name = match (&camera_look, current_profile) {
                (None, _) => Message::LookOff.text(lang).to_owned(),
                (Some(_), Some(preset)) => look_profile_name(preset.id, lang).to_owned(),
                (Some(_), None) => Message::PresetCustom.text(lang).to_owned(),
            };
            ui.horizontal(|ui| {
                ui.label(Message::LookCurrent.with(lang, [current_name.clone()]));
                egui::ComboBox::from_id_salt("camera.look")
                    .selected_text(egui::RichText::new(current_name).color(theme::text(ui)))
                    .width(160.0)
                    .show_ui(ui, |ui| {
                        ui.set_min_width(220.0);
                        if ui.selectable_label(camera_look.is_none(), Message::LookOff.text(lang)).clicked() {
                            clear_look = true;
                            ui.close();
                        }
                        for preset in LOOK_PRESETS {
                            let selected = current_profile.is_some_and(|current| current.id == preset.id);
                            let name = look_profile_name(preset.id, lang);
                            if ui.selectable_label(selected, name).on_hover_text(preset.name).clicked() {
                                look_choice = Some(Some(preset));
                                ui.close();
                            }
                        }
                    });
            });
            if let Some(look) = &camera_look
                && draft_perspective(project.0)
                && let Some(fstop) = look_fstop(project.0, project.1)
                && look.transmission() < 1.0
                && let Some(t_stop) = look.t_stop(fstop)
            {
                let percent = (look.transmission() * 100.0).round() as i64;
                ui.label(
                    egui::RichText::new(
                        Message::LookTransmission.with(lang, [format_fstop(t_stop), percent.to_string()]),
                    )
                    .small()
                    .color(theme::text_dim(ui)),
                );
            }
            ui.label(egui::RichText::new(Message::LookHint.text(lang)).small().color(theme::text_dim(ui)));
        });
        // The aim: a world target point the camera looks at with its local +Y (U212), typed as        // The aim: a world target point the camera looks at with its local +Y (U212), typed as
        // three millimetres instead of Euler angles and written by its own command.
        ui.separator();
        section(ui, "camera.aim", Message::SectionAim.text(lang), false, |ui| {
            for (axis, value) in ["X", "Y", "Z"].into_iter().zip(draft.target.iter_mut()) {
                ui.horizontal(|ui| {
                    ui.label(Message::AimTargetAxis.with(lang, [axis]));
                    let outcome = Scrub::new(value)
                        .speed(10.0)
                        .range(-AIM_LIMIT_MM..=AIM_LIMIT_MM)
                        .decimals(1)
                        .unit("mm")
                        .policy(CommitPolicy::OnRelease)
                        .edit(aim_fresh)
                        .show(ui);
                    if outcome.commit {
                        aim_commit = outcome.scope;
                    }
                    refused = refused.or(outcome.error);
                    cancelled.extend(outcome.cancelled);
                });
            }
        });

        // Take a snapshot so the document borrow ends before a command runs: all readers run here,
        // while the draft is still borrowed, and nothing below touches it again.
        let next = projection_from_draft(draft, lang);
        let next_lens = lens_from_draft(draft, lang);
        let next_size = size_from_draft(draft, lang);
        let next_target = target_from_draft(draft, lang);
        if let Some(message) = refused {
            ui.colored_label(theme::danger(ui), message.text(lang));
        }
        if let Some(error) = &self.error {
            ui.colored_label(theme::danger(ui), error);
        }

        for scope in cancelled {
            session.cancel_edit(scope);
        }

        let projection_change = if !switched && commit.is_none() {
            None
        } else {
            match next {
                Ok(next) => Some(Ok((commit, next))),
                Err(error) => Some(Err(error)),
            }
        };
        let dispatched = projection_change.is_some();
        match projection_change {
            Some(Ok((scope, next))) => match apply_projection(session, camera_id, next, scope) {
                Ok(()) => {
                    self.error = None;
                    if projection_dragging {
                        sync_draft_base(session, camera_id, &mut self.draft);
                    } else {
                        self.draft = None;
                    }
                }
                Err(error) => self.error = Some(error),
            },
            Some(Err(error)) => self.error = Some(error),
            None => {
                if let Some(error) = refused {
                    self.error = Some(error.text(lang).to_owned());
                }
            }
        }
        // The lens is one command of its own, and it runs only when one of its two fields committed:
        // a drag of the aperture is one entry, and a projection edit never rewrites it.
        let lens_dispatched = if lens_commit.is_some() {
            match next_lens {
                Err(error) => self.error = Some(error),
                Ok(lens) => match apply_lens(session, camera_id, lens, lens_commit) {
                    Ok(()) => {
                        if lens_dragging {
                            sync_draft_base(session, camera_id, &mut self.draft);
                        } else {
                            self.draft = None;
                        }
                    }
                    Err(error) => self.error = Some(error),
                },
            }
            true
        } else {
            false
        };
        let size_dispatched = if size_commit.is_some() {
            match next_size {
                Err(error) => {
                    self.error = Some(error);
                    true
                }
                Ok(size) => match apply_size(session, camera_id, size, size_commit) {
                    Ok(()) => {
                        self.draft = None;
                        true
                    }
                    Err(error) => {
                        self.error = Some(error);
                        true
                    }
                },
            }
        } else {
            false
        };
        let aim_dispatched = if aim_commit.is_some() {
            match next_target {
                Err(error) => {
                    self.error = Some(error);
                    true
                }
                Ok(target) => match apply_aim(session, camera_id, target, aim_commit) {
                    Ok(()) => {
                        self.draft = None;
                        true
                    }
                    Err(error) => {
                        self.error = Some(error);
                        true
                    }
                },
            }
        } else {
            false
        };
        let look_dispatched = if clear_look || look_choice.is_some() {
            let result = if clear_look {
                apply_look_clear(session, camera_id)
            } else if let Some(Some(preset)) = look_choice {
                match preset.look() {
                    Ok(look) => apply_look(session, camera_id, look),
                    Err(_) => Err(Message::LookInvalid.text(lang).to_owned()),
                }
            } else {
                Ok(())
            };
            match result {
                Ok(()) => {
                    self.error = None;
                    self.draft = None;
                }
                Err(error) => self.error = Some(error),
            }
            true
        } else {
            false
        };
        if settled_drag && self.error.is_none() {
            self.draft = None;
        }
        if dispatched
            || lens_dispatched
            || size_dispatched
            || aim_dispatched
            || look_dispatched
            || refused.is_some()
            || focus_request.is_some()
        {
            ui.ctx().request_repaint();
        }

        let mut active = session.project().active_camera() == Some(camera_id);
        ui.separator();
        let mut requested = None;
        section(ui, "camera.active", Message::SectionRenderView.text(lang), false, |ui| {
            let active_box = ui.checkbox(&mut active, Message::RenderFromCamera.text(lang));
            crate::targets::register(
                ui.ctx(),
                crate::targets::Target::new(
                    "ui.camera_card.render_active",
                    Message::RenderFromCamera.text(lang),
                    crate::targets::TargetKind::Control,
                )
                .value(if active { "on" } else { "off" })
                .rect(active_box.rect.is_positive().then_some(active_box.rect)),
            );
            if active_box.changed() {
                let request = SceneActiveCameraSet { camera: active.then_some(camera_id) };
                if let Err(error) = set_active_camera(session, request) {
                    self.error = Some(error);
                }
                ui.ctx().request_repaint();
            }
            let looking = view.camera == Some(camera_id);
            ui.horizontal(|ui| {
                let label = if looking { Message::ViewCameraFree } else { Message::ViewCameraLookFrom };
                let look_button = ui.button(label.text(lang));
                crate::targets::register(
                    ui.ctx(),
                    crate::targets::Target::new(
                        "ui.camera_card.view_camera",
                        label.text(lang),
                        crate::targets::TargetKind::Control,
                    )
                    .value(if looking { "looking" } else { "free" })
                    .rect(look_button.rect.is_positive().then_some(look_button.rect)),
                );
                if look_button.clicked() {
                    requested = Some(if looking {
                        ViewCameraRequest::Free
                    } else {
                        ViewCameraRequest::LookFrom { camera: camera_id, pinned: false }
                    });
                }
                let mut pinned = looking && view.pinned;
                let pin = ui.add_enabled(looking, egui::Checkbox::new(&mut pinned, Message::ViewCameraPin.text(lang)));
                let pin = crate::icons::hinted(
                    pin,
                    if looking { Message::ViewCameraPinHint } else { Message::RefusalCameraNotLooking }.text(lang),
                    looking,
                );
                if pin.changed() && looking {
                    requested = Some(ViewCameraRequest::LookFrom { camera: camera_id, pinned });
                }
            });
        });
        CameraCardOutcome { view: requested, focus: focus_request, dof_preview: dof_request }
    }
}

/// The localized generic name of a built-in look profile.
fn look_profile_name(id: &str, lang: Lang) -> &'static str {
    match id {
        "natural" => Message::LookProfileNatural.text(lang),
        "warm-print" => Message::LookProfileWarmPrint.text(lang),
        "cool-clear" => Message::LookProfileCoolClear.text(lang),
        "high-contrast" => Message::LookProfileHighContrast.text(lang),
        "muted-matte" => Message::LookProfileMutedMatte.text(lang),
        "monochrome" => Message::LookProfileMonochrome.text(lang),
        _ => "",
    }
}

/// Whether a camera look's channels equal a built-in generic profile.
fn look_matches_preset(preset: &CameraLookPreset, look: &CameraLook) -> bool {
    look.matrix() == preset.matrix
        && look.tone() == preset.tone
        && look.vignette() == preset.vignette
        && look.transmission() == preset.transmission
        && look.grain() == preset.grain
}

/// Whether a projection is perspective.
fn draft_perspective(projection: CameraProjection) -> bool {
    matches!(projection, CameraProjection::Perspective { .. })
}

/// The f-number of a perspective camera, or `None` for an orthographic or pinhole camera.
fn look_fstop(projection: CameraProjection, lens: CameraLens) -> Option<f64> {
    let CameraProjection::Perspective { fov_y } = projection else { return None };
    let sensor = lens.sensor_height().millimetres_f64();
    let focal = focal_from_fov(fov_y.degrees_f64(), sensor)?;
    let fstop = f_number(lens.aperture().millimetres_f64(), focal);
    (fstop > 0.0).then_some(fstop)
}

/// Applies a camera look in one command and one undo entry.
fn apply_look(session: &mut Session, camera: Id, look: CameraLook) -> Result<(), String> {
    let params = json(&CameraLookSet { camera, look })?;
    dispatch(session, CAMERA_LOOK_SET_ID, &params).map(|_| ())
}

/// Clears a camera look in one command and one undo entry.
fn apply_look_clear(session: &mut Session, camera: Id) -> Result<(), String> {
    let params = json(&CameraLookClear { camera })?;
    dispatch(session, CAMERA_LOOK_CLEAR_ID, &params).map(|_| ())
}

/// Whether the query matches a preset's name, slug or keywords; an empty query matches all.
fn preset_matches_query(preset: &CameraPreset, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || preset.name.to_lowercase().contains(&query)
        || preset.id.to_lowercase().contains(&query)
        || preset.keywords.to_lowercase().contains(&query)
}

/// Whether the camera's current projection, lens and frame equal this preset.
fn preset_matches_values(
    preset: &CameraPreset,
    projection: CameraProjection,
    lens: CameraLens,
    size: CameraSize,
) -> bool {
    preset.projection() == Ok(projection) && preset.lens() == Ok(lens) && preset.size() == Ok(size)
}

/// Formats an f-number without a trailing `.0`.
fn format_fstop(fstop: f64) -> String {
    let text = format!("{fstop:.1}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Applies one preset as projection, lens and frame in one edit scope and one undo entry.
fn apply_preset(session: &mut Session, camera: Id, preset: &CameraPreset, lang: Lang) -> Result<(), String> {
    let projection = preset.projection().map_err(|_| Message::PresetInvalid.text(lang).to_owned())?;
    let lens = preset.lens().map_err(|_| Message::PresetInvalid.text(lang).to_owned())?;
    let size = preset.size().map_err(|_| Message::PresetInvalid.text(lang).to_owned())?;
    let scope = session.edit_scope();
    let result = (|| -> Result<(), String> {
        apply_projection(session, camera, projection, Some(scope))?;
        apply_lens(session, camera, lens, Some(scope))?;
        apply_size(session, camera, size, Some(scope))?;
        Ok(())
    })();
    match result {
        Ok(()) => {
            session.end_edit();
            Ok(())
        }
        Err(error) => {
            session.cancel_edit(scope);
            Err(error)
        }
    }
}

/// Ranges shown in the card; they mirror the validation in the model.
struct CameraProjectionBounds;

impl CameraProjectionBounds {
    const MIN_FOV: Degrees = Degrees::from_millidegrees(1_000);
    const MAX_FOV: Degrees = Degrees::from_millidegrees(179_000);
    const MAX_HEIGHT: Length = Length::from_micrometres(1_000_000_000);
}

/// Ranges shown for the lens; they mirror the validation in the model.
struct CameraLensBounds;

impl CameraLensBounds {
    const MIN_SENSOR_MM: f64 = 1.0;
    const MAX_SENSOR_MM: f64 = 1_000.0;
    const MIN_FOCUS_MM: f64 = 1.0;
    const MAX_FOCUS_MM: f64 = 1_000_000.0;
}

/// Reads the draft's target fields as micrometre lengths, refusing a value outside the editable range.
fn target_from_draft(draft: &Draft, lang: Lang) -> Result<[Length; 3], String> {
    let mut lengths = [Length::ZERO; 3];
    for (slot, value) in lengths.iter_mut().zip(draft.target) {
        *slot = Length::from_millimetres_f64(value).ok_or_else(|| Message::AimTargetInvalid.text(lang).to_owned())?;
    }
    Ok(lengths)
}

/// Aims the camera at a world target; with a scope, the whole drag is one undo entry.
fn apply_aim(session: &mut Session, camera: Id, target: [Length; 3], scope: Option<EditScope>) -> Result<(), String> {
    let params = json(&CameraAimSet { camera, target })?;
    match scope {
        Some(scope) => {
            session.dispatch_in(scope, CAMERA_AIM_SET_ID, &params).map(|_| ()).map_err(|error| error.to_string())
        }
        None => dispatch(session, CAMERA_AIM_SET_ID, &params).map(|_| ()),
    }
}

/// Keeps the card's draft during a live drag still in flight by moving only its baseline, so the
/// running field text is not rebuilt from the document's quantised value between frames (U239).
fn sync_draft_base(session: &Session, camera_id: Id, draft: &mut Option<Draft>) {
    let Some(draft) = draft.as_mut() else { return };
    let Some(camera) = session.project().camera(camera_id) else { return };
    let world = session.project().world_placement(camera_id).unwrap_or(camera.placement());
    draft.base = (camera.projection(), camera.lens(), camera.size(), world);
}

/// Reads the draft into a lens, refusing a value that cannot be the camera's.
fn lens_from_draft(draft: &Draft, lang: Lang) -> Result<CameraLens, String> {
    let aperture = Length::from_millimetres_f64(draft.aperture_mm)
        .ok_or_else(|| Message::FieldOfViewError.with(lang, [Message::LengthErrorOutOfRange.text(lang)]))?;
    let focus = Length::from_millimetres_f64(draft.focus_mm)
        .ok_or_else(|| Message::FieldOfViewError.with(lang, [Message::LengthErrorOutOfRange.text(lang)]))?;
    let sensor = Length::from_millimetres_f64(draft.sensor_mm)
        .ok_or_else(|| Message::FieldOfViewError.with(lang, [Message::LengthErrorOutOfRange.text(lang)]))?;
    CameraLens::with_sensor_height(aperture, focus, sensor).map_err(|_| Message::LensRange.text(lang).to_owned())
}

/// Applies the lens; with a scope, the whole drag is one undo entry.
fn apply_lens(session: &mut Session, camera: Id, lens: CameraLens, scope: Option<EditScope>) -> Result<(), String> {
    let params = json(&CameraLensSet { camera, lens })?;
    match scope {
        Some(scope) => {
            session.dispatch_in(scope, CAMERA_LENS_SET_ID, &params).map(|_| ()).map_err(|error| error.to_string())
        }
        None => dispatch(session, CAMERA_LENS_SET_ID, &params).map(|_| ()),
    }
}

/// Reads the draft into a frame size, refusing a value that cannot be the camera's.
fn size_from_draft(draft: &Draft, lang: Lang) -> Result<CameraSize, String> {
    CameraSize::new(draft.width, draft.height_px).map_err(|_| Message::CameraSizeRange.text(lang).to_owned())
}

/// Applies the frame size; with a scope, the whole drag is one undo entry.
fn apply_size(session: &mut Session, camera: Id, size: CameraSize, scope: Option<EditScope>) -> Result<(), String> {
    let params = json(&CameraSizeSet { camera, size })?;
    match scope {
        Some(scope) => {
            session.dispatch_in(scope, CAMERA_SIZE_SET_ID, &params).map(|_| ()).map_err(|error| error.to_string())
        }
        None => dispatch(session, CAMERA_SIZE_SET_ID, &params).map(|_| ()),
    }
}

/// Reads the draft into a projection, refusing a value that cannot be the camera's.
fn projection_from_draft(draft: &Draft, lang: Lang) -> Result<CameraProjection, String> {
    if draft.perspective {
        let fov = fov_from_focal(draft.focal_mm, draft.sensor_mm)
            .ok_or_else(|| Message::FieldOfViewError.with(lang, [Message::DegreesErrorOutOfRange.text(lang)]))?;
        let fov_y = scrub::degrees(fov)
            .ok_or_else(|| Message::FieldOfViewError.with(lang, [Message::DegreesErrorOutOfRange.text(lang)]))?;
        let projection = CameraProjection::Perspective { fov_y };
        if !projection.is_valid() {
            return Err(Message::FovMustBeBetween
                .with(lang, [CameraProjectionBounds::MIN_FOV, CameraProjectionBounds::MAX_FOV]));
        }
        Ok(projection)
    } else {
        let height = scrub::millimetres(draft.height)
            .ok_or_else(|| Message::OrthoHeightError.with(lang, [Message::LengthErrorOutOfRange.text(lang)]))?;
        let projection = CameraProjection::Orthographic { height };
        if !projection.is_valid() {
            return Err(Message::OrthoHeightPositiveAtMost.with(lang, [CameraProjectionBounds::MAX_HEIGHT]));
        }
        Ok(projection)
    }
}

/// Sets the projection; with a scope, the whole drag is one undo entry.
fn apply_projection(
    session: &mut Session,
    camera: Id,
    projection: CameraProjection,
    scope: Option<EditScope>,
) -> Result<(), String> {
    let params = json(&CameraProjectionSet { camera, projection })?;
    match scope {
        Some(scope) => {
            session.dispatch_in(scope, CAMERA_PROJECTION_SET_ID, &params).map(|_| ()).map_err(|error| error.to_string())
        }
        None => dispatch(session, CAMERA_PROJECTION_SET_ID, &params).map(|_| ()),
    }
}

fn set_active_camera(session: &mut Session, request: SceneActiveCameraSet) -> Result<(), String> {
    let params = json(&request)?;
    dispatch(session, SCENE_ACTIVE_CAMERA_SET_ID, &params).map(|_| ())
}
#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use engine::CameraCreate;
    use engine::scene_cmds::CAMERA_CREATE_ID;
    use model::Placement;
    use testkit::{sample_catalog, sample_project};

    use super::*;

    fn camera_session() -> (Session, Id) {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let root = session.project().root().id();
        let params = json(&CameraCreate {
            parent: root,
            name: "Camera".to_owned(),
            placement: Placement::IDENTITY,
            projection: CameraProjection::DEFAULT,
            look_at: None,
        })
        .expect("params");
        let camera =
            dispatch(&mut session, CAMERA_CREATE_ID, &params).expect("add camera").created_id().expect("a camera id");
        (session, camera)
    }

    #[test]
    fn the_draft_shows_and_parses_the_current_projection() {
        let (_, camera) = camera_session();
        let draft = Draft::new(
            camera,
            CameraProjection::DEFAULT,
            CameraLens::PINHOLE,
            CameraSize::DEFAULT,
            Placement::IDENTITY,
        );
        assert!(draft.perspective);
        assert_eq!(draft.fov, 50.0);
        assert_eq!(projection_from_draft(&draft, Lang::En), Ok(CameraProjection::DEFAULT));

        let draft = Draft { perspective: false, height: 2_000.0, ..draft };
        assert_eq!(
            projection_from_draft(&draft, Lang::En),
            Ok(CameraProjection::Orthographic { height: Length::from_millimetres(2_000).expect("height") })
        );
    }

    #[test]
    fn the_lens_is_read_from_the_camera_and_written_back_as_one_command() {
        // The lens is the camera's own setting (Y11, ADR 0249): the card reads it from the document,
        // turns two millimetre fields into one command, and applies it as one undo entry.
        let (mut session, camera) = camera_session();
        let draft = Draft::new(
            camera,
            CameraProjection::DEFAULT,
            CameraLens::PINHOLE,
            CameraSize::DEFAULT,
            Placement::IDENTITY,
        );
        assert_eq!(draft.aperture_mm, 0.0, "a camera is born a pinhole");
        assert_eq!(draft.focus_mm, 1_200.0, "and carries the default focus");
        assert_eq!(lens_from_draft(&draft, Lang::En), Ok(CameraLens::PINHOLE));

        let lensed = Draft { aperture_mm: 45.0, focus_mm: 2_000.0, ..draft.clone() };
        let lens = lens_from_draft(&lensed, Lang::En).expect("a lens");
        assert_eq!(lens.aperture(), Length::from_millimetres(45).expect("a radius"));
        assert_eq!(lens.focus(), Length::from_millimetres(2_000).expect("a focus"));

        // One dispatch, one revision, and the document holds what the card read.
        let before = session.project().revision();
        apply_lens(&mut session, camera, lens, None).expect("apply the lens");
        assert_eq!(session.project().camera(camera).expect("camera").lens(), lens);
        assert_eq!(session.project().revision(), before.checked_next().expect("one revision"));
        session.undo().expect("undo");
        assert_eq!(session.project().camera(camera).expect("camera").lens(), CameraLens::PINHOLE);

        // A radius past the cap and a focus of no distance are sentences, not dispatches.
        let too_wide = Draft { aperture_mm: 900.0, ..lensed.clone() };
        let refusal = lens_from_draft(&too_wide, Lang::En).expect_err("900 mm is not a lens");
        assert!(refusal.contains("500"), "the sentence names the cap: {refusal}");
        let no_focus = Draft { focus_mm: 0.0, ..lensed };
        assert!(lens_from_draft(&no_focus, Lang::En).is_err());
    }

    #[test]
    fn the_lens_reads_as_focal_length_fstop_and_sensor_height() {
        // ADR 0350: the document keeps the aperture radius and the field of view, the card reads and
        // writes them in photographic numbers: f = (sensor / 2) / tan(fov / 2) and a = f / (2 N).
        assert!((focal_from_fov(50.0, 24.0).expect("a focal") - 25.734).abs() < 0.01, "50 deg on 24 mm is 25.7 mm");
        assert!((fov_from_focal(50.0, 24.0).expect("a field") - 26.991).abs() < 0.01, "50 mm on full frame is 27 deg");
        assert_eq!(f_number(0.0, 50.0), 0.0, "a closed aperture is the pinhole");
        assert!((f_number(8.928_571, 50.0) - 2.8).abs() < 0.001, "f/2.8 on 50 mm is a 8.93 mm radius");
        assert!((aperture_from_fstop(2.8, 50.0) - 8.928_571).abs() < 0.001);
        assert_eq!(aperture_from_fstop(0.0, 50.0), 0.0, "f/0 closes the lens");

        let (mut session, camera) = camera_session();
        let draft = Draft::new(
            camera,
            CameraProjection::DEFAULT,
            CameraLens::PINHOLE,
            CameraSize::DEFAULT,
            Placement::IDENTITY,
        );
        assert_eq!(draft.sensor_mm, 24.0, "a camera is born on full-frame film");
        assert_eq!(draft.fstop, 0.0, "and a pinhole");
        assert!((draft.focal_mm - 25.734).abs() < 0.01);
        assert_eq!(projection_from_draft(&draft, Lang::En), Ok(CameraProjection::DEFAULT));

        // Typing a 50 mm focal length moves the field of view to 27 degrees and keeps the pinhole.
        let longer = Draft { focal_mm: 50.0, ..draft.clone() };
        let projection = projection_from_draft(&longer, Lang::En).expect("a 50 mm projection");
        let CameraProjection::Perspective { fov_y } = projection else { panic!("perspective expected") };
        assert!((fov_y.degrees_f64() - 26.991).abs() < 0.01, "{fov_y:?}");

        // Typing f/2.8 opens the stored aperture radius to f / (2 N).
        let opened = Draft { fstop: 2.8, focal_mm: 50.0, ..draft.clone() };
        let aperture = aperture_from_fstop(opened.fstop, opened.focal_mm);
        let lens = lens_from_draft(&Draft { aperture_mm: aperture, ..opened.clone() }, Lang::En).expect("a lens");
        assert!((lens.aperture().millimetres_f64() - 8.929).abs() < 0.001, "{:?}", lens.aperture());
        assert_eq!(lens.sensor_height(), Length::from_millimetres(24).expect("film"));
        assert!((f_number(lens.aperture().millimetres_f64(), 50.0) - 2.8).abs() < 0.001);

        // A 36 mm sensor at the same field of view of 50 mm focal length becomes 75 mm.
        let fov = fov_from_focal(50.0, 24.0).expect("field");
        assert!((focal_from_fov(fov, 36.0).expect("focal") - 75.0).abs() < 0.01);

        // The sensor height is stored and written back through the same lens command.
        let lensed = lens_from_draft(&Draft { sensor_mm: 36.0, ..opened.clone() }, Lang::En).expect("a lens");
        let before = session.project().revision();
        apply_lens(&mut session, camera, lensed, None).expect("apply the lens");
        assert_eq!(
            session.project().camera(camera).expect("camera").lens().sensor_height(),
            Length::from_millimetres(36).expect("film")
        );
        assert_eq!(session.project().revision(), before.checked_next().expect("one revision"));
    }

    #[test]
    fn a_value_outside_the_range_is_reported_instead_of_dispatching() {
        let (session, camera) = camera_session();
        let before = session.project().revision();
        let draft = Draft::new(
            camera,
            CameraProjection::DEFAULT,
            CameraLens::PINHOLE,
            CameraSize::DEFAULT,
            Placement::IDENTITY,
        );

        let outside = Draft { focal_mm: 0.0, ..draft.clone() };
        assert!(projection_from_draft(&outside, Lang::En).is_err());
        let too_wide = Draft { focal_mm: 1.0e9, ..draft.clone() };
        assert!(projection_from_draft(&too_wide, Lang::En).is_err(), "a lens past 179 degrees is refused");
        let zero_height = Draft { perspective: false, height: 0.0, ..draft };
        assert!(projection_from_draft(&zero_height, Lang::En).is_err());
        assert_eq!(session.project().revision(), before);
    }

    #[test]
    fn dragging_the_focal_length_is_one_undo_entry() {
        let (mut session, camera) = camera_session();
        let before = session.project().camera(camera).expect("camera").projection();
        let scope = session.edit_scope();
        for degrees in [55.0, 60.0, 65.0] {
            let focal_mm = focal_from_fov(degrees, 24.0).expect("a focal length");
            let draft = Draft {
                focal_mm,
                ..Draft::new(camera, before, CameraLens::PINHOLE, CameraSize::DEFAULT, Placement::IDENTITY)
            };
            let next = projection_from_draft(&draft, Lang::En).expect("a valid projection");
            apply_projection(&mut session, camera, next, Some(scope)).expect("set projection");
        }
        session.end_edit();
        let CameraProjection::Perspective { fov_y } = session.project().camera(camera).expect("camera").projection()
        else {
            panic!("a perspective projection");
        };
        assert!((fov_y.degrees_f64() - 65.0).abs() < 0.01, "{fov_y:?}");
        session.undo().expect("undo the drag");
        assert_eq!(
            session.project().camera(camera).expect("camera").projection(),
            before,
            "one undo returns the projection the drag started from"
        );
    }

    #[test]
    fn the_camera_frame_size_is_read_written_and_refused_outside_its_range() {
        // A camera carries its pixel frame as document data: the card reads two fields, writes them
        // back as one command and one undo entry, and refuses a side outside the renderer's range.
        let (mut session, camera) = camera_session();
        let draft = Draft::new(
            camera,
            CameraProjection::DEFAULT,
            CameraLens::PINHOLE,
            CameraSize::DEFAULT,
            Placement::IDENTITY,
        );
        assert_eq!((draft.width, draft.height_px), (1920, 1080), "a camera is born full high definition");
        assert_eq!(size_from_draft(&draft, Lang::En), Ok(CameraSize::DEFAULT));

        let wide = Draft { width: 2560, height_px: 1440, ..draft.clone() };
        let size = size_from_draft(&wide, Lang::En).expect("a valid frame");
        let before = session.project().revision();
        apply_size(&mut session, camera, size, None).expect("the frame is written");
        assert_eq!(session.project().camera(camera).expect("camera").size(), size);
        assert_eq!(session.project().revision(), before.checked_next().expect("one revision"));
        session.undo().expect("undo");
        assert_eq!(session.project().camera(camera).expect("camera").size(), CameraSize::DEFAULT);

        // Zero, a side past 8192 and a frame past 16 megapixels are sentences, not dispatches.
        for (width, height) in [(0, 1080), (8193, 1080), (4096, 4096)] {
            let bad = Draft { width, height_px: height, ..draft.clone() };
            assert!(size_from_draft(&bad, Lang::En).is_err(), "{width} × {height} is not a frame");
        }
        assert_eq!(
            CameraSize::new(8000, 8000),
            Err(model::CameraError::InvalidSize),
            "the pixel cap holds even when both sides fit"
        );
    }

    #[test]
    fn the_target_field_aims_the_camera_through_the_aim_command() {
        let (mut session, camera) = camera_session();
        let world = session.project().world_placement(camera).expect("world");
        let draft = Draft::new(camera, CameraProjection::DEFAULT, CameraLens::PINHOLE, CameraSize::DEFAULT, world);
        // A fresh camera takes the default aim, so the target follows its local -Z.
        let expected = world.translation() + world.transform_vector(-DVec3::Z) * 1_000.0;
        assert_eq!(draft.target, [expected.x, expected.y, expected.z], "the aim shows one metre along local -Z");
        assert_eq!(
            target_from_draft(&draft, Lang::En),
            Ok([
                Length::from_millimetres_f64(expected.x).expect("a target"),
                Length::from_millimetres_f64(expected.y).expect("a target"),
                Length::from_millimetres_f64(expected.z).expect("a target"),
            ])
        );

        let aimed = Draft { target: [500.0, 0.0, 1_000.0], ..draft.clone() };
        let target = target_from_draft(&aimed, Lang::En).expect("a target");
        let before = session.project().revision();
        apply_aim(&mut session, camera, target, None).expect("the camera is aimed");
        assert_eq!(session.project().revision().get(), before.get() + 1, "one aim is one revision");
        let world = session.project().world_placement(camera).expect("world");
        let forward = world.transform_vector(-DVec3::Z);
        let wanted = DVec3::new(500.0, 0.0, 1_000.0).normalize();
        assert!(forward.dot(wanted) > 1.0 - 1.0e-9, "the camera looks at the typed target");
        assert_eq!(world.translation(), DVec3::ZERO, "aiming does not move the eye");

        let eye = target_from_draft(&Draft { target: [0.0, 0.0, 0.0], ..draft }, Lang::En).expect("a target");
        let error = apply_aim(&mut session, camera, eye, None).expect_err("a target at the eye is refused");
        assert!(error.contains("target"), "{error}");
        session.undo().expect("undo the aim");
        let forward = session.project().world_placement(camera).expect("world").transform_vector(-DVec3::Z);
        let default = DVec3::from_array(draft.target);
        assert!(forward.dot(default.normalize()) > 1.0 - 1.0e-9, "the default aim returns");
    }

    #[test]
    fn the_active_camera_toggle_dispatches_one_command() {
        let (mut session, camera) = camera_session();
        set_active_camera(&mut session, SceneActiveCameraSet { camera: Some(camera) }).expect("activate");
        assert_eq!(session.project().active_camera(), Some(camera));
        set_active_camera(&mut session, SceneActiveCameraSet { camera: None }).expect("clear");
        assert_eq!(session.project().active_camera(), None);
        assert!(session.can_undo());
    }

    /// The centre of the accessibility node with `role` and label `label`.
    fn role_center(output: &egui::FullOutput, role: egui::accesskit::Role, label: &str) -> Option<egui::Pos2> {
        let update = output.platform_output.accesskit_update.as_ref()?;
        update.nodes.iter().find_map(|(_, node)| {
            if node.role() != role || node.label() != Some(label) {
                return None;
            }
            let bounds = node.bounds()?;
            Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
        })
    }

    #[test]
    fn the_card_asks_the_shell_to_look_through_and_pin_the_view_without_an_edit() {
        use egui::{Event, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};
        fn frame(
            ctx: &egui::Context,
            session: &mut Session,
            card: &mut CameraCard,
            camera: Id,
            screen: Rect,
            view: ViewCameraState,
            events: Vec<Event>,
        ) -> (egui::FullOutput, CameraCardOutcome) {
            let mut outcome = CameraCardOutcome::default();
            let output = ctx.run_ui(RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                ui.set_width(300.0);
                outcome = card.show(ui, session, camera, view);
            });
            (output, outcome)
        }
        let (mut session, camera) = camera_session();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        crate::theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(340.0, 1600.0));
        let mut card = CameraCard::default();
        let opened = crate::section::opening::card(&ctx, screen, |ui| {
            ui.set_width(300.0);
            let _ = card.show(ui, &mut session, camera, ViewCameraState::default());
        });
        opened.drop_without_applying_deltas();
        let before = session.project().revision();

        let (output, _) = frame(&ctx, &mut session, &mut card, camera, screen, ViewCameraState::default(), Vec::new());
        let at = role_center(&output, egui::accesskit::Role::Button, Message::ViewCameraLookFrom.text(crate::Lang::En))
            .expect("the card offers Look from this camera");
        output.drop_without_applying_deltas();
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut request = None;
        for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)]] {
            let (output, asked) =
                frame(&ctx, &mut session, &mut card, camera, screen, ViewCameraState::default(), events);
            if asked.view.is_some() {
                request = asked.view;
            }
            output.drop_without_applying_deltas();
        }
        assert_eq!(request, Some(ViewCameraRequest::LookFrom { camera, pinned: false }));
        assert_eq!(session.project().revision(), before, "looking from a camera writes no document field");

        let view = ViewCameraState { camera: Some(camera), pinned: false, ..ViewCameraState::default() };
        let (output, _) = frame(&ctx, &mut session, &mut card, camera, screen, view, Vec::new());
        let at = role_center(&output, egui::accesskit::Role::CheckBox, Message::ViewCameraPin.text(crate::Lang::En))
            .expect("the card offers the pin");
        output.drop_without_applying_deltas();
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut request = None;
        for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)]] {
            let (output, asked) = frame(&ctx, &mut session, &mut card, camera, screen, view, events);
            if asked.view.is_some() {
                request = asked.view;
            }
            output.drop_without_applying_deltas();
        }
        assert_eq!(request, Some(ViewCameraRequest::LookFrom { camera, pinned: true }));
    }

    #[test]
    fn the_depth_of_field_preview_row_is_viewport_only_and_asks_for_view_state() {
        use egui::{Event, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};
        fn frame(
            ctx: &egui::Context,
            session: &mut Session,
            card: &mut CameraCard,
            camera: Id,
            screen: Rect,
            view: ViewCameraState,
            events: Vec<Event>,
        ) -> (egui::FullOutput, CameraCardOutcome) {
            let mut outcome = CameraCardOutcome::default();
            let output = ctx.run_ui(RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                ui.set_width(300.0);
                outcome = card.show(ui, session, camera, view);
            });
            (output, outcome)
        }
        fn label_center(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
            let update = output.platform_output.accesskit_update.as_ref()?;
            update.nodes.iter().find_map(|(_, node)| {
                if !node.label()?.contains(label) {
                    return None;
                }
                let bounds = node.bounds()?;
                Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
            })
        }
        fn texts(output: &egui::FullOutput) -> Vec<String> {
            fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
                    egui::Shape::Vec(shapes) => {
                        for shape in shapes {
                            walk(shape, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for clipped in &output.shapes {
                walk(&clipped.shape, &mut out);
            }
            out
        }
        let (mut session, camera) = camera_session();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        crate::theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(340.0, 1700.0));
        let mut card = CameraCard::default();
        let opened = crate::section::opening::card(&ctx, screen, |ui| {
            ui.set_width(300.0);
            let _ = card.show(ui, &mut session, camera, ViewCameraState::default());
        });
        opened.drop_without_applying_deltas();
        let before = session.project().revision();

        // The viewport inspector's card draws the switch and asks the shell for a view-state value.
        let view = ViewCameraState {
            camera: Some(camera),
            pinned: false,
            focus_pick: None,
            dof_preview: false,
            dof_preview_available: true,
        };
        let (output, _) = frame(&ctx, &mut session, &mut card, camera, screen, view, Vec::new());
        let at = label_center(&output, Message::DepthOfFieldPreview.text(crate::Lang::En))
            .expect("the viewport card offers Depth-of-field preview");
        output.drop_without_applying_deltas();
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut requested = None;
        for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)]] {
            let (output, asked) = frame(&ctx, &mut session, &mut card, camera, screen, view, events);
            if asked.dof_preview.is_some() {
                requested = asked.dof_preview;
            }
            output.drop_without_applying_deltas();
        }
        assert_eq!(requested, Some(true), "the checkbox asks for the preview to turn on");
        assert_eq!(session.project().revision(), before, "the preview switch writes no document");

        // Render place hosts the same card without the row (it renders the final physical lens).
        let render_view = ViewCameraState { camera: Some(camera), ..ViewCameraState::default() };
        let (output, _) = frame(&ctx, &mut session, &mut card, camera, screen, render_view, Vec::new());
        assert!(
            !texts(&output).iter().any(|text| text.contains(Message::DepthOfFieldPreview.text(crate::Lang::En))),
            "the Render place camera settings omit the viewport preview row"
        );
        output.drop_without_applying_deltas();

        // Free view / another camera disables it with the look-through sentence and ignores a press.
        let free = ViewCameraState { camera: None, dof_preview_available: true, ..ViewCameraState::default() };
        let (output, _) = frame(&ctx, &mut session, &mut card, camera, screen, free, Vec::new());
        let drawn = texts(&output);
        assert!(
            drawn.iter().any(|text| text.contains(Message::DepthOfFieldLookThrough.text(crate::Lang::En))),
            "the disabled row says to look through this camera"
        );
        let at_disabled = label_center(&output, Message::DepthOfFieldPreview.text(crate::Lang::En))
            .expect("the disabled row is still drawn");
        output.drop_without_applying_deltas();
        let press_at = |pressed| Event::PointerButton {
            pos: at_disabled,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut ignored = None;
        for events in [vec![Event::PointerMoved(at_disabled)], vec![press_at(true)], vec![press_at(false)]] {
            let (output, asked) = frame(&ctx, &mut session, &mut card, camera, screen, free, events);
            if asked.dof_preview.is_some() {
                ignored = asked.dof_preview;
            }
            output.drop_without_applying_deltas();
        }
        assert_eq!(ignored, None, "a disabled preview switch asks nothing");

        // A pinhole lens with the switch on shows the inactive hint; no blur is promised.
        let pinhole = ViewCameraState { dof_preview: true, ..view };
        let (output, _) = frame(&ctx, &mut session, &mut card, camera, screen, pinhole, Vec::new());
        assert!(
            texts(&output).iter().any(|text| text.contains(Message::DepthOfFieldPinhole.text(crate::Lang::En))),
            "a closed aperture is named when the preview is on"
        );
        output.drop_without_applying_deltas();

        // Orthographic disables it with its own sentence.
        let _ = apply_projection(
            &mut session,
            camera,
            CameraProjection::Orthographic { height: Length::from_millimetres(500).expect("height") },
            None,
        );
        let (output, _) = frame(&ctx, &mut session, &mut card, camera, screen, view, Vec::new());
        assert!(
            texts(&output).iter().any(|text| text.contains(Message::DepthOfFieldPerspective.text(crate::Lang::En))),
            "an orthographic camera names why depth of field is unavailable"
        );
        output.drop_without_applying_deltas();
    }

    #[test]
    fn the_depth_of_field_hints_explain_pinhole_and_preview_in_both_languages() {
        use egui::{Event, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};
        fn frame(
            ctx: &egui::Context,
            session: &mut Session,
            card: &mut CameraCard,
            camera: Id,
            screen: Rect,
            view: ViewCameraState,
            events: Vec<Event>,
        ) -> (egui::FullOutput, CameraCardOutcome) {
            let mut outcome = CameraCardOutcome::default();
            let output = ctx.run_ui(RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                ui.set_width(300.0);
                outcome = card.show(ui, session, camera, view);
            });
            (output, outcome)
        }
        fn label_center(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
            let update = output.platform_output.accesskit_update.as_ref()?;
            update.nodes.iter().find_map(|(_, node)| {
                if !node.label()?.contains(label) {
                    return None;
                }
                let bounds = node.bounds()?;
                Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
            })
        }
        fn texts(output: &egui::FullOutput) -> Vec<String> {
            fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
                    egui::Shape::Vec(shapes) => {
                        for shape in shapes {
                            walk(shape, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for clipped in &output.shapes {
                walk(&clipped.shape, &mut out);
            }
            out
        }
        for lang in [crate::Lang::En, crate::Lang::Ru] {
            let (mut session, camera) = camera_session();
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            ctx.all_styles_mut(|style| style.animation_time = 0.0);
            crate::theme::install(&ctx);
            crate::set_language(&ctx, lang);
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(340.0, 1900.0));
            let mut card = CameraCard::default();
            let opened = crate::section::opening::card(&ctx, screen, |ui| {
                ui.set_width(300.0);
                let _ = card.show(ui, &mut session, camera, ViewCameraState::default());
            });
            opened.drop_without_applying_deltas();
            let view = ViewCameraState {
                camera: Some(camera),
                pinned: false,
                focus_pick: None,
                dof_preview: false,
                dof_preview_available: true,
            };

            // A pinhole explains itself whether the preview switch is off or on.
            let (output, _) = frame(&ctx, &mut session, &mut card, camera, screen, view, Vec::new());
            let drawn = texts(&output);
            assert!(
                drawn.iter().any(|text| text.contains(Message::DepthOfFieldPinhole.text(lang))),
                "the pinhole hint is shown with the preview off in {lang:?}: {drawn:?}"
            );
            assert!(
                !drawn.iter().any(|text| text.contains(Message::DepthOfFieldRenderHint.text(lang))),
                "a pinhole does not show the open-aperture hint in {lang:?}"
            );
            assert!(
                !drawn.iter().any(|text| text.contains(Message::DepthOfFieldEnablePreview.text(lang))),
                "a pinhole offers no preview button in {lang:?}"
            );
            output.drop_without_applying_deltas();
            let pinhole_on = ViewCameraState { dof_preview: true, ..view };
            let (output, _) = frame(&ctx, &mut session, &mut card, camera, screen, pinhole_on, Vec::new());
            let drawn = texts(&output);
            assert!(
                drawn.iter().any(|text| text.contains(Message::DepthOfFieldPinhole.text(lang))),
                "the pinhole hint is shown with the preview on in {lang:?}: {drawn:?}"
            );
            assert!(!drawn.iter().any(|text| text.contains(Message::DepthOfFieldRenderHint.text(lang))));
            output.drop_without_applying_deltas();

            // An open aperture with the preview off explains the final render and offers one click.
            let lens = CameraLens::with_sensor_height(
                testkit::millimetres(45),
                testkit::millimetres(1_200),
                testkit::millimetres(24),
            )
            .expect("a lens");
            apply_lens(&mut session, camera, lens, None).expect("the lens is set");
            let before = session.project().revision();
            let undo_before = session.can_undo();
            let (output, _) = frame(&ctx, &mut session, &mut card, camera, screen, view, Vec::new());
            let drawn = texts(&output);
            assert!(
                drawn.iter().any(|text| text.contains(Message::DepthOfFieldRenderHint.text(lang))),
                "the open-aperture hint is shown with the preview off in {lang:?}: {drawn:?}"
            );
            assert!(!drawn.iter().any(|text| text.contains(Message::DepthOfFieldPinhole.text(lang))));
            let at = label_center(&output, Message::DepthOfFieldEnablePreview.text(lang))
                .expect("the hint offers the one-click preview button");
            output.drop_without_applying_deltas();
            let press = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            let mut requested = None;
            for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)]] {
                let (output, asked) = frame(&ctx, &mut session, &mut card, camera, screen, view, events);
                if asked.dof_preview.is_some() {
                    requested = asked.dof_preview;
                }
                output.drop_without_applying_deltas();
            }
            assert_eq!(requested, Some(true), "the one-click control asks for the preview on in {lang:?}");
            assert_eq!(session.project().revision(), before, "the hint button writes no document in {lang:?}");
            assert_eq!(session.can_undo(), undo_before, "and leaves no undo entry in {lang:?}");

            // With the preview on and an open aperture no hint or button remains.
            let open_on = ViewCameraState { dof_preview: true, ..view };
            let (output, _) = frame(&ctx, &mut session, &mut card, camera, screen, open_on, Vec::new());
            let drawn = texts(&output);
            assert!(!drawn.iter().any(|text| text.contains(Message::DepthOfFieldRenderHint.text(lang))));
            assert!(!drawn.iter().any(|text| text.contains(Message::DepthOfFieldEnablePreview.text(lang))));
            assert!(!drawn.iter().any(|text| text.contains(Message::DepthOfFieldPinhole.text(lang))));
            output.drop_without_applying_deltas();
        }
    }

    #[test]
    fn the_card_asks_for_auto_focus_and_pick_without_writing_a_lens() {
        use egui::{Event, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};
        fn frame(
            ctx: &egui::Context,
            session: &mut Session,
            card: &mut CameraCard,
            camera: Id,
            screen: Rect,
            view: ViewCameraState,
            events: Vec<Event>,
        ) -> (egui::FullOutput, CameraCardOutcome) {
            let mut outcome = CameraCardOutcome::default();
            let output = ctx.run_ui(RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                ui.set_width(300.0);
                outcome = card.show(ui, session, camera, view);
            });
            (output, outcome)
        }
        fn label_center(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
            let update = output.platform_output.accesskit_update.as_ref()?;
            update.nodes.iter().find_map(|(_, node)| {
                if node.label() != Some(label) {
                    return None;
                }
                let bounds = node.bounds()?;
                Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
            })
        }
        let (mut session, camera) = camera_session();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        crate::theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(340.0, 1600.0));
        let mut card = CameraCard::default();
        let opened = crate::section::opening::card(&ctx, screen, |ui| {
            ui.set_width(300.0);
            let _ = card.show(ui, &mut session, camera, ViewCameraState::default());
        });
        opened.drop_without_applying_deltas();
        let before = session.project().revision();

        // Auto-focus: the card asks the shell; it does not write the lens itself.
        let (output, _) = frame(&ctx, &mut session, &mut card, camera, screen, ViewCameraState::default(), Vec::new());
        let at = label_center(&output, Message::FocusAuto.text(crate::Lang::En)).expect("the card offers Auto-focus");
        output.drop_without_applying_deltas();
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut focus = None;
        for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)]] {
            let (output, asked) =
                frame(&ctx, &mut session, &mut card, camera, screen, ViewCameraState::default(), events);
            if asked.focus.is_some() {
                focus = asked.focus;
            }
            output.drop_without_applying_deltas();
        }
        assert_eq!(focus, Some(CameraFocusRequest::Auto { camera }));
        assert_eq!(session.project().revision(), before, "the card asks the shell and writes nothing itself");

        // Pick focus: the same request, and the armed view shows the hint.
        let (output, _) = frame(&ctx, &mut session, &mut card, camera, screen, ViewCameraState::default(), Vec::new());
        let at = label_center(&output, Message::FocusPick.text(crate::Lang::En)).expect("the card offers Pick focus");
        output.drop_without_applying_deltas();
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut focus = None;
        for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)]] {
            let (output, asked) =
                frame(&ctx, &mut session, &mut card, camera, screen, ViewCameraState::default(), events);
            if asked.focus.is_some() {
                focus = asked.focus;
            }
            output.drop_without_applying_deltas();
        }
        assert_eq!(focus, Some(CameraFocusRequest::Pick { camera }));

        // Focus under cursor: the card asks the shell and shows its hint (U238).
        let (output, _) = frame(&ctx, &mut session, &mut card, camera, screen, ViewCameraState::default(), Vec::new());
        let at = label_center(&output, Message::FocusCursor.text(crate::Lang::En))
            .expect("the card offers Focus under cursor");
        output.drop_without_applying_deltas();
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut cursor_focus = None;
        for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)]] {
            let (output, asked) =
                frame(&ctx, &mut session, &mut card, camera, screen, ViewCameraState::default(), events);
            if asked.focus.is_some() {
                cursor_focus = asked.focus;
            }
            output.drop_without_applying_deltas();
        }
        assert_eq!(cursor_focus, Some(CameraFocusRequest::Cursor { camera }));
        let (output, _) = frame(&ctx, &mut session, &mut card, camera, screen, ViewCameraState::default(), Vec::new());
        let mut hint_words = Vec::new();
        fn walk_hint(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk_hint(shape, out);
                    }
                }
                _ => {}
            }
        }
        for clipped in &output.shapes {
            walk_hint(&clipped.shape, &mut hint_words);
        }
        output.drop_without_applying_deltas();
        assert!(
            hint_words.iter().any(|text| text == Message::FocusCursorHint.text(crate::Lang::En)),
            "the focus-under-cursor hint is visible: {hint_words:?}"
        );

        let armed = ViewCameraState { focus_pick: Some(camera), ..ViewCameraState::default() };
        let (output, _) = frame(&ctx, &mut session, &mut card, camera, screen, armed, Vec::new());
        let mut texts = Vec::new();
        fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, out);
                    }
                }
                _ => {}
            }
        }
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut texts);
        }
        assert!(
            texts.iter().any(|text| text == Message::FocusPickHint.text(crate::Lang::En)),
            "the armed pick shows its hint: {texts:?}"
        );
        output.drop_without_applying_deltas();
        assert_eq!(session.project().revision(), before, "arming a pick writes no document field");
    }

    #[test]
    fn a_look_profile_applies_and_clears_in_one_undo_entry_and_reads_current() {
        let (mut session, camera) = camera_session();
        let preset = LOOK_PRESETS.first().expect("the generic look table is not empty");
        let look = preset.look().expect("a valid look");
        let revision = session.project().revision();
        apply_look(&mut session, camera, look.clone()).expect("the look applies");
        assert_eq!(session.project().camera(camera).expect("camera").look(), Some(&look));
        assert_eq!(session.project().revision().get(), revision.get() + 1, "one command, one revision");
        assert!(look_matches_preset(preset, session.project().camera(camera).expect("camera").look().expect("look")));
        assert_eq!(look_profile_name(preset.id, Lang::En), preset.name);
        assert_eq!(look_profile_name("warm-print", Lang::Ru), "Тёплая печать");
        session.undo().expect("one undo clears the look");
        assert!(session.project().camera(camera).expect("camera").look().is_none());

        apply_look(&mut session, camera, look).expect("the look applies again");
        let clear_revision = session.project().revision();
        apply_look_clear(&mut session, camera).expect("clear the look");
        assert!(session.project().camera(camera).expect("camera").look().is_none());
        assert_eq!(session.project().revision().get(), clear_revision.get() + 1, "one command, one revision");
        session.undo().expect("one undo restores the look");
        assert!(session.project().camera(camera).expect("camera").look().is_some());

        // The optical geometry is never changed by a look command.
        assert_eq!(session.project().camera(camera).expect("camera").lens(), CameraLens::PINHOLE);
        assert_eq!(session.project().camera(camera).expect("camera").projection(), CameraProjection::DEFAULT);
        assert_eq!(session.project().camera(camera).expect("camera").size(), CameraSize::DEFAULT);
    }

    #[test]
    fn a_preset_applies_projection_lens_and_size_in_one_undo_entry() {
        let (mut session, camera) = camera_session();
        let before = session.project().camera(camera).expect("camera").clone();
        let revision = session.project().revision();
        let preset = CAMERA_PRESETS.first().expect("the preset table is not empty");
        apply_preset(&mut session, camera, preset, Lang::En).expect("the preset applies");
        let after = session.project().camera(camera).expect("camera").clone();
        assert_eq!(Some(after.projection()), preset.projection().ok());
        assert_eq!(Some(after.lens()), preset.lens().ok());
        assert_eq!(Some(after.size()), preset.size().ok());
        assert!(preset_matches_values(preset, after.projection(), after.lens(), after.size()));
        assert_eq!(session.project().revision().get(), revision.get() + 3, "three commands share one edit scope");
        session.undo().expect("one undo returns the whole preset");
        let restored = session.project().camera(camera).expect("camera").clone();
        assert_eq!(restored.projection(), before.projection(), "the projection is back");
        assert_eq!(restored.lens(), before.lens(), "the lens is back");
        assert_eq!(restored.size(), before.size(), "the frame is back");
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum LiveField {
        Focal,
        Fstop,
        Sensor,
        Focus,
    }

    impl LiveField {
        const ALL: [Self; 4] = [Self::Focal, Self::Fstop, Self::Sensor, Self::Focus];

        fn decimals(self) -> usize {
            match self {
                Self::Focal | Self::Sensor => 1,
                Self::Fstop => 2,
                Self::Focus => 0,
            }
        }

        fn speed(self) -> f64 {
            match self {
                Self::Focal => 1.0,
                Self::Fstop => 0.1,
                Self::Sensor => 0.5,
                Self::Focus => 20.0,
            }
        }

        fn travel(self) -> f64 {
            match self {
                Self::Focal | Self::Focus => -20.0,
                Self::Fstop => 40.0,
                Self::Sensor => 20.0,
            }
        }

        fn raw(self, draft: &Draft) -> f64 {
            match self {
                Self::Focal => draft.focal_mm,
                Self::Fstop => draft.fstop,
                Self::Sensor => draft.sensor_mm,
                Self::Focus => draft.focus_mm,
            }
        }

        fn stored(self, session: &Session, camera: Id) -> f64 {
            let camera = session.project().camera(camera).expect("the camera is in the document");
            match self {
                Self::Focal => match camera.projection() {
                    CameraProjection::Perspective { fov_y } => fov_y.degrees_f64(),
                    CameraProjection::Orthographic { .. } => panic!("a perspective camera"),
                },
                Self::Fstop => camera.lens().aperture().millimetres_f64(),
                Self::Sensor => camera.lens().sensor_height().millimetres_f64(),
                Self::Focus => camera.lens().focus().millimetres_f64(),
            }
        }
    }

    fn live_field_session() -> (Session, Id, Draft) {
        let mut project = testkit::sample_project();
        let root = project.root().id();
        let projection = CameraProjection::Perspective { fov_y: Degrees::from_millidegrees(1_000) };
        let camera = project.add_camera(root, "Camera", Placement::IDENTITY, projection).expect("a camera");
        let lens = CameraLens::with_sensor_height(
            testkit::millimetres(5),
            testkit::millimetres(2_000),
            testkit::millimetres(24),
        )
        .expect("a lens");
        project.set_camera_lens(camera, lens).expect("the lens is set");
        let session = Session::with_directory(project, testkit::sample_catalog());
        let draft = Draft::new(camera, projection, lens, CameraSize::DEFAULT, Placement::IDENTITY);
        (session, camera, draft)
    }

    fn collect_nodes(
        nodes: &mut std::collections::HashMap<egui::accesskit::NodeId, egui::accesskit::Node>,
        output: &egui::FullOutput,
    ) {
        if let Some(update) = output.platform_output.accesskit_update.as_ref() {
            for (id, node) in &update.nodes {
                nodes.insert(*id, node.clone());
            }
        }
    }

    fn spin_button(
        nodes: &std::collections::HashMap<egui::accesskit::NodeId, egui::accesskit::Node>,
        value: f64,
    ) -> (egui::accesskit::NodeId, egui::Pos2) {
        nodes
            .iter()
            .find_map(|(id, node)| {
                if node.role() != egui::accesskit::Role::SpinButton {
                    return None;
                }
                let shown = node.numeric_value()?;
                if (shown - value).abs() > 0.05 {
                    return None;
                }
                let bounds = node.bounds()?;
                Some((*id, egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32)))
            })
            .expect("the card shows the field")
    }

    fn painted_texts(output: &egui::FullOutput) -> Vec<String> {
        fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, out);
                    }
                }
                _ => {}
            }
        }
        let mut texts = Vec::new();
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut texts);
        }
        texts
    }

    fn shown_number(value: f64, decimals: usize) -> String {
        if decimals == 0 {
            return format!("{}", value.round() as i64);
        }
        let text = format!("{value:.decimals$}");
        let trimmed = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { text.as_str() };
        if trimmed == "-0" { "0".to_owned() } else { trimmed.to_owned() }
    }

    #[test]
    fn dragging_focal_fstop_sensor_or_focus_previews_live_in_one_undo_entry() {
        use egui::{Event, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};
        for field in LiveField::ALL {
            let (mut session, camera, draft) = live_field_session();
            let before = field.stored(&session, camera);
            let raw = field.raw(&draft);
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            ctx.all_styles_mut(|style| style.animation_time = 0.0);
            crate::theme::install(&ctx);
            crate::set_language(&ctx, crate::Lang::En);
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(340.0, 1800.0));
            let mut card = CameraCard::default();
            let opened = crate::section::opening::card(&ctx, screen, |ui| {
                ui.set_width(300.0);
                let _ = card.show(ui, &mut session, camera, ViewCameraState::default());
            });
            opened.drop_without_applying_deltas();
            let mut nodes = std::collections::HashMap::new();
            let frame = |session: &mut Session,
                         card: &mut CameraCard,
                         nodes: &mut std::collections::HashMap<egui::accesskit::NodeId, egui::accesskit::Node>,
                         events: Vec<Event>| {
                let output = ctx.run_ui(RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                    ui.set_width(300.0);
                    let _ = card.show(ui, session, camera, ViewCameraState::default());
                });
                collect_nodes(nodes, &output);
                let texts = painted_texts(&output);
                output.drop_without_applying_deltas();
                texts
            };
            let _ = frame(&mut session, &mut card, &mut nodes, Vec::new());
            let (node_id, at) = spin_button(&nodes, raw);
            let press = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            let _ = frame(&mut session, &mut card, &mut nodes, vec![Event::PointerMoved(at)]);
            let _ = frame(&mut session, &mut card, &mut nodes, vec![press(true)]);
            let end = pos2(at.x + field.travel() as f32, at.y);
            let _ = frame(&mut session, &mut card, &mut nodes, vec![Event::PointerMoved(end)]);
            let moved = field.stored(&session, camera);
            assert_ne!(moved, before, "{field:?}: the drag wrote the field before release");
            let expected_text = shown_number(raw + field.travel() * field.speed(), field.decimals());
            let candidate: f64 = expected_text.parse().expect("the field's rounded number");
            let expected = match field {
                LiveField::Focal => fov_from_focal(candidate, draft.sensor_mm).expect("fov"),
                LiveField::Fstop => aperture_from_fstop(candidate, draft.focal_mm),
                LiveField::Sensor | LiveField::Focus => candidate,
            };
            assert!(
                (moved - expected).abs() < 0.005,
                "{field:?}: the command followed the drag: {moved} against {expected}"
            );
            // An idle frame while the button is still held keeps the running number stable rather than
            // rebuilding it from the document's quantised value.
            let texts = frame(&mut session, &mut card, &mut nodes, Vec::new());
            assert!(
                texts.iter().any(|text| text == &expected_text),
                "{field:?}: the field keeps the running text {expected_text:?}: {texts:?}"
            );
            let shown = nodes.get(&node_id).and_then(egui::accesskit::Node::numeric_value);
            assert!(
                shown.is_some_and(|shown| (shown - candidate).abs() < 0.06),
                "{field:?}: the field value stays at the dragged number: {shown:?}"
            );
            let _ = frame(&mut session, &mut card, &mut nodes, vec![press(false)]);
            let _ = frame(&mut session, &mut card, &mut nodes, Vec::new());
            assert!(session.can_undo(), "{field:?}: the drag made one undo entry");
            session.undo().expect("one undo returns the drag");
            assert_eq!(field.stored(&session, camera), before, "{field:?}: one undo restores the value");
            assert!(!session.can_undo(), "{field:?}: the drag was exactly one undo entry");
        }
    }

    #[test]
    fn escape_during_a_live_lens_or_focal_drag_rolls_back_without_an_undo_entry() {
        use egui::{Event, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};
        for field in LiveField::ALL {
            let (mut session, camera, draft) = live_field_session();
            let before = field.stored(&session, camera);
            let raw = field.raw(&draft);
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            ctx.all_styles_mut(|style| style.animation_time = 0.0);
            crate::theme::install(&ctx);
            crate::set_language(&ctx, crate::Lang::En);
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(340.0, 1800.0));
            let mut card = CameraCard::default();
            let opened = crate::section::opening::card(&ctx, screen, |ui| {
                ui.set_width(300.0);
                let _ = card.show(ui, &mut session, camera, ViewCameraState::default());
            });
            opened.drop_without_applying_deltas();
            let mut nodes = std::collections::HashMap::new();
            let frame = |session: &mut Session,
                         card: &mut CameraCard,
                         nodes: &mut std::collections::HashMap<egui::accesskit::NodeId, egui::accesskit::Node>,
                         events: Vec<Event>| {
                let output = ctx.run_ui(RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                    ui.set_width(300.0);
                    let _ = card.show(ui, session, camera, ViewCameraState::default());
                });
                collect_nodes(nodes, &output);
                let texts = painted_texts(&output);
                output.drop_without_applying_deltas();
                texts
            };
            let _ = frame(&mut session, &mut card, &mut nodes, Vec::new());
            let (_node_id, at) = spin_button(&nodes, raw);
            let press = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            let _ = frame(&mut session, &mut card, &mut nodes, vec![Event::PointerMoved(at)]);
            let _ = frame(&mut session, &mut card, &mut nodes, vec![press(true)]);
            let end = pos2(at.x + field.travel() as f32, at.y);
            let _ = frame(&mut session, &mut card, &mut nodes, vec![Event::PointerMoved(end)]);
            assert_ne!(field.stored(&session, camera), before, "{field:?}: the live drag wrote before Escape");
            let _ = frame(
                &mut session,
                &mut card,
                &mut nodes,
                vec![Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
            );
            let _ = frame(&mut session, &mut card, &mut nodes, vec![press(false)]);
            let _ = frame(&mut session, &mut card, &mut nodes, Vec::new());
            assert_eq!(field.stored(&session, camera), before, "{field:?}: Escape restores the value");
            assert!(!session.can_undo(), "{field:?}: Escape leaves no undo entry");
        }
    }

    #[test]
    fn a_preset_table_is_searchable_and_validates_before_writing() {
        assert_eq!(
            CAMERA_PRESETS.iter().filter(|preset| preset_matches_query(preset, "")).count(),
            CAMERA_PRESETS.len()
        );
        assert!(CAMERA_PRESETS.iter().any(|preset| preset_matches_query(preset, "sony")));
        assert!(CAMERA_PRESETS.iter().any(|preset| preset_matches_query(preset, "PHONE")));
        assert!(!CAMERA_PRESETS.iter().any(|preset| preset_matches_query(preset, "no-such-lens")));
        assert_eq!(model::camera_preset("no-such-lens"), None, "an unknown slug names no preset");

        let (mut session, camera) = camera_session();
        let revision = session.project().revision();
        let malformed = CameraPreset {
            id: "broken",
            name: "Broken",
            keywords: "",
            sensor_height: Length::from_millimetres(24).expect("sensor"),
            focal_length: Length::from_millimetres(50).expect("focal"),
            fstop: 0.0,
            focus: Length::from_millimetres(1_200).expect("focus"),
            width: 1_000,
            height: 1_000,
        };
        assert!(malformed.lens().is_err(), "a zero f-stop is not a lens");
        let error = apply_preset(&mut session, camera, &malformed, Lang::En).expect_err("a broken preset is refused");
        assert!(!error.is_empty());
        assert_eq!(session.project().revision(), revision, "a refused preset writes nothing");
    }

    #[test]
    fn the_card_lists_filters_and_applies_a_preset_in_one_undo_entry() {
        use egui::{Event, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};
        fn frame(
            ctx: &egui::Context,
            session: &mut Session,
            card: &mut CameraCard,
            camera: Id,
            screen: Rect,
            events: Vec<Event>,
        ) -> egui::FullOutput {
            let mut outcome = CameraCardOutcome::default();
            let output = ctx.run_ui(RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                ui.set_width(300.0);
                outcome = card.show(ui, session, camera, ViewCameraState::default());
            });
            let _ = outcome;
            output
        }
        fn click(
            ctx: &egui::Context,
            session: &mut Session,
            card: &mut CameraCard,
            camera: Id,
            screen: Rect,
            at: egui::Pos2,
        ) {
            let press = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            let output = frame(ctx, session, card, camera, screen, Vec::new());
            output.drop_without_applying_deltas();
            for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)]] {
                let out = frame(ctx, session, card, camera, screen, events);
                out.drop_without_applying_deltas();
            }
        }
        fn label_center(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
            let update = output.platform_output.accesskit_update.as_ref()?;
            update.nodes.iter().find_map(|(_, node)| {
                if node.label() != Some(label) {
                    return None;
                }
                let bounds = node.bounds()?;
                Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
            })
        }
        fn combo_center(output: &egui::FullOutput) -> Option<egui::Pos2> {
            let update = output.platform_output.accesskit_update.as_ref()?;
            update
                .nodes
                .iter()
                .filter(|(_, node)| node.role() == egui::accesskit::Role::ComboBox)
                .filter_map(|(_, node)| {
                    let bounds = node.bounds()?;
                    Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
                })
                .min_by(|a, b| a.y.total_cmp(&b.y))
        }
        let (mut session, camera) = camera_session();
        let before = session.project().camera(camera).expect("camera").clone();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        crate::theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(360.0, 2000.0));
        let mut card = CameraCard::default();
        let opened = crate::section::opening::card(&ctx, screen, |ui| {
            ui.set_width(300.0);
            let _ = card.show(ui, &mut session, camera, ViewCameraState::default());
        });
        opened.drop_without_applying_deltas();
        let output = frame(&ctx, &mut session, &mut card, camera, screen, Vec::new());
        let combo = combo_center(&output).expect("the card draws the presets dropdown");
        output.drop_without_applying_deltas();
        click(&ctx, &mut session, &mut card, camera, screen, combo);
        let output = frame(&ctx, &mut session, &mut card, camera, screen, Vec::new());
        let first = CAMERA_PRESETS.first().expect("a preset");
        let at = label_center(&output, first.name).expect("the open dropdown lists the first preset");
        output.drop_without_applying_deltas();
        click(&ctx, &mut session, &mut card, camera, screen, at);
        let after = session.project().camera(camera).expect("camera").clone();
        assert_eq!(Some(after.lens()), first.lens().ok(), "the clicked preset applied its lens");
        assert_eq!(Some(after.projection()), first.projection().ok());
        assert_eq!(Some(after.size()), first.size().ok());
        session.undo().expect("one undo returns the preset");
        assert_eq!(session.project().camera(camera).expect("camera").lens(), before.lens());

        // Opening the dropdown and typing a query that matches nothing shows the empty sentence
        // inside the dropdown and leaves the camera untouched.
        let output = frame(&ctx, &mut session, &mut card, camera, screen, Vec::new());
        let combo = combo_center(&output).expect("the closed dropdown shows the Custom readout");
        output.drop_without_applying_deltas();
        click(&ctx, &mut session, &mut card, camera, screen, combo);
        let output = frame(&ctx, &mut session, &mut card, camera, screen, Vec::new());
        output.drop_without_applying_deltas();
        let output = frame(&ctx, &mut session, &mut card, camera, screen, vec![Event::Text("no-such-lens".to_owned())]);
        output.drop_without_applying_deltas();
        let output = frame(&ctx, &mut session, &mut card, camera, screen, Vec::new());
        let mut texts = Vec::new();
        fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, out);
                    }
                }
                _ => {}
            }
        }
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut texts);
        }
        output.drop_without_applying_deltas();
        assert!(
            texts.iter().any(|text| text == Message::PresetEmpty.text(crate::Lang::En)),
            "an unknown query shows the empty sentence inside the dropdown: {texts:?}"
        );
        assert!(
            texts.iter().any(|text| text == Message::PresetCustom.text(crate::Lang::En)),
            "the closed/opened dropdown still reads the current values: {texts:?}"
        );
    }
}
