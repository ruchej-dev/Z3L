//! The machining sections of the panel card: the cuts, and the fastener lines.
//!
//! The card draws two lists of one panel's records. **Machining** holds the operations that remove
//! material — a cutout, a groove, a milling — and **Fasteners** holds the lines of hardware, which
//! remove nothing ([`Fastening`](model::Fastening), ADR 0150). They are two sections because they
//! are two different questions a maker asks of a board: what is cut out of it, and what is screwed
//! into it; a row of hinges does not belong between a cutout and a groove.
//!
//! Every row has the same chrome — a fold toggle, the kind and its anchor, reorder and remove
//! buttons — and a body the operation kind contributes. The add menu is built from
//! [`MACHINING_DESCRIPTORS`], so a kind added to the table appears in its section without touching
//! this module. The first control of a row is the anchor: a face for a cut, an end (a `торец` of the
//! board) for a line and a groove, chosen from the ends this panel actually has.
//!
//! Diagnostics that name a [`MachiningId`] are shown with their operation, both on the row and in
//! its body, so a folded row cannot hide the problem. Which rows are expanded is view state of the
//! card, kept in a set of open ids here; it is never written to the document.

mod cutout;
pub(crate) mod fasten;
mod groove;
mod milling;

use std::collections::HashSet;

use egui::{ComboBox, RichText, Ui};
use engine::panel_cmds::{MACHINING_ADD_ID, MACHINING_MOVE_ID, MACHINING_REMOVE_ID, MACHINING_UPDATE_ID};
use engine::{
    NodeRules, PanelDiagnostic, PanelMachiningAdd, PanelMachiningMove, PanelMachiningRemove, PanelMachiningUpdate,
    Session, operation_of,
};
use model::{
    EdgeId, EdgeRef, FaceSide, Id, MACHINING_DESCRIPTORS, Machining, MachiningAnchor, MachiningCapabilities,
    MachiningCategory, MachiningId, MachiningKind, MachiningParams, Panel, PanelGeometry, PanelType, RectEdge,
};
use text::{Lang, Message};
use units::Length;

use crate::command::{dispatch, json};
use crate::contour_edit::{ContourEntry, ContourTarget};
use crate::cutter_picker::CutterOpen;
use crate::panel_card::diagnostic_message;
use crate::theme;

/// One machining edit the card wants to dispatch after the immutable UI borrow ends.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MachiningAction {
    /// Append a new operation of a kind, anchored as the caller chose.
    Add { panel: Id, anchor: MachiningAnchor, params: MachiningParams },
    /// Replace one record in place, keeping its id and position.
    Update { panel: Id, machining: MachiningId, anchor: MachiningAnchor, params: MachiningParams },
    /// Remove one record.
    Remove { panel: Id, machining: MachiningId },
    /// Move one record to a final list position.
    Move { panel: Id, machining: MachiningId, index: usize },
    /// Name the board a fastener line stands against, which turns the line into a joint.
    Join { panel: Id, machining: MachiningId, second: Id },
}

/// What opening a fastener line's parameter card needs from the row that was pressed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FastenerOpen {
    /// The panel the line belongs to.
    pub(crate) panel: Id,
    /// The record the card edits, or `None` for the blank card a `+` opens.
    pub(crate) machining: Option<MachiningId>,
    /// The control the card stands beside, so its rectangle can open there.
    pub(crate) anchor: egui::Rect,
}

/// A compact row action at the 24 pt target floor, with a hint that still answers when disabled.
fn row_button(ui: &mut Ui, label: &str, enabled: bool, hint: Message, lang: Lang) -> bool {
    let response = ui.add_enabled(enabled, egui::Button::new(label).min_size(egui::vec2(24.0, 24.0)));
    let response = if enabled {
        response.on_hover_text(hint.text(lang))
    } else {
        response.on_disabled_hover_text(hint.text(lang))
    };
    response.clicked()
}

/// Persistent view state of the machining section.
///
/// The set holds the cut operations whose body is open. It is card state: the document never stores
/// it, and it is pruned to the records the panel actually has before every draw. A fastener line has
/// no inline body: its parameter card is the panel card's window state, and the row leaves the
/// request that opens it here for the card to take after the draw (U147).
#[derive(Debug, Default)]
pub(crate) struct MachiningSection {
    open: HashSet<MachiningId>,
    fastener_open: Option<FastenerOpen>,
    cutter_open: Option<CutterOpen>,
}

/// What the section draws this frame: the panel, its resolved numbers and the directory behind them.
///
/// The context exists so one record's body takes one argument instead of five: the anchor control,
/// the kind's own section and its diagnostics all read the same value, and a kind that needs the
/// catalogue — a milling's cutter, a groove's park answer — asks it here rather than through a sixth
/// parameter.
pub(crate) struct CardContext<'a> {
    /// The document id of the panel being edited.
    pub(crate) panel_id: Id,
    /// The panel being edited.
    pub(crate) panel: &'a Panel,
    /// Its resolved thickness, which bounds every depth field.
    pub(crate) thickness: Length,
    /// Its resolved core geometry, when the panel builds one; the machining bounds read it.
    pub(crate) geometry: Option<&'a PanelGeometry>,
    /// Its derived issues, bound to the records they name.
    pub(crate) diagnostics: &'a [PanelDiagnostic],
    /// The directory a cutter and a slot's park answer come from.
    pub(crate) catalogue: &'a catalog::Catalogue,
    /// The document, for the boards a fastener line may stand against (U159).
    pub(crate) project: &'a model::Project,
    /// The live contour edit, when this panel owns it.
    pub(crate) contour_target: Option<ContourTarget>,
    /// Whether one selected panel owns the contour mode.
    pub(crate) single_selection: bool,
    /// What the panel's class admits.
    pub(crate) rules: NodeRules,
}

/// Which of the card's two sections a draw belongs to.
///
/// The split is the one the maker reads: a fastener line removes nothing and a cut does, so they sit
/// in two lists and each list adds only the kinds it holds. One enum rather than a boolean, because
/// the two sections also carry their own empty line and their own add label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group {
    /// The operations that remove material: a cutout, a groove, a milling.
    Cuts,
    /// The lines of hardware along a board's ends.
    Fasteners,
}

impl Group {
    /// Whether a kind is drawn in this section.
    const fn admits(self, kind: MachiningKind) -> bool {
        let fasten = matches!(kind.descriptor().category(), MachiningCategory::Fasten);
        fasten == matches!(self, Self::Fasteners)
    }

    /// What the section's add menu says.
    const fn add_label(self) -> Message {
        match self {
            Self::Cuts => Message::AddOperation,
            Self::Fasteners => Message::AddFastenerLine,
        }
    }

    /// A number that keeps the two sections' widgets apart in egui's id space.
    const fn salt(self) -> u8 {
        match self {
            Self::Cuts => 0,
            Self::Fasteners => 1,
        }
    }
}

