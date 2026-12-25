//! The floating viewport cluster: the transform modes, the axes they follow, navigation, framing,
//! display style, layout and display settings.
//!
//! The cluster floats over the scene instead of living in a bar, so the viewport starts at the model
//! and not at a wall of labels (U40). It is anchored to the bottom centre of the viewport it belongs
//! to and follows that view when a side panel folds or the workspace splits; nothing here is
//! document data. The shell owns the cameras, the gizmos and the drawing tools, so the cluster only
//! reports the actions it cannot perform itself — the window's transform mode, framing, the
//! projection toggle, the layout choice, the display style, which belongs to the active leaf, and
//! the axes the free handles follow (U152, U153). The style is one cell that names the value it holds
//! and opens the list of the others, because a fill is one setting and not five tools standing side
//! by side (U155, ADR 0282). Its own settings, its open lists and the armed navigation mode are view
//! state on [`ViewCluster`].

use eframe::egui;
use egui::{Popup, PopupCloseBehavior, RectAlign};
use scene::Projection;
use ui::display::{OpeningView, ShadingStyle, shading_caption, shading_icon, shading_label, shading_message};
use ui::menu::{self, Mark};
use ui::settings::SnapSettings;
use ui::{Orientation, TransformMode, icons, theme};

use crate::view_layout::CameraMode;

use crate::view_layout::{LayoutKind, MAX_LEAVES};

/// The navigation gesture a primary-button drag performs while it is armed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NavigationMode {
    /// Turn the camera about its target.
    Orbit,
    /// Move the camera across the view plane.
    Pan,
    /// Move the camera along its forward axis.
    Zoom,
}

impl NavigationMode {
    /// Every mode in the order the cluster draws them.
    pub(crate) const ALL: [Self; 3] = [Self::Orbit, Self::Pan, Self::Zoom];

    /// The short name the status bar shows.
    pub(crate) const fn name(self) -> text::Message {
        match self {
            Self::Orbit => text::Message::ShortcutOrbit,
            Self::Pan => text::Message::ShortcutPan,
            Self::Zoom => text::Message::ShortcutZoom,
        }
    }

    /// The gesture the status bar asks for once the mode is armed.
    pub(crate) const fn gesture(self) -> text::Message {
        match self {
            Self::Orbit => text::Message::GestureOrbit,
            Self::Pan => text::Message::GesturePan,
            Self::Zoom => text::Message::GestureZoom,
        }
    }

    /// The tooltip and the accessible name.
    pub(crate) const fn label(self) -> text::Message {
        match self {
            Self::Orbit => text::Message::NavOrbitLabel,
            Self::Pan => text::Message::NavPanLabel,
            Self::Zoom => text::Message::NavZoomLabel,
        }
    }

    /// The icon asset that names the gesture once it is drawn.
    ///
    /// The pan wears the hand and the orbit the sphere, because a crosshair means *move* in every
    /// editor and the move tool now wears it (U154).
    pub(crate) const fn icon(self) -> icons::Icon {
        match self {
            Self::Orbit => icons::view::ORBIT,
            Self::Pan => icons::view::HAND,
            Self::Zoom => icons::view::ZOOM,
        }
    }
}

/// The cluster's view state.
///
/// The cluster keeps the switches that change what the view draws from one frame to the next; the
/// strengths of the floor grid, the outlines and the ground shadow are workspace defaults and live
/// in `ui::settings::ViewportSettings`, which the cluster links to instead of drawing
/// three sliders over the scene (U64). The display style and the ground-shadow switch are not here
/// either: both belong to the active leaf, so two views can differ (U63, U107).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ViewCluster {
    /// The navigation gesture armed for the next primary-button drag, or `None`.
    pub(crate) navigation: Option<NavigationMode>,
    /// Whether the display-settings popover is open.
    pub(crate) settings_open: bool,
    /// Whether the split-view choices are open.
    pub(crate) layout_open: bool,
    /// Whether the list of display styles is open (U155).
    pub(crate) style_open: bool,
    /// Whether the corner draws the on-screen display: the angles, the projection, the frame rate
    /// and the scene's cost (U42, U106).
    pub(crate) show_osd: bool,
    /// Whether the corner orientation widget draws at all (U73).
    pub(crate) show_widget: bool,
    /// Whether the compact view/camera picker list is open (U188).
    pub(crate) camera_open: bool,
    /// The rectangle the picker button and its open list cover this frame (U188).
    camera_rect: egui::Rect,
    /// The rectangle the open popover covered on the frame it last drew, or an empty rect.
    ///
    /// The shell dismisses a popover a press lands outside of, and keeps that press from picking, so
    /// a person who clicks away from the display styles does not also select the cabinet behind them
    /// (U155). A frame that draws no popover leaves an empty rect, so a stale one is never trusted:
    /// an empty rectangle contains no point.
    popup_rect: egui::Rect,
    /// The rectangle the cluster's own frame covered on the frame it last drew.
    ///
    /// A press on the cluster is the cluster's own cell and not the dismissal the shell reads from
    /// [`Self::popup_rect`]: pressing the style's cell closes its list, and the release that follows
    /// must not open it again.
    pub(crate) rect: egui::Rect,
}

impl Default for ViewCluster {
    fn default() -> Self {
        Self {
            navigation: None,
            settings_open: false,
            layout_open: false,
            style_open: false,
            show_osd: false,
            show_widget: true,
            camera_open: false,
            camera_rect: egui::Rect::NOTHING,
            popup_rect: egui::Rect::NOTHING,
            rect: egui::Rect::NOTHING,
        }
    }
}

impl ViewCluster {
    /// Whether the corner draws its on-screen display.
    pub(crate) fn osd_visible(&self) -> bool {
        self.show_osd
    }

    /// Whether the corner orientation widget draws at all.
    pub(crate) fn widget_visible(&self) -> bool {
        self.show_widget
    }

    /// The rectangle of the open popover, when one is drawn; `None` while the cluster draws none.
    pub(crate) fn popup_rect(&self) -> Option<egui::Rect> {
        let rect = match (self.popup_rect != egui::Rect::NOTHING, self.camera_rect != egui::Rect::NOTHING) {
            (true, true) => self.popup_rect.union(self.camera_rect),
            (true, false) => self.popup_rect,
            (false, true) => self.camera_rect,
            (false, false) => egui::Rect::NOTHING,
        };
        (rect != egui::Rect::NOTHING).then_some(rect)
    }

    /// Closes whichever popover the cluster has open; a press outside it is what calls this.
    pub(crate) fn close_popup(&mut self) {
        self.style_open = false;
        self.layout_open = false;
        self.settings_open = false;
        self.camera_open = false;
        self.camera_rect = egui::Rect::NOTHING;
    }
}

/// What the cluster reads from the shell for one frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ClusterView {
    /// Whether the viewport owns its navigation and projection.
    pub(crate) owns_view: bool,
    /// The gesture the window offers, which the band in this row arms.
    pub(crate) mode: TransformMode,
    /// The projection the target view is drawing with.
    pub(crate) projection: Projection,
    /// The work plane the pointer maps onto, for the settings popover.
    pub(crate) work_plane: &'static str,
    /// The layout the workspace is in.
    pub(crate) layout: LayoutKind,
    /// Whether one view fills the whole workspace.
    pub(crate) maximized: bool,
    /// The preset the target view is in, if it has not been orbited since.
    pub(crate) preset: Option<OpeningView>,
    /// The display style of the target view; the cell shows it and its list ticks it.
    pub(crate) style: ShadingStyle,
    /// The axes the free handles follow, when the picker reaches the armed gesture (U152).
    ///
    /// `None` for `Select` and for the two object tools, whose axes are the document's rule: a
    /// picker that changed nothing would be a switch that lies.
    pub(crate) orientation: Option<Orientation>,
    /// Whether the armed move or rotate tool considers contact planes, when it is one of them (U217).
    pub(crate) contact_planes: Option<bool>,
    /// What the active leaf shows: the scene or a live render pane (U219).
    pub(crate) content: crate::view_layout::LeafContent,
}

/// What the cluster asks the shell to do; everything else it changes on its own state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClusterAction {
    /// Arm this transform gesture for the window: view state, no undo entry, no revision (ADR 0113).
    SetMode(TransformMode),
    /// Frame the whole scene in the target view.
    FrameAll,
    /// Return the target view to the axonometric home view.
    Home,
    /// Switch the target view between perspective and orthographic.
    ToggleProjection,
    /// Divide the workspace into this layout.
    SetLayout(LayoutKind),
    /// Expand the active view over the whole workspace, or return the tree.
    ToggleMaximize,
    /// Point the target view along a standard preset.
    SetPreset(OpeningView),
    /// Draw the target view with this display style.
    SetStyle(ShadingStyle),
    /// Lean the free handles along this frame's axes.
    SetOrientation(Orientation),
    /// Turn whether the armed Move or Rotate tool considers contact planes (U217).
    SetContactPlanes(bool),
    /// Open Settings on the *View* page, where the display strengths live.
    OpenSettings,
    /// Switch what the active leaf shows: the scene or a live render pane (U219).
    SetContent(crate::view_layout::LeafContent),
}

/// The active view's camera choices the corner picker lists (U188).
pub(crate) struct CameraPickerView<'a> {
    /// The authored scene cameras, by id and name, in tree order.
    pub(crate) cameras: &'a [(model::Id, String)],
    /// The active leaf's camera mode.
    pub(crate) mode: CameraMode,
    /// The active leaf's preset, when it is in one.
    pub(crate) preset: Option<OpeningView>,
}

/// What the corner picker asks the active leaf to do (U188).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CameraPick {
    /// Return the leaf to its own navigable camera.
    Free,
    /// Look through this authored camera (unpinned).
    Authored(model::Id),
    /// Snap the leaf to a standard orthographic view.
    Preset(OpeningView),
}

