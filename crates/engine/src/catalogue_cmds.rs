//! Commands of the catalogue link: an instance becoming ordinary nodes.
//!
//! An instance is a reference (`docs/domain/document.md` §2.3): its placement, pivot, properties and
//! machining are the document's, and its contents are the item's part document, derived on demand.
//! Editing one copy therefore means owning it, and `catalogue.detach` is that single act — the link
//! is dropped, the contents become this document's nodes, and a later change to the item no longer
//! reaches this copy (ADR 0149).
//!
//! The command is the copy; the undo entry is the session's, so a person who detaches by mistake
//! puts the instance back with one press. What it copies is the part document the session resolved
//! — the command reads it through [`Deps`] and never opens a file itself.

use model::{Id, Project, ProjectError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use text::Message;

use crate::commands::{CommandError, CommandOutcome, CommandSpec, Deps};
use crate::node_cmds::parse;
use crate::session::Session;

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
    CommandSpec::new::<CatalogueDetach>(CATALOGUE_DETACH_ID, CATALOGUE_DETACH_LABEL, detach_enabled, detach_run);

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
        .document(params.node)
        .ok_or(CommandError::Unresolved { command: CATALOGUE_DETACH_ID, node: params.node })?;
    project.detach_instance(params.node, contents)?;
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
    use model::{Container, ItemId, NodeQuery, Panel, PanelNominalSize, Placement, Project};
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
}
