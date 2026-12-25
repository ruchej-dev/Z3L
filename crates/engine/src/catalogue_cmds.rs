//! Commands of the catalogue link: a record becoming one node, and an instance becoming ordinary
//! nodes.
//!
//! An instance is a reference (`docs/domain/document.md` §2.3): its placement, pivot, properties and
//! machining are the document's, and its contents are the item's part document, derived on demand.
//! Placing one is `catalogue.insert` — the node that stores the reference and nothing the record
//! owns — and `catalogue.fitting.create` is the fitting door, which accepts only a record whose
//! class is a fitting (level 50) and stores that class on the node. Editing one copy means owning
//! it, and `catalogue.detach` is that single act — the link is dropped, the contents become this
//! document's nodes, and a later change to the item no longer reaches this copy (ADR 0149).
//!
//! Both commands write what this document owns and nothing else: an insert names the record and the
//! placement, and a detach copies the part document the session resolved — the command reads it
//! through [`Deps`] and never opens a file itself. One act is one undo entry, which the session
//! takes around the dispatch.

use model::{
    ClassCode, ContactPlaneId, ContactPlanes, Id, ItemId, Level, Placement, Project, ProjectError, PropertyValue,
    SYSTEM_CLASS,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use text::Message;
use units::Length;

use crate::commands::{CommandError, CommandOutcome, CommandSpec, Deps};
use crate::node_cmds::{parse, validate_name};
use crate::session::Session;

/// Stable id of the insert command.
pub const CATALOGUE_INSERT_ID: &str = "catalogue.insert";

/// User-facing label of the insert command.
pub const CATALOGUE_INSERT_LABEL: Message = Message::CmdInsertRecord;

/// Parameters for `catalogue.insert`.
///
/// The record and the place are the whole request: the node's name and its placeholder box are the
/// record's, so a caller that had to send them could disagree with the directory it inserts from.
/// The parent is the container the node lands in — the armed container or the scene root, exactly
/// as every creation command reads it (ADR 0056).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CatalogueInsert {
    /// Id of the container that receives the instance.
    pub parent: Id,
    /// The catalogue record the new node is an instance of.
    pub item: ItemId,
    /// Placement relative to the parent container: the instance's own origin sits on it.
    pub placement: Placement,
    /// What to do when the library holds no model for the record (ADR 0267).
    #[serde(default)]
    pub on_missing_model: OnMissingModel,
    /// The name the tree shows for the new node; absent uses the record's own name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The contact plane set the record's asset carries, when it has one (H3, U215).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact_planes: Option<ContactPlanes>,
    /// The host face the inserted asset is contacted on, when the pointer met a real host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact_host: Option<CatalogueContact>,
}

/// One contact target plane an inserted asset mates to on a host.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CatalogueContact {
    /// The host node whose target plane receives the asset.
    pub host: Id,
    /// Stable id of the source plane on the inserted node.
    pub source_plane: ContactPlaneId,
    /// Stable id of the target plane on the host node.
    pub target_plane: ContactPlaneId,
    /// In-plane slide along the target plane's `u`/`v` axes.
    #[serde(default)]
    pub slide: [Length; 2],
    /// Spin about the mated normal.
    #[serde(default)]
    pub spin: units::Degrees,
}

/// What an insertion does when the record names a model the library does not hold.
///
/// A hardware model lives in the workshop's own library and a record may have none, so the two
/// answers are both ordinary: a caller that needs geometry asks for a refusal, and one that prices a
/// build takes the box the record's own dimensions describe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OnMissingModel {
    /// Draw the record's own numbers as a box, and place it.
    #[default]
    Phantom,
    /// Refuse the insertion with a sentence naming the record.
    Refuse,
}

/// The registry entry for `catalogue.insert`.
///
/// It declares no [`Creation`](crate::commands::Creation) because what it builds is the record's: a
/// hinge is a fitting and a drawer box is a component, and the command cannot know which it was
/// handed — the level is the record's class, read by whoever offers the insertion.
pub(crate) const INSERT: CommandSpec =
    CommandSpec::new::<CatalogueInsert>(CATALOGUE_INSERT_ID, CATALOGUE_INSERT_LABEL, insert_enabled, insert_run);

