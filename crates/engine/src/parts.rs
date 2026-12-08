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

use catalog::{Catalogue, ContentHash, PartPath, PartRef};
use model::{Bounds, Id, ItemId, Node, Project, Revision};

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

    /// The answer for `project` as `catalogue` and the directory stand, resolving when they moved.
    pub fn resolve(&mut self, project: &Project, catalogue: &Catalogue, directory: u64) -> &Resolve {
        let stamp = InstanceStamp { document: project.revision(), directory };
        if self.stamp == Some(stamp) {
            return &self.answer;
        }
        // A reloaded directory may name a different part file for a record that did not move, so the
        // whole read cache goes with the answer it belonged to.
        if self.stamp.is_some_and(|held| held.directory != directory) {
            self.cache.clear();
        }
        self.answer = resolve(project, catalogue, &*self.source, &mut self.cache);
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

/// Resolves every instance in `project` through `catalogue` and `source`.
///
/// The walk visits instances in tree order, so the answer is stable across runs and a test can assert
/// one node's sentence without sorting. A failure is a state, not an error: the scene keeps drawing
/// and the card reports it (`docs/domain/document.md` §5.4).
pub fn resolve(project: &Project, catalogue: &Catalogue, source: &dyn PartSource, cache: &mut PartCache) -> Resolve {
    let mut walk = Walk { catalogue, source, cache, budget: MAX_PART_BUDGET, resolve: Resolve::default() };
    walk.children(project.root().children(), 1, &[]);
    walk.resolve
}

/// The state of the walk itself: the guards, the chain and the answer being built.
struct Walk<'a> {
    catalogue: &'a Catalogue,
    source: &'a dyn PartSource,
    cache: &'a mut PartCache,
    budget: usize,
    resolve: Resolve,
}

impl Walk<'_> {
    fn children(&mut self, children: &[Node], depth: u32, chain: &[ItemId]) {
        if depth > Project::MAX_ASSEMBLY_DEPTH {
            return;
        }
        for child in children {
            match child {
                Node::Container(container) => self.children(container.children(), depth.saturating_add(1), chain),
                Node::Instance(instance) => {
                    let state = self.instance(instance.item(), chain);
                    self.resolve.states.insert(instance.id(), state);
                }
                Node::Panel(_) | Node::Object(_) | Node::Camera(_) | Node::Light(_) | Node::Drilling(_) => {}
            }
        }
    }

    /// What `item` resolves to, on the way down from `chain`.
    fn instance(&mut self, item: ItemId, chain: &[ItemId]) -> InstanceState {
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
        let Some(record) = self.catalogue.item(item) else {
            return InstanceState::MissingItem { item };
        };
        let Some(part) = record.part() else {
            return InstanceState::NoPart { item };
        };
        let part = part.clone();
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
        let mut down = chain.to_vec();
        down.push(item);
        // A part that cannot resolve makes the instance that brings it unresolvable too: half of a
        // hinge is worse than a placeholder, and the state names the record that broke.
        if let Some(broken) = self.parts(&document, down.as_slice()) {
            return broken;
        }
        let bounds = bounds_of(&document);
        self.resolve.documents.insert(item, Arc::clone(&document));
        InstanceState::Resolved { item, document, bounds }
    }

    /// Walks the instance nodes a part document itself carries, answering the first failure.
    ///
    /// The nested nodes belong to the part document and not to the scene, so their ids are not the
    /// scene's: what comes back is the *reason*, which the enclosing instance takes as its own state.
    /// A part document that brings no instance resolves to nothing here.
    fn parts(&mut self, document: &Project, chain: &[ItemId]) -> Option<InstanceState> {
        fn inner(walk: &mut Walk<'_>, children: &[Node], depth: u32, chain: &[ItemId]) -> Option<InstanceState> {
            if depth > Project::MAX_ASSEMBLY_DEPTH {
                return None;
            }
            for child in children {
                let broken = match child {
                    Node::Container(container) => inner(walk, container.children(), depth.saturating_add(1), chain),
                    Node::Instance(instance) => match walk.instance(instance.item(), chain) {
                        InstanceState::Resolved { .. } | InstanceState::NoPart { .. } => None,
                        failure => Some(failure),
                    },
                    Node::Panel(_) | Node::Object(_) | Node::Camera(_) | Node::Light(_) | Node::Drilling(_) => None,
                };
                if broken.is_some() {
                    return broken;
                }
            }
            None
        }
        inner(self, document.root().children(), 1, chain)
    }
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
    use model::{Container, ItemId, Placement};
    use testkit::{millimetres, sample_project};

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

    fn hash() -> ContentHash {
        ContentHash::new("9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08").expect("a digest")
    }

    fn part_of(path: &str) -> PartRef {
        PartRef::new(PartPath::new(path).expect("a path"), hash(), None)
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
        let mut walk =
            Walk { catalogue: &catalogue, source: &source, cache: &mut cache, budget: 0, resolve: Resolve::default() };
        let state = walk.instance(items[0], &[]);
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
}
