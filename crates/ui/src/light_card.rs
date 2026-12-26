//! The selected light card.
//!
//! A light is a scene object ([ADR 0036]): the card renames it and edits its kind, colour and
//! intensity or power, with the settings a final render reads: colour temperature, exposure, shadow
//! casting, lobe factors, sun angle, lamp radius, spot cone and area face shape (Y96). Every number
//! is a scrub and commits as one edit — a drag shows the running number and commits once on release
//! as one undo entry, typed text lands after a short debounce — so there is no Apply button. A sun
//! strength is W/m²; a point, area or spot power is in watts ([ADR 0039]); a window is watts over a
//! face, and the card gives the face its two sides in millimetres ([ADR 0247]).
//!
//! [ADR 0036]: ../docs/decisions/0036-cameras-and-lights-are-scene-objects.md
//! [ADR 0039]: ../docs/decisions/0039-point-lights-use-watts-and-inverse-square-falloff.md
//! [ADR 0247]: ../docs/decisions/0247-a-rectangular-light-is-a-face-at-watts.md

use egui::{Button, Key, RichText, TextEdit, Ui};
use engine::scene_cmds::{LIGHT_AIM_SET_ID, LIGHT_IES_SET_ID, LIGHT_PARAMS_SET_ID};
use engine::{EditScope, LightAimSet, LightIesSet, LightParamsSet, Session};
use geom::DVec3;
use model::{AreaShape, Id, IesProfile, LightKind, LightNode, LightSize, LightSpec, Placement};
use text::{Lang, Message};
use units::{Degrees, Length};

use crate::command::{dispatch, json};
use crate::scrub::{CommitPolicy, Scrub};
use crate::section::section;
use crate::theme;

/// Default point-light power in watts when a sun is switched to a point light.
const DEFAULT_POINT_POWER: f32 = 1000.0;

/// A sun intensity below this reads as a multiplier, not as a wattage.
const SUN_TO_POINT_THRESHOLD: f32 = 100.0;

/// The dimmest sun a switched lamp becomes: a five-watt lamp is still a light, not a zero.
const MIN_SUN_INTENSITY: f32 = 0.05;

/// The distance along the light's local `-Z` where the Aim section's target point sits, in mm.
const AIM_TARGET_DISTANCE_MM: f64 = 1_000.0;

/// The largest target coordinate the Aim fields accept, in millimetres.
const AIM_LIMIT_MM: f64 = model::MAX_CONTOUR_COORDINATE.micrometres() as f64 / 1_000.0;

/// Persistent state of the light card.
#[derive(Debug, Default)]
pub(crate) struct LightCard {
    draft: Option<Draft>,
    error: Option<String>,
    /// The IES path typed into the photometry section, kept between frames until Load is pressed.
    ies_path: String,
    /// Why the last IES load or parse was refused, shown in the section.
    ies_error: Option<String>,
}

/// Values being edited and the light they were read from.
#[derive(Clone, Debug, PartialEq)]
struct Draft {
    light: Id,
    base: (LightSpec, Placement),
    kind: LightKind,
    color: [f32; 3],
    intensity: f32,
    width_mm: f64,
    height_mm: f64,
    temperature: f32,
    use_temperature: bool,
    exposure: f32,
    cast_shadow: bool,
    diffuse_factor: f32,
    specular_factor: f32,
    volume_factor: f32,
    volume_scatter: bool,
    angle_deg: f64,
    radius_mm: f64,
    spot_size_deg: f64,
    spot_blend: f32,
    area_shape: AreaShape,
    spread_deg: f64,
    normalize: bool,
    portal: bool,
    target: [f64; 3],
}

impl Draft {
    fn new(light: Id, spec: LightSpec, world: Placement) -> Self {
        Self {
            light,
            base: (spec, world),
            kind: spec.kind,
            color: spec.color,
            intensity: spec.intensity,
            width_mm: spec.size.width().millimetres_f64(),
            height_mm: spec.size.height().millimetres_f64(),
            temperature: spec.temperature,
            use_temperature: spec.use_temperature,
            exposure: spec.exposure,
            cast_shadow: spec.cast_shadow,
            diffuse_factor: spec.diffuse_factor,
            specular_factor: spec.specular_factor,
            volume_factor: spec.volume_factor,
            volume_scatter: spec.volume_scatter,
            angle_deg: spec.angle.degrees_f64(),
            radius_mm: spec.radius.millimetres_f64(),
            spot_size_deg: spec.spot_size.degrees_f64(),
            spot_blend: spec.spot_blend,
            area_shape: spec.area_shape,
            spread_deg: spec.spread.degrees_f64(),
            normalize: spec.normalize,
            portal: spec.portal,
            target: aim_point(world),
        }
    }
}

/// The world target an aim shows: one metre along the light's local `-Z` from its eye.
fn aim_point(world: Placement) -> [f64; 3] {
    let point = world.translation() + world.transform_vector(-DVec3::Z) * AIM_TARGET_DISTANCE_MM;
    [point.x, point.y, point.z]
}

