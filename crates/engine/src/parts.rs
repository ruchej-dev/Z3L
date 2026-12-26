//! Resolving an instance into the part document it places.
//!
//! An instance stores a catalogue id and nothing the record owns; the contents come from the record's
//! part document, resolved here and cached by the record (ADR 0149). The cache is keyed by the item
//! and stamped with the folded document's own revision, so one edited hinge is one read however many
//! doors place it, and an unrelated catalogue edit re-derives nothing.
//!
//! Three guards stand between a hostile or corrupt package and a hang (`AGENTS.md` §4.4): the chain a
//! walk came by refuses a cycle and names it in full, the depth limit stops an unbounded nesting, and
//! the budget stops a graph that is merely enormous. A diamond is legal and normal — two hinges that
//! bring the same screw read it once — so the guards count what a walk *enters*, not what the
//! catalogue mentions.
//!
//! Nothing here reads a file: the reader is a [`PartSource`] the shell implements over the package
//! folder, which is what keeps `engine` free of the filesystem and lets a test hand over parts.

use std::collections::BTreeMap;
use std::sync::Arc;

use catalog::{Catalogue, ContentHash, InteriorLibrary, PartPath, PartRef};
use geom::{DQuat, DVec3};
use model::{
    Bore, BoreDepth, Bounds, ContactPlanes, Drilling, DrillingAt, DrillingSegment, EdgeRef, FastenSpan, Id, ItemId,
    MachiningAnchor, Node, Panel, Placement, Project, RectEdge, Revision,
};
use units::Length;

/// How deeply a part document may instantiate another before the walk refuses.
///
/// Eight is the number ADR 0149 fixes: a hinge brings a screw, a screw brings nothing, and a package
/// that nests deeper than that is corrupt rather than clever.
pub const MAX_PART_DEPTH: usize = 8;

/// How many part documents one resolve may read.
pub const MAX_PART_BUDGET: usize = 500;

/// What a reader found when it looked for an item's part document.
#[derive(Clone, Debug, PartialEq)]
pub enum PartRead {
    /// The document, and the hash of the file it was read from.
    ///
    /// The document is boxed because a `Project` is large and a missing file is the common answer:
    /// the enum travels in a cache entry per record, and a variant every entry pays for is one the
    /// frame pays for (`docs/performance.md`).
    Document {
        /// The part document, already checked against the part contract.
        document: Box<Project>,
        /// The digest of the file's contents, compared against the one the record recorded.
        hash: ContentHash,
    },
    /// The file the record names is not there.
    Missing,
    /// The file is there and this build cannot use it: the sentence says why.
    Refused(String),
}

/// Reads a record's part document from wherever the packages live.
///
/// The port exists so the engine never holds a folder: the shell implements it over the catalogue
/// root, and a test implements it over a map. `part` carries the path inside the package, which is
/// the only place the path is known. Like the contact adapter, a reader is shared and may be used by
/// a session served from another thread, so it is `Debug + Send + Sync`.
pub trait PartSource: std::fmt::Debug + Send + Sync {
    /// Reads the part document of `item`, or says what stopped it.
    fn read(&self, item: ItemId, part: &PartRef) -> PartRead;
}

/// What one instance resolved to.
#[derive(Clone, Debug, PartialEq)]
pub enum InstanceState {
    /// The record and its part document are there.
    Resolved {
        /// The record the instance names.
        item: ItemId,
        /// The part document, shared by every instance that resolves it.
        document: Arc<Project>,
        /// The box the contents measured in the instance's own frame.
        bounds: Option<Bounds>,
    },
    /// The record is not in the directory.
    MissingItem {
        /// The record the instance names.
        item: ItemId,
    },
    /// The record carries no part document: a material, a service, a bought thing with no shape.
    NoPart {
        /// The record the instance names.
        item: ItemId,
    },
    /// The record names a part document the folder does not hold.
    MissingPart {
        /// The record the instance names.
        item: ItemId,
        /// The path inside the package the record names.
        path: PartPath,
    },
    /// The file is there, the hash moved, and a person has to accept the new version.
    PartChanged {
        /// The record the instance names.
        item: ItemId,
        /// The digest the record recorded.
        recorded: ContentHash,
        /// The digest the file has now.
        found: ContentHash,
    },
    /// The file is there and this build cannot use it.
    Refused {
        /// The record the instance names.
        item: ItemId,
        /// The sentence the loader answered.
        message: String,
    },
    /// The part documents form a cycle.
    Cycle {
        /// The chain as it was walked, ending with the item it would enter again.
        chain: Vec<ItemId>,
    },
    /// The nesting went deeper than [`MAX_PART_DEPTH`].
    TooDeep {
        /// The record the walk was about to enter.
        item: ItemId,
        /// How deep it would have been.
        depth: usize,
    },
    /// The walk ran out of [`MAX_PART_BUDGET`].
    Budget {
        /// The record the walk was about to read.
        item: ItemId,
    },
}

/// One copy of a record's model, placed by a fastener row on a panel.
///
/// A fastener is not a node, so the copy has no id of its own: it belongs to the object whose row
/// placed it — the panel a person authored the line on, or the joint the line became — and the scene
/// draws its bodies under that id (U134, U159).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FasteningPart {
    host: Id,
    item: ItemId,
    world: Placement,
    source: Id,
}

impl FasteningPart {
    /// The panel whose row placed the copy.
    pub const fn host(self) -> Id {
        self.host
    }

    /// The object the copy is picked as: the panel for an authored line, the joint for a run.
    pub const fn source(self) -> Id {
        self.source
    }

    /// The catalogue record the copy is a model of.
    pub const fn item(self) -> ItemId {
        self.item
    }

    /// Where the model's own frame sits in the scene.
    pub const fn world(self) -> Placement {
        self.world
    }
}

/// The answer of one resolve: what each instance resolved to, and why the rest did not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resolve {
    states: BTreeMap<Id, InstanceState>,
    /// Every part document the walk resolved, by the record that names it.
    ///
    /// A record is read once however many nodes place it, so the documents are shared here too: the
    /// frame draws a part document's nested instances from this map, and `catalogue.detach` copies
    /// one of these documents into the scene without a second read.
    documents: BTreeMap<ItemId, Arc<Project>>,
    /// The lines of drilling the resolved models bring, in the scene's frame (O39).
    ///
    /// A line lives in its model and drills the panels its axis crosses, one line per placed
    /// instance; a placement whose switch is off contributes none. The source every derived hole
    /// names is the instance node, which is the object a person can select.
    lines: Vec<DrillingAt>,
    /// The lines a panel's fastener rows place, in the scene's frame (U134).
    ///
    /// A fastener is not a node: the row names a record and a stretch of one end, the record's rule
    /// answers where the fasteners sit and its part document answers what each one drills. Every line
    /// names its host panel as the source, because that is the object a person selected to author it.
    fastening: Vec<DrillingAt>,
    /// One copy of a record's model per fastener the rows place, for the scene to draw (U134).
    fastening_parts: Vec<FasteningPart>,
}

impl Resolve {
    /// What the instance `id` resolved to, or `None` for a node that is not an instance.
    pub fn state(&self, id: Id) -> Option<&InstanceState> {
        self.states.get(&id)
    }

    /// Every instance and what it resolved to, in node order.
    pub fn states(&self) -> impl Iterator<Item = (Id, &InstanceState)> {
        self.states.iter().map(|(id, state)| (*id, state))
    }

    /// The instance's own contents, or `None` when it did not resolve.
    pub fn document(&self, id: Id) -> Option<&Arc<Project>> {
        match self.state(id)? {
            InstanceState::Resolved { document, .. } => Some(document),
            _ => None,
        }
    }

    /// The part document of `item`, when a walk resolved at least one node that names it.
    ///
    /// A nested instance inside a part document names an item of its own, and its contents are in
    /// this map even though its nodes are not the scene's: the walk resolved it while checking the
    /// enclosing instance.
    pub fn document_of(&self, item: ItemId) -> Option<&Arc<Project>> {
        self.documents.get(&item)
    }

    /// The lines of drilling the resolved models bring, in the scene's frame (O39).
    pub fn lines(&self) -> &[DrillingAt] {
        &self.lines
    }

    /// The lines the panels' fastener rows place, in the scene's frame (U134).
    pub fn fastening(&self) -> &[DrillingAt] {
        &self.fastening
    }

    /// One model copy per fastener a row place, for the scene to draw (U134).
    pub fn fastening_parts(&self) -> &[FasteningPart] {
        &self.fastening_parts
    }

    /// Whether anything at all failed to resolve.
    pub fn has_failures(&self) -> bool {
        self.states.values().any(|state| !matches!(state, InstanceState::Resolved { .. }))
    }
}

/// A reader that has no package folder behind it: every record's part document is missing.
///
/// A session built without a workshop — a test, a headless tool — resolves its instances through
/// this, so an instance is a placeholder and never a read of a folder that does not exist.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoParts;

impl PartSource for NoParts {
    fn read(&self, _item: ItemId, _part: &PartRef) -> PartRead {
        PartRead::Missing
    }
}

/// What one session resolved its instances to, and the reader and cache behind the answer.
///
/// The resolve is derived data and belongs to the session, exactly as a panel's thickness does:
/// it runs again when the document's revision or the directory moved, and the frame reads the
/// answer without opening a file (ADR 0149, `docs/domain/document.md` §4 step 13).
#[derive(Debug)]
pub struct InstanceResolve {
    source: Arc<dyn PartSource>,
    cache: PartCache,
    stamp: Option<InstanceStamp>,
    answer: Resolve,
}

/// What one resolved answer is valid for: the document's revision and the directory's.
///
/// Both move for reasons of their own, and the parts of a scene depend on both: a walk over an edited
/// tree must see the node that arrived, and a reloaded directory may name a different file for the
/// same record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct InstanceStamp {
    document: Revision,
    directory: u64,
    interior: u64,
}

impl Default for InstanceResolve {
    fn default() -> Self {
        Self::with_source(Arc::new(NoParts))
    }
}

impl InstanceResolve {
    /// A resolve reading through `source` and holding nothing yet.
    pub fn with_source(source: Arc<dyn PartSource>) -> Self {
        Self { source, cache: PartCache::new(), stamp: None, answer: Resolve::default() }
    }

