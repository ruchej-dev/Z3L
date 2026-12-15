//! Regenerates the recipe nomenclature base from the code that describes it.
//!
//! The base under `app/tests/recipes/catalogue` is a workshop a test (and a person) points the
//! program at: one package, `workshop`, holding the boards, the banding, the hardware, the tools and
//! the part documents a recipe names. The boards, the registries and the rule are authored data, but
//! a part document is a scene container and a record names its hash, so the bytes have to be written
//! by this build — which is what this ignored test does. Run it deliberately, then review the diff:
//!
//! ```sh
//! cargo test -p app --test make_catalogue -- --ignored
//! ```
//!
//! Nothing in the normal test run touches the source tree, because the test is ignored by default.
//! A person who wants to use the base in the editor copies `standards.json` beside the settings and
//! `catalogue/` to `nomenclature/` (see `app/tests/recipes/README.md`).

#![allow(clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

use catalog::{
    CatalogueSource, ContentHash, FolderWriter, KindRegistry, ManifestWire, NomenclatureItem, PartPath, PartRef,
    PropertyRegistry, PropertyValue, REGISTRY_VERSION, RegistryWire, Slug,
};
use geom::{DQuat, DVec3};
use model::{
    Boolean, BooleanOp, BooleanTool, Bore, BoreDepth, ClassCode, Constructive, Container, DrillingSpec, Extrude,
    Feature, Geometry, Id, ItemId, Path as ContourPath, Placement, Primitive, Project, ToolBody,
};
use project::SceneFile;
use units::Length;

/// The package number the test base owns: the first half of every item id its recipes name.
const PACKAGE: u32 = 1;

/// One length written in whole millimetres, the way every package of ours writes one.
fn mm(value: i64) -> Length {
    Length::from_micrometres(value.saturating_mul(1_000))
}

/// One length already in micrometres, for a body measured in half-millimetres.
fn um(value: i64) -> Length {
    Length::from_micrometres(value)
}

/// A node id inside a part document: the document has its own id space, and one is the root.
fn node(value: u64) -> Id {
    Id::new(value).expect("a non-zero node id")
}

/// A record id of this base's package.
fn item(serial: u32) -> ItemId {
    ItemId::new(PACKAGE, serial).expect("a record id")
}

