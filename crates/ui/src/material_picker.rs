//! The material picker: the catalogue's boards behind one search field and one family list (U141).
//!
//! A panel's material was a combo box over one long list. The catalogue is a directory of records
//! with kinds and properties, so choosing a board is a browser: the families of sheet material on
//! the left, a search field and the rows the directory holds in the middle, and a preview of the
//! highlighted record on the right. It writes nothing itself: the panel card dispatches the one
//! `panel.material.set` for the row a person presses, and Escape closes it with no revision moved.
//!
//! The window is an [`egui::Area`] on `Order::Middle` over the scene, opaque like the parameter card
//! (ADR 0292), so a press inside it is chrome and never a pick or a camera gesture (ADR 0080). Its
//! rectangle is the shell's to read every frame and hand to `Chrome::covers`.
//!
//! Only the sheet-material families are listed for a panel's material today; hardware and edge
//! banding reach the same surface through the same family filter later, and no row is invented:
//! every row is a board the catalogue already holds, including the program's plain boards (O36).
//!
//! Changes when: the picker gains a family of its own, a third purpose chooses a different record
//! kind, or the panel's material row stops opening it.

use catalog::{BoardView, Catalogue, KindCode, NomenclatureItem, Query, Sort, Trait};
use egui::{
    Align, Align2, Button, Context, Key, Layout, Margin, Modifiers, Order, Rect, RichText, ScrollArea, Stroke,
    TextEdit, Ui, Vec2,
};
use model::{Id, ItemId};
use text::{Lang, Message};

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

/// The picker's view state: whether it is up, the panel it chooses for, the filter and the row in
/// the preview. It lives in the panel card and never in the session or the document.
#[derive(Debug, Default)]
pub(crate) struct MaterialPicker {
    open: bool,
    panel: Option<Id>,
    current: Option<ItemId>,
    query: String,
    family: Option<KindCode>,
    preview: Option<ItemId>,
    focus_pending: bool,
    dirty: bool,
    rows: Vec<BoardView>,
    rect: Option<Rect>,
    target: Option<String>,
}

impl MaterialPicker {
    /// Opens the picker for `panel`, starting on the panel's current material.
    pub(crate) fn open(&mut self, panel: Id, current: Option<ItemId>) {
        self.open = true;
        self.panel = Some(panel);
        self.current = current;
        self.query.clear();
        self.family = None;
        self.preview = current;
        self.focus_pending = true;
        self.dirty = true;
        self.rows.clear();
        self.rect = None;
        self.target = None;
    }

    /// Sets the panel name the title names while the picker is open.
    pub(crate) fn set_target(&mut self, target: Option<String>) {
        self.target = target;
    }

    /// Closes the picker without choosing anything.
    pub(crate) fn close(&mut self) {
        self.open = false;
        self.panel = None;
        self.rect = None;
        self.rows.clear();
        self.query.clear();
        self.family = None;
        self.preview = None;
        self.dirty = false;
        self.target = None;
    }

    /// Whether the picker is up.
    pub(crate) const fn is_open(&self) -> bool {
        self.open
    }

    /// The panel the picker chooses for, while it is up.
    pub(crate) const fn panel(&self) -> Option<Id> {
        self.panel
    }

    /// The rectangle the picker covered on the last frame it drew, for `Chrome::covers`.
    pub(crate) const fn rect(&self) -> Option<Rect> {
        self.rect
    }

    /// Draws the picker over `scene` and answers the record a person picked this frame.
    ///
    /// Escape and the close button close the window and answer nothing; a field being typed in keeps
    /// Escape for the field's own editor only when it consumed the key itself, but the picker takes
    /// it first because closing the picker is the one thing the key does here.
    pub(crate) fn show(&mut self, ctx: &Context, catalogue: &Catalogue, scene: Rect) -> Option<(Id, ItemId)> {
        if !self.open {
            self.rect = None;
            return None;
        }
        if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            if !self.query.trim().is_empty() || self.family.is_some() {
                self.query.clear();
                self.family = None;
                self.preview = None;
                self.dirty = true;
                self.focus_pending = true;
            } else {
                self.close();
                return None;
            }
        }
        let lang = crate::language(ctx);
        let families = families(catalogue, lang);
        if self.family.is_some_and(|code| !families.iter().any(|(candidate, _)| *candidate == code)) {
            self.family = None;
            self.dirty = true;
        }
        if self.dirty {
            self.rows = visible_boards(catalogue, self.family, &self.query);
            self.dirty = false;
        }

