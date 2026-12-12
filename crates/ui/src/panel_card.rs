//! The selected-panel card.
//!
//! The card renders session state and turns edits into engine commands. Text fields commit on Enter,
//! on losing focus or through an explicit button; combo boxes and checkboxes dispatch immediately.

use egui::{ComboBox, RichText, TextEdit, Ui};
use engine::node_cmds::NODE_MATERIAL_SET_ID;
use engine::panel_cmds::{
    BEVEL_CLEAR_ID, BEVEL_SET_ID, BOW_CLEAR_ID, BOW_SET_ID, CORNER_BANDING_CLEAR_ID, CORNER_BANDING_SET_ID,
    CORNER_CLEAR_ID, CORNER_SET_ID, EDGE_BANDING_CLEAR_ID, EDGE_BANDING_SET_ID, MATERIAL_SET_ID, OUTLINE_CONTOUR_ID,
    RESIZE_ID, RING_BANDING_CLEAR_ID, RING_BANDING_SET_ID, THICKNESS_SET_ID, TRIM_SET_ID,
};
use engine::{
    Dimension, EditScope, NodeMaterialSet, NodeRules, PanelBevelClear, PanelBevelSet, PanelBowClear, PanelBowSet,
    PanelCornerBandingClear, PanelCornerBandingSet, PanelCornerClear, PanelCornerSet, PanelDiagnostic,
    PanelEdgeBandingClear, PanelEdgeBandingSet, PanelMaterialSet, PanelOutlineToContour, PanelResize,
    PanelRingBandingClear, PanelRingBandingSet, PanelThicknessSet, PanelTrimSet, Session,
};
use model::{
    ContourSegmentId, CornerBanding, CornerFeature, CornerFeatureKind, EdgeBanding, EdgeId, EdgeRef, Extent, Id,
    ItemId, MAX_BEVEL_ANGLE, MachiningId, MaterialRef, Operation, Panel, PanelNominalSize, RectCorner, RectEdge,
    RingBanding, SegmentSource, VertexId,
};
use serde_json::Value;
use text::Message;
use units::{Degrees, Length};

use crate::command::{dispatch as dispatch_command, json};
use crate::contour_edit::{ContourEntry, ContourTarget};
use crate::form::labeled;
use crate::machining::{Group, MachiningAction, MachiningSection, diagnostic_machining};
use crate::scrub::{self, CommitPolicy, Scrub};
use crate::section::section;
use crate::theme;

/// The largest panel size a field may name, in millimetres: the document's own ceiling.
const MAX_SIZE_MM: f64 = model::Panel::MAX_LENGTH.micrometres() as f64 / 1_000.0;

/// The largest end trim a field may name, in millimetres, either way: the model's own ceiling.
const MAX_TRIM_MM: f64 = model::MAX_TRIM.micrometres() as f64 / 1_000.0;

/// The thickness field's two ends, in millimetres: one micrometre, the document's resolution, and
/// the panel's own ceiling.
const MIN_THICKNESS_MM: f64 = 0.001;
const MAX_THICKNESS_MM: f64 = model::Panel::MAX_THICKNESS.micrometres() as f64 / 1_000.0;

/// Persistent state of the panel card.
#[derive(Debug, Default)]
pub(crate) struct PanelCard {
    draft: Option<Draft>,
    material: Option<MaterialDraft>,
    error: Option<String>,
    machining: MachiningSection,
}

/// What the card edits, kept between frames until the user commits it.
///
/// The nominal size is in millimetres because that is what a field scrubs; the document stores a
/// [`Length`], and the card converts at the command boundary.
#[derive(Clone, Debug)]
struct Draft {
    panel: Id,
    length: f64,
    width: f64,
}

impl Draft {
    fn from_panel(panel: &Panel) -> Self {
        let nominal = panel.nominal_size();
        Self { panel: panel.id(), length: nominal.length().millimetres_f64(), width: nominal.width().millimetres_f64() }
    }
}

/// Which side of the material section a panel is on.
///
/// The document does not store a mode: a panel with a catalogue material is on [`Self::Material`] and
/// a panel with none is on [`Self::Thickness`]. The card keeps the side the person flipped to until
/// a command lands, because flipping writes nothing (D8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoardMode {
    /// The thickness is the catalogue record's.
    Material,
    /// The thickness is the number the maker typed, and the record is empty.
    Thickness,
}

/// The material section's state: the side it shows, the board's name and the thickness a field
/// edits.
///
/// The three `base` values are what the card last agreed with the document about, so an undo, a
/// command from another surface or this card's own write re-reads them, while a value the person is
/// still typing is not overwritten by a frame.
#[derive(Clone, Debug, PartialEq)]
struct MaterialDraft {
    panel: Id,
    base_material: Option<ItemId>,
    base_name: String,
    base_thickness: Length,
    mode: BoardMode,
    name: String,
    thickness: f64,
}

impl MaterialDraft {
    fn read(panel: &Panel) -> Self {
        let material = panel.material();
        Self {
            panel: panel.id(),
            base_material: material,
            base_name: panel.material_name().unwrap_or_default().to_owned(),
            base_thickness: panel.last_known_thickness(),
            mode: if material.is_some() { BoardMode::Material } else { BoardMode::Thickness },
            name: panel.material_name().unwrap_or_default().to_owned(),
            thickness: panel.last_known_thickness().millimetres_f64(),
        }
    }

    /// Re-reads what the document moved under the card.
    fn sync(&mut self, panel: &Panel) {
        if panel.material() != self.base_material {
            self.base_material = panel.material();
            self.mode = if self.base_material.is_some() { BoardMode::Material } else { BoardMode::Thickness };
        }
        let name = panel.material_name().unwrap_or_default();
        if name != self.base_name {
            self.base_name = name.to_owned();
            self.name = name.to_owned();
        }
        if panel.last_known_thickness() != self.base_thickness {
            self.base_thickness = panel.last_known_thickness();
            self.thickness = self.base_thickness.millimetres_f64();
        }
    }
}

/// One command the card wants to dispatch after the immutable UI borrow ends.
#[derive(Clone, Debug)]
enum Action {
    Resize {
        panel: Id,
        nominal_size: PanelNominalSize,
        scope: EditScope,
    },
    SetMaterial {
        panel: Id,
        material: ItemId,
    },
    /// Writes a thickness the maker typed and clears the catalogue record (D8).
    ///
    /// The name and the number travel together: one command, one revision, one undo entry.
    SetThickness {
        panel: Id,
        thickness: Length,
        name: String,
        scope: Option<EditScope>,
    },
    SetSurface {
        panel: Id,
        material: Option<MaterialRef>,
    },
    SetBand {
        panel: Id,
        edge: EdgeId,
        material: ItemId,
        included_in_size: bool,
    },
    ClearBand {
        panel: Id,
        edge: EdgeId,
    },
    SetCornerBand {
        panel: Id,
        corner: VertexId,
        material: ItemId,
        included_in_size: bool,
    },
    ClearCornerBand {
        panel: Id,
        corner: VertexId,
    },
    SetRingBand {
        panel: Id,
        segment: ContourSegmentId,
        material: ItemId,
        included_in_size: bool,
    },
    ClearRingBand {
        panel: Id,
        segment: ContourSegmentId,
    },
    SetCorner {
        panel: Id,
        corner: VertexId,
        feature: CornerFeatureKind,
    },
    ClearCorner {
        panel: Id,
        corner: VertexId,
    },
    SetBow {
        panel: Id,
        edge: EdgeId,
        sagitta: Length,
    },
    ClearBow {
        panel: Id,
        edge: EdgeId,
    },
    SetBevel {
        panel: Id,
        source: EdgeRef,
        angle: Degrees,
    },
    /// Move one end of a rectangle panel to the number typed (U124, ADR 0240).
    SetTrim {
        panel: Id,
        edge: EdgeId,
        trim: Length,
    },
    ClearBevel {
        panel: Id,
        source: EdgeRef,
    },
    ToContour {
        panel: Id,
    },
    /// Escape during a drag: put the document back and leave no undo entry.
    CancelEdit(EditScope),
}

/// What the panel card asks the editor to do with the contour edit mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PanelAction {
    /// Nothing was pressed.
    #[default]
    None,
    /// Enter contour editing on this panel's outline.
    StartContour,
    /// Enter contour editing on one cutout ring of this panel.
    StartCutoutContour {
        /// The panel that owns the cutout.
        panel: Id,
        /// The machining record whose ring is edited.
        machining: MachiningId,
    },
}

/// Draws the shared *Edit contour* entry state and returns whether the button was pressed.
fn contour_entry(ui: &mut Ui, entry: ContourEntry, hover: Message) -> bool {
    let lang = crate::language(ui.ctx());
    match entry {
        ContourEntry::Editing => {
            ui.label(Message::PanelEditingInViewport.text(lang));
            false
        }
        ContourEntry::Busy => {
            ui.label(Message::PanelFinishContour.text(lang));
            false
        }
        ContourEntry::SelectSingle => {
            ui.label(Message::PanelSelectSingle.text(lang));
            false
        }
        ContourEntry::Ready => {
            ui.button(Message::PanelEditContour.text(lang)).on_hover_text(hover.text(lang)).clicked()
        }
    }
}

/// The three states of a corner in the outline editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CornerMode {
    None,
    Radius,
    Chamfer,
}

impl CornerMode {
    const ALL: [Self; 3] = [Self::None, Self::Radius, Self::Chamfer];

    const fn label(self) -> Message {
        match self {
            Self::None => Message::CornerNone,
            Self::Radius => Message::CornerRadius,
            Self::Chamfer => Message::CornerChamfer,
        }
    }
}

