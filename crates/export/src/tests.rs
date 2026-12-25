//! The exporter's own gate: the column table, the two writers, the number boundary and the golden.

#![allow(clippy::expect_used)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use catalog::{Currency, Money, Starter};
use model::{
    Bounds, ClassCode, EdgeId, EdgeRef, FastenEnd, FastenSpan, Fastening, Id, ItemId, MachiningAnchor, MachiningParams,
    PanelNominalSize, Placement, Project, PropertyValue, SYSTEM_CLASS,
};
use serde_json::Value;
use testkit::{millimetres, sample_edge_material_id, sample_material_id};

use crate::fixtures::fixture;
use crate::table::Cell;
use crate::write::{PriceAging, exported_on};
use crate::*;

/// The options a golden package is built with: no clock, so two runs and the checked-in file agree.
fn golden_options(project: &Project) -> ExportOptions {
    ExportOptions {
        timestamp: None,
        document: DocumentMeta { file: Some("cabinet.z3l".to_owned()), revision: project.revision().get(), hash: None },
        order: Some(OrderMeta { number: Some("2026-114".to_owned()), version: Some(1) }),
        price_max_age_days: None,
    }
}

fn built() -> OrderPackage {
    let (project, catalog) = fixture();
    let options = golden_options(&project);
    OrderPackage::build(&project, &catalog, options).expect("the fixture builds a package")
}

fn scratch(name: &str) -> PathBuf {
    testkit::scratch_dir(name)
}

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/package")
}

#[test]
fn every_table_is_declared_once_with_a_key_it_carries() {
    let mut names = BTreeSet::new();
    for table in TABLES {
        assert!(names.insert(table.name), "table `{}` is declared twice", table.name);
        assert!(table.file.ends_with(".jsonl"), "`{}` writes a JSON Lines file", table.name);
        assert!(!table.columns.is_empty(), "`{}` has columns", table.name);
        for key in table.key.split('+') {
            assert!(
                table.columns.iter().any(|column| column.name == key),
                "`{}` orders by `{key}`, which is not one of its columns",
                table.name
            );
        }
        let mut columns = BTreeSet::new();
        for column in table.columns {
            assert!(columns.insert(column.name), "`{}` declares `{}` twice", table.name, column.name);
        }
    }
}

#[test]
fn a_record_is_checked_against_the_column_table() {
    let spec = table("materials").expect("the materials table is declared");
    let mut data = TableData::new(spec);
    assert!(matches!(
        data.push(vec![Cell::Integer(1)]),
        Err(ExportError::ColumnCount { table: "materials", expected: 12, .. })
    ));
    assert!(matches!(
        data.push(materials_row(Cell::Integer(18))),
        Err(ExportError::ColumnType { table: "materials", column: "kind", .. })
    ));
}

/// One valid `materials` row, with the `kind` cell replaced by whatever a test needs it to be.
fn materials_row(kind: Cell) -> Vec<Cell> {
    vec![
        Cell::Text("1-1".to_owned()),
        Cell::Text("Board".to_owned()),
        kind,
        Cell::Integer(18_000),
        Cell::Integer(0),
        Cell::Text("white".to_owned()),
        Cell::Integer(2_800_000),
        Cell::Integer(2_070_000),
        Cell::Text("chipboard-18".to_owned()),
        Cell::Integer(320_000),
        Cell::Text("2026-01-01".to_owned()),
        Cell::Integer(0),
    ]
}

#[test]
fn a_fixed_time_formats_as_rfc3339() {
    assert_eq!(timestamp_from_unix(0).expect("the epoch"), "1970-01-01T00:00:00Z");
    assert_eq!(timestamp_from_unix(1_700_000_000).expect("a known time"), "2023-11-14T22:13:20Z");
    assert_eq!(timestamp_from_unix(1_709_164_800).expect("the leap day"), "2024-02-29T00:00:00Z");
}

#[test]
fn the_manifest_lists_the_writer_tables_and_their_columns() {
    let directory = scratch("manifest");
    built().write_dir(&directory).expect("the package is written");
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(directory.join("manifest.json")).expect("the manifest"))
            .expect("the manifest is JSON");
    assert_eq!(manifest["format"], FORMAT);
    assert_eq!(manifest["version"], VERSION);
    assert_eq!(manifest["units"]["rotation_scale"], ROTATION_SCALE);
    let tables = manifest["tables"].as_array().expect("tables are an array");
    assert_eq!(tables.len(), TABLES.len());
    for (entry, spec) in tables.iter().zip(TABLES) {
        assert_eq!(entry["name"], spec.name);
        assert_eq!(entry["file"], spec.file);
        assert_eq!(entry["key"], spec.key);
        let columns = entry["columns"].as_array().expect("columns are an array");
        assert_eq!(columns.len(), spec.columns.len());
        for (column, declared) in columns.iter().zip(spec.columns) {
            assert_eq!(column["name"], declared.name);
            assert_eq!(column["type"], declared.kind.as_str());
        }
        let count = manifest["counts"][spec.name].as_u64().expect("a count");
        assert_eq!(
            count as usize,
            std::fs::read_to_string(directory.join(spec.file)).expect("a table").lines().count()
        );
    }
}

#[test]
fn every_csv_copy_carries_exactly_the_columns_its_table_declares() {
    let directory = scratch("csv-columns");
    built().write_dir(&directory).expect("the package is written");
    for spec in TABLES {
        let csv = std::fs::read_to_string(directory.join(csv_name(spec.name))).expect("a csv copy");
        let header = csv.lines().next().expect("a header line");
        let names: Vec<&str> = header.split(',').collect();
        let declared: Vec<&str> = spec.columns.iter().map(|column| column.name).collect();
        assert_eq!(names, declared, "the csv header of `{}` matches its declared columns", spec.name);
    }
}

#[test]
fn two_exports_of_one_revision_are_identical() {
    let package = built();
    let first = scratch("identical-first");
    let second = scratch("identical-second");
    package.write_dir(&first).expect("the first package is written");
    package.write_dir(&second).expect("the second package is written");
    assert_dirs_equal(&first, &second);
}

#[test]
fn the_single_form_embeds_the_same_manifest_and_tables() {
    let package = built();
    let directory = scratch("single-dir");
    package.write_dir(&directory).expect("the directory form is written");
    let single = directory.join("package.json");
    package.write_single(&single).expect("the single form is written");
    let value: Value = serde_json::from_slice(&std::fs::read(&single).expect("the single file")).expect("JSON");
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(directory.join("manifest.json")).expect("the manifest")).expect("JSON");
    assert_eq!(value["manifest"], manifest);
    for spec in TABLES {
        let lines = std::fs::read_to_string(directory.join(spec.file)).expect("a table");
        let expected: Vec<Value> = lines.lines().map(|line| serde_json::from_str(line).expect("a record")).collect();
        assert_eq!(value["tables"][spec.name], Value::Array(expected));
    }
}

#[test]
fn no_machine_table_carries_a_float() {
    let directory = scratch("no-floats");
    built().write_dir(&directory).expect("the package is written");
    for spec in TABLES {
        let lines = std::fs::read_to_string(directory.join(spec.file)).expect("a table");
        for line in lines.lines() {
            let record: Value = serde_json::from_str(line).expect("a record");
            assert!(!has_float(&record), "`{}` carries a float: {line}", spec.name);
        }
    }
}

