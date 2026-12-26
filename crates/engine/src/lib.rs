//! Session state, the command registry, undo/redo and the read model.
//!
//! Every user-visible change to the document is a command with a stable id, typed parameters and a
//! `Result`. Commands mutate the project only through [`Session::dispatch`], which snapshots the
//! document for undo and restores it if the command fails. A read asks one [`Query`] through
//! [`Session::read`] and writes nothing. This crate must not depend on `wgpu` or `egui`.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

mod area_cmds;
mod array_cmds;
mod batch;
mod catalogue_cmds;
mod class_rules;
mod commands;
mod connection_cmds;
mod contour_cmds;
mod diagnostics;
mod drafting_cmds;
mod drilling_cmds;
mod family;
mod guide;
pub mod inspect;
mod interference;
pub mod knowledge;
mod loft_cmds;
pub mod mesh_cmds;
mod no_contact;
mod no_shapes;
pub mod node_cmds;
pub mod object_cmds;
pub mod panel_cmds;
mod param_echo;
pub mod parts;
mod plinth_cmds;
mod preview;
pub mod product_cmds;
pub mod profile_cmds;
mod prototype_cmds;
mod read;
mod resolve;
pub mod scene_cmds;
mod session;
mod sweep_cmds;

pub use area_cmds::{
    AreaBodyPlan, AreaExtrudeError, OBJECT_AREA_EXTRUDE_ID, OBJECT_AREA_EXTRUDE_LABEL, ObjectAreaExtrude,
};
pub use array_cmds::{
    NODE_ARRAY_CONVERT_TO_OBJECTS_ID, NODE_ARRAY_CONVERT_TO_OBJECTS_LABEL, NODE_ARRAY_CREATE_ID,
    NODE_ARRAY_CREATE_LABEL, NODE_ARRAY_SET_ID, NODE_ARRAY_SET_LABEL, NodeArrayConvertToObjects, NodeArrayCreate,
    NodeArraySet,
};
pub use batch::{BatchEffect, BatchOptions, BatchReport, BatchStep, StepOutcome, StepReport};
pub use catalogue_cmds::{
    CATALOGUE_DETACH_ID, CATALOGUE_DETACH_LABEL, CATALOGUE_FITTING_CREATE_ID, CATALOGUE_FITTING_CREATE_LABEL,
    CATALOGUE_INSERT_ID, CATALOGUE_INSERT_LABEL, CATALOGUE_RELINK_ID, CATALOGUE_RELINK_LABEL, CatalogueContact,
    CatalogueDetach, CatalogueFittingCreate, CatalogueInsert, CatalogueRelink, INSTANCE_DRILL_SET_ID,
    INSTANCE_DRILL_SET_LABEL, InstanceDrillSet, OnMissingModel,
};
pub use class_rules::{
    ClassRefusal, CreationRefusal, Dimension, NodeRules, allow_creation, is_furniture, operation_of,
};
pub use commands::{CommandError, CommandExample, CommandOutcome, CommandRegistry, CommandSpec, Creation};
pub use connection_cmds::{
    CONNECTION_CREATE_ID, CONNECTION_CREATE_LABEL, CONNECTION_FASTENER_SET_ID, CONNECTION_FASTENER_SET_LABEL,
    CONNECTION_JOIN_ID, CONNECTION_JOIN_LABEL, CONNECTION_JOINTS_SET_ID, CONNECTION_JOINTS_SET_LABEL,
    CONNECTION_PATCH_SET_ID, CONNECTION_PATCH_SET_LABEL, CONNECTION_PLUG_SET_ID, CONNECTION_PLUG_SET_LABEL,
    CONNECTION_REMOVE_ID, CONNECTION_REMOVE_LABEL, CONNECTION_RULE_SET_ID, CONNECTION_RULE_SET_LABEL,
    CONNECTION_SPAN_SET_ID, CONNECTION_SPAN_SET_LABEL, ConnectionCreate, ConnectionFastenerSet, ConnectionJoin,
    ConnectionJointsSet, ConnectionPatchSet, ConnectionPlugSet, ConnectionRemove, ConnectionRuleSet, ConnectionSpanSet,
};
pub use contour_cmds::{
    BooleanError, CONTOUR_INTERSECT_ID, CONTOUR_INTERSECT_LABEL, CONTOUR_SUBTRACT_ID, CONTOUR_SUBTRACT_LABEL,
    CONTOUR_UNION_ID, CONTOUR_UNION_LABEL, ContourBoolean, ContourBooleanPlan, ContourOp, MAX_BOOLEAN_OPERANDS,
    is_contour_operand,
};
pub use diagnostics::{MaterialRole, PanelDiagnostic, RecordMaterialGap, diagnose_panel, record_material_gaps};
pub use drafting_cmds::{
    ANNOTATION_CONVERT_ID, ANNOTATION_CONVERT_LABEL, ANNOTATION_CREATE_ID, ANNOTATION_CREATE_LABEL,
    ANNOTATION_REMOVE_ID, ANNOTATION_REMOVE_LABEL, ANNOTATION_SET_ID, ANNOTATION_SET_LABEL, AnnotationConvert,
    AnnotationCreate, AnnotationRemove, AnnotationSet, DIMENSION_CONVERT_ID, DIMENSION_CONVERT_LABEL,
    DIMENSION_CREATE_ID, DIMENSION_CREATE_LABEL, DIMENSION_REMOVE_ID, DIMENSION_REMOVE_LABEL, DIMENSION_SET_ID,
    DIMENSION_SET_LABEL, DimensionConvert, DimensionCreate, DimensionRemove, DimensionSet,
};
pub use drilling_cmds::{
    DRILLING_APPLY_ID, DRILLING_APPLY_LABEL, DRILLING_BLANK_APPLY_ID, DRILLING_BLANK_APPLY_LABEL, DRILLING_CREATE_ID,
    DRILLING_CREATE_LABEL, DRILLING_REMOVE_ID, DRILLING_REMOVE_LABEL, DRILLING_REPLACE_ID, DRILLING_REPLACE_LABEL,
    DrilledHole, DrillingBlankApply, DrillingCreate, DrillingDrill, DrillingReplace, drilled_holes, drilled_holes_of,
};
pub use family::Family;
pub use guide::{EXAMPLE_CORNER_RADIUS, SCENE_BRIEF_NODES, Stance, example_frame, guide, scene_brief};
pub use inspect::{Code, Finding, FindingLocation, FindingObject, Severity, SuggestedCommand, inspect, inspect_with};
pub use knowledge::{KNOWLEDGE_SCHEMA, TOPIC_BUDGET_BYTES, index as knowledge_index, lookup as knowledge_lookup};
pub use loft_cmds::{
    LoftPathsError, LoftPathsPlan, OBJECT_LOFT_CREATE_ID, OBJECT_LOFT_CREATE_LABEL, OBJECT_LOFT_ENDS_SET_ID,
    OBJECT_LOFT_ENDS_SET_LABEL, OBJECT_LOFT_FROM_PATHS_ID, OBJECT_LOFT_FROM_PATHS_LABEL, OBJECT_LOFT_SECTION_ADD_ID,
    OBJECT_LOFT_SECTION_ADD_LABEL, OBJECT_LOFT_SECTION_REMOVE_ID, OBJECT_LOFT_SECTION_REMOVE_LABEL,
    OBJECT_LOFT_SECTION_REORDER_ID, OBJECT_LOFT_SECTION_REORDER_LABEL, OBJECT_LOFT_SECTION_SET_ID,
    OBJECT_LOFT_SECTION_SET_LABEL, ObjectLoftCreate, ObjectLoftEndsSet, ObjectLoftFromPaths, ObjectLoftSectionAdd,
    ObjectLoftSectionRemove, ObjectLoftSectionReorder, ObjectLoftSectionSet, is_loft_section,
};
pub use mesh_cmds::{MESH_VERTICES_MOVE_ID, MESH_VERTICES_MOVE_LABEL, MeshVertexMove, MeshVerticesMove};
pub use no_contact::NoContact;
pub use no_shapes::NoShapes;
pub use node_cmds::{
    AssemblyCreate, NODE_CONTACT_DETACH_ID, NODE_CONTACT_DETACH_LABEL, NODE_CONTACT_PLACE_ID, NODE_CONTACT_PLACE_LABEL,
    NODE_CONTACT_PLANE_ADD_ID, NODE_CONTACT_PLANE_ADD_LABEL, NODE_CONTACT_PLANE_CLEAR_ID,
    NODE_CONTACT_PLANE_CLEAR_LABEL, NODE_CONTACT_PLANE_PRIMARY_ID, NODE_CONTACT_PLANE_PRIMARY_LABEL,
    NODE_CONTACT_PLANE_REMOVE_ID, NODE_CONTACT_PLANE_REMOVE_LABEL, NODE_CONTACT_PLANE_SET_ID,
    NODE_CONTACT_PLANE_SET_LABEL, NodeComponentConvertToGroup, NodeContactDetach, NodeContactPlace,
    NodeContactPlaneAdd, NodeContactPlaneClear, NodeContactPlanePrimary, NodeContactPlaneRemove, NodeContactPlaneSet,
    NodeCutawaySet, NodeDecorDirectionSet, NodeDecorSet, NodeDelete, NodeDeleteMany, NodeDuplicate, NodeGroup,
    NodeMaterialSet, NodeMaterialSetMany, NodeNameAuto, NodePivotCenter, NodePivotSet, NodePlacement, NodePlacementSet,
    NodePlacementSetMany, NodePlacementWorldZero, NodeProperty, NodePropertyClear, NodePropertySet,
    NodePropertySetMany, NodeRename, NodeReparent, NodeSelector, NodeUngroup, SelectorBox, contact_place_attachment,
};
pub use object_cmds::{
    ConstructiveStep, ConstructiveTool, OBJECT_BOOLEAN_REMOVE_ID, OBJECT_BOOLEAN_SET_ID, OBJECT_CONSTRUCTIVE_CREATE_ID,
    OBJECT_CONTOUR_REPLACE_ID, OBJECT_CUBOID_CREATE_ID, OBJECT_CYLINDER_CREATE_ID, OBJECT_EXTRUDE_HEIGHT_SET_ID,
    OBJECT_MESH_CREATE_ID, OBJECT_PATH_CREATE_ID, OBJECT_PRIMITIVE_CREATE_ID, OBJECT_TOOL_SET_ID, ObjectBooleanRemove,
    ObjectBooleanSet, ObjectCollapse, ObjectConstructiveCreate, ObjectContourReplace, ObjectCuboidCreate,
    ObjectCylinderCreate, ObjectExtrudeCreate, ObjectExtrudeHeightSet, ObjectMeshCreate, ObjectPathCreate,
    ObjectPathExtrude, ObjectPathReplace, ObjectPrimitiveCreate, ObjectPrimitiveReplace, ObjectToolSet, PrimitiveKind,
};
pub use panel_cmds::{
    EdgeRule, PanelBendClear, PanelBendSet, PanelBevelClear, PanelBevelSet, PanelBowClear, PanelBowSet,
    PanelCornerBandingClear, PanelCornerBandingSet, PanelCornerClear, PanelCornerSet, PanelCreate, PanelCutoutCut,
    PanelEdgeBandingClear, PanelEdgeBandingSet, PanelEdgeBandingSetMany, PanelEdgeProfileClear, PanelEdgeProfileSet,
    PanelFill, PanelMachiningAdd, PanelMachiningMove, PanelMachiningRemove, PanelMachiningUpdate, PanelMaterialSet,
    PanelOutlineSet, PanelOutlineToContour, PanelRename, PanelResize, PanelRingBandingClear, PanelRingBandingSet,
    PanelThicknessSet, PanelTrimSet,
};
pub use panel_cmds::{PANEL_CUTOUT_CUT_ID, PANEL_CUTOUT_CUT_LABEL, TRIM_SET_ID, TRIM_SET_LABEL};
pub use param_echo::{ParamEcho, ParamLine, echo_params};
pub use parts::{
    InstanceResolve, InstanceState, MAX_PART_BUDGET, MAX_PART_DEPTH, NoParts, PartCache, PartRead, PartSource, Resolve,
    resolve,
};
pub use plinth_cmds::{
    OBJECT_PLINTH_CREATE_ID, OBJECT_PLINTH_CREATE_LABEL, OBJECT_PLINTH_TYPE_SET_ID, OBJECT_PLINTH_TYPE_SET_LABEL,
    ObjectPlinthCreate, ObjectPlinthTypeSet,
};
pub use preview::Preview;
pub use product_cmds::{ProductCreate, ProductEnvelopeSet};
pub use profile_cmds::{
    OBJECT_PROFILE_CONTOUR_SET_ID, OBJECT_PROFILE_CONTOUR_SET_LABEL, OBJECT_PROFILE_CREATE_ID,
    OBJECT_PROFILE_CREATE_LABEL, OBJECT_PROFILE_ENDS_SET_ID, OBJECT_PROFILE_ENDS_SET_LABEL,
    OBJECT_PROFILE_GUIDE_SET_ID, OBJECT_PROFILE_GUIDE_SET_LABEL, OBJECT_PROFILE_ORIENTATION_SET_ID,
    OBJECT_PROFILE_ORIENTATION_SET_LABEL, OBJECT_PROFILE_SECTION_SET_ID, OBJECT_PROFILE_SECTION_SET_LABEL,
    ObjectProfileContourSet, ObjectProfileCreate, ObjectProfileEndsSet, ObjectProfileGuideSet,
    ObjectProfileOrientationSet, ObjectProfileSectionSet,
};
pub use prototype_cmds::{
    PROTOTYPE_INSTANTIATE_ID, PROTOTYPE_INSTANTIATE_LABEL, PrototypeInstantiate, PrototypeInstantiateError,
    SKILL_CARD_BUILD_ID, SKILL_CARD_BUILD_LABEL, SkillCardBuild,
};
pub use read::{
    BoundsFilter, DEFAULT_MATERIAL_LIMIT, DEFAULT_NODE_LIMIT, FrameSelection, MAX_MATERIAL_LIMIT, MAX_NODE_LIMIT,
    MaterialFilter, MaterialLibrary, NearFilter, NodeFilter, Query, QueryError, RenderMaterialFilter,
};
pub use resolve::{SelectionCache, Stamp, anchor_of, appearance, choice_of, resolve_slot};
pub use scene_cmds::{
    CameraAimSet, CameraCreate, CameraLensSet, CameraLookClear, CameraLookSet, CameraProjectionSet, CameraSizeSet,
    LIGHT_IES_SET_ID, LIGHT_RIG_CREATE_ID, LightAimSet, LightCreate, LightIesSet, LightParamsSet, LightRigCreate,
    LightRigPreset, RoomBounds, RoomOpening, RoomSide, SCENE_ENVIRONMENT_SET_ID, SCENE_ROOM_CREATE_ID,
    SceneActiveCameraSet, SceneEnvironmentSet, SceneRoomCreate,
};
pub use session::{AgentMode, EditScope, FillRowCreate, MAX_FILL_ROW, OpenProductError, Session};
pub use sweep_cmds::{
    OBJECT_SWEEP_CREATE_ID, OBJECT_SWEEP_CREATE_LABEL, OBJECT_SWEEP_ENDS_SET_ID, OBJECT_SWEEP_ENDS_SET_LABEL,
    OBJECT_SWEEP_FROM_PATHS_ID, OBJECT_SWEEP_FROM_PATHS_LABEL, OBJECT_SWEEP_GUIDE_SET_ID, OBJECT_SWEEP_GUIDE_SET_LABEL,
    OBJECT_SWEEP_ORIENTATION_SET_ID, OBJECT_SWEEP_ORIENTATION_SET_LABEL, OBJECT_SWEEP_SCALE_SET_ID,
    OBJECT_SWEEP_SCALE_SET_LABEL, OBJECT_SWEEP_SECTION_SET_ID, OBJECT_SWEEP_SECTION_SET_LABEL,
    OBJECT_SWEEP_TWIST_SET_ID, OBJECT_SWEEP_TWIST_SET_LABEL, ObjectSweepCreate, ObjectSweepEndsSet,
    ObjectSweepFromPaths, ObjectSweepGuideSet, ObjectSweepOrientationSet, ObjectSweepScaleSet, ObjectSweepSectionSet,
    ObjectSweepTwistSet, SweepPathsError, SweepPathsPlan, is_sweep_profile, is_sweep_trajectory,
};
