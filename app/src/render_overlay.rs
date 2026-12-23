//! The fast render overlay over an authored camera view (Y69).
//!
//! The overlay is view state of the tab, never document data: one active overlay per tab, tied to
//! the active leaf and the authored camera it looks through. It renders the current camera frame
//! through the existing render worker and preview pipeline at a screen-sized, adaptive resolution,
//! paints the plate inside the U213 dashed passepartout and draws a compact strip of controls
//! inside the frame. A view/camera/tool/leaf action clears it and cancels its run; a document or
//! render-setting change from another surface marks the kept plate `Out of date`. Nothing here
//! writes the document, settings, undo history or the Render place's kept picture.

use eframe::egui;
use eframe::egui_wgpu;
use egui::{RichText, Ui};
use model::{CameraSize, Id};
use text::{Lang, Message};
use ui::icons;
use ui::render_page::{FrameStamp, LookCurve, PerformanceMode, Picture, RenderArea, Settings, Stage};
use ui::theme;

use crate::render_place::RenderPlace;
use crate::view_cluster::{self, NavigationMode};
use crate::view_layout::{LayoutKind, LeafId};

/// The pre-render render-place settings an overlay compares against its target (Y69).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OverlaySettingsSignature {
    width: u32,
    height: u32,
    samples: u32,
    exposure: f32,
    global_light: bool,
    studio: f32,
    denoise: bool,
    denoise_strength: f32,
    neural: bool,
    budget_seconds: u32,
    bounces: u32,
    sample_clamp: f32,
    performance: PerformanceMode,
    look_curve: LookCurve,
    temperature: f32,
    tint: f32,
    glare: f32,
    glare_threshold: f32,
    glare_radius: f32,
    contrast: f32,
    saturation: f32,
    vignette: f32,
    aberration: f32,
    light_mix: bool,
    area: RenderArea,
    crop_x: u32,
    crop_y: u32,
    crop_width: u32,
    crop_height: u32,
    region: Option<Id>,
}

impl OverlaySettingsSignature {
    /// Reads the render settings that decide whether a kept overlay picture is out of date.
    pub(crate) fn of(settings: &Settings) -> Self {
        Self {
            width: settings.width,
            height: settings.height,
            samples: settings.samples,
            exposure: settings.exposure,
            global_light: settings.global_light,
            studio: settings.studio,
            denoise: settings.denoise,
            denoise_strength: settings.denoise_strength,
            neural: settings.neural,
            budget_seconds: settings.budget_seconds,
            bounces: settings.bounces,
            sample_clamp: settings.sample_clamp,
            performance: settings.performance,
            look_curve: settings.look_curve,
            temperature: settings.temperature,
            tint: settings.tint,
            glare: settings.glare,
            glare_threshold: settings.glare_threshold,
            glare_radius: settings.glare_radius,
            contrast: settings.contrast,
            saturation: settings.saturation,
            vignette: settings.vignette,
            aberration: settings.aberration,
            light_mix: settings.light_mix,
            area: settings.area,
            crop_x: settings.crop_x,
            crop_y: settings.crop_y,
            crop_width: settings.crop_width,
            crop_height: settings.crop_height,
            region: settings.region,
        }
    }
}

/// The scene and render-settings snapshot a kept overlay compares against (Y69).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OverlaySnapshot {
    /// The Render place's render settings read-only.
    pub settings: OverlaySettingsSignature,
    /// The document environment the run traced.
    pub environment: model::Environment,
    /// The compound frame stamp (revision, visibility, product, libraries).
    pub stamp: FrameStamp,
}

impl OverlaySnapshot {
    /// Reads the current document and Render place inputs.
    pub(crate) fn of(settings: &Settings, environment: &model::Environment, stamp: FrameStamp) -> Self {
        Self { settings: OverlaySettingsSignature::of(settings), environment: environment.clone(), stamp }
    }

    /// Whether the current inputs still match this snapshot, without cloning them (Y69).
    pub(crate) fn matches(&self, settings: &Settings, environment: &model::Environment, stamp: FrameStamp) -> bool {
        self.stamp == stamp
            && self.environment == *environment
            && self.settings == OverlaySettingsSignature::of(settings)
    }
}

