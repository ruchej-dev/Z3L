//! Z3L desktop application shell.
//!
//! This is the composition root: it creates the window, holds the open tabs, the workspace settings
//! and the window's own view state, and it draws the chrome around the active scene. Everything
//! that belongs to one scene — its session, its editor, its cameras, its renderer target — lives in
//! [`Document`], so activating a tab swaps the workspace without touching a file (U45).
//!
//! The shell dispatches no command itself and never writes to a document it does not own: the
//! header, the menus, the ribbon, the cluster and the keyboard all return what the user asked for,
//! and this file performs it through the active document.

#![recursion_limit = "256"]
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

mod area_gizmo;
/// The assistant's visible interface actions and highlight overlay (J37).
mod assistant_ui;
mod box_gizmo;
/// Which build is running: version, commit and file format, printed by the log and `--version` (K6).
mod build_info;
/// The workshop's directory, read again when another application changes it (O5).
mod catalogue_app;
mod catalogue_watch;
/// The assistant panel: the conversation the turn appends to, and the person's two modes (J7).
mod chat;
/// The command line: `z3l export` runs before the window exists (K3).
mod cli;
mod contact_gizmo;
mod contact_mate;
mod contact_shapes;
mod contour_gizmo;
mod dimension_gizmo;
mod document;
mod drafting_scene;
mod draw_gizmo;
mod drill_copy;
mod drilling_gizmo;
mod drilling_paint;
mod environment_load;
mod extrude_gizmo;
mod file_menu;
/// The system file manager: *Open* and *Save as* ask the operating system for a path (X91).
mod file_picker;
mod fill_gizmo;
mod focus_gizmo;
/// The shell's frame, asserted without a window (U78).
#[cfg(test)]
mod frame_tests;
mod gizmo;
mod gizmo_math;
/// Test-only helper for the shell's GPU device creators (I10, I11).
#[cfg(test)]
mod gpu_lock;
mod hardware_set;
mod header;
mod insert_gizmo;
mod interior_assets;
mod logging;
mod material_preview;
mod materials_watch;
mod measure_gizmo;
mod mesh_boolean;
mod mesh_pick;
mod model_list;
mod open_frame;
mod opening;
/// The on-screen display: the diagnostic block in the free corner (U106).
mod osd;
mod part_convert;
/// Reading a record's part document out of the package folder (O13).
mod part_source;
mod pipeline_cache;
mod points_gizmo;
mod preview;
mod render_menu;
mod render_overlay;
mod render_place;
mod render_plan;
mod rotate_gizmo;
mod scene_build;
mod scene_gizmo;
mod scene_snap;
mod scene_writer;
mod settings_store;
mod shortcuts;
mod side_panels;
mod status_bar;
mod strip;
mod tabs;
#[cfg(test)]
mod test_support;
mod translate_gizmo;
/// The interface rendered offscreen, one PNG per cell of the look matrix (U81).
#[cfg(test)]
mod ui_shots;
mod vertex_gizmo;
mod view_cluster;
mod view_layout;
mod void_gizmo;
mod work_cursor;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui;
use eframe::egui_wgpu;
use model::Id;
use scene::SceneColors;
use ui::product_card::ProductCard;
use ui::settings::{Settings, SettingsSection};
use ui::ui_scale;
use ui::{Orientation, Palette, TransformMode, icons, theme};

use crate::chat::ChatAction;
use crate::document::{DeleteRequest, Document, SnapChoice, delete_request};
use crate::file_menu::{
    Answer, Confirm, FileAction, MeshDialogOutcome, MeshExportChoice, MeshExportDialog, MeshScope, PreservedSections,
};
use crate::file_picker::{PickMode, Picker, Started, mesh_file, scene_file};
use crate::header::{HeaderAction, HeaderState, TabView};
use crate::scene_build::empty_session_with;

/// The machine identity of the application: its window class and the directory its settings live in.
///
/// It is the short word rather than a reverse-DNS id, because it is a path component a person reads —
/// `~/.config/z3l` — and because the project owns no domain to name. A `.desktop`, Flatpak or Wayland
/// identity that wants reverse DNS takes its own line here and changes nothing else (ADR 0135).
pub(crate) const APP_ID: &str = "z3l";
use crate::settings_store::{SettingsStore, StandardsStore};
use crate::shortcuts::{take_assistant_key, take_shortcuts};
use crate::side_panels::{
    ANIMATION_SECONDS, Chrome, PanelEvent, PanelHead, PanelRects, PanelSide, PanelSlot, Panels, STRIP_WIDTH, panel_top,
    scroll_wide_body, show as show_panel,
};
use crate::strip::strip_rect;
use crate::tabs::{CloseOutcome, TabId, Tabs};
use crate::view_cluster::ViewCluster;

/// The transform gesture a [`TransformMode`] offers.
///
/// The four gestures read the same pivot and commit through the same command, and `Select` offers
/// none, so a caller asks the mode for one of these instead of matching five states twice. The five
/// modes themselves are named in `ui::transform`, beside the key that arms each one and the words
/// the band, the node menu and the Settings page print, because three surfaces read them (U113);
/// this file adds the gesture a mode hands the viewport, which is the shell's own business.
///
/// A gesture comes in two kinds, and the difference is the rule, not the tool (N22, ADR 0147, X88):
/// `Move` keeps the pointer's own distance and applies no rule, `Object` moves a body by the
/// document's own rules, `Rotate` turns the selection through whatever stands beside it, and
/// `ObjectRotate` turns it until another body stops it (ADR 0165, ADR 0180).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Transform {
    /// Three world-axis arrows move the selection without a rule.
    Move,
    /// The arrows move the selection by the document's own rules.
    Object,
    /// Three local-axis rings turn the selection about its origin.
    Rotate,
    /// The rings turn the selection until the document's bodies stop it.
    ObjectRotate,
}

impl Transform {
    /// The gesture this mode offers, or `None` when it offers no handle at all.
    ///
    /// The viewport draws and updates a gizmo only for a `Some`, so a press where a handle would be
    /// cannot start a drag the mode does not offer.
    pub(crate) fn of(mode: TransformMode) -> Option<Self> {
        match mode {
            TransformMode::Select => None,
            TransformMode::Move => Some(Self::Move),
            TransformMode::Object => Some(Self::Object),
            TransformMode::Rotate => Some(Self::Rotate),
            TransformMode::ObjectRotate => Some(Self::ObjectRotate),
        }
    }
}

/// A tab's session, in the mode the assistant is born in (ADR 0190).
///
/// A headless session is created in build: a process that started a tool server made that choice by
/// starting it, and the command line's own `--dry-run` is its plan. The window is the one place with
/// a person in front of the switch, so its tabs start in plan and the first answer may only propose —
/// the switch that lets an agent write is the person's second act.
fn plan_mode(mut session: engine::Session) -> engine::Session {
    session.set_agent_mode(engine::AgentMode::Plan);
    session
}

/// What the viewport's armed material pick answered, for the material window (U229).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MaterialPickOutcome {
    /// The material landed on a panel or object; the active document selected it.
    Assigned {
        /// The node that now wears the material.
        node: Id,
        /// The render material record assigned.
        material: materials::MaterialId,
    },
    /// The pick was refused or missed; the sentence is already in the user's language.
    Refused(String),
}

/// The window's own view state: what every tab shares and no document owns.
///
/// The folds, the floating cluster, the transform mode, the pointer, the measured ribbon band and
/// the viewport rectangle belong to the window, so switching a tab does not move them, while a tab
/// keeps its own camera and its own split layout (ADR 0029). A document borrows this state for the
/// frame it draws; it never stores any of it.
pub(crate) struct Shell {
    /// The two side panels: their visibility, their fold and the memories of the last *hide all*
    /// and *collapse all* press.
    pub(crate) panels: Panels,
    /// The floating viewport cluster: navigation, display style and settings.
    pub(crate) cluster: ViewCluster,
    /// Which transform gesture the viewport offers. Starts at [`TransformMode::Select`].
    pub(crate) mode: TransformMode,
    /// Which axes the free handles and rings answer in (U152).
    ///
    /// The mode and this are the two decisions a hand makes while transforming, so they live beside
    /// each other: the mode says what the gesture does and this says which frame it does it in. The
    /// workspace remembers it between runs (`Settings::gizmo`), and the two object tools keep the
    /// world's frame whatever it says (ADR 0280).
    pub(crate) orientation: Orientation,
    /// The pointer in viewport points from the previous frame, so a border hover can show its resize
    /// cursor and the wheel can tell whether it is over the active view.
    pub(crate) pointer_position: Option<egui::Pos2>,
    /// The band the floating ribbon covered on the last drawn frame. The side panels are inset by its
    /// height and the framing and the orientation widget stay below it (U51, ADR 0080). `None` until
    /// the first real frame, when the deterministic [`ui::toolbars::height`] stands in.
    pub(crate) ribbon_rect: Option<egui::Rect>,
    /// The rectangle the open method list covered on the last drawn frame.
    ///
    /// The list hangs under the ribbon band and over the scene, so it is chrome the frame must keep
    /// the pointer out of: a tool cursor or a pick inside it would belong to the viewport (X37).
    pub(crate) list_rect: Option<egui::Rect>,
    /// Whether a view border owns the primary button until it is released.
    pub(crate) divider_dragging: bool,
    /// Whether the frame being drawn rebuilt its scene, so the status bar can say «Перестроение…».
    pub(crate) rebuilding: bool,
    /// The cluster asked for Settings › View this frame; the shell opens it and clears this.
    pub(crate) open_settings: bool,
    /// The rectangle the corner orientation widget covered on the last drawn frame.
    ///
    /// It is a widget drawn on the scene layer, so the work cursor cannot find it by the layer test
    /// and asks for it by name: the widget keeps the system cursor (X41).
    pub(crate) orientation_rect: Option<egui::Rect>,
    /// The work cursor the last frame drew, or `None` while a system surface owns the pointer. A
    /// test-only snapshot of the geometry the shell painted (X40).
    #[cfg(test)]
    pub(crate) work_cursor: Option<work_cursor::WorkCursor>,
    /// The background, grid and line ink of the theme variant the window draws with.
    ///
    /// The viewport is a `wgpu` surface, so it cannot read the `egui` palette at draw time; the
    /// shell resolves the variant once per frame and every tab paints its frame with it (X8).
    pub(crate) colors: SceneColors,
    /// The material record the material window armed for the next viewport pick (U229).
    pub(crate) material_pick: Option<materials::MaterialId>,
    /// What the armed pick answered this frame, for the material window to show (U229).
    pub(crate) material_pick_outcome: Option<MaterialPickOutcome>,
    /// Whether the last drawn frame ended with a text field holding the keyboard.
    ///
    /// egui clears focus on Escape before the frame's own key handling runs, so the previous
    /// frame's answer is what lets a field keep Escape from a transform mode reset (X181).
    pub(crate) text_field_focused: bool,
}

impl Default for Shell {
    fn default() -> Self {
        Self {
            panels: Panels::default(),
            cluster: ViewCluster::default(),
            mode: TransformMode::Select,
            orientation: Orientation::Global,
            pointer_position: None,
            ribbon_rect: None,
            list_rect: None,
            divider_dragging: false,
            rebuilding: false,
            open_settings: false,
            orientation_rect: None,
            #[cfg(test)]
            work_cursor: None,
            colors: SceneColors::DARK,
            material_pick: None,
            material_pick_outcome: None,
            text_field_focused: false,
        }
    }
}

impl Shell {
    /// The band the floating ribbon covers at the top of the viewport `area`.
    ///
    /// The measured rectangle from this frame wins, because the ribbon's body can be taller than its
    /// deterministic height in a narrow window; the open state's height stands in on the first frame.
    pub(crate) fn ribbon_band(&self, area: egui::Rect, ribbon_open: bool) -> egui::Rect {
        let height = self.ribbon_rect.map_or_else(|| ui::toolbars::height(ribbon_open), |rect| rect.height());
        strip_rect(area, height.min(area.height()))
    }

    /// The height the side panels start below, so the floating ribbon never hides their header.
    pub(crate) fn ribbon_inset(&self, ribbon_open: bool) -> f32 {
        self.ribbon_rect.map_or_else(|| ui::toolbars::height(ribbon_open), |rect| rect.height())
    }
}

/// A destructive gesture waiting for the user to confirm it.
///
/// The question belongs to the window, not to the document it names: it stays up while the scene it
/// would act on is still open, and an answer performs exactly the gesture it names. It owns the keys
/// for the frame it is up, like every other modal, so a second Delete cannot stack a second question
/// and Escape is the way out (ADR 0112).
struct PendingQuestion {
    /// What the answer does: drop one tab, leave the application, or remove a selection.
    gesture: Gesture,
    question: Confirm,
}

/// What a confirmed question performs.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Gesture {
    /// Drop this tab, even if another scene was activated while the question was up.
    Tab(TabId),
    /// Close the window; every open scene goes with it.
    Quit,
    /// Remove these nodes from the scene the question was asked over.
    Delete {
        /// The scene the question was asked in.
        tab: TabId,
        /// The nodes the question counted.
        nodes: Vec<Id>,
    },
    /// Replace this existing mesh-export file with the geometry already chosen.
    ExportMesh {
        /// The scene the export reads.
        tab: TabId,
        /// Which geometry the export covers.
        scope: MeshScope,
        /// Which mesh container is written.
        format: export::MeshFormat,
        /// The file the picker chose, already carrying the format's suffix.
        path: std::path::PathBuf,
    },
}

/// The folders the shell watches off the frame path: the workshop's nomenclature directory and the
/// render material library beside the settings file.
///
/// One value rather than two fields, because every place that composes a window composes both and a
/// test's workspace is read exactly as a workshop's is.
struct Watching {
    /// The packages a shop connects, and the rows a panel is cut from.
    catalogue: catalogue_watch::Watch,
    /// The materials a facade is drawn with, and the pictures beside them (Y8).
    materials: materials_watch::Watch,
}

/// The local stores the shell composes around one window: the workspace files, the watched workshop
/// folders and the assistant chat sidecar (J47).
struct Stores {
    settings_store: SettingsStore,
    standards_store: StandardsStore,
    watching: Watching,
    sessions: mcp::SessionStore,
}

struct App {
    /// The open scenes, in the order the tab row draws them. Never empty.
    tabs: Tabs<Document>,
    /// The wgpu handles the window and every tab draw with; `None` in a headless run, where a test
    /// drives the same frame with no device, no adapter and no window (U77).
    render_state: Option<egui_wgpu::RenderState>,
    /// The window's own view state, shared by every tab.
    shell: Shell,
    /// The workspace remembered between runs: chrome, viewport defaults and recent files.
    settings: Settings,
    /// Where [`Settings`] is read from and written to.
    settings_store: SettingsStore,
    /// The local sidecar store for saved assistant chats (J47).
    session_store: mcp::SessionStore,
    /// The workers that hand over a newer nomenclature directory and render material library, and
    /// their channels to this frame.
    ///
    /// The frame only takes what a worker finished: polling a folder's revision and validating its
    /// packages or materials both happen off the frame path (`docs/domain/nomenclature.md` §13).
    watching: Watching,
    /// The connected nomenclature package folders, read when the directory loads, for the interior
    /// asset promotion form (N45).
    asset_packages: Vec<String>,
    /// The section the Settings window was last left on.
    settings_section: SettingsSection,
    /// The model list the *Assistant* page asked its endpoint for, and the last answer (ADR 0234).
    ///
    /// It is view state of this window: the request is made off the frame, the answer is thrown away
    /// when another address is asked for, and nothing of it is ever written to the settings file.
    assistant_models: model_list::Models,
    /// Whether the Settings window is open.
    settings_open: bool,
    /// Whether the Home surface is open.
    home_open: bool,
    /// The command palette and its last-used order; session state, never document data.
    palette: Palette,
    /// The product-frame card: window chrome, like the File dialogs, so it outlives a tab switch.
    product_card: ProductCard,
    /// The camera card the Render settings edit the selected authored camera with (Y50).
    render_camera_card: ui::CameraCard,
    /// Why the defaults were used instead of the saved workspace, shown in the status bar.
    settings_notice: Option<crate::settings_store::Notice>,
    /// The workshop's own numbers, as `standards.json` holds them (O2).
    ///
    /// Every tab's session is seeded from this one value: a scene opened later measures by the same
    /// gaps and sheet as the first, and a scene carries none of them (ADR 0191).
    standards: model::Standards,
    /// Where [`Self::standards`] is written when the Workshop page changes it (J60).
    standards_store: StandardsStore,
    /// The pick the system file manager is answering, if one is in flight (ADR 0182).
    picker: Picker,
    /// The tab that asked for the pick in flight, so its answer lands there and not in whichever tab
    /// is in front when the file manager returns (ADR 0081).
    pick_tab: Option<TabId>,
    /// The reader a scene open uses: the disk reader in the window and a test's own staged one in a
    /// headless run (X156).
    scene_reader: crate::opening::SceneReader,
    /// The scene open in flight, or the sentence a failed one stopped on, drawn over the workspace
    /// until it is cancelled or dismissed (X156).
    opening: Option<crate::opening::Opening>,
    /// The close or the deletion that is waiting for the user's answer.
    pending_question: Option<PendingQuestion>,
    /// The mesh-export dialog, when it is open (K33).
    mesh_export: Option<MeshExportDialog>,
    /// The scope and format of a mesh-export pick in flight.
    pending_mesh_export: Option<MeshExportChoice>,
    /// Whether the frame should close the window: the context that sends the command is only at
    /// hand there, and quitting is a window operation, not a document one.
    quit_requested: bool,
    /// A render the Render menu or F12 asked for, started after the place is drawn so an auto-sized
    /// draft uses the picture room's own size instead of the page's opening numbers (U167).
    pending_render: bool,
    /// The active tab whose overlay was already synchronised this frame; a tab switch clears every
    /// fast render overlay as the next action (Y69).
    overlay_tab: Option<TabId>,
    /// The local control channel an agent attaches to, while the settings let it listen.
    ///
    /// The channel owns the socket, the token file and its thread; dropping it closes the door and
    /// removes the file, so a closed window leaves nothing behind for a client to reach (ADR 0188).
    channel: Option<mcp::Channel>,
    /// What the channel queued since the last frame: the frame answers it before anything else.
    mailbox: Option<mcp::Mailbox>,
    /// The calls taken off the mailbox and not answered yet.
    ///
    /// A frame owns the list while it answers it, because an answer borrows the document the call is
    /// about; the queue itself is the channel's.
    queued: Vec<mcp::Pending>,
    /// The number of the frame the window is drawing, counted from one.
    ///
    /// The request path names it when it answers a call, so a person reading the log can tell which
    /// frame landed what an agent asked for — the frame a call waits for is the one that shows it
    /// (X111).
    frames: u64,
    /// Whether the assistant panel is on screen.
    ///
    /// The panel is one window over the workspace, so whether it is up, where it sits and how wide
    /// it is are the shell's; what it says is the active tab's ([`Document::chat`]). The header's
    /// cell and `Ctrl+J` are one act and both write this flag (X106, ADR 0222, J24).
    assistant_open: bool,
    /// The assistant's last interface action: its live highlight, event log and target rectangles
    /// (J37). Window view state: never a document field and never an undo entry.
    assistant_ui: assistant_ui::AssistantUi,
    /// A field whose keyboard focus waits for the next frame's widgets to be drawn (J37).
    pending_focus: Option<mcp::UiField>,
    /// The last completed frame's registered UI targets (U245); view state only.
    ui_targets: Vec<ui::Target>,
    /// The material window: the workshop's render materials and the one record it edits (Y14).
    ///
    /// It is a floating tool of the shell, opened from the render place, so it outlives a tab switch
    /// exactly as the render place does; the library it shows is the one every tab draws with.
    material_window: ui::material_window::MaterialWindow,
    /// The prototype window: the workshop's record library, its card and its authoring form (Q3).
    prototype_window: ui::prototype_window::PrototypeWindow,
    /// What the open documents say about the library: the nodes that name each record, and the ids
    /// they name that the library no longer holds.
    ///
    /// Derived, never stored in a document: it is what the window lists, and it is rebuilt only when
    /// a revision or a library snapshot moved, because a frame never walks a tree (`AGENTS.md` §2).
    material_use: ui::material_window::Use,
    /// The revision and library version of every tab the map above was built from.
    material_use_key: Vec<(u64, u64)>,
    /// The decor picture of the record the window edits, decoded once per record and path.
    material_preview: Option<(materials::MaterialId, String, egui::ColorImage)>,
    /// The selected texture asset's decoded picture, with the token the window caches it under (U202).
    texture_preview: Option<(String, egui::ColorImage)>,
    /// A number bumped whenever `texture_preview` is decoded, so the window re-uploads it once.
    texture_preview_token: u64,
    /// The texture a replace-file picker in flight is replacing, when one is open (U202).
    pick_texture_replace: Option<String>,
    /// The small decor pictures the material list chips draw, decoded once per record and path.
    material_thumbnails: HashMap<(u32, String), egui::ColorImage>,
    /// The small texture pictures the Textures tab gallery draws, decoded once per source and path.
    texture_thumbnails: HashMap<(usize, String), egui::ColorImage>,
    /// The 3D preview worker and its newest picture.
    material_preview_3d: material_preview::Preview,
    /// Whether the picture picker in flight is asking for a normal map rather than a decor.
    pick_normal: bool,
    pick_texture: bool,
    /// Whether the picture picker in flight is asking for a Light's emission mask (U201).
    pick_mask: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Result<Self, String> {
        let render_state = cc
            .wgpu_render_state
            .clone()
            .ok_or_else(|| format!("{} requires the wgpu renderer", theme::PRODUCT_NAME))?;
        let settings_store = SettingsStore::for_workspace();
        let loaded = settings_store.load();
        let (preference, preset, accent) = loaded.settings.install_args();
        theme::install_with(&cc.egui_ctx, preference, preset, accent);
        cc.egui_ctx.set_zoom_factor(ui_scale::factor(loaded.settings.appearance.ui_scale));
        let standards_store = StandardsStore::beside(&settings_store);
        let standards = standards_store.load();
        Self::compose(&cc.egui_ctx, Some(render_state), settings_store, loaded, standards_store, standards)
    }

    /// Composes the window around the workshop's directory: the rows a session starts from, and the
    /// worker that reloads them when the folder changes underneath the editor.
    ///
    /// The folder is read once, on the startup path, and watched from there: the stamp is taken
    /// before the snapshot, so a write that lands between them is a reload and not a lost edit. A
    /// directory that could not be read keeps the starter rows and says so in the status bar, which
    /// is the one place the window reports a workspace-level failure.
    fn compose(
        ctx: &egui::Context,
        render_state: Option<egui_wgpu::RenderState>,
        settings_store: SettingsStore,
        loaded: crate::settings_store::Loaded,
        standards_store: StandardsStore,
        standards: crate::settings_store::StandardsLoaded,
    ) -> Result<Self, String> {
        // The first run writes the file a workshop then edits by hand: a shop that never stated its
        // numbers has no other place to find out that they are a file at all (O2).
        if let Err(reason) = standards_store.ensure_file() {
            log::warn!("the workshop standards could not be written beside the settings: {reason}");
        }
        let root = settings_store.catalogue_root();
        let start = catalogue_watch::open(root.as_deref());
        let catalogue_watch = catalogue_watch::Watch::start(root, start.revision);
        let store = settings_store.materials();
        let materials = materials_watch::open(store.as_ref());
        let materials_watch = materials_watch::Watch::start(store, materials.revision);
        let (interior, interior_refusal) = match settings_store.interior() {
            Some(store) => match store.read() {
                Ok(library) => (Arc::new(library), None),
                Err(error) => (Arc::new(catalog::InteriorLibrary::empty()), Some(error.to_string())),
            },
            None => (Arc::new(catalog::InteriorLibrary::empty()), None),
        };
        let (prototypes, prototype_refusal) = match settings_store.prototypes() {
            Some(store) => match store.read() {
                Ok(library) => (Arc::new(library), None),
                Err(error) => (Arc::new(catalog::PrototypeLibrary::built_in()), Some(error.to_string())),
            },
            None => (Arc::new(catalog::PrototypeLibrary::built_in()), None),
        };
        let (skill_cards, skill_card_refusal) = match settings_store.skill_cards() {
            Some(store) => match store.read() {
                Ok(library) => (Arc::new(library), None),
                Err(error) => (Arc::new(catalog::SkillCardLibrary::empty()), Some(error.to_string())),
            },
            None => (Arc::new(catalog::SkillCardLibrary::empty()), None),
        };
        let session = empty_session_with(start.catalogue)?
            .with_interior(interior)
            .with_prototypes(prototypes)
            .with_skill_cards(skill_cards)
            .with_materials(materials.library)
            .with_profile(standards.standards.profile.clone());
        let watching = Watching { catalogue: catalogue_watch, materials: materials_watch };
        let session_store = mcp::SessionStore::discover();
        let mut app = Self::build(
            ctx,
            render_state,
            loaded,
            standards,
            session,
            Stores { settings_store, standards_store, watching, sessions: session_store },
        )?;
        app.apply_channel(ctx);
        if let Some(refusal) = start.refusal {
            log::warn!("the workshop directory could not be read; the starter rows are in use: {refusal}");
            app.failed(refusal);
        }
        if let Some(refusal) = materials.refusal {
            app.apply_library_refusal(Some(refusal));
        }
        if let Some(refusal) = interior_refusal {
            log::warn!("the interior asset library could not be read; it opens empty: {refusal}");
            app.failed(refusal);
        }
        if let Some(refusal) = prototype_refusal {
            log::warn!("the prototype library could not be read; the built-ins are in use: {refusal}");
            app.failed(refusal);
        }
        if let Some(refusal) = skill_card_refusal {
            log::warn!("the skill card library could not be read; no cards are in use: {refusal}");
            app.failed(refusal);
        }
        Ok(app)
    }

    /// Shows a refused workshop material library: an older schema this build can convert keeps its
    /// upgrade offer on the material window and names the condition in the status bar, without
    /// opening the window on its own; opening Materials shows the banner and the two explicit ways
    /// forward — upgrade and keep the old bytes, or keep the standard set (ADR 0325, ADR 0306).
    fn apply_library_refusal(&mut self, refusal: Option<materials_watch::Refusal>) {
        let Some(refusal) = refusal else {
            return;
        };
        self.show_library_refusal(refusal);
    }

    /// The one host for a refused workshop library, at the start and when the watcher meets one.
    fn show_library_refusal(&mut self, refusal: materials_watch::Refusal) {
        log::warn!("the workshop material library could not be read; no material is named: {}", refusal.sentence);
        if let Some(upgrade) = refusal.upgrade {
            self.material_window.offer_upgrade(ui::material_window::UpgradeOffer {
                path: upgrade.path,
                found: upgrade.found,
                expected: upgrade.expected,
                backup: upgrade.backup,
            });
            let lang = self.settings.appearance.language.lang();
            self.failed(text::Message::MaterialsUpgradeNeedsAct.text(lang).to_owned());
        } else {
            self.failed(refusal.sentence);
        }
    }

    /// Builds the application without a window and without a GPU.
    ///
    /// A test's [`egui::Context`] stands in for the window and `settings_path` for the workspace
    /// file, so the real frame runs against the real interface while nothing is drawn into and no
    /// file in the user's config directory is read or written (U77).
    #[cfg(test)]
    fn headless(
        ctx: &egui::Context,
        settings_path: std::path::PathBuf,
        settings: Settings,
        session: engine::Session,
    ) -> Result<Self, String> {
        Self::test_app(ctx, None, settings_path, settings, session)
    }

    /// Builds the application for a test: no window, and a GPU only when one was handed over.
    ///
    /// A headless frame test passes `None` and draws no scene image; a shot passes a device and
    /// queue with no surface, so the real viewport renders into its target and egui paints the same
    /// interface a window would show, offscreen (U77, U81).
    #[cfg(test)]
    fn test_app(
        ctx: &egui::Context,
        render_state: Option<egui_wgpu::RenderState>,
        settings_path: std::path::PathBuf,
        settings: Settings,
        session: engine::Session,
    ) -> Result<Self, String> {
        let (preference, preset, accent) = settings.install_args();
        theme::install_with(ctx, preference, preset, accent);
        ctx.set_zoom_factor(ui_scale::factor(settings.appearance.ui_scale));
        let loaded = crate::settings_store::Loaded { settings, notice: None };
        let settings_store = SettingsStore::at(settings_path.clone());
        // The standards beside the test's own settings file: a test plants the file it wants the
        // shell to read, and never touches the developer's own (O2).
        let standards_store = StandardsStore::beside(&settings_store);
        let standards = standards_store.load();
        let session = session.with_profile(standards.standards.profile.clone());
        let interior = match settings_store.interior() {
            Some(store) => store.read().map(Arc::new).unwrap_or_else(|_| Arc::new(catalog::InteriorLibrary::empty())),
            None => Arc::new(catalog::InteriorLibrary::empty()),
        };
        let session = if session.interior().is_empty() { session.with_interior(interior) } else { session };
        let prototypes = match settings_store.prototypes() {
            Some(store) => {
                store.read().map(Arc::new).unwrap_or_else(|_| Arc::new(catalog::PrototypeLibrary::built_in()))
            }
            None => Arc::new(catalog::PrototypeLibrary::built_in()),
        };
        let session = session.with_prototypes(prototypes);
        let skill_cards = match settings_store.skill_cards() {
            Some(store) => store.read().map(Arc::new).unwrap_or_else(|_| Arc::new(catalog::SkillCardLibrary::empty())),
            None => Arc::new(catalog::SkillCardLibrary::empty()),
        };
        let session = session.with_skill_cards(skill_cards);
        // A test drives the same worker the window drives, over the folder beside its own settings
        // file. The stamp is taken now, so the folder the test wrote before it built the shell is
        // the state the shell starts from and only a later write is a reload (O5).
        let root = settings_store.catalogue_root();
        let directory = catalogue_watch::Watch::start(root.clone(), catalogue_watch::open(root.as_deref()).revision);
        // The library beside the test's own settings file, watched the same way the window watches
        // the workshop's: a test that replaces a picture drives the same reload path (Y8).
        let store = settings_store.materials();
        let start = materials_watch::open(store.as_ref());
        let session =
            if session.materials().is_empty() { session.with_materials(start.library.clone()) } else { session };
        let materials = materials_watch::Watch::start(store.clone(), start.revision);
        let session_store = mcp::SessionStore::at(
            settings_path
                .parent()
                .map(|folder| folder.join("assistant-sessions"))
                .unwrap_or_else(|| std::env::temp_dir().join("z3l-test-assistant-sessions")),
        );
        let mut app = Self::build(
            ctx,
            render_state,
            loaded,
            standards,
            session,
            Stores {
                settings_store,
                standards_store,
                watching: Watching { catalogue: directory, materials },
                sessions: session_store,
            },
        )?;
        app.apply_library_refusal(start.refusal);
        Ok(app)
    }