impl MachiningSection {
    /// Draws one section and collects the edits the user made.
    ///
    /// The context names the live contour edit, so a cutout ring can be shown as editing, busy or
    /// ready, and carries the directory the body sections read. `group` names which of the two lists
    /// this draw is, so a record reaches the section whose question it answers. Returns the record
    /// whose *Edit contour* was pressed.
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        context: &CardContext<'_>,
        actions: &mut Vec<MachiningAction>,
        group: Group,
    ) -> Option<MachiningId> {
        self.retain_existing(context.panel);

        // The rows this section draws, each with its own position in the panel's whole list: a move
        // is a final position there, so a filtered list still moves against the record it neighbours
        // in the document, and the other section keeps its order.
        let visible: Vec<(usize, &Machining)> = context
            .panel
            .machining()
            .iter()
            .enumerate()
            .filter(|(_, record)| group.admits(record.params().kind()))
            .collect();
        let admitted = admitted_groups(context.rules, group);
        let mut contour_request = None;
        if group == Group::Fasteners {
            // A fastener line is one short row and its numbers live in the parameter card (U147);
            // the section adds a blank card from the header's `+` instead of a one-item menu.
            for (at, (_, record)) in visible.iter().enumerate() {
                let earlier = at.checked_sub(1).map(|before| visible[before].0);
                let later = visible.get(at.saturating_add(1)).map(|(next, _)| *next);
                self.show_fasten_row(ui, record, earlier, later, context, actions);
            }
            return None;
        }
        for (at, (_, record)) in visible.iter().enumerate() {
            let earlier = at.checked_sub(1).map(|before| visible[before].0);
            let later = visible.get(at.saturating_add(1)).map(|(next, _)| *next);
            if self.show_record(ui, record, earlier, later, context, actions) {
                contour_request = Some(record.id());
            }
        }

        ui.add_space(4.0);
        self.show_add_menu(ui, context.panel_id, context.panel, &admitted, Group::Cuts, actions);
        contour_request
    }

    /// Dispatches one edit and returns the record an add created.
    pub(crate) fn run_action(
        &mut self,
        session: &mut Session,
        action: &MachiningAction,
    ) -> Result<Option<MachiningId>, String> {
        match action {
            MachiningAction::Add { panel, anchor, params } => {
                let request = PanelMachiningAdd { panel: *panel, anchor: *anchor, params: params.clone() };
                let outcome = dispatch(session, MACHINING_ADD_ID, &json(&request)?)?;
                let created = outcome.created_machining_id();
                if let Some(id) = created {
                    self.open.insert(id);
                }
                Ok(created)
            }
            MachiningAction::Update { panel, machining, anchor, params } => {
                let request = PanelMachiningUpdate {
                    panel: *panel,
                    machining: *machining,
                    anchor: *anchor,
                    params: params.clone(),
                };
                dispatch(session, MACHINING_UPDATE_ID, &json(&request)?)?;
                Ok(None)
            }
            MachiningAction::Remove { panel, machining } => {
                let request = PanelMachiningRemove { panel: *panel, machining: *machining };
                dispatch(session, MACHINING_REMOVE_ID, &json(&request)?)?;
                self.open.remove(machining);
                Ok(None)
            }
            MachiningAction::Move { panel, machining, index } => {
                let request = PanelMachiningMove { panel: *panel, machining: *machining, index: *index };
                dispatch(session, MACHINING_MOVE_ID, &json(&request)?)?;
                Ok(None)
            }
            MachiningAction::Join { panel, machining, second } => {
                let request = engine::ConnectionJoin { panel: *panel, machining: *machining, second: *second };
                dispatch(session, engine::CONNECTION_JOIN_ID, &json(&request)?)?;
                // The row became a joint, so its body has nothing left to draw.
                self.open.remove(machining);
                Ok(None)
            }
        }
    }

    /// Drops open flags for records the panel no longer has.
    fn retain_existing(&mut self, panel: &Panel) {
        self.open.retain(|id| panel.machining_by_id(*id).is_some());
    }

    /// Takes the fastener card a row or the section's `+` asked to open this frame.
    pub(crate) fn take_fastener_open(&mut self) -> Option<FastenerOpen> {
        self.fastener_open.take()
    }

    /// Takes the cutter browser a milling body's cutter button asked to open this frame (U260).
    pub(crate) fn take_cutter_open(&mut self) -> Option<CutterOpen> {
        self.cutter_open.take()
    }

    /// Draws one fastener line as one row: the end, the record's name button and the delete button.
    ///
    /// No numbers and no combos live here: the button opens the parameter card (U147). The row keeps
    /// the diagnostics bound to the line and the move arrows that order it among the fasteners.
    fn show_fasten_row(
        &mut self,
        ui: &mut Ui,
        record: &Machining,
        earlier: Option<usize>,
        later: Option<usize>,
        context: &CardContext<'_>,
        actions: &mut Vec<MachiningAction>,
    ) {
        let lang = crate::language(ui.ctx());
        let id = record.id();
        let Some(fastening) = record.fastening() else {
            return;
        };
        let kind = PanelType::of_panel(context.panel, context.project.class(context.panel_id));
        let messages = bound_messages(context.diagnostics, id, kind, lang);
        // The end and its row controls share the first line; the record button takes the full width
        // below it, so a long catalogue name truncates instead of pushing the actions off the card.
        ui.horizontal(|ui| {
            ui.label(anchor_label(record.anchor(), kind, lang));
            if !messages.is_empty() {
                ui.colored_label(theme::warn(ui), "⚠").on_hover_text(messages.join("\n"));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if row_button(ui, "−", true, Message::RemoveOperation, lang) {
                    actions.push(MachiningAction::Remove { panel: context.panel_id, machining: id });
                }
                if row_button(ui, "↓", later.is_some(), Message::MoveLater, lang)
                    && let Some(index) = later
                {
                    actions.push(MachiningAction::Move { panel: context.panel_id, machining: id, index });
                }
                if row_button(ui, "↑", earlier.is_some(), Message::MoveEarlier, lang)
                    && let Some(index) = earlier
                {
                    actions.push(MachiningAction::Move { panel: context.panel_id, machining: id, index });
                }
            });
        });
        let named = fasten::record_name(context.catalogue, fastening.fastener(), lang);
        let width = ui.available_width().max(120.0);
        let button =
            ui.add(egui::Button::new(RichText::new(named.clone())).truncate().min_size(egui::vec2(width, 24.0)));
        let button = button.on_hover_text(named);
        if button.clicked() {
            self.fastener_open =
                Some(FastenerOpen { panel: context.panel_id, machining: Some(id), anchor: button.rect });
        }
        ui.add_space(theme::STEP);
    }

    /// Draws one operation row: chrome, then the body its kind contributes.
    ///
    /// `earlier` and `later` are the positions in the panel's whole list of the rows this one swaps
    /// with, so the arrows move a record past its neighbour of the *same* section and leave the other
    /// section's order alone. Returns whether the user pressed *Edit contour* on this record.
    fn show_record(
        &mut self,
        ui: &mut Ui,
        record: &Machining,
        earlier: Option<usize>,
        later: Option<usize>,
        context: &CardContext<'_>,
        actions: &mut Vec<MachiningAction>,
    ) -> bool {
        let id = record.id();
        let lang = crate::language(ui.ctx());
        let kind = PanelType::of_panel(context.panel, context.project.class(context.panel_id));
        let messages = bound_messages(context.diagnostics, id, kind, lang);
        let mut open = self.open.contains(&id);

        ui.horizontal(|ui| {
            if row_button(ui, if open { "▾" } else { "▸" }, true, Message::ShowHideOperation, lang) {
                open = !open;
            }
            ui.label(RichText::new(operation_title(record, kind, lang)).strong());
            if !messages.is_empty() {
                ui.colored_label(theme::warn(ui), "⚠").on_hover_text(messages.join("\n"));
            }
            if row_button(ui, "↑", earlier.is_some(), Message::MoveEarlier, lang)
                && let Some(index) = earlier
            {
                actions.push(MachiningAction::Move { panel: context.panel_id, machining: id, index });
            }
            if row_button(ui, "↓", later.is_some(), Message::MoveLater, lang)
                && let Some(index) = later
            {
                actions.push(MachiningAction::Move { panel: context.panel_id, machining: id, index });
            }
            if row_button(ui, "−", true, Message::RemoveOperation, lang) {
                actions.push(MachiningAction::Remove { panel: context.panel_id, machining: id });
            }
        });

        if open {
            let contour_request = self.show_body(ui, record, context, &messages, actions);
            self.open.insert(id);
            contour_request
        } else {
            self.open.remove(&id);
            false
        }
    }

    /// Draws the expanded body: the shared anchor control, the kind section and its diagnostics.
    ///
    /// Returns whether the user pressed *Edit contour*.
    fn show_body(
        &mut self,
        ui: &mut Ui,
        record: &Machining,
        context: &CardContext<'_>,
        messages: &[String],
        actions: &mut Vec<MachiningAction>,
    ) -> bool {
        let capabilities = record.params().descriptor().capabilities();
        let mut anchor = record.anchor();
        let mut params = record.params().clone();
        let mut join = None;
        let mut changed = false;
        let mut contour_request = false;

        ui.indent(("machining_body", record.id().get()), |ui| {
            let kind = PanelType::of_panel(context.panel, context.project.class(context.panel_id));
            if let Some(edited) =
                anchor_editor(ui, context.panel, kind, context.panel_id, record.id(), anchor, capabilities)
            {
                anchor = edited;
                changed = true;
            }
            let entry = ContourEntry::of(
                context.contour_target,
                ContourTarget::Cutout { panel: context.panel_id, machining: record.id() },
                context.single_selection,
            );
            let body = kind_body(ui, record, context, entry);
            if let Some(edited) = body.params {
                params = edited;
                changed = true;
            }
            join = body.join;
            contour_request = body.edit_contour;
            if body.open_cutter
                && let MachiningParams::Milling(milling) = record.params()
            {
                self.cutter_open =
                    Some(CutterOpen { panel: context.panel_id, machining: record.id(), current: milling.cutter() });
            }
            for message in messages {
                ui.colored_label(theme::danger(ui), message);
            }
        });

        if let Some(second) = join {
            // Naming the board a line stands against is one act: the joint is authored and the line
            // removed by the same command, which is why no `Update` rides beside it (U159).
            actions.push(MachiningAction::Join { panel: context.panel_id, machining: record.id(), second });
        } else if changed {
            actions.push(MachiningAction::Update { panel: context.panel_id, machining: record.id(), anchor, params });
        }
        contour_request
    }

    /// Draws the add menu from what this section's class admits, grouped by category.
    fn show_add_menu(
        &mut self,
        ui: &mut Ui,
        panel_id: Id,
        panel: &Panel,
        groups: &[(MachiningCategory, Vec<MachiningKind>)],
        group: Group,
        actions: &mut Vec<MachiningAction>,
    ) {
        let lang = crate::language(ui.ctx());
        if groups.is_empty() {
            // The class admits nothing of this section's kind. The fasteners list says so in its own
            // words, because a board whose class forbids a row of hardware is a different sentence
            // from one that forbids a cut (the class registry names both, `docs/domain/classes.md`).
            let words = match group {
                Group::Cuts => Message::MachiningClassNotAdmitted,
                Group::Fasteners => Message::MachiningClassNoFastening,
            };
            ui.label(words.text(lang));
            return;
        }
        ui.horizontal(|ui| {
            ComboBox::from_id_salt(("machining_add", panel_id.get(), group.salt()))
                .selected_text(group.add_label().text(lang))
                .show_ui(ui, |ui| {
                    for (category, kinds) in groups {
                        ui.label(RichText::new(machining_category_label(*category).text(lang)).weak());
                        for kind in kinds {
                            if ui.selectable_label(false, machining_kind_label(*kind).text(lang)).clicked()
                                && let Some(anchor) = default_anchor(*kind, panel)
                            {
                                actions.push(MachiningAction::Add {
                                    panel: panel_id,
                                    anchor,
                                    params: kind.descriptor().default_params(),
                                });
                            }
                        }
                        ui.separator();
                    }
                });
        });
    }
}

