//! The selected geometry object card.
//!
//! An object is a leaf with one geometry payload. A mesh object is edited directly and has no
//! feature history. A primitive object shows its parameters — a radius, the number of sides and
//! bands — because they are the source of truth and the mesh is derived ([ADR 0054]). A constructive
//! object shows its contour instead: the ring, the figure's own dimensions and the extrusion height
//! are the source of truth, and `object.collapse` bakes it into an editable mesh ([ADR 0037]). A
//! path object shows its flat drawing: it has no mesh and no feature height until it becomes a
//! contour or is extruded. A body the Model tab drew is a constructive object, so the box a maker
//! drew as a rectangle edits its profile here and its height on the same card (ADR 0138); a plain
//! one-extrusion rectangle or circle/regular polygon is presented as a Box or Cylinder alias with
//! those same fields, while the stored payload stays constructive (V7, ADR 0141 amendment).
//!
//! The card has one reading order and no headers ([ADR 0116]): a head that says which object this
//! is and what it measures, the fields the selected kind can be edited by, one row of actions and
//! the detail of a mode while it runs. A kind that cannot be edited as a mesh is not offered a mesh
//! block, and a multi-selection is refused once rather than in every block.
//!
//! Every number in the card is the shared field ([ADR 0092]): a figure dimension, a primitive
//! parameter or a typed property is the same 76 px box with its unit outside and no Apply button.
//! A figure or primitive parameter re-cuts geometry and rebuilds a mesh, so its field hands the
//! number over at the release (or after the typing debounce, or on Enter) rather than on every frame
//! of a drag; one gesture is still one undo entry through the session edit scope.
//!
//! [ADR 0037]: ../docs/decisions/0037-a-geometry-object-is-a-mesh-or-a-feature-history.md
//! [ADR 0054]: ../docs/decisions/0054-a-primitive-keeps-the-parameters-that-built-it.md
//! [ADR 0092]: ../docs/decisions/0092-a-field-is-a-number-with-its-unit-outside.md
//! [ADR 0116]: ../docs/decisions/0116-the-object-card-is-one-reading-order.md

use core::ops::RangeInclusive;

use egui::{RichText, TextEdit, Ui};
use engine::node_cmds::NODE_MATERIAL_SET_ID;
use engine::object_cmds::{
    OBJECT_BOOLEAN_REMOVE_ID, OBJECT_COLLAPSE_ID, OBJECT_CONTOUR_REPLACE_ID, OBJECT_EXTRUDE_HEIGHT_SET_ID,
    OBJECT_PATH_REPLACE_ID, OBJECT_PRIMITIVE_REPLACE_ID, OBJECT_TOOL_SET_ID,
};
use engine::profile_cmds::{
    OBJECT_PROFILE_CONTOUR_SET_ID, OBJECT_PROFILE_ENDS_SET_ID, OBJECT_PROFILE_GUIDE_SET_ID,
    OBJECT_PROFILE_ORIENTATION_SET_ID, OBJECT_PROFILE_SECTION_SET_ID,
};
use engine::{
    EditScope, NodeMaterialSet, OBJECT_LOFT_ENDS_SET_ID, OBJECT_LOFT_SECTION_REMOVE_ID, OBJECT_LOFT_SECTION_REORDER_ID,
    OBJECT_SWEEP_ENDS_SET_ID, OBJECT_SWEEP_ORIENTATION_SET_ID, OBJECT_SWEEP_SCALE_SET_ID, OBJECT_SWEEP_TWIST_SET_ID,
    ObjectBooleanRemove, ObjectCollapse, ObjectContourReplace, ObjectExtrudeHeightSet, ObjectLoftEndsSet,
    ObjectLoftSectionRemove, ObjectLoftSectionReorder, ObjectPathReplace, ObjectPrimitiveReplace,
    ObjectProfileContourSet, ObjectProfileEndsSet, ObjectProfileGuideSet, ObjectProfileOrientationSet,
    ObjectProfileSectionSet, ObjectSweepEndsSet, ObjectSweepOrientationSet, ObjectSweepScaleSet, ObjectSweepTwistSet,
    ObjectToolSet, Session,
};
use model::{
    ClassCode, Contour, ContourEditError, ContourSegment, ContourSegmentId, EndCut, EndTreatment, Geometry, Id, ItemId,
    Loft, MAX_BANDS, MAX_CUT_MILLIDEGREES, MAX_POLYGON_SIDES, MAX_PRIMITIVE_SIZE, MAX_SEGMENTS, MAX_SWEEP_SCALE,
    MAX_SWEEP_TANGENT_MILLIDEGREES, MAX_SWEEP_TWIST_MILLIDEGREES, MIN_BANDS, MIN_POLYGON_SIDES, MIN_PRIMITIVE_SIZE,
    MIN_SEGMENTS, MIN_SWEEP_SCALE, NodeQuery, Path, PathShape, Primitive, PrimitiveShape, ProfileEnds, ProfileGuide,
    ProfileMember, Project, SectionPlacement, Sweep, SweepEnd, SweepEnds,
};
use text::{Lang, Message};
use units::{Degrees, Length};

use crate::command::{dispatch, dispatch_in, json};
use crate::form;
use crate::mesh_edit::{MeshEdit, MeshElement};
use crate::scrub::{self, CommitPolicy, Scrub};
use crate::theme;

/// What the object card asks the editor to do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ObjectAction {
    /// Nothing was pressed.
    #[default]
    None,
    /// Enter or leave sub-object editing.
    Toggle,
    /// Switch between vertex and face selection.
    Element(MeshElement),
    /// Enter contour editing on this constructive object or path.
    StartContour,
}

/// Most selected vertices the card lists with their positions; the count covers the rest.
const MAX_LISTED_VERTICES: usize = 12;

/// Persistent state of the object card.
#[derive(Debug, Default)]
pub(crate) struct ObjectCard {
    contour_draft: Option<ContourDraft>,
    primitive_draft: Option<PrimitiveDraft>,
    profile_draft: Option<ProfileDraft>,
    figure_draft: Option<FigureDraft>,
    height_draft: Option<HeightDraft>,
    confirm_collapse: bool,
    error: Option<String>,
    /// The object whose per-selection resets last ran, so a new selection starts clean.
    draft_object: Option<Id>,
}

/// Text being edited and the contour it was read from.
///
/// `base` detects a change made elsewhere, for example by undo: the card re-reads the document
/// instead of letting stale text overwrite a restored contour.
#[derive(Clone, Debug)]
struct ContourDraft {
    object: Id,
    base: Option<Contour>,
    text: String,
}

impl ContourDraft {
    fn new(object: Id, contour: Option<&Contour>) -> Self {
        Self { object, base: contour.cloned(), text: contour.map(format_contour).unwrap_or_default() }
    }
}

/// The numbers of one primitive parameter and the primitive they were read from.
///
/// `base` plays the same role as in [`ContourDraft`]: an edit made elsewhere — by undo, or by a
/// gizmo — re-reads the document instead of leaving a stale number in the field.
#[derive(Clone, Debug)]
struct PrimitiveDraft {
    object: Id,
    base: PrimitiveShape,
    fields: PrimitiveFields,
}

/// The extrusion height of a constructive body, and the height it was read from.
///
/// A body's profile has its own dimensions (a rectangle's sides, a circle's radius) and this is the
/// third number it was swept by, so the card can change the box a body cell drew without starting the
/// pull again. `base` detects an edit made elsewhere — by undo, a grip or the pull — the same way the
/// other drafts do.
#[derive(Clone, Copy, Debug)]
struct HeightDraft {
    object: Id,
    base: Length,
    millimetres: f64,
}

/// The parameter fields as the numbers the shared field edits, one per editable dimension.
///
/// The lengths are millimetres and the counts whole numbers, because that is what a scrub moves;
/// the document keeps [`Length`], and the card converts at the command edge.
#[derive(Clone, Debug, Default, PartialEq)]
struct PrimitiveFields {
    radius: f64,
    /// The top circle of a cone; zero is the sharp cone, not an empty field.
    top_radius: f64,
    /// The height a cone rises by from its base circle.
    height: f64,
    segments: u32,
    bands: u32,
}

impl PrimitiveFields {
    fn read(shape: PrimitiveShape) -> Self {
        let mut fields = Self::default();
        match shape {
            PrimitiveShape::Sphere(sphere) => {
                fields.radius = sphere.radius().millimetres_f64();
                fields.segments = sphere.segments();
                fields.bands = sphere.bands();
            }
            PrimitiveShape::Cone(cone) => {
                fields.radius = cone.base_radius().millimetres_f64();
                fields.top_radius = cone.top_radius().millimetres_f64();
                fields.height = cone.height().millimetres_f64();
                fields.segments = cone.segments();
            }
        }
        fields
    }
}

impl PrimitiveDraft {
    fn new(object: Id, base: PrimitiveShape) -> Self {
        Self { object, base, fields: PrimitiveFields::read(base) }
    }

    /// The primitive the fields describe, or a readable reason they do not.
    ///
    /// The shape comes from `base`, so a field that belongs to another shape is never invented: a
    /// sphere has a radius, its sides and its bands, and the box and cylinder fields left with the
    /// shapes the body cells draw (ADR 0138).
    fn parse(&self, lang: Lang) -> Result<PrimitiveShape, String> {
        let length = |value: f64| {
            scrub::millimetres(value)
                .ok_or_else(|| Message::PrimitiveRefused.with(lang, [Message::LengthErrorOutOfRange.text(lang)]))
        };
        let shape = match self.base {
            PrimitiveShape::Sphere(_) => {
                Primitive::sphere(length(self.fields.radius)?, self.fields.segments, self.fields.bands)
            }
            PrimitiveShape::Cone(_) => Primitive::cone(
                length(self.fields.radius)?,
                length(self.fields.top_radius)?,
                length(self.fields.height)?,
                self.fields.segments,
            ),
        };
        shape.map(|body| body.base()).map_err(|error| Message::PrimitiveRefused.with(lang, [error.to_string()]))
    }
}

/// Which guide form the profile card is editing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProfileGuideKind {
    Straight,
    Bent,
}

/// Which cut the profile card puts on one end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProfileCutKind {
    None,
    Width,
    Height,
}

/// One accepted profile edit and the command that stores it.
#[derive(Clone, Debug, PartialEq)]
enum ProfileEdit {
    Guide(ProfileGuide),
    Section(SectionPlacement),
    Orientation(Degrees),
    Contour { section: Option<Path>, record: Option<ItemId> },
    Ends(ProfileEnds),
}

/// The numbers of one profile member and the record they were read from.
///
/// `base` plays the same role as in [`PrimitiveDraft`]: an edit made elsewhere — by undo, or by a
/// command from the palette — re-reads the document instead of leaving stale numbers in the fields.
#[derive(Clone, Debug)]
struct ProfileDraft {
    object: Id,
    base: ProfileMember,
    guide_kind: ProfileGuideKind,
    length_x: f64,
    length_y: f64,
    radius: f64,
    mirror_x: bool,
    mirror_y: bool,
    turn: f64,
    offset_x: f64,
    offset_y: f64,
    orientation: f64,
    start_trim: f64,
    end_trim: f64,
    start_cut: ProfileCutKind,
    start_angle: f64,
    end_cut: ProfileCutKind,
    end_angle: f64,
    section_filter: String,
}

impl ProfileCutKind {
    fn of(cut: EndCut) -> Self {
        match cut {
            EndCut::None => Self::None,
            EndCut::Width { .. } => Self::Width,
            EndCut::Height { .. } => Self::Height,
        }
    }
}

impl ProfileDraft {
    fn new(object: Id, member: &ProfileMember) -> Self {
        let guide = member.guide();
        let guide_kind = if guide.is_straight() { ProfileGuideKind::Straight } else { ProfileGuideKind::Bent };
        let (length_x, length_y, radius) = match guide {
            ProfileGuide::Straight { length } => (length.millimetres_f64(), 0.0, 0.0),
            ProfileGuide::Bent { length_x, length_y, radius } => {
                (length_x.millimetres_f64(), length_y.millimetres_f64(), radius.millimetres_f64())
            }
        };
        let placement = member.placement();
        let ends = member.ends();
        let cut_of = |cut: EndCut| (ProfileCutKind::of(cut), cut.angle().map_or(0.0, |angle| angle.degrees_f64()));
        let (start_cut, start_angle) = cut_of(ends.start.cut);
        let (end_cut, end_angle) = cut_of(ends.end.cut);
        Self {
            object,
            base: member.clone(),
            guide_kind,
            length_x,
            length_y,
            radius,
            mirror_x: placement.mirror_x,
            mirror_y: placement.mirror_y,
            turn: placement.turn.degrees_f64(),
            offset_x: placement.offset_x.millimetres_f64(),
            offset_y: placement.offset_y.millimetres_f64(),
            orientation: member.orientation().degrees_f64(),
            start_trim: ends.start.trim.millimetres_f64(),
            end_trim: ends.end.trim.millimetres_f64(),
            start_cut,
            end_cut,
            start_angle,
            end_angle,
            section_filter: String::new(),
        }
    }

    fn parse_guide(&self, lang: Lang) -> Result<ProfileGuide, String> {
        let refused = |text: String| Message::ProfileRefused.with(lang, [text]);
        let length = |value: f64| {
            scrub::millimetres(value).ok_or_else(|| refused(Message::LengthErrorOutOfRange.text(lang).to_owned()))
        };
        let guide = match self.guide_kind {
            ProfileGuideKind::Straight => ProfileGuide::straight(length(self.length_x)?),
            ProfileGuideKind::Bent => {
                ProfileGuide::bent(length(self.length_x)?, length(self.length_y)?, length(self.radius)?)
            }
        };
        guide.map_err(|error| refused(error.to_string()))
    }

    fn parse_section(&self, _lang: Lang) -> Result<SectionPlacement, String> {
        let length =
            |value: f64| scrub::millimetres(value).ok_or(Message::LengthErrorOutOfRange.text(Lang::En).to_owned());
        let turn = scrub::degrees(self.turn).ok_or(Message::LengthErrorOutOfRange.text(Lang::En).to_owned())?;
        Ok(SectionPlacement {
            mirror_x: self.mirror_x,
            mirror_y: self.mirror_y,
            turn,
            offset_x: length(self.offset_x)?,
            offset_y: length(self.offset_y)?,
        })
    }

    fn parse_orientation(&self, lang: Lang) -> Result<Degrees, String> {
        let refused = |text: String| Message::ProfileRefused.with(lang, [text]);
        let limit = MAX_CUT_MILLIDEGREES as f64 / 1000.0;
        if !self.orientation.is_finite() || self.orientation.abs() > limit {
            return Err(refused(Message::LengthErrorOutOfRange.text(lang).to_owned()));
        }
        scrub::degrees(self.orientation).ok_or_else(|| refused(Message::LengthErrorOutOfRange.text(lang).to_owned()))
    }

    fn parse_ends(&self, lang: Lang) -> Result<ProfileEnds, String> {
        let refused = |text: String| Message::ProfileRefused.with(lang, [text]);
        let length = |value: f64| {
            scrub::millimetres(value).ok_or_else(|| refused(Message::LengthErrorOutOfRange.text(lang).to_owned()))
        };
        let cut = |kind: ProfileCutKind, angle: f64| -> Result<EndCut, String> {
            let angle =
                scrub::degrees(angle).ok_or_else(|| refused(Message::LengthErrorOutOfRange.text(lang).to_owned()))?;
            Ok(match kind {
                ProfileCutKind::None => EndCut::None,
                ProfileCutKind::Width => EndCut::Width { angle },
                ProfileCutKind::Height => EndCut::Height { angle },
            })
        };
        Ok(ProfileEnds {
            start: EndTreatment { trim: length(self.start_trim)?, cut: cut(self.start_cut, self.start_angle)? },
            end: EndTreatment { trim: length(self.end_trim)?, cut: cut(self.end_cut, self.end_angle)? },
        })
    }
}

/// What the profile section reported this frame: accepted edits and any refusal.
#[derive(Debug, Default)]
struct ProfileFrame {
    edits: Vec<(ProfileEdit, Option<EditScope>)>,
    cancelled: Vec<EditScope>,
    refused: Option<String>,
}

/// One accepted edit of a sweep body's parameters (F3, ADR 0358).
#[derive(Clone, Copy, Debug, PartialEq)]
enum SweepEdit {
    /// The fixed angle of the section plane to the guide tangent.
    Orientation(Degrees),
    /// The treatment of the two ends.
    Ends(SweepEnds),
    /// One station's section scale, in permille.
    Scale { station: usize, scale: u32 },
    /// One station's twist about the guide tangent.
    Twist { station: usize, twist: Degrees },
}

/// What the sweep section reported this frame: accepted edits and any refusal.
#[derive(Debug, Default)]
struct SweepFrame {
    edits: Vec<(SweepEdit, Option<EditScope>)>,
    cancelled: Vec<EditScope>,
    refused: Option<String>,
}

impl SweepFrame {
    /// Folds one field's outcome in and answers whether it committed, with its undo scope.
    fn absorb(&mut self, report: FieldReport, lang: Lang) -> (bool, Option<EditScope>) {
        let FieldReport { committed, scope, cancelled, refused } = report;
        self.cancelled.extend(cancelled);
        if let Some(message) = refused {
            self.refused = Some(message.text(lang).to_owned());
        }
        (committed, scope)
    }
}

/// One accepted edit of a loft body's ordered sections or end closures (F2, ADR 0360).
#[derive(Clone, Debug, PartialEq)]
enum LoftEdit {
    /// The treatment of the two ends.
    Ends(SweepEnds),
    /// Removes the section at this index.
    Remove(usize),
    /// Reorders the sections by a full permutation of their indices.
    Reorder(Vec<usize>),
}

/// What the loft section reported this frame: accepted edits and any refusal.
#[derive(Debug, Default)]
struct LoftFrame {
    edits: Vec<(LoftEdit, Option<EditScope>)>,
    cancelled: Vec<EditScope>,
    refused: Option<String>,
}

/// A compact row action at the 24 pt target floor, with a hint that still answers when disabled.
fn card_row_button(ui: &mut Ui, label: &str, enabled: bool, hint: Message, lang: Lang) -> bool {
    let response = ui.add_enabled(enabled, egui::Button::new(label).min_size(egui::vec2(24.0, 24.0)));
    let response = if enabled {
        response.on_hover_text(hint.text(lang))
    } else {
        response.on_disabled_hover_text(hint.text(lang))
    };
    response.clicked()
}

/// The figure a path was drawn as, and the fields the card exposes for it.
///
/// A tagged figure stores its own constraint set rather than a dimension (ADR 0073), so the fields
/// are read back from the geometry and written through the same setters the grips use. An untagged
/// path has fields only when it is a single arc, the one figure whose radius and end angle a card
/// can name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FigureKind {
    /// A closed circle of four quarter arcs.
    Circle,
    /// A closed rectangle.
    Rectangle,
    /// A closed regular polygon.
    Polygon,
    /// One arc segment, named by its id.
    Arc(ContourSegmentId),
}

