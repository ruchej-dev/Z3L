//! The origin card shared by every node kind.
//!
//! The coordinates are the origin local to the parent container and are entered in millimetres.
//! Rotation is shown as intrinsic XYZ Euler angles in degrees; the document keeps a unit
//! quaternion, so the angles are only a view of it. Every field is a scrub: a drag shows the running
//! number and commits it once on release, so the whole gesture is one command and one undo entry;
//! typed text lands after a short debounce, and Escape during a drag puts the value back. Each field
//! changes its own component and leaves the other five exactly as the document holds them, so a
//! translation edit keeps the stored quaternion bit-for-bit and a rotation edit keeps the stored
//! translation.
//!
//! A drag moves a coordinate by one millimetre per point of travel and prints whole millimetres: a
//! place in the workshop is a whole number, and a fraction per point made a piece creep (U137,
//! ADR 0278). An angle keeps its fraction of a degree. A number typed into any field is read as it
//! is written, however fine, so a measured 12.5 still lands where it was measured.
//!
//! While a gizmo drags the node, the card shows the placement that gesture would write instead of the
//! one the document still holds: a drag previews and writes nothing until its release, so the shell
//! hands the live placement in and the fields follow the hand (U137, ADR 0278).

use std::ops::RangeInclusive;

use egui::{RichText, Ui};
use engine::node_cmds::{NODE_CONTACT_DETACH_ID, NODE_CONTACT_PLANE_CLEAR_ID, NODE_PLACEMENT_SET_ID};
use engine::{EditScope, NodeContactDetach, NodeContactPlaneClear, NodePlacementSet, Session};
use model::{Id, Placement};
use text::{Lang, Message};

use crate::command::{dispatch, json};
use crate::editor::{ContactArm, ContactTarget};
use crate::form::labeled_against;
use crate::scrub::{self, CommitPolicy, Parse, Scrub};
use crate::section::section;
use crate::theme;

/// Persistent state of the placement card.
#[derive(Debug, Default)]
pub(crate) struct PlacementCard {
    draft: Option<Draft>,
    error: Option<String>,
}

/// What the contact section asked the editor to do with the armed gesture (H5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PlacementAction {
    /// No contact gesture changed this frame.
    #[default]
    None,
    /// Arm the contact-plane pick on this node.
    ArmPlane,
    /// Arm the host-face pick on this node.
    ArmHost,
    /// Flip the armed plane normal.
    FlipNormal,
    /// Drop the armed contact gesture, because the plane was cleared or the item detached.
    CancelContact,
}

/// The placement as the fields show it, and the document placement it was read from.
///
/// `base` detects a change made elsewhere, for example by undo or the viewport: the card re-reads
/// the document instead of letting a stale draft overwrite a restored placement. The numbers are
/// millimetres and degrees because that is what a field scrubs; the document keeps micrometres and a
/// unit quaternion, and the card converts at the command boundary.
#[derive(Clone, Debug, PartialEq)]
struct Draft {
    node: Id,
    base: Placement,
    x: f64,
    y: f64,
    z: f64,
    rx: f64,
    ry: f64,
    rz: f64,
}

impl Draft {
    fn new(node: Id, base: Placement) -> Option<Self> {
        let [x, y, z] = base.translation_lengths()?;
        let rotation = base.rotation_euler();
        Some(Self {
            node,
            base,
            x: x.millimetres_f64(),
            y: y.millimetres_f64(),
            z: z.millimetres_f64(),
            rx: rotation.x.degrees_f64(),
            ry: rotation.y.degrees_f64(),
            rz: rotation.z.degrees_f64(),
        })
    }

    /// The component one field edits.
    fn axis(&mut self, axis: Axis) -> &mut f64 {
        match axis {
            Axis::X => &mut self.x,
            Axis::Y => &mut self.y,
            Axis::Z => &mut self.z,
            Axis::Rx => &mut self.rx,
            Axis::Ry => &mut self.ry,
            Axis::Rz => &mut self.rz,
        }
    }
}

/// One component of the placement: a translation axis in millimetres or a rotation axis in degrees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    X,
    Y,
    Z,
    Rx,
    Ry,
    Rz,
}

impl Axis {
    /// The three translation fields, in the order the card draws them.
    const TRANSLATION: [Self; 3] = [Self::X, Self::Y, Self::Z];

    /// The three rotation fields, in the order the card draws them.
    const ROTATION: [Self; 3] = [Self::Rx, Self::Ry, Self::Rz];

