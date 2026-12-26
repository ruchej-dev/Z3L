//! The panels that draw the scene tree and the inspector card of the primary selection.
//!
//! The scene tree dispatches document commands; the inspector picks the card that fits the selected
//! node and hands each card the mode it may start, so the panel, the object, the camera and the
//! light card never own an edit mode themselves. Errors are shown in the tree and cleared by the
//! next action.
//!
//! Refuses nothing directly: a refused command is shown as its sentence, and the editable modes
//! (`start_mesh_edit`, `start_contour_edit`, `arm_creation`) refuse a node that cannot take them.
//!
//! Changes when: a card joins the inspector or a tree action changes.

use egui::Ui;

use engine::node_cmds::{NODE_DELETE_ID, NODE_DUPLICATE_ID, NODE_GROUP_ID, NODE_REPARENT_ID, NODE_UNGROUP_ID};
use engine::{NodeDelete, NodeDuplicate, NodeGroup, NodeReparent, NodeUngroup, Session};
use model::{Id, Placement, Project};
use text::Message;

use super::Editor;
use super::PanelBuild;
use super::boolean::BooleanArm;
use crate::command::{dispatch, dispatch_in, json};
use crate::contact_card::ContactAction;
use crate::container_card::ContainerAction;
use crate::contour_edit::{ContourEdit, ContourTarget};
use crate::node_actions::{FillPick, NodeAction};
use crate::object_card::ObjectAction;
use crate::panel_card::{PanelAction, PanelCategory};
use crate::scene_tree;
use crate::theme;
use crate::tool_card::{ToolOutcome, ToolView};

impl Editor {
    /// Draws the parameter card an inspector button opened, over the scene.
    ///
    /// The shell calls this after the workspace, so the card floats over the scene the person is
    /// comparing the number against, and its rectangle reaches `Chrome::covers` next frame (ADR
    /// 0080, 0292).
    pub fn show_operation_card(&mut self, ctx: &egui::Context, session: &mut Session, scene: egui::Rect) {
        self.card.show_corner_card(ctx, session, scene);
    }

    /// The rectangle the operation card covered last frame, which the shell hands to `Chrome`.
    pub fn operation_card_rect(&self) -> Option<egui::Rect> {
        self.card.operation_rect()
    }

    /// Whether an operation card is up, so the window keeps Escape and Enter for it.
    pub fn operation_card_is_open(&self) -> bool {
        self.card.operation_is_open()
    }

    /// Opens the catalogue material browser for `panel`, on its current material, as its button does.
    pub fn open_material_picker(&mut self, panel: Id, material: Option<model::ItemId>) {
        self.card.open_material_picker(panel, material);
    }

    /// Draws the catalogue material browser over the scene and writes its choice (U141).
    pub fn show_material_picker(&mut self, ctx: &egui::Context, session: &mut Session, scene: egui::Rect) {
        self.card.show_material_picker(ctx, session, scene);
    }

    /// The rectangle the material picker covered last frame, which the shell hands to `Chrome`.
    pub fn material_picker_rect(&self) -> Option<egui::Rect> {
        self.card.material_picker_rect()
    }

    /// Whether the material picker is up, so the window keeps the keys for it.
    pub fn material_picker_is_open(&self) -> bool {
        self.card.material_picker_is_open()
    }

    /// Draws the banding picker over the scene and writes its choice (U258).
    pub fn show_banding_picker(&mut self, ctx: &egui::Context, session: &mut Session, scene: egui::Rect) {
        self.card.show_banding_picker(ctx, session, scene);
    }

    /// The rectangle the banding picker covered last frame, which the shell hands to `Chrome`.
    pub fn banding_picker_rect(&self) -> Option<egui::Rect> {
        self.card.banding_picker_rect()
    }

    /// Whether the banding picker is up, so the window keeps the keys for it.
    pub fn banding_picker_is_open(&self) -> bool {
        self.card.banding_picker_is_open()
    }

    /// Draws the fastener picker over the scene and puts its choice into the open card's draft (U259).
    pub fn show_fasten_picker(&mut self, ctx: &egui::Context, session: &mut Session, scene: egui::Rect) {
        self.card.show_fasten_picker(ctx, session, scene);
    }

    /// The rectangle the fastener picker covered last frame, which the shell hands to `Chrome`.
    pub fn fasten_picker_rect(&self) -> Option<egui::Rect> {
        self.card.fasten_picker_rect()
    }

    /// Whether the fastener picker is up, so the window keeps the keys for it.
    pub fn fasten_picker_is_open(&self) -> bool {
        self.card.fasten_picker_is_open()
    }

    /// Draws the cutter browser over the scene and writes its choice (U260).
    pub fn show_cutter_picker(&mut self, ctx: &egui::Context, session: &mut Session, scene: egui::Rect) {
        self.card.show_cutter_picker(ctx, session, scene);
    }

    /// The rectangle the cutter browser covered last frame, which the shell hands to `Chrome`.
    pub fn cutter_picker_rect(&self) -> Option<egui::Rect> {
        self.card.cutter_picker_rect()
    }

    /// Whether the cutter browser is up, so the window keeps the keys for it.
    pub fn cutter_picker_is_open(&self) -> bool {
        self.card.cutter_picker_is_open()
    }

    /// Draws the scene tree and dispatches the tree actions.
    pub fn show_scene_tree(
        &mut self,
        ui: &mut Ui,
        session: &mut Session,
        packages: &[String],
    ) -> Option<crate::MenuRequest> {
        self.selection.retain_existing(session.project());
        self.retain_open(session.project());
        self.retain_flags(session.project());
        self.retain_creation_parent(session.project());
        if !self.initialized {
            self.selection.select_first_panel(session.project());
            self.initialized = true;
        }
        if let Some(error) = &self.error {
            ui.colored_label(theme::danger(ui), error);
            ui.separator();
        }
        let view = scene_tree::TreeView {
            base: self.boolean.as_ref().map(BooleanArm::base),
            reveal: self.tree_reveal.take(),
            open: Some(&self.open),
        };
        let outcome = scene_tree::show(
            ui,
            session,
            &mut self.selection,
            &mut self.flags,
            &mut self.tree_filter,
            view,
            scene_tree::TreeExtras { assets: &mut self.asset_panel, packages },
        );
        self.tree_drag_hint = outcome.drag_hint;
        for action in outcome.assets {
            match action {
                scene_tree::AssetAction::Insert { item } => {
                    self.arm_insertion();
                    self.set_insert_item(item);
                }
                other => self.asset_request = Some(other),
            }
        }
        let menu = outcome.menu;
        if !outcome.actions.is_empty() {
            self.error = None;
            for action in outcome.actions {
                if let Err(error) = self.apply_node_action(session, action, crate::language(ui.ctx())) {
                    self.error = Some(error);
                    break;
                }
            }
            ui.ctx().request_repaint();
        }
        menu
    }

