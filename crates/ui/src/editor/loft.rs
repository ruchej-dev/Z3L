//! The loft mode: closed section drawings collected in click order, previewed as the solid one
//! command will store (F2, ADR 0360).
//!
//! The `model.create.loft` cell arms this mode. Its picks are the selection: every closed drawn path
//! in selection order joins the section list, and clicking further drawings appends them, so the
//! order the person clicks is the order the loft passes through the sections. The preview is the
//! session overlay drawn in place of the first section drawing, so the person judges the body the
//! check stores and the document sees nothing until `object.loft.from_paths` runs once. The status
//! bar reads the step's hint from the arm, and the card lists the sections in order with their end
//! closures.

use engine::{LoftPathsPlan, OBJECT_LOFT_FROM_PATHS_ID, ObjectLoftFromPaths, Session, is_loft_section};
use model::{Id, MIN_LOFT_SECTIONS, Project, SweepEnds};
use text::{Lang, Message};

use crate::command::{dispatch, json};

use super::Editor;

/// The armed loft mode: the ordered section picks, the two end closures, the document revision the
/// preview was built at and the refusal of the last attempt, when there was one.
#[derive(Clone, Debug, PartialEq)]
pub struct LoftArm {
    sections: Vec<Id>,
    ends: SweepEnds,
    revision: u64,
    previewed: bool,
    refusal: Option<String>,
}

impl LoftArm {
    /// The arm a fresh press starts with: the selection's closed section drawings, in its order.
    fn picked(project: &Project, selection: &[Id]) -> Self {
        let mut arm = Self {
            sections: Vec::new(),
            ends: SweepEnds::NONE,
            revision: project.revision().get(),
            previewed: false,
            refusal: None,
        };
        arm.absorb_selection(project, selection);
        arm
    }

    /// Appends the closed path drawings in the selection to the ordered section list, skipping a
    /// drawing that is already held; a non-section pick changes nothing.
    fn absorb_selection(&mut self, project: &Project, selection: &[Id]) {
        for &id in selection {
            if is_loft_section(project, id) && !self.sections.contains(&id) {
                self.sections.push(id);
            }
        }
    }

    /// The ordered section drawings.
    pub fn sections(&self) -> &[Id] {
        &self.sections
    }

    /// How the two ends close.
    pub const fn ends(&self) -> SweepEnds {
        self.ends
    }

    /// The drawing the preview replaces in place: the first section, when one is held.
    pub fn preview_node(&self) -> Option<Id> {
        self.sections.first().copied()
    }

    /// Whether a body is on screen and the check may store it.
    pub const fn is_ready(&self) -> bool {
        self.previewed
    }

    /// Why the last attempt built nothing, or `None` when nothing was refused.
    pub fn refusal(&self) -> Option<&str> {
        self.refusal.as_deref()
    }

    /// The step the arm waits for, in the maker's words and with the keys it takes.
    pub const fn hint(&self) -> Message {
        if self.sections.len() < MIN_LOFT_SECTIONS { Message::LoftStepSections } else { Message::LoftStepReady }
    }

    /// The sentence the card prints under its title: the sections in the order the check consumes
    /// them.
    pub fn note(&self, project: &Project, lang: Lang) -> Option<String> {
        let names: Vec<String> = self
            .sections
            .iter()
            .enumerate()
            .filter_map(|(index, id)| project.node(*id).map(|node| format!("{} {}", index + 1, node.name())))
            .collect();
        (!names.is_empty()).then(|| Message::LoftNote.with(lang, [names.join(" \u{00b7} ").as_str()]))
    }
}

impl Editor {
    /// The armed loft mode, when one owns the picks.
    pub fn loft_arm(&self) -> Option<&LoftArm> {
        self.loft.as_ref()
    }

    /// Arms the loft mode, prefilled with the selection's closed section drawings in order.
    pub fn start_loft(&mut self, project: &Project) {
        self.leave_pointer_modes();
        self.loft = Some(LoftArm::picked(project, self.selection.ids()));
    }

    /// Marks the last preview as one the kernel could not build, and keeps the sentence.
    pub fn refuse_loft(&mut self, reason: String) {
        if let Some(arm) = self.loft.as_mut() {
            arm.previewed = false;
            arm.refusal = Some(reason);
        }
    }

