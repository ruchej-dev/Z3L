//! The board configuration of the shared item picker (U141, U256).
//!
//! A panel's material is chosen in the one catalogue browser of [`crate::item_picker`]: the sheet
//! families on the left, a search field and the directory's boards in the middle, and a preview of
//! the highlighted record on the right. This module supplies only the board-specific configuration —
//! its words, its sheet families, the queries over `BoardView` and the preview facts — and keeps the
//! panel the browser chooses for. It writes nothing itself: the panel card dispatches the one
//! `panel.material.set` for the record a person presses, and Escape closes it with no revision
//! moved (ADR 0297, ADR 0419).

use catalog::{BoardView, Catalogue, KindCode, Trait};
use egui::{Context, Rect, Stroke, Ui};
use model::{Id, ItemId};
use text::{Lang, Message};
use units::Length;

use crate::catalogue::kind_label;
use crate::item_picker::{
    FILTER_GROUP_GAP, FamilyKey, ItemPicker, NUM_FIELD_WIDTH, PickerFamily, PickerLine, PickerPreview, PickerRow,
    PickerSource, PickerSwatch, PickerWords, ROW_HEIGHT, SHEET_FIELD_WIDTH, TEXT_FIELD_WIDTH, accept_all, board_rows,
    family_kind, field_group_width, filter_caption, filter_group, kind_family, picker_input, range_group_width,
};
use crate::theme;

/// The board configuration's localized words.
static BOARD_WORDS: PickerWords = PickerWords {
    id: "material_picker",
    title: Message::MaterialPickerTitle,
    title_for: Message::MaterialPickerFor,
    search: Message::MaterialPickerSearch,
    all: Message::MaterialPickerAll,
    no_match: Message::MaterialPickerNoMatch,
    preview_empty: Message::MaterialPickerPreview,
    count: Message::MaterialPickerCount,
    count_one: Message::MaterialPickerCountOne,
};

/// Which kind of board the filter keeps: any, a catalogue record or a plain board.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BuiltInFilter {
    /// Both catalogue records and plain boards.
    #[default]
    Any,
    /// Only the workshop's catalogue boards.
    Catalogue,
    /// Only the program's plain boards.
    Plain,
}

impl BuiltInFilter {
    /// The localized label of one choice.
    fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::Any => Message::MaterialFilterAll.text(lang),
            Self::Catalogue => Message::MaterialFilterCatalogue.text(lang),
            Self::Plain => Message::MaterialFilterPlain.text(lang),
        }
    }
}

/// The board filter bar's view state: thickness range, minimum sheet size, decor, stock group and
/// whether catalogue or plain boards are kept. It never reaches the document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BoardFilter {
    /// The smallest thickness in millimetres, empty for no lower bound.
    pub thickness_min: String,
    /// The largest thickness in millimetres, empty for no upper bound.
    pub thickness_max: String,
    /// The smallest sheet length the board must offer, in millimetres.
    pub sheet_length: String,
    /// The smallest sheet width the board must offer, in millimetres.
    pub sheet_width: String,
    /// The decor name text, a case-insensitive substring.
    pub colour: String,
    /// The supplier or stock group text, a case-insensitive substring.
    pub group: String,
    /// Whether catalogue records, plain boards or both are kept.
    pub built_in: BuiltInFilter,
}

impl BoardFilter {
    /// Whether any filter is set, so Escape clears it before closing and Clear is shown.
    fn active(&self) -> bool {
        !self.thickness_min.trim().is_empty()
            || !self.thickness_max.trim().is_empty()
            || !self.sheet_length.trim().is_empty()
            || !self.sheet_width.trim().is_empty()
            || !self.colour.trim().is_empty()
            || !self.group.trim().is_empty()
            || self.built_in != BuiltInFilter::Any
    }

    /// Resets every filter to its open value.
    fn clear(&mut self) {
        *self = Self::default();
    }