    fn label(self) -> &'static str {
        match self {
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
            Self::Rx => "X",
            Self::Ry => "Y",
            Self::Rz => "Z",
        }
    }

    /// The unit drawn beside the field, never inside it.
    fn unit(self) -> &'static str {
        match self {
            Self::X | Self::Y | Self::Z => "mm",
            Self::Rx | Self::Ry | Self::Rz => "°",
        }
    }

    /// How far one point of a drag moves the number, and the digits the field prints it with.
    ///
    /// A coordinate is a place in the workshop, and the hand that moves a piece reads it in whole
    /// millimetres: one point of travel is one millimetre, so a drag of ten points puts the piece
    /// 10 mm away and the field prints `10` (U137, ADR 0278). An angle keeps its fraction of a
    /// degree: a board turned by hand is rarely turned by a whole one, and a millidegree is what
    /// the document stores. Typing is unaffected either way — a fraction typed into any field is
    /// what the document takes, and only the drag rounds.
    fn step(self) -> (f64, usize) {
        match self {
            Self::X | Self::Y | Self::Z => (1.0, 0),
            Self::Rx | Self::Ry | Self::Rz => (0.5, 3),
        }
    }

    /// How the typed text becomes a number: a length or an angle, both with the document's precision.
    fn parse(self) -> Parse {
        match self {
            Self::X | Self::Y | Self::Z => scrub::parse_millimetres,
            Self::Rx | Self::Ry | Self::Rz => scrub::parse_degrees,
        }
    }

    /// The range a drag stays inside; the command validates what the field allows.
    fn range(self) -> RangeInclusive<f64> {
        match self {
            Self::X | Self::Y | Self::Z => -1_000_000.0..=1_000_000.0,
            Self::Rx | Self::Ry | Self::Rz => -360_000.0..=360_000.0,
        }
    }

    /// The index of a translation axis inside a three-component vector.
    fn index(self) -> Option<usize> {
        match self {
            Self::X => Some(0),
            Self::Y => Some(1),
            Self::Z => Some(2),
            Self::Rx | Self::Ry | Self::Rz => None,
        }
    }
}

