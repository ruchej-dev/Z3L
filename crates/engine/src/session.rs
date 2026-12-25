//! The editing session: document, command dispatch and undo/redo.

use std::collections::HashSet;
use std::sync::Arc;

use catalog::{Catalogue, InteriorLibrary, PrototypeLibrary, SkillCardLibrary};
use geom::Contact;
use materials::Catalog;
use model::{
    BandingSpec, ClassCode, DerivedHoles, EdgeBanding, EdgeBevel, Geometry, Id, ItemId, MaterialRef, PanelGeometry,
    PanelMaterialDefaults, PanelNominalSize, PanelOutline, PanelTrims, Placement, Project, ProjectError,
    WorkshopProfile,
};
use param::EdgeBandProfile;
use serde::Serialize;
use serde_json::Value;
use thiserror::Error;
use units::Length;

use crate::batch::{self, BatchEffect, BatchOptions, BatchReport, BatchStep};
use crate::commands::{CommandError, CommandOutcome, CommandRegistry};
use crate::diagnostics::{PanelDiagnostic, RecordMaterialGap, diagnose_panel, record_material_gaps};
use crate::no_contact::NoContact;
use crate::no_shapes::NoShapes;
use crate::panel_cmds::{CREATE_ID as PANEL_CREATE_ID, PanelCreate};
use crate::parts::{InstanceResolve, PartSource, Resolve};
use crate::preview::Preview;
use crate::read::{self, Query, QueryError};
use crate::resolve;

/// One edit by the user — a drag or a run of keystrokes — as a single undo entry.
///
/// A field commits while the user drags it, so one command runs many times with a new value each
/// frame. Those dispatches belong to one scope, so undo returns the value the field had before the
/// hand touched it instead of the frame before the last one (ADR 0092).
///
/// A scope is one of two kinds. A **guarded** scope is the default and what every field and every
/// drag opens: each command runs on a copy of the document, so a command that refuses costs its own
/// sentence and nothing else, and the steps before it stand. A **planned** scope is opened by a
/// caller that has decided every step before the first one runs — an import's plan — and then there
/// is nothing left to protect: the commands run on the document itself and the whole edit copies it
/// once, as the entry `undo` restores. A step that still refuses ends the edit and the document
/// returns to where it started, because a plan that half ran is a plan that was wrong, and a quarter
/// of a kitchen is worse than a sentence (K18).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EditScope {
    /// The number that tells one scope of a session from another.
    token: u64,
    /// Whether the steps are planned: no copy per command, and a refusal ends the whole edit.
    planned: bool,
}

/// Why the product a caller named cannot be opened.
///
/// A refusal here writes nothing: opening is session view state, so an id that is not a product is
/// the only way the act fails, and the sentence is the one both doors print.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("no product has id {id}; name a product of the scene")]
pub struct OpenProductError {
    /// The id that is not a product of the document.
    pub id: Id,
}

/// The most boards one evenly fill may lay.
///
/// A row is bounded by the void it fills, so a real row is a few dozen boards; the cap is what keeps
/// a hostile request — a count typed past the niche, a caller that asks for a million — from asking
/// the document for an unbounded batch (ADR 0198).
pub const MAX_FILL_ROW: usize = 512;

/// What one evenly fill writes: the board it repeats and where the row starts.
///
/// The value is the whole gesture of U125: a shape every board is born with, the first board's
/// placement, and the two numbers that repeat it — the axis the row runs along and the pitch. The
/// numbers come from the model's [`model::FillRowPlan`], so the ghosts the maker saw and the boards
/// the history records are one answer (N10).
#[derive(Clone, Debug, PartialEq)]
pub struct FillRowCreate {
    /// The open product the boards land in.
    pub product: Id,
    /// The word each board is named by; every board takes the next number no sibling carries (X63).
    pub name: String,
    /// The panel material the boards are made of, from the session catalogue.
    pub material: ItemId,
    /// The nominal length and width every board of the row is born with.
    pub nominal_size: PanelNominalSize,
    /// The outline every board is born with, when the tool measured one.
    pub outline: Option<PanelOutline>,
    /// The end bevels the shaped fill measured, one per beveled outline edge.
    pub bevels: Vec<EdgeBevel>,
    /// The end trims the board is laid with.
    pub trims: PanelTrims,
    /// The furniture class the parts play.
    pub class: Option<ClassCode>,
    /// The standard type every board of the row is born as (U139).
    pub kind: model::PanelType,
    /// The first board's placement in the parent frame.
    pub placement: Placement,
    /// The parent axis the row repeats along: the panel's own thickness axis.
    pub axis: usize,
    /// The distance from one board's near face to the next one's, in millimetres.
    pub pitch: f64,
    /// How many boards the row holds.
    pub count: usize,
}

/// The name each board of a row takes: the word, then the numbers no sibling carries (X63).
///
/// The names are read from the document once and then claimed one by one, because the batch's steps
/// run on a copy: two boards of one row may not be named alike, and a second row laid beside the
/// first takes the numbers it left free.
fn row_names(project: &Project, parent: Id, base: &str, count: usize) -> Result<Vec<String>, String> {
    let taken: HashSet<String> = project
        .container(parent)
        .map(|container| container.children().iter().map(|child| child.name().to_owned()).collect())
        .unwrap_or_default();
    let bound = count.saturating_add(taken.len()).saturating_add(2);
    let mut names = Vec::with_capacity(count);
    for number in 1..=bound {
        if names.len() >= count {
            break;
        }
        let candidate = if number == 1 { base.to_owned() } else { format!("{base} {number}") };
        if !taken.contains(&candidate) {
            names.push(candidate);
        }
    }
    if names.len() < count {
        return Err("The row cannot name its boards: every number beside the word is taken.".to_owned());
    }
    Ok(names)
}

/// One command's parameters as the batch carries them.
fn encoded<T: Serialize>(params: &T) -> Result<Value, String> {
    serde_json::to_value(params).map_err(|error| format!("could not encode command parameters: {error}"))
}

/// The edit scope that is open right now, and whether it already owns an undo entry.
#[derive(Clone, Copy, Debug)]
struct OpenEdit {
    scope: EditScope,
    /// Whether the scope's first dispatch has pushed the snapshot taken before the edit.
    snapshot_pushed: bool,
}

/// A document plus its undo/redo history and saved-content marker.
#[derive(Debug)]
pub struct Session {
    project: Project,
    saved_project: Project,
    undo: Vec<Project>,
    redo: Vec<Project>,
    dirty: bool,
    /// The workshop's catalogue, shared with every tab of the window: a reload swaps one `Arc`.
    catalogue: Arc<Catalogue>,
    /// The workspace's interior asset library, shared like the catalogue (N45).
    interior: Arc<InteriorLibrary>,
    /// The workspace's prototype library, built-ins and the user's versioned records (Q3).
    prototypes: Arc<PrototypeLibrary>,
    /// The workshop's skill cards, the data records a build can be requested through (J12).
    skill_cards: Arc<SkillCardLibrary>,
    /// How often the shell installed a newer interior asset library.
    interior_version: u64,
    /// How often the shell installed a newer catalogue. The catalogue is not the document, so a
    /// reload moves no document revision; the frame follows this counter instead
    /// (`docs/domain/nomenclature.md` §13).
    directory_version: u64,
    /// The render's material library, shared with every tab of the window like the catalogue.
    ///
    /// A frame is built from it and no document field holds it: a shop edits its materials once and
    /// every part that names one follows (ADR 0243, Y8).
    materials: Arc<Catalog>,
    /// How often the shell installed a newer material library. The library is not the document, so a
    /// reload moves no document revision; the frame follows this counter instead.
    materials_version: u64,
    edit: Option<OpenEdit>,
    next_scope: u64,
    /// The overlay a previewing operation fills; see [`Preview`].
    preview: Preview,
    /// What this session resolved its catalogue instances to, and the reader behind them.
    ///
    /// Derived data, like a panel's thickness: a resolve runs again when the document's revision or
    /// the directory moved, and every frame reads the answer without opening a file (ADR 0149, O13).
    instances: InstanceResolve,
    /// The contact adapter every command and every drag of this session measures a body with.
    ///
    /// The shell installs the real one once ([`Session::with_contact`]); a session that never had it
    /// installed keeps the world-box reading, which is what the document did before the port existed
    /// (ADR 0179).
    contact: Arc<dyn Contact>,
    /// The provider that builds the real surface of a panel or constructive body (H4, ADR 0365).
    shapes: Arc<dyn model::ShapeProvider>,
    /// The geometry kernel service, installed by the shell like the contact adapter.
    ///
    /// A baked mesh is cut through it, because applying a step to one is a kernel operation and no
    /// feature history describes it (ADR 0266, W2). A session that never had it installed refuses in
    /// a sentence rather than storing a body nobody can draw.
    mesh_boolean: Arc<dyn param::MeshBoolean>,
    /// The workshop's own numbers the inspector reads.
    ///
    /// Settings and never document data (`PROJECT.md`, §Domain specifications): the scene file does
    /// not carry it, so the same document opened in another shop is measured by that shop's gaps and
    /// sheet. The shell seeds it from the workspace settings (J12); a session born without one uses
    /// the record's defaults.
    profile: WorkshopProfile,
    /// The scene's factory material defaults for newly created panels (U225, ADR 0391).
    ///
    /// Seeded from the scene file's `settings.panel` by the shell; never a workspace setting, so two
    /// scenes can be built from different boards. A session born without one selects nothing.
    panel_defaults: PanelMaterialDefaults,
    /// The one product the user is working in, or `None` while every product is closed.
    ///
    /// Openness is view state per session (ADR 0098, ADR 0029): it is opened and closed by a view
    /// operation, never by a command and never written to the scene file. A tab owns its session,
    /// so two tabs keep two different products open.
    active_product: Option<Id>,
    /// What an agent attached to this session may do with the document; see [`AgentMode`].
    ///
    /// The mode is view state (ADR 0029, ADR 0190), so it is never serialised, never enters the
    /// history and dies with the session. A headless session is created in [`AgentMode::Build`],
    /// because a process that started a tool server made that choice by starting it; the window's
    /// tab sets its own mode on creation, and that mode starts at [`AgentMode::Plan`].
    agent: AgentMode,
}

/// What an agent attached to a session may do with the document it is looking at.
///
/// Two modes, held by the session and switched by the person, never by the model (ADR 0190):
/// [`AgentMode::Plan`] answers every agent batch with the dry run the command line already has, so
/// the person reads what *would* land, and [`AgentMode::Build`] lets it land as one undo entry.
/// The switch gates the agent doors — the tool server, the attached channel and a chat turn — and
/// never the person's own commands, which dispatch straight into the session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AgentMode {
    /// The agent answers with a plan: the same commands run on a copy and nothing is written.
    #[default]
    Plan,
    /// The agent's batch lands, as one undo entry per call.
    Build,
}

impl AgentMode {
    /// The word the wire and the panel print for this mode.
    ///
    /// It is English because a tool answer is a contract a model reads, not a sentence the
    /// interface translates; the panel draws its own words from `text::Message` (ADR 0135).
    pub const fn word(self) -> &'static str {
        match self {
            Self::Plan => "plan",
            Self::Build => "build",
        }
    }
}

/// The node ids a command changed in a way that can move, reshape or place a body: creation, a
/// changed world box, or a changed panel/object/instance geometry payload. A rename or a material
/// swap produces none.
fn changed_geometry_ids(before: &Project, after: &Project, outcome: &CommandOutcome) -> HashSet<Id> {
    let mut ids = HashSet::new();
    if let Some(id) = outcome.created_id() {
        ids.insert(id);
    }
    let after_ids = after.query(&model::NodeQuery::any());
    for id in after_ids {
        let Some(node_after) = after.node(id) else {
            continue;
        };
        let Some(node_before) = before.node(id) else {
            ids.insert(id);
            continue;
        };
        let box_changed = before.world_box(id) != after.world_box(id);
        let payload_changed = match (before.panel(id), after.panel(id)) {
            (Some(a), Some(b)) => {
                a.nominal_size() != b.nominal_size()
                    || a.outline() != b.outline()
                    || a.machining() != b.machining()
                    || a.bevels() != b.bevels()
                    || a.bend() != b.bend()
                    || a.trims() != b.trims()
                    || a.edge_profiles() != b.edge_profiles()
                    || a.edge_banding() != b.edge_banding()
            }
            (None, None) => match (before.object(id), after.object(id)) {
                (Some(a), Some(b)) => a.geometry() != b.geometry(),
                (None, None) => match (before.instance(id), after.instance(id)) {
                    (Some(a), Some(b)) => a.placement() != b.placement() || a.item() != b.item(),
                    _ => false,
                },
                _ => true,
            },
            _ => true,
        };
        if node_before != node_after && (box_changed || payload_changed) {
            ids.insert(id);
        }
    }
    ids
}

impl Session {
    /// Creates a clean session around a document with an empty catalogue.
    pub fn new(project: Project) -> Self {
        Self::with_directory(project, Catalogue::default())
    }

    /// Creates a clean session around a document and its read-only nomenclature catalogue.
    ///
    /// The catalogue arrives as one value or as an `Arc` of one: a new tab hands over the snapshot
    /// the window is already on rather than copying every record of it.
    pub fn with_directory(project: Project, catalogue: impl Into<Arc<Catalogue>>) -> Self {
        let saved_project = project.clone();
        Self {
            project,
            saved_project,
            undo: Vec::new(),
            redo: Vec::new(),
            dirty: false,
            catalogue: catalogue.into(),
            directory_version: 0,
            interior: Arc::new(InteriorLibrary::empty()),
            interior_version: 0,
            prototypes: Arc::new(PrototypeLibrary::built_in()),
            skill_cards: Arc::new(SkillCardLibrary::empty()),
            materials: Arc::new(Catalog::default()),
            materials_version: 0,
            edit: None,
            next_scope: 0,
            preview: Preview::new(),
            instances: InstanceResolve::default(),
            contact: Arc::new(NoContact),
            shapes: Arc::new(NoShapes),
            mesh_boolean: Arc::new(param::NoMeshBoolean),
            profile: WorkshopProfile::default(),
            panel_defaults: PanelMaterialDefaults::default(),
            active_product: None,
            agent: AgentMode::Build,
        }
    }

    /// The same session, measuring contact with the adapter the shell built.
    ///
    /// It is set once, when the window is composed, and never swapped while a document is open: a
    /// session measures one way, so a drag and the write it commits cannot disagree (ADR 0179).
    pub fn with_contact(mut self, contact: Arc<dyn Contact>) -> Self {
        self.contact = contact;
        self
    }

    /// The contact adapter this session measures a body with.
    pub fn contact(&self) -> &dyn Contact {
        &*self.contact
    }

    /// The same session, measuring panel and constructive bodies by their real surface.
    pub fn with_shapes(mut self, shapes: Arc<dyn model::ShapeProvider>) -> Self {
        self.shapes = shapes;
        self
    }

    /// The shape provider this session measures a panel or constructive body with.
    pub fn shapes(&self) -> &dyn model::ShapeProvider {
        &*self.shapes
    }

    /// The same session, cutting baked bodies with the service the shell built.
    pub fn with_mesh_boolean(mut self, mesh_boolean: Arc<dyn param::MeshBoolean>) -> Self {
        self.mesh_boolean = mesh_boolean;
        self
    }

    /// The geometry kernel service this session cuts a baked body with.
    pub fn mesh_boolean(&self) -> &dyn param::MeshBoolean {
        &*self.mesh_boolean
    }

    /// Cuts a baked body with one boolean step through the installed kernel service.
    ///
    /// A mesh has no history to append a step to, so the answer is the body itself and the caller
    /// stores it as a new asset. The refusal is a sentence because both callers print it as it
    /// stands: the command in the status bar and the armed boolean under its own preview (W2,
    /// ADR 0266).
    pub fn cut_baked(&self, base: &model::Mesh, boolean: &model::Boolean) -> Result<model::Mesh, String> {
        self.mesh_boolean.boolean(base, boolean).map_err(|error| error.to_string())
    }

    /// The same session reading the workshop's part documents through `source`.
    ///
    /// The reader is the shell's: `engine` never opens a file, and a test hands over a map (ADR 0149,
    /// `plan/notes/O13.md`). A session built without one answers that every part document is missing,
    /// so its instances draw placeholders.
    pub fn with_parts(mut self, source: Arc<dyn PartSource>) -> Self {
        self.instances.set_source(source);
        self
    }

    /// Installs the part reader on a session that already exists.
    pub fn set_parts(&mut self, source: Arc<dyn PartSource>) {
        self.instances.set_source(source);
    }

    /// Resolves every instance now if the document or the directory moved, and answers what they
    /// resolved to.
    ///
    /// The shell calls this once per rebuild, before it evaluates a frame; a command that copies an
    /// instance's contents calls it too. The walk is cached, so an untouched scene costs one
    /// comparison and no read (`docs/domain/document.md` §4 step 13).
    pub fn resolve_instances(&mut self) -> &Resolve {
        self.instances.resolve_with_interior(
            &self.project,
            &self.catalogue,
            &self.interior,
            self.directory_version,
            self.interior_version,
        )
    }

    /// The contact plane set a catalogue record's part document root carries, or the one an interior
    /// asset's record states, when it is readable.
    pub fn part_contact_planes(&mut self, item: model::ItemId) -> Option<model::ContactPlanes> {
        self.instances.contact_planes_of(item, &self.catalogue, &self.interior)
    }

    /// The workspace's interior asset library, as the last reload left it.
    pub fn interior(&self) -> &InteriorLibrary {
        &self.interior
    }

    /// The interior asset library as the one value every tab shares.
    pub fn interior_shared(&self) -> Arc<InteriorLibrary> {
        Arc::clone(&self.interior)
    }

    /// How often a newer interior asset library was installed.
    pub const fn interior_version(&self) -> u64 {
        self.interior_version
    }

    /// The same session reading `interior` instead of the empty library.
    pub fn with_interior(mut self, interior: impl Into<Arc<InteriorLibrary>>) -> Self {
        self.interior = interior.into();
        self
    }

    /// Installs a newer snapshot of the interior asset library: workspace data, never a document
    /// write, so no revision, no undo entry and no saved marker moves.
    pub fn set_interior(&mut self, interior: Arc<InteriorLibrary>) {
        self.interior = interior;
        self.interior_version = self.interior_version.wrapping_add(1);
        self.preview.clear();
    }

    /// The workspace's prototype library, as the last reload left it.
    pub fn prototypes(&self) -> &PrototypeLibrary {
        &self.prototypes
    }

    /// The prototype library as the one value every tab shares.
    pub fn prototypes_shared(&self) -> Arc<PrototypeLibrary> {
        Arc::clone(&self.prototypes)
    }

    /// The same session reading `prototypes` instead of the built-ins alone.
    pub fn with_prototypes(mut self, prototypes: impl Into<Arc<PrototypeLibrary>>) -> Self {
        self.prototypes = prototypes.into();
        self
    }

    /// Installs a newer snapshot of the prototype library: workspace data, never a document
    /// write, so no revision, no undo entry and no saved marker moves.
    pub fn set_prototypes(&mut self, prototypes: Arc<PrototypeLibrary>) {
        self.prototypes = prototypes;
    }

    /// The workshop's skill card library, as the last load left it (J12).
    pub fn skill_cards(&self) -> &SkillCardLibrary {
        &self.skill_cards
    }

    /// The skill card library as the one value every tab shares.
    pub fn skill_cards_shared(&self) -> Arc<SkillCardLibrary> {
        Arc::clone(&self.skill_cards)
    }

    /// The same session reading `skill_cards` instead of the empty library.
    pub fn with_skill_cards(mut self, skill_cards: impl Into<Arc<SkillCardLibrary>>) -> Self {
        self.skill_cards = skill_cards.into();
        self
    }

    /// Installs a newer snapshot of the skill card library: workspace data, never a document
    /// write, so no revision, no undo entry and no saved marker moves.
    pub fn set_skill_cards(&mut self, skill_cards: Arc<SkillCardLibrary>) {
        self.skill_cards = skill_cards;
    }

    /// What the last resolve answered, without resolving anything.
    pub fn instances(&self) -> &Resolve {
        self.instances.answer()
    }

    /// The workshop's numbers the inspector reads, as the workspace settings will seed them.
    pub fn profile(&self) -> &WorkshopProfile {
        &self.profile
    }

    /// Replaces the workshop's numbers: a setting changes, no revision and no undo entry.
    pub fn set_profile(&mut self, profile: WorkshopProfile) {
        self.profile = profile;
    }

    /// The same session reading `profile` instead of the record's defaults.
    pub fn with_profile(mut self, profile: WorkshopProfile) -> Self {
        self.profile = profile;
        self
    }

    /// The scene's factory material defaults for newly created panels (U225, ADR 0391).
    pub fn panel_defaults(&self) -> &PanelMaterialDefaults {
        &self.panel_defaults
    }

    /// Replaces the scene's panel material defaults: a scene setting changes, no revision and no
    /// undo entry.
    pub fn set_panel_defaults(&mut self, defaults: PanelMaterialDefaults) {
        self.panel_defaults = defaults;
    }

    /// The board a newly created panel takes: the scene's configured board when the catalogue still
    /// holds it, otherwise the first board in catalogue id order, so creation is always deterministic.
    pub fn default_panel_board(&self) -> Option<catalog::BoardView> {
        crate::panel_cmds::default_panel_board(&self.catalogue, &self.panel_defaults)
    }

    /// The edge band a newly created rectangle panel takes, when the configured record still exists.
    pub fn default_panel_edge(&self) -> Option<catalog::BandingView> {
        crate::panel_cmds::default_panel_edge(&self.catalogue, &self.panel_defaults)
    }

    /// The render finish a newly created panel takes, when the configured record still exists.
    pub fn default_panel_finish(&self) -> Option<MaterialRef> {
        crate::panel_cmds::default_panel_finish(&self.materials, &self.panel_defaults)
    }

    /// The mistakes the rules can prove, in the report's stable order, writing nothing.
    ///
    /// The pass reads the document, the catalogue, the profile and the contact adapter the session
    /// already holds, so the tool, the command line and the panel cannot disagree about a finding
    /// (ADR 0191). It is a derivation like [`Session::panel_diagnostics`]: no revision moves and the
    /// history never sees it.
    pub fn inspect(&self) -> Vec<crate::inspect::Finding> {
        crate::inspect::inspect_with(
            &self.project,
            &self.catalogue,
            &self.profile,
            &*self.contact,
            &*self.shapes,
            Some(self.instances.answer()),
        )
    }

    /// Resolves the instances first, then answers the scene's findings.
    pub fn inspect_resolved(&mut self) -> Vec<crate::inspect::Finding> {
        self.resolve_instances();
        self.inspect()
    }

    /// The one open product, or `None` when every product is closed (ADR 0098).
    ///
    /// This is view state: it is never serialised with the document, and a tab that is closed
    /// forgets it with its session.
    pub fn active_product(&self) -> Option<Id> {
        self.active_product
    }

    /// Opens `id` as the working product, replacing whichever product was open.
    ///
    /// This is a view operation, not a command: it writes no document field, moves no revision and
    /// leaves no undo entry. Only a container whose class plays the product role can be opened; a
    /// part, a group or the root changes nothing and returns `false` (ADR 0098, ADR 0100).
    pub fn open_product(&mut self, id: Id) -> bool {
        if !self.project.container(id).is_some_and(|container| container.is_product()) {
            return false;
        }
        self.active_product = Some(id);
        true
    }

    /// Opens the product a caller named, or says why the id is not one.
    ///
    /// A door that is not the window — the command line's `--product` and the tool surface's
    /// `product` field — has no double click to point at, so it names an id and needs one sentence
    /// when the id is not a product. The rule stays [`Session::open_product`]'s: one product is
    /// open, opening replaces the previous one, and nothing of the document moves (ADR 0098).
    pub fn open_named_product(&mut self, id: Id) -> Result<(), OpenProductError> {
        if self.open_product(id) { Ok(()) } else { Err(OpenProductError { id }) }
    }

    /// Closes the open product, so no product is being worked in.
    pub fn close_product(&mut self) {
        self.active_product = None;
    }

    /// Drops the open product when the document no longer holds it as a product.
    ///
    /// A delete, a conversion to a group or an undo can take the product away; the session must not
    /// keep pointing at a node that is gone or has stopped being a product.
    fn retain_active_product(&mut self) {
        if self
            .active_product
            .is_some_and(|id| !self.project.container(id).is_some_and(|container| container.is_product()))
        {
            self.active_product = None;
        }
    }

    /// What an agent attached to this session may do with the document (ADR 0190).
    pub const fn agent_mode(&self) -> AgentMode {
        self.agent
    }

    /// Switches the agent's mode. This is the person's act, and it writes no document field.
    pub fn set_agent_mode(&mut self, mode: AgentMode) {
        self.agent = mode;
    }

    /// The current document. Commands are the only way to mutate it.
    pub fn project(&self) -> &Project {
        &self.project
    }

    /// The overlay a previewing operation fills, drawn instead of the document's geometry.
    pub fn preview(&self) -> &Preview {
        &self.preview
    }

    /// Shows `geometry` for `node` until the overlay is cleared.
    ///
    /// This is the one way a previewing operation reaches the viewport: it writes no document field,
    /// moves no revision and leaves no undo entry, so the single command behind the ✓ is the only
    /// thing the user can undo.
    pub fn set_preview_geometry(&mut self, node: Id, geometry: Geometry) {
        self.preview.set(node, geometry);
    }

    /// Drops the overlay, so the viewport draws the document again.
    pub fn clear_preview(&mut self) {
        self.preview.clear();
    }

    /// The counter the shell compares with the version its uploaded frame was built from.
    pub fn preview_version(&self) -> u64 {
        self.preview.version()
    }

    /// The geometry the viewport draws for `node`: the preview when the overlay holds one, else the
    /// document's own.
    pub fn drawn_geometry(&self, node: Id) -> Option<&Geometry> {
        self.preview.geometry(node).or_else(|| self.project.object(node).map(|object| object.geometry()))
    }

    /// The session-scoped, read-only nomenclature catalogue.
    pub fn catalogue(&self) -> &Catalogue {
        &self.catalogue
    }

    /// The catalogue as the one value every tab shares, for a tab that is about to open.
    pub fn catalogue_shared(&self) -> Arc<Catalogue> {
        Arc::clone(&self.catalogue)
    }

    /// How often a newer catalogue was installed, so the shell knows its frame is stale.
    pub fn directory_version(&self) -> u64 {
        self.directory_version
    }

    /// Installs a newer snapshot of the catalogue.
    ///
    /// The catalogue is not the document: this swaps one value, writes no field of the project,
    /// pushes no undo entry and leaves the saved-content marker alone, so a catalogue that changed
    /// underneath the editor invalidates nothing a person did (`docs/domain/nomenclature.md` §13,
    /// ADR 0148). What was derived from the old rows is not thrown away either: the panel meshes are
    /// keyed by the thicknesses they were built from, so a rebuild follows the rows that moved. The
    /// preview a running operation filled does not survive, because its geometry was measured
    /// against the rows that are gone.
    pub fn set_catalogue(&mut self, catalogue: Arc<Catalogue>) {
        self.catalogue = catalogue;
        self.preview.clear();
        self.directory_version = self.directory_version.wrapping_add(1);
    }

    /// The render's read-only material library.
    pub fn materials(&self) -> &Catalog {
        &self.materials
    }

    /// The library as the one value every tab shares, for a tab that is about to open.
    pub fn materials_shared(&self) -> Arc<Catalog> {
        Arc::clone(&self.materials)
    }

    /// How often a newer material library was installed, so the shell knows its frame is stale.
    pub fn materials_version(&self) -> u64 {
        self.materials_version
    }

    /// Installs a newer snapshot of the render's material library.
    ///
    /// The library is not the document: this swaps one value, writes no field of the project,
    /// pushes no undo entry and leaves the saved-content marker alone. What was derived from it is
    /// the frame, which the shell re-derives from this counter — a picture a shop replaced is read
    /// again, and no panel, its thickness or its geometry depends on a material here.
    pub fn set_materials(&mut self, materials: Arc<Catalog>) {
        self.materials = materials;
        self.materials_version = self.materials_version.wrapping_add(1);
    }

    /// The same session sharing the render library of `other`, which is how a new tab takes the
    /// workshop's materials from the tab in front of the user.
    pub fn with_materials(mut self, materials: impl Into<Catalog>) -> Self {
        self.materials = Arc::new(materials.into());
        self
    }

    /// Resolves one panel's geometry against the session catalogue.
    ///
    /// Catalogue material dimensions take precedence; the stored fallbacks are used only when a
    /// material is missing. This keeps rendering, diagnostics and the panel card on one source of
    /// truth.
    pub fn panel_geometry(&self, panel_id: Id) -> Result<PanelGeometry, ProjectError> {
        resolve::panel_geometry(&self.project, &self.catalogue, panel_id)
    }

    /// The holes one panel receives, from its own document's segments and from the lines its models
    /// bring.
    ///
    /// The document's segments are paired with the panels exactly as [`Project::holes`] pairs them;
    /// the lines a resolved model carries arrive already in the scene's frame, so an instance's line
    /// and an authored segment cannot disagree about which board receives which bore (O39). A
    /// panel's own fastener rows contribute their lines too: the record's rule places the fasteners
    /// and its model's line drills them, so a confirmat's bore is the same derivation a hand-authored
    /// one takes (U134). The answer is the last resolve the session ran, which is fresh before a
    /// frame and before any command; a caller that changed the scene calls
    /// [`Session::resolve_instances`] first.
    pub fn panel_holes(&self, panel: Id) -> Result<DerivedHoles, ProjectError> {
        let geometry = self.panel_geometry(panel)?;
        let answer = self.instances.answer();
        let mut lines = answer.lines().to_vec();
        lines.extend_from_slice(answer.fastening());
        self.project.holes_with(panel, &geometry, &lines)
    }

    /// Resolves one panel's geometry inside `document`, which may be a part document.
    ///
    /// A part document's panel is not a node of the scene, so the scene's own `panel_geometry` cannot
    /// answer it: the frame draws the contents of a resolved instance through this door, with the
    /// document the resolver read (O13).
    pub fn panel_geometry_of(&self, document: &Project, panel_id: Id) -> Result<PanelGeometry, ProjectError> {
        resolve::panel_geometry(document, &self.catalogue, panel_id)
    }

    /// Resolves a banding profile against the session catalogue.
    ///
    /// The catalogue supplies both the thickness that widens the core and the visible band width;
    /// stored fallbacks cover a material that is missing from the catalogue.
    pub fn band_profile(&self, band: &EdgeBanding) -> EdgeBandProfile {
        self.band_spec_profile(&band.spec())
    }

    /// Resolves a banding profile for either an edge or a corner owner.
    pub fn band_spec_profile(&self, spec: &BandingSpec) -> EdgeBandProfile {
        EdgeBandProfile::new(resolve::spec_thickness(spec, &self.catalogue), resolve::spec_width(spec, &self.catalogue))
    }

    /// The radius a milling's cutter cuts with, when the catalogue still carries it.
    ///
    /// The document stores the cutter's record and never its size: the radius is the catalogue's
    /// answer, so a tool that leaves the park leaves the record readable and the panel's diagnostic
    /// names what is missing (`docs/domain/technology.md` §4). A record that is not a router bit — a
    /// blade, a dowel — answers `None`, because only a bit's radius is a shape on the panel.
    pub fn cutter_radius(&self, cutter: ItemId) -> Option<Length> {
        self.catalogue.tool(cutter)?.radius()
    }

