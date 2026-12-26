//! The actions of the node under the pointer, in one list every context menu draws.
//!
//! Four menu kinds and no others (ADR 0415): a node's own menu, a multi-selection's batch menu,
//! the empty-space view menu and a running operation's menu. The node, selection and empty-space
//! menus share one host (`ContextMenu`), one row grammar (`menu::show`) and one owner list
//! (`inventory.rs`, `Place::ContextMenu` with `Applies::Context`), so the tree row and the viewport
//! popup cannot drift. Session rows that dispatch no command — *Parameters*, *Rename*, the eye, the
//! padlock, *Isolate*, the level exits — are documented here as view state.
//!
//! Changes when: a node kind gains an action, a command moves in or out of the context menu, or the
//! popup's anchors and dismissal change.

use egui::{CornerRadius, Margin, Order, Pos2, Rect, Stroke};

use model::{ClassCode, Container, FillMode, Id, Project};
use text::Message;

use crate::editor::{FILL_CLASSES, FillSpread, PanelBuild};
use crate::inventory::{self, ActsOn, Applies, NodeKind, Place};
use crate::menu::{self, Mark};
use crate::theme;
use crate::view_flags::ViewFlags;

/// The minimum width of the popup, in points: the tick column, a comfortable command label and a
/// gutter on the right. A longer label in the active language widens the popup rather than being
/// cropped, measured by [`menu::natural_width`] on every frame.
const MENU_WIDTH: f32 = 178.0;

/// What a context menu is about.
///
/// The root is its own subject rather than a node: the world frame owns no edit, so it draws the
/// empty-space view entries; the tree has no root row, so only the viewport can name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subject {
    /// The node under the pointer or the tree row.
    Node(Id),
    /// The root frame.
    Root,
    /// Empty space: no node under the pointer.
    Empty,
}

/// A right click on the scene, a tree row or the tree background, handed to the shared context
/// menu host (U253).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuRequest {
    /// What the menu is about.
    pub subject: Subject,
    /// Where the click landed, in screen points.
    pub position: egui::Pos2,
    /// The open group the pointer names, when one is open under it (U254).
    pub open_group: Option<Id>,
}

/// Something a context menu entry runs.
///
/// The command entries carry the node they act on instead of reading the selection, because the
/// menu acts on what the pointer names: a right click does not have to select first. The document
/// edits are dispatched as commands by the editor; the view entries are session state and leave no
/// undo entry (ADR 0065, ADR 0098, ADR 0415).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeAction {
    /// Selects the node and reveals its inspector card (view state).
    Parameters {
        /// The node whose card is shown.
        node: Id,
    },
    /// Selects the node, reveals its inspector card and focuses the name field (view state).
    Rename {
        /// The node whose name is edited.
        node: Id,
    },
    /// Arms the existing Panel creation tool in this open frame or group, so the next click creates
    /// a panel inside it through one `panel.create` (U262). View state only.
    AddPanel {
        parent: Id,
    },
    /// Opens the existing insertion card for a catalogue record or interior asset, targeted at this
    /// open frame or group, so the next click places one `catalogue.insert` inside it (U262).
    AddAccessory {
        parent: Id,
    },
    /// Makes this product the session's one open working product.
    OpenProduct {
        node: Id,
    },
    /// Leaves the open product, so no product receives new parts.
    CloseProduct,
    /// Closes one open group level (view state, no document write).
    CloseGroup {
        group: Id,
    },
    /// Rewrites a panel's build: how the part reads the section of the void it fills (U123).
    ///
    /// The class does not travel with it: a created part keeps the role it was born with.
    PanelBuild {
        /// The panel whose build changes.
        panel: model::Id,
        /// The build the part takes; the row offers the one it does not have.
        mode: model::FillMode,
    },
    Duplicate {
        node: Id,
    },
    Delete {
        node: Id,
    },
    /// Deletes the whole multi-selection through `node.delete.many` and the shell's one confirm.
    DeleteSelection {
        nodes: Vec<Id>,
    },
    Group {
        nodes: Vec<Id>,
    },
    Ungroup {
        node: Id,
    },
    /// Moves the selected nodes into this container, preserving their world placements.
    ///
    /// `index` names the position among the target's children after the moved nodes leave;
    /// `None` appends.
    Reparent {
        nodes: Vec<Id>,
        parent: Id,
        index: Option<usize>,
    },
    SetHidden {
        node: Id,
        hidden: bool,
    },
    SetLocked {
        node: Id,
        locked: bool,
    },
    Isolate {
        node: Id,
    },
    ShowAll,
    /// Reveals the selected node in the scene tree (U187). View state only.
    FindInTree,
    /// Sets one option of the fill the window has armed (U128).
    Fill(FillPick),
    /// Leaves the fill the window has armed (X143).
    FinishFill,
}

impl NodeAction {
    /// Whether the action removes something a person would have to rebuild by hand.
    ///
    /// A menu draws a destructive entry last: the row under the pointer is the one the hand is
    /// already on, so it is never the row that deletes.
    pub fn is_destructive(&self) -> bool {
        matches!(self, NodeAction::Delete { .. } | NodeAction::DeleteSelection { .. })
    }

    /// The nodes a locked node should refuse this action for, or empty for a view-only row.
    ///
    /// One list feeds both the menu's disabled state and the editor's pre-dispatch guard, so an
    /// edit row can never bypass the lock sentence (ADR 0065, ADR 0415).
    pub fn edit_targets(&self) -> Vec<Id> {
        match self {
            NodeAction::Parameters { .. }
            | NodeAction::OpenProduct { .. }
            | NodeAction::CloseProduct
            | NodeAction::CloseGroup { .. }
            | NodeAction::SetHidden { .. }
            | NodeAction::SetLocked { .. }
            | NodeAction::Isolate { .. }
            | NodeAction::ShowAll
            | NodeAction::FindInTree
            | NodeAction::Fill(_)
            | NodeAction::FinishFill => Vec::new(),
            NodeAction::Rename { node }
            | NodeAction::Duplicate { node }
            | NodeAction::Delete { node }
            | NodeAction::Ungroup { node }
            | NodeAction::PanelBuild { panel: node, .. } => vec![*node],
            NodeAction::DeleteSelection { nodes } | NodeAction::Group { nodes } => nodes.clone(),
            NodeAction::AddPanel { parent } | NodeAction::AddAccessory { parent } => vec![*parent],
            NodeAction::Reparent { nodes, parent, .. } => {
                let mut targets = nodes.clone();
                targets.push(*parent);
                targets
            }
        }
    }
}

/// The one option of a fill's menu that was picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillPick {
    /// The class the next click creates: a post, a shelf or a wall.
    Class(ClassCode),
    /// How the part reads the section the walls leave.
    Mode(FillMode),
    /// Whether the board sits inside the opening or is laid over the frame's face.
    Mount(bool),
    /// Whether the gesture lays one board or a row of them.
    Spread(FillSpread),
}

/// One row of a menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The capability's stable id, or `None` for a session entry that dispatches no command.
    pub id: Option<&'static str>,
    /// The words the entry prints: the command's own label, or the session entry's.
    pub label: Message,
    /// What choosing the entry does.
    pub action: NodeAction,
    /// Whether the node allows it now. A refused entry stays visible and says why.
    pub enabled: bool,
    /// The hover sentence: why the entry cannot run, or what it does when it can.
    pub reason: Option<Message>,
    /// Whether a separator line is drawn above the entry. A leading separator is never drawn.
    pub section: bool,
    /// The mark drawn in the tick column, left of the label (U128).
    pub mark: Mark,
}

/// What a menu is built from: the document, the session's view flags and its selection.
#[derive(Clone, Copy, Debug)]
pub struct MenuSource<'a> {
    /// The document the subject lives in.
    pub project: &'a Project,
    /// The session's eye and padlock, which the view entries toggle and the commands respect.
    pub flags: &'a ViewFlags,
    /// The selected nodes, oldest first: grouping needs two or more that may be grouped.
    pub selection: &'a [Id],
    /// The product the session works in, so its open/close entry reads the right way.
    pub active_product: Option<Id>,
    /// The build of the fill the window has armed, when one is.
    ///
    /// A tool in hand is what the next click is about, so a viewport popup opened while it runs is
    /// the operation's own menu and not the node's: the four choices stand where the node's rows
    /// would, and the node's rows stay in the tree (U128). The tree hands `None`, because its menu
    /// acts on a node whatever tool is armed.
    pub fill: Option<PanelBuild>,
    /// The innermost open group the pointer names: the group itself or an ancestor of the pointed
    /// node, or the open group box the pointer ray crosses in viewport empty space (U254).
    pub open_group: Option<Id>,
}

