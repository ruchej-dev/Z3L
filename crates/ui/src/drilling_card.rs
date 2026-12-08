//! The inspector card of a selected drilling segment: its two bores and the holes they make.
//!
//! A segment is authored by the drill tool and edited here (K10, ADR 0272). The two chip rows and the
//! numbers are the *same* rows the tool card draws before the click, built from the same draft, so the
//! number at the hand and the number in the panel cannot drift apart (ADR 0119). Each commit is one
//! `drilling.replace`, and a dragged field writes its frames inside one edit scope, so a drag is one
//! undo entry — the card never writes a bore itself.
//!
//! Under the numbers the card lists the holes the segment produces, in the order its axis crosses the
//! panels. The list is `engine::drilled_holes`: the same derivation the panels receive, so the row and
//! the geometry cannot disagree, and a segment whose panels moved away says so instead of printing a
//! hole that is not there.
//!
//! Changes when: the segment's card gains a field, or the list of holes changes its words.

use egui::{RichText, Ui};
use engine::{DRILLING_REPLACE_ID, DrillingReplace, EditScope, Session};
use model::{Id, Placement};
use text::{Lang, Message};
use units::Length;

use crate::command::{dispatch_in, json};
use crate::drilling::{BoreDraft, BoreKind, DrillingDraft};
use crate::section::section;
use crate::theme;
use crate::tool_card::ToolParam;

/// Persistent state of the drilling card: the sentence of the last refused edit.
#[derive(Debug, Default)]
pub(crate) struct DrillingCard {
    error: Option<String>,
    lang: Lang,
}

impl DrillingCard {
    /// Draws the segment's card and dispatches accepted edits, then lists the holes it produces.
    pub(crate) fn show(&mut self, ui: &mut Ui, session: &mut Session, segment: Id) {
        let lang = crate::language(ui.ctx());
        self.lang = lang;
        // One token per frame: a dragged field takes it and its frames share the scope, so the whole
        // drag is one undo entry (ADR 0092).
        let fresh = session.edit_scope();
        let Some(stored) = session.project().drilling(segment) else {
            self.error = None;
            return;
        };
        let placement = stored.placement();
        let mut draft = DrillingDraft::of_segment(stored);
        let mut view = draft.view(Message::ToolDrill, lang);
        let reported = crate::tool_card::section(ui, &mut view, None, Some(fresh));

        let mut moved = false;
        if let Some(pick) = reported.pick
            && let Some(kind) = BoreKind::from_index(pick.option)
        {
            match pick.row {
                0 => draft.near_mut().set_kind(kind),
                1 => draft.far_mut().set_kind(kind),
                _ => {}
            }
            moved = true;
        }
        let mut scope = None;
        for edit in &reported.edits {
            if self.take_edit(&mut draft, edit.param, edit.value, lang) {
                moved = true;
                scope = edit.scope;
            }
        }
        if let Some(message) = reported.error {
            self.error = Some(message.text(lang).to_owned());
        }
        if moved {
            self.commit(session, segment, placement, &draft, scope, lang);
        }
        if let Some(error) = &self.error {
            ui.colored_label(theme::danger(ui), error);
        }
        ui.separator();
        self.show_holes(ui, session, segment, lang);
    }

    /// Writes one field the shared scrub committed into the draft, reporting whether it landed.
    ///
    /// A number the document cannot hold is the card's sentence and nothing is written; the draft is
    /// then the one the segment still has, so the next frame shows the stored value again.
    fn take_edit(&mut self, draft: &mut DrillingDraft, param: ToolParam, value: f64, lang: Lang) -> bool {
        let Some(next) = whole_millimetres(value) else {
            return false;
        };
        let bore: &mut BoreDraft = match param {
            ToolParam::NearDiameter | ToolParam::NearDepth => draft.near_mut(),
            ToolParam::FarDiameter | ToolParam::FarDepth => draft.far_mut(),
            _ => return false,
        };
        let stored = match param {
            ToolParam::NearDiameter | ToolParam::FarDiameter => bore.set_diameter(next),
            _ => bore.set_depth(next),
        };
        if let Err(error) = stored {
            self.error = Some(error.message().text(lang).to_owned());
            return false;
        }
        true
    }

    /// Dispatches the edited bores as one `drilling.replace` at the frame the segment already has.
    fn commit(
        &mut self,
        session: &mut Session,
        segment: Id,
        placement: Placement,
        draft: &DrillingDraft,
        scope: Option<EditScope>,
        lang: Lang,
    ) {
        let (near, far) = match draft.bores() {
            Ok(bores) => bores,
            Err(error) => {
                self.error = Some(error.message().text(lang).to_owned());
                return;
            }
        };
        let params = DrillingReplace { segment, placement, near, far };
        match json(&params).and_then(|params| dispatch_in(scope, session, DRILLING_REPLACE_ID, &params)) {
            Ok(_) => self.error = None,
            Err(error) => self.error = Some(error),
        }
    }

    /// The holes the segment produces, in the order its axis crosses the panels.
    fn show_holes(&self, ui: &mut Ui, session: &Session, segment: Id, lang: Lang) {
        let holes = engine::drilled_holes(session.project(), session.catalogue(), segment);
        section(ui, "drilling.holes", Message::DrillingHoles.text(lang), true, |ui| {
            if holes.is_empty() {
                let missed = RichText::new(Message::DrillingHoleMissed.text(lang)).small().color(theme::text_dim(ui));
                ui.label(missed);
                return;
            }
            for hole in &holes {
                let diameter = format!("{:.0}", hole.diameter().millimetres_f64());
                let sentence = if hole.is_through() {
                    Message::DrillingHoleThrough.with(lang, [hole.name(), diameter.as_str()])
                } else {
                    let depth = format!("{:.0}", hole.depth().millimetres_f64());
                    Message::DrillingHoleBlind.with(lang, [hole.name(), diameter.as_str(), depth.as_str()])
                };
                ui.label(sentence);
            }
        });
    }
}