    /// Resolves a base-and-finish appearance against the session's render library (O18).
    ///
    /// The base supplies the base group and the finish the coat group; a missing base or finish is a
    /// refusal naming the record, and a record that is the wrong half is refused by its name.
    pub fn resolve_material(
        &self,
        appearance: model::Appearance,
    ) -> Result<materials::Composition<'_>, materials::ComposeError> {
        resolve::appearance(&self.materials, appearance)
    }

    /// Resolves one catalogue record's own appearance against the session's render library.
    ///
    /// `None` is a record that names no appearance, or no such record; a record naming one answers
    /// the same composition a part naming the same base and finish answers (O18).
    pub fn resolve_record_material(
        &self,
        record: ItemId,
    ) -> Option<Result<materials::Composition<'_>, materials::ComposeError>> {
        let appearance = self.catalogue.item(record)?.appearance()?;
        Some(self.resolve_material(appearance))
    }

    /// Resolves the derived issues of one panel against the session catalogue.
    pub fn panel_diagnostics(&self, panel_id: Id) -> Vec<PanelDiagnostic> {
        diagnose_panel(&self.project, &self.catalogue, panel_id)
    }

    /// Every catalogue record whose render material the session's library does not carry.
    ///
    /// The session is the one value that holds both halves (`§7`, ADR 0244): the record still
    /// resolves and keeps its numbers, and only the picture it names is gone. Read-only, so a card
    /// can ask on every rebuild.
    pub fn record_material_gaps(&self) -> Vec<RecordMaterialGap> {
        record_material_gaps(&self.catalogue, &self.materials)
    }

    /// Answers one question about the scene, reading it and writing nothing.
    ///
    /// The questions are the read model of [`Query`] and every answer reuses the derivation
    /// that already owns it, so a headless caller, the assistant and the window cannot disagree
    /// about what the document holds. A question never enters the history and never moves the
    /// revision: [`Session::can_undo`] and `project().revision()` are the same after it as before.
    pub fn read(&self, query: Query) -> Result<Value, QueryError> {
        read::answer(self, query)
    }

    /// Whether an earlier document state can be restored.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether an undone command can be reapplied.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Whether the document differs from the last saved content.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Marks the current content as saved.
    pub fn mark_saved(&mut self) {
        self.saved_project = self.project.clone();
        self.dirty = false;
    }

    /// Opens an edit scope: every command dispatched inside it shares one undo entry.
    ///
    /// A new scope replaces the one that was open, so a field that begins an edit never inherits the
    /// history of another. The scope closes on [`Session::end_edit`], on any plain dispatch and on
    /// undo or redo.
    pub fn begin_edit(&mut self) -> EditScope {
        let scope = self.edit_scope();
        self.edit = Some(OpenEdit { scope, snapshot_pushed: false });
        scope
    }

    /// A fresh scope token, for a caller that dispatches later through [`Session::dispatch_in`].
    ///
    /// The token alone groups nothing: the history starts at the first dispatch that carries it, so
    /// a card can mint one before it borrows the document and only use it if the user edits.
    pub fn edit_scope(&mut self) -> EditScope {
        EditScope { token: self.mint_scope(), planned: false }
    }

    /// A fresh token for an edit whose every step is decided before the first one runs.
    ///
    /// This is the scope of a plan rather than of a hand: an import that has already read the file
    /// and written down what it will create, or a batch that is all or nothing. Its commands run on
    /// the document itself instead of a copy each — the work a guarded scope pays per command is
    /// paid here once, for the whole edit — and, because a plan that refuses a step is a plan that
    /// was wrong, the first refusal ends the edit and takes the document back to where it started
    /// ([`Session::cancel_edit`]). A caller that cannot name every step in advance must not use it.
    pub fn planned_edit_scope(&mut self) -> EditScope {
        EditScope { token: self.mint_scope(), planned: true }
    }

    /// The next scope number, so no two scopes of one session are ever equal.
    fn mint_scope(&mut self) -> u64 {
        self.next_scope = self.next_scope.wrapping_add(1);
        self.next_scope
    }

    /// Closes the open edit scope, keeping its single undo entry.
    pub fn end_edit(&mut self) {
        self.edit = None;
    }

    /// Drops the open edit scope and restores the document it started from.
    ///
    /// This is what Escape during a drag means: the edit never happened, so it leaves no undo entry
    /// and no redo entry either. Returns whether anything was restored; a scope that dispatched
    /// nothing, or one that is not open, has nothing to undo.
    pub fn cancel_edit(&mut self, scope: EditScope) -> bool {
        let Some(open) = self.edit else {
            return false;
        };
        if open.scope != scope {
            return false;
        }
        self.edit = None;
        if !open.snapshot_pushed {
            return false;
        }
        let Some(snapshot) = self.undo.pop() else {
            return false;
        };
        if self.project.restore_from(&snapshot).is_err() {
            self.undo.push(snapshot);
            return false;
        }
        self.redo.clear();
        self.dirty = !self.project.same_content(&self.saved_project);
        self.retain_active_product();
        true
    }

    /// Dispatches a command by id with JSON parameters.
    ///
    /// The command runs on a copy of the document. A successful command becomes one undo entry;
    /// a failed command leaves the current document untouched. A dispatch outside an edit scope
    /// closes the scope, so it is never merged into another field's edit.
    pub fn dispatch(&mut self, id: &str, params: &Value) -> Result<CommandOutcome, CommandError> {
        let (outcome, previous) = self.run(id, params)?;
        self.edit = None;
        self.record(previous);
        self.retain_active_product();
        Ok(outcome)
    }

    /// Dispatches a command as part of one edit, so the whole edit is one undo entry.
    ///
    /// The first dispatch in `scope` pushes the snapshot taken before it; the next ones replace the
    /// document without touching the history. A scope that is no longer open — because the edit
    /// ended, another field began one, or undo ran — starts a fresh entry instead of merging into
    /// history it does not own.
    pub fn dispatch_in(&mut self, scope: EditScope, id: &str, params: &Value) -> Result<CommandOutcome, CommandError> {
        if scope.planned {
            return self.dispatch_planned(scope, id, params);
        }
        let (outcome, previous) = self.run(id, params)?;
        self.retain_active_product();
        match self.edit {
            Some(open) if open.scope == scope && open.snapshot_pushed && !self.undo.is_empty() => {
                // The entry already holds the state before the edit; `previous` is a step inside it.
            }
            _ => {
                self.record(previous);
                self.edit = Some(OpenEdit { scope, snapshot_pushed: true });
            }
        }
        Ok(outcome)
    }

    /// Dispatches one step of a planned edit: no copy per command, and a refusal takes the whole
    /// edit back.
    ///
    /// The edit's one copy is taken at its first step and is the entry `undo` restores, so the work
    /// a guarded scope pays for every command is paid here once. A step may still refuse — a plan
    /// written from a file the document cannot hold in full — and then the edit ends: the step may
    /// have written half of its own work before it refused, so the steps before it cannot stand
    /// either, and the document goes back to where the edit found it.
    fn dispatch_planned(&mut self, scope: EditScope, id: &str, params: &Value) -> Result<CommandOutcome, CommandError> {
        let fresh =
            !matches!(&self.edit, Some(open) if open.scope == scope && open.snapshot_pushed && !self.undo.is_empty());
        if fresh {
            let before = self.project.clone();
            self.undo.push(before);
            self.redo.clear();
            self.edit = Some(OpenEdit { scope, snapshot_pushed: true });
        }
        match self.run_in_place(id, params) {
            Ok(outcome) => {
                if fresh {
                    self.dirty = !self.project.same_content(&self.saved_project);
                }
                self.retain_active_product();
                Ok(outcome)
            }
            Err(error) => {
                self.cancel_edit(scope);
                Err(error)
            }
        }
    }

    /// Runs one command on the document itself, with no copy taken before it.
    ///
    /// Only a planned edit may do this: a command that refuses can leave the document half written,
    /// so the caller must be ready to take the whole edit back. It is [`Session::run`] with the copy
    /// left out and nothing else changed — the same registry, the same dependencies, the same
    /// resolve and the same follow-the-product rule — so no command can tell the two apart.
    fn run_in_place(&mut self, id: &str, params: &Value) -> Result<CommandOutcome, CommandError> {
        let spec = CommandRegistry::new().get(id).ok_or_else(|| CommandError::UnknownCommand { id: id.to_owned() })?;
        // A command that declared it reads the instances finds the answer fresh from any door; the
        // others are handed none, because the resolve walks the whole document and a command that
        // never looks at it must not pay for it (K18, `docs/performance.md` §1.1).
        let reads_instances = spec.reads_instances();
        if reads_instances {
            self.resolve_instances();
        }
        let Session {
            project,
            catalogue,
            interior,
            prototypes,
            skill_cards,
            instances,
            contact,
            shapes,
            mesh_boolean,
            profile,
            ..
        } = self;
        let deps = crate::commands::Deps {
            catalogue,
            interior,
            prototypes,
            skill_cards,
            instances: reads_instances.then(|| instances.answer()),
            contact: &**contact,
            shapes: &**shapes,
            mesh_boolean: &**mesh_boolean,
            profile,
            panel_defaults: &self.panel_defaults,
            materials: &self.materials,
        };
        let outcome = spec.run(project, &deps, params)?;
        project.sync_arrays()?;
        self.follow_created_product(&outcome);
        Ok(outcome)
    }

    /// Runs a batch of commands as one operation and reports what it created, changed and removed.
    ///
    /// The steps run in order inside one edit scope, so a batch that lands is one undo entry
    /// (ADR 0183). They run on a copy of the document, and the copy is installed only when the batch
    /// may land, which is what keeps the promises of ADR 0198 honest: an all-or-nothing batch that
    /// refuses leaves the document — revision, history, saved marker — exactly as it was, and a
    /// `dry_run` answers with the same report while writing nothing at all.
    ///
    /// A batch that is not atomic installs the steps that ran before a refusal and reports
    /// [`BatchEffect::PartlyLanded`], instead of claiming the whole list applied. A `dry_run` wins
    /// over both: nothing is installed, so [`BatchReport::effect`] says `Planned` and the report is
    /// what would have landed.
    pub fn batch(&mut self, steps: &[BatchStep], options: BatchOptions) -> BatchReport {
        self.batch_in_scope(None, steps, options)
    }

    /// Runs a batch as part of an open edit, so the whole edit is one undo entry.
    ///
    /// This is what a chat turn needs (ADR 0187): several answers of one message land inside one
    /// scope, so `undo` takes the whole message back in one step. The scope is a token minted by
    /// [`Session::edit_scope`]; a scope that is not the open one starts a fresh entry instead of
    /// merging into history it does not own, exactly as [`Session::dispatch_in`] does.
    pub fn batch_in(&mut self, scope: EditScope, steps: &[BatchStep], options: BatchOptions) -> BatchReport {
        self.batch_in_scope(Some(scope), steps, options)
    }

    /// The one batch path, with the scope it may merge into, or `None` for its own entry.
    fn batch_in_scope(&mut self, scope: Option<EditScope>, steps: &[BatchStep], options: BatchOptions) -> BatchReport {
        let mut trial = self.trial();
        let reports = batch::run(&mut trial, steps);
        let refused = reports.iter().any(|step| step.refusal().is_some());
        let applied_any = reports.iter().any(|step| step.refusal().is_none());
        let effect = if options.is_dry_run() {
            BatchEffect::Planned
        } else if !refused {
            BatchEffect::Landed
        } else if applied_any && !options.is_atomic() {
            BatchEffect::PartlyLanded
        } else {
            BatchEffect::RolledBack
        };
        // The document the batch started from is still this session's: the trial is the only one
        // that ran, so the diff needs no copy of the state before the batch.
        let report = BatchReport::new(effect, reports, &self.project, trial.project());
        if report.landed() && report.content_changed() {
            // A step that made a piece left it open on the copy, exactly as one dispatch does
            // (X112); the report carries the document, so the session takes the view state back
            // from the trial along with it.
            let open_product = trial.active_product;
            let before = self.project.revision();
            let entries = self.land(trial.project, scope);
            // The copy advanced the revision once per step, and the document moves one number: a
            // batch is one operation, and the count of operations is what a cache and the answer
            // read (X128).
            self.project.settle_revision(before);
            self.active_product = open_product;
            self.retain_active_product();
            return report.with_entries(entries);
        }
        report
    }

    /// Runs a batch an agent asked for, in the mode the person left the session in (ADR 0190).
    ///
    /// It is the one dispatcher of the agent doors: the tool server, the attached channel and a
    /// chat turn all come through here, so a session in [`AgentMode::Plan`] answers every one of
    /// them with the dry run and nothing else can be made to write. In [`AgentMode::Build`] the
    /// request's own options stand, `atomic` and `dry_run` included.
    ///
    /// The person's own dispatch is deliberately not this call: a switch that silenced the
    /// person's own field would be a mode over the whole editor, and ADR 0190 makes it a switch
    /// over the agent.
    pub fn agent_batch(&mut self, steps: &[BatchStep], options: BatchOptions) -> BatchReport {
        self.agent_batch_in_scope(None, steps, options)
    }

    /// The same for a turn that lands several answers as one undo entry.
    ///
    /// A chat message is one entry (ADR 0187), so the shell mints one scope per turn and hands every
    /// batch of that turn to this call: the first one pushes the state before the message and the
    /// rest replace the document inside the same entry.
    pub fn agent_batch_in(&mut self, scope: EditScope, steps: &[BatchStep], options: BatchOptions) -> BatchReport {
        self.agent_batch_in_scope(Some(scope), steps, options)
    }

    /// Creates a row's boards as one batch: one undo entry, one revision and one report.
    ///
    /// The evenly fill repeats one board along the part's own thickness axis (U125), so the gesture
    /// is N commands that belong together: the steps are `panel.create`, the copy installs once, and
    /// undo takes the whole row back in one step exactly as it takes a recipe (J4, X128, ADR 0234).
    /// The boards are gone through in order, each named after the word with the next number no
    /// sibling carries (X63), and each placed one pitch further along `axis` than the one before, so
    /// the history holds the shapes the ghosts drew (N10).
    ///
    /// The all-or-nothing option is what a refused board costs: a row half in the tree belongs to no
    /// maker, and a refusal leaves the document — revision, history and saved marker — as it was.
    pub fn fill_row(&mut self, row: FillRowCreate) -> Result<BatchReport, String> {
        let FillRowCreate {
            product,
            name,
            material,
            nominal_size,
            outline,
            bevels,
            trims,
            class,
            kind,
            placement,
            axis,
            pitch,
            count,
        } = row;
        if axis >= 3 || !pitch.is_finite() || !placement.translation().is_finite() {
            return Err("The row cannot be repeated along that axis.".to_owned());
        }
        let count = count.clamp(1, MAX_FILL_ROW);
        let names = row_names(self.project(), product, &name, count)?;
        let mut steps = Vec::with_capacity(count);
        for (index, board) in names.into_iter().enumerate() {
            let mut translation = placement.translation();
            translation[axis] += pitch * index as f64;
            if !translation.is_finite() {
                return Err("The row runs past the numbers a placement can hold.".to_owned());
            }
            let placement = Placement::new(translation, placement.rotation())
                .map_err(|error| format!("The row's boards cannot be placed: {error}"))?;
            let create = PanelCreate {
                parent: product,
                name: board,
                nominal_size,
                material,
                kind,
                placement,
                class,
                outline: outline.clone(),
                bevels: bevels.clone(),
                trims,
                bend: None,
                edge_band: None,
                finish: None,
            };
            steps.push(BatchStep::new(PANEL_CREATE_ID, encoded(&create)?));
        }
        Ok(self.batch(&steps, BatchOptions::ALL_OR_NOTHING))
    }

    /// The agent's one batch path, in the person's mode and possibly inside an edit scope.
    fn agent_batch_in_scope(
        &mut self,
        scope: Option<EditScope>,
        steps: &[BatchStep],
        options: BatchOptions,
    ) -> BatchReport {
        let options = match self.agent {
            AgentMode::Build => options,
            AgentMode::Plan => options.dry_run(true),
        };
        self.batch_in_scope(scope, steps, options)
    }

    /// A copy of this session for a batch to run in before anything lands.
    ///
    /// It shares the catalogue and the contact adapter (both are `Arc`s) and starts from the same
    /// document, saved marker and open product, with an empty history: a batch measures exactly what
    /// the window measures, and its own history is thrown away with the copy. The copy costs the
    /// document twice — once as content and once as the saved marker the session keeps beside it —
    /// which a turn of many commands pays once.
    fn trial(&self) -> Self {
        Self {
            project: self.project.clone(),
            saved_project: self.saved_project.clone(),
            undo: Vec::new(),
            redo: Vec::new(),
            dirty: self.dirty,
            catalogue: Arc::clone(&self.catalogue),
            directory_version: self.directory_version,
            interior: Arc::clone(&self.interior),
            interior_version: self.interior_version,
            prototypes: Arc::clone(&self.prototypes),
            skill_cards: Arc::clone(&self.skill_cards),
            materials: Arc::clone(&self.materials),
            materials_version: self.materials_version,
            edit: None,
            next_scope: self.next_scope,
            profile: WorkshopProfile::default(),
            panel_defaults: self.panel_defaults,
            preview: Preview::new(),
            instances: InstanceResolve::with_source(self.instances.source_shared()),
            contact: Arc::clone(&self.contact),
            shapes: Arc::clone(&self.shapes),
            mesh_boolean: Arc::clone(&self.mesh_boolean),
            active_product: self.active_product,
            agent: self.agent,
        }
    }

    /// Installs a batch's document as one undo entry.
    ///
    /// Installing is the batch's only write: the state the batch started from becomes the entry
    /// `undo` restores, the redo branch the batch invalidates is dropped, the saved marker decides
    /// whether the document is dirty, and a product the batch deleted stops being the open one.
    ///
    /// A batch is its own entry, so it closes an edit scope that happened to be open, the way a plain
    /// dispatch does: a drag that lands afterwards must not merge into the entry this batch pushed,
    /// or one undo would take the person's drag and somebody else's batch back together. A batch that
    /// was handed a scope which is already open and holds the state before the turn merges into it
    /// instead, which is how one message stays one entry (ADR 0187).
    /// Installs a document the operation built, as one entry of the history.
    ///
    /// Returns the entries the history gained: one when this is the operation's own entry, none
    /// when it merged into an open edit that already holds the state before it.
    fn land(&mut self, project: Project, scope: Option<EditScope>) -> usize {
        let merged = matches!(
            (scope, self.edit),
            (Some(scope), Some(open)) if open.scope == scope && open.snapshot_pushed && !self.undo.is_empty()
        );
        let previous = std::mem::replace(&mut self.project, project);
        if !merged {
            // The entry holds the state before this batch; a scope that was handed in stays open so
            // the next batch of the same turn merges into it.
            self.edit = scope.map(|scope| OpenEdit { scope, snapshot_pushed: true });
            self.undo.push(previous);
            self.redo.clear();
        }
        self.dirty = !self.project.same_content(&self.saved_project);
        self.retain_active_product();
        usize::from(!merged)
    }

    /// Runs one command on a copy of the document and installs the result.
    ///
    /// Returns the command's outcome and the document as it was before it, which is what the history
    /// keeps; a failed command leaves the current document untouched. The command's own `run` is the
    /// only gate: whether a piece is open is the interface's question, asked by the surfaces that
    /// offer the command, so a caller that names a product may write in it (ADR 0226). A command
    /// that creates a product leaves it open, because making a frame is one act with opening it
    /// (ADR 0100, X112).
    fn run(&mut self, id: &str, params: &Value) -> Result<(CommandOutcome, Project), CommandError> {
        let spec = CommandRegistry::new().get(id).ok_or_else(|| CommandError::UnknownCommand { id: id.to_owned() })?;
        // What the instances resolved to is resolved for the commands that declared they read it and
        // for no others: the walk visits the whole document, and a command that never looks at the
        // answer must not pay for it (K18, `docs/performance.md` §1.1).
        let reads_instances = spec.reads_instances();
        if reads_instances {
            self.resolve_instances();
        }
        let mut working = self.project.clone();
        let deps = crate::commands::Deps {
            catalogue: &self.catalogue,
            interior: &self.interior,
            prototypes: &self.prototypes,
            skill_cards: &self.skill_cards,
            instances: reads_instances.then(|| self.instances.answer()),
            contact: &*self.contact,
            shapes: &*self.shapes,
            mesh_boolean: &*self.mesh_boolean,
            profile: &self.profile,
            panel_defaults: &self.panel_defaults,
            materials: &self.materials,
        };
        let outcome = spec.run(&mut working, &deps, params)?;
        working.sync_arrays()?;
        let previous = std::mem::replace(&mut self.project, working);
        self.follow_created_product(&outcome);
        let changed = changed_geometry_ids(&previous, &self.project, &outcome);
        let warnings = if changed.is_empty() {
            Vec::new()
        } else {
            if !reads_instances {
                self.resolve_instances();
            }
            crate::interference::command_warnings(
                &self.project,
                &self.catalogue,
                Some(self.instances.answer()),
                &*self.contact,
                &*self.shapes,
                &changed,
            )
        };
        Ok((outcome.with_warnings(warnings), previous))
    }

    /// Points the session at the product a command just created, in the same act (ADR 0100).
    ///
    /// A frame is created, opened and drawn as one step (ADR 0100), and a door that is not the
    /// window has no second act to take: a caller that made a piece over the command line or the
    /// tool surface could not open it, so the first part after it was refused although the answer
    /// held everything it needed (X112). The document is asked whether the node the command made is
    /// a product rather than a list of the commands that create one, so a creation path that
    /// arrives later follows the same rule.
    fn follow_created_product(&mut self, outcome: &CommandOutcome) {
        let Some(id) = outcome.created_id() else {
            return;
        };
        if self.project.container(id).is_some_and(|container| container.is_product()) {
            self.active_product = Some(id);
        }
    }

    /// Pushes the state before a command and drops the redo branch it invalidates.
    fn record(&mut self, previous: Project) {
        self.undo.push(previous);
        self.redo.clear();
        self.dirty = !self.project.same_content(&self.saved_project);
    }

    /// Restores the content from before the last command and advances the revision.
    pub fn undo(&mut self) -> Result<(), CommandError> {
        self.edit = None;
        let snapshot = self.undo.pop().ok_or(CommandError::NothingToUndo)?;
        let current = self.project.clone();
        if let Err(error) = self.project.restore_from(&snapshot) {
            self.undo.push(snapshot);
            return Err(CommandError::Model(error));
        }
        self.redo.push(current);
        self.dirty = !self.project.same_content(&self.saved_project);
        self.retain_active_product();
        Ok(())
    }

    /// Reapplies the last undone command and advances the revision.
    pub fn redo(&mut self) -> Result<(), CommandError> {
        self.edit = None;
        let snapshot = self.redo.pop().ok_or(CommandError::NothingToRedo)?;
        let current = self.project.clone();
        if let Err(error) = self.project.restore_from(&snapshot) {
            self.redo.push(snapshot);
            return Err(CommandError::Model(error));
        }
        self.undo.push(current);
        self.dirty = !self.project.same_content(&self.saved_project);
        self.retain_active_product();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::batch::{BatchEffect, BatchOptions, BatchStep};
    use model::{
        Appearance, ClassCode, Constructive, Contour, ContourSegmentId, CornerFeatureKind, Cutout, CutoutDepth,
        CutoutShape, DecorMapping, EdgeId, Envelope, FaceSide, FrameAnchor, Geometry, GeometryKind, Id, Level,
        MachiningAnchor, MachiningParams, MaterialRef, Mesh, PanelContourError, PanelNominalSize, PanelOutline, Path,
        PivotLocal, Placement, ProjectError, PropertyValue, RectCorner, RectEdge, Revision, SYSTEM_CLASS,
        SegmentSource, StructuralKind, Turns, VertexId,
    };
    use testkit::{
        sample_band_thickness, sample_band_width, sample_blind_depth, sample_catalog, sample_cutout_rect,
        sample_edge_cutout_rect, sample_edge_material_id, sample_material_id, sample_narrow_panel_nominal_size,
        sample_notch_cutout_rect, sample_outside_cutout_rect, sample_overlapping_cutout_rect,
        sample_panel_nominal_size, sample_panel_thickness, sample_product_project, sample_project,
        sample_resized_panel_nominal_size, sample_thin_panel_thickness, sample_wide_band_thickness,
    };
    use units::{Degrees, Length};

    use crate::class_rules::{ClassRefusal, Dimension};
    use crate::node_cmds::{
        AssemblyCreate, NODE_CUTAWAY_SET_ID, NODE_DELETE_MANY_ID, NODE_MATERIAL_SET_MANY_ID, NODE_NAME_AUTO_ID,
        NodeComponentConvertToGroup, NodeCutawaySet, NodeDecorDirectionSet, NodeDecorSet, NodeDelete, NodeDeleteMany,
        NodeDuplicate, NodeGroup, NodeMaterialSet, NodeMaterialSetMany, NodeNameAuto, NodeOriginRebase,
        NodePivotCenter, NodePivotSet, NodePlacement, NodePlacementSet, NodePlacementSetMany, NodePlacementWorldZero,
        NodeProperty, NodePropertyClear, NodePropertySet, NodePropertySetMany, NodeRename, NodeSelector, NodeUngroup,
        SelectorBox,
    };
    use crate::panel_cmds::{
        EdgeRule, PanelBendClear, PanelBendSet, PanelBowClear, PanelBowSet, PanelContourCreate,
        PanelCornerBandingClear, PanelCornerBandingSet, PanelCornerClear, PanelCornerSet, PanelCreate,
        PanelEdgeBandingClear, PanelEdgeBandingSet, PanelEdgeBandingSetMany, PanelMachiningAdd, PanelMachiningUpdate,
        PanelMaterialSet, PanelOutlineSet, PanelOutlineToContour, PanelRename, PanelResize, PanelRingBandingClear,
        PanelRingBandingSet,
    };

    fn sample_session() -> Session {
        Session::with_directory(sample_project(), sample_catalog())
    }

    /// A session whose catalogue is a park: one 6 mm bit and one 4 mm kerf blade.
    fn park_session() -> Session {
        let millimetres = |value: i64| Length::from_millimetres(value).expect("a length");
        let directory = catalog::Starter::new()
            .router(201, "6 mm straight bit", millimetres(6), millimetres(18))
            .saw(202, "4 mm kerf blade", millimetres(4), millimetres(30))
            .currency(catalog::Currency::new("RUB", 100).ok())
            .catalogue()
            .expect("a park");
        Session::with_directory(sample_project(), directory)
    }

    #[test]
    fn a_cutter_is_a_radius_the_catalogue_answers_and_a_blade_answers_none() {
        let session = park_session();
        let millimetres = |value: i64| Length::from_millimetres(value).expect("a length");
        let bit = ItemId::new(1, 201).expect("a cutter id");
        assert_eq!(session.cutter_radius(bit), Some(millimetres(3)), "a 6 mm bit leaves a 3 mm corner");
        let blade = ItemId::new(1, 202).expect("a blade id");
        assert_eq!(session.cutter_radius(blade), None, "a blade follows no outline");
        let absent = ItemId::new(1, 999).expect("an absent record");
        assert_eq!(session.cutter_radius(absent), None, "a record the park does not carry answers nothing");
    }

    /// The sample scene with one product open, so a furniture command has somewhere to build.
    fn product_session() -> Session {
        let (project, product) = sample_product_project();
        let mut session = Session::with_directory(project, sample_catalog());
        assert!(session.open_product(product), "the fixture product is open");
        session
    }

    fn panel_create(session: &Session, name: &str) -> PanelCreate {
        PanelCreate {
            parent: session.active_product().unwrap_or_else(|| session.project().root().id()),
            name: name.to_owned(),
            nominal_size: sample_panel_nominal_size(),
            material: sample_material_id(),
            kind: model::PanelType::Shelf,
            placement: Placement::IDENTITY,
            class: None,
            outline: None,
            bevels: Vec::new(),
            trims: model::PanelTrims::ZERO,
            bend: None,
            edge_band: None,
            finish: None,
        }
    }

    /// A reference to what the step named `side` made.
    fn side_reference() -> Value {
        serde_json::json!({ "$ref": "side" })
    }

    /// The banding request that bands the bottom edge of some panel: a typed request, because the
    /// only thing a reference changes is the id the `panel` field holds.
    fn banding_request(panel: Value) -> Value {
        let mut request = json_params(&PanelEdgeBandingSet {
            panel: Id::new(1).expect("a placeholder id"),
            edge: RectEdge::Bottom.id(),
            material: sample_edge_material_id(),
            included_in_size: true,
        });
        if let Some(object) = request.as_object_mut() {
            object.insert("panel".to_owned(), panel);
        }
        request
    }

    fn cutout_request(panel: Id, shape: CutoutShape, depth: CutoutDepth, entry: FaceSide) -> PanelMachiningAdd {
        PanelMachiningAdd {
            panel,
            anchor: MachiningAnchor::face(entry),
            params: MachiningParams::Cutout(Cutout::new(shape, depth)),
        }
    }

    /// A session whose open product holds a constructive object with a 700 x 500 rectangular contour.
    fn session_with_contour_source() -> (Session, Id) {
        let (mut project, product) = sample_product_project();
        let width = Length::from_millimetres(700).expect("width");
        let height = Length::from_millimetres(500).expect("height");
        let contour = Contour::from_polygon(vec![
            [Length::ZERO, Length::ZERO],
            [width, Length::ZERO],
            [width, height],
            [Length::ZERO, height],
        ])
        .expect("ring");
        let constructive =
            Constructive::extrude(contour.into(), sample_panel_thickness()).expect("constructive object");
        let source = project
            .add_object(product, "Counter", Placement::IDENTITY, Geometry::Constructive(constructive))
            .expect("contour source");
        let mut session = Session::with_directory(project, sample_catalog());
        assert!(session.open_product(product), "the fixture product is open");
        (session, source)
    }

    fn contour_panel_create(session: &Session, source: Id, name: &str) -> PanelContourCreate {
        PanelContourCreate {
            parent: session.active_product().expect("a product is open"),
            name: name.to_owned(),
            source,
            material: sample_material_id(),
            placement: Placement::IDENTITY,
        }
    }

    /// A session whose root holds a 700 x 500 contour panel built from a constructive contour.
    fn session_with_contour_panel() -> (Session, Id) {
        let (mut session, source) = session_with_contour_source();
        let create = json_params(&contour_panel_create(&session, source, "Top"));
        let panel = session
            .dispatch("panel.contour.create", &create)
            .expect("create contour panel")
            .created_id()
            .expect("the command creates a panel");
        (session, panel)
    }

    fn json_params<T: serde::Serialize>(value: &T) -> Value {
        serde_json::to_value(value).expect("params serialize")
    }

    fn placement(x: f64, y: f64, z: f64) -> Placement {
        serde_json::from_value(serde_json::json!({"translation": [x, y, z], "rotation": [0.0, 0.0, 0.0, 1.0]}))
            .expect("placement")
    }

    #[test]
    fn a_part_is_written_where_its_parameters_name_and_the_interface_asks_for_the_open_product() {
        // The command's parameters decide where a part is written: a caller that names a container
        // writes there, whether or not a piece is open. The open product is the *button's* rule, so
        // the same request is refused by `enabled` and accepted by the dispatch (ADR 0226).
        let mut session = sample_session();
        let root = session.project().root().id();
        let params = json_params(&PanelCreate { parent: root, ..panel_create(&session, "Back") });
        let spec = CommandRegistry::new().get("panel.create").expect("registered");
        assert!(!spec.enabled(&session, &params), "the button waits for an open product");
        let before = session.project().revision();
        let id = session
            .dispatch("panel.create", &params)
            .expect("a caller that names its parent writes")
            .created_id()
            .expect("a panel id");
        assert_eq!(session.project().parent_of(id), Some(root));
        assert!(session.project().revision() > before, "the write is the command's own");
        session.undo().expect("one undo step");
        assert_eq!(session.project().panel(id), None, "one undo takes the whole creation back");

        // A second product is closed while the first is open: its parts wait for the interface, and a
        // caller that names that piece writes in it.
        let (mut project, first) = sample_product_project();
        let root = project.root().id();
        let envelope = Envelope::new(
            Length::from_millimetres(600).expect("width"),
            Length::from_millimetres(560).expect("depth"),
            Length::from_millimetres(720).expect("height"),
        )
        .expect("a valid box");
        let second = project
            .add_product(root, "Other", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
            .expect("a second product");
        let mut session = Session::with_directory(project, sample_catalog());
        assert!(session.open_product(second), "the second product is open");
        let closed = json_params(&PanelCreate { parent: first, ..panel_create(&session, "Back") });
        assert!(!spec.enabled(&session, &closed), "the part of a closed piece is not offered");
        let id = session
            .dispatch("panel.create", &closed)
            .expect("the caller named the piece it is sure about")
            .created_id()
            .expect("a panel id");
        assert_eq!(session.project().product_of(id), Some(first), "the part belongs to the piece it named");

        // The contour panel is a part by the same rule: its button waits, its dispatch does not.
        let (mut session, source) = session_with_contour_source();
        let contour = json_params(&contour_panel_create(&session, source, "Top"));
        session.close_product();
        let contour_spec = CommandRegistry::new().get("panel.contour.create").expect("registered");
        assert!(!contour_spec.enabled(&session, &contour), "no open piece, no offered button");
        assert!(session.dispatch("panel.contour.create", &contour).is_ok(), "a caller names the piece");
    }

    #[test]
    fn the_registry_names_what_a_command_builds_and_gates_nothing_by_the_session() {
        // The level is a description of the node a command makes, printed by a discovery surface. It
        // is no longer a gate: a command writes where its parameters name, and the open product is
        // asked by the surfaces that offer it (ADR 0226).
        let registry = CommandRegistry::new();
        let create = registry.get("panel.create").expect("registered");
        assert_eq!(create.creation_level(), Some(Level::Part));
        assert_eq!(create.creation_word(), Some("part"));
        assert_eq!(registry.get("panel.contour.create").expect("registered").creation_word(), Some("part"));
        assert_eq!(registry.get("node.rename").expect("registered").creation_word(), None);
    }

    #[test]
    fn a_furniture_part_is_born_inside_the_open_product_and_its_groups() {
        let mut session = product_session();
        let product = session.active_product().expect("a product is open");
        let group = session
            .dispatch(
                "assembly.create",
                &json_params(&AssemblyCreate {
                    parent: product,
                    name: "Case".to_owned(),
                    placement: Placement::IDENTITY,
                }),
            )
            .expect("a group inside the product")
            .created_id()
            .expect("a group id");
        let spec = CommandRegistry::new().get("panel.create").expect("registered");
        for parent in [product, group] {
            let params = json_params(&PanelCreate { parent, ..panel_create(&session, "Side") });
            assert!(spec.enabled(&session, &params), "the parent is inside the open product");
            let created =
                session.dispatch("panel.create", &params).expect("create the part").created_id().expect("a panel id");
            assert_eq!(session.project().parent_of(created), Some(parent));
        }
    }

    #[test]
    fn a_classed_panel_lands_in_one_undo_step() {
        // The fill tool names the class whose trait chose the axis pair, and the class is written by
        // the same command: a click is one entry, not a create followed by an assignment.
        let mut session = product_session();
        let mut request = panel_create(&session, "Shelf");
        request.class = Some("10.11".parse::<ClassCode>().expect("a shelf class"));
        let params = json_params(&request);
        let before = session.project().revision();

        let outcome = session.dispatch("panel.create", &params).expect("create the shelf");
        let id = outcome.created_id().expect("an id");
        let shelf = "10.11".parse::<ClassCode>().expect("a shelf class");
        assert_eq!(session.project().class(id), Some(shelf));
        assert!(session.project().revision() > before, "the class is part of the same creation");

        session.undo().expect("one undo step");
        assert_eq!(session.project().panel(id), None, "one undo takes the whole creation back");
    }

    #[test]
    fn a_shaped_panel_is_born_from_its_ring_in_one_undo_step() {
        // A shelf in a splayed niche arrives as a ring: the command creates a contour panel anchored
        // at its own zero corner, with the tool's class, and one undo takes the whole part back.
        let mut session = product_session();
        let product = session.active_product().expect("a product is open");
        let ring = Contour::from_polygon(vec![
            [Length::ZERO, Length::ZERO],
            [Length::from_millimetres(400).expect("a length"), Length::ZERO],
            [Length::from_millimetres(300).expect("a length"), Length::from_millimetres(560).expect("a width")],
            [Length::from_millimetres(100).expect("a length"), Length::from_millimetres(560).expect("a width")],
        ])
        .expect("a trapezoid");
        let size = PanelNominalSize::new(
            Length::from_millimetres(400).expect("a length"),
            Length::from_millimetres(560).expect("a width"),
        )
        .expect("a size");
        let fill = "10.11".parse::<ClassCode>().expect("a shelf class");
        let request = PanelCreate {
            parent: product,
            name: "Shelf".to_owned(),
            nominal_size: size,
            material: sample_material_id(),
            kind: model::PanelType::Shelf,
            placement: Placement::IDENTITY
                .with_translation(millimetres_length(100), Length::ZERO, millimetres_length(350))
                .expect("a placement"),
            class: Some(fill),
            outline: Some(PanelOutline::Contour { contour: ring.clone() }),
            bevels: Vec::new(),
            trims: model::PanelTrims::ZERO,
            bend: None,
            edge_band: None,
            finish: None,
        };
        let params = json_params(&request);
        let before = session.project().revision();

        let id = session.dispatch("panel.create", &params).expect("create the shelf").created_id().expect("an id");
        let panel = session.project().panel(id).expect("a panel");
        assert!(panel.is_contour(), "the shaped shelf stores its ring, not a rectangle");
        assert_eq!(panel.nominal_size(), size, "the ring's bounds are the panel's size");
        assert_eq!(
            panel.placement().translation_lengths(),
            Some([millimetres_length(100), Length::ZERO, millimetres_length(350)]),
            "anchored at its zero corner"
        );
        assert_eq!(panel.outline_contour().map(|stored| stored.bounds_micrometres()), Some(ring.bounds_micrometres()));
        assert_eq!(session.project().class(id), Some(fill), "the tool's class travels with the same command");
        assert!(session.project().revision() > before);

        session.undo().expect("one undo step");
        assert_eq!(session.project().panel(id), None, "one undo takes the whole part back");
    }

    #[test]
    fn a_beveled_panel_is_born_with_its_bevels_in_one_undo_step() {
        // A shaped fill that meets a leaned wall hands its bevel list to the same `panel.create`, so
        // the part is one create and one undo entry rather than a create plus one edit per edge
        // (ADR 0107, ADR 0108).
        use model::{ContourSegmentId, EdgeBevel, EdgeRef};
        use units::Degrees;

        let mut session = product_session();
        let product = session.active_product().expect("a product is open");
        let mm = |value: i64| Length::from_millimetres(value).expect("millimetres");
        let ring = Contour::from_polygon(vec![
            [Length::ZERO, Length::ZERO],
            [mm(400), Length::ZERO],
            [mm(400), mm(560)],
            [Length::ZERO, mm(560)],
        ])
        .expect("a rectangle ring");
        let bevel = EdgeBevel::new(
            EdgeRef::Ring { segment: ContourSegmentId::new(1).expect("an id") },
            Degrees::from_millidegrees(10_000),
        )
        .expect("a bevel");
        let request = PanelCreate {
            parent: product,
            name: "Shelf".to_owned(),
            nominal_size: PanelNominalSize::new(mm(400), mm(560)).expect("a size"),
            material: sample_material_id(),
            kind: model::PanelType::Shelf,
            placement: Placement::IDENTITY,
            class: None,
            outline: Some(PanelOutline::Contour { contour: ring }),
            bevels: vec![bevel],
            trims: model::PanelTrims::ZERO,
            bend: None,
            edge_band: None,
            finish: None,
        };
        let before = session.project().revision();

        let id = session
            .dispatch("panel.create", &json_params(&request))
            .expect("create the bevelled shelf")
            .created_id()
            .expect("an id");
        let panel = session.project().panel(id).expect("a panel");
        assert!(panel.is_contour(), "a beveled part is a contour panel");
        assert_eq!(panel.bevels(), std::slice::from_ref(&bevel), "the bevels travel with the same command");
        assert!(session.project().revision() > before);

        session.undo().expect("one undo step");
        assert_eq!(session.project().panel(id), None, "one undo takes the whole part back");
    }

    #[test]
    fn a_classified_panel_is_born_with_its_corner_cut_in_one_undo_step() {
        // The fill tool's classifier finds that a cut section is still a rectangle with one chamfer:
        // the command creates that standard panel — resize, card and nominal fields included — with
        // the treatment already stored, so the click is one entry rather than a create and an edit.
        let mut session = product_session();
        let product = session.active_product().expect("a product is open");
        let size = PanelNominalSize::new(millimetres_length(600), millimetres_length(400)).expect("a size");
        let feature = model::CornerFeature::new(
            RectCorner::TopRight.id(),
            CornerFeatureKind::Chamfer { incoming: millimetres_length(15), outgoing: millimetres_length(40) },
        )
        .expect("a chamfer");
        let request = PanelCreate {
            parent: product,
            name: "Shelf".to_owned(),
            nominal_size: size,
            material: sample_material_id(),
            kind: model::PanelType::Shelf,
            placement: Placement::IDENTITY,
            class: None,
            outline: Some(PanelOutline::Rect { corner_features: vec![feature], edge_bows: Vec::new() }),
            bevels: Vec::new(),
            trims: model::PanelTrims::ZERO,
            bend: None,
            edge_band: None,
            finish: None,
        };
        let before = session.project().revision();
        let id = session
            .dispatch("panel.create", &json_params(&request))
            .expect("create the chamfered shelf")
            .created_id()
            .expect("an id");
        let panel = session.project().panel(id).expect("a panel");
        assert!(!panel.is_contour(), "a treated rectangle keeps the standard panel");
        assert_eq!(panel.corner_feature(RectCorner::TopRight.id()), Some(feature), "the cut is stored already");
        assert_eq!(panel.nominal_size(), size, "and the nominal size is the rectangle's own");
        assert!(session.project().revision() > before);

        session.undo().expect("one undo step");
        assert_eq!(session.project().panel(id), None, "one undo takes the whole part back");
    }

    #[test]
    fn a_corner_cut_that_consumes_an_edge_is_refused_before_the_document_changes() {
        let mut session = product_session();
        let product = session.active_product().expect("a product is open");
        let size = PanelNominalSize::new(millimetres_length(100), millimetres_length(100)).expect("a size");
        // The bottom edge is 100 long and the two corner cuts take 40 and 60 of it.
        let features = [(RectCorner::BottomLeft, 40, 40), (RectCorner::BottomRight, 60, 20)]
            .into_iter()
            .map(|(corner, incoming, outgoing)| {
                model::CornerFeature::new(
                    corner.id(),
                    CornerFeatureKind::Chamfer {
                        incoming: millimetres_length(incoming),
                        outgoing: millimetres_length(outgoing),
                    },
                )
                .expect("a chamfer")
            })
            .collect::<Vec<_>>();
        let request = PanelCreate {
            parent: product,
            name: "Shelf".to_owned(),
            nominal_size: size,
            material: sample_material_id(),
            kind: model::PanelType::Shelf,
            placement: Placement::IDENTITY,
            class: None,
            outline: Some(PanelOutline::Rect { corner_features: features, edge_bows: Vec::new() }),
            bevels: Vec::new(),
            trims: model::PanelTrims::ZERO,
            bend: None,
            edge_band: None,
            finish: None,
        };
        let before = session.project().revision();
        assert!(session.dispatch("panel.create", &json_params(&request)).is_err(), "the cut leaves no edge");
        assert_eq!(session.project().revision(), before, "the refusal writes nothing");
    }

    /// A whole millimetre as the document's length.
    fn millimetres_length(value: i64) -> Length {
        Length::from_millimetres(value).expect("whole millimetres fit")
    }

    #[test]
    fn dispatch_panel_create_changes_the_document_once() {
        let mut session = product_session();
        let product = session.active_product().expect("a product is open");
        let params = json_params(&panel_create(&session, "Back"));

        let outcome = session.dispatch("panel.create", &params).expect("create panel");

        assert_eq!(outcome.created_id(), Some(Id::new(6).expect("id")));
        assert_eq!(session.project().revision().get(), 2);
        assert_eq!(session.project().root().children().len(), 3);
        assert_eq!(session.project().parent_of(outcome.created_id().expect("id")), Some(product));
        assert_eq!(session.project().container(product).expect("product").children().len(), 1);
        assert!(session.can_undo());
        assert!(!session.can_redo());
        assert!(session.is_dirty());
    }

    #[test]
    fn contour_panel_create_uses_a_scene_contour_and_leaves_rect_panels_alone() {
        let (mut session, source) = session_with_contour_source();
        let before = session.project().revision().get();
        let request = contour_panel_create(&session, source, "Top");
        let params = json_params(&request);
        let registry = CommandRegistry::new();
        assert!(registry.get("panel.contour.create").expect("registered").enabled(&session, &params));

        let outcome = session.dispatch("panel.contour.create", &params).expect("create contour panel");
        let created = outcome.created_id().expect("the command creates a panel");
        let panel = session.project().panel(created).expect("created panel");
        assert!(panel.is_contour());
        assert_eq!(panel.nominal_size(), sample_panel_nominal_size());
        assert!(!session.project().panel(Id::new(2).expect("id")).expect("shelf").is_contour());
        assert_eq!(session.project().revision().get(), before + 1);

        session.undo().expect("undo");
        assert!(session.project().panel(created).is_none(), "one undo removes the contour panel");
        assert_eq!(session.project().revision().get(), before + 2);
    }

    #[test]
    fn contour_panel_create_rejects_a_source_that_is_not_a_contour() {
        let (mut session, source) = session_with_contour_source();
        let before = session.project().revision();
        let registry = CommandRegistry::new();
        let spec = registry.get("panel.contour.create").expect("registered");

        let panel_source = Id::new(2).expect("id");
        let request = contour_panel_create(&session, panel_source, "Top");
        assert!(!spec.enabled(&session, &json_params(&request)));
        let error =
            session.dispatch("panel.contour.create", &json_params(&request)).expect_err("a panel is not a contour");
        assert!(matches!(error, CommandError::Model(ProjectError::NodeNotFound { id }) if id == panel_source));
        assert_eq!(session.project().revision(), before);

        let blank = contour_panel_create(&session, source, "   ");
        assert!(!spec.enabled(&session, &json_params(&blank)));
        assert!(matches!(
            session.dispatch("panel.contour.create", &json_params(&blank)),
            Err(CommandError::InvalidParams { command: "panel.contour.create", .. })
        ));

        let mut unknown_material = contour_panel_create(&session, source, "Top");
        unknown_material.material = model::ItemId::new(1, 9_999).expect("id");
        assert!(!spec.enabled(&session, &json_params(&unknown_material)));
        assert_eq!(session.project().revision(), before);
    }

    #[test]
    fn contour_panel_create_lands_exactly_over_its_source_in_a_turned_container() {
        use model::{EulerAngles, Placement};
        use units::Degrees;

        let mm = |value: i64| Length::from_millimetres(value).expect("millimetres");
        let (mut project, product) = sample_product_project();
        let root = project.root().id();
        let ring = Contour::from_polygon(vec![
            [Length::ZERO, Length::ZERO],
            [mm(700), Length::ZERO],
            [mm(700), mm(500)],
            [Length::ZERO, mm(500)],
        ])
        .expect("ring");
        let body = Constructive::extrude(ring.into(), sample_panel_thickness()).expect("body");
        let source_world = Placement::IDENTITY
            .with_translation(mm(50), mm(20), Length::ZERO)
            .expect("translation")
            .with_rotation_euler(EulerAngles { z: Degrees::from_millidegrees(90_000), ..EulerAngles::default() })
            .expect("rotation");
        let source = project.add_object(root, "Counter", source_world, Geometry::Constructive(body)).expect("source");
        let parent_world = Placement::IDENTITY
            .with_translation(mm(-320), mm(150), mm(700))
            .expect("translation")
            .with_rotation_euler(EulerAngles { z: Degrees::from_millidegrees(40_000), ..EulerAngles::default() })
            .expect("rotation");
        let parent = project.add_component(product, "Frame", parent_world).expect("container");
        let mut session = Session::with_directory(project, sample_catalog());
        assert!(session.open_product(product), "the fixture product is open");

        let create = PanelContourCreate {
            parent,
            name: "Top".to_owned(),
            source,
            material: sample_material_id(),
            placement: Placement::IDENTITY,
        };
        let params = json_params(&create);
        let registry = CommandRegistry::new();
        assert!(registry.get("panel.contour.create").expect("registered").enabled(&session, &params));

        let before = session.project().revision();
        let panel = session
            .dispatch("panel.contour.create", &params)
            .expect("create contour panel")
            .created_id()
            .expect("a panel");
        assert_eq!(session.project().revision(), before.checked_next().expect("revision"));
        assert_eq!(session.project().parent_of(panel), Some(parent));
        assert_eq!(session.project().pivot_local(panel), Some(PivotLocal::ZERO), "the base corner is the pivot");

        let source_world = session.project().world_placement(source).expect("source world");
        let world = session.project().world_placement(panel).expect("panel world");
        assert!(
            (world.translation() - source_world.translation()).length() < 1e-9,
            "the panel's base corner is the source's: {:?} vs {:?}",
            world.translation(),
            source_world.translation()
        );
        assert!(world.rotation().dot(source_world.rotation()).abs() >= 1.0 - 1e-12, "the source's turn is kept");
        assert!(
            !world.same_transform(session.project().panel(panel).expect("panel").placement()),
            "the stored placement is relative to the turned container"
        );

        session.undo().expect("one undo removes the panel");
        assert!(session.project().panel(panel).is_none());
    }

    #[test]
    fn panel_outline_set_edits_a_contour_panel_in_one_undo_step() {
        let (mut session, source) = session_with_contour_source();
        let create = json_params(&contour_panel_create(&session, source, "Top"));
        let created = session
            .dispatch("panel.contour.create", &create)
            .expect("create contour panel")
            .created_id()
            .expect("the command creates a panel");
        let original = session.project().panel(created).expect("panel").outline_contour().expect("ring").clone();
        let segment = original.id_at(1).expect("the right edge");
        let moved = original
            .move_corner(segment, [Length::from_millimetres(800).expect("x"), Length::ZERO])
            .expect("move the top of the right edge");
        let request = PanelOutlineSet { panel: created, contour: moved.clone() };
        let registry = CommandRegistry::new();
        let spec = registry.get("panel.outline.set").expect("registered");
        assert!(spec.enabled(&session, &json_params(&request)));

        let before = session.project().revision();
        session.dispatch("panel.outline.set", &json_params(&request)).expect("set the outline");
        let panel = session.project().panel(created).expect("panel");
        assert_eq!(panel.outline_contour(), Some(&moved));
        assert_eq!(panel.nominal_size().length(), Length::from_millimetres(800).expect("length"));
        assert_eq!(
            session.project().pivot_local(created),
            Some(PivotLocal::ZERO),
            "the outline edit keeps the pivot derived"
        );
        assert_eq!(session.project().revision(), before.checked_next().expect("revision"));

        // The re-anchored panel is a valid document: a save and load keeps it as it is.
        let text = serde_json::to_string(session.project()).expect("serialize the edited project");
        let decoded: model::Project = serde_json::from_str(&text).expect("reload the edited project");
        assert_eq!(decoded.panel(created).expect("reloaded panel").outline_contour(), Some(&moved));
        assert_eq!(decoded.pivot_local(created), Some(PivotLocal::ZERO));

        session.undo().expect("one undo restores the whole edit");
        assert_eq!(session.project().panel(created).expect("panel").outline_contour(), Some(&original));

        let rectangle = Id::new(2).expect("id");
        let refused = PanelOutlineSet { panel: rectangle, contour: moved };
        let stored = session.project().revision();
        assert!(!spec.enabled(&session, &json_params(&refused)));
        assert!(matches!(
            session.dispatch("panel.outline.set", &json_params(&refused)),
            Err(CommandError::Model(ProjectError::PanelNotContour { id })) if id == rectangle
        ));
        assert_eq!(session.project().revision(), stored, "a refused outline changes nothing");
        session.undo().expect("the refused command left no undo entry");
        assert!(session.project().panel(created).is_none(), "undo removes the creation, nothing was recorded between");
        assert!(!session.can_undo());
    }

    #[test]
    fn panel_outline_to_contour_bakes_the_ring_and_one_undo_restores_the_rectangle() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let corner = RectCorner::TopRight.id();
        session
            .dispatch(
                "panel.corner.set",
                &json_params(&PanelCornerSet {
                    panel: panel_id,
                    corner,
                    feature: CornerFeatureKind::Radius { radius: Length::from_millimetres(40).expect("radius") },
                }),
            )
            .expect("set corner");
        session
            .dispatch(
                "panel.edge_banding.set",
                &json_params(&PanelEdgeBandingSet {
                    panel: panel_id,
                    edge: RectEdge::Right.id(),
                    material: sample_edge_material_id(),
                    included_in_size: false,
                }),
            )
            .expect("edge band");
        session
            .dispatch(
                "panel.corner_banding.set",
                &json_params(&PanelCornerBandingSet {
                    panel: panel_id,
                    corner,
                    material: sample_edge_material_id(),
                    included_in_size: false,
                }),
            )
            .expect("corner band");

        let request = PanelOutlineToContour { panel: panel_id };
        let registry = CommandRegistry::new();
        let spec = registry.get("panel.outline.to_contour").expect("registered");
        assert!(spec.enabled(&session, &json_params(&request)));

        let before = session.project().revision();
        let outcome = session.dispatch("panel.outline.to_contour", &json_params(&request)).expect("bake the outline");
        assert_eq!(outcome.created_id(), None);
        assert_eq!(session.project().revision(), before.checked_next().expect("revision"));

        let panel = session.project().panel(panel_id).expect("panel");
        assert!(panel.is_contour());
        assert!(panel.edge_banding().is_empty());
        assert!(panel.corner_banding().is_empty());
        assert!(panel.corner_feature(corner).is_none());
        assert_eq!(panel.ring_banding().len(), 2);
        let ring = panel.outline_contour().expect("ring");
        assert!(panel.ring_banding().iter().all(|band| ring.segment(band.segment()).is_some()));
        assert_eq!(
            panel
                .band_order()
                .iter()
                .filter_map(|source| match source {
                    SegmentSource::Ring(segment) => Some(*segment),
                    _ => None,
                })
                .collect::<Vec<_>>(),
            panel.ring_banding().iter().map(|band| band.segment()).collect::<Vec<_>>(),
            "the baked bands keep their application order"
        );

        // A ring has no rectangle left to bake.
        let stored = session.project().revision();
        assert!(!spec.enabled(&session, &json_params(&request)));
        assert!(matches!(
            session.dispatch("panel.outline.to_contour", &json_params(&request)),
            Err(CommandError::Model(ProjectError::PanelContour(PanelContourError::AlreadyContour)))
        ));
        assert_eq!(session.project().revision(), stored, "a refused bake changes nothing");

        session.undo().expect("undo");
        let panel = session.project().panel(panel_id).expect("panel");
        assert!(!panel.is_contour());
        assert!(panel.corner_feature(corner).is_some());
        assert_eq!(panel.edge_banding().len(), 1);
        assert_eq!(panel.corner_banding().len(), 1);
        assert!(panel.ring_banding().is_empty());
    }

    #[test]
    fn dispatch_panel_rename_changes_the_name_and_history() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let before = session.project().panel(panel_id).expect("panel").name().to_owned();
        let params = json_params(&PanelRename { panel: panel_id, name: "Left side".to_owned() });

        let outcome = session.dispatch("panel.rename", &params).expect("rename panel");
        assert_eq!(outcome.created_id(), None);
        assert_eq!(session.project().revision().get(), 1);
        assert_eq!(session.project().panel(panel_id).expect("panel").name(), "Left side");
        assert!(session.is_dirty());

        session.undo().expect("undo");
        assert_eq!(session.project().panel(panel_id).expect("panel").name(), before);

        session.redo().expect("redo");
        assert_eq!(session.project().panel(panel_id).expect("panel").name(), "Left side");
    }

    #[test]
    fn rename_rejects_blank_names_and_missing_panels_without_mutation() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let before = session.project().panel(panel_id).expect("panel").name().to_owned();
        let registry = CommandRegistry::new();
        let spec = registry.get("panel.rename").expect("registered");

        let blank = PanelRename { panel: panel_id, name: "   ".to_owned() };
        assert!(!spec.enabled(&session, &json_params(&blank)));
        let error = session.dispatch("panel.rename", &json_params(&blank)).expect_err("blank name");
        assert!(matches!(error, CommandError::InvalidParams { command: "panel.rename", .. }));
        assert_eq!(session.project().panel(panel_id).expect("panel").name(), before);

        let missing = PanelRename { panel: Id::new(999).expect("id"), name: "Missing".to_owned() };
        assert!(!spec.enabled(&session, &json_params(&missing)));
        let error = session.dispatch("panel.rename", &json_params(&missing)).expect_err("missing panel");
        assert!(matches!(error, CommandError::Model(ProjectError::PanelNotFound { .. })));
        assert_eq!(session.project().revision(), Revision::ZERO);
    }

    #[test]
    fn panel_rename_params_round_trip_and_reject_unknown_fields() {
        let params = PanelRename { panel: Id::new(2).expect("id"), name: "Top".to_owned() };
        let value = json_params(&params);
        let decoded: PanelRename = serde_json::from_value(value.clone()).expect("round trip");
        assert_eq!(decoded, params);

        let mut object = value.as_object().cloned().expect("object");
        object.insert("extra".to_owned(), Value::Bool(true));
        assert!(serde_json::from_value::<PanelRename>(Value::Object(object)).is_err());
    }

    #[test]
    fn a_new_directory_re_derives_the_panel_and_leaves_the_history_alone() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        for name in ["Side", "Shelf 2"] {
            session
                .dispatch("panel.rename", &json_params(&PanelRename { panel: panel_id, name: name.to_owned() }))
                .expect("rename the panel");
        }
        session
            .dispatch(
                "panel.material.set",
                &json_params(&PanelMaterialSet { panel: panel_id, material: sample_material_id() }),
            )
            .expect("the panel is cut from the fixture board");
        session.mark_saved();
        let stored = session.project().clone();
        let thickness = session.panel_geometry(panel_id).expect("resolved geometry").thickness();
        assert_eq!(thickness, testkit::sample_panel_thickness(), "the fixture board is 18 mm");

        session.set_catalogue(Arc::new(testkit::sample_catalog_with_thickness(
            Length::from_millimetres(25).expect("25 mm"),
        )));

        assert_eq!(
            session.panel_geometry(panel_id).expect("resolved geometry").thickness(),
            Length::from_millimetres(25).expect("25 mm"),
            "a panel's thickness follows the board its document names"
        );
        assert!(session.project().same_content(&stored), "the catalogue writes no field of the document");
        assert!(!session.is_dirty(), "nor does it make a saved scene dirty");
        assert!(session.can_undo(), "a catalogue update takes no undo entry away");
        assert_eq!(session.directory_version(), 1, "the shell is told the frame it holds is stale");

        // The three steps the history held before the swap are still the three it holds after it.
        session.undo().expect("the material is still undoable");
        assert_eq!(session.project().panel(panel_id).expect("panel").name(), "Shelf 2");
        session.undo().expect("and the second rename too");
        assert_eq!(session.project().panel(panel_id).expect("panel").name(), "Side");
        session.undo().expect("and the first one");
        assert_eq!(session.project().panel(panel_id).expect("panel").name(), "Shelf");
        assert!(session.can_redo(), "the redo branch survives the swap as well");
    }

    #[test]
    fn a_new_material_library_moves_its_own_counter_and_no_document_field() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        session
            .dispatch("panel.rename", &json_params(&PanelRename { panel: panel_id, name: "Shelf".to_owned() }))
            .expect("rename the panel");
        session.mark_saved();
        let stored = session.project().clone();
        assert!(session.materials().is_empty(), "a session born without a library names no material");

        let board = materials::Material::of_base(
            materials::MaterialId::new(1).expect("id"),
            "Oak",
            materials::Base::matte([0.62, 0.42, 0.22]).expect("a board"),
        )
        .expect("a record");
        session
            .set_materials(Arc::new(materials::Catalog::from(materials::Library::new([board]).expect("one record"))));

        assert_eq!(session.materials().len(), 1, "the frame is built from the new snapshot");
        assert_eq!(session.materials_version(), 1, "the shell is told the frame it holds is stale");
        assert!(session.project().same_content(&stored), "a library writes no field of the document");
        assert!(!session.is_dirty(), "nor does it make a saved scene dirty");
        assert!(session.can_undo(), "a library update takes no undo entry away");
        assert!(Arc::ptr_eq(&session.materials_shared(), &session.materials_shared()), "one value, not a copy");
    }

    #[test]
    fn a_new_directory_drops_the_preview_measured_against_the_old_rows() {
        let mut session = sample_session();
        let node = Id::new(2).expect("id");
        session.set_preview_geometry(
            node,
            Geometry::mesh(testkit::cube_mesh(Length::from_millimetres(10).expect("10 mm"))),
        );
        assert!(session.drawn_geometry(node).is_some(), "the overlay is what the viewport draws");

        session.set_catalogue(Arc::new(testkit::sample_catalog_with_thickness(
            Length::from_millimetres(25).expect("25 mm"),
        )));

        assert!(session.preview().geometry(node).is_none(), "a preview was measured against rows that are gone");
    }

    #[test]
    fn undo_and_redo_restore_the_document_and_ids() {
        let mut session = product_session();
        let product = session.active_product().expect("a product is open");
        let params = json_params(&panel_create(&session, "Back"));
        session.dispatch("panel.create", &params).expect("create panel");

        session.undo().expect("undo");
        assert_eq!(session.project().revision().get(), 3);
        assert_eq!(session.project().root().children().len(), 3);
        assert_eq!(session.project().container(product).expect("product").children().len(), 0);
        assert_eq!(session.project().next_id().get(), 7);
        assert!(!session.can_undo());
        assert!(session.can_redo());
        assert!(!session.is_dirty());

        session.redo().expect("redo");
        assert_eq!(session.project().revision().get(), 4);
        assert_eq!(session.project().root().children().len(), 3);
        assert_eq!(session.project().container(product).expect("product").children().len(), 1);
        assert_eq!(session.project().next_id().get(), 7);
        assert!(session.can_undo());
        assert!(!session.can_redo());
        assert!(session.is_dirty());
    }

    #[test]
    fn an_edit_scope_makes_a_drag_one_undo_entry() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let before = session.project().panel(panel_id).expect("panel").nominal_size();

        let scope = session.begin_edit();
        for width in [720, 740, 760] {
            let size = model::PanelNominalSize::new(
                Length::from_millimetres(700).expect("length"),
                Length::from_millimetres(width).expect("width"),
            )
            .expect("a size");
            let params = json_params(&PanelResize { panel: panel_id, nominal_size: size });
            session.dispatch_in(scope, "panel.resize", &params).expect("resize inside the edit");
        }
        session.end_edit();

        let after = Length::from_millimetres(760).expect("width");
        assert_eq!(session.project().panel(panel_id).expect("panel").nominal_size().width(), after);
        session.undo().expect("undo the whole edit");
        assert_eq!(session.project().panel(panel_id).expect("panel").nominal_size(), before);
        assert!(!session.can_undo(), "a drag is one undo entry, not one per frame");
    }

    #[test]
    fn a_minted_scope_groups_the_dispatches_that_carry_it() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let before = session.project().panel(panel_id).expect("panel").nominal_size();

        // A card mints a token before it borrows the document; the history starts at the first
        // dispatch that carries it, so no `begin_edit` is needed.
        let scope = session.edit_scope();
        for width in [720, 740] {
            let size = model::PanelNominalSize::new(
                Length::from_millimetres(700).expect("length"),
                Length::from_millimetres(width).expect("width"),
            )
            .expect("a size");
            let params = json_params(&PanelResize { panel: panel_id, nominal_size: size });
            session.dispatch_in(scope, "panel.resize", &params).expect("resize inside the edit");
        }
        session.undo().expect("undo the edit");
        assert_eq!(session.project().panel(panel_id).expect("panel").nominal_size(), before);
        assert!(!session.can_undo());
    }

    #[test]
    fn a_three_step_batch_is_one_undo_entry() {
        let mut session = product_session();
        let product = session.active_product().expect("the fixture product is open");
        let first = json_params(&panel_create(&session, "Side"));
        let second = json_params(&panel_create(&session, "Shelf"));
        let rename = json_params(&NodeRename { node: product, name: "Frame".to_owned() });
        let steps = [
            BatchStep::new("panel.create", first),
            BatchStep::new("panel.create", second),
            BatchStep::new("node.rename", rename),
        ];

        let report = session.batch(&steps, BatchOptions::default());

        assert_eq!(report.effect(), BatchEffect::Landed);
        assert!(report.landed(), "the document holds the batch");
        assert!(report.refusal().is_none());
        assert_eq!(report.steps().len(), 3);
        assert_eq!(report.created().len(), 2, "two panels were created");
        assert_eq!(report.changed(), [product], "the rename changed the product itself, not its parent");
        assert!(report.removed().is_empty());
        assert!(report.content_changed());
        let container = session.project().container(product).expect("the product is still there");
        assert_eq!(container.children().len(), 2, "both panels are in the document");
        assert_eq!(container.name(), "Frame");
        assert!(session.can_undo() && !session.can_redo());

        session.undo().expect("one undo restores the document");
        let container = session.project().container(product).expect("the product is still there");
        assert_eq!(container.children().len(), 0, "one undo removes both panels");
        assert_eq!(container.name(), "Cabinet", "and takes the rename back");
        assert!(!session.can_undo(), "the batch left exactly one entry");
    }

    #[test]
    fn an_evenly_fill_lays_its_boards_as_one_undo_entry() {
        // U125: the row is N commands of one gesture, so the document moves one revision, the answer
        // names one entry, and one undo takes every board back at once.
        let mut session = product_session();
        let product = session.active_product().expect("the fixture product is open");
        let children = session.project().container(product).expect("the product").children().len();
        let before = session.project().revision();
        let row = FillRowCreate {
            product,
            name: "Shelf".to_owned(),
            material: sample_material_id(),
            nominal_size: sample_panel_nominal_size(),
            outline: None,
            bevels: Vec::new(),
            trims: model::PanelTrims::ZERO,
            class: None,
            kind: model::PanelType::Shelf,
            placement: Placement::IDENTITY,
            axis: 2,
            pitch: 120.0,
            count: 4,
        };

        let report = session.fill_row(row).expect("the row is encoded");

        assert_eq!(report.effect(), BatchEffect::Landed);
        assert_eq!(report.created().len(), 4, "four boards landed");
        assert_eq!(session.project().revision().get(), before.get() + 1, "a row is one operation");
        assert_eq!(report.entries(), 1, "and leaves one entry of the history");
        let container = session.project().container(product).expect("the product");
        assert_eq!(container.children().len(), children + 4);
        // Each board is named apart from its neighbours and sits one pitch above the one before.
        let mut heights = Vec::new();
        let mut names = Vec::new();
        for board in report.created() {
            let panel = session.project().panel(*board).expect("the row's boards are panels");
            heights.push(panel.placement().translation().z);
            names.push(panel.name().to_owned());
        }
        heights.sort_by(|left, right| left.total_cmp(right));
        for (index, height) in heights.iter().enumerate() {
            assert!((height - 120.0 * index as f64).abs() < 1.0e-6, "board {index} sits at its pitch: {height}");
        }
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 4, "every board of the row has its own name: {names:?}");

        session.undo().expect("one undo takes the whole row back");
        assert_eq!(session.project().container(product).expect("the product").children().len(), children);
        assert!(!session.can_undo(), "the row left exactly one entry");
    }

    #[test]
    fn an_evenly_fill_refuses_a_row_it_cannot_place() {
        let mut session = product_session();
        let product = session.active_product().expect("the fixture product is open");
        let mut row = FillRowCreate {
            product,
            name: "Shelf".to_owned(),
            material: sample_material_id(),
            nominal_size: sample_panel_nominal_size(),
            outline: None,
            bevels: Vec::new(),
            trims: model::PanelTrims::ZERO,
            class: None,
            kind: model::PanelType::Shelf,
            placement: Placement::IDENTITY,
            axis: 3,
            pitch: 120.0,
            count: 4,
        };
        assert!(session.fill_row(row.clone()).is_err(), "an axis the frame does not have");
        row.axis = 2;
        row.pitch = f64::NAN;
        assert!(session.fill_row(row).is_err(), "a pitch that is not a number");
    }

    #[test]
    fn a_batch_of_thirty_nine_steps_is_one_revision_and_one_entry() {
        // X128: the acceptance run over the channel watched one batch move the revision from 8 to
        // 53, so a caller could not tell one operation from one command. A batch is one operation,
        // so the document moves one number, the answer says one entry, and one undo takes it back.
        let mut session = product_session();
        let product = session.active_product().expect("the fixture product is open");
        let steps: Vec<BatchStep> = (0..39)
            .map(|index| {
                let rename = json_params(&NodeRename { node: product, name: format!("Frame {index}") });
                BatchStep::new("node.rename", rename)
            })
            .collect();
        let before = session.project().revision();

        let report = session.batch(&steps, BatchOptions::default());

        assert_eq!(report.effect(), BatchEffect::Landed);
        assert_eq!(report.steps().len(), 39, "every step ran");
        assert_eq!(session.project().revision().get(), before.get() + 1, "one batch is one operation");
        assert_eq!(report.entries(), 1, "and leaves one entry of the history");
        assert_eq!(session.project().container(product).expect("product").name(), "Frame 38");

        session.undo().expect("one undo takes the whole batch back");
        assert_eq!(session.project().container(product).expect("product").name(), "Cabinet");
        assert!(!session.can_undo(), "the batch left exactly one entry");
    }

    #[test]
    fn a_batch_inside_an_open_edit_claims_no_entry_of_its_own() {
        // A chat turn holds one entry for its whole message (ADR 0187), so the batch inside it says
        // `entries: 0` beside the revision it moved to, and one undo still takes the message back.
        let mut session = product_session();
        let product = session.active_product().expect("the fixture product is open");
        let scope = session.begin_edit();
        let first = json_params(&NodeRename { node: product, name: "Frame".to_owned() });
        session.dispatch_in(scope, "node.rename", &first).expect("the turn's first answer");
        let second = json_params(&NodeRename { node: product, name: "Frame two".to_owned() });

        let report = session.batch_in(scope, &[BatchStep::new("node.rename", second)], BatchOptions::default());

        assert_eq!(report.effect(), BatchEffect::Landed);
        assert_eq!(report.entries(), 0, "the message's open entry already holds the state before it");
        assert_eq!(session.project().container(product).expect("product").name(), "Frame two");

        session.undo().expect("one undo takes the whole message back");
        assert_eq!(session.project().container(product).expect("product").name(), "Cabinet");
    }

    #[test]
    fn a_batch_bands_the_panel_an_earlier_step_made() {
        let mut session = product_session();
        let product = session.active_product().expect("the fixture product is open");
        let create = json_params(&panel_create(&session, "Side"));
        let banding = banding_request(side_reference());
        let steps =
            [BatchStep::new("panel.create", create).named("side"), BatchStep::new("panel.edge_banding.set", banding)];

        let report = session.batch(&steps, BatchOptions::default());

        assert_eq!(report.effect(), BatchEffect::Landed);
        assert!(report.refusal().is_none());
        assert_eq!(report.steps().len(), 2, "both steps ran, so one build is one call");
        let panel = report.created().first().copied().expect("the batch created the panel");
        assert_eq!(report.created(), [panel]);
        assert!(report.changed().is_empty(), "the panel is new, so the report names it created, not changed");
        let stored = session.project().panel(panel).expect("the panel is in the document");
        assert_eq!(stored.edge_banding().len(), 1, "the band landed on the node the name meant");

        // Nothing of the reference reaches the document: a saved scene holds ids and no placeholder.
        let scene = serde_json::to_string(session.project()).expect("the document serializes");
        assert!(!scene.contains(crate::batch::REFERENCE_KEY), "a saved scene holds no reference");

        // One undo takes the whole build back, the band first and the panel with it.
        session.undo().expect("one undo restores the document");
        assert_eq!(session.project().container(product).expect("product").children().len(), 0);
        assert!(!session.can_undo(), "the batch left exactly one entry");
    }

    #[test]
    fn a_reference_the_batch_cannot_resolve_refuses_and_names_the_step() {
        let mut session = product_session();
        let product = session.active_product().expect("the fixture product is open");
        let before = session.project().clone();

        // A step that ran and created no node can be named, and cannot be referred to.
        let rename = json_params(&NodeRename { node: product, name: "Frame".to_owned() });
        let made_nothing = [
            BatchStep::new("node.rename", rename).named("frame"),
            BatchStep::new("panel.edge_banding.set", banding_request(serde_json::json!({ "$ref": "frame" }))),
        ];
        let report = session.batch(&made_nothing, BatchOptions::default());
        assert_eq!(report.effect(), BatchEffect::RolledBack, "the refusal takes the rename back");
        let (number, error) = report.refusal().expect("the second step refused");
        assert_eq!(number, 2);
        assert_eq!(report.steps().len(), 2, "the referring step is the one that refused");
        let sentence = error.to_string();
        assert!(sentence.contains("`frame`"), "the refusal names the name: {sentence}");
        assert!(sentence.contains("step 1"), "and the step that made nothing: {sentence}");
        assert!(session.project().same_content(&before), "a refused batch writes nothing");

        // A name no step gave, and a name a later step would have given: both are refusals here.
        let unknown = [
            BatchStep::new("panel.edge_banding.set", banding_request(serde_json::json!({ "$ref": "ghost" }))),
            BatchStep::new("panel.create", json_params(&panel_create(&session, "Side"))).named("ghost"),
        ];
        let report = session.batch(&unknown, BatchOptions::default());
        let (number, error) = report.refusal().expect("the first step refused");
        assert_eq!(number, 1);
        let sentence = error.to_string();
        assert!(sentence.contains("`ghost`"), "the refusal names the name: {sentence}");
        assert!(sentence.contains("not a name any earlier step"), "and says what a reference needs: {sentence}");
        assert!(session.project().same_content(&before));

        // A name is claimed once, so a second step may not shadow the first.
        let duplicate = [
            BatchStep::new("panel.create", json_params(&panel_create(&session, "Side"))).named("side"),
            BatchStep::new("panel.create", json_params(&panel_create(&session, "Shelf"))).named("side"),
        ];
        let report = session.batch(&duplicate, BatchOptions::default());
        let (number, error) = report.refusal().expect("the second step refused");
        assert_eq!(number, 2);
        let sentence = error.to_string();
        assert!(sentence.contains("step 1 already named `side`"), "a name is claimed once: {sentence}");
        assert!(session.project().same_content(&before));
    }

    #[test]
    fn a_batch_lands_over_an_open_edit_as_its_own_entry() {
        let mut session = product_session();
        let product = session.active_product().expect("the fixture product is open");
        let create = json_params(&panel_create(&session, "Side"));
        let panel = session.dispatch("panel.create", &create).expect("a panel").created_id().expect("an id");

        // A drag is open when the batch arrives: it owns the entry it already pushed.
        let scope = session.begin_edit();
        let resize = json_params(&PanelResize { panel, nominal_size: sample_resized_panel_nominal_size() });
        session.dispatch_in(scope, "panel.resize", &resize).expect("the drag");
        let rename = json_params(&NodeRename { node: product, name: "Frame".to_owned() });
        let report = session.batch(&[BatchStep::new("node.rename", rename)], BatchOptions::default());
        assert_eq!(report.effect(), BatchEffect::Landed);

        session.undo().expect("the first undo takes the batch back alone");
        assert_eq!(session.project().container(product).expect("product").name(), "Cabinet");
        assert_eq!(
            session.project().panel(panel).expect("panel").nominal_size(),
            sample_resized_panel_nominal_size(),
            "the drag is still applied"
        );
        session.undo().expect("the second undo takes the drag back");
        assert_eq!(session.project().panel(panel).expect("panel").nominal_size(), sample_panel_nominal_size());
        session.undo().expect("the third undo takes the panel's creation back");
        assert!(!session.can_undo(), "the creation, the drag and the batch are three entries");
    }

    #[test]
    fn a_refused_step_takes_the_whole_batch_back_and_names_itself() {
        let mut session = product_session();
        let product = session.active_product().expect("the fixture product is open");
        let before = session.project().clone();
        let missing = Id::new(9_999).expect("an id");
        let steps = [
            BatchStep::new("panel.create", json_params(&panel_create(&session, "Side"))),
            BatchStep::new(
                "panel.create",
                json_params(&PanelCreate { parent: missing, ..panel_create(&session, "Ghost") }),
            ),
            BatchStep::new("panel.create", json_params(&panel_create(&session, "Shelf"))),
        ];

        let report = session.batch(&steps, BatchOptions::default());

        assert_eq!(report.effect(), BatchEffect::RolledBack);
        assert!(!report.landed());
        assert_eq!(report.steps().len(), 2, "the third step never ran");
        let (number, error) = report.refusal().expect("the second step refused");
        assert_eq!(number, 2);
        let sentence = error.to_string();
        assert!(sentence.contains("9999"), "the command's own sentence names the node: {sentence}");
        assert_eq!(report.created().len(), 1, "the report says what the batch would have created");
        assert!(session.project().same_content(&before), "the document is exactly as it was");
        assert_eq!(session.project().revision(), before.revision(), "a refused batch moves no revision");
        assert!(!session.can_undo(), "a refused batch leaves no history");
        assert!(!session.is_dirty(), "and leaves the saved marker alone");
        assert_eq!(session.project().container(product).expect("product").children().len(), 0);
    }

    #[test]
    fn a_dry_run_reports_the_batch_and_writes_nothing() {
        let mut session = product_session();
        let product = session.active_product().expect("the fixture product is open");
        let before = session.project().clone();
        let steps: Vec<_> = ["Side", "Shelf", "Divider"]
            .into_iter()
            .map(|name| BatchStep::new("panel.create", json_params(&panel_create(&session, name))))
            .collect();

        let report = session.batch(&steps, BatchOptions::ALL_OR_NOTHING.dry_run(true));

        assert_eq!(report.effect(), BatchEffect::Planned);
        assert!(!report.landed());
        assert!(report.refusal().is_none());
        assert_eq!(report.created().len(), 3, "the report names the three creations");
        assert!(report.content_changed(), "a plan says what would move");
        assert_eq!(session.project().revision(), before.revision(), "a dry run moves no revision");
        assert!(!session.can_undo(), "a dry run records no history");
        assert!(!session.is_dirty());
        assert_eq!(session.project().container(product).expect("product").children().len(), 0);
    }

    #[test]
    fn a_session_in_plan_mode_answers_an_agent_batch_with_the_plan() {
        // ADR 0190: the mode is the person's switch over the agent doors, plan is the dry run the
        // command line already had, and the person's own dispatch is not what it gates.
        let mut session = product_session();
        let product = session.active_product().expect("the fixture product is open");
        let before = session.project().clone();
        let steps = [BatchStep::new("panel.create", json_params(&panel_create(&session, "Side")))];
        session.set_agent_mode(AgentMode::Plan);

        let report = session.agent_batch(&steps, BatchOptions::ALL_OR_NOTHING);

        assert_eq!(report.effect(), BatchEffect::Planned, "a plan says what would land");
        assert!(!report.landed());
        assert_eq!(report.created().len(), 1, "and names the node it would create");
        assert!(session.project().same_content(&before), "and writes nothing");
        assert_eq!(session.project().revision(), before.revision());
        assert!(!session.can_undo(), "a plan is not an undo entry");
        assert_eq!(session.project().container(product).expect("product").children().len(), 0);

        // The person's own command still writes: the switch is the agent's, not the editor's.
        session
            .dispatch("panel.create", &json_params(&panel_create(&session, "Side")))
            .expect("the person's own dispatch is not gated by the agent's mode");
        assert_eq!(session.project().container(product).expect("product").children().len(), 1);

        session.set_agent_mode(AgentMode::Build);
        let report = session.agent_batch(&steps, BatchOptions::ALL_OR_NOTHING);
        assert_eq!(report.effect(), BatchEffect::Landed, "build runs the request's own options");
        assert!(report.landed());
        assert_eq!(session.project().container(product).expect("product").children().len(), 2);
        session.undo().expect("the agent's batch is one entry");
        assert_eq!(session.project().container(product).expect("product").children().len(), 1);
    }

    #[test]
    fn a_batch_that_keeps_what_it_applies_reports_the_part_it_kept() {
        let mut session = product_session();
        let product = session.active_product().expect("the fixture product is open");
        let missing = Id::new(9_999).expect("an id");
        let steps = [
            BatchStep::new("panel.create", json_params(&panel_create(&session, "Side"))),
            BatchStep::new(
                "panel.create",
                json_params(&PanelCreate { parent: missing, ..panel_create(&session, "Ghost") }),
            ),
        ];

        let report = session.batch(&steps, BatchOptions::default().atomic(false));

        assert_eq!(report.effect(), BatchEffect::PartlyLanded);
        assert!(report.landed(), "the step before the refusal stayed");
        assert_eq!(report.refusal().map(|(number, _)| number), Some(2));
        assert_eq!(report.created().len(), 1);
        assert_eq!(session.project().container(product).expect("product").children().len(), 1);
        session.undo().expect("what the batch kept is one undo entry");
        assert_eq!(session.project().container(product).expect("product").children().len(), 0);
        assert!(!session.can_undo());
    }

    #[test]
    fn a_batch_that_removes_a_node_reports_it_removed() {
        let mut session = product_session();
        let product = session.active_product().expect("the fixture product is open");
        let create = json_params(&panel_create(&session, "Side"));
        let panel = session.dispatch("panel.create", &create).expect("a panel").created_id().expect("an id");
        let steps = [BatchStep::new("node.delete", json_params(&NodeDelete { node: panel }))];

        let report = session.batch(&steps, BatchOptions::default());

        assert_eq!(report.effect(), BatchEffect::Landed);
        assert_eq!(report.removed(), [panel], "the panel is gone by its own id");
        assert!(report.created().is_empty());
        assert_eq!(session.project().container(product).expect("product").children().len(), 0);
    }

    #[test]
    fn a_dry_run_that_would_refuse_names_the_step_and_moves_nothing() {
        let mut session = product_session();
        let before = session.project().clone();
        let missing = Id::new(9_999).expect("an id");
        let steps = [
            BatchStep::new("panel.create", json_params(&panel_create(&session, "Side"))),
            BatchStep::new(
                "panel.create",
                json_params(&PanelCreate { parent: missing, ..panel_create(&session, "Ghost") }),
            ),
        ];

        let report = session.batch(&steps, BatchOptions::ALL_OR_NOTHING.dry_run(true));

        assert_eq!(report.effect(), BatchEffect::Planned);
        assert_eq!(report.refusal().map(|(number, _)| number), Some(2));
        assert!(session.project().same_content(&before));
        assert_eq!(session.project().revision(), before.revision());
        assert!(!session.can_undo());
    }

    #[test]
    fn an_empty_batch_leaves_no_entry() {
        let mut session = product_session();

        let report = session.batch(&[], BatchOptions::default());

        assert_eq!(report.effect(), BatchEffect::Landed);
        assert!(report.steps().is_empty());
        assert!(!report.content_changed());
        assert!(!session.can_undo(), "a batch that changed nothing is not a step in the history");
    }

    #[test]
    fn two_edit_scopes_are_two_undo_entries() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");

        let first = session.begin_edit();
        let params = json_params(&PanelResize { panel: panel_id, nominal_size: sample_resized_panel_nominal_size() });
        session.dispatch_in(first, "panel.resize", &params).expect("first edit");
        session.end_edit();

        let second = session.begin_edit();
        let params = json_params(&PanelResize { panel: panel_id, nominal_size: sample_panel_nominal_size() });
        session.dispatch_in(second, "panel.resize", &params).expect("second edit");
        session.end_edit();

        session.undo().expect("undo the second edit");
        assert_eq!(
            session.project().panel(panel_id).expect("panel").nominal_size(),
            sample_resized_panel_nominal_size()
        );
        session.undo().expect("undo the first edit");
        assert_eq!(session.project().panel(panel_id).expect("panel").nominal_size(), sample_panel_nominal_size());
        assert!(!session.can_undo());
    }

    #[test]
    fn a_planned_edit_that_completes_is_one_undo_entry() {
        // A planned edit is the shape of an import (K18): the caller has decided every step, so the
        // document is copied once for the whole edit instead of once per command, and the plan is
        // still one entry of the history.
        let mut session = product_session();
        let scope = session.planned_edit_scope();
        let mut made = Vec::new();
        for name in ["Side", "Shelf", "Divider"] {
            let step = session
                .dispatch_in(scope, "panel.create", &json_params(&panel_create(&session, name)))
                .expect("a planned step");
            made.push(step.created_id().expect("an id"));
        }
        session.end_edit();

        assert!(made.iter().all(|id| session.project().panel(*id).is_some()), "every step landed");
        assert!(session.can_undo(), "the whole plan is one entry");
        assert!(session.is_dirty());
        session.undo().expect("one undo takes the plan back");
        assert!(made.iter().all(|id| session.project().panel(*id).is_none()), "and takes every step back");
        assert!(!session.can_undo(), "there is nothing else to undo");
    }

    #[test]
    fn a_refused_step_ends_a_planned_edit_and_puts_the_document_back() {
        // A step that refuses means the plan was wrong, and a quarter of a kitchen is worse than a
        // sentence (K18): the whole edit goes back, including the steps that had landed, and the
        // history is what it was before the plan started.
        let mut session = product_session();
        let before = session.project().clone();
        let scope = session.planned_edit_scope();
        let side = session
            .dispatch_in(scope, "panel.create", &json_params(&panel_create(&session, "Side")))
            .expect("a planned step")
            .created_id()
            .expect("an id");
        let missing = Id::new(9_999).expect("an id");
        let refused = session.dispatch_in(
            scope,
            "panel.create",
            &json_params(&PanelCreate { parent: missing, ..panel_create(&session, "Ghost") }),
        );

        let sentence = refused.expect_err("a container the document does not hold is refused").to_string();
        assert!(sentence.contains("9999"), "the command's own sentence names the node: {sentence}");
        assert!(session.project().panel(side).is_none(), "the step before the refusal went back too");
        assert!(session.project().same_content(&before), "the document is exactly as it was");
        assert!(!session.can_undo(), "a plan that refused leaves no history");
        assert!(!session.can_redo(), "and nothing to redo");
        assert!(!session.is_dirty(), "and leaves the saved marker alone");
        assert!(!session.cancel_edit(scope), "the edit is closed by the refusal");
    }

    #[test]
    fn a_planned_edit_that_refuses_leaves_an_earlier_entry_alone() {
        // The entry a plan pushes is its own: a refusal takes that one back and not the command the
        // person ran before it.
        let mut session = product_session();
        let first = session
            .dispatch("panel.create", &json_params(&panel_create(&session, "Side")))
            .expect("a plain create")
            .created_id()
            .expect("an id");
        let scope = session.planned_edit_scope();
        session
            .dispatch_in(scope, "panel.create", &json_params(&panel_create(&session, "Shelf")))
            .expect("a planned step");
        let missing = Id::new(9_999).expect("an id");
        assert!(
            session
                .dispatch_in(
                    scope,
                    "panel.create",
                    &json_params(&PanelCreate { parent: missing, ..panel_create(&session, "Ghost") }),
                )
                .is_err()
        );

        assert!(session.project().panel(first).is_some(), "the earlier command still stands");
        session.undo().expect("the earlier entry is the one left");
        assert!(session.project().panel(first).is_none());
        assert!(!session.can_undo());
    }

    #[test]
    fn a_guarded_edit_keeps_the_steps_before_a_refusal() {
        // The other kind of scope is the one a field and a drag open: every command runs on a copy,
        // so a refusal costs its own sentence and the steps before it stand (ADR 0092).
        let mut session = product_session();
        let scope = session.begin_edit();
        let side = session
            .dispatch_in(scope, "panel.create", &json_params(&panel_create(&session, "Side")))
            .expect("a step")
            .created_id()
            .expect("an id");
        let missing = Id::new(9_999).expect("an id");
        assert!(
            session
                .dispatch_in(
                    scope,
                    "panel.create",
                    &json_params(&PanelCreate { parent: missing, ..panel_create(&session, "Ghost") }),
                )
                .is_err()
        );

        assert!(session.project().panel(side).is_some(), "the step before the refusal stands");
        session.end_edit();
        session.undo().expect("the edit is one entry");
        assert!(session.project().panel(side).is_none());
    }

    #[test]
    fn cancelling_an_edit_restores_the_document_and_leaves_no_history() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let before = session.project().panel(panel_id).expect("panel").nominal_size();

        let scope = session.begin_edit();
        let params = json_params(&PanelResize { panel: panel_id, nominal_size: sample_resized_panel_nominal_size() });
        session.dispatch_in(scope, "panel.resize", &params).expect("resize inside the edit");
        assert!(session.cancel_edit(scope), "the edit had something to restore");

        assert_eq!(session.project().panel(panel_id).expect("panel").nominal_size(), before);
        assert!(!session.can_undo(), "a cancelled edit is not undoable");
        assert!(!session.can_redo(), "and it is not redoable either");
        assert!(!session.is_dirty());
        assert!(!session.cancel_edit(scope), "a second cancel has nothing to restore");
    }

    #[test]
    fn an_edit_that_dispatched_nothing_has_nothing_to_cancel() {
        let mut session = sample_session();
        let scope = session.begin_edit();
        assert!(!session.cancel_edit(scope));
        assert!(!session.can_undo());
        let other = session.begin_edit();
        assert!(!session.cancel_edit(scope), "another scope does not own that edit");
        assert!(!session.cancel_edit(other), "an edit that dispatched nothing has nothing to restore");
    }

    #[test]
    fn a_plain_dispatch_closes_the_open_edit() {
        let mut session = product_session();
        let panel_id = Id::new(2).expect("id");
        let scope = session.begin_edit();
        let params = json_params(&PanelResize { panel: panel_id, nominal_size: sample_resized_panel_nominal_size() });
        session.dispatch_in(scope, "panel.resize", &params).expect("inside the edit");

        let params = json_params(&Box::new(panel_create(&session, "Other")));
        session.dispatch("panel.create", &params).expect("a command outside the edit");

        // The scope no longer owns history, so its next dispatch opens a new entry instead of
        // folding into the one it never pushed.
        let params = json_params(&PanelResize { panel: panel_id, nominal_size: sample_panel_nominal_size() });
        session.dispatch_in(scope, "panel.resize", &params).expect("after a plain command");
        session.undo().expect("undo the last edit");
        assert_eq!(
            session.project().panel(panel_id).expect("panel").nominal_size(),
            sample_resized_panel_nominal_size()
        );
        session.undo().expect("undo the plain command");
        assert_eq!(session.project().root().children().len(), 3);
    }

    #[test]
    fn undo_closes_an_open_edit() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let scope = session.begin_edit();
        let params = json_params(&PanelResize { panel: panel_id, nominal_size: sample_resized_panel_nominal_size() });
        session.dispatch_in(scope, "panel.resize", &params).expect("resize inside the edit");
        session.undo().expect("undo during the edit");

        let params = json_params(&PanelResize { panel: panel_id, nominal_size: sample_resized_panel_nominal_size() });
        session.dispatch_in(scope, "panel.resize", &params).expect("a new edit with the old scope");
        session.undo().expect("undo it");
        assert_eq!(session.project().panel(panel_id).expect("panel").nominal_size(), sample_panel_nominal_size());
    }

    #[test]
    fn dispatch_panel_resize_updates_size_and_history() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let before = session.project().panel(panel_id).expect("panel").nominal_size();
        let after = sample_resized_panel_nominal_size();
        let params = json_params(&PanelResize { panel: panel_id, nominal_size: after });

        let outcome = session.dispatch("panel.resize", &params).expect("resize panel");
        assert_eq!(outcome.created_id(), None);
        assert_eq!(session.project().revision().get(), 1);
        assert_eq!(session.project().panel(panel_id).expect("panel").nominal_size(), after);
        assert!(session.is_dirty());

        session.undo().expect("undo");
        assert_eq!(session.project().revision().get(), 2);
        assert_eq!(session.project().panel(panel_id).expect("panel").nominal_size(), before);
        assert!(!session.is_dirty());

        session.redo().expect("redo");
        assert_eq!(session.project().revision().get(), 3);
        assert_eq!(session.project().panel(panel_id).expect("panel").nominal_size(), after);
        assert!(session.is_dirty());
    }

    #[test]
    fn resize_missing_panel_is_reported_without_mutation() {
        let mut session = sample_session();
        let missing = Id::new(999).expect("id");
        let params = json_params(&PanelResize { panel: missing, nominal_size: sample_resized_panel_nominal_size() });

        let error = session.dispatch("panel.resize", &params).expect_err("missing panel");
        assert!(matches!(
            error,
            CommandError::Model(ProjectError::PanelNotFound { id }) if id == missing
        ));
        assert_eq!(session.project().root().children().len(), 2);
        assert_eq!(session.project().revision(), Revision::ZERO);
    }

    #[test]
    fn resize_invalid_size_is_rejected_before_mutation() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let mut params =
            json_params(&PanelResize { panel: panel_id, nominal_size: sample_resized_panel_nominal_size() });
        let size = params
            .as_object_mut()
            .and_then(|object| object.get_mut("nominal_size"))
            .and_then(Value::as_object_mut)
            .expect("nominal_size is an object");
        size.insert("length".to_owned(), Value::from(0));

        let error = session.dispatch("panel.resize", &params).expect_err("invalid size");
        assert!(matches!(error, CommandError::InvalidParams { command: "panel.resize", .. }));
        assert_eq!(session.project().revision(), Revision::ZERO);
    }

    #[test]
    fn dispatch_cutout_create_changes_the_document_once() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let shape = CutoutShape::Rectangle(sample_cutout_rect());
        let params = json_params(&cutout_request(panel_id, shape.clone(), CutoutDepth::Through, FaceSide::A));

        let outcome = session.dispatch("panel.machining.add", &params).expect("create cutout");
        let cutout_id = outcome.created_machining_id().expect("cutout id");
        assert_eq!(cutout_id.get(), 5);
        assert_eq!(session.project().revision().get(), 1);
        assert_eq!(session.project().next_id().get(), 6);
        let machining = session.project().panel(panel_id).expect("panel").machining();
        assert_eq!(machining.len(), 1);
        let record = &machining[0];
        assert_eq!(record.id(), cutout_id);
        assert_eq!(record.anchor().as_face(), Some(FaceSide::A));
        let cutout = record.cutout().expect("a cutout record");
        assert_eq!(cutout.shape(), &shape);
        assert_eq!(cutout.depth(), CutoutDepth::Through);
        assert!(session.is_dirty());

        session.undo().expect("undo");
        assert_eq!(session.project().revision().get(), 2);
        assert!(session.project().panel(panel_id).expect("panel").machining().is_empty());
        assert_eq!(session.project().next_id().get(), 6);
        assert!(!session.is_dirty());

        session.redo().expect("redo");
        assert_eq!(session.project().revision().get(), 3);
        assert_eq!(session.project().panel(panel_id).expect("panel").machining().len(), 1);
        assert!(session.is_dirty());
    }

    fn cutout_ring(x: i64, y: i64, width: i64, height: i64) -> Contour {
        let point =
            |x: i64, y: i64| [Length::from_millimetres(x).expect("mm"), Length::from_millimetres(y).expect("mm")];
        Contour::from_polygon(vec![
            point(x, y),
            point(x + width, y),
            point(x + width, y + height),
            point(x, y + height),
        ])
        .expect("cutout ring")
    }

    #[test]
    fn dispatch_cutout_create_accepts_a_contour_ring() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let shape = CutoutShape::Contour(cutout_ring(100, 100, 100, 50));
        let request = cutout_request(panel_id, shape.clone(), CutoutDepth::Through, FaceSide::A);

        let outcome = session.dispatch("panel.machining.add", &json_params(&request)).expect("create contour cutout");
        let cutout_id = outcome.created_machining_id().expect("cutout id");
        let machining = session.project().panel(panel_id).expect("panel").machining();
        let record = &machining[0];
        assert_eq!(record.id(), cutout_id);
        assert_eq!(record.cutout().expect("a cutout record").shape(), &shape);

        // A through ring that crosses the core edge opens a notch and is accepted; a ring that
        // misses the core entirely is refused before any id is consumed.
        let crossing = cutout_request(
            panel_id,
            CutoutShape::Contour(cutout_ring(-10, 200, 100, 50)),
            CutoutDepth::Through,
            FaceSide::A,
        );
        session.dispatch("panel.machining.add", &json_params(&crossing)).expect("notch cutout");
        assert_eq!(session.project().panel(panel_id).expect("panel").machining().len(), 2);

        let next_id = session.project().next_id();
        let outside = cutout_request(
            panel_id,
            CutoutShape::Contour(cutout_ring(-200, 200, 100, 50)),
            CutoutDepth::Through,
            FaceSide::A,
        );
        let error = session.dispatch("panel.machining.add", &json_params(&outside)).expect_err("ring outside the core");
        assert!(matches!(
            error,
            CommandError::Model(ProjectError::CutoutOutsidePanel { panel }) if panel == panel_id
        ));
        assert_eq!(session.project().next_id(), next_id);
        assert_eq!(session.project().panel(panel_id).expect("panel").machining().len(), 2);
    }

    #[test]
    fn dispatch_blind_cutout_records_entry_and_depth() {
        let mut session = sample_session();
        let panel_id = Id::new(4).expect("id");
        let shape = CutoutShape::Rectangle(sample_cutout_rect());
        let depth = CutoutDepth::Blind { depth: sample_blind_depth() };
        let params = json_params(&cutout_request(panel_id, shape, depth, FaceSide::B));

        session.dispatch("panel.machining.add", &params).expect("create blind cutout");
        let machining = session.project().panel(panel_id).expect("panel").machining();
        let record = &machining[0];
        assert_eq!(record.anchor().as_face(), Some(FaceSide::B));
        assert_eq!(record.cutout().expect("a cutout record").depth(), depth);
    }

    #[test]
    fn cutout_outside_or_invalid_depth_is_reported_without_mutation() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");

        let outside = cutout_request(
            panel_id,
            CutoutShape::Rectangle(sample_outside_cutout_rect()),
            CutoutDepth::Through,
            FaceSide::A,
        );
        let error = session.dispatch("panel.machining.add", &json_params(&outside)).expect_err("outside cutout");
        assert!(matches!(
            error,
            CommandError::Model(ProjectError::CutoutOutsidePanel { panel }) if panel == panel_id
        ));
        assert_eq!(session.project().revision(), Revision::ZERO);
        assert_eq!(session.project().next_id().get(), 5);

        let thickness = sample_panel_thickness();
        let invalid_depth = cutout_request(
            panel_id,
            CutoutShape::Rectangle(sample_cutout_rect()),
            CutoutDepth::Blind { depth: thickness },
            FaceSide::A,
        );
        let error = session.dispatch("panel.machining.add", &json_params(&invalid_depth)).expect_err("invalid depth");
        assert!(matches!(
            error,
            CommandError::Model(ProjectError::CutoutDepthInvalid { panel, depth, thickness: rejected })
                if panel == panel_id && depth == thickness && rejected == thickness
        ));
        assert_eq!(session.project().revision(), Revision::ZERO);
        assert_eq!(session.project().next_id().get(), 5);
    }

    /// A whole-millimetre cutout rectangle in panel-local coordinates.
    fn cutout_rect(x: i64, y: i64, width: i64, height: i64) -> CutoutShape {
        CutoutShape::Rectangle(
            model::PanelRect::new(
                millimetres_length(x),
                millimetres_length(y),
                millimetres_length(width),
                millimetres_length(height),
            )
            .expect("a cutout rectangle"),
        )
    }

    #[test]
    fn a_cutout_that_splits_the_core_is_refused_without_mutation() {
        // A through strip across the whole 500 mm width leaves two boards, which is no longer a
        // panel: the command refuses it before the revision moves or an id is consumed (N30).
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let request = cutout_request(panel_id, cutout_rect(0, 200, 700, 100), CutoutDepth::Through, FaceSide::A);
        let params = json_params(&request);
        let registry = CommandRegistry::new();
        assert!(
            !registry.get("panel.machining.add").expect("registered").enabled(&session, &params),
            "the button that chooses the cutout reads the same check"
        );

        let error = session.dispatch("panel.machining.add", &params).expect_err("a split core");

        assert!(
            matches!(error, CommandError::Model(ProjectError::CutoutSplitsCore { panel }) if panel == panel_id),
            "the refusal is the split, and it names the panel: {error:?}"
        );
        assert!(error.to_string().contains("split the core"), "the sentence names the split: {error}");
        assert_eq!(session.project().revision(), Revision::ZERO, "a refusal moves no revision");
        assert!(!session.can_undo(), "a refusal is no undo entry");
        assert!(session.project().panel(panel_id).expect("panel").machining().is_empty(), "no record lands");
    }

    #[test]
    fn an_update_into_a_splitting_cutout_is_refused_without_mutation() {
        // The same strip is legal while it is blind; turning it through is the split, and the stored
        // record keeps the depth it had because the update validates before it writes.
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let strip = cutout_rect(0, 200, 700, 100);
        let blind =
            cutout_request(panel_id, strip.clone(), CutoutDepth::Blind { depth: sample_blind_depth() }, FaceSide::A);
        let machining = session
            .dispatch("panel.machining.add", &json_params(&blind))
            .expect("a blind strip")
            .created_machining_id()
            .expect("a record");
        let revision = session.project().revision();
        let request = PanelMachiningUpdate {
            panel: panel_id,
            machining,
            anchor: MachiningAnchor::face(FaceSide::A),
            params: MachiningParams::Cutout(Cutout::new(strip, CutoutDepth::Through)),
        };

        let error = session.dispatch("panel.machining.update", &json_params(&request)).expect_err("a split core");

        assert!(
            matches!(error, CommandError::Model(ProjectError::CutoutSplitsCore { panel }) if panel == panel_id),
            "the update is refused by the same rule: {error:?}"
        );
        assert_eq!(session.project().revision(), revision, "the refused edit moves no revision");
        let record = session.project().panel(panel_id).expect("panel").machining_by_id(machining).expect("kept");
        assert_eq!(
            record.cutout().expect("a cutout").depth(),
            CutoutDepth::Blind { depth: sample_blind_depth() },
            "the stored record keeps its depth"
        );
        session.undo().expect("one undo");
        assert!(
            session.project().panel(panel_id).expect("panel").machining().is_empty(),
            "the refused update added no history entry of its own"
        );
    }

    #[test]
    fn a_cutout_that_trims_a_narrow_core_is_accepted() {
        // The material reaches only part of the strip's width: the shaped ring is 220 mm wide, so the
        // through strip crosses its far edge and trims the end instead of splitting the board. A rule
        // that measured the nominal box would refuse this, so the check reads the actual core.
        let mut session = product_session();
        let product = session.active_product().expect("a product is open");
        let mm = millimetres_length;
        let ring = Contour::from_polygon(vec![
            [Length::ZERO, Length::ZERO],
            [mm(700), Length::ZERO],
            [mm(700), mm(220)],
            [Length::ZERO, mm(220)],
        ])
        .expect("a narrow ring");
        let create = PanelCreate {
            parent: product,
            name: "Narrow".to_owned(),
            nominal_size: PanelNominalSize::new(mm(700), mm(220)).expect("a size"),
            material: sample_material_id(),
            kind: model::PanelType::Shelf,
            placement: Placement::IDENTITY,
            class: None,
            outline: Some(PanelOutline::Contour { contour: ring }),
            bevels: Vec::new(),
            trims: model::PanelTrims::ZERO,
            bend: None,
            edge_band: None,
            finish: None,
        };
        let panel_id = session
            .dispatch("panel.create", &json_params(&create))
            .expect("a shaped panel")
            .created_id()
            .expect("an id");
        let request = cutout_request(panel_id, cutout_rect(0, 200, 700, 100), CutoutDepth::Through, FaceSide::A);

        session.dispatch("panel.machining.add", &json_params(&request)).expect("a trim is not a split");

        assert_eq!(session.project().panel(panel_id).expect("panel").machining().len(), 1, "the cutout lands");
    }

    #[test]
    fn a_cutout_that_removes_the_whole_core_is_refused() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let request = cutout_request(panel_id, cutout_rect(0, 0, 700, 500), CutoutDepth::Through, FaceSide::A);

        let error = session.dispatch("panel.machining.add", &json_params(&request)).expect_err("no core left");

        assert!(
            matches!(error, CommandError::Model(ProjectError::CutoutRemovesCore { panel }) if panel == panel_id),
            "removing every piece is its own refusal: {error:?}"
        );
        assert!(error.to_string().contains("remove the whole core"), "the sentence says what is left: {error}");
        assert_eq!(session.project().revision(), Revision::ZERO, "a refusal moves no revision");
        assert!(session.project().panel(panel_id).expect("panel").machining().is_empty(), "no record lands");
    }

    #[test]
    fn blind_overlap_is_reported_without_consuming_an_id() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let first = cutout_request(
            panel_id,
            CutoutShape::Rectangle(sample_cutout_rect()),
            CutoutDepth::Blind { depth: sample_blind_depth() },
            FaceSide::A,
        );
        let first_id = session
            .dispatch("panel.machining.add", &json_params(&first))
            .expect("first cutout")
            .created_machining_id()
            .expect("cutout id");
        assert_eq!(session.project().revision().get(), 1);
        assert_eq!(session.project().next_id().get(), 6);

        let overlapping = cutout_request(
            panel_id,
            CutoutShape::Rectangle(sample_overlapping_cutout_rect()),
            CutoutDepth::Through,
            FaceSide::A,
        );
        let error =
            session.dispatch("panel.machining.add", &json_params(&overlapping)).expect_err("overlapping cutout");
        assert!(matches!(
            error,
            CommandError::Model(ProjectError::CutoutOverlap { panel, other })
                if panel == panel_id && other == first_id
        ));
        assert_eq!(session.project().revision().get(), 1);
        assert_eq!(session.project().next_id().get(), 6);
        assert_eq!(session.project().panel(panel_id).expect("panel").machining().len(), 1);
    }

    #[test]
    fn overlapping_through_cutouts_and_a_notch_are_accepted() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let requests = [
            CutoutShape::Rectangle(sample_cutout_rect()),
            CutoutShape::Rectangle(sample_overlapping_cutout_rect()),
            CutoutShape::Rectangle(sample_notch_cutout_rect()),
        ];
        for shape in requests {
            let request = cutout_request(panel_id, shape, CutoutDepth::Through, FaceSide::A);
            session.dispatch("panel.machining.add", &json_params(&request)).expect("through cutout");
        }
        assert_eq!(session.project().panel(panel_id).expect("panel").machining().len(), 3);
    }

    #[test]
    fn cutout_enabled_checks_panel_and_geometry() {
        let mut session = sample_session();
        let registry = CommandRegistry::new();
        let spec = registry.get("panel.machining.add").expect("panel.machining.add is registered");
        let panel_id = Id::new(2).expect("id");

        let valid =
            cutout_request(panel_id, CutoutShape::Rectangle(sample_cutout_rect()), CutoutDepth::Through, FaceSide::A);
        assert!(spec.enabled(&session, &json_params(&valid)));

        let outside = cutout_request(
            panel_id,
            CutoutShape::Rectangle(sample_outside_cutout_rect()),
            CutoutDepth::Through,
            FaceSide::A,
        );
        assert!(!spec.enabled(&session, &json_params(&outside)));

        let missing = cutout_request(
            Id::new(999).expect("id"),
            CutoutShape::Rectangle(sample_cutout_rect()),
            CutoutDepth::Through,
            FaceSide::A,
        );
        assert!(!spec.enabled(&session, &json_params(&missing)));
        assert!(!spec.enabled(&session, &Value::Null));

        session.dispatch("panel.machining.add", &json_params(&valid)).expect("first cutout");
        let overlapping = cutout_request(
            panel_id,
            CutoutShape::Rectangle(sample_overlapping_cutout_rect()),
            CutoutDepth::Through,
            FaceSide::A,
        );
        assert!(spec.enabled(&session, &json_params(&overlapping)));
    }

    #[test]
    fn dispatch_material_set_changes_the_panel_and_history() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let params = json_params(&PanelMaterialSet { panel: panel_id, material: sample_material_id() });

        let outcome = session.dispatch("panel.material.set", &params).expect("set material");
        assert_eq!(outcome.created_id(), None);
        assert_eq!(session.project().revision().get(), 1);
        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(panel.material(), Some(sample_material_id()));
        assert_eq!(panel.last_known_thickness(), sample_panel_thickness());
        assert!(session.is_dirty());

        session.undo().expect("undo");
        assert_eq!(session.project().revision().get(), 2);
        assert_eq!(session.project().panel(panel_id).expect("panel").material(), None);
        assert!(!session.is_dirty());

        session.redo().expect("redo");
        assert_eq!(session.project().panel(panel_id).expect("panel").material(), Some(sample_material_id()));
        assert!(session.is_dirty());
    }

    #[test]
    fn material_set_accepts_machining_that_no_longer_fits() {
        let catalog = testkit::sample_catalog_with_thickness(sample_thin_panel_thickness());
        let mut session = Session::with_directory(sample_project(), catalog);
        let panel_id = Id::new(4).expect("id");
        let blind = cutout_request(
            panel_id,
            CutoutShape::Rectangle(sample_cutout_rect()),
            CutoutDepth::Blind { depth: sample_blind_depth() },
            FaceSide::A,
        );
        session.dispatch("panel.machining.add", &json_params(&blind)).expect("blind cutout");

        let params = json_params(&PanelMaterialSet { panel: panel_id, material: sample_material_id() });
        session.dispatch("panel.material.set", &params).expect("thinner material is accepted");
        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(panel.last_known_thickness(), sample_thin_panel_thickness());
        assert_eq!(panel.machining().len(), 1, "machining data is preserved");
    }

    #[test]
    fn unknown_materials_are_rejected_without_mutation() {
        let mut session = sample_session();
        let missing = model::ItemId::new(1, 999).expect("id");
        let params = json_params(&PanelMaterialSet { panel: Id::new(2).expect("id"), material: missing });
        let error = session.dispatch("panel.material.set", &params).expect_err("unknown material");
        assert!(matches!(error, CommandError::UnknownMaterial { material } if material == missing));
        assert_eq!(session.project().revision(), Revision::ZERO);

        let registry = CommandRegistry::new();
        let spec = registry.get("panel.material.set").expect("registered");
        assert!(!spec.enabled(&session, &params));

        let mut create = panel_create(&session, "Back");
        create.material = missing;
        assert!(!registry.get("panel.create").expect("registered").enabled(&session, &json_params(&create)));
    }

    #[test]
    fn edge_banding_set_orders_replaces_and_clears() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let bottom = EdgeId::new(1).expect("edge id");
        let right = EdgeId::new(2).expect("edge id");

        let first = PanelEdgeBandingSet {
            panel: panel_id,
            edge: bottom,
            material: sample_edge_material_id(),
            included_in_size: true,
        };
        session.dispatch("panel.edge_banding.set", &json_params(&first)).expect("first banding");
        assert_eq!(session.project().revision().get(), 1);
        let geometry = session.project().panel(panel_id).expect("panel").geometry_with_fallbacks().expect("geometry");
        assert_eq!(geometry.core_y(), sample_band_thickness());
        assert_eq!(
            geometry.core_width(),
            sample_panel_nominal_size().width().checked_sub(sample_band_thickness()).expect("sample core fits")
        );
        assert_eq!(geometry.overall_width(), sample_panel_nominal_size().width());

        let second = PanelEdgeBandingSet {
            panel: panel_id,
            edge: right,
            material: sample_edge_material_id(),
            included_in_size: false,
        };
        session.dispatch("panel.edge_banding.set", &json_params(&second)).expect("second banding");
        let bands = session.project().panel(panel_id).expect("panel").edge_banding();
        assert_eq!(bands.iter().map(|band| band.edge().get()).collect::<Vec<_>>(), vec![1, 2]);

        session.dispatch("panel.edge_banding.set", &json_params(&first)).expect("reapply bottom");
        let bands = session.project().panel(panel_id).expect("panel").edge_banding();
        assert_eq!(bands.iter().map(|band| band.edge().get()).collect::<Vec<_>>(), vec![2, 1]);

        let clear = PanelEdgeBandingClear { panel: panel_id, edge: bottom };
        session.dispatch("panel.edge_banding.clear", &json_params(&clear)).expect("clear bottom");
        let bands = session.project().panel(panel_id).expect("panel").edge_banding();
        assert_eq!(bands.len(), 1);
        assert_eq!(bands[0].edge(), right);

        session.undo().expect("undo clear");
        let bands = session.project().panel(panel_id).expect("panel").edge_banding();
        assert_eq!(bands.iter().map(|band| band.edge().get()).collect::<Vec<_>>(), vec![2, 1]);
    }

    #[test]
    fn edge_banding_set_rejects_a_band_that_empties_the_core() {
        let catalog = testkit::sample_catalog_with_band(sample_wide_band_thickness(), sample_band_width());
        let mut session = Session::with_directory(sample_project(), catalog);
        let params = PanelEdgeBandingSet {
            panel: Id::new(2).expect("id"),
            edge: EdgeId::new(1).expect("edge id"),
            material: sample_edge_material_id(),
            included_in_size: true,
        };
        let registry = CommandRegistry::new();
        let spec = registry.get("panel.edge_banding.set").expect("registered");
        assert!(!spec.enabled(&session, &json_params(&params)));

        let error = session.dispatch("panel.edge_banding.set", &json_params(&params)).expect_err("empty core");
        assert!(matches!(error, CommandError::Model(ProjectError::PanelGeometry(_))));
        assert!(session.project().panel(Id::new(2).expect("id")).expect("panel").edge_banding().is_empty());
        assert_eq!(session.project().revision(), Revision::ZERO);
    }

    #[test]
    fn edge_banding_clear_of_a_missing_edge_is_rejected() {
        let mut session = sample_session();
        let params = PanelEdgeBandingClear { panel: Id::new(2).expect("id"), edge: EdgeId::new(1).expect("edge id") };
        let error = session.dispatch("panel.edge_banding.clear", &json_params(&params)).expect_err("missing band");
        assert!(matches!(
            error,
            CommandError::Model(ProjectError::EdgeBandingNotFound { panel, edge })
                if panel == Id::new(2).expect("id") && edge == EdgeId::new(1).expect("edge id")
        ));
        assert_eq!(session.project().revision(), Revision::ZERO);
    }

    #[test]
    fn corner_and_bow_commands_change_the_contour_and_history() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let corner = RectCorner::TopRight.id();
        let edge = RectEdge::Top.id();
        let radius = Length::from_millimetres(25).expect("radius");
        let sagitta = Length::from_millimetres(12).expect("sagitta");

        let set_corner = PanelCornerSet { panel: panel_id, corner, feature: CornerFeatureKind::Radius { radius } };
        session.dispatch("panel.corner.set", &json_params(&set_corner)).expect("set corner");
        let panel = session.project().panel(panel_id).expect("panel");
        assert!(panel.corner_feature(corner).is_some());
        assert_eq!(session.project().revision().get(), 1);

        let set_bow = PanelBowSet { panel: panel_id, edge, sagitta };
        session.dispatch("panel.bow.set", &json_params(&set_bow)).expect("set bow");
        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(panel.edge_bow(edge).expect("bow").sagitta(), sagitta);
        assert_eq!(session.project().revision().get(), 2);

        session.undo().expect("undo bow");
        assert!(session.project().panel(panel_id).expect("panel").edge_bow(edge).is_none());
        session.undo().expect("undo corner");
        assert!(session.project().panel(panel_id).expect("panel").corner_feature(corner).is_none());

        session.redo().expect("redo corner");
        session.redo().expect("redo bow");
        let panel = session.project().panel(panel_id).expect("panel");
        assert!(panel.corner_feature(corner).is_some());
        assert!(panel.edge_bow(edge).is_some());

        let clear_bow = PanelBowClear { panel: panel_id, edge };
        session.dispatch("panel.bow.clear", &json_params(&clear_bow)).expect("clear bow");
        let clear_corner = PanelCornerClear { panel: panel_id, corner };
        session.dispatch("panel.corner.clear", &json_params(&clear_corner)).expect("clear corner");
        let panel = session.project().panel(panel_id).expect("panel");
        assert!(!panel.has_contour_features());
    }

    #[test]
    fn shaped_panels_accept_edge_banding() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let corner = RectCorner::BottomLeft.id();
        let set_corner = PanelCornerSet {
            panel: panel_id,
            corner,
            feature: CornerFeatureKind::Chamfer {
                incoming: Length::from_millimetres(10).expect("incoming"),
                outgoing: Length::from_millimetres(20).expect("outgoing"),
            },
        };
        session.dispatch("panel.corner.set", &json_params(&set_corner)).expect("set corner");

        let band = PanelEdgeBandingSet {
            panel: panel_id,
            edge: EdgeId::new(1).expect("edge"),
            material: sample_edge_material_id(),
            included_in_size: true,
        };
        let registry = CommandRegistry::new();
        let spec = registry.get("panel.edge_banding.set").expect("registered");
        assert!(spec.enabled(&session, &json_params(&band)));
        session.dispatch("panel.edge_banding.set", &json_params(&band)).expect("band shaped panel");
        let panel = session.project().panel(panel_id).expect("panel");
        assert!(panel.edge_banding().iter().any(|band| band.edge() == EdgeId::new(1).expect("edge")));
        assert_eq!(panel.corner_banding().len(), 0);
    }

    #[test]
    fn shaping_that_merges_banded_paths_keeps_their_records() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let band = PanelEdgeBandingSet {
            panel: panel_id,
            edge: EdgeId::new(2).expect("edge"),
            material: sample_edge_material_id(),
            included_in_size: false,
        };
        session.dispatch("panel.edge_banding.set", &json_params(&band)).expect("band right edge");

        let set_corner = PanelCornerSet {
            panel: panel_id,
            corner: RectCorner::TopRight.id(),
            feature: CornerFeatureKind::Radius { radius: Length::from_millimetres(20).expect("radius") },
        };
        let registry = CommandRegistry::new();
        let spec = registry.get("panel.corner.set").expect("registered");
        assert!(spec.enabled(&session, &json_params(&set_corner)));
        session.dispatch("panel.corner.set", &json_params(&set_corner)).expect("shape a banded panel");

        let panel = session.project().panel(panel_id).expect("panel");
        assert!(panel.has_contour_features());
        assert!(panel.edge_banding().iter().any(|band| band.edge() == EdgeId::new(2).expect("edge")));
        panel.geometry_with_fallbacks().expect("rounded banded geometry");
    }

    #[test]
    fn corner_banding_set_and_clear_change_history() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let corner = RectCorner::BottomRight.id();
        let set_corner = PanelCornerSet {
            panel: panel_id,
            corner,
            feature: CornerFeatureKind::Chamfer {
                incoming: Length::from_millimetres(15).expect("incoming"),
                outgoing: Length::from_millimetres(10).expect("outgoing"),
            },
        };
        session.dispatch("panel.corner.set", &json_params(&set_corner)).expect("set corner");

        let set = PanelCornerBandingSet {
            panel: panel_id,
            corner,
            material: sample_edge_material_id(),
            included_in_size: true,
        };
        let registry = CommandRegistry::new();
        let spec = registry.get("panel.corner_banding.set").expect("registered");
        assert!(spec.enabled(&session, &json_params(&set)));
        session.dispatch("panel.corner_banding.set", &json_params(&set)).expect("set corner banding");
        let panel = session.project().panel(panel_id).expect("panel");
        let band = panel.corner_banding_at(corner).expect("corner band");
        assert_eq!(band.material(), sample_edge_material_id());
        assert!(panel.has_banding());
        assert_eq!(session.project().revision().get(), 2);

        session.undo().expect("undo corner banding");
        assert!(session.project().panel(panel_id).expect("panel").corner_banding_at(corner).is_none());
        session.redo().expect("redo corner banding");
        assert!(session.project().panel(panel_id).expect("panel").corner_banding_at(corner).is_some());

        let clear = PanelCornerBandingClear { panel: panel_id, corner };
        session.dispatch("panel.corner_banding.clear", &json_params(&clear)).expect("clear corner banding");
        assert!(session.project().panel(panel_id).expect("panel").corner_banding_at(corner).is_none());
    }

    #[test]
    fn corner_banding_goes_with_its_segment() {
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("id");
        let corner = RectCorner::TopRight.id();
        let set_radius = PanelCornerSet {
            panel: panel_id,
            corner,
            feature: CornerFeatureKind::Radius { radius: Length::from_millimetres(20).expect("radius") },
        };
        session.dispatch("panel.corner.set", &json_params(&set_radius)).expect("set radius");
        let set_band = PanelCornerBandingSet {
            panel: panel_id,
            corner,
            material: sample_edge_material_id(),
            included_in_size: false,
        };
        session.dispatch("panel.corner_banding.set", &json_params(&set_band)).expect("band a radius corner");
        assert!(session.project().panel(panel_id).expect("panel").corner_banding_at(corner).is_some());

        let set_chamfer = PanelCornerSet {
            panel: panel_id,
            corner,
            feature: CornerFeatureKind::Chamfer {
                incoming: Length::from_millimetres(10).expect("incoming"),
                outgoing: Length::from_millimetres(15).expect("outgoing"),
            },
        };
        session.dispatch("panel.corner.set", &json_params(&set_chamfer)).expect("change to chamfer");
        assert!(session.project().panel(panel_id).expect("panel").corner_banding_at(corner).is_some());

        let clear_corner = PanelCornerClear { panel: panel_id, corner };
        session.dispatch("panel.corner.clear", &json_params(&clear_corner)).expect("clear the corner");
        let panel = session.project().panel(panel_id).expect("panel");
        assert!(panel.corner_feature(corner).is_none());
        assert!(panel.corner_banding_at(corner).is_none(), "the banding is removed with its segment");
    }

    #[test]
    fn ring_banding_set_and_clear_change_history() {
        let (mut session, panel_id) = session_with_contour_panel();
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
        let set = PanelRingBandingSet {
            panel: panel_id,
            segment,
            material: sample_edge_material_id(),
            included_in_size: true,
        };
        let registry = CommandRegistry::new();
        let spec = registry.get("panel.ring_banding.set").expect("registered");
        assert!(spec.enabled(&session, &json_params(&set)));
        let before = session.project().revision();

        session.dispatch("panel.ring_banding.set", &json_params(&set)).expect("band the ring segment");
        let panel = session.project().panel(panel_id).expect("panel");
        let band = panel.ring_banding_at(segment).expect("ring band");
        assert_eq!(band.material(), sample_edge_material_id());
        assert!(band.included_in_size());
        assert_eq!(panel.band_order(), &[SegmentSource::Ring(segment)]);
        assert_eq!(session.project().revision(), before.checked_next().expect("revision"));

        session.undo().expect("one undo removes the band");
        assert!(session.project().panel(panel_id).expect("panel").ring_banding_at(segment).is_none());
        session.redo().expect("redo");
        assert!(session.project().panel(panel_id).expect("panel").ring_banding_at(segment).is_some());

        let clear = PanelRingBandingClear { panel: panel_id, segment };
        let clear_spec = registry.get("panel.ring_banding.clear").expect("registered");
        assert!(clear_spec.enabled(&session, &json_params(&clear)));
        session.dispatch("panel.ring_banding.clear", &json_params(&clear)).expect("clear the ring band");
        assert!(session.project().panel(panel_id).expect("panel").ring_banding_at(segment).is_none());
    }

    #[test]
    fn ring_banding_refuses_a_rectangle_and_an_unknown_segment() {
        let registry = CommandRegistry::new();
        let set_spec = registry.get("panel.ring_banding.set").expect("registered");
        let clear_spec = registry.get("panel.ring_banding.clear").expect("registered");

        let mut session = sample_session();
        let rectangle = Id::new(2).expect("id");
        let segment = ContourSegmentId::new(1).expect("segment");
        let set = PanelRingBandingSet {
            panel: rectangle,
            segment,
            material: sample_edge_material_id(),
            included_in_size: false,
        };
        let before = session.project().revision();
        assert!(!set_spec.enabled(&session, &json_params(&set)));
        assert!(matches!(
            session.dispatch("panel.ring_banding.set", &json_params(&set)),
            Err(CommandError::Model(ProjectError::PanelContour(_)))
        ));
        assert_eq!(session.project().revision(), before, "a refused command changes nothing");

        let (mut session, panel_id) = session_with_contour_panel();
        let missing = ContourSegmentId::new(99).expect("segment");
        let set = PanelRingBandingSet {
            panel: panel_id,
            segment: missing,
            material: sample_edge_material_id(),
            included_in_size: false,
        };
        assert!(!set_spec.enabled(&session, &json_params(&set)));
        let before = session.project().revision();
        assert!(matches!(
            session.dispatch("panel.ring_banding.set", &json_params(&set)),
            Err(CommandError::Model(ProjectError::PanelContour(_)))
        ));
        assert!(session.project().panel(panel_id).expect("panel").ring_banding().is_empty());
        assert_eq!(session.project().revision(), before);

        let clear = PanelRingBandingClear { panel: panel_id, segment: missing };
        assert!(!clear_spec.enabled(&session, &json_params(&clear)));
        assert!(matches!(
            session.dispatch("panel.ring_banding.clear", &json_params(&clear)),
            Err(CommandError::Model(ProjectError::RingBandingNotFound { panel, segment }))
                if panel == panel_id && segment == missing
        ));
    }

    #[test]
    fn corner_and_bow_params_reject_unknown_fields_and_bad_ids() {
        let value = serde_json::json!({
            "panel": 2,
            "corner": 1,
            "feature": {"kind": "radius", "radius": 10000},
            "extra": true
        });
        assert!(serde_json::from_value::<PanelCornerSet>(value).is_err());

        let bad_corner = PanelCornerSet {
            panel: Id::new(2).expect("id"),
            corner: VertexId::new(5).expect("id"),
            feature: CornerFeatureKind::Radius { radius: Length::from_millimetres(10).expect("radius") },
        };
        let mut session = sample_session();
        let registry = CommandRegistry::new();
        assert!(!registry.get("panel.corner.set").expect("registered").enabled(&session, &json_params(&bad_corner)));
        assert!(matches!(
            session.dispatch("panel.corner.set", &json_params(&bad_corner)),
            Err(CommandError::InvalidParams { command: "panel.corner.set", .. })
        ));

        let bad_edge = PanelBowSet {
            panel: Id::new(2).expect("id"),
            edge: EdgeId::new(5).expect("id"),
            sagitta: Length::from_millimetres(5).expect("sagitta"),
        };
        assert!(matches!(
            session.dispatch("panel.bow.set", &json_params(&bad_edge)),
            Err(CommandError::InvalidParams { command: "panel.bow.set", .. })
        ));
    }

    #[test]
    fn mark_saved_tracks_content() {
        let mut session = product_session();
        assert!(!session.is_dirty());

        let params = json_params(&panel_create(&session, "Back"));
        session.dispatch("panel.create", &params).expect("create panel");
        assert!(session.is_dirty());

        session.mark_saved();
        assert!(!session.is_dirty());

        session.undo().expect("undo");
        assert!(session.is_dirty());
    }

    #[test]
    fn new_command_clears_redo() {
        let mut session = product_session();
        let params = json_params(&panel_create(&session, "Back"));
        session.dispatch("panel.create", &params).expect("create panel");
        session.undo().expect("undo");
        assert!(session.can_redo());

        let params = json_params(&panel_create(&session, "Side"));
        session.dispatch("panel.create", &params).expect("create another panel");
        assert!(!session.can_redo());
    }

    #[test]
    fn empty_history_reports_readable_errors() {
        let mut session = sample_session();
        assert_eq!(session.undo(), Err(CommandError::NothingToUndo));
        assert_eq!(session.redo(), Err(CommandError::NothingToRedo));
    }

    #[test]
    fn unknown_command_does_not_change_the_document() {
        let mut session = sample_session();
        let error = session.dispatch("missing.command", &Value::Null).expect_err("unknown command");
        assert!(matches!(error, CommandError::UnknownCommand { ref id } if id == "missing.command"));
        assert_eq!(session.project().revision(), Revision::ZERO);
        assert!(!session.is_dirty());
    }

    #[test]
    fn invalid_params_do_not_change_the_document() {
        let mut session = sample_session();
        let error = session.dispatch("panel.create", &Value::Null).expect_err("invalid params");
        assert!(matches!(error, CommandError::InvalidParams { command: "panel.create", .. }));
        assert_eq!(session.project().root().children().len(), 2);
        assert_eq!(session.project().revision(), Revision::ZERO);
    }

    #[test]
    fn out_of_range_panel_size_is_rejected_before_mutation() {
        let mut session = sample_session();
        let mut params = json_params(&panel_create(&session, "Back"));
        let size = params
            .as_object_mut()
            .and_then(|object| object.get_mut("nominal_size"))
            .and_then(Value::as_object_mut)
            .expect("nominal_size is an object");
        size.insert("length".to_owned(), Value::from(0));

        let error = session.dispatch("panel.create", &params).expect_err("invalid size");
        assert!(matches!(error, CommandError::InvalidParams { command: "panel.create", .. }));
        assert_eq!(session.project().root().children().len(), 2);
        assert_eq!(session.project().revision(), Revision::ZERO);
    }

    #[test]
    fn empty_panel_name_is_rejected_before_mutation() {
        let mut session = sample_session();
        let params = json_params(&panel_create(&session, "   "));
        let error = session.dispatch("panel.create", &params).expect_err("empty name");
        assert!(matches!(
            error,
            CommandError::InvalidParams { command: "panel.create", ref message } if message.contains("name")
        ));
        assert_eq!(session.project().root().children().len(), 2);
        assert_eq!(session.project().revision(), Revision::ZERO);
    }

    #[test]
    fn missing_parent_is_reported_without_mutation() {
        let mut session = sample_session();
        let mut request = panel_create(&session, "Orphan");
        let missing = Id::new(999).expect("id");
        request.parent = missing;
        let params = json_params(&request);

        let error = session.dispatch("panel.create", &params).expect_err("missing parent");
        assert!(matches!(
            error,
            CommandError::Model(ProjectError::ContainerNotFound { id }) if id == missing
        ));
        assert_eq!(session.project().root().children().len(), 2);
        assert_eq!(session.project().revision(), Revision::ZERO);
    }

    #[test]
    fn enabled_rejects_wrong_state_and_params() {
        let session = product_session();
        let registry = CommandRegistry::new();
        let spec = registry.get("panel.create").expect("panel.create is registered");

        let valid = panel_create(&session, "Back");
        assert!(spec.enabled(&session, &json_params(&valid)));

        let mut missing = panel_create(&session, "Orphan");
        missing.parent = Id::new(999).expect("id");
        assert!(!spec.enabled(&session, &json_params(&missing)));

        let empty = panel_create(&session, " ");
        assert!(!spec.enabled(&session, &json_params(&empty)));
        assert!(!spec.enabled(&session, &Value::Null));
    }

    #[test]
    fn resize_enabled_checks_the_panel_and_machining() {
        let mut session = sample_session();
        let registry = CommandRegistry::new();
        let spec = registry.get("panel.resize").expect("panel.resize is registered");
        let panel_id = Id::new(2).expect("id");

        let valid = PanelResize { panel: panel_id, nominal_size: sample_resized_panel_nominal_size() };
        assert!(spec.enabled(&session, &json_params(&valid)));

        let missing =
            PanelResize { panel: Id::new(999).expect("id"), nominal_size: sample_resized_panel_nominal_size() };
        assert!(!spec.enabled(&session, &json_params(&missing)));
        assert!(!spec.enabled(&session, &Value::Null));

        let cutout = cutout_request(
            panel_id,
            CutoutShape::Rectangle(sample_edge_cutout_rect()),
            CutoutDepth::Through,
            FaceSide::A,
        );
        session.dispatch("panel.machining.add", &json_params(&cutout)).expect("add edge cutout");
        let too_narrow = PanelResize { panel: panel_id, nominal_size: sample_narrow_panel_nominal_size() };
        assert!(!spec.enabled(&session, &json_params(&too_narrow)));
    }

    #[test]
    fn panel_create_params_round_trip_and_reject_unknown_fields() {
        let session = sample_session();
        let request = panel_create(&session, "Back");
        let value = serde_json::to_value(&request).expect("serialize params");
        let decoded: PanelCreate = serde_json::from_value(value.clone()).expect("deserialize params");
        assert_eq!(decoded, request);

        let mut object = value.as_object().cloned().expect("params are an object");
        object.insert("extra".to_owned(), Value::Null);
        assert!(serde_json::from_value::<PanelCreate>(Value::Object(object)).is_err());
    }

    #[test]
    fn assembly_create_rename_and_delete_are_single_undo_steps() {
        let mut session = sample_session();
        let root = session.project().root().id();
        let create = AssemblyCreate { parent: root, name: "Box".to_owned(), placement: Placement::IDENTITY };
        let outcome = session.dispatch("assembly.create", &json_params(&create)).expect("create assembly");
        let assembly = outcome.created_id().expect("created id");
        assert_eq!(session.project().container(assembly).expect("assembly").name(), "Box");
        assert_eq!(session.project().root().children().len(), 3);

        session.undo().expect("undo create");
        assert!(session.project().container(assembly).is_none());
        session.redo().expect("redo create");
        assert!(session.project().container(assembly).is_some());

        let rename = NodeRename { node: assembly, name: "Drawer box".to_owned() };
        session.dispatch("node.rename", &json_params(&rename)).expect("rename assembly");
        assert_eq!(session.project().container(assembly).expect("assembly").name(), "Drawer box");

        let delete = NodeDelete { node: assembly };
        session.dispatch("node.delete", &json_params(&delete)).expect("delete assembly");
        assert!(session.project().container(assembly).is_none());
        session.undo().expect("undo delete");
        assert_eq!(session.project().container(assembly).expect("assembly").name(), "Drawer box");
    }

    #[test]
    fn deleting_a_selection_is_one_command_and_one_undo_step() {
        // U85: the Delete key over a multi-selection is one document change, so looping the single
        // node command is not an option — undo must bring the whole selection back in one step.
        let mut session = sample_session();
        let shelf = Id::new(2).expect("panel id");
        let drawer = Id::new(3).expect("assembly id");
        let front = Id::new(4).expect("panel id");
        let revision = session.project().revision();

        let delete = NodeDeleteMany { nodes: vec![shelf, drawer, front], selector: None };
        let outcome = session.dispatch("node.delete.many", &json_params(&delete)).expect("delete the selection");
        assert_eq!(outcome, CommandOutcome::changed());
        let project = session.project();
        assert!(project.panel(shelf).is_none(), "the loose panel goes");
        assert!(project.container(drawer).is_none(), "the container goes");
        assert!(project.panel(front).is_none(), "and the child listed beside its container goes with it");
        assert!(project.root().children().is_empty());
        assert_eq!(project.revision().get(), revision.get() + 1, "the batch is one revision");

        session.undo().expect("undo the batch");
        let project = session.project();
        assert!(project.panel(front).is_some(), "one undo brings the child back");
        assert_eq!(project.panel(shelf).expect("shelf").name(), "Shelf");
        assert_eq!(project.container(drawer).expect("drawer").name(), "Drawer");
    }

    #[test]
    fn deleting_one_node_is_the_same_command() {
        let mut session = sample_session();
        let shelf = Id::new(2).expect("panel id");
        let request = NodeDeleteMany { nodes: vec![shelf], selector: None };
        session.dispatch("node.delete.many", &json_params(&request)).expect("delete one node");
        assert!(session.project().panel(shelf).is_none());
        session.undo().expect("undo it");
        assert!(session.project().panel(shelf).is_some());
    }

    #[test]
    fn node_delete_many_enabled_needs_one_removable_node() {
        let mut session = sample_session();
        let root = session.project().root().id();
        let shelf = Id::new(2).expect("panel id");
        let missing = Id::new(999).expect("id");
        let delete = CommandRegistry::new().get("node.delete.many").expect("registered");

        assert!(delete.enabled(&session, &json_params(&NodeDeleteMany { nodes: vec![shelf], selector: None })));
        assert!(delete.enabled(&session, &json_params(&NodeDeleteMany { nodes: vec![root, shelf], selector: None })));
        assert!(!delete.enabled(&session, &json_params(&NodeDeleteMany { nodes: Vec::new(), selector: None })));
        assert!(!delete.enabled(&session, &json_params(&NodeDeleteMany { nodes: vec![root], selector: None })));
        assert!(!delete.enabled(&session, &json_params(&NodeDeleteMany { nodes: vec![missing], selector: None })));
        assert!(!delete.enabled(&session, &Value::Null));
        assert!(
            session
                .dispatch("node.delete.many", &json_params(&NodeDeleteMany { nodes: vec![missing], selector: None }))
                .is_err(),
            "a list that names nothing the tree holds is refused, not silently accepted"
        );
    }

    #[test]
    fn duplicate_group_and_ungroup_dispatch_through_the_engine() {
        let mut session = sample_session();
        let panel = Id::new(2).expect("panel id");
        let drawer = Id::new(3).expect("assembly id");

        let duplicate = NodeDuplicate { node: panel };
        let copy = session
            .dispatch("node.duplicate", &json_params(&duplicate))
            .expect("duplicate panel")
            .created_id()
            .expect("copy id");
        assert_ne!(copy, panel);
        assert_eq!(session.project().panel(copy).expect("copy").name(), "Shelf copy");

        let group = NodeGroup { nodes: vec![panel, drawer], name: "Cabinet".to_owned() };
        let group_id = session
            .dispatch("node.group", &json_params(&group))
            .expect("group siblings")
            .created_id()
            .expect("group id");
        assert_eq!(session.project().parent_of(panel), Some(group_id));
        assert_eq!(session.project().parent_of(drawer), Some(group_id));

        let ungroup = NodeUngroup { node: group_id };
        session.dispatch("node.ungroup", &json_params(&ungroup)).expect("ungroup");
        assert!(session.project().container(group_id).is_none());
        assert_eq!(session.project().parent_of(panel), Some(session.project().root().id()));
        assert_eq!(session.project().parent_of(drawer), Some(session.project().root().id()));
    }

    #[test]
    fn grouping_is_one_undo_entry_anchored_at_the_childrens_centre() {
        let mut session = sample_session();
        let root = session.project().root().id();
        let panel = Id::new(2).expect("panel id");
        let drawer = Id::new(3).expect("drawer id");
        let before_panel = session.project().world_placement(panel).expect("panel world");
        let before_drawer = session.project().world_placement(drawer).expect("drawer world");
        let revision = session.project().revision();

        let group = NodeGroup { nodes: vec![panel, drawer], name: "Cabinet".to_owned() };
        let group_id = session
            .dispatch("node.group", &json_params(&group))
            .expect("group siblings")
            .created_id()
            .expect("group id");

        // One command, one revision: the anchor and the shifted children are written together.
        assert_eq!(session.project().revision().get(), revision.get() + 1);
        let container = session.project().container(group_id).expect("group");
        assert_ne!(container.placement().translation().length(), 0.0, "the group is anchored at the centre");
        assert_eq!(session.project().pivot_local(group_id), Some(PivotLocal::ZERO));
        let world_panel = session.project().world_placement(panel).expect("panel world after");
        assert!(
            (world_panel.translation() - before_panel.translation()).length() < 1.1e-3,
            "the panel keeps its world transform"
        );
        let world_drawer = session.project().world_placement(drawer).expect("drawer world after");
        assert!((world_drawer.translation() - before_drawer.translation()).length() < 1.1e-3);

        session.undo().expect("undo grouping");
        assert!(session.project().container(group_id).is_none());
        assert_eq!(session.project().parent_of(panel), Some(root));
        assert_eq!(session.project().parent_of(drawer), Some(root));
        assert_eq!(session.project().world_placement(panel), Some(before_panel));
        assert_eq!(session.project().world_placement(drawer), Some(before_drawer));
    }

    #[test]
    fn property_commands_edit_values_as_single_undo_steps() {
        let mut session = sample_session();
        let panel = Id::new(2).expect("panel id");
        let drawer = Id::new(3).expect("drawer id");
        let revision = session.project().revision();

        let set = NodePropertySet { node: panel, key: "finish".to_owned(), value: PropertyValue::text("oak") };
        session.dispatch("node.property.set", &json_params(&set)).expect("set property");
        assert_eq!(session.project().revision().get(), revision.get() + 1);
        assert_eq!(
            session.project().properties(panel).and_then(|properties| properties.get("finish")),
            Some(&PropertyValue::text("oak"))
        );
        session.undo().expect("undo set");
        assert!(session.project().properties(panel).expect("properties").is_empty());

        let revision = session.project().revision();
        let many = NodePropertySetMany {
            properties: vec![
                NodeProperty { node: panel, key: "finish".to_owned(), value: PropertyValue::text("oak") },
                NodeProperty { node: drawer, key: "drawer.count".to_owned(), value: PropertyValue::integer(3) },
            ],
        };
        session.dispatch("node.property.set_many", &json_params(&many)).expect("set properties");
        assert_eq!(session.project().revision().get(), revision.get() + 1);
        assert_eq!(
            session.project().properties(drawer).and_then(|properties| properties.get("drawer.count")),
            Some(&PropertyValue::integer(3))
        );
        session.undo().expect("undo batch");
        assert!(!session.project().properties(drawer).expect("properties").contains_key("drawer.count"));

        session.dispatch("node.property.set", &json_params(&set)).expect("set property again");
        let clear = NodePropertyClear { node: panel, key: "finish".to_owned() };
        session.dispatch("node.property.clear", &json_params(&clear)).expect("clear property");
        assert!(!session.project().properties(panel).expect("properties").contains_key("finish"));
        session.undo().expect("undo clear");
        assert_eq!(
            session.project().properties(panel).and_then(|properties| properties.get("finish")),
            Some(&PropertyValue::text("oak"))
        );
    }

    #[test]
    fn property_command_enabled_checks_reject_bad_params_and_protect_the_root() {
        let session = sample_session();
        let registry = CommandRegistry::new();
        let root = session.project().root().id();
        let panel = Id::new(2).expect("panel id");
        let drawer = Id::new(3).expect("drawer id");
        let set = registry.get("node.property.set").expect("registered");
        let clear = registry.get("node.property.clear").expect("registered");
        let many = registry.get("node.property.set_many").expect("registered");

        let good = NodePropertySet { node: panel, key: "finish".to_owned(), value: PropertyValue::text("oak") };
        assert!(set.enabled(&session, &json_params(&good)));
        assert!(!set.enabled(&session, &json_params(&NodePropertySet { node: root, ..good.clone() })));
        assert!(
            !set.enabled(&session, &json_params(&NodePropertySet { node: Id::new(999).expect("id"), ..good.clone() }))
        );
        assert!(!set.enabled(&session, &Value::Null));

        assert!(!clear.enabled(&session, &json_params(&NodePropertyClear { node: panel, key: "finish".to_owned() })));
        assert!(!clear.enabled(&session, &json_params(&NodePropertyClear { node: root, key: "finish".to_owned() })));

        let batch = |properties| NodePropertySetMany { properties };
        assert!(many.enabled(
            &session,
            &json_params(&batch(vec![
                NodeProperty { node: panel, key: "a".to_owned(), value: PropertyValue::integer(1) },
                NodeProperty { node: drawer, key: "a".to_owned(), value: PropertyValue::integer(1) },
            ]))
        ));
        assert!(!many.enabled(&session, &json_params(&batch(Vec::new()))));
        assert!(!many.enabled(
            &session,
            &json_params(&batch(vec![
                NodeProperty { node: panel, key: "a".to_owned(), value: PropertyValue::integer(1) },
                NodeProperty { node: panel, key: "a".to_owned(), value: PropertyValue::integer(2) },
            ]))
        ));
        assert!(!many.enabled(
            &session,
            &json_params(&batch(vec![NodeProperty {
                node: root,
                key: "a".to_owned(),
                value: PropertyValue::integer(1),
            }]))
        ));
    }

    #[test]
    fn a_furniture_type_makes_a_component_and_conversion_flattens_it() {
        let mut session = sample_session();
        let root = session.project().root().id();
        let panel = Id::new(2).expect("panel id");
        let drawer = Id::new(3).expect("drawer id");
        let registry = CommandRegistry::new();
        let ungroup = registry.get("node.ungroup").expect("registered");
        let convert = registry.get("node.component.convert_to_group").expect("registered");

        let group_id = session
            .dispatch("node.group", &json_params(&NodeGroup { nodes: vec![panel, drawer], name: "G".to_owned() }))
            .expect("group siblings")
            .created_id()
            .expect("group id");
        assert!(ungroup.enabled(&session, &json_params(&NodeUngroup { node: group_id })));
        assert!(!convert.enabled(&session, &json_params(&NodeComponentConvertToGroup { node: group_id })));

        let class: ClassCode = "10.11".parse().expect("class");
        session
            .dispatch(
                "node.property.set",
                &json_params(&NodePropertySet {
                    node: group_id,
                    key: SYSTEM_CLASS.to_owned(),
                    value: PropertyValue::class(class),
                }),
            )
            .expect("class the container");
        assert!(session.project().is_component(group_id));
        assert!(!ungroup.enabled(&session, &json_params(&NodeUngroup { node: group_id })));
        assert!(!ungroup.enabled(&session, &json_params(&NodeUngroup { node: drawer })));
        assert!(convert.enabled(&session, &json_params(&NodeComponentConvertToGroup { node: group_id })));

        assert!(session.dispatch("node.ungroup", &json_params(&NodeUngroup { node: group_id })).is_err());
        session
            .dispatch("node.component.convert_to_group", &json_params(&NodeComponentConvertToGroup { node: group_id }))
            .expect("convert to group");
        assert!(session.project().container(group_id).is_none());
        assert_eq!(session.project().parent_of(panel), Some(root));
        assert_eq!(session.project().parent_of(drawer), Some(root));

        session.undo().expect("undo conversion");
        assert!(session.project().container(group_id).is_some());
        assert!(session.project().is_component(group_id));
    }

    #[test]
    fn node_placement_changes_only_the_target_and_keeps_history() {
        let mut session = sample_session();
        let panel = Id::new(2).expect("panel id");
        let placement: Placement = serde_json::from_value(
            serde_json::json!({"translation": [10.0, 20.0, 30.0], "rotation": [0.0, 0.0, 0.0, 1.0]}),
        )
        .expect("placement");
        let request = NodePlacementSet { node: panel, placement, unmeasured: false };
        session.dispatch("node.placement.set", &json_params(&request)).expect("place panel");
        assert_eq!(session.project().panel(panel).expect("panel").placement(), placement);
        session.undo().expect("undo placement");
        assert_eq!(session.project().panel(panel).expect("panel").placement(), Placement::IDENTITY);
    }

    #[test]
    fn a_placement_that_sinks_a_board_into_its_neighbour_lands_with_a_warning() {
        // U249, ADR 0410: a manual place, resize or create lands and reports a structured warning
        // naming both bodies and the world location; the drag rule still stops at contact, and the
        // structurally invalid operations still refuse.
        let mut project = sample_project();
        let root = project.root().id();
        let loose = project
            .add_panel(
                root,
                "Loose",
                sample_panel_nominal_size(),
                None,
                sample_panel_thickness(),
                placement(2000.0, 0.0, 0.0),
            )
            .expect("a board of its own");
        let mut session = Session::with_directory(project, sample_catalog());
        let shelf = Id::new(2).expect("shelf id");
        let front = Id::new(4).expect("front id");
        let clear = NodePlacementSet { node: shelf, placement: placement(1000.0, 0.0, 0.0), unmeasured: false };
        session.dispatch("node.placement.set", &json_params(&clear)).expect("the shelf comes clear");
        let revision = session.project().revision();

        let sinking = NodePlacementSet { node: shelf, placement: placement(500.0, 0.0, 0.0), unmeasured: false };
        let outcome =
            session.dispatch("node.placement.set", &json_params(&sinking)).expect("the edit lands instead of refusing");
        assert_eq!(session.project().panel(shelf).expect("panel").placement(), placement(500.0, 0.0, 0.0));
        assert!(session.project().revision() > revision, "one edit bumps the revision");
        let warning = outcome.warnings().first().expect("the overlap is a non-blocking warning");
        assert_eq!(warning.code, crate::Code::BodyOverlap);
        assert_eq!(warning.severity, crate::Severity::Warning);
        assert!(warning.nodes.contains(&shelf) && warning.nodes.contains(&front));
        assert!(warning.objects.iter().any(|object| object.name == "Shelf"));
        assert!(warning.location.is_some(), "the warning carries its world location");

        let batch = NodePlacementSetMany {
            unmeasured: false,
            placements: vec![
                NodePlacement { node: shelf, placement: placement(600.0, 0.0, 0.0) },
                NodePlacement { node: loose, placement: placement(2500.0, 0.0, 0.0) },
            ],
        };
        let report =
            session.dispatch("node.placement.set_many", &json_params(&batch)).expect("the batch lands as one edit");
        assert!(!report.warnings().is_empty(), "the batch carries the step's warning");
        assert_eq!(session.project().panel(shelf).expect("panel").placement(), placement(600.0, 0.0, 0.0));
        assert_eq!(session.project().panel(loose).expect("panel").placement(), placement(2500.0, 0.0, 0.0));
        session.undo().expect("one undo takes the whole batch back");
        assert_eq!(session.project().panel(shelf).expect("panel").placement(), placement(500.0, 0.0, 0.0));
        session.undo().expect("one undo takes the sinking move back");
        assert_eq!(session.project().panel(shelf).expect("panel").placement(), placement(1000.0, 0.0, 0.0));
    }

    #[test]
    fn a_placement_batch_is_one_revision_and_one_undo_step() {
        let mut session = sample_session();
        let panel = Id::new(2).expect("panel id");
        let drawer = Id::new(3).expect("assembly id");
        let moved = placement(10.0, 0.0, 0.0);
        let raised = placement(0.0, 0.0, 25.0);
        let request = NodePlacementSetMany {
            unmeasured: false,
            placements: vec![
                NodePlacement { node: panel, placement: moved },
                NodePlacement { node: drawer, placement: raised },
            ],
        };
        let params = json_params(&request);
        let spec = CommandRegistry::new().get("node.placement.set_many").expect("registered");
        assert!(spec.enabled(&session, &params));
        let revision = session.project().revision();

        session.dispatch("node.placement.set_many", &params).expect("place selection");

        assert_eq!(session.project().revision().get(), revision.get() + 1);
        assert_eq!(session.project().panel(panel).expect("panel").placement(), moved);
        assert_eq!(session.project().container(drawer).expect("assembly").placement(), raised);

        session.undo().expect("undo batch");
        assert_eq!(session.project().panel(panel).expect("panel").placement(), Placement::IDENTITY);
        assert_eq!(session.project().container(drawer).expect("assembly").placement(), Placement::IDENTITY);
        session.redo().expect("redo batch");
        assert_eq!(session.project().panel(panel).expect("panel").placement(), moved);
        assert_eq!(session.project().container(drawer).expect("assembly").placement(), raised);
    }

    #[test]
    fn world_zero_clears_a_nested_translation_and_keeps_everything_else() {
        let mut project = sample_project();
        let drawer = Id::new(3).expect("drawer id");
        let front = Id::new(4).expect("front id");
        let turn = std::f64::consts::FRAC_PI_4;
        let turned: Placement = serde_json::from_value(serde_json::json!({
            "translation": [100.0, 0.0, 0.0],
            "rotation": [0.0, 0.0, turn.sin(), turn.cos()]
        }))
        .expect("turned placement");
        project.set_node_placement(drawer, turned).expect("turn the drawer");
        project.set_node_placement(front, placement(10.0, 0.0, 0.0)).expect("move the front");

        let before = project.panel(front).expect("front panel").clone();
        let before_world = project.world_placement(front).expect("world placement");
        let before_pivot = project.pivot_local_mm(front).expect("local pivot");
        let zeroed =
            before.placement().with_translation(Length::ZERO, Length::ZERO, Length::ZERO).expect("zero translation");
        let mut expected = project.clone();
        expected.set_node_placement(front, zeroed).expect("expected world-zero placement");

        let mut session = Session::with_directory(project, sample_catalog());
        session
            .dispatch("node.placement.world_zero", &json_params(&NodePlacementWorldZero { node: front }))
            .expect("zero the nested translation");

        let after = session.project().panel(front).expect("front panel");
        assert_eq!(after.placement().translation_lengths(), Some([Length::ZERO; 3]));
        assert_eq!(after.placement().rotation(), before.placement().rotation(), "the rotation must stay bit-identical");
        assert_eq!(
            session.project().world_placement(front).expect("world placement").rotation(),
            before_world.rotation(),
            "the composed world rotation must not change"
        );
        assert_eq!(session.project().pivot_local_mm(front), Some(before_pivot), "the local pivot must not move");
        assert_eq!(session.project(), &expected, "only the placement may change");

        session.undo().expect("undo world zero");
        assert_eq!(session.project().panel(front).expect("front panel").placement(), before.placement());
        assert!(!session.can_undo(), "world zero must be exactly one undo entry");
    }

    #[test]
    fn world_zero_at_the_root_lands_on_the_world_origin_and_refuses_the_root_itself() {
        let mut session = sample_session();
        let panel = Id::new(2).expect("panel id");
        let root = session.project().root().id();
        let turned: Placement = serde_json::from_value(serde_json::json!({
            "translation": [5.0, 7.0, 9.0],
            "rotation": [0.0, 0.0, std::f64::consts::FRAC_1_SQRT_2, std::f64::consts::FRAC_1_SQRT_2]
        }))
        .expect("turned placement");
        session
            .dispatch(
                "node.placement.set",
                &json_params(&NodePlacementSet { node: panel, placement: turned, unmeasured: false }),
            )
            .expect("place the panel");

        let spec = CommandRegistry::new().get("node.placement.world_zero").expect("registered");
        assert!(spec.enabled(&session, &json_params(&NodePlacementWorldZero { node: panel })));
        assert!(!spec.enabled(&session, &json_params(&NodePlacementWorldZero { node: root })));
        assert!(!spec.enabled(&session, &json_params(&NodePlacementWorldZero { node: Id::new(999).expect("id") })));

        session
            .dispatch("node.placement.world_zero", &json_params(&NodePlacementWorldZero { node: panel }))
            .expect("zero a root-level translation");
        let world = session.project().world_placement(panel).expect("world placement");
        assert_eq!(world.translation(), model::Placement::IDENTITY.translation());
        assert_eq!(world.rotation(), turned.rotation());

        let error = session
            .dispatch("node.placement.world_zero", &json_params(&NodePlacementWorldZero { node: root }))
            .expect_err("the root has no placement");
        assert!(matches!(error, CommandError::Model(ProjectError::RootImmutable { .. })));
    }

    #[test]
    fn an_invalid_placement_batch_is_rejected_without_mutation() {
        let mut session = sample_session();
        let root = session.project().root().id();
        let panel = Id::new(2).expect("panel id");
        let missing = Id::new(999).expect("id");
        let moved = placement(10.0, 0.0, 0.0);
        let spec = CommandRegistry::new().get("node.placement.set_many").expect("registered");
        let revision = session.project().revision();

        let empty = NodePlacementSetMany { placements: Vec::new(), unmeasured: false };
        assert!(!spec.enabled(&session, &json_params(&empty)));
        assert!(session.dispatch("node.placement.set_many", &json_params(&empty)).is_err());

        let duplicate = NodePlacementSetMany {
            unmeasured: false,
            placements: vec![
                NodePlacement { node: panel, placement: moved },
                NodePlacement { node: panel, placement: moved },
            ],
        };
        assert!(!spec.enabled(&session, &json_params(&duplicate)));
        assert!(session.dispatch("node.placement.set_many", &json_params(&duplicate)).is_err());

        let with_root = NodePlacementSetMany {
            unmeasured: false,
            placements: vec![
                NodePlacement { node: panel, placement: moved },
                NodePlacement { node: root, placement: moved },
            ],
        };
        assert!(!spec.enabled(&session, &json_params(&with_root)));
        assert!(session.dispatch("node.placement.set_many", &json_params(&with_root)).is_err());

        let with_missing = NodePlacementSetMany {
            unmeasured: false,
            placements: vec![
                NodePlacement { node: panel, placement: moved },
                NodePlacement { node: missing, placement: moved },
            ],
        };
        assert!(!spec.enabled(&session, &json_params(&with_missing)));
        assert!(session.dispatch("node.placement.set_many", &json_params(&with_missing)).is_err());

        assert_eq!(session.project().revision(), revision);
        assert_eq!(session.project().panel(panel).expect("panel").placement(), Placement::IDENTITY);
    }

    #[test]
    fn node_command_enabled_checks_reject_invalid_selections() {
        let session = sample_session();
        let registry = CommandRegistry::new();
        let root = session.project().root().id();
        let panel = Id::new(2).expect("panel id");
        let drawer = Id::new(3).expect("assembly id");

        let create = registry.get("assembly.create").expect("registered");
        assert!(create.enabled(
            &session,
            &json_params(&AssemblyCreate { parent: root, name: "Box".to_owned(), placement: Placement::IDENTITY })
        ));
        assert!(!create.enabled(
            &session,
            &json_params(&AssemblyCreate {
                parent: Id::new(999).expect("id"),
                name: "Box".to_owned(),
                placement: Placement::IDENTITY,
            })
        ));

        let delete = registry.get("node.delete").expect("registered");
        assert!(delete.enabled(&session, &json_params(&NodeDelete { node: panel })));
        assert!(!delete.enabled(&session, &json_params(&NodeDelete { node: root })));

        let group = registry.get("node.group").expect("registered");
        assert!(group.enabled(&session, &json_params(&NodeGroup { nodes: vec![panel, drawer], name: "G".to_owned() })));
        assert!(!group.enabled(&session, &json_params(&NodeGroup { nodes: vec![panel], name: "G".to_owned() })));
        assert!(!group.enabled(&session, &json_params(&NodeGroup { nodes: vec![panel, panel], name: "G".to_owned() })));

        let ungroup = registry.get("node.ungroup").expect("registered");
        let mut session = session;
        let group_id = session
            .dispatch("node.group", &json_params(&NodeGroup { nodes: vec![panel, drawer], name: "Group".to_owned() }))
            .expect("group siblings")
            .created_id()
            .expect("group id");
        assert!(ungroup.enabled(&session, &json_params(&NodeUngroup { node: group_id })));
        assert!(!ungroup.enabled(&session, &json_params(&NodeUngroup { node: panel })));
        assert!(!ungroup.enabled(&session, &json_params(&NodeUngroup { node: drawer })));
        assert!(!ungroup.enabled(&session, &json_params(&NodeUngroup { node: root })));

        assert!(!registry.get("node.group").expect("registered").enabled(&session, &Value::Null));
    }

    #[test]
    fn origin_rebase_moves_the_origin_and_keeps_world_geometry_and_pivot() {
        let mut session = sample_session();
        let drawer = Id::new(3).expect("drawer id");
        let front = Id::new(4).expect("front id");
        let pivot = PivotLocal::new(
            Length::from_micrometres(1_500),
            Length::from_micrometres(-2_500),
            Length::from_micrometres(3_000),
        );
        session
            .dispatch("node.pivot.set", &json_params(&NodePivotSet { node: drawer, pivot }))
            .expect("author the pivot");
        let before_origin = session.project().origin_world(drawer).expect("world origin");
        let before_pivot = session.project().pivot_world(drawer).expect("world pivot");
        let before_front = session.project().world_placement(front).expect("front world");

        session
            .dispatch(
                "node.origin.rebase",
                &json_params(&NodeOriginRebase { node: drawer, strategy: FrameAnchor::CenterOfBounds }),
            )
            .expect("rebase the drawer origin");

        let after_origin = session.project().origin_world(drawer).expect("world origin");
        assert!((after_origin - before_origin).length() > 1.0, "the origin moved to the children's centre");
        assert!(
            (session.project().pivot_world(drawer).expect("world pivot") - before_pivot).length() < 1.0e-3,
            "the authored pivot_world is unchanged"
        );
        let after_front = session.project().world_placement(front).expect("front world");
        assert!(
            (after_front.translation() - before_front.translation()).length() < 1.0e-3
                && after_front.rotation().dot(before_front.rotation()).abs() > 1.0 - 1.0e-9,
            "re-basing a container moves no child in world space"
        );

        session.undo().expect("undo the rebase");
        assert_eq!(session.project().origin_world(drawer), Some(before_origin));
        assert_eq!(session.project().pivot_local(drawer), Some(pivot));
        session.undo().expect("undo the authored pivot");
        assert!(!session.can_undo(), "each operation is one undo entry");
    }

    #[test]
    fn a_nodes_own_picture_placement_is_one_command_and_one_undo_entry() {
        let mut session = sample_session();
        let panel = Id::new(2).expect("panel id");
        let drawer = Id::new(3).expect("drawer id");
        let root = session.project().root().id();
        let millimetres = |value: i64| Length::from_millimetres(value).expect("whole millimetres");
        let mapping =
            DecorMapping::new(millimetres(300), [millimetres(-40), millimetres(15)], Turns::ACROSS).expect("a mapping");

        session
            .dispatch("node.decor.set", &json_params(&NodeDecorSet { node: panel, mapping: Some(mapping) }))
            .expect("place the picture");
        assert_eq!(session.project().panel(panel).expect("the panel").decor(), Some(mapping));
        assert!(session.can_undo());

        session
            .dispatch("node.decor.set", &json_params(&NodeDecorSet { node: panel, mapping: None }))
            .expect("clear the placement");
        assert_eq!(session.project().panel(panel).expect("the panel").decor(), None, "the record's numbers return");

        session.undo().expect("undo the clearing");
        assert_eq!(session.project().panel(panel).expect("the panel").decor(), Some(mapping));
        session.undo().expect("undo the placement");
        assert_eq!(session.project().panel(panel).expect("the panel").decor(), None);
        assert!(!session.can_undo(), "each placement is exactly one undo entry");

        let registry = CommandRegistry::new();
        let set = registry.get("node.decor.set").expect("registered");
        assert!(set.enabled(&session, &json_params(&NodeDecorSet { node: panel, mapping: Some(mapping) })));
        assert!(!set.enabled(&session, &json_params(&NodeDecorSet { node: drawer, mapping: Some(mapping) })));
        assert!(!set.enabled(&session, &json_params(&NodeDecorSet { node: root, mapping: Some(mapping) })));
        let error = session
            .dispatch("node.decor.set", &json_params(&NodeDecorSet { node: drawer, mapping: Some(mapping) }))
            .expect_err("a container draws no surface");
        assert!(matches!(error, CommandError::Model(ProjectError::NodeHasNoDecor { id }) if id == drawer));

        // A mapping the document refuses never becomes a coordinate: the parse names the command.
        let revision = session.project().revision();
        let hostile = serde_json::json!({"node": panel, "mapping": {"scale": 0, "offset": [0, 0], "turns": 0}});
        let error = session.dispatch("node.decor.set", &hostile).expect_err("a scale that covers no board is refused");
        assert!(
            matches!(error, CommandError::InvalidParams { command, .. } if command == "node.decor.set"),
            "the refusal names the command and the field"
        );
        assert_eq!(session.project().revision(), revision, "a refused placement writes nothing");
    }

    #[test]
    fn a_panels_texture_direction_is_one_command_and_one_undo_entry() {
        // U183: the texture direction is panel data written in one revision and one undo entry; an
        // object, the root and an out-of-range angle are refused by name, and clearing returns to
        // the record's default.
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("the shelf");
        let drawer = Id::new(3).expect("the drawer");
        let root = session.project().root().id();
        let revision = session.project().revision();
        session
            .dispatch(
                "node.decor_direction.set",
                &json_params(&NodeDecorDirectionSet {
                    node: panel,
                    direction: Some(model::DecorDirection::AlongLength),
                }),
            )
            .expect("along the length");
        assert_eq!(
            session.project().panel(panel).and_then(model::Panel::decor_direction),
            Some(model::DecorDirection::AlongLength)
        );
        assert_eq!(session.project().revision().get(), revision.get() + 1, "one revision");
        session.undo().expect("one undo");
        assert_eq!(
            session.project().panel(panel).and_then(model::Panel::decor_direction),
            None,
            "one undo clears the direction"
        );

        let angled = model::DecorDirection::angle(units::Degrees::from_millidegrees(30_500)).expect("30.5 degrees");
        session
            .dispatch(
                "node.decor_direction.set",
                &json_params(&NodeDecorDirectionSet { node: panel, direction: Some(angled) }),
            )
            .expect("an angle");
        assert_eq!(session.project().panel(panel).and_then(model::Panel::decor_direction), Some(angled));

        let registry = CommandRegistry::new();
        let command = registry.get("node.decor_direction.set").expect("node.decor_direction.set is registered");
        assert!(command.enabled(
            &session,
            &json_params(&NodeDecorDirectionSet { node: panel, direction: Some(model::DecorDirection::AlongWidth) })
        ));
        assert!(!command.enabled(
            &session,
            &json_params(&NodeDecorDirectionSet { node: drawer, direction: Some(model::DecorDirection::AlongWidth) })
        ));
        assert!(!command.enabled(&session, &json_params(&NodeDecorDirectionSet { node: root, direction: None })));
        let error = session
            .dispatch(
                "node.decor_direction.set",
                &json_params(&NodeDecorDirectionSet {
                    node: drawer,
                    direction: Some(model::DecorDirection::AlongWidth),
                }),
            )
            .expect_err("an object carries no texture direction");
        let message = error.to_string();
        assert!(message.contains("texture direction") && message.contains(&drawer.to_string()), "{message}");

        let bad = serde_json::json!({"node": panel, "direction": {"angle": 360000}});
        let error = session.dispatch("node.decor_direction.set", &bad).expect_err("a full turn is out of range");
        let message = error.to_string();
        assert!(message.contains("360000") && message.contains("360"), "{message}");

        session
            .dispatch("node.decor_direction.set", &serde_json::json!({"node": panel, "direction": null}))
            .expect("clearing is one command");
        assert_eq!(session.project().panel(panel).and_then(model::Panel::decor_direction), None);
    }

    #[test]
    fn a_nodes_render_material_slot_is_one_command_and_one_undo_entry() {
        let mut project = sample_project();
        let root = project.root().id();
        let object = project
            .add_object(
                root,
                "Cube",
                Placement::IDENTITY,
                Geometry::mesh(testkit::cube_mesh(testkit::millimetres(100))),
            )
            .expect("a mesh object beside the sample nodes");
        let mut session = Session::with_directory(project, sample_catalog());
        let panel = Id::new(2).expect("panel id");
        let drawer = Id::new(3).expect("drawer id");
        let oak = MaterialRef::new(1).expect("a non-zero material");

        session
            .dispatch(
                "node.material.set",
                &json_params(&NodeMaterialSet { node: panel, material: Some(oak), finish: None }),
            )
            .expect("the panel wears the record");
        assert_eq!(session.project().panel(panel).expect("the panel").render_material(), Some(oak));
        assert!(session.can_undo());

        session
            .dispatch(
                "node.material.set",
                &json_params(&NodeMaterialSet { node: object, material: Some(oak), finish: None }),
            )
            .expect("an object wears the record too");
        assert_eq!(session.project().object(object).expect("the object").render_material(), Some(oak));

        session
            .dispatch("node.material.set", &json_params(&NodeMaterialSet { node: panel, material: None, finish: None }))
            .expect("the slot is cleared");
        assert_eq!(
            session.project().panel(panel).expect("the panel").render_material(),
            None,
            "a cleared panel keeps no material"
        );

        session.undo().expect("undo the clearing");
        assert_eq!(session.project().panel(panel).expect("the panel").render_material(), Some(oak));
        session.undo().expect("undo the object's slot");
        assert_eq!(session.project().object(object).expect("the object").render_material(), None);
        session.undo().expect("undo the panel's slot");
        assert_eq!(session.project().panel(panel).expect("the panel").render_material(), None);
        assert!(!session.can_undo(), "each assignment is exactly one undo entry");

        // A record the workshop's library does not hold is kept: the scene travels with its numbers
        // and the frame draws the placeholder tone (ADR 0245).
        assert_eq!(session.materials().len(), 0, "the fixture has no library");
        session
            .dispatch(
                "node.material.set",
                &json_params(&NodeMaterialSet { node: panel, material: Some(oak), finish: None }),
            )
            .expect("an unknown reference is stored, not refused");
        assert_eq!(session.project().panel(panel).expect("the panel").render_material(), Some(oak));

        let registry = CommandRegistry::new();
        let set = registry.get("node.material.set").expect("registered");
        assert!(
            set.enabled(&session, &json_params(&NodeMaterialSet { node: panel, material: Some(oak), finish: None }))
        );
        assert!(
            !set.enabled(&session, &json_params(&NodeMaterialSet { node: drawer, material: Some(oak), finish: None }))
        );
        assert!(
            !set.enabled(&session, &json_params(&NodeMaterialSet { node: root, material: Some(oak), finish: None }))
        );
        let error = session
            .dispatch(
                "node.material.set",
                &json_params(&NodeMaterialSet { node: drawer, material: Some(oak), finish: None }),
            )
            .expect_err("a container draws no surface");
        assert!(matches!(error, CommandError::Model(ProjectError::NodeHasNoMaterial { id }) if id == drawer));

        // Zero is not a material, and a refused slot writes nothing.
        let revision = session.project().revision();
        let error = session
            .dispatch("node.material.set", &serde_json::json!({"node": panel, "material": 0}))
            .expect_err("zero is not a material");
        assert!(
            matches!(error, CommandError::InvalidParams { command, .. } if command == "node.material.set"),
            "the refusal names the command"
        );
        assert_eq!(session.project().revision(), revision, "a refused slot writes nothing");

        // O18: a finish rides beside the base and composes into one appearance; a finish with no
        // base is refused by name, and clearing the base clears the finish with it.
        let finish = MaterialRef::new(9).expect("a finish material");
        session
            .dispatch(
                "node.material.set",
                &json_params(&NodeMaterialSet { node: panel, material: Some(oak), finish: Some(finish) }),
            )
            .expect("a panel wears a base and a finish");
        assert_eq!(session.project().panel(panel).expect("the panel").render_material(), Some(oak));
        assert_eq!(session.project().panel(panel).expect("the panel").render_finish(), Some(finish));
        assert!(session.can_undo(), "the composed assignment is one undo entry");
        let refused = session
            .dispatch(
                "node.material.set",
                &json_params(&NodeMaterialSet { node: panel, material: None, finish: Some(finish) }),
            )
            .expect_err("a finish with no base has nothing to sit on");
        assert!(
            matches!(refused, CommandError::Model(ProjectError::FinishWithoutBase { id, finish: f }) if id == panel && f == finish),
            "{refused:?}"
        );
        assert!(
            !registry
                .get("node.material.set")
                .expect("registered")
                .enabled(&session, &serde_json::json!({"node": panel, "finish": finish})),
            "the command is disabled for a finish with no base"
        );
        session
            .dispatch("node.material.set", &json_params(&NodeMaterialSet { node: panel, material: None, finish: None }))
            .expect("clearing the base clears the finish too");
        assert_eq!(session.project().panel(panel).expect("the panel").render_appearance(), None);
    }

    #[test]
    fn thirty_bases_and_five_finishes_compose_one_surface_each_over_thirty_five_records() {
        use materials::{Base, Coat, Library, Material, MaterialId};
        let base_material = |id: u32| {
            materials::Material::of_base(
                MaterialId::new(id).expect("id"),
                format!("Base {id}"),
                Base::matte([0.5, 0.4, 0.3]).expect("a board"),
            )
            .expect("a record")
        };
        let finish_material = |id: u32| {
            Material::new(
                MaterialId::new(id).expect("id"),
                format!("Finish {id}"),
                None,
                Some(Coat::glossed(90.0).expect("a coat")),
            )
            .expect("a record")
        };
        let records: Vec<Material> = (1..=30).map(base_material).chain((31..=35).map(finish_material)).collect();
        assert_eq!(records.len(), 35, "thirty bases and five finishes");
        let session = Session::new(sample_project()).with_materials(Library::new(records).expect("a library"));

        let mut composed = 0usize;
        let mut seen = std::collections::BTreeSet::new();
        for base in 1..=30u32 {
            for finish in 31..=35u32 {
                let appearance = model::Appearance::new(
                    MaterialRef::new(base).expect("a base"),
                    Some(MaterialRef::new(finish).expect("a finish")),
                );
                let surface = session.resolve_material(appearance).expect("a composition");
                assert!(surface.coat().is_some(), "the finish supplies the coat of every pair");
                assert!(seen.insert((base, finish)), "each pair is one surface of its own");
                composed += 1;
            }
        }
        assert_eq!(composed, 150, "thirty by five surfaces from thirty-five records, never a matrix of records");
        assert_eq!(seen.len(), 150);
    }

    #[test]
    fn a_wrong_half_is_refused_by_the_record_it_names() {
        use materials::{Base, Coat, Library, Material, MaterialId};
        let base = Material::of_base(
            MaterialId::new(1).expect("id"),
            "Veneer oak",
            Base::matte([0.6, 0.45, 0.25]).expect("a bail"),
        )
        .expect("a base");
        let finish = Material::new(
            MaterialId::new(2).expect("id"),
            "Lacquer 90",
            None,
            Some(Coat::glossed(90.0).expect("a coat")),
        )
        .expect("a finish");
        let session = Session::new(sample_project()).with_materials(Library::new([base, finish]).expect("a library"));
        let veneer = MaterialRef::new(1).expect("a material");
        let lacquer = MaterialRef::new(2).expect("a material");

        let base_is_finish = session
            .resolve_material(model::Appearance::new(lacquer, None))
            .expect_err("a finish used as a base has no base group");
        let text = base_is_finish.to_string();
        assert!(text.contains("Lacquer 90") && text.contains("material 2"), "{text}");

        let finish_has_no_coat = session
            .resolve_material(model::Appearance::new(veneer, Some(veneer)))
            .expect_err("a base used as a finish has no coat");
        let text = finish_has_no_coat.to_string();
        assert!(text.contains("Veneer oak") && text.contains("material 1"), "{text}");

        let missing = MaterialRef::new(9).expect("a material");
        let missing_finish = session
            .resolve_material(model::Appearance::new(veneer, Some(missing)))
            .expect_err("a finish the library does not hold is named");
        let text = missing_finish.to_string();
        assert!(text.contains("material 9"), "{text}");
    }

    #[test]
    fn pivot_commands_edit_one_value_and_one_undo_entry() {
        let mut session = sample_session();
        let drawer = Id::new(3).expect("drawer id");
        let root = session.project().root().id();
        let pivot = PivotLocal::new(
            Length::from_micrometres(1_500),
            Length::from_micrometres(-2_500),
            Length::from_micrometres(3_000),
        );

        session.dispatch("node.pivot.set", &json_params(&NodePivotSet { node: drawer, pivot })).expect("set pivot");
        assert_eq!(session.project().pivot_local(drawer), Some(pivot));
        assert!(session.can_undo());

        session.dispatch("node.pivot.center", &json_params(&NodePivotCenter { node: drawer })).expect("center pivot");
        assert_eq!(
            session.project().pivot_local(drawer),
            Some(PivotLocal::new(
                Length::from_micrometres(350_000),
                Length::from_micrometres(250_000),
                Length::from_micrometres(9_000),
            ))
        );

        session.undo().expect("undo centring");
        assert_eq!(session.project().pivot_local(drawer), Some(pivot));
        session.undo().expect("undo set");
        // The drawer was built with children but a container is born at its own origin; the centre
        // is what `node.pivot.center` writes, not a default.
        assert_eq!(session.project().pivot_local(drawer), Some(PivotLocal::ZERO));
        assert!(!session.can_undo(), "each pivot edit is exactly one undo entry");

        let registry = CommandRegistry::new();
        let set = registry.get("node.pivot.set").expect("registered");
        let center = registry.get("node.pivot.center").expect("registered");
        assert!(set.enabled(&session, &json_params(&NodePivotSet { node: drawer, pivot })));
        assert!(!set.enabled(&session, &json_params(&NodePivotSet { node: root, pivot })));
        assert!(center.enabled(&session, &json_params(&NodePivotCenter { node: drawer })));
        assert!(!center.enabled(&session, &json_params(&NodePivotCenter { node: root })));

        let error = session
            .dispatch("node.pivot.set", &json_params(&NodePivotSet { node: root, pivot }))
            .expect_err("the root has no pivot");
        assert!(matches!(error, CommandError::Model(ProjectError::RootImmutable { .. })));

        // A panel's pivot is derived from its base corner, so neither command authors one.
        let panel = Id::new(2).expect("panel id");
        let revision = session.project().revision();
        assert!(!set.enabled(&session, &json_params(&NodePivotSet { node: panel, pivot })));
        assert!(!center.enabled(&session, &json_params(&NodePivotCenter { node: panel })));
        let error = session
            .dispatch("node.pivot.set", &json_params(&NodePivotSet { node: panel, pivot }))
            .expect_err("a panel pivot is derived");
        assert!(matches!(error, CommandError::Model(ProjectError::PanelPivotIsDerived { panel: id }) if id == panel));
        let error = session
            .dispatch("node.pivot.center", &json_params(&NodePivotCenter { node: panel }))
            .expect_err("a panel pivot is derived");
        assert!(matches!(error, CommandError::Model(ProjectError::PanelPivotIsDerived { panel: id }) if id == panel));
        assert_eq!(session.project().pivot_local(panel), Some(PivotLocal::ZERO));
        assert_eq!(session.project().revision(), revision, "the refused commands change nothing");
    }
    /// The sample shelf (id 2) classed as `code`, in a session whose root has no class.
    fn classed_shelf(code: &str) -> (Session, Id) {
        let mut session = sample_session();
        let shelf = Id::new(2).expect("id");
        let class: ClassCode = code.parse().expect("a class code");
        session
            .dispatch(
                "node.property.set",
                &json_params(&NodePropertySet {
                    node: shelf,
                    key: SYSTEM_CLASS.to_owned(),
                    value: PropertyValue::class(class),
                }),
            )
            .expect("assign the class");
        (session, shelf)
    }

    fn resize_request(panel: Id, length_mm: i64, width_mm: i64) -> Value {
        let nominal_size = model::PanelNominalSize::new(
            Length::from_millimetres(length_mm).expect("length"),
            Length::from_millimetres(width_mm).expect("width"),
        )
        .expect("a valid size");
        json_params(&PanelResize { panel, nominal_size })
    }

    #[test]
    fn a_worktop_resizes_by_length_only() {
        let (mut session, panel) = classed_shelf("20.01");
        let registry = CommandRegistry::new();
        let resize = registry.get("panel.resize").expect("panel.resize is registered");
        let revision = session.project().revision();

        let longer = resize_request(panel, 900, 500);
        assert!(resize.enabled(&session, &longer), "a worktop grows along its length");
        session.dispatch("panel.resize", &longer).expect("resize along the length");
        assert_eq!(
            session.project().panel(panel).expect("panel").nominal_size().length(),
            Length::from_millimetres(900).expect("length")
        );

        let wider = resize_request(panel, 900, 600);
        assert!(!resize.enabled(&session, &wider), "a worktop never stretches across its width");
        let error = session.dispatch("panel.resize", &wider).expect_err("the width is fixed");
        assert!(matches!(
            error,
            CommandError::ClassRefused { command: "panel.resize", refusal: ClassRefusal::Dimension(Dimension::Width) }
        ));
        assert_eq!(
            session.project().panel(panel).expect("panel").nominal_size().width(),
            Length::from_millimetres(500).expect("width"),
            "the refused resize changes nothing"
        );
        assert!(session.project().revision() > revision);
    }

    #[test]
    fn changing_the_class_flips_the_same_resize_command() {
        let (mut session, panel) = classed_shelf("10.11");
        let registry = CommandRegistry::new();
        let resize = registry.get("panel.resize").expect("panel.resize is registered");
        let wider = resize_request(panel, 700, 600);
        assert!(resize.enabled(&session, &wider), "a horizontal panel resizes freely");
        session.dispatch("panel.resize", &wider).expect("widen the shelf");

        let class: ClassCode = "20.01".parse().expect("the worktop code");
        session
            .dispatch(
                "node.property.set",
                &json_params(&NodePropertySet {
                    node: panel,
                    key: SYSTEM_CLASS.to_owned(),
                    value: PropertyValue::class(class),
                }),
            )
            .expect("reclass the same panel");
        let even_wider = resize_request(panel, 700, 700);
        assert!(!resize.enabled(&session, &even_wider), "the same command now refuses the width");
        assert!(matches!(
            session.dispatch("panel.resize", &even_wider).expect_err("the width is fixed"),
            CommandError::ClassRefused { command: "panel.resize", .. }
        ));
    }

    #[test]
    fn a_hinge_offers_no_resize_and_no_banding() {
        let (mut session, hinge) = classed_shelf("50.02.01");
        let registry = CommandRegistry::new();
        let revision = session.project().revision();

        let resize = registry.get("panel.resize").expect("panel.resize is registered");
        let bigger = resize_request(hinge, 800, 500);
        assert!(!resize.enabled(&session, &bigger), "a hinge is never resized");
        assert!(matches!(
            session.dispatch("panel.resize", &bigger).expect_err("a hinge keeps its size"),
            CommandError::ClassRefused { command: "panel.resize", refusal: ClassRefusal::Dimension(_) }
        ));

        let band = registry.get("panel.edge_banding.set").expect("edge banding is registered");
        let params = json_params(&PanelEdgeBandingSet {
            panel: hinge,
            edge: RectEdge::Top.id(),
            material: sample_edge_material_id(),
            included_in_size: false,
        });
        assert!(!band.enabled(&session, &params), "a fitting is never banded");
        assert!(matches!(
            session.dispatch("panel.edge_banding.set", &params).expect_err("no banding on a hinge"),
            CommandError::ClassRefused { command: "panel.edge_banding.set", refusal: ClassRefusal::Operation(_) }
        ));
        assert_eq!(session.project().revision(), revision, "the refused commands change nothing");
    }

    #[test]
    fn a_class_without_cutouts_refuses_a_cutout_and_every_panel_takes_one() {
        // T21, the owner's ruling of 2026-12-13: every panel admits a cutout. The rail is a rod and
        // not a board, so it still refuses one — and it is drilled, which its own row says.
        let registry = CommandRegistry::new();
        let add = registry.get("panel.machining.add").expect("machining add is registered");
        let (mut session, rail) = classed_shelf("20.06");
        let shape = CutoutShape::Rectangle(sample_cutout_rect());
        let params = json_params(&cutout_request(rail, shape, CutoutDepth::Through, FaceSide::A));
        assert!(!add.enabled(&session, &params), "a hanging rail admits no cutout");
        assert!(matches!(
            session.dispatch("panel.machining.add", &params).expect_err("no cutout in a rail"),
            CommandError::ClassRefused { command: "panel.machining.add", refusal: ClassRefusal::Operation(_) }
        ));

        for code in ["20.01", "20.02", "20.07", "10.10", "10.11", "10.12"] {
            let (mut session, panel) = classed_shelf(code);
            let params = json_params(&cutout_request(
                panel,
                CutoutShape::Rectangle(sample_cutout_rect()),
                CutoutDepth::Through,
                FaceSide::A,
            ));
            assert!(add.enabled(&session, &params), "{code} takes a cutout");
            session.dispatch("panel.machining.add", &params).unwrap_or_else(|error| panic!("{code}: {error}"));
        }
    }

    #[test]
    fn any_panel_takes_a_fastener_line_and_still_refuses_a_cut_it_does_not_admit() {
        // X150, the owner's rule: a shelf pin goes into glass as into a board, so a fastener line is
        // not the panel class's to refuse — it places a fitting whose own class says where it sits.
        // A cut the class does not admit is still refused.
        let registry = CommandRegistry::new();
        let add = registry.get("panel.machining.add").expect("machining add is registered");
        for code in ["10.11", "10.14"] {
            let (mut session, panel) = classed_shelf(code);
            let request = PanelMachiningAdd {
                panel,
                anchor: MachiningAnchor::edge(model::EdgeRef::Rect { edge: EdgeId::new(1).expect("an edge") }),
                params: MachiningParams::Fasten(model::Fastening::new(model::ItemId::FIRST, model::FastenSpan::Whole)),
            };
            let params = json_params(&request);
            assert!(add.enabled(&session, &params), "{code} may take a fastener line");
            session
                .dispatch("panel.machining.add", &params)
                .unwrap_or_else(|error| panic!("{code} may take a fastener line: {error}"));
            let shelf = session.project().panel(panel).expect("the panel");
            assert_eq!(shelf.machining().len(), 1, "{code} keeps the line");
            assert!(shelf.machining().iter().any(|record| record.params().kind() == model::MachiningKind::Fasten));
        }

        // A rod still refuses the cut its class does not admit (T21 gave every board a cutout).
        let (mut session, rail) = classed_shelf("20.06");
        let cutout = json_params(&cutout_request(
            rail,
            CutoutShape::Rectangle(sample_cutout_rect()),
            CutoutDepth::Through,
            FaceSide::A,
        ));
        assert!(!add.enabled(&session, &cutout), "a hanging rail admits no cutout");
        assert!(matches!(
            session.dispatch("panel.machining.add", &cutout).expect_err("no cutout in a rail"),
            CommandError::ClassRefused { command: "panel.machining.add", refusal: ClassRefusal::Operation(_) }
        ));
    }

    #[test]
    fn mounting_checks_the_host_class_on_assignment() {
        let mut session = sample_session();
        let drawer = Id::new(3).expect("drawer id");
        let front = Id::new(4).expect("front id");
        let worktop: ClassCode = "20.01".parse().expect("the worktop code");
        session
            .dispatch(
                "node.property.set",
                &json_params(&NodePropertySet {
                    node: drawer,
                    key: SYSTEM_CLASS.to_owned(),
                    value: PropertyValue::class(worktop),
                }),
            )
            .expect("class the host");

        let hinge: ClassCode = "50.02".parse().expect("the cup hinge code");
        let refused = json_params(&NodePropertySet {
            node: front,
            key: SYSTEM_CLASS.to_owned(),
            value: PropertyValue::class(hinge),
        });
        let registry = CommandRegistry::new();
        let set = registry.get("node.property.set").expect("property set is registered");
        assert!(!set.enabled(&session, &refused), "a hinge does not sit in a worktop");
        assert!(matches!(
            session.dispatch("node.property.set", &refused).expect_err("a hinge does not sit in a worktop"),
            CommandError::ClassRefused { command: "node.property.set", refusal: ClassRefusal::Host { host } } if host == worktop
        ));

        let sink: ClassCode = "60.01".parse().expect("the sink code");
        let allowed = json_params(&NodePropertySet {
            node: front,
            key: SYSTEM_CLASS.to_owned(),
            value: PropertyValue::class(sink),
        });
        assert!(set.enabled(&session, &allowed), "a sink sits in a worktop");
        session.dispatch("node.property.set", &allowed).expect("assign the sink");
    }

    #[test]
    fn a_hanging_rail_is_classed_in_the_wardrobe_it_hangs_in() {
        // The rail's host was the table's old `10.02`, a code no row carried, so `is_hosted_in`
        // answered false for every container and a workshop could not class its own rail (X144).
        let (mut project, product) = sample_product_project();
        let wardrobe: ClassCode = "10.01.03".parse().expect("the tall cabinet code");
        project
            .set_property(product, SYSTEM_CLASS, PropertyValue::class(wardrobe))
            .expect("a product with an envelope takes the tall cabinet class");
        let mut session = Session::with_directory(project, sample_catalog());
        let request = PanelCreate { parent: product, ..panel_create(&session, "Rail") };
        let rail = session
            .dispatch("panel.create", &json_params(&request))
            .expect("a panel in the wardrobe")
            .created_id()
            .expect("a panel id");

        let rail_class: ClassCode = "20.06".parse().expect("the rail code");
        let set = json_params(&NodePropertySet {
            node: rail,
            key: SYSTEM_CLASS.to_owned(),
            value: PropertyValue::class(rail_class),
        });
        session.dispatch("node.property.set", &set).expect("a rail hangs in a wardrobe");
        assert_eq!(session.project().class(rail), Some(rail_class));
    }

    /// A cabinet group holding panels, a nested drawer with a body, two path objects and a micro
    /// mesh, on top of the sample project's own shelf and drawer.
    struct Cabinet {
        group: Id,
        nested: Id,
        outer_panel: Id,
        inner_panel: Id,
        body: Id,
        path_a: Id,
        path_b: Id,
        micro: Id,
    }

    fn cabinet_session() -> (Session, Cabinet) {
        let p = |value: i64| Length::from_millimetres(value).expect("a length");
        let mut project = sample_project();
        let root = project.root().id();
        let group = project.add_component(root, "Cabinet", Placement::IDENTITY).expect("a group");
        let nested = project.add_component(group, "Drawer", Placement::IDENTITY).expect("a nested group");
        let size = PanelNominalSize::new(p(200), p(100)).expect("a panel size");
        let outer_panel = project.add_panel(group, "Side", size, None, p(18), Placement::IDENTITY).expect("a panel");
        let inner_panel = project.add_panel(nested, "Door", size, None, p(18), Placement::IDENTITY).expect("a panel");
        let cuboid = Mesh::cuboid([p(0); 3], [p(100), p(80), p(60)]).expect("a box");
        let body = project.add_object(nested, "Body", Placement::IDENTITY, Geometry::mesh(cuboid)).expect("a body");
        let closed = Path::rectangle([p(0), p(0)], [p(100), p(50)]).expect("a closed rectangle");
        let path_a = project.add_object(group, "Outline", Placement::IDENTITY, Geometry::Path(closed)).expect("a path");
        let open = Path::polyline(vec![[p(0), p(0)], [p(100), p(0)]], false).expect("an open line");
        let path_b = project.add_object(group, "Line", Placement::IDENTITY, Geometry::Path(open)).expect("a path");
        let triangle = Mesh::new(vec![[p(0), p(0), p(0)], [p(3), p(0), p(0)], [p(0), p(2), p(0)]], vec![vec![0, 1, 2]])
            .expect("a triangle");
        let micro = project.add_object(group, "Shard", Placement::IDENTITY, Geometry::mesh(triangle)).expect("a shard");
        let session = Session::with_directory(project, sample_catalog());
        (session, Cabinet { group, nested, outer_panel, inner_panel, body, path_a, path_b, micro })
    }

    #[test]
    fn a_cutaway_flag_is_one_command_one_undo_and_survives_the_scene() {
        let mut session = sample_session();
        let shelf = Id::new(2).expect("the shelf");
        let revision = session.project().revision();
        let outcome = session
            .dispatch("node.cutaway.set", &json_params(&NodeCutawaySet { node: shelf, cutaway: true }))
            .expect("the flag is written");
        assert_eq!(outcome, CommandOutcome::changed());
        assert!(session.project().cutaway(shelf), "the wall carries the saved flag");
        assert_eq!(session.project().revision().get(), revision.get() + 1, "one revision");
        session.undo().expect("one undo");
        assert!(!session.project().cutaway(shelf), "one undo takes the flag back");
        session.redo().expect("redo");
        assert!(session.project().cutaway(shelf));

        // A room group carries the flag too; the root and a node without a box are refused.
        let root = session.project().root().id();
        let group = session
            .dispatch(
                "assembly.create",
                &json_params(&AssemblyCreate { parent: root, name: "Room".to_owned(), placement: Placement::IDENTITY }),
            )
            .expect("a room group")
            .created_id()
            .expect("an id");
        let registry = CommandRegistry::new();
        let cutaway = registry.get(NODE_CUTAWAY_SET_ID).expect("node.cutaway.set is registered");
        assert!(cutaway.enabled(&session, &json_params(&NodeCutawaySet { node: group, cutaway: true })));
        assert!(!cutaway.enabled(&session, &json_params(&NodeCutawaySet { node: root, cutaway: true })));
        assert!(
            !cutaway
                .enabled(&session, &json_params(&NodeCutawaySet { node: Id::new(999).expect("id"), cutaway: true }))
        );
        session
            .dispatch("node.cutaway.set", &json_params(&NodeCutawaySet { node: group, cutaway: true }))
            .expect("a room group is a wall holder");
        assert!(session.project().cutaway(group));
        let error = session
            .dispatch("node.cutaway.set", &json_params(&NodeCutawaySet { node: root, cutaway: true }))
            .expect_err("the root is not a wall");
        assert!(error.to_string().contains("not a wall panel"), "{error}");
    }

    #[test]
    fn a_material_selector_paints_a_cabinet_group_in_one_undo() {
        let (mut session, ids) = cabinet_session();
        let base = MaterialRef::new(1_000_001).expect("a material");
        let finish = MaterialRef::new(1_000_002).expect("a finish");
        let before = session.project().revision();
        let request = NodeMaterialSetMany {
            selector: NodeSelector { group: Some(ids.group), ..NodeSelector::default() },
            material: Some(base),
            finish: Some(finish),
        };
        let outcome = session
            .dispatch(NODE_MATERIAL_SET_MANY_ID, &json_params(&request))
            .expect("the selector paints the cabinet");
        assert_eq!(outcome, CommandOutcome::changed());
        let project = session.project();
        assert_eq!(project.revision().get(), before.get() + 1, "one revision for the whole group");
        let wanted = Appearance::new(base, Some(finish));
        for id in [ids.outer_panel, ids.inner_panel, ids.body, ids.path_a, ids.path_b, ids.micro] {
            let appearance = match project.node(id) {
                Some(model::Node::Panel(panel)) => panel.render_appearance(),
                Some(model::Node::Object(object)) => object.render_appearance(),
                _ => None,
            };
            assert_eq!(appearance, Some(wanted), "node {id} wears base and finish");
        }
        assert_eq!(project.node_render_material(ids.group), None, "a container draws no surface");
        assert_eq!(
            project.node_render_material(Id::new(2).expect("the shelf")),
            None,
            "a node outside the group is untouched"
        );
        session.undo().expect("one undo");
        let project = session.project();
        for id in [ids.outer_panel, ids.inner_panel, ids.body, ids.path_a, ids.path_b, ids.micro] {
            assert_eq!(project.node_render_material(id), None, "one undo takes the paint back: {id}");
        }

        session.dispatch(NODE_MATERIAL_SET_MANY_ID, &json_params(&request)).expect("paint again");
        let clear = NodeMaterialSetMany { selector: request.selector.clone(), material: None, finish: None };
        session.dispatch(NODE_MATERIAL_SET_MANY_ID, &json_params(&clear)).expect("the selector clears the slot");
        assert_eq!(session.project().node_render_material(ids.outer_panel), None, "a bare selector clears it");
    }

    /// A catalogue with two panel-edge records — 0.5 mm and 2.0 mm — and a 250 mm band that empties
    /// a 500 mm panel width when it covers both opposing edges.
    fn two_band_catalogue() -> catalog::Catalogue {
        let millimetres = |value: i64| Length::from_micrometres(value * 1_000);
        catalog::Starter::new()
            .board("chipboard", 1, "Chipboard", "chipboard", millimetres(18))
            .decor("white")
            .banding(101, "Half millimetre edge", "abs", Length::from_micrometres(500), millimetres(22))
            .decor("white")
            .banding(102, "Two millimetre edge", "abs", millimetres(2), millimetres(22))
            .decor("white")
            .banding(103, "Wide edge", "abs", millimetres(250), millimetres(22))
            .decor("white")
            .currency(catalog::Currency::new("RUB", 100).ok())
            .catalogue()
            .expect("the two-band package is valid")
    }

    /// A session whose root holds two body panels and two facade panels; the shelf carries one
    /// legacy band on its bottom edge.
    fn body_and_facade_session() -> (Session, Id, Id, Id, Id) {
        let mut session = Session::with_directory(sample_project(), two_band_catalogue());
        let shelf = Id::new(2).expect("the shelf");
        let front = Id::new(4).expect("the front");
        session
            .dispatch("panel.rename", &json_params(&PanelRename { panel: shelf, name: "Body shelf".to_owned() }))
            .expect("rename the shelf");
        session
            .dispatch("panel.rename", &json_params(&PanelRename { panel: front, name: "Facade front".to_owned() }))
            .expect("rename the front");
        let side = session
            .dispatch("panel.create", &json_params(&panel_create(&session, "Body side")))
            .expect("create a body panel")
            .created_id()
            .expect("a panel id");
        let door = session
            .dispatch("panel.create", &json_params(&panel_create(&session, "Facade door")))
            .expect("create a facade panel")
            .created_id()
            .expect("a panel id");
        let legacy = PanelEdgeBandingSet {
            panel: shelf,
            edge: RectEdge::Bottom.id(),
            material: model::ItemId::new(testkit::SAMPLE_PACKAGE, 102).expect("the legacy band"),
            included_in_size: false,
        };
        session.dispatch("panel.edge_banding.set", &json_params(&legacy)).expect("a legacy band");
        (session, shelf, side, front, door)
    }

    #[test]
    fn the_edge_banding_selector_bands_a_matched_panel_set_in_one_undo() {
        let (mut session, shelf, side, front, door) = body_and_facade_session();
        let half_mm = Length::from_micrometres(500);
        let two_mm = Length::from_millimetres(2).expect("2 mm");
        let thin = model::ItemId::new(testkit::SAMPLE_PACKAGE, 101).expect("the 0.5 mm record");
        let thick = model::ItemId::new(testkit::SAMPLE_PACKAGE, 102).expect("the 2.0 mm record");
        let wide = model::ItemId::new(testkit::SAMPLE_PACKAGE, 103).expect("the wide record");
        let body = NodeSelector { name: Some("body".to_owned()), ..NodeSelector::default() };
        let facade = NodeSelector { name: Some("facade".to_owned()), ..NodeSelector::default() };
        let before = session.project().revision();

        // A band that would empty one matched panel's core refuses the whole command and writes
        // nothing: the shelf comes first, and its third edge is the one that pushes the core under
        // zero, so the refusal names both the panel and the edge.
        let wide_request = PanelEdgeBandingSetMany {
            selector: body.clone(),
            material: wide,
            included_in_size: true,
            edges: EdgeRule::All,
        };
        let registry = CommandRegistry::new();
        let spec = registry.get("panel.edge_banding.set_many").expect("registered");
        assert!(!spec.enabled(&session, &json_params(&wide_request)), "the emptying band is not offered");
        let error = session
            .dispatch("panel.edge_banding.set_many", &json_params(&wide_request))
            .expect_err("the wide band empties the shelf's core");
        assert!(
            matches!(
                error,
                CommandError::Model(ProjectError::BandingEmptiesCore { panel, segment: SegmentSource::Edge(edge) })
                    if panel == shelf && edge == RectEdge::Top.id()
            ),
            "the refusal names the panel and the edge: {error}"
        );
        assert_eq!(session.project().revision(), before, "a refused batch bumps no revision");
        assert!(session.project().panel(side).expect("side").edge_banding().is_empty(), "nothing was written");
        let shelf_panel = session.project().panel(shelf).expect("shelf");
        assert_eq!(shelf_panel.edge_banding().len(), 1, "the shelf keeps only its legacy band");
        assert_eq!(shelf_panel.edge_banding()[0].material(), thick);

        // The body panels take the 0.5 mm record on every rectangle edge in one revision.
        let body_request =
            PanelEdgeBandingSetMany { selector: body, material: thin, included_in_size: true, edges: EdgeRule::All };
        assert!(spec.enabled(&session, &json_params(&body_request)));
        let outcome = session
            .dispatch("panel.edge_banding.set_many", &json_params(&body_request))
            .expect("the body panels take the thin band");
        assert_eq!(outcome, CommandOutcome::changed());
        assert_eq!(session.project().revision().get(), before.get() + 1, "one revision for the matched set");
        for id in [shelf, side] {
            let panel = session.project().panel(id).expect("body panel");
            let edges: Vec<u32> = panel.edge_banding().iter().map(|band| band.edge().get()).collect();
            assert_eq!(edges, vec![1, 2, 3, 4], "every rectangle edge is banded on {id}");
            for band in panel.edge_banding() {
                assert_eq!(band.material(), thin, "the catalogue record's id is stored");
                assert_eq!(band.last_known_thickness(), half_mm, "the catalogue thickness resolves on {id}");
                assert!(band.included_in_size());
            }
            let geometry = panel.geometry_with_fallbacks().expect("banded geometry");
            assert_eq!(geometry.core_length(), Length::from_micrometres(699_000), "length less two 0.5 mm bands");
            assert_eq!(geometry.core_width(), Length::from_micrometres(499_000), "width less two 0.5 mm bands");
        }
        assert!(session.project().panel(front).expect("front").edge_banding().is_empty(), "facades untouched");
        assert!(session.project().panel(door).expect("door").edge_banding().is_empty(), "facades untouched");

        // The facade panels take the 2.0 mm record the same way.
        let facade_request =
            PanelEdgeBandingSetMany { selector: facade, material: thick, included_in_size: true, edges: EdgeRule::All };
        session
            .dispatch("panel.edge_banding.set_many", &json_params(&facade_request))
            .expect("the facade panels take the thick band");
        assert_eq!(session.project().revision().get(), before.get() + 2, "one revision for the second set");
        for id in [front, door] {
            let panel = session.project().panel(id).expect("facade panel");
            assert_eq!(panel.edge_banding().len(), 4, "every rectangle edge is banded on {id}");
            for band in panel.edge_banding() {
                assert_eq!(band.material(), thick);
                assert_eq!(band.last_known_thickness(), two_mm, "the catalogue thickness resolves on {id}");
            }
            let geometry = panel.geometry_with_fallbacks().expect("banded geometry");
            assert_eq!(geometry.core_length(), Length::from_millimetres(696).expect("696 mm"));
            assert_eq!(geometry.core_width(), Length::from_millimetres(496).expect("496 mm"));
        }
        // The body panels keep the thin band when the facade set moves.
        assert!(
            session.project().panel(side).expect("side").edge_banding().iter().all(|band| band.material() == thin),
            "the earlier set stands"
        );

        // One undo entry per command: the facade set comes off in one step, the body set in one
        // more, and the shelf's legacy 2.0 mm band is back.
        session.undo().expect("undo the facade set");
        assert!(session.project().panel(front).expect("front").edge_banding().is_empty());
        assert!(session.project().panel(door).expect("door").edge_banding().is_empty());
        assert_eq!(session.project().panel(side).expect("side").edge_banding().len(), 4, "the body set stands");
        session.undo().expect("undo the body set");
        assert!(session.project().panel(side).expect("side").edge_banding().is_empty());
        let legacy = session.project().panel(shelf).expect("shelf").edge_banding().to_vec();
        assert_eq!(legacy.len(), 1, "only the legacy band returns");
        assert_eq!(legacy[0].edge(), RectEdge::Bottom.id());
        assert_eq!(legacy[0].material(), thick);
        assert_eq!(legacy[0].last_known_thickness(), two_mm);
        assert!(!legacy[0].included_in_size());
        assert_eq!(
            session.project().revision().get(),
            before.get() + 4,
            "two writes and two undos each advance the revision once"
        );

        // An unmatched selector and an unknown material are named refusals that write nothing.
        let settled = session.project().revision();
        let nothing = NodeSelector { name: Some("no such node".to_owned()), ..NodeSelector::default() };
        let unmatched =
            PanelEdgeBandingSetMany { selector: nothing, material: thin, included_in_size: true, edges: EdgeRule::All };
        let error = session
            .dispatch("panel.edge_banding.set_many", &json_params(&unmatched))
            .expect_err("an unmatched selector is refused");
        assert!(error.to_string().contains("the selector matches no node"), "{error}");
        let missing = PanelEdgeBandingSetMany {
            selector: NodeSelector { name: Some("body".to_owned()), ..NodeSelector::default() },
            material: model::ItemId::new(testkit::SAMPLE_PACKAGE, 999).expect("a missing id"),
            included_in_size: true,
            edges: EdgeRule::All,
        };
        let error = session
            .dispatch("panel.edge_banding.set_many", &json_params(&missing))
            .expect_err("an unknown material is refused");
        assert!(matches!(error, CommandError::UnknownMaterial { .. }), "{error}");
        assert_eq!(session.project().revision(), settled, "refusals write nothing");
    }

    #[test]
    fn the_bend_operation_applies_edits_and_clears_on_a_panel_in_one_undo_each() {
        let mut session = product_session();
        let parent = session.active_product().expect("the open product");
        let millimetres = |value: i64| Length::from_millimetres(value).expect("a length");
        let wall = model::BentForm::Wall {
            leg_a: millimetres(200),
            leg_b: millimetres(200),
            angle: Degrees::from_millidegrees(90_000),
            radius: millimetres(150),
            width: millimetres(500),
            symmetric: true,
            axis: model::BendAxis::Y,
            concave: false,
        };
        let registry = CommandRegistry::new();
        let create_spec = registry.get("panel.create").expect("panel.create is registered");
        let create = PanelCreate {
            parent,
            name: "Bent side".to_owned(),
            nominal_size: wall.nominal_size().expect("size"),
            material: sample_material_id(),
            kind: model::PanelType::Shelf,
            placement: Placement::IDENTITY,
            class: None,
            outline: None,
            bevels: Vec::new(),
            trims: model::PanelTrims::ZERO,
            bend: Some(wall),
            edge_band: None,
            finish: None,
        };
        let before = session.project().revision();
        assert!(create_spec.enabled(&session, &json_params(&create)));
        let id = session
            .dispatch("panel.create", &json_params(&create))
            .expect("create the bent panel")
            .created_id()
            .expect("a created id");
        assert_eq!(session.project().revision().get(), before.get() + 1, "one revision for the create");
        let panel = session.project().panel(id).expect("the panel is one entity");
        assert_eq!(panel.bend(), Some(wall));
        assert_eq!(panel.nominal_size(), wall.nominal_size().expect("size"));
        assert_eq!(session.project().class(id).and_then(|class| class.slug()), Some("bent-panel"));

        // Editing the form is one undo entry that restores the earlier one.
        let wider = match wall {
            model::BentForm::Wall { leg_a, leg_b, angle, width, symmetric, axis, concave, .. } => {
                model::BentForm::Wall { leg_a, leg_b, angle, radius: millimetres(180), width, symmetric, axis, concave }
            }
            other => other,
        };
        let set_spec = registry.get("panel.bend.set").expect("panel.bend.set is registered");
        let edit = PanelBendSet { panel: id, form: wider };
        assert!(set_spec.enabled(&session, &json_params(&edit)));
        session.dispatch("panel.bend.set", &json_params(&edit)).expect("edit the radius");
        assert_eq!(session.project().panel(id).expect("panel").bend(), Some(wider));
        session.undo().expect("one undo for the radius");
        assert_eq!(session.project().panel(id).expect("panel").bend(), Some(wall));

        // Clearing the bend leaves the developed straight panel and is its own undo entry.
        let clear_spec = registry.get("panel.bend.clear").expect("panel.bend.clear is registered");
        let clear = PanelBendClear { panel: id };
        assert!(clear_spec.enabled(&session, &json_params(&clear)));
        session.dispatch("panel.bend.clear", &json_params(&clear)).expect("clear the bend");
        assert!(session.project().panel(id).expect("panel").bend().is_none());
        assert_eq!(session.project().class(id).and_then(|class| class.slug()), None, "the bent class goes too");
        session.undo().expect("one undo restores the bend");
        assert_eq!(session.project().panel(id).expect("panel").bend(), Some(wall));
        session.undo().expect("one undo removes the created panel");
        assert!(session.project().panel(id).is_none());

        // A hostile chord/sagitta is a named refusal that writes nothing.
        let id = session
            .dispatch("panel.create", &json_params(&create))
            .expect("create again")
            .created_id()
            .expect("a created id");
        let too_deep = model::BentForm::Arc {
            chord: millimetres(200),
            sagitta: millimetres(120),
            width: millimetres(500),
            shift: Length::ZERO,
            axis: model::BendAxis::Y,
            concave: false,
        };
        let before = session.project().revision();
        let hostile = PanelBendSet { panel: id, form: too_deep };
        assert!(!set_spec.enabled(&session, &json_params(&hostile)));
        let error = session.dispatch("panel.bend.set", &json_params(&hostile)).expect_err("refused");
        let message = error.to_string();
        assert!(message.contains("too deep") && message.contains(&id.to_string()), "{message}");
        assert_eq!(session.project().revision(), before, "a refusal writes nothing");
        assert_eq!(session.project().panel(id).expect("panel").bend(), Some(wall));
    }

    #[test]
    fn the_edge_banding_rule_covers_corners_rings_and_existing_records() {
        // A chamfered corner takes the corner band under `all`; a corner without a feature does not.
        let mut session = sample_session();
        let panel_id = Id::new(2).expect("the shelf");
        let corner = RectCorner::TopRight.id();
        session
            .dispatch(
                "panel.corner.set",
                &json_params(&PanelCornerSet {
                    panel: panel_id,
                    corner,
                    feature: CornerFeatureKind::Chamfer {
                        incoming: Length::from_millimetres(10).expect("incoming"),
                        outgoing: Length::from_millimetres(20).expect("outgoing"),
                    },
                }),
            )
            .expect("chamfer a corner");
        let by_name = |name: &str| NodeSelector { name: Some(name.to_owned()), ..NodeSelector::default() };
        let all = PanelEdgeBandingSetMany {
            selector: by_name("shelf"),
            material: sample_edge_material_id(),
            included_in_size: false,
            edges: EdgeRule::All,
        };
        session.dispatch("panel.edge_banding.set_many", &json_params(&all)).expect("band the shelf");
        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(panel.edge_banding().len(), 4, "all four rectangle edges are banded");
        assert_eq!(panel.corner_banding().len(), 1, "only the chamfered corner is banded");
        assert_eq!(panel.corner_banding()[0].corner(), corner);

        // `edge` touches one named rectangle edge and leaves the corner band where it is.
        let edge = PanelEdgeBandingSetMany {
            selector: by_name("shelf"),
            material: sample_edge_material_id(),
            included_in_size: true,
            edges: EdgeRule::Edge { edge: RectEdge::Right.id() },
        };
        session.dispatch("panel.edge_banding.set_many", &json_params(&edge)).expect("band the right edge");
        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(panel.edge_banding().len(), 4, "the other edges keep their records");
        let right = panel.edge_banding().iter().find(|band| band.edge() == RectEdge::Right.id()).expect("right band");
        assert!(right.included_in_size(), "the named edge took the new record");
        assert_eq!(panel.corner_banding().len(), 1, "the corner band stays");

        // `existing` replaces only segments that already carry a record.
        let existing = PanelEdgeBandingSetMany {
            selector: by_name("shelf"),
            material: sample_edge_material_id(),
            included_in_size: false,
            edges: EdgeRule::Existing,
        };
        session.dispatch("panel.edge_banding.set_many", &json_params(&existing)).expect("replace existing bands");
        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(panel.edge_banding().len(), 4);
        assert!(panel.edge_banding().iter().all(|band| !band.included_in_size()));
        assert_eq!(panel.corner_banding().len(), 1);

        // A contour panel has ring segments instead of rectangle edges: `all` bands every segment.
        let (mut contour_session, contour_panel) = session_with_contour_panel();
        let contour_segments = contour_session
            .project()
            .panel(contour_panel)
            .expect("the contour panel")
            .outline_contour()
            .expect("a stored contour")
            .entries()
            .len();
        let ring_request = PanelEdgeBandingSetMany {
            selector: by_name("top"),
            material: sample_edge_material_id(),
            included_in_size: false,
            edges: EdgeRule::All,
        };
        contour_session
            .dispatch("panel.edge_banding.set_many", &json_params(&ring_request))
            .expect("band the contour ring");
        let panel = contour_session.project().panel(contour_panel).expect("panel");
        assert!(panel.edge_banding().is_empty(), "a contour panel has no rectangle edges");
        assert_eq!(panel.ring_banding().len(), contour_segments, "every ring segment is banded");
        assert!(panel.ring_banding().iter().all(|band| band.material() == sample_edge_material_id()));
        contour_session.undo().expect("one undo clears the ring bands");
        assert!(
            contour_session.project().panel(contour_panel).expect("panel").ring_banding().is_empty(),
            "undo restores every ring segment"
        );
    }

    #[test]
    fn a_delete_selector_removes_the_paths_and_the_micro_mesh_but_keeps_the_big_mesh() {
        let (mut session, ids) = cabinet_session();
        let before = session.project().revision();
        let paths = NodeSelector { geometry: Some(GeometryKind::Path), ..NodeSelector::default() };
        let request = NodeDeleteMany { nodes: Vec::new(), selector: Some(paths) };
        session.dispatch(NODE_DELETE_MANY_ID, &json_params(&request)).expect("every path object goes");
        let project = session.project();
        assert!(project.node(ids.path_a).is_none(), "the closed path goes");
        assert!(project.node(ids.path_b).is_none(), "the open path goes too");
        assert!(project.object(ids.body).is_some(), "a mesh above the threshold stays");
        assert!(project.node(ids.micro).is_some(), "an asset mesh is not a path");
        assert_eq!(project.revision().get(), before.get() + 1);
        session.undo().expect("one undo");
        assert!(session.project().node(ids.path_a).is_some() && session.project().node(ids.path_b).is_some());

        let small = NodeSelector {
            geometry: Some(GeometryKind::Asset),
            size_under: Some(Length::from_millimetres(5).expect("5 mm")),
            ..NodeSelector::default()
        };
        let request = NodeDeleteMany { nodes: Vec::new(), selector: Some(small) };
        session.dispatch(NODE_DELETE_MANY_ID, &json_params(&request)).expect("the micro mesh goes");
        let project = session.project();
        assert!(project.node(ids.micro).is_none(), "the shard under the threshold goes");
        assert!(project.object(ids.body).is_some(), "and no mesh above the threshold");
        assert!(project.node(ids.path_a).is_some(), "paths are not asset meshes");
        session.undo().expect("one undo");
        assert!(session.project().node(ids.micro).is_some());
    }

    #[test]
    fn a_dry_run_reports_the_selector_match_ids_and_writes_nothing() {
        let (mut session, ids) = cabinet_session();
        let before = session.project().revision();
        let delete = BatchStep::new(
            NODE_DELETE_MANY_ID,
            json_params(&NodeDeleteMany {
                nodes: Vec::new(),
                selector: Some(NodeSelector { group: Some(ids.nested), ..NodeSelector::default() }),
            }),
        );
        let report = session.batch(&[delete], BatchOptions::ALL_OR_NOTHING.dry_run(true));
        assert_eq!(report.effect(), BatchEffect::Planned);
        assert_eq!(report.removed(), [ids.nested, ids.inner_panel, ids.body], "the match count is the id list");
        assert_eq!(report.removed().len(), 3, "three nodes matched");
        assert_eq!(session.project().revision(), before, "a dry run writes nothing");
        assert!(session.project().node(ids.nested).is_some());
        assert!(!session.is_dirty());

        let base = MaterialRef::new(7).expect("a material");
        let paint = BatchStep::new(
            NODE_MATERIAL_SET_MANY_ID,
            json_params(&NodeMaterialSetMany {
                selector: NodeSelector { group: Some(ids.group), ..NodeSelector::default() },
                material: Some(base),
                finish: None,
            }),
        );
        let report = session.batch(&[paint], BatchOptions::ALL_OR_NOTHING.dry_run(true));
        assert_eq!(report.effect(), BatchEffect::Planned);
        assert_eq!(report.changed().len(), 6, "the six panels and objects of the group");
        for id in [ids.outer_panel, ids.inner_panel, ids.body, ids.path_a, ids.path_b, ids.micro] {
            assert!(report.changed().contains(&id), "the report names {id}");
        }
        assert_eq!(session.project().revision(), before);
        assert_eq!(session.project().node_render_material(ids.outer_panel), None, "a dry run paints nothing");
    }

    #[test]
    fn a_selector_refuses_an_unknown_key_and_an_empty_match_writes_nothing() {
        let (mut session, ids) = cabinet_session();
        let before = session.project().revision();
        let base = MaterialRef::new(7).expect("a material");

        for (command, params) in [
            (NODE_DELETE_MANY_ID, serde_json::json!({"selector": {"colour": "red"}})),
            (NODE_MATERIAL_SET_MANY_ID, serde_json::json!({"selector": {"colour": "red"}, "material": 7})),
        ] {
            let error = session.dispatch(command, &params).expect_err("an unknown selector key is refused");
            let message = error.to_string();
            assert!(message.contains("colour"), "the refusal names the field: {message}");
            assert!(message.contains("missing_material"), "and lists the selector's keys: {message}");
        }

        let nothing = NodeSelector { name: Some("no such node".to_owned()), ..NodeSelector::default() };
        for (command, params) in [
            (NODE_DELETE_MANY_ID, json_params(&NodeDeleteMany { nodes: Vec::new(), selector: Some(nothing.clone()) })),
            (
                NODE_MATERIAL_SET_MANY_ID,
                json_params(&NodeMaterialSetMany { selector: nothing, material: Some(base), finish: None }),
            ),
        ] {
            let error = session.dispatch(command, &params).expect_err("an empty match is refused");
            assert!(error.to_string().contains("the selector matches no node"), "{error}");
        }
        assert_eq!(session.project().revision(), before, "nothing was written");
        assert!(!session.can_undo(), "no undo entry for a refusal");

        let containers_only = NodeSelector { kind: Some(StructuralKind::Container), ..NodeSelector::default() };
        let error = session
            .dispatch(
                NODE_MATERIAL_SET_MANY_ID,
                &json_params(&NodeMaterialSetMany { selector: containers_only, material: Some(base), finish: None }),
            )
            .expect_err("a container draws no surface");
        assert!(error.to_string().contains("no panel or object"), "{error}");

        let both = NodeDeleteMany {
            nodes: vec![ids.micro],
            selector: Some(NodeSelector { kind: Some(StructuralKind::Object), ..NodeSelector::default() }),
        };
        let error = session.dispatch(NODE_DELETE_MANY_ID, &json_params(&both)).expect_err("both sources");
        assert!(error.to_string().contains("not both"), "{error}");
        let neither = NodeDeleteMany { nodes: Vec::new(), selector: None };
        let error = session.dispatch(NODE_DELETE_MANY_ID, &json_params(&neither)).expect_err("no source");
        assert!(error.to_string().contains("`nodes` or `selector`"), "{error}");

        let error = session
            .dispatch(
                NODE_DELETE_MANY_ID,
                &json_params(&NodeDeleteMany { nodes: Vec::new(), selector: Some(NodeSelector::default()) }),
            )
            .expect_err("an empty selector is refused");
        assert!(error.to_string().contains("names no criterion"), "{error}");
        let bounds = SelectorBox {
            min: [Length::from_millimetres(10).expect("10 mm"), Length::ZERO, Length::ZERO],
            max: [
                Length::ZERO,
                Length::from_millimetres(10).expect("10 mm"),
                Length::from_millimetres(10).expect("10 mm"),
            ],
        };
        let error = session
            .dispatch(
                NODE_DELETE_MANY_ID,
                &json_params(&NodeDeleteMany {
                    nodes: Vec::new(),
                    selector: Some(NodeSelector { bounds: Some(bounds), ..NodeSelector::default() }),
                }),
            )
            .expect_err("a box whose minimum is above its maximum is refused");
        assert!(error.to_string().contains("`bounds`") && error.to_string().contains("x axis"), "{error}");
        let error = session
            .dispatch(
                NODE_DELETE_MANY_ID,
                &json_params(&NodeDeleteMany {
                    nodes: Vec::new(),
                    selector: Some(NodeSelector { group: Some(ids.outer_panel), ..NodeSelector::default() }),
                }),
            )
            .expect_err("a panel is no group");
        assert!(error.to_string().contains("not a container"), "{error}");
        let error = session
            .dispatch(
                NODE_DELETE_MANY_ID,
                &json_params(&NodeDeleteMany {
                    nodes: Vec::new(),
                    selector: Some(NodeSelector { size_under: Some(Length::ZERO), ..NodeSelector::default() }),
                }),
            )
            .expect_err("a zero size threshold is refused");
        assert!(error.to_string().contains("`size_under`"), "{error}");
    }

    #[test]
    fn the_selector_matches_every_criterion_the_scene_states() {
        let (mut session, ids) = cabinet_session();
        let base = MaterialRef::new(7).expect("a material");
        session
            .dispatch(
                "node.material.set",
                &json_params(&NodeMaterialSet { node: ids.inner_panel, material: Some(base), finish: None }),
            )
            .expect("paint the door");
        let project = session.project();
        let numbers =
            |selector: NodeSelector| -> Vec<u64> { selector.select(project).into_iter().map(Id::get).collect() };
        assert_eq!(
            numbers(NodeSelector { kind: Some(StructuralKind::Panel), ..NodeSelector::default() }),
            vec![2, 4, 8, 7],
            "the sample's shelf and front, the nested door and the side, in tree order"
        );
        assert_eq!(
            numbers(NodeSelector { kind: Some(StructuralKind::Container), ..NodeSelector::default() }),
            vec![3, 5, 6]
        );
        assert_eq!(
            numbers(NodeSelector { geometry: Some(GeometryKind::Path), ..NodeSelector::default() }),
            vec![10, 11]
        );
        assert_eq!(
            numbers(NodeSelector { geometry: Some(GeometryKind::Asset), ..NodeSelector::default() }),
            vec![9, 12]
        );
        assert_eq!(
            numbers(NodeSelector { group: Some(ids.group), ..NodeSelector::default() }),
            vec![5, 6, 8, 9, 7, 10, 11, 12]
        );
        assert_eq!(numbers(NodeSelector { group: Some(ids.nested), ..NodeSelector::default() }), vec![6, 8, 9]);
        assert_eq!(
            numbers(NodeSelector {
                size_under: Some(Length::from_millimetres(5).expect("5 mm")),
                ..NodeSelector::default()
            }),
            vec![12],
            "only the micro mesh fits under 5 mm"
        );
        let tiny = SelectorBox { min: [Length::ZERO; 3], max: [Length::from_millimetres(5).expect("5 mm"); 3] };
        assert_eq!(numbers(NodeSelector { bounds: Some(tiny), ..NodeSelector::default() }), vec![12]);
        let nowhere = SelectorBox {
            min: [Length::from_millimetres(100).expect("100 mm"); 3],
            max: [Length::from_millimetres(200).expect("200 mm"); 3],
        };
        assert_eq!(numbers(NodeSelector { bounds: Some(nowhere), ..NodeSelector::default() }), Vec::<u64>::new());
        assert_eq!(numbers(NodeSelector { material: Some(base), ..NodeSelector::default() }), vec![8]);
        assert_eq!(
            numbers(NodeSelector { missing_material: Some(true), ..NodeSelector::default() }),
            vec![2, 4, 9, 7, 10, 11, 12]
        );
        assert_eq!(numbers(NodeSelector { missing_material: Some(false), ..NodeSelector::default() }), vec![8]);
        assert_eq!(numbers(NodeSelector { name: Some("front".to_owned()), ..NodeSelector::default() }), vec![4]);
        assert_eq!(numbers(NodeSelector { name: Some("SHARD".to_owned()), ..NodeSelector::default() }), vec![12]);
    }

    #[test]
    fn the_bulk_commands_enable_only_on_a_selector_that_matches_a_target() {
        let (session, ids) = cabinet_session();
        let registry = CommandRegistry::new();
        let delete = registry.get(NODE_DELETE_MANY_ID).expect("node.delete.many is registered");
        let paint = registry.get(NODE_MATERIAL_SET_MANY_ID).expect("node.material.set_many is registered");
        let base = MaterialRef::new(7).expect("a material");
        assert!(delete.enabled(
            &session,
            &json_params(&NodeDeleteMany {
                nodes: Vec::new(),
                selector: Some(NodeSelector { group: Some(ids.group), ..NodeSelector::default() }),
            })
        ));
        assert!(!delete.enabled(
            &session,
            &json_params(&NodeDeleteMany {
                nodes: Vec::new(),
                selector: Some(NodeSelector { name: Some("nothing".to_owned()), ..NodeSelector::default() }),
            })
        ));
        assert!(paint.enabled(
            &session,
            &json_params(&NodeMaterialSetMany {
                selector: NodeSelector { group: Some(ids.group), ..NodeSelector::default() },
                material: Some(base),
                finish: None,
            })
        ));
        assert!(!paint.enabled(
            &session,
            &json_params(&NodeMaterialSetMany {
                selector: NodeSelector { kind: Some(StructuralKind::Container), ..NodeSelector::default() },
                material: Some(base),
                finish: None,
            })
        ));
        assert!(!paint.enabled(
            &session,
            &json_params(&NodeMaterialSetMany {
                selector: NodeSelector { group: Some(ids.group), ..NodeSelector::default() },
                material: None,
                finish: Some(base),
            })
        ));
    }

    #[test]
    fn a_name_by_geometry_command_names_nodes_by_placeholders_pattern_or_list_in_one_undo() {
        // U182: `node.name.auto` applies the naming pass to existing nodes — the import's own
        // placeholder names, a name pattern with `*` wildcards or an explicit list — in one revision
        // and one undo entry, and refuses a criterion that names nothing.
        let (mut session, ids) = cabinet_session();
        let root = session.project().root().id();
        for (id, name) in [(ids.outer_panel, "Part 123"), (ids.inner_panel, "Group 4"), (ids.body, "Part 7")] {
            session
                .dispatch("node.rename", &json_params(&NodeRename { node: id, name: name.to_owned() }))
                .expect("a placeholder name");
        }
        let before = session.project().revision();
        session
            .dispatch(NODE_NAME_AUTO_ID, &json_params(&NodeNameAuto { imported: true, ..NodeNameAuto::default() }))
            .expect("the placeholders are named from their geometry");
        assert_eq!(session.project().revision().get(), before.get() + 1, "one revision");
        let project = session.project();
        assert_eq!(project.panel(ids.outer_panel).map(model::Panel::name), Some("Panel 200 × 100 × 18 mm"));
        assert_eq!(project.panel(ids.inner_panel).map(model::Panel::name), Some("Panel 200 × 100 × 18 mm"));
        assert_eq!(project.object(ids.body).map(model::Object::name), Some("Board 100 × 80 × 60 mm"));
        assert_eq!(project.object(ids.path_a).map(model::Object::name), Some("Outline"), "a named node keeps its name");
        session.undo().expect("one undo takes the whole batch back");
        assert_eq!(
            session.project().panel(ids.outer_panel).map(model::Panel::name),
            Some("Part 123"),
            "the placeholder is restored in one entry"
        );

        // A pattern with a wildcard names the nodes whose names match it.
        session
            .dispatch(
                NODE_NAME_AUTO_ID,
                &json_params(&NodeNameAuto { pattern: Some("Part *".to_owned()), ..NodeNameAuto::default() }),
            )
            .expect("the pattern matches the two Part placeholders");
        assert_eq!(session.project().panel(ids.outer_panel).map(model::Panel::name), Some("Panel 200 × 100 × 18 mm"));
        assert_eq!(session.project().object(ids.body).map(model::Object::name), Some("Board 100 × 80 × 60 mm"));
        assert_eq!(session.project().panel(ids.inner_panel).map(model::Panel::name), Some("Group 4"));

        // An explicit list names paths and meshes by what they are.
        let names = [ids.path_a, ids.path_b, ids.micro];
        session
            .dispatch(
                NODE_NAME_AUTO_ID,
                &json_params(&NodeNameAuto { nodes: names.to_vec(), ..NodeNameAuto::default() }),
            )
            .expect("the explicit nodes are named by their geometry");
        let project = session.project();
        assert_eq!(project.object(ids.path_a).map(model::Object::name), Some("Frame 100 × 50 mm"));
        assert_eq!(project.object(ids.path_b).map(model::Object::name), Some("Profile 100 mm"));
        assert_eq!(project.object(ids.micro).map(model::Object::name), Some("Mesh 3 × 2 × 0 mm"));

        // A node already carrying its geometric name is left alone: no revision moves.
        let revision = session.project().revision();
        session
            .dispatch(
                NODE_NAME_AUTO_ID,
                &json_params(&NodeNameAuto { nodes: vec![ids.path_b], ..NodeNameAuto::default() }),
            )
            .expect("the same name is no change");
        assert_eq!(session.project().revision(), revision);

        // Refusals: no criterion, several criteria, nothing matched, an empty pattern, the root.
        let registry = CommandRegistry::new();
        let command = registry.get(NODE_NAME_AUTO_ID).expect("node.name.auto is registered");
        for (params, needle) in [
            (NodeNameAuto::default(), "name `nodes`"),
            (NodeNameAuto { nodes: vec![ids.body], imported: true, ..NodeNameAuto::default() }, "not several"),
            (
                NodeNameAuto { pattern: Some("nothing-matches".to_owned()), ..NodeNameAuto::default() },
                "nothing-matches",
            ),
            (NodeNameAuto { pattern: Some("  ".to_owned()), ..NodeNameAuto::default() }, "`pattern` is empty"),
            (NodeNameAuto { nodes: vec![root], ..NodeNameAuto::default() }, "the root names no geometry"),
            (
                NodeNameAuto { nodes: vec![Id::new(999).expect("an id")], ..NodeNameAuto::default() },
                "not in this document",
            ),
        ] {
            assert!(!command.enabled(&session, &json_params(&params)), "disabled: {params:?}");
            let error = session.dispatch(NODE_NAME_AUTO_ID, &json_params(&params)).expect_err("refused");
            assert!(error.to_string().contains(needle), "`{needle}` is missing from: {error}");
        }
    }
}

