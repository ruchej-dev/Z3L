//! The Render place: one still image of the scene in front, drawn by the final render.
//!
//! This is a place, not a question: a render runs for minutes and the person may go back to the tree
//! while it does, so it gets a surface of its own — the `Render` tab beside the File menu — instead
//! of a modal that holds the window. The page owns the numbers (size, samples, studio and exposure)
//! and nothing else: the frame, the device, the worker thread, the picture it publishes, the file
//! manager and the kept image belong to the shell, which hands this module a [`Page`] and performs
//! the one [`Action`] it returns (Y6, Y12, ADR 0250).
//!
//! The brief: **the image is the surface, the numbers are a rail, the row under the picture says how
//! far the render is, and the file is written when the person asks for it.** A furniture maker opens
//! this place to look at the plate of the cabinet in front, at a size a workshop prints, without
//! leaving the editor — so the picture takes the room, letterboxed against the panel ink rather than
//! stretched or cropped, and the numbers stand in one measured rail beside it. Under the picture sits
//! the only line that is about the run: the resolution, the samples it took and owes, and the time it
//! took and the time it needs. **Render** is the one primary action; Cancel replaces it while a run is
//! in flight and nothing else on the page can be pressed into a second run. A run needs no
//! destination: the place keeps the picture it drew, and **Save** writes that picture where the person
//! says (Y12).
//!
//! Refuses: a size, a sample count or a pixel count outside the bounds the shell hands in (they are
//! the final render's own caps, so the field cannot offer what the tracer would refuse). A refused
//! number is clamped by the field itself, and Save is disabled until there is a picture, rather than
//! a run that fails after a minute.
//!
//! Changes when: what a render needs to be asked, what it reports while it runs, how the picture takes
//! the room, or how it is saved, changes.

use core::time::Duration;
use std::path::PathBuf;

use egui::{RichText, Ui};
use serde::{Deserialize, Serialize};
use text::Message;

use crate::scrub::{CommitPolicy, Scrub};
use crate::theme;

/// The rail's own width, in points: a name, a field and its unit on one line.
///
/// Measured from the widest row the rail draws — a card's two-column numbers grid and the preset
/// pair with its air — and capped at 45 % of the place so a narrow window keeps the picture larger
/// than the rail. Every row inside is clipped and wraps or truncates rather than growing past it.
const RAIL_WIDTH: f32 = 320.0;

/// The air between the picture, its rail and the edge of the place, in points.
const GAP: f32 = theme::STEP * 3.0;

/// The height of the strip above the picture that carries the view/camera mode and Fit / 1:1.
const TOOLBAR_HEIGHT: f32 = theme::STEP * 7.0;

/// The height of the page's top header: the Render title, the scene name and Back to the scene.
const HEADER_HEIGHT: f32 = theme::STEP * 9.0;

/// The air around the framed picture inside the picture's room, in points.
const PICTURE_PADDING: f32 = theme::STEP * 2.0;

/// The height the sticky primary run row keeps at the bottom of the rail.
const RUN_ROW_HEIGHT: f32 = theme::STEP * 10.0;

/// The height of the status row under the picture: the window's own status row's height.
const STATUS_HEIGHT: f32 = theme::STATUS_HEIGHT;

/// The thickness of the progress bar above the status row.
const BAR_HEIGHT: f32 = theme::STEP * 1.5;

/// The line a stale-picture note keeps under the status row, reserved even while empty so the
/// picture room does not jump when the note appears.
const STATUS_NOTE_HEIGHT: f32 = theme::STEP * 5.0;

/// The whole fixed strip under the picture: progress bar, readings/Cancel row and stale note.
const STATUS_STRIP_HEIGHT: f32 = BAR_HEIGHT + theme::STEP + STATUS_HEIGHT + theme::STEP + STATUS_NOTE_HEIGHT;

/// What separates two readings of the status row. Punctuation, not a sentence: the readings are
/// messages of their own.
const SEPARATOR: &str = "  ·  ";

/// The smallest and largest zoom of the picture itself, relative to the fitted picture.
///
/// A tenth shows the whole plate small enough to find an edge again, and the upper end is high
/// enough that a person inspecting a print plate never meets a wall: the old cap of 32 stopped the
/// wheel after a few notches — a wheel notch can move more than one step — and read as the zoom
/// freezing (U167). Fit is one, and the toolbar is the way back from either end.
const MIN_PICTURE_ZOOM: f32 = 0.1;
const MAX_PICTURE_ZOOM: f32 = 4096.0;

/// Zoom sensitivity per scroll point in the picture viewer, finer than the camera's because a
/// picture is inspected rather than navigated: a wheel notch makes a readable step, not a jump.
const VIEW_ZOOM_PER_SCROLL_POINT: f32 = 0.002;

/// The brightest studio the page offers, in percent of a white room (a radiance of one).
///
/// A hundred percent is a room as bright as white paper, which is already brighter than any workshop
/// a cabinet is photographed in; past it the field would be offering a light the picture cannot use
/// without an exposure the person has to correct afterwards.
pub const MAX_STUDIO_PERCENT: f32 = 100.0;

/// The volume density bounds in `1/m` (Y72).
pub const MIN_VOLUME_DENSITY: f32 = 0.0;
/// The largest extinction coefficient the Render page offers, in `1/m`.
pub const MAX_VOLUME_DENSITY: f32 = 2.0;
/// The default extinction coefficient the page opens with, in `1/m`.
pub const DEFAULT_VOLUME_DENSITY: f32 = 0.1;
/// The volume brightness bounds in percent of the tracer's multiplier (Y72).
pub const MAX_VOLUME_BRIGHTNESS_PERCENT: f32 = 400.0;
/// The default volume brightness in percent for visible shafts without tweaks (Y76).
pub const DEFAULT_VOLUME_BRIGHTNESS_PERCENT: f32 = 200.0;
/// The volume anisotropy bounds in percent of the Henyey-Greenstein `g` (Y72).
pub const MIN_VOLUME_ANISOTROPY_PERCENT: f32 = -90.0;
/// The largest forward anisotropy the page offers, in percent.
pub const MAX_VOLUME_ANISOTROPY_PERCENT: f32 = 90.0;
/// The default forward-ish anisotropy in percent (Y76).
pub const DEFAULT_VOLUME_ANISOTROPY_PERCENT: f32 = 50.0;
/// The dust noise cell-size bounds in metres (Y76).
pub const MIN_VOLUME_NOISE_SCALE: f32 = 0.05;
/// The largest world-space noise cell, in metres.
pub const MAX_VOLUME_NOISE_SCALE: f32 = 5.0;
/// The default dust noise cell size, in metres.
pub const DEFAULT_VOLUME_NOISE_SCALE: f32 = 1.8;
/// The largest band modulation depth, in percent.
pub const MAX_VOLUME_BAND_DEPTH_PERCENT: f32 = 100.0;
/// The default band modulation depth, in percent.
pub const DEFAULT_VOLUME_BAND_DEPTH_PERCENT: f32 = 85.0;
/// The shortest distance/height falloff, in metres.
pub const MIN_VOLUME_FALLOFF: f32 = 0.5;
/// The longest distance/height falloff, in metres.
pub const MAX_VOLUME_FALLOFF: f32 = 50.0;
/// The default distance/height falloff, in metres.
pub const DEFAULT_VOLUME_FALLOFF: f32 = 6.0;

/// The studio a page opens with: a soft room behind the scene.
///
/// Thirty percent of a white room is a workshop with daylight in it, not a light box: it fills the
/// shadows a point light and a window leave and keeps a white board from reading as a hole (U161).
const SOFT_STUDIO_PERCENT: f32 = 30.0;

/// The two other atmospheres the page offers beside the soft studio: none, and a bright daylight.
const NO_STUDIO_PERCENT: f32 = 0.0;
const DAYLIGHT_STUDIO_PERCENT: f32 = 60.0;

/// The filmic curve the Look card chooses (Y22).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LookCurve {
    /// Today's ACES fit.
    #[default]
    Filmic,
    /// The AgX-like curve.
    Agx,
}

impl LookCurve {
    /// Both curves, in the selector's order.
    pub const ALL: [Self; 2] = [Self::Filmic, Self::Agx];

    /// The message that names the curve.
    pub fn label(self) -> Message {
        match self {
            Self::Filmic => Message::RenderLookCurveFilmic,
            Self::Agx => Message::RenderLookCurveAgx,
        }
    }
}

/// The bounds of the Look card's numbers (Y22); the final crate refuses the same ends by name.
pub const MIN_TEMPERATURE: f32 = 2_000.0;
/// The largest white-balance temperature, in kelvin.
pub const MAX_TEMPERATURE: f32 = 12_000.0;
/// The neutral white-balance temperature, in kelvin.
pub const NEUTRAL_TEMPERATURE: f32 = 6_500.0;
/// The largest green-magenta tint either way, in percent.
pub const MAX_TINT: f32 = 100.0;
/// The largest glare threshold, in linear radiance.
pub const MAX_GLARE_THRESHOLD: f32 = 16.0;
/// The smallest glare radius, in pixels.
pub const MIN_GLARE_RADIUS: f32 = 1.0;
/// The largest glare radius, in pixels.
pub const MAX_GLARE_RADIUS: f32 = 64.0;
/// The largest glare strength, in percent.
pub const MAX_GLARE_PERCENT: f32 = 100.0;
/// The smallest contrast trim, in percent.
pub const MIN_CONTRAST_PERCENT: f32 = 50.0;
/// The largest contrast trim, in percent.
pub const MAX_CONTRAST_PERCENT: f32 = 150.0;
/// The largest saturation trim, in percent.
pub const MAX_SATURATION_PERCENT: f32 = 200.0;
/// The largest vignette, in percent.
pub const MAX_VIGNETTE_PERCENT: f32 = 100.0;
/// The largest chromatic aberration, in percent.
pub const MAX_ABERRATION_PERCENT: f32 = 100.0;
/// The longest render time budget the Frame card offers, in seconds (Y21); zero is no limit.
pub const MAX_TIME_BUDGET_SECONDS: u32 = 3600;
/// The strongest one light may be scaled in a kept light mix, in percent (Y27): 400 % is a lamp
/// boosted four times, past which a picture blows out and a re-render is the honest tool.
pub const MAX_MIX_STRENGTH_PERCENT: f32 = 400.0;

/// The longest side a window-following draft takes, so a very large display still renders in seconds
/// and the picture is shown one pixel per pixel rather than stretched (`fitted` never enlarges it).
const AUTO_DRAFT_LONG_SIDE: u32 = 2560;

/// The largest whole-pixel frame with `camera`'s aspect that fits inside `width` by `height`.
///
/// An authored camera's film aspect is part of its field (Y61): a render from it uses this shape
/// instead of the window's, so the picture covers exactly the region its passepartout outlines.
/// The arithmetic is in whole numbers, so a 4500 × 3000 camera is exactly 3:2 rather than a rounded
/// float ratio that drifts by a pixel at print sizes.
pub fn camera_frame_size(width: u32, height: u32, camera: model::CameraSize) -> (u32, u32) {
    let width = u64::from(width.max(1));
    let height = u64::from(height.max(1));
    let (camera_width, camera_height) = (u64::from(camera.width().max(1)), u64::from(camera.height().max(1)));
    // The reduced ratio lets a common camera (4500 × 3000 = 3:2) keep an exact integer aspect in
    // the fitting frame instead of drifting by half a pixel when an odd room height is rounded.
    let gcd = |mut a: u64, mut b: u64| {
        while b != 0 {
            let next = a % b;
            a = b;
            b = next;
        }
        a.max(1)
    };
    let divisor = gcd(camera_width, camera_height);
    let (ratio_width, ratio_height) = (camera_width / divisor, camera_height / divisor);
    let scale = (width / ratio_width).min(height / ratio_height);
    if scale >= 1 {
        let fitted_width = u32::try_from(scale.saturating_mul(ratio_width)).ok();
        let fitted_height = u32::try_from(scale.saturating_mul(ratio_height)).ok();
        if let (Some(fitted_width), Some(fitted_height)) = (fitted_width, fitted_height) {
            return (fitted_width, fitted_height);
        }
    }
    // An arbitrary camera frame whose reduced ratio is larger than the room still fits by
    // rounding to whole pixels: the closest aspect that fits inside the requested rectangle.
    if width.saturating_mul(camera_height) >= height.saturating_mul(camera_width) {
        let fitted = height.saturating_mul(camera_width).saturating_add(camera_height / 2) / camera_height;
        (fitted.clamp(1, width) as u32, height as u32)
    } else {
        let fitted = width.saturating_mul(camera_height).saturating_add(camera_width / 2) / camera_width;
        (width as u32, fitted.clamp(1, height) as u32)
    }
}

/// The frame height that keeps `camera`'s aspect for a chosen `width`.
pub fn camera_frame_height(width: u32, camera: model::CameraSize) -> u32 {
    (u64::from(width.max(1))
        .saturating_mul(u64::from(camera.height().max(1)))
        .saturating_add(u64::from(camera.width().max(1)) / 2)
        / u64::from(camera.width().max(1)))
    .max(1) as u32
}

/// The frame width that keeps `camera`'s aspect for a chosen `height`.
pub fn camera_frame_width(height: u32, camera: model::CameraSize) -> u32 {
    (u64::from(height.max(1))
        .saturating_mul(u64::from(camera.width().max(1)))
        .saturating_add(u64::from(camera.height().max(1)) / 2)
        / u64::from(camera.height().max(1)))
    .max(1) as u32
}

/// Fits a draft that follows the window to the picture's room in physical pixels.
///
/// The field numbers are what a run uses, so they are updated to the room's own size: the preview is
/// then exactly one pixel per pixel and no scaling blurs it. When an authored camera is chosen the
/// draft fits that camera's film aspect inside the room instead of taking the window's shape (Y61).
/// The long side is capped and the bounds are applied, so a large display or a strange window can
/// never ask for an image the tracer refuses.
fn fit_draft_to_room(
    settings: &mut Settings,
    room: egui::Rect,
    pixels_per_point: f32,
    bounds: Bounds,
    camera: Option<model::CameraSize>,
) {
    if !settings.auto_size || !pixels_per_point.is_finite() || pixels_per_point <= 0.0 {
        return;
    }
    let encoded = |points: f32| (points * pixels_per_point).round().max(1.0) as u32;
    let (mut width, mut height) = (encoded(room.width()), encoded(room.height()));
    if let Some(camera) = camera {
        (width, height) = camera_frame_size(width, height, camera);
    }
    let longest = width.max(height);
    if longest > AUTO_DRAFT_LONG_SIDE {
        let scale = AUTO_DRAFT_LONG_SIDE as f32 / longest as f32;
        width = ((width as f32 * scale).round() as u32).max(1);
        height = ((height as f32 * scale).round() as u32).max(1);
        if let Some(camera) = camera {
            (width, height) = camera_frame_size(width, height, camera);
        }
    }
    settings.width = width;
    settings.height = height;
    settings.clamp(bounds);
    if let Some(camera) = camera {
        (settings.width, settings.height) = camera_frame_size(settings.width, settings.height, camera);
    }
}

/// The limits a render's numbers are kept inside.
///
/// They are handed in by the shell from the final render's own constants (`final::MIN_SIDE` and its
/// neighbours) instead of being written here: two copies of a cap that disagree would offer a size
/// the tracer refuses, and a UI crate that depended on a `wgpu` crate to read a number would break
/// the layering (`AGENTS.md` §3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    /// The smallest side, in pixels.
    pub min_side: u32,
    /// The largest side, in pixels.
    pub max_side: u32,
    /// The fewest samples per pixel.
    pub min_samples: u32,
    /// The most samples per pixel.
    pub max_samples: u32,
    /// The largest image, in pixels.
    pub max_pixels: u64,
    /// The fewest light bounces one path takes.
    pub min_bounces: u32,
    /// The most light bounces one path takes.
    pub max_bounces: u32,
    /// The largest sample clamp, in linear radiance; zero is off.
    pub max_clamp: f32,
}

impl Bounds {
    /// The largest side this image may have, given its other side and the pixel cap.
    pub fn widest(self, other: u32) -> u32 {
        let other = u64::from(other.max(1));
        let by_pixels = self.max_pixels / other;
        u32::try_from(by_pixels).unwrap_or(u32::MAX).clamp(self.min_side, self.max_side)
    }
}

/// The ready sizes the render place offers: a window-following draft, screen resolutions and
/// print or photo plates at 300 dpi.
///
/// A preset fills the width, height and sample count; the samples are chosen by what the size is
/// for — a screen preview needs a fraction of a second, a plate or a print needs the denoiser's
/// clean edge — and a person may still edit any of the three afterwards. The list is data: the
/// selector draws every entry in [`Preset::ALL`] and [`Preset::matching`] says which one the
/// current numbers stand for (U167).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    /// The window's own physical size, following the room as it resizes.
    Draft,
    /// 1280 × 720, a small screen or a quick look.
    Screen720,
    /// 1920 × 1080, full high definition.
    ScreenFullHd,
    /// 2560 × 1440, quad high definition.
    ScreenQhd,
    /// 3840 × 2160, 4K ultra high definition.
    Screen4k,
    /// A5 at 300 dpi: 1748 × 2480.
    PrintA5,
    /// A4 at 300 dpi: 2480 × 3508.
    Print,
    /// A 10 × 15 cm photo at 300 dpi: 1181 × 1772.
    Photo10x15,
    /// A 13 × 18 cm photo at 300 dpi: 1535 × 2126.
    Photo13x18,
}

impl Preset {
    /// Every preset, in the selector's order: draft, screens, prints, photos.
    pub const ALL: [Self; 9] = [
        Self::Draft,
        Self::Screen720,
        Self::ScreenFullHd,
        Self::ScreenQhd,
        Self::Screen4k,
        Self::PrintA5,
        Self::Print,
        Self::Photo10x15,
        Self::Photo13x18,
    ];

    /// The image size the preset sets in pixels. Quality is chosen separately (Y60), so changing
    /// a size preset never changes the sample count or bounces.
    pub fn values(self) -> (u32, u32) {
        match self {
            Self::Draft => (1920, 1080),
            Self::Screen720 => (1280, 720),
            Self::ScreenFullHd => (1920, 1080),
            Self::ScreenQhd => (2560, 1440),
            Self::Screen4k => (3840, 2160),
            Self::PrintA5 => (1748, 2480),
            Self::Print => (2480, 3508),
            Self::Photo10x15 => (1181, 1772),
            Self::Photo13x18 => (1535, 2126),
        }
    }

    /// The words the preset's name carries.
    pub fn label(self) -> Message {
        match self {
            Self::Draft => Message::RenderPresetDraft,
            Self::Screen720 => Message::RenderPresetScreen720,
            Self::ScreenFullHd => Message::RenderPresetScreenFullHd,
            Self::ScreenQhd => Message::RenderPresetScreenQhd,
            Self::Screen4k => Message::RenderPresetScreen4k,
            Self::PrintA5 => Message::RenderPresetPrintA5,
            Self::Print => Message::RenderPresetPrint,
            Self::Photo10x15 => Message::RenderPresetPhoto10x15,
            Self::Photo13x18 => Message::RenderPresetPhoto13x18,
        }
    }

    /// The second half of the selector row: `window` for the draft, the resolution otherwise.
    pub fn detail(self, lang: text::Lang) -> String {
        if let Self::Draft = self {
            return Message::RenderPresetWindow.text(lang).to_owned();
        }
        let (width, height) = self.values();
        format!("{width} × {height}")
    }

    /// The whole row as the selector draws it: name and detail.
    pub fn headline(self, lang: text::Lang) -> String {
        Message::RenderPreset.with(lang, [self.label().text(lang), self.detail(lang).as_str()])
    }

    /// The size and sample count this preset stands for with `camera` selected (Y61): a non-draft
    /// preset fits the camera's film aspect inside its nominal rectangle.
    fn values_for(self, camera: Option<model::CameraSize>) -> (u32, u32) {
        let (width, height) = self.values();
        match camera {
            Some(camera) if !matches!(self, Self::Draft) => camera_frame_size(width, height, camera),
            _ => (width, height),
        }
    }

    /// The preset the settings currently stand for, or `None` for a custom size or sample count.
    pub fn matching(settings: &Settings) -> Option<Self> {
        Self::matching_with(settings, None)
    }

    /// The preset the settings currently stand for when `camera` is the chosen authored camera.
    pub fn matching_with(settings: &Settings, camera: Option<model::CameraSize>) -> Option<Self> {
        if settings.auto_size {
            return Some(Self::Draft);
        }
        Self::ALL
            .into_iter()
            .filter(|preset| *preset != Self::Draft)
            .find(|preset| preset.values_for(camera) == (settings.width, settings.height))
    }
}

/// Which light source the scene's environment names (Y32).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvironmentMode {
    /// The uniform studio the render settings carry.
    None,
    /// An equirectangular HDRI picture.
    Hdri,
    /// The analytic physical sky.
    Sky,
}

impl EnvironmentMode {
    /// The message that names the mode on its selector.
    pub fn label(self) -> Message {
        match self {
            Self::None => Message::RenderEnvironmentNone,
            Self::Hdri => Message::RenderEnvironmentHdri,
            Self::Sky => Message::RenderEnvironmentSky,
        }
    }
}

/// The environment draft the Render place edits, kept in step with the document's own record.
#[derive(Clone, Debug, PartialEq)]
pub struct EnvironmentEdit {
    source: model::Environment,
    /// Whether the draft has edits the document has not taken yet; a sync from the document must
    /// not overwrite them while the person is still choosing a map or typing its path.
    dirty: bool,
    /// Which mode is selected.
    pub mode: EnvironmentMode,
    /// The equirectangular HDRI path, relative to the scene file or absolute.
    pub path: String,
    /// The HDRI picture's rotation about world `+Z`, in degrees.
    pub rotation: f32,
    /// The HDRI picture's radiance multiplier.
    pub hdri_intensity: f32,
    /// The sun's elevation above the horizon, in degrees.
    pub sun_elevation: f32,
    /// The sun's azimuth anticlockwise from world `+X`, in degrees.
    pub sun_azimuth: f32,
    /// The atmosphere's turbidity.
    pub turbidity: f32,
    /// The sky's radiance multiplier.
    pub sky_intensity: f32,
}

impl EnvironmentEdit {
    fn from_environment(environment: &model::Environment) -> Self {
        let mut edit = Self {
            source: environment.clone(),
            dirty: false,
            mode: EnvironmentMode::None,
            path: String::new(),
            rotation: 0.0,
            hdri_intensity: 1.0,
            sun_elevation: 45.0,
            sun_azimuth: 180.0,
            turbidity: 2.5,
            sky_intensity: 1.0,
        };
        match environment {
            model::Environment::None => {}
            model::Environment::Hdri(hdri) => {
                edit.mode = EnvironmentMode::Hdri;
                edit.path = hdri.path().to_owned();
                edit.rotation = hdri.rotation().millidegrees() as f32 / 1_000.0;
                edit.hdri_intensity = hdri.intensity();
            }
            model::Environment::Sky(sky) => {
                edit.mode = EnvironmentMode::Sky;
                edit.sun_elevation = sky.sun_elevation().millidegrees() as f32 / 1_000.0;
                edit.sun_azimuth = sky.sun_azimuth().millidegrees() as f32 / 1_000.0;
                edit.turbidity = sky.turbidity();
                edit.sky_intensity = sky.intensity();
            }
        }
        edit
    }

    /// Keeps the draft equal to the document's record when the document moved (undo, another window
    /// or a committed edit).
    pub fn sync(&mut self, current: &model::Environment) {
        if !self.dirty && &self.source != current {
            *self = Self::from_environment(current);
        }
    }

    /// Marks the draft as edited by the person; the document sync leaves it alone until Apply
    /// commits it or the record itself changes under a committed edit.
    pub fn touch(&mut self) {
        self.dirty = true;
    }

    /// Builds the document record this draft stands for, refusing an unusable path or number.
    pub fn build(&self) -> Result<model::Environment, String> {
        let degrees = |value: f32| units::Degrees::from_millidegrees((value * 1_000.0).round() as i64);
        match self.mode {
            EnvironmentMode::None => Ok(model::Environment::None),
            EnvironmentMode::Hdri => {
                model::Environment::hdri(self.path.clone(), degrees(self.rotation), self.hdri_intensity)
                    .map_err(|error| error.to_string())
            }
            EnvironmentMode::Sky => model::Environment::sky(
                degrees(self.sun_elevation),
                degrees(self.sun_azimuth),
                self.turbidity,
                self.sky_intensity,
            )
            .map_err(|error| error.to_string()),
        }
    }

    fn commit(&mut self, action: &mut Option<Action>, error: &mut Option<String>) -> bool {
        match self.build() {
            Ok(environment) => {
                self.source = environment.clone();
                self.dirty = false;
                *error = None;
                *action = Some(Action::SetEnvironment(environment));
                true
            }
            Err(reason) => {
                *error = Some(reason);
                false
            }
        }
    }
}

/// The preview performance policy the workspace remembers (Y68).
///
/// It selects the preview batch budget and the adaptive resolution band; an explicit Final Render
/// never changes its full resolution, sample count or quality because of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerformanceMode {
    /// The smallest adaptive preview and the shortest 8 ms GPU batches for the quickest response.
    Interactive,
    /// The default: 8 ms interactive and 16 ms progressive preview batches, adaptive 320–960 px.
    #[default]
    Balanced,
    /// The largest adaptive preview and 256 ms preview batches for maximum throughput.
    Maximum,
}

impl PerformanceMode {
    /// Every mode, in selector order.
    pub const ALL: [Self; 3] = [Self::Interactive, Self::Balanced, Self::Maximum];

    /// The words the selector prints for this mode.
    pub fn label(self) -> Message {
        match self {
            Self::Interactive => Message::RenderPerformanceInteractive,
            Self::Balanced => Message::RenderPerformanceBalanced,
            Self::Maximum => Message::RenderPerformanceMaximum,
        }
    }

    /// What the mode means for preview and what it never does to Final Render.
    pub fn hint(self) -> Message {
        match self {
            Self::Interactive => Message::RenderPerformanceInteractiveHint,
            Self::Balanced => Message::RenderPerformanceBalancedHint,
            Self::Maximum => Message::RenderPerformanceMaximumHint,
        }
    }
}

/// Which tab of the Render rail is showing (Y60): Setup holds every pre-render choice, Adjust
/// holds the post-render picture controls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RenderTab {
    /// Before render: shot, light, quality and materials.
    #[default]
    Setup,
    /// After render: brightness, noise, kept light mix, effects and reset.
    Adjust,
}

impl RenderTab {
    /// Both tabs, in bar order.
    pub const ALL: [Self; 2] = [Self::Setup, Self::Adjust];
    /// The word the tab prints.
    pub fn label(self) -> Message {
        match self {
            Self::Setup => Message::RenderTabSetup,
            Self::Adjust => Message::RenderTabAdjust,
        }
    }
}

/// One quality preset for the render (Y60): Draft, Good (default) or Final; any Advanced edit
/// makes the settings Custom without rewriting the stored numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QualityPreset {
    /// Quick framing draft.
    Draft,
    /// The fresh default.
    #[default]
    Good,
    /// Final plate quality.
    Final,
}

impl QualityPreset {
    /// Every preset, in segmented order.
    pub const ALL: [Self; 3] = [Self::Draft, Self::Good, Self::Final];
    /// The preset's own name.
    pub fn label(self) -> Message {
        match self {
            Self::Draft => Message::RenderQualityDraft,
            Self::Good => Message::RenderQualityGood,
            Self::Final => Message::RenderQualityFinal,
        }
    }
    /// The tooltip with the preset's values.
    pub fn hint(self) -> Message {
        match self {
            Self::Draft => Message::RenderQualityDraftHint,
            Self::Good => Message::RenderQualityGoodHint,
            Self::Final => Message::RenderQualityFinalHint,
        }
    }
    /// The samples and bounces this preset sets; budget, clamp and neural are zero/off.
    pub const fn values(self) -> (u32, u32) {
        match self {
            Self::Draft => (8, 8),
            Self::Good => (32, 12),
            Self::Final => (512, 12),
        }
    }
    /// The preset the current numbers stand for, or `None` for Custom.
    pub fn matching(settings: &Settings) -> Option<Self> {
        Self::ALL.into_iter().find(|preset| {
            let (samples, bounces) = preset.values();
            settings.samples == samples
                && settings.bounces == bounces
                && settings.budget_seconds == 0
                && settings.sample_clamp == 0.0
                && !settings.neural
        })
    }
}

/// What one render is asked for, as the page edits it.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// The image width in pixels.
    pub width: u32,
    /// The image height in pixels.
    pub height: u32,
    /// The samples taken per pixel.
    pub samples: u32,
    /// Which rail tab is showing (view state, never a render input).
    pub tab: RenderTab,
    /// The exposure multiplier applied before the filmic curve: `1.0` is the picture as metered,
    /// `2.0` is one photographic stop more light.
    pub exposure: f32,
    /// Whether the built-in global light is in the render: the default key of a scene with no
    /// authored sun and the studio environment. Off at start, so a scene's own lamps are the whole
    /// lighting; on, the studio fill and the built-in key lift the shadows.
    pub global_light: bool,
    /// The studio behind the scene, in percent of a white room: what a ray sees where the frame has
    /// no geometry. Zero is no studio and the black background a render had before it could have one;
    /// ignored while `global_light` is off.
    pub studio: f32,
    /// Whether the noise is filtered out of the finished image. Off, the samples are shown as they
    /// are: a draft at a few thousand samples is a grain a person may prefer to a filter's softness.
    pub denoise: bool,
    /// How much of the filter's picture is blended into the samples, in percent: zero is the
    /// samples as they are, 100 is the filter's own picture (Y23). Ignored while `denoise` is off.
    pub denoise_strength: f32,
    /// Whether the learned pass refines the filtered picture (Y20); off by default, ignored while
    /// `denoise` is off.
    pub neural: bool,
    /// The time budget of a run in seconds (Y21): zero is no limit, the run spends samples until
    /// the budget is gone and finishes on the samples it has.
    pub budget_seconds: u32,
    /// The most light bounces one path takes.
    pub bounces: u32,
    /// Ceiling on one sample's linear radiance; zero is off.
    pub sample_clamp: f32,
    /// The preview performance policy (Y68): batch budget and adaptive preview resolution;
    /// the explicit Final Render keeps full quality regardless of this choice.
    pub performance: PerformanceMode,
    /// Whether the draft's size follows the picture's room on the display instead of standing at a
    /// fixed number. A draft that matches the window is shown one pixel per pixel and can never be a
    /// small picture stretched across a large screen; editing a size or choosing Print turns it off.
    pub auto_size: bool,
    /// The filmic curve the finished picture ends in (Y22).
    pub look_curve: LookCurve,
    /// White balance, in kelvin.
    pub temperature: f32,
    /// Green-magenta tint, in percent.
    pub tint: f32,
    /// Glare strength, in percent.
    pub glare: f32,
    /// Glare threshold in linear radiance.
    pub glare_threshold: f32,
    /// Glare reach in pixels.
    pub glare_radius: f32,
    /// Contrast trim, in percent.
    pub contrast: f32,
    /// Saturation trim, in percent.
    pub saturation: f32,
    /// Vignette, in percent.
    pub vignette: f32,
    /// Chromatic aberration, in percent.
    pub aberration: f32,
    /// Whether the next run keeps one radiance channel per scene light (Y27), off by default;
    /// the kept picture's Scene lights rows then switch and scale a light without tracing again.
    pub light_mix: bool,
    /// Whether the render's global fog/haze volume is on (Y72), off by default.
    pub volume_enabled: bool,
    /// The volume extinction coefficient in `1/m`.
    pub volume_density: f32,
    /// The volume's linear RGB scattering albedo.
    pub volume_color: [f32; 3],
    /// The volume's in-scatter brightness in percent (100 is the tracer's 1.0).
    pub volume_brightness: f32,
    /// The volume's Henyey-Greenstein anisotropy in percent (-90..=90 is -0.9..=0.9).
    pub volume_anisotropy: f32,
    /// The dust noise's world-space cell size in metres (Y76).
    pub volume_noise_scale: f32,
    /// The band modulation depth in percent (0 uniform, 100 empty gaps) (Y76).
    pub volume_band_depth: f32,
    /// The dust distance/height falloff in metres (Y76).
    pub volume_falloff: f32,
    /// Whether emitting faces contribute dust shafts (Y94).
    pub volume_emitters: bool,
    /// Whether the environment/HDRI and sky dome contribute dust shafts (Y94).
    pub volume_environment: bool,
    /// Which part of the camera frame the render outputs (Y28).
    pub area: RenderArea,
    /// The crop rectangle's first column, in whole pixels of the frame.
    pub crop_x: u32,
    /// The crop rectangle's first row, in whole pixels of the frame.
    pub crop_y: u32,
    /// The crop rectangle's width in pixels, which is also the output image's width.
    pub crop_width: u32,
    /// The crop rectangle's height in pixels, which is also the output image's height.
    pub crop_height: u32,
    /// The node whose projected bounds the region area frames.
    pub region: Option<model::Id>,
    /// The scene environment draft the Render place edits (Y32).
    pub environment: EnvironmentEdit,
    /// Why the last environment edit was refused, if one was.
    pub environment_error: Option<String>,
    /// The image format Save writes (U219).
    pub save_format: SaveFormat,
    /// The path Save writes to, when the person chose or typed one; empty asks the file manager.
    pub save_path: String,
    /// The read-only name of the chosen camera's look profile, when it carries one (U241).
    pub camera_look: Option<String>,
}

impl Settings {
    /// The settings a page opens with: a draft, one stop and a soft studio.
    pub fn draft() -> Self {
        let (width, height) = Preset::Draft.values();
        Self {
            width,
            height,
            samples: 32,
            tab: RenderTab::Setup,
            exposure: 1.0,
            global_light: false,
            studio: SOFT_STUDIO_PERCENT,
            denoise: true,
            denoise_strength: 100.0,
            neural: false,
            budget_seconds: 0,
            bounces: 12,
            sample_clamp: 0.0,
            performance: PerformanceMode::Balanced,
            auto_size: true,
            look_curve: LookCurve::Filmic,
            temperature: NEUTRAL_TEMPERATURE,
            tint: 0.0,
            glare: 0.0,
            glare_threshold: 1.0,
            glare_radius: 16.0,
            contrast: 100.0,
            saturation: 100.0,
            vignette: 0.0,
            aberration: 0.0,
            light_mix: false,
            volume_enabled: false,
            volume_density: DEFAULT_VOLUME_DENSITY,
            volume_color: [1.0; 3],
            volume_brightness: DEFAULT_VOLUME_BRIGHTNESS_PERCENT,
            volume_anisotropy: DEFAULT_VOLUME_ANISOTROPY_PERCENT,
            volume_noise_scale: DEFAULT_VOLUME_NOISE_SCALE,
            volume_band_depth: DEFAULT_VOLUME_BAND_DEPTH_PERCENT,
            volume_falloff: DEFAULT_VOLUME_FALLOFF,
            volume_emitters: true,
            volume_environment: true,
            area: RenderArea::Full,
            crop_x: 0,
            crop_y: 0,
            crop_width: width,
            crop_height: height,
            region: None,
            environment: EnvironmentEdit::from_environment(&model::Environment::None),
            environment_error: None,
            save_format: SaveFormat::Png,
            save_path: String::new(),
            camera_look: None,
        }
    }

    /// Keeps the environment draft equal to the document's record before the page draws it.
    pub fn sync_environment(&mut self, current: &model::Environment) {
        self.environment.sync(current);
    }

    /// Whether every look number is neutral, which is today's picture unchanged (Y22).
    pub fn look_is_neutral(&self) -> bool {
        self.look_curve == LookCurve::Filmic
            && self.temperature == NEUTRAL_TEMPERATURE
            && self.tint == 0.0
            && self.glare == 0.0
            && self.contrast == 100.0
            && self.saturation == 100.0
            && self.vignette == 0.0
            && self.aberration == 0.0
    }

    /// Sets the numbers of `preset`, keeping the exposure, the studio and the denoise switch.
    ///
    /// The draft follows the window again, because that is what a draft is for; the print plate
    /// stands at A4's own size and turns the following off.
    pub fn apply(&mut self, preset: Preset) {
        let (width, height) = preset.values();
        self.width = width;
        self.height = height;
        self.auto_size = matches!(preset, Preset::Draft);
        if self.area == RenderArea::Full {
            self.crop_x = 0;
            self.crop_y = 0;
            self.crop_width = width;
            self.crop_height = height;
        }
    }

    /// Applies `preset` while keeping an authored camera's film aspect (Y61). The draft keeps its
    /// fallback size until the page fits it to the room; every other preset fits inside its nominal
    /// rectangle so manual sizes and presets never break the camera field.
    pub fn apply_for_camera(&mut self, preset: Preset, camera: Option<model::CameraSize>) {
        self.apply(preset);
        if let (Some(camera), false) = (camera, matches!(preset, Preset::Draft)) {
            (self.width, self.height) = camera_frame_size(self.width, self.height, camera);
        }
        if self.area == RenderArea::Full {
            self.crop_width = self.width;
            self.crop_height = self.height;
        }
    }

    /// Fits the current size inside an authored camera's film aspect (Y61).
    pub fn fit_to_camera(&mut self, camera: Option<model::CameraSize>) {
        if let Some(camera) = camera {
            (self.width, self.height) = camera_frame_size(self.width, self.height, camera);
        }
    }

    /// Applies one quality preset, leaving size, exposure, look, denoise and light mix alone (Y60).
    pub fn apply_quality(&mut self, preset: QualityPreset) {
        let (samples, bounces) = preset.values();
        self.samples = samples;
        self.bounces = bounces;
        self.budget_seconds = 0;
        self.sample_clamp = 0.0;
        self.neural = false;
    }

    /// Resets every post-render adjustment to neutral, without tracing or touching the document.
    pub fn reset_adjustments(&mut self) {
        self.exposure = 1.0;
        self.look_curve = LookCurve::Filmic;
        self.temperature = NEUTRAL_TEMPERATURE;
        self.tint = 0.0;
        self.glare = 0.0;
        self.glare_threshold = 1.0;
        self.glare_radius = 16.0;
        self.contrast = 100.0;
        self.saturation = 100.0;
        self.vignette = 0.0;
        self.aberration = 0.0;
        self.denoise = true;
        self.denoise_strength = 100.0;
    }

