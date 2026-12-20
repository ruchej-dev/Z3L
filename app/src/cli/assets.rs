//! `z3l assets`: the workspace's interior asset library without a window (N45).
//!
//! The same catalogue store and shell save path the window uses: `list` reads the library and
//! prints its folders and assets, `save` extracts the named nodes of a saved scene into one
//! origin-zero part document, and `promote` creates or links a nomenclature item sharing that part.

use std::path::Path;

use catalog::{CatalogueSource, InteriorLibrary, InteriorStore, PromoteRequest};

use super::{AssetsAction, AssetsArgs, CliError};
use crate::settings_store::SettingsStore;

/// Performs one `z3l assets` line.
pub fn perform(args: &AssetsArgs) -> Result<String, CliError> {
    let store = SettingsStore::for_workspace();
    let catalogue_root = store.catalogue_root();
    perform_with(args, store.interior().as_ref(), catalogue_root.as_deref())
}

/// The same over explicit workspace folders, so a test drives the command without the developer's
/// own config directory.
pub(crate) fn perform_with(
    args: &AssetsArgs,
    store: Option<&InteriorStore>,
    catalogue_root: Option<&Path>,
) -> Result<String, CliError> {
    let Some(store) = store else {
        return Err(CliError::Asset("the workspace has no folder for the interior asset library".to_owned()));
    };
    match &args.action {
        AssetsAction::List { folder } => {
            let library = store.read().map_err(|error| CliError::Asset(error.to_string()))?;
            Ok(listing(&library, folder.as_deref()))
        }
        AssetsAction::Save { scene, nodes, name, folder } => {
            let file = project::SceneFile::read(scene).map_err(|error| CliError::Asset(error.to_string()))?;
            let (_, id) = crate::interior_assets::save_selection(file.document(), nodes, name, folder, store)
                .map_err(CliError::Asset)?;
            Ok(format!("saved {id} `{name}` in `{folder}`"))
        }
        AssetsAction::Promote { asset, item, package, kind, name, slug } => {
            let library = store.read().map_err(|error| CliError::Asset(error.to_string()))?;
            let root =
                catalogue_root.ok_or_else(|| CliError::Asset("the workspace has no catalogue folder".to_owned()))?;
            let (kind_code, props) = match (&item, kind) {
                (Some(_), _) => (None, Default::default()),
                (None, Some(slug)) => {
                    let snapshot = catalog::FolderSource::at(root)
                        .snapshot()
                        .map_err(|error| CliError::Asset(error.to_string()))?;
                    let kind = snapshot
                        .kinds()
                        .by_slug(slug)
                        .ok_or_else(|| CliError::Asset(format!("the catalogue declares no kind `{slug}`")))?;
                    (Some(kind.code()), Default::default())
                }
                (None, None) => {
                    return Err(CliError::Usage(
                        "assets promote needs `--kind <slug>` when it creates an item".to_owned(),
                    ));
                }
            };
            let request = PromoteRequest {
                asset: *asset,
                item: *item,
                package: package.clone(),
                kind: kind_code,
                name: name.clone(),
                slug: slug.clone(),
                props,
            };
            let promoted =
                store.promote(root, &library, &request).map_err(|error| CliError::Asset(error.to_string()))?;
            let verb = if promoted.created { "created" } else { "linked" };
            Ok(format!("{verb} item {} for asset {asset}", promoted.item))
        }
    }
}

/// The list report: folders first, then the assets with their folder, class and linked item.
fn listing(library: &InteriorLibrary, folder: Option<&str>) -> String {
    let mut lines = Vec::new();
    lines.push(format!(
        "folders: {}",
        library.folders().iter().map(|folder| folder.slug().as_str()).collect::<Vec<_>>().join(", ")
    ));
    for asset in library.assets().filter(|asset| folder.is_none_or(|folder| asset.folder().as_str() == folder)) {
        let class = asset.class().map_or_else(String::new, |class| class.to_string());
        let linked = asset.linked_item().map_or_else(String::new, |item| format!(" -> {item}"));
        lines.push(format!(
            "{}  {}  [{}]  class {}  part {}{}",
            asset.id(),
            asset.name(),
            asset.folder(),
            if class.is_empty() { "-" } else { &class },
            asset.part().path().as_str(),
            linked
        ));
    }
    lines.join("\n")
}