/// Whether the parent can receive a node and the directory holds the record.
///
/// An archived record is still a record, so it is insertable here: whether a surface offers it is
/// that surface's question, not the document's (ADR 0226).
fn insert_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<CatalogueInsert>(params, CATALOGUE_INSERT_ID) else {
        return false;
    };
    session.project().is_container(params.parent)
        && (session.catalogue().item(params.item).is_some() || session.interior().asset(params.item).is_some())
}

/// Places one instance of the record as one change.
///
/// The box the record was measured at travels with the node as its fallback (`Instance`), so a
/// scene whose package went away still draws the placeholder where the part stood; an unmeasured
/// record leaves the box empty and the frame draws nothing until a resolve measures it.
fn insert_run(project: &mut Project, deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<CatalogueInsert>(params, CATALOGUE_INSERT_ID)?;
    let asset = deps.interior.asset(params.item);
    let record = if asset.is_none() {
        Some(deps.catalogue.item(params.item).ok_or(CommandError::UnknownRecord { item: params.item })?)
    } else {
        None
    };
    // A promoted asset names the commodity it was linked to, so the order package sees a bought
    // line; an asset linked to a record the directory no longer holds keeps its own id and geometry.
    let target = match asset {
        Some(asset) => asset.linked_item().filter(|item| deps.catalogue.item(*item).is_some()).unwrap_or(params.item),
        None => params.item,
    };
    let linked_record = deps.catalogue.item(target);
    // The box the node falls back to while the record is unresolved: the one its own part document
    // was measured at, or — when the library holds no model — the one its dimensions describe.
    let bounds = match asset {
        Some(asset) => asset.part().bounds(),
        None => match record.and_then(|record| record.part()) {
            // A part file may be recorded without a measured box: the record's own dimensions still
            // give the node a fallback box, so an unresolved file draws a placeholder instead of
            // nothing.
            Some(part) => part.bounds().or_else(|| record.and_then(|record| deps.catalogue.footprint(record))),
            None => {
                let record = record.ok_or(CommandError::UnknownRecord { item: params.item })?;
                match params.on_missing_model {
                    OnMissingModel::Phantom => deps.catalogue.footprint(record),
                    OnMissingModel::Refuse => {
                        return Err(CommandError::MissingModel { command: CATALOGUE_INSERT_ID, item: params.item });
                    }
                }
            }
        },
    };
    let class = asset.and_then(|asset| asset.class()).or_else(|| linked_record.and_then(|record| record.class()));
    let name = params.name.clone().unwrap_or_else(|| {
        asset
            .map(|asset| asset.name().to_owned())
            .or_else(|| linked_record.map(|record| record.name().to_owned()))
            .unwrap_or_else(|| params.item.to_string())
    });
    let id = project.add_instance(params.parent, name, target, params.placement, bounds)?;
    // The record's class becomes the node's, so the tree, an inspector finding and the order package
    // read the same meaning a catalogue card shows; a record the package classes not at all leaves the
    // node unclassified (ADR 0267).
    if let Some(class) = class {
        project.set_property(id, SYSTEM_CLASS, PropertyValue::class(class))?;
    }
    let planes = params.contact_planes.clone().or_else(|| asset.and_then(|asset| asset.contact_planes().cloned()));
    if let Some(planes) = planes {
        project.set_contact_planes(id, planes)?;
    }
    if let Some(contact) = &params.contact_host {
        project.attach_contact(
            id,
            contact.source_plane,
            contact.host,
            contact.target_plane,
            contact.slide,
            contact.spin,
        )?;
    }
    Ok(CommandOutcome::created(id))
}

/// Stable id of the fitting creation command.
pub const CATALOGUE_FITTING_CREATE_ID: &str = "catalogue.fitting.create";

/// User-facing label of the fitting creation command.
pub const CATALOGUE_FITTING_CREATE_LABEL: Message = Message::CmdCreateFitting;

/// Parameters for `catalogue.fitting.create`.
///
/// The node is a bought fitting placed from one catalogue record: the record supplies its class,
/// its name when none is given, its recorded dimensions as the phantom box and its link, exactly
/// as an ordinary instance does (ADR 0149, ADR 0267). The command refuses a record whose class is
/// absent or is not a fitting, so a board or a screw cannot be created through this door by a
/// mistyped id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CatalogueFittingCreate {
    /// Id of the container that receives the fitting instance.
    pub parent: Id,
    /// The catalogue record the new node is an instance of; it must carry a fitting class.
    pub item: ItemId,
    /// Placement relative to the parent container.
    pub placement: Placement,
    /// The name the tree shows; absent uses the record's own name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// The registry entry for `catalogue.fitting.create`.