#[test]
fn two_products_group_their_parts_by_product_id() {
    let package = built();
    let parts = package.table("parts").expect("the parts table");
    let products = package.table("products").expect("the products table");
    let product_ids: BTreeSet<i64> = products
        .rows()
        .iter()
        .filter_map(|row| match row.first() {
            Some(Cell::Integer(id)) => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(product_ids.len(), 2, "the fixture carries two cabinets");
    let part_products: BTreeSet<i64> = parts
        .rows()
        .iter()
        .filter_map(|row| match row.get(1) {
            Some(Cell::Integer(id)) if *id != 0 => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(part_products, product_ids, "every product owns at least one part");
}

#[test]
fn a_csv_copy_quotes_text_that_needs_it() {
    let spec = table("materials").expect("the materials table is declared");
    let mut data = TableData::new(spec);
    let mut row = materials_row(Cell::Text("chipboard".to_owned()));
    row[1] = Cell::Text("Board, oak".to_owned());
    data.push(row).expect("a valid row");
    let csv = table_csv(&data).expect("the csv copy");
    assert!(csv.contains("\"Board, oak\""), "a comma in a name is quoted");
}

#[test]
fn a_glass_material_makes_its_facade_read_as_glass() {
    let (project, _) = fixture();
    let catalog = catalog::Starter::new()
        .board("glass", 1, "Glass", "glass", millimetres(18))
        .decor("clear")
        .catalogue()
        .expect("a package whose board is glass");
    let package = OrderPackage::build(&project, &catalog, golden_options(&project)).expect("the package");
    let facades = package.table("facades").expect("the facades table");
    assert_eq!(facades.rows().first().and_then(|row| row.get(8)), Some(&Cell::Boolean(true)));
}

#[test]
fn a_support_and_a_rail_are_counted_against_their_records_and_priced_from_them() {
    // A record is what the order counts and pays for: a support by the piece, a bar by the metre it is
    // bought in, so a 600 mm rail costs the metre (O17, ADR 0267).
    let catalogue = Starter::new()
        .support(301, "Leg 60 x 60 x 50", (millimetres(60), millimetres(60), millimetres(50)))
        .stocked("leg-60", Money::from_minor(18_000))
        .bar(104, "Chrome pipe 25", millimetres(2_000), millimetres(25), millimetres(1_000), "20.06")
        .stocked("pipe-25", Money::from_minor(32_000))
        .currency(Currency::new("RUB", 100).ok())
        .catalogue()
        .expect("the package builds");
    let (mut project, product) = testkit::sample_product_project();
    let leg = ItemId::new(1, 301).expect("an item");
    let pipe = ItemId::new(1, 104).expect("an item");
    let leg_box = Bounds::of_micrometres([0, 0, 0], [60_000, 50_000, 60_000]).expect("a box");
    let leg_id =
        project.add_instance(product, "Front left leg", leg, Placement::IDENTITY, Some(leg_box)).expect("a leg");
    project
        .set_property(leg_id, SYSTEM_CLASS, PropertyValue::class("50.12".parse::<ClassCode>().expect("a class")))
        .expect("the leg is a support");
    let rail_box = Bounds::of_micrometres([0, 0, 0], [25_000, 25_000, 600_000]).expect("a box");
    let rail_id = project.add_instance(product, "Rail", pipe, Placement::IDENTITY, Some(rail_box)).expect("a rail");
    project
        .set_property(rail_id, SYSTEM_CLASS, PropertyValue::class("20.06".parse::<ClassCode>().expect("a class")))
        .expect("the rail hangs clothes");

    let package = OrderPackage::build(&project, &catalogue, golden_options(&project)).expect("the package");

    let fittings = package.table("fittings").expect("the fittings table");
    let row = fittings
        .rows()
        .iter()
        .find(|row| matches!(row.first(), Some(Cell::Integer(id)) if *id == leg_id.get() as i64))
        .expect("the leg is a fitting");
    assert_eq!(row.get(1), Some(&Cell::Integer(0)), "a node classed as a fitting names no machining record");
    assert_eq!(row.get(7), Some(&Cell::Text(leg.to_string())), "the fitting is its record");
    assert_eq!(row.get(8), Some(&Cell::Integer(18_000)), "one leg costs what the record says a piece costs");

    let parts = package.table("parts").expect("the parts table");
    let row = parts
        .rows()
        .iter()
        .find(|row| matches!(row.first(), Some(Cell::Integer(id)) if *id == rail_id.get() as i64))
        .expect("the rail is a part of the cut list");
    assert_eq!(row.get(3), Some(&Cell::Text(pipe.to_string())), "the part names the record it is cut from");
    assert_eq!(row.get(5), Some(&Cell::Integer(600_000)), "the length is the longest extent it stands in");
    assert_eq!(row.get(6), Some(&Cell::Integer(25_000)), "the section is the narrowest");
    assert_eq!(row.get(13), Some(&Cell::Integer(32_000)), "600 mm of a metre-priced bar is charged a metre");
}

#[test]
fn an_interior_only_asset_is_no_order_line_and_a_linked_commodity_is_one() {
    // N45: a prop placed from the interior asset library names an asset id the catalogue does not
    // hold, so no bought line is written; the same asset promoted to a nomenclature item names a
    // catalogue record whose class buys by the piece, and the fittings table counts it.
    use catalog::{Catalogue, Kind, KindCode, KindRegistry, NomenclatureItem, Registries, Slug};
    let kind = Kind::new(KindCode::new(1).expect("a kind"), Slug::new("sink").expect("a slug"), "Sink", [], [], [])
        .expect("a kind");
    let kinds = KindRegistry::new([kind]).expect("one kind");
    let item = ItemId::new(1, 1).expect("an item");
    let record = NomenclatureItem::new(
        item,
        KindCode::new(1).expect("a kind"),
        "Sink 600",
        Slug::new("sink-600").expect("a slug"),
        Default::default(),
    )
    .expect("a record")
    .classed_as("60.01".parse().expect("a sink class"));
    let catalog = Catalogue::new([record], Registries { kinds, ..Registries::default() }).expect("a directory");
    let (mut project, product) = testkit::sample_product_project();
    let asset = ItemId::new(ItemId::INTERIOR_PACKAGE, 1).expect("an asset id");
    let bounds = Bounds::of_micrometres([0, 0, 0], [600_000, 450_000, 200_000]).expect("a box");
    let prop = project.add_instance(product, "Sink prop", asset, Placement::IDENTITY, Some(bounds)).expect("a prop");
    project.set_property(prop, SYSTEM_CLASS, PropertyValue::class("60.01".parse().expect("a class"))).expect("classed");
    let commodity = project.add_instance(product, "Sink", item, Placement::IDENTITY, Some(bounds)).expect("a sink");
    project
        .set_property(commodity, SYSTEM_CLASS, PropertyValue::class("60.01".parse().expect("a class")))
        .expect("classed");
    let package = OrderPackage::build(&project, &catalog, golden_options(&project)).expect("the package");
    let fittings = package.table("fittings").expect("the fittings table");
    let has = |id: Id| {
        fittings.rows().iter().any(|row| matches!(row.first(), Some(Cell::Integer(v)) if *v == id.get() as i64))
    };
    assert!(!has(prop), "an interior-only asset is no order line");
    assert!(has(commodity), "the linked commodity is one bought line");
}

#[test]
fn a_profile_member_is_a_linear_part_row_with_its_developed_length_and_record() {
    // A profile member is bought by the metre like a rail: its row carries the developed guide
    // length, the narrowest section side and the catalogue record it came from (N42, ADR 0349).
    let catalogue = Starter::new()
        .profile(103, "Oak cornice", millimetres(2_780), millimetres(40), millimetres(20))
        .stocked("cornice", Money::from_minor(48_000))
        .currency(Currency::new("RUB", 100).ok())
        .catalogue()
        .expect("the package builds");
    let (mut project, product) = testkit::sample_product_project();
    let record = ItemId::new(1, 103).expect("the profile record");
    let section =
        model::Path::rectangle([units::Length::ZERO, units::Length::ZERO], [millimetres(40), millimetres(20)])
            .expect("a section");
    let member = model::ProfileMember::new(
        section,
        Some(record),
        model::ProfileGuide::bent(millimetres(200), millimetres(100), millimetres(50)).expect("a bent guide"),
        model::SectionPlacement::IDENTITY,
        model::ProfileEnds::NONE,
    )
    .expect("a profile member");
    let id = project
        .add_object(product, "Plinth", Placement::IDENTITY, model::Geometry::Profile(member))
        .expect("add the profile");
    project
        .set_property(id, SYSTEM_CLASS, PropertyValue::class("20.02".parse::<ClassCode>().expect("a class")))
        .expect("the plinth class");

    let package = OrderPackage::build(&project, &catalogue, golden_options(&project)).expect("the package");
    let parts = package.table("parts").expect("the parts table");
    let row = parts
        .rows()
        .iter()
        .find(|row| matches!(row.first(), Some(Cell::Integer(node_id)) if *node_id == id.get() as i64))
        .expect("the profile is a part of the cut list");
    let expected = 200_000 + 100_000 + (50_000.0 * std::f64::consts::FRAC_PI_2).round() as i64;
    assert_eq!(row.get(3), Some(&Cell::Text(record.to_string())), "the part names its catalogue record");
    let Cell::Integer(length) = row.get(5).expect("a length") else {
        panic!("length is an integer");
    };
    assert!((*length - expected).abs() <= 1, "the length is the developed guide, got {length}");
    assert_eq!(row.get(6), Some(&Cell::Integer(20_000)), "the section is the narrowest side");
}

#[test]
fn a_part_carries_the_sum_of_its_banding_units() {
    let package = built();
    let parts = package.table("parts").expect("the parts table");
    let banding = package.table("banding").expect("the banding table");
    for row in parts.rows() {
        let Some(Cell::Integer(node_id)) = row.first() else {
            continue;
        };
        let total = banding
            .rows()
            .iter()
            .filter(|band| matches!(band.first(), Some(Cell::Integer(id)) if id == node_id))
            .filter_map(|band| match band.get(6) {
                Some(Cell::Integer(length)) => Some(*length),
                _ => None,
            })
            .sum::<i64>();
        assert_eq!(row.get(12), Some(&Cell::Integer(total)), "node {node_id} totals its bands");
    }
}

#[test]
fn a_stocked_material_carries_its_sheet_group_and_price() {
    let package = built();
    let materials = package.table("materials").expect("the materials table");
    let board = materials
        .rows()
        .iter()
        .find(|row| matches!(row.first(), Some(Cell::Text(id)) if *id == sample_material_id().to_string()))
        .expect("the board row");
    assert_eq!(board.get(6), Some(&Cell::Integer(2_800_000)), "the sheet length");
    assert_eq!(board.get(7), Some(&Cell::Integer(2_070_000)), "the sheet width");
    assert_eq!(board.get(8), Some(&Cell::Text("chipboard-18".to_owned())), "the stock group");
    assert_eq!(board.get(9), Some(&Cell::Integer(320_000)), "the sheet price");
    let edge = materials
        .rows()
        .iter()
        .find(|row| matches!(row.first(), Some(Cell::Text(id)) if *id == sample_edge_material_id().to_string()))
        .expect("the edge row");
    assert_eq!(edge.get(6), Some(&Cell::Integer(0)), "banding is not cut from a sheet");
    assert_eq!(edge.get(8), Some(&Cell::Text(String::new())));
    assert_eq!(edge.get(9), Some(&Cell::Integer(0)));
}

#[test]
fn every_part_costs_a_rounded_share_of_its_sheet() {
    let package = built();
    let parts = package.table("parts").expect("the parts table");
    let sheet_area = 2800i128 * 2070;
    let mut total = 0i64;
    let board = sample_material_id().to_string();
    for row in parts.rows() {
        let Some(Cell::Integer(area)) = row.get(9) else {
            panic!("a part carries its area");
        };
        let expected = match row.get(3) {
            Some(Cell::Text(material)) if *material == board => {
                (i128::from(320_000) * i128::from(*area) + sheet_area / 2) / sheet_area
            }
            _ => 0,
        };
        let expected = i64::try_from(expected).expect("a price fits");
        assert_eq!(row.get(13), Some(&Cell::Integer(expected)), "a part costs its area of the sheet");
        total = total.saturating_add(expected);
    }
    assert!(total > 0, "the fixture prices its parts");
    let products = package.table("products").expect("the products table");
    let priced: i64 = products
        .rows()
        .iter()
        .filter_map(|row| match row.get(15) {
            Some(Cell::Integer(price)) => Some(*price),
            _ => None,
        })
        .sum();
    assert_eq!(priced, total, "a product totals the prices of its parts");
}

#[test]
fn a_stocked_material_the_order_cuts_gets_one_sheet_row() {
    let package = built();
    let sheets = package.table("sheets").expect("the sheets table");
    assert_eq!(sheets.rows().len(), 1, "the fixture cuts one stocked material");
    let row = sheets.rows().first().expect("one sheet row");
    assert_eq!(row[0], Cell::Text(sample_material_id().to_string()));
    assert_eq!(row[1], Cell::Text("chipboard-18".to_owned()));
    assert_eq!(row[2], Cell::Integer(2_800_000));
    assert_eq!(row[3], Cell::Integer(2_070_000));
    assert_eq!(row[4], Cell::Integer(RULES.usable_length(2_800_000)), "the trim is taken per side");
    assert_eq!(row[5], Cell::Integer(RULES.usable_width(2_070_000)));
    assert_eq!(row[6], Cell::Integer(320_000));
    assert_eq!(row[7], Cell::Text(String::new()), "a typed price carries no date");
    assert_eq!(row[8], Cell::Integer(0), "and is judged neither fresh nor stale");
    assert_eq!(row[11], Cell::Integer(5_796_000), "2.8 x 2.07 m in square millimetres");

    let parts = package.table("parts").expect("the parts table");
    let of_material: Vec<&Vec<Cell>> = parts
        .rows()
        .iter()
        .filter(|part| matches!(part.get(3), Some(Cell::Text(id)) if *id == sample_material_id().to_string()))
        .collect();
    assert_eq!(row[9], Cell::Integer(i64::try_from(of_material.len()).expect("a count")));
    let area: i64 = of_material
        .iter()
        .filter_map(|part| match part.get(9) {
            Some(Cell::Integer(area)) => Some(*area),
            _ => None,
        })
        .sum();
    assert_eq!(row[10], Cell::Integer(area), "the row sums the areas of its parts");
}

#[test]
fn the_manifest_declares_the_rules_and_the_currency() {
    let directory = scratch("manifest-money");
    built().write_dir(&directory).expect("the package is written");
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(directory.join("manifest.json")).expect("the manifest"))
            .expect("the manifest is JSON");
    assert_eq!(manifest["rules"]["kerf_um"], RULES.kerf_um);
    assert_eq!(manifest["rules"]["trim_um"], RULES.trim_um);
    assert_eq!(manifest["money"]["currency"], "RUB");
    assert_eq!(manifest["money"]["minor_scale"], 100);
    assert_eq!(manifest["version"], 1, "the additive columns keep the major version");
}

#[test]
fn a_panels_texture_direction_is_the_grain_column_of_its_part_row() {
    // U185: the panel's own texture direction fills the cutting list's grain column; a panel with no
    // direction or an angle the three-value contract does not carry writes none.
    let (mut project, product) = testkit::sample_product_project();
    let catalog = testkit::sample_catalog();
    let size = model::PanelNominalSize::new(millimetres(600), millimetres(400)).expect("a size");
    let panel = project
        .add_panel(product, "Shelf", size, Some(sample_material_id()), millimetres(18), Placement::IDENTITY)
        .expect("a panel");
    let grain = |project: &Project| {
        let package = OrderPackage::build(project, &catalog, golden_options(project)).expect("a package");
        package
            .table("parts")
            .expect("the parts table")
            .rows()
            .iter()
            .find(|row| row.first() == Some(&Cell::Integer(panel.get() as i64)))
            .and_then(|row| row.get(10))
            .cloned()
    };
    assert_eq!(grain(&project), Some(Cell::Text("none".to_owned())));
    project.set_node_decor_direction(panel, Some(model::DecorDirection::AlongLength)).expect("the direction writes");
    assert_eq!(grain(&project), Some(Cell::Text("length".to_owned())));
    project.set_node_decor_direction(panel, Some(model::DecorDirection::AlongWidth)).expect("the direction writes");
    assert_eq!(grain(&project), Some(Cell::Text("width".to_owned())));
    let angle = model::DecorDirection::angle(units::Degrees::from_millidegrees(45_000)).expect("45 degrees");
    project.set_node_decor_direction(panel, Some(angle)).expect("the direction writes");
    assert_eq!(grain(&project), Some(Cell::Text("none".to_owned())));
}

#[test]
fn a_catalogue_without_stock_writes_no_sheet_row_and_no_currency() {
    let (project, _) = fixture();
    let catalog = catalog::Starter::new()
        .board("chipboard", 1, "Chipboard", "chipboard", millimetres(18))
        .decor("white")
        .catalogue()
        .expect("a package with no stock block");
    let package = OrderPackage::build(&project, &catalog, golden_options(&project)).expect("the package");
    assert!(package.table("sheets").expect("the sheets table").rows().is_empty());
    assert!(package.manifest().money.is_none(), "no price, no currency block");
    let parts = package.table("parts").expect("the parts table");
    for part in parts.rows() {
        assert_eq!(part.get(13), Some(&Cell::Integer(0)), "an unpriced part costs zero");
    }
}

#[test]
fn a_trimmed_part_is_exported_as_the_board_the_shop_cuts() {
    // N31: the frame and the board are two numbers and the package states both — the nominal columns
    // are the frame the part is placed by, the measured ones and the contour table are the board the
    // saw cuts, so the end trims reach every reader and a lap is never a second story about the size
    // (ADR 0240).
    let (mut project, product) = testkit::sample_product_project();
    let catalog = testkit::sample_catalog();
    let panel = project
        .add_panel(
            product,
            "Front",
            model::PanelNominalSize::new(millimetres(600), millimetres(700)).expect("a size"),
            Some(sample_material_id()),
            millimetres(18),
            model::Placement::IDENTITY,
        )
        .expect("a panel");
    project.set_panel_trim(panel, model::RectEdge::Bottom.id(), millimetres(2)).expect("a cut end");
    project.set_panel_trim(panel, model::RectEdge::Top.id(), millimetres(-14)).expect("a lap at the other");
    let package = OrderPackage::build(&project, &catalog, golden_options(&project)).expect("a package");

    let parts = package.table("parts").expect("the parts table");
    let row =
        parts.rows().iter().find(|row| row.first() == Some(&Cell::Integer(panel.get() as i64))).expect("the part row");
    assert_eq!(row.get(5), Some(&Cell::Integer(600_000)), "the frame's length");
    assert_eq!(row.get(6), Some(&Cell::Integer(700_000)), "and its width");
    assert_eq!(row.get(7), Some(&Cell::Integer(600_000)), "the board is the frame along X");
    assert_eq!(row.get(8), Some(&Cell::Integer(712_000)), "and 12 mm wider: 2 cut in, 14 let out");
    assert_eq!(row.get(9), Some(&Cell::Integer(600 * 712)), "the core area is the cut area");

    // The outline is the board, not the frame: it starts 2 mm inside the frame at the cut end and its
    // top edge stands 14 mm past the nominal one.
    let contours = package.table("contours").expect("the contours table");
    let mut of_part: Vec<&Vec<Cell>> =
        contours.rows().iter().filter(|row| row.first() == Some(&Cell::Integer(panel.get() as i64))).collect();
    of_part.sort_by_key(|row| match row.get(2) {
        Some(Cell::Integer(seq)) => *seq,
        _ => 0,
    });
    assert_eq!(of_part.len(), 4, "a rectangle is four segments");
    assert_eq!(of_part.first().and_then(|row| row.get(5)), Some(&Cell::Integer(2_000)), "the cut end");
    assert_eq!(
        of_part.get(1).and_then(|row| row.get(7)),
        Some(&Cell::Integer(714_000)),
        "the far end laps 14 mm past the frame"
    );
}

#[test]
fn a_rule_takes_the_trim_from_both_sides() {
    assert_eq!(Rules { kerf_um: 4_000, trim_um: 10_000 }.usable_length(2_800_000), 2_780_000);
    assert_eq!(Rules { kerf_um: 4_000, trim_um: 10_000 }.usable_width(2_070_000), 2_050_000);
    assert_eq!(Rules { kerf_um: 0, trim_um: 2_000 }.usable_length(1_000), 0, "a sheet narrower than its trim has none");
}

#[test]
fn a_price_older_than_the_workshop_limit_is_flagged_by_the_export_time() {
    // The package is a frozen copy, so the age is judged against the day it was built and not against
    // a clock read later: one file must not say two things about the same price.
    let system = catalog::ExternalSystemId::new("erp").expect("a system");
    let price = catalog::Price::imported(
        catalog::Money::from_minor(320_000),
        catalog::Currency::new("RUB", 100).expect("a currency"),
        system,
        catalog::Date::new(2026, 1, 1).expect("a date"),
    );
    let aging = PriceAging { today: exported_on("2026-11-20T09:15:00Z"), limit_days: Some(180) };
    assert_eq!(aging.freshness(&price).map(|fresh| fresh.is_stale()), Some(true), "323 days is past 180");
    let patient = PriceAging { limit_days: Some(365), ..aging };
    assert_eq!(patient.freshness(&price).map(|fresh| fresh.is_stale()), Some(false));
    assert_eq!(PriceAging { limit_days: None, ..aging }.freshness(&price), None, "no limit, no verdict");
    assert_eq!(
        aging.freshness(&catalog::Price::typed(
            catalog::Money::ZERO,
            catalog::Currency::new("RUB", 100).expect("a currency")
        )),
        Some(catalog::Freshness::Undated)
    );
    assert_eq!(exported_on("not a timestamp"), None, "a package with no clock makes no judgement");
}

#[test]
fn a_post_with_its_type_and_one_turned_in_its_placement_make_the_same_package() {
    // U139: the same board's order-package rows are unchanged from the version that carried the turn
    // in the placement; the node row keeps the frame the board really stands in.
    let catalog = testkit::sample_catalog();
    let mm = testkit::millimetres;
    let size = PanelNominalSize::new(mm(600), mm(400)).expect("a size");
    let at = geom::DVec3::new(100.0, 200.0, 300.0);
    let build = |kind: model::PanelType, placement: Placement| {
        let (mut project, product) = testkit::sample_product_project();
        project
            .add_panel_of_kind(product, "Post", size, Some(sample_material_id()), mm(18), placement, kind)
            .expect("a post");
        OrderPackage::build(&project, &catalog, golden_options(&project)).expect("the package builds")
    };
    let stored = Placement::new(at, geom::DQuat::IDENTITY).expect("a placement");
    let typed = build(model::PanelType::Post, stored);
    let turned =
        build(model::PanelType::Shelf, Placement::new(at, model::PanelType::Post.rotation()).expect("a frame"));

    let first = scratch("post-typed");
    let second = scratch("post-turned");
    typed.write_dir(&first).expect("the typed package is written");
    turned.write_dir(&second).expect("the turned package is written");
    assert_dirs_equal(&first, &second);
}

#[test]
fn an_end_profile_round_trips_into_the_order_package() {
    let (mut project, catalog) = fixture();
    let panel_id = Id::new(6).expect("id");
    assert_eq!(project.panel(panel_id).expect("side").name(), "Side");
    let machining = project.panel(panel_id).expect("side").machining().first().expect("cutout").id();
    let target = model::ProfileTarget::Cutout { machining };
    let profile = model::EdgeProfile::postform(
        target,
        millimetres(4),
        millimetres(2),
        model::ThicknessShift::from_parts(2_500).expect("shift"),
    )
    .expect("postform")
    .with_span(millimetres(10), millimetres(30))
    .expect("span")
    .with_finish(model::FinishSection::FaceA);
    // A legacy scene can still carry and export the record; saving a new one is refused (X177).
    assert!(testkit::store_profile_unchecked(&mut project, panel_id, profile), "the fixture panel exists");
    let package = OrderPackage::build(&project, &catalog, golden_options(&project)).expect("the package");
    let profiles = package.table("profiles").expect("the profiles table");
    assert_eq!(profiles.rows().len(), 1, "one profile row for the side");
    let row = &profiles.rows()[0];
    assert_eq!(row[0], Cell::Integer(panel_id.get() as i64));
    assert_eq!(row[1], Cell::Integer(0));
    assert_eq!(row[2], Cell::Json(serde_json::to_value(target).expect("target json")));
    assert_eq!(row[3], Cell::Text("roundover".to_owned()));
    assert_eq!(row[4], Cell::Integer(4_000));
    assert_eq!(row[5], Cell::Integer(2_000));
    assert_eq!(row[6], Cell::Integer(2_500));
    assert_eq!(row[7], Cell::Integer(10_000));
    assert_eq!(row[8], Cell::Integer(30_000));
    assert_eq!(row[9], Cell::Text("face_a".to_owned()));
}

#[test]
fn the_package_matches_the_golden() {
    let package = built();
    let update = std::env::var_os("Z3L_UPDATE_GOLDEN").is_some();
    let directory = if update { golden_dir() } else { scratch("golden") };
    package.write_dir(&directory).expect("the package is written");
    if update {
        return;
    }
    assert_dirs_equal(&directory, &golden_dir());
}

/// Every file of two package directories is byte-identical.
fn assert_dirs_equal(first: &Path, second: &Path) {
    let mut names: Vec<String> = std::fs::read_dir(first)
        .expect("the first directory")
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    let mut expected: Vec<String> = std::fs::read_dir(second)
        .expect("the second directory")
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    expected.sort();
    assert_eq!(names, expected, "the two packages hold the same files");
    for name in names {
        let left = std::fs::read(first.join(&name)).expect("a file of the first package");
        let right = std::fs::read(second.join(&name)).expect("a file of the second package");
        assert_eq!(left, right, "`{name}` is byte-identical");
    }
}

fn has_float(value: &Value) -> bool {
    match value {
        Value::Number(number) => number.is_f64(),
        Value::Array(values) => values.iter().any(has_float),
        Value::Object(values) => values.values().any(has_float),
        _ => false,
    }
}

#[test]
fn a_plain_board_cuts_a_panel_at_its_thickness_and_never_enters_a_price_or_a_sheet() {
    // O36: the program's own boards are what an imported project names, so a panel made from one is
    // 16 mm thick and the package names the record it came from. It carries no sheet and no price, so
    // it appears in no sheet row and adds no money to the order, and the package is never read back.
    let (mut project, product) = testkit::sample_product_project();
    let catalog = catalog::default_catalogue().expect("the starter package");
    let board = catalog.plain_board(millimetres(16)).expect("the plain 16 mm board");
    let shelf = project
        .add_panel(
            product,
            "Shelf",
            PanelNominalSize::new(millimetres(700), millimetres(500)).expect("a valid size"),
            Some(board.id),
            millimetres(16),
            Placement::IDENTITY,
        )
        .expect("a shelf is added");

    let package = OrderPackage::build(&project, &catalog, golden_options(&project)).expect("the package");
    let parts = package.table("parts").expect("the parts table");
    let row = parts
        .rows()
        .iter()
        .find(|row| matches!(row.first(), Some(Cell::Integer(id)) if *id == shelf.get() as i64))
        .expect("the shelf is a part");
    assert_eq!(row.get(3), Some(&Cell::Text(board.id.to_string())), "the part names the record it is cut from");
    assert_eq!(row.get(4), Some(&Cell::Integer(16_000)), "and is as thick as that record says");
    assert_eq!(row.get(13), Some(&Cell::Integer(0)), "a plain board is never priced");
    assert_eq!(row.get(14), Some(&Cell::Text("Chipboard 16 mm".to_owned())), "and prints the record's name");

    let materials = package.table("materials").expect("the materials table");
    let material = materials
        .rows()
        .iter()
        .find(|row| row.first() == Some(&Cell::Text(board.id.to_string())))
        .expect("the board is a material the order uses");
    assert_eq!(material.get(1), Some(&Cell::Text("Chipboard 16 mm".to_owned())), "by the name a person reads");
    assert_eq!(material.get(2), Some(&Cell::Text("chipboard".to_owned())), "and what it is made of");
    assert_eq!(material.get(6), Some(&Cell::Integer(0)), "no sheet is bought for it");
    assert_eq!(material.get(9), Some(&Cell::Integer(0)), "and no price is written into the package");
    assert!(
        package
            .table("sheets")
            .expect("the sheets table")
            .rows()
            .iter()
            .all(|sheet| sheet.first() != Some(&Cell::Text(board.id.to_string()))),
        "nothing nests a part into a sheet of a board nobody stocks"
    );
}

#[test]
fn a_three_millimetre_hdf_back_keeps_its_record_link_price_and_sheet() {
    // U252, O52: a back created from the catalogue's 3 mm HDF record is cut at 3 mm, names the
    // record in the parts table, enters the priced materials and sheets tables and carries a price.
    let (mut project, product) = testkit::sample_product_project();
    let catalog = catalog::default_catalogue().expect("the starter package");
    let board = catalog.boards().find(|board| board.name == "HDF back sheet 3 mm").expect("the O52 3 mm HDF record");
    let back = project
        .add_panel(
            product,
            "Back",
            PanelNominalSize::new(millimetres(700), millimetres(500)).expect("a valid size"),
            Some(board.id),
            millimetres(3),
            Placement::IDENTITY,
        )
        .expect("a back is added");

    let package = OrderPackage::build(&project, &catalog, golden_options(&project)).expect("the package");
    let parts = package.table("parts").expect("the parts table");
    let row = parts
        .rows()
        .iter()
        .find(|row| matches!(row.first(), Some(Cell::Integer(id)) if *id == back.get() as i64))
        .expect("the back is a part");
    assert_eq!(row.get(3), Some(&Cell::Text(board.id.to_string())), "the part names the catalogue record");
    assert_eq!(row.get(4), Some(&Cell::Integer(3_000)), "and is 3 mm thick");
    assert_eq!(row.get(14), Some(&Cell::Text("HDF back sheet 3 mm".to_owned())), "and prints its name");
    let price = match row.get(13) {
        Some(Cell::Integer(price)) => *price,
        other => panic!("the part carries a price, got {other:?}"),
    };
    assert!(price > 0, "the stocked 3 mm HDF record prices the back");
    let record = board.id.to_string();
    assert!(
        package
            .table("materials")
            .expect("the materials table")
            .rows()
            .iter()
            .any(|row| row.first() == Some(&Cell::Text(record.clone()))),
        "the record is a material the order uses"
    );
    assert!(
        package
            .table("sheets")
            .expect("the sheets table")
            .rows()
            .iter()
            .any(|row| row.first() == Some(&Cell::Text(record.clone()))),
        "and a sheet is bought for it"
    );
}

#[test]
fn a_board_authored_by_thickness_is_unpriced_and_prints_its_own_name() {
    // D8: a panel with no catalogue record is a board by its own thickness. The package never
    // invents a zero-priced material or sheet for it — nothing in the file claims a price, which is
    // what "unpriced" means — and the parts row prints the name the maker typed, or the plain board
    // sentence when there is none.
    let (mut project, product) = testkit::sample_product_project();
    let catalog = catalog::default_catalogue().expect("the starter package");
    let shelf = project
        .add_panel(
            product,
            "Shelf",
            PanelNominalSize::new(millimetres(700), millimetres(500)).expect("a valid size"),
            None,
            millimetres(15),
            Placement::IDENTITY,
        )
        .expect("a shelf is added");
    project.set_panel_thickness(shelf, millimetres(15), Some("Birch")).expect("the board is authored");
    assert_eq!(project.panel(shelf).expect("the shelf").material(), None);

    let package = OrderPackage::build(&project, &catalog, golden_options(&project)).expect("the package");
    let parts = package.table("parts").expect("the parts table");
    let row = parts
        .rows()
        .iter()
        .find(|row| matches!(row.first(), Some(Cell::Integer(id)) if *id == shelf.get() as i64))
        .expect("the shelf is a part");
    assert_eq!(row.get(3), Some(&Cell::Text(String::new())), "there is no record to name");
    assert_eq!(row.get(4), Some(&Cell::Integer(15_000)), "the thickness is the maker's number");
    assert_eq!(row.get(13), Some(&Cell::Integer(0)), "the price is zero");
    assert_eq!(row.get(14), Some(&Cell::Text("Birch".to_owned())), "and the row prints the name a person knows");

    let materials = package.table("materials").expect("the materials table");
    assert!(
        materials.rows().iter().all(|row| row.get(1) != Some(&Cell::Text("Birch".to_owned()))),
        "no zero-priced material row is invented for a board nobody stocks"
    );
    assert!(
        package
            .table("sheets")
            .expect("the sheets table")
            .rows()
            .iter()
            .all(|sheet| sheet.first() != Some(&Cell::Text(String::new()))),
        "and no sheet claims it"
    );

    // An empty name falls back to the plain board of its own thickness.
    project.set_panel_thickness(shelf, millimetres(15), None).expect("the name is cleared");
    let package = OrderPackage::build(&project, &catalog, golden_options(&project)).expect("the package");
    let parts = package.table("parts").expect("the parts table");
    let row = parts
        .rows()
        .iter()
        .find(|row| matches!(row.first(), Some(Cell::Integer(id)) if *id == shelf.get() as i64))
        .expect("the shelf is a part");
    assert_eq!(row.get(14), Some(&Cell::Text("Plain 15 mm board".to_owned())), "the fallback sentence");
}

#[test]
fn a_run_of_fasteners_is_a_purchase_line_of_the_panel_it_is_drilled_into() {
    // The prior art counts a run nowhere but in the panel's machining row, so a shop that installs
    // confirmats is told to buy none (K3, `docs/domain/fasteners.md` §6, O35). Here the run is a
    // `fittings` row: the panel that carries it, the record, the count its rule yields and the price
    // of that many pieces.
    let (mut project, product) = testkit::sample_product_project();
    let catalog = catalog::default_catalogue().expect("the starter package");
    let board = catalog.boards().next().map(|board| board.id).expect("the starter's board");
    let confirmat = ItemId::new(1, 302).expect("the confirmat");
    let side = project
        .add_panel(
            product,
            "Side",
            PanelNominalSize::new(millimetres(700), millimetres(500)).expect("a valid size"),
            Some(board),
            millimetres(18),
            Placement::IDENTITY,
        )
        .expect("a side is added");
    let edge = MachiningAnchor::edge(EdgeRef::Rect { edge: EdgeId::new(1).expect("edge 1") });
    let fastening = Fastening::new(
        confirmat,
        FastenSpan::Cleared { from: FastenEnd::Start, inset: millimetres(37), clearance: millimetres(32) },
    );
    let machining = project
        .add_machining(side, edge, MachiningParams::Fasten(fastening))
        .expect("a run of confirmats along the side's bottom edge");

    let package = OrderPackage::build(&project, &catalog, golden_options(&project)).expect("the package");
    let fittings = package.table("fittings").expect("the fittings table");
    let row = fittings
        .rows()
        .iter()
        .find(|row| matches!(row.first(), Some(Cell::Integer(id)) if *id == side.get() as i64))
        .expect("the run is a purchase line of the panel");
    assert_eq!(row.get(1), Some(&Cell::Integer(machining.get() as i64)), "the row names the run it counts");
    assert_eq!(row.get(4), Some(&Cell::Text("50.13".to_owned())), "a fastener is a fastener's class");
    assert_eq!(row.get(7), Some(&Cell::Text(confirmat.to_string())), "and the record is the fastener's");
    // A 700 mm edge, 37 mm in and 32 mm kept: the run is 631 mm, and the pattern lays 37 + 17 x 32 =
    // 581 mm of it, the last position keeping 50 mm from the far end.
    assert_eq!(row.get(6), Some(&Cell::Integer(18)), "the count is the rule's positions over the run");
    assert_eq!(row.get(8), Some(&Cell::Integer(18 * 450)), "the price is the record's price times the count");
}

#[test]
fn a_joint_is_a_purchase_row_of_its_own() {
    // A joint is not a run on a panel: it names the boards it joins, so the package writes it in its
    // own table with the count its rule derives (`docs/domain/fasteners.md` §6, K13).
    let (mut project, product) = testkit::sample_product_project();
    let catalog = catalog::default_catalogue().expect("the starter package");
    let board = catalog.boards().next().map(|board| board.id).expect("the starter's board");
    let confirmat = ItemId::new(1, 302).expect("the confirmat");
    let size = PanelNominalSize::new(millimetres(700), millimetres(500)).expect("a valid size");
    let shelf =
        project.add_panel(product, "Shelf", size, Some(board), millimetres(18), Placement::IDENTITY).expect("a shelf");
    let side =
        project.add_panel(product, "Side", size, Some(board), millimetres(18), Placement::IDENTITY).expect("a side");
    let span = FastenSpan::Cleared { from: FastenEnd::Start, inset: millimetres(37), clearance: millimetres(32) };
    let joint = project
        .add_connection(model::ConnectionDraft {
            fastener: confirmat,
            joints: vec![
                model::Joint::new(
                    shelf,
                    MachiningAnchor::edge(EdgeRef::Rect { edge: EdgeId::new(1).expect("edge 1") }),
                ),
                model::Joint::new(side, model::MachiningAnchor::face(model::FaceSide::B)),
            ],
            span,
            rule: None,
            plug: model::Plug::Auto,
            patch: false,
        })
        .expect("a joint between the shelf and the side");

    let package = OrderPackage::build(&project, &catalog, golden_options(&project)).expect("the package");
    let joints = package.table("joints").expect("the joints table");
    let row = joints
        .rows()
        .iter()
        .find(|row| matches!(row.first(), Some(Cell::Integer(id)) if *id == joint.get() as i64))
        .expect("the joint is a purchase row");
    assert_eq!(row.get(1), Some(&Cell::Integer(shelf.get() as i64)), "the host panel carries the run");
    assert_eq!(row.get(2), Some(&Cell::Integer(product.get() as i64)), "and the row names its piece");
    assert_eq!(row.get(5), Some(&Cell::Text("50.13".to_owned())), "a fastener is a fastener's class");
    assert_eq!(row.get(6), Some(&Cell::Text(confirmat.to_string())), "the record is the fastener's");
    // The same 700 mm end, 37 mm in and 32 mm kept: the rule lays 18 positions.
    assert_eq!(row.get(7), Some(&Cell::Integer(18)), "the count is the rule's positions over the run");
    assert_eq!(row.get(8), Some(&Cell::Text(String::new())), "the joint uses the record's own rule");
    assert_eq!(row.get(9), Some(&Cell::Text("auto".to_owned())), "and its plug is derived");
    assert_eq!(row.get(10), Some(&Cell::Integer(18 * 450)), "the price is the record's price times the count");
    let panels = row.get(4).and_then(|cell| match cell {
        Cell::Json(value) => value.as_array().cloned(),
        _ => None,
    });
    let panels = panels.expect("the row names the panels it joins");
    assert_eq!(panels.len(), 2, "both boards are named");
    assert!(panels.iter().any(|panel| panel["panel"] == shelf.get()), "the host is one of them");
}

#[test]
fn a_hinge_system_resolves_one_fitting_row_per_part_with_its_price() {
    // O32: a mechanism is a class whose parts a hardware rule names; the order package writes one
    // fitting row per part, in the rule's field order, priced at the part record's piece price.
    let slug = |text: &str| catalog::Slug::new(text).expect("a slug");
    let id = |serial: u32| ItemId::new(7, serial).expect("an item id");
    let price = |minor: u64| {
        catalog::PropertyValue::Money(catalog::Price::typed(
            Money::from_minor(minor),
            Currency::new("RUB", 100).expect("a currency"),
        ))
    };
    let class = "50.02".parse::<ClassCode>().expect("a class");
    let mechanism = catalog::NomenclatureItem::new(
        id(1),
        catalog::KindCode::new(1).expect("a kind"),
        "Cup hinge system",
        slug("cup-hinge-system"),
        std::collections::BTreeMap::from([(
            catalog::PropertyCode::new(2).expect("a code"),
            catalog::PropertyValue::Rule("hinge-system".to_owned()),
        )]),
    )
    .expect("the mechanism")
    .classed_as(class);
    let part = |serial: u32, name: &str, minor: u64| {
        catalog::NomenclatureItem::new(
            id(serial),
            catalog::KindCode::new(1).expect("a kind"),
            name,
            slug(name),
            std::collections::BTreeMap::from([(catalog::PropertyCode::new(1).expect("a code"), price(minor))]),
        )
        .expect("a part")
        .classed_as(class)
    };
    let properties = catalog::PropertyRegistry::new([
        catalog::Property::new(
            catalog::PropertyCode::new(1).expect("a code"),
            slug("price"),
            "Price",
            catalog::PropertyType::Money,
        )
        .expect("price"),
        catalog::Property::new(
            catalog::PropertyCode::new(2).expect("a code"),
            slug("layout-rule"),
            "Layout rule",
            catalog::PropertyType::Rule { family: catalog::RuleFamily::Hardware },
        )
        .expect("layout rule"),
    ])
    .expect("two rows");
    let kind = catalog::Kind::new(
        catalog::KindCode::new(1).expect("a kind"),
        slug("hinge-part"),
        "Hinge part",
        [catalog::PropertyCode::new(1).expect("a code"), catalog::PropertyCode::new(2).expect("a code")],
        [],
        [catalog::Trait::Bought, catalog::Trait::PricePiece],
    )
    .expect("a kind");
    let directory = catalog::Catalogue::new(
        [mechanism, part(2, "cup", 30_000), part(3, "plate", 15_000), part(4, "cap", 500)],
        catalog::Registries {
            kinds: catalog::KindRegistry::new([kind]).expect("one kind"),
            properties,
            ..catalog::Registries::default()
        },
    )
    .expect("a directory");

    let thickness = slug("thickness");
    let overlay = slug("overlay");
    let angle = slug("angle");
    let mounting = slug("mounting");
    let fields = ["cup", "cup-count", "plate", "plate-count", "cap", "cap-count"].map(slug);
    let mut cells = Vec::new();
    for thick in [15_000i64, 16_000, 17_000] {
        for overlay_value in ["inset", "overlay"] {
            for angle_value in [95_000i64, 110_000] {
                let special = thick == 16_000 && overlay_value == "overlay" && angle_value == 110_000;
                let cast = |count: u64| if special { count } else { 1 };
                cells.push(catalog::RuleCell::new(
                    [
                        catalog::AxisKey::point(catalog::AxisValue::Length(units::Length::from_micrometres(thick))),
                        catalog::AxisKey::point(catalog::AxisValue::Slug(slug(overlay_value))),
                        catalog::AxisKey::point(catalog::AxisValue::Number(angle_value)),
                        catalog::AxisKey::point(catalog::AxisValue::Slug(slug("screw"))),
                    ],
                    [
                        (fields[0].clone(), catalog::RuleValue::Item(id(2))),
                        (fields[1].clone(), catalog::RuleValue::Count(cast(2))),
                        (fields[2].clone(), catalog::RuleValue::Item(id(3))),
                        (fields[3].clone(), catalog::RuleValue::Count(cast(1))),
                        (fields[4].clone(), catalog::RuleValue::Item(id(4))),
                        (fields[5].clone(), catalog::RuleValue::Count(cast(2))),
                    ],
                ));
            }
        }
    }
    let table = catalog::RuleTable::new(catalog::RuleTableParts {
        id: slug("hinge-system-table"),
        label: "Hinge system".to_owned(),
        family: catalog::RuleFamily::Hardware,
        rule: slug("hinge-system"),
        owner: catalog::RuleOwner::Item(id(1)),
        axes: vec![
            catalog::RuleAxis::of(
                thickness,
                catalog::AxisType::Length,
                catalog::AxisDomain::Steps { min: 15_000, max: 17_000, step: 1_000 },
            ),
            catalog::RuleAxis::of(
                overlay,
                catalog::AxisType::Slug,
                catalog::AxisDomain::Values(vec![
                    catalog::AxisValue::Slug(slug("inset")),
                    catalog::AxisValue::Slug(slug("overlay")),
                ]),
            ),
            catalog::RuleAxis::of(
                angle,
                catalog::AxisType::Number,
                catalog::AxisDomain::Values(vec![
                    catalog::AxisValue::Number(95_000),
                    catalog::AxisValue::Number(110_000),
                ]),
            ),
            catalog::RuleAxis::of(
                mounting,
                catalog::AxisType::Slug,
                catalog::AxisDomain::Values(vec![catalog::AxisValue::Slug(slug("screw"))]),
            ),
        ],
        fields: vec![
            catalog::RuleField::new(fields[0].clone(), catalog::FieldType::Item, true),
            catalog::RuleField::new(fields[1].clone(), catalog::FieldType::Count, false),
            catalog::RuleField::new(fields[2].clone(), catalog::FieldType::Item, true),
            catalog::RuleField::new(fields[3].clone(), catalog::FieldType::Count, false),
            catalog::RuleField::new(fields[4].clone(), catalog::FieldType::Item, true),
            catalog::RuleField::new(fields[5].clone(), catalog::FieldType::Count, false),
        ],
        cells,
    })
    .expect("a complete table");
    let catalog = directory.with_rules([table]).expect("the rule answers");

    let (mut project, product) = testkit::sample_product_project();
    let node = project
        .add_instance(product, "Cup hinge system", id(1), Placement::IDENTITY, None)
        .expect("the mechanism node");
    project.set_property(node, "thickness", PropertyValue::length(millimetres(16))).expect("a 16 mm carcass");
    project.set_property(node, "overlay", PropertyValue::text("overlay")).expect("an overlay door");
    project
        .set_property(node, "angle", PropertyValue::angle(units::Degrees::from_millidegrees(110_000)))
        .expect("a 110 degree opening");
    project.set_property(node, "mounting", PropertyValue::text("screw")).expect("a screwed cup");

    let package = OrderPackage::build(&project, &catalog, golden_options(&project)).expect("the package");
    let fittings = package.table("fittings").expect("the fittings table");
    let rows: Vec<_> = fittings
        .rows()
        .iter()
        .filter(|row| matches!(row.first(), Some(Cell::Integer(id)) if *id == node.get() as i64))
        .collect();
    assert_eq!(rows.len(), 3, "one row per part of the system");
    let materials: Vec<&Cell> = rows.iter().map(|row| row.get(7).expect("a material")).collect();
    assert_eq!(materials[0], &Cell::Text(id(2).to_string()), "the cup first");
    assert_eq!(materials[1], &Cell::Text(id(3).to_string()), "the plate second");
    assert_eq!(materials[2], &Cell::Text(id(4).to_string()), "the cap third");
    assert_eq!(rows[0].get(4), Some(&Cell::Text("50.02".to_owned())), "each row carries the part class");
    assert_eq!(rows[0].get(6), Some(&Cell::Integer(2)), "the cup count from the rule");
    assert_eq!(rows[1].get(6), Some(&Cell::Integer(1)));
    assert_eq!(rows[2].get(6), Some(&Cell::Integer(2)), "the cap count from the rule");
    assert_eq!(rows[0].get(8), Some(&Cell::Integer(2 * 30_000)), "price is the piece price times count");
    assert_eq!(rows[1].get(8), Some(&Cell::Integer(15_000)));
    assert_eq!(rows[2].get(8), Some(&Cell::Integer(2 * 500)));
}

#[test]
fn the_starter_s_3_mm_hdf_back_sheet_exports_its_stock_and_price() {
    // O52: the default catalogue's 3 mm HDF record is a board a panel can name, so the package
    // embeds its thickness, sheet, stock group and sheet price and prices the part from that row.
    let (mut project, product) = testkit::sample_product_project();
    let catalog = catalog::default_catalogue().expect("the starter package");
    let back_id = ItemId::new(1, 4).expect("the 3 mm HDF record");
    let back = project
        .add_panel(
            product,
            "Back",
            PanelNominalSize::new(millimetres(800), millimetres(2_150)).expect("a valid size"),
            Some(back_id),
            millimetres(3),
            Placement::IDENTITY,
        )
        .expect("a 3 mm back panel");

    let package = OrderPackage::build(&project, &catalog, golden_options(&project)).expect("the package");
    let parts = package.table("parts").expect("the parts table");
    let part = parts
        .rows()
        .iter()
        .find(|row| matches!(row.first(), Some(Cell::Integer(id)) if *id == back.get() as i64))
        .expect("the back is a part");
    assert_eq!(part.get(3), Some(&Cell::Text("1-4".to_owned())), "the part names the 3 mm record");
    assert_eq!(part.get(4), Some(&Cell::Integer(3_000)), "its thickness is the record's 3 mm");
    assert_eq!(part.get(14), Some(&Cell::Text("HDF back sheet 3 mm".to_owned())));

    let materials = package.table("materials").expect("the materials table");
    let material = materials
        .rows()
        .iter()
        .find(|row| row.first() == Some(&Cell::Text("1-4".to_owned())))
        .expect("the 3 mm board is a material the order uses");
    assert_eq!(material.get(1), Some(&Cell::Text("HDF back sheet 3 mm".to_owned())));
    assert_eq!(material.get(2), Some(&Cell::Text("hdf".to_owned())));
    assert_eq!(material.get(3), Some(&Cell::Integer(3_000)));
    assert_eq!(material.get(5), Some(&Cell::Text("raw".to_owned())));
    assert_eq!(material.get(6), Some(&Cell::Integer(2_800_000)));
    assert_eq!(material.get(7), Some(&Cell::Integer(2_070_000)));
    assert_eq!(material.get(8), Some(&Cell::Text("hdf-3".to_owned())));
    assert_eq!(material.get(9), Some(&Cell::Integer(75_000)), "the sheet's stocked price");

    let sheets = package.table("sheets").expect("the sheets table");
    let sheet = sheets
        .rows()
        .iter()
        .find(|row| row.first() == Some(&Cell::Text("1-4".to_owned())))
        .expect("the 3 mm board is a sheet the order cuts from");
    assert_eq!(sheet.get(1), Some(&Cell::Text("hdf-3".to_owned())));
    assert_eq!(sheet.get(6), Some(&Cell::Integer(75_000)));
}

#[test]
fn the_starter_s_fittings_export_their_class_article_and_piece_price() {
    // O52: the cup hinge, ball-bearing runner and handle records each carry a registry class, an
    // article and a piece price, and the fittings table writes all three beside the record.
    let (mut project, product) = testkit::sample_product_project();
    let catalog = catalog::default_catalogue().expect("the starter package");
    let expected = [
        (304, "50.02.01", "Cup hinge 35 overlay", "H-35", 45_000),
        (305, "50.03.02", "Ball-bearing runner 450", "R-450", 120_000),
        (306, "50.04", "Handle 128", "HD-128", 25_000),
    ];
    let mut nodes = Vec::new();
    for (serial, class_text, name, _, _) in expected {
        let item = ItemId::new(1, serial).expect("a fitting record");
        let class = catalog.item(item).and_then(catalog::NomenclatureItem::class).expect("a classed record");
        assert_eq!(class.to_string(), class_text);
        let node = project.add_instance(product, name, item, Placement::IDENTITY, None).expect("a fitting instance");
        project
            .set_property(node, SYSTEM_CLASS, PropertyValue::class(class))
            .expect("the instance carries the record's class");
        nodes.push(node);
    }

    let package = OrderPackage::build(&project, &catalog, golden_options(&project)).expect("the package");
    let fittings = package.table("fittings").expect("the fittings table");
    for (node, (serial, class_text, _, article, price_minor)) in nodes.iter().zip(expected) {
        let row = fittings
            .rows()
            .iter()
            .find(|row| matches!(row.first(), Some(Cell::Integer(id)) if *id == node.get() as i64))
            .unwrap_or_else(|| panic!("the fitting {serial} is a purchase line"));
        assert_eq!(row.get(4), Some(&Cell::Text(class_text.to_owned())), "the row carries the record's class");
        assert_eq!(row.get(5), Some(&Cell::Text(article.to_owned())), "and its article");
        assert_eq!(row.get(6), Some(&Cell::Integer(1)), "one fitting per node");
        assert_eq!(row.get(7), Some(&Cell::Text(format!("1-{serial}"))), "the record is named beside it");
        assert_eq!(row.get(8), Some(&Cell::Integer(price_minor)), "priced by the record's piece price");
    }
}