/// One row built by the session rather than the inventory.
fn session_entry(label: Message, action: NodeAction, section: bool) -> Entry {
    Entry { id: None, label, action, enabled: true, reason: None, section, mark: Mark::None }
}

/// The entries `subject` owns, in the order a menu draws them.
///
/// The four menu kinds are decided here: a multi-selection with the pointer on a member is the
/// selection menu, any other node is the node menu, and empty space is the view menu. A running
/// fill is the command menu. The capability rows are the inventory filtered by the node's kind,
/// so a new command with a context-menu place appears in both surfaces without either file
/// changing; the session entries are declared here because they dispatch no command.
pub fn entries(subject: Subject, source: &MenuSource<'_>) -> Vec<Entry> {
    if let Some(build) = source.fill {
        return fill_entries(build);
    }
    let mut entries = match subject {
        Subject::Node(node) => {
            if source.selection.len() >= 2 && source.selection.contains(&node) {
                selection_entries(node, source)
            } else {
                node_entries(node, source)
            }
        }
        Subject::Root | Subject::Empty => empty_entries(source),
    };
    apply_lock_guard(&mut entries, source);
    entries
}

/// The node's own menu: parameters and rename, the view state, level exits, kind edits ending in
/// *Duplicate*, and *Delete* last.
fn node_entries(node: Id, source: &MenuSource<'_>) -> Vec<Entry> {
    let project = source.project;
    let kind = kind_of(project, Subject::Node(node));
    let container = project.container(node);
    let hidden = source.flags.is_hidden(node);
    let locked = source.flags.is_locked(node);

    let mut entries = vec![
        session_entry(Message::MenuParameters, NodeAction::Parameters { node }, false),
        session_entry(Message::CmdRename, NodeAction::Rename { node }, false),
        session_entry(
            if hidden { Message::TreeShow } else { Message::TreeHide },
            NodeAction::SetHidden { node, hidden: !hidden },
            true,
        ),
        session_entry(
            if locked { Message::TreeUnlock } else { Message::TreeLock },
            NodeAction::SetLocked { node, locked: !locked },
            false,
        ),
        session_entry(Message::TreeIsolate, NodeAction::Isolate { node }, false),
    ];

    // Level exits: the open group the pointer names, and the product frame the node itself is.
    let container = container.filter(|_| !project.is_array(node));
    let mut section = true;
    if let Some(group) = source.open_group {
        entries.push(session_entry(Message::TreeCloseGroup, NodeAction::CloseGroup { group }, section));
        section = false;
    }
    if container.is_some_and(Container::is_product) {
        let active = source.active_product == Some(node);
        let label = if active { Message::TreeCloseFrame } else { Message::TreeOpenFrame };
        let action = if active { NodeAction::CloseProduct } else { NodeAction::OpenProduct { node } };
        entries.push(session_entry(label, action, section));
    }

    // An open frame or group offers the two creation rows that target this container at the menu
    // point; a closed container and every child node keep the ordinary skeleton (U262).
    if let Some(parent) = node_creation_target(Subject::Node(node), source, container) {
        push_creation_entries(&mut entries, parent, source);
    }

    // Kind edits come from the inventory, in frequency order; *Duplicate* is the last kind edit.
    let mut kind_edits = Vec::new();
    let mut duplicate = None;
    let mut destructive = Vec::new();
    for row in inventory::in_place(Place::ContextMenu) {
        if matches!(row.applies, Applies::Context(ActsOn::Selection)) || !row.offers(kind, false) {
            continue;
        }
        let Some(action) = action_of(row.id, node, container, source) else {
            continue;
        };
        let label = if row.id == "panel.build.set" {
            inventory::live_words(row.id, project, node).unwrap_or(row.label)
        } else {
            row.label
        };
        let entry =
            Entry { id: Some(row.id), label, action, enabled: true, reason: None, section: false, mark: Mark::None };
        if entry.action.is_destructive() {
            destructive.push(entry);
        } else if matches!(entry.action, NodeAction::Duplicate { .. }) {
            duplicate = Some(entry);
        } else {
            kind_edits.push(entry);
        }
    }
    let mut first = true;
    for mut entry in kind_edits {
        entry.section = first;
        first = false;
        entries.push(entry);
    }
    if let Some(mut entry) = duplicate {
        entry.section = first;
        entries.push(entry);
    }
    for mut entry in destructive {
        entry.section = true;
        entries.push(entry);
    }
    entries
}

/// The batch menu of a multi-selection with the pointer on one of its members: level exits, the
/// batch edits, and *Delete selection* last. No single-node row appears here (ADR 0415).
fn selection_entries(pointed: Id, source: &MenuSource<'_>) -> Vec<Entry> {
    let project = source.project;
    let kind = kind_of(project, Subject::Node(pointed));
    let mut entries = Vec::new();
    if let Some(group) = source.open_group {
        entries.push(session_entry(Message::TreeCloseGroup, NodeAction::CloseGroup { group }, false));
    }
    if source.active_product.is_some() {
        entries.push(session_entry(Message::TreeCloseFrame, NodeAction::CloseProduct, entries.is_empty()));
    }
    let mut batch = Vec::new();
    let mut destructive = Vec::new();
    for row in inventory::in_place(Place::ContextMenu) {
        if !matches!(row.applies, Applies::Context(ActsOn::Selection)) || !row.offers(kind, true) {
            continue;
        }
        let Some(action) = action_of(row.id, pointed, None, source) else {
            continue;
        };
        let entry = Entry {
            id: Some(row.id),
            label: row.label,
            action,
            enabled: true,
            reason: None,
            section: false,
            mark: Mark::None,
        };
        if entry.action.is_destructive() {
            destructive.push(entry);
        } else {
            batch.push(entry);
        }
    }
    let mut first = entries.is_empty();
    for mut entry in batch {
        entry.section = first;
        first = false;
        entries.push(entry);
    }
    for mut entry in destructive {
        entry.section = true;
        entries.push(entry);
    }
    entries
}

/// Empty space's menu: the level exits, then the view entries. *Show all* stays visible and says
/// why it is disabled while nothing is hidden.
fn empty_entries(source: &MenuSource<'_>) -> Vec<Entry> {
    let mut entries = Vec::new();
    if let Some(group) = source.open_group {
        entries.push(session_entry(Message::TreeCloseGroup, NodeAction::CloseGroup { group }, false));
    }
    if source.active_product.is_some() {
        entries.push(session_entry(Message::TreeCloseFrame, NodeAction::CloseProduct, entries.is_empty()));
    }
    if let Some(parent) = node_creation_target(Subject::Empty, source, None) {
        push_creation_entries(&mut entries, parent, source);
    }
    let any_hidden = !source.flags.hidden().is_empty();
    entries.push(Entry {
        id: None,
        label: Message::TreeShowAll,
        action: NodeAction::ShowAll,
        enabled: any_hidden,
        reason: Some(if any_hidden { Message::TreeShowAllHint } else { Message::TreeShowAllNothing }),
        section: !entries.is_empty(),
        mark: Mark::None,
    });
    entries
}

/// The open frame or group a menu at `subject` targets for its creation rows, when there is one.
///
/// A node must be the open frame itself (the working product) or an open group itself; a child inside
/// an open level keeps its own menu. Empty space targets the innermost open group under the pointer,
/// else the open frame. Closed containers and a scene with no open level offer no target.
fn node_creation_target(subject: Subject, source: &MenuSource<'_>, container: Option<&Container>) -> Option<Id> {
    match subject {
        Subject::Node(node) => {
            let container = container?;
            if container.is_product() {
                (source.active_product == Some(node)).then_some(node)
            } else {
                (source.open_group == Some(node)).then_some(node)
            }
        }
        Subject::Root | Subject::Empty => source.open_group.or(source.active_product),
    }
}

/// Appends the open container's Add panel and Add accessory rows as one section.
///
/// Both arm an existing tool rather than writing the document: Add panel arms the Panel fill in the
/// container and Add accessory opens the generic insertion card for it. Add panel is refused with
/// the open-frame sentence when no product is open, because the void it fills belongs to that frame.
fn push_creation_entries(entries: &mut Vec<Entry>, parent: Id, source: &MenuSource<'_>) {
    let panel_refusal = engine::allow_creation(source.project, parent, source.active_product).err();
    let first_section = !entries.is_empty();
    entries.push(Entry {
        id: None,
        label: Message::MenuAddPanel,
        action: NodeAction::AddPanel { parent },
        enabled: panel_refusal.is_none(),
        reason: panel_refusal.map(engine::CreationRefusal::message),
        section: first_section,
        mark: Mark::None,
    });
    entries.push(Entry {
        id: None,
        label: Message::MenuAddAccessory,
        action: NodeAction::AddAccessory { parent },
        enabled: true,
        reason: None,
        section: false,
        mark: Mark::None,
    });
}