    /// Whether `board` satisfies every set filter.
    fn matches(&self, board: &BoardView) -> bool {
        let thickness_min = parse_bound(&self.thickness_min);
        let thickness_max = parse_bound(&self.thickness_max);
        if thickness_min.is_some_and(|min| board.thickness < min) {
            return false;
        }
        if thickness_max.is_some_and(|max| board.thickness > max) {
            return false;
        }
        let sheet_length = parse_bound(&self.sheet_length);
        let sheet_width = parse_bound(&self.sheet_width);
        if sheet_length.is_some() || sheet_width.is_some() {
            let Some(sheet) = board.sheet else {
                return false;
            };
            if sheet_length.is_some_and(|length| sheet.length < length) {
                return false;
            }
            if sheet_width.is_some_and(|width| sheet.width < width) {
                return false;
            }
        }
        let colour = self.colour.trim().to_lowercase();
        if !colour.is_empty() {
            let Some(actual) = board.color.as_deref() else {
                return false;
            };
            if !actual.to_lowercase().contains(&colour) {
                return false;
            }
        }
        let group = self.group.trim().to_lowercase();
        if !group.is_empty() {
            let Some(actual) = board.group.as_deref() else {
                return false;
            };
            if !actual.to_lowercase().contains(&group) {
                return false;
            }
        }
        match self.built_in {
            BuiltInFilter::Any => true,
            BuiltInFilter::Catalogue => !board.built_in,
            BuiltInFilter::Plain => board.built_in,
        }
    }
}

/// One millimetre filter text as a length, or `None` while it is empty or not yet a number.
fn parse_bound(text: &str) -> Option<Length> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    crate::scrub::parse_millimetres(trimmed).ok().and_then(crate::scrub::millimetres)
}

/// The board configuration: the catalogue's sheet records and the program's plain boards.
#[derive(Clone, Debug)]
pub(crate) struct BoardSource {
    /// An optional property predicate applied after the sheet-family and text filters.
    pub predicate: crate::item_picker::Predicate,
    /// The board-specific filter bar state.
    pub filters: BoardFilter,
}

impl Default for BoardSource {
    fn default() -> Self {
        Self { predicate: accept_all, filters: BoardFilter::default() }
    }
}

impl BoardSource {
    /// A board source that also keeps only records satisfying `predicate`.
    #[allow(dead_code)]
    pub(crate) fn with_predicate(predicate: crate::item_picker::Predicate) -> Self {
        Self { predicate, filters: BoardFilter::default() }
    }
}

impl PickerSource for BoardSource {
    fn words(&self) -> &'static PickerWords {
        &BOARD_WORDS
    }

    fn families(&self, catalogue: &Catalogue, lang: Lang) -> Vec<PickerFamily> {
        families(catalogue, lang)
            .into_iter()
            .map(|(code, label)| PickerFamily { key: kind_family(code), label })
            .collect()
    }

    fn rows(&self, catalogue: &Catalogue, family: Option<FamilyKey>, query: &str) -> Vec<PickerRow> {
        let family = family.and_then(family_kind);
        board_rows(catalogue, family, query, self.predicate)
            .into_iter()
            .filter(|board| self.filters.matches(board))
            .map(|board| PickerRow {
                swatch: Some(board_swatch(&board)),
                id: board.id,
                name: board.name,
                family: catalogue.item(board.id).map(|item| kind_family(item.kind())),
            })
            .collect()
    }

    fn preview(&self, catalogue: &Catalogue, id: ItemId, lang: Lang) -> Option<PickerPreview> {
        board_preview(catalogue, id, lang)
    }

    fn filter_bar(&mut self, ui: &mut Ui, lang: Lang) -> Option<bool> {
        Some(board_filter_bar(ui, &mut self.filters, lang))
    }

    fn has_filters(&self) -> bool {
        self.filters.active()
    }

    fn clear_filters(&mut self) {
        self.filters.clear();
    }
}

/// The board picker's view state: the shared picker plus the panel it chooses for. It lives in the
/// panel card and never in the session or the document.
#[derive(Debug, Default)]
pub(crate) struct MaterialPicker {
    picker: ItemPicker,
    source: BoardSource,
    panel: Option<Id>,
}

impl MaterialPicker {
    /// Opens the picker for `panel`, starting on the panel's current material.
    pub(crate) fn open(&mut self, panel: Id, current: Option<ItemId>) {
        self.picker.open(current);
        self.source = BoardSource::default();
        self.panel = Some(panel);
    }

    /// Sets the panel name the title names while the picker is open.
    pub(crate) fn set_target(&mut self, target: Option<String>) {
        self.picker.set_target(target);
    }

