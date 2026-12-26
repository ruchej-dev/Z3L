//! The bridge from drafting records to the scene frame and the viewport's drawn labels.
//!
//! Drafting presentation lives in the document crate as plain world-millimetre lines and labels
//! (ADR 0427). This module copies those marks into the frame's unlit line chains and drafting label
//! list, and paints the labels and live previews in screen space over the viewport, following the
//! drafting grammar's text height, rotation and alignment.

use std::sync::Arc;

use eframe::egui::{self, Align2, FontId, Rect, Ui};
use geom::{DMat4, DVec3};
use model::{DraftingMark, Project, TextAlign};
use scene::{Camera, DraftingLabel, LabelAlign, Polyline, SceneFrame};
use ui::theme;

use crate::gizmo_math::screen_point;

/// Adds every dimension and annotation of `project` to `frame` as drafting marks.
pub fn add_drafting_marks(frame: &mut SceneFrame, project: &Project) {
    for dimension in project.dimensions() {
        if let Ok(mark) = project.dimension_presentation(dimension) {
            add_mark(frame, mark);
        }
    }
    for annotation in project.annotations() {
        if let Ok(mark) = project.annotation_presentation(annotation) {
            add_mark(frame, mark);
        }
    }
}

fn add_mark(frame: &mut SceneFrame, mark: model::DraftingMark) {
    for line in &mark.lines {
        let points: Arc<[DVec3]> = Arc::from([
            DVec3::new(line.start[0], line.start[1], line.start[2]),
            DVec3::new(line.end[0], line.end[1], line.end[2]),
        ]);
        frame.polylines.push(Polyline::in_ink(mark.id, points, DMat4::IDENTITY));
    }
    for text in &mark.texts {
        frame.drafting_labels.push(DraftingLabel {
            id: mark.id,
            position: DVec3::new(text.position[0], text.position[1], text.position[2]),
            text: text.text.clone(),
            height_mm: text.height_mm as f32,
            rotation: text.rotation as f32,
            align: match text.align {
                TextAlign::Left => LabelAlign::Start,
                TextAlign::Center => LabelAlign::Center,
                TextAlign::Right => LabelAlign::End,
            },
            color: None,
        });
    }
}

/// Paints every drafting label of `frame` in the viewport's screen space.
pub fn paint_labels(ui: &Ui, viewport: Rect, camera: Camera, frame: &SceneFrame) {
    let ink = theme::drafting(ui);
    let painter = ui.painter().with_clip_rect(viewport);
    for label in &frame.drafting_labels {
        paint_label(
            ui,
            &painter,
            camera,
            viewport,
            label.position,
            &label.text,
            label.height_mm,
            label.rotation,
            label.align,
            ink,
        );
    }
}

/// Paints one live or committed drafting mark in screen space (preview or overlay).
pub fn paint_mark(ui: &Ui, viewport: Rect, camera: Camera, mark: &DraftingMark, ink: egui::Color32) {
    let painter = ui.painter().with_clip_rect(viewport);
    let stroke = egui::Stroke::new(1.3, ink);
    for line in &mark.lines {
        let Some(start) = screen_point(camera, viewport, DVec3::new(line.start[0], line.start[1], line.start[2]))
        else {
            continue;
        };
        let Some(end) = screen_point(camera, viewport, DVec3::new(line.end[0], line.end[1], line.end[2])) else {
            continue;
        };
        painter.line_segment([start, end], stroke);
    }
    for text in &mark.texts {
        paint_label(
            ui,
            &painter,
            camera,
            viewport,
            DVec3::new(text.position[0], text.position[1], text.position[2]),
            &text.text,
            text.height_mm as f32,
            text.rotation as f32,
            match text.align {
                TextAlign::Left => LabelAlign::Start,
                TextAlign::Center => LabelAlign::Center,
                TextAlign::Right => LabelAlign::End,
            },
            ink,
        );
    }
}

#[allow(clippy::too_many_arguments, reason = "one label carries its anchor, text, height, rotation and alignment")]
fn paint_label(
    ui: &Ui,
    painter: &egui::Painter,
    camera: Camera,
    viewport: Rect,
    position: DVec3,
    text: &str,
    height_mm: f32,
    rotation: f32,
    align: LabelAlign,
    ink: egui::Color32,
) {
    let Some(screen) = screen_point(camera, viewport, position) else {
        return;
    };
    if !viewport.contains(screen) {
        return;
    }
    let depth = (position - camera.eye()).dot(camera.forward()).max(1.0);
    let mm_per_point = camera.world_per_point(depth, f64::from(viewport.height()));
    let points = if mm_per_point > 0.0 { (f64::from(height_mm) / mm_per_point).clamp(8.0, 72.0) as f32 } else { 12.0 };
    let font = FontId::proportional(points);
    let galley = ui.fonts_mut(|fonts| fonts.layout_no_wrap(text.to_owned(), font, ink));
    let direction = DVec3::new(f64::from(rotation.cos()), f64::from(rotation.sin()), 0.0);
    let screen_dir = screen_point(camera, viewport, position + direction);
    let angle = screen_dir
        .map(|end| {
            let delta: egui::Vec2 = end - screen;
            delta.y.atan2(delta.x)
        })
        .unwrap_or(0.0);
    let anchor = match align {
        LabelAlign::Start => Align2::LEFT_CENTER,
        LabelAlign::Center => Align2::CENTER_CENTER,
        LabelAlign::End => Align2::RIGHT_CENTER,
    };
    let shape = egui::epaint::TextShape::new(screen, galley, ink).with_angle_and_anchor(angle, anchor);
    painter.add(shape);
}