impl LightCard {
    /// Draws the light card and dispatches accepted edits.
    pub(crate) fn show(&mut self, ui: &mut Ui, session: &mut Session, light_id: Id) {
        let Some(light) = session.project().light(light_id) else {
            self.draft = None;
            self.error = None;
            return;
        };
        let world = session.project().world_placement(light_id).unwrap_or(light.placement());
        let ies = light.ies().map(|profile| (profile.vertical_angles().len(), profile.horizontal_angles().len()));
        let base = (light.spec(), world);
        if self.draft.as_ref().is_none_or(|draft| draft.light != light_id || draft.base != base) {
            self.error = None;
            self.draft = Some(Draft::new(light_id, base.0, base.1));
        }
        let Some(draft) = self.draft.as_mut() else {
            return;
        };

        let lang = crate::language(ui.ctx());
        // One token per frame for the colour and intensity fields: the edit that takes it is one
        // undo entry.
        let fresh = session.edit_scope();
        let aim_fresh = session.edit_scope();
        let previous_kind = draft.kind;
        let mut switched = false;
        let mut instant = false;
        let mut commit = None;
        let mut aim_commit = None;
        let mut cancelled = Vec::new();
        let mut refused = None;

        ui.separator();
        section(ui, "light.params", Message::SectionLight.text(lang), false, |ui| {
            ui.horizontal(|ui| {
                switched |= ui.radio_value(&mut draft.kind, LightKind::Sun, Message::Sun.text(lang)).changed();
                switched |= ui.radio_value(&mut draft.kind, LightKind::Point, Message::Point.text(lang)).changed();
                switched |= ui.radio_value(&mut draft.kind, LightKind::Area, Message::Area.text(lang)).changed();
                switched |= ui.radio_value(&mut draft.kind, LightKind::Spot, Message::Spot.text(lang)).changed();
            });
            // A radiated kind is measured in watts, so a sun multiplier becomes a lamp-sized power:
            // the two that radiate from a place spread it over a face or a sphere (ADR 0039, 0247).
            // The conversion is both ways, because a lamp that becomes a sun again is still the light
            // it was: a power kept as a sun multiplier would blow the scene out.
            if switched {
                draft.intensity = converted_intensity(previous_kind, draft.kind, draft.intensity);
            }
            for (component, value) in ["R", "G", "B"].into_iter().zip(draft.color.iter_mut()) {
                ui.horizontal(|ui| {
                    ui.label(component);
                    let outcome = Scrub::new(value)
                        .speed(0.01)
                        .range(0.0..=1.0)
                        .decimals(3)
                        .policy(CommitPolicy::OnRelease)
                        .edit(fresh)
                        .show(ui);
                    if outcome.commit {
                        commit = outcome.scope;
                    }
                    refused = refused.or(outcome.error);
                    cancelled.extend(outcome.cancelled);
                });
            }
            let changed = ui.checkbox(&mut draft.use_temperature, Message::UseTemperature.text(lang)).changed();
            instant |= changed;
            if draft.use_temperature {
                let (temperature_commit, temperature_error, temperature_cancelled) = scrub_f32(
                    ui,
                    Message::Temperature.text(lang),
                    &mut draft.temperature,
                    LightNode::MIN_TEMPERATURE..=LightNode::MAX_TEMPERATURE,
                    50.0,
                    0,
                    "K",
                    fresh,
                );
                commit = temperature_commit.or(commit);
                refused = refused.or(temperature_error);
                cancelled.extend(temperature_cancelled);
            }
            ui.horizontal(|ui| {
                // A sun stores strength in W/m²; a point, area or spot light stores radiant power
                // in watts (ADR 0039, 0247). The two units get their own label, unit and speed.
                let (label, unit, speed) = if draft.kind == LightKind::Sun {
                    (Message::LightStrength.text(lang), "W/m²", 0.05)
                } else {
                    (Message::PowerWatts.text(lang), "W", 10.0)
                };
                ui.label(label);
                let outcome = Scrub::new(&mut draft.intensity)
                    .speed(speed)
                    .range(0.0..=LightNode::MAX_INTENSITY)
                    .decimals(2)
                    .unit(unit)
                    .policy(CommitPolicy::OnRelease)
                    .edit(fresh)
                    .show(ui);
                if outcome.commit {
                    commit = outcome.scope;
                }
                refused = refused.or(outcome.error);
                cancelled.extend(outcome.cancelled);
            });
            let (exposure_commit, exposure_error, exposure_cancelled) = scrub_f32(
                ui,
                Message::ExposureStops.text(lang),
                &mut draft.exposure,
                LightNode::MIN_EXPOSURE..=LightNode::MAX_EXPOSURE,
                0.1,
                2,
                "st",
                fresh,
            );
            commit = exposure_commit.or(commit);
            refused = refused.or(exposure_error);
            cancelled.extend(exposure_cancelled);
            instant |= ui.checkbox(&mut draft.cast_shadow, Message::CastShadow.text(lang)).changed();
            instant |= ui
                .checkbox(&mut draft.volume_scatter, Message::VolumeScatter.text(lang))
                .on_hover_text(Message::VolumeScatterHint.text(lang))
                .changed();
            for (label, value) in [
                (Message::DiffuseFactor, &mut draft.diffuse_factor),
                (Message::SpecularFactor, &mut draft.specular_factor),
                (Message::VolumeFactor, &mut draft.volume_factor),
            ] {
                let (factor_commit, factor_error, factor_cancelled) =
                    scrub_f32(ui, label.text(lang), value, 0.0..=1.0, 0.01, 2, "", fresh);
                commit = factor_commit.or(commit);
                refused = refused.or(factor_error);
                cancelled.extend(factor_cancelled);
            }
        });

        // The kind's own shape: a sun's angular diameter, a lamp's radius, a spot's cone or an area
        // face's shape and spread (Y96).
        ui.separator();
        section(ui, "light.emission", Message::SectionLightEmission.text(lang), false, |ui| match draft.kind {
            LightKind::Sun => {
                let (angle_commit, angle_error, angle_cancelled) = scrub_f64(
                    ui,
                    Message::SunAngle.text(lang),
                    &mut draft.angle_deg,
                    0.0..=LightNode::MAX_ANGLE.degrees_f64(),
                    0.1,
                    2,
                    "°",
                    fresh,
                );
                commit = angle_commit.or(commit);
                refused = refused.or(angle_error);
                cancelled.extend(angle_cancelled);
            }
            LightKind::Point | LightKind::Spot => {
                let (radius_commit, radius_error, radius_cancelled) = scrub_f64(
                    ui,
                    Message::LampRadius.text(lang),
                    &mut draft.radius_mm,
                    0.0..=LightNode::MAX_RADIUS.millimetres_f64(),
                    1.0,
                    1,
                    "mm",
                    fresh,
                );
                commit = radius_commit.or(commit);
                refused = refused.or(radius_error);
                cancelled.extend(radius_cancelled);
                if draft.kind == LightKind::Spot {
                    let (size_commit, size_error, size_cancelled) = scrub_f64(
                        ui,
                        Message::SpotSize.text(lang),
                        &mut draft.spot_size_deg,
                        LightNode::MIN_SPOT_SIZE.degrees_f64()..=LightNode::MAX_SPOT_SIZE.degrees_f64(),
                        0.5,
                        1,
                        "°",
                        fresh,
                    );
                    commit = size_commit.or(commit);
                    refused = refused.or(size_error);
                    cancelled.extend(size_cancelled);
                    let (blend_commit, blend_error, blend_cancelled) = scrub_f32(
                        ui,
                        Message::SpotBlend.text(lang),
                        &mut draft.spot_blend,
                        0.0..=1.0,
                        0.01,
                        2,
                        "",
                        fresh,
                    );
                    commit = blend_commit.or(commit);
                    refused = refused.or(blend_error);
                    cancelled.extend(blend_cancelled);
                }
            }
            LightKind::Area => {
                ui.horizontal(|ui| {
                    ui.label(Message::AreaShape.text(lang));
                    let before = draft.area_shape;
                    egui::ComboBox::from_id_salt("light.area_shape")
                        .selected_text(area_shape_label(draft.area_shape, lang))
                        .show_ui(ui, |ui| {
                            for shape in [AreaShape::Square, AreaShape::Rectangle, AreaShape::Disk, AreaShape::Ellipse]
                            {
                                ui.selectable_value(&mut draft.area_shape, shape, area_shape_label(shape, lang));
                            }
                        });
                    instant |= draft.area_shape != before;
                });
                for (label, value) in [(Message::Width, &mut draft.width_mm), (Message::Height, &mut draft.height_mm)] {
                    let (side_commit, side_error, side_cancelled) = scrub_f64(
                        ui,
                        label.text(lang),
                        value,
                        LightSize::MIN.millimetres_f64()..=LightSize::MAX.millimetres_f64(),
                        1.0,
                        0,
                        "mm",
                        fresh,
                    );
                    commit = side_commit.or(commit);
                    refused = refused.or(side_error);
                    cancelled.extend(side_cancelled);
                }
                let (spread_commit, spread_error, spread_cancelled) = scrub_f64(
                    ui,
                    Message::AreaSpread.text(lang),
                    &mut draft.spread_deg,
                    0.0..=LightNode::MAX_SPREAD.degrees_f64(),
                    1.0,
                    0,
                    "°",
                    fresh,
                );
                commit = spread_commit.or(commit);
                refused = refused.or(spread_error);
                cancelled.extend(spread_cancelled);
                instant |= ui.checkbox(&mut draft.normalize, Message::AreaNormalize.text(lang)).changed();
                instant |= ui.checkbox(&mut draft.portal, Message::AreaPortal.text(lang)).changed();
            }
        });

        // The aim: a world target point the light's local -Z points at (U177), typed as three
        // millimetres and written by its own command.
        ui.separator();
        section(ui, "light.aim", Message::SectionAim.text(lang), false, |ui| {
            for (axis, value) in ["X", "Y", "Z"].into_iter().zip(draft.target.iter_mut()) {
                ui.horizontal(|ui| {
                    ui.label(Message::AimTargetAxis.with(lang, [axis]));
                    let outcome = Scrub::new(value)
                        .speed(10.0)
                        .range(-AIM_LIMIT_MM..=AIM_LIMIT_MM)
                        .decimals(1)
                        .unit("mm")
                        .policy(CommitPolicy::OnRelease)
                        .edit(aim_fresh)
                        .show(ui);
                    if outcome.commit {
                        aim_commit = outcome.scope;
                    }
                    refused = refused.or(outcome.error);
                    cancelled.extend(outcome.cancelled);
                });
            }
        });

        // Photometry: a lamp's measured IES profile, loaded from a file and stored as document
        // data on the light (Y32). The profile shapes the beam and never changes the lamp's watts.
        ui.separator();
        let mut ies_load = false;
        let mut ies_clear = false;
        section(ui, "light.ies", Message::SectionIes.text(lang), false, |ui| {
            match ies {
                Some((vertical, horizontal)) => {
                    let label = Message::LightIesShape.with(lang, [vertical.to_string(), horizontal.to_string()]);
                    ui.label(RichText::new(label).small().color(theme::text_dim(ui)));
                }
                None => {
                    ui.label(RichText::new(Message::LightIesNone.text(lang)).small().color(theme::text_dim(ui)));
                }
            }
            ui.horizontal(|ui| {
                let field = ui.add(
                    TextEdit::singleline(&mut self.ies_path)
                        .hint_text(Message::LightIesPathHint.text(lang))
                        .desired_width((ui.available_width() - 132.0).max(60.0)),
                );
                let entered = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
                let load = ui.add_enabled(
                    !self.ies_path.trim().is_empty(),
                    Button::new(Message::LightIesLoad.text(lang)).min_size(egui::vec2(60.0, 24.0)),
                );
                if load.clicked() || entered {
                    ies_load = true;
                }
                let clear = ui.add_enabled(
                    ies.is_some(),
                    Button::new(Message::LightIesClear.text(lang)).min_size(egui::vec2(60.0, 24.0)),
                );
                if clear.clicked() {
                    ies_clear = true;
                }
            });
            ui.add(
                egui::Label::new(RichText::new(Message::LightIesHint.text(lang)).small().color(theme::text_dim(ui)))
                    .wrap_mode(egui::TextWrapMode::Wrap),
            );
            if let Some(error) = &self.ies_error {
                ui.colored_label(theme::danger(ui), error);
            }
        });

        // Take a snapshot so the document borrow ends before a command runs.
        let fields = draft.clone();
        let next_target = target_from_draft(&fields, lang);
        if let Some(error) = &self.error {
            ui.colored_label(theme::danger(ui), error);
        }

        for scope in cancelled {
            session.cancel_edit(scope);
        }
        let mut dispatched = false;
        let commit = if switched || instant { Some(None) } else { commit.map(Some) };
        if let Some(scope) = commit {
            dispatched = true;
            match params_from_draft(&fields, lang).and_then(|request| apply_params(session, request, scope)) {
                Ok(()) => {
                    self.error = None;
                    if scope.is_some() {
                        // The drag continues from the document value next frame.
                        self.draft = None;
                    }
                }
                Err(error) => self.error = Some(error),
            }
        }
        if aim_commit.is_some() {
            dispatched = true;
            match next_target.and_then(|target| apply_aim(session, light_id, target, aim_commit)) {
                Ok(()) => {
                    self.error = None;
                    self.draft = None;
                }
                Err(error) => self.error = Some(error),
            }
        }
        if ies_load {
            dispatched = true;
            let result =
                read_ies_profile(&self.ies_path, lang).and_then(|profile| apply_ies(session, light_id, Some(profile)));
            match result {
                Ok(()) => {
                    self.ies_error = None;
                    self.error = None;
                }
                Err(error) => self.ies_error = Some(error),
            }
        }
        if ies_clear {
            dispatched = true;
            match apply_ies(session, light_id, None) {
                Ok(()) => {
                    self.ies_error = None;
                    self.error = None;
                }
                Err(error) => self.ies_error = Some(error),
            }
        }
        if !dispatched && let Some(message) = refused {
            self.error = Some(message.text(lang).to_owned());
        }
        if dispatched {
            ui.ctx().request_repaint();
        }
    }
}

