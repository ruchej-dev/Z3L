//! The bridge from drafting records to the scene frame.
//!
//! Drafting presentation lives in the document crate as plain world-millimetre lines and labels
//! (ADR 0427). This module copies those marks into the frame's unlit line chains and drafting label
//! list, so the viewport and a future drawing surface read one derivation and never rebuild the
//! grammar of a dimension.

use std::sync::Arc;

use geom::{DMat4, DVec3};
use model::{Project, TextAlign};
use scene::{DraftingLabel, LabelAlign, Polyline, SceneFrame};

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
