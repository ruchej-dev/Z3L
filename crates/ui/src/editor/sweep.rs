//! The sweep mode: a drawn profile and a drawn trajectory picked in two steps, previewed as the
//! body one command will store (F3, ADR 0358).
//!
//! The `model.create.sweep` cell arms this mode. Its picks are the selection: a closed drawn path is
//! the profile, an open drawn path is the trajectory, and picking the second kind keeps the first
//! pick across the selection change, exactly as the contour boolean keeps its base. The preview is
//! the session overlay drawn in place of the profile drawing, so the person judges the body the check
//! stores and the document sees nothing until `object.sweep.from_paths` runs once. The status bar
//! reads the step's hint from the arm, so every step a person meets is a sentence the bar prints.

use engine::{
    OBJECT_SWEEP_FROM_PATHS_ID, ObjectSweepFromPaths, Session, SweepPathsPlan, is_sweep_profile, is_sweep_trajectory,
};
use model::{Id, Project};
use text::{Lang, Message};

use crate::command::{dispatch, json};

use super::Editor;

/// The armed sweep mode: the two picks, the document revision the preview was built at and the
/// refusal of the last attempt, when there was one.
#[derive(Clone, Debug, PartialEq)]
pub struct SweepArm {
    profile: Option<Id>,
    trajectory: Option<Id>,
    revision: u64,
    previewed: bool,
    refusal: Option<String>,
}

impl SweepArm {
    /// The arm a fresh press starts with: the selection prefills whichever operand it already holds.
    fn picked(project: &Project, selection: &[Id]) -> Self {
        let mut arm = Self {
            profile: None,
            trajectory: None,
            revision: project.revision().get(),
            previewed: false,
            refusal: None,
        };
        arm.absorb_selection(project, selection);
        arm
    }

    /// Reads the picked drawings out of the selection: a closed path is the profile, an open path
    /// is the trajectory, and the last of each kind wins.
    fn absorb_selection(&mut self, project: &Project, selection: &[Id]) {
        for &id in selection {
            if is_sweep_profile(project, id) {
                self.profile = Some(id);
            } else if is_sweep_trajectory(project, id) {
                self.trajectory = Some(id);
            }
        }
    }

    /// The closed drawing picked as the profile, when one is picked.
    pub const fn profile(&self) -> Option<Id> {
        self.profile
    }

    /// The open drawing picked as the trajectory, when one is picked.
    pub const fn trajectory(&self) -> Option<Id> {
        self.trajectory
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
    ///
    /// It reads the arm's own picks: the profile missing, the trajectory missing, or both picked
    /// and the check waiting — so the bar never keeps a second machine beside this one (U133).
    pub const fn hint(&self) -> Message {
        if self.profile.is_none() {
            Message::SweepStepProfile
        } else if self.trajectory.is_none() {
            Message::SweepStepPath
        } else {
            Message::SweepStepReady
        }
    }

    /// The sentence the card prints under its title: the two drawings the check will consume.
    pub fn note(&self, project: &Project, lang: Lang) -> Option<String> {
        let profile = project.node(self.profile?)?.name().to_owned();
        let trajectory = project.node(self.trajectory?)?.name().to_owned();
        Some(Message::SweepNote.with(lang, [profile.as_str(), trajectory.as_str()]))
    }
}

impl Editor {
    /// The armed sweep mode, when one owns the picks.
    pub fn sweep_arm(&self) -> Option<&SweepArm> {
        self.sweep.as_ref()
    }

    /// Arms the sweep mode, prefilled with whichever operand the current selection already holds.
    ///
    /// Another running pointer mode is ended first, because a tool owns the pointer alone: choosing
    /// a second tool is one gesture, and the first wrote nothing (ADR 0076).
    pub fn start_sweep(&mut self, project: &Project) {
        self.leave_pointer_modes();
        self.sweep = Some(SweepArm::picked(project, self.selection.ids()));
    }

    /// Marks the last preview as one the kernel could not build, and keeps the sentence.
    ///
    /// The arm's own rule asks the document; whether the *body* builds only the shell knows, because
    /// only the shell owns the geometry kernel. A refusal drops the check — a check that would store
    /// a body nobody can draw is worse than no check — and the bar says why (W1).
    pub fn refuse_sweep(&mut self, reason: String) {
        if let Some(arm) = self.sweep.as_mut() {
            arm.previewed = false;
            arm.refusal = Some(reason);
        }
    }

