//! The record a finished render carries inside its own picture (Y47).
//!
//! A saved plate is only useful later if it says how it was made: the size and sample count, the
//! exposure, studio or HDRI environment, bounces and clamp, the denoiser and spectral switches, the
//! camera and lens, the look, the cropped area and the version of the build that traced it. The
//! record is one deterministic, line-oriented `key=value` block named [`METADATA_KEY`], embedded as a
//! PNG `tEXt` chunk in eight- and sixteen-bit PNGs and as TIFF tag 270 (`ImageDescription`) in the
//! sixteen-bit TIFF. No timestamp or random seed is written: the tracer is deterministic, so the same
//! render writes byte-identical files and a golden file stays stable.
//!
//! The block is pure ASCII and every string value is percent-escaped, so it survives a Latin-1 PNG
//! text chunk and any path or commit spelling without relying on a locale or a JSON dependency. Its
//! key order is fixed and [`RenderMetadata::parse`] accepts exactly that canonical form: an older or
//! unknown version, a missing or reordered line, an unknown key or a number that does not parse is a
//! [`FinalError::Metadata`] sentence, never a silent reinterpretation.
//!
//! Changes when: a render setting or the meaning of a saved picture's record changes.

use std::path::Path;

use crate::image::Format;
use crate::{FinalError, Look, Settings};

/// The textual key naming the render record in a PNG and in a diagnostic dump.
pub const METADATA_KEY: &str = "z3l:render";

/// The version of the line format [`RenderMetadata::encode`] writes.
pub const METADATA_VERSION: u32 = 5;

/// The largest metadata block the reader accepts from a file, in bytes.
///
/// A render record is a few kilobytes at most; a hostile chunk claiming megabytes is refused before
/// an allocation, the same rule every other input-sized buffer follows.
pub const MAX_METADATA_BYTES: usize = 64 * 1024;

/// Which tracing backend produced a saved picture (Y87).
///
/// The three words are the product's own: `cpu` names the standalone CPU path tracer (Y92),
/// `gpu-software` the WGSL software BVH on a GPU, and `gpu-rt` the hardware ray-query path. The
/// GPU backend is chosen at runtime from the adapter feature bits and the smoke probe, never from a
/// vendor name; the CPU backend is an explicit request and opens no device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RenderBackend {
    /// The standalone CPU path tracer (Y92).
    Cpu,
    /// The software BVH traced in WGSL on a GPU.
    #[default]
    GpuSoftware,
    /// Hardware ray query through wgpu's experimental API on a GPU.
    GpuRt,
}

impl RenderBackend {
    /// The word the canonical metadata block records.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::GpuSoftware => "gpu-software",
            Self::GpuRt => "gpu-rt",
        }
    }

    /// Parses one backend word from a metadata block.
    pub fn parse(text: &str) -> Result<Self, FinalError> {
        match text {
            "cpu" => Ok(Self::Cpu),
            "gpu-software" => Ok(Self::GpuSoftware),
            "gpu-rt" => Ok(Self::GpuRt),
            other => Err(metadata_error(format!("`backend={other}` is not cpu, gpu-software or gpu-rt"))),
        }
    }
}

/// The adapter that traced a render, as wgpu reports it (Y87).
///
/// These are deterministic facts of one machine and driver, not timings: the same render on the
/// same adapter writes the same record, which keeps a saved picture's block byte-identical.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdapterMetadata {
    /// The adapter's reported name.
    pub name: String,
    /// The PCI vendor id wgpu reports (for example 0x10de NVIDIA or 0x1002 AMD).
    pub vendor: u32,
    /// The PCI device id wgpu reports.
    pub device: u32,
    /// The graphics API word (`vulkan`, `metal`, `dx12`, `gl`, ...).
    pub api: String,
    /// The driver name.
    pub driver: String,
    /// The driver information string.
    pub driver_info: String,
}

impl AdapterMetadata {
    /// Builds the record from wgpu's own adapter description.
    pub fn from_info(info: &wgpu::AdapterInfo) -> Self {
        Self {
            name: info.name.clone(),
            vendor: info.vendor,
            device: info.device,
            api: format!("{:?}", info.backend).to_ascii_lowercase(),
            driver: info.driver.clone(),
            driver_info: info.driver_info.clone(),
        }
    }

    /// One short sentence naming the adapter, API, vendor/device and driver for a report or a log.
    pub fn sentence(&self) -> String {
        format!(
            "{} [{} vendor 0x{:04x} device 0x{:04x}, driver {} {}]",
            self.name, self.api, self.vendor, self.device, self.driver, self.driver_info
        )
    }
}

/// The device and tracing backend facts a saved render records (Y87).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceMetadata {
    /// The tracing backend that actually produced the picture.
    pub backend: RenderBackend,
    /// The adapter that drew it.
    pub adapter: AdapterMetadata,
    /// Whether the adapter advertised `EXPERIMENTAL_RAY_QUERY`.
    pub ray_query_supported: bool,
    /// Whether the opened device enabled `EXPERIMENTAL_RAY_QUERY`.
    pub ray_query_enabled: bool,
}

/// The camera a render was drawn from: position, framing, projection and lens.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraMetadata {
    /// Which camera was chosen: `scene`, `fit`, `free` or `unspecified`.
    pub kind: String,
    /// `perspective` or `orthographic`.
    pub projection: String,
    /// Vertical field of view in degrees, for a perspective camera.
    pub fov_y_deg: Option<f64>,
    /// Visible height in millimetres, for an orthographic camera.
    pub ortho_height_mm: Option<f64>,
    /// Eye position in world millimetres.
    pub eye: [f64; 3],
    /// Orbit target in world millimetres.
    pub target: [f64; 3],
    /// Camera up direction in world space.
    pub up: [f64; 3],
    /// Lens radius in millimetres; zero is a pinhole.
    pub aperture_mm: f64,
    /// Focus distance in millimetres.
    pub focus_mm: f64,
}

impl Default for CameraMetadata {
    fn default() -> Self {
        Self {
            kind: "unspecified".to_owned(),
            projection: "perspective".to_owned(),
            fov_y_deg: Some(45.0),
            ortho_height_mm: None,
            eye: [0.0; 3],
            target: [0.0; 3],
            up: [0.0, 0.0, 1.0],
            aperture_mm: 0.0,
            focus_mm: 1_200.0,
        }
    }
}

