//! The Home surface: what the house button opens.
//!
//! Home is a start view, not a document surface. It offers a new scene, the system file manager, the
//! recent files the workspace remembers, and the empty template; it reads the recent list and
//! returns one [`HomeAction`], which the shell performs through the same File menu path as the
//! header. Escape and a click on the backdrop dismiss it.

use std::path::{Path, PathBuf};

use egui::{Align, Context, Id, Layout, Modal, RichText, Ui};

use text::Message;

use crate::theme;

/// How far an opening scene has got, as the surface that paints the wait says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpeningStage {
    /// Raw bytes are being read from the scene file; `total` is its size when known.
    Reading {
        /// How many bytes have been read so far.
        done: u64,
        /// The file's own size from metadata, when the file stated one.
        total: Option<u64>,
    },
    /// The bytes are in memory and the container, envelope and assets are being decoded.
    Decoding,
    /// The scene is being prepared for its first frame.
    Preparing,
}

/// What the opening surface is showing: a wait in progress or the sentence that stopped it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpeningStatus<'a> {
    /// The open is still running, at this stage.
    Loading {
        /// The stage to name and, while bytes are known, to measure.
        stage: OpeningStage,
    },
    /// The open could not finish; the sentence is readable until the person closes it.
    Failed {
        /// The refusal the reader or the first evaluation reported.
        error: &'a str,
    },
}

/// What the opening surface asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpeningAction {
    /// Stop the open and keep whatever scene was in front before it started.
    Cancel,
    /// Put the failed opening sentence away.
    Dismiss,
}

/// How far a reading stage has got, as a `0.0..=1.0` bar fraction, when the file's size is known.
pub fn reading_fraction(done: u64, total: u64) -> f32 {
    if total == 0 {
        return 0.0;
    }
    done.min(total) as f32 / total as f32
}

/// Draws the opening state for `file_name` and returns the one action it asked for, if any.
///
/// The surface is a modal so the window underneath keeps drawing but takes no gesture while a scene
/// is read and prepared on its worker: the file name, the stage, a determinate bar while bytes are
/// known or a spinner otherwise, and a Cancel that leaves the tab in front untouched (X156).
pub fn show_opening(ctx: &Context, file_name: &str, status: OpeningStatus<'_>) -> Option<OpeningAction> {
    let mut action = None;
    let response = Modal::new(Id::unique("opening_scene")).backdrop_color(theme::scrim()).show(ctx, |ui| {
        ui.set_width(420.0);
        let lang = crate::language(ui.ctx());
        ui.label(RichText::new(Message::OpeningScene.text(lang)).color(theme::text_dim(ui)));
        ui.add(egui::Label::new(RichText::new(file_name).strong()).wrap_mode(egui::TextWrapMode::Truncate));
        ui.add_space(theme::STEP * 1.5);
        match status {
            OpeningStatus::Loading { stage } => {
                let label = match stage {
                    OpeningStage::Reading { .. } => Message::OpeningReading,
                    OpeningStage::Decoding => Message::OpeningDecoding,
                    OpeningStage::Preparing => Message::OpeningPreparing,
                };
                ui.label(RichText::new(label.text(lang)).color(theme::text_dim(ui)));
                ui.add_space(theme::STEP);
                match stage {
                    OpeningStage::Reading { done, total } => match total {
                        Some(total) if total > 0 => {
                            let fraction = reading_fraction(done, total);
                            ui.add(egui::ProgressBar::new(fraction).corner_radius(theme::RADIUS).show_percentage());
                        }
                        _ => {
                            ui.add(egui::Spinner::new());
                        }
                    },
                    OpeningStage::Decoding | OpeningStage::Preparing => {
                        ui.add(egui::Spinner::new());
                    }
                }
                ui.add_space(theme::STEP * 1.5);
                if ui.button(Message::CancelEsc.text(lang)).clicked() {
                    action = Some(OpeningAction::Cancel);
                }
            }
            OpeningStatus::Failed { error } => {
                ui.label(RichText::new(Message::OpeningFailed.text(lang)).strong());
                ui.add_space(theme::STEP);
                ui.add(egui::Label::new(RichText::new(error).color(theme::danger(ui))).wrap());
                ui.add_space(theme::STEP * 1.5);
                if ui.button(Message::OpeningClose.text(lang)).clicked() {
                    action = Some(OpeningAction::Dismiss);
                }
            }
        }
    });
    if response.should_close() && action.is_none() {
        action = Some(match status {
            OpeningStatus::Loading { .. } => OpeningAction::Cancel,
            OpeningStatus::Failed { .. } => OpeningAction::Dismiss,
        });
    }
    if action.is_none() && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        action = Some(match status {
            OpeningStatus::Loading { .. } => OpeningAction::Cancel,
            OpeningStatus::Failed { .. } => OpeningAction::Dismiss,
        });
    }
    action
}