    /// Composes the shell around one document, one workspace and, when the window has one, its GPU.
    ///
    /// This is the one place the window and a headless test part ways: everything below it — the
    /// frame, the chrome, the keys, the documents — runs the same code (U77).
    fn build(
        ctx: &egui::Context,
        render_state: Option<egui_wgpu::RenderState>,
        loaded: crate::settings_store::Loaded,
        standards: crate::settings_store::StandardsLoaded,
        session: engine::Session,
        stores: Stores,
    ) -> Result<Self, String> {
        let settings = loaded.settings;
        let Stores { settings_store, standards_store, watching, sessions: session_store } = stores;
        let shell = Shell {
            panels: Panels::from_settings(&settings.panels),
            colors: theme::scene_colors(ctx.theme()),
            // The axes switch is the workspace's habit: a shop that works on turned bodies opens
            // with the piece's own axes (U152).
            orientation: settings.gizmo.orientation,
            ..Shell::default()
        };
        let document = Document::new(
            render_state.as_ref(),
            &settings,
            &shell,
            plan_mode(session),
            PreservedSections::new(),
            settings_store.parts(),
        )?;
        let asset_packages = settings_store
            .catalogue_root()
            .map(|root| catalog::FolderSource::at(root).packages().unwrap_or_default())
            .unwrap_or_default();
        let mut app = Self {
            tabs: Tabs::new(document),
            render_state,
            shell,
            settings,
            settings_store,
            session_store,
            watching,
            asset_packages,
            settings_section: SettingsSection::default(),
            assistant_models: model_list::Models::default(),
            settings_open: false,
            home_open: false,
            palette: Palette::new(),
            product_card: ProductCard::new(),
            render_camera_card: ui::CameraCard::default(),
            settings_notice: standards.notice.or(loaded.notice),
            standards: standards.standards,
            standards_store,
            picker: Picker::new(),
            pick_tab: None,
            scene_reader: crate::opening::disk_reader(),
            opening: None,
            pending_question: None,
            mesh_export: None,
            pending_mesh_export: None,
            quit_requested: false,
            pending_render: false,
            overlay_tab: None,
            channel: None,
            mailbox: None,
            queued: Vec::new(),
            frames: 0,
            assistant_open: false,
            assistant_ui: assistant_ui::AssistantUi::default(),
            pending_focus: None,
            ui_targets: Vec::new(),
            material_window: ui::material_window::MaterialWindow::new(),
            prototype_window: ui::prototype_window::PrototypeWindow::new(),
            material_use: ui::material_window::Use::default(),
            material_use_key: Vec::new(),
            material_preview: None,
            texture_preview: None,
            texture_preview_token: 0,
            pick_texture_replace: None,
            material_thumbnails: HashMap::new(),
            texture_thumbnails: HashMap::new(),
            material_preview_3d: material_preview::Preview::new(),
            pick_normal: false,
            pick_texture: false,
            pick_mask: false,
        };
        let store = app.session_store.clone();
        let lang = app.settings.appearance.language.lang();
        {
            let document = app.tabs.active_mut();
            let path = document.path().map(std::path::Path::to_path_buf);
            document.chat.apply_sessions(store);
            document.chat.set_project_path(path.as_deref());
            document.chat.apply_limits(&app.settings.assistant);
            document.chat.restore_last(lang);
            document.chat.start_startup_prune();
        }
        Ok(app)
    }

    /// The active tab's assistant state: the conversation, the backend and the turn.
    ///
    /// Every door the assistant panel has reads the tab that is in front, so a message is always
    /// the front scene's and never a neighbour's (J24).
    fn chat(&self) -> &crate::chat::Chat {
        &self.tabs.active().chat
    }

    /// The active tab's assistant state, mutably.
    fn chat_mut(&mut self) -> &mut crate::chat::Chat {
        &mut self.tabs.active_mut().chat
    }

    /// Runs the scene check and opens/highlights the Findings list: the explicit Check scene
    /// action, its header button, key and assistant button all land here (U249).
    fn check_scene(&mut self) {
        let document = self.tabs.active_mut();
        document.last_error = None;
        document.session.resolve_instances();
        document.chat.check_findings(&document.session);
        let nodes = document.chat.primary_finding_nodes();
        if !nodes.is_empty() {
            document.editor.select_nodes(nodes);
            if let Err(error) = document.sync_selection() {
                document.last_error = Some(error);
            }
            document.find_in_tree();
            self.shell.panels.reveal_scene();
        }
        self.assistant_open = true;
        self.assistant_ui.clear();
    }

    /// Shows the assistant panel, or puts it away without touching any tab's conversation.
    ///
    /// The header's cell and `Ctrl+J` are one act, so both ask here rather than each writing the
    /// flag: a panel that opens from two doors and closes from one is the drift the inventory ends
    /// (X106, ADR 0222). Opening asks the panel for the caret: a person who opens a field means to
    /// type into it, and the panel is one field and one turn (X122).
    fn toggle_assistant(&mut self) {
        self.assistant_open = !self.assistant_open;
        if self.assistant_open {
            self.chat_mut().focus_field();
        }
    }

    /// Reports a failure in the active tab's status bar.
    ///
    /// An error is the tab's: a scene that could not be evaluated says so on its own status bar and
    /// leaves the neighbours alone.
    fn failed(&mut self, error: String) {
        self.tabs.active_mut().last_error = Some(error);
    }

    /// Draws the material window and performs the one act it asked for (Y14).
    ///
    /// The window writes nothing: an act is filed here — the record goes into the workspace library,
    /// the whole library is written through its own store and a fresh catalog is swapped into every
    /// tab — and a refusal goes back into the window, which keeps the fields the person typed. An
    /// external library is a folder the file manager chose and a connection written beside
    /// `library.json`; a standard record is read-only until it is copied into the workspace.
    /// Draws the prototype window and performs the one act it asked for (Q3/Q4).
    fn prototype_window_frame(&mut self, ctx: &egui::Context) {
        if !self.prototype_window.is_open() {
            return;
        }
        let library = self.tabs.active().session.prototypes_shared();
        let skill_cards = self.tabs.active().session.skill_cards_shared();
        let catalogue = self.tabs.active().session.catalogue_shared();
        let lang = self.settings.appearance.language.lang();
        let Some(act) = self.prototype_window.show(ctx, &library, &skill_cards, &catalogue, lang) else {
            return;
        };
        let _ = self.apply_prototype_act(act, lang);
    }

    /// Performs one prototype-window act, mirroring every refusal in the window and status bar.
    fn apply_prototype_act(&mut self, act: ui::prototype_window::Act, lang: text::Lang) -> Result<(), String> {
        match act {
            ui::prototype_window::Act::Save(prototype) => {
                let Some(store) = self.settings_store.prototypes() else {
                    let sentence = text::Message::PrototypesInvalid.with(lang, ["no workspace folder for prototypes"]);
                    self.prototype_window.refused(sentence.clone());
                    self.failed(sentence.clone());
                    return Err(sentence);
                };
                if let Err(error) = store.save(&prototype) {
                    let sentence = error.to_string();
                    self.prototype_window.refused(sentence.clone());
                    self.failed(sentence.clone());
                    return Err(sentence);
                }
                match store.read() {
                    Ok(library) => {
                        let library = Arc::new(library);
                        for (_, document) in self.tabs.iter_mut() {
                            document.set_prototypes(Arc::clone(&library));
                        }
                        self.prototype_window.saved(&prototype.id);
                        Ok(())
                    }
                    Err(error) => {
                        let sentence = error.to_string();
                        self.prototype_window.refused(sentence.clone());
                        self.failed(sentence.clone());
                        Err(sentence)
                    }
                }
            }
            ui::prototype_window::Act::Instantiate { prototype, mechanism, parameters } => {
                let mut params = serde_json::Map::new();
                let parent = {
                    let document = self.tabs.active();
                    document.session.active_product().unwrap_or_else(|| document.session.project().root().id())
                };
                params.insert("parent".to_owned(), serde_json::Value::from(parent.get()));
                params.insert("prototype".to_owned(), serde_json::Value::from(prototype.clone()));
                if let Some(item) = mechanism {
                    params.insert("mechanism".to_owned(), serde_json::Value::from(item.to_string()));
                }
                if !parameters.is_empty() {
                    match serde_json::to_value(&parameters) {
                        Ok(value) => {
                            params.insert("parameters".to_owned(), value);
                        }
                        Err(error) => {
                            let sentence = error.to_string();
                            self.prototype_window.refused(sentence.clone());
                            self.failed(sentence.clone());
                            return Err(sentence);
                        }
                    }
                }
                let result = self.tabs.active_mut().instantiate_prototype(&serde_json::Value::Object(params));
                match result {
                    Ok(()) => {
                        self.tabs.active_mut().last_error = None;
                        Ok(())
                    }
                    Err(error) => {
                        self.prototype_window.refused(error.clone());
                        self.failed(error.clone());
                        Err(error)
                    }
                }
            }
            ui::prototype_window::Act::BuildCard { card } => {
                let parent = {
                    let document = self.tabs.active();
                    document.session.active_product().unwrap_or_else(|| document.session.project().root().id())
                };
                let params = serde_json::json!({"parent": parent, "card": card});
                let result = self.tabs.active_mut().build_skill_card(&params);
                match result {
                    Ok(()) => {
                        self.tabs.active_mut().last_error = None;
                        Ok(())
                    }
                    Err(error) => {
                        self.prototype_window.refused(error.clone());
                        self.failed(error.clone());
                        Err(error)
                    }
                }
            }
        }
    }

    fn material_window_frame(&mut self, ctx: &egui::Context) {
        let outcome = self.shell.material_pick_outcome.take();
        if !self.material_window.is_open() {
            self.shell.material_pick = None;
            return;
        }
        let repainted = self.material_preview_3d.poll();
        if let Some(refusal) = self.material_preview_3d.take_error() {
            self.material_window.refused(refusal);
        }
        let _ = repainted;
        let library = self.tabs.active().session.materials_shared();
        if let Some(outcome) = outcome {
            let lang = self.settings.appearance.language.lang();
            match outcome {
                MaterialPickOutcome::Assigned { node, material } => {
                    let material_name =
                        library.get(material).map(|record| record.name().to_owned()).unwrap_or_default();
                    let node_name = self
                        .tabs
                        .active()
                        .session
                        .project()
                        .node(node)
                        .map(|node| node.name().to_owned())
                        .unwrap_or_default();
                    self.material_window.assigned(&material_name, &node_name, lang);
                }
                MaterialPickOutcome::Refused(sentence) => self.material_window.refused(sentence),
            }
        }
        self.refresh_material_use(&library);
        self.refresh_material_thumbnails(&library);
        self.refresh_texture_thumbnails(&library);
        self.refresh_material_preview(&library);
        self.refresh_texture_preview(&library);
        let render = self.material_preview_3d.shown();
        let selected_texture = self.material_window.texture_selected().map(str::to_owned);
        let texture = match (selected_texture.as_deref(), self.texture_preview.as_ref()) {
            (Some(path), Some((held, image))) if path == held => {
                Some(ui::material_window::TexturePreview { path, token: self.texture_preview_token, image })
            }
            _ => None,
        };
        let preview = match (self.material_preview.as_ref(), render) {
            (Some((material, picture, image)), render) => Some(ui::material_window::Preview {
                material: *material,
                picture,
                image: Some(image),
                render: render.map(|(token, image)| ui::material_window::PreviewRender { token, image }),
            }),
            (None, Some(render)) => self.material_window.editing().map(|material| ui::material_window::Preview {
                material,
                picture: "",
                image: None,
                render: Some(ui::material_window::PreviewRender { token: render.0, image: render.1 }),
            }),
            (None, None) => None,
        };
        let act = ui::material_window::show(
            ctx,
            &mut self.material_window,
            library.as_ref(),
            &self.material_use,
            preview,
            texture,
        );
        if self.material_window.is_open() {
            if let Some(rect) = self.material_window.last_rect() {
                self.assistant_ui.remember_rect("ui.surface.materials", rect);
            }
            if let Some(rect) = self.material_window.material_rect() {
                self.assistant_ui.remember_rect("ui.materials.material", rect);
            } else {
                self.assistant_ui.remember_rect("ui.materials.material", egui::Rect::NOTHING);
            }
        } else {
            self.assistant_ui.remember_rect("ui.surface.materials", egui::Rect::NOTHING);
            self.assistant_ui.remember_rect("ui.materials.material", egui::Rect::NOTHING);
        }
        match act {
            Some(ui::material_window::Act::Set(material)) => self.file_material(*material),
            Some(ui::material_window::Act::Remove(material)) => self.remove_material(material),
            Some(ui::material_window::Act::Pick(_)) => self.ask_for_picture(ctx, false),
            Some(ui::material_window::Act::PickNormal(_)) => self.ask_for_picture(ctx, true),
            Some(ui::material_window::Act::PickMask(_)) => self.ask_for_mask(ctx),
            Some(ui::material_window::Act::ImportTexture) => self.ask_for_texture(ctx),
            Some(ui::material_window::Act::GenerateTexture { target, settings, material, direction }) => {
                self.generate_material_texture(&target, settings, material, direction);
            }
            Some(ui::material_window::Act::ReplaceTexture { path }) => self.ask_for_texture_replace(ctx, &path),
            Some(ui::material_window::Act::DuplicateTexture { path }) => self.duplicate_material_texture(&path),
            Some(ui::material_window::Act::DeleteTexture { path }) => self.delete_material_texture(&path),
            Some(ui::material_window::Act::CreateFolder { parent, name }) => {
                self.create_material_folder(&parent, &name);
            }
            Some(ui::material_window::Act::KeepStandard) => {
                let lang = self.settings.appearance.language.lang();
                let sentence = text::Message::MaterialsUpgradeNeedsAct.text(lang);
                for (_, document) in self.tabs.iter_mut() {
                    if document.last_error.as_deref() == Some(sentence) {
                        document.last_error = None;
                    }
                }
            }
            Some(ui::material_window::Act::ConnectLibrary) => self.ask_for_library(ctx),
            Some(ui::material_window::Act::Disconnect(path)) => self.disconnect_library(&path),
            Some(ui::material_window::Act::Duplicate(material)) => self.duplicate_material(material),
            Some(ui::material_window::Act::ResetStandard(material)) => self.reset_standard_material(material),
            Some(ui::material_window::Act::UpgradeLibrary) => self.upgrade_library(ctx),
            Some(ui::material_window::Act::SaveProceduralMap { name, emboss }) => {
                self.save_procedural_map(&name, &emboss);
            }
            Some(ui::material_window::Act::DeleteProceduralMap { name }) => {
                self.delete_procedural_map(&name);
            }
            Some(ui::material_window::Act::MoveMaterial { id, folder }) => {
                self.move_material(id, &folder);
            }
            Some(ui::material_window::Act::RenameFolder { library, from, to }) => {
                self.rename_material_folder(library, &from, &to);
            }
            Some(ui::material_window::Act::RenameLibrary { path, name }) => {
                self.rename_material_library(&path, &name);
            }
            Some(ui::material_window::Act::RenameMaterial { id, name }) => {
                self.rename_material_record(id, &name);
            }
            Some(ui::material_window::Act::RenameTexture { from, name }) => {
                self.rename_material_texture(&from, &name);
            }
            Some(ui::material_window::Act::SaveLibraryAs) => self.ask_save_material_package(ctx),
            Some(ui::material_window::Act::ExportArchive) => self.ask_export_material_archive(ctx),
            Some(ui::material_window::Act::ImportArchive) => self.ask_import_material_archive(ctx),
            Some(ui::material_window::Act::PickPreviewModel) => self.ask_for_preview_model(ctx),
            None => {}
        }
        // The preview's view state: shape, environment, model, resolution, live/pause, render once
        // and pin. The pinned preview keeps the material it showed while another is chosen (U203).
        let draft = self.material_window.draft();
        let pinned = self.material_window.preview_pinned();
        let shown_material = if pinned { self.material_preview_3d.shown_material().cloned() } else { None };
        let material = shown_material.as_ref().or(draft.as_ref());
        let render_once = self.material_window.take_render_once();
        let live = self.material_window.preview_live();
        if live || render_once {
            let mut spec = material_preview::PreviewSpec::at_resolution(self.material_window.preview_resolution());
            spec.view = self.material_window.preview_view();
            spec.shape = self.material_window.preview_shape();
            spec.environment = self.material_window.preview_environment();
            spec.model = self.material_window.preview_model().clone();
            spec.samples = self.material_window.preview_samples();
            spec.exposure = self.material_window.preview_exposure();
            spec.model_turn = self.material_window.preview_model_turn();
            self.material_preview_3d.request(
                ctx,
                self.render_state.as_ref(),
                material,
                Some(&library),
                &spec,
                render_once,
            );
        }
    }

    /// Decodes one small picture per decor record so the list chip shows the material, not its
    /// base colour alone.
    fn refresh_material_thumbnails(&mut self, library: &materials::Catalog) {
        enum Wanted {
            Decor,
            Normal,
            Mask,
        }
        let draft = self.material_window.draft();
        let mut records: Vec<&materials::Material> = Vec::new();
        if let Some(draft) = draft.as_ref() {
            records.push(draft);
        }
        records.extend(library.records());
        for record in records {
            // The decor and normal-map pictures of a Surface and the emission mask of a Light.
            let mut wanted: Vec<(String, Wanted)> = Vec::new();
            if let Some(base) = record.base() {
                if let Some(decor) = base.decor() {
                    wanted.push((decor.picture().to_owned(), Wanted::Decor));
                }
                if let Some(normal) = base.normal_map() {
                    wanted.push((normal.picture().to_owned(), Wanted::Normal));
                }
            }
            if let Some(mask) = record.light_block().and_then(materials::Light::mask) {
                wanted.push((mask.to_owned(), Wanted::Mask));
            }
            for (path, kind) in wanted {
                let key = (record.id().get(), path.clone());
                if self.material_thumbnails.contains_key(&key) {
                    continue;
                }
                let decoded = match kind {
                    Wanted::Decor => library.picture(record),
                    Wanted::Normal => library.normal_picture(record),
                    Wanted::Mask => library.mask_picture(record),
                };
                match decoded {
                    Ok(Some(decoded)) => {
                        let size = [decoded.width() as usize, decoded.height() as usize];
                        let full = egui::ColorImage::from_rgba_unmultiplied(size, decoded.rgba8());
                        let small = material_preview::thumbnail(&full, 24);
                        let preview = material_preview::thumbnail_fit(&full, ui::material_window::PICTURE_PREVIEW_SIDE);
                        self.material_window.thumbnail(record.id(), &path, small.clone());
                        self.material_window.preview_picture(record.id(), &path, preview);
                        self.material_thumbnails.insert(key, small);
                    }
                    Ok(None) => {}
                    Err(refusal) => log::warn!("the picture of material {} could not be read: {refusal}", record.id()),
                }
            }
        }
    }

    /// Decodes one small picture per texture asset so every card of the Textures tab shows the
    /// picture itself, not its name alone (U204).
    fn refresh_texture_thumbnails(&mut self, library: &materials::Catalog) {
        for asset in library.texture_assets() {
            let key = (asset.source(), asset.path().to_owned());
            if self.texture_thumbnails.contains_key(&key) {
                continue;
            }
            match library.texture_picture(asset.source(), asset.path()) {
                Ok(Some(picture)) => {
                    let size = [picture.width() as usize, picture.height() as usize];
                    let full = egui::ColorImage::from_rgba_unmultiplied(size, picture.rgba8());
                    let small = material_preview::thumbnail_fit(&full, ui::material_window::TEXTURE_THUMBNAIL_SIDE);
                    self.material_window.texture_thumbnail(asset.source(), asset.path(), small.clone());
                    self.texture_thumbnails.insert(key, small);
                }
                Ok(None) => {}
                Err(refusal) => log::warn!("the texture {} could not be read: {refusal}", asset.path()),
            }
        }
    }

    /// Rebuilds what the documents say about the library, when a revision or a snapshot moved.
    ///
    /// The map is the window's list of users and of ids that are gone; it is derived, so it is rebuilt
    /// only when something it is derived from changed, and never on a frame that changed nothing.
    fn refresh_material_use(&mut self, library: &materials::Catalog) {
        let mut key: Vec<(u64, u64)> = vec![(self.tabs.active_id().0, 0)];
        key.extend(
            self.tabs.iter().map(|(_, document)| {
                (document.session.project().revision().get(), document.session.materials_version())
            }),
        );
        if key == self.material_use_key {
            return;
        }
        let mut used = ui::material_window::Use::default();
        for (_, document) in self.tabs.iter() {
            for (reference, nodes) in document.session.project().nodes_by_material() {
                let Some(material) = materials::MaterialId::new(reference.get()) else {
                    continue;
                };
                let users = used.named.entry(material).or_default();
                users.extend(nodes.into_iter().map(|(_, name)| name.to_owned()));
            }
        }
        used.missing = used.named.keys().copied().filter(|id| library.get(*id).is_none()).collect();
        let active = self.tabs.active();
        let mut collect = |project: &model::Project| {
            for (reference, _) in project.nodes_by_material() {
                if let Some(material) = materials::MaterialId::new(reference.get()) {
                    used.scene.insert(material);
                }
            }
        };
        collect(active.session.project());
        for id in active.session.project().query(&model::NodeQuery::any().with_kind(model::StructuralKind::Instance)) {
            if let Some(document) = active.session.instances().document(id) {
                collect(document);
            }
        }
        self.material_use = used;
        self.material_use_key = key;
    }

    /// Decodes the picture the record in the fields is faced with, for the swatch.
    ///
    /// One picture per record and per path: a scan a shop replaced is the path's own new picture, and
    /// a record the window leaves takes its picture with it. `ui` never reads a file, so the decode
    /// is here, beside every other read of the library's folder (ADR 0244).
    fn refresh_material_preview(&mut self, library: &materials::Catalog) {
        let Some(editing) = self.material_window.editing() else {
            self.material_preview = None;
            return;
        };
        let draft = self.material_window.draft();
        let Some(record) = draft.as_ref().or_else(|| library.get(editing)) else {
            self.material_preview = None;
            return;
        };
        let Some(picture) = record.base().and_then(materials::Base::decor).map(|decor| decor.picture().to_owned())
        else {
            self.material_preview = None;
            return;
        };
        if self.material_preview.as_ref().is_some_and(|(held, path, _)| *held == editing && *path == picture) {
            return;
        }
        self.material_preview = None;
        match library.picture(record) {
            Ok(Some(decoded)) => {
                let size = [decoded.width() as usize, decoded.height() as usize];
                let image = egui::ColorImage::from_rgba_unmultiplied(size, decoded.rgba8());
                let key = (editing.get(), picture.clone());
                if !self.material_thumbnails.contains_key(&key) {
                    let small = material_preview::thumbnail(&image, 24);
                    self.material_window.thumbnail(editing, &picture, small.clone());
                    self.material_thumbnails.insert(key, small);
                }
                let preview = material_preview::thumbnail_fit(&image, ui::material_window::PICTURE_PREVIEW_SIDE);
                self.material_window.preview_picture(editing, &picture, preview);
                self.material_preview = Some((editing, picture, image));
            }
            Ok(None) => {}
            Err(refusal) => {
                log::warn!("the decor of material {editing} could not be read: {refusal}");
                self.material_window.refused(refusal.to_string());
            }
        }
    }

    /// Generates one procedural texture through the shared material operation and refreshes the
    /// window: the new file is selected and an attached decor refreshes the editing Surface (Y30).
    fn generate_material_texture(
        &mut self,
        target: &str,
        settings: materials::TextureSettings,
        material: Option<materials::MaterialId>,
        direction: Option<units::Degrees>,
    ) {
        let workshop = self.material_workshop();
        let outcome = workshop.execute(&materials::MaterialRequest::TextureGenerate {
            target: Some(target.to_owned()),
            settings,
            material: material.map(materials::MaterialId::get),
            direction,
            replace: false,
            dry_run: false,
        });
        let Some(outcome) = self.material_outcome(outcome) else { return };
        let sentence = outcome.sentence.clone();
        if let Some(record) = outcome.material.as_ref() {
            self.material_window.record_attached(record);
        }
        if let Some(path) = outcome.texture.clone() {
            self.material_window.texture_added(path);
        }
        self.material_window.informed(sentence);
    }

    /// The workshop material layer, over the folder beside the settings file (J34).
    fn material_workshop(&self) -> materials::Workshop {
        materials::Workshop::new(self.settings_store.materials())
    }

    /// Installs a fresh catalog snapshot after a shared operation changed the library, or reports
    /// the operation's refusal in the window.
    fn material_outcome(
        &mut self,
        outcome: Result<materials::Outcome, materials::OpError>,
    ) -> Option<materials::Outcome> {
        match outcome {
            Ok(outcome) => {
                if outcome.changed && !outcome.dry_run {
                    let Some(store) = self.settings_store.materials() else { return Some(outcome) };
                    match materials::Catalog::open(Some(&store)) {
                        Ok(catalog) => {
                            self.install_materials(Arc::new(catalog));
                        }
                        Err(refusal) => {
                            self.material_window.refused(refusal.to_string());
                            return None;
                        }
                    }
                }
                Some(outcome)
            }
            Err(refusal) => {
                self.material_window.refused(refusal.to_string());
                None
            }
        }
    }

    /// Files one record into the workspace library through the shared operation layer (J34).
    fn file_material(&mut self, material: materials::Material) {
        if !self.tabs.active().session.materials().is_editable(material.id()) {
            self.material_window
                .refused(text::Message::MaterialsReadOnly.text(self.settings.appearance.language.lang()));
            return;
        }
        let workshop = self.material_workshop();
        let outcome = workshop.save_record(&material, false);
        if self.material_outcome(outcome).is_some() {
            self.material_window.filed(material.id());
        }
    }

    /// Removes the workspace override of a standard record and selects the embedded default again.
    fn reset_standard_material(&mut self, material: materials::MaterialId) {
        if !self.tabs.active().session.materials().overridden(material) {
            return;
        }
        let workshop = self.material_workshop();
        let outcome =
            workshop.execute(&materials::MaterialRequest::ResetStandard { id: material.get(), dry_run: false });
        if self.material_outcome(outcome).is_some() {
            let library = self.tabs.active().session.materials_shared();
            if let Some(record) = library.get(material).cloned() {
                self.material_window.select(&record);
                self.material_preview = None;
            }
        }
    }

    /// Removes one record of the workspace library, leaving every reference in the documents.
    fn remove_material(&mut self, material: materials::MaterialId) {
        if !self.tabs.active().session.materials().is_editable(material) {
            return;
        }
        let workshop = self.material_workshop();
        let mut outcome = workshop.execute(&materials::MaterialRequest::Delete { id: material.get(), dry_run: false });
        if matches!(outcome, Err(materials::OpError::Missing { .. })) {
            // A session snapshot that has not reached disk yet (a headless or test window) still
            // deletes through the same validated write, using the snapshot the window shows.
            let session_workspace =
                self.tabs.active().session.materials().workspace_library().cloned().unwrap_or_default();
            if session_workspace.get(material).is_some() {
                outcome = workshop.save_workspace_library(&session_workspace.without_record(material), false);
            }
        }
        if self.material_outcome(outcome).is_some() {
            self.material_window.forget(material);
            self.material_preview = None;
        }
    }

    /// Lists a new folder path in the workspace library, scoped to the selected node (ADR 0319).
    fn create_material_folder(&mut self, parent: &str, name: &str) {
        let path = if parent.trim().is_empty() {
            name.trim().to_owned()
        } else {
            format!("{}/{}", parent.trim_end_matches('/'), name.trim())
        };
        let workshop = self.material_workshop();
        let outcome = workshop.execute(&materials::MaterialRequest::FolderCreate { path, dry_run: false });
        let _ = self.material_outcome(outcome);
    }

    /// Hands one validated catalog snapshot to every open tab and answers it.
    fn install_materials(&mut self, catalog: Arc<materials::Catalog>) -> Option<Arc<materials::Catalog>> {
        for (_, document) in self.tabs.iter_mut() {
            document.set_materials(Arc::clone(&catalog));
        }
        // A library revision may have replaced a picture or moved a path: decode the selected
        // texture and the gallery thumbnails again on the next frame (U202, U204, U205).
        self.texture_preview = None;
        self.texture_thumbnails.clear();
        self.material_thumbnails.clear();
        self.material_window.clear_texture_thumbnails();
        self.material_window.clear_material_thumbnails();
        Some(catalog)
    }

    /// Asks the system file manager for a decor picture, starting in the library's own folder.
    fn ask_for_picture(&mut self, ctx: &egui::Context, normal: bool) {
        let lang = ui::language(ctx);
        let folder = self.settings_store.materials().map(|store| store.textures());
        let order = file_picker::Order { mode: PickMode::Picture, folder, name: None, lang };
        self.pick_normal = normal;
        self.pick_texture = false;
        self.pick_mask = false;
        if let Err(error) = self.picker.start(ctx, order) {
            self.material_window.refused(error);
        }
    }

    /// Asks the system file manager for an emission mask picture for a Light record (U201).
    fn ask_for_mask(&mut self, ctx: &egui::Context) {
        let lang = ui::language(ctx);
        let folder = self.settings_store.materials().map(|store| store.textures());
        let order = file_picker::Order { mode: PickMode::Picture, folder, name: None, lang };
        self.pick_normal = false;
        self.pick_texture = false;
        self.pick_mask = true;
        if let Err(error) = self.picker.start(ctx, order) {
            self.pick_mask = false;
            self.material_window.refused(error);
        }
    }

    /// Asks the system file manager for a picture to import into the workspace textures folder.
    fn ask_for_texture(&mut self, ctx: &egui::Context) {
        let lang = ui::language(ctx);
        let folder = self.settings_store.materials().map(|store| store.textures());
        let order = file_picker::Order { mode: PickMode::Picture, folder, name: None, lang };
        self.pick_normal = false;
        self.pick_texture = true;
        self.pick_mask = false;
        if let Err(error) = self.picker.start(ctx, order) {
            self.material_window.refused(error);
        }
    }

    /// Asks the system file manager for a new PNG for one workspace texture (U202).
    fn ask_for_texture_replace(&mut self, ctx: &egui::Context, path: &str) {
        let lang = ui::language(ctx);
        let folder = self.settings_store.materials().map(|store| store.textures());
        let order = file_picker::Order { mode: PickMode::Picture, folder, name: None, lang };
        self.pick_normal = false;
        self.pick_texture = false;
        self.pick_texture_replace = Some(path.to_owned());
        if let Err(error) = self.picker.start(ctx, order) {
            self.pick_texture_replace = None;
            self.material_window.refused(error);
        }
    }

    /// Copies one workspace texture under a fresh name in its own folder and selects the copy (U202).
    fn duplicate_material_texture(&mut self, path: &str) {
        let lang = self.settings.appearance.language.lang();
        let workshop = self.material_workshop();
        let outcome =
            workshop.execute(&materials::MaterialRequest::TextureDuplicate { path: path.to_owned(), dry_run: false });
        if let Some(outcome) = self.material_outcome(outcome)
            && let Some(copy) = outcome.texture
        {
            self.material_window.texture_added(copy.clone());
            self.material_window.informed(text::Message::MaterialsTextureDuplicated.with(lang, [copy]));
        }
    }

