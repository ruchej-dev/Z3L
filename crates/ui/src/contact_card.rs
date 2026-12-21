//! The shared contact-planes panel every body and plain container card draws.
//!
//! A body's contact planes are one fact of the node, not of the kind card that happens to be open:
//! the panel lists the set, selects one plane for the row actions, offers the face pick that adds a
//! plane, the target pick that mates it, and the switch that decides whether the selected body's
//! planes are drawn in the viewport. A product frame is a reserved envelope, not a body, and is not
//! eligible (U221). The highlight switch is view state and never writes a revision or an undo entry;
//! every edit dispatches the engine command the ribbon drives too (U216, ADR 0384).
//!
//! Changes when: the contact-plane set gains a field a person edits, or the shared panel moves.

use egui::{RichText, Ui};
use engine::node_cmds::{NODE_CONTACT_DETACH_ID, NODE_CONTACT_PLANE_PRIMARY_ID, NODE_CONTACT_PLANE_REMOVE_ID};
use engine::{NodeContactDetach, NodeContactPlanePrimary, NodeContactPlaneRemove, Session};
use model::{ContactPlaneId, Id, MAX_CONTACT_PLANES, Project};
use text::{Lang, Message};

use crate::command::{dispatch, json};
use crate::section::section;
use crate::theme;

/// What the contact panel asks the editor to arm beyond the edits it dispatches itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ContactAction {
    /// Nothing was pressed.
    #[default]
    None,
    /// Arm the face pick that adds a contact plane to this node.
    ArmPlane(Id),
    /// Arm the target pick that mates this node's selected plane to a target face.
    ArmTarget(Id),
}

/// Persistent view state of the shared contact panel.
#[derive(Debug)]
pub(crate) struct ContactCard {
    /// Whether the selected body's contact planes are drawn in the viewport (view state).
    highlight: bool,
    /// The plane row the person selected on a body, for remove, primary and mate.
    selected: Option<(Id, ContactPlaneId)>,
    /// The plane row under the pointer this frame, so the overlay can accent it.
    hovered: Option<(Id, ContactPlaneId)>,
    /// The sentence of the last refused edit.
    error: Option<String>,
}

impl Default for ContactCard {
    fn default() -> Self {
        Self { highlight: true, selected: None, hovered: None, error: None }
    }
}

impl ContactCard {
    /// Whether the viewport draws the selected body's contact planes.
    pub(crate) const fn highlight(&self) -> bool {
        self.highlight
    }

    /// Switches the selected body's plane highlight; view state only.
    pub(crate) fn set_highlight(&mut self, highlight: bool) {
        self.highlight = highlight;
    }

    /// Whether `node` is a body or plain container that carries the shared contact panel.
    ///
    /// The root frame defines the world and carries no contact surface; a product frame is an
    /// authored reserved envelope rather than a body, so it carries no contact planes either (U221);
    /// cameras, lights and drilling segments are not bodies, so they keep their own cards without
    /// this section.
    pub(crate) fn eligible(project: &Project, node: Id) -> bool {
        node != project.root().id()
            && project.parent_of(node).is_some()
            && !project.container(node).is_some_and(model::Container::is_product)
            && (project.panel(node).is_some()
                || project.object(node).is_some()
                || project.instance(node).is_some()
                || project.container(node).is_some())
    }

    /// The plane the row actions act on: the selected one while it still exists, else the body's
    /// primary or first plane.
    pub(crate) fn selected_plane(&self, project: &Project, node: Id) -> Option<ContactPlaneId> {
        if let Some((owner, plane)) = self.selected
            && owner == node
            && project.contact_plane(node, plane).is_some()
        {
            return Some(plane);
        }
        project.primary_contact_plane(node).map(|plane| plane.id())
    }

    /// The plane row the pointer hovered this frame, if it belongs to `node`.
    pub(crate) fn hovered_plane(&self, node: Id) -> Option<ContactPlaneId> {
        self.hovered.filter(|(owner, _)| *owner == node).map(|(_, plane)| plane)
    }

    /// Draws the shared `Contact planes` section for `node` and dispatches its edits.
    pub(crate) fn show(&mut self, ui: &mut Ui, session: &mut Session, node: Id) -> ContactAction {
        if !Self::eligible(session.project(), node) {
            return ContactAction::None;
        }
        let lang = crate::language(ui.ctx());
        ui.separator();
        let mut action = ContactAction::None;
        let returned = section(ui, "contact.planes", Message::ContactPlanesTitle.text(lang), false, |ui| {
            action = self.body(ui, session, node, lang);
        });
        if returned.is_none() {
            self.hovered = None;
        }
        action
    }