/// Draws the compact view and camera picker beside the orientation widget and returns a pick.
///
/// The button is a camera icon with an accessible name, focusable and toggled by Enter or Space too;
/// the list marks the active leaf's current camera or standard view and closes on Escape or a press
/// outside it through [`ViewCluster::close_popup`]. The button and list rectangles join the cluster's
/// popup rectangle, so pressing a row is chrome and never picks the scene underneath (ADR 0080).
pub(crate) fn camera_picker(
    ui: &mut egui::Ui,
    viewport: egui::Rect,
    rect: egui::Rect,
    state: &mut ViewCluster,
    view: CameraPickerView<'_>,
    opacity: u32,
) -> Option<CameraPick> {
    let lang = ui::language(ui.ctx());
    let label = text::Message::ViewCameraPicker.text(lang);
    let response = egui::Area::new(egui::Id::unique("view_camera_picker"))
        .order(egui::Order::Middle)
        .fixed_pos(rect.min)
        .constrain_to(viewport)
        .show(ui.ctx(), |ui| {
            icons::icon_button_sized(ui, icons::scene::CAMERA, 26.0, 16.0, label, true, state.camera_open)
        })
        .inner;
    let key = ui.ctx().input(|input| input.key_pressed(egui::Key::Enter) || input.key_pressed(egui::Key::Space));
    if response.clicked() || (response.has_focus() && key) {
        state.camera_open = !state.camera_open;
        state.layout_open = false;
        state.style_open = false;
        state.settings_open = false;
        ui.ctx().request_repaint();
    }
    let button_rect = response.rect;
    let mut popup_rect = egui::Rect::NOTHING;
    let mut picked = None;
    if state.camera_open {
        if ui.ctx().input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            state.camera_open = false;
        } else {
            let align = if rect.center().x > viewport.center().x {
                egui::RectAlign::BOTTOM_END
            } else {
                egui::RectAlign::BOTTOM_START
            };
            let width = 190.0_f32.min(viewport.width() - 12.0).max(120.0);
            let display = Popup::from_response(&response)
                .id(egui::Id::unique("view_camera_picker_list"))
                .open_bool(&mut state.camera_open)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .align(align)
                .gap(theme::STEP)
                .width(width)
                .frame(popover_frame(ui, opacity))
                .show(|ui| {
                    let free = view.mode.is_free() && !view.preset.is_some_and(OpeningView::is_standard);
                    if glyph_row(ui, icons::view::ORBIT, text::Message::ViewCameraFree.text(lang), free) {
                        picked = Some(CameraPick::Free);
                    }
                    for (id, name) in view.cameras {
                        let on = view.mode.camera() == Some(*id);
                        if glyph_row(ui, icons::scene::CAMERA, name, on) {
                            picked = Some(CameraPick::Authored(*id));
                        }
                    }
                    ui.separator();
                    for preset in OpeningView::ALL.into_iter().filter(|preset| preset.is_standard()) {
                        let on = view.mode.is_free() && view.preset == Some(preset);
                        if glyph_row(ui, preset_icon(preset), preset.label(lang), on) {
                            picked = Some(CameraPick::Preset(preset));
                        }
                    }
                });
            popup_rect = display.map_or(egui::Rect::NOTHING, |drawn| drawn.response.rect);
            if picked.is_some() {
                state.camera_open = false;
            }
        }
    }
    state.camera_rect = if state.camera_open { button_rect.union(popup_rect) } else { egui::Rect::NOTHING };
    picked
}

/// The point the cluster's bottom centre is pinned to: the bottom centre of `viewport`, raised by
/// `offset`.
///
/// The anchor is derived from the viewport rect rather than from the window, so folding a side panel
/// moves the cluster with the surface it floats over instead of leaving it over the new panel.
pub(crate) fn cluster_anchor(viewport: egui::Rect, offset: f32) -> egui::Pos2 {
    egui::pos2(viewport.center().x, viewport.bottom() - offset)
}

/// The fill of the floating cluster and its popovers at the shared chrome opacity.
///
/// The cluster sits over the scene and must stay readable even when the panels are set almost
/// transparent, so its own alpha never drops below 80 %.
pub(crate) fn cluster_fill(ui: &egui::Ui, opacity: u32) -> egui::Color32 {
    theme::at_opacity(theme::floating(ui), opacity.clamp(80, 100))
}

/// Draws the cluster over `viewport` and applies its own view-state changes.
///
/// `lift` raises the cluster by that many points, so the command bar of a previewing operation can
/// take the bottom-centre slot without the two overlapping (M71). `snaps` is the workspace's
/// snapping section, which the display popover writes its two step rows into: they are settings, not
/// view state, so the shell persists them and the same rows are drawn by the Settings page (U156).
pub(crate) fn show(
    ui: &mut egui::Ui,
    viewport: egui::Rect,
    state: &mut ViewCluster,
    view: ClusterView,
    snaps: &mut SnapSettings,
    opacity: u32,
    lift: f32,
) -> Option<ClusterAction> {
    let mut action = None;
    let response = egui::Area::new(egui::Id::unique("view_cluster"))
        .order(egui::Order::Middle)
        .pivot(egui::Align2::CENTER_BOTTOM)
        .fixed_pos(cluster_anchor(viewport, theme::FLOATING_OFFSET + lift))
        .constrain_to(viewport)
        .show(ui.ctx(), |ui| {
            let frame = egui::Frame::new()
                .fill(cluster_fill(ui, opacity))
                .stroke(egui::Stroke::new(1.0, theme::line(ui)))
                .corner_radius(egui::CornerRadius::same(theme::RADIUS))
                .inner_margin(egui::Margin::symmetric(6, 4));
            frame.show(ui, |ui| {
                // The cluster floats over the viewport, so it may never grow wider than the surface
                // it covers, and the narrowest window the shell opens is 640 points wide. The
                // transform tools take a line of their own above the view's controls: measured on
                // 2026-12-12, the tools, the picker and the view together need 860 points, and the
                // row cannot fold instead — a wrapped layout wraps between widgets, and the two bands
                // in it (the modes, the display styles) are surfaces rather than widgets, so the
                // wrapped row ran 767 points wide over a 640 point window (U153).
                //
                // The tools are the upper line because the axis picker reads beside them; the view's
                // own controls keep the bottom line and their order untouched.
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        // The two decisions a hand makes while transforming stand together in one
                        // band: which frame the handles follow, and which gesture draws them (U152,
                        // U153). The picker is drawn only where it reaches — the two object tools
                        // answer in the document's world axes — so a frame without it starts the
                        // band with the modes.
                        if let Some(current) = view.orientation {
                            if let Some(asked) = orientation_picker(ui, current) {
                                action = Some(ClusterAction::SetOrientation(asked));
                            }
                            theme::divider(ui);
                        }
                        if let Some(asked) = mode_band(ui, view.mode, ui::language(ui.ctx())) {
                            action = Some(ClusterAction::SetMode(asked));
                        }
                        if let Some(current) = view.contact_planes {
                            let lang = ui::language(ui.ctx());
                            ui.add_space(theme::STEP);
                            let mut on = current;
                            let toggle = ui
                                .checkbox(&mut on, text::Message::ContactConsider.text(lang))
                                .on_hover_text(text::Message::ContactConsiderHint.text(lang));
                            if toggle.changed() {
                                action = Some(ClusterAction::SetContactPlanes(on));
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        navigation_buttons(ui, state);
                        theme::divider(ui);
                        if icons::tool_button(
                            ui,
                            icons::view::FRAME_ALL,
                            text::Message::ToolFrameAll.text(ui::language(ui.ctx())),
                            Some("F"),
                            true,
                            false,
                        )
                        .clicked()
                        {
                            action = Some(ClusterAction::FrameAll);
                        }
                        if icons::tool_button(
                            ui,
                            icons::view::HOME,
                            text::Message::HeaderHome.text(ui::language(ui.ctx())),
                            None,
                            true,
                            false,
                        )
                        .clicked()
                        {
                            action = Some(ClusterAction::Home);
                        }
                        theme::divider(ui);
                        // The style is one value, so it is one cell that says which one is in force
                        // and opens the list of the others: a press never changes the shading by
                        // accident the way a press on the neighbour of a filled cell did (U155).
                        let open = state.style_open;
                        let cell = style_cell(ui, view.style, open, ui::language(ui.ctx()));
                        if cell.clicked() {
                            state.style_open = !open;
                            state.layout_open = false;
                            state.settings_open = false;
                        }
                        theme::divider(ui);
                        let open = state.layout_open;
                        if icons::tool_button(
                            ui,
                            view.layout.icon(),
                            text::Message::Layout.text(ui::language(ui.ctx())),
                            None,
                            true,
                            open,
                        )
                        .clicked()
                        {
                            state.layout_open = !state.layout_open;
                            state.settings_open = false;
                            state.style_open = false;
                        }
                        // A single view already fills the workspace, so there is nothing to expand: the
                        // button is drawn disabled instead of entering a mode it cannot leave.
                        let (icon, label) = if view.maximized {
                            (icons::view::RESTORE, text::Message::Restore)
                        } else {
                            (icons::view::MAXIMIZE, text::Message::Expand)
                        };
                        if icons::tool_button(
                            ui,
                            icon,
                            label.text(ui::language(ui.ctx())),
                            Some("Alt+W"),
                            view.layout.leaves() > 1,
                            view.maximized,
                        )
                        .clicked()
                        {
                            action = Some(ClusterAction::ToggleMaximize);
                        }
                        let open = state.settings_open;
                        if icons::tool_button(
                            ui,
                            icons::view::SLIDERS,
                            text::Message::DisplaySettings.text(ui::language(ui.ctx())),
                            None,
                            true,
                            open,
                        )
                        .clicked()
                        {
                            state.settings_open = !state.settings_open;
                            state.layout_open = false;
                            state.style_open = false;
                        }
                    });
                });
            });
        });
    let rect = response.response.rect;
    state.rect = rect;

    state.popup_rect = egui::Rect::NOTHING;
    if state.style_open {
        if ui.ctx().input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            state.style_open = false;
        } else {
            let (asked, drawn) = style_popover(ui, &response.response, view.style, &mut state.style_open, opacity);
            state.popup_rect = drawn;
            if let Some(style) = asked {
                action = Some(ClusterAction::SetStyle(style));
            }
        }
    }
    if state.layout_open {
        if ui.ctx().input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            state.layout_open = false;
        } else {
            let menu = LayoutMenuView { layout: view.layout, preset: view.preset, content: view.content };
            let (asked, drawn) = layout_popover(ui, viewport, rect, menu, opacity);
            state.popup_rect = drawn;
            if let Some(asked) = asked {
                state.layout_open = false;
                action = Some(asked);
            }
        }
    }
    if state.settings_open {
        if ui.ctx().input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            state.settings_open = false;
        } else {
            let (asked, drawn) = settings_popover(ui, viewport, rect, state, view, snaps, opacity);
            state.popup_rect = drawn;
            action = action.or(asked);
        }
    }
    action
}

