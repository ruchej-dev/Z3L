//! The scene tree.
//!
//! The tree mirrors the document hierarchy: containers contain panels and other containers. A panel
//! is an atomic leaf, so it is never shown with children and can never be ungrouped. A container is
//! an ordinary group or a furniture component; the component badge and its furniture type come from
//! the node's properties. Selection is view state and is shared with the viewport.
//!
//! The top level reads by meaning and not by container (ADR 0287): the document's root draws no row,
//! and its children are gathered under the elements of the top, the elements of the bottom, the long
//! parts and everything else. A group is presentation only — it has no document id, writes no
//! revision and leaves no undo entry — and a product's own parts stay inside the product.
//!
//! Every row carries the session's eye and padlock. They are view state keyed by node `Id` (ADR
//! 0065), so the tree writes them directly instead of dispatching a command; a hidden subtree is
//! skipped by both the scene builder and picking, and a locked node is refused a drag and a
//! destructive edit by the shell.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;

use egui::collapsing_header::CollapsingState;
use egui::{Align, Align2, Color32, CornerRadius, FontId, RichText, Sense, Ui, Vec2};
use engine::Session;
use model::{Container, GeometryKind, Id, ItemId, Mount, Node, Panel, Project, StructuralKind, Supply};
use text::{Lang, Message};

use crate::icons;
use crate::node_actions::{MenuRequest, NodeAction, Subject};
use crate::theme;
use crate::view_flags::ViewFlags;

/// The glyph size of a row's visibility and lock toggles, in points.
const TOGGLE_GLYPH: f32 = 16.0;

/// The cell a toggle owns at the right of a row.
///
/// Wide enough for the caption of an asset that is still a placeholder, so the four labels do not
/// resize the row as they swap.
const TOGGLE_CELL: f32 = 34.0;

/// The face size of a toggle whose asset is still an empty placeholder.
const TOGGLE_TEXT_SIZE: f32 = 9.0;

/// How one click changes the selection: the plain click and its two modifiers.
///
/// The list is a document-wide habit rather than a tree or a viewport one, so the tree and the
/// viewport both read their modifiers here instead of each deciding what Ctrl means (U102).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pick {
    /// A plain click: the selection becomes exactly the picked node.
    #[default]
    Replace,
    /// Shift: the node joins the end of the order, or leaves when it is already selected.
    Add,
    /// Ctrl (⌘ on macOS, so the same finger on every platform): the node leaves and nothing else
    /// changes. It wins when both modifiers are held, because it is the one that cannot be undone
    /// by a slip of the other key.
    Remove,
}

impl Pick {
    /// Reads the modifiers a click reported.
    pub fn from_modifiers(modifiers: &egui::Modifiers) -> Self {
        if modifiers.ctrl || modifiers.command {
            Self::Remove
        } else if modifiers.shift {
            Self::Add
        } else {
            Self::Replace
        }
    }
}

/// The egui id of the scene tree's search field, so the shell can give it keyboard focus for an
/// assistant `ui_action` (J37).
pub const TREE_SEARCH_ID: &str = "scene_tree_search";

/// What the scene tree's search field and filters narrow the rows to (U182).
///
/// The state is the tab's view state, never document data: a search or a filter changes what the
/// tree draws and writes no revision, no undo entry and no hidden flag. An empty filter shows the
/// whole tree; any criterion keeps the matching nodes and their ancestors so a match inside a
/// collapsed or filtered container still stands under the path to it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// A substring the node's name must contain, compared without case.
    pub search: String,
    /// Only nodes of this structural kind (`panel`, `container`, `object`, ...).
    pub kind: Option<StructuralKind>,
    /// Only objects of this geometry kind (`path`, `asset`, `feature`, `primitive`).
    pub geometry: Option<GeometryKind>,
    /// Only panels and objects that carry no render material.
    pub missing_material: bool,
    /// Only nodes hidden by the session's hidden flags, own or an ancestor's.
    pub hidden: bool,
}

impl Filter {
    /// Whether the filter names no criterion, so every node is shown.
    pub fn is_empty(&self) -> bool {
        self.search.trim().is_empty()
            && self.kind.is_none()
            && self.geometry.is_none()
            && !self.missing_material
            && !self.hidden
    }

    /// Whether `id` passes every criterion the filter names.
    pub fn matches(&self, project: &Project, flags: &ViewFlags, id: Id) -> bool {
        if id == project.root().id() {
            return false;
        }
        let search = self.search.trim().to_lowercase();
        if !search.is_empty() {
            let name = project.node(id).map(Node::name).unwrap_or_default();
            if !name.to_lowercase().contains(&search) {
                return false;
            }
        }
        if let Some(kind) = self.kind
            && structural_kind(project, id) != Some(kind)
        {
            return false;
        }
        if let Some(geometry) = self.geometry
            && project.geometry_kind(id) != Some(geometry)
        {
            return false;
        }
        if self.missing_material && !(project.takes_render_material(id) && project.node_render_material(id).is_none()) {
            return false;
        }
        if self.hidden && !flags.hides(project, id) {
            return false;
        }
        true
    }
}

/// The structural kind of one node, for the tree's kind filter.
fn structural_kind(project: &Project, id: Id) -> Option<StructuralKind> {
    if project.panel(id).is_some() {
        Some(StructuralKind::Panel)
    } else if project.is_array(id) {
        Some(StructuralKind::Array)
    } else if project.is_container(id) {
        Some(StructuralKind::Container)
    } else if project.object(id).is_some() {
        Some(StructuralKind::Object)
    } else if project.camera(id).is_some() {
        Some(StructuralKind::Camera)
    } else if project.light(id).is_some() {
        Some(StructuralKind::Light)
    } else if project.instance(id).is_some() {
        Some(StructuralKind::Instance)
    } else if project.drilling(id).is_some() {
        Some(StructuralKind::Drilling)
    } else {
        None
    }
}

/// The nodes the tree keeps while a filter stands: every match and all its ancestors, so a match
/// is drawn under the path to it.
fn kept_ids(project: &Project, flags: &ViewFlags, filter: &Filter) -> HashSet<Id> {
    let root = project.root().id();
    let mut keep = HashSet::new();
    for entry in project.node_entries() {
        if entry.id == root || !filter.matches(project, flags, entry.id) {
            continue;
        }
        let mut current = entry.id;
        for _ in 0..=Project::MAX_ASSEMBLY_DEPTH {
            if !keep.insert(current) {
                break;
            }
            match project.parent_of(current) {
                Some(parent) if current != root => current = parent,
                _ => break,
            }
        }
    }
    keep
}

/// The selected document nodes, in click order, and the one joint a click may name instead.
///
/// A joint is a record of the project and not a node, so it cannot stand in the node list: the
/// selection keeps it beside the list and drops it the moment a node is picked. That is what lets a
/// click on a joint's line in the viewport reach the card the joint belongs to (U159).
#[derive(Debug, Default)]
pub(crate) struct Selection {
    ids: Vec<Id>,
    /// The joint a click named, which clears every node selection.
    joint: Option<Id>,
}

impl Selection {
    /// The node whose card is shown and whose context actions are enabled.
    pub(crate) fn primary(&self) -> Option<Id> {
        self.ids.last().copied()
    }

    /// The joint a click named, when one is selected instead of a node.
    pub(crate) fn joint(&self) -> Option<Id> {
        self.joint
    }

    /// All selected node ids, oldest first.
    pub(crate) fn ids(&self) -> &[Id] {
        &self.ids
    }

    /// Whether the node is selected.
    pub(crate) fn contains(&self, id: Id) -> bool {
        self.ids.contains(&id)
    }

    /// Replaces the selection with one node.
    pub(crate) fn replace(&mut self, id: Id) {
        self.joint = None;
        self.ids.clear();
        self.ids.push(id);
    }

    /// Replaces the selection with several nodes, in the given order.
    pub(crate) fn replace_all(&mut self, ids: Vec<Id>) {
        self.joint = None;
        self.ids = ids;
    }

    /// Empties the selection.
    pub(crate) fn clear(&mut self) {
        self.joint = None;
        self.ids.clear();
    }

    /// Adds the node at the end of the order, or removes it when it is already selected.
    ///
    /// The toggle is what Shift does: a second Shift-click on the same node takes it back out, so a
    /// member added by mistake is one modifier away from leaving.
    pub(crate) fn toggle(&mut self, id: Id) {
        self.joint = None;
        if let Some(index) = self.ids.iter().position(|selected| *selected == id) {
            self.ids.remove(index);
        } else {
            self.ids.push(id);
        }
    }

    /// Removes the node and leaves every other member where it is.
    pub(crate) fn remove(&mut self, id: Id) {
        self.joint = None;
        self.ids.retain(|selected| *selected != id);
    }

    /// Applies one click, with the modifier it carried, to the node it picked.
    pub(crate) fn pick(&mut self, id: Id, pick: Pick) {
        match pick {
            Pick::Replace => self.replace(id),
            Pick::Add => self.toggle(id),
            Pick::Remove => self.remove(id),
        }
    }

    /// Selects one joint, which is never a member of a node selection.
    ///
    /// A joint is not a node: it has no body to add to a set and no action that takes several of
    /// them, so every modifier picks it alone. The click that picks a joint clears the nodes, exactly
    /// as a click on a node clears the joint.
    pub(crate) fn pick_joint(&mut self, joint: Id) {
        self.ids.clear();
        self.joint = Some(joint);
    }

    /// Drops ids that no longer exist, for example after undo or delete.
    pub(crate) fn retain_existing(&mut self, project: &Project) {
        self.ids.retain(|id| project.contains_node(*id));
        if self.joint.is_some_and(|joint| project.connection(joint).is_none()) {
            self.joint = None;
        }
    }

    /// Selects the first panel in depth-first order.
    pub(crate) fn select_first_panel(&mut self, project: &Project) {
        if let Some(panel) = first_panel(project.root()) {
            self.replace(panel);
        }
    }
}

/// The meaning groups the tree's top level reads by, in the order they are drawn.
///
/// A group is presentation: it owns no document id, and opening or closing one changes nothing but
/// the view. The room's own objects have no class family yet, so their group appears the day the
/// registry holds one (`plan/questions.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    /// Products whose class mounts on a wall.
    Top,
    /// Products that stand on the floor.
    Bottom,
    /// Parts cut to length from linear stock: a worktop, a plinth, a wall panel.
    Long,
    /// Objects, groups, cameras, lights and any class this build does not answer.
    Other,
}

impl Group {
    /// Every group, in the order the tree draws them.
    const ALL: [Self; 4] = [Self::Top, Self::Bottom, Self::Long, Self::Other];

    /// The group's words.
    fn label(self) -> Message {
        match self {
            Self::Top => Message::TreeGroupTop,
            Self::Bottom => Message::TreeGroupBottom,
            Self::Long => Message::TreeGroupLong,
            Self::Other => Message::TreeGroupOther,
        }
    }

    /// The group's slot in the persistent ids it keeps its open state under.
    fn slot(self) -> u32 {
        match self {
            Self::Top => 0,
            Self::Bottom => 1,
            Self::Long => 2,
            Self::Other => 3,
        }
    }
}

/// The group a root-level node belongs to, read from its class traits and never from a name.
///
/// A wall product goes to the top and a floor product to the bottom; a part supplied from linear
/// stock is a long part whatever its body is; anything else — a group, an object, a camera, a light,
/// a class this build does not carry — is *Other*. A title a maker types therefore cannot move a part
/// from one group to another (ADR 0287).
fn group_of(project: &Project, node: &Node) -> Group {
    let traits = project.class(node.id()).and_then(|class| class.traits());
    match traits {
        Some(traits) if traits.mount() == Some(Mount::Wall) => Group::Top,
        Some(traits) if traits.mount() == Some(Mount::Floor) => Group::Bottom,
        Some(traits) if traits.supply() == Supply::MadeFromLinear => Group::Long,
        _ => Group::Other,
    }
}

/// Draws the tree, returning the actions the user requested.
///
/// The tree owns no toolbar and no heading: the surface it sits on draws its own header, and every
/// node action is reached from the row's context menu. The one multi-node action, grouping, is
/// offered there while two or more nodes are selected.
/// The interior asset section's view state: the name being typed, the open semantic folder and the
/// inline promotion form (N45). It is view state, never document data.
#[derive(Clone, Debug, Default)]
pub struct AssetPanel {
    /// The name the next saved asset takes.
    pub name: String,
    /// The semantic folder the list shows and the next save files under; `None` is every folder.
    pub folder: Option<String>,
    /// The asset whose inline promotion form is open.
    pub promote_open: Option<ItemId>,
    /// The package the promotion writes into.
    pub promote_package: Option<String>,
    /// The kind code of the new record.
    pub promote_kind: Option<u16>,
    /// The name of the new record.
    pub promote_name: String,
    /// The slug of the new record.
    pub promote_slug: String,
}

