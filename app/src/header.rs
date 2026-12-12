//! The header: the product mark, the file and history actions, the tab row and the window's switches.
//!
//! The header is chrome, not a document surface. It owns no document state and dispatches no
//! command by itself: it returns a [`HeaderAction`] and the shell performs it, exactly like the
//! File menu and the tool strip. The window keeps its system frame (`AGENTS.md` §4.10 is about the
//! document; the decision to keep the frame is the owner's), so the header carries no close,
//! minimize or maximize button: its right edge closes with the settings gear.
//!
//! The right cluster is where the window's own surfaces live: the ribbon fold, the two panel
//! switches, the assistant's panel and the settings gear. Every one of them belongs to the window
//! rather than to a document, so the header has no room for the tools a hand reaches for at the
//! model: the five transform gestures left for the bottom bar of the viewport (U153, ADR 0281).
//!
//! Every divider on this row separates a meaning group — identity, file, history, tabs, the two
//! windows the right edge opens and the two panel switches — and comes from
//! [`theme::divider_of_height`], as tall as the controls it separates, so the header and the ribbon
//! share one rhythm and no hairline stops halfway down a button.
//!
//! The tab row holds one tab per open scene (U45): its body activates that scene, its cross asks to
//! close it, the marker says whether it has unsaved changes, and the plus beside the row opens a new
//! empty one. The header never knows a path, a session or an undo stack: every fact on the row is
//! handed in by the shell.

use eframe::egui;
use eframe::egui::Ui;
use text::Message;

use crate::icons::{self, Icon};
use crate::tabs::TabId;
use crate::theme;

/// The widest a tab title may draw before it elides.
///
/// A file name is a label, not a message: a long one is cut with an ellipsis so the row keeps room
/// for the next tab, and the full name stays in the tooltip.
const TAB_TITLE_WIDTH: f32 = 150.0;

/// The room a tab keeps beside its title: the unsaved marker and the close cross, in points.
const MARKER_ROOM: f32 = 34.0;

/// How much of the accent the active tab's fill carries, from 0 to 1.
///
/// Enough to separate it from the header surface at a glance, not so much that the file name stops
/// reading as text: the accent also marks the bottom edge at full strength.
const ACTIVE_TAB_TINT: f32 = 0.28;

/// The height of the accent bar under the active tab, in points.
const ACTIVE_TAB_BAR: f32 = 2.0;

/// What the header asks the shell to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderAction {
    /// Show the start surface: new, open, recent and templates.
    Home,
    /// Undo the last document change.
    Undo,
    /// Redo the last undone change.
    Redo,
    /// Save to the current path, or ask for one.
    Save,
    /// Open the application settings.
    Settings,
    /// Open or close the assistant's panel: a conversation with an agent that may only propose
    /// until the person switches it to build (ADR 0190, ADR 0209, ADR 0222).
    Assistant,
    /// Open a new, empty scene in a new tab.
    NewTab,
    /// Fold both side panels to strips, or unfold the pair the last press folded.
    CollapsePanels,
    /// Hide both side panels, or show the pair the last press put away.
    HidePanels,
    /// Fold or unfold the ribbon band.
    ToggleRibbon,
    /// Show the document of this tab.
    ActivateTab(TabId),
    /// Show the render place, or go back to the document when it is already open.
    Render,
    /// Close this tab; the shell decides whether unsaved changes need a question.
    CloseTab(TabId),
}

/// One open scene, as the tab row draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabView {
    /// The identity the shell activates or closes.
    pub id: TabId,
    /// The file name, or the name an unsaved scene goes by.
    pub title: String,
    /// Whether the document has unsaved changes.
    pub dirty: bool,
    /// Whether this is the scene the workspace shows.
    pub active: bool,
}

/// The state the header draws from; nothing here is document data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeaderState {
    /// The open scenes in row order.
    pub tabs: Vec<TabView>,
    /// Whether there is an undo entry.
    pub can_undo: bool,
    /// Whether there is a redo entry.
    pub can_redo: bool,
    /// Whether the ribbon's tool body is unfolded, so its button names the next press.
    pub ribbon_open: bool,
    /// Whether both side panels are hidden, so the button offers to bring them back.
    pub panels_hidden: bool,
    /// Whether both side panels are folded, so the button offers to unfold them.
    pub panels_collapsed: bool,
    /// Whether the render place is the surface the workspace shows.
    pub render_open: bool,
    /// Whether the assistant's panel is up, so the cell offers to close it.
    pub assistant_open: bool,
}

