//! The assistant's visible interface actions: a short-lived highlight over the target control and
//! the sentence that names what it just did (J37).
//!
//! An assistant view operation is still an action a person should be able to watch. The shell keeps
//! the last one here: its target rectangle is recorded each frame by the surface that draws it, and
//! this module resolves the rectangle, animates a quiet accent outline with a pulse and a click/focus
//! marker, and names the action in the status bar and the assistant panel until it expires or the
//! turn is stopped. Nothing here writes a document or holds view state of a document: the rects and
//! the log are the window's own, and an action the assistant takes leaves no revision and no undo
//! entry.
//!
//! Changes when: the feedback's geometry, its timing, its inks or the list of names it shows change.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use eframe::egui::{self, Pos2, Rect};
use ui::theme;

/// How long one action's highlight and sentence stay on screen, in seconds.
pub(crate) const FEEDBACK_SECONDS: f32 = 1.6;

/// How many action sentences the window remembers for the event log.
pub(crate) const LOG_LIMIT: usize = 32;

/// What kind of action the marker is showing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FeedbackKind {
    /// A surface was opened or closed.
    Surface,
    /// A tab became active.
    Tab,
    /// A side panel changed visibility or fold.
    Panel,
    /// Nodes were selected or found in the tree.
    Navigate,
    /// A field took keyboard focus.
    Focus,
    /// A field was filled with text.
    Type,
    /// A named control was pressed.
    Click,
}

/// One recorded assistant action, named for the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UiLogLine {
    /// The action's stable word (`open materials`, `select 1 node(s)`, …).
    pub(crate) action: String,
    /// The full sentence the panel and status bar show.
    pub(crate) sentence: String,
}

/// One live highlight: what was done, where, and when it started.
#[derive(Clone, Debug)]
pub(crate) struct UiFeedback {
    /// The sentence the status line and panel show.
    pub(crate) sentence: String,
    /// What kind of marker to paint.
    pub(crate) kind: FeedbackKind,
    /// The target rect key resolved against the window's recorded rects.
    pub(crate) target: String,
    /// The text a typing action filled in, shown beside the target while it is live.
    pub(crate) typed: Option<String>,
    /// When the action happened.
    pub(crate) started: Instant,
    /// How long it stays visible.
    pub(crate) duration: Duration,
}

/// The window's assistant feedback state: the live highlight, the action log and the rectangles the
/// surfaces recorded this frame.
#[derive(Debug, Default)]
pub(crate) struct AssistantUi {
    active: Option<UiFeedback>,
    log: Vec<UiLogLine>,
    rects: HashMap<String, Rect>,
    /// The last highlighted rectangle resolved when it was recorded, kept for a test even after the
    /// surface stopped drawing.
    resolved: Option<Rect>,
}

impl AssistantUi {
    /// Remembers where a named target drew this frame, so a later action can highlight it.
    pub(crate) fn remember_rect(&mut self, key: impl Into<String>, rect: Rect) {
        if rect.is_positive() {
            self.rects.insert(key.into(), rect);
        } else {
            self.rects.remove(&key.into());
        }
    }

    /// Records one assistant view action: the sentence names it, and the target key says where the
    /// accent outline and marker go.
    pub(crate) fn record(
        &mut self,
        action: impl Into<String>,
        kind: FeedbackKind,
        target: impl Into<String>,
        typed: Option<String>,
    ) -> String {
        let action = action.into();
        let target = target.into();
        let sentence = match &typed {
            Some(text) => format!("{action}: {text}"),
            None => action.clone(),
        };
        let line = UiLogLine { action: action.clone(), sentence: sentence.clone() };
        self.log.push(line);
        if self.log.len() > LOG_LIMIT {
            self.log.remove(0);
        }
        self.resolved = self.rects.get(&target).copied();
        self.active = Some(UiFeedback {
            sentence: sentence.clone(),
            kind,
            target,
            typed,
            started: Instant::now(),
            duration: Duration::from_secs_f32(FEEDBACK_SECONDS),
        });
        sentence
    }