/// Whether the axes picker reaches the gesture `mode` arms.
///
/// The two free gestures follow the switch; the two the document measures keep the world's axes,
/// because `model::MoveRule` answers one distance per world axis slot (U152, ADR 0280).
pub(crate) fn picker_offered(mode: TransformMode) -> bool {
    matches!(mode, TransformMode::Move | TransformMode::Rotate)
}

/// Whether the `Consider contact planes` switch reaches `mode` (U217).
///
/// The switch reaches every transform tool that carries a piece: the two moves and the two turns.
/// `Select` has no gesture to limit, so it draws no switch.
pub(crate) fn contact_toggle_offered(mode: TransformMode) -> bool {
    matches!(mode, TransformMode::Move | TransformMode::Object | TransformMode::Rotate | TransformMode::ObjectRotate)
}

/// The axes switch: a named list of the two frames, the current one in the cell (U152).
///
/// It is a dropdown and not a two-state cell because the value has a name a maker can read —
/// «Глобальные», «Локальные» — and the list says what the alternative is before the press. The
/// current value is drawn in the cell, so the frame a drag will follow is never a question.
fn orientation_picker(ui: &mut egui::Ui, current: Orientation) -> Option<Orientation> {
    let lang = ui::language(ui.ctx());
    let mut chosen = current;
    let mut picked = None;
    ui.label(egui::RichText::new(text::Message::Axes.text(lang)).small().color(theme::text_dim(ui)))
        .on_hover_text(text::Message::AxesHint.text(lang));
    egui::ComboBox::from_id_salt("view_cluster_axes").selected_text(current.label(lang)).show_ui(ui, |ui| {
        for value in Orientation::ALL {
            let row = ui.selectable_value(&mut chosen, value, value.label(lang));
            let row = row.on_hover_text(value.hint(lang));
            if row.clicked() && value != current {
                picked = Some(value);
            }
        }
    });
    picked
}

/// The five transform gestures as one band: the window's mode, the armed cell filled.
///
/// States of one value are one control, not five switches, so the cells touch inside one tinted frame
/// and the cell in force draws pressed — the same grammar as the display styles' band beside it
/// (ADR 0113). The band is here rather than in the header because the hand that transforms is at the
/// model, and because five mode cells left the header's right cluster with no room for the tab row
/// on the narrowest window (U115, U153).
///
/// A press asks the shell for that mode and changes nothing here: the mode is the window's view state,
/// so it is read from [`ClusterView::mode`] again next frame (ADR 0113).
fn mode_band(ui: &mut egui::Ui, mode: TransformMode, lang: text::Lang) -> Option<TransformMode> {
    let band = egui::Frame::new()
        .fill(theme::control(ui))
        .corner_radius(egui::CornerRadius::same(theme::RADIUS))
        .inner_margin(egui::Margin::symmetric(1, 0));
    let mut asked = None;
    let response = band.show(ui, |ui| {
        // Touching cells are what makes one band out of five states; the row's own gap stays.
        ui.spacing_mut().item_spacing.x = 0.0;
        for entry in TransformMode::ALL {
            if entry.cell(ui, entry == mode, lang).clicked() {
                asked = Some(entry);
            }
        }
    });
    let name = text::Message::Gizmo.text(lang);
    response.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, ui.is_enabled(), name));
    response.response.on_hover_text(name);
    asked
}

/// The orbit, pan and zoom buttons; the armed one draws pressed and a second click disarms it.
fn navigation_buttons(ui: &mut egui::Ui, state: &mut ViewCluster) {
    for mode in NavigationMode::ALL {
        let on = state.navigation == Some(mode);
        if icons::tool_button_labelled(
            ui,
            mode.icon(),
            navigation_caption(mode).text(ui::language(ui.ctx())),
            mode.label().text(ui::language(ui.ctx())),
            true,
            on,
        )
        .clicked()
        {
            state.navigation = (!on).then_some(mode);
        }
    }
}

/// The short placeholder face of one navigation mode.
const fn navigation_caption(mode: NavigationMode) -> text::Message {
    match mode {
        NavigationMode::Orbit => text::Message::ShortcutOrbit,
        NavigationMode::Pan => text::Message::ShortcutPan,
        NavigationMode::Zoom => text::Message::ShortcutZoom,
    }
}

/// The view's display style as one cell: the style in force, its glyph, its short word and a caret.
///
/// A fill is one setting with a chosen value, not five tools standing beside each other, so the cell
/// says which one is in force and a press opens the list rather than changing the shading the way the
/// neighbour of a filled cell did (U155, ADR 0282). The tooltip and the accessible name are the
/// style's full name, so a screen reader reads the value and not a glyph.
fn style_cell(ui: &mut egui::Ui, current: ShadingStyle, open: bool, lang: text::Lang) -> egui::Response {
    icons::menu_cell(
        ui,
        shading_icon(current),
        shading_caption(current, lang),
        shading_label(current, lang),
        true,
        open,
    )
}

/// The display styles in a list above the cluster, the one in force ticked.
///
/// The list is drawn by [`menu::show`], the same rows the node menus use, so a tick in the margin and
/// the row's whole width as the press target read the same here as everywhere else; each row pairs
/// the style's own glyph with its full name, because the cell's face is the short one and the glyph is
/// how a maker learns what each style looks like. The popup owns Escape and the press outside it, and
/// `open` is written back so the cluster never claims a list it is not drawing.
fn style_popover(
    ui: &mut egui::Ui,
    anchor: &egui::Response,
    current: ShadingStyle,
    open: &mut bool,
    opacity: u32,
) -> (Option<ShadingStyle>, egui::Rect) {
    let rows: Vec<menu::Row> = ShadingStyle::ALL
        .iter()
        .map(|style| {
            menu::Row::new(shading_message(*style))
                .with_icon(shading_icon(*style))
                .marked(Mark::Chosen(*style == current))
        })
        .collect();
    let width = menu::natural_width(ui, &rows);
    let mut chosen = None;
    let display = Popup::from_response(anchor)
        .id(egui::Id::unique("view_cluster_style"))
        .open_bool(open)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .align(RectAlign::TOP)
        .gap(theme::STEP)
        .width(width)
        .frame(popover_frame(ui, opacity))
        .show(|ui| {
            chosen = menu::show(ui, width, &rows).and_then(|index| ShadingStyle::ALL.get(index).copied());
        });
    if chosen.is_some() {
        *open = false;
    }
    let drawn = display.map_or(egui::Rect::NOTHING, |drawn| drawn.response.rect);
    (chosen, drawn)
}

/// The frame every popover of the cluster draws: the cluster's own fill, a hairline and its corner.
fn popover_frame(ui: &egui::Ui, opacity: u32) -> egui::Frame {
    egui::Frame::new()
        .fill(cluster_fill(ui, opacity))
        .stroke(egui::Stroke::new(1.0, theme::line(ui)))
        .corner_radius(egui::CornerRadius::same(theme::RADIUS))
        .inner_margin(egui::Margin::symmetric(6, 6))
}

/// The view/layout facts the layout menu edits; one shape for the scene cluster and a render pane.
#[derive(Clone, Copy, Debug)]
struct LayoutMenuView {
    layout: LayoutKind,
    preset: Option<OpeningView>,
    content: crate::view_layout::LeafContent,
}

/// The view facts a live render pane's compact switcher shows (U233).
#[derive(Clone, Copy, Debug)]
pub(crate) struct RenderSwitcherView {
    /// The layout the workspace is in.
    pub(crate) layout: LayoutKind,
    /// The preset the pane's leaf is in, if any.
    pub(crate) preset: Option<OpeningView>,
    /// What the pane shows: the scene or a live render.
    pub(crate) content: crate::view_layout::LeafContent,
}

/// The split-view, preset and content choices: one view, two vertical, two horizontal and four.
///
/// The active layout draws pressed, so the bar and the workspace agree without a second label. A
/// choice is always present — the button that returns to one view is the same row — so a border is
/// never the only way out of a split. The body is shared by the scene cluster's popover and a live
/// render pane's compact switcher (U233).
fn layout_menu_body(ui: &mut egui::Ui, view: LayoutMenuView) -> Option<ClusterAction> {
    let mut action = None;
    let lang = ui::language(ui.ctx());
    ui.set_width(220.0);
    ui.label(egui::RichText::new(text::Message::Layout.text(lang)).strong());
    for kind in LayoutKind::ALL {
        let on = view.layout == kind;
        let label = kind.label().text(lang);
        if glyph_row(ui, kind.icon(), label, on) {
            action = Some(ClusterAction::SetLayout(kind));
        }
    }
    ui.separator();
    ui.label(egui::RichText::new(text::Message::ViewPreset.text(lang)).strong());
    for preset in OpeningView::ALL {
        if preset_row(ui, preset, view.preset == Some(preset), lang) {
            action = Some(ClusterAction::SetPreset(preset));
        }
    }
    ui.separator();
    ui.label(egui::RichText::new(text::Message::ViewContent.text(lang)).strong());
    ui.horizontal(|ui| {
        let options = [
            (crate::view_layout::LeafContent::Scene, text::Message::ViewContentScene),
            (crate::view_layout::LeafContent::Render, text::Message::ViewContentRender),
        ];
        let width = ((ui.available_width() - theme::STEP) / 2.0).max(48.0);
        for (content, label) in options {
            let on = view.content == content;
            let button = egui::Button::new(label.text(lang)).selected(on);
            let response = ui.add_sized(egui::vec2(width, 24.0), button);
            if response.clicked() {
                action = Some(ClusterAction::SetContent(content));
            }
        }
    });
    ui.separator();
    ui.label(
        egui::RichText::new(text::Message::ViewsOfMax.with(lang, [view.layout.leaves(), MAX_LEAVES]))
            .small()
            .color(theme::text_dim(ui)),
    );
    action
}