/// What an active overlay is attached to and what its kept result was traced from (Y69).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OverlayTarget {
    /// The layout kind when the overlay started.
    pub layout: LayoutKind,
    /// The active leaf when the overlay started.
    pub leaf: LeafId,
    /// The authored camera the view looked through.
    pub camera_id: Id,
    /// Its film frame.
    pub camera_size: CameraSize,
    /// Its effective camera at start (placement, projection, lens, focus).
    pub camera: scene::Camera,
    /// The shell transform mode at start.
    pub mode: ui::TransformMode,
    /// The armed navigation gesture at start.
    pub navigation: Option<NavigationMode>,
    /// Whether an editor tool or preview was active at start.
    pub tool_active: bool,
    /// The snapshot the run traced.
    pub snapshot: OverlaySnapshot,
    /// The chosen quality sample count the progressive preview accumulates toward.
    pub samples: u32,
    /// The largest long side in physical pixels of the on-screen frame.
    pub long_side: u32,
}

/// What the overlay strip asked the shell to do (Y69).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OverlayAction {
    /// Start a fast preview of this camera frame.
    Fast,
    /// Redraw an out-of-date or kept preview.
    Again,
    /// Cancel and drop a running preview.
    Cancel,
    /// Hide the plate and badge, keeping the result and any run.
    Hide,
    /// Show the kept plate again.
    Show,
    /// Cancel and drop the preview and its plate.
    Clear,
}

/// The outcome of drawing the overlay strip for one frame (Y69).
pub(crate) struct StripOutcome {
    /// The action a click asked for, if any.
    pub action: Option<OverlayAction>,
    /// The rectangle the strip covered, for chrome hit-testing next frame.
    pub rect: egui::Rect,
}

/// The badge painted over the plate (Y69).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlateBadge {
    /// Still a preview result (fewer samples than the chosen quality).
    Draft,
    /// The chosen sample count was reached.
    Ready,
    /// The scene or render settings changed after the run.
    Outdated,
}

/// The tab's fast render overlay state: its own preview place, target, visibility and error (Y69).
pub(crate) struct RenderOverlay {
    place: RenderPlace,
    target: Option<OverlayTarget>,
    visible: bool,
    outdated: bool,
    error: Option<String>,
}

impl Default for RenderOverlay {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOverlay {
    /// A tab with no overlay yet.
    pub(crate) fn new() -> Self {
        Self { place: RenderPlace::overlay(), target: None, visible: true, outdated: false, error: None }
    }

    /// Warms the overlay's tracer in the background once the window has a device (Y69).
    pub(crate) fn warm(&mut self, state: Option<&egui_wgpu::RenderState>) {
        self.place.warm(state);
    }

    /// The overlay's own preview place.
    pub(crate) fn place(&self) -> &RenderPlace {
        &self.place
    }

    /// The overlay's own preview place mutably.
    pub(crate) fn place_mut(&mut self) -> &mut RenderPlace {
        &mut self.place
    }

    /// The target the overlay currently describes, if any.
    pub(crate) fn target(&self) -> Option<&OverlayTarget> {
        self.target.as_ref()
    }

    /// Whether an overlay is active.
    pub(crate) fn is_active(&self) -> bool {
        self.target.is_some()
    }

    /// Whether the plate and badge are shown (Hide/Show).
    pub(crate) fn is_visible(&self) -> bool {
        self.visible
    }

    /// Hides or shows the plate and badge.
    pub(crate) fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// Whether the kept overlay is out of date.
    pub(crate) fn is_outdated(&self) -> bool {
        self.outdated
    }

    /// Records the out-of-date state computed by the shell.
    pub(crate) fn set_outdated(&mut self, outdated: bool) {
        self.outdated = outdated;
    }

    /// The last refusal or failure sentence, if any.
    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Installs a new active overlay target.
    pub(crate) fn begin(&mut self, target: OverlayTarget) {
        self.target = Some(target);
        self.visible = true;
        self.outdated = false;
        self.error = None;
    }

    /// Records a refusal or failed run and drops any stale plate/run.
    pub(crate) fn fail(&mut self, state: Option<&egui_wgpu::RenderState>, reason: impl Into<String>) {
        self.place.clear_overlay(state);
        self.target = None;
        self.visible = true;
        self.outdated = false;
        self.error = Some(reason.into());
    }

