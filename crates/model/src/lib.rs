//! The Z3L document: the container tree, panels, machining, banding, materials and the scene
//! objects the user authors.
//!
//! Pure serializable data plus its invariants. No geometry kernel, no GPU, no UI, no file I/O. The
//! crate root is a facade: each module owns one family of values or rules and its public items are
//! re-exported here, so callers keep writing `model::Type`.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use std::collections::HashSet;

use units::Length;

mod appearance;
mod array;
mod asset;
mod camera;
mod class;
mod connection;
mod contact;
mod container;
mod contour;
mod contour_edit;
mod contour_frames;
mod decor;
mod drafting;
mod drilling;
mod environment;
#[cfg(test)]
mod fixtures;
mod footprint;
mod frame;
mod ids;
mod ies;
mod instance;
mod light;
mod loft;
mod material_defaults;
mod mesh;
pub mod naming;
mod node;
mod object;
mod panel;
mod panel_features;
mod panel_type;
mod placement;
mod plinth;
mod primitive;
mod profile;
mod profile_member;
mod project;
mod properties;
mod prototype;
mod query;
mod side;
mod skill_card;
mod sweep;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
mod tree;

pub use appearance::Appearance;
pub use array::{ArrayError, ArrayMode, ArrayNode, ArrayRecord, MAX_ARRAY_MEMBERS, MAX_ARRAY_SPACING};
pub use asset::{ASSET_HASH_BYTES, ASSET_HASH_CHARS, AssetHash, AssetHashError};
pub use camera::{
    CameraError, CameraLens, CameraLook, CameraLookGrain, CameraLookPreset, CameraLookVignette, CameraNode,
    CameraPreset, CameraProjection, CameraSize, LOOK_GRAIN_CHROMA_MAX, LOOK_GRAIN_LUMINANCE_MAX, LOOK_GRAIN_SIZE_MAX,
    LOOK_GRAIN_SIZE_MIN, LOOK_LABEL_MAX_CHARS, LOOK_MATRIX_MAX, LOOK_MATRIX_MIN, LOOK_PRESETS, LOOK_TONE_POINTS,
    LOOK_VIGNETTE_FALLOFF_MAX, LOOK_VIGNETTE_FALLOFF_MIN, LOOK_VIGNETTE_RADIUS_MAX, PRESETS as CAMERA_PRESETS,
    look_preset, preset as camera_preset,
};
pub use class::{
    Attach, CLASS_MAX_CODE, ClassCode, ClassCodeError, ClassPrefix, ClassRow, Contact, ContactSet, Extent, Fill, Level,
    Measure, Mount, Nesting, Opening, Operation, OperationSet, Supply, TraitSet, registry,
};
pub use connection::{
    Connection, ConnectionDraft, ConnectionError, Joint, MAX_JOINTS, MAX_RULE_CHARS, MIN_JOINTS, Plug, RuleName,
    check_joints,
};
pub use contact::{
    CONTACT_PLANE_TOLERANCE_MM, ContactAttachment, ContactError, ContactHost, ContactPlane, ContactPlanes,
    DerivedCutout, MAX_CONTACT_PLANES, MAX_CONTACT_TILT_MILLIDEGREES, mate_planes, world_normal, world_point_mm,
};
pub use container::{Container, Envelope, EnvelopeError};
pub use contour::{
    Contour, ContourError, ContourSegment, ContourSegmentEntry, ContourSegmentError, MAX_CONTOUR_COORDINATE,
    MAX_CONTOUR_SEGMENTS, MAX_POLYGON_SIDES, MIN_POLYGON_SIDES, Path, PathError, PathShape, joint_tolerance_mm,
};
pub use contour_edit::{ContourEditError, CornerMove, PathCorner};
pub use contour_frames::{ArcFrame, CircleFrame, PolygonFrame, RectangleFrame};
pub use decor::{
    DecorDirection, DecorDirectionError, DecorMapping, DecorMappingError, MAX_DECOR_EXTENT, MAX_DIRECTION_MILLIDEGREES,
    MIN_DIRECTION_MILLIDEGREES, Turns,
};
pub use drafting::{
    Anchor, Annotation, AnnotationDraft, AnnotationKind, AnnotationStyle, DEFAULT_DIMENSION_OFFSET,
    DEFAULT_LEADER_ANGLE, DEFAULT_TEXT_HEIGHT, Dimension, DimensionDraft, DimensionKind, DimensionMeasurement,
    DimensionPlacement, DimensionStyle, DimensionTerminators, DimensionUnit, DraftingError, DraftingHandle,
    DraftingHandleKind, DraftingMark, DraftingSegment, DraftingText, EXTENSION_GAP_MM, EXTENSION_OVERSHOOT_MM,
    LinearArrangement, LinearOrientation, LocalCurve, MAX_ANNOTATION_TEXT_CHARS, MAX_DIMENSION_ANCHORS,
    MAX_DIMENSION_PRECISION, MAX_TEXT_HEIGHT, ResolvedAnchor, ResolvedCurve, ResolvedEdge, ResolvedPoint, TextAlign,
    format_measurement,
};
pub use drilling::{
    Bore, BoreDepth, DrillingError, DrillingSegment, DrillingSpec, MAX_BORE_DEPTH, MAX_BORE_DIAMETER, MAX_LINE_LENGTH,
};
pub use environment::{
    BUILTIN_HDRI_PREFIX, BuiltinHdri, BuiltinHdriSet, Environment, EnvironmentError, HdriEnvironment,
    MAX_ENVIRONMENT_INTENSITY, MAX_HDRI_PATH, MAX_SUN_ELEVATION_MILLIDEGREES, MAX_TURBIDITY,
    MIN_SUN_ELEVATION_MILLIDEGREES, MIN_TURBIDITY, SkyEnvironment,
};
pub use footprint::{Footprint, FootprintError};
pub use frame::{Anchored, FrameAnchor, FrameError, Rebased, rebase_origin_at};
pub use ids::{
    ContactPlaneId, ContourSegmentId, EdgeId, Id, ItemId, ItemIdError, MachiningId, MaterialRef, Revision, VertexId,
};
pub use ies::{
    IesError, IesProfile, MAX_IES_BYTES, MAX_IES_CANDELA, MAX_IES_HORIZONTAL_ANGLES, MAX_IES_VALUES,
    MAX_IES_VERTICAL_ANGLES,
};
pub use instance::{Bounds, BoundsError, Instance, MAX_BOUNDS_COORDINATE};
pub use light::{AreaShape, LightDraft, LightError, LightKind, LightNode, LightSize, LightSpec};
pub use loft::{LOFT_SECTION_TOLERANCE_UM, Loft, LoftError, LoftSection, MAX_LOFT_SECTIONS, MIN_LOFT_SECTIONS};
pub use material_defaults::PanelMaterialDefaults;
pub use mesh::{
    MAX_FACE_VERTICES, MAX_MESH_FACES, MAX_MESH_VERTICES, MAX_SNAP_PLACES, Mesh, MeshAsset, MeshError, MeshPlaces,
};
pub use node::Node;
pub use object::{
    AreaError, Boolean, BooleanError, BooleanOp, BooleanTool, Constructive, ConstructiveError, Contours, ContoursError,
    Extrude, Feature, Geometry, GeometryKind, MAX_BOOLEAN_DEPTH, MAX_CONTOURS, MAX_OBJECT_FEATURES, MAX_TOOL_NAME,
    Object, ObjectDraft, ToolBody,
};
pub use panel::{
    BakedOutline, BandingSpec, BendAxis, BendError, BendKind, BendShape, BentBoard, BentForm, ContourPath,
    CoreViolation, CornerBanding, Cutout, CutoutDepth, CutoutShape, DerivedHoles, Drilling, EdgeBanding, EdgeRef,
    EntryFace, FaceSide, FastenEnd, FastenSpan, Fastening, Groove, GrooveSpan, Hole, HoleDiagnostic, HoleError,
    MACHINING_DESCRIPTORS, MAX_BEND_MILLIDEGREES, Machining, MachiningAnchor, MachiningCapabilities, MachiningCategory,
    MachiningDescriptor, MachiningKind, MachiningParams, MachiningStage, Milling, Panel, PanelContourError,
    PanelDimensionError, PanelError, PanelGeometry, PanelGeometryError, PanelNominalSize, PanelOutline, PanelRect,
    PanelRectError, PointsBoard, PointsError, PointsPlane, PointsRing, RING_TOLERANCE_MM, RectCorner, RectEdge,
    RingBanding, SegmentSource, bent_board_from_ends, board_from_three, classify_outline, derive_holes,
    ring_from_points, role_of_plane,
};
pub use panel_features::{
    BevelError, CornerFeature, CornerFeatureKind, EdgeBevel, EdgeBow, EdgeProfile, EdgeProfileKind, FinishSection,
    MAX_BEVEL_ANGLE, MAX_PANEL_PROFILES, MAX_TRIM, PanelTrims, ProfileSpanError, ProfileTarget, SHIFT_ONE,
    ThicknessShift, TrimError,
};
pub use panel_type::PanelType;
pub use placement::{EulerAngles, MAX_PLACEMENT_COORDINATE_MM, PivotLocal, Placement, PlacementError};
pub use plinth::{
    DEFAULT_PLINTH_SECTION_HEIGHT_MM, DEFAULT_PLINTH_SECTION_WIDTH_MM, DEFAULT_PLINTH_THICKNESS_MM, PLINTH_CLASS,
    PLINTH_HEIGHTS_MM, PLINTH_JOIN_TOLERANCE_MM, PlinthBend, PlinthError, PlinthKind, PlinthRun, PlinthSource,
    default_plinth_section, is_plinth, panel_bend_of, panel_placement_of, plinth_class, plinth_runs, profile_guide_of,
    run_of_panel, run_of_profile,
};
pub use primitive::{
    Cone, DEFAULT_BANDS, DEFAULT_SEGMENTS, MAX_BANDS, MAX_PRIMITIVE_SIZE, MAX_SEGMENTS, MIN_BANDS, MIN_PRIMITIVE_SIZE,
    MIN_SEGMENTS, Primitive, PrimitiveError, PrimitiveKind, PrimitiveShape, Sphere,
};
pub use profile::{
    Blank, BlankBore, BlankError, BlankId, MAX_BOARD_THICKNESS, MAX_GAP, MAX_RAIL_DROP, MAX_SHEET_SIDE,
    MIN_BOARD_THICKNESS, MIN_SHEET_SIDE, STANDARDS_VERSION, Sheet, Standards, StandardsError, WorkshopProfile,
};
pub use profile_member::{
    EndCut, EndTreatment, MAX_CUT_MILLIDEGREES, MAX_SECTION_POINTS, MemberError, ProfileEnds, ProfileGuide,
    ProfileMember, SECTION_TOLERANCE_UM, SectionPlacement, guide_stations, member_frames, placed_section_mm,
};
pub use project::{
    AxisPanel, Capture, DEGENERATE_EXTRUSION_HEIGHT_MM, DEGENERATE_PATH_MM, DEGENERATE_PATH_SIDE_MM, DrillingAt,
    FLAT_FRAGMENT_MAX_SIDE_MM, FLAT_FRAGMENT_THICKNESS_MM, FillMode, FillMount, FillPlan, FillRefusal, FillRequest,
    FillRowAsk, FillRowPlan, FillRowRefusal, Leftover, MoveAxes, MoveAxis, MoveLimit, MoveRule, MoveSettings, Niche,
    NichePlane, NicheRefusal, NicheShape, NodeEntry, PanelBandingSet, Probe, ProbeFace, ProbeHit, Project,
    ProjectError, Resting, RotateLimit, RotateRule, SMALL_MESH_MM, SMALL_MESH_VERTICES, SNAP_GRID_MM, SceneMark,
    ShapeProvider, Sight, SnapAnswer, SnapAxis, SnapEnd, SnapKind, SnapKinds, SnapMode, SnapPlane, SnapRequest,
    SnapSettings, SnapSurface, SnapTarget, Stop, SurfaceKind, fill_row, free_axis, round_free_coordinate,
    shape_of_node_with_cutters, snap_axis, snap_grid,
};
pub use properties::{
    K3_ELEMENTS, Properties, PropertyChange, PropertyError, PropertyValue, PrototypeKind, SOURCE_NAME, SYSTEM_CLASS,
    SYSTEM_COMPARTMENT, SYSTEM_COMPONENT, SYSTEM_CONTACT_CUTOUT, SYSTEM_CONTACT_HOST, SYSTEM_CONTACT_PLANES,
    SYSTEM_CUTAWAY, SYSTEM_MANUAL, SYSTEM_MATERIAL_NAME, SYSTEM_PROTOTYPE_CARD, SYSTEM_PROTOTYPE_ID,
    SYSTEM_PROTOTYPE_KIND, SYSTEM_PROTOTYPE_PARAMETERS, SYSTEM_PROTOTYPE_VERSION,
};
pub use prototype::{
    Formula, FormulaUnit, MAX_FORMULA_DEPTH, MAX_FORMULA_NODES, MAX_PARAMS_DEPTH, MAX_PROTOTYPE_DERIVED,
    MAX_PROTOTYPE_KEY_CHARS, MAX_PROTOTYPE_NAME_CHARS, MAX_PROTOTYPE_NUMBER, MAX_PROTOTYPE_PARAMETERS,
    MAX_PROTOTYPE_STEPS, MechanismBinding, Numeric, PROTOTYPE_SCHEMA, Prototype, PrototypeDerived, PrototypeError,
    PrototypeParameter, PrototypeParameterType, PrototypeStep, PrototypeValue,
};
pub use query::{NodeQuery, PropertyPredicate, StructuralKind};
pub use side::Side;
pub use skill_card::{
    MAX_SKILL_CARD_KEY_CHARS, MAX_SKILL_CARD_MATERIALS, MAX_SKILL_CARD_NOTES, MAX_SKILL_CARD_STANDARDS,
    MAX_SKILL_CARD_TEXT_CHARS, SKILL_CARD_SCHEMA, SkillCard, SkillCardError, SkillMaterial, SkillStandard,
    is_standard_field, standard_length,
};
pub use sweep::{
    DEFAULT_SWEEP_SCALE, MAX_SWEEP_SCALE, MAX_SWEEP_STATIONS, MAX_SWEEP_TANGENT_MILLIDEGREES, MAX_SWEEP_TRIANGLES,
    MAX_SWEEP_TWIST_MILLIDEGREES, MIN_SWEEP_SCALE, MIN_SWEEP_STATIONS, SWEEP_SECTION_TOLERANCE_UM, Sweep, SweepEnd,
    SweepEnds, SweepError, SweepStation,
};