/// The registry the package carries.
///
/// It is the starter's vocabulary with the rows this base stocks: the same property slugs, sets,
/// units and folders, and the same traits, so a consumer (`Catalogue::boards`, `banding`,
/// `drill_for`, `fastener_wall`) answers exactly as it does for the starter package. Written as a
/// value because the wire rows are the reader's form, not this test's.
fn registry() -> serde_json::Value {
    let entry = |property: u16, required: bool| serde_json::json!({ "property": property, "required": required });
    let entry_at = |property: u16, required: bool, default: serde_json::Value| serde_json::json!({ "property": property, "required": required, "default": default });
    let length_of = |value: i64| serde_json::json!({ "type": "length", "value": value });
    let kind = |code: u16, slug: &str, label: &str, sets: &[&str], traits: &[&str]| serde_json::json!({ "code": code, "slug": slug, "label": label, "sets": sets, "traits": traits });
    let sheet_kind = |code: u16, slug: &str, label: &str| {
        kind(
            code,
            slug,
            label,
            &["sheet-material", "sheet", "price", "purchase"],
            &["sheet", "nestable", "bought", "price-sheet"],
        )
    };
    serde_json::json!({
        "version": REGISTRY_VERSION,
        "properties": [
            { "code": 1, "slug": "thickness", "label": "Thickness", "type": "length", "min_um": 1_000, "max_um": 1_000_000 },
            { "code": 2, "slug": "width", "label": "Width", "type": "length", "min_um": 1_000, "max_um": 1_000_000 },
            { "code": 3, "slug": "color", "label": "Decor", "type": "text", "max_chars": 48 },
            { "code": 4, "slug": "sheet-length", "label": "Sheet length", "type": "length", "min_um": 1_000, "max_um": 6_000_000 },
            { "code": 5, "slug": "sheet-width", "label": "Sheet width", "type": "length", "min_um": 1_000, "max_um": 6_000_000 },
            { "code": 6, "slug": "material", "label": "Made of", "type": "text", "max_chars": 48 },
            { "code": 7, "slug": "group", "label": "Stock group", "type": "text", "max_chars": 64 },
            { "code": 8, "slug": "price", "label": "Price", "type": "money" },
            { "code": 9, "slug": "length", "label": "Length", "type": "length", "min_um": 1_000, "max_um": 6_000_000 },
            { "code": 10, "slug": "kerf", "label": "Kerf", "type": "length", "min_um": 1_000, "max_um": 1_000_000 },
            { "code": 11, "slug": "diameter", "label": "Diameter", "type": "length", "min_um": 1_000, "max_um": 1_000_000 },
            { "code": 12, "slug": "cutting-length", "label": "Cutting length", "type": "length", "min_um": 1_000, "max_um": 1_000_000 },
            { "code": 13, "slug": "depth", "label": "Depth", "type": "length", "min_um": 1_000, "max_um": 1_000_000 },
            { "code": 14, "slug": "cut-multiple", "label": "Cut multiple", "type": "length", "min_um": 1_000, "max_um": 6_000_000 },
            { "code": 15, "slug": "layout-rule", "label": "Layout rule", "type": "rule", "family": "fastener" },
            { "code": 16, "slug": "point-angle", "label": "Point angle", "type": "number", "unit": "degree", "min": 30_000, "max": 180_000 }
        ],
        "sets": [
            { "code": 1, "slug": "sheet", "label": "Sheet", "entries": [entry_at(4, false, length_of(2_800_000)), entry_at(5, false, length_of(2_070_000))] },
            { "code": 2, "slug": "sheet-material", "label": "Sheet material", "entries": [entry(1, true), entry(6, false), entry(3, false)] },
            { "code": 3, "slug": "banding", "label": "Banding", "entries": [entry_at(1, true, length_of(2_000)), entry_at(2, true, length_of(22_000)), entry(6, false), entry(3, false)] },
            { "code": 4, "slug": "linear", "label": "Linear", "entries": [entry_at(9, true, length_of(2_780_000)), entry(2, true), entry(1, false), entry(6, false), entry(3, false)] },
            { "code": 5, "slug": "price", "label": "Price", "entries": [entry(8, false)] },
            { "code": 6, "slug": "purchase", "label": "Purchase", "entries": [entry(7, false)] },
            { "code": 7, "slug": "blade", "label": "Blade", "entries": [entry(10, true), entry(12, false)] },
            { "code": 8, "slug": "bit", "label": "Bit", "entries": [entry(11, true), entry(12, false)] },
            { "code": 9, "slug": "solid", "label": "Solid", "entries": [entry(9, true), entry(2, true), entry(13, true), entry(6, false), entry(3, false)] },
            { "code": 10, "slug": "bar", "label": "Bar", "entries": [entry_at(9, true, length_of(2_000_000)), entry(11, true), entry(14, false), entry(6, false), entry(3, false)] },
            { "code": 11, "slug": "fastener", "label": "Fastener", "entries": [entry(9, true), entry(11, false), entry(15, true), entry(6, false), entry(3, false)] },
            { "code": 12, "slug": "drill", "label": "Drill", "entries": [entry(11, true), entry(12, false), entry(16, true)] }
        ],
        "units": [
            { "code": 1, "slug": "mm", "label": "Millimetre", "quantity": "length", "scale": 1_000, "decimals": 1 },
            { "code": 2, "slug": "m", "label": "Metre", "quantity": "length", "scale": 1_000_000, "decimals": 2 },
            { "code": 3, "slug": "sheet", "label": "Sheet", "quantity": "count", "scale": 1, "decimals": 0 },
            { "code": 4, "slug": "piece", "label": "Piece", "quantity": "count", "scale": 1, "decimals": 0 },
            { "code": 5, "slug": "set", "label": "Set", "quantity": "count", "scale": 1, "decimals": 0 },
            { "code": 6, "slug": "degree", "label": "Degree", "quantity": "angle", "scale": 1_000, "decimals": 0 }
        ],
        "folders": [
            { "code": 1, "slug": "materials", "label": "Materials" },
            { "code": 2, "slug": "profiles", "label": "Profiles" },
            { "code": 3, "slug": "banding", "label": "Banding" },
            { "code": 4, "slug": "components", "label": "Components" },
            { "code": 5, "slug": "assemblies", "label": "Assemblies" },
            { "code": 6, "slug": "tools", "label": "Tools" }
        ],
        "kinds": [
            sheet_kind(1, "chipboard", "Chipboard"),
            sheet_kind(2, "mdf", "MDF"),
            sheet_kind(3, "hdf", "HDF"),
            sheet_kind(13, "fibreboard", "Fibreboard"),
            kind(5, "edge-banding", "Edge banding", &["banding", "price", "purchase"], &["banded", "bought", "price-metre"]),
            kind(6, "profile", "Profile", &["linear", "price", "purchase"], &["linear", "bought", "price-metre"]),
            kind(7, "component", "Component", &["solid", "price", "purchase"], &["piece", "bought", "price-piece"]),
            kind(8, "assembly", "Assembly", &["price", "purchase"], &["piece", "shop", "price-piece"]),
            kind(9, "saw-blade", "Saw blade", &["blade", "price", "purchase"], &["saw", "piece", "bought", "price-piece"]),
            kind(10, "router-bit", "Router bit", &["bit", "price", "purchase"], &["router", "piece", "bought", "price-piece"]),
            kind(11, "bar", "Bar", &["bar", "price", "purchase"], &["linear", "bought", "price-metre"]),
            kind(12, "fastener", "Fastener", &["fastener", "price", "purchase"], &["piece", "bought", "price-piece"]),
            kind(15, "drill", "Drill", &["drill", "price", "purchase"], &["drill", "piece", "bought", "price-piece"])
        ]
    })
}

