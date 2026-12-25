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
//! command. Its search text, family, highlighted row and rectangle are view state of the owner and
//! never reach the session or the document. Escape clears an active query or family first and closes
//! on the next press; Enter in the focused search field takes the highlighted row when it is still
//! among the visible rows, otherwise the first visible row, and the close button closes unwritten.

use catalog::{
    BoardView, Catalogue, Kind, KindCode, NomenclatureItem, PropertyValue, Query, Sort, ToolClass, ToolView, Trait,
};
use egui::{
    Align, Align2, Button, Context, Key, Layout, Margin, Modifiers, Order, Rect, Response, RichText, ScrollArea, Sense,
    Stroke, TextEdit, Ui, Vec2,
};
use model::ItemId;
use text::{Lang, Message};
use units::Length;

use crate::catalogue::kind_label;
use crate::theme;

/// The widest the window grows, in points.
const MAX_WIDTH: f32 = 760.0;
/// The narrowest the window shrinks to, in points.
const MIN_WIDTH: f32 = 380.0;
/// The tallest the window grows, in points.
const MAX_HEIGHT: f32 = 520.0;
/// The shortest the window shrinks to, in points.
const MIN_HEIGHT: f32 = 280.0;
/// The height of one record row, in points.
const ROW_HEIGHT: f32 = 24.0;
/// The frame's inner margin, in points.
const MARGIN: f32 = 12.0;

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
    /// The colour chip drawn beside the name.
    pub swatch: Option<PickerSwatch>,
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

/// The shared picker's view state: whether it is up, the current record, the filter and the row in
/// the preview. It lives in the card that opened it and never in the session or the document.
#[derive(Debug, Default)]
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
}

impl ItemPicker {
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

        let outer_width = (scene.width() - 32.0).clamp(MIN_WIDTH.min(scene.width()), MAX_WIDTH);
        let outer_height = (scene.height() - 32.0).clamp(MIN_HEIGHT.min(scene.height()), MAX_HEIGHT);
        let inner_width = (outer_width - MARGIN * 2.0).max(260.0);
        let inner_height = (outer_height - MARGIN * 2.0).max(200.0);
        let mut query = std::mem::take(&mut self.query);
        let mut family = self.family;
        let mut preview = self.preview;
        let mut focus_pending = self.focus_pending;
        let scroll_pending = std::mem::take(&mut self.scroll_pending);
        let mut rows = std::mem::take(&mut self.rows);
        let mut close = false;
        let mut chosen = None;

