//! A bent panel: its own panel entity with K3-Mebel's two bent forms.
//!
//! A bent panel is not a straight panel with a bend switch (ADR 0386). It is a separate node kind
//! carrying a validated [`BentForm`] record and the flat, developed body it deforms: material,
//! thickness, banding, machining and cutouts are authored in the developed frame, and the mesh path
//! bends the finished body. The local frame follows K3: the developed direction is perpendicular to
//! the bend axis, the bend axis is local `Y` by default (or local `X` when the axis is along `OX`),
//! and the thickness runs along `Z`. A convex bulge turns toward local `+Z`; a concave one toward
//! `-Z`.

use std::ops::Deref;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use units::{Degrees, Length};

use crate::{
    Appearance, ClassCode, DecorDirection, DecorMapping, Id, ItemId, Panel, PanelDimensionError, PanelNominalSize,
    PivotLocal, Placement, Properties, PropertyError, PropertyValue, SYSTEM_CLASS,
};

/// The largest absolute bend angle, in millidegrees: a whole circle folds the board onto itself.
pub const MAX_BEND_MILLIDEGREES: i64 = 359_999;

/// Smallest tolerance, in millimetres, a derived run must clear to count as a run.
const MIN_RUN_MM: f64 = 1.0e-6;

/// Which local axis of the panel the bend line runs along (K3's «Ось гиба вдоль ОХ»).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BendAxis {
    /// The bend line runs along local `X`; the width curves, the length stays straight (K3's OX).
    X,
    /// The bend line runs along local `Y`; the length curves across the width (K3's OY, default).
    #[default]
    Y,
}

impl BendAxis {
    /// Every axis in picker order.
    pub const ALL: [Self; 2] = [Self::Y, Self::X];

    /// The word the wire and the guide use.
    pub const fn word(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Y => "y",
        }
    }

    /// The other axis, for the card's two-state choice.
    pub const fn other(self) -> Self {
        match self {
            Self::X => Self::Y,
            Self::Y => Self::X,
        }
    }
}

/// The validated form of a bent panel: one of K3-Mebel's two bent panel types.
///
/// Both forms are in the panel's developed frame: `width` is the length of the unbent end (along the
/// bend axis) and the other dimension is derived from the bend. `concave` flips the bulge toward
/// local `-Z`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum BentForm {
    /// K3's «Гнутая стенка»: two straight legs joined by a circular arc.
    Wall {
        /// Length of the first straight leg, L1.
        leg_a: Length,
        /// Length of the second straight leg, L2.
        leg_b: Length,
        /// The bend angle A in degrees, 0 < A < 360.
        angle: Degrees,
        /// Bend radius R.
        radius: Length,
        /// Width W: the straight dimension along the bend axis.
        width: Length,
        /// Axial symmetry: when set, both legs must have the same length.
        #[serde(default)]
        symmetric: bool,
        /// Axis the bend line runs along.
        #[serde(default)]
        axis: BendAxis,
        /// Whether the bulge turns toward local `-Z` instead of `+Z`.
        #[serde(default)]
        concave: bool,
    },
    /// K3's «Стенка-дуга»: one circular arc over the whole chord.
    Arc {
        /// Chord C between the two ends of the bent edge.
        chord: Length,
        /// Sagitta H of the bulge, positive; the concavity flag carries the direction.
        sagitta: Length,
        /// Width W: the straight dimension along the bend axis.
        width: Length,
        /// Shift T along the thickness, as K3 states it.
        #[serde(default)]
        shift: Length,
        /// Axis the bend line runs along.
        #[serde(default)]
        axis: BendAxis,
        /// Whether the bulge turns toward local `-Z` instead of `+Z`.
        #[serde(default)]
        concave: bool,
    },
}