    /// Clears the highlight and the panel's activity line, keeping the event log.
    pub(crate) fn clear(&mut self) {
        self.active = None;
        self.resolved = None;
    }

    /// The live feedback, if it has not expired yet.
    pub(crate) fn active(&self, now: Instant) -> Option<&UiFeedback> {
        self.active.as_ref().filter(|feedback| now.duration_since(feedback.started) < feedback.duration)
    }

    /// Drops the highlight once its lifetime is over.
    pub(crate) fn expire(&mut self, now: Instant) {
        if self.active.as_ref().is_some_and(|feedback| now.duration_since(feedback.started) >= feedback.duration) {
            self.active = None;
            self.resolved = None;
        }
    }

    /// Whether a highlight is still live at `now`.
    pub(crate) fn is_live(&self, now: Instant) -> bool {
        self.active(now).is_some()
    }

    /// The sentence the status bar and the assistant panel show while an action is live.
    pub(crate) fn sentence(&self, now: Instant) -> Option<&str> {
        self.active(now).map(|feedback| feedback.sentence.as_str())
    }

    /// The last resolved highlight rectangle, for a headless test of its geometry (J37).
    #[cfg(test)]
    pub(crate) fn highlighted_rect(&self) -> Option<Rect> {
        self.resolved
    }

    /// The action log, oldest first.
    #[cfg(test)]
    pub(crate) fn log(&self) -> &[UiLogLine] {
        &self.log
    }

    /// Paints the live highlight over the frame, if one is live.
    ///
    /// The outline is an accent casing with a pulse whose phase is the fraction of the lifetime
    /// elapsed; a click or focus action also draws a small ring marker at the target's centre, and a
    /// typing action draws the text it filled beside the target. The painter sits on the foreground
    /// layer so no panel, window or scene drawable hides the marker, and the frame asks for another
    /// repaint until the highlight expires.
    pub(crate) fn paint(&mut self, ui: &mut egui::Ui, now: Instant) {
        self.expire(now);
        let Some(feedback) = self.active(now).cloned() else {
            return;
        };
        let Some(rect) = self.rects.get(&feedback.target).copied().or_else(|| self.fallback_rect(ui)) else {
            return;
        };
        self.resolved = Some(rect);
        let elapsed = now.duration_since(feedback.started).as_secs_f32();
        let fraction = (elapsed / feedback.duration.as_secs_f32()).clamp(0.0, 1.0);
        let fade = (1.0 - fraction).clamp(0.0, 1.0);
        let accent = theme::accent(ui);
        let outline = theme::at_opacity(accent, (fade * 100.0).round() as u32);
        let fill = theme::at_opacity(theme::accent_fill(ui), (fade * 22.0).round() as u32);
        let highlight = highlight_rect(rect);
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("assistant_ui_feedback"));
        let painter = ui.ctx().layer_painter(layer);
        painter.rect_filled(highlight, theme::RADIUS, fill);
        painter.rect_stroke(highlight, theme::RADIUS, egui::Stroke::new(2.0, outline), egui::StrokeKind::Inside);
        let (marker, radius) = marker_point(highlight, feedback.kind);
        if matches!(feedback.kind, FeedbackKind::Click | FeedbackKind::Focus | FeedbackKind::Type) {
            painter.circle_filled(marker, radius, fill);
            painter.circle_stroke(marker, radius, egui::Stroke::new(1.5, outline));
        }
        if let Some(text) = &feedback.typed {
            let label = format!("⌨ {text}");
            let galley = painter.layout_no_wrap(label, egui::FontId::proportional(12.0), theme::text(ui));
            let chip = Rect::from_min_size(
                Pos2::new(highlight.left(), (highlight.top() - galley.size().y - 6.0).max(4.0)),
                galley.size() + egui::vec2(10.0, 4.0),
            );
            painter.rect_filled(chip, theme::RADIUS, theme::at_opacity(theme::panel(ui), 96));
            painter.rect_stroke(chip, theme::RADIUS, egui::Stroke::new(1.0, outline), egui::StrokeKind::Inside);
            painter.galley(chip.min + egui::vec2(5.0, 2.0), galley, theme::text(ui));
        }
        ui.ctx().request_repaint_after(Duration::from_millis(16));
    }

    /// The viewport or whole screen, when a target rectangle has not been drawn yet.
    fn fallback_rect(&self, ui: &egui::Ui) -> Option<Rect> {
        let rect = ui.ctx().content_rect();
        rect.is_positive().then_some(rect)
    }
}