impl FigureKind {
    /// The figure `path` carries, when the card has fields for it.
    fn of(path: &Path) -> Option<Self> {
        match path.shape() {
            Some(PathShape::Circle) => Some(Self::Circle),
            Some(PathShape::Rectangle) => Some(Self::Rectangle),
            Some(PathShape::RegularPolygon) => Some(Self::Polygon),
            None => {
                let [entry] = path.entries() else {
                    return None;
                };
                matches!(entry.segment(), ContourSegment::Arc { .. }).then_some(Self::Arc(entry.id()))
            }
        }
    }
}

/// The numbers of one figure and the path they were read from.
///
/// `base` plays the same role as in [`PrimitiveDraft`]: an edit made elsewhere — by undo, or by the
/// viewport — re-reads the document instead of leaving a stale number in the field.
#[derive(Clone, Debug)]
struct FigureDraft {
    object: Id,
    base: Path,
    kind: FigureKind,
    fields: FigureFields,
}

/// The figure fields as the numbers the shared field edits, one per dimension the figure has.
///
/// The lengths are millimetres and the angle is degrees, because that is what a scrub moves; the
/// document keeps [`Length`] and [`units::Degrees`], and the card converts once, when a
/// field hands its number over.
#[derive(Clone, Debug, Default, PartialEq)]
struct FigureFields {
    radius: f64,
    width: f64,
    height: f64,
    sides: u32,
    end_angle: f64,
}

impl FigureFields {
    /// Reads the fields the figure has from its own constraint frame.
    fn read(kind: FigureKind, path: &Path) -> Result<Self, String> {
        let mut fields = Self::default();
        match kind {
            FigureKind::Circle => {
                fields.radius =
                    path.circle_frame().map_err(|error| figure_error(error, Lang::En))?.radius.millimetres_f64()
            }
            FigureKind::Rectangle => {
                let frame = path.rectangle_frame().map_err(|error| figure_error(error, Lang::En))?;
                fields.width = frame.width.millimetres_f64();
                fields.height = frame.height.millimetres_f64();
            }
            FigureKind::Polygon => {
                let frame = path.polygon_frame().map_err(|error| figure_error(error, Lang::En))?;
                fields.sides = u32::try_from(frame.corners.len())
                    .map_err(|_| figure_error(ContourEditError::InvalidValue, Lang::En))?;
                fields.radius = frame.radius.millimetres_f64();
            }
            FigureKind::Arc(segment) => {
                let frame = path.arc_frame(segment).map_err(|error| figure_error(error, Lang::En))?;
                fields.radius = frame.radius.millimetres_f64();
                fields.end_angle = frame.end_angle().map_err(|error| figure_error(error, Lang::En))?.degrees_f64();
            }
        }
        Ok(fields)
    }
}

impl FigureDraft {
    fn new(object: Id, path: &Path, kind: FigureKind) -> Result<Self, String> {
        Ok(Self { object, base: path.clone(), kind, fields: FigureFields::read(kind, path)? })
    }

    /// The path the fields describe, or a readable reason they do not.
    ///
    /// Each setter keeps the shape tag and the ids of the segments it does not re-cut, so applying
    /// one field leaves the figure what it was. The card converts the field's millimetres and
    /// degrees to document units here, once, at the command edge.
    fn parse(&self, lang: Lang) -> Result<Path, String> {
        let mut path = self.base.clone();
        let length =
            |value: f64| scrub::millimetres(value).ok_or_else(|| figure_error(ContourEditError::InvalidValue, lang));
        match self.kind {
            FigureKind::Circle => {
                let radius = length(self.fields.radius)?;
                if radius != path.circle_frame().map_err(|error| figure_error(error, Lang::En))?.radius {
                    path = path.set_circle_radius(radius).map_err(|error| figure_error(error, Lang::En))?;
                }
            }
            FigureKind::Rectangle => {
                let width = length(self.fields.width)?;
                let height = length(self.fields.height)?;
                let frame = path.rectangle_frame().map_err(|error| figure_error(error, Lang::En))?;
                if width != frame.width {
                    path = path.set_rectangle_width(width).map_err(|error| figure_error(error, Lang::En))?;
                }
                if height != frame.height {
                    path = path.set_rectangle_height(height).map_err(|error| figure_error(error, Lang::En))?;
                }
            }
            FigureKind::Polygon => {
                let sides = self.fields.sides;
                let radius = length(self.fields.radius)?;
                let frame = path.polygon_frame().map_err(|error| figure_error(error, Lang::En))?;
                if usize::try_from(sides).ok() != Some(frame.corners.len()) {
                    path = path.set_polygon_sides(sides).map_err(|error| figure_error(error, Lang::En))?;
                }
                let current = path.polygon_frame().map_err(|error| figure_error(error, Lang::En))?.radius;
                if radius != current {
                    path = path.set_polygon_radius(radius).map_err(|error| figure_error(error, Lang::En))?;
                }
            }
            FigureKind::Arc(segment) => {
                let radius = length(self.fields.radius)?;
                let angle = scrub::degrees(self.fields.end_angle)
                    .ok_or_else(|| figure_error(ContourEditError::InvalidValue, lang))?;
                let frame = path.arc_frame(segment).map_err(|error| figure_error(error, Lang::En))?;
                if radius != frame.radius {
                    path = path.set_arc_radius(segment, radius).map_err(|error| figure_error(error, Lang::En))?;
                }
                let current = path
                    .arc_frame(segment)
                    .map_err(|error| figure_error(error, Lang::En))?
                    .end_angle()
                    .map_err(|error| figure_error(error, Lang::En))?;
                if angle != current {
                    path = path.set_arc_end_angle(segment, angle).map_err(|error| figure_error(error, Lang::En))?;
                }
            }
        }
        Ok(path)
    }
}

fn figure_error(error: ContourEditError, lang: Lang) -> String {
    Message::FigureRefused.with(lang, [error.to_string()])
}

/// A constructive body whose plain profile and single sweep make it a named Box or Cylinder alias.
///
/// The payload stays `Geometry::Constructive` (ADR 0138): a rectangle extruded once reads as Box, a
/// circle or regular polygon extruded once reads as Cylinder, and any hole, second feature or boolean
/// step leaves the alias so the card shows the general constructive body again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AliasKind {
    /// A plain rectangle swept on Z.
    Box,
    /// A plain circle or regular polygon swept on Z.
    Cylinder,
}

impl AliasKind {
    /// Whether a constructive body is a plain one-sweep Box or Cylinder.
    fn of(constructive: &model::Constructive) -> Option<Self> {
        if !constructive.holes().is_empty() || constructive.features().len() != 1 {
            return None;
        }
        if !matches!(constructive.features().first(), Some(model::Feature::Extrude(_))) {
            return None;
        }
        match constructive.path().shape() {
            Some(PathShape::Rectangle) => Some(Self::Box),
            Some(PathShape::Circle) | Some(PathShape::RegularPolygon) => Some(Self::Cylinder),
            _ => None,
        }
    }

    /// The word the card's head and measure line print for the alias.
    const fn label(self) -> Message {
        match self {
            Self::Box => Message::ToolBox,
            Self::Cylinder => Message::ToolCylinder,
        }
    }
}

/// The Box or Cylinder word a plain constructive body presents as, when it is one.
///
/// The card uses the same decision for its badge and fields, and the status bar reads it so the
/// selected-node readout names the same shape as the card (V7, ADR 0141 amendment).
pub fn alias_label(constructive: &model::Constructive) -> Option<Message> {
    AliasKind::of(constructive).map(AliasKind::label)
}

/// What the card reports about one object, owned so no document borrow outlives the frame.
#[derive(Clone, Debug, PartialEq)]
struct ObjectSummary {
    kind: Message,
    is_mesh: bool,
    vertices: usize,
    faces: usize,
    contour: Option<Contour>,
    path: Option<Path>,
    height: Option<Length>,
    /// The parameters a primitive body is built from; its steps are drawn by `boolean_rows`.
    primitive: Option<PrimitiveShape>,
    /// The profile member record, when the payload is one.
    profile: Option<ProfileMember>,
    /// The sweep feature of a swept constructive body (F3), when the body is one.
    sweep: Option<Sweep>,
    /// The loft feature of a lofted constructive body (F2), when the body is one.
    loft: Option<Loft>,
    /// The Box or Cylinder alias a plain constructive body presents as, when it is one.
    alias: Option<AliasKind>,
}

fn object_summary(project: &Project, id: Id) -> Option<ObjectSummary> {
    let object = project.object(id)?;
    match object.geometry() {
        Geometry::Mesh(mesh) => Some(ObjectSummary {
            kind: Message::PrimitiveBadgeMesh,
            is_mesh: true,
            vertices: mesh.as_mesh().positions().len(),
            faces: mesh.as_mesh().faces().len(),
            contour: None,
            path: None,
            height: None,
            primitive: None,
            profile: None,
            sweep: None,
            loft: None,
            alias: None,
        }),
        Geometry::Primitive(primitive) => Some(ObjectSummary {
            kind: Message::PrimitiveBadgePrimitive,
            is_mesh: false,
            vertices: primitive.vertex_count(),
            faces: primitive.face_count(),
            contour: None,
            path: None,
            height: None,
            primitive: Some(primitive.base()),
            profile: None,
            sweep: None,
            loft: None,
            alias: None,
        }),
        Geometry::Constructive(constructive) => {
            let alias = AliasKind::of(constructive);
            Some(ObjectSummary {
                kind: if alias.is_some() {
                    Message::PrimitiveBadgePrimitive
                } else {
                    Message::PrimitiveBadgeConstructive
                },
                is_mesh: false,
                vertices: 0,
                faces: 0,
                contour: constructive.contour().ok(),
                path: Some(constructive.path().clone()),
                height: constructive.height(),
                primitive: None,
                profile: None,
                sweep: constructive.sweep_feature().cloned(),
                loft: constructive.loft_feature().cloned(),
                alias,
            })
        }
        Geometry::Path(path) => Some(ObjectSummary {
            kind: Message::PrimitiveBadgePath,
            is_mesh: false,
            vertices: 0,
            faces: 0,
            contour: None,
            path: Some(path.clone()),
            height: None,
            primitive: None,
            profile: None,
            sweep: None,
            loft: None,
            alias: None,
        }),
        // A set has no single ring to reshape and no solid to measure: it is the drawing a contour
        // boolean left, and the card names it rather than inventing a shape (G3).
        Geometry::Contours(_) => Some(ObjectSummary {
            kind: Message::PrimitiveBadgeContours,
            is_mesh: false,
            vertices: 0,
            faces: 0,
            contour: None,
            path: None,
            height: None,
            primitive: None,
            profile: None,
            sweep: None,
            loft: None,
            alias: None,
        }),
        Geometry::Profile(member) => Some(ObjectSummary {
            kind: Message::PrimitiveBadgeProfile,
            is_mesh: false,
            vertices: 0,
            faces: 0,
            contour: None,
            path: None,
            height: None,
            primitive: None,
            profile: Some(member.clone()),
            sweep: None,
            loft: None,
            alias: None,
        }),
    }
}

/// The interface's name for a primitive shape.
fn primitive_kind_label(kind: model::PrimitiveKind) -> Message {
    match kind {
        model::PrimitiveKind::Sphere => Message::ToolSphere,
        model::PrimitiveKind::Cone => Message::ToolCone,
    }
}

/// Whether the viewport contour edit mode can reshape this object.
///
/// A constructive object stores a ring and a path stores a chain; a mesh or a primitive stores
/// neither.
fn offers_contour_edit(summary: &ObjectSummary) -> bool {
    summary.contour.is_some() || summary.path.is_some()
}

/// What separates the measures on the head's one line.
///
/// A middle dot is punctuation between two numbers, not a word a translator would change.
const MEASURE_SEPARATOR: &str = " · ";

/// The measures of one object on one line: its shape, and what it is built from.
///
/// Nothing here is editable — every number the card can change is drawn as a field below — so the
/// line never repeats a field.
fn measure_line(summary: &ObjectSummary, lang: Lang) -> String {
    let mut parts = Vec::new();
    if let Some(primitive) = &summary.primitive {
        parts.push(primitive_kind_label(primitive.kind()).text(lang).to_owned());
    }
    if let Some(profile) = &summary.profile {
        let form = if profile.guide().is_straight() { Message::ProfileStraight } else { Message::ProfileBent };
        parts.push(form.text(lang).to_owned());
        parts.push(Message::LengthField.with(lang, [profile.developed_length()]));
    }
    if let Some(alias) = summary.alias {
        parts.push(alias.label().text(lang).to_owned());
    } else if let Some(contour) = &summary.contour {
        parts.push(Message::ContourSegmentsCount.with(lang, [contour.segments().len()]));
        let arcs = contour.segments().filter(|segment| segment.is_arc()).count();
        if arcs > 0 {
            parts.push(Message::ArcsCount.with(lang, [arcs]));
        }
        if let Some(height) = summary.height {
            parts.push(Message::HeightRow.with(lang, [height]));
        }
    } else if let Some(path) = &summary.path {
        parts.push(Message::PathSegmentsCount.with(lang, [path.segments().len()]));
        let arcs = path.segments().filter(|segment| segment.is_arc()).count();
        if arcs > 0 {
            parts.push(Message::ArcsCount.with(lang, [arcs]));
        }
        parts.push(if path.is_closed() { Message::ClosedChain } else { Message::OpenChain }.text(lang).to_owned());
    } else {
        parts.push(Message::VerticesCount.with(lang, [summary.vertices]));
        parts.push(Message::FacesCount.with(lang, [summary.faces]));
    }
    parts.join(MEASURE_SEPARATOR)
}

/// The sentence that says what the document keeps for this kind of object.
fn source_truth(summary: &ObjectSummary) -> Message {
    if summary.profile.is_some() {
        Message::ProfileSourceTruth
    } else if summary.loft.is_some() {
        Message::LoftSourceTruth
    } else if summary.sweep.is_some() {
        Message::SweepSourceTruth
    } else if summary.primitive.is_some() || summary.alias.is_some() {
        Message::PrimitiveSourceTruth
    } else if summary.contour.is_some() {
        Message::ContourSourceTruth
    } else if summary.path.is_some() {
        Message::PathSourceTruth
    } else {
        Message::MeshSourceTruth
    }
}