    /// Clears the overlay, cancelling and dropping its run and picture, and its error (Y69).
    pub(crate) fn clear(&mut self, state: Option<&egui_wgpu::RenderState>) {
        self.place.clear_overlay(state);
        self.target = None;
        self.visible = true;
        self.outdated = false;
        self.error = None;
    }

    /// Drops only the text error, for a fresh retry.
    pub(crate) fn clear_error(&mut self) {
        self.error = None;
    }

    /// Polls the overlay worker and lifts a failed run into the overlay's error state.
    pub(crate) fn poll(&mut self, ctx: &egui::Context, render_state: Option<&egui_wgpu::RenderState>) -> bool {
        let changed = self.place.poll(ctx, render_state);
        let failed = match self.place.stage() {
            Stage::Failed(reason) => Some(reason),
            _ => None,
        };
        if let Some(reason) = failed {
            self.fail(render_state, reason);
            return true;
        }
        changed
    }

    /// Frees the overlay's textures when the document target is released.
    pub(crate) fn release(&mut self, state: &egui_wgpu::RenderState) {
        self.clear(Some(state));
    }

    /// The badge the plate currently wears (Y69).
    pub(crate) fn plate_badge(&self) -> Option<PlateBadge> {
        let target = self.target.as_ref()?;
        if self.outdated {
            return Some(PlateBadge::Outdated);
        }
        let done = self.place.overlay_run().map_or(0, |run| run.done);
        Some(if done >= target.samples { PlateBadge::Ready } else { PlateBadge::Draft })
    }
}

/// Fits a picture of `width × height` inside `room`, centred and never stretched (Y69).
fn fit_rect(room: egui::Rect, width: u32, height: u32) -> egui::Rect {
    let width = width.max(1) as f32;
    let height = height.max(1) as f32;
    let room_aspect = (room.width() / room.height().max(1.0)).max(f32::EPSILON);
    let aspect = width / height;
    let size = if aspect > room_aspect {
        egui::vec2(room.width(), room.width() / aspect)
    } else {
        egui::vec2(room.height() * aspect, room.height())
    };
    egui::Rect::from_center_size(room.center(), size)
}

/// Paints the overlay plate inside the U213 frame rectangle, clipped to it (Y69). The plate sits
/// under the dashed frame, gizmos, focus/aim handles and selection overlays, which are painted
/// after it by the shell.
pub(crate) fn paint_plate(
    ui: &Ui,
    frame: egui::Rect,
    view: egui::Rect,
    picture: Picture,
    badge: Option<PlateBadge>,
    lang: Lang,
) {
    if !frame.is_positive() || picture.width == 0 || picture.height == 0 {
        return;
    }
    let painter = ui.painter().with_clip_rect(frame);
    let rect = fit_rect(frame, picture.width, picture.height);
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    painter.image(picture.texture, rect, uv, theme::picture(ui));
    if let Some(badge) = badge {
        let (text, fill, ink) = match badge {
            PlateBadge::Draft => (Message::RenderDraftBadge, theme::floating(ui), theme::warn(ui)),
            PlateBadge::Ready => (Message::RenderOverlayReady, theme::accent_fill(ui), theme::accent(ui)),
            PlateBadge::Outdated => (Message::RenderOutOfDate, theme::floating(ui), theme::warn(ui)),
        };
        let text = text.text(lang).to_owned();
        let galley = painter.layout_no_wrap(text, egui::FontId::proportional(11.0), ink);
        let pad = egui::vec2(theme::STEP * 2.0, theme::STEP);
        let badge_size = galley.size() + pad * 2.0;
        // Centred below the strip at the top of the frame: the top-left/top-right corners are where
        // the floating side panels and the orientation widget/camera picker live (Y69).
        let strip_y = (frame.top() + theme::STEP * 2.0).max(view.top() + 44.0);
        let wanted_y = strip_y + 72.0;
        let y = wanted_y.min(frame.bottom() - badge_size.y - theme::STEP * 2.0).max(frame.top() + theme::STEP * 2.0);
        let at = egui::pos2(frame.center().x - badge_size.x * 0.5, y);
        let badge_rect = egui::Rect::from_min_size(at, badge_size);
        painter.rect_filled(badge_rect, egui::CornerRadius::same(theme::RADIUS), fill);
        painter.rect_stroke(
            badge_rect,
            egui::CornerRadius::same(theme::RADIUS),
            egui::Stroke::new(1.0, theme::line(ui)),
            egui::StrokeKind::Inside,
        );
        painter.galley(badge_rect.min + pad, galley, ink);
    }
}

/// Where the quick-render camera badge is drawn for one authored camera view (Y73).
#[derive(Clone, Copy, Debug)]
pub(crate) struct BadgeArea {
    /// The leaf viewport rectangle.
    pub view: egui::Rect,
    /// The leaf being painted.
    pub leaf: LeafId,
    /// The authored camera this leaf looks through.
    pub camera_id: Id,
    /// The 28 pt badge cell (wider when the pinned lock rides beside the camera glyph).
    pub rect: egui::Rect,
    /// Whether the view is pinned to that camera.
    pub pinned: bool,
}

/// What touching the quick-render camera badge did (Y73).
pub(crate) struct BadgeOutcome {
    /// The action a click or Enter/Space asked for, if any.
    pub action: Option<OverlayAction>,
    /// The rectangle the badge took, for chrome hit-testing next frame.
    pub rect: egui::Rect,
}

/// Draws the top-centre quick-render camera badge in an authored camera view (Y73).
///
/// The badge replaces the passive U184 camera chip: a camera whose document mode is readable at a
/// glance (photo-camera glyph, optional compact lock beside it), which also starts the Y69 fast
/// preview in one click. While a matching overlay target exists the badge is disabled with a
/// reason, because the strip below owns Cancel/Render again/Clear. It paints no document data and
/// writes nothing.
pub(crate) fn quick_render_badge(ui: &mut Ui, area: BadgeArea, overlay: &RenderOverlay, lang: Lang) -> BadgeOutcome {
    let BadgeArea { view, leaf, camera_id, rect, pinned } = area;
    if !view.is_positive() || !rect.is_positive() {
        return BadgeOutcome { action: None, rect: egui::Rect::NOTHING };
    }
    let busy = overlay.target().is_some_and(|target| target.leaf == leaf && target.camera_id == camera_id);
    let enabled = !busy;
    let label = Message::RenderOverlayQuick.text(lang);
    let detail = if busy {
        Message::RenderOverlayQuickBusyHint
    } else if pinned {
        Message::RenderOverlayQuickPinnedHint
    } else {
        Message::RenderOverlayQuickHint
    };
    let tooltip = format!("{label}\n{}", detail.text(lang));
    let id = ui.scope_id().with(("quick_render_badge", leaf));
    let response = ui
        .add_enabled_ui(enabled, |ui| {
            let response = ui.interact(rect, id, egui::Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, ui.is_enabled(), label));
            response
        })
        .inner;
    let key = ui.ctx().input(|input| input.key_pressed(egui::Key::Enter) || input.key_pressed(egui::Key::Space));
    let activated = enabled && (response.clicked() || (response.has_focus() && key));
    let response = if enabled { response.on_hover_text(&tooltip) } else { response.on_disabled_hover_text(&tooltip) };
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    let fill = if pressed {
        theme::control_active(ui)
    } else if hovered {
        theme::control_hover(ui)
    } else {
        theme::at_opacity(theme::surface(ui), 85)
    };
    let stroke = if response.has_focus() {
        egui::Stroke::new(1.0, theme::accent(ui))
    } else {
        egui::Stroke::new(1.0, theme::line(ui))
    };
    let painter = ui.painter().with_clip_rect(view);
    painter.rect_filled(rect, egui::CornerRadius::same(theme::RADIUS), fill);
    painter.rect_stroke(rect, egui::CornerRadius::same(theme::RADIUS), stroke, egui::StrokeKind::Inside);
    let ink = if enabled { theme::text(ui) } else { theme::text_dim(ui) };
    let glyph = 20.0;
    let icon_rect = if pinned {
        egui::Rect::from_center_size(egui::pos2(rect.left() + 15.0, rect.center().y), egui::Vec2::splat(glyph))
    } else {
        egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(glyph))
    };
    icons::draw_icon_state(
        ui,
        icons::actions::QUICK_RENDER,
        icon_rect,
        glyph,
        ink,
        icons::IconState { enabled, hovered, pressed },
    );
    if pinned {
        let lock_rect =
            egui::Rect::from_center_size(egui::pos2(rect.right() - 11.0, rect.center().y), egui::Vec2::splat(12.0));
        icons::draw_icon_state(
            ui,
            icons::actions::LOCK,
            lock_rect,
            12.0,
            ink,
            icons::IconState { enabled, hovered, pressed },
        );
    }
    BadgeOutcome { action: activated.then_some(OverlayAction::Fast), rect }
}

