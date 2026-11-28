//! The groove section of the panel card.
//!
//! A groove is a slot in one end of the panel — above all the 4 mm kerf a back sheet sits in. The
//! section edits the slot's own width, its depth in from the end, where it sits across the thickness
//! and how much of the edge it runs along, and reports the four numbers as one replacement, so the
//! command measures the whole slot against the panel before the document changes.

use catalog::{Catalogue, GrooveCut};
use egui::{ComboBox, Ui};
use model::{Groove, GrooveSpan, Id, MachiningId};
use text::Message;
use units::Length;

use crate::panel_card::{millimetre_field, positive_length};
use crate::theme;

/// What the groove section wants after one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct GrooveEdit {
    /// Replacement parameters when a field committed a change.
    pub(crate) params: Option<Groove>,
}

/// How much of the edge the slot runs along.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpanMode {
    Whole,
    Part,
}

impl SpanMode {
    const ALL: [Self; 2] = [Self::Whole, Self::Part];

    const fn label(self) -> Message {
        match self {
            Self::Whole => Message::GrooveWholeEdge,
            Self::Part => Message::GroovePartEdge,
        }
    }

    const fn of(span: GrooveSpan) -> Self {
        match span {
            GrooveSpan::Through => Self::Whole,
            GrooveSpan::Bounded { .. } => Self::Part,
        }
    }
}

/// Draws what the park does with this slot: a blade's one pass, a bit's passes, or no tool at all.
///
/// The document stores no tool for a slot, so the answer is derived from the width and the park every
/// time the card is drawn — a park that gained a suitable blade changes the sentence without the
/// document changing (`docs/domain/technology.md` §4).
fn show_park(ui: &mut Ui, width: Length, catalogue: &Catalogue) {
    let lang = crate::language(ui.ctx());
    ui.horizontal(|ui| {
        ui.label(Message::GrooveCutBy.text(lang));
        match catalogue.groove_cut(width) {
            Some(GrooveCut::Saw { tool }) => park_answer(ui, 1, tool, catalogue, lang),
            Some(GrooveCut::Router { tool, passes }) => {
                park_answer(ui, usize::try_from(passes).unwrap_or(usize::MAX), tool, catalogue, lang);
            }
            None => {
                ui.colored_label(theme::warn(ui), Message::GrooveNoTool.with(lang, [width.to_string()]));
            }
        }
    });
}

/// One answer: how many passes, and the tool they are made with.
fn park_answer(ui: &mut Ui, passes: usize, tool: model::ItemId, catalogue: &Catalogue, lang: crate::Lang) {
    let counted = Message::counted(passes, Message::GroovePassOne, Message::GroovePassFew, Message::GroovePassMany);
    ui.label(counted.text(lang));
    match catalogue.tool(tool) {
        Some(view) => ui.label(view.name),
        None => ui.label(Message::CutterMissing.with(lang, [tool.to_string()])),
    };
}

/// Draws the groove body and reports edited parameters.
pub(crate) fn show(
    ui: &mut Ui,
    panel_id: Id,
    machining: MachiningId,
    groove: &Groove,
    thickness: Length,
    catalogue: &Catalogue,
) -> GrooveEdit {
    let lang = crate::language(ui.ctx());
    let limit = thickness.millimetres_f64().max(0.1);
    let mut width = groove.width();
    let mut depth = groove.depth();
    let mut offset = groove.offset();
    let mut span = groove.span();
    let mut committed = false;
    ui.horizontal(|ui| {
        ui.label(Message::FieldWidth.text(lang));
        if let Some(value) = millimetre_field(ui, width, 0.1..=limit).0.and_then(positive_length) {
            width = value;
            committed = true;
        }
        ui.label(Message::FieldDepth.text(lang));
        if let Some(value) = millimetre_field(ui, depth, 0.1..=10_000.0).0.and_then(positive_length) {
            depth = value;
            committed = true;
        }
        ui.label(Message::GrooveFromFaceB.text(lang));
        let (offset_text, _) = millimetre_field(ui, offset, 0.0..=limit);
        if let Some(value) = offset_text.and_then(positive_length) {
            offset = value;
            committed = true;
        }
    });
    let current = SpanMode::of(span);
    let mut mode = current;
    ui.horizontal(|ui| {
        ui.label(Message::GrooveWholeEdge.text(lang));
        ComboBox::from_id_salt(("groove_span", panel_id.get(), machining.get()))
            .selected_text(current.label().text(lang))
            .show_ui(ui, |ui| {
                for option in SpanMode::ALL {
                    if ui.selectable_label(mode == option, option.label().text(lang)).clicked() && mode != option {
                        mode = option;
                        committed = true;
                    }
                }
            });
        if mode == SpanMode::Part {
            let run = match span {
                GrooveSpan::Bounded { length } => length,
                GrooveSpan::Through => Length::from_micrometres(100_000),
            };
            if let Some(value) = millimetre_field(ui, run, 0.1..=10_000.0).0.and_then(positive_length) {
                span = GrooveSpan::Bounded { length: value };
                committed = true;
            }
        }
    });
    show_park(ui, groove.width(), catalogue);
    if !committed {
        return GrooveEdit::default();
    }
    let next = match mode {
        SpanMode::Whole => GrooveSpan::Through,
        SpanMode::Part => match span {
            GrooveSpan::Bounded { length } => GrooveSpan::Bounded { length },
            GrooveSpan::Through => GrooveSpan::Bounded { length: Length::from_micrometres(100_000) },
        },
    };
    let params = Groove::new(width, depth, offset, next);
    GrooveEdit { params: (params != *groove).then_some(params) }
}