#[cfg(test)]
mod product_tests {
    #![allow(clippy::expect_used)]

    use model::{ClassCode, Envelope, Placement};
    use testkit::{millimetres, sample_catalog, sample_project};

    use crate::product_cmds::{PRODUCT_CREATE_ID, ProductCreate};
    use crate::session::{OpenProductError, Session};

    fn json_params<T: serde::Serialize>(value: &T) -> serde_json::Value {
        serde_json::to_value(value).expect("params serialize")
    }

    fn box_() -> Envelope {
        Envelope::new(millimetres(600), millimetres(560), millimetres(720)).expect("a valid envelope")
    }

    /// A session with two products, created through the one creation command.
    fn session_with_two_products() -> (Session, model::Id, model::Id) {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let root = session.project().root().id();
        let mut create = |name: &str| {
            let placement = session.project().product_placement(box_());
            let params = json_params(&ProductCreate {
                parent: root,
                name: name.to_owned(),
                class: Some(ClassCode::GENERAL_PRODUCT),
                envelope: box_(),
                placement,
            });
            session.dispatch(PRODUCT_CREATE_ID, &params).expect("create product").created_id().expect("created id")
        };
        let first = create("Base cabinet");
        let second = create("Wall cabinet");
        (session, first, second)
    }

    #[test]
    fn a_product_is_opened_and_replaced_by_the_next_one_opened() {
        let (mut session, first, second) = session_with_two_products();
        assert_eq!(session.active_product(), Some(second), "the last piece a command made is the open one");

        assert!(session.open_product(first));
        assert_eq!(session.active_product(), Some(first));
        assert!(session.open_product(second), "opening another product replaces the first");
        assert_eq!(session.active_product(), Some(second));

        session.close_product();
        assert_eq!(session.active_product(), None, "closing leaves no product open");
    }

