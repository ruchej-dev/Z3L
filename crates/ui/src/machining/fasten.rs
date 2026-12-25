//! The fastener-line section of the panel card, and the parameter card it opens.
//!
//! A fastener row removes nothing: it names the record the shop screws in and the stretch of one end
//! it runs along, and both the positions and the bores follow from that record (ADR 0150,
//! `docs/domain/technology.md` §3). The section draws one short row per line — the end, a button
//! carrying the record's name and the delete button — and the button opens the parameter card that
//! edits the record, the end, the span mode, the inset and the run or clearance (U147, ADR 0292).
//! The `+` in the section header opens the same card blank and appends a line on confirm.
//!
//! The record list is the directory's **fastener kind**: a screw, a dowel and a connector are
//! records of that kind, and a board, an edge or a cutter is not (X151). A directory that declares no
//! such kind offers nothing and says so, because a board is not a fastener. A record the directory no
//! longer carries keeps its id in the row and says so, exactly as a milling's cutter does, so the
//! number never disappears from the document.

use catalog::{Catalogue, Kind, NomenclatureItem};
use egui::{Button, ComboBox, RichText, ScrollArea, TextEdit, Ui};
use engine::Session;
use model::{
    EdgeRef, FastenEnd, FastenSpan, Fastening, Id, ItemId, MachiningAnchor, Panel, PanelGeometry, PanelType, Project,
};
use text::{Lang, Message};
use units::Length;

use crate::panel_card::positive_length;
use crate::scrub::{self, CommitPolicy, Scrub};
use crate::theme;

/// The kind a workshop files its fasteners under.
///
/// The kind is a package's own row and is named by its slug, so the picker reads the directory
/// rather than a code written here; the starter and the recipe package both call it this (X151).
const FASTENER_KIND: &str = "fastener";

/// The stretch of the end a line runs along, as the card offers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpanMode {
    Whole,
    Bounded,
    Cleared,
}

impl SpanMode {
    const ALL: [Self; 3] = [Self::Whole, Self::Bounded, Self::Cleared];

    const fn label(self) -> Message {
        match self {
            Self::Whole => Message::FastenWhole,
            Self::Bounded => Message::FastenBounded,
            Self::Cleared => Message::FastenCleared,
        }
    }
}

/// The end a row is measured from, as the card offers it.
const ENDS: [FastenEnd; 2] = [FastenEnd::Start, FastenEnd::Finish];

fn end_label(end: FastenEnd) -> Message {
    match end {
        FastenEnd::Start => Message::FastenFromStart,
        FastenEnd::Finish => Message::FastenFromFinish,
    }
}

/// A row's stretch as the first margin, the second number and the end it is measured from.
fn parts(span: FastenSpan) -> (FastenEnd, Length, Option<(SpanMode, Length)>) {
    match span {
        FastenSpan::Whole => (FastenEnd::Start, Length::ZERO, None),
        FastenSpan::Bounded { from, inset, length } => (from, inset, Some((SpanMode::Bounded, length))),
        FastenSpan::Cleared { from, inset, clearance } => (from, inset, Some((SpanMode::Cleared, clearance))),
    }
}

/// The draft the fastener parameter card edits before its one confirm.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FastenDraft {
    /// The record the line is bought as.
    pub(crate) fastener: ItemId,
    /// Which of the three stretches the line uses.
    pub(crate) mode: SpanMode,
    /// The end the stretch is measured from, when it is not the whole end.
    pub(crate) from: FastenEnd,
    /// How far inside the measured end the row starts.
    pub(crate) inset: Length,
    /// The length of a bounded run, or the clearance before the far end.
    pub(crate) run: Length,
    /// The board the line stands against, when a person named one (U159).
    pub(crate) join: Option<Id>,
}

impl FastenDraft {
    /// The draft a recorded line opens with.
    pub(crate) fn of(fastening: &Fastening) -> Self {
        let (from, inset, extent) = parts(fastening.span());
        let (mode, run) = match extent {
            Some((mode, run)) => (mode, run),
            None => (SpanMode::Whole, Length::from_micrometres(100_000)),
        };
        Self { fastener: fastening.fastener(), mode, from, inset, run, join: None }
    }

    /// The blank draft a `+` opens: the first fastener the directory holds and the whole end.
    pub(crate) fn blank(catalogue: &Catalogue) -> Self {
        let fastener = fastener_choices(catalogue).first().map(|item| item.id()).unwrap_or(ItemId::FIRST);
        Self {
            fastener,
            mode: SpanMode::Whole,
            from: FastenEnd::Start,
            inset: Length::ZERO,
            run: Length::from_micrometres(100_000),
            join: None,
        }
    }

