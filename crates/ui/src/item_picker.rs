//! The shared item picker: one catalogue browser host for every kind of record a card chooses.
//!
//! A workshop's directory is not one list: boards, edge bands, fasteners and cutters each have their
//! own traits, properties and preview facts, so a flat combo box over every record cannot be
//! searched, filtered or read before it is applied. The browser is one popup host — an [`egui::Area`]
//! on `Order::Middle` over the scene, opaque like the parameter card (ADR 0292), with its rectangle
//! handed to `Chrome::covers` (ADR 0080/0297/0419) — and each kind is a [`PickerSource`] configuration
//! passed to it: localized words, a family list, the rows the family and search text leave, and the
//! preview of the highlighted record.
//!
//! The host writes nothing: it reports the record a person picked and the owner dispatches its one
//! command. Its search text, family, highlighted row, size and rectangle are view state of the owner
//! and never reach the session or the document. The window opens at a fixed outer size owned by the
//! picker, centered over the scene and clamped to it; a bottom-right grip resizes it within bounds,
//! and the columns, wrapping filter bar and bounded scroll areas adapt so a long name never changes
//! its size. Escape clears an active query or family first and closes on the next press; Enter in the
//! focused search field takes the highlighted row when it is still among the visible rows, otherwise
//! the first visible row, and the close button closes unwritten.

use catalog::{
    BoardView, Catalogue, Kind, KindCode, NomenclatureItem, PropertyValue, Query, Sort, ToolClass, ToolView, Trait,
};
use egui::{
    Align, Align2, Button, Context, CursorIcon, Key, Label, Layout, Margin, Modifiers, Order, Pos2, Rect, Response,
    RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, Vec2,
};
use model::{Bounds, ItemId};
use text::{Lang, Message};
use units::Length;

use crate::catalogue::kind_label;
use crate::theme;

/// The outer width the window opens at, in points.
const DEFAULT_WIDTH: f32 = 760.0;
/// The outer height the window opens at, in points.
const DEFAULT_HEIGHT: f32 = 520.0;
/// The narrowest the window shrinks to by hand, in points.
const MIN_WIDTH: f32 = 420.0;
/// The shortest the window shrinks to by hand, in points.
const MIN_HEIGHT: f32 = 340.0;
/// The free margin the window keeps from the scene edges, in points.
const EDGE_MARGIN: f32 = 16.0;
/// The height of one record row or input field, in points.
pub(crate) const ROW_HEIGHT: f32 = 24.0;
/// The frame's inner margin, in points.
const MARGIN: f32 = 12.0;
/// The frame's hairline stroke width, in points.
const FRAME_STROKE: f32 = 1.0;
/// The horizontal gap between two body columns, in points.
const COLUMN_GAP: f32 = 6.0;
/// The width of a vertical rule between columns, in points.
const RULE_WIDTH: f32 = 1.0;
/// The narrowest the family column may be, in points.
const FAMILY_MIN_WIDTH: f32 = 96.0;
/// The widest the family column may be, in points.
const FAMILY_MAX_WIDTH: f32 = 160.0;
/// The narrowest the preview column may be, in points.
const PREVIEW_MIN_WIDTH: f32 = 120.0;
/// The widest the preview column may be, in points.
const PREVIEW_MAX_WIDTH: f32 = 220.0;
/// The narrowest the record list column may be, in points.
const LIST_MIN_WIDTH: f32 = 120.0;
/// The side of the visible bottom-right resize grip mark, in points.
const GRIP_SIZE: f32 = 14.0;
/// The side of the clickable resize target, at least the 24 pt minimum, in points.
const GRIP_TARGET: f32 = 24.0;
/// How far the resize target sits inside the window frame, in points.
const GRIP_INSET: f32 = 2.0;
/// The height of the dedicated visual preview block, in points.
const VISUAL_HEIGHT: f32 = 72.0;
/// The height the footer row with the Choose button reserves, in points.
const FOOTER_HEIGHT: f32 = 42.0;

/// The body columns of the picker window: what fits at its inner width.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Columns {
    family: f32,
    list: f32,
    preview: f32,
    show_family: bool,
    show_preview: bool,
}

/// The body columns that fit `inner_width`, dropping a column when the scene is too narrow.
fn columns(inner_width: f32, has_families: bool) -> Columns {
    let inner_width = inner_width.max(0.0);
    let one_rule = 2.0 * COLUMN_GAP + RULE_WIDTH;
    if has_families {
        let family = (inner_width * 0.24).clamp(FAMILY_MIN_WIDTH, FAMILY_MAX_WIDTH).floor();
        let preview = (inner_width * 0.28).clamp(PREVIEW_MIN_WIDTH, PREVIEW_MAX_WIDTH).floor();
        let list = inner_width - 2.0 * one_rule - family - preview;
        if list >= LIST_MIN_WIDTH {
            return Columns { family, list, preview, show_family: true, show_preview: true };
        }
        let list = inner_width - one_rule - family;
        if list >= LIST_MIN_WIDTH {
            return Columns { family, list, preview: 0.0, show_family: true, show_preview: false };
        }
        return Columns { family: 0.0, list: inner_width, preview: 0.0, show_family: false, show_preview: false };
    }
    let preview = (inner_width * 0.28).clamp(PREVIEW_MIN_WIDTH, PREVIEW_MAX_WIDTH).floor();
    let list = inner_width - one_rule - preview;
    if list >= LIST_MIN_WIDTH {
        return Columns { family: 0.0, list, preview, show_family: false, show_preview: true };
    }
    Columns { family: 0.0, list: inner_width, preview: 0.0, show_family: false, show_preview: false }
}

/// One selectable family on the left: a kind code, a tool class or another closed grouping.
pub(crate) type FamilyKey = u64;

/// A family row the source offers in the left column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PickerFamily {
    /// The key a row carries to belong to this family.
    pub key: FamilyKey,
    /// The localized family name.
    pub label: String,
}

/// One record row the middle column lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PickerRow {
    /// The catalogue record the row names.
    pub id: ItemId,
    /// The name a person reads.
    pub name: String,
    /// The family the row belongs to, when the source's filters have families.
    pub family: Option<FamilyKey>,
    /// The small colour or initial chip drawn before the name.
    pub swatch: Option<PickerSwatch>,
}

/// A row's or preview's colour chip, from a known decor colour or its first letter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PickerSwatch {
    /// The RGB fill when the source knows one.
    pub fill: Option<[u8; 3]>,
    /// The initial drawn on the plain chip when no fill is known.
    pub initial: Option<String>,
}

/// A hardware part's preview: the box its part document was measured at, when recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HardwarePreview {
    /// The box the linked part document occupies, when the record states one.
    pub bounds: Option<Bounds>,
}

/// The dedicated visual of one record in the preview column: a material sample for a board or
/// band, a hardware model schematic for a fastener. Tools carry none and show facts alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PickerVisual {
    /// A board or band material sample: the decor colour, or an initial when it is unknown.
    Material {
        /// The fill colour or initial chip to draw large in the sample block.
        swatch: PickerSwatch,
    },
    /// A hardware model preview; `None` when the record names no part document.
    Hardware {
        /// The linked part's preview data, or `None` when the record carries no model.
        model: Option<HardwarePreview>,
    },
}

/// One caption and value in the preview column, already in the person's language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PickerLine {
    /// What the fact is called.
    pub caption: String,
    /// The fact itself.
    pub value: String,
}

/// The preview facts of one highlighted record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PickerPreview {
    /// The record's name, drawn strong at the top.
    pub name: String,
    /// The colour chip drawn beside the name when the source has no dedicated visual.
    pub swatch: Option<PickerSwatch>,
    /// The dedicated visual block above the name, when the source has one.
    pub visual: Option<PickerVisual>,
    /// The facts under the name, in the source's order.
    pub lines: Vec<PickerLine>,
    /// A closing note, such as a plain board or a temporary band.
    pub note: Option<String>,
}

/// The localized words a picker source draws around its rows.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PickerWords {
    /// The egui area id and the salt prefix of the picker's lists.
    pub id: &'static str,
    /// The title without a target.
    pub title: Message,
    /// The title naming the target, carrying one argument.
    pub title_for: Message,
    /// The search field's hint.
    pub search: Message,
    /// The left column's all-families row.
    pub all: Message,
    /// The sentence shown when the filters leave no record.
    pub no_match: Message,
    /// The preview column's empty caption.
    pub preview_empty: Message,
    /// The count line for any count but one, carrying the number.
    pub count: Message,
    /// The count line for one record, carrying the number.
    pub count_one: Message,
}

/// The property predicate a source applies on top of its kind, family and search filters.
pub(crate) type Predicate = fn(&Catalogue, &NomenclatureItem) -> bool;

/// The predicate that refuses nothing.
pub(crate) fn accept_all(_catalogue: &Catalogue, _item: &NomenclatureItem) -> bool {
    true
}

/// One kind of catalogue record the shared picker can browse.
pub(crate) trait PickerSource {
    /// The localized words this source draws.
    fn words(&self) -> &'static PickerWords;

    /// The families the left column lists, in the order a person reads them.
    fn families(&self, catalogue: &Catalogue, lang: Lang) -> Vec<PickerFamily>;

    /// The rows the family and the search text leave, in the source's order.
    fn rows(&self, catalogue: &Catalogue, family: Option<FamilyKey>, query: &str) -> Vec<PickerRow>;

    /// The preview facts of one record, or `None` when it is no record of this source.
    fn preview(&self, catalogue: &Catalogue, id: ItemId, lang: Lang) -> Option<PickerPreview>;

    /// Draws this source's own filter bar and answers whether it is shown and changed a filter.
    fn filter_bar(&mut self, _ui: &mut Ui, _lang: Lang) -> Option<bool> {
        None
    }

    /// Whether a source filter is active, so Escape clears it before closing.
    fn has_filters(&self) -> bool {
        false
    }

    /// Clears the source filters.
    fn clear_filters(&mut self) {}
}

/// The family key of one catalogue kind.
pub(crate) fn kind_family(code: KindCode) -> FamilyKey {
    FamilyKey::from(code.get())
}

/// The catalogue kind of one family key, when the number names a kind code.
pub(crate) fn family_kind(key: FamilyKey) -> Option<KindCode> {
    u16::try_from(key).ok().and_then(KindCode::new)
}

/// The shared picker's view state: whether it is up, the current record, the filter, the row in
/// the preview and the window size the person left it at. It lives in the card that opened it and
/// never in the session or the document.
#[derive(Clone, Debug)]
pub(crate) struct ItemPicker {
    open: bool,
    current: Option<ItemId>,
    query: String,
    family: Option<FamilyKey>,
    preview: Option<ItemId>,
    focus_pending: bool,
    scroll_pending: bool,
    dirty: bool,
    rows: Vec<PickerRow>,
    rect: Option<Rect>,
    target: Option<String>,
    size: Vec2,
    pos: Option<Pos2>,
}

impl Default for ItemPicker {
    fn default() -> Self {
        Self {
            open: false,
            current: None,
            query: String::new(),
            family: None,
            preview: None,
            focus_pending: false,
            scroll_pending: false,
            dirty: false,
            rows: Vec::new(),
            rect: None,
            target: None,
            size: Vec2::new(DEFAULT_WIDTH, DEFAULT_HEIGHT),
            pos: None,
        }
    }
}

impl ItemPicker {
    /// The smallest and largest outer size the window may take inside `scene`.
    fn size_bounds(scene: Rect) -> (Vec2, Vec2) {
        let max =
            Vec2::new((scene.width() - 2.0 * EDGE_MARGIN).max(1.0), (scene.height() - 2.0 * EDGE_MARGIN).max(1.0));
        let min = Vec2::new(MIN_WIDTH.min(max.x), MIN_HEIGHT.min(max.y));
        (min, max)
    }

    /// The outer size the window draws at, clamped to the scene.
    fn outer_size(&self, scene: Rect) -> Vec2 {
        let (min, max) = Self::size_bounds(scene);
        Vec2::new(self.size.x.clamp(min.x, max.x), self.size.y.clamp(min.y, max.y))
    }

    /// The top-left corner of the window: centered until the person resizes it.
    fn outer_origin(&self, scene: Rect, size: Vec2) -> Pos2 {
        let right = (scene.max.x - size.x).max(scene.min.x);
        let bottom = (scene.max.y - size.y).max(scene.min.y);
        let wanted = match self.pos {
            Some(pos) => pos,
            None => egui::pos2(scene.center().x - size.x / 2.0, scene.center().y - size.y / 2.0),
        };
        egui::pos2(wanted.x.clamp(scene.min.x, right), wanted.y.clamp(scene.min.y, bottom))
    }

    /// Opens the picker on `current`, with a fresh query and no family chosen.
    pub(crate) fn open(&mut self, current: Option<ItemId>) {
        self.open = true;
        self.current = current;
        self.query.clear();
        self.family = None;
        self.preview = current;
        self.focus_pending = true;
        self.scroll_pending = false;
        self.dirty = true;
        self.rows.clear();
        self.rect = None;
        self.target = None;
        self.pos = None;
    }

    /// Sets the name the title names while the picker is open.
    pub(crate) fn set_target(&mut self, target: Option<String>) {
        self.target = target;
    }

    /// Closes the picker without choosing anything.
    pub(crate) fn close(&mut self) {
        self.open = false;
        self.current = None;
        self.rect = None;
        self.rows.clear();
        self.query.clear();
        self.family = None;
        self.preview = None;
        self.dirty = false;
        self.focus_pending = false;
        self.scroll_pending = false;
        self.target = None;
        self.pos = None;
    }

    /// Whether the picker is up.
    pub(crate) const fn is_open(&self) -> bool {
        self.open
    }

    /// The rectangle the picker covered on the last frame it drew, for `Chrome::covers`.
    pub(crate) const fn rect(&self) -> Option<Rect> {
        self.rect
    }

    /// The rows the last rebuild produced, for a test that reads what a filter left.
    #[cfg(test)]
    pub(crate) fn rows(&self) -> &[PickerRow] {
        &self.rows
    }

    /// Marks the rows stale, so a test that edits a source filter outside its bar rebuilds them.
    #[cfg(test)]
    pub(crate) fn refresh(&mut self) {
        self.dirty = true;
    }