/// The localized name of an area light shape.
fn area_shape_label(shape: AreaShape, lang: Lang) -> String {
    let message = match shape {
        AreaShape::Square => Message::AreaShapeSquare,
        AreaShape::Rectangle => Message::AreaShapeRectangle,
        AreaShape::Disk => Message::AreaShapeDisk,
        AreaShape::Ellipse => Message::AreaShapeEllipse,
    };
    message.text(lang).to_owned()
}

/// One labelled f32 scrub row, sharing the card's commit and refusal behaviour.
#[allow(clippy::too_many_arguments)]
fn scrub_f32(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    speed: f64,
    decimals: usize,
    unit: &str,
    fresh: EditScope,
) -> (Option<EditScope>, Option<Message>, Vec<EditScope>) {
    let mut commit = None;
    let mut error = None;
    let mut cancelled = Vec::new();
    ui.horizontal(|ui| {
        ui.label(label);
        let outcome = Scrub::new(value)
            .speed(speed)
            .range(range)
            .decimals(decimals)
            .unit(unit)
            .policy(CommitPolicy::OnRelease)
            .edit(fresh)
            .show(ui);
        if outcome.commit {
            commit = outcome.scope;
        }
        error = outcome.error;
        cancelled.extend(outcome.cancelled);
    });
    (commit, error, cancelled)
}