    /// Keeps every number inside `bounds`, so the page can never ask for an image the tracer refuses.
    pub fn clamp(&mut self, bounds: Bounds) {
        self.width = self.width.clamp(bounds.min_side, bounds.max_side);
        self.height = self.height.clamp(bounds.min_side, bounds.max_side);
        let narrowest = bounds.widest(self.width);
        if self.height > narrowest {
            self.height = narrowest;
        }
        let with_height = bounds.widest(self.height);
        if self.width > with_height {
            self.width = with_height;
        }
        self.samples = self.samples.clamp(bounds.min_samples, bounds.max_samples);
        if !self.exposure.is_finite() || self.exposure <= 0.0 {
            self.exposure = 1.0;
        }
        if !self.studio.is_finite() {
            self.studio = 0.0;
        }
        self.studio = self.studio.clamp(0.0, MAX_STUDIO_PERCENT);
        if !self.denoise_strength.is_finite() {
            self.denoise_strength = 100.0;
        }
        self.denoise_strength = self.denoise_strength.clamp(0.0, 100.0);
        self.temperature = finite_or(self.temperature, NEUTRAL_TEMPERATURE).clamp(MIN_TEMPERATURE, MAX_TEMPERATURE);
        self.tint = finite_or(self.tint, 0.0).clamp(-MAX_TINT, MAX_TINT);
        self.glare = finite_or(self.glare, 0.0).clamp(0.0, MAX_GLARE_PERCENT);
        self.glare_threshold = finite_or(self.glare_threshold, 1.0).clamp(0.0, MAX_GLARE_THRESHOLD);
        self.glare_radius = finite_or(self.glare_radius, 16.0).clamp(MIN_GLARE_RADIUS, MAX_GLARE_RADIUS);
        self.contrast = finite_or(self.contrast, 100.0).clamp(MIN_CONTRAST_PERCENT, MAX_CONTRAST_PERCENT);
        self.saturation = finite_or(self.saturation, 100.0).clamp(0.0, MAX_SATURATION_PERCENT);
        self.vignette = finite_or(self.vignette, 0.0).clamp(0.0, MAX_VIGNETTE_PERCENT);
        self.aberration = finite_or(self.aberration, 0.0).clamp(0.0, MAX_ABERRATION_PERCENT);
        self.budget_seconds = self.budget_seconds.min(MAX_TIME_BUDGET_SECONDS);
        self.bounces = self.bounces.clamp(bounds.min_bounces, bounds.max_bounces);
        self.sample_clamp = finite_or(self.sample_clamp, 0.0).clamp(0.0, bounds.max_clamp);
        self.volume_density =
            finite_or(self.volume_density, DEFAULT_VOLUME_DENSITY).clamp(MIN_VOLUME_DENSITY, MAX_VOLUME_DENSITY);
        for channel in &mut self.volume_color {
            *channel = finite_or(*channel, 1.0).clamp(0.0, 1.0);
        }
        self.volume_brightness = finite_or(self.volume_brightness, DEFAULT_VOLUME_BRIGHTNESS_PERCENT)
            .clamp(0.0, MAX_VOLUME_BRIGHTNESS_PERCENT);
        self.volume_anisotropy = finite_or(self.volume_anisotropy, DEFAULT_VOLUME_ANISOTROPY_PERCENT)
            .clamp(MIN_VOLUME_ANISOTROPY_PERCENT, MAX_VOLUME_ANISOTROPY_PERCENT);
        self.volume_noise_scale = finite_or(self.volume_noise_scale, DEFAULT_VOLUME_NOISE_SCALE)
            .clamp(MIN_VOLUME_NOISE_SCALE, MAX_VOLUME_NOISE_SCALE);
        self.volume_band_depth = finite_or(self.volume_band_depth, DEFAULT_VOLUME_BAND_DEPTH_PERCENT)
            .clamp(0.0, MAX_VOLUME_BAND_DEPTH_PERCENT);
        self.volume_falloff =
            finite_or(self.volume_falloff, DEFAULT_VOLUME_FALLOFF).clamp(MIN_VOLUME_FALLOFF, MAX_VOLUME_FALLOFF);
        self.crop_x = self.crop_x.min(bounds.max_side);
        self.crop_y = self.crop_y.min(bounds.max_side);
        self.crop_width = self.crop_width.min(bounds.max_side);
        self.crop_height = self.crop_height.min(bounds.max_side);
    }

    /// Makes `rect` the crop area and selects it (Y44): a region drag writes the same four fields
    /// the Frame card edits, so the frame and the fields stay one value.
    pub fn set_crop_rect(&mut self, rect: FrameRect) {
        self.area = RenderArea::Crop;
        self.crop_x = rect.x;
        self.crop_y = rect.y;
        self.crop_width = rect.width;
        self.crop_height = rect.height;
    }

    /// The rectangle of the frame the page draws as the active area, if one is chosen (Y44).
    fn area_rect(&self, region_frame: Option<FrameRect>) -> Option<FrameRect> {
        match self.area {
            RenderArea::Full => None,
            RenderArea::Crop => {
                Some(FrameRect { x: self.crop_x, y: self.crop_y, width: self.crop_width, height: self.crop_height })
            }
            RenderArea::Region => region_frame,
        }
    }

    /// Why the chosen crop or region cannot be rendered, as a readable sentence (Y28).
    ///
    /// A rectangle outside the frame or with a side under the tracer's floor, and a region with no
    /// node chosen, are refused here so the Frame card says why and the Render button is disabled.
    pub fn area_error(&self, bounds: Bounds, lang: text::Lang) -> Option<String> {
        match self.area {
            RenderArea::Full => None,
            RenderArea::Crop => {
                if self.crop_width < bounds.min_side || self.crop_height < bounds.min_side {
                    return Some(Message::RenderCropTooSmall.with(
                        lang,
                        [bounds.min_side.to_string(), self.crop_width.to_string(), self.crop_height.to_string()],
                    ));
                }
                let right = self.crop_x.checked_add(self.crop_width);
                let bottom = self.crop_y.checked_add(self.crop_height);
                if right.is_none_or(|right| right > self.width) || bottom.is_none_or(|bottom| bottom > self.height) {
                    return Some(Message::RenderCropOutside.with(
                        lang,
                        [
                            self.crop_width.to_string(),
                            self.crop_height.to_string(),
                            self.crop_x.to_string(),
                            self.crop_y.to_string(),
                            self.width.to_string(),
                            self.height.to_string(),
                        ],
                    ));
                }
                None
            }
            RenderArea::Region => self.region.is_none().then(|| Message::RenderRegionMissing.text(lang).to_owned()),
        }
    }

    /// The reason a run cannot start, as a sentence: the frame size first, then the area (Y28).
    pub fn refusal_text(&self, bounds: Bounds, lang: text::Lang) -> Option<String> {
        self.refusal().map(|message| message.text(lang).to_owned()).or_else(|| self.area_error(bounds, lang))
    }

    /// Why this render cannot start, if it cannot.
    pub fn refusal(&self) -> Option<Message> {
        // A destination is not one of the reasons any more: the run draws a picture and the save
        // writes it (Y12).
        if u64::from(self.width) * u64::from(self.height) == 0 { Some(Message::RenderNeedsSize) } else { None }
    }
}

/// A finite number or its fallback, for the page's clamp of a broken setting.
fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

/// The picture the place draws: the texture the shell put the last snapshot in, and its own size.
///
/// The page never touches a device: it is handed a [`egui::TextureId`] and the picture's size, which
/// is the aspect it keeps, and paints that texture into the room it was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture {
    /// The texture the shell registered for the picture.
    pub texture: egui::TextureId,
    /// The picture's width in pixels.
    pub width: u32,
    /// The picture's height in pixels.
    pub height: u32,
    /// Where these pixels sit inside the render frame (Y44).
    pub frame: PictureFrame,
}

/// The rectangle of the full render frame a shown picture covers, in frame pixels (Y44).
///
/// A whole-frame picture covers the full frame; a crop or region run's picture covers the requested
/// rectangle, so a drag or the drawn area frame maps through the picture's own cover rather than
/// assuming the picture is always the whole frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PictureFrame {
    /// The first frame column the picture covers.
    pub x: u32,
    /// The first frame row the picture covers.
    pub y: u32,
    /// The width the picture covers, in frame pixels.
    pub width: u32,
    /// The height the picture covers, in frame pixels.
    pub height: u32,
    /// The full render frame's width in pixels.
    pub frame_width: u32,
    /// The full render frame's height in pixels.
    pub frame_height: u32,
}

impl PictureFrame {
    /// The whole frame `width × height`, with the picture covering all of it.
    pub const fn full(width: u32, height: u32) -> Self {
        Self { x: 0, y: 0, width, height, frame_width: width, frame_height: height }
    }
}

/// A rectangle of the full render frame, in whole pixels from its top-left corner (Y44).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameRect {
    /// The first column.
    pub x: u32,
    /// The first row.
    pub y: u32,
    /// The width.
    pub width: u32,
    /// The height.
    pub height: u32,
}

/// The scene-side identity of the frame a picture was traced from.
///
/// The fields mirror the cache key the shell builds when it evaluates a render frame: any edit to
/// the document, a hidden node, a material or an instance changes one of them and makes the kept
/// picture a picture of another scene.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStamp {
    /// The document revision the frame was built at.
    pub revision: u64,
    /// The editor visibility revision.
    pub visibility: u64,
    /// The working product, or zero for the root scene.
    pub product: u64,
    /// The catalogue directory version.
    pub directory: u64,
    /// The material library version.
    pub materials: u64,
    /// The interior asset library version.
    pub interior: u64,
}

/// The scene inputs a run traced from, other than the page's own settings.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SceneTrace {
    /// The exact render camera: eye basis, projection and lens.
    pub camera: scene::Camera,
    /// The identity of the evaluated render frame.
    pub frame: FrameStamp,
}

/// Every pre-render input of a finished picture.
///
/// Exposure, the look curve, denoise and the kept per-light mix edit the finished radiance and are
/// deliberately absent: they re-tone or re-blend the kept picture without tracing another sample.
/// Everything here changes what the tracer must draw, so changing any field marks the picture out of
/// date until Render runs again.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderInputs {
    width: u32,
    height: u32,
    samples: u32,
    bounces: u32,
    sample_clamp: f32,
    budget_seconds: u32,
    neural: bool,
    studio: f32,
    global_light: bool,
    light_mix: bool,
    volume_enabled: bool,
    volume_density: f32,
    volume_color: [f32; 3],
    volume_brightness: f32,
    volume_anisotropy: f32,
    volume_noise_scale: f32,
    volume_band_depth: f32,
    volume_falloff: f32,
    volume_emitters: bool,
    volume_environment: bool,
    area: RenderArea,
    crop: Option<FrameRect>,
    region: Option<model::Id>,
    camera: scene::Camera,
    frame: FrameStamp,
    environment: model::Environment,
}

impl RenderInputs {
    /// The pre-render inputs `settings` asks for, with the scene trace and document environment.
    pub fn of(settings: &Settings, trace: SceneTrace, environment: &model::Environment) -> Self {
        Self {
            width: settings.width,
            height: settings.height,
            samples: settings.samples,
            bounces: settings.bounces,
            sample_clamp: settings.sample_clamp,
            budget_seconds: settings.budget_seconds,
            neural: settings.neural,
            studio: settings.studio,
            global_light: settings.global_light,
            light_mix: settings.light_mix,
            volume_enabled: settings.volume_enabled,
            volume_density: settings.volume_density,
            volume_color: settings.volume_color,
            volume_brightness: settings.volume_brightness,
            volume_anisotropy: settings.volume_anisotropy,
            volume_noise_scale: settings.volume_noise_scale,
            volume_band_depth: settings.volume_band_depth,
            volume_falloff: settings.volume_falloff,
            volume_emitters: settings.volume_emitters,
            volume_environment: settings.volume_environment,
            area: settings.area,
            crop: (settings.area == RenderArea::Crop).then_some(FrameRect {
                x: settings.crop_x,
                y: settings.crop_y,
                width: settings.crop_width,
                height: settings.crop_height,
            }),
            region: (settings.area == RenderArea::Region).then_some(settings.region).flatten(),
            camera: trace.camera,
            frame: trace.frame,
            environment: environment.clone(),
        }
    }
}

/// What one run of the place has taken and where it got to: the numbers the status row prints.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// The image width the run was asked for.
    pub width: u32,
    /// The image height the run was asked for.
    pub height: u32,
    /// The samples it has taken.
    pub done: u32,
    /// The samples it owes.
    pub total: u32,
    /// How long it has taken.
    pub elapsed: Duration,
    /// How much longer it needs, from the samples it has taken; `None` before the first one.
    pub estimate: Option<Duration>,
    /// Every pre-render input this run traced from.
    pub inputs: RenderInputs,
}

impl Run {
    /// How far the run is, as `0.0..=1.0`, which a progress bar draws.
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            return 0.0;
        }
        self.done.min(self.total) as f32 / self.total as f32
    }

    /// Whether the picture this run published is still what the page's current pre-render inputs
    /// would draw: camera, lens/projection, lights and scene frame, environment, quality, size,
    /// samples, area and the pre-render switches.
    fn is_current(&self, settings: &Settings, trace: SceneTrace, environment: &model::Environment) -> bool {
        self.inputs == RenderInputs::of(settings, trace, environment)
    }
}

/// Where the run is, as the page draws it.
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// Nothing is running and nothing has been drawn yet: the page offers its numbers and its Render
    /// button.
    Idle,
    /// A run is in flight; the picture it has already published is on the screen beside these numbers.
    Running(Run),
    /// The run finished: the place holds its image, and the picture of it is on the page.
    Done(Run),
    /// The person stopped the run: the last picture stays and no new image is kept.
    Cancelled(Run),
    /// The run refused, with the sentence that says why.
    Failed(String),
}

impl Stage {
    /// Whether a run is in flight, which is what a surface polls before it starts another.
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running(_))
    }

    /// The numbers of the run this stage is about, in every stage that has one.
    pub fn run(&self) -> Option<&Run> {
        match self {
            Self::Idle | Self::Failed(_) => None,
            Self::Running(run) | Self::Done(run) | Self::Cancelled(run) => Some(run),
        }
    }
}

/// What the picture's drag and wheel do (U167).
///
/// The default is a picture viewer: the frozen image is panned and zoomed like a photograph, with
/// no camera move and no render. Turning the scene is a separate, explicit mode, because an orbit
/// costs a render while inspecting a plate should not — and a person who only wants to look closer
/// should never turn the cabinet by accident.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PictureMode {
    /// Move and zoom the picture on screen; the camera and the render stay as they are.
    #[default]
    View,
    /// Orbit, pan and zoom the render's own camera; a draft preview follows and release redraws.
    Camera,
    /// Drag a rectangle over the picture to set the render area (Y44); right-drag still pans and
    /// the wheel still zooms the picture.
    Region,
}

/// One scene camera the render place can draw from.
///
/// A choice is either an authored camera node — by its document id, never its name, because names
/// change — or the viewport's own navigable view. Choosing a camera changes only this render place:
/// the document's active camera stays what the document says, and no revision moves (U167).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraChoice {
    /// The authored camera with this node id.
    Camera(model::Id),
    /// The navigable view the viewport shows.
    View,
}

/// One row of the render place's camera selector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraOption {
    /// What choosing this row asks the shell for.
    pub choice: CameraChoice,
    /// The camera's name, in the interface language for the view option.
    pub name: String,
}

/// One light node of the scene, as the Render place lists it.
///
/// The switch is the session's visibility flag, never a document edit: hiding a light has always
/// meant it contributes nothing, and the render place only brings that switch beside the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct LightOption {
    /// The light node's id.
    pub id: model::Id,
    /// The node's user-visible name.
    pub name: String,
    /// Sun, point or rectangular emitter, only for the tooltip.
    pub kind: model::LightKind,
    /// Whether the light contributes to the frame now.
    pub on: bool,
    /// Whether an ancestor hides it, so its own switch cannot turn it on.
    pub blocked: bool,
    /// The light's row in the kept light mix, when the place holds a mixed picture for it (Y27):
    /// the row then switches and scales the kept picture instead of the scene's visibility.
    pub mix: Option<MixOption>,
}

/// One light's kept-mix controls in the Scene lights card (Y27).
#[derive(Clone, Debug, PartialEq)]
pub struct MixOption {
    /// Whether the light contributes to the kept mix.
    pub on: bool,
    /// Its strength in percent of the light as traced, `0..=MAX_MIX_STRENGTH_PERCENT`.
    pub strength: f32,
    /// Its linear RGB colour in the kept mix.
    pub colour: [f32; 3],
}

/// How the finished picture is shown: its zoom and its pan inside the picture's room.
///
/// This is view state of the place, never document data and never render settings. Fit is
/// `zoom == 1` with no pan; every zoom keeps the point under the pointer under it, which is what a
/// hand expects from a picture viewer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PictureView {
    /// Zoom relative to the fitted picture: `1.0` fits the room, larger looks closer.
    pub zoom: f32,
    /// Pan offset from the room's centre, in screen points.
    pub pan: egui::Vec2,
    /// The live region drag, if one is in progress (Y44).
    drag: Option<RegionDrag>,
}

/// The area settings before a region drag, so Escape restores them bit for bit (Y44).
#[derive(Clone, Copy, Debug, PartialEq)]
struct RegionBaseline {
    area: RenderArea,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl RegionBaseline {
    /// Captures the page's current area settings.
    fn of(settings: &Settings) -> Self {
        Self {
            area: settings.area,
            x: settings.crop_x,
            y: settings.crop_y,
            width: settings.crop_width,
            height: settings.crop_height,
        }
    }

    /// Puts the captured area settings back.
    fn restore(self, settings: &mut Settings) {
        settings.area = self.area;
        settings.crop_x = self.x;
        settings.crop_y = self.y;
        settings.crop_width = self.width;
        settings.crop_height = self.height;
    }
}

/// One Region tool drag: where the pointer pressed and the area to return to on escape (Y44).
#[derive(Clone, Copy, Debug, PartialEq)]
struct RegionDrag {
    anchor: egui::Pos2,
    baseline: RegionBaseline,
    cancelled: bool,
}

impl Default for PictureView {
    fn default() -> Self {
        Self { zoom: 1.0, pan: egui::Vec2::ZERO, drag: None }
    }
}

impl PictureView {
    /// Returns to the fitted picture: the whole image in the room, centred.
    pub fn fit(&mut self) {
        self.zoom = 1.0;
        self.pan = egui::Vec2::ZERO;
    }

    /// Cancels a live region drag and restores the area it started from; returns whether a drag
    /// was active (Y44). The drag stays suppressed until the pointer is released.
    pub fn cancel_region_drag(&mut self, settings: &mut Settings) -> bool {
        let Some(drag) = self.drag.as_mut() else {
            return false;
        };
        if !drag.cancelled {
            drag.baseline.restore(settings);
            drag.cancelled = true;
        }
        true
    }

    /// Forgets a region drag whose pointer the page no longer follows (Y44).
    pub fn clear_region_drag(&mut self, settings: &mut Settings) {
        if let Some(drag) = self.drag.take()
            && !drag.cancelled
        {
            drag.baseline.restore(settings);
        }
    }

    /// Sets the picture to one image pixel per screen pixel at the display's scale.
    ///
    /// `base_scale` is the fitted picture's points per image pixel and `pixels_per_point` is the
    /// display's scale, so one picture pixel occupies `1 / pixels_per_point` points.
    pub fn actual(&mut self, base_scale: f32, pixels_per_point: f32) {
        let scale = base_scale.max(f32::EPSILON);
        let ppp = pixels_per_point.max(f32::EPSILON);
        self.zoom = ((1.0 / ppp) / scale).clamp(MIN_PICTURE_ZOOM, MAX_PICTURE_ZOOM);
        self.pan = egui::Vec2::ZERO;
    }

    /// The rectangle the picture occupies in `room` at this zoom and pan.
    pub fn rendered(&self, base: egui::Rect, room: egui::Rect) -> egui::Rect {
        let zoom = if self.zoom.is_finite() { self.zoom.clamp(MIN_PICTURE_ZOOM, MAX_PICTURE_ZOOM) } else { 1.0 };
        let size = base.size() * zoom;
        let pan = if self.pan.is_finite() { self.pan } else { egui::Vec2::ZERO };
        egui::Rect::from_center_size(room.center() + pan, size)
    }

    /// Slides the picture by `delta` screen points, keeping a part of it in the room.
    pub fn pan_by(&mut self, delta: egui::Vec2, base: egui::Rect, room: egui::Rect) {
        if !delta.is_finite() {
            return;
        }
        self.pan += delta;
        self.clamp(base, room);
    }

    /// Zooms around `pointer` by `factor`, keeping the point under the pointer under it.
    pub fn zoom_at(&mut self, pointer: egui::Pos2, factor: f32, base: egui::Rect, room: egui::Rect) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let before = self.rendered(base, room);
        let width = before.width().max(f32::EPSILON);
        let height = before.height().max(f32::EPSILON);
        let u = ((pointer.x - before.left()) / width).clamp(0.0, 1.0);
        let v = ((pointer.y - before.top()) / height).clamp(0.0, 1.0);
        let zoom = (self.zoom * factor).clamp(MIN_PICTURE_ZOOM, MAX_PICTURE_ZOOM);
        if (zoom - self.zoom).abs() <= f32::EPSILON {
            return;
        }
        self.zoom = zoom;
        let size = base.size() * self.zoom;
        let center = pointer - egui::vec2((u - 0.5) * size.x, (v - 0.5) * size.y);
        self.pan = center - room.center();
        self.clamp(base, room);
    }

    /// Keeps the picture from being panned completely out of its room.
    fn clamp(&mut self, base: egui::Rect, room: egui::Rect) {
        let size = base.size() * self.zoom;
        let limit = |span: f32, room_span: f32| -> f32 {
            if span <= room_span {
                ((room_span - span) * 0.5).max(0.0) + theme::STEP * 8.0
            } else {
                (span * 0.5 + room_span * 0.5 - theme::STEP * 8.0).max(0.0)
            }
        };
        let (lx, ly) = (limit(size.x, room.width()), limit(size.y, room.height()));
        self.pan.x = if self.pan.x.is_finite() { self.pan.x.clamp(-lx, lx) } else { 0.0 };
        self.pan.y = if self.pan.y.is_finite() { self.pan.y.clamp(-ly, ly) } else { 0.0 };
    }
}

/// The image file a Save writes (U219).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SaveFormat {
    /// An 8-bit PNG.
    #[default]
    Png,
    /// A 16-bit PNG.
    Png16,
    /// A 16-bit TIFF.
    Tiff16,
}

impl SaveFormat {
    /// Every format the Save section offers, in selector order.
    pub const ALL: [Self; 3] = [Self::Png, Self::Png16, Self::Tiff16];

    /// The extension the format is written with.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Png16 => "png",
            Self::Tiff16 => "tif",
        }
    }

    /// The words the selector prints for this format.
    pub fn label(self) -> Message {
        match self {
            Self::Png => Message::RenderSaveFormatPng,
            Self::Png16 => Message::RenderSaveFormatPng16,
            Self::Tiff16 => Message::RenderSaveFormatTiff16,
        }
    }
}

/// The selected camera card's editor, handed in by the shell when the render settings may edit the
/// chosen authored camera directly through the camera commands (Y50).
pub struct CameraSettings<'a> {
    /// The session whose camera commands the card dispatches (undoable like any document edit).
    pub session: &'a mut engine::Session,
    /// The card's persistent draft and error state, owned by the shell window.
    pub card: &'a mut crate::CameraCard,
    /// The camera whose next viewport click picks the focus distance, when pick mode is armed.
    pub focus_pick: Option<model::Id>,
}

/// One page: the scene it is about, the settings it edits, where the last run got to and its picture.
pub struct Page<'a> {
    /// The scene the image will be of, by the name the tab shows.
    pub scene: &'a str,
    /// Every camera this scene offers the selector: its authored cameras and the viewport view.
    pub cameras: &'a [CameraOption],
    /// Every light node of the scene, in tree order.
    pub lights: &'a [LightOption],
    /// Every scene node the region selector can frame, in tree order (Y28).
    pub regions: &'a [RegionOption],
    /// The editable camera card for the selected authored camera, when the shell provides it (Y50).
    pub camera_settings: Option<CameraSettings<'a>>,
    /// The rectangle the chosen region node projects to in the frame, when Region is selected
    /// (Y44); the shell computes it from the camera and project.
    pub region_frame: Option<FrameRect>,
    /// The camera the render is currently from.
    pub camera_selected: CameraChoice,
    /// The chosen authored camera's own pixel frame, when the choice is a scene camera.
    pub camera_size: Option<model::CameraSize>,
    /// Whether the place holds a free orbit camera of its own rather than the scene's own.
    pub camera_free: bool,
    /// The scene's lighting environment from the document (Y32).
    pub environment: &'a model::Environment,
    /// The camera and frame identity the page would trace right now.
    pub trace: SceneTrace,
    /// The numbers, edited in place.
    pub settings: &'a mut Settings,
    /// The limits the numbers are kept inside.
    pub bounds: Bounds,
    /// Where the last run got to.
    pub stage: &'a Stage,
    /// The last picture the shell published, if a run has drawn one.
    pub picture: Option<Picture>,
    /// Whether the place holds a finished image the Save button can write.
    pub has_image: bool,
    /// Whether the kept picture carries a filtered pair that Denoise can blend live (Y60).
    pub denoise_available: bool,
    /// What the last save of that image did, if one was asked for.
    pub saved: Option<&'a Saved>,
    /// What the picture's drag and wheel do now.
    pub mode: PictureMode,
    /// The picture viewer's zoom and pan, edited in place.
    pub view: &'a mut PictureView,
    /// Whether the picture on screen is a draft preview of a moving camera.
    pub draft: bool,
}

/// What the last save of the kept image did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Saved {
    /// The image was written to this file.
    Written(PathBuf),
    /// The write refused, with the sentence that says why; the image is still held.
    Refused(String),
}

/// Which part of the camera frame the render outputs (Y28).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RenderArea {
    /// The whole camera frame at the chosen size.
    #[default]
    Full,
    /// A typed rectangle of the frame, in whole pixels.
    Crop,
    /// The rectangle that frames a chosen scene node's world bounds.
    Region,
}

impl RenderArea {
    /// The selector's order: the whole frame first, then the two narrower kinds.
    pub const ALL: [Self; 3] = [Self::Full, Self::Crop, Self::Region];

    /// The words the selector prints for this area.
    pub fn label(self) -> Message {
        match self {
            Self::Full => Message::RenderAreaFull,
            Self::Crop => Message::RenderAreaCrop,
            Self::Region => Message::RenderAreaRegion,
        }
    }
}

/// One scene node the region selector can frame, by id and name (Y28).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegionOption {
    /// The node's stable id.
    pub id: model::Id,
    /// The node's user-visible name.
    pub name: String,
}

/// One mouse gesture over the picture, which moves the render's own camera (U163).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CameraMove {
    /// Turn the scene about the camera's target: `dx` and `dy` are the drag in screen points.
    Orbit {
        /// Horizontal drag in points.
        dx: f32,
        /// Vertical drag in points.
        dy: f32,
    },
    /// Slide the view across the picture: `dx`, `dy` in points over a picture `height` tall.
    Pan {
        /// Horizontal drag in points.
        dx: f32,
        /// Vertical drag in points.
        dy: f32,
        /// The height of the picture's room in points, which scales the pan to the view.
        height: f32,
    },
    /// Scale the view by the wheel: positive points zoom in.
    Zoom {
        /// Scroll points, positive towards the viewer.
        points: f32,
    },
    /// The hand let go of a drag, so the shell may redraw from the settled camera.
    Settled,
}

/// What the page asked the shell to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Start a render with these settings.
    Render,
    /// Stop the run in flight at its next sample.
    Cancel,
    /// Ask the system file manager where the kept image goes, and write it there.
    Save,
    /// Ask the system file manager for the path Save should write to (U219).
    BrowseSave,
    /// Open the folder the save path or last saved picture lives in (U219).
    OpenSaveFolder,
    /// Ask the system file manager for an HDRI environment map (U219).
    BrowseEnvironment,
    /// Switch a live render pane back to the scene view (U219).
    LeavePane,
    /// Open the full render place/settings from a live render pane (Y49).
    OpenSettings,
    /// Open the material window: the records this render draws with (Y14).
    Materials,
    /// Move the render's own camera, or report that a gesture settled.
    Camera(CameraMove),
    /// Choose which scene camera the render is from.
    ChooseCamera(CameraChoice),
    /// Apply an auto-focus or pick-focus request from the render camera settings (Y50).
    Focus(crate::CameraFocusRequest),
    /// Report that the save path was copied to the clipboard (Y50).
    PathCopied,
    /// Replace the scene's lighting environment through `scene.environment.set` (Y32).
    SetEnvironment(model::Environment),
    /// Switch one scene light on or off in the session's visibility flags.
    SetLight {
        /// The light node to switch.
        id: model::Id,
        /// Whether it should contribute to the frame.
        on: bool,
    },
    /// Switch one light on or off in the kept light mix, without touching the scene (Y27).
    SetMixLight {
        /// The light node to switch.
        id: model::Id,
        /// Whether it contributes to the kept picture.
        on: bool,
    },
    /// Set one light's strength in the kept light mix, in percent (Y27).
    SetMixStrength {
        /// The light node to scale.
        id: model::Id,
        /// The strength in percent of the light as traced.
        percent: f32,
    },
    /// Set one light's colour in the kept light mix, in linear RGB (Y27).
    SetMixColour {
        /// The light node to tint.
        id: model::Id,
        /// The chosen linear RGB colour.
        colour: [f32; 3],
    },
    /// Reset the picture's width and height to the chosen camera's own frame.
    UseCameraSize(model::CameraSize),
    /// Switch what a picture gesture does: inspect the picture, or move the camera.
    SetMode(PictureMode),
    /// Drop the free camera and return to the scene's own.
    ResetCamera,
    /// Reset the post-render adjustments and the kept light mix (Y60).
    ResetAdjustments,
    /// Leave the place and go back to the document.
    Close,
}

/// Draws the page in the room the shell gives it and returns the one action it asked for, if any.
///
/// The page draws no host of its own: the shell hands it the workspace's area, exactly as it hands
/// the ribbon its band, so the frame keeps one owner per rectangle (ADR 0080, `cargo xtask ui-rules`).
/// The area is filled — the place replaces the scene rather than floating over it — and the picture
/// takes everything the rail does not (ADR 0250).
pub fn show(ui: &mut Ui, page: Page<'_>) -> Option<Action> {
    let lang = crate::language(ui.ctx());
    let Page {
        scene: _,
        cameras,
        lights,
        regions: _,
        camera_settings,
        region_frame,
        camera_selected,
        camera_size,
        camera_free,
        environment,
        trace,
        settings,
        bounds,
        stage,
        picture,
        has_image,
        denoise_available,
        saved,
        mode,
        view,
        draft,
    } = page;
    settings.sync_environment(environment);
    settings.clamp(bounds);
    if !has_image && settings.tab == RenderTab::Adjust {
        settings.tab = RenderTab::Setup;
    }
    let mut action = None;
    let mut mode = mode;
    let denoise_pending = has_image && settings.denoise && !denoise_available;
    let stale = !stage.is_running()
        && (denoise_pending || stage.run().is_some_and(|run| !run.is_current(settings, trace, environment)));
    if picture.is_none() && mode == PictureMode::Region {
        // A region needs a picture to drag over: never stay armed without one.
        mode = PictureMode::View;
        action = Some(Action::SetMode(PictureMode::View));
    }
    let has_picture = picture.is_some();
    let area = ui.available_rect_before_wrap().intersect(ui.clip_rect());
    crate::targets::register(
        ui.ctx(),
        crate::targets::Target::new(
            crate::targets::ids::SURFACE_RENDER,
            Message::RenderTitle.text(lang),
            crate::targets::TargetKind::Surface,
        )
        .value(format!(
            "tab={} mode={}",
            match settings.tab {
                RenderTab::Setup => "setup",
                RenderTab::Adjust => "adjust",
            },
            match mode {
                PictureMode::View => "view",
                PictureMode::Region => "region",
                PictureMode::Camera => "camera",
            }
        ))
        .rect(area.is_positive().then_some(area)),
    );
    egui::Frame::new().fill(theme::panel(ui)).show(ui, |ui| {
        ui.set_min_size(area.size());
        ui.set_clip_rect(ui.clip_rect().intersect(area));
        header_row(ui, header_rect(area), &mut action, lang);
        let room = picture_room(area);
        let ppp = ui.ctx().pixels_per_point();
        let fit_room = picture_fit_room(room);
        // A window-following draft takes the room's own physical size before its numbers are drawn:
        // the field and the picture say the same thing, and the picture is never a small render
        // stretched over a big room (U164).
        if !stage.is_running() {
            fit_draft_to_room(settings, fit_room, ppp, bounds, camera_size);
        }
        let base = picture.map(|picture| {
            if draft {
                // A draft is a temporary low-resolution preview of the camera being moved; fitting
                // it to the room is the point, and the badge says why it is soft (U167).
                fitted(fit_room, picture.width, picture.height)
            } else {
                native_window(fit_room, picture.width, picture.height, ppp)
            }
        });
        if let Some(next) = picture_toolbar(ui, toolbar_rect(area), picture, base, mode, view, ppp, lang) {
            action = Some(next);
        }
        let camera_name = cameras
            .iter()
            .find(|option| option.choice == camera_selected)
            .map_or_else(|| Message::RenderViewCameraName.text(lang).to_owned(), |option| option.name.clone());
        if let Some(rect) = paint_picture(
            ui,
            room,
            base,
            picture,
            draft,
            view,
            settings,
            region_frame,
            stage,
            &camera_name,
            stale,
            lang,
        ) && let Some(base) = base
            && let Some(picture) = picture
            && let Some(next) = picture_navigation(
                ui,
                rect,
                room,
                base,
                mode,
                ui.make_persistent_id("render.page.picture"),
                PictureInput { settings, bounds, view, picture },
            )
        {
            action = Some(next);
        }
        status_row(ui, status_rect(area), StatusRow { stage, mode, draft, stale, lang });
        let rail = rail_rect(area).shrink2(egui::vec2(GAP, GAP));
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(rail).layout(egui::Layout::top_down(egui::Align::Min)),
            |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(rail));
                ui.set_max_width(rail.width().max(0.0));
                let mut rail = Rail {
                    cameras,
                    lights,
                    camera_settings,
                    camera_selected,
                    camera_size,
                    camera_free,
                    settings,
                    bounds,
                    stage,
                    has_image,
                    has_picture,
                    denoise_available,
                    saved,
                    action: &mut action,
                    lang,
                };
                rail_content(ui, &mut rail);
            },
        );
    });
    if ui.ctx().input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        // Escape cancels a live region drag first, then leaves the active tool mode, then the place:
        // a person who turned the view or armed the region tool by accident should not lose the
        // render place with one key (U167, Y44).
        if mode == PictureMode::Region && view.cancel_region_drag(settings) {
            action = None;
        } else {
            action = Some(if mode == PictureMode::View { Action::Close } else { Action::SetMode(PictureMode::View) });
        }
    }
    if stage.is_running() {
        // Y64: progress refreshes at 10 Hz; new snapshots and finished answers notify the shell.
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }
    action
}

/// The page's top header: the way back, the Render title and the scene it will draw.
fn header_rect(area: egui::Rect) -> egui::Rect {
    egui::Rect::from_min_max(area.min, egui::pos2(area.right(), (area.top() + HEADER_HEIGHT).min(area.bottom())))
}

/// The area under the top header.
fn body_rect(area: egui::Rect) -> egui::Rect {
    egui::Rect::from_min_max(egui::pos2(area.left(), (area.top() + HEADER_HEIGHT).min(area.bottom())), area.max)
}

fn header_row(ui: &mut Ui, rect: egui::Rect, action: &mut Option<Action>, lang: text::Lang) {
    let width = rect.width().max(0.0);
    let back_width = 160.0f32.min(width * 0.5);
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(rect));
            ui.set_width(width);
            ui.spacing_mut().item_spacing.x = theme::STEP * 2.0;
            ui.add_space(theme::STEP * 2.0);
            let back = ui.add_sized(
                egui::vec2(back_width, theme::HEADER_CONTROL_HEIGHT),
                egui::Button::new(Message::RenderBack.text(lang)),
            );
            crate::targets::register_control(
                ui.ctx(),
                "ui.render.back",
                Message::RenderBack.text(lang),
                true,
                None,
                &back,
            );
            if back.clicked() {
                *action = Some(Action::Close);
            }
            theme::divider_of_height(ui, theme::HEADER_CONTROL_HEIGHT - theme::STEP * 2.0);
            ui.label(RichText::new(Message::RenderTitle.text(lang)).strong().size(16.0));
        },
    );
}

/// The width the rail takes from the right of the place, capped so the picture stays the larger part.
fn rail_width(area: egui::Rect) -> f32 {
    RAIL_WIDTH.min((area.width() * 0.45).max(0.0))
}

/// The picture's column: everything left of the rail and its gap.
fn picture_column(area: egui::Rect) -> egui::Rect {
    let body = body_rect(area);
    let right = (body.right() - rail_width(area) - GAP).max(body.left());
    egui::Rect::from_min_max(body.min, egui::pos2(right, body.bottom()))
}

/// The strip above the picture that carries the mode and the picture-view controls.
pub(crate) fn toolbar_rect(area: egui::Rect) -> egui::Rect {
    let column = picture_column(area);
    egui::Rect::from_min_max(column.min, egui::pos2(column.right(), column.top() + TOOLBAR_HEIGHT))
}

/// The picture's room in the page's own area: everything left of the rail, below the toolbar and
/// above the status row.
pub(crate) fn picture_room(area: egui::Rect) -> egui::Rect {
    let column = picture_column(area);
    egui::Rect::from_min_max(
        egui::pos2(column.left(), column.top() + TOOLBAR_HEIGHT + GAP),
        egui::pos2(column.right(), status_rect(area).top()),
    )
}

/// The room the framed picture itself takes inside the picture room, after its padding.
fn picture_fit_room(room: egui::Rect) -> egui::Rect {
    let pad = PICTURE_PADDING.min(room.width() * 0.05).min(room.height() * 0.05);
    room.shrink(pad)
}

/// The status row's own rectangle: one line under the picture, with the progress bar above it.
pub(crate) fn status_rect(area: egui::Rect) -> egui::Rect {
    let column = picture_column(area);
    egui::Rect::from_min_max(
        egui::pos2(column.left(), (column.bottom() - STATUS_STRIP_HEIGHT).max(column.top())),
        egui::pos2(column.right(), column.bottom()),
    )
}

/// The rail's own rectangle: the right column under the header, full height.
fn rail_rect(area: egui::Rect) -> egui::Rect {
    let body = body_rect(area);
    let width = rail_width(area);
    egui::Rect::from_min_max(egui::pos2((body.right() - width).max(body.left()), body.top()), body.max)
}

/// The picture, fitted to its own aspect and centred in `room`, as a rectangle.
///
/// Letterboxed, never stretched and never cropped: a plate is judged by its proportions, and an image
/// that fills the room by distortion is a picture of a cabinet that does not exist.
pub(crate) fn fitted(room: egui::Rect, width: u32, height: u32) -> egui::Rect {
    let width = width.max(1) as f32;
    let height = height.max(1) as f32;
    let room_aspect = (room.width() / room.height().max(1.0)).max(f32::EPSILON);
    let aspect = width / height;
    let size = if aspect > room_aspect {
        egui::vec2(room.width(), room.width() / aspect)
    } else {
        egui::vec2(room.height() * aspect, room.height())
    };
    egui::Rect::from_center_size(room.center(), size)
}

/// The rectangle the picture occupies in `room`: fitted by its aspect, and never larger than one
/// point per picture pixel at the display's scale.
///
/// A render shown one pixel per pixel is the picture that was drawn; enlarged past that it is a small
/// image stretched across the place, which is what the owner called a low resolution stretched over
/// a big size (U164). A picture still shrinks to fit a room smaller than itself.
fn native_window(room: egui::Rect, width: u32, height: u32, pixels_per_point: f32) -> egui::Rect {
    let rect = fitted(room, width, height);
    let scale = pixels_per_point.max(f32::EPSILON);
    let native = egui::vec2(width.max(1) as f32 / scale, height.max(1) as f32 / scale);
    let shrink = (native.x / rect.width().max(f32::EPSILON)).min(native.y / rect.height().max(f32::EPSILON)).min(1.0);
    if shrink < 1.0 { egui::Rect::from_center_size(rect.center(), rect.size() * shrink) } else { rect }
}