    /// Closes the picker without choosing anything.
    pub(crate) fn close(&mut self) {
        self.picker.close();
        self.panel = None;
    }

    /// Whether the picker is up.
    pub(crate) const fn is_open(&self) -> bool {
        self.picker.is_open()
    }

    /// The panel the picker chooses for, while it is up.
    pub(crate) const fn panel(&self) -> Option<Id> {
        self.panel
    }

    /// The rectangle the picker covered on the last frame it drew, for `Chrome::covers`.
    pub(crate) const fn rect(&self) -> Option<Rect> {
        self.picker.rect()
    }

    /// Draws the board picker over `scene` and answers the panel and record a person picked.
    pub(crate) fn show(&mut self, ctx: &Context, catalogue: &Catalogue, scene: Rect) -> Option<(Id, ItemId)> {
        let chosen = self.picker.show(ctx, catalogue, scene, &mut self.source)?;
        let panel = self.panel?;
        Some((panel, chosen))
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
#[allow(dead_code)]
fn visible_boards(
    catalogue: &Catalogue,
    family: Option<KindCode>,
    query: &str,
    filter: &BoardFilter,
) -> Vec<BoardView> {
    board_rows(catalogue, family, query, accept_all).into_iter().filter(|board| filter.matches(board)).collect()
}

/// The width of the boards-source combo, in points.
const BOARDS_COMBO_WIDTH: f32 = 136.0;

/// The filter bar under the picker title: thickness range, minimum sheet size, decor, stock group
/// and the catalogue/plain-board choice. Every caption stays grouped with its own explicit input
/// box on one line; it returns whether any field changed.
fn board_filter_bar(ui: &mut Ui, filter: &mut BoardFilter, lang: Lang) -> bool {
    let mut changed = false;
    let thickness_label = Message::PropertyThickness.text(lang);
    let sheet_length_label = Message::MaterialFilterSheetLength.text(lang);
    let sheet_width_label = Message::MaterialFilterSheetWidth.text(lang);
    let colour_label = Message::Colour.text(lang);
    let colour_hint = Message::MaterialFilterColourHint.text(lang);
    let group_label = Message::MaterialFilterGroup.text(lang);
    let group_hint = Message::MaterialFilterGroupHint.text(lang);
    let boards_label = Message::MaterialFilterBoards.text(lang);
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
                egui::Id::unique("material_filter_thickness_min"),
                &mut filter.thickness_min,
                any,
                NUM_FIELD_WIDTH,
            )
            .changed();
            filter_caption(ui, range_label);
            dirty |= picker_input(
                ui,
                egui::Id::unique("material_filter_thickness_max"),
                &mut filter.thickness_max,
                any,
                NUM_FIELD_WIDTH,
            )
            .changed();
            filter_caption(ui, unit);
            dirty
        });
        let width = field_group_width(ui, sheet_length_label, SHEET_FIELD_WIDTH, Some(unit));
        changed |= filter_group(ui, width, |ui| {
            filter_caption(ui, sheet_length_label);
            let dirty = picker_input(
                ui,
                egui::Id::unique("material_filter_sheet_length"),
                &mut filter.sheet_length,
                any,
                SHEET_FIELD_WIDTH,
            )
            .changed();
            filter_caption(ui, unit);
            dirty
        });
        let width = field_group_width(ui, sheet_width_label, SHEET_FIELD_WIDTH, Some(unit));
        changed |= filter_group(ui, width, |ui| {
            filter_caption(ui, sheet_width_label);
            let dirty = picker_input(
                ui,
                egui::Id::unique("material_filter_sheet_width"),
                &mut filter.sheet_width,
                any,
                SHEET_FIELD_WIDTH,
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
                egui::Id::unique("material_filter_colour"),
                &mut filter.colour,
                colour_hint,
                TEXT_FIELD_WIDTH,
            )
            .changed()
        });
        let width = field_group_width(ui, group_label, TEXT_FIELD_WIDTH, None);
        changed |= filter_group(ui, width, |ui| {
            filter_caption(ui, group_label);
            picker_input(ui, egui::Id::unique("material_filter_group"), &mut filter.group, group_hint, TEXT_FIELD_WIDTH)
                .changed()
        });
        let width = field_group_width(ui, boards_label, BOARDS_COMBO_WIDTH, None);
        changed |= filter_group(ui, width, |ui| {
            filter_caption(ui, boards_label);
            let before = filter.built_in;
            let combo = egui::ComboBox::from_id_salt("material_filter_built_in")
                .width(BOARDS_COMBO_WIDTH)
                .height(ROW_HEIGHT)
                .truncate()
                .selected_text(filter.built_in.label(lang))
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut filter.built_in,
                        BuiltInFilter::Any,
                        Message::MaterialFilterAll.text(lang),
                    );
                    ui.selectable_value(
                        &mut filter.built_in,
                        BuiltInFilter::Catalogue,
                        Message::MaterialFilterCatalogue.text(lang),
                    );
                    ui.selectable_value(
                        &mut filter.built_in,
                        BuiltInFilter::Plain,
                        Message::MaterialFilterPlain.text(lang),
                    );
                });
            let evidence = if combo.response.has_focus() {
                Stroke::new(1.5, theme::accent(ui))
            } else if combo.response.hovered() {
                Stroke::new(1.0, theme::text_dim(ui))
            } else {
                Stroke::new(1.0, theme::line(ui))
            };
            ui.painter().rect_stroke(
                combo.response.rect,
                egui::CornerRadius::same(theme::RADIUS),
                evidence,
                egui::StrokeKind::Inside,
            );
            filter.built_in != before
        });
        if filter.active() && ui.small_button(Message::MaterialFilterClear.text(lang)).clicked() {
            filter.clear();
            changed = true;
        }
    });
    changed
}