/// What the asset section asks the editor or the shell to do (N45).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssetAction {
    /// Save the current selection as one origin-zero asset under this name and folder.
    Save {
        /// The asset's name.
        name: String,
        /// The semantic folder slug.
        folder: String,
    },
    /// Arm the insertion tool with this asset.
    Insert {
        /// The asset's id.
        item: ItemId,
    },
    /// Promote this asset to a nomenclature item in the named package and kind.
    Promote {
        /// The asset to promote.
        asset: ItemId,
        /// The workshop package folder the new item lands in.
        package: String,
        /// The kind of the new record.
        kind: catalog::KindCode,
        /// The name of the new record.
        name: String,
        /// The slug of the new record.
        slug: String,
    },
}

/// What one tree frame returned: the node actions, the asset section's requests and a right-click
/// menu request the shell opens on the one shared context-menu host (U253).
#[derive(Clone, Debug, Default)]
pub(crate) struct TreeOutcome {
    pub(crate) actions: Vec<NodeAction>,
    pub(crate) assets: Vec<AssetAction>,
    pub(crate) menu: Option<MenuRequest>,
    /// The live drag destination named for the status bar, in the active language (X178).
    pub(crate) drag_hint: Option<String>,
}

/// The view state one tree frame draws with: the armed boolean's base, the optional reveal
/// request (U187) and the open container levels the node menu's *Close group* row resolves from
/// (U254).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TreeView<'a> {
    /// The base ring of an armed boolean, marked in the base ink (X99).
    pub(crate) base: Option<Id>,
    /// The node to reveal this frame: its ancestors open and its row scrolls into view (U187).
    pub(crate) reveal: Option<Id>,
    /// The session's open container levels, for the context menu's level exit.
    pub(crate) open: Option<&'a HashSet<Id>>,
}

/// The interior asset section's state and the package choices its promotion form offers (N45).
pub(crate) struct TreeExtras<'a> {
    pub(crate) assets: &'a mut AssetPanel,
    pub(crate) packages: &'a [String],
}

pub(crate) fn show(
    ui: &mut Ui,
    session: &Session,
    selection: &mut Selection,
    flags: &mut ViewFlags,
    filter: &mut Filter,
    view: TreeView<'_>,
    extras: TreeExtras<'_>,
) -> TreeOutcome {
    let project = session.project();
    if !filter.is_empty() && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        *filter = Filter::default();
    }
    let pending =
        ui.data_mut(|data| data.remove_temp::<Option<Id>>(egui::Id::unique("scene_tree_keyboard_reveal"))).flatten();
    let reveal = view.reveal.or(pending);
    if let Some(target) = reveal {
        open_path(ui, project, target);
    }
    let mut actions = Vec::new();
    if search_controls(ui, project, flags, filter, selection) {
        actions.push(NodeAction::FindInTree);
    }
    // The empty tree background is a drop target for the root. It is created before the rows and
    // the asset section so their own widgets cover it wherever they draw.
    let drop_background = {
        let rect = ui.available_rect_before_wrap();
        ui.interact(rect, egui::Id::unique("scene_tree_drop_root"), Sense::click())
    };
    let keep = (!filter.is_empty()).then(|| kept_ids(project, flags, filter));
    let seen = RefCell::new(Vec::new());
    let menu = RefCell::new(None);
    let drops = RefCell::new(Vec::new());
    let drag_hint = RefCell::new(None);
    let row_hit = Cell::new(false);
    let rows = Rows {
        project,
        active: session.active_product(),
        base: view.base,
        open: view.open,
        keep,
        reveal,
        seen: &seen,
        menu: &menu,
        drops: &drops,
        drag_hint: &drag_hint,
        row_hit: &row_hit,
    };
    for group in Group::ALL {
        let members: Vec<&Node> = rows
            .project
            .root()
            .children()
            .iter()
            .filter(|node| group_of(rows.project, node) == group && rows.visible(node.id()))
            .collect();
        if members.is_empty() {
            continue;
        }
        show_group(ui, &rows, group, &members, selection, flags, &mut actions);
    }
    accept_row_drop(ui, &rows, flags, &mut actions);
    if !rows.row_hit.get() {
        accept_root_drop(ui, &rows, flags, &drop_background, &mut actions);
    }
    if !ui.ctx().text_edit_focused() {
        let mut direction = 0isize;
        ui.input_mut(|input| {
            if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                direction = 1;
            }
            if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                direction = -1;
            }
        });
        if direction != 0 {
            let seen = seen.borrow();
            if !seen.is_empty() {
                let current = selection.primary().and_then(|id| seen.iter().position(|seen| *seen == id));
                let index = match current {
                    Some(index) => (index as isize + direction).rem_euclid(seen.len() as isize) as usize,
                    None if direction > 0 => 0,
                    None => seen.len() - 1,
                };
                if let Some(next) = seen.get(index).copied() {
                    selection.pick(next, Pick::Replace);
                    ui.data_mut(|data| {
                        data.insert_temp(egui::Id::unique("scene_tree_keyboard_reveal"), Some(next));
                    });
                    ui.ctx().request_repaint();
                }
            }
        }
    }
    if drop_background.clicked_by(egui::PointerButton::Secondary)
        && let Some(position) = drop_background.interact_pointer_pos()
    {
        *menu.borrow_mut() = Some(MenuRequest { subject: Subject::Empty, position, open_group: None });
    }
    let mut asset_actions = Vec::new();
    show_assets(ui, session, selection, extras.assets, extras.packages, &mut asset_actions);
    TreeOutcome { actions, assets: asset_actions, menu: menu.into_inner(), drag_hint: drag_hint.into_inner() }
}

/// Draws the interior asset section: saving the selection, browsing semantic folders and promoting
/// one asset to a nomenclature item (N45).
fn show_assets(
    ui: &mut Ui,
    session: &Session,
    selection: &Selection,
    assets: &mut AssetPanel,
    packages: &[String],
    out: &mut Vec<AssetAction>,
) {
    let lang = crate::language(ui.ctx());
    let library = session.interior();
    ui.separator();
    egui::CollapsingHeader::new(Message::AssetLibraryTitle.text(lang)).default_open(true).show(ui, |ui| {
        if library.is_empty() {
            ui.weak(Message::AssetEmpty.text(lang));
        }
        // The save row: the name, the semantic folder and one press that writes the selection.
        ui.add(
            egui::TextEdit::singleline(&mut assets.name)
                .hint_text(Message::AssetNameHint.text(lang))
                .desired_width(ui.available_width()),
        );
        ui.horizontal(|ui| {
            let current = assets.folder.as_deref().unwrap_or("");
            let label = library
                .folders()
                .iter()
                .find(|folder| folder.slug().as_str() == current)
                .map_or_else(|| Message::AssetFolderAll.text(lang), |folder| folder.label());
            egui::ComboBox::from_id_salt("asset.folder").selected_text(label).show_ui(ui, |ui| {
                if ui.selectable_label(assets.folder.is_none(), Message::AssetFolderAll.text(lang)).clicked() {
                    assets.folder = None;
                }
                for folder in library.folders() {
                    let selected = assets.folder.as_deref() == Some(folder.slug().as_str());
                    if ui.selectable_label(selected, folder.label()).clicked() {
                        assets.folder = Some(folder.slug().to_string());
                    }
                }
            });
            let can_save = selection
                .primary()
                .is_some_and(|id| id != session.project().root().id() && session.project().contains_node(id))
                && !assets.name.trim().is_empty();
            let button = ui.add_enabled(can_save, egui::Button::new(Message::AssetSaveSelection.text(lang)));
            let button = if can_save {
                button.on_hover_text(Message::AssetSaveHint.text(lang))
            } else {
                button.on_disabled_hover_text(Message::AssetSelectFirst.text(lang))
            };
            if button.clicked() {
                let folder =
                    assets.folder.clone().or_else(|| library.folders().first().map(|folder| folder.slug().to_string()));
                if let Some(folder) = folder {
                    out.push(AssetAction::Save { name: assets.name.trim().to_owned(), folder });
                }
            }
        });
        ui.separator();
        // The browse list: the assets filed under the open folder.
        let shown: Vec<&catalog::InteriorAsset> = library
            .assets()
            .filter(|asset| assets.folder.as_deref().is_none_or(|folder| asset.folder().as_str() == folder))
            .collect();
        if shown.is_empty() {
            ui.weak(Message::AssetEmpty.text(lang));
        }
        for asset in shown {
            let id = asset.id();
            ui.horizontal(|ui| {
                ui.label(asset.name());
                if ui
                    .button(Message::AssetInsert.text(lang))
                    .on_hover_text(Message::AssetInsertHint.text(lang))
                    .clicked()
                {
                    out.push(AssetAction::Insert { item: id });
                }
                match asset.linked_item() {
                    Some(item) => {
                        ui.weak(Message::AssetLinked.with(lang, [item.to_string()]));
                    }
                    None => {
                        if ui
                            .button(Message::AssetPromote.text(lang))
                            .on_hover_text(Message::AssetPromoteHint.text(lang))
                            .clicked()
                        {
                            assets.promote_open = Some(id);
                            assets.promote_name = asset.name().to_owned();
                            assets.promote_slug = slug_of(asset.name());
                            assets.promote_package = packages.first().cloned();
                            assets.promote_kind =
                                session.catalogue().kinds().iter().next().map(|kind| kind.code().get());
                        }
                    }
                }
            });
            if assets.promote_open == Some(id) {
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(Message::AssetPromotePackage.text(lang));
                        let label = assets.promote_package.clone().unwrap_or_default();
                        egui::ComboBox::from_id_salt("asset.promote.package").selected_text(label).show_ui(ui, |ui| {
                            for package in packages {
                                if ui
                                    .selectable_label(
                                        assets.promote_package.as_deref() == Some(package.as_str()),
                                        package,
                                    )
                                    .clicked()
                                {
                                    assets.promote_package = Some(package.clone());
                                }
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label(Message::AssetPromoteKind.text(lang));
                        let selected = assets
                            .promote_kind
                            .and_then(catalog::KindCode::new)
                            .and_then(|code| session.catalogue().kinds().get(code))
                            .map_or_else(String::new, |kind| kind.label().to_owned());
                        egui::ComboBox::from_id_salt("asset.promote.kind").selected_text(selected).show_ui(ui, |ui| {
                            for kind in session.catalogue().kinds().iter() {
                                let selected = assets.promote_kind == Some(kind.code().get());
                                if ui.selectable_label(selected, kind.label()).clicked() {
                                    assets.promote_kind = Some(kind.code().get());
                                }
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label(Message::AssetPromoteName.text(lang));
                        ui.add(egui::TextEdit::singleline(&mut assets.promote_name).desired_width(120.0));
                    });
                    ui.horizontal(|ui| {
                        ui.label(Message::AssetPromoteSlug.text(lang));
                        ui.add(egui::TextEdit::singleline(&mut assets.promote_slug).desired_width(120.0));
                    });
                    ui.horizontal(|ui| {
                        let kind = assets.promote_kind.and_then(catalog::KindCode::new);
                        let ready = assets.promote_package.is_some()
                            && kind.is_some()
                            && !assets.promote_name.trim().is_empty()
                            && !assets.promote_slug.trim().is_empty();
                        if ui.add_enabled(ready, egui::Button::new(Message::AssetPromoteConfirm.text(lang))).clicked()
                            && let (Some(package), Some(kind)) = (assets.promote_package.clone(), kind)
                        {
                            out.push(AssetAction::Promote {
                                asset: id,
                                package,
                                kind,
                                name: assets.promote_name.trim().to_owned(),
                                slug: assets.promote_slug.trim().to_owned(),
                            });
                            assets.promote_open = None;
                        }
                        if ui.button(Message::AssetPromoteCancel.text(lang)).clicked() {
                            assets.promote_open = None;
                        }
                    });
                });
            }
        }
    });
}

/// A stable ASCII slug from an asset's name, so the promotion form starts with a usable code.
fn slug_of(name: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
    }
    let slug = slug.trim_matches('-').to_owned();
    if slug.is_empty() { "asset".to_owned() } else { slug }
}

/// The stable memory key under which one container keeps its open state.
fn container_fold_id(id: Id) -> egui::Id {
    egui::Id::unique(("scene_container", id.get()))
}

/// The stable memory key under which one top-level meaning group keeps its open state.
fn group_fold_id(group: Group) -> egui::Id {
    egui::Id::unique(("scene_group", group.slot()))
}

/// Opens every ancestor container and the meaning group above `target`, so its row is drawn.
///
/// The tree keeps each container's fold in egui memory under the same persistent id its header
/// reads; writing the open state before the rows draw makes the reveal take effect in one frame.
fn open_path(ui: &Ui, project: &Project, target: Id) {
    let root = project.root().id();
    if target == root {
        return;
    }
    let mut current = target;
    while let Some(parent) = project.parent_of(current) {
        if parent == root {
            break;
        }
        let id = container_fold_id(parent);
        let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, true);
        state.set_open(true);
        state.store(ui.ctx());
        current = parent;
    }
    if let Some(node) = project.node(current) {
        let group = group_of(project, node);
        let id = group_fold_id(group);
        let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, true);
        state.set_open(true);
        state.store(ui.ctx());
    }
}