    /// The parameters this draft writes.
    pub(crate) fn fastening(&self) -> Fastening {
        let span = match self.mode {
            SpanMode::Whole => FastenSpan::Whole,
            SpanMode::Bounded => FastenSpan::Bounded { from: self.from, inset: self.inset, length: self.run },
            SpanMode::Cleared => FastenSpan::Cleared { from: self.from, inset: self.inset, clearance: self.run },
        };
        Fastening::new(self.fastener, span)
    }
}

/// The name the row's button and the card print for a record.
pub(crate) fn record_name(catalogue: &Catalogue, fastener: ItemId, lang: Lang) -> String {
    match catalogue.item(fastener) {
        Some(item) => item.name().to_owned(),
        None => Message::FastenerMissing.with(lang, [fastener.to_string()]),
    }
}

/// Why the fastener record has no body to draw, when its catalogue record names no model file.
///
/// A record whose model file is recorded draws it through the resolver; this sentence covers the
/// ordinary case of a bought fastener the workshop has not modelled yet, so a card never stays
/// silent about why nothing appears on the board.
pub(crate) fn model_note(session: &Session, fastener: ItemId, lang: Lang) -> Option<String> {
    let record = session.catalogue().item(fastener)?;
    record.part().is_none().then(|| Message::FastenerNoModel.with(lang, [record.name()]))
}

/// The panel and draft one fastener parameter card's fields read and write.
pub(crate) struct FastenFields<'a> {
    pub(crate) panel_id: Id,
    pub(crate) salt: u64,
    pub(crate) anchor: &'a mut MachiningAnchor,
    pub(crate) panel: &'a Panel,
    pub(crate) geometry: Option<&'a PanelGeometry>,
    pub(crate) project: &'a Project,
    pub(crate) catalogue: &'a Catalogue,
    pub(crate) draft: &'a mut FastenDraft,
    pub(crate) join_query: &'a mut String,
    /// Why no fastener body is drawn for the draft's record, when it has no model file.
    pub(crate) model_note: Option<&'a str>,
}

/// The straight length a fastener line has along its anchored end, when the end is measurable.
///
/// A rectangle's bottom and top run along the core's length and its sides along the core's width;
/// a ring segment is refused by the model, so it has no length here (`FastenEdgeUnsupported`).
pub(crate) fn edge_length(panel: &Panel, geometry: Option<&PanelGeometry>, anchor: MachiningAnchor) -> Option<Length> {
    let EdgeRef::Rect { edge } = anchor.as_edge()? else {
        return None;
    };
    let fallback;
    let geometry = match geometry {
        Some(geometry) => geometry,
        None => {
            fallback = panel.geometry_with_fallbacks().ok()?;
            &fallback
        }
    };
    match edge.get() {
        1 | 3 => Some(geometry.core_length()),
        2 | 4 => Some(geometry.core_width()),
        _ => None,
    }
}

