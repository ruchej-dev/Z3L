//! The insertion arm: the catalogue record the next click places, and where it lands.
//!
//! Placing a bought thing — a hinge, a leg, a rail — is one gesture: the record is chosen, then the
//! pointer names the place and one `catalogue.insert` writes the instance (ADR 0149). The editor
//! holds only *which* record is in hand; the parent is the armed container every creation lands in
//! (ADR 0056), and the point, the ghost and the click are the shell's.
//!
//! The arm is view state and writes nothing: choosing a second record replaces the first, a second
//! tool ends the arm, and Escape drops it with no undo entry to pay for. It survives its own commit,
//! because a workshop hangs four hinges and a row of shelf pins in one run — the same rule the
//! program whose behaviour our domain follows states for an accessory command: it keeps working
//! until Escape ends it.
//!
//! Changes when: the insertion gains a number to type, a second anchor (a face, an end, a niche) or a
//! key of its own.

use model::ItemId;

use super::Editor;

/// The record the next click of the insertion tool places.
///
/// `item` is `None` while the tool is armed and the card has not chosen a record yet: the arm has to
/// exist first, because the card that offers the records is the armed tool's own (O14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InsertArm {
    /// The record in hand, or `None` until one is chosen on the tool card.
    pub item: Option<ItemId>,
}

impl Editor {
    /// Arms the insertion tool, keeping the record a second arm already holds.
    ///
    /// Every other pointer mode is left, so the next click places an instance rather than drawing,
    /// filling or selecting. Arming again is the same tool in the same hand — the record chosen
    /// before survives, because a maker who reopens the menu is not undoing that choice.
    pub fn arm_insertion(&mut self) {
        let item = self.insert.and_then(|arm| arm.item);
        self.leave_pointer_modes();
        self.insert = Some(InsertArm { item });
    }

    /// The armed insertion, or `None` when the next click is not a placement.
    pub fn insert_arm(&self) -> Option<InsertArm> {
        self.insert
    }

    /// Puts `item` in the arm's hand, keeping the tool armed.
    ///
    /// A record chosen on the card is the gesture's own question: the tool stays armed, the ghost
    /// follows the pointer and the click places the record, so choosing another one is one press and
    /// not a new tool.
    pub fn set_insert_item(&mut self, item: ItemId) {
        if let Some(arm) = self.insert.as_mut() {
            arm.item = Some(item);
        }
    }

    /// Drops the insertion tool; the next click selects again.
    pub fn cancel_insertion(&mut self) {
        self.insert = None;
    }
}