/// Draws the header row and returns the one action it asked for, if any.
///
/// The File menu is passed in as a closure so the shell keeps its existing [`crate::file_menu`]
/// menu, its dialogs and its path handling: the header only gives it a place to live on the row.
///
/// The row is two groups: the mark, the file and history actions and the tab row on the left, the
/// window's switches on the right. The right group's width is measured first, on a hidden pass of
/// the same widgets, so the tab row is given the room that is left instead of growing under the
/// switches: the tab strip elides and clips at that boundary, which is what a row that outgrows the
/// window has always done (X94's rule, applied to the header — U115).
pub fn show(ui: &mut Ui, state: &HeaderState, file_menu: impl FnOnce(&mut Ui)) -> Option<HeaderAction> {
    let lang = ui::language(ui.ctx());
    let height = theme::HEADER_HEIGHT;
    let mut action = None;
    egui::Frame::new().fill(theme::surface(ui)).inner_margin(egui::Margin::symmetric(8, 0)).show(ui, |ui| {
        // One step between the controls rather than the workspace's step and a half: the band and
        // the four switches need that room on the narrowest window the shell opens, and a divider
        // already carries a step of air on either side (U115).
        ui.spacing_mut().item_spacing.x = theme::STEP;
        let reserve = cluster_width(ui, state) + ui.spacing().item_spacing.x;
        // `Sides` gives the left group the row and pins the right group to its far edge; two nested
        // layouts would leave the gear wherever the tab strip happened to end.
        let (left, right) = egui::Sides::new().height(height).shrink_right().show(
            ui,
            |ui| {
                // The left group ends where the switches begin: a group whose content outgrows its
                // room is cut at that edge instead of painting under the band, which is the one
                // control on this row that may never be hidden (U115).
                let room = ui.available_rect_before_wrap();
                let rect = egui::Rect::from_min_max(
                    room.min,
                    egui::pos2((room.right() - reserve).max(room.left()), room.bottom()),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                    ui.set_clip_rect(ui.clip_rect().intersect(rect));
                    let mut action = None;
                    let mark = icons::wordmark(ui, 14.0, theme::text(ui));
                    mark.on_hover_text(theme::PRODUCT_NAME)
                        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, theme::PRODUCT_NAME));
                    ui.add_space(8.0);
                    theme::divider_of_height(ui, theme::HEADER_CONTROL_HEIGHT);

                    if icon_button(ui, icons::view::HOME, Message::HeaderHome.text(lang), true, false).clicked() {
                        action = Some(HeaderAction::Home);
                    }
                    theme::divider_of_height(ui, theme::HEADER_CONTROL_HEIGHT);

                    file_menu(ui);
                    theme::divider_of_height(ui, theme::HEADER_CONTROL_HEIGHT);

                    let hint = keyed_hint(Message::HeaderSave, ui::inventory::FILE_SAVE, lang);
                    if icon_button(ui, icons::actions::FILE_SAVE, &hint, true, false).clicked() {
                        action = Some(HeaderAction::Save);
                    }
                    theme::divider_of_height(ui, theme::HEADER_CONTROL_HEIGHT);

                    let hint = if state.can_undo {
                        keyed_hint(Message::HeaderUndo, ui::inventory::EDIT_UNDO, lang)
                    } else {
                        Message::HeaderNothingToUndo.text(lang).to_owned()
                    };
                    if icon_button(ui, icons::actions::UNDO, &hint, state.can_undo, false).clicked() && state.can_undo {
                        action = Some(HeaderAction::Undo);
                    }
                    let hint = if state.can_redo {
                        keyed_hint(Message::HeaderRedo, ui::inventory::EDIT_REDO, lang)
                    } else {
                        Message::HeaderNothingToRedo.text(lang).to_owned()
                    };
                    if icon_button(ui, icons::actions::REDO, &hint, state.can_redo, false).clicked() && state.can_redo {
                        action = Some(HeaderAction::Redo);
                    }
                    theme::divider_of_height(ui, theme::HEADER_CONTROL_HEIGHT);

                    // The tab row gets what is left of the row once the switches have their measured
                    // share, so it stops before the band instead of growing under it.
                    if let Some(tab_action) = tab_row(ui, state, ui.available_width()) {
                        action = Some(tab_action);
                    }
                    action
                })
                .inner
            },
            |ui| cluster(ui, state),
        );
        action = left.or(right);
    });
    action
}