/// What the Home surface asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HomeAction {
    /// Start a new, empty scene.
    New,
    /// Ask the system file manager for a scene.
    Open,
    /// Start from the empty template.
    EmptyTemplate,
    /// Open one of the recent files.
    OpenRecent(PathBuf),
    /// Dismiss the surface.
    Close,
}

/// Draws the Home surface and returns the one action it asked for, if any.
///
/// The recent list is borrowed from the workspace settings, so Home never owns or edits it; the
/// shell records a path when a scene is actually opened or saved.
pub fn show(ctx: &Context, recent: &[PathBuf]) -> Option<HomeAction> {
    let mut action = None;
    let response = Modal::new(Id::unique("home_surface")).backdrop_color(theme::scrim()).show(ctx, |ui| {
        ui.set_width(560.0);
        ui.horizontal(|ui| {
            ui.heading(theme::PRODUCT_NAME);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let close = ui.button(Message::HomeClose.text(crate::language(ctx)));
                crate::targets::register_control(
                    ctx,
                    "ui.home.close",
                    Message::HomeClose.text(crate::language(ctx)),
                    true,
                    None,
                    &close,
                );
                if close.clicked() {
                    action = Some(HomeAction::Close);
                }
            });
        });
        ui.label(RichText::new(Message::HomeStartScene.text(crate::language(ui.ctx()))).color(theme::text_dim(ui)));
        ui.add_space(theme::STEP * 2.0);
        ui.horizontal(|ui| {
            let new = ui.add(
                egui::Button::new(RichText::new(Message::HomeNewScene.text(crate::language(ui.ctx()))).size(14.0))
                    .min_size(egui::vec2(150.0, 32.0)),
            );
            crate::targets::register_control(
                ui.ctx(),
                "ui.home.new",
                Message::HomeNewScene.text(crate::language(ui.ctx())),
                true,
                None,
                &new,
            );
            if new.clicked() {
                action = Some(HomeAction::New);
            }
            let open = ui.add(
                egui::Button::new(RichText::new(Message::HomeOpenScene.text(crate::language(ui.ctx()))).size(14.0))
                    .min_size(egui::vec2(150.0, 32.0)),
            );
            crate::targets::register_control(
                ui.ctx(),
                "ui.home.open",
                Message::HomeOpenScene.text(crate::language(ui.ctx())),
                true,
                None,
                &open,
            );
            if open.clicked() {
                action = Some(HomeAction::Open);
            }
        });
        ui.add_space(theme::STEP * 2.0);
        template_card(ui, &mut action);
        ui.add_space(theme::STEP * 2.0);
        ui.label(RichText::new(Message::HomeRecentFiles.text(crate::language(ui.ctx()))).strong());
        if recent.is_empty() {
            ui.label(RichText::new(Message::HomeNoScene.text(crate::language(ui.ctx()))).color(theme::text_dim(ui)));
        } else {
            egui::ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                for path in recent {
                    recent_row(ui, path, &mut action);
                }
            });
        }
    });
    let rect = response.response.rect;
    crate::targets::register(
        ctx,
        crate::targets::Target::new(
            crate::targets::ids::HOME,
            Message::HomeStartScene.text(crate::language(ctx)),
            crate::targets::TargetKind::Surface,
        )
        .rect(rect.is_positive().then_some(rect)),
    );
    if response.should_close() {
        action = Some(HomeAction::Close);
    }
    if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        action = Some(HomeAction::Close);
    }
    action
}

