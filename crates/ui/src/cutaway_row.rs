//! The card's cutaway toggle (U211).
//!
//! A shell surface — a room wall, floor, ceiling, frame bar or glass — hides in the viewport while
//! the camera stands on its outer side and stays whole for the final render's light. The document
//! keeps the choice as the reserved `cutaway` property, written by one command, so the row here is
//! only the surface: it reads the flag, draws one checkbox and dispatches `node.cutaway.set`.
//!
//! Changes when: the cutaway command's parameters or its label change.

use engine::Session;
use engine::node_cmds::{NODE_CUTAWAY_SET_ID, NodeCutawaySet};
use model::Id;
use text::Message;

use crate::command::{dispatch, json};

/// Draws the cutaway toggle for `node` and writes the choice through one command.
///
/// Answers the sentence a refused dispatch would show, so the card that owns the row keeps its own
/// error line; `None` when the box did not change or the command was accepted.
pub(crate) fn row(ui: &mut egui::Ui, session: &mut Session, node: Id) -> Option<String> {
    let lang = crate::language(ui.ctx());
    let mut cutaway = session.project().cutaway(node);
    let response = ui.add(egui::Checkbox::new(&mut cutaway, Message::CmdSetCutaway.text(lang)));
    if !response.changed() {
        return None;
    }
    let params = match json(&NodeCutawaySet { node, cutaway }) {
        Ok(params) => params,
        Err(error) => return Some(error),
    };
    dispatch(session, NODE_CUTAWAY_SET_ID, &params).err()
}