        let drawn = egui::Area::new(egui::Id::unique(words.id))
            .order(Order::Middle)
            .pivot(Align2::CENTER_CENTER)
            .fixed_pos(scene.center())
            .constrain_to(scene)
            .show(ctx, |ui| {
                let frame = egui::Frame::new()
                    .fill(theme::surface(ui))
                    .stroke(Stroke::new(1.0, theme::line(ui)))
                    .corner_radius(egui::CornerRadius::same(theme::RADIUS))
                    .inner_margin(Margin::same(MARGIN as i8));
                frame.show(ui, |ui| {
                    ui.set_width(inner_width);
                    ui.set_min_height(inner_height);
                    ui.horizontal(|ui| {
                        let title = match self.target.as_deref() {
                            Some(name) if !name.trim().is_empty() => words.title_for.with(lang, [name]),
                            _ => words.title.text(lang).to_owned(),
                        };
                        ui.label(RichText::new(title).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::icons::icon_button(ui, crate::icons::actions::DISMISS, Message::Close.text(lang))
                                .clicked()
                            {
                                close = true;
                            }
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
                    let body_height = (ui.available_height()).max(120.0);
                    let has_families = !families.is_empty();
                    let family_width = if has_families { (inner_width * 0.24).clamp(96.0, 160.0) } else { 0.0 };
                    let preview_width = (inner_width * 0.30).clamp(120.0, 220.0);
                    let list_width = (inner_width - family_width - preview_width - 24.0).max(120.0);
                    let mut rebuild = false;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if has_families {
                            ui.allocate_ui_with_layout(
                                Vec2::new(family_width, body_height),
                                Layout::top_down(Align::LEFT),
                                |ui| {
                                    ui.set_width(family_width);
                                    ScrollArea::vertical()
                                        .id_salt((words.id, "families"))
                                        .auto_shrink([false, false])
                                        .max_height(body_height)
                                        .show(ui, |ui| {
                                            ui.spacing_mut().item_spacing.y = 2.0;
                                            if ui.selectable_label(family.is_none(), words.all.text(lang)).clicked()
                                                && family.is_some()
                                            {
                                                family = None;
                                                preview = None;
                                                rebuild = true;
                                            }
                                            for group in &families {
                                                let selected = family == Some(group.key);
                                                if ui.selectable_label(selected, &group.label).clicked() && !selected {
                                                    family = Some(group.key);
                                                    preview = None;
                                                    rebuild = true;
                                                }
                                            }
                                        });
                                },
                            );
                            ui.separator();
                        }
                        ui.allocate_ui_with_layout(
                            Vec2::new(list_width, body_height),
                            Layout::top_down(Align::LEFT),
                            |ui| {
                                ui.set_width(list_width);
                                let search = ui.add(
                                    TextEdit::singleline(&mut query)
                                        .hint_text(words.search.text(lang))
                                        .desired_width(f32::INFINITY),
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
                                    chosen = preview
                                        .filter(|id| rows.iter().any(|row| row.id == *id))
                                        .or_else(|| rows.first().map(|row| row.id));
                                }
                                if rows.is_empty() {
                                    ui.label(RichText::new(words.no_match.text(lang)).color(theme::text_dim(ui)));
                                }
                                let highlighted = preview
                                    .filter(|id| rows.iter().any(|row| row.id == *id))
                                    .or_else(|| self.current.filter(|id| rows.iter().any(|row| row.id == *id)))
                                    .or_else(|| rows.first().map(|row| row.id));
                                ScrollArea::vertical()
                                    .id_salt((words.id, "rows"))
                                    .auto_shrink([false, false])
                                    .max_height((body_height - 34.0).max(80.0))
                                    .show(ui, |ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        for row in &rows {
                                            let selected = highlighted == Some(row.id);
                                            let label = RichText::new(row.name.clone());
                                            let button = |ui: &mut Ui| {
                                                ui.add(
                                                    Button::new(label)
                                                        .selected(selected)
                                                        .truncate()
                                                        .min_size(Vec2::new(ui.available_width(), ROW_HEIGHT)),
                                                )
                                            };
                                            let response = match &row.swatch {
                                                Some(swatch) => {
                                                    ui.horizontal(|ui| {
                                                        ui.spacing_mut().item_spacing.x = 4.0;
                                                        draw_swatch(ui, swatch);
                                                        button(ui)
                                                    })
                                                    .inner
                                                }
                                                None => button(ui),
                                            };
                                            if selected {
                                                let bar = Rect::from_min_size(
                                                    response.rect.min,
                                                    Vec2::new(2.0, response.rect.height()),
                                                );
                                                ui.painter().rect_filled(bar, 1, theme::accent(ui));
                                                if scroll_pending {
                                                    response.scroll_to_me(Some(Align::Center));
                                                }
                                            }
                                            if response.hovered() {
                                                preview = Some(row.id);
                                            }
                                            if response.clicked() {
                                                chosen = Some(row.id);
                                            }
                                        }
                                    });
                            },
                        );
                        ui.separator();
                        ui.allocate_ui_with_layout(
                            Vec2::new(preview_width, body_height),
                            Layout::top_down(Align::LEFT),
                            |ui| {
                                ui.set_width(preview_width);
                                let shown = preview
                                    .filter(|id| rows.iter().any(|row| row.id == *id))
                                    .or_else(|| self.current.filter(|id| rows.iter().any(|row| row.id == *id)))
                                    .or_else(|| rows.first().map(|row| row.id));
                                let content = shown.and_then(|id| source.preview(catalogue, id, lang));
                                show_preview(ui, content.as_ref(), words.preview_empty.text(lang));
                            },
                        );
                    });
                });
            });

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

/// Draws the preview column: the highlighted record's own facts, or its empty caption.
pub(crate) fn show_preview(ui: &mut Ui, preview: Option<&PickerPreview>, empty: &str) {
    let Some(preview) = preview else {
        ui.label(RichText::new(empty).color(theme::text_dim(ui)));
        return;
    };
    if let Some(swatch) = &preview.swatch {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            draw_swatch(ui, swatch);
            ui.label(RichText::new(preview.name.clone()).strong());
        });
    } else {
        ui.label(RichText::new(preview.name.clone()).strong());
    }
    ui.add_space(6.0);
    for line in &preview.lines {
        ui.label(RichText::new(line.caption.clone()).color(theme::text_dim(ui)));
        ui.label(line.value.clone());
        ui.add_space(4.0);
    }
    if let Some(note) = &preview.note {
        ui.add_space(4.0);
        ui.label(RichText::new(note.clone()).color(theme::text_dim(ui)));
    }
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

/// One compact millimetre bound field of the tool filter bar, answering whether it changed.
fn tool_mm_field(ui: &mut Ui, id: &'static str, value: &mut String, lang: Lang) -> bool {
    ui.add(
        TextEdit::singleline(value)
            .id(egui::Id::unique(id))
            .hint_text(Message::MaterialFilterAny.text(lang))
            .desired_width(42.0),
    )
    .changed()
}