impl PlacementCard {
    /// Draws the local placement of `node` and dispatches an accepted edit.
    ///
    /// `live` is the placement a drag in flight would write, when the shell is carrying this node:
    /// a drag previews and writes nothing until it ends, so this is the only way the fields can
    /// follow the hand. The card shows that placement and an edit is written from it, so the number
    /// on screen is the number the field edits whatever moved the piece (U137).
    ///
    /// The root container defines the world frame and has no placement, so it never reaches here.
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        session: &mut Session,
        node: Id,
        live: Option<Placement>,
        contact: Option<ContactArm>,
    ) -> PlacementAction {
        // One token per frame for the six fields: the edit that takes it owns one undo entry.
        let fresh = session.edit_scope();
        let Some(current) = live.or_else(|| session.project().node(node).map(|node| node.placement())) else {
            self.draft = None;
            self.error = None;
            return PlacementAction::None;
        };
        if self.draft.as_ref().is_none_or(|draft| draft.node != node || draft.base != current) {
            self.error = None;
            self.draft = Draft::new(node, current);
        }

        let lang = crate::language(ui.ctx());

        let Some(draft) = self.draft.as_mut() else {
            ui.colored_label(theme::danger(ui), Message::OriginOutOfRange.text(crate::language(ui.ctx())));
            return PlacementAction::None;
        };

        let plane = session.project().contact_plane(node);
        let binding = session.project().contact_host(node);
        let host_name = binding
            .as_ref()
            .and_then(|binding| session.project().node(binding.host()).map(|host| host.name().to_owned()));
        let armed_plane = contact.is_some_and(|arm| arm.node == node && arm.target == ContactTarget::Plane);
        let armed_host = contact.is_some_and(|arm| arm.node == node && arm.target == ContactTarget::Host);

        let mut edits: Vec<(Axis, f64, EditScope)> = Vec::new();
        let mut cancelled: Vec<EditScope> = Vec::new();
        let mut refused: Option<Message> = None;
        let mut detach = false;
        let mut clear_plane = false;
        let mut action = PlacementAction::None;

        // The transform folds like Blender's, and is open by default because it is the live
        // readout of a carried piece (U137). Its two captions and their rows sit in the one column
        // the section body gives every card (U136, U145).
        section(ui, "placement.transform", Message::Transform.text(lang), true, |ui| {
            ui.label(RichText::new(Message::Location.text(lang)).strong());
            for axis in Axis::TRANSLATION {
                labeled_against(ui, axis.label(), |ui| {
                    let outcome = draw_axis(ui, axis, draft.axis(axis), fresh);
                    if outcome.commit
                        && let Some(scope) = outcome.scope
                    {
                        edits.push((axis, *draft.axis(axis), scope));
                    }
                    refused = refused.or(outcome.error);
                    cancelled.extend(outcome.cancelled);
                });
            }
            ui.add_space(theme::STEP);
            ui.label(RichText::new(Message::Rotation.text(lang)).strong());
            for axis in Axis::ROTATION {
                labeled_against(ui, axis.label(), |ui| {
                    let outcome = draw_axis(ui, axis, draft.axis(axis), fresh);
                    if outcome.commit
                        && let Some(scope) = outcome.scope
                    {
                        edits.push((axis, *draft.axis(axis), scope));
                    }
                    refused = refused.or(outcome.error);
                    cancelled.extend(outcome.cancelled);
                });
            }
        });
        section(ui, "placement.contact", Message::ContactPlane.text(lang), true, |ui| {
            match &plane {
                Some(plane) => {
                    let origin = plane.origin().map(|value| value.to_string());
                    ui.label(
                        Message::ContactPlaneOrigin
                            .with(lang, [origin[0].as_str(), origin[1].as_str(), origin[2].as_str()]),
                    );
                    let normal = plane.normal();
                    let [nx, ny, nz] = [trim_float(normal.x), trim_float(normal.y), trim_float(normal.z)];
                    ui.label(Message::ContactPlaneNormal.with(lang, [nx.as_str(), ny.as_str(), nz.as_str()]));
                }
                None => {
                    ui.label(Message::ContactNoPlane.text(lang));
                }
            }
            if armed_plane {
                ui.label(Message::ContactPlaneArmed.text(lang));
            }
            if armed_host {
                ui.label(Message::ContactHostArmed.text(lang));
            }
            if ui.button(Message::CmdSetContactPlane.text(lang)).clicked() {
                action = PlacementAction::ArmPlane;
            }
            let mut flipped = contact.is_some_and(|arm| arm.node == node && arm.flip);
            let flip =
                ui.add_enabled(armed_plane, egui::Checkbox::new(&mut flipped, Message::ContactPlaneFlip.text(lang)));
            let flip = if armed_plane {
                flip
            } else {
                flip.on_disabled_hover_text(Message::ContactPlaneFlipNeedsArm.text(lang))
            };
            if flip.changed() && armed_plane {
                action = PlacementAction::FlipNormal;
            }
            let placed = ui.add_enabled(plane.is_some(), egui::Button::new(Message::CmdPlaceOnContact.text(lang)));
            let placed = if plane.is_some() {
                placed
            } else {
                placed.on_disabled_hover_text(Message::ContactAttachNeedsPlane.text(lang))
            };
            if placed.clicked() {
                action = PlacementAction::ArmHost;
            }
            let cleared = ui.add_enabled(plane.is_some(), egui::Button::new(Message::CmdClearContactPlane.text(lang)));
            if cleared.clicked() {
                clear_plane = true;
                action = PlacementAction::CancelContact;
            }
            if let Some(binding) = &binding {
                let sentence = match &host_name {
                    Some(name) => Message::ContactAttached.with(lang, [name.as_str()]),
                    None => Message::ContactHostMissing.with(lang, [&binding.host().to_string()]),
                };
                ui.label(sentence);
                if ui.button(Message::CmdDetachContact.text(lang)).clicked() {
                    detach = true;
                    action = PlacementAction::CancelContact;
                }
            }
        });
        if let Some(message) = refused {
            ui.colored_label(theme::danger(ui), message.text(lang));
        }

        for scope in cancelled {
            session.cancel_edit(scope);
        }

        if let Some(error) = &self.error {
            ui.colored_label(theme::danger(ui), error);
        }
        if clear_plane {
            let params = NodeContactPlaneClear { node };
            if let Ok(params) = json(&params) {
                match dispatch(session, NODE_CONTACT_PLANE_CLEAR_ID, &params) {
                    Ok(_) => self.error = None,
                    Err(error) => self.error = Some(error),
                }
            }
            self.draft = None;
            ui.ctx().request_repaint();
            return action;
        }
        if detach {
            if let Ok(params) = json(&NodeContactDetach { node }) {
                match dispatch(session, NODE_CONTACT_DETACH_ID, &params) {
                    Ok(_) => self.error = None,
                    Err(error) => self.error = Some(error),
                }
            }
            self.draft = None;
            ui.ctx().request_repaint();
            return action;
        }
        if edits.is_empty() {
            return action;
        }
        for (axis, value, scope) in edits {
            match apply_axis(session, node, current, axis, value, scope, lang) {
                Ok(()) => self.error = None,
                Err(error) => self.error = Some(error),
            }
        }
        self.draft = None;
        ui.ctx().request_repaint();
        action
    }
}

