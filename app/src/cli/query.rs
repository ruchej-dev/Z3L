//! The read door: one question about the scene, one JSON answer, and the resources a client reads.
//!
//! A question is answered by [`engine::Session::read`] and by nothing else, so this module is only
//! the door: it turns words into one typed [`Query`], prints the answer with the envelope a caller
//! needs — which question, which file and which revision it read — and lists the questions that are
//! stable enough to be read at an address instead of being called.
//!
//! A **resource** is a question with no argument: the tree, the reserved boxes, the cut list and the
//! panels' issues change only when the document does, so a client reads one by URI and caches the
//! answer by the revision it carries. The niche takes a point, so it is an argument of the tool call
//! and not a resource (ADR 0183, ADR 0185, ADR 0196).
//!
//! Nothing here writes: the session is built, read and dropped, so a query on a saved file is safe
//! to run while an editor holds the same scene open.
//!
//! Changes when: a question is added, a report's fields change, or the resource table grows.

use std::collections::{BTreeMap, BTreeSet};

use engine::{Query, RenderMaterialFilter, Session};
use geom::DVec3;
use model::{
    ClassCode, Container, DecorDirection, DecorMapping, GeometryKind, Id, Node, Placement, Project, StructuralKind,
};
use project::SceneFile;
use serde_json::{Map, Value, json};

use super::{CliError, MaterialsArgs, QueryArgs, SceneDiffArgs, SceneInfoArgs};

/// The media type of every answer.
pub const MIME: &str = "application/json";

/// One resource: a stable question, read at an address instead of being called.
#[derive(Clone, Debug, PartialEq)]
pub struct Resource {
    /// The URI the resource is read at, and the one a client caches by.
    pub uri: &'static str,
    /// The short name a resource list carries; it is the question's own name.
    pub name: &'static str,
    /// The sentence that says what an answer holds.
    pub description: &'static str,
    /// The question the URI names.
    pub query: Query,
}

impl Resource {
    /// Whether the resource answers at `uri`.
    fn is_at(&self, uri: &str) -> bool {
        self.uri.eq_ignore_ascii_case(uri)
    }
}

/// The stable questions, and the URI each answers to.
///
/// The four that need no argument are here; `niche` measures the space around a point, so its answer
/// is about a place the caller chose and it stays a tool argument.
pub const RESOURCES: [Resource; 4] = [
    Resource {
        uri: "z3l://scene/tree",
        name: "tree",
        description: "every node with its id, kind, name and children",
        query: Query::Tree { node: None },
    },
    Resource {
        uri: "z3l://scene/box",
        name: "box",
        description: "the box a product reserves, in its own frame and in world millimetres",
        query: Query::Box { node: None },
    },
    Resource {
        uri: "z3l://scene/parts",
        name: "parts",
        description: "the cut list -- the published `parts` table of the order package",
        query: Query::Parts,
    },
    Resource {
        uri: "z3l://scene/diagnostics",
        name: "diagnostics",
        description: "every panel problem the catalogue resolves, with a stable code",
        query: Query::Diagnostics,
    },
];

/// What one query line asks for: the table of resources, a question, or one resource.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    /// Print the resource table, which needs no scene.
    Resources,
    /// One of the questions, by the name the word form uses.
    Question(&'static str),
    /// One resource, by the URI a client reads it at.
    Resource(&'static Resource),
}

impl Ask {
    /// Reads what a line asks for.
    ///
    /// A URI is a resource and a bare word is a question; anything else is refused here, before a
    /// scene is read, with the sentence that names what is accepted.
    pub fn parse(word: &str) -> Result<Self, CliError> {
        if word.starts_with("z3l:") {
            return resource_at(word).map(Self::Resource).ok_or_else(|| CliError::Usage(no_resource(word)));
        }
        let Some(name) = Query::NAMES.iter().find(|name| name.eq_ignore_ascii_case(word)) else {
            return Err(CliError::Usage(format!(
                "`{word}` is neither a report nor a resource; name {} or {}",
                Self::names(),
                uris()
            )));
        };
        Ok(Self::Question(name))
    }

    /// The names a help text and a refusal list, in the order the answers follow one another.
    pub fn names() -> String {
        Query::NAMES.join(", ")
    }
}

/// The resource whose URI is `uri`, compared without case so a client's spelling is not a trap.
pub fn resource_at(uri: &str) -> Option<&'static Resource> {
    RESOURCES.iter().find(|resource| resource.is_at(uri))
}

/// Reads the scene and prints the answer the line asked for.
///
/// The resource table needs no scene, so a caller can list what it may read before it holds a file.
/// Every other line opens the session the window would open and asks it one question.
pub fn report(args: &QueryArgs) -> Result<String, CliError> {
    if args.ask == Ask::Resources {
        return encode(&listing(), args.compact);
    }
    let path = args
        .scene
        .as_deref()
        .ok_or_else(|| CliError::Usage("query needs a scene: `z3l query <scene.z3l> tree`".to_owned()))?;
    let file = path.file_name().map(|name| name.to_string_lossy().into_owned());
    let scene = SceneFile::read(path).map_err(CliError::Scene)?;
    let overrides = super::material::scene_overrides(&scene, path)?;
    let mut session = super::recipe::session_of(scene.into_document())?;
    if let Some(records) = overrides {
        let catalog = session.materials().with_overrides(&records);
        session = session.with_materials(std::sync::Arc::new(catalog));
    }
    let query = query_of(args, session.project())?;
    let name = query.name();
    let mut rows = session.read(query).map_err(|error| CliError::Query(error.to_string()))?;
    if let Some(fields) = &args.fields {
        match args.ask {
            Ask::Question("nodes") => {
                if let Some(Value::Array(list)) = rows.get_mut("nodes") {
                    for row in list {
                        *row = select_fields(row, fields);
                    }
                }
            }
            Ask::Question("node") => rows = select_fields(&rows, fields),
            _ => {}
        }
    }
    if args.jsonl {
        let lines: Vec<String> = match args.ask {
            Ask::Question("nodes") => rows
                .get("nodes")
                .and_then(Value::as_array)
                .map(|list| list.iter().map(Value::to_string).collect())
                .unwrap_or_default(),
            Ask::Question("node") => vec![rows.to_string()],
            _ => Vec::new(),
        };
        return Ok(lines.join("\n"));
    }
    let mut envelope = json!({
        "query": name,
        "document": {"file": file, "revision": session.project().revision().get()},
        "rows": rows,
    });
    if let Ask::Resource(resource) = args.ask {
        insert(&mut envelope, "uri", Value::from(resource.uri));
    }
    encode(&envelope, args.compact)
}

/// Keeps only the named top-level fields of one row object; a field the row does not carry is left
/// out rather than printed as a null.
fn select_fields(row: &Value, fields: &[String]) -> Value {
    let Some(object) = row.as_object() else {
        return row.clone();
    };
    let mut selected = Map::new();
    for field in fields {
        if let Some(value) = object.get(field) {
            selected.insert(field.clone(), value.clone());
        }
    }
    Value::Object(selected)
}

/// The question a line asks, with the argument it named resolved against the document.
///
/// Every refusal here is about the argument rather than the question, so the reason names the flag
/// that has no place instead of repeating the report's name.
fn query_of(args: &QueryArgs, project: &Project) -> Result<Query, CliError> {
    match args.ask {
        // `check` refused every scene and every flag the resource table would have carried.
        Ask::Resource(resource) => Ok(resource.query.clone()),
        Ask::Resources => Err(CliError::Usage("the resource list needs no scene".to_owned())),
        Ask::Question("tree") => Ok(Query::Tree { node: args.id }),
        Ask::Question("nodes") => Ok(Query::Nodes { filter: args.filter.clone() }),
        Ask::Question("node") => Ok(Query::Node { node: args.id.ok_or_else(node_needs_a_node)?, full: args.full }),
        Ask::Question("box") => Ok(Query::Box { node: args.id }),
        Ask::Question("bounds") => Ok(Query::Bounds { node: args.id.ok_or_else(bounds_needs_a_node)? }),
        Ask::Question("parts") => Ok(Query::Parts),
        Ask::Question("diagnostics") => Ok(Query::Diagnostics),
        Ask::Question("niche") => Ok(Query::Niche { at: point_of(args, project)? }),
        Ask::Question("materials") => Ok(Query::Materials),
        Ask::Question("render_materials") => Ok(Query::RenderMaterials { filter: RenderMaterialFilter::default() }),
        Ask::Question(other) => Err(CliError::Usage(format!("`{other}` is not a question this door reads"))),
    }
}

