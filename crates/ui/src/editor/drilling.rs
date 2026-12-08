//! The drill tool: two clicks name the mouth and the axis, and one command stores the segment.
//!
//! The arm owns the mode and the command: the draft in [`crate::drilling`] collects the two snapped
//! points and the card's bores, and [`Editor::commit_drilling`] hands them to `drilling.create` — one
//! node and one undo entry (ADR 0272). The engine measures the panels the axis crosses before it
//! writes, so an axis in the air is a sentence and not an invisible node; a refused commit keeps the
//! draft live, so the maker corrects the point instead of starting over.
//!
//! Nothing is written before the commit: arming, feeding a point and dropping the draft are view
//! state, so Escape costs no undo entry.
//!
//! Changes when: the drill gesture gains a method, a refusal or a second command.

use engine::{DRILLING_CREATE_ID, DrillingCreate, Session};
use model::{Id, Placement};
use text::{Lang, Message};
use units::Length;

use super::Editor;
use crate::command::{dispatch, json};
use crate::drilling::{DrillingDraft, DrillingDraftError};

impl Editor {
    /// Arms the drill tool, leaving every other pointer mode.
    ///
    /// Two armed modes at once is a defect, so starting it drops the others; the tool wrote nothing,
    /// so leaving a draft costs no undo entry (ADR 0076, 0122).
    pub fn start_drilling(&mut self) {
        self.leave_pointer_modes();
        self.drilling = Some(DrillingDraft::new());
    }

    /// The segment being drawn, or `None` when the drill is not armed.
    pub fn drilling(&self) -> Option<&DrillingDraft> {
        self.drilling.as_ref()
    }

    /// The draft for the parts of the gesture that change it — its bores and the card's chips.
    pub fn drilling_mut(&mut self) -> Option<&mut DrillingDraft> {
        self.drilling.as_mut()
    }

    /// Places one snapped point, or refuses it with the sentence the card shows.
    pub fn drilling_push(&mut self, point: [Length; 3]) -> Result<(), DrillingDraftError> {
        self.drilling.as_mut().ok_or(DrillingDraftError::NotEnoughPoints)?.push(point)
    }

    /// Drops the draft and the tool; the document never changed.
    pub fn cancel_drilling(&mut self) {
        self.drilling = None;
    }

    /// Re-opens the axis of a draft the document refused, keeping its mouth and the card's numbers.
    ///
    /// One refusal is the axis' own: it crossed no panel, or left no second panel behind the first,
    /// and the maker's answer is a different direction rather than a second attempt at the same one
    /// (K10). Returns whether a point was dropped, so a caller can tell a re-opened draft from one
    /// that never had an axis.
    pub fn drilling_reopen(&mut self) -> bool {
        self.drilling.as_mut().is_some_and(DrillingDraft::reopen)
    }

    /// Commits the two points and the card's bores as one segment: one command, one undo entry.
    ///
    /// The name is the tool's own, numbered when the container already holds one, so a scene of
    /// drillings reads as a list. A refusal from the engine — an axis that crosses no panel, a bore
    /// deeper than the material — leaves the draft live and is the sentence the shell reports.
    pub fn commit_drilling(&mut self, session: &mut Session, lang: Lang) -> Result<Id, String> {
        let draft = self.drilling.clone().ok_or_else(|| Message::DrillingNeedTwoPoints.text(lang).to_owned())?;
        let (placement, near, far) = draft.figure().map_err(|error| error.message().text(lang).to_owned())?;
        let parent = self.creation_target(session.project());
        let placement = Self::placement_in(session, parent, placement)?;
        let name = Self::free_name(session, parent, Message::ToolDrill.text(lang));
        let params =
            json(&DrillingCreate { parent, name, placement, near, far, length: draft.length(), drilled: true })?;
        let outcome = dispatch(session, DRILLING_CREATE_ID, &params)?;
        let created = outcome.created_id();
        self.select_created(created);
        self.drilling = None;
        created.ok_or_else(|| "the drilling command created no node".to_owned())
    }

    /// The drafted frame in the container's own frame, which is the frame the document stores.
    fn placement_in(session: &Session, parent: Id, placement: Placement) -> Result<Placement, String> {
        session.project().placement_in_parent(parent, placement).map_err(|error| error.to_string())
    }
}