impl CameraMetadata {
    /// Reads a rendered camera into the record, naming how the render chose it.
    ///
    /// `kind` is the caller's word for the choice (`scene`, `fit`, `free`); the camera itself carries
    /// the projection, the eye and target, the up vector and the lens.
    pub fn from_camera(camera: scene::Camera, kind: &str) -> Self {
        let (projection, fov_y_deg, ortho_height_mm) = match camera.projection() {
            scene::Projection::Perspective { fov_y } => ("perspective", Some(fov_y.to_degrees()), None),
            scene::Projection::Orthographic { height } => ("orthographic", None, Some(height)),
        };
        let eye = camera.eye();
        let target = camera.target();
        let up = camera.up();
        Self {
            kind: kind.to_owned(),
            projection: projection.to_owned(),
            fov_y_deg,
            ortho_height_mm,
            eye: [eye.x, eye.y, eye.z],
            target: [target.x, target.y, target.z],
            up: [up.x, up.y, up.z],
            aperture_mm: camera.aperture(),
            focus_mm: camera.focus(),
        }
    }
}

/// The scene lighting environment the render used, independent of `model`'s document record.
#[derive(Clone, Debug, PartialEq)]
pub struct EnvironmentMetadata {
    /// `none`, `hdri` or `sky`.
    pub kind: String,
    /// The HDRI path as the scene spelled it, when `kind` is `hdri`.
    pub path: Option<String>,
    /// Rotation about world `+Z` in degrees, for an HDRI.
    pub rotation_deg: f32,
    /// Radiance multiplier of the environment.
    pub intensity: f32,
    /// Sun elevation in degrees, for a physical sky.
    pub sun_elevation_deg: f32,
    /// Sun azimuth in degrees, for a physical sky.
    pub sun_azimuth_deg: f32,
    /// Atmospheric turbidity, for a physical sky.
    pub turbidity: f32,
}

impl Default for EnvironmentMetadata {
    fn default() -> Self {
        Self {
            kind: "none".to_owned(),
            path: None,
            rotation_deg: 0.0,
            intensity: 1.0,
            sun_elevation_deg: 0.0,
            sun_azimuth_deg: 0.0,
            turbidity: 0.0,
        }
    }
}

/// The complete record a finished render writes into its picture (Y47).
#[derive(Clone, Debug, PartialEq)]
pub struct RenderMetadata {
    /// The application version that wrote the picture.
    pub app_version: String,
    /// The commit the application was built from, when the build carries one.
    pub app_commit: String,
    /// Which tracing backend produced the picture (Y87).
    pub backend: RenderBackend,
    /// The adapter that traced the picture (Y87).
    pub adapter: AdapterMetadata,
    /// Whether the adapter advertised `EXPERIMENTAL_RAY_QUERY` (Y87).
    pub ray_query_supported: bool,
    /// Whether the opened device enabled `EXPERIMENTAL_RAY_QUERY` (Y87).
    pub ray_query_enabled: bool,
    /// The file format the picture was written in.
    pub format: Format,
    /// Output picture width in pixels.
    pub width: u32,
    /// Output picture height in pixels.
    pub height: u32,
    /// The full camera frame width before any crop, in pixels.
    pub frame_width: u32,
    /// The full camera frame height before any crop, in pixels.
    pub frame_height: u32,
    /// The samples each pixel actually took.
    pub samples: u32,
    /// The sample count the request asked for.
    pub samples_requested: u32,
    /// The document revision the render frame was built at.
    pub scene_revision: u64,
    /// Exposure stops applied before the filmic curve.
    pub exposure: f32,
    /// Uniform studio radiance behind the scene.
    pub studio: f32,
    /// Whether the built-in global key and studio are in the render.
    pub global_light: bool,
    /// The scene environment (none, HDRI or physical sky).
    pub environment: EnvironmentMetadata,
    /// The most light bounces a path takes.
    pub bounces: u32,
    /// The diffuse bounce limit (Y88).
    pub diffuse_bounces: u32,
    /// The glossy bounce limit (Y88).
    pub glossy_bounces: u32,
    /// The transmission bounce limit (Y88).
    pub transmission_bounces: u32,
    /// The requested per-sample clamp; zero is off.
    pub sample_clamp: f32,
    /// The requested indirect radiance clamp; zero is off (Y88).
    pub indirect_clamp: f32,
    /// Whether the filter ran on the saved picture.
    pub denoise: bool,
    /// How many à-trous filter levels the run asked for.
    pub denoise_levels: u32,
    /// How much of the filtered picture is in the saved picture, zero to one.
    pub denoise_strength: f32,
    /// Whether the learned pass refined the filtered picture.
    pub neural_denoise: bool,
    /// Whether early pixel retirement was on.
    pub retire: bool,
    /// Whether the transport sampled wavelengths in spectral mode.
    pub spectral: bool,
    /// Whether the photon pass ran.
    pub photon_map: bool,
    /// How many photons the pass emits when it runs.
    pub photon_count: u32,
    /// The photon grid's longest-side cell count.
    pub photon_resolution: u32,
    /// Whether direct light reused reservoirs across neighbours.
    pub reservoir: bool,
    /// Fresh light candidates per reservoir vertex per sample.
    pub reservoir_lights: u32,
    /// Whether the run kept a per-light mix.
    pub light_mix: bool,
    /// The run's time budget in seconds; zero is no limit.
    pub time_budget: f32,
    /// The recorded GPU load value in percent (Y63); kept for metadata compatibility, 100 is
    /// full speed and no value pauses the tracer (Y64).
    pub gpu_load_limit: u32,
    /// The look's filmic curve name (`filmic` or `agx`).
    pub look_curve: String,
    /// White balance in kelvin.
    pub temperature: f32,
    /// Green-magenta trim in percent.
    pub tint: f32,
    /// Glare strength in percent.
    pub glare: f32,
    /// Glare threshold in linear radiance.
    pub glare_threshold: f32,
    /// Glare reach in pixels.
    pub glare_radius: f32,
    /// Contrast trim in percent.
    pub contrast: f32,
    /// Saturation trim in percent.
    pub saturation: f32,
    /// Vignette in percent.
    pub vignette: f32,
    /// Chromatic aberration in percent.
    pub aberration: f32,
    /// The camera look's linear colour matrix, row-major.
    pub look_matrix: [f32; 9],
    /// The camera look's five-point tone curve.
    pub look_tone: [f32; 5],
    /// The camera look's vignette strength.
    pub look_vignette_strength: f32,
    /// The camera look's vignette start radius.
    pub look_vignette_radius: f32,
    /// The camera look's vignette falloff exponent.
    pub look_vignette_falloff: f32,
    /// The camera look's lens transmission ratio.
    pub look_transmission: f32,
    /// The camera look's luminance grain amplitude.
    pub look_grain_luminance: f32,
    /// The camera look's chroma grain amplitude.
    pub look_grain_chroma: f32,
    /// The camera look's grain cell size.
    pub look_grain_size: f32,
    /// The area rendered: `full`, `crop` or `region`.
    pub area: String,
    /// The output rectangle in full-frame pixels, when the picture is a crop or a region.
    pub crop: Option<[u32; 4]>,
    /// The node whose projected bounds chose the region area.
    pub region: Option<u64>,
    /// The camera the render was drawn from.
    pub camera: CameraMetadata,
}