    /// Draws the picker over `scene` for `source` and answers the record a person picked this frame.
    ///
    /// Escape clears a non-empty query or chosen family first and closes the window on the next
    /// press; the close button closes unwritten. A field being typed in keeps Escape only when the
    /// picker did not take it first, because closing or resetting the browser is the one thing the
    /// key does here.
    pub(crate) fn show<S: PickerSource>(
        &mut self,
        ctx: &Context,
        catalogue: &Catalogue,
        scene: Rect,
        source: &mut S,
    ) -> Option<ItemId> {
        if !self.open {
            self.rect = None;
            return None;
        }
        if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            if !self.query.trim().is_empty() || self.family.is_some() || source.has_filters() {
                self.query.clear();
                self.family = None;
                source.clear_filters();
                self.preview = None;
                self.dirty = true;
                self.focus_pending = true;
            } else {
                self.close();
                return None;
            }
        }
        let words = source.words();
        let lang = crate::language(ctx);
        let families = source.families(catalogue, lang);
        if self.family.is_some_and(|key| !families.iter().any(|candidate| candidate.key == key)) {
            self.family = None;
            self.dirty = true;
        }
        if self.dirty {
            self.rows = source.rows(catalogue, self.family, &self.query);
            self.dirty = false;
        }
        if !self.rows.is_empty() {
            let down = ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::ArrowDown));
            let up = ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::ArrowUp));
            if down || up {
                let current = self
                    .preview
                    .or(self.current)
                    .and_then(|id| self.rows.iter().position(|row| row.id == id))
                    .unwrap_or(0);
                let next = if up { current.saturating_sub(1) } else { (current + 1).min(self.rows.len() - 1) };
                if let Some(row) = self.rows.get(next) {
                    self.preview = Some(row.id);
                    self.scroll_pending = true;
                }
            }
        }

        let size = self.outer_size(scene);
        let outer_width = size.x;
        let outer_height = size.y;
        let chrome = 2.0 * (MARGIN + FRAME_STROKE);
        let inner_width = (outer_width - chrome).max(0.0);
        let inner_height = (outer_height - chrome).max(0.0);
        let top_left = self.outer_origin(scene, size);
        let mut query = std::mem::take(&mut self.query);
        let mut family = self.family;
        let mut preview = self.preview;
        let mut focus_pending = self.focus_pending;
        let scroll_pending = std::mem::take(&mut self.scroll_pending);
        let mut rows = std::mem::take(&mut self.rows);
        let mut close = false;
        let mut chosen = None;
        let mut resize_delta = Vec2::ZERO;
        let mut resize_origin = None;

        let drawn = egui::Area::new(egui::Id::unique(words.id))
            .order(Order::Middle)
            .pivot(Align2::LEFT_TOP)
            .fixed_pos(top_left)
            .constrain_to(scene)
            .show(ctx, |ui| {
                let frame = egui::Frame::new()
                    .fill(theme::surface(ui))
                    .stroke(Stroke::new(FRAME_STROKE, theme::line(ui)))
                    .corner_radius(egui::CornerRadius::same(theme::RADIUS))
                    .inner_margin(Margin::same(MARGIN as i8));
                let framed = frame.show(ui, |ui| {
                    ui.set_width(inner_width);
                    ui.set_height(inner_height);
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if crate::icons::icon_button(ui, crate::icons::actions::DISMISS, Message::Close.text(lang))
                                .clicked()
                            {
                                close = true;
                            }
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                let title = match self.target.as_deref() {
                                    Some(name) if !name.trim().is_empty() => words.title_for.with(lang, [name]),
                                    _ => words.title.text(lang).to_owned(),
                                };
                                ui.add(Label::new(RichText::new(title).strong()).truncate());
                            });
                        });
                    });
                    ui.separator();
                    if let Some(changed) = source.filter_bar(ui, lang) {
                        if changed {
                            rows = source.rows(catalogue, family, &query);
                            if preview.is_some_and(|id| !rows.iter().any(|row| row.id == id)) {
                                preview = None;
                            }
                        }
                        ui.separator();
                    }
                    let body_height = (ui.available_height() - FOOTER_HEIGHT).max(0.0);
                    let has_families = !families.is_empty();
                    let layout = columns(inner_width, has_families);
                    let mut rebuild = false;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = COLUMN_GAP;
                        if layout.show_family {
                            ui.allocate_ui_with_layout(
                                Vec2::new(layout.family, body_height),
                                Layout::top_down(Align::LEFT),
                                |ui| {
                                    ui.set_width(layout.family);
                                    ScrollArea::vertical()
                                        .id_salt((words.id, "families"))
                                        .auto_shrink([false, false])
                                        .max_height(body_height)
                                        .show(ui, |ui| {
                                            ui.spacing_mut().item_spacing.y = 2.0;
                                            let all = family.is_none();
                                            if plain_row_button(ui, words.all.text(lang).to_owned(), all).1.clicked()
                                                && !all
                                            {
                                                family = None;
                                                preview = None;
                                                rebuild = true;
                                            }
                                            for group in &families {
                                                let selected = family == Some(group.key);
                                                if plain_row_button(ui, group.label.clone(), selected).1.clicked()
                                                    && !selected
                                                {
                                                    family = Some(group.key);
                                                    preview = None;
                                                    rebuild = true;
                                                }
                                            }
                                        });
                                },
                            );
                            ui.add(egui::Separator::default().vertical().spacing(RULE_WIDTH));
                        }
                        ui.allocate_ui_with_layout(
                            Vec2::new(layout.list, body_height),
                            Layout::top_down(Align::LEFT),
                            |ui| {
                                ui.set_width(layout.list);
                                let search = picker_input(
                                    ui,
                                    egui::Id::unique((words.id, "search")),
                                    &mut query,
                                    words.search.text(lang),
                                    f32::INFINITY,
                                );
                                if focus_pending {
                                    search.request_focus();
                                    focus_pending = false;
                                }
                                if search.changed() {
                                    preview = None;
                                    rebuild = true;
                                }
                                // A single-line field surrenders focus on Enter, so the response is
                                // read as focused-or-just-lost and the key itself confirms Enter.
                                let entered = (search.has_focus() || search.lost_focus())
                                    && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
                                if rebuild {
                                    rows = source.rows(catalogue, family, &query);
                                    if preview.is_some_and(|id| !rows.iter().any(|row| row.id == id)) {
                                        preview = None;
                                    }
                                }
                                ui.label(
                                    RichText::new(if rows.len() == 1 {
                                        words.count_one.with(lang, ["1".to_owned()])
                                    } else {
                                        words.count.with(lang, [rows.len().to_string()])
                                    })
                                    .small()
                                    .color(theme::text_dim(ui)),
                                );
                                ui.separator();
                                if entered && !rows.is_empty() {
                                    chosen = highlighted(preview, self.current, &rows);
                                }
                                if rows.is_empty() {
                                    ui.add(
                                        Label::new(RichText::new(words.no_match.text(lang)).color(theme::text_dim(ui)))
                                            .wrap(),
                                    );
                                } else {
                                    let highlighted = highlighted(preview, self.current, &rows);
                                    let remaining = ui.available_height().max(0.0);
                                    ScrollArea::vertical()
                                        .id_salt((words.id, "rows"))
                                        .auto_shrink([false, false])
                                        .max_height(remaining)
                                        .show(ui, |ui| {
                                            ui.spacing_mut().item_spacing.y = 2.0;
                                            for row in &rows {
                                                let selected = highlighted == Some(row.id);
                                                let (row_rect, response) = record_row_button(ui, row, selected);
                                                if selected {
                                                    let bar = Rect::from_min_size(
                                                        row_rect.min,
                                                        Vec2::new(2.0, row_rect.height()),
                                                    );
                                                    ui.painter().rect_filled(bar, 1, theme::accent(ui));
                                                    if scroll_pending {
                                                        response.scroll_to_me(Some(Align::Center));
                                                    }
                                                }
                                                let response = response.on_hover_text(row.name.clone());
                                                if response.hovered() {
                                                    preview = Some(row.id);
                                                }
                                                if response.double_clicked() {
                                                    preview = Some(row.id);
                                                    chosen = Some(row.id);
                                                } else if response.clicked() {
                                                    preview = Some(row.id);
                                                }
                                            }
                                        });
                                }
                            },
                        );
                        if layout.show_preview {
                            ui.add(egui::Separator::default().vertical().spacing(RULE_WIDTH));
                            ui.allocate_ui_with_layout(
                                Vec2::new(layout.preview, body_height),
                                Layout::top_down(Align::LEFT),
                                |ui| {
                                    ui.set_width(layout.preview);
                                    let shown = highlighted(preview, self.current, &rows);
                                    let content = shown.and_then(|id| source.preview(catalogue, id, lang));
                                    ScrollArea::vertical()
                                        .id_salt((words.id, "preview"))
                                        .auto_shrink([false, false])
                                        .max_height(body_height)
                                        .show(ui, |ui| {
                                            show_preview(ui, content.as_ref(), words.preview_empty.text(lang), lang);
                                        });
                                },
                            );
                        }
                    });
                    let footer = highlighted(preview, self.current, &rows);
                    ui.separator();
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let button = Button::new(RichText::new(Message::PickerChoose.text(lang)).strong())
                            .min_size(Vec2::new(90.0, ROW_HEIGHT));
                        if ui.add_enabled(footer.is_some(), button).clicked() {
                            chosen = footer;
                        }
                    });
                });
                let outer = framed.response.rect;
                let grip_rect = Rect::from_min_max(
                    outer.max - Vec2::splat(GRIP_INSET + GRIP_TARGET),
                    outer.max - Vec2::splat(GRIP_INSET),
                );
                let grip = ui
                    .interact(grip_rect, ui.scope_id().with("resize_grip"), Sense::click_and_drag())
                    .on_hover_cursor(CursorIcon::ResizeNwSe);
                let ink = if grip.hovered() || grip.dragged() { theme::text(ui) } else { theme::text_dim(ui) };
                let mark = Rect::from_min_max(grip_rect.max - Vec2::splat(GRIP_SIZE), grip_rect.max);
                let painter = ui.painter_at(mark);
                let corner = mark.max - Vec2::splat(3.0);
                for step in [3.0, 6.0, 9.0] {
                    painter.line_segment(
                        [egui::pos2(corner.x - step, corner.y), egui::pos2(corner.x, corner.y - step)],
                        Stroke::new(1.0, ink),
                    );
                }
                if grip.dragged() {
                    resize_delta += grip.drag_delta();
                    resize_origin = Some(outer.min);
                }
            });

        if resize_delta != Vec2::ZERO {
            let (min, max) = Self::size_bounds(scene);
            let current = self.outer_size(scene);
            self.size = Vec2::new(
                (current.x + resize_delta.x).clamp(min.x, max.x),
                (current.y + resize_delta.y).clamp(min.y, max.y),
            );
            if let Some(origin) = resize_origin {
                self.pos = Some(origin);
            }
        }
        self.query = query;
        self.family = family;
        self.preview = preview;
        self.focus_pending = focus_pending;
        self.rows = rows;
        self.rect = Some(drawn.response.rect);
        if let Some(id) = chosen {
            self.close();
            return Some(id);
        }
        if close {
            self.close();
        }
        None
    }
}

/// The record the view highlights: the chosen preview when still visible, else the current record
/// when still visible, else the first visible row.
fn highlighted(preview: Option<ItemId>, current: Option<ItemId>, rows: &[PickerRow]) -> Option<ItemId> {
    preview
        .filter(|id| rows.iter().any(|row| row.id == *id))
        .or_else(|| current.filter(|id| rows.iter().any(|row| row.id == *id)))
        .or_else(|| rows.first().map(|row| row.id))
}

/// Draws the preview column: the dedicated visual, then the highlighted record's own facts, or the
/// column's empty caption.
pub(crate) fn show_preview(ui: &mut Ui, preview: Option<&PickerPreview>, empty: &str, lang: Lang) {
    let Some(preview) = preview else {
        ui.add(Label::new(RichText::new(empty).color(theme::text_dim(ui))).wrap());
        return;
    };
    if let Some(visual) = &preview.visual {
        show_visual(ui, visual, lang);
        ui.add_space(6.0);
    }
    if let Some(swatch) = preview.swatch.as_ref().filter(|_| preview.visual.is_none()) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            draw_swatch(ui, swatch);
            let name = ui.add(Label::new(RichText::new(preview.name.clone()).strong()).truncate());
            name.on_hover_text(preview.name.clone());
        });
    } else {
        let name = ui.add(Label::new(RichText::new(preview.name.clone()).strong()).truncate());
        name.on_hover_text(preview.name.clone());
    }
    ui.add_space(6.0);
    for line in &preview.lines {
        ui.add(Label::new(RichText::new(line.caption.clone()).color(theme::text_dim(ui))).wrap());
        ui.add(Label::new(RichText::new(line.value.clone())).wrap());
        ui.add_space(4.0);
    }
    if let Some(note) = &preview.note {
        ui.add_space(4.0);
        ui.add(Label::new(RichText::new(note.clone()).color(theme::text_dim(ui))).wrap());
    }
}

/// Draws the dedicated visual block of a record: a material sample or a hardware model schematic.
fn show_visual(ui: &mut Ui, visual: &PickerVisual, lang: Lang) {
    let width = ui.available_width().max(0.0);
    if width <= 0.0 {
        return;
    }
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, VISUAL_HEIGHT), Sense::hover());
    let radius = egui::CornerRadius::same(theme::RADIUS);
    let painter = ui.painter_at(rect);
    match visual {
        PickerVisual::Material { swatch } => {
            let fill = swatch
                .fill
                .map(|[red, green, blue]| egui::Color32::from_rgb(red, green, blue))
                .unwrap_or_else(|| theme::control(ui));
            painter.rect_filled(rect, radius, fill);
            painter.rect_stroke(rect, radius, Stroke::new(1.0, theme::line(ui)), egui::StrokeKind::Inside);
            if let Some(initial) = &swatch.initial {
                painter.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    initial,
                    egui::FontId::proportional(22.0),
                    theme::text_dim(ui),
                );
            }
        }
        PickerVisual::Hardware { model } => {
            painter.rect_filled(rect, radius, theme::control(ui));
            painter.rect_stroke(rect, radius, Stroke::new(1.0, theme::line(ui)), egui::StrokeKind::Inside);
            match model {
                Some(preview) => draw_model_box(&painter, rect.shrink(10.0), preview.bounds, theme::text_dim(ui)),
                None => {
                    let inner = rect.shrink(6.0);
                    painter.rect_stroke(inner, radius, Stroke::new(1.0, theme::line(ui)), egui::StrokeKind::Inside);
                    let ink = theme::text_dim(ui);
                    let font = egui::TextStyle::Small.resolve(ui.style());
                    let galley = painter.layout(
                        Message::CatalogueNoModel.text(lang).to_owned(),
                        font,
                        ink,
                        inner.width().max(1.0),
                    );
                    let pos = inner.center() - galley.size() * 0.5;
                    painter.galley(pos, galley, ink);
                }
            }
        }
    }
}