impl ObjectCard {
    /// Draws the card for the selected object and dispatches accepted edits.
    ///
    /// Returns what the user asked to do with sub-object or contour editing; the editor owns both
    /// modes. `contour_editing` tells the card that this object is already being reshaped in the
    /// viewport, so it shows the state instead of the entry button.
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        session: &mut Session,
        object_id: Id,
        mesh_edit: Option<&MeshEdit>,
        contour_editing: bool,
        single_selection: bool,
    ) -> ObjectAction {
        let lang = crate::language(ui.ctx());
        let Some(summary) = object_summary(session.project(), object_id) else {
            self.contour_draft = None;
            self.confirm_collapse = false;
            self.error = None;
            ui.label(Message::SelectNodeInTree.text(lang));
            return ObjectAction::None;
        };
        // One token per frame for the number fields: the edit that takes it is one undo entry.
        let fresh = session.edit_scope();
        if self.draft_object != Some(object_id) {
            self.error = None;
            self.confirm_collapse = false;
            self.contour_draft = None;
            self.primitive_draft = None;
            self.profile_draft = None;
            self.figure_draft = None;
            self.draft_object = Some(object_id);
        }
        // A question about one object is void as soon as the selection is no longer that one.
        if !single_selection {
            self.confirm_collapse = false;
        }
        let is_constructive = summary.contour.is_some();
        if !is_constructive {
            self.contour_draft = None;
        } else if self
            .contour_draft
            .as_ref()
            .is_none_or(|draft| draft.object != object_id || draft.base != summary.contour)
        {
            self.contour_draft = Some(ContourDraft::new(object_id, summary.contour.as_ref()));
        }
        if let Some(primitive) = &summary.primitive {
            if self.primitive_draft.as_ref().is_none_or(|draft| draft.object != object_id || draft.base != *primitive) {
                self.primitive_draft = Some(PrimitiveDraft::new(object_id, *primitive));
            }
        } else {
            self.primitive_draft = None;
        }
        if let Some(profile) = &summary.profile {
            if self.profile_draft.as_ref().is_none_or(|draft| draft.object != object_id || draft.base != *profile) {
                self.profile_draft = Some(ProfileDraft::new(object_id, profile));
            }
        } else {
            self.profile_draft = None;
        }
        self.sync_figure_draft(object_id, &summary);
        self.sync_height_draft(object_id, &summary);

        // One reading order, top to bottom: which object this is and what it measures, the numbers
        // this kind of geometry can be edited by, one row of actions, and the detail of a mode that
        // runs (ADR 0116). No block carries a header: the card is short enough that a fold only
        // hides the fields a person came for.
        Self::head(ui, &summary, single_selection);
        // The cutaway toggle follows the head and precedes the finish rows (U211): the viewport
        // hides this body from its outer side while the final render keeps it for its light.
        if single_selection && let Some(error) = crate::cutaway_row::row(ui, session, object_id) {
            self.error = Some(error);
        }
        // The record every surface of the body wears stands between the head and the numbers: the
        // catalogue material is the panel card's row, this one is the render's, and assigning it is
        // one command and one undo entry (ADR 0245, U129).
        // A profile shows its finishes in its own third group — the class purpose and the render
        // record — so the generic slot row is drawn only for the objects that have no Profile
        // section (N44).
        if summary.profile.is_none() {
            let (slot, finish) = session
                .project()
                .object(object_id)
                .map_or((None, None), |object| (object.render_material(), object.render_finish()));
            if let Some(material) = crate::material_slot::row(ui, session, object_id, slot)
                && let Ok(params) = json(&NodeMaterialSet { node: object_id, material, finish: material.and(finish) })
            {
                self.error = dispatch(session, NODE_MATERIAL_SET_ID, &params).err();
            }
        }
        let placed = crate::decor_mapping::section(
            ui,
            session,
            object_id,
            session.project().object(object_id).and_then(|object| object.decor()),
            fresh,
        );
        if let Some(scope) = placed.cancelled {
            session.cancel_edit(scope);
        }
        if let Some(error) = placed.error {
            self.error = Some(error);
        }
        if let Some(edit) = placed.edit
            && let Err(error) = crate::decor_mapping::run(session, object_id, edit)
        {
            self.error = Some(error);
        }
        let (figure_result, figure_report) = self.figure_fields(ui, &summary, contour_editing, fresh);
        let (height_result, height_report) = self.height_field(ui, &summary, contour_editing, fresh);
        // The viewport owns the working copy while the mode is live; a number replacement or a
        // collapse would silently make that copy stale.
        let (primitive_result, primitive_report) = self.primitive_fields(ui, &summary, fresh);
        let profile_frame = self.profile_fields(ui, session, &summary, fresh);
        let sweep_frame = self.sweep_fields(ui, &summary, fresh);
        let loft_frame = self.loft_fields(ui, &summary, fresh);
        let contour_result =
            if contour_editing || self.figure_draft.is_some() { None } else { self.contour_text(ui, &summary) };
        let row = self.action_row(ui, object_id, &summary, mesh_edit, contour_editing, single_selection);
        let mut action = row.action;
        if let Some(edit) = mesh_edit.filter(|edit| edit.object() == object_id)
            && let Some(element) = self.mesh_detail(ui, session, object_id, edit)
        {
            action = ObjectAction::Element(element);
        }
        let (collapse, cancel) = (row.collapse, row.cancel);
        let marked = self.tool_mark_row(ui, session, object_id);
        let removed = self.boolean_rows(ui, session, object_id);

        // A field that refused its typed text kept its number: the box is red, the card says why.
        if let Some(message) = figure_report.refused.or(primitive_report.refused).or(height_report.refused) {
            self.error = Some(message.text(lang).to_owned());
        }
        for scope in figure_report
            .cancelled
            .iter()
            .chain(primitive_report.cancelled.iter())
            .chain(height_report.cancelled.iter())
        {
            session.cancel_edit(*scope);
        }
        if let Some(result) = figure_result {
            match result.and_then(|path| replace_path(session, object_id, path, figure_report.scope)) {
                Ok(()) => self.error = None,
                Err(error) => {
                    self.error = Some(error);
                    self.figure_draft = None;
                }
            }
            ui.ctx().request_repaint();
            return action;
        }
        if let Some(result) = primitive_result {
            match result.and_then(|primitive| replace_primitive(session, object_id, primitive, primitive_report.scope))
            {
                Ok(()) => self.error = None,
                Err(error) => {
                    self.error = Some(error);
                    self.primitive_draft = None;
                }
            }
            ui.ctx().request_repaint();
            return action;
        }
        if let Some(result) = height_result {
            match result.and_then(|height| replace_body_height(session, object_id, height, height_report.scope)) {
                Ok(()) => self.error = None,
                Err(error) => self.error = Some(error),
            }
            ui.ctx().request_repaint();
            return action;
        }
        if !profile_frame.edits.is_empty() || profile_frame.refused.is_some() {
            for scope in &profile_frame.cancelled {
                session.cancel_edit(*scope);
            }
            if let Some(message) = profile_frame.refused {
                self.error = Some(message);
            }
            for (edit, scope) in profile_frame.edits {
                match replace_profile(session, object_id, edit, scope) {
                    Ok(()) => self.error = None,
                    Err(error) => self.error = Some(error),
                }
            }
            ui.ctx().request_repaint();
            return action;
        }
        if !sweep_frame.edits.is_empty() || sweep_frame.refused.is_some() {
            for scope in &sweep_frame.cancelled {
                session.cancel_edit(*scope);
            }
            if let Some(message) = sweep_frame.refused {
                self.error = Some(message);
            }
            for (edit, scope) in sweep_frame.edits {
                match replace_sweep(session, object_id, edit, scope) {
                    Ok(()) => self.error = None,
                    Err(error) => self.error = Some(error),
                }
            }
            ui.ctx().request_repaint();
            return action;
        }
        if !loft_frame.edits.is_empty() || loft_frame.refused.is_some() {
            for scope in &loft_frame.cancelled {
                session.cancel_edit(*scope);
            }
            if let Some(message) = loft_frame.refused {
                self.error = Some(message);
            }
            for (edit, scope) in loft_frame.edits {
                match replace_loft(session, object_id, edit, scope) {
                    Ok(()) => self.error = None,
                    Err(error) => self.error = Some(error),
                }
            }
            ui.ctx().request_repaint();
            return action;
        }
        if let Some(result) = contour_result {
            match result.and_then(|contour| replace_contour(session, object_id, contour)) {
                Ok(()) => {
                    self.error = None;
                    self.contour_draft = None;
                }
                Err(error) => self.error = Some(error),
            }
            ui.ctx().request_repaint();
            return action;
        }
        if let Some(tool) = marked {
            match mark_tool(session, object_id, tool) {
                Ok(()) => self.error = None,
                Err(error) => self.error = Some(error),
            }
            ui.ctx().request_repaint();
            return action;
        }
        if let Some(index) = removed {
            match remove_boolean(session, object_id, index) {
                Ok(()) => self.error = None,
                Err(error) => self.error = Some(error),
            }
            ui.ctx().request_repaint();
            return action;
        }
        if let Some(tool) = marked {
            match mark_tool(session, object_id, tool) {
                Ok(()) => self.error = None,
                Err(error) => self.error = Some(error),
            }
            ui.ctx().request_repaint();
            return action;
        }
        if let Some(index) = removed {
            match remove_boolean(session, object_id, index) {
                Ok(()) => self.error = None,
                Err(error) => self.error = Some(error),
            }
            ui.ctx().request_repaint();
            return action;
        }
        if cancel {
            self.confirm_collapse = false;
        }
        if collapse {
            match collapse_object(session, object_id) {
                Ok(()) => {
                    self.error = None;
                    self.confirm_collapse = false;
                    self.contour_draft = None;
                    self.primitive_draft = None;
                    self.profile_draft = None;
                }
                Err(error) => self.error = Some(error),
            }
            ui.ctx().request_repaint();
        }

        if let Some(error) = &self.error {
            ui.separator();
            ui.colored_label(theme::danger(ui), error);
        }
        action
    }

    /// Draws the head of the card: what kind of object this is, its name and its measures.
    ///
    /// The badge, one measure line and one sentence say what the node is in three rows, which is
    /// what a header over the same facts cost on its own (ADR 0116).
    fn head(ui: &mut Ui, summary: &ObjectSummary, single_selection: bool) {
        let lang = crate::language(ui.ctx());
        ui.label(RichText::new(summary.kind.text(lang)).strong());
        ui.label(RichText::new(measure_line(summary, lang)).color(theme::text_dim(ui)));
        ui.label(RichText::new(source_truth(summary).text(lang)).color(theme::text_dim(ui)));
        if !single_selection {
            ui.label(Message::ObjectSelectSingle.text(lang));
        }
    }

    /// Keeps the figure draft in step with the path the document holds.
    ///
    /// The base path detects an edit made elsewhere — by undo, or by the viewport — so the fields
    /// never overwrite a restored figure with stale text.
    fn sync_figure_draft(&mut self, object: Id, summary: &ObjectSummary) {
        let Some(path) = &summary.path else {
            self.figure_draft = None;
            return;
        };
        let kind = FigureKind::of(path);
        let current = self
            .figure_draft
            .as_ref()
            .is_some_and(|draft| draft.object == object && draft.base == *path && Some(draft.kind) == kind);
        if !current {
            self.figure_draft = kind.and_then(|kind| FigureDraft::new(object, path, kind).ok());
        }
    }

    /// Draws the figure's own dimensions; returns the parsed path when a field handed its number over.
    ///
    /// Only the fields the figure has are shown: a circle a radius, a rectangle its width and
    /// height, a polygon its sides and radius, one arc its radius and end angle. While the viewport
    /// owns the working copy the fields are drawn disabled, so a card edit cannot make that copy
    /// stale and lose the drag the user is still making; the action row says why they are dead.
    fn figure_fields(
        &mut self,
        ui: &mut Ui,
        summary: &ObjectSummary,
        contour_editing: bool,
        fresh: EditScope,
    ) -> (Option<Result<Path, String>>, FieldReport) {
        let mut report = FieldReport::default();
        if summary.path.is_none() {
            return (None, report);
        }
        let lang = crate::language(ui.ctx());
        let Some(draft) = self.figure_draft.as_mut() else {
            return (None, report);
        };
        ui.separator();
        ui.add_enabled_ui(!contour_editing, |ui| match draft.kind {
            FigureKind::Circle => {
                report.absorb(length_row(ui, Message::FieldRadius.text(lang), &mut draft.fields.radius, fresh));
            }
            FigureKind::Rectangle => {
                // A body's base rectangle is the plan of a solid, so its second side is a depth and
                // the height below is the sweep; a flat drawing keeps the two sides it measures.
                let second = if summary.height.is_some() { Message::FieldDepth } else { Message::FieldHeight };
                report.absorb(length_row(ui, Message::FieldWidth.text(lang), &mut draft.fields.width, fresh));
                report.absorb(length_row(ui, second.text(lang), &mut draft.fields.height, fresh));
            }
            FigureKind::Polygon => {
                let cylinder = summary.alias == Some(AliasKind::Cylinder);
                if cylinder {
                    report.absorb(length_row(ui, Message::FieldRadius.text(lang), &mut draft.fields.radius, fresh));
                }
                report.absorb(count_row(
                    ui,
                    if cylinder { Message::FieldSegments } else { Message::FieldSides }.text(lang),
                    &mut draft.fields.sides,
                    MIN_POLYGON_SIDES..=MAX_POLYGON_SIDES,
                    fresh,
                ));
                if !cylinder {
                    report.absorb(length_row(ui, Message::FieldRadius.text(lang), &mut draft.fields.radius, fresh));
                }
            }
            FigureKind::Arc(_) => {
                report.absorb(length_row(ui, Message::FieldRadius.text(lang), &mut draft.fields.radius, fresh));
                report.absorb(angle_row(ui, Message::FieldEndAngle.text(lang), &mut draft.fields.end_angle, fresh));
            }
        });
        if !report.committed {
            return (None, report);
        }
        (Some(draft.parse(lang)), report)
    }

    /// Draws the mark that says this body is a tool, and the new mark when the box changed.
    ///
    /// A tool passes through parts — the placement guard and the drags let it — survives the boolean
    /// that spends an unmarked cutter, and may be applied again, which is what makes a cutter a
    /// shape a workshop owns (ADR 0197). The row is offered for every object, because a contour
    /// boolean reads the same mark to decide what it keeps.
    fn tool_mark_row(&mut self, ui: &mut Ui, session: &Session, object: Id) -> Option<bool> {
        let lang = crate::language(ui.ctx());
        let marked = session.project().object(object)?.is_tool();
        let mut next = marked;
        ui.separator();
        ui.checkbox(&mut next, Message::FieldTool.text(lang));
        (next != marked).then_some(next)
    }

    /// Draws the boolean steps of a body, one row each, and names the one the minus pressed.
    ///
    /// A step is a reference, not a copy: the row names the operation and the tool body, and
    /// removing the step leaves the tool in the tree where it still serves whatever names it next
    /// (W1). A body with no step draws nothing here, so the card of an extrusion is unchanged.
    /// Both kinds of body carry steps: a drawn body's history starts with the extrusion it grew
    /// from, so its steps begin at one, while a primitive's starts with its first step.
    fn boolean_rows(&mut self, ui: &mut Ui, session: &Session, object: Id) -> Option<usize> {
        let lang = crate::language(ui.ctx());
        let geometry = session.project().object(object)?.geometry();
        let steps: Vec<(usize, model::BooleanOp, &str)> = match geometry {
            Geometry::Constructive(body) => body
                .features()
                .iter()
                .enumerate()
                .filter_map(|(index, feature)| match feature {
                    model::Feature::Boolean(step) => Some((index, step.op(), step.tool().name())),
                    model::Feature::Extrude(_) | model::Feature::Sweep(_) | model::Feature::Loft(_) => None,
                })
                .collect(),
            Geometry::Primitive(body) => {
                body.steps().iter().enumerate().map(|(index, step)| (index, step.op(), step.tool().name())).collect()
            }
            Geometry::Mesh(_) | Geometry::Path(_) | Geometry::Contours(_) | Geometry::Profile(_) => return None,
        };
        if steps.is_empty() {
            return None;
        }
        let mut removed = None;
        ui.separator();
        for (index, operation, tool) in steps {
            let operation = match operation {
                model::BooleanOp::Union => Message::ToolUnion,
                model::BooleanOp::Difference => Message::ToolSubtract,
                model::BooleanOp::Intersection => Message::ToolIntersect,
            };
            // The step carries the cutter's name, so a body keeps saying what cut it after the
            // source was spent (ADR 0197).
            ui.horizontal(|ui| {
                ui.label(format!("{} \u{00b7} {tool}", operation.text(lang)));
                if ui.small_button("\u{2212}").on_hover_text(Message::CmdRemoveBoolean.text(lang)).clicked() {
                    removed = Some(index);
                }
            });
        }
        removed
    }

    /// Keeps the height draft in step with the extrusion the document holds.
    fn sync_height_draft(&mut self, object: Id, summary: &ObjectSummary) {
        let Some(height) = summary.height else {
            self.height_draft = None;
            return;
        };
        if self.height_draft.is_none_or(|draft| draft.object != object || draft.base != height) {
            self.height_draft = Some(HeightDraft { object, base: height, millimetres: height.millimetres_f64() });
        }
    }

    /// Draws the extrusion height of a constructive body; returns the parsed height when it committed.
    ///
    /// The profile's numbers sit above and this is the Z of the sweep: the third dimension a body has
    /// and the one number the ring cannot describe, so the box a body cell drew keeps every side
    /// editable on the card (ADR 0138). While the viewport owns the working copy the field is dead,
    /// because a height written under a live pull would move the body the user is still dragging.
    fn height_field(
        &mut self,
        ui: &mut Ui,
        summary: &ObjectSummary,
        contour_editing: bool,
        fresh: EditScope,
    ) -> (Option<Result<Length, String>>, FieldReport) {
        let mut report = FieldReport::default();
        if summary.height.is_none() {
            return (None, report);
        }
        let lang = crate::language(ui.ctx());
        let Some(draft) = self.height_draft.as_mut() else {
            return (None, report);
        };
        ui.add_enabled_ui(!contour_editing, |ui| {
            report.absorb(length_row(ui, Message::FieldHeight.text(lang), &mut draft.millimetres, fresh));
        });
        if !report.committed {
            return (None, report);
        }
        let height = scrub::millimetres(draft.millimetres);
        (Some(height.ok_or_else(|| Message::LengthErrorOutOfRange.text(lang).to_owned())), report)
    }

    /// Draws the Sweep section of a swept body — the tangent angle, the two end closures and one
    /// scale and twist row per station — and returns the edits its fields accepted this frame
    /// (F3, ADR 0358).
    fn sweep_fields(&mut self, ui: &mut Ui, summary: &ObjectSummary, fresh: EditScope) -> SweepFrame {
        let mut frame = SweepFrame::default();
        let Some(sweep) = &summary.sweep else {
            return frame;
        };
        let lang = crate::language(ui.ctx());
        ui.separator();
        ui.label(RichText::new(Message::ToolSweep.text(lang)).strong());
        let angle_limit = MAX_SWEEP_TANGENT_MILLIDEGREES as f64 / 1000.0;
        let mut orientation = sweep.orientation().degrees_f64();
        let mut report = FieldReport::default();
        report.absorb(profile_angle_row(
            ui,
            Message::ProfileOrientation.text(lang),
            &mut orientation,
            angle_limit,
            fresh,
        ));
        let (committed, scope) = frame.absorb(report, lang);
        if committed && let Some(orientation) = scrub::degrees(orientation) {
            frame.edits.push((SweepEdit::Orientation(orientation), scope));
        }

        let mut start_collapse = sweep.ends().start == SweepEnd::Collapse;
        let mut end_collapse = sweep.ends().end == SweepEnd::Collapse;
        let mut ends_changed = false;
        for (index, (caption, collapsed)) in
            [(Message::ProfileStart, &mut start_collapse), (Message::ProfileEnd, &mut end_collapse)]
                .into_iter()
                .enumerate()
        {
            form::labeled(ui, caption.text(lang), |ui| {
                let shown = if *collapsed { Message::SweepEndCollapse } else { Message::SweepEndCap };
                egui::ComboBox::from_id_salt(("sweep_end", index))
                    .selected_text(shown.text(lang))
                    .width(170.0)
                    .show_ui(ui, |ui| {
                        ends_changed |=
                            ui.selectable_value(collapsed, false, Message::SweepEndCap.text(lang)).changed();
                        ends_changed |=
                            ui.selectable_value(collapsed, true, Message::SweepEndCollapse.text(lang)).changed();
                    });
            });
        }
        if ends_changed {
            frame.edits.push((
                SweepEdit::Ends(SweepEnds {
                    start: if start_collapse { SweepEnd::Collapse } else { SweepEnd::Cap },
                    end: if end_collapse { SweepEnd::Collapse } else { SweepEnd::Cap },
                }),
                None,
            ));
        }

        let twist_limit = MAX_SWEEP_TWIST_MILLIDEGREES as f64 / 1000.0;
        let scale_min = MIN_SWEEP_SCALE as f64 / 10.0;
        let scale_max = MAX_SWEEP_SCALE as f64 / 10.0;
        for (index, station) in sweep.stations().iter().enumerate() {
            ui.label(RichText::new(Message::SweepStation.with(lang, [index + 1])).strong());
            let mut percent = station.scale as f64 / 10.0;
            let mut report = FieldReport::default();
            report.absorb(form::labeled(ui, Message::ToolScale.text(lang), |ui| {
                Scrub::new(&mut percent)
                    .speed(0.5)
                    .range(scale_min..=scale_max)
                    .decimals(1)
                    .unit("%")
                    .policy(CommitPolicy::OnRelease)
                    .edit(fresh)
                    .show(ui)
            }));
            let (committed, scope) = frame.absorb(report, lang);
            if committed {
                let scale = (percent * 10.0).round().clamp(scale_min * 10.0, scale_max * 10.0) as u32;
                frame.edits.push((SweepEdit::Scale { station: index, scale }, scope));
            }
            let mut twist = station.twist.degrees_f64();
            let mut report = FieldReport::default();
            report.absorb(profile_angle_row(ui, Message::SweepTwist.text(lang), &mut twist, twist_limit, fresh));
            let (committed, scope) = frame.absorb(report, lang);
            if committed && let Some(twist) = scrub::degrees(twist) {
                frame.edits.push((SweepEdit::Twist { station: index, twist }, scope));
            }
        }
        frame
    }

    /// Draws the Loft section of a lofted body — the ordered sections with earlier/later/remove
    /// rows and the two end closures — and returns the edits its controls accepted this frame
    /// (F2, ADR 0360).
    fn loft_fields(&mut self, ui: &mut Ui, summary: &ObjectSummary, _fresh: EditScope) -> LoftFrame {
        let mut frame = LoftFrame::default();
        let Some(loft) = &summary.loft else {
            return frame;
        };
        let lang = crate::language(ui.ctx());
        ui.separator();
        ui.label(RichText::new(Message::ToolLoft.text(lang)).strong());
        let mut start_collapse = loft.ends().start == SweepEnd::Collapse;
        let mut end_collapse = loft.ends().end == SweepEnd::Collapse;
        let mut ends_changed = false;
        for (index, (caption, collapsed)) in
            [(Message::ProfileStart, &mut start_collapse), (Message::ProfileEnd, &mut end_collapse)]
                .into_iter()
                .enumerate()
        {
            form::labeled(ui, caption.text(lang), |ui| {
                let shown = if *collapsed { Message::SweepEndCollapse } else { Message::SweepEndCap };
                egui::ComboBox::from_id_salt(("loft_end", index)).selected_text(shown.text(lang)).width(170.0).show_ui(
                    ui,
                    |ui| {
                        ends_changed |=
                            ui.selectable_value(collapsed, false, Message::SweepEndCap.text(lang)).changed();
                        ends_changed |=
                            ui.selectable_value(collapsed, true, Message::SweepEndCollapse.text(lang)).changed();
                    },
                );
            });
        }
        if ends_changed {
            frame.edits.push((
                LoftEdit::Ends(SweepEnds {
                    start: if start_collapse { SweepEnd::Collapse } else { SweepEnd::Cap },
                    end: if end_collapse { SweepEnd::Collapse } else { SweepEnd::Cap },
                }),
                None,
            ));
        }
        let count = loft.sections().len();
        for index in 0..count {
            ui.horizontal(|ui| {
                ui.label(Message::LoftSection.with(lang, [index + 1]));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if card_row_button(ui, "−", count > 2, Message::RemoveOperation, lang) {
                        frame.edits.push((LoftEdit::Remove(index), None));
                    }
                    if card_row_button(ui, "↓", index + 1 < count, Message::MoveLater, lang) && index + 1 < count {
                        let mut order: Vec<usize> = (0..count).collect();
                        order.swap(index, index + 1);
                        frame.edits.push((LoftEdit::Reorder(order), None));
                    }
                    if card_row_button(ui, "↑", index > 0, Message::MoveEarlier, lang) && index > 0 {
                        let mut order: Vec<usize> = (0..count).collect();
                        order.swap(index, index - 1);
                        frame.edits.push((LoftEdit::Reorder(order), None));
                    }
                });
            });
        }
        frame
    }

    /// Draws the profile member's three groups — guide, section placement and end treatment — and
    /// returns the edits its fields accepted this frame (N42, ADR 0349).
    fn profile_fields(
        &mut self,
        ui: &mut Ui,
        session: &mut Session,
        summary: &ObjectSummary,
        fresh: EditScope,
    ) -> ProfileFrame {
        let mut frame = ProfileFrame::default();
        if summary.profile.is_none() {
            return frame;
        }
        let lang = crate::language(ui.ctx());
        let Some(object_id) = self.profile_draft.as_ref().map(|draft| draft.object) else {
            return frame;
        };
        let mut contour_edit: Option<ProfileEdit> = None;
        let (guide_report, section_report, orientation_report, ends_report) = {
            let Some(draft) = self.profile_draft.as_mut() else {
                return frame;
            };
            ui.separator();
            // The three groups are K3's three profile tabs: Parameters carry the section contour
            // and the guide, the Generatrix group carries where the section stands, the tangent
            // angle and the end treatment, and Finishes carries the class purpose and the finish.
            ui.label(RichText::new(Message::ProfileGroupParameters.text(lang)).strong());
            let mut section_report = FieldReport::default();
            let mut guide_report = FieldReport::default();
            let current_section = section_label(session, &draft.base);
            form::labeled(ui, Message::ProfileContour.text(lang), |ui| {
                egui::ComboBox::from_id_salt(("profile_contour", draft.object.get()))
                    .selected_text(current_section)
                    .width(170.0)
                    .show_ui(ui, |ui| {
                        ui.add(
                            TextEdit::singleline(&mut draft.section_filter)
                                .hint_text(Message::ProfileContourSearch.text(lang)),
                        );
                        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                            let filter = draft.section_filter.trim().to_lowercase();
                            let mut any = false;
                            let profiles: Vec<_> = session
                                .catalogue()
                                .profiles()
                                .filter(|profile| filter.is_empty() || profile.name.to_lowercase().contains(&filter))
                                .take(60)
                                .collect();
                            if !profiles.is_empty() {
                                any = true;
                                ui.label(RichText::new(Message::ProfileContourCatalogue.text(lang)).strong());
                                for profile in profiles {
                                    let text = match profile.thickness {
                                        Some(depth) => format!("{} · {} × {}", profile.name, profile.width, depth),
                                        None => format!("{} · {}", profile.name, profile.width),
                                    };
                                    if ui.selectable_label(false, text).clicked() {
                                        contour_edit =
                                            Some(ProfileEdit::Contour { section: None, record: Some(profile.id) });
                                        ui.close();
                                    }
                                }
                            }
                            let mut scene: Vec<(String, Path)> = Vec::new();
                            for id in session.project().query(&NodeQuery::any()) {
                                let Some(object) = session.project().object(id) else {
                                    continue;
                                };
                                let Some(path) = object.geometry().profile() else {
                                    continue;
                                };
                                if !path.is_closed() || path.to_contour().is_err() {
                                    continue;
                                }
                                if filter.is_empty() || object.name().to_lowercase().contains(&filter) {
                                    scene.push((object.name().to_owned(), path.clone()));
                                }
                            }
                            if !scene.is_empty() {
                                any = true;
                                ui.label(RichText::new(Message::ProfileContourScene.text(lang)).strong());
                                for (name, path) in scene.into_iter().take(60) {
                                    if ui.selectable_label(false, name).clicked() {
                                        contour_edit = Some(ProfileEdit::Contour { section: Some(path), record: None });
                                        ui.close();
                                    }
                                }
                            }
                            if !any {
                                ui.label(Message::ProfileContourNone.text(lang));
                            }
                        });
                    });
            });
            profile_section_preview(ui, &draft.base);
            let mut guide_switched = false;
            ui.horizontal(|ui| {
                guide_switched |= ui
                    .selectable_value(
                        &mut draft.guide_kind,
                        ProfileGuideKind::Straight,
                        Message::ProfileStraight.text(lang),
                    )
                    .changed();
                guide_switched |= ui
                    .selectable_value(&mut draft.guide_kind, ProfileGuideKind::Bent, Message::ProfileBent.text(lang))
                    .changed();
            });
            if guide_switched {
                if draft.guide_kind == ProfileGuideKind::Bent && draft.radius == 0.0 {
                    draft.radius = (draft.length_x.abs() * 0.5).max(1.0);
                }
                guide_report.committed = true;
                guide_report.scope = None;
            }
            let signed_min = -MAX_PRIMITIVE_SIZE.millimetres_f64();
            let positive_min = MIN_PRIMITIVE_SIZE.millimetres_f64();
            guide_report.absorb(length_row_from(
                ui,
                Message::ProfileLengthX.text(lang),
                &mut draft.length_x,
                positive_min,
                fresh,
            ));
            if draft.guide_kind == ProfileGuideKind::Bent {
                guide_report.absorb(length_row_from(
                    ui,
                    Message::ProfileLengthY.text(lang),
                    &mut draft.length_y,
                    0.0,
                    fresh,
                ));
                guide_report.absorb(profile_length_row(
                    ui,
                    Message::BendRadius.text(lang),
                    &mut draft.radius,
                    signed_min,
                    fresh,
                ));
            }

            ui.label(RichText::new(Message::ProfileGroupGeneratrix.text(lang)).strong());
            ui.checkbox(&mut draft.mirror_x, Message::ProfileMirrorX.text(lang));
            if draft.base.placement().mirror_x != draft.mirror_x {
                section_report.committed = true;
                section_report.scope = None;
            }
            ui.checkbox(&mut draft.mirror_y, Message::ProfileMirrorY.text(lang));
            if draft.base.placement().mirror_y != draft.mirror_y {
                section_report.committed = true;
                section_report.scope = None;
            }
            section_report.absorb(profile_angle_row(
                ui,
                Message::ProfileSectionTurn.text(lang),
                &mut draft.turn,
                -360.0,
                fresh,
            ));
            section_report.absorb(profile_length_row(
                ui,
                Message::ProfileOffsetX.text(lang),
                &mut draft.offset_x,
                signed_min,
                fresh,
            ));
            section_report.absorb(profile_length_row(
                ui,
                Message::ProfileOffsetY.text(lang),
                &mut draft.offset_y,
                signed_min,
                fresh,
            ));
            let cut_limit = MAX_CUT_MILLIDEGREES as f64 / 1000.0;
            let mut orientation_report = FieldReport::default();
            orientation_report.absorb(profile_angle_row(
                ui,
                Message::ProfileOrientation.text(lang),
                &mut draft.orientation,
                cut_limit,
                fresh,
            ));
            let mut ends_report = FieldReport::default();
            for (index, (caption, trim, kind, angle)) in [
                (Message::ProfileStart, &mut draft.start_trim, &mut draft.start_cut, &mut draft.start_angle),
                (Message::ProfileEnd, &mut draft.end_trim, &mut draft.end_cut, &mut draft.end_angle),
            ]
            .into_iter()
            .enumerate()
            {
                ui.label(RichText::new(caption.text(lang)).strong());
                ends_report.absorb(profile_length_row(ui, Message::ProfileTrim.text(lang), trim, signed_min, fresh));
                let mut changed = false;
                let selected = match *kind {
                    ProfileCutKind::None => Message::ProfileCutNone,
                    ProfileCutKind::Width => Message::ProfileCutWidth,
                    ProfileCutKind::Height => Message::ProfileCutHeight,
                };
                form::labeled(ui, Message::ProfileCutType.text(lang), |ui| {
                    egui::ComboBox::from_id_salt(("profile_cut", draft.object.get(), index))
                        .selected_text(selected.text(lang))
                        .width(170.0)
                        .show_ui(ui, |ui| {
                            changed |= ui
                                .selectable_value(kind, ProfileCutKind::None, Message::ProfileCutNone.text(lang))
                                .changed();
                            changed |= ui
                                .selectable_value(kind, ProfileCutKind::Width, Message::ProfileCutWidth.text(lang))
                                .changed();
                            changed |= ui
                                .selectable_value(kind, ProfileCutKind::Height, Message::ProfileCutHeight.text(lang))
                                .changed();
                        });
                });
                if changed {
                    ends_report.committed = true;
                    ends_report.scope = None;
                }
                if *kind != ProfileCutKind::None {
                    ends_report.absorb(profile_angle_row(
                        ui,
                        Message::ProfileCutAngle.text(lang),
                        angle,
                        -cut_limit,
                        fresh,
                    ));
                }
            }
            (guide_report, section_report, orientation_report, ends_report)
        };

        // Finishes: the class purpose lives in the class row — one furniture profile entity serves
        // plinths, cornices, edge profiles, fillers, rails and sliding-door profiles — and the
        // render record is the same material slot every object wears (N44, ADR 0354).
        ui.label(RichText::new(Message::ProfileGroupFinishes.text(lang)).strong());
        let mut plinth_errors: Vec<String> = Vec::new();
        crate::plinth_row::kind_row(ui, session, object_id, &mut plinth_errors);
        if let Some(error) = plinth_errors.into_iter().next() {
            self.error = Some(error);
        }
        let class = session.project().class(object_id).unwrap_or(ClassCode::UNCLASSIFIED);
        form::labeled(ui, Message::PropertyKindClass.text(lang), |ui| {
            ui.label(class_caption(class, lang));
        });
        let (slot, finish) = session
            .project()
            .object(object_id)
            .map_or((None, None), |object| (object.render_material(), object.render_finish()));
        if let Some(material) = crate::material_slot::row(ui, session, object_id, slot)
            && let Ok(params) = json(&NodeMaterialSet { node: object_id, material, finish: material.and(finish) })
        {
            self.error = dispatch(session, NODE_MATERIAL_SET_ID, &params).err();
        }

        if let Some(edit) = contour_edit {
            frame.edits.push((edit, None));
        }
        for (report, parse) in
            [(guide_report, 0u8), (section_report, 1u8), (orientation_report, 3u8), (ends_report, 2u8)]
        {
            frame.cancelled.extend(report.cancelled);
            if let Some(refused) = report.refused {
                frame.refused = Some(refused.text(lang).to_owned());
            }
            if !report.committed {
                continue;
            }
            let edit = match parse {
                0 => draft_parse_guide(&self.profile_draft, lang),
                1 => draft_parse_section(&self.profile_draft, lang),
                3 => draft_parse_orientation(&self.profile_draft, lang),
                _ => draft_parse_ends(&self.profile_draft, lang),
            };
            match edit {
                Ok(edit) => frame.edits.push((edit, report.scope)),
                Err(message) => frame.refused = Some(message),
            }
        }
        frame
    }

    /// Draws the primitive parameters; returns the parsed primitive when a field handed its number over.
    ///
    /// Only the fields the shape has are shown: the sphere has a radius, its sides and its bands, and
    /// it is the last shape that is still a parameter set (ADR 0138).
    fn primitive_fields(
        &mut self,
        ui: &mut Ui,
        summary: &ObjectSummary,
        fresh: EditScope,
    ) -> (Option<Result<PrimitiveShape, String>>, FieldReport) {
        let mut report = FieldReport::default();
        let Some(primitive) = summary.primitive.as_ref() else {
            return (None, report);
        };
        let lang = crate::language(ui.ctx());
        let Some(draft) = self.primitive_draft.as_mut() else {
            return (None, report);
        };
        ui.separator();
        match *primitive {
            PrimitiveShape::Sphere(_) => {
                report.absorb(length_row(ui, Message::FieldRadius.text(lang), &mut draft.fields.radius, fresh));
                report.absorb(count_row(
                    ui,
                    Message::FieldSides.text(lang),
                    &mut draft.fields.segments,
                    MIN_SEGMENTS..=MAX_SEGMENTS,
                    fresh,
                ));
                report.absorb(count_row(
                    ui,
                    Message::FieldBands.text(lang),
                    &mut draft.fields.bands,
                    MIN_BANDS..=MAX_BANDS,
                    fresh,
                ));
            }
            PrimitiveShape::Cone(_) => {
                report.absorb(length_row(ui, Message::FieldRadius.text(lang), &mut draft.fields.radius, fresh));
                // The top radius may be zero, and that zero is the sharp cone rather than a bad
                // number, so its field starts at the bottom of the range instead of the smallest
                // positive dimension.
                report.absorb(length_row_from(
                    ui,
                    Message::FieldTopRadius.text(lang),
                    &mut draft.fields.top_radius,
                    0.0,
                    fresh,
                ));
                report.absorb(length_row(ui, Message::FieldHeight.text(lang), &mut draft.fields.height, fresh));
                report.absorb(count_row(
                    ui,
                    Message::FieldSides.text(lang),
                    &mut draft.fields.segments,
                    MIN_SEGMENTS..=MAX_SEGMENTS,
                    fresh,
                ));
            }
        }
        if !report.committed {
            return (None, report);
        }
        (Some(draft.parse(lang)), report)
    }

    /// Draws the one row of actions this object has, and the sentence that explains it.
    ///
    /// A mesh is edited element by element, a constructive object or a path is reshaped in the
    /// viewport, and only a primitive or a constructive object can be collapsed into a mesh. The
    /// row therefore draws at most one mode button and, apart from the row's right end, one
    /// destructive entry. A multi-selection disables both and the head already says why, so the
    /// refusal is said once instead of once per section (ADR 0116).
    fn action_row(
        &mut self,
        ui: &mut Ui,
        object_id: Id,
        summary: &ObjectSummary,
        mesh_edit: Option<&MeshEdit>,
        contour_editing: bool,
        single_selection: bool,
    ) -> ActionRow {
        let lang = crate::language(ui.ctx());
        let mut row = ActionRow::default();
        ui.separator();
        // A collapse is the one destructive edit of the card: while it asks, the question takes
        // the row's place and nothing else can be pressed.
        if self.confirm_collapse {
            ui.colored_label(theme::warn(ui), Message::CollapseWarning.text(lang));
            ui.horizontal(|ui| {
                if ui.button(Message::CollapseToMesh.text(lang)).clicked() {
                    row.collapse = true;
                }
                if ui.button(Message::Cancel.text(lang)).clicked() {
                    row.cancel = true;
                }
            });
            return row;
        }
        // A collapse would make the viewport's working copy stale, so it is offered only when no
        // contour edit is running (ADR 0116).
        let collapsible =
            (summary.contour.is_some() || summary.primitive.is_some() || summary.profile.is_some()) && !contour_editing;
        ui.horizontal(|ui| {
            ui.add_enabled_ui(single_selection, |ui| {
                if summary.is_mesh {
                    let editing = mesh_edit.is_some_and(|edit| edit.object() == object_id);
                    let label = if editing { Message::Done } else { Message::EditMesh };
                    if ui.button(label.text(lang)).clicked() {
                        row.action = ObjectAction::Toggle;
                    }
                } else if offers_contour_edit(summary)
                    && !contour_editing
                    && ui.button(Message::PanelEditContour.text(lang)).clicked()
                {
                    row.action = ObjectAction::StartContour;
                }
            });
            if collapsible {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(single_selection, |ui| {
                        if ui.button(Message::CollapseToMeshEllipsis.text(lang)).clicked() {
                            self.confirm_collapse = true;
                        }
                    });
                });
            }
        });
        // The state of the mode says itself, in one sentence: the viewport owns the working copy
        // and the card's fields are dead until that copy is applied or dropped.
        if contour_editing {
            ui.label(Message::ObjectContourEditingInViewport.text(lang));
        } else if offers_contour_edit(summary) && single_selection {
            ui.label(RichText::new(Message::DragCornersHint.text(lang)).color(theme::text_dim(ui)));
        }
        row
    }

    /// Draws the detail of the live mesh mode: the element choice and what is selected.
    ///
    /// Returns the element the user switched to, so the editor owns the mode and the card only
    /// reports the press.
    fn mesh_detail(&mut self, ui: &mut Ui, session: &Session, object_id: Id, edit: &MeshEdit) -> Option<MeshElement> {
        let lang = crate::language(ui.ctx());
        let current = edit.element();
        let mut choice = current;
        ui.horizontal(|ui| {
            ui.selectable_value(&mut choice, MeshElement::Vertex, Message::VerticesPlural.text(lang));
            ui.selectable_value(&mut choice, MeshElement::Face, Message::FacesPlural.text(lang));
        });
        match current {
            MeshElement::Vertex => {
                ui.label(Message::SelectedVerticesCount.with(lang, [edit.vertices().len()]));
                let positions = selected_positions(session.project(), object_id, edit.vertices());
                for (vertex, position) in positions.iter().take(MAX_LISTED_VERTICES) {
                    ui.label(format!("v{vertex}  {}", format_position(*position)));
                }
                if positions.len() > MAX_LISTED_VERTICES {
                    let more = Message::counted(
                        positions.len() - MAX_LISTED_VERTICES,
                        Message::MoreCountOne,
                        Message::MoreCountFew,
                        Message::MoreCountMany,
                    );
                    ui.label(more.text(lang));
                }
                ui.label(Message::ClickVertexHint.text(lang));
            }
            MeshElement::Face => {
                ui.label(Message::SelectedFacesCount.with(lang, [edit.faces().len()]));
                let listed: Vec<String> =
                    edit.faces().iter().take(MAX_LISTED_VERTICES).map(|face| format!("f{face}")).collect();
                if !listed.is_empty() {
                    ui.label(listed.join("  "));
                }
                if edit.faces().len() > MAX_LISTED_VERTICES {
                    let more = Message::counted(
                        edit.faces().len() - MAX_LISTED_VERTICES,
                        Message::MoreCountOne,
                        Message::MoreCountFew,
                        Message::MoreCountMany,
                    );
                    ui.label(more.text(lang));
                }
                ui.label(Message::ClickFaceHint.text(lang));
            }
        }
        (choice != current).then_some(choice)
    }

    /// Draws the contour editor; returns the parsed replacement when Apply was pressed.
    ///
    /// The text editor writes corners, so it is only shown for a line-only ring; a ring with an arc
    /// cannot be described by corners and says so instead of silently dropping the arc.
    fn contour_text(&mut self, ui: &mut Ui, summary: &ObjectSummary) -> Option<Result<Contour, String>> {
        let contour = summary.contour.as_ref()?;
        let lang = crate::language(ui.ctx());
        ui.separator();
        if !contour.is_line_only() {
            ui.label(RichText::new(Message::ContourHasArcs.text(lang)).color(theme::text_dim(ui)));
            return None;
        }
        let draft = self.contour_draft.as_mut()?;
        let mut apply = false;
        ui.label(Message::ContourTextHint.with(lang, [contour_corners(contour).map_or(0, |corners| corners.len())]));
        ui.add(TextEdit::multiline(&mut draft.text).desired_rows(6).desired_width(220.0));
        if ui.button(Message::ApplyContour.text(lang)).clicked() {
            apply = true;
        }
        if !apply {
            return None;
        }
        Some(contour_from_text(&draft.text, lang))
    }
}