    #[test]
    fn a_product_a_command_creates_is_open_in_the_same_act() {
        // X112: a frame is created, opened and drawn as one step (ADR 0100), so a caller that is
        // not the window has nothing more to do before the first part.
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let root = session.project().root().id();
        let params = json_params(&ProductCreate {
            parent: root,
            name: "Base cabinet".to_owned(),
            class: Some(ClassCode::GENERAL_PRODUCT),
            envelope: box_(),
            placement: Placement::IDENTITY,
        });

        let created = session.dispatch(PRODUCT_CREATE_ID, &params).expect("create product").created_id();
        assert_eq!(created, session.active_product(), "the frame the command made is the open one");
    }

    #[test]
    fn opening_is_a_view_operation_and_writes_no_document_state() {
        let (mut session, first, _second) = session_with_two_products();
        let revision = session.project().revision();
        let undo_depth = session.can_undo();

        assert!(session.open_product(first));
        session.close_product();
        assert!(session.open_product(first));

        assert_eq!(session.project().revision(), revision, "opening moves no revision");
        assert_eq!(session.can_undo(), undo_depth, "opening is not an undo entry");
    }

    #[test]
    fn a_named_product_opens_or_names_the_id_that_is_not_one() {
        // The doors that have no pointer — the command line's `--product` and the tool surface's
        // `product` field — get one sentence for an id that is not a product (ADR 0212).
        let (mut session, first, second) = session_with_two_products();
        let root = session.project().root().id();

        assert_eq!(session.open_named_product(first), Ok(()));
        assert_eq!(session.active_product(), Some(first));
        assert_eq!(session.open_named_product(second), Ok(()), "another product replaces the first");
        assert_eq!(session.active_product(), Some(second));

        let refusal = session.open_named_product(root).expect_err("the root is not a product");
        assert_eq!(refusal, OpenProductError { id: root });
        assert_eq!(refusal.to_string(), format!("no product has id {root}; name a product of the scene"));
        assert_eq!(session.active_product(), Some(second), "a refusal leaves the open product alone");
    }