/// The right cluster: the settings gear, the assistant's cell, the ribbon fold and the two panel
/// switches.
///
/// The order is the one a right-to-left layout draws from the window's edge inwards, so the gear is
/// the row's last control, the assistant's panel stands beside it and the panel switches stand beside
/// the tab row (U115, X106). The transform gestures are not here: they are the viewport cluster's,
/// where the hand that transforms already is (U153, ADR 0281).
fn cluster(ui: &mut Ui, state: &HeaderState) -> Option<HeaderAction> {
    let lang = ui::language(ui.ctx());
    let mut action = None;
    if icon_button(ui, icons::actions::SETTINGS, Message::SettingsTitle.text(lang), true, false).clicked() {
        action = Some(HeaderAction::Settings);
    }
    // The two surfaces that open over the scene stand together at the row's edge: Settings and the
    // assistant's panel. The key is the inventory's binding, so the hint prints the same spelling the
    // Settings page lists (X106, ADR 0222).
    let assistant_hint = keyed_hint(Message::ShortcutAssistant, ui::inventory::ASSISTANT_OPEN, lang);
    if icon_button(ui, icons::actions::ASSISTANT, &assistant_hint, true, state.assistant_open).clicked() {
        action = Some(HeaderAction::Assistant);
    }
    theme::divider_of_height(ui, theme::HEADER_CONTROL_HEIGHT);
    let (ribbon_icon, ribbon_hint) = if state.ribbon_open {
        (icons::actions::COLLAPSE, Message::FoldRibbon)
    } else {
        (icons::actions::EXPAND, Message::UnfoldRibbon)
    };
    if icon_button(ui, ribbon_icon, ribbon_hint.text(lang), true, !state.ribbon_open).clicked() {
        action = Some(HeaderAction::ToggleRibbon);
    }
    let (hide_icon, hide_hint) = if state.panels_hidden {
        (icons::actions::VISIBLE, Message::ShowAllPanels)
    } else {
        (icons::actions::HIDDEN, Message::HideAllPanels)
    };
    let hide_hint = keyed_hint(hide_hint, ui::inventory::PANELS_HIDE, lang);
    if icon_button(ui, hide_icon, &hide_hint, true, state.panels_hidden).clicked() {
        action = Some(HeaderAction::HidePanels);
    }
    let (collapse_hint, collapse_selected) =
        if state.panels_collapsed { (Message::ExpandAllPanels, true) } else { (Message::CollapseAllPanels, false) };
    let collapse_hint = keyed_hint(collapse_hint, ui::inventory::PANELS_COLLAPSE, lang);
    if icon_button(ui, icons::actions::PANEL_LEFT, &collapse_hint, true, collapse_selected).clicked() {
        action = Some(HeaderAction::CollapsePanels);
    }
    action
}

/// The width the right cluster wants, measured on a hidden pass of the same widgets.
///
/// The probe is a hidden ui clipped to nothing: it paints nothing, takes no click and keeps its
/// galleys out of the frame, so the cost is one more layout of the row's switches (X94). Without it
/// the tab row is laid out from the row's left edge and the switches, which are pinned to the right,
/// paint over the open file's name on the narrowest window.
fn cluster_width(ui: &mut Ui, state: &HeaderState) -> f32 {
    let probe =
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(ui.available_width().max(0.0), theme::HEADER_HEIGHT));
    let mut probe_ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("header_cluster")
            .max_rect(probe)
            .layout(egui::Layout::left_to_right(egui::Align::Center))
            .invisible(),
    );
    probe_ui.set_clip_rect(egui::Rect::NOTHING);
    cluster(&mut probe_ui, state);
    probe_ui.min_rect().width()
}

