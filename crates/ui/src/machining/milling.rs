//! The milling section of the panel card.
//!
//! A milling is a cutter following the panel's outline: the tool's radius is the radius the outline
//! comes back with, which is why the record names a catalogue cutter and not a size. The section
//! edits the pass's depth and the offset its axis runs at, and picks the cutter from the park — the
//! directory's tool query is what tells the card which records are router bits at all.

use catalog::{Catalogue, ToolClass, ToolView};
use egui::{ComboBox, RichText, Ui};
use model::{Id, ItemId, MachiningId, Milling};
use text::Message;

use crate::panel_card::{millimetre_field_hinted, positive_length};
use crate::theme;

/// What the milling section wants after one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MillingEdit {
    /// Replacement parameters when a field or the picker committed a change.
    pub(crate) params: Option<Milling>,
}

/// Draws the milling body and reports edited parameters.
pub(crate) fn show(
    ui: &mut Ui,
    panel_id: Id,
    machining: MachiningId,
    milling: &Milling,
    catalogue: &Catalogue,
) -> MillingEdit {
    let lang = crate::language(ui.ctx());
    let mut cutter = milling.cutter();
    let mut offset = milling.offset();
    let mut committed = false;
    let mut radius = catalogue.tool(cutter).and_then(|tool| tool.radius());
    ui.horizontal(|ui| {
        ui.label(Message::FieldCutter.text(lang));
        if let Some(chosen) = cutter_picker(ui, panel_id, machining, milling.cutter(), catalogue) {
            cutter = chosen;
            radius = catalogue.tool(cutter).and_then(|tool| tool.radius());
            committed = true;
        }
        ui.label(Message::ToolOffset.text(lang));
        // The pass reaches the outline only while its axis stays within the cutter's own radius, so
        // that radius is where the field ends: a larger offset would cut the outer band free.
        let limit = radius.map_or(10_000.0, |radius| radius.millimetres_f64().max(0.1));
        let invalid = radius.is_some_and(|radius| offset > radius);
        let hint = match radius {
            Some(radius) => Message::MillingOffsetLimit.with(lang, [radius.millimetres_text()]),
            None => Message::MillingCutterRadiusUnknown.text(lang).to_owned(),
        };
        let (value, _) = millimetre_field_hinted(ui, offset, 0.0..=limit, invalid, Some(&hint));
        if let Some(value) = value.and_then(positive_length) {
            offset = value;
            committed = true;
        }
    });
    let hint = match radius {
        Some(radius) => Message::MillingOffsetLimit.with(lang, [radius.millimetres_text()]),
        None => Message::MillingCutterRadiusUnknown.text(lang).to_owned(),
    };
    let color = if radius.is_some() { theme::text_dim(ui) } else { theme::warn(ui) };
    ui.add(egui::Label::new(RichText::new(hint).color(color)).wrap());
    if let Some(radius) = radius
        && offset > radius
    {
        ui.add(
            egui::Label::new(
                RichText::new(Message::MillingOffsetTooLarge.with(lang, [radius.millimetres_text()]))
                    .color(theme::danger(ui)),
            )
            .wrap(),
        );
    }
    if !committed {
        return MillingEdit::default();
    }
    let params = Milling::new(cutter, offset);
    MillingEdit { params: (params != *milling).then_some(params) }
}

/// The park's router bits, and the record's own cutter when the park no longer carries it.
///
/// A blade is not offered: a milling's corner radius is the tool's radius, and only a bit that
/// follows an outline has one. A record whose cutter left the park keeps its id as the current
/// choice and says so, so the picker can replace it without the number disappearing from the card
/// (`docs/domain/technology.md` §4).
fn cutter_picker(
    ui: &mut Ui,
    panel_id: Id,
    machining: MachiningId,
    current: ItemId,
    catalogue: &Catalogue,
) -> Option<ItemId> {
    let lang = crate::language(ui.ctx());
    let bits: Vec<ToolView> = catalogue.tools().filter(|tool| tool.class == ToolClass::Router).collect();
    let selected = match catalogue.tool(current) {
        Some(tool) => cutter_label(&tool, lang),
        None => Message::CutterMissing.with(lang, [current.to_string()]),
    };
    let mut chosen = None;
    ComboBox::from_id_salt(("milling_cutter", panel_id.get(), machining.get())).selected_text(selected).show_ui(
        ui,
        |ui| {
            for tool in &bits {
                let label = cutter_label(tool, lang);
                if ui.selectable_label(tool.id == current, label).clicked() && tool.id != current {
                    chosen = Some(tool.id);
                }
            }
        },
    );
    chosen
}

/// A cutter's name with the diameter it cuts, or its name alone when the record states no size.
fn cutter_label(tool: &ToolView, lang: crate::Lang) -> String {
    match tool.diameter {
        Some(diameter) => Message::CutterWithSize.with(lang, [tool.name.clone(), diameter.to_string()]),
        None => tool.name.clone(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use units::Length;

    #[test]
    fn a_cutter_is_named_with_the_diameter_it_cuts() {
        let tool = ToolView {
            id: ItemId::new(1, 202).expect("an id"),
            name: "6 mm straight bit".to_owned(),
            class: ToolClass::Router,
            kerf: None,
            diameter: Some(Length::from_millimetres(6).expect("a diameter")),
            cutting_length: Some(Length::from_millimetres(18).expect("a cutting length")),
            point_angle: None,
        };
        assert_eq!(cutter_label(&tool, crate::Lang::En), "6 mm straight bit · ⌀6 mm");
        let sizeless = ToolView { diameter: None, ..tool };
        assert_eq!(cutter_label(&sizeless, crate::Lang::En), "6 mm straight bit", "no size, no diameter mark");
    }
}