    /// Deletes one unreferenced workspace texture, keeping its bytes as a backup (U202).
    fn delete_material_texture(&mut self, path: &str) {
        let lang = self.settings.appearance.language.lang();
        let catalog = self.tabs.active().session.materials_shared();
        if catalog.texture_assets().iter().any(|asset| asset.path() == path && !asset.links().is_empty()) {
            self.material_window.refused(text::Message::MaterialsTextureDeleteInUse.text(lang).to_owned());
            return;
        }
        let workshop = self.material_workshop();
        let outcome =
            workshop.execute(&materials::MaterialRequest::TextureDelete { path: path.to_owned(), dry_run: false });
        if let Some(outcome) = self.material_outcome(outcome) {
            let name = outcome
                .backup
                .as_ref()
                .and_then(|backup| backup.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            self.material_window.texture_removed(path);
            self.material_window.informed(text::Message::MaterialsTextureDeleted.with(lang, [name]));
        }
    }

    /// Decodes the selected texture asset's picture once, for the Textures tab's preview (U202).
    ///
    /// The bytes stay as the file holds them: the window decides whether the selected slot paints
    /// them as sRGB colour or as linear data (`texture_display`), so the asset carries no role.
    fn refresh_texture_preview(&mut self, library: &materials::Catalog) {
        let Some(path) = self.material_window.texture_selected().map(str::to_owned) else {
            return;
        };
        if self.texture_preview.as_ref().is_some_and(|(held, _)| *held == path) {
            return;
        }
        let Some(asset) = library.texture_assets().into_iter().find(|asset| asset.path() == path) else {
            return;
        };
        let picture = match library.texture_picture(asset.source(), asset.path()) {
            Ok(Some(picture)) => picture,
            Ok(None) => return,
            Err(refusal) => {
                log::warn!("the texture {path} could not be read: {refusal}");
                return;
            }
        };
        self.texture_preview_token = self.texture_preview_token.wrapping_add(1).max(1);
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [picture.width() as usize, picture.height() as usize],
            picture.rgba8(),
        );
        self.texture_preview = Some((path, image));
    }

    /// Asks the system file manager for a model file for the preview swatch (U203).
    fn ask_for_preview_model(&mut self, ctx: &egui::Context) {
        let lang = ui::language(ctx);
        let order = file_picker::Order { mode: PickMode::PreviewModel, folder: None, name: None, lang };
        if let Err(error) = self.picker.start(ctx, order) {
            self.material_window.refused(error);
        }
    }

    /// Asks the system file manager for a folder holding an external material library.
    fn ask_for_library(&mut self, ctx: &egui::Context) {
        let lang = ui::language(ctx);
        let folder = self.settings_store.folder().map(Path::to_path_buf);
        let order = file_picker::Order { mode: PickMode::MaterialLibrary, folder, name: None, lang };
        if let Err(error) = self.picker.start(ctx, order) {
            self.material_window.refused(error);
        }
    }

    /// Copies the picture the person chose beside the library and names it on the record.
    fn take_material_picture(&mut self, path: std::path::PathBuf) {
        if let Some(target) = self.pick_texture_replace.take() {
            let lang = self.settings.appearance.language.lang();
            let workshop = self.material_workshop();
            let outcome = workshop.execute(&materials::MaterialRequest::TextureReplace {
                path: target.clone(),
                from: path.display().to_string(),
                dry_run: false,
            });
            if let Some(outcome) = self.material_outcome(outcome) {
                let name = outcome
                    .backup
                    .as_ref()
                    .and_then(|backup| backup.file_name())
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.material_window.texture_added(target);
                self.material_window.informed(text::Message::MaterialsTextureReplaced.with(lang, [name]));
            }
            return;
        }
        let workshop = self.material_workshop();
        let outcome = workshop.execute(&materials::MaterialRequest::TextureImport {
            from: path.display().to_string(),
            target: None,
            dry_run: false,
        });
        let Some(outcome) = self.material_outcome(outcome) else { return };
        let Some(named) = outcome.texture else { return };
        if std::mem::take(&mut self.pick_texture) {
            self.material_window.texture_added(named);
        } else if std::mem::take(&mut self.pick_normal) {
            self.material_window.normal_picture(named);
        } else if std::mem::take(&mut self.pick_mask) {
            self.material_window.mask_picture(named);
        } else {
            self.material_preview = None;
            self.material_window.picture(named);
        }
    }

    /// Connects the folder the picker answered as an external material library.
    pub(crate) fn take_material_library(&mut self, path: std::path::PathBuf) {
        self.connect_material_library_folder(&path);
    }

    /// Connects one folder with `library.json` + `textures/` as an external read-only library.
    fn connect_material_library_folder(&mut self, path: &Path) -> bool {
        let workshop = self.material_workshop();
        let outcome = workshop.execute(&materials::MaterialRequest::LibraryConnect {
            path: path.display().to_string(),
            name: None,
            dry_run: false,
        });
        self.material_outcome(outcome).is_some()
    }

    /// Asks the system file manager for a folder to write the workspace library package into.
    fn ask_save_material_package(&mut self, ctx: &egui::Context) {
        let lang = ui::language(ctx);
        let folder = self.settings_store.folder().map(Path::to_path_buf);
        let order = file_picker::Order { mode: PickMode::MaterialPackageFolder, folder, name: None, lang };
        if let Err(error) = self.picker.start(ctx, order) {
            self.material_window.refused(error);
        }
    }

    /// Asks the system file manager for a file path to export the library archive to.
    fn ask_export_material_archive(&mut self, ctx: &egui::Context) {
        let lang = ui::language(ctx);
        let folder = self.settings_store.folder().map(Path::to_path_buf);
        let name = Some("material-library.zip".to_owned());
        let order = file_picker::Order { mode: PickMode::MaterialArchiveSave, folder, name, lang };
        if let Err(error) = self.picker.start(ctx, order) {
            self.material_window.refused(error);
        }
    }

    /// Asks the system file manager for a library archive to extract and connect.
    fn ask_import_material_archive(&mut self, ctx: &egui::Context) {
        let lang = ui::language(ctx);
        let folder = self.settings_store.folder().map(Path::to_path_buf);
        let order = file_picker::Order { mode: PickMode::MaterialArchiveImport, folder, name: None, lang };
        if let Err(error) = self.picker.start(ctx, order) {
            self.material_window.refused(error);
        }
    }

    /// Writes the workspace library as a self-contained folder package at `target`.
    fn save_material_library_as(&mut self, target: PathBuf) {
        let lang = self.settings.appearance.language.lang();
        let workshop = self.material_workshop();
        let outcome = workshop
            .execute(&materials::MaterialRequest::PackageSave { target: target.display().to_string(), dry_run: false });
        if let Some(outcome) = self.material_outcome(outcome) {
            let path = outcome.path.map(|path| path.display().to_string()).unwrap_or_default();
            self.material_window.informed(text::Message::MaterialsPackageWritten.with(lang, [path]));
        }
    }

    /// Packs the workspace library and its pictures into one stored ZIP archive at `target`.
    fn export_material_archive(&mut self, target: PathBuf) {
        let lang = self.settings.appearance.language.lang();
        let workshop = self.material_workshop();
        let outcome = workshop.execute(&materials::MaterialRequest::ArchiveExport {
            target: target.display().to_string(),
            dry_run: false,
        });
        if let Some(outcome) = self.material_outcome(outcome) {
            let path = outcome.path.map(|path| path.display().to_string()).unwrap_or_default();
            self.material_window.informed(text::Message::MaterialsArchiveExported.with(lang, [path]));
        }
    }

    /// Extracts a library archive under the workspace folder and connects it read-only.
    fn import_material_archive(&mut self, archive: PathBuf) {
        let lang = self.settings.appearance.language.lang();
        let workshop = self.material_workshop();
        let outcome = workshop.execute(&materials::MaterialRequest::ArchiveImport {
            archive: archive.display().to_string(),
            name: None,
            dry_run: false,
        });
        if let Some(outcome) = self.material_outcome(outcome) {
            let path = outcome.path.map(|path| path.display().to_string()).unwrap_or_default();
            self.material_window.informed(text::Message::MaterialsArchiveImported.with(lang, [path]));
        }
    }

    /// Renames or moves a folder path of the workspace library and writes it with a backup.
    fn rename_material_folder(&mut self, library_index: usize, from: &str, to: &str) {
        let lang = self.settings.appearance.language.lang();
        let catalog = self.tabs.active().session.materials_shared();
        let is_workspace = catalog
            .sources()
            .find(|info| info.index() == library_index)
            .is_some_and(|info| *info.kind() == materials::LibraryKind::Workspace);
        if !is_workspace {
            self.material_window.refused(text::Message::MaterialsRenameUnavailable.text(lang).to_owned());
            return;
        }
        let workshop = self.material_workshop();
        let outcome = workshop.execute(&materials::MaterialRequest::FolderRename {
            from: from.to_owned(),
            to: to.to_owned(),
            dry_run: false,
        });
        if self.material_outcome(outcome).is_some() {
            self.material_window.folder_renamed(library_index, from, to);
            self.material_window.informed(text::Message::MaterialsFolderRenamed.with(lang, [to.to_owned()]));
        }
    }

    /// Renames a connected external library's display name in `libraries.json`.
    fn rename_material_library(&mut self, path: &Path, name: &str) {
        let lang = self.settings.appearance.language.lang();
        let workshop = self.material_workshop();
        let outcome = workshop.execute(&materials::MaterialRequest::LibraryRename {
            path: path.display().to_string(),
            name: name.to_owned(),
            dry_run: false,
        });
        if self.material_outcome(outcome).is_some() {
            self.material_window.informed(text::Message::MaterialsLibraryRenamed.with(lang, [name.trim().to_owned()]));
        }
    }

    /// Renames a workspace material record, refusing a duplicate name or a dirty draft.
    fn rename_material_record(&mut self, id: materials::MaterialId, name: &str) {
        let lang = self.settings.appearance.language.lang();
        if self.material_window.is_dirty() {
            self.material_window.refused(text::Message::MaterialUnsaved.text(lang).to_owned());
            return;
        }
        let catalog = self.tabs.active().session.materials_shared();
        let is_workspace = catalog.source_of(id).is_some_and(|info| *info.kind() == materials::LibraryKind::Workspace);
        if !is_workspace {
            self.material_window.refused(text::Message::MaterialsRenameUnavailable.text(lang).to_owned());
            return;
        }
        let workshop = self.material_workshop();
        let outcome = workshop.execute(&materials::MaterialRequest::Rename {
            id: id.get(),
            name: name.to_owned(),
            dry_run: false,
        });
        if self.material_outcome(outcome).is_some() {
            let catalog = self.tabs.active().session.materials_shared();
            if let Some(record) = catalog.get(id).cloned() {
                self.material_window.material_renamed(&record);
            }
            self.material_window.informed(text::Message::MaterialsMaterialRenamed.with(lang, [name.trim().to_owned()]));
        }
    }

    /// Renames or moves one workspace texture file and rewrites records that name it.
    /// Saves a named procedural relief map through the shared workshop layer (U205).
    fn save_procedural_map(&mut self, name: &str, emboss: &materials::Emboss) {
        let workshop = self.material_workshop();
        let outcome = workshop.save_procedural_map(name, emboss, false);
        if let Some(outcome) = self.material_outcome(outcome) {
            self.material_window.procedural_saved(name);
            self.material_window.informed(outcome.sentence);
        }
    }

    /// Deletes a workspace procedural relief map through the shared workshop layer (U205).
    fn delete_procedural_map(&mut self, name: &str) {
        let workshop = self.material_workshop();
        let outcome = workshop.delete_procedural_map(name, false);
        if let Some(outcome) = self.material_outcome(outcome) {
            self.material_window.procedural_removed(name);
            self.material_window.informed(outcome.sentence);
        }
    }

    /// Moves one workspace record into a folder with the shared validated edit (U205).
    fn move_material(&mut self, id: materials::MaterialId, folder: &str) {
        let edit = materials::MaterialEdit { group: Some(folder.to_owned()), ..materials::MaterialEdit::default() };
        let request = materials::MaterialRequest::Edit { id: id.get(), edit, dry_run: false };
        let workshop = self.material_workshop();
        let outcome = workshop.execute(&request);
        if let Some(outcome) = self.material_outcome(outcome) {
            self.material_window.material_moved(id, folder);
            self.material_window.informed(outcome.sentence);
        }
    }

    fn rename_material_texture(&mut self, from: &str, name: &str) {
        let lang = self.settings.appearance.language.lang();
        let workshop = self.material_workshop();
        let outcome = workshop.execute(&materials::MaterialRequest::TextureRename {
            path: from.to_owned(),
            target: name.to_owned(),
            dry_run: false,
        });
        if let Some(outcome) = self.material_outcome(outcome)
            && let Some(renamed_path) = outcome.texture
        {
            let moved = renamed_path.rsplit_once('/').map(|(folder, _)| folder)
                != from.rsplit_once('/').map(|(folder, _)| folder);
            self.material_window.texture_renamed(&renamed_path);
            let message =
                if moved { text::Message::MaterialsTextureMoved } else { text::Message::MaterialsTextureRenamed };
            self.material_window.informed(message.with(lang, [renamed_path]));
        }
    }

    /// Removes one external connection from the workspace manifest.
    fn disconnect_library(&mut self, path: &Path) {
        let workshop = self.material_workshop();
        let outcome = workshop.execute(&materials::MaterialRequest::LibraryDisconnect {
            path: path.display().to_string(),
            dry_run: false,
        });
        let _ = self.material_outcome(outcome);
    }

    /// Copies a read-only record into the workspace under a fresh id and selects the copy.
    fn duplicate_material(&mut self, source: materials::MaterialId) {
        let workshop = self.material_workshop();
        let outcome = workshop.execute(&materials::MaterialRequest::Duplicate {
            id: source.get(),
            new_id: None,
            name: None,
            dry_run: false,
        });
        if let Some(outcome) = self.material_outcome(outcome)
            && let Some(copy) = outcome.material
        {
            self.material_window.select(&copy);
        }
    }

    /// Rewrites the workshop's own material library in the schema this build reads, after the
    /// store keeps the old file byte for byte as a backup, then swaps the records back into every
    /// tab (ADR 0306, U181).
    fn upgrade_library(&mut self, _ctx: &egui::Context) {
        let workshop = self.material_workshop();
        let outcome = workshop.execute(&materials::MaterialRequest::Upgrade { dry_run: false });
        let Some(outcome) = self.material_outcome(outcome) else { return };
        let field = |key: &str| -> String {
            outcome
                .body
                .get(key)
                .map(|value| match value {
                    serde_json::Value::String(text) => text.clone(),
                    other => other.to_string(),
                })
                .unwrap_or_default()
        };
        log::info!(
            target: "z3l::shell",
            "the workshop material library was upgraded from schema {} to {} ({} records); the old file is kept as {}",
            field("from"),
            field("to"),
            field("records"),
            outcome.backup.as_ref().map(|path| path.display().to_string()).unwrap_or_default()
        );
        self.material_window.library_loaded();
        let lang = self.settings.appearance.language.lang();
        let sentence = text::Message::MaterialsUpgradeNeedsAct.text(lang);
        for (_, document) in self.tabs.iter_mut() {
            if document.last_error.as_deref() == Some(sentence) {
                document.last_error = None;
            }
        }
    }

    /// Re-reads the workspace catalog after a connection, a material-tool write or a file-manager
    /// pick changed it and swaps it into every tab.
    fn reload_materials(&mut self) {
        let Some(store) = self.settings_store.materials() else {
            return;
        };
        match materials::Catalog::open(Some(&store)) {
            Ok(catalog) => {
                self.install_materials(Arc::new(catalog));
            }
            Err(refusal) => self.material_window.refused(refusal.to_string()),
        }
    }

    /// Swaps in the directory the worker finished since the last frame.
    ///
    /// The folder is the workshop's, so every open tab takes the same snapshot in the same frame,
    /// and each tab re-derives only what its own cache says changed. Nothing here writes a document:
    /// a directory update is not an edit, and a scene that was dirty before it is dirty after it
    /// (`docs/domain/nomenclature.md` §13). A revision that could not be read keeps the rows in use
    /// and says why in the status bar.
    fn take_catalogue(&mut self) {
        while let Some(reload) = self.watching.catalogue.take() {
            match reload {
                catalogue_watch::Reload::Loaded(directory) => {
                    for (_, document) in self.tabs.iter_mut() {
                        document.set_catalogue(Arc::clone(&directory));
                    }
                    self.asset_packages = self
                        .settings_store
                        .catalogue_root()
                        .map(|root| catalog::FolderSource::at(root).packages().unwrap_or_default())
                        .unwrap_or_default();
                }
                catalogue_watch::Reload::Refused(refusal) => {
                    log::warn!("the workshop directory could not be read; the rows in use stay: {refusal}");
                    self.failed(refusal);
                }
            }
        }
    }

    /// Swaps in the material library the worker finished since the last frame.
    ///
    /// The library is the workshop's, so every open tab takes the same snapshot in the same frame,
    /// and each tab re-derives only its frame: no panel, its geometry or the undo history depends on
    /// a material (`AGENTS.md` §4.2). A library that could not be read keeps the records in use and
    /// says why in the status bar; a replaced picture arrives here as a new snapshot, which is what
    /// makes the new scan reach the screen without a restart.
    fn take_materials(&mut self) {
        while let Some(reload) = self.watching.materials.take() {
            match reload {
                materials_watch::Reload::Loaded(library) => {
                    self.material_window.library_loaded();
                    for (_, document) in self.tabs.iter_mut() {
                        document.set_materials(Arc::clone(&library));
                    }
                }
                materials_watch::Reload::Refused(refusal) => {
                    self.show_library_refusal(refusal);
                }
            }
        }
    }

    /// Performs the gesture the file manager answered, or nothing when the pick was cancelled.
    ///
    /// A cancelled pick writes and opens nothing: the person closed the dialog, which is an answer
    /// and not a failure, so the status bar stays quiet (ADR 0182).
    fn take_pick(&mut self, ctx: &egui::Context) {
        let Some((order, answer)) = self.picker.take() else {
            return;
        };
        // A render's save belongs to the place, not to a tab: the answer is where the kept image is
        // written, and the page keeps drawing while the file manager is up (ADR 0182, Y12).
        if order.mode == PickMode::Image {
            if let Some(path) = answer {
                self.tabs.active_mut().render_place.save(path);
            }
            return;
        }
        if order.mode == PickMode::ImagePath {
            if let Some(path) = answer {
                self.tabs.active_mut().render_place.set_save_path(path.display().to_string());
            }
            return;
        }
        if order.mode == PickMode::Environment {
            if let Some(path) = answer {
                self.tabs.active_mut().render_place.set_environment_path(path.display().to_string());
            }
            return;
        }
        // The viewport picture is the File menu's save of what the scene in front draws, written
        // straight to the path the person picked (U180).
        if order.mode == PickMode::ViewportImage {
            if let Some(path) = answer {
                self.save_viewport_picture(&path);
            }
            return;
        }
        // A chat image belongs to the tab that asked for it, and never to a document (J38).
        if order.mode == PickMode::ChatImage {
            let asking = self.pick_tab.take().unwrap_or_else(|| self.tabs.active_id());
            if let Some(path) = answer {
                match crate::chat::load_attachment(&path) {
                    Ok(image) => {
                        if let Some(document) = self.tabs.document_mut(asking)
                            && let Err(error) = document.chat.attach(image)
                        {
                            let lang = self.settings.appearance.language.lang();
                            let sentence = if error == mcp::AttachmentError::TooMany {
                                text::Message::AssistantAttachmentLimit.with(lang, [mcp::MAX_ATTACHMENTS.to_string()])
                            } else {
                                error.to_string()
                            };
                            document.chat.refuse_attachment(sentence);
                        }
                    }
                    Err(sentence) => {
                        if let Some(document) = self.tabs.document_mut(asking) {
                            document.chat.refuse_attachment(sentence);
                        }
                    }
                }
            }
            return;
        }
        // A decor picture belongs to the material window, which is the shell's and not a tab's.
        if order.mode == PickMode::Picture {
            if let Some(path) = answer {
                self.take_material_picture(path);
            }
            return;
        }
        // A preview model belongs to the material window's swatch and never to a document (U203).
        if order.mode == PickMode::PreviewModel {
            if let Some(path) = answer {
                self.material_window.preview_model_picked(path);
            }
            return;
        }
        if order.mode == PickMode::MaterialLibrary {
            if let Some(path) = answer {
                self.take_material_library(path);
            }
            return;
        }
        if order.mode == PickMode::MaterialPackageFolder {
            if let Some(path) = answer {
                self.save_material_library_as(path);
            }
            return;
        }
        if order.mode == PickMode::MaterialArchiveSave {
            if let Some(path) = answer {
                self.export_material_archive(file_picker::archive_file(path));
            }
            return;
        }
        if order.mode == PickMode::MaterialArchiveImport {
            if let Some(path) = answer {
                self.import_material_archive(path);
            }
            return;
        }
        // A mesh export pick belongs to the dialog that started it: the chosen path is normalized
        // to the chosen format and lands in the asking tab, asking first before replacing a file.
        if matches!(order.mode, PickMode::MeshGlb | PickMode::MeshStl) {
            let tab = self.pick_tab.take();
            let choice = self.pending_mesh_export.take();
            let Some(path) = answer else {
                return;
            };
            let (Some(tab), Some(choice)) = (tab, choice) else {
                return;
            };
            if self.tabs.document(tab).is_none() {
                return;
            }
            self.tabs.activate(tab);
            let path = mesh_file(path, choice.format);
            if path.exists() {
                let lang = ui::language(ctx);
                let question = Confirm::overwrite(&path, lang);
                self.pending_question = Some(PendingQuestion {
                    gesture: Gesture::ExportMesh { tab, scope: choice.scope, format: choice.format, path },
                    question,
                });
            } else {
                self.finish_mesh_export(tab, choice.scope, choice.format, &path, false);
            }
            return;
        }
        // The pick is the asking tab's (ADR 0081): its answer lands there even when another tab was
        // activated behind the file manager's own window.
        let Some(asking) = self.pick_tab.take() else {
            return;
        };
        let Some(path) = answer else {
            return;
        };
        if self.tabs.document(asking).is_none() {
            // The tab closed under the dialog: there is nothing left to save or to open into.
            return;
        }
        self.tabs.activate(asking);
        let action = match order.mode {
            PickMode::Open => FileAction::Open(path),
            // A supplier's model joins the scene in front of the person rather than opening a tab:
            // an import is an edit of this document, and undo takes it back like any other.
            PickMode::Model => FileAction::Import(path),
            // A preview model was answered before the tab routing above and never reaches here.
            PickMode::PreviewModel => return,
            // A K3 project is an import too: it lands as an edit of this document in one undo entry,
            // so the person can take it back, and saving as a scene is what keeps it.
            PickMode::Project => FileAction::ImportProject(path),
            // A Basis document is the third container of the same kind: a product, a fitting or a
            // fragment, imported as an edit of this document in one undo entry. Which of the three
            // it is comes from what the file holds, so one row and one path serve them all.
            PickMode::Basis => FileAction::ImportBasis(path),
            // The dialog filters by the scene extension but does not append it, so a name typed
            // without one becomes a file the next *Open* can see.
            PickMode::Save => FileAction::Save(scene_file(path)),
            // The editor never asks for a price list: that pick belongs to the directory application.
            PickMode::Prices
            | PickMode::MeshGlb
            | PickMode::MeshStl
            | PickMode::Image
            | PickMode::ImagePath
            | PickMode::Environment
            | PickMode::ViewportImage
            | PickMode::Picture
            | PickMode::ChatImage
            | PickMode::CatalogueModel
            | PickMode::CatalogueSet
            | PickMode::MaterialLibrary
            | PickMode::MaterialPackageFolder
            | PickMode::MaterialArchiveSave
            | PickMode::MaterialArchiveImport => {
                // Both are answered before this point: the price list belongs to the directory
                // application, and an image to the render place or the viewport picture.
                log::warn!("a pick that is not a scene reached the tab that asked for it");
                return;
            }
        };
        self.handle_file_action(action, ctx);
    }

    /// Performs the header action the row returned.
    ///
    /// Undo, redo and save are the same operations the menu and the keyboard already take, and every
    /// one of them acts on the active tab only, so the header adds a place to click and never a
    /// second code path into a document.
    fn handle_header_action(&mut self, action: HeaderAction, ctx: &egui::Context) {
        let lang = ui::language(ctx);
        match action {
            HeaderAction::Home => {
                self.home_open = true;
                self.settings_notice = None;
            }
            HeaderAction::Undo => self.tabs.active_mut().undo(),
            HeaderAction::Redo => self.tabs.active_mut().redo(),
            HeaderAction::Save => {
                let requested = self.tabs.active_mut().request_save(lang);
                if let Some(action) = requested {
                    self.handle_file_action(action, ctx);
                }
            }
            HeaderAction::Settings => {
                self.settings_open = true;
                self.settings_notice = None;
            }
            // The assistant's cell and its key are one act: the panel is the shell's, and the mode
            // switch inside it is the person's (ADR 0190, ADR 0222).
            HeaderAction::Assistant => self.toggle_assistant(),
            HeaderAction::CheckScene => self.check_scene(),
            HeaderAction::CollapsePanels => self.shell.panels.toggle_collapse_all(),
            HeaderAction::HidePanels => self.shell.panels.toggle_hide_all(),
            HeaderAction::ToggleRibbon => {
                let open = !self.tabs.active().ribbon_open();
                self.tabs.active_mut().set_ribbon_open(open);
                self.sync_ribbon_fold();
            }
            HeaderAction::NewTab => {
                if let Err(error) = self.new_tab() {
                    self.failed(error);
                }
            }
            HeaderAction::ActivateTab(id) => {
                self.tabs.activate(id);
            }
            HeaderAction::Render => {
                let document = self.tabs.active_mut();
                document.render_open = !document.render_open;
                if !document.render_open {
                    document.forget_render_frame();
                }
            }
            HeaderAction::CloseTab(id) => self.close_tab(id, lang),
        }
    }

    /// Performs the operation the File menu returned and reports a failure in the status bar.
    fn handle_file_action(&mut self, action: FileAction, ctx: &egui::Context) {
        let lang = ui::language(ctx);
        self.tabs.active_mut().last_error = None;
        let recorded = match &action {
            FileAction::Save(path) => Some(path.clone()),
            FileAction::Open(_)
            | FileAction::New
            | FileAction::Pick(_)
            | FileAction::Import(_)
            | FileAction::ImportProject(_)
            | FileAction::ImportBasis(_)
            | FileAction::ExportMesh
            | FileAction::Close
            | FileAction::Quit => None,
        };
        let result = match action {
            FileAction::New => self.new_tab(),
            FileAction::Open(path) => self.open_tab(&path),
            FileAction::Save(path) => self.tabs.active_mut().save(&path),
            // The import is an edit of the scene in front, so it is the active tab's and one undo
            // entry; a file the reader refuses is a sentence in the status bar.
            FileAction::Import(path) => self.tabs.active_mut().import_model(&path).map(|_| ()),
            // The reading and the plan happen now; the nodes land a batch a frame, so the window
            // keeps drawing and the status bar counts them (K12).
            FileAction::ImportProject(path) | FileAction::ImportBasis(path) => {
                self.tabs.active_mut().start_import(&path)
            }
            // The file manager is asked, not waited for: the window keeps drawing and the answer
            // lands at the next frame boundary (ADR 0182).
            FileAction::Pick(order) => match self.picker.start(ctx, order) {
                Ok(Started::Asked) => {
                    self.pick_tab = Some(self.tabs.active_id());
                    Ok(())
                }
                Ok(Started::Busy) => Ok(()),
                Err(_) => Err(text::Message::PickFailed.text(lang).to_owned()),
            },
            FileAction::ExportMesh => {
                let tab = self.tabs.active_id();
                let has_selection = !self.tabs.active().editor.selected_nodes().is_empty();
                self.mesh_export = Some(MeshExportDialog::new(tab, has_selection));
                Ok(())
            }
            FileAction::Close => {
                let active = self.tabs.active_id();
                self.close_tab(active, lang);
                Ok(())
            }
            FileAction::Quit => {
                self.request_quit(lang);
                Ok(())
            }
        };
        match result {
            Ok(()) => {
                if let Some(path) = recorded {
                    self.settings.remember(&path);
                    self.persist_settings();
                }
            }
            Err(error) => self.failed(error),
        }
    }

    /// Opens a scene in a new tab, or activates the tab that already holds it.
    ///
    /// The owner's rule: opening a path that is already open activates that tab instead of making a
    /// second copy of one file, so two tabs can never race to save the same scene. The catalogue the
    /// new session gets is the workspace's, taken from the scene in front of the user.
    fn open_tab(&mut self, path: &Path) -> Result<(), String> {
        if let Some(id) = self.tabs.find(|document| document.path() == Some(path)) {
            self.tabs.activate(id);
            self.settings.remember(path);
            self.persist_settings();
            return Ok(());
        }
        // A tab opened beside another one opens on the same shared snapshots: the directory the
        // window holds and the materials every tab is drawn with (Y8, Y7). The read, the decode and
        // the first evaluation run on the opening worker, so the opening state paints on the next
        // frame and the window keeps drawing while the file is prepared (X156).
        self.cancel_opening();
        let workspace = crate::document::Workspace {
            directory: self.tabs.active().session.catalogue_shared(),
            interior: self.tabs.active().session.interior_shared(),
            prototypes: self.tabs.active().session.prototypes_shared(),
            skill_cards: self.tabs.active().session.skill_cards_shared(),
            library: self.tabs.active().session.materials_shared(),
            parts: self.settings_store.parts(),
            camera_size_mm: self.settings.viewport.camera_size_mm,
        };
        self.opening = Some(crate::opening::Opening::start(path, workspace, Arc::clone(&self.scene_reader)));
        Ok(())
    }

    /// Takes what the opening worker left since the last frame and installs the tab when ready.
    ///
    /// A refusal does not vanish into the status bar: it becomes the sentence the opening surface
    /// keeps until the person dismisses it, and whatever tab was in front stays exactly as it was
    /// (X156).
    fn poll_opening(&mut self) {
        let Some(polled) = self.opening.as_mut().and_then(crate::opening::Opening::poll) else {
            return;
        };
        self.opening = None;
        match polled.result {
            Ok(prepared) => {
                let finished =
                    Document::finish(prepared, self.render_state.as_ref(), &self.settings, self.shell.colors);
                match finished {
                    Ok(mut document) => {
                        document.use_standards(&self.standards);
                        self.tabs.add(document);
                        self.settings.remember(&polled.path);
                        self.persist_settings();
                    }
                    Err(error) => {
                        self.opening = Some(crate::opening::Opening::Failed { path: polled.path, error });
                    }
                }
            }
            Err(error) => {
                self.opening = Some(crate::opening::Opening::Failed { path: polled.path, error });
            }
        }
    }

    /// Stops the open in flight, if there is one, and clears the opening state.
    fn cancel_opening(&mut self) {
        if let Some(opening) = self.opening.as_mut() {
            opening.cancel();
        }
        self.opening = None;
    }