    #[test]
    fn only_a_product_container_can_be_opened() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let root = session.project().root().id();
        let panel = model::Id::new(2).expect("the sample panel");
        assert!(!session.open_product(root), "the root is a frame, not a product");
        assert!(!session.open_product(panel), "a panel is not a product");
        assert_eq!(session.active_product(), None);
    }

    #[test]
    fn the_open_product_is_not_written_to_the_scene_file() {
        let (mut session, first, _second) = session_with_two_products();
        assert!(session.open_product(first));

        let text = serde_json::to_string(session.project()).expect("serialize the scene");
        assert!(!text.contains("active_product"), "openness never reaches the file: {text}");
        assert!(!text.contains("\"open\""), "no open flag is stored on a node");

        let reloaded = serde_json::from_str::<model::Project>(&text).expect("load the scene");
        let next = Session::with_directory(reloaded, sample_catalog());
        assert_eq!(next.active_product(), None, "a reloaded scene starts with every product closed");
    }

    #[test]
    fn a_deleted_or_undone_product_is_no_longer_open() {
        let (mut session, first, _second) = session_with_two_products();
        assert!(session.open_product(first));

        session.undo().expect("undo the second product");
        assert_eq!(session.active_product(), Some(first), "the first product is still there");

        session.undo().expect("undo the first product");
        assert_eq!(session.active_product(), None, "the open product left with the undo");
    }
}