/// Why a bent-panel record is not a usable bent panel.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum BendError {
    /// The radius is zero or negative.
    #[error("bend radius must be positive, got {radius}")]
    RadiusNotPositive {
        /// The rejected radius.
        radius: Length,
    },
    /// A straight leg is zero or negative.
    #[error("bend leg length must be positive, got {leg}")]
    LegNotPositive {
        /// The rejected leg length.
        leg: Length,
    },
    /// The width is zero or negative.
    #[error("bent panel width must be positive, got {width}")]
    WidthNotPositive {
        /// The rejected width.
        width: Length,
    },
    /// The chord is zero or negative.
    #[error("bent panel chord must be positive, got {chord}")]
    ChordNotPositive {
        /// The rejected chord.
        chord: Length,
    },
    /// The bend angle is zero, negative or a whole circle.
    #[error("bend angle must be between 0° and 360°, got {angle}")]
    AngleOutOfRange {
        /// The rejected angle.
        angle: Degrees,
    },
    /// A symmetric wall was given two different legs.
    #[error("a symmetric bent wall needs equal legs, got {leg_a} and {leg_b}")]
    AsymmetricLegs {
        /// The first leg.
        leg_a: Length,
        /// The second leg.
        leg_b: Length,
    },
    /// The sagitta is zero or negative.
    #[error("bend sagitta must be positive, got {sagitta}")]
    SagittaNotPositive {
        /// The rejected sagitta.
        sagitta: Length,
    },
    /// The sagitta is deeper than a semicircle over the chord reaches.
    #[error("bend sagitta {sagitta} is too deep for chord {chord}; the deepest arc reaches {max}")]
    ArcTooDeep {
        /// The rejected sagitta.
        sagitta: Length,
        /// The chord.
        chord: Length,
        /// Half the chord, the largest sagitta a semicircle has.
        max: Length,
    },
    /// The shift along the thickness exceeds the document's length ceiling.
    #[error("bend shift {shift} is outside the usable range")]
    ShiftOutOfRange {
        /// The rejected shift.
        shift: Length,
    },
    /// The developed length exceeds the document's panel ceiling.
    #[error("bent panel developed length {developed} exceeds the maximum {max}")]
    DevelopedTooLong {
        /// The derived developed length.
        developed: Length,
        /// The panel length ceiling.
        max: Length,
    },
}

/// The derived numbers of one bent form.
///
/// Millimetres and radians are boundary values for the geometry layers; the model stores integer
/// micrometres and millidegrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BendShape {
    radius_mm: f64,
    turn_rad: f64,
    arc_length_mm: f64,
    first_run_mm: f64,
    second_run_mm: f64,
    chord_mm: f64,
    developed_mm: f64,
    axis: BendAxis,
    shift_mm: f64,
}

impl BendShape {
    /// Radius of the arc in millimetres, positive.
    pub const fn radius_mm(self) -> f64 {
        self.radius_mm
    }

    /// Signed total turn of the arc in radians; positive bulges toward `+Z`.
    pub const fn turn_rad(self) -> f64 {
        self.turn_rad
    }

    /// Length of the arc along the developed mid-surface in millimetres.
    pub const fn arc_length_mm(self) -> f64 {
        self.arc_length_mm
    }

    /// Length of the first straight leg in millimetres.
    pub const fn first_run_mm(self) -> f64 {
        self.first_run_mm
    }

    /// Length of the second straight leg in millimetres.
    pub const fn second_run_mm(self) -> f64 {
        self.second_run_mm
    }

    /// Straight distance between the two ends of the mid-surface, in millimetres.
    pub const fn chord_mm(self) -> f64 {
        self.chord_mm
    }

    /// Total developed length along the mid-surface, in millimetres.
    pub const fn developed_mm(self) -> f64 {
        self.developed_mm
    }

    /// The axis the bend line runs along.
    pub const fn axis(self) -> BendAxis {
        self.axis
    }

    /// Shift along the thickness, signed millimetres.
    pub const fn shift_mm(self) -> f64 {
        self.shift_mm
    }
}

impl BentForm {
    /// The panel's width W, along the bend axis.
    pub const fn width(self) -> Length {
        match self {
            Self::Wall { width, .. } | Self::Arc { width, .. } => width,
        }
    }

    /// The axis the bend line runs along.
    pub const fn axis(self) -> BendAxis {
        match self {
            Self::Wall { axis, .. } | Self::Arc { axis, .. } => axis,
        }
    }

    /// Whether the bulge turns toward local `-Z`.
    pub const fn concave(self) -> bool {
        match self {
            Self::Wall { concave, .. } | Self::Arc { concave, .. } => concave,
        }
    }