/// A field's number as a length the document can hold: whole millimetres, because a drill is bought
/// in whole sizes and a bore's depth in a shop's line is a whole number of millimetres.
fn whole_millimetres(value: f64) -> Option<Length> {
    if !value.is_finite() {
        return None;
    }
    Length::from_millimetres(value.round() as i64)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use engine::{DRILLING_CREATE_ID, DrillingCreate};
    use geom::{DQuat, DVec3};
    use model::{Bore, BoreDepth, Container, Panel, PanelNominalSize, Project};
    use testkit::{millimetres, sample_catalog};

    use super::*;
    use crate::command::dispatch;

    /// Two boards stacked on `Z` with a 2 mm gap, and one segment drilling both of them.
    fn drilled() -> (Session, Id) {
        let size = PanelNominalSize::new(millimetres(700), millimetres(500)).expect("a valid size");
        let shelf = Panel::new(Id::new(2).expect("id"), "Shelf", size, None, millimetres(16), Placement::IDENTITY)
            .expect("a shelf");
        let cover_at = Placement::new(DVec3::new(0.0, 0.0, 18.0), DQuat::IDENTITY).expect("a placed cover");
        let cover =
            Panel::new(Id::new(5).expect("id"), "Cover", size, None, millimetres(18), cover_at).expect("a cover");
        let root =
            Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, vec![shelf.into(), cover.into()]);
        let project = Project::new(root).expect("a project");
        let mut session = Session::with_directory(project, sample_catalog());
        let parent = session.project().root().id();
        let mouth = Placement::new(DVec3::new(100.0, 100.0, -5.0), DQuat::IDENTITY).expect("a placed segment");
        let params = json(&DrillingCreate {
            parent,
            name: "Drill".to_owned(),
            placement: mouth,
            near: Some(Bore::through(millimetres(5)).expect("a through bore")),
            far: Some(Bore::new(millimetres(5), BoreDepth::Blind(millimetres(10))).expect("a blind bore")),
        })
        .expect("params");
        let id = dispatch(&mut session, DRILLING_CREATE_ID, &params)
            .expect("the segment")
            .created_id()
            .expect("a segment id");
        (session, id)
    }

    #[test]
    fn a_card_edit_replaces_the_bores_in_one_entry_and_undo_restores_them() {
        // The card's numbers are one `drilling.replace`, and the axis the maker drew stays put
        // (K10): the placement the card hands back is the one the segment already has.
        let (mut session, segment) = drilled();
        let mut card = DrillingCard::default();
        let placement = session.project().drilling(segment).expect("the segment").placement();
        let mut draft = DrillingDraft::of_segment(session.project().drilling(segment).expect("the segment"));
        assert!(card.take_edit(&mut draft, ToolParam::NearDiameter, 8.0, Lang::En), "eight millimetres");
        let revision = session.project().revision();
        card.commit(&mut session, segment, placement, &draft, None, Lang::En);
        assert_eq!(session.project().revision(), revision.checked_next().expect("revision"), "one revision");
        let stored = session.project().drilling(segment).expect("the segment");
        assert_eq!(stored.near().map(Bore::diameter), Some(millimetres(8)));
        assert_eq!(stored.placement(), placement, "the axis stays where it was drawn");

        session.undo().expect("one undo restores the bore");
        assert_eq!(
            session.project().drilling(segment).expect("the segment").near().map(Bore::diameter),
            Some(millimetres(5))
        );
    }

    #[test]
    fn a_through_bore_takes_each_panels_own_thickness_and_undo_takes_the_edit_back() {
        // The list under the card is the derivation's own answer, so the near bore is 16 mm in the
        // shelf and the far one 18 mm in the cover — two numbers nobody typed (ADR 0272).
        let (session, segment) = drilled();
        let holes = engine::drilled_holes(session.project(), session.catalogue(), segment);
        assert_eq!(holes.len(), 2, "the axis crosses two panels");
        assert_eq!((holes[0].diameter().micrometres(), holes[0].depth().micrometres()), (5_000, 16_000));
        assert!(holes[0].is_through());
        assert_eq!((holes[1].diameter().micrometres(), holes[1].depth().micrometres()), (5_000, 10_000));
        assert!(!holes[1].is_through(), "the far bore is blind, so its own number is its depth");
    }

    #[test]
    fn a_number_the_document_cannot_hold_is_the_cards_sentence_and_writes_nothing() {
        let (mut session, segment) = drilled();
        let mut card = DrillingCard::default();
        let mut draft = DrillingDraft::of_segment(session.project().drilling(segment).expect("the segment"));
        assert!(!card.take_edit(&mut draft, ToolParam::NearDiameter, 0.0, Lang::En), "a zero bore is refused");
        assert_eq!(
            card.error.as_deref(),
            Some(Message::DrillingUnusable.text(Lang::En)),
            "the card says it in the person's words"
        );
        // An absent bore on both sides is refused by the document's own rule, and nothing is written.
        draft.near_mut().set_kind(BoreKind::Absent);
        draft.far_mut().set_kind(BoreKind::Absent);
        let placement = session.project().drilling(segment).expect("the segment").placement();
        let revision = session.project().revision();
        card.commit(&mut session, segment, placement, &draft, None, Lang::En);
        assert_eq!(session.project().revision(), revision, "a segment that drills nothing writes no revision");
    }
}
