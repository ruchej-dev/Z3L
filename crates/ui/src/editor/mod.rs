//! The editor: the view state a UI session owns, split by the mode that owns it.
//!
//! `Editor` holds no document data. Every entry point reads a `Project` or a `Session` and
//! dispatches a command for anything that changes the scene; the struct itself is the one place
//! where the modes meet. Each mode keeps its state and the methods that enter, feed and leave it in
//! its own module: `selection.rs` (the selection and the open set), `visibility.rs` (the hidden
//! and locked nodes), `mesh.rs` (sub-object editing), `contour.rs` (the contour working copy), `drawing.rs` (the drawing draft and its commit),
//! `creation.rs` (the armed container, the box tool and the `create` commands), `insert.rs` (the
//! record the next click places), `points.rs` (the board drawn by points in space), `ribbon.rs` (the
//! ribbon and the extrusion it offers) and `cards.rs` (the scene tree and the inspector).
//!
//! Refuses nothing at this level: a mode that cannot start returns `false` and leaves the state
//! untouched, so the shell can ignore a gesture it cannot honour.
//!
//! Changes when: the editor gains or loses a pointer mode, a card or a field they share.

use std::collections::HashSet;

use model::{CutoutDepth, Id, Project};

use crate::array_card::ArrayCard;
use crate::box_tool::BoxDraft;
use crate::camera_card::{CameraCard, CameraFocusRequest, ViewCameraRequest, ViewCameraState};
use crate::contact_card::ContactCard;
use crate::container_card::ContainerCard;
use crate::contour_edit::ContourEdit;
use crate::dimension::DimensionDraft;
use crate::draw::{DrawDraft, DrawIntent};
use crate::instance_card::InstanceCard;
use crate::light_card::LightCard;
use crate::mesh_edit::MeshEdit;
use crate::name_field::NameField;
use crate::object_card::ObjectCard;
use crate::panel_card::PanelCard;
use crate::panel_points::PointsDraft;
use crate::pivot_card::PivotCard;
use crate::placement_card::PlacementCard;
use crate::properties_card::PropertiesCard;
use crate::scene_tree::Selection;
use crate::toolbars;
use crate::view_flags::ViewFlags;

pub use self::array::ArrayArm;
pub use self::boolean::{BooleanArm, BooleanOperand};
pub use self::contact::{ContactArm, ContactTarget};
pub use self::creation::PanelShape;
pub(crate) use self::creation::{default_plinth_create, default_profile_create};
pub use self::fill::{FILL_CLASSES, FillArm, FillSpread, PanelBuild};
pub use self::insert::{InsertArm, InsertPreview, InsertRefusal, InsertSurface};
pub use self::loft::LoftArm;
pub use self::selection::{BandRule, BandView, SelectionBand};
pub use self::sweep::SweepArm;
mod area;
mod array;
mod boolean;
mod cards;
mod contact;
mod contour;
mod creation;
mod dimension;
mod drawing;
mod drilling;
mod fill;
mod insert;
mod loft;
mod measure;
mod mesh;
mod points;
mod ribbon;
mod selection;
mod sweep;
mod visibility;
mod void;

#[cfg(test)]
mod tests;

