//! The milling section of the panel card.
//!
//! A milling is a cutter following the panel's outline: the tool's radius is the radius the outline
//! comes back with, which is why the record names a catalogue cutter and not a size. The section
//! edits the pass's depth and the offset its axis runs at, and names the cutter the record carries;
//! choosing one from the park is the picker's work and waits for the catalogue's tool query.

use egui::Ui;
use model::{Id, MachiningId, Milling};
use text::Message;
use units::Length;

use crate::panel_card::{millimetre_field, positive_length};

/// What the milling section wants after one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MillingEdit {
    /// Replacement parameters when a field committed a change.
    pub(crate) params: Option<Milling>,
}

/// Draws the milling body and reports edited parameters.
pub(crate) fn show(
    ui: &mut Ui,
    _panel_id: Id,
    _machining: MachiningId,
    milling: &Milling,
    thickness: Length,
) -> MillingEdit {
    let lang = crate::language(ui.ctx());
    let limit = thickness.millimetres_f64().max(0.1);
    let mut depth = milling.depth();
    let mut offset = milling.offset();
    let mut committed = false;
    ui.horizontal(|ui| {
        ui.label(Message::GrooveCutter.with(lang, [milling.cutter().to_string()]));
        ui.label(Message::FieldDepth.text(lang));
        if let Some(value) = millimetre_field(ui, depth, 0.1..=limit).0.and_then(positive_length) {
            depth = value;
            committed = true;
        }
        ui.label(Message::ToolOffset.text(lang));
        if let Some(value) = millimetre_field(ui, offset, 0.0..=10_000.0).0.and_then(positive_length) {
            offset = value;
            committed = true;
        }
    });
    if !committed {
        return MillingEdit::default();
    }
    let params = Milling::new(milling.cutter(), depth, offset);
    MillingEdit { params: (params != *milling).then_some(params) }
}