/// A direction component as the card shows it: up to three decimals with trailing zeros trimmed.
fn trim_float(value: f64) -> String {
    let text = format!("{value:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text.is_empty() || text == "-0" { "0".to_owned() } else { text.to_owned() }
}

/// Draws one axis field and hands back what it reported.
fn draw_axis(ui: &mut Ui, axis: Axis, value: &mut f64, fresh: EditScope) -> crate::scrub::FieldOutcome {
    let (speed, decimals) = axis.step();
    Scrub::new(value)
        .speed(speed)
        .range(axis.range())
        .decimals(decimals)
        // The one box width every number in the inspector draws at: the transform's fields are the
        // panel's size fields, not a second column of their own (U149).
        .width(crate::scrub::FIELD_WIDTH)
        .unit(axis.unit())
        .parse(axis.parse())
        .policy(CommitPolicy::OnRelease)
        .edit(fresh)
        .show(ui)
}

/// Writes one component of `current` and leaves the rest of the placement exactly as it holds it.
fn apply_axis(
    session: &mut Session,
    node: Id,
    current: Placement,
    axis: Axis,
    value: f64,
    scope: EditScope,
    lang: Lang,
) -> Result<(), String> {
    let mut placement = current;
    if let Some(index) = axis.index() {
        let mut translation = current.translation_lengths().ok_or_else(|| {
            Message::FieldWithError.with(lang, [axis.label(), Message::LengthErrorOutOfRange.text(lang)])
        })?;
        let Some(length) = scrub::millimetres(value) else {
            return Err(Message::FieldWithError.with(lang, [axis.label(), Message::LengthErrorOutOfRange.text(lang)]));
        };
        if let Some(slot) = translation.get_mut(index) {
            *slot = length;
        }
        if current.translation_lengths() != Some(translation) {
            placement = placement
                .with_translation(translation[0], translation[1], translation[2])
                .map_err(|error| error.to_string())?;
        }
    } else {
        let Some(angle) = scrub::degrees(value) else {
            return Err(Message::FieldWithError.with(lang, [axis.label(), Message::DegreesErrorOutOfRange.text(lang)]));
        };
        let mut rotation = current.rotation_euler();
        match axis {
            Axis::Rx => rotation.x = angle,
            Axis::Ry => rotation.y = angle,
            _ => rotation.z = angle,
        }
        if rotation.wrapped() != current.rotation_euler() {
            placement = placement.with_rotation_euler(rotation).map_err(|error| error.to_string())?;
        }
    }
    if placement.same_transform(current) {
        return Ok(());
    }
    let params = json(&NodePlacementSet { node, placement, unmeasured: false })?;
    session.dispatch_in(scope, NODE_PLACEMENT_SET_ID, &params).map(|_| ()).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use testkit::{sample_catalog, sample_project};
    use units::{Degrees, Length};

    use crate::command::dispatch;

    use super::*;

    fn set_placement(session: &mut Session, node: Id, placement: Placement) {
        let params = json(&NodePlacementSet { node, placement, unmeasured: false }).expect("command parameters");
        dispatch(session, NODE_PLACEMENT_SET_ID, &params).expect("set placement");
    }

    /// Every text and every painted box one draw writes, in draw order.
    fn drawn(context: &egui::Context, mut draw: impl FnMut(&mut Ui)) -> (Vec<(String, egui::Rect)>, Vec<egui::Rect>) {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 800.0))),
                ..Default::default()
            },
            |ui| {
                ui.set_max_width(300.0);
                draw(ui);
            },
        );
        output.textures_delta.clear();
        use egui::epaint::Shape;
        fn walk(shape: &Shape, texts: &mut Vec<(String, egui::Rect)>, boxes: &mut Vec<egui::Rect>) {
            match shape {
                Shape::Text(text) => {
                    texts
                        .push((text.galley.text().to_owned(), egui::Rect::from_min_size(text.pos, text.galley.size())));
                }
                Shape::Rect(rect) => boxes.push(rect.rect),
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, texts, boxes);
                    }
                }
                _ => {}
            }
        }
        let (mut texts, mut boxes) = (Vec::new(), Vec::new());
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut texts, &mut boxes);
        }
        (texts, boxes)
    }

    #[test]
    fn every_axis_letter_stands_against_its_box_and_the_boxes_share_one_width() {
        // U149, the owner's report: X, Y and Z stood at the far side of the label column, and the
        // transform's boxes were wider than the panel size fields'.
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut spacing = 0.0;
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("panel id");
        let (texts, boxes) = drawn(&context, |ui| {
            spacing = ui.spacing().item_spacing.x;
            let _ = PlacementCard::default().show(ui, &mut session, panel, None, None);
        });
        // A field paints its fill and its outline, so the same box arrives twice; one box is one row.
        let mut fields: Vec<egui::Rect> = Vec::new();
        for rect in boxes.into_iter().filter(|rect| {
            (rect.height() - crate::scrub::FIELD_HEIGHT).abs() < 0.5
                && (rect.width() - crate::scrub::FIELD_WIDTH).abs() < 0.5
        }) {
            let seen =
                fields.iter().any(|kept| (kept.min - rect.min).length() < 0.5 && (kept.max - rect.max).length() < 0.5);
            if !seen {
                fields.push(rect);
            }
        }
        assert_eq!(fields.len(), 6, "one box per axis, translation and rotation: {fields:?}");
        for field in &fields {
            assert!((field.width() - crate::scrub::FIELD_WIDTH).abs() < 0.5, "the box is the shared width: {field:?}");
        }
        let letters: Vec<&(String, egui::Rect)> =
            texts.iter().filter(|(text, _)| matches!(text.as_str(), "X" | "Y" | "Z")).collect();
        assert_eq!(letters.len(), 6, "three letters, drawn twice: {texts:?}");
        for (letter, field) in letters.iter().zip(fields.iter()) {
            let gap = field.left() - letter.1.right();
            assert!(
                (gap - spacing).abs() < 0.5,
                "{} ends one row's spacing before its box: {gap} against {spacing}",
                letter.0
            );
        }
    }

    /// Places `node` one axis at a time inside one edit, as a drag does.
    fn drag(session: &mut Session, node: Id, axis: Axis, values: &[f64]) {
        let scope = session.edit_scope();
        for value in values {
            let current = session.project().node(node).map(|node| node.placement()).expect("the node");
            apply_axis(session, node, current, axis, *value, scope, Lang::En).expect("axis edit");
        }
        session.end_edit();
    }

    #[test]
    fn an_axis_edit_moves_the_node_as_one_undo_step() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("panel id");

        drag(&mut session, panel, Axis::X, &[10.0]);
        let placement = session.project().panel(panel).expect("panel").placement();
        assert_eq!(
            placement.translation_lengths(),
            Some([Length::from_micrometres(10_000), Length::ZERO, Length::ZERO])
        );
        assert_eq!(placement.rotation(), Placement::IDENTITY.rotation());

        session.undo().expect("undo the move");
        assert_eq!(session.project().panel(panel).expect("panel").placement(), Placement::IDENTITY);
        assert!(!session.can_undo(), "a move must be exactly one undo entry");
    }

    #[test]
    fn a_drag_that_writes_every_frame_is_one_undo_step() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("panel id");

        drag(&mut session, panel, Axis::Y, &[1.0, 2.0, 3.0, 4.0]);
        assert_eq!(
            session.project().panel(panel).expect("panel").placement().translation_lengths(),
            Some([Length::ZERO, Length::from_micrometres(4_000), Length::ZERO])
        );
        session.undo().expect("undo the whole drag");
        assert_eq!(session.project().panel(panel).expect("panel").placement(), Placement::IDENTITY);
        assert!(!session.can_undo(), "a drag is one undo entry, whatever number of frames it took");
    }

    #[test]
    fn a_rotation_edit_is_one_undo_step_and_keeps_the_translation() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("panel id");

        drag(&mut session, panel, Axis::Rx, &[90.0]);
        drag(&mut session, panel, Axis::Rz, &[45.0]);
        let placement = session.project().panel(panel).expect("panel").placement();
        assert_eq!(placement.translation(), Placement::IDENTITY.translation());
        let angles = placement.rotation_euler();
        assert_eq!(angles.x, Degrees::from_millidegrees(90_000));
        assert_eq!(angles.y, Degrees::ZERO);
        assert_eq!(angles.z, Degrees::from_millidegrees(45_000));

        session.undo().expect("undo the second turn");
        session.undo().expect("undo the first turn");
        assert_eq!(session.project().panel(panel).expect("panel").placement(), Placement::IDENTITY);
        assert!(!session.can_undo());
    }

    #[test]
    fn a_post_reads_zero_and_typing_ninety_in_y_writes_the_placement_directly() {
        // U139: a post is born with an identity placement and its type stands its stance, so the
        // card reads 0/0/0; typing 90 in Y writes the stored quaternion itself, and undo restores it.
        let mut project = model::Project::new(model::Container::new(
            Id::new(1).expect("a root id"),
            "Root",
            Placement::IDENTITY,
            Vec::new(),
        ))
        .expect("an empty project");
        let root = project.root().id();
        let size = model::PanelNominalSize::new(
            Length::from_millimetres(600).expect("a length"),
            Length::from_millimetres(400).expect("a width"),
        )
        .expect("a size");
        let post = project
            .add_panel_of_kind(
                root,
                "Post",
                size,
                None,
                Length::from_millimetres(18).expect("a thickness"),
                Placement::IDENTITY,
                model::PanelType::Post,
            )
            .expect("a post");
        let mut session = Session::with_directory(project, sample_catalog());
        let stored = session.project().panel(post).expect("the post").placement();
        let draft = Draft::new(post, stored).expect("representable translation");
        assert_eq!((draft.rx, draft.ry, draft.rz), (0.0, 0.0, 0.0), "a fresh post reads 0/0/0");
        assert_eq!(stored.rotation(), Placement::IDENTITY.rotation(), "and stores no turn");

        let scope = session.edit_scope();
        apply_axis(&mut session, post, stored, Axis::Ry, 90.0, scope, Lang::En).expect("turn the post");
        session.end_edit();
        let after = session.project().panel(post).expect("the post").placement();
        assert_eq!(after.translation(), stored.translation(), "the turn keeps the translation");
        assert_eq!(after.rotation_euler().y, Degrees::from_millidegrees(90_000), "the stored placement reads 90 in Y");
        let expected = geom::DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2);
        assert!(
            after.rotation().dot(expected).abs() > 1.0 - 1.0e-9,
            "the field writes the stored quaternion directly: {:?}",
            after.rotation()
        );

        session.undo().expect("one undo restores it");
        assert_eq!(session.project().panel(post).expect("the post").placement(), stored);
    }

    #[test]
    fn an_unchanged_value_does_not_touch_history() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("panel id");
        drag(&mut session, panel, Axis::X, &[0.0]);
        drag(&mut session, panel, Axis::Rx, &[0.0]);
        assert!(!session.can_undo());
    }

    #[test]
    fn a_full_turn_or_a_wrapped_angle_does_not_touch_history() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("panel id");

        drag(&mut session, panel, Axis::Rx, &[360.0]);
        drag(&mut session, panel, Axis::Ry, &[-720.0]);
        assert!(!session.can_undo(), "a full turn is not a change");
    }

    #[test]
    fn a_hostile_value_is_refused_without_touching_the_document() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("panel id");
        let scope = session.edit_scope();

        let at = Placement::IDENTITY;
        let error = apply_axis(&mut session, panel, at, Axis::X, f64::INFINITY, scope, Lang::En)
            .expect_err("an infinite length");
        assert!(error.starts_with("X: "), "error was {error}");
        let error = apply_axis(&mut session, panel, at, Axis::Rx, f64::NAN, scope, Lang::En).expect_err("a NaN angle");
        assert!(error.starts_with("X: "), "error was {error}");
        assert!(!session.can_undo());

        // A node that left the tree between the card's read and its write is refused by the
        // command's own gate, and the field's text is that sentence (U137).
        let missing = Id::new(999).expect("id");
        let error = apply_axis(&mut session, missing, at, Axis::X, 10.0, scope, Lang::En).expect_err("missing node");
        assert!(error.contains("not found"), "error was {error}");
    }

    #[test]
    fn a_rotation_edit_keeps_the_exact_translation() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("panel id");
        let placement: Placement = serde_json::from_value(serde_json::json!({
            "translation": [1.234567, -0.0004, 5.5],
            "rotation": [0.0, 0.0, 0.0, 1.0]
        }))
        .expect("placement");
        set_placement(&mut session, panel, placement);

        drag(&mut session, panel, Axis::Rx, &[45.0]);

        let after = session.project().panel(panel).expect("panel").placement();
        assert_eq!(after.translation(), placement.translation());
        assert_eq!(after.rotation_euler().x, Degrees::from_millidegrees(45_000));
    }

    #[test]
    fn a_translation_edit_keeps_the_exact_quaternion() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("panel id");
        let angle: f64 = 0.123_456;
        let placement: Placement = serde_json::from_value(serde_json::json!({
            "translation": [0.0, 0.0, 0.0],
            "rotation": [0.0, 0.0, (angle / 2.0).sin(), (angle / 2.0).cos()]
        }))
        .expect("placement");
        set_placement(&mut session, panel, placement);

        drag(&mut session, panel, Axis::X, &[10.0]);

        let after = session.project().panel(panel).expect("panel").placement();
        assert_eq!(after.rotation(), placement.rotation());
        assert_eq!(after.translation_lengths(), Some([Length::from_micrometres(10_000), Length::ZERO, Length::ZERO]));
    }

    #[test]
    fn the_draft_prefills_from_the_document_without_units() {
        let mut project = sample_project();
        let panel = Id::new(2).expect("panel id");
        let placement: Placement = serde_json::from_value(serde_json::json!({
            "translation": [12.5, -7.0, 0.125],
            "rotation": [0.0, 0.0, 0.0, 1.0]
        }))
        .expect("placement");
        project.set_node_placement(panel, placement).expect("place the panel");

        let draft = Draft::new(panel, placement).expect("representable translation");
        assert_eq!((draft.x, draft.y, draft.z), (12.5, -7.0, 0.125));
        assert_eq!((draft.rx, draft.ry, draft.rz), (0.0, 0.0, 0.0));
        assert_eq!(draft.base, placement);
    }

    #[test]
    fn a_hostile_translation_is_refused_before_a_draft() {
        // U193: the placement itself refuses a translation past the 1 km scene bound, naming both
        // millimetres and micrometres, so no card can prefill a hostile number.
        let refused: Result<Placement, _> = serde_json::from_value(serde_json::json!({
            "translation": [1e300, 0.0, 0.0],
            "rotation": [0.0, 0.0, 0.0, 1.0]
        }));
        let error = refused.expect_err("a 1e300 mm translation is past the physical bound");
        let text = error.to_string();
        assert!(text.contains("millimetres") && text.contains("micrometres"), "{text}");
        let node = Id::new(2).expect("id");
        assert!(Draft::new(node, Placement::IDENTITY).is_some(), "a valid placement still makes a draft");
    }
    #[test]
    fn a_bound_node_names_its_host_and_detaches_in_one_command() {
        let mut project = sample_project();
        let item = Id::new(2).expect("shelf");
        let host = Id::new(4).expect("front");
        let plane = model::ContactPlane::new([Length::ZERO; 3], geom::DVec3::Z).expect("a contact plane");
        project.set_contact_plane(item, Some(plane)).expect("set the plane");
        project
            .attach_contact(item, host, geom::DVec3::new(0.0, 0.0, 50.0), -geom::DVec3::Z)
            .expect("attach the shelf");
        let mut session = Session::with_directory(project, sample_catalog());
        assert!(session.project().contact_host(item).is_some());

        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let (texts, _) = drawn(&context, |ui| {
            let _ = PlacementCard::default().show(ui, &mut session, item, None, None);
        });
        assert!(texts.iter().any(|(text, _)| text.contains("Attached to Front")), "the card names the host: {texts:?}");
        assert!(
            texts.iter().any(|(text, _)| text == "Detach from host"),
            "the card offers the one detach action: {texts:?}"
        );

        let params = json(&NodeContactDetach { node: item }).expect("params");
        dispatch(&mut session, NODE_CONTACT_DETACH_ID, &params).expect("detach");
        assert!(session.project().contact_host(item).is_none(), "the binding is gone");
        session.undo().expect("one undo brings the binding back");
        assert!(session.project().contact_host(item).is_some());
    }
}