/// The search field, the find-in-tree button and the four filter switches, and the count of what
/// the filter keeps.
///
/// The count line names the matches out of the nodes below the root and is drawn only while a
/// criterion stands, so the tree at rest keeps its height and a filtered tree says how many rows
/// it matched even when the height below the controls is short. The find button returns `true` when
/// pressed; it is disabled until a node is selected.
fn search_controls(
    ui: &mut Ui,
    project: &Project,
    flags: &ViewFlags,
    filter: &mut Filter,
    selection: &Selection,
) -> bool {
    let lang = crate::language(ui.ctx());
    let can_find = selection.primary().is_some_and(|id| id != project.root().id() && project.contains_node(id));
    let mut find = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            let button = ui.add_enabled(can_find, egui::Button::new(Message::FindInTree.text(lang)));
            let hint = if can_find {
                Message::FindInTreeHint.text(lang).to_owned()
            } else {
                Message::SelectNodeInTree.text(lang).to_owned()
            };
            let button =
                if can_find { button.on_hover_text(hint.clone()) } else { button.on_disabled_hover_text(hint.clone()) };
            crate::targets::register_control(
                ui.ctx(),
                crate::targets::ids::CONTROL_FIND_IN_TREE,
                Message::FindInTree.text(lang),
                can_find,
                Some(hint),
                &button,
            );
            find = button.clicked();
            ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                let search = ui.add(
                    egui::TextEdit::singleline(&mut filter.search)
                        .id(egui::Id::unique(TREE_SEARCH_ID))
                        .hint_text(Message::TreeSearchHint.text(lang))
                        .desired_width(ui.available_width()),
                );
                crate::targets::register_field(
                    ui.ctx(),
                    crate::targets::ids::FIELD_TREE_FILTER,
                    Message::TreeSearchHint.text(lang),
                    filter.search.clone(),
                    true,
                    Some(Message::TreeSearchHint.text(lang).to_owned()),
                    &search,
                );
            });
        });
    });
    ui.horizontal_wrapped(|ui| {
        egui::ComboBox::from_id_salt("tree.filter.kind")
            .selected_text(filter.kind.map_or_else(|| Message::TreeFilterAll.text(lang), |kind| kind_word(kind, lang)))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut filter.kind, None, Message::TreeFilterAll.text(lang));
                for kind in StructuralKind::ALL {
                    ui.selectable_value(&mut filter.kind, Some(kind), kind_word(kind, lang));
                }
            });
        egui::ComboBox::from_id_salt("tree.filter.geometry")
            .selected_text(
                filter.geometry.map_or_else(|| Message::TreeFilterAll.text(lang), |kind| geometry_word(kind, lang)),
            )
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut filter.geometry, None, Message::TreeFilterAll.text(lang));
                for kind in GeometryKind::ALL {
                    ui.selectable_value(&mut filter.geometry, Some(kind), geometry_word(kind, lang));
                }
            });
        ui.checkbox(&mut filter.missing_material, Message::TreeFilterNoMaterial.text(lang));
        ui.checkbox(&mut filter.hidden, Message::TreeFilterHidden.text(lang));
    });
    if !filter.is_empty() {
        let root = project.root().id();
        let total = project.node_entries().into_iter().filter(|entry| entry.id != root).count();
        let shown = project
            .node_entries()
            .into_iter()
            .filter(|entry| entry.id != root && filter.matches(project, flags, entry.id))
            .count();
        let shown_text = shown.to_string();
        let total_text = total.to_string();
        ui.label(
            RichText::new(Message::TreeFilterCount.with(lang, [shown_text.as_str(), total_text.as_str()]))
                .small()
                .color(theme::text_dim(ui)),
        );
    }
    find
}

/// The structural kind's name in the tree filter.
fn kind_word(kind: StructuralKind, lang: Lang) -> &'static str {
    match kind {
        StructuralKind::Panel => Message::TreeFilterPanel,
        StructuralKind::Container => Message::TreeFilterContainer,
        StructuralKind::Array => Message::TreeFilterArray,
        StructuralKind::Object => Message::TreeFilterObject,
        StructuralKind::Camera => Message::TreeFilterCamera,
        StructuralKind::Light => Message::TreeFilterLight,
        StructuralKind::Instance => Message::TreeFilterInstance,
        StructuralKind::Drilling => Message::TreeFilterDrilling,
    }
    .text(lang)
}

/// The geometry kind's name in the tree filter.
fn geometry_word(kind: GeometryKind, lang: Lang) -> &'static str {
    match kind {
        GeometryKind::Path => Message::TreeFilterPath,
        GeometryKind::Asset => Message::TreeFilterAsset,
        GeometryKind::Feature => Message::TreeFilterFeature,
        GeometryKind::Primitive => Message::TreeFilterPrimitive,
        GeometryKind::Profile => Message::TreeFilterProfile,
    }
    .text(lang)
}

/// One group: a heading that names it and counts what it holds, and its members under it.
///
/// The whole heading opens and closes the group, and so does the arrow beside it: a group is not a
/// node, so a click on it has nothing else to mean. Opening it moves no revision and leaves no undo
/// entry (ADR 0287).
fn show_group(
    ui: &mut Ui,
    rows: &Rows<'_>,
    group: Group,
    members: &[&Node],
    selection: &mut Selection,
    flags: &mut ViewFlags,
    actions: &mut Vec<NodeAction>,
) {
    let state_id = group_fold_id(group);
    let state = CollapsingState::load_with_default_open(ui.ctx(), state_id, true);
    let label = group.label().text(crate::language(ui.ctx()));
    let label = RichText::new(format!("{label}  ({})", members.len())).strong();
    let mut clicked = false;
    let mut header = state.show_header(ui, |ui| {
        let (response, _) = row(ui, RowKey::Group(group), label, Role::default(), flags, rows.project, false);
        if pointer_on_row(ui, response.rect) {
            rows.row_hit.set(true);
        }
        accept_root_drop(ui, rows, flags, &response, actions);
        clicked = response.clicked();
        response
    });
    if clicked {
        header.toggle();
    }
    let _ = header.body(|ui| {
        for child in members {
            show_node(ui, rows, child, selection, flags, actions, 1);
        }
    });
}

/// What every row of one tree frame reads: the document, the product it works in, the base an armed
/// boolean is born in, and the axes frame the window holds.
///
/// The values are one argument because they change together and every level of the recursion passes
/// them down unchanged, so the row functions stay inside `clippy::too_many_arguments` without an
/// allow (AGENTS §1.5).
struct Rows<'a> {
    project: &'a Project,
    active: Option<Id>,
    /// The base ring of an armed boolean, drawn in the base ink rather than the selection ink (X99).
    base: Option<Id>,
    /// The session's open container levels, for the context menu's *Close group* row (U254).
    open: Option<&'a HashSet<Id>>,
    /// The nodes a filter keeps, matches and their ancestors; `None` while the filter is empty.
    keep: Option<HashSet<Id>>,
    /// The node to scroll into view this frame, after its ancestors were opened (U187).
    reveal: Option<Id>,
    /// The node rows drawn this frame, in drawing order, for keyboard arrows (U205).
    seen: &'a RefCell<Vec<Id>>,
    /// A right click this frame, for the one shared context-menu host (U253).
    menu: &'a RefCell<Option<MenuRequest>>,
    /// Every node row drawn this frame, for the one ordered drop hit test (X178).
    drops: &'a RefCell<Vec<RowDrop>>,
    /// The live drag destination sentence for the status bar (X178).
    drag_hint: &'a RefCell<Option<String>>,
    /// Whether the pointer lies over a row or heading this frame, so the root background beneath it
    /// never claims the same hover or release (X178).
    row_hit: &'a Cell<bool>,
}

impl Rows<'_> {
    /// Whether the tree draws `id` in this frame.
    fn visible(&self, id: Id) -> bool {
        self.keep.as_ref().is_none_or(|keep| keep.contains(&id))
    }

    /// Whether a filter stands, so every container opens to expose its matches.
    fn filtering(&self) -> bool {
        self.keep.is_some()
    }
}

/// What one row is in the frame's selection, and whether it is a boolean's base.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Role {
    /// The row is selected, so it carries the selection's wash.
    picked: bool,
    /// The row is the base an armed boolean is born in, so its name takes the base ink.
    base: bool,
}

/// The role of one node's row in this frame.
fn role_of(rows: &Rows<'_>, selection: &Selection, id: Id) -> Role {
    Role { picked: selection.contains(id), base: rows.base == Some(id) }
}

/// The nodes one tree row drags into another container: the selection when the row is part of it,
/// otherwise the row alone.
#[derive(Clone, Debug)]
struct ReparentDrag {
    nodes: Vec<Id>,
}

/// The nodes whose rows were drawn in this frame, with each full row rectangle and whether the row
/// holds children, for the one ordered drop hit test (X178).
#[derive(Clone, Copy, Debug)]
struct RowDrop {
    id: Id,
    rect: egui::Rect,
    container: bool,
}

/// The payload a node row drags, when no member of the gesture is locked or the root.
fn reparent_payload(rows: &Rows<'_>, selection: &Selection, flags: &ViewFlags, id: Id) -> Option<ReparentDrag> {
    if flags.is_locked(id) {
        return None;
    }
    let nodes = if selection.contains(id) { selection.ids().to_vec() } else { vec![id] };
    let root = rows.project.root().id();
    if nodes.iter().any(|node| *node == root || flags.is_locked(*node)) {
        return None;
    }
    let nodes = rows.project.top_most_nodes(&nodes);
    (!nodes.is_empty()).then_some(ReparentDrag { nodes })
}

/// What a drag that started on a tree row is doing: scrolling the wide list or reparenting.
const DRAG_HORIZONTAL: u8 = 1;
const DRAG_VERTICAL: u8 = 2;

/// How thick the insertion line between two sibling rows is, in points (X178).
const DROP_LINE: f32 = 3.0;

/// How much of a container row's height belongs to its before/after edges, leaving the middle for
/// dropping inside; a leaf row splits in half because it holds no children.
const DROP_EDGE: f32 = 0.25;

/// The stroke width of a valid drop-target outline, in points.
const DROP_OUTLINE: f32 = 2.0;

/// What the carried row would do at the target row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DropChoice {
    Before,
    After,
    Inside,
}