    /// Asks the scene tree to reveal the primary selection on its next draw (U187).
    ///
    /// Clears the search and every filter that could hide the row, then records the reveal request;
    /// a missing selection or a node no longer in the document does nothing. View state only: no
    /// revision and no undo entry.
    pub fn find_in_tree(&mut self, project: &Project) -> bool {
        let Some(node) = self.selection.primary() else { return false };
        if node == project.root().id() || !project.contains_node(node) {
            return false;
        }
        self.tree_filter = crate::scene_tree::Filter::default();
        self.tree_reveal = Some(node);
        true
    }

    /// Whether the primary selection is a straight panel whose card has the vertical category strip.
    pub fn panel_card_selected(&self, session: &Session) -> bool {
        self.selection.primary().is_some_and(|id| session.project().panel(id).is_some())
    }

    /// Draws the vertical category strip for the selected panel in the current `Ui`.
    ///
    /// The caller puts the inspector's scrolling body beside the strip, so the strip stays put
    /// while the active family's rows scroll.
    pub fn show_panel_categories(&mut self, ui: &mut Ui, session: &Session) -> bool {
        let Some(primary) = self.selection.primary() else {
            return false;
        };
        if session.project().panel(primary).is_none() {
            return false;
        }
        self.card.show_category_strip(ui, session, primary);
        true
    }

    /// Switches the panel card to one family (`PanelCategory`); the strip writes it by its buttons.
    pub fn set_panel_category(&mut self, category: crate::PanelCategory) {
        self.card.set_category(category);
    }

    /// Draws the inspector card for the primary selection, with the armed tool's parameters above it.
    ///
    /// A running tool that asks for a number draws the same rows as its card at the pointer (ADR
    /// 0119), from the draft the shell built; the outcome goes back to the shell, which takes the
    /// numbers through the tool's own path. Nothing here writes a document.
    ///
    /// `live` is the placement a drag in flight would write for its node, which the shell reads from
    /// its own gizmo: a drag previews and never writes, so without it the card would print the
    /// coordinates the piece was taken at (U137, ADR 0278).
    pub fn show_card(
        &mut self,
        ui: &mut Ui,
        session: &mut Session,
        tool: Option<&mut ToolView>,
        live: Option<(Id, Placement)>,
        panel: egui::Rect,
    ) -> ToolOutcome {
        let mut outcome = ToolOutcome::default();
        self.view_camera_request = None;
        self.focus_request = None;
        if let Some(view) = tool
            && !view.is_empty()
        {
            let edit = session.edit_scope();
            outcome = crate::tool_card::section(ui, view, None, Some(edit));
        }
        if let Some(dimension) = self.selected_dimension {
            if session.project().dimension(dimension).is_some() {
                if self.dimension_card.show(ui, session, dimension) {
                    self.selected_dimension = None;
                }
                return outcome;
            }
            self.selected_dimension = None;
        }
        self.retain_mesh_edit(session.project());
        self.retain_contour_edit(session.project());
        // The card's own row and the viewport's click name the same joint: the selection is the one
        // owner of that answer, and the card mirrors it before it draws (U159).
        self.card.named(self.selection.joint());
        let jointed = self
            .selection
            .joint()
            .and_then(|joint| session.project().connection(joint))
            .and_then(|connection| connection.hosts().next())
            .map(model::Joint::panel);
        let Some(primary) = self.selection.primary().or(jointed) else {
            ui.label(Message::SelectNodeInTree.text(crate::language(ui.ctx())));
            return outcome;
        };
        // The shared header names the kind and the readable identity above the name field (U186).
        if let Some(container) = crate::inspector_header::show(ui, session, primary) {
            self.enter_group(session, container);
        }
        // The name is the card's first row for every kind, above the transform (U144).
        self.name_field.show(ui, session, primary);
        ui.separator();
        // The cutaway toggle sits above every panel family so the category strip never hides it
        // (U211): the viewport hides this surface from its outer side while the final render keeps
        // it for its light. The object card draws the same row after its head.
        if self.selection.ids().len() == 1
            && session.project().panel(primary).is_some()
            && let Some(error) = crate::cutaway_row::row(ui, session, primary)
        {
            self.card.set_error(error);
        }
        // A product frame's envelope is the piece's primary fact, so its dimension block stands
        // above the transform rather than under the generic container card (U221).
        let product_frame = session.project().container(primary).is_some_and(model::Container::is_product);
        if product_frame {
            self.container_card.show(ui, session, primary, false);
            ui.separator();
        }
        if session.project().panel(primary).is_some() {
            // While a move or turn is in flight the card shows the coordinates the hand is
            // changing, so the live readout stays in front of the person carrying the piece.
            if live.is_some() {
                self.card.set_category(PanelCategory::Placement);
            }
            match self.card.category() {
                PanelCategory::Placement => {
                    if session.project().parent_of(primary).is_some() {
                        let carried = live.filter(|(node, _)| *node == primary).map(|(_, at)| at);
                        if let Some(created) = self.placement_card.show(ui, session, primary, carried) {
                            self.selection.replace(created);
                        }
                        self.pivot_card.show(ui, session, primary);
                    }
                }
                PanelCategory::Properties => self.properties_card.show_open(ui, session, primary),
                _ => {
                    let contour_target = self.contour_edit.as_ref().map(ContourEdit::target);
                    // A selected joint has no node ids; the host board's card still edits one record.
                    let single_selection = self.selection.ids().len() == 1 || self.selection.joint().is_some();
                    let action = self.card.show(ui, session, Some(primary), contour_target, single_selection, panel);
                    match action {
                        PanelAction::None => {}
                        PanelAction::SelectJoint(joint) => self.pick_joint(joint),
                        PanelAction::StartContour => {
                            self.start_contour_edit(session.project(), ContourTarget::Panel(primary));
                        }
                        PanelAction::StartCutoutContour { panel, machining } => {
                            self.start_contour_edit(session.project(), ContourTarget::Cutout { panel, machining });
                        }
                        PanelAction::StartCutoutDrawing { panel } => self.start_cutout_drawing(panel),
                    }
                }
            }
        } else {
            if session.project().parent_of(primary).is_some() {
                let carried = live.filter(|(node, _)| *node == primary).map(|(_, at)| at);
                if let Some(created) = self.placement_card.show(ui, session, primary, carried) {
                    self.selection.replace(created);
                }
                self.pivot_card.show(ui, session, primary);
            }
            if session.project().object(primary).is_some() {
                let single_selection = self.selection.ids().len() == 1;
                let contour_editing = self.contour_edit.as_ref().is_some_and(|edit| edit.target().id() == primary);
                let action = self.object_card.show(
                    ui,
                    session,
                    primary,
                    self.mesh_edit.as_ref(),
                    contour_editing,
                    single_selection,
                );
                match action {
                    ObjectAction::None => {}
                    ObjectAction::Toggle => {
                        if self.mesh_edit.is_some() {
                            self.end_mesh_edit();
                        } else {
                            self.start_mesh_edit(session.project());
                        }
                    }
                    ObjectAction::Element(element) => self.set_mesh_element(element),
                    ObjectAction::StartContour => {
                        let target = if session.project().object_path(primary).is_ok() {
                            ContourTarget::Path(primary)
                        } else {
                            ContourTarget::Object(primary)
                        };
                        self.start_contour_edit(session.project(), target);
                    }
                }
            } else if session.project().drilling(primary).is_some() {
                // A drilling segment is its two bores and the holes they make: the card edits the
                // numbers through one command and lists what the axis crosses (K10, ADR 0272).
                self.drilling_card.show(ui, session, primary);
            } else if session.project().instance(primary).is_some() {
                // An instance owns nothing its record owns: its card shows the model's lines and the
                // placement's own switch, and edits neither the record nor the model (O39).
                self.instance_card.show(ui, session, primary);
            } else if session.project().camera(primary).is_some() {
                let request = self.camera_card.show(ui, session, primary, self.view_camera);
                if let Some(view) = request.view {
                    self.view_camera_request = Some(view);
                }
                if let Some(focus) = request.focus {
                    self.focus_request = Some(focus);
                }
                if let Some(preview) = request.dof_preview {
                    self.dof_preview_request = Some(preview);
                }
            } else if session.project().light(primary).is_some() {
                self.light_card.show(ui, session, primary);
            } else if session.project().is_array(primary) {
                self.array_card.show(ui, session, primary);
            } else if session.project().is_container(primary) && !product_frame {
                // The arm that receives the next creation is this container's own view state, so
                // the card is where it is read and where it is cleared: no second surface names it
                // (U115).
                let armed = self.creation_parent == Some(primary);
                match self.container_card.show(ui, session, primary, armed) {
                    ContainerAction::AddChild => {
                        self.arm_creation(session.project(), primary);
                    }
                    ContainerAction::ClearChild => self.clear_creation_parent(),
                    ContainerAction::None => {}
                }
            } else if product_frame {
                // The frame card was drawn above the transform; no kind branch adds a second card.
            } else {
                ui.label(Message::SelectNodeInTree.text(crate::language(ui.ctx())));
            }
            self.properties_card.show(ui, session, primary);
        }
        // The contact planes are the body's, not a card family's (U216), and they close the card:
        // every eligible body and plain container sees the same rows last, below its own kind and
        // properties, on every class and every panel category (a product frame is an envelope, U221).
        match self.contact_card.show(ui, session, primary) {
            ContactAction::None => {}
            ContactAction::ArmPlane(node) => self.arm_contact_plane(node),
            ContactAction::ArmTarget(node) => self.arm_contact_host(node),
        }
        outcome
    }

