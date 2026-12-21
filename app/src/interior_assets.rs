//! The shell's side of the interior asset library (N45): saving a scene selection as one
//! origin-zero part document, promoting an asset to a nomenclature item, and reloading the two
//! workspace snapshots.
//!
//! `engine` never touches the filesystem and `catalog` never reads a scene document, so the two
//! meet here: the model extracts the part at the origin, `project` checks it against the part
//! contract, the catalogue's interior store writes it, and the shell swaps the new library snapshot
//! into every tab. Promotion writes the commodity record and the same part bytes into the workshop
//! package, then the scene relinks its instances in one command and one undo entry.

use std::path::Path;
use std::sync::Arc;

use catalog::{AssetDraft, InteriorLibrary, InteriorStore, PromoteRequest, Promoted, Slug};
use model::{Bounds, Id, ItemId, Node, Project};
use units::Length;

/// Saves the selected nodes as one origin-zero asset in the workspace library.
pub(crate) fn save_selection(
    project: &Project,
    selection: &[Id],
    name: &str,
    folder: &str,
    store: &InteriorStore,
) -> Result<(InteriorLibrary, ItemId), String> {
    let top: Vec<Id> = project
        .top_most_nodes(selection)
        .into_iter()
        .filter(|id| {
            *id != project.root().id() && !matches!(project.node(*id), Some(Node::Camera(_) | Node::Light(_)) | None)
        })
        .collect();
    if top.is_empty() {
        return Err("select a node to save as an asset".to_owned());
    }
    let part = project.extract_part(selection, name).map_err(|error| error.to_string())?;
    project::check_part(&part, Path::new("part.z3l")).map_err(|error| error.to_string())?;
    let class = top.iter().find_map(|id| project.class(*id));
    let appearance = top.iter().find_map(|id| project.node_render_appearance(*id));
    let planes = part.contact_planes(part.root().id());
    let bounds = part.bounds_local(part.root().id()).and_then(|(min, max)| {
        let corner = |point: geom::DVec3| -> Option<[i64; 3]> {
            Some([
                Length::from_millimetres_f64(point.x)?.micrometres(),
                Length::from_millimetres_f64(point.y)?.micrometres(),
                Length::from_millimetres_f64(point.z)?.micrometres(),
            ])
        };
        Bounds::of_micrometres(corner(min)?, corner(max)?).ok()
    });
    let bytes = project::SceneFile::new(part).to_bytes().map_err(|error| error.to_string())?;
    let library = store.read().map_err(|error| error.to_string())?;
    let draft = AssetDraft {
        name: name.to_owned(),
        folder: Slug::new(folder).map_err(|error| error.to_string())?,
        class,
        contact_planes: planes,
        render_material: appearance,
        bounds,
        part: bytes,
        thumbnail: None,
    };
    store.save_asset(&library, &draft).map_err(|error| error.to_string())
}

/// Promotes an asset to a nomenclature item (or links it to an existing one).
pub(crate) fn promote(
    store: &InteriorStore,
    catalogue_root: &Path,
    library: &InteriorLibrary,
    request: PromoteRequest,
) -> Result<Promoted, String> {
    store.promote(catalogue_root, library, &request).map_err(|error| error.to_string())
}