/// The strip above the picture: View / Camera / Region on the left, Fit / 1:1 beside them.
#[allow(clippy::too_many_arguments)]
fn picture_toolbar(
    ui: &mut Ui,
    rect: egui::Rect,
    picture: Option<Picture>,
    base: Option<egui::Rect>,
    mode: PictureMode,
    view: &mut PictureView,
    pixels_per_point: f32,
    lang: text::Lang,
) -> Option<Action> {
    let mut action = None;
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(rect));
            ui.spacing_mut().item_spacing.x = theme::STEP * 1.5;
            let has_picture = picture.is_some() && base.is_some();
            let view_mode = ui
                .add(
                    egui::Button::new(Message::RenderModeView.text(lang))
                        .selected(mode == PictureMode::View)
                        .min_size(egui::vec2(0.0, TOOLBAR_HEIGHT)),
                )
                .on_hover_text(Message::RenderModeViewHint.text(lang));
            if view_mode.clicked() {
                action = Some(Action::SetMode(PictureMode::View));
            }
            let camera_mode = ui
                .add(
                    egui::Button::new(Message::RenderModeCamera.text(lang))
                        .selected(mode == PictureMode::Camera)
                        .min_size(egui::vec2(0.0, TOOLBAR_HEIGHT)),
                )
                .on_hover_text(Message::RenderModeCameraHint.text(lang));
            if camera_mode.clicked() {
                action = Some(Action::SetMode(PictureMode::Camera));
            }
            // Y44: the region tool drags a rectangle over the picture; without a picture there is
            // nothing to drag over, so it is disabled with the same reason Fit carries.
            let region_mode = ui.add_enabled(
                has_picture,
                egui::Button::new(Message::RenderModeRegion.text(lang))
                    .selected(mode == PictureMode::Region)
                    .min_size(egui::vec2(0.0, TOOLBAR_HEIGHT)),
            );
            let region_mode = if has_picture {
                region_mode.on_hover_text(Message::RenderModeRegionHint.text(lang))
            } else {
                region_mode.on_disabled_hover_text(Message::RefusalRenderNoPicture.text(lang))
            };
            if region_mode.clicked() {
                action = Some(Action::SetMode(PictureMode::Region));
            }
            theme::divider_of_height(ui, TOOLBAR_HEIGHT - theme::STEP * 2.0);
            let fit = ui.add_enabled(
                has_picture,
                egui::Button::new(Message::RenderPreviewFit.text(lang)).min_size(egui::vec2(0.0, TOOLBAR_HEIGHT)),
            );
            let fit = if has_picture {
                fit.on_hover_text(Message::RenderPreviewFitHint.text(lang))
            } else {
                fit.on_disabled_hover_text(Message::RefusalRenderNoPicture.text(lang))
            };
            if fit.clicked() {
                view.fit();
            }
            let actual = ui.add_enabled(
                has_picture,
                egui::Button::new(Message::RenderPreviewActual.text(lang)).min_size(egui::vec2(0.0, TOOLBAR_HEIGHT)),
            );
            let actual = if has_picture {
                actual.on_hover_text(Message::RenderPreviewActualHint.text(lang))
            } else {
                actual.on_disabled_hover_text(Message::RefusalRenderNoPicture.text(lang))
            };
            if actual.clicked()
                && let (Some(base), Some(picture)) = (base, picture)
            {
                view.actual(base.width() / picture.width.max(1) as f32, pixels_per_point);
            }
        },
    );
    action
}

/// Paints the subtle backdrop of the picture room: a quiet vertical gradient of the chrome's own
/// tokens, so a light plate is judged against the panel rather than a black void.
fn paint_backdrop(ui: &Ui, room: egui::Rect) {
    if !room.is_positive() {
        return;
    }
    let painter = ui.painter().with_clip_rect(room);
    let top = theme::mix(theme::panel(ui), theme::control(ui), 35);
    let bottom = theme::mix(theme::panel(ui), theme::control(ui), 10);
    const BANDS: usize = 24;
    let band_height = room.height() / BANDS as f32;
    for band in 0..BANDS {
        let t = band as f32 / (BANDS - 1).max(1) as f32;
        let mix_percent = (t * 100.0).round() as u32;
        let colour = theme::mix(top, bottom, mix_percent);
        let y0 = room.top() + band as f32 * band_height;
        let rect = egui::Rect::from_min_max(
            egui::pos2(room.left(), y0),
            egui::pos2(room.right(), (y0 + band_height + 0.5).min(room.bottom())),
        );
        painter.rect_filled(rect, egui::CornerRadius::ZERO, colour);
    }
}

/// A small badge over the picture room.
fn paint_badge(
    ui: &Ui,
    painter: &egui::Painter,
    at: egui::Pos2,
    text: String,
    fill: egui::Color32,
    ink: egui::Color32,
) {
    let font = egui::FontId::proportional(11.0);
    let galley = painter.layout_no_wrap(text, font, ink);
    let pad = egui::vec2(theme::STEP * 2.0, theme::STEP);
    let badge = egui::Rect::from_min_size(at, galley.size() + pad * 2.0);
    painter.rect_filled(badge, egui::CornerRadius::same(theme::RADIUS), fill);
    painter.rect_stroke(
        badge,
        egui::CornerRadius::same(theme::RADIUS),
        egui::Stroke::new(1.0, theme::line(ui)),
        egui::StrokeKind::Inside,
    );
    painter.galley(badge.min + pad, galley, ink);
}

/// Paints the empty state of the picture room: the prompt and the camera/size summary rather than a
/// black rectangle before the first render.
fn paint_empty_state(
    ui: &Ui,
    painter: &egui::Painter,
    room: egui::Rect,
    settings: &Settings,
    camera_name: &str,
    lang: text::Lang,
) {
    let width = (room.width() - theme::STEP * 8.0).clamp(180.0, 420.0);
    let centre = room.center();
    let card = egui::Rect::from_center_size(
        centre,
        egui::vec2(width, (room.height() - theme::STEP * 4.0).clamp(100.0, 190.0)),
    );
    painter.rect_filled(card, egui::CornerRadius::same(theme::RADIUS), theme::floating(ui));
    painter.rect_stroke(
        card,
        egui::CornerRadius::same(theme::RADIUS),
        egui::Stroke::new(1.0, theme::line(ui)),
        egui::StrokeKind::Inside,
    );
    let pad = theme::STEP * 3.0;
    let mut y = card.top() + pad;
    let title = painter.layout_no_wrap(
        Message::RenderEmptyTitle.text(lang).to_owned(),
        egui::FontId::proportional(15.0),
        theme::text(ui),
    );
    let title_pos = egui::pos2(card.center().x - title.size().x / 2.0, y);
    painter.galley(title_pos, title.clone(), theme::text(ui));
    y += title.size().y + theme::STEP * 2.0;
    let hint_font = egui::FontId::proportional(12.0);
    let hint = painter.layout(
        Message::RenderEmptyHint.text(lang).to_owned(),
        hint_font.clone(),
        theme::text_dim(ui),
        width - pad * 2.0,
    );
    painter.galley(egui::pos2(card.left() + pad, y), hint.clone(), theme::text_dim(ui));
    y += hint.size().y + theme::STEP * 2.0;
    let camera = Message::RenderEmptyCamera.with(lang, [camera_name]);
    let camera_galley = painter.layout(camera, hint_font.clone(), theme::text_dim(ui), width - pad * 2.0);
    painter.galley(egui::pos2(card.left() + pad, y), camera_galley.clone(), theme::text_dim(ui));
    y += camera_galley.size().y + theme::STEP;
    let summary = Message::RenderEmptyPreset
        .with(lang, [settings.width.to_string(), settings.height.to_string(), settings.samples.to_string()]);
    let summary_galley = painter.layout(summary, hint_font, theme::text_dim(ui), width - pad * 2.0);
    painter.galley(egui::pos2(card.left() + pad, y), summary_galley, theme::text_dim(ui));
}

/// Paints the picture in its room, or the empty state before the first render, and returns the
/// rectangle the picture occupies.
///
/// Since Y44 the active render area is drawn over the picture: the area the next run will render is
/// outlined and the rest of the picture is dimmed, and the drawing follows the Frame card's fields
/// as they are typed or dragged.
#[allow(clippy::too_many_arguments)]
fn paint_picture(
    ui: &Ui,
    room: egui::Rect,
    base: Option<egui::Rect>,
    picture: Option<Picture>,
    draft: bool,
    view: &PictureView,
    settings: &Settings,
    region_frame: Option<FrameRect>,
    stage: &Stage,
    camera_name: &str,
    stale: bool,
    lang: text::Lang,
) -> Option<egui::Rect> {
    paint_backdrop(ui, room);
    let painter = ui.painter().with_clip_rect(room);
    let Some(picture) = picture else {
        paint_empty_state(ui, &painter, room, settings, camera_name, lang);
        if stage.is_running() {
            paint_badge(
                ui,
                &painter,
                room.min + egui::vec2(theme::STEP * 2.0, theme::STEP * 2.0),
                Message::RenderRenderingBadge.text(lang).to_owned(),
                theme::accent_fill(ui),
                theme::accent(ui),
            );
        }
        return None;
    };
    let base = base?;
    let rect = view.rendered(base, room);
    // A quiet frame around the plate: the picture is an object on a backdrop, not a hole in it.
    let frame = rect.expand(theme::STEP * 0.75);
    painter.rect_filled(frame, egui::CornerRadius::same(theme::RADIUS), theme::floating(ui));
    painter.rect_stroke(
        frame,
        egui::CornerRadius::same(theme::RADIUS),
        egui::Stroke::new(1.0, theme::line(ui)),
        egui::StrokeKind::Inside,
    );
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    painter.image(picture.texture, rect, uv, theme::picture(ui));
    if let Some(area) = settings.area_rect(region_frame) {
        paint_render_area(ui, &painter, rect, effective_frame(&picture, settings), area);
    }
    let badge_at = room.min + egui::vec2(theme::STEP * 2.0, theme::STEP * 2.0);
    if draft {
        paint_badge(
            ui,
            &painter,
            badge_at,
            Message::RenderDraftBadge.text(lang).to_owned(),
            theme::floating(ui),
            theme::warn(ui),
        );
    } else if stage.is_running() {
        paint_badge(
            ui,
            &painter,
            badge_at,
            Message::RenderRenderingBadge.text(lang).to_owned(),
            theme::accent_fill(ui),
            theme::accent(ui),
        );
    }
    if stale {
        let offset = if draft { egui::vec2(0.0, 26.0) } else { egui::vec2(0.0, 0.0) };
        paint_badge(
            ui,
            &painter,
            badge_at + offset,
            Message::RenderOutOfDate.text(lang).to_owned(),
            theme::floating(ui),
            theme::warn(ui),
        );
    }
    Some(rect)
}

/// The picture's own cover of the frame when it still describes the same frame size; a picture of
/// another frame size (the settings moved after it was drawn) is treated as the whole frame (Y44).
fn effective_frame(picture: &Picture, settings: &Settings) -> PictureFrame {
    let frame = picture.frame;
    let width = settings.width.max(1);
    let height = settings.height.max(1);
    if frame.width > 0 && frame.height > 0 && frame.frame_width == width && frame.frame_height == height {
        frame
    } else {
        PictureFrame::full(width, height)
    }
}

/// Maps a frame-pixel rectangle to screen points inside the shown picture, clipped to what the
/// picture covers; `None` when the rectangle lies outside the picture (Y44).
fn frame_to_screen(picture_rect: egui::Rect, coverage: PictureFrame, rect: FrameRect) -> Option<egui::Rect> {
    let coverage_width = coverage.width.max(1);
    let coverage_height = coverage.height.max(1);
    let coverage_right = coverage.x.checked_add(coverage_width)?;
    let coverage_bottom = coverage.y.checked_add(coverage_height)?;
    let right = rect.x.checked_add(rect.width)?;
    let bottom = rect.y.checked_add(rect.height)?;
    let left = rect.x.max(coverage.x);
    let top = rect.y.max(coverage.y);
    let right = right.min(coverage_right);
    let bottom = bottom.min(coverage_bottom);
    if right <= left || bottom <= top {
        return None;
    }
    let x_of = |column: u32| {
        let fraction = (column.saturating_sub(coverage.x)) as f32 / coverage_width as f32;
        picture_rect.left() + fraction * picture_rect.width()
    };
    let y_of = |row: u32| {
        let fraction = (row.saturating_sub(coverage.y)) as f32 / coverage_height as f32;
        picture_rect.top() + fraction * picture_rect.height()
    };
    Some(egui::Rect::from_min_max(egui::pos2(x_of(left), y_of(top)), egui::pos2(x_of(right), y_of(bottom))))
}

/// The frame-pixel rectangle a drag between `from` and `to` selects on the shown picture (Y44).
///
/// The drag is clamped to the picture and the frame and keeps at least `min_side` pixels on each
/// side, so a small drag still produces a rectangle the tracer accepts. `None` when the picture
/// has no size.
fn drag_frame_rect(
    picture_rect: egui::Rect,
    coverage: PictureFrame,
    from: egui::Pos2,
    to: egui::Pos2,
    frame_width: u32,
    frame_height: u32,
    min_side: u32,
) -> Option<FrameRect> {
    if !picture_rect.is_positive() || frame_width == 0 || frame_height == 0 {
        return None;
    }
    let width = picture_rect.width();
    let height = picture_rect.height();
    let coverage_width = coverage.width.max(1) as f32;
    let coverage_height = coverage.height.max(1) as f32;
    let frame_point = |point: egui::Pos2| -> (f32, f32) {
        let u = ((point.x - picture_rect.left()) / width.max(f32::EPSILON)).clamp(0.0, 1.0);
        let v = ((point.y - picture_rect.top()) / height.max(f32::EPSILON)).clamp(0.0, 1.0);
        (coverage.x as f32 + u * coverage_width, coverage.y as f32 + v * coverage_height)
    };
    let (ax, ay) = frame_point(from);
    let (bx, by) = frame_point(to);
    let max_x = frame_width as f32;
    let max_y = frame_height as f32;
    let mut left = ax.min(bx).floor().clamp(0.0, max_x) as u32;
    let mut right = ax.max(bx).ceil().clamp(0.0, max_x) as u32;
    let mut top = ay.min(by).floor().clamp(0.0, max_y) as u32;
    let mut bottom = ay.max(by).ceil().clamp(0.0, max_y) as u32;
    let min_width = min_side.max(1).min(frame_width);
    let min_height = min_side.max(1).min(frame_height);
    right = right.max(left.saturating_add(min_width)).min(frame_width);
    left = left.min(right.saturating_sub(min_width));
    bottom = bottom.max(top.saturating_add(min_height)).min(frame_height);
    top = top.min(bottom.saturating_sub(min_height));
    Some(FrameRect { x: left, y: top, width: right.saturating_sub(left), height: bottom.saturating_sub(top) })
}

/// Paints the frame's chosen area over the picture: everything outside it is dimmed and the area's
/// edge takes the guide ink over a dark casing, so it reads over a bright or a dark picture (Y44).
fn paint_render_area(
    ui: &Ui,
    painter: &egui::Painter,
    picture_rect: egui::Rect,
    coverage: PictureFrame,
    area: FrameRect,
) {
    let Some(area) = frame_to_screen(picture_rect, coverage, area) else {
        return;
    };
    let area = area.intersect(picture_rect);
    if !area.is_positive() {
        return;
    }
    let dim = theme::at_opacity(theme::scrim(), 55);
    let outside = [
        egui::Rect::from_min_max(picture_rect.min, egui::pos2(picture_rect.right(), area.top())),
        egui::Rect::from_min_max(egui::pos2(picture_rect.left(), area.bottom()), picture_rect.max),
        egui::Rect::from_min_max(egui::pos2(picture_rect.left(), area.top()), egui::pos2(area.left(), area.bottom())),
        egui::Rect::from_min_max(egui::pos2(area.right(), area.top()), egui::pos2(picture_rect.right(), area.bottom())),
    ];
    for part in outside {
        if part.width() > 0.0 && part.height() > 0.0 {
            painter.rect_filled(part, egui::CornerRadius::ZERO, dim);
        }
    }
    let casing = egui::Stroke::new(theme::HELPER_STROKE + 2.0, theme::scrim());
    let edge = egui::Stroke::new(theme::HELPER_STROKE, theme::helper(ui));
    painter.rect_stroke(area, egui::CornerRadius::ZERO, casing, egui::StrokeKind::Inside);
    painter.rect_stroke(area, egui::CornerRadius::ZERO, edge, egui::StrokeKind::Inside);
}

/// One picture gesture's inputs besides the pointer: the settings it edits and the picture whose
/// frame the pointer maps into (Y44).
struct PictureInput<'a> {
    settings: &'a mut Settings,
    bounds: Bounds,
    view: &'a mut PictureView,
    picture: Picture,
}

/// The mouse gestures over the picture: a picture viewer in View mode, the render's camera in
/// Camera mode, and a render-area rectangle drag in Region mode (Y44).
///
/// View mode pans the frozen picture with any drag and zooms around the wheel's pointer; it never
/// asks the shell for a camera move and never starts a render (U167). Camera mode keeps the
/// viewport's conventions — primary drag orbits, right or Shift drag pans, the wheel zooms — and
/// returns one move per frame; the release is its own answer so the shell redraws after the hand
/// settles. In Camera mode the shell shows a draft preview while the hand moves and replaces it
/// with the full render on release. Region mode's primary drag writes the crop rectangle into the
/// same settings the Frame card fields edit; right-drag pans and the wheel zooms the picture.
fn picture_navigation(
    ui: &mut Ui,
    rect: egui::Rect,
    room: egui::Rect,
    base: egui::Rect,
    mode: PictureMode,
    interact_id: egui::Id,
    input: PictureInput<'_>,
) -> Option<Action> {
    let PictureInput { settings, bounds, view, picture } = input;
    // A zoomed picture is larger than its room; its hit area is clipped to the room so it can never
    // steal a drag or a wheel from the toolbar above or the rail beside it.
    let hit = rect.intersect(room);
    if !hit.is_positive() {
        return None;
    }
    let response = ui.interact(hit, interact_id, egui::Sense::click_and_drag());
    // No hover tooltip here: a tooltip over the picture covered the status row and the progress bar,
    // which is the one line the person watches while a render runs. The mode buttons carry the
    // gesture hints and the idle status row names the gesture in force (U167).
    if response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    let delta = response.drag_delta();
    match mode {
        PictureMode::View => {
            if response.dragged_by(egui::PointerButton::Primary)
                || response.dragged_by(egui::PointerButton::Middle)
                || response.dragged_by(egui::PointerButton::Secondary)
            {
                view.pan_by(delta, base, room);
            }
            let scroll = ui.input(|input| input.smooth_scroll_delta.y);
            if response.hovered()
                && scroll != 0.0
                && let Some(pointer) = response.hover_pos()
            {
                view.zoom_at(pointer, (scroll * VIEW_ZOOM_PER_SCROLL_POINT).exp(), base, room);
            }
            None
        }
        PictureMode::Camera => {
            let shift = ui.input(|input| input.modifiers.shift);
            let pan = CameraMove::Pan { dx: delta.x, dy: delta.y, height: room.height().max(1.0) };
            if response.dragged_by(egui::PointerButton::Primary) {
                return Some(Action::Camera(if shift { pan } else { CameraMove::Orbit { dx: delta.x, dy: delta.y } }));
            }
            if response.dragged_by(egui::PointerButton::Middle) || response.dragged_by(egui::PointerButton::Secondary) {
                return Some(Action::Camera(pan));
            }
            if response.drag_stopped() {
                return Some(Action::Camera(CameraMove::Settled));
            }
            let scroll = ui.input(|input| input.smooth_scroll_delta.y);
            if response.hovered() && scroll != 0.0 {
                return Some(Action::Camera(CameraMove::Zoom { points: scroll }));
            }
            None
        }
        PictureMode::Region => {
            if response.hovered() || response.dragged_by(egui::PointerButton::Primary) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
            let coverage = effective_frame(&picture, settings);
            if response.drag_started_by(egui::PointerButton::Primary) {
                let anchor = ui.input(|input| input.pointer.press_origin()).or_else(|| response.interact_pointer_pos());
                if let Some(anchor) = anchor {
                    view.drag = Some(RegionDrag { anchor, baseline: RegionBaseline::of(settings), cancelled: false });
                }
            }
            if response.dragged_by(egui::PointerButton::Primary)
                && let Some(drag) = view.drag
                && !drag.cancelled
                && let Some(pointer) =
                    response.interact_pointer_pos().or_else(|| ui.input(|input| input.pointer.latest_pos()))
                && let Some(rect) = drag_frame_rect(
                    rect,
                    coverage,
                    drag.anchor,
                    pointer,
                    settings.width,
                    settings.height,
                    bounds.min_side,
                )
            {
                settings.set_crop_rect(rect);
            }
            // Egui aborts a drag when Escape is pressed, but the pointer may still be down: that
            // is our cancel, so keep the drag state until the button is actually released (Y44).
            if !ui.input(|input| input.pointer.primary_down()) {
                view.drag = None;
            }
            if response.dragged_by(egui::PointerButton::Middle) || response.dragged_by(egui::PointerButton::Secondary) {
                view.pan_by(delta, base, room);
            }
            let scroll = ui.input(|input| input.smooth_scroll_delta.y);
            if response.hovered()
                && scroll != 0.0
                && let Some(pointer) = response.hover_pos()
            {
                view.zoom_at(pointer, (scroll * VIEW_ZOOM_PER_SCROLL_POINT).exp(), base, room);
            }
            None
        }
    }
}

/// The largest the pane's floating control bar grows, in points.
pub(crate) const PANE_BAR_MAX_WIDTH: f32 = 680.0;

/// The largest the compact view switcher above the control bar grows, in points.
pub(crate) const PANE_SWITCHER_MAX_WIDTH: f32 = 280.0;

/// The height of the compact view switcher band above the control bar (U233).
pub(crate) const PANE_SWITCHER_HEIGHT: f32 = 32.0;

/// Below this bar width the controls stack onto two centred rows (Y49).
const PANE_BAR_COMPACT_WIDTH: f32 = 480.0;

/// The heights of the one-row and two-row control bars, in points.
const PANE_BAR_HEIGHT: f32 = 42.0;
const PANE_COMPACT_BAR_HEIGHT: f32 = 78.0;

/// The live render pane's three rectangles: the room the picture is fitted into, the compact view
/// switcher and the floating control bar, each centred under the one above it (Y49, U233).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneLayout {
    /// The picture, empty state and badges live here; the picture is centred and letterboxed in it.
    pub room: egui::Rect,
    /// The compact view switcher band clear above the control bar and below the room (U233).
    pub switcher: egui::Rect,
    /// The compact control bar, centred horizontally in the leaf and clear of the room.
    pub bar: egui::Rect,
}

/// Lays out a live render pane in its leaf rectangle.
///
/// The bar is capped at [`PANE_BAR_MAX_WIDTH`] and centred in the leaf so side panels that cover the
/// leaf's edges never cover the controls; it stacks into two rows under [`PANE_BAR_COMPACT_WIDTH`].
/// The compact view switcher sits in a fixed band above the bar, and the picture room takes the rest
/// above them both, so no floating control ever sits on the image (U233).
pub fn pane_layout(area: egui::Rect) -> PaneLayout {
    let pad = theme::STEP * 2.0;
    let inner = area.shrink(pad);
    if !inner.is_positive() {
        return PaneLayout { room: area, switcher: area, bar: area };
    }
    let width = inner.width().min(PANE_BAR_MAX_WIDTH);
    let compact = width < PANE_BAR_COMPACT_WIDTH;
    let wanted = if compact { PANE_COMPACT_BAR_HEIGHT } else { PANE_BAR_HEIGHT };
    let available = inner.height();
    let height = wanted.min(available * 0.45);
    let switcher_height = PANE_SWITCHER_HEIGHT.min(available * 0.2);
    let gap = theme::STEP;
    let bar = egui::Rect::from_center_size(
        egui::pos2(area.center().x, inner.bottom() - height * 0.5),
        egui::vec2(width, height),
    );
    let switcher = egui::Rect::from_center_size(
        egui::pos2(area.center().x, bar.top() - gap - switcher_height * 0.5),
        egui::vec2(inner.width().min(PANE_SWITCHER_MAX_WIDTH), switcher_height),
    );
    let room_bottom = (switcher.top() - gap).max(inner.top());
    let room = egui::Rect::from_min_max(inner.min, egui::pos2(inner.right(), room_bottom));
    PaneLayout { room, switcher, bar }
}

/// The live render pane a viewport leaf can become: the render image fitted and letterboxed in the
/// leaf, with only the preview-essential controls in a compact floating bar centred below it (Y49).
///
/// It draws no host of its own and is clipped to `rect`; the Document calls it over the leaf's
/// region while `Document::viewport` skips that leaf's scene pass. The pane keeps camera-drag
/// interaction, draft preview and first-run behavior; the gear opens the full Render place with the
/// complete settings, while the bar holds only camera, preset, samples, back, settings and Render/Stop.
pub fn pane_show(ui: &mut Ui, rect: egui::Rect, id: egui::Id, active: bool, page: Page<'_>) -> Option<Action> {
    let lang = crate::language(ui.ctx());
    let mut action = None;
    let Page {
        scene: _,
        cameras,
        lights: _,
        regions: _,
        camera_settings: _,
        region_frame,
        camera_selected,
        camera_size,
        camera_free: _,
        environment,
        trace,
        settings,
        bounds,
        stage,
        picture,
        has_image,
        denoise_available,
        saved: _,
        mode,
        view,
        draft,
    } = page;
    settings.sync_environment(environment);
    settings.clamp(bounds);
    if !rect.is_positive() {
        return None;
    }
    let area = rect;
    let layout = pane_layout(area);
    let room = layout.room;
    let bar = layout.bar;
    let painter = ui.painter().with_clip_rect(area);
    let panel_fill = theme::panel(ui);
    painter.rect_filled(area, egui::CornerRadius::ZERO, panel_fill);
    paint_backdrop(ui, room);
    let fit_room = picture_fit_room(room);
    if !stage.is_running() {
        fit_draft_to_room(settings, fit_room, ui.ctx().pixels_per_point(), bounds, camera_size);
    }
    let camera_name = cameras
        .iter()
        .find(|option| option.choice == camera_selected)
        .map_or_else(|| Message::RenderViewCameraName.text(lang).to_owned(), |option| option.name.clone());
    let base = picture.map(|picture| {
        let base = fitted(fit_room, picture.width, picture.height);
        if draft {
            base
        } else {
            let room_scale = ui.ctx().pixels_per_point().max(f32::EPSILON);
            let native = egui::vec2(picture.width as f32 / room_scale, picture.height as f32 / room_scale);
            let shrink =
                (native.x / base.width().max(f32::EPSILON)).min(native.y / base.height().max(f32::EPSILON)).min(1.0);
            if shrink < 1.0 { egui::Rect::from_center_size(base.center(), base.size() * shrink) } else { base }
        }
    });
    let picture_painter = ui.painter().with_clip_rect(room);
    let mut picture_rect = None;
    if let Some(picture) = picture
        && let Some(base) = base
    {
        let rendered = view.rendered(base, room);
        let frame = rendered.expand(theme::STEP * 0.75);
        picture_painter.rect_filled(frame, egui::CornerRadius::same(theme::RADIUS), theme::floating(ui));
        picture_painter.rect_stroke(
            frame,
            egui::CornerRadius::same(theme::RADIUS),
            egui::Stroke::new(1.0, theme::line(ui)),
            egui::StrokeKind::Inside,
        );
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        picture_painter.image(picture.texture, rendered, uv, theme::picture(ui));
        if let Some(area) = settings.area_rect(region_frame) {
            paint_render_area(ui, &picture_painter, rendered, effective_frame(&picture, settings), area);
        }
        picture_rect = Some(rendered);
    } else {
        paint_empty_state(ui, &picture_painter, room, settings, &camera_name, lang);
    }
    // Badges: Draft preview / Rendering / Settled, top-left of the picture room.
    let badge_at = egui::pos2(room.left() + theme::STEP, room.top() + theme::STEP);
    let stale = !stage.is_running()
        && ((has_image && settings.denoise && !denoise_available)
            || stage.run().is_some_and(|run| !run.is_current(settings, trace, environment)));
    if draft {
        paint_badge(
            ui,
            &painter,
            badge_at,
            Message::RenderDraftBadge.text(lang).to_owned(),
            theme::floating(ui),
            theme::warn(ui),
        );
    } else if stage.is_running() {
        paint_badge(
            ui,
            &painter,
            badge_at,
            Message::RenderRenderingBadge.text(lang).to_owned(),
            theme::accent_fill(ui),
            theme::accent(ui),
        );
    }
    if stale {
        // Y64, Y66: a finished pane picture is tied to the frozen scene and camera snapshot;
        // changing the document marks it Out of date instead of presenting it as current, even
        // while it is the interactive or progressive preview picture.
        let offset = if draft { egui::vec2(0.0, 26.0) } else { egui::vec2(0.0, 0.0) };
        paint_badge(
            ui,
            &painter,
            badge_at + offset,
            Message::RenderOutOfDate.text(lang).to_owned(),
            theme::floating(ui),
            theme::warn(ui),
        );
    }
    // Picture navigation when this leaf is the active view.
    if active
        && let (Some(rendered), Some(picture)) = (picture_rect, picture)
        && let Some(next) = picture_navigation(
            ui,
            rendered,
            room,
            base.unwrap_or(rendered),
            mode,
            id.with("picture"),
            PictureInput { settings, bounds, view, picture },
        )
    {
        action = Some(next);
    }
    // The compact floating control bar, centred clear of side panels and the picture.
    painter.rect_filled(bar, egui::CornerRadius::same(theme::RADIUS), theme::floating(ui));
    painter.rect_stroke(
        bar,
        egui::CornerRadius::same(theme::RADIUS),
        egui::Stroke::new(1.0, theme::line(ui)),
        egui::StrokeKind::Inside,
    );
    if let Stage::Running(run) = stage {
        let track = egui::Rect::from_min_max(
            egui::pos2(bar.left() + theme::STEP, bar.bottom() - theme::STEP * 0.5),
            egui::pos2(bar.right() - theme::STEP, bar.bottom() - 1.0),
        );
        painter.rect_filled(track, egui::CornerRadius::ZERO, theme::line(ui));
        let fraction = run.fraction().clamp(0.0, 1.0);
        let filled =
            egui::Rect::from_min_max(track.min, egui::pos2(track.left() + track.width() * fraction, track.bottom()));
        painter.rect_filled(filled, egui::CornerRadius::ZERO, theme::accent(ui));
    }
    let inner_pad = egui::vec2(theme::STEP, theme::STEP * 0.5);
    let controls = bar.shrink2(inner_pad);
    let compact = bar.width() < PANE_BAR_COMPACT_WIDTH;
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(controls).layout(egui::Layout::top_down(egui::Align::Center)),
        |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(bar));
            ui.set_width(controls.width().max(0.0));
            ui.spacing_mut().item_spacing = egui::vec2(theme::STEP, theme::STEP * 0.5);
            if compact {
                let row = (controls.width().max(0.0), (controls.height() * 0.5).max(20.0));
                ui.allocate_ui_with_layout(
                    egui::vec2(row.0, row.1),
                    egui::Layout::left_to_right(egui::Align::Center).with_main_align(egui::Align::Center),
                    |ui| {
                        pane_back_control(ui, lang, &mut action);
                        pane_settings_control(ui, true, lang, &mut action);
                        pane_render_control(ui, stage, lang, &mut action);
                    },
                );
                ui.allocate_ui_with_layout(
                    egui::vec2(row.0, row.1),
                    egui::Layout::left_to_right(egui::Align::Center).with_main_align(egui::Align::Center),
                    |ui| {
                        pane_camera_control(ui, id, cameras, camera_selected, &camera_name, &mut action);
                        pane_preset_control(ui, id, settings, camera_size, lang, &mut action);
                        pane_quality_control(ui, id, settings, lang);
                    },
                );
            } else {
                ui.allocate_ui_with_layout(
                    egui::vec2(controls.width().max(0.0), controls.height().max(20.0)),
                    egui::Layout::left_to_right(egui::Align::Center).with_main_align(egui::Align::Center),
                    |ui| {
                        pane_camera_control(ui, id, cameras, camera_selected, &camera_name, &mut action);
                        pane_preset_control(ui, id, settings, camera_size, lang, &mut action);
                        pane_quality_control(ui, id, settings, lang);
                        pane_back_control(ui, lang, &mut action);
                        pane_settings_control(ui, false, lang, &mut action);
                        pane_render_control(ui, stage, lang, &mut action);
                    },
                );
            }
        },
    );
    if stage.is_running() {
        // Y64: pane progress refreshes at 10 Hz; new snapshots notify the shell.
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }
    action
}

fn pane_camera_control(
    ui: &mut Ui,
    id: egui::Id,
    cameras: &[CameraOption],
    selected: CameraChoice,
    camera_name: &str,
    action: &mut Option<Action>,
) {
    let camera_text = short_label(camera_name, 12);
    egui::ComboBox::from_id_salt(("render.pane.camera", id))
        .width(86.0)
        .selected_text(RichText::new(camera_text).color(theme::text(ui)))
        .show_ui(ui, |ui| {
            for option in cameras {
                let row = ui
                    .add(
                        egui::Button::new(RichText::new(option.name.clone()).color(theme::text(ui)))
                            .selected(option.choice == selected)
                            .min_size(egui::vec2(ui.available_width().max(0.0), 24.0)),
                    )
                    .on_hover_text(option.name.clone());
                if row.clicked() {
                    *action = Some(Action::ChooseCamera(option.choice));
                    ui.close();
                }
            }
        });
}

fn pane_preset_control(
    ui: &mut Ui,
    id: egui::Id,
    settings: &mut Settings,
    camera_size: Option<model::CameraSize>,
    lang: text::Lang,
    action: &mut Option<Action>,
) {
    let _ = action;
    let preset_text = Preset::matching_with(settings, camera_size)
        .map(|preset| preset.label().text(lang).to_owned())
        .unwrap_or_else(|| Message::RenderPresetCustom.text(lang).to_owned());
    egui::ComboBox::from_id_salt(("render.pane.preset", id))
        .width(78.0)
        .selected_text(RichText::new(short_label(&preset_text, 10)).color(theme::text(ui)))
        .show_ui(ui, |ui| {
            for preset in Preset::ALL {
                let row = ui
                    .add(
                        egui::Button::new(RichText::new(preset.label().text(lang)).color(theme::text(ui)))
                            .selected(Preset::matching_with(settings, camera_size) == Some(preset))
                            .min_size(egui::vec2(ui.available_width().max(0.0), 24.0)),
                    )
                    .on_hover_text(preset.headline(lang));
                if row.clicked() {
                    settings.apply_for_camera(preset, camera_size);
                    ui.close();
                }
            }
        });
}

/// The live pane's one compact Quality preset selector (Y60), replacing the old Samples scrub.
/// `Custom` appears when the shared Settings carry values outside Draft/Good/Final; the exact
/// numbers remain in the full Render place's Advanced group.
fn pane_quality_control(ui: &mut Ui, id: egui::Id, settings: &mut Settings, lang: text::Lang) {
    ui.label(RichText::new(Message::RenderPaneQuality.text(lang)).small().color(theme::text_dim(ui)));
    let matching = QualityPreset::matching(settings);
    let selected_text = matching
        .map(|preset| preset.label().text(lang).to_owned())
        .unwrap_or_else(|| Message::RenderQualityCustom.text(lang).to_owned());
    egui::ComboBox::from_id_salt(("render.pane.quality", id))
        .width(78.0)
        .selected_text(RichText::new(selected_text).color(theme::text(ui)))
        .show_ui(ui, |ui| {
            for preset in QualityPreset::ALL {
                let row = ui
                    .add(
                        egui::Button::new(RichText::new(preset.label().text(lang)).color(theme::text(ui)))
                            .selected(matching == Some(preset))
                            .min_size(egui::vec2(ui.available_width().max(0.0), 24.0)),
                    )
                    .on_hover_text(preset.hint().text(lang));
                if row.clicked() {
                    settings.apply_quality(preset);
                    ui.close();
                }
            }
        });
}

fn pane_back_control(ui: &mut Ui, lang: text::Lang, action: &mut Option<Action>) {
    let label = Message::RenderPaneBack.text(lang);
    if ui.add_sized(egui::vec2(78.0, 24.0), egui::Button::new(label)).on_hover_text(label).clicked() {
        *action = Some(Action::LeavePane);
    }
}

fn pane_settings_control(ui: &mut Ui, compact: bool, lang: text::Lang, action: &mut Option<Action>) {
    let label = Message::RenderPaneSettings.text(lang);
    let clicked = if compact {
        crate::icons::icon_button_sized(ui, crate::icons::actions::SETTINGS, 24.0, 16.0, label, true, false).clicked()
    } else if let Some(image) = crate::icons::icon_image(ui, crate::icons::actions::SETTINGS, 16.0) {
        ui.add(egui::Button::image_and_text(image, RichText::new(label).color(theme::text(ui))))
            .on_hover_text(label)
            .clicked()
    } else {
        ui.button(label).clicked()
    };
    if clicked {
        *action = Some(Action::OpenSettings);
    }
}

fn pane_render_control(ui: &mut Ui, stage: &Stage, lang: text::Lang, action: &mut Option<Action>) {
    let running = stage.is_running();
    let label = if running { Message::RenderPaneStop } else { Message::RenderPaneRenderAction };
    let ink = if running { theme::danger(ui) } else { theme::text(ui) };
    let fill = if running { theme::panel(ui) } else { theme::accent_fill(ui) };
    let stroke = if running { theme::danger(ui) } else { theme::accent(ui) };
    let button = egui::Button::new(RichText::new(label.text(lang)).strong().color(ink))
        .fill(fill)
        .stroke(egui::Stroke::new(1.0, stroke));
    if ui.add_sized(egui::vec2(64.0, 24.0), button).clicked() {
        *action = Some(if running { Action::Cancel } else { Action::Render });
    }
}

/// The row under the picture: the bar while a run is in flight, or the draft's own note, and the
/// numbers the run is.
///
/// One line, dim, in the place's own reading order: the resolution, the samples it took and owes, the
/// time it took and the time it needs. Where the picture goes is not part of it any more: the file is
/// the save's own row in the rail (Y12). Cancel lives once, in the rail's fixed primary row, so a
/// running render has one stop and not two.
struct StatusRow<'a> {
    stage: &'a Stage,
    mode: PictureMode,
    draft: bool,
    stale: bool,
    lang: text::Lang,
}

fn status_row(ui: &mut Ui, rect: egui::Rect, row: StatusRow<'_>) {
    let StatusRow { stage, mode, draft, stale, lang } = row;
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(ui.clip_rect().intersect(rect));
        ui.spacing_mut().item_spacing.y = theme::STEP;
        if let Stage::Running(run) = stage {
            ui.add_sized(
                egui::vec2(rect.width(), BAR_HEIGHT),
                egui::ProgressBar::new(run.fraction()).corner_radius(theme::RADIUS),
            );
        } else {
            ui.add_space(BAR_HEIGHT);
        }
        let (text, colour) = if draft {
            (Message::RenderDraftNote.text(lang).to_owned(), theme::warn(ui))
        } else {
            match stage {
                Stage::Idle => {
                    let hint = match mode {
                        PictureMode::View => Message::RenderViewHint,
                        PictureMode::Camera => Message::RenderCameraHint,
                        PictureMode::Region => Message::RenderRegionHint,
                    };
                    (hint.text(lang).to_owned(), theme::text_dim(ui))
                }
                Stage::Running(run) | Stage::Cancelled(run) | Stage::Done(run) => {
                    (readings(run, lang), theme::text_dim(ui))
                }
                Stage::Failed(reason) => (Message::RenderFailed.with(lang, [reason.clone()]), theme::danger(ui)),
            }
        };
        ui.add(egui::Label::new(RichText::new(text.clone()).color(colour)).truncate()).on_hover_text(text);
        // A pre-render change marks the held picture out of date; the one Cancel lives in the
        // fixed action row (Y60).
        if stale {
            let note = Message::RenderPictureOlder.text(lang).to_owned();
            ui.add(egui::Label::new(RichText::new(note.clone()).color(theme::warn(ui))).truncate()).on_hover_text(note);
        }
    });
}