    /// The reader this resolve reads through.
    pub fn source(&self) -> &dyn PartSource {
        &*self.source
    }

    /// The reader as the shared value a second session keeps: a trial copy resolves its own document
    /// through the same port and starts with an empty cache.
    pub fn source_shared(&self) -> Arc<dyn PartSource> {
        Arc::clone(&self.source)
    }

    /// Installs a reader: a session born without a folder takes the workshop's.
    ///
    /// The cache goes with the old reader, because a record that answered `Missing` through one may
    /// name a file the other can open.
    pub fn set_source(&mut self, source: Arc<dyn PartSource>) {
        self.source = source;
        self.cache.clear();
        self.stamp = None;
    }

    /// The answer for `project` as `catalogue` and the directory stand, with no interior assets.
    pub fn resolve(&mut self, project: &Project, catalogue: &Catalogue, directory: u64) -> &Resolve {
        self.resolve_with_interior(project, catalogue, &InteriorLibrary::default(), directory, 0)
    }

    /// The answer for `project` as `catalogue`, the interior asset library and the directory stand,
    /// resolving when they moved.
    pub fn resolve_with_interior(
        &mut self,
        project: &Project,
        catalogue: &Catalogue,
        interior: &InteriorLibrary,
        directory: u64,
        interior_version: u64,
    ) -> &Resolve {
        let stamp = InstanceStamp { document: project.revision(), directory, interior: interior_version };
        if self.stamp == Some(stamp) {
            return &self.answer;
        }
        // A reloaded directory or asset library may name a different part file for a record that did
        // not move, so the whole read cache goes with the answer it belonged to.
        if self.stamp.is_some_and(|held| held.directory != directory || held.interior != interior_version) {
            self.cache.clear();
        }
        self.answer = resolve_with_interior(project, catalogue, interior, &*self.source, &mut self.cache);
        self.stamp = Some(stamp);
        &self.answer
    }

    /// The answer the last pass produced, without resolving anything.
    pub fn answer(&self) -> &Resolve {
        &self.answer
    }

    /// How many records the read cache holds, for a test and the frame's own report.
    pub fn cached(&self) -> usize {
        self.cache.len()
    }

    /// The contact plane set a record's part document root carries, when it can be read.
    ///
    /// This serves the insertion arm before an instance exists: the catalogue cache gives the same
    /// document the resolver would read for a placed instance.
    pub fn contact_planes_of(
        &mut self,
        item: ItemId,
        catalogue: &Catalogue,
        interior: &InteriorLibrary,
    ) -> Option<ContactPlanes> {
        if let Some(planes) = interior.contact_planes_of(item) {
            return Some(planes.clone());
        }
        if let Some(document) = self.answer.document_of(item) {
            return document.contact_planes(document.root().id());
        }
        let part = if item.is_interior_asset() {
            interior.part_of(item)?.clone()
        } else {
            catalogue.item(item)?.part()?.clone()
        };
        match self.cache.read(item, &part, &*self.source) {
            PartRead::Document { document, .. } => document.contact_planes(document.root().id()),
            _ => None,
        }
    }
}

/// The parts one resolve read, keyed by record.
///
/// A cache belongs to a session and is dropped when the directory revision moves, because a record is
/// the one thing that can name a different file without the document changing at all.
#[derive(Clone, Debug, Default)]
pub struct PartCache {
    entries: BTreeMap<ItemId, PartRead>,
}

impl PartCache {
    /// An empty cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// How many records the cache holds, for a test and for the frame's own budget report.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the cache holds nothing.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Forgets every entry, which is what a moved directory revision does.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    fn read(&mut self, item: ItemId, part: &PartRef, source: &dyn PartSource) -> PartRead {
        if let Some(read) = self.entries.get(&item) {
            return read.clone();
        }
        let read = source.read(item, part);
        self.entries.insert(item, read.clone());
        read
    }
}

/// The thickness a panel's fastener rule is read at.
fn thickness_of(catalogue: &Catalogue, panel: &Panel) -> Length {
    panel
        .material()
        .and_then(|material| catalogue.board(material))
        .map_or_else(|| panel.last_known_thickness(), |board| board.thickness)
}

/// One run of fasteners to lay: a record, a stretch of an end, and where its lines are placed.
///
/// The values come from a panel's authored row or from a joint's host, and the placement is the same
/// either way; the struct keeps the two callers of [`Walk::row`] from passing seven loose arguments.
struct Run<'a> {
    panel: &'a Panel,
    world: Placement,
    fastener: ItemId,
    span: FastenSpan,
    edge: EdgeRef,
    /// The document object a derived hole names: the panel whose row authored the run, or the joint.
    source: Id,
    /// The stretch of the end the run may use, as distances from the edge's own start.
    interval: (Length, Length),
    /// The rule the run is laid by, when a joint names one of its own instead of its record's.
    rule: Option<&'a str>,
}

/// The rectangle edge an edge reference names, when it names one of the four.
fn edge_rect(edge: EdgeRef) -> Option<RectEdge> {
    let EdgeRef::Rect { edge } = edge else {
        return None;
    };
    RectEdge::ALL.into_iter().find(|candidate| candidate.id() == edge)
}

/// The length of one rectangular end.
fn rect_length(panel: &Panel, rect: RectEdge) -> Option<Length> {
    let size = panel.nominal_size();
    match rect {
        RectEdge::Bottom | RectEdge::Top => Some(size.length()),
        RectEdge::Right | RectEdge::Left => Some(size.width()),
    }
}

/// One fastener's placement, in the panel's own frame at `offset` along the end.
///
/// The start is on the end's face at the middle of the panel's thickness, and the frame's `+Z` is the
/// end's inward normal — the direction the record's line runs its main bore. The panel's world frame
/// then places the whole copy where the panel stands.
fn placed_frame(
    panel: &Panel,
    world: Placement,
    rect: RectEdge,
    thickness: Length,
    offset: Length,
) -> Option<Placement> {
    let size = panel.nominal_size();
    let (length, width) = (size.length().millimetres_f64(), size.width().millimetres_f64());
    let (start, direction) = match rect {
        RectEdge::Bottom => (DVec3::new(0.0, 0.0, 0.0), DVec3::new(1.0, 0.0, 0.0)),
        RectEdge::Right => (DVec3::new(length, 0.0, 0.0), DVec3::new(0.0, 1.0, 0.0)),
        RectEdge::Top => (DVec3::new(length, width, 0.0), DVec3::new(-1.0, 0.0, 0.0)),
        RectEdge::Left => (DVec3::new(0.0, width, 0.0), DVec3::new(0.0, -1.0, 0.0)),
    };
    // A counter-clockwise outline keeps the material on the left of each directed end.
    let inward = DVec3::new(-direction.y, direction.x, 0.0);
    let point = start + direction * offset.millimetres_f64() + DVec3::new(0.0, 0.0, thickness.millimetres_f64() / 2.0);
    let local = Placement::new(point, DQuat::from_rotation_arc(DVec3::Z, inward)).ok()?;
    Placement::compose(world, local).ok()
}

/// The line a placed model's record drills, in the scene's frame.
///
/// The record's model is the authority for the bores, so a 30 mm shank and a 14 mm response drill the
/// record's numbers and not ours.
fn placed_line(line: DrillingAt, source: Id, placed: Placement) -> DrillingAt {
    DrillingAt::new(source, placed.translation(), placed.transform_vector(DVec3::Z), line.near(), line.far())
}

/// Resolves every instance in `project` through `catalogue` and `source`.
///
/// The walk visits instances in tree order, so the answer is stable across runs and a test can assert
/// one node's sentence without sorting. A failure is a state, not an error: the scene keeps drawing
/// and the card reports it (`docs/domain/document.md` §5.4).
pub fn resolve(project: &Project, catalogue: &Catalogue, source: &dyn PartSource, cache: &mut PartCache) -> Resolve {
    resolve_with_interior(project, catalogue, &InteriorLibrary::default(), source, cache)
}

/// Resolves every instance in `project`, with the workspace's interior asset library beside the
/// catalogue: an instance naming an asset id reads that asset's part document.
pub fn resolve_with_interior(
    project: &Project,
    catalogue: &Catalogue,
    interior: &InteriorLibrary,
    source: &dyn PartSource,
    cache: &mut PartCache,
) -> Resolve {
    let mut walk = Walk {
        catalogue,
        interior,
        source,
        cache,
        budget: MAX_PART_BUDGET,
        resolve: Resolve::default(),
        worlds: BTreeMap::new(),
    };
    walk.children(project.root().children(), 1, &[], Placement::IDENTITY);
    // The joints come after the tree, because a joint names panels wherever they stand: each host's
    // run is laid from the world frame its own panel was found at (K13).
    walk.joints(project);
    walk.resolve
}

/// The state of the walk itself: the guards, the chain and the answer being built.
struct Walk<'a> {
    catalogue: &'a Catalogue,
    interior: &'a InteriorLibrary,
    source: &'a dyn PartSource,
    cache: &'a mut PartCache,
    budget: usize,
    resolve: Resolve,
    /// The world frame every panel stands in, so a joint can reach a panel the walk has passed.
    worlds: BTreeMap<Id, Placement>,
}