/// One labelled f64 scrub row, sharing the card's commit and refusal behaviour.
#[allow(clippy::too_many_arguments)]
fn scrub_f64(
    ui: &mut Ui,
    label: &str,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    speed: f64,
    decimals: usize,
    unit: &str,
    fresh: EditScope,
) -> (Option<EditScope>, Option<Message>, Vec<EditScope>) {
    let mut commit = None;
    let mut error = None;
    let mut cancelled = Vec::new();
    ui.horizontal(|ui| {
        ui.label(label);
        let outcome = Scrub::new(value)
            .speed(speed)
            .range(range)
            .decimals(decimals)
            .unit(unit)
            .policy(CommitPolicy::OnRelease)
            .edit(fresh)
            .show(ui);
        if outcome.commit {
            commit = outcome.scope;
        }
        error = outcome.error;
        cancelled.extend(outcome.cancelled);
    });
    (commit, error, cancelled)
}

/// Reads the draft's target fields as micrometre lengths, refusing a value outside the editable range.
fn target_from_draft(draft: &Draft, lang: Lang) -> Result<[Length; 3], String> {
    let mut lengths = [Length::ZERO; 3];
    for (slot, value) in lengths.iter_mut().zip(draft.target) {
        *slot = Length::from_millimetres_f64(value).ok_or_else(|| Message::AimTargetInvalid.text(lang).to_owned())?;
    }
    Ok(lengths)
}

