//! Derived diagnostics.
//!
//! Problems that a document can keep — a missing material, a non-positive core or machining that
//! no longer fits — are computed from the project and catalogue on demand. They are never stored in
//! the document and never make a scene unreadable. A catalogue record whose render material the
//! workshop's library no longer carries is read the same way (`§7`): the record still resolves and
//! only its picture is gone.

use catalog::Catalogue;
use materials::{Catalog, MaterialId};
use model::{
    ContourSegmentId, CoreViolation, CutoutDepth, EdgeId, Id, ItemId, MachiningId, MaterialRef, PanelGeometryError,
    Project, ProjectError, VertexId,
};
use units::Length;

/// One issue found while resolving a panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PanelDiagnostic {
    /// The panel's material id is absent from the catalogue.
    MissingMaterial {
        /// The missing material id.
        material: ItemId,
    },
    /// Edge banding refers to a material that is absent from the catalogue.
    MissingBandingMaterial {
        /// The edge whose banding is unresolved.
        edge: EdgeId,
        /// The missing material id.
        material: ItemId,
    },
    /// Corner banding refers to a material that is absent from the catalogue.
    MissingCornerBandingMaterial {
        /// The corner whose banding is unresolved.
        corner: VertexId,
        /// The missing material id.
        material: ItemId,
    },
    /// Ring banding refers to a material that is absent from the catalogue.
    MissingRingBandingMaterial {
        /// The ring segment whose banding is unresolved.
        segment: ContourSegmentId,
        /// The missing material id.
        material: ItemId,
    },
    /// The resolved core has a non-positive length or width.
    NonPositiveCore,
    /// The outline or its edge banding does not form a valid contour ring.
    InvalidOutline,
    /// A through cutout does not reach the core, or a blind cutout is not fully inside it.
    MachiningOutsideCore {
        /// The machining record that does not fit.
        machining: MachiningId,
    },
    /// The through cutouts remove the whole core.
    CoreRemoved,
    /// The through cutouts split the remaining core into disconnected pieces.
    CoreDisconnected,
    /// A blind cutout is at least as deep as the resolved panel thickness.
    BlindDepthNotLessThanThickness {
        /// The machining record that is too deep.
        machining: MachiningId,
        /// The requested blind depth.
        depth: Length,
        /// The resolved panel thickness.
        thickness: Length,
    },
    /// A milling's axis runs further inside the outline than its cutter reaches.
    ///
    /// The band the pass takes stops short of the outline, so everything outside it would be cut free
    /// as a ring of its own. The record keeps its numbers and the panel still draws; the cutter is
    /// never moved to cover the gap and the pass is never narrowed to hide it.
    MillingMissesOutline {
        /// The machining record that runs too far in.
        machining: MachiningId,
        /// The offset its axis runs at.
        offset: Length,
        /// The radius its cutter reaches, which the offset exceeds.
        radius: Length,
    },
    /// A milling names a cutter the catalogue no longer carries.
    ///
    /// The record keeps its numbers and the panel still draws; the cut it describes is the one thing
    /// that is lost, and the offset the pass was to run at is what the person has to replace.
    MissingCutter {
        /// The machining record whose cutter is gone.
        machining: MachiningId,
        /// The catalogue record it names.
        cutter: ItemId,
        /// The offset the pass was to run at, kept so the report says what was lost.
        offset: Length,
    },
    /// An end profile cannot be built into the panel body.
    ///
    /// The record keeps its numbers and the panel is not silently dropped: the card's Diagnostics
    /// family names the target until the profile is corrected or cleared (X176).
    ProfileNotBuildable {
        /// The profile target that refused to build.
        target: model::ProfileTarget,
    },
}