    /// Runs one entry of the node's action list, from the tree row or the viewport popup.
    ///
    /// A locked node refuses every edit that removes or restructures it here, before the dispatch,
    /// and a document edit is one command with one undo entry while a view entry writes session
    /// state only (ADR 0065, ADR 0115).
    ///
    /// One entry of four — the transform mode — is the window's and not this tab's: it is recorded
    /// for the shell to take ([`Editor::take_mode_request`]), because the mode every tab shares
    /// cannot live in one tab's editor (U113).
    pub fn apply_node_action(
        &mut self,
        session: &mut Session,
        action: NodeAction,
        lang: crate::Lang,
    ) -> Result<(), String> {
        // One lock guard for every edit row: the same `edit_targets` list the entries use to
        // disable the row is checked here before any dispatch (ADR 0065, ADR 0415).
        for node in action.edit_targets() {
            if let Some(refusal) = self.locked_refusal(session.project(), node, lang) {
                return Err(refusal);
            }
        }
        match action {
            NodeAction::Parameters { node } => {
                self.selection.replace(node);
                self.reveal_inspector = true;
            }
            NodeAction::Rename { node } => {
                self.selection.replace(node);
                self.reveal_inspector = true;
                self.name_field.request_focus();
            }
            NodeAction::AddPanel { parent } => {
                // The open frame/group menu arms the same Panel tool the ribbon owns; the next
                // click creates the part in this container through one `panel.create` (U262).
                self.arm_panel_creation(session, parent, lang)?;
            }
            NodeAction::AddAccessory { parent } => {
                // Add accessory opens the generic insertion card (catalogue records and interior
                // assets) with this container as the destination (U262).
                self.arm_accessory_creation(session.project(), parent);
            }
            NodeAction::OpenProduct { node } => {
                self.open_product(session, node);
            }
            NodeAction::CloseProduct => self.close_product(session),
            NodeAction::CloseGroup { group } => {
                self.close_group(session.project(), group);
            }
            NodeAction::PanelBuild { panel, mode } => {
                let params = json(&engine::panel_cmds::PanelBuildSet { panel, mode })?;
                dispatch(session, engine::panel_cmds::BUILD_SET_ID, &params)?;
            }
            NodeAction::Duplicate { node } => {
                let params = json(&NodeDuplicate { node })?;
                let scope = session.edit_scope();
                let previous_selection = self.selected_nodes().to_vec();
                let outcome = dispatch_in(Some(scope), session, NODE_DUPLICATE_ID, &params)?;
                if let Some(id) = outcome.created_id() {
                    self.selection.replace(id);
                    // The copy is carried in the measured object move, not the free handle drag
                    // (X180); the shell takes the open scope and starts the carry on the next frame.
                    self.mode_request = Some(crate::transform::TransformMode::Object);
                    self.duplicate_carry = Some(super::DuplicateCarry { scope, node: id, previous_selection });
                } else {
                    session.end_edit();
                }
            }
            NodeAction::Delete { node } => {
                let parent = session.project().parent_of(node);
                let params = json(&NodeDelete { node })?;
                dispatch(session, NODE_DELETE_ID, &params)?;
                self.after_node_removed(session, parent);
            }
            NodeAction::DeleteSelection { .. } => {
                // The shell answers the same Delete gesture (ADR 0112): one confirm for a batch and
                // one `node.delete.many`, so the menu and the key cannot land two different edits.
                self.delete_selection_request = true;
            }
            NodeAction::Group { nodes } => {
                let params = json(&NodeGroup { nodes, name: Message::GeneratedGroup.text(lang).to_owned() })?;
                let outcome = dispatch(session, NODE_GROUP_ID, &params)?;
                if let Some(id) = outcome.created_id() {
                    self.selection.replace(id);
                }
            }
            NodeAction::Ungroup { node } => {
                let parent = session.project().parent_of(node);
                let params = json(&NodeUngroup { node })?;
                dispatch(session, NODE_UNGROUP_ID, &params)?;
                self.after_node_removed(session, parent);
            }
            NodeAction::Reparent { nodes, parent, index } => {
                let params = json(&NodeReparent { nodes, parent, index })?;
                dispatch(session, NODE_REPARENT_ID, &params)?;
            }
            NodeAction::SetHidden { node, hidden } => {
                self.flags.set_hidden(node, hidden);
            }
            NodeAction::SetLocked { node, locked } => {
                self.flags.set_locked(node, locked);
            }
            NodeAction::Isolate { node } => {
                self.flags.isolate(session.project(), node);
            }
            NodeAction::ShowAll => self.flags.show_all(),
            NodeAction::FindInTree => {
                let _ = self.find_in_tree(session.project());
            }
            // A fill's choice is the operation's, so it writes no document either: the build lives
            // in the editor, and the class or the build re-arms the tool so the ghost, the pair the
            // class fills and the part the click makes all follow one value (U123, U128).
            NodeAction::Fill(pick) => self.apply_fill_pick(session, pick, lang)?,
            // The menu's way out of the armed fill is the key's own: the arm and the ghost it drew
            // are view state, so leaving writes no field, no revision and no undo entry (X143).
            NodeAction::FinishFill => self.cancel_fill(),
        }
        Ok(())
    }