/// Draws an isometric box schematic of a linked hardware model scaled to fit `rect`; a model file
/// without recorded bounds is drawn as a unit cube, a truthful placeholder rather than a fake shape.
fn draw_model_box(painter: &egui::Painter, rect: Rect, bounds: Option<Bounds>, ink: egui::Color32) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let raw = bounds.map(|bounds| bounds.size().map(units::Length::millimetres_f64)).unwrap_or([1.0; 3]);
    let largest = raw.iter().copied().filter(|value| value.is_finite() && *value > 0.0).fold(0.0, f64::max);
    let dims =
        if largest > 0.0 { raw.map(|value| if value.is_finite() { value / largest } else { 1.0 }) } else { [1.0; 3] };
    let cos30 = 0.866_025_4_f64;
    let project = |x: f64, z: f64, y: f64| -> (f64, f64) { ((x - z) * cos30, (x + z) * 0.5 - y) };
    let mut projected = [(0.0_f64, 0.0_f64); 8];
    for (index, slot) in projected.iter_mut().enumerate() {
        let x = if index & 1 == 0 { 0.0 } else { dims[0] };
        let y = if index & 2 == 0 { 0.0 } else { dims[1] };
        let z = if index & 4 == 0 { 0.0 } else { dims[2] };
        *slot = project(x, z, y);
    }
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for (x, y) in projected {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    let width = (max_x - min_x).max(1.0e-6);
    let height = (max_y - min_y).max(1.0e-6);
    let scale = (f64::from(rect.width()) / width).min(f64::from(rect.height()) / height);
    let centre = rect.center();
    let map = |(x, y): (f64, f64)| -> egui::Pos2 {
        egui::pos2(
            centre.x + ((x - (min_x + max_x) * 0.5) * scale) as f32,
            centre.y + ((y - (min_y + max_y) * 0.5) * scale) as f32,
        )
    };
    for first in 0..8usize {
        for second in (first + 1)..8usize {
            if (first ^ second).count_ones() != 1 {
                continue;
            }
            painter.line_segment([map(projected[first]), map(projected[second])], Stroke::new(1.0, ink));
        }
    }
}

/// One left-aligned, truncated row button spanning the column, answering its rect and response.
fn plain_row_button(ui: &mut Ui, label: String, selected: bool) -> (Rect, Response) {
    let width = ui.available_width().max(0.0);
    let row = ui.allocate_ui_with_layout(Vec2::new(width, ROW_HEIGHT), Layout::top_down(Align::LEFT), |ui| {
        ui.add(Button::new(RichText::new(label)).selected(selected).truncate().min_size(Vec2::new(width, ROW_HEIGHT)))
    });
    (row.response.rect, row.inner)
}

/// One record row: optional colour chip, then a left-aligned truncated button spanning the rest.
fn record_row_button(ui: &mut Ui, row: &PickerRow, selected: bool) -> (Rect, Response) {
    let width = ui.available_width().max(0.0);
    let label = RichText::new(row.name.clone());
    let allocated = ui.allocate_ui_with_layout(Vec2::new(width, ROW_HEIGHT), Layout::top_down(Align::LEFT), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if let Some(swatch) = &row.swatch {
                draw_swatch(ui, swatch);
            }
            let button_width = ui.available_width().max(0.0);
            ui.allocate_ui_with_layout(Vec2::new(button_width, ROW_HEIGHT), Layout::top_down(Align::LEFT), |ui| {
                ui.add(Button::new(label).selected(selected).truncate().min_size(Vec2::new(button_width, ROW_HEIGHT)))
            })
            .inner
        })
        .inner
    });
    (allocated.response.rect, allocated.inner)
}

/// Draws a 16 pt colour or initial chip for a picker row or preview, with no picture assets.
fn draw_swatch(ui: &mut Ui, swatch: &PickerSwatch) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let fill = swatch
        .fill
        .map(|[red, green, blue]| egui::Color32::from_rgb(red, green, blue))
        .unwrap_or_else(|| theme::control(ui));
    painter.rect_filled(rect, egui::CornerRadius::same(theme::RADIUS), fill);
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(theme::RADIUS),
        Stroke::new(1.0, theme::line(ui)),
        egui::StrokeKind::Inside,
    );
    if let Some(initial) = &swatch.initial {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            initial,
            egui::FontId::proportional(10.0),
            theme::text_dim(ui),
        );
    }
    response
}

/// The colour or initial chip of a decor name: a known decor colour, otherwise the decor's or
/// record name's first alphanumeric letter. No picture assets.
pub(crate) fn decor_swatch(decor: Option<&str>, fallback: &str) -> PickerSwatch {
    if let Some(fill) = decor.and_then(crate::catalogue::decor_colour) {
        return PickerSwatch { fill: Some(fill), initial: None };
    }
    let source = decor.unwrap_or(fallback);
    let initial = source.chars().find(|letter| letter.is_alphanumeric()).map(|letter| {
        let mut upper = letter.to_uppercase();
        upper.next().map_or_else(String::new, |letter| letter.to_string())
    });
    PickerSwatch { fill: None, initial }
}

/// The gap between a caption, its field and a unit, in points.
pub(crate) const FILTER_GAP: f32 = 4.0;
/// The gap between two filter groups on one row, in points.
pub(crate) const FILTER_GROUP_GAP: f32 = 12.0;
/// The width of a compact numeric filter field, in points.
pub(crate) const NUM_FIELD_WIDTH: f32 = 42.0;
/// The width of a sheet-bound filter field, in points.
pub(crate) const SHEET_FIELD_WIDTH: f32 = 48.0;
/// The width of a text filter field, in points.
pub(crate) const TEXT_FIELD_WIDTH: f32 = 84.0;

/// One picker input box: an explicit control fill, hairline border and accent focus ring, so a
/// filter or search field reads as an editable box apart from its caption in both themes.
pub(crate) fn picker_input(ui: &mut Ui, id: egui::Id, value: &mut String, hint: &str, width: f32) -> Response {
    let frame = egui::Frame::new()
        .fill(theme::control(ui))
        .stroke(Stroke::new(1.0, theme::line(ui)))
        .corner_radius(egui::CornerRadius::same(theme::RADIUS))
        .inner_margin(Margin::symmetric(5, 2));
    let floor = if width.is_finite() { width } else { 0.0 };
    let response = ui.add(
        TextEdit::singleline(value)
            .id(id)
            .hint_text(hint.to_owned())
            .desired_width(width)
            .min_size(Vec2::new(floor, ROW_HEIGHT))
            .frame(frame),
    );
    let radius = egui::CornerRadius::same(theme::RADIUS);
    if response.has_focus() {
        ui.painter().rect_stroke(response.rect, radius, Stroke::new(1.5, theme::accent(ui)), egui::StrokeKind::Inside);
    } else if response.hovered() {
        ui.painter().rect_stroke(
            response.rect,
            radius,
            Stroke::new(1.0, theme::text_dim(ui)),
            egui::StrokeKind::Inside,
        );
    }
    response
}

/// One small dim caption or unit beside a filter field; its colour keeps it apart from the box.
pub(crate) fn filter_caption(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text.to_owned()).small().color(theme::text_dim(ui)));
}

/// The width of one small filter caption or unit in the current style, in points.
pub(crate) fn caption_width(ui: &Ui, text: &str) -> f32 {
    let font = egui::TextStyle::Small.resolve(ui.style());
    ui.painter().layout_no_wrap(text.to_owned(), font, theme::text_dim(ui)).size().x
}

/// The width of a filter group whose items have the given widths and are separated by
/// [`FILTER_GAP`], in points.
pub(crate) fn group_width(widths: &[f32]) -> f32 {
    widths.iter().sum::<f32>() + FILTER_GAP * widths.len().saturating_sub(1) as f32
}

/// The width of a min–max range filter group with its caption and unit, in points.
pub(crate) fn range_group_width(ui: &Ui, caption: &str, range: &str, unit: &str) -> f32 {
    group_width(&[
        caption_width(ui, caption),
        NUM_FIELD_WIDTH,
        caption_width(ui, range),
        NUM_FIELD_WIDTH,
        caption_width(ui, unit),
    ])
}

/// The width of a caption, one field and an optional unit, in points.
pub(crate) fn field_group_width(ui: &Ui, caption: &str, field: f32, unit: Option<&str>) -> f32 {
    let mut widths = vec![caption_width(ui, caption), field];
    if let Some(unit) = unit {
        widths.push(caption_width(ui, unit));
    }
    group_width(&widths)
}

/// One caption-and-field group of a filter bar, allocated at `width` so the wrapping bar keeps
/// the whole group on one line and never orphans a caption from its field.
pub(crate) fn filter_group(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui) -> bool) -> bool {
    let mut changed = false;
    ui.allocate_ui_with_layout(Vec2::new(width, ROW_HEIGHT), Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = FILTER_GAP;
        changed = add(ui);
    });
    changed
}

/// The words of the edge-banding configuration.
static BANDING_WORDS: PickerWords = PickerWords {
    id: "banding_picker",
    title: Message::BandingPickerTitle,
    title_for: Message::BandingPickerFor,
    search: Message::BandingPickerSearch,
    all: Message::BandingPickerAll,
    no_match: Message::BandingPickerNoMatch,
    preview_empty: Message::BandingPickerPreview,
    count: Message::BandingPickerCount,
    count_one: Message::BandingPickerCountOne,
};

/// The banding filter bar's view state: thickness and width ranges in millimetres and the decor
/// colour text. It narrows the rows a source already leaves and never reaches the document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BandingFilter {
    /// The smallest thickness in millimetres, empty for no lower bound.
    pub thickness_min: String,
    /// The largest thickness in millimetres, empty for no upper bound.
    pub thickness_max: String,
    /// The smallest width in millimetres, empty for no lower bound.
    pub width_min: String,
    /// The largest width in millimetres, empty for no upper bound.
    pub width_max: String,
    /// The decor name text filter, a case-insensitive substring.
    pub colour: String,
}

impl BandingFilter {
    /// Whether any bound or the colour text is set.
    fn active(&self) -> bool {
        !self.thickness_min.trim().is_empty()
            || !self.thickness_max.trim().is_empty()
            || !self.width_min.trim().is_empty()
            || !self.width_max.trim().is_empty()
            || !self.colour.trim().is_empty()
    }

    /// Resets every band filter to its open value.
    fn clear(&mut self) {
        *self = Self::default();
    }

    /// Whether `band` satisfies every set filter.
    fn matches(&self, band: &catalog::BandingView) -> bool {
        if parse_mm_bound(&self.thickness_min).is_some_and(|min| band.thickness < min) {
            return false;
        }
        if parse_mm_bound(&self.thickness_max).is_some_and(|max| band.thickness > max) {
            return false;
        }
        if parse_mm_bound(&self.width_min).is_some_and(|min| band.width < min) {
            return false;
        }
        if parse_mm_bound(&self.width_max).is_some_and(|max| band.width > max) {
            return false;
        }
        let colour = self.colour.trim().to_lowercase();
        if !colour.is_empty() {
            let Some(actual) = band.color.as_deref() else {
                return false;
            };
            if !actual.to_lowercase().contains(&colour) {
                return false;
            }
        }
        true
    }
}

/// One millimetre filter text as a length, or `None` while it is empty or not yet a number.
fn parse_mm_bound(text: &str) -> Option<Length> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    crate::scrub::parse_millimetres(trimmed).ok().and_then(crate::scrub::millimetres)
}

/// The tool filter bar's view state: diameter and cutting-length ranges in millimetres. It narrows
/// the rows a source already leaves and never reaches the document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ToolFilter {
    /// The smallest cut diameter in millimetres, empty for no lower bound.
    pub diameter_min: String,
    /// The largest cut diameter in millimetres, empty for no upper bound.
    pub diameter_max: String,
    /// The smallest cutting length in millimetres, empty for no lower bound.
    pub cutting_length_min: String,
    /// The largest cutting length in millimetres, empty for no upper bound.
    pub cutting_length_max: String,
}

impl ToolFilter {
    /// Whether any bound is set.
    fn active(&self) -> bool {
        !self.diameter_min.trim().is_empty()
            || !self.diameter_max.trim().is_empty()
            || !self.cutting_length_min.trim().is_empty()
            || !self.cutting_length_max.trim().is_empty()
    }

    /// Resets every tool filter to its open value.
    fn clear(&mut self) {
        *self = Self::default();
    }

    /// Whether `tool` satisfies every set filter.
    fn matches(&self, tool: &ToolView) -> bool {
        let diameter_min = parse_mm_bound(&self.diameter_min);
        let diameter_max = parse_mm_bound(&self.diameter_max);
        if diameter_min.is_some() || diameter_max.is_some() {
            let Some(diameter) = tool.diameter else {
                return false;
            };
            if diameter_min.is_some_and(|min| diameter < min) || diameter_max.is_some_and(|max| diameter > max) {
                return false;
            }
        }
        let length_min = parse_mm_bound(&self.cutting_length_min);
        let length_max = parse_mm_bound(&self.cutting_length_max);
        if length_min.is_some() || length_max.is_some() {
            let Some(length) = tool.cutting_length else {
                return false;
            };
            if length_min.is_some_and(|min| length < min) || length_max.is_some_and(|max| length > max) {
                return false;
            }
        }
        true
    }
}

/// The tool filter bar under the picker title: diameter and cutting length ranges in millimetres,
/// each caption bound to its own explicit fields, plus a clear button while any filter is set.
/// It returns whether any field changed.
fn tool_filter_bar(ui: &mut Ui, filter: &mut ToolFilter, lang: Lang) -> bool {
    let mut changed = false;
    let diameter_label = Message::PropertyDiameter.text(lang);
    let cutting_label = Message::PropertyCuttingLength.text(lang);
    let range_label = Message::MaterialFilterRange.text(lang);
    let unit = Message::MaterialFilterMillimetres.text(lang);
    let any = Message::MaterialFilterAny.text(lang);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = FILTER_GROUP_GAP;
        ui.spacing_mut().item_spacing.y = 6.0;
        let width = range_group_width(ui, diameter_label, range_label, unit);
        changed |= filter_group(ui, width, |ui| {
            filter_caption(ui, diameter_label);
            let mut dirty = picker_input(
                ui,
                egui::Id::unique("tool_filter_diameter_min"),
                &mut filter.diameter_min,
                any,
                NUM_FIELD_WIDTH,
            )
            .changed();
            filter_caption(ui, range_label);
            dirty |= picker_input(
                ui,
                egui::Id::unique("tool_filter_diameter_max"),
                &mut filter.diameter_max,
                any,
                NUM_FIELD_WIDTH,
            )
            .changed();
            filter_caption(ui, unit);
            dirty
        });
        let width = range_group_width(ui, cutting_label, range_label, unit);
        changed |= filter_group(ui, width, |ui| {
            filter_caption(ui, cutting_label);
            let mut dirty = picker_input(
                ui,
                egui::Id::unique("tool_filter_cutting_min"),
                &mut filter.cutting_length_min,
                any,
                NUM_FIELD_WIDTH,
            )
            .changed();
            filter_caption(ui, range_label);
            dirty |= picker_input(
                ui,
                egui::Id::unique("tool_filter_cutting_max"),
                &mut filter.cutting_length_max,
                any,
                NUM_FIELD_WIDTH,
            )
            .changed();
            filter_caption(ui, unit);
            dirty
        });
        if filter.active() && ui.small_button(Message::MaterialFilterClear.text(lang)).clicked() {
            filter.clear();
            changed = true;
        }
    });
    changed
}