/// One scenery body: a box of `width x depth x height` on the local `z = 0`, then turned into the
/// board it is placed on by the caller's placement.
fn boxed(width_um: i64, depth_um: i64, height_um: i64) -> Geometry {
    let half = |value: i64| um(value / 2);
    let path = ContourPath::rectangle([half(-width_um), half(-depth_um)], [half(width_um), half(depth_um)])
        .expect("a rectangle body");
    let feature = Feature::Extrude(Extrude::new(um(height_um)).expect("an extrusion"));
    Geometry::Constructive(Constructive::new(path, Vec::new(), vec![feature]).expect("a box body"))
}

/// The line a part document carries: the response bore backwards, the main one forwards, and the
/// line's own length (U131).
struct Line {
    /// The response bore, in the panel the line starts in: it runs backwards from the mouth.
    response: Option<Bore>,
    /// The main bore, in the panel behind the first one the axis crosses: it runs forwards.
    main: Option<Bore>,
    /// How long the line is drawn, in the model's own frame.
    length: Length,
}

impl Line {
    /// A line whose main bore is the only one, as a cup bore is.
    fn main(diameter: Length, depth: Length, length: Length) -> Self {
        Self { response: None, main: Some(Bore::new(diameter, BoreDepth::Blind(depth)).expect("a main bore")), length }
    }

    /// A joint that has both bores: the response in the panel the line starts in, the main behind it.
    fn both(response: Bore, main: Bore, length: Length) -> Self {
        Self { response: Some(response), main: Some(main), length }
    }
}

/// The turn that makes a part's local `+Z` run out of the board and its body into it.
fn turn() -> Placement {
    Placement::new(DVec3::ZERO, DQuat::from_rotation_x(std::f64::consts::PI)).expect("a turn")
}

/// The same turn at `z` along the part's frame.
fn at_z(z: f64, turn: Placement) -> Placement {
    Placement::new(DVec3::new(0.0, 0.0, z), turn.rotation()).expect("a part placement")
}

/// One named body of a part document.
fn body(name: &str, placement: Placement, geometry: Geometry) -> (String, Placement, Geometry) {
    (name.to_owned(), placement, geometry)
}

/// The confirmat's head: Ø9.9 x 3.5 with a hexagonal socket cut from its face.
fn confirmat_head() -> Geometry {
    let mut head = Primitive::cone(um(4_950), um(4_950), um(3_500), 32).expect("a head");
    let socket = Primitive::cone(um(2_309), um(2_309), um(2_500), 6).expect("a hex socket");
    let tool = BooleanTool::new("Socket", ToolBody::Primitive(socket), Placement::IDENTITY).expect("a socket cutter");
    head.push_boolean(Boolean::new(BooleanOp::Difference, tool)).expect("the socket cuts the head");
    Geometry::Primitive(head)
}

