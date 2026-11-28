//! A part document is a scene file under a contract, and the reader is the same reader.
//!
//! What a part may not carry is the whole point of the check: a hinge placed in a door is not a
//! scene, so a camera or a light in it is a modelling error and a readable refusal, never a document
//! the editor opens and then cannot place (ADR 0149, `docs/domain/nomenclature.md` §8).

#![allow(clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use model::{CameraProjection, Container, Id, Instance, ItemId, LightSpec, Placement, Project};
use project::{PartError, SceneFile, read_part};

/// A unique directory under the system temporary directory, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_nanos()).unwrap_or(0);
        let name = format!("part-{tag}-{}-{nanos}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).expect("create the temporary directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn id(value: u64) -> Id {
    Id::new(value).expect("a non-zero id")
}

/// A hinge: one body and the screw item it brings.
fn hinge() -> Project {
    let root = Container::new(
        id(1),
        "Hinge 35",
        Placement::IDENTITY,
        vec![
            Instance::new(
                id(2),
                "Screw 3.5 x 16",
                ItemId::new(2, 9).expect("a record"),
                Placement::IDENTITY,
                Some(model::Bounds::of_micrometres([0, 0, 0], [4_000, 4_000, 16_000]).expect("a box")),
            )
            .into(),
        ],
    );
    Project::new(root).expect("a part document")
}

#[test]
fn a_part_document_written_by_this_build_reads_back_as_one() {
    let temp = TempDir::new("hinge");
    let path = temp.path().join("hinge-35.z3l");
    SceneFile::new(hinge()).write(&path).expect("the part document is written");

    let part = read_part(&path).expect("a part document");
    assert_eq!(part.document(), &hinge());
    let screw = part.document().root().children().first().expect("the screw node");
    assert!(screw.as_instance().is_some(), "the parts inside a part document are instances too");
}

#[test]
fn a_scene_with_a_camera_is_refused_as_a_part_document_by_name() {
    let mut document = hinge();
    let root = document.root().id();
    document.add_camera(root, "Presentation", Placement::IDENTITY, CameraProjection::DEFAULT).expect("a camera");
    let temp = TempDir::new("scene");
    let path = temp.path().join("not-a-part.z3l");
    SceneFile::new(document).write(&path).expect("the scene is written");

    let message = match read_part(&path) {
        Ok(_) => panic!("a scene with a camera is not a part document"),
        Err(error) => error.to_string(),
    };
    assert!(message.contains("not-a-part.z3l"), "the refusal names the file: {message}");
    assert!(message.contains("Presentation"), "the refusal names the node: {message}");
}

#[test]
fn a_light_is_refused_the_same_way_a_camera_is() {
    let mut document = hinge();
    let root = document.root().id();
    document.add_light(root, "Key", Placement::IDENTITY, LightSpec::sun([1.0, 0.98, 0.95], 2.0)).expect("a light");
    let error = project::check_part(&document, Path::new("parts/hinge.z3l"));
    assert!(matches!(error, Err(PartError::ForbiddenNode { kind: "light", .. })), "{error:?}");
}