/// The layout popover above the scene cluster, drawn as a fixed area anchored to the cluster.
fn layout_popover(
    ui: &mut egui::Ui,
    viewport: egui::Rect,
    cluster: egui::Rect,
    view: LayoutMenuView,
    opacity: u32,
) -> (Option<ClusterAction>, egui::Rect) {
    let anchor = egui::pos2(cluster.center().x, cluster.top() - theme::STEP);
    let drawn = egui::Area::new(egui::Id::unique("view_cluster_layout"))
        .order(egui::Order::Middle)
        .pivot(egui::Align2::CENTER_BOTTOM)
        .fixed_pos(anchor)
        .constrain_to(viewport)
        .show(ui.ctx(), |ui| {
            popover_frame(ui, opacity)
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| layout_menu_body(ui, view))
                .inner
        });
    let action = drawn.inner;
    (action, drawn.response.rect)
}

/// Draws the compact view switcher of a live render pane: the view content pair and the layout
/// cell that opens the same layout/preset/content menu as the scene cluster (U233).
///
/// The bar fills the `rect` band reserved by `ui::render_page::pane_layout`, so it never covers the
/// picture room or the live render controls below it. `id` names the pane so two render leaves do
/// not share one popup; `open` is the pane's menu state and is written back when it closes.
pub(crate) fn render_switcher(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    id: egui::Id,
    open: &mut bool,
    view: RenderSwitcherView,
    opacity: u32,
) -> Option<ClusterAction> {
    if !rect.is_positive() {
        *open = false;
        return None;
    }
    let lang = ui::language(ui.ctx());
    let mut action = None;
    let mut anchor = None;
    let inner_width = (rect.width() - 8.0).max(0.0);
    let inner_height = (rect.height() - 8.0).max(24.0);
    let buttons_width = ((inner_width - 24.0 - theme::STEP * 2.0) / 2.0).max(0.0);
    egui::Area::new(id.with("bar")).order(egui::Order::Middle).fixed_pos(rect.min).show(ui.ctx(), |ui| {
        egui::Frame::new()
            .fill(cluster_fill(ui, opacity))
            .stroke(egui::Stroke::new(1.0, theme::line(ui)))
            .corner_radius(egui::CornerRadius::same(theme::RADIUS))
            .inner_margin(egui::Margin::symmetric(4, 4))
            .show(ui, |ui| {
                ui.set_width(inner_width);
                ui.set_height(inner_height);
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::STEP;
                    for (content, label) in [
                        (crate::view_layout::LeafContent::Scene, text::Message::ViewContentScene),
                        (crate::view_layout::LeafContent::Render, text::Message::ViewContentRender),
                    ] {
                        let on = view.content == content;
                        let button = egui::Button::new(egui::RichText::new(label.text(lang)).small())
                            .selected(on)
                            .min_size(egui::vec2(buttons_width, 24.0));
                        if ui.add_sized(egui::vec2(buttons_width, 24.0), button).clicked() {
                            action = Some(ClusterAction::SetContent(content));
                        }
                    }
                    let cell = icons::icon_button_sized(
                        ui,
                        view.layout.icon(),
                        24.0,
                        16.0,
                        text::Message::Layout.text(lang),
                        true,
                        *open,
                    );
                    if cell.clicked() {
                        *open = !*open;
                    }
                    anchor = Some(cell);
                });
            });
    });
    if let Some(anchor) = anchor {
        if *open {
            if ui.ctx().input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                *open = false;
            } else {
                let menu = LayoutMenuView { layout: view.layout, preset: view.preset, content: view.content };
                let mut chosen = None;
                Popup::from_response(&anchor)
                    .id(id.with("menu"))
                    .open_bool(open)
                    .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                    .align(RectAlign::TOP)
                    .gap(theme::STEP)
                    .frame(popover_frame(ui, opacity).inner_margin(egui::Margin::same(10)))
                    .show(|ui| {
                        chosen = layout_menu_body(ui, menu);
                    });
                if let Some(chosen) = chosen {
                    *open = false;
                    action = Some(chosen);
                }
            }
        }
    } else {
        *open = false;
    }
    action
}

/// The icon of a standard view: a screen plane with the direction the eye looks from.
pub(crate) fn preset_icon(view: OpeningView) -> icons::Icon {
    match view {
        OpeningView::Axonometric => icons::view::AXON,
        OpeningView::Front => icons::view::FRONT,
        OpeningView::Left => icons::view::LEFT,
        OpeningView::Top => icons::view::TOP,
        OpeningView::Right => icons::view::RIGHT,
        OpeningView::Bottom => icons::view::BOTTOM,
    }
}

/// One row of a popover list: the glyph, its name and the selected face.
///
/// A popover row is not a text button: the preset and split lists are where a named view is a glyph
/// the user learns, so the row draws the icon and keeps the name beside it as the label (U118).
fn glyph_row(ui: &mut egui::Ui, icon: icons::Icon, label: &str, on: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact_selectable(&response, on);
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect(
            rect,
            egui::CornerRadius::same(theme::RADIUS),
            visuals.weak_bg_fill,
            visuals.bg_stroke,
            egui::StrokeKind::Inside,
        );
        let glyph =
            egui::Rect::from_center_size(egui::pos2(rect.left() + 14.0, rect.center().y), egui::Vec2::splat(16.0));
        icons::draw_icon(ui, icon, glyph, 16.0, visuals.fg_stroke.color);
        painter.text(
            egui::pos2(rect.left() + 28.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(13.0),
            visuals.fg_stroke.color,
        );
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), on, label));
    }
    response.clicked()
}

/// One row of the preset list: the view's glyph, its name and the selected face.
fn preset_row(ui: &mut egui::Ui, view: OpeningView, on: bool, lang: text::Lang) -> bool {
    glyph_row(ui, preset_icon(view), view.label(lang), on)
}

/// The display-settings popover above the cluster: the two steps a drag lands on, the angle and
/// widget switches, the projection, the contact shadow and the link to the page that owns the
/// strengths.
fn settings_popover(
    ui: &mut egui::Ui,
    viewport: egui::Rect,
    cluster: egui::Rect,
    state: &mut ViewCluster,
    view: ClusterView,
    snaps: &mut SnapSettings,
    opacity: u32,
) -> (Option<ClusterAction>, egui::Rect) {
    let mut action = None;
    let anchor = egui::pos2(cluster.center().x, cluster.top() - theme::STEP);
    let drawn = egui::Area::new(egui::Id::unique("view_cluster_settings"))
        .order(egui::Order::Middle)
        .pivot(egui::Align2::CENTER_BOTTOM)
        .fixed_pos(anchor)
        .constrain_to(viewport)
        .show(ui.ctx(), |ui| {
            popover_frame(ui, opacity).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
                ui.set_width(230.0);
                // The two steps are what a hand lands on while it drags, so they stand at the top of
                // the surface a maker already opens beside the model, and they write the section of
                // the workspace file the Settings page writes rather than a copy of it (U156, U151).
                let lang = ui::language(ui.ctx());
                ui::settings::step_rows(ui, snaps, lang);
                ui.separator();
                ui.label(egui::RichText::new(text::Message::DisplayHeading.text(lang)).strong());
                let osd = ui.checkbox(&mut state.show_osd, text::Message::ShowOnScreenDisplay.text(lang));
                osd.on_hover_text(
                    if state.osd_visible() {
                        text::Message::OnScreenDisplayOn
                    } else {
                        text::Message::OnScreenDisplayOff
                    }
                    .text(lang),
                );
                // The cube itself has its own switch beside the readout: a user who wants the corner
                // free for the model keeps the readout's switch alone and turns the whole widget off (U73).
                let widget = ui.checkbox(&mut state.show_widget, text::Message::ShowOrientationWidget.text(lang));
                widget.on_hover_text(
                    if state.widget_visible() {
                        text::Message::OrientationWidgetOn
                    } else {
                        text::Message::OrientationWidgetOff
                    }
                    .text(lang),
                );
                let (icon, hint) = projection_button(view.projection);
                let toggle = icons::tool_button(ui, icon, hint.text(lang), Some("O"), view.owns_view, false);
                if toggle.on_disabled_hover_text(text::Message::AuthoredCameraOwns.text(lang)).clicked() {
                    action = Some(ClusterAction::ToggleProjection);
                }
                // The ground shadow's switch is not here: it belongs to the view, so it is drawn
                // once in the View tab's Display group, beside its intensity (U107).
                ui.separator();
                // The strengths are workspace defaults, not a scene opinion: the popover links to the
                // one page that edits them instead of drawing three sliders over the model (U64).
                if ui
                    .button(text::Message::DisplayConfigure.text(lang))
                    .on_hover_text(text::Message::DisplayConfigureHint.text(lang))
                    .clicked()
                {
                    state.settings_open = false;
                    action = Some(ClusterAction::OpenSettings);
                }
                ui.separator();
                ui.label(
                    egui::RichText::new(text::Message::WorkPlane.with(lang, [view.work_plane]))
                        .small()
                        .color(theme::text_dim(ui)),
                );
            });
        })
        .response
        .rect;
    (action, drawn)
}

