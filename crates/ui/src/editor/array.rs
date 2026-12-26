//! The standalone array tool: one source or one existing controller, armed from the ribbon.
//!
//! An array is a parametric container (`node.array.create`), and its counts, spacing, mode and bake
//! live in a tool rather than in a node card (U222). The editor owns only the armed draft: which
//! node it acts on, whether the node is a source or an existing controller, and the numbers on
//! screen. Creating writes nothing until Create; editing a controller dispatches `node.array.set`
//! in the field's undo scope; Convert runs `node.array.convert_to_objects` once and leaves the tool.
//!
//! Changes when: the array tool's states, defaults or cancel path change.

use model::{ArrayMode, ArrayRecord, Id, Project};
use text::Message;
use units::Length;

use super::Editor;

/// The armed array tool: a source waiting for its controller, or a controller being edited.
#[derive(Clone, Debug, PartialEq)]
pub struct ArrayArm {
    source: Id,
    controller: Option<Id>,
    counts: [u32; 3],
    spacing: [Length; 3],
    mode: ArrayMode,
}

impl ArrayArm {
    /// The node a creation wraps when the arm is in its creating state.
    pub const fn source(&self) -> Id {
        self.source
    }

    /// The controller being edited, or `None` while the arm is creating a new array.
    pub const fn controller(&self) -> Option<Id> {
        self.controller
    }

    /// Whether the arm edits an existing controller.
    pub const fn is_editing(&self) -> bool {
        self.controller.is_some()
    }

    /// The node the card names and the next command acts on.
    pub const fn node(&self) -> Id {
        match self.controller {
            Some(controller) => controller,
            None => self.source,
        }
    }

    /// The counts on the three axes.
    pub const fn counts(&self) -> [u32; 3] {
        self.counts
    }

    /// The spacing on the three axes.
    pub const fn spacing(&self) -> [Length; 3] {
        self.spacing
    }

    /// The copies or linked mode.
    pub const fn mode(&self) -> ArrayMode {
        self.mode
    }

    /// The step sentence the status bar prints while the tool is armed.
    pub const fn hint(&self) -> Message {
        if self.is_editing() { Message::ArrayStepEdit } else { Message::ArrayStepCreate }
    }

    /// Replaces the draft's counts when one axis was typed.
    pub fn set_count(&mut self, axis: usize, count: u32) {
        if let Some(slot) = self.counts.get_mut(axis) {
            *slot = count;
        }
    }

    /// Replaces the draft's spacing when one axis was typed.
    pub fn set_spacing(&mut self, axis: usize, spacing: Length) {
        if let Some(slot) = self.spacing.get_mut(axis) {
            *slot = spacing;
        }
    }

    /// Replaces the draft's mode.
    pub fn set_mode(&mut self, mode: ArrayMode) {
        self.mode = mode;
    }
}

impl Editor {
    /// The armed array tool, when one owns the selection's repeat operation.
    pub fn array_arm(&self) -> Option<&ArrayArm> {
        self.array.as_ref()
    }

    /// Arms the array tool on `node`: an existing controller is edited, any other eligible node is
    /// the source of a new array with the project's default 2 x 1 x 1 grid.
    pub fn arm_array(&mut self, project: &Project, node: Id) -> Result<(), Message> {
        if let Some(record) = project.array_record(node) {
            self.leave_pointer_modes();
            self.array = Some(ArrayArm {
                source: record.source(),
                controller: Some(node),
                counts: record.counts(),
                spacing: record.spacing(),
                mode: record.mode(),
            });
            return Ok(());
        }
        if !project.can_create_array(node) {
            return Err(Message::ArrayNeedsSource);
        }
        let (counts, spacing) = project.default_array(node).map_err(|_| Message::ArrayNeedsSource)?;
        self.leave_pointer_modes();
        self.array = Some(ArrayArm { source: node, controller: None, counts, spacing, mode: ArrayMode::Copies });
        Ok(())
    }

    /// Arms the array tool, or closes it when it already acts on the same selected node.
    pub fn toggle_array(&mut self, project: &Project, node: Id) -> Result<(), Message> {
        if self.array.as_ref().is_some_and(|arm| arm.node() == node) {
            self.cancel_array();
            return Ok(());
        }
        self.arm_array(project, node)
    }

    /// Closes the array tool; a creation draft is dropped and an edited controller stays written.
    pub fn cancel_array(&mut self) {
        self.array = None;
    }

    /// Replaces the armed draft with the card's edited values (public so the shell can apply the
    /// tool card's outcome without reaching into the editor's fields).
    pub fn set_array_arm(&mut self, arm: ArrayArm) {
        self.array = Some(arm);
    }

    /// Keeps the arm true to the document: drops it when its target left, and re-reads a controller's
    /// record so undo, redo or an outside edit never leaves stale numbers on the card.
    pub fn retain_array(&mut self, project: &Project) {
        let Some(arm) = self.array.as_ref() else {
            return;
        };
        let Some(controller) = arm.controller else {
            if !project.can_create_array(arm.source) {
                self.array = None;
            }
            return;
        };
        let Some(record) = project.array_record(controller) else {
            self.array = None;
            return;
        };
        if let Some(arm) = self.array.as_mut() {
            arm.source = record.source();
            arm.counts = record.counts();
            arm.spacing = record.spacing();
            arm.mode = record.mode();
        }
    }
}

/// The fields the tool card edits, read from an arm as plain helpers for a headless test.
impl ArrayArm {
    /// The three spacing values in millimetres for the card fields.
    pub fn spacing_mm(&self) -> [f64; 3] {
        [
            self.spacing.first().map_or(0.0, |length| length.millimetres_f64()),
            self.spacing.get(1).map_or(0.0, |length| length.millimetres_f64()),
            self.spacing.get(2).map_or(0.0, |length| length.millimetres_f64()),
        ]
    }
}

/// A record's defaults as the arm stores them, so an outside reader can check the shape.
impl From<&ArrayRecord> for ArrayArm {
    fn from(record: &ArrayRecord) -> Self {
        Self {
            source: record.source(),
            controller: None,
            counts: record.counts(),
            spacing: record.spacing(),
            mode: record.mode(),
        }
    }
}