/// What the one row of actions asked for this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ActionRow {
    /// What the mode button asked the editor to do.
    action: ObjectAction,
    /// The collapse question was confirmed.
    collapse: bool,
    /// The collapse question was dropped.
    cancel: bool,
}

/// What the number fields of one section reported this frame.
///
/// A section draws several fields and at most one of them can hand a number over in a frame, so the
/// card collects their outcomes and dispatches once, after the drawing.
#[derive(Debug, Default)]
struct FieldReport {
    /// A field handed its number over.
    committed: bool,
    /// The undo scope the edit belongs to, minted when the drag or the typing began.
    scope: Option<EditScope>,
    /// Scopes Escape abandoned, which the card restores.
    cancelled: Vec<EditScope>,
    /// Why the last typed text was refused: the box is red and the card says why.
    refused: Option<Message>,
}

impl FieldReport {
    /// Folds one field's outcome into the section's report.
    fn absorb(&mut self, outcome: scrub::FieldOutcome) {
        if outcome.commit {
            self.committed = true;
            self.scope = outcome.scope;
        }
        if let Some(scope) = outcome.cancelled {
            self.cancelled.push(scope);
        }
        if let Some(message) = outcome.error {
            self.refused = Some(message);
        }
    }
}

/// How far a millimetre field of this card moves per pixel of travel.
const LENGTH_SPEED: f64 = 0.5;