impl Walk<'_> {
    /// Walks one container's children, carrying the world frame they are placed in.
    ///
    /// The frame is what lets a resolved model's lines be composed into the scene (O39): a segment
    /// inside a part document is written in the model's own frame, and the panels it drills live in
    /// the scene's.
    fn children(&mut self, children: &[Node], depth: u32, chain: &[ItemId], world: Placement) {
        if depth > Project::MAX_ASSEMBLY_DEPTH {
            return;
        }
        for child in children {
            match child {
                Node::Container(container) => {
                    // A frame that cannot be composed is a document past the numbers this build
                    // places with; its subtree resolves to nothing rather than to a wrong place.
                    let Some(child_world) = Placement::compose(world, container.placement()).ok() else {
                        continue;
                    };
                    self.children(container.children(), depth.saturating_add(1), chain, child_world);
                }
                Node::Array(array) => {
                    let Some(child_world) = Placement::compose(world, array.placement()).ok() else {
                        continue;
                    };
                    self.children(array.children(), depth.saturating_add(1), chain, child_world);
                }
                Node::Instance(instance) => {
                    let state = self.instance(instance, world, chain);
                    self.resolve.states.insert(instance.id(), state);
                }
                Node::Panel(panel) => {
                    // A panel's own placement is relative to the container `world` already names,
                    // and its type's stance stands its local frame in that parent (U139), so the
                    // row's lines are placed in the frame the panel really stands in.
                    if let Ok(frame) = panel.frame_placement()
                        && let Ok(placed) = Placement::compose(world, frame)
                    {
                        self.worlds.insert(panel.id(), placed);
                        self.fasten(panel, placed);
                    }
                }
                Node::Object(_) | Node::Camera(_) | Node::Light(_) | Node::Drilling(_) => {}
            }
        }
    }

    /// What the instance `node` resolves to, on the way down from `chain`.
    ///
    /// `parent` is the world frame the instance's own placement is relative to; the placement's world
    /// frame is where the model sits, so a line inside it drills the scene's panels where they are.
    fn instance(&mut self, node: &model::Instance, parent: Placement, chain: &[ItemId]) -> InstanceState {
        let item = node.item();
        if let Some(position) = chain.iter().position(|seen| *seen == item) {
            // The chain is spelled out in full, from where the walk started, because a person has to
            // find the two records that point at each other (ADR 0149).
            let mut spelled = chain.get(..position).map(<[ItemId]>::to_vec).unwrap_or_default();
            spelled.extend_from_slice(chain.get(position..).unwrap_or_default());
            spelled.push(item);
            return InstanceState::Cycle { chain: spelled };
        }
        let depth = chain.len().saturating_add(1);
        if depth > MAX_PART_DEPTH {
            return InstanceState::TooDeep { item, depth };
        }
        if self.budget == 0 {
            return InstanceState::Budget { item };
        }
        let part = if item.is_interior_asset() {
            let Some(asset) = self.interior.asset(item) else {
                return InstanceState::MissingItem { item };
            };
            asset.part().clone()
        } else {
            let Some(record) = self.catalogue.item(item) else {
                return InstanceState::MissingItem { item };
            };
            let Some(part) = record.part() else {
                return InstanceState::NoPart { item };
            };
            part.clone()
        };
        self.budget = self.budget.saturating_sub(1);
        let read = self.cache.read(item, &part, self.source);
        let (document, hash) = match read {
            PartRead::Document { document, hash } => (*document, hash),
            PartRead::Missing => return InstanceState::MissingPart { item, path: part.path().clone() },
            PartRead::Refused(message) => return InstanceState::Refused { item, message },
        };
        if hash != part.hash().clone() {
            // A moved cup bore changes the holes the shop drills, so a changed file is a notice for a
            // person to re-link, never an automatic acceptance of the new version (`§9.3`).
            return InstanceState::PartChanged { item, recorded: part.hash().clone(), found: hash };
        }
        let document = match self.resolve.documents.get(&item) {
            // A hinge placed by two doors is one file and one parsed document: the read cache keeps
            // the bytes, this map keeps the document every instance shares.
            Some(shared) => Arc::clone(shared),
            None => Arc::new(document),
        };
        let Some(world) = Placement::compose(parent, node.placement()).ok() else {
            return InstanceState::Refused {
                item,
                message: "its placement reaches past the numbers this build places with".to_owned(),
            };
        };
        let mut down = chain.to_vec();
        down.push(item);
        let mut lines = Vec::new();
        // A part that cannot resolve makes the instance that brings it unresolvable too: half of a
        // hinge is worse than a placeholder, and the state names the record that broke.
        let frame = PartFrame { chain: down.as_slice(), world, source: node.id(), drill: node.drill() };
        if let Some(broken) = self.parts(&document, frame, &mut lines) {
            return broken;
        }
        let bounds = bounds_of(&document);
        self.resolve.documents.insert(item, Arc::clone(&document));
        self.resolve.lines.extend(lines);
        InstanceState::Resolved { item, document, bounds }
    }

    /// The drilling lines and the model copies a panel's fastener rows place (U134).
    ///
    /// One row names a record and a stretch of one end: the record's own layout rule answers where
    /// its fasteners sit along that stretch, and the record's part document answers what each one
    /// drills and looks like. Each copy is placed so the model's line starts on the end's face with
    /// its main bore running into the panel, so the response bore goes backwards into the panel
    /// behind it — the joint a confirmat makes. A row anchored to a contour's segment, a record
    /// without a part, a rule or a matching hash places nothing rather than guessing a number nobody
    /// derived.
    fn fasten(&mut self, panel: &Panel, world: Placement) {
        for record in panel.machining() {
            let Some(fastening) = record.fastening() else {
                continue;
            };
            let Some(edge) = record.anchor().as_edge() else {
                continue;
            };
            let Some(whole) = edge_rect(edge).and_then(|rect| rect_length(panel, rect)) else {
                continue;
            };
            self.row(Run {
                panel,
                world,
                fastener: fastening.fastener(),
                span: fastening.span(),
                edge,
                source: panel.id(),
                interval: (Length::ZERO, whole),
                rule: None,
            });
        }
    }

    /// The lines and the model copies every host of the document's joints places (K13).
    ///
    /// A joint names the panel that carries its run instead of leaving the panel behind to be guessed
    /// from the geometry, so the run is laid exactly as a hand-authored fastener row lays one: the
    /// record's rule answers the positions and the record's model answers the bores. Every line and
    /// every copy names the joint as its source, because deleting the joint is what takes the
    /// fasteners out again; a host whose panel is gone places nothing and the record is reported as a
    /// diagnostic instead.
    fn joints(&mut self, project: &Project) {
        for connection in project.connections() {
            for joint in connection.hosts() {
                let Some(MachiningAnchor::Edge { edge }) = Some(joint.surface()) else {
                    continue;
                };
                let Some(panel) = project.panel(joint.panel()) else {
                    continue;
                };
                let Some(world) = self.worlds.get(&joint.panel()).copied() else {
                    continue;
                };
                // The stretch the run may use is the document's answer: the whole end, or the contact
                // patch a joint that measures one shares with the panel it names. No patch, no run.
                let Some(interval) = project.connection_interval(connection, joint) else {
                    continue;
                };
                self.row(Run {
                    panel,
                    world,
                    fastener: connection.fastener(),
                    span: connection.span(),
                    edge,
                    source: connection.id(),
                    interval,
                    rule: connection.rule().map(model::RuleName::as_str),
                });
            }
        }
    }

    /// Lays one run of fasteners on a panel's end, wherever the row came from.
    ///
    /// One row names a record and a stretch of one end: the record's own layout rule answers where its
    /// fasteners sit along that stretch, and the record's part document answers what each one drills
    /// and looks like. Each copy is placed so the model's line starts on the end's face with its main
    /// bore running into the panel, so the response bore goes backwards into the panel behind it — the
    /// joint a confirmat makes. A row anchored to a contour's segment, a record without a part, a rule
    /// or a matching hash places nothing rather than guessing a number nobody derived.
    fn row(&mut self, run: Run<'_>) {
        let Run { panel, world, fastener, span, edge, source, interval, rule } = run;
        let Some(rect) = edge_rect(edge) else {
            return;
        };
        let Some(available) = interval.1.checked_sub(interval.0) else {
            return;
        };
        let Some((start, finish)) = span
            .along(available)
            .and_then(|(start, finish)| Some((start.checked_add(interval.0)?, finish.checked_add(interval.0)?)))
        else {
            return;
        };
        let Some(stretch) = finish.checked_sub(start) else {
            return;
        };
        let thickness = thickness_of(self.catalogue, panel);
        let Some(positions) = self.catalogue.fastener_positions_by(rule, fastener, thickness, stretch) else {
            return;
        };
        let Some(record) = self.catalogue.item(fastener) else {
            return;
        };
        let Some(part) = record.part().cloned() else {
            return;
        };
        let Some((document, line, frame)) = self.part_line(fastener, &part) else {
            return;
        };
        self.resolve.documents.entry(fastener).or_insert_with(|| Arc::clone(&document));
        for position in positions {
            let Some(offset) = start.checked_add(position) else {
                continue;
            };
            let Some(placed) = placed_frame(panel, world, rect, thickness, offset) else {
                continue;
            };
            self.resolve.fastening.push(placed_line(line, source, placed));
            // The model's own frame is where its line lands, composed with the line's frame in the
            // part document: the twist of the model around the fastener is the file's.
            let Ok(inverse) = frame.inverse() else {
                continue;
            };
            let Ok(model) = Placement::compose(placed, inverse) else {
                continue;
            };
            self.resolve.fastening_parts.push(FasteningPart { host: panel.id(), item: fastener, world: model, source });
        }
    }

    /// A record's part document, its first drilling line and that line's frame in the document.
    ///
    /// A moved part file is a notice and a re-link, never a silent new bore (ADR 0149), and a line
    /// whose machining is switched off places nothing.
    fn part_line(&mut self, item: ItemId, part: &PartRef) -> Option<(Arc<Project>, DrillingAt, Placement)> {
        let read = self.cache.read(item, part, self.source);
        let PartRead::Document { document, hash } = read else {
            return None;
        };
        if hash != *part.hash() {
            return None;
        }
        let document = *document;
        let document = match self.resolve.documents.get(&item) {
            // A record placed by two panels is one file and one parsed document.
            Some(shared) => Arc::clone(shared),
            None => Arc::new(document),
        };
        let line = document
            .drillings()
            .into_iter()
            .find(|at| document.drilling(at.id()).is_some_and(DrillingSegment::drilled))?;
        let frame = document.world_placement(line.id())?;
        Some((document, line, frame))
    }

    /// Walks a part document the instance brings: its nested instances and its lines of drilling.
    ///
    /// The nested nodes belong to the part document and not to the scene, so their ids are not the
    /// scene's: what comes back is the *reason*, which the enclosing instance takes as its own state.
    /// A line the model cannot place is a refusal naming the record and the line, because a hole in
    /// the wrong place is worse than a part that says why (O39). The frame's `drill` is the switch of
    /// the instance that owns this document: off, its own lines yield nothing at all, and a nested
    /// instance is gated by its own switch.
    fn parts(&mut self, document: &Project, frame: PartFrame<'_>, out: &mut Vec<DrillingAt>) -> Option<InstanceState> {
        fn inner(
            walk: &mut Walk<'_>,
            children: &[Node],
            depth: u32,
            frame: PartFrame<'_>,
            out: &mut Vec<DrillingAt>,
        ) -> Option<InstanceState> {
            if depth > Project::MAX_ASSEMBLY_DEPTH {
                return None;
            }
            for child in children {
                let broken = match child {
                    Node::Container(container) => {
                        let Some(child_world) = Placement::compose(frame.world, container.placement()).ok() else {
                            continue;
                        };
                        inner(
                            walk,
                            container.children(),
                            depth.saturating_add(1),
                            PartFrame { world: child_world, ..frame },
                            out,
                        )
                    }
                    Node::Array(array) => {
                        let Some(child_world) = Placement::compose(frame.world, array.placement()).ok() else {
                            continue;
                        };
                        inner(
                            walk,
                            array.children(),
                            depth.saturating_add(1),
                            PartFrame { world: child_world, ..frame },
                            out,
                        )
                    }
                    Node::Instance(instance) => match walk.instance(instance, frame.world, frame.chain) {
                        InstanceState::Resolved { .. } | InstanceState::NoPart { .. } => None,
                        failure => Some(failure),
                    },
                    Node::Drilling(segment) => {
                        if !frame.drill {
                            continue;
                        }
                        match line_at(segment, frame.world, frame.source) {
                            Ok(line) => {
                                out.push(line);
                                None
                            }
                            Err(reason) => {
                                let item = frame.chain.last().copied()?;
                                Some(InstanceState::Refused { item, message: reason })
                            }
                        }
                    }
                    Node::Panel(_) | Node::Object(_) | Node::Camera(_) | Node::Light(_) => None,
                };
                if broken.is_some() {
                    return broken;
                }
            }
            None
        }
        inner(self, document.root().children(), 1, frame, out)
    }
}