impl PanelCard {
    /// Draws the card for the current panel and dispatches any accepted edits.
    ///
    /// Returns what the user asked to do with contour editing; the editor owns the mode and the
    /// working copy. `contour_target` names the live edit, so the section it belongs to shows the
    /// state instead of the entry button and the outline does not claim a cutout edit.
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        session: &mut Session,
        selected: Option<Id>,
        contour_target: Option<ContourTarget>,
        single_selection: bool,
    ) -> PanelAction {
        let lang = crate::language(ui.ctx());
        // One token per frame for the numeric fields: a field that begins an edit takes it, and the
        // whole drag or typing run lands in one undo entry (ADR 0092).
        let fresh = session.edit_scope();
        let Some(panel_id) = selected else {
            self.draft = None;
            self.error = None;
            ui.label(Message::SelectNodeInTree.text(lang));
            return PanelAction::None;
        };

        if self.draft.as_ref().is_none_or(|draft| draft.panel != panel_id) {
            self.error = None;
            self.draft = session.project().panel(panel_id).map(Draft::from_panel);
        }
        if self.material.as_ref().is_none_or(|state| state.panel != panel_id) {
            self.material = session.project().panel(panel_id).map(MaterialDraft::read);
        }
        let Some(panel) = session.project().panel(panel_id) else {
            self.draft = None;
            self.material = None;
            self.error = None;
            ui.label(Message::SelectNodeInTree.text(lang));
            return PanelAction::None;
        };
        if let Some(state) = self.material.as_mut() {
            state.sync(panel);
        }
        let Some(draft) = self.draft.as_mut() else {
            ui.label(Message::SelectNodeInTree.text(lang));
            return PanelAction::None;
        };
        // Every section reads the class through this one value, so the size fields, the shape, the
        // banding and the machining menu cannot disagree about what the same row allows.
        let rules = NodeRules::of(session.project(), panel_id);

        let mut actions = Vec::new();
        let mut machining_actions: Vec<MachiningAction> = Vec::new();
        let mut errors = Vec::new();
        let mut contour_request = PanelAction::None;
        let panel_entry = ContourEntry::of(contour_target, ContourTarget::Panel(panel_id), single_selection);
        let diagnostics = session.panel_diagnostics(panel_id);
        let thickness = session
            .panel_geometry(panel_id)
            .map_or_else(|_| panel.last_known_thickness(), |geometry| geometry.thickness());
        // One context for the two lists of records a panel carries: what is cut out of the board and
        // what is screwed into it (O14). They are drawn in two places by the card's reading order
        // (U150), so the context is built once before either of them.
        let context = crate::machining::CardContext {
            panel_id,
            panel,
            thickness,
            diagnostics: &diagnostics,
            catalogue: session.catalogue(),
            contour_target,
            single_selection,
            rules,
        };
        section(ui, "panel.dimensions", Message::SectionDimensions.text(lang), true, |ui| {
            if panel.is_contour() {
                ui.label(Message::PanelContourSetsSize.text(lang));
            } else {
                // The class says which sides of the size a person may change; a field the class
                // fixes stays visible as the current value and says why it cannot move.
                let editable = [rules.may_resize(Dimension::Length), rules.may_resize(Dimension::Width)];
                let mut commit = None;
                for (index, (label, value)) in
                    [(Message::Length.text(lang), &mut draft.length), (Message::Width.text(lang), &mut draft.width)]
                        .into_iter()
                        .enumerate()
                {
                    let allowed = editable.get(index).copied().unwrap_or(false);
                    labeled(ui, label, |ui| {
                        ui.add_enabled_ui(allowed, |ui| {
                            let outcome = Scrub::new(value)
                                .speed(0.5)
                                .range(1.0..=MAX_SIZE_MM)
                                .decimals(3)
                                .unit("mm")
                                .parse(scrub::parse_millimetres)
                                .policy(CommitPolicy::Live)
                                .edit(fresh)
                                .show(ui);
                            if let Some(message) = outcome.error {
                                errors.push(message.text(lang).to_owned());
                            }
                            if let Some(scope) = outcome.cancelled {
                                actions.push(Action::CancelEdit(scope));
                            }
                            if outcome.commit {
                                commit = outcome.scope;
                            }
                        });
                    });
                }
                if editable.iter().any(|allowed| !allowed) {
                    let message = if rules.extent() == Extent::None {
                        Message::PanelClassSizeFixed
                    } else {
                        Message::PanelClassLengthOnly
                    };
                    ui.label(message.text(lang));
                }
                if let Some(scope) = commit {
                    match (scrub::millimetres(draft.length), scrub::millimetres(draft.width)) {
                        (Some(length), Some(width)) => match PanelNominalSize::new(length, width) {
                            Ok(nominal_size) if nominal_size != panel.nominal_size() => {
                                actions.push(Action::Resize { panel: panel_id, nominal_size, scope });
                            }
                            Ok(_) => {}
                            Err(error) => errors.push(error.to_string()),
                        },
                        _ => errors.push(Message::LengthErrorOutOfRange.text(lang).to_owned()),
                    }
                }
            }
        });

        ui.separator();
        section(ui, "panel.material", Message::SectionMaterial.text(lang), true, |ui| {
            if let Some(state) = self.material.as_mut() {
                let board = MaterialView { session, panel, effective: thickness };
                show_material(ui, board, state, fresh, &mut errors, &mut actions);
            }
        });
        // The record every surface of the board wears sits beside the catalogue material it is cut
        // from: the first decides the size and the cut list, the second decides what the frame and
        // the tracer draw (ADR 0245, U129).
        ui.separator();
        section(ui, "panel.surface", Message::SectionSurface.text(lang), true, |ui| {
            if let Some(material) = crate::material_slot::field(ui, session, panel_id, panel.render_material()) {
                actions.push(Action::SetSurface { panel: panel_id, material });
            }
        });
        ui.separator();
        section(ui, "panel.banding", Message::SectionBanding.text(lang), true, |ui| {
            self.show_bands(ui, session, panel_id, panel, rules, &mut actions);
        });
        // A fastener line drills through the board it names, so the lines a panel carries are read
        // beside its bands and above the shape they cross (U150); the cuts stay below the shape.
        ui.separator();
        section(ui, "panel.fasteners", Message::SectionFasteners.text(lang), true, |ui| {
            self.machining.show(ui, &context, &mut machining_actions, Group::Fasteners);
        });
        ui.separator();
        section(ui, "panel.shape", Message::SectionShape.text(lang), true, |ui| {
            contour_request = self.show_shape(ui, panel_id, panel, panel_entry, rules, &mut actions);
        });
        ui.separator();
        section(ui, "panel.machining", Message::SectionMachining.text(lang), true, |ui| {
            if let Some(machining) = self.machining.show(ui, &context, &mut machining_actions, Group::Cuts) {
                contour_request = PanelAction::StartCutoutContour { panel: panel_id, machining };
            }
        });
        ui.separator();
        section(ui, "panel.diagnostics", Message::SectionDiagnostics.text(lang), true, |ui| {
            self.show_diagnostics(ui, &diagnostics);
        });

        if let Some(error) = &self.error {
            ui.separator();
            ui.colored_label(theme::danger(ui), error);
        }
        if !errors.is_empty() {
            self.error = Some(errors.join("\n"));
            ui.ctx().request_repaint();
            return contour_request;
        }
        if !actions.is_empty() {
            self.error = None;
            for action in actions {
                if let Err(error) = run_action(session, &action) {
                    self.error = Some(error);
                    break;
                }
                if matches!(action, Action::ToContour { .. }) {
                    contour_request = PanelAction::StartContour;
                }
                if matches!(action, Action::Resize { .. }) {
                    self.draft = None;
                }
            }
            ui.ctx().request_repaint();
        }
        if !machining_actions.is_empty() {
            if self.error.is_none() {
                for action in &machining_actions {
                    if let Err(error) = self.machining.run_action(session, action) {
                        self.error = Some(error);
                        break;
                    }
                }
            }
            ui.ctx().request_repaint();
        }
        contour_request
    }

    /// Draws the outline section and reports a contour-edit request.
    ///
    /// A contour panel has no rectangle corners or bows: its ring is the outline, so the card shows
    /// the ring summary and the entry point into the viewport edit mode instead.
    fn show_shape(
        &self,
        ui: &mut Ui,
        panel_id: Id,
        panel: &Panel,
        entry: ContourEntry,
        rules: NodeRules,
        actions: &mut Vec<Action>,
    ) -> PanelAction {
        let lang = crate::language(ui.ctx());
        if !rules.admits(Operation::Contour) {
            ui.label(Message::PanelClassNoContour.text(lang));
            return PanelAction::None;
        }
        let mut request = PanelAction::None;
        ui.label(RichText::new(Message::SectionOutline.text(lang)).color(theme::text_dim(ui)));
        {
            if panel.is_contour() {
                if let Some(contour) = panel.outline_contour() {
                    let segments = contour.segments().len();
                    let arcs = contour.segments().filter(|segment| segment.is_arc()).count();
                    let counted = Message::counted(
                        segments,
                        Message::PanelContourRingOne,
                        Message::PanelContourRingFew,
                        Message::PanelContourRingMany,
                    );
                    ui.label(counted.text(lang));
                    if arcs > 0 {
                        ui.label(Message::ArcsCount.with(lang, [arcs]));
                    }
                }
                if contour_entry(ui, entry, Message::ContourReshapeHint) {
                    request = PanelAction::StartContour;
                }
            } else {
                self.show_outline(ui, panel_id, panel, actions);
                ui.add_space(4.0);
                if contour_entry(ui, entry, Message::BakeOutlineHint) {
                    actions.push(Action::ToContour { panel: panel_id });
                }
            }
        }
        // The workshop's «подрезка торца» is part of the outline: one signed number per end,
        // positive cutting the end in and negative letting the board out past its size, and the
        // number moves the side it names (ADR 0240, U150). A ring says where its ends live instead.
        self.show_end_trims(ui, panel_id, panel, actions);
        if !panel.is_contour() {
            ui.add_space(theme::STEP * 2.0);
            ui.label(RichText::new(Message::SectionBowedEdges.text(lang)).color(theme::text_dim(ui)));
            self.show_bowed_edges(ui, panel_id, panel, actions);
        }
        ui.add_space(theme::STEP * 2.0);
        ui.label(RichText::new(Message::SectionBevels.text(lang)).color(theme::text_dim(ui)));
        self.show_bevels(ui, panel_id, panel, actions);
        request
    }

    /// Draws one signed number per nominal end: the saw's cut made after a board is sized (ADR 0240).
    ///
    /// A contour panel has no rectangle ends, so its card says where the numbers live instead.
    fn show_end_trims(&self, ui: &mut Ui, panel_id: Id, panel: &Panel, actions: &mut Vec<Action>) {
        let lang = crate::language(ui.ctx());
        ui.add_space(theme::STEP * 2.0);
        ui.label(RichText::new(Message::SectionEndTrims.text(lang)).color(theme::text_dim(ui)));
        if panel.is_contour() {
            ui.label(Message::PanelTrimNotARectangle.text(lang));
            return;
        }
        for edge in RectEdge::ALL {
            let edge_id = edge.id();
            let current = panel.trims().get(edge_id);
            let mut trim = None;
            labeled(ui, edge_label(edge_id.get()).text(lang), |ui| {
                let (committed, _) = millimetre_field(ui, current, -MAX_TRIM_MM..=MAX_TRIM_MM);
                trim = committed.and_then(signed_length);
            });
            if let Some(trim) = trim
                && trim != current
            {
                actions.push(Action::SetTrim { panel: panel_id, edge: edge_id, trim });
            }
        }
    }

    /// Draws one row per straight outline edge that can take an end bevel.
    ///
    /// A bowed edge and an arc segment are left out: their end face is curved, and the command
    /// would refuse them. A field at zero clears the bevel, which is the same gesture as the
    /// *Clear* button, so an unset edge needs no second control.
    fn show_bevels(&self, ui: &mut Ui, panel_id: Id, panel: &Panel, actions: &mut Vec<Action>) {
        let lang = crate::language(ui.ctx());
        for (source, label) in bevel_sources(panel, lang) {
            let current = panel.bevel_at(source);
            labeled(ui, label, |ui| {
                let (committed, _) = degrees_field(
                    ui,
                    current.map_or(Degrees::ZERO, |bevel| bevel.angle()),
                    0.0..=MAX_BEVEL_ANGLE.degrees_f64() - 0.1,
                );
                if let Some(degrees) = committed.and_then(angle_in_band) {
                    if degrees == Degrees::ZERO {
                        if current.is_some() {
                            actions.push(Action::ClearBevel { panel: panel_id, source });
                        }
                    } else if current.is_none_or(|bevel| bevel.angle() != degrees) {
                        actions.push(Action::SetBevel { panel: panel_id, source, angle: degrees });
                    }
                }
                if current.is_some() && ui.button(Message::Clear.text(lang)).clicked() {
                    actions.push(Action::ClearBevel { panel: panel_id, source });
                }
            });
        }
    }

    fn show_outline(&self, ui: &mut Ui, panel_id: Id, panel: &Panel, actions: &mut Vec<Action>) {
        let lang = crate::language(ui.ctx());
        for corner in RectCorner::ALL {
            let corner_id = corner.id();
            let current = panel.corner_feature(corner_id);
            let mode = current.map_or(CornerMode::None, |feature| match feature.feature() {
                CornerFeatureKind::Radius { .. } => CornerMode::Radius,
                CornerFeatureKind::Chamfer { .. } => CornerMode::Chamfer,
            });
            ui.horizontal(|ui| {
                ui.label(Message::CornerWith.with(lang, [corner.label()]));
                let mut selected = mode;
                ComboBox::from_id_salt(("corner_mode", panel_id.get(), corner_id.get()))
                    .selected_text(mode.label().text(lang))
                    .show_ui(ui, |ui| {
                        for option in CornerMode::ALL {
                            if ui.selectable_label(selected == option, option.label().text(lang)).clicked()
                                && selected != option
                            {
                                selected = option;
                                if option == CornerMode::None {
                                    if current.is_some() {
                                        actions.push(Action::ClearCorner { panel: panel_id, corner: corner_id });
                                    }
                                } else if let Some(feature) = corner_feature_for_mode(option, current) {
                                    actions.push(Action::SetCorner { panel: panel_id, corner: corner_id, feature });
                                }
                            }
                        }
                    });
                match current.map(CornerFeature::feature) {
                    Some(CornerFeatureKind::Radius { radius }) => {
                        let (committed, _) = millimetre_field(ui, radius, 0.1..=1_000.0);
                        let value = committed.and_then(positive_length);
                        if let Some(value) = value
                            && value != radius
                        {
                            actions.push(Action::SetCorner {
                                panel: panel_id,
                                corner: corner_id,
                                feature: CornerFeatureKind::Radius { radius: value },
                            });
                        }
                    }
                    Some(CornerFeatureKind::Chamfer { incoming, outgoing }) => {
                        ui.label(Message::Inward.text(lang));
                        let (incoming_committed, _) = millimetre_field(ui, incoming, 0.1..=1_000.0);
                        ui.label(Message::Outward.text(lang));
                        let (outgoing_committed, _) = millimetre_field(ui, outgoing, 0.1..=1_000.0);
                        let incoming_value = incoming_committed.and_then(positive_length);
                        let outgoing_value = outgoing_committed.and_then(positive_length);
                        if (incoming_value.is_some() || outgoing_value.is_some())
                            && (incoming_value.unwrap_or(incoming) != incoming
                                || outgoing_value.unwrap_or(outgoing) != outgoing)
                        {
                            actions.push(Action::SetCorner {
                                panel: panel_id,
                                corner: corner_id,
                                feature: CornerFeatureKind::Chamfer {
                                    incoming: incoming_value.unwrap_or(incoming),
                                    outgoing: outgoing_value.unwrap_or(outgoing),
                                },
                            });
                        }
                    }
                    None => {}
                }
            });
        }
    }

    fn show_bowed_edges(&self, ui: &mut Ui, panel_id: Id, panel: &Panel, actions: &mut Vec<Action>) {
        let lang = crate::language(ui.ctx());
        for edge in RectEdge::ALL {
            let edge_id = edge.id();
            let current = panel.edge_bow(edge_id);
            labeled(ui, edge_label(edge_id.get()).text(lang), |ui| {
                let current_sagitta = current.map_or(Length::ZERO, |bow| bow.sagitta());
                let (committed, _) = millimetre_field(ui, current_sagitta, -1_000.0..=1_000.0);
                if let Some(sagitta) = committed.and_then(signed_length) {
                    if sagitta.is_zero() {
                        if current.is_some() {
                            actions.push(Action::ClearBow { panel: panel_id, edge: edge_id });
                        }
                    } else if current.is_none_or(|bow| bow.sagitta() != sagitta) {
                        actions.push(Action::SetBow { panel: panel_id, edge: edge_id, sagitta });
                    }
                }
                if current.is_some() && ui.button(Message::Clear.text(lang)).clicked() {
                    actions.push(Action::ClearBow { panel: panel_id, edge: edge_id });
                }
            });
        }
    }

    fn show_bands(
        &self,
        ui: &mut Ui,
        session: &Session,
        panel_id: Id,
        panel: &Panel,
        rules: NodeRules,
        actions: &mut Vec<Action>,
    ) {
        let lang = crate::language(ui.ctx());
        let listed = listed_band_sources(panel);
        for source in &listed {
            match *source {
                SegmentSource::Edge(edge) => {
                    if let Some(band) = panel.edge_banding().iter().find(|band| band.edge() == edge) {
                        show_edge_band_row(ui, session, panel_id, edge, band, actions);
                    }
                }
                SegmentSource::Corner(corner) => {
                    if let Some(band) = panel.corner_banding_at(corner) {
                        show_corner_band_row(ui, session, panel, panel_id, corner, &band, actions);
                    }
                }
                SegmentSource::Ring(segment) => {
                    if let Some(band) = panel.ring_banding_at(segment) {
                        show_ring_band_row(ui, session, panel, panel_id, segment, &band, actions);
                    }
                }
            }
        }

        if !rules.admits(Operation::EdgeBand) {
            ui.add_space(4.0);
            ui.label(Message::PanelClassNoBanding.text(lang));
            return;
        }

        ui.add_space(4.0);
        let available = available_band_segments(panel);
        if available.is_empty() {
            return;
        }
        let bands: Vec<catalog::BandingView> = session.catalogue().bandings().collect();
        let Some(material) = bands.first() else {
            ui.label(Message::AddEdgeMaterial.text(lang));
            return;
        };
        ui.horizontal(|ui| {
            ui.label(Message::AddBanding.text(lang));
            ComboBox::from_id_salt(("add_banding", panel_id.get()))
                .selected_text(Message::ChooseSegment.text(lang))
                .show_ui(ui, |ui| {
                    for source in &available {
                        if ui.selectable_label(false, segment_label(panel, *source, lang)).clicked() {
                            match source {
                                SegmentSource::Edge(edge) => actions.push(Action::SetBand {
                                    panel: panel_id,
                                    edge: *edge,
                                    material: material.id,
                                    included_in_size: false,
                                }),
                                SegmentSource::Corner(corner) => actions.push(Action::SetCornerBand {
                                    panel: panel_id,
                                    corner: *corner,
                                    material: material.id,
                                    included_in_size: false,
                                }),
                                SegmentSource::Ring(segment) => actions.push(Action::SetRingBand {
                                    panel: panel_id,
                                    segment: *segment,
                                    material: material.id,
                                    included_in_size: false,
                                }),
                            }
                        }
                    }
                });
        });
    }

    fn show_diagnostics(&self, ui: &mut Ui, diagnostics: &[PanelDiagnostic]) {
        let lang = crate::language(ui.ctx());
        let mut listed = 0;
        for diagnostic in diagnostics {
            if diagnostic_machining(diagnostic).is_some() {
                continue;
            }
            ui.colored_label(theme::danger(ui), diagnostic_message(diagnostic, lang));
            listed += 1;
        }
        let bound = diagnostics.len().saturating_sub(listed);
        if bound > 0 {
            let counted = Message::counted(
                bound,
                Message::MachiningIssueOne,
                Message::MachiningIssueFew,
                Message::MachiningIssueMany,
            );
            ui.label(counted.text(lang));
        }
        if listed == 0 && bound == 0 {
            ui.label(Message::NoIssues.text(lang));
        }
    }
}