/// Aims the light at a world target; with a scope, the whole drag is one undo entry.
fn apply_aim(session: &mut Session, light: Id, target: [Length; 3], scope: Option<EditScope>) -> Result<(), String> {
    let params = json(&LightAimSet { light, target })?;
    match scope {
        Some(scope) => {
            session.dispatch_in(scope, LIGHT_AIM_SET_ID, &params).map(|_| ()).map_err(|error| error.to_string())
        }
        None => dispatch(session, LIGHT_AIM_SET_ID, &params).map(|_| ()),
    }
}

/// Reads one IESNA LM-63 profile from the path the card holds, naming the path on failure.
fn read_ies_profile(path: &str, lang: Lang) -> Result<IesProfile, String> {
    let path = path.trim();
    let text = std::fs::read_to_string(path)
        .map_err(|error| Message::LightIesReadFailed.with(lang, [&format!("{path}: {error}")]))?;
    IesProfile::parse(&text).map_err(|error| Message::LightIesRefused.with(lang, [&error.to_string()]))
}

/// Sets or clears one light's IES profile through `light.ies.set`.
fn apply_ies(session: &mut Session, light: Id, ies: Option<IesProfile>) -> Result<(), String> {
    let params = json(&LightIesSet { light, ies })?;
    dispatch(session, LIGHT_IES_SET_ID, &params).map(|_| ())
}

/// The intensity a light takes when its kind changes.
///
/// A sun is W/m² and a lamp is watts, and the two are not the same number: a sun of one becomes a
/// thousand-watt lamp, and a thousand-watt lamp becomes a sun of one again. A value already in the
/// target unit is kept (a lamp of 250 W switched to a window is still a lamp of 250 W), and a lamp
/// too dim to describe a sun becomes the dimmest sun rather than a zero.
fn converted_intensity(from: LightKind, to: LightKind, intensity: f32) -> f32 {
    if from == to {
        return intensity;
    }
    match (from, to) {
        (LightKind::Sun, _) => power_for_point_switch(intensity),
        (_, LightKind::Sun) => (intensity / DEFAULT_POINT_POWER).max(MIN_SUN_INTENSITY),
        (_, _) => intensity,
    }
}

/// A sun intensity is a small number; a point light needs a lamp-sized power in watts.
fn power_for_point_switch(intensity: f32) -> f32 {
    if intensity < SUN_TO_POINT_THRESHOLD { DEFAULT_POINT_POWER } else { intensity }
}

/// Builds the command request, refusing a value that is not finite or is outside its range.
fn params_from_draft(draft: &Draft, lang: Lang) -> Result<LightParamsSet, String> {
    let color = draft.color;
    if !color.iter().all(|value| value.is_finite() && (0.0..=1.0).contains(value)) {
        return Err(Message::ColourComponents.text(lang).to_owned());
    }
    if !draft.intensity.is_finite() || !(0.0..=LightNode::MAX_INTENSITY).contains(&draft.intensity) {
        let unit = if draft.kind == LightKind::Sun { Message::Intensity } else { Message::Power };
        return Err(
            Message::IntensityRange.with(lang, [unit.text(lang), LightNode::MAX_INTENSITY.to_string().as_str()])
        );
    }
    range_f32(draft.temperature, LightNode::MIN_TEMPERATURE, LightNode::MAX_TEMPERATURE, Message::Temperature, lang)?;
    range_f32(draft.exposure, LightNode::MIN_EXPOSURE, LightNode::MAX_EXPOSURE, Message::ExposureStops, lang)?;
    range_f32(draft.diffuse_factor, 0.0, 1.0, Message::DiffuseFactor, lang)?;
    range_f32(draft.specular_factor, 0.0, 1.0, Message::SpecularFactor, lang)?;
    range_f32(draft.volume_factor, 0.0, 1.0, Message::VolumeFactor, lang)?;
    range_f64(draft.angle_deg, 0.0, LightNode::MAX_ANGLE.degrees_f64(), Message::SunAngle, lang)?;
    range_f64(draft.radius_mm, 0.0, LightNode::MAX_RADIUS.millimetres_f64(), Message::LampRadius, lang)?;
    range_f64(
        draft.spot_size_deg,
        LightNode::MIN_SPOT_SIZE.degrees_f64(),
        LightNode::MAX_SPOT_SIZE.degrees_f64(),
        Message::SpotSize,
        lang,
    )?;
    range_f32(draft.spot_blend, 0.0, 1.0, Message::SpotBlend, lang)?;
    range_f64(draft.spread_deg, 0.0, LightNode::MAX_SPREAD.degrees_f64(), Message::AreaSpread, lang)?;
    let size = LightSize::new(whole_millimetres(draft.width_mm), whole_millimetres(draft.height_mm)).map_err(|_| {
        Message::LightSizeRange.with(
            lang,
            [
                LightSize::MIN.millimetres_f64().to_string().as_str(),
                LightSize::MAX.millimetres_f64().to_string().as_str(),
            ],
        )
    })?;
    Ok(LightParamsSet {
        light: draft.light,
        kind: draft.kind,
        color,
        intensity: draft.intensity,
        size,
        temperature: draft.temperature,
        use_temperature: draft.use_temperature,
        exposure: draft.exposure,
        cast_shadow: draft.cast_shadow,
        diffuse_factor: draft.diffuse_factor,
        specular_factor: draft.specular_factor,
        volume_factor: draft.volume_factor,
        volume_scatter: draft.volume_scatter,
        angle: degrees(draft.angle_deg),
        radius: micrometres(draft.radius_mm),
        spot_size: degrees(draft.spot_size_deg),
        spot_blend: draft.spot_blend,
        area_shape: draft.area_shape,
        spread: degrees(draft.spread_deg),
        normalize: draft.normalize,
        portal: draft.portal,
    })
}