/// What one part document's walk carries: the frame its nodes stand in, the chain of records it came
/// by, the scene node its lines are attributed to and the switch that gates them (O39).
#[derive(Clone, Copy)]
struct PartFrame<'a> {
    /// The records the walk entered, the instance's own being the last.
    chain: &'a [ItemId],
    /// The world frame the document's root stands in.
    world: Placement,
    /// The scene instance node every derived hole names as its source.
    source: Id,
    /// Whether the owning instance's model lines drill at all.
    drill: bool,
}

/// One line of drilling as it stands in the host's frame, refused when its frame cannot drill.
///
/// The line is a segment of a part document; its placement is composed with the instance's world to
/// reach the scene, and the document's own [`Drilling`] checks the frame — a finite mouth, an axis
/// this build can travel along and a diameter it can cut with. The sentence names the line, so a
/// person can find it in the model; the instance state names the record.
fn line_at(segment: &DrillingSegment, parent: Placement, source: Id) -> Result<DrillingAt, String> {
    let world = Placement::compose(parent, segment.placement())
        .map_err(|error| format!("the model's line \"{}\" cannot be placed: {error}", segment.name()))?;
    let (origin, axis) = (world.translation(), world.transform_vector(DVec3::Z));
    // One bore is enough to prove the frame: `Drilling` is the document's own judge of a mouth, an
    // axis and a cut diameter, and a line the document would refuse must not drill a panel here.
    let Some(diameter) = segment.near().or(segment.far()).map(Bore::diameter) else {
        return Err(format!("the model's line \"{}\" names no bore", segment.name()));
    };
    Drilling::new(source, origin, axis, diameter, BoreDepth::Through)
        .map_err(|error| format!("the model's line \"{}\" cannot drill: {error}", segment.name()))?;
    Ok(DrillingAt::new(source, origin, axis, segment.near(), segment.far()))
}

