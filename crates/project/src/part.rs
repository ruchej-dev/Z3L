//! The contract a **part document** obeys, and the reader that enforces it.
//!
//! A catalogue record's part document is our own scene file used for a narrower purpose: a small
//! piece of furniture — a hinge, a runner, a handle — with its anchors and its drilling objects, and
//! nothing about a place it will be seen from (ADR 0149, `docs/domain/nomenclature.md` §8). There is
//! one scene format and one loader; this module adds the second *use*, not a second format.
//!
//! The rules are the ones a part cannot break without becoming something else:
//!
//! - exactly one root container, which the scene envelope already guarantees;
//! - no camera and no light, because a part is placed by whoever instantiates it and is never a
//!   scene of its own;
//! - no active camera, for the same reason — a document that names one is a scene, not a part;
//! - only node kinds the format already has, the instance node included: a part may instantiate the
//!   screws it brings, so the part documents of one package form a graph.
//!
//! A violation is a readable load error naming the file and the rule. A part document that carries
//! something this build does not know is refused by the schema check that came before the walk, so
//! the sentence is never a silent reinterpretation.

use std::path::{Path, PathBuf};

use model::{Container, Node, Project};
use thiserror::Error;

use crate::SceneFile;

/// Why a file is not a part document.
#[derive(Debug, Error)]
pub enum PartError {
    /// The file could not be read, parsed or does not carry the current schema.
    #[error("{0}")]
    Scene(#[from] crate::SceneFileError),
    /// The document holds a node a part may not carry.
    #[error("{path} is not a part document: it holds a {kind} node \"{name}\"")]
    ForbiddenNode {
        /// The file that was read.
        path: PathBuf,
        /// The kind of node that is not allowed, in the words a person reads.
        kind: &'static str,
        /// The node's own name, so the maker can find it.
        name: String,
    },
    /// The document names a camera the scene renders from.
    #[error(
        "{path} is not a part document: it names an active camera, and a part is placed by whoever instantiates it"
    )]
    ActiveCamera {
        /// The file that was read.
        path: PathBuf,
    },
}

/// Reads a part document from disk and checks its contract against `path`.
///
/// This is [`SceneFile::read`] plus the walk: the same envelope, the same schema rule, one more
/// sentence that a part document is not a scene.
pub fn read_part(path: &Path) -> Result<SceneFile, PartError> {
    let scene = SceneFile::read(path).map_err(PartError::Scene)?;
    check_part(scene.document(), path)?;
    Ok(scene)
}

/// Parses part-document bytes that a caller already holds, and checks its contract.
///
/// The `path` is only what a refusal prints, so a test or an importer may hand over a name it did
/// not read from disk.
pub fn parse_part(bytes: &[u8], path: &Path) -> Result<SceneFile, PartError> {
    let scene = SceneFile::parse(bytes).map_err(PartError::Scene)?;
    check_part(scene.document(), path)?;
    Ok(scene)
}

/// Checks one document against the part-document contract, naming `path` in a refusal.
pub fn check_part(document: &Project, path: &Path) -> Result<(), PartError> {
    if document.active_camera().is_some() {
        return Err(PartError::ActiveCamera { path: path.to_owned() });
    }
    check_children(document.root(), path, 1)
}

