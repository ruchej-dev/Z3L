//! The machining pipeline: a panel's operations compile to effects on one plan.
//!
//! A [`Machining`] record says what an operation is; it never says what it does to the body. The
//! compiler reads the record's [`MachiningDescriptor`](model::MachiningDescriptor) and
//! turns it into [`OpEffect`]s: a region removed before extrusion, a tool body subtracted or added
//! after it, or an attachment that leaves the solid alone. [`PanelPlan`] folds those effects in list
//! order and builds the one [`SolidPlan`] the kernel evaluates.
//!
//! The descriptor table lives in the document, because the card reads it and `ui` cannot depend on
//! this crate. The compiler is the only place that turns a kind into geometry, so the panel builder
//! never matches on a kind.

use geom::{Frame, Region, subtract_regions};
use kernel::BooleanOp;
use model::{EdgeRef, Machining, MachiningParams, MachiningStage, Panel, PanelGeometry};
use units::Length;

use crate::profile;
use crate::solid::{PlanBuilder, PlanStep, SolidPlan};
use crate::{CutterRadius, ParamError, build_cutout_tool, build_groove_tool, build_milling_cut};

/// One effect an operation has on the panel body.
///
/// Effects are derived, never stored: the document keeps the parameters and the compiler rebuilds
/// them. A shape effect changes the planar core, a post effect combines a tool body with the solid,
/// and an attachment names an edge whose part is built by the banding path.
#[derive(Clone, Debug, PartialEq)]
pub enum OpEffect {
    /// Removes a region from the planar core before the body is extruded.
    CutRegion(Region),
    /// Subtracts the tool body from the body built so far.
    Subtract(SolidPlan),
    /// Adds the tool body to the body built so far.
    Add(SolidPlan),
    /// Attaches a body along one outline edge; the panel solid does not change.
    Attachment(EdgeRef),
}

/// The compiled effects of one machining record.
#[derive(Clone, Debug, PartialEq)]
pub struct CompiledMachining {
    stage: MachiningStage,
    effects: Vec<OpEffect>,
}

impl CompiledMachining {
    fn new(stage: MachiningStage, effects: Vec<OpEffect>) -> Self {
        Self { stage, effects }
    }

    /// The stage the effects apply in, read from the kind's descriptor.
    pub const fn stage(&self) -> MachiningStage {
        self.stage
    }

    /// The effects, in the order the operation produces them.
    pub fn effects(&self) -> &[OpEffect] {
        &self.effects
    }
}

/// Compiles machining records into effects on one panel body.
///
/// The compiler is the one place a parameter kind becomes geometry. It reads the descriptor's
/// capabilities first, so a record whose anchor the kind does not accept is refused before any
/// tool is built.
pub struct CompileMachining<'a> {
    panel: &'a Panel,
    geometry: &'a PanelGeometry,
    cutter: CutterRadius<'a>,
}

impl<'a> CompileMachining<'a> {
    /// Compiles against one panel, its resolved geometry and the cutters the directory carries.
    pub const fn new(panel: &'a Panel, geometry: &'a PanelGeometry, cutter: CutterRadius<'a>) -> Self {
        Self { panel, geometry, cutter }
    }

    /// The staged effects of one record.
    pub fn compile(&self, machining: &Machining) -> Result<CompiledMachining, ParamError> {
        let descriptor = machining.params().descriptor();
        if !descriptor.capabilities().accepts_anchor(machining.anchor()) {
            return Err(ParamError::MachiningAnchorUnsupported { machining: machining.id() });
        }
        let effects = match machining.params() {
            MachiningParams::Cutout(cutout) => {
                let entry = machining
                    .anchor()
                    .as_face()
                    .ok_or(ParamError::MachiningAnchorUnsupported { machining: machining.id() })?;
                vec![OpEffect::Subtract(build_cutout_tool(self.geometry, cutout, entry)?)]
            }
            MachiningParams::Groove(groove) => {
                let edge = machining
                    .anchor()
                    .as_edge()
                    .ok_or(ParamError::MachiningAnchorUnsupported { machining: machining.id() })?;
                vec![OpEffect::Subtract(build_groove_tool(self.panel, self.geometry, groove, edge)?)]
            }
            MachiningParams::Milling(milling) => {
                machining
                    .anchor()
                    .as_face()
                    .ok_or(ParamError::MachiningAnchorUnsupported { machining: machining.id() })?;
                // A cutter the directory no longer carries leaves the record out of the body: the
                // panel's diagnostic names it, and the numbers stay in the document (technology §4).
                // The same silence answers a pass whose axis runs further inside the outline than its
                // own radius: cutting it would free the band outside it, so the diagnostic says so.
                match (self.cutter)(milling.cutter()) {
                    Some(radius) => build_milling_cut(self.geometry, milling, radius)?
                        .map(|band| vec![OpEffect::CutRegion(band)])
                        .unwrap_or_default(),
                    None => Vec::new(),
                }
            }
            // A fastener row removes nothing: the fasteners are placed on the panel and their bores
            // come from each fastener's own part document (ADR 0150). The record is kept in the
            // panel's list so the card edits it and the order package counts it.
            MachiningParams::Fasten(_) => Vec::new(),
        };
        Ok(CompiledMachining::new(descriptor.stage(), effects))
    }
}