/// One run's readings, joined in a sentence a person reads once: size, samples, time.
fn readings(run: &Run, lang: text::Lang) -> String {
    let mut parts = vec![format!("{} × {}", run.width, run.height)];
    parts.push(Message::RenderSamplesDone.with(lang, [run.done.to_string(), run.total.to_string()]));
    parts.push(Message::RenderElapsed.with(lang, [clock(run.elapsed)]));
    if let Some(left) = run.estimate {
        parts.push(Message::RenderEstimate.with(lang, [clock(left)]));
    }
    parts.join(SEPARATOR)
}

/// A duration as a clock a person reads while waiting: `m:ss`, and `h:mm:ss` when it runs that long.
fn clock(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, (seconds % 3600) / 60, seconds % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

/// The rail's own page: what it draws and what it asks the shell to do.
///
/// One value rather than eight parameters: the rail reads the page and writes the one action it
/// returns, which is the page's whole contract with the shell (ADR 0080).
struct Rail<'a> {
    cameras: &'a [CameraOption],
    lights: &'a [LightOption],
    camera_settings: Option<CameraSettings<'a>>,
    camera_selected: CameraChoice,
    camera_size: Option<model::CameraSize>,
    camera_free: bool,
    settings: &'a mut Settings,
    bounds: Bounds,
    stage: &'a Stage,
    has_image: bool,
    has_picture: bool,
    denoise_available: bool,
    saved: Option<&'a Saved>,
    action: &'a mut Option<Action>,
    lang: text::Lang,
}

/// One collapsible section of the rail: a strong small-caps caption, a quiet hairline and the rows
/// grouped by intent, separated by spacing rather than nested boxes (U219).
fn section(ui: &mut Ui, id: &str, title: &str, default_open: bool, add: impl FnOnce(&mut Ui)) {
    let state_id = ui.make_persistent_id(("render.section", id));
    let mut open = ui.memory(|memory| memory.data.get_temp::<bool>(state_id)).unwrap_or(default_open);
    let width = ui.available_width().max(0.0);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 22.0), egui::Sense::click());
    crate::targets::register(
        ui.ctx(),
        crate::targets::Target::new(format!("ui.render.section.{id}"), title, crate::targets::TargetKind::Section)
            .value(if open { "open" } else { "closed" })
            .rect(rect.is_positive().then_some(rect)),
    );
    if ui.is_rect_visible(rect) {
        let painter = ui.painter().with_clip_rect(rect);
        let ink = if response.hovered() { theme::text(ui) } else { theme::text_dim(ui) };
        // A drawn chevron rather than a font glyph: the bundled font has no triangle glyph, and a
        // toggle that draws a missing-glyph box is worse than no toggle (U219).
        let cx = rect.left() + theme::STEP * 2.0;
        let cy = rect.center().y;
        let half = 3.5;
        let chevron: [egui::Pos2; 3] = if open {
            [egui::pos2(cx - half, cy - 1.5), egui::pos2(cx, cy + 2.0), egui::pos2(cx + half, cy - 1.5)]
        } else {
            [egui::pos2(cx - 1.5, cy - half), egui::pos2(cx + 2.0, cy), egui::pos2(cx - 1.5, cy + half)]
        };
        painter.add(egui::Shape::line(chevron.to_vec(), egui::Stroke::new(1.4, ink)));
        painter.text(
            egui::pos2(rect.left() + theme::STEP * 4.5, rect.center().y),
            egui::Align2::LEFT_CENTER,
            title,
            egui::FontId::proportional(11.5),
            ink,
        );
        let line = egui::Rect::from_min_max(
            egui::pos2(rect.left(), rect.bottom() - 0.5),
            egui::pos2(rect.right(), rect.bottom()),
        );
        painter.rect_filled(line, egui::CornerRadius::ZERO, theme::line(ui));
    }
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        open = !open;
        ui.memory_mut(|memory| memory.data.insert_temp(state_id, open));
    }
    if open {
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(egui::Rect::from_min_size(ui.cursor().min, egui::vec2(width, 0.0)))
                .layout(egui::Layout::top_down(egui::Align::Min)),
            |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = theme::STEP * 1.5;
                add(ui);
            },
        );
    }
    ui.add_space(theme::STEP * 1.5);
}

/// A user string cut to a character count with an ellipsis, so a long camera name never widens the
/// selector or the rail; the whole name stays in the hover hint (U167).
fn short_label(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(limit.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// The rail beside the picture: the Setup/Adjust tabs at the top, the active tab's cards in one
/// scrolling body, and the fixed action row (Save and Render/Cancel) at the bottom (Y60).
fn rail_content(ui: &mut Ui, rail: &mut Rail<'_>) {
    let lang = rail.lang;
    let rail_width = ui.available_width().max(0.0);
    render_tabs(ui, rail.settings, rail.has_image, lang);
    ui.add_space(theme::STEP);
    let remaining = (ui.available_height() - RUN_ROW_HEIGHT).max(0.0);
    let tab = rail.settings.tab;
    egui::ScrollArea::vertical()
        .id_salt(("render.rail", tab as u8))
        .max_height(remaining)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_width(rail_width);
            ui.spacing_mut().item_spacing.y = theme::STEP;
            match tab {
                RenderTab::Setup => setup_body(ui, rail),
                RenderTab::Adjust => adjust_body(ui, rail),
            }
        });
    ui.set_width(rail_width);
    ui.add_space(theme::STEP);
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(egui::Rect::from_min_size(ui.cursor().min, egui::vec2(rail_width, RUN_ROW_HEIGHT)))
            .layout(egui::Layout::top_down(egui::Align::Min)),
        |ui| {
            ui.set_max_width(rail_width);
            run_row(ui, rail.settings, rail.bounds, rail.stage, rail.has_image, rail.action, lang);
        },
    );
}

/// The two tabs at the top of the rail (Y60): Setup always, Adjust only when a finished picture
/// exists; the disabled reason is the localized `Render first` tooltip and note.
fn render_tabs(ui: &mut Ui, settings: &mut Settings, has_image: bool, lang: text::Lang) {
    let width = ui.available_width().max(0.0);
    let gap = theme::STEP;
    let cell = ((width - gap) / 2.0).max(48.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for tab in RenderTab::ALL {
            let selected = settings.tab == tab;
            let button = egui::Button::new(RichText::new(tab.label().text(lang)).color(theme::text(ui)))
                .selected(selected)
                .min_size(egui::vec2(cell, 26.0));
            let response = ui.add_enabled(tab != RenderTab::Adjust || has_image, button);
            let response = if tab == RenderTab::Adjust && !has_image {
                response.on_disabled_hover_text(Message::RenderAdjustDisabledHint.text(lang))
            } else {
                response
            };
            crate::targets::register(
                ui.ctx(),
                crate::targets::Target::new(
                    format!(
                        "ui.render.tab.{}",
                        match tab {
                            RenderTab::Setup => "setup",
                            RenderTab::Adjust => "adjust",
                        }
                    ),
                    tab.label().text(lang),
                    crate::targets::TargetKind::Tab,
                )
                .value(if selected { "active" } else { "inactive" })
                .enabled(tab != RenderTab::Adjust || has_image)
                .maybe_tooltip(
                    (tab == RenderTab::Adjust && !has_image)
                        .then(|| Message::RenderAdjustDisabledHint.text(lang).to_owned()),
                )
                .rect(response.rect.is_positive().then_some(response.rect)),
            );
            if response.clicked() && (tab != RenderTab::Adjust || has_image) {
                settings.tab = tab;
            }
        }
    });
    if !has_image {
        ui.label(RichText::new(Message::RenderAdjustDisabled.text(lang)).small().color(theme::text_dim(ui)));
    }
}

/// The Setup tab body: Shot, Light, Quality and Materials in that order.
fn setup_body(ui: &mut Ui, rail: &mut Rail<'_>) {
    let lang = rail.lang;
    section(ui, "shot", Message::RenderCardShot.text(lang), true, |ui| shot_card(ui, rail));
    section(ui, "light", Message::RenderCardLight.text(lang), true, |ui| {
        light_card(ui, rail.settings, lang);
        ui.add_space(theme::STEP * 2.0);
        ui.separator();
        ui.add_space(theme::STEP);
        let action = &mut *rail.action;
        environment_card(ui, rail.settings, action, lang);
        ui.add_space(theme::STEP * 2.0);
        ui.separator();
        ui.add_space(theme::STEP);
        let action = &mut *rail.action;
        scene_lights_card(ui, rail.settings, rail.lights, action, lang);
        ui.add_space(theme::STEP * 2.0);
        ui.separator();
        ui.add_space(theme::STEP);
        section(ui, "volume", Message::RenderVolume.text(lang), true, |ui| {
            volume_card(ui, rail.settings, lang);
        });
    });
    section(ui, "quality", Message::RenderCardQuality.text(lang), true, |ui| {
        quality_card(ui, rail.settings, rail.bounds, rail.stage, lang);
    });
    section(ui, "materials", Message::MaterialsTitle.text(lang), true, |ui| {
        materials_card(ui, rail.action, lang);
    });
}

/// The Adjust tab body: brightness/colour, noise, kept light mix, collapsed effects, reset and
/// Save options (Y60). The caller only draws it when a finished picture exists.
fn adjust_body(ui: &mut Ui, rail: &mut Rail<'_>) {
    let lang = rail.lang;
    let look_label = match &rail.settings.camera_look {
        Some(name) => Message::RenderCameraLook.with(lang, [name.clone()]),
        None => Message::RenderCameraLookOff.text(lang).to_owned(),
    };
    ui.label(egui::RichText::new(look_label).small().color(theme::text_dim(ui)));
    section(ui, "brightness", Message::RenderCardBrightnessColour.text(lang), true, |ui| {
        adjust_colour_card(ui, rail.settings, lang);
    });
    section(ui, "noise", Message::RenderCardNoise.text(lang), true, |ui| {
        noise_card(ui, rail.settings, rail.denoise_available, lang);
    });
    if rail.lights.iter().any(|light| light.mix.is_some()) {
        let action = &mut *rail.action;
        section(ui, "light_mix", Message::RenderLightMix.text(lang), true, |ui| {
            light_mix_card(ui, rail.settings, rail.lights, action, lang);
        });
    }
    section(ui, "effects", Message::RenderCardEffects.text(lang), false, |ui| {
        effects_card(ui, rail.settings, lang);
    });
    ui.add_space(theme::STEP);
    let reset = egui::Button::new(Message::RenderResetAdjustments.text(lang))
        .min_size(egui::vec2(ui.available_width().max(0.0), 24.0));
    if ui.add(reset).on_hover_text(Message::RenderResetAdjustmentsHint.text(lang)).clicked() {
        rail.settings.reset_adjustments();
        *rail.action = Some(Action::ResetAdjustments);
    }
    section(ui, "save_options", Message::RenderCardSaveOptions.text(lang), true, |ui| {
        save_card(ui, rail.settings, rail.has_image, rail.saved, rail.action, lang);
    });
}

/// The Shot section (Y60): camera, one size preset selector, exact Width/Height and the frame area.
fn shot_card(ui: &mut Ui, rail: &mut Rail<'_>) {
    camera_section(ui, rail);
    ui.add_space(theme::STEP * 2.0);
    ui.separator();
    ui.add_space(theme::STEP);
    let settings = &mut *rail.settings;
    let bounds = rail.bounds;
    let action = &mut *rail.action;
    let lang = rail.lang;
    let width = ui.available_width().max(0.0);
    let has_picture = rail.has_picture;
    let camera_size = rail.camera_size;
    ui.label(RichText::new(Message::RenderSize.text(lang)).strong().small());
    let current = Preset::matching_with(settings, camera_size);
    let selected_text = current
        .map(|preset| preset.headline(lang))
        .unwrap_or_else(|| Message::RenderPresetCustom.text(lang).to_owned());
    ui.add_enabled_ui(!rail.stage.is_running(), |ui| {
        egui::ComboBox::from_id_salt("render.preset")
            .width(width)
            .selected_text(RichText::new(short_label(&selected_text, 32)).color(theme::text(ui)))
            .show_ui(ui, |ui| {
                ui.set_max_width(width.max(160.0));
                for preset in Preset::ALL {
                    let text = preset.headline(lang);
                    let row = ui.add(
                        egui::Button::new(RichText::new(short_label(&text, 38)).color(theme::text(ui)))
                            .selected(current == Some(preset))
                            .min_size(egui::vec2(ui.available_width().max(0.0), 24.0)),
                    );
                    let row = if row.hovered() { row.on_hover_text(text) } else { row };
                    if row.clicked() {
                        settings.apply_for_camera(preset, camera_size);
                        ui.close();
                    }
                }
            });
    });
    ui.add_space(theme::STEP);
    let typed_before = (settings.width, settings.height);
    egui::Grid::new("render.numbers").num_columns(2).spacing([theme::STEP * 2.0, theme::STEP]).show(ui, |ui| {
        let number =
            |ui: &mut Ui, name: Message, value: &mut u32, range: core::ops::RangeInclusive<u32>, unit: &str| {
                ui.label(name.text(lang));
                ui.horizontal(|ui| {
                    let mut scrub = Scrub::new(value).decimals(0).speed(2.0).range(range).policy(CommitPolicy::Live);
                    if !unit.is_empty() {
                        scrub = scrub.unit(unit);
                    }
                    scrub.show(ui);
                });
                ui.end_row();
            };
        let widest = bounds.widest(settings.height);
        number(ui, Message::RenderWidth, &mut settings.width, bounds.min_side..=widest, "");
        let tallest = bounds.widest(settings.width);
        number(ui, Message::RenderHeight, &mut settings.height, bounds.min_side..=tallest, "");
    });
    let typed_after = (settings.width, settings.height);
    if typed_after != typed_before {
        settings.auto_size = false;
        if let Some(camera) = camera_size {
            let (width, height) = if typed_after.0 != typed_before.0 && typed_after.1 == typed_before.1 {
                (settings.width, camera_frame_height(settings.width, camera))
            } else if typed_after.1 != typed_before.1 && typed_after.0 == typed_before.0 {
                (camera_frame_width(settings.height, camera), settings.height)
            } else {
                camera_frame_size(settings.width, settings.height, camera)
            };
            settings.width = width;
            settings.height = height;
            settings.clamp(bounds);
            (settings.width, settings.height) = camera_frame_size(settings.width, settings.height, camera);
        }
    }
    ui.add_space(theme::STEP);
    area_control(ui, settings, has_picture, action, lang);
    if let Some(reason) = settings.area_error(bounds, lang) {
        ui.add(
            egui::Label::new(RichText::new(reason).small().color(theme::danger(ui)))
                .wrap_mode(egui::TextWrapMode::Wrap),
        );
    }
}

/// The frame-area choice at the top of the rail (Y50): the whole scene, or the region drawn as a
/// frame over the picture. There are no typed crop numbers and no node dropdown.
fn area_control(
    ui: &mut Ui,
    settings: &mut Settings,
    has_picture: bool,
    action: &mut Option<Action>,
    lang: text::Lang,
) {
    ui.label(RichText::new(Message::RenderArea.text(lang)).strong().small());
    ui.horizontal_wrapped(|ui| {
        let region = settings.area != RenderArea::Full;
        for (label, selected, is_region) in
            [(Message::RenderAreaFull.text(lang), !region, false), (Message::RenderAreaCrop.text(lang), region, true)]
        {
            let button = egui::Button::new(label).selected(selected).min_size(egui::vec2(0.0, 24.0));
            let response = ui.add_enabled_ui(!is_region || has_picture, |ui| ui.add(button)).inner;
            let response = if is_region && !has_picture {
                response.on_disabled_hover_text(Message::RenderAreaNeedsPicture.text(lang))
            } else {
                response
            };
            if response.clicked() && (!is_region || has_picture) {
                if is_region {
                    if settings.area != RenderArea::Crop {
                        settings.crop_x = 0;
                        settings.crop_y = 0;
                        settings.crop_width = settings.width;
                        settings.crop_height = settings.height;
                        settings.area = RenderArea::Crop;
                    }
                    *action = Some(Action::SetMode(PictureMode::Region));
                } else {
                    settings.area = RenderArea::Full;
                }
            }
        }
    });
    ui.add(
        egui::Label::new(RichText::new(Message::RenderRegionDragHint.text(lang)).small().color(theme::text_dim(ui)))
            .wrap_mode(egui::TextWrapMode::Wrap),
    );
}

/// The Camera section: the camera selector, its frame-size button and the selected authored camera's
/// editable card — projection, lens/focus, size and aim, dispatched through the camera commands (Y50).
fn camera_section(ui: &mut Ui, rail: &mut Rail<'_>) {
    let Rail { cameras, camera_settings, camera_selected, camera_size, camera_free, action, lang, .. } = rail;
    let lang = *lang;
    let width = ui.available_width().max(0.0);
    ui.label(RichText::new(Message::RenderCameraLabel.text(lang)).color(theme::text_dim(ui)))
        .on_hover_text(Message::RenderCameraChooseHint.text(lang));
    let selected_name = cameras
        .iter()
        .find(|option| option.choice == *camera_selected)
        .map_or_else(|| Message::RenderViewCameraName.text(lang).to_owned(), |option| option.name.clone());
    egui::ComboBox::from_id_salt("render.camera")
        .width(width)
        .selected_text(RichText::new(short_label(&selected_name, 26)).color(theme::text(ui)))
        .show_ui(ui, |ui| {
            ui.set_max_width(width.max(160.0));
            for option in *cameras {
                let selected = option.choice == *camera_selected;
                let row = ui
                    .add(
                        egui::Button::new(RichText::new(short_label(&option.name, 32)).color(theme::text(ui)))
                            .selected(selected)
                            .min_size(egui::vec2(ui.available_width().max(0.0), 24.0)),
                    )
                    .on_hover_text(option.name.clone());
                if row.clicked() {
                    **action = Some(Action::ChooseCamera(option.choice));
                    ui.close();
                }
            }
        });
    if *camera_free {
        ui.label(RichText::new(Message::RenderCameraFree.text(lang)).small().color(theme::text_dim(ui)));
        let reset = ui
            .add(egui::Button::new(Message::RenderCameraReset.text(lang)).min_size(egui::vec2(width, 24.0)))
            .on_hover_text(Message::RenderCameraResetHint.text(lang));
        if reset.clicked() {
            **action = Some(Action::ResetCamera);
        }
    }
    let (camera_label, camera_enabled) = match camera_size {
        Some(size) => {
            (Message::RenderCameraSize.with(lang, [size.width().to_string(), size.height().to_string()]), true)
        }
        None => (Message::RenderCameraSizeNone.text(lang).to_owned(), false),
    };
    let camera_button =
        egui::Button::new(RichText::new(camera_label).color(theme::text(ui))).min_size(egui::vec2(width, 24.0));
    let camera = ui.add_enabled(camera_enabled, camera_button);
    let camera = if camera_enabled {
        camera.on_hover_text(Message::RenderCameraSizeHint.text(lang))
    } else {
        camera.on_disabled_hover_text(Message::RenderCameraSizeHint.text(lang))
    };
    if camera.clicked()
        && let Some(size) = camera_size
    {
        **action = Some(Action::UseCameraSize(*size));
    }
    ui.add_space(theme::STEP);
    match (camera_selected, camera_settings) {
        (CameraChoice::Camera(id), Some(settings)) => {
            let outcome = settings.card.show(
                ui,
                settings.session,
                *id,
                crate::ViewCameraState {
                    camera: Some(*id),
                    pinned: false,
                    focus_pick: settings.focus_pick,
                    ..crate::ViewCameraState::default()
                },
            );
            if let Some(focus) = outcome.focus {
                **action = Some(Action::Focus(focus));
            }
        }
        _ => {
            ui.add(
                egui::Label::new(
                    RichText::new(Message::RenderCameraSelectToEdit.text(lang)).small().color(theme::text_dim(ui)),
                )
                .wrap_mode(egui::TextWrapMode::Wrap),
            );
        }
    }
}

/// The Quality section (Y60): one Draft/Good/Final preset selector (Custom when an Advanced value
/// differs) and a collapsed Advanced group with the engineering fields.
fn quality_card(ui: &mut Ui, settings: &mut Settings, bounds: Bounds, stage: &Stage, lang: text::Lang) {
    let _ = stage;
    let matching = QualityPreset::matching(settings);
    let width = ui.available_width().max(0.0);
    let gap = theme::STEP;
    let cell = ((width - gap * 2.0) / 3.0).max(48.0);
    ui.label(RichText::new(Message::RenderQuality.text(lang)).strong().small());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for preset in QualityPreset::ALL {
            let selected = matching == Some(preset);
            let response = ui
                .add(
                    egui::Button::new(RichText::new(preset.label().text(lang)).color(theme::text(ui)))
                        .selected(selected)
                        .min_size(egui::vec2(cell, 24.0)),
                )
                .on_hover_text(preset.hint().text(lang));
            if response.clicked() {
                settings.apply_quality(preset);
            }
        }
    });
    let custom = matching.is_none();
    if custom {
        ui.label(RichText::new(Message::RenderQualityCustom.text(lang)).small().color(theme::warn(ui)))
            .on_hover_text(Message::RenderQualityCustomHint.text(lang));
    }
    ui.add_space(theme::STEP);
    egui::CollapsingHeader::new(
        RichText::new(Message::RenderCardAdvanced.text(lang)).strong().small().color(theme::text_dim(ui)),
    )
    .id_salt("render.section.advanced")
    .default_open(false)
    .show(ui, |ui| {
        ui.add(
            egui::Label::new(RichText::new(Message::RenderPerformanceMode.text(lang)).color(theme::text(ui)))
                .wrap_mode(egui::TextWrapMode::Wrap),
        )
        .on_hover_text(settings.performance.hint().text(lang));
        egui::ComboBox::from_id_salt("render.performance")
            .width(ui.available_width())
            .selected_text(settings.performance.label().text(lang))
            .show_ui(ui, |ui| {
                for mode in PerformanceMode::ALL {
                    let selected = settings.performance == mode;
                    let row = ui
                        .add(
                            egui::Button::new(mode.label().text(lang))
                                .selected(selected)
                                .min_size(egui::vec2(ui.available_width().max(0.0), 24.0)),
                        )
                        .on_hover_text(mode.hint().text(lang));
                    if row.clicked() {
                        settings.performance = mode;
                        ui.close();
                    }
                }
            });
        ui.add_space(theme::STEP);
        egui::Grid::new("render.advanced").num_columns(2).spacing([theme::STEP * 2.0, theme::STEP]).show(ui, |ui| {
            let number = |ui: &mut Ui,
                          name: Message,
                          value: &mut u32,
                          range: core::ops::RangeInclusive<u32>,
                          unit: &str,
                          hint: Option<Message>| {
                let label = ui.label(name.text(lang));
                if let Some(hint) = hint {
                    label.on_hover_text(hint.text(lang));
                }
                ui.horizontal(|ui| {
                    let mut scrub = Scrub::new(value).decimals(0).speed(1.0).range(range).policy(CommitPolicy::Live);
                    if !unit.is_empty() {
                        scrub = scrub.unit(unit);
                    }
                    scrub.show(ui);
                });
                ui.end_row();
            };
            number(
                ui,
                Message::RenderSamples,
                &mut settings.samples,
                bounds.min_samples..=bounds.max_samples,
                "",
                None,
            );
            number(ui, Message::RenderTimeBudget, &mut settings.budget_seconds, 0..=MAX_TIME_BUDGET_SECONDS, "s", None);
            number(
                ui,
                Message::RenderBounces,
                &mut settings.bounces,
                bounds.min_bounces..=bounds.max_bounces,
                "",
                Some(Message::RenderBouncesHint),
            );
            ui.label(Message::RenderClamp.text(lang)).on_hover_text(Message::RenderClampHint.text(lang));
            ui.horizontal(|ui| {
                Scrub::new(&mut settings.sample_clamp)
                    .decimals(0)
                    .speed(1.0)
                    .range(0.0..=bounds.max_clamp)
                    .policy(CommitPolicy::Live)
                    .show(ui)
                    .response
                    .on_hover_text(Message::RenderClampHint.text(lang));
            });
            ui.end_row();
            ui.horizontal(|ui| {
                let enabled = settings.denoise;
                let response = ui
                    .add_enabled_ui(enabled, |ui| {
                        ui.checkbox(&mut settings.neural, Message::RenderNeural.text(lang))
                            .on_hover_text(Message::RenderNeuralHint.text(lang))
                    })
                    .inner;
                if !enabled {
                    response.on_disabled_hover_text(Message::RenderNeuralOff.text(lang));
                }
            });
            ui.label(RichText::new(Message::RenderNeuralNext.text(lang)).small().color(theme::text_dim(ui)));
            ui.end_row();
        });
        if !settings.denoise {
            ui.add(
                egui::Label::new(RichText::new(Message::RenderNeuralOff.text(lang)).small().color(theme::text_dim(ui)))
                    .wrap_mode(egui::TextWrapMode::Wrap),
            );
        }
    });
}

/// The word a maker reads for one bundled standard HDRI map (Y53).
fn builtin_hdri_label(map: model::BuiltinHdri) -> Message {
    match map {
        model::BuiltinHdri::BrightDaylight => Message::RenderEnvironmentBrightDaylight,
        model::BuiltinHdri::OvercastSoft => Message::RenderEnvironmentOvercastSoft,
        model::BuiltinHdri::WarmSunrise => Message::RenderEnvironmentWarmSunrise,
        model::BuiltinHdri::BlueHour => Message::RenderEnvironmentBlueHour,
        model::BuiltinHdri::DarkStudioSoftboxes => Message::RenderEnvironmentDarkStudio,
        model::BuiltinHdri::HighKeyStudio => Message::RenderEnvironmentHighKeyStudio,
        model::BuiltinHdri::GoldenWindowLight => Message::RenderEnvironmentGoldenWindow,
        model::BuiltinHdri::RainyCoolDay => Message::RenderEnvironmentRainyCoolDay,
        model::BuiltinHdri::VerticalStripReflections => Message::RenderEnvironmentVerticalStrip,
        model::BuiltinHdri::HorizontalStripReflections => Message::RenderEnvironmentHorizontalStrip,
        model::BuiltinHdri::OverheadSoftboxAndSides => Message::RenderEnvironmentOverheadSoftbox,
        model::BuiltinHdri::FourCornerReflectionStudio => Message::RenderEnvironmentFourCornerStudio,
        model::BuiltinHdri::WarmCoolSplitStudio => Message::RenderEnvironmentWarmCoolSplit,
        model::BuiltinHdri::SatinMaterialStudio => Message::RenderEnvironmentSatinMaterial,
    }
}

/// The caption above one group of bundled standard HDRI maps.
fn builtin_hdri_set_label(set: model::BuiltinHdriSet) -> Message {
    match set {
        model::BuiltinHdriSet::Lighting => Message::RenderEnvironmentLightingSet,
        model::BuiltinHdriSet::Studio => Message::RenderEnvironmentStudioSet,
    }
}

/// The raw 64 × 32 RGBA preview of a bundled HDRI map, generated from `assets/hdr/<map>.hdr`
/// into `assets/hdr/previews/` for the standard HDRI picker (Y60).
fn builtin_hdri_preview(map: model::BuiltinHdri) -> &'static [u8] {
    match map {
        model::BuiltinHdri::BrightDaylight => include_bytes!("../../../assets/hdr/previews/01_bright_daylight.rgba"),
        model::BuiltinHdri::OvercastSoft => include_bytes!("../../../assets/hdr/previews/02_overcast_soft.rgba"),
        model::BuiltinHdri::WarmSunrise => include_bytes!("../../../assets/hdr/previews/03_warm_sunrise.rgba"),
        model::BuiltinHdri::BlueHour => include_bytes!("../../../assets/hdr/previews/04_blue_hour.rgba"),
        model::BuiltinHdri::DarkStudioSoftboxes => {
            include_bytes!("../../../assets/hdr/previews/05_dark_studio_softboxes.rgba")
        }
        model::BuiltinHdri::HighKeyStudio => include_bytes!("../../../assets/hdr/previews/06_high_key_studio.rgba"),
        model::BuiltinHdri::GoldenWindowLight => {
            include_bytes!("../../../assets/hdr/previews/07_golden_window_light.rgba")
        }
        model::BuiltinHdri::RainyCoolDay => include_bytes!("../../../assets/hdr/previews/08_rainy_cool_day.rgba"),
        model::BuiltinHdri::VerticalStripReflections => {
            include_bytes!("../../../assets/hdr/previews/09_vertical_strip_reflections.rgba")
        }
        model::BuiltinHdri::HorizontalStripReflections => {
            include_bytes!("../../../assets/hdr/previews/10_horizontal_strip_reflections.rgba")
        }
        model::BuiltinHdri::OverheadSoftboxAndSides => {
            include_bytes!("../../../assets/hdr/previews/11_overhead_softbox_and_sides.rgba")
        }
        model::BuiltinHdri::FourCornerReflectionStudio => {
            include_bytes!("../../../assets/hdr/previews/12_four_corner_reflection_studio.rgba")
        }
        model::BuiltinHdri::WarmCoolSplitStudio => {
            include_bytes!("../../../assets/hdr/previews/13_warm_cool_split_studio.rgba")
        }
        model::BuiltinHdri::SatinMaterialStudio => {
            include_bytes!("../../../assets/hdr/previews/14_satin_material_studio.rgba")
        }
    }
}

/// The cached egui texture of one bundled HDRI preview (Y60).
fn builtin_hdri_texture(ctx: &egui::Context, map: model::BuiltinHdri) -> egui::TextureHandle {
    let id = egui::Id::unique(("render.hdri.preview", map.file_name()));
    if let Some(handle) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id)) {
        return handle;
    }
    let image = egui::ColorImage::from_rgba_unmultiplied([64, 32], builtin_hdri_preview(map));
    let handle =
        ctx.load_texture(format!("render.hdri.preview.{}", map.file_name()), image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(id, handle.clone()));
    handle
}

/// Paints a preview swatch for the current environment mode at `size`, returning the hover area.
fn environment_swatch(ui: &mut Ui, mode: EnvironmentMode, path: &str, size: egui::Vec2) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter().with_clip_rect(rect);
    let builtin = model::BuiltinHdri::from_path(path);
    if mode == EnvironmentMode::Hdri
        && let Some(map) = builtin
    {
        let texture = builtin_hdri_texture(ui.ctx(), map);
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        painter.image(texture.id(), rect, uv, theme::picture(ui));
    } else {
        let fill = match mode {
            EnvironmentMode::None => theme::control(ui),
            EnvironmentMode::Hdri => theme::mix(theme::control(ui), theme::accent(ui), 35),
            EnvironmentMode::Sky => theme::mix(theme::control(ui), theme::warn(ui), 35),
        };
        painter.rect_filled(rect, egui::CornerRadius::same(theme::RADIUS), fill);
    }
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(theme::RADIUS),
        egui::Stroke::new(1.0, theme::line(ui)),
        egui::StrokeKind::Inside,
    );
    response
}

/// The environment card: the scene's own HDRI map or physical sky (Y32, Y53, Y60).
///
/// The HDRI choice is a picker field with a preview swatch; its popup lists every bundled map with
/// a 64 × 32 equirect thumbnail, grouped by standard set, and Custom file last. Built-in picks
/// keep the existing commit-on-pick behavior (one undo entry); a custom file commits on Apply.
fn environment_card(ui: &mut Ui, settings: &mut Settings, action: &mut Option<Action>, lang: text::Lang) {
    let mut edit = settings.environment.clone();
    let mut edited = false;
    let mut commit_now = false;
    let mut committed = false;
    ui.label(RichText::new(Message::RenderEnvironmentMode.text(lang)).color(theme::text_dim(ui)));
    ui.horizontal_wrapped(|ui| {
        for mode in [EnvironmentMode::None, EnvironmentMode::Hdri, EnvironmentMode::Sky] {
            let selected = edit.mode == mode;
            let button = egui::Button::new(mode.label().text(lang)).selected(selected).min_size(egui::vec2(0.0, 24.0));
            if ui.add(button).clicked() {
                edit.mode = mode;
                edit.touch();
                edited = true;
                settings.environment_error = None;
                if mode == EnvironmentMode::None || mode == EnvironmentMode::Sky || !edit.path.trim().is_empty() {
                    commit_now = true;
                }
            }
        }
    });
    ui.add_space(theme::STEP);
    let hdri = edit.mode == EnvironmentMode::Hdri;
    let sky = edit.mode == EnvironmentMode::Sky;
    ui.add_enabled_ui(hdri, |ui| {
        ui.horizontal(|ui| {
            environment_swatch(ui, edit.mode, &edit.path, egui::vec2(56.0, 28.0))
                .on_hover_text(Message::RenderEnvironmentSwatch.text(lang));
            let selected_builtin = model::BuiltinHdri::from_path(&edit.path);
            let selected_text = selected_builtin
                .map(|map| builtin_hdri_label(map).text(lang))
                .unwrap_or_else(|| Message::RenderEnvironmentCustomMap.text(lang));
            let width = (ui.available_width() - 28.0).max(100.0);
            let mut chosen: Option<&'static str> = None;
            egui::ComboBox::from_id_salt("render.environment.picker")
                .width(width)
                .height(theme::STEP * 500.0)
                .selected_text(selected_text)
                .show_ui(ui, |ui| {
                    ui.set_min_width(width.max(180.0));
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let custom = Message::RenderEnvironmentCustomMap.text(lang);
                    ui.horizontal(|ui| {
                        environment_swatch(ui, EnvironmentMode::Hdri, "custom.hdr", egui::vec2(40.0, 20.0));
                        if ui.selectable_label(selected_builtin.is_none(), custom).clicked() {
                            chosen = Some("");
                            ui.close();
                        }
                    });
                    for set in [model::BuiltinHdriSet::Lighting, model::BuiltinHdriSet::Studio] {
                        ui.label(
                            RichText::new(builtin_hdri_set_label(set).text(lang)).small().color(theme::text_dim(ui)),
                        );
                        for map in model::BuiltinHdri::ALL.into_iter().filter(|map| map.set() == set) {
                            let selected = selected_builtin == Some(map);
                            let name = builtin_hdri_label(map).text(lang);
                            ui.horizontal(|ui| {
                                let texture = builtin_hdri_texture(ui.ctx(), map);
                                let (rect, _) = ui.allocate_exact_size(egui::vec2(40.0, 20.0), egui::Sense::hover());
                                let painter = ui.painter().with_clip_rect(rect);
                                let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                                painter.image(texture.id(), rect, uv, theme::picture(ui));
                                if ui.selectable_label(selected, name).clicked() {
                                    chosen = Some(map.path());
                                    ui.close();
                                }
                            });
                        }
                    }
                });
            if let Some(path) = chosen {
                let path = path.to_owned();
                if path != edit.path {
                    let builtin = model::BuiltinHdri::from_path(&path).is_some();
                    edit.path = path;
                    edit.touch();
                    edited = true;
                    settings.environment_error = None;
                    if builtin {
                        commit_now = true;
                    }
                }
            }
        });
    })
    .response
    .on_hover_text(Message::RenderEnvironmentPickerHint.text(lang));
    ui.add_enabled_ui(hdri, |ui| {
        ui.label(Message::RenderEnvironmentPath.text(lang));
    });
    ui.horizontal(|ui| {
        let spacing = ui.spacing().item_spacing.x;
        let browse_width = 78.0;
        let apply_width = 104.0;
        let fixed = browse_width + apply_width + spacing * 2.0;
        let width = (ui.available_width() - fixed).max(36.0);
        let response = ui.add_enabled(
            hdri,
            egui::TextEdit::singleline(&mut edit.path)
                .hint_text(Message::RenderEnvironmentPathHint.text(lang))
                .desired_width(width),
        );
        let response =
            if hdri { response.on_hover_text(Message::RenderEnvironmentPathHint.text(lang)) } else { response };
        if response.changed() {
            edit.touch();
            edited = true;
            settings.environment_error = None;
        }
        let browse = ui.add_enabled_ui(hdri, |ui| {
            ui.add_sized(egui::vec2(browse_width, 24.0), egui::Button::new(Message::RenderEnvironmentBrowse.text(lang)))
        });
        if browse.inner.clicked() {
            *action = Some(Action::BrowseEnvironment);
        }
        let apply = ui.add_enabled_ui(edit.build().is_ok(), |ui| {
            ui.add_sized(egui::vec2(apply_width, 24.0), egui::Button::new(Message::RenderEnvironmentApply.text(lang)))
        });
        if apply.inner.clicked() {
            commit_now = true;
            edited = true;
        }
    });
    egui::Grid::new("render.environment").num_columns(2).spacing([theme::STEP * 2.0, theme::STEP]).show(ui, |ui| {
        let row = |ui: &mut Ui,
                   label: Message,
                   enabled: bool,
                   value: &mut f32,
                   range: core::ops::RangeInclusive<f32>,
                   speed: f64,
                   decimals: usize,
                   unit: &str|
         -> bool {
            ui.add_enabled_ui(enabled, |ui| {
                ui.label(label.text(lang));
            });
            let mut did = false;
            ui.horizontal(|ui| {
                ui.add_enabled_ui(enabled, |ui| {
                    let mut scrub =
                        Scrub::new(value).speed(speed).range(range).decimals(decimals).policy(CommitPolicy::OnRelease);
                    if !unit.is_empty() {
                        scrub = scrub.unit(unit);
                    }
                    if scrub.show(ui).commit {
                        did = true;
                    }
                });
            });
            ui.end_row();
            did
        };
        let rotation =
            row(ui, Message::RenderEnvironmentRotation, hdri, &mut edit.rotation, -360.0..=360.0, 1.0, 1, "°");
        if rotation {
            edited = true;
        }
        committed |= rotation;
        let intensity = row(
            ui,
            Message::RenderEnvironmentIntensity,
            hdri,
            &mut edit.hdri_intensity,
            0.0..=model::MAX_ENVIRONMENT_INTENSITY,
            0.05,
            2,
            "",
        );
        if intensity {
            edited = true;
        }
        committed |= intensity;
        let elevation =
            row(ui, Message::RenderEnvironmentSunElevation, sky, &mut edit.sun_elevation, -10.0..=90.0, 1.0, 1, "°");
        if elevation {
            edited = true;
        }
        committed |= elevation;
        let azimuth =
            row(ui, Message::RenderEnvironmentSunAzimuth, sky, &mut edit.sun_azimuth, 0.0..=360.0, 1.0, 1, "°");
        if azimuth {
            edited = true;
        }
        committed |= azimuth;
        let turbidity = row(
            ui,
            Message::RenderEnvironmentTurbidity,
            sky,
            &mut edit.turbidity,
            model::MIN_TURBIDITY..=model::MAX_TURBIDITY,
            0.05,
            2,
            "",
        );
        if turbidity {
            edited = true;
        }
        committed |= turbidity;
        let sky_intensity = row(
            ui,
            Message::RenderEnvironmentSkyIntensity,
            sky,
            &mut edit.sky_intensity,
            0.0..=model::MAX_ENVIRONMENT_INTENSITY,
            0.05,
            2,
            "",
        );
        if sky_intensity {
            edited = true;
        }
        committed |= sky_intensity;
    });
    ui.add(
        egui::Label::new(RichText::new(Message::RenderEnvironmentHint.text(lang)).small().color(theme::text_dim(ui)))
            .wrap_mode(egui::TextWrapMode::Wrap),
    );
    if edited {
        settings.environment = edit;
    }
    if commit_now || committed {
        let mut next = None;
        let committed_ok = settings.environment.commit(&mut next, &mut settings.environment_error);
        if committed_ok {
            *action = next;
        }
    }
    if let Some(error) = &settings.environment_error {
        ui.colored_label(theme::danger(ui), error);
    }
}