/// Selection and draft state owned by the editor panels.
///
/// The composition root of the modes above: each method touches the state of one mode and no
/// method takes two modes at once, so the field list is the list of modes, not a god object.
#[derive(Debug, Default)]
pub struct Editor {
    selection: Selection,
    open: HashSet<Id>,
    /// Hidden and locked nodes of this session; the scene builder, picking and the gizmos read
    /// them, and neither flag ever reaches the document (ADR 0065).
    flags: ViewFlags,
    mesh_edit: Option<MeshEdit>,
    contour_edit: Option<ContourEdit>,
    drawing: Option<DrawDraft>,
    /// What the running draft will become: a path of its own, a board cut to its ring, a body's
    /// profile, a drawn primitive or a frame's base.
    drawing_intent: DrawIntent,
    /// The depth the next drawn cutout will cut, when it is blind; `None` means through (X185).
    cutout_depth: Option<CutoutDepth>,
    /// The base a product frame's height is pulled from, and the height, before its one command.
    ///
    /// The base arrives from the drawing: the frame cell arms the sketch's rectangle or its free
    /// outline, and the finished figure becomes this draft (N19, ADR 0101, ADR 0159).
    box_draft: Option<BoxDraft>,
    /// The class the next click fills a niche with, when the empty-space tool is armed.
    fill: Option<FillArm>,
    /// The catalogue record the next click places, when the insertion tool is armed (O14).
    insert: Option<InsertArm>,
    /// The contact gesture the next click runs on the selected node (H5).
    contact: Option<ContactArm>,
    /// What the next click of the Panel cell makes, until the empty-space tool is armed with it.
    panel_build: PanelBuild,
    /// The ruler: the points of the live measurement while the tool is armed (ADR 0118).
    measure: Option<crate::measure::Measure>,
    /// The live dimension draft while a dimension tool is armed (Z2).
    dimension: Option<DimensionDraft>,
    /// The dimension record selected for its inspector card (Z2).
    selected_dimension: Option<Id>,
    /// The by-points tool: the clicks of the board being drawn, its method and its class (U126).
    points: Option<PointsDraft>,
    /// The drill tool: the mouth, the point on the axis and the two bores the card holds (K10).
    drilling: Option<crate::drilling::DrillingDraft>,
    /// The sweep mode: the two picked drawings before the one command that stores the body (F3).
    sweep: Option<SweepArm>,
    /// The loft mode: the ordered section drawings before the one command that stores the body (F2).
    loft: Option<LoftArm>,
    /// The niche under the pointer: one measurement every tool that names a void reads (ADR 0118).
    void: crate::void::Void,
    /// Whether the niche tool itself owns the pointer, rather than a fill that consumes its value.
    void_armed: bool,
    /// The area under the pointer: the face of a drawing a click would pull (G4).
    area: crate::area::Area,
    /// The drawing whose areas the armed pull reads, or `None` when no pull is armed.
    area_pull: Option<Id>,
    /// The standalone array tool, when its card owns the selected source or controller (U222).
    array: Option<ArrayArm>,
    /// The visibility revision the measured niche was taken at, so a stale cell is dropped.
    ///
    /// Switching a part off changes the void without moving the pointer, so a hand that holds still
    /// still needs a new cell (X73).
    void_revision: u64,
    /// The armed contour boolean: its operation, its base ring and the picks it previewed.
    boolean: Option<BooleanArm>,
    /// The container the next created nodes land in, or `None` for the scene root.
    creation_parent: Option<Id>,
    /// The transform mode a menu entry asked for, until the window takes it.
    ///
    /// The mode is the window's view state and this editor belongs to one tab, so a menu entry
    /// records the wish here and the shell writes it once per frame (U113).
    mode_request: Option<crate::transform::TransformMode>,
    /// A just-duplicated node whose copy the shell must carry in the object move (X180).
    ///
    /// The copy and the placement that follows it share the open edit scope, so the gesture is
    /// one undo entry and Escape can roll the copy back; the shell takes this once per frame.
    duplicate_carry: Option<DuplicateCarry>,
    /// Whether a menu entry asked to reveal the inspector panel for the next draw (U253).
    ///
    /// The panel's visibility is the window's view state, so the tab records the wish and the shell
    /// applies it after the frame, exactly as it takes a mode request.
    reveal_inspector: bool,
    /// Whether a multi-selection menu asked the shell to run the Delete-selection question (U253).
    ///
    /// The confirm dialog and the one `node.delete.many` belong to the shell's Delete path, so the
    /// menu only asks for it and the shell runs the same gesture the Delete key runs.
    delete_selection_request: bool,
    toolbars: toolbars::Toolbars,
    /// What the scene tree's search field and filters keep (U182); view state like the flags.
    tree_filter: crate::scene_tree::Filter,
    /// The interior asset section's draft fields and open promotion form (N45); view state.
    asset_panel: crate::scene_tree::AssetPanel,
    /// The asset section's request the shell performs, drained once per frame (N45).
    asset_request: Option<crate::scene_tree::AssetAction>,
    /// The node the tree must reveal on its next draw: its ancestors open and its row scrolls into
    /// view (U187). View state only, cleared once the tree has drawn it.
    tree_reveal: Option<Id>,
    /// The status-bar sentence of a live scene-tree drag target (X178), view state only.
    tree_drag_hint: Option<String>,
    name_field: NameField,
    dimension_card: crate::dimension_card::DimensionCard,
    card: PanelCard,
    array_card: ArrayCard,
    container_card: ContainerCard,
    /// The shared contact-planes panel every body and plain container card draws (U216; a product
    /// frame is an envelope and not eligible, U221).
    contact_card: ContactCard,
    object_card: ObjectCard,
    camera_card: CameraCard,
    /// The active view's camera mode the camera card reads (U184); the shell sets it before the card
    /// draws because the layout belongs to the tab's app state, not to this crate.
    view_camera: ViewCameraState,
    /// The view-camera change the camera card asked for, for the shell to apply (U184).
    view_camera_request: Option<ViewCameraRequest>,
    /// The focus action the camera card asked for, for the shell to apply (U227).
    focus_request: Option<CameraFocusRequest>,
    /// The depth-of-field preview change the camera card asked for (U240).
    dof_preview_request: Option<bool>,
    instance_card: InstanceCard,
    drilling_card: crate::drilling_card::DrillingCard,
    light_card: LightCard,
    placement_card: PlacementCard,
    pivot_card: PivotCard,
    properties_card: PropertiesCard,
    error: Option<String>,
    initialized: bool,
}

/// The newly duplicated node and the open edit scope that holds it, handed to the shell.
///
/// The scope keeps the duplicate and the placement that follows in one undo entry; the shell
/// cancels it when the carry is dismissed and closes it when the copy is placed (X180).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicateCarry {
    /// The open edit scope holding the copy and the placement.
    pub scope: engine::EditScope,
    /// The copy the object move carries.
    pub node: Id,
    /// The selection before the copy was made, restored when the gesture is rolled back.
    pub previous_selection: Vec<Id>,
}