/// The panel body as it is folded from its machining effects.
///
/// The plan keeps the core region, the post-extrusion steps and the attachments apart, so a shape
/// effect can arrive after a post effect in list order and still be applied before the extrusion.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelPlan {
    core: Region,
    thickness: Length,
    steps: Vec<PlanStep>,
    attachments: Vec<EdgeRef>,
    /// A rectangular body with its end roundovers built as an analytic mesh, so the arc is smooth
    /// and adjacent profiles resolve without the kernel's overlapping-prism refusal (X159).
    profile_mesh: Option<kernel::MeshBody>,
}

impl PanelPlan {
    /// A plan with the resolved core and no operation applied.
    pub fn new(geometry: &PanelGeometry) -> Self {
        Self {
            core: geometry.core_region().clone(),
            thickness: geometry.thickness(),
            steps: Vec::new(),
            attachments: Vec::new(),
            profile_mesh: None,
        }
    }

    /// Folds one panel's machining records, in their list order, then its end bevels.
    ///
    /// A bevel is a property of the panel body, not a machining record, but it is cut the same way:
    /// one difference step with a wedge tool after the core extrusion, so the analytic rectangle
    /// path, the core region, the cutouts and the other edges' attachments are untouched.
    pub fn of_panel(panel: &Panel, geometry: &PanelGeometry, cutter: CutterRadius<'_>) -> Result<Self, ParamError> {
        let compiler = CompileMachining::new(panel, geometry, cutter);
        let mut plan = Self::new(geometry);
        for machining in panel.machining() {
            plan.fold(compiler.compile(machining)?)?;
        }
        for bevel in panel.bevels() {
            let tool = crate::build_bevel_tool(panel, *bevel, geometry)?;
            plan.steps.push(PlanStep::new(BooleanOp::Difference, tool));
        }
        let profiles = panel.edge_profiles();
        if !profiles.is_empty() {
            plan.profile_mesh = Some(crate::build_profile_body(panel, profiles, geometry)?);
        }
        Ok(plan)
    }

    /// Folds one compiled record into the plan.
    ///
    /// A shape effect subtracts from the core region, a post effect appends a boolean step, and an
    /// attachment is kept for the banding path. The deform stage is reserved for the deferred bend
    /// and is refused instead of being applied in the wrong order.
    pub fn fold(&mut self, compiled: CompiledMachining) -> Result<(), ParamError> {
        if compiled.stage == MachiningStage::Deform {
            return Err(ParamError::UnsupportedMachiningStage { stage: compiled.stage });
        }
        for effect in compiled.effects {
            match effect {
                OpEffect::CutRegion(region) => self.cut_region(&region)?,
                OpEffect::Subtract(tool) => self.steps.push(PlanStep::new(BooleanOp::Difference, tool)),
                OpEffect::Add(tool) => self.steps.push(PlanStep::new(BooleanOp::Union, tool)),
                OpEffect::Attachment(edge) => self.attachments.push(edge),
            }
        }
        Ok(())
    }

    /// Subtracts a shape effect from the core, keeping it one connected piece.
    fn cut_region(&mut self, region: &Region) -> Result<(), ParamError> {
        let remaining = subtract_regions(std::slice::from_ref(&self.core), std::slice::from_ref(region))?;
        let mut regions = remaining.into_iter();
        let Some(core) = regions.next() else {
            return Err(ParamError::CoreNotOneRegion);
        };
        if regions.next().is_some() {
            return Err(ParamError::CoreNotOneRegion);
        }
        self.core = core;
        Ok(())
    }

    /// The body plan built from the folded effects.
    pub fn solid(&self) -> Result<SolidPlan, ParamError> {
        let mut builder = match &self.profile_mesh {
            Some(body) => PlanBuilder::new().mesh(body.clone())?,
            None => {
                let profile = profile::profile_of_region(&self.core)?;
                PlanBuilder::new().extrude(profile, Frame::WORLD, self.thickness.millimetres_f64())?
            }
        };
        for step in &self.steps {
            builder = builder.boolean(step.op(), step.tool().clone());
        }
        Ok(builder.build()?)
    }

    /// The core region after the shape effects.
    pub const fn core_region(&self) -> &Region {
        &self.core
    }

    /// The panel thickness the body is extruded by.
    pub const fn thickness(&self) -> Length {
        self.thickness
    }

    /// The post-extrusion boolean steps in application order.
    pub fn steps(&self) -> &[PlanStep] {
        &self.steps
    }