/// The box a part document's contents occupy, in its own root frame.
///
/// The document's box comes from the geometry boundary in millimetres and a stored fallback is in
/// micrometres, so the conversion happens here, once, and a box past the coordinate limit is not
/// recorded at all rather than recorded wrong.
fn bounds_of(document: &Project) -> Option<Bounds> {
    let (min, max) = document.bounds_local(document.root().id())?;
    let to_micrometres = |value: f64| {
        let scaled = (value * 1000.0).round();
        if scaled.is_finite() && scaled.abs() <= model::MAX_BOUNDS_COORDINATE.micrometres() as f64 {
            Some(scaled as i64)
        } else {
            None
        }
    };
    let min = [to_micrometres(min.x)?, to_micrometres(min.y)?, to_micrometres(min.z)?];
    let max = [to_micrometres(max.x)?, to_micrometres(max.y)?, to_micrometres(max.z)?];
    Bounds::of_micrometres(min, max).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Mutex;

    use catalog::{ContentHash, PartPath, PartRef};
    use geom::{DQuat, DVec3};
    use model::{Bore, Container, Id, ItemId, PanelNominalSize, Placement, Project};
    use testkit::{millimetres, sample_project};

    use crate::session::Session;

    /// A reader over a map, which counts what it was asked for so a test can prove the cache.
    #[derive(Debug, Default)]
    struct MapSource {
        parts: BTreeMap<ItemId, PartRead>,
        reads: Mutex<Vec<ItemId>>,
    }

    impl MapSource {
        fn with(mut self, item: ItemId, part: PartRead) -> Self {
            self.parts.insert(item, part);
            self
        }

        fn reads(&self) -> Vec<ItemId> {
            self.reads.lock().map(|reads| reads.clone()).unwrap_or_default()
        }
    }

    impl PartSource for MapSource {
        fn read(&self, item: ItemId, _part: &PartRef) -> PartRead {
            if let Ok(mut reads) = self.reads.lock() {
                reads.push(item);
            }
            self.parts.get(&item).cloned().unwrap_or(PartRead::Missing)
        }
    }

    #[test]
    fn a_fastener_line_is_placed_on_the_ends_face_and_drills_the_host_and_the_panel_behind() {
        // U134: the record's rule answers where the fasteners sit along the end, and its model's line
        // is the bore. The mouth is on the end's face at the middle of the thickness, the main bore
        // runs into the panel and the response backwards into the panel behind it — a confirmat's
        // joint, whichever way round the two boards stand.
        use std::f64::consts::FRAC_PI_2;
        let size = model::PanelNominalSize::new(millimetres(720), millimetres(560)).expect("a size");
        let host = model::Panel::new(Id::new(2).expect("id"), "Post", size, None, millimetres(18), Placement::IDENTITY)
            .expect("a post");
        // The board behind stands on its own large face: its thickness runs along -Y from the joint.
        let standing = Placement::new(DVec3::ZERO, DQuat::from_rotation_x(FRAC_PI_2)).expect("a standing board");
        let board = model::Panel::new(Id::new(5).expect("id"), "Board", size, None, millimetres(18), standing)
            .expect("a board");
        let root =
            Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, vec![host.into(), board.into()]);
        let project = Project::new(root).expect("a project");

        let response = Bore::new(millimetres(7), BoreDepth::Blind(millimetres(14))).expect("a response bore");
        let main = Bore::new(millimetres(5), BoreDepth::Blind(millimetres(30))).expect("a main bore");
        let part = part_with_line(Placement::IDENTITY, Some(response), Some(main));
        let line = part.drillings().into_iter().next().expect("the model's line");

        // 37 mm along the bottom end, as the shop's rule places a confirmat.
        let post = project.panel(Id::new(2).expect("id")).expect("the post");
        let frame = placed_frame(post, Placement::IDENTITY, RectEdge::Bottom, millimetres(18), millimetres(37))
            .expect("a placed frame");
        let at = placed_line(line, post.id(), frame);
        assert_eq!(at.origin(), DVec3::new(37.0, 0.0, 9.0), "the mouth is on the end's face, mid-thickness");
        assert!(at.axis().abs_diff_eq(DVec3::new(0.0, 1.0, 0.0), 1.0e-9), "the main bore runs into the panel");
        // The panel's own world frame places the line where the panel stands, not at the origin.
        let world = Placement::new(DVec3::new(100.0, 200.0, 300.0), DQuat::IDENTITY).expect("a world frame");
        let moved_frame =
            placed_frame(post, world, RectEdge::Bottom, millimetres(18), millimetres(37)).expect("a placed frame");
        let placed = placed_line(line, post.id(), moved_frame);
        assert_eq!(placed.origin(), DVec3::new(137.0, 200.0, 309.0), "and the panel's frame carries it");
        // The model's own frame is the placed frame composed with the line's frame in the document:
        // composing it back with the line lands exactly where the row placed the fastener.
        let line_frame = part.world_placement(line.id()).expect("the line's frame in the part");
        let model = Placement::compose(frame, line_frame.inverse().expect("a rigid inverse")).expect("a model frame");
        let back = Placement::compose(model, line_frame).expect("the line back");
        assert_eq!(back, frame, "the model's line lands where the row placed it");
        assert_eq!(model.translation(), frame.translation(), "and this model's line sits at its own origin");
        assert_eq!(at.far().map(Bore::diameter), Some(millimetres(5)), "and carries the model's main bore");
        assert_eq!(at.near().map(Bore::diameter), Some(millimetres(7)), "with the model's response bore");

        let host_geometry = post.geometry_with_fallbacks().expect("geometry");
        let holes = project.holes_with(Id::new(2).expect("id"), &host_geometry, &[at]).expect("the host's holes");
        assert_eq!(holes.holes().len(), 1, "the panel ahead receives the main bore");
        assert_eq!(holes.holes()[0].diameter(), millimetres(5));

        let board = project.panel(Id::new(5).expect("id")).expect("the board");
        let board_geometry = board.geometry_with_fallbacks().expect("geometry");
        let holes = project.holes_with(Id::new(5).expect("id"), &board_geometry, &[at]).expect("the board's holes");
        assert_eq!(holes.holes().len(), 1, "the panel behind receives the response bore");
        assert_eq!(holes.holes()[0].diameter(), millimetres(7));

        let listed = crate::drilled_holes_of(&project, &testkit::sample_catalog(), at);
        assert_eq!(listed.len(), 2, "the picture lists both bores of a fastener line");
    }

    #[test]
    fn a_joint_derives_its_lines_and_bores_and_follows_the_panels_it_joins() {
        // K13: the joint names the two boards, so the run is laid from the host's end and the bore
        // reaches the panel the record bites into instead of the nearest board the geometry happens
        // to find. Every line names the joint as its source, which is what deleting it takes away.
        use std::f64::consts::FRAC_PI_2;
        let size = model::PanelNominalSize::new(millimetres(720), millimetres(560)).expect("a size");
        let host =
            model::Panel::new(Id::new(2).expect("id"), "Shelf", size, None, millimetres(18), Placement::IDENTITY)
                .expect("a shelf");
        let standing = Placement::new(DVec3::ZERO, DQuat::from_rotation_x(FRAC_PI_2)).expect("a standing board");
        let side =
            model::Panel::new(Id::new(5).expect("id"), "Side", size, None, millimetres(18), standing).expect("a side");
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, vec![host.into(), side.into()]);
        let mut project = Project::new(root).expect("a project");

        let response = Bore::new(millimetres(7), BoreDepth::Blind(millimetres(14))).expect("a response bore");
        let main = Bore::new(millimetres(5), BoreDepth::Blind(millimetres(30))).expect("a main bore");
        let part = part_with_line(Placement::IDENTITY, Some(response), Some(main));
        let fastener = ItemId::new(1, 302).expect("a record");
        let catalogue = fastener_catalogue(fastener);
        let source = MapSource::default().with(fastener, PartRead::Document { document: Box::new(part), hash: hash() });

        let joint = project
            .add_connection(model::ConnectionDraft {
                fastener,
                joints: vec![
                    model::Joint::new(
                        Id::new(2).expect("id"),
                        model::MachiningAnchor::Edge { edge: EdgeRef::Rect { edge: model::RectEdge::Bottom.id() } },
                    ),
                    model::Joint::new(
                        Id::new(5).expect("id"),
                        model::MachiningAnchor::Face { side: model::FaceSide::B },
                    ),
                ],
                span: FastenSpan::Whole,
                rule: None,
                plug: model::Plug::Auto,
                patch: false,
            })
            .expect("a joint");

        let mut cache = PartCache::new();
        let resolved = resolve(&project, &catalogue, &source, &mut cache);
        let lines = resolved.fastening();
        assert!(!lines.is_empty(), "the joint places a run of fasteners");
        assert!(lines.iter().all(|line| line.id() == joint), "every line names the joint it came from");
        assert_eq!(resolved.fastening_parts().len(), lines.len(), "one model copy per fastener");
        assert!(
            resolved.fastening_parts().iter().all(|part| part.source() == joint),
            "a click on the fastener names the joint, so the card edits the one a person meant (U159)"
        );

        let host_geometry =
            project.panel(Id::new(2).expect("id")).expect("the shelf").geometry_with_fallbacks().expect("geometry");
        let holes = project.holes_with(Id::new(2).expect("id"), &host_geometry, lines).expect("the host's holes");
        assert_eq!(holes.holes().len(), lines.len(), "the host receives one bore per fastener");
        assert!(holes.holes().iter().all(|hole| hole.diameter() == millimetres(5)), "the main bore is the model's");

        let side_geometry =
            project.panel(Id::new(5).expect("id")).expect("the side").geometry_with_fallbacks().expect("geometry");
        let behind = project.holes_with(Id::new(5).expect("id"), &side_geometry, lines).expect("the side's holes");
        assert_eq!(behind.holes().len(), lines.len(), "the panel the joint names receives the response bore");
        assert!(behind.holes().iter().all(|hole| hole.diameter() == millimetres(7)));

        // Moving a panel moves the lines with it: the run is derived from the frames, never stored.
        let moved = Placement::new(DVec3::new(100.0, 0.0, 0.0), DQuat::IDENTITY).expect("a moved board");
        project.set_node_placement(Id::new(2).expect("id"), moved).expect("a moved shelf");
        let mut cache = PartCache::new();
        let after = resolve(&project, &catalogue, &source, &mut cache);
        let first = lines[0].origin();
        let moved_first = after.fastening()[0].origin();
        assert!((moved_first.x - first.x - 100.0).abs() < 1.0e-9, "the line followed the shelf it stands on");
    }

    #[test]
    fn a_copy_of_a_records_model_is_picked_as_the_object_that_placed_it() {
        // U159: the copy of a fastener's model is what a click on the fastener reaches, so it names
        // the record a person means — the board for a line they authored, the joint for a run.
        let size = model::PanelNominalSize::new(millimetres(720), millimetres(560)).expect("a size");
        let host =
            model::Panel::new(Id::new(2).expect("id"), "Shelf", size, None, millimetres(18), Placement::IDENTITY)
                .expect("a shelf");
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, vec![host.into()]);
        let mut project = Project::new(root).expect("a project");

        let main = Bore::new(millimetres(5), BoreDepth::Blind(millimetres(30))).expect("a main bore");
        let part = part_with_line(Placement::IDENTITY, None, Some(main));
        let fastener = ItemId::new(1, 302).expect("a record");
        let catalogue = fastener_catalogue(fastener);
        let source = MapSource::default().with(fastener, PartRead::Document { document: Box::new(part), hash: hash() });
        project
            .add_machining(
                Id::new(2).expect("id"),
                model::MachiningAnchor::Edge { edge: EdgeRef::Rect { edge: model::RectEdge::Bottom.id() } },
                model::MachiningParams::Fasten(model::Fastening::new(fastener, FastenSpan::Whole)),
            )
            .expect("a fastener line");

        let mut cache = PartCache::new();
        let resolved = resolve(&project, &catalogue, &source, &mut cache);
        assert!(!resolved.fastening_parts().is_empty(), "the line places a model");
        assert!(
            resolved.fastening_parts().iter().all(|part| part.source() == Id::new(2).expect("id")),
            "an authored line's copy is picked as the board it is drilled into"
        );
    }

    #[test]
    fn a_joint_that_measures_the_patch_lays_its_run_inside_it() {
        // K3's «Учитывать пятно контакта»: the run is only as long as the stretch the two boards
        // share, so the fasteners of a shelf that meets its side from 100 mm onwards start there.
        use std::f64::consts::FRAC_PI_2;
        let size = model::PanelNominalSize::new(millimetres(720), millimetres(560)).expect("a size");
        let host =
            model::Panel::new(Id::new(2).expect("id"), "Shelf", size, None, millimetres(18), Placement::IDENTITY)
                .expect("a shelf");
        let standing =
            Placement::new(DVec3::new(100.0, 0.0, 0.0), DQuat::from_rotation_x(FRAC_PI_2)).expect("a standing board");
        let side =
            model::Panel::new(Id::new(5).expect("id"), "Side", size, None, millimetres(18), standing).expect("a side");
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, vec![host.into(), side.into()]);
        let mut project = Project::new(root).expect("a project");

        let response = Bore::new(millimetres(7), BoreDepth::Blind(millimetres(14))).expect("a response bore");
        let main = Bore::new(millimetres(5), BoreDepth::Blind(millimetres(30))).expect("a main bore");
        let part = part_with_line(Placement::IDENTITY, Some(response), Some(main));
        let fastener = ItemId::new(1, 302).expect("a record");
        let catalogue = fastener_catalogue(fastener);
        let source = MapSource::default().with(fastener, PartRead::Document { document: Box::new(part), hash: hash() });

        project
            .add_connection(model::ConnectionDraft {
                fastener,
                joints: vec![
                    model::Joint::new(
                        Id::new(2).expect("id"),
                        model::MachiningAnchor::Edge { edge: EdgeRef::Rect { edge: model::RectEdge::Bottom.id() } },
                    ),
                    model::Joint::new(
                        Id::new(5).expect("id"),
                        model::MachiningAnchor::Face { side: model::FaceSide::B },
                    ),
                ],
                span: FastenSpan::Whole,
                rule: None,
                plug: model::Plug::Auto,
                patch: true,
            })
            .expect("a joint that measures the patch");

        let mut cache = PartCache::new();
        let resolved = resolve(&project, &catalogue, &source, &mut cache);
        let lines = resolved.fastening();
        assert!(!lines.is_empty(), "the patch is long enough for a run");
        assert!(
            lines.iter().all(|line| line.origin().x >= 100.0 - 1.0e-9),
            "every fastener stands inside the stretch the boards share: {:?}",
            lines.iter().map(|line| line.origin().x).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_joint_laid_by_its_own_rule_places_that_pitch_and_the_record_s_again_when_it_forgets_it() {
        // S4: one joint may be laid by a pitch of its own without its record changing, and the
        // derivation follows the joint's name — the card's count, the viewport's holes and the order
        // package read this one answer (ADR 0150, U159).
        use catalog::{AxisDomain, AxisKey, AxisType, RuleCell, RuleField, RuleOwner, RuleTable, RuleTableParts};
        use std::f64::consts::FRAC_PI_2;
        let size = model::PanelNominalSize::new(millimetres(720), millimetres(560)).expect("a size");
        let host =
            model::Panel::new(Id::new(2).expect("id"), "Shelf", size, None, millimetres(18), Placement::IDENTITY)
                .expect("a shelf");
        let standing = Placement::new(DVec3::ZERO, DQuat::from_rotation_x(FRAC_PI_2)).expect("a standing board");
        let side =
            model::Panel::new(Id::new(5).expect("id"), "Side", size, None, millimetres(18), standing).expect("a side");
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, vec![host.into(), side.into()]);
        let mut project = Project::new(root).expect("a project");

        let response = Bore::new(millimetres(7), BoreDepth::Blind(millimetres(14))).expect("a response bore");
        let main = Bore::new(millimetres(5), BoreDepth::Blind(millimetres(30))).expect("a main bore");
        let part = part_with_line(Placement::IDENTITY, Some(response), Some(main));
        let fastener = ItemId::new(1, 302).expect("a record");
        let source = MapSource::default().with(fastener, PartRead::Document { document: Box::new(part), hash: hash() });

        // The record's own table, plus one a joint may name instead: a 150 / 200 / 150 row.
        let base = fastener_catalogue(fastener);
        let length = |value: i64| Length::from_micrometres(value * 1_000);
        let key = |text: &str| catalog::Slug::new(text).expect("a slug");
        let cells: Vec<RuleCell> = [12, 14, 16, 18, 20, 22]
            .into_iter()
            .map(|thickness| {
                RuleCell::new(
                    [AxisKey::point(catalog::AxisValue::Length(length(thickness)))],
                    [
                        (
                            key("pattern"),
                            catalog::RuleValue::Positions(catalog::Pattern::new(
                                length(150),
                                length(200),
                                length(150),
                                catalog::PatternCount::Fit,
                            )),
                        ),
                        (key("min-wall"), catalog::RuleValue::Length(length(4))),
                        (key("engagement"), catalog::RuleValue::Length(length(12))),
                    ],
                )
            })
            .collect();
        let wide = RuleTable::new(RuleTableParts {
            id: key("wide-runs"),
            label: "A wide row of the same record".to_owned(),
            family: catalog::RuleFamily::Fastener,
            rule: key("wide-pitch"),
            owner: RuleOwner::Item(fastener),
            axes: vec![catalog::RuleAxis::of(
                key("thickness"),
                AxisType::Length,
                AxisDomain::Steps {
                    min: length(12).micrometres(),
                    max: length(22).micrometres(),
                    step: length(2).micrometres(),
                },
            )],
            fields: vec![
                RuleField::new(key("pattern"), catalog::FieldType::Positions, true),
                RuleField::new(key("min-wall"), catalog::FieldType::Length, true),
                RuleField::new(key("engagement"), catalog::FieldType::Length, true),
            ],
            cells,
        })
        .expect("a complete table");
        let mut tables: Vec<RuleTable> = base.rules().iter().cloned().collect();
        tables.push(wide);
        let catalogue = base.with_rules(tables).expect("the tables name their record");

        let joint = project
            .add_connection(model::ConnectionDraft {
                fastener,
                joints: vec![
                    model::Joint::new(
                        Id::new(2).expect("id"),
                        model::MachiningAnchor::Edge { edge: EdgeRef::Rect { edge: model::RectEdge::Bottom.id() } },
                    ),
                    model::Joint::new(
                        Id::new(5).expect("id"),
                        model::MachiningAnchor::Face { side: model::FaceSide::B },
                    ),
                ],
                span: FastenSpan::Whole,
                rule: Some(model::RuleName::new("wide-pitch").expect("a rule name")),
                plug: model::Plug::Auto,
                patch: false,
            })
            .expect("a joint laid by its own row");
        let mut cache = PartCache::new();
        let lines = resolve(&project, &catalogue, &source, &mut cache).fastening().len();
        assert_eq!(lines, 3, "the joint's own 150 / 200 / 150 row on a 720 mm end");

        // The record's own row answers again the moment the joint names none.
        project.set_connection_rule(joint, None).expect("back to the record's rule");
        let mut cache = PartCache::new();
        let lines = resolve(&project, &catalogue, &source, &mut cache).fastening().len();
        assert_eq!(lines, 21, "the record's 32 mm row, 37 mm in, on the same end");
    }

    #[test]
    fn a_workshops_own_table_replaces_the_shipped_pitch_with_no_code_change() {
        // ADR 0260: the record names its rule, and the chain answers whose numbers apply. A workshop's
        // table with the same rule name and the same axis is the one a joint's count comes from, so a
        // shop that spaces its dowels its own way edits a package and not the program.
        use catalog::{AxisDomain, AxisKey, AxisType, RuleCell, RuleField, RuleOwner, RuleTable, RuleTableParts};
        let fastener = ItemId::new(1, 302).expect("a record");
        let base = fastener_catalogue(fastener);
        let length = |value: i64| Length::from_micrometres(value * 1_000);
        let key = |text: &str| catalog::Slug::new(text).expect("a slug");
        let cells: Vec<RuleCell> = [12, 14, 16, 18, 20, 22]
            .into_iter()
            .map(|thickness| {
                RuleCell::new(
                    [AxisKey::point(catalog::AxisValue::Length(length(thickness)))],
                    [
                        (
                            key("pattern"),
                            catalog::RuleValue::Positions(catalog::Pattern::new(
                                length(150),
                                length(200),
                                length(150),
                                catalog::PatternCount::Fit,
                            )),
                        ),
                        (key("min-wall"), catalog::RuleValue::Length(length(4))),
                        (key("engagement"), catalog::RuleValue::Length(length(12))),
                    ],
                )
            })
            .collect();
        let workshop = RuleTable::new(RuleTableParts {
            id: key("side-panel-runs-by-the-shop"),
            label: "The shop's own row".to_owned(),
            family: catalog::RuleFamily::Fastener,
            rule: key("side-panel-runs"),
            owner: RuleOwner::Item(fastener),
            axes: vec![catalog::RuleAxis::of(
                key("thickness"),
                AxisType::Length,
                AxisDomain::Steps {
                    min: length(12).micrometres(),
                    max: length(22).micrometres(),
                    step: length(2).micrometres(),
                },
            )],
            fields: vec![
                RuleField::new(key("pattern"), catalog::FieldType::Positions, true),
                RuleField::new(key("min-wall"), catalog::FieldType::Length, true),
                RuleField::new(key("engagement"), catalog::FieldType::Length, true),
            ],
            cells,
        })
        .expect("a complete table");

        let shipped = base.fastener_positions(fastener, millimetres(18), millimetres(700)).expect("the shipped row");
        let ours = base
            .with_rules([workshop])
            .expect("the shop's table names the record")
            .fastener_positions(fastener, millimetres(18), millimetres(700))
            .expect("the shop's row");
        assert_ne!(shipped.len(), ours.len(), "the shop's pitch is the one that answers: {shipped:?} vs {ours:?}");
        assert_eq!(ours.len(), 3, "a 700 mm end takes the shop's 150 / 200 / 150 and no fourth");
    }

    /// A starter directory with one fastener record and the rule its run is laid by.
    fn fastener_catalogue(fastener: ItemId) -> Catalogue {
        use catalog::{AxisDomain, AxisKey, AxisType, RuleCell, RuleField, RuleOwner, RuleTable, RuleTableParts};
        let length = |value: i64| Length::from_micrometres(value * 1_000);
        let key = |text: &str| catalog::Slug::new(text).expect("a slug");
        let mut cells = Vec::new();
        for thickness in [12, 14, 16, 18, 20, 22] {
            cells.push(RuleCell::new(
                [AxisKey::point(catalog::AxisValue::Length(length(thickness)))],
                [
                    (
                        key("pattern"),
                        catalog::RuleValue::Positions(catalog::Pattern::new(
                            length(32),
                            length(37),
                            length(32),
                            catalog::PatternCount::Fit,
                        )),
                    ),
                    (key("min-wall"), catalog::RuleValue::Length(length(4))),
                    (key("engagement"), catalog::RuleValue::Length(length(12))),
                ],
            ));
        }
        let table = RuleTable::new(RuleTableParts {
            id: key("side-panel-runs"),
            label: "A side panel row".to_owned(),
            family: catalog::RuleFamily::Fastener,
            rule: key("side-panel-runs"),
            owner: RuleOwner::Standard,
            axes: vec![catalog::RuleAxis::of(
                key("thickness"),
                AxisType::Length,
                AxisDomain::Steps {
                    min: length(12).micrometres(),
                    max: length(22).micrometres(),
                    step: length(2).micrometres(),
                },
            )],
            fields: vec![
                RuleField::new(key("pattern"), catalog::FieldType::Positions, true),
                RuleField::new(key("min-wall"), catalog::FieldType::Length, true),
                RuleField::new(key("engagement"), catalog::FieldType::Length, true),
            ],
            cells,
        })
        .expect("a complete table");
        catalog::Starter::new()
            .board("chipboard", 1, "Board 18", "chipboard", millimetres(18))
            .decor("white")
            .fastener(fastener.serial(), "Dowel 8 x 40", millimetres(40), millimetres(8), "side-panel-runs")
            .part(part_of("parts/dowel.z3l"))
            .currency(catalog::Currency::new("RUB", 100).ok())
            .catalogue()
            .expect("the package builds")
            .with_rules([table])
            .expect("the table names the directory's own rule")
    }

    fn hash() -> ContentHash {
        ContentHash::new("9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08").expect("a digest")
    }

    fn part_of(path: &str) -> PartRef {
        PartRef::new(PartPath::new(path).expect("a path"), hash(), None)
    }

    /// A part document holding one drilling line at `at`, with the bores it states.
    fn part_with_line(at: Placement, near: Option<Bore>, far: Option<Bore>) -> Project {
        let spec = model::DrillingSpec::new(near, far, millimetres(30), true).expect("a line spec");
        let segment = model::DrillingSegment::new(Id::new(3).expect("id"), "Line", at, spec).expect("a line");
        let root = Container::new(Id::new(1).expect("id"), "Part", Placement::IDENTITY, vec![segment.into()]);
        Project::new(root).expect("a part document")
    }

    /// A part document holding one instance of `item`, or a body when `item` is `None`.
    fn part_document(item: Option<ItemId>) -> Project {
        let mut children: Vec<Node> = Vec::new();
        if let Some(item) = item {
            children
                .push(model::Instance::new(Id::new(2).expect("id"), "Nested", item, Placement::IDENTITY, None).into());
        }
        let root = Container::new(Id::new(1).expect("id"), "Part", Placement::IDENTITY, children);
        Project::new(root).expect("a part document")
    }

    /// A one-kind directory holding `items`, keyed by record and the part path it names.
    ///
    /// A hinge is not a board, so the fixtures build their own kind with no required rows instead of
    /// borrowing the starter package's: a record whose schema demands a thickness would fail to load
    /// for a reason this test is not about.
    fn catalogue_with(items: &[(ItemId, &str)]) -> Catalogue {
        let hinged = items
            .iter()
            .map(|(id, path)| record(*id, &format!("hinge-{}-{}", id.package(), id.serial())).with_part(part_of(path)));
        directory(hinged)
    }

    /// A record of the test package's one kind.
    fn record(id: ItemId, slug: &str) -> catalog::NomenclatureItem {
        catalog::NomenclatureItem::new(
            id,
            catalog::KindCode::new(1).expect("a kind code"),
            "Hinge",
            catalog::Slug::new(slug).expect("a slug"),
            Default::default(),
        )
        .expect("a record")
    }

    /// A directory of one kind with no required rows, holding `items`.
    fn directory(items: impl IntoIterator<Item = catalog::NomenclatureItem>) -> Catalogue {
        let kinds = catalog::KindRegistry::new([catalog::Kind::new(
            catalog::KindCode::new(1).expect("a kind code"),
            catalog::Slug::new("hinge").expect("a slug"),
            "Hinge",
            [],
            [],
            [],
        )
        .expect("a kind")])
        .expect("one kind");
        Catalogue::new(items, catalog::Registries { kinds, ..catalog::Registries::default() }).expect("a directory")
    }

    /// The same directory with one more record.
    fn with_extra(catalogue: Catalogue, item: catalog::NomenclatureItem) -> Catalogue {
        directory(catalogue.items().cloned().chain([item]))
    }

    /// A scene holding `count` instances of `item`, under the sample project's root.
    fn scene_with(count: u32, item: ItemId) -> (Project, Vec<Id>) {
        let mut project = sample_project();
        let root = project.root().id();
        let mut ids = Vec::new();
        for index in 0..count {
            let id = project
                .add_instance(root, format!("Hinge {index}"), item, Placement::IDENTITY, None)
                .expect("an instance");
            ids.push(id);
        }
        (project, ids)
    }

    #[test]
    fn one_part_document_serves_every_door_and_is_read_once() {
        let hinge = ItemId::new(2, 7).expect("an item");
        let catalogue = catalogue_with(&[(hinge, "parts/hinge.z3l")]);
        let source = MapSource::default()
            .with(hinge, PartRead::Document { document: Box::new(part_document(None)), hash: hash() });
        let (project, doors) = scene_with(2, hinge);
        let mut cache = PartCache::new();

        let resolved = resolve(&project, &catalogue, &source, &mut cache);
        assert!(!resolved.has_failures());
        assert_eq!(source.reads(), vec![hinge], "one hinge is one read, however many doors place it");
        for door in &doors {
            let document = resolved.document(*door).expect("the hinge's contents");
            assert_eq!(document.root().name(), "Part");
        }
        assert_eq!(cache.len(), 1);
        // One record is one parsed document however many doors place it: the frame draws the same
        // `Arc` twice rather than holding two copies of the hinge.
        let first = resolved.document(doors[0]).expect("the first door's hinge");
        let second = resolved.document(doors[1]).expect("the second door's hinge");
        assert!(Arc::ptr_eq(first, second), "two doors share one document");
        assert!(Arc::ptr_eq(first, resolved.document_of(hinge).expect("the record's document")));
    }

    #[test]
    fn an_answer_is_held_until_the_document_or_the_directory_moves() {
        let hinge = ItemId::new(2, 7).expect("an item");
        let catalog = catalogue_with(&[(hinge, "parts/hinge.z3l")]);
        let map = Arc::new(
            MapSource::default()
                .with(hinge, PartRead::Document { document: Box::new(part_document(None)), hash: hash() }),
        );
        let source: Arc<dyn PartSource> = map.clone();
        let (mut project, doors) = scene_with(1, hinge);
        let mut resolve = InstanceResolve::with_source(source);

        let first = resolve.resolve(&project, &catalog, 0).document(doors[0]).cloned().expect("the hinge");
        assert_eq!(map.reads(), vec![hinge], "the first resolve reads the record");
        assert_eq!(resolve.cached(), 1);

        // The same revision and the same directory answer the held document: no walk, no read.
        let again = resolve.resolve(&project, &catalog, 0).document(doors[0]).cloned().expect("the hinge");
        assert!(Arc::ptr_eq(&first, &again), "the held answer is the same document");
        assert_eq!(map.reads(), vec![hinge]);

        // A document edit re-walks the tree, and the record it already read is not read again.
        let root = project.root().id();
        let third = project.add_instance(root, "Second door", hinge, Placement::IDENTITY, None).expect("an instance");
        assert!(resolve.resolve(&project, &catalog, 0).document(third).is_some());
        assert_eq!(map.reads(), vec![hinge], "an unrelated edit re-derives nothing");

        // A reloaded directory may name another file for the same record, so the read cache goes.
        assert!(resolve.resolve(&project, &catalog, 1).document(third).is_some());
        assert_eq!(map.reads(), vec![hinge, hinge], "a moved directory re-reads the record");
    }

    #[test]
    fn a_cycle_is_refused_with_the_chain_spelled_out() {
        let hinge = ItemId::new(2, 7).expect("an item");
        let screw = ItemId::new(2, 8).expect("an item");
        let catalogue = catalogue_with(&[(hinge, "parts/hinge.z3l"), (screw, "parts/screw.z3l")]);
        let source = MapSource::default()
            .with(hinge, PartRead::Document { document: Box::new(part_document(Some(screw))), hash: hash() })
            .with(screw, PartRead::Document { document: Box::new(part_document(Some(hinge))), hash: hash() });
        let (project, doors) = scene_with(1, hinge);

        let resolved = resolve(&project, &catalogue, &source, &mut PartCache::new());
        let state = resolved.state(doors[0]).expect("the door's hinge resolves");
        let InstanceState::Cycle { chain } = state else {
            panic!("a hinge whose screw brings the hinge is a cycle, was {state:?}");
        };
        assert_eq!(chain, &vec![hinge, screw, hinge], "the whole chain, from where the walk started");
        assert_eq!(source.reads(), vec![hinge, screw], "the walk stops at the node it would enter twice");
    }

    #[test]
    fn a_diamond_is_legal_and_reads_the_shared_part_once() {
        let hinge = ItemId::new(2, 7).expect("an item");
        let other = ItemId::new(2, 9).expect("an item");
        let screw = ItemId::new(2, 8).expect("an item");
        let catalogue =
            catalogue_with(&[(hinge, "parts/hinge.z3l"), (other, "parts/hinge.z3l"), (screw, "parts/screw.z3l")]);
        let source = MapSource::default()
            .with(hinge, PartRead::Document { document: Box::new(part_document(Some(screw))), hash: hash() })
            .with(other, PartRead::Document { document: Box::new(part_document(Some(screw))), hash: hash() })
            .with(screw, PartRead::Document { document: Box::new(part_document(None)), hash: hash() });
        let (mut project, first) = scene_with(1, hinge);
        let root = project.root().id();
        project.add_instance(root, "Second hinge", other, Placement::IDENTITY, None).expect("an instance");

        let resolved = resolve(&project, &catalogue, &source, &mut PartCache::new());
        assert!(resolved.document(first[0]).is_some(), "a diamond is normal sharing");
        assert_eq!(source.reads(), vec![hinge, screw, other], "the screw is read for the first hinge only");
    }

    #[test]
    fn a_missing_record_a_missing_file_a_changed_file_and_no_part_are_four_sentences() {
        let absent = ItemId::new(2, 7).expect("an item");
        let lost = ItemId::new(2, 9).expect("an item");
        let moved = ItemId::new(2, 10).expect("an item");
        let catalogue = catalogue_with(&[(lost, "parts/lost.z3l"), (moved, "parts/moved.z3l")]);
        // A record with no part document is a complete record: a material, a service, a bought thing
        // with no shape (`§3`).
        let empty = ItemId::new(2, 8).expect("an item");
        let catalogue = with_extra(catalogue, record(empty, "oak"));
        let other_hash =
            ContentHash::new("00d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08").expect("a digest");
        let source = MapSource::default()
            .with(moved, PartRead::Document { document: Box::new(part_document(None)), hash: other_hash.clone() });

        let mut project = sample_project();
        let root = project.root().id();
        let absent_door = project.add_instance(root, "Absent", absent, Placement::IDENTITY, None).expect("an instance");
        let empty_door = project.add_instance(root, "Empty", empty, Placement::IDENTITY, None).expect("an instance");
        let lost_door = project.add_instance(root, "Lost", lost, Placement::IDENTITY, None).expect("an instance");
        let moved_door = project.add_instance(root, "Moved", moved, Placement::IDENTITY, None).expect("an instance");

        let resolved = resolve(&project, &catalogue, &source, &mut PartCache::new());
        assert!(matches!(resolved.state(absent_door), Some(InstanceState::MissingItem { .. })));
        assert!(matches!(resolved.state(empty_door), Some(InstanceState::NoPart { .. })));
        assert!(matches!(resolved.state(lost_door), Some(InstanceState::MissingPart { .. })));
        let state = resolved.state(moved_door).expect("the moved file's state");
        let InstanceState::PartChanged { recorded, found, .. } = state else {
            panic!("a record linked to one digest and read at another is a notice, was {state:?}");
        };
        assert_eq!(recorded, &hash());
        assert_eq!(found, &other_hash);
    }

    #[test]
    fn a_nesting_past_the_depth_limit_and_a_graph_past_the_budget_are_both_refused() {
        // A chain of records, each bringing the next: deeper than the limit in the first scene.
        let items: Vec<ItemId> = (1..=MAX_PART_DEPTH + 2)
            .map(|n| ItemId::new(2, u32::try_from(n).expect("small")).expect("an item"))
            .collect();
        let catalogue = catalogue_with(&items.iter().map(|id| (*id, "parts/chain.z3l")).collect::<Vec<_>>());
        let mut source = MapSource::default();
        for (index, item) in items.iter().enumerate() {
            let next = items.get(index + 1).copied();
            source = source.with(*item, PartRead::Document { document: Box::new(part_document(next)), hash: hash() });
        }
        let (project, doors) = scene_with(1, items[0]);
        let resolved = resolve(&project, &catalogue, &source, &mut PartCache::new());
        assert!(
            matches!(resolved.state(doors[0]), Some(InstanceState::TooDeep { depth, .. }) if *depth == MAX_PART_DEPTH + 1),
            "the walk stops one level past the limit: {:?}",
            resolved.state(doors[0])
        );
        // A budget smaller than the graph: the same catalogue, a budget of nothing.
        let mut cache = PartCache::new();
        let interior = InteriorLibrary::default();
        let mut walk = Walk {
            catalogue: &catalogue,
            interior: &interior,
            source: &source,
            cache: &mut cache,
            budget: 0,
            resolve: Resolve::default(),
            worlds: BTreeMap::new(),
        };
        let node = model::Instance::new(Id::new(9).expect("id"), "Hinge", items[0], Placement::IDENTITY, None);
        let state = walk.instance(&node, Placement::IDENTITY, &[]);
        assert!(matches!(state, InstanceState::Budget { .. }), "a walk with no budget reads nothing, was {state:?}");
    }

    #[test]
    fn a_resolved_part_reports_the_box_its_contents_fill() {
        let hinge = ItemId::new(2, 7).expect("an item");
        let catalogue = catalogue_with(&[(hinge, "parts/hinge.z3l")]);
        let mut document = part_document(None);
        let root = document.root().id();
        document
            .add_panel(
                root,
                "Leaf",
                model::PanelNominalSize::new(millimetres(700), millimetres(500)).expect("a size"),
                None,
                millimetres(18),
                Placement::IDENTITY,
            )
            .expect("a panel");
        let source =
            MapSource::default().with(hinge, PartRead::Document { document: Box::new(document), hash: hash() });
        let (project, doors) = scene_with(1, hinge);

        let resolved = resolve(&project, &catalogue, &source, &mut PartCache::new());
        let InstanceState::Resolved { bounds: Some(bounds), .. } = resolved.state(doors[0]).expect("the state") else {
            panic!("a part with a panel measures a box, was {:?}", resolved.state(doors[0]));
        };
        assert_eq!(bounds.min(), [units::Length::ZERO; 3]);
        assert_eq!(bounds.size(), [millimetres(700), millimetres(500), millimetres(18)]);
    }

    /// A line a fastener's model drills with: `Ø7` through the first panel, pointing down `-Z`.
    fn through_line() -> Project {
        let turn = DQuat::from_rotation_x(std::f64::consts::PI);
        part_with_line(
            Placement::new(DVec3::new(10.0, 20.0, 30.0), turn).expect("a line"),
            None,
            Some(Bore::through(millimetres(7)).expect("a through bore")),
        )
    }

    #[test]
    fn a_resolved_models_line_arrives_in_the_scene_frame_one_per_placement() {
        // O39: the line lives in the model, and the resolver composes it into the scene where the
        // instance was placed, so two hinges of one record drill where each of them stands.
        let hinge = ItemId::new(2, 7).expect("an item");
        let catalogue = catalogue_with(&[(hinge, "parts/hinge.z3l")]);
        let source =
            MapSource::default().with(hinge, PartRead::Document { document: Box::new(through_line()), hash: hash() });
        let (mut project, doors) = scene_with(2, hinge);
        let first = Placement::new(DVec3::new(100.0, 0.0, 0.0), DQuat::IDENTITY).expect("a place");
        let second = Placement::new(DVec3::new(300.0, 0.0, 0.0), DQuat::IDENTITY).expect("a place");
        project.set_node_placement(doors[0], first).expect("the first place");
        project.set_node_placement(doors[1], second).expect("the second place");

        let resolved = resolve(&project, &catalogue, &source, &mut PartCache::new());
        let lines = resolved.lines();
        assert_eq!(lines.len(), 2, "one line per placed instance");
        assert_eq!(lines[0].id(), doors[0], "the hole names the instance, not the model's own node");
        assert_eq!(lines[0].origin(), DVec3::new(110.0, 20.0, 30.0), "composed with the instance's placement");
        assert_eq!(lines[1].origin(), DVec3::new(310.0, 20.0, 30.0), "and the second one at its own");
        assert_eq!(lines[0].far().map(Bore::diameter), Some(millimetres(7)), "the main bore runs forward");
    }

    #[test]
    fn the_switch_of_one_placement_yields_no_line_and_gives_it_back() {
        let hinge = ItemId::new(2, 7).expect("an item");
        let catalogue = catalogue_with(&[(hinge, "parts/hinge.z3l")]);
        let source =
            MapSource::default().with(hinge, PartRead::Document { document: Box::new(through_line()), hash: hash() });
        let (mut project, doors) = scene_with(1, hinge);
        let mut cache = PartCache::new();
        assert_eq!(resolve(&project, &catalogue, &source, &mut cache).lines().len(), 1);

        project.set_instance_drill(doors[0], false).expect("switch the line off");
        assert!(
            resolve(&project, &catalogue, &source, &mut cache).lines().is_empty(),
            "a placement without drilling yields no line at all"
        );

        project.set_instance_drill(doors[0], true).expect("switch it back on");
        assert_eq!(
            resolve(&project, &catalogue, &source, &mut cache).lines().len(),
            1,
            "and the line is there again, because it was never removed from the model"
        );
    }

    /// A scene of one 700 x 500 x 18 mm board with a hinge placed over it, drilling down.
    fn drilled_scene() -> (Session, Id, Id) {
        let hinge = ItemId::new(2, 7).expect("an item");
        let catalogue = catalogue_with(&[(hinge, "parts/hinge.z3l")]);
        let source =
            MapSource::default().with(hinge, PartRead::Document { document: Box::new(through_line()), hash: hash() });
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        let shelf = project
            .add_panel(
                root,
                "Shelf",
                PanelNominalSize::new(millimetres(700), millimetres(500)).expect("a size"),
                None,
                millimetres(18),
                Placement::IDENTITY,
            )
            .expect("a shelf");
        // The hinge stands 50 mm above the board, and the model's line points down and enters it.
        let over = Placement::new(DVec3::new(100.0, 100.0, 50.0), DQuat::IDENTITY).expect("a place");
        let instance = project.add_instance(root, "Hinge", hinge, over, None).expect("a hinge");
        let session = Session::with_directory(project, catalogue).with_parts(Arc::new(source));
        (session, shelf, instance)
    }

    #[test]
    fn a_models_line_drills_the_host_panel_at_its_own_diameter() {
        let (mut session, shelf, _instance) = drilled_scene();
        session.resolve_instances();
        let holes = session.panel_holes(shelf).expect("the shelf derives its holes");
        assert_eq!(holes.holes().len(), 1, "the model's line drills the board it crosses");
        assert_eq!(holes.holes()[0].diameter(), millimetres(7), "at the model's own diameter");
    }

    #[test]
    fn the_switch_taking_the_line_off_leaves_the_host_undrilled() {
        let (mut session, shelf, instance) = drilled_scene();
        session.resolve_instances();
        assert_eq!(session.panel_holes(shelf).expect("the holes").holes().len(), 1);

        let params = serde_json::json!({ "node": instance.get(), "drill": false });
        session.dispatch(crate::catalogue_cmds::INSTANCE_DRILL_SET_ID, &params).expect("the switch is one command");
        session.resolve_instances();
        assert_eq!(
            session.panel_holes(shelf).expect("the holes").holes().len(),
            0,
            "off means the model's line yields no drilling at all"
        );

        let params = serde_json::json!({ "node": instance.get(), "drill": true });
        session.dispatch(crate::catalogue_cmds::INSTANCE_DRILL_SET_ID, &params).expect("and back on");
        session.resolve_instances();
        assert_eq!(session.panel_holes(shelf).expect("the holes").holes().len(), 1, "the line is still there");
    }

    #[test]
    fn the_same_record_placed_twice_drills_two_hosts_at_their_own_placements() {
        let hinge = ItemId::new(2, 7).expect("an item");
        let catalogue = catalogue_with(&[(hinge, "parts/hinge.z3l")]);
        let source =
            MapSource::default().with(hinge, PartRead::Document { document: Box::new(through_line()), hash: hash() });
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        let mut panels = Vec::new();
        for x in [0.0_f64, 400.0] {
            let at = Placement::new(DVec3::new(x, 0.0, 0.0), DQuat::IDENTITY).expect("a place");
            let panel = project
                .add_panel(
                    root,
                    "Shelf",
                    PanelNominalSize::new(millimetres(300), millimetres(500)).expect("a size"),
                    None,
                    millimetres(18),
                    at,
                )
                .expect("a shelf");
            let over = Placement::new(DVec3::new(x + 100.0, 100.0, 50.0), DQuat::IDENTITY).expect("a place");
            project.add_instance(root, "Hinge", hinge, over, None).expect("a hinge");
            panels.push(panel);
        }
        let mut session = Session::with_directory(project, catalogue).with_parts(Arc::new(source));
        session.resolve_instances();
        for panel in panels {
            assert_eq!(
                session.panel_holes(panel).expect("the holes").holes().len(),
                1,
                "each host derives the hole under its own hinge"
            );
        }
    }

    #[test]
    fn a_line_the_model_cannot_place_is_a_refusal_naming_the_model_and_the_line() {
        // A model whose line stands past the numbers this build can compose is refused where the
        // instance is placed, and the sentence names the line while the state names the record: a
        // hole in the wrong place is worse than a part that says why (O39).
        let hinge = ItemId::new(2, 7).expect("an item");
        let catalogue = catalogue_with(&[(hinge, "parts/hinge.z3l")]);
        // Each frame is inside the scene's 1 km physical bound (U193), and their sum is past it:
        // composition is what cannot place the model's line, not either frame alone.
        let far = Placement::new(DVec3::new(900_000.0, 0.0, 0.0), DQuat::IDENTITY).expect("a frame near the bound");
        let document = part_with_line(far, None, Some(Bore::through(millimetres(7)).expect("a bore")));
        let source =
            MapSource::default().with(hinge, PartRead::Document { document: Box::new(document), hash: hash() });
        let (mut project, doors) = scene_with(1, hinge);
        project.set_node_placement(doors[0], far).expect("a frame past the sum");

        let resolved = resolve(&project, &catalogue, &source, &mut PartCache::new());
        let Some(InstanceState::Refused { item, message }) = resolved.state(doors[0]) else {
            panic!("a line past the numbers is refused, was {:?}", resolved.state(doors[0]));
        };
        assert_eq!(*item, hinge, "the state names the model");
        assert!(message.contains("Line"), "and the sentence names the line: {message}");
        assert!(resolved.lines().is_empty(), "and it contributes no drilling");
    }
}