    /// Draws the opening state and performs the one action it asked for.
    fn opening_surface(&mut self, ctx: &egui::Context) {
        let action = {
            let Some(opening) = self.opening.as_ref() else {
                return;
            };
            let path = opening.path();
            let file_name = path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_owned)
                .unwrap_or_else(|| path.display().to_string());
            let status = match opening {
                crate::opening::Opening::Loading(_) => ui::home::OpeningStatus::Loading {
                    stage: opening.stage().unwrap_or(ui::home::OpeningStage::Reading { done: 0, total: None }),
                },
                crate::opening::Opening::Failed { error, .. } => ui::home::OpeningStatus::Failed { error },
            };
            ui::home::show_opening(ctx, &file_name, status)
        };
        match action {
            Some(ui::home::OpeningAction::Cancel) => self.cancel_opening(),
            Some(ui::home::OpeningAction::Dismiss) => self.opening = None,
            None => {}
        }
    }

    /// Opens an empty *Untitled* scene in a new tab.
    fn new_tab(&mut self) -> Result<(), String> {
        let library = self.tabs.active().session.materials_shared();
        let session = empty_session_with(self.tabs.active().session.catalogue_shared())?
            .with_prototypes(self.tabs.active().session.prototypes_shared())
            .with_skill_cards(self.tabs.active().session.skill_cards_shared())
            .with_materials(library)
            .with_profile(self.standards.profile.clone());
        let settings = &self.settings;
        let shell = &self.shell;
        let document = Document::new(
            self.render_state.as_ref(),
            settings,
            shell,
            session,
            PreservedSections::new(),
            self.settings_store.parts(),
        )?;
        self.tabs.add(document);
        Ok(())
    }

    /// Closes one tab, asking first when its scene has unsaved changes.
    ///
    /// The last tab is never removed: its payload becomes an empty scene, so the window always has
    /// one document to draw and the folds, the cluster and the settings keep their home.
    fn close_tab(&mut self, id: TabId, lang: text::Lang) {
        let unsaved = self.tabs.document(id).is_some_and(Document::is_dirty);
        match self.tabs.close(id, unsaved) {
            CloseOutcome::NeedsConfirmation(id) => {
                let title = self.tabs.document(id).map(|document| document.file_name(lang)).unwrap_or_default();
                self.pending_question =
                    Some(PendingQuestion { gesture: Gesture::Tab(id), question: Confirm::tab(title, lang) });
            }
            CloseOutcome::Closed(document) => self.forget(document),
            CloseOutcome::LastTab(id) => self.empty_tab(id),
            CloseOutcome::Missing(_) => {}
        }
    }

    /// Asks to quit when any open scene has unsaved changes, and quits at once when none has.
    ///
    /// One question covers the window: a quit is one gesture, and asking per tab would leave the
    /// user to answer the same question several times for one decision.
    fn request_quit(&mut self, lang: text::Lang) {
        let unsaved = self.tabs.iter().filter(|(_, document)| document.is_dirty()).count();
        match unsaved {
            0 => self.quit_requested = true,
            count => {
                self.pending_question =
                    Some(PendingQuestion { gesture: Gesture::Quit, question: Confirm::quit(count, lang) });
            }
        }
    }

    /// Answers the Delete key over the active document's selection.
    ///
    /// One node goes at once, because undo covers it; two or more ask first, because a batch is
    /// removed in one step and the question says how many rows it takes. A locked node refuses the
    /// whole gesture before either happens, with the sentence the tree shows for a locked row
    /// (ADR 0065, ADR 0112).
    fn delete_selection(&mut self, lang: text::Lang) {
        let request = {
            let document = self.tabs.active();
            delete_request(&document.editor, document.session.project(), lang)
        };
        match request {
            DeleteRequest::Nothing => {}
            DeleteRequest::Refused(sentence) => self.tabs.active_mut().last_error = Some(sentence),
            DeleteRequest::Remove(nodes) => self.tabs.active_mut().delete_nodes(&nodes),
            DeleteRequest::Ask(nodes) => {
                let tab = self.tabs.active_id();
                let question = Confirm::delete(nodes.len(), lang);
                self.pending_question = Some(PendingQuestion { gesture: Gesture::Delete { tab, nodes }, question });
            }
        }
    }

    /// Draws the pending question and performs the gesture the answer names.
    ///
    /// An answer is about the gesture the question was asked over, not about what is in front of the
    /// user: a discard drops exactly the tab it named, and a deletion removes exactly the nodes it
    /// counted, in the tab it was asked in.
    fn answer_question(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.pending_question.as_ref() else {
            return;
        };
        let Some(answer) = pending.question.show(ctx) else {
            return;
        };
        let Some(pending) = self.pending_question.take() else {
            return;
        };
        if answer == Answer::Cancel {
            return;
        }
        match pending.gesture {
            Gesture::Quit => self.quit_requested = true,
            Gesture::Tab(tab) => match self.tabs.discard(tab) {
                CloseOutcome::Closed(document) => self.forget(document),
                CloseOutcome::LastTab(id) => self.empty_tab(id),
                CloseOutcome::NeedsConfirmation(_) | CloseOutcome::Missing(_) => {}
            },
            Gesture::Delete { tab, nodes } => {
                if let Some(document) = self.tabs.document_mut(tab) {
                    document.delete_nodes(&nodes);
                }
            }
            Gesture::ExportMesh { tab, scope, format, path } => {
                self.finish_mesh_export(tab, scope, format, &path, true);
            }
        }
    }

    /// Draws the mesh-export dialog, opens its file picker or finishes the export.
    fn show_mesh_export_dialog(&mut self, ctx: &egui::Context) {
        let Some((tab, has_selection)) = self.mesh_export.as_ref().and_then(|dialog| {
            self.tabs.document(dialog.tab).map(|document| (dialog.tab, !document.editor.selected_nodes().is_empty()))
        }) else {
            self.mesh_export = None;
            return;
        };
        let outcome = match self.mesh_export.as_mut() {
            Some(dialog) => dialog.show(ctx, has_selection),
            None => return,
        };
        match outcome {
            MeshDialogOutcome::Open => {}
            MeshDialogOutcome::Closed => self.mesh_export = None,
            MeshDialogOutcome::Export(choice) => {
                if self.mesh_export.take().is_some() {
                    self.start_mesh_export(ctx, tab, choice);
                }
            }
        }
    }

    /// Closes the dialog and asks the system file manager for the mesh target path.
    fn start_mesh_export(&mut self, ctx: &egui::Context, tab: TabId, choice: MeshExportChoice) {
        let lang = ui::language(ctx);
        let Some(order) = self.tabs.document(tab).map(|document| document.export_mesh_order(choice.format, lang))
        else {
            return;
        };
        match self.picker.start(ctx, order) {
            Ok(Started::Asked) => {
                self.pick_tab = Some(tab);
                self.pending_mesh_export = Some(choice);
            }
            Ok(Started::Busy) => {}
            Err(_) => self.failed(text::Message::PickFailed.text(lang).to_owned()),
        }
    }

    /// Writes the chosen scene or selection and reports the outcome on the asking tab's status bar.
    ///
    /// The export reads derived geometry through the tab's evaluation cache and writes no document
    /// field, so its revision, selection and undo history stay exactly where they were.
    fn finish_mesh_export(
        &mut self,
        tab: TabId,
        scope: MeshScope,
        format: export::MeshFormat,
        path: &Path,
        overwrite: bool,
    ) {
        let lang = self.settings.appearance.language.lang();
        let selection = match scope {
            MeshScope::Selection => Some(
                self.tabs.document(tab).map(|document| document.editor.selected_nodes().to_vec()).unwrap_or_default(),
            ),
            MeshScope::Scene => None,
        };
        let Some(document) = self.tabs.document_mut(tab) else {
            return;
        };
        document.last_error = None;
        let scene = match document.export_mesh_scene(selection.as_deref()) {
            Ok(scene) => scene,
            Err(error) => {
                document.last_error = Some(text::Message::ExportMeshFailed.with(lang, [error]));
                return;
            }
        };
        match scene.write(path, format, overwrite) {
            Ok(summary) => {
                let message = text::Message::ExportMeshWritten
                    .with(lang, [summary.parts.to_string(), summary.triangles.to_string(), path.display().to_string()]);
                log::info!(target: "z3l::shell", "{message}");
                document.last_error = Some(message);
            }
            Err(export::ExportError::NoGeometry) => {
                document.last_error = Some(
                    if selection.is_some() {
                        text::Message::ExportMeshNoGeometrySelection
                    } else {
                        text::Message::ExportMeshNoGeometry
                    }
                    .text(lang)
                    .to_owned(),
                );
            }
            Err(error) => {
                document.last_error = Some(text::Message::ExportMeshFailed.with(lang, [error.to_string()]));
            }
        }
    }

    /// Frees the render target of a closed document.
    ///
    /// The texture is registered on the window's egui renderer and outlives the document that drew
    /// into it, so a workspace that opens and closes scenes has to hand it back; the document then
    /// drops with its own render pass, buffers and cache.
    fn forget(&mut self, document: Document) {
        document.release();
    }

    /// Replaces the last tab with an empty *Untitled* scene.
    fn empty_tab(&mut self, id: TabId) {
        let directory = self.tabs.active().session.catalogue_shared();
        let library = self.tabs.active().session.materials_shared();
        let prototypes = self.tabs.active().session.prototypes_shared();
        let skill_cards = self.tabs.active().session.skill_cards_shared();
        let built = empty_session_with(directory).and_then(|session| {
            Document::new(
                self.render_state.as_ref(),
                &self.settings,
                &self.shell,
                plan_mode(
                    session
                        .with_prototypes(prototypes)
                        .with_skill_cards(skill_cards)
                        .with_materials(library)
                        .with_profile(self.standards.profile.clone()),
                ),
                PreservedSections::new(),
                self.settings_store.parts(),
            )
        });
        match built {
            Ok(document) => {
                if let Some(closed) = self.tabs.replace(id, document) {
                    self.forget(closed);
                }
            }
            Err(error) => self.failed(error),
        }
    }

    /// Opens or closes the local control channel, so the settings switch is the door (ADR 0188).
    ///
    /// The channel listens only while the window is open and only while the workspace allows it: a
    /// switch pressed in the Settings window takes effect on that frame, and a closed window removes
    /// the token file a client would have read. The context is the one thing a channel cannot know
    /// (`mcp` is forbidden `egui`), so the frame hands it in as the wake a queued call rings (X111).
    fn apply_channel(&mut self, ctx: &egui::Context) {
        if !self.settings.assistant.attach {
            if let Some(channel) = self.channel.take() {
                log::info!(target: "z3l::shell", "the control channel on port {} is closed", channel.port());
            }
            self.mailbox = None;
            self.queued.clear();
            return;
        }
        if self.channel.is_some() || self.mailbox.is_some() {
            return;
        }
        let Some(folder) = self.settings_store.folder().map(std::path::Path::to_path_buf) else {
            log::info!(target: "z3l::shell", "no settings folder is known, so no agent can reach this window");
            return;
        };
        self.attach_channel(&folder, ctx);
    }

    /// Opens the channel in `folder`, keeping the window when it cannot be opened.
    ///
    /// A second window is the ordinary case, not an error a person has to solve: the first window's
    /// channel is the one a client reaches, and this one stays without a door and says so in the log
    /// (ADR 0188).
    ///
    /// The mailbox is told what to do the moment a call arrives: ask this window for a frame. A
    /// window paints on input, so a call that lands while the person is not touching it would
    /// otherwise wait for a pointer that may never come (X111, ADR 0225).
    fn attach_channel(&mut self, folder: &Path, ctx: &egui::Context) -> bool {
        match mcp::Channel::open(folder) {
            Ok((channel, mailbox)) => {
                log::info!(
                    target: "z3l::shell",
                    "an agent may reach this window on 127.0.0.1:{}; the token is in {}",
                    channel.port(),
                    channel.published_at().display()
                );
                let window = ctx.clone();
                mailbox.watch(std::sync::Arc::new(move || window.request_repaint()));
                self.channel = Some(channel);
                self.mailbox = Some(mailbox);
                true
            }
            Err(error) => {
                log::warn!(target: "z3l::shell", "{error}");
                false
            }
        }
    }

    /// Answers every call the channel queued, at the frame boundary.
    ///
    /// The queue is taken before anything this frame derives from it, so a command lands between
    /// frames and never inside a gesture, and the scene the person sees on this frame is the scene
    /// the agent left (ADR 0187). Two rules keep the answer honest (X107, ADR 0223):
    ///
    /// * a call that moves the document waits for the first frame that has the window to itself — a
    ///   piece in hand or a question waiting for the person delays the call instead of refusing it,
    ///   because a refusal says nothing about the edit that a late frame would perform;
    /// * a call whose caller has gone is dropped before anything reads it, so no change lands for a
    ///   caller that gave up at the channel's deadline and will never hear about it;
    /// * the frame that answers asks for the frame after it, and the call rings the window the
    ///   moment it is queued (`Mailbox::watch`), so nothing here waits for a pointer a person has to
    ///   bring (X111, ADR 0225).
    ///
    /// Reads are answered whatever the window is doing: a question about the document moves nothing.
    fn serve_channel(&mut self, ctx: &egui::Context) {
        if let Some(mailbox) = self.mailbox.as_mut() {
            self.queued.extend(mailbox.drain());
        }
        let mut held = Vec::new();
        let mut moved = false;
        for pending in std::mem::take(&mut self.queued) {
            if pending.abandoned() {
                log::info!(
                    target: "z3l::shell",
                    "a call was dropped: the client gave up before the window reached it"
                );
                continue;
            }
            if self.gesture_in_flight() && matches!(pending.call(), mcp::Call::Dispatch(_)) {
                held.push(pending);
                continue;
            }
            moved |= matches!(pending.call(), mcp::Call::Dispatch(_));
            let answer = self.answer_channel(pending.call());
            // The answer reaches the caller inside the frame and before the frame is painted, so
            // the frame it names is the one that landed the change (X111).
            log::info!(
                target: "z3l::shell",
                "the window answered a {} in frame {}",
                pending.call().word(),
                self.frames
            );
            pending.answer(answer);
        }
        self.queued = held;
        if moved || !self.queued.is_empty() {
            // A call that landed asks for the frame that shows it, and a held one asks for the frame
            // that can answer it: asking here is what keeps an agent's call from waiting for a
            // pointer that may never come (ADR 0223, X111).
            ctx.request_repaint();
        }
    }

    /// Answers one call against the document a person is looking at.
    ///
    /// [`Self::serve_channel`] decides what may be answered in this frame: a dispatch is only handed
    /// here by a frame that has the window to itself (ADR 0187, ADR 0223).
    fn answer_channel(&mut self, call: &mcp::Call) -> mcp::Answer {
        match call {
            mcp::Call::List(request) => mcp::listing(&self.tabs.active().session, request.command.as_deref()),
            mcp::Call::Ask(query) => mcp::asking(&self.tabs.active().session, query.clone()),
            // Undoing is the person's own Ctrl+Z, performed by the tab whose history holds the entry
            // a caller is taking back; the session's dirty marker follows it, so the tab row says the
            // document moved (ADR 0190, ADR 0230).
            mcp::Call::Undo => mcp::undo(&mut self.tabs.active_mut().session),
            mcp::Call::Findings => mcp::Answer::ok(mcp::findings(&self.tabs.active().session)),
            mcp::Call::Inspect(request) => {
                let window = self.window_state();
                match mcp::select_targets(window, request) {
                    Ok(window) => match serde_json::to_value(window) {
                        Ok(value) => mcp::Answer::ok(value),
                        Err(error) => mcp::Answer::refused(format!("the window cannot be reported: {error}")),
                    },
                    Err(sentence) => mcp::Answer::refused(sentence),
                }
            }
            mcp::Call::Preview(request) => {
                // The picture is drawn with the device the window already owns, and the framing is
                // the document's, so the picture a caller reads is the one a headless process draws
                // (ADR 0228).
                let previewer = self.render_state.clone().map(preview::ScenePreview::new);
                mcp::preview(&self.tabs.active().session, request, previewer.as_ref().map(|p| p as &dyn mcp::Previewer))
            }
            mcp::Call::Materials(request) => {
                let workshop = materials::Workshop::new(self.settings_store.materials());
                let previewer = self.render_state.clone().map(preview::ScenePreview::new);
                let writes = !matches!(
                    request.as_ref(),
                    materials::MaterialRequest::List { .. }
                        | materials::MaterialRequest::Libraries
                        | materials::MaterialRequest::Textures { .. }
                        | materials::MaterialRequest::Read { .. }
                        | materials::MaterialRequest::Preview { .. }
                );
                let answer =
                    mcp::material_request(request, &workshop, previewer.as_ref().map(|p| p as &dyn mcp::Previewer));
                let dry_run = answer.body().get("dry_run").and_then(serde_json::Value::as_bool) == Some(true);
                if writes && !answer.failed() && !dry_run {
                    // The next `ui_action show_material` may name the record this call just wrote;
                    // swap the fresh catalog in now instead of waiting for the watcher tick.
                    self.reload_materials();
                }
                answer
            }
            mcp::Call::Open(request) => self.open_surface(request.surface),
            mcp::Call::Ui(request) => self.apply_ui_action(request.clone()),
            mcp::Call::Sessions(request) => mcp::session_request(&self.session_store, request),
            mcp::Call::Calculate(request) => mcp::calculate_answer(request),
            mcp::Call::BlueprintCheck(request) => mcp::Answer::ok(mcp::blueprint::check_answer_for_session(
                &self.tabs.active().session,
                &request.blueprint,
            )),
            mcp::Call::BlueprintVerify(request) => {
                mcp::Answer::ok(mcp::blueprint::verify_answer(&self.tabs.active().session, request))
            }
            mcp::Call::Knowledge(request) => mcp::knowledge_answer(request),
            mcp::Call::Crop(request) => {
                let images = self.chat().conversation.images();
                mcp::image_crop(images, request)
            }
            mcp::Call::Dispatch(request) => {
                // A batch that arrives while a chat turn is open lands in the turn's own edit scope,
                // so a process that edits in several calls of one message leaves one undo entry
                // (ADR 0187, ADR 0230). The scope is read before the document is borrowed.
                let scope = self.chat().scope();
                let document = self.tabs.active_mut();
                // The save a caller asks for is the person's *Save* performed on their document, so
                // it goes through the same writer and to the same file (X114). A scene that was
                // never saved has no file yet, and the door says so instead of choosing a path.
                let writer = document.save_sink();
                let sink = writer.as_ref().map(|writer| writer as &dyn mcp::SceneSink);
                let answer = mcp::dispatch(&mut document.session, request, mcp::Door::Window { sink, scope });
                if answer.written() {
                    document.mark_saved();
                }
                answer
            }
        }
    }

    /// Opens or focuses one user-interface surface as view state (J36).
    ///
    /// The same view state the interface's own controls write: the Materials window, the active
    /// tab's Render place, Settings and the assistant panel. Nothing here touches the document, its
    /// revision or its undo history; the answer says so in the same words the `ui_open` tool
    /// publishes, and the action is named and highlighted on screen (J37).
    fn open_surface(&mut self, surface: mcp::Surface) -> mcp::Answer {
        match surface {
            mcp::Surface::Materials => self.material_window.open(),
            mcp::Surface::Render => self.tabs.active_mut().render_open = true,
            mcp::Surface::Settings => {
                self.settings_open = true;
                self.settings_notice = None;
            }
            mcp::Surface::Assistant => {
                self.assistant_open = true;
                self.chat_mut().focus_field();
            }
        }
        let sentence = self.announce_ui_action(
            format!("open {}", surface.word()),
            assistant_ui::FeedbackKind::Surface,
            surface_target(surface),
            None,
        );
        mcp::Answer::ok(serde_json::json!({
            "surface": surface.word(),
            "open": true,
            "view_state": true,
            "revision_moved": false,
            "highlighted": true,
            "action": sentence,
        }))
    }

    /// Closes one user-interface surface as view state (J37).
    fn close_surface(&mut self, surface: mcp::Surface) -> mcp::Answer {
        match surface {
            mcp::Surface::Materials => self.material_window.close(),
            mcp::Surface::Render => self.tabs.active_mut().render_open = false,
            mcp::Surface::Settings => self.settings_open = false,
            mcp::Surface::Assistant => self.assistant_open = false,
        }
        let sentence = self.announce_ui_action(
            format!("close {}", surface.word()),
            assistant_ui::FeedbackKind::Surface,
            surface_target(surface),
            None,
        );
        mcp::Answer::ok(serde_json::json!({
            "surface": surface.word(),
            "open": false,
            "view_state": true,
            "revision_moved": false,
            "highlighted": true,
            "action": sentence,
        }))
    }

    /// Records one assistant view action for the visible feedback and names it in the panel.
    fn announce_ui_action(
        &mut self,
        action: String,
        kind: assistant_ui::FeedbackKind,
        target: String,
        typed: Option<String>,
    ) -> String {
        let sentence = self.assistant_ui.record(action, kind, target, typed);
        for (_, document) in self.tabs.iter_mut() {
            document.chat.set_activity(None);
        }
        self.tabs.active_mut().chat.set_activity(Some(sentence.clone()));
        sentence
    }

    /// Looks up one target from the last completed frame's snapshot (U245).
    fn target_in_snapshot(&self, id: &str) -> Option<ui::Target> {
        self.ui_targets.iter().find(|target| target.id == id).cloned()
    }

    /// Refuses an unknown target id in the workspace language (U245).
    fn missing_target(&self, id: &str) -> mcp::Answer {
        let lang = self.settings.appearance.language.lang();
        mcp::Answer::refused(text::Message::UiTargetMissing.with(lang, [id.to_owned()]))
    }

    /// Refuses a target that is disabled or hidden, or command-backed (U245).
    fn guarded_target(&self, target: &ui::Target) -> Option<mcp::Answer> {
        let lang = self.settings.appearance.language.lang();
        if let Some(command) = &target.command {
            return Some(mcp::Answer::refused(
                text::Message::UiTargetCommandBound.with(lang, [target.id.clone(), command.clone()]),
            ));
        }
        if !target.visible {
            return Some(mcp::Answer::refused(text::Message::UiTargetHidden.with(lang, [target.id.clone()])));
        }
        if !target.enabled {
            let reason =
                target.tooltip.clone().or_else(|| target.value.clone()).unwrap_or_else(|| target.label.clone());
            return Some(mcp::Answer::refused(text::Message::UiTargetDisabled.with(lang, [target.id.clone(), reason])));
        }
        None
    }

    /// Answers a view-state action with one uniform JSON shape (U245).
    fn target_answer(
        &mut self,
        action: String,
        target: &str,
        kind: assistant_ui::FeedbackKind,
        typed: Option<String>,
        extra: serde_json::Value,
    ) -> mcp::Answer {
        let sentence = self.announce_ui_action(action, kind, target.to_owned(), typed);
        let mut body = serde_json::json!({
            "action": sentence,
            "target": target,
            "view_state": true,
            "revision_moved": false,
            "highlighted": true,
        });
        if let (Some(object), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
            for (key, value) in extra {
                object.insert(key.clone(), value.clone());
            }
        }
        mcp::Answer::ok(body)
    }

    /// Opens or focuses the surface, panel, tab or section named by a registered target (U245).
    fn open_target(&mut self, id: &str) -> mcp::Answer {
        use ui::targets::ids;
        let lang = self.settings.appearance.language.lang();
        let known = self.target_in_snapshot(id);
        let action = text::Message::UiActionOpenTarget.with(lang, [id.to_owned()]);
        match id {
            ids::SURFACE_MATERIALS => {
                self.material_window.open();
                return self.target_answer(
                    action,
                    ids::SURFACE_MATERIALS,
                    assistant_ui::FeedbackKind::Surface,
                    None,
                    serde_json::json!({"surface": "materials", "open": true}),
                );
            }
            ids::SURFACE_PROTOTYPES => {
                let library = self.tabs.active().session.prototypes_shared();
                let catalogue = self.tabs.active().session.catalogue_shared();
                self.prototype_window.open(&library, &catalogue);
                return self.target_answer(
                    action,
                    ids::SURFACE_PROTOTYPES,
                    assistant_ui::FeedbackKind::Surface,
                    None,
                    serde_json::json!({"surface": "prototypes", "open": true}),
                );
            }
            ids::SURFACE_RENDER => {
                self.tabs.active_mut().render_open = true;
                return self.target_answer(
                    action,
                    ids::SURFACE_RENDER,
                    assistant_ui::FeedbackKind::Surface,
                    None,
                    serde_json::json!({"surface": "render", "open": true}),
                );
            }
            ids::SURFACE_SETTINGS => {
                self.settings_open = true;
                self.settings_notice = None;
                return self.target_answer(
                    action,
                    ids::SURFACE_SETTINGS,
                    assistant_ui::FeedbackKind::Surface,
                    None,
                    serde_json::json!({"surface": "settings", "open": true}),
                );
            }
            ids::SURFACE_ASSISTANT => {
                self.assistant_open = true;
                self.chat_mut().focus_field();
                return self.target_answer(
                    action,
                    ids::SURFACE_ASSISTANT,
                    assistant_ui::FeedbackKind::Surface,
                    None,
                    serde_json::json!({"surface": "assistant", "open": true}),
                );
            }
            ids::HOME => {
                self.home_open = true;
                return self.target_answer(
                    action,
                    ids::HOME,
                    assistant_ui::FeedbackKind::Surface,
                    None,
                    serde_json::json!({"surface": "home", "open": true}),
                );
            }
            ids::PANEL_SCENE => {
                self.shell.panels.reveal_scene();
                self.sync_panels();
                return self.target_answer(
                    action,
                    ids::PANEL_SCENE,
                    assistant_ui::FeedbackKind::Panel,
                    None,
                    serde_json::json!({"panel": "scene", "state": "show"}),
                );
            }
            ids::PANEL_INSPECTOR => {
                self.shell.panels.inspector.visible = true;
                self.shell.panels.inspector.expanded = true;
                self.sync_panels();
                return self.target_answer(
                    action,
                    ids::PANEL_INSPECTOR,
                    assistant_ui::FeedbackKind::Panel,
                    None,
                    serde_json::json!({"panel": "inspector", "state": "show"}),
                );
            }
            _ => {}
        }
        if let Some(section_id) = id.strip_prefix("ui.settings.section.") {
            let Some(section) = SettingsSection::parse(section_id) else {
                return self.missing_target(id);
            };
            self.settings_open = true;
            self.settings_section = section;
            self.settings_notice = None;
            return self.target_answer(
                action,
                id,
                assistant_ui::FeedbackKind::Tab,
                None,
                serde_json::json!({"surface": "settings", "section": section_id}),
            );
        }
        if let Some(word) = id.strip_prefix("ui.materials.tab.") {
            let tab = match word {
                "materials" => ui::material_window::Tab::Materials,
                "textures" => ui::material_window::Tab::Textures,
                "procedural" => ui::material_window::Tab::Procedural,
                _ => return self.missing_target(id),
            };
            self.material_window.show_tab(tab);
            return self.target_answer(
                action,
                id,
                assistant_ui::FeedbackKind::Tab,
                None,
                serde_json::json!({"surface": "materials", "tab": word}),
            );
        }
        if let Some(word) = id.strip_prefix("ui.render.tab.") {
            let tab = match word {
                "setup" => ui::render_page::RenderTab::Setup,
                "adjust" => ui::render_page::RenderTab::Adjust,
                _ => return self.missing_target(id),
            };
            self.tabs.active_mut().render_open = true;
            let (settings, _, _, _) = self.tabs.active_mut().render_place.page_parts();
            settings.tab = tab;
            return self.target_answer(
                action,
                id,
                assistant_ui::FeedbackKind::Tab,
                None,
                serde_json::json!({"surface": "render", "tab": word}),
            );
        }
        if let Some(ref target) = known
            && matches!(target.kind, ui::TargetKind::Tab)
            && target.id.starts_with("ui.ribbon.tab.")
        {
            let tab_id = target.id.trim_start_matches("ui.ribbon.tab.");
            if let Some(tab) = ui::toolbars::spec::tabs().iter().find(|tab| tab.id == tab_id) {
                self.tabs.active_mut().editor.set_ribbon_tab(tab);
                self.tabs.active_mut().editor.set_ribbon_open(true);
                self.sync_ribbon_fold();
                return self.target_answer(
                    action,
                    id,
                    assistant_ui::FeedbackKind::Tab,
                    None,
                    serde_json::json!({"surface": "ribbon", "tab": tab_id}),
                );
            }
        }
        if known.is_none() {
            return self.missing_target(id);
        }
        mcp::Answer::refused(text::Message::UiTargetUnsupported.with(lang, [id.to_owned()]))
    }

    /// Presses one registered view-state control by id (U245).
    fn press_target(&mut self, id: &str) -> mcp::Answer {
        use ui::targets::ids;
        let lang = self.settings.appearance.language.lang();
        let target = self.target_in_snapshot(id);
        if let Some(target) = &target
            && let Some(refusal) = self.guarded_target(target)
        {
            return refusal;
        }
        // A material row that is scrolled out of the tree is still a stable id the agent may press
        // to reveal; the handler validates the record against the library.
        if target.is_none() && !id.starts_with("ui.materials.row.") {
            return self.missing_target(id);
        }
        let action = text::Message::UiActionPressTarget.with(lang, [id.to_owned()]);
        match id {
            ids::CONTROL_ASSISTANT_TOGGLE => {
                self.toggle_assistant();
                return self.target_answer(
                    action,
                    id,
                    assistant_ui::FeedbackKind::Click,
                    None,
                    serde_json::json!({"control": "assistant_toggle"}),
                );
            }
            ids::CONTROL_ASSISTANT_STOP => {
                self.chat_mut().stop();
                self.assistant_ui.clear();
                for (_, document) in self.tabs.iter_mut() {
                    document.chat.set_activity(None);
                }
                let sentence = self.announce_ui_action(action, assistant_ui::FeedbackKind::Click, id.to_owned(), None);
                self.assistant_ui.clear();
                for (_, document) in self.tabs.iter_mut() {
                    document.chat.set_activity(None);
                }
                return mcp::Answer::ok(serde_json::json!({
                    "action": sentence,
                    "target": id,
                    "control": "assistant_stop",
                    "view_state": true,
                    "revision_moved": false,
                    "highlighted": false,
                }));
            }
            ids::CONTROL_CHECK_SCENE | ids::CONTROL_FINDINGS_CHECK => {
                self.check_scene();
                return self.target_answer(
                    action,
                    id,
                    assistant_ui::FeedbackKind::Click,
                    None,
                    serde_json::json!({"control": "check_scene"}),
                );
            }
            ids::CONTROL_FIND_IN_TREE => {
                let found = self.tabs.active_mut().find_in_tree();
                if !found {
                    return mcp::Answer::refused("no node is selected to find in the tree: select a node first");
                }
                self.shell.panels.reveal_scene();
                return self.target_answer(
                    action,
                    id,
                    assistant_ui::FeedbackKind::Click,
                    None,
                    serde_json::json!({"control": "find_in_tree"}),
                );
            }
            ids::CONTROL_SETTINGS => {
                self.settings_open = true;
                self.settings_notice = None;
                return self.target_answer(
                    action,
                    id,
                    assistant_ui::FeedbackKind::Click,
                    None,
                    serde_json::json!({"control": "settings"}),
                );
            }
            ids::CONTROL_HOME => {
                self.home_open = true;
                return self.target_answer(
                    action,
                    id,
                    assistant_ui::FeedbackKind::Click,
                    None,
                    serde_json::json!({"control": "home"}),
                );
            }
            "ui.settings.done" => {
                self.settings_open = false;
                self.settings.sanitize();
                self.persist_settings();
                return self.target_answer(
                    action,
                    id,
                    assistant_ui::FeedbackKind::Click,
                    None,
                    serde_json::json!({"control": "settings_done"}),
                );
            }
            "ui.prototypes.control.new" => {
                self.prototype_window.new_draft();
                return self.target_answer(
                    action,
                    id,
                    assistant_ui::FeedbackKind::Click,
                    None,
                    serde_json::json!({"control": "prototypes_new"}),
                );
            }
            "ui.prototypes.control.duplicate" => {
                let library = self.tabs.active().session.prototypes_shared();
                self.prototype_window.duplicate_draft(&library, lang);
                return self.target_answer(
                    action,
                    id,
                    assistant_ui::FeedbackKind::Click,
                    None,
                    serde_json::json!({"control": "prototypes_duplicate"}),
                );
            }
            "ui.prototypes.control.instantiate" => {
                let library = self.tabs.active().session.prototypes_shared();
                let Some(act) = self.prototype_window.instantiate_selected(&library, lang) else {
                    let reason = self.prototype_window.status().unwrap_or("the prototype card is invalid").to_owned();
                    return mcp::Answer::refused(reason);
                };
                return match self.apply_prototype_act(act, lang) {
                    Ok(()) => self.target_answer(
                        action,
                        id,
                        assistant_ui::FeedbackKind::Click,
                        None,
                        serde_json::json!({"control": "prototypes_instantiate"}),
                    ),
                    Err(error) => mcp::Answer::refused(error),
                };
            }
            "ui.prototypes.control.save" => {
                let Some(act) = self.prototype_window.save_act() else {
                    let reason = self.prototype_window.status().unwrap_or("the prototype draft is invalid").to_owned();
                    return mcp::Answer::refused(reason);
                };
                return match self.apply_prototype_act(act, lang) {
                    Ok(()) => self.target_answer(
                        action,
                        id,
                        assistant_ui::FeedbackKind::Click,
                        None,
                        serde_json::json!({"control": "prototypes_save"}),
                    ),
                    Err(error) => mcp::Answer::refused(error),
                };
            }
            "ui.render.back" => {
                self.tabs.active_mut().render_open = false;
                return self.target_answer(
                    action,
                    id,
                    assistant_ui::FeedbackKind::Click,
                    None,
                    serde_json::json!({"control": "render_back"}),
                );
            }
            _ => {}
        }
        if let Some(card_id) = id.strip_prefix("ui.prototypes.control.build_card.") {
            let act = ui::prototype_window::Act::BuildCard { card: card_id.to_owned() };
            return match self.apply_prototype_act(act, lang) {
                Ok(()) => self.target_answer(
                    action,
                    id,
                    assistant_ui::FeedbackKind::Click,
                    None,
                    serde_json::json!({"control": "prototypes_build_card", "card": card_id}),
                ),
                Err(error) => mcp::Answer::refused(error),
            };
        }
        if let Some(id) = id.strip_prefix("ui.materials.row.") {
            let Some(value) = id.parse::<u32>().ok().and_then(materials::MaterialId::new) else {
                return self.missing_target(id);
            };
            let library = self.tabs.active().session.materials_shared();
            match self.material_window.reveal_material(&library, Some(value), None) {
                Ok(selected) => {
                    self.material_window.open();
                    return self.target_answer(
                        action,
                        &format!("ui.materials.row.{}", selected.get()),
                        assistant_ui::FeedbackKind::Click,
                        None,
                        serde_json::json!({"material": selected.get()}),
                    );
                }
                Err(error) => return mcp::Answer::refused(error.sentence(lang)),
            }
        }
        if let Some(word) = id.strip_prefix("ui.materials.tab.") {
            let tab = match word {
                "materials" => Some(ui::material_window::Tab::Materials),
                "textures" => Some(ui::material_window::Tab::Textures),
                "procedural" => Some(ui::material_window::Tab::Procedural),
                _ => None,
            };
            if let Some(tab) = tab {
                self.material_window.show_tab(tab);
                return self.target_answer(
                    action,
                    id,
                    assistant_ui::FeedbackKind::Click,
                    None,
                    serde_json::json!({"tab": word}),
                );
            }
        }
        if let Some(section_id) = id.strip_prefix("ui.settings.section.")
            && let Some(section) = SettingsSection::parse(section_id)
        {
            self.settings_section = section;
            return self.target_answer(
                action,
                id,
                assistant_ui::FeedbackKind::Click,
                None,
                serde_json::json!({"section": section_id}),
            );
        }
        if let Some(word) = id.strip_prefix("ui.render.tab.") {
            let tab = match word {
                "setup" => Some(ui::render_page::RenderTab::Setup),
                "adjust" => Some(ui::render_page::RenderTab::Adjust),
                _ => None,
            };
            if let Some(tab) = tab {
                let (settings, _, _, _) = self.tabs.active_mut().render_place.page_parts();
                settings.tab = tab;
                return self.target_answer(
                    action,
                    id,
                    assistant_ui::FeedbackKind::Tab,
                    None,
                    serde_json::json!({"surface": "render", "tab": word}),
                );
            }
        }
        if let Some(word) = id.strip_prefix("ui.ribbon.tab.")
            && let Some(tab) = ui::toolbars::spec::tabs().iter().find(|tab| tab.id == word)
        {
            self.tabs.active_mut().editor.set_ribbon_tab(tab);
            self.tabs.active_mut().editor.set_ribbon_open(true);
            self.sync_ribbon_fold();
            return self.target_answer(
                action,
                id,
                assistant_ui::FeedbackKind::Tab,
                None,
                serde_json::json!({"surface": "ribbon", "tab": word}),
            );
        }
        if let Some(raw) = id.strip_prefix("ui.header.tab.")
            && let Some(tab_id) = raw.parse::<u64>().ok().map(TabId)
        {
            if self.tabs.activate(tab_id) {
                let title = self.tabs.active().file_name(text::Lang::En);
                return self.target_answer(
                    action,
                    id,
                    assistant_ui::FeedbackKind::Tab,
                    None,
                    serde_json::json!({"title": title}),
                );
            }
            return mcp::Answer::refused(format!("there is no tab `{raw}` to select"));
        }
        mcp::Answer::refused(text::Message::UiTargetNotPressable.with(lang, [id.to_owned()]))
    }

    /// Gives keyboard focus to one registered field by id (U245).
    fn focus_target(&mut self, id: &str) -> mcp::Answer {
        use ui::targets::ids;
        let lang = self.settings.appearance.language.lang();
        let Some(target) = self.target_in_snapshot(id) else {
            return self.missing_target(id);
        };
        if let Some(refusal) = self.guarded_target(&target) {
            return refusal;
        }
        match id {
            ids::FIELD_ASSISTANT_INPUT => {
                self.assistant_open = true;
                self.chat_mut().focus_field();
            }
            ids::FIELD_TREE_FILTER => {
                self.shell.panels.reveal_scene();
                self.pending_focus = Some(mcp::UiField::TreeFilter);
            }
            _ => {
                return mcp::Answer::refused(text::Message::UiTargetUnsupported.with(lang, [id.to_owned()]));
            }
        }
        let action = text::Message::UiActionFocusTarget.with(lang, [id.to_owned()]);
        self.target_answer(action, id, assistant_ui::FeedbackKind::Focus, None, serde_json::json!({}))
    }

    /// Fills one registered field by id (U245).
    fn type_target(&mut self, id: &str, text: String) -> mcp::Answer {
        use ui::targets::ids;
        let lang = self.settings.appearance.language.lang();
        const MAX_TYPE_CHARS: usize = 4096;
        if text.chars().count() > MAX_TYPE_CHARS {
            return mcp::Answer::refused(text::Message::UiTargetTextTooLong.with(lang, [MAX_TYPE_CHARS.to_string()]));
        }
        let Some(target) = self.target_in_snapshot(id) else {
            return self.missing_target(id);
        };
        if let Some(refusal) = self.guarded_target(&target) {
            return refusal;
        }
        if id.starts_with("ui.prototypes.field.") {
            if !self.prototype_window.type_target(id, &text) {
                return mcp::Answer::refused(text::Message::UiTargetUnsupported.with(lang, [id.to_owned()]));
            }
            let action = text::Message::UiActionTypeTarget.with(lang, [id.to_owned(), text.clone()]);
            return self.target_answer(
                action,
                id,
                assistant_ui::FeedbackKind::Type,
                Some(text.clone()),
                serde_json::json!({"text": text}),
            );
        }
        match id {
            ids::FIELD_ASSISTANT_INPUT => {
                self.assistant_open = true;
                let chat = self.chat_mut();
                chat.set_input(text.clone());
                chat.focus_field();
            }
            ids::FIELD_TREE_FILTER => {
                self.shell.panels.reveal_scene();
                self.tabs.active_mut().editor.tree_filter_mut().search = text.clone();
                self.pending_focus = Some(mcp::UiField::TreeFilter);
            }
            _ => {
                return mcp::Answer::refused(text::Message::UiTargetUnsupported.with(lang, [id.to_owned()]));
            }
        }
        let action = text::Message::UiActionTypeTarget.with(lang, [id.to_owned(), text.clone()]);
        self.target_answer(
            action,
            id,
            assistant_ui::FeedbackKind::Type,
            Some(text.clone()),
            serde_json::json!({"text": text}),
        )
    }

    /// Selects one registered row, tab or item by id (U245).
    fn select_target(&mut self, id: &str) -> mcp::Answer {
        let lang = self.settings.appearance.language.lang();
        let target = self.target_in_snapshot(id);
        if let Some(target) = &target
            && let Some(refusal) = self.guarded_target(target)
        {
            return refusal;
        }
        // Tree and material rows carry model ids, so an off-screen row is still selectable by its
        // stable id and its handler validates the node or record against the scene or library.
        let model_row = id.starts_with("ui.tree.node.") || id.starts_with("ui.materials.row.");
        if target.is_none() && !model_row {
            return self.missing_target(id);
        }
        let action = text::Message::UiActionSelectTarget.with(lang, [id.to_owned()]);
        if id.starts_with("ui.findings.row.")
            && let Some(value) = target.as_ref().and_then(|target| target.value.as_deref())
            && let Some(raw) = value.strip_prefix("nodes:")
        {
            let nodes: Vec<model::Id> =
                raw.split(',').filter_map(|part| part.parse::<u64>().ok().and_then(model::Id::new)).collect();
            let project = self.tabs.active().session.project();
            if nodes.is_empty() || nodes.iter().any(|node| !project.contains_node(*node)) {
                return mcp::Answer::refused("the finding row names no node present in the scene");
            }
            let document = self.tabs.active_mut();
            document.editor.select_nodes(nodes.clone());
            if let Err(error) = document.sync_selection() {
                return mcp::Answer::refused(error);
            }
            document.find_in_tree();
            self.shell.panels.reveal_scene();
            let selected: Vec<u64> = nodes.iter().map(|id| id.get()).collect();
            return self.target_answer(
                action,
                id,
                assistant_ui::FeedbackKind::Navigate,
                None,
                serde_json::json!({"selection": selected}),
            );
        }
        if let Some(prototype_id) = id.strip_prefix("ui.prototypes.row.") {
            let library = self.tabs.active().session.prototypes_shared();
            let catalogue = self.tabs.active().session.catalogue_shared();
            if library.get(prototype_id).is_none() {
                return self.missing_target(id);
            }
            self.prototype_window.select_prototype(prototype_id, &library, &catalogue);
            return self.target_answer(
                action,
                id,
                assistant_ui::FeedbackKind::Navigate,
                None,
                serde_json::json!({"prototype": prototype_id}),
            );
        }
        if let Some(raw) = id.strip_prefix("ui.tree.node.") {
            let Some(node) = raw.parse::<u64>().ok().and_then(model::Id::new) else {
                return self.missing_target(id);
            };
            let project = self.tabs.active().session.project();
            if node.get() == project.root().id().get() || !project.contains_node(node) {
                return mcp::Answer::refused(format!(
                    "node {} is not in the active scene's tree: `query` reports the ids that exist",
                    node.get()
                ));
            }
            let document = self.tabs.active_mut();
            document.editor.select_nodes(vec![node]);
            if let Err(error) = document.sync_selection() {
                return mcp::Answer::refused(error);
            }
            return self.target_answer(
                action,
                id,
                assistant_ui::FeedbackKind::Navigate,
                None,
                serde_json::json!({"selection": [node.get()]}),
            );
        }
        if let Some(raw) = id.strip_prefix("ui.materials.row.") {
            let Some(material) = raw.parse::<u32>().ok().and_then(materials::MaterialId::new) else {
                return self.missing_target(id);
            };
            let library = self.tabs.active().session.materials_shared();
            return match self.material_window.reveal_material(&library, Some(material), None) {
                Ok(selected) => self.target_answer(
                    action,
                    id,
                    assistant_ui::FeedbackKind::Navigate,
                    None,
                    serde_json::json!({"material": selected.get()}),
                ),
                Err(error) => mcp::Answer::refused(error.sentence(lang)),
            };
        }
        if let Some(raw) = id.strip_prefix("ui.header.tab.")
            && let Some(tab_id) = raw.parse::<u64>().ok().map(TabId)
        {
            if self.tabs.activate(tab_id) {
                let title = self.tabs.active().file_name(text::Lang::En);
                return self.target_answer(
                    action,
                    id,
                    assistant_ui::FeedbackKind::Tab,
                    None,
                    serde_json::json!({"title": title}),
                );
            }
            return mcp::Answer::refused(format!("there is no tab `{raw}` to select"));
        }
        if let Some(section_id) = id.strip_prefix("ui.settings.section.")
            && let Some(section) = SettingsSection::parse(section_id)
        {
            self.settings_section = section;
            return self.target_answer(
                action,
                id,
                assistant_ui::FeedbackKind::Tab,
                None,
                serde_json::json!({"section": section_id}),
            );
        }
        if let Some(word) = id.strip_prefix("ui.materials.tab.") {
            let tab = match word {
                "materials" => Some(ui::material_window::Tab::Materials),
                "textures" => Some(ui::material_window::Tab::Textures),
                "procedural" => Some(ui::material_window::Tab::Procedural),
                _ => None,
            };
            if let Some(tab) = tab {
                self.material_window.show_tab(tab);
                return self.target_answer(
                    action,
                    id,
                    assistant_ui::FeedbackKind::Tab,
                    None,
                    serde_json::json!({"tab": word}),
                );
            }
        }
        if let Some(word) = id.strip_prefix("ui.render.tab.") {
            let tab = match word {
                "setup" => Some(ui::render_page::RenderTab::Setup),
                "adjust" => Some(ui::render_page::RenderTab::Adjust),
                _ => None,
            };
            if let Some(tab) = tab {
                let (settings, _, _, _) = self.tabs.active_mut().render_place.page_parts();
                settings.tab = tab;
                return self.target_answer(
                    action,
                    id,
                    assistant_ui::FeedbackKind::Tab,
                    None,
                    serde_json::json!({"tab": word}),
                );
            }
        }
        mcp::Answer::refused(text::Message::UiTargetUnsupported.with(lang, [id.to_owned()]))
    }

    /// Reveals and scrolls one registered row or panel into view (U245).
    fn reveal_target(&mut self, id: &str) -> mcp::Answer {
        use ui::targets::ids;
        let lang = self.settings.appearance.language.lang();
        let target = self.target_in_snapshot(id);
        if let Some(target) = &target
            && let Some(refusal) = self.guarded_target(target)
        {
            return refusal;
        }
        let model_row = id.starts_with("ui.tree.node.") || id.starts_with("ui.materials.row.");
        if target.is_none() && !model_row {
            return self.missing_target(id);
        }
        let action = text::Message::UiActionRevealTarget.with(lang, [id.to_owned()]);
        if let Some(raw) = id.strip_prefix("ui.tree.node.") {
            let Some(node) = raw.parse::<u64>().ok().and_then(model::Id::new) else {
                return self.missing_target(id);
            };
            let document = self.tabs.active_mut();
            let project = document.session.project();
            if node.get() == project.root().id().get() || !project.contains_node(node) {
                return mcp::Answer::refused(format!(
                    "node {} has no scene-tree row to reveal: `query` reports the ids that exist",
                    node.get()
                ));
            }
            document.editor.select_node(Some(node));
            document.editor.find_in_tree(project);
            self.shell.panels.reveal_scene();
            return self.target_answer(
                action,
                id,
                assistant_ui::FeedbackKind::Navigate,
                None,
                serde_json::json!({"node": node.get()}),
            );
        }
        if let Some(raw) = id.strip_prefix("ui.materials.row.") {
            let Some(material) = raw.parse::<u32>().ok().and_then(materials::MaterialId::new) else {
                return self.missing_target(id);
            };
            let library = self.tabs.active().session.materials_shared();
            return match self.material_window.reveal_material(&library, Some(material), None) {
                Ok(selected) => self.target_answer(
                    action,
                    id,
                    assistant_ui::FeedbackKind::Navigate,
                    None,
                    serde_json::json!({"material": selected.get()}),
                ),
                Err(error) => mcp::Answer::refused(error.sentence(lang)),
            };
        }
        match id {
            ids::PANEL_SCENE => self.shell.panels.reveal_scene(),
            ids::PANEL_INSPECTOR => {
                self.shell.panels.inspector.visible = true;
                self.shell.panels.inspector.expanded = true;
            }
            ids::SURFACE_ASSISTANT => self.assistant_open = true,
            ids::SURFACE_SETTINGS => {
                self.settings_open = true;
                self.settings_notice = None;
            }
            ids::SURFACE_MATERIALS => self.material_window.open(),
            ids::SURFACE_RENDER => self.tabs.active_mut().render_open = true,
            _ => {
                return mcp::Answer::refused(text::Message::UiTargetUnsupported.with(lang, [id.to_owned()]));
            }
        }
        self.target_answer(action, id, assistant_ui::FeedbackKind::Navigate, None, serde_json::json!({}))
    }

    /// Highlights one registered target on screen without changing anything else (U245).
    fn highlight_target(&mut self, id: &str) -> mcp::Answer {
        use ui::targets::ids;
        let lang = self.settings.appearance.language.lang();
        let target = self.target_in_snapshot(id);
        let rect = match &target {
            Some(target) => target.rect,
            None => {
                // The selected material's row may be scrolled out of the tree; its card and
                // preview (the same rectangle `show_material` marks) still give a visible target.
                let material = id == ids::MATERIAL_ROW
                    || id
                        .strip_prefix("ui.materials.row.")
                        .and_then(|raw| raw.parse::<u32>().ok())
                        .and_then(materials::MaterialId::new)
                        .is_some_and(|wanted| self.material_window.selected_material() == Some(wanted));
                if !material {
                    return self.missing_target(id);
                }
                self.material_window.material_rect()
            }
        };
        if let Some(rect) = rect {
            self.assistant_ui.remember_rect(id.to_owned(), rect);
        }
        let action = text::Message::UiActionHighlightTarget.with(lang, [id.to_owned()]);
        self.target_answer(action, id, assistant_ui::FeedbackKind::Navigate, None, serde_json::json!({}))
    }

    /// Performs one `ui_action` on the window's view state (J37).
    ///
    /// Every branch changes only what the window shows: tabs, panel visibility and fold, selection,
    /// tree reveal/filter, field focus/text and named controls. None touches the document, its
    /// revision or its undo history, so every branch is allowed in plan mode. The answer names the
    /// action and says the revision did not move, and the action is recorded for the visible
    /// highlight and the status/panel sentence.
    fn apply_ui_action(&mut self, request: mcp::UiRequest) -> mcp::Answer {
        use mcp::UiRequest;
        match request {
            UiRequest::Open { surface } => self.open_surface(surface),
            UiRequest::Close { surface } => self.close_surface(surface),
            UiRequest::SwitchTab { index } => {
                let ids: Vec<TabId> = self.tabs.iter().map(|(id, _)| id).collect();
                let Some(id) = ids.get(index).copied() else {
                    return mcp::Answer::refused(format!(
                        "there is no tab at index {index}: the window has {} open tab(s), 0 to {}",
                        ids.len(),
                        ids.len().saturating_sub(1)
                    ));
                };
                if self.tabs.activate(id) {
                    let sentence = self.announce_ui_action(
                        format!("switch to tab {index}"),
                        assistant_ui::FeedbackKind::Tab,
                        "ui.header".to_owned(),
                        None,
                    );
                    let title = self.tabs.active().file_name(text::Lang::En);
                    return mcp::Answer::ok(serde_json::json!({
                        "action": sentence,
                        "tab": index,
                        "title": title,
                        "view_state": true,
                        "revision_moved": false,
                        "highlighted": true,
                    }));
                }
                mcp::Answer::refused(format!("tab {index} could not be activated"))
            }
            UiRequest::Panel { panel, state } => {
                use mcp::{UiPanel, UiPanelState};
                let target = match panel {
                    UiPanel::Scene => "ui.panel.scene",
                    UiPanel::Inspector => "ui.panel.inspector",
                };
                match (panel, state) {
                    (UiPanel::Scene, UiPanelState::Show) => self.shell.panels.reveal_scene(),
                    (UiPanel::Scene, UiPanelState::Hide) => self.shell.panels.scene.visible = false,
                    (UiPanel::Scene, UiPanelState::Fold) => self.shell.panels.scene.expanded = false,
                    (UiPanel::Scene, UiPanelState::Unfold) => self.shell.panels.unfold_scene(),
                    (UiPanel::Inspector, UiPanelState::Show) => {
                        self.shell.panels.inspector.visible = true;
                        self.shell.panels.inspector.expanded = true;
                    }
                    (UiPanel::Inspector, UiPanelState::Hide) => self.shell.panels.inspector.visible = false,
                    (UiPanel::Inspector, UiPanelState::Fold) => self.shell.panels.inspector.expanded = false,
                    (UiPanel::Inspector, UiPanelState::Unfold) => self.shell.panels.inspector.expanded = true,
                }
                self.sync_panels();
                let sentence = self.announce_ui_action(
                    format!("{} panel {}", state.word(), panel.word()),
                    assistant_ui::FeedbackKind::Panel,
                    target.to_owned(),
                    None,
                );
                mcp::Answer::ok(serde_json::json!({
                    "action": sentence,
                    "panel": panel.word(),
                    "state": state.word(),
                    "view_state": true,
                    "revision_moved": false,
                    "highlighted": true,
                }))
            }
            UiRequest::Select { nodes } => {
                let project = self.tabs.active().session.project();
                for node in &nodes {
                    if node.get() == project.root().id().get() || !project.contains_node(*node) {
                        return mcp::Answer::refused(format!(
                            "node {} is not in the active scene's tree: `query` reports the ids that exist",
                            node.get()
                        ));
                    }
                }
                let count = nodes.len();
                let document = self.tabs.active_mut();
                document.editor.select_nodes(nodes);
                if let Err(error) = document.sync_selection() {
                    return mcp::Answer::refused(error);
                }
                let target = if count == 0 { "ui.viewport" } else { "ui.panel.scene" };
                let sentence = self.announce_ui_action(
                    format!("select {count} node(s)"),
                    assistant_ui::FeedbackKind::Navigate,
                    target.to_owned(),
                    None,
                );
                let selected: Vec<u64> = self.tabs.active().editor.selected_nodes().iter().map(|id| id.get()).collect();
                mcp::Answer::ok(serde_json::json!({
                    "action": sentence,
                    "selection": selected,
                    "view_state": true,
                    "revision_moved": false,
                    "highlighted": true,
                }))
            }
            UiRequest::FindInTree { node, text } => {
                let document = self.tabs.active_mut();
                if let Some(node) = node {
                    let project = document.session.project();
                    if node.get() == project.root().id().get() || !project.contains_node(node) {
                        return mcp::Answer::refused(format!(
                            "node {} has no scene-tree row to reveal: `query` reports the ids that exist",
                            node.get()
                        ));
                    }
                    document.editor.select_node(Some(node));
                    document.editor.find_in_tree(project);
                }
                if let Some(text) = text {
                    document.editor.tree_filter_mut().search = text;
                }
                self.shell.panels.reveal_scene();
                let sentence = self.announce_ui_action(
                    "find in tree".to_owned(),
                    assistant_ui::FeedbackKind::Navigate,
                    "ui.panel.scene".to_owned(),
                    None,
                );
                let selected: Vec<u64> = self.tabs.active().editor.selected_nodes().iter().map(|id| id.get()).collect();
                mcp::Answer::ok(serde_json::json!({
                    "action": sentence,
                    "selection": selected,
                    "view_state": true,
                    "revision_moved": false,
                    "highlighted": true,
                }))
            }
            UiRequest::Focus { field } => {
                match field {
                    mcp::UiField::AssistantInput => {
                        self.assistant_open = true;
                        self.chat_mut().focus_field();
                    }
                    mcp::UiField::TreeFilter => {
                        self.shell.panels.reveal_scene();
                        self.pending_focus = Some(field);
                    }
                }
                let target = field_target(field);
                let sentence = self.announce_ui_action(
                    format!("focus {}", field.word()),
                    assistant_ui::FeedbackKind::Focus,
                    target.to_owned(),
                    None,
                );
                mcp::Answer::ok(serde_json::json!({
                    "action": sentence,
                    "field": field.word(),
                    "view_state": true,
                    "revision_moved": false,
                    "highlighted": true,
                }))
            }
            UiRequest::Type { field, text } => {
                match field {
                    mcp::UiField::AssistantInput => {
                        self.assistant_open = true;
                        let chat = self.chat_mut();
                        chat.set_input(text.clone());
                        chat.focus_field();
                    }
                    mcp::UiField::TreeFilter => {
                        self.shell.panels.reveal_scene();
                        self.tabs.active_mut().editor.tree_filter_mut().search = text.clone();
                        self.pending_focus = Some(field);
                    }
                }
                let target = field_target(field);
                let sentence = self.announce_ui_action(
                    format!("type into {}", field.word()),
                    assistant_ui::FeedbackKind::Type,
                    target.to_owned(),
                    Some(text.clone()),
                );
                mcp::Answer::ok(serde_json::json!({
                    "action": sentence,
                    "field": field.word(),
                    "text": text,
                    "view_state": true,
                    "revision_moved": false,
                    "highlighted": true,
                }))
            }
            UiRequest::Click { control } => {
                use mcp::UiControl;
                let target = match control {
                    UiControl::AssistantToggle => ui::targets::ids::CONTROL_ASSISTANT_TOGGLE,
                    UiControl::AssistantStop => ui::targets::ids::CONTROL_ASSISTANT_STOP,
                    UiControl::FindInTree => ui::targets::ids::CONTROL_FIND_IN_TREE,
                };
                match control {
                    UiControl::AssistantToggle => self.toggle_assistant(),
                    UiControl::AssistantStop => {
                        self.chat_mut().stop();
                        self.assistant_ui.clear();
                    }
                    UiControl::FindInTree => {
                        let found = self.tabs.active_mut().find_in_tree();
                        if !found {
                            return mcp::Answer::refused(
                                "no node is selected to find in the tree: select a node first",
                            );
                        }
                        self.shell.panels.reveal_scene();
                    }
                }
                let sentence = self.announce_ui_action(
                    format!("click {}", control.word()),
                    assistant_ui::FeedbackKind::Click,
                    target.to_owned(),
                    None,
                );
                let stopping = matches!(control, UiControl::AssistantStop);
                if stopping {
                    // Stopping clears the highlight and the panel's activity line (J37), while the
                    // action log still records that Stop was pressed.
                    self.assistant_ui.clear();
                    for (_, document) in self.tabs.iter_mut() {
                        document.chat.set_activity(None);
                    }
                }
                mcp::Answer::ok(serde_json::json!({
                    "action": sentence,
                    "control": control.word(),
                    "view_state": true,
                    "revision_moved": false,
                    "highlighted": !stopping,
                }))
            }
            UiRequest::ShowMaterial { id, name, materials_tab } => {
                let lang = self.settings.appearance.language.lang();
                let library = self.tabs.active().session.materials_shared();
                let selecting = id.is_some() || name.is_some();
                let (action, kind, target) = if selecting {
                    let id = match id {
                        Some(value) => match materials::MaterialId::new(value) {
                            Some(id) => Some(id),
                            None => {
                                return mcp::Answer::refused(
                                    text::Message::MaterialShowMissingId.with(lang, [value.to_string()]),
                                );
                            }
                        },
                        None => None,
                    };
                    let revealed = self.material_window.reveal_material(&library, id, name.as_deref());
                    let selected = match revealed {
                        Ok(selected) => selected,
                        Err(error) => return mcp::Answer::refused(error.sentence(lang)),
                    };
                    let action = match (id, name.as_deref()) {
                        (Some(id), _) => format!("show material {}", id.get()),
                        (None, Some(name)) => format!("show material {name}"),
                        (None, None) => format!("show material {}", selected.get()),
                    };
                    (action, assistant_ui::FeedbackKind::Navigate, "ui.materials.material".to_owned())
                } else {
                    let tab = match materials_tab {
                        Some(mcp::MaterialsTab::Textures) => ui::material_window::Tab::Textures,
                        Some(mcp::MaterialsTab::Procedural) => ui::material_window::Tab::Procedural,
                        Some(mcp::MaterialsTab::Materials) | None => ui::material_window::Tab::Materials,
                    };
                    self.material_window.show_tab(tab);
                    (
                        format!("show materials {}", tab.word()),
                        assistant_ui::FeedbackKind::Tab,
                        "ui.surface.materials".to_owned(),
                    )
                };
                let sentence = self.announce_ui_action(action, kind, target, None);
                let state = self.materials_state();
                mcp::Answer::ok(serde_json::json!({
                    "action": sentence,
                    "surface": "materials",
                    "open": state.open,
                    "tab": state.tab,
                    "selected": state.selected,
                    "visible_rows": state.visible_rows,
                    "materials": state,
                    "view_state": true,
                    "revision_moved": false,
                    "highlighted": true,
                }))
            }
            UiRequest::OpenTarget { id } => self.open_target(&id),
            UiRequest::Press { id } => self.press_target(&id),
            UiRequest::FocusTarget { id } => self.focus_target(&id),
            UiRequest::TypeTarget { id, text } => self.type_target(&id, text),
            UiRequest::SelectTarget { id } => self.select_target(&id),
            UiRequest::Reveal { id } => self.reveal_target(&id),
            UiRequest::Highlight { id } => self.highlight_target(&id),
        }
    }

    /// Gives a pending keyboard focus to the named field after the widgets have drawn (J37).
    fn apply_pending_focus(&mut self, ctx: &egui::Context) {
        let Some(field) = self.pending_focus.take() else {
            return;
        };
        match field {
            mcp::UiField::AssistantInput => self.chat_mut().focus_field(),
            mcp::UiField::TreeFilter => {
                ctx.memory_mut(|memory| memory.request_focus(egui::Id::unique(ui::TREE_SEARCH_ID)));
            }
        }
    }

    /// Whether a gesture holds the window, so a command would land in the middle of it.
    ///
    /// A dispatch happens between frames and so can never interleave with a gizmo drag; the two
    /// gestures that outlive a frame are a piece carried by the pointer and a question waiting for
    /// the person's answer, and both mean "not now" rather than "move the document" (ADR 0187).
    fn gesture_in_flight(&self) -> bool {
        self.pending_question.is_some() || self.mesh_export.is_some() || self.tabs.active().holding_piece()
    }

    /// Gives every tab the model the workspace names, and takes it away when it names none.
    ///
    /// Two ways to one loop (ADR 0189, ADR 0230), and the process wins: a command the workshop typed
    /// starts an agent that owns the loop itself, and the endpoint is the OpenAI-compatible wire the
    /// panel asks only while that command is empty. Both are settings and the channel is the
    /// window's, so the two are read every frame and every tab is handed the answer; a backend this
    /// shell did not create — a test's script — is left alone.
    ///
    /// Every tab and not only the one in front: the backend is part of the tab's own conversation, so
    /// a settings change reaches the scenes that are not on screen and a tab that comes forward is
    /// already able to send (J24). A tab with a turn in flight keeps its backend until that turn is
    /// over, because the answer belongs to the process that is running it.
    ///
    /// The key is not read here: it belongs to the message that needs it, so no frame touches the
    /// file and the homes are named by the sentence a turn answers with when neither has one.
    fn apply_assistant(&mut self) {
        let assistant = self.settings.assistant.clone();
        let program = mcp::Program::parse(&assistant.agent);
        // A process wins the loop, so a wrong address matters only while no process is named: the
        // panel then answers the clause the settings page would have shown (ADR 0189).
        let problem = match (&program, assistant.problem()) {
            (None, Some(problem)) => Some(problem),
            _ => None,
        };
        let endpoint = match (program.clone(), assistant.endpoint_to_ask()) {
            (None, Some(base_url)) => Some(mcp::Endpoint::new(base_url, assistant.model.trim())),
            _ => None,
        };
        let folder = self.settings_store.folder().map(std::path::Path::to_path_buf);
        let channel_open = self.channel.is_some();
        for (_, document) in self.tabs.iter_mut() {
            let path = document.path().map(std::path::Path::to_path_buf);
            document.chat.apply_sessions(self.session_store.clone());
            document.chat.set_project_path(path.as_deref());
            document.chat.apply_agent(program.clone(), channel_open);
            document.chat.apply_problem(problem);
            document.chat.apply_model(endpoint.clone(), folder.clone(), assistant.idle_timeout());
            document.chat.apply_limits(&assistant);
        }
    }

    /// Drives the assistant's turn one step, at the frame boundary (ADR 0187).
    ///
    /// A turn asks the model for one reply per frame and dispatches at most one batch per frame, so
    /// the person's Stop lands between two calls and a drag is never interleaved with an answer. A
    /// gesture in flight pauses the turn instead of failing it: the next frame that has the window
    /// to itself carries on.
    ///
    /// Only the tab in front is served, so a turn in a scene the person is not looking at pauses
    /// where it stopped: its reply stays in flight in its own backend and resumes the frame its tab
    /// comes forward again, which is what makes switching tabs cost no answer (J24).
    fn serve_chat(&mut self, lang: text::Lang) {
        if self.gesture_in_flight() {
            return;
        }
        let workshop = materials::Workshop::new(self.settings_store.materials());
        let window = self.chat().is_busy().then(|| self.window_state());
        let mut surfaces = Vec::new();
        let mut actions = Vec::new();
        let previewer = self.render_state.clone().map(preview::ScenePreview::new);
        {
            let document = self.tabs.active_mut();
            document.chat.serve(crate::chat::ServeInput {
                session: &mut document.session,
                lang,
                workshop: &workshop,
                window: window.as_ref(),
                surfaces: &mut surfaces,
                actions: &mut actions,
                previewer: previewer.as_ref().map(|p| p as &dyn mcp::Previewer),
            });
        }
        for surface in surfaces {
            let _ = self.open_surface(surface);
        }
        for action in actions {
            if matches!(action, mcp::UiRequest::ShowMaterial { .. }) {
                // A `materials` tool call earlier in this turn may have just written the record
                // `show_material` names; carry the fresh catalog into the reveal.
                self.reload_materials();
            }
            let _ = self.apply_ui_action(action);
        }
    }

    /// Draws the assistant panel and performs the one action it asked for.
    ///
    /// The mode switch is the session's, so it survives a panel close and dies with the tab; leaving
    /// build ends a running turn at its next call boundary, because an answer that started while the
    /// agent could write must not keep writing after the person dropped to plan (ADR 0190). The
    /// rules' findings are re-read when the document moves, never per frame: the list is derived and
    /// the pass walks the tree (ADR 0191). The gesture is handed in so Send waits while a drag or a
    /// pending question has the window; whether the turn is running is the panel's own state, which
    /// is what draws Stop.
    fn assistant(&mut self, ctx: &egui::Context) {
        if !self.assistant_open {
            return;
        }
        let lang = ui::language(ctx);
        let mode = self.tabs.active().session.agent_mode();
        let held = self.gesture_in_flight();
        let open = &mut self.assistant_open;
        let document = self.tabs.active_mut();
        document.chat.refresh_findings(&document.session);
        match document.chat.show(ctx, open, mode, lang, held) {
            ChatAction::None => {}
            ChatAction::Send => {
                let text = self.chat().input.trim().to_owned();
                self.send_chat(text, lang);
            }
            ChatAction::Stop => {
                self.chat_mut().stop();
                self.assistant_ui.clear();
                for (_, document) in self.tabs.iter_mut() {
                    document.chat.set_activity(None);
                }
            }
            ChatAction::Continue => {
                self.chat_mut().continue_turn();
            }
            ChatAction::AllowEndpoint => self.allow_endpoint(lang),
            ChatAction::DenyEndpoint => self.chat_mut().clear_consent(),
            ChatAction::Mode(mode) => {
                self.chat_mut().stop();
                self.tabs.active_mut().session.set_agent_mode(mode);
            }
            ChatAction::AttachImage => self.ask_chat_image(ctx),
            ChatAction::Retry => {
                let document = self.tabs.active_mut();
                let _ = document.chat.retry(&mut document.session, lang);
            }
            ChatAction::OpenSettings => {
                self.settings_open = true;
                self.settings_section = SettingsSection::Assistant;
                self.settings_notice = None;
            }
            ChatAction::Close => {
                self.assistant_open = false;
                self.chat_mut().forget_attachments();
            }
            ChatAction::SelectNodes(nodes) => {
                let document = self.tabs.active_mut();
                let project = document.session.project();
                let root = project.root().id();
                let mut existing = Vec::new();
                for node in nodes {
                    if node != root && project.contains_node(node) && !existing.contains(&node) {
                        existing.push(node);
                    }
                }
                if !existing.is_empty() {
                    document.editor.select_nodes(existing);
                    if let Err(error) = document.sync_selection() {
                        document.last_error = Some(error);
                    }
                    document.find_in_tree();
                    self.shell.panels.reveal_scene();
                }
            }
            ChatAction::OpenSession(id) => {
                let document = self.tabs.active_mut();
                document.chat.open_saved_session(&id, lang);
            }
            ChatAction::CheckScene => self.check_scene(),
            ChatAction::SuggestedFix(commands) => {
                let steps: Vec<engine::BatchStep> = commands
                    .iter()
                    .map(|command| engine::BatchStep::new(command.command.clone(), command.params.clone()))
                    .collect();
                let document = self.tabs.active_mut();
                let report = document.session.agent_batch(&steps, engine::BatchOptions::ALL_OR_NOTHING);
                let sentence = crate::chat::fix_report_sentence(&report, lang);
                document.chat.note(sentence);
            }
        }
    }

    /// Asks the file manager for an image to attach to the active tab's next message (J38).
    fn ask_chat_image(&mut self, ctx: &egui::Context) {
        let lang = ui::language(ctx);
        let document = self.tabs.active();
        let folder = file_picker::folder_of(document.path());
        let order = file_picker::Order { mode: PickMode::ChatImage, folder, name: None, lang };
        self.pick_tab = Some(self.tabs.active_id());
        if let Err(error) = self.picker.start(ctx, order) {
            self.chat_mut().refuse_attachment(error);
        }
    }

    /// Reads one image path and attaches it to the active tab's chat, refusing readably on failure.
    fn attach_chat_path(&mut self, path: &Path) {
        match crate::chat::load_attachment(path) {
            Ok(image) => {
                let document = self.tabs.active_mut();
                if let Err(error) = document.chat.attach(image) {
                    let lang = self.settings.appearance.language.lang();
                    let sentence = if error == mcp::AttachmentError::TooMany {
                        text::Message::AssistantAttachmentLimit.with(lang, [mcp::MAX_ATTACHMENTS.to_string()])
                    } else {
                        error.to_string()
                    };
                    document.chat.refuse_attachment(sentence);
                }
            }
            Err(sentence) => self.chat_mut().refuse_attachment(sentence),
        }
    }

    /// Sends one message as one turn of the active tab's session, once the endpoint is agreed to.
    ///
    /// The question comes before the message: a workspace with an endpoint sends nothing until the
    /// person has seen what leaves the machine and said yes once for that endpoint (ADR 0189). The
    /// typed message stays in the field while the card is drawn, so "not now" costs nothing.
    fn send_chat(&mut self, text: String, lang: text::Lang) {
        // The key is read when a message is sent and not once per frame: a workspace whose key is
        // missing reads the sentence that names both homes instead of being asked a question about
        // a message that cannot go anywhere.
        if self.chat().asks_an_endpoint()
            && let Err(error) = mcp::key(self.settings_store.folder())
        {
            self.chat_mut().note(error.sentence().to_owned());
            return;
        }
        if let Some(endpoint) = self.chat().unconsented(&self.settings.assistant) {
            self.chat_mut().request_consent(endpoint);
            return;
        }
        let assistant = self.settings.assistant.clone();
        let document = self.tabs.active_mut();
        document.chat.apply_limits(&assistant);
        document.chat.begin(&mut document.session, text, lang);
    }

    /// The person agreed to send to the endpoint the panel named: remember it, then send.
    ///
    /// The agreement is written now instead of when the settings window closes, because a promise
    /// that dies with a crash is a promise the program did not keep.
    fn allow_endpoint(&mut self, lang: text::Lang) {
        let Some(endpoint) = self.chat_mut().take_consent() else {
            return;
        };
        self.settings.assistant.remember_consent(&endpoint);
        self.persist_settings();
        let text = self.chat().input.trim().to_owned();
        self.send_chat(text, lang);
    }

    /// The window as `ui_inspect` reports it: the scenes, the one in front, the gesture and the
    /// selection, which are exactly the facts a headless session cannot have.
    fn window_state(&self) -> mcp::Window {
        let active = self.tabs.active_id();
        let mut index = 0;
        let mut tabs = Vec::new();
        for (position, (id, document)) in self.tabs.iter().enumerate() {
            if id == active {
                index = position;
            }
            tabs.push(mcp::Tab {
                title: document.file_name(text::Lang::En),
                path: document.path().map(|path| path.display().to_string()),
                dirty: document.is_dirty(),
                revision: document.session.project().revision().get(),
                product: document.session.active_product().map(model::Id::get),
            });
        }
        let document = self.tabs.active();
        mcp::Window {
            tabs,
            active: index,
            mode: self.shell.mode.id().to_owned(),
            selection: document.editor.selected_nodes().iter().map(|id| id.get()).collect(),
            busy: self.gesture_in_flight(),
            status: document.last_error.clone(),
            materials: self.materials_state(),
            targets: self.ui_targets.iter().map(target_to_wire).collect(),
            target_total: self.ui_targets.len(),
            target_offset: 0,
            target_truncated: false,
        }
    }

    /// The Materials window's view state, as `ui_inspect` reports it (U244).
    fn materials_state(&self) -> mcp::MaterialsState {
        let library = self.tabs.active().session.materials_shared();
        let selected = self.material_window.selected_material().map(|id| mcp::SelectedMaterial {
            id: id.get(),
            name: library.get(id).map(|record| record.name().to_owned()).unwrap_or_default(),
        });
        let visible_rows = self
            .material_window
            .visible_rows(library.as_ref(), &self.material_use)
            .into_iter()
            .map(|row| mcp::VisibleMaterialRow { id: row.id.get(), name: row.name, folder: row.folder })
            .collect();
        mcp::MaterialsState {
            open: self.material_window.is_open(),
            tab: self.material_window.tab().word().to_owned(),
            selected,
            visible_rows,
        }
    }

    /// Remembers the frame the free handles answer in, when the frame changed this frame.
    ///
    /// The value is the window's view state (ADR 0113) and the memory is the workspace's: a shop that
    /// works on turned bodies opens with the piece's own axes (U152). It is written here rather than
    /// by the surface that changed it because three surfaces change it — the key, the cluster's
    /// picker and the node menu — and one of them is a tab that cannot reach the settings file.
    fn sync_orientation(&mut self) {
        if self.settings.gizmo.orientation == self.shell.orientation {
            return;
        }
        self.settings.gizmo.orientation = self.shell.orientation;
        self.persist_settings();
    }

    /// Writes the workspace settings and reports a failure in the status bar.
    ///
    /// The write is cheap and rare — a settings close, an opened or saved scene — so it happens at
    /// the moment the state changes instead of waiting for a shutdown hook a killed process can
    /// skip.
    fn persist_settings(&mut self) {
        match self.settings_store.save(&self.settings) {
            Ok(()) => {
                if !self.settings_notice.as_ref().is_some_and(crate::settings_store::Notice::is_standards) {
                    self.settings_notice = None;
                }
            }
            Err(error) => self.failed(error),
        }
    }

    /// The ribbon over the design space: the tabs and the tool groups of the active tab.
    ///
    /// The strip floats on the middle layer instead of taking height from the viewport, so the scene
    /// image runs under it and a translucent ribbon blends with the furniture (U51, ADR 0080). The
    /// document draws it because the fold is the document's; the band it occupies is the window's.
    fn ribbon(&mut self, ui: &mut egui::Ui, design: egui::Rect) {
        if self.tabs.active_mut().show_ribbon(ui, design, &mut self.shell, &self.settings) {
            self.product_card.start();
        }
        self.sync_ribbon_fold();
        self.sync_pinned_variants();
    }

    /// Draws the product-frame card and creates the frame it describes.
    ///
    /// The card is the numeric path to `product.create`: the editor dispatches the command and
    /// opens the new frame as a session view operation, so the next part lands inside it (ADR 0100).
    /// A refused command leaves the card closed and the sentence on the status bar.
    fn product_frame_card(&mut self, ctx: &egui::Context) {
        let Some(draft) = self.product_card.show(ctx) else {
            return;
        };
        let lang = ui::language(ctx);
        if let Err(error) = self.tabs.active_mut().create_product(draft, lang) {
            self.failed(error);
        }
    }

    /// Remembers the ribbon's fold as a workspace setting and hands it to every open scene.
    ///
    /// The fold is chrome for the whole window rather than a property of one tab, so a tab that folds
    /// the ribbon folds it everywhere, and the next launch opens the way this one was left. The write
    /// happens on the one frame the fold changes, not per frame (U68).
    fn sync_ribbon_fold(&mut self) {
        let open = self.tabs.active().ribbon_open();
        if open == self.settings.ribbon.open {
            return;
        }
        self.settings.ribbon.open = open;
        // The measured band belongs to the fold it was drawn with. A remembered measurement would
        // keep the band of the state before — the strip's own height is a floor, so a folded ribbon
        // would hold the open band forever — and the fold would give the scene nothing (U78).
        self.shell.ribbon_rect = None;
        for (_, document) in self.tabs.iter_mut() {
            document.set_ribbon_open(open);
        }
        self.persist_settings();
    }

    /// Remembers the method the user pinned as a workspace setting and hands it to every open scene.
    ///
    /// The pin is global chrome, like the fold: one click in one tab changes the method every tab
    /// runs, and the next launch starts the same way. The write happens on the one frame the map
    /// changes, not per frame (U67).
    fn sync_pinned_variants(&mut self) {
        let active = self.tabs.active().pinned_variants();
        if *active == self.settings.ribbon.pinned_variants {
            return;
        }
        let pinned = active.clone();
        self.settings.ribbon.pinned_variants = pinned.clone();
        for (_, document) in self.tabs.iter_mut() {
            document.set_pinned_variants(pinned.clone());
        }
        self.persist_settings();
    }

    /// Remembers the panels' visibility and fold as workspace settings.
    ///
    /// The write happens on the one frame a panel gesture changes them, not per frame. The memory
    /// a collapse-all or hide-all press keeps stays in [`Panels`]; only the state the user sees is
    /// written, so a restart opens exactly the layout the window was left in.
    fn sync_panels(&mut self) {
        let panels = self.shell.panels;
        if self.settings.panels.scene == panels.scene && self.settings.panels.inspector == panels.inspector {
            return;
        }
        self.settings.panels.scene = panels.scene;
        self.settings.panels.inspector = panels.inspector;
        self.persist_settings();
    }

    /// The scene tree, as a floating panel over the left edge of the scene.
    ///
    /// The panel owns no heading and no tools of its own: the header row names it and folds it, and
    /// the body is only the tree. Grouping survives in the row context menu. The body scrolls through
    /// the same [`crate::side_panels::scroll_body`] the inspector uses, so both panels keep one inset and one route (X39).
    fn scene_tree(&mut self, ctx: &egui::Context, rect: egui::Rect) {
        let request = {
            let Self { shell, tabs, settings, asset_packages, .. } = self;
            let head = PanelHead { title: text::Message::PanelScene, icon: icons::scene::ASSEMBLY };
            let slot = PanelSlot { side: PanelSide::Left, id: "scene_tree", rect, state: shell.panels.scene, head };
            // The list scrolls sideways, so it names the list it scrolls: another root, another tab or
            // another unfolding is another offset, and the tree opens at its leftmost level (U157).
            let list = (tabs.active_id(), tabs.active().session.project().root().id(), shell.panels.tree_openings());
            match show_panel(ctx, slot, settings.appearance.panel_opacity, |ui| {
                scroll_wide_body(ui, list, |ui| {
                    tabs.active_mut().show_scene_tree(ui, asset_packages);
                });
            }) {
                PanelEvent::Fold => shell.panels.fold_scene(),
                PanelEvent::Restore => shell.panels.unfold_scene(),
                PanelEvent::None => {}
            }
            tabs.active_mut().take_asset_request()
        };
        if let Some(action) = request {
            self.apply_asset_request(ctx, action);
        }
    }

    /// Performs the interior asset section's request: saving a selection or promoting an asset to a
    /// nomenclature item, then swapping the new snapshots into every tab (N45).
    fn apply_asset_request(&mut self, ctx: &egui::Context, action: ui::AssetAction) {
        let lang = self.settings.appearance.language.lang();
        match action {
            ui::AssetAction::Insert { .. } => {}
            ui::AssetAction::Save { name, folder } => {
                let Some(store) = self.settings_store.interior() else {
                    let sentence =
                        text::Message::AssetSaveFailed.with(lang, [text::Message::NoticeNoSettingsLocation.text(lang)]);
                    self.failed(sentence);
                    return;
                };
                match self.tabs.active_mut().save_selection_as_asset(&name, &folder, &store) {
                    Ok(_) => {
                        let library = self.tabs.active().interior_shared();
                        for (_, document) in self.tabs.iter_mut() {
                            document.set_interior(Arc::clone(&library));
                        }
                        self.tabs.active_mut().last_error = None;
                    }
                    Err(error) => {
                        let sentence = text::Message::AssetSaveFailed.with(lang, [error]);
                        self.failed(sentence);
                    }
                }
            }
            ui::AssetAction::Promote { asset, package, kind, name, slug } => {
                let Some(store) = self.settings_store.interior() else {
                    let sentence = text::Message::AssetPromoteFailed
                        .with(lang, [text::Message::NoticeNoSettingsLocation.text(lang)]);
                    self.failed(sentence);
                    return;
                };
                let Some(root) = self.settings_store.catalogue_root() else {
                    let sentence = text::Message::AssetPromoteFailed
                        .with(lang, [text::Message::NoticeNoSettingsLocation.text(lang)]);
                    self.failed(sentence);
                    return;
                };
                let request = catalog::PromoteRequest {
                    asset,
                    item: None,
                    package: Some(package),
                    kind: Some(kind),
                    name: Some(name),
                    slug: Some(slug),
                    props: Default::default(),
                };
                match self.tabs.active_mut().promote_asset(request, &store, &root) {
                    Ok(promoted) => {
                        let library = self.tabs.active().interior_shared();
                        let catalogue = self.tabs.active().catalogue_shared();
                        for (_, document) in self.tabs.iter_mut() {
                            document.set_interior(Arc::clone(&library));
                            document.set_catalogue(Arc::clone(&catalogue));
                        }
                        let _ = (promoted, ctx);
                        self.tabs.active_mut().last_error = None;
                    }
                    Err(error) => {
                        let sentence = text::Message::AssetPromoteFailed.with(lang, [error]);
                        self.failed(sentence);
                    }
                }
            }
        }
    }

    /// The inspector, as a floating panel over the right edge of the scene.
    fn panel_card(&mut self, ctx: &egui::Context, rect: egui::Rect) {
        let Self { shell, tabs, settings, .. } = self;
        let head = PanelHead { title: text::Message::PanelInspector, icon: icons::actions::SETTINGS };
        let slot = PanelSlot { side: PanelSide::Right, id: "panel_card", rect, state: shell.panels.inspector, head };
        // The inspector's rows (the name field and its button, the property rows) are wider than a
        // panel, so the body scrolls sideways instead of widening the panel (U73).
        match show_panel(ctx, slot, settings.appearance.panel_opacity, |ui| {
            tabs.active_mut().show_inspector(ui, rect);
        }) {
            PanelEvent::Fold => shell.panels.inspector.expanded = false,
            PanelEvent::Restore => shell.panels.inspector.expanded = true,
            PanelEvent::None => {}
        }
    }

    fn workspace(&mut self, ui: &mut egui::Ui, chrome: &Chrome) {
        // The display popover carries the workspace's two step numbers, and a scrub moves one on every
        // frame of its drag: the value applies at once and the file takes it when the popover closes,
        // the way the Settings window writes on its own close (U156).
        let popover = self.shell.cluster.settings_open;
        egui::CentralPanel::default().show(ui, |ui| {
            let Self { tabs, shell, settings, .. } = self;
            let opacity = settings.appearance.panel_opacity;
            tabs.active_mut().viewport(ui, shell, settings, chrome, opacity);
        });
        if self.tabs.active_mut().take_gizmo_change() {
            self.persist_settings();
        }
        if popover && !self.shell.cluster.settings_open {
            self.persist_settings();
        }
    }

    /// Draws the command palette and runs the one command it returned.
    ///
    /// The palette lists engine specs and builds their parameters from the current selection; it
    /// never mutates the document itself. A successful dispatch selects a node the command created
    /// and lets the next frame rebuild the scene from the new revision.
    fn command_palette(&mut self, ui: &mut egui::Ui) {
        let Self { palette, tabs, shell, .. } = self;
        let context = tabs.active().palette_context();
        let Some(id) = palette.show(ui.ctx(), &tabs.active().session, &context) else {
            return;
        };
        // A locked node refuses a destructive command here, before the dispatch: the lock is a
        // guard on a gesture, so it never becomes a document rule (ADR 0065).
        let lang = ui::language(ui.ctx());
        if let Some(refusal) = tabs.active().locked_command_refusal(&id, lang) {
            tabs.active_mut().last_error = Some(refusal);
            return;
        }
        // Duplicate enters the object move on its new copy (X180), so its dispatch and scope belong
        // to the shell rather than to the palette's plain command dispatch.
        if id == engine::node_cmds::NODE_DUPLICATE_ID
            && let Some(node) = context.selection.last().copied()
        {
            let outcome = tabs.active_mut().duplicate_for_carry(node, lang);
            match outcome {
                Ok(()) => {
                    if let Some(mode) = tabs.active_mut().take_mode_request() {
                        shell.mode = mode;
                    }
                    palette.completed(&id);
                }
                Err(error) => tabs.active_mut().last_error = Some(error),
            }
            return;
        }
        match palette.activate(&mut tabs.active_mut().session, &context, &id) {
            Ok(outcome) => {
                if let Some(created) = outcome.created_id() {
                    tabs.active_mut().editor.select_node(Some(created));
                }
            }
            Err(error) => tabs.active_mut().last_error = Some(error),
        }
    }

    /// Draws the work area's own pointer over the scene, and only there.
    ///
    /// Every panel, floating toolbar, text field, resizing border and menu keeps the system cursor;
    /// the corner orientation widget is handed in by name because it is drawn on the scene layer
    /// (X41). The square is painted last, so no surface can cover it inside the work area.
    ///
    /// The render place is the one workspace with no work area: it is a view of an image, nothing in
    /// it is drawn, dragged or picked, so the scene rectangle the document still carries from the
    /// viewport is not handed over and the system arrow stays over its rail, its status row and its
    /// air (X138).
    fn draw_work_cursor(&mut self, ctx: &egui::Context) {
        let scene = if self.tabs.active().render_open { None } else { self.tabs.active().scene_rect() };
        let widget = self.shell.orientation_rect;
        // The carry puts the pointer away while a camera gesture moves the view under the piece it
        // holds, and asks the window to bring it back to the piece once the gesture ends (X69).
        let hidden = self.tabs.active().hides_pointer();
        let hand = self.tabs.active().carry_hand();
        let cursor = work_cursor::show(ctx, &self.settings.pointer, scene, widget, hidden, hand);
        #[cfg(test)]
        {
            self.shell.work_cursor = cursor;
        }
        #[cfg(not(test))]
        let _ = cursor;
    }

    /// Draws the Settings window and applies what it changed.
    ///
    /// The window edits a copy-free `&mut Settings`; a change is applied to the running application
    /// at once and written to the config file when the window closes. The document never sees any of
    /// it, which is the point of keeping the workspace in its own file.
    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let before = self.settings.clone();
        self.assistant_models.poll();
        let mut scene = self.tabs.active().scene_settings();
        let before_scene = scene;
        let before_profile = self.standards.profile.clone();
        let lang = self.settings.appearance.language.lang();
        let workshop_error = self.settings_notice.as_ref().and_then(|notice| notice.standards_text(lang));
        let standards_path = self.standards_store.path().map(|path| path.display().to_string());
        let (catalogue, materials) = {
            let active = self.tabs.active();
            (active.session.catalogue_shared(), active.session.materials_shared())
        };
        let build = build_info::line();
        let session_path = self.session_store.root().map(|root| root.display().to_string());
        let session_note = self.chat().sessions_note().map(str::to_owned);
        let outcome = ui::settings::show(
            ctx,
            &mut self.settings,
            &mut self.settings_section,
            ui::settings::SettingsView {
                models: self.assistant_models.listed(),
                scene: Some(ui::settings::SceneMaterialDefaults {
                    panel: &mut scene.panel,
                    catalogue: &catalogue,
                    materials: &materials,
                }),
                workshop: Some(ui::settings::WorkshopView {
                    profile: &mut self.standards.profile,
                    path: standards_path.as_deref(),
                    error: workshop_error.as_deref(),
                }),
                build: &build,
                sessions: ui::settings::SessionsView { path: session_path.as_deref(), note: session_note.as_deref() },
            },
        );
        if self.standards.profile != before_profile {
            if let Err(error) = self.standards.profile.validate() {
                self.standards.profile = before_profile;
                self.settings_notice = Some(crate::settings_store::Notice::StandardsInvalid(error.to_string()));
            } else {
                self.apply_workshop_profile();
            }
        }
        if outcome.prune_sessions {
            self.chat_mut().start_prune();
        }
        if let Some(rect) = outcome.rect {
            self.assistant_ui.remember_rect("ui.surface.settings", rect);
        }
        if outcome.scene_changed || scene != before_scene {
            self.tabs.active_mut().set_scene_settings(scene);
        }
        if outcome.changed {
            self.apply_settings(&before, ctx);
        }
        // The page asked for an endpoint's models; the request is made off this frame and its answer
        // is drawn by a later one, so pressing the button never stalls the window (ADR 0234).
        if let Some(address) = outcome.list_models {
            let folder = self.settings_store.folder().map(std::path::Path::to_path_buf);
            self.assistant_models.request(&address, folder);
        }
        if outcome.close {
            self.settings_open = false;
            self.settings.sanitize();
            self.persist_settings();
        }
    }

    /// Applies the workshop's edited numbers to every open tab and writes `standards.json` (J60).
    ///
    /// The profile is session state and never document data (ADR 0191), so `Session::set_profile`
    /// moves no revision and no undo entry. The file is written atomically at the moment the number
    /// changes; a write that fails becomes a readable notice the Workshop page and status bar show.
    fn apply_workshop_profile(&mut self) {
        let standards = self.standards.clone();
        for (_, document) in self.tabs.iter_mut() {
            document.use_standards(&standards);
        }
        match self.standards_store.save(&standards) {
            Ok(()) => self.settings_notice = None,
            Err(detail) => {
                self.settings_notice = Some(crate::settings_store::Notice::StandardsSaveFailed(detail));
            }
        }
    }

    /// Applies the changed sections of the workspace settings.
    ///
    /// Appearance is the window's, so the theme and the zoom apply at once; the viewport section is
    /// pushed into the active scene, because a grid, an edge list or a style default is derived
    /// state that scene has to rebuild, and a theme switch repaints that scene's own colours in the
    /// same frame. The other tabs pick the new defaults up when they become active again.
    fn apply_settings(&mut self, before: &Settings, ctx: &egui::Context) {
        self.settings.sanitize();
        let colors_before = self.shell.colors;
        // The panels page edits the same state the header gestures write, so a change there replaces
        // the runtime pair and drops a memory that would restore an older one by surprise.
        if self.settings.panels != before.panels {
            self.shell.panels = Panels::from_settings(&self.settings.panels);
            self.shell.panels.forget_memory();
        }
        if self.settings.appearance != before.appearance {
            let (preference, preset, accent) = self.settings.install_args();
            theme::install_with(ctx, preference, preset, accent);
            ctx.set_zoom_factor(ui_scale::factor(self.settings.appearance.ui_scale));
            ui::set_language(ctx, self.settings.appearance.language.lang());
            ui::set_icon_color(ctx, self.settings.appearance.icon_color);
        }
        // The active variant is read after the install, so a theme switch in this very window
        // repaints the viewport now instead of on the next frame.
        self.shell.colors = theme::scene_colors(ctx.theme());
        if self.settings.viewport != before.viewport || self.shell.colors != colors_before {
            let Self { tabs, shell, settings, .. } = self;
            tabs.active_mut().apply_viewport_settings(&before.viewport, &settings.viewport, shell);
        }
        // A snap kind the Settings page switched applies to the whole workspace at once, exactly as
        // the panel visibility does: every tab reads one set (U116). The mode rides with it, because
        // it is the reading of the same candidates (U119).
        // The assistant section is the channel's door: a switch pressed here closes or opens it on
        // this frame, so the file a client reads describes the window that is actually there.
        if self.settings.assistant != before.assistant {
            self.apply_channel(ctx);
        }
        if self.settings.snaps.kinds() != before.snaps.kinds() || self.settings.snaps.mode != before.snaps.mode {
            let choice = SnapChoice { kinds: self.settings.snaps.kinds(), mode: self.settings.snaps.mode };
            for (_, document) in self.tabs.iter_mut() {
                document.set_snaps(choice);
            }
        }
        // The weld tolerance is read when a file is imported, so it reaches every tab at once and
        // nothing already in a document moves.
        if self.settings.files != before.files {
            let weld = self.settings.files.weld();
            for (_, document) in self.tabs.iter_mut() {
                document.set_weld(weld);
            }
        }
        // The selection ink and outline width are drawn over every tab's picked shapes, so a change
        // reaches each of them at once and re-uploads the frame whose edges carry the old ink (U196).
        if self.settings.selection != before.selection {
            let selection = self.settings.selection.clone();
            for (_, document) in self.tabs.iter_mut() {
                document.set_selection(selection.clone());
            }
        }
        if self.settings.render_performance != before.render_performance {
            let performance = self.settings.render_performance;
            for (_, document) in self.tabs.iter_mut() {
                document.set_render_performance(performance);
            }
        }
    }

    /// Carries the Render place's performance mode into the workspace (Y68).
    ///
    /// The page owns the live control, the workspace owns the file and every other tab's render
    /// places and live panes follow at once; nothing here touches the document, its revision or its
    /// undo history.
    fn take_render_performance(&mut self) {
        let performance = self.tabs.active().render_place.performance();
        if performance == self.settings.render_performance {
            return;
        }
        self.settings.render_performance = performance;
        self.settings.sanitize();
        let performance = self.settings.render_performance;
        for (_, document) in self.tabs.iter_mut() {
            document.set_render_performance(performance);
        }
        self.persist_settings();
    }

    /// Carries the Render place's dust/volume settings into the workspace (Y94).
    ///
    /// The page owns the live controls, the workspace owns the file and every other tab's places
    /// follow at once; nothing here touches the document, its revision or its undo history.
    fn take_render_volume(&mut self) {
        let Some(volume) = self.tabs.active().take_render_volume_change() else {
            return;
        };
        if volume == self.settings.render_volume {
            return;
        }
        self.settings.render_volume = volume;
        self.settings.sanitize();
        let volume = self.settings.render_volume.clone();
        for (_, document) in self.tabs.iter_mut() {
            document.set_render_volume(volume.clone());
        }
        self.persist_settings();
    }

    /// Writes the snap choice a tab switched into the workspace settings, and into every other tab.
    ///
    /// The tab owns the live values — the Snaps group's cells are drawn from them inside that tab —
    /// and the workspace owns the file, so the shell carries the change across on the frame a cell
    /// was pressed. The kinds and the mode travel together because they are one section (U116, U119).
    fn take_snaps(&mut self) {
        let Some(SnapChoice { kinds, mode }) = self.tabs.active_mut().take_snaps_change() else {
            return;
        };
        self.settings.snaps.set_kinds(kinds);
        self.settings.snaps.mode = mode;
        for (_, document) in self.tabs.iter_mut() {
            document.set_snaps(SnapChoice { kinds, mode });
        }
        self.persist_settings();
    }

    /// Draws the Home surface and performs the one action it asked for.
    ///
    /// Home goes through the same File menu path as the header: *New* and an open file each land in
    /// a tab, so a scene with unsaved changes is never discarded behind the user's back.
    fn home_surface(&mut self, ctx: &egui::Context) {
        if !self.home_open {
            return;
        }
        let Some(action) = ui::home::show(ctx, &self.settings.recent) else {
            return;
        };
        self.home_open = false;
        match action {
            ui::home::HomeAction::New | ui::home::HomeAction::EmptyTemplate => {
                self.handle_file_action(FileAction::New, ctx);
            }
            ui::home::HomeAction::Open => {
                let lang = ui::language(ctx);
                if let Some(action) = self.tabs.active_mut().request_open(lang) {
                    self.handle_file_action(action, ctx);
                }
            }
            ui::home::HomeAction::OpenRecent(path) => {
                self.handle_file_action(FileAction::Open(path), ctx);
            }
            ui::home::HomeAction::Close => {}
        }
    }

    /// Draws one frame of the whole interface and performs what the user asked for.
    ///
    /// Everything the window shows happens here: the header, the menus, the ribbon, the floating
    /// panels, the scene, the cluster, the palette, the Settings window and the Home surface. The
    /// eframe trait method delegates to it, so a test drives the real interface with an
    /// [`egui::Context`] and no window at all (U77), and the chrome the frame gave the window comes
    /// back, so the presses it keeps and the rectangles it hands out are asserted without pixels
    /// (U78).
    /// Performs the actions the live render panes asked for this frame (U219).
    fn handle_render_pane_actions(&mut self, ctx: &egui::Context) {
        let actions = self.tabs.active_mut().take_render_pane_actions();
        if actions.is_empty() {
            return;
        }
        let state = self.render_state.clone();
        for (slot, action) in actions {
            match action {
                ui::render_page::Action::Render => {
                    let result = self.tabs.active_mut().start_render_on(slot, ctx, state.as_ref());
                    if let Err(reason) = result {
                        self.tabs.active_mut().render_slot_mut(slot).failed(reason);
                    }
                }
                ui::render_page::Action::Cancel => {
                    if let Some(place) = self.tabs.active_mut().render_slot(slot) {
                        let _ = place;
                    }
                    // Cancellation is a method on the place, which creates it if missing; the key
                    // always exists while a pane is drawn.
                    self.tabs.active_mut().render_slot_mut(slot).cancel();
                }
                ui::render_page::Action::Camera(movement) => {
                    let camera_base = {
                        let document = self.tabs.active();
                        let project = document.session.project();
                        let choice = document
                            .render_slot(slot)
                            .map(|place| {
                                place
                                    .effective_camera_choice(project.active_camera(), |id| project.camera(id).is_some())
                            })
                            .unwrap_or(ui::render_page::CameraChoice::View);
                        render_camera_base(project, document.camera(), choice)
                    };
                    self.apply_render_camera_move(slot, camera_base, movement);
                }
                ui::render_page::Action::ChooseCamera(choice) => {
                    self.tabs.active_mut().render_slot_mut(slot).set_camera_choice(choice);
                }
                ui::render_page::Action::Focus(request) => {
                    let lang = ui::language(ctx);
                    self.tabs.active_mut().apply_camera_focus_request(request, lang);
                }
                ui::render_page::Action::PathCopied => {
                    self.tabs.active_mut().render_copied = true;
                    self.tabs.active_mut().last_error = None;
                }
                ui::render_page::Action::SetEnvironment(environment) => {
                    let params = serde_json::json!({ "environment": environment });
                    if let Err(error) =
                        self.tabs.active_mut().session.dispatch(engine::SCENE_ENVIRONMENT_SET_ID, &params)
                    {
                        self.failed(error.to_string());
                    }
                }
                ui::render_page::Action::SetLight { id, on } => {
                    self.tabs.active_mut().set_light_visible(id, on);
                }
                ui::render_page::Action::SetMixLight { id, on } => {
                    self.tabs
                        .active_mut()
                        .render_slot_mut(slot)
                        .edit_mix(state.as_ref(), render_place::MixEdit::Switch { id, on });
                }
                ui::render_page::Action::SetMixStrength { id, percent } => {
                    self.tabs
                        .active_mut()
                        .render_slot_mut(slot)
                        .edit_mix(state.as_ref(), render_place::MixEdit::Strength { id, percent });
                }
                ui::render_page::Action::SetMixColour { id, colour } => {
                    self.tabs
                        .active_mut()
                        .render_slot_mut(slot)
                        .edit_mix(state.as_ref(), render_place::MixEdit::Colour { id, colour });
                }
                ui::render_page::Action::ResetAdjustments => {
                    self.tabs.active_mut().render_slot_mut(slot).reset_adjustments(state.as_ref());
                }
                ui::render_page::Action::UseCameraSize(size) => {
                    self.tabs.active_mut().render_slot_mut(slot).use_camera_size(size);
                }
                ui::render_page::Action::SetMode(mode) => {
                    self.tabs.active_mut().render_slot_mut(slot).set_mode(mode);
                }
                ui::render_page::Action::ResetCamera => {
                    self.tabs.active_mut().render_slot_mut(slot).reset_camera();
                }
                ui::render_page::Action::LeavePane => {
                    if let render_place::RenderSlot::Pane(key) = slot {
                        self.tabs.active_mut().set_pane_content(key, view_layout::LeafContent::Scene);
                    }
                }
                ui::render_page::Action::OpenSettings => {
                    self.tabs.active_mut().render_open = true;
                }
                ui::render_page::Action::Save => self.save_render_image(ctx),
                ui::render_page::Action::BrowseSave => self.browse_render_path(ctx),
                ui::render_page::Action::OpenSaveFolder => self.open_render_folder(ctx),
                ui::render_page::Action::BrowseEnvironment => self.ask_for_environment(ctx),
                ui::render_page::Action::Materials => self.material_window.open(),
                ui::render_page::Action::Close => {
                    if let render_place::RenderSlot::Pane(key) = slot {
                        self.tabs.active_mut().set_pane_content(key, view_layout::LeafContent::Scene);
                    }
                }
            }
        }
    }

    /// Performs the fast render overlay action a click in its strip asked for this frame (Y69).
    fn handle_render_overlay_action(&mut self, ctx: &egui::Context) {
        let Some(action) = self.tabs.active_mut().take_render_overlay_action() else {
            return;
        };
        let state = self.render_state.clone();
        match action {
            render_overlay::OverlayAction::Fast | render_overlay::OverlayAction::Again => {
                let mode = self.shell.mode;
                let navigation = self.shell.cluster.navigation;
                self.tabs.active_mut().start_render_overlay(ctx, state.as_ref(), mode, navigation);
            }
            render_overlay::OverlayAction::Cancel | render_overlay::OverlayAction::Clear => {
                self.tabs.active_mut().clear_render_overlay_with(state.as_ref());
            }
            render_overlay::OverlayAction::Hide => {
                self.tabs.active_mut().set_render_overlay_visible(false);
            }
            render_overlay::OverlayAction::Show => {
                self.tabs.active_mut().set_render_overlay_visible(true);
            }
        }
        ctx.request_repaint();
    }

    /// Applies one camera gesture to a render place slot, full place or live pane alike (Y58).
    fn apply_render_camera_move(
        &mut self,
        slot: render_place::RenderSlot,
        camera_base: scene::Camera,
        movement: ui::render_page::CameraMove,
    ) {
        let place = self.tabs.active_mut().render_slot_mut(slot);
        match movement {
            ui::render_page::CameraMove::Orbit { dx, dy } => place.orbit(camera_base, dx, dy),
            ui::render_page::CameraMove::Pan { dx, dy, height } => place.pan(camera_base, dx, dy, height),
            ui::render_page::CameraMove::Zoom { points } => {
                place.zoom(camera_base, points);
                place.settle_zoom();
            }
            ui::render_page::CameraMove::Settled => place.settle_camera(),
        }
    }

    /// Draws the render place in the workspace and performs the one action it asked for.
    ///
    /// The page edits the place's own numbers and draws its own report; the shell starts the run,
    /// stops it and saves the picture where the person says. The scene it renders is the one in front
    /// of the person — the same frame and the same camera the viewport draws — taken at the moment the
    /// button is pressed and cloned into the worker, so an edit made while it runs does not change the
    /// image under it (ADR 0210, ADR 0211).
    fn render_page(&mut self, ui: &mut egui::Ui) {
        self.tabs.active_mut().render_place.warm(self.render_state.as_ref());
        let lang = ui::language(ui.ctx());
        let (
            scene,
            camera_free,
            cameras,
            camera_selected,
            camera_size,
            camera_base,
            lights,
            regions,
            region_frame,
            environment,
            trace,
            camera_look,
            camera_look_label,
        ) = {
            let document = self.tabs.active();
            let project = document.session.project();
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
            let camera_selected = document
                .render_place
                .effective_camera_choice(project.active_camera(), |id| project.camera(id).is_some());
            let camera_size = match camera_selected {
                ui::render_page::CameraChoice::Camera(id) => project.camera(id).map(model::CameraNode::size),
                ui::render_page::CameraChoice::View => None,
            };
            let camera_base = render_camera_base(project, document.camera(), camera_selected);
            let camera_look = match camera_selected {
                ui::render_page::CameraChoice::Camera(id) => {
                    crate::scene_build::camera_look_by_id(project, id).cloned()
                }
                ui::render_page::CameraChoice::View => None,
            };
            let camera_look_label = crate::scene_build::camera_look_label(camera_look.as_ref(), lang);
            // Y44: the Region area's box projected by the camera the render uses, for the frame the
            // Render place draws around the chosen node.
            let region_camera = document.render_place.camera_for(camera_base);
            let region_frame = document.render_place.region_frame(region_camera, Some(project));
            let trace = ui::render_page::SceneTrace { camera: region_camera, frame: document.render_stamp() };
            let flags = document.editor.flags();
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
                    let mix = document.render_place.mix_option(id);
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
            // The nodes the region picker can frame: every named panel, object and container with
            // a world box, in tree order (Y28).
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
            (
                document.file_name(lang),
                document.render_place.is_free_camera(),
                cameras,
                camera_selected,
                camera_size,
                camera_base,
                lights,
                regions,
                region_frame,
                project.environment().clone(),
                trace,
                camera_look,
                camera_look_label,
            )
        };
        let document = self.tabs.active_mut();
        if document.render_place.set_camera_look(camera_look) {
            ui.ctx().request_repaint();
        }
        document.render_place.set_camera_look_label(camera_look_label);
        let stage = document.render_place.stage();
        let picture = document.render_place.picture();
        let mode = document.render_place.mode();
        let draft = document.render_place.is_draft_shown();
        // The numbers, the kept image, the last save and the picture view are borrowed from one
        // place at once, so the page draws them without the shell cloning a path every frame (Y12).
        let denoise_available = document.render_place.denoise_available();
        let (settings, has_image, saved, view) = document.render_place.page_parts();
        let action = ui::render_page::show(
            ui,
            ui::render_page::Page {
                scene: &scene,
                cameras: &cameras,
                lights: &lights,
                regions: &regions,
                camera_settings: Some(ui::render_page::CameraSettings {
                    session: &mut document.session,
                    card: &mut self.render_camera_card,
                    focus_pick: document.focus_pick,
                }),
                region_frame,
                camera_selected,
                camera_size,
                camera_free,
                environment: &environment,
                trace,
                settings,
                bounds: render_place::RenderPlace::bounds(),
                stage: &stage,
                picture,
                has_image,
                denoise_available,
                saved,
                mode,
                view,
                draft,
            },
        );
        match action {
            Some(ui::render_page::Action::Render) => self.start_render(ui.ctx()),
            Some(ui::render_page::Action::Cancel) => self.tabs.active_mut().render_place.cancel(),
            Some(ui::render_page::Action::Save) => self.save_render_image(ui.ctx()),
            Some(ui::render_page::Action::BrowseSave) => self.browse_render_path(ui.ctx()),
            Some(ui::render_page::Action::OpenSaveFolder) => self.open_render_folder(ui.ctx()),
            Some(ui::render_page::Action::BrowseEnvironment) => self.ask_for_environment(ui.ctx()),
            Some(ui::render_page::Action::LeavePane) => {}
            Some(ui::render_page::Action::OpenSettings) => {}
            Some(ui::render_page::Action::Materials) => self.material_window.open(),
            Some(ui::render_page::Action::Camera(movement)) => {
                self.apply_render_camera_move(render_place::RenderSlot::Place, camera_base, movement);
            }
            Some(ui::render_page::Action::ChooseCamera(choice)) => {
                self.tabs.active_mut().render_place.set_camera_choice(choice);
            }
            Some(ui::render_page::Action::Focus(request)) => {
                let lang = ui::language(ui.ctx());
                self.tabs.active_mut().apply_camera_focus_request(request, lang);
            }
            Some(ui::render_page::Action::PathCopied) => {
                let document = self.tabs.active_mut();
                document.render_copied = true;
                document.last_error = None;
            }
            Some(ui::render_page::Action::SetEnvironment(environment)) => {
                let document = self.tabs.active_mut();
                let params = serde_json::json!({ "environment": environment });
                if let Err(error) = document.session.dispatch(engine::SCENE_ENVIRONMENT_SET_ID, &params) {
                    self.failed(error.to_string());
                }
            }
            Some(ui::render_page::Action::SetLight { id, on }) => {
                self.tabs.active_mut().set_light_visible(id, on);
            }
            Some(ui::render_page::Action::SetMixLight { id, on }) => {
                let state = self.render_state.clone();
                self.tabs.active_mut().render_place.edit_mix(state.as_ref(), render_place::MixEdit::Switch { id, on });
            }
            Some(ui::render_page::Action::SetMixStrength { id, percent }) => {
                let state = self.render_state.clone();
                self.tabs
                    .active_mut()
                    .render_place
                    .edit_mix(state.as_ref(), render_place::MixEdit::Strength { id, percent });
            }
            Some(ui::render_page::Action::SetMixColour { id, colour }) => {
                let state = self.render_state.clone();
                self.tabs
                    .active_mut()
                    .render_place
                    .edit_mix(state.as_ref(), render_place::MixEdit::Colour { id, colour });
            }
            Some(ui::render_page::Action::ResetAdjustments) => {
                let state = self.render_state.clone();
                self.tabs.active_mut().render_place.reset_adjustments(state.as_ref());
            }
            Some(ui::render_page::Action::UseCameraSize(size)) => {
                self.tabs.active_mut().render_place.use_camera_size(size);
            }
            Some(ui::render_page::Action::SetMode(mode)) => self.tabs.active_mut().render_place.set_mode(mode),
            Some(ui::render_page::Action::ResetCamera) => self.tabs.active_mut().render_place.reset_camera(),
            Some(ui::render_page::Action::Close) => {
                let document = self.tabs.active_mut();
                document.render_open = false;
                document.forget_render_frame();
            }
            None => {}
        }
        self.take_render_performance();
        self.take_render_volume();
    }

    /// Starts the run the page asked for, or reports on the place why it could not.
    fn start_render(&mut self, ctx: &egui::Context) {
        let state = self.render_state.clone();
        if let Err(reason) =
            self.tabs.active_mut().start_render_on(render_place::RenderSlot::Place, ctx, state.as_ref())
        {
            self.tabs.active_mut().render_place.failed(reason);
        }
    }

    /// Opens the render place and asks for a full render of the scene in front (F12 and the Render
    /// menu). The start happens after this frame's page has fitted an auto-sized draft to the room.
    fn render_scene_now(&mut self, _ctx: &egui::Context) {
        self.tabs.active_mut().render_open = true;
        if !self.tabs.active().render_place.is_running() {
            self.pending_render = true;
        }
    }

    /// Starts the short camera draft preview the place asked for, if one is due (U167).
    fn start_draft(&mut self, ctx: &egui::Context) {
        let state = self.render_state.clone();
        if let Err(error) = self.tabs.active_mut().start_draft_on(render_place::RenderSlot::Place, ctx, state.as_ref())
        {
            log::warn!(target: "z3l::shell", "the camera draft did not start: {error}");
        }
    }

    /// Saves what the active tab's viewport draws to `path` as one PNG (U180).
    ///
    /// The picture is the preview port's own drawing: the scene evaluated as the viewport evaluates
    /// it, framed by the active authored camera when the document has one and fitted to the scene
    /// otherwise, at the frame that camera carries (or 1920×1080). It reads the session and writes
    /// no field of it, so the document's revision, selection, history and dirty flag stay where they
    /// were; a window with no device refuses with a sentence instead of a file.
    pub(crate) fn save_viewport_picture(&mut self, path: &Path) {
        let Some(state) = self.render_state.clone() else {
            self.failed("this window has no device to draw a viewport picture with: it has no GPU adapter".to_owned());
            return;
        };
        let result = {
            let document = self.tabs.active();
            let size = preview::picture_size(document.session.project());
            preview::write_picture(&state, &document.session, size, path)
                .map(|()| format!("{} x {}", size.width(), size.height()))
        };
        match result {
            Ok(size) => {
                self.tabs.active_mut().last_error = None;
                log::info!(target: "z3l::shell", "saved the viewport picture to {} ({size})", path.display());
            }
            Err(error) => self.failed(error),
        }
    }

    /// Saves the render place's picture: to the path the Save section names when one is set, else
    /// by asking the system file manager (U219).
    fn save_render_image(&mut self, ctx: &egui::Context) {
        let path = {
            let (settings, _, _, _) = self.tabs.active_mut().render_place.page_parts();
            let text = settings.save_path.trim();
            (!text.is_empty()).then(|| std::path::PathBuf::from(text))
        };
        if let Some(path) = path {
            self.tabs.active_mut().render_place.save(path);
        } else {
            self.ask_for_image(ctx, PickMode::Image);
        }
    }

    /// Asks the file manager for the path Save should write to without writing the picture yet.
    fn browse_render_path(&mut self, ctx: &egui::Context) {
        self.ask_for_image(ctx, PickMode::ImagePath);
    }

    /// Opens the folder of the saved picture or the chosen save path in the system file manager.
    fn open_render_folder(&mut self, ctx: &egui::Context) {
        let lang = ui::language(ctx);
        let Some(folder) = self.tabs.active().render_place.save_folder() else {
            self.tabs.active_mut().render_place.failed(text::Message::RenderSaveNoPath.text(lang));
            return;
        };
        let folder =
            if folder.is_dir() { folder } else { folder.parent().map(std::path::Path::to_path_buf).unwrap_or(folder) };
        let program = if cfg!(target_os = "windows") {
            "explorer"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        if let Err(error) = std::process::Command::new(program).arg(&folder).spawn() {
            log::warn!(target: "z3l::shell", "the system file manager could not open {}: {error}", folder.display());
        }
    }

    /// Asks the system file manager for an HDRI environment map (U219).
    fn ask_for_environment(&mut self, ctx: &egui::Context) {
        let lang = ui::language(ctx);
        let document = self.tabs.active();
        let folder = file_picker::folder_of(document.path());
        let order = file_picker::Order { mode: PickMode::Environment, folder, name: None, lang };
        if let Err(error) = self.picker.start(ctx, order) {
            self.tabs.active_mut().render_place.failed(error);
        }
    }

    /// Saves the render place's picture where the person says, in the folder the scene lives in.
    fn ask_for_image(&mut self, ctx: &egui::Context, mode: PickMode) {
        let lang = ui::language(ctx);
        let document = self.tabs.active();
        let folder = file_picker::folder_of(document.path());
        let stem = document.path().and_then(|path| path.file_stem()).map(|stem| stem.to_string_lossy().into_owned());
        let name = match mode {
            PickMode::Image => Some(match stem {
                Some(stem) => format!("{stem}.{}", file_picker::IMAGE_EXTENSION),
                None => format!("render.{}", file_picker::IMAGE_EXTENSION),
            }),
            _ => stem.map(|stem| format!("{stem}.{}", file_picker::IMAGE_EXTENSION)),
        };
        let order = file_picker::Order { mode, folder, name, lang };
        if let Err(error) = self.picker.start(ctx, order) {
            self.tabs.active_mut().render_place.failed(error);
        }
    }

    /// Draws the workspace under the header and returns the chrome it covered.
    ///
    /// The ribbon, the viewport, the two floating panels and the view cluster are one surface: the
    /// panels float over the scene, so the frame's geometry is computed once and handed to the
    /// viewport, and picking and the split views read exactly the rectangles the panels cover (M2).
    ///
    /// While the render place is open this whole surface is replaced by it: a render is a place in
    /// the work, not a question over the model, and a person who opens it means to see the image,
    /// the numbers and the progress rather than the cabinet under them (ADR 0211). Nothing floats
    /// over the place, so the chrome it covers is empty.
    fn design_area(&mut self, ui: &mut egui::Ui) -> Chrome {
        if self.tabs.active().render_open {
            // Leaving the camera view for the Render place is a place action: it clears and cancels
            // any fast render overlay of this tab (Y69).
            self.tabs.active_mut().clear_render_overlay();
            // Reserve the window's bottom status bar first: the render page takes everything left,
            // so its own progress/status/Cancel strip ends above the bar instead of under it (Y59).
            self.status_bar(ui);
            let design = ui.available_rect_before_wrap();
            self.assistant_ui.remember_rect("ui.surface.render", design);
            self.render_page(ui);
            return Chrome::empty();
        }
        let design = ui.available_rect_before_wrap();
        self.ribbon(ui, design);
        self.status_bar(ui);
        // The viewport is the whole area under the header and above the status bar: the panels float
        // over it, so the rendered scene runs under their translucent fill (M2). The frame's
        // geometry is computed once and handed to the viewport, so picking and the split views read
        // exactly the rectangles the panels cover.
        let viewport = ui.available_rect_before_wrap().intersect(ui.clip_rect());
        let ribbon_open = self.tabs.active().ribbon_open();
        let band = self.shell.ribbon_band(viewport, ribbon_open);
        ui::targets::register(
            ui.ctx(),
            ui::Target::new(
                ui::targets::ids::RIBBON,
                text::Message::UiSurfaceRibbon.text(ui::language(ui.ctx())),
                ui::TargetKind::Surface,
            )
            .value(if ribbon_open { "open" } else { "folded" })
            .rect(band.is_positive().then_some(band)),
        );
        let band_height = self.shell.ribbon_inset(ribbon_open);
        let ctx = ui.ctx().clone();
        let animated_band =
            ctx.animate_value_with_time(egui::Id::unique("ribbon_band_height"), band_height, ANIMATION_SECONDS);
        let width = |id: &str, state: ui::settings::PanelState| {
            let target = if state.expanded { self.settings.panels.width as f32 } else { STRIP_WIDTH };
            ctx.animate_value_with_time(egui::Id::unique((id, "panel_width")), target, ANIMATION_SECONDS)
        };
        let top = viewport.top() + panel_top(animated_band);
        let panels = &self.shell.panels;
        let rects = PanelRects::of(
            viewport,
            top,
            panels,
            (width("scene_tree", panels.scene), width("panel_card", panels.inspector)),
        );
        let chrome = Chrome {
            panels: rects,
            ribbon: band,
            list: self.shell.list_rect,
            menu: self.tabs.active().menu_rect(),
            tool: self.tabs.active().tool_card_rect(),
            operation: self.tabs.active().operation_card_rect(),
            picker: self.tabs.active().material_picker_rect(),
            banding_picker: self.tabs.active().banding_picker_rect(),
            fasten_picker: self.tabs.active().fasten_picker_rect(),
            cutter_picker: self.tabs.active().cutter_picker_rect(),
            product: self.product_card.rect(),
            overlay: self.tabs.active().render_overlay_rect(),
            quick_render: {
                let mut quick = [None; 8];
                for (slot, rect) in quick.iter_mut().zip(self.tabs.active().quick_render_rects()) {
                    *slot = Some(*rect);
                }
                quick
            },
        };
        if let Some(rect) = rects.left {
            self.assistant_ui.remember_rect("ui.panel.scene", rect);
            ui::targets::register(
                ui.ctx(),
                ui::Target::new(
                    ui::targets::ids::PANEL_SCENE,
                    text::Message::PanelScene.text(ui::language(ui.ctx())),
                    ui::TargetKind::Panel,
                )
                .value(panel_state_word(panels.scene))
                .rect(rect.is_positive().then_some(rect)),
            );
        } else {
            self.assistant_ui.remember_rect("ui.panel.scene", egui::Rect::NOTHING);
            ui::targets::register(
                ui.ctx(),
                ui::Target::new(
                    ui::targets::ids::PANEL_SCENE,
                    text::Message::PanelScene.text(ui::language(ui.ctx())),
                    ui::TargetKind::Panel,
                )
                .value("hidden")
                .visible(false),
            );
        }
        if let Some(rect) = rects.right {
            self.assistant_ui.remember_rect("ui.panel.inspector", rect);
            ui::targets::register(
                ui.ctx(),
                ui::Target::new(
                    ui::targets::ids::PANEL_INSPECTOR,
                    text::Message::PanelInspector.text(ui::language(ui.ctx())),
                    ui::TargetKind::Panel,
                )
                .value(panel_state_word(panels.inspector))
                .rect(rect.is_positive().then_some(rect)),
            );
        } else {
            self.assistant_ui.remember_rect("ui.panel.inspector", egui::Rect::NOTHING);
            ui::targets::register(
                ui.ctx(),
                ui::Target::new(
                    ui::targets::ids::PANEL_INSPECTOR,
                    text::Message::PanelInspector.text(ui::language(ui.ctx())),
                    ui::TargetKind::Panel,
                )
                .value("hidden")
                .visible(false),
            );
        }
        self.workspace(ui, &chrome);
        if let Some(rect) = self.tabs.active().tool_card_rect() {
            let label = text::Message::UiSurfaceOperationCard.text(ui::language(ui.ctx()));
            ui::targets::register_at(ui.ctx(), "ui.tool_card", label, ui::TargetKind::Surface, rect);
        }
        self.handle_render_pane_actions(&ctx);
        self.handle_render_overlay_action(&ctx);
        if let Some(rect) = rects.left {
            self.scene_tree(&ctx, rect);
        }
        if let Some(rect) = rects.right {
            self.panel_card(&ctx, rect);
        }
        // One context-menu host for the tree and the viewport, drawn after both panels so it floats
        // over them and is chrome for the pointer (U253, ADR 0415).
        let opacity = self.settings.appearance.panel_opacity;
        let scene = self.tabs.active().scene_rect().unwrap_or_else(|| chrome.content(viewport));
        self.tabs.active_mut().show_context_menu(ui, scene, opacity);
        self.sync_panels();
        // A node menu's transform mode request is window state too, and the tab that drew the entry
        // cannot write it: the editor recorded the wish and the shell applies it here (U113).
        if let Some(mode) = self.tabs.active_mut().take_mode_request() {
            self.shell.mode = mode;
        }
        if self.tabs.active_mut().take_inspector_reveal() {
            self.shell.panels.inspector.visible = true;
            self.shell.panels.inspector.expanded = true;
            self.sync_panels();
        }
        if self.tabs.active_mut().take_delete_selection_request() {
            self.delete_selection(ui::language(ui.ctx()));
        }
        self.sync_orientation();
        chrome
    }

    fn frame(&mut self, ui: &mut egui::Ui) -> Chrome {
        // The frame the request path names when it answers an agent's call: a frame that landed one
        // is the frame the person sees it in (X111).
        self.frames = self.frames.saturating_add(1);
        // A frame's target registry starts empty and every surface fills it while it draws (U245).
        ui::targets::begin_frame(ui.ctx());
        // The system cursor is the base the whole frame starts from: every surface may ask for an
        // icon of its own, and the shell replaces a `Default` with its square at the end (X40).
        ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
        // A scene open answers at the frame boundary, before anything this frame derives: the tab
        // lands ready to draw, or its refusal takes the opening surface's sentence (X156).
        self.poll_opening();
        // A tab switch is a view action: clear every tab's fast render overlay before drawing (Y69).
        let active_tab = self.tabs.active_id();
        if self.overlay_tab != Some(active_tab) {
            if self.overlay_tab.is_some() {
                for (_, document) in self.tabs.iter_mut() {
                    document.clear_render_overlay();
                }
            }
            self.overlay_tab = Some(active_tab);
        }
        // A pointer press or a key starts a new action: the status bar drops the previous action's
        // error and notices now, so a successful action replaces them instead of keeping a stale
        // sentence on the row (U224).
        let new_action = ui.input(|input| {
            input.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::PointerButton { pressed: true, .. } | egui::Event::Key { pressed: true, .. }
                )
            })
        });
        if new_action {
            self.tabs.active_mut().begin_action();
        }
        if self.opening.as_ref().is_some_and(|opening| opening.is_loading()) {
            ui.ctx().request_repaint();
        }
        // An agent's call is answered here, between frames, before anything this frame derives: a
        // command lands in the active document and the scene is built from what it left (ADR 0187).
        self.serve_channel(ui.ctx());
        // An import in flight creates one batch here, at the frame boundary, before anything this
        // frame derives: the count in the status bar is the batch's, not a guess (K12).
        if self.tabs.active_mut().import_running() {
            let stepped = self.tabs.active_mut().import_step();
            if let Err(error) = stepped {
                self.failed(error);
            }
            ui.ctx().request_repaint();
        }
        // A chat turn takes the same boundary: one answer per frame, so the person's stop lands
        // between two calls and the scene this frame draws is what the agent left (ADR 0187).
        let lang = ui::language(ui.ctx());
        // An agent process the workspace names is started here, once, and given the channel this
        // window offers (ADR 0230). A command that is empty, or a channel that is closed, is the
        // panel's own state and not a failure.
        self.apply_assistant();
        self.serve_chat(lang);
        // An image dropped on the window attaches to the open assistant's next message (J38).
        if self.assistant_open {
            let dropped: Vec<std::path::PathBuf> =
                ui.ctx().input(|input| input.raw.dropped_files.iter().map(|file| file.path().to_path_buf()).collect());
            for path in dropped {
                self.attach_chat_path(&path);
            }
        }
        // A directory another application finished writing is swapped in here, at the frame
        // boundary, before anything this frame derives from it: the tree, the cards, the meshes and
        // the diagnostics all read the one snapshot, and the undo history never sees it (O5).
        self.take_catalogue();
        self.take_materials();
        // The file manager answers on its own schedule, so its path is taken at the same boundary
        // and becomes the open or the save the gesture would have been (ADR 0182).
        self.take_pick(ui.ctx());
        // A finished render is taken at the same boundary, and a run in flight asks for the next
        // frame so its counter keeps moving even while the person is back in the document
        // (ADR 0211).
        let state = self.render_state.clone();
        let mut animating = false;
        for (_, document) in self.tabs.iter_mut() {
            animating |= document.render_place.poll(ui.ctx(), state.as_ref());
            animating |= document.poll_render_panes(ui.ctx(), state.as_ref());
            animating |= document.poll_render_overlay(ui.ctx(), state.as_ref());
        }
        // A camera gesture in the place asks for its own redraw: a drag at once when it lets go, the
        // wheel after its notches pause. A run of the old camera is cancelled first and the new one
        // starts on the frame the old worker has answered (U163).
        if self.tabs.active_mut().render_place.take_due_re_render(std::time::Instant::now()) {
            self.start_render(ui.ctx());
        }
        if self.tabs.active().render_open
            && self.tabs.active_mut().render_place.take_due_draft(std::time::Instant::now())
        {
            self.start_draft(ui.ctx());
        }
        if self.tabs.active().render_place.has_pending_re_render()
            || self.tabs.active().render_place.has_pending_draft()
        {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        // The live render panes of the visible layout advance on the same boundary: a due draft or
        // settled run starts here, and a fresh pane asks for its first render once (U219).
        let pane_slots = self.tabs.active_mut().render_pane_slots();
        for slot in pane_slots {
            let now = std::time::Instant::now();
            let (due_render, due_draft, due_progressive, first) = {
                let place = self.tabs.active_mut().render_slot_mut(slot);
                (
                    place.take_due_re_render(now),
                    place.take_due_draft(now),
                    place.take_due_progressive(now),
                    place.needs_first_render() && !place.is_running(),
                )
            };
            if due_render {
                let result = self.tabs.active_mut().start_render_on(slot, ui.ctx(), state.as_ref());
                if let Err(reason) = result {
                    self.tabs.active_mut().render_slot_mut(slot).failed(reason);
                }
            }
            // Y64: a fresh live pane starts its cheap draft, not a heavy full render; the full run
            // waits for the explicit Render action. Y66: after stillness the draft promotes to
            // Progressive Preview, and any movement returns to Interactive Preview.
            if due_draft || first {
                let result = self.tabs.active_mut().start_draft_on(slot, ui.ctx(), state.as_ref());
                if let Err(error) = result {
                    log::warn!(target: "z3l::shell", "the pane draft did not start: {error}");
                }
            } else if due_progressive {
                let result = self.tabs.active_mut().start_progressive_on(slot, ui.ctx(), state.as_ref());
                if let Err(error) = result {
                    log::warn!(target: "z3l::shell", "the pane progressive preview did not start: {error}");
                }
            }
            if self.tabs.active().render_slot(slot).is_some_and(|place| {
                place.has_pending_re_render() || place.has_pending_draft() || place.waiting_for_progressive()
            }) {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        // The fast render overlay advances its still preview to progressive accumulation on the
        // same frame boundary (Y69).
        {
            let now = std::time::Instant::now();
            if self.tabs.active_mut().take_due_overlay_progressive(now) {
                let result = self.tabs.active_mut().start_overlay_progressive(ui.ctx(), state.as_ref());
                if let Err(error) = result {
                    log::warn!(target: "z3l::shell", "the overlay progressive preview did not start: {error}");
                }
            }
            if self.tabs.active().render_overlay.place().waiting_for_progressive() {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        if animating {
            ui.ctx().request_repaint();
        }
        // The language is workspace settings, published once per frame so every surface draws the
        // same words without threading a `Lang` through every signature (U49); the icon-colour mode
        // is published the same way, so the rasteriser never needs the settings threaded to it.
        ui::set_language(ui.ctx(), self.settings.appearance.language.lang());
        ui::set_icon_color(ui.ctx(), self.settings.appearance.icon_color);
        // The theme variant is the window's, and `System` can follow the OS while the window is
        // open, so the shell re-reads it every frame instead of trusting the last settings change.
        self.shell.colors = theme::scene_colors(ui.ctx().theme());
        {
            let Self { tabs, shell, settings, .. } = self;
            // A scene whose last rebuild overran the budget says so before it runs, so the frame
            // that paints the message and the last good geometry is the frame before the work.
            shell.rebuilding = tabs.active().busy(&settings.viewport, shell.colors);
            if let Err(error) = tabs.active_mut().sync_scene(ui.ctx(), &settings.viewport, shell.colors) {
                shell.rebuilding = false;
                tabs.active_mut().last_error = Some(error);
            }
        }
        // A modal — the Settings window, the Home surface, the palette, a destructive question —
        // owns the keys for the frame it is up, so typing into a field never saves, undoes, reframes
        // or leaves a tool, and a question never answers itself with a second Delete.
        //
        // The assistant panel is a window, not a modal: it may be open while the person works, so it
        // keeps Escape and the tool keys for "handle_keys" but not the shell's Delete, Save or Undo.
        // Treating it as a modal is what made Delete do nothing with the chat open (X123).
        let modals = self.settings_open
            || self.home_open
            || self.opening.is_some()
            || self.palette.is_open()
            || self.product_card.is_open()
            || self.pending_question.is_some()
            || self.mesh_export.is_some()
            // The material window is a floating editor with a field in it: while it is up, a key is
            // the editor's and never the scene's (Y14).
            || self.material_window.is_open()
            || self.prototype_window.is_open()
            // The inspector's parameter card is the same kind of window: a treatment list and a
            // number field that must not also save, undo or leave a tool (U146).
            || self.tabs.active().operation_card_is_open()
            // The catalogue material browser is a window of its own too: its search field owns the
            // keys and Escape closes it without writing (U141).
            || self.tabs.active().material_picker_is_open()
            // The banding browser is the same kind of window (U258).
            || self.tabs.active().banding_picker_is_open()
            // The fastener browser belongs to the fastener card and owns its keys while open (U259).
            || self.tabs.active().fasten_picker_is_open()
            // The cutter browser belongs to a milling row and owns its keys while open (U260).
            || self.tabs.active().cutter_picker_is_open();
        let chat_open = self.assistant_open;
        {
            let Self { tabs, shell, .. } = self;
            tabs.active_mut().handle_keys(ui, modals || chat_open, shell);
        }
        if let Err(error) = self.tabs.active_mut().sync_selection() {
            self.failed(error);
        }
        // A focused field owns the keys, so typing never saves, undoes, reframes or arms a tool. The
        // assistant's own key is the one exception: it is what opened the panel, and the field the
        // panel takes the caret in would otherwise leave a window only the pointer can close (X122).
        if ui.ctx().text_edit_focused() {
            if !modals && take_assistant_key(ui.ctx()) {
                self.toggle_assistant();
            }
        } else if !modals {
            let shortcuts = take_shortcuts(ui.ctx());
            if shortcuts.palette {
                self.palette.open();
            }
            if shortcuts.assistant {
                self.toggle_assistant();
            }
            if shortcuts.render_image {
                self.render_scene_now(ui.ctx());
            }
            let requested = self.tabs.active_mut().handle_shortcuts(shortcuts, ui::language(ui.ctx()));
            if let Some(action) = requested {
                self.handle_file_action(action, ui.ctx());
            }
            if shortcuts.new_tab {
                self.handle_file_action(FileAction::New, ui.ctx());
            }
            if shortcuts.close_tab {
                let active = self.tabs.active_id();
                self.close_tab(active, ui::language(ui.ctx()));
            }
            if shortcuts.delete {
                self.delete_selection(ui::language(ui.ctx()));
            }
            if shortcuts.grid_snap {
                self.tabs.active_mut().toggle_draw_grid();
            }
            if shortcuts.find_in_tree && self.tabs.active_mut().find_in_tree() {
                self.shell.panels.reveal_scene();
                ui.ctx().request_repaint();
            }
            if shortcuts.check_scene {
                self.check_scene();
            }
            if shortcuts.shadows {
                self.tabs.active_mut().toggle_shadows();
            }
            if shortcuts.measure {
                self.tabs.active_mut().toggle_measure(ui.ctx());
            }
            if shortcuts.niche {
                self.tabs.active_mut().toggle_void(ui.ctx());
            }
            if shortcuts.hide_panels {
                self.shell.panels.toggle_hide_all();
            }
            if shortcuts.collapse_panels {
                self.shell.panels.toggle_collapse_all();
            }
            // The four gestures are the window's view state, not the tab's: the key arms the mode
            // for every tab, and no document is written (ADR 0113, U113).
            if let Some(mode) = shortcuts.mode {
                self.shell.mode = mode;
            }
            // The axes switch is the same kind of value: one press toggles the frame the free
            // handles follow, and `sync_orientation` writes it to the workspace (U152, ADR 0280).
            if shortcuts.orientation {
                self.shell.orientation = self.shell.orientation.toggled();
            }
        }

        let header_state = {
            let active = self.tabs.active_id();
            HeaderState {
                tabs: self
                    .tabs
                    .iter()
                    .map(|(id, document)| TabView {
                        id,
                        title: document.file_name(ui::language(ui.ctx())),
                        dirty: document.is_dirty(),
                        active: id == active,
                    })
                    .collect(),
                can_undo: self.tabs.active().can_undo(),
                can_redo: self.tabs.active().can_redo(),
                ribbon_open: self.tabs.active().ribbon_open(),
                panels_hidden: !self.shell.panels.any_visible(),
                panels_collapsed: self.shell.panels.all_collapsed(),
                assistant_open: self.assistant_open,
                build_short: build_info::short(),
                build_line: build_info::line(),
            }
        };
        let mut header_action = None;
        let mut file_action = None;
        let mut render_action = None;
        let mut prototype_open = false;
        {
            let Self { tabs, .. } = self;
            let lang = ui::language(ui.ctx());
            let header = egui::Panel::top("header").show(ui, |ui| {
                header_action = header::show(ui, &header_state, |ui| {
                    file_action = tabs.active_mut().show_file_menu(ui);
                    if let Some(action) = crate::render_menu::show(ui, lang) {
                        render_action = Some(action);
                    }
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new(text::Message::PrototypesTitle.text(lang)).small())
                                .frame(false),
                        )
                        .on_hover_text(text::Message::PrototypesTitle.text(lang))
                        .clicked()
                    {
                        prototype_open = true;
                    }
                });
            });
            self.assistant_ui.remember_rect("ui.header", header.response.rect);
            let label = text::Message::UiSurfaceHeader.text(lang);
            ui::targets::register_at(
                ui.ctx(),
                ui::targets::ids::HEADER,
                label,
                ui::TargetKind::Surface,
                header.response.rect,
            );
        }
        if let Some(action) = file_action {
            self.handle_file_action(action, ui.ctx());
        }
        if let Some(action) = render_action {
            match action {
                crate::render_menu::RenderMenuAction::Place => {
                    if !self.tabs.active().render_open {
                        self.handle_header_action(crate::header::HeaderAction::Render, ui.ctx());
                    }
                }
                crate::render_menu::RenderMenuAction::Image => self.render_scene_now(ui.ctx()),
                crate::render_menu::RenderMenuAction::Materials => self.material_window.open(),
            }
        }
        if prototype_open {
            let library = self.tabs.active().session.prototypes_shared();
            let catalogue = self.tabs.active().session.catalogue_shared();
            self.prototype_window.open(&library, &catalogue);
        }
        if let Some(action) = header_action {
            self.handle_header_action(action, ui.ctx());
        }
        self.answer_question(ui.ctx());
        self.show_mesh_export_dialog(ui.ctx());
        {
            let library = self.tabs.active().session.materials_shared();
            self.shell.material_pick = self.material_window.assign_material(library.as_ref());
        }

        let chrome = self.design_area(ui);
        if let Some(rect) = self.tabs.active().scene_rect() {
            self.assistant_ui.remember_rect("ui.viewport", rect);
            let label = text::Message::UiSurfaceViewport.text(ui::language(ui.ctx()));
            ui::targets::register_at(ui.ctx(), ui::targets::ids::VIEWPORT, label, ui::TargetKind::Surface, rect);
        } else {
            self.assistant_ui.remember_rect("ui.viewport", egui::Rect::NOTHING);
        }
        self.apply_pending_focus(ui.ctx());
        if std::mem::take(&mut self.pending_render) {
            self.start_render(ui.ctx());
        }
        // The parameter card an inspector button opened floats over the scene, so it is drawn once
        // the workspace has taken this frame's pointer, like the tool card. The render place
        // replaces the workspace, so the card and its inspector are not on screen there.
        if !self.tabs.active().render_open {
            self.tabs.active_mut().show_operation_card(ui.ctx());
            if let Some(rect) = self.tabs.active().operation_card_rect() {
                let label = text::Message::UiSurfaceOperationCard.text(ui::language(ui.ctx()));
                ui::targets::register_at(
                    ui.ctx(),
                    ui::targets::ids::OPERATION_CARD,
                    label,
                    ui::TargetKind::Surface,
                    rect,
                );
            }
            self.tabs.active_mut().show_material_picker(ui.ctx());
            if let Some(rect) = self.tabs.active().material_picker_rect() {
                let label = text::Message::UiSurfaceMaterialPicker.text(ui::language(ui.ctx()));
                ui::targets::register_at(
                    ui.ctx(),
                    ui::targets::ids::MATERIAL_PICKER,
                    label,
                    ui::TargetKind::Surface,
                    rect,
                );
            }
            self.tabs.active_mut().show_banding_picker(ui.ctx());
            if let Some(rect) = self.tabs.active().banding_picker_rect() {
                let label = text::Message::UiSurfaceBandingPicker.text(ui::language(ui.ctx()));
                ui::targets::register_at(
                    ui.ctx(),
                    ui::targets::ids::BANDING_PICKER,
                    label,
                    ui::TargetKind::Surface,
                    rect,
                );
            }
            self.tabs.active_mut().show_fasten_picker(ui.ctx());
            if let Some(rect) = self.tabs.active().fasten_picker_rect() {
                let label = text::Message::UiSurfaceFastenerPicker.text(ui::language(ui.ctx()));
                ui::targets::register_at(
                    ui.ctx(),
                    ui::targets::ids::FASTENER_PICKER,
                    label,
                    ui::TargetKind::Surface,
                    rect,
                );
            }
            self.tabs.active_mut().show_cutter_picker(ui.ctx());
            if let Some(rect) = self.tabs.active().cutter_picker_rect() {
                let label = text::Message::UiSurfaceCutterPicker.text(ui::language(ui.ctx()));
                ui::targets::register_at(
                    ui.ctx(),
                    ui::targets::ids::CUTTER_PICKER,
                    label,
                    ui::TargetKind::Surface,
                    rect,
                );
            }
        }
        self.command_palette(ui);
        // The cluster's *Configure…* link is drawn inside the viewport, which only has the shell;
        // the window owns the Settings modal, so it opens it here on the same frame (U64).
        if std::mem::take(&mut self.shell.open_settings) {
            self.settings_open = true;
            self.settings_section = SettingsSection::Viewport;
            self.settings_notice = None;
        }
        self.settings_window(ui.ctx());
        // Escape closes the material window before the place behind it leaves, so one press closes
        // one thing; the key is taken here because the place draws earlier in the frame.
        if self.material_window.is_open()
            && ui.ctx().input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            if self.material_window.assign_armed().is_some() {
                // Escape cancels the armed viewport pick first, returning to the journal window (U229).
                self.material_window.cancel_assign();
                self.shell.material_pick = None;
            } else if self.material_window.has_filter() {
                self.material_window.clear_filter();
            } else {
                self.material_window.close();
                self.shell.material_pick = None;
            }
        }
        if self.prototype_window.is_open()
            && !self.prototype_window.picker_is_open()
            && ui.ctx().input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.prototype_window.close();
        }
        self.material_window_frame(ui.ctx());
        self.prototype_window_frame(ui.ctx());
        self.assistant(ui.ctx());
        if self.assistant_open {
            if let Some(rect) = self.chat().last_window_rect() {
                self.assistant_ui.remember_rect("ui.assistant", rect);
            }
            if let Some(rect) = self.chat().last_field_rect() {
                self.assistant_ui.remember_rect("ui.assistant.field", rect);
            }
        } else {
            self.assistant_ui.remember_rect("ui.assistant", egui::Rect::NOTHING);
            self.assistant_ui.remember_rect("ui.assistant.field", egui::Rect::NOTHING);
        }
        let now = std::time::Instant::now();
        self.assistant_ui.paint(ui, now);
        if !self.assistant_ui.is_live(now) {
            for (_, document) in self.tabs.iter_mut() {
                document.chat.set_activity(None);
            }
        }
        self.take_render_volume();
        self.take_snaps();
        self.product_frame_card(ui.ctx());
        if let Some(rect) = self.product_card.rect() {
            let label = text::Message::UiSurfaceProductCard.text(ui::language(ui.ctx()));
            ui::targets::register_at(ui.ctx(), ui::targets::ids::PRODUCT_CARD, label, ui::TargetKind::Surface, rect);
        }
        self.home_surface(ui.ctx());
        self.opening_surface(ui.ctx());
        self.draw_work_cursor(ui.ctx());
        self.shell.text_field_focused = ui.ctx().text_edit_focused();
        self.ui_targets = ui::targets::snapshot(ui.ctx());
        // The close command needs the context, which only the frame has: everything else a quit
        // touches — the questions, the settings write — has already happened by now.
        if self.quit_requested {
            self.quit_requested = false;
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
        chrome
    }
}