    /// The edges an operation attaches a part to, in list order.
    pub fn attachments(&self) -> &[EdgeRef] {
        &self.attachments
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use geom::{DVec2, DVec3, Rect, Region};
    use kernel::{Profile, SolidKernel};
    use kernel_truck::TruckKernel;
    use model::{
        Container, Cutout, CutoutDepth, CutoutShape, EdgeBevel, EdgeId, EdgeRef, FaceSide, Id, MachiningAnchor,
        MachiningId, PanelNominalSize, PanelRect, Placement, Project, RectEdge,
    };

    use testkit::millimetres;

    use crate::{TOOL_OVERSHOOT_MM, extrusion_plan};

    use super::*;
    use crate::NO_CUTTERS;

    fn panel_size() -> PanelNominalSize {
        PanelNominalSize::new(millimetres(700), millimetres(500)).expect("panel size")
    }

    /// A 100 x 50 mm panel with one end bevel per `(edge, degrees)` pair.
    fn bevelled_panel(bevels: &[(RectEdge, i64)]) -> Panel {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let nominal = PanelNominalSize::new(millimetres(100), millimetres(50)).expect("panel size");
        let panel_id = project
            .add_panel(project.root().id(), "End", nominal, None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        for (edge, millidegrees) in bevels {
            let bevel =
                EdgeBevel::new(EdgeRef::Rect { edge: edge.id() }, units::Degrees::from_millidegrees(*millidegrees))
                    .expect("bevel");
            project.set_panel_bevel(panel_id, bevel).expect("set bevel");
        }
        project.panel(panel_id).expect("panel").clone()
    }

    fn panel() -> Panel {
        Panel::new(Id::new(1).expect("id"), "Panel", panel_size(), None, millimetres(18), Placement::IDENTITY)
            .expect("panel")
    }

    fn panel_with_cutout(shape: CutoutShape, depth: CutoutDepth, entry: FaceSide) -> Panel {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let panel_id = project
            .add_panel(project.root().id(), "Panel", panel_size(), None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        project.add_cutout(panel_id, shape, depth, entry).expect("add cutout");
        project.panel(panel_id).expect("panel").clone()
    }

    fn geometry(panel: &Panel) -> PanelGeometry {
        panel.geometry_with_fallbacks().expect("panel geometry")
    }

    fn rectangle(x: i64, y: i64, width: i64, height: i64) -> PanelRect {
        PanelRect::new(millimetres(x), millimetres(y), millimetres(width), millimetres(height)).expect("a valid rect")
    }

    fn cutout_record(id: u64, shape: CutoutShape, depth: CutoutDepth, entry: FaceSide) -> Machining {
        Machining::new(
            MachiningId::new(id).expect("machining id"),
            MachiningAnchor::face(entry),
            MachiningParams::Cutout(Cutout::new(shape, depth)),
        )
    }

    fn cut_from(x0: f64, y0: f64, x1: f64, y1: f64) -> Region {
        Region::from_rect(Rect::new(DVec2::new(x0, y0), DVec2::new(x1, y1)).expect("a valid rect"))
            .expect("a valid region")
    }

    fn volume(plan: &PanelPlan) -> f64 {
        let mut kernel = TruckKernel::new();
        let body = crate::solid::evaluate(&plan.solid().expect("solid plan"), &mut kernel).expect("body");
        kernel.measure(body).expect("measure").volume
    }

    #[test]
    fn a_cutout_compiles_to_one_post_subtraction() {
        let panel = panel();
        let record =
            cutout_record(5, CutoutShape::Rectangle(rectangle(100, 100, 100, 50)), CutoutDepth::Through, FaceSide::A);
        let compiled =
            CompileMachining::new(&panel, &geometry(&panel), NO_CUTTERS).compile(&record).expect("compiled cutout");
        assert_eq!(compiled.stage(), MachiningStage::Post);
        assert_eq!(compiled.effects().len(), 1);
        let [OpEffect::Subtract(tool)] = compiled.effects() else {
            panic!("a cutout subtracts one tool");
        };
        assert!(tool.steps().is_empty(), "a cutout tool is one extrusion");
        assert_eq!(
            tool.base().extrude().expect("an extrusion").frame().origin,
            DVec3::new(100.0, 100.0, -TOOL_OVERSHOOT_MM)
        );
    }

    #[test]
    fn the_compiler_refuses_an_anchor_the_descriptor_does_not_accept() {
        let panel = panel();
        let record = Machining::new(
            MachiningId::new(5).expect("machining id"),
            MachiningAnchor::edge(EdgeRef::Rect { edge: EdgeId::new(1).expect("edge id") }),
            MachiningParams::Cutout(Cutout::new(
                CutoutShape::Rectangle(rectangle(100, 100, 100, 50)),
                CutoutDepth::Through,
            )),
        );
        let error = CompileMachining::new(&panel, &geometry(&panel), NO_CUTTERS)
            .compile(&record)
            .expect_err("an edge cannot cut");
        assert!(matches!(error, ParamError::MachiningAnchorUnsupported { machining } if machining == record.id()));
    }

    #[test]
    fn a_panel_plan_folds_each_cutout_into_one_plan() {
        let panel =
            panel_with_cutout(CutoutShape::Rectangle(rectangle(100, 100, 100, 50)), CutoutDepth::Through, FaceSide::A);
        let plan = PanelPlan::of_panel(&panel, &geometry(&panel), NO_CUTTERS).expect("panel plan");
        assert_eq!(plan.steps().len(), 1);
        assert_eq!(plan.steps()[0].op(), BooleanOp::Difference);
        assert!(plan.attachments().is_empty());
        let expected = 6_300_000.0 - 100.0 * 50.0 * 18.0;
        assert!((volume(&plan) - expected).abs() < 1.0, "volume was {}", volume(&plan));
    }

    #[test]
    fn a_shape_effect_cuts_the_core_before_it_is_extruded() {
        let panel = panel();
        let mut plan = PanelPlan::new(&geometry(&panel));
        plan.fold(CompiledMachining::new(
            MachiningStage::Shape,
            vec![OpEffect::CutRegion(cut_from(-10.0, -10.0, 100.0, 100.0))],
        ))
        .expect("folded shape effect");
        assert!(plan.steps().is_empty(), "a shape effect is not a boolean step");
        let expected = (700.0 * 500.0 - 100.0 * 100.0) * 18.0;
        assert!((volume(&plan) - expected).abs() < 1.0, "volume was {}", volume(&plan));
    }

    #[test]
    fn an_add_effect_unions_its_tool_with_the_body() {
        let panel = panel();
        let mut plan = PanelPlan::new(&geometry(&panel));
        let tool = extrusion_plan(
            Profile::rectangle(10.0, 10.0).expect("tool profile"),
            Frame { origin: DVec3::new(100.0, 100.0, 17.0), ..Frame::WORLD },
            5.0,
        )
        .expect("tool plan");
        plan.fold(CompiledMachining::new(MachiningStage::Post, vec![OpEffect::Add(tool)])).expect("folded add effect");
        assert_eq!(plan.steps()[0].op(), BooleanOp::Union);
        assert!((volume(&plan) - (6_300_000.0 + 400.0)).abs() < 1.0, "volume was {}", volume(&plan));
    }

    #[test]
    fn an_attachment_leaves_the_solid_alone_and_is_kept_for_the_banding_path() {
        let panel = panel();
        let mut plan = PanelPlan::new(&geometry(&panel));
        let edge = EdgeRef::Rect { edge: EdgeId::new(1).expect("edge id") };
        plan.fold(CompiledMachining::new(MachiningStage::Shape, vec![OpEffect::Attachment(edge)]))
            .expect("folded attachment");
        assert_eq!(plan.attachments(), &[edge]);
        assert!(plan.steps().is_empty());
        assert!((volume(&plan) - 6_300_000.0).abs() < 1.0, "an attachment leaves the body alone");
    }

    #[test]
    fn a_forty_five_degree_bevel_removes_the_wedge_and_keeps_the_nominal_size() {
        let panel = bevelled_panel(&[(RectEdge::Bottom, 45_000)]);
        let geometry = geometry(&panel);
        let plan = PanelPlan::of_panel(&panel, &geometry, NO_CUTTERS).expect("panel plan");
        assert_eq!(plan.steps().len(), 1, "a bevel is one difference step");
        assert_eq!(plan.steps()[0].op(), BooleanOp::Difference);

        // 100 x 50 x 18 minus the half-thickness wedge (18 x 18 / 2) over the 100 mm edge. The
        // cutter plane sits one micrometre outside the outline edge, so the body keeps a sliver of
        // about two cubic millimetres; anything larger would mean the wedge is the wrong shape.
        let expected = 100.0 * 50.0 * 18.0 - 18.0 * 18.0 / 2.0 * 100.0;
        let measured = volume(&plan);
        assert!((measured - expected).abs() < 5.0, "volume was {measured}, expected {expected}");
        assert_eq!(panel.nominal_size(), PanelNominalSize::new(millimetres(100), millimetres(50)).expect("size"));
        assert_eq!(geometry.overall_width(), millimetres(50), "the outline, and so the stock size, is untouched");
    }

    #[test]
    fn a_second_bevel_on_the_opposite_edge_accumulates() {
        let panel = bevelled_panel(&[(RectEdge::Bottom, 45_000), (RectEdge::Top, 45_000)]);
        let plan = PanelPlan::of_panel(&panel, &geometry(&panel), NO_CUTTERS).expect("panel plan");
        assert_eq!(plan.steps().len(), 2, "one step per bevel");
        // The two wedges are on opposite edges of a 50 mm wide panel and do not overlap.
        let expected = 100.0 * 50.0 * 18.0 - 2.0 * (18.0 * 18.0 / 2.0 * 100.0);
        let measured = volume(&plan);
        assert!((measured - expected).abs() < 10.0, "volume was {measured}, expected {expected}");
    }

    #[test]
    fn a_bevel_cutter_is_the_wedge_across_its_edge() {
        let panel = bevelled_panel(&[(RectEdge::Bottom, 45_000)]);
        let plan = PanelPlan::of_panel(&panel, &geometry(&panel), NO_CUTTERS).expect("panel plan");
        let tool = plan.steps()[0].tool();
        assert!(tool.steps().is_empty(), "a bevel tool is one extrusion");
        let frame = tool.base().extrude().expect("an extrusion").frame();
        // The frame starts on the bottom edge, one overshoot before its start, and its local Z runs
        // along the edge, X into the panel and Y across the thickness.
        assert!((frame.origin.x + crate::TOOL_OVERSHOOT_MM).abs() < 1.0e-9, "origin x {}", frame.origin.x);
        assert!(frame.origin.y.abs() < 1.0e-9, "the bottom edge starts at y = 0: {}", frame.origin.y);
        assert!(frame.origin.z.abs() < 1.0e-9, "the wedge starts on face B");
        assert!((frame.x - DVec3::Y).length() < 1.0e-9, "local X points into the panel: {:?}", frame.x);
        assert!((frame.y - DVec3::Z).length() < 1.0e-9, "local Y is the thickness: {:?}", frame.y);
        assert!((frame.z - DVec3::X).length() < 1.0e-9, "local Z runs along the edge: {:?}", frame.z);
        assert!(
            (tool.base().extrude().expect("an extrusion").height() - (100.0 + 2.0 * crate::TOOL_OVERSHOOT_MM)).abs()
                < 1.0e-9
        );
        let profile = tool.base().extrude().expect("an extrusion").profile();
        assert_eq!(profile.outer.len(), 4, "the wedge is closed outside the panel");
    }

    #[test]
    fn a_deform_operation_is_reserved_for_the_deferred_bend() {
        let panel = panel();
        let mut plan = PanelPlan::new(&geometry(&panel));
        let error = plan
            .fold(CompiledMachining::new(MachiningStage::Deform, Vec::new()))
            .expect_err("the deform stage is not evaluated");
        assert!(matches!(error, ParamError::UnsupportedMachiningStage { stage: MachiningStage::Deform }));
    }

    #[test]
    fn a_shape_effect_that_splits_the_core_is_refused() {
        let panel = panel();
        let mut plan = PanelPlan::new(&geometry(&panel));
        let error = plan
            .fold(CompiledMachining::new(
                MachiningStage::Shape,
                vec![OpEffect::CutRegion(cut_from(-10.0, 245.0, 710.0, 255.0))],
            ))
            .expect_err("a split core is not a panel");
        assert!(matches!(error, ParamError::CoreNotOneRegion));
    }

    #[test]
    fn a_shape_effect_that_removes_the_core_is_refused() {
        let panel = panel();
        let mut plan = PanelPlan::new(&geometry(&panel));
        let error = plan
            .fold(CompiledMachining::new(
                MachiningStage::Shape,
                vec![OpEffect::CutRegion(cut_from(-10.0, -10.0, 710.0, 510.0))],
            ))
            .expect_err("an empty core is not a panel");
        assert!(matches!(error, ParamError::CoreNotOneRegion));
    }
    fn profiled_panel(radius_mm: i64) -> Panel {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let nominal = PanelNominalSize::new(millimetres(100), millimetres(50)).expect("panel size");
        let panel_id = project
            .add_panel(project.root().id(), "End", nominal, None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        let profile =
            model::EdgeProfile::roundover(EdgeRef::Rect { edge: RectEdge::Bottom.id() }, millimetres(radius_mm))
                .expect("profile");
        project.set_panel_profile(panel_id, profile).expect("set profile");
        project.panel(panel_id).expect("panel").clone()
    }

    #[test]
    fn a_roundover_removes_material_across_the_edge_and_keeps_the_nominal_size() {
        let panel = profiled_panel(3);
        let geometry = geometry(&panel);
        let plan = PanelPlan::of_panel(&panel, &geometry, NO_CUTTERS).expect("panel plan");
        assert!(plan.solid().expect("solid").base().mesh().is_some(), "the roundover is an arc-sampled analytic body");
        assert!(plan.steps().is_empty(), "no boolean cutters are needed for the corner");
        let base = 100.0 * 50.0 * 18.0;
        let measured = volume(&plan);
        let removed = base - measured;
        assert!(removed > 50.0 && removed < 200.0, "a 3 mm roundover on 100 mm removes {removed} mm3");
        assert_eq!(geometry.overall_width(), millimetres(50), "the nominal frame is untouched");
        assert_eq!(geometry.thickness(), millimetres(18));
    }

    #[test]
    fn adjacent_and_four_profiled_edges_resolve_on_one_worktop() {
        // X159: a postform 38 mm worktop can carry the profile on its banded front and ends — the
        // adjacent edges of 687 — and on every straight edge at once. One cutter per edge with a
        // sampled arc lets the kernel subtract them without the old two-edge refusal.
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let nominal = PanelNominalSize::new(millimetres(1704), millimetres(600)).expect("worktop");
        let panel_id = project
            .add_panel(project.root().id(), "Worktop", nominal, None, millimetres(38), Placement::IDENTITY)
            .expect("add panel");
        for edge in [RectEdge::Right, RectEdge::Top, RectEdge::Left] {
            let profile =
                model::EdgeProfile::roundover(EdgeRef::Rect { edge: edge.id() }, millimetres(6)).expect("profile");
            project.set_panel_profile(panel_id, profile).expect("the adjacent and end edges take the profile");
        }
        let panel = project.panel(panel_id).expect("panel").clone();
        let worktop = geometry(&panel);
        let plan = PanelPlan::of_panel(&panel, &worktop, NO_CUTTERS).expect("plan");
        assert!(plan.solid().expect("solid").base().mesh().is_some(), "the profiled worktop is an analytic mesh body");
        assert!(plan.steps().is_empty(), "adjacent profiles need no boolean cutters");
        let base = 1704.0 * 600.0 * 38.0;
        let removed = base - volume(&plan);
        let quarter = 6.0 * 6.0 * (1.0 - std::f64::consts::PI / 4.0);
        let expected = [1704.0, 600.0, 600.0].iter().map(|len| len * quarter).sum::<f64>();
        assert!(
            (removed - expected).abs() < expected * 0.08,
            "three 6 mm roundovers remove about {expected} mm3, not {removed}"
        );

        let all = model::EdgeProfile::roundover(EdgeRef::Rect { edge: RectEdge::Bottom.id() }, millimetres(6))
            .expect("profile");
        project.set_panel_profile(panel_id, all).expect("the fourth edge takes a profile too");
        let panel = project.panel(panel_id).expect("panel").clone();
        let worktop = geometry(&panel);
        let plan = PanelPlan::of_panel(&panel, &worktop, NO_CUTTERS).expect("plan with every edge");
        assert!(plan.solid().expect("solid").base().mesh().is_some() && plan.steps().is_empty());
        let expected_all = (1704.0 + 1704.0 + 600.0 + 600.0) * quarter;
        let removed = base - volume(&plan);
        assert!(
            (removed - expected_all).abs() < expected_all * 0.08,
            "four roundovers remove about {expected_all} mm3, not {removed}"
        );
    }

    #[test]
    fn a_profile_trims_the_band_record_of_its_edge_and_leaves_no_band_body() {
        // X159: a banded worktop edge takes the profile, the band on that edge is gone and no band
        // strip sticks out; the other bands keep their records.
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let nominal = PanelNominalSize::new(millimetres(1704), millimetres(600)).expect("worktop");
        let panel_id = project
            .add_panel(project.root().id(), "Worktop", nominal, None, millimetres(38), Placement::IDENTITY)
            .expect("add panel");
        let material = model::ItemId::new(1, 101).expect("band material");
        for edge in [RectEdge::Right, RectEdge::Top, RectEdge::Left] {
            project
                .set_edge_banding(
                    panel_id,
                    model::EdgeBanding::new(edge.id(), material, false, millimetres(2), millimetres(22)).expect("band"),
                )
                .expect("band the worktop");
        }
        let profile =
            model::EdgeProfile::roundover(EdgeRef::Rect { edge: RectEdge::Top.id() }, millimetres(6)).expect("profile");
        project.set_panel_profile(panel_id, profile).expect("profile the front banded edge");
        let panel = project.panel(panel_id).expect("panel").clone();
        assert!(!panel.has_band_on(EdgeRef::Rect { edge: RectEdge::Top.id() }), "the profiled edge lost its band");
        assert!(panel.has_band_on(EdgeRef::Rect { edge: RectEdge::Right.id() }), "the end bands stay");
        assert!(panel.has_band_on(EdgeRef::Rect { edge: RectEdge::Left.id() }));
        let measured = geometry(&panel);
        let mut kernel = TruckKernel::new();
        let parts = crate::build_panel_parts_with(
            &mut kernel,
            &panel,
            &measured,
            crate::EdgeBandProfile::from_spec,
            NO_CUTTERS,
        )
        .expect("the profiled panel builds");
        assert_eq!(parts.bands().len(), 2, "two bands remain, none on the profiled edge");
        kernel.clear();
    }

    #[test]
    fn a_profiled_panel_still_takes_a_cutout_step() {
        // A profile is the analytic base body now; a cutout must still subtract through the kernel.
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let nominal = PanelNominalSize::new(millimetres(1704), millimetres(600)).expect("worktop");
        let panel_id = project
            .add_panel(project.root().id(), "Worktop", nominal, None, millimetres(38), Placement::IDENTITY)
            .expect("add panel");
        project
            .set_panel_profile(
                panel_id,
                model::EdgeProfile::roundover(EdgeRef::Rect { edge: RectEdge::Top.id() }, millimetres(6))
                    .expect("profile"),
            )
            .expect("profile");
        project
            .add_cutout(
                panel_id,
                CutoutShape::Rectangle(rectangle(700, 200, 200, 200)),
                CutoutDepth::Through,
                FaceSide::A,
            )
            .expect("cutout");
        let panel = project.panel(panel_id).expect("panel").clone();
        let measured = geometry(&panel);
        let plan = PanelPlan::of_panel(&panel, &measured, NO_CUTTERS).expect("plan");
        assert!(plan.solid().expect("solid").base().mesh().is_some(), "the profiled base is a mesh");
        assert_eq!(plan.steps().len(), 1, "one cutout step follows the base");
        let removed = 1704.0 * 600.0 * 38.0 - volume(&plan);
        let corner = 6.0 * 6.0 * (1.0 - std::f64::consts::PI / 4.0) * 1704.0;
        let hole = 200.0 * 200.0 * 38.0;
        let expected = corner + hole;
        assert!(
            (removed - expected).abs() < expected * 0.08,
            "the profile and the cutout both remove their material: {removed} against {expected}"
        );
    }

    #[test]
    fn a_postform_profile_with_two_radii_a_shift_and_a_partial_span_builds_its_section() {
        // N39: rT=4 at face A and rB=2 at face B on an 18 mm panel, the band shifted a quarter of
        // the free thickness from face A (so it sits at z=9..15) and only 60 mm of the 100 mm end.
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let nominal = PanelNominalSize::new(millimetres(100), millimetres(50)).expect("panel size");
        let panel_id = project
            .add_panel(project.root().id(), "End", nominal, None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        let target = model::ProfileTarget::Edge { source: EdgeRef::Rect { edge: RectEdge::Bottom.id() } };
        let profile = model::EdgeProfile::postform(
            target,
            millimetres(4),
            millimetres(2),
            model::ThicknessShift::from_parts(2_500).expect("a quarter shift"),
        )
        .expect("postform")
        .with_span(millimetres(20), millimetres(60))
        .expect("a 60 mm span starting 20 mm in");
        project.set_panel_profile(panel_id, profile).expect("set profile");
        let panel = project.panel(panel_id).expect("panel").clone();
        let measured = geometry(&panel);
        let plan = PanelPlan::of_panel(&panel, &measured, NO_CUTTERS).expect("plan");
        let mesh = plan.solid().expect("solid").base().mesh().expect("analytic mesh").clone();
        let removed = 100.0 * 50.0 * 18.0 - volume(&plan);
        let expected = 60.0 * (4.0 * 4.0 + 2.0 * 2.0) * (1.0 - std::f64::consts::PI / 4.0);
        assert!(
            (removed - expected).abs() < expected * 0.05,
            "the partial postform removes about {expected} mm3, not {removed}"
        );
        let has = |y: f64, z: f64| {
            mesh.positions().iter().any(|point| {
                (point.y - y).abs() < 0.02 && (point.z - z).abs() < 0.02 && point.x > 19.9 && point.x < 80.1
            })
        };
        assert!(has(4.0, 15.0), "the top radius reaches its 4 mm inset at the upper shelf z=15");
        assert!(has(2.0, 9.0), "the bottom radius reaches its 2 mm inset at the lower shelf z=9");
        assert!(
            !mesh.positions().iter().any(|point| (point.z - 18.0).abs() < 0.01 && point.y > 0.01 && point.y < 4.0),
            "the face A stays square because the shifted band does not reach it"
        );
    }

    #[test]
    fn single_radius_profiles_build_on_their_own_face_and_refuse_an_oversized_sum() {
        // X176: a bottom-only radius always sits on face B, a top-only radius on face A, whatever
        // shift a caller sends; a full-thickness bottom still builds a valid body.
        for (top, bottom, requested, expected) in [
            (0, 3, model::ThicknessShift::ZERO, model::ThicknessShift::ONE),
            (0, 3, model::ThicknessShift::HALF, model::ThicknessShift::ONE),
            (0, 3, model::ThicknessShift::ONE, model::ThicknessShift::ONE),
            (0, 18, model::ThicknessShift::ZERO, model::ThicknessShift::ONE),
            (3, 0, model::ThicknessShift::ZERO, model::ThicknessShift::ZERO),
        ] {
            let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
            let mut project = Project::new(root).expect("project");
            let nominal = PanelNominalSize::new(millimetres(100), millimetres(50)).expect("panel size");
            let panel_id = project
                .add_panel(project.root().id(), "End", nominal, None, millimetres(18), Placement::IDENTITY)
                .expect("add panel");
            let target = model::ProfileTarget::Edge { source: EdgeRef::Rect { edge: RectEdge::Bottom.id() } };
            let profile = model::EdgeProfile::postform(target, millimetres(top), millimetres(bottom), requested)
                .expect("profile");
            project.set_panel_profile(panel_id, profile).expect("the profile is stored");
            let panel = project.panel(panel_id).expect("panel").clone();
            assert_eq!(
                panel.profile_on(target).expect("stored profile").shift(),
                expected,
                "top {top} bottom {bottom} requested {requested:?}"
            );
            let measured = geometry(&panel);
            let plan = PanelPlan::of_panel(&panel, &measured, NO_CUTTERS).expect("the profiled body builds");
            let base = 100.0 * 50.0 * 18.0;
            let removed = base - volume(&plan);
            assert!(
                removed > 0.0 && removed < base,
                "top {top} bottom {bottom} removes material and keeps a body: {removed} of {base}"
            );
        }

        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let nominal = PanelNominalSize::new(millimetres(100), millimetres(50)).expect("panel size");
        let panel_id = project
            .add_panel(project.root().id(), "End", nominal, None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        let target = model::ProfileTarget::Edge { source: EdgeRef::Rect { edge: RectEdge::Bottom.id() } };
        let oversized =
            model::EdgeProfile::postform(target, millimetres(10), millimetres(10), model::ThicknessShift::ZERO)
                .expect("positive profile");
        let error = project.set_panel_profile(panel_id, oversized).expect_err("sum 20 exceeds 18");
        assert!(matches!(error, model::ProjectError::ProfileRadiusTooLarge { .. }), "{error:?}");
    }

    #[test]
    fn both_radii_on_an_edge_and_several_edges_build_a_closed_body() {
        // X184: a both-radii profile opens a horizontal shelf at the bottom of its band when the
        // band does not reach face B; the shelf joint slides along the adjacent unprofiled edge.
        // The mesh stitches that T-junction instead of leaving the panel unbuildable.
        for (top, bottom, shift) in [
            (3, 3, model::ThicknessShift::ZERO),
            (3, 3, model::ThicknessShift::HALF),
            (3, 3, model::ThicknessShift::ONE),
            (6, 6, model::ThicknessShift::ZERO),
            (9, 9, model::ThicknessShift::ZERO),
            (9, 9, model::ThicknessShift::ONE),
        ] {
            let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
            let mut project = Project::new(root).expect("project");
            let nominal = PanelNominalSize::new(millimetres(100), millimetres(50)).expect("panel size");
            let panel_id = project
                .add_panel(project.root().id(), "End", nominal, None, millimetres(18), Placement::IDENTITY)
                .expect("add panel");
            let target = model::ProfileTarget::Edge { source: EdgeRef::Rect { edge: RectEdge::Bottom.id() } };
            let profile =
                model::EdgeProfile::postform(target, millimetres(top), millimetres(bottom), shift).expect("profile");
            project.set_panel_profile(panel_id, profile).expect("set profile");
            let panel = project.panel(panel_id).expect("panel").clone();
            let measured = geometry(&panel);
            let plan = PanelPlan::of_panel(&panel, &measured, NO_CUTTERS)
                .unwrap_or_else(|error| panic!("top {top} bottom {bottom} shift {shift:?}: {error:?}"));
            assert!(plan.solid().expect("solid").base().mesh().is_some(), "the profile is an analytic mesh");
            let base = 100.0 * 50.0 * 18.0;
            let removed = base - volume(&plan);
            let expected =
                100.0 * (top as f64).powi(2).mul_add(1.0, (bottom as f64).powi(2)) * (1.0 - std::f64::consts::PI / 4.0);
            assert!(
                (removed - expected).abs() < expected * 0.05,
                "top {top} bottom {bottom} removes about {expected} mm3, not {removed}"
            );
        }

        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let nominal = PanelNominalSize::new(millimetres(100), millimetres(50)).expect("panel size");
        let panel_id = project
            .add_panel(project.root().id(), "End", nominal, None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        for edge in RectEdge::ALL {
            let target = model::ProfileTarget::Edge { source: EdgeRef::Rect { edge: edge.id() } };
            let profile =
                model::EdgeProfile::postform(target, millimetres(4), millimetres(2), model::ThicknessShift::HALF)
                    .expect("both-radii profile");
            project.set_panel_profile(panel_id, profile).expect("the edge takes the profile");
        }
        let panel = project.panel(panel_id).expect("panel").clone();
        let measured = geometry(&panel);
        let plan = PanelPlan::of_panel(&panel, &measured, NO_CUTTERS).expect("all four edges build a closed body");
        assert!(plan.solid().expect("solid").base().mesh().is_some());
        let base = 100.0 * 50.0 * 18.0;
        let removed = base - volume(&plan);
        let quarter = |radius: f64| radius * radius * (1.0 - std::f64::consts::PI / 4.0);
        let expected = (100.0 + 100.0 + 50.0 + 50.0) * (quarter(4.0) + quarter(2.0));
        assert!(
            (removed - expected).abs() < expected * 0.08,
            "four both-radii edges remove about {expected} mm3, not {removed}"
        );
    }

    #[test]
    fn a_contour_ring_with_a_straight_and_a_curved_segment_takes_a_whole_path_roundover() {
        // N40: a rounded worktop ring with a straight and a quarter-arc segment takes one
        // whole-contour profile; the body builds through the analytic mesh with no missing panel.
        let ring = model::Contour::new(vec![
            model::ContourSegment::line([millimetres(0), millimetres(0)], [millimetres(90), millimetres(0)])
                .expect("line"),
            model::ContourSegment::arc(
                [millimetres(90), millimetres(10)],
                millimetres(10),
                units::Degrees::from_millidegrees(-90_000),
                units::Degrees::from_millidegrees(90_000),
            )
            .expect("quarter arc"),
            model::ContourSegment::line([millimetres(100), millimetres(10)], [millimetres(100), millimetres(50)])
                .expect("line"),
            model::ContourSegment::line([millimetres(100), millimetres(50)], [millimetres(0), millimetres(50)])
                .expect("line"),
            model::ContourSegment::line([millimetres(0), millimetres(50)], [millimetres(0), millimetres(0)])
                .expect("line"),
        ])
        .expect("a rounded ring");
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let panel_id = project
            .add_panel_contour(project.root().id(), "Worktop", &ring, None, millimetres(18), Placement::IDENTITY)
            .expect("contour panel");
        let profile = model::EdgeProfile::postform(
            model::ProfileTarget::WholeContour,
            millimetres(3),
            millimetres(0),
            model::ThicknessShift::ZERO,
        )
        .expect("whole-contour profile");
        project.set_panel_profile(panel_id, profile).expect("a rounded ring takes the profile");
        let panel = project.panel(panel_id).expect("panel").clone();
        let measured = geometry(&panel);
        let plan = PanelPlan::of_panel(&panel, &measured, NO_CUTTERS).expect("the ring body builds");
        let mesh = plan.solid().expect("solid").base().mesh().expect("analytic mesh").clone();
        assert!(mesh.triangles().len() > 12, "the ring profile has side walls, caps and an arc");
        let ring_area = panel.nominal_contour().expect("ring contour").signed_area().expect("area");
        let base = ring_area * 18.0;
        let removed = base - volume(&plan);
        assert!(
            removed > 450.0 && removed < 700.0,
            "the roundover removes about a rim of material: {removed} vs {base}"
        );
        let arc_points =
            mesh.positions().iter().filter(|p| p.x > 89.9 && p.x < 100.1 && p.y > 0.0 && p.y < 10.1).count();
        assert!(arc_points > 4, "the curved plan edge is sampled, not a single chord");
    }

    #[test]
    fn a_cutout_profile_is_refused_by_name_when_the_body_is_built() {
        // A legacy scene still loads this record; saving a new one is refused in model (X177).
        let (project, panel_id) = testkit::sample_project_with_cutout_profile();
        let panel = project.panel(panel_id).expect("panel").clone();
        let error = PanelPlan::of_panel(&panel, &geometry(&panel), NO_CUTTERS).expect_err("cutout target");
        assert!(matches!(error, ParamError::ProfileTargetUnsupported { .. }), "{error:?}");
        assert!(error.to_string().contains("cutout"), "{error}");
    }

    #[test]
    fn radii_together_larger_than_the_thickness_are_refused() {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let nominal = PanelNominalSize::new(millimetres(100), millimetres(50)).expect("panel size");
        let panel_id = project
            .add_panel(project.root().id(), "End", nominal, None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        let profile = model::EdgeProfile::postform(
            model::ProfileTarget::Edge { source: EdgeRef::Rect { edge: RectEdge::Bottom.id() } },
            millimetres(10),
            millimetres(10),
            model::ThicknessShift::ZERO,
        )
        .expect("positive profile");
        assert!(project.set_panel_profile(panel_id, profile).is_err(), "sum 20 exceeds 18");
    }
}