/// The lights: global light, atmosphere and studio percentage. Exposure and the film look live in
/// Adjust (Y60).
fn light_card(ui: &mut Ui, settings: &mut Settings, lang: text::Lang) {
    ui.checkbox(&mut settings.global_light, Message::RenderGlobalLight.text(lang))
        .on_hover_text(Message::RenderGlobalLightHint.text(lang));
    if !settings.global_light {
        ui.add(
            egui::Label::new(
                RichText::new(Message::RenderGlobalLightOff.text(lang)).small().color(theme::text_dim(ui)),
            )
            .wrap_mode(egui::TextWrapMode::Wrap),
        );
    }
    ui.add_space(theme::STEP);
    ui.add_enabled_ui(settings.global_light, |ui| {
        ui.label(RichText::new(Message::RenderAtmosphere.text(lang)).color(theme::text_dim(ui)));
        ui.horizontal_wrapped(|ui| {
            for (label, percent) in [
                (Message::RenderAtmosphereNone, NO_STUDIO_PERCENT),
                (Message::RenderAtmosphereSoft, SOFT_STUDIO_PERCENT),
                (Message::RenderAtmosphereDaylight, DAYLIGHT_STUDIO_PERCENT),
            ] {
                let selected = (settings.studio - percent).abs() < 0.5;
                let button = egui::Button::new(label.text(lang)).selected(selected).min_size(egui::vec2(0.0, 24.0));
                if ui.add(button).clicked() {
                    settings.studio = percent;
                }
            }
        });
    });
    ui.add_space(theme::STEP);
    ui.horizontal(|ui| {
        ui.label(Message::RenderStudio.text(lang));
        let response = ui
            .add_enabled_ui(settings.global_light, |ui| {
                Scrub::new(&mut settings.studio)
                    .decimals(0)
                    .speed(1.0)
                    .range(0.0..=MAX_STUDIO_PERCENT)
                    .unit("%")
                    .policy(CommitPolicy::Live)
                    .show(ui)
                    .response
            })
            .inner;
        if !settings.global_light {
            response.on_disabled_hover_text(Message::RenderGlobalLightOff.text(lang));
        }
    });
}

/// The Setup Volume section (Y72): a global fog/haze switch, density, colour, brightness and a
/// collapsed Advanced anisotropy row. Off by default; fields appear only when switched on.
fn volume_card(ui: &mut Ui, settings: &mut Settings, lang: text::Lang) {
    ui.checkbox(&mut settings.volume_enabled, Message::RenderVolumeEnable.text(lang))
        .on_hover_text(Message::RenderVolumeHint.text(lang));
    if !settings.volume_enabled {
        return;
    }
    ui.checkbox(&mut settings.volume_emitters, Message::RenderVolumeEmitters.text(lang))
        .on_hover_text(Message::RenderVolumeEmittersHint.text(lang));
    ui.checkbox(&mut settings.volume_environment, Message::RenderVolumeEnvironment.text(lang))
        .on_hover_text(Message::RenderVolumeEnvironmentHint.text(lang));
    ui.add_space(theme::STEP);
    egui::Grid::new("render.volume").num_columns(2).spacing([theme::STEP * 2.0, theme::STEP]).show(ui, |ui| {
        ui.label(Message::RenderVolumeDensity.text(lang)).on_hover_text(Message::RenderVolumeDensityHint.text(lang));
        ui.horizontal(|ui| {
            let response = Scrub::new(&mut settings.volume_density)
                .decimals(3)
                .speed(0.01)
                .range(MIN_VOLUME_DENSITY..=MAX_VOLUME_DENSITY)
                .unit("1/m")
                .policy(CommitPolicy::Live)
                .show(ui)
                .response;
            let _ = response.on_hover_text(Message::RenderVolumeDensityHint.text(lang));
        });
        ui.end_row();
        ui.label(Message::RenderVolumeColor.text(lang)).on_hover_text(Message::RenderVolumeColorHint.text(lang));
        ui.horizontal(|ui| {
            ui.scope(|ui| {
                ui.spacing_mut().interact_size.x = 28.0;
                ui.color_edit_button_rgb(&mut settings.volume_color)
                    .on_hover_text(Message::RenderVolumeColorHint.text(lang))
                    .widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::accesskit::Role::ColorWell,
                            true,
                            Message::RenderVolumeColor.text(lang),
                        )
                    });
            });
        });
        ui.end_row();
        ui.label(Message::RenderVolumeBrightness.text(lang))
            .on_hover_text(Message::RenderVolumeBrightnessHint.text(lang));
        ui.horizontal(|ui| {
            let response = Scrub::new(&mut settings.volume_brightness)
                .decimals(0)
                .speed(1.0)
                .range(0.0..=MAX_VOLUME_BRIGHTNESS_PERCENT)
                .unit("%")
                .policy(CommitPolicy::Live)
                .show(ui)
                .response;
            let _ = response.on_hover_text(Message::RenderVolumeBrightnessHint.text(lang));
        });
        ui.end_row();
        ui.label(Message::RenderVolumeFalloff.text(lang)).on_hover_text(Message::RenderVolumeFalloffHint.text(lang));
        ui.horizontal(|ui| {
            let response = Scrub::new(&mut settings.volume_falloff)
                .decimals(2)
                .speed(0.1)
                .range(MIN_VOLUME_FALLOFF..=MAX_VOLUME_FALLOFF)
                .unit("m")
                .policy(CommitPolicy::Live)
                .show(ui)
                .response;
            let _ = response.on_hover_text(Message::RenderVolumeFalloffHint.text(lang));
        });
        ui.end_row();
    });
    ui.add_space(theme::STEP);
    egui::CollapsingHeader::new(
        RichText::new(Message::RenderCardAdvanced.text(lang)).strong().small().color(theme::text_dim(ui)),
    )
    .id_salt("render.volume.advanced")
    .default_open(false)
    .show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(Message::RenderVolumeNoiseScale.text(lang))
                .on_hover_text(Message::RenderVolumeNoiseScaleHint.text(lang));
            let response = Scrub::new(&mut settings.volume_noise_scale)
                .decimals(2)
                .speed(0.05)
                .range(MIN_VOLUME_NOISE_SCALE..=MAX_VOLUME_NOISE_SCALE)
                .unit("m")
                .policy(CommitPolicy::Live)
                .show(ui)
                .response;
            let _ = response.on_hover_text(Message::RenderVolumeNoiseScaleHint.text(lang));
        });
        ui.add_space(theme::STEP * 0.5);
        ui.horizontal(|ui| {
            ui.label(Message::RenderVolumeBandDepth.text(lang))
                .on_hover_text(Message::RenderVolumeBandDepthHint.text(lang));
            let response = Scrub::new(&mut settings.volume_band_depth)
                .decimals(0)
                .speed(1.0)
                .range(0.0..=MAX_VOLUME_BAND_DEPTH_PERCENT)
                .unit("%")
                .policy(CommitPolicy::Live)
                .show(ui)
                .response;
            let _ = response.on_hover_text(Message::RenderVolumeBandDepthHint.text(lang));
        });
        ui.add_space(theme::STEP * 0.5);
        ui.horizontal(|ui| {
            ui.label(Message::RenderVolumeAnisotropy.text(lang))
                .on_hover_text(Message::RenderVolumeAnisotropyHint.text(lang));
            let response = Scrub::new(&mut settings.volume_anisotropy)
                .decimals(0)
                .speed(1.0)
                .range(MIN_VOLUME_ANISOTROPY_PERCENT..=MAX_VOLUME_ANISOTROPY_PERCENT)
                .unit("%")
                .policy(CommitPolicy::Live)
                .show(ui)
                .response;
            let _ = response.on_hover_text(Message::RenderVolumeAnisotropyHint.text(lang));
        });
    });
}

/// The Setup Scene lights card: the pre-render Multilight switch and each light's session
/// visibility (Y60). The per-light kept-mix rows live in Adjust.
fn scene_lights_card(
    ui: &mut Ui,
    settings: &mut Settings,
    lights: &[LightOption],
    action: &mut Option<Action>,
    lang: text::Lang,
) {
    ui.checkbox(&mut settings.light_mix, Message::RenderLightMix.text(lang))
        .on_hover_text(Message::RenderLightMixHint.text(lang));
    ui.add_space(theme::STEP);
    if lights.is_empty() {
        ui.label(RichText::new(Message::RenderSceneLightsEmpty.text(lang)).small().color(theme::text_dim(ui)));
        return;
    }
    for light in lights {
        let mut on = light.on;
        let text = short_label(&light.name, 22);
        let response = ui.add_enabled(!light.blocked, egui::Checkbox::new(&mut on, text)).on_hover_text(format!(
            "{} · {}",
            light.name,
            light_kind_label(light.kind, lang)
        ));
        let response = if light.blocked {
            response.on_disabled_hover_text(Message::RenderLightParentHidden.text(lang))
        } else {
            response
        };
        if response.changed() {
            *action = Some(Action::SetLight { id: light.id, on });
        }
    }
}

/// The Adjust kept light-mix rows (Y27, Y60): each light of a mixed render has on/off, strength and
/// colour; edits recompose the kept picture without tracing.
fn light_mix_card(
    ui: &mut Ui,
    settings: &mut Settings,
    lights: &[LightOption],
    action: &mut Option<Action>,
    lang: text::Lang,
) {
    let _ = settings;
    ui.label(RichText::new(Message::RenderLightMixActive.text(lang)).small().color(theme::text_dim(ui)));
    ui.add_space(theme::STEP);
    for light in lights {
        let Some(mix) = &light.mix else { continue };
        let mut on = mix.on;
        let mut strength = mix.strength;
        let mut colour = mix.colour;
        let text = short_label(&light.name, 22);
        let hint = format!(
            "{} · {}\n{}",
            light.name,
            light_kind_label(light.kind, lang),
            Message::RenderLightMixRowHint.text(lang)
        );
        ui.horizontal(|ui| {
            let response = ui.add(egui::Checkbox::new(&mut on, text)).on_hover_text(hint);
            if response.changed() {
                *action = Some(Action::SetMixLight { id: light.id, on });
            }
        });
        ui.indent(("render.light.mix", light.id.get()), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let outcome = Scrub::new(&mut strength)
                    .decimals(0)
                    .speed(1.0)
                    .range(0.0..=MAX_MIX_STRENGTH_PERCENT)
                    .policy(CommitPolicy::Live)
                    .unit("%")
                    .show(ui);
                let _ = outcome.response.on_hover_text(Message::RenderLightMixStrengthHint.text(lang));
                if outcome.commit {
                    *action = Some(Action::SetMixStrength { id: light.id, percent: strength });
                }
                let well =
                    ui.color_edit_button_rgb(&mut colour).on_hover_text(Message::RenderLightMixColourHint.text(lang));
                if well.changed() {
                    *action = Some(Action::SetMixColour { id: light.id, colour });
                }
            });
        });
    }
}

/// The localized name of a light kind for its row's tooltip.
fn light_kind_label(kind: model::LightKind, lang: text::Lang) -> String {
    match kind {
        model::LightKind::Sun => Message::RenderLightSun.text(lang).to_owned(),
        model::LightKind::Point => Message::RenderLightPoint.text(lang).to_owned(),
        model::LightKind::Area => Message::RenderLightArea.text(lang).to_owned(),
        model::LightKind::Spot => Message::RenderLightSpot.text(lang).to_owned(),
    }
}

/// Adjust Brightness and colour (Y60): exposure, curve, temperature, tint, contrast and saturation.
fn adjust_colour_card(ui: &mut Ui, settings: &mut Settings, lang: text::Lang) {
    let width = ui.available_width().max(0.0);
    egui::Grid::new("render.adjust.colour").num_columns(2).spacing([theme::STEP * 2.0, theme::STEP]).show(ui, |ui| {
        let label = ui.label(Message::RenderExposure.text(lang));
        let _ = label;
        ui.horizontal(|ui| {
            Scrub::new(&mut settings.exposure)
                .decimals(2)
                .speed(0.02)
                .range(0.01..=64.0)
                .unit("×")
                .policy(CommitPolicy::Live)
                .show(ui);
        });
        ui.end_row();
        ui.label(Message::RenderLookCurve.text(lang));
        egui::ComboBox::from_id_salt("render.look.curve")
            .width(96.0f32.min(width))
            .selected_text(RichText::new(settings.look_curve.label().text(lang)).color(theme::text(ui)))
            .show_ui(ui, |ui| {
                for curve in LookCurve::ALL {
                    let row = ui.add(
                        egui::Button::new(RichText::new(curve.label().text(lang)).color(theme::text(ui)))
                            .selected(settings.look_curve == curve)
                            .min_size(egui::vec2(ui.available_width().max(0.0), 24.0)),
                    );
                    if row.clicked() {
                        settings.look_curve = curve;
                        ui.close();
                    }
                }
            });
        ui.end_row();
        let number = |ui: &mut Ui,
                      name: Message,
                      value: &mut f32,
                      decimals: usize,
                      speed: f64,
                      range: core::ops::RangeInclusive<f32>,
                      unit: &str| {
            ui.label(name.text(lang));
            ui.horizontal(|ui| {
                let mut scrub =
                    Scrub::new(value).decimals(decimals).speed(speed).range(range).policy(CommitPolicy::Live);
                if !unit.is_empty() {
                    scrub = scrub.unit(unit);
                }
                scrub.show(ui);
            });
            ui.end_row();
        };
        number(
            ui,
            Message::RenderLookTemperature,
            &mut settings.temperature,
            0,
            50.0,
            MIN_TEMPERATURE..=MAX_TEMPERATURE,
            "K",
        );
        number(ui, Message::RenderLookTint, &mut settings.tint, 0, 1.0, -MAX_TINT..=MAX_TINT, "%");
        number(
            ui,
            Message::RenderLookContrast,
            &mut settings.contrast,
            0,
            1.0,
            MIN_CONTRAST_PERCENT..=MAX_CONTRAST_PERCENT,
            "%",
        );
        number(ui, Message::RenderLookSaturation, &mut settings.saturation, 0, 1.0, 0.0..=MAX_SATURATION_PERCENT, "%");
    });
}

/// Adjust Noise (Y60): the Denoise tick and strength re-blend the kept pair live; a raw render
/// without a filtered copy disables strength and points the maker to Render again.
fn noise_card(ui: &mut Ui, settings: &mut Settings, denoise_available: bool, lang: text::Lang) {
    ui.checkbox(&mut settings.denoise, Message::RenderDenoise.text(lang))
        .on_hover_text(Message::RenderDenoiseHint.text(lang));
    ui.add_space(theme::STEP);
    ui.horizontal(|ui| {
        ui.label(Message::RenderDenoiseStrength.text(lang));
        let enabled = settings.denoise && denoise_available;
        let outcome = ui
            .add_enabled_ui(enabled, |ui| {
                Scrub::new(&mut settings.denoise_strength)
                    .decimals(0)
                    .speed(1.0)
                    .range(0.0..=100.0)
                    .unit("%")
                    .policy(CommitPolicy::Live)
                    .show(ui)
            })
            .inner;
        if !settings.denoise {
            outcome.response.on_disabled_hover_text(Message::RenderDenoiseOff.text(lang));
        } else if !denoise_available {
            outcome.response.on_disabled_hover_text(Message::RenderDenoiseNeedsRender.text(lang));
        }
    });
    if !settings.denoise {
        ui.add(
            egui::Label::new(RichText::new(Message::RenderDenoiseOff.text(lang)).small().color(theme::text_dim(ui)))
                .wrap_mode(egui::TextWrapMode::Wrap),
        );
    } else if !denoise_available {
        ui.add(
            egui::Label::new(
                RichText::new(Message::RenderDenoiseNeedsRender.text(lang)).small().color(theme::warn(ui)),
            )
            .wrap_mode(egui::TextWrapMode::Wrap),
        );
    }
}

/// Adjust Effects (Y60), collapsed by default: glare, vignette and chromatic aberration.
fn effects_card(ui: &mut Ui, settings: &mut Settings, lang: text::Lang) {
    egui::Grid::new("render.adjust.effects").num_columns(2).spacing([theme::STEP * 2.0, theme::STEP]).show(ui, |ui| {
        let number = |ui: &mut Ui,
                      name: Message,
                      value: &mut f32,
                      decimals: usize,
                      speed: f64,
                      range: core::ops::RangeInclusive<f32>,
                      unit: &str| {
            ui.label(name.text(lang));
            ui.horizontal(|ui| {
                let mut scrub =
                    Scrub::new(value).decimals(decimals).speed(speed).range(range).policy(CommitPolicy::Live);
                if !unit.is_empty() {
                    scrub = scrub.unit(unit);
                }
                scrub.show(ui);
            });
            ui.end_row();
        };
        number(ui, Message::RenderLookGlare, &mut settings.glare, 0, 1.0, 0.0..=MAX_GLARE_PERCENT, "%");
        number(
            ui,
            Message::RenderLookGlareThreshold,
            &mut settings.glare_threshold,
            1,
            0.1,
            0.0..=MAX_GLARE_THRESHOLD,
            "×",
        );
        number(
            ui,
            Message::RenderLookGlareRadius,
            &mut settings.glare_radius,
            0,
            0.5,
            MIN_GLARE_RADIUS..=MAX_GLARE_RADIUS,
            "px",
        );
        number(ui, Message::RenderLookVignette, &mut settings.vignette, 0, 1.0, 0.0..=MAX_VIGNETTE_PERCENT, "%");
        number(ui, Message::RenderLookAberration, &mut settings.aberration, 0, 1.0, 0.0..=MAX_ABERRATION_PERCENT, "%");
    });
}

/// The Save options at the end of Adjust (Y60): output format, destination path, Browse, Copy,
/// Open folder and the last saved/refusal sentence. The primary Save action is in the fixed row.
fn save_card(
    ui: &mut Ui,
    settings: &mut Settings,
    has_image: bool,
    saved: Option<&Saved>,
    action: &mut Option<Action>,
    lang: text::Lang,
) {
    let width = ui.available_width().max(0.0);
    egui::Grid::new("render.save.format").num_columns(2).spacing([theme::STEP * 2.0, theme::STEP]).show(ui, |ui| {
        ui.label(Message::RenderSaveFormat.text(lang));
        egui::ComboBox::from_id_salt("render.save.format.kind")
            .width((width - 80.0).max(120.0))
            .selected_text(RichText::new(settings.save_format.label().text(lang)).color(theme::text(ui)))
            .show_ui(ui, |ui| {
                for format in SaveFormat::ALL {
                    let row = ui.add(
                        egui::Button::new(RichText::new(format.label().text(lang)).color(theme::text(ui)))
                            .selected(settings.save_format == format)
                            .min_size(egui::vec2(ui.available_width().max(0.0), 24.0)),
                    );
                    if row.clicked() {
                        settings.save_format = format;
                        ui.close();
                    }
                }
            });
        ui.end_row();
    });
    ui.add_space(theme::STEP);
    ui.label(Message::RenderSavePath.text(lang));
    ui.horizontal(|ui| {
        let browse_width = 72.0;
        let spacing = ui.spacing().item_spacing.x;
        let copy_width = 26.0;
        let field_width = (ui.available_width() - browse_width - copy_width - spacing * 2.0).max(36.0);
        let field = ui.add(
            egui::TextEdit::singleline(&mut settings.save_path)
                .hint_text(Message::RenderSavePathHint.text(lang))
                .desired_width(field_width),
        );
        field.on_hover_text(Message::RenderSavePathHint.text(lang));
        if ui
            .add_sized(egui::vec2(browse_width, 24.0), egui::Button::new(Message::RenderSaveBrowse.text(lang)))
            .clicked()
        {
            *action = Some(Action::BrowseSave);
        }
        let can_copy = !settings.save_path.trim().is_empty();
        let copy = crate::icons::icon_button_sized(
            ui,
            crate::icons::actions::COPY,
            copy_width,
            16.0,
            Message::RenderSaveCopy.text(lang),
            can_copy,
            false,
        );
        if can_copy && copy.clicked() {
            ui.ctx().copy_text(settings.save_path.clone());
            *action = Some(Action::PathCopied);
        }
    });
    let path = if !settings.save_path.trim().is_empty() {
        settings.save_path.clone()
    } else if let Some(Saved::Written(path)) = saved {
        path.display().to_string()
    } else {
        String::new()
    };
    ui.horizontal(|ui| {
        let full = ui.available_width().max(60.0);
        let folder_enabled = !path.trim().is_empty();
        let open = ui.add_enabled_ui(folder_enabled, |ui| {
            ui.add_sized(egui::vec2(full, 24.0), egui::Button::new(Message::RenderSaveOpenFolder.text(lang)))
        });
        let open = open.inner;
        let open =
            if folder_enabled { open } else { open.on_disabled_hover_text(Message::RenderSaveNoPath.text(lang)) };
        if open.clicked() {
            *action = Some(Action::OpenSaveFolder);
        }
    });
    if !has_image {
        ui.add_space(theme::STEP);
        ui.add(
            egui::Label::new(RichText::new(Message::RenderSaveNothing.text(lang)).small().color(theme::text_dim(ui)))
                .wrap_mode(egui::TextWrapMode::Wrap),
        );
    }
    let (text, colour) = match saved {
        Some(Saved::Written(path)) => {
            (Message::RenderSavedTo.with(lang, [path.display().to_string()]), theme::text_dim(ui))
        }
        Some(Saved::Refused(reason)) => (Message::RenderSaveFailed.with(lang, [reason.clone()]), theme::danger(ui)),
        None => return,
    };
    ui.add(egui::Label::new(RichText::new(text.clone()).small().color(colour)).wrap_mode(egui::TextWrapMode::Wrap))
        .on_hover_text(text);
}

/// The materials card: the door to the window that authors what a board is drawn with (Y14).
///
/// The library is the workshop's and every scene draws with it, so the window is opened from the
/// place a person is looking at when they say "this board is wrong" — and never from the workspace
/// settings, where a workshop's look lives (ADR 0251).
fn materials_card(ui: &mut Ui, action: &mut Option<Action>, lang: text::Lang) {
    let width = ui.available_width().max(0.0);
    let button = egui::Button::new(Message::MaterialsOpen.text(lang));
    if ui.add_sized(egui::vec2(width, 24.0), button).on_hover_text(Message::MaterialsOpenHint.text(lang)).clicked() {
        *action = Some(Action::Materials);
    }
    ui.add(
        egui::Label::new(RichText::new(Message::MaterialsOpenHint.text(lang)).small().color(theme::text_dim(ui)))
            .wrap_mode(egui::TextWrapMode::Wrap),
    );
}