/// The board the material section draws this frame.
///
/// The record and the effective thickness are resolved once by the card, so the section reads one
/// answer instead of re-deriving them per row.
struct MaterialView<'a> {
    session: &'a Session,
    panel: &'a Panel,
    effective: Length,
}

/// Draws the material section: the side the panel is on, the board's name or record, and the
/// thickness.
///
/// The two positions are the two ways a board's third side is authored, and the document is the
/// truth: a panel with a record opens on «Материал», a board written by thickness opens on
/// «Толщина». Both sides draw one row per fact — the board it is, then how thick — so flipping the
/// switch moves neither an edge nor a row (D8, X153). Flipping writes nothing: the first committed
/// thickness clears the record in the same command, and picking a record on the other side sets it
/// again (D8).
fn show_material(
    ui: &mut Ui,
    board: MaterialView<'_>,
    state: &mut MaterialDraft,
    fresh: EditScope,
    errors: &mut Vec<String>,
    actions: &mut Vec<Action>,
) {
    let MaterialView { session, panel, effective } = board;
    let lang = crate::language(ui.ctx());
    let material = panel.material();
    let record = material.and_then(|id| session.catalogue().board(id));
    let record_name = record.as_ref().map(|board| board.name.clone());
    if let Some(material) = material
        && record.is_none()
    {
        ui.colored_label(theme::danger(ui), Message::PanelMaterialMissingCatalogue.with(lang, [material]));
    }

    let before = state.mode;
    ui.horizontal(|ui| {
        ui.selectable_value(&mut state.mode, BoardMode::Material, Message::SectionMaterial.text(lang));
        ui.selectable_value(&mut state.mode, BoardMode::Thickness, Message::PropertyThickness.text(lang));
    });
    // A panel that still names a record starts the field on the record's own thickness, so the number
    // a person sees when they flip the switch is the board in front of them.
    if before == BoardMode::Material && state.mode == BoardMode::Thickness {
        state.thickness = effective.millimetres_f64();
    }

    // The board's own row: the record picker here on «Материал», the name field below on «Толщина».
    // The switch above already names the side, so the row carries no label and one control fills the
    // column on both sides, one row for one fact (U148).
    if state.mode == BoardMode::Material {
        let selected_text = match material {
            Some(id) => record_name.clone().unwrap_or_else(|| Message::MissingMaterial.with(lang, [id])),
            None => Message::NoMaterial.text(lang).to_owned(),
        };
        // The row fills the column and truncates the selected text, so a record named as long as a
        // workshop stocks one neither widens the card nor wraps onto a second line.
        ComboBox::from_id_salt(("panel_material", panel.id().get()))
            .width(ui.available_width())
            .truncate()
            .selected_text(selected_text)
            .show_ui(ui, |ui| {
                for board in session.catalogue().boards().collect::<Vec<_>>() {
                    let selected = material == Some(board.id);
                    if ui.selectable_label(selected, board.name).clicked() && !selected {
                        actions.push(Action::SetMaterial { panel: panel.id(), material: board.id });
                    }
                }
            });
    }

    // The record's name is the picker's own text, so the Material side draws no second copy of it:
    // the other side's row is the board a person is naming, and only a board written by thickness
    // carries one (D8). Its placeholder names the board an empty name builds — the same message the
    // order package prints — so a maker who types nothing still gets a board that reads as one
    // (U148).
    if state.mode == BoardMode::Thickness {
        let board = scrub::millimetres(state.thickness).unwrap_or(effective);
        let response = ui.add(
            TextEdit::singleline(&mut state.name)
                .hint_text(Message::PanelBoardByThickness.with(lang, [board.millimetres_text()]))
                .desired_width(ui.available_width()),
        );
        // The field commits when it is left, the way a text property does: one write, one undo
        // entry, and no revision for every keystroke.
        if response.lost_focus() && state.name != state.base_name {
            match scrub::millimetres(state.thickness) {
                Some(thickness) => actions.push(Action::SetThickness {
                    panel: panel.id(),
                    thickness,
                    name: state.name.trim().to_owned(),
                    scope: None,
                }),
                None => errors.push(Message::LengthErrorOutOfRange.text(lang).to_owned()),
            }
        }
    }

    labeled(ui, Message::PropertyThickness.text(lang), |ui| {
        if state.mode != BoardMode::Thickness {
            ui.label(effective.to_string());
            return;
        }
        let outcome = Scrub::new(&mut state.thickness)
            .speed(0.5)
            .range(MIN_THICKNESS_MM..=MAX_THICKNESS_MM)
            .decimals(3)
            .unit("mm")
            .parse(scrub::parse_millimetres)
            .policy(CommitPolicy::Live)
            .edit(fresh)
            .show(ui);
        if let Some(message) = outcome.error {
            errors.push(message.text(lang).to_owned());
        }
        if let Some(scope) = outcome.cancelled {
            actions.push(Action::CancelEdit(scope));
        }
        if outcome.commit
            && let Some(thickness) = scrub::millimetres(state.thickness)
            && thickness != panel.last_known_thickness()
        {
            actions.push(Action::SetThickness {
                panel: panel.id(),
                thickness,
                name: state.name.trim().to_owned(),
                scope: outcome.scope,
            });
        }
    });
}

