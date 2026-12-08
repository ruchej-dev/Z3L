//! Writes the drilled scene a person opens to look at a hole, and guards the copy in the tree.
//!
//! The scene is a plate of two 18 mm boards and three drillings, written as a document that carries
//! what a shop would author: a confirmat's line through both boards, a through bore in the lower one
//! and a blind one in the upper. It exists because a drilling draws no body yet (`plan/debt.md`
//! `[mesh]`): a segment is visible in the tree and its card lists the panels it drills, so a scene is
//! the only way to look at what the tool authored until a bore is painted.
//!
//! The bytes are written by this build — a scene file is a container, and a hand-written one would go
//! stale the day a schema moves — so the writer is an ignored test and the reader is the one that runs:
//!
//! ```sh
//! cargo test -p app --test make_drilled_scene -- --ignored
//! ```

#![allow(clippy::expect_used)]

use std::path::{Path, PathBuf};

use geom::{DQuat, DVec3};
use model::{Bore, BoreDepth, Container, Id, PanelNominalSize, Placement, Project};
use project::SceneFile;
use units::Length;

/// One whole millimetre, the unit a workshop's numbers are written in.
fn mm(value: i64) -> Length {
    Length::from_micrometres(value.saturating_mul(1_000))
}

/// A node id: the document's own space, and one is the root.
fn id(value: u64) -> Id {
    Id::new(value).expect("a non-zero node id")
}

/// The scene the file carries: two 18 mm boards 2 mm apart and three drillings between them.
fn scene() -> Project {
    let root = Container::new(id(1), "Drilled boards", Placement::IDENTITY, Vec::new());
    let mut project = Project::new(root).expect("a document");
    let size = PanelNominalSize::new(mm(700), mm(500)).expect("a valid size");
    project.add_panel(id(1), "Shelf", size, None, mm(18), Placement::IDENTITY).expect("the lower board");
    let cover_at = Placement::new(DVec3::new(0.0, 0.0, 20.0), DQuat::IDENTITY).expect("a placed board");
    project.add_panel(id(1), "Cover", size, None, mm(18), cover_at).expect("the upper board");

    // A confirmat's own line: through the shelf and into the cover, each board drilled its own depth.
    let from_below = Placement::new(DVec3::new(100.0, 100.0, -5.0), DQuat::IDENTITY).expect("a placed segment");
    project
        .add_drilling(
            id(1),
            "Confirmat 7x50",
            from_below,
            Some(Bore::new(mm(7), BoreDepth::Blind(mm(12))).expect("a blind bore")),
            Some(Bore::new(mm(5), BoreDepth::Blind(mm(10))).expect("a blind bore")),
        )
        .expect("the confirmat's line");

    // One bore and nothing behind it: a through hole in the lower board alone.
    let through = Placement::new(DVec3::new(300.0, 250.0, -5.0), DQuat::IDENTITY).expect("a placed segment");
    project
        .add_drilling(id(1), "Through 5", through, Some(Bore::through(mm(5)).expect("a through bore")), None)
        .expect("the through bore");

    // The mouth above the upper board and the axis down into it: the hole a shelf pin would take.
    let down = DQuat::from_rotation_x(std::f64::consts::PI);
    let from_above = Placement::new(DVec3::new(500.0, 350.0, 43.0), down).expect("a placed segment");
    project
        .add_drilling(
            id(1),
            "Blind 8",
            from_above,
            Some(Bore::new(mm(8), BoreDepth::Blind(mm(10))).expect("a blind bore")),
            None,
        )
        .expect("the blind bore");

    project.validate().expect("the scene is a valid document");
    project
}

/// The file the reader loads.
fn path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("recipes").join("drilled-boards.z3l")
}

#[test]
#[ignore = "writes the checked-in scene; run it deliberately and review the diff"]
fn write_the_drilled_scene() {
    SceneFile::new(scene()).write(&path()).expect("the scene file is written");
}

#[test]
fn the_drilled_scene_reads_back_as_two_boards_and_three_drillings() {
    let scene = SceneFile::read(&path()).expect("the checked-in scene reads");
    let document = scene.document();
    let drillings = document.drillings();
    assert_eq!(drillings.len(), 3, "the document holds the three segments it was written with");
    let names: Vec<&str> = drillings
        .iter()
        .map(|at| document.drilling(at.id()).map(|segment| segment.name()).unwrap_or_default())
        .collect();
    assert_eq!(names, ["Confirmat 7x50", "Through 5", "Blind 8"], "each segment keeps its name");
    let confirmat = drillings.first().and_then(|at| document.drilling(at.id())).expect("the first segment");
    assert_eq!(confirmat.near().map(Bore::diameter), Some(mm(7)), "the near bore is the confirmat's drill");
    assert_eq!(confirmat.near().map(Bore::depth), Some(BoreDepth::Blind(mm(12))), "and its depth");
    assert_eq!(confirmat.far().map(Bore::diameter), Some(mm(5)), "the far bore drills the board behind");
    let through = drillings.get(1).and_then(|at| document.drilling(at.id())).expect("the second segment");
    assert_eq!(through.near().map(Bore::depth), Some(BoreDepth::Through), "a through bore states no depth");
    assert!(through.far().is_none(), "and it names no second bore");
}
