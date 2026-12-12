//! Regenerates the two scenes the recipes start from, in this build's file format.
//!
//! A scene is a binary container whose layout moves with the schema, so the fixtures the MCP
//! scenarios serve are written by this build and never edited by hand (ADR 0096: before `1.0` a bump
//! deletes the old loader, so a fixture of an older schema is a file nobody can read).
//!
//! ```sh
//! cargo test -p app --test make_scenes -- --ignored
//! ```
//!
//! `empty-scene.z3l` is the bare document; `wardrobe-start.z3l` is the same document with the product
//! frame id 2 already made, because a recipe cannot create its own product (J17).

#![allow(clippy::expect_used)]

use std::path::{Path, PathBuf};

use model::{ClassCode, Container, Envelope, Id, Placement, Project};
use project::SceneFile;
use units::Length;

/// A node id: the document's own space, and one is the root.
fn id(value: u64) -> Id {
    Id::new(value).expect("a non-zero node id")
}

/// One whole millimetre.
fn mm(value: i64) -> Length {
    Length::from_micrometres(value.saturating_mul(1_000))
}

/// A scene file of this build, written where the recipes read it.
fn path(file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("recipes").join(file)
}

/// The empty document every recipe starts from.
fn empty() -> Project {
    Project::new(Container::new(id(1), "Scene", Placement::IDENTITY, Vec::new())).expect("a document")
}

#[test]
#[ignore = "writes the checked-in scenes; run it deliberately and review the diff"]
fn regenerate_the_recipe_scenes() {
    SceneFile::new(empty()).write(&path("empty-scene.z3l")).expect("the empty scene is written");

    // The wardrobe's frame: 800 wide, 460 deep, 2200 high, at the document's own origin (J13).
    let mut project = empty();
    let root = project.root().id();
    let envelope = Envelope::new(mm(800), mm(460), mm(2_200)).expect("a valid box");
    let frame = project
        .add_product(root, "Распашной шкаф", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
        .expect("the product frame");
    assert_eq!(frame, id(2), "the recipe names the frame as node 2");
    SceneFile::new(project).write(&path("wardrobe-start.z3l")).expect("the wardrobe's start is written");
}

#[test]
fn the_recipe_scenes_read_back_in_this_build_s_format() {
    for file in ["empty-scene.z3l", "wardrobe-start.z3l"] {
        let scene = SceneFile::read(&path(file)).unwrap_or_else(|error| panic!("{file}: {error}"));
        assert_eq!(
            scene.document().schema_version(),
            Project::CURRENT_SCHEMA_VERSION,
            "{file} is written in the format this build reads"
        );
    }
    let scene = SceneFile::read(&path("wardrobe-start.z3l")).expect("the wardrobe's start reads");
    let project = scene.document();
    assert!(project.is_container(id(2)), "the frame is a container the recipe can create parts in");
    assert!(project.product_of(id(2)).is_some(), "and it is a product");
}