impl Editor {
    /// Creates an editor with no node selected; the scene tree selects the first panel on first show.
    pub fn new() -> Self {
        Self::default()
    }

    /// The scene tree's search and filters (U182), for a shell test that reads or sets them.
    pub fn tree_filter(&self) -> &crate::scene_tree::Filter {
        &self.tree_filter
    }

    /// The scene tree's search and filters, as the tree edits them.
    pub fn tree_filter_mut(&mut self) -> &mut crate::scene_tree::Filter {
        &mut self.tree_filter
    }

    /// The live scene-tree drag target sentence, for the status bar (X178).
    pub fn tree_drag_hint(&self) -> Option<&str> {
        self.tree_drag_hint.as_deref()
    }

    /// Whether the selected body's contact planes are highlighted in the viewport (U216).
    pub fn contact_highlight(&self) -> bool {
        self.contact_card.highlight()
    }

    /// Switches the selected body's contact-plane highlight; view state only (U216).
    pub fn set_contact_highlight(&mut self, highlight: bool) {
        self.contact_card.set_highlight(highlight);
    }

    /// The contact plane the shared panel has selected on `node`, else its primary/first plane.
    pub fn contact_selected_plane(&self, project: &Project, node: Id) -> Option<model::ContactPlaneId> {
        self.contact_card.selected_plane(project, node)
    }

    /// The contact-plane row under the pointer this frame, if it belongs to `node`.
    pub fn contact_hovered_plane(&self, node: Id) -> Option<model::ContactPlaneId> {
        self.contact_card.hovered_plane(node)
    }

    /// The ribbon's view state, for a test that asserts opening its variant list writes nothing.
    #[cfg(test)]
    pub(crate) fn toolbars_mut(&mut self) -> &mut toolbars::Toolbars {
        &mut self.toolbars
    }

    /// Takes the transform mode a menu entry asked for, leaving none behind.
    ///
    /// The window owns the mode, so it drains this once per frame after the menus have drawn. One
    /// slot rather than a queue: only one menu is open at a time, and the last press is the one that
    /// counts.
    pub fn take_mode_request(&mut self) -> Option<crate::transform::TransformMode> {
        self.mode_request.take()
    }

    /// Takes the copy a Duplicate row made, for the shell to carry in the object move (X180).
    pub fn take_duplicate_carry(&mut self) -> Option<DuplicateCarry> {
        self.duplicate_carry.take()
    }

    /// Whether a freshly duplicated copy is waiting for the shell's carry (X180).
    pub fn has_duplicate_carry(&self) -> bool {
        self.duplicate_carry.is_some()
    }

    /// Takes whether a menu entry asked to reveal the inspector panel (U253).
    pub fn take_inspector_reveal(&mut self) -> bool {
        std::mem::take(&mut self.reveal_inspector)
    }

    /// Takes whether a selection menu asked the shell to delete the selection (U253).
    pub fn take_delete_selection_request(&mut self) -> bool {
        std::mem::take(&mut self.delete_selection_request)
    }

    /// Tells the camera card which camera mode the active view holds this frame (U184).
    pub fn set_view_camera(&mut self, camera: Option<Id>, pinned: bool) {
        self.view_camera.camera = camera;
        self.view_camera.pinned = pinned;
    }

    /// Tells the camera card which camera's focus pick is armed this frame (U227).
    pub fn set_focus_pick(&mut self, camera: Option<Id>) {
        self.view_camera.focus_pick = camera;
    }

    /// Tells the viewport camera card whether its leaf's depth-of-field preview is on and whether
    /// this host draws the switch (U240).
    pub fn set_dof_preview(&mut self, preview: bool, available: bool) {
        self.view_camera.dof_preview = preview;
        self.view_camera.dof_preview_available = available;
    }

    /// Takes the depth-of-field preview change the viewport camera card asked for (U240).
    pub fn take_dof_preview_request(&mut self) -> Option<bool> {
        self.dof_preview_request.take()
    }

    /// Takes the view-camera change the camera card asked for, leaving none behind (U184).
    pub fn take_view_camera_request(&mut self) -> Option<ViewCameraRequest> {
        self.view_camera_request.take()
    }

    /// Takes the focus action the camera card asked for, leaving none behind (U227).
    pub fn take_focus_request(&mut self) -> Option<CameraFocusRequest> {
        self.focus_request.take()
    }

    /// Takes the interior asset request the scene tree asked for, leaving none behind (N45).
    pub fn take_asset_request(&mut self) -> Option<crate::scene_tree::AssetAction> {
        self.asset_request.take()
    }

    /// The interior asset section's view state, for a headless test that types or reads it (N45).
    pub fn asset_panel(&self) -> &crate::scene_tree::AssetPanel {
        &self.asset_panel
    }

    /// The same state for a test that types into the name or folder field (N45).
    pub fn asset_panel_mut(&mut self) -> &mut crate::scene_tree::AssetPanel {
        &mut self.asset_panel
    }
}