/// The tool filter bar under the picker title: diameter and cutting length ranges in millimetres,
/// plus a clear button while any filter is set. It returns whether any field changed.
fn tool_filter_bar(ui: &mut Ui, filter: &mut ToolFilter, lang: Lang) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(RichText::new(Message::PropertyDiameter.text(lang)).small());
        changed |= tool_mm_field(ui, "tool_filter_diameter_min", &mut filter.diameter_min, lang);
        ui.label(RichText::new(Message::MaterialFilterRange.text(lang)).small());
        changed |= tool_mm_field(ui, "tool_filter_diameter_max", &mut filter.diameter_max, lang);
        ui.label(RichText::new(Message::MaterialFilterMillimetres.text(lang)).small());
        ui.label(RichText::new(Message::PropertyCuttingLength.text(lang)).small());
        changed |= tool_mm_field(ui, "tool_filter_cutting_min", &mut filter.cutting_length_min, lang);
        ui.label(RichText::new(Message::MaterialFilterRange.text(lang)).small());
        changed |= tool_mm_field(ui, "tool_filter_cutting_max", &mut filter.cutting_length_max, lang);
        ui.label(RichText::new(Message::MaterialFilterMillimetres.text(lang)).small());
        if filter.active() && ui.small_button(Message::MaterialFilterClear.text(lang)).clicked() {
            filter.clear();
            changed = true;
        }
    });
    changed
}

/// The banding filter bar under the picker title: thickness and width ranges and the colour
/// text, plus a clear button while any filter is set. It returns whether any field changed.
fn banding_filter_bar(ui: &mut Ui, filter: &mut BandingFilter, lang: Lang) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(RichText::new(Message::PropertyThickness.text(lang)).small());
        let thickness_min = ui.add(
            TextEdit::singleline(&mut filter.thickness_min)
                .id(egui::Id::unique("banding_filter_thickness_min"))
                .hint_text(Message::MaterialFilterAny.text(lang))
                .desired_width(42.0),
        );
        if thickness_min.changed() {
            changed = true;
        }
        ui.label(RichText::new(Message::MaterialFilterRange.text(lang)).small());
        let thickness_max = ui.add(
            TextEdit::singleline(&mut filter.thickness_max)
                .id(egui::Id::unique("banding_filter_thickness_max"))
                .hint_text(Message::MaterialFilterAny.text(lang))
                .desired_width(42.0),
        );
        if thickness_max.changed() {
            changed = true;
        }
        ui.label(RichText::new(Message::MaterialFilterMillimetres.text(lang)).small());
        ui.label(RichText::new(Message::PropertyWidth.text(lang)).small());
        let width_min = ui.add(
            TextEdit::singleline(&mut filter.width_min)
                .id(egui::Id::unique("banding_filter_width_min"))
                .hint_text(Message::MaterialFilterAny.text(lang))
                .desired_width(42.0),
        );
        if width_min.changed() {
            changed = true;
        }
        ui.label(RichText::new(Message::MaterialFilterRange.text(lang)).small());
        let width_max = ui.add(
            TextEdit::singleline(&mut filter.width_max)
                .id(egui::Id::unique("banding_filter_width_max"))
                .hint_text(Message::MaterialFilterAny.text(lang))
                .desired_width(42.0),
        );
        if width_max.changed() {
            changed = true;
        }
        ui.label(RichText::new(Message::MaterialFilterMillimetres.text(lang)).small());
        ui.label(RichText::new(Message::Colour.text(lang)).small());
        let colour = ui.add(
            TextEdit::singleline(&mut filter.colour)
                .id(egui::Id::unique("banding_filter_colour"))
                .hint_text(Message::MaterialFilterColourHint.text(lang))
                .desired_width(84.0),
        );
        if colour.changed() {
            changed = true;
        }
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
        Some(PickerPreview { name: band.name, swatch: None, lines, note })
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
        Some(PickerPreview { name: tool.name, swatch: None, lines, note: None })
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
        for (code, value) in item.props() {
            let Some(row) = catalogue.properties().get(*code) else {
                continue;
            };
            lines.push(PickerLine {
                caption: crate::catalogue::property_label(row.slug().as_str(), row.label(), lang),
                value: property_value_text(catalogue, value, lang),
            });
        }
        Some(PickerPreview { name: item.name().to_owned(), swatch: None, lines, note: None })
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
fn property_value_text(catalogue: &Catalogue, value: &PropertyValue, lang: Lang) -> String {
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
}