/// The banding filter bar under the picker title: thickness and width ranges and the colour
/// text, each caption bound to its own explicit fields, plus a clear button while any filter is
/// set. It returns whether any field changed.
fn banding_filter_bar(ui: &mut Ui, filter: &mut BandingFilter, lang: Lang) -> bool {
    let mut changed = false;
    let thickness_label = Message::PropertyThickness.text(lang);
    let width_label = Message::PropertyWidth.text(lang);
    let colour_label = Message::Colour.text(lang);
    let colour_hint = Message::MaterialFilterColourHint.text(lang);
    let range_label = Message::MaterialFilterRange.text(lang);
    let unit = Message::MaterialFilterMillimetres.text(lang);
    let any = Message::MaterialFilterAny.text(lang);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = FILTER_GROUP_GAP;
        ui.spacing_mut().item_spacing.y = 6.0;
        let width = range_group_width(ui, thickness_label, range_label, unit);
        changed |= filter_group(ui, width, |ui| {
            filter_caption(ui, thickness_label);
            let mut dirty = picker_input(
                ui,
                egui::Id::unique("banding_filter_thickness_min"),
                &mut filter.thickness_min,
                any,
                NUM_FIELD_WIDTH,
            )
            .changed();
            filter_caption(ui, range_label);
            dirty |= picker_input(
                ui,
                egui::Id::unique("banding_filter_thickness_max"),
                &mut filter.thickness_max,
                any,
                NUM_FIELD_WIDTH,
            )
            .changed();
            filter_caption(ui, unit);
            dirty
        });
        let width = range_group_width(ui, width_label, range_label, unit);
        changed |= filter_group(ui, width, |ui| {
            filter_caption(ui, width_label);
            let mut dirty = picker_input(
                ui,
                egui::Id::unique("banding_filter_width_min"),
                &mut filter.width_min,
                any,
                NUM_FIELD_WIDTH,
            )
            .changed();
            filter_caption(ui, range_label);
            dirty |= picker_input(
                ui,
                egui::Id::unique("banding_filter_width_max"),
                &mut filter.width_max,
                any,
                NUM_FIELD_WIDTH,
            )
            .changed();
            filter_caption(ui, unit);
            dirty
        });
        let width = field_group_width(ui, colour_label, TEXT_FIELD_WIDTH, None);
        changed |= filter_group(ui, width, |ui| {
            filter_caption(ui, colour_label);
            picker_input(
                ui,
                egui::Id::unique("banding_filter_colour"),
                &mut filter.colour,
                colour_hint,
                TEXT_FIELD_WIDTH,
            )
            .changed()
        });
        if filter.active() && ui.small_button(Message::MaterialFilterClear.text(lang)).clicked() {
            filter.clear();
            changed = true;
        }
    });
    changed
}

/// The edge-banding configuration: the catalogue's banded, non-sheet records.
#[derive(Clone, Debug)]
pub(crate) struct BandingSource {
    /// An optional property predicate applied after the kind, family and text filters.
    pub predicate: Predicate,
    /// The banding-specific filter bar state.
    pub filters: BandingFilter,
}

impl Default for BandingSource {
    fn default() -> Self {
        Self { predicate: accept_all, filters: BandingFilter::default() }
    }
}

impl BandingSource {
    /// A banding source that also keeps only records satisfying `predicate`.
    #[allow(dead_code)]
    pub(crate) fn with_predicate(predicate: Predicate) -> Self {
        Self { predicate, filters: BandingFilter::default() }
    }

    /// The visible banding rows, in id order.
    pub(crate) fn visible(&self, catalogue: &Catalogue, family: Option<FamilyKey>, query: &str) -> Vec<PickerRow> {
        let needle = query.trim().to_lowercase();
        let banded: Vec<PickerRow> = catalogue
            .bandings()
            .filter(|band| {
                let Some(item) = catalogue.item(band.id) else {
                    return false;
                };
                family.is_none_or(|key| kind_family(item.kind()) == key)
                    && (needle.is_empty() || item.search_text().contains(&needle))
                    && (self.predicate)(catalogue, item)
                    && self.filters.matches(band)
            })
            .map(|band| PickerRow {
                family: catalogue.item(band.id).map(|item| kind_family(item.kind())),
                id: band.id,
                name: band.name,
                swatch: None,
            })
            .collect();
        banded
    }

    /// The preview facts of one edge band, when the catalogue carries it.
    pub(crate) fn preview_one(&self, catalogue: &Catalogue, id: ItemId, lang: Lang) -> Option<PickerPreview> {
        let band = catalogue.banding(id)?;
        let mut lines = Vec::new();
        if let Some(item) = catalogue.item(id)
            && let Some(kind) = catalogue.kinds().get(item.kind())
        {
            lines.push(PickerLine {
                caption: Message::MaterialPickerKind.text(lang).to_owned(),
                value: kind_label(kind.slug().as_str(), kind.label(), lang),
            });
        }
        lines.push(PickerLine {
            caption: Message::PropertyThickness.text(lang).to_owned(),
            value: band.thickness.to_string(),
        });
        lines.push(PickerLine { caption: Message::PropertyWidth.text(lang).to_owned(), value: band.width.to_string() });
        if let Some(color) = &band.color {
            lines.push(PickerLine { caption: Message::Colour.text(lang).to_owned(), value: color.clone() });
        }
        let note = band.temporary.then(|| Message::BandingPickerTemporary.text(lang).to_owned());
        let swatch = decor_swatch(band.color.as_deref(), &band.name);
        Some(PickerPreview {
            name: band.name,
            swatch: Some(swatch.clone()),
            visual: Some(PickerVisual::Material { swatch }),
            lines,
            note,
        })
    }
}

impl PickerSource for BandingSource {
    fn words(&self) -> &'static PickerWords {
        &BANDING_WORDS
    }

    fn families(&self, catalogue: &Catalogue, lang: Lang) -> Vec<PickerFamily> {
        catalogue
            .kinds()
            .iter()
            .filter(|kind| kind.has(Trait::Banded) && !kind.has(Trait::Sheet))
            .map(|kind| PickerFamily {
                key: kind_family(kind.code()),
                label: kind_label(kind.slug().as_str(), kind.label(), lang),
            })
            .collect()
    }

    fn rows(&self, catalogue: &Catalogue, family: Option<FamilyKey>, query: &str) -> Vec<PickerRow> {
        self.visible(catalogue, family, query)
    }

    fn preview(&self, catalogue: &Catalogue, id: ItemId, lang: Lang) -> Option<PickerPreview> {
        self.preview_one(catalogue, id, lang)
    }

    fn filter_bar(&mut self, ui: &mut Ui, lang: Lang) -> Option<bool> {
        Some(banding_filter_bar(ui, &mut self.filters, lang))
    }

    fn has_filters(&self) -> bool {
        self.filters.active()
    }

    fn clear_filters(&mut self) {
        self.filters.clear();
    }
}

/// The family key of one tool class.
pub(crate) fn tool_class_key(class: ToolClass) -> FamilyKey {
    match class {
        ToolClass::Saw => 1,
        ToolClass::Router => 2,
        ToolClass::Drill => 3,
    }
}

/// The localized name of one tool class.
pub(crate) fn tool_class_label(class: ToolClass, lang: Lang) -> String {
    match class {
        ToolClass::Saw => Message::CatalogueTraitSaw.text(lang),
        ToolClass::Router => Message::CatalogueTraitRouter.text(lang),
        ToolClass::Drill => Message::CatalogueTraitDrill.text(lang),
    }
    .to_owned()
}

/// The words of the tool configuration.
static TOOL_WORDS: PickerWords = PickerWords {
    id: "tool_picker",
    title: Message::ToolPickerTitle,
    title_for: Message::ToolPickerFor,
    search: Message::ToolPickerSearch,
    all: Message::ToolPickerAll,
    no_match: Message::ToolPickerNoMatch,
    preview_empty: Message::ToolPickerPreview,
    count: Message::ToolPickerCount,
    count_one: Message::ToolPickerCountOne,
};

/// The cutter configuration: the park's saw blades, router bits and drills, optionally one class.
#[derive(Clone, Debug)]
pub(crate) struct ToolSource {
    /// When set, only tools of this class are offered.
    pub class: Option<ToolClass>,
    /// An optional property predicate applied after the class, family and text filters.
    pub predicate: Predicate,
    /// The diameter and cutting-length bounds a person set in the filter bar.
    pub filters: ToolFilter,
}

impl Default for ToolSource {
    fn default() -> Self {
        Self::all()
    }
}

impl ToolSource {
    /// Every tool the park carries, regardless of class.
    #[allow(dead_code)]
    pub(crate) fn all() -> Self {
        Self { class: None, predicate: accept_all, filters: ToolFilter::default() }
    }

    /// Only tools of `class`.
    pub(crate) fn of_class(class: ToolClass) -> Self {
        Self { class: Some(class), predicate: accept_all, filters: ToolFilter::default() }
    }

    /// The same source narrowed by a property predicate.
    #[allow(dead_code)]
    pub(crate) fn with_predicate(mut self, predicate: Predicate) -> Self {
        self.predicate = predicate;
        self
    }

    /// The visible tool rows, in id order.
    pub(crate) fn visible(&self, catalogue: &Catalogue, family: Option<FamilyKey>, query: &str) -> Vec<PickerRow> {
        let needle = query.trim().to_lowercase();
        catalogue
            .tools()
            .filter(|tool| self.class.is_none_or(|class| class == tool.class))
            .filter(|tool| family.is_none_or(|key| key == tool_class_key(tool.class)))
            .filter(|tool| self.filters.matches(tool))
            .filter(|tool| {
                catalogue.item(tool.id).is_some_and(|item| needle.is_empty() || item.search_text().contains(&needle))
            })
            .filter(|tool| catalogue.item(tool.id).is_some_and(|item| (self.predicate)(catalogue, item)))
            .map(|tool| PickerRow {
                id: tool.id,
                name: tool.name,
                family: Some(tool_class_key(tool.class)),
                swatch: None,
            })
            .collect()
    }

    /// The preview facts of one cutter, when the catalogue carries it as a tool.
    pub(crate) fn preview_one(&self, catalogue: &Catalogue, id: ItemId, lang: Lang) -> Option<PickerPreview> {
        let tool = catalogue.tool(id)?;
        let mut lines = vec![PickerLine {
            caption: Message::MaterialPickerKind.text(lang).to_owned(),
            value: tool_class_label(tool.class, lang),
        }];
        if let Some(kerf) = tool.kerf {
            lines.push(PickerLine { caption: Message::PropertyKerf.text(lang).to_owned(), value: kerf.to_string() });
        }
        if let Some(diameter) = tool.diameter {
            lines.push(PickerLine {
                caption: Message::PropertyDiameter.text(lang).to_owned(),
                value: diameter.to_string(),
            });
        }
        if let Some(length) = tool.cutting_length {
            lines.push(PickerLine {
                caption: Message::PropertyCuttingLength.text(lang).to_owned(),
                value: length.to_string(),
            });
        }
        if let Some(angle) = tool.point_angle {
            lines.push(PickerLine {
                caption: Message::PropertyPointAngle.text(lang).to_owned(),
                value: angle.to_string(),
            });
        }
        Some(PickerPreview { name: tool.name, swatch: None, visual: None, lines, note: None })
    }
}

impl PickerSource for ToolSource {
    fn words(&self) -> &'static PickerWords {
        &TOOL_WORDS
    }

    fn families(&self, _catalogue: &Catalogue, lang: Lang) -> Vec<PickerFamily> {
        ToolClass::ALL
            .into_iter()
            .filter(|class| self.class.is_none_or(|wanted| wanted == *class))
            .map(|class| PickerFamily { key: tool_class_key(class), label: tool_class_label(class, lang) })
            .collect()
    }

    fn rows(&self, catalogue: &Catalogue, family: Option<FamilyKey>, query: &str) -> Vec<PickerRow> {
        self.visible(catalogue, family, query)
    }

    fn preview(&self, catalogue: &Catalogue, id: ItemId, lang: Lang) -> Option<PickerPreview> {
        self.preview_one(catalogue, id, lang)
    }

    fn filter_bar(&mut self, ui: &mut Ui, lang: Lang) -> Option<bool> {
        Some(tool_filter_bar(ui, &mut self.filters, lang))
    }

    fn has_filters(&self) -> bool {
        self.filters.active()
    }

    fn clear_filters(&mut self) {
        self.filters.clear();
    }
}

/// The kind slug a workshop files its fasteners under.
const FASTENER_KIND: &str = "fastener";

/// The words of the fastener configuration.
static FASTENER_WORDS: PickerWords = PickerWords {
    id: "fastener_picker",
    title: Message::FastenerPickerTitle,
    title_for: Message::FastenerPickerFor,
    search: Message::FastenerPickerSearch,
    all: Message::FastenerPickerAll,
    no_match: Message::FastenerPickerNoMatch,
    preview_empty: Message::FastenerPickerPreview,
    count: Message::FastenerPickerCount,
    count_one: Message::FastenerPickerCountOne,
};

/// The fastener configuration: the catalogue's records of the fastener kind.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FastenerSource {
    /// An optional property predicate applied after the kind, family and text filters.
    pub predicate: Predicate,
}

impl Default for FastenerSource {
    fn default() -> Self {
        Self { predicate: accept_all }
    }
}

impl FastenerSource {
    /// A fastener source that also keeps only records satisfying `predicate`.
    #[allow(dead_code)]
    pub(crate) fn with_predicate(predicate: Predicate) -> Self {
        Self { predicate }
    }

    /// The fastener kind the directory declares, when it has one.
    fn kind(catalogue: &Catalogue) -> Option<&Kind> {
        catalogue.kinds().by_slug(FASTENER_KIND)
    }

    /// The visible fastener rows, in name then id order.
    pub(crate) fn visible(&self, catalogue: &Catalogue, family: Option<FamilyKey>, query: &str) -> Vec<PickerRow> {
        let Some(kind) = Self::kind(catalogue) else {
            return Vec::new();
        };
        let needle = query.trim().to_lowercase();
        let key = kind_family(kind.code());
        if family.is_some_and(|wanted| wanted != key) {
            return Vec::new();
        }
        catalogue
            .items_of_kind(kind.code())
            .filter(|item| needle.is_empty() || item.search_text().contains(&needle))
            .filter(|item| (self.predicate)(catalogue, item))
            .map(|item| PickerRow { id: item.id(), name: item.name().to_owned(), family: Some(key), swatch: None })
            .collect()
    }