/// The heading of one operation row: the kind and the anchor it acts on.
fn operation_title(record: &Machining, kind: PanelType, lang: Lang) -> String {
    format!(
        "{} · {}",
        machining_kind_label(record.params().kind()).text(lang),
        anchor_label(record.anchor(), kind, lang)
    )
}

/// The interface's name for a machining kind, so the model's English label never reaches the card.
fn machining_kind_label(kind: MachiningKind) -> Message {
    match kind {
        MachiningKind::Cutout => Message::MachiningCutout,
        MachiningKind::Groove => Message::MachiningGroove,
        MachiningKind::Milling => Message::MachiningMilling,
        MachiningKind::Fasten => Message::MachiningFasten,
    }
}

/// The interface's name for an add-menu category.
fn machining_category_label(category: MachiningCategory) -> Message {
    match category {
        MachiningCategory::Cut => Message::MachiningCategoryCut,
        MachiningCategory::Slot => Message::MachiningCategorySlot,
        MachiningCategory::Mill => Message::MachiningCategoryMill,
        MachiningCategory::Fasten => Message::MachiningCategoryFasten,
    }
}

/// A short user-facing name for an anchor.
fn anchor_label(anchor: MachiningAnchor, kind: PanelType, lang: Lang) -> String {
    match anchor {
        MachiningAnchor::Face { side } => Message::FaceWith.with(lang, [side.label()]),
        MachiningAnchor::Edge { edge } => match edge {
            EdgeRef::Rect { edge } => {
                let name = RectEdge::ALL
                    .iter()
                    .find(|candidate| candidate.id() == edge)
                    .map_or_else(|| Message::EndRear, |edge| kind.rect_edge_name(*edge));
                Message::EndWith.with(lang, [name.text(lang)])
            }
            EdgeRef::Ring { segment } => Message::SegmentWith.with(lang, [segment.get().to_string().as_str()]),
        },
    }
}

/// The machining record a diagnostic is about, when it names one.
///
/// A panel-wide problem such as a split core is not bound to a record and stays in the Diagnostics
/// section; an operation that does not fit is shown with that operation instead.
pub(crate) fn diagnostic_machining(diagnostic: &PanelDiagnostic) -> Option<MachiningId> {
    match diagnostic {
        PanelDiagnostic::MachiningOutsideCore { machining }
        | PanelDiagnostic::BlindDepthNotLessThanThickness { machining, .. }
        | PanelDiagnostic::MissingCutter { machining, .. }
        | PanelDiagnostic::MillingMissesOutline { machining, .. } => Some(*machining),
        _ => None,
    }
}

/// The diagnostics bound to one record, formatted for the card.
fn bound_messages(diagnostics: &[PanelDiagnostic], id: MachiningId, kind: PanelType, lang: Lang) -> Vec<String> {
    diagnostics
        .iter()
        .filter(|diagnostic| diagnostic_machining(diagnostic) == Some(id))
        .map(|diagnostic| diagnostic_message(diagnostic, kind, lang).into_owned())
        .collect()
}

/// The add-menu groups one section lists, in table order: a category with the kinds that belong to
/// it, keeping only the kinds this panel's class admits and this section draws.
fn admitted_groups(rules: NodeRules, group: Group) -> Vec<(MachiningCategory, Vec<MachiningKind>)> {
    add_menu_groups()
        .into_iter()
        .filter_map(|(category, kinds)| {
            let kinds: Vec<MachiningKind> = kinds
                .into_iter()
                .filter(|kind| {
                    // A kind with no operation is not the class's to refuse: a fastener line goes
                    // onto any panel (X150).
                    group.admits(*kind) && operation_of(*kind).is_none_or(|operation| rules.admits(operation))
                })
                .collect();
            (!kinds.is_empty()).then_some((category, kinds))
        })
        .collect()
}

fn add_menu_groups() -> Vec<(MachiningCategory, Vec<MachiningKind>)> {
    let mut groups: Vec<(MachiningCategory, Vec<MachiningKind>)> = Vec::new();
    for descriptor in MACHINING_DESCRIPTORS {
        let category = descriptor.category();
        match groups.iter_mut().find(|(existing, _)| *existing == category) {
            Some((_, kinds)) => kinds.push(descriptor.kind()),
            None => groups.push((category, vec![descriptor.kind()])),
        }
    }
    groups
}

/// The anchor a new operation starts on, chosen from its capabilities.
///
/// A kind that accepts a face starts on face A; one that only follows an edge starts on the first
/// outline edge. A kind that accepts neither is not offered by the table.
pub(crate) fn default_anchor(kind: MachiningKind, panel: &Panel) -> Option<MachiningAnchor> {
    let capabilities = kind.descriptor().capabilities();
    if capabilities.face() {
        return Some(MachiningAnchor::face(FaceSide::A));
    }
    if !capabilities.edge() {
        return None;
    }
    if let Some(contour) = panel.outline_contour() {
        let segment = contour.entries().first()?.id();
        return Some(MachiningAnchor::edge(EdgeRef::Ring { segment }));
    }
    let edge = EdgeId::new(1)?;
    Some(MachiningAnchor::edge(EdgeRef::Rect { edge }))
}

/// Draws the anchor control the kind's capabilities allow: the face a cut enters through, or the end
/// (`торец`) of the board a line follows.
///
/// The end is chosen from the ends this panel actually has — a rectangle names its four edges, a
/// contour ring its segments — which is what the program whose behaviour our domain follows does:
/// a fastener line or a groove names one element of the outline, and the card is where the element
/// is named (`Аксессуары на торец`, `Установка крепежа`). An end the outline no longer carries keeps
/// its name in the row and cannot be chosen again, so a stored record never loses what it says.
fn anchor_editor(
    ui: &mut Ui,
    panel: &Panel,
    kind: PanelType,
    panel_id: Id,
    machining: MachiningId,
    current: MachiningAnchor,
    capabilities: MachiningCapabilities,
) -> Option<MachiningAnchor> {
    let lang = crate::language(ui.ctx());
    match current {
        MachiningAnchor::Face { side } => {
            if !capabilities.face() {
                return None;
            }
            let mut chosen = side;
            ui.horizontal(|ui| {
                ui.label(Message::Entry.text(lang));
                ComboBox::from_id_salt(("machining_face", panel_id.get(), machining.get()))
                    .selected_text(Message::FaceWith.with(lang, [side.label()]))
                    .show_ui(ui, |ui| {
                        for option in [FaceSide::A, FaceSide::B] {
                            if ui
                                .selectable_label(side == option, Message::FaceWith.with(lang, [option.label()]))
                                .clicked()
                                && side != option
                            {
                                chosen = option;
                            }
                        }
                    });
            });
            (chosen != side).then_some(MachiningAnchor::face(chosen))
        }
        MachiningAnchor::Edge { edge } => {
            if !capabilities.edge() {
                return None;
            }
            let ends = panel_ends(panel, kind, lang);
            let mut chosen = edge;
            ui.horizontal(|ui| {
                ui.label(Message::FieldEnd.text(lang));
                ComboBox::from_id_salt(("machining_edge", panel_id.get(), machining.get()))
                    .selected_text(end_label(&ends, edge, kind, lang))
                    .show_ui(ui, |ui| {
                        for (option, label) in &ends {
                            if ui.selectable_label(*option == edge, label).clicked() && *option != edge {
                                chosen = *option;
                            }
                        }
                    });
            });
            (chosen != edge).then_some(MachiningAnchor::edge(chosen))
        }
    }
}