/// Where the overlay strip is drawn: the leaf view, the U213 frame inside it and the view/camera
/// identity the overlay must match (Y69).
#[derive(Clone, Copy, Debug)]
pub(crate) struct StripArea {
    /// The leaf viewport rectangle.
    pub view: egui::Rect,
    /// The U213 dashed camera frame rectangle inside the view.
    pub frame: egui::Rect,
    /// The leaf being painted.
    pub leaf: LeafId,
    /// The authored camera this leaf looks through.
    pub camera_id: Id,
}

/// One 28 pt icon-only strip cell with its short accessible name and longer tooltip (Y73).
fn strip_button(ui: &mut Ui, icon: icons::Icon, label: Message, hint: Message, lang: Lang) -> bool {
    let name = label.text(lang);
    let tooltip = format!("{name}\n{}", hint.text(lang));
    let response =
        icons::icon_button_sized_named(ui, icon, 28.0, 16.0, icons::IconLabels { name, hint: &tooltip }, true, false);
    let key = ui.ctx().input(|input| input.key_pressed(egui::Key::Enter) || input.key_pressed(egui::Key::Space));
    response.clicked() || (response.has_focus() && key)
}

/// Draws the in-frame overlay strip and returns the clicked action and its rectangle (Y69, Y73).
///
/// The strip is drawn only while an overlay target exists for this leaf/camera, or while an error
/// sentence is waiting; the idle view has no strip because the top-centre camera badge starts the
/// preview. Running and kept states draw icon-only 28 pt controls (Cancel, Hide/Show, Render again,
/// Clear) with tooltips and accessible names; only progress, badge, Out of date and the error
/// sentence remain text. `area` identifies the view being painted so an overlay of another
/// leaf/camera never shows its controls here.
pub(crate) fn show_strip(
    ui: &mut Ui,
    area: StripArea,
    overlay: &RenderOverlay,
    lang: Lang,
    opacity: u32,
) -> StripOutcome {
    let StripArea { view: view_rect, frame: frame_rect, leaf, camera_id } = area;
    if !view_rect.is_positive() || !frame_rect.is_positive() {
        return StripOutcome { action: None, rect: egui::Rect::NOTHING };
    }
    let matching = overlay.target().filter(|target| target.leaf == leaf && target.camera_id == camera_id);
    if matching.is_none() && overlay.error().is_none() {
        return StripOutcome { action: None, rect: egui::Rect::NOTHING };
    }
    let max_width = ((view_rect.width() - theme::STEP * 4.0).min((frame_rect.width() - theme::STEP * 4.0).max(180.0)))
        .clamp(120.0, 420.0);
    // Centred at the frame's top, below the view's own 28 pt camera badge; side panels float over
    // the frame's left and right edges, so a top-left strip would hide under the scene tree.
    let y = (frame_rect.top() + theme::STEP * 2.0).max(view_rect.top() + 44.0);
    let y = y.min((frame_rect.bottom() - 8.0).max(view_rect.top() + 44.0));
    let pos = egui::pos2(frame_rect.center().x, y);
    let mut action = None;
    let drawn = egui::Area::new(egui::Id::unique("render_overlay_strip"))
        .order(egui::Order::Middle)
        .pivot(egui::Align2::CENTER_TOP)
        .fixed_pos(pos)
        .constrain_to(view_rect)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(view_cluster::cluster_fill(ui, opacity))
                .stroke(egui::Stroke::new(1.0, theme::line(ui)))
                .corner_radius(egui::CornerRadius::same(theme::RADIUS))
                .inner_margin(egui::Margin::symmetric(4, 4))
                .show(ui, |ui| {
                    ui.set_max_width(max_width);
                    ui.spacing_mut().item_spacing = egui::vec2(theme::STEP, theme::STEP);
                    ui.horizontal_wrapped(|ui| {
                        if let Some(target) = matching {
                            let running = overlay.place().overlay_is_running();
                            let picture = overlay.place().picture().is_some();
                            let outdated = overlay.is_outdated();
                            if running {
                                if let Some(run) = overlay.place().overlay_run() {
                                    let fraction = run.fraction();
                                    let percent = (fraction.clamp(0.0, 1.0) * 100.0).round() as u32;
                                    let elapsed = Message::RenderElapsed
                                        .with(lang, [format!("{:.1} s", run.elapsed.as_secs_f32())]);
                                    let detail = format!("{percent}% · {} × {} · {elapsed}", run.width, run.height);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(Message::RenderOverlayProgress.with(lang, [detail]))
                                                .color(theme::text_dim(ui)),
                                        )
                                        .truncate(),
                                    );
                                    ui.add(
                                        egui::ProgressBar::new(fraction)
                                            .desired_width(64.0)
                                            .corner_radius(theme::RADIUS),
                                    );
                                }
                                if strip_button(
                                    ui,
                                    icons::actions::CANCEL_RENDER,
                                    Message::RenderCancel,
                                    Message::RenderOverlayCancelHint,
                                    lang,
                                ) {
                                    action = Some(OverlayAction::Cancel);
                                }
                                let (label, hint, icon) = if overlay.is_visible() {
                                    (Message::RenderOverlayHide, Message::RenderOverlayHideHint, icons::actions::HIDDEN)
                                } else {
                                    (
                                        Message::RenderOverlayShow,
                                        Message::RenderOverlayShowHint,
                                        icons::actions::VISIBLE,
                                    )
                                };
                                if strip_button(ui, icon, label, hint, lang) {
                                    action = Some(if overlay.is_visible() {
                                        OverlayAction::Hide
                                    } else {
                                        OverlayAction::Show
                                    });
                                }
                            } else if picture {
                                if strip_button(
                                    ui,
                                    icons::actions::RENDER_AGAIN,
                                    Message::RenderOverlayAgain,
                                    Message::RenderOverlayAgainHint,
                                    lang,
                                ) {
                                    action = Some(OverlayAction::Again);
                                }
                                let (label, hint, icon) = if overlay.is_visible() {
                                    (Message::RenderOverlayHide, Message::RenderOverlayHideHint, icons::actions::HIDDEN)
                                } else {
                                    (
                                        Message::RenderOverlayShow,
                                        Message::RenderOverlayShowHint,
                                        icons::actions::VISIBLE,
                                    )
                                };
                                if strip_button(ui, icon, label, hint, lang) {
                                    action = Some(if overlay.is_visible() {
                                        OverlayAction::Hide
                                    } else {
                                        OverlayAction::Show
                                    });
                                }
                                if strip_button(
                                    ui,
                                    icons::actions::DELETE,
                                    Message::RenderOverlayClear,
                                    Message::RenderOverlayClearHint,
                                    lang,
                                ) {
                                    action = Some(OverlayAction::Clear);
                                }
                                if outdated {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(Message::RenderOutOfDate.text(lang)).color(theme::warn(ui)),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(Message::RenderOverlayOutOfDate.text(lang));
                                }
                            } else {
                                // A target with no picture yet (out of date after cancellation or a
                                // progressive budget before the first snapshot).
                                if outdated {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(Message::RenderOutOfDate.text(lang)).color(theme::warn(ui)),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(Message::RenderOverlayOutOfDate.text(lang));
                                } else {
                                    let _ = target;
                                }
                                if strip_button(
                                    ui,
                                    icons::actions::RENDER_AGAIN,
                                    Message::RenderOverlayAgain,
                                    Message::RenderOverlayAgainHint,
                                    lang,
                                ) {
                                    action = Some(OverlayAction::Again);
                                }
                                if strip_button(
                                    ui,
                                    icons::actions::DELETE,
                                    Message::RenderOverlayClear,
                                    Message::RenderOverlayClearHint,
                                    lang,
                                ) {
                                    action = Some(OverlayAction::Clear);
                                }
                            }
                        } else if let Some(error) = overlay.error() {
                            let sentence = Message::RenderOverlayFailed.with(lang, [error.to_owned()]);
                            ui.add(
                                egui::Label::new(RichText::new(sentence.clone()).color(theme::danger(ui))).truncate(),
                            )
                            .on_hover_text(sentence);
                        }
                    });
                });
        });
    StripOutcome { action, rect: drawn.response.rect }
}