/// Reads the workshop's catalogue snapshot again after a promotion wrote into a package.
pub(crate) fn reload_catalogue(root: &Path) -> Result<Arc<catalog::Catalogue>, String> {
    let start = crate::catalogue_watch::open(Some(root));
    match start.refusal {
        Some(refusal) => Err(refusal),
        None => Ok(Arc::new(start.catalogue)),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::fs;

    use catalog::{CatalogueSource, ContentHash, InteriorStore, PartRef, PromoteRequest};
    use model::{ContactPlane, Container, Geometry, Id, Mesh, Placement, Project, PropertyValue, SYSTEM_CLASS};
    use units::Length;

    use super::*;

    fn mm(value: i64) -> Length {
        Length::from_millimetres(value).expect("mm")
    }

    /// A scene with one mesh prop placed on grid coordinates, classed and carrying a contact plane.
    fn scene_with_chair() -> (Project, Id) {
        let root = Container::new(Id::new(1).expect("id"), "Room", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root_id = project.root().id();
        let mesh = Mesh::cuboid([mm(100), mm(100), mm(100)], [mm(520), mm(520), mm(550)]).expect("a body");
        let placed = Placement::IDENTITY.with_translation(mm(1500), mm(2000), Length::ZERO).expect("placed");
        let chair = project.add_object(root_id, "Chair", placed, Geometry::mesh(mesh)).expect("a chair");
        project
            .set_property(chair, SYSTEM_CLASS, PropertyValue::class("85.03".parse().expect("a class")))
            .expect("classed");
        let plane = ContactPlane::new(
            model::ContactPlaneId::new(1).expect("plane id"),
            [mm(210), mm(210), Length::ZERO],
            -geom::DVec3::Z,
        )
        .expect("a plane");
        project.add_contact_plane(chair, plane).expect("a plane");
        (project, chair)
    }

    /// A workshop catalogue folder with one connected package numbered 7 and one property-free kind.
    fn workshop_catalogue(root: &std::path::Path) {
        fs::create_dir_all(root.join("packages/shop/items")).expect("the package");
        fs::write(root.join("directory.json"), r#"{"version":1,"packages":["shop"]}"#).expect("the listing");
        fs::write(root.join("packages/shop/manifest.json"), r#"{"version":2,"id":7,"name":"Shop"}"#)
            .expect("the manifest");
        fs::write(
            root.join("packages/shop/registry.json"),
            r#"{"version":2,"kinds":[{"code":1,"slug":"sink","label":"Sink","accepts":[],"required":[]}]}"#,
        )
        .expect("the registry");
    }

    #[test]
    fn saving_a_selection_writes_one_origin_zero_part_with_its_metadata_and_folders() {
        let (project, chair) = scene_with_chair();
        let root = testkit::scratch_dir("interior-assets-save");
        let store = InteriorStore::at(root.join("interior"));
        let (library, asset) = save_selection(&project, &[chair], "Chair", "seating", &store).expect("saved");
        assert_eq!(library.asset(asset).map(|a| a.name()), Some("Chair"));
        assert_eq!(library.asset(asset).map(|a| a.folder().as_str()), Some("seating"));
        assert_eq!(library.asset(asset).and_then(|a| a.class()), Some("85.03".parse().expect("class")));
        assert!(library.asset(asset).and_then(|a| a.contact_planes()).is_some());
        // A second asset in another semantic folder: the tree is by meaning and both reload.
        let (_, decor) = save_selection(&project, &[chair], "Vase", "decor", &store).expect("saved");
        let reloaded = store.read().expect("reload");
        assert_eq!(reloaded.assets_in("seating").count(), 1);
        assert_eq!(reloaded.assets_in("decor").count(), 1);
        assert_eq!(reloaded.asset(decor).map(|a| a.folder().as_str()), Some("decor"));
        // The saved part is a valid part document at the origin: its geometry starts at zero and its
        // root carries the contact plane.
        let part = reloaded.asset(asset).expect("the asset").part().clone();
        let bytes = fs::read(root.join("interior").join(part.path().as_str())).expect("the part file");
        assert_eq!(ContentHash::of_bytes(&bytes), *part.hash());
        let scene = project::parse_part(&bytes, std::path::Path::new("chair.z3l")).expect("a part document");
        let document = scene.document();
        let (min, _) = document.bounds_local(document.root().id()).expect("the part has bounds");
        assert!(min.x.abs() < 1.0e-6 && min.y.abs() < 1.0e-6 && min.z.abs() < 1.0e-6, "{min:?}");
        assert_eq!(
            document.contact_planes(document.root().id()).map(|set| set.len()),
            Some(1),
            "the plane travels on the root"
        );
    }

    #[test]
    fn promoting_a_sink_links_a_nomenclature_item_sharing_the_same_part() {
        let (project, chair) = scene_with_chair();
        let root = testkit::scratch_dir("interior-assets-promote");
        let store = InteriorStore::at(root.join("interior"));
        let catalogue = root.join("nomenclature");
        workshop_catalogue(&catalogue);
        let (library, asset) = save_selection(&project, &[chair], "Sink 600", "fixtures", &store).expect("saved");
        let request = PromoteRequest {
            asset,
            item: None,
            package: Some("shop".to_owned()),
            kind: Some(catalog::KindCode::new(1).expect("a kind")),
            name: Some("Sink 600".to_owned()),
            slug: Some("sink-600".to_owned()),
            props: Default::default(),
        };
        let promoted = promote(&store, &catalogue, &library, request).expect("promoted");
        assert!(promoted.created);
        assert_eq!(promoted.item.package(), 7);
        let snapshot = catalog::FolderSource::at(&catalogue).snapshot().expect("the catalogue reads");
        let record = snapshot.item(promoted.item).expect("the record");
        let asset_part = promoted.library.asset(asset).expect("the asset").part();
        assert_eq!(record.part().map(PartRef::hash), Some(asset_part.hash()), "the item shares the part");
        assert_eq!(record.class(), Some("85.03".parse().expect("class")));
        // Linking a second asset to the same item reuses the record and the part bytes.
        let (library, second) = save_selection(&project, &[chair], "Sink 600 b", "fixtures", &store).expect("saved");
        let linked = promote(
            &store,
            &catalogue,
            &library,
            PromoteRequest {
                asset: second,
                item: Some(promoted.item),
                package: None,
                kind: None,
                name: None,
                slug: None,
                props: Default::default(),
            },
        )
        .expect("linked");
        assert!(!linked.created);
        assert_eq!(linked.item, promoted.item);
        assert_eq!(linked.library.linked_item_of(second), Some(promoted.item));
    }
}