/// The rect key an assistant `ui_open` or `ui_action` highlights for a surface (J37).
fn surface_target(surface: mcp::Surface) -> String {
    match surface {
        mcp::Surface::Materials => "ui.surface.materials",
        mcp::Surface::Render => "ui.surface.render",
        mcp::Surface::Settings => "ui.surface.settings",
        mcp::Surface::Assistant => "ui.assistant",
    }
    .to_owned()
}

/// The rect key an assistant `ui_action` highlights for a named field (J37, U245).
fn field_target(field: mcp::UiField) -> &'static str {
    match field {
        mcp::UiField::AssistantInput => ui::targets::ids::FIELD_ASSISTANT_INPUT,
        mcp::UiField::TreeFilter => ui::targets::ids::FIELD_TREE_FILTER,
    }
}

/// Reads one registered UI target into the wire shape `ui_inspect` reports (U245).
fn target_to_wire(target: &ui::Target) -> mcp::UiTarget {
    mcp::UiTarget {
        id: target.id.clone(),
        label: target.label.clone(),
        kind: target.kind.word().to_owned(),
        value: target.value.clone(),
        enabled: target.enabled,
        visible: target.visible,
        tooltip: target.tooltip.clone(),
        rect: target.rect.map(|rect| mcp::TargetRect {
            x: rect.min.x,
            y: rect.min.y,
            width: rect.width(),
            height: rect.height(),
        }),
        command: target.command.clone(),
    }
}