/// The refusal a `bounds` line without a node reads.
fn bounds_needs_a_node() -> CliError {
    CliError::Usage("`bounds` measures one node: name it with `--id <node>`".to_owned())
}

/// The refusal a `node` line without a node reads.
fn node_needs_a_node() -> CliError {
    CliError::Usage("`node` reads one node: name it with `--id <node>`".to_owned())
}

/// The point `niche` measures: the one the line names, or the origin of the node it names.
fn point_of(args: &QueryArgs, project: &Project) -> Result<[f64; 3], CliError> {
    match (args.at, args.id) {
        (Some(at), _) => Ok(at),
        (None, Some(id)) => {
            let origin = project.origin_world(id).ok_or_else(|| CliError::Query(format!("no node has id {id}")))?;
            Ok([origin.x, origin.y, origin.z])
        }
        (None, None) => Err(CliError::Usage("`niche` needs a point: `--at x,y,z` or `--id <node>`".to_owned())),
    }
}

/// Lists the workshop's render material library for the `materials` line (U178).
pub fn materials(args: &MaterialsArgs) -> Result<String, CliError> {
    let store = if cfg!(test) { None } else { crate::settings_store::SettingsStore::for_workspace().materials() };
    materials_with(store.as_ref(), args)
}

/// The material list over an explicit workshop folder, so a test or another door hands in its own
/// store and reads the same answer the session does.
///
/// The list is `Session::read(Query::RenderMaterials)` — the same read function the MCP `query`
/// tool and the built-in assistant use — and a library that cannot be read is a sentence naming
/// its file rather than an empty list.
pub(crate) fn materials_with(store: Option<&materials::Store>, args: &MaterialsArgs) -> Result<String, CliError> {
    if args.upgrade {
        let store = store.ok_or_else(|| {
            CliError::Query("this build has no workshop folder, so the material library cannot be upgraded".to_owned())
        })?;
        let upgraded = store.upgrade().map_err(|error| CliError::Query(error.to_string()))?;
        return Ok(format!(
            "{}: schema {} -> {}, {} record(s); the old file is kept as {}",
            upgraded.library.display(),
            upgraded.from,
            upgraded.to,
            upgraded.records,
            upgraded.backup.display()
        ));
    }
    let catalog = materials::Catalog::open(store).map_err(|error| CliError::Query(error.to_string()))?;
    let root = Container::new(
        Id::new(1).ok_or_else(|| CliError::Query("a material list needs a root id".to_owned()))?,
        "Empty",
        Placement::IDENTITY,
        Vec::new(),
    );
    let project = Project::new(root).map_err(|error| CliError::Query(error.to_string()))?;
    let session = Session::new(project).with_materials(catalog);
    let filter = RenderMaterialFilter { library: args.library, name: args.name.clone(), id: args.id };
    let answer = session.read(Query::RenderMaterials { filter }).map_err(|error| CliError::Query(error.to_string()))?;
    if args.short {
        let mut lines = Vec::new();
        if let Some(rows) = answer.get("materials").and_then(Value::as_array) {
            for row in rows {
                let id = row.get("id").and_then(Value::as_u64).unwrap_or(0);
                let name = row.get("name").and_then(Value::as_str).unwrap_or("");
                let library = row.get("library").and_then(Value::as_str).unwrap_or("");
                let read_only = row.get("read_only").and_then(Value::as_bool).unwrap_or(false);
                let suffix = if read_only { ", read-only" } else { "" };
                lines.push(format!("{id}  {name}  ({library}{suffix})"));
            }
        }
        return Ok(lines.join("\n"));
    }
    encode(&answer, false)
}

/// Summarises one saved scene as one JSON object (U191): node and geometry counts, world bounds
/// and the material references the nodes name. Nothing is written.
pub fn scene_info(args: &SceneInfoArgs) -> Result<String, CliError> {
    let file = args.scene.file_name().map(|name| name.to_string_lossy().into_owned());
    let scene = SceneFile::read(&args.scene).map_err(CliError::Scene)?;
    let project = scene.into_document();
    let entries = project.node_entries();
    let mut kinds: BTreeMap<&'static str, u64> = StructuralKind::ALL.iter().map(|kind| (kind.word(), 0)).collect();
    let mut geometries: BTreeMap<&'static str, u64> = GeometryKind::ALL.iter().map(|kind| (kind.word(), 0)).collect();
    let mut catalogue = BTreeSet::new();
    let mut render = BTreeSet::new();
    let mut min = DVec3::splat(f64::INFINITY);
    let mut max = DVec3::splat(f64::NEG_INFINITY);
    for entry in &entries {
        if let Some(count) = kinds.get_mut(entry.kind.word()) {
            *count = count.saturating_add(1);
        }
        if let Some(kind) = project.geometry_kind(entry.id)
            && let Some(count) = geometries.get_mut(kind.word())
        {
            *count = count.saturating_add(1);
        }
        if let Some(material) = project.node_material(entry.id) {
            catalogue.insert(material.to_string());
        }
        if let Some(material) = project.node_render_material(entry.id) {
            render.insert(material.get());
        }
        if let Some((low, high)) = project.bounds_world(entry.id) {
            min = min.min(low);
            max = max.max(high);
        }
    }
    let geometry_counts: Map<String, Value> =
        geometries.into_iter().map(|(key, count)| (key.to_owned(), Value::from(count))).collect();
    let mut counts = Map::new();
    counts.insert("nodes".to_owned(), Value::from(entries.len() as u64));
    for (key, count) in kinds {
        counts.insert(key.to_owned(), Value::from(count));
    }
    counts.insert("products".to_owned(), Value::from(project.products().len() as u64));
    counts.insert("geometry".to_owned(), Value::Object(geometry_counts));
    let bounds = if min.is_finite() && max.is_finite() {
        json!({"min_mm": [min.x, min.y, min.z], "max_mm": [max.x, max.y, max.z]})
    } else {
        Value::Null
    };
    let value = json!({
        "document": {"file": file, "revision": project.revision().get()},
        "root": project.root().id().get(),
        "counts": Value::Object(counts),
        "world_bounds_mm": bounds,
        "materials": {"catalogue": catalogue.len() as u64, "render": render.len() as u64},
        "active_camera": project.active_camera().map(Id::get),
    });
    encode(&value, args.compact)
}