/// Draws the four fields of one fastener line inside the parameter card.
///
/// The draft is the document's values until the card is confirmed; this writes only the draft.
pub(crate) fn fields(ui: &mut Ui, fields: FastenFields<'_>) -> bool {
    let FastenFields { panel_id, salt, anchor, panel, geometry, project, catalogue, draft, join_query, model_note } =
        fields;
    let mut open_fastener = false;
    let kind = PanelType::of_panel(panel, project.class(panel_id));
    let lang = crate::language(ui.ctx());
    if let Some(edge) = anchor.as_edge() {
        caption(ui, Message::FieldEnd, lang);
        let ends = super::panel_ends(panel, kind, lang);
        let mut chosen = edge;
        ComboBox::from_id_salt(("fasten_anchor", panel_id.get(), salt))
            .width(ui.available_width())
            .selected_text(super::end_label(&ends, edge, kind, lang))
            .show_ui(ui, |ui| {
                for (option, label) in &ends {
                    if ui.selectable_label(*option == edge, label).clicked() && *option != edge {
                        chosen = *option;
                    }
                }
            });
        if chosen != edge {
            *anchor = MachiningAnchor::edge(chosen);
        }
    }

    caption(ui, Message::FieldFastener, lang);
    let choices = fastener_choices(catalogue);
    if choices.is_empty() {
        ui.label(Message::FastenerNone.text(lang));
    } else {
        let selected = record_name(catalogue, draft.fastener, lang);
        let response = ui.add(
            Button::new(RichText::new(selected.clone()))
                .truncate()
                .min_size(egui::vec2(ui.available_width(), crate::scrub::FIELD_HEIGHT)),
        );
        if response.on_hover_text(Message::FastenerPickerTitle.text(lang)).clicked() {
            open_fastener = true;
        }
    }

    if let Some(edge) = anchor.as_edge().filter(|edge| matches!(edge, EdgeRef::Rect { .. })) {
        let boards = project.standing_against(panel_id, edge);
        if !boards.is_empty() {
            caption(ui, Message::JointSecondField, lang);
            ui.add(
                TextEdit::singleline(join_query)
                    .id(egui::Id::unique(("fasten_join_search", panel_id.get(), salt)))
                    .hint_text(Message::JointSecondSearch.text(lang))
                    .desired_width(f32::INFINITY),
            );
            let needle = join_query.trim().to_lowercase();
            let mut matched = 0usize;
            ScrollArea::vertical().id_salt(("fasten_join_boards", panel_id.get(), salt)).max_height(120.0).show(
                ui,
                |ui| {
                    if ui.selectable_label(draft.join.is_none(), Message::JointSecondNone.text(lang)).clicked()
                        && draft.join.is_some()
                    {
                        draft.join = None;
                    }
                    for board in &boards {
                        let Some(node) = project.node(*board) else {
                            continue;
                        };
                        if !needle.is_empty()
                            && !node.name().to_lowercase().contains(&needle)
                            && !board.to_string().contains(&needle)
                        {
                            continue;
                        }
                        matched += 1;
                        if ui.selectable_label(draft.join == Some(*board), node.name()).clicked() {
                            draft.join = Some(*board);
                        }
                    }
                },
            );
            if matched == 0 {
                ui.label(RichText::new(Message::JointSecondNoMatch.text(lang)).color(theme::text_dim(ui)));
            }
        } else {
            draft.join = None;
        }
    } else {
        draft.join = None;
    }

    let available = edge_length(panel, geometry, *anchor);
    let edge_supported = anchor.as_edge().is_none_or(|edge| matches!(edge, EdgeRef::Rect { .. }));
    let hint = available.map(|available| {
        Message::FastenBoundsHint.with(lang, [available.millimetres_text(), available.millimetres_text()])
    });
    let fit_before = available.is_none_or(|available| draft.fastening().span().along(available).is_some());

    caption(ui, Message::FieldSpan, lang);
    let mut mode = draft.mode;
    ComboBox::from_id_salt(("fasten_span", panel_id.get(), salt))
        .width(ui.available_width())
        .selected_text(mode.label().text(lang))
        .show_ui(ui, |ui| {
            for option in SpanMode::ALL {
                if ui.selectable_label(mode == option, option.label().text(lang)).clicked() && mode != option {
                    mode = option;
                }
            }
        });
    draft.mode = mode;

    if draft.mode != SpanMode::Whole {
        caption(ui, Message::FastenMeasuredFrom, lang);
        let mut from = draft.from;
        ComboBox::from_id_salt(("fasten_end", panel_id.get(), salt))
            .width(ui.available_width())
            .selected_text(end_label(from).text(lang))
            .show_ui(ui, |ui| {
                for option in ENDS {
                    if ui.selectable_label(from == option, end_label(option).text(lang)).clicked() && from != option {
                        from = option;
                    }
                }
            });
        draft.from = from;

        let limit = available.map_or(100_000.0, |available| available.millimetres_f64().max(0.001));
        caption(ui, Message::FieldInset, lang);
        length_field(ui, &mut draft.inset, 0.0..=limit, true, !fit_before, hint.as_deref());
        let label = match draft.mode {
            SpanMode::Cleared => Message::FieldClearance,
            SpanMode::Bounded | SpanMode::Whole => Message::FieldRun,
        };
        caption(ui, label, lang);
        length_field(ui, &mut draft.run, 0.1..=limit, false, !fit_before, hint.as_deref());
    }
    if let Some(hint) = &hint {
        ui.add(egui::Label::new(RichText::new(hint).color(theme::text_dim(ui))).wrap());
    }
    if let Some(note) = model_note {
        ui.add(egui::Label::new(RichText::new(note).color(theme::warn(ui))).wrap());
    }
    if !edge_supported {
        ui.add(
            egui::Label::new(RichText::new(Message::FastenEdgeUnsupported.text(lang)).color(theme::danger(ui))).wrap(),
        );
    } else if let Some(available) = available
        && draft.fastening().span().along(available).is_none()
    {
        ui.add(
            egui::Label::new(
                RichText::new(Message::FastenSpanTooLong.with(lang, [available.millimetres_text()]))
                    .color(theme::danger(ui)),
            )
            .wrap(),
        );
    }
    open_fastener
}

/// One caption above a control, so a narrow card reads as one column of labelled fields.
fn caption(ui: &mut Ui, message: Message, lang: Lang) {
    ui.add_space(2.0);
    ui.label(RichText::new(message.text(lang)).color(theme::text_dim(ui)));
}

