//! The armed contact gestures: picking a contact plane on an object and picking its host face.
//!
//! Both are one-shot pointer modes owned by the placement card's contact section (H5). The arm is
//! view state only: it names the node and the gesture, writes nothing, and the shell's contact gizmo
//! turns the pointer into a preview and dispatches the one command (`node.contact_plane.set` or
//! `node.contact.place`) on the click. Starting another pointer mode ends it, and Escape leaves it
//! with no undo entry to pay for.
//!
//! Changes when: the contact gestures gain another target, a flip state or a second input.

use model::Id;

use super::Editor;

/// Which contact gesture is armed on the node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContactTarget {
    /// Pick the object's surface to set its contact plane (origin and outward normal).
    Plane,
    /// Pick an opposing allowed host face to attach the item with `node.contact.place`.
    Host,
}

/// The armed contact gesture: its node, which choice it waits for and whether the normal is flipped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContactArm {
    /// The node whose contact plane is authored or attached.
    pub node: Id,
    /// What the next scene click names.
    pub target: ContactTarget,
    /// Whether the picked face normal is turned into the object instead of out of it.
    pub flip: bool,
}

impl Editor {
    /// The armed contact gesture, or `None` when no contact click is waiting.
    pub fn contact_arm(&self) -> Option<ContactArm> {
        self.contact
    }

    /// Arms the contact-plane pick for `node`; a second press on the same node ends it.
    pub fn arm_contact_plane(&mut self, node: Id) {
        let same = self.contact.is_some_and(|arm| arm.node == node && arm.target == ContactTarget::Plane);
        self.leave_pointer_modes();
        if !same {
            self.contact = Some(ContactArm { node, target: ContactTarget::Plane, flip: false });
        }
    }

    /// Arms the host-face pick for `node`; a second press on the same node ends it.
    pub fn arm_contact_host(&mut self, node: Id) {
        let same = self.contact.is_some_and(|arm| arm.node == node && arm.target == ContactTarget::Host);
        self.leave_pointer_modes();
        if !same {
            self.contact = Some(ContactArm { node, target: ContactTarget::Host, flip: false });
        }
    }

    /// Flips the armed plane normal, when the plane pick is the gesture in hand.
    pub fn toggle_contact_flip(&mut self) {
        if let Some(arm) = self.contact.as_mut()
            && arm.target == ContactTarget::Plane
        {
            arm.flip = !arm.flip;
        }
    }

    /// Drops the armed contact gesture; nothing was written.
    pub fn cancel_contact_arm(&mut self) {
        self.contact = None;
    }
}