    /// Drops the arm and the preview it drew; nothing was written, so undo is untouched.
    pub fn cancel_loft(&mut self, session: &mut Session) {
        self.loft = None;
        session.clear_preview();
    }

    /// Chooses how the two ends of the loft close; the next update rebuilds the preview.
    pub fn set_loft_ends(&mut self, ends: SweepEnds) {
        if let Some(arm) = self.loft.as_mut() {
            arm.ends = ends;
            arm.previewed = false;
            arm.refusal = None;
        }
    }

    /// Rebuilds the loft preview from the picks, the ends and the document, and says whether
    /// anything moved.
    pub fn update_loft(&mut self, session: &mut Session) -> bool {
        let Some(arm) = self.loft.as_ref() else {
            return false;
        };
        let old_sections = arm.sections.clone();
        let ends = arm.ends;
        let old_revision = arm.revision;
        let settled = arm.previewed || arm.refusal.is_some() || arm.sections.len() < MIN_LOFT_SECTIONS;
        let mut sections = old_sections.clone();
        {
            let project = session.project();
            for &id in self.selection.ids() {
                if is_loft_section(project, id) && !sections.contains(&id) {
                    sections.push(id);
                }
            }
            sections.retain(|id| is_loft_section(project, *id));
        }
        let revision = session.project().revision().get();
        let picks_changed = sections != old_sections;
        if settled && !picks_changed && revision == old_revision {
            return false;
        }
        let ready_enough = sections.len() >= MIN_LOFT_SECTIONS;
        let built = if ready_enough {
            let request = ObjectLoftFromPaths { sections: sections.clone(), name: String::new(), ends };
            match LoftPathsPlan::new(session.project(), &request) {
                Ok(plan) => Ok((plan.sections().first().copied(), plan.geometry())),
                Err(error) => Err(Some(error.to_string())),
            }
        } else {
            Err(None)
        };
        let (previewed, refusal) = match built {
            Ok((Some(node), geometry)) => {
                session.clear_preview();
                session.set_preview_geometry(node, geometry);
                (true, None)
            }
            Ok((None, _)) => {
                session.clear_preview();
                (false, None)
            }
            Err(reason) => {
                session.clear_preview();
                (false, reason)
            }
        };
        if let Some(arm) = self.loft.as_mut() {
            arm.sections = sections;
            arm.ends = ends;
            arm.revision = revision;
            arm.previewed = previewed;
            arm.refusal = refusal;
        }
        true
    }

    /// Stores the previewed loft as one `object.loft.from_paths` command and leaves the mode.
    pub fn commit_loft(&mut self, session: &mut Session, lang: Lang) -> Result<Id, String> {
        let arm = self.loft.clone().ok_or_else(|| Message::ToolLoft.text(lang).to_owned())?;
        if !arm.is_ready() {
            if let Some(reason) = arm.refusal.clone() {
                return Err(reason);
            }
            return Err(if arm.sections.len() < MIN_LOFT_SECTIONS {
                Message::LoftNeedsSections.text(lang).to_owned()
            } else {
                Message::LoftNotBuilt.text(lang).to_owned()
            });
        }
        if arm.sections.len() < MIN_LOFT_SECTIONS {
            return Err(Message::LoftNeedsSections.text(lang).to_owned());
        }
        let first = arm.sections.first().copied().ok_or_else(|| Message::LoftNeedsSections.text(lang).to_owned())?;
        let parent =
            session.project().parent_of(first).ok_or_else(|| Message::LoftNeedsSections.text(lang).to_owned())?;
        let name = Self::free_name(session, parent, Message::ToolLoft.text(lang));
        let params = ObjectLoftFromPaths { sections: arm.sections, name, ends: arm.ends };
        let outcome = dispatch(session, OBJECT_LOFT_FROM_PATHS_ID, &json(&params)?)?;
        session.clear_preview();
        self.loft = None;
        let created = outcome.created_id();
        self.select_created(created);
        created.ok_or_else(|| "the loft command created no node".to_owned())
    }
}