/// The icon and the hint of the projection toggle.
///
/// The icon draws the mode the view is *in*, and the hint names the switch, so the control never
/// claims a state the camera has not reached.
pub(crate) fn projection_button(projection: Projection) -> (icons::Icon, text::Message) {
    match projection {
        Projection::Perspective { .. } => (icons::view::PERSPECTIVE, text::Message::PerspectiveViewHint),
        Projection::Orthographic { .. } => (icons::view::ORTHOGRAPHIC, text::Message::OrthographicViewHint),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{drawn_text, drawn_text_rects};

    /// The rectangle the cluster floats over in these tests.
    fn viewport() -> egui::Rect {
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))
    }

    /// The view a test puts in front of the cluster.
    fn cluster_view(layout: LayoutKind) -> ClusterView {
        ClusterView {
            owns_view: true,
            mode: TransformMode::Select,
            projection: Projection::Perspective { fov_y: 0.9 },
            work_plane: "XY",
            layout,
            maximized: false,
            preset: None,
            style: ShadingStyle::default(),
            // The picker is the armed gesture's, so a test that does not ask for it draws none (U152).
            orientation: None,
            // The contact toggle is the move and rotate tool's, so a test that does not ask for it draws none.
            contact_planes: None,
            content: crate::view_layout::LeafContent::Scene,
        }
    }

    /// One frame of the cluster: the action it asked for and what it drew.
    ///
    /// The two step rows are the only part of the cluster that writes a workspace setting, and a test
    /// that types into them holds its own section so the write is read back here (U156).
    fn frame(
        ctx: &egui::Context,
        state: &mut ViewCluster,
        view: ClusterView,
        events: Vec<egui::Event>,
    ) -> (Option<ClusterAction>, egui::FullOutput) {
        frame_with(ctx, state, view, &mut SnapSettings::default(), events)
    }

    /// One frame of the cluster whose step rows write `snaps`.
    fn frame_with(
        ctx: &egui::Context,
        state: &mut ViewCluster,
        view: ClusterView,
        snaps: &mut SnapSettings,
        events: Vec<egui::Event>,
    ) -> (Option<ClusterAction>, egui::FullOutput) {
        let mut action = None;
        let output = ctx.run_ui(egui::RawInput { screen_rect: Some(viewport()), events, ..Default::default() }, |ui| {
            action = show(ui, viewport(), state, view, snaps, 92, 0.0);
        });
        (action, output)
    }

    /// Draws idle frames until the floating area has laid itself out where it lands.
    fn settle(ctx: &egui::Context, state: &mut ViewCluster, view: ClusterView) {
        for _ in 0..3 {
            let (_, output) = frame(ctx, state, view, Vec::new());
            output.drop_without_applying_deltas();
        }
    }

    /// A primary-button event at `pos`.
    fn pointer(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// Every labelled button the frame reported to the accessibility stack, with its rectangle.
    ///
    /// The tree is what a screen reader sees, so it is also the honest way to read a band of glyphs
    /// without a pointer: the names and their left-to-right order are the surface's own.
    fn buttons(output: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
        let update = output.platform_output.accesskit_update.as_ref().expect("the frame reported its tree");
        update
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == egui::Role::Button)
            .filter_map(|(_, node)| {
                let bounds = node.bounds()?;
                let rect = egui::Rect::from_min_max(
                    egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                    egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
                );
                Some((node.label()?.to_owned(), rect))
            })
            .collect()
    }

    /// The rectangles a frame painted with `fill`.
    fn filled(output: &egui::FullOutput, fill: egui::Color32) -> Vec<egui::Rect> {
        fn walk(shape: &egui::Shape, fill: egui::Color32, out: &mut Vec<egui::Rect>) {
            match shape {
                egui::Shape::Rect(rect) if rect.fill == fill => out.push(rect.rect),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, fill, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for clipped in &output.shapes {
            walk(&clipped.shape, fill, &mut out);
        }
        out
    }

    /// The textures a frame stamped inside `rect`, one per painted glyph.
    fn images_in(output: &egui::FullOutput, rect: egui::Rect) -> Vec<egui::TextureId> {
        fn walk(shape: &egui::Shape, rect: egui::Rect, out: &mut Vec<egui::TextureId>) {
            match shape {
                egui::Shape::Mesh(mesh) if rect.contains(mesh.calc_bounds().center()) => {
                    out.push(mesh.texture_id);
                }
                // `egui`'s own `Image` paints a textured rectangle rather than a mesh, so a glyph a
                // widget drew through `Button::image_and_text` is found here too.
                egui::Shape::Rect(shape) if rect.contains(shape.rect.center()) => {
                    if let Some(brush) = &shape.brush {
                        out.push(brush.fill_texture_id);
                    }
                }
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, rect, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for clipped in &output.shapes {
            walk(&clipped.shape, rect, &mut out);
        }
        out
    }

    /// The rectangle the cluster's own frame filled this frame.
    ///
    /// The three popovers share the cluster's fill and hang above it, so the lowest filled surface is
    /// the cluster itself.
    fn cluster_rect(ctx: &egui::Context, output: &egui::FullOutput) -> egui::Rect {
        let fill = theme::at_opacity(ctx.global_style().visuals.faint_bg_color, 92);
        filled(output, fill)
            .into_iter()
            .max_by(|left, right| left.bottom().total_cmp(&right.bottom()))
            .expect("the cluster draws its own frame")
    }

    /// The key event a press of `key` reports.
    fn key(key: egui::Key) -> Vec<egui::Event> {
        let event = |pressed: bool| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        vec![event(true), event(false)]
    }

    #[test]
    fn the_style_is_one_cell_that_names_the_value_in_force() {
        // U155: five touching cells became one cell. The cell says which style the view draws with —
        // the same glyph, the short word and the full name a person reads in the hover — and the
        // other four styles are nowhere in the row, so the band is no longer a state band.
        let ctx = egui::Context::default();
        ui::theme::install(&ctx);
        // A test has no clock: the floating area fades in over a fraction of a second, so the fade
        // is turned off and every frame paints the cluster's own colours.
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        ctx.enable_accesskit();
        let style = ShadingStyle::Wireframe;
        let view = ClusterView { style, ..cluster_view(LayoutKind::Single) };
        let mut state = ViewCluster::default();
        settle(&ctx, &mut state, view);

        let (action, output) = frame(&ctx, &mut state, view, Vec::new());
        assert!(action.is_none(), "a frame with no pointer asks for nothing");
        let names: Vec<String> =
            ShadingStyle::ALL.iter().map(|entry| shading_label(*entry, text::Lang::En).to_owned()).collect();
        let cells: Vec<(String, egui::Rect)> =
            buttons(&output).into_iter().filter(|(label, _)| names.contains(label)).collect();
        assert_eq!(cells.len(), 1, "the row draws one style cell and not five: {cells:?}");
        assert_eq!(cells[0].0, names[ShadingStyle::ALL.iter().position(|entry| *entry == style).expect("a style")]);
        assert_eq!(images_in(&output, cells[0].1).len(), 1, "the cell wears the style's own glyph");
        let texts = drawn_text(&output.shapes);
        assert!(
            texts.iter().any(|text| text == shading_caption(style, text::Lang::En)),
            "the cell prints the style's short word: {texts:?}"
        );
        let cluster = cluster_rect(&ctx, &output);
        assert!(cluster.contains_rect(cells[0].1), "the cell stands in the cluster, not in a list: {cluster:?}");
        assert!(!state.style_open, "a frame with no pointer opens nothing");
        output.drop_without_applying_deltas();
    }

    #[test]
    fn the_style_cell_opens_the_list_and_a_row_asks_for_that_style() {
        // U155: the list is the shared one the node menus draw — one row per style, in the table's
        // order, the style in force ticked — and a press on a row is the choice.
        let ctx = egui::Context::default();
        ui::theme::install(&ctx);
        ui::set_language(&ctx, text::Lang::En);
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        ctx.enable_accesskit();
        let style = ShadingStyle::Shaded;
        let view = ClusterView { style, ..cluster_view(LayoutKind::Single) };
        let mut state = ViewCluster::default();
        settle(&ctx, &mut state, view);
        let (_, output) = frame(&ctx, &mut state, view, Vec::new());
        let cell = buttons(&output)
            .into_iter()
            .find(|(label, _)| *label == shading_label(style, text::Lang::En))
            .map(|(_, rect)| rect)
            .expect("the cluster draws the style's cell")
            .center();
        output.drop_without_applying_deltas();

        let mut asked = None;
        for events in [vec![egui::Event::PointerMoved(cell)], vec![pointer(cell, true)], vec![pointer(cell, false)]] {
            let (action, output) = frame(&ctx, &mut state, view, events);
            asked = action.or(asked);
            output.drop_without_applying_deltas();
        }
        assert!(asked.is_none(), "a press on the cell opens the list and changes no style");
        assert!(state.style_open, "the press opened the list");
        settle(&ctx, &mut state, view);

        let (_, output) = frame(&ctx, &mut state, view, Vec::new());
        let cluster = cluster_rect(&ctx, &output);
        let names: Vec<String> =
            ShadingStyle::ALL.iter().map(|entry| shading_label(*entry, text::Lang::En).to_owned()).collect();
        let mut rows: Vec<(String, egui::Rect)> = buttons(&output)
            .into_iter()
            .filter(|(label, rect)| names.contains(label) && !cluster.contains_rect(*rect))
            .collect();
        assert_eq!(rows.len(), ShadingStyle::ALL.len(), "the list draws one row per style: {rows:?}");
        rows.sort_by(|left, right| left.1.top().total_cmp(&right.1.top()));
        assert_eq!(
            rows.iter().map(|(label, _)| label.clone()).collect::<Vec<_>>(),
            names,
            "the list runs in the style table's order"
        );
        // The row's mark is a tick in the column left of its words: the style in force carries one
        // glyph beside it more than the four that are not in force.
        for (label, rect) in &rows {
            let marked = label == &names[ShadingStyle::ALL.iter().position(|entry| *entry == style).expect("a style")];
            assert_eq!(
                images_in(&output, *rect).len(),
                if marked { 2 } else { 1 },
                "`{label}` carries its own glyph and {} tick",
                if marked { "the" } else { "no" }
            );
        }
        let target = rows[ShadingStyle::ALL.len() - 1].1.center();
        output.drop_without_applying_deltas();

        let mut asked = None;
        for events in [
            vec![egui::Event::PointerMoved(target)],
            vec![pointer(target, true)],
            vec![pointer(target, false)],
            Vec::new(),
        ] {
            let (action, output) = frame(&ctx, &mut state, view, events);
            output.drop_without_applying_deltas();
            asked = action.or(asked);
            if asked.is_some() {
                break;
            }
        }
        assert_eq!(
            asked,
            Some(ClusterAction::SetStyle(ShadingStyle::Translucent)),
            "a row asks for the style it names"
        );
        assert!(!state.style_open, "and the choice closes the list");
    }

    #[test]
    fn escape_and_a_press_outside_close_the_style_list_and_ask_for_nothing() {
        // U155: pressing the cell never changes the shading by accident, so every way out of the
        // list — a choice, Escape, a press anywhere else — leaves the view drawing what it drew.
        let ctx = egui::Context::default();
        ui::theme::install(&ctx);
        ui::set_language(&ctx, text::Lang::En);
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        ctx.enable_accesskit();
        let view = ClusterView { style: ShadingStyle::Wireframe, ..cluster_view(LayoutKind::Single) };
        for (name, events) in [
            ("Escape", key(egui::Key::Escape)),
            ("a press on the scene", {
                let away = egui::pos2(24.0, 24.0);
                vec![egui::Event::PointerMoved(away), pointer(away, true), pointer(away, false)]
            }),
        ] {
            let mut state = ViewCluster { style_open: true, ..ViewCluster::default() };
            settle(&ctx, &mut state, view);
            assert!(state.style_open, "{name}: the list is up before the press");
            let mut asked = None;
            for event in events {
                let (action, output) = frame(&ctx, &mut state, view, vec![event]);
                output.drop_without_applying_deltas();
                asked = action.or(asked);
            }
            assert!(asked.is_none(), "{name} asks for no style: {asked:?}");
            assert!(!state.style_open, "{name} closes the list");
        }
    }

    #[test]
    fn the_style_cell_narrows_the_cluster_at_the_narrowest_window() {
        // U155: the five cells took 150 pt of the 485 the cluster's lower row measured, and the whole
        // cluster measured 499 pt at the narrowest window the shell opens (640 x 480) on 2026-12-12,
        // in English and in Russian (`plan/notes/U155.md`). One cell has to give that room back, or
        // U153's second line and the transform tools bought nothing.
        const BEFORE: f32 = 499.0;
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        for lang in [text::Lang::En, text::Lang::Ru] {
            let ctx = egui::Context::default();
            ui::theme::install(&ctx);
            ui::set_language(&ctx, lang);
            ctx.global_style_mut(|style| style.animation_time = 0.0);
            ctx.enable_accesskit();
            let view = ClusterView { style: ShadingStyle::ShadedWithHiddenEdges, ..cluster_view(LayoutKind::Single) };
            let mut state = ViewCluster::default();
            let mut snaps = SnapSettings::default();
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            // The floating area is drawn invisibly on its sizing pass, so the last frame is the one
            // that has its place; every frame's texture deltas are dropped, since a test has no
            // renderer to apply them.
            for _ in 0..8 {
                ctx.run_ui(input.clone(), |ui| {
                    show(ui, screen, &mut state, view, &mut snaps, 92, 0.0);
                })
                .drop_without_applying_deltas();
            }
            let output = ctx.run_ui(input.clone(), |ui| {
                show(ui, screen, &mut state, view, &mut snaps, 92, 0.0);
            });
            let cluster = cluster_rect(&ctx, &output);
            output.drop_without_applying_deltas();
            assert!(
                screen.contains_rect(cluster),
                "the cluster stays inside the narrowest window in {lang:?}: {cluster:?}"
            );
            // Measured after the change: 442.5 pt in English and 453.8 in Russian, against the 499
            // the five-cell band measured, so the cell gives back 45 to 56 pt of the 150 the band
            // took — the rest of the difference is the word the cell prints beside its glyph.
            assert!(
                cluster.width() < BEFORE - 40.0,
                "the cell gives the row back more than a pushing aside in {lang:?}: {} against {BEFORE}",
                cluster.width()
            );
        }
    }

    #[test]
    fn the_layout_popover_switches_the_active_leaf_between_scene_and_render_pane() {
        // U219: the active view's content switch sits in the layout popover, marked with the mode
        // in force, and a press asks the document to turn the active leaf into a live render pane.
        let ctx = egui::Context::default();
        ui::theme::install(&ctx);
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        ctx.enable_accesskit();
        let mut state = ViewCluster { layout_open: true, ..ViewCluster::default() };
        let view = cluster_view(LayoutKind::Single);
        settle(&ctx, &mut state, view);
        let (_, output) = frame(&ctx, &mut state, view, Vec::new());
        let rects = drawn_text_rects(&output.shapes);
        let scene = text::Message::ViewContentScene.text(text::Lang::En);
        let render = text::Message::ViewContentRender.text(text::Lang::En);
        assert!(rects.iter().any(|(_, text)| text == scene), "the popover names Scene");
        let (render_rect, _) = rects.iter().find(|(_, text)| text == render).expect("the popover names Render");
        let at = render_rect.center();
        output.drop_without_applying_deltas();
        let click = vec![pointer(at, false), pointer(at, true), pointer(at, false)];
        let (action, output) = frame(&ctx, &mut state, view, click);
        output.drop_without_applying_deltas();
        assert_eq!(action, Some(ClusterAction::SetContent(crate::view_layout::LeafContent::Render)));
    }

    #[test]
    fn every_split_choice_draws_its_glyph_in_the_popover_and_in_the_cell() {
        // U118: the four splits shared one generic `layout` frame, so neither the popover nor the
        // cluster's cell said which split was in force. Each choice owns its drawing, the popover
        // pairs it with the name, and the cell shows the layout the workspace is in.
        let ctx = egui::Context::default();
        ui::theme::install(&ctx);
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        ctx.enable_accesskit();
        let mut cell_glyphs = std::collections::HashSet::new();
        let mut state = ViewCluster::default();
        for kind in LayoutKind::ALL {
            let view = cluster_view(kind);
            settle(&ctx, &mut state, view);
            let (_, output) = frame(&ctx, &mut state, view, Vec::new());
            let cell = buttons(&output)
                .into_iter()
                .find(|(label, _)| label == text::Message::Layout.text(text::Lang::En))
                .map(|(_, rect)| rect)
                .expect("the cluster draws its layout cell");
            let glyphs = images_in(&output, cell);
            assert_eq!(glyphs.len(), 1, "{kind:?} draws one glyph in the layout cell");
            assert!(cell_glyphs.insert(glyphs[0]), "{kind:?} draws the glyph of an earlier split");
            output.drop_without_applying_deltas();
        }
        assert_eq!(cell_glyphs.len(), LayoutKind::ALL.len(), "the four splits own four glyphs");

        // The popover pairs each name with its glyph, the way the preset list does.
        let mut state = ViewCluster { layout_open: true, ..ViewCluster::default() };
        let view = cluster_view(LayoutKind::Single);
        settle(&ctx, &mut state, view);
        let (_, output) = frame(&ctx, &mut state, view, Vec::new());
        let rects = drawn_text_rects(&output.shapes);
        for kind in LayoutKind::ALL {
            let label = kind.label().text(text::Lang::En);
            let (row, _) = rects.iter().find(|(_, text)| text == label).expect("the popover names every split");
            // The row paints the glyph 14 points left of its name, centred on the row.
            let glyph =
                egui::Rect::from_center_size(egui::pos2(row.left() - 14.0, row.center().y), egui::Vec2::splat(2.0));
            assert_eq!(images_in(&output, glyph).len(), 1, "{kind:?} draws its glyph beside its name");
        }
        output.drop_without_applying_deltas();
    }

    #[test]
    fn every_view_preset_has_its_own_drawn_glyph() {
        let mut seen = std::collections::HashSet::new();
        for view in OpeningView::ALL {
            let icon = preset_icon(view);
            assert!(icon.is_drawn(), "{view:?} still draws a placeholder");
            assert!(seen.insert(icon.uri()), "{view:?} shares its glyph with another preset");
        }
        assert_eq!(seen.len(), OpeningView::ALL.len(), "the six presets own six glyphs");
    }

    /// The hint a mode cell publishes as its accessible name, which is how a test finds it.
    fn mode_hint(mode: TransformMode, lang: text::Lang) -> String {
        icons::tool_hint(mode.hint(lang), mode.key())
    }

    #[test]
    fn the_mode_band_draws_five_cells_in_order_and_asks_for_the_one_pressed() {
        // U153: the five gestures left the header's band for the bottom row. They still read in the
        // table's order, the armed one fills, and a press asks the shell for that mode — the band
        // itself writes nothing, because the mode is the window's view state (ADR 0113).
        let ctx = egui::Context::default();
        ui::theme::install(&ctx);
        ui::set_language(&ctx, text::Lang::En);
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        ctx.enable_accesskit();
        let mode = TransformMode::Object;
        let view = ClusterView { mode, ..cluster_view(LayoutKind::Single) };
        let mut state = ViewCluster::default();
        settle(&ctx, &mut state, view);
        let (action, output) = frame(&ctx, &mut state, view, Vec::new());
        assert!(action.is_none(), "a frame with no pointer asks for nothing");

        let hints: Vec<String> = TransformMode::ALL.iter().map(|entry| mode_hint(*entry, text::Lang::En)).collect();
        let mut cells: Vec<(String, egui::Rect)> =
            buttons(&output).into_iter().filter(|(label, _)| hints.contains(label)).collect();
        assert_eq!(cells.len(), TransformMode::ALL.len(), "the row draws one cell per gesture: {cells:?}");
        cells.sort_by(|left, right| left.1.left().total_cmp(&right.1.left()));
        assert_eq!(
            cells.iter().map(|(label, _)| label.clone()).collect::<Vec<_>>(),
            hints,
            "in the order the table lists them"
        );

        // The armed cell is the one that fills, and only it: the fill is a widget state, not a second
        // drawing of the mode.
        let armed =
            cells[TransformMode::ALL.iter().position(|entry| *entry == mode).expect("the mode is one of the five")].1;
        let pressed: Vec<egui::Rect> = filled(&output, ctx.global_style().visuals.selection.bg_fill)
            .into_iter()
            .filter(|rect| cells.iter().any(|(_, cell)| cell.contains(rect.center())))
            .collect();
        assert_eq!(pressed.len(), 1, "one cell of the band draws pressed: {pressed:?}");
        assert!((pressed[0].center() - armed.center()).length() < 1.0, "and it is the mode the window is in");

        // A press on another cell asks for that mode and nothing else.
        let target = cells[TransformMode::ALL.len() - 1].1.center();
        let last = TransformMode::ALL[TransformMode::ALL.len() - 1];
        let mut asked = None;
        for events in [
            vec![egui::Event::PointerMoved(target)],
            vec![pointer(target, true)],
            vec![pointer(target, false)],
            Vec::new(),
        ] {
            let (action, output) = frame(&ctx, &mut state, view, events);
            output.drop_without_applying_deltas();
            if let Some(action) = action {
                asked = Some(action);
            }
        }
        assert_eq!(asked, Some(ClusterAction::SetMode(last)), "a cell asks the shell for the mode it names");
    }

    #[test]
    fn the_move_cell_wears_the_crosshair_and_a_press_asks_for_the_move() {
        // U154: the crosshair the pan gesture wore is the move tool's now, and the cell publishes
        // the same hint it did before the drawing changed. The press is read through the label,
        // because that is what a person and a screen reader both find the cell by.
        let ctx = egui::Context::default();
        ui::theme::install(&ctx);
        ui::set_language(&ctx, text::Lang::En);
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        ctx.enable_accesskit();
        let view = cluster_view(LayoutKind::Single);
        let mut state = ViewCluster::default();
        settle(&ctx, &mut state, view);

        let (_, output) = frame(&ctx, &mut state, view, Vec::new());
        let hint = mode_hint(TransformMode::Move, text::Lang::En);
        let cell = buttons(&output)
            .into_iter()
            .find(|(label, _)| *label == hint)
            .map(|(_, rect)| rect)
            .expect("the band draws the move cell under its own hint");
        assert_eq!(images_in(&output, cell).len(), 1, "the move cell draws its glyph beside the key");
        output.drop_without_applying_deltas();

        let target = cell.center();
        let mut asked = None;
        for events in [
            vec![egui::Event::PointerMoved(target)],
            vec![pointer(target, true)],
            vec![pointer(target, false)],
            Vec::new(),
        ] {
            let (action, output) = frame(&ctx, &mut state, view, events);
            output.drop_without_applying_deltas();
            if let Some(action) = action {
                asked = Some(action);
            }
        }
        assert_eq!(
            asked,
            Some(ClusterAction::SetMode(TransformMode::Move)),
            "the cell wearing the crosshair asks the window for the move"
        );
    }

    #[test]
    fn the_band_and_the_axes_picker_fit_the_narrowest_window() {
        // U153: the five modes, the picker and the view's own controls share one row over the scene,
        // and the narrowest window the shell opens is 640 pt wide. The row folds onto a second line
        // there instead of being clipped by the panel it floats over, so every cell and the frame the
        // picker prints stay inside the window in both languages.
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        for lang in [text::Lang::En, text::Lang::Ru] {
            let ctx = egui::Context::default();
            ui::theme::install(&ctx);
            ui::set_language(&ctx, lang);
            ctx.global_style_mut(|style| style.animation_time = 0.0);
            ctx.enable_accesskit();
            let view = ClusterView {
                mode: TransformMode::Move,
                orientation: Some(Orientation::Local),
                ..cluster_view(LayoutKind::Single)
            };
            let mut state = ViewCluster::default();
            let mut snaps = SnapSettings::default();
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            // The floating area is drawn invisibly on its sizing pass, so the last frame is the one
            // that has its place; every frame's texture deltas are dropped, since a test has no
            // renderer to apply them.
            for _ in 0..8 {
                let mut action = None;
                let sizing = ctx.run_ui(input.clone(), |ui| {
                    action = show(ui, screen, &mut state, view, &mut snaps, 92, 0.0);
                });
                assert!(action.is_none(), "a frame with no pointer asks for nothing");
                sizing.drop_without_applying_deltas();
            }
            let output = ctx.run_ui(input.clone(), |ui| {
                show(ui, screen, &mut state, view, &mut snaps, 92, 0.0);
            });
            let hints: Vec<String> = TransformMode::ALL.iter().map(|entry| mode_hint(*entry, lang)).collect();
            let cells: Vec<(String, egui::Rect)> =
                buttons(&output).into_iter().filter(|(label, _)| hints.contains(label)).collect();
            assert_eq!(cells.len(), TransformMode::ALL.len(), "five cells at 640 pt in {lang:?}: {cells:?}");
            for (label, rect) in &cells {
                assert!(screen.contains_rect(*rect), "`{label}` is clipped by the narrowest window: {rect:?}");
            }
            let picker = drawn_text_rects(&output.shapes)
                .into_iter()
                .find(|(_, text)| *text == Orientation::Local.label(lang))
                .map(|(rect, _)| rect)
                .expect("the picker prints the frame in force");
            output.drop_without_applying_deltas();
            assert!(screen.contains_rect(picker), "the picker is inside the narrowest window in {lang:?}: {picker:?}");
        }
    }

    #[test]
    fn the_axes_picker_names_the_frame_in_force_and_offers_the_other_one() {
        // U152: the switch is one value, so the cell prints the frame a drag will follow and the list
        // names the alternative before the press; the current one is the marked row.
        let ctx = egui::Context::default();
        ui::theme::install(&ctx);
        ui::set_language(&ctx, text::Lang::En);
        let mut state = ViewCluster::default();
        let view = ClusterView { orientation: Some(Orientation::Local), ..cluster_view(LayoutKind::Single) };
        let lang = text::Lang::En;
        // An area is drawn invisibly on its sizing pass, so the second frame is the one that shows it.
        for _ in 0..2 {
            let (_, output) = frame(&ctx, &mut state, view, Vec::new());
            output.drop_without_applying_deltas();
        }
        let (_, output) = frame(&ctx, &mut state, view, Vec::new());
        let texts = drawn_text(&output.shapes);
        let at = drawn_text_rects(&output.shapes)
            .into_iter()
            .find(|(_, text)| text == Orientation::Local.label(lang))
            .map(|(rect, _)| rect.center());
        output.drop_without_applying_deltas();
        assert!(
            texts.iter().any(|text| text == text::Message::Axes.text(lang)),
            "the cell names the switch: {texts:?}"
        );
        let at = at.expect("the cell prints the frame in force");

        // A press and a release on the cell, then the frame that draws the list it opened.
        let press = |at: egui::Pos2, pressed: bool| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut opened = Vec::new();
        let mut other = None;
        for events in
            [vec![egui::Event::PointerMoved(at)], vec![press(at, true)], vec![press(at, false)], Vec::new(), Vec::new()]
        {
            let (_, output) = frame(&ctx, &mut state, view, events);
            opened = drawn_text(&output.shapes);
            other = drawn_text_rects(&output.shapes)
                .into_iter()
                .find(|(_, text)| text == Orientation::Global.label(lang))
                .map(|(rect, _)| rect.center());
            output.drop_without_applying_deltas();
        }
        for value in Orientation::ALL {
            assert!(opened.iter().any(|text| text == value.label(lang)), "the list names {value:?}: {opened:?}");
        }

        // Pressing the other value is the switch: the cluster asks the shell for it and changes
        // nothing on its own.
        let other = other.expect("the list offers the other frame");
        let mut asked = None;
        for events in
            [vec![egui::Event::PointerMoved(other)], vec![press(other, true)], vec![press(other, false)], Vec::new()]
        {
            let (action, output) = frame(&ctx, &mut state, view, events);
            output.drop_without_applying_deltas();
            if let Some(action) = action {
                asked = Some(action);
            }
        }
        assert_eq!(
            asked,
            Some(ClusterAction::SetOrientation(Orientation::Global)),
            "the row asks for the frame it names"
        );

        // The picker exists only where it reaches: the object tools keep the world's axes, so the
        // cluster draws no cell for them.
        let (_, output) = frame(&ctx, &mut state, ClusterView { orientation: None, ..view }, Vec::new());
        let texts = drawn_text(&output.shapes);
        output.drop_without_applying_deltas();
        assert!(
            !texts.iter().any(|text| text == text::Message::Axes.text(lang)),
            "no picker for a gesture it would not change: {texts:?}"
        );
    }

    #[test]
    fn the_display_popover_keeps_the_switches_and_links_to_the_settings_page() {
        // The strengths moved to Settings › View, so the popover keeps its switches and offers the
        // one link that reaches them; the triangle diagnostic left the cluster with the sliders (U64).
        let ctx = egui::Context::default();
        ui::theme::install(&ctx);
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))),
            ..Default::default()
        };
        let mut state = ViewCluster { settings_open: true, ..ViewCluster::default() };
        let view = ClusterView {
            owns_view: true,
            mode: TransformMode::Rotate,
            projection: Projection::Perspective { fov_y: 0.9 },
            work_plane: "XY",
            layout: LayoutKind::Single,
            maximized: false,
            preset: None,
            style: ShadingStyle::default(),
            orientation: None,
            contact_planes: None,
            content: crate::view_layout::LeafContent::Scene,
        };
        // An area is drawn invisibly on its sizing pass, so the second frame is the one that shows it.
        let mut snaps = SnapSettings::default();
        for _ in 0..2 {
            let output = ctx.run_ui(input.clone(), |ui| {
                show(ui, viewport, &mut state, view, &mut snaps, 92, 0.0);
            });
            output.drop_without_applying_deltas();
        }
        let output = ctx.run_ui(input.clone(), |ui| {
            show(ui, viewport, &mut state, view, &mut snaps, 92, 0.0);
        });
        let texts = drawn_text(&output.shapes);
        output.drop_without_applying_deltas();
        assert!(
            texts.iter().any(|text| text.contains("Configure…")),
            "the popover links to the settings page: {texts:?}"
        );
        assert!(
            !texts.iter().any(|text| text.contains("triangle edge")),
            "the diagnostic left the cluster with the strength sliders: {texts:?}"
        );
        // The shadow left for the View tab with its switch and its intensity (U107), and the
        // triangle diagnostic left the cluster with the sliders (U64).
        assert!(
            !texts.iter().any(|text| text.contains("Contact shadows")),
            "the shadow switch is the View tab's alone: {texts:?}"
        );
    }

    #[test]
    fn the_display_popover_draws_the_two_steps_the_workspace_reads() {
        // U156: the two numbers a drag lands on stand at the top of the popover a maker already opens
        // beside the model, not three pages deep in the workspace settings. Both languages are drawn
        // at the narrowest window the shell opens, because the labels are the longest text the
        // popover carries and a row that outgrew it would push the box past the window (U156).
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        for lang in [text::Lang::En, text::Lang::Ru] {
            let ctx = egui::Context::default();
            ui::theme::install(&ctx);
            ui::set_language(&ctx, lang);
            ctx.global_style_mut(|style| style.animation_time = 0.0);
            ctx.enable_accesskit();
            let mut state = ViewCluster { settings_open: true, ..ViewCluster::default() };
            let mut snaps = SnapSettings { move_step_mm: 3, turn_step_degrees: 15, ..SnapSettings::default() };
            let view = cluster_view(LayoutKind::Single);
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            for _ in 0..8 {
                ctx.run_ui(input.clone(), |ui| {
                    show(ui, screen, &mut state, view, &mut snaps, 92, 0.0);
                })
                .drop_without_applying_deltas();
            }
            let output = ctx.run_ui(input.clone(), |ui| {
                show(ui, screen, &mut state, view, &mut snaps, 92, 0.0);
            });
            let rects = drawn_text_rects(&output.shapes);
            output.drop_without_applying_deltas();
            let popover = state.popup_rect().expect("the popover drew");
            assert!(screen.contains_rect(popover), "the popover stays inside the narrowest window in {lang:?}");
            let line = |message: text::Message| {
                rects
                    .iter()
                    .find(|(_, text)| *text == message.text(lang))
                    .map(|(at, _)| *at)
                    .unwrap_or_else(|| panic!("the popover draws no `{}` in {lang:?}", message.text(lang)))
            };
            let move_step = line(text::Message::MoveStep);
            let turn_step = line(text::Message::TurnStep);
            let heading = line(text::Message::DisplayHeading);
            // The two steps are what a drag lands on rather than how the picture is painted, so they
            // stand above the display switches (U156).
            assert!(move_step.bottom() < heading.top(), "the move step is above the display heading in {lang:?}");
            assert!(turn_step.bottom() < heading.top(), "and the turn step beside it in {lang:?}");
            for rect in [move_step, turn_step] {
                assert!(popover.contains_rect(rect), "the row fits the popover in {lang:?}: {rect:?} in {popover:?}");
            }
            // The numbers are the workspace's: the field reads the section it writes.
            assert!(
                rects.iter().any(|(at, text)| popover.contains_rect(*at) && text == "3"),
                "the move step shows the value the workspace holds in {lang:?}"
            );
            assert!(
                rects.iter().any(|(at, text)| popover.contains_rect(*at) && text == "15"),
                "the turn step shows its own value in {lang:?}"
            );
        }
    }

    #[test]
    fn the_corner_picker_lists_cameras_and_standard_views_and_opens_by_keyboard() {
        use crate::view_cluster::{CameraPick, CameraPickerView, camera_picker};
        struct Picker<'a> {
            ctx: &'a egui::Context,
            screen: egui::Rect,
            button: egui::Rect,
            camera: model::Id,
            cameras: &'a [(model::Id, String)],
            state: ViewCluster,
            picked: Vec<CameraPick>,
        }
        impl Picker<'_> {
            fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
                let state = &mut self.state;
                let picked = &mut self.picked;
                self.ctx.run_ui(egui::RawInput { screen_rect: Some(self.screen), events, ..Default::default() }, |ui| {
                    let view = CameraPickerView {
                        cameras: self.cameras,
                        mode: CameraMode::Authored(self.camera),
                        preset: None,
                    };
                    if let Some(pick) = camera_picker(ui, self.screen, self.button, state, view, 92) {
                        picked.push(pick);
                    }
                })
            }
        }
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        ui::set_language(&ctx, ui::Lang::En);
        ctx.enable_accesskit();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        let button = egui::Rect::from_min_size(egui::pos2(520.0, 12.0), egui::vec2(26.0, 24.0));
        let camera = model::Id::new(7).expect("camera id");
        let cameras = vec![(camera, "Kitchen camera".to_owned())];
        let mut picker = Picker {
            ctx: &ctx,
            screen,
            button,
            camera,
            cameras: &cameras,
            state: ViewCluster::default(),
            picked: Vec::new(),
        };
        let opened = picker.frame(Vec::new());
        opened.drop_without_applying_deltas();
        // The icon button is reachable by the keyboard: Tab focuses it and Enter opens the list.
        let tab = egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let enter = egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        for events in [vec![tab], vec![enter]] {
            let output = picker.frame(events);
            output.drop_without_applying_deltas();
        }
        assert!(picker.state.camera_open, "Enter on the focused camera button opens the picker");
        let output = picker.frame(Vec::new());
        let texts = crate::test_support::drawn_text(&output.shapes);
        assert!(texts.iter().any(|text| text == text::Message::ViewCameraFree.text(ui::Lang::En)), "{texts:?}");
        assert!(texts.iter().any(|text| text == "Kitchen camera"), "{texts:?}");
        assert!(texts.iter().any(|text| text == "Top"), "a standard view is listed: {texts:?}");
        let rect = picker.state.popup_rect().expect("the open picker reports its rectangle");
        assert!(screen.contains_rect(rect), "the picker stays inside a 640 pt view: {rect:?}");
        assert!(picker.picked.is_empty(), "reading an open list picks nothing");
        let row = output
            .platform_output
            .accesskit_update
            .as_ref()
            .and_then(|update| {
                update.nodes.iter().find_map(|(_, node)| {
                    if node.label() == Some("Kitchen camera") {
                        let bounds = node.bounds()?;
                        Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
                    } else {
                        None
                    }
                })
            })
            .expect("the camera row is in the accessibility tree");
        output.drop_without_applying_deltas();
        let press = |pressed| egui::Event::PointerButton {
            pos: row,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for events in [vec![egui::Event::PointerMoved(row)], vec![press(true)], vec![press(false)]] {
            let output = picker.frame(events);
            output.drop_without_applying_deltas();
        }
        assert_eq!(picker.picked, vec![CameraPick::Authored(camera)]);
        assert!(!picker.state.camera_open, "a picked row closes the list");
    }
    #[test]
    fn the_render_switcher_switches_content_and_opens_the_layout_menu() {
        // U233: a live render pane keeps a compact view switcher with Scene/Render and the same
        // layout/preset/content menu as the scene cluster.
        let ctx = egui::Context::default();
        ui::theme::install(&ctx);
        ui::set_language(&ctx, text::Lang::En);
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        ctx.enable_accesskit();
        let screen = viewport();
        let rect = egui::Rect::from_min_size(egui::pos2(360.0, 620.0), egui::vec2(280.0, 32.0));
        let id = egui::Id::unique("test.render.switcher");
        let view = RenderSwitcherView {
            layout: LayoutKind::Single,
            preset: None,
            content: crate::view_layout::LeafContent::Render,
        };
        let mut open = false;
        let run = |ctx: &egui::Context, open: &mut bool, events: Vec<egui::Event>| {
            let mut action = None;
            let mut output =
                ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                    action = render_switcher(ui, rect, id, open, view, 92);
                });
            output.textures_delta.clear();
            (action, output)
        };
        for _ in 0..2 {
            let (_, output) = run(&ctx, &mut open, Vec::new());
            output.drop_without_applying_deltas();
        }
        let (_, output) = run(&ctx, &mut open, Vec::new());
        let labels = buttons(&output);
        let scene = labels
            .iter()
            .find(|(label, _)| label == text::Message::ViewContentScene.text(text::Lang::En))
            .map(|(_, rect)| rect.center())
            .expect("the switcher draws Scene");
        let render = labels
            .iter()
            .find(|(label, _)| label == text::Message::ViewContentRender.text(text::Lang::En))
            .map(|(_, rect)| *rect)
            .expect("the switcher draws Render");
        let layout = labels
            .iter()
            .find(|(label, _)| label == text::Message::Layout.text(text::Lang::En))
            .map(|(_, rect)| rect.center())
            .expect("the switcher draws the Layout cell");
        assert!(rect.contains_rect(render), "the controls stay inside the reserved band");
        output.drop_without_applying_deltas();
        let click = |ctx: &egui::Context, open: &mut bool, at: egui::Pos2| {
            let (_, output) = run(ctx, open, vec![egui::Event::PointerMoved(at)]);
            output.drop_without_applying_deltas();
            let (_, output) = run(ctx, open, vec![pointer(at, true)]);
            output.drop_without_applying_deltas();
            let (action, output) = run(ctx, open, vec![pointer(at, false)]);
            output.drop_without_applying_deltas();
            action
        };
        assert_eq!(
            click(&ctx, &mut open, scene),
            Some(ClusterAction::SetContent(crate::view_layout::LeafContent::Scene))
        );
        assert!(!open, "a content press draws no menu");
        let _ = click(&ctx, &mut open, layout);
        assert!(open, "the Layout cell opens the view menu");
        for _ in 0..2 {
            let (_, output) = run(&ctx, &mut open, Vec::new());
            output.drop_without_applying_deltas();
        }
        let (_, output) = run(&ctx, &mut open, Vec::new());
        let rects = drawn_text_rects(&output.shapes);
        let two = rects
            .iter()
            .find(|(_, label)| label == text::Message::LayoutTwoVertical.text(text::Lang::En))
            .map(|(rect, _)| rect.center())
            .expect("the layout menu lists the splits");
        output.drop_without_applying_deltas();
        assert_eq!(click(&ctx, &mut open, two), Some(ClusterAction::SetLayout(LayoutKind::TwoColumns)));
        assert!(!open, "picking a layout closes the menu");
    }
}