pub(crate) const FITTING_CREATE: CommandSpec = CommandSpec::new::<CatalogueFittingCreate>(
    CATALOGUE_FITTING_CREATE_ID,
    CATALOGUE_FITTING_CREATE_LABEL,
    fitting_create_enabled,
    fitting_create_run,
)
.creating(crate::commands::Creation::new(Level::Fitting));

/// Whether the parent is a container and the record is a fitting the directory can place.
fn fitting_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<CatalogueFittingCreate>(params, CATALOGUE_FITTING_CREATE_ID) else {
        return false;
    };
    if params.name.as_deref().is_some_and(|name| name.trim().is_empty()) {
        return false;
    }
    let record = session.catalogue().item(params.item);
    session.project().is_container(params.parent) && record.is_some_and(|record| record.class().is_some_and(is_fitting))
}

/// Whether `class` is a fitting class in the registry.
fn is_fitting(class: ClassCode) -> bool {
    class.traits().is_some_and(|traits| traits.level() == Level::Fitting)
}

/// Why `record` is not a fitting, in one sentence naming its class when it has one.
fn not_fitting_reason(record: &catalog::NomenclatureItem) -> String {
    match record.class() {
        None => "the record carries no class".to_owned(),
        Some(class) => match class.label() {
            Some(label) => format!("class {class} ({}) is not a fitting class", label.text(text::Lang::En)),
            None => format!("class {class} is not a fitting class"),
        },
    }
}

/// Places one bought fitting from a catalogue record as one change.
///
/// The class is the record's own and is stored on the node, so the class's mounting surface and
/// the host rules that already exist follow the fitting into the scene (`Attach::Underside` for
/// a runner, `Attach::Face` for a hinge or a handle). The box falls back to the record's own part
/// bounds, then to its recorded dimensions, so a starter record with no model still draws its
/// phantom at the size the workshop bought.
fn fitting_create_run(project: &mut Project, deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<CatalogueFittingCreate>(params, CATALOGUE_FITTING_CREATE_ID)?;
    if let Some(name) = params.name.as_deref() {
        validate_name(name, CATALOGUE_FITTING_CREATE_ID).map_err(|_| CommandError::InvalidParams {
            command: CATALOGUE_FITTING_CREATE_ID,
            message: "the fitting name must contain a non-whitespace character".to_owned(),
        })?;
    }
    let record = deps.catalogue.item(params.item).ok_or(CommandError::UnknownRecord { item: params.item })?;
    let Some(class) = record.class().filter(|class| is_fitting(*class)) else {
        return Err(CommandError::NotFitting {
            command: CATALOGUE_FITTING_CREATE_ID,
            item: params.item,
            name: record.name().to_owned(),
            reason: not_fitting_reason(record),
        });
    };
    let bounds = record.part().and_then(|part| part.bounds()).or_else(|| deps.catalogue.footprint(record));
    let name = params.name.clone().unwrap_or_else(|| record.name().to_owned());
    let id = project.add_classed_instance(params.parent, name, params.item, params.placement, bounds, Some(class))?;
    Ok(CommandOutcome::created(id))
}

/// Stable id of the detach command.
pub const CATALOGUE_DETACH_ID: &str = "catalogue.detach";

/// User-facing label of the detach command.
pub const CATALOGUE_DETACH_LABEL: Message = Message::CmdDetach;

/// Parameters for `catalogue.detach`.
///
/// The node is the instance; its contents are not parameters, because they are the record's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CatalogueDetach {
    /// The instance node to turn into ordinary nodes.
    pub node: Id,
}

/// The registry entry for `catalogue.detach`.
pub(crate) const DETACH: CommandSpec =
    CommandSpec::new::<CatalogueDetach>(CATALOGUE_DETACH_ID, CATALOGUE_DETACH_LABEL, detach_enabled, detach_run)
        .reading_instances();

/// Whether the node is an instance whose part document the session resolved.
///
/// A record that is not in the directory, a file that is gone or one whose hash moved leaves the
/// node a placeholder: there is nothing to copy, so the act is offered only when there is.
fn detach_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<CatalogueDetach>(params, CATALOGUE_DETACH_ID) else {
        return false;
    };
    session.project().is_instance(params.node) && session.instances().document(params.node).is_some()
}