/// The confirmat as primitives: a head, a neck and a threaded shank of fourteen cones.
///
/// The sketch's coarse thread is not a helix here: the user asked for the shape without the spiral,
/// and a cone is what the document's primitive vocabulary has (ADR 0138). The outer diameter is 6.8,
/// the core 4, the pitch 3 and the threaded length 42, so the fourteen cones run from z = -6 to
/// z = -48 behind the 6 mm head and neck. The flat tip is the last cone's Ø4 face.
fn confirmat_bodies() -> Vec<(String, Placement, Geometry)> {
    let turn = turn();
    let mut bodies = vec![body("Head", turn, confirmat_head())];
    bodies.push(body(
        "Neck",
        at_z(-3.5, turn),
        Geometry::Primitive(Primitive::cone(um(4_950), um(3_400), um(2_500), 32).expect("a neck")),
    ));
    for step in 0..14 {
        let z = -6.0 - f64::from(step) * 3.0;
        bodies.push(body(
            &format!("Thread {}", step + 1),
            at_z(z, turn),
            Geometry::Primitive(Primitive::cone(um(3_400), um(2_000), um(3_000), 24).expect("a thread")),
        ));
    }
    bodies
}

/// The part document of one record: its bodies and, when it drills, the line its model carries.
///
/// The bodies and the line both run along the local `-Z`, so a placement whose `+Z` is the face
/// normal puts the fastener into the board it hangs on — the direction the armed insertion gives it.
fn part(name: &str, bodies: Vec<(String, Placement, Geometry)>, line: Option<Line>) -> Project {
    let root = Container::new(node(1), name, Placement::IDENTITY, Vec::new());
    let mut project = Project::new(root).expect("a part document");
    let root_id = project.root().id();
    for (object, placement, geometry) in bodies {
        project.add_object(root_id, object, placement, geometry).expect("a body");
    }
    if let Some(Line { response, main, length }) = line {
        project
            .add_drilling(
                root_id,
                "Drill",
                turn(),
                DrillingSpec::new(response, main, length, true).expect("a line spec"),
            )
            .expect("a line of drilling");
    }
    project
}

/// One part document written into the package, with the reference a record stores.
fn write_part(
    parts: &Path,
    file: &str,
    name: &str,
    bodies: Vec<(String, Placement, Geometry)>,
    line: Option<Line>,
) -> PartRef {
    let bytes = SceneFile::new(part(name, bodies, line)).to_bytes().expect("a part document serializes");
    fs::write(parts.join(file), &bytes).expect("the part document is written");
    let path = PartPath::new(format!("parts/{file}")).expect("a path inside the package");
    PartRef::new(path, ContentHash::of_bytes(&bytes), None)
}

/// The one rule the package ships: the shop's System 32 row on a side panel.
const SYSTEM_32: &str = r#"{
  "version": 1,
  "id": "system-32-side",
  "rule": "side-panel-pattern",
  "label": "System 32 row on a side panel",
  "family": "fastener",
  "owner": { "kind": "standard" },
  "axes": [{ "kind": "steps", "key": "thickness", "type": "length", "min": 16000, "max": 22000, "step": 2000 }],
  "result": [
    { "key": "pattern", "type": "positions", "required": true },
    { "key": "min-wall", "type": "length", "required": true },
    { "key": "engagement", "type": "length", "required": true }
  ],
  "cells": [
    { "keys": [16000], "result": { "pattern": { "pitch": 32000, "setback": 37000, "min_corner": 32000, "count": { "kind": "fit" } }, "min-wall": 4000, "engagement": 12000 } },
    { "keys": [18000], "result": { "pattern": { "pitch": 32000, "setback": 37000, "min_corner": 32000, "count": { "kind": "fit" } }, "min-wall": 4000, "engagement": 12000 } },
    { "keys": [20000], "result": { "pattern": { "pitch": 32000, "setback": 37000, "min_corner": 32000, "count": { "kind": "fit" } }, "min-wall": 4000, "engagement": 12000 } },
    { "keys": [22000], "result": { "pattern": { "pitch": 32000, "setback": 37000, "min_corner": 32000, "count": { "kind": "fit" } }, "min-wall": 4000, "engagement": 12000 } }
  ]
}
"#;