/// Starts a reparent drag or scrolls the wide tree list on one node row.
///
/// A row claims its drags so the reparent gesture can start anywhere on it; a horizontal drag
/// belongs to the long-name list (U157) and moves its scroll offset directly, while a vertical
/// drag puts the row or selection into the drag-and-drop payload (N47).
fn set_reparent_drag(
    ui: &Ui,
    rows: &Rows<'_>,
    selection: &Selection,
    flags: &ViewFlags,
    id: Id,
    response: &egui::Response,
) {
    let key = ui.make_persistent_id(("scene_tree_drag_axis", id.get()));
    if !response.dragged() {
        if response.drag_stopped() || !ui.ctx().input(|input| input.pointer.primary_down()) {
            ui.ctx().data_mut(|data| data.remove_temp::<u8>(key));
        }
        return;
    }
    let delta = response.drag_delta();
    let total = response.total_drag_delta().unwrap_or(delta);
    let stored = ui.ctx().data(|data| data.get_temp::<u8>(key));
    let axis = stored.unwrap_or(if total.x.abs() > total.y.abs() { DRAG_HORIZONTAL } else { DRAG_VERTICAL });
    if stored != Some(axis) {
        ui.ctx().data_mut(|data| data.insert_temp(key, axis));
    }
    if axis == DRAG_HORIZONTAL {
        egui::DragAndDrop::clear_payload(ui.ctx());
        if delta.x != 0.0 {
            ui.scroll_with_delta_animation(Vec2::new(delta.x, 0.0), egui::style::ScrollAnimation::none());
        }
    } else if let Some(payload) = reparent_payload(rows, selection, flags, id) {
        egui::DragAndDrop::set_payload(ui.ctx(), payload);
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
}

/// Whether dragging `drag` into `container` changes the tree and the document accepts it.
fn can_reparent_into(project: &Project, container: Id, drag: &ReparentDrag) -> bool {
    !drag.nodes.is_empty()
        && project.validate_reparent(&drag.nodes, container, None).is_ok()
        && project.top_most_nodes(&drag.nodes).iter().any(|node| project.parent_of(*node) != Some(container))
}

/// The index among `parent`'s children where `anchor` sits after the moved nodes leave, before or
/// after it; `None` when the anchor is itself carried or no longer a child of `parent`.
fn insertion_index(project: &Project, parent: Id, anchor: Id, after: bool, nodes: &[Id]) -> Option<usize> {
    let container = project.container(parent)?;
    let moving: HashSet<Id> = project.top_most_nodes(nodes).into_iter().collect();
    if moving.contains(&anchor) {
        return None;
    }
    let mut before = 0usize;
    for child in container.children() {
        let id = child.id();
        if moving.contains(&id) {
            continue;
        }
        if id == anchor {
            return Some(if after { before + 1 } else { before });
        }
        before = before.saturating_add(1);
    }
    None
}

/// Whether inserting `drag` at `index` in `parent` would actually move or reorder a node.
///
/// The document accepts a no-op reparent, but a drag that lands a row exactly where it already sits
/// must not paint a target or spend an undo entry.
fn reparent_changes(project: &Project, parent: Id, index: Option<usize>, drag: &ReparentDrag) -> bool {
    let Some(container) = project.container(parent) else {
        return false;
    };
    let targets = project.top_most_nodes(&drag.nodes);
    if targets.is_empty() {
        return false;
    }
    if targets.iter().any(|id| project.parent_of(*id) != Some(parent)) {
        return true;
    }
    let moving: HashSet<Id> = targets.iter().copied().collect();
    let original: Vec<Id> = container.children().iter().map(Node::id).collect();
    let mut next: Vec<Id> = original.iter().copied().filter(|id| !moving.contains(id)).collect();
    let base = index.map_or(next.len(), |index| index.min(next.len()));
    for (offset, id) in targets.iter().enumerate() {
        let at = base.saturating_add(offset).min(next.len());
        next.insert(at, *id);
    }
    next != original
}

/// Whether inserting `drag` at `index` in `parent` is a valid move that changes the tree.
fn can_drop_at(project: &Project, parent: Id, index: usize, drag: &ReparentDrag) -> bool {
    !drag.nodes.is_empty()
        && project.validate_reparent(&drag.nodes, parent, Some(index)).is_ok()
        && reparent_changes(project, parent, Some(index), drag)
}

/// Paints the accent outline of a valid drop target, never an invalid one.
fn paint_drop_outline(ui: &Ui, rect: egui::Rect) {
    let rect = rect.shrink(1.0).intersect(ui.clip_rect());
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    ui.painter_at(rect).rect_stroke(
        rect,
        theme::RADIUS,
        egui::Stroke::new(DROP_OUTLINE, theme::accent(ui)),
        egui::StrokeKind::Inside,
    );
}

/// Paints the thick accent insertion line at the top or bottom edge of a sibling row.
fn paint_insertion_line(ui: &Ui, rect: egui::Rect, top: bool) {
    let half = DROP_LINE * 0.5;
    let y = if top { rect.top() } else { rect.bottom() };
    let line = egui::Rect::from_min_max(egui::pos2(rect.left(), y - half), egui::pos2(rect.right(), y + half))
        .intersect(ui.clip_rect());
    if line.width() > 0.0 && line.height() > 0.0 {
        ui.painter().rect_filled(line, egui::CornerRadius::same(1), theme::accent(ui));
    }
}

/// Whether the pointer is over `rect` inside the tree's visible clip.
fn pointer_on_row(ui: &Ui, rect: egui::Rect) -> bool {
    ui.ctx()
        .input(|input| input.pointer.hover_pos())
        .is_some_and(|pointer| ui.clip_rect().contains(pointer) && rect.contains(pointer))
}

/// Resolves the one row under the pointer while a row is carried: its edge inserts before/after,
/// its middle opens a container, and a locked row, an invalid target or a no-op shows nothing.
fn accept_row_drop(ui: &Ui, rows: &Rows<'_>, flags: &ViewFlags, actions: &mut Vec<NodeAction>) {
    let Some(drag) = egui::DragAndDrop::payload::<ReparentDrag>(ui.ctx()) else {
        return;
    };
    let Some(pointer) = ui.ctx().input(|input| input.pointer.hover_pos()) else {
        return;
    };
    if !ui.clip_rect().contains(pointer) {
        return;
    }
    let hit = rows.drops.borrow().iter().rev().find(|row| row.rect.contains(pointer)).copied();
    let Some(hit) = hit else {
        return;
    };
    rows.row_hit.set(true);
    let released = ui.ctx().input(|input| input.pointer.any_released());
    if released {
        // The row under the pointer owns the release even when it refuses it, so a refused drop can
        // never fall through to the root background beneath the tree.
        egui::DragAndDrop::take_payload::<ReparentDrag>(ui.ctx());
    }
    let height = hit.rect.height().max(1.0);
    let fraction = (pointer.y - hit.rect.top()) / height;
    let choice = if hit.container {
        if fraction < DROP_EDGE {
            DropChoice::Before
        } else if fraction > 1.0 - DROP_EDGE {
            DropChoice::After
        } else {
            DropChoice::Inside
        }
    } else if fraction < 0.5 {
        DropChoice::Before
    } else {
        DropChoice::After
    };
    if flags.is_locked(hit.id) {
        return;
    }
    let root = rows.project.root().id();
    let name = rows.project.node(hit.id).map_or_else(String::new, |node| node.name().to_owned());
    let target = match choice {
        DropChoice::Inside => {
            if !hit.container || !can_reparent_into(rows.project, hit.id, &drag) {
                None
            } else {
                Some((hit.id, None, choice, Message::TreeDropInto))
            }
        }
        DropChoice::Before | DropChoice::After => {
            let after = choice == DropChoice::After;
            let parent = rows
                .project
                .parent_of(hit.id)
                .filter(|parent| !flags.is_locked(*parent) && !(*parent == root && flags.is_locked(root)));
            parent.and_then(|parent| {
                let index = insertion_index(rows.project, parent, hit.id, after, &drag.nodes)?;
                if !can_drop_at(rows.project, parent, index, &drag) {
                    return None;
                }
                let message = if after { Message::TreeDropAfter } else { Message::TreeDropBefore };
                Some((parent, Some(index), choice, message))
            })
        }
    };
    let Some((parent, index, choice, message)) = target else {
        return;
    };
    match choice {
        DropChoice::Before => paint_insertion_line(ui, hit.rect, true),
        DropChoice::After => paint_insertion_line(ui, hit.rect, false),
        DropChoice::Inside => paint_drop_outline(ui, hit.rect),
    }
    let lang = crate::language(ui.ctx());
    *rows.drag_hint.borrow_mut() = Some(message.with(lang, [name.as_str()]));
    if released {
        actions.push(NodeAction::Reparent { nodes: drag.nodes.clone(), parent, index });
    }
}

/// Accepts a dragged node row on a heading or the empty tree background, moving it to the root.
fn accept_root_drop(
    ui: &Ui,
    rows: &Rows<'_>,
    flags: &ViewFlags,
    response: &egui::Response,
    actions: &mut Vec<NodeAction>,
) {
    let root = rows.project.root().id();
    if flags.is_locked(root) {
        return;
    }
    if let Some(drag) = response.dnd_release_payload::<ReparentDrag>() {
        if can_reparent_into(rows.project, root, &drag) {
            actions.push(NodeAction::Reparent { nodes: drag.nodes.clone(), parent: root, index: None });
        }
        return;
    }
    if let Some(drag) = response.dnd_hover_payload::<ReparentDrag>()
        && can_reparent_into(rows.project, root, &drag)
    {
        paint_drop_outline(ui, response.rect);
        let lang = crate::language(ui.ctx());
        *rows.drag_hint.borrow_mut() = Some(Message::TreeDropRoot.text(lang).to_owned());
    }
}

fn container_label(
    ui: &Ui,
    project: &Project,
    container: &Container,
    active: Option<Id>,
) -> (RichText, Option<String>) {
    let name = container.name();
    let lang = crate::language(ui.ctx());
    let (mut text, mut tooltip) = if !container.is_component() {
        (RichText::new(name), None)
    } else {
        match project.class(container.id()) {
            Some(class) if !class.is_unclassified() => {
                let code = class.to_string();
                // The row says what the digits mean; the code stays one hover away, because the
                // digits are what an export and a conversation with the shop use.
                let label = class.label().map(|label| label.text(lang)).unwrap_or(&code);
                (RichText::new(format!("{name}  [{label}]")), Some(code))
            }
            _ => (RichText::new(format!("{name}  [{}]", Message::TreeBadgeComponent.text(lang))), None),
        }
    };
    if active == Some(container.id()) {
        // The working product reads stronger than the closed pieces around it: new parts land in
        // it, so the tree says which piece is open without a second badge.
        text = text.strong();
        let hint = Message::TreeActiveProduct.text(lang).to_owned();
        tooltip = Some(match tooltip {
            Some(code) => format!("{hint}  ·  {code}"),
            None => hint,
        });
    }
    (text, tooltip)
}

fn show_container(
    ui: &mut Ui,
    rows: &Rows<'_>,
    container: &Container,
    selection: &mut Selection,
    flags: &mut ViewFlags,
    actions: &mut Vec<NodeAction>,
    depth: u32,
) {
    let id = container.id();
    let is_product = container.is_product();
    let state_id = container_fold_id(id);
    let state = CollapsingState::load_with_default_open(ui.ctx(), state_id, depth < 2 || rows.filtering());
    let label = container_label(ui, rows.project, container, rows.active);
    let role = role_of(rows, selection, id);
    rows.seen.borrow_mut().push(id);
    let (_toggle, header, _) = state
        .show_header(ui, |ui| {
            let (response, rect) = row(ui, RowKey::Node(id), label.0, role, flags, rows.project, true);
            rows.drops.borrow_mut().push(RowDrop { id, rect, container: true });
            response
        })
        .body(|ui| {
            for child in container.children() {
                if !rows.visible(child.id()) {
                    continue;
                }
                show_node(ui, rows, child, selection, flags, actions, depth.saturating_add(1));
            }
        });
    let mut header = header.inner;
    set_reparent_drag(ui, rows, selection, flags, id, &header);
    if rows.reveal == Some(id) {
        header.scroll_to_me_animation(Some(Align::Center), egui::style::ScrollAnimation::none());
    }
    if let Some(tooltip) = label.1 {
        header = header.on_hover_text(tooltip);
    }
    if header.clicked() {
        select(ui, selection, id);
        // A click on a product row opens that product: the tree is the second half of the
        // double-click rule, and it is a view operation, never a document command (ADR 0098).
        if is_product {
            actions.push(NodeAction::OpenProduct { node: id });
        }
    }
    // The menu reads the flags after the row drew its own toggles, so its captions say what the
    // eye and the padlock show now instead of a copy taken before the row.
    record_row_menu(rows, Subject::Node(id), &header);
}

fn show_node(
    ui: &mut Ui,
    rows: &Rows<'_>,
    node: &Node,
    selection: &mut Selection,
    flags: &mut ViewFlags,
    actions: &mut Vec<NodeAction>,
    depth: u32,
) {
    if !rows.visible(node.id()) {
        return;
    }
    match node {
        Node::Container(container) => show_container(ui, rows, container, selection, flags, actions, depth),
        // N49: an array is one object; its source and members are its own derived content and are
        // not drawn as ordinary group children.
        Node::Array(_) => show_leaf(ui, rows, node, Message::TreeBadgeArray, selection, flags, actions),
        Node::Panel(panel) => show_panel(ui, rows, panel, selection, flags, actions),
        Node::Object(object) => show_object(ui, rows, object, selection, flags, actions),
        Node::Camera(_) => show_leaf(ui, rows, node, Message::TreeBadgeCamera, selection, flags, actions),
        Node::Light(_) => show_leaf(ui, rows, node, Message::TreeBadgeLight, selection, flags, actions),
        Node::Instance(_) => show_leaf(ui, rows, node, Message::TreeBadgeInstance, selection, flags, actions),
        Node::Drilling(_) => show_leaf(ui, rows, node, Message::TreeBadgeDrilling, selection, flags, actions),
    }
}

/// A camera or a light row: a named leaf with a kind tag and the usual duplicate/delete actions.
fn show_leaf(
    ui: &mut Ui,
    rows: &Rows<'_>,
    node: &Node,
    kind: Message,
    selection: &mut Selection,
    flags: &mut ViewFlags,
    _actions: &mut Vec<NodeAction>,
) {
    let id = node.id();
    let label = RichText::new(format!("{}  [{}]", node.name(), kind.text(crate::language(ui.ctx()))));
    let role = role_of(rows, selection, id);
    rows.seen.borrow_mut().push(id);
    let (response, rect) = row(ui, RowKey::Node(id), label, role, flags, rows.project, true);
    rows.drops.borrow_mut().push(RowDrop { id, rect, container: false });
    set_reparent_drag(ui, rows, selection, flags, id, &response);
    if rows.reveal == Some(id) {
        response.scroll_to_me_animation(Some(Align::Center), egui::style::ScrollAnimation::none());
    }
    if response.clicked() {
        select(ui, selection, id);
    }
    record_row_menu(rows, Subject::Node(id), &response);
}

fn show_object(
    ui: &mut Ui,
    rows: &Rows<'_>,
    object: &model::Object,
    selection: &mut Selection,
    flags: &mut ViewFlags,
    _actions: &mut Vec<NodeAction>,
) {
    let id = object.id();
    let lang = crate::language(ui.ctx());
    let kind = match object.geometry() {
        model::Geometry::Mesh(_) => Message::TreeBadgeMesh,
        model::Geometry::Primitive(primitive) => match primitive.kind() {
            model::PrimitiveKind::Sphere => Message::TreeBadgeSphere,
            model::PrimitiveKind::Cone => Message::TreeBadgeCone,
        },
        model::Geometry::Constructive(_) => Message::TreeBadgeContour,
        model::Geometry::Path(_) => Message::TreeBadgePath,
        model::Geometry::Contours(_) => Message::TreeBadgeContours,
        model::Geometry::Profile(_) => Message::TreeBadgeProfile,
    };
    let label = RichText::new(format!("{}  [{}]", object.name(), kind.text(lang)));
    let role = role_of(rows, selection, id);
    rows.seen.borrow_mut().push(id);
    let (response, rect) = row(ui, RowKey::Node(id), label, role, flags, rows.project, true);
    rows.drops.borrow_mut().push(RowDrop { id, rect, container: false });
    set_reparent_drag(ui, rows, selection, flags, id, &response);
    if rows.reveal == Some(id) {
        response.scroll_to_me_animation(Some(Align::Center), egui::style::ScrollAnimation::none());
    }
    if response.clicked() {
        select(ui, selection, id);
    }
    record_row_menu(rows, Subject::Node(id), &response);
}

/// Records a right click on one row for the shared context host; a right click never selects.
fn record_row_menu(rows: &Rows<'_>, subject: Subject, response: &egui::Response) {
    if response.clicked_by(egui::PointerButton::Secondary)
        && let Some(position) = response.interact_pointer_pos()
    {
        let open_group = match subject {
            Subject::Node(id) => open_group_containing(rows.project, rows.open, id),
            Subject::Root | Subject::Empty => None,
        };
        *rows.menu.borrow_mut() = Some(MenuRequest { subject, position, open_group });
    }
}

/// The innermost open group that is `node` or an ancestor of it.
pub(crate) fn open_group_containing(project: &Project, open: Option<&HashSet<Id>>, node: Id) -> Option<Id> {
    let open = open?;
    let root = project.root().id();
    let mut current = Some(node);
    while let Some(id) = current {
        if id != root && open.contains(&id) && project.container(id).is_some_and(|container| !container.is_product()) {
            return Some(id);
        }
        current = project.parent_of(id);
    }
    None
}

fn show_panel(
    ui: &mut Ui,
    rows: &Rows<'_>,
    panel: &Panel,
    selection: &mut Selection,
    flags: &mut ViewFlags,
    _actions: &mut Vec<NodeAction>,
) {
    let id = panel.id();
    let role = role_of(rows, selection, id);
    rows.seen.borrow_mut().push(id);
    let (response, rect) = row(ui, RowKey::Node(id), RichText::new(panel.name()), role, flags, rows.project, true);
    rows.drops.borrow_mut().push(RowDrop { id, rect, container: false });
    set_reparent_drag(ui, rows, selection, flags, id, &response);
    if rows.reveal == Some(id) {
        response.scroll_to_me_animation(Some(Align::Center), egui::style::ScrollAnimation::none());
    }
    if response.clicked() {
        select(ui, selection, id);
    }
    record_row_menu(rows, Subject::Node(id), &response);
}

/// Selects a row by the click it took, with the modifier the window reports for it.
fn select(ui: &Ui, selection: &mut Selection, id: Id) {
    selection.pick(id, Pick::from_modifiers(&ui.input(|input| input.modifiers)));
}

/// What one row stands for: a document node, or one of the tree's meaning groups.
///
/// A group is not in the document, so it has no `Id`: its row takes its persistent identity from the
/// group's own slot, and it never carries the eye, the padlock or a selection (U158).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowKey {
    /// A node of the document.
    Node(Id),
    /// A heading the tree draws over the root's children.
    Group(Group),
}