/// The fixed action row at the bottom of the rail (Y60): secondary Save on the left and primary
/// Render while idle or Cancel while a run is in flight. It never scrolls and is present on both tabs.
fn run_row(
    ui: &mut Ui,
    settings: &Settings,
    bounds: Bounds,
    stage: &Stage,
    has_image: bool,
    action: &mut Option<Action>,
    lang: text::Lang,
) {
    let width = ui.available_width().max(0.0);
    let gap = theme::STEP;
    let save_width = 116.0f32.min(width * 0.45);
    let primary_width = (width - save_width - gap).max(48.0);
    ui.allocate_ui_with_layout(egui::vec2(width, 32.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing.x = gap;
        let save_button = egui::Button::new(RichText::new(Message::RenderSaveButton.text(lang)).color(theme::text(ui)))
            .min_size(egui::vec2(save_width, 32.0));
        let save = ui.add_enabled(has_image, save_button);
        let save = if has_image { save } else { save.on_disabled_hover_text(Message::RenderSaveNothing.text(lang)) };
        if save.clicked() {
            *action = Some(Action::Save);
        }
        if stage.is_running() {
            let button =
                egui::Button::new(RichText::new(Message::RenderCancel.text(lang)).strong().color(theme::danger(ui)))
                    .fill(theme::panel(ui))
                    .stroke(egui::Stroke::new(1.0, theme::danger(ui)));
            if ui.add(button.min_size(egui::vec2(primary_width, 32.0))).clicked() {
                *action = Some(Action::Cancel);
            }
        } else {
            let why = settings.refusal_text(bounds, lang);
            let enabled = why.is_none();
            let button = egui::Button::new(
                RichText::new(Message::RenderStart.text(lang)).strong().size(14.0).color(theme::text(ui)),
            )
            .fill(theme::accent_fill(ui))
            .stroke(egui::Stroke::new(1.0, theme::accent(ui)));
            let response = ui.add_enabled(enabled, button.min_size(egui::vec2(primary_width, 32.0)));
            let response = if let Some(why) = why.as_deref() { response.on_disabled_hover_text(why) } else { response };
            if response.clicked() {
                *action = Some(Action::Render);
            }
        }
    });
    if !stage.is_running()
        && let Some(why) = settings.refusal_text(bounds, lang)
    {
        ui.add(
            egui::Label::new(RichText::new(why).small().color(theme::text_dim(ui))).wrap_mode(egui::TextWrapMode::Wrap),
        );
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn bounds() -> Bounds {
        Bounds {
            min_side: 16,
            max_side: 8192,
            min_samples: 1,
            max_samples: 4096,
            max_pixels: 16_000_000,
            min_bounces: 1,
            max_bounces: 2048,
            max_clamp: 1_000_000.0,
        }
    }

    fn picture(width: u32, height: u32) -> Picture {
        Picture { texture: egui::TextureId::Managed(7), width, height, frame: PictureFrame::full(width, height) }
    }

    fn run(done: u32, total: u32) -> Run {
        Run {
            width: 1920,
            height: 1080,
            done,
            total,
            elapsed: Duration::from_secs(8),
            estimate: Some(Duration::from_secs(16)),
            inputs: RenderInputs::of(&Settings::draft(), SceneTrace::default(), &model::Environment::None),
        }
    }

    /// The display centre of the first text drawn that contains `needle`.
    fn text_center(output: &egui::FullOutput, needle: &str) -> Option<egui::Pos2> {
        text_center_where(output, |text| text.contains(needle))
    }

    /// The display centre of the last text drawn that `matches`, which is how a click finds a
    /// button and not a sentence that happens to contain its word.
    fn text_center_where(output: &egui::FullOutput, matches: impl Fn(&str) -> bool) -> Option<egui::Pos2> {
        fn walk(shape: &egui::Shape, matches: &impl Fn(&str) -> bool, found: &mut Option<egui::Pos2>) {
            match shape {
                egui::Shape::Text(text) if matches(&text.galley.job.text) => {
                    *found = Some(text.pos + text.galley.size() / 2.0);
                }
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, matches, found);
                    }
                }
                _ => {}
            }
        }
        let mut found = None;
        for clipped in &output.shapes {
            walk(&clipped.shape, &matches, &mut found);
        }
        found
    }

    /// Every display centre of the text `matches`, in draw order.
    fn text_centers_where(output: &egui::FullOutput, matches: impl Fn(&str) -> bool) -> Vec<egui::Pos2> {
        fn walk(shape: &egui::Shape, matches: &impl Fn(&str) -> bool, found: &mut Vec<egui::Pos2>) {
            match shape {
                egui::Shape::Text(text) if matches(&text.galley.job.text) => {
                    found.push(text.pos + text.galley.size() / 2.0);
                }
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, matches, found);
                    }
                }
                _ => {}
            }
        }
        let mut found = Vec::new();
        for clipped in &output.shapes {
            walk(&clipped.shape, &matches, &mut found);
        }
        found
    }

    /// The display centre of the text `needle` closest in row to `y`, for a value that repeats.
    fn text_center_near(output: &egui::FullOutput, needle: &str, y: f32) -> Option<egui::Pos2> {
        fn walk(shape: &egui::Shape, needle: &str, y: f32, found: &mut Option<(f32, egui::Pos2)>) {
            match shape {
                egui::Shape::Text(text) if text.galley.job.text == needle => {
                    let at = text.pos + text.galley.size() / 2.0;
                    let distance = (at.y - y).abs();
                    if found.is_none_or(|(best, _)| distance < best) {
                        *found = Some((distance, at));
                    }
                }
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, needle, y, found);
                    }
                }
                _ => {}
            }
        }
        let mut found = None;
        for clipped in &output.shapes {
            walk(&clipped.shape, needle, y, &mut found);
        }
        found.map(|(_, at)| at)
    }

    /// One page driven frame by frame, so a test can press the buttons a person presses.
    struct PageRun {
        ctx: egui::Context,
        screen: egui::Vec2,
        settings: Settings,
        stage: Stage,
        picture: Option<Picture>,
        has_image: bool,
        denoise_available: bool,
        saved: Option<Saved>,
        mode: PictureMode,
        view: PictureView,
        draft: bool,
        cameras: Vec<CameraOption>,
        lights: Vec<LightOption>,
        regions: Vec<RegionOption>,
        region_frame: Option<FrameRect>,
        camera_selected: CameraChoice,
        camera_size: Option<model::CameraSize>,
        camera_free: bool,
        environment: model::Environment,
        trace: SceneTrace,
    }

    impl PageRun {
        fn new(stage: Stage, has_image: bool) -> Self {
            let ctx = egui::Context::default();
            ctx.all_styles_mut(|style| style.animation_time = 0.0);
            let picture = has_image.then(|| picture(64, 48));
            let cameras = vec![CameraOption {
                choice: CameraChoice::View,
                name: Message::RenderViewCameraName.text(text::Lang::En).to_owned(),
            }];
            Self {
                ctx,
                screen: egui::vec2(1400.0, 900.0),
                settings: Settings::draft(),
                stage,
                picture,
                has_image,
                denoise_available: true,
                saved: None,
                mode: PictureMode::View,
                view: PictureView::default(),
                draft: false,
                cameras,
                lights: Vec::new(),
                regions: Vec::new(),
                region_frame: None,
                camera_selected: CameraChoice::View,
                camera_size: None,
                camera_free: false,
                environment: model::Environment::None,
                trace: SceneTrace::default(),
            }
        }

        /// Draws one frame with `events` and returns the action the page asked for and what it painted.
        fn frame(&mut self, events: Vec<egui::Event>) -> (Option<Action>, egui::FullOutput) {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, self.screen);
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut action = None;
            let mut output = self.ctx.run_ui(input, |ui| {
                action = show(
                    ui,
                    Page {
                        scene: "Cabinet",
                        cameras: &self.cameras,
                        lights: &self.lights,
                        regions: &self.regions,
                        camera_settings: None,
                        region_frame: self.region_frame,
                        camera_selected: self.camera_selected,
                        camera_size: self.camera_size,
                        camera_free: self.camera_free,
                        environment: &self.environment,
                        trace: self.trace,
                        settings: &mut self.settings,
                        bounds: bounds(),
                        stage: &self.stage,
                        picture: self.picture,
                        has_image: self.has_image,
                        denoise_available: self.denoise_available,
                        saved: self.saved.as_ref(),
                        mode: self.mode,
                        view: &mut self.view,
                        draft: self.draft,
                    },
                );
            });
            // A test owns the frame's textures: the delta is taken and dropped here, not by a renderer.
            std::mem::take(&mut output.textures_delta).clear();
            (action, output)
        }

        /// Opens the collapsed Advanced header of the Setup Quality card.
        fn open_advanced(&mut self) {
            let label = Message::RenderCardAdvanced.text(crate::language(&self.ctx));
            let _ = self.click(label);
            let _ = self.frame(Vec::new());
        }

        /// Clicks the widget whose text contains `needle`, the way a pointer does: move, press, release.
        fn click(&mut self, needle: &str) -> Option<Action> {
            let (_, output) = self.frame(Vec::new());
            // A button is its whole word: "Render" must not land on the sentence "Press Render to
            // draw the scene" the empty picture draws.
            let at = text_center_where(&output, |text| text == needle)
                .or_else(|| text_center(&output, needle))
                .unwrap_or_else(|| panic!("`{needle}` is not drawn"));
            self.click_at(at)
        }

        /// Clicks a screen point with the primary button, the way a pointer does.
        fn click_at(&mut self, at: egui::Pos2) -> Option<Action> {
            let press = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![egui::Event::PointerMoved(at)]);
            self.frame(vec![press(true)]);
            self.frame(vec![press(false)]).0
        }
    }

    /// The meshes a frame painted with `texture`, which is how a picture reaches the screen.
    fn painted_with(output: &egui::FullOutput, texture: egui::TextureId) -> Vec<egui::Rect> {
        fn walk(shape: &egui::Shape, texture: egui::TextureId, out: &mut Vec<egui::Rect>) {
            match shape {
                egui::Shape::Mesh(mesh) if mesh.texture_id == texture => out.push(mesh.calc_bounds()),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, texture, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for clipped in &output.shapes {
            walk(&clipped.shape, texture, &mut out);
        }
        out
    }

    #[test]
    fn a_preset_sets_the_numbers_and_keeps_the_exposure() {
        let mut settings = Settings::draft();
        settings.exposure = 2.0;
        settings.studio = 40.0;
        settings.apply(Preset::Print);
        assert_eq!((settings.width, settings.height, settings.samples), (2480, 3508, 32));
        assert_eq!(settings.exposure, 2.0, "a preset is not an exposure");
        assert_eq!(settings.studio, 40.0, "and it is not a studio");
    }

    #[test]
    fn a_clamped_request_is_one_the_tracer_accepts() {
        let mut settings = Settings {
            width: 40_000,
            height: 40_000,
            samples: 100_000,
            exposure: 0.0,
            studio: f32::NAN,
            denoise: true,
            denoise_strength: f32::NAN,
            auto_size: false,
            temperature: f32::NAN,
            contrast: 999.0,
            ..Settings::draft()
        };
        settings.clamp(bounds());
        assert_eq!(settings.width, 8192);
        assert!(settings.height <= settings.width);
        assert!(u64::from(settings.width) * u64::from(settings.height) <= bounds().max_pixels);
        assert_eq!(settings.samples, 4096);
        assert_eq!(settings.exposure, 1.0, "a broken exposure falls back to one stop");
        assert_eq!(settings.studio, 0.0, "a broken studio falls back to none");
        assert_eq!(settings.denoise_strength, 100.0, "a broken strength falls back to the filter's own picture");

        // A tall request that fits the side cap but not the pixel cap is brought inside it.
        let mut tall = Settings { width: 8192, height: 8192, samples: 1, ..Settings::draft() };
        tall.clamp(bounds());
        assert!(u64::from(tall.width) * u64::from(tall.height) <= bounds().max_pixels, "{tall:?}");
        assert_eq!(bounds().widest(1000), 8192, "a narrow image takes the whole side cap");
        assert_eq!(bounds().widest(4000), 4000, "a wide one is bounded by the pixel cap");
    }

    #[test]
    fn the_studio_is_a_percentage_of_a_white_room_and_never_negative() {
        // A page opens with a soft studio, because a cabinet with no room around it still has a
        // workshop behind it, and the field cannot be dragged past a white room or below none.
        assert_eq!(Settings::draft().studio, 30.0);
        for (asked, kept) in [(-30.0, 0.0), (0.0, 0.0), (45.0, 45.0), (100.0, 100.0), (400.0, 100.0)] {
            let mut settings = Settings::draft();
            settings.studio = asked;
            settings.clamp(bounds());
            assert_eq!(settings.studio, kept, "{asked} percent became {}", settings.studio);
        }
        assert_eq!(MAX_STUDIO_PERCENT, 100.0, "a white room is the brightest studio the field offers");
    }

    #[test]
    fn a_render_with_a_zero_size_is_refused_and_a_destination_is_not_needed() {
        // A run draws a picture and the save writes it, so no destination can refuse a render (Y12).
        let mut settings = Settings::draft();
        assert_eq!(settings.refusal(), None, "a draft with no file chosen can still render");
        settings.width = 0;
        assert_eq!(settings.refusal(), Some(Message::RenderNeedsSize));
    }

    #[test]
    fn the_picture_zoom_keeps_going_well_past_the_old_ceiling() {
        // U167: the wheel zoom must not meet a hard wall after a few notches; sixty steps of a
        // wheel notch pass the old 32× cap by two orders of magnitude and still change the view.
        let room = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0));
        let base = egui::Rect::from_center_size(room.center(), egui::vec2(800.0, 600.0));
        let mut view = PictureView::default();
        let step = (40.0f32 * VIEW_ZOOM_PER_SCROLL_POINT).exp();
        for _ in 0..60 {
            let before = view.zoom;
            view.zoom_at(room.center(), step, base, room);
            assert!(view.zoom > before, "every step still zooms in: {} then {}", before, view.zoom);
        }
        assert!(view.zoom > 100.0, "sixty notches pass the old 32× ceiling: {}", view.zoom);
        view.fit();
        assert_eq!(view, PictureView::default());
    }

    #[test]
    fn a_picture_is_letterboxed_in_its_room_and_never_stretched() {
        // A landscape picture in a square room uses the whole width and leaves bars above and below.
        let room = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(400.0, 400.0));
        let wide = fitted(room, 1600, 800);
        assert_eq!(wide.size(), egui::vec2(400.0, 200.0), "the whole room's width, the picture's aspect");
        assert_eq!(wide.center(), room.center(), "fitted and centred, not pushed to a corner");
        // A portrait plate turns it the other way round.
        let tall = fitted(room, 800, 1600);
        assert_eq!(tall.size(), egui::vec2(200.0, 400.0));
        assert!(room.contains_rect(tall) && room.contains_rect(wide), "a picture never leaves its room");
        // The same picture in a bigger room is a bigger picture, which is the point of a room.
        let bigger = fitted(room.expand(200.0), 1600, 800);
        assert!(bigger.width() > wide.width(), "{} is not wider than {}", bigger.width(), wide.width());
    }

    #[test]
    fn the_status_row_reads_the_run_out_of_the_stage() {
        // The row is the page's own: it prints the size, the samples and the time, and it says when
        // the picture no longer matches the numbers in the rail. The file is the save's row (Y12).
        let running = readings(&run(12, 64), text::Lang::En);
        for wanted in ["1920 × 1080", "12 of 64 samples", "0:08 elapsed", "about 0:16 left"] {
            assert!(running.contains(wanted), "the row does not say {wanted}: {running}");
        }
        let done = readings(&run(64, 64), text::Lang::En);
        assert!(done.contains("64 of 64 samples"), "{done}");
        assert!(!done.contains("plate"), "a run that drew a picture wrote no file: {done}");
        // A picture of another size or sample count is not the numbers above it.
        let mut matching = Settings::draft();
        let trace = SceneTrace::default();
        let environment = model::Environment::None;
        let mut same = run(4, 4);
        same.width = matching.width;
        same.height = matching.height;
        same.total = matching.samples;
        same.inputs = RenderInputs::of(&matching, trace, &environment);
        assert!(same.is_current(&matching, trace, &environment));
        matching.samples = 256;
        assert!(!same.is_current(&matching, trace, &environment), "a plate's samples are not a draft's");
        same.inputs = RenderInputs::of(&matching, trace, &environment);
        matching.bounces += 1;
        assert!(!same.is_current(&matching, trace, &environment), "quality is part of the run's inputs");
        same.inputs = RenderInputs::of(&matching, trace, &environment);
        assert!(same.is_current(&matching, trace, &environment));
    }

    #[test]
    fn the_status_strip_stays_inside_the_page_at_both_sizes_in_both_themes_and_stages() {
        // Y59: the fixed bottom strip (progress, readings, Cancel and stale note) never leaves the
        // page at the default and minimum window sizes, in both themes and both languages.
        let label = |message: Message, lang: text::Lang| message.text(lang).to_owned();
        for screen in [egui::vec2(1280.0, 840.0), egui::vec2(640.0, 480.0)] {
            let page_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, screen);
            let strip = status_rect(page_rect);
            assert!(page_rect.contains_rect(strip), "the strip is inside {screen:?}: {strip:?}");
            for lang in [text::Lang::En, text::Lang::Ru] {
                for preference in [egui::ThemePreference::Dark, egui::ThemePreference::Light] {
                    for (stage, has_picture) in
                        [(Stage::Idle, false), (Stage::Running(run(3, 8)), true), (Stage::Done(run(8, 8)), true)]
                    {
                        let mut page = PageRun::new(stage.clone(), has_picture);
                        page.screen = screen;
                        crate::set_language(&page.ctx, lang);
                        theme::install_with(&page.ctx, preference, theme::ThemePreset::default(), None);
                        let (action, output) = page.frame(Vec::new());
                        assert!(action.is_none(), "no action from a plain frame");
                        let mut found_text = false;
                        let mut found_cancel = false;
                        fn walk(
                            shape: &egui::Shape,
                            clip: egui::Rect,
                            at: egui::Rect,
                            lang: text::Lang,
                            found_text: &mut bool,
                            found_cancel: &mut bool,
                        ) {
                            match shape {
                                egui::Shape::Text(text) => {
                                    let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                                    let words = text.galley.job.text.as_str();
                                    let readings = words.contains("samples")
                                        || words.contains("сэмпл")
                                        || words == Message::RenderViewHint.text(lang)
                                        || words == Message::RenderCameraHint.text(lang)
                                        || words == Message::RenderRegionHint.text(lang);
                                    let cancel = words == Message::RenderCancel.text(lang);
                                    if readings || cancel {
                                        assert!(
                                            at.contains_rect(rect),
                                            "`{words}` lies in the page at {at:?}: {rect:?}"
                                        );
                                        assert!(
                                            at.contains_rect(rect) && clip.contains_rect(rect),
                                            "`{words}` is clipped at {clip:?}: {rect:?}"
                                        );
                                        if cancel {
                                            *found_cancel = true;
                                        } else {
                                            *found_text = true;
                                        }
                                    }
                                }
                                egui::Shape::Vec(shapes) => {
                                    for shape in shapes {
                                        walk(shape, clip, at, lang, found_text, found_cancel);
                                    }
                                }
                                _ => {}
                            }
                        }
                        for clipped in &output.shapes {
                            walk(
                                &clipped.shape,
                                clipped.clip_rect,
                                page_rect,
                                lang,
                                &mut found_text,
                                &mut found_cancel,
                            );
                        }
                        assert!(found_text, "the strip draws its reading or hint in {stage:?} {lang:?}");
                        if stage.is_running() {
                            assert!(found_cancel, "Cancel is drawn while running in {lang:?}");
                        }
                        // The Cancel button is clickable at the narrow size too.
                        if stage.is_running() {
                            let cancel = label(Message::RenderCancel, lang);
                            let (_, output) = page.frame(Vec::new());
                            let at = text_center_where(&output, |text| text == cancel).expect("Cancel is drawn");
                            assert!(page_rect.contains(at), "Cancel is on screen: {at:?}");
                            assert_eq!(page.click_at(at), Some(Action::Cancel), "Cancel stays clickable");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_camera_free_label_is_drawn_once_during_free_orbit() {
        // Y59: the Camera section prints "Free orbit" once, beside the reset control.
        let mut page = PageRun::new(Stage::Done(run(4, 4)), true);
        page.screen = egui::vec2(1400.0, 2800.0);
        page.cameras = vec![CameraOption {
            choice: CameraChoice::View,
            name: Message::RenderViewCameraName.text(text::Lang::En).to_owned(),
        }];
        page.camera_selected = CameraChoice::View;
        page.camera_free = true;
        let (_, output) = page.frame(Vec::new());
        let wanted = Message::RenderCameraFree.text(text::Lang::En);
        let mut count = 0;
        fn walk(shape: &egui::Shape, wanted: &str, count: &mut usize) {
            match shape {
                egui::Shape::Text(text) if text.galley.job.text == wanted => *count += 1,
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, wanted, count);
                    }
                }
                _ => {}
            }
        }
        for clipped in &output.shapes {
            walk(&clipped.shape, wanted, &mut count);
        }
        assert_eq!(count, 1, "RenderCameraFree appears once during free orbit, not {count} times");
        assert!(
            text_center_where(&output, |text| text == Message::RenderCameraReset.text(text::Lang::En)).is_some(),
            "the reset control stays beside the label"
        );
    }

    #[test]
    fn frame_region_is_disabled_with_render_first_without_a_picture() {
        // Y59: Frame region needs a picture to drag over; before Render it is disabled, names the
        // reason on hover, and a click neither selects the crop area nor enters Region mode.
        for lang in [text::Lang::En, text::Lang::Ru] {
            let mut page = PageRun::new(Stage::Idle, false);
            page.screen = egui::vec2(1400.0, 2800.0);
            crate::set_language(&page.ctx, lang);
            page.ctx.all_styles_mut(|style| style.interaction.tooltip_delay = 0.0);
            let frame_region = Message::RenderAreaCrop.text(lang).to_owned();
            let (_, output) = page.frame(Vec::new());
            let at = text_center_where(&output, |text| text == frame_region).expect("Frame region is drawn");
            let _ = page.frame(vec![egui::Event::PointerMoved(at)]);
            let _ = page.frame(Vec::new());
            let (_, hovered) = page.frame(Vec::new());
            let reason = Message::RenderAreaNeedsPicture.text(lang);
            assert!(
                text_center_where(&hovered, |text| text == reason).is_some(),
                "the disabled Frame region names `{reason}` on hover"
            );
            assert_eq!(page.click_at(at), None, "a disabled Frame region click asks for nothing");
            assert_eq!(page.settings.area, RenderArea::Full, "the area stays whole scene");
            assert_eq!(page.mode, PictureMode::View, "Region mode is not entered without a picture");
        }
    }

    #[test]
    fn every_pre_render_input_marks_the_finished_picture_old() {
        // Y59: Run::is_current covers every input that needs another trace; post-render tone and
        // denoise controls stay live and do not mark the picture stale.
        let mut settings = Settings::draft();
        settings.auto_size = false;
        settings.width = 64;
        settings.height = 48;
        settings.samples = 4;
        let camera = scene::Camera::new(geom::DVec3::ZERO, 2_000.0).expect("a camera");
        let trace = SceneTrace { camera, frame: FrameStamp::default() };
        let environment = model::Environment::None;
        let inputs = RenderInputs::of(&settings, trace, &environment);
        let run =
            Run { width: 64, height: 48, done: 4, total: 4, elapsed: Duration::from_secs(1), estimate: None, inputs };
        assert!(run.is_current(&settings, trace, &environment));

        let check = |description: &str, settings: &Settings, trace: SceneTrace, environment: &model::Environment| {
            assert!(!run.is_current(settings, trace, environment), "{description} must mark the picture old");
        };
        let changed_size = Settings { width: 80, ..settings.clone() };
        check("width", &changed_size, trace, &environment);
        let changed_height = Settings { height: 60, ..settings.clone() };
        check("height", &changed_height, trace, &environment);
        let changed_samples = Settings { samples: 8, ..settings.clone() };
        check("samples", &changed_samples, trace, &environment);
        let changed_bounces = Settings { bounces: 8, ..settings.clone() };
        check("bounces", &changed_bounces, trace, &environment);
        let changed_clamp = Settings { sample_clamp: 100.0, ..settings.clone() };
        check("sample clamp", &changed_clamp, trace, &environment);
        let changed_budget = Settings { budget_seconds: 60, ..settings.clone() };
        check("time budget", &changed_budget, trace, &environment);
        let changed_neural = Settings { neural: true, ..settings.clone() };
        check("neural denoise", &changed_neural, trace, &environment);
        let changed_studio = Settings { studio: 60.0, ..settings.clone() };
        check("studio", &changed_studio, trace, &environment);
        let changed_global = Settings { global_light: true, ..settings.clone() };
        check("global light", &changed_global, trace, &environment);
        let changed_mix = Settings { light_mix: true, ..settings.clone() };
        check("light mix", &changed_mix, trace, &environment);
        let changed_area = Settings { area: RenderArea::Crop, ..settings.clone() };
        check("frame area", &changed_area, trace, &environment);
        let crop_base = Settings { area: RenderArea::Crop, ..settings.clone() };
        let crop_inputs = RenderInputs::of(&crop_base, trace, &environment);
        let changed_crop = Settings { crop_x: 1, ..crop_base.clone() };
        assert_ne!(RenderInputs::of(&changed_crop, trace, &environment), crop_inputs);
        let changed_region = Settings { area: RenderArea::Region, region: model::Id::new(7), ..settings.clone() };
        let region_inputs = RenderInputs::of(&changed_region, trace, &environment);
        assert_ne!(region_inputs, run.inputs, "a region node is part of the inputs");

        let other_camera = scene::Camera::new(geom::DVec3::new(10.0, 0.0, 0.0), 2_500.0).expect("another camera");
        check("camera", &settings, SceneTrace { camera: other_camera, frame: FrameStamp::default() }, &environment);
        let lensed = camera.with_lens(12.0, 1_200.0).expect("a lens");
        check("lens", &settings, SceneTrace { camera: lensed, frame: FrameStamp::default() }, &environment);
        let ortho = camera.with_projection(scene::Projection::Orthographic { height: 1_000.0 });
        check("projection", &settings, SceneTrace { camera: ortho, frame: FrameStamp::default() }, &environment);
        for (name, frame) in [
            ("scene revision / lights", FrameStamp { revision: 1, ..FrameStamp::default() }),
            ("visibility", FrameStamp { visibility: 1, ..FrameStamp::default() }),
            ("product", FrameStamp { product: 2, ..FrameStamp::default() }),
            ("directory", FrameStamp { directory: 1, ..FrameStamp::default() }),
            ("materials", FrameStamp { materials: 1, ..FrameStamp::default() }),
            ("interior", FrameStamp { interior: 1, ..FrameStamp::default() }),
        ] {
            check(name, &settings, SceneTrace { camera, frame }, &environment);
        }
        let hdri = model::Environment::hdri("map.hdr", units::Degrees::ZERO, 1.0).expect("an environment");
        check("environment", &settings, trace, &hdri);

        // Post-render controls re-tone or re-blend the kept picture and must not mark it old.
        let exposure = Settings { exposure: 2.0, ..settings.clone() };
        assert!(run.is_current(&exposure, trace, &environment), "exposure re-tones the kept image");
        let denoise = Settings { denoise: false, denoise_strength: 50.0, ..settings.clone() };
        assert!(run.is_current(&denoise, trace, &environment), "denoise re-blends the kept image");
        let look = Settings { contrast: 120.0, temperature: 5_000.0, ..settings.clone() };
        assert!(run.is_current(&look, trace, &environment), "the look re-tones the kept image");
    }

    #[test]
    fn the_status_row_says_when_a_pre_render_change_made_the_picture_old() {
        // Y59: the UI shows the stale note after a camera, light/frame, environment or quality
        // change, and keeps it hidden while the picture matches.
        let mut page = PageRun::new(Stage::Idle, true);
        page.screen = egui::vec2(1400.0, 1600.0);
        page.settings.auto_size = false;
        page.settings.width = 64;
        page.settings.height = 48;
        page.settings.samples = 4;
        page.picture = Some(Picture {
            texture: egui::TextureId::Managed(7),
            width: 64,
            height: 48,
            frame: PictureFrame::full(64, 48),
        });
        let note = Message::RenderPictureOlder.text(text::Lang::En);
        let inputs = RenderInputs::of(&page.settings, page.trace, &page.environment);
        page.stage = Stage::Done(Run {
            width: 64,
            height: 48,
            done: 4,
            total: 4,
            elapsed: Duration::from_secs(1),
            estimate: None,
            inputs,
        });
        let (_, output) = page.frame(Vec::new());
        assert!(text_center_where(&output, |text| text == note).is_none(), "a fresh picture has no stale note");

        let stale = |page: &mut PageRun, stale: bool| {
            let (_, output) = page.frame(Vec::new());
            let shown = text_center_where(&output, |text| text == note).is_some();
            assert_eq!(shown, stale, "the stale note should be {stale}");
        };
        page.trace.camera = scene::Camera::new(geom::DVec3::new(50.0, 0.0, 0.0), 2_500.0).expect("a camera");
        stale(&mut page, true);
        page.trace.camera = SceneTrace::default().camera;
        stale(&mut page, false);

        page.trace.frame.visibility += 1;
        stale(&mut page, true);
        page.trace.frame = FrameStamp::default();
        stale(&mut page, false);

        page.environment = model::Environment::hdri("map.hdr", units::Degrees::ZERO, 1.0).expect("an environment");
        stale(&mut page, true);
        page.environment = model::Environment::None;
        stale(&mut page, false);

        page.settings.bounces += 1;
        stale(&mut page, true);
        page.settings.bounces -= 1;
        stale(&mut page, false);

        page.settings.light_mix = true;
        stale(&mut page, true);
        page.settings.light_mix = false;
        stale(&mut page, false);

        page.settings.width = 80;
        stale(&mut page, true);
    }

    #[test]
    fn the_render_button_needs_no_destination_and_save_waits_for_a_picture() {
        // The whole clause a person feels (Y12): Render starts with nothing chosen, Save is disabled
        // until a run has an image, and once it has one the same press asks where the file goes.
        let render = Message::RenderStart.text(text::Lang::En);
        let save = Message::RenderSaveButton.text(text::Lang::En);

        let mut idle = PageRun::new(Stage::Idle, false);
        idle.screen = egui::vec2(1400.0, 2800.0);
        assert_eq!(idle.click(render), Some(Action::Render), "Render runs with no destination");
        assert_eq!(idle.click(save), None, "Save has no picture to write yet");

        let mut done = PageRun::new(Stage::Done(run(4, 4)), true);
        done.screen = egui::vec2(1400.0, 2800.0);
        done.settings.tab = RenderTab::Adjust;
        assert_eq!(done.click(save), Some(Action::Save), "a finished picture is saved where the person says");

        // A save that refused keeps the image and says why; the button is pressed again.
        done.saved = Some(Saved::Refused("the folder is gone".to_owned()));
        let (_, output) = done.frame(Vec::new());
        assert!(text_center(&output, "the folder is gone").is_some(), "the refusal is on the place");
        assert_eq!(done.click(save), Some(Action::Save), "and the image is still there to save");

        // A run in flight keeps the earlier picture savable and takes Cancel in Render's place.
        let mut running = PageRun::new(Stage::Running(run(2, 8)), true);
        running.screen = egui::vec2(1400.0, 2800.0);
        let cancel = Message::RenderCancel.text(text::Lang::En);
        assert_eq!(running.click(save), Some(Action::Save), "the picture the run replaced is still held");
        assert_eq!(running.click(cancel), Some(Action::Cancel));
    }

    #[test]
    fn the_page_paints_the_picture_letterboxed_in_its_room_at_two_window_sizes() {
        // The page takes the room the shell gives it: the picture fills it in the picture's own
        // aspect beside the rail, and a narrower window is a smaller picture, never a cropped one.
        let texture = egui::TextureId::Managed(11);
        let mut widths = Vec::new();
        for screen in [egui::vec2(1400.0, 900.0), egui::vec2(900.0, 640.0)] {
            let ctx = egui::Context::default();
            let mut settings = Settings::draft();
            let mut view = PictureView::default();
            let stage = Stage::Done(run(4, 4));
            let area = egui::Rect::from_min_size(egui::Pos2::ZERO, screen);
            let input = egui::RawInput { screen_rect: Some(area), ..Default::default() };
            let output = ctx.run_ui(input, |ui| {
                show(
                    ui,
                    Page {
                        scene: "Cabinet",
                        cameras: &[],
                        lights: &[],
                        regions: &[],
                        camera_settings: None,
                        region_frame: None,
                        camera_selected: CameraChoice::View,
                        camera_size: None,
                        camera_free: false,
                        environment: &model::Environment::None,
                        trace: SceneTrace::default(),
                        settings: &mut settings,
                        bounds: bounds(),
                        stage: &stage,
                        picture: Some(Picture {
                            texture,
                            width: 1600,
                            height: 800,
                            frame: PictureFrame::full(1600, 800),
                        }),
                        has_image: true,
                        denoise_available: true,
                        saved: None,
                        mode: PictureMode::View,
                        view: &mut view,
                        draft: false,
                    },
                );
            });
            // A test owns the frame's textures: the delta is taken and dropped here, not by a renderer.
            let mut output = output;
            std::mem::take(&mut output.textures_delta).clear();
            let painted = painted_with(&output, texture);
            assert_eq!(painted.len(), 1, "one picture is painted at {screen:?}");
            let rect = painted[0];
            let room = picture_room(area);
            let expected = fitted(picture_fit_room(room), 1600, 800);
            assert_eq!(rect.size(), expected.size(), "the picture is fitted at {screen:?}");
            assert_eq!(rect.center(), expected.center(), "and centred at {screen:?}");
            assert!(room.contains_rect(rect), "the picture is inside its room at {screen:?}");
            assert!((rect.width() / rect.height() - 2.0).abs() < 1e-3, "the picture's aspect is kept");
            widths.push(rect.width());
        }
        assert!(widths[1] < widths[0], "a narrower window is a smaller picture: {widths:?}");
    }

    #[test]
    fn the_page_draws_in_every_stage_without_a_window() {
        let stages = [
            Stage::Idle,
            Stage::Running(run(3, 8)),
            Stage::Done(run(8, 8)),
            Stage::Cancelled(run(3, 8)),
            Stage::Failed("no device".to_owned()),
        ];
        for stage in stages {
            for picture in [None, Some(picture(1920, 1080))] {
                let mut settings = Settings::draft();
                let mut view = PictureView::default();
                egui::__run_test_ui(|ui| {
                    let action = show(
                        ui,
                        Page {
                            scene: "Cabinet",
                            cameras: &[],
                            lights: &[],
                            regions: &[],
                            camera_settings: None,
                            region_frame: None,
                            camera_selected: CameraChoice::View,
                            camera_size: None,
                            camera_free: false,
                            environment: &model::Environment::None,
                            trace: SceneTrace::default(),
                            settings: &mut settings,
                            bounds: bounds(),
                            stage: &stage,
                            picture,
                            has_image: picture.is_some(),
                            denoise_available: true,
                            saved: Some(&Saved::Written("plate.png".into())),
                            mode: PictureMode::View,
                            view: &mut view,
                            draft: false,
                        },
                    );
                    assert!(action.is_none(), "nothing was pressed in {stage:?}");
                });
            }
        }
    }

    #[test]
    fn a_drag_over_the_picture_moves_it_by_default_and_turns_the_camera_only_in_camera_mode() {
        // U167: the default is a picture viewer — a drag pans the frozen image and the wheel zooms
        // it, with no camera move and no re-render. Camera mode is the extra mode that asks the
        // shell to turn the scene, and its release is its own answer so the shell redraws once.
        let mut page = PageRun::new(Stage::Done(run(4, 4)), true);
        page.picture = Some(Picture {
            texture: egui::TextureId::Managed(7),
            width: 1_200,
            height: 800,
            frame: PictureFrame::full(1_200, 800),
        });
        let start = egui::pos2(380.0, 300.0);
        let middle = egui::pos2(396.0, 311.0);
        let end = egui::pos2(414.0, 322.0);
        let press = |pressed: bool, pos: egui::Pos2| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = page.frame(vec![egui::Event::PointerMoved(start)]);
        let _ = page.frame(vec![press(true, start)]);
        let (first, _) = page.frame(vec![egui::Event::PointerMoved(middle)]);
        let (second, _) = page.frame(vec![egui::Event::PointerMoved(end)]);
        assert!(first.is_none() && second.is_none(), "the default drag asks the shell for no camera move");
        assert!(page.view.pan.x > 0.0 && page.view.pan.y > 0.0, "it moved the picture instead: {:?}", page.view.pan);
        let (released, _) = page.frame(vec![press(false, end)]);
        assert!(released.is_none(), "letting go of a picture drag starts no render");
        let (_, output) = page.frame(vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 40.0),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
            source: egui::MouseWheelSource::Wheel,
        }]);
        drop(output);
        assert!(page.view.zoom > 1.0, "the wheel zoomed the picture itself: {}", page.view.zoom);

        // Camera mode: the same drag asks to turn the camera, and release settles it.
        page.mode = PictureMode::Camera;
        page.view = PictureView::default();
        let _ = page.frame(vec![egui::Event::PointerMoved(start)]);
        let _ = page.frame(vec![press(true, start)]);
        let (first, _) = page.frame(vec![egui::Event::PointerMoved(middle)]);
        let (second, _) = page.frame(vec![egui::Event::PointerMoved(end)]);
        let turn = [first, second].into_iter().find_map(|action| match action {
            Some(Action::Camera(moving @ CameraMove::Orbit { .. })) => Some(moving),
            _ => None,
        });
        match turn {
            Some(CameraMove::Orbit { dx, dy }) => {
                assert!(dx > 0.0 && dy > 0.0, "the drag asks to turn the scene: {dx}, {dy}");
            }
            other => panic!("a camera-mode drag asked for {other:?}"),
        }
        let (released, _) = page.frame(vec![press(false, end)]);
        assert_eq!(released, Some(Action::Camera(CameraMove::Settled)), "letting go settles the camera");

        // Camera mode also gives the wheel to the render camera, not to the picture viewer (Y58).
        page.view = PictureView::default();
        let _ = page.frame(vec![egui::Event::PointerMoved(start)]);
        let (wheeled, _) = page.frame(vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 40.0),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
            source: egui::MouseWheelSource::Wheel,
        }]);
        match wheeled {
            Some(Action::Camera(CameraMove::Zoom { points })) => {
                assert!(points > 0.0, "the wheel asks the shell to zoom the render camera: {points}");
            }
            other => panic!("a camera-mode wheel asked for {other:?}"),
        }
        assert_eq!(page.view, PictureView::default(), "and the picture itself did not move");
    }

    #[test]
    fn the_toolbar_switches_modes_and_fits_or_shows_one_to_one() {
        // U167: the toolbar names the two modes and offers Fit and 1:1 for the picture itself.
        let mut page = PageRun::new(Stage::Done(run(4, 4)), true);
        page.picture = Some(Picture {
            texture: egui::TextureId::Managed(7),
            width: 1200,
            height: 800,
            frame: PictureFrame::full(1200, 800),
        });
        assert_eq!(
            page.click(Message::RenderModeCamera.text(text::Lang::En)),
            Some(Action::SetMode(PictureMode::Camera))
        );
        page.mode = PictureMode::Camera;
        assert_eq!(page.click(Message::RenderModeView.text(text::Lang::En)), Some(Action::SetMode(PictureMode::View)));
        page.mode = PictureMode::View;
        page.view.zoom = 3.0;
        page.view.pan = egui::vec2(40.0, -20.0);
        // Move away from the mode button first so its tooltip has gone, as a hand moving to Fit does.
        let _ = page.frame(vec![egui::Event::PointerMoved(egui::pos2(700.0, 700.0))]);
        assert_eq!(
            page.click(Message::RenderPreviewFit.text(text::Lang::En)),
            None,
            "Fit changes the view, not the shell action"
        );
        assert_eq!(page.view, PictureView::default(), "Fit returns to the fitted picture");
        assert_eq!(page.click(Message::RenderPreviewActual.text(text::Lang::En)), None);
        assert!(page.view.zoom > 1.0, "1:1 is a real zoom for a picture smaller than its room too: {}", page.view.zoom);
    }

    #[test]
    fn the_scene_lights_card_lists_every_light_and_switches_it_and_global_light_starts_off() {
        // The render place shows the scene's own lamps with one switch each; the built-in global
        // light is off at start, and its switch turns the atmosphere and studio rows back on.
        let mut page = PageRun::new(Stage::Done(run(4, 4)), true);
        page.screen = egui::vec2(1400.0, 2000.0);
        let sun = model::Id::new(6909).expect("a light id");
        let lamp = model::Id::new(6911).expect("a light id");
        page.lights = vec![
            LightOption {
                id: sun,
                name: "Солнце".to_owned(),
                kind: model::LightKind::Sun,
                on: true,
                blocked: false,
                mix: None,
            },
            LightOption {
                id: lamp,
                name: "Потолочный свет".to_owned(),
                kind: model::LightKind::Point,
                on: false,
                blocked: false,
                mix: None,
            },
        ];
        assert!(!page.settings.global_light, "global light starts off");
        let (_, output) = page.frame(Vec::new());
        assert!(text_center_where(&output, |text| text == "Солнце").is_some(), "the sun row is drawn");
        assert!(text_center_where(&output, |text| text == "Потолочный свет").is_some(), "the point light row is drawn");
        assert!(
            text_center_where(&output, |text| text == Message::RenderGlobalLightOff.text(text::Lang::En)).is_some(),
            "the off state is said in words"
        );
        assert_eq!(page.click("Солнце"), Some(Action::SetLight { id: sun, on: false }));
        assert_eq!(page.click("Потолочный свет"), Some(Action::SetLight { id: lamp, on: true }));
        assert_eq!(page.click(Message::RenderGlobalLight.text(text::Lang::En)), None);
        assert!(page.settings.global_light, "the global light checkbox bends the setting");
        let (_, output) = page.frame(Vec::new());
        assert!(
            text_center_where(&output, |text| text == Message::RenderGlobalLightOff.text(text::Lang::En)).is_none(),
            "the off sentence leaves with the switch"
        );
        // A light hidden with its parent cannot be switched on from here.
        page.lights[1].blocked = true;
        page.lights[1].on = false;
        assert_eq!(page.click("Потолочный свет"), None, "a blocked light row is disabled");
    }

    #[test]
    fn the_volume_section_starts_off_and_edits_the_page_settings_in_both_languages() {
        // Y72: the Volume section lives at the end of Setup's Light card, starts OFF with its fields
        // hidden, and edits only the render settings (no document revision path exists here).
        let mut page = PageRun::new(Stage::Idle, false);
        page.screen = egui::vec2(1400.0, 3200.0);
        assert!(!page.settings.volume_enabled, "the volume starts off");
        assert_eq!(page.settings.volume_density, DEFAULT_VOLUME_DENSITY);
        assert_eq!(page.settings.volume_color, [1.0; 3]);
        assert_eq!(page.settings.volume_brightness, DEFAULT_VOLUME_BRIGHTNESS_PERCENT);
        assert_eq!(page.settings.volume_anisotropy, DEFAULT_VOLUME_ANISOTROPY_PERCENT);
        assert_eq!(page.settings.volume_noise_scale, DEFAULT_VOLUME_NOISE_SCALE);
        assert_eq!(page.settings.volume_band_depth, DEFAULT_VOLUME_BAND_DEPTH_PERCENT);
        assert_eq!(page.settings.volume_falloff, DEFAULT_VOLUME_FALLOFF);
        assert!(page.settings.volume_emitters && page.settings.volume_environment, "sources start on");
        for lang in [text::Lang::En, text::Lang::Ru] {
            crate::set_language(&page.ctx, lang);
            let (_, output) = page.frame(Vec::new());
            assert!(
                text_center_where(&output, |text| text == Message::RenderVolume.text(lang)).is_some(),
                "the Volume section is drawn in {lang:?}"
            );
            assert!(
                text_center_where(&output, |text| text == Message::RenderVolumeEnable.text(lang)).is_some(),
                "the switch is visible in {lang:?}"
            );
            assert!(
                text_center_where(&output, |text| text == Message::RenderVolumeDensity.text(lang)).is_none(),
                "the fields stay hidden while off in {lang:?}"
            );
        }
        crate::set_language(&page.ctx, text::Lang::En);
        assert_eq!(page.click(Message::RenderVolumeEnable.text(text::Lang::En)), None);
        assert!(page.settings.volume_enabled, "the switch turns the volume on");
        let (_, output) = page.frame(Vec::new());
        for label in [
            Message::RenderVolumeEmitters,
            Message::RenderVolumeEnvironment,
            Message::RenderVolumeDensity,
            Message::RenderVolumeColor,
            Message::RenderVolumeBrightness,
            Message::RenderVolumeFalloff,
            Message::RenderCardAdvanced,
        ] {
            assert!(
                text_center_where(&output, |text| text == label.text(text::Lang::En)).is_some(),
                "`{label:?}` is drawn when the volume is on"
            );
        }
        crate::set_language(&page.ctx, text::Lang::Ru);
        let (_, output) = page.frame(Vec::new());
        for label in [
            Message::RenderVolumeEmitters,
            Message::RenderVolumeEnvironment,
            Message::RenderVolumeDensity,
            Message::RenderVolumeColor,
            Message::RenderVolumeBrightness,
            Message::RenderVolumeFalloff,
        ] {
            assert!(
                text_center_where(&output, |text| text == label.text(text::Lang::Ru)).is_some(),
                "the Russian `{label:?}` row is drawn"
            );
        }
        // Advanced opens the noise and anisotropy rows (the first Advanced header is the volume's).
        let (_, output) = page.frame(Vec::new());
        let label = Message::RenderCardAdvanced.text(text::Lang::Ru);
        let at = text_centers_where(&output, |text| text == label)
            .into_iter()
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .expect("the volume Advanced header is drawn");
        assert_eq!(page.click_at(at), None);
        let (_, output) = page.frame(Vec::new());
        for label in [Message::RenderVolumeNoiseScale, Message::RenderVolumeBandDepth, Message::RenderVolumeAnisotropy]
        {
            assert!(
                text_center_where(&output, |text| text == label.text(text::Lang::Ru)).is_some(),
                "the Russian advanced `{label:?}` row is drawn"
            );
        }
        // Hostile numbers clamp to the page's ranges instead of reaching the tracer.
        page.settings.volume_density = f32::NAN;
        page.settings.volume_color = [2.0, -1.0, f32::INFINITY];
        page.settings.volume_brightness = 999.0;
        page.settings.volume_anisotropy = -500.0;
        page.settings.volume_noise_scale = f32::NAN;
        page.settings.volume_band_depth = 999.0;
        page.settings.volume_falloff = 0.0;
        page.settings.clamp(bounds());
        assert_eq!(page.settings.volume_density, DEFAULT_VOLUME_DENSITY);
        assert_eq!(page.settings.volume_color, [1.0, 0.0, 1.0]);
        assert_eq!(page.settings.volume_brightness, MAX_VOLUME_BRIGHTNESS_PERCENT);
        assert_eq!(page.settings.volume_anisotropy, MIN_VOLUME_ANISOTROPY_PERCENT);
        assert_eq!(page.settings.volume_noise_scale, DEFAULT_VOLUME_NOISE_SCALE);
        assert_eq!(page.settings.volume_band_depth, MAX_VOLUME_BAND_DEPTH_PERCENT);
        assert_eq!(page.settings.volume_falloff, MIN_VOLUME_FALLOFF);
    }

    #[test]
    fn a_volume_edit_marks_a_picture_out_of_date() {
        let trace = SceneTrace::default();
        let environment = model::Environment::None;
        let mut settings = Settings::draft();
        let before = RenderInputs::of(&settings, trace, &environment);
        settings.volume_enabled = true;
        let enabled = RenderInputs::of(&settings, trace, &environment);
        assert_ne!(before, enabled, "enabling volume changes the traced inputs");
        settings.volume_density = 0.3;
        let denser = RenderInputs::of(&settings, trace, &environment);
        assert_ne!(enabled, denser, "density changes the traced inputs");
        settings.volume_color = [0.5, 0.7, 0.9];
        let tinted = RenderInputs::of(&settings, trace, &environment);
        assert_ne!(denser, tinted, "colour changes the traced inputs");
        settings.volume_brightness = 150.0;
        let brighter = RenderInputs::of(&settings, trace, &environment);
        assert_ne!(tinted, brighter, "brightness changes the traced inputs");
        settings.volume_anisotropy = 20.0;
        let forward = RenderInputs::of(&settings, trace, &environment);
        assert_ne!(brighter, forward, "anisotropy changes the traced inputs");
        settings.volume_noise_scale = 2.5;
        let coarser = RenderInputs::of(&settings, trace, &environment);
        assert_ne!(forward, coarser, "noise scale changes the traced inputs");
        settings.volume_band_depth = 40.0;
        let banded = RenderInputs::of(&settings, trace, &environment);
        assert_ne!(coarser, banded, "band depth changes the traced inputs");
        settings.volume_falloff = 9.0;
        let fading = RenderInputs::of(&settings, trace, &environment);
        assert_ne!(banded, fading, "falloff changes the traced inputs");
        settings.volume_emitters = false;
        let without_emitters = RenderInputs::of(&settings, trace, &environment);
        assert_ne!(fading, without_emitters, "emitter gate changes the traced inputs");
        settings.volume_environment = false;
        let without_environment = RenderInputs::of(&settings, trace, &environment);
        assert_ne!(without_emitters, without_environment, "environment gate changes the traced inputs");
    }

    #[test]
    fn the_light_mix_switch_and_the_scene_light_rows_edit_the_kept_mix() {
        // Y27/Y60: Multilight is the pre-render opt-in in Setup; scene lights keep their visibility
        // rows there, while the per-light on/off, strength and colour rows live in Adjust when a
        // mixed picture is kept.
        let mut page = PageRun::new(Stage::Done(run(4, 4)), true);
        page.screen = egui::vec2(1400.0, 2000.0);
        let sun = model::Id::new(6909).expect("a light id");
        let lamp = model::Id::new(6911).expect("a light id");
        page.lights = vec![
            LightOption {
                id: sun,
                name: "Солнце".to_owned(),
                kind: model::LightKind::Sun,
                on: true,
                blocked: false,
                mix: None,
            },
            LightOption {
                id: lamp,
                name: "Лампа".to_owned(),
                kind: model::LightKind::Point,
                on: true,
                blocked: false,
                mix: Some(MixOption { on: true, strength: 100.0, colour: [1.0, 0.9, 0.8] }),
            },
        ];
        assert!(!page.settings.light_mix, "the light mix starts off");
        assert_eq!(
            page.click(Message::RenderLightMix.text(text::Lang::En)),
            None,
            "the Light mix tick changes the next run's setting, not a document fact"
        );
        assert!(page.settings.light_mix, "the tick bends the render setting");
        assert_eq!(page.click("Солнце"), Some(Action::SetLight { id: sun, on: false }));

        page.settings.tab = RenderTab::Adjust;
        let (_, output) = page.frame(Vec::new());
        assert!(
            text_center_where(&output, |text| text == Message::RenderLightMixActive.text(text::Lang::En)).is_some(),
            "the Adjust card says the rows edit the kept mix, not the scene's lights"
        );
        assert_eq!(page.click("Лампа"), Some(Action::SetMixLight { id: lamp, on: false }));

        let (_, output) = page.frame(Vec::new());
        let lamp_at = text_center_where(&output, |text| text == "Лампа").expect("the mix light row");
        let field = text_center_near(&output, "100", lamp_at.y).expect("the strength field");
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let enter = || egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = page.frame(vec![egui::Event::PointerMoved(field)]);
        let _ = page.frame(vec![press(field, true)]);
        let _ = page.frame(vec![press(field, false)]);
        let _ = page.frame(vec![egui::Event::Text("40".to_owned())]);
        let action = page.frame(vec![enter()]).0;
        assert_eq!(action, Some(Action::SetMixStrength { id: lamp, percent: 40.0 }));
        assert!(matches!(action, Some(Action::SetMixStrength { .. })));
    }

    #[test]
    fn the_mix_rows_keep_inside_the_narrowest_rail_in_both_languages() {
        // Y27: a mixed light row adds the strength field and the colour well under its name; the
        // longest real name and the widest value still stay inside the 640-point window's rail.
        for screen in [egui::vec2(900.0, 640.0), egui::vec2(640.0, 480.0)] {
            for lang in [crate::Lang::En, crate::Lang::Ru] {
                let ctx = egui::Context::default();
                crate::set_language(&ctx, lang);
                let mut settings = Settings::draft();
                settings.light_mix = true;
                let mut view = PictureView::default();
                let stage = Stage::Done(run(512, 512));
                let lamp = model::Id::new(6911).expect("a light id");
                let lights = [LightOption {
                    id: lamp,
                    name: "Очень длинное имя потолочного светильника над обеденным столом".to_owned(),
                    kind: model::LightKind::Point,
                    on: true,
                    blocked: false,
                    mix: Some(MixOption { on: true, strength: MAX_MIX_STRENGTH_PERCENT, colour: [1.0, 0.5, 0.2] }),
                }];
                let cameras = [CameraOption { choice: CameraChoice::View, name: "Вид".to_owned() }];
                let area = egui::Rect::from_min_size(egui::Pos2::ZERO, screen);
                let input = egui::RawInput { screen_rect: Some(area), ..Default::default() };
                let mut output = ctx.run_ui(input, |ui| {
                    show(
                        ui,
                        Page {
                            scene: "Кухня.z3l",
                            cameras: &cameras,
                            lights: &lights,
                            regions: &[],
                            camera_settings: None,
                            region_frame: None,
                            camera_selected: CameraChoice::View,
                            camera_size: None,
                            camera_free: false,
                            environment: &model::Environment::None,
                            trace: SceneTrace::default(),
                            settings: &mut settings,
                            bounds: bounds(),
                            stage: &stage,
                            picture: None,
                            has_image: false,
                            denoise_available: true,
                            saved: None,
                            mode: PictureMode::View,
                            view: &mut view,
                            draft: false,
                        },
                    );
                });
                output.textures_delta.clear();
                let mut right = f32::MIN;
                fn walk(shape: &egui::Shape, right: &mut f32) {
                    match shape {
                        egui::Shape::Text(text) => *right = right.max(text.pos.x + text.galley.size().x),
                        egui::Shape::Rect(rect) => *right = right.max(rect.rect.right()),
                        egui::Shape::Vec(shapes) => {
                            for shape in shapes {
                                walk(shape, right);
                            }
                        }
                        _ => {}
                    }
                }
                for clipped in &output.shapes {
                    walk(&clipped.shape, &mut right);
                }
                assert!(right <= screen.x + 0.5, "mix row painted to {right} past {} in {lang:?}", screen.x);
            }
        }
    }

    #[test]
    fn the_render_frame_maps_between_frame_pixels_and_the_shown_picture() {
        // Y44: the area frame is in frame pixels and the picture occupies points in the room; the
        // mapping clips to what the picture covers and maps a drag back into frame pixels.
        let picture = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(480.0, 360.0));
        let coverage = PictureFrame::full(64, 48);
        let area = FrameRect { x: 16, y: 8, width: 32, height: 24 };
        let screen = frame_to_screen(picture, coverage, area).expect("the area maps inside the picture");
        assert!((screen.left() - 130.0).abs() < 1.0e-4, "{screen:?}");
        assert!((screen.top() - 80.0).abs() < 1.0e-4, "{screen:?}");
        assert!((screen.width() - 240.0).abs() < 1.0e-4, "{screen:?}");
        assert!((screen.height() - 180.0).abs() < 1.0e-4, "{screen:?}");
        assert_eq!(
            frame_to_screen(picture, coverage, FrameRect { x: 64, y: 0, width: 4, height: 4 }),
            None,
            "an area past the frame edge has no screen rectangle"
        );

        // A cropped picture covers its own frame rectangle; the matching area fills the picture.
        let crop = PictureFrame { x: 16, y: 8, width: 32, height: 24, frame_width: 64, frame_height: 48 };
        let crop_picture = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 240.0));
        let whole = frame_to_screen(crop_picture, crop, FrameRect { x: 16, y: 8, width: 32, height: 24 })
            .expect("the crop covers the picture");
        assert_eq!(whole, crop_picture);
        let sub = drag_frame_rect(crop_picture, crop, egui::pos2(0.0, 0.0), egui::pos2(320.0, 240.0), 64, 48, 16)
            .expect("a drag inside the crop maps");
        assert_eq!(sub, FrameRect { x: 16, y: 8, width: 32, height: 24 });

        // A quarter-to-three-quarters drag on the full picture is 32 x 24 at 16, 12.
        let rect = drag_frame_rect(picture, coverage, egui::pos2(130.0, 110.0), egui::pos2(370.0, 290.0), 64, 48, 16)
            .expect("the drag maps");
        assert_eq!(rect, FrameRect { x: 16, y: 12, width: 32, height: 24 });
        // A tiny drag keeps the tracer's minimum side; a drag past the picture clamps to the frame.
        let tiny = drag_frame_rect(picture, coverage, egui::pos2(200.0, 200.0), egui::pos2(201.0, 201.0), 64, 48, 16)
            .expect("the tiny drag maps");
        assert!(tiny.width >= 16 && tiny.height >= 16, "{tiny:?}");
        let edge =
            drag_frame_rect(picture, coverage, egui::pos2(-100.0, -100.0), egui::pos2(1000.0, 1000.0), 64, 48, 16)
                .expect("the edge drag maps");
        assert_eq!(edge, FrameRect { x: 0, y: 0, width: 64, height: 48 });

        // The settings setter writes the same four fields the Frame card edits; Region follows the
        // shell's projected rectangle and Full draws no frame.
        let mut settings = Settings::draft();
        settings.width = 64;
        settings.height = 48;
        settings.set_crop_rect(rect);
        assert_eq!(settings.area, RenderArea::Crop);
        assert_eq!((settings.crop_x, settings.crop_y, settings.crop_width, settings.crop_height), (16, 12, 32, 24));
        assert_eq!(settings.area_rect(None), Some(rect));
        settings.area = RenderArea::Region;
        let around = FrameRect { x: 2, y: 4, width: 20, height: 10 };
        assert_eq!(settings.area_rect(Some(around)), Some(around));
        assert_eq!(settings.area_rect(None), None, "a region with no node has no frame");
        settings.area = RenderArea::Full;
        assert_eq!(settings.area_rect(Some(around)), None);
    }

    #[test]
    fn the_region_tool_drags_a_crop_rectangle_and_the_fields_stay_synchronized() {
        // Y44: a primary drag in Region mode writes the crop fields live; Escape mid-drag restores
        // the previous area, and a second Escape leaves the mode.
        let texture = egui::TextureId::Managed(7);
        let mut page = PageRun::new(Stage::Done(run(4, 4)), true);
        page.settings.width = 64;
        page.settings.height = 48;
        page.settings.samples = 4;
        page.settings.auto_size = false;
        assert_eq!(
            page.click(Message::RenderModeRegion.text(text::Lang::En)),
            Some(Action::SetMode(PictureMode::Region))
        );
        page.mode = PictureMode::Region;
        let (_, output) = page.frame(Vec::new());
        let picture_rect = painted_with(&output, texture).into_iter().next().expect("the picture is painted");
        let press = |pressed: bool, pos: egui::Pos2| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let start = egui::pos2(
            picture_rect.left() + picture_rect.width() * 0.25,
            picture_rect.top() + picture_rect.height() * 0.25,
        );
        let middle = picture_rect.center();
        let end = egui::pos2(
            picture_rect.left() + picture_rect.width() * 0.75,
            picture_rect.top() + picture_rect.height() * 0.75,
        );
        let _ = page.frame(vec![egui::Event::PointerMoved(start)]);
        let _ = page.frame(vec![press(true, start)]);
        let _ = page.frame(vec![egui::Event::PointerMoved(middle)]);
        assert_eq!(page.settings.area, RenderArea::Crop, "the drag selects the crop area live");
        assert!(
            page.settings.crop_width >= 16 && page.settings.crop_height >= 16,
            "the live drag keeps the minimum side"
        );
        let _ = page.frame(vec![egui::Event::PointerMoved(end)]);
        assert_eq!(
            (page.settings.crop_x, page.settings.crop_y, page.settings.crop_width, page.settings.crop_height),
            (16, 12, 32, 24),
            "a quarter-to-three-quarters drag on 64 x 48 is 32 x 24 at 16, 12"
        );
        let _ = page.frame(vec![press(false, end)]);
        assert!(page.view.drag.is_none(), "letting go ends the drag");

        // A typed crop uses the same settings the frame maps: the full frame fills the picture.
        page.settings.set_crop_rect(FrameRect { x: 0, y: 0, width: 64, height: 48 });
        let drawn = page.settings.area_rect(None).expect("a crop area");
        let screen = frame_to_screen(picture_rect, PictureFrame::full(64, 48), drawn).expect("maps");
        assert_eq!(screen, picture_rect);

        // Start a second drag from a known crop, then cancel it with Escape before letting go.
        let previous = FrameRect { x: 4, y: 3, width: 32, height: 24 };
        page.settings.set_crop_rect(previous);
        let _ = page.frame(vec![egui::Event::PointerMoved(start)]);
        let _ = page.frame(vec![press(true, start)]);
        let _ = page.frame(vec![egui::Event::PointerMoved(end)]);
        assert_ne!(
            (page.settings.crop_x, page.settings.crop_y, page.settings.crop_width, page.settings.crop_height),
            (previous.x, previous.y, previous.width, previous.height)
        );
        let escape = || egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let (action, _) = page.frame(vec![escape()]);
        assert_eq!(action, None, "Escape cancels the drag and keeps Region mode");
        assert_eq!(page.settings.area, RenderArea::Crop);
        assert_eq!(
            (page.settings.crop_x, page.settings.crop_y, page.settings.crop_width, page.settings.crop_height),
            (previous.x, previous.y, previous.width, previous.height),
            "the cancelled drag restored the crop before it"
        );
        let _ = page.frame(vec![press(false, start)]);
        assert!(page.view.drag.is_none());
        let (action, _) = page.frame(vec![escape()]);
        assert_eq!(action, Some(Action::SetMode(PictureMode::View)), "the next Escape leaves Region mode");

        // With no picture there is nothing to drag over, so the Region button is disabled.
        let mut idle = PageRun::new(Stage::Idle, false);
        assert_eq!(idle.click(Message::RenderModeRegion.text(text::Lang::En)), None);
    }

    #[test]
    fn the_render_area_frame_dims_the_outside_and_outlines_the_chosen_rectangle() {
        // Y44: the frame overlay paints the chosen rectangle with four outside dim fills and a
        // casing + guide stroke, and draws nothing when the area is outside the picture.
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let paint = |area: FrameRect| -> (usize, usize) {
            let mut output = ctx.run_ui(input.clone(), |ui| {
                let painter = ui.painter().with_clip_rect(screen);
                let picture = egui::Rect::from_min_size(egui::pos2(20.0, 30.0), egui::vec2(320.0, 240.0));
                paint_render_area(ui, &painter, picture, PictureFrame::full(64, 48), area);
            });
            output.textures_delta.clear();
            let mut filled = 0;
            let mut stroked = 0;
            fn walk(shape: &egui::Shape, filled: &mut usize, stroked: &mut usize) {
                match shape {
                    egui::Shape::Rect(rect) => {
                        if rect.fill.a() > 0 {
                            *filled += 1;
                        }
                        if rect.stroke.width > 0.0 {
                            *stroked += 1;
                        }
                    }
                    egui::Shape::Vec(shapes) => {
                        for shape in shapes {
                            walk(shape, filled, stroked);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &output.shapes {
                walk(&clipped.shape, &mut filled, &mut stroked);
            }
            (filled, stroked)
        };
        let (filled, stroked) = paint(FrameRect { x: 16, y: 12, width: 32, height: 24 });
        assert_eq!(filled, 4, "the four sides outside the area are dimmed");
        assert_eq!(stroked, 2, "the area edge has a casing and the guide stroke");
        let (filled, stroked) = paint(FrameRect { x: 64, y: 0, width: 8, height: 8 });
        assert_eq!((filled, stroked), (0, 0), "an area outside the picture draws no frame");
    }

    #[test]
    fn the_frame_area_offers_whole_scene_and_drawn_region_without_numbers_or_node_picker() {
        // Y50: the area controls sit at the top, the selector offers Whole scene / Frame region, and
        // choosing the region arms the picture drag; typed crop coordinates and the node dropdown are gone.
        // Y59: a picture is present, because Frame region is disabled before the first render.
        let mut page = PageRun::new(Stage::Done(run(4, 4)), true);
        page.screen = egui::vec2(1400.0, 1600.0);
        page.regions = vec![
            RegionOption { id: model::Id::new(7).expect("a node id"), name: "Door".to_owned() },
            RegionOption { id: model::Id::new(8).expect("a node id"), name: "Left group".to_owned() },
        ];
        page.settings.width = 64;
        page.settings.height = 48;
        page.settings.samples = 4;
        page.settings.auto_size = false;
        let (_, output) = page.frame(Vec::new());
        assert!(text_center_where(&output, |text| text == Message::RenderArea.text(text::Lang::En)).is_some());
        assert!(
            text_center_where(&output, |text| text == Message::RenderAreaFull.text(text::Lang::En)).is_some(),
            "the whole scene option is on top"
        );
        assert!(
            text_center_where(&output, |text| text == Message::RenderAreaCrop.text(text::Lang::En)).is_some(),
            "the drawn frame region option is beside it"
        );
        assert!(text_center_where(&output, |text| text == "X").is_none(), "no typed crop X field");
        assert!(
            text_center_where(&output, |text| text == Message::RenderRegion.text(text::Lang::En)).is_none(),
            "no node picker row"
        );
        assert_eq!(
            page.click(Message::RenderAreaCrop.text(text::Lang::En)),
            Some(Action::SetMode(PictureMode::Region)),
            "choosing the region arms the drag over the picture"
        );
        assert_eq!(page.settings.area, RenderArea::Crop);
        assert_eq!(page.settings.crop_width, 64, "the first region is the whole frame before the drag");
        assert_eq!(page.click(Message::RenderAreaFull.text(text::Lang::En)), None);
        assert_eq!(page.settings.area, RenderArea::Full);
    }

    #[test]
    fn the_scene_lights_card_says_when_the_scene_has_no_lights() {
        let mut page = PageRun::new(Stage::Done(run(4, 4)), true);
        page.screen = egui::vec2(1400.0, 2000.0);
        let (_, output) = page.frame(Vec::new());
        assert!(
            text_center_where(&output, |text| text == Message::RenderSceneLightsEmpty.text(text::Lang::En)).is_some(),
            "an empty scene says it has no lights"
        );
    }

    #[test]
    fn the_camera_selector_lists_the_scene_cameras_and_asks_for_the_chosen_one() {
        // U167: with several cameras in the scene the render place chooses which one the picture is
        // from, without touching the document's active camera; the options carry the camera ids.
        let mut page = PageRun::new(Stage::Done(run(4, 4)), true);
        let first = model::Id::new(2).expect("a camera id");
        let second = model::Id::new(5).expect("a camera id");
        page.cameras = vec![
            CameraOption { choice: CameraChoice::Camera(first), name: "Front".to_owned() },
            CameraOption { choice: CameraChoice::Camera(second), name: "Detail".to_owned() },
            CameraOption {
                choice: CameraChoice::View,
                name: Message::RenderViewCameraName.text(text::Lang::En).to_owned(),
            },
        ];
        page.camera_selected = CameraChoice::Camera(first);
        // Open the combo and pick the second camera.
        assert_eq!(page.click("Front"), None, "opening the selector asks for nothing yet");
        assert_eq!(page.click("Detail"), Some(Action::ChooseCamera(CameraChoice::Camera(second))));
        // The shell applies the choice; the selector now shows the new camera's name on its face.
        page.camera_selected = CameraChoice::Camera(second);
        let (_, output) = page.frame(Vec::new());
        assert!(text_center(&output, "Detail").is_some(), "the selector keeps the chosen name on its face");
        assert!(text_center(&output, "Front").is_none(), "and the old one is no longer the face");
    }

    #[test]
    fn every_preset_fits_the_bounds_and_the_selector_names_the_one_in_force() {
        // U167: the ready sizes are the window draft, the screen resolutions and the 300 dpi plates;
        // every one must be a size the tracer accepts, and the selector matches the numbers in force.
        let mut settings = Settings::draft();
        assert_eq!(Preset::matching(&settings), Some(Preset::Draft), "the draft follows the window");
        for preset in Preset::ALL {
            let (width, height) = preset.values();
            let limits = bounds();
            assert!((limits.min_side..=limits.max_side).contains(&width), "{preset:?} width");
            assert!((limits.min_side..=limits.max_side).contains(&height), "{preset:?} height");
            assert!(u64::from(width) * u64::from(height) <= limits.max_pixels, "{preset:?} pixels");
        }
        settings.apply(Preset::Screen4k);
        assert_eq!(
            (settings.width, settings.height, settings.samples),
            (3840, 2160, 32),
            "size preset leaves quality samples alone"
        );
        assert_eq!(Preset::matching(&settings), Some(Preset::Screen4k));
        settings.apply(Preset::Print);
        assert_eq!(Preset::matching(&settings), Some(Preset::Print));
        settings.apply(Preset::Photo10x15);
        assert_eq!((settings.width, settings.height), (1181, 1772));
        settings.samples = 17;
        assert_eq!(Preset::matching(&settings), Some(Preset::Photo10x15), "editing quality leaves the size preset");
        settings.width = 1000;
        assert_eq!(Preset::matching(&settings), None, "edited size numbers are the person's own size");
    }

    #[test]
    fn the_camera_size_row_asks_the_shell_for_the_chosen_cameras_frame() {
        // U167: the chosen scene camera's frame is one press away and the view choice has none.
        let frame = model::CameraSize::new(2560, 1440).expect("a frame");
        let mut page = PageRun::new(Stage::Done(run(4, 4)), true);
        page.camera_size = Some(frame);
        let label = Message::RenderCameraSize.with(text::Lang::En, ["2560", "1440"]);
        assert_eq!(page.click(&label), Some(Action::UseCameraSize(frame)));
        page.camera_size = None;
        let none = Message::RenderCameraSizeNone.text(text::Lang::En);
        assert_eq!(page.click(none), None, "the view choice has no frame to reset to");
    }

    #[test]
    fn escape_leaves_camera_mode_before_it_leaves_the_place() {
        let mut page = PageRun::new(Stage::Done(run(4, 4)), true);
        page.mode = PictureMode::Camera;
        let _ = page.frame(Vec::new());
        let (action, _) = page.frame(vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert_eq!(action, Some(Action::SetMode(PictureMode::View)), "Escape ends camera mode first");
        page.mode = PictureMode::View;
        let (action, _) = page.frame(vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert_eq!(action, Some(Action::Close), "a second Escape leaves the place");
    }

    #[test]
    fn the_denoise_tick_and_its_strength_are_live_controls_of_the_light_card() {
        // Y23: the strength is one shared Scrub row under the Denoise tick, with % outside, range
        // 0..=100, a live commit, and disabled with a reason while the tick is off — the same rows
        // in the same order on both sides of the tick.
        let mut page = PageRun::new(Stage::Done(run(4, 4)), true);
        page.screen = egui::vec2(1400.0, 2800.0);
        page.settings.tab = RenderTab::Adjust;
        let denoise = Message::RenderDenoise.text(text::Lang::En);
        let strength_label = Message::RenderDenoiseStrength.text(text::Lang::En);
        let reason = Message::RenderDenoiseOff.text(text::Lang::En);
        let (_, output) = page.frame(Vec::new());
        let strength_at = text_center_where(&output, |text| text == strength_label).expect("the strength row is drawn");
        let field = text_center_near(&output, "100", strength_at.y).expect("the field starts at 100 percent");
        assert_eq!(page.settings.denoise_strength, 100.0);

        // Click the field, type 40 and press Enter: the shared field commits the number.
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let enter = || egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let type_into = |page: &mut PageRun, field: egui::Pos2, text: &str| {
            let _ = page.frame(vec![egui::Event::PointerMoved(field)]);
            let _ = page.frame(vec![press(field, true)]);
            let _ = page.frame(vec![press(field, false)]);
            let _ = page.frame(vec![egui::Event::Text(text.to_owned())]);
            let _ = page.frame(vec![enter()]);
        };
        type_into(&mut page, field, "40");
        assert_eq!(page.settings.denoise_strength, 40.0, "the typed number is the strength");

        // A value past the end clamps to 100.
        let (_, output) = page.frame(Vec::new());
        let field = text_center_where(&output, |text| text == "40").expect("the field shows the typed number");
        type_into(&mut page, field, "150");
        assert_eq!(page.settings.denoise_strength, 100.0, "a value past 100 clamps to 100");

        // The tick turns the filter off; the strength row stays in place, takes no number, and says
        // why on a hover.
        let (_, output) = page.frame(Vec::new());
        let tick = text_center_where(&output, |text| text == denoise).expect("the Denoise tick is drawn");
        let _ = page.frame(vec![egui::Event::PointerMoved(tick)]);
        let _ = page.frame(vec![press(tick, true)]);
        let _ = page.frame(vec![press(tick, false)]);
        assert!(!page.settings.denoise, "the tick turns Denoise off");
        let (_, output) = page.frame(Vec::new());
        let strength_at =
            text_center_where(&output, |text| text == strength_label).expect("the strength label stays while off");
        let field = text_center_near(&output, "100", strength_at.y).expect("the strength row stays while off");
        assert!(text_center(&output, strength_label).is_some(), "and keeps its label");
        type_into(&mut page, field, "20");
        assert_eq!(page.settings.denoise_strength, 100.0, "a disabled field takes no number");
        let (_, output) = page.frame(Vec::new());
        assert!(text_center(&output, reason).is_some(), "the disabled field says why it cannot be set");

        // Both end points of the field's range are clamped in Settings::clamp too.
        let mut settings = Settings::draft();
        settings.denoise_strength = 150.0;
        settings.clamp(bounds());
        assert_eq!(settings.denoise_strength, 100.0);
        settings.denoise_strength = -5.0;
        settings.clamp(bounds());
        assert_eq!(settings.denoise_strength, 0.0);
        settings.denoise_strength = 40.0;
        settings.apply(Preset::Print);
        assert_eq!(settings.denoise_strength, 40.0, "a preset keeps the strength");
    }

    #[test]
    fn the_bounces_and_clamp_rows_are_in_the_frame_card_and_clamp_their_ranges() {
        let mut page = PageRun::new(Stage::Idle, false);
        page.screen = egui::vec2(1400.0, 5000.0);
        assert_eq!(page.settings.bounces, 12, "a render opens at the reference profile's depth");
        assert_eq!(page.settings.sample_clamp, 0.0, "and no firefly clamp");
        let bounces_label = Message::RenderBounces.text(text::Lang::En);
        let clamp_label = Message::RenderClamp.text(text::Lang::En);
        page.open_advanced();
        let (_, output) = page.frame(Vec::new());
        let bounces_at = text_center_where(&output, |text| text == bounces_label).expect("the bounces row is drawn");
        let _ = text_center_near(&output, "12", bounces_at.y).expect("the bounce limit starts at 12");
        let clamp_at = text_center_where(&output, |text| text == clamp_label).expect("the clamp row is drawn");
        let _ = text_center_near(&output, "0", clamp_at.y).expect("the sample clamp starts off");
        let bounces_field = text_center_near(&output, "12", bounces_at.y).expect("the field");
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let enter = || egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let type_into = |page: &mut PageRun, field: egui::Pos2, text: &str| {
            let _ = page.frame(vec![egui::Event::PointerMoved(field)]);
            let _ = page.frame(vec![press(field, true)]);
            let _ = page.frame(vec![press(field, false)]);
            let _ = page.frame(vec![egui::Event::Text(text.to_owned())]);
            let _ = page.frame(vec![enter()]);
        };
        type_into(&mut page, bounces_field, "7");
        assert_eq!(page.settings.bounces, 7, "the typed bounce limit is kept");
        let (_, output) = page.frame(Vec::new());
        let clamp_at = text_center_where(&output, |text| text == clamp_label).expect("the clamp label stays");
        let clamp_field = text_center_near(&output, "0", clamp_at.y).expect("the clamp field");
        type_into(&mut page, clamp_field, "25");
        assert_eq!(page.settings.sample_clamp, 25.0, "the typed clamp is kept");
        let mut settings = Settings::draft();
        settings.bounces = 0;
        settings.sample_clamp = 2_000_000.0;
        settings.clamp(bounds());
        assert_eq!(settings.bounces, 1, "bounces clamp to the tracer's floor");
        assert_eq!(settings.sample_clamp, 1_000_000.0, "the clamp clamps to the tracer's cap");
        settings.bounces = 5000;
        settings.clamp(bounds());
        assert_eq!(settings.bounces, 2048, "and to its ceiling");
    }

    #[test]
    fn the_performance_mode_row_replaces_gpu_load_in_advanced_and_offers_three_modes() {
        // Y68: the removed GPU load percent setting is replaced by explicit preview performance
        // modes in both languages. The selector lives under Advanced, defaults to Balanced and
        // switching a mode changes view state only.
        let mut page = PageRun::new(Stage::Idle, false);
        page.screen = egui::vec2(1400.0, 4000.0);
        assert_eq!(page.settings.performance, PerformanceMode::Balanced, "a render opens Balanced");
        page.open_advanced();
        let (_, output) = page.frame(Vec::new());
        for removed in ["GPU load", "Нагрузка GPU"] {
            assert!(
                text_center_where(&output, |text| text == removed).is_none(),
                "the removed GPU load row is not drawn"
            );
        }
        let label = Message::RenderPerformanceMode.text(text::Lang::En);
        assert!(text_center_where(&output, |text| text == label).is_some(), "the performance row is drawn");
        let selected = Message::RenderPerformanceBalanced.text(text::Lang::En);
        assert!(text_center(&output, selected).is_some(), "the default Balanced mode is readable");
        // Open the selector and choose Maximum; the draft holds it in place and for the next frame.
        assert_eq!(page.click(selected), None);
        let maximum = Message::RenderPerformanceMaximum.text(text::Lang::En);
        assert_eq!(page.click(maximum), None);
        assert_eq!(page.settings.performance, PerformanceMode::Maximum);
        let (_, output) = page.frame(Vec::new());
        assert!(text_center(&output, maximum).is_some(), "the chosen mode stays on the row");
        // Russian labels are both present in the table for the same control.
        for mode in PerformanceMode::ALL {
            assert!(!mode.label().text(text::Lang::Ru).is_empty());
            assert!(!mode.hint().text(text::Lang::Ru).is_empty());
        }
        // A preset keeps the workspace performance choice.
        let mut settings = Settings::draft();
        settings.performance = PerformanceMode::Interactive;
        settings.apply(Preset::Print);
        assert_eq!(settings.performance, PerformanceMode::Interactive);
    }

    #[test]
    fn the_time_budget_field_is_beside_the_samples_and_clamps_its_range() {
        // Y21: one Scrub row beside Samples in the Frame card, unit s outside, 0..=3600, default 0,
        // typed into the shared field and clamped in Settings::clamp.
        let mut page = PageRun::new(Stage::Idle, false);
        page.screen = egui::vec2(1400.0, 2800.0);
        assert_eq!(page.settings.budget_seconds, 0, "a draft opens with no time limit");
        let label = Message::RenderTimeBudget.text(text::Lang::En);
        page.open_advanced();
        let (_, output) = page.frame(Vec::new());
        let at = text_center_where(&output, |text| text == label).expect("the time budget row is drawn");
        let field = text_center_near(&output, "0", at.y).expect("the budget field starts at zero");
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let enter = || egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let type_into = |page: &mut PageRun, field: egui::Pos2, text: &str| {
            let _ = page.frame(vec![egui::Event::PointerMoved(field)]);
            let _ = page.frame(vec![press(field, true)]);
            let _ = page.frame(vec![press(field, false)]);
            let _ = page.frame(vec![egui::Event::Text(text.to_owned())]);
            let _ = page.frame(vec![enter()]);
        };
        type_into(&mut page, field, "12");
        assert_eq!(page.settings.budget_seconds, 12, "the typed seconds are the budget");
        let (_, output) = page.frame(Vec::new());
        let label_at = text_center_where(&output, |text| text == label).expect("the label stays");
        let field = text_center_near(&output, "12", label_at.y).expect("the field shows the typed budget");
        type_into(&mut page, field, "99999");
        assert_eq!(
            page.settings.budget_seconds, MAX_TIME_BUDGET_SECONDS,
            "a value past the cap clamps to the page's bound"
        );
        let mut settings = Settings::draft();
        settings.budget_seconds = u32::MAX;
        settings.clamp(bounds());
        assert_eq!(settings.budget_seconds, MAX_TIME_BUDGET_SECONDS);
        assert_eq!(settings.budget_seconds, 3600, "the cap is one hour of tracing");
        // A preset keeps the budget.
        settings.budget_seconds = 30;
        settings.apply(Preset::Print);
        assert_eq!(settings.budget_seconds, 30, "a preset is not a time budget");
    }

    #[test]
    fn the_learned_denoise_switch_is_one_row_of_the_light_card_and_takes_no_edit_while_off() {
        // Y20: one checkbox row under Denoise, off by default, turned on by a press and disabled with
        // a reason while Denoise is off; the rows and their order stay the same in both states.
        let mut page = PageRun::new(Stage::Done(run(4, 4)), true);
        page.screen = egui::vec2(1400.0, 5000.0);
        assert!(!page.settings.neural, "the learned filter opens off");
        let label = Message::RenderNeural.text(text::Lang::En);
        let reason = Message::RenderNeuralOff.text(text::Lang::En);
        let next = Message::RenderNeuralNext.text(text::Lang::En);
        page.open_advanced();
        let (_, output) = page.frame(Vec::new());
        let at = text_center_where(&output, |text| text == label).expect("the learned switch is drawn");
        let next_at = text_center(&output, next).expect("the next-render note is drawn in the switch's row");
        assert!((next_at.y - at.y).abs() < 2.0, "the note stays on the switch's own row");
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = page.frame(vec![egui::Event::PointerMoved(at)]);
        let _ = page.frame(vec![press(at, true)]);
        let _ = page.frame(vec![press(at, false)]);
        assert!(page.settings.neural, "the switch turns the learned filter on");
        // Turn Denoise off: the learned row stays in place, takes no press and says why.
        page.settings.denoise = false;
        assert_eq!(page.frame(Vec::new()).0, None);
        page.settings.neural = false;
        let (_, output) = page.frame(Vec::new());
        let at = text_center_where(&output, |text| text == label).expect("the learned row stays while off");
        assert!(text_center(&output, next).is_some(), "and the next-render note stays with it");
        assert!(text_center(&output, next).is_some(), "and the next-render note stays with it");
        let _ = page.frame(vec![egui::Event::PointerMoved(at)]);
        let _ = page.frame(vec![press(at, true)]);
        let _ = page.frame(vec![press(at, false)]);
        assert!(!page.settings.neural, "a disabled learned switch takes no press");
        let (_, output) = page.frame(Vec::new());
        assert!(text_center(&output, reason).is_some(), "the disabled learned switch says why");
        // A preset keeps the switch.
        let mut settings = Settings::draft();
        settings.neural = true;
        settings.apply(Preset::Print);
        assert!(settings.neural, "a preset keeps the learned filter");
    }

    #[test]
    fn the_look_card_drives_the_curve_and_its_numbers() {
        // Y22: one Look card with a curve selector and Scrub rows, neutral by default, bounded by
        // the page and live in the page's own settings.
        let mut page = PageRun::new(Stage::Done(run(4, 4)), true);
        page.screen = egui::vec2(1400.0, 2800.0);
        page.settings.tab = RenderTab::Adjust;
        assert!(page.settings.look_is_neutral(), "the page opens on today's picture");
        let (_, output) = page.frame(Vec::new());
        let label = Message::RenderLookTemperature.text(text::Lang::En);
        assert!(text_center(&output, label).is_some(), "the Temperature row is drawn");
        let field = text_center(&output, "6500").expect("the temperature field starts at 6500 K");
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let enter = || egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let type_into = |page: &mut PageRun, field: egui::Pos2, text: &str| {
            let _ = page.frame(vec![egui::Event::PointerMoved(field)]);
            let _ = page.frame(vec![press(field, true)]);
            let _ = page.frame(vec![press(field, false)]);
            let _ = page.frame(vec![egui::Event::Text(text.to_owned())]);
            let _ = page.frame(vec![enter()]);
        };
        type_into(&mut page, field, "9000");
        assert_eq!(page.settings.temperature, 9000.0, "the typed temperature is the setting");
        assert!(!page.settings.look_is_neutral(), "a moved look is not neutral");
        // A value past the end clamps to the page's bound.
        let (_, output) = page.frame(Vec::new());
        let field = text_center(&output, "9000").expect("the field shows the typed number");
        type_into(&mut page, field, "99999");
        assert_eq!(page.settings.temperature, MAX_TEMPERATURE, "a past-range temperature clamps");
        // The curve selector switches from the ACES fit to the AgX-like curve.
        let (_, output) = page.frame(Vec::new());
        let combo = text_center_where(&output, |text| text == "Filmic").expect("the curve selector is drawn");
        let _ = page.frame(vec![egui::Event::PointerMoved(combo)]);
        let _ = page.frame(vec![press(combo, true)]);
        let _ = page.frame(vec![press(combo, false)]);
        let (_, output) = page.frame(Vec::new());
        let agx = text_center_where(&output, |text| text == "AgX").expect("AgX is offered");
        let _ = page.frame(vec![egui::Event::PointerMoved(agx)]);
        let _ = page.frame(vec![press(agx, true)]);
        let _ = page.frame(vec![press(agx, false)]);
        assert_eq!(page.settings.look_curve, LookCurve::Agx, "the curve selector sets the curve");
        // Every look number clamps in Settings::clamp, and the defaults stay neutral.
        let mut settings = Settings::draft();
        settings.temperature = f32::NAN;
        settings.tint = -900.0;
        settings.glare = 900.0;
        settings.glare_threshold = -1.0;
        settings.glare_radius = 0.0;
        settings.contrast = 1.0;
        settings.saturation = 900.0;
        settings.vignette = 900.0;
        settings.aberration = 900.0;
        settings.clamp(bounds());
        assert_eq!(settings.temperature, NEUTRAL_TEMPERATURE, "a broken temperature falls back");
        assert_eq!(settings.tint, -MAX_TINT);
        assert_eq!(settings.glare, MAX_GLARE_PERCENT);
        assert_eq!(settings.glare_threshold, 0.0);
        assert_eq!(settings.glare_radius, MIN_GLARE_RADIUS);
        assert_eq!(settings.contrast, MIN_CONTRAST_PERCENT);
        assert_eq!(settings.saturation, MAX_SATURATION_PERCENT);
        assert_eq!(settings.vignette, MAX_VIGNETTE_PERCENT);
        assert_eq!(settings.aberration, MAX_ABERRATION_PERCENT);
    }

    #[test]
    fn the_rail_never_draws_past_the_right_edge_at_the_narrowest_window() {
        // U167: the rail's fixed 320-point width was a suggestion to its children, so the preset
        // pair, the heading row and long paths painted past the window edge. Every worst-case string
        // and the narrowest window still keep every painted shape inside the page, in both languages
        // and in both states of the Denoise tick (Y23).
        for screen in [egui::vec2(1400.0, 900.0), egui::vec2(900.0, 640.0), egui::vec2(640.0, 480.0)] {
            for lang in [crate::Lang::En, crate::Lang::Ru] {
                for denoise in [true, false] {
                    let ctx = egui::Context::default();
                    crate::set_language(&ctx, lang);
                    let mut settings = Settings::draft();
                    settings.denoise = denoise;
                    let mut view = PictureView::default();
                    let stage = Stage::Done(run(512, 512));
                    let long_scene = "White melamine chipboard 18 mm kitchen project with a very long file name.z3l";
                    let camera_id = model::Id::new(7).expect("a camera id");
                    let cameras = [CameraOption {
                        choice: CameraChoice::Camera(camera_id),
                        name: "A very long authored camera name that should truncate instead of clipping".to_owned(),
                    }];
                    let path = std::path::PathBuf::from(
                        "/home/alx/Pictures/a-very-long-folder-name-that-keeps-going/cabinet-render.png",
                    );
                    let saved = Saved::Written(path);
                    let area = egui::Rect::from_min_size(egui::Pos2::ZERO, screen);
                    let input = egui::RawInput { screen_rect: Some(area), ..Default::default() };
                    let mut output = ctx.run_ui(input, |ui| {
                        show(
                            ui,
                            Page {
                                scene: long_scene,
                                cameras: &cameras,
                                lights: &[],
                                regions: &[],
                                camera_settings: None,
                                region_frame: None,
                                camera_selected: CameraChoice::Camera(camera_id),
                                camera_size: Some(model::CameraSize::DEFAULT),
                                camera_free: true,
                                environment: &model::Environment::None,
                                trace: SceneTrace::default(),
                                settings: &mut settings,
                                bounds: bounds(),
                                stage: &stage,
                                picture: Some(Picture {
                                    texture: egui::TextureId::Managed(3),
                                    width: 2480,
                                    height: 3508,
                                    frame: PictureFrame::full(2480, 3508),
                                }),
                                has_image: true,
                                denoise_available: true,
                                saved: Some(&saved),
                                mode: PictureMode::View,
                                view: &mut view,
                                draft: false,
                            },
                        );
                    });
                    output.textures_delta.clear();
                    let mut right = f32::MIN;
                    fn walk(shape: &egui::Shape, right: &mut f32) {
                        match shape {
                            egui::Shape::Text(text) => {
                                *right = right.max(text.pos.x + text.galley.size().x);
                            }
                            egui::Shape::Rect(rect) => {
                                *right = right.max(rect.rect.right());
                            }
                            egui::Shape::Vec(shapes) => {
                                for shape in shapes {
                                    walk(shape, right);
                                }
                            }
                            _ => {}
                        }
                    }
                    for clipped in &output.shapes {
                        walk(&clipped.shape, &mut right);
                    }
                    assert!(
                        right <= screen.x + 0.5,
                        "at {screen:?} in {lang:?} with denoise {denoise} a shape reached x = {right} past the window's {}",
                        screen.x
                    );
                }
            }
        }
    }

    #[test]
    fn a_draft_follows_the_window_and_the_picture_is_never_stretched_past_its_pixels() {
        // U164: the draft's size is the room's own physical size while it follows the window, so the
        // picture is one pixel per pixel; a size a person typed or the print plate stops that, and a
        // picture is never enlarged past the pixels it was rendered with.
        let room = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(943.0, 530.0));
        let mut settings = Settings::draft();
        fit_draft_to_room(&mut settings, room, 1.0, bounds(), None);
        assert_eq!((settings.width, settings.height), (943, 530), "the draft is the room's own pixels");

        fit_draft_to_room(&mut settings, room, 2.0, bounds(), None);
        assert_eq!((settings.width, settings.height), (1886, 1060), "and scales with the display's pixels");

        // A huge room is capped and stays inside the tracer's bounds.
        let huge = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(8_000.0, 4_500.0));
        fit_draft_to_room(&mut settings, huge, 1.0, bounds(), None);
        assert_eq!(settings.width.max(settings.height), AUTO_DRAFT_LONG_SIDE);
        assert!(u64::from(settings.width) * u64::from(settings.height) <= bounds().max_pixels);

        // Print fixes A4 and stops following; a draft follows again.
        settings.apply(Preset::Print);
        assert!(!settings.auto_size);
        let print = (settings.width, settings.height);
        fit_draft_to_room(&mut settings, room, 1.0, bounds(), None);
        assert_eq!((settings.width, settings.height), print, "a print plate does not follow the window");
        settings.apply(Preset::Draft);
        assert!(settings.auto_size);

        // A picture larger than its native pixels is not enlarged: at a device scale of two a
        // hundred-pixel picture occupies a hundred points.
        let native =
            native_window(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 400.0)), 200, 100, 2.0);
        assert_eq!(native.size(), egui::vec2(100.0, 50.0), "never enlarged past its pixels");
        // A small picture still shrinks to fit a room it is too large for.
        let fitted =
            native_window(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(100.0, 100.0)), 800, 400, 1.0);
        assert_eq!(fitted.size(), egui::vec2(100.0, 50.0));
    }

    #[test]
    fn a_camera_mode_draft_and_size_keep_the_cameras_film_aspect() {
        // Y61: a 4500 x 3000 camera is 3:2, so a 1568 x 863 window room fits a 3:2 frame, not 16:9.
        let camera = model::CameraSize::new(4_500, 3_000).expect("Camera 1's frame");
        let room = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1_568.0, 863.0));
        let mut settings = Settings::draft();
        fit_draft_to_room(&mut settings, room, 1.0, bounds(), Some(camera));
        assert_eq!((settings.width, settings.height), (1_293, 862), "the largest exact 3:2 in the room");
        assert_eq!(settings.width * camera.height(), settings.height * camera.width(), "the film aspect is exact");
        assert_ne!(settings.width, 1_568, "the window's 16:9 is not forced onto the camera");

        // A display scale and the long-side cap keep the camera's aspect too.
        fit_draft_to_room(&mut settings, room, 2.0, bounds(), Some(camera));
        assert_eq!(settings.width * camera.height(), settings.height * camera.width());
        let huge = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(8_000.0, 4_500.0));
        fit_draft_to_room(&mut settings, huge, 1.0, bounds(), Some(camera));
        assert!(settings.width.max(settings.height) <= AUTO_DRAFT_LONG_SIDE);
        assert!(settings.width >= AUTO_DRAFT_LONG_SIDE - 3, "the cap is still close to the long side");
        assert_eq!(settings.width * camera.height(), settings.height * camera.width());

        // Camera size, Draft and an arbitrary manual window all yield the same 3:2 field; presets
        // fit the camera aspect inside their nominal rectangle and still name themselves.
        assert_eq!(camera_frame_size(1_568, 863, camera), (1_293, 862));
        assert_eq!(camera_frame_size(4_500, 3_000, camera), (4_500, 3_000));
        assert_eq!(camera_frame_height(1_920, camera), 1_280);
        assert_eq!(camera_frame_width(1_080, camera), 1_620);
        settings.apply_for_camera(Preset::ScreenFullHd, Some(camera));
        assert_eq!((settings.width, settings.height, settings.samples), (1_620, 1_080, 32));
        assert_eq!(settings.width * camera.height(), settings.height * camera.width());
        assert_eq!(Preset::matching_with(&settings, Some(camera)), Some(Preset::ScreenFullHd));
        settings.apply_for_camera(Preset::Print, Some(camera));
        assert_eq!(settings.width * camera.height(), settings.height * camera.width());
        assert_eq!(Preset::matching_with(&settings, Some(camera)), Some(Preset::Print));
        settings.apply_for_camera(Preset::Draft, Some(camera));
        assert!(settings.auto_size);
        fit_draft_to_room(&mut settings, room, 1.0, bounds(), Some(camera));
        assert_eq!((settings.width, settings.height), (1_293, 862));
        // Without a camera the page keeps the window's own shape as before.
        let mut view = Settings::draft();
        fit_draft_to_room(&mut view, room, 1.0, bounds(), None);
        assert_eq!((view.width, view.height), (1_568, 863));
    }

    #[test]
    fn the_full_page_fits_a_camera_draft_to_the_camera_aspect() {
        let camera = model::CameraSize::new(4_500, 3_000).expect("Camera 1's frame");
        let mut page = PageRun::new(Stage::Idle, false);
        page.screen = egui::vec2(1_920.0, 1_000.0);
        page.camera_selected = CameraChoice::Camera(model::Id::new(7).expect("id"));
        page.camera_size = Some(camera);
        page.cameras = vec![CameraOption { choice: page.camera_selected, name: "Camera 1".to_owned() }];
        let _ = page.frame(Vec::new());
        assert!(page.settings.auto_size);
        assert_eq!(page.settings.width * camera.height(), page.settings.height * camera.width());
        assert_ne!(page.settings.width, 1_568, "the page does not fit the 16:9 window");
    }

    #[test]
    fn the_environment_card_offers_a_map_and_a_sky_and_dispatches_the_record() {
        let mut page = PageRun::new(Stage::Done(run(4, 4)), true);
        page.screen = egui::vec2(1400.0, 2600.0);
        let (_, output) = page.frame(Vec::new());
        for label in [
            Message::RenderEnvironmentHdri.text(text::Lang::En),
            Message::RenderEnvironmentSky.text(text::Lang::En),
            Message::RenderEnvironmentNone.text(text::Lang::En),
        ] {
            assert!(text_center_where(&output, |text| text == label).is_some(), "`{label}` is drawn");
        }
        let sky = match page.click(Message::RenderEnvironmentSky.text(text::Lang::En)) {
            Some(Action::SetEnvironment(environment)) => environment,
            other => panic!("the sky button asked for {other:?}"),
        };
        let model::Environment::Sky(sky_fields) = sky else { panic!("the sky mode names a sky") };
        assert_eq!(sky_fields.sun_elevation().millidegrees(), 45_000);
        assert_eq!(sky_fields.sun_azimuth().millidegrees(), 180_000);
        assert_eq!(sky_fields.turbidity(), 2.5);

        // The document answers with the sky: the draft syncs to it and the HDRI path is editable.
        let mut hdri = model::Environment::hdri("studio.hdr", units::Degrees::ZERO, 1.5).expect("a map");
        page.environment = hdri.clone();
        let (_, output) = page.frame(Vec::new());
        assert!(
            text_center_where(&output, |text| text.contains("studio.hdr")).is_some(),
            "the document's map path is drawn in the field"
        );
        let action = page.click(Message::RenderEnvironmentApply.text(text::Lang::En));
        assert_eq!(
            action,
            Some(Action::SetEnvironment(hdri.clone())),
            "Use map dispatches the same record; draft {:?} error {:?}",
            page.settings.environment,
            page.settings.environment_error
        );
        hdri = model::Environment::None;
        page.environment = hdri.clone();
        let (_, output) = page.frame(Vec::new());
        assert!(
            text_center_where(&output, |text| text == Message::RenderEnvironmentPathHint.text(text::Lang::En))
                .is_some(),
            "an empty draft shows the path hint"
        );
    }

    #[test]
    fn the_hdri_choice_sticks_and_its_path_survives_frames_until_apply() {
        // Y46: choosing HDRI from None keeps the mode and path across frames; typing a path is a
        // draft edit until Apply, and an empty path sends nothing. None and Sky still commit at once.
        let mut page = PageRun::new(Stage::Done(run(4, 4)), true);
        page.screen = egui::vec2(1400.0, 2600.0);
        let _ = page.frame(Vec::new());
        assert_eq!(page.settings.environment.mode, EnvironmentMode::None);
        // Clicking HDRI with an empty path changes no document record yet but the button must stay
        // selected on the next frame and the path field must be editable.
        assert_eq!(page.click(Message::RenderEnvironmentHdri.text(text::Lang::En)), None);
        assert_eq!(page.settings.environment.mode, EnvironmentMode::Hdri);
        let (_, output) = page.frame(Vec::new());
        assert_eq!(page.settings.environment.mode, EnvironmentMode::Hdri, "the HDRI choice persists across frames");
        let hint = text_center_where(&output, |text| text == Message::RenderEnvironmentPathHint.text(text::Lang::En))
            .expect("the enabled empty path field draws its hint");
        // Apply is disabled with an empty path and sends nothing.
        assert_eq!(page.click(Message::RenderEnvironmentApply.text(text::Lang::En)), None);
        assert!(page.settings.environment_error.is_none());

        // Type a path: the text and the HDRI mode survive the following idle frames.
        let _ = page.frame(vec![egui::Event::PointerMoved(hint)]);
        let _ = page.frame(vec![egui::Event::PointerButton {
            pos: hint,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }]);
        let _ = page.frame(vec![egui::Event::PointerButton {
            pos: hint,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        let _ = page.frame(vec![egui::Event::Text("studio.hdr".to_owned())]);
        assert_eq!(page.settings.environment.mode, EnvironmentMode::Hdri);
        assert_eq!(page.settings.environment.path, "studio.hdr");
        let (_, output) = page.frame(Vec::new());
        assert_eq!(page.settings.environment.path, "studio.hdr", "the typed path survives the next frame");
        assert!(text_center_where(&output, |text| text.contains("studio.hdr")).is_some());
        assert_eq!(page.settings.environment_error, None);

        // Apply sends the HDRI record.
        let action = page.click(Message::RenderEnvironmentApply.text(text::Lang::En));
        let expected = model::Environment::hdri("studio.hdr", units::Degrees::ZERO, 1.0).expect("an HDRI record");
        assert_eq!(action, Some(Action::SetEnvironment(expected.clone())));

        // Switching to None or Sky submits its record at once, without a separate Apply. The
        // Environment None button shares its word with the Atmosphere None row; pick the one in
        // the mode row beside HDRI.
        page.environment = expected;
        page.settings.sync_environment(&page.environment);
        let (_, output) = page.frame(Vec::new());
        let hdri_at = text_center_where(&output, |text| text == Message::RenderEnvironmentHdri.text(text::Lang::En))
            .expect("the HDRI mode button is drawn");
        let none_at = text_center_near(&output, Message::RenderEnvironmentNone.text(text::Lang::En), hdri_at.y)
            .expect("the Environment None button is drawn on the mode row");
        assert_eq!(page.click_at(none_at), Some(Action::SetEnvironment(model::Environment::None)));
        page.environment = model::Environment::None;
        page.settings.sync_environment(&page.environment);
        let _ = page.frame(Vec::new());
        let action = page.click(Message::RenderEnvironmentSky.text(text::Lang::En));
        assert!(
            matches!(&action, Some(Action::SetEnvironment(environment)) if matches!(environment, model::Environment::Sky(_))),
            "Sky applies at once: {action:?}"
        );
    }

    #[test]
    fn the_standard_map_picker_lists_all_fourteen_maps_and_selects_and_clears_in_one_action() {
        // Y53: the Environment card offers every bundled map with its human name beside the custom
        // path, selecting one commits one environment record keeping rotation/intensity, and Custom
        // file clears the built-in selection back to an editable custom draft.
        for map in model::BuiltinHdri::ALL {
            let label = builtin_hdri_label(map);
            assert!(!label.text(text::Lang::En).is_empty());
            assert!(!label.text(text::Lang::Ru).is_empty());
        }
        let mut page = PageRun::new(Stage::Done(run(4, 4)), true);
        page.screen = egui::vec2(1400.0, 3000.0);
        let initial =
            model::Environment::hdri("studio.hdr", units::Degrees::from_millidegrees(30_000), 1.5).expect("a map");
        page.environment = initial;
        page.settings.sync_environment(&page.environment);
        let custom = Message::RenderEnvironmentCustomMap.text(text::Lang::En);
        let (_, output) = page.frame(Vec::new());
        assert!(text_center_where(&output, |text| text == custom).is_some(), "a custom path reads Custom file");
        assert_eq!(page.click(custom), None, "opening the list asks for nothing yet");
        let (_, output) = page.frame(Vec::new());
        for set in [model::BuiltinHdriSet::Lighting, model::BuiltinHdriSet::Studio] {
            let heading = builtin_hdri_set_label(set).text(text::Lang::En);
            assert!(text_center_where(&output, |text| text == heading).is_some(), "`{heading}` heading is drawn");
        }
        for map in model::BuiltinHdri::ALL {
            let label = builtin_hdri_label(map).text(text::Lang::En);
            assert!(text_center_where(&output, |text| text == label).is_some(), "`{label}` is listed");
        }
        let chosen = model::BuiltinHdri::WarmSunrise;
        let action = page.click(builtin_hdri_label(chosen).text(text::Lang::En));
        let expected =
            model::Environment::builtin(chosen, units::Degrees::from_millidegrees(30_000), 1.5).expect("a bundled map");
        assert_eq!(action, Some(Action::SetEnvironment(expected.clone())), "one standard map commits in one action");

        // The shell applies it; the face names the map, and choosing Custom file clears that path.
        page.environment = expected;
        page.settings.sync_environment(&page.environment);
        let selected = builtin_hdri_label(chosen).text(text::Lang::En);
        let (_, output) = page.frame(Vec::new());
        assert!(text_center_where(&output, |text| text == selected).is_some(), "the chosen map is on the face");
        assert_eq!(page.click(selected), None, "opening the list again asks for nothing");
        let action = page.click(custom);
        assert_eq!(action, None, "clearing a built-in map waits for a custom path or Apply");
        assert_eq!(page.settings.environment.mode, EnvironmentMode::Hdri);
        assert_eq!(page.settings.environment.path, "", "Custom file clears the built-in path");
        let (_, output) = page.frame(Vec::new());
        assert!(text_center_where(&output, |text| text == custom).is_some(), "the face returns to Custom file");
        assert!(
            text_center_where(&output, |text| text == Message::RenderEnvironmentPathHint.text(text::Lang::En))
                .is_some()
        );
    }

    #[test]
    fn an_environment_edit_validates_and_round_trips_every_mode() {
        let sky = model::Environment::sky(
            units::Degrees::from_millidegrees(35_000),
            units::Degrees::from_millidegrees(90_000),
            2.5,
            1.2,
        )
        .expect("a sky");
        let edit = EnvironmentEdit::from_environment(&sky);
        assert_eq!(edit.mode, EnvironmentMode::Sky);
        assert_eq!(edit.build().expect("the sky builds"), sky);
        let hdri =
            model::Environment::hdri("studio.hdr", units::Degrees::from_millidegrees(30_000), 2.0).expect("a map");
        let mut edit = EnvironmentEdit::from_environment(&hdri);
        assert_eq!(edit.mode, EnvironmentMode::Hdri);
        assert_eq!(edit.build().expect("the map builds"), hdri);
        edit.path = String::new();
        assert!(edit.build().is_err(), "an empty map path is refused");
        let mut edit = EnvironmentEdit::from_environment(&model::Environment::None);
        assert!(matches!(edit.build(), Ok(model::Environment::None)));
        edit.mode = EnvironmentMode::Sky;
        edit.sun_elevation = 100.0;
        assert!(edit.build().is_err(), "a sky outside its elevation range is refused");
        edit.sun_elevation = 30.0;
        let built = edit.build().expect("a valid sky");
        edit.sync(&built);
        assert_eq!(edit.source, built);
    }
    #[test]
    fn hdri_mode_and_path_edits_stay_in_the_draft_until_apply() {
        // U219: clicking HDRI with an empty path must stay selected, typing a path must survive the
        // document's sync until Apply, and Apply commits the HDRI record once.
        let mut edit = EnvironmentEdit::from_environment(&model::Environment::None);
        edit.mode = EnvironmentMode::Hdri;
        edit.touch();
        edit.path = "studio.hdr".to_owned();
        edit.sync(&model::Environment::None);
        assert_eq!(edit.mode, EnvironmentMode::Hdri, "the document sync leaves the draft alone");
        assert_eq!(edit.path, "studio.hdr", "and keeps the typed path");
        let built = edit.build().expect("the map builds");
        assert!(matches!(built, model::Environment::Hdri(_)));
        let mut action = None;
        let mut error = None;
        assert!(edit.commit(&mut action, &mut error));
        assert!(error.is_none());
        assert_eq!(action, Some(Action::SetEnvironment(built)));
        assert!(!edit.dirty, "a committed edit is clean again");

        // Through the page: press HDRI with no path; no action and the mode stays selected.
        let mut page = PageRun::new(Stage::Idle, false);
        page.screen = egui::vec2(1400.0, 2800.0);
        let (_, output) = page.frame(Vec::new());
        assert!(
            text_center_where(&output, |text| text == Message::RenderEnvironmentHdri.text(text::Lang::En)).is_some()
        );
        let action = page.click(Message::RenderEnvironmentHdri.text(text::Lang::En));
        assert_eq!(action, None, "an HDRI with no path waits instead of committing");
        let (_, output) = page.frame(Vec::new());
        assert!(
            text_center_where(&output, |text| text == Message::RenderEnvironmentHdri.text(text::Lang::En)).is_some(),
            "the HDRI choice stays selected"
        );
        assert_eq!(page.settings.environment.mode, EnvironmentMode::Hdri);
        assert!(page.settings.environment_error.is_none());
    }

    #[test]
    fn the_save_card_shows_format_path_and_a_copy_icon_without_a_layout_breaking_line() {
        // Y50: Copy is an icon button in the path row and reports through the status bar action
        // instead of adding a line under the row.
        let mut page = PageRun::new(Stage::Done(run(4, 4)), true);
        page.screen = egui::vec2(1400.0, 2800.0);
        page.settings.tab = RenderTab::Adjust;
        page.settings.save_path = "/tmp/plate.png".to_owned();
        let (_, output) = page.frame(Vec::new());
        assert!(text_center_where(&output, |text| text == Message::RenderSaveFormat.text(text::Lang::En)).is_some());
        assert!(text_center_where(&output, |text| text == Message::RenderSavePath.text(text::Lang::En)).is_some());
        assert!(text_center_where(&output, |text| text.contains("plate.png")).is_some());
        assert!(
            text_center_where(&output, |text| text == Message::RenderSaveCopied.text(text::Lang::En)).is_none(),
            "no copied sentence is drawn under the row"
        );
        assert_eq!(page.click(Message::RenderSaveBrowse.text(text::Lang::En)), Some(Action::BrowseSave));
        assert_eq!(page.click(Message::RenderSaveOpenFolder.text(text::Lang::En)), Some(Action::OpenSaveFolder));
        let path_at = text_center_where(&output, |text| text == Message::RenderSavePath.text(text::Lang::En))
            .expect("path label");
        let copy_at = small_mesh_center(&output, path_at.y + 10.0, path_at.y + 80.0)
            .expect("the copy icon is drawn in the path row");
        assert_eq!(page.click_at(copy_at), Some(Action::PathCopied));
        assert_eq!(page.click(Message::RenderSaveButton.text(text::Lang::En)), Some(Action::Save));
    }

    /// The centre of the first small mesh painted with its vertical centre inside `[top, bottom]`.
    fn small_mesh_center(output: &egui::FullOutput, top: f32, bottom: f32) -> Option<egui::Pos2> {
        fn walk(shape: &egui::Shape, top: f32, bottom: f32, found: &mut Option<egui::Pos2>) {
            match shape {
                egui::Shape::Mesh(mesh) => {
                    let rect = mesh.calc_bounds();
                    let y = rect.center().y;
                    if found.is_none() && rect.width() <= 40.0 && rect.height() <= 40.0 && y >= top && y <= bottom {
                        *found = Some(rect.center());
                    }
                }
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, top, bottom, found);
                    }
                }
                _ => {}
            }
        }
        let mut found = None;
        for clipped in &output.shapes {
            walk(&clipped.shape, top, bottom, &mut found);
        }
        found
    }

    #[test]
    fn the_page_draws_its_empty_state_and_state_badges() {
        // U219: the empty state names its prompt and camera/size summary instead of a black
        // rectangle, and the settled/rendering badges say what the picture is.
        let texture = egui::TextureId::Managed(5);
        let mut settings = Settings::draft();
        let mut view = PictureView::default();
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 840.0));
        let input = egui::RawInput { screen_rect: Some(area), ..Default::default() };
        let empty_stage = Stage::Idle;
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(input.clone(), |ui| {
            show(
                ui,
                Page {
                    scene: "Cabinet",
                    cameras: &[],
                    lights: &[],
                    regions: &[],
                    camera_settings: None,
                    region_frame: None,
                    camera_selected: CameraChoice::View,
                    camera_size: None,
                    camera_free: false,
                    environment: &model::Environment::None,
                    trace: SceneTrace::default(),
                    settings: &mut settings,
                    bounds: bounds(),
                    stage: &empty_stage,
                    picture: None,
                    has_image: false,
                    denoise_available: true,
                    saved: None,
                    mode: PictureMode::View,
                    view: &mut view,
                    draft: false,
                },
            );
        });
        output.textures_delta.clear();
        assert!(text_center(&output, Message::RenderEmptyTitle.text(text::Lang::En)).is_some());
        assert!(text_center(&output, &format!("{} × {}", settings.width, settings.height)).is_some());

        let settled_stage = Stage::Done(run(4, 4));
        let mut output = ctx.run_ui(input.clone(), |ui| {
            show(
                ui,
                Page {
                    scene: "Cabinet",
                    cameras: &[],
                    lights: &[],
                    regions: &[],
                    camera_settings: None,
                    region_frame: None,
                    camera_selected: CameraChoice::View,
                    camera_size: None,
                    camera_free: false,
                    environment: &model::Environment::None,
                    trace: SceneTrace::default(),
                    settings: &mut settings,
                    bounds: bounds(),
                    stage: &settled_stage,
                    picture: Some(Picture { texture, width: 640, height: 400, frame: PictureFrame::full(640, 400) }),
                    has_image: true,
                    denoise_available: true,
                    saved: None,
                    mode: PictureMode::View,
                    view: &mut view,
                    draft: false,
                },
            );
        });
        output.textures_delta.clear();
        assert!(
            text_center(&output, Message::RenderSettledBadge.text(text::Lang::En)).is_none(),
            "the settled badge no longer overlays the finished picture (Y52)"
        );

        let running_stage = Stage::Running(run(2, 8));
        let mut output = ctx.run_ui(input.clone(), |ui| {
            show(
                ui,
                Page {
                    scene: "Cabinet",
                    cameras: &[],
                    lights: &[],
                    regions: &[],
                    camera_settings: None,
                    region_frame: None,
                    camera_selected: CameraChoice::View,
                    camera_size: None,
                    camera_free: false,
                    environment: &model::Environment::None,
                    trace: SceneTrace::default(),
                    settings: &mut settings,
                    bounds: bounds(),
                    stage: &running_stage,
                    picture: Some(Picture { texture, width: 640, height: 400, frame: PictureFrame::full(640, 400) }),
                    has_image: true,
                    denoise_available: true,
                    saved: None,
                    mode: PictureMode::View,
                    view: &mut view,
                    draft: false,
                },
            );
        });
        output.textures_delta.clear();
        assert!(text_center(&output, Message::RenderRenderingBadge.text(text::Lang::En)).is_some());
        assert!(text_center(&output, Message::RenderCancel.text(text::Lang::En)).is_some());
    }

    #[test]
    fn the_live_render_pane_centres_its_picture_room_and_floating_bar() {
        for area in [
            egui::Rect::from_min_size(egui::pos2(40.0, 30.0), egui::vec2(320.0, 240.0)),
            egui::Rect::from_min_size(egui::pos2(40.0, 30.0), egui::vec2(900.0, 620.0)),
            egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(140.0, 600.0)),
        ] {
            let layout = pane_layout(area);
            assert!(layout.room.is_positive(), "a positive picture room at {area:?}");
            assert!(layout.bar.is_positive(), "a positive control bar at {area:?}");
            assert!(layout.switcher.is_positive(), "a positive view switcher at {area:?}");
            assert!((layout.bar.center().x - area.center().x).abs() < 1.0e-3, "the bar is centred at {area:?}");
            assert!(
                (layout.switcher.center().x - area.center().x).abs() < 1.0e-3,
                "the switcher is centred at {area:?}"
            );
            assert!(area.contains_rect(layout.room), "the room stays inside the leaf at {area:?}");
            assert!(area.contains_rect(layout.bar), "the bar stays inside the leaf at {area:?}");
            assert!(area.contains_rect(layout.switcher), "the switcher stays inside the leaf at {area:?}");
            assert!(layout.bar.width() <= PANE_BAR_MAX_WIDTH + 1.0e-3, "the bar is capped at {area:?}");
            assert!(layout.switcher.width() <= PANE_SWITCHER_MAX_WIDTH + 1.0e-3, "the switcher is capped at {area:?}");
            assert!(
                layout.room.bottom() <= layout.switcher.top() + 1.0e-3,
                "the switcher never covers the room at {area:?}"
            );
            assert!(
                layout.switcher.bottom() <= layout.bar.top() + 1.0e-3,
                "the switcher never covers the bar at {area:?}"
            );
        }
        let wide = pane_layout(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 620.0)));
        let narrow = pane_layout(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 240.0)));
        assert!(wide.bar.width() > narrow.bar.width(), "a wide leaf gets the capped bar, a narrow one shrinks");
        assert!(
            pane_layout(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 620.0))).bar.height()
                < narrow.bar.height(),
            "the narrow bar stacks two rows"
        );
    }

    /// One live render pane driven frame by frame for the interaction tests.
    struct PaneRun {
        ctx: egui::Context,
        id: egui::Id,
        leaf: egui::Rect,
        settings: Settings,
        view: PictureView,
        stage: Stage,
        cameras: Vec<CameraOption>,
        trace: SceneTrace,
        draft: bool,
    }

    impl PaneRun {
        fn new(stage: Stage) -> Self {
            Self {
                ctx: egui::Context::default(),
                id: egui::Id::unique("test.pane"),
                leaf: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 620.0)),
                settings: Settings::draft(),
                view: PictureView::default(),
                stage,
                cameras: vec![CameraOption {
                    choice: CameraChoice::View,
                    name: Message::RenderViewCameraName.text(text::Lang::En).to_owned(),
                }],
                trace: SceneTrace::default(),
                draft: false,
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> (Option<Action>, egui::FullOutput) {
            let input = egui::RawInput { screen_rect: Some(self.leaf), events, ..Default::default() };
            let mut action = None;
            let mut output = self.ctx.run_ui(input, |ui| {
                action = pane_show(
                    ui,
                    self.leaf,
                    self.id,
                    true,
                    Page {
                        scene: "Cabinet",
                        cameras: &self.cameras,
                        lights: &[],
                        regions: &[],
                        camera_settings: None,
                        region_frame: None,
                        camera_selected: CameraChoice::View,
                        camera_size: None,
                        camera_free: false,
                        environment: &model::Environment::None,
                        trace: self.trace,
                        settings: &mut self.settings,
                        bounds: bounds(),
                        stage: &self.stage,
                        picture: Some(Picture {
                            texture: egui::TextureId::Managed(9),
                            width: 320,
                            height: 200,
                            frame: PictureFrame::full(320, 200),
                        }),
                        has_image: true,
                        denoise_available: true,
                        saved: None,
                        mode: PictureMode::Camera,
                        view: &mut self.view,
                        draft: self.draft,
                    },
                );
            });
            std::mem::take(&mut output.textures_delta).clear();
            (action, output)
        }

        fn click(&mut self, needle: &str) -> Option<Action> {
            let (_, output) = self.frame(Vec::new());
            let at = text_center_where(&output, |text| text == needle)
                .or_else(|| text_center(&output, needle))
                .unwrap_or_else(|| panic!("`{needle}` is not drawn"));
            let press = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![egui::Event::PointerMoved(at)]);
            self.frame(vec![press(true)]);
            self.frame(vec![press(false)]).0
        }
    }

    #[test]
    fn a_live_render_pane_draws_its_compact_controls_and_asks_to_open_settings() {
        let mut run = PaneRun::new(Stage::Done(run(4, 4)));
        let (_, output) = run.frame(Vec::new());
        for label in [
            Message::RenderPaneBack.text(text::Lang::En),
            Message::RenderPaneRenderAction.text(text::Lang::En),
            Message::RenderPaneSettings.text(text::Lang::En),
            Message::RenderPaneQuality.text(text::Lang::En),
        ] {
            assert!(text_center_where(&output, |text| text == label).is_some(), "the pane draws `{label}`");
        }
        for removed in [
            Message::RenderModeView.text(text::Lang::En),
            Message::RenderModeCamera.text(text::Lang::En),
            Message::RenderModeRegion.text(text::Lang::En),
            Message::RenderPaneTitle.text(text::Lang::En),
            Message::RenderSettledBadge.text(text::Lang::En),
        ] {
            assert!(
                text_center_where(&output, |text| text == removed).is_none(),
                "the preview pane does not draw `{removed}`"
            );
        }
        assert_eq!(run.click(Message::RenderPaneRenderAction.text(text::Lang::En)), Some(Action::Render));
        assert_eq!(run.click(Message::RenderPaneBack.text(text::Lang::En)), Some(Action::LeavePane));
        assert_eq!(run.click(Message::RenderPaneSettings.text(text::Lang::En)), Some(Action::OpenSettings));
    }

    #[test]
    fn a_live_render_pane_marks_its_frozen_picture_out_of_date_when_the_scene_moves() {
        // Y64: a finished pane picture is tied to the frozen scene/camera snapshot; changing the
        // document marks it Out of date until the person presses Render again.
        let mut run = PaneRun::new(Stage::Done(run(4, 4)));
        run.settings.auto_size = false;
        run.settings.width = 64;
        run.settings.height = 48;
        let inputs = RenderInputs::of(&run.settings, run.trace, &model::Environment::None);
        run.stage = Stage::Done(Run {
            width: 64,
            height: 48,
            done: 4,
            total: 4,
            elapsed: Duration::from_secs(1),
            estimate: None,
            inputs,
        });
        let note = Message::RenderOutOfDate.text(text::Lang::En);
        let (_, output) = run.frame(Vec::new());
        assert!(text_center(&output, note).is_none(), "a current picture shows no stale badge");
        run.trace.frame.revision += 1;
        let (_, output) = run.frame(Vec::new());
        assert!(text_center(&output, note).is_some(), "a document change marks the pane picture Out of date");
    }

    #[test]
    fn a_live_render_pane_marks_its_interactive_preview_out_of_date_when_the_scene_moves() {
        // Y66: a scene change marks an interactive/progressive preview picture Out of date even
        // while the Draft preview badge is drawn; both badges stay distinct.
        let mut run = PaneRun::new(Stage::Done(run(4, 4)));
        run.draft = true;
        run.settings.auto_size = false;
        run.settings.width = 64;
        run.settings.height = 48;
        let inputs = RenderInputs::of(&run.settings, run.trace, &model::Environment::None);
        run.stage = Stage::Done(Run {
            width: 64,
            height: 48,
            done: 4,
            total: 4,
            elapsed: Duration::from_secs(1),
            estimate: None,
            inputs,
        });
        let note = Message::RenderOutOfDate.text(text::Lang::En);
        let draft = Message::RenderDraftBadge.text(text::Lang::En);
        let (_, output) = run.frame(Vec::new());
        assert!(text_center(&output, draft).is_some(), "the preview has the Draft badge");
        assert!(text_center(&output, note).is_none(), "a current preview is not stale");
        run.trace.frame.revision += 1;
        let (_, output) = run.frame(Vec::new());
        assert!(text_center(&output, draft).is_some());
        assert!(text_center(&output, note).is_some(), "a scene change marks the preview Out of date");
    }

    #[test]
    fn a_running_live_render_pane_offers_stop_as_cancel() {
        let mut run = PaneRun::new(Stage::Running(run(2, 8)));
        let (_, output) = run.frame(Vec::new());
        assert!(
            text_center_where(&output, |text| text == Message::RenderRenderingBadge.text(text::Lang::En)).is_some()
        );
        assert_eq!(run.click(Message::RenderPaneStop.text(text::Lang::En)), Some(Action::Cancel));
    }
    #[test]
    fn the_camera_section_shows_the_editable_card_for_the_selected_authored_camera() {
        use engine::CameraCreate;
        use engine::scene_cmds::CAMERA_CREATE_ID;
        use model::Placement;
        let mut session = engine::Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let root = session.project().root().id();
        let params = crate::command::json(&CameraCreate {
            parent: root,
            name: "Front camera".to_owned(),
            placement: Placement::IDENTITY,
            projection: model::CameraProjection::DEFAULT,
            look_at: None,
        })
        .expect("params");
        let camera = crate::command::dispatch(&mut session, CAMERA_CREATE_ID, &params)
            .expect("add camera")
            .created_id()
            .expect("a camera id");
        let mut card = crate::CameraCard::default();
        let mut settings = Settings::draft();
        let mut view = PictureView::default();
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 2800.0));
        let input = egui::RawInput { screen_rect: Some(area), ..Default::default() };
        let ctx = egui::Context::default();
        let stage = Stage::Idle;
        let cameras = [CameraOption { choice: CameraChoice::Camera(camera), name: "Front camera".to_owned() }];
        let mut output = ctx.run_ui(input, |ui| {
            show(
                ui,
                Page {
                    scene: "Cabinet",
                    cameras: &cameras,
                    lights: &[],
                    regions: &[],
                    camera_settings: Some(CameraSettings { session: &mut session, card: &mut card, focus_pick: None }),
                    region_frame: None,
                    camera_selected: CameraChoice::Camera(camera),
                    camera_size: Some(model::CameraSize::DEFAULT),
                    camera_free: false,
                    environment: &model::Environment::None,
                    trace: SceneTrace::default(),
                    settings: &mut settings,
                    bounds: bounds(),
                    stage: &stage,
                    picture: None,
                    has_image: false,
                    denoise_available: true,
                    saved: None,
                    mode: PictureMode::View,
                    view: &mut view,
                    draft: false,
                },
            );
        });
        std::mem::take(&mut output.textures_delta).clear();
        for label in [Message::SectionProjection.text(text::Lang::En), Message::SectionLens.text(text::Lang::En)] {
            assert!(text_center_where(&output, |text| text == label).is_some(), "the camera card draws `{label}`");
        }
        assert!(
            text_center_where(&output, |text| text == Message::RenderCameraSelectToEdit.text(text::Lang::En)).is_none(),
            "an authored camera gets the editable card, not the hint"
        );
    }
    #[test]
    fn the_render_tabs_split_setup_from_adjust_and_adjust_waits_for_a_picture() {
        // Y60: Setup shows pre-render Shot/Light/Quality/Materials; Adjust stays visible but disabled
        // with the localized Render first reason until a finished picture exists; the fixed Save and
        // Render/Cancel row is visible on both tabs and switching tabs changes no render value.
        let mut idle = PageRun::new(Stage::Idle, false);
        idle.screen = egui::vec2(1400.0, 3200.0);
        assert_eq!(idle.settings.tab, RenderTab::Setup);
        let (_, output) = idle.frame(Vec::new());
        for label in [Message::RenderTabSetup.text(text::Lang::En), Message::RenderTabAdjust.text(text::Lang::En)] {
            assert!(text_center(&output, label).is_some(), "the tab bar draws `{label}`");
        }
        assert!(text_center(&output, Message::RenderAdjustDisabled.text(text::Lang::En)).is_some());
        assert!(text_center(&output, Message::RenderCardShot.text(text::Lang::En)).is_some());
        assert!(text_center(&output, Message::RenderCardLight.text(text::Lang::En)).is_some());
        assert!(text_center(&output, Message::RenderQuality.text(text::Lang::En)).is_some());
        assert!(text_center(&output, Message::RenderSaveButton.text(text::Lang::En)).is_some());
        assert!(text_center(&output, Message::RenderStart.text(text::Lang::En)).is_some());
        assert!(
            text_center(&output, Message::RenderExposure.text(text::Lang::En)).is_none(),
            "Adjust rows stay hidden"
        );
        assert_eq!(idle.click(Message::RenderTabAdjust.text(text::Lang::En)), None, "disabled Adjust takes no press");
        assert_eq!(idle.settings.tab, RenderTab::Setup);

        let mut done = PageRun::new(Stage::Done(run(4, 4)), true);
        done.screen = egui::vec2(1400.0, 3200.0);
        let (_, output) = done.frame(Vec::new());
        let before = done.settings.clone();
        assert!(text_center(&output, Message::RenderSaveButton.text(text::Lang::En)).is_some());
        assert_eq!(done.click(Message::RenderTabAdjust.text(text::Lang::En)), None);
        assert_eq!(done.settings.tab, RenderTab::Adjust, "a picture enables Adjust");
        let (_, output) = done.frame(Vec::new());
        for label in [
            Message::RenderCardBrightnessColour.text(text::Lang::En),
            Message::RenderExposure.text(text::Lang::En),
            Message::RenderCardNoise.text(text::Lang::En),
            Message::RenderDenoise.text(text::Lang::En),
            Message::RenderCardEffects.text(text::Lang::En),
            Message::RenderResetAdjustments.text(text::Lang::En),
            Message::RenderSaveButton.text(text::Lang::En),
        ] {
            assert!(text_center_where(&output, |text| text == label).is_some(), "Adjust draws `{label}`");
        }
        assert!(text_center(&output, Message::RenderCardShot.text(text::Lang::En)).is_none(), "Setup is hidden");
        assert_eq!(done.click(Message::RenderTabSetup.text(text::Lang::En)), None);
        assert_eq!(done.settings.tab, RenderTab::Setup);
        let (_, _) = done.frame(Vec::new());
        assert_eq!(done.settings.width, before.width, "switching tabs changes no value");
        assert_eq!(done.settings.exposure, before.exposure);
    }

    #[test]
    fn quality_presets_are_one_system_with_custom_on_advanced_edits_and_size_decoupled() {
        // Y60: one Draft/Good/Final selector; Advanced is collapsed by default and contains the
        // engineering numbers; editing any of them reads Custom; size presets never change quality.
        let mut page = PageRun::new(Stage::Done(run(4, 4)), true);
        page.screen = egui::vec2(1400.0, 5000.0);
        assert_eq!(QualityPreset::matching(&page.settings), Some(QualityPreset::Good));
        assert_eq!((page.settings.samples, page.settings.bounces), (32, 12));
        let (_, output) = page.frame(Vec::new());
        assert!(
            text_center_where(&output, |text| text == Message::RenderSamples.text(text::Lang::En)).is_none(),
            "Advanced starts collapsed"
        );
        for preset in QualityPreset::ALL {
            assert!(text_center(&output, preset.label().text(text::Lang::En)).is_some());
        }
        assert_eq!(page.click(QualityPreset::Draft.label().text(text::Lang::En)), None);
        assert_eq!((page.settings.samples, page.settings.bounces), (8, 8));
        assert_eq!(page.click(QualityPreset::Final.label().text(text::Lang::En)), None);
        assert_eq!((page.settings.samples, page.settings.bounces), (512, 12));
        assert_eq!(page.click(QualityPreset::Good.label().text(text::Lang::En)), None);
        assert_eq!((page.settings.samples, page.settings.bounces), (32, 12));

        page.open_advanced();
        let (_, output) = page.frame(Vec::new());
        assert!(text_center_where(&output, |text| text == Message::RenderSamples.text(text::Lang::En)).is_some());
        assert!(text_center_where(&output, |text| text == Message::RenderBounces.text(text::Lang::En)).is_some());
        page.settings.bounces = 7;
        let (_, output) = page.frame(Vec::new());
        assert!(
            text_center(&output, Message::RenderQualityCustom.text(text::Lang::En)).is_some(),
            "Advanced edit marks Custom"
        );
        assert_eq!(QualityPreset::matching(&page.settings), None);
        assert_eq!(page.click(QualityPreset::Good.label().text(text::Lang::En)), None);
        assert_eq!(QualityPreset::matching(&page.settings), Some(QualityPreset::Good));

        // Size presets touch only width/height; quality stays what the maker chose.
        page.settings.apply(Preset::Print);
        assert_eq!((page.settings.width, page.settings.height), (2480, 3508));
        assert_eq!((page.settings.samples, page.settings.bounces), (32, 12), "Print size keeps the chosen quality");
    }

    #[test]
    fn reset_adjustments_returns_neutral_values_and_asks_shell_to_reset_the_kept_mix() {
        let mut page = PageRun::new(Stage::Done(run(4, 4)), true);
        page.screen = egui::vec2(1400.0, 4000.0);
        page.settings.tab = RenderTab::Adjust;
        page.settings.exposure = 2.0;
        page.settings.temperature = 9000.0;
        page.settings.contrast = 125.0;
        page.settings.denoise = false;
        page.settings.denoise_strength = 30.0;
        page.settings.camera_look = Some("Warm print".to_owned());
        let (_, output) = page.frame(Vec::new());
        let look_label = Message::RenderCameraLook.with(text::Lang::En, ["Warm print".to_owned()]);
        assert!(
            text_center_where(&output, |text| text == look_label).is_some(),
            "Adjust shows the read-only camera look label"
        );
        let action = page.click(Message::RenderResetAdjustments.text(text::Lang::En));
        assert_eq!(action, Some(Action::ResetAdjustments));
        assert_eq!(page.settings.exposure, 1.0);
        assert!(page.settings.look_is_neutral());
        assert!(page.settings.denoise);
        assert_eq!(page.settings.denoise_strength, 100.0);
        assert_eq!(page.settings.camera_look.as_deref(), Some("Warm print"), "Reset adjustments keeps the camera look");
    }

    #[test]
    fn denoise_without_a_filtered_copy_shows_render_again_and_marks_the_picture_old() {
        // Y60: a raw render has no denoised pixels to blend. The strength row is disabled with a
        // clear Render again sentence, enabling Denoise marks the picture out of date, and the
        // page never silently pretends the raw pixels were filtered.
        let mut page = PageRun::new(Stage::Done(run(4, 4)), true);
        page.screen = egui::vec2(1400.0, 4000.0);
        page.settings.tab = RenderTab::Adjust;
        page.denoise_available = false;
        page.stage = Stage::Done(run(4, 4));
        let (_, output) = page.frame(Vec::new());
        let note = Message::RenderDenoiseNeedsRender.text(text::Lang::En);
        assert!(text_center_where(&output, |text| text == note).is_some(), "the reason is visible");
        assert!(text_center(&output, Message::RenderOutOfDate.text(text::Lang::En)).is_some());
        let strength_at =
            text_center_where(&output, |text| text == Message::RenderDenoiseStrength.text(text::Lang::En))
                .expect("strength label");
        let field = text_center_near(&output, "100", strength_at.y).expect("strength field");
        let press = |pressed| egui::Event::PointerButton {
            pos: field,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = page.frame(vec![egui::Event::PointerMoved(field)]);
        let _ = page.frame(vec![press(true)]);
        let _ = page.frame(vec![press(false)]);
        let _ = page.frame(vec![egui::Event::Text("20".to_owned())]);
        let _ = page.frame(vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert_eq!(page.settings.denoise_strength, 100.0, "disabled strength takes no number");

        page.settings.denoise = false;
        let (_, output) = page.frame(Vec::new());
        assert!(text_center_where(&output, |text| text == Message::RenderDenoiseOff.text(text::Lang::En)).is_some());
    }

    #[test]
    fn every_bundled_hdri_has_a_64x32_picker_preview() {
        for map in model::BuiltinHdri::ALL {
            assert_eq!(
                builtin_hdri_preview(map).len(),
                64 * 32 * 4,
                "{} has its own 64 x 32 RGBA preview",
                map.file_name()
            );
        }
    }

    #[test]
    fn live_pane_quality_preset_replaces_samples_and_sets_the_quality_values() {
        let mut run = PaneRun::new(Stage::Done(run(4, 4)));
        let (_, output) = run.frame(Vec::new());
        assert!(text_center(&output, Message::RenderPaneQuality.text(text::Lang::En)).is_some());
        assert!(text_center(&output, Message::RenderPaneSamples.text(text::Lang::En)).is_none());
        assert_eq!(run.click(QualityPreset::Good.label().text(text::Lang::En)), None);
        assert_eq!(run.click(QualityPreset::Draft.label().text(text::Lang::En)), None);
        assert_eq!((run.settings.samples, run.settings.bounces), (8, 8));
    }
}