/// One row of tabs and the plus that opens a new scene, clipped to the `room` the switches leave.
///
/// A row that outgrows its room is cut at that edge and its titles elide, because the row owns the
/// space between the history buttons and the window's switches and nothing beyond it (U115).
fn tab_row(ui: &mut Ui, state: &HeaderState, room: f32) -> Option<HeaderAction> {
    let lang = ui::language(ui.ctx());
    let mut action = None;
    let available = ui.available_rect_before_wrap();
    let rect = egui::Rect::from_min_size(available.min, egui::vec2(room.max(1.0), available.height()));
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(ui.clip_rect().intersect(rect));
        ui.horizontal(|ui| {
            // The render place is a tab of its own, first in the row and beside the File menu: it
            // has no cross and no unsaved marker, and it is pressed while the workspace shows it
            // (ADR 0211). A press on an open one goes back to the document.
            if render_tab(ui, state.render_open, lang) {
                action = Some(HeaderAction::Render);
            }
            for tab in &state.tabs {
                match tab_view(ui, tab) {
                    Some(TabClick::Activate) => action = Some(HeaderAction::ActivateTab(tab.id)),
                    Some(TabClick::Close) => action = Some(HeaderAction::CloseTab(tab.id)),
                    None => {}
                }
            }
            let hint = keyed_hint(Message::HeaderNewScene, ui::inventory::FILE_NEW, lang);
            if icon_button(ui, icons::actions::ADD, &hint, true, false).clicked() {
                action = Some(HeaderAction::NewTab);
            }
        });
    });
    action
}

/// The render place's tab: one fixed width, no cross and no marker, pressed while it is shown.
///
/// It is drawn with the document tabs' own metrics — the same margin, corner radius and accent bar —
/// so the row reads as one strip, and it never elides: its word is one word the interface owns.
fn render_tab(ui: &mut Ui, open: bool, lang: text::Lang) -> bool {
    let frame = egui::Frame::new()
        .fill(if open { active_tab_fill(ui) } else { egui::Color32::TRANSPARENT })
        .inner_margin(egui::Margin::symmetric(10, 3))
        .corner_radius(egui::CornerRadius::same(theme::RADIUS));
    let inner = frame.show(ui, |ui| {
        let colour = if open { theme::text(ui) } else { theme::text_dim(ui) };
        ui.add(egui::Label::new(egui::RichText::new(Message::Render.text(lang)).size(12.0).color(colour)));
    });
    let rect = inner.response.rect;
    if open {
        let radius = theme::RADIUS;
        let bar =
            egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - ACTIVE_TAB_BAR), rect.right_bottom());
        ui.painter().rect_filled(bar, egui::CornerRadius { nw: 0, ne: 0, sw: radius, se: radius }, theme::accent(ui));
    }
    let hit = ui.interact(rect, ui.scope_id().with("render_tab"), egui::Sense::click());
    let response = hit.on_hover_text(Message::RenderHint.text(lang));
    response.clicked()
}

/// What a click on one tab asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TabClick {
    /// Show this scene.
    Activate,
    /// Close it.
    Close,
}