/// The outline rectangle around a target, grown by a small padding so it never overlaps the text it
/// marks.
pub(crate) fn highlight_rect(target: Rect) -> Rect {
    target.expand(3.0)
}

/// The marker point and radius for an action over its highlighted rectangle.
pub(crate) fn marker_point(highlight: Rect, kind: FeedbackKind) -> (Pos2, f32) {
    let radius = match kind {
        FeedbackKind::Click => 13.0,
        FeedbackKind::Focus | FeedbackKind::Type => 10.0,
        FeedbackKind::Surface | FeedbackKind::Tab | FeedbackKind::Panel | FeedbackKind::Navigate => 4.0,
    };
    (highlight.center(), radius)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn a_feedback_highlight_wraps_its_target_and_has_a_marker_for_each_kind() {
        let target = Rect::from_min_size(Pos2::new(10.0, 20.0), egui::vec2(100.0, 40.0));
        let highlight = highlight_rect(target);
        assert_eq!(highlight.left(), 7.0);
        assert_eq!(highlight.right(), 113.0);
        assert_eq!(highlight.top(), 17.0);
        assert_eq!(highlight.bottom(), 63.0);
        for (kind, radius) in [
            (FeedbackKind::Click, 13.0),
            (FeedbackKind::Focus, 10.0),
            (FeedbackKind::Type, 10.0),
            (FeedbackKind::Surface, 4.0),
            (FeedbackKind::Tab, 4.0),
            (FeedbackKind::Panel, 4.0),
            (FeedbackKind::Navigate, 4.0),
        ] {
            let (point, r) = marker_point(highlight, kind);
            assert_eq!(point, highlight.center(), "the marker sits on the target for {kind:?}");
            assert_eq!(r, radius, "the radius is fixed per kind for {kind:?}");
        }
    }

    #[test]
    fn an_action_records_its_rect_sentence_and_expires() {
        let mut ui = AssistantUi::default();
        let rect = Rect::from_min_size(Pos2::new(4.0, 8.0), egui::vec2(80.0, 20.0));
        ui.remember_rect("assistant.field", rect);
        let sentence =
            ui.record("type into assistant_input", FeedbackKind::Type, "assistant.field", Some("front".to_owned()));
        assert_eq!(sentence, "type into assistant_input: front");
        assert_eq!(ui.highlighted_rect(), Some(rect), "the target rect is resolved when recorded");
        let now = Instant::now();
        assert!(ui.is_live(now), "a fresh action is live");
        assert_eq!(ui.sentence(now), Some("type into assistant_input: front"));
        assert_eq!(ui.log().len(), 1, "the action log keeps the sentence");
        assert_eq!(ui.log().first().map(|line| line.action.as_str()), Some("type into assistant_input"));

        ui.expire(now + Duration::from_secs_f32(FEEDBACK_SECONDS + 0.01));
        assert!(!ui.is_live(now), "an expired action draws nothing");
        assert_eq!(ui.log().len(), 1, "expiry keeps the log");
        assert!(ui.highlighted_rect().is_none(), "and drops the live rectangle");
    }

    #[test]
    fn clearing_drops_the_highlight_and_bounds_the_log() {
        let mut ui = AssistantUi::default();
        for n in 0..(LOG_LIMIT + 5) {
            ui.record(format!("action {n}"), FeedbackKind::Navigate, "viewport", None);
        }
        assert_eq!(ui.log().len(), LOG_LIMIT, "the log is bounded");
        assert_eq!(ui.log().first().map(|line| line.action.as_str()), Some("action 5"));
        ui.clear();
        assert!(!ui.is_live(Instant::now()));
    }
}