    /// The word the card and report use for the form.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Wall { .. } => "wall",
            Self::Arc { .. } => "arc",
        }
    }

    /// Validates the record and derives its shape.
    pub fn shape(self) -> Result<BendShape, BendError> {
        match self {
            Self::Wall { leg_a, leg_b, angle, radius, width, symmetric, axis, concave } => {
                validate_width(width)?;
                if !radius.is_positive() {
                    return Err(BendError::RadiusNotPositive { radius });
                }
                if !leg_a.is_positive() {
                    return Err(BendError::LegNotPositive { leg: leg_a });
                }
                if !leg_b.is_positive() {
                    return Err(BendError::LegNotPositive { leg: leg_b });
                }
                let millidegrees = angle.millidegrees();
                if millidegrees <= 0 || millidegrees > MAX_BEND_MILLIDEGREES {
                    return Err(BendError::AngleOutOfRange { angle });
                }
                if symmetric && leg_a != leg_b {
                    return Err(BendError::AsymmetricLegs { leg_a, leg_b });
                }
                let magnitude_rad = angle.radians_f64();
                let turn_rad = if concave { -magnitude_rad } else { magnitude_rad };
                let radius_mm = radius.millimetres_f64();
                let arc_length_mm = radius_mm * magnitude_rad;
                let first_run_mm = leg_a.millimetres_f64();
                let second_run_mm = leg_b.millimetres_f64();
                let developed_mm = first_run_mm + arc_length_mm + second_run_mm;
                let developed = length_from_mm(developed_mm);
                if developed.micrometres() > Panel::MAX_LENGTH.micrometres() {
                    return Err(BendError::DevelopedTooLong { developed, max: Panel::MAX_LENGTH });
                }
                let sin = magnitude_rad.sin();
                let cos = magnitude_rad.cos();
                let sign = if concave { -1.0 } else { 1.0 };
                let arc_end_x = first_run_mm + radius_mm * sin;
                let arc_end_z = sign * radius_mm * (1.0 - cos);
                let end_x = arc_end_x + second_run_mm * cos;
                let end_z = arc_end_z + sign * second_run_mm * sin;
                let chord_mm = (end_x * end_x + end_z * end_z).sqrt();
                Ok(BendShape {
                    radius_mm,
                    turn_rad,
                    arc_length_mm,
                    first_run_mm,
                    second_run_mm,
                    chord_mm,
                    developed_mm,
                    axis,
                    shift_mm: 0.0,
                })
            }
            Self::Arc { chord, sagitta, width, shift, axis, concave } => {
                validate_width(width)?;
                if !chord.is_positive() {
                    return Err(BendError::ChordNotPositive { chord });
                }
                if !sagitta.is_positive() {
                    return Err(BendError::SagittaNotPositive { sagitta });
                }
                let half_chord = chord.millimetres_f64() * 0.5;
                let sagitta_mm = sagitta.millimetres_f64();
                if sagitta_mm >= half_chord - MIN_RUN_MM {
                    return Err(BendError::ArcTooDeep { sagitta, chord, max: length_from_mm(half_chord) });
                }
                if shift.micrometres().abs() > Panel::MAX_LENGTH.micrometres() {
                    return Err(BendError::ShiftOutOfRange { shift });
                }
                let radius_mm = (half_chord * half_chord + sagitta_mm * sagitta_mm) / (2.0 * sagitta_mm);
                let half_angle = half_chord.atan2(radius_mm - sagitta_mm);
                let arc_length_mm = 2.0 * radius_mm * half_angle;
                let developed = length_from_mm(arc_length_mm);
                if developed.micrometres() > Panel::MAX_LENGTH.micrometres() {
                    return Err(BendError::DevelopedTooLong { developed, max: Panel::MAX_LENGTH });
                }
                let turn_rad = if concave { -2.0 * half_angle } else { 2.0 * half_angle };
                Ok(BendShape {
                    radius_mm,
                    turn_rad,
                    arc_length_mm,
                    first_run_mm: 0.0,
                    second_run_mm: 0.0,
                    chord_mm: chord.millimetres_f64(),
                    developed_mm: arc_length_mm,
                    axis,
                    shift_mm: shift.millimetres_f64(),
                })
            }
        }
    }

    /// The developed length of the flat panel this form bends.
    pub fn developed_length(self) -> Result<Length, BendError> {
        Ok(length_from_mm(self.shape()?.developed_mm()))
    }

    /// The nominal size of the developed flat panel: length along local X, width along local Y.
    pub fn nominal_size(self) -> Result<PanelNominalSize, BendError> {
        let shape = self.shape()?;
        let developed = length_from_mm(shape.developed_mm());
        let width = self.width();
        let (length, across) = match self.axis() {
            BendAxis::Y => (developed, width),
            BendAxis::X => (width, developed),
        };
        PanelNominalSize::new(length, across)
            .map_err(|_| BendError::DevelopedTooLong { developed, max: Panel::MAX_LENGTH })
    }
}