fn range_f32(value: f32, min: f32, max: f32, label: Message, lang: Lang) -> Result<(), String> {
    if value.is_finite() && (min..=max).contains(&value) {
        return Ok(());
    }
    Err(Message::LightRange.with(lang, [label.text(lang), &min.to_string(), &max.to_string()]))
}

fn range_f64(value: f64, min: f64, max: f64, label: Message, lang: Lang) -> Result<(), String> {
    if value.is_finite() && (min..=max).contains(&value) {
        return Ok(());
    }
    Err(Message::LightRange.with(lang, [label.text(lang), &min.to_string(), &max.to_string()]))
}

/// A finite millimetre reading as the document's length; a non-finite one is zero, refused by the
/// size check rather than rounded to a side nobody typed.
fn micrometres(millimetres: f64) -> Length {
    if !millimetres.is_finite() {
        return Length::ZERO;
    }
    Length::from_micrometres((millimetres * 1_000.0).round() as i64)
}

/// A card's millimetre reading as the document's length: a reading the document cannot hold is zero,
/// which the size check then refuses with the range rather than a rounded side nobody typed.
fn whole_millimetres(value: f64) -> Length {
    Length::from_millimetres_f64(value).unwrap_or(Length::ZERO)
}

/// A finite degree reading as the document's angle; a non-finite one is zero and refused by range.
fn degrees(value: f64) -> Degrees {
    if !value.is_finite() {
        return Degrees::ZERO;
    }
    Degrees::from_millidegrees((value * 1_000.0).round() as i64)
}