/// Compares two saved scenes node by node and prints what was added, removed or changed (U191).
/// Nodes are matched by their document ids; a changed node lists the fields whose values differ.
pub fn scene_diff(args: &SceneDiffArgs) -> Result<String, CliError> {
    let first_file = args.first.file_name().map(|name| name.to_string_lossy().into_owned());
    let second_file = args.second.file_name().map(|name| name.to_string_lossy().into_owned());
    let first_scene = SceneFile::read(&args.first).map_err(CliError::Scene)?;
    let second_scene = SceneFile::read(&args.second).map_err(CliError::Scene)?;
    let first = first_scene.into_document();
    let second = second_scene.into_document();
    let first_snaps = node_snapshots(&first);
    let second_snaps = node_snapshots(&second);
    let ids: BTreeSet<u64> = first_snaps.keys().chain(second_snaps.keys()).copied().collect();
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut changed = Vec::new();
    let mut unchanged = 0_u64;
    for id in ids {
        match (first_snaps.get(&id), second_snaps.get(&id)) {
            (None, Some(after)) => {
                added.push(json!({"id": id, "name": after["name"], "kind": after["kind"]}));
            }
            (Some(before), None) => {
                removed.push(json!({"id": id, "name": before["name"], "kind": before["kind"]}));
            }
            (Some(before), Some(after)) => {
                let before_map = before.as_object();
                let after_map = after.as_object();
                let keys: BTreeSet<String> = before_map
                    .into_iter()
                    .flat_map(|map| map.keys().cloned())
                    .chain(after_map.into_iter().flat_map(|map| map.keys().cloned()))
                    .collect();
                let mut fields = Vec::new();
                let mut old = Map::new();
                let mut new = Map::new();
                for key in keys {
                    let old_value = before_map.and_then(|map| map.get(&key));
                    let new_value = after_map.and_then(|map| map.get(&key));
                    if old_value != new_value {
                        fields.push(key.clone());
                        old.insert(key.clone(), old_value.cloned().unwrap_or(Value::Null));
                        new.insert(key.clone(), new_value.cloned().unwrap_or(Value::Null));
                    }
                }
                if fields.is_empty() {
                    unchanged = unchanged.saturating_add(1);
                } else {
                    changed.push(json!({
                        "id": id,
                        "name": after["name"],
                        "kind": after["kind"],
                        "fields": fields,
                        "before": Value::Object(old),
                        "after": Value::Object(new),
                    }));
                }
            }
            (None, None) => {}
        }
    }
    let value = json!({
        "a": {"file": first_file, "revision": first.revision().get()},
        "b": {"file": second_file, "revision": second.revision().get()},
        "added": added,
        "removed": removed,
        "changed": changed,
        "unchanged": unchanged,
    });
    encode(&value, args.compact)
}

/// Every node of a scene, the root included, as the comparable fields a diff reads.
fn node_snapshots(project: &Project) -> BTreeMap<u64, Value> {
    let root = project.root().id();
    let mut snaps = BTreeMap::new();
    snaps.insert(root.get(), node_snapshot(project, root));
    for entry in project.node_entries() {
        snaps.insert(entry.id.get(), node_snapshot(project, entry.id));
    }
    snaps
}

/// One node's comparable fields, with every value a diff needs and none of the derived copies.
fn node_snapshot(project: &Project, id: Id) -> Value {
    let root = project.root().id();
    let name = if id == root {
        project.root().name().to_owned()
    } else {
        project.node(id).map(Node::name).unwrap_or_default().to_owned()
    };
    let kind = if id == root {
        "container".to_owned()
    } else {
        project.structural_kind(id).map(StructuralKind::word).unwrap_or_default().to_owned()
    };
    let mut map = Map::new();
    map.insert("name".to_owned(), Value::from(name));
    map.insert("kind".to_owned(), Value::from(kind));
    if id != root {
        map.insert("parent".to_owned(), Value::from(project.parent_of(id).map_or(0, Id::get)));
        if let Some(group) = project.node_entry(id).and_then(|entry| entry.group) {
            map.insert("group".to_owned(), Value::from(group.get()));
        }
    }
    let placement = if id == root { Some(project.root().placement()) } else { project.node(id).map(Node::placement) };
    map.insert("placement".to_owned(), placement.map_or(Value::Null, snapshot_placement));
    map.insert("world_placement".to_owned(), project.world_placement(id).map_or(Value::Null, snapshot_placement));
    map.insert("class".to_owned(), project.class(id).map_or(Value::Null, |class| Value::from(class_words(class))));
    map.insert(
        "material".to_owned(),
        project.node_material(id).map_or(Value::Null, |material| Value::from(material.to_string())),
    );
    map.insert(
        "render_material".to_owned(),
        project.node_render_material(id).map_or(Value::Null, |material| Value::from(material.get())),
    );
    map.insert(
        "properties".to_owned(),
        project.properties(id).and_then(|properties| serde_json::to_value(properties).ok()).unwrap_or(Value::Null),
    );
    if let Some(panel) = project.panel(id) {
        let size = panel.nominal_size();
        map.insert(
            "panel".to_owned(),
            json!({
                "type": panel.kind().word(),
                "nominal_size_mm": [size.length().millimetres_f64(), size.width().millimetres_f64()],
                "thickness_mm": panel.last_known_thickness().millimetres_f64(),
                "is_contour": panel.is_contour(),
                "trims": serde_json::to_value(panel.trims()).unwrap_or(Value::Null),
                "decor": panel.decor().map_or(Value::Null, snapshot_mapping),
                "decor_direction": panel.decor_direction().map_or(Value::Null, snapshot_direction),
            }),
        );
        map.insert("outline".to_owned(), serde_json::to_value(panel.outline()).unwrap_or(Value::Null));
        map.insert(
            "banding".to_owned(),
            json!({
                "edges": panel.edge_banding().iter().map(|band| json!({
                    "edge": band.edge().get(),
                    "material": band.material().to_string(),
                    "included_in_size": band.included_in_size(),
                    "thickness_um": band.last_known_thickness().micrometres(),
                    "width_um": band.last_known_width().micrometres(),
                })).collect::<Vec<_>>(),
                "corners": panel.corner_banding().iter().map(|band| json!({
                    "corner": band.corner().get(),
                    "material": band.material().to_string(),
                    "included_in_size": band.included_in_size(),
                    "thickness_um": band.last_known_thickness().micrometres(),
                    "width_um": band.last_known_width().micrometres(),
                })).collect::<Vec<_>>(),
                "ring": panel.ring_banding().iter().map(|band| json!({
                    "segment": band.segment().get(),
                    "material": band.material().to_string(),
                    "included_in_size": band.included_in_size(),
                    "thickness_um": band.last_known_thickness().micrometres(),
                    "width_um": band.last_known_width().micrometres(),
                })).collect::<Vec<_>>(),
            }),
        );
        map.insert("bevels".to_owned(), serde_json::to_value(panel.bevels()).unwrap_or(Value::Null));
        map.insert("profiles".to_owned(), serde_json::to_value(panel.edge_profiles()).unwrap_or(Value::Null));
        map.insert("machining".to_owned(), serde_json::to_value(panel.machining()).unwrap_or(Value::Null));
    }
    if let Some(object) = project.object(id) {
        map.insert("geometry".to_owned(), Value::from(object.geometry().kind().word()));
        map.insert(
            "render_finish".to_owned(),
            object.render_finish().map_or(Value::Null, |finish| Value::from(finish.get())),
        );
    }
    if let Some(container) = project.container(id) {
        map.insert(
            "envelope".to_owned(),
            container.envelope().and_then(|envelope| serde_json::to_value(envelope).ok()).unwrap_or(Value::Null),
        );
    }
    Value::Object(map)
}

/// A placement as the diff compares it: translation and quaternion.
fn snapshot_placement(placement: Placement) -> Value {
    let translation = placement.translation();
    let rotation = placement.rotation();
    json!({
        "translation_mm": [translation.x, translation.y, translation.z],
        "rotation": [rotation.x, rotation.y, rotation.z, rotation.w],
    })
}

/// A decor mapping as the diff compares it.
fn snapshot_mapping(mapping: DecorMapping) -> Value {
    let offset = mapping.offset();
    json!({
        "scale_um": mapping.scale().micrometres(),
        "offset_um": [offset[0].micrometres(), offset[1].micrometres()],
        "turns": mapping.turns().get(),
    })
}

/// A decor direction as the diff compares it.
fn snapshot_direction(direction: DecorDirection) -> Value {
    serde_json::to_value(direction).unwrap_or(Value::Null)
}

/// A class code as its stable text.
fn class_words(class: ClassCode) -> String {
    class.to_string()
}

