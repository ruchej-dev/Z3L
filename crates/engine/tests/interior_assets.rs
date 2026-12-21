//! N45 acceptance at the command layer: an interior asset is one origin-zero geometry source that
//! four scene instances share, its class and contact plane travel to each instance, and promoting
//! it relinks the scene to the commodity record in one undo entry.
#![allow(clippy::expect_used)]

use std::sync::Arc;

use catalog::{ContentHash, InteriorAsset, InteriorLibrary, PartPath, PartRef, Slug, default_folders};
use engine::{CATALOGUE_INSERT_ID, CATALOGUE_RELINK_ID, CatalogueInsert, CatalogueRelink, Session};
use engine::{PartRead, PartSource};
use model::{
    Bounds, ClassCode, ContactPlane, ContactPlaneId, ContactPlanes, Container, Geometry, Id, ItemId, Mesh, Placement,
    Project,
};
use units::Length;

fn mm(value: i64) -> Length {
    Length::from_millimetres(value).expect("mm")
}

fn id(value: u64) -> Id {
    Id::new(value).expect("id")
}

/// A reader over one part document, keyed by the record that carries it.
#[derive(Debug)]
struct PartMap {
    item: ItemId,
    read: PartRead,
}

impl PartSource for PartMap {
    fn read(&self, item: ItemId, _part: &PartRef) -> PartRead {
        if item == self.item { self.read.clone() } else { PartRead::Missing }
    }
}

/// The asset's origin-zero part document: a chair seat as one body starting at the origin.
fn chair_part() -> Project {
    let root = Container::new(id(1), "Chair", Placement::IDENTITY, Vec::new());
    let mut project = Project::new(root).expect("a part document");
    let root_id = project.root().id();
    let mesh = Mesh::cuboid([Length::ZERO; 3], [mm(420), mm(420), mm(450)]).expect("a chair body");
    project.add_object(root_id, "Chair body", Placement::IDENTITY, Geometry::mesh(mesh)).expect("a body");
    project
}

fn asset_library() -> (InteriorLibrary, ItemId, PartRef, ContactPlane) {
    let hash = ContentHash::of_bytes(b"chair v1");
    let part = PartRef::new(
        PartPath::new("parts/chair.z3l").expect("a path"),
        hash,
        Bounds::of_micrometres([0, 0, 0], [420_000, 420_000, 450_000]).ok(),
    );
    let plane_id = ContactPlaneId::new(1).expect("plane id");
    let plane = ContactPlane::new(plane_id, [mm(210), mm(210), Length::ZERO], -geom::DVec3::Z).expect("a plane");
    let asset_id = ItemId::new(ItemId::INTERIOR_PACKAGE, 1).expect("an asset id");
    let class: ClassCode = "80.01".parse().expect("a chair class");
    let asset = InteriorAsset::new(
        asset_id,
        "Chair",
        Slug::new("seating").expect("a folder"),
        Some(class),
        Some(ContactPlanes::new(vec![plane.clone()]).expect("plane set")),
        None,
        None,
        part.clone(),
        None,
    )
    .expect("an asset record");
    let library = InteriorLibrary::new(default_folders().expect("folders"), vec![asset], 2).expect("a library");
    (library, asset_id, part, plane)
}

#[test]
fn four_instances_of_one_asset_share_one_geometry_and_carry_its_class_and_plane() {
    let (library, asset_id, part, plane) = asset_library();
    let hash = part.hash().clone();
    let source =
        Arc::new(PartMap { item: asset_id, read: PartRead::Document { document: Box::new(chair_part()), hash } });
    let root = Container::new(id(1), "Room", Placement::IDENTITY, Vec::new());
    let project = Project::new(root).expect("a project");
    let mut session = Session::new(project).with_interior(library).with_parts(source);
    let root_id = session.project().root().id();
    let mut placed = Vec::new();
    for index in 0..4 {
        let placement =
            Placement::IDENTITY.with_translation(mm(index * 500), Length::ZERO, Length::ZERO).expect("place");
        let params = CatalogueInsert {
            parent: root_id,
            item: asset_id,
            placement,
            on_missing_model: engine::OnMissingModel::Phantom,
            name: None,
            contact_planes: None,
            contact_host: None,
        };
        let value = serde_json::to_value(&params).expect("params");
        let outcome = session.dispatch(CATALOGUE_INSERT_ID, &value).expect("insert the asset");
        let id = outcome.created_id().expect("a created node");
        placed.push(id);
        assert_eq!(session.project().instance(id).map(model::Instance::item), Some(asset_id));
        assert_eq!(session.project().class(id), Some("80.01".parse().expect("class")));
        assert_eq!(session.project().primary_contact_plane(id).map(|p| p.normal()), Some(plane.normal()));
    }
    session.resolve_instances();
    let answer = session.instances();
    let first = answer.document(placed[0]).cloned().expect("the asset resolves");
    for id in &placed {
        let document = answer.document(*id).cloned().expect("every instance resolves");
        assert!(Arc::ptr_eq(&first, &document), "four instances share one resolved geometry");
    }
    assert_eq!(answer.document_of(asset_id).map(Arc::as_ptr), Some(Arc::as_ptr(&first)));
}

#[test]
fn promoting_an_asset_relinks_its_scene_instances_in_one_undo_entry() {
    let (library, asset_id, part, _) = asset_library();
    let hash = part.hash().clone();
    let source =
        Arc::new(PartMap { item: asset_id, read: PartRead::Document { document: Box::new(chair_part()), hash } });
    let root = Container::new(id(1), "Room", Placement::IDENTITY, Vec::new());
    let project = Project::new(root).expect("a project");
    let mut session = Session::new(project).with_interior(library).with_parts(source);
    let root_id = session.project().root().id();
    let params = CatalogueInsert {
        parent: root_id,
        item: asset_id,
        placement: Placement::IDENTITY,
        on_missing_model: engine::OnMissingModel::Phantom,
        name: None,
        contact_planes: None,
        contact_host: None,
    };
    let value = serde_json::to_value(&params).expect("params");
    let chair = session.dispatch(CATALOGUE_INSERT_ID, &value).expect("insert").created_id().expect("node");
    // The commodity record the asset was promoted to: a catalogue item of the sample directory.
    let commodity = testkit::sample_material_id();
    session.set_catalogue(Arc::new(testkit::sample_catalog()));
    let relink = CatalogueRelink { from: asset_id, to: commodity };
    let value = serde_json::to_value(&relink).expect("params");
    session.dispatch(CATALOGUE_RELINK_ID, &value).expect("relink");
    assert_eq!(session.project().instance(chair).map(model::Instance::item), Some(commodity));
    session.undo().expect("one undo restores the asset id");
    assert_eq!(session.project().instance(chair).map(model::Instance::item), Some(asset_id));
}