impl RowKey {
    /// The node the row stands for, when it stands for one.
    fn node(self) -> Option<Id> {
        match self {
            Self::Node(id) => Some(id),
            Self::Group(_) => None,
        }
    }

    /// The row's own persistent identity.
    fn row_id(self, ui: &Ui) -> egui::Id {
        match self {
            Self::Node(id) => ui.make_persistent_id(("scene_row", id.get())),
            Self::Group(group) => ui.make_persistent_id(("scene_group_row", group.slot())),
        }
    }

    /// The persistent identity of one toggle inside the row.
    fn toggle_id(self, ui: &Ui, kind: &str) -> egui::Id {
        match self {
            Self::Node(id) => ui.make_persistent_id(("scene_toggle", id.get(), kind)),
            Self::Group(group) => ui.make_persistent_id(("scene_group_toggle", group.slot(), kind)),
        }
    }
}

/// One row: its label on the left and the eye and padlock on the right.
///
/// Both toggles are always visible on every node row: the icon is the state and the tooltip names
/// the action. A hidden row (by its own flag or an ancestor's) dims its name, and the eye/ padlock
/// glyphs draw strong while hidden/locked and dim while visible/unlocked. The cells are reserved at
/// all times, so nothing moves when a state changes. `toggles` is false for a group, which is a
/// heading and not an object.
///
/// A name is laid out whole: never wrapped and never elided. A row is as wide as the panel for a
/// name that fits and as wide as the name for one that does not, so the list under it is what
/// scrolls sideways and every level keeps the column a maker reads (U157).
fn row(
    ui: &mut Ui,
    key: RowKey,
    label: RichText,
    role: Role,
    flags: &mut ViewFlags,
    project: &Project,
    toggles: bool,
) -> (egui::Response, egui::Rect) {
    let height = ui.spacing().interact_size.y.max(TOGGLE_GLYPH + 2.0);
    let label_text = label.text().to_owned();
    let node = key.node();
    let hidden = node.is_some_and(|id| flags.hides(project, id));
    let own_hidden = node.is_some_and(|id| flags.is_hidden(id));
    let locked = node.is_some_and(|id| flags.is_locked(id));
    let reserved = if toggles { 2.0 * TOGGLE_CELL } else { 0.0 };
    let padding = ui.spacing().button_padding.x;
    // The name is measured before it is placed, because the row's width is the name's when the
    // name is the wider of the two. A hidden row takes its ink here, where the row's own state is
    // known; every other row takes it from the pointer's, below.
    let label = if hidden { label.color(theme::text_dim(ui)) } else { label };
    let galley = egui::WidgetText::from(label).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    let needed = galley.size().x + 2.0 * padding + reserved;
    let width = ui.available_width().max(needed);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    let row_id = key.row_id(ui);
    if !ui.is_rect_visible(rect) {
        return (ui.interact(rect, row_id, Sense::click_and_drag()), rect);
    }
    let label_right = (rect.right() - reserved).max(rect.left());
    let label_rect = egui::Rect::from_min_max(rect.min, egui::pos2(label_right, rect.bottom()));
    let response = ui.interact(label_rect, row_id, Sense::click_and_drag());
    let (target_id, value) = match key {
        RowKey::Node(id) => {
            let mut state = Vec::new();
            if role.picked {
                state.push("selected");
            }
            if hidden {
                state.push("hidden");
            }
            if locked {
                state.push("locked");
            }
            (format!("ui.tree.node.{}", id.get()), (!state.is_empty()).then(|| state.join(",")))
        }
        RowKey::Group(group) => (format!("ui.tree.group.{}", group.slot()), None),
    };
    crate::targets::register(
        ui.ctx(),
        crate::targets::Target::new(target_id, label_text, crate::targets::TargetKind::Row)
            .maybe_value(value)
            .rect(rect.is_positive().then_some(rect)),
    );
    let hovered = ui.rect_contains_pointer(rect);
    let visuals = ui.style().interact_selectable(&response, role.picked);
    // The wash covers the toggles' cells too, so a hovered row reads as one row rather than as a
    // label that stops before two floating captions.
    if role.picked || hovered {
        ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS), visuals.weak_bg_fill);
    }
    if role.picked {
        let bar = egui::Rect::from_min_size(rect.min, egui::vec2(2.0, rect.height()));
        ui.painter().rect_filled(bar, 1, theme::accent(ui));
    }
    // The base of an armed boolean keeps its ink at rest, under the pointer and while it is also
    // picked: it is a role of the operation, not a state of the pointer (X99).
    let color = if hidden {
        theme::text_dim(ui)
    } else if role.base {
        theme::boolean_base(ui)
    } else {
        visuals.text_color()
    };
    let position = egui::pos2(label_rect.left() + padding, label_rect.center().y - 0.5 * galley.size().y);
    ui.painter().with_clip_rect(label_rect).galley(position, galley, color);
    if toggles
        && let Some(id) = node
        && rect.width() > reserved
    {
        let eye = egui::Rect::from_min_size(
            egui::pos2(rect.right() - reserved, rect.top()),
            egui::vec2(TOGGLE_CELL, rect.height()),
        );
        let lock =
            egui::Rect::from_min_size(egui::pos2(eye.right(), rect.top()), egui::vec2(TOGGLE_CELL, rect.height()));
        let (icon, caption, strong) = if own_hidden {
            (icons::actions::HIDDEN, Message::TreeShow, true)
        } else {
            (icons::actions::VISIBLE, Message::TreeHide, false)
        };
        if toggle(ui, eye, key, "visibility", icon, caption, strong) {
            flags.set_hidden(id, !own_hidden);
        }
        let (icon, caption, strong) = if locked {
            (icons::actions::LOCK, Message::TreeUnlock, true)
        } else {
            (icons::actions::UNLOCK, Message::TreeLock, false)
        };
        if toggle(ui, lock, key, "lock", icon, caption, strong) {
            flags.set_locked(id, !locked);
        }
    }
    (response, rect)
}

/// One 16 pt row toggle: its glyph, or its caption while the asset is an empty placeholder.
fn toggle(
    ui: &mut Ui,
    rect: egui::Rect,
    key: RowKey,
    kind: &str,
    icon: icons::Icon,
    caption: Message,
    strong: bool,
) -> bool {
    let response = ui.interact(rect, key.toggle_id(ui, kind), Sense::click());
    let wash = if response.is_pointer_button_down_on() {
        theme::control_active(ui)
    } else if response.hovered() {
        theme::control_hover(ui)
    } else {
        Color32::TRANSPARENT
    };
    if wash != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS), wash);
    }
    let ink = if response.hovered() || strong { theme::text(ui) } else { theme::text_dim(ui) };
    if icon.is_drawn() {
        let glyph = egui::Rect::from_center_size(rect.center(), Vec2::splat(TOGGLE_GLYPH));
        icons::paint_icon(ui, icon, glyph, TOGGLE_GLYPH, ink);
    } else {
        ui.painter().with_clip_rect(rect).text(
            rect.center(),
            Align2::CENTER_CENTER,
            caption.text(crate::language(ui.ctx())),
            FontId::proportional(TOGGLE_TEXT_SIZE),
            ink,
        );
    }
    response.on_hover_text(caption.text(crate::language(ui.ctx()))).clicked()
}

/// Returns the first panel in depth-first order, used to open the card on a useful node.
pub(crate) fn first_panel(root: &Container) -> Option<Id> {
    first_panel_in(root.children())
}