/// Refuses an argument the question the line names does not read.
///
/// The words a line writes are the shell's, so the shell is where an argument that belongs to another
/// question is caught: a client that sends a typed selector cannot make the mistake at all.
pub fn check(args: &QueryArgs) -> Result<(), CliError> {
    if args.ask == Ask::Resources {
        let clean = args.scene.is_none()
            && args.id.is_none()
            && args.at.is_none()
            && args.filter.is_empty()
            && !args.full
            && !args.jsonl
            && args.fields.is_none();
        return if clean {
            Ok(())
        } else {
            Err(CliError::Usage("the resource table is printed on its own: `z3l query --resources`".to_owned()))
        };
    }
    if args.scene.is_none() {
        return Err(CliError::Usage("query needs a scene: `z3l query <scene.z3l> tree`".to_owned()));
    }
    let (takes_node, takes_point) = match args.ask {
        Ask::Question("niche") => (true, true),
        Ask::Question("tree" | "box" | "bounds" | "node") => (true, false),
        _ => (false, false),
    };
    if args.ask != Ask::Question("nodes") {
        let flag = if args.filter.kind.is_some() {
            Some("--kind")
        } else if args.filter.geometry.is_some() {
            Some("--geometry")
        } else if args.filter.group.is_some() {
            Some("--group")
        } else if args.filter.under.is_some() {
            Some("--under")
        } else if args.filter.in_bounds.is_some() {
            Some("--in-bounds")
        } else if args.filter.near.is_some() {
            Some("--near")
        } else if args.filter.missing_material.is_some() {
            Some("--missing-material")
        } else if args.filter.name.is_some() {
            Some("--name")
        } else if args.filter.limit.is_some() {
            Some("--limit")
        } else {
            None
        };
        if let Some(flag) = flag {
            return Err(CliError::Usage(format!(
                "`{flag}` has no place: only `nodes` reads a filter, and {} does not",
                report_name(args.ask)
            )));
        }
    }
    if args.full && args.ask != Ask::Question("node") {
        return Err(CliError::Usage(format!(
            "`--full` has no place: only `node` reads it, and {} does not",
            report_name(args.ask)
        )));
    }
    let row_mode = matches!(args.ask, Ask::Question("nodes" | "node"));
    if args.jsonl && !row_mode {
        return Err(CliError::Usage(format!(
            "`--jsonl` has no place: only `nodes` and `node` print rows, and {} does not",
            report_name(args.ask)
        )));
    }
    if args.fields.is_some() && !row_mode {
        return Err(CliError::Usage(format!(
            "`--fields` has no place: only `nodes` and `node` print rows, and {} does not",
            report_name(args.ask)
        )));
    }
    if args.ask == Ask::Question("bounds") && args.id.is_none() {
        return Err(bounds_needs_a_node());
    }
    if args.ask == Ask::Question("node") && args.id.is_none() {
        return Err(node_needs_a_node());
    }
    if !takes_node && let Some(id) = args.id {
        return Err(CliError::Usage(format!("`--id {id}` has no place: {}", what(args.ask))));
    }
    if !takes_point && args.at.is_some() {
        return Err(CliError::Usage(format!("`--at` is a point, and {}", what(args.ask))));
    }
    Ok(())
}

/// The name of the report a line asked for, for the sentence that refuses a flag.
fn report_name(ask: Ask) -> String {
    match ask {
        Ask::Question(name) => format!("`{name}`"),
        Ask::Resource(resource) => format!("`{}`", resource.uri),
        Ask::Resources => "`--resources`".to_owned(),
    }
}

/// What the thing a line names takes, for the sentence that refuses an argument.
fn what(ask: Ask) -> String {
    match ask {
        Ask::Question("niche") => "`niche` takes a point and a node".to_owned(),
        Ask::Question("nodes") => "`nodes` takes a filter, not a node or a point".to_owned(),
        Ask::Question("render_materials") => "`render_materials` takes no node or point".to_owned(),
        Ask::Question(name) => format!("`{name}` takes a node"),
        Ask::Resource(resource) => format!("`{}` is a resource, so it takes no `--id` or `--at`", resource.uri),
        Ask::Resources => "the resource table takes no argument".to_owned(),
    }
}

/// The resource table as one JSON array: the URI, the name, the sentence and the media type.
fn listing() -> Value {
    Value::Array(
        RESOURCES
            .iter()
            .map(|resource| {
                json!({
                    "uri": resource.uri,
                    "name": resource.name,
                    "description": resource.description,
                    "mimeType": MIME,
                })
            })
            .collect(),
    )
}

/// Every URI a line may name, for the sentence that lists them.
fn uris() -> String {
    RESOURCES.iter().map(|resource| resource.uri).collect::<Vec<_>>().join(", ")
}

/// The sentence a line gets for a URI no resource answers at.
fn no_resource(uri: &str) -> String {
    format!("`{uri}` is not a resource; read one of {}", uris())
}

/// One JSON value as the text the command writes, pretty by default or compact on request.
fn encode(value: &Value, compact: bool) -> Result<String, CliError> {
    let result = if compact { serde_json::to_string(value) } else { serde_json::to_string_pretty(value) };
    result.map_err(|error| CliError::Query(error.to_string()))
}