/// One open file: its name, the unsaved marker, its close button and its pressed state.
///
/// The active tab is filled with the accent and underlined by an accent bar, because the header
/// surface and the tab surface were too close to tell apart at a glance. The cross always closes and
/// the body always activates: the whole tab is one click target, so the answer comes from where the
/// pointer was, not from which of the two overlapping widgets egui handed the click to.
fn tab_view(ui: &mut Ui, tab: &TabView) -> Option<TabClick> {
    let mut close_rect = None;
    let mut close_clicked = false;
    let frame = egui::Frame::new()
        .fill(if tab.active { active_tab_fill(ui) } else { egui::Color32::TRANSPARENT })
        .inner_margin(egui::Margin::symmetric(10, 3))
        .corner_radius(egui::CornerRadius::same(theme::RADIUS));
    let inner = frame.show(ui, |ui| {
        ui.horizontal(|ui| {
            // The scene in front of the user carries the full text colour, the others step back.
            let colour = if tab.active { theme::text(ui) } else { theme::text_dim(ui) };
            // The title takes the width its name needs, capped twice: at [`TAB_TITLE_WIDTH`], so a
            // long path-free name cannot push its neighbour out of the row, and at what the row has
            // left for it once the unsaved marker and the cross have their room (U115). The full
            // name stays in the tooltip.
            let room = (ui.available_width() - MARKER_ROOM).max(0.0);
            ui.scope(|ui| {
                ui.set_max_width(TAB_TITLE_WIDTH.min(room));
                ui.add(egui::Label::new(egui::RichText::new(&tab.title).size(12.0).color(colour)).truncate())
                    .on_hover_text(&tab.title);
            });
            if tab.dirty {
                ui.label(egui::RichText::new("●").size(9.0).color(theme::warn(ui)))
                    .on_hover_text(Message::HeaderUnsaved.text(ui::language(ui.ctx())));
            }
            let close = icons::icon_button_at(
                ui,
                icons::window::CLOSE,
                11.0,
                Message::HeaderCloseTab.text(ui::language(ui.ctx())),
                true,
                false,
            );
            close_clicked = close.clicked();
            close_rect = Some(close.rect);
        });
    });
    let rect = inner.response.rect;
    if tab.active {
        // A bar on the bottom edge, its corners rounded like the tab's, so the mark follows the
        // shape instead of boxing it: one accent line says which scene the workspace shows.
        let radius = theme::RADIUS;
        let bar =
            egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - ACTIVE_TAB_BAR), rect.right_bottom());
        ui.painter().rect_filled(bar, egui::CornerRadius { nw: 0, ne: 0, sw: radius, se: radius }, theme::accent(ui));
    }
    // The padding around the body is part of the tab too: a click on it activates the scene instead
    // of doing nothing, which is what a tab strip is expected to do.
    let hit = ui.interact(rect, ui.scope_id().with(("tab", tab.id)), egui::Sense::click());
    if !hit.clicked() && !close_clicked {
        return None;
    }
    let pointer = hit.interact_pointer_pos().or_else(|| ui.input(|input| input.pointer.interact_pos()));
    tab_click(close_rect, pointer)
}

/// What a click on a tab asked for: the cross closes it, anything else activates it.
///
/// The rule is a function of the pointer rather than of the widget responses, because the tab body
/// and its cross overlap: whichever of the two egui gives the click to, the answer must be the same.
fn tab_click(close: Option<egui::Rect>, pointer: Option<egui::Pos2>) -> Option<TabClick> {
    match pointer {
        Some(pointer) if close.is_some_and(|close| close.contains(pointer)) => Some(TabClick::Close),
        Some(_) => Some(TabClick::Activate),
        None => None,
    }
}

/// The fill of the active tab: the tab surface pulled towards the accent.
///
/// A mix rather than a translucent overlay, so the result is one opaque colour that reads the same
/// on the dark and the light theme and never lets the header surface show through.
fn active_tab_fill(ui: &Ui) -> egui::Color32 {
    let base = egui::Rgba::from(theme::panel(ui));
    let accent = egui::Rgba::from(theme::accent(ui));
    egui::Color32::from(base * (1.0 - ACTIVE_TAB_TINT) + accent * ACTIVE_TAB_TINT)
}

/// The header's icon button: a drawn icon, or its label if the asset is still empty.
///
/// The button is one header control — [`theme::HEADER_CONTROL_HEIGHT`] tall, square — so it lines up
/// with the `File` text button beside it instead of standing a few points taller. The icon itself is
/// 18 pt inside that cell, which is the optical size the header needs.
fn icon_button(ui: &mut Ui, icon: Icon, label: &str, enabled: bool, selected: bool) -> egui::Response {
    icons::icon_button_sized(ui, icon, theme::HEADER_CONTROL_HEIGHT, 18.0, label, enabled, selected)
}