/// The empty-template card: the one template the build ships with.
fn template_card(ui: &mut Ui, action: &mut Option<HomeAction>) {
    egui::Frame::new()
        .fill(theme::panel(ui))
        .stroke(egui::Stroke::new(1.0, theme::line(ui)))
        .corner_radius(egui::CornerRadius::same(theme::RADIUS))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(Message::HomeEmptyTemplate.text(crate::language(ui.ctx()))).strong());
                    ui.label(
                        RichText::new(Message::HomeEmptyTemplateHint.text(crate::language(ui.ctx())))
                            .small()
                            .color(theme::text_dim(ui)),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(Message::HomeUseTemplate.text(crate::language(ui.ctx()))).clicked() {
                        *action = Some(HomeAction::EmptyTemplate);
                    }
                });
            });
        });
}

/// One recent file: its name and its directory in one selectable row.
fn recent_row(ui: &mut Ui, path: &Path, action: &mut Option<HomeAction>) {
    let name =
        path.file_name().and_then(|name| name.to_str()).unwrap_or(Message::HomeUnnamed.text(crate::language(ui.ctx())));
    let directory = path.parent().map(|parent| parent.display().to_string()).unwrap_or_default();
    let label = egui::RichText::new(format!("{name}\n{directory}"));
    let response = ui.selectable_label(false, label);
    if response.clicked() {
        *action = Some(HomeAction::OpenRecent(path.to_path_buf()));
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use egui::epaint::Shape;

    use super::*;

    fn drawn_text(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        fn walk(shape: &Shape, out: &mut Vec<String>) {
            match shape {
                Shape::Text(text) => out.push(text.galley.text().to_owned()),
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for clipped in shapes {
            walk(&clipped.shape, &mut out);
        }
        out
    }

    /// Runs the surface twice and returns the text it drew.
    ///
    /// A modal is an `egui::Area`: its first pass measures the content and only the second one
    /// paints, so a single pass would report an empty window even when the surface is correct.
    fn drawn_home(recent: &[PathBuf]) -> Vec<String> {
        let ctx = Context::default();
        theme::install(&ctx);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0))),
            ..Default::default()
        };
        let first = ctx.run_ui(input.clone(), |ui| {
            show(ui.ctx(), recent);
        });
        first.drop_without_applying_deltas();
        let output = ctx.run_ui(input, |ui| {
            show(ui.ctx(), recent);
        });
        let texts = drawn_text(&output.shapes);
        output.drop_without_applying_deltas();
        texts
    }

    #[test]
    fn home_names_the_start_actions_and_the_recent_file() {
        let texts = drawn_home(&[PathBuf::from("/tmp/cabinet.z3l")]);
        for expected in ["New scene", "Open scene…", "Empty template", "cabinet.z3l"] {
            assert!(texts.iter().any(|text| text.contains(expected)), "{expected} is missing: {texts:?}");
        }
    }

    #[test]
    fn home_says_so_when_nothing_was_opened_yet() {
        let texts = drawn_home(&[]);
        assert!(texts.iter().any(|text| text.contains("No scene opened yet")), "{texts:?}");
    }

    #[test]
    fn the_opening_state_names_the_file_its_stage_and_a_refusal() {
        let ctx = Context::default();
        theme::install(&ctx);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0))),
            ..Default::default()
        };
        let first = ctx.run_ui(input.clone(), |ui| {
            show_opening(
                ui.ctx(),
                "kitchen.z3l",
                OpeningStatus::Loading { stage: OpeningStage::Reading { done: 25, total: Some(100) } },
            );
        });
        first.drop_without_applying_deltas();
        let second = ctx.run_ui(input.clone(), |ui| {
            show_opening(
                ui.ctx(),
                "kitchen.z3l",
                OpeningStatus::Loading { stage: OpeningStage::Reading { done: 25, total: Some(100) } },
            );
        });
        let texts = drawn_text(&second.shapes);
        second.drop_without_applying_deltas();
        for expected in ["Opening scene", "kitchen.z3l", "Reading bytes", "25%"] {
            assert!(texts.iter().any(|text| text.contains(expected)), "{expected} is missing: {texts:?}");
        }
        let failed = ctx.run_ui(input, |ui| {
            show_opening(ui.ctx(), "broken.z3l", OpeningStatus::Failed { error: "not a scene file" });
        });
        let texts = drawn_text(&failed.shapes);
        failed.drop_without_applying_deltas();
        for expected in ["broken.z3l", "The scene could not be opened", "not a scene file"] {
            assert!(texts.iter().any(|text| text.contains(expected)), "{expected} is missing: {texts:?}");
        }
    }
}