/// Adds one field to a report object, leaving a value that is not an object alone.
fn insert(value: &mut Value, key: &str, field: Value) {
    if let Some(object) = value.as_object_mut() {
        object.insert(key.to_owned(), field);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use geom::{DQuat, DVec3};
    use model::{ClassCode, Envelope, LightSpec, PanelNominalSize, Placement};
    use testkit::{millimetres, sample_project, scratch_dir};

    use super::*;

    use std::path::Path;

    /// A saved scene with one product, one panel beside it and a light inside it, and its path.
    ///
    /// The product holds one light and no body, so a niche measured inside it is the envelope's own
    /// box: a test that asks for free space should not have to guess how a part cuts it.
    fn saved(directory: &Path) -> std::path::PathBuf {
        let mut project = sample_project();
        let root = project.root().id();
        let envelope = Envelope::new(millimetres(600), millimetres(560), millimetres(720)).expect("a valid box");
        let product = project
            .add_product(root, "Cabinet", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
            .expect("a product beside the sample nodes");
        let size = PanelNominalSize::new(millimetres(700), millimetres(500)).expect("a valid size");
        project.add_panel(root, "Side", size, None, millimetres(18), Placement::IDENTITY).expect("the side is added");
        let centre = Placement::new(DVec3::new(300.0, 280.0, 360.0), DQuat::IDENTITY).expect("a unit placement");
        project.add_light(product, "Key", centre, LightSpec::sun([1.0; 3], 1.0)).expect("the light is added");
        let path = directory.join("cabinet.z3l");
        SceneFile::new(project).write(&path).expect("the fixture scene is saved");
        path
    }

    /// The words a test passes, without the program name.
    fn words(line: &[&str]) -> Vec<String> {
        line.iter().map(|word| (*word).to_owned()).collect()
    }

    /// The report a line asks for, parsed back into JSON.
    fn report_of(line: &[&str]) -> Value {
        let command = crate::cli::parse(&words(line)).expect("the line parses");
        let crate::cli::Command::Query(args) = command else {
            panic!("the line names a query");
        };
        let text = report(&args).expect("the report is written");
        serde_json::from_str(&text).expect("the report is JSON")
    }

    /// The raw text a line prints.
    fn text_of(line: &[&str]) -> String {
        let command = crate::cli::parse(&words(line)).expect("the line parses");
        let crate::cli::Command::Query(args) = command else {
            panic!("the line names a query");
        };
        report(&args).expect("the report is written")
    }

    /// The report a line is refused with.
    fn refusal(line: &[&str]) -> String {
        let command = crate::cli::parse(&words(line)).expect("the line reads its words");
        let crate::cli::Command::Query(args) = command else {
            panic!("the line names a query");
        };
        report(&args).expect_err("the line is refused").to_string()
    }

    #[test]
    fn a_report_names_the_question_the_file_and_the_revision_it_read() {
        let directory = scratch_dir("cli-query-envelope");
        let path = saved(&directory);
        let answer = report_of(&["query", &path.display().to_string(), "tree"]);
        assert_eq!(answer["query"], "tree");
        assert_eq!(answer["document"]["file"], "cabinet.z3l");
        assert!(
            answer["document"]["revision"].as_u64().is_some_and(|revision| revision > 0),
            "the answer says which revision it read: {answer}"
        );
        assert!(answer["rows"]["children"].as_array().is_some_and(|children| !children.is_empty()));
        assert!(answer.get("uri").is_none(), "a question asked by name is no resource read");
    }

    #[test]
    fn every_question_the_word_form_names_is_answered() {
        let directory = scratch_dir("cli-query-each");
        let path = saved(&directory);
        let scene = path.display().to_string();
        for (line, expected) in [
            (vec!["query", &scene, "tree"], "tree"),
            (vec!["query", &scene, "nodes"], "nodes"),
            (vec!["query", &scene, "box"], "box"),
            (vec!["query", &scene, "bounds", "--id", "2"], "bounds"),
            (vec!["query", &scene, "parts"], "parts"),
            (vec!["query", &scene, "diagnostics"], "diagnostics"),
            (vec!["query", &scene, "niche", "--at", "300,280,360"], "niche"),
            (vec!["query", &scene, "render_materials"], "render_materials"),
        ] {
            let answer = report_of(&line);
            assert_eq!(answer["query"], expected, "`{expected}` is answered by its own name");
            assert!(answer["rows"].is_array() || answer["rows"].is_object(), "{answer}");
        }
    }

    #[test]
    fn a_bounds_answer_measures_the_node_the_line_names() {
        let directory = scratch_dir("cli-query-bounds");
        let path = saved(&directory);
        let scene = path.display().to_string();
        let answer = report_of(&["query", &scene, "bounds", "--id", "2"]);
        assert_eq!(answer["rows"]["kind"], "panel");
        assert_eq!(answer["rows"]["local_size_mm"], json!([700.0, 500.0, 18.0]));

        let error = crate::cli::parse(&words(&["query", &scene, "bounds"])).expect_err("a box is the box of one node");
        assert!(error.to_string().contains("--id"), "the refusal names the flag: {error}");
    }

    #[test]
    fn a_niche_is_measured_at_a_point_or_at_a_node() {
        let directory = scratch_dir("cli-query-niche");
        let path = saved(&directory);
        let scene = path.display().to_string();
        let by_point = report_of(&["query", &scene, "niche", "--at", "300,280,360"]);
        let by_node = report_of(&["query", &scene, "niche", "--id", "7"]);
        assert_eq!(by_node["rows"], by_point["rows"], "the light's origin is the point the fixture names");
        assert_eq!(by_point["rows"]["product_id"], 5);
        assert_eq!(by_point["rows"]["size_mm"], json!([600.0, 560.0, 702.0]));

        let missing = refusal(&["query", &scene, "niche", "--at", "5000,5000,5000"]);
        assert!(missing.contains("outside every product"), "{missing}");
    }

    #[test]
    fn the_resources_are_listed_and_the_tree_resource_is_the_tree_report() {
        // One derivation, two doors: the URI is an address for the answer the word form prints.
        let listed = report_of(&["query", "--resources"]);
        let resources = listed.as_array().expect("one row per resource");
        assert_eq!(resources.len(), RESOURCES.len(), "every resource is listed");
        let uris: Vec<&str> = resources.iter().filter_map(|row| row["uri"].as_str()).collect();
        assert_eq!(uris, vec!["z3l://scene/tree", "z3l://scene/box", "z3l://scene/parts", "z3l://scene/diagnostics"]);
        assert!(resources.iter().all(|row| row["mimeType"] == MIME && row["description"].is_string()));
        assert!(
            !uris.iter().any(|uri| uri.ends_with("/niche")),
            "a niche takes a point, so it is no resource: {uris:?}"
        );

        let directory = scratch_dir("cli-query-resource");
        let path = saved(&directory);
        let scene = path.display().to_string();
        let by_name = report_of(&["query", &scene, "tree"]);
        let by_uri = report_of(&["query", &scene, "z3l://scene/tree"]);
        assert_eq!(by_uri["uri"], "z3l://scene/tree");
        assert_eq!(by_uri["query"], by_name["query"]);
        assert_eq!(by_uri["document"], by_name["document"]);
        assert_eq!(by_uri["rows"], by_name["rows"], "the resource and the report are the same derivation");

        // Every listed resource answers on the scene the fixture saved.
        for uri in uris {
            let answer = report_of(&["query", &scene, uri]);
            assert_eq!(answer["uri"], uri);
            assert!(answer["rows"].is_array() || answer["rows"].is_object(), "{answer}");
        }
    }

    #[test]
    fn an_unknown_selector_is_a_readable_refusal() {
        let error = crate::cli::parse(&words(&["query", "scene.z3l", "boxes"])).expect_err("there is no such report");
        let message = error.to_string();
        assert!(message.contains("boxes"), "the refusal quotes the name: {message}");
        for name in Query::NAMES {
            assert!(message.contains(name), "the refusal lists `{name}`: {message}");
        }

        let error = crate::cli::parse(&words(&["query", "scene.z3l", "z3l://scene/boxes"]))
            .expect_err("there is no such resource");
        let message = error.to_string();
        assert!(message.contains("z3l://scene/boxes"), "{message}");
        assert!(message.contains("z3l://scene/tree"), "the refusal lists the URIs: {message}");

        let error = crate::cli::parse(&words(&["query", "scene.z3l"])).expect_err("a report is required");
        assert!(error.to_string().contains("tree"), "{error}");
    }

    #[test]
    fn an_argument_the_question_does_not_read_is_refused_by_name() {
        assert_eq!(Ask::parse("TREE").expect("a name is not case sensitive"), Ask::Question("tree"));
        assert_eq!(
            resource_at("z3l://scene/parts").map(|resource| resource.query.clone()),
            Some(Query::Parts),
            "a URI names a resource and the question it reads"
        );

        for (line, expected) in [
            (vec!["query", "scene.z3l", "tree", "--at", "1,2,3"], "`--at` is a point"),
            (vec!["query", "scene.z3l", "bounds", "--id", "2", "--at", "1,2,3"], "`--at` is a point"),
            (vec!["query", "scene.z3l", "parts", "--id", "5"], "`--id 5` has no place"),
            (vec!["query", "scene.z3l", "diagnostics", "--id", "5"], "`--id 5` has no place"),
            (vec!["query", "scene.z3l", "render_materials", "--id", "5"], "`--id 5` has no place"),
            (vec!["query", "scene.z3l", "z3l://scene/tree", "--id", "5"], "takes no `--id` or `--at`"),
        ] {
            let error = crate::cli::parse(&words(&line)).expect_err("the argument has no place");
            assert!(error.to_string().contains(expected), "`{expected}` is missing from: {error}");
        }

        let error = crate::cli::parse(&words(&["query", "--resources", "scene.z3l", "tree"]))
            .expect_err("the resource table takes no scene");
        assert!(error.to_string().contains("resource"), "{error}");

        for (line, expected) in [
            (vec!["query", "scene.z3l", "tree", "--kind", "panel"], "has no place"),
            (vec!["query", "scene.z3l", "parts", "--geometry", "asset"], "has no place"),
            (vec!["query", "scene.z3l", "nodes", "--id", "5"], "takes a filter"),
            (vec!["query", "scene.z3l", "nodes", "--at", "1,2,3"], "takes a filter"),
            (vec!["query", "scene.z3l", "nodes", "--kind", "drawer"], "not a node kind"),
            (vec!["query", "scene.z3l", "nodes", "--geometry", "box"], "not a geometry kind"),
            (vec!["query", "scene.z3l", "nodes", "--limit", "many"], "not a row limit"),
            (vec!["query", "scene.z3l", "nodes", "--colour", "red"], "not a query option"),
        ] {
            let error = crate::cli::parse(&words(&line)).expect_err("the flag is refused");
            assert!(error.to_string().contains(expected), "`{expected}` is missing from: {error}");
        }
    }

    #[test]
    fn the_nodes_report_filters_the_scene_and_answers_as_the_server_does() {
        let directory = scratch_dir("cli-query-nodes");
        let p = millimetres;
        let mut project = sample_project();
        let root = project.root().id();
        let closed = model::Path::rectangle([p(0), p(0)], [p(100), p(50)]).expect("a closed rectangle");
        let path = project
            .add_object(root, "Outline", Placement::IDENTITY, model::Geometry::Path(closed))
            .expect("a closed path");
        let ball = model::Primitive::sphere(p(30), 16, 8).expect("a sphere");
        let primitive = project
            .add_object(root, "Ball", Placement::IDENTITY, model::Geometry::Primitive(ball))
            .expect("a primitive");
        let scene_path = directory.join("nodes.z3l");
        SceneFile::new(project).write(&scene_path).expect("the fixture scene is saved");
        let scene = scene_path.display().to_string();

        let answer = report_of(&["query", &scene, "nodes"]);
        assert_eq!(answer["query"], "nodes");
        assert_eq!(answer["rows"]["leftovers"]["closed_paths"], 1);
        assert_eq!(answer["rows"]["total"], 5, "the three fixture nodes and the two objects added here");

        let paths = report_of(&["query", &scene, "nodes", "--geometry", "path"]);
        assert_eq!(paths["rows"]["total"], 1);
        assert_eq!(paths["rows"]["nodes"][0]["id"], path.get());
        let objects = report_of(&["query", &scene, "nodes", "--kind", "object"]);
        assert_eq!(objects["rows"]["total"], 2);
        assert_eq!(objects["rows"]["nodes"][1]["id"], primitive.get());
        let limited = report_of(&["query", &scene, "nodes", "--limit", "2"]);
        assert_eq!(limited["rows"]["nodes"].as_array().map(Vec::len), Some(2));
        assert_eq!(limited["rows"]["total"], 5);
        let missing = report_of(&["query", &scene, "nodes", "--missing-material"]);
        assert!(
            missing["rows"]["nodes"].as_array().is_some_and(|rows| {
                rows.iter().all(|row| {
                    row.get("render_material").is_none() && (row["kind"] == "panel" || row["kind"] == "object")
                })
            }),
            "only panels and objects can miss a render material: {missing}"
        );
        let group = report_of(&["query", &scene, "nodes", "--group", "3"]);
        assert_eq!(group["rows"]["total"], 2, "the drawer container and its front");
        let named = report_of(&["query", &scene, "nodes", "--name", "BALL"]);
        assert_eq!(named["rows"]["total"], 1, "the name filter is a case-insensitive substring");
        assert_eq!(named["rows"]["nodes"][0]["id"], primitive.get());
        let both = report_of(&["query", &scene, "nodes", "--name", "f", "--kind", "panel"]);
        assert_eq!(both["rows"]["total"], 2, "Shelf and Front both hold `f` and are panels: {both}");
        let error = crate::cli::parse(&words(&["query", "scene.z3l", "tree", "--name", "oak"]))
            .expect_err("only nodes reads a filter");
        assert!(error.to_string().contains("--name"), "{error}");

        // One read model, two doors: the server's answer is the command line's report, byte for byte.
        let file = SceneFile::read(&scene_path).expect("the saved scene reads");
        let session = super::super::recipe::session_of(file.into_document()).expect("a session");
        let served = mcp::asking(&session, Query::Nodes { filter: engine::NodeFilter::default() });
        assert!(!served.failed(), "the server answers the nodes question: {:?}", served.body());
        assert_eq!(served.body()["answer"], answer["rows"], "the MCP answer equals the CLI answer");
        let filtered = mcp::asking(
            &session,
            Query::Nodes {
                filter: engine::NodeFilter { geometry: Some(model::GeometryKind::Path), ..Default::default() },
            },
        );
        assert_eq!(filtered.body()["answer"], paths["rows"], "and the filtered answer too");
    }

    #[test]
    fn the_materials_line_lists_the_library_filters_it_and_matches_the_server() {
        let directory = scratch_dir("cli-materials");
        let store = materials::Store::at(&directory);
        std::fs::create_dir_all(store.textures()).expect("the textures folder");
        testkit::write_png(&store.textures().join("oak.png"), 1, 1, &[200, 150, 100, 255]).expect("a picture");
        let mm = |value: i64| units::Length::from_millimetres(value).expect("a length");
        let decor = materials::Decor::mapped(
            "textures/oak.png",
            mm(600),
            mm(1_200),
            [mm(10), mm(20)],
            materials::Turns::ALONG,
            materials::DecorProjection::Planar,
        )
        .expect("a decor");
        let base = materials::Base::new([0.55, 0.38, 0.2], Some(decor), 0.42, 0.0, 1.5, 0.0, [0.0; 3]).expect("a base");
        let record = materials::Material::of_base(materials::MaterialId::new(1).expect("id"), "EGGER Light Oak", base)
            .expect("a record");
        store.write(&materials::Library::new([record]).expect("one record")).expect("the library writes");
        let before_file = std::fs::read(directory.join("library.json")).expect("the library file reads");

        let args = MaterialsArgs::default();
        let text = materials_with(Some(&store), &args).expect("the list is printed");
        let printed: Value = serde_json::from_str(&text).expect("the list is JSON");
        let rows = printed["materials"].as_array().expect("one row per record");
        assert!(rows.iter().any(|row| row["id"] == 1
            && row["name"] == "EGGER Light Oak"
            && row["library"] == "workspace"
            && row["read_only"] == false));
        assert!(rows.iter().any(|row| row["id"] == 1_000_001
            && row["name"] == "Gold"
            && row["library"] == "standard"
            && row["read_only"] == false));
        assert_eq!(rows.iter().find(|row| row["id"] == 1).expect("the record")["decor"]["picture"], "textures/oak.png");

        // Filters: name without case, library, id, and the short list mode.
        let gold_text =
            materials_with(Some(&store), &MaterialsArgs { name: Some("gold".to_owned()), ..MaterialsArgs::default() })
                .expect("the name filter");
        let gold: Value = serde_json::from_str(&gold_text).expect("JSON");
        assert!(gold["materials"].as_array().is_some_and(|rows| rows.iter().any(|row| row["id"] == 1_000_001)));
        let workspace_text = materials_with(
            Some(&store),
            &MaterialsArgs { library: Some(engine::MaterialLibrary::Workspace), ..MaterialsArgs::default() },
        )
        .expect("the library filter");
        let workspace: Value = serde_json::from_str(&workspace_text).expect("JSON");
        assert_eq!(
            workspace["materials"].as_array().map(|rows| rows.len()),
            Some(1),
            "the library filter excludes the standard records"
        );
        let by_id = materials_with(Some(&store), &MaterialsArgs { id: Some(1), ..MaterialsArgs::default() })
            .expect("the id filter");
        let by_id: Value = serde_json::from_str(&by_id).expect("JSON");
        assert_eq!(by_id["materials"].as_array().map(|rows| rows.len()), Some(1));
        let short = materials_with(Some(&store), &MaterialsArgs { short: true, ..MaterialsArgs::default() })
            .expect("the short list");
        assert!(
            short.lines().any(|line| line.contains("1000001") && line.contains("Gold") && line.contains("standard")),
            "{short}"
        );
        assert!(short.lines().any(|line| line.contains("1  EGGER Light Oak") && line.contains("workspace")), "{short}");

        // One read function: the MCP `query` answer is the CLI's rows, byte for byte.
        let catalog = materials::Catalog::open(Some(&store)).expect("the workshop catalog opens");
        let root =
            model::Container::new(model::Id::new(1).expect("id"), "Empty", model::Placement::IDENTITY, Vec::new());
        let session = Session::new(model::Project::new(root).expect("a project")).with_materials(catalog);
        let served = mcp::asking(&session, Query::RenderMaterials { filter: RenderMaterialFilter::default() });
        assert!(!served.failed(), "the server lists the library: {:?}", served.body());
        assert_eq!(served.body()["answer"], printed, "the MCP answer equals the CLI answer");

        // Nothing is written by the list.
        assert_eq!(std::fs::read(directory.join("library.json")).expect("the library file reads"), before_file);
    }

    #[test]
    fn a_scene_material_override_is_listed_as_the_scene_library() {
        // U194: the scene's own record stands in front of the libraries for that scene alone, and
        // the query shows where the frame's record comes from.
        let directory = scratch_dir("cli-query-scene-material");
        let path = directory.join("scene.z3l");
        let record = serde_json::json!({
            "id": 1_000_001,
            "name": "Scene gold",
            "base": { "colour": [0.9, 0.8, 0.4], "metallic": 1.0 }
        });
        SceneFile::new(sample_project())
            .with_materials(serde_json::json!([record]))
            .write(&path)
            .expect("the scene writes");
        let scene = path.display().to_string();
        let answer = report_of(&["query", &scene, "render_materials"]);
        let rows = answer["rows"]["materials"].as_array().expect("one row per record");
        let row = rows.iter().find(|row| row["id"] == 1_000_001).expect("the overridden record");
        assert_eq!(row["name"], "Scene gold");
        assert_eq!(row["library"], "scene");
        assert_eq!(row["read_only"], true);
        let gold = rows.iter().filter(|row| row["id"] == 1_000_001).count();
        assert_eq!(gold, 1, "the override replaces the standard record instead of duplicating it");
    }

    #[test]
    fn a_refused_workspace_library_is_a_sentence_naming_the_file() {
        let directory = scratch_dir("cli-materials-bad");
        std::fs::write(directory.join("library.json"), b"{ not a library").expect("the broken library writes");
        let error = materials_with(Some(&materials::Store::at(&directory)), &MaterialsArgs::default())
            .expect_err("a broken library is refused");
        let message = error.to_string();
        assert!(message.contains("library.json"), "the sentence names the file: {message}");
        assert!(message.contains("not a material library") || message.contains("cannot read"), "{message}");
    }

    #[test]
    fn an_older_workspace_library_is_reported_with_its_backup_path_and_upgrades_through_the_line() {
        // U181: the refusal names the file, both schemas and the backup an upgrade writes; the
        // explicit --upgrade command rewrites the file in the current schema with the record kept
        // and the old bytes beside it.
        let directory = scratch_dir("cli-materials-upgrade");
        let store = materials::Store::at(&directory);
        let old = r#"{
  "version": 2,
  "materials": [
    { "id": 1, "name": "EGGER oak", "base": { "colour": [0.55, 0.4, 0.25] } }
  ]
}"#;
        std::fs::write(store.library_path(), old).expect("the old file writes");
        let error = materials_with(Some(&store), &MaterialsArgs::default()).expect_err("schema 2 is refused");
        let message = error.to_string();
        assert!(message.contains("library.json") && message.contains("schema 2"), "{message}");
        assert!(message.contains(&materials::LIBRARY_VERSION.to_string()), "{message}");
        assert!(message.contains("library.json.v2.bak"), "the backup path is named: {message}");
        assert_eq!(std::fs::read_to_string(store.library_path()).expect("the old file"), old, "nothing written");

        let upgraded = materials_with(Some(&store), &MaterialsArgs { upgrade: true, ..MaterialsArgs::default() })
            .expect("the upgrade rewrites the file");
        assert!(upgraded.contains(&format!("schema 2 -> {}", materials::LIBRARY_VERSION)), "{upgraded}");
        assert!(upgraded.contains("library.json.v2.bak"), "the old file is named: {upgraded}");
        assert_eq!(
            std::fs::read_to_string(store.library_path().with_file_name("library.json.v2.bak")).expect("the backup"),
            old
        );
        let read = store.read().expect("the upgraded file loads");
        let record = read.records().next().expect("the record is preserved");
        assert_eq!((record.id().get(), record.name()), (1, "EGGER oak"));
        assert_eq!(record.base().expect("a base").colour(), [0.55, 0.4, 0.25]);
    }

    #[test]
    fn a_node_query_lists_its_world_outline_profiles_and_materials() {
        let directory = scratch_dir("cli-query-node-full");
        let mut project = sample_project();
        let panel = Id::new(2).expect("the shelf");
        let moved = Placement::new(DVec3::new(10.0, 20.0, 30.0), DQuat::IDENTITY).expect("a placement");
        project.set_node_placement(panel, moved).expect("the shelf is moved");
        let top = model::EdgeRef::Rect { edge: model::RectEdge::Top.id() };
        let profile = model::EdgeProfile::roundover(top, millimetres(3)).expect("a profile");
        project.set_panel_profile(panel, profile).expect("the profile is set");
        let path = directory.join("node.z3l");
        SceneFile::new(project).write(&path).expect("the scene writes");
        let scene = path.display().to_string();

        let answer = report_of(&["query", &scene, "node", "--id", "2", "--full"]);
        assert_eq!(answer["query"], "node");
        let node = &answer["rows"];
        assert_eq!(node["id"], 2);
        assert_eq!(node["kind"], "panel");
        assert_eq!(node["placement"]["translation_mm"], json!([10.0, 20.0, 30.0]));
        assert_eq!(node["world_matrix"][0][3], 10.0);
        let segments = node["outline"]["segments"].as_array().expect("the outline segments");
        assert_eq!(segments.len(), 4, "the rectangle is four segments");
        assert!(
            segments.iter().all(|segment| {
                segment["from_local_mm"].is_array()
                    && segment["to_local_mm"].is_array()
                    && segment["from_world_mm"].as_array().is_some_and(|point| point.len() == 3)
                    && segment["to_world_mm"].is_array()
            }),
            "{node}"
        );
        assert!(
            segments.iter().any(|segment| segment["from_world_mm"] != segment["from_local_mm"]),
            "the world coordinate carries the placement: {node}"
        );
        assert_eq!(node["profiles"].as_array().map(Vec::len), Some(1));
        assert_eq!(node["profiles"][0]["kind"]["kind"], "roundover");
        assert!(node["materials"].is_object());
        assert!(node["banding"].is_array() && node["machining"].is_array());

        let short = report_of(&["query", &scene, "node", "--id", "2"]);
        assert!(short["rows"].get("outline").is_none(), "the short node omits the full detail");
        let compact = text_of(&["query", &scene, "node", "--id", "2", "--full", "--compact"]);
        assert!(!compact.contains('\n'), "compact prints one line: {compact}");
        let parsed: Value = serde_json::from_str(&compact).expect("compact output is still JSON");
        assert_eq!(parsed["rows"]["outline"]["segments"].as_array().map(Vec::len), Some(4));

        let error = crate::cli::parse(&words(&["query", &scene, "node"])).expect_err("a node report needs a node");
        assert!(error.to_string().contains("--id"), "{error}");
        let error =
            crate::cli::parse(&words(&["query", &scene, "tree", "--full"])).expect_err("only node reads --full");
        assert!(error.to_string().contains("--full"), "{error}");
    }

    #[test]
    fn nodes_jsonl_fields_and_spatial_filters_read_the_scene_as_rows() {
        let directory = scratch_dir("cli-query-jsonl");
        let mut project = sample_project();
        let root = project.root().id();
        let size = PanelNominalSize::new(millimetres(100), millimetres(50)).expect("a size");
        let far = Placement::new(DVec3::new(1000.0, 0.0, 0.0), DQuat::IDENTITY).expect("a far placement");
        let far_panel = project.add_panel(root, "Far", size, None, millimetres(18), far).expect("a far panel");
        let path = directory.join("rows.z3l");
        SceneFile::new(project).write(&path).expect("the scene writes");
        let scene = path.display().to_string();

        let text = text_of(&["query", &scene, "nodes", "--jsonl", "--fields", "id,name,kind"]);
        let lines: Vec<&str> = text.lines().collect();
        assert!(!lines.is_empty(), "the row list is not empty");
        for line in &lines {
            let row: Value = serde_json::from_str(line).expect("one JSON object per line");
            let object = row.as_object().expect("a row is an object");
            let keys: Vec<&str> = object.keys().map(String::as_str).collect();
            assert_eq!(keys.len(), 3, "only the requested fields are printed: {row}");
            assert!(keys.contains(&"id") && keys.contains(&"name") && keys.contains(&"kind"), "{row}");
        }
        let ids: Vec<u64> = lines
            .iter()
            .map(|line| serde_json::from_str::<Value>(line).expect("JSON")["id"].as_u64().expect("an id"))
            .collect();
        assert!(ids.contains(&far_panel.get()), "the far panel is one row: {ids:?}");

        let boxed = report_of(&["query", &scene, "nodes", "--kind", "panel", "--in-bounds", "900,-10,-10,1200,80,80"]);
        let boxed_ids: Vec<u64> =
            boxed["rows"]["nodes"].as_array().expect("rows").iter().filter_map(|row| row["id"].as_u64()).collect();
        assert!(boxed_ids.contains(&far_panel.get()), "the box holds the far panel: {boxed_ids:?}");
        assert!(!boxed_ids.contains(&2), "the shelf at the origin is outside the box");

        let near = report_of(&["query", &scene, "nodes", "--kind", "panel", "--near", "950,0,0,100"]);
        let near_ids: Vec<u64> =
            near["rows"]["nodes"].as_array().expect("rows").iter().filter_map(|row| row["id"].as_u64()).collect();
        assert_eq!(near_ids, vec![far_panel.get()], "the near point selects the far panel alone");

        let under = report_of(&["query", &scene, "nodes", "--under", "3"]);
        let under_ids: Vec<u64> =
            under["rows"]["nodes"].as_array().expect("rows").iter().filter_map(|row| row["id"].as_u64()).collect();
        assert_eq!(under_ids, vec![3, 4], "the drawer and the front inside it");
        let compact = text_of(&["query", &scene, "nodes", "--fields", "id", "--jsonl"]);
        assert!(compact.lines().all(|line| serde_json::from_str::<Value>(line).is_ok()));

        let error =
            crate::cli::parse(&words(&["query", &scene, "tree", "--jsonl"])).expect_err("only rows take --jsonl");
        assert!(error.to_string().contains("--jsonl"), "{error}");
        let error = crate::cli::parse(&words(&["query", &scene, "nodes", "--in-bounds", "10,0,0,0,10,10"]))
            .expect_err("an inverted box is refused");
        assert!(error.to_string().contains("minimum"), "{error}");
    }

    #[test]
    fn scene_info_summarises_the_scene_and_scene_diff_reports_a_move_and_a_profile() {
        let directory = scratch_dir("cli-scene-diff");
        let first = sample_project();
        let panel = Id::new(2).expect("the shelf");
        let drawer = Id::new(3).expect("the drawer");
        let path_a = directory.join("a.z3l");
        SceneFile::new(first.clone()).write(&path_a).expect("the first scene writes");
        let mut second = first;
        let moved = Placement::new(DVec3::new(100.0, 0.0, 0.0), DQuat::IDENTITY).expect("a move");
        second.set_node_placement(drawer, moved).expect("the drawer moves");
        let top = model::EdgeRef::Rect { edge: model::RectEdge::Top.id() };
        second
            .set_panel_profile(panel, model::EdgeProfile::roundover(top, millimetres(3)).expect("a profile"))
            .expect("the profile lands");
        let path_b = directory.join("b.z3l");
        SceneFile::new(second).write(&path_b).expect("the second scene writes");

        let info_command =
            crate::cli::parse(&words(&["scene", "info", &path_a.display().to_string()])).expect("scene info parses");
        let crate::cli::Command::SceneInfo(info_args) = info_command else {
            panic!("the line names scene info");
        };
        let info: Value = serde_json::from_str(&scene_info(&info_args).expect("info")).expect("JSON");
        assert_eq!(info["document"]["file"], "a.z3l");
        assert_eq!(info["counts"]["panel"], 2);
        assert_eq!(info["counts"]["nodes"], 3, "the shelf, the drawer and its front");
        assert!(info["world_bounds_mm"]["min_mm"].is_array(), "the summary carries world bounds");
        assert!(info["counts"]["geometry"]["path"].is_u64());

        let diff_command =
            crate::cli::parse(&words(&["scene", "diff", &path_a.display().to_string(), &path_b.display().to_string()]))
                .expect("scene diff parses");
        let crate::cli::Command::SceneDiff(diff_args) = diff_command else {
            panic!("the line names scene diff");
        };
        let diff: Value = serde_json::from_str(&scene_diff(&diff_args).expect("diff")).expect("JSON");
        assert_eq!(diff["a"]["file"], "a.z3l");
        assert_eq!(diff["b"]["file"], "b.z3l");
        let changed = diff["changed"].as_array().expect("changed rows");
        let drawer_row = changed.iter().find(|row| row["id"] == drawer.get()).expect("the moved drawer is reported");
        let drawer_fields = drawer_row["fields"].as_array().expect("the changed fields");
        assert!(drawer_fields.iter().any(|field| field == "placement"), "{drawer_row}");
        let panel_row = changed.iter().find(|row| row["id"] == panel.get()).expect("the profiled shelf is reported");
        let panel_fields = panel_row["fields"].as_array().expect("the changed fields");
        assert!(panel_fields.iter().any(|field| field == "profiles"), "{panel_row}");
        assert_eq!(diff["added"], json!([]));
        assert_eq!(diff["removed"], json!([]));
        let compact_command = crate::cli::parse(&words(&[
            "scene",
            "diff",
            &path_a.display().to_string(),
            &path_b.display().to_string(),
            "--compact",
        ]))
        .expect("scene diff --compact parses");
        let crate::cli::Command::SceneDiff(diff_args) = compact_command else {
            panic!("the line names scene diff");
        };
        let compact = scene_diff(&diff_args).expect("compact diff");
        assert!(!compact.contains('\n'), "compact prints one line: {compact}");
    }

    #[test]
    #[ignore = "the owner's scene: run with Z3L_SCENE pointing at the kitchen"]
    fn the_kitchen_worktops_are_found_by_bounds_near_and_under() {
        use model::Id as ModelId;
        let Ok(scene_path) = std::env::var("Z3L_SCENE") else {
            println!("Z3L_SCENE names no saved scene");
            return;
        };
        let path = std::path::PathBuf::from(scene_path);
        let scene = SceneFile::read(&path).expect("the kitchen reads");
        let project = scene.into_document();
        let worktop = ModelId::new(687).expect("the worktop");
        let ring = ModelId::new(689).expect("the round worktop");
        let scene_text = path.display().to_string();
        for id in [worktop, ring] {
            let (min, max) = project.bounds_world(id).expect("the worktop has a box");
            let (cx, cy, cz) = ((min.x + max.x) / 2.0, (min.y + max.y) / 2.0, (min.z + max.z) / 2.0);
            let box_text = format!("{},{},{},{},{},{}", min.x, min.y, min.z, max.x, max.y, max.z);
            let by_box = text_of(&[
                "query",
                &scene_text,
                "nodes",
                "--kind",
                "panel",
                "--in-bounds",
                &box_text,
                "--fields",
                "id",
                "--jsonl",
            ]);
            let ids: Vec<u64> = by_box
                .lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .filter_map(|row| row["id"].as_u64())
                .collect();
            assert!(ids.contains(&id.get()), "the box finds panel {id}: {ids:?}");
            let near_text = format!("{cx},{cy},{cz},50");
            let by_near = text_of(&[
                "query",
                &scene_text,
                "nodes",
                "--kind",
                "panel",
                "--near",
                &near_text,
                "--fields",
                "id",
                "--jsonl",
            ]);
            let near_ids: Vec<u64> = by_near
                .lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .filter_map(|row| row["id"].as_u64())
                .collect();
            assert!(near_ids.contains(&id.get()), "the near point finds panel {id}: {near_ids:?}");
            let by_under = text_of(&[
                "query",
                &scene_text,
                "nodes",
                "--under",
                &id.get().to_string(),
                "--fields",
                "id",
                "--jsonl",
            ]);
            let under_ids: Vec<u64> = by_under
                .lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .filter_map(|row| row["id"].as_u64())
                .collect();
            assert!(under_ids.contains(&id.get()), "under {id} finds itself: {under_ids:?}");
        }
    }

    #[test]
    fn a_query_reads_the_file_and_never_writes_it() {
        let directory = scratch_dir("cli-query-pure");
        let path = saved(&directory);
        let before = std::fs::read(&path).expect("the fixture reads");
        for line in [
            vec!["query", &path.display().to_string(), "tree"],
            vec!["query", &path.display().to_string(), "parts"],
            vec!["query", &path.display().to_string(), "diagnostics"],
        ] {
            report_of(&line);
        }
        assert_eq!(std::fs::read(&path).expect("the fixture still reads"), before, "nothing was written");
    }
}