/// How far a whole-number field of this card moves per pixel of travel.
///
/// A count spans a few dozen steps, so a slower field lets the hand land on one without overshooting.
const COUNT_SPEED: f64 = 0.05;

/// How far an angle field of this card moves per pixel of travel.
const ANGLE_SPEED: f64 = 1.0;

/// A labelled millimetre field: the shared box with the unit outside it.
///
/// The policy is on-release because a figure or primitive dimension re-cuts geometry and rebuilds a
/// mesh: the field shows the running number, and the document takes it once, at the release. The
/// offered range is the document's own bound on a figure or primitive dimension.
fn length_row(ui: &mut Ui, label: &str, value: &mut f64, fresh: EditScope) -> scrub::FieldOutcome {
    length_row_from(ui, label, value, MIN_PRIMITIVE_SIZE.millimetres_f64(), fresh)
}

/// A labelled length field whose floor is `min`, for a dimension where zero is a real value.
///
/// A cone's top radius is the case: zero there is the sharp apex, so the field must reach it while
/// the document still refuses a nearly-zero ring the mesh could not tell from one.
fn length_row_from(ui: &mut Ui, label: &str, value: &mut f64, min: f64, fresh: EditScope) -> scrub::FieldOutcome {
    ui.horizontal(|ui| {
        ui.label(label);
        Scrub::new(value)
            .speed(LENGTH_SPEED)
            .range(min..=MAX_PRIMITIVE_SIZE.millimetres_f64())
            .decimals(3)
            .unit("mm")
            .parse(scrub::parse_millimetres)
            .policy(CommitPolicy::OnRelease)
            .edit(fresh)
            .show(ui)
    })
    .inner
}

/// A labelled whole-number field.
fn count_row(
    ui: &mut Ui,
    label: &str,
    value: &mut u32,
    range: RangeInclusive<u32>,
    fresh: EditScope,
) -> scrub::FieldOutcome {
    ui.horizontal(|ui| {
        ui.label(label);
        Scrub::new(value).speed(COUNT_SPEED).range(range).policy(CommitPolicy::OnRelease).edit(fresh).show(ui)
    })
    .inner
}

/// A labelled degree field: the shared box with `°` outside it.
///
/// A written angle is relative to the arc's own start, so the stored end can sit a full turn away
/// from zero; the offered range is wide enough to show it without clamping.
fn angle_row(ui: &mut Ui, label: &str, value: &mut f64, fresh: EditScope) -> scrub::FieldOutcome {
    ui.horizontal(|ui| {
        ui.label(label);
        Scrub::new(value)
            .speed(ANGLE_SPEED)
            .range(-1_000_000.0..=1_000_000.0)
            .decimals(3)
            .unit("°")
            .parse(scrub::parse_degrees)
            .policy(CommitPolicy::OnRelease)
            .edit(fresh)
            .show(ui)
    })
    .inner
}

/// A labelled signed length field for a profile member: trims, offsets and the bend radius may be
/// negative.
fn profile_length_row(ui: &mut Ui, label: &str, value: &mut f64, min: f64, fresh: EditScope) -> scrub::FieldOutcome {
    form::labeled(ui, label, |ui| {
        Scrub::new(value)
            .speed(LENGTH_SPEED)
            .range(min..=MAX_PRIMITIVE_SIZE.millimetres_f64())
            .decimals(3)
            .unit("mm")
            .parse(scrub::parse_millimetres)
            .policy(CommitPolicy::OnRelease)
            .edit(fresh)
            .show(ui)
    })
}

/// A labelled degree field with an explicit range, for a section turn and an end-cut angle.
fn profile_angle_row(ui: &mut Ui, label: &str, value: &mut f64, limit: f64, fresh: EditScope) -> scrub::FieldOutcome {
    form::labeled(ui, label, |ui| {
        Scrub::new(value)
            .speed(ANGLE_SPEED)
            .range(-limit..=limit)
            .decimals(3)
            .unit("°")
            .parse(scrub::parse_degrees)
            .policy(CommitPolicy::OnRelease)
            .edit(fresh)
            .show(ui)
    })
}

/// The selected vertices that still exist, with their local positions.
fn selected_positions(project: &Project, object: Id, vertices: &[u32]) -> Vec<(u32, [Length; 3])> {
    let Some(mesh) = project.object(object).and_then(|object| object.geometry().as_mesh()) else {
        return Vec::new();
    };
    vertices
        .iter()
        .filter_map(|vertex| {
            let index = usize::try_from(*vertex).ok()?;
            mesh.positions().get(index).map(|position| (*vertex, *position))
        })
        .collect()
}

fn format_position(position: [Length; 3]) -> String {
    format!("{}  {}  {}", position[0], position[1], position[2])
}

fn format_contour(contour: &Contour) -> String {
    contour_corners(contour)
        .unwrap_or_default()
        .iter()
        .map(|point| format!("{}, {}", point[0], point[1]))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The corner points of a line-only ring, in travel order; `None` when a segment is an arc.
///
/// The text editor writes corners, so a ring with an arc has no corner list to show: sampling it
/// would silently replace the arc with straight lines on the next Apply.
fn contour_corners(contour: &Contour) -> Option<Vec<[Length; 2]>> {
    contour
        .segments()
        .map(|segment| match segment {
            model::ContourSegment::Line { start, .. } => Some(start),
            model::ContourSegment::Arc { .. } => None,
        })
        .collect()
}

/// Parses one `X, Y` line per contour point, in millimetres.
fn contour_from_text(text: &str, lang: Lang) -> Result<Contour, String> {
    let mut points = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((x, y)) = line.split_once(',') else {
            return Err(Message::LineExpectedPoint.with(lang, [index.saturating_add(1)]));
        };
        let x = Length::parse_millimetres(x.trim()).map_err(|error| {
            Message::LineWithError
                .with(lang, [index.saturating_add(1).to_string(), crate::length_error(error).text(lang).to_owned()])
        })?;
        let y = Length::parse_millimetres(y.trim()).map_err(|error| {
            Message::LineWithError
                .with(lang, [index.saturating_add(1).to_string(), crate::length_error(error).text(lang).to_owned()])
        })?;
        points.push([x, y]);
    }
    Contour::from_polygon(points).map_err(|error| Message::FigureRefused.with(lang, [error.to_string()]))
}

fn replace_contour(session: &mut Session, object: Id, contour: Contour) -> Result<(), String> {
    let params = json(&ObjectContourReplace { object, path: contour.into() })?;
    dispatch(session, OBJECT_CONTOUR_REPLACE_ID, &params).map(|_| ())
}

/// Replaces the drawing of a path node or the path a constructive body owns.
///
/// The two payloads have their own command, and both store the `Path` itself rather than a ring,
/// so a figure's shape tag and its segment ids survive the edit (ADR 0073, ADR 0074).
fn replace_path(session: &mut Session, object: Id, path: Path, scope: Option<EditScope>) -> Result<(), String> {
    let body = session.project().object(object).is_some_and(|object| object.geometry().as_constructive().is_some());
    if body {
        let params = json(&ObjectContourReplace { object, path })?;
        dispatch_in(scope, session, OBJECT_CONTOUR_REPLACE_ID, &params).map(|_| ())
    } else {
        let params = json(&ObjectPathReplace { object, path })?;
        dispatch_in(scope, session, OBJECT_PATH_REPLACE_ID, &params).map(|_| ())
    }
}

/// Sets the extrusion height of a constructive body, folding the edit into its field's scope.
fn replace_body_height(
    session: &mut Session,
    object: Id,
    height: Length,
    scope: Option<EditScope>,
) -> Result<(), String> {
    let params = json(&ObjectExtrudeHeightSet { object, height })?;
    dispatch_in(scope, session, OBJECT_EXTRUDE_HEIGHT_SET_ID, &params).map(|_| ())
}

/// Draws the chosen section contour, scaled to fit a small well beside the section row.
fn profile_section_preview(ui: &mut Ui, member: &ProfileMember) {
    let Ok(contour) = member.section().to_contour() else {
        return;
    };
    let Ok(points) = contour.sampled_points(model::SECTION_TOLERANCE_UM) else {
        return;
    };
    let (min, max) = contour.bounds_micrometres();
    let width = (max[0].saturating_sub(min[0])).max(1) as f32 / 1000.0;
    let height = (max[1].saturating_sub(min[1])).max(1) as f32 / 1000.0;
    let size = egui::vec2(72.0, 44.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, theme::surface(ui));
    painter.rect_stroke(rect, 0.0, egui::Stroke::new(1.0, theme::line(ui)), egui::StrokeKind::Inside);
    let scale = ((rect.width() - 10.0) / width).min((rect.height() - 10.0) / height).max(0.0001);
    let centre_x = (min[0] + max[0]) as f32 * 0.0005;
    let centre_y = (min[1] + max[1]) as f32 * 0.0005;
    let outline: Vec<egui::Pos2> = points
        .iter()
        .map(|point| {
            let x = point[0].micrometres() as f32 * 0.001;
            let y = point[1].micrometres() as f32 * 0.001;
            egui::pos2(rect.center().x + (x - centre_x) * scale, rect.center().y - (y - centre_y) * scale)
        })
        .collect();
    if outline.len() >= 3 {
        let mut closed = outline;
        if let Some(first) = closed.first().copied() {
            closed.push(first);
        }
        painter.add(egui::Shape::line(closed, egui::Stroke::new(1.5, theme::line(ui))));
    }
}

/// The text the section chooser shows: the catalogue record's name or the contour's section size.
fn section_label(session: &Session, member: &ProfileMember) -> String {
    if let Some(name) = member.record().and_then(|record| session.catalogue().profile(record)).map(|p| p.name) {
        return name;
    }
    let (min, max) = member.section().bounds_micrometres();
    let width = Length::from_micrometres(max[0].saturating_sub(min[0]));
    let height = Length::from_micrometres(max[1].saturating_sub(min[1]));
    format!("{} × {} mm", width.millimetres_text(), height.millimetres_text())
}

/// Parses the guide the profile draft holds, or the sentence saying why it is refused.
fn draft_parse_guide(draft: &Option<ProfileDraft>, lang: Lang) -> Result<ProfileEdit, String> {
    draft
        .as_ref()
        .ok_or_else(|| Message::ProfileRefused.text(lang).to_owned())?
        .parse_guide(lang)
        .map(ProfileEdit::Guide)
}

fn draft_parse_section(draft: &Option<ProfileDraft>, lang: Lang) -> Result<ProfileEdit, String> {
    draft
        .as_ref()
        .ok_or_else(|| Message::ProfileRefused.text(lang).to_owned())?
        .parse_section(lang)
        .map(ProfileEdit::Section)
}

fn draft_parse_orientation(draft: &Option<ProfileDraft>, lang: Lang) -> Result<ProfileEdit, String> {
    draft
        .as_ref()
        .ok_or_else(|| Message::ProfileRefused.text(lang).to_owned())?
        .parse_orientation(lang)
        .map(ProfileEdit::Orientation)
}

fn draft_parse_ends(draft: &Option<ProfileDraft>, lang: Lang) -> Result<ProfileEdit, String> {
    draft.as_ref().ok_or_else(|| Message::ProfileRefused.text(lang).to_owned())?.parse_ends(lang).map(ProfileEdit::Ends)
}

/// The class purpose a node carries, worded like the properties card's class row: the registry's
/// label and the code, or the unclassified word.
fn class_caption(class: ClassCode, lang: Lang) -> String {
    if class.is_unclassified() {
        return Message::Unclassified.text(lang).to_owned();
    }
    match class.row() {
        Some(row) => format!("{}   {class}", row.label().text(lang)),
        None => format!("{class} — {}", Message::ClassPickerNotInRegistry.text(lang)),
    }
}

/// Stores one accepted profile edit under its own command, folding a scrub into its scope.
fn replace_profile(
    session: &mut Session,
    object: Id,
    edit: ProfileEdit,
    scope: Option<EditScope>,
) -> Result<(), String> {
    match edit {
        ProfileEdit::Guide(guide) => {
            let params = json(&ObjectProfileGuideSet { object, guide })?;
            dispatch_in(scope, session, OBJECT_PROFILE_GUIDE_SET_ID, &params).map(|_| ())
        }
        ProfileEdit::Section(placement) => {
            let params = json(&ObjectProfileSectionSet { object, placement })?;
            dispatch_in(scope, session, OBJECT_PROFILE_SECTION_SET_ID, &params).map(|_| ())
        }
        ProfileEdit::Orientation(orientation) => {
            let params = json(&ObjectProfileOrientationSet { object, orientation })?;
            dispatch_in(scope, session, OBJECT_PROFILE_ORIENTATION_SET_ID, &params).map(|_| ())
        }
        ProfileEdit::Contour { section, record } => {
            let params = json(&ObjectProfileContourSet { object, section, record })?;
            dispatch_in(scope, session, OBJECT_PROFILE_CONTOUR_SET_ID, &params).map(|_| ())
        }
        ProfileEdit::Ends(ends) => {
            let params = json(&ObjectProfileEndsSet { object, ends })?;
            dispatch_in(scope, session, OBJECT_PROFILE_ENDS_SET_ID, &params).map(|_| ())
        }
    }
}

/// Stores one accepted loft edit as its one command, inside the field's drag scope.
fn replace_loft(session: &mut Session, object: Id, edit: LoftEdit, scope: Option<EditScope>) -> Result<(), String> {
    match edit {
        LoftEdit::Ends(ends) => {
            let params = json(&ObjectLoftEndsSet { object, ends })?;
            dispatch_in(scope, session, OBJECT_LOFT_ENDS_SET_ID, &params).map(|_| ())
        }
        LoftEdit::Remove(index) => {
            let params = json(&ObjectLoftSectionRemove { object, index })?;
            dispatch_in(scope, session, OBJECT_LOFT_SECTION_REMOVE_ID, &params).map(|_| ())
        }
        LoftEdit::Reorder(order) => {
            let params = json(&ObjectLoftSectionReorder { object, order })?;
            dispatch_in(scope, session, OBJECT_LOFT_SECTION_REORDER_ID, &params).map(|_| ())
        }
    }
}

/// Stores one accepted sweep edit as its one command, inside the field's drag scope.
fn replace_sweep(session: &mut Session, object: Id, edit: SweepEdit, scope: Option<EditScope>) -> Result<(), String> {
    match edit {
        SweepEdit::Orientation(orientation) => {
            let params = json(&ObjectSweepOrientationSet { object, orientation })?;
            dispatch_in(scope, session, OBJECT_SWEEP_ORIENTATION_SET_ID, &params).map(|_| ())
        }
        SweepEdit::Ends(ends) => {
            let params = json(&ObjectSweepEndsSet { object, ends })?;
            dispatch_in(scope, session, OBJECT_SWEEP_ENDS_SET_ID, &params).map(|_| ())
        }
        SweepEdit::Scale { station, scale } => {
            let params = json(&ObjectSweepScaleSet { object, station, scale })?;
            dispatch_in(scope, session, OBJECT_SWEEP_SCALE_SET_ID, &params).map(|_| ())
        }
        SweepEdit::Twist { station, twist } => {
            let params = json(&ObjectSweepTwistSet { object, station, twist })?;
            dispatch_in(scope, session, OBJECT_SWEEP_TWIST_SET_ID, &params).map(|_| ())
        }
    }
}

fn replace_primitive(
    session: &mut Session,
    object: Id,
    primitive: PrimitiveShape,
    scope: Option<EditScope>,
) -> Result<(), String> {
    let params = json(&ObjectPrimitiveReplace { object, primitive })?;
    dispatch_in(scope, session, OBJECT_PRIMITIVE_REPLACE_ID, &params).map(|_| ())
}

/// Removes one boolean step from a body.
fn remove_boolean(session: &mut Session, object: Id, index: usize) -> Result<(), String> {
    let params = json(&ObjectBooleanRemove { object, index })?;
    dispatch(session, OBJECT_BOOLEAN_REMOVE_ID, &params).map(|_| ())
}

/// Marks or unmarks an object as a tool.
fn mark_tool(session: &mut Session, object: Id, tool: bool) -> Result<(), String> {
    let params = json(&ObjectToolSet { object, tool })?;
    dispatch(session, OBJECT_TOOL_SET_ID, &params).map(|_| ())
}

