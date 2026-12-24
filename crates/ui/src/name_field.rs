//! The name row at the top of the inspector.
//!
//! One full-width field for every node kind, drawn before the transform so the card reads the way
//! Blender's object tab does: the name, then where the node stands (U144). The name is written as it
//! is typed, and the whole typing run is one undo entry: the edit scope is minted when the field
//! takes the focus and kept in egui memory until it loses it (U136, ADR 0092).
//!
//! The draft remembers the name the document held when the two last agreed, so an undo or a rename
//! from the tree re-reads the field, while a trailing space typed into the field does not. An empty
//! name is refused when the field is left and the document's name comes back into the box.
//!
//! Changes when: the name row moves, or the rename command changes.

use egui::{TextEdit, Ui};
use engine::node_cmds::NODE_RENAME_ID;
use engine::{EditScope, NodeRename, Session};
use model::Id;
use text::Message;

use crate::command::{dispatch_in, json};
use crate::theme;

/// The name row's draft and the sentence a refused name leaves behind.
#[derive(Debug, Default)]
pub(crate) struct NameField {
    draft: Option<Draft>,
    error: Option<String>,
    /// Whether the next draw should focus the field (the context menu's *Rename*, U253).
    focus_requested: bool,
}

/// The text in the box and the document name it was read from.
#[derive(Clone, Debug, PartialEq)]
struct Draft {
    node: Id,
    base: String,
    name: String,
}

impl NameField {
    /// Asks the next draw to focus the name field and select its text (U253).
    pub(crate) fn request_focus(&mut self) {
        self.focus_requested = true;
    }

    /// Draws the name of `node` and writes it through `node.rename` as it is typed.
    pub(crate) fn show(&mut self, ui: &mut Ui, session: &mut Session, node: Id) {
        let Some(current) = session.project().node(node).map(|node| node.name().to_owned()) else {
            self.draft = None;
            self.error = None;
            return;
        };
        if self.draft.as_ref().is_none_or(|draft| draft.node != node || draft.base != current) {
            self.draft = Some(Draft { node, base: current.clone(), name: current.clone() });
        }
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        let lang = crate::language(ui.ctx());
        let fresh = session.edit_scope();
        let id = ui.make_persistent_id(("node_name", node.get()));
        let mut scope = ui.data(|data| data.get_temp::<EditScope>(id));
        let response = ui.add(TextEdit::singleline(&mut draft.name).desired_width(ui.available_width()));
        if self.focus_requested {
            response.request_focus();
            self.focus_requested = false;
        }
        if response.gained_focus() {
            if scope.is_none() {
                scope = Some(fresh);
                ui.data_mut(|data| data.insert_temp(id, fresh));
            }
            // Typing replaces the name, the way it replaces a number in a scrub field.
            crate::scrub::select_all(ui, response.id, &draft.name);
        }
        let mut commit = None;
        if response.changed()
            && let Some(scope) = scope
        {
            let name = draft.name.trim();
            if !name.is_empty() && name != current {
                draft.base = name.to_owned();
                commit = Some((name.to_owned(), scope));
            }
        }
        let mut refused = false;
        if response.lost_focus() {
            ui.data_mut(|data| data.remove::<EditScope>(id));
            if draft.name.trim().is_empty() {
                draft.name = draft.base.clone();
                refused = true;
            }
        }
        if refused {
            self.error = Some(Message::NodeNameEmpty.text(lang).to_owned());
        } else if commit.is_some() {
            self.error = None;
        }
        if let Some((name, scope)) = commit {
            let outcome = json(&NodeRename { node, name })
                .and_then(|params| dispatch_in(Some(scope), session, NODE_RENAME_ID, &params));
            if let Err(error) = outcome {
                self.error = Some(error);
            }
        }
        if let Some(error) = &self.error {
            ui.colored_label(theme::danger(ui), error);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use egui::{Event, Key, Modifiers, RawInput, Rect, pos2, vec2};
    use testkit::{sample_catalog, sample_project};

    use super::*;

    fn frame(context: &egui::Context, field: &mut NameField, session: &mut Session, node: Id, events: Vec<Event>) {
        let mut output = context.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 200.0))),
                events,
                ..Default::default()
            },
            |ui| field.show(ui, session, node),
        );
        output.textures_delta.clear();
    }

    fn key(key: Key) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
    }

    #[test]
    fn a_typed_name_is_written_before_the_field_is_left_and_is_one_undo_entry() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let node = Id::new(2).expect("node id");
        let original = session.project().node(node).expect("node").name().to_owned();
        let context = egui::Context::default();
        crate::set_language(&context, crate::Lang::En);
        let mut field = NameField::default();

        frame(&context, &mut field, &mut session, node, Vec::new());
        frame(&context, &mut field, &mut session, node, vec![key(Key::Tab)]);
        frame(&context, &mut field, &mut session, node, Vec::new());
        frame(&context, &mut field, &mut session, node, vec![Event::Text("Desk".to_owned())]);
        assert_eq!(
            session.project().node(node).expect("node").name(),
            "Desk",
            "the name is written while the field still has the focus"
        );
        frame(&context, &mut field, &mut session, node, vec![Event::Text(" top".to_owned())]);
        assert_eq!(session.project().node(node).expect("node").name(), "Desk top");
        assert!(session.can_undo());
        session.undo().expect("undo the typing run");
        assert_eq!(session.project().node(node).expect("node").name(), original);
        assert!(!session.can_undo(), "a typing run is one undo entry");
    }

    #[test]
    fn a_requested_focus_takes_the_keyboard_and_types_a_new_name() {
        // U253: the context menu's Rename selects the node and asks the field to focus itself, so
        // the next keystroke replaces the old name in one undo run.
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let node = Id::new(2).expect("node id");
        let original = session.project().node(node).expect("node").name().to_owned();
        let context = egui::Context::default();
        crate::set_language(&context, crate::Lang::En);
        let mut field = NameField::default();
        frame(&context, &mut field, &mut session, node, Vec::new());
        field.request_focus();
        frame(&context, &mut field, &mut session, node, Vec::new());
        frame(&context, &mut field, &mut session, node, vec![Event::Text("Desk".to_owned())]);
        assert_eq!(session.project().node(node).expect("node").name(), "Desk");
        assert_ne!(original, "Desk");
        session.undo().expect("one undo restores the name");
        assert_eq!(session.project().node(node).expect("node").name(), original);
    }

    #[test]
    fn an_empty_name_is_refused_and_the_document_name_returns() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let node = Id::new(2).expect("node id");
        let original = session.project().node(node).expect("node").name().to_owned();
        let context = egui::Context::default();
        crate::set_language(&context, crate::Lang::En);
        let mut field = NameField::default();

        frame(&context, &mut field, &mut session, node, Vec::new());
        frame(&context, &mut field, &mut session, node, vec![key(Key::Tab)]);
        frame(&context, &mut field, &mut session, node, Vec::new());
        // Select-all on focus, then delete the selection and leave the field.
        frame(
            &context,
            &mut field,
            &mut session,
            node,
            vec![Event::Key {
                key: Key::Backspace,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        frame(
            &context,
            &mut field,
            &mut session,
            node,
            vec![Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        frame(&context, &mut field, &mut session, node, Vec::new());
        assert_eq!(session.project().node(node).expect("node").name(), original, "an empty name writes nothing");
        assert!(field.error.is_some(), "the field says why");
        assert_eq!(field.draft.as_ref().expect("a draft").name, original, "the box shows the document name");
    }
}