    /// The preview facts of one fastener record: its kind, its id and every property it carries.
    pub(crate) fn preview_one(&self, catalogue: &Catalogue, id: ItemId, lang: Lang) -> Option<PickerPreview> {
        let item = catalogue.item(id)?;
        let kind = catalogue.kinds().get(item.kind())?;
        if kind.slug().as_str() != FASTENER_KIND {
            return None;
        }
        let mut lines = vec![
            PickerLine {
                caption: Message::MaterialPickerKind.text(lang).to_owned(),
                value: kind_label(kind.slug().as_str(), kind.label(), lang),
            },
            PickerLine { caption: Message::PickerRecordId.text(lang).to_owned(), value: id.to_string() },
        ];
        let model = item.part().map(|part| HardwarePreview { bounds: part.bounds() });
        lines.push(PickerLine {
            caption: Message::PickerModel.text(lang).to_owned(),
            value: match item.part() {
                Some(part) => part.path().as_str().to_owned(),
                None => Message::CatalogueNoModel.text(lang).to_owned(),
            },
        });
        for (code, value) in item.props() {
            let Some(row) = catalogue.properties().get(*code) else {
                continue;
            };
            lines.push(PickerLine {
                caption: crate::catalogue::property_label(row.slug().as_str(), row.label(), lang),
                value: property_value_text(catalogue, value, lang),
            });
        }
        Some(PickerPreview {
            name: item.name().to_owned(),
            swatch: None,
            visual: Some(PickerVisual::Hardware { model }),
            lines,
            note: None,
        })
    }
}

impl PickerSource for FastenerSource {
    fn words(&self) -> &'static PickerWords {
        &FASTENER_WORDS
    }

    fn families(&self, catalogue: &Catalogue, lang: Lang) -> Vec<PickerFamily> {
        Self::kind(catalogue)
            .map(|kind| PickerFamily {
                key: kind_family(kind.code()),
                label: kind_label(kind.slug().as_str(), kind.label(), lang),
            })
            .into_iter()
            .collect()
    }

    fn rows(&self, catalogue: &Catalogue, family: Option<FamilyKey>, query: &str) -> Vec<PickerRow> {
        self.visible(catalogue, family, query)
    }

    fn preview(&self, catalogue: &Catalogue, id: ItemId, lang: Lang) -> Option<PickerPreview> {
        self.preview_one(catalogue, id, lang)
    }
}

/// One property value as the preview reads it, without a second property editor.
pub(crate) fn property_value_text(catalogue: &Catalogue, value: &PropertyValue, lang: Lang) -> String {
    match value {
        PropertyValue::Length(length) => length.to_string(),
        PropertyValue::Number(number) => number.to_string(),
        PropertyValue::Count(count) => count.to_string(),
        PropertyValue::Bool(flag) => {
            if *flag {
                Message::CatalogueYes.text(lang).to_owned()
            } else {
                Message::CatalogueNo.text(lang).to_owned()
            }
        }
        PropertyValue::Money(price) => price.to_string(),
        PropertyValue::Text(text) | PropertyValue::Enum(text) | PropertyValue::Rule(text) => text.clone(),
        PropertyValue::Ref(id) => catalogue.item(*id).map_or_else(|| id.to_string(), |item| item.name().to_owned()),
        PropertyValue::Date(date) => date.iso(),
        PropertyValue::Color(color) => format!("{} {} {}", color.red, color.green, color.blue),
        PropertyValue::Asset(asset) => format!("{} · {}", asset.path(), asset.hash()),
        PropertyValue::Set(values) => {
            values.iter().map(|value| property_value_text(catalogue, value, lang)).collect::<Vec<_>>().join(", ")
        }
    }
}