impl RenderMetadata {
    /// Builds the record of `settings` after a run took `samples_taken` samples and wrote `format`.
    ///
    /// The caller fills the parts the render crate does not own: the application version, the
    /// camera, the scene environment, the rendered area and the frame revision. The look is recorded
    /// as the save applied it, so a save with a changed look describes the pixels it writes.
    pub fn from_settings(settings: &Settings, samples_taken: u32, format: Format, look: &Look) -> Self {
        let request = settings.request();
        let studio = settings.environment().first().copied().unwrap_or(0.0);
        Self {
            app_version: String::new(),
            app_commit: String::new(),
            backend: RenderBackend::GpuSoftware,
            adapter: AdapterMetadata::default(),
            ray_query_supported: false,
            ray_query_enabled: false,
            format,
            width: request.width(),
            height: request.height(),
            frame_width: request.frame_width(),
            frame_height: request.frame_height(),
            samples: samples_taken,
            samples_requested: request.samples(),
            scene_revision: 0,
            exposure: settings.exposure(),
            studio,
            global_light: settings.global_light(),
            environment: EnvironmentMetadata::default(),
            bounces: settings.bounces(),
            diffuse_bounces: settings.diffuse_bounces(),
            glossy_bounces: settings.glossy_bounces(),
            transmission_bounces: settings.transmission_bounces(),
            sample_clamp: settings.sample_clamp(),
            indirect_clamp: settings.indirect_clamp(),
            denoise: settings.denoises(),
            denoise_levels: settings.denoise_levels(),
            denoise_strength: settings.denoise_strength(),
            neural_denoise: settings.neural_denoise(),
            retire: settings.retires(),
            spectral: settings.spectral(),
            photon_map: settings.photon_map(),
            photon_count: settings.photon_count(),
            photon_resolution: settings.photon_resolution(),
            reservoir: settings.reservoir(),
            reservoir_lights: settings.reservoir_lights(),
            light_mix: settings.light_mix(),
            time_budget: settings.time_budget(),
            gpu_load_limit: settings.gpu_load_limit(),
            look_curve: look.curve().name().to_owned(),
            temperature: look.temperature(),
            tint: look.tint(),
            glare: look.bloom(),
            glare_threshold: look.bloom_threshold(),
            glare_radius: look.bloom_radius(),
            contrast: look.contrast(),
            saturation: look.saturation(),
            vignette: look.vignette(),
            aberration: look.aberration(),
            look_matrix: look.color_matrix(),
            look_tone: look.tone_curve(),
            look_vignette_strength: look.profile_vignette().0,
            look_vignette_radius: look.profile_vignette().1,
            look_vignette_falloff: look.profile_vignette().2,
            look_transmission: look.transmission(),
            look_grain_luminance: look.grain().0,
            look_grain_chroma: look.grain().1,
            look_grain_size: look.grain().2,
            area: "full".to_owned(),
            crop: None,
            region: None,
            camera: CameraMetadata::default(),
        }
    }

    /// Sets the application version and commit that wrote the picture.
    pub fn with_app(mut self, version: impl Into<String>, commit: impl Into<String>) -> Self {
        self.app_version = version.into();
        self.app_commit = commit.into();
        self
    }

    /// Records the tracing backend, adapter and ray-query feature facts that produced the picture.
    pub fn with_device(mut self, device: DeviceMetadata) -> Self {
        self.backend = device.backend;
        self.adapter = device.adapter;
        self.ray_query_supported = device.ray_query_supported;
        self.ray_query_enabled = device.ray_query_enabled;
        self
    }

    /// Sets the camera the picture was drawn from and how it was chosen.
    pub fn with_camera(mut self, camera: scene::Camera, kind: &str) -> Self {
        self.camera = CameraMetadata::from_camera(camera, kind);
        self
    }

    /// Sets the scene environment the render used.
    pub fn with_environment(mut self, environment: EnvironmentMetadata) -> Self {
        self.environment = environment;
        self
    }

    /// Sets the rendered area, the output rectangle and the region node.
    pub fn with_area(mut self, area: &str, crop: Option<[u32; 4]>, region: Option<u64>) -> Self {
        self.area = area.to_owned();
        self.crop = crop;
        self.region = region;
        self
    }

    /// Sets the document revision the render frame was built at.
    pub fn with_scene_revision(mut self, revision: u64) -> Self {
        self.scene_revision = revision;
        self
    }

    /// Records the look the saved picture was actually toned with.
    pub fn with_look(mut self, look: &Look) -> Self {
        self.look_curve = look.curve().name().to_owned();
        self.temperature = look.temperature();
        self.tint = look.tint();
        self.glare = look.bloom();
        self.glare_threshold = look.bloom_threshold();
        self.glare_radius = look.bloom_radius();
        self.contrast = look.contrast();
        self.saturation = look.saturation();
        self.vignette = look.vignette();
        self.aberration = look.aberration();
        self.look_matrix = look.color_matrix();
        self.look_tone = look.tone_curve();
        let (strength, radius, falloff) = look.profile_vignette();
        self.look_vignette_strength = strength;
        self.look_vignette_radius = radius;
        self.look_vignette_falloff = falloff;
        self.look_transmission = look.transmission();
        let (luminance, chroma, size) = look.grain();
        self.look_grain_luminance = luminance;
        self.look_grain_chroma = chroma;
        self.look_grain_size = size;
        self
    }