/// The word a side panel's state carries in the target snapshot.
fn panel_state_word(state: ui::settings::PanelState) -> &'static str {
    if !state.visible {
        "hidden"
    } else if state.expanded {
        "expanded"
    } else {
        "folded"
    }
}

/// The scene camera a render choice names: the authored camera by its document id, or the viewport's
/// own view. A camera the document no longer holds falls back to the view rather than failing a run.
fn render_camera_base(
    project: &model::Project,
    view: scene::Camera,
    choice: ui::render_page::CameraChoice,
) -> scene::Camera {
    match choice {
        ui::render_page::CameraChoice::Camera(id) => crate::scene_build::camera_by_id(project, id).unwrap_or(view),
        ui::render_page::CameraChoice::View => view,
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
    }

    fn on_exit(&mut self) {
        // The channel's file outlives nothing: a clean exit removes it, so a reader that cannot
        // connect reads "no window is open here" and never a token nobody answers (ADR 0188).
        if let Some(channel) = self.channel.take() {
            channel.shutdown();
        }
        self.persist_settings();
    }
}

/// Reads the command line first: an export or a help request finishes here, before eframe creates a
/// surface, so the same binary writes a package with no window, no GPU and no person (K3).
fn main() -> eframe::Result {
    // The sink is installed before anything can fail: the first tab, the command line and the window
    // all write through it, and a bug report is the file it names (ADR 0168).
    if let Some(path) = logging::install() {
        log::info!(target: "z3l::shell", "log file {}", path.display());
    }
    // The line names the build, not just the product: every development build calls itself `0.1.0`,
    // so a bug report needs the commit and the format to say which one ran (K6).
    log::info!(target: "z3l::shell", "{} starts", build_info::line());
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match cli::parse(&args) {
        Ok(command) => command,
        Err(error) => exit_with(cli::fail(&error, cli::EXIT_USAGE)),
    };
    match cli::run(&command) {
        Some(code) => exit_with(code),
        None => match command {
            cli::Command::Scene(path) => run_window(Some(path)),
            cli::Command::Catalogue(folder) => catalogue_app::run(folder),
            _ => run_window(None),
        },
    }
}