    fn body(&mut self, ui: &mut Ui, session: &mut Session, node: Id, lang: Lang) -> ContactAction {
        let mut action = ContactAction::None;
        let planes = session.project().contact_planes(node);
        let binding = session.project().contact_host(node);
        let selected = self.selected_plane(session.project(), node);
        if selected.is_some() {
            self.selected = selected.map(|plane| (node, plane));
        } else if self.selected.is_some_and(|(owner, _)| owner == node) {
            self.selected = None;
        }
        self.hovered = None;

        if let Some(error) = &self.error {
            ui.colored_label(theme::danger(ui), error);
        }

        if let Some(binding) = &binding {
            let host_name = session.project().node(binding.host()).map(|host| host.name().to_owned());
            let target_label = Message::ContactPlaneLabel.with(lang, [&binding.target_plane().get().to_string()]);
            let target = match host_name {
                Some(name) => Message::ContactTargetValue.with(lang, [name.as_str(), target_label.as_str()]),
                None => target_label,
            };
            ui.label(RichText::new(Message::ContactTargetPlane.text(lang)).strong());
            ui.label(target);
            if ui.button(Message::CmdDetachContact.text(lang)).clicked() {
                self.dispatch(session, NODE_CONTACT_DETACH_ID, &NodeContactDetach { node });
            }
        }

        let mut highlight = self.highlight;
        if ui.checkbox(&mut highlight, Message::ContactHighlight.text(lang)).changed() {
            self.highlight = highlight;
        }

        let count = planes.as_ref().map_or(0, |set| set.len());
        if let Some(set) = &planes
            && !set.is_empty()
        {
            for plane in set.planes() {
                let label = Message::ContactPlaneLabel.with(lang, [&plane.id().get().to_string()]);
                let text = if plane.primary() {
                    format!("{label} · {}", Message::ContactPlanePrimary.text(lang))
                } else {
                    label
                };
                let chosen = selected == Some(plane.id());
                let response = ui.selectable_label(chosen, text);
                if response.hovered() {
                    self.hovered = Some((node, plane.id()));
                }
                if response.clicked() {
                    self.selected = Some((node, plane.id()));
                }
            }
        } else {
            ui.label(RichText::new(Message::ContactNoPlanes.text(lang)).small().color(theme::text_dim(ui)));
        }

        let add = ui.add_enabled(count < MAX_CONTACT_PLANES, egui::Button::new(Message::ContactAddFromFace.text(lang)));
        let add = if count < MAX_CONTACT_PLANES {
            add
        } else {
            add.on_disabled_hover_text(Message::ContactPlaneFull.text(lang))
        };
        if add.clicked() {
            action = ContactAction::ArmPlane(node);
        }

        if let Some(plane_id) = selected {
            let already_primary =
                planes.as_ref().and_then(|set| set.get(plane_id)).is_some_and(|plane| plane.primary());
            let primary =
                ui.add_enabled(!already_primary, egui::Button::new(Message::CmdPrimaryContactPlane.text(lang)));
            let primary = if already_primary {
                primary.on_disabled_hover_text(Message::ContactPlaneAlreadyPrimary.text(lang))
            } else {
                primary
            };
            if primary.clicked() {
                self.dispatch(
                    session,
                    NODE_CONTACT_PLANE_PRIMARY_ID,
                    &NodeContactPlanePrimary { node, plane: plane_id },
                );
            }
            if ui.button(Message::CmdRemoveContactPlane.text(lang)).clicked() {
                self.dispatch(session, NODE_CONTACT_PLANE_REMOVE_ID, &NodeContactPlaneRemove { node, plane: plane_id });
            }
        }

        let has_plane = count > 0;
        let move_to = ui.add_enabled(has_plane, egui::Button::new(Message::CmdPlaceOnContact.text(lang)));
        let move_to = if has_plane {
            move_to
        } else {
            move_to.on_disabled_hover_text(Message::ContactAttachNeedsPlane.text(lang))
        };
        if move_to.clicked() {
            action = ContactAction::ArmTarget(node);
        }

        action
    }