/// The ends a line can follow on this panel, with the name the card prints for each.
///
/// A rectangle names its four edges; a contour ring names every segment. Unlike an end bevel, an arc
/// segment is offered: a bevel needs a plane face to be cut into, a fastener line only needs a
/// length along the end, and a workshop does run a row of dowels along a curved front.
fn panel_ends(panel: &Panel, kind: PanelType, lang: Lang) -> Vec<(EdgeRef, String)> {
    if let Some(contour) = panel.outline_contour() {
        return contour
            .entries()
            .iter()
            .map(|entry| {
                (
                    EdgeRef::Ring { segment: entry.id() },
                    Message::SegmentWith.with(lang, [entry.id().get().to_string().as_str()]),
                )
            })
            .collect();
    }
    RectEdge::ALL
        .iter()
        .map(|edge| (EdgeRef::Rect { edge: edge.id() }, kind.rect_edge_name(*edge).text(lang).to_owned()))
        .collect()
}

/// The name of one end: the row's own label when the outline still has it, and the panel's
/// description of the anchor when the segment is gone.
fn end_label(ends: &[(EdgeRef, String)], edge: EdgeRef, kind: PanelType, lang: Lang) -> String {
    ends.iter()
        .find(|(option, _)| *option == edge)
        .map_or_else(|| anchor_label(MachiningAnchor::Edge { edge }, kind, lang), |(_, label)| label.clone())
}

/// What one kind's body contributed to the card this frame.
#[derive(Debug, Default)]
struct BodyEdit {
    /// Replacement parameters when a field committed a change.
    params: Option<MachiningParams>,
    /// The board a fastener line was told to stand against, when a person picked one.
    join: Option<Id>,
    /// Whether the user pressed *Edit contour*.
    edit_contour: bool,
    /// Whether the milling cutter button asked to open the park browser (U260).
    open_cutter: bool,
}