#[cfg(test)]
mod contact_tests {
    #![allow(clippy::expect_used)]

    use std::sync::Arc;

    use geom::DVec3;
    use model::{Geometry, Id, Placement, Primitive};
    use serde_json::json;
    use units::Length;

    use crate::{CommandRegistry, NoContact, Session, node_cmds::NODE_PLACEMENT_SET_ID};

    fn millimetres(value: i64) -> Length {
        Length::from_millimetres(value).expect("a length")
    }

    /// A session holding one ball and one block: the block stands 30 mm off the ball's line, so the
    /// box around the ball meets it while the ball's own surface passes it.
    fn ball_and_block(contact: Arc<dyn geom::Contact>) -> (Session, Id) {
        let root_node = model::Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = model::Project::new(root_node).expect("an empty project");
        let root = project.root().id();
        let ball = project
            .add_object(
                root,
                "Ball",
                Placement::IDENTITY,
                Geometry::Primitive(Primitive::sphere(millimetres(50), 16, 8).expect("a ball")),
            )
            .expect("add the ball");
        let block_mesh = model::Mesh::cuboid([millimetres(-50); 3], [millimetres(50); 3]).expect("a cube");
        project
            .add_object(
                root,
                "Block",
                Placement::IDENTITY.with_translation(millimetres(300), millimetres(80), Length::ZERO).expect("a place"),
                Geometry::mesh(block_mesh),
            )
            .expect("add the block");
        (Session::with_directory(project, testkit::sample_catalog()).with_contact(contact), ball)
    }