    /// Records the exposure stops the saved picture was actually toned at.
    pub fn with_exposure(mut self, exposure: f32) -> Self {
        self.exposure = exposure;
        self
    }

    /// Records how much of the filtered picture the saved image actually blended in.
    pub fn with_denoise_applied(mut self, denoise: bool, strength: f32) -> Self {
        self.denoise = denoise;
        self.denoise_strength = if denoise { strength } else { 0.0 };
        self
    }

    /// The canonical block: one `key=value` line per field, in the fixed order [`Self::parse`]
    /// accepts, ending in a newline.
    pub fn encode(&self) -> String {
        let mut text = String::new();
        let mut line = |key: &str, value: String| {
            text.push_str(key);
            text.push('=');
            text.push_str(&value);
            text.push('\n');
        };
        line("z3l_render", METADATA_VERSION.to_string());
        line("app_version", escape(&self.app_version));
        line("app_commit", escape(&self.app_commit));
        line("backend", self.backend.word().to_owned());
        line("adapter_name", escape(&self.adapter.name));
        line("adapter_vendor", self.adapter.vendor.to_string());
        line("adapter_device", self.adapter.device.to_string());
        line("adapter_api", escape(&self.adapter.api));
        line("adapter_driver", escape(&self.adapter.driver));
        line("adapter_driver_info", escape(&self.adapter.driver_info));
        line("ray_query_supported", self.ray_query_supported.to_string());
        line("ray_query_enabled", self.ray_query_enabled.to_string());
        line("format", self.format.name().to_owned());
        line("width", self.width.to_string());
        line("height", self.height.to_string());
        line("frame_width", self.frame_width.to_string());
        line("frame_height", self.frame_height.to_string());
        line("samples", self.samples.to_string());
        line("samples_requested", self.samples_requested.to_string());
        line("scene_revision", self.scene_revision.to_string());
        line("exposure", self.exposure.to_string());
        line("studio", self.studio.to_string());
        line("global_light", self.global_light.to_string());
        line("environment_kind", escape(&self.environment.kind));
        line("environment_path", self.environment.path.as_deref().map(escape).unwrap_or_default());
        line("environment_rotation_deg", self.environment.rotation_deg.to_string());
        line("environment_intensity", self.environment.intensity.to_string());
        line("environment_sun_elevation_deg", self.environment.sun_elevation_deg.to_string());
        line("environment_sun_azimuth_deg", self.environment.sun_azimuth_deg.to_string());
        line("environment_turbidity", self.environment.turbidity.to_string());
        line("bounces", self.bounces.to_string());
        line("diffuse_bounces", self.diffuse_bounces.to_string());
        line("glossy_bounces", self.glossy_bounces.to_string());
        line("transmission_bounces", self.transmission_bounces.to_string());
        line("sample_clamp", self.sample_clamp.to_string());
        line("indirect_clamp", self.indirect_clamp.to_string());
        line("denoise", self.denoise.to_string());
        line("denoise_levels", self.denoise_levels.to_string());
        line("denoise_strength", self.denoise_strength.to_string());
        line("neural_denoise", self.neural_denoise.to_string());
        line("retire", self.retire.to_string());
        line("spectral", self.spectral.to_string());
        line("photon_map", self.photon_map.to_string());
        line("photon_count", self.photon_count.to_string());
        line("photon_resolution", self.photon_resolution.to_string());
        line("reservoir", self.reservoir.to_string());
        line("reservoir_lights", self.reservoir_lights.to_string());
        line("light_mix", self.light_mix.to_string());
        line("time_budget", self.time_budget.to_string());
        line("gpu_load_limit", self.gpu_load_limit.to_string());
        line("look_curve", escape(&self.look_curve));
        line("temperature", self.temperature.to_string());
        line("tint", self.tint.to_string());
        line("glare", self.glare.to_string());
        line("glare_threshold", self.glare_threshold.to_string());
        line("glare_radius", self.glare_radius.to_string());
        line("contrast", self.contrast.to_string());
        line("saturation", self.saturation.to_string());
        line("vignette", self.vignette.to_string());
        line("aberration", self.aberration.to_string());
        line("look_matrix", self.look_matrix.map(|value| value.to_string()).join(","));
        line("look_tone", self.look_tone.map(|value| value.to_string()).join(","));
        line("look_vignette_strength", self.look_vignette_strength.to_string());
        line("look_vignette_radius", self.look_vignette_radius.to_string());
        line("look_vignette_falloff", self.look_vignette_falloff.to_string());
        line("look_transmission", self.look_transmission.to_string());
        line("look_grain_luminance", self.look_grain_luminance.to_string());
        line("look_grain_chroma", self.look_grain_chroma.to_string());
        line("look_grain_size", self.look_grain_size.to_string());
        line("area", escape(&self.area));
        line(
            "crop",
            self.crop.map(|rect| rect.map(|value| value.to_string()).join(",")).unwrap_or_else(|| "none".to_owned()),
        );
        line("region", self.region.map(|id| id.to_string()).unwrap_or_else(|| "none".to_owned()));
        line("camera_kind", escape(&self.camera.kind));
        line("camera_projection", escape(&self.camera.projection));
        line(
            "camera_fov_y_deg",
            self.camera.fov_y_deg.map(|value| value.to_string()).unwrap_or_else(|| "none".to_owned()),
        );
        line(
            "camera_ortho_height_mm",
            self.camera.ortho_height_mm.map(|value| value.to_string()).unwrap_or_else(|| "none".to_owned()),
        );
        line("camera_eye", self.camera.eye.map(|value| value.to_string()).join(","));
        line("camera_target", self.camera.target.map(|value| value.to_string()).join(","));
        line("camera_up", self.camera.up.map(|value| value.to_string()).join(","));
        line("camera_aperture_mm", self.camera.aperture_mm.to_string());
        line("camera_focus_mm", self.camera.focus_mm.to_string());
        text
    }