    /// Drops the arm and the preview it drew; nothing was written, so undo is untouched.
    pub fn cancel_sweep(&mut self, session: &mut Session) {
        self.sweep = None;
        session.clear_preview();
    }

    /// Rebuilds the sweep preview from the picks and the document, and says whether anything moved.
    ///
    /// The picks are the selection: a closed drawing is the profile and an open drawing is the
    /// trajectory, and a pick of the other kind never clears the one already held. The plan is
    /// recomputed when the picks or the document move, so an edited profile or trajectory re-derives
    /// the body the frame shows. A refusal keeps the last honest picture off the screen and says
    /// why, because a preview that lies is worse than no preview.
    pub fn update_sweep(&mut self, session: &mut Session) -> bool {
        let Some(arm) = self.sweep.as_ref() else {
            return false;
        };
        let mut profile = arm.profile;
        let mut trajectory = arm.trajectory;
        {
            let project = session.project();
            let mut next = SweepArm { profile, trajectory, revision: 0, previewed: false, refusal: None };
            next.absorb_selection(project, self.selection.ids());
            profile = next.profile;
            trajectory = next.trajectory;
            // A pick the document lost or that stopped being that kind leaves the arm.
            if let Some(id) = profile
                && !is_sweep_profile(project, id)
            {
                profile = None;
            }
            if let Some(id) = trajectory
                && !is_sweep_trajectory(project, id)
            {
                trajectory = None;
            }
        }
        let revision = session.project().revision().get();
        // A fresh arm whose selection already holds both picks has nothing built yet, so the same
        // picks at the same revision still need the first preview.
        let settled = arm.previewed || arm.refusal.is_some() || profile.is_none() || trajectory.is_none();
        if settled && profile == arm.profile && trajectory == arm.trajectory && revision == arm.revision {
            return false;
        }
        let built = match (profile, trajectory) {
            (Some(profile), Some(trajectory)) => {
                let request = ObjectSweepFromPaths { profile, trajectory, name: String::new() };
                match SweepPathsPlan::new(session.project(), &request) {
                    Ok(plan) => Ok((profile, plan.geometry())),
                    Err(error) => Err(Some(error.to_string())),
                }
            }
            _ => Err(None),
        };
        let (previewed, refusal) = match built {
            Ok((node, geometry)) => {
                session.set_preview_geometry(node, geometry);
                (true, None)
            }
            Err(reason) => {
                session.clear_preview();
                (false, reason)
            }
        };
        if let Some(arm) = self.sweep.as_mut() {
            arm.profile = profile;
            arm.trajectory = trajectory;
            arm.revision = revision;
            arm.previewed = previewed;
            arm.refusal = refusal;
        }
        true
    }

    /// Stores the previewed sweep as one `object.sweep.from_paths` command and leaves the mode.
    ///
    /// The command validates the whole body before the document changes, so a refusal keeps the arm
    /// live with the sentence in hand. The created body becomes the selection and the tool ends
    /// (F3, ADR 0358).
    pub fn commit_sweep(&mut self, session: &mut Session, lang: Lang) -> Result<Id, String> {
        let arm = self.sweep.clone().ok_or_else(|| Message::ToolSweep.text(lang).to_owned())?;
        if !arm.is_ready() {
            return Err(arm.refusal.unwrap_or_else(|| match (arm.profile, arm.trajectory) {
                (None, _) => Message::SweepNeedsProfile.text(lang).to_owned(),
                (_, None) => Message::SweepNeedsPath.text(lang).to_owned(),
                _ => Message::SweepNotBuilt.text(lang).to_owned(),
            }));
        }
        let (Some(profile), Some(trajectory)) = (arm.profile, arm.trajectory) else {
            return Err(Message::SweepNeedsProfile.text(lang).to_owned());
        };
        let parent =
            session.project().parent_of(profile).ok_or_else(|| Message::SweepNeedsProfile.text(lang).to_owned())?;
        let name = Self::free_name(session, parent, Message::ToolSweep.text(lang));
        let params = ObjectSweepFromPaths { profile, trajectory, name };
        let outcome = dispatch(session, OBJECT_SWEEP_FROM_PATHS_ID, &json(&params)?)?;
        session.clear_preview();
        self.sweep = None;
        let created = outcome.created_id();
        self.select_created(created);
        created.ok_or_else(|| "the sweep command created no node".to_owned())
    }
}