fn run_action(session: &mut Session, action: &Action) -> Result<(), String> {
    match action {
        Action::Resize { panel, nominal_size, scope } => {
            let params = json(&PanelResize { panel: *panel, nominal_size: *nominal_size })?;
            dispatch_in(session, *scope, RESIZE_ID, &params)
        }
        Action::SetMaterial { panel, material } => {
            let params = json(&PanelMaterialSet { panel: *panel, material: *material })?;
            dispatch(session, MATERIAL_SET_ID, &params)
        }
        Action::SetThickness { panel, thickness, name, scope } => {
            let params = json(&PanelThicknessSet { panel: *panel, thickness: *thickness, name: name.clone() })?;
            match scope {
                Some(scope) => dispatch_in(session, *scope, THICKNESS_SET_ID, &params),
                None => dispatch(session, THICKNESS_SET_ID, &params).map(|_| ()),
            }
        }
        Action::SetSurface { panel, material } => {
            let params = json(&NodeMaterialSet { node: *panel, material: *material })?;
            dispatch(session, NODE_MATERIAL_SET_ID, &params)
        }
        Action::SetBand { panel, edge, material, included_in_size } => {
            let params = json(&PanelEdgeBandingSet {
                panel: *panel,
                edge: *edge,
                material: *material,
                included_in_size: *included_in_size,
            })?;
            dispatch(session, EDGE_BANDING_SET_ID, &params)
        }
        Action::ClearBand { panel, edge } => {
            let params = json(&PanelEdgeBandingClear { panel: *panel, edge: *edge })?;
            dispatch(session, EDGE_BANDING_CLEAR_ID, &params)
        }
        Action::SetCornerBand { panel, corner, material, included_in_size } => {
            let params = json(&PanelCornerBandingSet {
                panel: *panel,
                corner: *corner,
                material: *material,
                included_in_size: *included_in_size,
            })?;
            dispatch(session, CORNER_BANDING_SET_ID, &params)
        }
        Action::ClearCornerBand { panel, corner } => {
            let params = json(&PanelCornerBandingClear { panel: *panel, corner: *corner })?;
            dispatch(session, CORNER_BANDING_CLEAR_ID, &params)
        }
        Action::SetRingBand { panel, segment, material, included_in_size } => {
            let params = json(&PanelRingBandingSet {
                panel: *panel,
                segment: *segment,
                material: *material,
                included_in_size: *included_in_size,
            })?;
            dispatch(session, RING_BANDING_SET_ID, &params)
        }
        Action::ClearRingBand { panel, segment } => {
            let params = json(&PanelRingBandingClear { panel: *panel, segment: *segment })?;
            dispatch(session, RING_BANDING_CLEAR_ID, &params)
        }
        Action::SetCorner { panel, corner, feature } => {
            let params = json(&PanelCornerSet { panel: *panel, corner: *corner, feature: *feature })?;
            dispatch(session, CORNER_SET_ID, &params)
        }
        Action::ClearCorner { panel, corner } => {
            let params = json(&PanelCornerClear { panel: *panel, corner: *corner })?;
            dispatch(session, CORNER_CLEAR_ID, &params)
        }
        Action::SetBow { panel, edge, sagitta } => {
            let params = json(&PanelBowSet { panel: *panel, edge: *edge, sagitta: *sagitta })?;
            dispatch(session, BOW_SET_ID, &params)
        }
        Action::ClearBow { panel, edge } => {
            let params = json(&PanelBowClear { panel: *panel, edge: *edge })?;
            dispatch(session, BOW_CLEAR_ID, &params)
        }
        Action::SetBevel { panel, source, angle } => {
            let params = json(&PanelBevelSet { panel: *panel, source: *source, angle: *angle })?;
            dispatch(session, BEVEL_SET_ID, &params)
        }
        Action::ClearBevel { panel, source } => {
            let params = json(&PanelBevelClear { panel: *panel, source: *source })?;
            dispatch(session, BEVEL_CLEAR_ID, &params)
        }
        Action::SetTrim { panel, edge, trim } => {
            let params = json(&PanelTrimSet { panel: *panel, edge: *edge, trim: *trim })?;
            dispatch(session, TRIM_SET_ID, &params)
        }
        Action::ToContour { panel } => {
            let params = json(&PanelOutlineToContour { panel: *panel })?;
            dispatch(session, OUTLINE_CONTOUR_ID, &params)
        }
        Action::CancelEdit(scope) => {
            session.cancel_edit(*scope);
            Ok(())
        }
    }
}

fn dispatch(session: &mut Session, id: &str, params: &Value) -> Result<(), String> {
    dispatch_command(session, id, params).map(|_| ())
}

/// Dispatches one step of an edit, so a field that commits every frame of a drag stays one undo
/// entry.
fn dispatch_in(session: &mut Session, scope: EditScope, id: &str, params: &Value) -> Result<(), String> {
    session.dispatch_in(scope, id, params).map(|_| ()).map_err(|error| error.to_string())
}

pub(crate) fn edge_label(edge: u32) -> Message {
    match edge {
        1 => Message::EdgeBottom,
        2 => Message::EdgeRight,
        3 => Message::EdgeTop,
        4 => Message::EdgeLeft,
        _ => Message::EdgeGeneric,
    }
}

fn corner_feature_for_mode(mode: CornerMode, current: Option<CornerFeature>) -> Option<CornerFeatureKind> {
    match mode {
        CornerMode::None => None,
        CornerMode::Radius => {
            let radius = match current.map(CornerFeature::feature) {
                Some(CornerFeatureKind::Radius { radius }) => radius,
                _ => default_feature_length(),
            };
            Some(CornerFeatureKind::Radius { radius })
        }
        CornerMode::Chamfer => {
            let (incoming, outgoing) = match current.map(CornerFeature::feature) {
                Some(CornerFeatureKind::Chamfer { incoming, outgoing }) => (incoming, outgoing),
                _ => (default_feature_length(), default_feature_length()),
            };
            Some(CornerFeatureKind::Chamfer { incoming, outgoing })
        }
    }
}

fn default_feature_length() -> Length {
    Length::from_micrometres(10_000)
}

/// A millimetre value that lives in the document.
///
/// The field shows the number alone and keeps the text the user types until the edit ends: Enter,
/// losing focus or the end of a drag. The value is read back from the document every frame, so a
/// cutout or a chamfer does not rebuild while the user is still typing; a drag shows its running
/// number and hands it over once, at the release.
pub(crate) fn millimetre_field(
    ui: &mut Ui,
    value: Length,
    range: std::ops::RangeInclusive<f64>,
) -> (Option<f64>, egui::Response) {
    let mut millimetres = value.millimetres_f64();
    let outcome = Scrub::new(&mut millimetres)
        .speed(0.5)
        .range(range)
        .decimals(3)
        .unit("mm")
        .parse(scrub::parse_millimetres)
        .policy(CommitPolicy::OnRelease)
        .show(ui);
    (outcome.commit.then_some(millimetres), outcome.response)
}

pub(crate) fn positive_length(millimetres: f64) -> Option<Length> {
    let value = scrub::millimetres(millimetres)?;
    value.is_positive().then_some(value)
}

pub(crate) fn signed_length(millimetres: f64) -> Option<Length> {
    scrub::millimetres(millimetres)
}

/// A degree value that lives in the document, read from a field whose unit is the degree.
pub(crate) fn angle_in_band(degrees: f64) -> Option<Degrees> {
    if !degrees.is_finite() {
        return None;
    }
    let millidegrees = (degrees * 1_000.0).round();
    if !(0.0..=f64::from(i32::MAX)).contains(&millidegrees) {
        return None;
    }
    Some(Degrees::from_millidegrees(millidegrees as i64))
}

/// A degree angle edited by the shared field, with the unit outside the box.
pub(crate) fn degrees_field(
    ui: &mut Ui,
    value: Degrees,
    range: std::ops::RangeInclusive<f64>,
) -> (Option<f64>, egui::Response) {
    let mut degrees = value.degrees_f64();
    let outcome = Scrub::new(&mut degrees)
        .speed(0.2)
        .range(range)
        .decimals(2)
        .unit("°")
        .parse(scrub::parse_degrees)
        .policy(CommitPolicy::OnRelease)
        .show(ui);
    (outcome.commit.then_some(degrees), outcome.response)
}

/// The outline edges that can take an end bevel, with the label the card shows for each.
///
/// A rectangle names its four edges, except one that carries a bow: a bowed edge is drawn as an arc,
/// and an arc has no plane end face. A contour ring names its straight segments for the same reason.
fn bevel_sources(panel: &Panel, lang: crate::Lang) -> Vec<(EdgeRef, String)> {
    if let Some(contour) = panel.outline_contour() {
        return contour
            .entries()
            .iter()
            .filter(|entry| !entry.segment().is_arc())
            .map(|entry| {
                let label = Message::SegmentWith.with(lang, [entry.id().get()]);
                (EdgeRef::Ring { segment: entry.id() }, label)
            })
            .collect();
    }
    RectEdge::ALL
        .iter()
        .filter(|edge| panel.edge_bow(edge.id()).is_none())
        .map(|edge| (EdgeRef::Rect { edge: edge.id() }, edge_label(edge.id().get()).text(lang).to_owned()))
        .collect()
}

/// Formats one derived panel issue for the card.
pub(crate) fn diagnostic_message(diagnostic: &PanelDiagnostic, lang: crate::Lang) -> std::borrow::Cow<'static, str> {
    use std::borrow::Cow;
    match diagnostic {
        PanelDiagnostic::MissingMaterial { material } => {
            Cow::Owned(Message::DiagPanelMaterialMissing.with(lang, [material]))
        }
        PanelDiagnostic::MissingBandingMaterial { edge, material } => {
            Cow::Owned(Message::DiagEdgeMaterialMissing.with(lang, [edge.to_string(), material.to_string()]))
        }
        PanelDiagnostic::MissingCornerBandingMaterial { corner, material } => {
            Cow::Owned(Message::DiagCornerMaterialMissing.with(lang, [corner.to_string(), material.to_string()]))
        }
        PanelDiagnostic::MissingRingBandingMaterial { segment, material } => {
            Cow::Owned(Message::DiagSegmentMaterialMissing.with(lang, [segment.to_string(), material.to_string()]))
        }
        PanelDiagnostic::NonPositiveCore => Cow::Borrowed(Message::DiagNonPositiveCore.text(lang)),
        PanelDiagnostic::InvalidOutline => Cow::Borrowed(Message::DiagInvalidOutline.text(lang)),
        PanelDiagnostic::MachiningOutsideCore { machining } => {
            Cow::Owned(Message::DiagMachiningOutsideCore.with(lang, [machining]))
        }
        PanelDiagnostic::CoreRemoved => Cow::Borrowed(Message::DiagCoreRemoved.text(lang)),
        PanelDiagnostic::CoreDisconnected => Cow::Borrowed(Message::DiagCoreDisconnected.text(lang)),
        PanelDiagnostic::BlindDepthNotLessThanThickness { machining, depth, thickness } => Cow::Owned(
            Message::DiagBlindDepth.with(lang, [machining.to_string(), depth.to_string(), thickness.to_string()]),
        ),
        PanelDiagnostic::MissingCutter { machining, cutter, offset } => Cow::Owned(
            Message::DiagCutterMissing.with(lang, [machining.to_string(), cutter.to_string(), offset.to_string()]),
        ),
        PanelDiagnostic::MillingMissesOutline { machining, offset, radius } => Cow::Owned(
            Message::DiagMillingMissesOutline
                .with(lang, [machining.to_string(), offset.to_string(), radius.to_string()]),
        ),
    }
}

fn listed_band_sources(panel: &Panel) -> Vec<SegmentSource> {
    let mut sources: Vec<SegmentSource> =
        panel.band_order().iter().copied().filter(|source| segment_exists(panel, *source)).collect();
    for band in panel.edge_banding() {
        let source = SegmentSource::Edge(band.edge());
        if !sources.contains(&source) {
            sources.push(source);
        }
    }
    for band in panel.corner_banding() {
        let source = SegmentSource::Corner(band.corner());
        if segment_exists(panel, source) && !sources.contains(&source) {
            sources.push(source);
        }
    }
    for band in panel.ring_banding() {
        let source = SegmentSource::Ring(band.segment());
        if segment_exists(panel, source) && !sources.contains(&source) {
            sources.push(source);
        }
    }
    sources
}

fn segment_exists(panel: &Panel, source: SegmentSource) -> bool {
    match source {
        SegmentSource::Edge(edge) => matches!(edge.get(), 1..=4),
        SegmentSource::Corner(corner) => panel.corner_feature(corner).is_some(),
        SegmentSource::Ring(segment) => {
            panel.outline_contour().is_some_and(|contour| contour.index_of(segment).is_some())
        }
    }
}

fn available_band_segments(panel: &Panel) -> Vec<SegmentSource> {
    if panel.is_contour() {
        let Some(contour) = panel.outline_contour() else {
            return Vec::new();
        };
        return contour
            .entries()
            .iter()
            .filter(|entry| panel.ring_banding_at(entry.id()).is_none())
            .map(|entry| SegmentSource::Ring(entry.id()))
            .collect();
    }
    let mut available = Vec::new();
    for edge in RectEdge::ALL {
        let edge = edge.id();
        if !panel.edge_banding().iter().any(|band| band.edge() == edge) {
            available.push(SegmentSource::Edge(edge));
        }
    }
    for corner in RectCorner::ALL {
        let corner = corner.id();
        if panel.corner_feature(corner).is_some() && panel.corner_banding_at(corner).is_none() {
            available.push(SegmentSource::Corner(corner));
        }
    }
    available
}