/// Checks the width W of either form.
fn validate_width(width: Length) -> Result<(), BendError> {
    if !width.is_positive() {
        return Err(BendError::WidthNotPositive { width });
    }
    if width.micrometres() > Panel::MAX_WIDTH.micrometres() {
        return Err(BendError::DevelopedTooLong { developed: width, max: Panel::MAX_WIDTH });
    }
    Ok(())
}

/// Converts a non-negative millimetre measure to a length, or zero when it overflows the type.
fn length_from_mm(value: f64) -> Length {
    if value.is_finite() { Length::from_millimetres_f64(value).unwrap_or(Length::ZERO) } else { Length::ZERO }
}

/// Serialized form of [`BentPanel`]: the current layout, and nothing else.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BentPanelWire {
    panel: Panel,
    form: BentForm,
}

/// A bent panel in the product tree: its own node kind, carrying the validated form and the flat
/// developed board whose finished body it bends.
///
/// The class is born as `10.16` bent panel, so the order package counts it as the shop-made part
/// K3 calls «Гнутая панель»; a straight panel is never bent by a toggle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "BentPanelWire")]
pub struct BentPanel {
    panel: Panel,
    form: BentForm,
}

impl BentPanel {
    /// Why a bent panel cannot be built or read.
    #[allow(dead_code)]
    fn class() -> Option<ClassCode> {
        ClassCode::from_code(101_600)
    }

    /// Creates a bent panel with the given form and the material's fallback thickness.
    pub fn new(
        id: Id,
        name: impl Into<String>,
        form: BentForm,
        material: Option<ItemId>,
        last_known_thickness: Length,
        placement: Placement,
    ) -> Result<Self, BentPanelError> {
        let nominal_size = form.nominal_size()?;
        let mut panel = Panel::new(id, name, nominal_size, material, last_known_thickness, placement)?;
        if let Some(class) = Self::class() {
            panel.set_property(SYSTEM_CLASS, PropertyValue::class(class))?;
        }
        Ok(Self { panel, form })
    }

    /// The stable node id.
    pub const fn id(&self) -> Id {
        self.panel.id()
    }

    /// The user-visible name.
    pub fn name(&self) -> &str {
        self.panel.name()
    }

    /// The placement relative to the parent frame.
    pub const fn placement(&self) -> Placement {
        self.panel.placement()
    }

    /// The bend form record.
    pub const fn form(&self) -> BentForm {
        self.form
    }

    /// The flat developed panel body this form bends.
    pub const fn panel(&self) -> &Panel {
        &self.panel
    }

    /// The flat developed panel body for mutation.
    pub(crate) fn panel_mut(&mut self) -> &mut Panel {
        &mut self.panel
    }

    /// The developed panel's properties, including its class.
    pub const fn properties(&self) -> &Properties {
        self.panel.properties()
    }

    /// The developed panel's properties for mutation inside the crate.
    pub(crate) fn properties_mut(&mut self) -> &mut Properties {
        self.panel.properties_mut()
    }

    /// The panel's pivot offset.
    pub const fn pivot_local(&self) -> PivotLocal {
        self.panel.pivot_local()
    }

    /// The render appearance every surface of this bent panel wears.
    pub const fn render_appearance(&self) -> Option<Appearance> {
        self.panel.render_appearance()
    }

    /// The base render material, when one is assigned.
    pub const fn render_material(&self) -> Option<crate::MaterialRef> {
        self.panel.render_material()
    }

    /// Where this panel places its material's picture on itself.
    pub const fn decor(&self) -> Option<DecorMapping> {
        self.panel.decor()
    }

    /// How this panel orients its material's picture.
    pub const fn decor_direction(&self) -> Option<DecorDirection> {
        self.panel.decor_direction()
    }