/// The shop's two-fastener rule: 37 mm from each end of the edge, with no pitch of its own.
const EDGE_OFFSET: &str = r#"{
  "version": 1,
  "id": "edge-offset",
  "rule": "edge-offset",
  "label": "Two fasteners, 37 mm from each end",
  "family": "fastener",
  "owner": { "kind": "standard" },
  "axes": [{ "kind": "steps", "key": "thickness", "type": "length", "min": 16000, "max": 22000, "step": 2000 }],
  "result": [
    { "key": "pattern", "type": "positions", "required": true },
    { "key": "min-wall", "type": "length", "required": true },
    { "key": "engagement", "type": "length", "required": true }
  ],
  "cells": [
    { "keys": [16000], "result": { "pattern": { "pitch": 0, "setback": 37000, "min_corner": 37000, "count": { "kind": "fixed", "count": 2 }, "align": "ends" }, "min-wall": 4000, "engagement": 12000 } },
    { "keys": [18000], "result": { "pattern": { "pitch": 0, "setback": 37000, "min_corner": 37000, "count": { "kind": "fixed", "count": 2 }, "align": "ends" }, "min-wall": 4000, "engagement": 12000 } },
    { "keys": [20000], "result": { "pattern": { "pitch": 0, "setback": 37000, "min_corner": 37000, "count": { "kind": "fixed", "count": 2 }, "align": "ends" }, "min-wall": 4000, "engagement": 12000 } },
    { "keys": [22000], "result": { "pattern": { "pitch": 0, "setback": 37000, "min_corner": 37000, "count": { "kind": "fixed", "count": 2 }, "align": "ends" }, "min-wall": 4000, "engagement": 12000 } }
  ]
}
"#;

/// The base this test writes: the directory root of `app/tests/recipes/catalogue`.
fn base() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("recipes").join("catalogue")
}

/// The checked-in base is one this build reads: every record, every part and the rule.
#[test]
fn the_recipe_catalogue_is_a_directory_this_build_reads() {
    let root = base();
    let catalogue = catalog::FolderSource::at(&root).snapshot().expect("the base reads");
    assert_eq!(catalogue.items().count(), 21, "every record the base declares");
    let mut parts = 0;
    for record in catalogue.items() {
        let Some(part) = record.part() else { continue };
        let path = root.join("packages").join("workshop").join(part.path().as_str());
        let bytes = fs::read(&path).expect("a part document is there");
        project::parse_part(&bytes, Path::new(part.path().as_str())).expect("the part obeys its contract");
        assert_eq!(ContentHash::of_bytes(&bytes), *part.hash(), "the record is linked to these bytes");
        parts += 1;
    }
    assert_eq!(parts, 4, "four records carry a model");

    // The confirmat names the shop's two-fastener rule, and the row it derives is one position at
    // each end: 37 mm from the near edge and 37 mm from the far one, on a 500 mm joint.
    let confirmat = catalogue.item(item(303)).expect("the confirmat record");
    assert_eq!(catalogue.rule_name(confirmat, "layout-rule"), Some("edge-offset"));
    let positions = catalogue.fastener_positions(item(303), mm(18), mm(500)).expect("the edge rule answers");
    let positions: Vec<i64> = positions.iter().map(|position| position.micrometres() / 1_000).collect();
    assert_eq!(positions, vec![37, 463], "one fastener at each 37 mm setback");
}

/// The standards file beside the base is one this build reads, with the factory's two blanks.
#[test]
fn the_recipe_standards_file_is_one_this_build_reads() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("recipes").join("standards.json");
    let text = fs::read_to_string(path).expect("the standards file is there");
    let standards = model::Standards::read_json(&text).expect("the standards file is usable");
    let blanks = standards.profile.blanks();
    assert_eq!(blanks.len(), 2);
    assert_eq!(blanks[0].label().as_str(), "Наколка");
    assert!(!blanks[1].label().is_blank());
    for blank in blanks {
        blank.bores().expect("the factory's numbers are ones the document drills with");
    }
    let (near, far) = blanks[1].bores().expect("the confirmat's two bores");
    assert_eq!(near.map(Bore::diameter), Some(mm(7)), "the response in the face is Ø7");
    assert_eq!(near.and_then(|bore| bore.depth().blind()), Some(mm(14)), "and 14 mm deep");
    assert_eq!(far.map(Bore::diameter), Some(mm(5)), "the main in the end is Ø5");
    assert_eq!(far.and_then(|bore| bore.depth().blind()), Some(mm(30)), "and 30 mm deep");
}

