//! One open scene and everything bound to it.
//!
//! A document is the whole payload of one tab: the session (project, undo history, dirty marker),
//! the editor (selection, tools, cards), the evaluation cache and the kernel, the frame evaluated
//! from them, the split layout and its cameras, the renderer target of this tab, the gizmos that act
//! on it and the assistant's conversation for it. Activating another tab swaps this object and
//! nothing else happens — no file is read or written, so a workspace holds several scenes at once
//! (U45).
//!
//! The split is the one ADR 0029 draws: a document never stores a viewport, a hover highlight or a
//! window fold. What the *window* decides — the pointer, the armed navigation gesture, the
//! transform mode, the measured ribbon band, the viewport rectangle and the display defaults —
//! arrives as [`Shell`] and as the workspace [`Settings`], so two tabs share one window without
//! sharing one scene.
//!
//! Changes when: a scene gains a piece of derived state (a cache, a frame, a renderer target) or a
//! tool that acts on it; not when a panel or a card gains a field.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use eframe::egui_wgpu;
use eframe::wgpu;
use engine::mesh_cmds::MESH_VERTICES_MOVE_ID;
use engine::node_cmds::{
    NODE_CONTACT_PLACE_ID, NODE_CONTACT_PLANE_SET_ID, NODE_DELETE_MANY_ID, NODE_MATERIAL_SET_ID,
    NODE_PLACEMENT_SET_MANY_ID,
};
use engine::scene_cmds::{CAMERA_AIM_SET_ID, CAMERA_LENS_SET_ID};
use engine::{
    CATALOGUE_FITTING_CREATE_ID, CATALOGUE_INSERT_ID, CameraLensSet, CatalogueFittingCreate, CatalogueInsert,
    MeshVertexMove, MeshVerticesMove, NODE_ARRAY_CONVERT_TO_OBJECTS_ID, NODE_ARRAY_CREATE_ID, NODE_ARRAY_SET_ID,
    NodeArrayConvertToObjects, NodeArrayCreate, NodeArraySet, NodeContactPlaneSet, NodeDeleteMany, NodeMaterialSet,
    NodePlacement, NodePlacementSetMany, OnMissingModel, Session,
};
use geom::{DMat4, DQuat, DVec2, DVec3, MeshData};
use kernel_truck::TruckKernel;
use mesh::{EvaluationCache, object_mesh};
use model::{
    ArrayMode, ClassCode, CornerMove, Geometry, Id, NodeQuery, Placement, Project, Revision, Sight, StructuralKind,
};
use render::{ViewSpec, ViewportRenderer};
use scene::decor::Decors;
use scene::{Camera, Lighting, Polyline, Projection, SceneColors, SceneFrame};
use text::Lang;
use ui::settings::{SelectionSettings, Settings, ViewportSettings};
use ui::{
    CameraFocusRequest, ContourGrip, DimensionAction, DimensionEvent, DistanceFields, Distances, DrawDraft, Editor,
    FieldPlacement, GripValue, MeshElement, Message, PaletteContext, Pick, Side, ToolAction, ToolOutcome, ToolParam,
    ToolView, TransformMode, ViewCameraRequest, ViewFlags, tool_card,
};
use units::Length;

use crate::area_gizmo;
use crate::box_gizmo::{self, BoxGrips, GripUpdate};
use crate::chat::Chat;
use crate::contact_gizmo::{ContactGizmo, ContactInks, ContactPick, plane_overlay, styled_plane_overlay};
use crate::contour_gizmo;
use crate::contour_gizmo::ContourGizmo;
use crate::dimension_gizmo::{DimensionDragInput, DimensionGizmo, DimensionInput, DimensionModifiers};
use crate::draw_gizmo::{DrawAction, DrawGizmo, DrawInput, DrawModifiers};
use crate::drill_copy::DrillCopy;
use crate::drilling_gizmo::{DrillingAction, DrillingGizmo, DrillingInput};
use crate::extrude_gizmo::{ExtrudeEvent, ExtrudeGizmo};
use crate::file_menu::{FileAction, FileMenu, PreservedSections};
use crate::fill_gizmo::{self, FillAsk, FillGhost, FillGizmo};
use crate::focus_gizmo::{self, FocusGizmo, FocusUpdate};
use crate::gizmo;
use crate::gizmo_math;
use crate::gizmo_math::{MoveKind, PlacementCommit, Preview, PreviewKey, RotateKind, WorkPlane};
use crate::insert_gizmo::{InsertGizmo, InsertInput};
use crate::measure_gizmo::{MeasureGizmo, MeasureInput, MeasureModifiers};
use crate::mesh_pick;
use crate::open_frame;
use crate::osd;
use crate::points_gizmo::{PointsAction, PointsGizmo, PointsInput, PointsModifiers};
use crate::render_overlay;
use crate::rotate_gizmo::RotateGizmo;
use crate::scene_build::{Bounds, LevelBounds, home_camera};
use crate::scene_gizmo;
use crate::scene_writer::SceneWriter;
use crate::shortcuts::{DraftKey, Shortcuts, drawing_key, take_drawing_shortcut};
use crate::side_panels::Chrome;
use crate::strip::{strip_area, view_region};
use crate::translate_gizmo::{FollowEnd, TranslateGizmo};
use crate::vertex_gizmo;
use crate::vertex_gizmo::{MeshVertexCommit, VertexGizmo, VertexPreview};
use crate::view_cluster;
use crate::view_cluster::{ClusterAction, ClusterView, NavigationMode, ViewCluster};
use crate::view_layout::{CameraMode, Layout, LayoutKind, LeafContent, LeafId, PaneKey};
use crate::void_gizmo::{self, VoidGizmo};
use crate::{Shell, Transform, theme};

/// What a tab opens a scene with: the workshop's snapshots and the folders that carry the files.
///
/// A document is built from the workspace and never from a path of its own: the catalogue, the
/// material library and the reader for the part documents a record names all belong to the workshop,
/// so a tab opened beside another one opens on the same ones (Y7, Y8, O13).
#[derive(Clone)]
pub(crate) struct Workspace {
    /// The directory snapshot every tab shares.
    pub(crate) directory: Arc<catalog::Catalogue>,
    /// The workspace's interior asset library every tab shares (N45).
    pub(crate) interior: Arc<catalog::InteriorLibrary>,
    /// The workshop's prototype library every tab shares (Q3).
    pub(crate) prototypes: Arc<catalog::PrototypeLibrary>,
    /// The workshop's skill cards every tab shares (J12).
    pub(crate) skill_cards: Arc<catalog::SkillCardLibrary>,
    /// The render's material libraries every tab shares.
    pub(crate) library: Arc<materials::Catalog>,
    /// The reader for the part documents the directory's records and interior assets carry (O13).
    pub(crate) parts: Option<Arc<dyn engine::PartSource>>,
    /// The workspace's fixed world size for the drawn camera figure, in millimetres (U212).
    pub(crate) camera_size_mm: f32,
}

/// Orbit sensitivity in radians per point dragged.
const ORBIT_RADIANS_PER_POINT: f64 = 0.008;

/// The viewport depth-of-field preview's maximum blur radius, in logical points (U240): the shell
/// scales it by the screen's pixels per point and `render::DepthOfField` clamps it to 24 physical
/// pixels, so a preview never smears a whole viewport at high DPI.
const DOF_PREVIEW_RADIUS_POINTS: f32 = 12.0;

/// Zoom sensitivity per scroll point, while the view holds the scene at a workable size.
const ZOOM_PER_SCROLL_POINT: f64 = 0.004;

/// What one notch of a mouse wheel is worth, in scroll points.
///
/// `egui` converts a line of wheel to this many points, so it is the unit the step below is
/// explained in and the unit the tests turn the wheel by.
pub(crate) const WHEEL_NOTCH_POINTS: f64 = 40.0;

/// How fast the wheel closes the gap to the scene's own frame, per scroll point.
///
/// A notch takes half of what is left, so a camera left a kilometre from its model is back on it in
/// five or six notches instead of thirty, and each notch takes a share of the gap rather than a
/// fixed ratio, so the wheel never jumps past the fit (X120).
const ZOOM_GAP_PER_POINT: f64 = std::f64::consts::LN_2 / WHEEL_NOTCH_POINTS;

/// The factor one zoom step of `points` applies to a view that shows `visible` millimetres.
///
/// Two rules meet here. While the view holds the scene at a workable size the step is the fine
/// share it always was — a notch moves the image by the same amount everywhere the maker works. Once
/// the view has wandered outside the scene's own frame the step also takes a share of the *gap*,
/// measured in logarithms: the ratio between the height the view shows and the height a fit would
/// show. A camera left a kilometre away is sharing a gap of six, not a distance of a kilometre, so a
/// few notches bring it back, and because the share is taken from the gap itself the wheel cannot
/// jump past the fit in one notch (X120).
///
/// A positive `points` zooms in, and coming in from outside the frame stops on it rather than past
/// it. `fit_visible` is what a fit of the scene would show, and the view's own height stands in for
/// it when the scene has no frame to measure from.
fn zoom_factor(points: f64, visible: f64, fit_visible: f64) -> f64 {
    if !points.is_finite() || points == 0.0 || !visible.is_finite() || visible <= 0.0 {
        return 1.0;
    }
    let fit_visible = if fit_visible.is_finite() && fit_visible > 0.0 { fit_visible } else { visible };
    let gap = (visible / fit_visible).ln().max(0.0);
    let magnitude = points.abs();
    let near = magnitude * ZOOM_PER_SCROLL_POINT;
    let far = gap * (1.0 - (-magnitude * ZOOM_GAP_PER_POINT).exp());
    let step = match points > 0.0 {
        // Coming back from outside the frame stops on it: the gap is the whole way back, so a fling
        // that asks for more of it lands on the fit rather than past it.
        true if gap > 0.0 => near.max(far).min(gap),
        _ => near.max(far),
    };
    (-points.signum() * step).exp()
}

/// Colour and radius of an unselected mesh vertex marker.
const MESH_VERTEX_COLOR: egui::Color32 = egui::Color32::from_rgb(226, 226, 226);
const MESH_VERTEX_RADIUS: f32 = 4.0;

/// Translucent fill of a selected face.
const MESH_FACE_FILL: egui::Color32 = egui::Color32::from_rgba_premultiplied(70, 41, 11, 70);

/// Dark underlay of the selected-chain stroke, premultiplied so the panel still shows through.
///
/// The stroke above it and the rim around it are the workspace's selection settings: its width in
/// points and how far the rim reaches past the stroke (`ui::settings::SelectionSettings`, U196).
const SELECTION_UNDERLAY: egui::Color32 = egui::Color32::from_rgba_premultiplied(10, 16, 19, 220);

/// How far the line of a snapped drag reaches past the moved box, in millimetres.
const CAPTURE_OVERHANG_MM: f64 = 12.0;

/// How near the pointer must be to a measured gap, in points, for its dimension to be lit.
const GAP_REACH: f32 = 26.0;

/// How far the count of a row sits from the hand, in points, on the lower-right like every plate the
/// pointer opens: near enough to read without looking for it, far enough not to cover the hand (U128).
const COUNT_PLATE_OFFSET: egui::Vec2 = egui::vec2(22.0, 26.0);

/// The width of the run that reads a row's pitch, in points: thinner than a measured gap, because
/// nothing here can be typed (X135).
const PITCH_LINE_WIDTH: f32 = 1.5;

/// How far the pitch's number stands off its run, in points: enough that the count plate beside the
/// hand never covers it.
const PITCH_LABEL_OFFSET: f32 = 14.0;

/// How far a dimension recedes while the pointer is elsewhere: one tone of the same ink, never a
/// second colour (N26).
const GAP_DIM: f32 = 0.8;

/// The length of the arrowhead of a dimension, in points, and its half-width.
///
/// The drafting grammar's terminator: a solid head whose tip touches the witness that stops the
/// part. One head, not two: the run starts on the part's own plane and says which way it is
/// measured by pointing at the thing on the other end (U128).
const GAP_ARROW_LENGTH: f32 = 12.5;
const GAP_ARROW_HALF_WIDTH: f32 = 5.5;

/// The width of a dimension's line, in points: wide enough to be found over a board, which is what
/// the maker asked for after a 1 pt hairline proved invisible (U128).
const GAP_LINE_WIDTH: f32 = 3.5;

/// The half-length of the tick across a dimension's tail, in points.
const GAP_TICK_HALF: f32 = 7.0;

/// The display state the window owns and every frame of this tab is built with.
///
/// The floor grid, the edge list, the ground shadow's strength, the floor's opacity and the colours
/// of the active theme variant are the window's (ADR 0029), so the shell hands them to the active
/// document; a frame rebuilt by a command, a card or a shortcut then draws the same display state
/// the viewport shows. The shadow's *switch* is the view's, so it is not here (U107).
#[derive(Clone, Copy, Debug)]
struct Display {
    /// Whether the floor grid draws.
    grid: bool,
    /// The minor grid spacing, in millimetres.
    grid_step_mm: u32,
    /// Whether the edge pass draws the full triangulation instead of only the form edges.
    all_edges: bool,
    /// How far the ground shadow darkens the floor plate, from 0 to 1.
    shadow_strength: f32,
    /// How opaque the floor plate is, from 0 to 1: zero draws neither plate nor shadow (U109).
    floor_opacity: f32,
    /// How much of the floor grid's inks shows, from 0 to 1.
    grid_strength: f32,
    /// How opaque the form-outline ink is, from 0 to 1.
    edge_strength: f32,
    /// The background, grid and line ink of the theme variant the window draws with.
    colors: SceneColors,
}

impl Display {
    /// Reads the display state the window currently shows.
    fn of(viewport: &ViewportSettings, colors: SceneColors) -> Self {
        Self {
            grid: viewport.grid,
            grid_step_mm: viewport.grid_step_mm,
            all_edges: viewport.all_edges,
            shadow_strength: ui::display::display_strength(viewport.shadow_strength),
            floor_opacity: ui::display::floor_opacity(viewport.floor_opacity),
            grid_strength: ui::display::display_strength(viewport.grid_strength),
            edge_strength: ui::display::display_strength(viewport.edge_strength),
            colors,
        }
    }

    /// Writes the display state into a frame.
    ///
    /// The shadow's switch is not here: it is the view's, so the active leaf has already put it in
    /// place and a whole-struct write here would overwrite it (U107). Its strength is, because the
    /// intensity is one workspace value — and so are the grid's and the outline's, which the frame
    /// carries as opacities the renderer reads when it builds the lines. The floor's opacity is a
    /// number the plate's fragment reads, so it travels the same way (U109).
    fn apply(self, scene: &mut SceneFrame) {
        scene.grid.visible = self.grid;
        scene.grid.spacing_mm = f64::from(self.grid_step_mm.max(1));
        scene.grid.ink_strength = self.grid_strength;
        scene.all_edges = self.all_edges;
        scene.edge_strength = self.edge_strength;
        scene.contact_shadows.strength = self.shadow_strength;
        scene.floor_opacity = self.floor_opacity;
        scene.apply_colors(self.colors);
    }

    /// Whether a repaint and an upload of the frame's own buffers must follow a change.
    ///
    /// The three strengths live in the colours and the inks the line buffers are built from, so a
    /// change to one costs a re-upload of the grid and the outlines, not a re-evaluation of the
    /// document (U64, U107). The floor's opacity and the shadow's strength are absent on purpose:
    /// they are read from the uniform when the plate draws, so turning one moves no buffer at all.
    fn repaints(self, previous: Self) -> bool {
        self.colors != previous.colors
            || self.grid_strength != previous.grid_strength
            || self.edge_strength != previous.edge_strength
    }
}

/// How long a rebuild may take before the shell announces the next one.
///
/// The evaluation is synchronous, so the only honest moment to paint «Перестроение…» is the frame
/// *before* it runs: a scene whose last rebuild overran this budget waits one frame, keeps the last
/// good geometry on screen and paints the busy state, and the work runs on the next frame, so the
/// window answers input in between. A cheap scene never shows the message at all.
pub(crate) const SLOW_REBUILD: Duration = Duration::from_millis(250);

/// How long the status bar says that a view fitted itself to the scene.
///
/// A camera that moves with no hand on it has to say why (X119). The sentence is a fact about the
/// last few seconds rather than about the view's state, so it expires instead of joining the
/// readouts the bar keeps up to date: long enough to be read after a build lands, short enough to
/// leave the row to the tool that comes next.
pub(crate) const FIT_NOTICE: Duration = Duration::from_secs(6);

/// How long the bar says what an import made, and what it left behind.
///
/// A K3 project lands a hundred nodes at once, so the sentence that says how many is worth reading
/// for longer than a camera's apology, and it leaves the row to the next tool on its own.
pub(crate) const IMPORT_NOTICE: Duration = Duration::from_secs(8);

/// A sentence the bar owes about a view that moved under no hand, and when it started owing it.
///
/// Two things make a view move by itself and both have to say so: a view nobody framed follows the
/// scene (X119), and a view too wide for any perspective distance is fitted so the switch can
/// happen at all (X120).
#[derive(Clone, Copy, Debug)]
struct FitNotice {
    /// When the view moved, so [`FIT_NOTICE`] can expire the sentence.
    since: Instant,
    /// What the bar says about it.
    message: Message,
}

/// An import in flight: the plan it is creating and how far it has got.
///
/// The file is read and planned once, in `start_import`; the nodes are then created a batch a frame
/// in one edit scope, so a kitchen of thousands of parts is one undo entry and the window keeps
/// drawing while it lands (K12).
struct ImportRun {
    path: std::path::PathBuf,
    plan: import::plan::Plan,
    /// The file's own element list, formatted once.
    elements: String,
    banding: Option<u32>,
    fallback: String,
    scope: engine::EditScope,
    root: model::Id,
    ids: Vec<Option<model::Id>>,
    created: Vec<model::Id>,
    /// How many nodes of the plan are created.
    next: usize,
}

/// What the last import made, and when the bar started saying so.
#[derive(Clone, Copy, Debug)]
struct ImportNotice {
    /// When the import landed, so [`IMPORT_NOTICE`] can expire the sentence.
    since: Instant,
    /// How many nodes the project made, counted so the sentence agrees with the number.
    landed: text::Counted,
    /// How many things the file stated and this build did not carry, when it stated any.
    not_carried: Option<text::Counted>,
}

/// How many nodes one frame of an import creates.
///
/// A whole kitchen is thousands of nodes and each is a command, so a file of 7 MB takes seconds;
/// the import therefore runs a batch a frame, and the status bar counts the parts while it does
/// (K12). The batch is small enough that the window keeps drawing and large enough that the file
/// lands in a few dozen frames.
const IMPORT_BATCH: usize = 128;

/// The node property a blocked file's `DrillMode` is kept under.
///
/// The program states `1` or `2` on a drilling and I1 could not prove what either means (mode 1 holds
/// 16 and 18 mm depths, mode 2 holds 1 mm), so the number is stored as the file's own fact and read by
/// nobody: a guess here would change what a shop drills (I4).
const DRILLING_MODE_KEY: &str = "basis.drill_mode";

/// What the last rebuild cost, and whether the pending one has announced itself yet.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Rebuild {
    /// How long the last evaluation took, if this scene has been evaluated since it opened.
    last: Option<Duration>,
    /// Whether the pending rebuild already painted its busy state.
    announced: bool,
}

impl Rebuild {
    /// Whether the last rebuild overran [`SLOW_REBUILD`].
    pub(crate) fn slow(&self) -> bool {
        self.last().is_some_and(|last| last >= SLOW_REBUILD)
    }

    /// Whether the status bar says «Перестроение…» while a rebuild is pending.
    pub(crate) fn busy(&self, pending: bool) -> bool {
        pending && (self.slow() || self.announced)
    }

    /// Whether the pending rebuild waits one frame so its busy state can be painted first.
    ///
    /// A cheap rebuild is never announced and never waits: the extra frame is paid only by the
    /// scenes that would have blocked the frame that asked for it.
    pub(crate) fn defer(&mut self, pending: bool) -> bool {
        if !pending {
            self.announced = false;
            return false;
        }
        if self.slow() && !self.announced {
            self.announced = true;
            return true;
        }
        false
    }

    /// How long the last evaluation took, if this scene has been evaluated since it opened.
    pub(crate) fn last(&self) -> Option<Duration> {
        self.last
    }

    /// Records how long a rebuild took.
    pub(crate) fn record(&mut self, elapsed: Duration) {
        self.last = Some(elapsed);
        self.announced = false;
    }
}

/// The GPU handles one tab draws with: the window's render state, this tab's render target and the
/// texture egui draws that target into.
///
/// The window always has one. A test builds the application without a device, an adapter or a
/// window, and then the document holds none: the frame still lays out, picks and paints its
/// overlays, it only draws no scene image (U77).
struct Target {
    /// The window's handles, cloned once, so a tab never reaches back into the shell.
    render_state: egui_wgpu::RenderState,
    /// This tab's colour target: one image for every view of the split layout.
    renderer: ViewportRenderer,
    /// The egui texture that target is drawn through.
    texture_id: egui::TextureId,
}

impl Target {
    /// Creates a `width` x `height` pixel target and registers it with egui.
    fn new(render_state: &egui_wgpu::RenderState, width: u32, height: u32) -> Self {
        let renderer = ViewportRenderer::new(&render_state.device, width, height);
        let texture_id = render_state.renderer.write().register_native_texture(
            &render_state.device,
            renderer.color_view(),
            wgpu::FilterMode::Linear,
        );
        Self { render_state: render_state.clone(), renderer, texture_id }
    }

    /// Uploads one frame of this scene into the target.
    fn upload(&mut self, scene: &SceneFrame) -> Result<(), String> {
        self.renderer
            .upload(&self.render_state.device, &self.render_state.queue, scene)
            .map_err(|error| error.to_string())
    }

    /// Replaces the selected body's contact-plane overlay without rebuilding the scene.
    fn planes(&mut self, planes: &[scene::Drawable]) -> Result<(), String> {
        self.renderer
            .upload_planes(&self.render_state.device, &self.render_state.queue, planes)
            .map_err(|error| error.to_string())
    }

    /// Follows the viewport's pixel size; a size the target already has costs nothing.
    fn resize(&mut self, width: u32, height: u32) {
        let device = self.render_state.device.clone();
        if self.renderer.resize(&device, width, height) {
            self.render_state.renderer.write().update_egui_texture_from_wgpu_texture(
                &device,
                self.renderer.color_view(),
                wgpu::FilterMode::Linear,
                self.texture_id,
            );
        }
    }

    /// One pass per view into this target, in the order the layout tiles them, with depth-tested
    /// scene markers drawn over the scene passes.
    fn render(&mut self, scene: &SceneFrame, lighting: &Lighting, views: &[ViewSpec], markers: &[render::Marker]) {
        self.renderer.render_views_with_markers(
            &self.render_state.device,
            &self.render_state.queue,
            scene,
            lighting,
            views,
            markers,
        );
    }

    /// Hands the texture back to the window's renderer, so a closed document leaves no target behind.
    fn release(self) {
        self.render_state.renderer.write().free_texture(&self.texture_id);
    }
}

/// What a planned board carries beyond its node: its box, its holes, its bands and the file's own
/// banding material.
struct PanelPlan<'a> {
    size: model::PanelNominalSize,
    thickness: Length,
    outline: Option<&'a model::PanelOutline>,
    holes: &'a [model::Contour],
    /// The bands K3 glues to a rectangular board's ends by its own geometry.
    bands: &'a [import::k3::Band],
    /// The bands a file glues to the ends of the board's own outline, each by the end it names.
    outline_bands: &'a [import::plan::PlannedBand],
    /// The machining the file states, recognised by its geometry: slots, channels and end mitres.
    machining: &'a [import::plan::PlannedMachining],
    /// The board's material as the file names it, which only a Basis document states.
    material: Option<&'a import::plan::Material>,
    /// The texture direction the file states for the board, when it states one.
    decor_direction: Option<model::DecorDirection>,
    banding: Option<u32>,
    bend: Option<model::BentForm>,
}

/// The page arguments of one render place, owned so the page can borrow them for a frame (U219).
struct RenderPageArgs {
    cameras: Vec<ui::render_page::CameraOption>,
    lights: Vec<ui::render_page::LightOption>,
    regions: Vec<ui::render_page::RegionOption>,
    region_frame: Option<ui::render_page::FrameRect>,
    camera_selected: ui::render_page::CameraChoice,
    camera_size: Option<model::CameraSize>,
    camera_free: bool,
    environment: model::Environment,
    trace: ui::render_page::SceneTrace,
}

/// One open scene and everything derived from it.
/// One form edge of a picked drawable with the normals of the faces that meet on it.
///
/// The topology is stored in the mesh's own frame, where it stays true while the drawable moves;
/// only which candidate is a silhouette depends on the camera. A boundary edge has one face and
/// always reads as part of the contour; a fold has two and reads when one face looks at the viewer
/// and the other looks away (X168).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct OutlineEdge {
    /// The first endpoint of the edge in the mesh's own frame.
    pub(crate) a: DVec3,
    /// The second endpoint of the edge in the mesh's own frame.
    pub(crate) b: DVec3,
    /// The outward normal of the first triangle that uses the edge.
    pub(crate) first: DVec3,
    /// The outward normal of the second triangle, or `None` when the edge is a boundary.
    pub(crate) second: Option<DVec3>,
}

/// A picked drawable's silhouette topology, kept from the frame the renderer uploaded.
///
/// The renderer leaves the form edges in the frame's own ink; the shell still paints the pick as a
/// screen-space contour around the object, widened and cased because a `LineList` cannot be widened
/// (X161, X168). The topology stays in the mesh's own space with the world transform the frame
/// applied, so a drag preview and its outline agree, exactly as [`Document::selected_chains`] does
/// for a path.
pub(crate) struct SelectedEdges {
    /// The mesh the topology was derived from, kept so a drag preview reuses it.
    mesh: Arc<MeshData>,
    /// The form-edge list the topology was derived from, paired with the mesh.
    form_edges: Arc<[u32]>,
    /// The boundary and crease edges whose two faces can meet at a silhouette.
    pub(crate) edges: Arc<[OutlineEdge]>,
    /// The rigid local-to-world transform the frame gave the drawable.
    pub(crate) world_transform: DMat4,
    /// The ink the pick gave the outline: selection cyan, or an armed boolean's base ink.
    pub(crate) color: [f32; 4],
}

/// Builds the silhouette candidates of one mesh from its form edges.
///
/// Vertices are matched by position at one micrometre, the rule [`mesh::mesh_edges`] used when it
/// derived the list, so a flat-shaded mesh that stores one vertex per face still pairs the faces of
/// one fold. A malformed edge or degenerate triangle contributes nothing; a form edge with no
/// traced face is dropped rather than trusted.
fn outline_topology(mesh: &MeshData, form_edges: &[u32]) -> Vec<OutlineEdge> {
    fn position(mesh: &MeshData, index: u32) -> Option<DVec3> {
        let position = *mesh.positions.get(usize::try_from(index).ok()?)?;
        let point = DVec3::new(f64::from(position[0]), f64::from(position[1]), f64::from(position[2]));
        point.is_finite().then_some(point)
    }
    fn key(point: DVec3) -> Option<[i64; 3]> {
        let mut key = [0i64; 3];
        for (slot, value) in key.iter_mut().zip([point.x, point.y, point.z]) {
            let scaled = value * 1000.0;
            if !scaled.is_finite() || !(-9.0e18..=9.0e18).contains(&scaled) {
                return None;
            }
            *slot = scaled.round() as i64;
        }
        Some(key)
    }
    let pair = |a: [i64; 3], b: [i64; 3]| if a <= b { (a, b) } else { (b, a) };

    let mut lookup: HashMap<([i64; 3], [i64; 3]), usize> = HashMap::with_capacity(form_edges.len() / 2);
    let mut candidates: Vec<(DVec3, DVec3, Option<DVec3>, Option<DVec3>)> = Vec::with_capacity(form_edges.len() / 2);
    for edge in form_edges.as_chunks::<2>().0 {
        let (Some(a), Some(b)) = (position(mesh, edge[0]), position(mesh, edge[1])) else {
            continue;
        };
        let (Some(ka), Some(kb)) = (key(a), key(b)) else {
            continue;
        };
        if ka == kb {
            continue;
        }
        let edge_key = pair(ka, kb);
        if lookup.contains_key(&edge_key) {
            continue;
        }
        lookup.insert(edge_key, candidates.len());
        candidates.push((a, b, None, None));
    }
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let (Some(a), Some(b), Some(c)) =
            (position(mesh, triangle[0]), position(mesh, triangle[1]), position(mesh, triangle[2]))
        else {
            continue;
        };
        let Some(normal) = (b - a).cross(c - a).try_normalize() else {
            continue;
        };
        for (from, to) in [(a, b), (b, c), (c, a)] {
            let (Some(from_key), Some(to_key)) = (key(from), key(to)) else {
                continue;
            };
            if from_key == to_key {
                continue;
            }
            let Some(&index) = lookup.get(&pair(from_key, to_key)) else {
                continue;
            };
            let Some(candidate) = candidates.get_mut(index) else {
                continue;
            };
            if candidate.2.is_none() {
                candidate.2 = Some(normal);
            } else if candidate.3.is_none() {
                candidate.3 = Some(normal);
            }
        }
    }
    candidates
        .into_iter()
        .filter_map(|(a, b, first, second)| Some(OutlineEdge { a, b, first: first?, second }))
        .collect()
}

/// The lines of one picked product envelope, kept from the frame the renderer uploaded.
///
/// The renderer dashes the same lines in one pixel; the shell repeats them as the screen-space
/// selection outline, so an open frame picked by its edges reads as selected though its parts are
/// not (X162).
pub(crate) struct SelectedEnvelope {
    /// Local-space lines: the base ring and the top ring, closed, then one vertical per corner.
    pub(crate) lines: Vec<Vec<DVec3>>,
    /// The rigid local-to-world transform the uploaded frame gave the product.
    pub(crate) world_transform: DMat4,
    /// The ink the pick gave the envelope's lines.
    pub(crate) color: [f32; 4],
}

/// Builds the local lines of an envelope the way the renderer dashes them.
fn envelope_lines(outline: &[DVec2], corners: &[DVec2], height: f64) -> Vec<Vec<DVec3>> {
    if outline.len() < 2 || !height.is_finite() || height <= 0.0 {
        return Vec::new();
    }
    let mut lines = Vec::new();
    for z in [0.0, height] {
        let mut ring: Vec<DVec3> = outline.iter().map(|point| DVec3::new(point.x, point.y, z)).collect();
        if let Some(first) = outline.first() {
            ring.push(DVec3::new(first.x, first.y, z));
        }
        lines.push(ring);
    }
    for corner in corners {
        lines.push(vec![DVec3::new(corner.x, corner.y, 0.0), DVec3::new(corner.x, corner.y, height)]);
    }
    lines
}

/// The document facts a cached render frame is valid for (Y43).
///
/// The render frame is the tracer's input: geometry, materials, lights and the cutaway mark. Display
/// style and theme colours are applied when it is built, but the tracer does not read them, so a
/// camera move or a view style change does not rebuild the frame `Document::render_frame` hands out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RenderFrameKey {
    revision: Revision,
    visibility: u64,
    product: Option<Id>,
    directory: u64,
    materials: u64,
    interior: u64,
}

/// A just-duplicated node whose copy is in an open edit scope (X180).
///
/// The copy and the placement that follows share one undo entry; a click or Enter closes the scope
/// with the copy placed, while Escape or another dismissal rolls the copy back through the same
/// scope.
struct DuplicateCarry {
    /// The open edit scope holding the duplicate and its placement.
    scope: engine::EditScope,
    /// The selection before the copy was made, restored when the gesture is rolled back.
    previous_selection: Vec<Id>,
    /// Whether the object move has actually taken the copy into its hand.
    started: bool,
}

pub(crate) struct Document {
    pub(crate) session: Session,
    pub(crate) editor: Editor,
    kernel: TruckKernel,
    /// Derived node geometry keyed by the inputs it was built from; a rebuild reuses every node
    /// the editing did not touch.
    cache: EvaluationCache,
    scene: SceneFrame,
    /// This scene's views: their cameras, presets and the tree that lays them out. View state in
    /// the tab; the document never sees it (ADR 0029).
    pub(crate) layout: Layout,
    /// World-space bounds of the latest evaluation, so *Frame all* fits the objects the scene has
    /// now instead of the ones it had when the file opened.
    scene_bounds: Bounds,
    /// When the view was last fitted under no hand, and the sentence it is saying about it.
    ///
    /// A view nobody has framed follows the scene (X119), and a view too wide for perspective is
    /// fitted by the switch (X120). A camera that moved with no hand on it has to say so: the bar
    /// carries the sentence for [`FIT_NOTICE`] after the fit, then drops it.
    fit_notice: Option<FitNotice>,
    /// What the last import made, while the bar still owes the sentence.
    import_notice: Option<ImportNotice>,
    /// The import in flight, if one is creating its nodes a batch a frame.
    import_run: Option<ImportRun>,
    /// How many operations of the import in flight the document refused — a hole a class admits no
    /// cutout for, a band or a slot no command takes. The batch takes the run out of the document, so
    /// this count travels beside it and the bar's sentence adds it to the reader's own (X154).
    import_dropped: usize,
    scene_revision: Revision,
    /// The camera figure size the frame was built from, so a slider change rebuilds the figure
    /// without touching the document revision (U212).
    scene_camera_size_mm: f32,
    /// The editor's visibility revision the frame was built from. A hidden subtree changes the
    /// frame without touching the document revision, so the rebuild watches both (ADR 0065).
    scene_visibility: u64,
    /// The preview overlay's version the frame was built from. A previewing operation shows a node
    /// the document does not hold yet, so the frame follows the overlay as it follows the revision.
    scene_preview: u64,
    /// The open product the frame was built from. Openness is session view state, not a revision
    /// (ADR 0098), so the rebuild watches it here: opening a piece repaints its envelope ink
    /// without touching the document.
    scene_product: Option<Id>,
    /// The session's directory version the frame was built from.
    ///
    /// The directory is not the document, so a reload moves no revision (ADR 0148 §13); the rebuild
    /// watches the session's own counter instead, so a board whose thickness changed re-derives its
    /// panels without a restart and without pretending the person edited anything.
    scene_directory: u64,
    /// The session's render material library version the frame was built from.
    ///
    /// Like the directory, the library is not the document: a reload moves no revision, so the
    /// rebuild watches the session's own counter, and a picture a shop replaced reaches the frame
    /// without a restart (Y8).
    scene_materials: u64,
    /// The session's interior asset library version the frame was built from (N45).
    scene_interior: u64,
    /// The nodes carrying the saved cutaway flag, in tree order, refreshed with the frame (U184).
    cutaway_nodes: Vec<Id>,
    /// The cutaway nodes the current frame omits for the active view's eye (U184).
    scene_cutaway_omitted: Vec<Id>,
    /// The authored camera the frame was built looking through, whose own figure the frame omits
    /// (U235). Changing the view mode or camera must rebuild so the camera figure appears or hides.
    scene_look_through: Option<Id>,
    /// The decor pictures this tab decoded, one per material, so a board pays one decode and every
    /// panel cut from the same record shares the texels (Y8, Y7).
    decors: Decors,
    /// How the last rebuild cost, so a scene that takes more than a frame announces the next one.
    rebuild: Rebuild,
    /// The frame meter the on-screen display prints: the smoothed frame time and the last rebuild,
    /// upload and pick, each recorded where the work happens (U106).
    osd: osd::Meter,
    /// The rectangle the tool card drew last frame, so a press on it is chrome and never a pick.
    tool_card_rect: Option<egui::Rect>,
    /// Every authored drilling as the viewport draws it, rebuilt with the frame.
    ///
    /// A drilling draws no body (ADR 0272), so the overlay is the only thing that says where a bore
    /// is: the shapes are the derivation's own answer and are built here, once per rebuild, because
    /// painting them reads no document and a frame pays no derivation.
    pub(crate) drilling_shapes: Vec<crate::drilling_paint::DrillingShape>,
    /// Where the two gap plates drew last frame, by side, for the frame that reads them.
    ///
    /// A plate is a number in the middle of the run it measures and takes no pointer (X66): the click
    /// that lands on it is the click that makes the part, which is what a click in that space means.
    /// The count's plate is the other case — it stands beside the hand and on no run, so it senses
    /// the hand and keeps its press (`count_plate_rect`, U128).
    distance_plates: [Option<egui::Rect>; 2],
    /// Where the count of a row drew last frame.
    count_plate_rect: Option<egui::Rect>,
    /// Where the count of a row stands while the gesture lasts.
    ///
    /// A plate that followed the hand could never be pressed: the press would move the hand, the
    /// plate would follow it, and the click would land where the plate was — the maker's own
    /// complaint about a panel that runs away from the cursor, in a smaller shape (U128). It opens
    /// beside the hand and stands there until the gesture ends.
    count_plate_wanted: Option<egui::Pos2>,
    /// The point the tool card hangs from, kept for as long as the card is up.
    ///
    /// A card that followed the pointer could never be reached, because the hand that chases it is
    /// what moves it: the card opens where the hand was and stays there until the tool ends, so its
    /// fields and its two buttons are within reach (ADR 0119, U115).
    tool_card_anchor: Option<egui::Pos2>,
    /// The dimension runs this frame measured, in screen points, with whether the hand is on one.
    ///
    /// `update_fill` and `show_move_distances` measure before the frame's picture is drawn, and the
    /// viewport is an `egui` image painted after them: a run drawn at measuring time is covered by
    /// the model it measures. The runs are kept here and painted in the same late pass as the ghost
    /// (U128).
    dimensions: Vec<Dimension>,
    /// The pitch of a row this frame: the run between two neighbouring boards and its number.
    ///
    /// No field owns it — the pitch is what the count and the two airs add up to, not an input — so
    /// it is drawn as a thin run in the quiet ink, coaxially with the two measured airs (X135).
    pitch_dimension: Option<(egui::Pos2, egui::Pos2, String)>,
    /// The world endpoints of the pitch run, for its depth-tested marker.
    pitch_points: Option<(DVec3, DVec3)>,
    /// World capture lines drawn this frame as depth-tested markers, with their gamma ink.
    capture_segments: Vec<(DVec3, DVec3, [f32; 4])>,
    /// The context menu a right click opened over the scene, and what it is about (U92).
    ///
    /// It is view state of this document: the menu closes when the pointer picks outside it, when
    /// the tab changes, and on Escape, so no surface keeps a stale rectangle.
    context_menu: ui::ContextMenu,
    /// The rectangle the last drawn frame gave the split views: the scene under the chrome. The
    /// floating panels never narrow it (U72). The shell reads it to clip the work crosshair, and a
    /// frame drawn without a window reports the same rectangle, so the frame tests assert the
    /// geometry the window really uses (U78).
    scene_rect: Option<egui::Rect>,
    /// The window's GPU handles and this tab's render target; `None` in a headless run (U77).
    target: Option<Target>,
    file: FileMenu,
    /// Top-level sections of the loaded file that this build does not understand; written back on
    /// save so an older build never silently destroys a newer build's data.
    extra: PreservedSections,
    /// The factory's numbers the scene was built with: the lap a front takes past the opening and
    /// the material defaults a new panel takes (ADR 0240, ADR 0391).
    settings: project::SceneSettings,
    /// The factory numbers as last opened or saved, so an unsaved settings edit makes the tab dirty.
    settings_saved: project::SceneSettings,
    /// The camera figure's fixed world size, in millimetres, from the workspace settings (U212).
    camera_size_mm: f32,
    pub(crate) translate_gizmo: TranslateGizmo,
    /// Whether the window is currently hiding the pointer for the carry (ADR 0156).
    cursor_hidden: bool,
    pub(crate) rotate_gizmo: RotateGizmo,
    vertex_gizmo: VertexGizmo,
    pub(crate) contour_gizmo: ContourGizmo,
    pub(crate) draw_gizmo: DrawGizmo,
    pub(crate) extrude_gizmo: ExtrudeGizmo,
    /// The empty-space tool's ghost; armed by the ribbon, it follows the pointer and creates a part.
    pub(crate) fill_gizmo: FillGizmo,
    /// The insertion tool's ghost: the box of the catalogue record the next click places (O14).
    pub(crate) insert_gizmo: InsertGizmo,
    /// The contact gesture's preview: the plane or host face the next click writes (H5).
    pub(crate) contact_gizmo: ContactGizmo,
    /// The ruler's snapped point; the measurement itself lives in the editor (ADR 0118).
    pub(crate) measure_gizmo: MeasureGizmo,
    /// The live dimension tool pointer and preview (Z2).
    pub(crate) dimension_gizmo: DimensionGizmo,
    /// The by-points tool's snapped place; the points themselves live in the editor (U126).
    pub(crate) points_gizmo: PointsGizmo,
    /// The drill's snapped place; the mouth, the axis and the bores live in the editor (K10).
    pub(crate) drilling_gizmo: DrillingGizmo,
    /// The drilling line copied by Alt+drag, until the release writes it (U132).
    pub(crate) drill_copy: DrillCopy,
    /// The niche tool's overlay; the cell itself lives in the editor (ADR 0118).
    pub(crate) void_gizmo: VoidGizmo,
    /// The base node whose overlay holds a contour boolean's preview, while one is armed.
    ///
    /// The overlay is the session's and belongs to one node at a time, so the shell remembers whose
    /// it is and drops it when the mode leaves (G3, ADR 0093).
    boolean_preview: Option<model::Id>,
    /// The grips of the selected box: four base corners and six faces, one drag each.
    pub(crate) box_grips: BoxGrips,
    /// The camera focus cube and its live drag (U227).
    pub(crate) focus_gizmo: FocusGizmo,
    /// The camera whose next viewport click picks the focus distance (U227), when armed.
    ///
    /// View state: it moves no revision and dies with the tab.
    pub(crate) focus_pick: Option<Id>,
    /// The last pointer seen over the active view and its rectangle (U238), for focus-under-cursor.
    ///
    /// View state: it lets the card's button and the `F` key score the same pointer the viewport
    /// last showed, without turning a card click into a pick.
    view_pointer: Option<(egui::Rect, egui::Pos2)>,
    /// The rubber band a primary drag on empty space draws, between its press and its release (U103).
    ///
    /// Only work-area paint and the selection read it: no mode owns the rectangle, and the document
    /// never sees one.
    band: Option<ui::SelectionBand>,
    /// The exact-distance fields of the running fill gesture: their pins, locks and keyboard.
    pub(crate) distance_fields: DistanceFields,
    /// The measurement the fields draw, rebuilt from the ghost every frame (ADR 0103).
    pub(crate) distances: Option<Distances>,
    /// The face the fill's free axis is carried on, if the hand is carrying it (N23).
    fill_carriage: Option<Carriage>,
    /// The exact distances of the translate drag in progress, measured once when it starts.
    move_distances: Option<MoveDistances>,
    /// The carry of a just-duplicated copy and its open edit scope (X180).
    duplicate_carry: Option<DuplicateCarry>,
    /// The corner orientation widget, which owns the roll-ring drag across frames.
    gizmo: gizmo::Gizmo,
    /// The right-click menu of a running polyline: the kind of the next segment and the way out.
    draft_menu: ui::DraftMenu,
    highlighted: Vec<Id>,
    /// The base of an armed boolean the last upload marked in the base ink (X99).
    ///
    /// The arm is view state, so the frame is re-uploaded when it appears, when the base changes and
    /// when it is dropped: the ink follows the mode exactly as the selection's does.
    highlighted_base: Option<Id>,
    /// The selected line chains of the frame last uploaded, already carrying any drag preview, so
    /// the screen-space outline follows a moved path without a frame of lag.
    selected_chains: Vec<Polyline>,
    /// The picked drawables' silhouette topology of the frame last uploaded, for the same reason.
    selected_edges: Vec<SelectedEdges>,
    /// The picked product envelopes of the frame last uploaded, for the screen-space outline.
    selected_envelopes: Vec<SelectedEnvelope>,
    /// The workspace's selection ink and outline width the current frame and outline draw with (U196).
    selection: SelectionSettings,
    /// The world box of every container from the last rebuild. Which of them are open is read from
    /// the editor when the brackets are painted, so opening a level evaluates no node (U89).
    level_bounds: Vec<LevelBounds>,
    /// The brackets the last frame painted, so a frame test counts what the viewport really draws.
    pub(crate) brackets: Vec<open_frame::Bracket>,
    uploaded_preview: Option<PreviewKey>,
    /// The failure this tab last reported, drawn by the status bar of the window.
    pub(crate) last_error: Option<String>,
    /// The scene tree's live drag-target sentence, read by the status bar and cleared next frame (X178).
    pub(crate) tree_drag_hint: Option<String>,
    /// The nodes the last rebuild could not build, with the sentence each one reports.
    ///
    /// A boolean whose tool leaves no solid is a diagnostic on that body, not a dead frame: the
    /// rest of the scene still draws and still follows the pointer, and this list says which node
    /// went missing and why (W1).
    pub(crate) scene_failures: Vec<crate::scene_build::SceneFailure>,
    /// The sentence the last rebuild reported for its first failure, so the bar can drop it once
    /// the scene builds again instead of keeping a stale complaint under a working picture.
    scene_error: Option<String>,
    /// The window's display state, kept so a frame rebuilt outside the viewport draws what the
    /// viewport would.
    display: Display,
    /// Which snap kinds capture the pointer: the workspace's value, kept live here so a frame reads
    /// it without a settings lookup and the shell writes the file from it (U116).
    ///
    /// It is view state and never document data (ADR 0065): turning a kind off costs no revision and
    /// leaves no undo entry.
    snaps: model::SnapKinds,
    /// How a snap reads a corner above the drawing plane: the workspace's mode, live here for the
    /// same reason the kinds are (U119).
    snap_mode: model::SnapMode,
    /// The step and the turn the last frame's drag was handed, for a headless test to read (U156).
    #[cfg(test)]
    target_steps: (units::Length, Option<units::Degrees>),
    /// How far apart two corners of an imported model may be and still be one corner.
    ///
    /// The workshop's number, not the document's: the reader is handed it when a file is imported and
    /// the scene carries none of it, so two shops read one supplier's file by their own tolerance
    /// (W2, ADR 0264).
    weld: units::Length,
    /// The workshop's map from a K3 banding material number to a catalogue band record (K11).
    k3_banding: std::collections::BTreeMap<u32, model::ItemId>,
    /// Whether the kinds or the mode changed since the shell last wrote the workspace settings.
    snaps_changed: bool,
    /// Whether a view-cluster toggle changed the workspace's gizmo settings this frame (U217).
    gizmo_changed: bool,
    /// This tab's assistant: the conversation, the backend that answers it and the turn in flight.
    ///
    /// It sits in the payload because it is the tab's, not the window's: two open scenes hold two
    /// conversations, and a turn paused by switching tabs resumes where it stopped when the tab is
    /// in front again (J24). The panel itself — whether it is up and where it sits — is the shell's.
    pub(crate) chat: Chat,
    /// The render frame of the last `Document::render_frame` call and the document facts it was
    /// built from (Y43): camera moves, drags and draft passes reuse the tracer's input instead of
    /// evaluating the scene on every pointer frame.
    render_cache: Option<(RenderFrameKey, Arc<SceneFrame>)>,
    /// Independent cache revisions for the final render's geometry, material, light and camera
    /// (Y67): a frame comparison moves only the categories that actually changed.
    render_revisions: r#final::Revisions,
    /// The camera the last render requested, so a turn advances only the camera revision.
    render_camera: Option<Camera>,
    /// This tab's final render: its numbers, its run, its picture and the image a save writes.
    ///
    /// It lives in the tab and not in the window: a render is a mode of one scene, so switching
    /// documents must not show the plate of the cabinet that was in front a moment ago (U161).
    pub(crate) render_place: crate::render_place::RenderPlace,
    /// Each viewport leaf's live render pane, keyed by layout and leaf so switching layouts and
    /// switching a leaf back to the scene keeps the pane's numbers and picture (U219).
    render_panes: std::collections::HashMap<PaneKey, crate::render_place::RenderPlace>,
    /// Actions the render panes asked the shell to perform this frame (U219).
    render_pane_actions: Vec<(crate::render_place::RenderSlot, ui::render_page::Action)>,
    /// The tab's one fast render overlay over an authored camera view (Y69): view state only,
    /// never document data and never the Render place's kept picture.
    pub(crate) render_overlay: crate::render_overlay::RenderOverlay,
    /// The overlay strip action a click asked for this frame, taken after the workspace draws (Y69).
    render_overlay_action: Option<crate::render_overlay::OverlayAction>,
    /// The overlay strip rectangle drawn last frame, handed to `Chrome` so its clicks are chrome
    /// and never reach the scene underneath (Y69).
    overlay_rect: Option<egui::Rect>,
    /// The quick-render camera badge rectangles drawn last frame, one per authored camera view,
    /// handed to `Chrome` so a badge press never picks or clears the scene underneath (Y73).
    quick_render_rects: Vec<egui::Rect>,
    /// Whether this tab shows its render place instead of its scene (U161).
    pub(crate) render_open: bool,
    /// Whether the status bar should report the render save path was copied (Y50).
    pub(crate) render_copied: bool,
    /// The workspace preview performance mode for this tab's render places (Y68); view state,
    /// never document data, and the explicit Final Render keeps full quality.
    render_performance: ui::render_page::PerformanceMode,
    /// The workspace dust/volume settings shared by this tab's render places (Y94).
    render_volume: ui::settings::RenderVolumeSettings,
    /// How many times this tab has evaluated a new scene, for the X158 kitchen probes: a gesture
    /// that previews in view state moves no revision and evaluates nothing.
    #[cfg(test)]
    refreshes: usize,
}

/// The workspace's snap choice: what may capture the pointer, and how the answer reads.
///
/// The two travel together because they are one decision made in two places — a kind's cell in the
/// Snaps group and the mode's cell beside it — and because the shell writes the whole section of the
/// workspace file at once (U116, U119).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SnapChoice {
    /// Which kinds capture the pointer.
    pub(crate) kinds: model::SnapKinds,
    /// How a candidate above the tool's plane is read.
    pub(crate) mode: model::SnapMode,
}

/// The CPU half of a document prepared off the window's thread (X156).
///
/// Reading the file, decoding it and evaluating the first frame are the slow part of opening a large
/// scene; none of them needs the window's GPU state or its view state, so they travel back as this
/// value and [`Document::finish`] builds the tab on the frame it lands. It carries no `Rc` and no GPU
/// handle, which is what lets the worker thread send it.
pub(crate) struct Prepared {
    session: Session,
    kernel: TruckKernel,
    cache: EvaluationCache,
    decors: Decors,
    scene: SceneFrame,
    scene_bounds: Bounds,
    level_bounds: Vec<LevelBounds>,
    scene_failures: Vec<crate::scene_build::SceneFailure>,
    drilling_shapes: Vec<crate::drilling_paint::DrillingShape>,
    extra: PreservedSections,
    scene_settings: project::SceneSettings,
    camera_size_mm: f32,
    path: Option<std::path::PathBuf>,
}

impl Document {
    /// Builds a document around a session: evaluates the scene, fits every view and, when the window
    /// has a GPU, registers its own render target.
    ///
    /// The workspace defaults come from `settings` and the display diagnostics, including the
    /// active theme's viewport colours, from the window's `shell`; none of it ever enters the scene
    /// file. `render_state` is `None` in a headless run, where a test drives the real frame with no
    /// device and no window (U77).
    pub(crate) fn new(
        render_state: Option<&egui_wgpu::RenderState>,
        settings: &Settings,
        shell: &Shell,
        session: Session,
        extra: PreservedSections,
        parts: Option<Arc<dyn engine::PartSource>>,
    ) -> Result<Self, String> {
        let prepared = Self::prepare(session, extra, parts, settings.viewport.camera_size_mm)?;
        Self::finish(prepared, render_state, settings, shell.colors)
    }

    /// Prepares the slow CPU half of a document: resolves the workshop's instances and evaluates the
    /// first frame into the cache and the scene. `progress` names the stage and `cancel` stops the wait
    /// before the file is decoded; the work itself needs no window and no GPU (X156).
    pub(crate) fn prepare_open(
        path: &Path,
        workspace: Workspace,
        reader: &crate::opening::SceneReader,
        progress: &mut dyn FnMut(ui::home::OpeningStage),
        cancel: &dyn Fn() -> bool,
    ) -> Result<Prepared, String> {
        let scene = reader(
            path,
            &mut |stage| {
                progress(match stage {
                    project::ReadStage::Reading { bytes, total } => {
                        ui::home::OpeningStage::Reading { done: bytes, total }
                    }
                    project::ReadStage::Decoding => ui::home::OpeningStage::Decoding,
                });
            },
            cancel,
        )?;
        if cancel() {
            return Err(project::SceneFileError::Cancelled.to_string());
        }
        progress(ui::home::OpeningStage::Preparing);
        let extra = scene.extra().clone();
        let scene_settings = scene.settings();
        let project = scene.into_document();
        let session = Session::with_directory(project, workspace.directory)
            .with_interior(workspace.interior)
            .with_prototypes(workspace.prototypes)
            .with_skill_cards(workspace.skill_cards)
            .with_materials(workspace.library)
            .with_contact(crate::scene_build::contact_engine())
            .with_shapes(crate::contact_shapes::contact_shapes_engine())
            .with_mesh_boolean(crate::mesh_boolean::mesh_boolean_engine());
        let mut prepared = Self::prepare(session, extra, workspace.parts, workspace.camera_size_mm)?;
        prepared.scene_settings = scene_settings;
        prepared.path = Some(path.to_path_buf());
        Ok(prepared)
    }

    /// Evaluates a session's first frame off the window's thread, keeping everything the finished
    /// document derives from the scene before view state is applied.
    fn prepare(
        session: Session,
        extra: PreservedSections,
        parts: Option<Arc<dyn engine::PartSource>>,
        camera_size_mm: f32,
    ) -> Result<Prepared, String> {
        // The workshop's part documents are read before the first frame, so a hinge is drawn where
        // its record puts it instead of appearing a frame later (O13).
        let mut session = match parts {
            Some(source) => session.with_parts(source),
            None => session,
        };
        session.resolve_instances();
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        // The folder is known at construction, so the first frame already shows the decors a scene
        // names instead of painting them once and rebuilding them a frame later (Y7).
        let mut decors = Decors::new();
        let source: &dyn materials::PictureSource = session.materials();
        let materials = crate::scene_build::FrameMaterials::new(session.materials(), Some(source), &mut decors);
        let evaluated = crate::scene_build::evaluate_initial_with(
            &mut cache,
            &mut kernel,
            &session,
            &ViewFlags::default(),
            session.active_product(),
            materials,
            Some(camera_size_mm),
        )?;
        // The drillings the file already holds are drawn from the first frame, exactly as a rebuild
        // draws them: a hole the document keeps must not wait for the first edit to appear (ADR 0272).
        let drilling_shapes = crate::drilling_paint::shapes_of(&session, &ViewFlags::default());
        Ok(Prepared {
            session,
            kernel,
            cache,
            decors,
            scene: evaluated.frame,
            scene_bounds: evaluated.bounds,
            level_bounds: evaluated.levels,
            scene_failures: evaluated.failures,
            camera_size_mm,
            drilling_shapes,
            extra,
            scene_settings: project::SceneSettings::default(),
            path: None,
        })
    }

    /// Finishes a prepared document on the frame it lands: fits the views, applies the workspace's
    /// display state and, when the window has a GPU, registers and uploads this tab's target.
    pub(crate) fn finish(
        prepared: Prepared,
        render_state: Option<&egui_wgpu::RenderState>,
        settings: &Settings,
        colors: SceneColors,
    ) -> Result<Self, String> {
        let Prepared {
            mut session,
            kernel,
            cache,
            decors,
            mut scene,
            scene_bounds,
            level_bounds,
            scene_failures,
            drilling_shapes,
            camera_size_mm,
            extra,
            scene_settings,
            path,
        } = prepared;
        // A node the kernel refuses is reported from the first frame, exactly as it is from every
        // rebuild afterwards (W1).
        let scene_error = scene_failures.first().map(|failure| failure.message.clone());
        let last_error = scene_error.clone();
        let fit = home_camera(scene_bounds)?;
        let layout = Layout::new(fit, settings.viewport.opening_view, settings.viewport.style);
        let display = Display::of(&settings.viewport, colors);
        layout.apply_frame_display(&mut scene);
        display.apply(&mut scene);
        scene.camera = layout.active_effective_camera(session.project());

        let mut editor = Editor::new();
        // The fold and the pinned method of each tool are the ribbon state the workspace remembers; a
        // new tab opens the ribbon the way the user left the last one.
        editor.set_ribbon_open(settings.ribbon.open);
        editor.set_pinned_variants(settings.ribbon.pinned_variants.clone());
        let mut target = render_state.map(|render_state| Target::new(render_state, 1280, 800));
        if let Some(target) = target.as_mut() {
            target.upload(&scene)?;
        }
        let mut file = FileMenu::new();
        file.set_path(path);
        session.set_panel_defaults(scene_settings.panel);

        let mut document = Self {
            scene_revision: session.project().revision(),
            scene_camera_size_mm: camera_size_mm,
            scene_visibility: 0,
            scene_preview: session.preview_version(),
            scene_product: session.active_product(),
            scene_directory: session.directory_version(),
            scene_materials: session.materials_version(),
            scene_interior: session.interior_version(),
            cutaway_nodes: cutaway_nodes(session.project()),
            scene_cutaway_omitted: render_eye(session.project())
                .map(|eye| cutaway_omitted(session.project(), &cutaway_nodes(session.project()), eye))
                .unwrap_or_default(),
            scene_look_through: None,
            decors,
            rebuild: Rebuild::default(),
            osd: osd::Meter::default(),
            tool_card_rect: None,
            drilling_shapes,
            distance_plates: [None; 2],
            dimensions: Vec::new(),
            pitch_dimension: None,
            pitch_points: None,
            capture_segments: Vec::new(),
            count_plate_rect: None,
            count_plate_wanted: None,
            tool_card_anchor: None,
            context_menu: ui::ContextMenu::default(),
            scene_rect: None,
            session,
            editor,
            kernel,
            cache,
            scene,
            layout,
            scene_bounds,
            fit_notice: None,
            import_notice: None,
            import_run: None,
            import_dropped: 0,
            target,
            file,
            extra,
            settings: scene_settings,
            settings_saved: scene_settings,
            camera_size_mm,
            translate_gizmo: TranslateGizmo::default(),
            cursor_hidden: false,
            rotate_gizmo: RotateGizmo::default(),
            vertex_gizmo: VertexGizmo::default(),
            contour_gizmo: ContourGizmo::default(),
            draw_gizmo: DrawGizmo::new(),
            extrude_gizmo: ExtrudeGizmo::default(),
            fill_gizmo: FillGizmo::default(),
            insert_gizmo: InsertGizmo::default(),
            contact_gizmo: ContactGizmo::default(),
            measure_gizmo: MeasureGizmo::default(),
            dimension_gizmo: DimensionGizmo::default(),
            points_gizmo: PointsGizmo::new(),
            drilling_gizmo: DrillingGizmo::new(),
            drill_copy: DrillCopy::new(),
            void_gizmo: VoidGizmo,
            boolean_preview: None,
            box_grips: BoxGrips::default(),
            focus_gizmo: FocusGizmo::default(),
            focus_pick: None,
            view_pointer: None,
            band: None,
            distance_fields: DistanceFields::default(),
            distances: None,
            fill_carriage: None,
            move_distances: None,
            duplicate_carry: None,
            gizmo: gizmo::Gizmo::default(),
            draft_menu: ui::DraftMenu::default(),
            highlighted: Vec::new(),
            highlighted_base: None,
            selected_chains: Vec::new(),
            selected_edges: Vec::new(),
            selected_envelopes: Vec::new(),
            selection: settings.selection.clone(),
            uploaded_preview: None,
            level_bounds,
            brackets: Vec::new(),
            last_error,
            tree_drag_hint: None,
            scene_failures,
            scene_error,
            display,
            snaps: settings.snaps.kinds(),
            snap_mode: settings.snaps.mode,
            #[cfg(test)]
            target_steps: (settings.snaps.move_step(), settings.snaps.turn_step()),
            snaps_changed: false,
            gizmo_changed: false,
            weld: settings.files.weld(),
            k3_banding: settings
                .files
                .k3_banding
                .iter()
                .filter_map(|(number, text)| Some((*number, text.parse::<model::ItemId>().ok()?)))
                .collect(),
            chat: Chat::new(),
            render_cache: None,
            render_revisions: r#final::Revisions::default(),
            render_camera: None,
            render_place: {
                let mut place = crate::render_place::RenderPlace::new();
                place.set_performance(settings.render_performance);
                settings.render_volume.apply_to(place.settings_mut());
                place
            },
            render_panes: std::collections::HashMap::new(),
            render_pane_actions: Vec::new(),
            render_overlay: crate::render_overlay::RenderOverlay::new(),
            render_overlay_action: None,
            overlay_rect: None,
            quick_render_rects: Vec::new(),
            render_open: false,
            render_copied: false,
            render_performance: settings.render_performance,
            render_volume: settings.render_volume.clone(),
            #[cfg(test)]
            refreshes: 0,
        };
        // The prepared frame was evaluated with the document's active camera eye; when the free
        // viewport's own eye cuts a wall differently, rebuild it once before the first frame (U184).
        if document.cutaway_omitted_now() != document.scene_cutaway_omitted {
            document.refresh()?;
        }
        // Compiling the final render's shader is deferred to a background thread at open, so the
        // first render starts with the tracer ready instead of paying the driver's compile on the
        // start frame (Y43).
        document.render_place.warm(render_state);
        document.render_overlay.warm(render_state);
        Ok(document)
    }

    /// Installs the workshop's numbers the shell read at start (O2).
    ///
    /// The profile is session state and never document data (ADR 0191), so every document the
    /// window builds — the first, a new tab, a scene opened from disk — is measured by the shop
    /// that opened it, and a scene written in another shop is measured by this one.
    pub(crate) fn use_standards(&mut self, standards: &model::Standards) {
        self.session.set_profile(standards.profile.clone());
    }

    /// Writes the scene and marks the document as saved.
    pub(crate) fn save(&mut self, path: &Path) -> Result<(), String> {
        SceneWriter::new(path, self.extra.clone()).with_settings(self.settings).write(self.session.project())?;
        self.mark_saved();
        self.file.set_path(Some(path.to_owned()));
        Ok(())
    }

    /// The system-picker order a mesh export of this scene asks for, in `format`.
    pub(crate) fn export_mesh_order(&self, format: export::MeshFormat, lang: Lang) -> crate::file_picker::Order {
        self.file.mesh_order(format, lang)
    }

    /// Evaluates the document's geometry for a mesh export, optionally narrowed to selected roots.
    ///
    /// The evaluation reuses this tab's cache, kernel and decoded materials but applies the default
    /// view flags and no camera figure, so hidden nodes and cutaway branches of the whole document
    /// are included. It writes no document field, revision, selection or undo entry.
    pub(crate) fn export_mesh_scene(&mut self, selection: Option<&[Id]>) -> Result<export::MeshScene, String> {
        let Self { cache, kernel, session, decors, .. } = self;
        crate::scene_build::export_mesh_from_cache(cache, kernel, session, decors, selection)
    }

    /// The writer a save a caller asked for goes through, or `None` while the scene has no path.
    ///
    /// It is the same writer, the same file and the same sections as [`Self::save`]; the channel
    /// cannot borrow the document itself (the batch holds the session), so it takes the path and the
    /// sections and writes exactly what the person's *Save* would (X114). A scene that was never
    /// saved has no file to write, and the caller is told that instead of being given one.
    pub(crate) fn save_sink(&self) -> Option<SceneWriter> {
        let path = self.file.path()?;
        Some(SceneWriter::new(path, self.extra.clone()).with_settings(self.settings))
    }

    /// Imports a supplier's model into this scene as mesh objects, in one undo entry.
    ///
    /// The file is read and parsed before the document is touched, so a model the reader refuses
    /// leaves the scene exactly as it was; what it holds then lands as one object per mesh, inside
    /// the container a creation tool would use, and the whole import is one edit scope — a glTF of
    /// three parts is one undo step, not three ([ADR 0003] for the units, [ADR 0263] for the asset).
    ///
    /// The object is named by the file when the file names it and by the file's own name otherwise,
    /// which is what a person reads in the tree; the mesh keeps the file's own coordinates, because
    /// the origin a model has is the one its author chose.
    ///
    /// [ADR 0003]: ../docs/decisions/0003-length-is-integer-micrometres.md
    /// [ADR 0263]: ../docs/decisions/0263-a-mesh-is-an-asset-the-scene-names.md
    pub(crate) fn import_model(&mut self, path: &Path) -> Result<usize, String> {
        let bytes = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
        // The tolerance is the workspace's, and the reader is the one place it reaches the file.
        let options = import::ImportOptions::new(self.weld);
        let imported = import::read_with(&bytes, &options).map_err(|error| error.to_string())?;
        if imported.welded() > 0 {
            log::info!(
                "{}: the weld joined {} corners at {} µm",
                path.display(),
                imported.welded(),
                self.weld.micrometres()
            );
        }
        let parent = self.editor.creation_target(self.session.project());
        // The file's own name, without its extension, is what an unnamed mesh is called in the tree.
        let fallback = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let scope = self.session.edit_scope();
        let mut created = Vec::new();
        for mesh in imported.meshes() {
            let name = mesh
                .name()
                .map(str::to_owned)
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| fallback.clone());
            let name = if name.trim().is_empty() { "Imported model".to_owned() } else { name };
            let params = engine::ObjectMeshCreate {
                parent,
                name,
                positions: mesh.mesh().positions().to_vec(),
                faces: mesh.mesh().faces().to_vec(),
                placement: Placement::IDENTITY,
            };
            let params = serde_json::to_value(params).map_err(|error| error.to_string())?;
            let outcome = self
                .session
                .dispatch_in(scope, engine::OBJECT_MESH_CREATE_ID, &params)
                .map_err(|error| error.to_string())?;
            if let Some(id) = outcome.created_id() {
                created.push(id);
            }
        }
        // The scope closes with the whole import in it, and the objects it made are what the person
        // is looking at: a selected object is what the card, the gizmos and the next gesture act on.
        self.session.end_edit();
        self.editor.select_nodes(created.clone());
        self.refresh()?;
        Ok(created.len())
    }

    /// What a Basis reader kept out of the tree, so a shop is told what the file carried and the
    /// document did not take: the program's undo history and the bytes after the last stream.
    fn log_basis(document: &import::basis::Document, path: &Path) {
        if let Some(kind) = document.kind() {
            log::info!("{}: a Basis {} document, version {}", path.display(), kind.extension(), document.version());
        } else {
            log::info!(
                "{}: a Basis document of type {:?}, which this build imports by its content alone",
                path.display(),
                document.file_type()
            );
        }
        for part in document.stripped() {
            log::info!("{}: the file's {part} history is not document data and was left out", path.display());
        }
        if !document.tail().is_empty() {
            log::info!("{}: {} bytes follow the last stream and are not framed", path.display(), document.tail().len());
        }
    }

    /// The file's element list as one line per element: `name;length;width;thickness` in millimetres.
    ///
    /// The order is the file's own, a size the file does not state is an empty field, and the name is
    /// the decoded CP1251 word the part goes by. Nothing is dropped: a banded edge, a bought hinge and
    /// a shelf are all elements, and the list is what named the parts of the scene (K11).
    fn element_list(elements: &[import::k3::Element]) -> String {
        let mut text = String::new();
        for element in elements {
            let field = |index: usize| {
                element
                    .size
                    .and_then(|size| size.get(index).copied())
                    .map(|value| format!("{value}"))
                    .unwrap_or_default()
            };
            text.push_str(&format!("{};{};{};{}\n", element.name, field(0), field(1), field(2)));
        }
        text
    }

    /// Imports a K3-Mebel project into this scene, in one undo entry.
    ///
    /// The file's own reader answers what it proved — one welded body per prototype, one placement
    /// per leaf, the guides, and the element list the parts are named by — and the shell turns that
    /// into the document's objects with the commands that already exist: one `object.mesh.create`
    /// per placed body and one `object.path.create` per guide, all inside one edit scope, so a
    /// whole cabinet is one undo step. The file is read before the document is touched, so a project
    /// the reader refuses leaves the scene exactly as it was ([ADR 0264] is the model reader's own
    /// decision about a supplier's part; a K3 project is the shop's own work).
    ///
    /// A part the document's model cannot hold yet — the machining, the material, the UV — is not
    /// invented: the reader counts it and the shell says how many things it placed.
    #[cfg(test)]
    pub(crate) fn import_project(&mut self, path: &Path) -> Result<usize, String> {
        self.start_import(path)?;
        let mut made = 0;
        while self.import_running() {
            made = self.import_step()?;
        }
        Ok(made)
    }

    /// Whether an import is still creating its nodes.
    pub(crate) fn import_running(&self) -> bool {
        self.import_run.is_some()
    }

    /// How far the import in flight has got: the nodes made and the nodes the file asks for.
    pub(crate) fn import_progress(&self) -> Option<(usize, usize)> {
        self.import_run.as_ref().map(|run| (run.next, run.plan.nodes().len()))
    }

    /// Reads a K3 project and opens one edit scope for it, without creating a node yet.
    ///
    /// The reading and the conversion are the file's whole answer — what a document would hold — and
    /// they happen here, once. The nodes themselves are created by [`Self::import_step`], a batch a
    /// frame, so the shell can count them and the window keeps drawing. A file the reader refuses
    /// leaves the scene and the undo history exactly as they were.
    pub(crate) fn start_import(&mut self, path: &Path) -> Result<(), String> {
        let bytes = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
        self.start_import_bytes(path, bytes)
    }

    /// Starts an import from bytes the caller already has, which is what a test hands over.
    ///
    /// The path is only a name here: it is what the bar and the log say the objects came from, and
    /// nothing is read from it.
    pub(crate) fn start_import_bytes(&mut self, path: &Path, bytes: Vec<u8>) -> Result<(), String> {
        if self.import_run.is_some() {
            return Err("an import is already running".to_owned());
        }
        // Two containers a workshop's other programs write, read by two readers that answer the same
        // plan: which container it is comes from its own magic, never from the name on disk.
        let (plan, elements) = if import::k3::starts(&bytes) {
            let project = import::k3::read(&bytes).map_err(|error| error.to_string())?;
            let plan = project.plan().map_err(|error| error.to_string())?;
            (plan, Self::element_list(project.elements()))
        } else if import::basis::starts(&bytes) {
            let document = import::basis::read(&bytes).map_err(|error| error.to_string())?;
            Self::log_basis(&document, path);
            (document.plan().map_err(|error| error.to_string())?, String::new())
        } else {
            return Err(format!("{}: the file is neither a K3 project nor a Basis document", path.display()));
        };
        let fallback = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .filter(|stem| !stem.trim().is_empty())
            .unwrap_or_else(|| "K3 project".to_owned());
        let root = self.editor.creation_target(self.session.project());
        self.import_dropped = 0;
        // The plan is the whole file's answer, decided before the first node is created, so the
        // import is one planned edit: the document is copied once instead of once per command, and a
        // step that refuses ends the import instead of leaving a quarter of a kitchen in the scene
        // (K18).
        let scope = self.session.planned_edit_scope();
        let ids: Vec<Option<model::Id>> = vec![None; plan.nodes().len()];
        self.import_run = Some(ImportRun {
            path: path.to_path_buf(),
            banding: plan.banding(),
            plan,
            elements,
            fallback,
            scope,
            root,
            ids,
            created: Vec::new(),
            next: 0,
        });
        Ok(())
    }

    /// Creates the next batch of the import in flight, and closes it when the plan is spent.
    ///
    /// Answers how many objects the whole import has made so far. A command the document refuses,
    /// half way through a kitchen, takes the whole scope back — a quarter of a cabinet in the scene
    /// would be worse than a sentence — and the job ends with the error.
    pub(crate) fn import_step(&mut self) -> Result<usize, String> {
        let Some(mut run) = self.import_run.take() else { return Ok(0) };
        let scope = run.scope;
        let root = run.root;
        let banding = run.banding;
        let fallback = run.fallback.clone();
        let budget = run.next.saturating_add(IMPORT_BATCH).min(run.plan.nodes().len());
        while run.next < budget {
            let index = run.next;
            let Some(node) = run.plan.nodes().get(index) else { break };
            let parent = node.parent.and_then(|parent| run.ids.get(parent).copied().flatten()).unwrap_or(root);
            let name = node.resolved_name(&fallback);
            let created = self.create_planned(scope, parent, name.clone(), node, banding).and_then(|id| {
                let Some(id) = id else { return Ok(None) };
                // A board's class is written by the command that creates its panel, so the file's
                // own pair of writes is one create and not a create followed by a property.
                if let Some(class) = node.class
                    && !matches!(node.kind, import::plan::PlannedKind::Panel { .. })
                {
                    self.import_class(scope, id, class, &name)?;
                }
                // The shop's own word stays beside a node whose geometry named it instead (I8).
                if let Some(source) = node.source_name() {
                    self.import_source_name(scope, id, source, &name)?;
                }
                Ok(Some(id))
            });
            let id = match created {
                Ok(id) => id,
                Err(error) => {
                    self.session.cancel_edit(scope);
                    return Err(error);
                }
            };
            if let Some(slot) = run.ids.get_mut(index) {
                *slot = id;
            }
            if let Some(id) = id {
                run.created.push(id);
            }
            run.next = index.saturating_add(1);
        }
        let finished = run.next >= run.plan.nodes().len();
        let made = run.created.len();
        if !finished {
            self.import_run = Some(run);
            return Ok(made);
        }
        self.import_run = Some(run);
        self.finish_import()?;
        Ok(made)
    }

    /// Closes an import whose nodes are all created: the file's element list, the edit scope, the
    /// sentence the bar owes and the selection the person sees.
    fn finish_import(&mut self) -> Result<(), String> {
        let Some(run) = self.import_run.take() else { return Ok(()) };
        let ImportRun { path, plan, scope, created, ids, elements, fallback, .. } = run;
        let made = created.len();
        let dropped = self.import_dropped;
        // The file's own element list goes with the import: the scene keeps the names and sizes the
        // product was built from, so a part traces back to the file that named it (K11).
        if let Some(product) = ids.first().copied().flatten()
            && !elements.is_empty()
        {
            let params = engine::NodePropertySet {
                node: product,
                key: model::K3_ELEMENTS.to_owned(),
                value: model::PropertyValue::text(&elements),
            };
            let parsed = serde_json::to_value(params).map_err(|error| error.to_string())?;
            self.session
                .dispatch_in(scope, engine::node_cmds::NODE_PROPERTY_SET_ID, &parsed)
                .map_err(|error| error.to_string())?;
        }
        // The joints a fixing file states become connections on the panels they cross (K31), in
        // the same edit scope as the nodes, so one undo takes the whole file back out.
        for connection in plan.connections() {
            let Some(host) = ids.get(connection.host).copied().flatten() else { continue };
            let mut joints = vec![model::Joint::new(
                host,
                model::MachiningAnchor::Edge { edge: model::EdgeRef::Rect { edge: connection.host_edge } },
            )];
            if let Some((second, side)) = connection.second
                && let Some(panel) = ids.get(second).copied().flatten()
                && panel != host
            {
                joints.push(model::Joint::new(panel, model::MachiningAnchor::Face { side }));
            }
            let params = engine::ConnectionCreate {
                fastener: connection.fastener,
                joints,
                span: model::FastenSpan::Whole,
                rule: None,
                plug: model::Plug::Auto,
                patch: false,
            };
            let params = serde_json::to_value(params).map_err(|error| error.to_string())?;
            self.dispatch_imported(scope, engine::CONNECTION_CREATE_ID, params, &fallback)?;
        }
        self.log_import(&path, &plan);
        // The scope closes with the whole import in it and the top of what it put in the scene is
        // selected: a selected object is what the card, the gizmos and the next gesture act on, and
        // the top is one node of a kitchen — the product — where every part of it is thousands.
        //
        // Selecting all of them is what the shell did until 2026-12-10, and a selection of seven
        // thousand made every frame cost the whole document: the card, the gizmo, the ribbon and the
        // tree each read the selection per member, so the window ran at one frame a second after a
        // kitchen landed (measured: 745 ms against 5 ms with nothing selected, K18).
        self.session.end_edit();
        let top: Vec<model::Id> = plan
            .nodes()
            .iter()
            .zip(ids.iter())
            .filter(|(node, _)| node.parent.is_none())
            .filter_map(|(_, id)| *id)
            .collect();
        self.editor.select_nodes(top);
        self.refresh()?;
        // What the reader left behind and what the document refused are one number to the person:
        // both are things the file stated and the scene does not hold (X154).
        let left_behind = plan.not_carried().saturating_add(dropped);
        let not_carried = (left_behind > 0).then(|| {
            Message::counted(
                left_behind,
                Message::StatusImportNotCarriedOne,
                Message::StatusImportNotCarriedFew,
                Message::StatusImportNotCarriedMany,
            )
        });
        self.import_notice = Some(ImportNotice {
            since: Instant::now(),
            landed: Message::counted(
                made,
                Message::StatusImportedOne,
                Message::StatusImportedFew,
                Message::StatusImportedMany,
            ),
            not_carried,
        });
        Ok(())
    }

    /// Says what a finished import replaced instead of creating, one line per kind.
    fn log_import(&self, path: &Path, plan: &import::plan::Plan) {
        let skipped = plan.skipped();
        if skipped.panels > 0 {
            log::info!(
                "{}: {} boards became panels, {} band strips named no edge and {} bores were left behind",
                path.display(),
                skipped.panels,
                skipped.bands,
                skipped.bores
            );
        }
        // One sentence about the workshop map, so a shop that has not written its K3 numbers down
        // reads why its boards arrive bare instead of finding seven warnings with the same cause.
        if skipped.panels > 0 && plan.banding().is_none() {
            log::info!(
                "{}: the file states no banding material (or more than one) this build can name, so the boards' edges stay bare",
                path.display()
            );
        }
        if skipped.unnamed > 0 {
            log::warn!(
                "{}: {} boards kept the shell's own name: the element list states no part for them",
                path.display(),
                skipped.unnamed
            );
        }
        if skipped.unnamed_parts > 0 {
            log::warn!(
                "{}: {} placed parts kept the shell's own name: the element list proves no row that names them",
                path.display(),
                skipped.unnamed_parts
            );
        }
        if plan.corrected_names() > 0 {
            log::warn!(
                "{}: {} source names were machine-like or contradicted the geometry, so the geometry named those nodes and the file's own name is kept as `{}`",
                path.display(),
                plan.corrected_names(),
                model::SOURCE_NAME
            );
        }
        if skipped.boxed > 0 {
            log::warn!(
                "{}: {} boards did not state the whole outline of their blank and were laid down as their box",
                path.display(),
                skipped.boxed
            );
        }
        if skipped.machining > 0 {
            log::warn!(
                "{}: {} machining records (grooves, milling passes) are not carried: a panel has no field for them yet",
                path.display(),
                skipped.machining
            );
        }
        if skipped.milling > 0 {
            log::warn!(
                "{}: the file states {} milling records; a board becomes a panel with its outline and its holes, and a toolpath is not carried",
                path.display(),
                skipped.milling
            );
        }
        if skipped.unconverted > 0 {
            log::warn!(
                "{}: {} panel containers were kept as containers: their blank did not state an outline this build reads",
                path.display(),
                skipped.unconverted
            );
        }
        if skipped.solids > 0 {
            log::info!(
                "{}: {} parts are drawn from the solid their prototype states (a cylinder or a box) and not from a block of meshes",
                path.display(),
                skipped.solids
            );
        }
        if skipped.symbols > 0 {
            log::info!(
                "{}: {} fixing symbols are left behind; the fixing arrives as its drilling line and joint (K31)",
                path.display(),
                skipped.symbols
            );
        }
        if skipped.degenerate > 0 {
            log::warn!(
                "{}: {} prototypes have no surface area and became no object (K31)",
                path.display(),
                skipped.degenerate
            );
        }
        // What the shape fit carried and what it left as a mesh, counted apart: a box that arrives as
        // a box is what a maker can type, and a hinge that stays a mesh is not a failure (K15).
        let meshes =
            plan.nodes().iter().filter(|node| matches!(node.kind, import::plan::PlannedKind::Body { .. })).count();
        if skipped.primitives > 0 || meshes > 0 {
            log::info!(
                "{}: {} parts arrived as the shape their own surface states (a box, a ball or a cone), {} stay the meshes the file drew",
                path.display(),
                skipped.primitives,
                meshes
            );
        }
        // What a reader could not make an object of, named kind by kind: a scene states a dozen
        // kinds this build frames and a dozen it does not, and one number would not say which (I3).
        for (kind, count) in plan.kinds() {
            log::info!("{}: {count} × {kind} are not made into objects yet", path.display());
        }
        for refused in plan.refused() {
            log::warn!("{}: the import made no object of {refused}", path.display());
        }
    }

    /// Creates one planned node with the command its kind calls for.
    fn create_planned(
        &mut self,
        scope: engine::EditScope,
        parent: model::Id,
        name: String,
        node: &import::plan::Planned,
        banding: Option<u32>,
    ) -> Result<Option<model::Id>, String> {
        use import::plan::PlannedKind;
        let outcome = match &node.kind {
            PlannedKind::Product { envelope } => {
                let params = engine::ProductCreate {
                    parent,
                    name,
                    class: node.class,
                    envelope: envelope.clone(),
                    placement: node.placement,
                };
                let params = serde_json::to_value(params).map_err(|error| error.to_string())?;
                self.session.dispatch_in(scope, engine::product_cmds::PRODUCT_CREATE_ID, &params)
            }
            PlannedKind::Component => {
                let params = engine::AssemblyCreate { parent, name, placement: node.placement };
                let params = serde_json::to_value(params).map_err(|error| error.to_string())?;
                self.session.dispatch_in(scope, engine::node_cmds::ASSEMBLY_CREATE_ID, &params)
            }
            PlannedKind::Body { mesh, material, .. } => {
                let params = engine::ObjectMeshCreate {
                    parent,
                    name: name.clone(),
                    positions: mesh.positions().to_vec(),
                    faces: mesh.faces().to_vec(),
                    placement: node.placement,
                };
                let params = serde_json::to_value(params).map_err(|error| error.to_string())?;
                let outcome = self
                    .session
                    .dispatch_in(scope, engine::OBJECT_MESH_CREATE_ID, &params)
                    .map_err(|error| error.to_string())?;
                // A part of a fitting wears the material the file states for it, matched by name:
                // the reader hands over the file's own words and never a record (I3).
                if let Some(id) = outcome.created_id()
                    && let Some(material) = material.as_ref()
                {
                    self.import_material(scope, id, material, &name)?;
                }
                Ok(outcome)
            }
            // A part whose own surface is a shape the editor builds from numbers is created by the
            // command that builds that shape (K15, ADR 0270): a box through the constructive box a
            // maker draws and can resize, a ball or a cone through the primitive's own parameters. The
            // class is not touched — the file stated none this build carries — so the object arrives
            // unclassified, which is what it is (K9).
            PlannedKind::Primitive { solid } => {
                let outcome = match solid {
                    import::plan::PlannedSolid::Cuboid { width, depth, height } => {
                        let params = engine::ObjectCuboidCreate {
                            parent,
                            name,
                            width: *width,
                            depth: *depth,
                            height: *height,
                            placement: node.placement,
                        };
                        let params = serde_json::to_value(params).map_err(|error| error.to_string())?;
                        self.session.dispatch_in(scope, engine::OBJECT_CUBOID_CREATE_ID, &params)
                    }
                    import::plan::PlannedSolid::Sphere { radius } => {
                        let sphere = model::Sphere::new(*radius, model::DEFAULT_SEGMENTS, model::DEFAULT_BANDS)
                            .map_err(|error| error.to_string())?;
                        let params = engine::ObjectPrimitiveCreate {
                            parent,
                            name,
                            primitive: model::PrimitiveShape::Sphere(sphere),
                            placement: node.placement,
                        };
                        let params = serde_json::to_value(params).map_err(|error| error.to_string())?;
                        self.session.dispatch_in(scope, engine::OBJECT_PRIMITIVE_CREATE_ID, &params)
                    }
                    import::plan::PlannedSolid::Cone { base_radius, top_radius, height } => {
                        let cone = model::Cone::new(*base_radius, *top_radius, *height, model::DEFAULT_SEGMENTS)
                            .map_err(|error| error.to_string())?;
                        let params = engine::ObjectPrimitiveCreate {
                            parent,
                            name,
                            primitive: model::PrimitiveShape::Cone(cone),
                            placement: node.placement,
                        };
                        let params = serde_json::to_value(params).map_err(|error| error.to_string())?;
                        self.session.dispatch_in(scope, engine::OBJECT_PRIMITIVE_CREATE_ID, &params)
                    }
                };
                return Ok(outcome.map_err(|error| error.to_string())?.created_id());
            }
            // A drilling line is the file's own statement: the frame it stands at, one bore and the
            // line's length. It is not measured against the document being built — a hardware
            // document holds no board at all and a board may land after the line — so the command is
            // told that here, and the panels derive whatever the line crosses (I4).
            PlannedKind::Drilling { spec, drill_mode, .. } => {
                let params = engine::DrillingCreate {
                    parent,
                    name,
                    placement: node.placement,
                    near: spec.near,
                    far: spec.far,
                    length: spec.length,
                    drilled: spec.drilled,
                    measure: false,
                };
                let params = serde_json::to_value(params).map_err(|error| error.to_string())?;
                let outcome = self
                    .session
                    .dispatch_in(scope, engine::DRILLING_CREATE_ID, &params)
                    .map_err(|error| error.to_string())?;
                if let Some(id) = outcome.created_id()
                    && let Some(mode) = drill_mode
                {
                    // The program's own `DrillMode` is kept as a typed property and never
                    // interpreted: nothing in the corpus proves what 1 and 2 mean (I1).
                    let request = engine::NodePropertySet {
                        node: id,
                        key: DRILLING_MODE_KEY.to_owned(),
                        value: model::PropertyValue::Integer { value: *mode },
                    };
                    let request = serde_json::to_value(request).map_err(|error| error.to_string())?;
                    self.session
                        .dispatch_in(scope, engine::node_cmds::NODE_PROPERTY_SET_ID, &request)
                        .map_err(|error| error.to_string())?;
                }
                Ok(outcome)
            }
            PlannedKind::Guide { from, to } => {
                let Some((path_of_guide, placement)) = guide_path(*from, *to) else {
                    return Ok(None);
                };
                let params = engine::ObjectPathCreate { parent, name, path: path_of_guide, placement };
                let params = serde_json::to_value(params).map_err(|error| error.to_string())?;
                self.session.dispatch_in(scope, engine::OBJECT_PATH_CREATE_ID, &params)
            }
            // A solid the file states as a history is one command: its profile, its holes and the
            // steps it already froze, so a fitting arrives as the body the file drew rather than as
            // a node per operation with a cutter spent on the way (I5).
            PlannedKind::Constructive { profile, steps, material, .. } => {
                let steps = steps
                    .iter()
                    .map(|step| engine::ConstructiveStep {
                        op: step.op,
                        tool: step.name.clone(),
                        placement: step.placement,
                        body: match &step.shape {
                            import::plan::StepShape::Swept(swept) => engine::ConstructiveTool::Extrude {
                                path: swept.path.clone(),
                                holes: swept.holes.clone(),
                                height: swept.height,
                            },
                            import::plan::StepShape::Mesh(mesh) => engine::ConstructiveTool::Mesh {
                                positions: mesh.positions().to_vec(),
                                faces: mesh.faces().to_vec(),
                            },
                        },
                    })
                    .collect();
                let params = engine::ObjectConstructiveCreate {
                    parent,
                    name: name.clone(),
                    placement: node.placement,
                    path: profile.path.clone(),
                    holes: profile.holes.clone(),
                    height: profile.height,
                    steps,
                };
                let params = serde_json::to_value(params).map_err(|error| error.to_string())?;
                let outcome = self
                    .session
                    .dispatch_in(scope, engine::OBJECT_CONSTRUCTIVE_CREATE_ID, &params)
                    .map_err(|error| error.to_string())?;
                // The file's own words on the body's material, matched by name like a part's (I3).
                if let Some(id) = outcome.created_id()
                    && let Some(material) = material.as_ref()
                {
                    self.import_material(scope, id, material, &name)?;
                }
                Ok(outcome)
            }
            // A furniture profile is one command: its section contour, guide and end treatments
            // travel as the command's own parameters, in the import's one edit scope.
            PlannedKind::Profile { member } => {
                let params = engine::ObjectProfileCreate {
                    parent,
                    name: name.clone(),
                    placement: node.placement,
                    section: Some(member.section().clone()),
                    record: None,
                    guide: member.guide(),
                    section_placement: member.placement(),
                    orientation: member.orientation(),
                    ends: member.ends(),
                };
                let params = serde_json::to_value(params).map_err(|error| error.to_string())?;
                return self
                    .session
                    .dispatch_in(scope, engine::profile_cmds::OBJECT_PROFILE_CREATE_ID, &params)
                    .map(|outcome| outcome.created_id())
                    .map_err(|error| error.to_string());
            }
            // A panel is one command and the holes it carries are its own machining, in the same
            // scope: a click on a file is still one undo entry.
            PlannedKind::Panel {
                outline,
                size,
                thickness,
                holes,
                bands,
                outline_bands,
                machining,
                material,
                decor_direction,
                bend,
            } => {
                let plan = PanelPlan {
                    size: *size,
                    thickness: *thickness,
                    outline: outline.as_ref(),
                    holes,
                    bands,
                    outline_bands,
                    machining,
                    material: material.as_ref(),
                    decor_direction: *decor_direction,
                    banding,
                    bend: *bend,
                };
                return self.create_panel(scope, parent, name, node, plan);
            }
        };
        let outcome = outcome.map_err(|error| error.to_string())?;
        Ok(outcome.created_id())
    }

    /// Creates one board as a panel authored by the file's own thickness, and drills the holes that
    /// go through it.
    ///
    /// The panel is created through the program's own plain board of that thickness (O36), because
    /// `panel.create` names a record, and then `panel.thickness.set` writes the file's exact number
    /// and clears that record in the same edit scope: a board imported from a shop's file is authored
    /// by its thickness and names no catalogue material (D8). A thickness the set does not carry
    /// still lands as the panel's own number, which is what the two commands are for.
    fn create_panel(
        &mut self,
        scope: engine::EditScope,
        parent: model::Id,
        name: String,
        node: &import::plan::Planned,
        plan: PanelPlan<'_>,
    ) -> Result<Option<model::Id>, String> {
        let PanelPlan {
            size,
            thickness,
            outline,
            holes,
            bands,
            outline_bands,
            machining,
            material,
            decor_direction,
            banding,
            bend,
        } = plan;
        // A Basis document names its board, so a catalogue row of that name is the record the panel
        // is built from when it states the same thickness; K3 states none, and there the door is the
        // plain board of the file's thickness (O36, D8).
        let named = material.and_then(|material| self.board_by_name(material));
        let mut board = named.clone();
        if named.as_ref().is_none_or(|board| board.thickness != thickness) {
            board = board.or_else(|| self.board_for(thickness));
        }
        let Some(board) = board else {
            return Err(format!("{name}: the program carries no plain board to cut it from"));
        };
        // The file's own thickness wins over the record's: a board is cut to the number the shop's
        // file measured, and the record names the material rather than the number.
        let written = board.thickness != thickness;
        let params = engine::PanelCreate {
            parent,
            name: name.clone(),
            nominal_size: size,
            material: board.id,
            kind: model::PanelType::Shelf,
            placement: node.placement,
            class: node.class,
            outline: outline.cloned(),
            bevels: Vec::new(),
            trims: model::PanelTrims::ZERO,
            bend,
            edge_band: None,
            finish: None,
        };
        let params = serde_json::to_value(params).map_err(|error| error.to_string())?;
        let outcome = self
            .session
            .dispatch_in(scope, engine::panel_cmds::CREATE_ID, &params)
            .map_err(|error| error.to_string())?;
        let Some(panel) = outcome.created_id() else { return Ok(None) };
        // The file states the board's thickness, not a catalogue record: the panel is authored by
        // that number and names no material (D8). One command writes it and drops the record the
        // create had to name, still inside the import's one edit scope.
        let words = material.map(|material| material.name().to_owned()).unwrap_or_default();
        let request = engine::PanelThicknessSet { panel, thickness, name: if written { words } else { String::new() } };
        let request = serde_json::to_value(request).map_err(|error| error.to_string())?;
        let takes = engine::CommandRegistry::new()
            .get(engine::panel_cmds::THICKNESS_SET_ID)
            .is_some_and(|spec| spec.enabled(&self.session, &request));
        if takes {
            self.session
                .dispatch_in(scope, engine::panel_cmds::THICKNESS_SET_ID, &request)
                .map_err(|error| error.to_string())?;
        } else if written {
            log::warn!(
                "{name}: the file states a {} mm board that no panel may have, so the panel keeps the catalogue board's number",
                thickness.millimetres_f64()
            );
        }
        // A file's texture direction is written by the same panel command the card dispatches: a
        // board imported from a shop's file keeps the grain the shop stated (U185).
        if let Some(direction) = decor_direction {
            let request = engine::NodeDecorDirectionSet { node: panel, direction: Some(direction) };
            let request = serde_json::to_value(request).map_err(|error| error.to_string())?;
            self.session
                .dispatch_in(scope, engine::node_cmds::NODE_DECOR_DIRECTION_SET_ID, &request)
                .map_err(|error| error.to_string())?;
        }
        // Each hole goes through the same guarded door the bands and the machining do: a class that
        // admits no cutout keeps the board whole with a sentence, and the rest of the file still
        // lands. Without the guard the command's own refusal ended the whole import and took back
        // everything it had already made (X154).
        for hole in holes {
            let params = engine::PanelMachiningAdd {
                panel,
                anchor: model::MachiningAnchor::Face { side: model::FaceSide::A },
                params: model::MachiningParams::Cutout(model::Cutout::new(
                    model::CutoutShape::Contour(hole.clone()),
                    model::CutoutDepth::Through,
                )),
            };
            let params = serde_json::to_value(params).map_err(|error| error.to_string())?;
            self.dispatch_imported(scope, engine::panel_cmds::MACHINING_ADD_ID, params, &name)?;
        }
        // The bands the file glued to the board, each on the end its own strip lay against (K11).
        // They are written with their thickness outside the panel's size, because the panel is the
        // blank the file draws and the band is what brings it to the part's finished size.
        for band in bands {
            let Some(material) = self.band_record(banding, thickness, band, &name) else { continue };
            let params = engine::PanelEdgeBandingSet { panel, edge: band.edge.id(), material, included_in_size: false };
            let params = serde_json::to_value(params).map_err(|error| error.to_string())?;
            // A class that admits no edge banding keeps its edge bare with a sentence: the board is
            // the file's, and its own class is what refuses the band, so the import does not die for
            // it and no other board loses its bands (K11). The import is one planned edit (K18) and a
            // refused step ends it, so every operation is asked whether it will be taken *before* it
            // is written — the command's own `enabled`, not a copy of its rule (X154).
            self.dispatch_imported(scope, engine::panel_cmds::EDGE_BANDING_SET_ID, params, &name)?;
        }
        // The bands of a board whose own outline the file stated sit on the ends its `Elem`s name:
        // one of the rectangle's four ends when the board is a plain one, or the segment of the ring
        // a shaped board was built from (I3, I6).
        for band in outline_bands {
            let Some(material) = self.band_named(band, thickness, &name) else { continue };
            let value = match band.edge {
                import::plan::PlannedEdge::End(end) => {
                    let params = engine::PanelEdgeBandingSet { panel, edge: end, material, included_in_size: false };
                    (engine::panel_cmds::EDGE_BANDING_SET_ID, serde_json::to_value(params))
                }
                import::plan::PlannedEdge::Segment(position) => {
                    let Some(segment) = ring_segment_id(position) else {
                        log::warn!("{name}: a band names ring segment {position}");
                        continue;
                    };
                    let params = engine::PanelRingBandingSet { panel, segment, material, included_in_size: false };
                    (engine::panel_cmds::RING_BANDING_SET_ID, serde_json::to_value(params))
                }
            };
            self.dispatch_imported(scope, value.0, value.1.map_err(|error| error.to_string())?, &name)?;
        }
        // The machining the file puts on the board, in the order it states it. Each record was
        // recognised from the file's own geometry (a slot in an end, a channel in a face, a mitre of
        // an end) and each is written only where the program's own command takes it: a class that
        // admits no such operation keeps the board whole with a sentence, and no other operation of
        // the same board is lost for it (I6).
        for machining in machining {
            self.import_machining(scope, panel, machining, &name)?;
        }
        // The panel wears the file's material on its surfaces as well as in its words, so a scene
        // imported from Basis draws the board it was built from.
        if let Some(material) = material
            && let Some(found) = self.material_ref(material)
        {
            self.set_node_material(scope, panel, found, &name)?;
        }
        Ok(Some(panel))
    }

    /// Writes one recognised machining record of an imported board, when its command takes it.
    ///
    /// The end the reader planned becomes the document's own reference — a rectangle's edge, or the
    /// ring's segment id the way a band's does — and the command is asked whether it will take the
    /// record before it is written: the import is one planned edit (K18), so a refused step would
    /// end the whole file, and a class that forbids the operation must leave the board standing
    /// rather than the import dead.
    fn import_machining(
        &mut self,
        scope: engine::EditScope,
        panel: model::Id,
        machining: &import::plan::PlannedMachining,
        name: &str,
    ) -> Result<(), String> {
        use import::plan::PlannedMachining;
        let value = match machining {
            PlannedMachining::EndGroove { edge, width, depth, offset, span } => {
                let Some(edge) = edge_ref(*edge, name) else { return Ok(()) };
                let params = engine::PanelMachiningAdd {
                    panel,
                    anchor: model::MachiningAnchor::edge(edge),
                    params: model::MachiningParams::Groove(model::Groove::new(*width, *depth, *offset, *span)),
                };
                (engine::panel_cmds::MACHINING_ADD_ID, serde_json::to_value(params))
            }
            PlannedMachining::FaceChannel { ring, depth, side } => {
                let params = engine::PanelMachiningAdd {
                    panel,
                    anchor: model::MachiningAnchor::face(*side),
                    params: model::MachiningParams::Cutout(model::Cutout::new(
                        model::CutoutShape::Contour(ring.clone()),
                        model::CutoutDepth::Blind { depth: *depth },
                    )),
                };
                (engine::panel_cmds::MACHINING_ADD_ID, serde_json::to_value(params))
            }
            PlannedMachining::EndBevel { edge, angle } => {
                let Some(source) = edge_ref(*edge, name) else { return Ok(()) };
                let params = engine::PanelBevelSet { panel, source, angle: *angle };
                (engine::panel_cmds::BEVEL_SET_ID, serde_json::to_value(params))
            }
        };
        self.dispatch_imported(scope, value.0, value.1.map_err(|error| error.to_string())?, name)
    }

    /// Dispatches one operation of an imported node when its command takes it.
    ///
    /// Every write an import makes after a node exists goes through here — a hole, a band, the
    /// reader's own machining, a class the file states, the render material a part names — because the
    /// import is one planned edit (K18) and a refused step ends it: a class that admits no cutout
    /// would take back the whole kitchen that had already been drawn (X154). The command's own
    /// `enabled` is the one rule, asked before the write and never copied, and a refusal is counted
    /// for the bar's sentence rather than swallowed.
    fn dispatch_imported(
        &mut self,
        scope: engine::EditScope,
        id: &str,
        params: serde_json::Value,
        name: &str,
    ) -> Result<(), String> {
        let takes = engine::CommandRegistry::new().get(id).is_some_and(|spec| spec.enabled(&self.session, &params));
        if !takes {
            self.import_dropped = self.import_dropped.saturating_add(1);
            log::warn!("{name}: {id} is refused here, so the import leaves that out");
            return Ok(());
        }
        self.session.dispatch_in(scope, id, &params).map_err(|error| error.to_string())?;
        Ok(())
    }

    /// The catalogue band a Basis band wears: the record of its own name, or the narrowest one wide
    /// enough for the board it covers (the same rule K3's own bands fall back to, K11).
    fn band_named(&self, band: &import::plan::PlannedBand, thickness: Length, name: &str) -> Option<model::ItemId> {
        let records: Vec<catalog::BandingView> = self.session.catalogue().bandings().collect();
        if let Some(found) = records.iter().find(|record| record.name.trim() == band.material.name()) {
            return Some(found.id);
        }
        let width = if band.width > Length::ZERO { band.width } else { thickness };
        let fallback = records.iter().filter(|record| record.width >= width).min_by_key(|record| record.width);
        match fallback {
            Some(found) => {
                log::info!(
                    "{name}: the catalogue carries no band named {}, so the {} mm band {} covers its edge",
                    band.material.name(),
                    found.width.millimetres_f64(),
                    found.name
                );
                Some(found.id)
            }
            None => {
                log::warn!(
                    "{name}: the catalogue carries no band wide enough for a {} mm board, so its edge stays bare",
                    thickness.millimetres_f64()
                );
                None
            }
        }
    }

    /// The catalogue board a file's material names, when the directory carries one of that name.
    fn board_by_name(&self, material: &import::plan::Material) -> Option<catalog::BoardView> {
        let wanted = material.name();
        self.session.catalogue().boards().find(|board| board.name.trim() == wanted)
    }

    /// The render material a file's own words name, if the workshop's library carries one.
    ///
    /// The record of the directory answers first — a board states the material it is made of — and
    /// the library's own names answer after it, because a part of a fitting names a finish and not a
    /// catalogue row. A name neither holds is a part drawn in the placeholder tone, and the import
    /// says how many did so rather than inventing a colour (§4.9).
    fn material_ref(&self, material: &import::plan::Material) -> Option<model::MaterialRef> {
        let wanted = material.name();
        if let Some(board) = self.board_by_name(material)
            && let Some(found) = self.session.catalogue().material(board.id)
        {
            return Some(found);
        }
        let library = self.session.materials();
        library
            .records()
            .find(|record| record.name().trim() == wanted)
            .and_then(|record| model::MaterialRef::new(record.id().get()))
    }

    /// Gives one imported node the render material the file's words name.
    fn import_material(
        &mut self,
        scope: engine::EditScope,
        node: model::Id,
        material: &import::plan::Material,
        name: &str,
    ) -> Result<(), String> {
        match self.material_ref(material) {
            Some(found) => self.set_node_material(scope, node, found, name),
            None => {
                log::info!(
                    "the file names the material {} and neither the directory nor the library carries it, so the part keeps the placeholder tone",
                    material.name()
                );
                Ok(())
            }
        }
    }

    /// Writes one node's render material inside an open edit scope.
    fn set_node_material(
        &mut self,
        scope: engine::EditScope,
        node: model::Id,
        material: model::MaterialRef,
        name: &str,
    ) -> Result<(), String> {
        let params = engine::NodeMaterialSet { node, material: Some(material), finish: None };
        let params = serde_json::to_value(params).map_err(|error| error.to_string())?;
        self.dispatch_imported(scope, engine::node_cmds::NODE_MATERIAL_SET_ID, params, name)
    }

    /// The band an imported edge wears: the file's own thickness and width, or the nearest record.
    ///
    /// A K3 strip states its own box, so the two numbers a band is cut by are the file's: the
    /// thinnest side is the thickness and the next is the width across the edge (K21). A catalogue
    /// record is used only when it carries exactly those two numbers (and the workshop's K3 map
    /// names it when one exists); otherwise the program's temporary banding record packs the file's
    /// numbers into a built-in id so the card, the geometry and the order package all read the same
    /// 0.5 mm band instead of a substituted catalogue thickness. A band the file does not size keeps
    /// the old nearest-record rule with the sentence K11 wrote.
    fn band_record(
        &self,
        number: Option<u32>,
        board_thickness: Length,
        band: &import::k3::Band,
        name: &str,
    ) -> Option<model::ItemId> {
        if band.thickness > Length::ZERO && band.width > Length::ZERO {
            if let Some(mapped) = number.and_then(|number| self.k3_banding.get(&number)).copied()
                && let Some(record) = self.session.catalogue().banding(mapped)
                && record.thickness == band.thickness
                && record.width == band.width
            {
                return Some(record.id);
            }
            if let Some(record) = self
                .session
                .catalogue()
                .bandings()
                .find(|record| record.thickness == band.thickness && record.width == band.width)
            {
                return Some(record.id);
            }
            if let Some(id) = catalog::temporary_banding_id(band.thickness, band.width) {
                log::info!(
                    "{name}: the file states a {} x {} mm band that no catalogue record carries, so a temporary record keeps the file's numbers",
                    band.thickness.millimetres_f64(),
                    band.width.millimetres_f64()
                );
                return Some(id);
            }
        }
        if let Some(item) = number.and_then(|number| self.k3_banding.get(&number)) {
            return Some(*item);
        }
        let band = self
            .session
            .catalogue()
            .bandings()
            .filter(|band| band.width >= board_thickness)
            .min_by_key(|band| band.width);
        match band {
            Some(band) => {
                log::info!(
                    "{name}: the file states no band size for material {}, so the {} mm band {} covers its edge",
                    number.map_or_else(|| "unknown".to_owned(), |number| number.to_string()),
                    band.width.millimetres_f64(),
                    band.name
                );
                Some(band.id)
            }
            None => {
                log::warn!(
                    "{name}: the catalogue carries no band wide enough for a {} mm board, so its edge stays bare",
                    board_thickness.millimetres_f64()
                );
                None
            }
        }
    }

    /// The plain board a panel of `thickness` is created through: the exact row, or the nearest one.
    ///
    /// The record is only the door `panel.create` needs; the board the import lands names no
    /// material and carries the file's own number (D8), so a thickness no row carries is a starting
    /// point and not a substitution, and nothing is lost to report.
    fn board_for(&self, thickness: Length) -> Option<catalog::BoardView> {
        let catalogue = self.session.catalogue();
        catalogue.plain_board(thickness).or_else(|| catalogue.nearest_plain_board(thickness))
    }

    /// Stores the class the file states about a node it just created.
    fn import_class(
        &mut self,
        scope: engine::EditScope,
        node: model::Id,
        class: ClassCode,
        name: &str,
    ) -> Result<(), String> {
        let params = engine::NodePropertySet {
            node,
            key: model::SYSTEM_CLASS.to_owned(),
            value: model::PropertyValue::class(class),
        };
        let params = serde_json::to_value(params).map_err(|error| error.to_string())?;
        self.dispatch_imported(scope, engine::node_cmds::NODE_PROPERTY_SET_ID, params, name)
    }

    /// Writes the file's own name beside a node that took a geometry-derived name (I8).
    ///
    /// The property is the recorded alias the node card and the scene data keep, so the shop's word
    /// is not lost when it cannot be the identity: `source.name` is text beside the geometry name.
    fn import_source_name(
        &mut self,
        scope: engine::EditScope,
        node: model::Id,
        source: &str,
        name: &str,
    ) -> Result<(), String> {
        let params = engine::NodePropertySet {
            node,
            key: model::SOURCE_NAME.to_owned(),
            value: model::PropertyValue::text(source),
        };
        let params = serde_json::to_value(params).map_err(|error| error.to_string())?;
        self.dispatch_imported(scope, engine::node_cmds::NODE_PROPERTY_SET_ID, params, name)
    }

    /// Marks the document as saved, which is what a file that holds it means.
    ///
    /// The path does not move: a save a caller asked for goes to the file the scene already came
    /// from, and the dirty marker is the one fact the person's tab row and the close question read.
    pub(crate) fn mark_saved(&mut self) {
        self.session.mark_saved();
        self.settings_saved = self.settings;
    }

    /// The file the scene came from, if it has one.
    pub(crate) fn path(&self) -> Option<&Path> {
        self.file.path()
    }

    /// The name the tab row draws for this scene.
    pub(crate) fn file_name(&self, lang: text::Lang) -> String {
        self.file.file_name(lang)
    }

    /// Whether the document differs from what was last saved.
    pub(crate) fn is_dirty(&self) -> bool {
        self.session.is_dirty() || self.settings != self.settings_saved
    }

    /// The factory numbers the scene was built with (ADR 0240, ADR 0391).
    pub(crate) fn scene_settings(&self) -> project::SceneSettings {
        self.settings
    }

    /// Applies the workspace preview performance mode to every render place and live pane in
    /// this tab without touching the document, its revision or undo history (Y68).
    pub(crate) fn set_render_performance(&mut self, mode: ui::render_page::PerformanceMode) {
        self.render_performance = mode;
        self.render_place.set_performance(mode);
        for place in self.render_panes.values_mut() {
            place.set_performance(mode);
        }
    }

    /// Applies the workspace dust/volume settings to every render place and live pane in this tab
    /// without touching the document, its revision or undo history (Y94).
    pub(crate) fn set_render_volume(&mut self, volume: ui::settings::RenderVolumeSettings) {
        if self.render_volume == volume {
            return;
        }
        self.render_volume = volume.clone();
        volume.apply_to(self.render_place.settings_mut());
        for place in self.render_panes.values_mut() {
            volume.apply_to(place.settings_mut());
        }
    }

    /// The dust/volume settings a render place or live pane changed this frame, if any differs from
    /// the workspace's remembered copy (Y94).
    pub(crate) fn take_render_volume_change(&self) -> Option<ui::settings::RenderVolumeSettings> {
        let current = ui::settings::RenderVolumeSettings::from_page(self.render_place.settings_ref());
        if current != self.render_volume {
            return Some(current);
        }
        for place in self.render_panes.values() {
            let current = ui::settings::RenderVolumeSettings::from_page(place.settings_ref());
            if current != self.render_volume {
                return Some(current);
            }
        }
        None
    }

    /// Replaces the scene's factory numbers, marking the tab dirty and seeding the next panel's
    /// material defaults; no document revision or undo entry moves (ADR 0391).
    pub(crate) fn set_scene_settings(&mut self, settings: project::SceneSettings) {
        if self.settings == settings {
            return;
        }
        self.settings = settings;
        self.session.set_panel_defaults(settings.panel);
    }

    /// How many full scene evaluations this tab has run, for the X158 kitchen probes.
    #[cfg(test)]
    pub(crate) fn refreshes(&self) -> usize {
        self.refreshes
    }

    /// Whether the header's undo button has an entry to take back.
    pub(crate) fn can_undo(&self) -> bool {
        self.session.can_undo()
    }

    /// Whether the header's redo button has an entry to reapply.
    pub(crate) fn can_redo(&self) -> bool {
        self.session.can_redo()
    }

    /// Frees this tab's render target and drops the document.
    ///
    /// The texture is registered on the window's egui renderer and outlives the document that drew
    /// into it, so a workspace that opens and closes scenes has to hand it back; a headless
    /// document has none to give.
    pub(crate) fn release(mut self) {
        self.release_target();
    }

    /// Hands the render target back to the window's renderer, leaving the document alive.
    ///
    /// A closed scene gives it back once; a shot drawn offscreen has to give it back after every
    /// picture, because the window's renderer would otherwise hold one texture per shot (U81).
    pub(crate) fn release_target(&mut self) {
        if let Some(target) = self.target.take() {
            self.render_overlay.release(&target.render_state);
            target.release();
        }
    }

    /// Whether the ribbon of this scene is unfolded.
    pub(crate) fn ribbon_open(&self) -> bool {
        self.editor.ribbon_open()
    }

    /// Folds or unfolds the ribbon of this scene, returning its new state.
    ///
    /// The fold is window chrome rather than scene data, so the shell writes it to the workspace
    /// settings and hands it to every open tab; the document only carries it to its editor.
    pub(crate) fn set_ribbon_open(&mut self, open: bool) -> bool {
        self.editor.set_ribbon_open(open)
    }

    /// The method each tool is pinned to, which is window chrome rather than scene data.
    pub(crate) fn pinned_variants(&self) -> &std::collections::BTreeMap<String, String> {
        self.editor.pinned_variants()
    }

    /// Replaces the pinned methods of this scene's ribbon from the workspace settings.
    pub(crate) fn set_pinned_variants(&mut self, pinned: std::collections::BTreeMap<String, String>) {
        self.editor.set_pinned_variants(pinned);
    }

    /// The selection and creation target the palette's parameter builders read.
    pub(crate) fn palette_context(&self) -> PaletteContext {
        PaletteContext::new(self.editor.selected_nodes().to_vec(), self.editor.creation_target(self.session.project()))
    }

    /// Duplicates `node` into the object-move carry, for the palette's Duplicate entry (X180).
    ///
    /// The palette cannot dispatch this one command through `Session::dispatch`: the copy and the
    /// placement that follows share an edit scope the shell takes on the next frame, exactly as
    /// the node menu's Duplicate row does.
    pub(crate) fn duplicate_for_carry(&mut self, node: Id, lang: Lang) -> Result<(), String> {
        self.editor.apply_node_action(&mut self.session, ui::NodeAction::Duplicate { node }, lang)?;
        self.refresh()
    }

    /// Draws the scene tree's body.
    ///
    /// The tree writes the session's hidden and locked flags directly, so the frame it just changed
    /// is rebuilt here instead of waiting a frame: `refresh` returns at once when neither the
    /// document nor the visible set moved.
    pub(crate) fn show_scene_tree(&mut self, ui: &mut egui::Ui, packages: &[String]) {
        if let Some(menu) = self.editor.show_scene_tree(ui, &mut self.session, packages) {
            self.context_menu.open(menu.subject, menu.position, menu.open_group);
        }
        self.tree_drag_hint = self.editor.tree_drag_hint().map(str::to_owned);
        if let Err(error) = self.refresh() {
            self.last_error = Some(error);
        }
    }

    /// Asks the scene tree to reveal the selected node; `true` when there is a node to reveal (U187).
    ///
    /// The shell calls this from the shortcut and shows the tree panel itself, so a scene with the
    /// panel hidden or folded still has a place to scroll the row into.
    pub(crate) fn find_in_tree(&mut self) -> bool {
        self.editor.find_in_tree(self.session.project())
    }

    /// Draws the inspector's body: the armed tool's parameters first, then the selection's card.
    ///
    /// The tool section draws the same rows the card at the pointer draws, from the same draft, and
    /// the numbers it commits take the same path as the card's (ADR 0119). A carried piece has no
    /// rows there (ADR 0278), so the card under them is read with the placement the drag would write:
    /// the piece's coordinates and angles follow the hand, not the document the carry leaves alone
    /// (U137).
    pub(crate) fn show_card(&mut self, ui: &mut egui::Ui, panel: egui::Rect) {
        self.editor.retain_array(self.session.project());
        let mut tool = self.tool_view(ui::language(ui.ctx()));
        // A drag previews and writes nothing, so the card is handed the placement the release would
        // dispatch — from whichever gizmo is in flight (U137, ADR 0278).
        let live = self.editor.selected_node().and_then(|node| {
            let at = self.translate_gizmo.live_placement(node).or_else(|| self.rotate_gizmo.live_placement(node))?;
            Some((node, at))
        });
        self.sync_view_camera_card();
        // A piece in hand reads its coordinates: while the carry follows the pointer, the panel
        // family shows Placement so the live numbers stay in front of the person moving it.
        if self.translate_gizmo.is_following() && self.editor.panel_card_selected(&self.session) {
            self.editor.set_panel_category(ui::PanelCategory::Placement);
        }
        let reported = self.editor.show_card(ui, &mut self.session, tool.as_mut(), live, panel);
        if let Some(request) = self.editor.take_view_camera_request() {
            self.apply_view_camera_request(request);
            ui.ctx().request_repaint();
        }
        if let Some(request) = self.editor.take_focus_request() {
            let lang = ui::language(ui.ctx());
            self.apply_camera_focus_request(request, lang);
            ui.ctx().request_repaint();
        }
        if let Some(preview) = self.editor.take_dof_preview_request() {
            self.apply_dof_preview_request(preview);
            ui.ctx().request_repaint();
        }
        self.apply_tool_outcome(ui.ctx(), reported);
    }

    /// Draws the inspector panel: the panel card's vertical family strip stays at the left while the
    /// scrolling body takes the rest, and any other card keeps the full scrolling column.
    pub(crate) fn show_inspector(&mut self, ui: &mut egui::Ui, panel: egui::Rect) {
        if self.editor.panel_card_selected(&self.session) {
            let full = ui.available_rect_before_wrap();
            let strip_width = ui::CATEGORY_STRIP_WIDTH;
            let gap = ui.spacing().item_spacing.x;
            let divider = 1.0 + gap * 2.0;
            let content_left = full.left() + strip_width + divider;
            let content =
                egui::Rect::from_min_max(egui::pos2(content_left, full.top()), egui::pos2(full.right(), full.bottom()));
            // The strip is drawn in its own fixed-width column; the body gets the remaining column
            // of exactly one width and scrolls only downward inside it.
            let strip = egui::Rect::from_min_size(full.min, egui::vec2(strip_width, full.height()));
            let mut strip_ui = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("panel_card_strip")
                    .max_rect(strip)
                    .layout(egui::Layout::top_down(egui::Align::Center)),
            );
            strip_ui.set_clip_rect(strip.intersect(strip_ui.clip_rect()));
            self.editor.show_panel_categories(&mut strip_ui, &self.session);
            let line_x = full.left() + strip_width + gap;
            ui.painter().vline(line_x, full.y_range(), egui::Stroke::new(1.0, ui::theme::line(ui)));
            let mut content_ui = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("panel_card_body")
                    .max_rect(content)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            content_ui.set_clip_rect(content.intersect(content_ui.clip_rect()));
            crate::side_panels::scroll_body(&mut content_ui, |ui| self.show_card(ui, panel));
            ui.advance_cursor_after_rect(full);
        } else {
            crate::side_panels::scroll_body(ui, |ui| self.show_card(ui, panel));
        }
    }

    /// Draws the parameter card an inspector button opened, and writes its one command on confirm.
    pub(crate) fn show_operation_card(&mut self, ctx: &egui::Context) {
        // The card floats over the scene, so it is kept inside the scene's own rectangle: below the
        // ribbon band and above the status bar, where a press is a pick and not a bar.
        let scene = self.scene_rect.unwrap_or_else(|| ctx.content_rect());
        self.editor.show_operation_card(ctx, &mut self.session, scene);
    }

    /// The rectangle of the open operation card, which the shell hands to `Chrome`.
    pub(crate) fn operation_card_rect(&self) -> Option<egui::Rect> {
        self.editor.operation_card_rect()
    }

    /// Whether an operation card is up, so the window keeps the keys for it.
    pub(crate) fn operation_card_is_open(&self) -> bool {
        self.editor.operation_card_is_open()
    }

    /// Draws the catalogue material browser over the scene and dispatches its choice (U141).
    pub(crate) fn show_material_picker(&mut self, ctx: &egui::Context) {
        let scene = self.scene_rect.unwrap_or_else(|| ctx.content_rect());
        self.editor.show_material_picker(ctx, &mut self.session, scene);
    }

    /// The rectangle of the open material picker, which the shell hands to `Chrome`.
    pub(crate) fn material_picker_rect(&self) -> Option<egui::Rect> {
        self.editor.material_picker_rect()
    }

    /// Whether the material picker is up, so the window keeps the keys for it.
    pub(crate) fn material_picker_is_open(&self) -> bool {
        self.editor.material_picker_is_open()
    }

    /// Draws the banding picker over the scene and dispatches its choice (U258).
    pub(crate) fn show_banding_picker(&mut self, ctx: &egui::Context) {
        let scene = self.scene_rect.unwrap_or_else(|| ctx.content_rect());
        self.editor.show_banding_picker(ctx, &mut self.session, scene);
    }

    /// The rectangle of the open banding picker, which the shell hands to `Chrome`.
    pub(crate) fn banding_picker_rect(&self) -> Option<egui::Rect> {
        self.editor.banding_picker_rect()
    }

    /// Whether the banding picker is up, so the window keeps the keys for it.
    pub(crate) fn banding_picker_is_open(&self) -> bool {
        self.editor.banding_picker_is_open()
    }

    /// Draws the fastener picker over the scene and puts its choice into the open card's draft (U259).
    pub(crate) fn show_fasten_picker(&mut self, ctx: &egui::Context) {
        let scene = self.scene_rect.unwrap_or_else(|| ctx.content_rect());
        self.editor.show_fasten_picker(ctx, &mut self.session, scene);
    }

    /// The rectangle of the open fastener picker, which the shell hands to `Chrome`.
    pub(crate) fn fasten_picker_rect(&self) -> Option<egui::Rect> {
        self.editor.fasten_picker_rect()
    }

    /// Whether the fastener picker is up, so the window keeps the keys for it.
    pub(crate) fn fasten_picker_is_open(&self) -> bool {
        self.editor.fasten_picker_is_open()
    }

    /// Draws the cutter browser over the scene and dispatches its choice (U260).
    pub(crate) fn show_cutter_picker(&mut self, ctx: &egui::Context) {
        let scene = self.scene_rect.unwrap_or_else(|| ctx.content_rect());
        self.editor.show_cutter_picker(ctx, &mut self.session, scene);
    }

    /// The rectangle of the open cutter browser, which the shell hands to `Chrome`.
    pub(crate) fn cutter_picker_rect(&self) -> Option<egui::Rect> {
        self.editor.cutter_picker_rect()
    }

    /// Whether the cutter browser is up, so the window keeps the keys for it.
    pub(crate) fn cutter_picker_is_open(&self) -> bool {
        self.editor.cutter_picker_is_open()
    }

    /// Whether the tool card drew last frame, for the shot that looks at it.
    #[cfg(test)]
    pub(crate) fn tool_card_is_up(&self) -> bool {
        self.tool_card_rect.is_some()
    }

    /// Takes the transform mode a node menu asked for, for the shell to write.
    ///
    /// The mode belongs to the window and this tab only records the wish, so the shell drains it
    /// once per frame after the tree and the viewport have drawn (U113).
    pub(crate) fn take_mode_request(&mut self) -> Option<TransformMode> {
        self.editor.take_mode_request()
    }

    /// Takes whether a node menu asked to reveal the inspector panel (U253).
    pub(crate) fn take_inspector_reveal(&mut self) -> bool {
        self.editor.take_inspector_reveal()
    }

    /// Takes whether a selection menu asked the shell to delete the selection (U253).
    pub(crate) fn take_delete_selection_request(&mut self) -> bool {
        self.editor.take_delete_selection_request()
    }

    /// The rectangle of the armed tool's card, which the shell hands to `Chrome`.
    pub(crate) const fn tool_card_rect(&self) -> Option<egui::Rect> {
        self.tool_card_rect
    }

    /// Where the two gap plates drew last frame, low end first, for a test that reads the scene.
    #[cfg(test)]
    pub(crate) const fn distance_plate_rects(&self) -> [Option<egui::Rect>; 2] {
        self.distance_plates
    }

    /// The pitch run the row drew last frame, for a test that reads it (X135).
    #[cfg(test)]
    pub(crate) fn pitch_dimension(&self) -> Option<(egui::Pos2, egui::Pos2, String)> {
        self.pitch_dimension.clone()
    }

    /// The two gap rows the gesture's plates read, for a test that types into them (X135).
    #[cfg(test)]
    pub(crate) fn gap_rows(&self) -> Option<Vec<ui::ToolRow>> {
        self.distances.as_ref().map(|measured| measured.rows())
    }

    /// Where the count of a row drew last frame, for a test that reads its place.
    #[cfg(test)]
    pub(crate) const fn count_plate_rect(&self) -> Option<egui::Rect> {
        self.count_plate_rect
    }

    /// The rectangle the running polyline's right-click menu drew last frame, when one is up.
    #[cfg(test)]
    pub(crate) fn draft_menu_rect(&self) -> Option<egui::Rect> {
        self.draft_menu.rect()
    }

    /// Takes back one command and reports a refusal in the status bar.
    pub(crate) fn undo(&mut self) {
        if let Err(error) = self.session.undo() {
            self.last_error = Some(error.to_string());
        }
    }

    /// Reapplies one undone command and reports a refusal in the status bar.
    pub(crate) fn redo(&mut self) {
        if let Err(error) = self.session.redo() {
            self.last_error = Some(error.to_string());
        }
    }

    /// The refusal a destructive palette command gets while the primary selection is locked.
    pub(crate) fn locked_command_refusal(&self, id: &str, lang: Lang) -> Option<String> {
        locked_command_refusal(&self.editor, self.session.project(), id, lang)
    }

    /// The save the header's button and `Ctrl+S` ask for: the current path, or a file-manager pick.
    pub(crate) fn request_save(&mut self, lang: Lang) -> Option<FileAction> {
        self.file.save(lang)
    }

    /// Asks for the pick the Home surface's *Open* entry wants; Home has no File menu of its own.
    pub(crate) fn request_open(&mut self, lang: Lang) -> Option<FileAction> {
        self.file.request_open(lang)
    }

    /// Draws the File menu button.
    pub(crate) fn show_file_menu(&mut self, ui: &mut egui::Ui) -> Option<FileAction> {
        self.file.show(ui)
    }

    /// Re-uploads the frame when the selection or the armed boolean's base moved.
    ///
    /// Selecting is view state, so the revision does not move; the uploaded highlight is the copy
    /// the last frame was built with, and a difference means the drawn outline is stale. An armed
    /// boolean marks its base with its own ink, so arming one is a change to the picture even when
    /// the selection stands still (X99).
    pub(crate) fn sync_selection(&mut self) -> Result<(), String> {
        let base = self.editor.boolean_arm().map(|arm| arm.base());
        match self.editor.selected_nodes() == self.highlighted && base == self.highlighted_base {
            true => Ok(()),
            false => self.upload_scene(),
        }
    }

    /// The nodes the frame last uploaded draws as selected, oldest selection first.
    ///
    /// It is the selection the outline was built from, so a test can tell a highlighted member
    /// from a node that merely left the selection after the upload.
    #[cfg(test)]
    pub(crate) fn highlighted_nodes(&self) -> &[Id] {
        &self.highlighted
    }

    /// The line chains of the frame the last upload built, each with the ink the frame gave it.
    ///
    /// This is the frame's own shape list, so a test reads which ring the picture marks as an armed
    /// boolean's base and which as a picked operand without a GPU (X99).
    #[cfg(test)]
    pub(crate) fn highlighted_chains(&self) -> &[Polyline] {
        &self.selected_chains
    }

    /// The picked drawables' silhouette topology of the frame the last upload built, each with its ink.
    #[cfg(test)]
    pub(crate) fn highlighted_edges(&self) -> &[SelectedEdges] {
        &self.selected_edges
    }

    /// The picked product envelopes of the frame the last upload built, each with its ink.
    #[cfg(test)]
    pub(crate) fn highlighted_envelopes(&self) -> &[SelectedEnvelope] {
        &self.selected_envelopes
    }

    /// The rubber band the last frame drew, or `None` while no drag is live (U103).
    #[cfg(test)]
    pub(crate) fn rubber_band(&self) -> Option<ui::SelectionBand> {
        self.band
    }

    /// The frame the last upload built, so a frame test can ask which shapes the viewport drew.
    #[cfg(test)]
    pub(crate) fn frame(&self) -> &SceneFrame {
        &self.scene
    }

    /// Switches one light node on or off for this session, the way its tree eye does.
    ///
    /// The flag is session view state, never a document edit: a hidden light contributes nothing to
    /// the frame, so the render place can offer the switch beside the picture and the next run uses
    /// it. A failure to rebuild the frame lands on the tab's error line instead of a panic.
    pub(crate) fn set_light_visible(&mut self, id: Id, on: bool) {
        if self.session.project().light(id).is_none() {
            return;
        }
        if self.editor.flags().is_hidden(id) == !on {
            return;
        }
        self.editor.set_hidden(id, !on);
        if let Err(error) = self.refresh() {
            self.last_error = Some(error);
        }
    }

    /// The frame the viewport draws, for a test that needs the scene as data rather than as pixels.
    ///
    /// A surface that draws a picture reads [`Document::render_frame`] instead: the viewport's frame
    /// omits a cutaway branch, while the final render keeps it and marks it (U211).
    #[cfg(test)]
    pub(crate) fn drawn_frame(&self) -> &SceneFrame {
        &self.scene
    }

    /// The frame the final render traces (U211).
    ///
    /// A marked wall omits its branch from the viewport frame; the render keeps every face for
    /// shadows and secondary rays and marks the branch drawables for the camera ray alone. It builds
    /// on the same handles a rebuild does, so a render starts at its own frame.
    /// The document identity of the frame a render traces, which a finished picture compares
    /// against to know whether it is still of the scene in front (Y59).
    pub(crate) fn render_stamp(&self) -> ui::render_page::FrameStamp {
        ui::render_page::FrameStamp {
            revision: self.session.project().revision().get(),
            visibility: self.editor.visibility_revision(),
            product: self.session.active_product().map_or(0, model::Id::get),
            directory: self.session.directory_version(),
            materials: self.session.materials_version(),
            interior: self.session.interior_version(),
        }
    }

    pub(crate) fn render_frame(&mut self) -> Result<Arc<SceneFrame>, String> {
        let key = RenderFrameKey {
            revision: self.session.project().revision(),
            visibility: self.editor.visibility_revision(),
            product: self.session.active_product(),
            directory: self.session.directory_version(),
            materials: self.session.materials_version(),
            interior: self.session.interior_version(),
        };
        if let Some((cached, frame)) = &self.render_cache
            && *cached == key
        {
            return Ok(Arc::clone(frame));
        }
        let previous = self.render_cache.take();
        self.session.resolve_instances();
        let source: &dyn materials::PictureSource = self.session.materials();
        let materials =
            crate::scene_build::FrameMaterials::new(self.session.materials(), Some(source), &mut self.decors);
        let evaluated = crate::scene_build::evaluate_render_with(
            &mut self.cache,
            &mut self.kernel,
            &self.session,
            self.editor.flags(),
            self.session.active_product(),
            materials,
            None,
        )?;
        let mut scene = evaluated.frame;
        self.layout.apply_frame_display(&mut scene);
        self.display.apply(&mut scene);
        scene.camera = self.active_view_camera();
        let frame = Arc::new(scene);
        let (geometry_moved, material_moved, light_moved) = match &previous {
            Some((_, old)) => (
                crate::scene_build::geometry_changed(old, &frame),
                crate::scene_build::material_changed(old, &frame),
                old.lighting != frame.lighting,
            ),
            None => (true, true, true),
        };
        if geometry_moved {
            self.render_revisions.geometry = self.render_revisions.geometry.wrapping_add(1);
        }
        if geometry_moved || material_moved {
            self.render_revisions.material = self.render_revisions.material.wrapping_add(1);
        }
        if light_moved {
            self.render_revisions.light = self.render_revisions.light.wrapping_add(1);
        }
        self.render_cache = Some((key, Arc::clone(&frame)));
        Ok(frame)
    }

    /// Drops the cached render frame when the Render place closes (Y43), so a scene being edited
    /// does not keep a second copy of its geometry until the next render is asked for.
    pub(crate) fn forget_render_frame(&mut self) {
        self.render_cache = None;
    }

    /// The cache revisions for a render ask from `camera` (Y67).
    ///
    /// The frame's own comparison already advanced geometry, material and light; a different
    /// camera advances only the camera revision, which the tracer never uses to invalidate a GPU
    /// resource — it exists so tests can prove a camera turn rebuilds no BVH and uploads nothing.
    pub(crate) fn render_revisions_for(&mut self, camera: Camera) -> r#final::Revisions {
        if self.render_camera != Some(camera) {
            self.render_revisions.camera = self.render_revisions.camera.wrapping_add(1);
            self.render_camera = Some(camera);
        }
        self.render_revisions
    }

    /// Applies the viewport section of the workspace settings to this scene.
    ///
    /// The style default applies to the active view at once and the other views keep theirs; a grid,
    /// edge-list or theme change rebuilds the uploaded frame, while an edge style is frame data the
    /// renderer reads at draw time.
    pub(crate) fn apply_viewport_settings(
        &mut self,
        before: &ViewportSettings,
        settings: &ViewportSettings,
        shell: &Shell,
    ) {
        let previous = self.display;
        self.display = Display::of(settings, shell.colors);
        self.camera_size_mm =
            settings.camera_size_mm.clamp(ui::settings::MIN_CAMERA_SIZE_MM, ui::settings::MAX_CAMERA_SIZE_MM);
        self.layout.set_active_style(settings.style);
        self.layout.apply_frame_display(&mut self.scene);
        self.display.apply(&mut self.scene);
        let geometry_changed = settings.grid != before.grid
            || settings.grid_step_mm != before.grid_step_mm
            || settings.all_edges != before.all_edges
            || self.display.repaints(previous);
        if geometry_changed && let Err(error) = self.upload_scene() {
            self.last_error = Some(error);
        }
    }

    /// Runs the global shortcuts the shell read.
    ///
    /// The keys are read by the shell, because a modal or a focused text field takes them first, but
    /// everything they act on belongs to the active document: one tab's undo never touches another.
    /// The save is returned rather than performed: writing a file is the shell's job, because it
    /// also remembers the path in the workspace settings.
    pub(crate) fn handle_shortcuts(&mut self, shortcuts: Shortcuts, lang: Lang) -> Option<FileAction> {
        if shortcuts.frame || shortcuts.projection || shortcuts.maximize {
            self.clear_overlay_on_view_action();
        }
        let save = if shortcuts.save { self.file.save(lang) } else { None };
        if shortcuts.undo {
            self.undo();
        }
        if shortcuts.redo {
            self.redo();
        }
        if shortcuts.frame {
            // In a camera view the view's own key focuses the surface under the pointer; everywhere
            // else F keeps fitting the active view to the scene (U238).
            let camera = self.layout.active_camera_mode().camera();
            if camera.is_some() && self.view_pointer.is_some() {
                if let Some(camera) = camera {
                    match self.focus_under_cursor(camera, lang) {
                        Ok(true) => self.last_error = None,
                        Ok(false) => self.last_error = Some(Message::FocusNoSurface.text(lang).to_owned()),
                        Err(error) => self.last_error = Some(error),
                    }
                }
            } else {
                self.frame_all();
            }
        }
        if shortcuts.projection {
            self.toggle_view_projection();
        }
        if shortcuts.maximize {
            self.layout.toggle_maximized();
        }
        save
    }

    /// Turns the work-plane grid on or off: the `G` key and the View tab's Snaps group.
    ///
    /// The switch is the workspace's and not a tool's, so the key works with no tool armed and the
    /// value survives a restart: the shell writes the file whenever a kind changes (U116).
    pub(crate) fn toggle_draw_grid(&mut self) {
        self.set_snap_kind(model::SnapKind::Grid, !self.snaps.grid);
    }

    /// Turns every snap kind on or off: the master cell of the View tab's Snaps group.
    ///
    /// A press asks for the opposite of what the cell draws: the set goes on unless every kind is
    /// already on, so a mixed set — one kind switched off by hand — comes back whole in one click
    /// (U116).
    pub(crate) fn set_all_snaps(&mut self, on: bool) {
        if self.snaps.all_on() == on && (on || !self.snaps.any()) {
            return;
        }
        self.snaps.set_all(on);
        self.snaps_changed = true;
    }

    /// Turns one snap kind on or off, and marks the workspace value as unsaved.
    pub(crate) fn set_snap_kind(&mut self, kind: model::SnapKind, on: bool) {
        if self.snaps.enabled(kind) == on {
            return;
        }
        self.snaps.set(kind, on);
        self.snaps_changed = true;
    }

    /// Which snap kinds capture the pointer in this tab.
    pub(crate) const fn snaps(&self) -> model::SnapKinds {
        self.snaps
    }

    /// How a snap reads a corner above the drawing plane in this tab.
    pub(crate) const fn snap_mode(&self) -> model::SnapMode {
        self.snap_mode
    }

    /// Makes every snap answer the other way — 2.5D or 3D — and marks the workspace value unsaved.
    ///
    /// The mode is a reading of the same candidates, not a kind: it is drawn by one cell of the
    /// Snaps group and one row of Settings › View, and it survives a restart like the kinds do
    /// (U119).
    pub(crate) fn toggle_snap_mode(&mut self) {
        self.snap_mode = match self.snap_mode {
            model::SnapMode::Space => model::SnapMode::Foot,
            model::SnapMode::Foot => model::SnapMode::Space,
        };
        self.snaps_changed = true;
    }

    /// Takes the choice the shell must write into the workspace settings, once.
    pub(crate) fn take_snaps_change(&mut self) -> Option<SnapChoice> {
        let changed = core::mem::take(&mut self.snaps_changed);
        changed.then_some(SnapChoice { kinds: self.snaps, mode: self.snap_mode })
    }

    /// Takes whether the cluster changed a workspace gizmo setting this frame (U217).
    pub(crate) fn take_gizmo_change(&mut self) -> bool {
        core::mem::take(&mut self.gizmo_changed)
    }

    /// Installs the workspace's snap choice: a settings section that changed under this tab.
    pub(crate) fn set_snaps(&mut self, choice: SnapChoice) {
        self.snaps = choice.kinds;
        self.snap_mode = choice.mode;
        self.snaps_changed = false;
    }

    /// Installs the workspace's import tolerance: a settings section that changed under this tab.
    pub(crate) fn set_weld(&mut self, weld: units::Length) {
        self.weld = weld;
    }

    /// Installs the workspace's selection ink and outline width: the frame is re-uploaded so a
    /// picked shape's silhouette and tint take the new ink at once (U196).
    pub(crate) fn set_selection(&mut self, selection: SelectionSettings) {
        self.selection = selection;
        if let Err(error) = self.upload_scene() {
            self.last_error = Some(error);
        }
    }

    /// Removes nodes in one `node.delete.many`, so the whole batch is one undo entry.
    ///
    /// The refusal lands in the status bar like every other failure, and a valid batch leaves the
    /// scene to the next frame's rebuild, exactly as the undo the key next to it runs (ADR 0112).
    pub(crate) fn delete_nodes(&mut self, nodes: &[Id]) {
        let request = NodeDeleteMany { nodes: nodes.to_vec(), selector: None };
        let dispatched = serde_json::to_value(request)
            .map_err(|error| format!("could not encode the node batch: {error}"))
            .and_then(|params| self.session.dispatch(NODE_DELETE_MANY_ID, &params).map_err(|error| error.to_string()));
        if let Err(error) = dispatched {
            self.last_error = Some(error);
        }
    }

    /// The projection the active view is drawing with, for the status bar's readout.
    pub(crate) fn projection(&self) -> Projection {
        self.camera().projection()
    }

    /// The camera the last drawn frame looked through: the active view's effective camera (U184).
    pub(crate) fn camera(&self) -> Camera {
        self.scene.camera
    }

    /// The active view's effective camera in the document (U184).
    fn active_view_camera(&self) -> Camera {
        self.layout.active_effective_camera(self.session.project())
    }

    /// The camera a leaf draws with, falling back to the frame's camera when the leaf is gone (U184).
    fn leaf_camera(&self, leaf: LeafId) -> Camera {
        self.layout.leaf(leaf).map(|leaf| leaf.effective_camera(self.session.project())).unwrap_or(self.scene.camera)
    }

    /// The camera a leaf draws with, letting an authored camera whose placement the active drag
    /// previews move the view through it live instead of waiting for the placement command to land
    /// on release (U213).
    fn leaf_camera_with_preview(&self, leaf: LeafId, previewed: &[(Id, Placement)]) -> Camera {
        let base = self.leaf_camera(leaf);
        let Some(leaf) = self.layout.leaf(leaf) else { return base };
        let Some(id) = leaf.camera_mode().camera() else { return base };
        let Some((_, placement)) = previewed.iter().find(|(node, _)| *node == id) else {
            return base;
        };
        crate::scene_build::camera_at(self.session.project(), id, *placement).unwrap_or(base)
    }

    /// The camera whose aim marker a view offers (U236, U242, X173).
    ///
    /// A view looking through a visible authored camera always offers that camera's U235 overlay
    /// (X173); a free view offers the first selected visible camera (U242). Without a selected
    /// camera in a free view, a hidden camera or the active render camera with no selection, there
    /// is no marker.
    fn focus_target(&self, look_through: Option<Id>) -> Option<focus_gizmo::FocusTarget> {
        let project = self.session.project();
        let visible = |id: Id| project.camera(id).is_some() && !self.editor.flags().hides(project, id);
        if let Some(id) = look_through.filter(|id| visible(*id)) {
            return Some(focus_gizmo::FocusTarget { camera: id, look_through: true });
        }
        let camera = self.editor.selected_nodes().iter().copied().find(|id| visible(*id))?;
        Some(focus_gizmo::FocusTarget { camera, look_through: false })
    }

    /// Whether the focus marker of `target` is shown and editable: a look-through camera always,
    /// a free-view camera only while it is selected (X173, U242).
    fn focus_marker_visible(&self, target: Option<focus_gizmo::FocusTarget>) -> bool {
        target.is_some_and(|target| target.look_through || self.editor.selected_nodes().contains(&target.camera))
    }

    /// Whether navigation may move `leaf`: a pinned view ignores it (U184).
    fn navigation_allowed(&self, leaf: LeafId) -> bool {
        self.layout.leaf(leaf).is_some_and(|leaf| !leaf.camera_mode().is_pinned())
    }

    /// The cutaway nodes omitted for the active view's present eye (U184).
    fn cutaway_omitted_now(&self) -> Vec<Id> {
        let eye = self.active_view_camera().eye();
        cutaway_omitted(self.session.project(), &self.cutaway_nodes, eye)
    }

    /// Tells the camera card which view camera mode the active leaf holds (U184).
    fn sync_view_camera_card(&mut self) {
        match self.layout.active_camera_mode() {
            CameraMode::Free => self.editor.set_view_camera(None, false),
            CameraMode::Authored(id) => self.editor.set_view_camera(Some(id), false),
            CameraMode::Pinned(id) => self.editor.set_view_camera(Some(id), true),
        }
        self.editor.set_focus_pick(self.focus_pick);
        self.editor.set_dof_preview(self.layout.active_dof_preview(), true);
    }

    /// Applies the viewport camera card's depth-of-field preview switch to the active leaf (U240).
    ///
    /// View state only: no revision, no undo entry. A request arriving when the card's camera is
    /// not the active leaf's perspective look-through camera is ignored, exactly as the row's
    /// disabled state promises.
    pub(crate) fn apply_dof_preview_request(&mut self, preview: bool) {
        let Some(leaf) = self.layout.leaf(self.layout.active()) else {
            return;
        };
        let Some(camera_id) = leaf.camera_mode().camera() else {
            return;
        };
        if !self.editor.selected_nodes().contains(&camera_id) {
            return;
        }
        let perspective = self
            .session
            .project()
            .camera(camera_id)
            .is_some_and(|camera| matches!(camera.projection(), model::CameraProjection::Perspective { .. }));
        if !perspective {
            return;
        }
        self.layout.set_active_dof_preview(preview);
    }

    /// Applies an auto-focus or pick request from the camera card (U227).
    pub(crate) fn apply_camera_focus_request(&mut self, request: CameraFocusRequest, lang: Lang) {
        match request {
            CameraFocusRequest::Pick { camera } => {
                if self.session.project().camera(camera).is_none() {
                    return;
                }
                self.focus_pick = if self.focus_pick == Some(camera) { None } else { Some(camera) };
            }
            CameraFocusRequest::Auto { camera } => {
                if let Err(error) = self.auto_focus(camera, lang) {
                    self.last_error = Some(error);
                } else {
                    self.last_error = None;
                }
            }
            CameraFocusRequest::Cursor { camera } => {
                if self.session.project().camera(camera).is_none() {
                    return;
                }
                match self.focus_under_cursor(camera, lang) {
                    Ok(true) => self.last_error = None,
                    Ok(false) => self.last_error = Some(Message::FocusNoSurface.text(lang).to_owned()),
                    Err(error) => self.last_error = Some(error),
                }
            }
        }
    }

    /// Focuses `camera` on the solid surface under the pointer last seen in the active view (U238).
    ///
    /// Reuses `pick_focus_in_view` and the stored `camera.lens.set` command, so the pick is one undo
    /// entry. A miss returns `false` and writes nothing; a hit also leaves the selected camera's
    /// ring at that screen point when the view looks through it.
    pub(crate) fn focus_under_cursor(&mut self, camera: Id, lang: Lang) -> Result<bool, String> {
        let Some((rect, pointer)) = self.view_pointer else {
            return Ok(false);
        };
        let hit = self.pick_focus_in_view(camera, rect, pointer, lang)?;
        if hit && self.layout.active_camera_mode().camera() == Some(camera) {
            self.focus_gizmo.set_pick(camera, pointer);
        }
        Ok(hit)
    }

    /// Aims one camera at a world target through `camera.aim.set`, keeping its eye fixed.
    fn write_camera_aim(
        &mut self,
        camera: Id,
        target: [Length; 3],
        scope: Option<engine::EditScope>,
    ) -> Result<(), String> {
        let params = serde_json::to_value(engine::CameraAimSet { camera, target })
            .map_err(|error| format!("could not encode the camera aim: {error}"))?;
        let outcome = match scope {
            Some(scope) => self.session.dispatch_in(scope, CAMERA_AIM_SET_ID, &params),
            None => self.session.dispatch(CAMERA_AIM_SET_ID, &params),
        };
        outcome.map(|_| ()).map_err(|error| error.to_string())
    }

    /// Writes one camera's focus distance through `camera.lens.set`, keeping its other lens fields.
    fn write_camera_focus(
        &mut self,
        camera: Id,
        focus: Length,
        scope: Option<engine::EditScope>,
        lang: Lang,
    ) -> Result<(), String> {
        let lens =
            self.session.project().camera(camera).ok_or_else(|| Message::FocusNoSurface.text(lang).to_owned())?.lens();
        let next = focus_gizmo::lens_with_focus(lens, focus).ok_or_else(|| Message::LensRange.text(lang).to_owned())?;
        let params = serde_json::to_value(CameraLensSet { camera, lens: next })
            .map_err(|error| format!("could not encode the camera lens: {error}"))?;
        let outcome = match scope {
            Some(scope) => self.session.dispatch_in(scope, CAMERA_LENS_SET_ID, &params),
            None => self.session.dispatch(CAMERA_LENS_SET_ID, &params),
        };
        outcome.map(|_| ()).map_err(|error| error.to_string())
    }

    /// Focuses the camera on the nearest solid surface along its aim ray (U227).
    pub(crate) fn auto_focus(&mut self, camera: Id, lang: Lang) -> Result<(), String> {
        let scene_camera = crate::scene_build::camera_by_id(self.session.project(), camera)
            .ok_or_else(|| Message::FocusNoSurface.text(lang).to_owned())?;
        let focus = focus_gizmo::nearest_focus(scene_camera, &self.scene)
            .ok_or_else(|| Message::FocusNoSurface.text(lang).to_owned())?;
        self.write_camera_focus(camera, focus, None, lang)?;
        self.focus_gizmo.reset_pick();
        Ok(())
    }

    /// Picks the focus depth from the solid surface under `pointer` through the view ray.
    ///
    /// Returns `true` when a surface was hit and the focus was written; a miss answers `false`
    /// without touching the document, so the caller keeps the pick armed and prints the sentence.
    pub(crate) fn pick_focus_in_view(
        &mut self,
        camera: Id,
        rect: egui::Rect,
        pointer: egui::Pos2,
        lang: Lang,
    ) -> Result<bool, String> {
        let scene_camera = crate::scene_build::camera_by_id(self.session.project(), camera)
            .ok_or_else(|| Message::FocusNoSurface.text(lang).to_owned())?;
        let ray = gizmo_math::ray_to(pointer, rect, self.scene.camera);
        let Some(focus) = focus_gizmo::focus_from_ray_hit(scene_camera, ray, &self.scene) else {
            return Ok(false);
        };
        self.write_camera_focus(camera, focus, None, lang)?;
        Ok(true)
    }

    /// Applies a view-camera request from the camera card to the active leaf (U184).
    ///
    /// View state only: no document revision, no undo entry.
    pub(crate) fn apply_view_camera_request(&mut self, request: ViewCameraRequest) {
        self.clear_overlay_on_view_action();
        let active = self.layout.active();
        let mode = match request {
            ViewCameraRequest::Free => CameraMode::Free,
            ViewCameraRequest::LookFrom { camera, pinned } => {
                if self.session.project().camera(camera).is_none() {
                    return;
                }
                if pinned { CameraMode::Pinned(camera) } else { CameraMode::Authored(camera) }
            }
        };
        if let Some(leaf) = self.layout.leaf_mut(active) {
            leaf.set_camera_mode(mode);
        }
        self.focus_gizmo.reset_pick();
        self.scene.camera = self.active_view_camera();
    }

    /// Zooms the active view by `factor`, the way the wheel does: above one moves out.
    ///
    /// A shot composes its picture through the same view state a gesture writes, so the model can
    /// be put under the floating panels, which is where the translucency check looks for it (U81).
    #[cfg(test)]
    pub(crate) fn zoom_active_view(&mut self, factor: f64) {
        self.clear_overlay_on_view_action();
        let active = self.layout.active();
        if let Some(leaf) = self.layout.leaf_mut(active) {
            leaf.zoom_about(factor, None);
        }
        self.scene.camera = self.active_view_camera();
    }

    /// The selected body's contact planes whose origin a body hides from the active camera (U216).
    ///
    /// The viewport depth-tests the drawn planes, so this is the same answer the eye gets, named in
    /// the status bar: a ray from the camera eye to the plane's origin meets a solid surface before
    /// the plane's own depth. It reads the last uploaded frame and writes nothing.
    pub(crate) fn occluded_contact_planes(&self, lang: ui::Lang) -> Vec<String> {
        if !self.editor.contact_highlight() {
            return Vec::new();
        }
        let Some(node) = self.editor.selected_node() else { return Vec::new() };
        let project = self.session.project();
        let Some(planes) = project.contact_planes(node) else { return Vec::new() };
        let Some(world) = project.world_placement(node) else { return Vec::new() };
        let eye = self.scene.camera.eye();
        let mut hidden = Vec::new();
        for plane in planes.planes() {
            let origin = world.transform_point(plane.origin_mm());
            let offset = origin - eye;
            let distance = offset.length();
            if !distance.is_finite() || distance <= 1.0 {
                continue;
            }
            let Some(ray) = scene::Ray::new(eye, offset) else { continue };
            let Some(hit) = self.scene.solid_hit_distance(ray) else { continue };
            if hit + 0.5 < distance {
                hidden.push(ui::Message::ContactPlaneLabel.with(lang, [&plane.id().get().to_string()]));
            }
        }
        hidden
    }

    /// The scene rectangle the last drawn frame gave the split views, or `None` before the first
    /// frame.
    ///
    /// It is the part of the viewport below the floating ribbon band; the side panels float over it
    /// and never narrow it (U72). The shell reads it to clip the work crosshair, and a frame drawn
    /// with no window reports the same rectangle, so the frame tests assert the geometry the window
    /// really uses (U78).
    pub(crate) fn scene_rect(&self) -> Option<egui::Rect> {
        self.scene_rect
    }

    /// This tab's split views: their cameras, presets and the tree that lays them out.
    #[cfg(test)]
    pub(crate) fn layout(&self) -> &Layout {
        &self.layout
    }

    /// Clears the stale error and notices when a new action starts (U224).
    ///
    /// The status bar reports one state at a time: when the person presses a pointer button or a
    /// key, the result of the previous action is no longer what the bar should say. A failure of
    /// this action lands in the same fields later in the frame, so it is never hidden.
    pub(crate) fn begin_action(&mut self) {
        self.last_error = None;
        self.fit_notice = None;
        self.import_notice = None;
        self.render_copied = false;
    }

    /// The sentence a view that moved under no hand still owes the bar, if it owes one.
    pub(crate) fn fit_sentence(&self) -> Option<Message> {
        self.fit_notice.map(|notice| notice.message)
    }

    /// What the last import made, while the bar still owes the sentence.
    pub(crate) fn import_sentence(&self) -> Option<text::Counted> {
        self.import_notice.map(|notice| notice.landed)
    }

    /// What the last import stated and did not carry, when it stated anything.
    pub(crate) fn import_not_carried(&self) -> Option<text::Counted> {
        self.import_notice.and_then(|notice| notice.not_carried)
    }

    /// The world bounds of the latest evaluation, for a test that checks what a fit framed.
    #[cfg(test)]
    pub(crate) fn scene_bounds(&self) -> Bounds {
        self.scene_bounds
    }

    /// Whether the status bar should say «Перестроение…» on this frame.
    ///
    /// The shell asks before it syncs, so the frame that announces a heavy rebuild is the one that
    /// paints the message and the last good geometry, and the work runs on the frame after it. A
    /// cheap rebuild is never announced: it costs less than a frame and the message would be noise.
    pub(crate) fn busy(&self, viewport: &ViewportSettings, colors: SceneColors) -> bool {
        self.rebuild.busy(self.rebuild_pending(viewport, colors))
    }

    /// Whether the next [`Document::sync_scene`] will evaluate the scene.
    fn rebuild_pending(&self, viewport: &ViewportSettings, colors: SceneColors) -> bool {
        Display::of(viewport, colors).colors != self.display.colors
            || self.camera_size_mm.to_bits() != self.scene_camera_size_mm.to_bits()
            || self.session.project().revision() != self.scene_revision
            || self.editor.visibility_revision() != self.scene_visibility
            || self.session.preview_version() != self.scene_preview
            || self.session.active_product() != self.scene_product
            || self.session.directory_version() != self.scene_directory
            || self.session.materials_version() != self.scene_materials
            || self.session.interior_version() != self.scene_interior
            || self.cutaway_omitted_now() != self.scene_cutaway_omitted
            || self.layout.active_camera_mode().camera() != self.scene_look_through
    }

    /// Installs a newer snapshot of the workshop's directory in this tab's session.
    ///
    /// The tab keeps nothing else: its frame is re-derived on the next [`Document::sync_scene`],
    /// because the session's directory version moved, and its cached meshes are keyed by the
    /// thicknesses they were built from, so only the panels of a changed board are rebuilt. The
    /// selection, the tools and the undo history are the document's, which a directory never
    /// touches (ADR 0148, `docs/domain/nomenclature.md` §13).
    pub(crate) fn set_catalogue(&mut self, directory: Arc<catalog::Catalogue>) {
        self.session.set_catalogue(directory);
    }

    /// Installs a newer snapshot of the workspace's interior asset library in this tab's session.
    pub(crate) fn set_interior(&mut self, library: Arc<catalog::InteriorLibrary>) {
        self.session.set_interior(library);
    }

    /// The workshop's directory snapshot this tab shares.
    pub(crate) fn catalogue_shared(&self) -> Arc<catalog::Catalogue> {
        self.session.catalogue_shared()
    }

    /// The workspace's interior asset library snapshot this tab shares.
    pub(crate) fn interior_shared(&self) -> Arc<catalog::InteriorLibrary> {
        self.session.interior_shared()
    }
    /// Installs a newer snapshot of the workshop's prototype library in this tab's session.
    pub(crate) fn set_prototypes(&mut self, library: Arc<catalog::PrototypeLibrary>) {
        self.session.set_prototypes(library);
    }
    /// Instantiates a prototype through the command registry and refreshes the scene (Q3).
    pub(crate) fn instantiate_prototype(&mut self, params: &serde_json::Value) -> Result<(), String> {
        let outcome =
            self.session.dispatch(engine::PROTOTYPE_INSTANTIATE_ID, params).map_err(|error| error.to_string())?;
        if let Some(id) = outcome.created_id() {
            self.editor.select_node(Some(id));
        }
        self.refresh()
    }
    /// Builds a skill card through the command registry and refreshes the scene (J12).
    pub(crate) fn build_skill_card(&mut self, params: &serde_json::Value) -> Result<(), String> {
        let outcome = self.session.dispatch(engine::SKILL_CARD_BUILD_ID, params).map_err(|error| error.to_string())?;
        if let Some(id) = outcome.created_id() {
            self.editor.select_node(Some(id));
        }
        self.refresh()
    }

    /// Takes the interior asset request the scene tree asked for, leaving none behind (N45).
    pub(crate) fn take_asset_request(&mut self) -> Option<ui::AssetAction> {
        self.editor.take_asset_request()
    }

    /// Saves the current selection as one origin-zero asset in the workspace library (N45).
    pub(crate) fn save_selection_as_asset(
        &mut self,
        name: &str,
        folder: &str,
        store: &catalog::InteriorStore,
    ) -> Result<model::ItemId, String> {
        let ids = self.editor.selected_nodes().to_vec();
        let (library, id) = crate::interior_assets::save_selection(self.session.project(), &ids, name, folder, store)?;
        self.session.set_interior(Arc::new(library));
        Ok(id)
    }

    /// Promotes an asset to a nomenclature item, reloads the catalogue snapshot and relinks the
    /// scene's instances of the asset in one undo entry (N45).
    pub(crate) fn promote_asset(
        &mut self,
        request: catalog::PromoteRequest,
        store: &catalog::InteriorStore,
        catalogue_root: &Path,
    ) -> Result<catalog::Promoted, String> {
        let promoted =
            crate::interior_assets::promote(store, catalogue_root, self.session.interior(), request.clone())?;
        let catalogue = crate::interior_assets::reload_catalogue(catalogue_root)?;
        self.set_catalogue(catalogue);
        self.session.set_interior(Arc::new(promoted.library.clone()));
        let placed = self
            .session
            .project()
            .node_entries()
            .iter()
            .any(|entry| self.session.project().instance(entry.id).is_some_and(|i| i.item() == request.asset));
        if placed {
            let params = engine::CatalogueRelink { from: request.asset, to: promoted.item };
            let value = serde_json::to_value(&params).map_err(|error| error.to_string())?;
            self.session.dispatch(engine::CATALOGUE_RELINK_ID, &value).map_err(|error| error.to_string())?;
        }
        Ok(promoted)
    }

    /// Installs a newer snapshot of the workshop's render material library in this tab's session.
    ///
    /// The tab keeps nothing else: the frame is re-derived on the next [`Document::sync_scene`]
    /// because the session's library version moved, and a replaced decor picture is read again
    /// there. The document, its revision, the selection and the undo history are untouched, because
    /// a material is not the document (`AGENTS.md` §4.2).
    pub(crate) fn set_materials(&mut self, library: Arc<materials::Catalog>) {
        self.session.set_materials(library);
    }

    /// Takes the window's display state and rebuilds the frame when the document moved.
    ///
    /// The shell calls this once per frame for the active tab: the display switches belong to the
    /// window, the geometry to the tab, and a scene that did not move costs nothing. A scene whose
    /// last rebuild overran [`SLOW_REBUILD`] waits one frame here, so the busy state the shell just
    /// painted is on screen while the work runs; `ctx` asks for that frame.
    pub(crate) fn sync_scene(
        &mut self,
        ctx: &egui::Context,
        viewport: &ViewportSettings,
        colors: SceneColors,
    ) -> Result<(), String> {
        self.age_fit_notice(ctx);
        // A view nobody has framed follows the scene, on this frame rather than on the rebuild
        // alone: the fit that has to happen is the one the person is about to see, and the hand may
        // have let go of its tool since the last rebuild (X119).
        self.fit_left_behind();
        let previous = self.display;
        self.display = Display::of(viewport, colors);
        if self.display.repaints(previous) {
            // A theme switch or a display strength touches only the frame's own colours and inks, so
            // the uploaded frame is repainted without evaluating a single node: the document revision
            // does not move (X8, U64). The line buffers are keyed by those colours, so the upload
            // rebuilds the grid and the outlines and keeps every face and mesh it already has.
            self.display.apply(&mut self.scene);
            return self.upload_scene();
        }
        let pending = self.rebuild_pending(viewport, colors);
        if self.rebuild.defer(pending) {
            ctx.request_repaint();
            return Ok(());
        }
        self.refresh()
    }

    /// Fits every view a person has not framed while the model is outside it.
    ///
    /// The camera of a tab is fitted once, when it opens, and an empty scene has no bounds to fit:
    /// the view starts 1.2 m from the document's corner, so a wardrobe built afterwards is drawn
    /// from its base corner and the orbit turns about a point that is not the model. A view nobody
    /// has navigated therefore follows the scene — it is fitted again on the first frame that finds
    /// the model outside its frame — and the bar says so, so a camera that moved with no hand on it
    /// never reads as one that moves by itself (X119). *Frame all*, an orbit, a pan, a zoom, a look
    /// or a roll claims the view for the person, and from then on it is left alone.
    ///
    /// The fit waits while a gesture or an armed tool is reading the scene: a camera that moved under
    /// a pointer that is placing a point, pulling a height or carrying a piece would land the next
    /// click somewhere else than the screen showed (X119). The wait is not a loss — the next frame
    /// after the hand lets go fits the view on the same bounds.
    fn fit_left_behind(&mut self) {
        if self.scene_in_hand() || !self.layout.follows_the_scene() {
            return;
        }
        let Some(corners) = self.scene_bounds.corners() else {
            // An empty scene has nothing to frame, and no centre to orbit about either.
            return;
        };
        let Ok(fit) = home_camera(self.scene_bounds) else {
            return;
        };
        if self.layout.fit_left_behind(fit, &corners, self.scene_rect) == 0 {
            return;
        }
        self.fit_notice = Some(FitNotice { since: Instant::now(), message: Message::StatusFitted });
        self.scene.camera = self.active_view_camera();
    }

    /// Whether a gesture or an armed tool is reading the scene right now.
    ///
    /// The automatic fit and this question meet at one rule: the picture may not move under a hand
    /// that is working in it. Every state that owns the pointer is named here once — the editor's
    /// drafts and arms, the gizmos that drag, the piece in hand and the session's preview — so a new
    /// tool adds itself to this list in the same change (X119).
    fn scene_in_hand(&self) -> bool {
        let editor = &self.editor;
        editor.drawing().is_some()
            || editor.contour_edit().is_some()
            || editor.box_draft().is_some()
            || editor.sweep_arm().is_some()
            || editor.loft_arm().is_some()
            || editor.fill_arm().is_some()
            || editor.measure().is_some()
            || editor.void_armed()
            || editor.area_pull().is_some()
            || editor.boolean_arm().is_some()
            || editor.mesh_edit().is_some()
            || self.preview().is_some()
            || self.extrude_gizmo.is_dragging()
            || self.box_grips.is_dragging()
            || self.contour_gizmo.is_dragging()
            || self.focus_gizmo.is_dragging()
            || self.gizmo.is_dragging()
            || self.layout.dragging_axis().is_some()
    }

    /// Drops the fit's sentence once it is old enough that the bar owes it to nobody.
    ///
    /// The bar is drawn every frame, so the notice needs no repaint of its own to disappear — but a
    /// window that idles would keep it on screen, so the frame after the expiry is asked for here.
    fn age_fit_notice(&mut self, ctx: &egui::Context) {
        if let Some(notice) = self.fit_notice {
            let elapsed = notice.since.elapsed();
            if elapsed >= FIT_NOTICE {
                self.fit_notice = None;
            } else {
                ctx.request_repaint_after(FIT_NOTICE - elapsed);
            }
        }
        if let Some(notice) = self.import_notice {
            let elapsed = notice.since.elapsed();
            if elapsed >= IMPORT_NOTICE {
                self.import_notice = None;
            } else {
                ctx.request_repaint_after(IMPORT_NOTICE - elapsed);
            }
        }
    }

    /// Re-evaluates the scene when the document revision, the visibility or the preview moved.
    ///
    /// Every operation that changes the document ends here, so a new frame is uploaded before the
    /// viewport draws again: the evaluated geometry, this tab's per-view styles and the window's
    /// display state are composed into one frame. The evaluation is timed, so the next rebuild of a
    /// scene that takes longer than a frame is announced before it runs (M71).
    fn refresh(&mut self) -> Result<(), String> {
        self.editor.retain_array(self.session.project());
        let revision = self.session.project().revision();
        let visibility = self.editor.visibility_revision();
        let preview = self.session.preview_version();
        let product = self.session.active_product();
        let directory = self.session.directory_version();
        let materials = self.session.materials_version();
        let interior = self.session.interior_version();
        if revision == self.scene_revision
            && self.camera_size_mm.to_bits() == self.scene_camera_size_mm.to_bits()
            && visibility == self.scene_visibility
            && preview == self.scene_preview
            && product == self.scene_product
            && directory == self.scene_directory
            && materials == self.scene_materials
            && interior == self.scene_interior
            && self.cutaway_omitted_now() == self.scene_cutaway_omitted
            && self.layout.active_camera_mode().camera() == self.scene_look_through
        {
            return Ok(());
        }
        #[cfg(test)]
        {
            self.refreshes = self.refreshes.saturating_add(1);
        }
        // A delete or an undo can take a flag with it; pruning before the rebuild keeps a stale
        // hidden or locked id out of the frame the user is about to see.
        self.editor.retain_flags(self.session.project());
        let visibility = self.editor.visibility_revision();
        let started = Instant::now();
        // A moved library drops the pictures this tab decoded, so a scan a shop replaced reaches
        // the frame under a new id (Y8), and every drawable is painted from its node's material.
        self.decors.follow(materials);
        // The resolve is the session's: a new instance, a moved one or a reloaded directory is one
        // comparison here and a walk only when something moved (O13).
        self.session.resolve_instances();
        self.layout.forget_missing_cameras(self.session.project());
        let view_eye = self.active_view_camera().eye();
        let look_through = self.layout.active_camera_mode().camera();
        let source: &dyn materials::PictureSource = self.session.materials();
        let materials_source =
            crate::scene_build::FrameMaterials::new(self.session.materials(), Some(source), &mut self.decors);
        let evaluated = crate::scene_build::evaluate_view_with(
            &mut self.cache,
            &mut self.kernel,
            &self.session,
            self.editor.flags(),
            product,
            view_eye,
            look_through,
            materials_source,
            Some(self.camera_size_mm),
        )?;
        self.scene_bounds = evaluated.bounds;
        self.level_bounds = evaluated.levels;
        self.note_scene_failures(evaluated.failures);
        self.cutaway_nodes = cutaway_nodes(self.session.project());
        self.scene_cutaway_omitted = cutaway_omitted(self.session.project(), &self.cutaway_nodes, view_eye);
        let mut scene = evaluated.frame;
        self.layout.apply_frame_display(&mut scene);
        self.display.apply(&mut scene);
        scene.camera = self.active_view_camera();
        self.scene = scene;
        // The drillings are not a body and the frame carries none of them, so their picture is built
        // here with everything else a rebuild derives: a bore's cylinder is the answer the panels'
        // own holes are derived from (ADR 0272).
        self.drilling_shapes = crate::drilling_paint::shapes_of(&self.session, self.editor.flags());
        self.scene_revision = revision;
        self.scene_camera_size_mm = self.camera_size_mm;
        self.scene_visibility = visibility;
        self.scene_preview = preview;
        self.scene_product = product;
        self.scene_directory = directory;
        self.scene_materials = materials;
        self.scene_interior = interior;
        self.scene_look_through = look_through;
        let uploaded = self.upload_scene();
        let elapsed = started.elapsed();
        self.rebuild.record(elapsed);
        self.osd.record_rebuild(elapsed);
        uploaded
    }

    /// Records the nodes this rebuild could not build and tells the armed boolean about its own.
    ///
    /// An armed boolean whose preview the kernel could not turn into a solid is not a result: the
    /// arm drops its ✓ and keeps the sentence, so Enter refuses instead of storing a step that
    /// leaves the body undrawable. The arm, the preview and the command ask the document's own
    /// rule; this is the one part of the answer only the shell can see, because only the shell
    /// owns the kernel (W1).
    fn note_scene_failures(&mut self, failures: Vec<crate::scene_build::SceneFailure>) {
        let message = failures.first().map(|failure| failure.message.clone());
        match &message {
            Some(message) => self.last_error = Some(message.clone()),
            // The scene builds again: the sentence the bar showed for the missing body goes with
            // it, unless something else has replaced it in the meantime.
            None if self.last_error == self.scene_error => self.last_error = None,
            None => {}
        }
        self.scene_error = message;
        if let Some(arm) = self.editor.boolean_arm() {
            let base = arm.base();
            if let Some(failure) = failures.iter().find(|failure| failure.id == base) {
                self.editor.refuse_boolean(failure.message.clone());
            }
        }
        if let Some(profile) = self.editor.sweep_arm().and_then(ui::SweepArm::profile)
            && let Some(failure) = failures.iter().find(|failure| failure.id == profile)
        {
            self.editor.refuse_sweep(failure.message.clone());
        }
        if let Some(node) = self.editor.loft_arm().and_then(ui::LoftArm::preview_node)
            && let Some(failure) = failures.iter().find(|failure| failure.id == node)
        {
            self.editor.refuse_loft(failure.message.clone());
        }
        self.scene_failures = failures;
    }

    pub(crate) fn upload_scene(&mut self) -> Result<(), String> {
        let selection = self.editor.selected_nodes();
        let open_product = self.session.active_product();
        let mut geometry = Vec::new();
        for node in self.session.project().top_most_nodes(selection) {
            // An open frame is picked by its edges and reads as selected alone: its parts are picked
            // and highlighted in their own right, never tinted along with the frame (X162). A closed
            // product still selects everything below it as one object.
            if open_product == Some(node) {
                continue;
            }
            // A camera and a light draw as line chains, not solids, so geometry_ids_under leaves
            // them out; the selection still marks their chains (U232, X188).
            if self.session.project().camera(node).is_some() {
                geometry.push(node);
            }
            geometry.extend(self.session.project().light_ids_under(node).unwrap_or_default());
            geometry.extend(self.session.project().geometry_ids_under(node).unwrap_or_default());
        }
        // The base is marked whether or not it is still selected: a click on the tool replaces the
        // selection, and the frame the result is born in must stay readable (X99).
        let base = self.editor.boolean_arm().map(|arm| arm.base());
        // One copy of the frame carries every overlay of the upload: the shell clones the whole
        // scene once and applies the picks and the drag preview in place, rather than cloning it once
        // per effect on every pointer move (K22).
        let mut frame = self.scene.clone();
        frame.selection_color = self.selection.ink();
        frame.apply_picks(&geometry, base);
        // The picked frames are product nodes, not bodies: their ids are the selection's, not the
        // geometry's expanded under a container (X162).
        frame.apply_envelope_picks(selection);
        match self.preview() {
            Some(Preview::Translation { drawables, delta }) => frame.apply_world_translation(drawables, delta),
            Some(Preview::Rotation { drawables, pivot, rotation }) => {
                frame.apply_world_rotation(drawables, pivot, rotation);
            }
            Some(Preview::Rigid { drawables, from, to }) => {
                frame.apply_world_placement(drawables, from, to);
            }
            None => {}
        }
        let frame = match self.vertex_gizmo.preview() {
            Some(preview) => preview_vertex_mesh(frame, self.session.project(), preview)?,
            None => frame,
        };
        // Keep the chains of the frame that is about to be uploaded, after every preview, so the
        // screen-space outline is drawn where the renderer draws the path. The base is one of them
        // even when it left the selection, because it is still an operand (X99).
        self.selected_chains = frame
            .polylines()
            .iter()
            .filter(|chain| base == Some(chain.id) || geometry.contains(&chain.id))
            .cloned()
            .collect();
        // The drawables the picks marked carry the ink of their role in the frame, so the same
        // marker names them and the silhouette topology the shell projects. A preview re-upload
        // keeps the topology of an unchanged mesh and only gives it the drag's new transform.
        let previous_edges = std::mem::take(&mut self.selected_edges);
        for drawable in frame.drawables() {
            let Some(color) = drawable.outline_color else {
                continue;
            };
            let Some(form_edges) = drawable.edges.as_ref() else {
                continue;
            };
            let (mesh, form_edges, edges) = match previous_edges
                .iter()
                .find(|old| Arc::ptr_eq(&old.mesh, &drawable.mesh) && Arc::ptr_eq(&old.form_edges, form_edges))
            {
                Some(old) => (Arc::clone(&old.mesh), Arc::clone(&old.form_edges), Arc::clone(&old.edges)),
                None => {
                    let edges: Arc<[OutlineEdge]> = outline_topology(&drawable.mesh, form_edges).into();
                    (Arc::clone(&drawable.mesh), Arc::clone(form_edges), edges)
                }
            };
            self.selected_edges.push(SelectedEdges {
                mesh,
                form_edges,
                edges,
                world_transform: drawable.world_transform,
                color,
            });
        }
        // A picked envelope whose lines the frame draws takes the screen-space outline too, so an
        // open frame picked by its edges reads as selected without any part of it being tinted.
        self.selected_envelopes.clear();
        for envelope in frame.product_envelopes() {
            let Some(color) = envelope.color else {
                continue;
            };
            if !envelope.state.draws() {
                continue;
            }
            let lines = envelope_lines(&envelope.outline, &envelope.corners, envelope.height);
            if lines.is_empty() {
                continue;
            }
            self.selected_envelopes.push(SelectedEnvelope { lines, world_transform: envelope.world_transform, color });
        }
        let started = Instant::now();
        if let Some(target) = self.target.as_mut() {
            target.upload(&frame)?;
        }
        self.osd.record_upload(started.elapsed());
        self.highlighted.clear();
        self.highlighted.extend_from_slice(selection);
        self.highlighted_base = base;
        self.uploaded_preview = self.preview_key();
        Ok(())
    }

    /// The scene change the active gizmo is previewing.
    fn preview(&self) -> Option<Preview<'_>> {
        if self.editor.contour_edit().is_some() || self.editor.mesh_edit().is_some() {
            return None;
        }
        // Only the armed gizmo is ever updated, so at most one of them holds a drag; asking both
        // means the frame follows the drag that is actually live even if the mode changed under it.
        self.translate_gizmo.preview().or_else(|| self.rotate_gizmo.preview())
    }

    /// The preview currently shown by the renderer.
    ///
    /// A contour edit paints its working copy as an overlay; the document solid is not rebuilt until
    /// the single command that applies the draft.
    fn preview_key(&self) -> Option<PreviewKey> {
        if self.editor.contour_edit().is_some() {
            return None;
        }
        if self.editor.mesh_edit().is_some() {
            return self.vertex_gizmo.preview_key();
        }
        self.translate_gizmo.preview_key().or_else(|| self.rotate_gizmo.preview_key())
    }

    /// Applies the live contour draft as one command and rebuilds the scene.
    pub(crate) fn apply_contour_edit(&mut self) -> Result<(), String> {
        self.editor.apply_contour_edit(&mut self.session)?;
        self.contour_gizmo.reset();
        self.refresh()
    }

    /// Runs what the contour gizmo asked for this frame.
    ///
    /// The gizmo owns the pointer but not the document, so a plate's number and a dropped move
    /// come back here: a number is applied to the working copy, and a drop is the same one command
    /// Enter runs (ADR 0129).
    fn apply_contour_action(&mut self, ctx: &egui::Context, action: contour_gizmo::GizmoAction) {
        use contour_gizmo::{GizmoAction, NumericAction};
        match action {
            GizmoAction::Idle => {}
            GizmoAction::Changed => ctx.request_repaint(),
            GizmoAction::Abandon => {
                if self.contour_gizmo.abandon_latch(&mut self.editor) {
                    ctx.request_repaint();
                }
            }
            GizmoAction::Drop => {
                // The plates may have locked a number on the frame the drop arrives, so the point
                // they name is applied before the working copy is written.
                if let Some((grip, point, motion)) = self.contour_gizmo.latched_move() {
                    let _ = self.editor.contour_edit_drag_grip(grip, point, motion);
                }
                if let Err(error) = self.drop_contour_move() {
                    self.last_error = Some(error);
                }
            }
            GizmoAction::Numeric(NumericAction::Apply(grip, value) | NumericAction::Restore(grip, value)) => {
                match self.editor.contour_edit_set_grip_value(grip, value) {
                    Ok(()) => ctx.request_repaint(),
                    Err(error) => self.last_error = Some(error.to_string()),
                }
            }
            GizmoAction::Numeric(NumericAction::ApplyAlong(grip, value, motion)) => {
                let result = if let (ContourGrip::Corner(_), CornerMove::Along(segment), GripValue::Length(length)) =
                    (grip, motion, value)
                {
                    self.editor.contour_edit_along_length(grip, segment, length)
                } else {
                    self.editor.contour_edit_set_grip_value(grip, value)
                };
                match result {
                    Ok(()) => ctx.request_repaint(),
                    Err(error) => self.last_error = Some(error.to_string()),
                }
            }
        }
    }

    /// Writes a latched corner move as one command and keeps reshaping the same contour.
    ///
    /// The drop is a command, so the mode restarts from what the document now stores: the next
    /// corner is latched against the new shape, and the undo history holds one entry per drop.
    fn drop_contour_move(&mut self) -> Result<(), String> {
        let Some(target) = self.editor.contour_edit().map(ui::ContourEdit::target) else {
            return Ok(());
        };
        self.apply_contour_edit()?;
        self.editor.start_contour_edit(self.session.project(), target);
        Ok(())
    }

    /// Leaves contour editing and throws the working copy away.
    pub(crate) fn cancel_contour_edit(&mut self) {
        self.editor.end_contour_edit();
        self.contour_gizmo.reset();
    }

    /// Leaves a drawing tool and throws the draft away.
    pub(crate) fn cancel_drawing(&mut self) {
        self.editor.cancel_drawing();
        self.draw_gizmo.reset();
        self.draft_menu.close();
    }

    /// Leaves the by-points tool and throws its points away.
    ///
    /// The draft never reached the document, so Escape costs no undo entry and leaves no node and no
    /// revision behind (U126).
    pub(crate) fn cancel_points(&mut self) {
        self.editor.cancel_points();
        self.points_gizmo.reset();
    }

    /// Commits the points as one board and ends the tool.
    ///
    /// One `panel.create` carries the ring or the rectangle and the class, so the click chain is one
    /// undo entry; a refusal leaves the points live and reports the sentence (U126).
    pub(crate) fn commit_points(&mut self, lang: Lang) -> Result<(), String> {
        self.editor.commit_points(&mut self.session, lang)?;
        self.points_gizmo.reset();
        self.highlighted.clear();
        self.highlighted_base = None;
        self.refresh()
    }

    /// Leaves the drill and throws its two points and its bores away.
    ///
    /// The draft never reached the document, so Escape costs no undo entry and leaves no node and no
    /// revision behind (K10, ADR 0272).
    pub(crate) fn cancel_drilling(&mut self) {
        self.editor.cancel_drilling();
        self.drilling_gizmo.reset();
    }

    /// Commits the two clicks as one segment and ends the tool.
    ///
    /// One `drilling.create` carries the mouth, the axis and both bores, so the click pair is one undo
    /// entry; a refusal — an axis in the air, a bore deeper than the material — keeps the mouth and the
    /// card's numbers and re-opens the axis, so the maker's next click names the direction again
    /// instead of finding a finished draft no click can change (K10).
    pub(crate) fn commit_drilling(&mut self, lang: Lang) -> Result<(), String> {
        if let Err(error) = self.editor.commit_drilling(&mut self.session, lang) {
            self.editor.drilling_reopen();
            return Err(error);
        }
        self.drilling_gizmo.reset();
        self.highlighted.clear();
        self.highlighted_base = None;
        self.refresh()
    }

    /// Runs what a drawing click, the keyboard or a plate asked for.
    ///
    /// A fixed tool is done on its last point and a polyline is closed through its first point: both
    /// finish the drawing the way a CAD tool does, but only a close commits through the shared close
    /// path (ADR 0052). A cancel has already dropped the draft in the editor, so only the shell's
    /// pointer state is left. Returns whether the tool ended.
    fn apply_draw_action(&mut self, ctx: &egui::Context, action: DrawAction) -> bool {
        let lang = ui::language(ctx);
        match action {
            DrawAction::Point => {
                ctx.request_repaint();
                if !self.editor.drawing().is_some_and(DrawDraft::is_finished) {
                    return false;
                }
                if let Err(error) = self.commit_drawing(lang) {
                    self.last_error = Some(error);
                }
                true
            }
            DrawAction::Close => {
                ctx.request_repaint();
                if let Err(error) = self.close_draft(lang) {
                    self.last_error = Some(error);
                }
                true
            }
            DrawAction::Cancel => {
                self.cancel_drawing();
                true
            }
            DrawAction::Nothing => false,
        }
    }

    /// Commits the live drawing on the work plane and ends the tool.
    ///
    /// The plane is the one the draft started on, so a commit does not depend on where the camera
    /// has orbited since. A refused path leaves the draft live and reports why. A body cell's profile
    /// is not finished here: the shell starts the height pull on the path it just committed, in the
    /// same edit scope, so the box or cylinder is built on Z by the one gesture (ADR 0138).
    pub(crate) fn commit_drawing(&mut self, lang: Lang) -> Result<(), String> {
        if self.product_draft_running() {
            return self.start_frame_pull(lang);
        }
        let placement = self.drawing_placement()?;
        let drawn = self.editor.commit_drawing(&mut self.session, placement, lang)?;
        let profile = (drawn.intent == ui::DrawIntent::Body)
            .then_some(drawn)
            .and_then(|drawn| Some((drawn.object, drawn.scope?)));
        // A cone is drawn by its base and finished by its pull: the node is already in the document,
        // sharp, at the ribbon's height, and the pull chooses both numbers in the scope of that
        // create (ADR 0141).
        let cone = matches!(drawn.intent, ui::DrawIntent::Primitive(model::PrimitiveKind::Cone))
            .then_some(drawn)
            .and_then(|drawn| Some((drawn.object, drawn.scope?)));
        self.end_drawing()?;
        if let Some((object, scope)) = profile {
            // The ring is in the document and the height pull grows its body from it; the preview
            // shows the body at the typed height before the pointer moves (ADR 0138).
            self.extrude_gizmo.start_profile(object, scope, self.editor.extrude_height());
            if let Err(error) = self.preview_extrude(object, self.editor.extrude_height(), None) {
                self.last_error = Some(error);
            }
        } else if let Some((object, scope)) = cone {
            let height = self.editor.extrude_height();
            self.extrude_gizmo.start_cone(object, scope, height);
            if let Err(error) = self.preview_extrude(object, height, Some(Length::ZERO)) {
                self.last_error = Some(error);
            }
        }
        Ok(())
    }

    /// Closes the running ring and commits it in one step.
    ///
    /// The only close path: a click on the first draft point and the ribbon's *Close* both end here,
    /// so no surface can close a ring and forget to commit it (ADR 0052, U115).
    /// The ring is closed before the commit and reopened if the document refuses it, so a refusal
    /// leaves the shape the user drew editable instead of a finished draft that cannot be changed.
    pub(crate) fn close_draft(&mut self, lang: Lang) -> Result<(), String> {
        if self.product_draft_running() {
            return self.start_frame_pull(lang);
        }
        let placement = self.drawing_placement()?;
        self.editor.close_and_commit_drawing(&mut self.session, placement, lang)?;
        self.end_drawing()
    }

    /// Whether the running drawing is a product frame's base rather than a path or a body.
    ///
    /// A frame's base is finished by its height pull, not by a command of its own (ADR 0101, ADR 0159),
    /// so the shell hands it to the frame draft instead of committing a node. Both of the frame's
    /// drawn methods end here: the rectangle the box cell draws and the free outline.
    fn product_draft_running(&self) -> bool {
        matches!(self.editor.drawing_intent(), ui::DrawIntent::Product | ui::DrawIntent::ProductBox)
    }

    /// Closes the frame's base and hands it to the height pull.
    ///
    /// The figure becomes the frame draft's base, so the pull, its preview and its one
    /// `product.create` are the drawn frame's own; nothing is written until that pull is accepted
    /// (ADR 0101, ADR 0159).
    fn start_frame_pull(&mut self, lang: Lang) -> Result<(), String> {
        self.editor.start_product_pull(lang)?;
        self.end_drawing()
    }

    /// The placement of the work plane the live draft draws on.
    fn drawing_placement(&self) -> Result<Placement, String> {
        self.draw_gizmo
            .plane(self.scene.camera)
            .placement()
            .ok_or_else(|| "the work plane has no usable placement".to_owned())
    }

    /// Drops the pointer state a finished drawing leaves behind and rebuilds the scene.
    pub(crate) fn end_drawing(&mut self) -> Result<(), String> {
        self.draw_gizmo.reset();
        self.highlighted.clear();
        self.highlighted_base = None;
        self.refresh()
    }

    /// Re-uploads the scene when the drag preview moved to a new position.
    ///
    /// A finished or cancelled drag also lands here with no preview, which restores the base
    /// upload. The key comparison keeps a still pointer from rebuilding the geometry every frame.
    /// A light drag moves no drawable, so it only updates the lighting uniform and the glyphs;
    /// uploading the unchanged geometry again would cost a full vertex pass per frame. A camera's
    /// wireframe is a polyline chain and moves through the drawables list (U212).
    fn sync_preview(&mut self) -> Result<(), String> {
        if self.preview_key() == self.uploaded_preview {
            return Ok(());
        }
        if let Some(preview) = self.preview()
            && preview.drawables().is_empty()
        {
            self.uploaded_preview = self.preview_key();
            return Ok(());
        }
        self.upload_scene()
    }

    /// World placements the active drag previews for cameras and lights.
    ///
    /// A camera or a light has no drawable, so the scene frame cannot carry its preview. This list
    /// lets the icon layer and the lighting follow the pointer in the same frame as the axis
    /// handles instead of waiting for the command that lands on release.
    fn previewed_scene_placements(&self) -> Vec<(Id, Placement)> {
        preview_nodes(self.session.project(), self.editor.selected_nodes(), self.preview())
    }

    /// The vertices the active sub-object selection moves.
    ///
    /// Vertex mode is the stored list; face mode is the union of every selected polygon, so the
    /// gizmo, the preview and the dispatched command all see one deduplicated set.
    fn mesh_selection_vertices(&self, object: Id) -> Vec<u32> {
        let Some(edit) = self.editor.mesh_edit() else {
            return Vec::new();
        };
        let Some(mesh) = self.session.project().object(object).and_then(|object| object.geometry().as_mesh()) else {
            return Vec::new();
        };
        edit.selected_vertices(mesh)
    }

    /// Applies one event from the pull arrow.
    ///
    /// A drag only previews the height: the overlay shows the body the pull would produce and the
    /// document is not written. A click finishes the pull, and finishing is the one command.
    fn apply_extrude_event(&mut self, event: ExtrudeEvent, lang: text::Lang) -> Result<(), String> {
        match event {
            ExtrudeEvent::Preview { object, height, top } => self.preview_extrude(object, height, top),
            ExtrudeEvent::Finish { object, height, top } => self.finish_extrude(object, height, top, lang),
        }
    }

    /// Enter or the ✓ of a pull: a cone's first step advances to its top-radius step, and every
    /// other pull (or a cone already on its top radius) commits once (ADR 0141).
    fn advance_or_finish_extrude(
        &mut self,
        object: Id,
        height: Length,
        top: Option<Length>,
        lang: text::Lang,
    ) -> Result<(), String> {
        if self.extrude_gizmo.advance_cone_step() {
            self.preview_extrude(object, height, top)
        } else {
            self.finish_extrude(object, height, top, lang)
        }
    }

    /// Shows the pull's height as a session preview, without writing the document.
    ///
    /// The preview is the body itself at that height, evaluated from the same parameters the ✓
    /// would store, so the user sees the solid and not a stand-in for it. It moves no revision and
    /// leaves no undo entry (M71).
    pub(crate) fn preview_extrude(&mut self, object: Id, height: Length, top: Option<Length>) -> Result<(), String> {
        // The pull's own numbers are what its fields show, so a number typed into the card is
        // adopted here: the next frame draws the field and the arrow at the value just committed
        // instead of snapping back to the dragged one.
        self.extrude_gizmo.set_height(height);
        self.extrude_gizmo.set_top(top);
        let geometry = previewed_body(self.session.project(), object, height, top)?;
        self.session.set_preview_geometry(object, geometry);
        self.refresh()
    }

    /// Writes the pull's height once and drops the preview.
    ///
    /// A body already in the document takes the height alone. A profile the body cells drew has none:
    /// the ✓ is the command that builds its body from the ring the pull grew, and it joins the edit
    /// scope the profile was created in so the whole gesture is one undo entry (ADR 0138).
    ///
    /// Idempotent by construction: after the first call the pull is gone, so a second ✓ — a double
    /// click, a key and a button in one frame — has no object to write and dispatches nothing.
    pub(crate) fn finish_extrude(
        &mut self,
        object: Id,
        height: Length,
        top: Option<Length>,
        lang: text::Lang,
    ) -> Result<(), String> {
        if self.extrude_gizmo.is_growing() {
            let scope = self.extrude_gizmo.scope();
            self.editor.extrude_in(scope, &mut self.session, object, height, lang)?;
        } else if let Some(top) = top {
            // A cone's ✓ writes both of its numbers into the scope the create opened, so the base
            // and the taper are one entry and the ✓ applies once (ADR 0141).
            let scope = self.extrude_gizmo.scope();
            let primitive = cone_at(self.session.project(), object, height, top)?;
            self.editor.replace_primitive_in(scope, &mut self.session, object, primitive)?;
        } else if extrude_writes(self.extrude_gizmo.committed(), height) {
            // The height joins the scope the pull's body was created in, so a body born from an area
            // is one undo entry with the height it reaches (G4, ADR 0138).
            let scope = self.extrude_gizmo.scope();
            self.editor.set_extrude_height_in(scope, &mut self.session, object, height)?;
        }
        self.session.end_edit();
        self.extrude_gizmo.cancel();
        self.session.clear_preview();
        self.refresh()
    }

    /// Drops the pull and its preview, leaving the body at the height the document holds.
    ///
    /// This is the ✕ and the Escape of the command bar: for a body nothing was written, so restoring
    /// the pre-command state is dropping the overlay and evaluating the document again. For a profile
    /// the gesture did write the ring, so the pull's edit scope is rolled back and the profile goes
    /// with it — a cancelled create leaves no trace (ADR 0138).
    pub(crate) fn cancel_extrude(&mut self) {
        if !self.extrude_gizmo.is_active() {
            return;
        }
        if let Some(scope) = self.extrude_gizmo.scope() {
            // The gesture created the profile it was pulling, so rolling the scope back leaves no
            // node for the selection to name.
            self.session.cancel_edit(scope);
            self.editor.select_node(None);
        }
        self.extrude_gizmo.cancel();
        self.session.clear_preview();
        if let Err(error) = self.refresh() {
            self.last_error = Some(error);
        }
    }

    /// The single frame the grips act on: the selection, when it is exactly one product frame,
    /// which owns the three lengths the grips move (ADR 0101).
    fn grip_target(&self) -> Option<Id> {
        let selected = self.editor.selected_nodes();
        let [only] = selected else {
            return None;
        };
        offers_grips(self.session.project(), *only, self.session.active_product()).then_some(*only)
    }

    /// The scene object under `pointer` in `rect`, timed for the on-screen display.
    ///
    /// Every pick of the whole scene goes through here — a click, a right click and the press that
    /// arms the rubber band — so the block reports what one pick of this scene costs instead of
    /// what one call site happened to measure (U106).
    fn pick_scene(&mut self, rect: egui::Rect, pointer: egui::Pos2) -> Option<Id> {
        let started = Instant::now();
        let hit = mesh_pick::pick_scene(rect, &self.scene, pointer);
        self.osd.record_pick(started.elapsed());
        hit
    }

    /// The shape under `pointer`, timed like [`Document::pick_scene`].
    fn pick_surface(&mut self, rect: egui::Rect, pointer: egui::Pos2) -> Option<Id> {
        let started = Instant::now();
        let hit = mesh_pick::pick_surface(rect, &self.scene, pointer);
        self.osd.record_pick(started.elapsed());
        hit
    }

    /// The node an overlay glyph under `pointer` names: a light or a drilling's line.
    ///
    /// An authored camera is a solid scene object now, so the mesh ray picks it like any other body;
    /// only lights and drilling lines have no body and are hit through their picture: a glyph
    /// within its own radius and a drilling's line within the polyline's, whichever is nearer the
    /// hand (U131).
    fn pick_overlay(&self, rect: egui::Rect, pointer: egui::Pos2, previewed: &[(Id, Placement)]) -> Option<Id> {
        scene_gizmo::pick(self.scene.camera, rect, self.session.project(), pointer, previewed, self.editor.flags())
            .or_else(|| crate::drilling_paint::pick(&self.drilling_shapes, &self.scene, rect, pointer))
    }

    /// Assigns `material` to the node the viewport click named, answering for the material window (U229).
    ///
    /// Only a panel or a mesh object wears a render material (the `node.material.set` contract); a
    /// catalogue instance and the other node kinds answer their own sentence, and a miss or a
    /// vanished record writes nothing.
    fn assign_material_to_pick(
        &mut self,
        hit: Option<Id>,
        material: materials::MaterialId,
        lang: Lang,
    ) -> crate::MaterialPickOutcome {
        let Some(node) = hit else {
            return crate::MaterialPickOutcome::Refused(Message::MaterialAssignNoNode.text(lang).to_owned());
        };
        if self.session.project().node(node).is_none() {
            return crate::MaterialPickOutcome::Refused(Message::MaterialAssignNoNode.text(lang).to_owned());
        }
        if self.session.project().instance(node).is_some() {
            return crate::MaterialPickOutcome::Refused(Message::MaterialAssignInstance.text(lang).to_owned());
        }
        if self.session.project().panel(node).is_none() && self.session.project().object(node).is_none() {
            return crate::MaterialPickOutcome::Refused(Message::MaterialAssignUnsupported.text(lang).to_owned());
        }
        let Some(reference) = model::MaterialRef::new(material.get()) else {
            return crate::MaterialPickOutcome::Refused(Message::MaterialAssignMissing.text(lang).to_owned());
        };
        if self.session.materials().get(material).is_none() {
            return crate::MaterialPickOutcome::Refused(Message::MaterialAssignMissing.text(lang).to_owned());
        }
        let params = match serde_json::to_value(NodeMaterialSet { node, material: Some(reference), finish: None }) {
            Ok(params) => params,
            Err(error) => {
                return crate::MaterialPickOutcome::Refused(format!(
                    "could not encode the material assignment: {error}"
                ));
            }
        };
        match self.session.dispatch(NODE_MATERIAL_SET_ID, &params) {
            Ok(_) => {
                self.editor.select_node(Some(node));
                if let Err(error) = self.refresh() {
                    self.last_error = Some(error);
                }
                crate::MaterialPickOutcome::Assigned { node, material }
            }
            Err(error) => crate::MaterialPickOutcome::Refused(error.to_string()),
        }
    }

    /// Whether `pointer` rests on empty space: no scene glyph, no shape and no product envelope.
    ///
    /// A rubber band starts only there, and the two picks it asks are the expensive ones, so this
    /// is the one question the press pays for and the block measures.
    fn over_empty_space(&mut self, rect: egui::Rect, pointer: egui::Pos2, previewed: &[(Id, Placement)]) -> bool {
        let glyph = self.pick_overlay(rect, pointer, previewed);
        glyph.is_none() && self.pick_surface(rect, pointer).is_none()
    }

    /// Reads one frame of the rubber band: the press that arms it, the pointer that draws it and
    /// the release that selects with it (U103).
    ///
    /// `starts` is the caller's verdict on this frame's press — the scene is under it, nothing else
    /// is — so the band never begins on an object, a handle or a tool. The band lives between the
    /// press and the release: a press that never travels is a click, which the viewport handles on
    /// its own, and only a release egui calls the end of a drag selects. Escape is not needed and
    /// does nothing: a band writes only on its release, so there is nothing to take back.
    fn update_band(&mut self, ui: &mut egui::Ui, response: &egui::Response, rect: egui::Rect, starts: bool) {
        let pressed = ui.input(|input| input.pointer.primary_pressed());
        if pressed {
            self.band = match (starts, response.interact_pointer_pos()) {
                (true, Some(pointer)) if rect.is_positive() => Some(ui::SelectionBand::new(pointer, pointer)),
                _ => None,
            };
            return;
        }
        let Some(band) = self.band else {
            return;
        };
        // The pointer keeps drawing the band after it leaves the view: the rectangle is clamped to
        // the view it was drawn in when it is painted, not while it is dragged.
        let pointer = response.interact_pointer_pos().or_else(|| ui.input(|input| input.pointer.latest_pos()));
        let band = match pointer {
            Some(pointer) => band.with_to(pointer),
            None => band,
        };
        self.band = Some(band);
        if ui.input(|input| input.pointer.primary_down()) {
            return;
        }
        self.band = None;
        if !response.drag_stopped_by(egui::PointerButton::Primary) {
            // A click after all: the viewport's own click handling is the whole gesture, so an
            // empty-space click still clears the selection and a press on nothing writes nothing.
            return;
        }
        let pick = Pick::from_modifiers(&ui.input(|input| input.modifiers));
        let view = ui::BandView { scene: &self.scene, camera: self.scene.camera, viewport: rect };
        self.editor.select_band(&self.session, view, band, pick);
        if let Err(error) = self.upload_scene() {
            self.last_error = Some(error);
        }
        ui.ctx().request_repaint();
    }

    /// Reads one frame of the frame's height pull: the number the pointer pulls and the click that
    /// accepts it.
    ///
    /// The base is already drawn — the sketch fixed it — so this reads the pointer along the plane's
    /// normal, which makes the height a number of millimetres rather than a screen distance, and the
    /// click, the gesture's Enter or the field's own Enter is the one command the gesture writes
    /// (ADR 0101).
    fn update_box(&mut self, ui: &mut egui::Ui, response: &egui::Response, rect: egui::Rect) {
        let plane = WorkPlane::from_camera(self.scene.camera);
        let Some(draft) = self.editor.box_draft().cloned() else {
            return;
        };
        let pointer = response.hover_pos().or_else(|| response.interact_pointer_pos());
        // A focused field owns its number: while the maker types the height into the card, the
        // pointer may not overwrite it, and leaving the field hands the height back to the
        // hand (ADR 0119).
        if !ui.ctx().text_edit_focused()
            && let Some(pointer) = pointer
            && let Some(height) = box_gizmo::pulled_height(self.scene.camera, rect, plane, draft.base_corner(), pointer)
            && let Err(error) = self.editor.pull_box_height(height)
        {
            self.last_error = Some(error.to_string());
        }
        if box_gizmo::update_box(ui, response)
            && let Err(error) = self.finish_box(ui::language(ui.ctx()))
        {
            self.last_error = Some(error);
        }
    }

    /// Commits the sweep the preview shows and selects the created body (F3, ADR 0358).
    pub(crate) fn finish_sweep(&mut self, lang: text::Lang) -> Result<(), String> {
        self.editor.commit_sweep(&mut self.session, lang).map(|_| ())
    }

    /// Drops the sweep arm and the preview it drew; nothing was written, so no undo entry is spent.
    pub(crate) fn cancel_sweep(&mut self) {
        self.editor.cancel_sweep(&mut self.session);
    }

    /// Commits the loft the preview shows and selects the created body (F2, ADR 0360).
    pub(crate) fn finish_loft(&mut self, lang: text::Lang) -> Result<(), String> {
        self.editor.commit_loft(&mut self.session, lang).map(|_| ())
    }

    /// Drops the loft arm and the preview it drew; nothing was written, so no undo entry is spent.
    pub(crate) fn cancel_loft(&mut self) {
        self.editor.cancel_loft(&mut self.session);
    }

    /// Reads one frame of the box grips and writes the sides they reach.
    ///
    /// One press mints the edit scope and every move writes through it, so a whole drag is one undo
    /// entry; the release ends the gesture and writes nothing more (ADR 0092).
    fn update_box_grips(&mut self, ui: &mut egui::Ui, response: &egui::Response, rect: egui::Rect) {
        let Some(object) = self.grip_target() else {
            return;
        };
        let update = self.box_grips.update(
            ui,
            rect,
            self.scene.camera,
            self.session.project(),
            Some(object),
            response.hover_pos(),
        );
        match update {
            GripUpdate::Press(grip) => {
                let scope = self.session.edit_scope();
                self.box_grips.begin(object, grip, scope);
            }
            GripUpdate::Edit(edit) => {
                let Some(scope) = self.box_grips.scope() else {
                    return;
                };
                match box_gizmo::apply_grip_edit(&mut self.session, edit, scope) {
                    Ok(()) => {
                        if let Err(error) = self.refresh() {
                            self.last_error = Some(error);
                        }
                    }
                    Err(error) => self.last_error = Some(error),
                }
            }
            GripUpdate::Idle => {}
        }
    }

    /// Commits the box the pull shows; idempotent, because the committed gesture leaves no draft.
    ///
    /// `lang` names the frame a drawn product frame becomes, as the card's create does.
    pub(crate) fn finish_box(&mut self, lang: text::Lang) -> Result<(), String> {
        let plane = WorkPlane::from_camera(self.scene.camera);
        box_gizmo::commit_box(&mut self.session, &mut self.editor, plane, lang)?;
        self.refresh()
    }

    /// Drops the box gesture and, with it, a grip drag; the document keeps what its last command
    /// wrote unless the drag had not ended, in which case its edit is rolled back.
    pub(crate) fn cancel_box(&mut self) {
        if let Some(scope) = self.box_grips.scope()
            && self.session.cancel_edit(scope)
            && let Err(error) = self.refresh()
        {
            self.last_error = Some(error);
        }
        self.box_grips.end();
        self.editor.cancel_box();
    }

    /// The place along the fill's free axis for this frame, read from what the pointer says.
    ///
    /// A typed number pins it, above everything the hand does (ADR 0103). Otherwise the face under
    /// the pointer decides: a face that runs along the axis names the hand's place exactly, so the
    /// point itself answers. A face square to the axis names one place for the whole face, and the
    /// point would freeze the part at the board however far the hand travelled over it; there the
    /// carriage carries the part instead — the place the face named when the hand met it, moved by
    /// every millimetre the hand has gone since — so the part passes the board as the hand does and
    /// only the cell's walls, the frame's envelope included, stop it (N23).
    ///
    /// A pointer that names no point at all answers `None`, which leaves the part where the tool
    /// already holds it.
    fn fill_place(
        &mut self,
        product: Id,
        niche: &model::Niche,
        axis: usize,
        pointer: egui::Pos2,
        rect: egui::Rect,
    ) -> Option<f64> {
        let camera = self.scene.camera;
        let ray = gizmo_math::ray_to(pointer, rect, camera);
        let aim = void_gizmo::free_at(
            self.session.project(),
            product,
            niche,
            axis,
            ray,
            self.editor.flags().sight(),
            Some(self.session.contact()),
        )?;
        let Some((face, offset)) = aim.face.filter(|_| aim.square) else {
            self.fill_carriage = None;
            return Some(aim.point);
        };
        let carried = self
            .fill_carriage
            .filter(|carried| carried.face == face && (carried.offset - offset).abs() <= CARRIAGE_FACE_MM);
        let Some(carried) = carried else {
            self.fill_carriage = Some(Carriage { face, offset, hand: aim.hand, place: aim.point });
            return Some(aim.point);
        };
        let place = carried.place + (aim.hand - carried.hand);
        if !place.is_finite() {
            return None;
        }
        self.fill_carriage = Some(Carriage { hand: aim.hand, place, ..carried });
        Some(place)
    }

    /// Measures the void under the pointer and keeps the ghost the next click would create.
    ///
    /// The model answers the measurement; the shell only maps the pointer to the face of the open
    /// product it points at. A pointer that leaves the scene drops the ghost, and a still pointer
    /// re-measures nothing.
    /// How the fill's next click sits against the frame, with the lap the scene's numbers ask for.
    ///
    /// The lap is the scene's and not the workshop's (ADR 0240): a reopened piece builds the front it
    /// was built with, and a new one starts on this build's default until the standards file lands.
    fn fill_mount(&self) -> model::FillMount {
        // The mounting belongs to the wall: a shelf or a post is asked for inside the opening whatever
        // key the build carries, so a stance the class cannot take never reaches the model (X135).
        let build = self.editor.panel_build();
        if build.overlay && ui::PanelBuild::can_overlay(build.class) {
            model::FillMount::Overlay { laps: [self.settings.overlay_lap; 4] }
        } else {
            model::FillMount::Inset
        }
    }

    /// One field per gap, drawn where the gap is: an arrow from the part's face to the wall that
    /// stops it, and the plate at the middle of that run.
    ///
    /// `faces` are the part's two faces in the world with their coordinate along the axis, and
    /// `walls` are the two walls the same way; a side with no face draws nothing.
    fn gap_fields(
        &mut self,
        rect: egui::Rect,
        pointer: Option<egui::Pos2>,
        axis_world: geom::DVec3,
        walls: [f64; 2],
        faces: [(geom::DVec3, f64); 2],
    ) -> Vec<FieldPlacement> {
        let mut placements = Vec::new();
        for (index, side) in Side::ALL.into_iter().enumerate() {
            let (Some((face, face_scalar)), Some(wall)) = (faces.get(index).copied(), walls.get(index).copied()) else {
                continue;
            };
            let wall_point = face + axis_world * (wall - face_scalar);
            let middle = (face + wall_point) * 0.5;
            let (Some(face_screen), Some(wall_screen), Some(middle_screen)) = (
                gizmo_math::screen_point(self.scene.camera, rect, face),
                gizmo_math::screen_point(self.scene.camera, rect, wall_point),
                gizmo_math::screen_point(self.scene.camera, rect, middle),
            ) else {
                continue;
            };
            // The gap under the hand is the one lit, as the move measures it: a pointer elsewhere
            // leaves the run dim, so two numbers never shout over the model (N26).
            let lit = pointer.is_some_and(|pointer| distance_to_run(pointer, face_screen, wall_screen) <= GAP_REACH);
            self.dimensions.push(Dimension {
                from: face_screen,
                to: wall_screen,
                world_from: face,
                world_to: wall_point,
                lit,
            });
            placements.push(FieldPlacement { side, position: middle_screen });
        }
        placements
    }

    fn update_fill(
        &mut self,
        ui: &mut egui::Ui,
        response: &egui::Response,
        rect: egui::Rect,
        arm: Option<ui::FillArm>,
        card_before: Option<egui::Rect>,
        opacity: u32,
    ) {
        let Some(arm) = arm else {
            self.reset_fill(ui.ctx());
            return;
        };
        if !self.editor.panel_build().spread.is_even() && self.fill_gizmo.row().is_some() {
            // The card put the gesture back on one board: the row is a draft and writes nothing.
            self.fill_gizmo.cancel_row();
            self.fill_carriage = None;
            self.distances = None;
        }
        let Some(product) = self.session.active_product() else {
            // A closed, deleted or undone product ends the tool: a niche is only offered inside the
            // open piece (ADR 0098), so the arm would have nothing to point at.
            self.editor.cancel_fill();
            self.reset_fill(ui.ctx());
            return;
        };
        let Some(thickness) = self.fill_thickness() else {
            self.reset_fill(ui.ctx());
            return;
        };
        // A press or a hover on the tool card is chrome, so the viewport's own response calls it a
        // miss; the card still belongs to this gesture, so the raw pointer measures through it.
        let on_field = |pointer: egui::Pos2| card_before.is_some_and(|card| card.contains(pointer));
        let pointer = response
            .hover_pos()
            .or_else(|| response.interact_pointer_pos())
            .or_else(|| ui.input(|input| input.pointer.hover_pos()).filter(|pointer| on_field(*pointer)));
        let Some(pointer) = pointer else {
            self.reset_fill(ui.ctx());
            return;
        };
        // An evenly fill draws the row itself: the pointer's own board is the row's shape, and its
        // two numbers and its count are the plates (U125, U128). It is entered below, once the
        // ghost the row repeats has been measured.
        let even = self.editor.panel_build().spread.is_even();
        // The point under the pointer names the cell. A pointer that names none — the hand left the
        // piece, or rests on this tool's card where it covers the envelope's silhouette — keeps the
        // cell the tool already holds, so the ghost stays on the screen at the envelope instead of
        // vanishing, and the click creates what was drawn (N23).
        let named = void_gizmo::point_at(
            self.session.project(),
            product,
            self.scene.camera,
            rect,
            pointer,
            self.editor.flags().sight(),
            Some(self.session.contact()),
        );
        // The fill is the niche atom's first consumer: one measurement serves the ghost, the report
        // row and the part the click creates, so the pointer names one space in this frame.
        let measured = named
            .is_some_and(|point| self.editor.void_measure(self.session.project(), point, Some(self.session.contact())));
        let Some(point) = named.or_else(|| self.editor.void().point()) else {
            self.reset_fill(ui.ctx());
            return;
        };
        let niche = self.editor.void().niche().cloned();
        let axis = model::free_axis(arm.fill);
        let planned = match niche.as_ref() {
            Some(niche) => {
                // A number typed into a field pins the free place; the hand carries it otherwise.
                // A pointer that names no cell holds the ghost: the plan then reads the point's own
                // place, and the cell the tool still holds is the one that keeps it on the screen.
                let free = if even {
                    // The row's first board stands on the near face its own numbers name, so the
                    // ghost the row repeats is the first board of the row (U128).
                    self.fill_gizmo.row().and_then(|row| row.plan.as_ref().ok()).map(|plan| plan.start)
                } else {
                    match self.distances.as_ref().and_then(Distances::pinned_low) {
                        Some(pinned) => Some(pinned),
                        None if named.is_some() => self.fill_place(product, niche, axis, pointer, rect),
                        // The pointer names no cell, so the ghost holds the place the tool has.
                        None => self.fill_carriage.map(|carried| carried.place),
                    }
                };
                let ask = FillAsk { fill: arm.fill, mode: arm.mode, mount: self.fill_mount(), thickness, free };
                self.fill_gizmo.hover(self.session.project(), product, point, niche, ask, self.editor.flags().sight())
            }
            None => {
                let reason =
                    self.editor.void().refusal().map(|refusal| refusal.words().text(ui::language(ui.ctx())).to_owned());
                self.fill_gizmo.refuse(reason)
            }
        };
        if measured || planned {
            ui.ctx().request_repaint();
        }
        if even {
            self.update_row(ui, rect, arm, pointer, opacity);
            return;
        }
        let Some(ghost) = self.fill_gizmo.ghost().cloned() else {
            self.distances = None;
            self.tool_card_rect = None;
            return;
        };
        let Some(parent_world) = self.session.project().world_placement(product) else {
            self.distances = None;
            self.tool_card_rect = None;
            return;
        };
        let unit = axis_unit(axis);
        let low_wall = ghost.niche.local_min[axis];
        let high_wall = ghost.niche.local_max()[axis];
        let low_face = ghost.free_low;
        let high_face = ghost.free_high;
        let mut distances = match self.distances.take() {
            Some(mut measured) => {
                measured.sync(Some(low_wall), Some(high_wall), low_face, high_face);
                measured
            }
            None => {
                let Some(measured) = Distances::new(Some(low_wall), Some(high_wall), low_face, high_face) else {
                    self.tool_card_rect = None;
                    return;
                };
                measured
            }
        };
        let (Some(low_point), Some(high_point)) = (ghost.low_face(), ghost.high_face()) else {
            self.distances = Some(distances);
            self.tool_card_rect = None;
            return;
        };
        let axis_world = parent_world.transform_vector(unit);
        let placements = self.gap_fields(
            rect,
            Some(pointer),
            axis_world,
            [low_wall, high_wall],
            [(low_point, low_face), (high_point, high_face)],
        );
        // A front laid over the frame has no number to type — its depth is the mounting's — so it
        // draws no field at all, and every other fill measures its two gaps on their own arrows:
        // one number in the middle of each run, and no card to chase (ADR 0240, U128).
        let overlay = self.fill_mount().is_overlay();
        let outcome = if overlay {
            self.distances = None;
            ui::DistanceOutcome::default()
        } else {
            self.distance_fields.show_in_scene(ui, &mut distances, &placements, rect, opacity)
        };
        self.tool_card_rect = None;
        self.distance_plates = outcome.plates;
        if let Some(message) = self.distance_fields.error() {
            self.last_error = Some(message.text(ui::language(ui.ctx())).to_owned());
        }
        let pinned = distances.pinned_low();
        if outcome.changed {
            // The typed number or the midpoint moved the ghost: plan it again at that exact
            // coordinate before the frame paints, so the picture and the field agree. The cell is the
            // one the atom holds, so the typed number moves the part and not the space.
            if let Some(niche) = self.editor.void().niche().cloned() {
                let ask = FillAsk { fill: arm.fill, mode: arm.mode, mount: self.fill_mount(), thickness, free: pinned };
                self.fill_gizmo.hover(self.session.project(), product, point, &niche, ask, self.editor.flags().sight());
            }
            ui.ctx().request_repaint();
        }
        self.distances = Some(distances);
    }

    /// Draws the row the evenly fill would lay, and reads its two numbers and its count (U125, U128).
    ///
    /// The row needs no click of its own: the boards are spread through the void the pointer names,
    /// from the near wall to the far one with the same air at both ends, and one click writes them.
    /// The plates hold the row's three numbers — the two distances to the walls and the count — so
    /// the ghosts and the numbers are one model answer. Nothing here writes.
    fn update_row(&mut self, ui: &mut egui::Ui, rect: egui::Rect, arm: ui::FillArm, pointer: egui::Pos2, opacity: u32) {
        let axis = model::free_axis(arm.fill);
        let Some(product) = self.session.active_product() else {
            return;
        };
        let Some(direction) = self.fill_row_direction(arm) else {
            return;
        };
        self.fill_gizmo.follow_row(axis, direction);
        let Some(parent_world) = self.session.project().world_placement(product) else {
            return;
        };
        let unit = axis_unit(axis);
        let axis_world = parent_world.transform_vector(unit);
        let Some(row) = self.fill_gizmo.row() else {
            return;
        };
        let (anchor, previous, previous_pull) = (row.anchor.clone(), row.auto, row.auto_pull);
        let low_wall = anchor.niche.local_min[axis];
        let high_wall = anchor.niche.local_max()[axis];
        // The hand names the count: from the middle of the void towards its wall, in the void's own
        // screen extent, one board at the middle and every board that fits at the wall. A count a
        // field holds wins over the hand; clearing that field gives the count back to the hand
        // (U128, X171).
        let most = ((high_wall - low_wall) / anchor.size_mm.z).floor().clamp(1.0, engine::MAX_FILL_ROW as f64) as usize;
        let (pull, reach) = self.row_pull(&anchor, axis, axis_world, rect, pointer);
        // The count moves only once the hand has travelled a real distance since the last change, and
        // the two ends are always honoured: a twitch changes nothing, the near half is one board and
        // the far wall is every board that fits (X135).
        let settled =
            !(0.0..1.0).contains(&pull) || (pull - previous_pull).abs() * reach >= fill_gizmo::ROW_SETTLE_POINTS;
        let auto = if settled { fill_gizmo::hand_count(pull, most) } else { previous };
        if settled {
            self.fill_gizmo.settle_auto(auto, pull);
        }
        // The plates' own numbers: the near face a typed field pinned, the far distance it fixed and
        // the count the third plate holds.
        let (pinned_start, pinned_gap) =
            self.distances.as_ref().map_or((None, None), |measured| (measured.pinned_start(), measured.pinned_gap()));
        let count = self.fill_gizmo.row().and_then(|row| row.count);
        if self.fill_gizmo.plan_row(axis, pinned_start, pinned_gap, count, auto) {
            ui.ctx().request_repaint();
        }
        let Some(row) = self.fill_gizmo.row() else {
            return;
        };
        let (anchor, direction, plan) = (row.anchor.clone(), row.direction, row.plan.clone());
        let (low_face, high_face, faces) = match &plan {
            Ok(plan) => {
                // The row's high end is the last board's far face: the anchor's far face one pitch
                // per board further along the axis the row runs on.
                let Some(low_point) = anchor.low_face() else {
                    return;
                };
                let Some(high_point) =
                    anchor.high_face().map(|face| face + direction * ((plan.count - 1) as f64 * plan.pitch))
                else {
                    return;
                };
                (plan.start, plan.end, [(low_point, plan.start), (high_point, plan.end)])
            }
            // A row the model cannot lay still draws its plate: the maker fixes the number there.
            Err(_) => {
                let Some(distances) = self.distances.as_ref() else {
                    return;
                };
                let (Some(low_point), Some(high_point)) = (anchor.low_face(), anchor.high_face()) else {
                    return;
                };
                (distances.low(), distances.high(), [(low_point, distances.low()), (high_point, distances.high())])
            }
        };
        let mut distances = match self.distances.take() {
            Some(mut measured) => {
                measured.sync(Some(low_wall), Some(high_wall), low_face, high_face);
                measured
            }
            // The row's two plates are its two ends, not one rigid part (X135): both fields keep
            // acting whichever was typed last.
            None => match Distances::row_ends(Some(low_wall), Some(high_wall), low_face, high_face) {
                Some(measured) => measured,
                None => return,
            },
        };
        // The pitch of the row: the distance between the two neighbours the hand is nearest to,
        // read where the maker is looking rather than at the far end of the row. Nothing owns it — it
        // is what the count and the two airs add up to — so it draws as a thin quiet run with its
        // number, coaxially with the two airs the maker can type (X135).
        self.pitch_dimension = None;
        self.pitch_points = None;
        if let Ok(plan) = &plan
            && plan.count > 1
            && plan.gap >= 0.5
            && let Some(first_low) = anchor.low_face()
            && let (Some(low_screen), Some(high_screen)) = (
                gizmo_math::screen_point(
                    self.scene.camera,
                    rect,
                    first_low + axis_world * (low_wall - anchor.free_low),
                ),
                gizmo_math::screen_point(
                    self.scene.camera,
                    rect,
                    first_low + axis_world * (high_wall - anchor.free_low),
                ),
            )
        {
            // Where the hand stands along the void, as a share of the run the walls make on screen.
            let span = high_screen - low_screen;
            let length = span.length_sq();
            let hand = if length > f32::EPSILON {
                f64::from(((pointer - low_screen).dot(span) / length).clamp(0.0, 1.0))
            } else {
                0.5
            };
            let at = low_wall + hand * (high_wall - low_wall);
            // The gap nearest the hand: the first board's far face is one board on from its near one.
            let nearest = ((at - plan.start - anchor.size_mm.z - plan.gap * 0.5) / plan.pitch)
                .round()
                .clamp(0.0, (plan.count - 2) as f64);
            let from_world = first_low + axis_world * (nearest * plan.pitch + anchor.size_mm.z);
            let to_world = first_low + axis_world * ((nearest + 1.0) * plan.pitch);
            if let (Some(from), Some(to)) = (
                gizmo_math::screen_point(self.scene.camera, rect, from_world),
                gizmo_math::screen_point(self.scene.camera, rect, to_world),
            ) {
                // Whole millimetres through `units`, and the number alone: the scene carries no unit,
                // the inspector writes it out beside the same value.
                let pitch = Length::from_millimetres(plan.gap.round() as i64)
                    .map(|length| length.to_string())
                    .unwrap_or_default();
                let pitch = pitch.strip_suffix(" mm").unwrap_or(&pitch).to_owned();
                self.pitch_dimension = Some((from, to, pitch));
                self.pitch_points = Some((from_world, to_world));
            }
        }
        let placements = self.gap_fields(rect, Some(pointer), axis_world, [low_wall, high_wall], faces);
        let outcome = self.distance_fields.show_in_scene(ui, &mut distances, &placements, rect, opacity);
        self.tool_card_rect = None;
        self.distance_plates = outcome.plates;
        // The count rides beside the hand and on no run: it says how many boards the row holds, and
        // a number that is not a distance does not sit on a dimension (U128).
        let mut count_row = Self::count_row(count, plan.as_ref().ok().map(|plan| plan.count));
        // The count stands beside the hand and follows it: it is a reading, not a press target, so
        // a plate that keeps its distance can be read wherever the hand works — the number itself is
        // typed in the inspector's row, where the words are (U128, X135).
        let at = pointer + COUNT_PLATE_OFFSET;
        self.count_plate_wanted = Some(at);
        let (drawn, count_rect) =
            ui::tool_card::plate(ui, rect, at, egui::Id::unique("row_count"), &mut count_row, false, false, opacity);
        self.count_plate_rect = Some(count_rect);
        if let Some(message) = self.distance_fields.error() {
            self.last_error = Some(message.text(ui::language(ui.ctx())).to_owned());
        }
        if let Some(edit) = drawn.edits.iter().find(|edit| edit.param == ui::ToolParam::Count) {
            // A whole number inside the field's 1..=9999 range is the row's count. Zero is clamped
            // to 1 like any out-of-range value; clearing the field is the way back to the hand.
            let typed = edit.value.round().clamp(1.0, 9_999.0) as usize;
            let (start, gap) = (distances.pinned_start(), distances.pinned_gap());
            self.fill_gizmo.plan_row(axis, start, gap, Some(typed), self.fill_gizmo.auto());
            ui.ctx().request_repaint();
        }
        if drawn.release == Some(ui::ToolParam::Count) {
            let (start, gap) = (distances.pinned_start(), distances.pinned_gap());
            self.fill_gizmo.plan_row(axis, start, gap, None, self.fill_gizmo.auto());
            ui.ctx().request_repaint();
        }
        if outcome.changed {
            // The typed number moved the plate: plan the row again at that exact coordinate before
            // the frame paints, so the picture, the stage bar and the field agree. Keep whatever
            // count the field holds now, including one just confirmed this frame.
            let count = self.fill_gizmo.row().and_then(|row| row.count);
            let (start, gap) = (distances.pinned_start(), distances.pinned_gap());
            self.fill_gizmo.plan_row(axis, start, gap, count, self.fill_gizmo.auto());
            ui.ctx().request_repaint();
        }
        self.distances = Some(distances);
    }

    /// How far the hand travelled past the first board towards the far wall, as a share of the
    /// space it had left: `0` anywhere in the near half of the void and `1` at the far wall.
    ///
    /// The reference is the board a row of one lays — centred in the void, so the calm zone is half
    /// the void plus half a board, which is what the owner asked for: one panel that splits the
    /// space, and a count that only moves once the hand has travelled past it. The measure is the
    /// picture's, not the model's, so a narrow void in a far corner asks for the same travel as a
    /// wide one nearby (U128, X135).
    /// The answer is the pull and the screen length it is measured in, so the caller can ask for a
    /// real distance of travel between two counts (X135).
    fn row_pull(
        &self,
        anchor: &FillGhost,
        axis: usize,
        axis_world: geom::DVec3,
        rect: egui::Rect,
        pointer: egui::Pos2,
    ) -> (f64, f64) {
        let Some(face) = anchor.low_face() else {
            return (0.0, f64::INFINITY);
        };
        let scalar = anchor.free_low;
        let low_wall = anchor.niche.local_min[axis];
        let high_wall = anchor.niche.local_max()[axis];
        // The first board: the row of one board, centred in the void.
        let first_far = (low_wall + high_wall) * 0.5 + anchor.size_mm.z * 0.5;
        let pull_start = first_far.clamp(low_wall, high_wall);
        let (Some(first), Some(high)) = (
            gizmo_math::screen_point(self.scene.camera, rect, face + axis_world * (pull_start - scalar)),
            gizmo_math::screen_point(self.scene.camera, rect, face + axis_world * (high_wall - scalar)),
        ) else {
            return (0.0, f64::INFINITY);
        };
        let run = high - first;
        let extent = run.length();
        if extent <= f32::EPSILON {
            return (0.0, f64::INFINITY);
        }
        let along = run / extent;
        let travel = (pointer.to_vec2() - first.to_vec2()).dot(along);
        (f64::from((travel / extent).clamp(0.0, 1.0)), f64::from(extent))
    }

    /// The world direction a fill's row grows along: the part's own thickness axis.
    fn fill_row_direction(&self, arm: ui::FillArm) -> Option<geom::DVec3> {
        let product = self.session.active_product()?;
        let parent_world = self.session.project().world_placement(product)?;
        Some(parent_world.transform_vector(axis_unit(model::free_axis(arm.fill))))
    }

    /// Writes the row the evenly fill is laying: one batch, one undo entry (U125).
    ///
    /// The parameters are the anchor's own shape repeated at the model's pitch, so the boards the
    /// history records are the boards the ghosts drew; the count is what the row plan answered, never
    /// what a field held past the void.
    fn commit_row(&mut self, lang: ui::Lang) -> Result<(), String> {
        let arm = self.editor.fill_arm().ok_or_else(|| "The empty-space tool is not armed.".to_owned())?;
        let Some(row) = self.fill_gizmo.row() else {
            return Err("The row has no anchored board.".to_owned());
        };
        let plan = row.plan.clone().map_err(|refusal| refusal.sentence().to_owned())?;
        let anchor = row.anchor.clone();
        let material = self
            .session
            .catalogue()
            .boards()
            .next()
            .map(|board| board.id)
            .ok_or_else(|| Message::FillNeedsMaterial.text(lang).to_owned())?;
        engine::allow_creation(self.session.project(), anchor.parent, self.session.active_product())
            .map_err(|refusal| refusal.to_string())?;
        let name = arm.class.label().map_or_else(|| Message::ToolPanel.text(lang), |label| label.text(lang)).to_owned();
        let report = self.session.fill_row(engine::FillRowCreate {
            product: anchor.parent,
            name,
            material,
            nominal_size: anchor.nominal_size,
            outline: Some(anchor.outline.clone()),
            bevels: anchor.bevels.clone(),
            trims: anchor.trims,
            class: Some(arm.class),
            kind: anchor.kind,
            placement: anchor.placement,
            axis: model::free_axis(arm.fill),
            pitch: plan.pitch,
            count: plan.count,
        })?;
        if let Some((_, refusal)) = report.refusal() {
            // The row is all or nothing: a refused board leaves the document untouched and the draft
            // on the screen, so the maker fixes the number instead of drawing the row again.
            return Err(refusal.to_string());
        }
        if !report.landed() {
            return Err("The row was not laid.".to_owned());
        }
        self.fill_gizmo.cancel_row();
        self.count_plate_wanted = None;
        Ok(())
    }

    /// Drops the empty-space ghost and the exact-distance card that measured it.
    /// Follows the pointer with the insertion tool's ghost and writes the one instance a click asks for.
    ///
    /// The record in hand is resolved through the session catalogue, so the ghost draws the box the
    /// directory measured and the command stores the same box as the node's fallback. A record whose
    /// part document is gone from the package still places: the node keeps the reference and the
    /// resolver's diagnostic is what names the loss (ADR 0149). The arm survives its own commit — a
    /// workshop hangs four hinges in a run — and Escape is what ends it.
    fn update_insert(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        rect: egui::Rect,
        pointer_over_widget: bool,
        opacity: u32,
    ) {
        let _ = opacity;
        let Some(arm) = self.editor.insert_arm().cloned() else {
            self.insert_gizmo.reset();
            return;
        };
        let parent = self.editor.creation_target(self.session.project());
        let record = arm.item.and_then(|item| self.session.catalogue().item(item));
        let asset = arm.item.and_then(|item| self.session.interior().asset(item));
        let bounds = asset
            .and_then(|asset| asset.part().bounds())
            .or_else(|| record.and_then(|record| record.part().and_then(|part| part.bounds())))
            .or_else(|| {
                record.and_then(|record| asset.is_none().then(|| self.session.catalogue().footprint(record)).flatten())
            });
        // The class names the contact surfaces and allowed hosts a record takes (T22, ADR 0361);
        // a record with no class stays free.
        let class = asset.and_then(|asset| asset.class()).or_else(|| record.and_then(|record| record.class()));
        // The fitting arm always draws the phantom from the record's own numbers; only a generic
        // insert asks the person to choose phantom or wait (O33, U251).
        let missing_model = !arm.fitting
            && arm.item.is_some()
            && asset.is_none()
            && record.is_some_and(|record| record.part().is_none());
        // The part document's contact plane set, when it carries one, decides the opposing face (H3, U215).
        let contact_planes = arm.item.and_then(|item| self.session.part_contact_planes(item));
        let plane = contact_planes.as_ref().and_then(|set| set.primary_or_first().cloned());
        self.editor.set_insert_class(class);
        self.editor.set_insert_plane(plane);
        // A record whose library holds no model warns before the click (O33).
        self.editor.set_insert_missing_model(missing_model);
        let Some(mut arm_copy) = self.editor.insert_arm().cloned() else {
            self.insert_gizmo.reset();
            return;
        };
        let input = InsertInput { contact: self.session.contact(), pointer_over_widget };
        let sight = self.editor.flags().sight();
        let clicked = self.insert_gizmo.update(
            ui,
            response,
            rect,
            self.scene.camera,
            self.session.project(),
            parent,
            &mut arm_copy,
            bounds,
            input,
            sight,
        );
        self.editor.set_insert_arm(arm_copy);
        // A click with no record chosen is the card's own question, not a refusal from the engine:
        // the person picks a record and clicks again, and nothing is written meanwhile.
        if arm.item.is_none() && response.clicked() {
            self.last_error = Some(ui::Message::InsertNothingToPlace.text(ui::language(ui.ctx())).to_owned());
            return;
        }
        let Some(ghost) = self.insert_gizmo.ghost() else {
            return;
        };
        if !clicked {
            return;
        }
        // A record whose model the library does not hold is stood in for by the box its own numbers
        // describe: a workshop hangs the hinge it bought and says so when the model is missing.
        let contact_host = ghost.contact.and_then(|(host, point, normal)| {
            let source_plane = self.editor.insert_plane()?.id();
            let (target_plane, slide) = self.session.project().face_target(host, point, normal)?;
            Some(engine::CatalogueContact { host, source_plane, target_plane, slide, spin: units::Degrees::default() })
        });
        let dispatched = if arm.fitting {
            let params = CatalogueFittingCreate { parent, item: ghost.item, placement: ghost.placement, name: None };
            serde_json::to_value(&params)
                .map(|params| (CATALOGUE_FITTING_CREATE_ID, params))
                .map_err(|error| error.to_string())
        } else {
            let params = CatalogueInsert {
                parent,
                item: ghost.item,
                placement: ghost.placement,
                on_missing_model: arm.on_missing_model,
                name: None,
                contact_planes,
                contact_host,
            };
            serde_json::to_value(&params).map(|params| (CATALOGUE_INSERT_ID, params)).map_err(|error| error.to_string())
        };
        let Ok((id, params)) = dispatched else {
            return;
        };
        match self.session.dispatch(id, &params) {
            Ok(_) => {
                // The tool stays armed: the next click is the next hinge.
                ui.ctx().request_repaint();
            }
            Err(error) => {
                let sentence = if !arm.fitting && arm.missing_model && arm.on_missing_model == OnMissingModel::Refuse {
                    let lang = ui::language(ui.ctx());
                    let name = self
                        .session
                        .catalogue()
                        .item(ghost.item)
                        .map_or_else(|| ghost.item.to_string(), |record| record.name().to_owned());
                    ui::Message::InsertMissingModelRefused.with(lang, [name])
                } else {
                    error.to_string()
                };
                self.last_error = Some(sentence);
            }
        }
    }

    /// Leaves the insertion tool and drops its ghost; nothing was written.
    pub(crate) fn cancel_insert(&mut self) {
        self.editor.cancel_insertion();
        self.insert_gizmo.reset();
    }

    /// Leaves the armed contact gesture and drops its preview; nothing was written.
    pub(crate) fn cancel_contact(&mut self) {
        self.editor.cancel_contact_arm();
        self.contact_gizmo.reset();
    }

    /// Follows the pointer with the armed contact gesture and writes the one command a click asks for.
    fn update_contact(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        rect: egui::Rect,
        pointer_over_widget: bool,
    ) {
        let Some(arm) = self.editor.contact_arm() else {
            self.contact_gizmo.reset();
            return;
        };
        let lang = ui::language(ui.ctx());
        let sight = self.editor.flags().sight();
        let source = self.editor.contact_selected_plane(self.session.project(), arm.node);
        let outcome = self.contact_gizmo.update(
            response,
            rect,
            self.scene.camera,
            self.session.project(),
            self.session.contact(),
            sight,
            arm,
            source,
            pointer_over_widget,
            lang,
        );
        let pick = match outcome {
            Ok(Some(pick)) => pick,
            Ok(None) => return,
            Err(error) => {
                self.last_error = Some(error);
                return;
            }
        };
        if let ContactPick::MateSource { node, plane } = &pick {
            self.editor.set_contact_mate_source(*node, *plane);
            self.contact_gizmo.reset();
            ui.ctx().request_repaint();
            return;
        }
        let result = match pick {
            ContactPick::MateSource { .. } => Ok(()),
            ContactPick::Plane { node, plane } => {
                if self.session.project().contact_plane(node, plane.id()).is_some() {
                    serde_json::to_value(NodeContactPlaneSet { node, plane })
                        .map_err(|error| error.to_string())
                        .and_then(|params| {
                            self.session
                                .dispatch(NODE_CONTACT_PLANE_SET_ID, &params)
                                .map(|_| ())
                                .map_err(|e| e.to_string())
                        })
                } else {
                    serde_json::to_value(engine::NodeContactPlaneAdd { node, plane })
                        .map_err(|error| error.to_string())
                        .and_then(|params| {
                            self.session
                                .dispatch(engine::NODE_CONTACT_PLANE_ADD_ID, &params)
                                .map(|_| ())
                                .map_err(|e| e.to_string())
                        })
                }
            }
            ContactPick::Host { place } => {
                serde_json::to_value(place).map_err(|error| error.to_string()).and_then(|params| {
                    self.session.dispatch(NODE_CONTACT_PLACE_ID, &params).map(|_| ()).map_err(|e| e.to_string())
                })
            }
        };
        match result {
            Ok(()) => {
                self.editor.cancel_contact_arm();
                self.contact_gizmo.reset();
                ui.ctx().request_repaint();
            }
            Err(error) => self.last_error = Some(error),
        }
    }

    fn reset_fill(&mut self, ctx: &egui::Context) {
        self.fill_gizmo.reset();
        self.fill_carriage = None;
        self.count_plate_wanted = None;
        self.distance_plates = [None; 2];
        self.count_plate_rect = None;
        self.distance_fields.dismiss(ctx);
        self.distances = None;
        self.tool_card_rect = None;
    }

    /// Arms the ruler, or leaves it when it already owns the pointer.
    ///
    /// The key and the ribbon cell land here, so both toggle the tool the same way; the editor
    /// clears every other pointer mode and this clears the shell state that belonged to them.
    pub(crate) fn toggle_measure(&mut self, ctx: &egui::Context) {
        if self.editor.measure().is_some() {
            self.cancel_measure();
        } else {
            self.start_measure(ctx);
        }
    }

    /// Leaves the dimension tool and drops its draft; nothing was written.
    pub(crate) fn cancel_dimension(&mut self) {
        self.editor.cancel_dimension();
        self.dimension_gizmo.reset();
        self.dimension_gizmo.cancel_drag();
    }

    /// Commits the live dimension draft in one `dimension.create` and selects the record.
    fn commit_dimension(&mut self, lang: Lang) -> Result<(), String> {
        let Some(draft) = self.editor.dimension().cloned() else {
            return Ok(());
        };
        // A refused Enter keeps the draft and the tool so the maker can fix or Escape it.
        let params = draft.draft_create(self.session.project())?;
        let value = serde_json::to_value(&params).map_err(|error| error.to_string())?;
        let outcome = self.session.dispatch(engine::DIMENSION_CREATE_ID, &value).map_err(|error| error.to_string())?;
        if let Some(id) = outcome.created_id() {
            self.editor.select_dimension(Some(id));
        }
        self.editor.dimension_finished();
        self.dimension_gizmo.reset();
        self.last_error = None;
        let _ = lang;
        self.refresh()
    }

    /// The dimension record whose drawn line or label lies under `pointer`, if any.
    fn pick_dimension(&self, rect: egui::Rect, pointer: egui::Pos2) -> Option<Id> {
        const PICK_RADIUS: f32 = 9.0;
        let project = self.session.project();
        let camera = self.scene.camera;
        let mut best: Option<(f32, Id)> = None;
        for dimension in project.dimensions() {
            let Ok(mark) = project.dimension_presentation(dimension) else {
                continue;
            };
            let mut distance = f32::INFINITY;
            for line in &mark.lines {
                let Some(a) = gizmo_math::screen_point(
                    camera,
                    rect,
                    geom::DVec3::new(line.start[0], line.start[1], line.start[2]),
                ) else {
                    continue;
                };
                let Some(b) =
                    gizmo_math::screen_point(camera, rect, geom::DVec3::new(line.end[0], line.end[1], line.end[2]))
                else {
                    continue;
                };
                distance = distance.min(distance_to_segment(pointer, a, b));
            }
            for text in &mark.texts {
                if let Some(screen) = gizmo_math::screen_point(
                    camera,
                    rect,
                    geom::DVec3::new(text.position[0], text.position[1], text.position[2]),
                ) {
                    distance = distance.min(screen.distance(pointer));
                }
            }
            if distance <= PICK_RADIUS && best.is_none_or(|(nearest, _)| distance < nearest) {
                best = Some((distance, dimension.id()));
            }
        }
        best.map(|(_, id)| id)
    }

    /// Arms the ruler and leaves the shell state of the tool it replaced.
    ///
    /// The measurement is view state: nothing reaches the document, the undo stack or the session
    /// preview. A running draft, a fill ghost and an untyped distance field are all left behind,
    /// because two armed modes at once is a defect.
    pub(crate) fn start_measure(&mut self, ctx: &egui::Context) {
        self.editor.arm_measure();
        self.draw_gizmo.reset();
        self.cancel_extrude();
        self.reset_fill(ctx);
        self.measure_gizmo.reset();
    }

    /// Leaves the ruler and drops its points; nothing was written, so undo is untouched.
    pub(crate) fn cancel_measure(&mut self) {
        self.editor.cancel_measure();
        self.measure_gizmo.reset();
    }

    /// Arms the niche tool, or leaves it when it already owns the pointer.
    ///
    /// The key, the ribbon cell and the context menu entry land here, so every entry point toggles the
    /// tool the same way; the editor clears every other pointer mode, and this clears the shell state
    /// those modes held.
    pub(crate) fn toggle_void(&mut self, ctx: &egui::Context) {
        if self.editor.void_armed() {
            self.cancel_void();
        } else if self.session.active_product().is_none() {
            // A niche belongs to the open product (ADR 0098): the key says what is missing instead
            // of arming a tool with nothing to point into.
            self.last_error = Some(Message::FillNeedsProduct.text(ui::language(ctx)).to_owned());
        } else {
            self.start_void(ctx);
        }
    }

    /// Arms the niche tool and leaves the shell state of the tool it replaced.
    ///
    /// The niche is a measurement: nothing reaches the document, the undo stack or the session
    /// preview, and a running draft, a fill ghost and an untyped distance field are left behind
    /// because two armed modes at once is a defect (ADR 0118).
    pub(crate) fn start_void(&mut self, ctx: &egui::Context) {
        self.editor.arm_void();
        self.draw_gizmo.reset();
        self.cancel_extrude();
        self.reset_fill(ctx);
        self.measure_gizmo.reset();
    }

    /// Leaves the niche tool and drops the cell it named; nothing was written, so undo is untouched.
    pub(crate) fn cancel_void(&mut self) {
        self.editor.cancel_void();
        self.void_gizmo.reset();
    }

    /// Leaves an armed contour boolean and drops the preview it drew; nothing was written.
    pub(crate) fn cancel_boolean(&mut self) {
        self.editor.cancel_boolean(&mut self.session);
        self.boolean_preview = None;
    }

    /// Rebuilds the boolean's preview from the selection, and drops it when the mode leaves.
    ///
    /// The result is the session overlay drawn in place of the base ring, so the person judges the
    /// picture the ✓ will store and the document never sees it (ADR 0093). It is rebuilt only when
    /// the picks or the document move, and a refusal keeps the last honest picture off the screen
    /// and leaves its sentence in the status bar.
    fn sync_boolean(&mut self, ctx: &egui::Context) {
        if self.editor.boolean_arm().is_none() {
            if self.boolean_preview.take().is_some() {
                self.session.clear_preview();
            }
            return;
        }
        if self.editor.update_boolean(&mut self.session) {
            let arm = self.editor.boolean_arm();
            self.boolean_preview = arm.and_then(|arm| arm.is_ready().then_some(arm.base()));
            // The bar says what the operation holds and why it draws nothing yet: an armed mode
            // that only presses a cell leaves the hand guessing which click it waits for (U115).
            self.last_error = match arm {
                Some(arm) if !arm.is_ready() => Some(arm.refusal().map(str::to_owned).unwrap_or_else(|| {
                    Message::BooleanPick.with(ui::language(ctx), [arm.operands().len().saturating_add(1)])
                })),
                _ => None,
            };
            ctx.request_repaint();
        }
    }

    /// Stores the previewed contour boolean as one command (G3).
    pub(crate) fn commit_boolean(&mut self, lang: ui::Lang) -> Result<(), String> {
        self.editor.commit_boolean(&mut self.session, lang).map(|_| ())?;
        self.boolean_preview = None;
        Ok(())
    }

    /// Rebuilds the sweep's preview from the picks and the document (F3, ADR 0358).
    ///
    /// The preview is the session overlay drawn in place of the profile drawing, so the person
    /// judges the body the check will store and the document never sees it until the check. It is
    /// rebuilt only when the picks or the document move, and a refusal clears the preview and puts
    /// the sentence in the bar.
    fn sync_sweep(&mut self, ctx: &egui::Context) {
        if self.editor.sweep_arm().is_none() {
            return;
        }
        if self.editor.update_sweep(&mut self.session) {
            self.last_error = self.editor.sweep_arm().and_then(|arm| arm.refusal().map(str::to_owned));
            ctx.request_repaint();
        }
    }

    /// Rebuilds the loft's preview from the ordered picks and the document (F2, ADR 0360).
    fn sync_loft(&mut self, ctx: &egui::Context) {
        if self.editor.loft_arm().is_none() {
            return;
        }
        if self.editor.update_loft(&mut self.session) {
            self.last_error = self.editor.loft_arm().and_then(|arm| arm.refusal().map(str::to_owned));
            ctx.request_repaint();
        }
    }

    /// Feeds the pointer to the armed niche and keeps the reading in the editor's one atom.
    ///
    /// A pointer outside the open product, or a pointer on a widget, leaves the value as it stands:
    /// the tool keeps the cell under the maker's hand instead of dropping it on chrome. The niche
    /// writes nothing, so this is a read of the document, not a command.
    fn update_void(
        &mut self,
        ui: &mut egui::Ui,
        response: &egui::Response,
        rect: egui::Rect,
        pointer_over_widget: bool,
    ) {
        let changed = self.void_gizmo.update(
            response,
            rect,
            self.scene.camera,
            self.session.project(),
            self.session.contact(),
            &mut self.editor,
            self.session.active_product(),
            pointer_over_widget,
        );
        if changed {
            ui.ctx().request_repaint();
        }
    }

    /// Feeds the pointer to the armed area pull and takes the click that starts it.
    ///
    /// The pointer names a point in the drawing's own plane; the atom answers the face around it and
    /// highlights it. A click takes that face: the body is created in a scope of its own and the pull
    /// arrow adjusts its height in the same scope, so the whole gesture is one undo entry. A face that
    /// cannot be pulled — one with a hole — writes nothing and says why in the status bar.
    fn update_area_pull(
        &mut self,
        ui: &mut egui::Ui,
        response: &egui::Response,
        rect: egui::Rect,
        pointer_over_widget: bool,
    ) {
        let Some(object) = self.editor.area_pull() else {
            return;
        };
        let pointer = ui.input(|input| input.pointer.latest_pos());
        let changed = pointer.is_some_and(|pointer| {
            area_gizmo::point_at(self.session.project(), object, self.scene.camera, rect, pointer)
                .is_some_and(|point| self.editor.area_measure(self.session.project(), point))
        });
        if changed {
            ui.ctx().request_repaint();
        }
        if pointer_over_widget || !response.clicked_by(egui::PointerButton::Primary) {
            return;
        }
        if let Err(error) = self.start_area_pull(ui::language(ui.ctx())) {
            self.last_error = Some(error);
        }
    }

    /// Creates the body the highlighted area names and hands it to the pull arrow.
    ///
    /// One `object.area.extrude` in a new edit scope, then the arrow on the body's top face: the ✓
    /// closes the scope with one undo entry, the ✕ rolls it back and leaves no body behind, and the
    /// drawing keeps its rings either way (G4).
    fn start_area_pull(&mut self, lang: text::Lang) -> Result<(), String> {
        let Some((object, point)) = self.editor.area_pick() else {
            // Nothing to pull: the sentence says what the pointer rests on, and the document is as it
            // was, so the tool stays armed for the next click.
            if let Some(words) = self.editor.area_refusal() {
                self.last_error = Some(words.text(lang).to_owned());
            }
            return Ok(());
        };
        let height = self.editor.extrude_height();
        let scope = self.session.begin_edit();
        let created = self.editor.extrude_area_in(Some(scope), &mut self.session, object, point, height, lang)?;
        self.extrude_gizmo.start_created(created, scope, height);
        if let Err(error) = self.preview_extrude(created, height, None) {
            self.last_error = Some(error);
        }
        self.refresh()
    }

    /// Whether this frame's press landed on the tool card rather than on the scene.
    fn distance_covers(&self, pointer: Option<egui::Pos2>) -> bool {
        let Some(pointer) = pointer else {
            return false;
        };
        self.tool_card_rect.is_some_and(|card| card.contains(pointer))
            // A count's plate stands beside the hand and on nothing, so a press on it is a press on
            // the number and not the click that lays the row (U128).
            || self.count_plate_rect.is_some_and(|plate| plate.contains(pointer))
    }

    /// The world distance a typed move distance has fixed, relative to the drag's start.
    fn move_pinned(&self) -> Option<f64> {
        let measure = self.move_distances.as_ref()?;
        let low = measure.distances.pinned_low()?;
        Some(low - measure.start_low)
    }

    /// Measures the moving box and the two surfaces along the drag axis, once per drag.
    fn measure_move(&self, node: Id, axis: gizmo_math::Axis, frame: gizmo_math::AxisFrame) -> Option<MoveDistances> {
        measure_move(self.session.project(), node, axis, frame, Some(self.session.contact()))
    }

    /// Draws the exact-distance fields of the translate drag and reads their numbers.
    ///
    /// One measurement, one layout: the field sits in the middle of the arrow that measures its gap,
    /// carried or held (ADR 0161, ADR 0242). The inspector draws no second copy of these two numbers
    /// (ADR 0278): while a drag runs, the placement card shows the piece's live coordinates, which
    /// is what a hand moving a piece wants to read, and the gaps stay where they are measured (U137).
    fn show_move_distances(&mut self, ui: &mut egui::Ui, rect: egui::Rect, opacity: u32) {
        let (Some(axis), Some(node)) = (self.translate_gizmo.axis(), self.translate_gizmo.anchor()) else {
            self.clear_move_distances(ui.ctx());
            return;
        };
        if !self.translate_gizmo.exact_axis() {
            self.clear_move_distances(ui.ctx());
            return;
        }
        // The drag's own frame, which is the piece's when the window asks for its axes (U152): the
        // fields measure the gap the hand travels and the capture's line lies in that frame's plane.
        let Some(frame) = self.translate_gizmo.axis_frame() else {
            self.clear_move_distances(ui.ctx());
            return;
        };
        // The carry's own hand is read before the measurement is borrowed: the card hangs from it.
        let hand = self.carry_hand();
        if self
            .move_distances
            .as_ref()
            .is_none_or(|measured| measured.node != node || measured.axis != axis || measured.frame != frame)
        {
            self.distance_fields.dismiss(ui.ctx());
            self.move_distances = self.measure_move(node, axis, frame);
        }
        let Some(measure) = self.move_distances.as_mut() else {
            self.tool_card_rect = None;
            return;
        };
        let direction = frame.axis(axis);
        let delta = self.translate_gizmo.drag_delta().dot(direction);
        let low = measure.start_low + delta;
        let high = low + measure.extent;
        let capture = self.translate_gizmo.capture();
        let (wall_low, wall_high) = captured_walls(measure, capture);
        measure.distances.sync(wall_low, wall_high, low, high);
        let low_face = measure.low_face + direction * delta;
        let high_face = measure.high_face + direction * delta;
        // The snap moved the piece on its own, so it draws the surface the face landed on as
        // depth-tested scene markers.
        if let Some(capture) = capture {
            let centre = match capture.end {
                model::SnapEnd::Low => low_face,
                model::SnapEnd::High => high_face,
            };
            let [r, g, b, a] = ui::theme::helper(ui).to_srgba_unmultiplied();
            let ink = [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, f32::from(a) / 255.0];
            let (first, second) = measure.frame.beside(axis);
            let half = measure.size * 0.5;
            for (unit, reach) in [(first, half.dot(first)), (second, half.dot(second))] {
                let end = unit * (reach + CAPTURE_OVERHANG_MM);
                self.capture_segments.push((centre - end, centre + end, ink));
            }
        }
        // The walls stay where the start measurement found them; only the faces travel.
        let low_wall_point = measure.wall_low.map(|wall| measure.low_face + direction * (wall - measure.start_low));
        let high_wall_point =
            measure.wall_high.map(|wall| measure.high_face + direction * (wall - (measure.start_low + measure.extent)));
        // The hand is where the maker sees the pointer, and after a camera gesture it is the carry's
        // own square and not the system pointer (X69, ADR 0156).
        let pointer = hand.or_else(|| ui.input(|input| input.pointer.hover_pos()));
        let mut placements = Vec::new();
        for (side, face, wall_point) in
            [(Side::Low, low_face, low_wall_point), (Side::High, high_face, high_wall_point)]
        {
            let Some(wall_point) = wall_point else {
                continue;
            };
            // An axis that points at the eye has no run on screen: the arrow would be a dot, so the
            // scene draws neither the gap nor its field (N26) and the piece's own placement is the
            // number left — the card in the inspector follows the hand (U137). The probe answered
            // both faces of one box, so both sides take this answer.
            if gizmo_math::travel_frame(self.scene.camera, rect, face, axis).is_none() {
                continue;
            }
            let (Some(face_screen), Some(wall_screen)) = (
                gizmo_math::screen_point(self.scene.camera, rect, face),
                gizmo_math::screen_point(self.scene.camera, rect, wall_point),
            ) else {
                continue;
            };
            // The gap under the hand is the one lit; a pointer elsewhere in the room leaves the
            // dimension dim, so two numbers never shout over the model (N26).
            let lit = pointer.is_some_and(|pointer| distance_to_run(pointer, face_screen, wall_screen) <= GAP_REACH);
            self.dimensions.push(Dimension {
                from: face_screen,
                to: wall_screen,
                world_from: face,
                world_to: wall_point,
                lit,
            });
            placements.push(FieldPlacement { side, position: face_screen + (wall_screen - face_screen) * 0.5 });
        }
        // Both layouts of the move are the same one now (U128): the field sits in the middle of
        // the arrow that measures its gap — carried or held, there is no card to chase. The plate
        // takes no pointer, which is why a press over it is still the click that puts the piece down
        // (X66, ADR 0161).
        let outcome = self.distance_fields.show_in_scene(ui, &mut measure.distances, &placements, rect, opacity);
        self.tool_card_rect = None;
        self.distance_plates = outcome.plates;
        if let Some(message) = self.distance_fields.error() {
            self.last_error = Some(message.text(ui::language(ui.ctx())).to_owned());
        }
        if outcome.changed {
            ui.ctx().request_repaint();
        }
    }

    /// Drops the translate drag's measurement and its fields.
    fn clear_move_distances(&mut self, ctx: &egui::Context) {
        if self.move_distances.take().is_some() {
            self.distance_fields.dismiss(ctx);
            self.tool_card_rect = None;
        }
    }

    /// The thickness a filled part takes: the scene's default board, or the first catalogue board.
    fn fill_thickness(&self) -> Option<Length> {
        self.session.default_panel_board().map(|board| board.thickness)
    }

    /// Creates the ghost's part through one `panel.create`, class included.
    ///
    /// The parameters are the ghost's own size and placement, so the part the maker sees is exactly
    /// the part the history records, and the command is the only write of the gesture. The tool
    /// stays armed, because a piece usually needs several posts.
    fn create_fill(&mut self, lang: ui::Lang) -> Result<(), String> {
        let arm = self.editor.fill_arm().ok_or_else(|| "The empty-space tool is not armed.".to_owned())?;
        let ghost = self
            .fill_gizmo
            .ghost()
            .cloned()
            .ok_or_else(|| "Point at the empty space inside the open product.".to_owned())?;
        let name = arm.class.label().map_or_else(|| Message::ToolPanel.text(lang), |label| label.text(lang)).to_owned();
        self.editor
            .create_panel_sized(
                &mut self.session,
                ghost.parent,
                name,
                ghost.nominal_size,
                ui::PanelShape {
                    kind: ghost.kind,
                    outline: Some(ghost.outline.clone()),
                    bevels: ghost.bevels.clone(),
                    trims: ghost.trims,
                    bend: None,
                },
                ghost.placement,
                Some(arm.class),
            )
            .map(|_| ())
    }

    /// Draws the armed tool's card at the pointer and applies what it asked for (ADR 0119).
    ///
    /// A box's height and a pull's height are the two tools whose parameters sit at the hand: the
    /// card's field drives the preview live, its ✓ commits it with a single command and its ✕ drops
    /// it, and a number that leaves the field's range is refused by the field itself, so the preview
    /// keeps the last height the document could hold. A niche's two gaps draw the same card from
    /// `update_fill`, and the inspector draws the same rows from the same draft.
    fn show_tool_card(&mut self, ui: &mut egui::Ui, viewport: egui::Rect, pointer: Option<egui::Pos2>, opacity: u32) {
        self.editor.retain_array(self.session.project());
        let Some(mut view) = self.card_view(ui::language(ui.ctx())) else {
            // Another mode owns the card this frame — a niche's two gaps were drawn by `update_fill`
            // — and the rectangle is not this path's to clear.
            return;
        };
        let anchor = self.card_anchor(pointer);
        // An extrusion's pull takes the keyboard when it appears, so its height can be typed without
        // a click; the flag is cleared by the read so the field never holds the focus against the
        // next press. A frame's pull does not: its height is what the hand pulls, and a focused field
        // owns the number instead of the pointer (`update_box`, ADR 0119).
        let focus = self.extrude_gizmo.take_focus().then(|| {
            if self.extrude_gizmo.cone_step() == Some(crate::extrude_gizmo::ConeStep::TopRadius) {
                ToolParam::TopRadius
            } else {
                ToolParam::Height
            }
        });
        let edit = self.session.edit_scope();
        let (reported, rect) = tool_card::show_with_edit(ui, viewport, anchor, &mut view, focus, opacity, Some(edit));
        // A press on the card is chrome, exactly like a press on a panel: the card floats over the
        // scene, so its rectangle is handed to the viewport's own hit test next frame.
        self.tool_card_rect = Some(rect);
        self.apply_tool_outcome(ui.ctx(), reported);
    }

    /// The point the card hangs from: where the hand was when the card opened, and nothing else.
    ///
    /// A card that followed the pointer would slide away from the hand reaching for its field — and
    /// a hand can never catch a surface that moves with it — so the anchor is taken once, when the
    /// card first draws, and kept until the card closes. It is the rule `egui` applies to a tooltip
    /// and the one the context menu relies on: a floating surface must not move while it is used.
    fn card_anchor(&mut self, pointer: Option<egui::Pos2>) -> egui::Pos2 {
        if let Some(anchor) = self.tool_card_anchor {
            return anchor;
        }
        let pointer = pointer.or_else(|| self.scene_rect.map(|rect| rect.center())).unwrap_or_default();
        self.tool_card_anchor = Some(pointer);
        pointer
    }

    /// The view of the tool whose parameters are dragged at the hand, if one is running.
    ///
    /// The frame's reserved height and the pull's height are the two tools this surface draws; a
    /// niche's gaps are drawn by `update_fill` from the same [`Distances`], and every tool reaches
    /// the inspector through [`Self::tool_view`].
    fn height_view(&self) -> Option<ToolView> {
        if let Some(draft) = self.editor.box_draft().cloned() {
            let maximum = box_gizmo::MAX_SIDE_MM as f64;
            // A frame's pull is the height it reserves, not a solid's edge (ADR 0101), and its plate
            // is the pull's own: `H`, no unit, no button pair, Enter and Escape the commit and the
            // cancel — one plate for the frame and the solid it is drawn with (N19, U104).
            let range = box_gizmo::MIN_SIDE_MM as f64..=maximum;
            return Some(ToolView::pull(draft.height().millimetres_f64(), range, 3));
        }
        self.extrude_gizmo.object()?;
        let height = self.extrude_gizmo.height()?;
        let maximum = (model::MAX_CONTOUR_COORDINATE.micrometres() / 1_000) as f64;
        // A cone walks one number at a time: H for the height, then R for the top radius, with zero
        // reaching the sharp apex as the bottom of R's range (ADR 0141). Every other pull draws H.
        if self.extrude_gizmo.cone_step() == Some(crate::extrude_gizmo::ConeStep::TopRadius) {
            let top = self.extrude_gizmo.top().unwrap_or(Length::ZERO);
            return Some(ToolView::lettered(ToolParam::TopRadius, "R", top.millimetres_f64(), 0.0..=maximum, 3));
        }
        let range = crate::extrude_gizmo::MIN_HEIGHT_MM..=maximum;
        // A pull's card is a number, not a dialog: `H` names it, no unit repeats it and the gesture's
        // own Enter and Escape commit and cancel, so the field is the only control it draws (U104).
        Some(ToolView::pull(height.millimetres_f64(), range, 3))
    }

    /// The view the card at the pointer draws: a tool's numbers, or a draft's or a contour edit's own
    /// commit row (U115).
    ///
    /// A running draft and a live contour edit ask for no number, so their card is one row that
    /// names the tool and holds its accept and its drop: the bar reported those two as buttons, and
    /// the hand that is drawing should not travel to the window's bottom edge to finish. The
    /// inspector keeps the numbers it already mirrors — `tool_view` — and gains no button row.
    ///
    /// The card prints words, so it is built in the person's language: an armed boolean names the
    /// base its result is born in under the operation's name (X99).
    /// The insertion tool's card: the record, its warning when the library holds no model, the
    /// phantom/wait choice and any surface refusal.
    fn insert_view(&self, arm: &ui::InsertArm, options: Vec<(model::ItemId, String)>, lang: ui::Lang) -> ToolView {
        let name = arm.item.and_then(|item| options.iter().find(|(id, _)| *id == item).map(|(_, name)| name.clone()));
        let choices = if !arm.fitting && arm.missing_model {
            vec![ui::ToolChoice {
                label: Some(Message::ToolMissingModel),
                options: vec![Message::InsertPlacePhantom, Message::InsertWaitForModel],
                chosen: match arm.on_missing_model {
                    OnMissingModel::Phantom => 0,
                    OnMissingModel::Refuse => 1,
                },
            }]
        } else {
            Vec::new()
        };
        let note = if !arm.fitting && arm.missing_model {
            Some(
                Message::InsertMissingModel
                    .with(lang, [name.unwrap_or_else(|| Message::InsertNoRecord.text(lang).to_owned())]),
            )
        } else {
            self.editor.insert_refusal(lang)
        };
        ToolView {
            title: Some(if arm.fitting { Message::CmdCreateFitting } else { Message::CmdInsertRecord }),
            choices,
            records: Some(ui::ToolRecordRow { label: Message::FieldRecord, options, chosen: arm.item }),
            rows: Vec::new(),
            toggle: None,
            commit: ui::ToolCommit::Gesture,
            note,
        }
    }

    /// The records the insertion card lists: only fitting catalogue records for the fitting arm,
    /// all catalogue records and interior assets for the general insert (U251).
    fn insert_options(&self, fitting: bool) -> Vec<(model::ItemId, String)> {
        if fitting {
            self.session
                .catalogue()
                .items()
                .filter(|item| {
                    item.class()
                        .and_then(|class| class.traits())
                        .is_some_and(|traits| traits.level() == model::Level::Fitting)
                })
                .map(|item| (item.id(), item.name().to_owned()))
                .collect()
        } else {
            let mut options: Vec<(model::ItemId, String)> =
                self.session.catalogue().items().map(|item| (item.id(), item.name().to_owned())).collect();
            options.extend(self.session.interior().assets().map(|asset| (asset.id(), asset.name().to_owned())));
            options
        }
    }

    pub(crate) fn card_view(&self, lang: ui::Lang) -> Option<ToolView> {
        if let Some(arm) = self.editor.array_arm() {
            return Some(Self::array_view(arm));
        }
        if let Some(view) = self.height_view() {
            return Some(view);
        }
        if let Some(arm) = self.editor.loft_arm() {
            // The loft card lists the sections in order and the two end closures, and draws only
            // once a body is on screen (a check that would store nothing is worse than no check,
            // ADR 0077).
            if !arm.is_ready() {
                return None;
            }
            let ends = arm.ends();
            let choices = vec![
                Self::loft_end_choice(Message::ProfileStart, ends.start),
                Self::loft_end_choice(Message::ProfileEnd, ends.end),
            ];
            return Some(
                ToolView::actions(
                    Some(Message::ToolLoft),
                    ui::ToolCommit::Pair { apply: Message::ApplyEnter, cancel: Message::CancelEsc },
                )
                .with_choices(choices)
                .with_note(arm.note(self.session.project(), lang)),
            );
        }
        if let Some(arm) = self.editor.sweep_arm() {
            // A sweep asks for no number before its commit: its card is the tool's word, the two
            // drawings it will consume, and the ✓/✕ pair, and it draws only once a body is on screen
            // (a check that answers with a refusal is worse than no check, ADR 0077).
            if !arm.is_ready() {
                return None;
            }
            return Some(
                ToolView::actions(
                    Some(Message::ToolSweep),
                    ui::ToolCommit::Pair { apply: Message::ApplyEnter, cancel: Message::CancelEsc },
                )
                .with_note(arm.note(self.session.project(), lang)),
            );
        }
        if let Some(draft) = self.editor.points() {
            // The class is chosen before the first click and the ring's finish stays at the hand:
            // the three-point method commits on its own third click, so its card holds the class
            // alone, and a refused click leaves its sentence under the row (U126, ADR 0239).
            return Some(Self::points_view(draft, lang));
        }
        if let Some(draft) = self.editor.drilling() {
            // The drill's card is its two bores: the chips say whether each one is wanted and how far
            // it travels, and the numbers are the ones the second click stores (K10, ADR 0272).
            return Some(draft.view(Message::ToolDrill, lang));
        }
        if let Some(arm) = self.editor.insert_arm() {
            // The insertion's card is the record it places: chosen once, the click places it, and the
            // arm keeps it for the next one (O14). A record whose box the directory never measured is
            // still a record, so the row draws and the ghost is the point alone.
            let options = self.insert_options(arm.fitting);
            return Some(self.insert_view(arm, options, lang));
        }
        if let Some(draft) = self.editor.drawing() {
            // A draft the commit would refuse draws no card: a check that answers with a refusal is
            // worse than no check, and the bar still says what the tool waits for. The draft's own
            // reading is the rule, so the card and the commit cannot disagree (ADR 0077).
            if !draft.is_complete() {
                return None;
            }
            if let ui::DrawIntent::Cutout(panel) = self.editor.drawing_intent() {
                return self.cutout_view(panel, lang);
            }
            return Some(ToolView::actions(
                Some(draft.tool().label()),
                ui::ToolCommit::Pair { apply: Message::FinishEnter, cancel: Message::CancelEsc },
            ));
        }
        if let Some(arm) = self.editor.boolean_arm() {
            // A boolean asks for no number: its card is the operation's name and the ✓/✕ pair, and
            // it draws only once a result is on screen, because a check that answers with a refusal
            // is worse than no check (ADR 0077).
            if !arm.is_ready() {
                return None;
            }
            return Some(
                ToolView::actions(
                    Some(arm.label()),
                    ui::ToolCommit::Pair { apply: Message::ApplyEnter, cancel: Message::CancelEsc },
                )
                .with_note(arm.base_note(self.session.project(), lang)),
            );
        }
        self.editor.contour_edit()?;
        // The corner's motion is the one method of the contour edit: free, or along the segment the
        // corner starts, and the switch names the state the next drag takes (ADR 0075, U115).
        let along = self.contour_gizmo.along();
        Some(ToolView {
            title: Some(Message::ContourEdit),
            choices: Vec::new(),
            records: None,
            rows: Vec::new(),
            toggle: Some(ui::ToolToggle {
                words: if along { Message::AlongContour } else { Message::FreeMove },
                on: along,
            }),
            commit: ui::ToolCommit::Pair { apply: Message::ApplyEnter, cancel: Message::CancelEsc },
            note: None,
        })
    }

    /// The standalone array tool's card: counts, spacing, mode and the one action (U222).
    fn array_view(arm: &ui::ArrayArm) -> ToolView {
        let count_max = model::MAX_ARRAY_MEMBERS as f64;
        let spacing_max = model::MAX_ARRAY_SPACING.micrometres() as f64 / 1_000.0;
        let counts = arm.counts();
        let spacing = arm.spacing_mm();
        let count_row = |label: Message, param: ToolParam, value: u32| ui::ToolRow {
            param,
            label: Some(ui::FieldLabel::Word(label)),
            value: f64::from(value),
            unit: "",
            range: 1.0..=count_max,
            decimals: 0,
            locked: false,
            disabled: false,
            centre: false,
        };
        let spacing_row = |label: Message, param: ToolParam, value: f64| ui::ToolRow {
            param,
            label: Some(ui::FieldLabel::Word(label)),
            value,
            unit: "mm",
            range: -spacing_max..=spacing_max,
            decimals: 3,
            locked: false,
            disabled: false,
            centre: false,
        };
        let rows = vec![
            count_row(Message::ArrayCountX, ToolParam::ArrayCountX, counts.first().copied().unwrap_or(1)),
            count_row(Message::ArrayCountY, ToolParam::ArrayCountY, counts.get(1).copied().unwrap_or(1)),
            count_row(Message::ArrayCountZ, ToolParam::ArrayCountZ, counts.get(2).copied().unwrap_or(1)),
            spacing_row(Message::ArraySpacingX, ToolParam::ArraySpacingX, spacing.first().copied().unwrap_or(0.0)),
            spacing_row(Message::ArraySpacingY, ToolParam::ArraySpacingY, spacing.get(1).copied().unwrap_or(0.0)),
            spacing_row(Message::ArraySpacingZ, ToolParam::ArraySpacingZ, spacing.get(2).copied().unwrap_or(0.0)),
        ];
        let chosen = match arm.mode() {
            ArrayMode::Copies => 0,
            ArrayMode::Linked => 1,
        };
        let choices = vec![ui::ToolChoice {
            label: Some(Message::ArrayMode),
            options: vec![Message::ArrayModeCopies, Message::ArrayModeLinked],
            chosen,
        }];
        let apply = if arm.is_editing() { Message::CmdConvertArrayToObjects } else { Message::CmdCreateArray };
        ToolView {
            title: Some(Message::ToolArray),
            choices,
            records: None,
            rows,
            toggle: None,
            commit: ui::ToolCommit::Action { apply, cancel: Message::Close },
            note: None,
        }
    }

    /// Runs the array tool's action: create on a source or bake on a controller, in one command.
    fn commit_array_tool(&mut self, lang: ui::Lang) -> Result<(), String> {
        let Some(arm) = self.editor.array_arm().cloned() else {
            return Ok(());
        };
        if let Some(controller) = arm.controller() {
            let params = serde_json::to_value(NodeArrayConvertToObjects { node: controller })
                .map_err(|error| format!("could not encode the array conversion: {error}"))?;
            self.session.dispatch(NODE_ARRAY_CONVERT_TO_OBJECTS_ID, &params).map_err(|error| error.to_string())?;
            let source = arm.source();
            self.editor.cancel_array();
            if self.session.project().contains_node(source) {
                self.editor.select_node(Some(source));
            }
            return self.refresh();
        }
        let params = serde_json::to_value(NodeArrayCreate {
            node: arm.source(),
            counts: arm.counts(),
            spacing: arm.spacing(),
            mode: arm.mode(),
        })
        .map_err(|error| format!("could not encode the array: {error}"))?;
        let outcome = self.session.dispatch(NODE_ARRAY_CREATE_ID, &params).map_err(|error| error.to_string())?;
        let Some(controller) = outcome.created_id() else {
            return Ok(());
        };
        self.editor.select_node(Some(controller));
        self.editor.arm_array(self.session.project(), controller).map_err(|message| message.text(lang).to_owned())?;
        self.refresh()
    }

    /// Applies one array tool frame's edits, mode pick and action to the arm or the document.
    fn apply_array_outcome(&mut self, ctx: &egui::Context, reported: &ToolOutcome) -> Result<(), String> {
        let Some(mut arm) = self.editor.array_arm().cloned() else {
            return Ok(());
        };
        let lang = ui::language(ctx);
        let mut edited = false;
        for edit in &reported.edits {
            match edit.param {
                ToolParam::ArrayCountX | ToolParam::ArrayCountY | ToolParam::ArrayCountZ => {
                    let axis = match edit.param {
                        ToolParam::ArrayCountX => 0,
                        ToolParam::ArrayCountY => 1,
                        _ => 2,
                    };
                    let value = edit.value.round().clamp(1.0, model::MAX_ARRAY_MEMBERS as f64) as u32;
                    arm.set_count(axis, value);
                    edited = true;
                }
                ToolParam::ArraySpacingX | ToolParam::ArraySpacingY | ToolParam::ArraySpacingZ => {
                    let axis = match edit.param {
                        ToolParam::ArraySpacingX => 0,
                        ToolParam::ArraySpacingY => 1,
                        _ => 2,
                    };
                    let Some(length) = Length::from_millimetres_f64(edit.value) else {
                        return Err(Message::LengthErrorOutOfRange.text(lang).to_owned());
                    };
                    arm.set_spacing(axis, length);
                    edited = true;
                }
                _ => {}
            }
        }
        let mut picked = false;
        if let Some(pick) = reported.pick
            && pick.row == 0
        {
            arm.set_mode(if pick.option == 1 { ArrayMode::Linked } else { ArrayMode::Copies });
            picked = true;
        }
        if edited || picked {
            if let Some(controller) = arm.controller() {
                let params = serde_json::to_value(NodeArraySet {
                    node: controller,
                    counts: arm.counts(),
                    spacing: arm.spacing(),
                    mode: arm.mode(),
                })
                .map_err(|error| format!("could not encode the array: {error}"))?;
                let scope = reported.edits.iter().find_map(|edit| edit.scope);
                if let Some(scope) = scope {
                    self.session.dispatch_in(scope, NODE_ARRAY_SET_ID, &params).map_err(|error| error.to_string())?;
                } else {
                    self.session.dispatch(NODE_ARRAY_SET_ID, &params).map_err(|error| error.to_string())?;
                }
                self.refresh()?;
            } else {
                self.editor.set_array_arm(arm);
            }
            ctx.request_repaint();
        }
        match reported.action {
            Some(ToolAction::Apply) => self.commit_array_tool(lang)?,
            Some(ToolAction::Cancel) => {
                self.editor.cancel_array();
                ctx.request_repaint();
            }
            None => {}
        }
        Ok(())
    }

    /// The by-points card: the class the board will carry and, for a ring, its finish.
    ///
    /// The three-point method builds its board on the third click, so its card asks for nothing but
    /// the class; the ring is open-ended, so its card offers the finish — and only once there are
    /// enough points, because a check that answers with a refusal is worse than none (ADR 0077,
    /// U126). The class row is a menu the maker reads before the click: the plane's own role, or one
    /// of the three roles by name (ADR 0239).
    fn points_view(draft: &ui::PointsDraft, lang: ui::Lang) -> ToolView {
        let bent = draft.method() == ui::PanelPoints::Bent;
        let finish = !draft.method().commits_on_click() && draft.is_finished();
        ToolView {
            title: Some(if bent { Message::ToolBentPanel } else { Message::ToolPanelPoints }),
            choices: if bent { Vec::new() } else { vec![Self::points_class_row(draft)] },
            records: None,
            rows: Vec::new(),
            toggle: None,
            commit: if finish {
                ui::ToolCommit::Pair { apply: Message::FinishEnter, cancel: Message::CancelEsc }
            } else {
                ui::ToolCommit::Gesture
            },
            note: draft
                .refusal()
                .map(|message| message.text(lang).to_owned())
                .or_else(|| bent.then(|| Message::BentPointsHint.text(lang).to_owned())),
        }
    }

    /// The row of a fill's count: the number the maker typed, or what the row holds.
    fn count_row(count: Option<usize>, planned: Option<usize>) -> ui::ToolRow {
        ui::ToolRow {
            param: ui::ToolParam::Count,
            label: Some(ui::FieldLabel::Symbol("×")),
            value: count.unwrap_or(planned.unwrap_or(1)) as f64,
            unit: "",
            range: 1.0..=9_999.0,
            decimals: 0,
            locked: false,
            disabled: false,
            centre: false,
        }
    }

    /// One end-closure row of the loft card: capped (the default) or collapsed to the centroid.
    fn loft_end_choice(caption: Message, end: model::SweepEnd) -> ui::ToolChoice {
        ui::ToolChoice {
            label: Some(caption),
            options: vec![Message::SweepEndCap, Message::SweepEndCollapse],
            chosen: if end == model::SweepEnd::Collapse { 1 } else { 0 },
        }
    }

    /// The class row of the by-points card: the plane's role first, then the three roles by name.
    fn points_class_row(draft: &ui::PointsDraft) -> ui::ToolChoice {
        let chosen = draft
            .class()
            .and_then(|class| ui::FILL_CLASSES.iter().position(|other| *other == class))
            .map_or(0, |index| index + 1);
        ui::ToolChoice {
            label: None,
            options: vec![Message::PanelPointsFromPlane, Message::ToolPost, Message::ToolShelf, Message::ToolWall],
            chosen,
        }
    }

    /// The class a press on the by-points card names: `None` gives the role back to the plane.
    fn points_class(pick: ui::ToolPick) -> Option<ClassCode> {
        ui::FILL_CLASSES.get(pick.option.checked_sub(1)?).copied()
    }

    /// Every armed tool's parameters, as the inspector mirrors them (ADR 0119).
    ///
    /// The same rows the card draws, built from the same draft: a box's height, a pull's height, or
    /// the two gaps of a niche. Two surfaces read one draft, so they cannot show two numbers for one
    /// face. A move's two gaps are deliberately absent: its numbers stand on the arrows that measure
    /// them, one field in the middle of each run (ADR 0161, ADR 0278), so the inspector mirrors a
    /// tool that types a number and not a hand carrying a piece — while a piece is in hand the
    /// inspector shows the piece's own placement, live (U137).
    pub(crate) fn tool_view(&self, lang: ui::Lang) -> Option<ToolView> {
        if let Some(arm) = self.editor.array_arm() {
            return Some(Self::array_view(arm));
        }
        if let Some(height) = self.height_view() {
            return Some(height);
        }
        if let Some(draft) = self.editor.points() {
            return Some(Self::points_view(draft, lang));
        }
        if let Some(draft) = self.editor.drilling() {
            // The same rows the card at the pointer draws, from the same draft (ADR 0119).
            return Some(draft.view(Message::ToolDrill, lang));
        }
        if let Some(arm) = self.editor.insert_arm() {
            // The record in hand is the card's own question: the catalogue is the list, and the
            // chosen one is what the click places (O14). No number: a record knows its own size.
            let options = self.insert_options(arm.fitting);
            return Some(self.insert_view(arm, options, lang));
        }
        if let Some(draft) = self.editor.drawing()
            && draft.is_complete()
            && let ui::DrawIntent::Cutout(panel) = self.editor.drawing_intent()
        {
            return self.cutout_view(panel, lang);
        }
        if self.editor.fill_arm().is_some() {
            // A front laid over the frame decides its own depth, so it has no number at all; the
            // fill's choices are the operation's own menu and never a row of this card (U128).
            if self.fill_mount().is_overlay() {
                return None;
            }
            let mut rows = self.distances.as_ref()?.rows();
            // A row's count is not a distance: it stands beside the hand in the scene and is mirrored
            // here, where the words are, so a maker who prefers the panel types it there (U128).
            if self.editor.panel_build().spread.is_even()
                && let Some(row) = self.fill_gizmo.row()
            {
                rows.push(Self::count_row(row.count, row.plan.as_ref().ok().map(|plan| plan.count)));
            }
            return Some(ToolView {
                title: Some(Message::ToolPanel),
                choices: Vec::new(),
                records: None,
                rows,
                toggle: None,
                commit: ui::ToolCommit::Gesture,
                note: None,
            });
        }
        None
    }

    /// The armed cutout tool's card: its through/blind choice and, for a blind cutout, its depth
    /// (X185). The choice and number are view state until the one `panel.cutout.cut` commit.
    fn cutout_view(&self, panel: Id, lang: ui::Lang) -> Option<ToolView> {
        let board = self.session.project().panel(panel)?;
        let thickness = board
            .geometry_with_fallbacks()
            .map(|geometry| geometry.thickness())
            .unwrap_or_else(|_| board.last_known_thickness());
        let depth = self.editor.cutout_depth();
        let blind = matches!(depth, model::CutoutDepth::Blind { .. });
        let mut rows = Vec::new();
        if let model::CutoutDepth::Blind { depth } = depth {
            let max = (thickness.micrometres().saturating_sub(1)).max(1) as f64 / 1_000.0;
            rows.push(ui::ToolRow {
                param: ToolParam::CutoutDepth,
                label: Some(ui::FieldLabel::Word(Message::Depth)),
                value: depth.millimetres_f64(),
                unit: "mm",
                range: 0.001..=max,
                decimals: 3,
                locked: false,
                disabled: false,
                centre: false,
            });
        }
        let note = blind.then(|| Message::CutoutBlindDepthLimit.with(lang, [thickness.millimetres_text()]));
        Some(ToolView {
            title: Some(Message::CutoutByContour),
            choices: vec![ui::ToolChoice {
                label: Some(Message::Depth),
                options: vec![Message::Through, Message::Blind],
                chosen: usize::from(blind),
            }],
            records: None,
            rows,
            toggle: None,
            commit: ui::ToolCommit::Pair { apply: Message::FinishEnter, cancel: Message::CancelEsc },
            note,
        })
    }

    /// The phantom's own keys: `R` turns the line round and the arrows step its mouth along the
    /// face's two edges, one millimetre or thirty-two with Shift held (U132).
    ///
    /// A free segment has no plane, so it takes none of them: its axis is the second click's.
    fn drill_phantom_keys(&mut self, ui: &egui::Ui) {
        let Some(draft) = self.editor.drilling_mut() else {
            return;
        };
        if draft.plane().is_none() {
            return;
        }
        let (flip, steps, large) = ui.input(|input| {
            (
                input.key_pressed(egui::Key::R),
                [
                    input.key_pressed(egui::Key::ArrowRight),
                    input.key_pressed(egui::Key::ArrowLeft),
                    input.key_pressed(egui::Key::ArrowUp),
                    input.key_pressed(egui::Key::ArrowDown),
                ],
                input.modifiers.shift,
            )
        });
        let step = if large { ui::EDGE_STEP_LARGE } else { ui::EDGE_STEP };
        let mut moved = flip && draft.flip();
        let [right, left, up, down] = steps;
        moved |= right && draft.step(0, step);
        moved |= left && draft.step(0, Length::from_micrometres(step.micrometres().saturating_neg()));
        moved |= up && draft.step(1, step);
        moved |= down && draft.step(1, Length::from_micrometres(step.micrometres().saturating_neg()));
        if moved {
            ui.ctx().request_repaint();
        }
    }

    /// Takes what a tool's fields committed into the document's armed state.
    ///
    /// The card at the pointer and the inspector's section both end here: a height re-pulls the box
    /// or re-previews the body, and a gap goes through the distance card's own `apply`, so one number
    /// has one refusal whichever surface the maker typed it into. The ✓ and the ✕ are the shell's
    /// own `finish_*`/`cancel_*` paths, so the commit is one command either way.
    pub(crate) fn apply_tool_outcome(&mut self, ctx: &egui::Context, reported: ToolOutcome) {
        for scope in &reported.cancelled {
            self.session.cancel_edit(*scope);
        }
        let mut repull = false;
        if self.editor.array_arm().is_some() {
            if let Err(error) = self.apply_array_outcome(ctx, &reported) {
                self.last_error = Some(error);
            }
            return;
        }
        // The insertion card's record row is the tool's own question: the next click places the record
        // the person chose, and the arm keeps it until another one is picked (O14).
        if let Some(item) = reported.record
            && self.editor.insert_arm().is_some()
        {
            self.editor.set_insert_item(item);
            let fitting = self.editor.insert_arm().is_some_and(|arm| arm.fitting);
            let missing = !fitting && self.session.catalogue().item(item).is_some_and(|record| record.part().is_none());
            self.editor.set_insert_missing_model(missing);
            ctx.request_repaint();
        }
        if let Some(pick) = reported.pick
            && let Some(arm) = self.editor.loft_arm()
        {
            let current = arm.ends();
            let mut ends = current;
            let end = if pick.option == 1 { model::SweepEnd::Collapse } else { model::SweepEnd::Cap };
            match pick.row {
                0 => ends.start = end,
                1 => ends.end = end,
                _ => {}
            }
            if ends != current {
                self.editor.set_loft_ends(ends);
                ctx.request_repaint();
            }
        }
        if let Some(pick) = reported.pick
            && pick.row == 0
            && self.editor.insert_arm().is_some()
        {
            self.editor.set_insert_on_missing(match pick.option {
                1 => OnMissingModel::Refuse,
                _ => OnMissingModel::Phantom,
            });
            ctx.request_repaint();
        }
        if let Some(pick) = reported.pick
            && pick.row == 0
            && let ui::DrawIntent::Cutout(panel) = self.editor.drawing_intent()
            && self.editor.drawing().is_some()
        {
            if pick.option == 1 {
                if !matches!(self.editor.cutout_depth(), model::CutoutDepth::Blind { .. })
                    && let Some(board) = self.session.project().panel(panel)
                {
                    let thickness = board
                        .geometry_with_fallbacks()
                        .map(|geometry| geometry.thickness())
                        .unwrap_or_else(|_| board.last_known_thickness());
                    let half = Length::from_micrometres(thickness.micrometres() / 2);
                    let depth =
                        if half.is_positive() { half } else { Length::from_millimetres(1).unwrap_or(Length::ZERO) };
                    self.editor.set_cutout_depth(model::CutoutDepth::Blind { depth });
                }
            } else {
                self.editor.set_cutout_depth(model::CutoutDepth::Through);
            }
            ctx.request_repaint();
        }
        // A press on the by-points card's class row chooses the role the board will carry; the card
        // has one choice row, so row 0 is the class (U126, ADR 0239).
        if let Some(pick) = reported.pick
            && pick.row == 0
            && self.editor.points().is_some()
        {
            self.editor.set_points_class(Self::points_class(pick));
            ctx.request_repaint();
        }
        // The drill's chip rows are its two bores, in the order the card draws them — the main one
        // first — and the option is the state the maker chose (K10, U131).
        if let Some(pick) = reported.pick
            && let Some(draft) = self.editor.drilling_mut()
            && let Some(kind) = ui::BoreKind::from_index(pick.option)
            && draft.set_kind_by_row(pick.row, kind)
        {
            ctx.request_repaint();
        }
        // The contour edit's one method is a switch, not a number: its press flips the motion the
        // next drag takes and writes nothing (U115).
        if reported.toggle && self.editor.contour_edit().is_some() {
            self.contour_gizmo.toggle_along();
            ctx.request_repaint();
        }
        for edit in &reported.edits {
            // A row's count is its own number: it spreads the boards without writing anything, and
            // it is read by whichever surface the maker typed it into — the plate in the scene or
            // the inspector's row (U128).
            if edit.param == ToolParam::Count
                && let Some(arm) = self.editor.fill_arm()
            {
                let typed = edit.value.round().clamp(1.0, 9_999.0) as usize;
                let (start, gap) = self
                    .distances
                    .as_ref()
                    .map_or((None, None), |measured| (measured.pinned_start(), measured.pinned_gap()));
                self.fill_gizmo.plan_row(model::free_axis(arm.fill), start, gap, Some(typed), self.fill_gizmo.auto());
                ctx.request_repaint();
                continue;
            }
            // The drawn cutout's blind depth is view state until the contour closes and commits
            // (X185): the field changes the armed tool, never the document on its own.
            if edit.param == ToolParam::CutoutDepth
                && self.editor.drawing().is_some()
                && matches!(self.editor.drawing_intent(), ui::DrawIntent::Cutout(_))
            {
                if edit.value.is_finite() {
                    let micrometres = (edit.value * 1_000.0).round();
                    if micrometres >= 1.0 && micrometres <= i64::MAX as f64 {
                        let depth = Length::from_micrometres(micrometres as i64);
                        if depth.is_positive() {
                            self.editor.set_cutout_depth(model::CutoutDepth::Blind { depth });
                        }
                    }
                }
                ctx.request_repaint();
                continue;
            }
            // The line's own length is a number of the card too: it is how long the segment a maker
            // sees is, and it is born as long as the main bore is deep (U131).
            if edit.param == ToolParam::LineLength
                && let Some(draft) = self.editor.drilling_mut()
            {
                let Some(next) = Length::from_millimetres(edit.value.round() as i64) else {
                    continue;
                };
                if let Err(error) = draft.set_length(next) {
                    self.last_error = Some(error.message().text(ui::language(ctx)).to_owned());
                }
                ctx.request_repaint();
                continue;
            }
            // Where the phantom's mouth stands on the face is a number of the card too: a typed
            // offset moves the mouth by the difference, so the hand and the field name one place
            // (U132).
            if matches!(edit.param, ToolParam::FirstOffset | ToolParam::SecondOffset)
                && let Some(draft) = self.editor.drilling_mut()
            {
                let Some(next) = Length::from_millimetres(edit.value.round() as i64) else {
                    continue;
                };
                let axis = usize::from(edit.param == ToolParam::SecondOffset);
                draft.set_offset(axis, next);
                ctx.request_repaint();
                continue;
            }
            // The drill's numbers are its two bores: a diameter and, for a blind bore, its depth.
            // A number the document cannot hold is a sentence and not a stored field (K10).
            if matches!(
                edit.param,
                ToolParam::NearDiameter | ToolParam::NearDepth | ToolParam::FarDiameter | ToolParam::FarDepth
            ) && let Some(draft) = self.editor.drilling_mut()
            {
                let Some(next) = Length::from_millimetres(edit.value.round() as i64) else {
                    continue;
                };
                let diameter = matches!(edit.param, ToolParam::NearDiameter | ToolParam::FarDiameter);
                let bore = match edit.param {
                    ToolParam::NearDiameter | ToolParam::NearDepth => draft.near_mut(),
                    _ => draft.far_mut(),
                };
                let stored = if diameter { bore.set_diameter(next) } else { bore.set_depth(next) };
                if let Err(error) = stored {
                    self.last_error = Some(error.message().text(ui::language(ctx)).to_owned());
                }
                // The main bore's depth is the phantom's line when it is blind, so a typed number
                // moves the line the maker sees with it (U132).
                draft.refresh_axis();
                ctx.request_repaint();
                continue;
            }
            let Some(next) = Length::from_millimetres(edit.value.round() as i64) else {
                continue;
            };
            match edit.param {
                ToolParam::Height => {
                    if self.editor.box_draft().is_some() {
                        if let Err(error) = self.editor.pull_box_height(next) {
                            self.last_error = Some(error.to_string());
                        }
                    } else if self.extrude_gizmo.object().is_some() {
                        self.extrude_gizmo.set_height(next);
                        repull = true;
                    }
                }
                // A cone's taper is the pull's second number: the same card, the same preview, so a
                // typed radius shows the solid without a second gesture (ADR 0141).
                ToolParam::TopRadius => {
                    self.extrude_gizmo.set_top(Some(next));
                    repull = true;
                }
                _ => continue,
            }
            ctx.request_repaint();
        }
        if repull
            && let (Some(object), Some(height), top) =
                (self.extrude_gizmo.object(), self.extrude_gizmo.height(), self.extrude_gizmo.top())
            && let Err(error) = self.preview_extrude(object, height, top)
        {
            self.last_error = Some(error);
        }
        // Clearing the row's count field hands the number back to the hand, the same release the
        // two gap fields do (X171).
        if reported.release == Some(ToolParam::Count)
            && let Some(arm) = self.editor.fill_arm()
        {
            let (start, gap) = self
                .distances
                .as_ref()
                .map_or((None, None), |measured| (measured.pinned_start(), measured.pinned_gap()));
            self.fill_gizmo.plan_row(model::free_axis(arm.fill), start, gap, None, self.fill_gizmo.auto());
            ctx.request_repaint();
        }
        // A gap belongs to whichever gesture measured it: the niche's void. The move's own gaps are
        // dimensioned in the scene and never mirrored, so the two fields here are the fill's, and
        // one number still has one refusal and one pin (ADR 0278).
        let gaps = reported.edits.iter().any(|edit| matches!(edit.param, ToolParam::LowGap | ToolParam::HighGap))
            || reported.release.and_then(Side::of_param).is_some()
            || reported.centre.is_some();
        if gaps && let Some(distances) = self.distances.as_mut() {
            if self.distance_fields.apply(distances, &reported) {
                ctx.request_repaint();
            }
            if let Some(message) = self.distance_fields.error() {
                self.last_error = Some(message.text(ui::language(ctx)).to_owned());
            }
        }
        match reported.action {
            Some(ToolAction::Apply) => {
                if self.editor.loft_arm().is_some() {
                    // The loft card's ✓ is its one command: the body the preview showed lands in
                    // the document and its section drawings are consumed, in one undo entry (F2).
                    if let Err(error) = self.finish_loft(ui::language(ctx)) {
                        self.last_error = Some(error);
                    }
                } else if self.editor.sweep_arm().is_some() {
                    // The sweep card's ✓ is its one command: the body the preview showed lands in
                    // the document and both source drawings are consumed, in one undo entry (F3).
                    if let Err(error) = self.finish_sweep(ui::language(ctx)) {
                        self.last_error = Some(error);
                    }
                } else if self.editor.boolean_arm().is_some() {
                    // A boolean's check is its one command: the result the frame shows becomes an
                    // object and its sources are consumed, all in one undo entry (G3).
                    if let Err(error) = self.commit_boolean(ui::language(ctx)) {
                        self.last_error = Some(error);
                    }
                } else if self.editor.drawing().is_some() {
                    // A draft's check is its finish: the same path the ribbon's *Close* and a click on
                    // the first point end in, so one commit has one home (ADR 0052).
                    if let Err(error) = self.commit_drawing(ui::language(ctx)) {
                        self.last_error = Some(error);
                    }
                } else if self.editor.points().is_some() {
                    // The ring's finish is its one command: the points become the board, and the
                    // tool ends with it (U126).
                    if let Err(error) = self.commit_points(ui::language(ctx)) {
                        self.last_error = Some(error);
                    }
                } else if self.editor.contour_edit().is_some() {
                    // A contour edit's check is its one command: the working copy becomes the panel's
                    // outline, the object's contour or the machining record, as one undo entry.
                    if let Err(error) = self.apply_contour_edit() {
                        self.last_error = Some(error);
                    }
                } else if self.editor.box_draft().is_some() {
                    if let Err(error) = self.finish_box(ui::language(ctx)) {
                        self.last_error = Some(error);
                    }
                } else if let (Some(object), Some(height), top) =
                    (self.extrude_gizmo.object(), self.extrude_gizmo.height(), self.extrude_gizmo.top())
                    && let Err(error) = self.advance_or_finish_extrude(object, height, top, ui::language(ctx))
                {
                    self.last_error = Some(error);
                }
            }
            Some(ToolAction::Cancel) => {
                if self.editor.loft_arm().is_some() {
                    // The loft card's ✕ drops the arm and its preview; nothing reached the document.
                    self.cancel_loft();
                } else if self.editor.sweep_arm().is_some() {
                    // The sweep card's ✕ drops the arm and its preview; nothing reached the document.
                    self.cancel_sweep();
                } else if self.editor.boolean_arm().is_some() {
                    // The cross leaves the boolean and drops its preview, exactly as Escape does:
                    // the pair on the card and the key are one way out, and neither writes.
                    self.cancel_boolean();
                } else if self.editor.drawing().is_some() {
                    // The cross drops the draft and ends the tool; the document never changed.
                    self.cancel_drawing();
                } else if self.editor.points().is_some() {
                    // The cross drops the points and the tool, exactly as Escape does.
                    self.cancel_points();
                } else if self.editor.contour_edit().is_some() {
                    self.cancel_contour_edit();
                } else if self.editor.box_draft().is_some() {
                    self.cancel_box();
                } else {
                    self.cancel_extrude();
                }
            }
            None => {}
        }
    }

    /// Dispatches one `node.placement.set_many` for a finished drag and rebuilds the scene.
    ///
    /// `scope` is the open edit scope of a duplicate carry, so the copy and its placement are one
    /// undo entry (X180); a plain drag passes `None` and writes its own entry.
    fn apply_gizmo_commit(&mut self, commit: PlacementCommit, scope: Option<engine::EditScope>) -> Result<(), String> {
        // Defence in depth: the viewport refuses a locked selection before the drag starts, and the
        // commit refuses it again, so no other path can move a locked node either.
        if let Some(name) = locked_change(self.session.project(), &commit, &self.editor) {
            return Err(format!("{name} is locked. Unlock it in the scene tree to move it."));
        }
        if let Some(contact) = commit.contact {
            let request = contact.place;
            let params = serde_json::to_value(request)
                .map_err(|error| format!("could not encode the contact placement: {error}"))?;
            self.dispatch_gizmo_command(scope, NODE_CONTACT_PLACE_ID, &params)?;
            return self.refresh();
        }
        let request = NodePlacementSetMany {
            // A gesture the document did not measure — the free move and the rotation — writes what
            // it showed; a drag of the object tool is refused where the bodies refuse it (ADR 0180).
            unmeasured: !commit.measured,
            placements: commit
                .changes
                .iter()
                .map(|change| NodePlacement { node: change.node, placement: change.placement })
                .collect(),
        };
        let params =
            serde_json::to_value(request).map_err(|error| format!("could not encode the placement batch: {error}"))?;
        self.dispatch_gizmo_command(scope, NODE_PLACEMENT_SET_MANY_ID, &params)?;
        // The preview already showed the new position; rebuilding here keeps the document, the
        // scene and the inspector in agreement without waiting a frame.
        self.refresh()
    }

    /// Dispatches one placement command, inside an open edit scope when the gesture owns one.
    fn dispatch_gizmo_command(
        &mut self,
        scope: Option<engine::EditScope>,
        id: &str,
        params: &serde_json::Value,
    ) -> Result<(), String> {
        let outcome = match scope {
            Some(scope) => self.session.dispatch_in(scope, id, params),
            None => self.session.dispatch(id, params),
        };
        outcome.map(|_| ()).map_err(|error| error.to_string())
    }

    /// Starts the object-move carry for a just-duplicated copy, or finishes a copy that cannot move.
    ///
    /// The duplicate has already made the copy in the editor's open scope: a movable copy is handed
    /// to the translate gizmo at `pointer`, and a copy with no allowed axis or no mode for it keeps
    /// its own single undo entry without a carry (X180).
    fn arm_duplicate_carry(&mut self, mode: TransformMode, pointer: Option<egui::Pos2>, allow: bool) {
        let Some(request) = self.editor.take_duplicate_carry() else {
            return;
        };
        if self.duplicate_carry.take().is_some() {
            self.translate_gizmo.cancel();
        }
        let movable = self.session.project().move_axes(&[request.node]) != [false, false, false]
            && self.editor.locked_selection(self.session.project()).is_none();
        let Some(at) = pointer.filter(|_| allow && mode == TransformMode::Object && movable) else {
            self.session.end_edit();
            return;
        };
        self.translate_gizmo.grab(at);
        self.duplicate_carry = Some(DuplicateCarry {
            scope: request.scope,
            previous_selection: request.previous_selection,
            started: false,
        });
    }

    /// Closes or rolls back a duplicate carry once its object-move hold ends (X180).
    fn settle_duplicate_carry(&mut self) {
        let Some(carry) = self.duplicate_carry.as_mut() else {
            return;
        };
        if self.translate_gizmo.is_following() {
            carry.started = true;
            return;
        }
        if let Some(end) = self.translate_gizmo.take_follow_end() {
            let Some(carry) = self.duplicate_carry.take() else {
                return;
            };
            match end {
                FollowEnd::Placed => {
                    self.session.end_edit();
                    if let Err(error) = self.refresh() {
                        self.last_error = Some(error);
                    }
                }
                FollowEnd::Cancelled => {
                    if self.session.cancel_edit(carry.scope) {
                        self.editor.select_nodes(carry.previous_selection);
                        if let Err(error) = self.refresh() {
                            self.last_error = Some(error);
                        }
                    }
                }
            }
            return;
        }
        if !carry.started && !self.translate_gizmo.has_request() {
            self.duplicate_carry = None;
            self.session.end_edit();
        }
    }

    /// Dispatches one `mesh.vertices.move` for a finished vertex drag and rebuilds the scene.
    fn apply_mesh_commit(&mut self, commit: MeshVertexCommit) -> Result<(), String> {
        let request = MeshVerticesMove {
            object: commit.object,
            moves: commit
                .moves
                .iter()
                .map(|(vertex, position)| MeshVertexMove { vertex: *vertex, position: *position })
                .collect(),
        };
        let params =
            serde_json::to_value(request).map_err(|error| format!("could not encode the vertex batch: {error}"))?;
        self.session.dispatch(MESH_VERTICES_MOVE_ID, &params).map_err(|error| error.to_string())?;
        self.refresh()
    }

    /// Fits the active view on the scene's current bounds.
    ///
    /// The fit camera is computed from the latest evaluation on every press, so *Frame all* follows
    /// objects created or moved since the file opened. Only the active view moves: its direction
    /// and its projection kind stay as the user left them. The fit targets the part of the view the
    /// scene rectangle covers — everything below the floating ribbon — so the scene is never framed
    /// under the strip (U51). The side panels float over that rectangle without narrowing it, so a
    /// fit is unchanged by folding or hiding one (U72).
    pub(crate) fn frame_all(&mut self) {
        self.frame_bounds(self.scene_bounds);
    }

    /// Fits the active view to `bounds` — the whole scene for *Frame all*, one node for a caller that
    /// holds its box.
    ///
    /// The view rectangle already starts below the ribbon band and the panels never narrow it, so the
    /// fit needs no further narrowing: what is framed lands below the strip (U72).
    pub(crate) fn frame_bounds(&mut self, bounds: Bounds) {
        self.focus_gizmo.reset_pick();
        let fit = match home_camera(bounds) {
            Ok(fit) => fit,
            Err(error) => {
                self.last_error = Some(error);
                return;
            }
        };
        self.layout.active_leaf_mut().frame(fit);
        self.scene.camera = self.active_view_camera();
    }

    /// Returns the active view to *Axonometric* without refitting the scene.
    ///
    /// The familiar angle is not a standard view: it writes yaw and pitch only, so the model does
    /// not move and the view keeps its target, its distance and its projection (ADR 0049).
    pub(crate) fn home_view(&mut self) {
        self.clear_overlay_on_view_action();
        self.focus_gizmo.reset_pick();
        self.layout.active_leaf_mut().home();
        self.scene.camera = self.active_view_camera();
    }

    /// Zooms one view by a step of `points` about the point under the pointer, which keeps that
    /// point where it is.
    ///
    /// The wheel and every drag that zooms go through here: a zoom about the view's centre slides
    /// everything the maker is looking at out from under the pointer, and a piece carried by that
    /// pointer left the hand on every step (X67). The size of the step is [`zoom_factor`]'s: the fine
    /// share while the view holds the scene, a share of the gap once the view stands outside the
    /// scene's own frame, so a camera left far away comes back in a few notches (X120).
    fn zoom_about_pointer(&mut self, leaf: LeafId, viewport: egui::Rect, pointer: egui::Pos2, points: f64) {
        if !self.navigation_allowed(leaf) {
            return;
        }
        let Some(camera) = self.layout.leaf(leaf).map(|leaf| leaf.camera()) else {
            return;
        };
        let fit = self.fit_height().unwrap_or_else(|| camera.visible_height());
        let factor = zoom_factor(points, camera.visible_height(), fit);
        let Some(leaf) = self.layout.leaf_mut(leaf) else {
            return;
        };
        let anchor = gizmo_math::view_plane_point(pointer, viewport, camera);
        leaf.zoom_about(factor, anchor);
    }

    /// The visible height a fit of this scene would show, which is the size the wheel measures from.
    ///
    /// `home_camera` is bounds arithmetic and evaluates nothing, so a wheel frame can ask it for the
    /// scene's own frame on every step (X120). A scene no camera can hold has no frame to measure
    /// from, and `None` leaves the wheel its plain step.
    fn fit_height(&self) -> Option<f64> {
        home_camera(self.scene_bounds).ok().map(|fit| fit.visible_height())
    }

    /// The scene's own frame: the centre of the model and the distance that holds all of it.
    ///
    /// A scene no camera can hold has no frame, and a view asked to centre on it keeps the frame it
    /// has: the fallback is the active view's own camera, so a preset never moves a view to a point
    /// nobody can see (X121).
    fn scene_fit(&self) -> Camera {
        home_camera(self.scene_bounds).unwrap_or_else(|_| self.active_view_camera())
    }

    /// Turns the active view to a standard preset, the way the corner widget and the view menu do.
    ///
    /// The preset writes the camera's direction, its projection and the point it centres on, so this
    /// is view state and no command (ADR 0049); the shell's camera is refreshed here so one entry
    /// point cannot leave the two disagreeing. A standard view centres the scene on the distance
    /// that holds it, unless the person has already framed this view by hand and chosen its size
    /// (X121).
    pub(crate) fn apply_view_preset(&mut self, preset: ui::display::OpeningView) {
        self.clear_overlay_on_view_action();
        self.focus_gizmo.reset_pick();
        let fit = self.scene_fit();
        self.layout.active_leaf_mut().apply_preset(preset, fit);
        self.scene.camera = self.active_view_camera();
    }

    /// Snaps the active leaf to a standard orthographic view, leaving an authored camera view (U188).
    ///
    /// The picker's standard views and the view preset menu both end here; the leaf returns to Free
    /// and takes the standard direction, projection and framing with no document revision.
    fn apply_standard_view(&mut self, preset: ui::display::OpeningView) {
        self.clear_overlay_on_view_action();
        self.focus_gizmo.reset_pick();
        let active = self.layout.active();
        let fit = self.scene_fit();
        if let Some(leaf) = self.layout.leaf_mut(active) {
            leaf.set_camera_mode(CameraMode::Free);
            leaf.apply_preset(preset, fit);
        }
        self.scene.camera = self.active_view_camera();
    }

    /// Switches the active view's projection and refreshes the camera the viewport draws with.
    ///
    /// The ribbon, the Display popover and the corner widget all end here, so the three entry points
    /// cannot disagree. The projection is view state, so this is not a command and leaves no undo
    /// entry (ADR 0049). A view too wide for any distance a perspective camera may stand at is
    /// fitted on the scene instead of being clamped: the fit frame is one both projections show, so
    /// the switch keeps its promise, and the bar says the view was refitted (X120).
    pub(crate) fn toggle_view_projection(&mut self) {
        self.clear_overlay_on_view_action();
        self.focus_gizmo.reset_pick();
        let outcome = self.layout.active_leaf_mut().toggle_projection();
        if outcome.needs_refit() {
            // *Frame all* is the fit every projection can show, and it reports its own refusal: a
            // scene whose bounds no camera can hold leaves the view as it was and says why.
            self.frame_all();
            if self.layout.active_leaf_mut().toggle_projection().kept() {
                self.fit_notice = Some(FitNotice { since: Instant::now(), message: Message::StatusRefitted });
            }
        }
        self.scene.camera = self.active_view_camera();
    }

    pub(crate) fn viewport(
        &mut self,
        ui: &mut egui::Ui,
        shell: &mut Shell,
        settings: &mut Settings,
        chrome: &Chrome,
        opacity: u32,
    ) {
        // The transform gizmos ask this workspace for their size once per frame, so the drawing and
        // the hit test of a drag read one number and a settings change costs no rebuild (U86).
        let handle_length = settings.gizmo.handle_length();
        let ring_factor = settings.gizmo.ring_factor();
        // The toolbar can be wider than the panel in a narrow window; egui then reports the
        // overflowing width as available. Intersecting with the clip rect keeps the viewport and
        // its orientation widget inside the central panel.
        let area = ui.available_rect_before_wrap().intersect(ui.clip_rect());
        if area.width() < 1.0 || area.height() < 1.0 {
            return;
        }
        // Y69/Y73: the previous frame's overlay strip and quick-render badge rects are already in
        // `chrome` for this frame's input; they redraw below and record their new rects or none.
        self.overlay_rect = None;
        self.quick_render_rects.clear();
        let (_, response) = ui.allocate_exact_size(area.size(), egui::Sense::click_and_drag());
        if !ui.is_rect_visible(area) {
            return;
        }
        // One frame of the window is one line of the display: the rate is the interval egui
        // measured, and while the block is on the shell asks for the next frame itself, because a
        // rate read off a window that repaints only on input is the idle rate (U106).
        self.osd.tick(ui.input(|input| input.stable_dt));
        if shell.cluster.osd_visible() {
            ui.ctx().request_repaint();
        }
        // The render target covers the whole central area, including the bands under the floating
        // ribbon and the translucent panels, so the scene image runs under the chrome (M2). The
        // split views tile the scene rectangle, which depends on the ribbon band only: the panels
        // float over it and folding one moves no view and no camera (U72). A pointer on the chrome
        // is never a viewport hit.
        shell.pointer_position = ui.input(|input| input.pointer.hover_pos());
        // The carry's own hand is where the maker sees the pointer: after a camera gesture the square
        // sits on the piece while the system pointer is somewhere else, and every decision the
        // viewport takes about a pointer — a pick, chrome under it, the wheel's own anchor — has to
        // be taken about the square, or the two disagree (X70's follow-up).
        let hand = self.carry_hand();
        let pointer = hand.or(shell.pointer_position);
        // A press outside the open context menu dismisses it and picks nothing, the way a question
        // answers itself with no second click: the menu owns the press that closes it (U92). A
        // press inside is chrome through `Chrome::covers`, so the entry under the pointer is what
        // the press is for and the model behind it keeps its revision.
        let dismiss_press = [self.context_menu.rect(), self.draft_menu.rect()].into_iter().flatten().any(|menu| {
            ui.input(|input| input.pointer.primary_pressed()) && pointer.is_some_and(|pointer| !menu.contains(pointer))
        });
        // A list the cluster opened answers the same way: a press outside it dismisses it and picks
        // nothing, so a person who clicks away from the five shading styles does not also select the
        // cabinet behind them. A press on the cluster itself is the cluster's own cell — it is what
        // closes the list it opened — so it is no dismissal (U155).
        let cluster_popup = shell.cluster.popup_rect().is_some_and(|popup| {
            ui.input(|input| input.pointer.primary_pressed())
                && pointer.is_some_and(|pointer| !popup.contains(pointer) && !shell.cluster.rect.contains(pointer))
        });
        if dismiss_press || cluster_popup {
            self.context_menu.close();
            self.draft_menu.close();
            shell.cluster.close_popup();
        }
        let dismiss_press = dismiss_press || cluster_popup;
        // A press on the tool card is chrome too: the card floats over the scene, so a click on its
        // field or its buttons is never a pick. The rectangle is the one the card drew last frame,
        // which is the one on screen while the card stays open. The plates of the point being placed
        // are the same kind of surface: a press on a number is the number's, never a point (ADR 0126).
        let card_before = self.tool_card_rect;
        // The card's anchor lives as long as the card does: a frame with no card behind it forgets
        // where the last one opened, so the next card appears at the hand that armed its tool.
        if card_before.is_none() {
            self.tool_card_anchor = None;
        }
        let pointer_on_chrome = dismiss_press
            || pointer.is_some_and(|pointer| {
                chrome.covers(pointer)
                    || card_before.is_some_and(|card| card.contains(pointer))
                    || self.draw_gizmo.field_contains(pointer)
                    || self.contour_gizmo.field_contains(pointer)
                    || self.draft_menu.rect().is_some_and(|menu| menu.contains(pointer))
            });
        let content = chrome.content(area);
        self.scene_rect = Some(content);
        // The frame's card is redrawn below, in whichever mode owns the gesture; a frame that draws
        // no card leaves the rectangle empty, so `Chrome` never keeps a stale one. The plates are not
        // cleared here: a hand that reaches for a number has to be told it is over one, and a plate
        // is drawn after the frame this test runs in. They leave with the tool, in `reset_fill`.
        self.tool_card_rect = None;
        self.dimensions.clear();
        self.pitch_dimension = None;
        self.pitch_points = None;
        self.capture_segments.clear();

        // The viewport is the whole central area; the layout divides the scene rectangle into
        // views. Every view has its own camera and every border is draggable. A press on a border
        // resizes without moving the target; a press anywhere else activates that view, whichever
        // button it is, and only the active view is ever manipulated (ADR 0079).
        let regions = self.layout.regions(content);
        let pressed = ui.input(|input| input.pointer.any_pressed());
        if pressed
            && !pointer_on_chrome
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let primary = ui.input(|input| input.pointer.primary_pressed());
            if self.layout.press(content, pointer, primary) {
                // A border drag owns the primary button until it is released; nothing else in the
                // workspace reads the pointer meanwhile, so a resize cannot select an object or
                // move an axis under the user's hand.
                shell.divider_dragging = true;
            }
        }
        // A view border is the one thing inside the window that keeps an icon of its own: the
        // resize arrows say the edge can be dragged, so the shell leaves them and paints no square
        // (X40). Every tool gesture keeps the square, and the frame's cursor starts at `Default`.
        if shell.divider_dragging {
            let delta = response.drag_delta();
            self.layout.drag_by(content, delta);
            if !ui.input(|input| input.pointer.primary_down()) {
                self.layout.end_drag();
                shell.divider_dragging = false;
            }
            if let Some(axis) = self.layout.dragging_axis() {
                ui.ctx().set_cursor_icon(axis.cursor());
            }
            ui.ctx().request_repaint();
        } else if !pointer_on_chrome
            && let Some(pointer) = pointer
            && let Some(axis) = self.layout.border_at(content, pointer)
        {
            ui.ctx().set_cursor_icon(axis.cursor());
        }

        // The active view is the only target: orbit, pan, zoom, the presets, selection, the gizmos
        // and the cluster all act on it. A press is how the user points them at a neighbour.
        let target_leaf = self.layout.active();
        let active_leaf_render =
            self.layout.leaf(target_leaf).is_some_and(|leaf| leaf.content() == LeafContent::Render);
        let target_rect =
            regions.iter().find(|(leaf, _)| *leaf == target_leaf).map(|(_, rect)| *rect).unwrap_or(content);
        let target_camera = self.leaf_camera(target_leaf);
        let pointer_over_active = !active_leaf_render
            && pointer.is_some_and(|pointer| !chrome.covers(pointer) && target_rect.contains(pointer));
        if pointer_over_active && let Some(pointer) = pointer {
            self.view_pointer = Some((target_rect, pointer));
        }
        // The scene's camera is the active view's effective camera (U184).
        self.scene.camera = target_camera;
        self.sync_render_overlay(shell);
        let rect = target_rect;
        // The orientation widget belongs to the free corner of the view: below the ribbon band and
        // clear of both floating panels, mirrored to the left when the inspector leaves no room
        // (U73). The display-settings popover can turn it off, and a hidden widget draws nothing and
        // takes no click.
        let gizmo_rect = (!active_leaf_render).then(|| widget_placement(&shell.cluster, rect, chrome)).flatten();
        // The shell's cursor keeps the corner widget on the system arrow: it is drawn on the scene
        // layer and is a widget, not the work area (X41).
        shell.orientation_rect = gizmo_rect.filter(|_| shell.cluster.widget_visible());

        let points_per_pixel = ui.ctx().pixels_per_point();
        let width = (area.width() * points_per_pixel).round().max(1.0) as u32;
        let height = (area.height() * points_per_pixel).round().max(1.0) as u32;
        if let Some(target) = self.target.as_mut() {
            target.resize(width, height);
        }

        let pointer_over_widget = !pointer_on_chrome
            && shell.cluster.widget_visible()
            && response.hover_pos().is_some_and(|pointer| gizmo_rect.is_some_and(|widget| widget.contains(pointer)));
        // A border drag owns the pointer: the tools, the gizmos and picking all stay out of its way
        // until it is released, so a resize can never select an object or move an axis.
        //
        // A pointer on the chrome owns the pointer only while no gesture is live: a panel or the
        // ribbon band is not the scene, so a press there never starts a gizmo, a draft, a selection
        // rectangle or a navigation drag. A gesture that already started keeps the pointer even if
        // the user drags it over a panel, so releasing there still commits the move — a carried
        // piece included, because its own distance fields are chrome around the hand (N24, N25).
        let capturing = self.translate_gizmo.is_dragging()
            || self.translate_gizmo.has_request()
            || self.editor.has_duplicate_carry()
            || self.rotate_gizmo.is_dragging()
            || self.box_grips.is_dragging()
            || self.focus_gizmo.is_dragging()
            || self.vertex_gizmo.is_dragging()
            || self.contour_gizmo.is_dragging()
            || self.extrude_gizmo.is_dragging()
            || self.gizmo.is_dragging();
        let interactive = !active_leaf_render && !shell.divider_dragging && (!pointer_on_chrome || capturing);
        // Y69: any pointer press, drag start or wheel over the scene is the next action that clears
        // and cancels the fast render overlay before its own action runs. A press on the overlay
        // strip is chrome and never reaches here.
        if self.render_overlay.is_active() || self.render_overlay.error().is_some() {
            let (pressed, wheel) =
                ui.input(|input| (input.pointer.any_pressed(), input.smooth_scroll_delta != egui::Vec2::ZERO));
            let over_scene = pointer.is_some_and(|pointer| !pointer_on_chrome && content.contains(pointer));
            if over_scene && (pressed || wheel) {
                self.clear_render_overlay();
            }
        }
        // A contour edit owns the pointer: the object gizmo and picking would fight the corner drag.
        let contour_editing = interactive && self.editor.contour_edit().is_some();
        // A drawing tool owns it too: the left button places points, not selections. A click on the
        // chrome is never a point, so the tool waits for a click on the scene.
        let drawing = interactive && !pointer_on_chrome && self.editor.drawing().is_some();
        // The by-points tool owns the pointer the same way a draft does: a click names a place in
        // space, never a selection (U126).
        let pointing = interactive && !pointer_on_chrome && self.editor.points().is_some();
        // The drill owns the pointer the same way: two clicks name a hole and never a selection (K10).
        let drilling = interactive && !pointer_on_chrome && self.editor.drilling().is_some();
        let boxing = interactive && !pointer_on_chrome && self.editor.box_draft().is_some();
        // The pull arrow is the live gesture after an extrusion. A contour edit, a draft, a
        // placement or a sub-object mode takes the pointer from it, so the arrow never competes
        // with a grip, a point or a cube for the same click.
        if self.extrude_gizmo.is_active()
            && (contour_editing
                || drawing
                || pointing
                || drilling
                || boxing
                || self.editor.mesh_edit().is_some()
                || self.editor.fill_arm().is_some()
                || self.editor.void_armed())
        {
            self.cancel_extrude();
        }
        let pulling = interactive && self.extrude_gizmo.is_active();
        // The empty-space tool owns the pointer while it is armed: the next click creates the part
        // the ghost shows, not a selection. It yields to a live contour or sub-object edit.
        let fill_arm = if interactive && self.editor.contour_edit().is_none() && self.editor.mesh_edit().is_none() {
            self.editor.fill_arm()
        } else {
            None
        };
        let filling = fill_arm.is_some() && !pointer_on_chrome;
        // The insertion tool owns the pointer the same way: the next click places the record the card
        // holds, never a selection (O14). It yields to a live contour or sub-object edit, as a fill does.
        let inserting = interactive
            && !pointer_on_chrome
            && self.editor.insert_arm().is_some()
            && self.editor.contour_edit().is_none()
            && self.editor.mesh_edit().is_none();
        // The contact gestures own the next click the same way: the plane or host face the preview
        // names is what the click writes, never a selection (H5). They yield to a live contour or
        // sub-object edit, as the insertion arm does.
        let contacting = interactive
            && !pointer_on_chrome
            && self.editor.contact_arm().is_some()
            && self.editor.contour_edit().is_none()
            && self.editor.mesh_edit().is_none();
        // The ruler owns the next click without creating anything: two clicks set a length and the
        // document is never touched (ADR 0118). It yields to no other mode, because arming it left
        // them all.
        let measuring = interactive && !pointer_on_chrome && self.editor.measure().is_some();
        // The dimension tool owns the next clicks the same way the ruler does: the clicks name
        // points or a curve and never select a node (Z2).
        let dimensioning = interactive && !pointer_on_chrome && self.editor.dimension_armed();
        // The niche names the empty space under the pointer and creates nothing; it owns the press
        // the same way the ruler does, so a click never selects through it (ADR 0118).
        let voiding = interactive && !pointer_on_chrome && self.editor.void_armed();
        // The area pull owns the next click while it is armed and before its body exists: the pointer
        // names a face of the drawing the Extrude cell was pressed on, and the click takes it (G4).
        // Once the body exists the pull arrow owns the pointer, so this yields to `pulling`.
        let area_pulling =
            interactive && !pointer_on_chrome && self.editor.area_pull().is_some() && !self.extrude_gizmo.is_active();
        // An armed navigation gesture owns a primary-button drag, but not the other tools: while a
        // contour edit, a draft or a sub-object mode is live, that mode keeps the pointer.
        let navigation = shell.cluster.navigation;
        let navigating = navigation.is_some()
            && !contour_editing
            && !drawing
            && !pointing
            && !drilling
            && !boxing
            && !pulling
            && !filling
            && !inserting
            && !contacting
            && !measuring
            && !dimensioning
            && !voiding
            && !area_pulling;
        let mesh_object = if !interactive
            || contour_editing
            || drawing
            || pointing
            || drilling
            || pulling
            || filling
            || contacting
            || measuring
            || dimensioning
            || voiding
            || area_pulling
        {
            None
        } else {
            self.editor.mesh_edit().map(|edit| edit.object())
        };
        let navigating = navigating && mesh_object.is_none();
        // Camera focus (U227): the overlay belongs to the active view only while it looks through
        // an authored camera. Pick mode owns the next viewport click; the cube owns a primary press
        // on its handle and opens one edit scope for the whole drag.
        let tool_owns_pointer = contour_editing
            || drawing
            || pointing
            || drilling
            || boxing
            || pulling
            || filling
            || inserting
            || contacting
            || measuring
            || dimensioning
            || voiding
            || area_pulling;
        let look_through_camera = self.layout.leaf(target_leaf).and_then(|leaf| leaf.camera_mode().camera());
        let focus_picking = interactive
            && !pointer_on_chrome
            && self.focus_pick.is_some()
            && !tool_owns_pointer
            && mesh_object.is_none()
            && navigation.is_none();
        let material_picking = interactive
            && !pointer_on_chrome
            && shell.material_pick.is_some()
            && !focus_picking
            && !tool_owns_pointer
            && mesh_object.is_none()
            && navigation.is_none();
        // A focus handle owns its press even while a navigation mode is armed: pressing the aim
        // cube or ring is an explicit handle, not an empty-space orbit, and must not fall out of
        // the authored camera view.
        let focus_editable =
            interactive && !focus_picking && !material_picking && !tool_owns_pointer && mesh_object.is_none();
        let focus_target = self.focus_target(look_through_camera);
        let marker_visible = self.focus_marker_visible(focus_target);
        let focus_update = if focus_editable || self.focus_gizmo.is_dragging() {
            self.focus_gizmo.update(focus_gizmo::FocusInput {
                ui,
                response: &response,
                viewport: rect,
                camera: target_camera,
                project: self.session.project(),
                target: focus_target,
                pointer_over_widget,
                frame: &self.scene,
                marker_visible,
            })
        } else {
            FocusUpdate::Idle
        };
        match focus_update {
            FocusUpdate::Idle => {}
            FocusUpdate::Press { camera, pointer } => {
                let scope = self.session.edit_scope();
                let look_through = focus_target.is_some_and(|target| target.look_through);
                self.focus_gizmo.begin_aim(camera, scope, pointer, look_through);
            }
            FocusUpdate::PressTarget { camera, pointer, .. } => {
                let scope = self.session.edit_scope();
                self.focus_gizmo.begin_target(camera, scope, pointer);
            }
            FocusUpdate::Edit { camera, aim, focus, scope } => {
                let lang = ui::language(ui.ctx());
                if let Some(target) = aim
                    && let Err(error) = self.write_camera_aim(camera, target, Some(scope))
                {
                    self.last_error = Some(error);
                }
                if let Some(focus) = focus
                    && let Err(error) = self.write_camera_focus(camera, focus, Some(scope), lang)
                {
                    self.last_error = Some(error);
                }
            }
            FocusUpdate::Release => self.session.end_edit(),
        }
        let focus_dragging = self.focus_gizmo.is_dragging();
        // Face mode moves the union of the selected faces, so both sub-object modes feed the same
        // vertex gizmo and dispatch the same vertex command.
        let mesh_vertices = mesh_object.map(|object| self.mesh_selection_vertices(object)).unwrap_or_default();
        // Vertex editing owns the pointer: the object gizmo would move the whole mesh under the
        // user's hand, so it is neither updated nor painted until the mode ends.
        let vertex_update = if let Some(object) = mesh_object {
            let target = vertex_gizmo::MeshTarget {
                camera: self.scene.camera,
                project: self.session.project(),
                object,
                vertices: &mesh_vertices,
                kinds: self.snaps,
                sight: self.editor.flags().sight(),
            };
            self.vertex_gizmo.update(ui, &response, rect, target, pointer_over_widget, handle_length)
        } else {
            self.vertex_gizmo.reset();
            Ok(None)
        };
        match vertex_update {
            Ok(Some(commit)) => {
                if let Err(error) = self.apply_mesh_commit(commit) {
                    self.last_error = Some(error);
                }
            }
            Ok(None) => {}
            Err(error) => self.last_error = Some(error),
        }

        // The mode keeps its gizmo while a plate or a panel has the pointer: only a mode that ended
        // drops the pointer state, or a press on a number would cancel the latch it belongs to.
        if self.editor.contour_edit().is_some() {
            // A latched move keeps following the pointer over its own plates, which are the one
            // surface that belongs to the move rather than to the scene.
            if contour_editing || self.contour_gizmo.is_latched() {
                let input = contour_gizmo::ContourInput { kinds: self.snaps, mode: self.snap_mode };
                let action = match self.contour_gizmo.update(
                    &response,
                    rect,
                    self.scene.camera,
                    self.session.project(),
                    &mut self.editor,
                    input,
                ) {
                    Ok(action) => action,
                    Err(error) => {
                        self.last_error = Some(error);
                        contour_gizmo::GizmoAction::Idle
                    }
                };
                self.apply_contour_action(ui.ctx(), action);
            }
        } else {
            self.contour_gizmo.reset();
        }

        if drawing {
            // Shift locks the next segment to an axis; Alt drops the end and grid snaps and takes
            // the pointer as it is. Tab, handled above, chooses straight or arc input.
            let modifiers = DrawModifiers {
                axis_lock: ui.input(|input| input.modifiers.shift),
                ignore_snaps: ui.input(|input| input.modifiers.alt),
            };
            let input = DrawInput {
                kinds: self.snaps,
                mode: self.snap_mode,
                contact: self.session.contact(),
                pointer_over_widget,
                modifiers,
            };
            let action = match self.draw_gizmo.update(
                &response,
                rect,
                self.scene.camera,
                self.session.project(),
                &mut self.editor,
                input,
            ) {
                Ok(action) => action,
                Err(error) => {
                    self.last_error = Some(error);
                    DrawAction::Nothing
                }
            };
            let ended = self.apply_draw_action(ui.ctx(), action);
            // The right button commits a fixed figure, the CAD habit that keeps the left button
            // free for placing points. A polyline keeps its chain, so the button opens the menu
            // that chooses whether the next segment is straight or an arc instead (ADR 0128).
            if !ended && !pointer_over_widget && response.clicked_by(egui::PointerButton::Secondary) {
                if self.editor.drawing().is_some_and(|draft| draft.tool().closes()) {
                    if let Some(position) = response.interact_pointer_pos() {
                        self.context_menu.close();
                        self.draft_menu.open(position);
                    }
                } else if let Err(error) = self.commit_drawing(ui::language(ui.ctx())) {
                    self.last_error = Some(error);
                }
            }
        } else if self.editor.drawing().is_none() {
            // The tool ended: its pointer state and its right-click menu go with it. A pointer that
            // merely rests on chrome — a panel, a plate, the menu itself — keeps the frozen plane,
            // the last hover and the plates, which is what lets the plates be clicked (ADR 0126).
            self.draw_gizmo.reset();
            self.draft_menu.close();
        }

        if pointing {
            // Shift keeps the new point on an axis through the last one; Alt takes the pointer as it
            // is, without a surface and without the grid. A click names a place, and the
            // three-point method's last click is the board's commit (U126).
            let modifiers = PointsModifiers {
                axis_lock: ui.input(|input| input.modifiers.shift),
                ignore_snaps: ui.input(|input| input.modifiers.alt),
            };
            let input = PointsInput {
                camera: self.scene.camera,
                rect,
                kinds: self.snaps,
                contact: self.session.contact(),
                pointer_over_widget,
                modifiers,
            };
            let lang = ui::language(ui.ctx());
            match self.points_gizmo.update(&response, self.session.project(), &mut self.editor, input) {
                Ok(PointsAction::Nothing) => {}
                Ok(PointsAction::Point) => ui.ctx().request_repaint(),
                Ok(PointsAction::Complete) => {
                    if let Err(error) = self.commit_points(lang) {
                        self.last_error = Some(error);
                    }
                }
                Err(error) => self.last_error = Some(error.message().text(lang).to_owned()),
            }
        } else if self.editor.points().is_none() {
            // The tool ended: the hover goes with it, so the next arming starts from the hand again.
            self.points_gizmo.reset();
        }

        if drilling {
            // A click on a panel names the face and the axis; Ctrl keeps the free two-click segment,
            // Shift keeps the axis on one line through the mouth and Alt takes the pointer as it is
            // (K10, U132).
            let modifiers = PointsModifiers {
                axis_lock: ui.input(|input| input.modifiers.shift),
                ignore_snaps: ui.input(|input| input.modifiers.alt),
            };
            let input = DrillingInput {
                camera: self.scene.camera,
                rect,
                kinds: self.snaps,
                contact: self.session.contact(),
                pointer_over_widget,
                free_segment: ui.input(|input| input.modifiers.ctrl),
                modifiers,
            };
            let lang = ui::language(ui.ctx());
            match self.drilling_gizmo.update(&response, self.session.project(), &mut self.editor, input) {
                Ok(DrillingAction::Nothing) => {}
                Ok(DrillingAction::Point) => ui.ctx().request_repaint(),
                Ok(DrillingAction::Complete) => {
                    if let Err(error) = self.commit_drilling(lang) {
                        self.last_error = Some(error);
                    }
                }
                Err(error) => self.last_error = Some(error.message().text(lang).to_owned()),
            }
        } else if self.editor.drilling().is_none() {
            // The tool ended: the hover goes with it, so the next arming starts from the hand again.
            self.drilling_gizmo.reset();
        }

        if measuring {
            // Shift locks the second point to the plane axis through the first; Alt measures on the
            // work plane and takes the pointer as it is, without a surface and without the grid.
            let modifiers = MeasureModifiers {
                axis_lock: ui.input(|input| input.modifiers.shift),
                ignore_snaps: ui.input(|input| input.modifiers.alt),
            };
            let changed = self.measure_gizmo.update(
                &response,
                self.session.project(),
                self.session.contact(),
                &mut self.editor,
                MeasureInput { camera: self.scene.camera, rect, kinds: self.snaps, pointer_over_widget, modifiers },
            );
            if changed {
                ui.ctx().request_repaint();
            }
        } else {
            self.measure_gizmo.reset();
        }

        if dimensioning {
            let curve_waiting =
                self.editor.dimension().is_some_and(|draft| draft.tool().is_curve() && !draft.is_placing());
            let hit_node = if curve_waiting {
                response.interact_pointer_pos().and_then(|pointer| self.pick_scene(rect, pointer))
            } else {
                None
            };
            let hidden = self.editor.flags().hidden().clone();
            let modifiers = DimensionModifiers {
                axis_lock: ui.input(|input| input.modifiers.shift),
                ignore_snaps: ui.input(|input| input.modifiers.alt),
            };
            let input = DimensionInput {
                camera: self.scene.camera,
                rect,
                kinds: self.snaps,
                contact: Some(self.session.contact()),
                pointer_over_widget,
                modifiers,
                sight: Sight::of(&hidden),
            };
            let action =
                self.dimension_gizmo.update(&response, self.session.project(), &mut self.editor, input, hit_node);
            if action == Some(DimensionAction::Commit) {
                let lang = ui::language(ui.ctx());
                if let Err(error) = self.commit_dimension(lang) {
                    self.last_error = Some(error);
                }
            } else if response.hover_pos().is_some() {
                ui.ctx().request_repaint();
            }
        } else {
            self.dimension_gizmo.reset();
        }

        // Selected-dimension placement grips: dragging the line changes its offset and dragging
        // the value slides the text; one drag writes one undo entry.
        let dimension_grip_active = self.editor.locked_selection(self.session.project()).is_none();
        if interactive
            && !tool_owns_pointer
            && !focus_picking
            && !material_picking
            && mesh_object.is_none()
            && dimension_grip_active
        {
            match self.dimension_gizmo.update_selected_drag(DimensionDragInput {
                ui,
                response: &response,
                rect,
                camera: self.scene.camera,
                session: &mut self.session,
                editor: &mut self.editor,
                pointer_over_widget,
            }) {
                Ok(true) => {
                    if let Err(error) = self.refresh() {
                        self.last_error = Some(error);
                    }
                    ui.ctx().request_repaint();
                }
                Ok(false) => {}
                Err(error) => self.last_error = Some(error),
            }
        } else if !self.dimension_gizmo.is_dragging() {
            // Another tool owns the pointer; no grip drag may start.
        }

        if voiding {
            self.update_void(ui, &response, rect, pointer_over_widget);
        }

        if area_pulling {
            self.update_area_pull(ui, &response, rect, pointer_over_widget);
        }

        // An armed contour boolean shows its result in place of the base ring; the picks are the
        // selection, so an ordinary click and a Shift-click pick operands (G3).
        self.sync_boolean(ui.ctx());
        // An armed sweep shows the body its two picked drawings build, in place of the profile
        // drawing; the picks are the selection and the bar reads the step from the arm (F3).
        self.sync_sweep(ui.ctx());
        // An armed loft shows the body its ordered sections build, in place of the first section
        // drawing; the picks are the selection and the bar reads the step from the arm (F2).
        self.sync_loft(ui.ctx());

        if pulling {
            // The pull reads the pointer itself: a press on the arrow starts a drag, the release
            // writes the height and keeps pulling, and a click anywhere else finishes. One drag is
            // one `object.extrude.height.set`, so the whole adjustment is a single undo entry.
            match self.extrude_gizmo.update(ui, &response, rect, self.scene.camera, self.session.project()) {
                Ok(Some(event)) => {
                    if let Err(error) = self.apply_extrude_event(event, ui::language(ui.ctx())) {
                        self.last_error = Some(error);
                    }
                }
                Ok(None) => {}
                Err(error) => self.last_error = Some(error),
            }
        }

        if boxing {
            self.update_box(ui, &response, rect);
        }

        // A grip drag resizes a selected box in place: a press mints the edit scope that makes the
        // whole drag one undo entry, and every move writes the sides the pointer reaches (ADR 0092).
        // A piece in hand is not a target: the next press is the click that puts it down, so no grip
        // may take it and resize the piece the maker is carrying (X76).
        let gripping = interactive
            && !contour_editing
            && !drawing
            && !pointing
            && !drilling
            && !boxing
            && !pulling
            && !filling
            && !inserting
            && !contacting
            && !measuring
            && !dimensioning
            && !voiding
            && !area_pulling
            && !focus_dragging
            && !focus_picking
            && !material_picking
            && !self.translate_gizmo.is_following()
            && self.grip_target().is_some();
        if gripping {
            self.update_box_grips(ui, &response, rect);
        } else if !self.box_grips.is_dragging() {
            self.box_grips = BoxGrips::default();
        }

        if filling {
            self.update_fill(ui, &response, rect, fill_arm, card_before, opacity);
            if response.clicked_by(egui::PointerButton::Primary)
                && !pointer_over_widget
                && !pointer_on_chrome
                && !self.distance_covers(ui.input(|input| input.pointer.interact_pos()))
            {
                // One surface, one click: a single board or the whole row the ghosts already show
                // (U125, U128). The row needs no anchoring click of its own.
                let lang = ui::language(ui.ctx());
                let clicked = if self.editor.panel_build().spread.is_even() {
                    self.commit_row(lang)
                } else {
                    self.create_fill(lang)
                };
                match clicked {
                    Ok(()) => {
                        // The next void is a fresh gesture: its fields may take the keyboard again.
                        self.distance_fields.dismiss(ui.ctx());
                        self.distances = None;
                        self.tool_card_rect = None;
                    }
                    Err(error) => self.last_error = Some(error),
                }
                ui.ctx().request_repaint();
            }
        } else {
            self.reset_fill(ui.ctx());
        }

        if inserting {
            self.update_insert(ui, &response, rect, pointer_over_widget, opacity);
        } else if self.editor.insert_arm().is_none() {
            self.insert_gizmo.reset();
        }
        if contacting {
            self.update_contact(ui, &response, rect, pointer_over_widget);
        } else {
            self.contact_gizmo.reset();
        }

        // A Duplicate row handed its copy here: take it into the object-move carry for this frame,
        // before the targets and rule are read (X180). A tool that owns the pointer leaves the copy
        // where it was made instead of starting a carry under it.
        let carry_allowed = interactive
            && !contour_editing
            && !drawing
            && !pointing
            && !drilling
            && !boxing
            && !pulling
            && !filling
            && !contacting
            && !measuring
            && !dimensioning
            && !voiding
            && !area_pulling
            && !self.box_grips.is_dragging()
            && !focus_dragging
            && !focus_picking
            && !material_picking
            && !navigating
            && self.editor.mesh_edit().is_none();
        self.arm_duplicate_carry(shell.mode, pointer, carry_allowed);
        // The selection is groomed once per frame: the interaction, the overlay and the gizmos all
        // act on the same movable nodes, so a selection of thousands is walked once instead of once
        // per surface (K19).
        let targets = gizmo_math::move_targets(self.session.project(), self.editor.selected_nodes());
        // Alt is the exact hand: the drawing tools already read it to ignore the pointer's snaps, and
        // a step is the same question asked of a drag, so one modifier lifts both (U151, ADR 0279).
        let (step, turn) = if ui.input(|input| input.modifiers.alt) {
            (units::Length::ZERO, None)
        } else {
            (settings.snaps.move_step(), settings.snaps.turn_step())
        };
        let target = gizmo_math::Target {
            camera: self.scene.camera,
            project: self.session.project(),
            contact: self.session.contact(),
            shapes: self.session.shapes(),
            selection: self.editor.selected_nodes(),
            targets: &targets,
            moves: settings.snaps.move_settings(),
            move_kind: MoveKind::of(shell.mode),
            rotate_kind: RotateKind::of(shell.mode),
            step,
            turn,
            orientation: shell.orientation,
            contact_move: settings.gizmo.contact_move,
            contact_rotate: settings.gizmo.contact_rotate,
        };
        // The two steps the drag reads are the workspace's, and the cluster's popover edits them; a
        // headless test reads here what this frame handed the gesture, so the row it typed into is
        // the number the hand lands on (U156).
        #[cfg(test)]
        {
            self.target_steps = (step, turn);
        }
        // A locked node keeps its transform: the guard is checked before the gizmo is updated, so a
        // drag never starts and no command is ever dispatched (ADR 0065). The status bar names the
        // node, so the missing handles read as a refusal instead of a bug.
        let locked_selection = self.editor.locked_selection(self.session.project());
        // The hold is not a mode: a tool that takes the pointer puts the piece back, because a piece
        // in hand may not hold a click back from a running draft, a pull, a grip or the ruler (N25).
        if self.translate_gizmo.is_following()
            && (self.dimension_gizmo.is_dragging()
                || contour_editing
                || drawing
                || pointing
                || drilling
                || boxing
                || pulling
                || filling
                || contacting
                || self.editor.contact_arm().is_some()
                || measuring
                || dimensioning
                || voiding
                || area_pulling
                || mesh_object.is_some()
                || locked_selection.is_some())
        {
            self.translate_gizmo.cancel();
        }
        // A transform drag owns Escape while it runs: the gizmo cancels the drag and the shell
        // then leaves the mode, unless a pinned exact-distance field still owns the key and kept
        // the drag alive (X181).
        let translate_was_dragging = self.translate_gizmo.is_dragging();
        let rotate_was_dragging = self.rotate_gizmo.is_dragging();
        let move_was_pinned = self.move_pinned().is_some();
        let escape_pressed = ui.input(|input| input.key_pressed(egui::Key::Escape));
        let update: Result<Option<PlacementCommit>, String> = if !interactive
            || self.dimension_gizmo.is_dragging()
            || contour_editing
            || drawing
            || pointing
            || drilling
            || boxing
            || pulling
            || filling
            || contacting
            || measuring
            || dimensioning
            || voiding
            || area_pulling
            || self.box_grips.is_dragging()
            || focus_dragging
            || focus_picking
            || material_picking
            || navigating
            || mesh_object.is_some()
            || locked_selection.is_some()
        {
            Ok(None)
        } else {
            match Transform::of(shell.mode) {
                // No mode owns a handle, so no gizmo runs: a press where one would be is a pick.
                None => Ok(None),
                Some(Transform::Move | Transform::Object) => {
                    let pinned = self.move_pinned();
                    let lang = ui::language(ui.ctx());
                    let place_on_enter = self.duplicate_carry.is_some();
                    self.translate_gizmo.update(
                        ui,
                        &response,
                        rect,
                        target,
                        pointer_over_widget,
                        pinned,
                        handle_length,
                        lang,
                        place_on_enter,
                    )
                }
                Some(Transform::Rotate | Transform::ObjectRotate) => {
                    self.rotate_gizmo.update(ui, &response, rect, target, pointer_over_widget, ring_factor)
                }
            }
        };
        match update {
            Ok(Some(commit)) => {
                let outcome = if let Some(carry) = self.duplicate_carry.take() {
                    let result = self.apply_gizmo_commit(commit, Some(carry.scope));
                    self.session.end_edit();
                    result
                } else {
                    self.apply_gizmo_commit(commit, None)
                };
                if let Err(error) = outcome {
                    self.last_error = Some(error);
                }
            }
            Ok(None) => {}
            Err(error) => self.last_error = Some(error),
        }
        self.settle_duplicate_carry();
        if escape_pressed
            && !ui.ctx().text_edit_focused()
            && !shell.text_field_focused
            && !move_was_pinned
            && (translate_was_dragging && !self.translate_gizmo.is_dragging()
                || rotate_was_dragging && !self.rotate_gizmo.is_dragging())
        {
            shell.mode = TransformMode::Select;
        }
        // The camera gestures are the input of a move of the eye: the middle button, the right
        // button and the wheel, whatever tool holds the piece.
        let gesture = ui.input(|input| {
            input.pointer.middle_down()
                || input.pointer.secondary_down()
                || input.smooth_scroll_delta != egui::Vec2::ZERO
        });
        self.carry_cursor(ui.ctx(), gesture || navigating);
        if focus_picking || material_picking {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        if matches!(Transform::of(shell.mode), Some(Transform::Move | Transform::Object))
            && self.translate_gizmo.is_dragging()
        {
            self.show_move_distances(ui, rect, opacity);
        } else {
            self.clear_move_distances(ui.ctx());
        }
        if let Err(error) = self.sync_preview() {
            self.last_error = Some(error);
        }
        // A camera or a light has no drawable, so its glyph and its contribution to the frame are
        // driven by this list rather than by the uploaded geometry.
        let previewed = self.previewed_scene_placements();
        // A drag that holds a button freezes the camera, because the axis and the parameter under
        // the hand are read through it. A carried piece holds nothing, so the view keeps working
        // under it and the hold re-anchors to whatever the camera became (N25).
        let dragging = if contour_editing {
            self.contour_gizmo.is_dragging()
        } else if pulling {
            self.extrude_gizmo.is_dragging()
        } else if mesh_object.is_some() {
            self.vertex_gizmo.is_dragging()
        } else {
            // The focus handle's release frame still reports the drag in egui; keep navigation
            // off it so releasing the handle cannot turn an authored camera view back to Free.
            focus_dragging
                || self.focus_gizmo.consumed_click()
                || self.translate_gizmo.is_held()
                || self.rotate_gizmo.is_dragging()
        };
        let consumed_click = if self.dimension_gizmo.is_dragging()
            || contour_editing
            || drawing
            || pointing
            || drilling
            || boxing
            || pulling
            || filling
            || inserting
            || contacting
            || measuring
            || dimensioning
            || voiding
            || area_pulling
            || self.box_grips.is_dragging()
            || focus_dragging
            || focus_picking
            || material_picking
            || self.focus_gizmo.consumed_click()
        {
            true
        } else if mesh_object.is_some() {
            self.vertex_gizmo.consumed_click()
        } else {
            match Transform::of(shell.mode) {
                // The mode offers no handle, so nothing consumed the press: the click picks.
                None => false,
                Some(Transform::Move | Transform::Object) => self.translate_gizmo.consumed_click(),
                Some(Transform::Rotate | Transform::ObjectRotate) => self.rotate_gizmo.consumed_click(),
            }
        };

        // A pinned view ignores navigation; an authored unpinned view leaves its camera view for its
        // own camera on the first drag (U184). The gesture acts on the view under the pointer, so an
        // orbit in one view leaves its neighbour alone.
        let navigable = self.navigation_allowed(target_leaf) && interactive;
        let navigation_rect = target_rect;
        if navigable && response.hovered() && pointer_over_active && !dragging {
            let scroll = ui.input(|input| input.smooth_scroll_delta.y);
            if scroll != 0.0
                && let Some(at) = ui.input(|input| input.pointer.hover_pos())
            {
                self.zoom_about_pointer(target_leaf, target_rect, at, f64::from(scroll));
            }
        }

        let drag = response.drag_delta();
        // An armed navigation mode turns the primary button into the camera gesture; the gizmo is
        // neither updated nor painted then, so the drag cannot move an axis under the user's hand.
        if navigable
            && !dragging
            && !self.gizmo.is_dragging()
            && navigating
            && response.dragged_by(egui::PointerButton::Primary)
        {
            match navigation {
                Some(NavigationMode::Orbit) => {
                    if let Some(leaf) = self.layout.leaf_mut(target_leaf) {
                        leaf.orbit(
                            -f64::from(drag.x) * ORBIT_RADIANS_PER_POINT,
                            -f64::from(drag.y) * ORBIT_RADIANS_PER_POINT,
                        );
                    }
                }
                Some(NavigationMode::Pan) => {
                    if let Some(leaf) = self.layout.leaf_mut(target_leaf) {
                        leaf.pan_pixels(f64::from(drag.x), f64::from(drag.y), f64::from(navigation_rect.height()));
                    }
                }
                Some(NavigationMode::Zoom) => {
                    if let Some(at) = response.interact_pointer_pos() {
                        self.zoom_about_pointer(target_leaf, navigation_rect, at, f64::from(drag.y));
                    }
                }
                None => {}
            }
        }
        // An axis drag owns the pointer; rotating the camera mid-drag would move the axis under the
        // pointer and change the drag parameter under the user's hand.
        if navigable && !dragging && !self.gizmo.is_dragging() && response.dragged_by(egui::PointerButton::Middle) {
            let modifiers = ui.input(|input| input.modifiers);
            if let Some(leaf) = self.layout.leaf_mut(target_leaf) {
                if modifiers.shift {
                    leaf.pan_pixels(f64::from(drag.x), f64::from(drag.y), f64::from(navigation_rect.height()));
                } else if modifiers.ctrl {
                    if let Some(at) = response.interact_pointer_pos() {
                        self.zoom_about_pointer(target_leaf, navigation_rect, at, f64::from(drag.y));
                    }
                } else {
                    leaf.orbit(
                        -f64::from(drag.x) * ORBIT_RADIANS_PER_POINT,
                        -f64::from(drag.y) * ORBIT_RADIANS_PER_POINT,
                    );
                }
            }
        } else if navigable
            && !dragging
            && !self.gizmo.is_dragging()
            && response.dragged_by(egui::PointerButton::Secondary)
            && let Some(leaf) = self.layout.leaf_mut(target_leaf)
        {
            leaf.pan_pixels(f64::from(drag.x), f64::from(drag.y), f64::from(navigation_rect.height()));
        }
        // The composite camera follows the navigated view's effective camera (U184), and while an
        // authored camera is dragged the view through it moves live with the previewed placement
        // instead of waiting for the command to land (U213).
        self.scene.camera = self.leaf_camera_with_preview(target_leaf, &previewed);

        let pointer_over_gizmo = response
            .interact_pointer_pos()
            .is_some_and(|pointer| gizmo_rect.is_some_and(|widget| widget.contains(pointer)));

        // The rubber band is the one gesture that starts where nothing else does: a press on the
        // scene with no object, no handle and no tool under it. It is armed here, after the gizmos
        // have claimed their presses, so a press that moved an axis or a grip never draws one.
        let band_starts = interactive
            && !pointer_on_chrome
            && !self.dimension_gizmo.is_dragging()
            && !consumed_click
            && !pointer_over_gizmo
            && !contour_editing
            && !drawing
            && !pointing
            && !drilling
            && !boxing
            && !pulling
            && !filling
            && !inserting
            && !measuring
            && !dimensioning
            && !voiding
            && !area_pulling
            && mesh_object.is_none()
            && navigation.is_none()
            && !self.translate_gizmo.is_dragging()
            && !self.rotate_gizmo.is_dragging()
            && !self.box_grips.is_dragging()
            && !self.gizmo.is_dragging()
            && ui.input(|input| input.pointer.primary_pressed())
            && response.interact_pointer_pos().is_some_and(|pointer| self.over_empty_space(rect, pointer, &previewed));
        self.update_band(ui, &response, rect, band_starts);
        // Whether the click opened a container instead of picking a node, so the object move
        // does not take a piece on the way into a level.
        let mut entered_level = false;
        // A tool that owns the pointer owns the click too: the by-points tool's click names a place
        // and the drill's names a hole, so neither may also select the node under the hand (U126,
        // K10). A fill and an insertion consume their own press in the same way (U128, O14).
        if material_picking
            && response.clicked_by(egui::PointerButton::Primary)
            && !pointer_over_widget
            && let (Some(material), Some(pointer)) = (shell.material_pick, response.interact_pointer_pos())
        {
            let lang = ui::language(ui.ctx());
            let hit = self.pick_overlay(rect, pointer, &previewed).or_else(|| self.pick_scene(rect, pointer));
            let outcome = self.assign_material_to_pick(hit, material, lang);
            match outcome {
                crate::MaterialPickOutcome::Assigned { node, .. } => {
                    shell.material_pick = None;
                    shell.material_pick_outcome = Some(crate::MaterialPickOutcome::Assigned { node, material });
                }
                crate::MaterialPickOutcome::Refused(sentence) => {
                    shell.material_pick_outcome = Some(crate::MaterialPickOutcome::Refused(sentence));
                }
            }
            ui.ctx().request_repaint();
        }
        if focus_picking
            && response.clicked_by(egui::PointerButton::Primary)
            && !pointer_over_widget
            && let (Some(camera), Some(pointer)) = (self.focus_pick, response.interact_pointer_pos())
        {
            let lang = ui::language(ui.ctx());
            match self.pick_focus_in_view(camera, rect, pointer, lang) {
                Ok(true) => {
                    self.focus_pick = None;
                    self.last_error = None;
                }
                Ok(false) => self.last_error = Some(Message::FocusNoSurface.text(lang).to_owned()),
                Err(error) => self.last_error = Some(error),
            }
            ui.ctx().request_repaint();
        }
        let clicked = interactive
            && !pointer_on_chrome
            && !pointing
            && !drilling
            && if mesh_object.is_some() {
                // A double-click would otherwise toggle the same vertex twice; the first click of
                // the pair already selected it.
                response.clicked() && !response.double_clicked()
            } else {
                response.clicked() || response.double_clicked()
            };
        // A right click that never became a drag opens the actions of the node under the pointer:
        // the same list the tree row draws (U92, ADR 0115). The right *drag* is the camera pan
        // above, and egui's click distance is what tells the two apart, so a pan opens nothing.
        if interactive
            && !contour_editing
            && !drawing
            && !boxing
            && !pulling
            && !measuring
            && !dimensioning
            && !voiding
            && !area_pulling
            && !pointing
            && !drilling
            // The armed fill consumes the left press, which is the click that makes a part; the
            // right press is the way to its own menu, so it is never the consumed one (U128).
            && (!consumed_click || filling)
            && response.clicked_by(egui::PointerButton::Secondary)
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let hit = self.pick_overlay(rect, pointer, &previewed);
            let hit = match hit {
                Some(id) => Some(id),
                None => self.pick_scene(rect, pointer),
            };
            let subject = self.editor.context_menu_subject(self.session.project(), self.session.active_product(), hit);
            let open_group = match subject {
                ui::Subject::Node(node) => self.editor.open_group_containing(self.session.project(), node),
                ui::Subject::Root | ui::Subject::Empty => self.open_group_under_pointer(rect, pointer),
            };
            // One popup at a time: the draft's menu names a segment kind, and this one names a node.
            self.draft_menu.close();
            self.context_menu.open(subject, pointer, open_group);
            ui.ctx().request_repaint();
        }

        if !contour_editing
            && !drawing
            && !boxing
            && !pulling
            && !measuring
            && !dimensioning
            && !voiding
            && !area_pulling
            && clicked
            && !pointer_over_gizmo
            && !consumed_click
            && let Some(pointer) = response.interact_pointer_pos()
            && rect.width() > 0.0
            && rect.height() > 0.0
        {
            // The two modifiers a click may carry: Shift adds to the selection, Ctrl removes one
            // member, and the tree row reads the same pair, so both surfaces agree (U102).
            let pick = Pick::from_modifiers(&ui.input(|input| input.modifiers));
            if let Some(dimension) = self.pick_dimension(rect, pointer) {
                self.editor.select_dimension(Some(dimension));
                if let Err(error) = self.upload_scene() {
                    self.last_error = Some(error);
                }
                ui.ctx().request_repaint();
                self.take_body(pointer);
            } else if let Some(object) = mesh_object {
                let element = self.editor.mesh_edit().map(|edit| edit.element()).unwrap_or_default();
                let additive = ui.input(|input| input.modifiers.shift || input.modifiers.ctrl);
                match element {
                    MeshElement::Vertex => {
                        let hit =
                            mesh_pick::pick_vertex(self.scene.camera, rect, self.session.project(), object, pointer);
                        match hit {
                            Some(vertex) => {
                                self.editor.select_mesh_vertex(vertex, additive);
                            }
                            None if !additive => self.editor.clear_mesh_vertices(),
                            None => {}
                        }
                    }
                    MeshElement::Face => {
                        let hit =
                            mesh_pick::pick_face(self.scene.camera, rect, self.session.project(), object, pointer);
                        match hit {
                            Some(face) => {
                                self.editor.select_mesh_face(face, additive);
                            }
                            None if !additive => self.editor.clear_mesh_faces(),
                            None => {}
                        }
                    }
                }
                ui.ctx().request_repaint();
            } else if let Some(id) = self.pick_overlay(rect, pointer, &previewed) {
                // A camera, a light or a drilling's line has no mesh to ray-pick; it selects the node
                // itself, not the container above it.
                self.editor.pick_node(id, pick);
                if let Err(error) = self.upload_scene() {
                    self.last_error = Some(error);
                }
            } else {
                let hit = self.pick_scene(rect, pointer);
                if response.double_clicked() {
                    // Opening a product repaints its envelope without a document revision, so the
                    // scene is rebuilt here instead of waiting a frame for the next sync.
                    entered_level = self.editor.enter_viewport_level(&mut self.session, hit);
                    if entered_level {
                        if let Err(error) = self.refresh() {
                            self.last_error = Some(error);
                        }
                    } else if let Err(error) = self.upload_scene() {
                        self.last_error = Some(error);
                    }
                } else {
                    self.editor.select_viewport_hit(self.session.project(), self.session.active_product(), hit, pick);
                    if let Err(error) = self.upload_scene() {
                        self.last_error = Some(error);
                    }
                }
            }
            // The object move takes the piece the click named, by any part of its body: the click
            // has selected it, and the pointer carries it until the next click puts it down (N24). A
            // click that opened a container is navigation, not a hand on a piece, and an Alt press
            // belongs to the copy, which must not also put the piece in hand (U132).
            let copying = ui.input(|input| input.modifiers.alt);
            if Transform::of(shell.mode) == Some(Transform::Object) && !entered_level && !copying {
                self.take_body(pointer);
            }
        }

        // Alt+drag on a drilling line carries a copy of it: nothing is written while the hand moves,
        // the ghost follows the pointer, Shift keeps it on the face's plane, and the release writes
        // the copy and its place inside one edit — one operation, one undo entry (U132).
        // A tool that takes the pointer ends the copy: a line in hand may not hold a click back from
        // a running draft, exactly as a carried piece may not (N25).
        if self.drill_copy.is_active()
            && (contour_editing
                || drawing
                || boxing
                || pulling
                || filling
                || measuring
                || dimensioning
                || voiding
                || area_pulling)
        {
            self.drill_copy.cancel();
        }
        if self.drill_copy.is_active() {
            if let Some(pointer) = response.interact_pointer_pos() {
                let aim = gizmo_math::Aim { camera: self.scene.camera, rect, pointer };
                let snap = crate::scene_snap::SceneSnap {
                    kinds: self.snaps,
                    contact: Some(self.session.contact()),
                    first: None,
                    axis_lock: false,
                    ignore_snaps: false,
                    sight: self.editor.flags().sight(),
                };
                if let Some(named) = crate::scene_snap::resolve(self.session.project(), aim, snap) {
                    self.drill_copy.follow(named.point, ui.input(|input| input.modifiers.shift));
                }
            }
            if let Some(pitch) = self.drill_copy.paint(ui, rect, self.scene.camera, self.session.project()) {
                self.drill_copy.set_pitch(pitch);
            }
            ui.ctx().request_repaint();
            if response.drag_stopped_by(egui::PointerButton::Primary) || !ui.input(|input| input.pointer.primary_down())
            {
                match self.drill_copy.finish(&mut self.session) {
                    Ok(Some(copy)) => {
                        self.editor.select_node(Some(copy));
                        if let Err(error) = self.refresh() {
                            self.last_error = Some(error);
                        }
                    }
                    Ok(None) => {}
                    Err(error) => self.last_error = Some(error),
                }
            }
        } else if interactive
            && !contour_editing
            && !drawing
            && !boxing
            && !pulling
            && !filling
            && !measuring
            && !dimensioning
            && !voiding
            && !area_pulling
            && !pointer_over_gizmo
            && response.drag_started_by(egui::PointerButton::Primary)
            && ui.input(|input| input.modifiers.alt)
        {
            // A drag reports the place the pointer is now; the line is the one the press named, so
            // the pick and the copy's own origin read where the button went down (U132).
            let press = ui.input(|input| input.pointer.press_origin()).or_else(|| response.interact_pointer_pos());
            if let Some(pointer) = press
                && let Some(id) = self.pick_overlay(rect, pointer, &previewed)
                && self.session.project().drilling(id).is_some()
            {
                let aim = gizmo_math::Aim { camera: self.scene.camera, rect, pointer };
                let snap = crate::scene_snap::SceneSnap {
                    kinds: self.snaps,
                    contact: Some(self.session.contact()),
                    first: None,
                    axis_lock: false,
                    ignore_snaps: false,
                    sight: self.editor.flags().sight(),
                };
                if let Some(named) = crate::scene_snap::resolve(self.session.project(), aim, snap)
                    && self.drill_copy.start(self.session.project(), id, named.point)
                {
                    ui.ctx().request_repaint();
                }
            }
        }

        // The style and the shadow switch are frame data the renderer reads when it draws, so a
        // button in the cluster or the View tab changes the next frame without re-uploading a
        // buffer. The edge list is not: switching between form edges and the full triangulation
        // reads a different cached list, so the last upload is replayed when the switch flips.
        self.layout.apply_frame_display(&mut self.scene);
        self.scene.contact_shadows.strength = ui::display::display_strength(settings.viewport.shadow_strength);
        self.scene.floor_opacity = ui::display::floor_opacity(settings.viewport.floor_opacity);
        if self.scene.all_edges != settings.viewport.all_edges {
            self.scene.all_edges = settings.viewport.all_edges;
            if let Err(error) = self.upload_scene() {
                self.last_error = Some(error);
            }
        }
        // A drag preview commits nothing, but the frame can still follow a moved light: the shader
        // reads one uniform, so a sun direction or a point-light position updates without a mesh
        // rebuild. With no moved light the base lighting is already correct.
        //
        // One pass per view into the same target: the camera comes from the view, the region from its
        // rectangle, and the aspect ratio from the region, so a narrow view is not stretched by the
        // workspace's shape.
        let views = self.view_specs(area, &regions, points_per_pixel, settings.viewport.shadow_strength, &previewed);
        // The selected body's contact planes are quiet source-shaded geometry, not an always-on-top
        // overlay: the same pass that draws a light's pane tests depth, writes none, casts no shadow
        // and is ignored by picking, so a plane behind geometry stays hidden (U216, ADR 0384).
        let highlight = self.editor.contact_highlight();
        let selected = self
            .editor
            .selected_node()
            .and_then(|node| self.editor.contact_selected_plane(self.session.project(), node));
        let hovered = self.editor.selected_node().and_then(|node| self.editor.contact_hovered_plane(node));
        let bound = self.editor.selected_node().and_then(|node| {
            let binding = self.session.project().contact_host(node)?;
            Some(binding.target_plane())
        });
        let role_ink = |role, fill| ui::theme::contact_plane_role_ink(ui.ctx(), role, fill);
        let inks = ContactInks {
            muted_fill: role_ink(ui::theme::ContactPlaneRole::Muted, true),
            muted_stroke: role_ink(ui::theme::ContactPlaneRole::Muted, false),
            active_fill: role_ink(ui::theme::ContactPlaneRole::Active, true),
            active_stroke: role_ink(ui::theme::ContactPlaneRole::Active, false),
            source_fill: role_ink(ui::theme::ContactPlaneRole::Source, true),
            source_stroke: role_ink(ui::theme::ContactPlaneRole::Source, false),
            candidate_stroke: role_ink(ui::theme::ContactPlaneRole::Candidate, false),
        };
        let mut planes: Vec<_> = self
            .editor
            .selected_nodes()
            .iter()
            .flat_map(|node| plane_overlay(self.session.project(), *node, highlight, selected, hovered, bound, inks))
            .collect();
        // The active mate pair and the other candidates are depth-tested source geometry, never an
        // always-on-top face wash (U217).
        for (node, plane, style) in self
            .contact_gizmo
            .overlay_specs()
            .iter()
            .copied()
            .chain(self.translate_gizmo.contact_overlays())
            .chain(self.rotate_gizmo.contact_overlays())
        {
            planes.extend(styled_plane_overlay(self.session.project(), node, plane, style, inks));
        }
        let (contact_fills, contact_markers) =
            self.contact_gizmo.depth_overlays(ui, self.session.project(), points_per_pixel);
        planes.extend(contact_fills);
        planes.extend(self.mesh_selection_drawables());
        if let Some(target) = self.target.as_mut()
            && let Err(error) = target.planes(&planes)
        {
            self.last_error = Some(error);
        }
        let mut markers = self.collect_markers(ui, &regions, points_per_pixel, &previewed);
        markers.extend(contact_markers);
        //
        // The passes and the image are the only part of the frame that needs a GPU. A headless
        // application draws the window's own background in their place, so the scene rectangle, the
        // layers and the overlays are still exactly what the window would draw (U77).
        match self.target.as_mut() {
            Some(target) => {
                let lighting = if previewed.is_empty() {
                    self.scene.lighting.clone()
                } else {
                    crate::scene_build::authored_lighting_with(self.session.project(), &previewed, self.editor.flags())
                        .unwrap_or_else(|| self.scene.lighting.clone())
                };
                target.render(&self.scene, &lighting, &views, &markers);
                ui.painter().with_clip_rect(area).image(
                    target.texture_id,
                    area,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            }
            None => {
                ui.painter().with_clip_rect(area).rect_filled(area, 0.0, ui.visuals().extreme_bg_color);
            }
        }
        self.paint_render_panes(ui, &regions, target_leaf, opacity);
        self.paint_view_camera_modes(ui, &regions, ui::language(ui.ctx()));
        // The kept 2D interaction layers draw per view over the image: the camera passepartout
        // frame, the render overlay plate and the readable focus distance label. Scene markers
        // (light glyphs, brackets, selection outline, focus ring, dimension runs and mesh markers)
        // are depth-tested in the render pass instead.
        for (leaf, view_rect) in &regions {
            if self.layout.leaf(*leaf).is_some_and(|leaf| leaf.content() == LeafContent::Render) {
                continue;
            }
            let active = *leaf == self.layout.active();
            // A dragged camera moves the view through it live, so the overlays project from the
            // previewed placement too (U213).
            let camera = self.leaf_camera_with_preview(*leaf, &previewed);
            // The camera this leaf looks through, if any: its render field is drawn as a frame.
            let look_through = self.layout.leaf(*leaf).and_then(|leaf| leaf.camera_mode().camera());
            // Y69: the overlay plate sits inside the U213 frame, under its dashed border.
            self.paint_render_overlay_plate(ui, *leaf, *view_rect, look_through, ui::language(ui.ctx()));
            scene_gizmo::paint(
                ui,
                self.session.project(),
                scene_gizmo::GizmoView { viewport: *view_rect, look_through },
            );
            let focus_target = self.focus_target(look_through);
            let marker_visible = self.focus_marker_visible(focus_target);
            let _ = focus_gizmo::paint(
                ui,
                self.session.project(),
                focus_target,
                camera,
                *view_rect,
                active && marker_visible,
                active.then(|| self.focus_gizmo.target_pointer()).flatten(),
            );
        }
        // Drafting labels sit over the scene in world-anchored screen space; live dimension
        // previews draw in the same grammar while a dimension tool owns the pointer.
        crate::drafting_scene::paint_labels(ui, rect, self.scene.camera, &self.scene);
        self.dimension_gizmo.paint_handles(
            ui,
            rect,
            self.scene.camera,
            self.session.project(),
            self.editor.selected_dimension(),
        );
        // The pitch reading is a label over its depth-tested run.
        self.paint_dimensions(ui, rect);
        self.contact_gizmo.paint(ui, rect, self.scene.camera, self.session.project());
        // A contact face under a move or turn is shown by its depth-tested plane geometry in the
        // source pass; no always-on-top face wash is painted over the model (U217).
        let paint_target = gizmo_math::Target {
            camera: self.scene.camera,
            project: self.session.project(),
            contact: self.session.contact(),
            shapes: self.session.shapes(),
            selection: self.editor.selected_nodes(),
            targets: &targets,
            moves: settings.snaps.move_settings(),
            move_kind: MoveKind::of(shell.mode),
            rotate_kind: RotateKind::of(shell.mode),
            // Paint reads neither: the handles are drawn where the gizmo put them, and the step
            // belongs to the hand that drags them (U151).
            step: units::Length::ZERO,
            turn: None,
            // The handles lean with the frame the window chose, which is what the drawing shows (U152).
            orientation: shell.orientation,
            contact_move: settings.gizmo.contact_move,
            contact_rotate: settings.gizmo.contact_rotate,
        };
        // The object gizmo is hidden in mesh mode: it acts on the whole selection, not on vertices.
        if let Some(edit) = self.editor.contour_edit() {
            let action = self.contour_gizmo.paint(ui, rect, self.scene.camera, self.session.project(), edit);
            if let Some(action) = action {
                self.apply_contour_action(ui.ctx(), action);
            }
        } else if self.editor.drawing().is_some() {
            if let Some(draft) = self.editor.drawing() {
                self.draw_gizmo.paint(ui, rect, self.scene.camera, draft, self.editor.extrude_height());
            }
            // The plates are drawn whatever the pointer rests on, so the numbers stay beside the
            // point they belong to and a typed value costs no second move of the hand (ADR 0126).
            let action = self.draw_gizmo.show_fields(ui.ctx(), rect, &mut self.editor);
            match action {
                Ok(None) => {}
                Ok(Some(action)) => {
                    self.apply_draw_action(ui.ctx(), action);
                }
                Err(error) => self.last_error = Some(error),
            }
        } else if let Some(draft) = self.editor.points() {
            // The by-points tool draws its own preview: the rectangle with its ghost corner, or the
            // ring projected onto the plane the first three points span (U126).
            self.points_gizmo.paint(ui, rect, self.scene.camera, draft);
        } else if let Some(draft) = self.editor.drilling() {
            // The drill draws the mouth it has and the bore the hand is aiming, set square on the
            // axis the two clicks would name (K10).
            self.drilling_gizmo.paint(ui, rect, self.scene.camera, draft);
        } else if let Some(draft) = self.editor.box_draft().cloned() {
            let plane = WorkPlane::from_camera(self.scene.camera);
            box_gizmo::paint_box(ui, rect, self.scene.camera, plane, response.hover_pos(), &draft);
        } else if let Some(object) = mesh_object {
            let target = vertex_gizmo::MeshTarget {
                camera: self.scene.camera,
                project: self.session.project(),
                object,
                vertices: &mesh_vertices,
                kinds: self.snaps,
                sight: self.editor.flags().sight(),
            };
            self.vertex_gizmo.paint(ui, rect, target, handle_length);
        } else if pulling {
            self.extrude_gizmo.paint(ui, rect, self.scene.camera, self.session.project());
        } else if filling {
            self.fill_gizmo.paint(ui, rect, self.scene.camera);
        } else if let Some(measure) = self.editor.measure() {
            self.measure_gizmo.paint(ui, rect, self.scene.camera, measure);
        } else if let Some(draft) = self.editor.dimension() {
            self.dimension_gizmo.paint(ui, rect, self.scene.camera, self.session.project(), draft);
        } else if area_pulling {
            // The face under the pointer reads as the plate it is, so the click takes the area the
            // maker sees and not one a pixel beside it (G4).
            if let (Some(object), Some(area)) = (self.editor.area().object(), self.editor.area().region()) {
                area_gizmo::paint(ui, rect, self.scene.camera, self.session.project(), object, area);
            }
        } else if voiding {
            // The niche draws the cell it names: a wireframe box in the product's own frame, so the
            // void reads through the boards around it, with the three sides at its middle.
            if let Some(niche) = self.editor.void().niche() {
                self.void_gizmo.paint(ui, rect, self.scene.camera, self.session.project(), niche);
            }
        } else if navigating || locked_selection.is_some() {
            // The navigation gesture owns the viewport, and a locked selection owns nothing: an
            // axis under the pointer would compete with the camera drag, and a locked node draws no
            // handles because the drag it would start is refused.
        } else {
            // A box shows its grips instead of nothing: the faces and the base corners are the
            // three-side editor, and the placement handles still act beside them. The grips read the
            // drag's preview, so a carried frame's rings ride with it (X76).
            self.box_grips.paint(
                ui,
                rect,
                self.scene.camera,
                self.session.project(),
                self.grip_target(),
                self.preview(),
            );
            match Transform::of(shell.mode) {
                None => {}
                Some(Transform::Move | Transform::Object) => {
                    self.translate_gizmo.paint(ui, rect, paint_target, handle_length);
                }
                Some(Transform::Rotate | Transform::ObjectRotate) => {
                    self.rotate_gizmo.paint(ui, rect, paint_target, ring_factor)
                }
            }
        }
        // The rubber band is work-area paint: it lies over the image and the gizmos and under the
        // work cursor's own layer, and it is clipped to the view it was drawn in (ADR 0123).
        if let Some(band) = self.band {
            band.paint(ui, rect, theme::scene_ink(self.selection.ink()));
        }
        // The widget belongs to the view under the pointer, so clicking an axis snaps that view and
        // the readout names the camera it draws with.
        if !self.layout.active_camera_mode().is_pinned()
            && let Some(widget) = gizmo_rect
            && shell.cluster.widget_visible()
            && let Some(action) = self.gizmo.show(ui, widget, target_camera, settings.viewport.roll_step_degrees)
        {
            self.clear_overlay_on_view_action();
            match action {
                gizmo::GizmoAction::LookFrom(direction) => {
                    let fit = self.scene_fit();
                    self.layout.active_leaf_mut().look_from(direction, fit);
                }
                gizmo::GizmoAction::Home => self.home_view(),
                gizmo::GizmoAction::ToggleProjection => self.toggle_view_projection(),
                gizmo::GizmoAction::RollTo(degrees) => {
                    self.layout.active_leaf_mut().roll_to(degrees.radians_f64());
                }
                gizmo::GizmoAction::RollBy(degrees) => {
                    self.layout.active_leaf_mut().roll_by(degrees.radians_f64());
                }
            }
            self.scene.camera = self.leaf_camera(target_leaf);
        }

        // The compact camera picker beside the orientation widget lists the active leaf's camera
        // choices and snaps standard views without touching the document (U188).
        if shell.cluster.widget_visible()
            && let Some(widget) = gizmo_rect
            && let Some(picker_rect) = gizmo::camera_picker_rect(rect, chrome, widget)
        {
            let project = self.session.project();
            let cameras: Vec<(model::Id, String)> = project
                .query(&model::NodeQuery::any().with_kind(model::StructuralKind::Camera))
                .into_iter()
                .filter_map(|id| project.camera(id).map(|camera| (id, camera.name().to_owned())))
                .collect();
            let view = view_cluster::CameraPickerView {
                cameras: &cameras,
                mode: self.layout.active_camera_mode(),
                preset: self.layout.preset(target_leaf),
            };
            if let Some(pick) = view_cluster::camera_picker(ui, content, picker_rect, &mut shell.cluster, view, opacity)
            {
                self.clear_overlay_on_view_action();
                match pick {
                    view_cluster::CameraPick::Free => self.apply_view_camera_request(ViewCameraRequest::Free),
                    view_cluster::CameraPick::Authored(id) => {
                        self.apply_view_camera_request(ViewCameraRequest::LookFrom { camera: id, pinned: false });
                    }
                    view_cluster::CameraPick::Preset(preset) => self.apply_standard_view(preset),
                }
                ui.ctx().request_repaint();
            }
        }

        // The on-screen display hangs below the corner widget, or in the corner itself while the
        // cube is off: the block is a diagnostic a maker reads, so it does not go away with the
        // widget it happens to sit under (U106). It is paint, so it takes no click.
        if let Some(widget) = gizmo_rect
            && shell.cluster.osd_visible()
        {
            let lines = osd::lines(self.scene.camera, ui::language(ui.ctx()), self.osd.stats(&self.scene));
            let top = if shell.cluster.widget_visible() { widget.bottom() + osd::GAP } else { widget.top() };
            osd::paint(ui, rect, widget.right(), top + osd::height(lines.len()), &lines);
        }

        // The cluster floats over the drawn viewport, so it is the last thing painted inside it. The
        // tool card follows the pointer rather than the bottom centre, so the cluster never moves for
        // it (ADR 0119).
        if !active_leaf_render {
            let view = ClusterView {
                owns_view: !self.layout.active_camera_mode().is_pinned(),
                // The gesture the band in that row arms: window view state, so the shell holds it and
                // the cluster only reads it back (ADR 0113, U153).
                mode: shell.mode,
                projection: self.scene.camera.projection(),
                work_plane: WorkPlane::from_camera(target_camera).label(),
                layout: self.layout.kind(),
                maximized: self.layout.maximized(),
                preset: self.layout.preset(target_leaf),
                style: self.layout.active_style(),
                // The picker reaches the two free gestures only: the object tools keep the world's axes
                // their rule answers in (U152, ADR 0280).
                orientation: view_cluster::picker_offered(shell.mode).then_some(shell.orientation),
                contact_planes: view_cluster::contact_toggle_offered(shell.mode).then_some(match shell.mode {
                    TransformMode::Rotate | TransformMode::ObjectRotate => settings.gizmo.contact_rotate,
                    _ => settings.gizmo.contact_move,
                }),
                content: self.layout.active_content(),
            };
            let cluster_action =
                view_cluster::show(ui, content, &mut shell.cluster, view, &mut settings.snaps, opacity, 0.0);
            if cluster_action.is_some() {
                self.clear_overlay_on_view_action();
            }
            match cluster_action {
                Some(ClusterAction::SetMode(mode)) => shell.mode = mode,
                Some(ClusterAction::FrameAll) => self.frame_all(),
                Some(ClusterAction::Home) => self.home_view(),
                Some(ClusterAction::ToggleProjection) => self.toggle_view_projection(),
                Some(ClusterAction::SetLayout(kind)) => self.set_layout(kind),
                Some(ClusterAction::ToggleMaximize) => self.layout.toggle_maximized(),
                Some(ClusterAction::SetPreset(preset)) => self.apply_view_preset(preset),
                Some(ClusterAction::SetStyle(style)) => {
                    self.layout.set_active_style(style);
                    // The style is frame data the renderer reads per view at draw time, so no upload.
                    self.layout.apply_frame_display(&mut self.scene);
                }
                Some(ClusterAction::SetOrientation(orientation)) => shell.orientation = orientation,
                Some(ClusterAction::SetContactPlanes(on)) => {
                    match shell.mode {
                        TransformMode::Rotate | TransformMode::ObjectRotate => settings.gizmo.contact_rotate = on,
                        TransformMode::Move | TransformMode::Object => settings.gizmo.contact_move = on,
                        TransformMode::Select => {}
                    }
                    self.gizmo_changed = true;
                }
                Some(ClusterAction::OpenSettings) => shell.open_settings = true,
                Some(ClusterAction::SetContent(content)) => self.set_active_content(content),
                None => {}
            }
        }
        // Y69: the overlay strip is drawn over the scene and handles but under the tool card,
        // popups and cluster; it is present whenever the active leaf looks through an authored camera.
        let overlay_leaf = self.layout.active();
        if let Some((_, leaf_rect)) = regions.iter().find(|(leaf, _)| *leaf == overlay_leaf).copied() {
            let look_through = self
                .layout
                .leaf(overlay_leaf)
                .filter(|leaf| leaf.content() == LeafContent::Scene)
                .and_then(|leaf| leaf.camera_mode().camera());
            if look_through.is_some() {
                self.show_render_overlay_strip(
                    ui,
                    overlay_leaf,
                    leaf_rect,
                    look_through,
                    ui::language(ui.ctx()),
                    opacity,
                );
            }
        }
        self.show_tool_card(ui, content, pointer, opacity);
        self.show_draft_menu(ui, content, opacity);
        self.paint_view_frames(ui, content, &regions);
    }

    /// Draws the right-click menu of a running polyline and runs the kind it chose.
    ///
    /// A polyline keeps its chain, so the right button cannot finish it the way it finishes a fixed
    /// figure: the menu chooses whether the next segment is straight or an arc — the switch that
    /// used to sit on Tab — and offers the finish the tool card's check runs (ADR 0126, 0128, U115).
    fn show_draft_menu(&mut self, ui: &mut egui::Ui, viewport: egui::Rect, opacity: u32) {
        let Some((arc, can_finish)) = self
            .editor
            .drawing()
            .filter(|draft| draft.tool().closes())
            .map(|draft| (draft.arc_mode(), draft.points().len() >= 2))
        else {
            self.draft_menu.close();
            return;
        };
        let choice = self.draft_menu.show(ui, viewport, arc, can_finish, opacity);
        let Some(choice) = choice else {
            return;
        };
        match choice {
            ui::DraftMenuChoice::Line => {
                self.editor.set_drawing_arc_mode(false);
            }
            ui::DraftMenuChoice::Arc => {
                self.editor.set_drawing_arc_mode(true);
            }
            // Finish is the card's own finish: the same commit path, so a chain committed from
            // the menu, from the card and by Enter cannot differ.
            ui::DraftMenuChoice::Finish => {
                if let Err(error) = self.commit_drawing(ui::language(ui.ctx())) {
                    self.last_error = Some(error);
                }
            }
        }
        ui.ctx().request_repaint();
    }

    /// Draws the context menu a right click opened and runs the one entry it chose.
    ///
    /// The list is `ui::node_actions`, the same one the tree row draws, so a capability
    /// cannot reach one surface and miss the other (U92). The chosen entry goes to the editor: a
    /// document edit is dispatched as its command and is one undo entry, while a view entry writes
    /// session state and leaves no revision behind.
    /// The innermost open group whose bracketed world box the pointer ray crosses (U254).
    fn open_group_under_pointer(&self, rect: egui::Rect, pointer: egui::Pos2) -> Option<Id> {
        let ray = gizmo_math::ray_to(pointer, rect, self.scene.camera);
        let open = self.editor.open_containers();
        let project = self.session.project();
        let mut best: Option<(usize, Id)> = None;
        for level in &self.level_bounds {
            if !open.contains(&level.id) {
                continue;
            }
            if !project.container(level.id).is_some_and(|container| !container.is_product()) {
                continue;
            }
            let Some(corners) = level.corners else { continue };
            let mut min = corners[0];
            let mut max = corners[0];
            for corner in &corners[1..] {
                min = min.min(*corner);
                max = max.max(*corner);
            }
            if !ray_meets_box(ray, min, max) {
                continue;
            }
            let depth = node_depth(project, level.id);
            if best.is_none_or(|(best_depth, _)| depth > best_depth) {
                best = Some((depth, level.id));
            }
        }
        best.map(|(_, id)| id)
    }

    pub(crate) fn show_context_menu(&mut self, ui: &mut egui::Ui, viewport: egui::Rect, opacity: u32) {
        let source = ui::MenuSource {
            project: self.session.project(),
            flags: self.editor.flags(),
            selection: self.editor.selected_nodes(),
            active_product: self.session.active_product(),
            // A tool in hand is what the next click is about, so its popup is the operation's menu
            // and not the node's (U128).
            fill: self.editor.fill_arm().map(|_| self.editor.panel_build()),
            open_group: None,
        };
        let Some(action) = self.context_menu.show(ui, viewport, &source, opacity) else {
            return;
        };
        let lang = ui::language(ui.ctx());
        let filling = self.editor.fill_arm().is_some();
        if let Err(error) = self.editor.apply_node_action(&mut self.session, action, lang) {
            self.last_error = Some(error);
        }
        // The menu can end the fill (X143): its ghost, its plates and the keyboard they took go
        // with the arm on this press, so nothing of the mode outlives the row that closed it.
        if filling && self.editor.fill_arm().is_none() {
            self.reset_fill(ui.ctx());
        }
        ui.ctx().request_repaint();
    }

    /// Takes the selected piece in hand for the object move, unless it may travel nowhere.
    ///
    /// The click has already named the piece and set the selection, so this reads the selection and
    /// asks the document what may move: a piece with no allowed axis, a locked piece and an empty
    /// selection are all left alone, and the click stays an ordinary selection.
    fn take_body(&mut self, pointer: egui::Pos2) {
        let selection = self.editor.selected_nodes();
        let project = self.session.project();
        if selection.is_empty() || project.move_axes(selection) == [false, false, false] {
            return;
        }
        if self.editor.locked_selection(project).is_some() {
            return;
        }
        // The hold itself starts on the next frame, from this point: the gizmo has already run for
        // the frame this click was read in.
        self.translate_gizmo.grab(pointer);
    }

    /// Whether the object move is carrying a piece, for the status bar's own words (N24).
    pub(crate) fn holding_piece(&self) -> bool {
        self.translate_gizmo.is_following()
    }

    /// Settles what the carry asks of the pointer this frame (X69).
    ///
    /// The work area draws its own square and hides the system arrow (X40), so the carry asks the
    /// *window* for nothing at all: on a Wayland session the system pointer cannot be moved
    /// (`set_cursor_position` answers `NotSupported`), and a cursor shown through a viewport command
    /// fights `egui-winit`'s own icon, which re-shows it on every icon change. The carry keeps a hand
    /// of its own instead — [`Document::carry_hand`] — and the pointer is simply not drawn while a
    /// camera gesture slides the view under the piece it holds.
    pub(crate) fn carry_cursor(&mut self, _ctx: &egui::Context, gesture: bool) {
        self.cursor_hidden = gesture && self.translate_gizmo.is_following();
    }

    /// Whether the carry has put the pointer away this frame, for the shell's own square.
    ///
    /// Hiding the pointer is a question of not drawing it: a square standing still over a scene
    /// sliding under it is the picture of a piece being left behind, and it is not what happens.
    pub(crate) fn hides_pointer(&self) -> bool {
        self.cursor_hidden
    }

    /// Where the carry's hand is on screen, when it is not where the system pointer is.
    ///
    /// A camera gesture moves the view and the piece stays, so the hand is put back on the middle of
    /// the piece and the square is drawn there; the mouse then moves that hand by its own movement,
    /// so dragging carries the piece from the piece (X69).
    pub(crate) fn carry_hand(&self) -> Option<egui::Pos2> {
        self.translate_gizmo.hand()
    }

    /// The world distance the carried piece has travelled, for a test that watches the preview.
    ///
    /// The preview lives in the session overlay and the document is untouched until the drop, so a
    /// test cannot read the moved box from the project.
    #[cfg(test)]
    pub(crate) fn carried_delta(&self) -> geom::DVec3 {
        self.translate_gizmo.drag_delta()
    }

    /// The step and the turn the last frame handed the drag, for a test that reads what a gesture
    /// lands on without performing it (U156).
    #[cfg(test)]
    pub(crate) fn target_steps(&self) -> (units::Length, Option<units::Degrees>) {
        self.target_steps
    }

    /// The rectangle the open context menu drew last frame, which the shell hands to `Chrome`.
    pub(crate) fn menu_rect(&self) -> Option<egui::Rect> {
        self.context_menu.rect()
    }

    /// Switches what the active viewport leaf shows (U219): scene editing or a live render pane.
    pub(crate) fn set_active_content(&mut self, content: LeafContent) {
        self.clear_overlay_on_view_action();
        self.layout.set_active_content(content);
    }

    /// Switches one leaf of a pane key back or into a live render pane (U219).
    pub(crate) fn set_pane_content(&mut self, key: PaneKey, content: LeafContent) {
        self.clear_overlay_on_view_action();
        if key.layout == self.layout.kind()
            && let Some(leaf) = self.layout.leaf_mut(key.leaf)
        {
            leaf.set_content(content);
        }
    }

    /// The render slot's place, creating a live pane on first use in Camera mode so its first drag
    /// asks for a draft (U219).
    pub(crate) fn render_slot_mut(
        &mut self,
        slot: crate::render_place::RenderSlot,
    ) -> &mut crate::render_place::RenderPlace {
        match slot {
            crate::render_place::RenderSlot::Place => &mut self.render_place,
            crate::render_place::RenderSlot::Pane(key) => {
                let performance = self.render_performance;
                let volume = self.render_volume.clone();
                self.render_panes.entry(key).or_insert_with(|| {
                    let mut place = crate::render_place::RenderPlace::live_pane();
                    place.set_performance(performance);
                    volume.apply_to(place.settings_mut());
                    place
                })
            }
        }
    }

    /// The render slot's place without creating one.
    pub(crate) fn render_slot(
        &self,
        slot: crate::render_place::RenderSlot,
    ) -> Option<&crate::render_place::RenderPlace> {
        match slot {
            crate::render_place::RenderSlot::Place => Some(&self.render_place),
            crate::render_place::RenderSlot::Pane(key) => self.render_panes.get(&key),
        }
    }

    /// The live render slots of the current layout, creating each pane's place on first use (U219).
    pub(crate) fn render_pane_slots(&mut self) -> Vec<crate::render_place::RenderSlot> {
        let layout = self.layout.kind();
        let leaves: Vec<LeafId> = self
            .layout
            .regions(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1.0, 1.0)))
            .into_iter()
            .map(|(leaf, _)| leaf)
            .filter(|leaf| self.layout.leaf(*leaf).is_some_and(|leaf| leaf.content() == LeafContent::Render))
            .collect();
        leaves
            .into_iter()
            .map(|leaf| {
                let slot = crate::render_place::RenderSlot::Pane(PaneKey { layout, leaf });
                let _ = self.render_slot_mut(slot);
                slot
            })
            .collect()
    }

    /// Polls every live render pane's worker, returning whether any changed or is still running
    /// (U219).
    pub(crate) fn poll_render_panes(
        &mut self,
        ctx: &egui::Context,
        render_state: Option<&eframe::egui_wgpu::RenderState>,
    ) -> bool {
        let mut changed = false;
        for place in self.render_panes.values_mut() {
            // Y64: a running pane is not a change; `poll` schedules its own ~30 ms timer and a new
            // snapshot or finished run returns true for one immediate repaint.
            changed |= place.poll(ctx, render_state);
        }
        changed
    }

    /// Takes the actions the live render panes asked for this frame (U219).
    pub(crate) fn take_render_pane_actions(
        &mut self,
    ) -> Vec<(crate::render_place::RenderSlot, ui::render_page::Action)> {
        std::mem::take(&mut self.render_pane_actions)
    }

    /// The overlay strip rectangle drawn last frame, which the shell hands to `Chrome` so its
    /// clicks are chrome rather than scene picks (Y69).
    pub(crate) fn render_overlay_rect(&self) -> Option<egui::Rect> {
        self.overlay_rect
    }

    /// The quick-render camera badge rectangles the last frame drew, handed to `Chrome` (Y73).
    pub(crate) fn quick_render_rects(&self) -> &[egui::Rect] {
        &self.quick_render_rects
    }

    /// Takes the overlay action a click asked for this frame (Y69).
    pub(crate) fn take_render_overlay_action(&mut self) -> Option<render_overlay::OverlayAction> {
        self.render_overlay_action.take()
    }

    /// The render state this tab's target owns, for handing textures back (Y69).
    fn render_overlay_state(&self) -> Option<egui_wgpu::RenderState> {
        self.target.as_ref().map(|target| target.render_state.clone())
    }

    /// Copies the Render place's current numbers before an overlay run (Y69): the camera film
    /// aspect is exact, the area is always the whole camera frame, and the learned pass and light
    /// mix stay Render-place concerns of the full render.
    fn overlay_render_settings(&self, camera_size: model::CameraSize) -> ui::render_page::Settings {
        let mut settings = self.render_place.settings_snapshot();
        settings.area = ui::render_page::RenderArea::Full;
        settings.width = camera_size.width();
        settings.height = camera_size.height();
        settings.auto_size = false;
        settings.neural = false;
        settings.light_mix = false;
        settings.clamp(crate::render_place::RenderPlace::bounds());
        settings
    }

    /// Whether an editor tool, draft, preview or drag is active, for overlay clearing (Y69).
    fn overlay_tool_active(&self) -> bool {
        let editor = &self.editor;
        editor.drawing().is_some()
            || editor.points().is_some()
            || editor.drilling().is_some()
            || editor.box_draft().is_some()
            || editor.sweep_arm().is_some()
            || editor.loft_arm().is_some()
            || editor.fill_arm().is_some()
            || editor.insert_arm().is_some()
            || editor.contact_arm().is_some()
            || editor.measure().is_some()
            || editor.void_armed()
            || editor.area_pull().is_some()
            || editor.boolean_arm().is_some()
            || editor.mesh_edit().is_some()
            || editor.contour_edit().is_some()
            || self.preview().is_some()
            || self.extrude_gizmo.is_active()
            || self.box_grips.is_dragging()
            || self.contour_gizmo.is_dragging()
            || self.focus_gizmo.is_dragging()
            || self.gizmo.is_dragging()
            || self.layout.dragging_axis().is_some()
            || self.translate_gizmo.is_dragging()
            || self.translate_gizmo.is_following()
            || self.rotate_gizmo.is_dragging()
            || self.vertex_gizmo.is_dragging()
    }

    /// Clears any active overlay or stale error when the view/camera/leaf changes (Y69).
    pub(crate) fn clear_overlay_on_view_action(&mut self) {
        let state = self.render_overlay_state();
        self.clear_render_overlay_with(state.as_ref());
    }

    /// Clears the overlay with an explicit render state, for actions handled by the shell (Y69).
    pub(crate) fn clear_render_overlay_with(&mut self, state: Option<&egui_wgpu::RenderState>) {
        let alive = self.render_overlay.is_active()
            || self.render_overlay.error().is_some()
            || self.render_overlay.place().overlay_is_running()
            || self.render_overlay.place().picture().is_some();
        if !alive {
            return;
        }
        self.render_overlay.clear(state);
        self.render_overlay_action = None;
        self.overlay_rect = None;
        self.quick_render_rects.clear();
    }

    /// Clears the overlay using this tab's own render state (Y69).
    pub(crate) fn clear_render_overlay(&mut self) {
        let state = self.render_overlay_state();
        self.clear_render_overlay_with(state.as_ref());
    }

    /// Escape's last chance: cancels/clears an overlay when nothing else owns the key (Y69).
    fn render_overlay_escape(&mut self) -> bool {
        if self.render_overlay.is_active() || self.render_overlay.error().is_some() {
            self.clear_render_overlay();
            true
        } else {
            false
        }
    }

    /// Installs a running placeholder overlay target for the headless frame tests (Y69).
    #[cfg(test)]
    pub(crate) fn hold_test_render_overlay(&mut self) {
        let active = self.layout.active();
        let Some(camera_id) = self.layout.leaf(active).and_then(|leaf| leaf.camera_mode().camera()) else {
            return;
        };
        let Some(camera_size) = self.session.project().camera(camera_id).map(model::CameraNode::size) else {
            return;
        };
        let camera = self.leaf_camera(active);
        let snapshot = render_overlay::OverlaySnapshot::of(
            &self.render_place.settings_snapshot(),
            self.session.project().environment(),
            self.render_stamp(),
        );
        let target = render_overlay::OverlayTarget {
            layout: self.layout.kind(),
            leaf: active,
            camera_id,
            camera_size,
            camera,
            mode: ui::TransformMode::Select,
            navigation: None,
            tool_active: self.overlay_tool_active(),
            snapshot,
            samples: 8,
            long_side: 480,
        };
        self.render_overlay.place_mut().hold_test_draft();
        self.render_overlay.begin(target);
    }

    /// Shows or hides the overlay plate while keeping its result and run (Y69).
    pub(crate) fn set_render_overlay_visible(&mut self, visible: bool) {
        self.render_overlay.set_visible(visible);
    }

    /// Starts or redraws the fast render overlay of the active leaf's authored camera (Y69).
    pub(crate) fn start_render_overlay(
        &mut self,
        ctx: &egui::Context,
        render_state: Option<&egui_wgpu::RenderState>,
        mode: ui::TransformMode,
        navigation: Option<NavigationMode>,
    ) {
        let active = self.layout.active();
        let Some(leaf) = self.layout.leaf(active) else { return };
        if leaf.content() != LeafContent::Scene {
            return;
        }
        let Some(camera_id) = leaf.camera_mode().camera() else { return };
        let Some(camera_size) = self.session.project().camera(camera_id).map(model::CameraNode::size) else {
            self.render_overlay.fail(render_state, "the camera this view looked through is gone".to_owned());
            return;
        };
        let camera = self.leaf_camera(active);
        let environment = self.session.project().environment().clone();
        let main_settings = self.render_place.settings_snapshot();
        let snapshot = render_overlay::OverlaySnapshot::of(&main_settings, &environment, self.render_stamp());
        let settings = self.overlay_render_settings(camera_size);
        let content =
            self.scene_rect.unwrap_or_else(|| egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0)));
        let leaf_rect = self
            .layout
            .regions(content)
            .into_iter()
            .find(|(leaf, _)| *leaf == active)
            .map(|(_, rect)| rect)
            .unwrap_or(content);
        let frame_rect = crate::scene_gizmo::camera_render_frame(leaf_rect, camera_size).unwrap_or(leaf_rect);
        let ppp = ctx.pixels_per_point();
        let longest = frame_rect.width().max(frame_rect.height()) * ppp;
        let long_side = if longest.is_finite() && longest > 0.0 {
            longest.round().clamp(r#final::MIN_SIDE as f32, r#final::MAX_SIDE as f32) as u32
        } else {
            960
        };
        let limits = crate::render_place::OverlayLimits {
            long_side,
            samples: settings.samples,
            budget_seconds: (settings.budget_seconds > 0).then_some(settings.budget_seconds as f32),
        };
        let target = render_overlay::OverlayTarget {
            layout: self.layout.kind(),
            leaf: active,
            camera_id,
            camera_size,
            camera,
            mode,
            navigation,
            tool_active: self.overlay_tool_active(),
            snapshot,
            samples: settings.samples,
            long_side,
        };
        let frame = match self.render_frame() {
            Ok(frame) => frame,
            Err(error) => {
                self.render_overlay.fail(render_state, error);
                return;
            }
        };
        let revision = self.session.project().revision().get();
        let revisions = self.render_revisions_for(camera);
        let camera_look = crate::scene_build::camera_look_by_id(self.session.project(), camera_id).cloned();
        let scene_path = self.path().map(Path::to_path_buf);
        {
            let place = self.render_overlay.place_mut();
            place.prepare_overlay(settings, limits);
            place.set_camera_frame(Some(camera_size));
            place.set_camera_look(camera_look);
            place.set_revisions(revisions);
            if let Err(error) = place.prepare_environment(scene_path.as_deref(), &environment) {
                self.render_overlay.fail(render_state, error);
                return;
            }
        }
        let started = self.render_overlay.place_mut().start_overlay_draft(ctx, render_state, frame, camera, revision);
        match started {
            Ok(()) => {
                self.render_overlay.begin(target);
                self.render_overlay.clear_error();
                ctx.request_repaint();
            }
            Err(error) => self.render_overlay.fail(render_state, error),
        }
    }

    /// Polls the tab's overlay worker and lifts a failed run into its error sentence (Y69).
    pub(crate) fn poll_render_overlay(
        &mut self,
        ctx: &egui::Context,
        render_state: Option<&egui_wgpu::RenderState>,
    ) -> bool {
        if !self.render_overlay.is_active() && self.render_overlay.error().is_some() {
            return false;
        }
        self.render_overlay.poll(ctx, render_state)
    }

    /// Takes the due progressive accumulation of the active overlay (Y69).
    pub(crate) fn take_due_overlay_progressive(&mut self, now: Instant) -> bool {
        if self.render_overlay.target().is_none() {
            return false;
        }
        if self.render_overlay.is_outdated() {
            self.render_overlay.place_mut().stop_overlay_waiting();
            return false;
        }
        self.render_overlay.place_mut().take_due_overlay_progressive(now)
    }

    /// Starts progressive accumulation for the active overlay (Y69).
    pub(crate) fn start_overlay_progressive(
        &mut self,
        ctx: &egui::Context,
        render_state: Option<&egui_wgpu::RenderState>,
    ) -> Result<(), String> {
        let Some(target) = self.render_overlay.target().cloned() else {
            return Ok(());
        };
        let active = self.layout.active();
        let camera = self.leaf_camera(active);
        let frame = self.render_frame()?;
        let revision = self.session.project().revision().get();
        let revisions = self.render_revisions_for(camera);
        let place = self.render_overlay.place_mut();
        place.set_revisions(revisions);
        place.set_camera_frame(Some(target.camera_size));
        place.start_overlay_progressive(ctx, render_state, frame, camera, revision)
    }

    /// Synchronises the overlay with the active view and the document once per frame (Y69).
    ///
    /// A camera/view/leaf/tool change clears and cancels it; a document, visibility, material,
    /// environment or render-setting change marks the kept plate out of date. Nothing here writes
    /// the document, the workspace or the Render place's kept picture.
    pub(crate) fn sync_render_overlay(&mut self, shell: &crate::Shell) {
        let Some(target) = self.render_overlay.target().cloned() else { return };
        let active = self.layout.active();
        let project = self.session.project();
        let leaf = self.layout.leaf(active);
        let layout_ok = self.layout.kind() == target.layout && active == target.leaf;
        let leaf_ok = leaf.is_some_and(|leaf| {
            leaf.content() == LeafContent::Scene && leaf.camera_mode().camera() == Some(target.camera_id)
        });
        let camera_size = project.camera(target.camera_id).map(model::CameraNode::size);
        let camera = self.leaf_camera(active);
        let camera_ok = camera_size == Some(target.camera_size) && camera == target.camera;
        let tool_changed = self.overlay_tool_active() != target.tool_active
            || shell.mode != target.mode
            || shell.cluster.navigation != target.navigation;
        if !layout_ok || !leaf_ok || !camera_ok || tool_changed {
            self.clear_overlay_on_view_action();
            return;
        }
        let outdated =
            !target.snapshot.matches(self.render_place.settings_ref(), project.environment(), self.render_stamp());
        if outdated && !self.render_overlay.is_outdated() {
            self.render_overlay.place_mut().cancel_overlay_run();
        }
        self.render_overlay.set_outdated(outdated);
    }

    /// Paints the overlay plate inside the U213 frame rectangle, under the frame and handles (Y69).
    fn paint_render_overlay_plate(
        &self,
        ui: &egui::Ui,
        leaf: LeafId,
        view_rect: egui::Rect,
        camera_id: Option<Id>,
        lang: Lang,
    ) {
        if !self.render_overlay.is_active() || !self.render_overlay.is_visible() {
            return;
        }
        let Some(target) = self.render_overlay.target() else { return };
        if target.leaf != leaf || Some(target.camera_id) != camera_id {
            return;
        }
        let Some(picture) = self.render_overlay.place().picture() else { return };
        let Some(frame) = crate::scene_gizmo::camera_render_frame(view_rect, target.camera_size) else {
            return;
        };
        render_overlay::paint_plate(ui, frame, view_rect, picture, self.render_overlay.plate_badge(), lang);
    }

    /// Draws the compact overlay strip inside the authored camera frame and records its action and
    /// chrome rectangle (Y69).
    fn show_render_overlay_strip(
        &mut self,
        ui: &mut egui::Ui,
        leaf: LeafId,
        view_rect: egui::Rect,
        camera_id: Option<Id>,
        lang: Lang,
        opacity: u32,
    ) {
        let Some(camera_id) = camera_id else { return };
        let Some(camera) = self.session.project().camera(camera_id) else { return };
        let Some(frame) = crate::scene_gizmo::camera_render_frame(view_rect, camera.size()) else { return };
        let outcome = render_overlay::show_strip(
            ui,
            render_overlay::StripArea { view: view_rect, frame, leaf, camera_id },
            &self.render_overlay,
            lang,
            opacity,
        );
        if outcome.rect.is_positive() {
            self.overlay_rect = Some(outcome.rect);
        }
        if let Some(action) = outcome.action {
            self.render_overlay_action = Some(action);
        }
    }

    /// Starts the full render a slot asks for, from this document's frame and chosen camera (U219).
    pub(crate) fn start_render_on(
        &mut self,
        slot: crate::render_place::RenderSlot,
        ctx: &egui::Context,
        render_state: Option<&eframe::egui_wgpu::RenderState>,
    ) -> Result<(), String> {
        let frame = self.render_frame()?;
        let stamp = self.render_stamp();
        let (camera, revision, light_ids, light_bases, camera_frame, camera_look) = {
            let project = self.session.project();
            let choice = self
                .render_slot(slot)
                .map(|place| place.effective_camera_choice(project.active_camera(), |id| project.camera(id).is_some()))
                .unwrap_or(ui::render_page::CameraChoice::View);
            let camera_frame = match choice {
                ui::render_page::CameraChoice::Camera(id) => project.camera(id).map(model::CameraNode::size),
                ui::render_page::CameraChoice::View => None,
            };
            let camera_look = match choice {
                ui::render_page::CameraChoice::Camera(id) => {
                    crate::scene_build::camera_look_by_id(project, id).cloned()
                }
                ui::render_page::CameraChoice::View => None,
            };
            let camera = self
                .render_slot(slot)
                .map(|place| place.camera_for(crate::render_camera_base(project, self.camera(), choice)))
                .unwrap_or_else(|| self.camera());
            let flags = self.editor.flags();
            let light_ids = crate::scene_build::authored_lighting_slots(project, flags, None)
                .map(|(_, slots)| slots.to_final())
                .unwrap_or_default();
            let light_bases: Vec<(u64, [f32; 3])> = project
                .query(&model::NodeQuery::any().with_kind(model::StructuralKind::Light))
                .into_iter()
                .filter_map(|id| project.light(id).map(|light| (id.get(), light.color())))
                .collect();
            if self.render_slot(slot).is_none() {
                return Err("the render pane has no place to start".to_owned());
            }
            (camera, project.revision().get(), light_ids, light_bases, camera_frame, camera_look)
        };
        let revisions = self.render_revisions_for(camera);
        self.render_slot_mut(slot).set_revisions(revisions);
        self.render_slot_mut(slot).set_camera_frame(camera_frame);
        self.render_slot_mut(slot).set_camera_look(camera_look);
        let plan = {
            let project = self.session.project();
            let Some(place) = self.render_slot(slot) else {
                return Err("the render pane has no place to start".to_owned());
            };
            place.plan(camera, Some(project))
        };
        let scene_path = self.path().map(std::path::Path::to_path_buf);
        let environment = self.session.project().environment().clone();
        {
            let place = self.render_slot_mut(slot);
            place.set_light_ids(light_ids);
            place.set_light_bases(light_bases);
            place.set_plan(plan);
            place.set_trace(ui::render_page::SceneTrace { camera, frame: stamp });
            place.prepare_environment(scene_path.as_deref(), &environment)?;
        }
        self.render_slot_mut(slot).start(ctx, render_state, frame, camera, revision)
    }

    /// Starts the interactive camera draft a slot asks for (U219).
    pub(crate) fn start_draft_on(
        &mut self,
        slot: crate::render_place::RenderSlot,
        ctx: &egui::Context,
        render_state: Option<&eframe::egui_wgpu::RenderState>,
    ) -> Result<(), String> {
        self.start_preview_on(slot, ctx, render_state, false)
    }

    /// Starts the Progressive Preview a still live pane asks for after its delay (Y66).
    pub(crate) fn start_progressive_on(
        &mut self,
        slot: crate::render_place::RenderSlot,
        ctx: &egui::Context,
        render_state: Option<&eframe::egui_wgpu::RenderState>,
    ) -> Result<(), String> {
        self.start_preview_on(slot, ctx, render_state, true)
    }

    fn start_preview_on(
        &mut self,
        slot: crate::render_place::RenderSlot,
        ctx: &egui::Context,
        render_state: Option<&eframe::egui_wgpu::RenderState>,
        progressive: bool,
    ) -> Result<(), String> {
        let frame = self.render_frame()?;
        let (camera, revision, camera_frame, camera_look) = {
            let project = self.session.project();
            let choice = self
                .render_slot(slot)
                .map(|place| place.effective_camera_choice(project.active_camera(), |id| project.camera(id).is_some()))
                .unwrap_or(ui::render_page::CameraChoice::View);
            let camera_frame = match choice {
                ui::render_page::CameraChoice::Camera(id) => project.camera(id).map(model::CameraNode::size),
                ui::render_page::CameraChoice::View => None,
            };
            let camera_look = match choice {
                ui::render_page::CameraChoice::Camera(id) => {
                    crate::scene_build::camera_look_by_id(project, id).cloned()
                }
                ui::render_page::CameraChoice::View => None,
            };
            let camera = self
                .render_slot(slot)
                .map(|place| place.camera_for(crate::render_camera_base(project, self.camera(), choice)))
                .unwrap_or_else(|| self.camera());
            (camera, project.revision().get(), camera_frame, camera_look)
        };
        let revisions = self.render_revisions_for(camera);
        let scene_path = self.path().map(std::path::Path::to_path_buf);
        let environment = self.session.project().environment().clone();
        {
            let place = self.render_slot_mut(slot);
            place.set_revisions(revisions);
            place.set_camera_frame(camera_frame);
            place.set_camera_look(camera_look);
            place.prepare_environment(scene_path.as_deref(), &environment)?;
        }
        if progressive {
            self.render_slot_mut(slot).start_progressive(ctx, render_state, frame, camera, revision)
        } else {
            self.render_slot_mut(slot).start_draft(ctx, render_state, frame, camera, revision)
        }
    }

    /// Paints every live render pane of the current layout into its leaf's region (U219), with its
    /// compact view switcher above the control bar (U233).
    fn paint_render_panes(
        &mut self,
        ui: &mut egui::Ui,
        regions: &[(LeafId, egui::Rect)],
        active: LeafId,
        opacity: u32,
    ) {
        let lang = ui::language(ui.ctx());
        let layout = self.layout.kind();
        let panes: Vec<(LeafId, egui::Rect, PaneKey, Option<ui::display::OpeningView>, LeafContent)> = regions
            .iter()
            .filter_map(|(leaf, rect)| {
                let leaf_state = self.layout.leaf(*leaf)?;
                let content = leaf_state.content();
                let preset = self.layout.preset(*leaf);
                (content == LeafContent::Render).then_some((
                    *leaf,
                    *rect,
                    PaneKey { layout, leaf: *leaf },
                    preset,
                    content,
                ))
            })
            .collect();
        if panes.is_empty() {
            return;
        }
        let mut places = std::mem::take(&mut self.render_panes);
        let mut actions = Vec::new();
        let mut view_actions = Vec::new();
        for (leaf_id, rect, key, preset, content) in panes {
            let performance = self.render_performance;
            let place = places.entry(key).or_insert_with(|| {
                let mut place = crate::render_place::RenderPlace::live_pane();
                place.set_performance(performance);
                place
            });
            place.warm(self.target.as_ref().map(|target| &target.render_state));
            {
                let project = self.session.project();
                let choice = place.effective_camera_choice(project.active_camera(), |id| project.camera(id).is_some());
                let look = match choice {
                    ui::render_page::CameraChoice::Camera(id) => {
                        crate::scene_build::camera_look_by_id(project, id).cloned()
                    }
                    ui::render_page::CameraChoice::View => None,
                };
                let label = crate::scene_build::camera_look_label(look.as_ref(), lang);
                if place.set_camera_look(look) {
                    ui.ctx().request_repaint();
                }
                place.set_camera_look_label(label);
            }
            let args = self.render_page_args(place, lang);
            let scene_name = self.file_name(lang);
            let stage = place.stage();
            let picture = place.picture();
            let mode = place.mode();
            let draft = place.is_draft_shown();
            let denoise_available = place.denoise_available();
            let (settings, has_image, saved, view) = place.page_parts();
            let page = ui::render_page::Page {
                scene: &scene_name,
                cameras: &args.cameras,
                lights: &args.lights,
                regions: &args.regions,
                camera_settings: None,
                region_frame: args.region_frame,
                camera_selected: args.camera_selected,
                camera_size: args.camera_size,
                camera_free: args.camera_free,
                environment: &args.environment,
                trace: args.trace,
                settings,
                bounds: crate::render_place::RenderPlace::bounds(),
                stage: &stage,
                picture,
                has_image,
                denoise_available,
                saved,
                mode,
                view,
                draft,
            };
            let id = ui.make_persistent_id(("render.pane", key));
            if let Some(action) = ui::render_page::pane_show(ui, rect, id, leaf_id == active, page) {
                actions.push((crate::render_place::RenderSlot::Pane(key), action));
            }
            let switcher = ui::render_page::pane_layout(rect).switcher;
            let view = view_cluster::RenderSwitcherView { layout, preset, content };
            let switcher_id = ui.make_persistent_id(("render.switcher", key));
            if let Some(action) =
                view_cluster::render_switcher(ui, switcher, switcher_id, place.view_menu_open(), view, opacity)
            {
                view_actions.push((key, action));
            }
        }
        self.render_panes = places;
        self.render_pane_actions.extend(actions);
        for (key, action) in view_actions {
            match action {
                ClusterAction::SetLayout(kind) => self.set_layout(kind),
                ClusterAction::SetPreset(preset) => {
                    self.layout.set_active(key.leaf);
                    self.apply_view_preset(preset);
                }
                ClusterAction::SetContent(content) => {
                    self.layout.set_active(key.leaf);
                    self.set_pane_content(key, content);
                    self.scene.camera = self.active_view_camera();
                }
                _ => {}
            }
        }
    }

    /// The page arguments of one render place: cameras, lights, regions and environment (U219).
    fn render_page_args(&self, place: &crate::render_place::RenderPlace, lang: text::Lang) -> RenderPageArgs {
        let project = self.session.project();
        let mut cameras: Vec<ui::render_page::CameraOption> = project
            .camera_ids()
            .into_iter()
            .filter_map(|id| {
                project.camera(id).map(|camera| ui::render_page::CameraOption {
                    choice: ui::render_page::CameraChoice::Camera(id),
                    name: camera.name().to_owned(),
                })
            })
            .collect();
        cameras.push(ui::render_page::CameraOption {
            choice: ui::render_page::CameraChoice::View,
            name: text::Message::RenderViewCameraName.text(lang).to_owned(),
        });
        let camera_selected = place.effective_camera_choice(project.active_camera(), |id| project.camera(id).is_some());
        let camera_size = match camera_selected {
            ui::render_page::CameraChoice::Camera(id) => project.camera(id).map(model::CameraNode::size),
            ui::render_page::CameraChoice::View => None,
        };
        let camera_base = crate::render_camera_base(project, self.camera(), camera_selected);
        let region_camera = place.camera_for(camera_base);
        let region_frame = place.region_frame(region_camera, Some(project));
        let trace = ui::render_page::SceneTrace { camera: region_camera, frame: self.render_stamp() };
        let flags = self.editor.flags();
        let lights: Vec<ui::render_page::LightOption> = project
            .query(&model::NodeQuery::any().with_kind(model::StructuralKind::Light))
            .into_iter()
            .filter_map(|id| {
                let light = project.light(id)?;
                let on = !flags.hides(project, id);
                let mut blocked = false;
                let mut parent = project.parent_of(id);
                while let Some(ancestor) = parent {
                    if flags.is_hidden(ancestor) {
                        blocked = true;
                        break;
                    }
                    parent = project.parent_of(ancestor);
                }
                let mix = place.mix_option(id);
                Some(ui::render_page::LightOption {
                    id,
                    name: light.name().to_owned(),
                    kind: light.kind(),
                    on,
                    blocked,
                    mix,
                })
            })
            .collect();
        let regions: Vec<ui::render_page::RegionOption> = project
            .query(&model::NodeQuery::any())
            .into_iter()
            .filter(|id| *id != project.root().id())
            .filter_map(|id| {
                project.bounds_world(id)?;
                let node = project.node(id)?;
                match node {
                    model::Node::Container(_)
                    | model::Node::Panel(_)
                    | model::Node::Object(_)
                    | model::Node::Instance(_) => {
                        Some(ui::render_page::RegionOption { id, name: node.name().to_owned() })
                    }
                    _ => None,
                }
            })
            .collect();
        RenderPageArgs {
            cameras,
            lights,
            regions,
            region_frame,
            camera_selected,
            camera_size,
            camera_free: place.is_free_camera(),
            environment: project.environment().clone(),
            trace,
        }
    }

    /// Divides the workspace into `kind`, keeping the cameras the views already have.
    pub(crate) fn set_layout(&mut self, kind: LayoutKind) {
        self.clear_overlay_on_view_action();
        self.focus_gizmo.reset_pick();
        self.layout.set_kind(kind);
        // The layout that was just shown may never have been on screen, so its views are still the
        // ones the document opened with: an unframed view among them follows the scene at once
        // instead of after the next rebuild (X119).
        self.fit_left_behind();
        self.scene.camera = self.active_view_camera();
    }

    /// Paints the top-centre quick-render camera badge on every view looking through an authored
    /// camera, with a compact lock beside the camera glyph when the view is pinned (U184, Y73).
    ///
    /// The badge replaces the passive U184 chip: it shows the camera mode and starts the Y69 fast
    /// preview in one click, disabled with a reason while this leaf already has an overlay target
    /// (the strip owns the active preview). It writes only view state and is recorded for `Chrome`
    /// so a press on it never picks or clears the scene underneath.
    fn paint_view_camera_modes(&mut self, ui: &mut egui::Ui, regions: &[(LeafId, egui::Rect)], lang: Lang) {
        for (leaf_id, view_rect) in regions {
            let Some(leaf) = self.layout.leaf(*leaf_id) else { continue };
            if leaf.content() == LeafContent::Render {
                continue;
            }
            let mode = leaf.camera_mode();
            if mode.is_free() {
                continue;
            }
            let Some(camera_id) = mode.camera() else { continue };
            let pinned = mode.is_pinned();
            let width = if pinned { 44.0 } else { 28.0 };
            let rect = egui::Rect::from_min_size(
                egui::pos2(view_rect.center().x - width * 0.5, view_rect.top() + 8.0),
                egui::vec2(width, 28.0),
            );
            let outcome = render_overlay::quick_render_badge(
                ui,
                render_overlay::BadgeArea { view: *view_rect, leaf: *leaf_id, camera_id, rect, pinned },
                &self.render_overlay,
                lang,
            );
            if outcome.rect.is_positive() {
                self.quick_render_rects.push(outcome.rect);
            }
            if outcome.action.is_some() {
                if *leaf_id != self.layout.active() {
                    self.clear_overlay_on_view_action();
                    self.layout.set_active(*leaf_id);
                    self.scene.camera = self.active_view_camera();
                }
                self.render_overlay_action = Some(render_overlay::OverlayAction::Fast);
            }
        }
    }

    /// Paints the pitch reading's number; the dimension runs and ticks are depth-tested scene
    /// markers now, and the gap numbers are drawn by the distance fields.
    fn paint_dimensions(&self, ui: &egui::Ui, rect: egui::Rect) {
        if let Some((from, to, text)) = &self.pitch_dimension {
            let painter = ui.painter().with_clip_rect(rect);
            let along = (*to - *from).normalized();
            let across = if along.x.abs() >= along.y.abs() { egui::vec2(0.0, -1.0) } else { egui::vec2(-1.0, 0.0) };
            let middle = egui::pos2((from.x + to.x) * 0.5, (from.y + to.y) * 0.5);
            crate::fill_gizmo::label(ui, &painter, middle + across * PITCH_LABEL_OFFSET, text);
        }
    }

    /// Paints the accent frame of the active view and the borders between views.
    ///
    /// The frame is a thin stroke on the active leaf's rectangle, drawn after the cluster so it
    /// cannot be lost behind a widget; the borders are hairlines on the shared edges and are the
    /// only visible part of the layout, so a split reads as a surface rather than as clipped views.
    fn paint_view_frames(&self, ui: &egui::Ui, area: egui::Rect, regions: &[(crate::view_layout::LeafId, egui::Rect)]) {
        let painter = ui.painter().with_clip_rect(area);
        let line = theme::line(ui);
        for divider in self.layout.dividers(area) {
            let (start, end) = match divider.axis {
                crate::view_layout::SplitAxis::Columns => {
                    let x = divider.first.right();
                    (egui::pos2(x, divider.rect.top()), egui::pos2(x, divider.rect.bottom()))
                }
                crate::view_layout::SplitAxis::Rows => {
                    let y = divider.first.bottom();
                    (egui::pos2(divider.rect.left(), y), egui::pos2(divider.rect.right(), y))
                }
            };
            painter.line_segment([start, end], egui::Stroke::new(1.0, line));
        }
        if regions.len() > 1
            && let Some((_, active)) = regions.iter().find(|(leaf, _)| *leaf == self.layout.active())
        {
            painter.rect_stroke(
                active.shrink(0.5),
                egui::CornerRadius::ZERO,
                egui::Stroke::new(1.0, theme::accent(ui)),
                egui::StrokeKind::Inside,
            );
        }
    }

    /// Builds the depth-tested scene markers of this frame for every split view.
    ///
    /// Light glyphs, the camera figure and drilling lines are frame geometry; these are the view
    /// marks that used to sit on top of the image: open-level brackets, the picked silhouettes and
    /// chains, the focus marker, dimension runs, capture lines and mesh sub-object markers. The
    /// renderer projects and widens them per view and tests them against the scene depth, so a
    /// marker behind a body is hidden. The kept 2D interaction layers stay egui paint.
    fn collect_markers(
        &mut self,
        ui: &egui::Ui,
        regions: &[(crate::view_layout::LeafId, egui::Rect)],
        points_per_pixel: f32,
        previewed: &[(Id, Placement)],
    ) -> Vec<render::Marker> {
        use render::Marker;
        let mut markers = Vec::new();
        let helper = gamma_ink(ui::theme::helper(ui));
        let selection_ink = self.selection.ink();
        let underlay = gamma_ink(SELECTION_UNDERLAY);
        let selection_width = self.selection.width() * points_per_pixel;
        let underlay_width = self.selection.underlay_width() * points_per_pixel;
        for (from, to, color) in self.capture_segments.drain(..) {
            markers.push(Marker::segment(from, to, color, points_per_pixel));
        }
        for chain in &self.selected_chains {
            let ink = chain.color.unwrap_or(selection_ink);
            push_chain_markers(
                &mut markers,
                &chain.points,
                chain.world_transform,
                ink,
                underlay,
                selection_width,
                underlay_width,
            );
        }
        for envelope in &self.selected_envelopes {
            for line in &envelope.lines {
                push_chain_markers(
                    &mut markers,
                    line,
                    envelope.world_transform,
                    envelope.color,
                    underlay,
                    selection_width,
                    underlay_width,
                );
            }
        }
        // Mesh vertices are world points; selected faces draw their fill as source geometry and
        // their boundary lines as markers. A previewed drag moves both with the vertex preview.
        if let Some(edit) = self.editor.mesh_edit()
            && let Some((placement, mesh)) = mesh_pick::vertex_frame(self.session.project(), edit.object())
        {
            let preview = self.vertex_gizmo.preview();
            match edit.element() {
                MeshElement::Vertex => {
                    let selected: HashSet<u32> = edit.vertices().iter().copied().collect();
                    for (index, local) in mesh.positions().iter().enumerate() {
                        let Ok(vertex) = u32::try_from(index) else { continue };
                        let local =
                            preview.as_ref().and_then(|preview| preview.moved(vertex, *local)).unwrap_or(*local);
                        let world = mesh_pick::to_world(placement, local);
                        let is_selected = selected.contains(&vertex);
                        let radius = if is_selected { MESH_VERTEX_RADIUS + 1.0 } else { MESH_VERTEX_RADIUS };
                        let color = if is_selected {
                            gamma_ink(gizmo_math::ACTIVE_COLOR)
                        } else {
                            gamma_ink(MESH_VERTEX_COLOR)
                        };
                        markers.push(Marker {
                            shape: render::MarkerShape::Point { at: world },
                            color: gamma_ink(egui::Color32::from_black_alpha(160)),
                            width_px: (radius * 2.0 + 2.0) * points_per_pixel,
                            view: None,
                        });
                        markers.push(Marker {
                            shape: render::MarkerShape::Point { at: world },
                            color,
                            width_px: radius * 2.0 * points_per_pixel,
                            view: None,
                        });
                    }
                }
                MeshElement::Face => {
                    let ink = gamma_ink(gizmo_math::ACTIVE_COLOR);
                    let width = 1.5 * points_per_pixel;
                    for face in edit.faces() {
                        let Ok(index) = usize::try_from(*face) else { continue };
                        let Some(polygon) = mesh.faces().get(index) else { continue };
                        let mut points = Vec::with_capacity(polygon.len());
                        for vertex in polygon {
                            let Ok(vertex_index) = usize::try_from(*vertex) else { continue };
                            let Some(local) = mesh.positions().get(vertex_index) else { continue };
                            let local =
                                preview.as_ref().and_then(|preview| preview.moved(*vertex, *local)).unwrap_or(*local);
                            points.push(mesh_pick::to_world(placement, local));
                        }
                        for edge in 0..points.len() {
                            let from = points[edge];
                            let to = points[(edge + 1) % points.len()];
                            if from.is_finite() && to.is_finite() {
                                markers.push(Marker::segment(from, to, ink, width));
                            }
                        }
                    }
                }
            }
        }
        // Open-level brackets per view, keeping their screen-space share and clamps.
        let open_boxes = open_frame::OpenBoxes::collect(
            &self.level_bounds,
            self.editor.open_containers(),
            self.scene.product_envelopes(),
            self.preview(),
        );
        self.brackets.clear();
        let bracket_width = ui::theme::HELPER_OPEN_STROKE * points_per_pixel;
        let mut view_index = 0u8;
        for (leaf, view_rect) in regions {
            if self.layout.leaf(*leaf).is_some_and(|leaf| leaf.content() == LeafContent::Render) {
                continue;
            }
            let active = *leaf == self.layout.active();
            let camera = self.leaf_camera_with_preview(*leaf, previewed);
            self.brackets.extend(open_frame::brackets(camera, *view_rect, &open_boxes));
            for (from, to) in open_frame::marker_segments(camera, *view_rect, &open_boxes) {
                markers.push(render::Marker::segment(from, to, helper, bracket_width).in_view(view_index));
            }
            for selected in &self.selected_edges {
                for (from, to) in selection_edges_world(camera, *view_rect, std::slice::from_ref(selected)) {
                    markers.push(render::Marker::segment(from, to, underlay, underlay_width).in_view(view_index));
                    markers
                        .push(render::Marker::segment(from, to, selected.color, selection_width).in_view(view_index));
                }
            }
            let look_through = self.layout.leaf(*leaf).and_then(|leaf| leaf.camera_mode().camera());
            let focus_target = self.focus_target(look_through);
            let marker_visible = self.focus_marker_visible(focus_target);
            markers.extend(focus_gizmo::markers(
                ui,
                self.session.project(),
                focus_target,
                camera,
                *view_rect,
                active && self.focus_gizmo.hovered(),
                active && marker_visible,
                active && self.focus_gizmo.target_hovered(),
                active.then(|| self.focus_gizmo.target_pointer()).flatten(),
                points_per_pixel,
                view_index,
            ));
            view_index = view_index.saturating_add(1);
        }
        // Dimension runs, arrowheads and ticks and the pitch run, in the active view's camera.
        let camera = self.scene.camera;
        let rect = regions
            .iter()
            .find(|(leaf, _)| *leaf == self.layout.active())
            .map(|(_, rect)| *rect)
            .or(self.scene_rect)
            .unwrap_or_else(|| egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1.0, 1.0)));
        let base_helper = ui::theme::helper(ui);
        let dim_width = GAP_LINE_WIDTH * points_per_pixel;
        let tick_width = GAP_LINE_WIDTH * 0.6 * points_per_pixel;
        let arrow_width = GAP_LINE_WIDTH * 0.8 * points_per_pixel;
        for dimension in &self.dimensions {
            let run = if dimension.lit { base_helper } else { base_helper.gamma_multiply(GAP_DIM) };
            let ink = gamma_ink(run);
            markers.push(render::Marker::segment(dimension.world_from, dimension.world_to, ink, dim_width));
            let run_screen = dimension.to - dimension.from;
            let length = run_screen.length();
            if length > GAP_ARROW_LENGTH * 2.0 {
                let along = run_screen / length;
                let across = egui::vec2(-along.y, along.x) * GAP_ARROW_HALF_WIDTH;
                let base = dimension.to - along * GAP_ARROW_LENGTH;
                let tip = dimension.to;
                let left = base + across;
                let right = base - across;
                for (a, b) in [(tip, left), (left, right), (right, tip)] {
                    if let (Some(from), Some(to)) = (
                        gizmo_math::plane_point(a, rect, camera, dimension.world_to, camera.forward()),
                        gizmo_math::plane_point(b, rect, camera, dimension.world_to, camera.forward()),
                    ) {
                        markers.push(render::Marker::segment(from, to, ink, arrow_width));
                    }
                }
            }
            let tick = egui::vec2(-run_screen.y, run_screen.x).normalized() * GAP_TICK_HALF;
            if run_screen.length_sq() > f32::EPSILON {
                let start = dimension.from - tick;
                let end = dimension.from + tick;
                if let (Some(from), Some(to)) = (
                    gizmo_math::plane_point(start, rect, camera, dimension.world_from, camera.forward()),
                    gizmo_math::plane_point(end, rect, camera, dimension.world_from, camera.forward()),
                ) {
                    markers.push(render::Marker::segment(from, to, ink, tick_width));
                }
            }
        }
        let pitch_width = PITCH_LINE_WIDTH * points_per_pixel;
        if let Some((from, to, _)) = &self.pitch_dimension
            && let Some((world_from, world_to)) = self.pitch_points
        {
            let quiet = gamma_ink(theme::text_dim(ui));
            markers.push(render::Marker::segment(world_from, world_to, quiet, pitch_width));
            for (end, anchor) in [(from, world_from), (to, world_to)] {
                let across = (*to - *from).normalized();
                let across = egui::vec2(-across.y, across.x) * GAP_TICK_HALF * 0.7;
                if let (Some(a), Some(b)) = (
                    gizmo_math::plane_point(*end - across, rect, camera, anchor, camera.forward()),
                    gizmo_math::plane_point(*end + across, rect, camera, anchor, camera.forward()),
                ) {
                    markers.push(render::Marker::segment(a, b, quiet, pitch_width * 0.7));
                }
            }
        }
        markers
    }

    /// The depth-tested source fills of the selected mesh faces (sub-object selection).
    fn mesh_selection_drawables(&self) -> Vec<scene::Drawable> {
        let Some(edit) = self.editor.mesh_edit() else {
            return Vec::new();
        };
        let Some((placement, mesh)) = mesh_pick::vertex_frame(self.session.project(), edit.object()) else {
            return Vec::new();
        };
        let preview = self.vertex_gizmo.preview();
        let color = gamma_ink(MESH_FACE_FILL);
        let mut drawables = Vec::new();
        let Some(synthetic) = model::Id::new(u64::MAX) else { return Vec::new() };
        for face in edit.faces() {
            let Ok(index) = usize::try_from(*face) else { continue };
            let Some(polygon) = mesh.faces().get(index) else { continue };
            let mut points = Vec::with_capacity(polygon.len());
            for vertex in polygon {
                let Ok(vertex_index) = usize::try_from(*vertex) else { continue };
                let Some(local) = mesh.positions().get(vertex_index) else { continue };
                let local = preview.as_ref().and_then(|preview| preview.moved(*vertex, *local)).unwrap_or(*local);
                points.push(mesh_pick::to_world(placement, local));
            }
            if points.len() < 3 {
                continue;
            }
            let mut positions = Vec::new();
            let mut normals = Vec::new();
            let mut indices = Vec::new();
            for i in 1..points.len() - 1 {
                let a = points[0];
                let b = points[i];
                let c = points[i + 1];
                let normal = (b - a).cross(c - a).try_normalize().unwrap_or(DVec3::Z);
                let base = positions.len() as u32;
                for point in [a, b, c] {
                    positions.push([point.x as f32, point.y as f32, point.z as f32]);
                    normals.push([normal.x as f32, normal.y as f32, normal.z as f32]);
                }
                indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 1]);
            }
            if positions.is_empty() {
                continue;
            }
            let mesh_data = Arc::new(MeshData { positions, normals, indices });
            drawables.push(scene::Drawable::new(synthetic, mesh_data, DMat4::IDENTITY, color).as_source());
        }
        drawables
    }

    /// Creates the product frame the card describes and opens it.
    ///
    /// The card is window chrome, so the shell hands the draft here: this tab dispatches
    /// `product.create` through its editor, which then opens the frame as a session view operation
    /// (ADR 0098, ADR 0100).
    pub(crate) fn create_product(
        &mut self,
        draft: ui::product_card::ProductDraft,
        lang: ui::Lang,
    ) -> Result<(), String> {
        self.editor.create_product(&mut self.session, draft, lang)
    }

    /// The ribbon over the design space: the tabs and the tool groups of the active tab.
    ///
    /// The strip floats on the middle layer instead of taking height from the viewport, so the scene
    /// image runs under it and a translucent ribbon blends with the furniture (U51, ADR 0080). It is
    /// anchored to `design` — the window below the header — so resizing a side panel never reflows
    /// it; the side panels are inset by [`Self::ribbon_inset`] instead. Returns whether the ribbon
    /// asked for the product-frame card, which the window owns.
    pub(crate) fn show_ribbon(
        &mut self,
        ui: &mut egui::Ui,
        design: egui::Rect,
        shell: &mut Shell,
        settings: &Settings,
    ) -> bool {
        let view = ui::RibbonView {
            perspective: matches!(self.active_view_camera().projection(), Projection::Perspective { .. }),
            owns_view: !self.layout.active_camera_mode().is_pinned(),
            snaps: self.snaps(),
            snap_mode: self.snap_mode(),
            // The shadow switch is the active view's; its intensity is the workspace's and has no
            // control in the ribbon (U107, U110). The tiling grid is the second switch of the same
            // kind, and both are read per view when the frame is drawn (Y16).
            shadows: self.layout.active_shadows(),
            decor_grid: self.layout.active_decor_grid(),
            // The shapes the frame holds are the lines a person can see, so they are the one cheap
            // answer to "is there a line to drill": the picture is built on a rebuild, never on the
            // ribbon's frame (U131).
            lines_drawn: !self.drilling_shapes.is_empty(),
        };
        let mut outcome = None;
        // Whether the ruler or the niche owned the pointer before this frame, so a cell that armed
        // or dropped one also resets the shell's own gizmos (ADR 0118).
        let was_measuring = self.editor.measure().is_some();
        let was_dimension = self.editor.dimension_tool();
        let was_void = self.editor.void_armed();
        let was_boolean = self.editor.boolean_arm().is_some();
        let was_sweep = self.editor.sweep_arm().is_some();
        let was_loft = self.editor.loft_arm().is_some();
        // The ribbon is its own chrome surface — one step above the window's surface and distinct
        // from the panel fill the side panels use behind their content. The Appearance slider scales
        // that fill's alpha, letting the scene it covers show through without changing any other
        // surface.
        let fill = theme::at_opacity(theme::ribbon(ui), settings.appearance.panel_opacity);
        // The band the strip occupies is also the band it owns the pointer over, so the tools behind
        // it never see a hover or a click there. The measured rectangle wins once egui has sized the
        // area, which is what keeps the blocked band and the drawn one the same.
        let band = shell.ribbon_band(design, self.editor.ribbon_open());
        let rect = strip_area(ui.ctx(), "ribbon", band, fill, |ui| {
            match self.editor.show_ribbon(ui, &mut self.session, view) {
                Ok(result) => outcome = Some(result),
                Err(error) => self.last_error = Some(error),
            }
        });
        // The measured strip wins over the deterministic height: a narrow window grows the body with
        // its scroll bar, and the side panels must start below whatever the ribbon actually covers.
        if rect.is_some() {
            shell.ribbon_rect = rect;
        }
        // An open method list hangs under the band and over the scene: the shell keeps its rectangle
        // so the viewport reads a press or the pointer inside it as chrome, and the list's own cursor
        // is the one the frame shows (X37).
        shell.list_rect = outcome.as_ref().and_then(|outcome| outcome.list_rect);
        let mut open_product_card = false;
        if let Some(outcome) = outcome {
            open_product_card = outcome.open_product_card;
            if outcome.started_drawing {
                self.draw_gizmo.reset();
                self.cancel_extrude();
                // Starting a drawing tool is a deliberate change of gesture: an armed navigation
                // mode must not take the primary button back when the draft ends.
                shell.cluster.navigation = None;
            }
            if self.editor.dimension_tool() != was_dimension {
                // A dimension cell armed or ended its tool: leave the other pointer modes and
                // navigation so the next click belongs to the new tool (Z2).
                self.draw_gizmo.reset();
                self.cancel_extrude();
                self.reset_fill(ui.ctx());
                self.measure_gizmo.reset();
                self.void_gizmo.reset();
                self.dimension_gizmo.reset();
                shell.cluster.navigation = None;
            }
            if self.editor.measure().is_some() && !was_measuring {
                // The ruler was armed from its cell: leave the shell state of the tool it replaced,
                // and a navigation mode that would take the next press for an orbit.
                self.start_measure(ui.ctx());
                shell.cluster.navigation = None;
            } else if was_measuring && self.editor.measure().is_none() {
                // A drawing or creation cell replaced it; the ruler's pointer state goes with it.
                self.cancel_measure();
            }
            if self.editor.void_armed() && !was_void {
                // The niche was armed from its cell or its key: leave the shell state of the tool it
                // replaced and the navigation mode that would take the next press.
                self.start_void(ui.ctx());
                shell.cluster.navigation = None;
            } else if was_void && !self.editor.void_armed() {
                // Another cell replaced it; the cell it named goes with the tool.
                self.cancel_void();
            }
            if self.editor.boolean_arm().is_some() && !was_boolean {
                // A boolean cell armed the mode: leave the shell state of the tool it replaced and
                // the navigation mode that would take the next press for an orbit (G3).
                self.draw_gizmo.reset();
                self.cancel_extrude();
                self.reset_fill(ui.ctx());
                self.measure_gizmo.reset();
                self.void_gizmo.reset();
                shell.cluster.navigation = None;
            } else if was_boolean && self.editor.boolean_arm().is_none() {
                // Another cell replaced it; the preview it drew goes with the mode.
                self.cancel_boolean();
            }
            if self.editor.sweep_arm().is_some() && !was_sweep {
                // The Sweep cell armed the mode: leave the shell state of the tool it replaced and
                // the navigation mode that would take the next press for an orbit (F3).
                self.draw_gizmo.reset();
                self.cancel_extrude();
                self.reset_fill(ui.ctx());
                self.measure_gizmo.reset();
                self.void_gizmo.reset();
                shell.cluster.navigation = None;
            } else if was_sweep && self.editor.sweep_arm().is_none() {
                // Another cell replaced it; the preview it drew goes with the mode.
                self.cancel_sweep();
            }
            if self.editor.loft_arm().is_some() && !was_loft {
                // The Loft cell armed the mode: leave the shell state of the tool it replaced and
                // the navigation mode that would take the next press for an orbit (F2).
                self.draw_gizmo.reset();
                self.cancel_extrude();
                self.reset_fill(ui.ctx());
                self.measure_gizmo.reset();
                self.void_gizmo.reset();
                shell.cluster.navigation = None;
            } else if was_loft && self.editor.loft_arm().is_none() {
                // Another cell replaced it; the preview it drew goes with the mode.
                self.cancel_loft();
            }
            if let Some((object, height)) = outcome.extruded {
                // The body exists at the height the field named; the arrow lets the user pull it
                // from there, and the ribbon keeps that height for the next extrusion.
                self.contour_gizmo.reset();
                self.draw_gizmo.reset();
                self.extrude_gizmo.start(object, height);
            }
            // The ribbon reports a *Close* instead of running it: the shell owns the work plane,
            // the gizmo state and the scene rebuild, and every close takes the same path (ADR 0052).
            if outcome.close_draft
                && let Err(error) = self.close_draft(ui::language(ui.ctx()))
            {
                self.last_error = Some(error);
            }
            match outcome.view {
                Some(ui::RibbonViewAction::FrameAll) => self.frame_all(),
                Some(ui::RibbonViewAction::ToggleProjection) => {
                    self.toggle_view_projection();
                }
                Some(ui::RibbonViewAction::ToggleSnap(kind)) => self.set_snap_kind(kind, !self.snaps.enabled(kind)),
                Some(ui::RibbonViewAction::ToggleSnapAll) => self.set_all_snaps(!self.snaps.all_on()),
                Some(ui::RibbonViewAction::ToggleSnapMode) => self.toggle_snap_mode(),
                Some(ui::RibbonViewAction::ToggleShadows) => self.toggle_shadows(),
                Some(ui::RibbonViewAction::ToggleDecorGrid) => self.toggle_decor_grid(),
                None => {}
            }
        }
        open_product_card
    }

    /// Turns the cast ground shadow and ambient occlusion of the active view on or off (U107, X189).
    ///
    /// The switch is the view's, so the neighbour keeps drawing what it drew; the frame's fallback
    /// follows the active leaf and the per-view specs are built from each leaf at draw time, so the
    /// change costs no upload. With the switch off a shaded view keeps its lighting, specular,
    /// point/area lights, ambient and tone curve and only loses the shadow map, ground shadow and
    /// AO, so form and volume stay readable; the flat view is the Simple style alone
    /// ([`render::ViewSpec::flat`]), and the leaf keeps its chosen display style either way.
    pub(crate) fn toggle_shadows(&mut self) {
        self.layout.toggle_active_shadows();
        self.layout.apply_frame_display(&mut self.scene);
    }

    /// Turns the tiling grid of the active view on or off (Y16).
    ///
    /// The switch is the view's, like the shadow's beside it: the neighbour keeps drawing what it
    /// drew, the per-view specs are built from each leaf at draw time, and the change costs no upload
    /// and no revision — a grid says where a picture repeats, it never touches the document.
    pub(crate) fn toggle_decor_grid(&mut self) {
        self.layout.toggle_active_decor_grid();
    }

    /// The per-view specs one frame is drawn with, in the order the layout divides the area.
    ///
    /// One view's pass is its camera, its rectangle, its display style, its shadow switch and its
    /// tiling grid, so a split workspace draws four different views into one target without a second
    /// texture. The strength of the shadow is the workspace's and the switch is the view's (U107);
    /// the grid is the same pair the other way round — the theme's weight and ink are the
    /// workspace's, the switch is the leaf's, and the screen says how many pixels a point is (Y16).
    fn view_specs(
        &self,
        area: egui::Rect,
        regions: &[(crate::view_layout::LeafId, egui::Rect)],
        points_per_pixel: f32,
        shadow_strength: u32,
        previewed: &[(Id, Placement)],
    ) -> Vec<ViewSpec> {
        regions
            .iter()
            .filter_map(|(leaf_id, view_rect)| {
                let leaf = self.layout.leaf(*leaf_id)?;
                if leaf.content() == LeafContent::Render {
                    return None;
                }
                // A drag that moves the authored camera this leaf looks through updates the view
                // live: build the camera from the previewed placement, not the document's (U213).
                let camera = self.leaf_camera_with_preview(*leaf_id, previewed);
                let dof = (leaf.dof_preview()
                    && leaf.camera_mode().camera().is_some()
                    && matches!(camera.projection(), scene::Projection::Perspective { .. })
                    && !camera.is_pinhole())
                .then(|| render::DepthOfField::new(DOF_PREVIEW_RADIUS_POINTS * points_per_pixel));
                Some(ViewSpec {
                    camera,
                    region: view_region(area, *view_rect, points_per_pixel),
                    shading: leaf.style(),
                    shadows: ui::display::contact_shadows(shadow_strength, leaf.shadows()),
                    // The style and the shadow switch travel whole; only the Simple style is flat,
                    // while Shadows off gates cast shadows and AO on a lit style (Y93, X189).
                    decor_grid: leaf.decor_grid().then(|| {
                        render::DecorGrid::new(
                            ui::theme::DECOR_GRID_STROKE * points_per_pixel,
                            ui::display::guide_ink(self.scene.helper),
                        )
                    }),
                    dof,
                    tone: match self.render_place.settings_ref().look_curve {
                        ui::render_page::LookCurve::Filmic => render::ToneCurve::Filmic,
                        ui::render_page::LookCurve::Agx => render::ToneCurve::Agx,
                    },
                })
            })
            .collect()
    }

    /// Reads the keys a running tool owns and leaves the rest to the shell.
    ///
    /// `modals` is the window's answer to "does a dialog or the palette own the keys this frame": a
    /// modal that is up keeps the keys for itself, exactly as a focused text field does. That covers
    /// the tool table as well: starting a tool under the Settings window would hand the next click
    /// to a tool the user never asked for. The armed navigation mode and the display popover live on
    /// the [`Shell`], so the two that concern them are read and written there.
    pub(crate) fn handle_keys(&mut self, ui: &egui::Ui, modals: bool, shell: &mut Shell) {
        // An open variant list owns Escape and Enter: the popup closes itself and runs its
        // highlighted method when the ribbon draws later in this frame, and one key must not also
        // drop a draft or commit it (U67).
        let list = self.editor.variant_list_open();
        // A parameter card is a window with a field in it: while it is up, Escape closes the card
        // and Enter is the field's, so neither reaches the scene (U146).
        let card = self.editor.operation_card_is_open();
        // An open context or draft menu owns Escape: it closes itself and the key must not also
        // leave a tool, a transform mode or a container level (X181).
        let menu = self.context_menu.is_open() || self.draft_menu.is_open();
        let escape = !list && !card && !menu && ui.input(|input| input.key_pressed(egui::Key::Escape));
        let enter = !list && !card && ui.input(|input| input.key_pressed(egui::Key::Enter));
        let popover = shell.cluster.settings_open
            || shell.cluster.layout_open
            || shell.cluster.style_open
            || shell.cluster.camera_open;
        // egui cleared the field's focus at the start of this Escape frame, so the field owns the
        // key if it was focused either now or at the end of the last drawn frame (X181). A live
        // distance plate that merely took the keyboard without a typed number is not such a field.
        let field = (ui.ctx().text_edit_focused() || shell.text_field_focused)
            && self.distances.as_ref().is_none_or(|measured| !measured.is_active() || measured.has_number());
        let dragging = self.translate_gizmo.is_dragging()
            || self.rotate_gizmo.is_dragging()
            || self.vertex_gizmo.is_dragging()
            || self.contour_gizmo.is_dragging()
            || self.focus_gizmo.is_dragging()
            || self.box_grips.is_dragging()
            || self.extrude_gizmo.is_dragging()
            || self.gizmo.is_dragging();
        if self.focus_gizmo.is_dragging() {
            // Escape rolls a live focus drag back to the distance it started from (U227).
            if escape {
                if let Some(scope) = self.focus_gizmo.scope() {
                    self.session.cancel_edit(scope);
                }
                self.focus_gizmo.cancel();
                if let Err(error) = self.refresh() {
                    self.last_error = Some(error);
                }
            }
        } else if self.editor.contour_edit().is_some() {
            // The working copy is dropped by Escape and applied by Enter; typing in a field keeps
            // both keys for the field, and a corner drag keeps them for the drag. A latched move is
            // the first thing Escape gives up, so the corner returns to where it was latched and
            // the mode stays: the second Escape is the mode's own (ADR 0129).
            if !ui.ctx().text_edit_focused() && !self.contour_gizmo.is_dragging() && !self.contour_gizmo.holds_keys() {
                if escape {
                    if !self.contour_gizmo.abandon_latch(&mut self.editor) {
                        self.cancel_contour_edit();
                    }
                } else if enter {
                    let result = if self.contour_gizmo.is_latched() {
                        self.drop_contour_move()
                    } else {
                        self.apply_contour_edit()
                    };
                    if let Err(error) = result {
                        self.last_error = Some(error);
                    }
                }
            }
        } else if self.editor.drawing().is_some() {
            // Escape drops the draft and ends the tool; nothing reached the document and undo gains
            // no half figure. Enter and the right button commit a valid draft (ADR 0076), and a
            // refused commit keeps both the draft and the tool so the user can fix or cancel it.
            //
            // While a plate holds the keyboard the atom reads these keys itself: Enter places the
            // point with every plate and Escape drops the typed numbers before the tool, so one key
            // never means two things (ADR 0126). Tab is the atom's focus key, and a polyline's
            // segment kind is chosen from its right-click menu (ADR 0128).
            if !ui.ctx().text_edit_focused() && !self.draw_gizmo.holds_keys() {
                match drawing_key(escape, enter) {
                    Some(DraftKey::Cancel) => self.cancel_drawing(),
                    Some(DraftKey::Commit) => {
                        if let Err(error) = self.commit_drawing(ui::language(ui.ctx())) {
                            self.last_error = Some(error);
                        }
                    }
                    None => {}
                }
            }
        } else if self.editor.dimension_armed() {
            if escape {
                self.cancel_dimension();
            } else if enter && !ui.ctx().text_edit_focused() {
                let event = self.editor.dimension_enter(self.session.project());
                if event == Some(DimensionEvent::Commit)
                    && let Err(error) = self.commit_dimension(ui::language(ui.ctx()))
                {
                    self.last_error = Some(error);
                }
            }
        } else if self.editor.points().is_some() {
            // Escape drops the points and the tool; Enter closes the ring the card's finish would.
            // The three-point method has already committed on its click, so Enter reaches a ring
            // alone, and only once it holds enough points (U126).
            if escape {
                self.cancel_points();
            } else if enter
                && !ui.ctx().text_edit_focused()
                && self.editor.points().is_some_and(ui::PointsDraft::is_finished)
                && let Err(error) = self.commit_points(ui::language(ui.ctx()))
            {
                self.last_error = Some(error);
            }
        } else if self.drill_copy.is_active() {
            // Escape lets the copy go: nothing reached the document, so undo has nothing to take
            // back and the original never left its place (U132).
            if escape {
                self.drill_copy.cancel();
            }
        } else if self.editor.drilling().is_some() {
            // Escape drops the drill and its two points; the second click is the commit, so the tool
            // asks Enter for nothing. The draft never reached the document (K10). A phantom adds two
            // keys of its own: `R` turns it round and the arrows step the mouth along the face's
            // edges, one millimetre or thirty-two with Shift (U132).
            if escape {
                self.cancel_drilling();
            } else if !ui.ctx().text_edit_focused() {
                self.drill_phantom_keys(ui);
            }
        } else if self.editor.sweep_arm().is_some() {
            // Escape drops the sweep arm and its preview; Enter stores the body it shows. Nothing
            // reached the document before the check, so leaving costs no undo entry (F3, ADR 0358).
            if escape {
                self.cancel_sweep();
            } else if enter
                && !ui.ctx().text_edit_focused()
                && let Err(error) = self.finish_sweep(ui::language(ui.ctx()))
            {
                self.last_error = Some(error);
            }
        } else if self.editor.loft_arm().is_some() {
            // Escape drops the loft arm and its preview; Enter stores the body it shows (F2, ADR 0360).
            if escape {
                self.cancel_loft();
            } else if enter
                && !ui.ctx().text_edit_focused()
                && let Err(error) = self.finish_loft(ui::language(ui.ctx()))
            {
                self.last_error = Some(error);
            }
        } else if self.editor.array_arm().is_some() {
            // The array tool's Escape closes it without writing; Enter outside a field creates or
            // bakes the array it shows (U222).
            if escape && !ui.ctx().text_edit_focused() {
                self.editor.cancel_array();
            } else if enter
                && !ui.ctx().text_edit_focused()
                && let Err(error) = self.commit_array_tool(ui::language(ui.ctx()))
            {
                self.last_error = Some(error);
            }
        } else if self.editor.box_draft().is_some() || self.box_grips.is_dragging() {
            // Escape drops the base, the pull or the grip drag; the grip's edit scope is rolled
            // back, so a cancelled resize leaves no trace at all.
            if escape {
                self.cancel_box();
            } else if enter
                && !ui.ctx().text_edit_focused()
                && self.editor.box_draft().is_some()
                && let Err(error) = self.finish_box(ui::language(ui.ctx()))
            {
                self.last_error = Some(error);
            }
        } else if self.extrude_gizmo.is_active() {
            // Escape drops the pull and its preview whatever has the focus: the field's text is part
            // of the preview, so a cancel is never only a text cancel. Enter is the bar's when the
            // field has the focus, because the field commits the typed height first and the bar
            // then applies it; outside the field Enter finishes here, before the viewport draws.
            if escape {
                self.cancel_extrude();
            } else if enter
                && !ui.ctx().text_edit_focused()
                && let (Some(object), Some(height), top) =
                    (self.extrude_gizmo.object(), self.extrude_gizmo.height(), self.extrude_gizmo.top())
                && let Err(error) = self.advance_or_finish_extrude(object, height, top, ui::language(ui.ctx()))
            {
                self.last_error = Some(error);
            }
        } else if self.editor.boolean_arm().is_some() {
            // Escape leaves the boolean and drops its preview; Enter stores the result it shows.
            // Nothing reached the document before the ✓, so leaving costs no undo entry (G3).
            if escape {
                self.cancel_boolean();
            } else if enter
                && !ui.ctx().text_edit_focused()
                && let Err(error) = self.commit_boolean(ui::language(ui.ctx()))
            {
                self.last_error = Some(error);
            }
        } else if escape
            && !self.translate_gizmo.is_dragging()
            && !self.rotate_gizmo.is_dragging()
            && !self.vertex_gizmo.is_dragging()
            && !field
            // The exact-distance field owns Escape only while it holds a number the maker typed:
            // the key returns that direction to the pointer and the armed tool stays armed
            // (ADR 0103). A plate that merely took the keyboard from the pointer is not a promise,
            // so the panel tool leaves on the first press and drops the preview numbers with it —
            // two presses, one of them swallowed again whenever the hand moved, was a mode the
            // maker could not get out of (X143).
            && !self
                .distances
                .as_ref()
                .is_some_and(|measured| measured.is_active() && measured.has_number())
        {
            if modals {
                // The modal owns Escape for this frame and closes itself.
            } else if popover {
                // The popover owns Escape for this frame and closes itself.
            } else if shell.cluster.navigation.is_some() {
                shell.cluster.navigation = None;
            } else if self.focus_pick.is_some() {
                // Escape disarms the focus pick before it leaves a container level (U227).
                self.focus_pick = None;
            } else if self.editor.mesh_edit().is_some() {
                self.editor.end_mesh_edit();
            } else if self.editor.dimension_armed() {
                self.cancel_dimension();
            } else if self.editor.measure().is_some() {
                // Escape leaves the ruler before it leaves a container level: the tool is the mode
                // the next click uses, and the points it held are view state, so nothing is undone.
                self.cancel_measure();
            } else if self.editor.fill_arm().is_some() {
                // Escape leaves the empty-space tool before it leaves a container level: the tool is
                // the mode the next click uses.
                self.editor.cancel_fill();
                self.reset_fill(ui.ctx());
            } else if self.editor.void_armed() {
                // Escape leaves the niche tool the same way, and writes nothing because the tool
                // wrote nothing: the point and the cell it named are view state (ADR 0118).
                self.cancel_void();
            } else if self.editor.area_pull().is_some() {
                // Escape leaves the area pull before a container level, and writes nothing: the arm
                // and the highlight it holds are view state, and a pull that already created its
                // body is handled above, where its scope is rolled back (G4).
                self.editor.cancel_area_pull();
            } else if self.editor.insert_arm().is_some() {
                // Escape leaves the insertion before it leaves a container level: the record in hand
                // and the ghost are view state, so nothing was written and nothing is undone (O14).
                self.cancel_insert();
            } else if self.editor.contact_arm().is_some() {
                // Escape leaves the armed contact gesture before it leaves a container level: the
                // arm and its preview are view state, so nothing was written (H5).
                self.cancel_contact();
            } else if self.editor.creation_parent().is_some() {
                // The arm outranks leaving a container level: it is the mode the next creation uses,
                // and the chip names it until Escape or ✕ clears it (ADR 0056).
                self.editor.clear_creation_parent();
            } else if self.render_overlay_escape() {
                // Y69: when no tool, card, popup or armed mode owns Escape, it cancels a running
                // overlay or clears the kept plate.
            } else if self.band.is_some() {
                // A live rubber band is the last gesture Escape gives up before a container level:
                // the rectangle is a gesture and not content, so the release that follows selects
                // nothing and nothing was written to undo (ADR 0137).
                self.band = None;
            } else if shell.mode != TransformMode::Select {
                // A transform mode is the window's armed tool, so Escape returns it to Select
                // before it gives up a container level or changes the selection (X181). View state
                // only: no revision and no undo entry.
                shell.mode = TransformMode::Select;
            } else {
                let before = self.editor.selected_nodes().to_vec();
                if self.editor.exit_level(&mut self.session) {
                    // Leaving the product repaints its envelope without a document revision, so the
                    // scene is rebuilt here instead of waiting a frame for the next sync.
                    if let Err(error) = self.refresh() {
                        self.last_error = Some(error);
                    }
                } else if self.editor.selected_nodes() != before.as_slice()
                    && let Err(error) = self.upload_scene()
                {
                    self.last_error = Some(error);
                }
            }
        }
        // Escape that no menu, card, popover, modal or focused field owns also leaves an armed
        // transform mode, even when an earlier tool branch consumed the key to drop its own tool:
        // the maker is never stuck in a mode after pressing Escape (X181). A live gesture or a
        // pinned move distance keeps the mode for its own Escape, and the viewport resets it when
        // the gesture is dropped.
        if escape && !modals && !popover && !field && !dragging && self.move_pinned().is_none() {
            shell.mode = TransformMode::Select;
        }
        // A drawing shortcut starts its tool from anywhere outside a text field and outside a modal,
        // including while another draft runs: choosing a tool ends the running draft and starts the
        // new one (ADR 0076). The table is the one the toolbar hints show, so the key and the tooltip
        // cannot drift apart.
        if !modals && self.editor.contour_edit().is_none() && !ui.ctx().text_edit_focused() {
            let sides = self.editor.polygon_sides();
            if take_drawing_shortcut(ui.ctx(), &mut self.editor, sides) {
                self.clear_overlay_on_view_action();
                self.draw_gizmo.reset();
                self.measure_gizmo.reset();
                self.cancel_extrude();
                shell.cluster.navigation = None;
            }
        }
    }
}

/// Distance from `point` to the screen segment `a..b`.
fn distance_to_segment(point: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let length = ab.length_sq();
    if length <= f32::EPSILON {
        return point.distance(a);
    }
    let t = ((point - a).dot(ab) / length).clamp(0.0, 1.0);
    point.distance(a + ab * t)
}

/// Whether `ray` crosses the axis-aligned box `min..=max` (U254).
fn ray_meets_box(ray: scene::Ray, min: geom::DVec3, max: geom::DVec3) -> bool {
    let origin = ray.origin();
    let direction = ray.direction();
    let mut t0 = 0.0_f64;
    let mut t1 = f64::INFINITY;
    for (origin, direction, low, high) in [
        (origin.x, direction.x, min.x, max.x),
        (origin.y, direction.y, min.y, max.y),
        (origin.z, direction.z, min.z, max.z),
    ] {
        if direction.abs() < 1.0e-12 {
            if origin < low || origin > high {
                return false;
            }
            continue;
        }
        let a = (low - origin) / direction;
        let b = (high - origin) / direction;
        let (near, far) = if a <= b { (a, b) } else { (b, a) };
        t0 = t0.max(near);
        t1 = t1.min(far);
        if t0 > t1 {
            return false;
        }
    }
    t1 >= 0.0
}

/// A node's depth in the tree, for choosing the innermost of nested open groups (U254).
fn node_depth(project: &Project, id: Id) -> usize {
    let mut depth = 0_usize;
    let mut current = id;
    for _ in 0..=Project::MAX_ASSEMBLY_DEPTH {
        let Some(parent) = project.parent_of(current) else { break };
        depth = depth.saturating_add(1);
        current = parent;
    }
    depth
}

/// What the Delete key asks of the window.
///
/// One node goes at once, because undo covers it and a one-row removal is what the person just
/// looked at; two or more ask first, because a batch is removed in one step and a row the person
/// did not mean to take is easy to miss. A locked node holds the whole gesture back before either
/// happens (ADR 0065, ADR 0112).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DeleteRequest {
    /// Nothing was selected: the key did nothing.
    Nothing,
    /// Remove these nodes now; the document reports its own refusal in the status bar.
    Remove(Vec<Id>),
    /// Ask before removing these nodes.
    Ask(Vec<Id>),
    /// A locked node is part of the selection; the sentence names it.
    Refused(String),
}

/// The rule the Delete key follows, read from the selection, the document and the lock flags.
///
/// The decision is a plain function, so the shell test reads it without a window or a GPU, and the
/// removal it names is one `node.delete.many` whichever way it was reached.
pub(crate) fn delete_request(editor: &Editor, project: &Project, lang: Lang) -> DeleteRequest {
    let nodes = editor.selected_nodes().to_vec();
    if nodes.is_empty() {
        return DeleteRequest::Nothing;
    }
    if let Some(locked) = editor.locked_selection(project) {
        return DeleteRequest::Refused(editor.locked_refusal(project, locked, lang).unwrap_or_default());
    }
    if nodes.len() > 1 { DeleteRequest::Ask(nodes) } else { DeleteRequest::Remove(nodes) }
}

/// The command ids that remove or restructure a node, and so refuse a locked one.
///
/// The palette builds every parameter from the selection, so these are the commands whose target is
/// a node the user may have locked. The guard runs in the shell, before the dispatch, because a lock
/// is a guard on a gesture and not a document rule (ADR 0065).
const DESTRUCTIVE_COMMANDS: [&str; 5] = [
    engine::node_cmds::NODE_DELETE_ID,
    engine::node_cmds::NODE_DELETE_MANY_ID,
    engine::node_cmds::NODE_UNGROUP_ID,
    engine::node_cmds::NODE_COMPONENT_CONVERT_TO_GROUP_ID,
    engine::node_cmds::NODE_GROUP_ID,
];

/// The destructive command ids whose target is the whole selection rather than the primary node.
///
/// A group and a batch removal take every selected node, so one locked member refuses the gesture
/// the same way the tree's own guard does; the others name a single node.
const SELECTION_COMMANDS: [&str; 2] = [engine::node_cmds::NODE_GROUP_ID, engine::node_cmds::NODE_DELETE_MANY_ID];

/// The name of a locked node a finished gizmo drag would move, if there is one.
///
/// The viewport refuses the drag before it starts; this is the second gate, checked in
/// [`Document::apply_gizmo_commit`] so no other dispatch path can move a locked node either.
fn locked_change<'a>(project: &'a Project, commit: &PlacementCommit, editor: &Editor) -> Option<&'a str> {
    commit
        .changes
        .iter()
        .find(|change| editor.is_locked(change.node))
        .and_then(|change| project.node(change.node))
        .map(model::Node::name)
}

/// The refusal a destructive command gets while a node it targets is locked.
///
/// `id` is the stable command id the palette (or a future CLI) would dispatch; anything outside the
/// destructive set runs untouched. A command that names a single node asks about the primary
/// selection, and one that takes the whole selection refuses if any member is locked.
fn locked_command_refusal(editor: &Editor, project: &Project, id: &str, lang: Lang) -> Option<String> {
    if !DESTRUCTIVE_COMMANDS.contains(&id) {
        return None;
    }
    if SELECTION_COMMANDS.contains(&id) {
        let locked = editor.locked_selection(project)?;
        return editor.locked_refusal(project, locked, lang);
    }
    let primary = editor.selected_node()?;
    editor.locked_refusal(project, primary, lang)
}

/// The eye the final render and the headless commands cut walls from: the document's active camera,
/// or `None` while none is active (U175, U184).
fn render_eye(project: &Project) -> Option<DVec3> {
    let id = project.active_camera()?;
    project.origin_world(id)
}

/// Every node carrying the saved cutaway flag, in tree order (U184).
fn cutaway_nodes(project: &Project) -> Vec<Id> {
    project.node_entries().into_iter().map(|entry| entry.id).filter(|id| project.cutaway(*id)).collect()
}

/// The cutaway nodes omitted from a view whose eye is `eye` (U184).
fn cutaway_omitted(project: &Project, nodes: &[Id], eye: DVec3) -> Vec<Id> {
    nodes.iter().copied().filter(|id| project.cutaway_omits(*id, eye)).collect()
}

/// Where the corner orientation widget draws this frame, or `None` while it is hidden.
///
/// The placement is the free top corner of `view` below the ribbon band and beside both panels
/// ([`gizmo::widget_rect`]); the display switch in the cluster's settings popover turns the whole
/// widget off, and the shell then draws no cube, no home and no projection button and leaves the
/// click to the scene.
fn widget_placement(cluster: &ViewCluster, view: egui::Rect, chrome: &Chrome) -> Option<egui::Rect> {
    if cluster.widget_visible() || cluster.osd_visible() { gizmo::widget_rect(view, chrome) } else { None }
}

/// The exact distances of one translate drag, measured once when the drag starts.
///
/// The walls and the start faces are snapshots: the document still holds the start placements, so
/// the preview, the fields and the release read one measurement (ADR 0103).
#[derive(Clone, Copy, Debug)]
struct MoveDistances {
    /// The anchor node the measurement was taken on.
    node: Id,
    /// The axis the drag runs along, as its handle names it.
    axis: gizmo_math::Axis,
    /// The frame that axis is measured in: the piece's own, or the world's (U152).
    frame: gizmo_math::AxisFrame,
    /// The low face's world coordinate along the axis at the drag start.
    start_low: f64,
    /// The moved box's extent along the axis.
    extent: f64,
    /// The world centres of the two start faces.
    low_face: geom::DVec3,
    high_face: geom::DVec3,
    /// The moved box's own size, so a captured line can be drawn across it.
    size: geom::DVec3,
    /// The surfaces that stop the two faces, in the axis's world coordinates.
    wall_low: Option<f64>,
    wall_high: Option<f64>,
    /// The measurement the fields draw and the numbers they pin.
    distances: Distances,
}

/// Measures the moving box and the two surfaces along a drag axis (ADR 0103).
///
/// A translate drag reads this once, when it starts: the document still holds the start placements,
/// so the preview, the fields and the release commit one measurement.
fn measure_move(
    project: &Project,
    node: Id,
    axis: gizmo_math::Axis,
    frame: gizmo_math::AxisFrame,
    contact: Option<&dyn geom::Contact>,
) -> Option<MoveDistances> {
    let (min, max) = project.world_box(node)?;
    let direction = frame.axis(axis);
    let (low, high) = (min.dot(direction), max.dot(direction));
    if !(low.is_finite() && high.is_finite()) || high <= low {
        return None;
    }
    // The face centres, which is where the probe and the field anchors sit.
    let centre = (min + max) * 0.5;
    let low_face = centre - direction * (centre.dot(direction) - low);
    let high_face = centre + direction * (high - centre.dot(direction));
    // A probe starting exactly on a face can meet that face; one micrometre outside it cannot.
    const INSET_MM: f64 = 1.0e-3;
    // The fields measure what the drag may take, so they read the material: a part switched off is
    // still in the way of the piece and its fields measure the face that stops it (X73, ADR 0175).
    let sight = model::Sight::none();
    let wall_low = project
        .probe(low_face - direction * INSET_MM, -direction, sight, contact)
        .map(|probe| low - INSET_MM - probe.distance_mm);
    let wall_high = project
        .probe(high_face + direction * INSET_MM, direction, sight, contact)
        .map(|probe| high + INSET_MM + probe.distance_mm);
    let distances = Distances::new(wall_low, wall_high, low, high)?;
    Some(MoveDistances {
        node,
        axis,
        frame,
        start_low: low,
        extent: high - low,
        low_face,
        high_face,
        size: max - min,
        wall_low,
        wall_high,
        distances,
    })
}

/// The surfaces the drag's fields measure against, with a captured one standing where the rule put it.
///
/// The probe answers the first surface a ray meets, which is not necessarily the surface a snap
/// used: a coordinate plane has no body behind it, so the field would measure a wall the piece never
/// touched, or find none at all. The capture names the surface the rule used, so its coordinate
/// replaces the probe's answer on that face and the field shows the same surface the release
/// landed on (ADR 0146).
fn captured_walls(measure: &MoveDistances, capture: Option<model::Capture>) -> (Option<f64>, Option<f64>) {
    match capture {
        Some(capture) if capture.end == model::SnapEnd::Low => (Some(capture.at_mm), measure.wall_high),
        Some(capture) => (measure.wall_low, Some(capture.at_mm)),
        None => (measure.wall_low, measure.wall_high),
    }
}

/// One measured gap this frame: where its run starts and ends on screen, and whether the hand is on
/// it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Dimension {
    /// The point on the part's own plane, in screen points.
    from: egui::Pos2,
    /// The point on the mass that stops it, in screen points.
    to: egui::Pos2,
    /// The world point on the part's own plane, for the depth-tested run marker.
    world_from: DVec3,
    /// The world point on the mass that stops it, for the depth-tested run marker.
    world_to: DVec3,
    /// Whether the pointer is near enough for the run to be drawn lit (N26).
    lit: bool,
}

/// How far `point` lies from the segment `from..to`, in points.
fn distance_to_run(point: egui::Pos2, from: egui::Pos2, to: egui::Pos2) -> f32 {
    let run = to - from;
    let length = run.length();
    if length <= f32::EPSILON {
        return point.distance(from);
    }
    let along = ((point - from).dot(run) / (length * length)).clamp(0.0, 1.0);
    point.distance(from + run * along)
}

/// The world axis a product-frame axis index names.
fn axis_unit(axis: usize) -> geom::DVec3 {
    match axis {
        0 => geom::DVec3::X,
        1 => geom::DVec3::Y,
        _ => geom::DVec3::Z,
    }
}

/// Whether a finish still has to write the height.
///
/// The pull closes on the first finish, so a second check — a double click, or a key and a button
/// in one frame — finds no pull and dispatches nothing: the check applies once however often it is
/// clicked (M71).
fn extrude_writes(committed: Option<Length>, height: Length) -> bool {
    committed.is_some_and(|committed| committed != height)
}

/// The body `object` would have at `height`, for the session preview.
///
/// The preview is the stored body with one number changed, so the frame shows the exact solid the
/// ✓ would store: the same path, the same features and the same evaluator (M71).
fn previewed_body(project: &Project, object: Id, height: Length, top: Option<Length>) -> Result<Geometry, String> {
    let node = project.object(object).ok_or_else(|| format!("{object:?} is not in the scene"))?;
    match node.geometry() {
        Geometry::Primitive(body) => match body.base() {
            model::PrimitiveShape::Cone(cone) => cone_at(project, object, height, top.unwrap_or(cone.top_radius()))
                .map(model::Primitive::from_shape)
                .map(Geometry::Primitive),
            model::PrimitiveShape::Sphere(_) => Err(format!("{} is not a cone", node.name())),
        },
        Geometry::Path(path) => {
            // A profile has no height yet, so the preview is the body the ✓ would build from it
            // (ADR 0138).
            model::Constructive::extrude(path.clone(), height)
                .map(Geometry::Constructive)
                .map_err(|error| error.to_string())
        }
        _ => {
            let mut body = node
                .geometry()
                .as_constructive()
                .cloned()
                .ok_or_else(|| format!("{} is not a constructive body", node.name()))?;
            body.set_height(height).map_err(|error| error.to_string())?;
            Ok(Geometry::Constructive(body))
        }
    }
}

/// The cone `object` would have at `height` and `top`.
///
/// The base radius and the side count are the drawn ones, so the pull changes exactly the two
/// numbers it shows and a preview is the solid the ✓ would store (ADR 0141).
fn cone_at(project: &Project, object: Id, height: Length, top: Length) -> Result<model::PrimitiveShape, String> {
    let primitive = project.object_primitive(object).map_err(|error| error.to_string())?;
    let model::PrimitiveShape::Cone(cone) = primitive.base() else {
        return Err(format!("{object:?} is not a cone"));
    };
    model::Primitive::cone(cone.base_radius(), top, height, cone.segments())
        .map(|body| body.base())
        .map_err(|error| error.to_string())
}

/// World placements a drag previews for cameras and lights.
///
/// Only top-most moved nodes matter: a moved container carries its whole subtree. Cameras and
/// lights below any of those nodes get the preview's rigid transform applied to their world
/// placement; a preview with no moved camera or light returns an empty list.
fn preview_nodes(project: &Project, selection: &[Id], preview: Option<Preview<'_>>) -> Vec<(Id, Placement)> {
    let Some(preview) = preview else {
        return Vec::new();
    };
    let moved: Vec<Id> = gizmo_math::move_targets(project, selection).into_iter().map(|target| target.node).collect();
    if moved.is_empty() {
        return Vec::new();
    }
    let mut placements = Vec::new();
    for kind in [StructuralKind::Camera, StructuralKind::Light] {
        for id in project.query(&NodeQuery::any().with_kind(kind)) {
            if !is_under_any(project, id, &moved) {
                continue;
            }
            let Some(world) = project.world_placement(id) else {
                continue;
            };
            if let Some(previewed) = preview.moved_world(world) {
                placements.push((id, previewed));
            }
        }
    }
    placements
}

/// Whether `node` is one of `ancestors` or sits below one of them.
///
/// The drag preview applies one rigid transform to a top-most moved node and everything below it,
/// so a camera or a light inside a moved container has to follow the same transform.
fn is_under_any(project: &Project, mut node: Id, ancestors: &[Id]) -> bool {
    loop {
        if ancestors.contains(&node) {
            return true;
        }
        match project.parent_of(node) {
            Some(parent) => node = parent,
            None => return false,
        }
    }
}

/// Converts an egui colour to straight gamma RGBA, the ink a marker or source drawable takes.
fn gamma_ink(color: egui::Color32) -> [f32; 4] {
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, f32::from(a) / 255.0]
}

/// Pushes a world-space chain as an underlay and a bright marker stroke per segment.
fn push_chain_markers(
    markers: &mut Vec<render::Marker>,
    points: &[DVec3],
    transform: DMat4,
    ink: [f32; 4],
    underlay: [f32; 4],
    width: f32,
    underlay_width: f32,
) {
    for pair in points.windows(2) {
        let (Some(a), Some(b)) = (pair.first(), pair.get(1)) else { continue };
        let from = transform.transform_point3(*a);
        let to = transform.transform_point3(*b);
        if !from.is_finite() || !to.is_finite() {
            continue;
        }
        markers.push(render::Marker::segment(from, to, underlay, underlay_width));
        markers.push(render::Marker::segment(from, to, ink, width));
    }
}

/// World-space silhouette edges of picked drawables for one view, with edges behind the camera
/// dropped exactly as the old screen projection dropped them.
fn selection_edges_world(camera: Camera, viewport: egui::Rect, selected: &[SelectedEdges]) -> Vec<(DVec3, DVec3)> {
    let orthographic = matches!(camera.projection(), Projection::Orthographic { .. });
    let mut outlines = Vec::new();
    for picked in selected {
        let inverse = picked.world_transform.inverse();
        if !inverse.is_finite() {
            continue;
        }
        let eye = inverse.transform_point3(camera.eye());
        let forward = inverse.transform_vector3(camera.forward());
        for edge in picked.edges.iter() {
            let silhouette = match edge.second {
                None => true,
                Some(second) => {
                    let (first_side, second_side) = if orthographic {
                        (edge.first.dot(-forward), second.dot(-forward))
                    } else {
                        let midpoint = (edge.a + edge.b) * 0.5;
                        let to_eye = eye - midpoint;
                        (edge.first.dot(to_eye), second.dot(to_eye))
                    };
                    (first_side > 0.0) != (second_side > 0.0)
                }
            };
            if !silhouette {
                continue;
            }
            let start = picked.world_transform.transform_point3(edge.a);
            let end = picked.world_transform.transform_point3(edge.b);
            if gizmo_math::screen_point(camera, viewport, start).is_none()
                || gizmo_math::screen_point(camera, viewport, end).is_none()
            {
                continue;
            }
            outlines.push((start, end));
        }
    }
    outlines
}

/// Projects the selected line chains into viewport-space polylines.
#[cfg(test)]
///
/// A chain is cut where a point falls behind the camera, so the overlay never draws a segment
/// through the viewer; a chain with fewer than two projected points contributes nothing. The
/// function reads only the stored points and world transforms, so a test can call it without a GPU.
fn selection_outline(camera: Camera, viewport: egui::Rect, chains: &[Polyline]) -> Vec<Vec<egui::Pos2>> {
    chains.iter().flat_map(|chain| project_polyline(camera, viewport, &chain.points, chain.world_transform)).collect()
}

/// Projects one world-space polyline into viewport-space runs, cut where a point falls behind the
/// camera, so an overlay never draws a segment through the viewer.
#[cfg(test)]
fn project_polyline(
    camera: Camera,
    viewport: egui::Rect,
    points: &[DVec3],
    world_transform: DMat4,
) -> Vec<Vec<egui::Pos2>> {
    let mut outlines = Vec::new();
    let mut current = Vec::with_capacity(points.len());
    for point in points {
        let world = world_transform.transform_point3(*point);
        match gizmo_math::screen_point(camera, viewport, world) {
            Some(position) => current.push(position),
            None => {
                if current.len() >= 2 {
                    outlines.push(std::mem::take(&mut current));
                } else {
                    current.clear();
                }
            }
        }
    }
    if current.len() >= 2 {
        outlines.push(current);
    }
    outlines
}

/// Projects the picked drawables' silhouettes into viewport-space segments, two points per edge.
///
/// Headless tests read the same world silhouette the renderer marker pass draws.
#[cfg(test)]
fn selection_edges_outline(camera: Camera, viewport: egui::Rect, selected: &[SelectedEdges]) -> Vec<Vec<egui::Pos2>> {
    selection_edges_world(camera, viewport, selected)
        .into_iter()
        .filter_map(|(from, to)| {
            Some(vec![
                gizmo_math::screen_point(camera, viewport, from)?,
                gizmo_math::screen_point(camera, viewport, to)?,
            ])
        })
        .collect()
}

/// A copy of the frame with one object's dragged vertices at their previewed positions.
///
/// The mesh is cloned, the selected vertices are offset and the clone is tessellated for this frame
/// only; the document keeps the old positions until `mesh.vertices.move` commits them. An object
/// that is not a mesh in the current revision leaves the frame unchanged.
fn preview_vertex_mesh(frame: SceneFrame, project: &Project, preview: VertexPreview<'_>) -> Result<SceneFrame, String> {
    let Some(mesh) = project.object(preview.object).and_then(|object| object.geometry().as_mesh()) else {
        return Ok(frame);
    };
    let mut moved = mesh.clone();
    for vertex in preview.vertices {
        let Ok(index) = usize::try_from(*vertex) else {
            continue;
        };
        let Some(position) = moved.positions().get(index).copied() else {
            continue;
        };
        let Some(target) = preview.moved(*vertex, position) else {
            continue;
        };
        moved.set_position(index, target).map_err(|error| error.to_string())?;
    }
    let data = object_mesh(&moved).map_err(|error| error.to_string())?;
    Ok(frame.with_drawable_mesh(preview.object, Arc::new(data)))
}

/// The face a fill's free axis is carried on, and the two numbers the hand turns it with.
///
/// A face square to the free axis names one place for the whole face, so a part measured off it
/// sticks at the board while the pointer travels over it. The carriage is what the tool holds
/// instead: the part's place and the hand's own place, one step behind, so every millimetre the hand
/// travels moves the part by one. It starts at the place the face itself named, which is why the part
/// never jumps when the carriage begins, and the face is remembered as its normal and offset, which
/// is what keeps the same wall carrying and starts a new one at a new wall (N23).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Carriage {
    /// The face's outward normal, in the world.
    face: geom::DVec3,
    /// The face's plane offset along that normal, in world millimetres.
    offset: f64,
    /// The hand's place along the free axis this step.
    hand: f64,
    /// The part's place this step, which the hand moves next step.
    place: f64,
}

/// How far the point may drift within one face and still be the same face, in millimetres.
///
/// The point rests a micrometre on the free side of the face it met, and the probe answers whole
/// micrometres, so one wall's offset moves by that much between frames; a hundredth of a millimetre
/// separates two walls that are not the same wall.
const CARRIAGE_FACE_MM: f64 = 0.01;

/// Whether `node` offers the three-length grips when it is the only selection.
///
/// A product frame owns an envelope, and those handles belong to the piece being worked in: a closed
/// product is one object in the scene, not a box being sized, and selecting it must not open handles
/// that write `product.envelope.set` (ADR 0098, X47). A solid box is a drawn profile, so its handles
/// are the contour's corner grips (ADR 0138).
fn offers_grips(project: &Project, node: Id, active_product: Option<Id>) -> bool {
    if project.container(node).is_some_and(|container| container.is_product()) {
        return active_product == Some(node);
    }
    crate::box_gizmo::is_box(project, node)
}

/// A K3 guide line as the document draws a chain: an open path on the line's own plane.
///
/// The two ends are world millimetres, and the document's path lives in the node's own plane, so the
/// node stands at the first end with its local +X turned along the line and the path is one segment
/// of its length. A line of no length is not a chain and is skipped by the caller.
fn guide_path(from: [f64; 3], to: [f64; 3]) -> Option<(model::Path, Placement)> {
    let from = DVec3::new(from[0], from[1], from[2]);
    let to = DVec3::new(to[0], to[1], to[2]);
    let direction = to - from;
    let length = direction.length();
    if !length.is_finite() || length <= 0.0 {
        return None;
    }
    let rotation = DQuat::from_rotation_arc(DVec3::X, direction.normalize());
    let placement = Placement::new(from, rotation).ok()?;
    let before = units::Length::from_micrometres((length * 1_000.0).round() as i64);
    let path =
        model::Path::polyline(vec![[units::Length::ZERO, units::Length::ZERO], [before, units::Length::ZERO]], false)
            .ok()?;
    Some((path, placement))
}

/// The document's segment id for one position in a contour ring.
///
/// A ring hands its segment ids out from one, in travel order, so the position a reader planned is
/// the id less one — the rule a band's own `Elem` follows too (I3, I6).
fn ring_segment_id(position: usize) -> Option<model::ContourSegmentId> {
    let id = u32::try_from(position).ok()?.checked_add(1)?;
    model::ContourSegmentId::new(id)
}

/// The end an imported record is anchored to, as the document names it.
fn edge_ref(edge: import::plan::PlannedEdge, name: &str) -> Option<model::EdgeRef> {
    match edge {
        import::plan::PlannedEdge::End(end) => Some(model::EdgeRef::Rect { edge: end }),
        import::plan::PlannedEdge::Segment(position) => {
            let Some(segment) = ring_segment_id(position) else {
                log::warn!("{name}: an operation names ring segment {position}");
                return None;
            };
            Some(model::EdgeRef::Ring { segment })
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use geom::{DMat4, DQuat, DVec3};
    use model::{CameraProjection, ClassCode, Container, Envelope, LightSpec};
    use scene::Projection;
    use testkit::{millimetres, sample_project};

    use super::*;
    use crate::icons;
    use crate::scene_build::evaluate;
    use crate::view_cluster::projection_button;

    #[test]
    fn switching_a_light_from_the_render_place_is_session_visibility_not_a_document_edit() {
        let mut project = sample_project();
        let root = project.root().id();
        let light =
            project.add_light(root, "Key", Placement::IDENTITY, LightSpec::sun([1.0; 3], 1.5)).expect("a light");
        let session = engine::Session::with_directory(project, testkit::sample_catalog());
        let settings = Settings::default();
        let shell = Shell::default();
        let mut document =
            Document::new(None, &settings, &shell, session, PreservedSections::new(), None).expect("a document");
        let revision = document.session.project().revision();
        assert!(!document.editor.flags().is_hidden(light));
        assert!(!document.drawn_frame().lighting.key_is_default, "the authored sun is the key");

        document.set_light_visible(light, false);
        assert!(document.editor.flags().is_hidden(light));
        assert!(document.drawn_frame().lighting.key_is_default, "with the sun hidden the frame has only the default");
        assert_eq!(document.session.project().revision(), revision, "the switch is not a document edit");

        document.set_light_visible(light, true);
        assert!(!document.editor.flags().is_hidden(light));
        assert!(!document.drawn_frame().lighting.key_is_default, "showing the light brings the authored sun back");
        assert_eq!(document.session.project().revision(), revision);
    }

    #[test]
    fn a_render_pane_gets_its_own_place_and_switching_back_leaves_the_scene_view() {
        // U219: a leaf switched to Render gets an independent render place in Camera mode with its
        // own numbers, while the full Render place keeps its own; switching back to Scene drops
        // the leaf from the render pane slots but keeps the scene camera and layout.
        let session = crate::scene_build::demo_session().expect("the sample scene");
        let settings = Settings::default();
        let shell = Shell::default();
        let mut document =
            Document::new(None, &settings, &shell, session, PreservedSections::new(), None).expect("a document");
        let revision = document.session.project().revision();
        document.set_layout(LayoutKind::TwoColumns);
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let ids: Vec<LeafId> = document.layout.regions(area).into_iter().map(|(leaf, _)| leaf).collect();
        let first = ids[0];
        document.layout.set_active(first);
        let camera_before = document.layout.active_leaf().camera();
        document.set_active_content(LeafContent::Render);
        let slots = document.render_pane_slots();
        assert_eq!(slots.len(), 1, "one leaf is a live render pane");
        let crate::render_place::RenderSlot::Pane(key) = slots[0] else { panic!("a pane slot") };
        assert_eq!(key.leaf, first);
        {
            let place = document.render_slot_mut(slots[0]);
            assert_eq!(place.mode(), ui::render_page::PictureMode::Camera, "a pane opens in camera mode");
            place.set_save_path("/tmp/only-pane.png");
        }
        assert!(
            document.render_place.page_parts().0.save_path.is_empty(),
            "the pane's numbers are not the full Render place's"
        );
        assert_eq!(document.session.project().revision(), revision, "content mode is view state");
        document.set_active_content(LeafContent::Scene);
        assert!(document.render_pane_slots().is_empty(), "switching back removes the pane from the scene");
        assert_eq!(document.layout.active_leaf().camera(), camera_before, "the scene camera is kept");
        assert_eq!(document.layout.kind(), LayoutKind::TwoColumns, "the split layout is kept");
    }

    #[test]
    fn a_running_render_pane_is_not_a_change_that_asks_for_a_full_rate_repaint() {
        // Y64: polling a pane with a background run in flight returns false when no new picture or
        // finished answer arrived; the pane's own poll schedules the ~30 ms timer, and is_running
        // is never reported as changed for an immediate repaint.
        let session = crate::scene_build::demo_session().expect("the sample scene");
        let settings = Settings::default();
        let shell = Shell::default();
        let mut document =
            Document::new(None, &settings, &shell, session, PreservedSections::new(), None).expect("a document");
        document.set_layout(LayoutKind::TwoColumns);
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let first = document.layout.regions(area).into_iter().next().expect("a leaf").0;
        document.layout.set_active(first);
        document.set_active_content(LeafContent::Render);
        let slot = document.render_pane_slots()[0];
        document.render_slot_mut(slot).hold_test_job();
        assert!(document.render_slot(slot).is_some_and(|place| place.is_running()));
        let ctx = eframe::egui::Context::default();
        assert!(
            !document.poll_render_panes(&ctx, None),
            "a running pane with no new snapshot or finished run is not a change"
        );
        document.render_slot_mut(slot).cancel();
        document.render_slot_mut(slot).wait(&ctx, None);
        assert!(!document.render_slot_mut(slot).is_running());
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn a_live_render_pane_runs_its_own_picture_and_asks_for_a_draft_on_a_camera_move() {
        // U219: a leaf's live render pane has its own stage and picture; rendering it leaves the
        // full Render place untouched, and a camera drag asks the shell for an interactive draft.
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to render a live pane");
            return;
        };
        let session = crate::scene_build::demo_session().expect("the sample scene");
        let settings = Settings::default();
        let shell = Shell::default();
        let mut document =
            Document::new(None, &settings, &shell, session, PreservedSections::new(), None).expect("a document");
        document.set_layout(LayoutKind::TwoColumns);
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let first = document.layout.regions(area).into_iter().next().expect("a leaf").0;
        document.layout.set_active(first);
        document.set_active_content(LeafContent::Render);
        let slot = document.render_pane_slots()[0];
        let revision = document.session.project().revision();
        {
            let place = document.render_slot_mut(slot);
            let (settings, _, _, _) = place.page_parts();
            settings.width = 32;
            settings.height = 24;
            settings.samples = 1;
            settings.auto_size = false;
            settings.denoise = false;
        }
        let ctx = eframe::egui::Context::default();
        document.start_render_on(slot, &ctx, Some(&state)).expect("the pane render starts");
        document.render_slot_mut(slot).wait(&ctx, Some(&state));
        assert!(matches!(document.render_slot_mut(slot).stage(), ui::render_page::Stage::Done(_)));
        assert!(document.render_slot_mut(slot).picture().is_some(), "the pane keeps its picture");
        assert!(matches!(document.render_place.stage(), ui::render_page::Stage::Idle), "the full place stays idle");
        assert!(document.render_place.picture().is_none());
        assert_eq!(document.session.project().revision(), revision, "a pane render writes no document");

        let camera = document.camera();
        let place = document.render_slot_mut(slot);
        place.orbit(camera, 12.0, 5.0);
        assert!(place.take_due_draft(std::time::Instant::now()), "the camera move asks for a draft");
        place.release(&state);
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn a_light_mix_switch_keeps_the_documents_lights_and_session_visibility() {
        // Y27: the mix lives in the render place. Switching a light off in the kept mix recomposes
        // the kept picture only: the document's light records, its revision and the session's
        // visibility flags all stay as they were.
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to switch a light mix on");
            return;
        };
        let mut project = sample_project();
        let root = project.root().id();
        let key = project
            .add_light(
                root,
                "Key",
                Placement::new(DVec3::new(0.0, 300.0, 2200.0), DQuat::IDENTITY).expect("a placement"),
                LightSpec::point([1.0; 3], 1400.0),
            )
            .expect("a light");
        let fill = project
            .add_light(
                root,
                "Fill",
                Placement::new(DVec3::new(600.0, 200.0, 1800.0), DQuat::IDENTITY).expect("a placement"),
                LightSpec::point([0.9, 0.9, 1.0], 900.0),
            )
            .expect("a second light");
        let session = engine::Session::with_directory(project, testkit::sample_catalog());
        let settings = Settings::default();
        let shell = Shell::default();
        let mut document =
            Document::new(None, &settings, &shell, session, PreservedSections::new(), None).expect("a document");
        let ctx = eframe::egui::Context::default();
        let revision = document.session.project().revision();
        let specs = (
            document.session.project().light(key).expect("key").color(),
            document.session.project().light(key).expect("key").intensity(),
            document.session.project().light(fill).expect("fill").color(),
            document.session.project().light(fill).expect("fill").intensity(),
        );
        let lighting_before = document.drawn_frame().lighting.clone();
        let slots =
            crate::scene_build::authored_lighting_slots(document.session.project(), document.editor.flags(), None)
                .map(|(_, slots)| slots.to_final())
                .unwrap_or_default();
        let bases: Vec<(u64, [f32; 3])> = document
            .session
            .project()
            .query(&model::NodeQuery::any().with_kind(model::StructuralKind::Light))
            .into_iter()
            .filter_map(|id| document.session.project().light(id).map(|light| (id.get(), light.color())))
            .collect();
        document.render_place.set_light_ids(slots);
        document.render_place.set_light_bases(bases);
        {
            let (settings, _, _, _) = document.render_place.page_parts();
            settings.width = 32;
            settings.height = 24;
            settings.samples = 48;
            settings.light_mix = true;
        }
        let frame = document.drawn_frame().clone();
        let camera = document.camera();
        document.render_place.start(&ctx, Some(&state), frame, camera, revision.get()).expect("the mixed run starts");
        document.render_place.wait(&ctx, Some(&state));
        assert!(matches!(document.render_place.stage(), ui::render_page::Stage::Done(_)), "the run finished");
        assert!(document.render_place.mix_option(fill).is_some(), "the fill lamp has a kept-mix row");

        // Switch the fill lamp off in the kept mix: the shell state changes, nothing else does.
        assert!(
            document.render_place.edit_mix(Some(&state), crate::render_place::MixEdit::Switch { id: fill, on: false })
        );
        assert!(!document.render_place.mix_option(fill).expect("row").on);
        assert!(!document.render_place.is_running(), "a mix switch traces nothing");
        assert_eq!(document.session.project().revision(), revision, "no document edit");
        assert!(!document.editor.flags().is_hidden(fill), "the session's light is still visible");
        assert_eq!(
            (
                document.session.project().light(key).expect("key").color(),
                document.session.project().light(key).expect("key").intensity(),
                document.session.project().light(fill).expect("fill").color(),
                document.session.project().light(fill).expect("fill").intensity(),
            ),
            specs,
            "the lights keep their own colour and strength"
        );
        assert_eq!(document.drawn_frame().lighting, lighting_before, "the frame's lighting is untouched");
    }

    #[test]
    fn a_typed_move_distance_pins_the_gap_to_the_next_surface() {
        // Two 600 mm pieces stand 400 mm apart: the probe finds the right wall and nothing on the
        // left, so one field is live and one is disabled.
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("an empty project");
        let root_id = project.root().id();
        let envelope = || Envelope::new(millimetres(600), millimetres(600), millimetres(600)).expect("a box");
        let moved = project
            .add_product(root_id, "Moved", ClassCode::GENERAL_PRODUCT, envelope(), Placement::IDENTITY)
            .expect("a product");
        let beside = Placement::new(DVec3::new(1000.0, 0.0, 0.0), DQuat::IDENTITY).expect("a placement");
        project
            .add_product(root_id, "Beside", ClassCode::GENERAL_PRODUCT, envelope(), beside)
            .expect("a second product");
        let measure =
            measure_move(&project, moved, gizmo_math::Axis::X, gizmo_math::AxisFrame::WORLD, None).expect("two faces");
        assert_eq!(measure.start_low, 0.0);
        assert_eq!(measure.extent, 600.0);
        assert_eq!(measure.wall_low, None, "nothing stands to the left");
        let wall_high = measure.wall_high.expect("the second piece is the right wall");
        assert!((wall_high - 1000.0).abs() < 1.0e-6, "the shell face is the surface: {wall_high}");
        let mut distances = measure.distances;
        assert_eq!(distances.value(Side::High), Some(400.0));
        distances.place(Side::High, 100.0).expect("the piece fits the gap");
        assert!((distances.low() - 300.0).abs() < 1.0e-9, "{:?}", distances.low());
        let pinned = distances.pinned_low().expect("the typed distance pins the low face");
        assert!((pinned - measure.start_low - 300.0).abs() < 1.0e-9, "the drag delta is the typed gap");
    }

    #[test]
    fn the_field_at_a_captured_face_measures_the_surface_the_rule_used() {
        // A piece two millimetres off the Y = 0 plane: the rule snaps it flush, and the field has to
        // measure the plane the release landed on. The probe finds no wall there — a coordinate plane
        // has no body behind it — so without the capture the field would say the piece is free.
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("an empty project");
        let root_id = project.root().id();
        let envelope = Envelope::new(millimetres(600), millimetres(560), millimetres(720)).expect("a box");
        let at = Placement::new(DVec3::new(0.0, 1500.0, 0.0), DQuat::IDENTITY).expect("a placement");
        let piece = project.add_product(root_id, "Piece", ClassCode::GENERAL_PRODUCT, envelope, at).expect("a product");
        let measure =
            measure_move(&project, piece, gizmo_math::Axis::Y, gizmo_math::AxisFrame::WORLD, None).expect("two faces");
        assert_eq!(measure.wall_low, None, "nothing stands below the piece");

        let rule = project.move_rule(&[piece], model::MoveSettings::default(), None).expect("an object drag");
        let limit = rule.limit(model::MoveAxis::Y, -1498.0);
        let capture = limit.capture.expect("the plane captured the drag");
        let (wall_low, wall_high) = captured_walls(&measure, Some(capture));
        assert_eq!(wall_low, Some(capture.at_mm), "the field measures the surface the rule named");
        assert_eq!(wall_high, measure.wall_high, "the other side keeps its probe");

        let mut distances = measure.distances;
        let low = measure.start_low + limit.distance_mm;
        distances.sync(wall_low, wall_high, low, low + measure.extent);
        assert_eq!(distances.value(Side::Low), Some(0.0), "the piece landed flush on the plane");
        assert_eq!(distances.low(), capture.at_mm, "the face is where the number says it is");
    }

    #[test]
    fn a_closed_product_offers_no_size_grips_until_it_is_opened() {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("an empty project");
        let root_id = project.root().id();
        let envelope = Envelope::new(millimetres(700), millimetres(560), millimetres(720)).expect("an envelope");
        let product = project
            .add_product(root_id, "Cabinet", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
            .expect("a product");
        assert!(!offers_grips(&project, product, None), "a closed piece is not a box being sized");
        assert!(offers_grips(&project, product, Some(product)), "the open piece offers its envelope");
    }

    #[test]
    fn a_cheap_rebuild_is_never_announced() {
        let mut rebuild = Rebuild::default();
        assert!(!rebuild.busy(true), "nothing is known about a scene that has not rebuilt yet");
        rebuild.record(Duration::from_millis(8));
        assert!(!rebuild.slow(), "8 ms is inside the budget");
        assert!(!rebuild.busy(true), "a cheap rebuild shows no message");
        assert!(!rebuild.defer(true), "and it does not cost a frame");
        assert!(!rebuild.busy(false));
    }

    #[test]
    fn a_simulated_slow_rebuild_reports_busy_and_waits_one_frame() {
        // A rebuild that overran the budget is announced before the next one runs: the first frame
        // paints «Перестроение…» and keeps the last good geometry, and the work runs on the next.
        let mut rebuild = Rebuild::default();
        rebuild.record(SLOW_REBUILD);
        assert!(rebuild.slow());
        assert!(rebuild.busy(true), "the status bar says the scene is rebuilding");
        assert!(rebuild.defer(true), "the frame does no work, so it stays responsive");
        assert!(rebuild.busy(true), "the message is still up on the frame that works");
        assert!(!rebuild.defer(true), "the next frame pays for the rebuild");
        rebuild.record(Duration::from_millis(4));
        assert!(!rebuild.busy(true), "a fast rebuild ends the message");
    }

    #[test]
    fn the_rebuild_flag_clears_when_nothing_is_pending() {
        let mut rebuild = Rebuild::default();
        rebuild.record(SLOW_REBUILD);
        assert!(rebuild.defer(true));
        assert!(!rebuild.defer(false), "an idle frame runs no work and clears the flag");
        assert!(rebuild.defer(true), "so the next slow rebuild is announced again");
    }

    #[test]
    fn the_check_writes_once_and_a_second_one_writes_nothing() {
        // The pull is open and holds the document's height: the first check writes nothing either,
        // because the body already has that height.
        assert!(!extrude_writes(Some(millimetres(100)), millimetres(100)), "no write when the document agrees");
        assert!(extrude_writes(Some(millimetres(100)), millimetres(250)), "a new height is written");
        assert!(
            !extrude_writes(None, millimetres(250)),
            "a closed pull writes nothing, so a double check is one write"
        );
    }

    /// Root (1): shelf (2), drawer (3) with front (4), rig (5) carrying a camera and a light.
    struct Fixture {
        project: Project,
        rig: Id,
        camera: Id,
        light: Id,
    }

    fn fixture() -> Fixture {
        let mut project = sample_project();
        let root = project.root().id();
        let rig = project
            .add_component(
                root,
                "Rig",
                Placement::new(DVec3::new(100.0, 0.0, 0.0), DQuat::IDENTITY).expect("placement"),
            )
            .expect("rig");
        let camera = project
            .add_camera(
                rig,
                "Camera",
                Placement::new(DVec3::new(0.0, 20.0, 0.0), DQuat::IDENTITY).expect("placement"),
                CameraProjection::DEFAULT,
            )
            .expect("camera");
        let light = project
            .add_light(
                rig,
                "Fill",
                Placement::new(DVec3::new(0.0, 0.0, 30.0), DQuat::IDENTITY).expect("placement"),
                LightSpec::point([1.0; 3], 1000.0),
            )
            .expect("light");
        Fixture { project, rig, camera, light }
    }

    #[test]
    fn the_display_switch_hides_the_corner_widget_without_touching_the_document() {
        // The widget is a view-state drawing, so its switch is one: a press on it draws nothing on
        // the next frame and cannot reach the document (U73).
        let session = crate::scene_build::demo_session().expect("the sample scene");
        let revision = session.project().revision();
        let view = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
        let chrome = Chrome {
            panels: crate::side_panels::PanelRects::default(),
            ribbon: egui::Rect::from_min_size(view.min, egui::vec2(view.width(), ui::toolbars::height(true))),
            list: None,
            menu: None,
            tool: None,
            operation: None,
            picker: None,
            banding_picker: None,
            fasten_picker: None,
            cutter_picker: None,
            product: None,
            overlay: None,
            quick_render: [None; 8],
        };
        let mut cluster = ViewCluster::default();
        assert!(cluster.widget_visible(), "the corner widget is on until the switch turns it off");
        assert!(widget_placement(&cluster, view, &chrome).is_some(), "a plain view has a free corner");

        cluster.show_widget = false;
        assert!(
            widget_placement(&cluster, view, &chrome).is_none(),
            "a hidden widget draws no cube, no home and no projection button"
        );
        assert_eq!(session.project().revision(), revision, "a display switch is view state, never an edit");
    }

    #[test]
    fn the_display_strengths_reach_the_frame_and_the_shadow_does_not_cost_an_upload() {
        // U64: the grid and outline strengths are workspace values the renderer reads when it builds
        // the line buffers, so a change to one repaints the frame; U107: the shadow's intensity is
        // read from the view's uniform, so it never repaints anything. U109: the floor's opacity is
        // read by the same uniform, so it does not repaint either.
        let settings = ViewportSettings {
            grid_strength: 25,
            edge_strength: 0,
            shadow_strength: 80,
            floor_opacity: 40,
            ..ViewportSettings::default()
        };
        let display = Display::of(&settings, SceneColors::DARK);
        let mut frame = SceneFrame::default();
        display.apply(&mut frame);
        assert!((frame.grid.ink_strength - 0.25).abs() < 1.0e-6, "the grid strength reaches the frame");
        assert_eq!(frame.edge_strength, 0.0, "the outline strength reaches the frame");
        assert!((frame.contact_shadows.strength - 0.8).abs() < 1.0e-6, "and the shadow's");
        assert!((frame.floor_opacity - 0.4).abs() < 1.0e-6, "and the floor's own opacity");

        let quieter = Display::of(&ViewportSettings { grid_strength: 10, ..settings }, SceneColors::DARK);
        assert!(quieter.repaints(display), "a grid strength repaints the frame's own lines");
        let darker = Display::of(&ViewportSettings { edge_strength: 50, ..settings }, SceneColors::DARK);
        assert!(darker.repaints(display), "so does an outline strength");
        let dimmer = Display::of(&ViewportSettings { shadow_strength: 30, ..settings }, SceneColors::DARK);
        assert!(!dimmer.repaints(display), "the shadow's intensity is a uniform, never an upload");
        let ground = Display::of(&ViewportSettings { floor_opacity: 100, ..settings }, SceneColors::DARK);
        assert!(!ground.repaints(display), "and so is the floor's opacity");
        assert_ne!(ground.floor_opacity, display.floor_opacity, "though the two frames draw different floors");
        let same = Display::of(&settings, SceneColors::LIGHT);
        assert!(same.repaints(display), "and a theme is the colours the lines are drawn with");
    }

    #[test]
    fn a_theme_switch_repaints_the_frame_without_touching_the_document() {
        let session = crate::scene_build::demo_session().expect("the sample scene");
        let mut cache = EvaluationCache::new();
        let mut kernel = TruckKernel::new();
        let evaluated =
            evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("evaluated scene");
        let revision = session.project().revision();
        let settings = ViewportSettings::default();
        let mut dark = evaluated.frame.clone();
        let mut light = evaluated.frame;
        Display::of(&settings, SceneColors::DARK).apply(&mut dark);
        Display::of(&settings, SceneColors::LIGHT).apply(&mut light);

        assert_eq!(dark.background, SceneColors::DARK.background);
        assert_eq!(light.background, SceneColors::LIGHT.background, "the viewport clears to the light chrome");
        assert_eq!(light.grid.minor_color, SceneColors::LIGHT.grid.minor_color, "the floor grid follows the variant");
        assert_eq!(light.line_ink, SceneColors::LIGHT.line_ink, "the unlit chains follow it too");
        assert!(light.polylines().iter().all(|line| line.color.is_none()), "a drawn path takes the frame ink");
        let materials =
            |frame: &SceneFrame| frame.drawables().iter().map(|drawable| drawable.color).collect::<Vec<_>>();
        assert_eq!(materials(&light), materials(&dark), "the furniture keeps its material colours");
        assert_eq!(dark.grid.visible, light.grid.visible, "the viewport's grid switch is not the theme's");
        assert_eq!(session.project().revision(), revision, "a variant is view state, never an edit");
    }

    #[test]
    fn the_view_tabs_shadow_switch_leaves_the_neighbour_drawing_its_own() {
        // U107: the ground shadow is an attribute of the view. The View tab's cell flips the active
        // leaf alone, so a split workspace draws one cell with a shadow and the next without, and
        // neither the document nor the workspace's intensity moves.
        let session = crate::scene_build::demo_session().expect("the sample scene");
        let revision = session.project().revision();
        let settings = Settings::default();
        let shell = Shell::default();
        let mut document = Document::new(None, &settings, &shell, session, PreservedSections::new(), None)
            .expect("a headless document");
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        document.layout.set_kind(crate::view_layout::LayoutKind::TwoColumns);
        let regions = document.layout.regions(area);
        let (first, second) = (regions[0].0, regions[1].0);
        assert!(document.layout.leaf(first).expect("first").shadows(), "a fresh split draws the shadow twice");

        document.toggle_shadows();
        assert!(!document.layout.leaf(first).expect("first").shadows(), "the active view lost its shadow");
        assert!(document.layout.leaf(second).expect("second").shadows(), "its neighbour still draws one");
        assert_eq!(
            document.layout.leaf(first).expect("first").style(),
            ui::display::ShadingStyle::default(),
            "Shadows off never rewrites the display style"
        );
        assert!(!document.frame().contact_shadows.visible, "the frame's fallback follows the active view");
        assert!(document.frame().contact_shadows.strength > 0.0, "the switch never rewrites the intensity");
        let specs = document.view_specs(area, &regions, 1.0, settings.viewport.shadow_strength, &[]);
        assert_eq!(specs.len(), 2);
        assert!(!specs[0].flat(), "Shadows off never makes a shaded view flat (X189)");
        assert!(!specs[0].shadows_enabled(), "but disables its cast shadows and AO");
        assert!(!specs[1].flat(), "the neighbour stays lit");
        assert!(specs[1].shadows_enabled(), "and keeps its own shadow and AO switch");

        document.layout.set_active(second);
        document.toggle_shadows();
        assert!(!document.layout.leaf(second).expect("second").shadows());
        assert_eq!(document.session.project().revision(), revision, "a view switch is never an edit");

        // The Simple view mode is its own per-view style and makes the view flat with the shadow
        // switch still on, while another leaf keeps the lit style.
        let specs = document.view_specs(area, &regions, 1.0, settings.viewport.shadow_strength, &[]);
        assert!(specs.iter().all(|spec| !spec.flat()), "Shadows off on both leaves still keeps them lit");
        assert!(specs.iter().all(|spec| !spec.shadows_enabled()), "while both have their shadows gated off");
        document.toggle_shadows();
        document.layout.set_active(first);
        document.layout.set_active_style(ui::display::ShadingStyle::Simple);
        let specs = document.view_specs(area, &regions, 1.0, settings.viewport.shadow_strength, &[]);
        assert!(specs[0].flat(), "the Simple style is flat with its shadow switch on");
        assert!(!specs[0].shadows_enabled(), "and draws no cast shadows or AO");
        assert!(!specs[1].flat(), "the neighbour keeps its lit view");
        assert!(specs[1].shadows_enabled(), "and its Shadows switch is back on");
        assert_eq!(document.session.project().revision(), revision, "a style change is never an edit");
    }

    #[test]
    fn the_tiling_grid_is_off_until_a_view_asks_for_it_and_the_tab_keeps_its_answer() {
        // Y16: the grid says where a material's picture repeats, which is a question about the
        // material, so it is view state like the shadow's switch beside it — off until asked for, one
        // leaf's answer, no revision, and the tab carries it across a switch of documents.
        let settings = Settings::default();
        let shell = Shell::default();
        let open = || {
            let session = crate::scene_build::demo_session().expect("the sample scene");
            Document::new(None, &settings, &shell, session, PreservedSections::new(), None)
                .expect("a headless document")
        };
        let mut tabs = crate::tabs::Tabs::new(open());
        let first_tab = tabs.active_id();
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        tabs.active_mut().layout.set_kind(crate::view_layout::LayoutKind::TwoColumns);
        let regions = tabs.active().layout.regions(area);
        let (left, right) = (regions[0].0, regions[1].0);
        assert!(!tabs.active().layout.leaf(left).expect("left").decor_grid(), "a fresh view draws no grid");
        let revision = tabs.active().session.project().revision();

        tabs.active_mut().toggle_decor_grid();
        assert!(tabs.active().layout.leaf(left).expect("left").decor_grid(), "the active view shows the tiling");
        assert!(!tabs.active().layout.leaf(right).expect("right").decor_grid(), "its neighbour does not");
        assert_eq!(tabs.active().session.project().revision(), revision, "a view switch is never an edit");
        // The spec the renderer receives is per view: the one leaf that asked for the grid carries
        // the theme's weight in the screen's own pixels, and the other carries nothing at all.
        let specs = tabs.active().view_specs(area, &regions, 2.0, settings.viewport.shadow_strength, &[]);
        assert_eq!(specs.len(), 2);
        let grid = specs[0].decor_grid.expect("the active view hands the renderer a grid");
        assert_eq!(grid.half_width(), ui::theme::DECOR_GRID_STROKE, "one and a half points at two pixels a point");
        assert_eq!(specs[1].decor_grid, None, "the neighbour hands the renderer none");

        // A second document opens with its own workspace, and switching back finds the grid on.
        let second_tab = tabs.add(open());
        tabs.activate(second_tab);
        assert!(!tabs.active().layout.active_decor_grid(), "a new document starts with the guide off");
        tabs.activate(first_tab);
        assert!(tabs.active().layout.leaf(left).expect("left").decor_grid(), "the tab kept its answer");
    }

    /// A view looking through an authored camera follows the camera live while it is dragged: the
    /// view is built from the previewed placement, not the placement the document still holds
    /// (U213).
    #[test]
    fn a_view_looking_through_a_dragged_camera_follows_the_preview_live() {
        let settings = Settings::default();
        let shell = Shell::default();
        let mut project = sample_project();
        let root = project.root().id();
        let camera =
            project.add_camera(root, "Camera", Placement::IDENTITY, CameraProjection::DEFAULT).expect("camera");
        let session = engine::Session::new(project);
        let mut document = Document::new(None, &settings, &shell, session, PreservedSections::new(), None)
            .expect("a headless document");

        let active = document.layout.active();
        document.layout.leaf_mut(active).expect("the active leaf exists").set_camera_mode(CameraMode::Authored(camera));

        let moved = Placement::new(DVec3::new(1000.0, 200.0, 300.0), DQuat::IDENTITY).expect("placement");
        let previewed = [(camera, moved)];

        // The view through the dragged camera follows the previewed placement in the same gesture.
        let live = document.leaf_camera_with_preview(active, &previewed);
        assert_eq!(live.eye(), moved.translation(), "the live camera eye is the previewed placement");

        // Without a preview the view keeps the document's placement.
        let stale = document.leaf_camera(active);
        assert_eq!(stale.eye(), DVec3::ZERO, "the document's camera still sits at the origin");

        // A free view follows nothing: a preview of another node does not move it.
        document.layout.leaf_mut(active).expect("the active leaf exists").set_camera_mode(CameraMode::Free);
        let without_preview = document.leaf_camera(active);
        let free = document.leaf_camera_with_preview(active, &previewed);
        assert_eq!(free, without_preview, "a free view keeps its own camera and ignores the preview");
    }

    /// The renderer's per-view spec builds the camera from the previewed placement, so the frame a
    /// drag draws follows the camera node live in the same gesture (U213).
    #[test]
    fn view_specs_renders_through_a_dragged_camera_live() {
        let settings = Settings::default();
        let shell = Shell::default();
        let mut project = sample_project();
        let root = project.root().id();
        let camera =
            project.add_camera(root, "Camera", Placement::IDENTITY, CameraProjection::DEFAULT).expect("camera");
        let session = engine::Session::new(project);
        let mut document = Document::new(None, &settings, &shell, session, PreservedSections::new(), None)
            .expect("a headless document");

        let active = document.layout.active();
        document.layout.leaf_mut(active).expect("the active leaf exists").set_camera_mode(CameraMode::Authored(camera));

        let moved = Placement::new(DVec3::new(1000.0, 200.0, 300.0), DQuat::IDENTITY).expect("placement");
        let previewed = [(camera, moved)];

        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let regions = document.layout.regions(area);
        let specs = document.view_specs(area, &regions, 2.0, 0, &previewed);
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].camera.eye(), moved.translation(), "the rendered view follows the previewed camera");

        // No preview: the spec keeps the document's placement.
        let still = document.view_specs(area, &regions, 2.0, 0, &[]);
        assert_eq!(still[0].camera.eye(), DVec3::ZERO, "the rendered view keeps the document's camera");
    }

    #[test]
    fn the_depth_of_field_preview_is_per_view_and_never_alters_the_final_render() {
        // U240: the preview switch is per-leaf view state, asks for a DoF pass only for its own
        // authored perspective camera with a real lens, keeps the f-stop radius cap per DPI, and
        // leaves the document, undo, the final render frame and a split neighbour untouched.
        let settings = Settings::default();
        let shell = Shell::default();
        let mut project = sample_project();
        let root = project.root().id();
        let camera =
            project.add_camera(root, "Camera", Placement::IDENTITY, CameraProjection::DEFAULT).expect("camera");
        let lens = model::CameraLens::with_sensor_height(
            testkit::millimetres(45),
            testkit::millimetres(1_200),
            testkit::millimetres(24),
        )
        .expect("a lens");
        project.set_camera_lens(camera, lens).expect("the lens");
        let revision = project.revision();
        let session = engine::Session::new(project);
        let mut document = Document::new(None, &settings, &shell, session, PreservedSections::new(), None)
            .expect("a headless document");
        let active = document.layout.active();
        document.layout.leaf_mut(active).expect("the active leaf exists").set_camera_mode(CameraMode::Authored(camera));
        document.editor.select_nodes(vec![camera]);
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let regions = document.layout.regions(area);

        let before = document.view_specs(area, &regions, 1.0, 0, &[]);
        assert_eq!(before[0].dof, None, "a fresh view draws the sharp image");
        assert_eq!(document.session.project().revision(), revision);
        let final_before = document.render_frame().expect("the final frame");

        document.apply_dof_preview_request(true);
        assert!(document.layout.active_dof_preview(), "the active leaf keeps the request");
        assert_eq!(document.session.project().revision(), revision, "the preview toggle writes no revision");
        assert!(!document.session.can_undo(), "and no undo entry");

        let specs = document.view_specs(area, &regions, 1.0, 0, &[]);
        assert_eq!(specs[0].dof.expect("the view asks for a DoF pass").max_radius_px(), 12.0);
        let hidpi = document.view_specs(area, &regions, 4.0, 0, &[]);
        assert_eq!(
            hidpi[0].dof.expect("the view asks for a DoF pass").max_radius_px(),
            24.0,
            "4x DPI clamps the 12 pt radius to the 24 px ceiling"
        );
        let after = document.render_frame().expect("the final frame");
        assert_eq!(after.camera.aperture(), final_before.camera.aperture(), "the final camera is untouched");
        assert_eq!(after.camera.focus(), final_before.camera.focus(), "and its focus is untouched");
        assert_eq!(after.drawables().len(), final_before.drawables().len(), "the final geometry is untouched");

        // The neighbour leaf of a split keeps its own sharp image.
        document.layout.set_kind(crate::view_layout::LayoutKind::TwoColumns);
        let split_area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let split_regions = document.layout.regions(split_area);
        let (first, second) = (split_regions[0].0, split_regions[1].0);
        document.layout.set_active(first);
        document.layout.set_active_dof_preview(true);
        document.layout.leaf_mut(first).expect("first").set_camera_mode(CameraMode::Authored(camera));
        let _ = second;
        let split = document.view_specs(split_area, &split_regions, 1.0, 0, &[]);
        assert_eq!(split.iter().filter(|spec| spec.dof.is_some()).count(), 1, "only the requesting leaf blurs");

        // Free view, orthographic projection and a pinhole lens are inactive even with the flag set.
        document.layout.set_kind(crate::view_layout::LayoutKind::Single);
        let single = document.layout.regions(area);
        document.layout.leaf_mut(document.layout.active()).expect("leaf").set_dof_preview(true);
        document.layout.leaf_mut(document.layout.active()).expect("leaf").set_camera_mode(CameraMode::Free);
        assert_eq!(document.view_specs(area, &single, 1.0, 0, &[])[0].dof, None, "free view draws sharp");
        document.layout.leaf_mut(document.layout.active()).expect("leaf").set_camera_mode(CameraMode::Authored(camera));
        let ortho = CameraProjection::Orthographic { height: Length::from_millimetres(500).expect("height") };
        let ortho_params = serde_json::to_value(engine::CameraProjectionSet { camera, projection: ortho })
            .expect("orthographic params");
        document
            .session
            .dispatch(engine::scene_cmds::CAMERA_PROJECTION_SET_ID, &ortho_params)
            .expect("orthographic projection");
        assert_eq!(document.view_specs(area, &single, 1.0, 0, &[])[0].dof, None, "orthographic draws sharp");
        let persp_params =
            serde_json::to_value(engine::CameraProjectionSet { camera, projection: CameraProjection::DEFAULT })
                .expect("perspective params");
        document
            .session
            .dispatch(engine::scene_cmds::CAMERA_PROJECTION_SET_ID, &persp_params)
            .expect("perspective projection");
        let pinhole_params = serde_json::to_value(engine::CameraLensSet { camera, lens: model::CameraLens::PINHOLE })
            .expect("pinhole params");
        document.session.dispatch(engine::scene_cmds::CAMERA_LENS_SET_ID, &pinhole_params).expect("a pinhole");
        assert_eq!(document.view_specs(area, &single, 1.0, 0, &[])[0].dof, None, "a pinhole draws sharp");
    }

    #[test]
    fn shadows_off_and_the_simple_style_change_only_the_viewport_not_the_final_render() {
        // Y93/X189 constraint: the flat view and the Shadows switch are viewport view state only.
        // Turning Shadows off, choosing the Simple style, and rebuilding the final frame under those
        // view fields leaves the CPU final render picture, its metadata PNG and its render metadata
        // byte-for-byte unchanged, while the viewport specs carry the flat flag or shadow gate and
        // the document revision and undo stay put.
        let settings = Settings::default();
        let shell = Shell::default();
        let session = crate::scene_build::demo_session().expect("the sample scene");
        let mut document = Document::new(None, &settings, &shell, session, PreservedSections::new(), None)
            .expect("a headless document");
        let workspace_before = settings.to_json().expect("the workspace serialises");
        let revision = document.session.project().revision();
        let undo_before = document.session.can_undo();
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let regions = document.layout.regions(area);
        let strength = settings.viewport.shadow_strength;
        let lit = document.view_specs(area, &regions, 1.0, strength, &[]);
        assert_eq!(lit[0].shading, ui::display::ShadingStyle::ShadedWithEdges, "the default style is unchanged");
        assert!(!lit[0].flat(), "with the default Shadows on the viewport stays lit");
        assert!(document.drawn_frame().contact_shadows.visible, "the default shadows switch is on");

        let final_render = |document: &mut Document| {
            let frame = document.render_frame().expect("the final frame");
            let camera = frame.camera;
            let request = r#final::Request::new(32, 24, 1).expect("a tiny final request");
            let render_settings = r#final::Settings::new(request, 1.0).expect("a render setting").without_denoise();
            let progress = r#final::Progress::new(request.samples());
            let snapshots = r#final::Snapshots::new();
            let light_ids = r#final::LightIds::default();
            let pictures = r#final::run_cpu(
                r#final::Input {
                    frame: &frame,
                    camera,
                    revisions: r#final::Revisions::at(revision.get()),
                    light_ids: &light_ids,
                },
                &render_settings,
                &progress,
                &snapshots,
            )
            .expect("the CPU final render runs");
            let image = pictures.finished(&render_settings).expect("the finished image");
            let png = r#final::encode_png(&image, 1.0).expect("the image encodes");
            let mut metadata = r#final::RenderMetadata::from_settings(
                &render_settings,
                request.samples(),
                r#final::Format::Png8,
                &r#final::Look::new(),
            );
            metadata.scene_revision = revision.get();
            let with_metadata =
                r#final::encode_png_with_metadata(&image, 1.0, &r#final::Look::new(), &metadata).expect("metadata png");
            (png, with_metadata, metadata, document.render_stamp())
        };

        let before = final_render(&mut document);

        // Shadows off: the viewport spec gates shadows and AO while keeping the lit style, and the
        // fallback frame carries the switch; nothing else moves (X189).
        document.toggle_shadows();
        let off = document.view_specs(area, &regions, 1.0, strength, &[]);
        assert!(!off[0].flat(), "Shadows off keeps the lit shaded view (X189)");
        assert!(!off[0].shadows_enabled(), "while gating cast shadows and AO off");
        assert!(!document.drawn_frame().contact_shadows.visible, "the viewport frame carries the switch");
        assert_eq!(
            document.layout.active_style(),
            ui::display::ShadingStyle::ShadedWithEdges,
            "Shadows off keeps the chosen display style"
        );
        assert_eq!(document.session.project().revision(), revision, "Shadows off writes no document revision");
        assert_eq!(document.session.can_undo(), undo_before, "and no undo entry");
        assert_eq!(settings.to_json().expect("the workspace serialises"), workspace_before);
        // Force the final frame to rebuild with the flat viewport display fields, so the check is
        // not a cache identity: final soup and lighting must still read the same picture.
        document.forget_render_frame();
        let rebuilt = document.render_frame().expect("the final frame");
        assert!(!rebuilt.contact_shadows.visible, "the rebuilt frame carries the viewport fallback switch");
        let after_off = final_render(&mut document);
        assert_eq!(after_off, before, "Shadows off changes no final render byte or metadata");

        // The Simple style is also viewport-only, even with Shadows switched back on.
        document.toggle_shadows();
        document.layout.set_active_style(ui::display::ShadingStyle::Simple);
        let simple = document.view_specs(area, &regions, 1.0, strength, &[]);
        assert!(simple[0].flat(), "the Simple style is the flat viewport view with Shadows on");
        assert!(document.drawn_frame().contact_shadows.visible, "the Shadows switch is back on");
        assert_eq!(document.session.project().revision(), revision, "a style choice writes no revision");
        document.forget_render_frame();
        let rebuilt = document.render_frame().expect("the final frame");
        assert_eq!(rebuilt.shading, ui::display::ShadingStyle::Simple, "the final frame carries the style fallback");
        let after_simple = final_render(&mut document);
        assert_eq!(after_simple, before, "the Simple style changes no final render byte or metadata");
        assert_eq!(settings.to_json().expect("the workspace serialises"), workspace_before);
    }

    #[test]
    fn a_zoom_notch_is_fine_while_the_view_holds_the_scene_and_takes_the_gap_far_away() {
        // X120: the wheel scaled the distance by a fixed ratio, so the further the camera stood the
        // longer the way back. The step now takes a share of the gap to the scene's own frame.
        let base = (-(WHEEL_NOTCH_POINTS * ZOOM_PER_SCROLL_POINT)).exp();
        for visible in [1_000.0, 500.0, 250.0] {
            let factor = zoom_factor(WHEEL_NOTCH_POINTS, visible, 1_000.0);
            assert!((factor - base).abs() < 1.0e-12, "a view that holds the scene keeps the fine step: {visible}");
            let out = zoom_factor(-WHEEL_NOTCH_POINTS, visible, 1_000.0);
            assert!((out - 1.0 / base).abs() < 1.0e-12, "and the same step back out");
        }

        // A notch far away takes half of what is left of the gap: six notches close a gap of 5.6.
        let (fit, visible) = (3_125.0, 828_427.1);
        let mut notches = 0;
        let mut showed = visible;
        while showed > fit * 1.05 && notches < 20 {
            showed *= zoom_factor(WHEEL_NOTCH_POINTS, showed, fit);
            notches += 1;
        }
        assert_eq!(notches, 6, "the gap halves a notch, so 5.6 comes down to 5 % in six of them");
    }

    #[test]
    fn a_zoom_never_jumps_past_the_scene_and_ignores_hostile_input() {
        // The share is taken from the gap itself, so no wheel, however far it is flung, can zoom in
        // past the frame the scene fills — and no position the view is not in can move it (X120).
        let fit = 3_125.0;
        for points in [WHEEL_NOTCH_POINTS, 1_000.0, 100_000.0] {
            let zoomed = 828_427.1 * zoom_factor(points, 828_427.1, fit);
            assert!(zoomed >= fit * (1.0 - 1.0e-9), "a fling of {points} points lands on the frame, not past it");
        }
        assert!((zoom_factor(WHEEL_NOTCH_POINTS, 1_500.0, fit) - 1.0).abs() > 0.1, "a view off the frame moves");
        assert_eq!(zoom_factor(0.0, 1_000.0, fit), 1.0, "a wheel that moved nothing moves nothing");
        assert_eq!(zoom_factor(f64::NAN, 1_000.0, fit), 1.0);
        assert_eq!(zoom_factor(WHEEL_NOTCH_POINTS, 0.0, fit), 1.0, "a view with no height has no scale");
        assert_eq!(
            zoom_factor(WHEEL_NOTCH_POINTS, 1_000.0, f64::NAN),
            zoom_factor(WHEEL_NOTCH_POINTS, 1_000.0, 1_000.0)
        );
    }

    #[test]
    fn a_view_at_the_distance_cap_switches_and_keeps_its_frame() {
        // The widest frame a navigable view can hold: the visible height the distance cap allows.
        // The switch to perspective keeps exactly that frame, so a view wound out to the cap is not
        // a view that lost its frame (X120).
        let session = crate::scene_build::demo_session().expect("the sample scene");
        let settings = Settings::default();
        let shell = Shell::default();
        let mut document = Document::new(None, &settings, &shell, session, PreservedSections::new(), None)
            .expect("a headless document");

        document.toggle_view_projection();
        assert!(matches!(document.camera().projection(), Projection::Orthographic { .. }), "the view is orthographic");
        document.zoom_active_view(1.0e12);
        // The wheel writes the view and not the frame's snapshot of it, so the test reads the view.
        // An orthographic zoom scales the frame, not the eye, so the cap is the widest height the
        // farthest perspective distance could show (X146).
        let wide = document.layout.active_camera();
        let cap = 2.0 * scene::MAX_DISTANCE_MM * (scene::DEFAULT_FOV_Y * 0.5).tan();
        assert!(
            (wide.visible_height() - cap).abs() <= cap * 1.0e-9,
            "the view stands at the cap: {}",
            wide.visible_height()
        );
        let height = wide.visible_height();

        document.toggle_view_projection();

        let switched = document.camera();
        assert!(matches!(switched.projection(), Projection::Perspective { .. }), "the switch happened");
        assert!(
            ((switched.visible_height() - height) / height).abs() < 1.0e-9,
            "the frame at the target is the one the view had: {} against {height}",
            switched.visible_height()
        );
        assert_eq!(document.fit_sentence(), None, "the height could be shown, so nothing was refitted");
    }

    #[test]
    fn a_view_too_wide_for_perspective_is_fitted_rather_than_clamped() {
        // X120, the owner's report: switching a wide orthographic view to perspective clamped the
        // distance at the cap, so the camera stood a kilometre from a 2.2 m wardrobe and said
        // nothing. A height no supported distance can show now fits the view on the scene — a frame
        // both projections can show — and the bar says the view was refitted.
        let session = crate::scene_build::demo_session().expect("the sample scene");
        let revision = session.project().revision();
        let settings = Settings::default();
        let shell = Shell::default();
        let mut document = Document::new(None, &settings, &shell, session, PreservedSections::new(), None)
            .expect("a headless document");
        let active = document.layout.active();
        let wide = document.layout.active_camera().with_projection(Projection::Orthographic { height: 2_200_000.0 });
        document.layout.leaf_mut(active).expect("the active leaf").set_camera(wide);
        assert_eq!(document.fit_sentence(), None, "no view has moved on its own yet");

        document.toggle_view_projection();

        let drawn = document.camera();
        let fit = home_camera(document.scene_bounds()).expect("the scene fits a camera");
        assert!(matches!(drawn.projection(), Projection::Perspective { .. }), "the switch happened");
        assert!(
            ((drawn.visible_height() - fit.visible_height()) / fit.visible_height()).abs() < 1.0e-6,
            "the view shows the scene's own frame: {} against {}",
            drawn.visible_height(),
            fit.visible_height()
        );
        assert!(drawn.distance() < scene::MAX_DISTANCE_MM, "and stands inside the cap: {}", drawn.distance());
        assert_eq!(document.fit_sentence(), Some(Message::StatusRefitted), "the bar says the view was refitted");
        assert_eq!(document.session.project().revision(), revision, "a view is never an edit");
    }

    #[test]
    fn an_authored_camera_is_the_render_camera_and_does_not_replace_a_views_free_camera() {
        // U184: the scene's active camera is its render choice; a free view keeps its own camera and
        // a view that looks through an authored camera does so by its own mode.
        let mut fixture = fixture();
        let view = Camera::default();
        let mut layout = Layout::new(view, ui::display::OpeningView::Axonometric, ui::display::ShadingStyle::default());
        assert_eq!(layout.active_camera_mode(), CameraMode::Free);
        fixture.project.set_active_camera(Some(fixture.camera)).expect("activate the render camera");
        assert_eq!(
            layout.active_effective_camera(&fixture.project),
            layout.active_leaf().camera(),
            "a free view ignores the render camera"
        );

        layout.active_leaf_mut().set_camera_mode(CameraMode::Authored(fixture.camera));
        let authored = crate::scene_build::camera_by_id(&fixture.project, fixture.camera).expect("camera");
        assert_eq!(layout.active_effective_camera(&fixture.project), authored, "an authored mode looks through it");
        assert!(!layout.active_camera_mode().is_pinned(), "an authored look-through is not pinned");
        layout.active_leaf_mut().set_camera_mode(CameraMode::Pinned(fixture.camera));
        assert!(layout.active_camera_mode().is_pinned(), "a pinned view locks navigation");
    }

    #[test]
    fn no_preview_moves_no_camera_or_light() {
        let fixture = fixture();
        assert!(
            preview_nodes(&fixture.project, &[fixture.rig], None).is_empty(),
            "without a drag the document is the only truth"
        );
    }

    #[test]
    fn moving_a_container_previews_the_cameras_and_lights_inside_it() {
        let fixture = fixture();
        let delta = DVec3::new(10.0, -5.0, 2.0);
        let preview = Preview::Translation { drawables: &[], delta };
        let moved = preview_nodes(&fixture.project, &[fixture.rig], Some(preview));
        assert_eq!(moved.len(), 2, "the camera and the light both follow the rig");
        for (node, placement) in moved {
            let world = fixture.project.world_placement(node).expect("world placement");
            assert_eq!(placement.translation(), world.translation() + delta, "node {node:?} keeps the rig's shift");
            assert_eq!(placement.rotation(), world.rotation(), "a translation keeps the rotation");
        }
    }

    #[test]
    fn turning_a_container_turns_the_nested_icon_about_the_preview_pivot() {
        let fixture = fixture();
        let pivot = DVec3::new(100.0, 0.0, 0.0);
        let rotation = DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2);
        let preview = Preview::Rotation { drawables: &[], pivot, rotation };
        let moved = preview_nodes(&fixture.project, &[fixture.rig], Some(preview));
        assert_eq!(moved.len(), 2);
        for (node, placement) in moved {
            let world = fixture.project.world_placement(node).expect("world placement");
            let expected = pivot + rotation * (world.translation() - pivot);
            assert!(
                (placement.translation() - expected).length() < 1.0e-9,
                "node {node:?} turns about the preview pivot"
            );
            assert!(
                placement.rotation().dot(rotation * world.rotation()).abs() > 1.0 - 1.0e-9,
                "the world turn is pre-multiplied onto the stored rotation"
            );
        }
    }

    #[test]
    fn a_selected_camera_is_previewed_without_a_container() {
        let fixture = fixture();
        let delta = DVec3::new(0.0, 0.0, -7.0);
        let preview = Preview::Translation { drawables: &[], delta };
        let moved = preview_nodes(&fixture.project, &[fixture.camera], Some(preview));
        assert_eq!(moved.len(), 1);
        assert_eq!(moved[0].0, fixture.camera, "only the selected camera moves");
        let world = fixture.project.world_placement(fixture.camera).expect("world placement");
        assert_eq!(moved[0].1.translation(), world.translation() + delta);
    }

    #[test]
    fn a_preview_of_a_node_without_icons_lists_nothing() {
        let fixture = fixture();
        let preview = Preview::Translation { drawables: &[], delta: DVec3::X };
        assert!(
            preview_nodes(&fixture.project, &[Id::new(2).expect("id")], Some(preview)).is_empty(),
            "the shelf carries neither a camera nor a light"
        );
    }

    #[test]
    fn is_under_any_walks_up_to_the_moved_ancestor() {
        let fixture = fixture();
        assert!(is_under_any(&fixture.project, fixture.camera, &[fixture.rig]));
        assert!(is_under_any(&fixture.project, fixture.rig, &[fixture.rig]));
        assert!(is_under_any(&fixture.project, Id::new(4).expect("id"), &[Id::new(3).expect("id")]));
        assert!(!is_under_any(&fixture.project, Id::new(2).expect("id"), &[Id::new(3).expect("id")]));
        assert!(!is_under_any(&fixture.project, fixture.camera, &[fixture.light]));
    }

    #[test]
    fn the_projection_button_follows_the_camera_the_active_view_draws_with() {
        let mut fixture = fixture();
        let view = Camera::default();
        let mut layout = Layout::new(view, ui::display::OpeningView::Axonometric, ui::display::ShadingStyle::default());
        assert_eq!(
            projection_button(layout.active_effective_camera(&fixture.project).projection()).0,
            icons::view::PERSPECTIVE,
            "a free view draws its own perspective view"
        );
        fixture.project.set_active_camera(Some(fixture.camera)).expect("activate the camera");
        fixture
            .project
            .set_camera_projection(
                fixture.camera,
                CameraProjection::Orthographic { height: Length::from_millimetres(500).expect("height") },
            )
            .expect("set the projection");
        assert_eq!(
            projection_button(layout.active_effective_camera(&fixture.project).projection()).0,
            icons::view::PERSPECTIVE,
            "the render camera is not the view's camera"
        );

        layout.active_leaf_mut().set_camera_mode(CameraMode::Authored(fixture.camera));
        let drawn = layout.active_effective_camera(&fixture.project);
        assert!(matches!(drawn.projection(), Projection::Orthographic { .. }));
        assert_eq!(
            projection_button(drawn.projection()).0,
            icons::view::ORTHOGRAPHIC,
            "a view looking through the authored orthographic camera draws its mode"
        );
    }

    fn outline_viewport() -> egui::Rect {
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(800.0, 600.0))
    }

    fn selection_chain(points: Vec<DVec3>) -> Polyline {
        Polyline::new(Id::new(7).expect("id"), Arc::from(points), DMat4::IDENTITY, scene::SELECTION_LINE_COLOR)
    }

    #[test]
    fn selection_outline_projects_every_stored_point_at_the_stored_transform() {
        let camera = Camera::default();
        let viewport = outline_viewport();
        let points = vec![DVec3::new(-100.0, 0.0, 0.0), DVec3::ZERO, DVec3::new(100.0, 0.0, 0.0)];
        let outlines = selection_outline(camera, viewport, &[selection_chain(points.clone())]);
        assert_eq!(outlines.len(), 1, "an open chain is one outline");
        assert_eq!(outlines[0].len(), 3, "every stored point is projected, including the last");
        assert!(outlines[0].iter().all(|point| viewport.contains(*point)));

        let mut moved = selection_chain(points);
        moved.world_transform = DMat4::from_translation(DVec3::new(0.0, 0.0, 200.0));
        let moved_outlines = selection_outline(camera, viewport, &[moved]);
        assert_ne!(moved_outlines[0], outlines[0], "the outline reads the chain's world transform");
    }

    #[test]
    fn selection_outline_cuts_a_chain_where_it_falls_behind_the_camera() {
        let camera = Camera::default();
        let behind = camera.eye() - camera.forward() * 100.0;
        let points = vec![
            DVec3::new(-100.0, 0.0, 0.0),
            DVec3::ZERO,
            behind,
            DVec3::new(0.0, 100.0, 0.0),
            DVec3::new(100.0, 100.0, 0.0),
        ];
        let outlines = selection_outline(camera, outline_viewport(), &[selection_chain(points)]);
        assert_eq!(outlines.len(), 2, "the segment through the viewer is dropped");
        assert_eq!(outlines[0].len(), 2);
        assert_eq!(outlines[1].len(), 2);
    }

    fn selected_outline(mesh: MeshData, form_edges: Vec<u32>, transform: DMat4) -> SelectedEdges {
        let mesh = Arc::new(mesh);
        let form_edges: Arc<[u32]> = form_edges.into();
        let edges: Arc<[OutlineEdge]> = outline_topology(&mesh, &form_edges).into();
        SelectedEdges { mesh, form_edges, edges, world_transform: transform, color: scene::SELECTION_LINE_COLOR }
    }

    fn selected_square(transform: DMat4) -> SelectedEdges {
        selected_outline(
            MeshData {
                positions: vec![[-50.0, -50.0, 0.0], [50.0, -50.0, 0.0], [50.0, 50.0, 0.0], [-50.0, 50.0, 0.0]],
                normals: vec![[0.0, 0.0, 1.0]; 4],
                indices: vec![0, 1, 2, 0, 2, 3],
            },
            vec![0, 1, 1, 2, 2, 3, 3, 0],
            transform,
        )
    }

    fn cube_mesh() -> MeshData {
        let side = 50.0;
        MeshData {
            positions: vec![
                [-side, -side, -side],
                [side, -side, -side],
                [side, side, -side],
                [-side, side, -side],
                [-side, -side, side],
                [side, -side, side],
                [side, side, side],
                [-side, side, side],
            ],
            normals: vec![[0.0, 0.0, 1.0]; 8],
            indices: vec![
                4, 5, 6, 4, 6, 7, // +Z
                1, 0, 3, 1, 3, 2, // -Z
                1, 2, 6, 1, 6, 5, // +X
                0, 4, 7, 0, 7, 3, // -X
                3, 7, 6, 3, 6, 2, // +Y
                0, 1, 5, 0, 5, 4, // -Y
            ],
        }
    }

    #[test]
    fn selection_edges_project_the_silhouette_at_the_drawable_s_place() {
        // X168: a picked drawable is outlined by its silhouette, not by every form edge. A flat
        // boundary square shows its four boundary edges wherever the uploaded frame put it.
        let camera = Camera::default();
        let viewport = outline_viewport();
        let still = selected_square(DMat4::IDENTITY);
        let outlines = selection_edges_outline(camera, viewport, std::slice::from_ref(&still));
        assert_eq!(outlines.len(), 4, "a square has four boundary edges");
        assert!(outlines.iter().all(|edge| edge.len() == 2 && edge.iter().all(|p| viewport.contains(*p))));

        let moved = selected_square(DMat4::from_translation(DVec3::new(0.0, 40.0, 0.0)));
        let moved_outlines = selection_edges_outline(camera, viewport, std::slice::from_ref(&moved));
        assert_ne!(moved_outlines, outlines, "the outline reads the drawable's world transform");
    }

    #[test]
    fn a_selected_box_outlines_its_silhouette_and_not_all_twelve_edges() {
        let mesh = cube_mesh();
        let form_edges = mesh::mesh_edges(&mesh);
        assert_eq!(form_edges.len(), 24, "a cube has twelve form edges");
        let picked = selected_outline(cube_mesh(), form_edges, DMat4::IDENTITY);
        let viewport = outline_viewport();

        let outlines = selection_edges_outline(Camera::default(), viewport, std::slice::from_ref(&picked));
        assert_eq!(outlines.len(), 6, "a box seen at an angle has six contour edges, not twelve");
        assert!(outlines.iter().all(|edge| edge.len() == 2 && edge.iter().all(|p| viewport.contains(*p))));

        // Straight on, the outer face's four edges outline the box; an edge-on view of the sides
        // must not add any of the edges behind the front face.
        let camera = Camera::default().with_projection(Projection::Orthographic { height: 500.0 }).looked_from(
            DVec3::new(0.0, 0.0, 1000.0),
            DVec3::X,
            DVec3::Y,
            -DVec3::Z,
        );
        let outlines = selection_edges_outline(camera, viewport, std::slice::from_ref(&picked));
        assert_eq!(outlines.len(), 4, "a box viewed along its axis has four silhouette edges");
    }

    #[test]
    fn a_silhouette_edge_behind_the_camera_is_dropped_not_drawn_through_it() {
        let camera = Camera::default();
        let viewport = outline_viewport();
        let behind = camera.eye() - camera.forward() * 100.0;
        let mesh = MeshData {
            positions: vec![
                [-50.0, -50.0, 0.0],
                [behind.x as f32, behind.y as f32, behind.z as f32],
                [50.0, -50.0, 0.0],
            ],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            indices: vec![0, 1, 2],
        };
        let picked = selected_outline(mesh, vec![0, 1, 1, 2, 2, 0, 0, 99], DMat4::IDENTITY);
        let outlines = selection_edges_outline(camera, viewport, std::slice::from_ref(&picked));
        assert_eq!(outlines.len(), 1, "an edge with an endpoint behind the camera is dropped");
        assert_eq!(outlines[0].len(), 2);

        // A hostile transform or an edge naming no vertex is skipped, never a panic.
        let mut broken = selected_square(DMat4::IDENTITY);
        broken.world_transform = DMat4::from_translation(DVec3::new(f64::INFINITY, 0.0, 0.0));
        assert!(selection_edges_outline(camera, viewport, &[broken]).is_empty());
        let empty = selected_outline(
            MeshData { positions: vec![], normals: vec![], indices: vec![] },
            vec![0, 1, 0, 99],
            DMat4::IDENTITY,
        );
        assert!(selection_edges_outline(camera, viewport, &[empty]).is_empty());
    }

    /// A drag that started somewhere else and then met a lock is refused at the commit, with the
    /// node named, so no dispatch path can move a locked node.
    #[test]
    fn a_locked_node_refuses_a_gizmo_commit() {
        let project = sample_project();
        let shelf = Id::new(2).expect("shelf id");
        let mut editor = Editor::new();
        let placement = Placement::IDENTITY;
        let commit = PlacementCommit {
            changes: vec![gizmo_math::PlacementChange { node: shelf, placement }],
            measured: true,
            contact: None,
        };

        assert_eq!(locked_change(&project, &commit, &editor), None, "an unlocked node moves");
        editor.set_locked(shelf, true);
        assert_eq!(locked_change(&project, &commit, &editor), Some("Shelf"), "the refusal names the node");
    }

    #[test]
    fn a_locked_primary_selection_refuses_a_destructive_palette_command() {
        let project = sample_project();
        let shelf = Id::new(2).expect("shelf id");
        let mut editor = Editor::new();
        let delete = engine::node_cmds::NODE_DELETE_ID;

        assert_eq!(locked_command_refusal(&editor, &project, delete, text::Lang::En), None, "nothing is selected");
        editor.select_node(Some(shelf));
        assert_eq!(locked_command_refusal(&editor, &project, delete, text::Lang::En), None, "an unlocked node deletes");
        editor.set_locked(shelf, true);
        let refusal = locked_command_refusal(&editor, &project, delete, text::Lang::En).expect("a locked node refuses");
        assert!(refusal.contains("Shelf") && refusal.contains("locked"), "the sentence names it: {refusal}");
        assert_eq!(
            locked_command_refusal(&editor, &project, engine::node_cmds::NODE_RENAME_ID, text::Lang::En),
            None,
            "a command that removes nothing runs on a locked node"
        );

        editor.set_locked(shelf, false);
        assert_eq!(
            locked_command_refusal(&editor, &project, delete, text::Lang::En),
            None,
            "unlocking lets it through"
        );

        // A command that takes the whole selection refuses when any member is locked, the way the
        // tree's own guard does: a batch removal and a group are the two.
        let drawer = Id::new(3).expect("drawer id");
        editor.select_nodes(vec![shelf, drawer]);
        editor.set_locked(drawer, true);
        for id in [engine::node_cmds::NODE_DELETE_MANY_ID, engine::node_cmds::NODE_GROUP_ID] {
            let refusal = locked_command_refusal(&editor, &project, id, text::Lang::En)
                .unwrap_or_else(|| panic!("`{id}` must refuse a batch with a locked member"));
            assert!(refusal.contains("Drawer"), "the sentence names the locked row: {refusal}");
        }
        editor.set_locked(drawer, false);
        assert_eq!(
            locked_command_refusal(&editor, &project, engine::node_cmds::NODE_DELETE_MANY_ID, text::Lang::En),
            None,
            "an unlocked batch runs"
        );
    }

    #[test]
    fn the_delete_key_removes_one_node_at_once_and_asks_before_a_batch() {
        // ADR 0112: undo covers one row, so the key deletes it without a question; a batch is
        // removed in one step and asks first.
        let project = sample_project();
        let shelf = Id::new(2).expect("shelf id");
        let drawer = Id::new(3).expect("drawer id");
        let mut editor = Editor::new();

        assert_eq!(delete_request(&editor, &project, Lang::En), DeleteRequest::Nothing, "nothing is selected");
        editor.select_node(Some(shelf));
        assert_eq!(
            delete_request(&editor, &project, Lang::En),
            DeleteRequest::Remove(vec![shelf]),
            "one unlocked node goes without a question"
        );
        editor.select_nodes(vec![shelf, drawer]);
        assert_eq!(
            delete_request(&editor, &project, Lang::En),
            DeleteRequest::Ask(vec![shelf, drawer]),
            "a batch is the window's question"
        );
    }

    #[test]
    fn a_locked_node_refuses_the_whole_delete_gesture() {
        let project = sample_project();
        let shelf = Id::new(2).expect("shelf id");
        let mut editor = Editor::new();
        editor.select_node(Some(shelf));
        editor.set_locked(shelf, true);

        let request = delete_request(&editor, &project, Lang::En);
        let DeleteRequest::Refused(sentence) = request else {
            panic!("a locked node must refuse the gesture, got {request:?}");
        };
        assert!(sentence.contains("Shelf") && sentence.contains("locked"), "the sentence names it: {sentence}");
    }

    #[test]
    fn two_views_keep_their_cameras_when_another_scene_camera_is_activated() {
        let mut project = sample_project();
        let root = project.root().id();
        let first =
            project.add_camera(root, "First", Placement::IDENTITY, CameraProjection::DEFAULT).expect("first camera");
        let second =
            project.add_camera(root, "Second", Placement::IDENTITY, CameraProjection::DEFAULT).expect("second camera");
        let third =
            project.add_camera(root, "Third", Placement::IDENTITY, CameraProjection::DEFAULT).expect("third camera");
        project.set_active_camera(Some(first)).expect("render camera");
        let session = engine::Session::with_directory(project, testkit::sample_catalog());
        let settings = Settings::default();
        let shell = Shell::default();
        let mut document =
            Document::new(None, &settings, &shell, session, PreservedSections::new(), None).expect("a document");
        document.set_layout(LayoutKind::TwoColumns);
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let ids: Vec<LeafId> = document.layout.regions(area).into_iter().map(|(leaf, _)| leaf).collect();
        let left = ids[0];
        let right = ids[1];
        document.layout.leaf_mut(left).expect("left leaf").set_camera_mode(CameraMode::Authored(second));
        document.layout.leaf_mut(right).expect("right leaf").set_camera_mode(CameraMode::Pinned(third));
        let project = document.session.project();
        let left_before = document.layout.leaf(left).expect("left").effective_camera(project);
        let right_before = document.layout.leaf(right).expect("right").effective_camera(project);

        // Tick another scene camera as the render camera: it changes no view's camera.
        let params = serde_json::to_value(engine::SceneActiveCameraSet { camera: Some(third) }).expect("params");
        document.session.dispatch(engine::scene_cmds::SCENE_ACTIVE_CAMERA_SET_ID, &params).expect("activate third");
        let project = document.session.project();
        assert_eq!(project.active_camera(), Some(third), "the document render camera moved");
        assert_eq!(document.layout.leaf(left).expect("left").effective_camera(project), left_before);
        assert_eq!(document.layout.leaf(right).expect("right").effective_camera(project), right_before);
        assert_eq!(document.layout.leaf(left).expect("left").camera_mode(), CameraMode::Authored(second));
        assert_eq!(document.layout.leaf(right).expect("right").camera_mode(), CameraMode::Pinned(third));

        // Leaving or choosing a view camera is view state and moves no document revision.
        let revision = document.session.project().revision();
        document.apply_view_camera_request(ViewCameraRequest::Free);
        assert_eq!(document.session.project().revision(), revision, "leaving a view camera writes nothing");
        assert!(document.layout.active_leaf().camera_mode().is_free());
        document.apply_view_camera_request(ViewCameraRequest::LookFrom { camera: first, pinned: true });
        assert_eq!(document.session.project().revision(), revision, "choosing a view camera writes nothing");
        assert_eq!(document.layout.active_camera_mode(), CameraMode::Pinned(first));
    }

    #[test]
    fn a_viewport_cutaway_uses_the_active_views_eye_while_the_render_uses_the_active_camera() {
        use model::{PanelNominalSize, PropertyValue, SYSTEM_CUTAWAY};
        let mut project = sample_project();
        let root = project.root().id();
        let wall_at = Placement::new(DVec3::new(0.0, 500.0, 0.0), DQuat::from_xyzw(-0.5, -0.5, -0.5, 0.5))
            .expect("a wall placement");
        let wall_size = PanelNominalSize::new(millimetres(600), millimetres(400)).expect("a wall size");
        let wall = project.add_panel(root, "Wall", wall_size, None, millimetres(18), wall_at).expect("a wall");
        project.set_property(wall, SYSTEM_CUTAWAY, PropertyValue::bool(true)).expect("a saved cutaway wall");
        let inside = project
            .add_camera(
                root,
                "Inside",
                Placement::new(DVec3::new(300.0, 200.0, 300.0), DQuat::IDENTITY).expect("inside"),
                CameraProjection::DEFAULT,
            )
            .expect("camera");
        let outside = project
            .add_camera(
                root,
                "Outside",
                Placement::new(DVec3::new(300.0, 900.0, 300.0), DQuat::IDENTITY).expect("outside"),
                CameraProjection::DEFAULT,
            )
            .expect("outside camera");
        project.set_active_camera(Some(outside)).expect("the render camera is outside");
        let session = engine::Session::with_directory(project, testkit::sample_catalog());
        let settings = Settings::default();
        let shell = Shell::default();
        let mut document =
            Document::new(None, &settings, &shell, session, PreservedSections::new(), None).expect("a document");
        let inside_camera =
            crate::scene_build::camera_by_id(document.session.project(), inside).expect("inside camera");
        let outside_camera =
            crate::scene_build::camera_by_id(document.session.project(), outside).expect("outside camera");
        let active = document.layout.active();
        document.layout.leaf_mut(active).expect("active").set_camera(inside_camera);
        document.refresh().expect("the viewport reevaluates for its eye");
        assert!(
            document.frame().drawables().iter().any(|drawable| drawable.id == wall),
            "a free view inside the room keeps the cutaway wall in its frame"
        );

        // The final render keeps the document's active camera and cuts the wall from that eye.
        let scene = evaluate(&mut document.cache, &mut document.kernel, &document.session, &ViewFlags::default(), None)
            .expect("the render frame");
        assert!(
            !scene.frame.drawables().iter().any(|drawable| drawable.id == wall),
            "the active render camera outside the room cuts the wall"
        );

        document.layout.leaf_mut(active).expect("active").set_camera(outside_camera);
        document.refresh().expect("the viewport reevaluates for the outside eye");
        assert!(
            !document.frame().drawables().iter().any(|drawable| drawable.id == wall),
            "a free view outside also cuts the wall"
        );
    }

    #[test]
    fn the_scene_file_keeps_only_the_active_camera_and_no_view_state() {
        let mut project = sample_project();
        let root = project.root().id();
        let camera =
            project.add_camera(root, "Camera", Placement::IDENTITY, CameraProjection::DEFAULT).expect("camera");
        project.set_active_camera(Some(camera)).expect("active camera");
        let value = serde_json::to_value(&project).expect("JSON");
        let text = value.to_string();
        assert!(value.get("active_camera").is_some());
        assert!(!text.contains("camera_mode") && !text.contains("view_camera"), "no per-view state is saved");
        let bytes = project::SceneFile::new(project).to_bytes().expect("scene bytes");
        let loaded = project::SceneFile::parse(&bytes).expect("reads").into_document();
        assert_eq!(loaded.active_camera(), Some(camera), "only the active render camera survives");
    }

    #[test]
    fn the_corner_picker_changes_only_the_active_leaf_and_a_standard_view_keeps_the_revision() {
        let mut project = sample_project();
        let root = project.root().id();
        let first =
            project.add_camera(root, "First", Placement::IDENTITY, CameraProjection::DEFAULT).expect("first camera");
        let second =
            project.add_camera(root, "Second", Placement::IDENTITY, CameraProjection::DEFAULT).expect("second camera");
        let outside =
            project.add_camera(root, "Outside", Placement::IDENTITY, CameraProjection::DEFAULT).expect("render camera");
        project.set_active_camera(Some(outside)).expect("render camera");
        let session = engine::Session::with_directory(project, testkit::sample_catalog());
        let settings = Settings::default();
        let shell = Shell::default();
        let mut document =
            Document::new(None, &settings, &shell, session, PreservedSections::new(), None).expect("a document");
        document.set_layout(LayoutKind::TwoColumns);
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let ids: Vec<LeafId> = document.layout.regions(area).into_iter().map(|(leaf, _)| leaf).collect();
        let left = ids[0];
        let right = ids[1];
        document.layout.leaf_mut(left).expect("left").set_camera_mode(CameraMode::Authored(first));
        document.layout.leaf_mut(right).expect("right").set_camera_mode(CameraMode::Pinned(second));
        let right_before = document.layout.leaf(right).expect("right").effective_camera(document.session.project());
        let right_mode = document.layout.leaf(right).expect("right").camera_mode();

        // The active leaf is the left one: picking another camera changes only it.
        assert_eq!(document.layout.active_camera_mode(), CameraMode::Authored(first));
        document.apply_view_camera_request(ViewCameraRequest::LookFrom { camera: second, pinned: true });
        assert_eq!(document.layout.leaf(left).expect("left").camera_mode(), CameraMode::Pinned(second));
        assert_eq!(
            document.layout.leaf(right).expect("right").effective_camera(document.session.project()),
            right_before
        );
        assert_eq!(document.layout.leaf(right).expect("right").camera_mode(), right_mode);

        // The two split leaves keep independent camera selections.
        document.layout.set_active(right);
        assert_eq!(document.layout.active_camera_mode(), CameraMode::Pinned(second));
        document.layout.leaf_mut(left).expect("left").set_camera_mode(CameraMode::Free);
        document.layout.leaf_mut(right).expect("right").set_camera_mode(CameraMode::Authored(first));
        document.layout.set_active(left);
        assert_eq!(document.layout.active_camera_mode(), CameraMode::Free);
        document.layout.set_active(right);
        assert_eq!(document.layout.active_camera_mode(), CameraMode::Authored(first));
        document.layout.set_active(left);
        document.layout.leaf_mut(left).expect("left").set_camera_mode(CameraMode::Pinned(second));

        // A standard view from the picker snaps the active leaf to Free orthographic framing with no
        // document revision, leaving the other leaf alone.
        let revision = document.session.project().revision();
        let before = document.layout.leaf(left).expect("left").effective_camera(document.session.project());
        document.apply_standard_view(ui::display::OpeningView::Top);
        let after = document.layout.leaf(left).expect("left").effective_camera(document.session.project());
        assert!(document.layout.active_camera_mode().is_free(), "a standard view leaves the authored mode");
        assert_eq!(document.layout.preset(left), Some(ui::display::OpeningView::Top));
        assert!(matches!(after.projection(), Projection::Orthographic { .. }), "a standard view is orthographic");
        assert!((after.eye().z - before.eye().z).abs() > 1.0, "the framing snapped to the top view");
        assert_eq!(document.session.project().revision(), revision, "a standard view writes no document field");
        assert_eq!(
            document.layout.leaf(right).expect("right").effective_camera(document.session.project()),
            right_before
        );
    }

    /// A document with one camera above the origin looking down `-Z` at a 100 mm cube.
    fn focus_fixture() -> (Document, Id, Id) {
        let mut project = sample_project();
        let root = project.root().id();
        let cube_mesh = testkit::cube_mesh(testkit::millimetres(100));
        let cube = project.add_object(root, "Cube", Placement::IDENTITY, Geometry::mesh(cube_mesh)).expect("cube");
        let placement =
            Placement::new(DVec3::new(0.0, 0.0, 1_000.0), DQuat::IDENTITY).expect("camera above the origin");
        let camera = project.add_camera(root, "Camera", placement, CameraProjection::DEFAULT).expect("camera");
        let lens = model::CameraLens::new(testkit::millimetres(45), testkit::millimetres(1_200)).expect("a lens");
        project.set_camera_lens(camera, lens).expect("lens set");
        let session = engine::Session::with_directory(project, testkit::sample_catalog());
        let settings = Settings::default();
        let shell = Shell::default();
        let mut document =
            Document::new(None, &settings, &shell, session, PreservedSections::new(), None).expect("a document");
        document.apply_view_camera_request(ViewCameraRequest::LookFrom { camera, pinned: false });
        document.refresh().expect("the frame builds");
        (document, camera, cube)
    }

    #[test]
    fn the_look_through_focus_target_ignores_selection_while_the_free_view_keeps_it() {
        let (mut document, camera, cube) = focus_fixture();
        assert!(document.editor.selected_nodes().is_empty(), "the fixture starts with no selection");
        let look_through = focus_gizmo::FocusTarget { camera, look_through: true };
        assert_eq!(document.focus_target(Some(camera)), Some(look_through), "look-through needs no selection");
        assert!(document.focus_marker_visible(Some(look_through)), "and its marker is visible");
        document.editor.select_nodes(vec![cube]);
        assert_eq!(
            document.focus_target(Some(camera)),
            Some(look_through),
            "selecting another node keeps the looked-through camera's marker"
        );
        assert!(document.focus_marker_visible(Some(look_through)));
        assert_eq!(document.focus_target(None), None, "a free view with another node selected has no marker");
        assert!(!document.focus_marker_visible(None));
        document.editor.select_nodes(Vec::new());
        assert_eq!(document.focus_target(None), None, "a free view with no selection has no marker");
        document.editor.select_nodes(vec![camera]);
        let free = focus_gizmo::FocusTarget { camera, look_through: false };
        assert_eq!(document.focus_target(None), Some(free), "a free view keeps the selected camera marker");
        assert!(document.focus_marker_visible(Some(free)));
        document.editor.select_nodes(vec![cube]);
        assert_eq!(document.focus_target(None), None, "selecting another node hides the free-view marker");
    }

    #[test]
    fn autofocus_finds_the_nearest_surface_and_writes_one_undo_entry() {
        let (mut document, camera, _) = focus_fixture();
        let before = document.session.project().revision();
        document.auto_focus(camera, Lang::En).expect("the cube is on the aim ray");
        let lens = document.session.project().camera(camera).expect("camera").lens();
        assert_eq!(lens.focus(), testkit::millimetres(950), "the eye at z=1000 m meets the cube face at z=50 m");
        assert_eq!(lens.aperture(), testkit::millimetres(45), "auto-focus keeps the aperture");
        assert_eq!(lens.sensor_height(), testkit::millimetres(24), "and the film height");
        assert_eq!(document.session.project().revision().get(), before.get() + 1, "one command, one revision");
        document.session.undo().expect("undo the auto-focus");
        assert_eq!(
            document.session.project().camera(camera).expect("camera").lens().focus(),
            testkit::millimetres(1_200),
            "undo restores the previous focus"
        );

        // A ray that meets nothing answers a sentence and writes nothing.
        let aim = serde_json::to_value(engine::CameraAimSet {
            camera,
            target: [Length::ZERO, Length::ZERO, testkit::millimetres(2_000)],
        })
        .expect("aim parameters");
        document.session.dispatch(engine::scene_cmds::CAMERA_AIM_SET_ID, &aim).expect("aim away");
        document.refresh().expect("the frame follows the camera");
        let revision = document.session.project().revision();
        let error = document.auto_focus(camera, Lang::En).expect_err("nothing lies along -Z below the cube");
        assert!(error.contains("surface"), "the refusal names the missing surface: {error}");
        assert_eq!(document.session.project().revision(), revision, "a miss writes nothing");
    }

    #[test]
    fn manual_pick_sets_focus_from_the_surface_depth_under_the_pointer() {
        let (mut document, camera, _) = focus_fixture();
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let centre = area.center();
        // The cube face is at z=50, 950 mm along the camera's forward axis, at the centre and off it.
        let written = document.pick_focus_in_view(camera, area, centre, Lang::En).expect("the pick succeeds");
        assert!(written, "the centre ray meets the cube");
        assert_eq!(
            document.session.project().camera(camera).expect("camera").lens().focus(),
            testkit::millimetres(950)
        );
        // Off-axis through the same face: the focus plane is perpendicular to the aim axis, so the
        // depth stays 950 mm even though the ray is longer.
        let off_centre = centre + egui::vec2(20.0, -10.0);
        document.write_camera_focus(camera, testkit::millimetres(1_200), None, Lang::En).expect("reset focus");
        let written = document.pick_focus_in_view(camera, area, off_centre, Lang::En).expect("the pick succeeds");
        assert!(written, "an off-axis ray through the cube still lands on it");
        assert_eq!(
            document.session.project().camera(camera).expect("camera").lens().focus(),
            testkit::millimetres(950)
        );
        // A corner misses the cube: no write, and the pick can stay armed for another click.
        let revision = document.session.project().revision();
        let missed = document
            .pick_focus_in_view(camera, area, egui::pos2(area.left() + 5.0, area.top() + 5.0), Lang::En)
            .expect("a miss is not a command error");
        assert!(!missed, "empty space does not move the focus");
        assert_eq!(document.session.project().revision(), revision, "a miss writes nothing");
    }

    #[test]
    fn a_camera_aim_and_focus_drag_is_one_scope_and_one_undo_entry() {
        let (mut document, camera, _) = focus_fixture();
        let before_revision = document.session.project().revision();
        let before = document.session.project().world_placement(camera).expect("the camera world placement");
        let scope = document.session.edit_scope();
        let target = [testkit::millimetres(20), testkit::millimetres(10), testkit::millimetres(950)];
        document.write_camera_aim(camera, target, Some(scope)).expect("the aim writes");
        document
            .write_camera_focus(camera, testkit::millimetres(950), Some(scope), Lang::En)
            .expect("the focus writes");
        document.session.end_edit();
        let after = document.session.project().world_placement(camera).expect("the aimed placement");
        assert_eq!(after.translation(), before.translation(), "aiming keeps the eye fixed");
        let forward = |p: model::Placement| p.transform_vector(-geom::DVec3::Z);
        assert!(forward(after).dot(forward(before)) < 0.999, "the drag turned the camera");
        assert_eq!(
            document.session.project().camera(camera).expect("camera").lens().focus(),
            testkit::millimetres(950)
        );
        assert!(document.session.project().revision().get() > before_revision.get(), "the scope wrote commands");
        document.session.undo().expect("one undo returns the whole drag");
        assert_eq!(
            document.session.project().camera(camera).expect("camera").lens().focus(),
            testkit::millimetres(1_200),
            "the whole drag is one undo entry"
        );
        let restored = document.session.project().world_placement(camera).expect("the restored placement");
        assert!(forward(restored).dot(forward(before)) > 1.0 - 1.0e-9, "and restores the aim");
    }

    #[test]
    fn a_material_pick_assigns_panel_and_object_and_refuses_other_kinds_without_writing() {
        let material_id = materials::MaterialId::new(1).expect("a material id");
        let base = materials::Base::matte([0.5, 0.4, 0.3]).expect("a matte base");
        let oak = materials::Material::of_base(material_id, "Oak", base).expect("a record");
        let catalogue = materials::Library::new([oak]).expect("one record");
        let library = materials::Catalog::from(catalogue);
        let mut project = sample_project();
        let root = project.root().id();
        let panel = Id::new(2).expect("the sample shelf");
        let cube = project
            .add_object(
                root,
                "Cube",
                Placement::IDENTITY,
                Geometry::mesh(testkit::cube_mesh(testkit::millimetres(100))),
            )
            .expect("a cube object");
        let instance = project
            .add_instance(root, "Hinge", model::ItemId::new(2, 7).expect("a catalogue item"), Placement::IDENTITY, None)
            .expect("an instance");
        let drawer = Id::new(3).expect("the sample drawer container");
        let session = engine::Session::with_directory(project, testkit::sample_catalog()).with_materials(library);
        let settings = Settings::default();
        let shell = Shell::default();
        let mut document =
            Document::new(None, &settings, &shell, session, PreservedSections::new(), None).expect("a document");

        let outcome = document.assign_material_to_pick(Some(panel), material_id, Lang::En);
        assert_eq!(outcome, crate::MaterialPickOutcome::Assigned { node: panel, material: material_id });
        let reference = model::MaterialRef::new(1).expect("a material reference");
        assert_eq!(
            document.session.project().panel(panel).expect("panel").render_material(),
            Some(reference),
            "the panel wears the selected material"
        );
        assert_eq!(document.editor.selected_node(), Some(panel), "the assigned node is selected");

        let outcome = document.assign_material_to_pick(Some(cube), material_id, Lang::En);
        assert_eq!(outcome, crate::MaterialPickOutcome::Assigned { node: cube, material: material_id });
        assert_eq!(
            document.session.project().object(cube).expect("object").render_material(),
            Some(reference),
            "a mesh object wears the material too"
        );

        // Refusals write nothing and explain what was clicked.
        let revision = document.session.project().revision();
        let container = document.assign_material_to_pick(Some(drawer), material_id, Lang::En);
        assert!(
            matches!(&container, crate::MaterialPickOutcome::Refused(s) if s.contains("panel or object")),
            "{container:?}"
        );
        let instance_outcome = document.assign_material_to_pick(Some(instance), material_id, Lang::En);
        assert!(
            matches!(&instance_outcome, crate::MaterialPickOutcome::Refused(s) if s.contains("instance") || s.contains("model")),
            "{instance_outcome:?}"
        );
        let miss = document.assign_material_to_pick(None, material_id, Lang::En);
        assert!(matches!(&miss, crate::MaterialPickOutcome::Refused(s) if s.contains("viewport")), "{miss:?}");
        let missing = document.assign_material_to_pick(
            Some(panel),
            materials::MaterialId::new(99).expect("an absent id"),
            Lang::En,
        );
        assert!(matches!(&missing, crate::MaterialPickOutcome::Refused(s) if s.contains("library")), "{missing:?}");
        assert_eq!(document.session.project().revision(), revision, "a refused pick writes nothing");

        // One undo restores the last successful assignment.
        document.session.undo().expect("undo the object assignment");
        assert_eq!(document.session.project().object(cube).expect("object").render_material(), None);
    }
}

#[cfg(test)]
mod import_tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use testkit::millimetres;
    use units::Length;

    const CABINET: &str = "../crates/import/tests/fixtures/k3/214.k3";

    /// A headless document over the sample catalogue, which carries the program's plain boards.
    fn document() -> Document {
        let session = crate::scene_build::demo_session().expect("the sample scene");
        let settings = Settings::default();
        let shell = Shell::default();
        Document::new(None, &settings, &shell, session, PreservedSections::new(), None).expect("a headless document")
    }

    /// How many cutouts the document's panels carry.
    fn cutouts(project: &model::Project) -> usize {
        panels(project)
            .iter()
            .flat_map(|panel| panel.machining())
            .filter(|machining| machining.params().kind() == model::MachiningKind::Cutout)
            .count()
    }

    /// Every panel of a document, in tree order.
    fn panels(project: &model::Project) -> Vec<&model::Panel> {
        fn walk<'a>(nodes: &'a [model::Node], into: &mut Vec<&'a model::Panel>) {
            for node in nodes {
                match node {
                    model::Node::Container(container) => walk(container.children(), into),
                    model::Node::Panel(panel) => into.push(panel),
                    _ => {}
                }
            }
        }
        let mut found = Vec::new();
        walk(project.root().children(), &mut found);
        found
    }

    /// The document's classes, in tree order: a container's and a panel's own.
    fn count_classes(project: &model::Project) -> Vec<ClassCode> {
        fn walk(project: &model::Project, nodes: &[model::Node], into: &mut Vec<ClassCode>) {
            for node in nodes {
                match node {
                    model::Node::Container(container) => {
                        into.push(container.class());
                        walk(project, container.children(), into);
                    }
                    model::Node::Panel(panel) => {
                        into.push(project.class(panel.id()).unwrap_or(ClassCode::UNCLASSIFIED));
                    }
                    _ => {}
                }
            }
        }
        let mut classes = Vec::new();
        walk(project, project.root().children(), &mut classes);
        classes.into_iter().filter(|class| !class.is_unclassified()).collect()
    }

    /// One micrometre length, for a figure a test states in whole numbers.
    fn length(micrometres: i64) -> Length {
        Length::from_micrometres(micrometres)
    }

    #[test]
    fn an_import_runs_a_batch_a_frame_and_the_bar_counts_it() {
        // A whole kitchen is thousands of commands, so the import is stepped: the file is read and
        // planned once, the nodes land a batch a frame in one edit scope, and the bar counts them
        // while the window keeps drawing (K12).
        let mut document = document();
        const ROOM: &str = "../crates/import/tests/fixtures/k3/1.k3";
        document.start_import(std::path::Path::new(ROOM)).expect("the room starts");
        let (made, total) = document.import_progress().expect("a job in flight");
        assert_eq!(made, 0, "no node before the first batch");
        assert!(total > super::IMPORT_BATCH, "the room takes more than one batch");
        document.import_step().expect("the first batch");
        let (made, seen) = document.import_progress().expect("still running");
        assert_eq!(made, super::IMPORT_BATCH.min(total), "one batch of nodes");
        assert_eq!(seen, total);
        while document.import_running() {
            document.import_step().expect("the rest");
        }
        assert_eq!(document.import_progress(), None, "the job is spent");
        let landed = document.import_sentence().map(|landed| landed.text(Lang::En)).unwrap_or_default();
        assert!(landed.contains(&total.to_string()), "the bar says what the import made: {landed}");
    }

    #[test]
    fn an_imported_node_with_no_source_name_takes_a_name_from_its_geometry() {
        // U182: the shell no longer names an unnamed node `Part N` or `Group N`; it names the node
        // from what its geometry is (here the room's guide lines become profiles), while a node the
        // file names keeps the file's own name.
        let mut document = document();
        document
            .import_project(std::path::Path::new("../crates/import/tests/fixtures/k3/1.k3"))
            .expect("the room imports");
        let project = document.session.project();
        let names: Vec<String> = project
            .node_entries()
            .iter()
            .filter_map(|entry| project.node(entry.id))
            .map(|node| node.name().to_owned())
            .collect();
        assert!(
            names.iter().all(|name| {
                let numbered = |prefix: &str| {
                    name.strip_prefix(prefix)
                        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|ch| ch.is_ascii_digit()))
                };
                !numbered("Part ") && !numbered("Group ")
            }),
            "no `Part N` or `Group N` placeholder remains: {names:?}"
        );
        assert!(
            names.iter().any(|name| name.starts_with("Profile ") && name.ends_with(" mm")),
            "the unnamed guide path takes a profile name with its length: {names:?}"
        );
        assert!(
            names.iter().any(|name| name.chars().any(|ch| ch.is_alphabetic() && !ch.is_ascii())),
            "a node the file names keeps its own name: {names:?}"
        );
    }

    #[test]
    fn a_false_k3_name_lands_as_an_alias_beside_the_geometry_name() {
        // I8: the cabinet fixture `misnamed.k3` carries a group called `81_1` and a shelf called
        // `Стол`. The import names each from its geometry and records the file's own word as the
        // `source.name` property, so the node card and the scene data keep it beside the identity.
        const MISNAMED: &str = "../crates/import/tests/fixtures/k3/misnamed.k3";
        let mut document = document();
        document.import_project(std::path::Path::new(MISNAMED)).expect("the misnamed cabinet imports");
        let project = document.session.project();
        let alias = |id: model::Id, wanted: &str| {
            project.properties(id).and_then(|properties| properties.get(model::SOURCE_NAME))
                == Some(&model::PropertyValue::text(wanted))
        };
        let group = project
            .node_entries()
            .iter()
            .filter_map(|entry| project.node(entry.id))
            .find(|node| alias(node.id(), "81_1"))
            .expect("the group keeps 81_1 beside its name");
        assert_eq!(group.name(), "Group · 5 panels, 8 guides", "the group is named by what it holds");
        let panel = panels(project)
            .into_iter()
            .find(|panel| alias(panel.id(), "Стол"))
            .expect("the panel keeps Стол beside its name");
        assert_eq!(panel.name(), "Panel 263.2 × 269.2 × 16 mm", "the panel is named by its geometry");
        let truthful = panels(project)
            .into_iter()
            .find(|panel| panel.name() == "Стойка")
            .expect("the trimmed upright name is unchanged");
        assert!(
            project.properties(truthful.id()).and_then(|properties| properties.get(model::SOURCE_NAME)).is_none(),
            "a truthful name carries no alias"
        );
        // One undo takes the import back out, the aliases written inside its scope included.
        document.session.undo().expect("undo the import");
        assert!(
            !document.session.project().node_entries().iter().any(|entry| {
                document
                    .session
                    .project()
                    .properties(entry.id)
                    .and_then(|properties| properties.get(model::SOURCE_NAME))
                    .is_some()
            }),
            "undo removes the aliases with the nodes"
        );
    }

    #[test]
    fn an_import_selects_the_top_of_what_it_made_and_not_every_part() {
        // K18: a kitchen is thousands of nodes, and a selection of thousands makes every frame read
        // the whole document — the card, the gizmos, the ribbon and the tree each ask per member —
        // which put the window at one frame a second after `72.k3` landed (745 ms a frame against
        // 5 ms with nothing selected). The person is looking at the product the import made, so the
        // product is what is selected.
        let mut document = document();
        document.import_project(std::path::Path::new(CABINET)).expect("the cabinet imports");
        let selected = document.editor.selected_nodes().to_vec();
        assert_eq!(selected.len(), 1, "the product alone, not the 131 nodes the import made: {selected:?}");
        let project = document.session.project();
        let node = project.node(selected[0]).expect("the selected node is in the document");
        assert!(node.name().ends_with("214"), "the file names the product: {}", node.name());
        assert!(
            project.container(selected[0]).is_some_and(|container| container.is_product()),
            "and it is the product, not a part of it"
        );
    }

    #[test]
    fn the_cabinet_boards_arrive_with_the_bands_the_file_glued_to_them() {
        // K11: the file places each band as a part of the board's own solid, and the strip's own box
        // names the end it covers - the shelf carries four, an upright three, the top and bottom one,
        // and the door and back none. The file's banding material goes through the workshop's map to
        // a catalogue record, and the band stands outside the panel's own size because the panel is
        // the blank the file draws.
        let mut document = document();
        let before: Vec<model::Id> = panels(document.session.project()).iter().map(|panel| panel.id()).collect();
        document.k3_banding.insert(7230, testkit::sample_edge_material_id());
        document.import_project(std::path::Path::new(CABINET)).expect("the cabinet imports");
        let project = document.session.project();
        let all: Vec<&model::Panel> =
            panels(project).into_iter().filter(|panel| !before.contains(&panel.id())).collect();
        let mut bands: Vec<Vec<u32>> = all
            .iter()
            .map(|panel| {
                let mut edges: Vec<u32> = panel.edge_banding().iter().map(|band| band.edge().get()).collect();
                edges.sort_unstable();
                edges
            })
            .collect();
        bands.sort();
        assert_eq!(
            bands,
            vec![vec![], vec![], vec![1, 2, 3, 4], vec![2, 3, 4], vec![2, 3, 4], vec![3], vec![3]],
            "the shelf's four ends, the uprights' three, the top and bottom one, the door and back none"
        );
        let shelf = all.iter().find(|panel| panel.edge_banding().len() == 4).expect("the shelf");
        let thickness = shelf.last_known_thickness();
        let geometry = shelf.geometry(thickness).expect("the shelf's geometry");
        assert_eq!(geometry.core_length(), length(263_200), "the blank the file drew");
        // K21: the file's 0.4 mm strip is what the band wears, not the 2 mm catalogue record the map
        // happens to name — the record is used only when it carries exactly the file's numbers.
        let temporary = catalog::temporary_banding_id(length(400), length(16_000)).expect("a temporary band");
        let record = document.session.catalogue().banding(temporary).expect("the temporary band resolves");
        assert!(record.temporary, "and is named as temporary");
        let both = length(record.thickness.micrometres().saturating_mul(2));
        assert_eq!(both, length(800), "the file's 0.4 mm band on each long edge");
        assert_eq!(
            geometry.overall_length(),
            length(263_200).checked_add(both).expect("the banded size"),
            "and the part the two long bands bring it to"
        );
        assert_eq!(
            shelf.edge_banding().first().map(|band| band.material()),
            Some(temporary),
            "the file's numbers in a temporary record, not the mapped catalogue record's guess"
        );
    }

    #[test]
    fn the_file_own_element_list_is_kept_with_the_imported_product() {
        // K11: the scene keeps the names and sizes it was built from, so a part traces back to the
        // file that named it. The order is the file's, a size it does not state is an empty field.
        let mut document = document();
        document.import_project(std::path::Path::new(CABINET)).expect("the cabinet imports");
        let project = document.session.project();
        let product = project.root().children().iter().find(|node| node.name().ends_with("214")).expect("the product");
        let Some(model::PropertyValue::Text { value }) =
            project.properties(product.id()).and_then(|properties| properties.get(model::K3_ELEMENTS))
        else {
            panic!("the element list is text on the product");
        };
        let lines: Vec<&str> = value.lines().collect();
        assert_eq!(lines.len(), 74, "every element of the file's list, in its own order");
        assert_eq!(lines.first().copied(), Some("Полотно панели;263.2;269.2;16"), "the first blank");
        assert!(lines.contains(&"Полка;264;270;16"), "the part the bands bring it to");
        assert!(
            lines.last().is_some_and(|line| line.ends_with(";;;")),
            "an element the file never sized keeps its name and three empty fields"
        );
    }

    #[test]
    fn an_element_list_line_names_the_element_and_its_three_sizes() {
        let named = import::k3::Element { name: "Полка".to_owned(), size: Some([264.0, 270.0, 16.0]) };
        let bare = import::k3::Element { name: "Петля".to_owned(), size: None };
        let text = Document::element_list(&[named, bare]);
        assert_eq!(text, "Полка;264;270;16\nПетля;;;\n");
    }

    #[test]
    fn an_unmapped_band_keeps_the_size_the_file_states() {
        // K21: without the workshop's K3-to-catalogue map the file's own strip still sizes the band,
        // so every banded end lands with a temporary record of 0.4 x 16 mm rather than a substituted
        // catalogue band.
        let mut document = document();
        let before: Vec<model::Id> = panels(document.session.project()).iter().map(|panel| panel.id()).collect();
        document.import_project(std::path::Path::new(CABINET)).expect("the cabinet imports");
        let mut landed: Vec<&model::Panel> =
            panels(document.session.project()).into_iter().filter(|panel| !before.contains(&panel.id())).collect();
        assert_eq!(landed.len(), 7, "every board is there");
        landed.retain(|panel| !panel.edge_banding().is_empty());
        assert_eq!(landed.len(), 5, "the five banded boards kept their bands");
        let temporary = catalog::temporary_banding_id(length(400), length(16_000)).expect("a temporary band");
        let catalogue = document.session.catalogue();
        let record = catalogue.banding(temporary).expect("the temporary band resolves");
        assert!(record.temporary);
        assert_eq!((record.thickness, record.width), (length(400), length(16_000)));
        for panel in &landed {
            for band in panel.edge_banding() {
                assert_eq!(band.material(), temporary, "the file's own band size");
            }
        }
    }

    #[test]
    fn a_band_the_file_does_not_size_takes_the_nearest_catalogue_record() {
        // K21: a band whose file states no size keeps K11's rule — the narrowest record wide enough
        // for the board — and the sentence K11 wrote names the number it used.
        let document = document();
        let bare = import::k3::Band { edge: model::RectEdge::Top, thickness: Length::ZERO, width: Length::ZERO };
        let picked = document.band_record(None, length(16_000), &bare, "test").expect("a nearest record");
        let record = document.session.catalogue().banding(picked).expect("the catalogue's band");
        assert!(!record.temporary, "the fallback picks a catalogue record");
        assert!(record.width >= length(16_000), "wide enough for the board");
    }

    /// Every object of one subtree, in tree order.
    fn objects_of<'a>(nodes: &'a [model::Node], into: &mut Vec<&'a model::Object>) {
        for node in nodes {
            match node {
                model::Node::Container(container) => objects_of(container.children(), into),
                model::Node::Object(object) => into.push(object),
                _ => {}
            }
        }
    }

    #[test]
    fn a_k3_profile_plinth_lands_as_a_furniture_profile_with_its_section_and_guide() {
        // I9: 72.k3's two plinths are linear members of profile material (LongMatType 2): a 616 mm
        // and a 2 700 mm plastic profile, each a 16 x 100 mm section straight along its length. They
        // import as the document's own furniture profile, classed 20.02, with no body baked.
        let path = "../local/k3/72.k3";
        if !std::path::Path::new(path).is_file() {
            return;
        }
        let mut document = document();
        let before = document.session.project().root().children().len();
        document.import_project(std::path::Path::new(path)).expect("the 7.4 kitchen imports");
        let project = document.session.project();
        let mut objects = Vec::new();
        objects_of(project.root().children(), &mut objects);
        let mut profiles: Vec<(i64, i64, i64, ClassCode)> = Vec::new();
        for object in objects {
            let Some(member) = object.geometry().as_profile() else { continue };
            let (lo, hi) = member.section().bounds_micrometres();
            let class = project.class(object.id()).unwrap_or(ClassCode::UNCLASSIFIED);
            let length = match member.guide() {
                model::ProfileGuide::Straight { length } => length.micrometres(),
                other => panic!("a straight plinth guide: {other:?}"),
            };
            profiles.push((length, hi[0] - lo[0], hi[1] - lo[1], class));
        }
        profiles.sort_unstable();
        let plinth = ClassCode::from_code(200_200).expect("20.02 plinth");
        assert_eq!(
            profiles,
            vec![(616_000, 16_000, 100_000, plinth), (2_700_000, 16_000, 100_000, plinth)],
            "the two profile plinths keep the file's length and section and take the plinth class"
        );
        document.session.undo().expect("one undo takes the kitchen back out");
        assert_eq!(document.session.project().root().children().len(), before);
    }

    #[test]
    fn a_k3_part_that_is_a_box_lands_as_a_box_a_maker_can_type() {
        // K15, ADR 0270: a part whose class the table cannot name, and whose own surface is a box,
        // arrives as the constructive body a drawn box is — three sides the contour edit writes and a
        // height the pull writes — so a plinth is typed instead of being a triangle soup. A part that
        // is no shape this build makes stays the mesh the file drew. The wardrobe's six 1 x 1 x 2 047
        // strips are its boxes, and its other 618 parts are surfaces.
        const WARDROBE: &str = "../crates/import/tests/fixtures/k3/80_7.k3";
        let mut document = document();
        let before = document.session.project().root().children().len();
        document.import_project(std::path::Path::new(WARDROBE)).expect("the wardrobe imports");
        let project = document.session.project();
        assert_eq!(project.root().children().len(), before + 1, "the file lands as one product");
        let mut landed = Vec::new();
        objects_of(project.root().children(), &mut landed);
        let mut boxes: Vec<model::Id> = Vec::new();
        let mut meshes = 0;
        for object in &landed {
            match object.geometry() {
                model::Geometry::Constructive(body) => {
                    let (min, max) = body.path().bounds_micrometres();
                    let height = body.height().map(|value| value.micrometres()).unwrap_or_default();
                    assert_eq!(
                        [(max[0] - min[0]), (max[1] - min[1]), height],
                        [2_047_000, 1_000, 1_000],
                        "the box is the three sides the file's own surface states"
                    );
                    boxes.push(object.id());
                }
                model::Geometry::Mesh(_) => meshes += 1,
                _ => {}
            }
        }
        assert_eq!(boxes.len(), 12, "the wardrobe's two strips in six placements");
        assert_eq!(meshes, 182, "the parts that are no shape this build makes stay meshes");
        for id in &boxes {
            assert!(
                project.class(*id).is_none_or(ClassCode::is_unclassified),
                "a shape a maker can type is no class the file stated (K9)"
            );
        }

        // The sides are the document's own numbers, so the card resizes the box rather than the mesh:
        // the contour edit replaces the ring and the pull writes the height, both on a live body.
        let board = boxes.first().copied().expect("a box");
        let path = model::Path::rectangle(
            [Length::from_micrometres(-1_023_500), Length::from_micrometres(-500)],
            [Length::from_micrometres(1_023_500), Length::from_micrometres(500)],
        )
        .expect("a rectangle");
        let params = engine::ObjectContourReplace { object: board, path };
        let params = serde_json::to_value(params).expect("the parameters serialise");
        assert!(
            engine::CommandRegistry::new()
                .get(engine::OBJECT_CONTOUR_REPLACE_ID)
                .is_some_and(|spec| spec.enabled(&document.session, &params)),
            "the box's sides are editable"
        );
        document.session.dispatch(engine::OBJECT_CONTOUR_REPLACE_ID, &params).expect("the ring is replaced");
        let params = engine::ObjectExtrudeHeightSet { object: board, height: Length::from_micrometres(12_000) };
        let params = serde_json::to_value(params).expect("the parameters serialise");
        document.session.dispatch(engine::OBJECT_EXTRUDE_HEIGHT_SET_ID, &params).expect("the height is written");
        let project = document.session.project();
        let body =
            project.object(board).and_then(|object| object.geometry().as_constructive()).expect("still the box it was");
        let (min, max) = body.path().bounds_micrometres();
        assert_eq!([(max[0] - min[0]), (max[1] - min[1])], [2_047_000, 1_000], "the ring the card wrote");
        assert_eq!(body.height().map(|value| value.micrometres()), Some(12_000), "the height the card wrote");

        // One undo entry takes the whole import back out, and the two edits are entries of their own.
        document.session.undo().expect("undo the height");
        document.session.undo().expect("undo the ring");
        assert!(document.session.can_undo(), "the import is one step");
        document.session.undo().expect("undo the import");
        assert_eq!(document.session.project().root().children().len(), before);
    }

    #[test]
    fn a_k3_project_lands_as_one_product_whose_boards_are_panels() {
        // K9: the whole project is one product whose frame is its carcass, the groups the file nests
        // are components under it, its seven boards are panels cut from the program's own plain
        // boards, and the whole import is one undo entry.
        let mut document = document();
        let before = document.session.project().root().children().len();
        let before_panels = panels(document.session.project()).len();
        let created = document.import_project(std::path::Path::new(CABINET)).expect("the cabinet imports");
        assert_eq!(created, 115, "the product, its groups, 7 panels, 20 bodies, 14 drillings and 18 guides");
        let landed = document.import_sentence().map(|landed| landed.text(Lang::En)).unwrap_or_default();
        assert!(landed.contains("115"), "the bar says what the import made: {landed}");

        let project = document.session.project();
        let product = project
            .root()
            .children()
            .iter()
            .find(|node| node.name().ends_with("214"))
            .expect("the product is the file's own name");
        let model::Node::Container(product_node) = product else { panic!("the product is a container") };
        assert!(product_node.is_product(), "the top node is the product");
        assert_eq!(
            product_node.class(),
            ClassCode::from_code(100_100).expect("cabinet"),
            "a chipboard carcass names it"
        );
        let envelope = product_node.envelope().expect("a product reserves a frame");
        assert_eq!(
            (envelope.x().micrometres(), envelope.y().micrometres(), envelope.z().micrometres()),
            (300_000, 298_000, 720_000),
            "the frame is the carcass, and the door stands outside it"
        );
        assert_eq!(product_node.children().len(), 7, "the project's own top group holds seven nodes");

        // The seven boards are panels, each named by the file's element list, sized as its own blank
        // and cut from the program's plain board of that thickness. The sample scene the project was
        // imported into has panels of its own, so only the created ones are read here.
        let all = panels(project);
        let boards = &all[before_panels..];
        assert_eq!(boards.len(), 7, "the cabinet is seven boards and no other panel");
        let mut names: Vec<&str> = boards.iter().map(|panel| panel.name()).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            vec!["Дно", "Задняя стенка", "Крышка", "Полка", "Стойка", "Стойка", "фсГл"],
            "the element list names every part, the door by its own short word"
        );
        for panel in boards {
            let thickness = panel.last_known_thickness().micrometres();
            assert!(
                thickness == 3_000 || thickness == 16_000,
                "{} is a board of the thickness its blank states: {thickness}",
                panel.name()
            );
            assert_eq!(panel.material(), None, "{} is authored by its thickness, not by a record", panel.name());
            let size = panel.nominal_size();
            let (low, high) = project.bounds_local(panel.id()).expect("a panel has a box");
            assert_eq!((low.x, low.y, low.z), (0.0, 0.0, 0.0), "a panel's own zero is its base corner");
            assert_eq!(
                (high.x, high.y, high.z),
                (
                    size.length().millimetres_f64(),
                    size.width().millimetres_f64(),
                    panel.last_known_thickness().millimetres_f64()
                ),
                "the board is the size its blank states, with the thickness along its own z"
            );
        }
        // K3's hinge cup is a blind bore and is not drilled through: no board carries machining.
        assert!(
            boards.iter().all(|panel| panel.machining().is_empty()),
            "the file's one bore stops inside the door, so nothing is cut through a board"
        );

        // The boards state their position in the file, and the position is their class: two uprights,
        // the shelf with the top and the bottom, and the two backs.
        let classes = count_classes(project);
        let class = |code: u32| ClassCode::from_code(code).expect("a class code");
        assert_eq!(classes.iter().filter(|held| **held == class(101_000)).count(), 2, "the uprights");
        assert_eq!(classes.iter().filter(|held| **held == class(101_100)).count(), 3, "the horizontal boards");
        assert_eq!(classes.iter().filter(|held| **held == class(101_200)).count(), 2, "the backs");
        assert_eq!(classes.iter().filter(|held| **held == class(100_100)).count(), 1, "the product alone");

        // A scene written and read again keeps the cabinet: the panels and the plain boards they
        // are cut from are the document's own data, so nothing is re-imported and nothing is lost.
        let bytes = project::SceneFile::new(project.clone()).to_bytes().expect("the cabinet is written");
        let reopened = project::SceneFile::parse(&bytes).expect("the saved scene reads").into_document();
        let again = panels(&reopened);
        assert_eq!(again.len(), all.len(), "the saved scene reads back with every panel it held");
        let reopened_names: Vec<&str> = again.iter().map(|panel| panel.name()).collect();
        for name in &names {
            assert!(reopened_names.contains(name), "{name} reads back as a panel");
        }
        for panel in &again[before_panels..] {
            assert_eq!(panel.material(), None, "{} stays authored by its thickness", panel.name());
            assert!(panel.last_known_thickness().is_positive(), "{} keeps its own number", panel.name());
        }

        // One undo entry takes the whole cabinet back out.
        assert!(document.session.can_undo(), "the import is one step");
        document.session.undo().expect("undo the import");
        assert_eq!(
            document.session.project().root().children().len(),
            before,
            "one undo takes the whole cabinet back out and leaves the scene it was imported into"
        );
        assert!(
            !document.session.project().root().children().iter().any(|node| node.name().ends_with("214")),
            "nothing of the cabinet is left"
        );
    }

    #[test]
    fn a_basis_scene_lands_as_a_block_of_a_board_and_a_fitting_in_one_undo_entry() {
        // A Basis document is the closest thing to this scene: a tree of blocks, a board whose outline
        // is a ring with a hole, and an instance of a two-material fitting (I3). The fixture is the
        // synthetic scene `testkit::basis` writes, because a paid library sample is not checked in.
        let mut document = document();
        let before = document.session.project().root().children().len();
        document
            .start_import_bytes(std::path::Path::new("Шкаф.b3d"), testkit::basis::scene())
            .expect("the scene starts");
        while document.import_running() {
            document.import_step().expect("a batch of the scene");
        }
        let project = document.session.project();

        let blocks: Vec<&model::Container> = project
            .root()
            .children()
            .iter()
            .filter_map(|node| match node {
                model::Node::Container(container) => Some(container),
                _ => None,
            })
            .collect();
        assert_eq!(blocks.len(), before + 1, "the block of the scene is one container");
        let block = blocks.last().expect("the block the import made");
        assert_eq!(block.name(), testkit::basis::BLOCK_NAME);

        let boards: Vec<&model::Panel> = panels(project);
        let board =
            boards.iter().find(|panel| panel.name() == testkit::basis::BOARD_NAME).expect("the board lands as a panel");
        assert_eq!(
            board.last_known_thickness(),
            Length::from_millimetres_f64(testkit::basis::BOARD_THICKNESS).expect("18 mm"),
            "the file's own thickness wins over the record's"
        );
        let size = board.nominal_size();
        assert_eq!(size.length(), Length::from_millimetres_f64(testkit::basis::BOARD_SIZE[0]).expect("528 mm"));
        assert_eq!(size.width(), Length::from_millimetres_f64(testkit::basis::BOARD_SIZE[1]).expect("546 mm"));
        // The ring the file drew inside the outline is a hole through the board, and the channel
        // the file cut into its face is a blind cutout of the band it sweeps: two cutouts, each with
        // its own depth, plus the slot in the board's first end (I6).
        let cutouts: Vec<&model::Cutout> = board.machining().iter().filter_map(|entry| entry.cutout()).collect();
        assert_eq!(cutouts.len(), 2, "the hole and the channel");
        assert_eq!(
            cutouts.iter().filter(|cutout| matches!(cutout.depth(), model::CutoutDepth::Through)).count(),
            1,
            "the hole goes through"
        );
        let (channel_from, channel_width, channel_depth) = testkit::basis::BOARD_CHANNEL;
        let (band, depth) = cutouts
            .iter()
            .find_map(|cutout| match (cutout.shape(), cutout.depth()) {
                (model::CutoutShape::Contour(ring), model::CutoutDepth::Blind { depth }) => Some((ring, depth)),
                _ => None,
            })
            .expect("the channel is a blind contour cutout");
        assert_eq!(depth, Length::from_millimetres_f64(channel_depth).expect("7 mm"));
        let (low, high) = band.bounds_micrometres();
        assert_eq!(
            (low, high),
            (
                [Length::from_millimetres_f64(channel_from).expect("75 mm").micrometres(), Length::ZERO.micrometres()],
                [
                    Length::from_millimetres_f64(channel_from + channel_width).expect("79 mm").micrometres(),
                    Length::from_millimetres_f64(testkit::basis::BOARD_SIZE[1]).expect("546 mm").micrometres()
                ]
            ),
            "the channel runs the board's height, 75 mm in from its left end"
        );
        // The slot the file cut into the board's first end is our `Groove`, on that end's segment,
        // with the file's own width, depth and offset (I6).
        let (groove_width, groove_depth, groove_offset) = testkit::basis::BOARD_GROOVE;
        let [groove] = board.machining().iter().filter(|entry| entry.groove().is_some()).collect::<Vec<_>>()[..] else {
            panic!("one slot");
        };
        let numbers = groove.groove().expect("a groove");
        assert_eq!(numbers.width(), Length::from_millimetres_f64(groove_width).expect("4 mm"));
        assert_eq!(numbers.depth(), Length::from_millimetres_f64(groove_depth).expect("8 mm"));
        assert_eq!(numbers.offset(), Length::from_millimetres_f64(groove_offset).expect("7 mm"));
        assert_eq!(
            groove.anchor(),
            model::MachiningAnchor::edge(model::EdgeRef::Rect { edge: model::RectEdge::Bottom.id() }),
            "and it opens at the end the file ran it along"
        );
        // The board is a plain rectangle, so it is born as the nominal panel and its bands sit on its
        // four ends — not on ring segments of a shape it does not have (the ruling of 2026-12-13).
        assert!(!board.is_contour(), "a rectangle arrives as a standard panel");

        // The scene's other board has one rounded corner, and a treatment of the nominal rectangle is
        // what it is: the panel arrives with the radius as a number the card edits, and its four ends
        // are the rectangle's (the ruling of 2026-12-13).
        let rounded = boards
            .iter()
            .find(|panel| panel.name() == testkit::basis::BOARD_WITH_RADIUS_NAME)
            .expect("the rounded board arrives");
        match rounded.outline() {
            model::PanelOutline::Rect { corner_features, edge_bows } => {
                assert!(edge_bows.is_empty());
                assert_eq!(
                    corner_features.first().map(|feature| feature.feature()),
                    Some(model::CornerFeatureKind::Radius {
                        radius: Length::from_millimetres_f64(testkit::basis::BOARD_WITH_RADIUS).expect("40 mm")
                    }),
                    "the radius the file drew"
                );
            }
            model::PanelOutline::Contour { .. } => panic!("a rounded corner is not a shape of its own"),
        }
        assert!(board.ring_banding().is_empty(), "and has no ring to band");
        let ends: Vec<u32> = board.edge_banding().iter().map(|band| band.edge().get()).collect();
        assert_eq!(ends, vec![1, 2, 3, 4], "one band per end of the board");
        // The band whose `Width` the file leaves out — the first of the four — takes the board's
        // thickness, which is a strip wide enough to cover it (K11).
        let band = board.edge_banding().iter().find(|band| band.edge().get() == 1).expect("the first end is banded");
        assert!(
            band.last_known_width() >= Length::from_millimetres_f64(testkit::basis::BOARD_THICKNESS).expect("18 mm"),
            "the width the file leaves out is the board's own"
        );
        // The outline owns the panel's zero corner and the placement moved onto it, so the board's
        // own corner is where the file drew it: the block's place plus the corner of the ring, which
        // in the file's own Y-up frame is `(28, 14, 30)` and becomes `(-28, 30, 14)` here — the
        // maker's left stays their left, up stays up and the front stays the front (ADR 0283).
        let placed = project.world_placement(board.id()).expect("the board is placed");
        let corner = testkit::basis::BOARD_CORNER;
        let file_frame = (
            testkit::basis::BLOCK_AT[0] + corner[0],
            testkit::basis::BLOCK_AT[1] + corner[1],
            testkit::basis::BLOCK_AT[2],
        );
        let at = placed.translation();
        let want = (-file_frame.0, file_frame.2, file_frame.1);
        let tolerance = 1.0e-6;
        assert!(
            (at.x - want.0).abs() < tolerance && (at.y - want.1).abs() < tolerance && (at.z - want.2).abs() < tolerance,
            "the board is turned once: it stands at ({}, {}, {}) and not at {want:?}",
            at.x,
            at.y,
            at.z
        );

        let objects: Vec<&model::Object> = project
            .container(block.id())
            .into_iter()
            .flat_map(|container| container.children().iter())
            .filter_map(|node| match node {
                model::Node::Object(object) => Some(object),
                _ => None,
            })
            .collect();
        assert_eq!(objects.len(), 2, "the fitting's two materials are two bodies");
        for (object, material) in objects.iter().zip(testkit::basis::PART_MATERIALS) {
            assert!(object.name().starts_with(testkit::basis::FITTING_NAME), "{}", object.name());
            assert!(object.name().contains(material.split('\r').next().unwrap_or_default()));
            assert_eq!(object.geometry().as_mesh().map(|mesh| mesh.faces().len()), Some(1), "one triangle per part");
        }

        // The fitting's two holes and the scene's drill body are three drilling lines and never a
        // body: a hole is a ray, and the board it drills derives its own hole from it (I4).
        let lines: Vec<&model::DrillingSegment> = project
            .container(block.id())
            .into_iter()
            .flat_map(|container| container.children().iter())
            .filter_map(|node| match node {
                model::Node::Drilling(segment) => Some(segment),
                _ => None,
            })
            .collect();
        assert_eq!(lines.len(), 3, "two component holes and one drill body");
        assert!(lines.iter().all(|line| line.drilled()), "the file states a drilling, so the panels derive it");
        let body = lines
            .iter()
            .find(|line| line.name() == testkit::basis::DRILL_BODY_NAME)
            .expect("the drill body keeps its own name");
        let far = body.far().expect("a drill body is the main bore");
        assert_eq!(far.diameter(), Length::from_millimetres_f64(testkit::basis::DRILL_BODY.0 * 2.0).expect("15 mm"));
        // The line's own frame is the body's `Trans` placed in the block, turned once with the scene's
        // root: the file's `(40, 50, 60)` over the block's `(10, 20, 30)` becomes `(-50, 90, 70)` and
        // the local `+Z` points up.
        let placed = project.world_placement(body.id()).expect("the line is placed");
        let at = placed.translation();
        let axis = placed.transform_vector(geom::DVec3::Z);
        let want = (
            -(testkit::basis::BLOCK_AT[0] + testkit::basis::DRILL_BODY_AT[0]),
            testkit::basis::BLOCK_AT[2] + testkit::basis::DRILL_BODY_AT[2],
            testkit::basis::BLOCK_AT[1] + testkit::basis::DRILL_BODY_AT[1],
        );
        assert!(
            (at.x - want.0).abs() < 1.0e-6 && (at.y - want.1).abs() < 1.0e-6 && (at.z - want.2).abs() < 1.0e-6,
            "the drill body stands at ({}, {}, {}) and not at {want:?}",
            at.x,
            at.y,
            at.z
        );
        assert!((axis.y - 1.0).abs() < 1.0e-9, "the file's `+Z` is the document's up: {axis:?}");
        // A hole of the fitting carries the diameter the file states, halved into a radius there.
        let hole = lines
            .iter()
            .find(|line| line.far().is_some_and(|bore| bore.diameter().micrometres() == 7_000))
            .expect("the 3.5 mm hole is a 7 mm bore");
        assert_eq!(hole.name(), testkit::basis::FITTING_NAME, "a hole keeps the component's name");

        // One undo entry takes the whole scene back out, and the document it landed in stays.
        assert!(document.session.can_undo(), "the import is one step");
        document.session.undo().expect("undo the import");
        assert_eq!(
            document.session.project().root().children().len(),
            before,
            "one undo takes the block, its board and its fitting back out"
        );
    }

    #[test]
    fn a_basis_hardware_document_of_two_models_lands_as_one_group() {
        // The owner's ruling of 2026-12-14: a library file that holds several models arrives as one
        // group in the tree, so an import does not leave a row of orphan siblings at the root. The
        // fixture is `testkit::basis::hardware_pair`, two profiles and the article `Держатель`.
        let mut document = document();
        let before = document.session.project().root().children().len();
        document
            .start_import_bytes(std::path::Path::new("Держатель.f3d"), testkit::basis::hardware_pair())
            .expect("the hardware document starts");
        while document.import_running() {
            document.import_step().expect("a batch of the document");
        }
        let project = document.session.project();
        let children = project.root().children();
        assert_eq!(children.len(), before + 1, "the file is one node in the tree");
        let group = children.last().expect("the group is the last node");
        assert_eq!(group.name(), "Держатель", "the group is named after the document's own article");
        let models = group.children().expect("the group holds the models");
        assert_eq!(models.len(), 2, "one node per model the file holds");
        assert_eq!(models[0].name(), "Плечо");
        assert_eq!(models[1].name(), "Чашка");
        for model in models {
            let node = model.as_object().expect("a model is an object");
            assert!(node.geometry().as_constructive().is_some(), "each model is the body the file states");
        }

        // One undo entry takes the group and both models back out.
        assert!(document.session.can_undo(), "the import is one step");
        document.session.undo().expect("undo the import");
        assert_eq!(document.session.project().root().children().len(), before);
    }

    #[test]
    fn a_basis_hardware_body_lands_as_one_solid_with_the_step_the_file_froze() {
        // A `.f3d` states its fitting as a constructive tree — an extrusion per profile and a boolean
        // step per operation — and the import makes one body of it: the profile, its holes, and the
        // cutter the file already froze (I5). The fixture is `testkit::basis::hardware`.
        let mut document = document();
        let before = document.session.project().root().children().len();
        document
            .start_import_bytes(std::path::Path::new("Держатель.f3d"), testkit::basis::hardware())
            .expect("the hardware document starts");
        while document.import_running() {
            document.import_step().expect("a batch of the document");
        }
        let project = document.session.project();
        let children = project.root().children();
        assert_eq!(children.len(), before + 1, "one tree is one object");
        let node = children.last().and_then(model::Node::as_object).expect("the body is the last object");
        assert_eq!(node.name(), "Держатель", "a root body is named after the file it came from");
        let body = node.geometry().as_constructive().expect("the file's tree is a constructive body");
        assert_eq!(body.holes().len(), 0, "the fixture's profile has no hole");
        let height = body.extrude_feature().map(model::Extrude::height).expect("its first feature is an extrusion");
        assert_eq!(height, Length::from_millimetres_f64(testkit::basis::BODY_THICKNESS).expect("12 mm"));
        let steps: Vec<&model::Feature> = body.features().iter().skip(1).collect();
        assert_eq!(steps.len(), 1, "one boolean step, and no cutter node left behind");
        let Some(model::Feature::Boolean(step)) = steps.first().copied() else { panic!("the step is a boolean") };
        assert_eq!(step.op(), model::BooleanOp::Difference);
        assert!(matches!(step.tool().body(), model::ToolBody::Constructive(_)), "the cutter is the profile");
        let at = step.tool().placement().translation();
        assert!(
            (at.x - testkit::basis::BODY_TOOL_AT[0]).abs() < 1.0e-6
                && (at.z - testkit::basis::BODY_TOOL_AT[2]).abs() < 1.0e-6,
            "the cutter stands where the file puts it, in the body's own frame: {at:?}"
        );
        // The file's `+Z` is the document's `+Y` at a root, so the body stands at the file's own point
        // turned once: no invented shift and no re-anchored origin.
        let placed = node.placement().translation();
        let [x, y, z] = testkit::basis::BODY_AT;
        assert!(
            (placed.x + x).abs() < 1.0e-6 && (placed.y - z).abs() < 1.0e-6 && (placed.z - y).abs() < 1.0e-6,
            "the body stands where the file drew it: {placed:?}"
        );

        // One undo entry takes the whole document back out.
        assert!(document.session.can_undo(), "the import is one step");
        document.session.undo().expect("undo the import");
        assert_eq!(document.session.project().root().children().len(), before);
    }

    /// An import costs its nodes, and the document it lands in is copied once for the whole file.
    ///
    /// The probe imports the room fixture five times into one document, so each import lands in a
    /// scene that holds every node the imports before it made. A guarded edit copies the document
    /// once per command, and the cost of a node then follows the size of that document — five
    /// imports of 287 nodes then cost about ten times what the first one did and a kitchen of seven
    /// thousand takes thirteen seconds (measured: `plan/notes/K18.md`). The import is one planned
    /// edit (K18), so the cost of a node follows the plan and not the scene, and the fifth import
    /// costs about what the first did. The ceiling is the shape of that curve, not the machine: the
    /// slowest import may cost at most twice the fastest, which no per-command copy can satisfy.
    #[test]
    fn an_import_costs_the_nodes_and_not_the_document() {
        use std::time::Instant;
        const ROOM: &str = "../crates/import/tests/fixtures/k3/1.k3";
        const KITCHEN: &str = "../local/k3/72.k3";
        let mut room = document();
        let mut took = Vec::new();
        for _ in 0..5 {
            let started = Instant::now();
            room.import_project(std::path::Path::new(ROOM)).expect("the room imports");
            took.push(started.elapsed());
        }
        println!("one import of 287 nodes, five times into one document: {took:?}");
        let first = took.first().copied().unwrap_or_default().as_secs_f64();
        let last = took.last().copied().unwrap_or_default().as_secs_f64();
        assert!(
            last <= first * 2.0,
            "the last import cost {last:.3} s against the first import's {first:.3} s: the cost of a \
             node is following the scene and not the plan"
        );
        // The same for the file itself: 72.k3 is the owner's kitchen, too large to be a fixture, so
        // the probe runs it only when `Z3L_K3` names a path or the gitignored copy is checked out
        // (K18, K20).
        let path = match std::env::var("Z3L_K3") {
            Ok(path) => path,
            Err(_) if std::path::Path::new(KITCHEN).is_file() => KITCHEN.to_owned(),
            Err(_) => return,
        };
        let mut kitchen = self::document();
        let started = Instant::now();
        kitchen.start_import(std::path::Path::new(&path)).expect("the kitchen starts");
        let read = started.elapsed();
        let total = kitchen.import_progress().map(|(_, total)| total).unwrap_or(0);
        let built = Instant::now();
        while kitchen.import_running() {
            kitchen.import_step().expect("the kitchen's steps");
        }
        let create = built.elapsed();
        // The last step of an import closes it, and closing it meshes every node it made, so the
        // number is printed in two: what the commands cost and what the one rebuild after them cost.
        // The frame pays the second one for every edit, and the import's own phase is the first
        // (K18, `docs/performance.md` §1.1).
        let meshed = kitchen.rebuild.last().unwrap_or_default();
        let commands = create.saturating_sub(meshed);
        println!(
            "{path}: {total} nodes, read+plan {read:?}, the commands {commands:?}, the closing rebuild {meshed:?}, together {create:?}"
        );
        // The commands and the reader are both CPU-bound on one machine, so their ratio is what the
        // code says rather than what the machine was doing: it was 1.2–1.4 while every command
        // cloned its parameter payload before deserializing it (`parse`, `node_cmds.rs`), and 0.9
        // with the borrow. A kitchen of meshes makes that difference in the one place it shows (K18).
        assert!(
            commands <= read + read / 10,
            "the commands cost {commands:?} against the reader's {read:?}: a command is paying for \
             the size of its own parameters rather than for the work it does"
        );
    }

    #[test]
    fn a_room_of_products_imports_with_every_board_a_panel() {
        // K14: 1.k3 is a room and seven products in it, and each product's own children are its
        // boards — 86 in all. The room is one node of a type this build does not model, and reading
        // it as opaque is what lets the stream frame; the trees that were read instead gave one
        // panel per product because the products' own children were mis-framed. K16 adds the carcass
        // rule: each product is the object its carcass states, so the carcasses' fourteen segments
        // apiece and the seven carcass groups are counted instead of created.
        const ROOM: &str = "../crates/import/tests/fixtures/k3/1.k3";
        let mut document = document();
        let before = document.session.project().root().children().len();
        let before_panels = panels(document.session.project()).len();
        let created = document.import_project(std::path::Path::new(ROOM)).expect("the room imports");
        assert_eq!(
            created, 287,
            "the room, seven products with their groups, 86 boards and the fixings' guides, without the \
             carcasses' segments"
        );
        let project = document.session.project();
        let all = panels(project);
        let boards = &all[before_panels..];
        assert_eq!(boards.len(), 86, "every board of the seven products is a panel");
        for panel in boards {
            let at = project.world_placement(panel.id()).expect("a board stands somewhere").translation();
            // The file's numbers are whole millimetres with a rounded turn, so a board on a wall
            // can read a picometre outside it; the room's own box is the bound.
            assert!(
                at.x >= -1.0 && at.x <= 8874.0 && at.y >= -1.0 && at.y <= 1601.0 && at.z >= -1.0 && at.z <= 2701.0,
                "{} stands inside the room at {at:?}",
                panel.name()
            );
        }
        document.session.undo().expect("undo the room");
        assert_eq!(document.session.project().root().children().len(), before, "one undo takes it back out");
    }

    #[test]
    fn a_74_carcass_imports_as_the_product_and_its_boards_as_panels() {
        // K16: 1-74.k3 is a 7.4.1659 project — a carcass object holding the segments, the text and
        // the linear dimensions that draw it, an upright and a shelf joined by two confirmats. The
        // carcass is the product: its own box, its own name and its coordinate. Its skeleton is not
        // imported, and the two boards beside it are panels with the classes their positions state.
        const SMALL_74: &str = "../crates/import/tests/fixtures/k3/1-74.k3";
        let mut document = document();
        let before = document.session.project().root().children().len();
        let before_panels = panels(document.session.project()).len();
        let created = document.import_project(std::path::Path::new(SMALL_74)).expect("the 7.4 project imports");
        assert_eq!(
            created, 10,
            "the product, two panels, three groups and the confirmats' two drilling lines — \
             and none of the carcass's fourteen segments or their symbol bodies"
        );
        let project = document.session.project();
        let product = project
            .root()
            .children()
            .iter()
            .find(|node| node.name() == "Изделие № 1")
            .expect("the carcass names the product");
        let model::Node::Container(product_node) = product else { panic!("the product is a container") };
        assert!(product_node.is_product(), "the carcass is the product and not a group");
        assert_eq!(product_node.class(), ClassCode::GENERAL_PRODUCT, "the file states no class for it");
        let envelope = product_node.envelope().expect("a product reserves a frame");
        assert_eq!(
            (envelope.x().micrometres(), envelope.y().micrometres(), envelope.z().micrometres()),
            (1_200_000, 600_000, 2_200_000),
            "the frame is the carcass's own box, not the union the dimensions stretch"
        );
        assert_eq!(product_node.children().len(), 3, "two boards and the four confirmats' group");

        let all = panels(project);
        let boards = &all[before_panels..];
        let mut names: Vec<&str> = boards.iter().map(|panel| panel.name()).collect();
        names.sort_unstable();
        assert_eq!(names, vec!["Полка", "Стойка"], "the element list names both boards");
        let class = |code: u32| ClassCode::from_code(code).expect("a class code");
        assert_eq!(
            count_classes(project),
            vec![ClassCode::GENERAL_PRODUCT, class(101_000), class(101_100)],
            "the product, the upright and the shelf"
        );
        document.session.undo().expect("undo the 7.4 project");
        assert_eq!(document.session.project().root().children().len(), before, "one undo takes it back out");
    }

    /// One board as the reader would plan it, for a figure the fixtures do not carry.
    fn board(size: (i64, i64), thickness: i64, holes: Vec<model::Contour>) -> import::plan::Planned {
        board_of(None, size, thickness, holes)
    }

    /// One board of a class, as the reader would plan it.
    fn board_of(
        class: Option<ClassCode>,
        size: (i64, i64),
        thickness: i64,
        holes: Vec<model::Contour>,
    ) -> import::plan::Planned {
        import::plan::Planned {
            offset: 0,
            parent: None,
            name: Some("Board".to_owned()),
            source_name: None,
            class,
            placement: Placement::IDENTITY,
            kind: import::plan::PlannedKind::Panel {
                outline: None,
                size: model::PanelNominalSize::new(length(size.0), length(size.1)).expect("a panel's size"),
                thickness: length(thickness),
                holes,
                bands: Vec::new(),
                outline_bands: Vec::new(),
                machining: Vec::new(),
                material: None,
                decor_direction: None,
                bend: None,
            },
        }
    }

    /// Creates one planned board through the same door the import uses, and answers its id.
    fn create(document: &mut Document, board: &import::plan::Planned) -> model::Id {
        let root = document.editor.creation_target(document.session.project());
        let scope = document.session.edit_scope();
        let id = document
            .create_planned(scope, root, "Board".to_owned(), board, None)
            .expect("the board is created")
            .expect("the command names what it made");
        document.session.end_edit();
        id
    }

    #[test]
    fn a_board_the_set_does_not_carry_still_lands_at_the_files_thickness() {
        // D8: a file that states 15.5 mm is a board no record carries, and the panel is authored by
        // that number rather than taking the nearest row's (O36's fallback existed because no command
        // could set a thickness; there is one now).
        let mut document = document();
        let id = create(&mut document, &board((300_000, 200_000), 15_500, Vec::new()));
        let project = document.session.project();
        let panel = project.panel(id).expect("the board is a panel");
        assert_eq!(panel.material(), None, "the board names no catalogue record");
        assert_eq!(panel.last_known_thickness(), length(15_500), "and is the number the file states");
        assert_eq!(panel.material_name(), None, "an imported board has no name of its own yet");
    }

    #[test]
    fn the_owners_kitchen_imports_whole_and_says_what_it_did_not_carry() {
        // X154: `81_1.k3` is 28 MB and gitignored, so this runs where the file lies — the copy under
        // `local/k3/` or the path `Z3L_K3` names — and says nothing on a machine without it. The
        // numbers are the measurement of 2026-12-13: 7 931 nodes, and the three through holes three
        // boards state belong to classes that admit no cutout, so they are dropped and counted rather
        // than ending the import.
        let path = match std::env::var("Z3L_K3_KITCHEN") {
            Ok(path) => path,
            Err(_) if std::path::Path::new("../local/k3/81_1.k3").is_file() => "../local/k3/81_1.k3".to_owned(),
            Err(_) => return,
        };
        let mut document = document();
        let before = document.session.project().root().children().len();
        let cutouts_before = cutouts(document.session.project());
        let made = document.import_project(std::path::Path::new(&path)).expect("the kitchen imports");
        assert_eq!(made, 6_435, "every node the plan holds is created");
        // The 74 edge bands whose board admits no edge banding: they were logged and silently
        // uncounted before X154, and the three through holes it found now land, because T21 gave every
        // board a cutout.
        assert_eq!(document.import_dropped, 76, "every refused operation is counted, none is fatal");
        assert!(document.session.project().root().children().len() > before, "the kitchen is in the scene");
        let not_carried = document.import_not_carried().map(|counted| counted.text(Lang::En)).unwrap_or_default();
        assert!(not_carried.contains("185"), "the bar counts the reader's 109 and the 76 refused: {not_carried}");
        // T21's ruling, end to end: the three through holes the classes used to refuse are cutouts.
        assert_eq!(
            cutouts(document.session.project()) - cutouts_before,
            3,
            "the shelf's and the two walls' holes are the board's own machining"
        );
        document.session.undo().expect("one press takes the whole kitchen back out");
        assert_eq!(document.session.project().root().children().len(), before, "and nothing of it stays");
    }

    #[test]
    fn a_hole_the_board_cannot_take_leaves_it_whole_and_is_counted() {
        // X154, the owner's report of 2026-12-13 on `81_1.k3`: three boards state a through hole and
        // `panel.machining.add` refused them, which ended the import's one planned edit and took back
        // the kitchen that had already been drawn. The hole loop dispatched without asking the command
        // first. The class case is gone — T21 gave every board a cutout — but the guard is what the
        // defect was about: a ring the board cannot take keeps the board whole, the import finishes,
        // and the number the bar says includes the hole it did not carry.
        let mut document = document();
        let outside = model::Contour::from_polygon(vec![
            [length(400_000), length(100_000)],
            [length(440_000), length(100_000)],
            [length(440_000), length(140_000)],
            [length(400_000), length(140_000)],
        ])
        .expect("a ring beside the board");
        let class = ClassCode::from_code(101_200).expect("the back panel");
        let id = create(&mut document, &board_of(Some(class), (300_000, 200_000), 16_000, vec![outside]));
        let project = document.session.project();
        let panel = project.panel(id).expect("the board is a panel");
        assert_eq!(panel.name(), "Board", "the board itself still lands");
        assert!(panel.machining().is_empty(), "a ring outside the board is no hole it can carry");
        assert_eq!(document.import_dropped, 1, "and the operation it refused is counted, not lost");
    }

    #[test]
    fn a_through_hole_lands_as_a_cutout() {
        // A ring on both caps of a blank is material missing through the board: the panel carries it,
        // and one create plus one cutout is still one undo entry.
        let mut document = document();
        let hole = model::Contour::from_polygon(vec![
            [length(100_000), length(100_000)],
            [length(140_000), length(100_000)],
            [length(140_000), length(140_000)],
            [length(100_000), length(140_000)],
        ])
        .expect("a ring");
        let id = create(&mut document, &board((300_000, 200_000), 16_000, vec![hole]));
        let project = document.session.project();
        let panel = project.panel(id).expect("the board is a panel");
        assert_eq!(panel.machining().len(), 1, "the hole is one machining record");
        let cutout = panel.machining().first().and_then(model::Machining::cutout).expect("a cutout");
        assert_eq!(cutout.depth(), model::CutoutDepth::Through, "a hole through the board goes all the way");
    }
    #[test]
    #[ignore = "reads the owner's kitchen from local/basis when it exists"]
    fn a_kitchens_drilling_picture_costs_the_lines_and_not_a_frame() {
        // I4's defect, measured: the picture of 788 imported lines was 31 444 `egui` shapes a frame
        // and a 4.4 s rebuild, and it was painted over the boards because it ignored depth. It is the
        // frame's ink now — one chain per line and one wire cylinder per bore, one draw call — so the
        // probe's claim is that the picture costs the lines' own coordinates and not a frame
        // (`docs/performance.md` §1.3, ADR 0290).
        use std::time::Instant;
        const KITCHEN: &str = "../local/basis/b3d/Моя кухня v3.b3d";
        let Ok(bytes) = std::fs::read(KITCHEN) else {
            println!("{KITCHEN} is not checked out");
            return;
        };
        let mut document = self::document();
        document.start_import_bytes(std::path::Path::new("kitchen.b3d"), bytes).expect("the kitchen starts");
        while document.import_running() {
            document.import_step().expect("a batch");
        }
        let lines = document.session.project().drillings();
        let bores: usize = lines
            .iter()
            .filter(|at| document.session.project().drilling(at.id()).is_some_and(|line| line.drilled()))
            .map(|at| [at.near(), at.far()].into_iter().flatten().count())
            .sum();
        let frame = document.frame();
        let chains: usize = frame.polylines().iter().filter(|chain| lines.iter().any(|at| at.id() == chain.id)).count();
        let points: usize = frame
            .polylines()
            .iter()
            .filter(|chain| lines.iter().any(|at| at.id() == chain.id))
            .map(|chain| chain.points.len())
            .sum();
        assert_eq!(
            chains,
            lines.len() + 6 * bores,
            "the frame draws one axis per line and a wire cylinder of two rings and four walls per bore"
        );
        let mut best = f64::INFINITY;
        let mut shapes = 0;
        for _ in 0..5 {
            let started = Instant::now();
            let picked = crate::drilling_paint::shapes_of(&document.session, document.editor.flags());
            let elapsed = started.elapsed().as_secs_f64();
            shapes = picked.len();
            best = best.min(elapsed);
        }
        println!(
            "{KITCHEN}: {} lines and {bores} bores draw {chains} chains and {points} points in one call; \
             the shell's own list is {shapes} lines in {:.3} ms",
            lines.len(),
            best * 1000.0
        );
        assert_eq!(shapes, lines.len(), "the shell keeps one line per drilling and no bores");
    }

    #[test]
    fn the_armed_cutout_card_sets_a_blind_depth_and_commits_the_drawn_ring_once() {
        // X185: the contour drawing tool carries its through/blind choice and blind depth as view
        // state, mirrored in the inspector, and its one close commits a blind cutout.
        let session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let settings = Settings::default();
        let shell = Shell::default();
        let mut document =
            Document::new(None, &settings, &shell, session, PreservedSections::new(), None).expect("a document");
        let ctx = egui::Context::default();
        let panel = model::Id::new(2).expect("the sample shelf");
        document.editor.select_node(Some(panel));
        let base_revision = document.session.project().revision().get();
        document.editor.start_cutout_drawing(panel);
        document.editor.drawing_point([millimetres(100), millimetres(100)]).expect("first point");
        document.editor.drawing_point([millimetres(300), millimetres(100)]).expect("second point");
        let view = document.card_view(Lang::En).expect("the armed cutout card is up");
        assert_eq!(view.title, Some(ui::Message::CutoutByContour));
        assert_eq!(view.choices.len(), 1, "one depth choice row");
        assert_eq!(view.choices[0].options, vec![ui::Message::Through, ui::Message::Blind]);
        assert_eq!(view.choices[0].chosen, 0, "a fresh cutout is through");
        assert!(view.rows.is_empty(), "through asks no depth");
        assert_eq!(document.session.project().revision().get(), base_revision, "arming writes nothing");

        document.apply_tool_outcome(
            &ctx,
            ui::ToolOutcome { pick: Some(ui::ToolPick { row: 0, option: 1 }), ..ui::ToolOutcome::default() },
        );
        let view = document.card_view(Lang::En).expect("the blind cutout card is up");
        assert_eq!(view.choices[0].chosen, 1, "the card shows Blind");
        assert_eq!(view.rows.len(), 1, "Blind asks one depth");
        assert_eq!(view.rows[0].param, ui::ToolParam::CutoutDepth);
        assert_eq!(view.rows[0].value, 9.0, "the default is half the 18 mm panel");
        let mirrored = document.tool_view(Lang::En).expect("the inspector mirrors the cutout card");
        assert_eq!(mirrored.choices, view.choices);
        assert_eq!(mirrored.rows, view.rows);
        assert_eq!(document.session.project().revision().get(), base_revision, "the choice writes nothing");

        document.apply_tool_outcome(
            &ctx,
            ui::ToolOutcome {
                edits: vec![ui::ToolEdit { param: ui::ToolParam::CutoutDepth, value: 6.0, scope: None }],
                ..ui::ToolOutcome::default()
            },
        );
        assert_eq!(
            document.editor.cutout_depth(),
            model::CutoutDepth::Blind { depth: millimetres(6) },
            "the typed blind depth is armed"
        );
        assert_eq!(document.session.project().revision().get(), base_revision, "typing writes nothing");

        for (x, y) in [(300, 250), (100, 250)] {
            document.editor.drawing_point([millimetres(x), millimetres(y)]).expect("corner");
        }
        document
            .editor
            .close_and_commit_drawing(&mut document.session, model::Placement::IDENTITY, Lang::En)
            .expect("the closed blind contour cuts the panel");
        assert_eq!(document.session.project().revision().get(), base_revision + 1, "one undo entry");
        let record = document
            .session
            .project()
            .panel(panel)
            .and_then(|panel| panel.machining().first())
            .and_then(model::Machining::cutout)
            .expect("one cutout record");
        assert_eq!(record.depth(), model::CutoutDepth::Blind { depth: millimetres(6) });
        document.session.undo().expect("one undo takes the cutout away");
        assert!(document.session.project().panel(panel).expect("panel").machining().is_empty());
    }

    #[test]
    fn the_standalone_array_tool_creates_edits_and_bakes_in_one_undo_entry_per_edit() {
        // U222: the array tool's card owns counts, spacing, mode, create and bake; the node card no
        // longer draws an Array section. The arm creates a controller, edits it through the field's
        // scope, and bakes it back to ordinary siblings.
        let mut document = self::document();
        let ctx = egui::Context::default();
        let base_revision = document.session.project().revision().get();
        let panel = model::Id::new(2).expect("the sample shelf");
        document.editor.select_node(Some(panel));
        document.editor.arm_array(document.session.project(), panel).expect("a panel seeds an array");
        let view = document.card_view(ui::Lang::En).expect("the array tool card is up");
        assert_eq!(view.title, Some(ui::Message::ToolArray));
        assert_eq!(view.rows.len(), 6, "three counts and three spacings");
        assert_eq!(view.rows[0].param, ui::ToolParam::ArrayCountX);
        assert_eq!(view.rows[2].param, ui::ToolParam::ArrayCountZ);
        assert_eq!(view.rows[3].param, ui::ToolParam::ArraySpacingX);
        assert!(matches!(view.commit, ui::ToolCommit::Action { apply: ui::Message::CmdCreateArray, .. }));
        assert_eq!(document.session.project().revision().get(), base_revision, "arming writes nothing");

        // A draft field changes only the arm until Create.
        document.apply_tool_outcome(
            &ctx,
            ui::ToolOutcome {
                edits: vec![ui::ToolEdit { param: ui::ToolParam::ArrayCountX, value: 3.0, scope: None }],
                ..Default::default()
            },
        );
        assert_eq!(
            document.editor.array_arm().expect("still creating").counts(),
            [3, 1, 1],
            "the draft took the typed count"
        );
        assert_eq!(document.session.project().revision().get(), base_revision, "the draft wrote nothing");

        // Create wraps the panel and keeps the tool editing the new controller.
        document
            .apply_tool_outcome(&ctx, ui::ToolOutcome { action: Some(ui::ToolAction::Apply), ..Default::default() });
        let controller = document.editor.array_arm().and_then(|arm| arm.controller()).expect("editing the controller");
        assert_eq!(document.session.project().revision().get(), base_revision + 1, "creation is one undo entry");
        let record = document.session.project().array_record(controller).expect("controller record");
        assert_eq!(record.counts(), [3, 1, 1]);
        assert_eq!(document.session.project().container(controller).expect("controller").children().len(), 3);
        assert_eq!(document.editor.selected_node(), Some(controller), "the new controller is selected");
        let edit_view = document.card_view(ui::Lang::En).expect("editing card");
        assert!(matches!(
            edit_view.commit,
            ui::ToolCommit::Action { apply: ui::Message::CmdConvertArrayToObjects, .. }
        ));

        // One field drag with a scope is one undo entry, whatever commands it merged.
        let scope = document.session.edit_scope();
        document.apply_tool_outcome(
            &ctx,
            ui::ToolOutcome {
                edits: vec![
                    ui::ToolEdit { param: ui::ToolParam::ArrayCountX, value: 4.0, scope: Some(scope) },
                    ui::ToolEdit { param: ui::ToolParam::ArraySpacingY, value: 500.0, scope: Some(scope) },
                ],
                ..Default::default()
            },
        );
        document.session.end_edit();
        assert_eq!(document.session.project().revision().get(), base_revision + 2, "one field gesture is one revision");
        let record = document.session.project().array_record(controller).expect("controller record");
        assert_eq!(record.counts(), [4, 1, 1]);
        assert_eq!(record.spacing()[1].millimetres_f64(), 500.0);

        // The mode row dispatches one set command and one undo entry.
        document.apply_tool_outcome(
            &ctx,
            ui::ToolOutcome { pick: Some(ui::ToolPick { row: 0, option: 1 }), ..Default::default() },
        );
        assert_eq!(
            document.session.project().array_record(controller).expect("controller record").mode(),
            model::ArrayMode::Linked
        );
        assert_eq!(document.session.project().revision().get(), base_revision + 3);

        document.session.undo().expect("undo the mode");
        assert_eq!(
            document.session.project().array_record(controller).expect("controller record").mode(),
            model::ArrayMode::Copies
        );
        document.session.undo().expect("undo the field gesture");
        let record = document.session.project().array_record(controller).expect("controller record");
        assert_eq!(record.counts(), [3, 1, 1], "the whole field gesture came back");
        assert_eq!(record.spacing()[1].millimetres_f64(), 600.0);
        document.session.undo().expect("undo creation");
        assert!(document.session.project().array_record(controller).is_none());
        for _ in 0..3 {
            document.session.redo().expect("redo back to the controller");
        }
        document.editor.retain_array(document.session.project());

        // Bake flattens the controller in one command and undo brings it back.
        document
            .apply_tool_outcome(&ctx, ui::ToolOutcome { action: Some(ui::ToolAction::Apply), ..Default::default() });
        assert!(document.session.project().array_record(controller).is_none(), "Bake removes the record");
        assert!(document.session.project().container(controller).is_none(), "and the controller");
        assert!(document.editor.array_arm().is_none(), "Bake leaves the tool");
        assert_eq!(document.editor.selected_node(), Some(panel), "the source stays selected");
        document.session.undo().expect("one undo restores the controller");
        assert!(document.session.project().array_record(controller).is_some());
    }
}
