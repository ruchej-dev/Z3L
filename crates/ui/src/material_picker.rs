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
use egui::{Context, Rect, Ui};
use model::{Id, ItemId};
use text::{Lang, Message};

use crate::catalogue::kind_label;
use crate::item_picker::{
    FamilyKey, ItemPicker, PickerFamily, PickerLine, PickerPreview, PickerRow, PickerSource, PickerWords, accept_all,
    board_rows, family_kind, kind_family,
};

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

/// The board configuration: the catalogue's sheet records and the program's plain boards.
#[derive(Clone, Copy)]
pub(crate) struct BoardSource {
    /// An optional property predicate applied after the sheet-family and text filters.
    pub predicate: crate::item_picker::Predicate,
}

impl Default for BoardSource {
    fn default() -> Self {
        Self { predicate: accept_all }
    }
}

impl BoardSource {
    /// A board source that also keeps only records satisfying `predicate`.
    #[allow(dead_code)]
    pub(crate) fn with_predicate(predicate: crate::item_picker::Predicate) -> Self {
        Self { predicate }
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
            .map(|board| PickerRow {
                id: board.id,
                name: board.name,
                family: catalogue.item(board.id).map(|item| kind_family(item.kind())),
            })
            .collect()
    }

    fn preview(&self, catalogue: &Catalogue, id: ItemId, lang: Lang) -> Option<PickerPreview> {
        board_preview(catalogue, id, lang)
    }
}

/// The board picker's view state: the shared picker plus the panel it chooses for. It lives in the
/// panel card and never in the session or the document.
#[derive(Debug, Default)]
pub(crate) struct MaterialPicker {
    picker: ItemPicker,
    panel: Option<Id>,
}

impl MaterialPicker {
    /// Opens the picker for `panel`, starting on the panel's current material.
    pub(crate) fn open(&mut self, panel: Id, current: Option<ItemId>) {
        self.picker.open(current);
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
        let chosen = self.picker.show(ctx, catalogue, scene, &BoardSource::default())?;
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
fn visible_boards(catalogue: &Catalogue, family: Option<KindCode>, query: &str) -> Vec<BoardView> {
    board_rows(catalogue, family, query, accept_all)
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
    if let Some(sheet) = board.sheet {
        let size = Message::MaterialPickerSheetSize.with(lang, [sheet.length, sheet.width]);
        lines.push(PickerLine { caption: Message::MaterialPickerSheet.text(lang).to_owned(), value: size });
    }
    let note = board.built_in.then(|| Message::MaterialPickerBuiltIn.text(lang).to_owned());
    Some(PickerPreview { name: board.name, lines, note })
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

    #[test]
    fn the_board_configuration_exposes_the_same_rows_and_family_keys() {
        let directory = catalog::default_catalogue().expect("the starter package");
        let source = BoardSource::default();
        let families = source.families(&directory, Lang::En);
        let rows = source.rows(&directory, None, "");
        assert_eq!(rows.len(), visible_boards(&directory, None, "").len());
        let chipboard = families
            .iter()
            .find(|family| family.label == "Chipboard")
            .map(|family| family.key)
            .expect("the chipboard family");
        assert_eq!(
            source.rows(&directory, Some(chipboard), "").len(),
            visible_boards(&directory, Some(KindCode::new(1).expect("kind")), "").len()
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
}