#[test]
#[ignore = "rewrites the checked-in nomenclature base when the package changes"]
fn regenerate_the_recipe_catalogue() {
    let root = base();
    let package = root.join("packages").join("workshop");
    let items_dir = package.join("items");
    let parts_dir = package.join("parts");
    let rules_dir = package.join("rules");
    let _ = fs::remove_dir_all(&package);
    for folder in [&items_dir, &parts_dir, &rules_dir] {
        fs::create_dir_all(folder).expect("the package folder is made");
    }

    // The directory, the manifest and the registry: what the reader opens first.
    fs::write(
        root.join("directory.json"),
        format!("{{ \"version\": {}, \"packages\": [\"workshop\"] }}\n", catalog::CATALOGUE_VERSION),
    )
    .expect("the connected list is written");
    let manifest = ManifestWire {
        version: catalog::MANIFEST_VERSION,
        id: PACKAGE,
        name: "Wardrobe recipe workshop".to_owned(),
        package_version: 1,
        requires: Vec::new(),
        rules: vec!["system-32-side".to_owned(), "edge-offset".to_owned()],
    };
    fs::write(
        package.join("manifest.json"),
        format!("{}\n", serde_json::to_string_pretty(&manifest).expect("a manifest")),
    )
    .expect("the manifest is written");
    let registry_text = format!("{}\n", serde_json::to_string_pretty(&registry()).expect("a registry"));
    fs::write(package.join("registry.json"), &registry_text).expect("the registry is written");
    fs::write(rules_dir.join("system-32-side.json"), SYSTEM_32).expect("the rule is written");
    fs::write(rules_dir.join("edge-offset.json"), EDGE_OFFSET).expect("the edge rule is written");

    // The registries the records are read through, built exactly as the reader builds them.
    let rows = serde_json::from_str::<RegistryWire>(&registry_text)
        .expect("the written registry reads")
        .rows()
        .expect("the registry rows are valid");
    let kinds = KindRegistry::new(rows.kinds).expect("one kind registry");
    let properties = PropertyRegistry::new(rows.properties).expect("one property registry");
    let folders = catalog::FolderRegistry::new(rows.folders).expect("one folder registry");
    let units = catalog::UnitRegistry::new(rows.units).expect("one unit registry");
    let code = |slug: &str| properties.by_slug(slug).expect("a property row").code();
    let kind_of = |slug: &str| kinds.by_slug(slug).expect("a kind row").code();
    let folder_of = |slug: &str| folders.by_slug(slug).expect("a folder row").code();
    let unit_of = |slug: &str| units.by_slug(slug).expect("a unit row").code();

    // The part documents. A body is drawn simply, as the wardrobe recipe draws its legs; the two
    // fasteners carry the line of drilling their model drills with (O39).
    let confirmat = write_part(
        &parts_dir,
        "confirmat-7x50.z3l",
        "Confirmat",
        confirmat_bodies(),
        Some(Line::both(
            Bore::new(mm(7), BoreDepth::Blind(mm(14))).expect("the response bore"),
            Bore::new(mm(5), BoreDepth::Blind(mm(30))).expect("the main bore"),
            mm(30),
        )),
    );
    let hinge = write_part(
        &parts_dir,
        "hinge-35.z3l",
        "Hinge 35",
        vec![body("Body", turn(), boxed(35_000, 35_000, 13_000))],
        Some(Line::main(mm(35), mm(13), mm(13))),
    );
    let runner = write_part(
        &parts_dir,
        "runner-450.z3l",
        "Runner 450",
        vec![body("Body", turn(), boxed(450_000, 45_000, 12_000))],
        None,
    );
    let handle = write_part(
        &parts_dir,
        "handle-128.z3l",
        "Handle 128",
        vec![body("Body", turn(), boxed(128_000, 12_000, 10_000))],
        None,
    );

    // The records: the four the wardrobe recipe names keep their ids, so the recipe and its scenarios
    // stay the same; the rest stock one record of every kind the base declares.
    let record = |serial: u32,
                  kind: &str,
                  name: &str,
                  slug: &str,
                  folder: &str,
                  unit: &str,
                  props: Vec<(&str, PropertyValue)>| {
        let props = props.into_iter().map(|(key, value)| (code(key), value)).collect();
        NomenclatureItem::new(item(serial), kind_of(kind), name, Slug::new(slug).expect("a slug"), props)
            .expect("a record")
            .filed_in(folder_of(folder))
            .measured_in(unit_of(unit))
    };
    let mut records = vec![
        // The carcass boards, white and oak, and the thin back sheet.
        record(
            2,
            "chipboard",
            "White melamine chipboard 18 mm",
            "board-2",
            "materials",
            "sheet",
            vec![
                ("thickness", PropertyValue::Length(mm(18))),
                ("material", PropertyValue::Text("chipboard".to_owned())),
                ("color", PropertyValue::Text("white".to_owned())),
            ],
        ),
        record(
            3,
            "fibreboard",
            "HDF back sheet 4 mm",
            "board-3",
            "materials",
            "sheet",
            vec![
                ("thickness", PropertyValue::Length(mm(4))),
                ("material", PropertyValue::Text("hdf".to_owned())),
                ("color", PropertyValue::Text("raw".to_owned())),
            ],
        ),
        record(
            4,
            "chipboard",
            "White melamine chipboard 16 mm",
            "board-4",
            "materials",
            "sheet",
            vec![
                ("thickness", PropertyValue::Length(mm(16))),
                ("material", PropertyValue::Text("chipboard".to_owned())),
                ("color", PropertyValue::Text("white".to_owned())),
            ],
        ),
        record(
            5,
            "chipboard",
            "White melamine chipboard 10 mm",
            "board-5",
            "materials",
            "sheet",
            vec![
                ("thickness", PropertyValue::Length(mm(10))),
                ("material", PropertyValue::Text("chipboard".to_owned())),
                ("color", PropertyValue::Text("white".to_owned())),
            ],
        ),
        record(
            6,
            "chipboard",
            "Oak veneered chipboard 18 mm",
            "board-6",
            "materials",
            "sheet",
            vec![
                ("thickness", PropertyValue::Length(mm(18))),
                ("material", PropertyValue::Text("chipboard".to_owned())),
                ("color", PropertyValue::Text("oak".to_owned())),
            ],
        ),
        // The edge the wardrobe recipe bands its visible ends with.
        record(
            103,
            "edge-banding",
            "White ABS edge 1 mm",
            "band-103",
            "banding",
            "m",
            vec![
                ("thickness", PropertyValue::Length(mm(1))),
                ("width", PropertyValue::Length(mm(22))),
                ("material", PropertyValue::Text("abs".to_owned())),
                ("color", PropertyValue::Text("white".to_owned())),
            ],
        ),
        record(
            101,
            "edge-banding",
            "Oak ABS edge 2 mm",
            "band-101",
            "banding",
            "m",
            vec![
                ("thickness", PropertyValue::Length(mm(2))),
                ("width", PropertyValue::Length(mm(22))),
                ("material", PropertyValue::Text("abs".to_owned())),
                ("color", PropertyValue::Text("oak".to_owned())),
            ],
        ),
        // The tools the park mounts: a blade, a bit and three drills, Ø5 and Ø7 being the two a
        // factory's blank names (O37, O38).
        record(
            201,
            "saw-blade",
            "4 mm kerf blade",
            "blade-201",
            "tools",
            "piece",
            vec![("kerf", PropertyValue::Length(mm(4))), ("cutting-length", PropertyValue::Length(mm(30)))],
        ),
        record(
            202,
            "router-bit",
            "6 mm straight bit",
            "bit-202",
            "tools",
            "piece",
            vec![("diameter", PropertyValue::Length(mm(6))), ("cutting-length", PropertyValue::Length(mm(18)))],
        ),
        record(
            205,
            "drill",
            "Ø5 twist drill",
            "drill-205",
            "tools",
            "piece",
            vec![
                ("diameter", PropertyValue::Length(mm(5))),
                ("cutting-length", PropertyValue::Length(mm(52))),
                ("point-angle", PropertyValue::Number(118_000)),
            ],
        ),
        record(
            206,
            "drill",
            "Ø7 through drill",
            "drill-206",
            "tools",
            "piece",
            vec![
                ("diameter", PropertyValue::Length(mm(7))),
                ("cutting-length", PropertyValue::Length(mm(70))),
                ("point-angle", PropertyValue::Number(118_000)),
            ],
        ),
        record(
            207,
            "drill",
            "Ø8 twist drill",
            "drill-207",
            "tools",
            "piece",
            vec![
                ("diameter", PropertyValue::Length(mm(8))),
                ("cutting-length", PropertyValue::Length(mm(75))),
                ("point-angle", PropertyValue::Number(118_000)),
            ],
        ),
        // The hardware: a dowel with no model, a confirmat and a hinge whose models drill, a runner
        // and a handle whose models are shape only, and the rail's pipe.
        record(
            302,
            "fastener",
            "Dowel 8 x 30",
            "fastener-302",
            "components",
            "piece",
            vec![
                ("length", PropertyValue::Length(mm(30))),
                ("diameter", PropertyValue::Length(mm(8))),
                ("layout-rule", PropertyValue::Rule("side-panel-pattern".to_owned())),
            ],
        ),
        record(
            303,
            "fastener",
            "Конфирмат 7.0x50",
            "fastener-303",
            "components",
            "piece",
            vec![
                ("length", PropertyValue::Length(mm(50))),
                ("diameter", PropertyValue::Length(mm(7))),
                ("layout-rule", PropertyValue::Rule("edge-offset".to_owned())),
                (
                    "price",
                    PropertyValue::Money(catalog::Price::typed(
                        catalog::Money::from_minor(55),
                        catalog::Currency::new("RUB", 100).expect("the shop's money"),
                    )),
                ),
            ],
        )
        .with_part(confirmat),
        record(
            304,
            "component",
            "Hinge 35",
            "component-304",
            "components",
            "piece",
            vec![
                ("length", PropertyValue::Length(mm(35))),
                ("width", PropertyValue::Length(mm(35))),
                ("depth", PropertyValue::Length(mm(13))),
            ],
        )
        .with_part(hinge),
        record(
            305,
            "component",
            "Runner 450",
            "component-305",
            "components",
            "piece",
            vec![
                ("length", PropertyValue::Length(mm(450))),
                ("width", PropertyValue::Length(mm(45))),
                ("depth", PropertyValue::Length(mm(12))),
            ],
        )
        .with_part(runner),
        record(
            306,
            "component",
            "Handle 128",
            "component-306",
            "components",
            "piece",
            vec![
                ("length", PropertyValue::Length(mm(128))),
                ("width", PropertyValue::Length(mm(12))),
                ("depth", PropertyValue::Length(mm(10))),
            ],
        )
        .with_part(handle),
        record(
            301,
            "component",
            "Adjustable leg 60 x 50",
            "component-301",
            "components",
            "piece",
            vec![
                ("length", PropertyValue::Length(mm(50))),
                ("width", PropertyValue::Length(mm(60))),
                ("depth", PropertyValue::Length(mm(60))),
                (
                    "price",
                    PropertyValue::Money(catalog::Price::typed(
                        catalog::Money::from_minor(18_000),
                        catalog::Currency::new("RUB", 100).expect("the shop's money"),
                    )),
                ),
            ],
        )
        .classed_as("50.12".parse::<ClassCode>().expect("a support class")),
        record(
            401,
            "bar",
            "Chrome hanging pipe 25",
            "bar-401",
            "profiles",
            "m",
            vec![
                ("length", PropertyValue::Length(mm(2_000))),
                ("diameter", PropertyValue::Length(mm(25))),
                ("cut-multiple", PropertyValue::Length(mm(1_000))),
            ],
        ),
        // The rail the recipe hangs in the wardrobe: bought by the metre, cut to its 373 mm span.
        record(
            402,
            "bar",
            "Hanging rail 25 x 373",
            "bar-402",
            "profiles",
            "m",
            vec![
                ("length", PropertyValue::Length(mm(373))),
                ("diameter", PropertyValue::Length(mm(25))),
                ("cut-multiple", PropertyValue::Length(mm(1_000))),
                (
                    "price",
                    PropertyValue::Money(catalog::Price::typed(
                        catalog::Money::from_minor(32_000),
                        catalog::Currency::new("RUB", 100).expect("the shop's money"),
                    )),
                ),
            ],
        )
        .classed_as("20.06".parse::<ClassCode>().expect("a hanging rail class")),
        // A shop-made assembly: a name and a price, with no geometry of its own.
        record(501, "assembly", "Hanging rail assembly", "assembly-501", "assemblies", "set", Vec::new()),
    ];
    records.sort_by_key(|record| record.id().serial());

    // The one writer of a directory writes them, validating the whole package as the reader would.
    let mut writer = FolderWriter::open(root.clone()).expect("the directory takes its one writer");
    writer.save_items("workshop", &records).expect("the records are written");
    writer.close();

    // Read the base back through the reader the program uses: every record is there, every part a
    // record names parses under the part contract, and the record is linked to those exact bytes.
    let base = catalog::FolderSource::at(root.clone()).snapshot().expect("the base reads");
    assert_eq!(base.items().count(), records.len(), "every record is read back");
    let mut parts = 0;
    for record in base.items() {
        let Some(part) = record.part() else { continue };
        let path = root.join("packages").join("workshop").join(part.path().as_str());
        let bytes = fs::read(&path).expect("a part document is there");
        project::parse_part(&bytes, Path::new(part.path().as_str())).expect("the part obeys its contract");
        assert_eq!(ContentHash::of_bytes(&bytes), *part.hash(), "the record is linked to these bytes");
        parts += 1;
    }
    assert_eq!(parts, 4, "four records carry a model");
    println!("wrote {} records and {} part documents under {}", records.len(), parts, root.display());
}