fn collapse_object(session: &mut Session, object: Id) -> Result<(), String> {
    let params = json(&ObjectCollapse { object })?;
    dispatch(session, OBJECT_COLLAPSE_ID, &params).map(|_| ())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use engine::ObjectExtrudeCreate;
    use engine::object_cmds::{OBJECT_CUBOID_CREATE_ID, OBJECT_CYLINDER_CREATE_ID, OBJECT_EXTRUDE_CREATE_ID};
    use engine::{ObjectCuboidCreate, ObjectCylinderCreate};
    use model::{Constructive, Placement};
    use testkit::{cube_mesh, millimetres, sample_catalog, sample_project};
    use units::{Degrees, Length};

    use super::*;

    fn rectangle(width: i64, height: i64) -> Contour {
        let millimetres = |value| Length::from_millimetres(value).expect("length");
        Contour::from_polygon(vec![
            [millimetres(0), millimetres(0)],
            [millimetres(width), millimetres(0)],
            [millimetres(width), millimetres(height)],
            [millimetres(0), millimetres(height)],
        ])
        .expect("rectangle")
    }

    /// The same rectangle moved so its bounds centre is the origin, the frame a creation stores.
    fn centred_rectangle(width: i64, height: i64) -> Contour {
        let millimetres = |value| Length::from_millimetres(value).expect("length");
        rectangle(width, height).translated([millimetres(-width / 2), millimetres(-height / 2)]).expect("a moved ring")
    }

    fn object_project() -> (model::Project, Id) {
        let mut project = sample_project();
        let root = project.root().id();
        let mesh = cube_mesh(Length::from_millimetres(100).expect("length"));
        let id = project.add_object(root, "Cube", Placement::IDENTITY, Geometry::mesh(mesh)).expect("add object");
        (project, id)
    }

    fn constructive_session() -> (Session, Id) {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let value = json(&ObjectExtrudeCreate {
            parent: session.project().root().id(),
            name: "Top".to_owned(),
            contour: rectangle(100, 50),
            height: Length::from_millimetres(18).expect("height"),
            placement: Placement::IDENTITY,
        })
        .expect("params");
        let id = dispatch(&mut session, OBJECT_EXTRUDE_CREATE_ID, &value).expect("create").created_id().expect("id");
        (session, id)
    }

    #[test]
    fn summary_reports_a_mesh_object() {
        let (project, id) = object_project();
        let summary = object_summary(&project, id).expect("summary");
        assert_eq!(summary.kind, Message::PrimitiveBadgeMesh);
        assert_eq!(summary.vertices, 8);
        assert_eq!(summary.faces, 6);
        assert_eq!(summary.contour, None);
        assert!(!offers_contour_edit(&summary), "a baked mesh has no contour or chain to reshape");
    }

    #[test]
    fn summary_reports_a_constructive_object() {
        let (session, id) = constructive_session();
        let summary = object_summary(session.project(), id).expect("summary");
        assert_eq!(summary.kind, Message::PrimitiveBadgeConstructive);
        assert_eq!(summary.contour, Some(centred_rectangle(100, 50)));
        assert_eq!(
            summary.path.as_ref().map(Path::to_contour),
            Some(Ok(centred_rectangle(100, 50))),
            "the body carries the path it grew from, anchored at its own zero"
        );
        assert_eq!(summary.height, Some(Length::from_millimetres(18).expect("height")));
        assert!(summary.contour.as_ref().is_some_and(|contour| contour.segments().len() == 4));
        assert!(offers_contour_edit(&summary), "a constructive object has a ring to reshape");
    }

    /// Creates a box through the public alias command so the card reads the stored payload.
    fn box_session() -> (Session, Id) {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let value = json(&ObjectCuboidCreate {
            parent: session.project().root().id(),
            name: "Box".to_owned(),
            width: millimetres(200),
            depth: millimetres(300),
            height: millimetres(600),
            placement: Placement::IDENTITY,
        })
        .expect("params");
        let id = dispatch(&mut session, OBJECT_CUBOID_CREATE_ID, &value).expect("create").created_id().expect("id");
        (session, id)
    }

    /// Creates a cylinder through the public alias command so the card reads the stored payload.
    fn cylinder_session() -> (Session, Id) {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let value = json(&ObjectCylinderCreate {
            parent: session.project().root().id(),
            name: "Cylinder".to_owned(),
            radius: millimetres(100),
            height: millimetres(600),
            segments: 48,
            placement: Placement::IDENTITY,
        })
        .expect("params");
        let id = dispatch(&mut session, OBJECT_CYLINDER_CREATE_ID, &value).expect("create").created_id().expect("id");
        (session, id)
    }

    #[test]
    fn box_and_cylinder_aliases_are_presented_and_edit_in_one_undo_entry() {
        let (mut box_session, box_id) = box_session();
        let summary = object_summary(box_session.project(), box_id).expect("box summary");
        assert_eq!(summary.kind, Message::PrimitiveBadgePrimitive, "a plain box reads as a primitive alias");
        assert_eq!(summary.alias, Some(AliasKind::Box));
        assert_eq!(measure_line(&summary, Lang::En), "Box");
        assert_eq!(source_truth(&summary), Message::PrimitiveSourceTruth);
        let texts = drew_card(&mut box_session, box_id);
        assert!(texts.iter().any(|text| text == "Primitive"), "the badge says Primitive: {texts:?}");
        assert!(texts.iter().any(|text| text == "Box"), "the measure line says Box: {texts:?}");
        for field in ["Width", "Depth", "Height"] {
            assert_eq!(count_exactly(&texts, field), 1, "a box card has one `{field}` field: {texts:?}");
        }
        let stored = summary.path.clone().expect("the box path");
        let scope = box_session.edit_scope();
        for width in [220.0, 250.0] {
            let mut draft = figure_draft(box_id, &stored);
            draft.fields.width = width;
            replace_path(&mut box_session, box_id, draft.parse(Lang::En).expect("parse"), Some(scope))
                .expect("edit the card field");
        }
        box_session.end_edit();
        assert_eq!(
            box_session
                .project()
                .object(box_id)
                .expect("box")
                .geometry()
                .as_constructive()
                .expect("body")
                .path()
                .rectangle_frame()
                .expect("frame")
                .width,
            millimetres(250)
        );
        box_session.undo().expect("undo the card edit");
        assert_eq!(
            box_session
                .project()
                .object(box_id)
                .expect("box")
                .geometry()
                .as_constructive()
                .expect("body")
                .path()
                .rectangle_frame()
                .expect("frame")
                .width,
            millimetres(200),
            "one undo restores the box width"
        );

        let (mut cylinder_session, cylinder_id) = cylinder_session();
        let summary = object_summary(cylinder_session.project(), cylinder_id).expect("cylinder summary");
        assert_eq!(summary.kind, Message::PrimitiveBadgePrimitive, "a plain cylinder reads as a primitive alias");
        assert_eq!(summary.alias, Some(AliasKind::Cylinder));
        assert_eq!(measure_line(&summary, Lang::En), "Cylinder");
        let texts = drew_card(&mut cylinder_session, cylinder_id);
        assert!(texts.iter().any(|text| text == "Primitive"), "the badge says Primitive: {texts:?}");
        assert!(texts.iter().any(|text| text == "Cylinder"), "the measure line says Cylinder: {texts:?}");
        for field in ["Radius", "Segments", "Height"] {
            assert_eq!(count_exactly(&texts, field), 1, "a cylinder card has one `{field}` field: {texts:?}");
        }
        assert!(!drew(&texts, "Sides"), "the cylinder alias calls its side count Segments: {texts:?}");
        let stored = summary.path.clone().expect("the cylinder path");
        let scope = cylinder_session.edit_scope();
        for radius in [110.0, 120.0] {
            let mut draft = figure_draft(cylinder_id, &stored);
            draft.fields.radius = radius;
            replace_path(&mut cylinder_session, cylinder_id, draft.parse(Lang::En).expect("parse"), Some(scope))
                .expect("edit the radius field");
        }
        cylinder_session.end_edit();
        assert_eq!(
            cylinder_session
                .project()
                .object(cylinder_id)
                .expect("cylinder")
                .geometry()
                .as_constructive()
                .expect("body")
                .path()
                .polygon_frame()
                .expect("frame")
                .radius,
            millimetres(120)
        );
        cylinder_session.undo().expect("undo the radius edit");
        assert_eq!(
            cylinder_session
                .project()
                .object(cylinder_id)
                .expect("cylinder")
                .geometry()
                .as_constructive()
                .expect("body")
                .path()
                .polygon_frame()
                .expect("frame")
                .radius,
            millimetres(100),
            "one undo restores the cylinder radius"
        );
        replace_body_height(&mut cylinder_session, cylinder_id, millimetres(800), None).expect("edit the height");
        cylinder_session.undo().expect("undo the height edit");
        assert_eq!(
            cylinder_session
                .project()
                .object(cylinder_id)
                .expect("cylinder")
                .geometry()
                .as_constructive()
                .expect("body")
                .height(),
            Some(millimetres(600)),
            "one undo restores the cylinder height"
        );
    }

    #[test]
    fn summary_reports_a_primitive_object_with_its_parameters() {
        let mut project = sample_project();
        let root = project.root().id();
        let primitive = Primitive::sphere(Length::from_millimetres(40).expect("radius"), 24, 12).expect("sphere");
        let id = project
            .add_object(root, "Ball", Placement::IDENTITY, Geometry::Primitive(primitive.clone()))
            .expect("add object");

        let summary = object_summary(&project, id).expect("summary");
        assert_eq!(summary.kind, Message::PrimitiveBadgePrimitive);
        assert!(!summary.is_mesh, "the mesh is derived, not stored");
        assert_eq!(summary.primitive, Some(primitive.base()));
        assert_eq!(summary.contour, None);
        assert_eq!(summary.path, None);
        assert!(!offers_contour_edit(&summary), "a primitive stores parameters, not a contour");
        assert_eq!(summary.faces, 24 * 12);
        assert_eq!(summary.vertices, 2 + 24 * 11);
    }

    fn primitive_session(primitive: Primitive) -> (Session, Id) {
        let mut project = sample_project();
        let root = project.root().id();
        let id = project.add_object(root, "Shape", Placement::IDENTITY, Geometry::Primitive(primitive)).expect("add");
        let session = Session::with_directory(project, sample_catalog());
        (session, id)
    }

    #[test]
    fn the_primitive_fields_read_and_parse_the_stored_parameters() {
        let primitive = Primitive::sphere(Length::from_millimetres(40).expect("radius"), 24, 12).expect("sphere");
        let draft = PrimitiveDraft::new(Id::new(1).expect("id"), primitive.base());
        assert_eq!(draft.fields, PrimitiveFields::read(primitive.base()), "{primitive:?} reads back");
        assert_eq!(draft.parse(Lang::En).as_ref(), Ok(&primitive.base()), "{primitive:?} parses from its own numbers");
    }

    #[test]
    fn the_cone_fields_read_and_parse_its_two_circles_and_its_height() {
        let cone = Primitive::cone(
            Length::from_millimetres(40).expect("base"),
            Length::from_millimetres(12).expect("top"),
            Length::from_millimetres(90).expect("height"),
            24,
        )
        .expect("cone");
        let draft = PrimitiveDraft::new(Id::new(1).expect("id"), cone.base());
        assert_eq!(draft.fields, PrimitiveFields::read(cone.base()), "{cone:?} reads back");
        assert_eq!(draft.fields.top_radius, 12.0);
        assert_eq!(draft.fields.height, 90.0);
        assert_eq!(draft.parse(Lang::En).as_ref(), Ok(&cone.base()), "{cone:?} parses from its own numbers");
    }

    #[test]
    fn the_cone_fields_take_a_zero_top_radius_as_the_sharp_case() {
        let cone = Primitive::cone(
            Length::from_millimetres(40).expect("base"),
            Length::from_millimetres(12).expect("top"),
            Length::from_millimetres(90).expect("height"),
            24,
        )
        .expect("cone");
        let mut draft = PrimitiveDraft::new(Id::new(1).expect("id"), cone.base());
        draft.fields.top_radius = 0.0;
        let sharp = draft.parse(Lang::En).expect("zero is the apex, not a bad number");
        let PrimitiveShape::Cone(stored) = &sharp else {
            panic!("the card keeps the shape it read");
        };
        assert!(stored.is_sharp());
        assert_eq!(stored.base_radius(), Length::from_millimetres(40).expect("base"));
        // A top radius the document cannot tell from the apex is still refused.
        draft.fields.top_radius = 0.001;
        assert!(draft.parse(Lang::En).is_err(), "a third of a micrometre is not a ring");
        draft.fields.height = 0.0;
        assert!(draft.parse(Lang::En).is_err(), "a cone with no height is refused");
    }

    #[test]
    fn the_primitive_fields_refuse_a_value_the_document_cannot_hold() {
        let sphere = Primitive::sphere(Length::from_millimetres(40).expect("radius"), 24, 12).expect("sphere");
        let mut draft = PrimitiveDraft::new(Id::new(1).expect("id"), sphere.base());
        draft.fields.segments = 2;
        assert!(draft.parse(Lang::En).is_err(), "two sides are not a ring");
        draft.fields.segments = 24;
        draft.fields.bands = 1;
        assert!(draft.parse(Lang::En).is_err(), "one band has no surface");
    }

    #[test]
    fn applying_new_parameters_is_one_command_and_keeps_the_id() {
        let original = Primitive::sphere(Length::from_millimetres(40).expect("radius"), 24, 12).expect("sphere");
        let (mut session, id) = primitive_session(original.clone());
        let before = session.project().revision();
        let wider = Primitive::sphere(Length::from_millimetres(70).expect("radius"), 24, 12).expect("sphere");
        replace_primitive(&mut session, id, wider.base(), None).expect("replace the parameters");
        assert_eq!(session.project().revision(), before.checked_next().expect("revision"), "one revision per commit");
        assert_eq!(session.project().object_primitive(id), Ok(&wider));
        assert_eq!(session.project().object(id).expect("object").name(), "Shape", "only the parameters change");

        session.undo().expect("undo");
        assert_eq!(session.project().object_primitive(id), Ok(&original));
    }

    #[test]
    fn a_dragged_primitive_field_is_one_undo_entry() {
        let ball =
            |radius: f64| Primitive::sphere(scrub::millimetres(radius).expect("a length"), 24, 12).expect("sphere");
        let original = ball(40.0);
        let (mut session, id) = primitive_session(original.clone());
        let scope = session.edit_scope();
        for radius in [42.0, 44.0, 46.0] {
            replace_primitive(&mut session, id, ball(radius).base(), Some(scope))
                .expect("the field writes while the hand moves");
        }
        session.end_edit();
        assert_eq!(session.project().object_primitive(id), Ok(&ball(46.0)));
        session.undo().expect("undo the drag");
        assert_eq!(session.project().object_primitive(id), Ok(&original), "one undo returns the whole drag");
    }

    #[test]
    fn collapsing_a_primitive_is_undoable() {
        let primitive = Primitive::sphere(Length::from_millimetres(40).expect("radius"), 16, 8).expect("sphere");
        let (mut session, id) = primitive_session(primitive);
        collapse_object(&mut session, id).expect("collapse");
        let object = session.project().object(id).expect("object");
        assert!(object.geometry().as_mesh().is_some(), "collapse bakes the derived mesh");
        assert!(object.geometry().as_primitive().is_none(), "the parameters are dropped");
        assert!(collapse_object(&mut session, id).is_err(), "a baked mesh cannot collapse again");

        session.undo().expect("undo");
        assert!(session.project().object(id).expect("object").geometry().as_primitive().is_some());
    }

    #[test]
    fn an_unknown_id_has_no_summary() {
        let (project, _) = object_project();
        assert_eq!(object_summary(&project, Id::new(99).expect("id")), None);
    }

    #[test]
    fn summary_reports_a_path_object_as_a_flat_drawing() {
        use model::{ContourSegment, Path};

        let mut project = sample_project();
        let root = project.root().id();
        let millimetres = |value: i64| Length::from_millimetres(value).expect("length");
        let path = Path::new(
            vec![
                ContourSegment::line([millimetres(0), millimetres(0)], [millimetres(100), millimetres(0)])
                    .expect("line"),
                ContourSegment::line([millimetres(100), millimetres(0)], [millimetres(100), millimetres(50)])
                    .expect("line"),
            ],
            false,
        )
        .expect("open path");
        let id = project.add_object(root, "Sketch", Placement::IDENTITY, Geometry::Path(path)).expect("add");

        let summary = object_summary(&project, id).expect("summary");
        assert_eq!(summary.kind, Message::PrimitiveBadgePath);
        assert!(!summary.is_mesh, "a path has no editable mesh");
        assert_eq!(summary.contour, None);
        assert_eq!(summary.path.as_ref().map(|path| path.segments().len()), Some(2));
        assert_eq!(summary.path.as_ref().map(Path::is_closed), Some(false));
        assert!(offers_contour_edit(&summary), "a path chain is reshaped in the same viewport mode");
    }

    #[test]
    fn selected_positions_skip_indices_the_mesh_no_longer_has() {
        let (project, id) = object_project();
        let positions = selected_positions(&project, id, &[0, 3, 8]);
        assert_eq!(positions.len(), 2, "vertex 8 is outside a cube");
        assert_eq!(positions[0].0, 0);
        assert_eq!(positions[1].0, 3);
        let cube = cube_mesh(Length::from_millimetres(100).expect("length"));
        assert_eq!(positions[0].1, cube.positions()[0]);
        assert_eq!(positions[1].1, cube.positions()[3]);
        assert!(format_position(positions[0].1).ends_with(" mm"));
    }

    #[test]
    fn a_contour_text_round_trips_and_rejects_bad_lines() {
        let contour = rectangle(100, 50);
        let text = format_contour(&contour);
        assert_eq!(contour_from_text(&text, Lang::En), Ok(contour));

        assert!(contour_from_text("0, 0\n100, 0", Lang::En).is_err(), "a contour needs three points");
        assert!(contour_from_text("wide, 0\n100, 0\n100, 50", Lang::En).is_err(), "text must parse");
        assert!(contour_from_text("0 0\n100 0\n100 50", Lang::En).is_err(), "a comma separates the axes");
        assert!(
            contour_from_text("0, 0\n30, 0\n20, 20\n10, -10", Lang::En).is_err(),
            "a self-intersecting contour is refused"
        );
    }

    #[test]
    fn a_contour_with_an_arc_has_no_corner_text() {
        use model::ContourSegment;
        use units::Degrees;

        let millimetres = |value: i64| Length::from_millimetres(value).expect("length");
        let arc = ContourSegment::arc(
            [Length::ZERO, Length::ZERO],
            millimetres(100),
            Degrees::ZERO,
            Degrees::from_millidegrees(90_000),
        )
        .expect("quarter arc");
        let contour = Contour::new(vec![
            arc,
            ContourSegment::line([Length::ZERO, millimetres(100)], [Length::ZERO, Length::ZERO]).expect("line"),
            ContourSegment::line([Length::ZERO, Length::ZERO], [millimetres(100), Length::ZERO]).expect("line"),
        ])
        .expect("a quarter disc");
        assert!(!contour.is_line_only());
        assert_eq!(contour_corners(&contour), None, "corners cannot describe the arc");
        assert_eq!(format_contour(&contour), "", "the text editor has nothing to show");
    }

    #[test]
    fn replacing_the_contour_is_one_command_and_keeps_the_id() {
        let (mut session, id) = constructive_session();
        let before = session.project().revision();
        replace_contour(&mut session, id, rectangle(120, 60)).expect("replace");
        assert_eq!(session.project().revision(), before.checked_next().expect("revision"));
        let object = session.project().object(id).expect("object");
        assert_eq!(object.geometry().as_constructive().expect("constructive").contour(), Ok(rectangle(120, 60)));
        session.undo().expect("undo");
        assert_eq!(
            session.project().object(id).expect("object").geometry().as_constructive().expect("constructive").contour(),
            Ok(centred_rectangle(100, 50))
        );
    }

    #[test]
    fn collapsing_a_constructive_object_is_undoable() {
        let (mut session, id) = constructive_session();
        collapse_object(&mut session, id).expect("collapse");
        let object = session.project().object(id).expect("object");
        assert!(object.geometry().as_mesh().is_some());
        assert!(object.geometry().as_constructive().is_none());
        assert!(collapse_object(&mut session, id).is_err(), "a mesh object cannot collapse again");
        session.undo().expect("undo");
        assert!(session.project().object(id).expect("object").geometry().as_constructive().is_some());
    }

    #[test]
    fn a_body_card_reads_its_extrusion_height_and_writes_it_back() {
        let (mut session, id) = constructive_session();
        let texts = drew_card(&mut session, id);
        assert!(texts.iter().any(|text| text == "18"), "the sweep is a field of its own: {texts:?}");

        // The field commits through `object.extrude.height.set`, the command the pull's check runs,
        // so a box drawn by a body cell keeps its height editable after the gesture (ADR 0138).
        let before = session.project().revision();
        replace_body_height(&mut session, id, millimetres(40), None).expect("set the height");
        let body = session.project().object(id).expect("object").geometry().as_constructive().expect("body").clone();
        assert_eq!(body.height(), Some(millimetres(40)));
        assert_eq!(session.project().revision(), before.checked_next().expect("revision"), "one command, one entry");
        session.undo().expect("undo");
        let body = session.project().object(id).expect("object").geometry().as_constructive().expect("body");
        assert_eq!(body.height(), Some(millimetres(18)), "undo restores the pulled height");
    }

    #[test]
    fn extrude_parameters_create_the_object_the_card_expects() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let value = json(&ObjectExtrudeCreate {
            parent: session.project().root().id(),
            name: "Top".to_owned(),
            contour: rectangle(100, 50),
            height: Length::from_millimetres(18).expect("height"),
            placement: Placement::IDENTITY,
        })
        .expect("params");
        let id = dispatch(&mut session, OBJECT_EXTRUDE_CREATE_ID, &value).expect("create").created_id().expect("id");
        let summary = object_summary(session.project(), id).expect("summary");
        assert_eq!(summary.kind, Message::PrimitiveBadgeConstructive);
        assert_eq!(summary.height, Some(Length::from_millimetres(18).expect("height")));
    }

    fn path_project(path: Path) -> (Session, Id) {
        let mut project = sample_project();
        let root = project.root().id();
        let id = project.add_object(root, "Figure", Placement::IDENTITY, Geometry::Path(path)).expect("add object");
        (Session::with_directory(project, sample_catalog()), id)
    }

    fn figure_draft(id: Id, path: &Path) -> FigureDraft {
        let kind = FigureKind::of(path).expect("the path has a figure");
        FigureDraft::new(id, path, kind).expect("draft")
    }

    #[test]
    fn the_figure_fields_read_and_parse_a_circle() {
        let path = Path::circle([Length::ZERO, Length::ZERO], millimetres(40)).expect("circle");
        let mut draft = figure_draft(Id::new(1).expect("id"), &path);
        assert_eq!(draft.fields.radius, 40.0);

        draft.fields.radius = 60.0;
        let parsed = draft.parse(Lang::En).expect("a wider circle");
        assert_eq!(parsed.shape(), Some(PathShape::Circle), "the tag survives");
        assert_eq!(parsed.circle_frame().expect("frame").radius, millimetres(60));
        assert_eq!(parsed.entries().len(), 4, "a circle keeps its four quarter arcs");
    }

    #[test]
    fn the_figure_fields_read_and_parse_a_rectangle() {
        let path =
            Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(100), millimetres(50)]).expect("rectangle");
        let mut draft = figure_draft(Id::new(1).expect("id"), &path);
        assert_eq!(draft.fields.width, 100.0);
        assert_eq!(draft.fields.height, 50.0);

        draft.fields.width = 130.0;
        draft.fields.height = 70.0;
        let parsed = draft.parse(Lang::En).expect("a wider rectangle");
        assert_eq!(parsed.shape(), Some(PathShape::Rectangle), "the tag survives");
        let frame = parsed.rectangle_frame().expect("frame");
        assert_eq!((frame.width, frame.height), (millimetres(130), millimetres(70)));
    }

    #[test]
    fn the_figure_fields_read_and_parse_a_polygon() {
        let path =
            Path::regular_polygon([Length::ZERO, Length::ZERO], [millimetres(30), Length::ZERO], 6).expect("hexagon");
        let mut draft = figure_draft(Id::new(1).expect("id"), &path);
        assert_eq!(draft.fields.sides, 6);
        assert_eq!(draft.fields.radius, 30.0);

        draft.fields.sides = 8;
        draft.fields.radius = 50.0;
        let parsed = draft.parse(Lang::En).expect("an octagon");
        assert_eq!(parsed.shape(), Some(PathShape::RegularPolygon), "the tag survives");
        let frame = parsed.polygon_frame().expect("frame");
        assert_eq!(frame.corners.len(), 8, "the side count is re-cut");
        assert_eq!(frame.radius, millimetres(50), "the radius follows the field's number");
    }

    #[test]
    fn the_figure_fields_read_and_parse_a_single_arc() {
        let path = Path::arc_from_center(
            [Length::ZERO, Length::ZERO],
            [millimetres(50), Length::ZERO],
            [Length::ZERO, millimetres(50)],
        )
        .expect("quarter arc");
        let segment = path.entries().first().expect("one segment").id();
        let mut draft = figure_draft(Id::new(1).expect("id"), &path);
        assert_eq!(draft.fields.radius, 50.0);
        assert_eq!(draft.fields.end_angle, 90.0);

        draft.fields.radius = 70.0;
        draft.fields.end_angle = 45.0;
        let parsed = draft.parse(Lang::En).expect("a shorter, wider arc");
        let frame = parsed.arc_frame(segment).expect("the segment id survives");
        assert_eq!(frame.radius, millimetres(70));
        assert_eq!(frame.end_angle().expect("end angle"), Degrees::from_millidegrees(45_000));
    }

    #[test]
    fn the_figure_fields_refuse_a_value_the_document_cannot_hold() {
        let path = Path::circle([Length::ZERO, Length::ZERO], millimetres(40)).expect("circle");
        let mut circle = figure_draft(Id::new(1).expect("id"), &path);
        circle.fields.radius = 0.0;
        assert!(circle.parse(Lang::En).is_err(), "a circle needs a positive radius");

        let polygon =
            Path::regular_polygon([Length::ZERO, Length::ZERO], [millimetres(30), Length::ZERO], 6).expect("hexagon");
        let mut draft = figure_draft(Id::new(1).expect("id"), &polygon);
        draft.fields.sides = 2;
        assert!(draft.parse(Lang::En).is_err(), "two sides are not a polygon");
        draft.fields.sides = 129;
        assert!(draft.parse(Lang::En).is_err(), "the polygon cap is 128 sides");

        let arc = Path::arc_from_center(
            [Length::ZERO, Length::ZERO],
            [millimetres(50), Length::ZERO],
            [Length::ZERO, millimetres(50)],
        )
        .expect("quarter arc");
        let mut draft = figure_draft(Id::new(1).expect("id"), &arc);
        draft.fields.end_angle = 0.0;
        assert!(draft.parse(Lang::En).is_err(), "an end angle on the start would have no sweep");
    }

    #[test]
    fn applying_a_figure_is_one_command_and_one_undo_entry() {
        let path = Path::circle([Length::ZERO, Length::ZERO], millimetres(40)).expect("circle");
        let (mut session, id) = path_project(path.clone());
        let before = session.project().revision();
        let mut draft = figure_draft(id, &path);
        draft.fields.radius = 70.0;
        replace_path(&mut session, id, draft.parse(Lang::En).expect("parse"), None).expect("replace the figure");

        assert_eq!(session.project().revision(), before.checked_next().expect("revision"), "one revision per commit");
        assert_eq!(
            session.project().object_path(id).expect("path").circle_frame().expect("frame").radius,
            millimetres(70)
        );
        session.undo().expect("undo");
        assert_eq!(
            session.project().object_path(id).expect("path").circle_frame().expect("frame").radius,
            millimetres(40),
            "one undo restores the figure"
        );
    }

    #[test]
    fn a_dragged_figure_field_is_one_undo_entry() {
        let path = Path::circle([Length::ZERO, Length::ZERO], millimetres(40)).expect("circle");
        let (mut session, id) = path_project(path.clone());
        let scope = session.edit_scope();
        for radius in [50.0, 60.0, 70.0] {
            let mut draft = figure_draft(id, &path);
            draft.fields.radius = radius;
            let parsed = draft.parse(Lang::En).expect("a wider circle");
            replace_path(&mut session, id, parsed, Some(scope)).expect("the field writes while the hand moves");
        }
        session.end_edit();
        assert_eq!(
            session.project().object_path(id).expect("path").circle_frame().expect("frame").radius,
            millimetres(70)
        );
        session.undo().expect("undo the drag");
        assert_eq!(
            session.project().object_path(id).expect("path").circle_frame().expect("frame").radius,
            millimetres(40),
            "one undo returns the whole drag"
        );
    }

    #[test]
    fn a_constructive_body_keeps_the_tag_of_the_figure_it_owns() {
        use model::Constructive;

        let path =
            Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(100), millimetres(50)]).expect("rectangle");
        let body = Constructive::extrude(path.clone(), millimetres(18)).expect("body");
        let mut project = sample_project();
        let root = project.root().id();
        let id =
            project.add_object(root, "Top", Placement::IDENTITY, Geometry::Constructive(body)).expect("add the body");
        let mut session = Session::with_directory(project, sample_catalog());

        let summary = object_summary(session.project(), id).expect("summary");
        let stored = summary.path.as_ref().expect("a body carries the path it owns");
        assert_eq!(stored, &path);
        assert_eq!(summary.contour.as_ref(), Some(&rectangle(100, 50)), "the ring is still reported");

        let mut draft = figure_draft(id, stored);
        draft.fields.width = 140.0;
        replace_path(&mut session, id, draft.parse(Lang::En).expect("parse"), None).expect("replace the body path");
        let body = session.project().object(id).expect("object").geometry().as_constructive().expect("body");
        assert_eq!(body.path().shape(), Some(PathShape::Rectangle), "the tag survives the card edit");
        assert_eq!(body.contour().expect("ring").bounds_micrometres(), ([-20_000, 0], [120_000, 50_000]));
    }

    /// Draws the object card for one session and returns the texts it painted.
    fn drew_card(session: &mut Session, id: Id) -> Vec<String> {
        drew_card_in_mode(session, id, false)
    }

    /// Draws the object card with the viewport either owning the working copy or not.
    fn drew_card_in_mode(session: &mut Session, id: Id, contour_editing: bool) -> Vec<String> {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        crate::set_language(&ctx, Lang::En);
        let mut card = ObjectCard::default();
        let output = ctx.run_ui(Default::default(), |ui| {
            card.show(ui, session, id, None, contour_editing, true);
        });
        let texts = drawn_text(&output.shapes);
        output.drop_without_applying_deltas();
        texts
    }

    /// Whether the card drew a text that contains `needle`.
    fn drew(texts: &[String], needle: &str) -> bool {
        texts.iter().any(|text| text.contains(needle))
    }

    /// How many drawn texts say exactly `needle`, which a field label does once.
    fn count_exactly(texts: &[String], needle: &str) -> usize {
        texts.iter().filter(|text| *text == needle).count()
    }

    #[test]
    fn a_live_contour_edit_states_itself_once_and_offers_no_collapse() {
        let (mut session, id) = constructive_session();
        let texts = drew_card_in_mode(&mut session, id, true);
        assert!(texts.iter().any(|text| text.starts_with("Editing the contour in the viewport")), "{texts:?}");
        assert_eq!(
            texts.iter().filter(|text| text.contains("viewport")).count(),
            1,
            "one state, one sentence: {texts:?}"
        );
        assert!(!drew(&texts, "Collapse"), "a collapse would make the working copy stale: {texts:?}");
        assert!(!drew(&texts, "Edit contour"), "the mode is already running: {texts:?}");
    }

    #[test]
    fn the_card_draws_only_the_blocks_the_selected_kind_can_use() {
        let (project, id) = object_project();
        let mut mesh = Session::with_directory(project, sample_catalog());
        let mesh = drew_card(&mut mesh, id);
        assert!(drew(&mesh, "Edit mesh"), "a mesh is edited element by element: {mesh:?}");
        assert!(drew(&mesh, "Vertices"), "and its counts are its measure: {mesh:?}");
        assert!(!drew(&mesh, "Edit contour"), "a baked mesh has no ring to reshape: {mesh:?}");
        assert!(!drew(&mesh, "Collapse"), "a mesh is already a mesh: {mesh:?}");
        assert!(!drew(&mesh, "Width"), "and it stores no parameter to type: {mesh:?}");

        let sphere = Primitive::sphere(millimetres(400), 24, 12).expect("sphere");
        let (mut primitive, id) = primitive_session(sphere);
        let primitive = drew_card(&mut primitive, id);
        for field in ["Radius", "Sides", "Bands"] {
            assert_eq!(count_exactly(&primitive, field), 1, "a sphere has one `{field}` field: {primitive:?}");
        }
        assert!(drew(&primitive, "Collapse to mesh"), "a primitive can be baked into a mesh: {primitive:?}");
        assert!(
            !drew(&primitive, "Edit mesh"),
            "its elements are derived, so it cannot be edited as one: {primitive:?}"
        );
        assert!(!drew(&primitive, "Edit contour"), "and it has no ring to reshape: {primitive:?}");

        // A cone shows its two circles, its height and its sides, and no band count: it has no poles.
        let cone = Primitive::cone(millimetres(40), millimetres(12), millimetres(90), 24).expect("cone");
        let (mut cone_session, cone_id) = primitive_session(cone);
        let cone = drew_card(&mut cone_session, cone_id);
        for field in ["Radius", "Top radius", "Height", "Sides"] {
            assert_eq!(count_exactly(&cone, field), 1, "a cone has one `{field}` field: {cone:?}");
        }
        assert!(!drew(&cone, "Bands"), "a cone has no latitude bands: {cone:?}");

        // A body grown from a tagged figure is edited by its fields, and one grown from a bare ring
        // by its corners; neither offers the other's editor.
        let figure = Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(100), millimetres(50)]).expect("ring");
        let body = Constructive::extrude(figure, millimetres(18)).expect("body");
        let mut project = sample_project();
        let root = project.root().id();
        let id = project.add_object(root, "Top", Placement::IDENTITY, Geometry::Constructive(body)).expect("body");
        let mut figure_session = Session::with_directory(project, sample_catalog());
        let figure = drew_card(&mut figure_session, id);
        assert!(drew(&figure, "Edit contour"), "a body is reshaped in the viewport: {figure:?}");
        assert!(drew(&figure, "Collapse to mesh"), "and can be baked: {figure:?}");
        assert!(!drew(&figure, "Edit mesh"), "but not before it is baked: {figure:?}");
        assert!(!drew(&figure, "Apply contour"), "a tagged figure is edited by its fields: {figure:?}");
        // The base rectangle of a body is its plan and the height is the sweep, so the three sides a
        // box cell used to show are the three fields it shows now (ADR 0138).
        for field in ["Width", "Depth", "Height"] {
            assert_eq!(count_exactly(&figure, field), 1, "a body has one `{field}` field: {figure:?}");
        }

        let (mut ring, id) = constructive_session();
        let ring = drew_card(&mut ring, id);
        assert!(drew(&ring, "Apply contour"), "a ring with no figure tag is edited as corners: {ring:?}");
        assert!(!drew(&ring, "Edit mesh"), "and still cannot be edited element by element: {ring:?}");

        let path =
            Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(100), millimetres(50)]).expect("rectangle");
        let (mut path_session, id) = path_project(path);
        let path = drew_card(&mut path_session, id);
        assert!(drew(&path, "Edit contour"), "a drawing is reshaped in the viewport: {path:?}");
        assert!(!drew(&path, "Collapse"), "a drawing has no parameters to bake: {path:?}");
        assert!(!drew(&path, "Edit mesh"), "and no mesh to edit: {path:?}");
    }

    #[test]
    fn the_figure_card_draws_a_number_and_its_unit_and_no_apply() {
        let path =
            Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(100), millimetres(50)]).expect("rectangle");
        let (mut session, id) = path_project(path);
        let texts = drew_card(&mut session, id);
        assert!(texts.iter().any(|text| text == "100"), "the width is the field's own number: {texts:?}");
        assert!(texts.iter().any(|text| text == "50"), "the height too: {texts:?}");
        assert!(texts.iter().any(|text| text == "mm"), "and its unit is drawn outside the box: {texts:?}");
        assert!(
            !texts.iter().any(|text| text.contains("Apply")),
            "a number no longer waits behind an Apply button: {texts:?}"
        );
    }

    #[test]
    fn the_primitive_card_draws_numbers_and_their_units_and_no_apply() {
        let primitive = Primitive::sphere(millimetres(25), 20, 8).expect("the card has fields for it");
        let (mut session, id) = primitive_session(primitive);
        let texts = drew_card(&mut session, id);
        assert!(texts.iter().any(|text| text == "25"), "the radius is the field's own number: {texts:?}");
        assert!(texts.iter().any(|text| text == "20"), "the side count too: {texts:?}");
        assert!(texts.iter().any(|text| text == "8"), "and the bands: {texts:?}");
        assert!(texts.iter().any(|text| text == "mm"), "the unit is drawn outside the box: {texts:?}");
        assert!(
            !texts.iter().any(|text| text.contains("Apply")),
            "a parameter no longer waits behind an Apply button: {texts:?}"
        );
    }

    fn drawn_text(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        use egui::epaint::Shape;
        fn walk(shape: &Shape, out: &mut Vec<String>) {
            match shape {
                Shape::Text(text) => out.push(text.galley.text().to_owned()),
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for clipped in shapes {
            walk(&clipped.shape, &mut out);
        }
        out
    }

    fn card_texts(lang: Lang) -> (Vec<String>, u64, bool) {
        let (mut session, id) = constructive_session();
        let revision = session.project().revision().get();
        let undo = session.can_undo();
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        crate::set_language(&ctx, lang);
        let mut card = ObjectCard::default();
        let output = ctx.run_ui(Default::default(), |ui| {
            card.show(ui, &mut session, id, None, false, true);
        });
        let texts = drawn_text(&output.shapes);
        output.drop_without_applying_deltas();
        (texts, revision, undo)
    }

    #[test]
    fn switching_the_language_redraws_a_card_without_touching_history() {
        let (english, english_revision, english_undo) = card_texts(Lang::En);
        let (russian, russian_revision, russian_undo) = card_texts(Lang::Ru);
        assert!(english.iter().any(|text| text.starts_with("Contour segments")), "{english:?}");
        assert!(russian.iter().any(|text| text.starts_with("Сегментов контура")), "{russian:?}");
        assert_ne!(english, russian, "the same card draws different words");
        assert_eq!(english_revision, russian_revision, "a language switch moves no revision");
        assert_eq!(english_undo, russian_undo, "a language switch leaves the undo stack alone");
    }

    /// A sample session whose render-material library holds one decorated board, worn by `object`.
    fn board_session(object: Id) -> Session {
        use engine::NodeMaterialSet;
        use materials::{Base, Catalog, Decor, DecorProjection, Library, Material, MaterialId};

        let mm = |value: i64| Length::from_millimetres(value).expect("whole millimetres");
        let decor = Decor::mapped(
            "textures/oak.png",
            mm(600),
            mm(600),
            [mm(-40), mm(15)],
            materials::Turns::ALONG,
            DecorProjection::Planar,
        )
        .expect("a decor");
        let base = Base::new([0.6, 0.45, 0.25], Some(decor), 0.7, 0.0, 1.5, 0.0, [0.0; 3]).expect("a base");
        let board = Material::of_base(MaterialId::new(1).expect("id"), "Oak", base).expect("a record");
        let (project, _) = object_project();
        let mut session =
            Session::new(project).with_materials(Catalog::from(Library::new([board]).expect("a library")));
        let params =
            crate::command::json(&NodeMaterialSet { node: object, material: model::MaterialRef::new(1), finish: None })
                .expect("parameters");
        session.dispatch(engine::node_cmds::NODE_MATERIAL_SET_ID, &params).expect("assign the board");
        session.mark_saved();
        session
    }

    #[test]
    fn the_object_card_draws_picture_placement_and_dispatches_node_decor_set() {
        let (_, object) = object_project();
        let mut session = board_session(object);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::theme::install(&ctx);
        crate::set_language(&ctx, Lang::En);
        let mut card = ObjectCard::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 600.0));
        let _ = crate::section::opening::card(&ctx, screen, |ui| {
            ui.set_max_width(300.0);
            card.show(ui, &mut session, object, None, false, true);
        });
        let mut draw = |session: &mut Session, events: Vec<egui::Event>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 600.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.set_max_width(300.0);
                    card.show(ui, session, object, None, false, true);
                },
            );
            output.textures_delta.clear();
            output
        };
        let first = draw(&mut session, Vec::new());
        let texts = drawn_text(&first.shapes);
        assert!(texts.iter().any(|text| text == "Picture placement"), "{texts:?}");
        assert!(texts.iter().any(|text| text == "The material record's numbers"), "{texts:?}");
        assert!(texts.iter().any(|text| text.contains("600")), "{texts:?}");
        let update = first.platform_output.accesskit_update.as_ref().expect("accessibility is on");
        let at = update
            .nodes
            .iter()
            .find_map(|(_, node)| {
                if node.role() != egui::accesskit::Role::SpinButton {
                    return None;
                }
                if (node.numeric_value()? - 600.0).abs() > 1.0e-6 {
                    return None;
                }
                let bounds = node.bounds()?;
                Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
            })
            .expect("the tile-width field shows the record's number");
        let _ = draw(&mut session, vec![egui::Event::PointerMoved(at)]);
        let _ = draw(
            &mut session,
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let _ = draw(
            &mut session,
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let _ = draw(&mut session, vec![egui::Event::Text("250".to_owned())]);
        let before = session.project().revision();
        let _ = draw(
            &mut session,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let stored = session.project().object(object).and_then(|object| object.decor()).expect("a mapping");
        assert_eq!(stored.scale(), Length::from_millimetres(250).expect("mm"), "the typed number landed");
        assert_eq!(session.project().revision().get(), before.get() + 1, "one settled edit is one revision");
        session.undo().expect("one undo");
        assert_eq!(session.project().object(object).and_then(|object| object.decor()), None);
    }

    #[test]
    fn an_object_whose_record_names_no_picture_draws_no_picture_placement() {
        let (project, object) = object_project();
        let mut session = Session::with_directory(project, sample_catalog());
        let texts = drew_card(&mut session, object);
        assert!(!drew(&texts, "Picture placement"), "{texts:?}");
        assert!(!drew(&texts, "Tile width"), "{texts:?}");
    }
    fn profile_session() -> (Session, Id) {
        let mut project = sample_project();
        let root = project.root().id();
        let member = ProfileMember::new(
            Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(40), millimetres(20)]).expect("section"),
            None,
            ProfileGuide::bent(millimetres(300), millimetres(120), Length::from_micrometres(-40_000))
                .expect("bent guide"),
            SectionPlacement {
                mirror_x: true,
                mirror_y: false,
                turn: Degrees::from_millidegrees(45_000),
                offset_x: millimetres(2),
                offset_y: Length::ZERO,
            },
            ProfileEnds {
                start: EndTreatment {
                    trim: millimetres(10),
                    cut: EndCut::Width { angle: Degrees::from_millidegrees(30_000) },
                },
                end: EndTreatment::default(),
            },
        )
        .expect("profile member");
        let id = project
            .add_object(root, "Plinth", Placement::IDENTITY, Geometry::Profile(member))
            .expect("add the profile");
        (Session::with_directory(project, sample_catalog()), id)
    }

    #[test]
    fn summary_reports_a_profile_member_with_its_record() {
        let (session, id) = profile_session();
        let summary = object_summary(session.project(), id).expect("summary");
        assert_eq!(summary.kind, Message::PrimitiveBadgeProfile);
        assert!(!summary.is_mesh, "the mesh is derived");
        let member = summary.profile.as_ref().expect("the profile record");
        assert_eq!(member.guide(), session.project().object_profile(id).expect("profile").guide());
        assert!(!offers_contour_edit(&summary), "a profile stores a section and a guide, not an outline");
        assert_eq!(source_truth(&summary), Message::ProfileSourceTruth);
    }

    #[test]
    fn the_profile_card_draws_its_three_groups_and_keeps_the_document_while_idle() {
        let (mut session, id) = profile_session();
        let before = session.project().revision();
        let texts = drew_card(&mut session, id);
        for label in [
            "Parameters",
            "Contour",
            "Straight",
            "Bent",
            "Length X",
            "Length Y",
            "Bend radius",
            "Generatrix and end treatment",
            "Mirror X",
            "Mirror Y",
            "Turn",
            "Offset X",
            "Offset Y",
            "Tangent angle",
            "Start",
            "End",
            "Trim",
            "Cut",
            "No cut",
            "Width cut",
            "Cut angle",
            "Finishes",
            "Class",
            "Surface",
        ] {
            assert!(drew(&texts, label), "the profile card is missing {label}: {texts:?}");
        }
        assert_eq!(session.project().revision(), before, "drawing the card moves nothing");
    }

    #[test]
    fn the_section_contour_is_replaced_through_its_own_command_in_one_undo_entry() {
        let (mut session, id) = profile_session();
        let original = session.project().object_profile(id).expect("profile").section().clone();
        let round = Path::circle([Length::ZERO, Length::ZERO], millimetres(12)).expect("a round section");
        replace_profile(&mut session, id, ProfileEdit::Contour { section: Some(round.clone()), record: None }, None)
            .expect("replace the section contour");
        assert_eq!(session.project().object_profile(id).expect("profile").section(), &round);
        session.undo().expect("one undo restores the section");
        assert_eq!(session.project().object_profile(id).expect("profile").section(), &original);
    }

    #[test]
    fn the_profile_fields_read_and_parse_the_stored_member() {
        let (session, id) = profile_session();
        let member = session.project().object_profile(id).expect("profile").clone();
        let mut draft = ProfileDraft::new(id, &member);
        assert_eq!(draft.parse_guide(Lang::En), Ok(member.guide()));
        assert_eq!(draft.parse_section(Lang::En), Ok(member.placement()));
        assert_eq!(draft.parse_ends(Lang::En), Ok(member.ends()));
        assert_eq!(draft.parse_orientation(Lang::En), Ok(member.orientation()));
        draft.orientation = 30.0;
        draft.length_y = 150.0;
        draft.turn = 90.0;
        draft.mirror_y = true;
        draft.end_trim = 25.0;
        draft.end_cut = ProfileCutKind::Height;
        draft.end_angle = -30.0;
        match draft.parse_guide(Lang::En) {
            Ok(ProfileGuide::Bent { length_y, .. }) => assert_eq!(length_y, millimetres(150)),
            other => panic!("expected a bent guide, got {other:?}"),
        }
        assert_eq!(draft.parse_section(Lang::En).expect("a section").turn, Degrees::from_millidegrees(90_000));
        let ends = draft.parse_ends(Lang::En).expect("ends");
        assert_eq!(ends.end.trim, millimetres(25));
        assert_eq!(ends.end.cut, EndCut::Height { angle: Degrees::from_millidegrees(-30_000) });
        assert_eq!(draft.parse_orientation(Lang::En), Ok(Degrees::from_millidegrees(30_000)));
        draft.orientation = 90.0;
        assert!(draft.parse_orientation(Lang::En).is_err(), "a tangent angle at 90° is refused");
    }

    #[test]
    fn the_tangent_angle_is_one_undo_entry_through_its_own_command() {
        let (mut session, id) = profile_session();
        let original = session.project().object_profile(id).expect("profile").orientation();
        let turned = Degrees::from_millidegrees(25_000);
        replace_profile(&mut session, id, ProfileEdit::Orientation(turned), None).expect("set the tangent angle");
        assert_eq!(session.project().object_profile(id).expect("profile").orientation(), turned);
        let straight = session.project().object_profile(id).expect("profile").orientation();
        session.undo().expect("one undo");
        assert_eq!(session.project().object_profile(id).expect("profile").orientation(), original);
        let before = session.project().revision();
        let refused =
            replace_profile(&mut session, id, ProfileEdit::Orientation(Degrees::from_millidegrees(90_000)), None);
        assert!(refused.is_err(), "a right angle is refused");
        assert_eq!(session.project().revision(), before, "a refusal writes nothing");
        let current = session.project().object_profile(id).expect("profile").orientation();
        assert_eq!(current, original);
        assert_ne!(straight, original);
    }

    #[test]
    fn the_profile_card_carries_k3s_three_groups_in_russian_too() {
        let (mut session, id) = profile_session();
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        crate::set_language(&ctx, Lang::Ru);
        let mut card = ObjectCard::default();
        let output = ctx.run_ui(Default::default(), |ui| {
            card.show(ui, &mut session, id, None, false, true);
        });
        let texts = drawn_text(&output.shapes);
        output.drop_without_applying_deltas();
        for label in ["Параметры", "Параметры", "Образующая и обработка концов", "Угол наклона", "Отделка", "Класс"]
        {
            assert!(drew(&texts, label), "the Russian profile card is missing {label}: {texts:?}");
        }
    }

    #[test]
    fn a_profile_field_edit_is_one_undo_entry_through_its_command() {
        let (mut session, id) = profile_session();
        let original = session.project().object_profile(id).expect("profile").guide();
        let straight = ProfileGuide::straight(millimetres(500)).expect("straight");
        replace_profile(&mut session, id, ProfileEdit::Guide(straight), None).expect("set the guide");
        assert_eq!(session.project().object_profile(id).expect("profile").guide(), straight);
        session.undo().expect("one undo");
        assert_eq!(session.project().object_profile(id).expect("profile").guide(), original, "the guide is back");
        let before = session.project().revision();
        let too_much = ProfileEnds {
            start: EndTreatment { trim: millimetres(4_000), cut: EndCut::None },
            end: EndTreatment::default(),
        };
        let refused = replace_profile(&mut session, id, ProfileEdit::Ends(too_much), None);
        assert!(refused.is_err(), "trims past the guide length are refused");
        assert_eq!(session.project().revision(), before, "a refusal writes nothing");
    }

    /// A sweep body swept straight up 100 mm from a 20 x 10 mm rectangle section (F3).
    fn sweep_card_session() -> (Session, Id) {
        let section =
            Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(20), millimetres(10)]).expect("section");
        let stations = vec![
            model::SweepStation::at([Length::ZERO; 3]),
            model::SweepStation::at([Length::ZERO, Length::ZERO, millimetres(100)]),
        ];
        let sweep = model::Sweep::new(stations, Degrees::ZERO, model::SweepEnds::NONE).expect("sweep");
        let body = Constructive::new(section, Vec::new(), vec![model::Feature::Sweep(sweep)]).expect("body");
        let mut project = sample_project();
        let root = project.root().id();
        let id = project.add_object(root, "Swept", Placement::IDENTITY, Geometry::Constructive(body)).expect("object");
        (Session::with_directory(project, sample_catalog()), id)
    }

    /// A loft body through three square sections at z = 0, 50 and 100 mm (F2).
    fn loft_card_session() -> (Session, Id) {
        let square = |size: i64| {
            Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(size), millimetres(size)]).expect("a square")
        };
        let placed =
            |z: i64| Placement::new(geom::DVec3::new(0.0, 0.0, z as f64), geom::DQuat::IDENTITY).expect("a placement");
        let body = Constructive::loft(
            vec![
                model::LoftSection::new(square(20), Placement::IDENTITY),
                model::LoftSection::new(square(14), placed(50)),
                model::LoftSection::new(square(8), placed(100)),
            ],
            model::SweepEnds::NONE,
        )
        .expect("a loft body");
        let mut project = sample_project();
        let root = project.root().id();
        let id = project.add_object(root, "Lofted", Placement::IDENTITY, Geometry::Constructive(body)).expect("object");
        (Session::with_directory(project, sample_catalog()), id)
    }

    #[test]
    fn the_loft_card_lists_the_ordered_sections_and_edits_through_the_loft_commands() {
        let (mut session, id) = loft_card_session();
        let texts = drew_card(&mut session, id);
        for label in ["Loft", "Start", "End", "Section 1", "Section 2", "Section 3", "Capped"] {
            assert!(drew(&texts, label), "the loft card is missing {label}: {texts:?}");
        }
        assert_eq!(count_exactly(&texts, "Loft"), 1, "one title: {texts:?}");

        let ends = model::SweepEnds { start: model::SweepEnd::Cap, end: model::SweepEnd::Collapse };
        replace_loft(&mut session, id, LoftEdit::Ends(ends), None).expect("set the ends");
        assert_eq!(session.project().object_loft(id).expect("loft").ends(), ends);
        session.undo().expect("one undo");
        assert_eq!(session.project().object_loft(id).expect("loft").ends(), model::SweepEnds::NONE);

        replace_loft(&mut session, id, LoftEdit::Reorder(vec![1, 0, 2]), None).expect("reorder");
        assert_eq!(session.project().object_loft(id).expect("loft").sections()[0].placement().translation().z, 50.0);
        session.undo().expect("one undo");
        assert_eq!(session.project().object_loft(id).expect("loft").sections()[0].placement().translation().z, 0.0);

        replace_loft(&mut session, id, LoftEdit::Remove(1), None).expect("remove the waist");
        assert_eq!(session.project().object_loft(id).expect("loft").sections().len(), 2);
        session.undo().expect("one undo");
        assert_eq!(session.project().object_loft(id).expect("loft").sections().len(), 3);

        // A removal that would leave one section is refused and writes nothing.
        replace_loft(&mut session, id, LoftEdit::Remove(0), None).expect("drop the first of three");
        let before = session.project().revision();
        assert!(replace_loft(&mut session, id, LoftEdit::Remove(0), None).is_err(), "one section is refused");
        assert_eq!(session.project().revision(), before, "a refusal writes nothing");
    }

    #[test]
    fn the_sweep_card_shows_its_parameters_and_edits_through_the_sweep_commands() {
        let (mut session, id) = sweep_card_session();
        let texts = drew_card(&mut session, id);
        for label in ["Sweep", "Tangent angle", "Start", "End", "Station 1", "Station 2", "Scale", "Twist"] {
            assert!(drew(&texts, label), "the sweep card is missing {label}: {texts:?}");
        }
        assert_eq!(count_exactly(&texts, "Scale"), 2, "one scale row per station: {texts:?}");
        assert_eq!(count_exactly(&texts, "Twist"), 2, "one twist row per station: {texts:?}");

        // Each accepted row is one command and one undo entry: the angle, an end closure, a scale
        // and a twist all land in the stored sweep.
        let orientation = Degrees::from_millidegrees(25_000);
        replace_sweep(&mut session, id, SweepEdit::Orientation(orientation), None).expect("set the angle");
        assert_eq!(session.project().object_sweep(id).expect("sweep").orientation(), orientation);
        session.undo().expect("one undo");
        assert_eq!(session.project().object_sweep(id).expect("sweep").orientation(), Degrees::ZERO);

        let ends = model::SweepEnds { start: model::SweepEnd::Cap, end: model::SweepEnd::Collapse };
        replace_sweep(&mut session, id, SweepEdit::Ends(ends), None).expect("set the ends");
        assert_eq!(session.project().object_sweep(id).expect("sweep").ends(), ends);
        session.undo().expect("one undo");
        assert_eq!(session.project().object_sweep(id).expect("sweep").ends(), model::SweepEnds::NONE);

        replace_sweep(&mut session, id, SweepEdit::Scale { station: 1, scale: 400 }, None).expect("taper");
        assert_eq!(session.project().object_sweep(id).expect("sweep").stations()[1].scale, 400);
        session.undo().expect("one undo");
        assert_eq!(session.project().object_sweep(id).expect("sweep").stations()[1].scale, 1_000);

        let twist = Degrees::from_millidegrees(45_000);
        replace_sweep(&mut session, id, SweepEdit::Twist { station: 1, twist }, None).expect("twist");
        assert_eq!(session.project().object_sweep(id).expect("sweep").stations()[1].twist, twist);
        session.undo().expect("one undo");
        assert_eq!(session.project().object_sweep(id).expect("sweep").stations()[1].twist, Degrees::ZERO);

        // A value the document refuses writes nothing and leaves the sweep as it stood.
        let before = session.project().revision();
        let refused = replace_sweep(&mut session, id, SweepEdit::Orientation(Degrees::from_millidegrees(90_000)), None);
        assert!(refused.is_err(), "a right tangent angle is refused");
        assert_eq!(session.project().revision(), before, "a refusal writes nothing");
    }
}
