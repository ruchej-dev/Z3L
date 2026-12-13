//! The fastener-line section of the panel card.
//!
//! A fastener row removes nothing: it names the record the shop screws in and the stretch of one end
//! it runs along, and both the positions and the bores follow from that record (ADR 0150,
//! `docs/domain/technology.md` §3). The section therefore edits four things and no geometry: the
//! record, which end the row is measured from, how far it starts inside that end, and whether it runs
//! a length or up to a clearance before the far end.
//!
//! The record list is the directory's **fastener kind**: a screw, a dowel and a connector are
//! records of that kind, and a board, an edge or a cutter is not (X151). A directory that declares no
//! such kind offers nothing and says so, because a board is not a fastener. A record the directory no
//! longer carries keeps its id in the row and says so, exactly as a milling's cutter does, so the
//! number never disappears from the document.

use catalog::{Catalogue, Kind, NomenclatureItem};
use egui::{ComboBox, Ui};
use model::{EdgeRef, FastenEnd, FastenSpan, Fastening, Id, ItemId, Machining, MachiningId};
use text::Message;
use units::Length;

use crate::machining::CardContext;
use crate::panel_card::{millimetre_field, positive_length};

/// The kind a workshop files its fasteners under.
///
/// The kind is a package's own row and is named by its slug, so the picker reads the directory
/// rather than a code written here; the starter and the recipe package both call it this (X151).
const FASTENER_KIND: &str = "fastener";

/// What the fastener section wants after one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FastenEdit {
    /// Replacement parameters when a field or the picker committed a change.
    pub(crate) params: Option<Fastening>,
    /// The board a person named for the line to stand against, which makes the line a joint.
    pub(crate) join: Option<Id>,
}

/// The stretch of the end a row runs along, as the card offers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpanMode {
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

/// Draws the fastener body and reports edited parameters.
///
/// The body edits four things and names the board the line stands against: a workshop authors its
/// hardware on the end it drills, and naming the board behind it is what turns the line into the
/// joint the document records (K3's «Крепёж панелей», `docs/domain/fasteners.md` §5, U159).
pub(crate) fn show(ui: &mut Ui, context: &CardContext<'_>, record: &Machining, fastening: &Fastening) -> FastenEdit {
    let lang = crate::language(ui.ctx());
    let panel_id = context.panel_id;
    let machining = record.id();
    let (from, inset, extent) = parts(fastening.span());
    let mut fastener = fastening.fastener();
    let mut row_end = from;
    let mut row_inset = inset;
    let mut mode = extent.map_or(SpanMode::Whole, |(mode, _)| mode);
    let mut run = extent.map_or(Length::from_micrometres(100_000), |(_, length)| length);
    let mut committed = false;
    let mut join = None;

    ui.horizontal(|ui| {
        ui.label(Message::FieldFastener.text(lang));
        if let Some(chosen) = fastener_picker(ui, panel_id, machining, fastening.fastener(), context.catalogue) {
            fastener = chosen;
            committed = true;
        }
        ui.label(Message::FieldSpan.text(lang));
        ComboBox::from_id_salt(("fasten_span", panel_id.get(), machining.get()))
            .selected_text(mode.label().text(lang))
            .show_ui(ui, |ui| {
                for option in SpanMode::ALL {
                    if ui.selectable_label(mode == option, option.label().text(lang)).clicked() && mode != option {
                        mode = option;
                        committed = true;
                    }
                }
            });
    });

    // A line on one of the four straight ends meets the board behind it; a segment of a contour
    // names no face of another board yet, so it offers no picker and stays a line (`plan/debt.md`).
    // A board the end does not touch is not offered at all: naming it would be naming a refusal.
    if let Some(edge) = record.anchor().as_edge().filter(|edge| matches!(edge, EdgeRef::Rect { .. })) {
        let boards = context.project.standing_against(panel_id, edge);
        if !boards.is_empty() {
            ui.horizontal(|ui| {
                ui.label(Message::JointSecondField.text(lang));
                join = join_picker(ui, panel_id, machining, &boards, context.project);
            });
        }
    }

    if mode != SpanMode::Whole {
        ui.horizontal(|ui| {
            ui.label(Message::FastenMeasuredFrom.text(lang));
            ComboBox::from_id_salt(("fasten_end", panel_id.get(), machining.get()))
                .selected_text(end_label(row_end).text(lang))
                .show_ui(ui, |ui| {
                    for option in ENDS {
                        if ui.selectable_label(row_end == option, end_label(option).text(lang)).clicked()
                            && row_end != option
                        {
                            row_end = option;
                            committed = true;
                        }
                    }
                });
            ui.label(Message::FieldInset.text(lang));
            if let Some(value) = millimetre_field(ui, row_inset, 0.0..=100_000.0).0.and_then(positive_length) {
                row_inset = value;
                committed = true;
            }
            let label = match mode {
                SpanMode::Cleared => Message::FieldClearance,
                SpanMode::Bounded | SpanMode::Whole => Message::FieldRun,
            };
            ui.label(label.text(lang));
            if let Some(value) = millimetre_field(ui, run, 0.1..=100_000.0).0.and_then(positive_length) {
                run = value;
                committed = true;
            }
        });
    }

    if !committed {
        return FastenEdit { params: None, join };
    }
    let span = match mode {
        SpanMode::Whole => FastenSpan::Whole,
        SpanMode::Bounded => FastenSpan::Bounded { from: row_end, inset: row_inset, length: run },
        SpanMode::Cleared => FastenSpan::Cleared { from: row_end, inset: row_inset, clearance: run },
    };
    let params = Fastening::new(fastener, span);
    FastenEdit { params: (params != *fastening).then_some(params), join }
}