/// The colour chip of a board: a known decor colour, otherwise the decor's or name's initial.
fn board_swatch(board: &BoardView) -> PickerSwatch {
    if let Some(fill) = board.color.as_deref().and_then(crate::catalogue::decor_colour) {
        return PickerSwatch { fill: Some(fill), initial: None };
    }
    let source = board.color.as_deref().unwrap_or(&board.name);
    let initial = source.chars().find(|letter| letter.is_alphanumeric()).map(|letter| {
        let mut upper = letter.to_uppercase();
        upper.next().map_or_else(String::new, |letter| letter.to_string())
    });
    PickerSwatch { fill: None, initial }
}

/// The preview on the right: the highlighted record's own facts, never a value it does not carry.
fn board_preview(catalogue: &Catalogue, id: ItemId, lang: Lang) -> Option<PickerPreview> {
    let board = catalogue.board(id)?;
    let mut lines = Vec::new();
    let kind = catalogue
        .item(board.id)
        .and_then(|item| catalogue.kinds().get(item.kind()))
        .map(|kind| kind_label(kind.slug().as_str(), kind.label(), lang))
        .unwrap_or_default();
    lines.push(PickerLine { caption: Message::MaterialPickerKind.text(lang).to_owned(), value: kind });
    lines.push(PickerLine {
        caption: Message::PropertyThickness.text(lang).to_owned(),
        value: board.thickness.to_string(),
    });
    if let Some(color) = board.color.clone() {
        lines.push(PickerLine { caption: Message::PropertyDecor.text(lang).to_owned(), value: color });
    }
    if let Some(group) = board.group.clone() {
        lines.push(PickerLine { caption: Message::MaterialPickerGroup.text(lang).to_owned(), value: group });
    }
    if let Some(sheet) = board.sheet {
        let size = Message::MaterialPickerSheetSize.with(lang, [sheet.length, sheet.width]);
        lines.push(PickerLine { caption: Message::MaterialPickerSheet.text(lang).to_owned(), value: size });
    }
    let note = board.built_in.then(|| Message::MaterialPickerBuiltIn.text(lang).to_owned());
    let swatch = Some(board_swatch(&board));
    Some(PickerPreview { name: board.name, swatch, lines, note })
}