    /// Runs one contact edit and keeps the card's refusal sentence when it fails.
    fn dispatch<T: serde::Serialize>(&mut self, session: &mut Session, id: &str, params: &T) {
        let result = json(params).and_then(|params| dispatch(session, id, &params));
        match result {
            Ok(_) => self.error = None,
            Err(error) => self.error = Some(error),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use egui::accesskit::Role;
    use egui::{Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};
    use model::ContactPlane;
    use testkit::{sample_catalog, sample_project};
    use units::{Degrees, Length};

    fn pid(value: u32) -> ContactPlaneId {
        ContactPlaneId::new(value).expect("plane id")
    }

    fn plane(id: u32, normal: geom::DVec3) -> ContactPlane {
        ContactPlane::new(pid(id), [Length::ZERO; 3], normal).expect("a contact plane")
    }

    /// A session with one shelf carrying two planes and bound to the front's plane.
    fn bound_session() -> (Session, Id) {
        let mut project = sample_project();
        let panel = Id::new(2).expect("shelf");
        let host = Id::new(4).expect("front");
        project.add_contact_plane(panel, plane(1, geom::DVec3::Z)).expect("first plane");
        project.add_contact_plane(panel, plane(2, -geom::DVec3::Z)).expect("second plane");
        project.add_contact_plane(host, plane(1, geom::DVec3::Z)).expect("host plane");
        project
            .attach_contact(panel, pid(1), host, pid(1), [Length::ZERO; 2], Degrees::default())
            .expect("bind the shelf to the front");
        (Session::with_directory(project, sample_catalog()), panel)
    }

    fn screen() -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(300.0, 1200.0))
    }

    fn node_center(output: &FullOutput, role: Role, label: &str) -> Option<Pos2> {
        let update = output.platform_output.accesskit_update.as_ref()?;
        update.nodes.iter().find_map(|(_, node)| {
            if node.role() != role || node.label() != Some(label) {
                return None;
            }
            let bounds = node.bounds()?;
            Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
        })
    }

    fn press(at: Pos2, pressed: bool) -> Event {
        Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
    }

    #[test]
    fn the_contact_card_serves_every_body_and_container_kind() {
        let (project, product) = testkit::sample_product_project();
        let root = project.root().id();
        let panel = project.root().children()[0].id();
        assert!(ContactCard::eligible(&project, panel), "a panel is a body");
        assert!(!ContactCard::eligible(&project, product), "a product frame is an envelope, not a body");
        assert!(!ContactCard::eligible(&project, root), "the root frame is not a body");
    }

    #[test]
    fn the_highlight_checkbox_is_view_state_with_no_revision_or_undo() {
        let (mut session, panel) = bound_session();
        let revision = session.project().revision();
        let mut card = ContactCard::default();
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        ctx.enable_accesskit();
        let screen = screen();
        let output = crate::section::opening::card(&ctx, screen, |ui| {
            card.show(ui, &mut session, panel);
        });
        let label = Message::ContactHighlight.text(crate::Lang::En);
        let at = node_center(&output, Role::CheckBox, label).expect("the contact panel draws the highlight checkbox");
        output.drop_without_applying_deltas();
        for events in [vec![Event::PointerMoved(at)], vec![press(at, true)], vec![press(at, false)], Vec::new()] {
            let output = ctx.run_ui(RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                card.show(ui, &mut session, panel);
            });
            output.drop_without_applying_deltas();
        }
        assert!(!card.highlight(), "the checkbox toggled the view-state highlight");
        assert_eq!(session.project().revision(), revision, "the switch writes no document revision");
        assert!(!session.can_undo(), "and leaves no undo entry");
    }

    #[test]
    fn the_contact_panel_fits_the_narrowest_inspector_in_both_languages() {
        for lang in [crate::Lang::En, crate::Lang::Ru] {
            let (mut session, panel) = bound_session();
            let mut card = ContactCard::default();
            let ctx = egui::Context::default();
            crate::theme::install(&ctx);
            crate::set_language(&ctx, lang);
            let mut width = 0.0;
            let output = crate::section::opening::card(&ctx, screen(), |ui| {
                ui.set_width(220.0);
                card.show(ui, &mut session, panel);
                width = ui.min_rect().width();
            });
            output.drop_without_applying_deltas();
            assert!(width <= 220.5, "the contact panel draws {width} pt wide in {lang:?}");
        }
    }

    #[test]
    fn the_highlight_switch_is_view_state() {
        let mut card = ContactCard::default();
        assert!(card.highlight(), "planes show quietly by default");
        card.set_highlight(false);
        assert!(!card.highlight());
    }
}