/// Applies the parameters; with a scope, the whole drag is one undo entry.
fn apply_params(session: &mut Session, request: LightParamsSet, scope: Option<EditScope>) -> Result<(), String> {
    let params = json(&request)?;
    match scope {
        Some(scope) => {
            session.dispatch_in(scope, LIGHT_PARAMS_SET_ID, &params).map(|_| ()).map_err(|error| error.to_string())
        }
        None => dispatch(session, LIGHT_PARAMS_SET_ID, &params).map(|_| ()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use engine::LightCreate;
    use engine::scene_cmds::LIGHT_CREATE_ID;
    use model::Placement;
    use testkit::{sample_catalog, sample_project};

    use super::*;

    fn light_session() -> (Session, Id) {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let root = session.project().root().id();
        let params = json(&LightCreate {
            parent: root,
            name: "Key".to_owned(),
            placement: Placement::IDENTITY,
            kind: LightKind::Sun,
            color: [1.0, 0.9, 0.8],
            intensity: 2.0,
            size: LightSize::DEFAULT,
            temperature: LightNode::DEFAULT_TEMPERATURE,
            use_temperature: false,
            exposure: 0.0,
            cast_shadow: true,
            diffuse_factor: 1.0,
            specular_factor: 1.0,
            volume_factor: 1.0,
            volume_scatter: true,
            angle: LightNode::CREATION_ANGLE,
            radius: LightNode::CREATION_RADIUS,
            spot_size: LightNode::DEFAULT_SPOT_SIZE,
            spot_blend: LightNode::DEFAULT_SPOT_BLEND,
            area_shape: AreaShape::Rectangle,
            spread: LightNode::DEFAULT_SPREAD,
            normalize: false,
            portal: false,
            look_at: None,
        })
        .expect("params");
        let light =
            dispatch(&mut session, LIGHT_CREATE_ID, &params).expect("add light").created_id().expect("a light id");
        (session, light)
    }

    fn draft_for(session: &Session, light: Id) -> Draft {
        let node = session.project().light(light).expect("light");
        Draft::new(light, node.spec(), session.project().world_placement(light).expect("world"))
    }

    #[test]
    fn the_draft_reads_the_document_and_builds_one_request() {
        let (session, light) = light_session();
        let draft = draft_for(&session, light);
        let request = params_from_draft(&draft, Lang::En).expect("params");
        assert_eq!(request.light, light);
        assert_eq!(request.kind, LightKind::Sun);
        assert_eq!(request.color, [1.0, 0.9, 0.8]);
        assert_eq!(request.intensity, 2.0);
        assert_eq!(request.angle, LightNode::CREATION_ANGLE);
        assert_eq!(request.radius, LightNode::CREATION_RADIUS);
        assert_eq!(request.spot_size, LightNode::DEFAULT_SPOT_SIZE);
        assert_eq!(request.area_shape, AreaShape::Rectangle);
    }

    #[test]
    fn a_spot_and_every_blender_setting_round_trip_through_one_request() {
        let (mut session, light) = light_session();
        let mut draft = draft_for(&session, light);
        draft.kind = LightKind::Spot;
        draft.intensity = 250.0;
        draft.radius_mm = 125.0;
        draft.spot_size_deg = 30.0;
        draft.spot_blend = 0.4;
        draft.use_temperature = true;
        draft.temperature = 3200.0;
        draft.exposure = 1.5;
        draft.cast_shadow = false;
        draft.diffuse_factor = 0.8;
        draft.specular_factor = 0.5;
        draft.volume_factor = 0.25;
        draft.volume_scatter = false;
        let request = params_from_draft(&draft, Lang::En).expect("params");
        apply_params(&mut session, request, None).expect("apply");
        let node = session.project().light(light).expect("light");
        assert_eq!(node.kind(), LightKind::Spot);
        assert_eq!(node.radius().micrometres(), 125_000);
        assert_eq!(node.spot_size().millidegrees(), 30_000);
        assert_eq!(node.spot_blend(), 0.4);
        assert!(node.use_temperature());
        assert_eq!(node.temperature(), 3200.0);
        assert_eq!(node.exposure(), 1.5);
        assert!(!node.cast_shadow());
        assert_eq!(node.diffuse_factor(), 0.8);
        assert_eq!(node.specular_factor(), 0.5);
        assert_eq!(node.volume_factor(), 0.25);
        assert!(!node.volume_scatter(), "the volume-scatter switch lands with the same edit");
        session.undo().expect("one undo");
        assert_eq!(session.project().light(light).expect("light").kind(), LightKind::Sun);
    }

    #[test]
    fn an_out_of_range_value_is_refused_before_dispatch() {
        let (session, light) = light_session();
        let before = session.project().revision();
        let base = draft_for(&session, light);
        let bad_color = Draft { color: [1.5, 0.0, 0.0], ..base.clone() };
        assert!(params_from_draft(&bad_color, Lang::En).is_err());
        let bad_intensity = Draft { intensity: f32::NAN, ..base.clone() };
        assert!(params_from_draft(&bad_intensity, Lang::En).is_err());
        let bad_temperature = Draft { temperature: 100.0, ..base.clone() };
        let refusal = params_from_draft(&bad_temperature, Lang::En).expect_err("temperature is checked");
        assert!(refusal.contains("Temperature"), "{refusal}");
        let bad_radius = Draft { radius_mm: -1.0, ..base.clone() };
        let refusal = params_from_draft(&bad_radius, Lang::En).expect_err("radius is checked");
        assert!(refusal.contains("radius") || refusal.contains("Radius"), "{refusal}");
        let bad_face = Draft { width_mm: 1.0, height_mm: 1000.0, ..base };
        let refusal = params_from_draft(&bad_face, Lang::En).expect_err("a 1 mm face is refused");
        assert_eq!(refusal, Message::LightSizeRange.with(Lang::En, ["10", "10000"]));
        assert_eq!(session.project().revision(), before);
    }

    #[test]
    fn switching_a_sun_to_a_point_light_uses_a_lamp_sized_power() {
        assert_eq!(power_for_point_switch(1.0), DEFAULT_POINT_POWER, "a sun strength becomes a lamp");
        assert_eq!(power_for_point_switch(2.5), DEFAULT_POINT_POWER);
        assert_eq!(power_for_point_switch(250.0), 250.0, "a value already in watts is kept");
        assert_eq!(power_for_point_switch(1000.0), 1000.0);
    }

    #[test]
    fn a_kind_switch_round_trips_through_the_units_both_ways() {
        // A sun of one is a lamp of a thousand watts, and back again: the same light, not a scene
        // blown out by a wattage read as intensity.
        let lamp = converted_intensity(LightKind::Sun, LightKind::Point, 1.0);
        assert_eq!(lamp, DEFAULT_POINT_POWER);
        assert_eq!(converted_intensity(LightKind::Point, LightKind::Sun, lamp), 1.0);
        // A window, a point and a spot light share their unit, so a switch between them keeps the watts.
        assert_eq!(converted_intensity(LightKind::Point, LightKind::Area, 250.0), 250.0);
        assert_eq!(converted_intensity(LightKind::Area, LightKind::Spot, 250.0), 250.0);
        assert_eq!(converted_intensity(LightKind::Spot, LightKind::Point, 250.0), 250.0);
        // A lamp too dim to describe a sun still becomes a light rather than a zero.
        assert_eq!(converted_intensity(LightKind::Point, LightKind::Sun, 1.0), MIN_SUN_INTENSITY);
    }

    #[test]
    fn the_target_field_aims_the_light_through_the_aim_command() {
        let (mut session, light) = light_session();
        let draft = draft_for(&session, light);
        assert_eq!(draft.target, [0.0, 0.0, -1_000.0], "the aim shows one metre along local -Z");

        let aimed = Draft { target: [1_000.0, 1_000.0, 1_000.0], ..draft.clone() };
        let target = target_from_draft(&aimed, Lang::En).expect("a target");
        apply_aim(&mut session, light, target, None).expect("the light is aimed");
        let forward = session.project().world_placement(light).expect("world").transform_vector(-DVec3::Z);
        let wanted = DVec3::new(1_000.0, 1_000.0, 1_000.0).normalize();
        assert!(forward.dot(wanted) > 1.0 - 1.0e-9, "the light emits along its -Z towards the target");

        let eye = target_from_draft(&Draft { target: [0.0, 0.0, 0.0], ..draft }, Lang::En).expect("a target");
        assert!(apply_aim(&mut session, light, eye, None).is_err(), "a target at the eye is refused");
    }

    #[test]
    fn applying_changes_one_revision_and_can_be_undone() {
        let (mut session, light) = light_session();
        let draft =
            Draft { kind: LightKind::Point, color: [0.2, 0.3, 0.4], intensity: 4.0, ..draft_for(&session, light) };
        let request = params_from_draft(&draft, Lang::En).expect("params");
        apply_params(&mut session, request, None).expect("apply");
        let node = session.project().light(light).expect("light");
        assert_eq!(node.kind(), LightKind::Point);
        assert_eq!(node.color(), [0.2, 0.3, 0.4]);
        assert_eq!(node.intensity(), 4.0);
        session.undo().expect("undo");
        assert_eq!(session.project().light(light).expect("light").kind(), LightKind::Sun);
    }

    #[test]
    fn a_light_profile_is_set_and_cleared_through_its_own_command() {
        let (mut session, light) = light_session();
        let profile = IesProfile::new(vec![0.0, 90.0], vec![0.0], vec![120.0, 0.0]).expect("a profile");
        apply_ies(&mut session, light, Some(profile.clone())).expect("the profile lands");
        assert_eq!(session.project().light(light).and_then(LightNode::ies), Some(&profile));
        session.undo().expect("one undo entry");
        assert!(session.project().light(light).and_then(LightNode::ies).is_none());
        session.undo().expect("the light creation is undone too");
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

    fn card_texts(session: &mut Session, light: Id) -> Vec<String> {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 900.0));
        let mut card = LightCard::default();
        let output = crate::section::opening::card(&ctx, screen, |ui| card.show(ui, session, light));
        drawn_text(&output.shapes)
    }

    #[test]
    fn the_card_draws_every_blender_setting_and_the_fields_of_the_selected_kind() {
        let (mut session, light) = light_session();
        let sun = card_texts(&mut session, light);
        for label in [
            "Spot",
            "Cast shadows",
            "Diffuse factor",
            "Specular factor",
            "Volume factor",
            "Volume scatter",
            "Sun angle (°)",
        ] {
            assert!(sun.iter().any(|text| text == label), "sun card draws {label:?}: {sun:?}");
        }
        assert!(!sun.iter().any(|text| text == "Cone angle (°)"), "a sun has no cone: {sun:?}");

        let mut draft = draft_for(&session, light);
        draft.kind = LightKind::Spot;
        let request = params_from_draft(&draft, Lang::En).expect("params");
        apply_params(&mut session, request, None).expect("a spot");
        let spot = card_texts(&mut session, light);
        for label in ["Cone angle (°)", "Cone blend", "Radius (mm)"] {
            assert!(spot.iter().any(|text| text == label), "spot card draws {label:?}: {spot:?}");
        }

        let mut draft = draft_for(&session, light);
        draft.kind = LightKind::Area;
        let request = params_from_draft(&draft, Lang::En).expect("params");
        apply_params(&mut session, request, None).expect("a window");
        let area = card_texts(&mut session, light);
        for label in ["Face shape", "Spread (°)", "Normalize power", "Is portal"] {
            assert!(area.iter().any(|text| text == label), "area card draws {label:?}: {area:?}");
        }
    }

    #[test]
    fn a_profile_file_is_read_and_a_malformed_one_is_refused_with_a_sentence() {
        let directory = testkit::scratch_dir("light-ies");
        let good = directory.join("lamp.ies");
        let text = "IESNA:LM-63-2002\nTILT=NONE\n1 1000 1 2 1 1 2 0.1 0.1 0.1\n1 1 10\n0 90\n0\n120 0\n";
        std::fs::write(&good, text).expect("write the profile");
        let profile = read_ies_profile(good.to_str().expect("utf-8 path"), Lang::En).expect("the profile reads");
        assert_eq!(profile.vertical_angles(), &[0.0, 90.0]);
        let bad = directory.join("bad.ies");
        std::fs::write(&bad, "not an ies file").expect("write the malformed file");
        let error = read_ies_profile(bad.to_str().expect("utf-8 path"), Lang::En).expect_err("refused");
        assert!(error.contains("IES"), "{error}");
        let error = read_ies_profile("/no/such/profile.ies", Lang::En).expect_err("missing");
        assert!(error.contains("could not be read"), "{error}");
    }
}