/// Ends the process with `code`, so the tail of `main` — the window — never runs after a command.
fn exit_with(code: i32) -> ! {
    std::process::exit(code)
}

/// Opens the window and runs the editor, on `startup`'s scene when the command line named one.
///
/// The scene opens through the same `open_tab` the File menu and the Home surface use, so a path
/// named on the command line and a path picked in the window produce the same tab, the same recent
/// entry and the same catalogue. A file that does not read is the tab's own error: the window stays
/// open on the sentence and the person can open another scene.
fn run_window(startup: Option<std::path::PathBuf>) -> eframe::Result {
    let options = native_options();
    eframe::run_native(
        theme::PRODUCT_NAME,
        options,
        Box::new(move |cc| {
            let mut app = App::new(cc)?;
            if let Some(path) = startup
                && let Err(error) = app.open_tab(&path)
            {
                app.failed(error);
            }
            Ok(Box::new(app))
        }),
    )
}

/// The window the shell asks `eframe` for: its title and its machine identity both come from the
/// product constants, so a rename cannot leave one of them behind (ADR 0135).
fn native_options() -> eframe::NativeOptions {
    let title = format!("{} {}", theme::PRODUCT_NAME, build_info::short());
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(title)
            .with_app_id(APP_ID)
            .with_inner_size([1280.0, 840.0])
            .with_min_inner_size([640.0, 480.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    options.wgpu_options = preview::with_ray_query(options.wgpu_options);
    options
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use scene::Projection;

    use super::*;
    use crate::view_cluster::{cluster_anchor, projection_button};

    #[test]
    fn the_window_carries_the_product_identity() {
        let options = native_options();
        let title = options.viewport.title.as_deref().expect("the window has a title");
        assert_eq!(
            title,
            format!("{} {}", theme::PRODUCT_NAME, build_info::short()),
            "the title names product and build"
        );
        assert_eq!(
            options.viewport.app_id.as_deref(),
            Some(APP_ID),
            "the window class and the settings path share one id"
        );
        assert_eq!(APP_ID, APP_ID.to_lowercase(), "an app id is a path component, so it carries no capitals");
    }

    #[test]
    fn the_projection_button_draws_the_mode_the_view_is_in() {
        let cases = [
            (Projection::Perspective { fov_y: 0.9 }, icons::view::PERSPECTIVE, "orthographic"),
            (Projection::Orthographic { height: 600.0 }, icons::view::ORTHOGRAPHIC, "perspective"),
        ];
        for (projection, expected_icon, action) in cases {
            let (icon, hint) = projection_button(projection);
            assert_eq!(icon, expected_icon, "{projection:?} draws itself, not the mode a click would reach");
            assert!(hint.text(text::Lang::En).contains(action), "the hint names the switch to `{action}`: {hint:?}");
            assert!(hint.text(text::Lang::En).contains("(O)"), "the hint keeps the shortcut: {hint:?}");
        }
    }

    #[test]
    fn the_cluster_is_anchored_to_the_bottom_centre_of_the_viewport() {
        let wide = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 600.0));
        let narrow = egui::Rect::from_min_size(egui::pos2(240.0, 0.0), egui::vec2(460.0, 600.0));
        let offset = theme::FLOATING_OFFSET;
        for viewport in [wide, narrow] {
            let anchor = cluster_anchor(viewport, offset);
            assert!((anchor.x - viewport.center().x).abs() < f32::EPSILON, "the cluster is centred on x");
            assert!((anchor.y - (viewport.bottom() - offset)).abs() < f32::EPSILON, "and lifted off the bottom");
        }
        assert_ne!(
            cluster_anchor(wide, offset).x,
            cluster_anchor(narrow, offset).x,
            "folding a side panel moves the cluster with the surface it floats over"
        );
    }

    #[test]
    fn the_display_switch_controls_the_block() {
        let mut cluster = ViewCluster::default();
        assert!(!cluster.osd_visible(), "the block is off until the switch is turned on (U42)");
        cluster.show_osd = true;
        assert!(cluster.osd_visible(), "the switch controls the on-screen display (U106)");
    }

    #[test]
    fn the_ribbon_band_follows_the_measured_strip() {
        // The band the tools must stay clear of is the window's, not the scene's: it is the same
        // rectangle whichever tab is active, and the measured strip wins over the nominal height.
        let mut shell = Shell::default();
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 600.0));
        let unfolded = shell.ribbon_band(area, true).height();
        assert!(unfolded > 0.0, "an unfolded ribbon covers part of the viewport");
        assert!((shell.ribbon_inset(true) - unfolded).abs() < f32::EPSILON, "the panels start below the same band");
        assert_eq!(shell.ribbon_band(area, false).height(), ui::toolbars::height(false));

        shell.ribbon_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 91.0)));
        assert!((shell.ribbon_inset(true) - 91.0).abs() < f32::EPSILON, "the strip that was drawn wins");
        assert!((shell.ribbon_band(area, true).height() - 91.0).abs() < f32::EPSILON);
        assert!(
            (shell.ribbon_band(area, false).height() - 91.0).abs() < f32::EPSILON,
            "a measured strip is the band whatever its nominal height was"
        );
    }
    #[test]
    fn a_prototype_card_from_an_unclassified_k3_catalogue_creates_the_drawer() {
        let mm = |value: i64| units::Length::from_micrometres(value.saturating_mul(1_000));
        let catalogue = catalog::Starter::new()
            .board("chipboard", 7897, "ЛДСП Дуб", "chipboard", mm(18))
            .component(4816, "Направляющая левая", (mm(46), mm(397), mm(44)), "")
            .catalogue()
            .expect("the K3-like catalogue builds");
        let library = catalog::PrototypeLibrary::built_in();
        let mut window = ui::prototype_window::PrototypeWindow::new();
        window.open(&library, &catalogue);
        let act = window.instantiate_selected(&library, text::Lang::En).expect("the card act");
        let ui::prototype_window::Act::Instantiate { prototype, mechanism, parameters } = act else {
            panic!("the card builds an instantiate act");
        };
        let root =
            model::Container::new(model::Id::new(1).expect("a root"), "Root", model::Placement::IDENTITY, Vec::new());
        let project = model::Project::new(root).expect("an empty project");
        let mut session =
            engine::Session::with_directory(project, catalogue).with_prototypes(std::sync::Arc::new(library));
        let parent = session.project().root().id();
        let mut params = serde_json::json!({
            "parent": parent,
            "prototype": prototype,
            "parameters": parameters,
        });
        if let Some(item) = mechanism {
            params["mechanism"] = serde_json::Value::from(item.to_string());
        }
        let created = session
            .dispatch(engine::PROTOTYPE_INSTANTIATE_ID, &params)
            .expect("the card creates the drawer from the real catalogue records")
            .created_id()
            .expect("a created root");
        let container = session.project().container(created).expect("the drawer assembly");
        let side = container
            .children()
            .iter()
            .find_map(|node| match node {
                model::Node::Panel(panel) if panel.name() == "Drawer side L" => Some(panel.nominal_size().length()),
                _ => None,
            })
            .expect("the left side panel");
        assert_eq!(side, mm(397), "the K3 runner's width fallback drove the box depth");
    }

    #[test]
    fn a_new_prototype_written_to_the_workshop_library_is_used_without_a_code_change() {
        let dir = std::env::temp_dir().join(format!("z3l-q3-auth-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = catalog::PrototypeStore::at(&dir);
        let mut record = catalog::drawer_box();
        record.id = "shop-drawer".to_owned();
        record.name = "Shop drawer".to_owned();
        record.version = 2;
        // A workshop's own record differs from the built-in only in data.
        record.steps.retain(|step| step.name != "back");
        store.save(&record).expect("the record saves to the workshop library");
        let library = std::sync::Arc::new(store.read().expect("the library reads back"));
        assert!(library.get("shop-drawer").is_some(), "the new prototype is in the library");

        let mm = |value: i64| units::Length::from_micrometres(value.saturating_mul(1_000));
        let catalogue = catalog::Starter::new()
            .board("chipboard", 2, "White melamine chipboard", "chipboard", mm(18))
            .component(305, "Runner 450", (mm(450), mm(45), mm(12)), "50.03.02")
            .extension(mm(450))
            .catalogue()
            .expect("a small runner catalogue");
        let root =
            model::Container::new(model::Id::new(1).expect("a root"), "Root", model::Placement::IDENTITY, Vec::new());
        let project = model::Project::new(root).expect("an empty project");
        let mut session = engine::Session::with_directory(project, catalogue).with_prototypes(library);
        let parent = session.project().root().id();
        let runner = model::ItemId::new(1, 305).expect("the runner id");
        let outcome = session
            .dispatch(
                engine::PROTOTYPE_INSTANTIATE_ID,
                &serde_json::json!({
                    "parent": parent,
                    "prototype": "shop-drawer",
                    "mechanism": runner,
                    "parameters": {
                        "width": {"type": "length", "value": 600_000},
                        "height": {"type": "length", "value": 150_000}
                    }
                }),
            )
            .expect("the authored prototype instantiates with no code change");
        let root = outcome.created_id().expect("a created assembly");
        let children = session.project().container(root).expect("the assembly").children();
        assert_eq!(children.len(), 3, "two sides and the bottom: the shop's record dropped the back");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
