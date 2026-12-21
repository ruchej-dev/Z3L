//! The armed contact gestures: picking a contact plane on an object and picking its host face.
//!
//! Both are one-shot pointer modes owned by the ribbon's contact cells (U214). The arm is view state
//! only: it names the node and the gesture, writes nothing, and the shell's contact gizmo turns the
//! pointer into a preview and dispatches the one command (`node.contact_plane.set` or
//! `node.contact.place`) on the click. Starting another pointer mode ends it, and Escape leaves it
//! with no undo entry to pay for.
//!
//! Changes when: the contact gestures gain another target or a second input.

use model::{ContactPlaneId, Id};
use text::Message;

use super::Editor;

/// Which contact gesture is armed on the node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContactTarget {
    /// Pick the object's surface to set its contact plane (origin and outward normal).
    Plane,
    /// Pick an opposing allowed host face to attach the item with `node.contact.place`.
    Host,
    /// Pick the moving piece's source contact plane for an explicit mate (U217).
    MateSource,
    /// Pick the other piece's target contact plane and confirm the mate (U217).
    MateTarget,
}

/// The armed contact gesture: its node and which choice it waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContactArm {
    /// The node whose contact plane is authored or attached.
    pub node: Id,
    /// What the next scene click names.
    pub target: ContactTarget,
    /// The source plane already chosen by an explicit mate, once the target is picked.
    pub source: Option<ContactPlaneId>,
}

impl ContactArm {
    /// The step sentence the status bar prints while the gesture waits for its click (U214).
    pub fn hint(&self) -> Message {
        match self.target {
            ContactTarget::Plane => Message::ContactPlaneArmed,
            ContactTarget::Host => Message::ContactHostArmed,
            ContactTarget::MateSource => Message::ContactMateSourceArmed,
            ContactTarget::MateTarget => Message::ContactMateTargetArmed,
        }
    }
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
            self.contact = Some(ContactArm { node, target: ContactTarget::Plane, source: None });
        }
    }

    /// Arms the host-face pick for `node`; a second press on the same node ends it.
    pub fn arm_contact_host(&mut self, node: Id) {
        let same = self.contact.is_some_and(|arm| arm.node == node && arm.target == ContactTarget::Host);
        self.leave_pointer_modes();
        if !same {
            self.contact = Some(ContactArm { node, target: ContactTarget::Host, source: None });
        }
    }

    /// Arms the explicit mate pick for `node`; a second press on the same node ends it (U217).
    pub fn arm_contact_mate(&mut self, node: Id) {
        let same = self.contact.is_some_and(|arm| {
            arm.node == node && matches!(arm.target, ContactTarget::MateSource | ContactTarget::MateTarget)
        });
        self.leave_pointer_modes();
        if !same {
            self.contact = Some(ContactArm { node, target: ContactTarget::MateSource, source: None });
        }
    }

    /// Records the source plane an explicit mate picked and moves on to its target plane (U217).
    pub fn set_contact_mate_source(&mut self, node: Id, plane: ContactPlaneId) {
        self.contact = Some(ContactArm { node, target: ContactTarget::MateTarget, source: Some(plane) });
    }

    /// Drops the armed contact gesture; nothing was written.
    pub fn cancel_contact_arm(&mut self) {
        self.contact = None;
    }
}