/// Resolves the issues of one panel against a catalogue.
///
/// A missing panel has no issues to report and yields an empty list. The function is read-only and
/// can run on every rebuild.
pub fn diagnose_panel(project: &Project, catalog: &Catalogue, panel_id: Id) -> Vec<PanelDiagnostic> {
    let Some(panel) = project.panel(panel_id) else {
        return Vec::new();
    };

    let mut diagnostics = Vec::new();
    // A panel with no material is a board authored by its thickness, which is a legal panel and not
    // an issue (D8). Only a record the catalogue lost is a diagnostic.
    if let Some(material_id) = panel.material()
        && catalog.board(material_id).is_none()
    {
        diagnostics.push(PanelDiagnostic::MissingMaterial { material: material_id });
    }

    for band in panel.edge_banding() {
        if catalog.banding(band.material()).is_none() {
            diagnostics.push(PanelDiagnostic::MissingBandingMaterial { edge: band.edge(), material: band.material() });
        }
    }
    for band in panel.corner_banding() {
        if catalog.banding(band.material()).is_none() {
            diagnostics.push(PanelDiagnostic::MissingCornerBandingMaterial {
                corner: band.corner(),
                material: band.material(),
            });
        }
    }
    for band in panel.ring_banding() {
        if catalog.banding(band.material()).is_none() {
            diagnostics.push(PanelDiagnostic::MissingRingBandingMaterial {
                segment: band.segment(),
                material: band.material(),
            });
        }
    }

    let geometry = match crate::resolve::panel_geometry(project, catalog, panel_id) {
        Ok(geometry) => geometry,
        Err(ProjectError::PanelGeometry(PanelGeometryError::NonPositive { .. })) => {
            diagnostics.push(PanelDiagnostic::NonPositiveCore);
            return diagnostics;
        }
        Err(ProjectError::PanelGeometry(PanelGeometryError::Contour)) => {
            diagnostics.push(PanelDiagnostic::InvalidOutline);
            return diagnostics;
        }
        Err(_) => return diagnostics,
    };

    if !panel.edge_profiles().is_empty()
        && let Err(error) = param::validate_profile_body(panel, &geometry)
    {
        let target = match error {
            param::ParamError::ProfileRadiusTooLarge { target, .. }
            | param::ParamError::ProfileNotBuildable { target }
            | param::ParamError::ProfileTargetUnsupported { target } => target,
            _ => panel.edge_profiles().first().map_or(model::ProfileTarget::WholeContour, |profile| profile.target()),
        };
        diagnostics.push(PanelDiagnostic::ProfileNotBuildable { target });
    }

    for machining in panel.machining() {
        // A milling is the one operation whose tool the document stores, because the cutter's radius
        // *is* the radius the cut comes back with. A tool that left the park is a diagnostic that
        // names it and keeps the record's own numbers (`docs/domain/technology.md` §4).
        if let Some(milling) = machining.milling() {
            match catalog.tool(milling.cutter()).and_then(|tool| tool.radius()) {
                None => diagnostics.push(PanelDiagnostic::MissingCutter {
                    machining: machining.id(),
                    cutter: milling.cutter(),
                    offset: milling.offset(),
                }),
                Some(radius) if milling.offset() > radius => {
                    diagnostics.push(PanelDiagnostic::MillingMissesOutline {
                        machining: machining.id(),
                        offset: milling.offset(),
                        radius,
                    });
                }
                Some(_) => {}
            }
        }
        let Some(cutout) = machining.cutout() else {
            continue;
        };
        // Every outline is traced exactly against the core: a through cut may open a notch at the
        // edge, while a blind cut may touch the edge but not cross it. A shape whose exact region
        // cannot be built is reported as outside rather than skipped silently.
        let Ok(region) = cutout.shape().region() else {
            diagnostics.push(PanelDiagnostic::MachiningOutsideCore { machining: machining.id() });
            continue;
        };
        let outside = match cutout.depth() {
            CutoutDepth::Through => !geometry.cutout_reaches_core(&region).unwrap_or(false),
            CutoutDepth::Blind { .. } => !geometry.cutout_fits_core(&region).unwrap_or(false),
        };
        if outside {
            diagnostics.push(PanelDiagnostic::MachiningOutsideCore { machining: machining.id() });
        }
        if let CutoutDepth::Blind { depth } = cutout.depth()
            && depth >= geometry.thickness()
        {
            diagnostics.push(PanelDiagnostic::BlindDepthNotLessThanThickness {
                machining: machining.id(),
                depth,
                thickness: geometry.thickness(),
            });
        }
    }
    if let Ok(violation) = panel.core_violation(&geometry) {
        match violation {
            Some(CoreViolation::Removed) => diagnostics.push(PanelDiagnostic::CoreRemoved),
            Some(CoreViolation::Split) => diagnostics.push(PanelDiagnostic::CoreDisconnected),
            None => {}
        }
    }

    diagnostics
}