    /// Parses the canonical block written by [`Self::encode`].
    ///
    /// The key order is part of the format: every key must appear exactly once in that order, with
    /// a value that parses inside its own domain. A malformed block is a [`FinalError::Metadata`]
    /// sentence naming the key, never a partial record.
    pub fn parse(text: &str) -> Result<Self, FinalError> {
        let lines: Vec<(&str, &str)> = text
            .lines()
            .map(|line| {
                line.split_once('=').ok_or_else(|| metadata_error(format!("a metadata line has no `=`: `{line}`")))
            })
            .collect::<Result<_, _>>()?;
        let mut index = 0usize;
        let mut next = |key: &str| -> Result<&str, FinalError> {
            let Some((found, value)) = lines.get(index).copied() else {
                return Err(metadata_error(format!("the metadata block ends before `{key}`")));
            };
            if found != key {
                return Err(metadata_error(format!("the metadata block expects `{key}` and found `{found}`")));
            }
            index += 1;
            Ok(value)
        };
        let version = parse_u32(next("z3l_render")?, "z3l_render")?;
        if version != METADATA_VERSION {
            return Err(metadata_error(format!(
                "the render metadata is version {version}, and this build reads version {METADATA_VERSION}"
            )));
        }
        let app_version = unescape(next("app_version")?, "app_version")?;
        let app_commit = unescape(next("app_commit")?, "app_commit")?;
        let backend = RenderBackend::parse(next("backend")?)?;
        let adapter = AdapterMetadata {
            name: unescape(next("adapter_name")?, "adapter_name")?,
            vendor: parse_u32(next("adapter_vendor")?, "adapter_vendor")?,
            device: parse_u32(next("adapter_device")?, "adapter_device")?,
            api: unescape(next("adapter_api")?, "adapter_api")?,
            driver: unescape(next("adapter_driver")?, "adapter_driver")?,
            driver_info: unescape(next("adapter_driver_info")?, "adapter_driver_info")?,
        };
        let ray_query_supported = parse_bool(next("ray_query_supported")?, "ray_query_supported")?;
        let ray_query_enabled = parse_bool(next("ray_query_enabled")?, "ray_query_enabled")?;
        let format_word = next("format")?;
        let format = match format_word {
            "png" => Format::Png8,
            "png16" => Format::Png16,
            "tiff16" => Format::Tiff16,
            other => return Err(metadata_error(format!("`format={other}` is not png, png16 or tiff16"))),
        };
        let width = parse_u32(next("width")?, "width")?;
        let height = parse_u32(next("height")?, "height")?;
        let frame_width = parse_u32(next("frame_width")?, "frame_width")?;
        let frame_height = parse_u32(next("frame_height")?, "frame_height")?;
        let samples = parse_u32(next("samples")?, "samples")?;
        let samples_requested = parse_u32(next("samples_requested")?, "samples_requested")?;
        let scene_revision = parse_u64(next("scene_revision")?, "scene_revision")?;
        let exposure = parse_f32(next("exposure")?, "exposure")?;
        let studio = parse_f32(next("studio")?, "studio")?;
        let global_light = parse_bool(next("global_light")?, "global_light")?;
        let environment = EnvironmentMetadata {
            kind: unescape(next("environment_kind")?, "environment_kind")?,
            path: Some(unescape(next("environment_path")?, "environment_path")?).filter(|path| !path.is_empty()),
            rotation_deg: parse_f32(next("environment_rotation_deg")?, "environment_rotation_deg")?,
            intensity: parse_f32(next("environment_intensity")?, "environment_intensity")?,
            sun_elevation_deg: parse_f32(next("environment_sun_elevation_deg")?, "environment_sun_elevation_deg")?,
            sun_azimuth_deg: parse_f32(next("environment_sun_azimuth_deg")?, "environment_sun_azimuth_deg")?,
            turbidity: parse_f32(next("environment_turbidity")?, "environment_turbidity")?,
        };
        let bounces = parse_u32(next("bounces")?, "bounces")?;
        let diffuse_bounces = parse_u32(next("diffuse_bounces")?, "diffuse_bounces")?;
        let glossy_bounces = parse_u32(next("glossy_bounces")?, "glossy_bounces")?;
        let transmission_bounces = parse_u32(next("transmission_bounces")?, "transmission_bounces")?;
        let sample_clamp = parse_f32(next("sample_clamp")?, "sample_clamp")?;
        let indirect_clamp = parse_f32(next("indirect_clamp")?, "indirect_clamp")?;
        let denoise = parse_bool(next("denoise")?, "denoise")?;
        let denoise_levels = parse_u32(next("denoise_levels")?, "denoise_levels")?;
        let denoise_strength = parse_f32(next("denoise_strength")?, "denoise_strength")?;
        let neural_denoise = parse_bool(next("neural_denoise")?, "neural_denoise")?;
        let retire = parse_bool(next("retire")?, "retire")?;
        let spectral = parse_bool(next("spectral")?, "spectral")?;
        let photon_map = parse_bool(next("photon_map")?, "photon_map")?;
        let photon_count = parse_u32(next("photon_count")?, "photon_count")?;
        let photon_resolution = parse_u32(next("photon_resolution")?, "photon_resolution")?;
        let reservoir = parse_bool(next("reservoir")?, "reservoir")?;
        let reservoir_lights = parse_u32(next("reservoir_lights")?, "reservoir_lights")?;
        let light_mix = parse_bool(next("light_mix")?, "light_mix")?;
        let time_budget = parse_f32(next("time_budget")?, "time_budget")?;
        let gpu_load_limit = parse_u32(next("gpu_load_limit")?, "gpu_load_limit")?;
        let look_curve = unescape(next("look_curve")?, "look_curve")?;
        let temperature = parse_f32(next("temperature")?, "temperature")?;
        let tint = parse_f32(next("tint")?, "tint")?;
        let glare = parse_f32(next("glare")?, "glare")?;
        let glare_threshold = parse_f32(next("glare_threshold")?, "glare_threshold")?;
        let glare_radius = parse_f32(next("glare_radius")?, "glare_radius")?;
        let contrast = parse_f32(next("contrast")?, "contrast")?;
        let saturation = parse_f32(next("saturation")?, "saturation")?;
        let vignette = parse_f32(next("vignette")?, "vignette")?;
        let aberration = parse_f32(next("aberration")?, "aberration")?;
        let look_matrix = parse_f32_array::<9>(next("look_matrix")?, "look_matrix")?;
        let look_tone = parse_f32_array::<5>(next("look_tone")?, "look_tone")?;
        let look_vignette_strength = parse_f32(next("look_vignette_strength")?, "look_vignette_strength")?;
        let look_vignette_radius = parse_f32(next("look_vignette_radius")?, "look_vignette_radius")?;
        let look_vignette_falloff = parse_f32(next("look_vignette_falloff")?, "look_vignette_falloff")?;
        let look_transmission = parse_f32(next("look_transmission")?, "look_transmission")?;
        let look_grain_luminance = parse_f32(next("look_grain_luminance")?, "look_grain_luminance")?;
        let look_grain_chroma = parse_f32(next("look_grain_chroma")?, "look_grain_chroma")?;
        let look_grain_size = parse_f32(next("look_grain_size")?, "look_grain_size")?;
        let area = unescape(next("area")?, "area")?;
        let crop_word = next("crop")?;
        let crop = if crop_word == "none" {
            None
        } else {
            let values = crop_word.split(',').map(|part| parse_u32(part, "crop")).collect::<Result<Vec<_>, _>>()?;
            let [x, y, width, height] = match values.as_slice() {
                [x, y, width, height] => [*x, *y, *width, *height],
                _ => return Err(metadata_error(format!("`crop={crop_word}` is not `x,y,w,h` or `none`"))),
            };
            Some([x, y, width, height])
        };
        let region_word = next("region")?;
        let region = if region_word == "none" { None } else { Some(parse_u64(region_word, "region")?) };
        let camera = CameraMetadata {
            kind: unescape(next("camera_kind")?, "camera_kind")?,
            projection: unescape(next("camera_projection")?, "camera_projection")?,
            fov_y_deg: parse_optional_f64(next("camera_fov_y_deg")?, "camera_fov_y_deg")?,
            ortho_height_mm: parse_optional_f64(next("camera_ortho_height_mm")?, "camera_ortho_height_mm")?,
            eye: parse_vec3(next("camera_eye")?, "camera_eye")?,
            target: parse_vec3(next("camera_target")?, "camera_target")?,
            up: parse_vec3(next("camera_up")?, "camera_up")?,
            aperture_mm: parse_f64(next("camera_aperture_mm")?, "camera_aperture_mm")?,
            focus_mm: parse_f64(next("camera_focus_mm")?, "camera_focus_mm")?,
        };
        if index != lines.len() {
            return Err(metadata_error(format!(
                "the metadata block carries {} extra line(s) after `camera_focus_mm`",
                lines.len() - index
            )));
        }
        Ok(Self {
            app_version,
            app_commit,
            backend,
            adapter,
            ray_query_supported,
            ray_query_enabled,
            format,
            width,
            height,
            frame_width,
            frame_height,
            samples,
            samples_requested,
            scene_revision,
            exposure,
            studio,
            global_light,
            environment,
            bounces,
            diffuse_bounces,
            glossy_bounces,
            transmission_bounces,
            sample_clamp,
            indirect_clamp,
            denoise,
            denoise_levels,
            denoise_strength,
            neural_denoise,
            retire,
            spectral,
            photon_map,
            photon_count,
            photon_resolution,
            reservoir,
            reservoir_lights,
            light_mix,
            time_budget,
            gpu_load_limit,
            look_curve,
            temperature,
            tint,
            glare,
            glare_threshold,
            glare_radius,
            contrast,
            saturation,
            vignette,
            aberration,
            look_matrix,
            look_tone,
            look_vignette_strength,
            look_vignette_radius,
            look_vignette_falloff,
            look_transmission,
            look_grain_luminance,
            look_grain_chroma,
            look_grain_size,
            area,
            crop,
            region,
            camera,
        })
    }