/// The preview wrapper the board tests read directly.
#[allow(dead_code)]
fn show_preview(ui: &mut Ui, catalogue: &Catalogue, board: Option<ItemId>, lang: Lang) {
    let content = board.and_then(|id| board_preview(catalogue, id, lang));
    crate::item_picker::show_preview(ui, content.as_ref(), Message::MaterialPickerPreview.text(lang));
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use catalog::Catalogue;
    use text::Lang;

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
        let all = visible_boards(&catalogue, None, "", &BoardFilter::default());
        assert_eq!(all.len(), 3, "the three boards the directory holds: {all:?}");
        assert!(all.iter().all(|board| board.name != "White edge"), "a band is never offered as a board");

        let chipboard = families(&catalogue, Lang::En)
            .into_iter()
            .find(|(_, label)| label == "Chipboard")
            .map(|(code, _)| code)
            .expect("the chipboard family");
        let family = visible_boards(&catalogue, Some(chipboard), "", &BoardFilter::default());
        assert_eq!(family.len(), 2, "the family filter keeps the two chipboards: {family:?}");
        assert!(family.iter().all(|board| board.name.contains("chipboard")));

        let matched = visible_boards(&catalogue, None, "oak", &BoardFilter::default());
        assert_eq!(matched.iter().map(|board| board.name.as_str()).collect::<Vec<_>>(), vec!["Oak chipboard"]);
        assert!(visible_boards(&catalogue, None, "nothing", &BoardFilter::default()).is_empty(), "no match is no row");
    }

    #[test]
    fn the_starter_three_millimetre_hdf_back_is_offered_as_a_board() {
        // U252, O52: the panel card's picker must reach the 3 mm HDF back record so a linked back
        // can be chosen without typing a thickness that would clear the link.
        let directory = catalog::default_catalogue().expect("the starter package");
        let rows = visible_boards(&directory, None, "3 mm", &BoardFilter::default());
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
        let all = visible_boards(&directory, None, "", &BoardFilter::default());
        assert!(all.iter().any(|board| board.built_in), "the program's plain boards are offered: {all:?}");
        let chipboard = families(&directory, Lang::En)
            .into_iter()
            .find(|(_, label)| label == "Chipboard")
            .map(|(code, _)| code)
            .expect("the chipboard family");
        let family = visible_boards(&directory, Some(chipboard), "", &BoardFilter::default());
        assert!(family.iter().any(|board| board.built_in), "a plain board belongs to its kind: {family:?}");
        assert!(
            family.iter().all(|board| board.name.to_lowercase().contains("chipboard") || board.name.contains("18 mm"))
        );
        let matched = visible_boards(&directory, None, "chipboard 18", &BoardFilter::default());
        assert!(matched.iter().any(|board| board.built_in && board.thickness.millimetres_f64() == 18.0));
    }

    #[test]
    fn the_board_configuration_exposes_the_same_rows_and_family_keys() {
        let directory = catalog::default_catalogue().expect("the starter package");
        let source = BoardSource::default();
        let families = source.families(&directory, Lang::En);
        let rows = source.rows(&directory, None, "");
        assert_eq!(rows.len(), visible_boards(&directory, None, "", &BoardFilter::default()).len());
        let chipboard = families
            .iter()
            .find(|family| family.label == "Chipboard")
            .map(|family| family.key)
            .expect("the chipboard family");
        assert_eq!(
            source.rows(&directory, Some(chipboard), "").len(),
            visible_boards(&directory, Some(KindCode::new(1).expect("kind")), "", &BoardFilter::default()).len()
        );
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
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(300.0, 300.0))),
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
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(300.0, 300.0))),
                ..Default::default()
            },
            |ui| show_preview(ui, &catalogue, None, Lang::En),
        );
        empty.textures_delta.clear();
        let texts = painted(&empty.shapes);
        assert!(texts.iter().any(|text| text == "Preview"), "an empty preview says what it is: {texts:?}");
        assert!(!texts.iter().any(|text| text == &board.name), "and invents no record: {texts:?}");
    }

    #[test]
    fn thickness_and_colour_filters_narrow_visible_boards() {
        let directory = catalog::default_catalogue().expect("the starter package");
        let all = visible_boards(&directory, None, "", &BoardFilter::default());
        let thick =
            BoardFilter { thickness_min: "18".to_owned(), thickness_max: "18".to_owned(), ..BoardFilter::default() };
        let only = visible_boards(&directory, None, "", &thick);
        let eighteen = Length::from_millimetres(18).expect("18 mm");
        assert!(!only.is_empty(), "the starter has 18 mm boards");
        assert!(only.len() < all.len(), "thickness narrows the list");
        assert!(only.iter().all(|board| board.thickness == eighteen));
        assert!(only.iter().any(|board| board.name == "Oak veneered chipboard"));
        assert!(only.iter().any(|board| board.built_in), "the plain 18 mm boards follow the same filter");

        let range =
            BoardFilter { thickness_min: "3".to_owned(), thickness_max: "4".to_owned(), ..BoardFilter::default() };
        let thin = visible_boards(&directory, None, "", &range);
        assert!(!thin.is_empty());
        assert!(
            thin.iter()
                .all(|board| board.thickness.millimetres_f64() >= 3.0 && board.thickness.millimetres_f64() <= 4.0)
        );
        assert!(thin.iter().any(|board| board.name == "HDF back sheet 3 mm"));

        let colour = BoardFilter { colour: "oak".to_owned(), ..BoardFilter::default() };
        let oak = visible_boards(&directory, None, "", &colour);
        assert_eq!(oak.iter().map(|board| board.name.as_str()).collect::<Vec<_>>(), vec!["Oak veneered chipboard"]);
    }

    #[test]
    fn filters_combine_with_the_text_search_and_plain_boards_follow_them() {
        let directory = catalog::default_catalogue().expect("the starter package");
        let combined = BoardFilter {
            thickness_min: "18".to_owned(),
            thickness_max: "18".to_owned(),
            colour: "oak".to_owned(),
            ..BoardFilter::default()
        };
        assert_eq!(visible_boards(&directory, None, "chipboard", &combined).len(), 1);
        assert!(
            visible_boards(&directory, None, "white", &combined).is_empty(),
            "text search and the property filters narrow together"
        );

        let plain = BoardFilter {
            thickness_min: "18".to_owned(),
            thickness_max: "18".to_owned(),
            built_in: BuiltInFilter::Plain,
            ..BoardFilter::default()
        };
        let rows = visible_boards(&directory, None, "", &plain);
        assert!(!rows.is_empty(), "the program's plain 18 mm boards are offered");
        assert!(rows.iter().all(|board| board.built_in && board.thickness.millimetres_f64() == 18.0));
        assert!(rows.iter().any(|board| board.name.contains("Chipboard")));

        let catalogue_only = BoardFilter {
            thickness_min: "18".to_owned(),
            thickness_max: "18".to_owned(),
            colour: "oak".to_owned(),
            built_in: BuiltInFilter::Catalogue,
            ..BoardFilter::default()
        };
        let rows = visible_boards(&directory, None, "oak", &catalogue_only);
        assert_eq!(rows.len(), 1);
        assert!(rows.iter().all(|board| !board.built_in));

        let plain_colour =
            BoardFilter { colour: "oak".to_owned(), built_in: BuiltInFilter::Plain, ..BoardFilter::default() };
        assert!(
            visible_boards(&directory, None, "", &plain_colour).is_empty(),
            "a plain board has no decor and is excluded by a decor filter"
        );
    }

    #[test]
    fn sheet_and_group_filters_read_the_records_own_facts() {
        let directory = catalog::default_catalogue().expect("the starter package");
        let sheet =
            BoardFilter { sheet_length: "2800".to_owned(), sheet_width: "2070".to_owned(), ..BoardFilter::default() };
        let rows = visible_boards(&directory, None, "", &sheet);
        assert!(!rows.is_empty(), "the starter boards carry the 2800 x 2070 sheet");
        assert!(rows.iter().all(|board| {
            board.sheet.is_some_and(|sheet| {
                sheet.length.millimetres_f64() >= 2800.0 && sheet.width.millimetres_f64() >= 2070.0
            })
        }));
        assert!(rows.iter().all(|board| !board.built_in), "plain boards have no sheet and are excluded");
        let too_wide = BoardFilter { sheet_width: "2500".to_owned(), ..BoardFilter::default() };
        assert!(visible_boards(&directory, None, "", &too_wide).is_empty());

        let group = BoardFilter { group: "hdf".to_owned(), ..BoardFilter::default() };
        let rows = visible_boards(&directory, None, "", &group);
        assert_eq!(rows.len(), 2, "the two HDF records carry the hdf stock group: {rows:?}");
        assert!(rows.iter().all(|board| board.group.as_deref().is_some_and(|group| group.contains("hdf"))));

        let oak = ItemId::new(1, 1).expect("the oak board id");
        let preview = board_preview(&directory, oak, Lang::En).expect("an oak preview");
        assert!(
            preview.lines.iter().any(|line| line.caption == "Stock group" && line.value == "chipboard-18-oak"),
            "the preview carries the stock group: {preview:?}"
        );
        assert!(preview.swatch.as_ref().is_some_and(|swatch| swatch.fill.is_some()), "the oak chip is coloured");
    }

    #[test]
    fn board_swatches_use_known_decor_colours_and_initials_without_assets() {
        let directory = catalog::default_catalogue().expect("the starter package");
        let oak = directory.board(ItemId::new(1, 1).expect("the oak board id")).expect("an oak board");
        assert_eq!(board_swatch(&oak).fill, Some([176, 128, 72]), "an oak decor word is a known colour");
        let plain = directory.plain_boards().next().expect("a plain board");
        let swatch = board_swatch(&plain);
        assert!(swatch.fill.is_none(), "a plain board has no decor colour");
        assert_eq!(swatch.initial.as_deref(), Some("H"), "so it reads by its initial");
    }

    #[test]
    fn arrow_keys_move_the_board_preview_and_enter_picks_it() {
        let directory = catalog::default_catalogue().expect("the starter package");
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, Lang::En);
        let scene = Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(900.0, 700.0));
        let rows = BoardSource::default().rows(&directory, None, "");
        assert!(rows.len() >= 2, "the starter has several boards");
        let panel = Id::new(1).expect("a panel id");
        let key = |key: egui::Key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let frame = |picker: &mut MaterialPicker, context: &egui::Context, events: Vec<egui::Event>| {
            let mut chosen = None;
            let mut output =
                context.run_ui(egui::RawInput { screen_rect: Some(scene), events, ..Default::default() }, |ui| {
                    chosen = picker.show(ui.ctx(), &directory, scene);
                });
            output.textures_delta.clear();
            chosen
        };

        let mut picker = MaterialPicker::default();
        picker.open(panel, None);
        let mut chosen = frame(&mut picker, &context, Vec::new());
        chosen = frame(&mut picker, &context, Vec::new()).or(chosen);
        assert!(chosen.is_none(), "opening writes nothing");
        frame(&mut picker, &context, vec![key(egui::Key::ArrowDown)]);
        let picked = frame(&mut picker, &context, vec![key(egui::Key::Enter)]);
        assert_eq!(
            picked,
            Some((panel, rows[1].id)),
            "ArrowDown moves the preview to the second row and Enter picks it"
        );

        picker.open(panel, None);
        frame(&mut picker, &context, Vec::new());
        frame(&mut picker, &context, vec![key(egui::Key::ArrowDown)]);
        frame(&mut picker, &context, vec![key(egui::Key::ArrowUp)]);
        let picked = frame(&mut picker, &context, vec![key(egui::Key::Enter)]);
        assert_eq!(picked, Some((panel, rows[0].id)), "ArrowUp moves the preview back to the first row");
    }

    #[test]
    fn escape_clears_board_filters_before_closing() {
        let directory = catalog::default_catalogue().expect("the starter package");
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, Lang::En);
        let scene = Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(900.0, 700.0));
        let panel = Id::new(1).expect("a panel id");
        let mut picker = MaterialPicker::default();
        picker.open(panel, None);
        picker.source.filters.colour = "oak".to_owned();
        let draw = |picker: &mut MaterialPicker, context: &egui::Context, events: Vec<egui::Event>| {
            let mut output =
                context.run_ui(egui::RawInput { screen_rect: Some(scene), events, ..Default::default() }, |ui| {
                    let _ = picker.show(ui.ctx(), &directory, scene);
                });
            output.textures_delta.clear();
        };
        draw(&mut picker, &context, Vec::new());
        let escape = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        draw(&mut picker, &context, vec![escape.clone()]);
        assert!(picker.is_open(), "the first Escape clears the board filter and keeps the browser up");
        assert!(!picker.source.filters.active(), "the board filter was cleared");
        draw(&mut picker, &context, vec![escape]);
        assert!(!picker.is_open(), "the second Escape closes the browser");
    }
}