/// Which half of a record's render appearance a missing material was named as (O18).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MaterialRole {
    /// The material the surface is made of.
    Base,
    /// The finish laid over the base.
    Finish,
}

/// One catalogue record whose render material the workshop's library does not carry.
///
/// The record is not broken: it keeps its id, its kind, its numbers and every query that answers
/// it, exactly as a panel whose catalogue material is absent keeps working from its fallback
/// (`§9.3`). Only the picture its surfaces would wear is gone, so this is reported beside the
/// record and never as a load refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordMaterialGap {
    /// The record that names the material.
    pub record: ItemId,
    /// Which role of the appearance the missing number answers to.
    pub role: MaterialRole,
    /// The number it names.
    pub material: MaterialRef,
}

/// Every record whose render appearance `library` does not carry, in catalogue id order.
///
/// The directory and the library are two values with one reader (`§7`, ADR 0244): the catalogue
/// never sees the library, so the comparison happens here, in the one place that holds both. A
/// record that names no material is complete and is not reported; a finish named without a base
/// cannot reach this point because the appearance refuses it at load (O18).
pub fn record_material_gaps(directory: &Catalogue, library: &Catalog) -> Vec<RecordMaterialGap> {
    let mut gaps = Vec::new();
    for item in directory.items() {
        let Some(appearance) = item.appearance() else { continue };
        let base = appearance.base();
        if MaterialId::new(base.get()).is_none_or(|wanted| library.get(wanted).is_none()) {
            gaps.push(RecordMaterialGap { record: item.id(), role: MaterialRole::Base, material: base });
        }
        if let Some(finish) = appearance.finish()
            && MaterialId::new(finish.get()).is_none_or(|wanted| library.get(wanted).is_none())
        {
            gaps.push(RecordMaterialGap { record: item.id(), role: MaterialRole::Finish, material: finish });
        }
    }
    gaps
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    use model::{
        Contour, CornerBanding, CornerFeature, CornerFeatureKind, CutoutShape, EdgeBanding, EdgeId, FaceSide, ItemId,
        MachiningAnchor, MachiningId, MachiningParams, Milling, Placement, Project, RectCorner, RingBanding,
    };
    use testkit::{
        sample_blind_depth, sample_catalog, sample_material_id, sample_panel_thickness, sample_project,
        sample_thin_panel_thickness,
    };

    fn panel_id() -> Id {
        Id::new(2).expect("id")
    }

    /// A 700 x 500 x 18 mm panel with one milling record naming `cutter` at a 3 mm offset.
    fn panel_with_milling(cutter: ItemId) -> (Project, MachiningId) {
        let mut project = sample_project();
        let milling = Milling::new(cutter, Length::from_millimetres(3).expect("offset"));
        let id = project
            .add_machining(panel_id(), MachiningAnchor::face(FaceSide::A), MachiningParams::Milling(milling))
            .expect("a milling on face A");
        (project, id)
    }

    /// A catalogue that carries one 6 mm router bit, so the plane it was built from is a park.
    fn park() -> Catalogue {
        let millimetres = |value: i64| Length::from_micrometres(value * 1_000);
        catalog::Starter::new()
            .router(202, "6 mm straight bit", millimetres(6), millimetres(18))
            .currency(catalog::Currency::new("RUB", 100).ok())
            .catalogue()
            .expect("a park")
    }

    #[test]
    fn a_milling_that_runs_deeper_than_its_cutter_reaches_is_a_diagnostic() {
        let cutter = ItemId::new(1, 202).expect("cutter id");
        let (project, machining) = panel_with_milling(cutter);
        // The park carries a 6 mm bit, so a 3 mm offset sits exactly on its radius — the pass reaches
        // the outline — and 4 mm runs past it.
        assert!(
            diagnose_panel(&project, &park(), panel_id()).is_empty(),
            "the pass reaches the outline and a board by thickness is no issue"
        );

        let mut project = project;
        project
            .update_machining(
                panel_id(),
                machining,
                MachiningAnchor::face(FaceSide::A),
                MachiningParams::Milling(Milling::new(cutter, Length::from_millimetres(4).expect("offset"))),
            )
            .expect("a milling at 4 mm");
        let diagnostics = diagnose_panel(&project, &park(), panel_id());
        assert!(
            diagnostics.contains(&PanelDiagnostic::MillingMissesOutline {
                machining,
                offset: Length::from_millimetres(4).expect("offset"),
                radius: Length::from_millimetres(3).expect("radius"),
            }),
            "a pass the cutter cannot reach is named: {diagnostics:?}"
        );
    }

    #[test]
    fn a_milling_whose_cutter_left_the_park_names_the_tool_and_keeps_its_numbers() {
        let cutter = ItemId::new(1, 202).expect("cutter id");
        let (project, machining) = panel_with_milling(cutter);
        let absent = diagnose_panel(&project, &sample_catalog(), panel_id());
        assert!(
            absent.contains(&PanelDiagnostic::MissingCutter {
                machining,
                cutter,
                offset: Length::from_millimetres(3).expect("offset"),
            }),
            "a catalogue with no tools answers that the cutter is gone: {absent:?}"
        );

        let carried = diagnose_panel(&project, &park(), panel_id());
        assert!(carried.is_empty(), "a park that carries the bit reports nothing about the cutter: {carried:?}");
    }

    #[test]
    fn missing_materials_are_diagnostics() {
        let mut project = sample_project();
        let missing = ItemId::new(1, 999).expect("material id");
        let band = EdgeBanding::new(
            EdgeId::new(1).expect("edge"),
            missing,
            false,
            Length::from_micrometres(2_000),
            Length::from_micrometres(22_000),
        )
        .expect("band");
        project.set_edge_banding(panel_id(), band).expect("banding");

        let diagnostics = diagnose_panel(&project, &sample_catalog(), panel_id());
        assert!(
            !diagnostics.contains(&PanelDiagnostic::MissingMaterial { material: sample_material_id() }),
            "a panel with no material is authored by thickness, not broken: {diagnostics:?}"
        );
        assert!(diagnostics.contains(&PanelDiagnostic::MissingBandingMaterial {
            edge: EdgeId::new(1).expect("edge"),
            material: missing,
        }));
    }

    #[test]
    fn missing_corner_banding_material_is_a_diagnostic() {
        let mut project = sample_project();
        let corner = RectCorner::BottomRight.id();
        project
            .set_corner_feature(
                panel_id(),
                CornerFeature::new(
                    corner,
                    CornerFeatureKind::Chamfer {
                        incoming: Length::from_millimetres(12).expect("incoming"),
                        outgoing: Length::from_millimetres(8).expect("outgoing"),
                    },
                )
                .expect("chamfer"),
            )
            .expect("set chamfer");
        let missing = ItemId::new(1, 999).expect("material id");
        project
            .set_corner_banding(
                panel_id(),
                CornerBanding::new(
                    corner,
                    missing,
                    false,
                    Length::from_micrometres(2_000),
                    Length::from_micrometres(22_000),
                )
                .expect("corner band"),
            )
            .expect("set corner banding");
        let diagnostics = diagnose_panel(&project, &sample_catalog(), panel_id());
        assert!(diagnostics.contains(&PanelDiagnostic::MissingCornerBandingMaterial { corner, material: missing }));
    }

    #[test]
    fn missing_ring_banding_material_is_a_diagnostic() {
        let mut project = sample_project();
        let length = Length::from_millimetres(700).expect("length");
        let width = Length::from_millimetres(500).expect("width");
        let ring = Contour::from_polygon(vec![
            [Length::ZERO, Length::ZERO],
            [length, Length::ZERO],
            [length, width],
            [Length::ZERO, width],
        ])
        .expect("ring");
        let panel = project
            .add_panel_contour(
                project.root().id(),
                "Contour",
                &ring,
                None,
                Length::from_millimetres(18).expect("thickness"),
                Placement::IDENTITY,
            )
            .expect("contour panel");
        let segment = project
            .panel(panel)
            .expect("panel")
            .outline_contour()
            .expect("ring")
            .entries()
            .first()
            .expect("segment")
            .id();
        let missing = ItemId::new(1, 999).expect("material id");
        let band = RingBanding::new(
            segment,
            missing,
            false,
            Length::from_micrometres(2_000),
            Length::from_micrometres(22_000),
        )
        .expect("band");
        project.set_ring_banding(panel, band).expect("ring banding");

        let diagnostics = diagnose_panel(&project, &sample_catalog(), panel);
        assert!(diagnostics.contains(&PanelDiagnostic::MissingRingBandingMaterial { segment, material: missing }));
    }

    #[test]
    fn material_selection_clears_the_missing_material_diagnostic() {
        let mut project = sample_project();
        let diagnostics = diagnose_panel(&project, &sample_catalog(), panel_id());
        assert!(diagnostics.is_empty(), "a panel with no material is authored by thickness: {diagnostics:?}");

        project.set_panel_material(panel_id(), sample_material_id(), sample_panel_thickness()).expect("material");
        let diagnostics = diagnose_panel(&project, &sample_catalog(), panel_id());
        assert!(diagnostics.is_empty(), "the record resolves: {diagnostics:?}");

        // And the other way round: a record the catalogue lost is still the issue it was, while a
        // board authored by thickness is not (D8).
        project
            .set_panel_material(panel_id(), ItemId::new(1, 999).expect("missing"), sample_panel_thickness())
            .expect("a missing record is stored");
        let diagnostics = diagnose_panel(&project, &sample_catalog(), panel_id());
        assert!(
            diagnostics.contains(&PanelDiagnostic::MissingMaterial { material: ItemId::new(1, 999).expect("missing") }),
            "a lost record is named: {diagnostics:?}"
        );
        project.set_panel_thickness(panel_id(), sample_panel_thickness(), None).expect("a board by thickness");
        assert!(diagnose_panel(&project, &sample_catalog(), panel_id()).is_empty());
    }

    #[test]
    fn a_shallow_material_marks_a_blind_cutout() {
        let mut project = sample_project();
        project
            .add_cutout(
                panel_id(),
                CutoutShape::Rectangle(testkit::sample_cutout_rect()),
                CutoutDepth::Blind { depth: sample_blind_depth() },
                FaceSide::A,
            )
            .expect("blind cutout");
        project.set_panel_material(panel_id(), sample_material_id(), sample_thin_panel_thickness()).expect("material");
        let catalog = testkit::sample_catalog_with_thickness(sample_thin_panel_thickness());
        let diagnostics = diagnose_panel(&project, &catalog, panel_id());
        assert!(diagnostics.iter().any(|diagnostic| matches!(
            diagnostic,
            PanelDiagnostic::BlindDepthNotLessThanThickness { depth, thickness, .. }
                if *depth == sample_blind_depth() && *thickness == sample_thin_panel_thickness()
        )));
    }

    /// A stored document built from a test's own JSON, at the schema this build writes.
    ///
    /// A fixture that named a number would be a second place the schema is written, and a bump
    /// would edit a test that has nothing to do with the change (ADR 0096).
    fn project_of(mut value: serde_json::Value) -> Project {
        value["schema_version"] = serde_json::json!(Project::CURRENT_SCHEMA_VERSION);
        serde_json::from_value(value).expect("project loads")
    }

    #[test]
    fn a_broken_banding_is_a_diagnostic_not_a_load_error() {
        let broken = r#"{
            "schema_version": 0,
            "revision": 0,
            "next_id": 20,
            "root": {
                "id": 1,
                "name": "Root",
                "placement": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
                "children": [{"panel": {
                    "kind": "shelf",
                    "id": 2,
                    "name": "Broken",
                    "nominal_size": {"length": 700000, "width": 500000},
                    "trims": {"bottom": 0, "right": 0, "top": 0, "left": 0},
                    "last_known_thickness": 18000,
                    "placement": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
                    "machining": [],
                    "edge_banding": [{
                        "edge": 1,
                        "material": "1-999",
                        "included_in_size": true,
                        "last_known_thickness": 500000,
                        "last_known_width": 22000
                    }]
                }}]
            }
        }"#;
        let project = project_of(serde_json::from_str(broken).expect("the fixture is JSON"));
        assert!(project.validate().is_ok());
        let diagnostics = diagnose_panel(&project, &sample_catalog(), panel_id());
        assert!(diagnostics.contains(&PanelDiagnostic::InvalidOutline));
    }

    #[test]
    fn machining_outside_the_core_is_a_diagnostic() {
        let broken = r#"{
            "schema_version": 0,
            "revision": 0,
            "next_id": 20,
            "root": {
                "id": 1,
                "name": "Root",
                "placement": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
                "children": [{"panel": {
                    "kind": "shelf",
                    "id": 2,
                    "name": "Panel",
                    "nominal_size": {"length": 700000, "width": 500000},
                    "trims": {"bottom": 0, "right": 0, "top": 0, "left": 0},
                    "last_known_thickness": 18000,
                    "placement": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
                    "machining": [{
                        "id": 3,
                        "anchor": {"kind": "face", "side": "A"},
                        "params": {
                            "kind": "cutout",
                            "shape": {"rectangle": {"x": 900000, "y": 10000, "width": 100000, "height": 50000}},
                            "depth": "through"
                        }
                    }],
                    "edge_banding": []
                }}]
            }
        }"#;
        let project = project_of(serde_json::from_str(broken).expect("the fixture is JSON"));
        assert!(project.validate().is_ok());
        let diagnostics = diagnose_panel(&project, &sample_catalog(), panel_id());
        assert!(
            diagnostics.contains(&PanelDiagnostic::MachiningOutsideCore {
                machining: MachiningId::new(3).expect("cutout id")
            })
        );
    }

    fn project_with_through_cutout(x: i64, y: i64, width: i64, height: i64) -> Project {
        let value = serde_json::json!({
            "schema_version": Project::CURRENT_SCHEMA_VERSION,
            "revision": 0,
            "next_id": 20,
            "root": {
                "id": 1,
                "name": "Root",
                "placement": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
                "children": [{"panel": {
                    "kind": "shelf",
                    "id": 2,
                    "name": "Panel",
                    "nominal_size": {"length": 700000, "width": 500000},
                    "trims": {"bottom": 0, "right": 0, "top": 0, "left": 0},
                    "last_known_thickness": 18000,
                    "placement": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
                    "machining": [{
                        "id": 3,
                        "anchor": {"kind": "face", "side": "A"},
                        "params": {
                            "kind": "cutout",
                            "shape": {"rectangle": {"x": x, "y": y, "width": width, "height": height}},
                            "depth": "through"
                        }
                    }],
                    "edge_banding": []
                }}]
            }
        });
        serde_json::from_value(value).expect("project loads")
    }

    /// The current ring form of a closed polygon, with one segment per edge and its ids.
    fn ring(points: &[[i64; 2]]) -> serde_json::Value {
        let count = points.len();
        let segments = (0..count)
            .map(|index| {
                let start = points.get(index).copied().unwrap_or([0, 0]);
                let end = points.get((index + 1) % count).copied().unwrap_or([0, 0]);
                serde_json::json!({"kind": "line", "id": index + 1, "start": start, "end": end})
            })
            .collect::<Vec<_>>();
        serde_json::json!({"segments": segments, "next_segment_id": count + 1})
    }

    fn project_with_contour_cutout(points: &[[i64; 2]], depth: serde_json::Value) -> Project {
        let value = serde_json::json!({
            "schema_version": Project::CURRENT_SCHEMA_VERSION,
            "revision": 0,
            "next_id": 20,
            "root": {
                "id": 1,
                "name": "Root",
                "placement": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
                "children": [{"panel": {
                    "kind": "shelf",
                    "id": 2,
                    "name": "Panel",
                    "nominal_size": {"length": 700000, "width": 500000},
                    "trims": {"bottom": 0, "right": 0, "top": 0, "left": 0},
                    "last_known_thickness": 18000,
                    "placement": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
                    "machining": [{
                        "id": 3,
                        "anchor": {"kind": "face", "side": "A"},
                        "params": {
                            "kind": "cutout",
                            "shape": {"contour": ring(points)},
                            "depth": depth
                        }
                    }],
                    "edge_banding": []
                }}]
            }
        });
        serde_json::from_value(value).expect("project loads")
    }

    #[test]
    fn a_through_contour_cutout_that_misses_the_core_is_a_diagnostic() {
        let machining = MachiningId::new(3).expect("id");
        let outside = [[-200_000, 100_000], [-100_000, 100_000], [-100_000, 200_000], [-200_000, 200_000]];

        let project = project_with_contour_cutout(&outside, serde_json::json!("through"));
        let diagnostics = diagnose_panel(&project, &sample_catalog(), panel_id());
        assert!(diagnostics.contains(&PanelDiagnostic::MachiningOutsideCore { machining }));

        // A through ring at the edge opens a notch and is legal; so is a blind ring there.
        let at_the_edge = [[0, 100_000], [100_000, 100_000], [100_000, 200_000], [0, 200_000]];
        let project = project_with_contour_cutout(&at_the_edge, serde_json::json!("through"));
        let diagnostics = diagnose_panel(&project, &sample_catalog(), panel_id());
        assert!(!diagnostics.contains(&PanelDiagnostic::MachiningOutsideCore { machining }));

        // A blind ring may open at the edge, because it removes no through material.
        let project = project_with_contour_cutout(&at_the_edge, serde_json::json!({"blind": {"depth": 8_000}}));
        let diagnostics = diagnose_panel(&project, &sample_catalog(), panel_id());
        assert!(!diagnostics.contains(&PanelDiagnostic::MachiningOutsideCore { machining }));

        // A blind ring may touch the edge but not cross it.
        let crossing = [[-10_000, 100_000], [100_000, 100_000], [100_000, 200_000], [-10_000, 200_000]];
        let project = project_with_contour_cutout(&crossing, serde_json::json!({"blind": {"depth": 8_000}}));
        let diagnostics = diagnose_panel(&project, &sample_catalog(), panel_id());
        assert!(diagnostics.contains(&PanelDiagnostic::MachiningOutsideCore { machining }));

        let inside = [[100_000, 100_000], [200_000, 100_000], [200_000, 150_000], [100_000, 150_000]];
        let project = project_with_contour_cutout(&inside, serde_json::json!("through"));
        let diagnostics = diagnose_panel(&project, &sample_catalog(), panel_id());
        assert!(!diagnostics.contains(&PanelDiagnostic::MachiningOutsideCore { machining }));
    }

    #[test]
    fn a_boundary_notch_is_not_an_outside_cutout() {
        let project = project_with_through_cutout(650_000, 10_000, 100_000, 50_000);
        let diagnostics = diagnose_panel(&project, &sample_catalog(), panel_id());
        assert!(
            !diagnostics
                .contains(&PanelDiagnostic::MachiningOutsideCore { machining: MachiningId::new(3).expect("id") })
        );
        assert!(!diagnostics.contains(&PanelDiagnostic::CoreDisconnected));
        assert!(!diagnostics.contains(&PanelDiagnostic::CoreRemoved));
    }

    #[test]
    fn split_and_removed_cores_are_diagnostics() {
        let split = project_with_through_cutout(0, 200_000, 700_000, 50_000);
        let diagnostics = diagnose_panel(&split, &sample_catalog(), panel_id());
        assert!(diagnostics.contains(&PanelDiagnostic::CoreDisconnected));

        let removed = project_with_through_cutout(0, 0, 700_000, 500_000);
        let diagnostics = diagnose_panel(&removed, &sample_catalog(), panel_id());
        assert!(diagnostics.contains(&PanelDiagnostic::CoreRemoved));
    }

    #[test]
    fn missing_panels_have_no_diagnostics() {
        let project = sample_project();
        assert!(diagnose_panel(&project, &sample_catalog(), Id::new(999).expect("id")).is_empty());
    }

    /// A one-record catalogue: a sheet that names `material` when it names one.
    fn record_catalog(material: Option<MaterialRef>) -> Catalogue {
        let kind = catalog::Kind::new(
            catalog::KindCode::new(1).expect("a kind code"),
            catalog::Slug::new("sheet-material").expect("a slug"),
            "Sheet material",
            [],
            [],
            [catalog::Trait::Sheet],
        )
        .expect("a kind");
        let record = catalog::NomenclatureItem::new(
            ItemId::new(1, 1).expect("a record id"),
            kind.code(),
            "Oak board",
            catalog::Slug::new("oak").expect("a slug"),
            std::collections::BTreeMap::new(),
        )
        .expect("a record");
        let record = match material {
            Some(material) => record.with_render_material(material),
            None => record,
        };
        Catalogue::new(
            [record],
            catalog::Registries {
                kinds: catalog::KindRegistry::new([kind]).expect("one kind"),
                ..catalog::Registries::default()
            },
        )
        .expect("a directory")
    }

    #[test]
    fn a_profile_that_cannot_be_built_is_reported_beside_the_panel() {
        let mut project = sample_project();
        let rect = model::PanelRect::new(
            Length::from_millimetres(20).expect("x"),
            Length::from_millimetres(15).expect("y"),
            Length::from_millimetres(30).expect("width"),
            Length::from_millimetres(10).expect("height"),
        )
        .expect("rect");
        let machining = project
            .add_cutout(panel_id(), CutoutShape::Rectangle(rect), CutoutDepth::Through, FaceSide::A)
            .expect("cutout");
        let target = model::ProfileTarget::Cutout { machining };
        let profile = model::EdgeProfile::postform(
            target,
            Length::from_millimetres(3).expect("3 mm"),
            Length::ZERO,
            model::ThicknessShift::ZERO,
        )
        .expect("profile");
        project.set_panel_profile(panel_id(), profile).expect("the record stores");
        let diagnostics = diagnose_panel(&project, &sample_catalog(), panel_id());
        assert!(
            diagnostics.contains(&PanelDiagnostic::ProfileNotBuildable { target }),
            "a saved profile that refuses to build is named instead of losing the panel: {diagnostics:?}"
        );
    }

    /// A library holding the materials `ids` name, each a plain base.
    fn library_of(ids: &[u32]) -> Catalog {
        let records = ids.iter().filter_map(|id| {
            let id = MaterialId::new(*id)?;
            let base = materials::Base::new([0.5, 0.4, 0.3], None, 0.4, 0.0, 1.5, 0.0, [0.0; 3]).ok()?;
            materials::Material::of_base(id, format!("Material {id}"), base).ok()
        });
        Catalog::from(materials::Library::new(records).expect("a library"))
    }

    #[test]
    fn a_missing_finish_is_a_gap_naming_its_role_and_the_record_still_resolves() {
        let base = MaterialRef::new(4).expect("a material");
        let finish = MaterialRef::new(9).expect("a material");
        let library = library_of(&[4]);
        let kind = catalog::Kind::new(
            catalog::KindCode::new(1).expect("a kind code"),
            catalog::Slug::new("sheet-material").expect("a slug"),
            "Sheet material",
            [],
            [],
            [catalog::Trait::Sheet],
        )
        .expect("a kind");
        let record = catalog::NomenclatureItem::new(
            ItemId::new(1, 1).expect("a record id"),
            kind.code(),
            "Oak board",
            catalog::Slug::new("oak").expect("a slug"),
            std::collections::BTreeMap::new(),
        )
        .expect("a record")
        .with_appearance(model::Appearance::new(base, Some(finish)));
        let directory = Catalogue::new(
            [record],
            catalog::Registries {
                kinds: catalog::KindRegistry::new([kind]).expect("one kind"),
                ..catalog::Registries::default()
            },
        )
        .expect("a directory");
        let gaps = record_material_gaps(&directory, &library);
        assert_eq!(
            gaps,
            vec![RecordMaterialGap {
                record: ItemId::new(1, 1).expect("a record id"),
                role: MaterialRole::Finish,
                material: finish,
            }],
            "the base resolves and only the missing finish is reported, by its role"
        );
    }

    #[test]
    fn a_record_whose_material_is_gone_is_a_gap_and_the_record_still_resolves() {
        let gone = MaterialRef::new(9).expect("a material");
        let kept = MaterialRef::new(4).expect("a material");
        let library = library_of(&[4]);

        let gaps = record_material_gaps(&record_catalog(Some(gone)), &library);
        assert_eq!(
            gaps,
            vec![RecordMaterialGap {
                record: ItemId::new(1, 1).expect("a record id"),
                role: MaterialRole::Base,
                material: gone,
            }]
        );
        let directory = record_catalog(Some(gone));
        assert!(directory.item(ItemId::new(1, 1).expect("a record id")).is_some(), "the record still resolves");
        assert_eq!(directory.items().count(), 1, "and stays the one record the package carries");

        assert!(record_material_gaps(&record_catalog(Some(kept)), &library).is_empty(), "the library carries it");
        assert!(
            record_material_gaps(&record_catalog(None), &library).is_empty(),
            "a record that names none is complete"
        );
    }
}