/// Copies the instance's part document into the scene as one change.
fn detach_run(project: &mut Project, deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<CatalogueDetach>(params, CATALOGUE_DETACH_ID)?;
    if project.instance(params.node).is_none() {
        // A node that carries no record has nothing to detach, and the document says so itself.
        return Err(ProjectError::NotAnInstance { id: params.node }.into());
    }
    let contents = deps
        .instances
        .ok_or(CommandError::UndeclaredResolve { command: CATALOGUE_DETACH_ID })?
        .document(params.node)
        .ok_or(CommandError::Unresolved { command: CATALOGUE_DETACH_ID, node: params.node })?;
    project.detach_instance(params.node, contents)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the command that switches an instance's model lines on or off.
pub const INSTANCE_DRILL_SET_ID: &str = "instance.drill.set";

/// User-facing label of the instance's drilling switch.
pub const INSTANCE_DRILL_SET_LABEL: Message = Message::CmdSetInstanceDrill;

/// Parameters for `instance.drill.set`.
///
/// The switch is the placement's, never the record's: two instances of one hinge are drilled
/// differently on one door, and the line in the model is untouched either way (O39, ADR 0272).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InstanceDrillSet {
    /// The instance node whose model lines are switched.
    pub node: Id,
    /// Whether the model's lines drill the panels they cross.
    pub drill: bool,
}

/// The registry entry for `instance.drill.set`.
pub(crate) const INSTANCE_DRILL_SET: CommandSpec = CommandSpec::new::<InstanceDrillSet>(
    INSTANCE_DRILL_SET_ID,
    INSTANCE_DRILL_SET_LABEL,
    instance_drill_set_enabled,
    instance_drill_set_run,
);

/// Whether the node is an instance at all; a switch on anything else is not offered.
fn instance_drill_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<InstanceDrillSet>(params, INSTANCE_DRILL_SET_ID) else {
        return false;
    };
    session.project().is_instance(params.node)
}

/// Switches the instance's model lines in one change.
fn instance_drill_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<InstanceDrillSet>(params, INSTANCE_DRILL_SET_ID)?;
    project.set_instance_drill(params.node, params.drill)?;
    Ok(CommandOutcome::changed())
}

/// Stable id of the command that points the scene's instances at a promoted commodity (N45).
pub const CATALOGUE_RELINK_ID: &str = "catalogue.relink";

/// User-facing label of the relink command.
pub const CATALOGUE_RELINK_LABEL: Message = Message::CmdRelinkAsset;

/// Parameters for `catalogue.relink`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CatalogueRelink {
    /// The interior asset id the instances currently name.
    pub from: ItemId,
    /// The catalogue item id they should name.
    pub to: ItemId,
}

/// The registry entry for `catalogue.relink`.
pub(crate) const RELINK: CommandSpec =
    CommandSpec::new::<CatalogueRelink>(CATALOGUE_RELINK_ID, CATALOGUE_RELINK_LABEL, relink_enabled, relink_run);

/// Whether the asset is one of the interior library and the target is a catalogue record.
fn relink_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<CatalogueRelink>(params, CATALOGUE_RELINK_ID) else {
        return false;
    };
    params.from != params.to
        && params.from.is_interior_asset()
        && session.interior().asset(params.from).is_some()
        && session.catalogue().item(params.to).is_some()
}