    /// Takes one choice of the fill's menu into the build and re-arms the tool when it moved.
    ///
    /// The build is the editor's, so the choice survives the gesture; the class and the mode are
    /// what the arm was made of, so either of them re-arms, and a mounting or a spread is only a new
    /// value for the next click (U123, U125, ADR 0240).
    pub(super) fn apply_fill_pick(
        &mut self,
        session: &Session,
        pick: FillPick,
        lang: crate::Lang,
    ) -> Result<(), String> {
        let build = self.panel_build();
        let chosen = match pick {
            FillPick::Class(class) => PanelBuild { class, ..build },
            FillPick::Mode(mode) => PanelBuild { mode, ..build },
            FillPick::Mount(overlay) => PanelBuild { overlay, ..build },
            FillPick::Spread(spread) => PanelBuild { spread, ..build },
        };
        if chosen == build {
            return Ok(());
        }
        self.set_panel_build(chosen);
        if chosen.class != build.class || chosen.mode != build.mode {
            self.arm_fill(session, chosen.class, chosen.mode, lang)?;
        }
        Ok(())
    }

    fn after_node_removed(&mut self, session: &Session, parent: Option<Id>) {
        self.selection.retain_existing(session.project());
        self.retain_open(session.project());
        self.retain_flags(session.project());
        self.retain_creation_parent(session.project());
        if self.selection.primary().is_none()
            && let Some(parent) = parent
            && session.project().contains_node(parent)
        {
            self.selection.replace(parent);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use engine::Session;
    use model::{ContactPlane, ContactPlaneId, Geometry, ItemId, Placement, Primitive};
    use testkit::{cube_mesh, millimetres, sample_catalog, sample_product_project};
    use units::Length;

    /// A session with one of each kind the inspector picks a card for, and their ids.
    ///
    /// The sample project already holds a panel and a component; the cube and the frame are added
    /// beside them, so the three cards are drawn from one document.
    fn three_kinds() -> (Session, Id, Id, Id) {
        let (mut project, product) = sample_product_project();
        let root = project.root().id();
        let cube = project
            .add_object(root, "Cube", Placement::IDENTITY, Geometry::mesh(cube_mesh(millimetres(100))))
            .expect("the sample project takes a mesh object");
        let panel = project.root().children()[0].id();
        (Session::with_directory(project, sample_catalog()), panel, cube, product)
    }

    /// The screen a card is drawn on in these tests: one column, tall enough for every open body.
    fn card_screen() -> egui::Rect {
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 4000.0))
    }

    /// Draws the inspector for one selection with every section open and answers the texts it
    /// painted.
    ///
    /// A section starts folded (U143), so reading an inner row means pressing its disclosure header
    /// first; the helper does that for the whole card.
    fn inspector_texts(editor: &mut Editor, session: &mut Session, id: Id) -> Vec<String> {
        editor.selection.replace(id);
        let ctx = egui::Context::default();
        theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        if session.project().panel(id).is_none() {
            let output = crate::section::opening::card(&ctx, card_screen(), |ui| {
                let _ = editor.show_card(ui, session, None, None, card_screen());
            });
            let texts = drawn_text(&output.shapes);
            output.drop_without_applying_deltas();
            return texts;
        }
        let mut texts = Vec::new();
        for category in crate::panel_card::PanelCategory::ALL {
            editor.set_panel_category(category);
            let output = crate::section::opening::card(&ctx, card_screen(), |ui| {
                let _ = editor.show_card(ui, session, None, None, card_screen());
            });
            texts.extend(drawn_text(&output.shapes));
            output.drop_without_applying_deltas();
        }
        texts
    }

    fn drew(texts: &[String], needle: &str) -> bool {
        texts.iter().any(|text| text.contains(needle))
    }