/// Walks the tree, refusing the two kinds a part may not carry.
///
/// The walk is bounded by the document's own depth limit, so a hostile file cannot recurse here
/// after the loader accepted it (`AGENTS.md` §4.4).
fn check_children(container: &Container, path: &Path, depth: u32) -> Result<(), PartError> {
    if depth > Project::MAX_ASSEMBLY_DEPTH {
        return Ok(());
    }
    for child in container.children() {
        match child {
            Node::Container(inner) => check_children(inner, path, depth.saturating_add(1))?,
            Node::Array(array) => check_children(array.container(), path, depth.saturating_add(1))?,
            Node::Camera(camera) => {
                return Err(PartError::ForbiddenNode {
                    path: path.to_owned(),
                    kind: "camera",
                    name: camera.name().to_owned(),
                });
            }
            Node::Light(light) => {
                return Err(PartError::ForbiddenNode {
                    path: path.to_owned(),
                    kind: "light",
                    name: light.name().to_owned(),
                });
            }
            // A part document may carry a drilling segment: a fastener's line lives in its own
            // model and drills on its own switch (O39, ADR 0272).
            Node::Panel(_) | Node::Object(_) | Node::Instance(_) | Node::Drilling(_) => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    use model::{CameraProjection, Container, Id, Instance, ItemId, LightSpec, Placement, Project, PropertyValue};

    /// A part document's worth of nodes: a root with a body, a panel and an instance of a screw.
    fn part_document() -> Project {
        let root = Container::new(
            Id::new(1).expect("id"),
            "Hinge 35",
            Placement::IDENTITY,
            vec![
                Instance::new(
                    Id::new(2).expect("id"),
                    "Screw 3.5 x 16",
                    ItemId::new(2, 9).expect("an item"),
                    Placement::IDENTITY,
                    None,
                )
                .into(),
            ],
        );
        Project::new(root).expect("a document")
    }

    fn path() -> PathBuf {
        PathBuf::from("parts/hinge-35.z3l")
    }

    #[test]
    fn a_part_document_may_hold_bodies_panels_and_the_items_it_brings() {
        let mut document = part_document();
        let root = document.root().id();
        let anchor = document.add_component(root, "Anchor", Placement::IDENTITY).expect("a component");
        assert_eq!(document.instance(anchor), None, "a component is not an instance");
        check_part(&document, &path()).expect("a part document");

        // A person's own property on a part's node is ordinary document data and no violation.
        let screw = document.root().children().first().map(Node::id).expect("the screw");
        document
            .set_property(
                screw,
                "fastener.length",
                PropertyValue::Length { value: units::Length::from_millimetres(16).expect("16 mm") },
            )
            .expect("a property");
        check_part(&document, &path()).expect("a property is not a node kind");

        // An asset's part document root may carry its contact plane set (H3, U215).
        let pid = model::ContactPlaneId::new(1).expect("plane id");
        let plane = model::ContactPlane::new(pid, [units::Length::ZERO; 3], geom::DVec3::Z).expect("a contact plane");
        document.add_contact_plane(document.root().id(), plane).expect("the root carries a contact plane");
        assert!(document.primary_contact_plane(document.root().id()).is_some());
        check_part(&document, &path()).expect("a contact plane is document data");
    }

    #[test]
    fn a_camera_a_light_and_an_active_camera_are_all_refused_by_name() {
        let mut document = part_document();
        let root = document.root().id();
        document.add_camera(root, "Presentation", Placement::IDENTITY, CameraProjection::DEFAULT).expect("a camera");
        let refused = check_part(&document, &path());
        assert!(
            matches!(&refused, Err(PartError::ForbiddenNode { kind, name, .. }) if *kind == "camera" && name == "Presentation"),
            "the refusal names the node: {refused:?}"
        );

        let mut document = part_document();
        let root = document.root().id();
        document.add_light(root, "Key", Placement::IDENTITY, LightSpec::sun([1.0; 3], 1.0)).expect("a light");
        assert!(matches!(check_part(&document, &path()), Err(PartError::ForbiddenNode { kind: "light", .. })));

        let mut document = part_document();
        let root = document.root().id();
        let camera = document
            .add_camera(root, "Presentation", Placement::IDENTITY, CameraProjection::DEFAULT)
            .expect("a camera");
        // The active camera is its own rule, and it is read before the walk: a document that names
        // one is a scene even when every node of it would be legal in a part.
        assert!(document.set_active_camera(Some(camera)).is_ok());
        assert!(matches!(check_part(&document, &path()), Err(PartError::ActiveCamera { .. })));
    }
}