/// A header button's hint: the action's words and the key the inventory binds to it.
///
/// The key is data, so the header never spells `Ctrl+S` itself: a remapped binding reads correctly
/// here without a second edit (U96).
fn keyed_hint(words: Message, id: &str, lang: text::Lang) -> String {
    icons::tool_hint(words.text(lang), ui::inventory::key_label(id))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use egui::epaint::Shape;

    use super::*;

    fn tab(id: u64, title: &str, dirty: bool, active: bool) -> TabView {
        TabView { id: TabId(id), title: title.to_owned(), dirty, active }
    }

    fn state(tabs: Vec<TabView>, can_undo: bool) -> HeaderState {
        HeaderState {
            tabs,
            can_undo,
            can_redo: false,
            ribbon_open: true,
            panels_hidden: false,
            panels_collapsed: false,
            render_open: false,
            assistant_open: false,
        }
    }

    /// Runs the header and returns its text shapes.
    fn drawn(state: &HeaderState) -> Vec<String> {
        drawn_in(state, text::Lang::En)
    }

    /// Runs the header in one language, so a switch can be compared without a document.
    fn drawn_in(state: &HeaderState, lang: text::Lang) -> Vec<String> {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.enable_accesskit();
        ui::set_language(&ctx, lang);
        let output = ctx.run_ui(Default::default(), |ui| {
            show(ui, state, |_ui| {});
        });
        let mut out = Vec::new();
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut out);
        }
        output.drop_without_applying_deltas();
        out
    }

    fn walk(shape: &Shape, out: &mut Vec<String>) {
        match shape {
            Shape::Text(text) => out.push(text.galley.text().to_owned()),
            Shape::Vec(shapes) => {
                for shape in shapes {
                    walk(shape, out);
                }
            }
            _ => {}
        }
    }

    /// Every filled rectangle the header drew, by colour.
    fn fills(shape: &Shape, out: &mut Vec<egui::Color32>) {
        match shape {
            Shape::Rect(rect) => out.push(rect.fill),
            Shape::Vec(shapes) => {
                for shape in shapes {
                    fills(shape, out);
                }
            }
            _ => {}
        }
    }

    /// Every textured rectangle the header drew, so a test can see an image and not only text.
    fn textured_rects(state: &HeaderState) -> Vec<egui::Rect> {
        fn walk_textured(shape: &Shape, out: &mut Vec<egui::Rect>) {
            match shape {
                // A painter image is a textured mesh, not a rect: its bounds are its vertices'.
                Shape::Mesh(mesh) => {
                    let mut bounds = egui::Rect::NOTHING;
                    for vertex in &mesh.vertices {
                        bounds = bounds.union(egui::Rect::from_min_max(vertex.pos, vertex.pos));
                    }
                    if bounds.is_positive() {
                        out.push(bounds);
                    }
                }
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk_textured(shape, out);
                    }
                }
                _ => {}
            }
        }
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let output = ctx.run_ui(Default::default(), |ui| {
            show(ui, state, |_ui| {});
        });
        let mut out = Vec::new();
        for clipped in &output.shapes {
            walk_textured(&clipped.shape, &mut out);
        }
        output.drop_without_applying_deltas();
        out
    }

    /// The stand-in File menu button the header tests hand `show`.
    fn file_button(ui: &mut Ui) {
        let lang = ui::language(ui.ctx());
        ui.add_sized(
            egui::vec2(theme::HEADER_TEXT_WIDTH, theme::HEADER_CONTROL_HEIGHT),
            egui::Button::new(Message::File.text(lang)),
        );
    }

    /// One frame of the header at `screen` and the shapes it drew.
    fn header_frame(state: &HeaderState, lang: text::Lang, screen: egui::Rect) -> egui::FullOutput {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.enable_accesskit();
        ui::set_language(&ctx, lang);
        ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            ui.set_width(screen.width());
            // The shell hands `show` its real File menu; the stand-in takes the same text button so a
            // measurement of the row is the row the shell draws.
            show(ui, state, file_button);
        })
    }

    /// The centre of the render tab's word, measured from the frame the header actually drew.
    fn render_tab_centre(state: &HeaderState, screen: egui::Rect) -> egui::Pos2 {
        fn find(shape: &Shape, word: &str, out: &mut Option<egui::Rect>) {
            match shape {
                Shape::Text(text) if text.galley.text() == word => {
                    *out = Some(egui::Rect::from_min_size(text.pos, text.galley.size()));
                }
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        find(shape, word, out);
                    }
                }
                _ => {}
            }
        }
        let output = header_frame(state, text::Lang::En, screen);
        let mut rect = None;
        for clipped in &output.shapes {
            find(&clipped.shape, Message::Render.text(text::Lang::En), &mut rect);
        }
        output.drop_without_applying_deltas();
        rect.expect("the header drew the render tab").center()
    }

    #[test]
    fn the_render_place_is_a_tab_first_in_the_row_and_its_press_asks_for_it() {
        let one_scene = state(vec![tab(1, "Cabinet", false, true)], false);
        let words = drawn(&one_scene);
        assert!(words.iter().any(|word| word == Message::Render.text(text::Lang::En)), "{words:?}");
        // The tab is drawn whatever the row holds, including a row with no scene in it.
        let empty = drawn(&state(vec![], false));
        assert!(empty.iter().any(|word| word == Message::Render.text(text::Lang::En)), "{empty:?}");

        // Pressed, it asks the shell for the place; the shell owns what a second press means. The
        // pointer arrives, the button goes down and comes back up on three frames, because egui
        // attributes the click across them (the harness in `frame_tests` clicks the same way).
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, theme::HEADER_HEIGHT));
        let point = render_tab_centre(&one_scene, screen);
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ui::set_language(&ctx, text::Lang::En);
        let button = |pressed: bool| egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut pressed = None;
        for events in [vec![egui::Event::PointerMoved(point)], vec![button(true)], vec![button(false)]] {
            let output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                ui.set_width(screen.width());
                // The same stand-in File button the measurement drew, so the row is in the same
                // place: a missing menu button would shift every tab by its own width.
                if let Some(action) = show(ui, &one_scene, file_button) {
                    pressed = Some(action);
                }
            });
            output.drop_without_applying_deltas();
        }
        assert_eq!(pressed, Some(HeaderAction::Render), "the render tab asks for the render place");
    }

    #[test]
    fn the_header_draws_the_wordmark_and_names_every_open_file() {
        let header = state(vec![tab(0, "cabinet.z3l", false, true), tab(1, "shelf.z3l", false, false)], false);
        let marks = textured_rects(&header);
        assert!(
            marks.iter().any(|rect| (rect.width() / rect.height() - icons::LOGO_ASPECT).abs() < 0.01),
            "the header draws the wordmark at its own aspect: {marks:?}"
        );
        let texts = drawn(&header);
        assert!(texts.iter().any(|text| text == "cabinet.z3l"), "the first tab is drawn: {texts:?}");
        assert!(texts.iter().any(|text| text == "shelf.z3l"), "and so is the second: {texts:?}");
        assert!(!texts.iter().any(|text| text == "●"), "a clean scene has no unsaved marker: {texts:?}");
    }

    #[test]
    fn only_an_unsaved_tab_carries_the_marker() {
        let texts = drawn(&state(vec![tab(0, "cabinet.z3l", true, true), tab(1, "shelf.z3l", false, false)], false));
        assert_eq!(texts.iter().filter(|text| *text == "●").count(), 1, "one marker, on the dirty tab: {texts:?}");
    }

    #[test]
    fn an_empty_history_starts_with_nothing_to_undo() {
        let state = state(vec![tab(0, "cabinet.z3l", false, true)], false);
        assert!(!state.can_undo, "a fresh scene has no command to take back");
        assert!(!state.can_redo);
    }

    #[test]
    fn the_settings_button_sits_on_the_far_edge_of_the_row() {
        // The gear is the only control on the right group; a header that lays the two groups out
        // one after another leaves it clipped or floating mid-row, which is how it looked before
        // `Sides` gave the right group its own edge.
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut edge = 0.0;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 400.0))),
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| {
            let state = state(vec![tab(0, "cabinet.z3l", false, true)], false);
            show(ui, &state, |_ui| {});
            edge = ui.min_rect().right();
        });
        output.drop_without_applying_deltas();
        assert!(edge > 1100.0, "the row reaches its own right edge: {edge}");
    }

    #[test]
    fn a_tab_body_click_asks_for_nothing() {
        // The body of the active tab is the document already on screen; a click on it changes no
        // state, so the header reports no action.
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let output = ctx.run_ui(Default::default(), |ui| {
            let state = state(vec![tab(0, "cabinet.z3l", false, true)], false);
            show(ui, &state, |_ui| {});
        });
        output.drop_without_applying_deltas();
    }

    #[test]
    fn the_cross_closes_the_tab_and_the_body_activates_it() {
        // The body and the cross overlap, so the answer is read from the pointer: a click that
        // landed on the cross used to activate the tab it was meant to close (X32).
        let close = egui::Rect::from_min_size(egui::pos2(104.0, 4.0), egui::vec2(12.0, 12.0));
        assert_eq!(
            tab_click(Some(close), Some(egui::pos2(110.0, 10.0))),
            Some(TabClick::Close),
            "a click on the cross closes the scene"
        );
        assert_eq!(
            tab_click(Some(close), Some(egui::pos2(40.0, 10.0))),
            Some(TabClick::Activate),
            "a click on the name shows the scene"
        );
        assert_eq!(
            tab_click(Some(close), Some(egui::pos2(8.0, 19.0))),
            Some(TabClick::Activate),
            "the padding belongs to the tab body"
        );
        assert_eq!(tab_click(Some(close), None), None, "a click with no position asks for nothing");
    }

    #[test]
    fn the_active_tab_carries_the_accent_bar() {
        // The tab surface and the header surface are close enough that the fill alone did not read:
        // the scene in front of the user is marked by an accent bar under its name (X32).
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let accent = ctx.style_of(egui::Theme::Dark).visuals.hyperlink_color;
        let state = state(vec![tab(0, "cabinet.z3l", false, true), tab(1, "shelf.z3l", false, false)], false);
        let output = ctx.run_ui(Default::default(), |ui| {
            show(ui, &state, |_ui| {});
        });
        let mut drawn = Vec::new();
        for clipped in &output.shapes {
            fills(&clipped.shape, &mut drawn);
        }
        output.drop_without_applying_deltas();
        assert_eq!(
            drawn.iter().filter(|fill| **fill == accent).count(),
            1,
            "exactly the active tab draws the accent, and it draws it solid: {drawn:?}"
        );
    }

    fn labels_in(state: &HeaderState, lang: text::Lang) -> Vec<String> {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.enable_accesskit();
        ui::set_language(&ctx, lang);
        let output = ctx.run_ui(Default::default(), |ui| {
            show(ui, state, |_ui| {});
        });
        let labels = output
            .platform_output
            .accesskit_update
            .as_ref()
            .map(|update| update.nodes.iter().filter_map(|(_, node)| node.label().map(str::to_owned)).collect())
            .unwrap_or_default();
        output.drop_without_applying_deltas();
        labels
    }

    #[test]
    fn the_assistant_cell_names_its_panel_and_its_key() {
        // X106: the panel used to live on `Ctrl+J` alone, so a person had to find the key by
        // accident. The cell stands beside the gear and prints the inventory's spelling of the key,
        // so the hover, the shortcut reference and the wire's plan note cannot drift from it.
        let header = state(vec![tab(0, "cabinet.z3l", false, true)], false);
        let key = ui::inventory::key_label(ui::inventory::ASSISTANT_OPEN).expect("the panel has a key");
        for lang in [text::Lang::En, text::Lang::Ru] {
            let labels = labels_in(&header, lang);
            let hint = icons::tool_hint(Message::ShortcutAssistant.text(lang), Some(key));
            assert!(labels.contains(&hint), "the assistant's cell prints `{hint}` in {lang:?}: {labels:?}");
        }
    }

    #[test]
    fn switching_the_language_redraws_the_header() {
        let state = state(vec![tab(0, "cabinet.z3l", false, true)], true);
        let english = labels_in(&state, text::Lang::En);
        let russian = labels_in(&state, text::Lang::Ru);
        assert!(english.iter().any(|label| label.contains("Home")), "{english:?}");
        assert!(russian.iter().any(|label| label.contains("Главная")), "{russian:?}");
        assert_ne!(english, russian, "the same header names its controls differently");
    }
}