/// Disables every edit row whose target is locked, with the one lock sentence. View rows have no
/// targets and stay live on a locked node (ADR 0065, ADR 0415).
fn apply_lock_guard(entries: &mut [Entry], source: &MenuSource<'_>) {
    for entry in entries {
        if entry.action.edit_targets().iter().any(|id| source.flags.is_locked(*id)) {
            entry.enabled = false;
            entry.reason = Some(Message::MenuLocked);
        }
    }
}

/// The fill's own menu: the class, the build, the mounting and the spread, then the way out.
///
/// Every row carries a mark in the tick column: an alternative draws a tick on the one in force, and
/// the spread is a switch, so its box is drawn on its row alone. The order follows the command
/// skeleton — alternatives first, switches, then *Finish* last (ADR 0415).
fn fill_entries(build: PanelBuild) -> Vec<Entry> {
    let mut entries = Vec::new();
    let words = [
        (ClassCode::VERTICAL_PANEL, Message::ToolPost),
        (ClassCode::HORIZONTAL_PANEL, Message::ToolShelf),
        (ClassCode::BACK_PANEL, Message::ToolWall),
    ];
    for (class, label) in words {
        entries.push(Entry {
            id: None,
            label,
            action: NodeAction::Fill(FillPick::Class(class)),
            enabled: true,
            reason: None,
            section: false,
            mark: Mark::Chosen(build.class == class),
        });
    }
    debug_assert_eq!(words.map(|(class, _)| class), FILL_CLASSES, "the menu and the arm offer one set of classes");
    for (mode, label) in [(FillMode::Fit, Message::FillMethodFit), (FillMode::Shape, Message::FillMethodShape)] {
        entries.push(Entry {
            id: None,
            label,
            action: NodeAction::Fill(FillPick::Mode(mode)),
            enabled: true,
            reason: None,
            section: mode == FillMode::Fit,
            mark: Mark::Chosen(build.mode == mode),
        });
    }
    if PanelBuild::can_overlay(build.class) {
        for (overlay, label) in [(false, Message::FillMountInset), (true, Message::FillMountOverlay)] {
            entries.push(Entry {
                id: None,
                label,
                action: NodeAction::Fill(FillPick::Mount(overlay)),
                enabled: true,
                reason: None,
                section: !overlay,
                mark: Mark::Chosen(build.overlay == overlay),
            });
        }
    }
    entries.push(Entry {
        id: None,
        label: Message::FillSpreadEven,
        action: NodeAction::Fill(FillPick::Spread(build.spread.opposite())),
        enabled: true,
        reason: None,
        section: true,
        mark: Mark::Switch(build.spread.is_even()),
    });
    entries.push(Entry {
        id: None,
        label: Message::FillFinish,
        action: NodeAction::FinishFill,
        enabled: true,
        reason: None,
        section: true,
        mark: Mark::None,
    });
    entries
}

/// The action a capability row runs, when its node allows it at all.
///
/// A row this module cannot run is skipped rather than drawn disabled, because the table says what
/// a menu draws and a row that has no action here would be a missing entry, not a refused one.
fn action_of(id: &str, node: Id, container: Option<&Container>, source: &MenuSource<'_>) -> Option<NodeAction> {
    let project = source.project;
    Some(match id {
        "panel.build.set" => {
            let filled = project.class(node).and_then(|class| class.traits()).and_then(|traits| traits.fill());
            if project.panel(node).is_none() || filled.is_none() {
                return None;
            }
            let mode = match inventory::live_words("panel.build.set", project, node)? {
                Message::FillMethodShape => FillMode::Shape,
                _ => FillMode::Fit,
            };
            NodeAction::PanelBuild { panel: node, mode }
        }
        "node.duplicate" => NodeAction::Duplicate { node },
        "node.delete" => NodeAction::Delete { node },
        "node.delete.many" => NodeAction::DeleteSelection { nodes: source.selection.to_vec() },
        "node.group" if source.selection.len() >= 2 && project.validate_group(source.selection).is_ok() => {
            NodeAction::Group { nodes: source.selection.to_vec() }
        }
        "node.ungroup" if container.is_some_and(|container| !container.is_component()) => NodeAction::Ungroup { node },
        "node.reparent"
            if container.is_some()
                && !source.selection.is_empty()
                && !source.selection.contains(&node)
                && project.validate_reparent(source.selection, node, None).is_ok()
                && project.top_most_nodes(source.selection).iter().any(|id| project.parent_of(*id) != Some(node)) =>
        {
            NodeAction::Reparent { nodes: source.selection.to_vec(), parent: node, index: None }
        }
        _ => return None,
    })
}

/// The kind of node `subject` names.
fn kind_of(project: &Project, subject: Subject) -> NodeKind {
    let Subject::Node(id) = subject else {
        return if subject == Subject::Root { NodeKind::Root } else { NodeKind::Empty };
    };
    if project.panel(id).is_some() {
        NodeKind::Panel
    } else if project.object(id).is_some() {
        NodeKind::Object
    } else if project.is_array(id) {
        NodeKind::Array
    } else if project.is_container(id) {
        NodeKind::Container
    } else if project.camera(id).is_some() {
        NodeKind::Camera
    } else if project.light(id).is_some() {
        NodeKind::Light
    } else if project.drilling(id).is_some() {
        NodeKind::Drilling
    } else if project.instance(id).is_some() {
        NodeKind::Instance
    } else {
        NodeKind::Empty
    }
}

/// Draws `entries` into the current `Ui`, returning the action the person chose this frame.
///
/// The width is measured from the active language's labels on every frame, at least [`MENU_WIDTH`],
/// so the longest Russian or English row is never cropped; the drawing is [`menu::show`]'s, so the
/// 24 pt row rhythm and tick column are one grammar for every menu.
pub fn show(ui: &mut egui::Ui, entries: &[Entry]) -> Option<NodeAction> {
    let rows = row_list(entries);
    let width = menu::natural_width(ui, &rows).max(MENU_WIDTH);
    let chosen = menu::show(ui, width, &rows)?;
    entries.get(chosen).map(|entry| entry.action.clone())
}

/// The row grammar for one entry list, shared by the drawing and the width fit test.
fn row_list(entries: &[Entry]) -> Vec<menu::Row> {
    entries
        .iter()
        .map(|entry| menu::Row {
            label: entry.label,
            icon: None,
            enabled: entry.enabled,
            reason: entry.reason,
            section: entry.section,
            mark: entry.mark,
        })
        .collect()
}

/// The one context-menu host, drawn over the whole window for the tree and the viewport alike.
///
/// It holds the subject, the anchor and the open group the pointer named, so a frame that rebuilds
/// the scene keeps the menu on the node it names. The rectangle is the last drawn one, which the
/// shell hands to [`Chrome::covers`]: a press on the menu is chrome and never a pick, a border drag
/// or a camera gesture (ADR 0080, ADR 0415). Escape closes it, and so does a press outside it — the
/// shell reads the rectangle and keeps that press from picking, so dismissing a menu never edits
/// the scene underneath.
///
/// [`Chrome::covers`]: crate::theme
#[derive(Clone, Debug, Default)]
pub struct ContextMenu {
    open: Option<Open>,
    rect: Option<Rect>,
}

/// Where the open menu is and what it is about.
#[derive(Clone, Copy, Debug)]
struct Open {
    subject: Subject,
    position: Pos2,
    open_group: Option<Id>,
}

impl ContextMenu {
    /// Opens the menu for `subject` at `position`, with the open group the pointer names.
    pub fn open(&mut self, subject: Subject, position: Pos2, open_group: Option<Id>) {
        self.open = Some(Open { subject, position, open_group });
    }

    /// Closes the menu; a second call does nothing.
    pub fn close(&mut self) {
        self.open = None;
        self.rect = None;
    }

    /// Whether a menu is up.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// What the open menu is about.
    pub fn subject(&self) -> Option<Subject> {
        self.open.map(|open| open.subject)
    }

    /// The rectangle the open menu drew last frame, which is the one on screen while it stays up.
    pub fn rect(&self) -> Option<Rect> {
        self.rect
    }