        // The panel may have left the document while the window was up; the card closes it before
        // asking for a draw, and this guard keeps a stale panel from receiving a choice.
        let panel = self.panel?;
        let outer_width = (scene.width() - 32.0).clamp(MIN_WIDTH.min(scene.width()), MAX_WIDTH);
        let outer_height = (scene.height() - 32.0).clamp(MIN_HEIGHT.min(scene.height()), MAX_HEIGHT);
        let inner_width = (outer_width - MARGIN * 2.0).max(260.0);
        let inner_height = (outer_height - MARGIN * 2.0).max(200.0);
        let mut query = std::mem::take(&mut self.query);
        let mut family = self.family;
        let mut preview = self.preview;
        let mut focus_pending = self.focus_pending;
        let mut rows = std::mem::take(&mut self.rows);
        let mut close = false;
        let mut chosen = None;

        let drawn = egui::Area::new(egui::Id::unique("material_picker"))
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
                            Some(name) if !name.trim().is_empty() => Message::MaterialPickerFor.with(lang, [name]),
                            _ => Message::MaterialPickerTitle.text(lang).to_owned(),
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
                    let body_height = (ui.available_height()).max(120.0);
                    let family_width = (inner_width * 0.24).clamp(96.0, 160.0);
                    let preview_width = (inner_width * 0.30).clamp(120.0, 220.0);
                    let list_width = (inner_width - family_width - preview_width - 24.0).max(120.0);
                    let mut rebuild = false;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.allocate_ui_with_layout(
                            Vec2::new(family_width, body_height),
                            Layout::top_down(Align::LEFT),
                            |ui| {
                                ui.set_width(family_width);
                                ScrollArea::vertical()
                                    .id_salt("material_picker_families")
                                    .auto_shrink([false, false])
                                    .max_height(body_height)
                                    .show(ui, |ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        if ui
                                            .selectable_label(family.is_none(), Message::MaterialPickerAll.text(lang))
                                            .clicked()
                                            && family.is_some()
                                        {
                                            family = None;
                                            preview = None;
                                            rebuild = true;
                                        }
                                        for (code, label) in &families {
                                            let selected = family == Some(*code);
                                            if ui.selectable_label(selected, label).clicked() && !selected {
                                                family = Some(*code);
                                                preview = None;
                                                rebuild = true;
                                            }
                                        }
                                    });
                            },
                        );
                        ui.separator();
                        ui.allocate_ui_with_layout(
                            Vec2::new(list_width, body_height),
                            Layout::top_down(Align::LEFT),
                            |ui| {
                                ui.set_width(list_width);
                                let search = ui.add(
                                    TextEdit::singleline(&mut query)
                                        .hint_text(Message::MaterialPickerSearch.text(lang))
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
                                let entered = search.has_focus()
                                    && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
                                if rebuild {
                                    rows = visible_boards(catalogue, family, &query);
                                    if preview.is_some_and(|id| !rows.iter().any(|board| board.id == id)) {
                                        preview = None;
                                    }
                                }
                                ui.label(
                                    RichText::new(if rows.len() == 1 {
                                        Message::MaterialPickerCountOne.with(lang, ["1".to_owned()])
                                    } else {
                                        Message::MaterialPickerCount.with(lang, [rows.len().to_string()])
                                    })
                                    .small()
                                    .color(theme::text_dim(ui)),
                                );
                                ui.separator();
                                if entered && !rows.is_empty() {
                                    chosen = preview
                                        .filter(|id| rows.iter().any(|board| board.id == *id))
                                        .or_else(|| rows.first().map(|board| board.id));
                                }
                                if rows.is_empty() {
                                    ui.label(
                                        RichText::new(Message::MaterialPickerNoMatch.text(lang))
                                            .color(theme::text_dim(ui)),
                                    );
                                }
                                ScrollArea::vertical()
                                    .id_salt("material_picker_rows")
                                    .auto_shrink([false, false])
                                    .max_height((body_height - 34.0).max(80.0))
                                    .show(ui, |ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        for board in &rows {
                                            let selected = self.current == Some(board.id);
                                            let response = ui.add(
                                                Button::new(RichText::new(board.name.clone()))
                                                    .selected(selected)
                                                    .truncate()
                                                    .min_size(Vec2::new(ui.available_width(), ROW_HEIGHT)),
                                            );
                                            if selected {
                                                let bar = Rect::from_min_size(
                                                    response.rect.min,
                                                    Vec2::new(2.0, response.rect.height()),
                                                );
                                                ui.painter().rect_filled(bar, 1, theme::accent(ui));
                                            }
                                            if response.hovered() {
                                                preview = Some(board.id);
                                            }
                                            if response.clicked() {
                                                chosen = Some(board.id);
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
                                    .filter(|id| rows.iter().any(|board| board.id == *id))
                                    .or_else(|| self.current.filter(|id| rows.iter().any(|board| board.id == *id)))
                                    .or_else(|| rows.first().map(|board| board.id));
                                show_preview(ui, catalogue, shown, lang);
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
        if let Some(material) = chosen {
            self.close();
            return Some((panel, material));
        }
        if close {
            self.close();
        }
        None
    }
}

/// The sheet-material families the picker lists on the left, in registry order.
///
/// A family is a kind of the catalogue that buys as a sheet; the starter and the workshop's own
/// package alike declare those as rows, so the list grows by adding a kind to a package and never by
/// editing the picker.
fn families(catalogue: &Catalogue, lang: Lang) -> Vec<(KindCode, String)> {
    catalogue
        .kinds()
        .iter()
        .filter(|kind| kind.has(Trait::Sheet))
        .map(|kind| (kind.code(), kind_label(kind.slug().as_str(), kind.label(), lang)))
        .collect()
}

/// The boards the family and search text leave, in the directory's own order.
///
/// The directory's records come from the query index, so a keystroke never walks the record's
/// fields; the program's own plain boards follow the shop's rows because they carry no folder and are
/// never a bought record. A row whose record is not a sheet is not a board and never appears here.
fn visible_boards(catalogue: &Catalogue, family: Option<KindCode>, query: &str) -> Vec<BoardView> {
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
    rows
}

/// The preview on the right: the highlighted record's own facts, never a value it does not carry.
fn show_preview(ui: &mut Ui, catalogue: &Catalogue, board: Option<ItemId>, lang: Lang) {
    let Some(board) = board.and_then(|id| catalogue.board(id)) else {
        ui.label(RichText::new(Message::MaterialPickerPreview.text(lang)).color(theme::text_dim(ui)));
        return;
    };
    ui.label(RichText::new(board.name.clone()).strong());
    ui.add_space(6.0);
    let kind = catalogue
        .item(board.id)
        .and_then(|item| catalogue.kinds().get(item.kind()))
        .map(|kind| kind_label(kind.slug().as_str(), kind.label(), lang))
        .unwrap_or_default();
    preview_line(ui, lang, Message::MaterialPickerKind, kind);
    preview_line(ui, lang, Message::PropertyThickness, board.thickness.to_string());
    if let Some(color) = board.color.clone() {
        preview_line(ui, lang, Message::PropertyDecor, color);
    }
    if let Some(sheet) = board.sheet {
        let size = Message::MaterialPickerSheetSize.with(lang, [sheet.length, sheet.width]);
        preview_line(ui, lang, Message::MaterialPickerSheet, size);
    }
    if board.built_in {
        ui.add_space(4.0);
        ui.label(RichText::new(Message::MaterialPickerBuiltIn.text(lang)).color(theme::text_dim(ui)));
    }
}

/// One caption and value in the preview column.
fn preview_line(ui: &mut Ui, lang: Lang, caption: Message, value: String) {
    ui.label(RichText::new(caption.text(lang)).color(theme::text_dim(ui)));
    ui.label(value);
    ui.add_space(4.0);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn catalogue() -> Catalogue {
        let mm = |value: i64| units::Length::from_millimetres(value).expect("whole millimetres");
        catalog::Starter::new()
            .board("chipboard", 1, "White chipboard", "chipboard", mm(18))
            .decor("white")
            .in_sheet((mm(2800), mm(2070)))
            .board("chipboard", 2, "Oak chipboard", "chipboard", mm(18))
            .decor("oak")
            .board("hdf", 3, "HDF back", "hdf", mm(4))
            .decor("raw")
            .banding(101, "White edge", "abs", mm(2), mm(22))
            .decor("white")
            .catalogue()
            .expect("a valid sample catalogue")
    }

    #[test]
    fn the_families_are_the_sheet_kinds_and_never_the_edge_band_or_a_tool() {
        let families = families(&catalogue(), Lang::En);
        let labels: Vec<&str> = families.iter().map(|(_, label)| label.as_str()).collect();
        assert!(labels.contains(&"Chipboard"), "{labels:?}");
        assert!(labels.contains(&"HDF"), "{labels:?}");
        assert!(!labels.contains(&"Edge banding"), "an edge band is no board: {labels:?}");
    }

    #[test]
    fn a_family_and_a_search_narrow_the_rows_and_return_only_real_boards() {
        let catalogue = catalogue();
        let all = visible_boards(&catalogue, None, "");
        assert_eq!(all.len(), 3, "the three boards the directory holds: {all:?}");
        assert!(all.iter().all(|board| board.name != "White edge"), "a band is never offered as a board");

        let chipboard = families(&catalogue, Lang::En)
            .into_iter()
            .find(|(_, label)| label == "Chipboard")
            .map(|(code, _)| code)
            .expect("the chipboard family");
        let family = visible_boards(&catalogue, Some(chipboard), "");
        assert_eq!(family.len(), 2, "the family filter keeps the two chipboards: {family:?}");
        assert!(family.iter().all(|board| board.name.contains("chipboard")));

        let matched = visible_boards(&catalogue, None, "oak");
        assert_eq!(matched.iter().map(|board| board.name.as_str()).collect::<Vec<_>>(), vec!["Oak chipboard"]);
        assert!(visible_boards(&catalogue, None, "nothing").is_empty(), "no match is no row");
    }

    #[test]
    fn the_starter_three_millimetre_hdf_back_is_offered_as_a_board() {
        // U252, O52: the panel card's picker must reach the 3 mm HDF back record so a linked back
        // can be chosen without typing a thickness that would clear the link.
        let directory = catalog::default_catalogue().expect("the starter package");
        let rows = visible_boards(&directory, None, "3 mm");
        let three = rows
            .iter()
            .find(|board| board.name == "HDF back sheet 3 mm")
            .unwrap_or_else(|| panic!("the 3 mm HDF record is offered: {rows:?}"));
        assert_eq!(three.thickness, units::Length::from_millimetres(3).expect("3 mm"));
        assert!(!three.built_in, "it is a catalogue record, not a plain built-in board");
    }

    #[test]
    fn plain_boards_follow_the_directories_rows_and_obey_the_same_filter() {
        let directory = catalog::default_catalogue().expect("the starter package");
        let all = visible_boards(&directory, None, "");
        assert!(all.iter().any(|board| board.built_in), "the program's plain boards are offered: {all:?}");
        let chipboard = families(&directory, Lang::En)
            .into_iter()
            .find(|(_, label)| label == "Chipboard")
            .map(|(code, _)| code)
            .expect("the chipboard family");
        let family = visible_boards(&directory, Some(chipboard), "");
        assert!(family.iter().any(|board| board.built_in), "a plain board belongs to its kind: {family:?}");
        assert!(
            family.iter().all(|board| board.name.to_lowercase().contains("chipboard") || board.name.contains("18 mm"))
        );
        let matched = visible_boards(&directory, None, "chipboard 18");
        assert!(matched.iter().any(|board| board.built_in && board.thickness.millimetres_f64() == 18.0));
    }

    fn painted(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        use egui::epaint::Shape;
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

    #[test]
    fn the_preview_reads_one_record_and_its_facts() {
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, Lang::En);
        let catalogue = catalogue();
        let board = catalogue.boards().next().expect("a board");
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(300.0, 300.0))),
                ..Default::default()
            },
            |ui| show_preview(ui, &catalogue, Some(board.id), Lang::En),
        );
        output.textures_delta.clear();
        let texts = painted(&output.shapes);
        assert!(texts.iter().any(|text| text == &board.name), "the name is read: {texts:?}");
        assert!(texts.iter().any(|text| text == "Thickness"), "the thickness caption: {texts:?}");
        assert!(texts.iter().any(|text| text == "18 mm"), "and the number: {texts:?}");
        assert!(texts.iter().any(|text| text == "Sheet"), "the sheet caption: {texts:?}");
        assert!(texts.iter().any(|text| text.contains("2800 mm")), "and its size: {texts:?}");

        let mut empty = context.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(300.0, 300.0))),
                ..Default::default()
            },
            |ui| show_preview(ui, &catalogue, None, Lang::En),
        );
        empty.textures_delta.clear();
        let texts = painted(&empty.shapes);
        assert!(texts.iter().any(|text| text == "Preview"), "an empty preview says what it is: {texts:?}");
        assert!(!texts.iter().any(|text| text == &board.name), "and invents no record: {texts:?}");
    }
}
