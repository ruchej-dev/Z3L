//! The plinth kind row both cards draw for a plinth node: K3's three panel heights and the
//! furniture profile, in one place so the panel card and the profile card cannot drift apart
//! (N43, ADR 0355).

use egui::{ComboBox, Ui};
use engine::{OBJECT_PLINTH_TYPE_SET_ID, ObjectPlinthTypeSet, Session};
use model::{Id, ItemId, PlinthKind};
use text::Message;
use units::Length;

use crate::command::{dispatch, json};
use crate::form;

/// One choice of the kind row: its word and the kind it asks for.
fn choices() -> [(Message, PlinthKind); 4] {
    let height = |mm: i64| Length::from_micrometres(mm.saturating_mul(1_000));
    [
        (Message::PlinthHeight100, PlinthKind::Panel { height: height(100) }),
        (Message::PlinthHeight120, PlinthKind::Panel { height: height(120) }),
        (Message::PlinthHeight150, PlinthKind::Panel { height: height(150) }),
        (Message::PlinthProfileRecord, PlinthKind::Profile { record: None }),
    ]
}

/// The word of the kind a stored plinth carries.
fn label_of(kind: Option<&PlinthKind>, lang: crate::Lang) -> String {
    let list = choices();
    match kind {
        Some(PlinthKind::Panel { height }) => list
            .iter()
            .find(|(_, kind)| matches!(kind, PlinthKind::Panel { height: h } if h == height))
            .map_or_else(|| Message::PlinthKind.text(lang).to_owned(), |(word, _)| word.text(lang).to_owned()),
        Some(PlinthKind::Profile { .. }) => Message::PlinthProfileRecord.text(lang).to_owned(),
        None => Message::PlinthKind.text(lang).to_owned(),
    }
}

/// Draws the plinth kind row and dispatches `object.plinth.type.set` when a new kind is picked.
///
/// The row is shown only for a node that carries the plinth class (`20.02`); its purpose is the
/// class row, and this row is only the entity's construction (N43).
pub(crate) fn kind_row(ui: &mut Ui, session: &mut Session, object: Id, errors: &mut Vec<String>) {
    if !model::is_plinth(session.project(), object) {
        return;
    }
    let lang = crate::language(ui.ctx());
    let current = session.project().plinth_kind(object);
    let selected = label_of(current.as_ref(), lang);
    let mut chosen = None;
    form::labeled(ui, Message::PlinthKind.text(lang), |ui| {
        ComboBox::from_id_salt(("plinth_kind", object.get())).selected_text(selected.clone()).width(150.0).show_ui(
            ui,
            |ui| {
                for (word, kind) in choices() {
                    let same = current.as_ref().is_some_and(|current| match (current, &kind) {
                        (PlinthKind::Panel { height: a }, PlinthKind::Panel { height: b }) => a == b,
                        (PlinthKind::Profile { .. }, PlinthKind::Profile { .. }) => true,
                        _ => false,
                    });
                    if ui.selectable_label(same, word.text(lang)).clicked() && !same {
                        chosen = Some(kind);
                    }
                }
            },
        );
    });
    let Some(kind) = chosen else {
        return;
    };
    let material: Option<ItemId> = session.catalogue().boards().next().map(|board| board.id);
    let request = ObjectPlinthTypeSet { object, kind, section: None, material, thickness: None };
    match json(&request).and_then(|params| dispatch(session, OBJECT_PLINTH_TYPE_SET_ID, &params)) {
        Ok(_) => {}
        Err(error) => errors.push(error),
    }
}