/// The picker that names the board a fastener line stands against.
///
/// The list is the boards the end really meets, read when the picker opens
/// ([`model::Project::standing_against`]): a run is drilled into the end of one board and bites into
/// the one behind it, and the face the other board contributes is derived from the two frames rather
/// than asked for ([`model::Project::join_fastening`]). The record the line is bought as stays the
/// line's own, so naming a board never changes what is screwed in.
fn join_picker(
    ui: &mut Ui,
    panel_id: Id,
    machining: MachiningId,
    boards: &[Id],
    project: &model::Project,
) -> Option<Id> {
    let lang = crate::language(ui.ctx());
    let mut chosen = None;
    ComboBox::from_id_salt(("fasten_join", panel_id.get(), machining.get()))
        .selected_text(Message::JointSecondNone.text(lang))
        .show_ui(ui, |ui| {
            for board in boards {
                let Some(node) = project.node(*board) else {
                    continue;
                };
                if ui.selectable_label(false, node.name()).clicked() {
                    chosen = Some(*board);
                    break;
                }
            }
        });
    chosen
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

/// The fasteners the directory carries, and the row's own record when it lost it.
///
/// A record that is gone keeps its id as the current choice and the sentence that says so, so the
/// picker can replace it without the number vanishing from the panel. A directory with no fastener
/// kind offers no record and says so in words rather than drawing an empty list.
fn fastener_picker(
    ui: &mut Ui,
    panel_id: Id,
    machining: MachiningId,
    current: ItemId,
    catalogue: &Catalogue,
) -> Option<ItemId> {
    let lang = crate::language(ui.ctx());
    let choices = fastener_choices(catalogue);
    if choices.is_empty() {
        ui.label(Message::FastenerNone.text(lang));
        return None;
    }
    let selected = match catalogue.item(current) {
        Some(item) => item.name().to_owned(),
        None => Message::FastenerMissing.with(lang, [current.to_string()]),
    };
    let mut chosen = None;
    ComboBox::from_id_salt(("fasten_record", panel_id.get(), machining.get())).selected_text(selected).show_ui(
        ui,
        |ui| {
            for item in choices {
                let label = format!("{} · {}", item.name(), item.id());
                if ui.selectable_label(item.id() == current, label).clicked() && item.id() != current {
                    chosen = Some(item.id());
                }
            }
        },
    );
    chosen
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