    /// A placement 211 mm along X, which the ball's own surface leaves free and its box does not.
    fn grazing() -> Placement {
        Placement::IDENTITY.with_translation(millimetres(210), Length::ZERO, Length::ZERO).expect("a place")
    }

    #[test]
    fn the_write_lands_with_a_warning_when_the_box_around_the_body_covers_the_place() {
        let (mut session, ball) = ball_and_block(Arc::new(NoContact));
        let params = json!({ "node": ball, "placement": grazing() });
        let outcome = session
            .dispatch(NODE_PLACEMENT_SET_ID, &params)
            .expect("a manual move lands even when the coarse box overlaps");
        assert_eq!(session.project().world_placement(ball), Some(grazing()), "the place is written");
        let warning = outcome.warnings().first().expect("the box overlap is a warning");
        assert_eq!(warning.severity, crate::Severity::Warning);
        assert!(warning.location.as_ref().is_some_and(|location| location.approximate), "the box fallback is marked");
    }

    #[test]
    fn the_write_grants_the_place_the_body_itself_leaves_free_without_a_warning() {
        let (mut session, ball) = ball_and_block(Arc::new(contact_parry::Parry));
        let params = json!({ "node": ball, "placement": grazing() });
        let outcome =
            session.dispatch(NODE_PLACEMENT_SET_ID, &params).expect("the ball's own surface passes the block's corner");
        assert!(outcome.warnings().is_empty(), "no real overlap, no warning: {:?}", outcome.warnings());
        assert_eq!(session.project().world_placement(ball), Some(grazing()), "and the place is written");
        assert!(session.project().world_box(ball).is_some(), "and the document holds the ball");
    }