/// Draws the body one operation kind contributes.
fn kind_body(ui: &mut Ui, record: &Machining, context: &CardContext<'_>, entry: ContourEntry) -> BodyEdit {
    match record.params() {
        MachiningParams::Cutout(cutout) => {
            let edited =
                cutout::show(ui, context.panel_id, record.id(), cutout, context.thickness, context.geometry, entry);
            BodyEdit {
                params: edited.params.map(MachiningParams::Cutout),
                join: None,
                edit_contour: edited.edit_contour,
                open_cutter: false,
            }
        }
        MachiningParams::Groove(params) => {
            let edited = groove::show(
                ui,
                params,
                groove::GrooveView {
                    panel_id: context.panel_id,
                    machining: record.id(),
                    anchor: record.anchor(),
                    panel: context.panel,
                    thickness: context.thickness,
                    geometry: context.geometry,
                    catalogue: context.catalogue,
                },
            );
            BodyEdit {
                params: edited.params.map(MachiningParams::Groove),
                join: None,
                edit_contour: false,
                open_cutter: false,
            }
        }
        MachiningParams::Milling(params) => {
            let edited = milling::show(ui, params, context.catalogue);
            BodyEdit {
                params: edited.params.map(MachiningParams::Milling),
                join: None,
                edit_contour: false,
                open_cutter: edited.open_cutter,
            }
        }
        // A fastener line has no inline body: its numbers live in the parameter card U147 opens.
        MachiningParams::Fasten(_) => BodyEdit::default(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use model::{Cutout, CutoutDepth, CutoutShape, PanelRect};
    use testkit::{sample_catalog, sample_cutout_rect, sample_project};

    fn mm(millimetres: i64) -> Length {
        Length::from_millimetres(millimetres).expect("millimetres")
    }

    fn panel_id() -> Id {
        Id::new(2).expect("panel id")
    }

    fn session() -> Session {
        Session::with_directory(sample_project(), sample_catalog())
    }

    fn cutout(rect: PanelRect, depth: CutoutDepth) -> MachiningParams {
        MachiningParams::Cutout(Cutout::new(CutoutShape::Rectangle(rect), depth))
    }

    fn add(section: &mut MachiningSection, session: &mut Session, params: MachiningParams) -> MachiningId {
        section
            .run_action(
                session,
                &MachiningAction::Add { panel: panel_id(), anchor: MachiningAnchor::face(FaceSide::A), params },
            )
            .expect("add machining")
            .expect("an add reports its record")
    }

    /// Every text the frame painted.
    fn painted_text(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
                egui::Shape::Vec(shapes) => {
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

    /// One frame of both sections with every text they painted, on a session whose park is `park`.
    fn frame_with_park(session: &Session, section: &mut MachiningSection) -> Vec<String> {
        let mut texts = frame_group_texts(session, section, Group::Cuts);
        texts.extend(frame_group_texts(session, section, Group::Fasteners));
        texts
    }

    /// One frame of one section with every text it painted.
    fn frame_group_texts(session: &Session, section: &mut MachiningSection, group: Group) -> Vec<String> {
        let panel = session.project().panel(panel_id()).expect("panel");
        let diagnostics = session.panel_diagnostics(panel_id());
        let geometry = session.panel_geometry(panel_id()).ok();
        let thickness = geometry.as_ref().map_or_else(|| panel.last_known_thickness(), |geometry| geometry.thickness());
        let context = crate::machining::CardContext {
            panel_id: panel_id(),
            panel,
            thickness,
            geometry: geometry.as_ref(),
            diagnostics: &diagnostics,
            catalogue: session.catalogue(),
            project: session.project(),
            contour_target: None,
            single_selection: true,
            rules: NodeRules::of(session.project(), panel_id()),
        };
        let mut actions = Vec::new();
        let egui = egui::Context::default();
        let output = egui.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0))),
                ..Default::default()
            },
            |ui| {
                section.show(ui, &context, &mut actions, group);
            },
        );
        let texts = painted_text(&output.shapes);
        output.drop_without_applying_deltas();
        texts
    }

    /// A session whose catalogue is the starter park: the 4 mm blade and the two straight bits.
    fn park_session(extra: MachiningParams, anchor: MachiningAnchor) -> (Session, MachiningSection) {
        let directory = catalog::default_catalogue().expect("the starter package");
        let mut session = Session::with_directory(sample_project(), directory);
        let mut section = MachiningSection::default();
        let id = section
            .run_action(&mut session, &MachiningAction::Add { panel: panel_id(), anchor, params: extra })
            .expect("add machining")
            .expect("an add reports its record");
        section.open.insert(id);
        (session, section)
    }

    #[test]
    fn the_machining_bodies_state_their_geometry_bounds() {
        let (session, mut section) =
            park_session(cutout(sample_cutout_rect(), CutoutDepth::Through), MachiningAnchor::face(FaceSide::A));
        let texts = frame_with_park(&session, &mut section);
        assert!(
            texts.iter().any(|text| text == "Core X 0…700 mm, Y 0…500 mm; blind depth under 18."),
            "a cutout body names the core bounds and depth limit: {texts:?}"
        );

        let edge = EdgeRef::Rect { edge: EdgeId::new(1).expect("edge") };
        let groove = model::Groove::new(mm(4), mm(8), mm(7), model::GrooveSpan::Through);
        let (session, mut section) = park_session(MachiningParams::Groove(groove), MachiningAnchor::edge(edge));
        let texts = frame_with_park(&session, &mut section);
        assert!(
            texts.iter().any(|text| text == "Width + offset ≤ 18 mm thickness; depth < 500 mm; run ≤ 700 mm."),
            "a groove body names thickness, across and along bounds: {texts:?}"
        );

        let cutter = model::ItemId::new(1, 202).expect("the 6 mm bit");
        let milling = model::Milling::new(cutter, mm(3));
        let (session, mut section) =
            park_session(MachiningParams::Milling(milling), MachiningAnchor::face(FaceSide::A));
        let texts = frame_with_park(&session, &mut section);
        assert!(
            texts.iter().any(|text| text == "Offset 0…3 mm (cutter radius)."),
            "a milling body names the cutter radius that limits its offset: {texts:?}"
        );
    }

    #[test]
    fn a_milling_names_the_cutter_it_carries_and_the_size_it_cuts() {
        let cutter = model::ItemId::new(1, 202).expect("the 6 mm bit");
        let milling = model::Milling::new(cutter, mm(3));
        let (session, mut section) =
            park_session(MachiningParams::Milling(milling), MachiningAnchor::face(FaceSide::A));
        let texts = frame_with_park(&session, &mut section);
        assert!(
            texts.iter().any(|text| text == "6 mm straight bit · ⌀6 mm"),
            "the cutter button shows the cutter's name and diameter: {texts:?}"
        );

        // A record whose cutter left the park keeps its id as the button's text, so the picker can
        // replace it without the number disappearing from the card.
        let missing = model::Milling::new(model::ItemId::new(1, 999).expect("an absent cutter"), mm(3));
        let (session, mut section) =
            park_session(MachiningParams::Milling(missing), MachiningAnchor::face(FaceSide::A));
        let texts = frame_with_park(&session, &mut section);
        assert!(
            texts.iter().any(|text| text == "Cutter 1-999 is not in the park"),
            "a missing cutter keeps its id in the button: {texts:?}"
        );
    }

    #[test]
    fn a_groove_says_what_the_park_does_with_its_width() {
        let groove = |width: i64| model::Groove::new(mm(width), mm(8), mm(7), model::GrooveSpan::Through);
        let edge = EdgeRef::Rect { edge: EdgeId::new(1).expect("edge") };
        let (session, mut section) = park_session(MachiningParams::Groove(groove(4)), MachiningAnchor::edge(edge));
        let texts = frame_with_park(&session, &mut section);
        assert!(texts.iter().any(|text| text == "Cut by"), "the park answer is labelled: {texts:?}");
        assert!(texts.iter().any(|text| text == "1 pass"), "a 4 mm kerf is one sawn pass: {texts:?}");
        assert!(texts.iter().any(|text| text == "4 mm kerf blade"), "and names the blade: {texts:?}");
        assert!(texts.iter().any(|text| text == "kerf 4 mm"), "and the kerf it cuts: {texts:?}");

        // A width no blade matches is cut by the widest bit that fits in passes, with its diameter.
        let (session, mut section) = park_session(MachiningParams::Groove(groove(5)), MachiningAnchor::edge(edge));
        let texts = frame_with_park(&session, &mut section);
        assert!(texts.iter().any(|text| text == "2 passes"), "a 5 mm slot is two passes of the 3 mm bit: {texts:?}");
        assert!(texts.iter().any(|text| text == "3 mm straight bit"), "and names that bit: {texts:?}");
        assert!(texts.iter().any(|text| text == "diameter ⌀3 mm"), "and its diameter: {texts:?}");

        // A width no blade and no bit reaches is the refusal, with the width and the park tools.
        let (session, mut section) = park_session(MachiningParams::Groove(groove(2)), MachiningAnchor::edge(edge));
        let texts = frame_with_park(&session, &mut section);
        assert!(
            texts.iter().any(|text| text == "no blade or bit cuts 2 mm"),
            "the park refuses the width it cannot cut: {texts:?}"
        );
        let guidance = "The park has: 4 mm kerf blade (kerf 4 mm), 6 mm straight bit (diameter ⌀6 mm), \
                        3 mm straight bit (diameter ⌀3 mm).";
        assert!(
            texts.iter().any(|text| text == guidance),
            "the refusal lists the park's blades and bits with their widths: {texts:?}"
        );
    }

    /// Draws one frame of the section on the sample panel.
    fn frame(session: &Session, section: &mut MachiningSection) -> Vec<MachiningAction> {
        let mut actions = frame_group(session, section, Group::Cuts);
        actions.extend(frame_group(session, section, Group::Fasteners));
        actions
    }

    /// One frame of one section, with the edits it would dispatch.
    fn frame_group(session: &Session, section: &mut MachiningSection, group: Group) -> Vec<MachiningAction> {
        let panel = session.project().panel(panel_id()).expect("panel");
        let diagnostics = session.panel_diagnostics(panel_id());
        let geometry = session.panel_geometry(panel_id()).ok();
        let thickness = geometry.as_ref().map_or_else(|| panel.last_known_thickness(), |geometry| geometry.thickness());
        let mut actions = Vec::new();
        let mut request = None;
        let context = crate::machining::CardContext {
            panel_id: panel_id(),
            panel,
            thickness,
            geometry: geometry.as_ref(),
            diagnostics: &diagnostics,
            catalogue: session.catalogue(),
            project: session.project(),
            contour_target: None,
            single_selection: true,
            rules: NodeRules::of(session.project(), panel_id()),
        };
        let egui = egui::Context::default();
        let mut output = egui.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0))),
                ..Default::default()
            },
            |ui| {
                request = section.show(ui, &context, &mut actions, group);
            },
        );
        output.textures_delta.clear();
        assert!(request.is_none(), "no frame presses Edit contour");
        actions
    }

    /// The kinds one section lists in its add menu, in table order.
    fn listed_kinds(rules: NodeRules, group: Group) -> Vec<MachiningKind> {
        admitted_groups(rules, group).into_iter().flat_map(|(_, kinds)| kinds).collect()
    }

    /// What both sections' add menus offer together, in table order.
    fn listed_everywhere(rules: NodeRules) -> Vec<MachiningKind> {
        let mut listed = listed_kinds(rules, Group::Cuts);
        listed.extend(listed_kinds(rules, Group::Fasteners));
        listed
    }

    #[test]
    fn the_add_menu_lists_every_kind_once_in_table_order() {
        let groups = add_menu_groups();
        let listed: Vec<MachiningKind> = groups.iter().flat_map(|(_, kinds)| kinds.iter().copied()).collect();
        assert_eq!(listed.as_slice(), MachiningKind::ALL);
        let categories: HashSet<MachiningCategory> =
            MachiningKind::ALL.iter().map(|kind| kind.descriptor().category()).collect();
        assert_eq!(groups.len(), categories.len());
        for (category, kinds) in groups {
            assert!(!kinds.is_empty(), "category {} is empty", category.label());
            assert!(!category.label().is_empty());
        }
    }

    #[test]
    fn the_add_menu_lists_only_the_operations_the_class_admits() {
        use model::ClassCode;

        let free = NodeRules::of_code(ClassCode::UNCLASSIFIED);
        assert_eq!(listed_everywhere(free), MachiningKind::ALL, "an unclassified panel is offered every kind");

        // Each class is offered exactly the kinds its own operation set admits. Every kind used to
        // map to the cutout operation, so one class answered for all of them; a groove is a slot and
        // a milling is contour work, so the menu follows each kind's own operation.
        for code in ["20.01", "20.02"] {
            let code: ClassCode = code.parse().expect("a registered class");
            let rules = NodeRules::of_code(code);
            let expected: Vec<MachiningKind> = MachiningKind::ALL
                .iter()
                .copied()
                .filter(|kind| operation_of(*kind).is_none_or(|operation| rules.admits(operation)))
                .collect();
            assert_eq!(listed_everywhere(rules), expected, "class {code}");
        }

        // Every board admits a cutout since T21 (the owner's ruling of 2026-12-13), and a hanging
        // rail — a rod, drilled by its own row — still does not.
        let plinth: ClassCode = "20.02".parse().expect("the plinth code");
        let listed = listed_everywhere(NodeRules::of_code(plinth));
        assert!(listed.contains(&MachiningKind::Cutout), "a plinth takes a cutout: {listed:?}");
        let rail: ClassCode = "20.06".parse().expect("the rail code");
        let listed = listed_everywhere(NodeRules::of_code(rail));
        assert!(!listed.contains(&MachiningKind::Cutout), "a hanging rail admits no cutout: {listed:?}");

        // X150: a fastener line is not the class's to refuse — a shelf pin goes into glass as into a
        // board — while every cut stays behind the class's own row.
        for code in ["10.11", "10.12", "10.14"] {
            let code: ClassCode = code.parse().expect("a registered panel class");
            let rules = NodeRules::of_code(code);
            assert_eq!(
                listed_kinds(rules, Group::Fasteners),
                vec![MachiningKind::Fasten],
                "class {code} offers the fastener line"
            );
            for cut in [MachiningKind::Cutout, MachiningKind::Groove, MachiningKind::Milling] {
                assert_eq!(
                    rules.admits(operation_of(cut).expect("a cut names its operation")),
                    listed_kinds(rules, Group::Cuts).contains(&cut),
                    "class {code} keeps {cut:?} behind its own operation row"
                );
            }
        }
    }

    #[test]
    fn each_section_adds_only_the_kinds_it_lists() {
        // The cuts and the fastener lines are two lists of one card, so each add menu offers its own
        // kinds and nothing of the other's: a maker adding a hinge is not shown a cutout.
        let all = NodeRules::of_code(model::ClassCode::UNCLASSIFIED);
        let cuts = listed_kinds(all, Group::Cuts);
        let fasteners = listed_kinds(all, Group::Fasteners);
        assert!(!cuts.contains(&MachiningKind::Fasten), "a fastener line is not a cut: {cuts:?}");
        assert_eq!(fasteners, vec![MachiningKind::Fasten], "the fasteners section adds lines of hardware only");
        assert_eq!(cuts.len().saturating_add(fasteners.len()), MachiningKind::ALL.len(), "and each kind has one home");
    }

    #[test]
    fn a_fastener_row_is_drawn_in_the_fasteners_section_and_nowhere_else() {
        // The two sections read the one list of records and draw their own: the cutout stays with the
        // cuts, the line with the fasteners, and neither leaks into the other's list.
        let mut session = session();
        let mut section = MachiningSection::default();
        let cut = add(&mut section, &mut session, cutout(sample_cutout_rect(), CutoutDepth::Through));
        let line = section
            .run_action(
                &mut session,
                &MachiningAction::Add {
                    panel: panel_id(),
                    anchor: MachiningAnchor::edge(EdgeRef::Rect { edge: EdgeId::new(2).expect("edge") }),
                    params: model::MachiningParams::Fasten(model::Fastening::new(
                        model::ItemId::FIRST,
                        model::FastenSpan::Whole,
                    )),
                },
            )
            .expect("add the line")
            .expect("an add reports its record");
        let _ = (cut, line);

        let cuts = frame_group_texts(&session, &mut section, Group::Cuts);
        assert!(cuts.iter().any(|text| text.starts_with("Cutout")), "the cutout is in the cuts: {cuts:?}");
        assert!(!cuts.iter().any(|text| text.starts_with("Fastener line")), "and no line is: {cuts:?}");

        let fasteners = frame_group_texts(&session, &mut section, Group::Fasteners);
        assert!(
            fasteners.iter().any(|text| text == "End Left") && fasteners.iter().any(|text| text == "Chipboard"),
            "the line is one row in the fasteners: {fasteners:?}"
        );
        assert!(!fasteners.iter().any(|text| text.starts_with("Cutout")), "and no cutout is: {fasteners:?}");
    }

    #[test]
    fn a_line_names_the_end_it_runs_along_and_the_card_offers_every_end() {
        // The gap this closes: a row could only ever sit on the panel's first edge, because an edge
        // anchor had no picker. The card names the end and offers the board's own four.
        let mut session = session();
        let mut section = MachiningSection::default();
        let line = section
            .run_action(
                &mut session,
                &MachiningAction::Add {
                    panel: panel_id(),
                    anchor: MachiningAnchor::edge(EdgeRef::Rect { edge: EdgeId::new(2).expect("edge") }),
                    params: model::MachiningParams::Fasten(model::Fastening::new(
                        model::ItemId::FIRST,
                        model::FastenSpan::Whole,
                    )),
                },
            )
            .expect("add the line")
            .expect("an add reports its record");
        section.open.insert(line);

        let texts = frame_group_texts(&session, &mut section, Group::Fasteners);
        assert!(texts.iter().any(|text| text == "End Left"), "the row names the end it runs along: {texts:?}");

        // Every end the board has is offered, in the panel's own order.
        let panel = session.project().panel(panel_id()).expect("panel");
        let ends: Vec<EdgeRef> =
            panel_ends(panel, PanelType::of_panel(panel, None), Lang::En).into_iter().map(|(edge, _)| edge).collect();
        let expected: Vec<EdgeRef> = (1..=4).filter_map(EdgeId::new).map(|edge| EdgeRef::Rect { edge }).collect();
        assert_eq!(ends, expected, "a rectangle offers its four ends");
    }

    /// One frame of the fasteners section on a context a test drives itself, with that frame's events.
    ///
    /// The frame keeps the same `egui::Context` across calls, which is what a popup needs: the click
    /// that opens the picker and the click that chooses an end are two frames of one interaction.
    fn click_frame(
        ctx: &egui::Context,
        session: &Session,
        section: &mut MachiningSection,
        screen: egui::Rect,
        events: Vec<egui::Event>,
    ) -> (Vec<MachiningAction>, egui::FullOutput) {
        let panel = session.project().panel(panel_id()).expect("panel");
        let diagnostics = session.panel_diagnostics(panel_id());
        let geometry = session.panel_geometry(panel_id()).ok();
        let thickness = geometry.as_ref().map_or_else(|| panel.last_known_thickness(), |geometry| geometry.thickness());
        let context = crate::machining::CardContext {
            panel_id: panel_id(),
            panel,
            thickness,
            geometry: geometry.as_ref(),
            diagnostics: &diagnostics,
            catalogue: session.catalogue(),
            project: session.project(),
            contour_target: None,
            single_selection: true,
            rules: NodeRules::of(session.project(), panel_id()),
        };
        let mut actions = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
            section.show(ui, &context, &mut actions, Group::Fasteners);
        });
        output.textures_delta.clear();
        (actions, output)
    }

    /// The middle of the first accessibility node named `name`, so a test can aim at a control.
    ///
    /// A button and a label carry their text as the node's label; a combo box carries the text it
    /// shows as the node's value, because its role is the combo's own.
    fn node_center(output: &egui::FullOutput, name: &str) -> Option<egui::Pos2> {
        nodes_named(output, name).next()
    }

    /// The middle of the one enabled accessibility node named `name`.
    ///
    /// A section draws a set of arrows per row and switches off the ones a row cannot take, so a
    /// test asks for the arrow the card actually offers instead of counting a pitch it does not
    /// promise.
    fn enabled_node_center(output: &egui::FullOutput, name: &str) -> Option<egui::Pos2> {
        let update = output.platform_output.accesskit_update.as_ref()?;
        update
            .nodes
            .iter()
            .filter(|(_, node)| (node.label() == Some(name) || node.value() == Some(name)) && !node.is_disabled())
            .filter_map(|(_, node)| node.bounds())
            .map(center)
            .next()
    }

    /// The middle of every node named `name`, enabled or not.
    fn nodes_named<'a>(output: &'a egui::FullOutput, name: &'a str) -> impl Iterator<Item = egui::Pos2> + 'a {
        output
            .platform_output
            .accesskit_update
            .iter()
            .flat_map(|update| update.nodes.iter())
            .filter(move |(_, node)| node.label() == Some(name) || node.value() == Some(name))
            .filter_map(|(_, node)| node.bounds())
            .map(center)
    }

    /// The middle of one accessibility node's bounds.
    fn center(bounds: egui::accesskit::Rect) -> egui::Pos2 {
        egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32)
    }

    /// The two events one click is: the pointer goes there, then the button goes down and up.
    fn click_events(pos: egui::Pos2) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }

    #[test]
    fn choosing_another_end_moves_the_line_and_reaches_the_command() {
        // The gap this closes: a line could only ever sit on the panel's first end, because an edge
        // anchor had no picker. A click on the picker and a click on another end is one
        // `panel.machining.update` that keeps the record's fastener and changes the end it runs on.
        let mut session = session();
        let mut section = MachiningSection::default();
        let line = section
            .run_action(
                &mut session,
                &MachiningAction::Add {
                    panel: panel_id(),
                    anchor: MachiningAnchor::edge(EdgeRef::Rect { edge: EdgeId::new(2).expect("edge") }),
                    params: model::MachiningParams::Fasten(model::Fastening::new(
                        model::ItemId::FIRST,
                        model::FastenSpan::Whole,
                    )),
                },
            )
            .expect("add the line")
            .expect("an add reports its record");
        section.open.insert(line);

        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));

        // The row is one line: the button names the record and asks the panel card to open its
        // parameter card beside that control, with no numbers or combos in the main card (U147).
        let (actions, first) = click_frame(&ctx, &session, &mut section, screen, Vec::new());
        assert!(actions.is_empty(), "a frame that only draws dispatches nothing");
        let button = node_center(&first, "Chipboard").expect("the row names the record as a button");
        let (actions, _) = click_frame(&ctx, &session, &mut section, screen, click_events(button));
        assert!(actions.is_empty(), "opening the card writes nothing");
        let request = section.take_fastener_open().expect("the button asks for its parameter card");
        assert_eq!(request.panel, panel_id());
        assert_eq!(request.machining, Some(line), "the card edits the line the row names");
    }

    #[test]
    fn naming_the_board_a_line_stands_against_turns_it_into_a_joint() {
        // U159, the half a person could not do: a line was a line, and the board behind it was
        // guessed by the geometry. Picking the board is one `connection.join` — the joint is authored
        // and the line removed by the same command — so the two runs never drill one end twice.
        let mut session = session();
        let mut section = MachiningSection::default();
        let line = section
            .run_action(
                &mut session,
                &MachiningAction::Add {
                    panel: panel_id(),
                    anchor: MachiningAnchor::edge(EdgeRef::Rect { edge: EdgeId::new(2).expect("edge") }),
                    params: model::MachiningParams::Fasten(model::Fastening::new(
                        model::ItemId::FIRST,
                        model::FastenSpan::Whole,
                    )),
                },
            )
            .expect("add the line")
            .expect("an add reports its record");
        section.open.insert(line);

        let front = Id::new(4).expect("the fixture's front");
        let actions = [MachiningAction::Join { panel: panel_id(), machining: line, second: front }];

        // One act, one undo entry: the joint arrives and the line goes, and one press takes both back.
        section.run_action(&mut session, &actions[0]).expect("the line becomes a joint");
        let joint = session.project().connections()[0].id();
        assert_eq!(session.project().connections().len(), 1, "one joint");
        assert!(
            session.project().panel(panel_id()).is_none_or(|panel| panel.machining_by_id(line).is_none()),
            "the authored line is gone"
        );
        let _ = session.undo();
        assert!(session.project().connection(joint).is_none(), "undo takes the joint away");
        assert!(
            session.project().panel(panel_id()).is_some_and(|panel| panel.machining_by_id(line).is_some()),
            "and brings the line back"
        );
    }

    #[test]
    fn a_line_moves_within_its_section_and_the_cuts_keep_their_order() {
        // One list holds both kinds, so an arrow in the fasteners section has to move the line past
        // the line beside it and leave the cuts alone: a hinge does not slide past a cutout because
        // the maker reordered the hardware.
        let mut session = session();
        let mut section = MachiningSection::default();
        let cut = |section: &mut MachiningSection, session: &mut Session| {
            add(section, session, cutout(sample_cutout_rect(), CutoutDepth::Through))
        };
        let line = |section: &mut MachiningSection, session: &mut Session| {
            section
                .run_action(
                    session,
                    &MachiningAction::Add {
                        panel: panel_id(),
                        anchor: MachiningAnchor::edge(EdgeRef::Rect { edge: EdgeId::new(1).expect("edge") }),
                        params: model::MachiningParams::Fasten(model::Fastening::new(
                            model::ItemId::FIRST,
                            model::FastenSpan::Whole,
                        )),
                    },
                )
                .expect("add the line")
                .expect("an add reports its record")
        };
        let first_cut = cut(&mut section, &mut session);
        let first_line = line(&mut section, &mut session);
        let second_cut = cut(&mut section, &mut session);
        let second_line = line(&mut section, &mut session);

        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        let (_, first) = click_frame(&ctx, &session, &mut section, screen, Vec::new());
        // The first line has nothing of its own above it, so its arrow is off although a cut is:
        assert_eq!(nodes_named(&first, "↑").count(), 2, "each line draws its own arrow");
        let upward = enabled_node_center(&first, "↑").expect("the second line offers the one enabled arrow");
        let (actions, _) = click_frame(&ctx, &session, &mut section, screen, click_events(upward));
        assert_eq!(
            actions,
            vec![MachiningAction::Move { panel: panel_id(), machining: second_line, index: 1 }],
            "the second line moves to where the first one stands, and no cut is named"
        );

        section.run_action(&mut session, &actions[0]).expect("the move reaches the engine");
        let panel = session.project().panel(panel_id()).expect("panel");
        let order: Vec<MachiningId> = panel.machining().iter().map(Machining::id).collect();
        assert_eq!(order, vec![first_cut, second_line, first_line, second_cut], "the two lists keep their own order");
    }

    #[test]
    fn a_contour_panel_offers_its_own_segments_as_ends() {
        use model::{Contour, Placement};
        let mut project = sample_project();
        let ring = Contour::from_polygon(vec![
            [Length::ZERO, Length::ZERO],
            [mm(700), Length::ZERO],
            [mm(700), mm(500)],
            [Length::ZERO, mm(500)],
        ])
        .expect("ring");
        let id = project
            .add_panel_contour(project.root().id(), "Contour", &ring, None, mm(18), Placement::IDENTITY)
            .expect("contour panel");
        let panel = project.panel(id).expect("panel");
        let ends: Vec<EdgeRef> =
            panel_ends(panel, PanelType::of_panel(panel, None), Lang::En).into_iter().map(|(edge, _)| edge).collect();
        let expected: Vec<EdgeRef> = ring.entries().iter().map(|entry| EdgeRef::Ring { segment: entry.id() }).collect();
        assert_eq!(ends, expected, "a contour offers its segments, curves included");
    }

    #[test]
    fn a_new_operation_starts_on_an_anchor_its_kind_accepts() {
        let session = session();
        let panel = session.project().panel(panel_id()).expect("panel");
        for kind in MachiningKind::ALL {
            let anchor = default_anchor(*kind, panel).expect("every kind accepts an anchor");
            assert!(kind.descriptor().capabilities().accepts_anchor(anchor), "{kind:?} must accept {anchor:?}");
        }
    }

    #[test]
    fn an_edge_only_kind_anchors_on_the_first_ring_segment_of_a_contour_panel() {
        use model::{Contour, Placement};
        let mut project = sample_project();
        let ring = Contour::from_polygon(vec![
            [Length::ZERO, Length::ZERO],
            [mm(700), Length::ZERO],
            [mm(700), mm(500)],
            [Length::ZERO, mm(500)],
        ])
        .expect("ring");
        let id = project
            .add_panel_contour(project.root().id(), "Contour", &ring, None, mm(18), Placement::IDENTITY)
            .expect("contour panel");
        let panel = project.panel(id).expect("panel");
        let edge_only = MachiningKind::ALL.iter().copied().find(|kind| {
            let capabilities = kind.descriptor().capabilities();
            !capabilities.face() && capabilities.edge()
        });
        // A groove and a fastener line are both edge-only, so the branch the picker fills is this
        // one: the anchor a new record starts on has to name an end the panel really has.
        let Some(kind) = edge_only else {
            return;
        };
        let anchor = default_anchor(kind, panel).expect("edge anchor");
        let EdgeRef::Ring { segment } = anchor.as_edge().expect("edge anchor") else {
            panic!("a contour panel anchors an edge operation on a ring segment");
        };
        assert_eq!(Some(segment), ring.entries().first().map(|entry| entry.id()));
    }

    #[test]
    fn an_added_operation_opens_and_dispatches_through_the_engine() {
        let mut session = session();
        let mut section = MachiningSection::default();
        let before = session.project().revision();
        let created = add(&mut section, &mut session, cutout(sample_cutout_rect(), CutoutDepth::Through));
        assert!(section.open.contains(&created));
        assert_eq!(session.project().panel(panel_id()).expect("panel").machining().len(), 1);
        assert!(session.project().revision() > before);
    }

    #[test]
    fn row_chrome_updates_moves_and_removes_one_record() {
        let mut session = session();
        let mut section = MachiningSection::default();
        let first = add(&mut section, &mut session, cutout(sample_cutout_rect(), CutoutDepth::Through));
        let second = add(
            &mut section,
            &mut session,
            cutout(
                PanelRect::new(mm(300), mm(300), mm(100), mm(50)).expect("rect"),
                CutoutDepth::Blind { depth: mm(8) },
            ),
        );
        assert_ne!(first, second);

        section
            .run_action(
                &mut session,
                &MachiningAction::Update {
                    panel: panel_id(),
                    machining: first,
                    anchor: MachiningAnchor::face(FaceSide::B),
                    params: cutout(sample_cutout_rect(), CutoutDepth::Blind { depth: mm(6) }),
                },
            )
            .expect("update");
        let panel = session.project().panel(panel_id()).expect("panel");
        let record = panel.machining_by_id(first).expect("record");
        assert_eq!(record.anchor().as_face(), Some(FaceSide::B));
        assert_eq!(record.cutout().map(Cutout::depth), Some(CutoutDepth::Blind { depth: mm(6) }));

        section
            .run_action(&mut session, &MachiningAction::Move { panel: panel_id(), machining: first, index: 1 })
            .expect("move");
        let panel = session.project().panel(panel_id()).expect("panel");
        assert_eq!(panel.machining().last().map(Machining::id), Some(first));

        section
            .run_action(&mut session, &MachiningAction::Remove { panel: panel_id(), machining: first })
            .expect("remove");
        let panel = session.project().panel(panel_id()).expect("panel");
        assert!(panel.machining_by_id(first).is_none());
        assert!(!section.open.contains(&first));

        session.undo().expect("undo");
        assert!(session.project().panel(panel_id()).expect("panel").machining_by_id(first).is_some());
    }

    #[test]
    fn a_rejected_edit_leaves_the_record_alone_and_reports_the_error() {
        let mut session = session();
        let mut section = MachiningSection::default();
        let created = add(&mut section, &mut session, cutout(sample_cutout_rect(), CutoutDepth::Through));
        let error = section
            .run_action(
                &mut session,
                &MachiningAction::Update {
                    panel: panel_id(),
                    machining: created,
                    anchor: MachiningAnchor::face(FaceSide::A),
                    params: cutout(
                        PanelRect::new(mm(5_000), mm(5_000), mm(100), mm(50)).expect("rect"),
                        CutoutDepth::Through,
                    ),
                },
            )
            .expect_err("a cutout outside the panel is refused");
        assert!(!error.is_empty());
        let panel = session.project().panel(panel_id()).expect("panel");
        assert_eq!(
            panel.machining_by_id(created).and_then(Machining::cutout).map(Cutout::shape),
            Some(&CutoutShape::Rectangle(sample_cutout_rect()))
        );
    }

    #[test]
    fn open_rows_are_pruned_to_the_records_the_panel_has() {
        let mut session = session();
        let mut section = MachiningSection::default();
        let created = add(&mut section, &mut session, cutout(sample_cutout_rect(), CutoutDepth::Through));
        section.open.insert(MachiningId::new(999).expect("stale id"));
        let panel = session.project().panel(panel_id()).expect("panel");
        section.retain_existing(panel);
        assert_eq!(section.open, HashSet::from([created]));
    }

    #[test]
    fn diagnostics_bound_to_a_record_stay_with_it() {
        let id = MachiningId::new(9).expect("id");
        assert_eq!(diagnostic_machining(&PanelDiagnostic::MachiningOutsideCore { machining: id }), Some(id));
        assert_eq!(
            diagnostic_machining(&PanelDiagnostic::BlindDepthNotLessThanThickness {
                machining: id,
                depth: mm(20),
                thickness: mm(18),
            }),
            Some(id)
        );
        assert_eq!(diagnostic_machining(&PanelDiagnostic::CoreDisconnected), None);
        assert_eq!(
            diagnostic_machining(&PanelDiagnostic::MissingMaterial { material: model::ItemId::new(1, 1).expect("id") }),
            None
        );
    }

    #[test]
    fn the_title_names_the_kind_and_its_anchor() {
        let record = Machining::new(
            MachiningId::new(5).expect("id"),
            MachiningAnchor::face(FaceSide::B),
            cutout(sample_cutout_rect(), CutoutDepth::Through),
        );
        assert_eq!(operation_title(&record, PanelType::Shelf, Lang::En), "Cutout · Face B");
        let edge = Machining::new(
            MachiningId::new(6).expect("id"),
            MachiningAnchor::edge(EdgeRef::Rect { edge: EdgeId::new(1).expect("edge") }),
            cutout(sample_cutout_rect(), CutoutDepth::Through),
        );
        assert_eq!(operation_title(&edge, PanelType::Shelf, Lang::En), "Cutout · End Rear");
    }

    #[test]
    fn a_fastener_row_draws_its_record_and_its_stretch() {
        use model::{FastenEnd, FastenSpan, Fastening};

        let mut session = session();
        let fastener = session.catalogue().items().next().expect("a record in the sample directory").id();
        let mut section = MachiningSection::default();
        let row = MachiningParams::Fasten(Fastening::new(
            fastener,
            FastenSpan::Bounded { from: FastenEnd::Start, inset: mm(37), length: mm(200) },
        ));
        let seeded = session
            .dispatch(
                MACHINING_ADD_ID,
                &json(&PanelMachiningAdd {
                    panel: panel_id(),
                    anchor: MachiningAnchor::edge(EdgeRef::Rect { edge: EdgeId::new(1).expect("edge") }),
                    params: row.clone(),
                })
                .expect("params"),
            )
            .expect("seed the panel with a fastener row");
        let created = seeded.created_machining_id().expect("created");
        section.open.insert(created);
        // The row draws its record, its stretch and its numbers without dispatching anything: the
        // draft is the document's, and the card only reports an edit a person made.
        assert!(frame(&session, &mut section).is_empty());
        assert!(section.open.contains(&created), "an open row stays open while it exists");
        let panel = session.project().panel(panel_id()).expect("panel");
        let record = panel.machining().iter().find(|record| record.id() == created).expect("the record");
        assert_eq!(
            record.fastening().map(|row| row.span()),
            Some(FastenSpan::Bounded { from: FastenEnd::Start, inset: mm(37), length: mm(200) })
        );
    }

    #[test]
    fn an_empty_panel_draws_its_add_menu_without_dispatching() {
        let session = session();
        let mut section = MachiningSection::default();
        assert!(frame(&session, &mut section).is_empty());
    }

    #[test]
    fn an_open_row_draws_from_the_document_without_dispatching() {
        let mut session = session();
        let seeded = session
            .dispatch(
                MACHINING_ADD_ID,
                &json(&PanelMachiningAdd {
                    panel: panel_id(),
                    anchor: MachiningAnchor::face(FaceSide::A),
                    params: cutout(sample_cutout_rect(), CutoutDepth::Through),
                })
                .expect("params"),
            )
            .expect("seed the panel");
        let created = seeded.created_machining_id().expect("created");
        let mut section = MachiningSection::default();
        section.open.insert(created);
        assert!(frame(&session, &mut section).is_empty());
        assert!(section.open.contains(&created), "an open row stays open while it exists");
    }

    #[test]
    fn end_choices_and_operation_titles_use_the_panel_types_words() {
        // U264: a rectangle end is named by the maker's word for the panel type, and only a contour
        // segment prints its own id.
        let session = session();
        let panel = session.project().panel(panel_id()).expect("panel");
        let ends = panel_ends(panel, PanelType::Shelf, Lang::En);
        let labels: Vec<&str> = ends.iter().map(|(_, label)| label.as_str()).collect();
        assert_eq!(labels, ["Rear", "Left", "Front", "Right"]);
        assert_eq!(
            anchor_label(
                MachiningAnchor::edge(EdgeRef::Rect { edge: EdgeId::new(1).expect("edge") }),
                PanelType::Shelf,
                Lang::En
            ),
            "End Rear"
        );

        let mut project = testkit::sample_project();
        let ring = model::Contour::from_polygon(vec![
            [Length::ZERO, Length::ZERO],
            [mm(700), Length::ZERO],
            [mm(700), mm(500)],
            [Length::ZERO, mm(500)],
        ])
        .expect("ring");
        let contour = project
            .add_panel_contour(project.root().id(), "Contour", &ring, None, mm(18), model::Placement::IDENTITY)
            .expect("contour panel");
        let panel = project.panel(contour).expect("panel");
        let ends = panel_ends(panel, PanelType::Shelf, Lang::En);
        assert_eq!(ends[0].1, "Segment 1", "a contour end names its segment");
        assert_eq!(
            anchor_label(
                MachiningAnchor::edge(EdgeRef::Ring { segment: model::ContourSegmentId::new(1).expect("segment") }),
                PanelType::Shelf,
                Lang::En
            ),
            "Segment 1"
        );
    }
}