fn segment_label(panel: &Panel, source: SegmentSource, lang: crate::Lang) -> String {
    match source {
        SegmentSource::Edge(edge) => edge_label(edge.get()).text(lang).to_owned(),
        SegmentSource::Corner(corner) => corner_segment_label(panel, corner, lang),
        SegmentSource::Ring(segment) => {
            let arc = panel
                .outline_contour()
                .and_then(|contour| contour.segment(segment))
                .is_some_and(|segment| segment.is_arc());
            if arc {
                Message::SegmentWithArc.with(lang, [segment.get()])
            } else {
                Message::SegmentWith.with(lang, [segment.get()])
            }
        }
    }
}

fn corner_segment_label(panel: &Panel, corner: VertexId, lang: crate::Lang) -> String {
    let name = RectCorner::ALL
        .iter()
        .find(|candidate| candidate.id() == corner)
        .map_or(Message::CornerGeneric.text(lang), |candidate| candidate.label());
    let shape = panel.corner_feature(corner).map_or("", |feature| match feature.feature() {
        CornerFeatureKind::Radius { .. } => Message::CornerRadiusSuffix.text(lang),
        CornerFeatureKind::Chamfer { .. } => Message::CornerChamferSuffix.text(lang),
    });
    Message::CornerWithShape.with(lang, [name, shape])
}

fn band_key(source: SegmentSource) -> u64 {
    match source {
        SegmentSource::Edge(edge) => u64::from(edge.get()),
        SegmentSource::Corner(corner) => 1_000 + u64::from(corner.get()),
        SegmentSource::Ring(segment) => 2_000 + u64::from(segment.get()),
    }
}

fn material_name(session: &Session, material: ItemId, lang: crate::Lang) -> String {
    session
        .catalogue()
        .banding(material)
        .map_or_else(|| Message::MissingMaterial.with(lang, [material]), |material| material.name.to_owned())
}

fn show_edge_band_row(
    ui: &mut Ui,
    session: &Session,
    panel_id: Id,
    edge: EdgeId,
    band: &EdgeBanding,
    actions: &mut Vec<Action>,
) {
    let lang = crate::language(ui.ctx());
    ui.horizontal(|ui| {
        ui.label(edge_label(edge.get()).text(lang));
        ComboBox::from_id_salt(("band_material", panel_id.get(), band_key(SegmentSource::Edge(edge))))
            .selected_text(material_name(session, band.material(), lang))
            .show_ui(ui, |ui| {
                for material in session.catalogue().bandings().collect::<Vec<_>>() {
                    let chosen = band.material() == material.id;
                    if ui.selectable_label(chosen, material.name).clicked() && !chosen {
                        actions.push(Action::SetBand {
                            panel: panel_id,
                            edge,
                            material: material.id,
                            included_in_size: band.included_in_size(),
                        });
                    }
                }
            });
        let mut included = band.included_in_size();
        let material_known = session.catalogue().banding(band.material()).is_some();
        if ui.add_enabled(material_known, egui::Checkbox::new(&mut included, Message::Included.text(lang))).changed() {
            actions.push(Action::SetBand {
                panel: panel_id,
                edge,
                material: band.material(),
                included_in_size: included,
            });
        }
        if ui.small_button("−").on_hover_text(Message::RemoveBanding.text(lang)).clicked() {
            actions.push(Action::ClearBand { panel: panel_id, edge });
        }
    });
}

fn show_corner_band_row(
    ui: &mut Ui,
    session: &Session,
    panel: &Panel,
    panel_id: Id,
    corner: VertexId,
    band: &CornerBanding,
    actions: &mut Vec<Action>,
) {
    let lang = crate::language(ui.ctx());
    ui.horizontal(|ui| {
        ui.label(corner_segment_label(panel, corner, lang));
        ComboBox::from_id_salt(("band_material", panel_id.get(), band_key(SegmentSource::Corner(corner))))
            .selected_text(material_name(session, band.material(), lang))
            .show_ui(ui, |ui| {
                for material in session.catalogue().bandings().collect::<Vec<_>>() {
                    let chosen = band.material() == material.id;
                    if ui.selectable_label(chosen, material.name).clicked() && !chosen {
                        actions.push(Action::SetCornerBand {
                            panel: panel_id,
                            corner,
                            material: material.id,
                            included_in_size: band.included_in_size(),
                        });
                    }
                }
            });
        let mut included = band.included_in_size();
        let material_known = session.catalogue().banding(band.material()).is_some();
        if ui.add_enabled(material_known, egui::Checkbox::new(&mut included, Message::Included.text(lang))).changed() {
            actions.push(Action::SetCornerBand {
                panel: panel_id,
                corner,
                material: band.material(),
                included_in_size: included,
            });
        }
        if ui.small_button("−").on_hover_text(Message::RemoveBanding.text(lang)).clicked() {
            actions.push(Action::ClearCornerBand { panel: panel_id, corner });
        }
    });
}