    /// Replaces the bend form, validating it and keeping the developed panel's size in step.
    ///
    /// The developed body keeps its material, banding, machining and properties.
    pub(crate) fn replace_form(&mut self, form: BentForm) -> Result<(), BendError> {
        let nominal_size = form.nominal_size()?;
        self.panel.set_nominal_size(nominal_size);
        self.form = form;
        Ok(())
    }

    pub(crate) fn set_name(&mut self, name: impl Into<String>) {
        self.panel.set_name(name);
    }

    pub(crate) fn set_placement(&mut self, placement: Placement) {
        self.panel.set_placement(placement);
    }

    pub(crate) fn set_render_material(&mut self, appearance: Option<Appearance>) {
        self.panel.set_render_material(appearance);
    }

    pub(crate) fn set_decor(&mut self, decor: Option<DecorMapping>) {
        self.panel.set_decor(decor);
    }

    pub(crate) fn set_decor_direction(&mut self, direction: Option<DecorDirection>) {
        self.panel.set_decor_direction(direction);
    }

    pub(crate) fn set_node_id(&mut self, id: Id) {
        self.panel.set_node_id(id);
    }

    pub(crate) fn reassign_machining_ids(&mut self, ids: &[Id]) {
        self.panel.reassign_machining_ids(ids);
    }
}

impl Deref for BentPanel {
    type Target = Panel;

    fn deref(&self) -> &Self::Target {
        &self.panel
    }
}

