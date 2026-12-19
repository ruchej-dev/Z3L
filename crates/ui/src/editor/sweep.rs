//! The sweep tool's mode: the default flame at the pointer before its one command (F1).
//!
//! The `model.create.sweep` cell arms this mode: the draft is view state, the preview is its body
//! and the pointer only moves it. One `object.sweep.create` command commits the body the preview
//! showed and ends the mode; Escape drops the draft and writes nothing (ADR 0353).

use engine::{OBJECT_SWEEP_CREATE_ID, Session};
use model::{Id, Placement};
use text::{Lang, Message};

use crate::command::{dispatch, json};
use crate::sweep_tool::{MAX_SWEEP_ANGLE_DEGREES, MIN_SWEEP_ANGLE_DEGREES, SweepDraft};

use super::Editor;

impl Editor {
    /// The sweep tool's draft, while the tool is armed.
    pub fn sweep_draft(&self) -> Option<&SweepDraft> {
        self.sweep_draft.as_ref()
    }

    /// The sweep tool's draft for the shell's pointer update.
    pub fn sweep_draft_mut(&mut self) -> Option<&mut SweepDraft> {
        self.sweep_draft.as_mut()
    }

    /// Arms the sweep tool with the default flame at the local origin.
    ///
    /// Another running pointer mode is ended first, because a tool owns the pointer alone: choosing
    /// a second tool is one gesture, and the first wrote nothing (ADR 0076).
    pub fn start_sweep(&mut self) -> Result<(), String> {
        self.leave_pointer_modes();
        let draft = SweepDraft::flame(Placement::IDENTITY).ok_or_else(|| "The sweep could not be built.".to_owned())?;
        self.sweep_draft = Some(draft);
        Ok(())
    }

    /// Moves the sweep preview to a placement on the work plane.
    pub fn move_sweep(&mut self, placement: Placement) {
        if let Some(draft) = self.sweep_draft.as_mut() {
            draft.set_placement(placement);
        }
    }

    /// Sets the sweep's fixed tangent angle in whole degrees, clamped to the accepted range.
    pub fn set_sweep_angle(&mut self, degrees: f64) {
        if let Some(draft) = self.sweep_draft.as_mut() {
            draft.set_orientation_degrees(degrees);
        }
    }

    /// Drops the sweep draft and ends the tool; the document never changed.
    pub fn cancel_sweep(&mut self) {
        self.sweep_draft = None;
    }

    /// The tangent angle's range for the tool card, in degrees.
    pub const SWEEP_ANGLE_RANGE: std::ops::RangeInclusive<f64> = MIN_SWEEP_ANGLE_DEGREES..=MAX_SWEEP_ANGLE_DEGREES;

    /// Dispatches `object.sweep.create` for the draft as the preview placed it, in one undo entry.
    ///
    /// The placement is converted to the parent's frame exactly as every creation is; the command
    /// validates the whole body before the document changes, so a refusal keeps the draft live and
    /// the tool armed with the sentence in hand. The created node becomes the selection and the
    /// tool ends (F1, ADR 0353).
    pub fn commit_sweep(&mut self, session: &mut Session, lang: Lang) -> Result<Id, String> {
        let draft = self.sweep_draft.clone().ok_or_else(|| Message::ToolSweep.text(lang).to_owned())?;
        let parent = self.creation_target(session.project());
        let placement =
            session.project().placement_in_parent(parent, draft.placement()).map_err(|error| error.to_string())?;
        let name = Self::free_name(session, parent, Message::ToolSweep.text(lang));
        let mut params = draft.create_request(parent, name);
        params.placement = placement;
        let outcome = dispatch(session, OBJECT_SWEEP_CREATE_ID, &json(&params)?)?;
        self.sweep_draft = None;
        let created = outcome.created_id();
        self.select_created(created);
        created.ok_or_else(|| "the sweep command created no node".to_owned())
    }
}