    /// One human-readable line for the PNG `Description` key and a quick look at the record.
    pub fn summary(&self) -> String {
        let environment = match self.environment.kind.as_str() {
            "hdri" => self.environment.path.as_deref().map_or_else(|| "HDRI".to_owned(), |path| format!("HDRI {path}")),
            "sky" => "sky".to_owned(),
            _ => "no environment".to_owned(),
        };
        format!(
            "Z3L {}: {}x{} ({}x{} frame), {} of {} samples, exposure {}, studio {}, {}, bounces {} \
             ({} diffuse, {} glossy, {} transmission), indirect clamp {}, denoise {} ({} levels, \
             strength {}), {}, GPU load {}%, backend {}, look {}, area {}",
            self.app_version,
            self.width,
            self.height,
            self.frame_width,
            self.frame_height,
            self.samples,
            self.samples_requested,
            self.exposure,
            self.studio,
            environment,
            self.bounces,
            self.diffuse_bounces,
            self.glossy_bounces,
            self.transmission_bounces,
            self.indirect_clamp,
            self.denoise,
            self.denoise_levels,
            self.denoise_strength,
            if self.spectral { "spectral" } else { "RGB" },
            self.gpu_load_limit,
            self.backend.word(),
            self.look_curve,
            self.area,
        )
    }
}