/// Why a bent panel cannot be built or read.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum BentPanelError {
    /// The bend form does not describe a usable panel.
    #[error(transparent)]
    Bend(#[from] BendError),
    /// The developed panel's thickness or size is not usable.
    #[error(transparent)]
    Dimension(#[from] PanelDimensionError),
    /// The bent-panel class could not be stored on the developed panel.
    #[error(transparent)]
    Property(#[from] PropertyError),
}

impl TryFrom<BentPanelWire> for BentPanel {
    type Error = BentPanelWireError;

    fn try_from(wire: BentPanelWire) -> Result<Self, Self::Error> {
        let nominal_size = wire.form.nominal_size().map_err(BentPanelWireError::Bend)?;
        if nominal_size != wire.panel.nominal_size() {
            return Err(BentPanelWireError::SizeMismatch { stored: wire.panel.nominal_size(), derived: nominal_size });
        }
        Ok(Self { panel: wire.panel, form: wire.form })
    }
}

/// Why a serialized bent panel cannot be read as the current schema.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum BentPanelWireError {
    /// The stored form does not describe a usable panel.
    #[error(transparent)]
    Bend(#[from] BendError),
    /// The flat developed panel's stored size does not match its form.
    #[error("bent panel stores size {stored:?}, but its form develops to {derived:?}")]
    SizeMismatch {
        /// The stored size.
        stored: PanelNominalSize,
        /// The size the form derives.
        derived: PanelNominalSize,
    },
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::{Id, Panel, PanelNominalSize, Placement};
    use std::f64::consts::PI;

    fn mm(value: i64) -> Length {
        Length::from_millimetres(value).expect("a length")
    }

    fn wall() -> BentForm {
        BentForm::Wall {
            leg_a: mm(300),
            leg_b: mm(414),
            angle: Degrees::from_millidegrees(90_000),
            radius: mm(200),
            width: mm(500),
            symmetric: false,
            axis: BendAxis::Y,
            concave: false,
        }
    }

    fn arc() -> BentForm {
        BentForm::Arc {
            chord: mm(800),
            sagitta: mm(150),
            width: mm(500),
            shift: Length::ZERO,
            axis: BendAxis::Y,
            concave: false,
        }
    }

    #[test]
    fn k3_bent_wall_derives_its_developed_length_from_the_legs_and_arc() {
        let shape = wall().shape().expect("a valid wall");
        assert_eq!(shape.first_run_mm(), 300.0);
        assert_eq!(shape.second_run_mm(), 414.0);
        assert!((shape.arc_length_mm() - 200.0 * PI / 2.0).abs() < 0.01);
        assert!((shape.turn_rad() - PI / 2.0).abs() < 1e-9);
        let expected = 300.0 + 200.0 * PI / 2.0 + 414.0;
        assert!((shape.developed_mm() - expected).abs() < 1e-6);
        let size = wall().nominal_size().expect("size");
        assert_eq!(size.width(), mm(500));
        assert_eq!(size.length(), wall().developed_length().expect("developed"));
    }

    #[test]
    fn k3_wall_arc_derives_its_radius_and_concavity_flips_the_bulge() {
        let shape = arc().shape().expect("a valid arc");
        let radius: f64 = (400.0 * 400.0 + 150.0 * 150.0) / (2.0 * 150.0);
        let half = (400.0_f64 / radius).asin();
        let expected = 2.0 * radius * half;
        assert!((shape.developed_mm() - expected).abs() < 0.01);
        assert!(shape.turn_rad() > 0.0);
        let mut flipped = arc();
        if let BentForm::Arc { concave, .. } = &mut flipped {
            *concave = true;
        }
        assert!(flipped.shape().expect("valid").turn_rad() < 0.0);
    }

    fn wall_with(edit: impl FnOnce(&mut BentForm)) -> BentForm {
        let mut form = wall();
        edit(&mut form);
        form
    }

    fn arc_with(edit: impl FnOnce(&mut BentForm)) -> BentForm {
        let mut form = arc();
        edit(&mut form);
        form
    }

    #[test]
    fn an_impossible_bent_form_is_a_named_refusal() {
        assert!(matches!(
            wall_with(|f| if let BentForm::Wall { leg_a, .. } = f {
                *leg_a = mm(0)
            })
            .shape(),
            Err(BendError::LegNotPositive { .. })
        ));
        assert!(matches!(
            wall_with(|f| if let BentForm::Wall { radius, .. } = f {
                *radius = mm(0)
            })
            .shape(),
            Err(BendError::RadiusNotPositive { .. })
        ));
        assert!(matches!(
            wall_with(|f| if let BentForm::Wall { angle, .. } = f {
                *angle = Degrees::ZERO
            })
            .shape(),
            Err(BendError::AngleOutOfRange { .. })
        ));
        assert!(matches!(
            wall_with(|f| if let BentForm::Wall { angle, .. } = f {
                *angle = Degrees::from_millidegrees(360_000)
            })
            .shape(),
            Err(BendError::AngleOutOfRange { .. })
        ));
        assert!(matches!(
            wall_with(|f| if let BentForm::Wall { symmetric, leg_b, .. } = f {
                *symmetric = true;
                *leg_b = mm(100);
            })
            .shape(),
            Err(BendError::AsymmetricLegs { .. })
        ));
        assert!(matches!(
            arc_with(|f| if let BentForm::Arc { sagitta, .. } = f {
                *sagitta = Length::ZERO
            })
            .shape(),
            Err(BendError::SagittaNotPositive { .. })
        ));
        assert!(matches!(
            arc_with(|f| if let BentForm::Arc { chord, sagitta, .. } = f {
                *chord = mm(100);
                *sagitta = mm(50);
            })
            .shape(),
            Err(BendError::ArcTooDeep { .. })
        ));
        assert!(matches!(
            arc_with(|f| if let BentForm::Arc { width, .. } = f {
                *width = mm(0)
            })
            .shape(),
            Err(BendError::WidthNotPositive { .. })
        ));
    }

    #[test]
    fn a_bent_panel_round_trips_and_a_straight_panel_refuses_a_bend_field() {
        let bent = BentPanel::new(Id::new(2).expect("id"), "Bent", wall(), None, mm(18), Placement::IDENTITY)
            .expect("bent panel");
        let class = bent.properties().get(SYSTEM_CLASS).cloned();
        assert_eq!(class, Some(PropertyValue::class(ClassCode::from_code(101_600).expect("10.16"))));
        let text = serde_json::to_string(&bent).expect("serialize bent panel");
        assert!(text.contains("\"form\":{\"kind\":\"wall\""), "{text}");
        let decoded: BentPanel = serde_json::from_str(&text).expect("deserialize bent panel");
        assert_eq!(decoded, bent);

        let size = PanelNominalSize::new(mm(1000), mm(500)).expect("size");
        let panel =
            Panel::new(Id::new(3).expect("id"), "Flat", size, None, mm(18), Placement::IDENTITY).expect("panel");
        let mut value = serde_json::to_value(&panel).expect("value");
        value["bend"] = serde_json::json!({"kind":"arc","sagitta":100000});
        let error = serde_json::from_value::<Panel>(value).expect_err("the old bend field is refused");
        assert!(error.to_string().contains("bend"), "{error}");
    }
}