/// One length field of the card draft; a live drag updates the draft and confirm writes it once.
fn length_field(
    ui: &mut Ui,
    value: &mut Length,
    range: std::ops::RangeInclusive<f64>,
    allow_zero: bool,
    invalid: bool,
    hint: Option<&str>,
) {
    let mut millimetres = value.millimetres_f64();
    let outcome = Scrub::new(&mut millimetres)
        .speed(0.5)
        .range(range)
        .decimals(3)
        .unit("mm")
        .parse(scrub::parse_millimetres)
        .policy(CommitPolicy::Live)
        .invalid(invalid)
        .show(ui);
    if let Some(hint) = hint {
        outcome.response.on_hover_text(hint);
    }
    let valid = if allow_zero {
        scrub::millimetres(millimetres).filter(|length| !length.is_negative())
    } else {
        positive_length(millimetres)
    };
    if let Some(valid) = valid {
        *value = valid;
    }
}

/// The directory's fasteners, in id order.
///
/// The kind is the filter and the class is not: a package's records need not be classed, while the
/// kind is what its manifest declares and what its rows name. So a board, an edge and a cutter stay
/// out of a fastener line's picker whatever their class says (X151).
fn fastener_choices(catalogue: &Catalogue) -> Vec<&NomenclatureItem> {
    catalogue
        .kinds()
        .by_slug(FASTENER_KIND)
        .map(Kind::code)
        .map(|kind| catalogue.items_of_kind(kind).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn millimetres(value: i64) -> Length {
        Length::from_millimetres(value).expect("millimetres")
    }

    #[test]
    fn the_three_stretches_read_back_as_the_numbers_they_carry() {
        let whole = parts(FastenSpan::Whole);
        assert_eq!(whole, (FastenEnd::Start, Length::ZERO, None));

        let span = FastenSpan::Bounded { from: FastenEnd::Finish, inset: millimetres(5), length: millimetres(200) };
        assert_eq!(parts(span), (FastenEnd::Finish, millimetres(5), Some((SpanMode::Bounded, millimetres(200)))));

        let span = FastenSpan::Cleared { from: FastenEnd::Start, inset: millimetres(100), clearance: millimetres(30) };
        assert_eq!(parts(span), (FastenEnd::Start, millimetres(100), Some((SpanMode::Cleared, millimetres(30)))));
    }

    #[test]
    fn a_draft_reads_back_the_fastening_it_was_made_from() {
        let id = ItemId::new(1, 302).expect("a fastener");
        for span in [
            FastenSpan::Whole,
            FastenSpan::Bounded { from: FastenEnd::Finish, inset: millimetres(12), length: millimetres(180) },
            FastenSpan::Cleared { from: FastenEnd::Start, inset: millimetres(30), clearance: millimetres(20) },
        ] {
            let fastening = Fastening::new(id, span);
            let draft = FastenDraft::of(&fastening);
            assert_eq!(draft.fastening(), fastening, "one round trip keeps the numbers");
        }
    }

    #[test]
    fn the_picker_offers_the_fasteners_and_nothing_of_another_kind() {
        // X151: the row's list was the whole directory — boards, edges, tools and fasteners in one
        // heap. The kind is what a package declares, so it is the filter.
        let directory = catalog::default_catalogue().expect("the starter directory");
        let choices = fastener_choices(&directory);
        let kind = directory.kinds().by_slug(FASTENER_KIND).expect("the fastener kind").code();
        assert!(!choices.is_empty(), "the starter ships a fastener");
        assert_eq!(choices.len(), directory.items_of_kind(kind).count(), "every fastener is offered");
        for item in &choices {
            assert_eq!(item.kind(), kind, "{} is not a fastener", item.name());
        }
        assert!(
            choices.iter().any(|item| item.name().contains("Dowel")),
            "the starter's dowel is there: {:?}",
            choices.iter().map(|item| item.name()).collect::<Vec<_>>()
        );
        // A board and a cutter are in the same directory and are not fasteners.
        for name in ["chipboard", "edge", "bit", "blade"] {
            assert!(
                !choices.iter().any(|item| item.name().to_lowercase().contains(name)),
                "a {name} is not a fastener"
            );
        }
    }

    #[test]
    fn every_mode_and_end_has_words_of_its_own() {
        for mode in SpanMode::ALL {
            assert!(
                !mode.label().text(crate::Lang::Ru).trim().is_empty(),
                "{} has no words",
                mode.label().text(crate::Lang::En)
            );
            assert_ne!(mode.label().text(crate::Lang::En), mode.label().text(crate::Lang::Ru));
        }
        for end in ENDS {
            assert_ne!(end_label(end).text(crate::Lang::En), end_label(end).text(crate::Lang::Ru));
        }
    }
}