    #[test]
    fn a_measured_and_an_unmeasured_write_both_land_and_warn_on_an_overlap() {
        let (mut session, ball) = ball_and_block(Arc::new(contact_parry::Parry));
        let inside =
            Placement::IDENTITY.with_translation(millimetres(300), Length::ZERO, Length::ZERO).expect("a place");
        let asked = json!({ "node": ball, "placement": inside });
        let outcome = session.dispatch(NODE_PLACEMENT_SET_ID, &asked).expect("a measured write lands with a warning");
        assert!(!outcome.warnings().is_empty(), "the real overlap warns");
        let deeper =
            Placement::IDENTITY.with_translation(millimetres(320), Length::ZERO, Length::ZERO).expect("a place");
        let unmeasured = json!({ "node": ball, "placement": deeper, "unmeasured": true });
        let again = session.dispatch(NODE_PLACEMENT_SET_ID, &unmeasured).expect("the hand is not refused");
        assert!(!again.warnings().is_empty(), "the hand's overlap warns too");
        assert_eq!(session.project().world_placement(ball), Some(deeper), "and the place is written");
    }

    #[test]
    fn a_session_without_an_adapter_is_the_world_it_always_was() {
        let registry = CommandRegistry;
        assert!(registry.get(NODE_PLACEMENT_SET_ID).is_some(), "the placement command exists");
        let (session, _) = ball_and_block(Arc::new(NoContact));
        let hull = geom::Shape::convex(vec![DVec3::ZERO; 4]).expect("a hull");
        assert!(session.contact().prepare(&hull, geom::Pose::IDENTITY).is_none(), "no adapter, no body");
    }
}