/// The four PNG text chunks written beside the image data: the canonical record and the two
/// human-readable keys viewers show, plus the encoder's own software name.
pub(crate) fn png_text_keys(metadata: &RenderMetadata) -> [(&'static str, String); 3] {
    [
        (METADATA_KEY, metadata.encode()),
        ("Software", format!("Z3L {}", metadata.app_version)),
        ("Description", metadata.summary()),
    ]
}

/// The canonical metadata block stored in a PNG, or `None` when the picture carries none.
pub(crate) fn read_png_metadata(bytes: &[u8]) -> Result<Option<RenderMetadata>, FinalError> {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let reader = decoder
        .read_info()
        .map_err(|error| metadata_error(format!("the PNG's text chunks cannot be read: {error}")))?;
    for chunk in &reader.info().uncompressed_latin1_text {
        if chunk.keyword == METADATA_KEY {
            return RenderMetadata::parse(&chunk.text).map(Some);
        }
    }
    for chunk in &reader.info().utf8_text {
        if chunk.keyword == METADATA_KEY {
            let text = chunk
                .get_text()
                .map_err(|error| metadata_error(format!("the `{METADATA_KEY}` PNG chunk is unreadable: {error}")))?;
            return RenderMetadata::parse(&text).map(Some);
        }
    }
    Ok(None)
}

/// The canonical metadata block stored in a TIFF's `ImageDescription` tag, or `None`.
pub(crate) fn read_tiff_metadata(bytes: &[u8]) -> Result<Option<RenderMetadata>, FinalError> {
    let Some(header) = bytes.get(0..8) else {
        return Err(metadata_error("a TIFF header needs eight bytes"));
    };
    let little = match &header[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return Err(metadata_error("a TIFF starts with II or MM")),
    };
    let read_u16 = |at: usize| -> Result<u16, FinalError> {
        let slice = bytes.get(at..at + 2).ok_or_else(|| metadata_error("a TIFF field runs past the file"))?;
        Ok(if little { u16::from_le_bytes([slice[0], slice[1]]) } else { u16::from_be_bytes([slice[0], slice[1]]) })
    };
    let read_u32 = |at: usize| -> Result<u32, FinalError> {
        let slice = bytes.get(at..at + 4).ok_or_else(|| metadata_error("a TIFF field runs past the file"))?;
        Ok(if little {
            u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]])
        } else {
            u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]])
        })
    };
    let magic = read_u16(2)?;
    if magic != 42 {
        return Err(metadata_error(format!("a TIFF starts with magic 42, and this file carries {magic}")));
    }
    let ifd = read_u32(4)? as usize;
    let entries = read_u16(ifd)? as usize;
    for index in 0..entries {
        let at = ifd
            .checked_add(2)
            .and_then(|base| base.checked_add(index.checked_mul(12)?))
            .ok_or_else(|| metadata_error("a TIFF directory offset overflows"))?;
        let tag = read_u16(at)?;
        if tag != 270 {
            continue;
        }
        let kind = read_u16(at + 2)?;
        if kind != 2 {
            return Err(metadata_error(format!("the TIFF ImageDescription tag is not ASCII, type {kind}")));
        }
        let count = read_u32(at + 4)? as usize;
        if count == 0 || count > MAX_METADATA_BYTES {
            return Err(metadata_error(format!("the TIFF ImageDescription carries {count} bytes")));
        }
        let offset = read_u32(at + 8)? as usize;
        let slice = bytes
            .get(offset..offset + count)
            .ok_or_else(|| metadata_error("the TIFF description runs past the file"))?;
        let end = slice.iter().position(|byte| *byte == 0).unwrap_or(slice.len());
        let text = std::str::from_utf8(&slice[..end])
            .map_err(|error| metadata_error(format!("the TIFF description is not UTF-8: {error}")))?;
        return RenderMetadata::parse(text).map(Some);
    }
    Ok(None)
}

/// Reads the render metadata block from a PNG or TIFF file.
///
/// A file that is not a PNG or TIFF, or a PNG/TIFF without the `z3l:render` record, returns
/// `Ok(None)`; a picture that claims a record it cannot parse is a [`FinalError::Metadata`] sentence.
pub fn read_image_metadata(path: &Path) -> Result<Option<RenderMetadata>, FinalError> {
    let bytes =
        std::fs::read(path).map_err(|error| metadata_error(format!("cannot read {}: {error}", path.display())))?;
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return read_png_metadata(&bytes);
    }
    if bytes.starts_with(b"II*\x00") || bytes.starts_with(b"MM\x00*") {
        return read_tiff_metadata(&bytes);
    }
    Ok(None)
}

/// Builds a metadata refusal with one readable sentence.
pub(crate) fn metadata_error(reason: impl Into<String>) -> FinalError {
    FinalError::Metadata { reason: reason.into() }
}

/// Percent-escapes a string value so a key=value line is pure ASCII on one line.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_graphic() && !matches!(byte, b'%' | b'=') {
            escaped.push(byte as char);
        } else {
            escaped.push('%');
            escaped.push_str(&format!("{byte:02X}"));
        }
    }
    escaped
}

/// Reverses [`escape`], refusing a malformed percent sequence.
fn unescape(text: &str, key: &str) -> Result<String, FinalError> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'%' {
            let hex = bytes
                .get(index + 1..index + 3)
                .ok_or_else(|| metadata_error(format!("`{key}` has a truncated percent escape")))?;
            let hex = std::str::from_utf8(hex)
                .map_err(|_| metadata_error(format!("`{key}` has a non-ASCII percent escape")))?;
            let value = u8::from_str_radix(hex, 16)
                .map_err(|_| metadata_error(format!("`{key}` has a malformed percent escape `%{hex}`")))?;
            decoded.push(value);
            index += 3;
        } else {
            decoded.push(byte);
            index += 1;
        }
    }
    String::from_utf8(decoded).map_err(|_| metadata_error(format!("`{key}` is not UTF-8 after unescaping")))
}

fn parse_u32(text: &str, key: &str) -> Result<u32, FinalError> {
    text.parse::<u32>().map_err(|_| metadata_error(format!("`{key}={text}` is not a whole number")))
}

fn parse_u64(text: &str, key: &str) -> Result<u64, FinalError> {
    text.parse::<u64>().map_err(|_| metadata_error(format!("`{key}={text}` is not a whole number")))
}

fn parse_f32(text: &str, key: &str) -> Result<f32, FinalError> {
    let value = text.parse::<f32>().map_err(|_| metadata_error(format!("`{key}={text}` is not a number")))?;
    if !value.is_finite() {
        return Err(metadata_error(format!("`{key}={text}` is not a finite number")));
    }
    Ok(value)
}

fn parse_f64(text: &str, key: &str) -> Result<f64, FinalError> {
    let value = text.parse::<f64>().map_err(|_| metadata_error(format!("`{key}={text}` is not a number")))?;
    if !value.is_finite() {
        return Err(metadata_error(format!("`{key}={text}` is not a finite number")));
    }
    Ok(value)
}

fn parse_optional_f64(text: &str, key: &str) -> Result<Option<f64>, FinalError> {
    if text == "none" { Ok(None) } else { parse_f64(text, key).map(Some) }
}

fn parse_bool(text: &str, key: &str) -> Result<bool, FinalError> {
    match text {
        "true" => Ok(true),
        "false" => Ok(false),
        other => Err(metadata_error(format!("`{key}={other}` is not true or false"))),
    }
}

fn parse_f32_array<const N: usize>(text: &str, key: &str) -> Result<[f32; N], FinalError> {
    let values = text.split(',').map(|part| parse_f32(part, key)).collect::<Result<Vec<_>, _>>()?;
    values.try_into().map_err(|values: Vec<f32>| {
        metadata_error(format!("`{key}={text}` carries {} values instead of {N}", values.len()))
    })
}