    fn drawn_text(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        use egui::epaint::Shape;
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

    #[test]
    fn the_cutaway_toggle_is_on_the_panel_and_object_cards_above_every_panel_tab() {
        // U211: the toggle is drawn above the panel's category bodies, so the strip never hides it,
        // and the object card draws the same row after its head.
        let (mut session, panel, cube, _) = three_kinds();
        let mut editor = Editor::new();
        let ctx = egui::Context::default();
        theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        editor.selection.replace(panel);
        for category in crate::PanelCategory::ALL {
            editor.set_panel_category(category);
            let output = crate::section::opening::card(&ctx, card_screen(), |ui| {
                let _ = editor.show_card(ui, &mut session, None, None, card_screen());
            });
            let texts = drawn_text(&output.shapes);
            output.drop_without_applying_deltas();
            assert!(
                drew(&texts, "Cut away from the camera"),
                "the panel card shows the toggle in {category:?}: {texts:?}"
            );
        }
        let texts = inspector_texts(&mut editor, &mut session, cube);
        assert!(drew(&texts, "Cut away from the camera"), "the object card shows the toggle: {texts:?}");
    }

    #[test]
    fn every_number_in_the_panel_card_starts_on_one_x() {
        // U136: the owner reported the fields standing like a ladder. Every 76 pt scrub field of the
        // panel card — the transform's six, the size's two, the four trims, the bows and the bevels —
        // is drawn at one left edge, so a column of numbers reads down one line.
        let (mut session, panel, _, _) = three_kinds();
        let mut editor = Editor::new();
        editor.selection.replace(panel);
        let ctx = egui::Context::default();
        theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        let mut edges = std::collections::BTreeSet::new();
        // Every family is measured with its bodies opened, so the transform, size, trims, bows and
        // bevels all answer the one field column.
        use egui::epaint::Shape;
        fn walk(shape: &Shape, out: &mut Vec<(f32, f32, f32)>) {
            match shape {
                Shape::Rect(rect) => out.push((rect.rect.left(), rect.rect.width(), rect.rect.height())),
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, out);
                    }
                }
                _ => {}
            }
        }
        for category in crate::PanelCategory::ALL
            .into_iter()
            .filter(|category| !matches!(category, crate::PanelCategory::Placement | crate::PanelCategory::Properties))
        {
            editor.set_panel_category(category);
            let output = crate::section::opening::card(&ctx, card_screen(), |ui| {
                ui.set_width(300.0);
                let _ = editor.show_card(ui, &mut session, None, None, card_screen());
            });
            let mut rects = Vec::new();
            for clipped in &output.shapes {
                walk(&clipped.shape, &mut rects);
            }
            for (left, width, height) in rects {
                if (width - crate::scrub::FIELD_WIDTH).abs() < 0.6 && (height - crate::scrub::FIELD_HEIGHT).abs() < 0.6
                {
                    edges.insert((left * 10.0) as i64);
                }
            }
            output.drop_without_applying_deltas();
        }
        assert_eq!(edges.len(), 1, "the number fields draw on one column, not a ladder: {edges:?}");
    }

    #[test]
    fn the_inspector_card_fits_the_widened_panel() {
        // U136: the owner reported that the card did not fit the 226 pt panel and scrolled sideways.
        // The panel is 300 pt; a card that draws wider still is the defect this test names.
        let (mut session, panel, cube, product) = three_kinds();
        let mut editor = Editor::new();
        let ctx = egui::Context::default();
        theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        for id in [panel, cube, product] {
            editor.selection.replace(id);
            for category in crate::PanelCategory::ALL {
                editor.set_panel_category(category);
                let mut width = 0.0;
                let output = crate::section::opening::card(&ctx, card_screen(), |ui| {
                    ui.set_width(300.0);
                    let _ = editor.show_card(ui, &mut session, None, None, card_screen());
                    width = ui.min_rect().width();
                });
                output.drop_without_applying_deltas();
                assert!(width <= 300.5, "the card of {id:?} in {category:?} draws {width} pt wide");
            }
        }
    }

    #[test]
    fn the_name_is_the_first_row_above_location_on_every_card() {
        // U144, after Blender's object tab: the name field is the first row of the card for every
        // kind, the coordinates follow under Location and Rotation, and the frame sentence and the
        // world-zero button are gone.
        use engine::scene_cmds::{CAMERA_CREATE_ID, LIGHT_CREATE_ID};
        use engine::{CameraCreate, LightCreate};
        use model::{AreaShape, CameraProjection, LightKind, LightNode, LightSize};

        let (mut session, panel, cube, product) = three_kinds();
        let root = session.project().root().id();
        let camera = session
            .dispatch(
                CAMERA_CREATE_ID,
                &json(&CameraCreate {
                    parent: root,
                    name: "Lens".to_owned(),
                    placement: Placement::IDENTITY,
                    projection: CameraProjection::DEFAULT,
                    look_at: None,
                })
                .expect("camera parameters"),
            )
            .expect("a camera")
            .created_id()
            .expect("the camera's id");
        let light = session
            .dispatch(
                LIGHT_CREATE_ID,
                &json(&LightCreate {
                    parent: root,
                    name: "Key".to_owned(),
                    placement: Placement::IDENTITY,
                    kind: LightKind::Sun,
                    color: [1.0, 1.0, 1.0],
                    intensity: 1.0,
                    size: LightSize::DEFAULT,
                    look_at: None,
                    temperature: LightNode::DEFAULT_TEMPERATURE,
                    use_temperature: false,
                    exposure: 0.0,
                    cast_shadow: true,
                    diffuse_factor: 1.0,
                    specular_factor: 1.0,
                    volume_factor: 1.0,
                    volume_scatter: true,
                    angle: LightNode::CREATION_ANGLE,
                    radius: LightNode::CREATION_RADIUS,
                    spot_size: LightNode::DEFAULT_SPOT_SIZE,
                    spot_blend: LightNode::DEFAULT_SPOT_BLEND,
                    area_shape: AreaShape::Rectangle,
                    spread: LightNode::DEFAULT_SPREAD,
                    normalize: false,
                    portal: false,
                })
                .expect("light parameters"),
            )
            .expect("a light")
            .created_id()
            .expect("the light's id");

        let mut editor = Editor::new();
        for id in [panel, cube, product, camera, light] {
            let name = session.project().node(id).expect("node").name().to_owned();
            let texts = inspector_texts(&mut editor, &mut session, id);
            let name_at =
                texts.iter().position(|text| *text == name).unwrap_or_else(|| panic!("{id:?}: no name row: {texts:?}"));
            let location_at = texts
                .iter()
                .position(|text| text == "Location")
                .unwrap_or_else(|| panic!("{id:?}: no Location row: {texts:?}"));
            assert!(name_at < location_at, "{id:?}: the name comes before Location: {texts:?}");
            assert!(drew(&texts, "Rotation"), "{id:?}: and before Rotation: {texts:?}");
            assert!(!drew(&texts, "Place at world zero"), "{id:?}: the button is gone: {texts:?}");
            assert!(!drew(&texts, "Origin (local"), "{id:?}: no frame sentence: {texts:?}");
        }
    }

    #[test]
    fn a_panel_card_keeps_no_read_only_world_row_and_no_pivot_card() {
        // U136: the world-origin row, the pivot caption and the pivot's world row are filler the
        // owner removed, and a panel's derived pivot draws nothing at all.
        let (mut session, panel, _, _) = three_kinds();
        let mut editor = Editor::new();
        let texts = inspector_texts(&mut editor, &mut session, panel);
        for gone in ["World origin", "Pivot follows origin", "Pivot (world)", "Offset from the node"] {
            assert!(!drew(&texts, gone), "the panel card still says {gone:?}: {texts:?}");
        }
    }

    #[test]
    fn the_inspector_gives_a_panel_and_an_object_the_same_render_material_row() {
        use std::sync::Arc;

        use engine::{NodeMaterialSet, node_cmds::NODE_MATERIAL_SET_ID};
        use materials::{Base, Catalog, Library, Material, MaterialId};
        use model::MaterialRef;

        let (mut session, panel, cube, _) = three_kinds();
        let mut editor = Editor::new();
        // No library: both cards draw the row, the empty face and the sentence that says why the
        // picker offers nothing (U129).
        let bare = inspector_texts(&mut editor, &mut session, panel);
        assert!(drew(&bare, "Surface"), "the panel wears a surface: {bare:?}");
        assert!(drew(&bare, "No material"), "an empty slot says so: {bare:?}");
        assert!(drew(&bare, "The library holds no material yet."), "the empty library is named: {bare:?}");
        let object = inspector_texts(&mut editor, &mut session, cube);
        assert!(drew(&object, "Surface"), "an object card draws the same row: {object:?}");

        // One record, assigned by the command the row dispatches: the face names it.
        let id = MaterialId::new(1).expect("a non-zero id");
        let board =
            Material::of_base(id, "Oak natural", Base::matte([0.48, 0.36, 0.24]).expect("a base")).expect("a record");
        session.set_materials(Arc::new(Catalog::from(Library::new([board]).expect("a library"))));
        let oak = MaterialRef::new(1).expect("a material");
        let params =
            json(&NodeMaterialSet { node: panel, material: Some(oak), finish: None }).expect("slot parameters");
        session.dispatch(NODE_MATERIAL_SET_ID, &params).expect("the panel wears the record");
        let filled = inspector_texts(&mut editor, &mut session, panel);
        assert!(drew(&filled, "Oak natural"), "the picker prints the record's name: {filled:?}");
        assert!(!drew(&filled, "The library holds no material yet."), "a filled library says nothing: {filled:?}");

        // A library that lost the record keeps the number and prints a sentence a person can act on:
        // another record is there, so the row blames the missing one instead of an empty library.
        let beech = MaterialId::new(2).expect("a non-zero id");
        let other =
            Material::of_base(beech, "Beech", Base::matte([0.70, 0.55, 0.35]).expect("a base")).expect("a record");
        session.set_materials(Arc::new(Catalog::from(Library::new([other]).expect("a library"))));
        let gone = inspector_texts(&mut editor, &mut session, panel);
        assert!(drew(&gone, "Missing material 1"), "the lost number is named: {gone:?}");
        assert!(
            drew(&gone, "The library has no material 1; choose another one."),
            "and the row says what to do about it: {gone:?}"
        );
    }

    #[test]
    fn the_contact_planes_panel_is_one_shared_body_panel() {
        // U216/U221: every body and plain container card draws the same Contact planes section —
        // panel, mesh object, primitive, group and instance — and none of its words says host. A
        // product frame is a reserved envelope, not a body, so it does not draw the panel.
        let (mut project, product) = sample_product_project();
        let root = project.root().id();
        let panel = project.root().children()[0].id();
        let cube = project
            .add_object(root, "Cube", Placement::IDENTITY, Geometry::mesh(cube_mesh(millimetres(100))))
            .expect("a mesh object");
        let ball = project
            .add_object(
                root,
                "Ball",
                Placement::IDENTITY,
                Geometry::Primitive(Primitive::sphere(millimetres(20), 16, 8).expect("a sphere")),
            )
            .expect("a primitive object");
        let (group, _) =
            project.add_group_with_objects(root, "Group", Placement::IDENTITY, &[]).expect("an empty group");
        let instance = project
            .add_instance(root, "Hinge", ItemId::new(2, 7).expect("an item id"), Placement::IDENTITY, None)
            .expect("an instance");
        let mut session = Session::with_directory(project, sample_catalog());
        let mut editor = Editor::new();
        for id in [panel, cube, ball, group, instance] {
            let texts = inspector_texts(&mut editor, &mut session, id);
            for label in [
                Message::ContactPlanesTitle,
                Message::ContactHighlight,
                Message::ContactAddFromFace,
                Message::CmdPlaceOnContact,
            ] {
                assert!(
                    drew(&texts, label.text(crate::Lang::En)),
                    "the shared contact panel shows `{}` on {id:?}: {texts:?}",
                    label.text(crate::Lang::En)
                );
            }
            for text in &texts {
                let lower = text.to_lowercase();
                assert!(!lower.contains("host") && !lower.contains("хост"), "no host wording: {text:?}");
            }
        }
        let frame = inspector_texts(&mut editor, &mut session, product);
        assert!(
            !drew(&frame, Message::ContactPlanesTitle.text(crate::Lang::En)),
            "a product frame is an envelope and draws no contact panel: {frame:?}"
        );
    }

    #[test]
    fn the_contact_panel_lists_planes_and_names_a_bound_target_without_host_wording() {
        let mut project = testkit::sample_project();
        let panel = Id::new(2).expect("shelf");
        let host = Id::new(4).expect("front");
        let pid = |value: u32| ContactPlaneId::new(value).expect("plane id");
        let plane = |id, normal| ContactPlane::new(pid(id), [Length::ZERO; 3], normal).expect("a plane");
        project.add_contact_plane(panel, plane(1, geom::DVec3::Z)).expect("first plane");
        project.add_contact_plane(panel, plane(2, -geom::DVec3::Z)).expect("second plane");
        project.add_contact_plane(host, plane(1, geom::DVec3::Z)).expect("host plane");
        project
            .attach_contact(panel, pid(1), host, pid(1), [Length::ZERO; 2], units::Degrees::default())
            .expect("bind the shelf to the front");
        let mut session = Session::with_directory(project, sample_catalog());
        let mut editor = Editor::new();
        let texts = inspector_texts(&mut editor, &mut session, panel);
        for expected in [
            "Contact planes",
            "Highlight contact plane",
            "Target plane",
            "Front · Plane 1",
            "Detach",
            "Plane 1 · Primary",
            "Plane 2",
            "Add from face",
            "Set primary",
            "Remove plane",
            "Move to…",
        ] {
            assert!(drew(&texts, expected), "the contact panel shows `{expected}`: {texts:?}");
        }
        for text in &texts {
            let lower = text.to_lowercase();
            assert!(!lower.contains("host") && !lower.contains("хост"), "no host wording: {text:?}");
        }
    }

    #[test]
    fn the_inspector_draws_the_card_of_the_selected_kind_and_no_other() {
        let (mut session, panel, cube, product) = three_kinds();
        assert!(session.project().panel(panel).is_some(), "the fixture holds a panel");
        assert!(session.project().container(product).is_some_and(|c| c.is_product()), "and a product frame");
        let mut editor = Editor::new();

        let panel_card = inspector_texts(&mut editor, &mut session, panel);
        assert!(drew(&panel_card, "Length"), "a panel is measured by its length: {panel_card:?}");
        assert!(drew(&panel_card, "Material"), "and by its material: {panel_card:?}");
        assert!(!drew(&panel_card, "Edit mesh"), "a panel has no mesh mode: {panel_card:?}");
        assert!(!drew(&panel_card, "Collapse to mesh"), "and nothing to bake: {panel_card:?}");
        assert!(!drew(&panel_card, "Vertices"), "the object card did not draw either: {panel_card:?}");

        let object_card = inspector_texts(&mut editor, &mut session, cube);
        assert!(drew(&object_card, "Edit mesh"), "a mesh object is edited element by element: {object_card:?}");
        assert!(drew(&object_card, "Vertices"), "and its measures are drawn in the head: {object_card:?}");
        assert!(!drew(&object_card, "Dimensions"), "the object card is not the panel card: {object_card:?}");
        assert!(!drew(&object_card, "Create inside"), "nor is it the container card: {object_card:?}");

        let product_card = inspector_texts(&mut editor, &mut session, product);
        assert!(drew(&product_card, "Dimensions"), "a product frame shows its envelope: {product_card:?}");
        for side in ["Width", "Depth", "Height"] {
            assert!(drew(&product_card, side), "the frame card edits its {side}: {product_card:?}");
        }
        assert!(
            !drew(&product_card, "Create inside"),
            "a frame card no longer shows the generic container arm: {product_card:?}"
        );
        assert!(!drew(&product_card, "Container"), "nor the container summary: {product_card:?}");
        assert!(
            !drew(&product_card, Message::ToolArray.text(crate::Lang::En)),
            "and no array section: {product_card:?}"
        );
        assert!(!drew(&product_card, "Edit mesh"), "a frame is not an object: {product_card:?}");

        // One inspector is drawn per frame, so the three selections never bleed into each other.
        assert!(!drew(&object_card, "Container"), "the object card drew a container section: {object_card:?}");
        assert!(!drew(&panel_card, "Edit mesh"), "{panel_card:?}");
    }

    /// Draws the inspector for one selection once, on a context of its own, so every section is as
    /// it starts: folded (U143).
    fn folded_inspector_texts(editor: &mut Editor, session: &mut Session, id: Id) -> Vec<String> {
        editor.selection.replace(id);
        let ctx = egui::Context::default();
        theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        let output = ctx.run_ui(egui::RawInput { screen_rect: Some(card_screen()), ..Default::default() }, |ui| {
            let _ = editor.show_card(ui, session, None, None, card_screen());
        });
        let texts = drawn_text(&output.shapes);
        output.drop_without_applying_deltas();
        texts
    }

    #[test]
    fn every_inspector_section_starts_folded_except_the_transform() {
        // U143, the owner: every section of the right panel started open, so the first screen was a
        // wall of headers and text. Each card is drawn fresh here — no header has been pressed — and
        // the section titles are on screen while their bodies are not. The transform block is the
        // one exception: it is the live readout of a carried piece.
        use engine::scene_cmds::{CAMERA_CREATE_ID, LIGHT_CREATE_ID};
        use engine::{CameraCreate, DRILLING_CREATE_ID, DrillingCreate, LightCreate};
        use model::{AreaShape, Bore, CameraProjection, LightKind, LightNode, LightSize};

        let (mut session, panel, cube, product) = three_kinds();
        let root = session.project().root().id();
        let created = |session: &mut Session, id: &str, params: serde_json::Value| {
            session.dispatch(id, &params).expect("the node is created").created_id().expect("an id")
        };
        let camera = created(
            &mut session,
            CAMERA_CREATE_ID,
            json(&CameraCreate {
                parent: root,
                name: "Lens".to_owned(),
                placement: Placement::IDENTITY,
                projection: CameraProjection::DEFAULT,
                look_at: None,
            })
            .expect("camera parameters"),
        );
        let light = created(
            &mut session,
            LIGHT_CREATE_ID,
            json(&LightCreate {
                parent: root,
                name: "Key".to_owned(),
                placement: Placement::IDENTITY,
                kind: LightKind::Sun,
                color: [1.0, 1.0, 1.0],
                intensity: 1.0,
                size: LightSize::DEFAULT,
                look_at: None,
                temperature: LightNode::DEFAULT_TEMPERATURE,
                use_temperature: false,
                exposure: 0.0,
                cast_shadow: true,
                diffuse_factor: 1.0,
                specular_factor: 1.0,
                volume_factor: 1.0,
                volume_scatter: true,
                angle: LightNode::CREATION_ANGLE,
                radius: LightNode::CREATION_RADIUS,
                spot_size: LightNode::DEFAULT_SPOT_SIZE,
                spot_blend: LightNode::DEFAULT_SPOT_BLEND,
                area_shape: AreaShape::Rectangle,
                spread: LightNode::DEFAULT_SPREAD,
                normalize: false,
                portal: false,
            })
            .expect("light parameters"),
        );
        // A segment a kilometre above the boards: it crosses no panel, so its one body draws the
        // sentence about drilling nothing.
        let mm = testkit::millimetres;
        let at = Placement::IDENTITY.with_translation(mm(100), mm(100), mm(1000)).expect("a placed segment");
        let drill = created(
            &mut session,
            DRILLING_CREATE_ID,
            json(&DrillingCreate {
                parent: root,
                name: "Drill".to_owned(),
                placement: at,
                near: Some(Bore::through(mm(5)).expect("a through bore")),
                far: None,
                length: mm(30),
                drilled: true,
                measure: true,
            })
            .expect("drilling parameters"),
        );

        let mut editor = Editor::new();
        // The panel card works in families: the size family opens at once and the other families
        // keep their bodies off the screen until the strip switches to them.
        let closed = folded_inspector_texts(&mut editor, &mut session, panel);
        assert!(drew(&closed, "Length"), "the primary family opens at once: {closed:?}");
        assert!(!drew(&closed, Message::AddBanding.text(crate::Lang::En)), "a closed family draws no body: {closed:?}");
        assert!(!drew(&closed, "Outline"), "the shape family waits on the strip: {closed:?}");
        editor.set_panel_category(crate::PanelCategory::Properties);
        let props = folded_inspector_texts(&mut editor, &mut session, panel);
        assert!(
            drew(&props, Message::PropertyKindClass.text(crate::Lang::En)),
            "the Properties family opens its own body: {props:?}"
        );
        editor.set_panel_category(crate::PanelCategory::Dimensions);
        let frame = folded_inspector_texts(&mut editor, &mut session, product);
        assert!(drew(&frame, "Width"), "the frame dimensions are a primary block, visible without a press: {frame:?}");
        let cases = [
            (camera, "Projection", Message::LensFocalLength.text(crate::Lang::En)),
            (camera, "Lens", Message::LensFocus.text(crate::Lang::En)),
            (camera, "Render view", Message::RenderFromCamera.text(crate::Lang::En)),
            (light, "Light", Message::LightStrength.text(crate::Lang::En)),
            (drill, "Drills", "\u{00d8}5 mm,"),
            (cube, "Pivot", Message::Center.text(crate::Lang::En)),
        ];
        for (id, title, body) in cases {
            let closed = folded_inspector_texts(&mut editor, &mut session, id);
            assert!(drew(&closed, title), "{id:?}: the folded card still names its section: {closed:?}");
            assert!(!drew(&closed, body), "{id:?}: `{title}` starts folded, so its body is not drawn: {closed:?}");
            let opened = inspector_texts(&mut editor, &mut session, id);
            assert!(drew(&opened, body), "{id:?}: a press on the header draws the body of `{title}`: {opened:?}");
        }

        // The transform is the block that never folds: a node's coordinates are the live readout of
        // a piece in hand, so they are drawn before any header is pressed. A panel keeps it on its
        // own Placement family instead of repeating it under every other family.
        for id in [panel, cube, product, camera, light, drill] {
            if id == panel {
                editor.set_panel_category(crate::PanelCategory::Placement);
            }
            let closed = folded_inspector_texts(&mut editor, &mut session, id);
            assert!(drew(&closed, "Location"), "{id:?}: the transform starts open: {closed:?}");
            assert!(drew(&closed, "Rotation"), "{id:?}: and carries both rows: {closed:?}");
        }
    }

    /// The disclosure headers a card draws, in drawing order.
    fn disclosure_headers(
        editor: &mut Editor,
        session: &mut Session,
        id: Id,
        category: Option<crate::panel_card::PanelCategory>,
    ) -> Vec<(String, f32)> {
        editor.selection.replace(id);
        if let Some(category) = category {
            editor.set_panel_category(category);
        }
        let ctx = egui::Context::default();
        theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        let output = crate::section::opening::card(&ctx, card_screen(), |ui| {
            let _ = editor.show_card(ui, session, None, None, card_screen());
        });
        let mut headers: Vec<(String, f32)> = output
            .platform_output
            .accesskit_update
            .as_ref()
            .map(|update| {
                update
                    .nodes
                    .iter()
                    .filter_map(|(_, node)| {
                        if node.role() != egui::accesskit::Role::DisclosureTriangle {
                            return None;
                        }
                        let bounds = node.bounds()?;
                        Some((node.label().unwrap_or_default().to_owned(), bounds.y0 as f32))
                    })
                    .collect()
            })
            .unwrap_or_default();
        output.drop_without_applying_deltas();
        headers.sort_by(|a, b| a.1.total_cmp(&b.1));
        headers
    }

    #[test]
    fn contact_planes_are_the_last_section_of_every_card_and_absent_where_they_do_not_apply() {
        // U264: the shared panel closes every eligible body and container card on every panel
        // family; a product frame, camera, light and the root carry no contact plane.
        let (mut project, product) = sample_product_project();
        let root = project.root().id();
        let panel = project.root().children()[0].id();
        let cube = project
            .add_object(root, "Cube", Placement::IDENTITY, Geometry::mesh(cube_mesh(millimetres(100))))
            .expect("a mesh object");
        let (group, _) =
            project.add_group_with_objects(root, "Group", Placement::IDENTITY, &[]).expect("an empty group");
        let instance = project
            .add_instance(root, "Hinge", ItemId::new(2, 7).expect("an item id"), Placement::IDENTITY, None)
            .expect("an instance");
        let camera = project
            .add_camera(root, "Camera", Placement::IDENTITY, model::CameraProjection::DEFAULT)
            .expect("a camera");
        let light = project
            .add_light(root, "Lamp", Placement::IDENTITY, model::LightSpec::sun([1.0; 3], 1.0))
            .expect("a light");
        let mut session = Session::with_directory(project, sample_catalog());
        let mut editor = Editor::new();
        for category in crate::panel_card::PanelCategory::ALL {
            let headers = disclosure_headers(&mut editor, &mut session, panel, Some(category));
            let (last, _) = headers.last().expect("the panel card draws sections");
            assert_eq!(last, Message::ContactPlanesTitle.text(crate::Lang::En), "{category:?}: {headers:?}");
        }
        for (id, name) in [(cube, "cube"), (group, "group"), (instance, "instance")] {
            let headers = disclosure_headers(&mut editor, &mut session, id, None);
            let (last, _) = headers.last().unwrap_or_else(|| panic!("{name} draws sections"));
            assert_eq!(last, Message::ContactPlanesTitle.text(crate::Lang::En), "{name}: {headers:?}");
        }
        for (id, name) in [(product, "product"), (camera, "camera"), (light, "light")] {
            let headers = disclosure_headers(&mut editor, &mut session, id, None);
            assert!(
                headers.iter().all(|(label, _)| label != Message::ContactPlanesTitle.text(crate::Lang::En)),
                "{name} carries no contact planes: {headers:?}"
            );
        }
    }
}