fn first_panel_in(children: &[Node]) -> Option<Id> {
    for child in children {
        match child {
            Node::Panel(panel) => return Some(panel.id()),
            Node::Container(container) => {
                if let Some(id) = first_panel_in(container.children()) {
                    return Some(id);
                }
            }
            Node::Array(array) => {
                if let Some(id) = first_panel_in(array.children()) {
                    return Some(id);
                }
            }
            Node::Object(_) | Node::Camera(_) | Node::Light(_) | Node::Instance(_) | Node::Drilling(_) => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use model::{CameraProjection, Id, LightSpec, Node, Panel, PanelNominalSize, Placement};
    use testkit::{millimetres, sample_catalog, sample_project};

    use super::*;

    /// Every text a run drew and the ink it was painted in, in paint order; the row captions and
    /// labels are all this test needs.
    fn drawn_text(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Color32)> {
        fn walk(shape: &egui::Shape, out: &mut Vec<(String, Color32)>) {
            match shape {
                egui::Shape::Text(text) => out.push((text.galley.text().to_owned(), text.fallback_color)),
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

    /// The number of painted icon rasters: a drawn toggle is a texture mesh, not text.
    fn drawn_images(shapes: &[egui::epaint::ClippedShape]) -> usize {
        fn walk(shape: &egui::Shape, out: &mut usize) {
            match shape {
                egui::Shape::Mesh(_) => *out += 1,
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = 0;
        for clipped in shapes {
            walk(&clipped.shape, &mut out);
        }
        out
    }

    /// One run's texts and its painted icon rasters.
    fn draw(session: &Session, flags: &mut ViewFlags) -> (Vec<String>, usize) {
        let (texts, images) = draw_with(session, &mut Selection::default(), flags, None);
        (texts.iter().map(|(text, _)| text.clone()).collect(), images)
    }

    /// One run of the tree with the selection and the armed base the caller hands it.
    fn draw_with(
        session: &Session,
        selection: &mut Selection,
        flags: &mut ViewFlags,
        base: Option<Id>,
    ) -> (Vec<(String, Color32)>, usize) {
        draw_with_filter(session, selection, flags, base, &mut Filter::default())
    }

    /// One run of the tree with a search/filter applied.
    fn draw_with_filter(
        session: &Session,
        selection: &mut Selection,
        flags: &mut ViewFlags,
        base: Option<Id>,
        filter: &mut Filter,
    ) -> (Vec<(String, Color32)>, usize) {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let output = ctx.run_ui(Default::default(), |ui| {
            let _ = show(
                ui,
                session,
                selection,
                flags,
                filter,
                TreeView { base, ..TreeView::default() },
                TreeExtras { assets: &mut AssetPanel::default(), packages: &[] },
            );
        });
        let texts = drawn_text(&output.shapes);
        let images = drawn_images(&output.shapes);
        output.drop_without_applying_deltas();
        (texts, images)
    }

    /// The labels the tree drew for one search/filter.
    fn filtered_labels(session: &Session, flags: &mut ViewFlags, filter: &mut Filter) -> Vec<String> {
        let (texts, _) = draw_with_filter(session, &mut Selection::default(), flags, None, filter);
        texts.into_iter().map(|(text, _)| text).collect()
    }

    /// The ink a run painted `row` in, for a row the tree drew.
    fn ink_of_row(texts: &[(String, Color32)], needle: &str) -> Color32 {
        let (text, ink) = texts
            .iter()
            .find(|(text, _)| text.contains(needle))
            .unwrap_or_else(|| panic!("the tree drew no row named {needle}: {texts:?}"));
        assert!(text.contains(needle));
        *ink
    }

    /// The base ink the frame marks an armed boolean's target with, as the theme reads it.
    fn base_ink() -> Color32 {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let mut ink = Color32::TRANSPARENT;
        let output = ctx.run_ui(Default::default(), |ui| ink = crate::theme::boolean_base(ui));
        output.drop_without_applying_deltas();
        ink
    }

    fn panel(id: u64) -> Panel {
        Panel::new(
            Id::new(id).expect("id"),
            format!("Panel {id}"),
            PanelNominalSize::new(
                units::Length::from_millimetres(600).expect("length"),
                units::Length::from_millimetres(400).expect("width"),
            )
            .expect("size"),
            None,
            units::Length::from_millimetres(18).expect("thickness"),
            Placement::IDENTITY,
        )
        .expect("panel")
    }

    fn container(id: u64, children: Vec<Node>) -> Container {
        Container::new(Id::new(id).expect("id"), format!("Container {id}"), Placement::IDENTITY, children)
    }

    #[test]
    fn a_booleans_base_row_reads_in_the_base_ink() {
        // X99: the viewport marks the base ring with an ink of its own while a boolean is armed, and
        // the tree marks the same node with the same ink, so the row and the ring are one statement.
        // The mark is the base's, not the selection's: a plain click on the tool drops the base from
        // the selection, and the base stays marked anyway.
        let session = Session::with_directory(sample_project(), sample_catalog());
        let shelf = Id::new(2).expect("shelf id");
        let mut flags = ViewFlags::default();

        let (plain, _) = draw_with(&session, &mut Selection::default(), &mut flags, None);
        let resting = ink_of_row(&plain, "Shelf");

        let (marked, _) = draw_with(&session, &mut Selection::default(), &mut flags, Some(shelf));
        assert_eq!(ink_of_row(&marked, "Shelf"), base_ink(), "the base row wears the base ink");
        assert_ne!(ink_of_row(&marked, "Shelf"), resting, "which is not the ink a row rests in");
        assert_eq!(ink_of_row(&marked, "Front"), ink_of_row(&plain, "Front"), "a row beside it is untouched");

        // Picked as well as base: one row, one role, and the base ink still wins.
        let mut selection = Selection::default();
        selection.pick(shelf, Pick::Replace);
        let (picked, _) = draw_with(&session, &mut selection, &mut flags, Some(shelf));
        assert_eq!(ink_of_row(&picked, "Shelf"), base_ink(), "a picked base keeps the ink it is marked with");

        // Dropping the mode returns the row to the ink every other row wears.
        let (dropped, _) = draw_with(&session, &mut Selection::default(), &mut flags, None);
        assert_eq!(ink_of_row(&dropped, "Shelf"), resting, "no boolean, no base ink");
    }

    #[test]
    fn a_hidden_container_still_lists_its_children() {
        // Hiding a branch is a viewport decision, not a tree one: the row stays where the user can
        // find it and switch it back on (ADR 0065).
        let session = Session::with_directory(sample_project(), sample_catalog());
        let mut flags = ViewFlags::default();
        flags.set_hidden(Id::new(3).expect("drawer id"), true);
        let (texts, _) = draw(&session, &mut flags);
        assert!(texts.iter().any(|text| text.contains("Front")), "the hidden drawer still lists its front: {texts:?}");
        assert!(texts.iter().any(|text| text.contains("Shelf")), "a sibling branch is listed too: {texts:?}");
    }

    #[test]
    fn every_node_row_always_shows_its_eye_and_padlock() {
        // X175: both toggles are visible on every node row at rest, not only on hover or when set.
        // The sample draws three node rows (Shelf, Drawer and Drawer's Front), each with two glyphs.
        let session = Session::with_directory(sample_project(), sample_catalog());
        let shelf = Id::new(2).expect("shelf id");
        let drawer = Id::new(3).expect("drawer id");
        let front = Id::new(4).expect("front id");
        let mut flags = ViewFlags::default();
        let (resting, resting_images) = draw_with(&session, &mut Selection::default(), &mut flags, None);
        let resting_words: Vec<String> = resting.iter().map(|(text, _)| text.clone()).collect();
        assert!(
            !resting_words.iter().any(|text| text == "Hide" || text == "Lock"),
            "toggles are glyphs: {resting_words:?}"
        );
        assert_eq!(resting_images, 6, "three node rows paint an eye and a padlock each");

        let shelf_ink = ink_of_row(&resting, "Shelf");
        flags.set_hidden(shelf, true);
        let (hidden, hidden_images) = draw_with(&session, &mut Selection::default(), &mut flags, None);
        let hidden_words: Vec<String> = hidden.iter().map(|(text, _)| text.clone()).collect();
        assert!(!hidden_words.iter().any(|text| text == "Show"), "the eye is a glyph, not a caption: {hidden_words:?}");
        assert_eq!(hidden_images, 6, "a hidden row keeps both toggles visible");
        assert_ne!(ink_of_row(&hidden, "Shelf"), shelf_ink, "a hidden row dims its name");
        assert_eq!(ink_of_row(&hidden, "Front"), ink_of_row(&resting, "Front"), "a sibling keeps its ink");

        // Hiding a container dims its child by the ancestor chain while the child carries no flag.
        flags.set_hidden(shelf, false);
        flags.set_hidden(drawer, true);
        let (ancestor_hidden, ancestor_images) = draw_with(&session, &mut Selection::default(), &mut flags, None);
        assert_eq!(ancestor_images, 6, "both toggles stay drawn on every row");
        assert_ne!(ink_of_row(&ancestor_hidden, "Front"), ink_of_row(&resting, "Front"), "the child dims too");
        assert_ne!(ink_of_row(&ancestor_hidden, "Drawer"), ink_of_row(&resting, "Drawer"), "the container dims");
        assert_eq!(ink_of_row(&ancestor_hidden, "Shelf"), shelf_ink, "an unrelated branch is unchanged");

        flags.set_hidden(drawer, false);
        flags.set_locked(shelf, true);
        let (locked, locked_images) = draw_with(&session, &mut Selection::default(), &mut flags, None);
        let locked_words: Vec<String> = locked.iter().map(|(text, _)| text.clone()).collect();
        assert!(
            !locked_words.iter().any(|text| text == "Unlock"),
            "the padlock is a glyph, not a caption: {locked_words:?}"
        );
        assert_eq!(locked_images, 6, "a locked row keeps every toggle visible");
        assert_eq!(ink_of_row(&locked, "Shelf"), shelf_ink, "locking does not hide the name");
        let _ = front;
    }

    #[test]
    fn a_group_is_read_from_the_class_and_never_from_the_name() {
        // U158: a maker's title cannot move a part from one group to another, because the group is
        // read from the class traits — a mount, or stock cut to length — and never from a name.
        let envelope =
            || model::Envelope::new(millimetres(600), millimetres(560), millimetres(720)).expect("a valid box");
        let root = container(1, Vec::new());
        let mut project = Project::new(root).expect("an empty document");
        let root_id = project.root().id();
        let floor = project
            .add_product(
                root_id,
                "Wall cabinet",
                "10.01.01".parse().expect("a base cabinet"),
                envelope(),
                Placement::IDENTITY,
            )
            .expect("a product on the floor");
        let wall = project
            .add_product(
                root_id,
                "Base cabinet",
                "10.01.02".parse().expect("a wall cabinet"),
                envelope(),
                Placement::IDENTITY,
            )
            .expect("a product on a wall");
        let size = || PanelNominalSize::new(millimetres(600), millimetres(400)).expect("a panel size");
        let stock =
            project.add_panel(root_id, "Shelf", size(), None, millimetres(18), Placement::IDENTITY).expect("a board");
        project
            .set_property(stock, model::SYSTEM_CLASS, model::PropertyValue::class("20.01".parse().expect("a worktop")))
            .expect("the worktop's class");
        let plain = project
            .add_panel(root_id, "Worktop", size(), None, millimetres(18), Placement::IDENTITY)
            .expect("a board with no class");

        let project = &project;
        let group_of_id = |id: Id| group_of(project, project.node(id).expect("the node"));
        assert_eq!(group_of_id(floor), Group::Bottom, "a floor product is not moved by its title");
        assert_eq!(group_of_id(wall), Group::Top, "nor is a wall product");
        assert_eq!(group_of_id(stock), Group::Long, "a length of stock is read from its supply");
        assert_eq!(group_of_id(plain), Group::Other, "a board named like a worktop stays unclassified");
    }

    #[test]
    fn a_component_badge_shows_the_class_label_instead_of_its_digits() {
        use engine::NodePropertySet;
        use engine::node_cmds::NODE_PROPERTY_SET_ID;
        use model::{PropertyValue, SYSTEM_CLASS};

        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let drawer = Id::new(3).expect("drawer id");
        let (before, _) = draw(&session, &mut ViewFlags::default());
        assert!(before.iter().any(|text| text == "Drawer  [component]"), "a bare component says so: {before:?}");

        let params = crate::command::json(&NodePropertySet {
            node: drawer,
            key: SYSTEM_CLASS.to_owned(),
            value: PropertyValue::class("10.11".parse().expect("horizontal panel")),
        })
        .expect("class parameters");
        session.dispatch(NODE_PROPERTY_SET_ID, &params).expect("assign the class");

        let (after, _) = draw(&session, &mut ViewFlags::default());
        assert!(
            after.iter().any(|text| text == "Drawer  [Horizontal]"),
            "the badge names the class and keeps the code for the tooltip: {after:?}"
        );
    }

    #[test]
    fn a_name_wider_than_the_panel_is_drawn_whole_and_the_list_is_what_grows() {
        // U157: the owner found a long name cut. A row keeps the whole name — it is neither wrapped
        // nor elided — and the tree is as wide as its widest row, so the panel's own list scrolls
        // sideways and the panel keeps the rectangle the shell gave it.
        const PANEL: f32 = 180.0;
        let name = "Back panel, cut to the wall's slope and scribed to the skirting board";
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let shelf = Id::new(2).expect("shelf id");
        let params = serde_json::json!({ "panel": shelf.get(), "name": name });
        session.dispatch("panel.rename", &params).expect("the maker's own name");

        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let mut flags = ViewFlags::default();
        let mut selection = Selection::default();
        let mut content = 0.0;
        let output = ctx.run_ui(Default::default(), |ui| {
            ui.set_max_width(PANEL);
            let _ = show(
                ui,
                &session,
                &mut selection,
                &mut flags,
                &mut Filter::default(),
                TreeView::default(),
                TreeExtras { assets: &mut AssetPanel::default(), packages: &[] },
            );
            content = ui.min_rect().width();
        });
        let texts = drawn_text(&output.shapes);
        output.drop_without_applying_deltas();

        assert!(texts.iter().any(|(text, _)| text == name), "the whole name is drawn: {texts:?}");
        assert!(!texts.iter().any(|(text, _)| text.contains('…')), "and no row is elided: {texts:?}");
        assert!(content > PANEL + 20.0, "the list is wider than the panel it was given: {content}");
    }

    #[test]
    fn first_panel_is_depth_first() {
        let project = sample_project();
        let expected = Id::new(2).expect("id");
        assert_eq!(first_panel(project.root()), Some(expected));
        assert_eq!(first_panel(&container(10, Vec::new())), None);
    }

    #[test]
    fn first_panel_descends_into_nested_containers() {
        let nested = container(30, vec![Node::Panel(panel(21)), Node::Panel(panel(22))]);
        let root = container(10, vec![Node::Container(nested), Node::Panel(panel(11))]);
        assert_eq!(first_panel(&root), Some(Id::new(21).expect("id")));
    }

    #[test]
    fn selection_replaces_and_toggles() {
        let first = Id::new(2).expect("id");
        let second = Id::new(3).expect("id");
        let mut selection = Selection::default();
        assert_eq!(selection.primary(), None);

        selection.replace(first);
        assert!(selection.contains(first));
        assert_eq!(selection.primary(), Some(first));

        selection.toggle(second);
        assert_eq!(selection.ids(), &[first, second]);
        assert_eq!(selection.primary(), Some(second));

        selection.toggle(first);
        assert_eq!(selection.ids(), &[second]);
        assert_eq!(selection.primary(), Some(second));

        selection.replace(first);
        assert_eq!(selection.ids(), &[first]);

        selection.clear();
        assert_eq!(selection.primary(), None);
        assert!(selection.ids().is_empty());
    }

    #[test]
    fn a_click_applies_its_modifier_to_the_order() {
        // U102: Shift adds at the end and takes the same node back out, Ctrl removes one member, and
        // a plain click replaces the order. A loft through several profiles reads this list in the
        // order the person built it, so an order that did not survive a toggle would be a wrong model.
        let first = Id::new(2).expect("id");
        let second = Id::new(3).expect("id");
        let third = Id::new(4).expect("id");
        let mut selection = Selection::default();

        selection.pick(first, Pick::Replace);
        selection.pick(second, Pick::Add);
        selection.pick(third, Pick::Add);
        assert_eq!(selection.ids(), &[first, second, third], "Shift appends in click order");
        assert_eq!(selection.primary(), Some(third), "the last one added is the primary");

        selection.pick(second, Pick::Add);
        assert_eq!(selection.ids(), &[first, third], "a second Shift-click takes the member out");
        assert_eq!(selection.primary(), Some(third), "and the order of the rest is kept");

        selection.pick(first, Pick::Remove);
        assert_eq!(selection.ids(), &[third], "Ctrl removes one member and leaves the rest alone");
        selection.pick(first, Pick::Remove);
        assert_eq!(selection.ids(), &[third], "removing a node that is not selected changes nothing");

        selection.pick(first, Pick::Replace);
        assert_eq!(selection.ids(), &[first], "a plain click replaces the order");
    }

    #[test]
    fn the_modifiers_name_their_own_pick() {
        use egui::Modifiers;
        let both = Modifiers { shift: true, ..Modifiers::CTRL };
        assert_eq!(Pick::from_modifiers(&Modifiers::NONE), Pick::Replace, "a plain click replaces");
        assert_eq!(Pick::from_modifiers(&Modifiers::SHIFT), Pick::Add, "Shift adds");
        assert_eq!(Pick::from_modifiers(&Modifiers::CTRL), Pick::Remove, "Ctrl removes");
        assert_eq!(Pick::from_modifiers(&Modifiers::COMMAND), Pick::Remove, "⌘ removes where it is the modifier");
        assert_eq!(Pick::from_modifiers(&both), Pick::Remove, "Ctrl wins when both are held");
    }

    #[test]
    fn open_group_resolution_picks_the_innermost_open_group_and_never_a_product() {
        let mut project = sample_project();
        let root = project.root().id();
        let panel = Id::new(2).expect("id");
        let drawer = Id::new(3).expect("id");
        let extra = project
            .add_panel(
                root,
                "Extra",
                PanelNominalSize::new(millimetres(300), millimetres(300)).expect("a size"),
                None,
                millimetres(18),
                Placement::IDENTITY,
            )
            .expect("an extra panel");
        let inner = project.group_nodes(&[panel, drawer], "Inner").expect("inner");
        let outer = project.group_nodes(&[inner, extra], "Outer").expect("outer");
        let both = HashSet::from([inner, outer]);
        assert_eq!(open_group_containing(&project, Some(&both), panel), Some(inner), "innermost wins");
        assert_eq!(open_group_containing(&project, Some(&both), inner), Some(inner), "the group itself names it");
        assert_eq!(open_group_containing(&project, Some(&both), extra), Some(outer), "the outer group owns it");
        assert_eq!(open_group_containing(&project, Some(&both), outer), Some(outer));
        let only_outer = HashSet::from([outer]);
        assert_eq!(open_group_containing(&project, Some(&only_outer), panel), Some(outer), "a closed inner falls out");
        assert_eq!(open_group_containing(&project, None, panel), None, "no open set names none");
        let (product_project, product) = model::testing::sample_product_project();
        let with_product = HashSet::from([product]);
        assert_eq!(
            open_group_containing(&product_project, Some(&with_product), product),
            None,
            "a product is a frame, not an open group"
        );
    }

    #[test]
    fn selection_drops_removed_nodes() {
        let project = sample_project();
        let mut selection = Selection::default();
        selection.replace(Id::new(2).expect("id"));
        selection.toggle(Id::new(999).expect("id"));
        selection.retain_existing(&project);
        assert_eq!(selection.ids(), &[Id::new(2).expect("id")]);
        selection.replace(Id::new(3).expect("id"));
        selection.retain_existing(&project);
        assert!(selection.contains(Id::new(3).expect("id")));
    }

    /// The tree is a view and a set of structural edits only.
    ///
    /// Creation is not a `NodeAction`: the toolbar strip owns every tool, so the context menu has
    /// no second creation path (U253, ADR 0415).
    #[test]
    fn the_tree_has_no_creation_action() {
        let kinds = [
            NodeAction::Duplicate { node: Id::new(2).expect("id") },
            NodeAction::Delete { node: Id::new(2).expect("id") },
            NodeAction::Group { nodes: Vec::new() },
            NodeAction::Ungroup { node: Id::new(2).expect("id") },
        ];
        for action in kinds {
            let debug = format!("{action:?}");
            assert!(!debug.starts_with("Create"), "the tree must not create, got {debug}");
        }
    }

    #[test]
    fn selection_keeps_authored_cameras_and_lights() {
        let mut project = sample_project();
        let root = project.root().id();
        let camera =
            project.add_camera(root, "Camera", Placement::IDENTITY, CameraProjection::DEFAULT).expect("camera");
        let light = project.add_light(root, "Key", Placement::IDENTITY, LightSpec::sun([1.0; 3], 1.0)).expect("light");

        let mut selection = Selection::default();
        selection.replace_all(vec![camera, light]);
        selection.retain_existing(&project);
        assert_eq!(
            selection.ids(),
            &[camera, light],
            "a camera and a light are scene nodes, so the next frame keeps them selected"
        );
    }
    /// The sample project plus a mesh object and a closed path object, so the geometry and
    /// material filters have every kind to choose from (U182).
    fn filter_session() -> (Session, Id, Id) {
        let mut project = sample_project();
        let root = project.root().id();
        let cube = model::Mesh::cuboid(
            [units::Length::ZERO; 3],
            [
                units::Length::from_millimetres(100).expect("a length"),
                units::Length::from_millimetres(80).expect("a length"),
                units::Length::from_millimetres(60).expect("a length"),
            ],
        )
        .expect("a mesh");
        let mesh =
            project.add_object(root, "Body", Placement::IDENTITY, model::Geometry::mesh(cube)).expect("a mesh object");
        project
            .set_node_material(mesh, Some(model::Appearance::base_only(model::MaterialRef::new(7).expect("a record"))))
            .expect("the mesh wears a render material");
        let closed = model::Path::rectangle(
            [units::Length::ZERO, units::Length::ZERO],
            [
                units::Length::from_millimetres(100).expect("a length"),
                units::Length::from_millimetres(50).expect("a length"),
            ],
        )
        .expect("a closed path");
        let path =
            project.add_object(root, "Outline", Placement::IDENTITY, model::Geometry::Path(closed)).expect("a path");
        let session = Session::with_directory(project, sample_catalog());
        (session, mesh, path)
    }

    #[test]
    fn the_search_field_finds_a_node_by_a_name_substring_and_shows_the_match_count() {
        // U182: a search keeps the matching node and its ancestors, hides the other branches and
        // says how many nodes matched out of the whole tree.
        let (session, _, _) = filter_session();
        let mut flags = ViewFlags::default();
        let mut filter = Filter { search: "front".to_owned(), ..Filter::default() };
        let texts = filtered_labels(&session, &mut flags, &mut filter);
        assert!(texts.iter().any(|text| text.contains("Front")), "the matching panel is drawn: {texts:?}");
        assert!(texts.iter().any(|text| text.contains("Drawer")), "its container stands above it: {texts:?}");
        assert!(!texts.iter().any(|text| text.contains("Shelf")), "a non-matching sibling is hidden");
        assert!(!texts.iter().any(|text| text.contains("Body")), "and another branch too");
        assert!(texts.iter().any(|text| text == "1 of 5 nodes"), "one match out of five: {texts:?}");
        let matched_rows = texts.iter().filter(|text| text.contains("Front")).count();
        assert_eq!(matched_rows, 1, "the shown count equals the matched rows drawn");
    }

    #[test]
    fn reveal_opens_the_ancestors_and_scrolls_the_selected_row_into_the_viewport() {
        // U187: a selected node inside a closed container near the bottom of a long list is
        // unreachable until the reveal opens every ancestor and scrolls the row into view.
        let inner = container(3, vec![Node::Panel(panel(4))]);
        let outer = container(2, vec![Node::Container(inner)]);
        let mut children: Vec<Node> = (100..130).map(|id| Node::Panel(panel(id))).collect();
        children.push(Node::Container(outer));
        let root = container(1, children);
        let project = Project::new(root).expect("a deep project");
        let target = Id::new(4).expect("target id");
        let session = Session::with_directory(project, sample_catalog());
        let revision = session.project().revision();

        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let mut flags = ViewFlags::default();
        let mut selection = Selection::default();
        selection.replace(target);
        let mut filter = Filter::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 160.0));
        let mut viewport = egui::Rect::NOTHING;
        let mut found = None;
        // The first frame opens the path and sets the scroll target; the next frames draw the list
        // at the scrolled offset, which is where the row lands inside the viewport.
        for frame in 0..4 {
            let reveal = (frame == 0).then_some(target);
            let output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                let scrolled = egui::ScrollArea::both().id_salt("reveal_test").max_height(120.0).show(ui, |ui| {
                    show(
                        ui,
                        &session,
                        &mut selection,
                        &mut flags,
                        &mut filter,
                        TreeView { reveal, ..TreeView::default() },
                        TreeExtras { assets: &mut AssetPanel::default(), packages: &[] },
                    );
                });
                viewport = scrolled.inner_rect;
            });
            let mut rect = None;
            fn walk(shape: &egui::Shape, rect: &mut Option<egui::Rect>) {
                match shape {
                    egui::Shape::Text(text) if text.galley.text() == "Panel 4" => {
                        *rect = Some(egui::Rect::from_min_size(text.pos, text.galley.size()));
                    }
                    egui::Shape::Vec(shapes) => {
                        for shape in shapes {
                            walk(shape, rect);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &output.shapes {
                walk(&clipped.shape, &mut rect);
            }
            output.drop_without_applying_deltas();
            if frame >= 1 {
                found = rect;
            }
        }
        let row = found.expect("the target row is drawn after its ancestors open");
        assert!(
            viewport.expand(1.0).contains_rect(row),
            "the revealed row sits inside the tree viewport: {row:?} in {viewport:?}"
        );
        assert_eq!(session.project().revision(), revision, "revealing writes no revision");
        assert!(filter.is_empty(), "a direct reveal leaves the filter empty");
    }

    #[test]
    fn dragging_a_row_onto_a_container_dispatches_reparent() {
        let session = Session::with_directory(sample_project(), sample_catalog());
        let shelf = Id::new(2).expect("shelf id");
        let drawer = Id::new(3).expect("drawer id");
        let root = session.project().root().id();
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(360.0, 600.0));
        let mut flags = ViewFlags::default();
        let mut filter = Filter::default();
        let mut selection = Selection::default();
        selection.replace(shelf);
        let mut frame = |events: Vec<egui::Event>| -> (Vec<NodeAction>, Vec<(String, egui::Rect)>) {
            let mut actions = Vec::new();
            let output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                actions = show(
                    ui,
                    &session,
                    &mut selection,
                    &mut flags,
                    &mut filter,
                    TreeView::default(),
                    TreeExtras { assets: &mut AssetPanel::default(), packages: &[] },
                )
                .actions;
            });
            let mut texts = Vec::new();
            fn walk(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
                match shape {
                    egui::Shape::Text(text) => out
                        .push((text.galley.text().to_owned(), egui::Rect::from_min_size(text.pos, text.galley.size()))),
                    egui::Shape::Vec(shapes) => {
                        for shape in shapes {
                            walk(shape, out);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &output.shapes {
                walk(&clipped.shape, &mut texts);
            }
            output.drop_without_applying_deltas();
            (actions, texts)
        };
        let (_, texts) = frame(Vec::new());
        let shelf_rect = texts
            .iter()
            .find(|(text, _)| text.starts_with("Shelf"))
            .map(|(_, rect)| *rect)
            .expect("the tree draws the shelf row");
        let drawer_rect = texts
            .iter()
            .find(|(text, _)| text.starts_with("Drawer"))
            .map(|(_, rect)| *rect)
            .expect("the tree draws the drawer row");
        let from = egui::pos2(shelf_rect.left() + 4.0, shelf_rect.center().y);
        let to = egui::pos2(drawer_rect.left() + 4.0, drawer_rect.center().y);
        let press = |pressed: bool, pos: egui::Pos2| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut actions = Vec::new();
        for events in [
            vec![egui::Event::PointerMoved(from)],
            vec![press(true, from)],
            vec![egui::Event::PointerMoved(egui::pos2((from.x + to.x) * 0.5, (from.y + to.y) * 0.5))],
            vec![egui::Event::PointerMoved(to)],
            vec![press(false, to)],
        ] {
            let (next, _) = frame(events);
            actions.extend(next);
        }
        assert!(
            actions.contains(&NodeAction::Reparent { nodes: vec![shelf], parent: drawer, index: None }),
            "dropping the row onto the container dispatches the target action: {actions:?}"
        );
        assert_eq!(session.project().parent_of(shelf), Some(root), "the tree only returns the action");
        assert_eq!(session.project().revision(), model::Revision::ZERO, "the tree writes no document");
    }

    #[test]
    fn a_row_edge_inserts_before_or_after_a_sibling_and_refuses_a_no_op_or_locked_target() {
        struct Tree<'a> {
            ctx: &'a egui::Context,
            screen: egui::Rect,
            session: &'a Session,
            selection: Selection,
            flags: ViewFlags,
            filter: Filter,
        }

        impl Tree<'_> {
            fn frame(&mut self, events: Vec<egui::Event>) -> (Vec<NodeAction>, Vec<(String, egui::Rect)>) {
                let mut actions = Vec::new();
                let output = self.ctx.run_ui(
                    egui::RawInput { screen_rect: Some(self.screen), events, ..Default::default() },
                    |ui| {
                        actions = show(
                            ui,
                            self.session,
                            &mut self.selection,
                            &mut self.flags,
                            &mut self.filter,
                            TreeView::default(),
                            TreeExtras { assets: &mut AssetPanel::default(), packages: &[] },
                        )
                        .actions;
                    },
                );
                let mut texts = Vec::new();
                fn walk(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
                    match shape {
                        egui::Shape::Text(text) => out.push((
                            text.galley.text().to_owned(),
                            egui::Rect::from_min_size(text.pos, text.galley.size()),
                        )),
                        egui::Shape::Vec(shapes) => {
                            for shape in shapes {
                                walk(shape, out);
                            }
                        }
                        _ => {}
                    }
                }
                for clipped in &output.shapes {
                    walk(&clipped.shape, &mut texts);
                }
                output.drop_without_applying_deltas();
                (actions, texts)
            }

            fn drag(&mut self, texts: &[(String, egui::Rect)], from: &str, to: &str, fraction: f32) -> Vec<NodeAction> {
                let press = |pressed: bool, pos: egui::Pos2| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                let at = |prefix: &str, fraction: f32| -> egui::Pos2 {
                    let rect = texts
                        .iter()
                        .find(|(text, _)| text.starts_with(prefix))
                        .map(|(_, rect)| *rect)
                        .unwrap_or_else(|| panic!("the tree draws no row starting {prefix:?}"));
                    egui::pos2(rect.left() + 4.0, rect.center().y + (fraction - 0.5) * 24.0)
                };
                let from = at(from, 0.5);
                let to = at(to, fraction);
                let mut actions = Vec::new();
                for events in [
                    vec![egui::Event::PointerMoved(from)],
                    vec![press(true, from)],
                    vec![egui::Event::PointerMoved(egui::pos2((from.x + to.x) * 0.5, (from.y + to.y) * 0.5))],
                    vec![egui::Event::PointerMoved(to)],
                    vec![press(false, to)],
                ] {
                    let (next, _) = self.frame(events);
                    actions.extend(next);
                }
                actions
            }
        }

        let session = Session::with_directory(sample_project(), sample_catalog());
        let shelf = Id::new(2).expect("shelf id");
        let front = Id::new(4).expect("front id");
        let root = session.project().root().id();
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(360.0, 600.0));
        let mut tree = Tree {
            ctx: &ctx,
            screen,
            session: &session,
            selection: Selection::default(),
            flags: ViewFlags::default(),
            filter: Filter::default(),
        };

        let (_, texts) = tree.frame(Vec::new());
        tree.selection.replace(shelf);
        let actions = tree.drag(&texts, "Shelf", "Drawer", 0.9);
        assert!(
            actions.contains(&NodeAction::Reparent { nodes: vec![shelf], parent: root, index: Some(1) }),
            "dropping below the drawer row after it reorders the root siblings: {actions:?}"
        );

        tree.selection.replace(shelf);
        let actions = tree.drag(&texts, "Shelf", "Drawer", 0.1);
        assert!(actions.is_empty(), "dropping before the drawer where the shelf already sits is a no-op");

        tree.selection.replace(front);
        let actions = tree.drag(&texts, "Front", "Shelf", 0.25);
        assert!(
            actions.contains(&NodeAction::Reparent { nodes: vec![front], parent: root, index: Some(0) }),
            "dropping a child before the shelf moves it out to the root at index zero: {actions:?}"
        );

        tree.flags.set_locked(shelf, true);
        tree.selection.replace(front);
        let actions = tree.drag(&texts, "Front", "Shelf", 0.8);
        assert!(actions.is_empty(), "a locked target row accepts no drop");
        tree.flags.set_locked(shelf, false);
        tree.selection.replace(shelf);
        let actions = tree.drag(&texts, "Shelf", "Shelf", 0.25);
        assert!(actions.is_empty(), "dropping a row beside itself is a no-op: {actions:?}");
    }

    #[test]
    fn the_search_header_find_button_echoes_the_tree_action_and_is_off_when_nothing_is_selected() {
        let session = Session::with_directory(sample_project(), sample_catalog());
        let target = Id::new(2).expect("shelf id");
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        ctx.enable_accesskit();
        let label = Message::FindInTree.text(crate::Lang::En);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 320.0));
        let mut flags = ViewFlags::default();
        let mut filter = Filter::default();
        let mut selection = Selection::default();
        let frame = |ctx: &egui::Context,
                     selection: &mut Selection,
                     flags: &mut ViewFlags,
                     filter: &mut Filter,
                     events: Vec<egui::Event>|
         -> (Vec<NodeAction>, egui::FullOutput) {
            let mut actions = Vec::new();
            let output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                actions = show(
                    ui,
                    &session,
                    selection,
                    flags,
                    filter,
                    TreeView::default(),
                    TreeExtras { assets: &mut AssetPanel::default(), packages: &[] },
                )
                .actions;
            });
            (actions, output)
        };
        let button_at = |output: &egui::FullOutput| -> egui::Pos2 {
            output
                .platform_output
                .accesskit_update
                .as_ref()
                .and_then(|update| {
                    update.nodes.iter().find_map(|(_, node)| {
                        if node.label() == Some(label) {
                            let bounds = node.bounds()?;
                            Some(egui::pos2(
                                ((bounds.x0 + bounds.x1) / 2.0) as f32,
                                ((bounds.y0 + bounds.y1) / 2.0) as f32,
                            ))
                        } else {
                            None
                        }
                    })
                })
                .unwrap_or(egui::Pos2::ZERO)
        };
        let click = |ctx: &egui::Context,
                     selection: &mut Selection,
                     flags: &mut ViewFlags,
                     filter: &mut Filter|
         -> Vec<NodeAction> {
            let (_, output) = frame(ctx, selection, flags, filter, Vec::new());
            let at = button_at(&output);
            output.drop_without_applying_deltas();
            let press = |pressed: bool| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let (_, output) = frame(ctx, selection, flags, filter, vec![egui::Event::PointerMoved(at)]);
            output.drop_without_applying_deltas();
            let (_, output) = frame(ctx, selection, flags, filter, vec![press(true)]);
            output.drop_without_applying_deltas();
            let (actions, output) = frame(ctx, selection, flags, filter, vec![press(false)]);
            output.drop_without_applying_deltas();
            actions
        };
        assert!(click(&ctx, &mut selection, &mut flags, &mut filter).is_empty(), "disabled with no selection");
        selection.replace(target);
        assert_eq!(
            click(&ctx, &mut selection, &mut flags, &mut filter),
            vec![NodeAction::FindInTree],
            "the header button echoes the tree action"
        );
    }

    #[test]
    fn the_tree_filters_by_missing_material_geometry_kind_node_kind_and_hidden_state() {
        let (session, mesh, path) = filter_session();
        let mut flags = ViewFlags::default();

        // Missing render material keeps the panels without one and hides the object that wears one.
        let mut missing = Filter { missing_material: true, ..Filter::default() };
        let texts = filtered_labels(&session, &mut flags, &mut missing);
        assert!(texts.iter().any(|text| text.contains("Shelf")) && texts.iter().any(|text| text.contains("Front")));
        assert!(!texts.iter().any(|text| text.contains("Body")), "the materialled mesh is hidden: {texts:?}");
        assert!(texts.iter().any(|text| text.contains("Outline")), "the path with no material is kept");
        assert!(texts.iter().any(|text| text == "3 of 5 nodes"), "three nodes miss a material: {texts:?}");

        // Geometry kind keeps the objects whose payload is that kind, with the path above them.
        let mut assets = Filter { geometry: Some(model::GeometryKind::Asset), ..Filter::default() };
        let texts = filtered_labels(&session, &mut flags, &mut assets);
        assert!(texts.iter().any(|text| text.contains("Body")));
        assert!(!texts.iter().any(|text| text.contains("Outline")), "a path is not an asset: {texts:?}");
        assert!(texts.iter().any(|text| text == "1 of 5 nodes"));

        // Structural kind keeps the panels (their container is kept only as the path to a match).
        let mut panels = Filter { kind: Some(model::StructuralKind::Panel), ..Filter::default() };
        let texts = filtered_labels(&session, &mut flags, &mut panels);
        assert!(texts.iter().any(|text| text.contains("Shelf")) && texts.iter().any(|text| text.contains("Front")));
        assert!(!texts.iter().any(|text| text.contains("Body")) && !texts.iter().any(|text| text.contains("Outline")));
        assert!(texts.iter().any(|text| text == "2 of 5 nodes"));

        // Hidden state keeps only the nodes a hidden flag (own or ancestor) covers.
        flags.set_hidden(mesh, true);
        let mut hidden = Filter { hidden: true, ..Filter::default() };
        let texts = filtered_labels(&session, &mut flags, &mut hidden);
        assert!(texts.iter().any(|text| text.contains("Body")), "the hidden mesh is listed: {texts:?}");
        assert!(!texts.iter().any(|text| text.contains("Shelf")), "a visible node is hidden by the filter");
        assert!(texts.iter().any(|text| text == "1 of 5 nodes"));

        // Object with material is visible again once its hidden flag is cleared.
        flags.set_hidden(mesh, false);
        let mut hidden = Filter { hidden: true, ..Filter::default() };
        let texts = filtered_labels(&session, &mut flags, &mut hidden);
        assert!(!texts.iter().any(|text| text.contains("Body")), "nothing is hidden now: {texts:?}");
        assert!(texts.iter().any(|text| text == "0 of 5 nodes"), "an active filter says nothing matched: {texts:?}");
        let _ = path;
    }
    fn scene_key_frame(
        context: &egui::Context,
        session: &engine::Session,
        selection: &mut Selection,
        flags: &mut ViewFlags,
        filter: &mut Filter,
        screen: egui::Rect,
        events: Vec<egui::Event>,
    ) {
        let output =
            context.run_pass(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let _ = show(
                            ui,
                            session,
                            selection,
                            flags,
                            filter,
                            TreeView::default(),
                            TreeExtras { assets: &mut AssetPanel::default(), packages: &[] },
                        );
                    });
                });
            });
        output.drop_without_applying_deltas();
    }

    fn scene_arrow(key: egui::Key) -> Vec<egui::Event> {
        vec![
            egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::Key {
                key,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }

    #[test]
    fn arrow_keys_move_the_selection_through_the_visible_scene_rows() {
        let session = engine::Session::new(sample_project());
        let revision = session.project().revision();
        let context = egui::Context::default();
        context.all_styles_mut(|style| style.animation_time = 0.0);
        let mut selection = Selection::default();
        let mut flags = ViewFlags::default();
        let mut filter = Filter::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(380.0, 700.0));
        scene_key_frame(&context, &session, &mut selection, &mut flags, &mut filter, screen, Vec::new());
        scene_key_frame(
            &context,
            &session,
            &mut selection,
            &mut flags,
            &mut filter,
            screen,
            scene_arrow(egui::Key::ArrowDown),
        );
        let first = selection.primary().expect("ArrowDown selects the first visible row");
        scene_key_frame(
            &context,
            &session,
            &mut selection,
            &mut flags,
            &mut filter,
            screen,
            scene_arrow(egui::Key::ArrowDown),
        );
        let second = selection.primary().expect("ArrowDown moves to the next row");
        assert_ne!(first, second, "the second arrow moves the selection");
        scene_key_frame(
            &context,
            &session,
            &mut selection,
            &mut flags,
            &mut filter,
            screen,
            scene_arrow(egui::Key::ArrowUp),
        );
        assert_eq!(selection.primary(), Some(first), "ArrowUp returns");
        assert_eq!(session.project().revision(), revision, "moving the selection writes no revision");
    }
}