fn show_ring_band_row(
    ui: &mut Ui,
    session: &Session,
    panel: &Panel,
    panel_id: Id,
    segment: ContourSegmentId,
    band: &RingBanding,
    actions: &mut Vec<Action>,
) {
    let lang = crate::language(ui.ctx());
    ui.horizontal(|ui| {
        ui.label(segment_label(panel, SegmentSource::Ring(segment), lang));
        ComboBox::from_id_salt(("band_material", panel_id.get(), band_key(SegmentSource::Ring(segment))))
            .selected_text(material_name(session, band.material(), lang))
            .show_ui(ui, |ui| {
                for material in session.catalogue().bandings().collect::<Vec<_>>() {
                    let chosen = band.material() == material.id;
                    if ui.selectable_label(chosen, material.name).clicked() && !chosen {
                        actions.push(Action::SetRingBand {
                            panel: panel_id,
                            segment,
                            material: material.id,
                            included_in_size: band.included_in_size(),
                        });
                    }
                }
            });
        let mut included = band.included_in_size();
        let material_known = session.catalogue().banding(band.material()).is_some();
        if ui.add_enabled(material_known, egui::Checkbox::new(&mut included, Message::Included.text(lang))).changed() {
            actions.push(Action::SetRingBand {
                panel: panel_id,
                segment,
                material: band.material(),
                included_in_size: included,
            });
        }
        if ui.small_button("−").on_hover_text(Message::RemoveBanding.text(lang)).clicked() {
            actions.push(Action::ClearRingBand { panel: panel_id, segment });
        }
    });
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use model::{Contour, MachiningId, Placement};

    fn material(value: u32) -> ItemId {
        ItemId::new(1, value).expect("material id")
    }

    /// A session whose root holds a 700 x 500 contour panel.
    fn contour_session() -> (Session, Id) {
        let mut project = testkit::sample_project();
        let ring = Contour::from_polygon(vec![
            [Length::ZERO, Length::ZERO],
            [mm(700), Length::ZERO],
            [mm(700), mm(500)],
            [Length::ZERO, mm(500)],
        ])
        .expect("ring");
        let panel = project
            .add_panel_contour(project.root().id(), "Contour", &ring, None, mm(18), Placement::IDENTITY)
            .expect("contour panel");
        (Session::with_directory(project, testkit::sample_catalog()), panel)
    }

    fn ring_segments(panel: &Panel) -> Vec<SegmentSource> {
        panel.outline_contour().expect("ring").entries().iter().map(|entry| SegmentSource::Ring(entry.id())).collect()
    }

    fn diagnostic_message_en(diagnostic: &PanelDiagnostic) -> String {
        diagnostic_message(diagnostic, crate::Lang::En).into_owned()
    }

    #[test]
    fn diagnostics_have_readable_messages() {
        assert_eq!(
            diagnostic_message_en(&PanelDiagnostic::MissingMaterial { material: material(7) }),
            "Panel material 1-7 is missing from the catalogue."
        );
        assert_eq!(
            diagnostic_message_en(&PanelDiagnostic::MissingBandingMaterial {
                edge: EdgeId::new(2).expect("edge"),
                material: material(101),
            }),
            "Edge 2 uses missing edge material 1-101."
        );
        assert_eq!(
            diagnostic_message_en(&PanelDiagnostic::MissingCornerBandingMaterial {
                corner: RectCorner::BottomRight.id(),
                material: material(101),
            }),
            "Corner 2 uses missing edge material 1-101."
        );
        assert_eq!(
            diagnostic_message_en(&PanelDiagnostic::MissingRingBandingMaterial {
                segment: ContourSegmentId::new(3).expect("segment"),
                material: material(101),
            }),
            "Segment 3 uses missing edge material 1-101."
        );
        assert_eq!(diagnostic_message_en(&PanelDiagnostic::NonPositiveCore), "The panel core is not positive.");
        assert_eq!(
            diagnostic_message_en(&PanelDiagnostic::InvalidOutline),
            "The panel outline or its edge banding does not form a valid contour."
        );
        assert_eq!(
            diagnostic_message_en(&PanelDiagnostic::MachiningOutsideCore {
                machining: MachiningId::new(9).expect("id")
            }),
            "Machining 9 lies outside the core."
        );
        assert_eq!(diagnostic_message_en(&PanelDiagnostic::CoreRemoved), "The cutouts remove the whole panel core.");
        assert_eq!(
            diagnostic_message_en(&PanelDiagnostic::CoreDisconnected),
            "The cutouts split the panel core into disconnected pieces."
        );
        assert_eq!(
            diagnostic_message_en(&PanelDiagnostic::BlindDepthNotLessThanThickness {
                machining: MachiningId::new(9).expect("id"),
                depth: Length::from_millimetres(20).expect("depth"),
                thickness: Length::from_millimetres(18).expect("thickness"),
            }),
            "Machining 9 blind depth 20 mm is not less than thickness 18 mm."
        );
        assert_eq!(
            diagnostic_message_en(&PanelDiagnostic::MissingCutter {
                machining: MachiningId::new(9).expect("id"),
                cutter: ItemId::new(1, 202).expect("cutter"),
                offset: Length::from_millimetres(6).expect("offset"),
            }),
            "Machining 9 names cutter 1-202, which the catalogue no longer carries; \
             the 6 mm offset it was to run at is not cut."
        );
        assert_eq!(
            diagnostic_message_en(&PanelDiagnostic::MillingMissesOutline {
                machining: MachiningId::new(9).expect("id"),
                offset: Length::from_millimetres(6).expect("offset"),
                radius: Length::from_millimetres(3).expect("radius"),
            }),
            "Machining 9 runs 6 mm inside the outline, further than the cutter reaches (3 mm), \
             so the band outside it would come free."
        );
    }

    #[test]
    fn band_picker_lists_existing_unbanded_segments() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(
            available_band_segments(panel),
            vec![
                SegmentSource::Edge(RectEdge::Bottom.id()),
                SegmentSource::Edge(RectEdge::Right.id()),
                SegmentSource::Edge(RectEdge::Top.id()),
                SegmentSource::Edge(RectEdge::Left.id()),
            ]
        );
        assert!(listed_band_sources(panel).is_empty());

        run_action(
            &mut session,
            &Action::SetBand {
                panel: panel_id,
                edge: RectEdge::Bottom.id(),
                material: testkit::sample_edge_material_id(),
                included_in_size: false,
            },
        )
        .expect("band bottom");
        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(listed_band_sources(panel), vec![SegmentSource::Edge(RectEdge::Bottom.id())]);
        assert_eq!(available_band_segments(panel).len(), 3);

        let corner = RectCorner::BottomRight.id();
        run_action(
            &mut session,
            &Action::SetCorner {
                panel: panel_id,
                corner,
                feature: CornerFeatureKind::Radius { radius: Length::from_millimetres(20).expect("radius") },
            },
        )
        .expect("shape corner");
        let panel = session.project().panel(panel_id).expect("panel");
        assert!(available_band_segments(panel).contains(&SegmentSource::Corner(corner)));
        assert!(!available_band_segments(panel).contains(&SegmentSource::Corner(RectCorner::BottomLeft.id())));

        run_action(
            &mut session,
            &Action::SetCornerBand {
                panel: panel_id,
                corner,
                material: testkit::sample_edge_material_id(),
                included_in_size: false,
            },
        )
        .expect("band corner");
        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(listed_band_sources(panel).len(), 2);
        assert!(!available_band_segments(panel).contains(&SegmentSource::Corner(corner)));

        run_action(&mut session, &Action::ClearCornerBand { panel: panel_id, corner }).expect("clear corner band");
        let panel = session.project().panel(panel_id).expect("panel");
        assert!(available_band_segments(panel).contains(&SegmentSource::Corner(corner)));
    }

    #[test]
    fn to_contour_action_bakes_a_rectangle_and_refuses_a_ring() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");

        run_action(&mut session, &Action::ToContour { panel: panel_id }).expect("bake the outline");
        assert!(session.project().panel(panel_id).expect("panel").is_contour());

        let stored = session.project().revision();
        let error = run_action(&mut session, &Action::ToContour { panel: panel_id }).expect_err("already a ring");
        assert!(error.contains("already a contour"), "error was {error}");
        assert_eq!(session.project().revision(), stored);

        session.undo().expect("undo");
        assert!(!session.project().panel(panel_id).expect("panel").is_contour());
    }

    #[test]
    fn edge_labels_match_the_documented_numbering() {
        assert_eq!(
            [edge_label(1), edge_label(2), edge_label(3), edge_label(4)],
            [Message::EdgeBottom, Message::EdgeRight, Message::EdgeTop, Message::EdgeLeft]
        );
    }

    #[test]
    fn card_actions_dispatch_through_the_engine() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");

        let material = testkit::sample_material_id();
        run_action(&mut session, &Action::SetMaterial { panel: panel_id, material }).expect("set material");
        assert_eq!(session.project().panel(panel_id).expect("panel").material(), Some(material));

        let edge = EdgeId::new(1).expect("edge");
        run_action(
            &mut session,
            &Action::SetBand {
                panel: panel_id,
                edge,
                material: testkit::sample_edge_material_id(),
                included_in_size: true,
            },
        )
        .expect("set band");
        assert!(
            session.project().panel(panel_id).expect("panel").edge_banding().iter().any(|band| band.edge() == edge)
        );

        session.undo().expect("undo");
        assert!(session.project().panel(panel_id).expect("panel").edge_banding().is_empty());
    }

    #[test]
    fn contour_card_offers_banding_per_ring_segment() {
        let (mut session, panel_id) = contour_session();
        let panel = session.project().panel(panel_id).expect("panel");
        let segments = ring_segments(panel);
        assert_eq!(segments.len(), 4);
        assert_eq!(available_band_segments(panel), segments);
        assert!(listed_band_sources(panel).is_empty());

        let segment = panel.outline_contour().expect("ring").entries().first().expect("segment").id();
        run_action(
            &mut session,
            &Action::SetRingBand {
                panel: panel_id,
                segment,
                material: testkit::sample_edge_material_id(),
                included_in_size: true,
            },
        )
        .expect("band the ring segment");

        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(listed_band_sources(panel), vec![SegmentSource::Ring(segment)]);
        assert_eq!(available_band_segments(panel).len(), 3);
        assert!(!available_band_segments(panel).contains(&SegmentSource::Ring(segment)));
        assert_eq!(panel.ring_banding_at(segment).map(|band| band.included_in_size()), Some(true));

        session.undo().expect("undo");
        assert!(session.project().panel(panel_id).expect("panel").ring_banding_at(segment).is_none());
    }

    #[test]
    fn ring_band_clear_dispatches_through_the_engine() {
        let (mut session, panel_id) = contour_session();
        let segment = session
            .project()
            .panel(panel_id)
            .expect("panel")
            .outline_contour()
            .expect("ring")
            .entries()
            .first()
            .expect("segment")
            .id();
        run_action(
            &mut session,
            &Action::SetRingBand {
                panel: panel_id,
                segment,
                material: testkit::sample_edge_material_id(),
                included_in_size: false,
            },
        )
        .expect("band the ring segment");
        run_action(&mut session, &Action::ClearRingBand { panel: panel_id, segment }).expect("clear the ring band");
        assert!(session.project().panel(panel_id).expect("panel").ring_banding_at(segment).is_none());
        assert!(
            available_band_segments(session.project().panel(panel_id).expect("panel"))
                .contains(&SegmentSource::Ring(segment))
        );
    }

    #[test]
    fn contour_shape_section_offers_no_corners_or_bows() {
        let (session, panel_id) = contour_session();
        let mut actions = Vec::new();
        let context = egui::Context::default();
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0))),
                ..Default::default()
            },
            |ui| {
                let panel = session.project().panel(panel_id).expect("panel");
                let card = PanelCard::default();
                let rules = NodeRules::of(session.project(), panel_id);
                let _ = card.show_shape(ui, panel_id, panel, ContourEntry::Ready, rules, &mut actions);
            },
        );
        output.textures_delta.clear();
        assert!(actions.is_empty(), "a contour panel must not offer corner or bow edits: {actions:?}");
    }

    #[test]
    fn corner_and_bow_actions_dispatch_through_the_engine() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let corner = RectCorner::TopRight.id();
        let edge = RectEdge::Top.id();

        run_action(
            &mut session,
            &Action::SetCorner {
                panel: panel_id,
                corner,
                feature: CornerFeatureKind::Radius { radius: Length::from_millimetres(25).expect("radius") },
            },
        )
        .expect("set corner");
        assert!(session.project().panel(panel_id).expect("panel").corner_feature(corner).is_some());

        run_action(
            &mut session,
            &Action::SetBow { panel: panel_id, edge, sagitta: Length::from_millimetres(12).expect("sagitta") },
        )
        .expect("set bow");
        assert!(session.project().panel(panel_id).expect("panel").edge_bow(edge).is_some());

        run_action(&mut session, &Action::ClearBow { panel: panel_id, edge }).expect("clear bow");
        assert!(session.project().panel(panel_id).expect("panel").edge_bow(edge).is_none());

        run_action(&mut session, &Action::ClearCorner { panel: panel_id, corner }).expect("clear corner");
        assert!(session.project().panel(panel_id).expect("panel").corner_feature(corner).is_none());
    }

    #[test]
    fn corner_band_actions_dispatch_through_the_engine() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let corner = RectCorner::BottomRight.id();

        run_action(
            &mut session,
            &Action::SetCorner {
                panel: panel_id,
                corner,
                feature: CornerFeatureKind::Chamfer {
                    incoming: Length::from_millimetres(12).expect("incoming"),
                    outgoing: Length::from_millimetres(8).expect("outgoing"),
                },
            },
        )
        .expect("set chamfer");
        run_action(
            &mut session,
            &Action::SetCornerBand {
                panel: panel_id,
                corner,
                material: testkit::sample_edge_material_id(),
                included_in_size: true,
            },
        )
        .expect("set corner band");
        assert!(session.project().panel(panel_id).expect("panel").corner_banding_at(corner).is_some());

        run_action(&mut session, &Action::ClearCornerBand { panel: panel_id, corner }).expect("clear corner band");
        assert!(session.project().panel(panel_id).expect("panel").corner_banding_at(corner).is_none());
    }

    #[test]
    fn band_actions_accept_a_shaped_panel() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let corner = RectCorner::BottomLeft.id();
        run_action(
            &mut session,
            &Action::SetCorner {
                panel: panel_id,
                corner,
                feature: CornerFeatureKind::Chamfer {
                    incoming: Length::from_millimetres(10).expect("incoming"),
                    outgoing: Length::from_millimetres(15).expect("outgoing"),
                },
            },
        )
        .expect("set chamfer");
        run_action(
            &mut session,
            &Action::SetBand {
                panel: panel_id,
                edge: RectEdge::Bottom.id(),
                material: testkit::sample_edge_material_id(),
                included_in_size: true,
            },
        )
        .expect("band shaped panel");
        assert!(
            session
                .project()
                .panel(panel_id)
                .expect("panel")
                .edge_banding()
                .iter()
                .any(|band| band.edge() == RectEdge::Bottom.id())
        );
    }

    #[test]
    fn an_end_trim_action_moves_its_side_through_the_engine() {
        // U124, ADR 0240: the card writes the end's own number, and the panel's size follows it.
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let before = session.project().panel(panel_id).expect("panel").nominal_size();
        let lap = Length::from_millimetres(-14).expect("a lap");
        run_action(&mut session, &Action::SetTrim { panel: panel_id, edge: RectEdge::Bottom.id(), trim: lap })
            .expect("the end is let out");
        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(panel.trims().get(RectEdge::Bottom.id()), lap, "the number is stored on the end");
        assert_eq!(panel.nominal_size(), before, "the frame — and so the origin — did not move");
        let geometry = panel.geometry_with_fallbacks().expect("the board resolves");
        assert_eq!(
            geometry.core_width(),
            before.width().checked_add(Length::from_millimetres(14).expect("a lap")).expect("a width"),
            "the material the number names grew by it"
        );
        assert_eq!(geometry.core_length(), before.length(), "the other pair is untouched");
    }

    #[test]
    fn the_card_draws_one_trim_field_per_end_and_refuses_a_ring() {
        // Four fields, one per nominal end, with the card's own edge words (ADR 0240).
        let context = egui::Context::default();
        crate::set_language(&context, crate::Lang::En);
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let texts = drawn_texts(&context, &mut session, panel_id);
        assert!(texts.iter().any(|text| text == Message::SectionEndTrims.text(crate::Lang::En)), "{texts:?}");
        for label in [Message::EdgeBottom, Message::EdgeRight, Message::EdgeTop, Message::EdgeLeft] {
            assert!(texts.iter().any(|text| text == label.text(crate::Lang::En)), "`{label:?}` is on the card");
        }

        // The card states what the numbers make of the board, beside the fields that make it (N31):
        // a 2 mm cut at one end and a 14 mm lap at the other leave a row that names the board's own
        // size, so the person reads one number instead of adding two up.
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let cut = Action::SetTrim { panel: panel_id, edge: RectEdge::Bottom.id(), trim: mm(2) };
        run_action(&mut session, &cut).expect("a cut end");
        let lap = Length::from_millimetres(-14).expect("a lap");
        let lapped = Action::SetTrim { panel: panel_id, edge: RectEdge::Top.id(), trim: lap };
        run_action(&mut session, &lapped).expect("a lap at the other end");
        let made = session.project().panel(panel_id).expect("panel").manufactured_size().expect("the board");
        assert_eq!(made.length(), Length::from_millimetres(700).expect("a length"), "the X pair is untouched");
        assert_eq!(made.width(), Length::from_millimetres(512).expect("a width"), "a cut and a lap make the board");
        let texts = drawn_texts(&context, &mut session, panel_id);
        assert!(!texts.iter().any(|text| text.contains("Made")), "the made row is gone: {texts:?}");

        // A ring stores a curve, not four nominal ends, and the card says so instead of drawing fields.
        let (mut session, ringed) = contour_session();
        let texts = drawn_texts(&context, &mut session, ringed);
        assert!(
            texts.iter().any(|text| text == Message::PanelTrimNotARectangle.text(crate::Lang::En)),
            "a ring is told why it has no ends: {texts:?}"
        );
    }

    #[test]
    fn bevel_actions_dispatch_through_the_engine() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let source = EdgeRef::Rect { edge: RectEdge::Bottom.id() };

        run_action(
            &mut session,
            &Action::SetBevel { panel: panel_id, source, angle: Degrees::from_millidegrees(30_000) },
        )
        .expect("set the bevel");
        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(panel.bevel_at(source).map(|bevel| bevel.angle()), Some(Degrees::from_millidegrees(30_000)));

        run_action(&mut session, &Action::ClearBevel { panel: panel_id, source }).expect("clear the bevel");
        assert!(session.project().panel(panel_id).expect("panel").bevels().is_empty());

        // A banded edge has no square face left, and the card shows the engine's sentence.
        run_action(
            &mut session,
            &Action::SetBand {
                panel: panel_id,
                edge: RectEdge::Bottom.id(),
                material: testkit::sample_edge_material_id(),
                included_in_size: false,
            },
        )
        .expect("band the bottom edge");
        let error = run_action(
            &mut session,
            &Action::SetBevel { panel: panel_id, source, angle: Degrees::from_millidegrees(30_000) },
        )
        .expect_err("a banded edge cannot be beveled");
        assert!(error.contains("banded"), "error was {error}");
    }

    #[test]
    fn the_bevel_rows_cover_straight_edges_only() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(
            bevel_sources(panel, crate::Lang::En).iter().map(|(source, _)| *source).collect::<Vec<_>>(),
            vec![
                EdgeRef::Rect { edge: RectEdge::Bottom.id() },
                EdgeRef::Rect { edge: RectEdge::Right.id() },
                EdgeRef::Rect { edge: RectEdge::Top.id() },
                EdgeRef::Rect { edge: RectEdge::Left.id() },
            ]
        );

        // A bow draws its edge as an arc, so that edge is not offered.
        run_action(
            &mut session,
            &Action::SetBow {
                panel: panel_id,
                edge: RectEdge::Right.id(),
                sagitta: Length::from_millimetres(6).expect("bow"),
            },
        )
        .expect("bow the right edge");
        let panel = session.project().panel(panel_id).expect("panel");
        assert!(
            !bevel_sources(panel, crate::Lang::En)
                .iter()
                .any(|(source, _)| *source == EdgeRef::Rect { edge: RectEdge::Right.id() })
        );
    }

    /// One frame of the card's bevel rows.
    fn bevel_frame(
        context: &mut egui::Context,
        session: &Session,
        panel_id: Id,
        events: Vec<egui::Event>,
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0))),
                events,
                ..Default::default()
            },
            |ui| {
                if let Some(panel) = session.project().panel(panel_id) {
                    PanelCard::default().show_bevels(ui, panel_id, panel, &mut actions);
                }
            },
        );
        output.textures_delta.clear();
        actions
    }

    #[test]
    fn typing_an_angle_writes_the_bevel_and_zero_clears_it() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let source = EdgeRef::Rect { edge: RectEdge::Bottom.id() };
        let mut context = egui::Context::default();

        bevel_frame(&mut context, &session, panel_id, Vec::new());
        bevel_frame(&mut context, &session, panel_id, vec![key_event(egui::Key::Tab)]);
        bevel_frame(&mut context, &session, panel_id, Vec::new());
        let typed = bevel_frame(&mut context, &session, panel_id, vec![egui::Event::Text("30".to_owned())]);
        assert!(typed.is_empty(), "typing must not dispatch before the edit ends");
        let mut actions = bevel_frame(&mut context, &session, panel_id, vec![key_event(egui::Key::Enter)]);
        actions.extend(bevel_frame(&mut context, &session, panel_id, Vec::new()));

        assert!(
            actions.iter().any(|action| matches!(
                action,
                Action::SetBevel { source: edited, angle, .. }
                    if *edited == source && *angle == Degrees::from_millidegrees(30_000)
            )),
            "typing 30 must write a 30 degree bevel on the bottom edge, got {actions:?}"
        );

        // The document now holds the bevel, so the card offers the value the document has.
        for action in &actions {
            run_action(&mut session, action).expect("apply the typed bevel");
        }
        assert!(session.project().panel(panel_id).expect("panel").bevel_at(source).is_some());

        // Typing zero on a set edge clears it, the same as the button does.
        bevel_frame(&mut context, &session, panel_id, Vec::new());
        bevel_frame(&mut context, &session, panel_id, vec![key_event(egui::Key::Tab)]);
        bevel_frame(&mut context, &session, panel_id, Vec::new());
        bevel_frame(&mut context, &session, panel_id, vec![egui::Event::Text("0".to_owned())]);
        let mut clearing = bevel_frame(&mut context, &session, panel_id, vec![key_event(egui::Key::Enter)]);
        clearing.extend(bevel_frame(&mut context, &session, panel_id, Vec::new()));
        assert!(
            clearing
                .iter()
                .any(|action| matches!(action, Action::ClearBevel { source: edited, .. } if *edited == source)),
            "typing 0 must clear the bevel, got {clearing:?}"
        );
    }

    #[test]
    fn corner_modes_start_from_existing_values_and_sane_defaults() {
        let default = default_feature_length();
        assert_eq!(
            corner_feature_for_mode(CornerMode::Radius, None),
            Some(CornerFeatureKind::Radius { radius: default })
        );
        assert_eq!(
            corner_feature_for_mode(CornerMode::Chamfer, None),
            Some(CornerFeatureKind::Chamfer { incoming: default, outgoing: default })
        );
        assert_eq!(corner_feature_for_mode(CornerMode::None, None), None);

        let existing = CornerFeature::new(
            RectCorner::BottomLeft.id(),
            CornerFeatureKind::Chamfer {
                incoming: Length::from_millimetres(8).expect("incoming"),
                outgoing: Length::from_millimetres(14).expect("outgoing"),
            },
        )
        .expect("feature");
        assert_eq!(corner_feature_for_mode(CornerMode::Chamfer, Some(existing)), Some(existing.feature()));
        assert_eq!(positive_length(0.0), None);
        assert_eq!(positive_length(-5.0), None);
        assert!(signed_length(-5.0).is_some());
    }

    fn shape_frame(
        context: &mut egui::Context,
        session: &Session,
        panel_id: Id,
        events: Vec<egui::Event>,
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0))),
                events,
                ..Default::default()
            },
            |ui| {
                if let Some(panel) = session.project().panel(panel_id) {
                    let card = PanelCard::default();
                    card.show_outline(ui, panel_id, panel, &mut actions);
                    card.show_bowed_edges(ui, panel_id, panel, &mut actions);
                }
            },
        );
        output.textures_delta.clear();
        actions
    }

    fn key_event(key: egui::Key) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    fn mm(millimetres: i64) -> Length {
        Length::from_millimetres(millimetres).expect("millimetres")
    }

    fn first_corner() -> VertexId {
        RectCorner::ALL.first().copied().expect("first corner").id()
    }

    /// Shapes every corner the same way, types `text` into one of the first corner's number
    /// fields and ends the edit with `ending`.
    ///
    /// Focus moves with Tab: the first press takes the corner mode combo, the following presses
    /// walk the number fields to its right. The typed text must survive until the edit ends, so
    /// typing is asserted to dispatch nothing on its own.
    fn typed_corner_field(
        feature: CornerFeatureKind,
        tabs: usize,
        text: &str,
        ending: Vec<egui::Event>,
    ) -> Vec<Action> {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        for corner in RectCorner::ALL {
            run_action(&mut session, &Action::SetCorner { panel: panel_id, corner: corner.id(), feature })
                .expect("shape corner");
        }

        let mut context = egui::Context::default();
        shape_frame(&mut context, &session, panel_id, Vec::new());
        for _ in 0..tabs {
            shape_frame(&mut context, &session, panel_id, vec![key_event(egui::Key::Tab)]);
        }
        shape_frame(&mut context, &session, panel_id, Vec::new());
        let typed = shape_frame(&mut context, &session, panel_id, vec![egui::Event::Text(text.to_owned())]);
        assert!(typed.is_empty(), "typing must not dispatch before the edit ends");
        let mut actions = shape_frame(&mut context, &session, panel_id, ending);
        // A focus change is processed at the end of the frame, so the commit can land in the next.
        actions.extend(shape_frame(&mut context, &session, panel_id, Vec::new()));
        actions
    }

    fn assert_corner_feature(actions: &[Action], expected: CornerFeatureKind) {
        let corner = first_corner();
        assert!(
            actions.iter().any(|action| matches!(
                action,
                Action::SetCorner { corner: edited, feature, .. } if *edited == corner && *feature == expected
            )),
            "expected {expected:?} on corner {corner:?}, got {actions:?}"
        );
    }

    #[test]
    fn a_typed_radius_commits_on_enter() {
        let actions = typed_corner_field(
            CornerFeatureKind::Radius { radius: mm(20) },
            2,
            "12",
            vec![key_event(egui::Key::Enter)],
        );
        assert_corner_feature(&actions, CornerFeatureKind::Radius { radius: mm(12) });
    }

    #[test]
    fn a_typed_radius_commits_when_the_field_is_left() {
        let actions =
            typed_corner_field(CornerFeatureKind::Radius { radius: mm(20) }, 2, "12", vec![key_event(egui::Key::Tab)]);
        assert_corner_feature(&actions, CornerFeatureKind::Radius { radius: mm(12) });
    }

    #[test]
    fn a_typed_bowed_edge_commits_on_enter() {
        let session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let mut context = egui::Context::default();
        shape_frame(&mut context, &session, panel_id, Vec::new());
        // The sample panel has no corner features, so four Tabs walk the corner menus and the
        // fifth reaches the first bowed edge.
        for _ in 0..5 {
            shape_frame(&mut context, &session, panel_id, vec![key_event(egui::Key::Tab)]);
        }
        shape_frame(&mut context, &session, panel_id, Vec::new());
        let typed = shape_frame(&mut context, &session, panel_id, vec![egui::Event::Text("7".to_owned())]);
        assert!(typed.is_empty(), "typing must not dispatch before the edit ends");
        let mut actions = shape_frame(&mut context, &session, panel_id, vec![key_event(egui::Key::Enter)]);
        actions.extend(shape_frame(&mut context, &session, panel_id, Vec::new()));

        let edge = RectEdge::Bottom.id();
        assert!(
            actions
                .iter()
                .any(|action| matches!(action, Action::SetBow { edge: edited, sagitta, .. } if *edited == edge && *sagitta == mm(7))),
            "typing 7 must commit a 7 mm bow on the bottom edge, got {actions:?}"
        );
    }

    #[test]
    fn a_typed_chamfer_side_commits_and_keeps_the_other_side() {
        let actions = typed_corner_field(
            CornerFeatureKind::Chamfer { incoming: mm(10), outgoing: mm(12) },
            3,
            "14",
            vec![key_event(egui::Key::Enter)],
        );
        assert_corner_feature(&actions, CornerFeatureKind::Chamfer { incoming: mm(10), outgoing: mm(14) });
    }

    /// Every text the frame drew, in draw order.
    fn drawn_texts(context: &egui::Context, session: &mut Session, panel: Id) -> Vec<String> {
        let mut texts = Vec::new();
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 1200.0))),
                ..Default::default()
            },
            |ui| {
                let mut card = PanelCard::default();
                let _ = card.show(ui, session, Some(panel), None, true);
            },
        );
        output.textures_delta.clear();
        use egui::epaint::Shape;
        fn walk(shape: &Shape, texts: &mut Vec<String>) {
            match shape {
                Shape::Text(text) => texts.push(text.galley.text().to_owned()),
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, texts);
                    }
                }
                _ => {}
            }
        }
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut texts);
        }
        texts
    }

    /// The sample shelf classed as `code`, with a session the card can draw.
    fn classed_panel_session(code: Option<&str>) -> (Session, Id) {
        use engine::{NodePropertySet, node_cmds::NODE_PROPERTY_SET_ID};
        use model::{PropertyValue, SYSTEM_CLASS};

        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel = Id::new(2).expect("panel id");
        if let Some(code) = code {
            let params = crate::command::json(&NodePropertySet {
                node: panel,
                key: SYSTEM_CLASS.to_owned(),
                value: PropertyValue::class(code.parse().expect("a class code")),
            })
            .expect("class parameters");
            session.dispatch(NODE_PROPERTY_SET_ID, &params).expect("assign the class");
        }
        (session, panel)
    }

    #[test]
    fn the_size_fields_follow_the_class_and_say_why_one_is_fixed() {
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);

        let (mut session, panel) = classed_panel_session(None);
        let free = drawn_texts(&context, &mut session, panel);
        assert!(!free.iter().any(|text| text.contains("fixes the width")), "a free class says nothing: {free:?}");
        assert!(!free.iter().any(|text| text.contains("fixes the size")), "a free class says nothing: {free:?}");
        assert!(
            !free.iter().any(|text| text.contains("does not allow edge banding")),
            "an unclassified panel still offers banding: {free:?}"
        );

        let (mut session, panel) = classed_panel_session(Some("20.01"));
        let worktop = drawn_texts(&context, &mut session, panel);
        assert!(
            worktop.iter().any(|text| text.contains("resizes by length only")),
            "a worktop's fixed width is named: {worktop:?}"
        );
        assert!(worktop.iter().any(|text| text == "Length") && worktop.iter().any(|text| text == "Width"));
        assert!(
            worktop.iter().any(|text| text.contains("does not allow edge banding")),
            "a worktop is linear stock and not banded: {worktop:?}"
        );

        let (mut session, panel) = classed_panel_session(Some("50.02.01"));
        let hinge = drawn_texts(&context, &mut session, panel);
        assert!(hinge.iter().any(|text| text.contains("fixes the size")), "a hinge's fixed size is named: {hinge:?}");
    }

    /// The record name the owner's report measured, and the longest a card must survive (X153).
    const LONG_MATERIAL_NAME: &str = "White melamine chipboard 18 mm";

    /// Every text `run` draws, with the rect it occupies, and the rect the draw used.
    ///
    /// A section's rows are told apart by where they stand, so a test that asks whether one moved
    /// needs the rects and not only the words.
    fn drawn_rows(
        context: &egui::Context,
        mut run: impl FnMut(&mut egui::Ui),
    ) -> (Vec<(String, egui::Rect)>, egui::Rect) {
        let mut used = egui::Rect::NOTHING;
        let mut output = context.run_ui(
            egui::RawInput {
                // Tall enough for the whole panel card with every section open, so a section at the
                // bottom of the card is measured rather than clipped away.
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(340.0, 2600.0))),
                ..Default::default()
            },
            |ui| {
                ui.set_max_width(300.0);
                run(ui);
                used = ui.min_rect();
            },
        );
        output.textures_delta.clear();
        use egui::epaint::Shape;
        fn walk(shape: &Shape, rows: &mut Vec<(String, egui::Rect)>) {
            match shape {
                Shape::Text(text) => {
                    rows.push((text.galley.text().to_owned(), egui::Rect::from_min_size(text.pos, text.galley.size())));
                }
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, rows);
                    }
                }
                _ => {}
            }
        }
        let mut rows = Vec::new();
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut rows);
        }
        (rows, used)
    }

    #[test]
    fn the_card_reads_the_sections_in_the_order_a_maker_reads_them() {
        // U150, the owner's report: the sections held the order the code grew them in — banding
        // under the shape, fasteners inside the machining block — and the end trims sat in
        // Dimensions although they move an end.
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel = Id::new(2).expect("panel id");
        let (rows, _) = drawn_rows(&context, |ui| {
            let mut card = PanelCard::default();
            let _ = card.show(ui, &mut session, Some(panel), None, true);
        });
        let headers =
            ["Dimensions", "Material", "Surface", "Banding", "Fasteners", "Shape", "Machining", "Diagnostics"];
        let mut drawn: Vec<&str> = Vec::new();
        // The material switch names its side with the same word as the header above it, so a header
        // is the first time its word is drawn.
        for (text, _) in &rows {
            if headers.contains(&text.as_str()) && !drawn.contains(&text.as_str()) {
                drawn.push(text.as_str());
            }
        }
        assert_eq!(drawn, headers.to_vec(), "the sections read in the maker's order: {rows:?}");

        let top = |text: &str| rows.iter().find(|(drawn, _)| drawn == text).map(|(_, rect)| rect.top());
        let shape = top("Shape").expect("the shape header");
        let outline = top("Outline").expect("the outline caption");
        let trims = top("End trims").expect("the trims caption");
        let bows = top("End bows").expect("the bows caption");
        assert!(shape < outline && outline < trims, "the trims follow the outline: {shape} {outline} {trims}");
        assert!(trims < bows, "and stand before the bows: {trims} {bows}");
        let ends = ["Bottom", "Right", "Top", "Left"];
        let drawn_trims = rows
            .iter()
            .filter(|(text, rect)| ends.contains(&text.as_str()) && rect.top() > trims && rect.top() < bows)
            .count();
        assert_eq!(drawn_trims, 4, "one signed number per end, inside the shape: {rows:?}");

        // The fasteners section moved out of the machining block and still offers its action.
        assert!(top("Add a fastener line").is_some(), "the fasteners section draws its row: {rows:?}");
    }

    #[test]
    fn the_material_section_does_not_widen_the_card_on_either_side() {
        // D8, the owner's reports (X153, U148): switching «Материал» for «Толщина» must move neither
        // an edge nor a row, and a record's own name must not widen the card. Both are measured with
        // the long record name the fixture's «Chipboard» hid, at the inspector's 300 pt column.
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut session =
            Session::with_directory(testkit::sample_project(), testkit::sample_catalog_named(LONG_MATERIAL_NAME));
        let panel = Id::new(2).expect("panel id");
        let mut card_widths = Vec::new();
        let mut section_widths = Vec::new();
        let mut tops = Vec::new();
        for with_material in [false, true] {
            if with_material {
                let request = PanelMaterialSet { panel, material: testkit::sample_material_id() };
                session
                    .dispatch(MATERIAL_SET_ID, &crate::command::json(&request).expect("parameters"))
                    .expect("the record lands");
            }
            let mut width = 0.0;
            let output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(340.0, 1600.0))),
                    ..Default::default()
                },
                |ui| {
                    ui.set_max_width(300.0);
                    let mut card = PanelCard::default();
                    let _ = card.show(ui, &mut session, Some(panel), None, true);
                    width = ui.min_rect().width();
                },
            );
            output.drop_without_applying_deltas();
            card_widths.push(width);

            // The section's own body at the same column: its rows, the rect they use, and where each
            // row stands are what a flip of the switch must leave where they were.
            let fresh = session.edit_scope();
            let current = session.project().panel(panel).expect("the panel is in the document");
            let effective = session
                .panel_geometry(panel)
                .map_or_else(|_| current.last_known_thickness(), |geometry| geometry.thickness());
            let mut state = MaterialDraft::read(current);
            let mut errors = Vec::new();
            let mut actions = Vec::new();
            let (rows, used) = drawn_rows(&context, |ui| {
                let board = MaterialView { session: &session, panel: current, effective };
                show_material(ui, board, &mut state, fresh, &mut errors, &mut actions);
            });
            assert!(actions.is_empty(), "drawing the section dispatches nothing: {actions:?}");
            let row = |text: &str| rows.iter().find(|(drawn, _)| drawn == text).map(|(_, rect)| *rect);
            // The switch names the side, so each side's own row carries no label: the record's name,
            // or the placeholder of the board an empty name builds, starts at the column's edge.
            let board_row = if with_material { row(LONG_MATERIAL_NAME) } else { row("Plain 18 mm board") };
            let board_row = board_row.unwrap_or_else(|| panic!("the board row is drawn: {rows:?}"));
            assert!(
                board_row.left() - used.left() < 20.0,
                "the board row fills the column instead of starting after a label: {board_row:?} {rows:?}"
            );
            assert!(!rows.iter().any(|(drawn, _)| drawn == "Name"), "the name row has no label: {rows:?}");
            if with_material {
                let labels = rows.iter().filter(|(drawn, _)| drawn == "Material").count();
                assert_eq!(labels, 1, "the material side names itself only in the switch: {rows:?}");
            }
            // The thickness row is the lowest row both sides name: the switch above it says the same
            // word, so the row is the last one drawn with it, and it stands at one y on both sides.
            let thickness = rows
                .iter()
                .rev()
                .find(|(drawn, _)| drawn == "Thickness")
                .map(|(_, rect)| *rect)
                .unwrap_or_else(|| panic!("the thickness row is drawn: {rows:?}"));
            assert!(thickness.top() > board_row.top(), "the thickness row follows the board row: {rows:?}");
            tops.push(thickness.top());
            section_widths.push(used.width());
        }
        assert!(
            card_widths.iter().all(|width| *width <= 300.5),
            "no row grows the card past the column: {card_widths:?}"
        );
        assert_eq!(card_widths[0], card_widths[1], "the two sides draw the same width: {card_widths:?}");
        assert!(
            section_widths.iter().all(|width| *width <= 300.5),
            "the section stays inside the column on both sides: {section_widths:?}"
        );
        assert_eq!(section_widths[0], section_widths[1], "the two sides draw the same width: {section_widths:?}");
        // The picker's button is 0.4 pt taller than a text field at this style, so the two sides land
        // inside a point of each other; a row lost or gained costs 22.
        assert!((tops[0] - tops[1]).abs() < 1.0, "the thickness row stands at one y: {tops:?}");
    }

    #[test]
    fn the_material_section_draws_the_record_name_once() {
        // The picker already shows the record, so the section no longer prints its name a second time
        // under it: one fact, one row (X153, the owner's report).
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut session =
            Session::with_directory(testkit::sample_project(), testkit::sample_catalog_named(LONG_MATERIAL_NAME));
        let panel = Id::new(2).expect("panel id");
        let request = PanelMaterialSet { panel, material: testkit::sample_material_id() };
        session
            .dispatch(MATERIAL_SET_ID, &crate::command::json(&request).expect("parameters"))
            .expect("the record lands");
        let texts = drawn_texts(&context, &mut session, panel);
        let drawn = texts.iter().filter(|text| *text == LONG_MATERIAL_NAME).count();
        assert_eq!(drawn, 1, "the record's name is the picker's, drawn once: {texts:?}");
    }

    #[test]
    fn the_material_section_opens_on_the_side_the_document_states() {
        // D8, U148: the switch is not a stored mode — a panel with no record opens on «Толщина» with
        // the board's sentence as its placeholder, a panel cut from a record opens on «Материал» with
        // that record's name and thickness, and the two sides draw different rows.
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel = Id::new(2).expect("panel id");

        let typed = drawn_texts(&context, &mut session, panel);
        assert!(typed.iter().any(|text| text == "Material"), "the side that names a record is there");
        assert!(typed.iter().any(|text| text == "Thickness"), "and the side that types one");
        assert!(
            typed.iter().any(|text| text == "Plain 18 mm board"),
            "the name field offers the board an empty name builds: {typed:?}"
        );
        assert!(
            !typed.iter().any(|text| text == "Chipboard"),
            "a board by thickness draws no record row at all: {typed:?}"
        );
        // An unnamed board stays unnamed: the sentence is a placeholder, not the property.
        let name = session.project().panel(panel).and_then(|panel| panel.material_name()).unwrap_or_default();
        assert!(name.is_empty(), "the placeholder writes nothing: {name:?}");

        let request = PanelMaterialSet { panel, material: testkit::sample_material_id() };
        session
            .dispatch(MATERIAL_SET_ID, &crate::command::json(&request).expect("parameters"))
            .expect("the record lands");
        let recorded = drawn_texts(&context, &mut session, panel);
        assert!(recorded.iter().any(|text| text == "Chipboard"), "the record's name is the row: {recorded:?}");
        assert!(recorded.iter().any(|text| text == "18 mm"), "and its thickness is read out: {recorded:?}");
        assert!(
            !recorded.iter().any(|text| text == "Plain 18 mm board"),
            "the name is the record's, not a field: {recorded:?}"
        );
    }

    #[test]
    fn a_typed_name_and_number_come_back_in_one_undo() {
        // U148: the name row writes the board's name and number in one command, so one undo puts the
        // board the card showed before it back.
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel = Id::new(2).expect("panel id");
        let before = session
            .project()
            .panel(panel)
            .map(|panel| (panel.material_name().map(str::to_owned), panel.last_known_thickness()))
            .expect("the panel is in the document");
        run_action(
            &mut session,
            &Action::SetThickness {
                panel,
                thickness: Length::from_micrometres(15_800),
                name: "Birch".to_owned(),
                scope: None,
            },
        )
        .expect("the thickness and the name land as one write");
        session.undo().expect("one undo takes the whole write back");
        let after = session
            .project()
            .panel(panel)
            .map(|panel| (panel.material_name().map(str::to_owned), panel.last_known_thickness()))
            .expect("the panel is in the document");
        assert_eq!(after, before, "the name and the number come back together");
    }

    #[test]
    fn a_typed_name_and_thickness_are_the_board_the_card_shows() {
        // The command is the card's only write: it displaces the record, stores the name and the
        // number together, and the card reads the side from the document again.
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel = Id::new(2).expect("panel id");
        run_action(
            &mut session,
            &Action::SetThickness {
                panel,
                thickness: Length::from_micrometres(15_800),
                name: "Birch".to_owned(),
                scope: None,
            },
        )
        .expect("the thickness and the name land as one write");
        let texts = drawn_texts(&context, &mut session, panel);
        assert!(texts.iter().any(|text| text == "Birch"), "the board's own name is the row: {texts:?}");
        assert!(texts.iter().any(|text| text == "15.8"), "and its number is the field: {texts:?}");
        assert!(texts.iter().any(|text| text == "Material") && texts.iter().any(|text| text == "Thickness"));
    }
}