    /// Draws the open menu over `viewport` and returns the entry the person chose this frame.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        viewport: Rect,
        source: &MenuSource<'_>,
        opacity: u32,
    ) -> Option<NodeAction> {
        let Some(open) = self.open else {
            self.rect = None;
            return None;
        };
        if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.close();
            return None;
        }
        let mut source = *source;
        if open.open_group.is_some() {
            source.open_group = open.open_group;
        }
        let entries = entries(open.subject, &source);
        let fill = theme::at_opacity(theme::floating(ui), opacity.clamp(80, 100));
        let mut chosen = None;
        let response = egui::Area::new(egui::Id::unique("context_menu"))
            .order(Order::Middle)
            .fixed_pos(open.position)
            .constrain_to(viewport)
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(fill)
                    .stroke(Stroke::new(1.0, theme::line(ui)))
                    .corner_radius(CornerRadius::same(theme::RADIUS))
                    .inner_margin(Margin::symmetric(6, 4))
                    .show(ui, |ui| {
                        chosen = show(ui, &entries);
                    });
            })
            .response;
        // A press inside the menu is the menu's own, and a press outside it dismisses it. The frame's
        // rectangle decides, not `Response::contains_pointer`: a popup the window had to pull back
        // inside the scene keeps the hit test of the place it would have had, so a menu taller than
        // the space under the pointer would dismiss itself on a press on one of its own rows (U113
        // measured this with ten entries). The same rectangle is what the shell hands to
        // `Chrome::covers`, so a press that keeps the menu up is also kept from the scene behind it.
        let pressed = ui.input(|input| input.pointer.any_pressed());
        let inside = ui.input(|input| input.pointer.interact_pos()).is_some_and(|pos| response.rect.contains(pos));
        let dismissed = pressed && !inside;
        if chosen.is_some() || dismissed {
            self.close();
        } else {
            self.rect = Some(response.rect);
        }
        chosen
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use egui::{Event, PointerButton, RawInput, Rect, pos2};
    use model::testing::{millimetres, sample_product_project, sample_project};
    use model::{
        Bore, BoreDepth, CameraProjection, DrillingSpec, Geometry, Id, ItemId, LightSpec, Placement, Project,
        PropertyValue, SYSTEM_CLASS,
    };

    use super::*;
    use crate::Lang;

    fn id(value: u64) -> Id {
        Id::new(value).expect("non-zero id")
    }

    fn source<'a>(
        project: &'a Project,
        flags: &'a ViewFlags,
        selection: &'a [Id],
        active_product: Option<Id>,
        open_group: Option<Id>,
    ) -> MenuSource<'a> {
        MenuSource { project, flags, selection, active_product, fill: None, open_group }
    }

    fn menu(project: &Project, flags: &ViewFlags, selection: &[Id], subject: Subject) -> Vec<Entry> {
        entries(subject, &source(project, flags, selection, None, None))
    }

    fn menu_with_source(
        project: &Project,
        flags: &ViewFlags,
        selection: &[Id],
        active_product: Option<Id>,
        open_group: Option<Id>,
        subject: Subject,
    ) -> Vec<Entry> {
        entries(subject, &source(project, flags, selection, active_product, open_group))
    }

    fn labels(entries: &[Entry]) -> Vec<Message> {
        entries.iter().map(|entry| entry.label).collect()
    }

    fn with_class(mut project: Project, panel: Id, class: ClassCode) -> Project {
        project.set_property(panel, SYSTEM_CLASS, PropertyValue::class(class)).expect("the panel takes a class");
        project
    }

    /// A project with every node kind a context menu must answer for.
    fn all_kinds() -> (Project, Id, Id, Id, Id, Id, Id, Id, Id, Id) {
        let (mut project, product) = sample_product_project();
        let root = project.root().id();
        let shelf = id(2);
        let component = id(3);
        let group = project.group_nodes(&[shelf, id(3)], "Group").expect("two siblings group");
        let object = project
            .add_object(
                root,
                "Body",
                Placement::IDENTITY,
                Geometry::Path(model::testing::open_path(vec![
                    [millimetres(0), millimetres(0)],
                    [millimetres(100), millimetres(0)],
                ])),
            )
            .expect("an object");
        let camera =
            project.add_camera(root, "Camera", Placement::IDENTITY, CameraProjection::DEFAULT).expect("a camera");
        let light =
            project.add_light(root, "Key", Placement::IDENTITY, LightSpec::sun([1.0; 3], 1.0)).expect("a light");
        let instance = project
            .add_instance(root, "Hinge", ItemId::new(2, 7).expect("item"), Placement::IDENTITY, None)
            .expect("an instance");
        let bore = Bore::new(millimetres(8), BoreDepth::Blind(millimetres(10))).expect("a bore");
        let drilling = project
            .add_drilling(
                root,
                "Drill",
                Placement::IDENTITY,
                DrillingSpec::new(Some(bore), None, millimetres(30), true).expect("a line"),
            )
            .expect("a drilling");
        (project, product, shelf, component, group, object, camera, light, instance, drilling)
    }

    #[test]
    fn the_node_menu_of_a_panel_is_the_fixed_skeleton() {
        let project = sample_project();
        let flags = ViewFlags::default();
        let entries = menu(&project, &flags, &[id(2)], Subject::Node(id(2)));
        assert_eq!(
            labels(&entries),
            vec![
                Message::MenuParameters,
                Message::CmdRename,
                Message::TreeHide,
                Message::TreeLock,
                Message::TreeIsolate,
                Message::CmdDuplicate,
                Message::CmdDelete,
            ],
            "a plain panel: parameters, rename, state, duplicate, delete last"
        );
        assert_eq!(entries.len(), 7);
        assert_eq!(entries.last().map(|entry| &entry.action), Some(&NodeAction::Delete { node: id(2) }));
        assert!(entries.last().is_some_and(|entry| entry.action.is_destructive()));
        let sections: Vec<bool> = entries.iter().map(|entry| entry.section).collect();
        assert_eq!(sections, vec![false, false, true, false, false, true, true]);
        assert_eq!(
            entries.iter().find(|entry| entry.label == Message::MenuParameters).map(|entry| &entry.action),
            Some(&NodeAction::Parameters { node: id(2) })
        );
        assert_eq!(
            entries.iter().find(|entry| entry.label == Message::CmdRename).map(|entry| &entry.action),
            Some(&NodeAction::Rename { node: id(2) })
        );
    }

    #[test]
    fn a_panel_with_a_class_offers_its_build_before_duplicate() {
        let project = with_class(sample_project(), id(2), ClassCode::HORIZONTAL_PANEL);
        let flags = ViewFlags::default();
        let entries = menu(&project, &flags, &[id(2)], Subject::Node(id(2)));
        assert_eq!(
            labels(&entries),
            vec![
                Message::MenuParameters,
                Message::CmdRename,
                Message::TreeHide,
                Message::TreeLock,
                Message::TreeIsolate,
                Message::FillMethodShape,
                Message::CmdDuplicate,
                Message::CmdDelete,
            ],
            "carrying a class adds the build row, still ending in duplicate then delete"
        );
        assert_eq!(entries.len(), 8, "the richer node menu stays at eight rows");
        let build = entries.iter().find(|entry| entry.id == Some("panel.build.set")).expect("the build row");
        assert_eq!(build.action, NodeAction::PanelBuild { panel: id(2), mode: model::FillMode::Shape });
    }

    #[test]
    fn every_node_kind_draws_the_same_own_actions_and_no_removed_row() {
        let (project, product, shelf, component, group, object, camera, light, instance, drilling) = all_kinds();
        let flags = ViewFlags::default();
        for node in [shelf, object, camera, light, instance, drilling] {
            let entries = menu(&project, &flags, &[node], Subject::Node(node));
            assert_eq!(
                labels(&entries),
                vec![
                    Message::MenuParameters,
                    Message::CmdRename,
                    Message::TreeHide,
                    Message::TreeLock,
                    Message::TreeIsolate,
                    Message::CmdDuplicate,
                    Message::CmdDelete,
                ],
                "node {node:?}"
            );
        }
        let component_entries = menu(&project, &flags, &[component], Subject::Node(component));
        assert!(
            !labels(&component_entries).contains(&Message::CmdCreateFitting),
            "Create fitting left the context menu (U262)"
        );
        assert!(
            !labels(&component_entries).contains(&Message::MenuAddPanel),
            "a closed container is not an open creation target"
        );
        assert!(!labels(&component_entries).contains(&Message::MenuAddAccessory));
        assert!(!labels(&component_entries).contains(&Message::CmdUngroup), "a component converts, never ungroups");
        let group_entries = menu(&project, &flags, &[group], Subject::Node(group));
        assert!(labels(&group_entries).contains(&Message::CmdUngroup), "a group ungroups");
        // A closed product offers Open; the open one offers Close.
        let closed = menu(&project, &flags, &[product], Subject::Node(product));
        assert!(labels(&closed).contains(&Message::TreeOpenFrame));
        let open = menu_with_source(&project, &flags, &[product], Some(product), None, Subject::Node(product));
        assert!(labels(&open).contains(&Message::TreeCloseFrame));
        // Removed rows stay out of every kind.
        let mut all = vec![closed, open, group_entries, component_entries];
        for node in [shelf, object, camera, light, instance, drilling] {
            all.push(menu(&project, &flags, &[node], Subject::Node(node)));
        }
        for entries in all {
            for entry in &entries {
                assert!(!matches!(entry.action, NodeAction::FindInTree));
                assert!(!matches!(entry.action, NodeAction::Fill(_)));
            }
            assert!(!labels(&entries).contains(&Message::CmdNameByGeometry));
            assert!(!labels(&entries).contains(&Message::CmdConvertToGroup));
            assert!(!labels(&entries).contains(&Message::ToolVoid));
            assert!(!labels(&entries).contains(&Message::FindInTree));
            assert!(!labels(&entries).contains(&Message::TreeAddChild));
            assert!(!labels(&entries).contains(&Message::CmdInsertRecord));
            assert!(!labels(&entries).contains(&Message::CmdCreateFitting));
        }
    }

    #[test]
    fn level_exits_name_the_open_group_and_open_frame() {
        let (project, product, shelf, ..) = all_kinds();
        let flags = ViewFlags::default();
        let group = project.parent_of(shelf).expect("the shelf's group");
        let mut flags = flags;
        flags.set_locked(group, true);
        flags.set_locked(product, true);
        // A node inside an open group: Close group is enabled even on a locked group and edits nothing.
        let rows = entries(Subject::Node(shelf), &source(&project, &flags, &[shelf], Some(product), Some(group)));
        assert_eq!(
            labels(&rows),
            vec![
                Message::MenuParameters,
                Message::CmdRename,
                Message::TreeHide,
                Message::TreeLock,
                Message::TreeIsolate,
                Message::TreeCloseGroup,
                Message::CmdDuplicate,
                Message::CmdDelete,
            ],
            "the open group's exit leads its own section before the kind edits"
        );
        let close_group = rows
            .iter()
            .find(|entry| entry.action == NodeAction::CloseGroup { group })
            .expect("the open group offers its exit");
        assert_eq!(close_group.label, Message::TreeCloseGroup);
        assert!(close_group.enabled, "a view exit is enabled even when the group is locked");
        assert!(close_group.reason.is_none());

        // A closed frame offers Open frame, never Close frame.
        let closed_frame = sample_product_project();
        let closed = entries(
            Subject::Node(closed_frame.1),
            &source(&closed_frame.0, &ViewFlags::default(), &[closed_frame.1], None, None),
        );
        assert!(labels(&closed).contains(&Message::TreeOpenFrame));
        assert!(!labels(&closed).contains(&Message::TreeCloseFrame));

        // An open frame on a locked product: Close frame is live and quiet, and the creation rows
        // are refused on the locked target.
        let product_menu = entries(Subject::Node(product), &source(&project, &flags, &[product], Some(product), None));
        assert_eq!(
            labels(&product_menu),
            vec![
                Message::MenuParameters,
                Message::CmdRename,
                Message::TreeHide,
                Message::TreeUnlock,
                Message::TreeIsolate,
                Message::TreeCloseFrame,
                Message::MenuAddPanel,
                Message::MenuAddAccessory,
                Message::CmdDuplicate,
                Message::CmdDelete,
            ],
            "the open frame adds its two creation rows between the exit and its kind edits"
        );
        let close_frame = product_menu
            .iter()
            .find(|entry| entry.action == NodeAction::CloseProduct)
            .expect("the open frame offers its exit");
        assert_eq!(close_frame.label, Message::TreeCloseFrame);
        assert!(close_frame.enabled, "a view exit is enabled even when the frame is locked");
        assert!(close_frame.reason.is_none());
        assert!(!labels(&product_menu).contains(&Message::TreeOpenFrame));
        for label in [Message::MenuAddPanel, Message::MenuAddAccessory] {
            let row = product_menu.iter().find(|entry| entry.label == label).expect("creation row");
            assert!(!row.enabled, "a locked frame refuses its creation rows: {label:?}");
            assert_eq!(row.reason, Some(Message::MenuLocked));
        }

        let selection =
            entries(Subject::Node(shelf), &source(&project, &flags, &[shelf, id(3)], Some(product), Some(group)));
        assert_eq!(
            labels(&selection),
            vec![Message::TreeCloseGroup, Message::TreeCloseFrame, Message::CmdGroup, Message::CmdDeleteSelection,],
            "the selection menu leads with both level exits, then batch edits"
        );
        let empty = entries(Subject::Empty, &source(&project, &flags, &[], Some(product), Some(group)));
        assert_eq!(
            labels(&empty),
            vec![
                Message::TreeCloseGroup,
                Message::TreeCloseFrame,
                Message::MenuAddPanel,
                Message::MenuAddAccessory,
                Message::TreeShowAll,
            ],
            "empty space leads with level exits, then the open target's creation rows, then the view row"
        );
        let add_panel = empty.iter().find(|entry| entry.label == Message::MenuAddPanel).expect("Add panel");
        assert_eq!(add_panel.action, NodeAction::AddPanel { parent: group });
        let add_accessory = empty.iter().find(|entry| entry.label == Message::MenuAddAccessory).expect("Add accessory");
        assert_eq!(add_accessory.action, NodeAction::AddAccessory { parent: group });
        assert_eq!(empty.last().map(|entry| entry.section), Some(true), "the view row opens its own section");
        assert!(!empty[4].enabled, "nothing is hidden yet");
        assert_eq!(empty[4].reason, Some(Message::TreeShowAllNothing));

        // A closed group or no open frame leaves the exits out of every menu.
        let bare = entries(Subject::Empty, &source(&project, &ViewFlags::default(), &[], None, None));
        assert_eq!(labels(&bare), vec![Message::TreeShowAll], "no level exit without an open level");
        for lang in [Lang::En, Lang::Ru] {
            assert_eq!(
                Message::TreeOpenFrame.text(lang),
                match lang {
                    Lang::En => "Open frame",
                    Lang::Ru => "Открыть каркас",
                }
            );
            assert_eq!(
                Message::TreeCloseFrame.text(lang),
                match lang {
                    Lang::En => "Close frame",
                    Lang::Ru => "Закрыть каркас",
                }
            );
            assert_eq!(
                Message::TreeCloseGroup.text(lang),
                match lang {
                    Lang::En => "Close group",
                    Lang::Ru => "Закрыть группу",
                }
            );
        }
    }

    #[test]
    fn an_open_group_node_menu_offers_the_creation_rows_targeting_the_group() {
        let (mut project, product) = sample_product_project();
        let size = model::PanelNominalSize::new(millimetres(400), millimetres(300)).expect("a panel size");
        let first = project
            .add_panel(product, "First", size, None, millimetres(18), Placement::IDENTITY)
            .expect("a panel inside the product");
        let second = project
            .add_panel(product, "Second", size, None, millimetres(18), Placement::IDENTITY)
            .expect("a second panel inside the product");
        let group = project.group_nodes(&[first, second], "Group").expect("a group inside the product");
        let flags = ViewFlags::default();
        let open_group = menu_with_source(&project, &flags, &[group], Some(product), Some(group), Subject::Node(group));
        assert_eq!(
            labels(&open_group),
            vec![
                Message::MenuParameters,
                Message::CmdRename,
                Message::TreeHide,
                Message::TreeLock,
                Message::TreeIsolate,
                Message::TreeCloseGroup,
                Message::MenuAddPanel,
                Message::MenuAddAccessory,
                Message::CmdUngroup,
                Message::CmdDuplicate,
                Message::CmdDelete,
            ],
            "the open group offers Add panel and Add accessory for itself"
        );
        let add_panel = open_group.iter().find(|entry| entry.label == Message::MenuAddPanel).expect("Add panel");
        assert_eq!(add_panel.action, NodeAction::AddPanel { parent: group });
        assert!(add_panel.enabled, "an open frame receives a panel");
        let add_accessory =
            open_group.iter().find(|entry| entry.label == Message::MenuAddAccessory).expect("Add accessory");
        assert_eq!(add_accessory.action, NodeAction::AddAccessory { parent: group });
        assert!(add_accessory.enabled);

        // A closed group offers neither row, and the child inside it keeps its own menu.
        let closed = menu_with_source(&project, &flags, &[group], Some(product), None, Subject::Node(group));
        assert!(!labels(&closed).contains(&Message::MenuAddPanel));
        assert!(!labels(&closed).contains(&Message::MenuAddAccessory));
        assert!(!labels(&closed).contains(&Message::CmdCreateFitting));
        let child = entries(Subject::Node(first), &source(&project, &flags, &[first], Some(product), Some(group)));
        assert!(!labels(&child).contains(&Message::MenuAddPanel));
        assert!(!labels(&child).contains(&Message::MenuAddAccessory));
    }

    #[test]
    fn empty_space_targets_the_open_group_else_the_open_frame_and_needs_an_open_frame_for_panels() {
        let (project, product, shelf, ..) = all_kinds();
        let flags = ViewFlags::default();
        let group = project.parent_of(shelf).expect("group");
        let in_frame = entries(Subject::Empty, &source(&project, &flags, &[], Some(product), None));
        let add_panel = in_frame.iter().find(|entry| entry.label == Message::MenuAddPanel).expect("Add panel");
        assert_eq!(add_panel.action, NodeAction::AddPanel { parent: product });
        assert!(add_panel.enabled);
        let add_accessory =
            in_frame.iter().find(|entry| entry.label == Message::MenuAddAccessory).expect("Add accessory");
        assert_eq!(add_accessory.action, NodeAction::AddAccessory { parent: product });

        let in_group = entries(Subject::Empty, &source(&project, &flags, &[], Some(product), Some(group)));
        assert_eq!(
            in_group.iter().find(|entry| entry.label == Message::MenuAddPanel).map(|entry| &entry.action),
            Some(&NodeAction::AddPanel { parent: group })
        );
        assert_eq!(
            in_group.iter().find(|entry| entry.label == Message::MenuAddAccessory).map(|entry| &entry.action),
            Some(&NodeAction::AddAccessory { parent: group })
        );

        // An open group outside any open frame still offers the rows, but Add panel names why it
        // cannot fill a void with no open frame while Add accessory stays available.
        let outside = entries(Subject::Empty, &source(&project, &flags, &[], None, Some(group)));
        let add_panel = outside.iter().find(|entry| entry.label == Message::MenuAddPanel).expect("Add panel");
        assert!(!add_panel.enabled);
        assert_eq!(add_panel.reason, Some(Message::CreationNeedsProduct));
        let add_accessory =
            outside.iter().find(|entry| entry.label == Message::MenuAddAccessory).expect("Add accessory");
        assert!(add_accessory.enabled);
    }

    #[test]
    fn the_creation_rows_print_their_english_and_russian_words_and_draw_in_both_themes() {
        for lang in [Lang::En, Lang::Ru] {
            assert_eq!(
                Message::MenuAddPanel.text(lang),
                match lang {
                    Lang::En => "Add panel",
                    Lang::Ru => "Добавить панель",
                }
            );
            assert_eq!(
                Message::MenuAddAccessory.text(lang),
                match lang {
                    Lang::En => "Add accessory",
                    Lang::Ru => "Добавить аксессуар",
                }
            );
        }
        let (project, product, shelf, ..) = all_kinds();
        let flags = ViewFlags::default();
        let group = project.parent_of(shelf).expect("group");
        let menus = [
            entries(Subject::Node(product), &source(&project, &flags, &[product], Some(product), None)),
            entries(Subject::Empty, &source(&project, &flags, &[], Some(product), Some(group))),
        ];
        for preference in [egui::ThemePreference::Dark, egui::ThemePreference::Light] {
            for lang in [Lang::En, Lang::Ru] {
                let ctx = egui::Context::default();
                crate::theme::install_with(&ctx, preference, crate::theme::ThemePreset::GraphiteCopper, None);
                crate::set_language(&ctx, lang);
                for entries in &menus {
                    let rows = row_list(entries);
                    let mut width = 0.0_f32;
                    let mut texts = Vec::new();
                    let output = ctx.run_ui(Default::default(), |ui| {
                        width = menu::natural_width(ui, &rows).max(MENU_WIDTH);
                        let _ = show(ui, entries);
                    });
                    for clipped in &output.shapes {
                        collect_texts(&clipped.shape, &mut texts);
                    }
                    output.drop_without_applying_deltas();
                    let words: Vec<&str> = texts.iter().map(|(_, text)| text.as_str()).collect();
                    assert!(words.contains(&Message::MenuAddPanel.text(lang)), "{preference:?} {lang:?}: {words:?}");
                    assert!(
                        words.contains(&Message::MenuAddAccessory.text(lang)),
                        "{preference:?} {lang:?}: {words:?}"
                    );
                    assert!(
                        !words.contains(&Message::CmdCreateFitting.text(lang)),
                        "Create fitting is gone in {preference:?} {lang:?}"
                    );
                    for (rect, text) in texts {
                        assert!(
                            rect.right() <= width - menu::LABEL_GUTTER + 1.0,
                            "{preference:?} {lang:?}: `{text}` is clipped by the {width} pt popup"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn show_all_is_disabled_with_a_reason_until_something_is_hidden() {
        let project = sample_project();
        let mut flags = ViewFlags::default();
        let empty = entries(Subject::Empty, &source(&project, &flags, &[], None, None));
        assert_eq!(labels(&empty), vec![Message::TreeShowAll]);
        assert!(!empty[0].enabled);
        assert_eq!(empty[0].reason, Some(Message::TreeShowAllNothing));
        assert!(!empty[0].section, "a leading row draws no separator");
        flags.set_hidden(id(2), true);
        let hidden = entries(Subject::Empty, &source(&project, &flags, &[], None, None));
        assert!(hidden[0].enabled, "Show all is live once a node is hidden");
        assert_eq!(hidden[0].reason, Some(Message::TreeShowAllHint));
        // Root is not reachable from the tree, but the empty view answers the same if something names it.
        assert_eq!(labels(&menu(&project, &flags, &[], Subject::Root)), vec![Message::TreeShowAll]);
    }

    #[test]
    fn the_selection_menu_offers_batch_edits_only_and_deletes_last() {
        let project = sample_project();
        let flags = ViewFlags::default();
        // Two siblings can group; the pointer is on one of them.
        let selection = [id(2), id(3)];
        let entries = menu(&project, &flags, &selection, Subject::Node(id(2)));
        assert_eq!(labels(&entries), vec![Message::CmdGroup, Message::CmdDeleteSelection]);
        assert_eq!(entries[0].id, Some("node.group"));
        assert_eq!(entries[0].action, NodeAction::Group { nodes: selection.to_vec() });
        assert_eq!(entries[1].id, Some("node.delete.many"));
        assert_eq!(entries[1].action, NodeAction::DeleteSelection { nodes: selection.to_vec() });
        assert!(entries[1].action.is_destructive());
        assert!(entries.iter().all(|entry| !matches!(
            entry.action,
            NodeAction::Parameters { .. }
                | NodeAction::Rename { .. }
                | NodeAction::SetHidden { .. }
                | NodeAction::Duplicate { .. }
                | NodeAction::Delete { .. }
        )));
        // A pointer not on a member is that node's own menu, not the selection menu.
        let other = menu(&project, &flags, &selection, Subject::Node(id(4)));
        assert!(labels(&other).contains(&Message::MenuParameters));
        assert!(!labels(&other).contains(&Message::CmdDeleteSelection));
    }

    #[test]
    fn a_locked_node_refuses_every_edit_row_and_keeps_the_view_rows_live() {
        let project = with_class(sample_project(), id(2), ClassCode::HORIZONTAL_PANEL);
        let mut flags = ViewFlags::default();
        flags.set_locked(id(2), true);
        let entries = menu(&project, &flags, &[id(2)], Subject::Node(id(2)));
        let by_label = |label: Message| entries.iter().find(|entry| entry.label == label).expect("a row");
        assert!(by_label(Message::MenuParameters).enabled, "parameters is a view entry");
        for label in [Message::CmdRename, Message::FillMethodShape, Message::CmdDuplicate, Message::CmdDelete] {
            let row = by_label(label);
            assert!(!row.enabled, "`{}` is refused on a locked node", label.text(Lang::En));
            assert_eq!(row.reason, Some(Message::MenuLocked));
        }
        assert!(by_label(Message::TreeUnlock).enabled, "the padlock flips back");
        assert!(by_label(Message::TreeHide).enabled);
        assert!(by_label(Message::TreeIsolate).enabled);

        // The same guard disables the batch edits when one member is locked.
        flags.set_locked(id(3), true);
        let selection = menu(&project, &flags, &[id(2), id(3)], Subject::Node(id(2)));
        for entry in selection {
            assert!(!entry.enabled, "`{}` refused", entry.label.text(Lang::En));
            assert_eq!(entry.reason, Some(Message::MenuLocked));
        }
    }

    #[test]
    fn a_container_keeps_its_kind_edits_before_duplicate() {
        let mut project = sample_project();
        let root = project.root().id();
        let group = project.group_nodes(&[id(2), id(3)], "Group").expect("a group");
        let flags = ViewFlags::default();
        let group_entries = menu(&project, &flags, &[group], Subject::Node(group));
        let words = labels(&group_entries);
        let ungroup = words.iter().position(|label| *label == Message::CmdUngroup).expect("ungroup");
        let duplicate = words.iter().position(|label| *label == Message::CmdDuplicate).expect("duplicate");
        assert!(ungroup < duplicate, "kind edits end with Duplicate: {words:?}");
        assert_eq!(words.last().copied(), Some(Message::CmdDelete), "Delete is last");

        // Move to group appears on the container that can receive the selection.
        let drawer = id(3);
        let move_entries = menu(&project, &flags, &[id(2)], Subject::Node(drawer));
        let reparent = move_entries
            .iter()
            .find(|entry| entry.id == Some("node.reparent"))
            .expect("the container offers Move to group");
        assert_eq!(reparent.action, NodeAction::Reparent { nodes: vec![id(2)], parent: drawer, index: None });
        // A component is not offered Ungroup, and no container menu offers Create fitting (U262).
        let component = menu(&project, &flags, &[drawer], Subject::Node(drawer));
        assert!(!labels(&component).contains(&Message::CmdCreateFitting));
        assert!(!labels(&component).contains(&Message::CmdUngroup));
        let _ = root;
    }

    #[test]
    fn every_context_menu_row_is_reachable_from_some_subject() {
        let (mut project, product) = sample_product_project();
        project = with_class(project, id(2), ClassCode::HORIZONTAL_PANEL);
        let group = project.group_nodes(&[id(2), id(3)], "Group").expect("a group");
        let flags = ViewFlags::default();
        let drawer = id(3);
        let scenes: Vec<(Subject, Vec<Id>)> = vec![
            (Subject::Node(id(2)), vec![id(2)]),
            (Subject::Node(id(2)), vec![id(2), drawer]),
            (Subject::Node(drawer), vec![id(2)]),
            (Subject::Node(group), vec![group]),
            (Subject::Node(product), vec![product]),
        ];
        for row in inventory::in_place(Place::ContextMenu) {
            assert!(
                scenes.iter().any(|(subject, selection)| {
                    entries(*subject, &source(&project, &flags, selection, Some(product), Some(group)))
                        .iter()
                        .any(|entry| entry.id == Some(row.id))
                }),
                "`{}` is declared for a context menu that never draws it",
                row.id
            );
        }
    }

    #[test]
    fn command_menus_use_the_same_rows_and_end_with_finish() {
        let wall = PanelBuild {
            class: ClassCode::BACK_PANEL,
            mode: model::FillMode::Fit,
            overlay: false,
            spread: FillSpread::Even,
        };
        let entries = entries(
            Subject::Empty,
            &MenuSource { fill: Some(wall), ..source(&sample_project(), &ViewFlags::default(), &[], None, None) },
        );
        let labels = labels(&entries);
        assert_eq!(labels.last().copied(), Some(Message::FillFinish), "Finish is the last row");
        let spread = entries.iter().find(|entry| entry.label == Message::FillSpreadEven).expect("spread switch");
        assert_eq!(spread.mark, Mark::Switch(true));
        assert_eq!(spread.action, NodeAction::Fill(FillPick::Spread(FillSpread::One)));
        let shelf = entries.iter().find(|entry| entry.label == Message::ToolShelf).expect("class row");
        assert_eq!(shelf.mark, Mark::Chosen(false));
        let wall_row = entries.iter().find(|entry| entry.label == Message::ToolWall).expect("class row");
        assert_eq!(wall_row.mark, Mark::Chosen(true));
        // Alternatives come before the switch and Finish last.
        let spread_at = labels.iter().position(|label| *label == Message::FillSpreadEven).unwrap();
        let overlay_at = labels.iter().position(|label| *label == Message::FillMountOverlay).unwrap();
        assert!(overlay_at < spread_at, "mounting alternatives precede the switch: {labels:?}");
    }

    #[test]
    fn every_menu_label_fits_the_measured_width_in_both_languages() {
        let (project, product, shelf, ..) = all_kinds();
        let flags = ViewFlags::default();
        let group = project.parent_of(shelf).expect("group");
        let menus = vec![
            entries(Subject::Node(shelf), &source(&project, &flags, &[shelf], Some(product), Some(group))),
            entries(Subject::Node(product), &source(&project, &flags, &[product], Some(product), None)),
            entries(Subject::Node(shelf), &source(&project, &flags, &[shelf, id(3)], Some(product), Some(group))),
            entries(Subject::Empty, &source(&project, &flags, &[], Some(product), Some(group))),
        ];
        let mut widths = Vec::new();
        for lang in [Lang::En, Lang::Ru] {
            let ctx = egui::Context::default();
            crate::theme::install(&ctx);
            crate::set_language(&ctx, lang);
            for entries in &menus {
                let rows = row_list(entries);
                let mut width = 0.0_f32;
                let mut texts = Vec::new();
                let output = ctx.run_ui(Default::default(), |ui| {
                    width = menu::natural_width(ui, &rows).max(MENU_WIDTH);
                    let _ = show(ui, entries);
                });
                for clipped in &output.shapes {
                    collect_texts(&clipped.shape, &mut texts);
                }
                output.drop_without_applying_deltas();
                assert!(width >= MENU_WIDTH, "the measured width keeps its minimum in {lang:?}: {width}");
                assert!(texts.len() >= entries.len(), "every row drew its words");
                for (rect, text) in texts {
                    assert!(
                        rect.right() <= width - menu::LABEL_GUTTER + 1.0,
                        "{lang:?}: `{text}` ends at {} past the {width} pt popup",
                        rect.right()
                    );
                }
                widths.push(width);
            }
        }
        // The longest EN/RU rows fit inside the measured width.
        assert!(widths.iter().all(|width| *width >= MENU_WIDTH && *width <= 260.0), "bounded widths: {widths:?}");
        // A long sentence widens the popup past the 178 pt minimum in both languages, and still fits.
        for lang in [Lang::En, Lang::Ru] {
            let ctx = egui::Context::default();
            crate::theme::install(&ctx);
            crate::set_language(&ctx, lang);
            let long = [Entry {
                id: None,
                label: Message::TreeShowAllHint,
                action: NodeAction::ShowAll,
                enabled: true,
                reason: None,
                section: false,
                mark: Mark::None,
            }];
            let rows = row_list(&long);
            let mut width = 0.0_f32;
            let mut texts = Vec::new();
            let output = ctx.run_ui(Default::default(), |ui| {
                width = menu::natural_width(ui, &rows).max(MENU_WIDTH);
                let _ = show(ui, &long);
            });
            for clipped in &output.shapes {
                collect_texts(&clipped.shape, &mut texts);
            }
            output.drop_without_applying_deltas();
            assert!(width > MENU_WIDTH, "{lang:?}: a long label widens the popup: {width}");
            for (rect, text) in texts {
                assert!(rect.right() <= width - menu::LABEL_GUTTER + 1.0, "{lang:?}: `{text}` fits");
            }
        }
    }

    #[test]
    fn the_richest_menu_fits_a_640_by_480_window_at_the_bottom_corner() {
        let (project, product, shelf, ..) = all_kinds();
        let flags = ViewFlags::default();
        let group = project.parent_of(shelf).expect("group");
        let entries = entries(Subject::Node(shelf), &source(&project, &flags, &[shelf], Some(product), Some(group)));
        assert!(entries.len() <= 9, "the menu stays bounded: {}", entries.len());
        let viewport = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(640.0, 480.0));
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        crate::set_language(&ctx, Lang::En);
        let mut menu = ContextMenu::default();
        menu.open(Subject::Node(shelf), pos2(620.0, 460.0), Some(group));
        let selection = [shelf];
        let source = source(&project, &flags, &selection, Some(product), Some(group));
        let input = RawInput { screen_rect: Some(viewport), ..Default::default() };
        let output = ctx.run_ui(input, |ui| {
            let _ = menu.show(ui, viewport, &source, 100);
        });
        output.drop_without_applying_deltas();
        let rect = menu.rect().expect("the first frame drew the menu");
        assert!(viewport.contains_rect(rect), "the menu is pulled inside 640x480: {rect:?}");
        assert!(rect.height() <= 480.0 && rect.width() <= 640.0);
    }

    #[test]
    fn view_rows_leave_no_revision_no_undo_and_the_pointer_never_selects() {
        let mut session = engine::Session::with_directory(sample_project(), testkit::sample_catalog());
        let revision = session.project().revision();
        let mut editor = cached_editor();
        for action in [
            NodeAction::Parameters { node: id(2) },
            NodeAction::SetHidden { node: id(2), hidden: true },
            NodeAction::SetHidden { node: id(2), hidden: false },
            NodeAction::SetLocked { node: id(2), locked: true },
            NodeAction::SetLocked { node: id(2), locked: false },
            NodeAction::Isolate { node: id(2) },
            NodeAction::ShowAll,
            NodeAction::OpenProduct { node: id(1) },
        ] {
            let _ = editor.apply_node_action(&mut session, action, Lang::En);
        }
        assert_eq!(session.project().revision(), revision, "view rows write no revision");
        assert!(!session.can_undo(), "and leave no undo entry");
    }

    fn cached_editor() -> crate::Editor {
        crate::Editor::new()
    }

    #[test]
    fn a_right_click_does_not_select_and_escape_or_outside_press_closes() {
        let project = sample_project();
        let flags = ViewFlags::default();
        let selection = [id(2)];
        let source = source(&project, &flags, &selection, None, None);
        let viewport = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(800.0, 600.0));
        let mut menu = ContextMenu::default();
        menu.open(Subject::Node(id(2)), pos2(100.0, 100.0), None);
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        crate::set_language(&ctx, Lang::En);
        let run = |menu: &mut ContextMenu, events: Vec<Event>| {
            let input = RawInput { screen_rect: Some(viewport), events, ..Default::default() };
            let mut chosen = None;
            let output = ctx.run_ui(input, |ui| {
                chosen = menu.show(ui, viewport, &source, 100);
            });
            output.drop_without_applying_deltas();
            chosen
        };
        run(&mut menu, Vec::new());
        let rect = menu.rect().expect("the menu drew");
        // A press outside closes it and runs nothing.
        let outside = Event::PointerButton {
            pos: pos2(700.0, 500.0),
            button: PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        };
        let events = vec![Event::PointerMoved(pos2(700.0, 500.0)), outside.clone()];
        assert_eq!(run(&mut menu, events), None);
        assert!(!menu.is_open(), "an outside press dismisses the menu");

        // Escape closes it too.
        menu.open(Subject::Node(id(2)), pos2(100.0, 100.0), None);
        run(&mut menu, Vec::new());
        let escape = Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        assert_eq!(run(&mut menu, vec![escape]), None);
        assert!(!menu.is_open(), "Escape closes the menu");

        // A press on the first row runs it and closes the menu.
        menu.open(Subject::Node(id(2)), pos2(100.0, 100.0), None);
        run(&mut menu, Vec::new());
        let mut texts = Vec::new();
        {
            let input = RawInput { screen_rect: Some(viewport), ..Default::default() };
            let output = ctx.run_ui(input, |ui| {
                let _ = menu.show(ui, viewport, &source, 100);
            });
            for clipped in &output.shapes {
                collect_texts(&clipped.shape, &mut texts);
            }
            output.drop_without_applying_deltas();
        }
        let target = texts
            .iter()
            .find(|(_, text)| *text == Message::MenuParameters.text(Lang::En))
            .map(|(rect, _)| rect.center())
            .expect("the first row was drawn");
        let press = |pressed: bool| Event::PointerButton {
            pos: target,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run(&mut menu, vec![Event::PointerMoved(target)]);
        run(&mut menu, vec![press(true)]);
        let chosen = run(&mut menu, vec![press(false)]);
        assert_eq!(chosen, Some(NodeAction::Parameters { node: id(2) }));
        assert!(!menu.is_open(), "choosing closes the menu");
        let _ = rect;
    }

    #[test]
    fn parameters_and_rename_select_and_ask_for_the_inspector_as_view_state() {
        let mut session = engine::Session::with_directory(sample_project(), testkit::sample_catalog());
        let revision = session.project().revision();
        let mut editor = cached_editor();
        editor.apply_node_action(&mut session, NodeAction::Parameters { node: id(2) }, Lang::En).expect("parameters");
        assert_eq!(editor.selected_node(), Some(id(2)));
        assert!(editor.take_inspector_reveal(), "Parameters reveals the inspector card");
        editor.apply_node_action(&mut session, NodeAction::Rename { node: id(2) }, Lang::En).expect("rename");
        assert_eq!(editor.selected_node(), Some(id(2)));
        assert!(editor.take_inspector_reveal(), "Rename reveals the inspector too");
        assert_eq!(session.project().revision(), revision, "neither row writes a document");
        assert!(!session.can_undo(), "and neither leaves an undo entry");
    }

    #[test]
    fn duplicate_selects_the_copy_and_hands_it_to_the_object_move() {
        let mut session = engine::Session::with_directory(sample_project(), testkit::sample_catalog());
        let mut editor = cached_editor();
        editor.apply_node_action(&mut session, NodeAction::Duplicate { node: id(2) }, Lang::En).expect("duplicate");
        let copy = editor.selected_node().expect("the copy is selected");
        assert_ne!(copy, id(2));
        assert_eq!(editor.take_mode_request(), Some(crate::transform::TransformMode::Object));
        let carry = editor.take_duplicate_carry().expect("the shell takes the copy to carry it");
        assert_eq!(carry.node, copy, "the carry moves the new copy");
        assert_eq!(carry.previous_selection, Vec::<Id>::new(), "the prior selection is kept for a rollback");
        assert!(session.cancel_edit(carry.scope), "the copy and its scope roll back together");
        assert!(session.project().node(copy).is_none(), "a cancelled duplicate leaves no copy");
        assert!(!session.can_undo(), "and no undo entry");
    }

    #[test]
    fn a_locked_panel_build_is_refused_before_dispatch_and_leaves_no_undo() {
        let session_project = with_class(sample_project(), id(2), ClassCode::HORIZONTAL_PANEL);
        let mut session = engine::Session::with_directory(session_project, testkit::sample_catalog());
        let mut editor = cached_editor();
        editor.set_locked(id(2), true);
        let before = session.project().revision();
        let refusal = editor
            .apply_node_action(
                &mut session,
                NodeAction::PanelBuild { panel: id(2), mode: model::FillMode::Shape },
                Lang::En,
            )
            .expect_err("the locked panel refuses its build edit");
        assert!(refusal.contains("locked") || refusal.contains("заблокирован"), "{refusal}");
        assert_eq!(session.project().revision(), before, "the refusal writes nothing");
        assert!(!session.can_undo(), "and adds no undo entry");
    }

    #[test]
    fn close_group_is_view_state_and_selects_the_group_from_a_child_selection() {
        let mut project = sample_project();
        let group = project.group_nodes(&[id(2), id(3)], "Group").expect("a group");
        let mut session = engine::Session::with_directory(project.clone(), testkit::sample_catalog());
        let mut editor = cached_editor();
        let revision = session.project().revision();
        // Opening a group is view state; close it through the menu action while a child is selected.
        editor.select_node(Some(id(2)));
        editor.enter_group(&mut session, group);
        assert!(editor.open_containers().contains(&group), "the group opened");
        editor.select_node(Some(id(2)));
        editor.apply_node_action(&mut session, NodeAction::CloseGroup { group }, Lang::En).expect("close group");
        assert!(!editor.open_containers().contains(&group), "the group closed");
        assert_eq!(editor.selected_node(), Some(group), "a selection inside it moves to the group");
        assert_eq!(session.project().revision(), revision, "closing touches no document");
        assert!(!session.can_undo(), "and leaves no undo entry");
        assert!(!editor.close_group(session.project(), group), "closing a closed group does nothing");
        // A selection on the group itself stays on it, and the arm state is untouched.
        editor.enter_group(&mut session, group);
        editor.select_node(Some(group));
        let parent = editor.creation_parent();
        assert!(editor.close_group(session.project(), group));
        assert_eq!(editor.selected_node(), Some(group), "a selection on the group stays on the group");
        assert_eq!(editor.creation_parent(), parent, "a view exit touches no arm");
    }

    #[test]
    fn close_frame_is_view_state_and_no_ops_without_an_open_frame() {
        let (project, product) = sample_product_project();
        let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
        let mut editor = cached_editor();
        let revision = session.project().revision();
        editor.apply_node_action(&mut session, NodeAction::OpenProduct { node: product }, Lang::En).expect("open");
        assert_eq!(session.active_product(), Some(product));
        assert_eq!(editor.creation_target(session.project()), product, "opening arms the frame");
        editor.apply_node_action(&mut session, NodeAction::CloseProduct, Lang::En).expect("close");
        assert_eq!(session.active_product(), None, "Close frame closes the open frame");
        assert_eq!(editor.creation_target(session.project()), session.project().root().id());
        assert_eq!(session.project().revision(), revision, "closing touches no document");
        assert!(!session.can_undo(), "and leaves no undo entry");

        // With no frame open the same action changes nothing — the arm stays armed.
        let container = id(3);
        assert!(editor.arm_creation(session.project(), container), "a container can receive the next part");
        editor.apply_node_action(&mut session, NodeAction::CloseProduct, Lang::En).expect("no-op close");
        assert_eq!(editor.creation_parent(), Some(container), "no open frame, no arm dropped");
        assert_eq!(session.active_product(), None);
        assert_eq!(session.project().revision(), revision);
        assert!(!session.can_undo());
    }

    fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(Rect, String)>) {
        match shape {
            egui::epaint::Shape::Text(text) => {
                out.push((Rect::from_min_size(text.pos, text.galley.size()), text.galley.text().to_owned()));
            }
            egui::epaint::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect_texts(shape, out);
                }
            }
            _ => {}
        }
    }
}