/// The boards of one family and search text, with an optional property predicate, in directory order.
///
/// This is the board configuration's row query, kept public to `material_picker` so its tests can
/// read the same rows the picker draws.
pub(crate) fn board_rows(
    catalogue: &Catalogue,
    family: Option<KindCode>,
    query: &str,
    predicate: Predicate,
) -> Vec<BoardView> {
    let request = Query { kind: family, text: query.to_owned(), sort: Sort::Kind, ..Query::default() };
    let answer = catalogue.query(&request);
    let mut rows: Vec<BoardView> = answer.ids().iter().filter_map(|id| catalogue.board(*id)).collect();
    let needle = query.trim().to_lowercase();
    for board in catalogue.plain_boards() {
        if let Some(family) = family
            && catalogue.item(board.id).map(NomenclatureItem::kind) != Some(family)
        {
            continue;
        }
        if !needle.is_empty() {
            let matches = catalogue.item(board.id).is_some_and(|item| item.search_text().contains(&needle));
            if !matches {
                continue;
            }
        }
        rows.push(board);
    }
    rows.retain(|board| catalogue.item(board.id).is_some_and(|item| predicate(catalogue, item)));
    rows
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use egui::epaint::Shape;

    fn directory() -> Catalogue {
        catalog::default_catalogue().expect("the starter package")
    }

    fn painted(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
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
        let mut out = Vec::new();
        for clipped in shapes {
            walk(&clipped.shape, &mut out);
        }
        out
    }

    fn screen() -> Rect {
        Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(900.0, 700.0))
    }

    fn key_event(key: Key) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
    }

    fn role_center(output: &egui::FullOutput, role: egui::accesskit::Role, label: &str) -> Option<egui::Pos2> {
        let update = output.platform_output.accesskit_update.as_ref()?;
        update.nodes.iter().find_map(|(_, node)| {
            if node.role() != role || node.label() != Some(label) || node.is_disabled() {
                return None;
            }
            let bounds = node.bounds()?;
            Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
        })
    }

    fn role_disabled(output: &egui::FullOutput, role: egui::accesskit::Role, label: &str) -> bool {
        output.platform_output.accesskit_update.as_ref().is_some_and(|update| {
            update
                .nodes
                .iter()
                .any(|(_, node)| node.role() == role && node.label() == Some(label) && node.is_disabled())
        })
    }

    fn picker_frame(
        picker: &mut ItemPicker,
        source: &mut impl PickerSource,
        context: &Context,
        catalogue: &Catalogue,
        time: f64,
        events: Vec<egui::Event>,
    ) -> (Option<ItemId>, egui::FullOutput) {
        let mut chosen = None;
        let mut output = context.run_ui(
            egui::RawInput { screen_rect: Some(screen()), time: Some(time), events, ..Default::default() },
            |ui| {
                chosen = picker.show(ui.ctx(), catalogue, screen(), source);
            },
        );
        output.textures_delta.clear();
        (chosen, output)
    }

    fn click_picker_at(
        picker: &mut ItemPicker,
        source: &mut impl PickerSource,
        context: &Context,
        catalogue: &Catalogue,
        time: &mut f64,
        at: egui::Pos2,
    ) -> Option<ItemId> {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut chosen = None;
        for event in [egui::Event::PointerMoved(at), button(true), button(false)] {
            *time += 0.04;
            chosen = chosen.or(picker_frame(picker, source, context, catalogue, *time, vec![event]).0);
        }
        *time += 0.04;
        chosen.or(picker_frame(picker, source, context, catalogue, *time, Vec::new()).0)
    }

    #[test]
    fn banding_tool_and_fastener_sources_filter_their_own_kinds() {
        let catalogue = directory();
        let banding = BandingSource::default();
        let banding_families = banding.families(&catalogue, Lang::En);
        assert!(banding_families.iter().any(|family| family.label == "Edge banding"), "{banding_families:?}");
        assert!(!banding_families.iter().any(|family| family.label == "Chipboard"));
        let bands = banding.visible(&catalogue, None, "");
        assert!(!bands.is_empty(), "the starter ships edge banding");
        assert!(bands.iter().all(|row| row.name.to_lowercase().contains("edge")
            || row.name.to_lowercase().contains("band")
            || row.name.contains("мм")));
        let key = banding_families.first().map(|family| family.key).expect("a banding family");
        assert_eq!(banding.visible(&catalogue, Some(key), "").len(), bands.len());
        let preview = banding.preview(&catalogue, bands[0].id, Lang::En).expect("a banding preview");
        assert!(preview.lines.iter().any(|line| line.caption == "Thickness"), "{preview:?}");
        assert!(preview.lines.iter().any(|line| line.caption == "Width"), "{preview:?}");
        assert!(preview.lines.iter().any(|line| line.caption == "Colour"), "{preview:?}");
        assert!(
            matches!(preview.visual, Some(PickerVisual::Material { .. })),
            "a banding preview carries a material sample: {preview:?}"
        );
        assert!(!preview.name.is_empty());

        let tool = ToolSource::all();
        assert_eq!(tool.families(&catalogue, Lang::En).len(), 3);
        let tools = tool.visible(&catalogue, None, "");
        assert!(!tools.is_empty(), "the starter ships tools");
        let routers = ToolSource::of_class(ToolClass::Router);
        let router_rows = routers.visible(&catalogue, None, "");
        assert!(!router_rows.is_empty(), "the starter ships a router bit");
        assert!(router_rows.iter().all(|row| catalogue.tool(row.id).is_some_and(|t| t.class == ToolClass::Router)));
        let tool_preview = routers.preview(&catalogue, router_rows[0].id, Lang::En).expect("a tool preview");
        assert!(tool_preview.lines.iter().any(|line| line.caption == "Diameter"), "{tool_preview:?}");
        assert!(tool_preview.lines.iter().any(|line| line.caption == "Cutting length"), "{tool_preview:?}");

        let fastener = FastenerSource::default();
        let fastener_families = fastener.families(&catalogue, Lang::En);
        assert_eq!(fastener_families.len(), 1, "one fastener kind in the starter");
        let fasteners = fastener.visible(&catalogue, None, "");
        assert!(!fasteners.is_empty(), "the starter ships a fastener");
        assert!(fasteners.iter().any(|row| row.name.to_lowercase().contains("dowel")), "{fasteners:?}");
        let narrowed = fastener.visible(&catalogue, None, "dowel");
        assert!(!narrowed.is_empty(), "the dowel matches its name");
        assert!(narrowed.iter().all(|row| row.name.to_lowercase().contains("dowel")));
        assert!(fastener.visible(&catalogue, None, "nothing").is_empty(), "no match is no row");
        let fastener_preview = fastener.preview(&catalogue, fasteners[0].id, Lang::En).expect("a preview");
        assert!(fastener_preview.lines.iter().any(|line| line.caption == "Record"), "{fastener_preview:?}");
        assert!(
            matches!(fastener_preview.visual, Some(PickerVisual::Hardware { .. })),
            "a fastener preview carries a hardware model visual: {fastener_preview:?}"
        );
    }

    #[test]
    fn a_property_predicate_narrows_any_source() {
        let catalogue = directory();
        fn thick_boards(catalogue: &Catalogue, item: &NomenclatureItem) -> bool {
            catalogue.board(item.id()).is_some_and(|board| board.thickness.millimetres_f64() >= 16.0)
        }
        fn router_diameter(catalogue: &Catalogue, item: &NomenclatureItem) -> bool {
            catalogue.tool(item.id()).is_some_and(|tool| tool.diameter.is_some())
        }
        let board_source = crate::material_picker::BoardSource::with_predicate(thick_boards);
        let boards = board_source.rows(&catalogue, None, "");
        assert!(!boards.is_empty());
        assert!(
            boards
                .iter()
                .all(|row| { catalogue.board(row.id).is_some_and(|board| board.thickness.millimetres_f64() >= 16.0) })
        );
        let plain = crate::material_picker::BoardSource::default().rows(&catalogue, None, "");
        assert!(plain.len() >= boards.len());

        let all_bands = BandingSource::default().visible(&catalogue, None, "");
        let thick_bands = BandingSource::with_predicate(|catalogue, item| {
            catalogue.banding(item.id()).is_some_and(|band| band.thickness.millimetres_f64() >= 2.0)
        })
        .visible(&catalogue, None, "");
        assert!(!thick_bands.is_empty());
        assert!(thick_bands.len() <= all_bands.len());

        let routers =
            ToolSource::of_class(ToolClass::Router).with_predicate(router_diameter).visible(&catalogue, None, "");
        assert!(!routers.is_empty());
        assert!(routers.iter().all(|row| catalogue.tool(row.id).is_some_and(|tool| tool.diameter.is_some())));

        let fastener = FastenerSource::with_predicate(|catalogue, item| {
            catalogue.tool(item.id()).is_none()
                && catalogue.board(item.id()).is_none()
                && catalogue.banding(item.id()).is_none()
        });
        let fasteners = fastener.visible(&catalogue, None, "");
        assert!(!fasteners.is_empty());
        assert!(fasteners.iter().all(|row| catalogue.item(row.id).is_some_and(|item| item.name().contains("Dowel"))));
    }

    #[test]
    fn banding_filters_narrow_by_thickness_width_and_colour() {
        let mm = |value: i64| Length::from_millimetres(value).expect("whole millimetres");
        let catalogue = catalog::Starter::new()
            .banding(101, "Oak ABS edge", "abs", mm(2), mm(22))
            .decor("oak")
            .banding(102, "White PVC edge", "pvc", mm(1), mm(32))
            .decor("white")
            .catalogue()
            .expect("a valid banding package");
        let oak = ItemId::new(1, 101).expect("oak id");
        let white = ItemId::new(1, 102).expect("white id");
        let ids = |source: &BandingSource| -> Vec<ItemId> {
            source.visible(&catalogue, None, "").into_iter().map(|row| row.id).collect()
        };
        let mut source = BandingSource::default();
        assert_eq!(ids(&source), vec![oak, white]);

        source.filters.thickness_min = "2".to_owned();
        assert_eq!(ids(&source), vec![oak], "thickness lower bound keeps the thick band");
        source.filters.clear();
        source.filters.thickness_max = "1".to_owned();
        assert_eq!(ids(&source), vec![white], "thickness upper bound keeps the thin band");
        source.filters.clear();
        source.filters.width_min = "30".to_owned();
        assert_eq!(ids(&source), vec![white], "width lower bound keeps the wide band");
        source.filters.clear();
        source.filters.width_max = "25".to_owned();
        assert_eq!(ids(&source), vec![oak], "width upper bound keeps the narrow band");
        source.filters.clear();
        source.filters.colour = "OAK".to_owned();
        assert_eq!(ids(&source), vec![oak], "the colour text is a case-insensitive decor match");
        source.filters.clear();
        source.filters.colour = "black".to_owned();
        assert!(ids(&source).is_empty(), "a band without the decor is excluded, never kept");
        source.filters.clear();
        source.filters.thickness_min = "not a number".to_owned();
        assert_eq!(ids(&source).len(), 2, "an invalid bound leaves the filter open while typing");
        source.filters.clear();
        assert_eq!(source.visible(&catalogue, None, "white").len(), 1, "the host search still narrows rows");
    }

    #[test]
    fn the_banding_picker_draws_its_filters_and_escape_clears_them_first() {
        let catalogue = directory();
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, Lang::En);
        let mut picker = ItemPicker::default();
        let mut source = BandingSource::default();
        source.filters.colour = "white".to_owned();
        picker.open(None);
        let mut chosen = None;
        let mut warm = context.run_ui(egui::RawInput { screen_rect: Some(screen()), ..Default::default() }, |ui| {
            chosen = picker.show(ui.ctx(), &catalogue, screen(), &mut source);
        });
        warm.textures_delta.clear();
        let mut opened = context.run_ui(egui::RawInput { screen_rect: Some(screen()), ..Default::default() }, |ui| {
            chosen = picker.show(ui.ctx(), &catalogue, screen(), &mut source);
        });
        opened.textures_delta.clear();
        assert!(chosen.is_none());
        let rows = picker.rows().to_vec();
        assert_eq!(rows.len(), 1, "the colour filter narrows the banding rows: {rows:?}");
        assert_eq!(rows[0].id, ItemId::new(1, 102).expect("white band id"));
        let texts = painted(&opened.shapes);
        assert!(texts.iter().any(|text| text == "White ABS edge"), "{texts:?}");
        assert!(!texts.iter().any(|text| text == "Oak ABS edge"), "the filtered row is hidden: {texts:?}");
        assert!(texts.iter().any(|text| text == Message::MaterialFilterClear.text(Lang::En)), "{texts:?}");

        // Escape clears the active band filter first and keeps the browser open.
        let mut reset = context.run_ui(
            egui::RawInput { screen_rect: Some(screen()), events: vec![key_event(Key::Escape)], ..Default::default() },
            |ui| {
                chosen = picker.show(ui.ctx(), &catalogue, screen(), &mut source);
            },
        );
        reset.textures_delta.clear();
        assert!(picker.is_open(), "the first Escape only clears the filter");
        assert!(!source.has_filters(), "the band filter was cleared");
        assert!(picker.rows().len() >= 2, "the unfiltered rows are back: {:?}", picker.rows());
        assert!(chosen.is_none());
        let mut closed = context.run_ui(
            egui::RawInput { screen_rect: Some(screen()), events: vec![key_event(Key::Escape)], ..Default::default() },
            |ui| {
                chosen = picker.show(ui.ctx(), &catalogue, screen(), &mut source);
            },
        );
        closed.textures_delta.clear();
        assert!(!picker.is_open(), "the second Escape closes without a write");
        assert!(chosen.is_none());
    }

    #[test]
    fn the_shared_host_draws_one_middle_area_and_enter_picks_preview_or_first_row() {
        let catalogue = directory();
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, Lang::En);
        let mut picker = ItemPicker::default();
        let mut source = ToolSource::all();
        picker.open(None);

        let mut chosen = None;
        let mut first = context.run_ui(egui::RawInput { screen_rect: Some(screen()), ..Default::default() }, |ui| {
            chosen = picker.show(ui.ctx(), &catalogue, screen(), &mut source);
        });
        first.textures_delta.clear();
        assert!(picker.rect().is_some(), "the shared host drew a rectangle");
        let middle: Vec<_> = context.memory(|memory| {
            memory.areas().visible_layer_ids().into_iter().filter(|layer| layer.order == Order::Middle).collect()
        });
        assert_eq!(middle.len(), 1, "exactly one Order::Middle host is drawn: {middle:?}");
        assert!(chosen.is_none());
        let mut settle = context.run_ui(egui::RawInput { screen_rect: Some(screen()), ..Default::default() }, |ui| {
            chosen = picker.show(ui.ctx(), &catalogue, screen(), &mut source);
        });
        settle.textures_delta.clear();

        // Typing narrows the rows; Enter takes the first visible row when nothing is highlighted.
        let mut typed = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen()),
                events: vec![egui::Event::Text("straight".to_owned())],
                ..Default::default()
            },
            |ui| {
                chosen = picker.show(ui.ctx(), &catalogue, screen(), &mut source);
            },
        );
        typed.textures_delta.clear();
        assert_eq!(picker.query, "straight", "the search field received the text");
        let rows = painted(&typed.shapes);
        assert!(
            rows.iter()
                .filter(|text| text.as_str() == "6 mm straight bit" || text.as_str() == "3 mm straight bit")
                .count()
                >= 2,
            "the filtered rows are drawn: {rows:?}"
        );
        let before = picker.rows.clone();
        assert_eq!(before.len(), 2, "only the matching router bits remain: {before:?}");
        let mut entered = context.run_ui(
            egui::RawInput { screen_rect: Some(screen()), events: vec![key_event(Key::Enter)], ..Default::default() },
            |ui| {
                chosen = picker.show(ui.ctx(), &catalogue, screen(), &mut source);
            },
        );
        entered.textures_delta.clear();
        assert_eq!(chosen, before.first().map(|row| row.id), "Enter selects the first row");
        assert!(!picker.is_open(), "a selection closes the picker");
    }

    #[test]
    fn enter_prefers_the_highlighted_preview_over_the_first_row() {
        let catalogue = directory();
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, Lang::En);
        let mut source = ToolSource::of_class(ToolClass::Router);
        let current = catalogue
            .tools()
            .find(|tool| tool.class == ToolClass::Router && tool.name.contains("3 mm"))
            .map(|tool| tool.id)
            .expect("the 3 mm router bit");
        let rows = source.visible(&catalogue, None, "");
        let first = rows.first().map(|row| row.id).expect("router rows");
        assert_ne!(first, current, "the preview is not the first row");
        let mut picker = ItemPicker::default();
        picker.open(Some(current));
        let mut chosen = None;
        for events in [vec![], vec![], vec![key_event(Key::Enter)]] {
            let mut output =
                context.run_ui(egui::RawInput { screen_rect: Some(screen()), events, ..Default::default() }, |ui| {
                    chosen = picker.show(ui.ctx(), &catalogue, screen(), &mut source);
                });
            output.textures_delta.clear();
        }
        assert_eq!(chosen, Some(current), "Enter takes the highlighted preview row");
        assert!(!picker.is_open(), "a selection closes the picker");
    }

    #[test]
    fn escape_clears_the_filter_then_closes_and_returns_no_choice() {
        let catalogue = directory();
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, Lang::En);
        let mut picker = ItemPicker::default();
        let mut source = BandingSource::default();
        picker.open(None);
        let mut chosen = None;
        let mut first = context.run_ui(egui::RawInput { screen_rect: Some(screen()), ..Default::default() }, |ui| {
            chosen = picker.show(ui.ctx(), &catalogue, screen(), &mut source);
        });
        first.textures_delta.clear();
        let mut typed = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen()),
                events: vec![egui::Event::Text("abs".to_owned())],
                ..Default::default()
            },
            |ui| {
                chosen = picker.show(ui.ctx(), &catalogue, screen(), &mut source);
            },
        );
        typed.textures_delta.clear();
        assert!(!picker.query.trim().is_empty(), "the query is live");
        let mut reset = context.run_ui(
            egui::RawInput { screen_rect: Some(screen()), events: vec![key_event(Key::Escape)], ..Default::default() },
            |ui| {
                chosen = picker.show(ui.ctx(), &catalogue, screen(), &mut source);
            },
        );
        reset.textures_delta.clear();
        assert!(picker.is_open(), "the first Escape clears the filter and keeps the browser up");
        assert!(picker.query.trim().is_empty(), "the query was cleared");
        assert!(picker.family.is_none(), "the family was cleared");
        assert!(chosen.is_none());
        let mut closed = context.run_ui(
            egui::RawInput { screen_rect: Some(screen()), events: vec![key_event(Key::Escape)], ..Default::default() },
            |ui| {
                chosen = picker.show(ui.ctx(), &catalogue, screen(), &mut source);
            },
        );
        closed.textures_delta.clear();
        assert!(!picker.is_open(), "the second Escape closes the browser");
        assert!(chosen.is_none(), "Escape chooses nothing");
        assert!(picker.rect().is_none());
    }
    #[test]
    fn tool_filters_narrow_by_diameter_and_cutting_length() {
        let catalogue = directory();
        let six = ItemId::new(1, 202).expect("the 6 mm bit");
        let three = ItemId::new(1, 203).expect("the 3 mm bit");
        let ids = |source: &ToolSource| -> Vec<ItemId> {
            source.visible(&catalogue, None, "").into_iter().map(|row| row.id).collect()
        };
        let mut source = ToolSource::of_class(ToolClass::Router);
        assert_eq!(ids(&source), vec![six, three], "the router configuration offers the two straight bits");
        source.filters.diameter_min = "4".to_owned();
        assert_eq!(ids(&source), vec![six], "diameter lower bound keeps the wider bit");
        source.filters.clear();
        source.filters.diameter_max = "4".to_owned();
        assert_eq!(ids(&source), vec![three], "diameter upper bound keeps the narrower bit");
        source.filters.clear();
        source.filters.cutting_length_min = "15".to_owned();
        assert_eq!(ids(&source), vec![six], "cutting-length lower bound keeps the longer bit");
        source.filters.clear();
        source.filters.cutting_length_max = "15".to_owned();
        assert_eq!(ids(&source), vec![three], "cutting-length upper bound keeps the shorter bit");
        source.filters.clear();
        source.filters.diameter_min = "2".to_owned();
        source.filters.diameter_max = "5".to_owned();
        source.filters.cutting_length_min = "10".to_owned();
        source.filters.cutting_length_max = "15".to_owned();
        assert_eq!(ids(&source), vec![three], "all four bounds combine");
        source.filters.clear();
        source.filters.diameter_min = "not a number".to_owned();
        assert_eq!(ids(&source).len(), 2, "an invalid bound leaves the filter open while typing");
        source.filters.clear();
        assert_eq!(source.visible(&catalogue, None, "6 mm").len(), 1, "the host search still narrows rows");

        let preview = source.preview(&catalogue, six, Lang::En).expect("a router preview");
        assert!(preview.lines.iter().any(|line| line.caption == "Kind" && line.value == "Router bit"), "{preview:?}");
        assert!(preview.lines.iter().any(|line| line.caption == "Diameter" && line.value == "6 mm"), "{preview:?}");
        assert!(
            preview.lines.iter().any(|line| line.caption == "Cutting length" && line.value == "18 mm"),
            "{preview:?}"
        );
    }

    #[test]
    fn the_tool_picker_draws_its_filters_and_escape_clears_them_first() {
        let catalogue = directory();
        let six = ItemId::new(1, 202).expect("the 6 mm bit");
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, Lang::En);
        let mut picker = ItemPicker::default();
        let mut source = ToolSource::of_class(ToolClass::Router);
        source.filters.diameter_min = "4".to_owned();
        picker.open(None);
        let mut chosen = None;
        let mut warm = context.run_ui(egui::RawInput { screen_rect: Some(screen()), ..Default::default() }, |ui| {
            chosen = picker.show(ui.ctx(), &catalogue, screen(), &mut source);
        });
        warm.textures_delta.clear();
        let mut opened = context.run_ui(egui::RawInput { screen_rect: Some(screen()), ..Default::default() }, |ui| {
            chosen = picker.show(ui.ctx(), &catalogue, screen(), &mut source);
        });
        opened.textures_delta.clear();
        assert!(chosen.is_none());
        let rows = picker.rows().to_vec();
        assert_eq!(rows.len(), 1, "the diameter filter narrows the router rows: {rows:?}");
        assert_eq!(rows[0].id, six);
        let texts = painted(&opened.shapes);
        assert!(texts.iter().any(|text| text == "6 mm straight bit"), "{texts:?}");
        assert!(!texts.iter().any(|text| text == "3 mm straight bit"), "the filtered row is hidden: {texts:?}");
        assert!(texts.iter().any(|text| text == "Diameter"), "the tool filter bar is labelled: {texts:?}");
        assert!(
            texts.iter().any(|text| text == Message::MaterialFilterClear.text(Lang::En)),
            "Clear is shown while a tool filter is set: {texts:?}"
        );

        // Escape clears the active tool filter first and keeps the browser open.
        let mut reset = context.run_ui(
            egui::RawInput { screen_rect: Some(screen()), events: vec![key_event(Key::Escape)], ..Default::default() },
            |ui| {
                chosen = picker.show(ui.ctx(), &catalogue, screen(), &mut source);
            },
        );
        reset.textures_delta.clear();
        assert!(picker.is_open(), "the first Escape only clears the tool filter");
        assert!(!source.has_filters(), "the tool filter was cleared");
        assert_eq!(picker.rows().len(), 2, "the unfiltered router rows are back: {:?}", picker.rows());
        assert!(chosen.is_none());
        let mut closed = context.run_ui(
            egui::RawInput { screen_rect: Some(screen()), events: vec![key_event(Key::Escape)], ..Default::default() },
            |ui| {
                chosen = picker.show(ui.ctx(), &catalogue, screen(), &mut source);
            },
        );
        closed.textures_delta.clear();
        assert!(!picker.is_open(), "the second Escape closes without a write");
        assert!(chosen.is_none());
    }

    #[test]
    fn selecting_a_long_named_row_never_changes_the_picker_width() {
        let mm = |value: i64| Length::from_millimetres(value).expect("whole millimetres");
        let long = format!("Oak veneered chipboard with very long workshop name {}", "supercalifragilistic ".repeat(3));
        assert!(long.chars().count() <= 120, "the catalogue name limit");
        let catalogue = catalog::Starter::new()
            .board("chipboard", 1, "Oak", "chipboard", mm(18))
            .decor("oak")
            .in_sheet((mm(2800), mm(2070)))
            .board("chipboard", 2, &long, "chipboard", mm(18))
            .decor("oak")
            .in_sheet((mm(2800), mm(2070)))
            .catalogue()
            .expect("a valid sample catalogue");
        let mut source = crate::material_picker::BoardSource::default();
        let rows = source.rows(&catalogue, None, "");
        assert_eq!(rows.len(), 2, "two boards are offered: {rows:?}");
        let short = rows.iter().find(|row| row.name == "Oak").map(|row| row.id).expect("the short board");
        let long_id = rows.iter().find(|row| row.name == long).map(|row| row.id).expect("the long board");
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, Lang::En);
        let mut picker = ItemPicker::default();
        picker.open(Some(short));
        picker.set_target(Some(long.clone()));
        let mut frame = |picker: &mut ItemPicker, events: Vec<egui::Event>| -> Rect {
            let mut chosen = None;
            let mut output =
                context.run_ui(egui::RawInput { screen_rect: Some(screen()), events, ..Default::default() }, |ui| {
                    chosen = picker.show(ui.ctx(), &catalogue, screen(), &mut source);
                });
            output.textures_delta.clear();
            assert!(chosen.is_none(), "moving the preview chooses nothing");
            picker.rect().expect("the picker drew a rectangle")
        };
        let _ = frame(&mut picker, vec![]);
        let before = frame(&mut picker, vec![]);
        assert_eq!(
            (before.width(), before.height()),
            (DEFAULT_WIDTH, DEFAULT_HEIGHT),
            "the picker opens at its stored size: {before:?}"
        );
        assert_eq!(picker.preview, Some(short), "the current board previews first");
        let moved = frame(&mut picker, vec![key_event(Key::ArrowDown)]);
        assert_eq!(picker.preview, Some(long_id), "the arrow moves the preview to the long-named board");
        assert_eq!(
            moved.width(),
            before.width(),
            "a long preview name must not widen the picker: before {before:?}, after {moved:?}"
        );
        assert_eq!(moved.height(), before.height(), "nor change its height: before {before:?}, after {moved:?}");
    }

    fn painted_text_rects(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
        fn walk(shape: &Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                Shape::Text(text) => {
                    let rect = Rect::from_min_size(text.pos, text.galley.size());
                    out.push((text.galley.text().to_owned(), rect));
                }
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for clipped in shapes {
            walk(&clipped.shape, &mut out);
        }
        out
    }

    fn long_board_catalogue() -> Catalogue {
        let mm = |value: i64| Length::from_millimetres(value).expect("whole millimetres");
        let long = format!("Oak veneered chipboard with very long workshop name {}", "supercalifragilistic ".repeat(3));
        catalog::Starter::new()
            .board("chipboard", 1, "Oak", "chipboard", mm(18))
            .decor("oak")
            .in_sheet((mm(2800), mm(2070)))
            .board("chipboard", 2, &long, "chipboard", mm(18))
            .decor("oak")
            .in_sheet((mm(2800), mm(2070)))
            .catalogue()
            .expect("a valid sample catalogue")
    }

    fn pointer_button(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
    }

    #[test]
    fn dragging_the_resize_grip_resizes_within_bounds_and_reflows() {
        let catalogue = long_board_catalogue();
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, Lang::En);
        let scene = screen();
        let mut source = crate::material_picker::BoardSource::default();
        let rows = source.rows(&catalogue, None, "");
        let current = rows.first().map(|row| row.id).expect("a board");
        let mut picker = ItemPicker::default();
        picker.open(Some(current));
        let mut draw = |picker: &mut ItemPicker, events: Vec<egui::Event>| -> (Rect, Vec<(String, Rect)>) {
            let mut chosen = None;
            let mut output =
                context.run_ui(egui::RawInput { screen_rect: Some(scene), events, ..Default::default() }, |ui| {
                    chosen = picker.show(ui.ctx(), &catalogue, scene, &mut source);
                });
            output.textures_delta.clear();
            assert!(chosen.is_none(), "resizing chooses nothing");
            (picker.rect().expect("the picker drew a rectangle"), painted_text_rects(&output.shapes))
        };
        let _ = draw(&mut picker, vec![]);
        let (before, _) = draw(&mut picker, vec![]);
        assert_eq!((before.width(), before.height()), (DEFAULT_WIDTH, DEFAULT_HEIGHT));
        let grip = before.max - Vec2::splat(20.0);
        let _ = draw(&mut picker, vec![egui::Event::PointerMoved(grip)]);
        let _ = draw(&mut picker, vec![pointer_button(grip, true)]);
        let moved = grip + Vec2::new(60.0, 40.0);
        let _ = draw(&mut picker, vec![egui::Event::PointerMoved(moved)]);
        let _ = draw(&mut picker, vec![pointer_button(moved, false)]);
        let (grown, _) = draw(&mut picker, vec![]);
        assert!(
            (grown.width() - (before.width() + 60.0)).abs() <= 1.0,
            "the width follows the grip drag: {before:?} -> {grown:?}"
        );
        assert!(
            (grown.height() - (before.height() + 40.0)).abs() <= 1.0,
            "the height follows the grip drag: {before:?} -> {grown:?}"
        );
        assert!(
            (grown.min.x - before.min.x).abs() <= 0.5 && (grown.min.y - before.min.y).abs() <= 0.5,
            "the top-left corner stays put while the grip resizes: {before:?} -> {grown:?}"
        );

        // Drag far past the minimum: the window stops at its own bounds.
        let grip = grown.max - Vec2::splat(20.0);
        let _ = draw(&mut picker, vec![egui::Event::PointerMoved(grip)]);
        let _ = draw(&mut picker, vec![pointer_button(grip, true)]);
        let _ = draw(&mut picker, vec![egui::Event::PointerMoved(egui::pos2(1.0, 1.0))]);
        let _ = draw(&mut picker, vec![pointer_button(egui::pos2(1.0, 1.0), false)]);
        let (small, _) = draw(&mut picker, vec![]);
        assert_eq!((small.width(), small.height()), (MIN_WIDTH, MIN_HEIGHT), "the minimum size holds: {small:?}");

        // The narrow layout keeps every column and every text row inside the window.
        let (small, texts) = draw(&mut picker, vec![]);
        for word in ["All materials", "Thickness", "Kind", "Oak"] {
            assert!(
                texts.iter().any(|(text, rect)| text == word && small.contains_rect(*rect)),
                "`{word}` is drawn inside the narrow picker: {texts:?}"
            );
        }
        for (text, rect) in &texts {
            assert!(
                rect.min.x >= small.min.x - 0.5 && rect.max.x <= small.max.x + 0.5,
                "`{text}` stays inside the window horizontally: {rect:?} in {small:?}"
            );
        }

        // Drag far past the maximum: the window fills the scene less its margin.
        let grip = small.max - Vec2::splat(20.0);
        let far = egui::pos2(scene.max.x + 400.0, scene.max.y + 400.0);
        let _ = draw(&mut picker, vec![egui::Event::PointerMoved(grip)]);
        let _ = draw(&mut picker, vec![pointer_button(grip, true)]);
        let _ = draw(&mut picker, vec![egui::Event::PointerMoved(far)]);
        let _ = draw(&mut picker, vec![pointer_button(far, false)]);
        let (large, texts) = draw(&mut picker, vec![]);
        assert_eq!(
            (large.width(), large.height()),
            (scene.width() - 2.0 * EDGE_MARGIN, scene.height() - 2.0 * EDGE_MARGIN),
            "the maximum fills the scene with its margin: {large:?}"
        );
        assert!(scene.contains_rect(large), "the resized window stays inside the scene: {large:?} in {scene:?}");
        for (text, rect) in &texts {
            assert!(
                rect.min.x >= large.min.x - 0.5 && rect.max.x <= large.max.x + 0.5,
                "`{text}` stays inside the enlarged window horizontally: {rect:?} in {large:?}"
            );
        }
    }

    #[test]
    fn picker_text_is_left_aligned_in_both_themes() {
        let catalogue = long_board_catalogue();
        for preference in [egui::ThemePreference::Dark, egui::ThemePreference::Light] {
            let context = egui::Context::default();
            crate::theme::install(&context);
            context.set_theme(preference);
            crate::set_language(&context, Lang::En);
            let scene = screen();
            let mut source = crate::material_picker::BoardSource::default();
            let rows = source.rows(&catalogue, None, "");
            let mut picker = ItemPicker::default();
            picker.open(Some(rows[0].id));
            let mut frame = |picker: &mut ItemPicker| -> Vec<(String, Rect)> {
                let mut output =
                    context.run_ui(egui::RawInput { screen_rect: Some(scene), ..Default::default() }, |ui| {
                        let _ = picker.show(ui.ctx(), &catalogue, scene, &mut source);
                    });
                output.textures_delta.clear();
                painted_text_rects(&output.shapes)
            };
            let _ = frame(&mut picker);
            let texts = frame(&mut picker);
            let rect_of = |word: &str| -> Rect {
                texts
                    .iter()
                    .find(|(text, _)| text == word)
                    .map(|(_, rect)| *rect)
                    .unwrap_or_else(|| panic!("`{word}` is drawn in {preference:?}: {texts:?}"))
            };
            let oak = rect_of("Oak");
            let long_row = texts
                .iter()
                .find(|(text, _)| text.starts_with("Oak veneered chipboard with very long"))
                .map(|(_, rect)| *rect)
                .expect("the long row draws its name");
            assert!(
                (oak.min.x - long_row.min.x).abs() <= 0.75,
                "every row name starts at one left edge in {preference:?}: {:?} vs {:?}",
                oak.min,
                long_row.min
            );
            let kind = rect_of("Kind");
            let preview = |word: &str| -> Option<Rect> {
                texts
                    .iter()
                    .filter(|(text, _)| text == word)
                    .map(|(_, rect)| *rect)
                    .find(|rect| (rect.min.x - kind.min.x).abs() <= 0.75)
            };
            let name = texts
                .iter()
                .filter(|(text, _)| text == "Oak")
                .map(|(_, rect)| *rect)
                .find(|rect| rect.min.x >= kind.min.x - 0.75)
                .expect("the preview names the highlighted board");
            let value = preview("Chipboard").expect("the preview value sits beside its caption");
            assert!(
                (kind.min.x - value.min.x).abs() <= 0.75,
                "preview captions and values share one left edge in {preference:?}: {:?} {:?}",
                kind.min,
                value.min
            );
            assert!(
                (name.min.x - kind.min.x).abs() <= 0.75,
                "the preview name shares the preview column's left edge in {preference:?}: {:?} vs {:?}",
                name.min,
                kind.min
            );
            let picker_rect = picker.rect().expect("the picker rect");
            let left = picker_rect.min.x + MARGIN + FRAME_STROKE;
            let thickness = rect_of("Thickness");
            assert!(
                (thickness.min.x - left).abs() <= 1.0,
                "the filter bar's labels start at the left margin in {preference:?}: {:?} vs {left}",
                thickness.min
            );
        }
    }

    fn source_picker_rect<S: PickerSource>(
        catalogue: &Catalogue,
        source: &mut S,
        lang: Lang,
    ) -> (Rect, Vec<(String, Rect)>) {
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, lang);
        let scene = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(900.0, 700.0));
        let mut picker = ItemPicker::default();
        picker.open(None);
        let mut frame = || -> (Rect, Vec<(String, Rect)>) {
            let mut output = context.run_ui(egui::RawInput { screen_rect: Some(scene), ..Default::default() }, |ui| {
                let _ = picker.show(ui.ctx(), catalogue, scene, source);
            });
            output.textures_delta.clear();
            (picker.rect().expect("the picker drew a rectangle"), painted_text_rects(&output.shapes))
        };
        let _ = frame();
        frame()
    }

    #[test]
    fn every_picker_source_keeps_the_fixed_window_and_its_text_inside() {
        let catalogue = directory();
        for lang in [Lang::En, Lang::Ru] {
            let mut board = crate::material_picker::BoardSource::default();
            let (rect, texts) = source_picker_rect(&catalogue, &mut board, lang);
            assert_eq!((rect.width(), rect.height()), (DEFAULT_WIDTH, DEFAULT_HEIGHT), "board picker in {lang:?}");
            for (text, text_rect) in &texts {
                assert!(
                    text_rect.min.x >= rect.min.x - 0.5 && text_rect.max.x <= rect.max.x + 0.5,
                    "board text `{text}` stays inside in {lang:?}: {text_rect:?} in {rect:?}"
                );
            }
            let mut banding = BandingSource::default();
            let (rect, texts) = source_picker_rect(&catalogue, &mut banding, lang);
            assert_eq!((rect.width(), rect.height()), (DEFAULT_WIDTH, DEFAULT_HEIGHT), "banding picker in {lang:?}");
            assert!(texts.iter().any(|(text, _)| text.contains("edge") || text.contains("кром")), "{texts:?}");
            for (text, text_rect) in &texts {
                assert!(
                    text_rect.min.x >= rect.min.x - 0.5 && text_rect.max.x <= rect.max.x + 0.5,
                    "banding text `{text}` stays inside in {lang:?}: {text_rect:?} in {rect:?}"
                );
            }
            let mut cutter = ToolSource::of_class(ToolClass::Router);
            let (rect, texts) = source_picker_rect(&catalogue, &mut cutter, lang);
            assert_eq!((rect.width(), rect.height()), (DEFAULT_WIDTH, DEFAULT_HEIGHT), "cutter picker in {lang:?}");
            assert!(texts.iter().any(|(text, _)| text.contains("straight") || text.contains("мм")));
            for (text, text_rect) in &texts {
                assert!(
                    text_rect.min.x >= rect.min.x - 0.5 && text_rect.max.x <= rect.max.x + 0.5,
                    "cutter text `{text}` stays inside in {lang:?}: {text_rect:?} in {rect:?}"
                );
            }
            let mut fastener = FastenerSource::default();
            let (rect, texts) = source_picker_rect(&catalogue, &mut fastener, lang);
            assert_eq!((rect.width(), rect.height()), (DEFAULT_WIDTH, DEFAULT_HEIGHT), "fastener picker in {lang:?}");
            assert!(texts.iter().any(|(text, _)| text.to_lowercase().contains("dowel")));
            for (text, text_rect) in &texts {
                assert!(
                    text_rect.min.x >= rect.min.x - 0.5 && text_rect.max.x <= rect.max.x + 0.5,
                    "fastener text `{text}` stays inside in {lang:?}: {text_rect:?} in {rect:?}"
                );
            }
        }
    }

    #[test]
    fn the_narrowest_window_with_the_long_filter_bar_stays_inside_its_bounds() {
        let catalogue = long_board_catalogue();
        for (lang, preference) in [(Lang::Ru, egui::ThemePreference::Light), (Lang::En, egui::ThemePreference::Dark)] {
            let context = egui::Context::default();
            crate::theme::install(&context);
            context.set_theme(preference);
            crate::set_language(&context, lang);
            let scene = screen();
            let mut source = crate::material_picker::BoardSource::default();
            let mut picker = ItemPicker::default();
            picker.open(None);
            picker.size = Vec2::new(MIN_WIDTH, MIN_HEIGHT);
            let mut frame = || -> (Rect, Vec<(String, Rect)>) {
                let mut output =
                    context.run_ui(egui::RawInput { screen_rect: Some(scene), ..Default::default() }, |ui| {
                        let _ = picker.show(ui.ctx(), &catalogue, scene, &mut source);
                    });
                output.textures_delta.clear();
                (picker.rect().expect("the picker drew a rectangle"), painted_text_rects(&output.shapes))
            };
            let _ = frame();
            let (rect, texts) = frame();
            assert_eq!(
                (rect.width(), rect.height()),
                (MIN_WIDTH, MIN_HEIGHT),
                "the narrowest window keeps its exact size in {lang:?}/{preference:?}: {rect:?}"
            );
            for (text, text_rect) in &texts {
                assert!(
                    text_rect.min.x >= rect.min.x - 0.5 && text_rect.max.x <= rect.max.x + 0.5,
                    "narrow text `{text}` stays inside in {lang:?}: {text_rect:?} in {rect:?}"
                );
            }
        }
    }

    fn painted_boxes(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Rect, egui::Color32, Stroke)> {
        fn walk(shape: &Shape, out: &mut Vec<(Rect, egui::Color32, Stroke)>) {
            match shape {
                Shape::Rect(rect) => out.push((rect.rect, rect.fill, rect.stroke)),
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for clipped in shapes {
            walk(&clipped.shape, &mut out);
        }
        out
    }

    #[test]
    fn picker_inputs_draw_visible_boxes_and_accent_focus_rings_in_both_themes() {
        for preference in [egui::ThemePreference::Dark, egui::ThemePreference::Light] {
            let context = egui::Context::default();
            crate::theme::install(&context);
            context.set_theme(preference);
            context.all_styles_mut(|style| style.animation_time = 0.0);
            let id = egui::Id::unique("test_picker_input_box");
            let mut value = String::new();
            type Colors = (egui::Color32, egui::Color32, egui::Color32);
            let frame = |context: &egui::Context,
                         value: &mut String|
             -> (Rect, Vec<(Rect, egui::Color32, Stroke)>, Colors) {
                let mut field = Rect::NOTHING;
                let mut colors = (egui::Color32::TRANSPARENT, egui::Color32::TRANSPARENT, egui::Color32::TRANSPARENT);
                let mut output = context.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(320.0, 200.0))),
                        ..Default::default()
                    },
                    |ui| {
                        colors = (theme::control(ui), theme::line(ui), theme::accent(ui));
                        let response = picker_input(ui, id, value, "Any", 60.0);
                        field = response.rect;
                    },
                );
                output.textures_delta.clear();
                (field, painted_boxes(&output.shapes), colors)
            };
            let (field, boxes, (control, line, accent)) = frame(&context, &mut value);
            assert!(
                boxes.iter().any(|(rect, fill, stroke)| *rect == field
                    && *fill == control
                    && stroke.width >= 1.0
                    && stroke.color == line),
                "the rest field paints a control-filled bordered box in {preference:?}: {boxes:?}"
            );
            assert!(
                !boxes.iter().any(|(rect, _, stroke)| *rect == field && stroke.color == accent),
                "an unfocused field has no accent ring in {preference:?}"
            );
            context.memory_mut(|memory| memory.request_focus(id));
            let (field, boxes, _) = frame(&context, &mut value);
            assert!(
                boxes.iter().any(|(rect, fill, stroke)| *rect == field
                    && *fill == control
                    && stroke.width >= 1.0
                    && stroke.color == line),
                "the focused field keeps its control box in {preference:?}: {boxes:?}"
            );
            assert!(
                boxes.iter().any(|(rect, _, stroke)| *rect == field && stroke.width >= 1.4 && stroke.color == accent),
                "the focused field paints an accent ring in {preference:?}: {boxes:?}"
            );
        }
    }

    #[test]
    fn material_filter_captions_keep_their_fields_on_one_row_in_both_languages() {
        let catalogue = long_board_catalogue();
        let board = catalogue.boards().next().map(|board| board.id);
        for preference in [egui::ThemePreference::Dark, egui::ThemePreference::Light] {
            for lang in [Lang::En, Lang::Ru] {
                let context = egui::Context::default();
                crate::theme::install(&context);
                context.set_theme(preference);
                context.all_styles_mut(|style| style.animation_time = 0.0);
                crate::set_language(&context, lang);
                let scene = screen();
                let mut source = crate::material_picker::BoardSource::default();
                let mut picker = ItemPicker::default();
                picker.open(board);
                picker.size = Vec2::new(MIN_WIDTH, MIN_HEIGHT);
                let mut draw = |picker: &mut ItemPicker| {
                    let mut colors =
                        (egui::Color32::TRANSPARENT, egui::Color32::TRANSPARENT, egui::Color32::TRANSPARENT);
                    let mut output =
                        context.run_ui(egui::RawInput { screen_rect: Some(scene), ..Default::default() }, |ui| {
                            colors = (theme::control(ui), theme::line(ui), theme::accent(ui));
                            let _ = picker.show(ui.ctx(), &catalogue, scene, &mut source);
                        });
                    output.textures_delta.clear();
                    (
                        picker.rect().expect("the picker drew"),
                        painted_text_rects(&output.shapes),
                        painted_boxes(&output.shapes),
                        colors,
                    )
                };
                let _ = draw(&mut picker);
                let (picker_rect, texts, boxes, (control, line, accent)) = draw(&mut picker);
                let rect_of = |word: &str| -> Rect {
                    texts.iter().find(|(text, _)| text == word).map(|(_, rect)| *rect).unwrap_or_else(|| {
                        panic!(
                            "`{word}` is drawn in {lang:?}/{preference:?}: {:?}",
                            texts.iter().map(|(t, _)| t.clone()).collect::<Vec<_>>()
                        )
                    })
                };
                let text_of = |word: &str| texts.iter().any(|(text, _)| text == word);
                let old_label = match lang {
                    Lang::En => "Supplier / group",
                    Lang::Ru => "Поставщик / группа",
                };
                assert!(!text_of(old_label), "the ambiguous caption is gone in {lang:?}");
                let captions: Vec<&str> = match lang {
                    Lang::En => {
                        vec!["Thickness", "Sheet length ≥", "Sheet width ≥", "Colour", "Stock group", "Boards", "mm"]
                    }
                    Lang::Ru => {
                        vec!["Толщина", "Длина листа ≥", "Ширина листа ≥", "Цвет", "Группа закупки", "Плиты", "мм"]
                    }
                };
                // Every bordered filter box: input height, a field's width and a visible stroke.
                let field_boxes: Vec<Rect> = boxes
                    .iter()
                    .filter(|(rect, _, stroke)| {
                        (rect.height() - ROW_HEIGHT).abs() <= 1.0
                            && rect.width() >= 40.0
                            && rect.width() <= 140.0
                            && stroke.width >= 0.9
                            && (stroke.color == line || stroke.color == accent)
                    })
                    .map(|(rect, _, _)| *rect)
                    .collect();
                for caption in captions {
                    let caption_rect = rect_of(caption);
                    let matched = field_boxes.iter().find(|field| {
                        let same_row = (caption_rect.center().y - field.center().y).abs() <= 3.0;
                        let gap = if field.left() >= caption_rect.left() {
                            field.left() - caption_rect.right()
                        } else {
                            caption_rect.left() - field.right()
                        };
                        same_row && (-0.75..=14.0).contains(&gap)
                    });
                    let field = matched.unwrap_or_else(|| {
                        panic!(
                            "`{caption}` keeps its own field box on the same row in {lang:?}/{preference:?}: caption {caption_rect:?} boxes {field_boxes:?}"
                        )
                    });
                    assert!(
                        boxes.iter().any(|(rect, fill, _)| *rect == *field && *fill == control),
                        "`{caption}`'s field is visibly filled in {lang:?}/{preference:?}: {field:?}"
                    );
                }
                for (text, text_rect) in &texts {
                    assert!(
                        text_rect.min.x >= picker_rect.min.x - 0.5 && text_rect.max.x <= picker_rect.max.x + 0.5,
                        "`{text}` stays inside the narrow picker in {lang:?}/{preference:?}: {text_rect:?} in {picker_rect:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_single_click_only_previews_and_choose_confirms_the_highlighted_record() {
        let catalogue = directory();
        let three = ItemId::new(1, 203).expect("the 3 mm bit");
        let context = Context::default();
        context.enable_accesskit();
        crate::theme::install(&context);
        crate::set_language(&context, Lang::En);
        let mut source = ToolSource::of_class(ToolClass::Router);
        let mut picker = ItemPicker::default();
        let mut time = 0.0_f64;

        picker.open(None);
        picker_frame(&mut picker, &mut source, &context, &catalogue, time, Vec::new());
        let (_, probe) = picker_frame(&mut picker, &mut source, &context, &catalogue, time, Vec::new());
        let row = role_center(&probe, egui::accesskit::Role::Button, "3 mm straight bit")
            .expect("the 3 mm row is an enabled button");
        let chosen = click_picker_at(&mut picker, &mut source, &context, &catalogue, &mut time, row);
        assert!(chosen.is_none(), "a single click only previews the row, never confirms it");
        assert!(picker.is_open(), "the browser stays open after a single click");
        assert_eq!(picker.preview, Some(three), "the clicked row becomes the highlighted preview");

        time += 0.05;
        let (_, probe) = picker_frame(&mut picker, &mut source, &context, &catalogue, time, Vec::new());
        let choose = role_center(&probe, egui::accesskit::Role::Button, Message::PickerChoose.text(Lang::En))
            .expect("the footer offers an enabled Choose button for the highlighted row");
        let chosen = click_picker_at(&mut picker, &mut source, &context, &catalogue, &mut time, choose);
        assert_eq!(chosen, Some(three), "Choose confirms the highlighted record");
        assert!(!picker.is_open(), "Choose closes the browser");
    }

    #[test]
    fn a_double_click_confirms_the_row_and_a_no_match_disables_choose() {
        let catalogue = directory();
        let three = ItemId::new(1, 203).expect("the 3 mm bit");
        let context = Context::default();
        context.enable_accesskit();
        crate::theme::install(&context);
        crate::set_language(&context, Lang::En);
        let mut source = ToolSource::of_class(ToolClass::Router);
        let mut picker = ItemPicker::default();
        let mut time = 0.0_f64;

        picker.open(None);
        picker_frame(&mut picker, &mut source, &context, &catalogue, time, Vec::new());
        let (_, probe) = picker_frame(&mut picker, &mut source, &context, &catalogue, time, Vec::new());
        let row = role_center(&probe, egui::accesskit::Role::Button, "3 mm straight bit")
            .expect("the 3 mm row is an enabled button");
        let first = click_picker_at(&mut picker, &mut source, &context, &catalogue, &mut time, row);
        assert!(first.is_none(), "the first click only previews");
        assert!(picker.is_open(), "the first click keeps the browser open");
        let second = click_picker_at(&mut picker, &mut source, &context, &catalogue, &mut time, row);
        assert_eq!(second, Some(three), "a double click confirms the row");
        assert!(!picker.is_open(), "the double click closes the browser");

        picker.open(None);
        picker_frame(&mut picker, &mut source, &context, &catalogue, time, Vec::new());
        time += 0.05;
        let (_, typed) = picker_frame(
            &mut picker,
            &mut source,
            &context,
            &catalogue,
            time,
            vec![egui::Event::Text("nothing".to_owned())],
        );
        assert!(picker.rows().is_empty(), "no row matches the search");
        assert!(
            role_disabled(&typed, egui::accesskit::Role::Button, Message::PickerChoose.text(Lang::En)),
            "Choose is disabled when no record is highlighted"
        );
        let chosen = picker_frame(&mut picker, &mut source, &context, &catalogue, time, Vec::new()).0;
        assert!(chosen.is_none(), "nothing can be confirmed without a highlighted record");
    }

    #[test]
    fn a_board_preview_draws_its_material_colour_and_a_fastener_preview_shows_model_or_no_model() {
        let catalogue = directory();
        let oak = catalogue.boards().find(|board| board.color.as_deref() == Some("oak")).map(|board| board.id);
        let oak = oak.unwrap_or_else(|| {
            catalogue.boards().find(|board| board.color.is_some()).map(|board| board.id).expect("a board with a decor")
        });
        let board =
            crate::material_picker::BoardSource::default().preview(&catalogue, oak, Lang::En).expect("board preview");
        let visual = board.visual.as_ref().expect("the board carries a material visual");
        let PickerVisual::Material { swatch } = visual else {
            panic!("a board preview is a material sample: {visual:?}")
        };
        assert!(swatch.fill.is_some(), "a known decor colour gives the sample a fill");
        let context = Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, Lang::En);
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(300.0, 320.0))),
                ..Default::default()
            },
            |ui| show_preview(ui, Some(&board), "Preview", Lang::En),
        );
        output.textures_delta.clear();
        let colour = swatch.fill.map(|[r, g, b]| egui::Color32::from_rgb(r, g, b)).expect("a fill colour");
        assert!(
            painted_boxes(&output.shapes)
                .iter()
                .any(|(rect, fill, _)| *fill == colour && rect.height() >= VISUAL_HEIGHT - 1.0),
            "the board preview paints its material colour as a large sample"
        );

        let mm = |value: i64| Length::from_millimetres(value).expect("millimetres");
        let bounds = model::Bounds::of_micrometres([0, 0, 0], [8_000, 50_000, 8_000]).expect("a box");
        let part = catalog::PartRef::new(
            catalog::PartPath::new("parts/confirmat.z3l").expect("a part path"),
            catalog::ContentHash::of_bytes(b"confirmat"),
            Some(bounds),
        );
        let hardware = catalog::Starter::new()
            .fastener(302, "Dowel 8 x 30", mm(30), mm(8), "side-panel-pattern")
            .fastener(303, "Confirmat 7 x 50", mm(50), mm(7), "side-panel-pattern")
            .part(part)
            .catalogue()
            .expect("fasteners with and without a model");
        let dowel = ItemId::new(1, 302).expect("the dowel");
        let confirmat = ItemId::new(1, 303).expect("the confirmat");
        let source = FastenerSource::default();
        let missing = source.preview(&hardware, dowel, Lang::En).expect("dowel preview");
        let PickerVisual::Hardware { model: missing_model } =
            missing.visual.as_ref().expect("the fastener carries a hardware visual")
        else {
            panic!("a fastener preview is a hardware preview");
        };
        assert!(missing_model.is_none(), "a fastener without a part has no model to draw");
        assert!(
            missing
                .lines
                .iter()
                .any(|line| line.caption == "Model" && line.value == Message::CatalogueNoModel.text(Lang::En)),
            "and its properties name the missing model: {missing:?}"
        );
        let mut no_model = context.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(300.0, 480.0))),
                ..Default::default()
            },
            |ui| show_preview(ui, Some(&missing), "Preview", Lang::En),
        );
        no_model.textures_delta.clear();
        assert!(
            painted(&no_model.shapes).iter().any(|text| text == Message::CatalogueNoModel.text(Lang::En)),
            "the preview shows the readable no-model placeholder"
        );

        let linked = source.preview(&hardware, confirmat, Lang::En).expect("confirmat preview");
        let PickerVisual::Hardware { model: linked_model } =
            linked.visual.as_ref().expect("the fastener carries a hardware visual")
        else {
            panic!("a fastener preview is a hardware preview");
        };
        assert_eq!(
            linked_model.as_ref().and_then(|model| model.bounds),
            Some(bounds),
            "a linked part carries its recorded box into the hardware preview"
        );
        assert!(
            linked.lines.iter().any(|line| line.caption == "Model" && line.value == "parts/confirmat.z3l"),
            "the properties name the linked model file: {linked:?}"
        );
        let mut drawn = context.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(300.0, 480.0))),
                ..Default::default()
            },
            |ui| show_preview(ui, Some(&linked), "Preview", Lang::En),
        );
        drawn.textures_delta.clear();
        fn line_segments(shape: &Shape, count: &mut usize) {
            match shape {
                Shape::LineSegment { .. } => *count += 1,
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        line_segments(shape, count);
                    }
                }
                _ => {}
            }
        }
        let mut segments = 0;
        for clipped in &drawn.shapes {
            line_segments(&clipped.shape, &mut segments);
        }
        assert!(segments >= 12, "the linked hardware model preview draws its box schematic: {segments} segments");
    }
}