/// Points every instance of the asset at the commodity item in one revision.
fn relink_run(project: &mut Project, deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<CatalogueRelink>(params, CATALOGUE_RELINK_ID)?;
    if params.to.is_built_in() || deps.catalogue.item(params.to).is_none() {
        return Err(CommandError::InvalidParams {
            command: CATALOGUE_RELINK_ID,
            message: format!("{} is not a nomenclature item of the directory", params.to),
        });
    }
    project.relink_instances(params.from, params.to)?;
    Ok(CommandOutcome::changed())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::collections::BTreeMap;
    use std::sync::Arc;

    use catalog::{
        Catalogue, ContentHash, Kind, KindCode, KindRegistry, NomenclatureItem, PartPath, PartRef, Registries, Slug,
    };
    use model::{Bounds, Container, ItemId, Node, NodeQuery, Panel, PanelNominalSize, Placement, Project};
    use testkit::{millimetres, sample_project};

    use super::*;
    use crate::parts::{PartRead, PartSource};

    /// A reader over one part document, keyed by the record that carries it.
    #[derive(Debug)]
    struct PartMap {
        documents: BTreeMap<ItemId, PartRead>,
    }

    impl PartSource for PartMap {
        fn read(&self, item: ItemId, _part: &PartRef) -> PartRead {
            self.documents.get(&item).cloned().unwrap_or(PartRead::Missing)
        }
    }

    /// A record of the test's one kind, linked to the part document at `path`.
    fn record(item: ItemId, path: &str) -> NomenclatureItem {
        NomenclatureItem::new(
            item,
            KindCode::new(1).expect("a kind code"),
            "Hinge 35",
            Slug::new("hinge-35").expect("a slug"),
            Default::default(),
        )
        .expect("a record")
        .with_part(PartRef::new(
            PartPath::new(path).expect("a part path"),
            ContentHash::of_bytes(b"hinge"),
            None,
        ))
    }

    /// A directory of the test's one kind carrying `items`.
    fn directory(items: impl IntoIterator<Item = NomenclatureItem>) -> Catalogue {
        let kinds = KindRegistry::new([Kind::new(
            KindCode::new(1).expect("a kind code"),
            Slug::new("hinge").expect("a slug"),
            "Hinge",
            [],
            [],
            [],
        )
        .expect("a kind")])
        .expect("one kind");
        Catalogue::new(items, Registries { kinds, ..Registries::default() }).expect("a directory")
    }

    /// A part document with one board, in the part's own frame.
    fn part() -> Project {
        let panel = Panel::new(
            Id::new(2).expect("id"),
            "Body",
            PanelNominalSize::new(millimetres(35), millimetres(60)).expect("a size"),
            None,
            millimetres(18),
            Placement::IDENTITY,
        )
        .expect("a panel");
        let root = Container::new(Id::new(1).expect("id"), "Hinge 35", Placement::IDENTITY, vec![panel.into()]);
        Project::new(root).expect("a part document")
    }

    /// A session whose scene holds one instance of `item`, resolved through `parts`.
    fn session_with(item: ItemId, read: PartRead) -> (Session, Id) {
        let catalog = directory([record(item, "parts/hinge.z3l")]);
        let mut project = sample_project();
        let root = project.root().id();
        let hinge = project.add_instance(root, "Left hinge", item, Placement::IDENTITY, None).expect("an instance");
        let source: Arc<dyn PartSource> = Arc::new(PartMap { documents: BTreeMap::from([(item, read)]) });
        let mut session = Session::with_directory(project, catalog).with_parts(source);
        session.resolve_instances();
        (session, hinge)
    }

    fn resolved() -> PartRead {
        PartRead::Document { document: Box::new(part()), hash: ContentHash::of_bytes(b"hinge") }
    }

    /// The record of [`record`], measured at `bounds` as a linked part document is.
    fn measured(item: ItemId, bounds: Bounds) -> NomenclatureItem {
        record(item, "parts/hinge.z3l").with_part(PartRef::new(
            PartPath::new("parts/hinge.z3l").expect("a part path"),
            ContentHash::of_bytes(b"hinge"),
            Some(bounds),
        ))
    }

    #[test]
    fn an_inserted_record_puts_its_class_on_the_node_so_the_package_and_the_tree_agree() {
        let item = ItemId::new(2, 7).expect("an item");
        let class = "50.12".parse::<model::ClassCode>().expect("a class code");
        let leg = record(item, "parts/hinge.z3l").classed_as(class);
        let mut session = Session::with_directory(sample_project(), directory([leg]));
        let root = session.project().root().id();
        let params = serde_json::json!({ "parent": root, "item": item, "placement": Placement::IDENTITY });
        let id = session
            .dispatch(CATALOGUE_INSERT_ID, &params)
            .expect("insert")
            .created_id()
            .expect("the insert created a node");
        assert_eq!(session.project().class(id), Some(class), "the record's class is the node's");
    }

    #[test]
    fn inserting_a_record_places_one_instance_that_carries_the_records_box_and_undo_takes_it_away() {
        let item = ItemId::new(2, 7).expect("an item");
        let bounds = Bounds::of_micrometres([0, 0, 0], [35_000, 60_000, 18_000]).expect("a box");
        let mut session = Session::with_directory(sample_project(), directory([measured(item, bounds)]));
        let root = session.project().root().id();
        let at = Placement::IDENTITY
            .with_translation(millimetres(100), millimetres(0), millimetres(0))
            .expect("a placement");
        let params = serde_json::json!({ "parent": root, "item": item, "placement": at });
        assert!(INSERT.enabled(&session, &params), "the root takes an insert and the record is there");

        let created = session.dispatch(CATALOGUE_INSERT_ID, &params).expect("insert").created_id();
        let id = created.expect("the insert created a node");

        let instance = session.project().instance(id).expect("an instance");
        assert_eq!(instance.item(), item, "the node names the record and copies nothing of it");
        assert_eq!(instance.placement(), at);
        assert_eq!(instance.last_known_bounds(), Some(bounds), "the box is the placeholder a resolve measures");
        assert_eq!(session.project().node(id).map(Node::name), Some("Hinge 35"));
        assert_eq!(session.project().parent_of(id), Some(root));

        session.undo().expect("undo the insert");
        assert!(session.project().node(id).is_none(), "one press takes the node away");
    }

    #[test]
    fn an_insert_of_a_record_the_directory_does_not_hold_or_into_a_panel_is_refused() {
        let item = ItemId::new(2, 7).expect("an item");
        let mut session = Session::with_directory(sample_project(), directory([record(item, "parts/hinge.z3l")]));
        let root = session.project().root().id();

        // A record the directory does not hold is not offered and is refused with its id.
        let absent = ItemId::new(9, 9).expect("an item");
        let params = serde_json::json!({ "parent": root, "item": absent, "placement": Placement::IDENTITY });
        assert!(!INSERT.enabled(&session, &params));
        assert!(matches!(
            session.dispatch(CATALOGUE_INSERT_ID, &params),
            Err(CommandError::UnknownRecord { item: id }) if id == absent
        ));

        // A panel cannot own a node, so it is not a parent an insertion lands in.
        let shelf = Id::new(2).expect("the sample shelf");
        let params = serde_json::json!({ "parent": shelf, "item": item, "placement": Placement::IDENTITY });
        assert!(!INSERT.enabled(&session, &params));
        assert!(matches!(session.dispatch(CATALOGUE_INSERT_ID, &params), Err(CommandError::Model(_))));
    }

    #[test]
    fn a_record_the_library_holds_no_model_for_is_a_phantom_or_a_refusal_by_the_callers_word() {
        let item = ItemId::new(2, 7).expect("an item");
        let modeless = NomenclatureItem::new(
            item,
            KindCode::new(1).expect("a kind code"),
            "Hinge 35",
            Slug::new("hinge-35").expect("a slug"),
            Default::default(),
        )
        .expect("a record");
        let mut session = Session::with_directory(sample_project(), directory([modeless]));
        let root = session.project().root().id();

        // The default is the phantom: the record's own numbers stand in, so a build that prices a
        // wardrobe still runs while the workshop's library holds no model of the hinge.
        let params = serde_json::json!({ "parent": root, "item": item, "placement": Placement::IDENTITY });
        let id = session
            .dispatch(CATALOGUE_INSERT_ID, &params)
            .expect("a phantom is placed")
            .created_id()
            .expect("the insert created a node");
        assert!(session.project().is_instance(id));
        assert_eq!(
            session.project().class(id),
            Some(model::ClassCode::UNCLASSIFIED),
            "an unclassed record stays unclassed"
        );
        session.undo().expect("undo");

        // A caller that needs geometry names the refusal, and the sentence names the record.
        let params = serde_json::json!({
            "parent": root,
            "item": item,
            "placement": Placement::IDENTITY,
            "on_missing_model": "refuse"
        });
        let refusal = session.dispatch(CATALOGUE_INSERT_ID, &params).expect_err("there is no model to draw");
        assert!(matches!(refusal, CommandError::MissingModel { item: named, .. } if named == item), "{refusal}");
        let sentence = refusal.to_string();
        assert!(sentence.contains("2-7") && sentence.contains("no model"), "{sentence}");
    }

    #[test]
    fn detaching_copies_the_record_into_the_scene_and_undo_brings_the_link_back() {
        let item = ItemId::new(2, 7).expect("an item");
        let (mut session, hinge) = session_with(item, resolved());
        let nodes_before = session.project().query(&NodeQuery::any()).len();

        session.dispatch(CATALOGUE_DETACH_ID, &serde_json::json!({ "node": hinge })).expect("detach");

        let project = session.project();
        assert!(!project.is_instance(hinge), "the link is gone");
        let group = project.container(hinge).expect("the instance became an ordinary group");
        assert_eq!(group.name(), "Left hinge");
        assert_eq!(group.children().len(), 1, "the record's root came with its board");
        assert!(project.query(&NodeQuery::any()).len() > nodes_before, "the scene owns the contents now");

        // One undo entry, which is what a deliberate copy costs a person who changes their mind.
        session.undo().expect("undo the detach");
        assert!(session.project().is_instance(hinge), "the instance is back");
        assert!(session.project().container(hinge).is_none());
    }

    #[test]
    fn the_instances_are_resolved_for_the_command_that_reads_them_and_no_other() {
        let item = ItemId::new(2, 7).expect("an item");
        let catalog = directory([record(item, "parts/hinge.z3l")]);
        let mut project = sample_project();
        let root = project.root().id();
        let hinge = project.add_instance(root, "Left hinge", item, Placement::IDENTITY, None).expect("an instance");
        let source: Arc<dyn PartSource> = Arc::new(PartMap { documents: BTreeMap::from([(item, resolved())]) });
        let mut session = Session::with_directory(project, catalog).with_parts(source);
        assert_eq!(session.instances().states().count(), 0, "a session resolves nothing until something asks");

        // A command that never looks at the answer does not walk the document to build it: the walk
        // is what cost 0.6 s of the import of `72.k3` (K18).
        let params = serde_json::json!({ "node": hinge, "name": "Hinge 35" });
        session.dispatch(crate::node_cmds::NODE_RENAME_ID, &params).expect("the rename");
        assert_eq!(session.instances().states().count(), 0, "a command that reads no instance pays for none");

        // The command that declared it reads the answer finds it resolved, and copies the part in.
        session.dispatch(CATALOGUE_DETACH_ID, &serde_json::json!({ "node": hinge })).expect("detach");
        assert!(session.instances().state(hinge).is_some(), "the detach resolved the record it copied");
        assert!(!session.project().is_instance(hinge), "and the contents are the scene's now");
    }

    #[test]
    fn a_detach_without_a_resolved_part_or_of_another_node_is_refused() {
        let item = ItemId::new(2, 7).expect("an item");
        // The record is there and the file is not: there is nothing to copy.
        let (mut session, hinge) = session_with(item, PartRead::Missing);
        let params = serde_json::json!({ "node": hinge });
        assert!(!DETACH.enabled(&session, &params), "a placeholder has nothing to detach");
        assert!(matches!(
            session.dispatch(CATALOGUE_DETACH_ID, &params),
            Err(CommandError::Unresolved { node, .. }) if node == hinge
        ));
        assert!(session.project().is_instance(hinge), "a refusal leaves the instance where it stood");

        let shelf = Id::new(2).expect("the sample shelf");
        let params = serde_json::json!({ "node": shelf });
        assert!(!DETACH.enabled(&session, &params), "a shelf carries no record");
        assert!(matches!(session.dispatch(CATALOGUE_DETACH_ID, &params), Err(CommandError::Model(_))));
    }

    #[test]
    fn the_fitting_command_places_each_bought_kind_in_one_undo_entry_with_its_class_and_record() {
        let catalogue = catalog::default_catalogue().expect("the starter package");
        let mut found = Vec::new();
        for slug in ["cup-hinge-overlay", "runner-ball", "handle"] {
            let record = catalogue
                .items()
                .find(|item| item.class().and_then(|class| class.slug()) == Some(slug))
                .unwrap_or_else(|| panic!("the starter package carries {slug}"));
            found.push((slug, record.id(), record.name().to_owned(), record.class().expect("a fitting class")));
        }
        assert_eq!(found.len(), 3, "the three starter fittings");
        for (slug, item, name, class) in found {
            let mut session = Session::with_directory(sample_project(), catalog::default_catalogue().expect("starter"));
            let root = session.project().root().id();
            let at = Placement::IDENTITY
                .with_translation(millimetres(120), units::Length::ZERO, millimetres(40))
                .expect("a placement");
            let revision = session.project().revision();
            let params = serde_json::json!({ "parent": root, "item": item, "placement": at });
            assert!(FITTING_CREATE.enabled(&session, &params), "{slug}: the record is a fitting");
            assert_eq!(FITTING_CREATE.creation_level(), Some(Level::Fitting), "{slug}: it declares a fitting");
            let outcome = session.dispatch(CATALOGUE_FITTING_CREATE_ID, &params).expect("the fitting is created");
            let id = outcome.created_id().expect("a node is created");
            let instance = session.project().instance(id).expect("a fitting instance");
            assert_eq!(instance.item(), item, "{slug}: the record is linked");
            assert_eq!(instance.name(), name, "{slug}: the record names the node");
            assert_eq!(instance.placement(), at, "{slug}: the placement is kept");
            assert_eq!(session.project().class(id), Some(class), "{slug}: the record's class is stored");
            let record = session.catalogue().item(item).expect("the record");
            assert_eq!(
                instance.last_known_bounds(),
                session.catalogue().footprint(record),
                "{slug}: no model, so the record's own dimensions are the phantom box"
            );
            assert_eq!(session.project().revision(), revision.checked_next().expect("one revision"));
            session.undo().expect("one undo removes the fitting");
            assert!(session.project().node(id).is_none(), "{slug}: undo takes it away");
        }
    }

    #[test]
    fn a_fitting_command_refuses_an_unknown_record_and_a_record_that_is_not_a_fitting_with_names() {
        let catalogue = catalog::default_catalogue().expect("the starter package");
        let mut session = Session::with_directory(sample_project(), catalog::default_catalogue().expect("starter"));
        let root = session.project().root().id();
        let absent = ItemId::new(9, 9).expect("an item id");
        let params = serde_json::json!({ "parent": root, "item": absent, "placement": Placement::IDENTITY });
        assert!(!FITTING_CREATE.enabled(&session, &params));
        let refused = session.dispatch(CATALOGUE_FITTING_CREATE_ID, &params).expect_err("no such record");
        assert!(matches!(refused, CommandError::UnknownRecord { item } if item == absent));
        assert!(refused.to_string().contains("9-9"), "the refusal names the missing id: {refused}");

        let bar = catalogue
            .items()
            .find(|item| item.class().is_some_and(|class| !is_fitting(class)))
            .expect("a classed non-fitting record");
        let bar_params = serde_json::json!({ "parent": root, "item": bar.id(), "placement": Placement::IDENTITY });
        assert!(!FITTING_CREATE.enabled(&session, &bar_params));
        let refused = session.dispatch(CATALOGUE_FITTING_CREATE_ID, &bar_params).expect_err("a bar is not a fitting");
        assert!(matches!(refused, CommandError::NotFitting { item, .. } if item == bar.id()));
        let sentence = refused.to_string();
        assert!(
            sentence.contains(bar.name()) && sentence.contains(&bar.class().expect("class").to_string()),
            "the refusal names the record and its class: {sentence}"
        );
        assert!(sentence.contains("not a fitting"), "{sentence}");

        let unclassed = catalogue.items().find(|item| item.class().is_none()).expect("an unclassed board");
        let unclassed_params =
            serde_json::json!({ "parent": root, "item": unclassed.id(), "placement": Placement::IDENTITY });
        assert!(!FITTING_CREATE.enabled(&session, &unclassed_params));
        let refused = session.dispatch(CATALOGUE_FITTING_CREATE_ID, &unclassed_params).expect_err("no class");
        assert!(matches!(refused, CommandError::NotFitting { item, .. } if item == unclassed.id()));
        let sentence = refused.to_string();
        assert!(
            sentence.contains(unclassed.name()) && sentence.contains("no class"),
            "the refusal names the record and says it carries no class: {sentence}"
        );

        // A panel is not a container, so the command refuses it before touching the directory.
        let shelf = Id::new(2).expect("the sample shelf");
        let panel_params = serde_json::json!({ "parent": shelf, "item": bar.id(), "placement": Placement::IDENTITY });
        assert!(!FITTING_CREATE.enabled(&session, &panel_params));
        assert!(session.dispatch(CATALOGUE_FITTING_CREATE_ID, &panel_params).is_err());
    }
}