fn parse_vec3(text: &str, key: &str) -> Result<[f64; 3], FinalError> {
    let values = text.split(',').map(|part| parse_f64(part, key)).collect::<Result<Vec<_>, _>>()?;
    let [x, y, z] = match values.as_slice() {
        [x, y, z] => [*x, *y, *z],
        _ => return Err(metadata_error(format!("`{key}={text}` is not `x,y,z`"))),
    };
    Ok([x, y, z])
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn sample() -> RenderMetadata {
        let request = crate::Request::new(320, 200, 32).expect("a request");
        let settings = Settings::new(request, 1.5)
            .expect("settings")
            .with_environment(0.3)
            .expect("a studio")
            .with_bounces(12)
            .expect("bounces")
            .with_diffuse_bounces(5)
            .expect("diffuse bounces")
            .with_indirect_clamp(9.0)
            .expect("indirect clamp")
            .with_denoise_levels(1)
            .expect("levels")
            .with_gpu_load_limit(60)
            .expect("GPU load")
            .with_retire(false)
            .with_spectral(false);
        let camera = scene::Camera::new(geom::DVec3::new(1000.0, -2000.0, 800.0), 4000.0)
            .expect("a camera")
            .with_lens(2.0, 3500.0)
            .expect("a lens");
        let look = Look::new()
            .with_color_matrix([1.04, 0.0, 0.0, 0.0, 0.99, 0.0, 0.0, 0.0, 0.93])
            .expect("matrix")
            .with_tone_curve([0.0, 0.24, 0.5, 0.77, 1.0])
            .expect("tone")
            .with_profile_vignette(0.22, 0.5, 2.0)
            .expect("vignette")
            .with_transmission(0.93)
            .expect("transmission")
            .with_grain(0.016, 0.008, 1.0)
            .expect("grain");
        RenderMetadata::from_settings(&settings, 31, Format::Png8, &look)
            .with_app("0.1.0", "abc123")
            .with_device(DeviceMetadata {
                backend: RenderBackend::GpuRt,
                adapter: AdapterMetadata {
                    name: "Test GPU".to_owned(),
                    vendor: 0x1002,
                    device: 0x7550,
                    api: "vulkan".to_owned(),
                    driver: "AMD open-source driver".to_owned(),
                    driver_info: "Mesa RADV".to_owned(),
                },
                ray_query_supported: true,
                ray_query_enabled: true,
            })
            .with_camera(camera, "scene")
            .with_environment(EnvironmentMetadata {
                kind: "hdri".to_owned(),
                path: Some("studio room 50%.hdr".to_owned()),
                rotation_deg: 90.0,
                intensity: 2.0,
                ..EnvironmentMetadata::default()
            })
            .with_area("crop", Some([10, 20, 100, 80]), None)
            .with_scene_revision(7)
    }

    #[test]
    fn a_metadata_block_round_trips_every_field_in_canonical_order() {
        let metadata = sample();
        let encoded = metadata.encode();
        assert!(encoded.is_ascii(), "the block is pure ASCII: {encoded}");
        assert!(encoded.ends_with('\n'));
        let parsed = RenderMetadata::parse(&encoded).expect("the canonical block parses");
        assert_eq!(parsed, metadata);
        let second = parsed.encode();
        assert_eq!(encoded, second, "encoding the parsed record is byte-identical");
        assert!(encoded.contains("z3l_render=5\n"));
        assert!(encoded.contains("diffuse_bounces=5\n"));
        assert!(encoded.contains("glossy_bounces=8\n"));
        assert!(encoded.contains("transmission_bounces=12\n"));
        assert!(encoded.contains("indirect_clamp=9\n"));
        assert!(encoded.contains("backend=gpu-rt\n"));
        assert!(encoded.contains("adapter_vendor=4098\n"));
        assert!(encoded.contains("ray_query_supported=true\n"));
        assert!(encoded.contains("denoise=true\n"));
        assert!(encoded.contains("gpu_load_limit=60\n"));
        assert!(encoded.contains("camera_kind=scene\n"));
        assert!(encoded.contains("environment_path=studio%20room%2050%25.hdr\n"));
    }

    #[test]
    fn the_backend_words_are_the_three_the_record_promises() {
        for (word, backend) in [
            ("cpu", RenderBackend::Cpu),
            ("gpu-software", RenderBackend::GpuSoftware),
            ("gpu-rt", RenderBackend::GpuRt),
        ] {
            assert_eq!(backend.word(), word);
            assert_eq!(RenderBackend::parse(word).expect("a known backend word"), backend);
        }
        let error = RenderBackend::parse("optix").expect_err("a vendor name is not a backend word");
        assert!(error.to_string().contains("optix") && error.to_string().contains("gpu-rt"), "{error}");
    }

    #[test]
    fn a_hostile_or_reordered_metadata_block_is_named_and_refused() {
        let encoded = sample().encode();
        let missing = encoded.lines().filter(|line| !line.starts_with("exposure=")).collect::<Vec<_>>().join("\n");
        let error = RenderMetadata::parse(&missing).expect_err("a missing line is refused");
        assert!(matches!(error, FinalError::Metadata { .. }), "{error}");
        assert!(error.to_string().contains("exposure"), "{error}");

        let reordered = encoded.replacen("samples=31\nsamples_requested=32", "samples_requested=32\nsamples=31", 1);
        let error = RenderMetadata::parse(&reordered).expect_err("a reordered block is refused");
        assert!(error.to_string().contains("expects"), "{error}");

        let bad_bool = encoded.replacen("denoise=true", "denoise=yes", 1);
        let error = RenderMetadata::parse(&bad_bool).expect_err("a bad boolean is refused");
        assert!(error.to_string().contains("denoise"), "{error}");

        let bad_number = encoded.replacen("bounces=12", "bounces=many", 1);
        let error = RenderMetadata::parse(&bad_number).expect_err("a bad number is refused");
        assert!(error.to_string().contains("bounces"), "{error}");

        let bad_version = encoded.replacen("z3l_render=5", "z3l_render=6", 1);
        let error = RenderMetadata::parse(&bad_version).expect_err("another version is refused");
        assert!(error.to_string().contains("version 6") && error.to_string().contains("version 5"), "{error}");

        let extra = format!("{encoded}extra=1\n");
        let error = RenderMetadata::parse(&extra).expect_err("an extra line is refused");
        assert!(error.to_string().contains("extra"), "{error}");
    }
}
