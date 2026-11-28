//! The fastener-line section of the panel card.
//!
//! A fastener row removes nothing: it names the record the shop screws in and the stretch of one end
//! it runs along, and both the positions and the bores follow from that record (ADR 0150,
//! `docs/domain/technology.md` §3). The section therefore edits four things and no geometry: the
//! record, which end the row is measured from, how far it starts inside that end, and whether it runs
//! a length or up to a clearance before the far end.
//!
//! The record list is the whole directory today. It narrows when the catalogue answers a query by
//! class (O17, O26): a fastener is a record whose class makes it a fitting, and that class does not
//! exist yet. A record the directory no longer carries keeps its id in the row and says so, exactly
//! as a milling's cutter does, so the number never disappears from the document.

use catalog::Catalogue;
use egui::{ComboBox, Ui};
use model::{FastenEnd, FastenSpan, Fastening, Id, ItemId, MachiningId};
use text::Message;
use units::Length;

use crate::panel_card::{millimetre_field, positive_length};

/// What the fastener section wants after one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FastenEdit {
    /// Replacement parameters when a field or the picker committed a change.
    pub(crate) params: Option<Fastening>,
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
pub(crate) fn show(
    ui: &mut Ui,
    panel_id: Id,
    machining: MachiningId,
    fastening: &Fastening,
    catalogue: &Catalogue,
) -> FastenEdit {
    let lang = crate::language(ui.ctx());
    let (from, inset, extent) = parts(fastening.span());
    let mut fastener = fastening.fastener();
    let mut row_end = from;
    let mut row_inset = inset;
    let mut mode = extent.map_or(SpanMode::Whole, |(mode, _)| mode);
    let mut run = extent.map_or(Length::from_micrometres(100_000), |(_, length)| length);
    let mut committed = false;

    ui.horizontal(|ui| {
        ui.label(Message::FieldFastener.text(lang));
        if let Some(chosen) = fastener_picker(ui, panel_id, machining, fastening.fastener(), catalogue) {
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
        return FastenEdit::default();
    }
    let span = match mode {
        SpanMode::Whole => FastenSpan::Whole,
        SpanMode::Bounded => FastenSpan::Bounded { from: row_end, inset: row_inset, length: run },
        SpanMode::Cleared => FastenSpan::Cleared { from: row_end, inset: row_inset, clearance: run },
    };
    let params = Fastening::new(fastener, span);
    FastenEdit { params: (params != *fastening).then_some(params) }
}

/// Every record the directory carries, and the row's own record when the directory lost it.
///
/// A fastener is not a tool: it has no class trait of its own yet, so the list is the directory's
/// whole table and the workshop's own naming is the filter. A record that is gone keeps its id as the
/// current choice and the sentence that says so, so the picker can replace it without the number
/// vanishing from the panel.
fn fastener_picker(
    ui: &mut Ui,
    panel_id: Id,
    machining: MachiningId,
    current: ItemId,
    catalogue: &Catalogue,
) -> Option<ItemId> {
    let lang = crate::language(ui.ctx());
    let selected = match catalogue.item(current) {
        Some(item) => item.name().to_owned(),
        None => Message::FastenerMissing.with(lang, [current.to_string()]),
    };
    let mut chosen = None;
    ComboBox::from_id_salt(("fasten_record", panel_id.get(), machining.get())).selected_text(selected).show_ui(
        ui,
        |ui| {
            for item in catalogue.items() {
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
