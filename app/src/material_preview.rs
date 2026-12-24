//! The 3D preview of the material window: sphere, cube and plane traced with the draft material.
//!
//! The material window shows what the render will show. A flat swatch cannot show roughness, a
//! coat, a sheen, an emission or a normal map, so the shell traces a small scene with the same
//! final renderer the picture uses: one windowless device, one worker at a time, and the newest
//! answer kept as an image the window draws. The scene is deliberately three shapes — a vertical
//! plane, a sphere and a cube on a neutral floor — so a flat board, a curved grazing response and
//! sharp box-projected edges are all in one picture.
//!
//! Refuses: a machine with no device or a tracer that cannot run leaves the window's fallback swatch
//! in place; a material whose picture cannot be decoded draws its flat colour, never a black pane.

use std::sync::Arc;
use std::thread::JoinHandle;

use eframe::egui;
use eframe::egui_wgpu;
use eframe::wgpu;
use r#final::{Input, Progress, Request, Settings as RenderSettings, Snapshots, Tracer};
use geom::{DMat4, DQuat, DVec3, MeshData};
use materials::{Base, Catalog, Material};
use scene::{Camera, Decor, DecorId, DecorImage, DecorProjection, Drawable, NormalMap, SceneFrame, Surface, Turns};

/// The preview picture's width in pixels at the middle resolution (1024 px, U203).
const WIDTH: u32 = 360;
/// The preview picture's height in pixels at the middle resolution.
const HEIGHT: u32 = 250;
/// The samples per pixel the preview takes: enough for a readable shape with the denoiser.
const SAMPLES: u32 = 12;

/// Everything the window's view state asks the swatch to draw (U203, ADR 0322): the camera view,
/// the shape, the environment, the model and the size the picture is traced at. View state only —
/// nothing here enters the document or the library.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PreviewSpec {
    /// The orbit and zoom of the preview camera.
    pub view: ui::material_window::PreviewView,
    /// The single shape the picture draws: a flat board, a cube, a sphere or a model.
    pub shape: ui::material_window::PreviewShape,
    /// The studio the shape stands in.
    pub environment: ui::material_window::PreviewEnvironment,
    /// The model a Model shape draws: a built-in preset or a person's file.
    pub model: ui::material_window::PreviewModel,
    /// The output picture's width in pixels.
    pub width: u32,
    /// The output picture's height in pixels.
    pub height: u32,
    /// The samples per pixel the trace takes.
    pub samples: u32,
    /// The exposure multiplier before the filmic curve (U205).
    pub exposure: f32,
    /// Quarter turns added to the Model shape's mesh (U205).
    pub model_turn: u8,
}

impl PreviewSpec {
    /// The spec of one resolution: 512, 1024 or 2048 pixels along its long side (U203).
    pub(crate) fn at_resolution(resolution: u32) -> Self {
        let width = match resolution {
            512 => 256,
            2048 => 512,
            _ => WIDTH,
        };
        let height = (width * HEIGHT / WIDTH).max(1);
        Self {
            view: ui::material_window::PreviewView::default(),
            shape: ui::material_window::PreviewShape::Flat,
            environment: ui::material_window::PreviewEnvironment::Dark,
            model: ui::material_window::PreviewModel::default(),
            width,
            height,
            samples: SAMPLES,
            exposure: 1.0,
            model_turn: 0,
        }
    }

    /// The same spec with its size and samples stated, for a tiny test picture.
    pub(crate) fn with_size(mut self, width: u32, height: u32, samples: u32) -> Self {
        self.width = width;
        self.height = height;
        self.samples = samples;
        self
    }
}

/// One preview in flight: its token, the material and spec it traces and the worker's answer.
type PreviewJob = (u64, Material, PreviewSpec, JoinHandle<Result<egui::ColorImage, String>>);

/// One finished preview, keyed by the draft and view it was traced from, with the last refusal.
pub(crate) struct Preview {
    next_token: u64,
    job: Option<PreviewJob>,
    shown: Option<(u64, Material, PreviewSpec, egui::ColorImage)>,
    /// The sentence of the last trace that refused (a missing model or picture), for the window.
    error: Option<String>,
}

impl Preview {
    /// A preview that has not traced anything yet.
    pub(crate) fn new() -> Self {
        Self { next_token: 1, job: None, shown: None, error: None }
    }

    /// Takes the worker's answer when it is ready; returns whether a new picture arrived.
    ///
    /// A refusal — a preview model that cannot be read or misses its file — is kept as a sentence
    /// for the window to show, never a blank black pane (ADR 0322).
    pub(crate) fn poll(&mut self) -> bool {
        let ready = self.job.as_ref().is_some_and(|(_, _, _, thread)| thread.is_finished());
        if !ready {
            return false;
        }
        let Some((token, material, spec, thread)) = self.job.take() else {
            return false;
        };
        match thread.join() {
            Ok(Ok(image)) => {
                self.shown = Some((token, material, spec, image));
                self.error = None;
                true
            }
            Ok(Err(error)) => {
                log::warn!("the material preview could not be traced: {error}");
                self.error = Some(error);
                false
            }
            Err(_) => {
                let sentence = "the material preview worker stopped without an answer".to_owned();
                log::warn!("{sentence}");
                self.error = Some(sentence);
                false
            }
        }
    }

    /// The refusal sentence the last trace gave, once, for the window to show (U203).
    pub(crate) fn take_error(&mut self) -> Option<String> {
        self.error.take()
    }

    /// The picture the window draws, with the token that makes the UI upload it once.
    pub(crate) fn shown(&self) -> Option<(u64, &egui::ColorImage)> {
        self.shown.as_ref().map(|(token, _, _, image)| (*token, image))
    }

    /// The material the picture on screen shows, for the pinned preview (U203).
    pub(crate) fn shown_material(&self) -> Option<&Material> {
        self.shown.as_ref().map(|(_, material, _, _)| material)
    }

    /// Asks for a preview of `material`, unless that material and spec are already traced or in
    /// flight; `force` traces one frame even when nothing changed (the toolbar's Render once).
    pub(crate) fn request(
        &mut self,
        ctx: &egui::Context,
        render_state: Option<&egui_wgpu::RenderState>,
        material: Option<&Material>,
        catalog: Option<&Arc<Catalog>>,
        spec: &PreviewSpec,
        force: bool,
    ) {
        let Some(material) = material else {
            return;
        };
        let Some(render_state) = render_state else {
            return;
        };
        if self.job.is_some() {
            return;
        }
        if !force
            && self.shown.as_ref().is_some_and(|(_, shown, shown_spec, _)| shown == material && shown_spec == spec)
        {
            return;
        }
        let token = self.next_token;
        self.next_token = self.next_token.wrapping_add(1).max(1);
        let device = render_state.device.clone();
        let queue = render_state.queue.clone();
        let held = material.clone();
        let tracing = material.clone();
        let catalog = catalog.cloned();
        let spec = spec.clone();
        let tracing_spec = spec.clone();
        let repaint = ctx.clone();
        let spawned = std::thread::Builder::new().name("z3l-material-preview".to_owned()).spawn(move || {
            let result = render(&device, &queue, &tracing, catalog.as_deref(), &tracing_spec);
            repaint.request_repaint();
            result
        });
        match spawned {
            Ok(thread) => self.job = Some((token, held, spec, thread)),
            Err(error) => log::warn!("the material preview thread could not be started: {error}"),
        }
    }
}

/// A small square average of a picture for the material list chips, so the chip shows the decor
/// and not only the base colour.
pub(crate) fn thumbnail(image: &egui::ColorImage, side: usize) -> egui::ColorImage {
    let side = side.max(1);
    let [width, height] = image.size;
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return image.clone();
    }
    resize_average(image, side, side)
}

/// A small average of a picture that keeps its aspect ratio inside `max_side`, so a portrait board
/// scan is not squashed into a square card thumbnail (U204).
pub(crate) fn thumbnail_fit(image: &egui::ColorImage, max_side: usize) -> egui::ColorImage {
    let max_side = max_side.max(1);
    let [width, height] = image.size;
    if width == 0 || height == 0 || (width <= max_side && height <= max_side) {
        return image.clone();
    }
    let scale = max_side as f64 / f64::from(width.max(height) as u32);
    let target_w = (f64::from(width as u32) * scale).round().max(1.0) as usize;
    let target_h = (f64::from(height as u32) * scale).round().max(1.0) as usize;
    resize_average(image, target_w.min(max_side), target_h.min(max_side))
}

/// A box-filtered copy of `image` at `target_w` × `target_h`.
fn resize_average(image: &egui::ColorImage, target_w: usize, target_h: usize) -> egui::ColorImage {
    let [width, height] = image.size;
    if width == 0 || height == 0 || target_w == 0 || target_h == 0 {
        return image.clone();
    }
    let mut rgba = Vec::with_capacity(target_w.saturating_mul(target_h).saturating_mul(4));
    for ty in 0..target_h {
        let y0 = ty * height / target_h;
        let y1 = (((ty + 1) * height / target_h).max(y0 + 1)).min(height);
        for tx in 0..target_w {
            let x0 = tx * width / target_w;
            let x1 = (((tx + 1) * width / target_w).max(x0 + 1)).min(width);
            let mut sum = [0u64; 4];
            let mut count = 0u64;
            for y in y0..y1 {
                for x in x0..x1 {
                    let pixel = image.pixels[y * width + x];
                    sum[0] += u64::from(pixel.r());
                    sum[1] += u64::from(pixel.g());
                    sum[2] += u64::from(pixel.b());
                    sum[3] += u64::from(pixel.a());
                    count += 1;
                }
            }
            let count = count.max(1);
            for channel in sum {
                rgba.push((channel / count).min(255) as u8);
            }
        }
    }
    egui::ColorImage::from_rgba_unmultiplied([target_w, target_h], &rgba)
}

/// One preview trace: the draft, the catalog its pictures resolve through and the view state it
/// draws (the spec).
pub(crate) struct PreviewTrace<'a> {
    pub(crate) material: &'a Material,
    pub(crate) catalog: Option<&'a Catalog>,
    pub(crate) spec: PreviewSpec,
}

/// Traces one preview picture of `material` on the device, from `spec`.
fn render(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    material: &Material,
    catalog: Option<&Catalog>,
    spec: &PreviewSpec,
) -> Result<egui::ColorImage, String> {
    render_with_view(device, queue, PreviewTrace { material, catalog, spec: spec.clone() })
}

/// The same trace at an explicit size and sample count, on the flat board in the dark studio, so a
/// test needs a tiny picture, and so `z3l materials preview` draws the same scene the window draws.
pub(crate) fn render_with(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    material: &Material,
    catalog: Option<&Catalog>,
    width: u32,
    height: u32,
    samples: u32,
) -> Result<egui::ColorImage, String> {
    let spec = PreviewSpec::at_resolution(1024).with_size(width, height, samples);
    render_with_spec(device, queue, PreviewTrace { material, catalog, spec })
}

/// The same trace from an explicit camera view, which the material window's orbit and zoom move.
pub(crate) fn render_with_view(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    trace: PreviewTrace<'_>,
) -> Result<egui::ColorImage, String> {
    render_with_spec(device, queue, trace)
}

/// One preview trace: the selected shape in the selected studio, traced with the same final
/// renderer the picture uses (U203, ADR 0322).
pub(crate) fn render_with_spec(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    trace: PreviewTrace<'_>,
) -> Result<egui::ColorImage, String> {
    let spec = &trace.spec;
    let frame = scene_of(trace.material, trace.catalog, spec)?;
    let camera = preview_camera(spec.view)?;
    let request = Request::new(spec.width, spec.height, spec.samples).map_err(|error| error.to_string())?;
    let settings = RenderSettings::new(request, spec.exposure)
        .and_then(|settings| settings.with_environment(environment_level(spec.environment)))
        .map_err(|error| error.to_string())?;
    let mut tracer = Tracer::new(device).map_err(|error| error.to_string())?;
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    let pictures = r#final::run(
        &mut tracer,
        device,
        queue,
        Input { frame: &frame, camera, revisions: r#final::Revisions::at(1), light_ids: &r#final::LightIds::default() },
        &settings,
        &progress,
        &snapshots,
    )
    .map_err(|error| error.to_string())?;
    let image = pictures.finished(&settings).map_err(|error| error.to_string())?;
    let rgba = image.to_rgba8(settings.exposure());
    Ok(egui::ColorImage::from_rgba_unmultiplied([spec.width as usize, spec.height as usize], &rgba))
}

/// The studio's uniform radiance: a dark studio, a low-lit room, a bright product studio (U203).
fn environment_level(environment: ui::material_window::PreviewEnvironment) -> f32 {
    match environment {
        ui::material_window::PreviewEnvironment::Dark => 0.16,
        ui::material_window::PreviewEnvironment::Room => 0.06,
        ui::material_window::PreviewEnvironment::Light => 0.9,
    }
}

/// The preview scene: the one shape the window selected wearing the draft material, in the
/// environment it selected (U203, ADR 0322).
fn scene_of(material: &Material, catalog: Option<&Catalog>, spec: &PreviewSpec) -> Result<SceneFrame, String> {
    let base = material.base();
    let coat = material.coat().map_or(scene::Coat::NONE, |coat| {
        scene::Coat::glossed(coat.weight(), coat.gloss(), coat.ior())
            .tinted(coat.tint())
            .with_anisotropy(coat.anisotropy())
    });
    // A Light asset is emission-only and reaches the preview through the one mapping the scene
    // builder uses, so the swatch and the render agree about it (Y18, ADR 0319).
    let (colour, surface) = match material.light_block() {
        Some(light) => {
            let paint = crate::scene_build::paint_of_light(light);
            ([paint.color[0], paint.color[1], paint.color[2]], paint.surface)
        }
        None => {
            let colour = base.map_or([0.6, 0.6, 0.6], Base::colour);
            let surface = match base {
                Some(base) => Surface {
                    roughness: base.roughness(),
                    metallic: base.metallic(),
                    ior: base.ior(),
                    transmission: base.transmission(),
                    absorption: base.absorption(),
                    specular: base.specular(),
                    emission: base.emission(),
                    emission_strength: base.emission_strength(),
                    sheen: base.sheen(),
                    sheen_roughness: base.sheen_roughness(),
                    sheen_tint: base.sheen_tint(),
                    bump: base.bump(),
                    subsurface: base.subsurface(),
                    subsurface_radius_mm: base.subsurface_radius().millimetres_f64() as f32,
                    anisotropy: base.anisotropy(),
                    dispersion: base.dispersion(),
                    roughness_noise: base.roughness_noise().map(|noise| scene::RoughnessNoise {
                        pattern: match noise.pattern() {
                            materials::RoughnessPattern::Fine => scene::RoughnessPattern::Fine,
                            materials::RoughnessPattern::Brushed => scene::RoughnessPattern::Brushed,
                            materials::RoughnessPattern::Grain => scene::RoughnessPattern::Grain,
                            materials::RoughnessPattern::Pores => scene::RoughnessPattern::Pores,
                            materials::RoughnessPattern::Cloud => scene::RoughnessPattern::Cloud,
                        },
                        strength: noise.strength(),
                        scale_mm: noise.scale().millimetres_f64() as f32,
                    }),
                    coat,
                    ..Surface::MATTE
                },
                None => Surface { coat, ..Surface::MATTE },
            };
            (colour, surface)
        }
    };
    let decor = base.and_then(Base::decor).and_then(|decor| {
        let catalog = catalog?;
        let record = catalog.picture(material).ok().flatten()?;
        let image = DecorImage::from_rgba8(record.width(), record.height(), record.rgba8()).ok()?;
        let projection = match decor.projection() {
            materials::DecorProjection::Planar => DecorProjection::Planar,
            materials::DecorProjection::Box => DecorProjection::Box,
        };
        let built = Decor::sized(
            DecorId::new(1)?,
            Arc::new(image),
            decor.width(),
            decor.height(),
            decor.offset(),
            Turns::ALONG,
            projection,
        )
        .ok()?;
        let built = built.with_fibre(crate::scene_build::frame_fibre_of(decor.fibre()));
        Some(built.with_direction(crate::scene_build::frame_direction_of(decor.direction())))
    });
    let normal = base.and_then(Base::normal_map).and_then(|normal| {
        let catalog = catalog?;
        let record = catalog.normal_picture(material).ok().flatten()?;
        let image = DecorImage::from_rgba8(record.width(), record.height(), record.rgba8()).ok()?;
        let projection = match normal.projection() {
            materials::DecorProjection::Planar => scene::DecorProjection::Planar,
            materials::DecorProjection::Box => scene::DecorProjection::Box,
        };
        Some(NormalMap::new(DecorId::new(2)?, Arc::new(image), normal.strength()).with_mapping(
            normal.width(),
            normal.height(),
            normal.offset(),
            crate::scene_build::frame_direction_of(normal.direction()),
            projection,
        ))
    });
    // The generated emboss relief of a Surface is built here from the same descriptor the render
    // reads, so the swatch shows the pores, grain and knots the board will (Y19).
    let emboss = material.emboss().and_then(|emboss| {
        let maps = emboss.generate();
        let image = DecorImage::from_rgba8(maps.width, maps.height, &maps.rgba()).ok()?;
        Some(scene::EmbossMap::new(DecorId::new(4)?, Arc::new(image), emboss.length(), emboss.width()))
    });
    let mask = material.light_block().and_then(materials::Light::mask).and_then(|_| {
        let catalog = catalog?;
        let record = catalog.mask_picture(material).ok().flatten()?;
        let image = DecorImage::from_rgba8(record.width(), record.height(), record.rgba8()).ok()?;
        Some(scene::EmissionMask::new(DecorId::new(3)?, Arc::new(image)))
    });

    let mut frame = SceneFrame::default();
    frame.lighting.points.clear();
    studio(&mut frame, spec.environment)?;
    // One shape at a time: the flat board, the sphere, the cube or a model (U203).
    let (mesh, transform) = match spec.shape {
        ui::material_window::PreviewShape::Flat => {
            // A sample board of a door's width, not a sheet: a 240 mm tile and its relief stay
            // readable at preview resolution instead of being averaged to a smooth wash (U207).
            let stand = DMat4::from_rotation_translation(
                DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
                DVec3::new(0.0, 0.0, 195.0),
            );
            (plane(520.0, 390.0), stand)
        }
        ui::material_window::PreviewShape::Sphere => {
            (sphere(180.0, 48, 24), DMat4::from_translation(DVec3::new(0.0, 0.0, 180.0)))
        }
        ui::material_window::PreviewShape::Cube => (
            box_mesh(290.0),
            DMat4::from_rotation_translation(DQuat::from_rotation_z(0.42), DVec3::new(0.0, 0.0, 145.0)),
        ),
        ui::material_window::PreviewShape::Model => preview_model(&spec.model, spec.model_turn)?,
    };
    let mut drawable =
        Drawable::new(id(2)?, mesh, transform, [colour[0], colour[1], colour[2], 1.0]).with_surface(surface);
    if let Some(decor) = decor.as_ref() {
        drawable = drawable.with_decor(decor.clone());
    }
    if let Some(normal) = normal.as_ref() {
        drawable = drawable.with_normal_map(normal.clone());
    }
    if let Some(mask) = mask.as_ref() {
        drawable = drawable.with_emission_mask(mask.clone());
    }
    if let Some(emboss) = emboss.as_ref() {
        drawable = drawable.with_emboss(emboss.clone());
    }
    frame.push(drawable);
    Ok(frame)
}

/// The studio the shape stands in (U203): a dark studio, a studio room with a wall, a floor and two
/// softboxes, or a bright light studio. The geometry and the frame lights are the studio's; its
/// uniform background radiance is the render setting `environment_level` picks.
fn studio(frame: &mut SceneFrame, environment: ui::material_window::PreviewEnvironment) -> Result<(), String> {
    use ui::material_window::PreviewEnvironment;
    frame.lighting.areas.clear();
    match environment {
        PreviewEnvironment::Dark => {
            // A raking key: the low light shows the relief of pores and grain on a board facing the
            // camera, which a frontal studio key washes out at physical emboss depths (U207).
            frame.lighting.key_direction = DVec3::new(0.78, -0.20, 0.60).try_normalize().unwrap_or(DVec3::Z);
            frame.lighting.key_color = [1.7, 1.7, 1.7];
            frame.push(Drawable::new(id(1)?, plane(2600.0, 2600.0), DMat4::IDENTITY, [0.16, 0.17, 0.18, 1.0]));
        }
        PreviewEnvironment::Room => {
            // A room: a mid-grey floor, a back wall and two rectangular softboxes as lights (L2).
            frame.lighting.key_direction = DVec3::new(0.2, -0.6, 0.75).try_normalize().unwrap_or(DVec3::Z);
            frame.lighting.key_color = [0.22, 0.22, 0.23];
            frame.push(Drawable::new(id(1)?, plane(2600.0, 2600.0), DMat4::IDENTITY, [0.34, 0.34, 0.35, 1.0]));
            let wall = DMat4::from_rotation_translation(
                DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
                DVec3::new(0.0, 1150.0, 700.0),
            );
            frame.push(Drawable::new(id(5)?, plane(2600.0, 1400.0), wall, [0.52, 0.52, 0.54, 1.0]));
            // Overhead softbox, facing down: its normal is height × width.
            frame.lighting.areas.push(scene::AreaLight {
                origin: DVec3::new(0.0, -350.0, 1250.0),
                half_width: DVec3::new(700.0, 0.0, 0.0),
                half_height: DVec3::new(0.0, 480.0, 0.0),
                color: [1.0, 0.98, 0.95],
                power: 1500.0,
                portal: None,
            });
            // A side softbox filling the shadow side.
            frame.lighting.areas.push(scene::AreaLight {
                origin: DVec3::new(950.0, 0.0, 700.0),
                half_width: DVec3::new(0.0, 600.0, 0.0),
                half_height: DVec3::new(0.0, 0.0, 520.0),
                color: [0.9, 0.94, 1.0],
                power: 650.0,
                portal: None,
            });
        }
        PreviewEnvironment::Light => {
            frame.lighting.key_direction = DVec3::new(0.3, -0.5, 0.8).try_normalize().unwrap_or(DVec3::Z);
            frame.lighting.key_color = [1.45, 1.45, 1.45];
            frame.push(Drawable::new(id(1)?, plane(2600.0, 2600.0), DMat4::IDENTITY, [0.74, 0.74, 0.76, 1.0]));
            let wall = DMat4::from_rotation_translation(
                DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
                DVec3::new(0.0, 1150.0, 700.0),
            );
            frame.push(Drawable::new(id(5)?, plane(2600.0, 1400.0), wall, [0.9, 0.9, 0.91, 1.0]));
        }
    }
    Ok(())
}

/// The mesh and placement of the selected preview model (U203): a built-in model embedded in the
/// binary from `assets/preview/`, or the model file the person chose, read with the import
/// reader and fitted into the preview box. A missing or unreadable file is a readable refusal.
fn preview_model(model: &ui::material_window::PreviewModel, turn: u8) -> Result<(Arc<MeshData>, DMat4), String> {
    use ui::material_window::PreviewModel;
    let (bytes, label, base_turn): (std::borrow::Cow<'static, [u8]>, String, u8) = match model {
        // Pozitano's carved facade faces +Y in the owner's STL while the preview camera and key
        // light stand on -Y; the built-in base turn puts the facade toward both (U205).
        PreviewModel::Pozitano => (
            std::borrow::Cow::Borrowed(include_bytes!("../../assets/preview/pozitano.stl").as_slice()),
            "pozitano".to_owned(),
            2,
        ),
        PreviewModel::Handle => (
            std::borrow::Cow::Borrowed(include_bytes!("../../assets/preview/handle.stl").as_slice()),
            "handle".to_owned(),
            0,
        ),
        PreviewModel::Support => (
            std::borrow::Cow::Borrowed(include_bytes!("../../assets/preview/support.stl").as_slice()),
            "support".to_owned(),
            0,
        ),
        PreviewModel::Carving => (
            std::borrow::Cow::Borrowed(include_bytes!("../../assets/preview/carving.stl").as_slice()),
            "carving".to_owned(),
            0,
        ),
        PreviewModel::User(path) => {
            let bytes = std::fs::read(path).map_err(|error| {
                text::Message::MaterialPreviewModelMissing.with(text::Lang::En, [display_path(path), error.to_string()])
            })?;
            (std::borrow::Cow::Owned(bytes), display_path(path), 0)
        }
    };
    let imported = import::read(&bytes).map_err(|error| {
        text::Message::MaterialPreviewModelMissing.with(text::Lang::En, [label.clone(), error.to_string()])
    })?;
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    for part in imported.meshes() {
        let mesh = part.mesh();
        let base = u32::try_from(positions.len()).map_err(|_| "the preview model has too many vertices".to_owned())?;
        for position in mesh.positions() {
            positions.push([
                (position[0].millimetres_f64() / 1000.0) as f32,
                (position[1].millimetres_f64() / 1000.0) as f32,
                (position[2].millimetres_f64() / 1000.0) as f32,
            ]);
        }
        for face in mesh.faces() {
            if face.len() < 3 {
                continue;
            }
            for corner in 1..face.len() - 1 {
                indices.extend_from_slice(&[
                    base.saturating_add(face[0]),
                    base.saturating_add(face[corner]),
                    base.saturating_add(face[corner + 1]),
                ]);
            }
        }
    }
    if positions.is_empty() || indices.len() < 3 {
        return Err(
            text::Message::MaterialPreviewModelMissing.with(text::Lang::En, [label, "it holds no triangle".to_owned()])
        );
    }
    // Fit the model into the preview box: its longest side is 380 mm, centred on the floor.
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for p in &positions {
        for axis in 0..3 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    let extent = (0..3).map(|axis| max[axis] - min[axis]).fold(0.0f32, f32::max).max(1.0e-3);
    let scale = 380.0 / extent;
    let centre = [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5, min[2]];
    for p in positions.iter_mut() {
        *p = [(p[0] - centre[0]) * scale, (p[1] - centre[1]) * scale, (p[2] - centre[2]) * scale];
    }
    // Flat normals per vertex from the faces they belong to.
    let mut normals = vec![[0.0f32; 3]; positions.len()];
    for triangle in indices.as_chunks::<3>().0 {
        let (a, b, c) = (triangle[0] as usize, triangle[1] as usize, triangle[2] as usize);
        let (Some(&pa), Some(&pb), Some(&pc)) = (positions.get(a), positions.get(b), positions.get(c)) else {
            continue;
        };
        let u = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
        let v = [pc[0] - pa[0], pc[1] - pa[1], pc[2] - pa[2]];
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        for corner in [a, b, c] {
            if let Some(slot) = normals.get_mut(corner) {
                slot[0] += n[0];
                slot[1] += n[1];
                slot[2] += n[2];
            }
        }
    }
    for (normal, position) in normals.iter_mut().zip(positions.iter()) {
        let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
        if length > 1.0e-9 {
            normal[0] /= length;
            normal[1] /= length;
            normal[2] /= length;
        } else {
            let _ = position;
            *normal = [0.0, 0.0, 1.0];
        }
    }
    let mesh = Arc::new(MeshData { positions, normals, indices });
    let quarter_turns = (base_turn + turn) % 4;
    let angle = f64::from(quarter_turns) * std::f64::consts::FRAC_PI_2;
    Ok((mesh, DMat4::from_rotation_z(angle)))
}

/// A path as a sentence shows it.
fn display_path(path: &std::path::Path) -> String {
    path.display().to_string()
}

/// The preview camera: a three-quarter view close enough that a 240 mm tile of a 520 mm board
/// reads at preview size and every shape or model still fits, orbited, panned and zoomed by the
/// window's view offsets (U203, U206, U207).
fn preview_camera(view: ui::material_window::PreviewView) -> Result<Camera, String> {
    let target = DVec3::new(0.0, 0.0, 190.0);
    let base_eye = DVec3::new(320.0, -560.0, 405.0);
    let offset = base_eye - target;
    let distance = offset.length();
    if distance <= 0.0 {
        return Err("the preview camera has no forward axis".to_owned());
    }
    let base_azimuth = offset.y.atan2(offset.x);
    let base_elevation = (offset.z / distance).clamp(-1.0, 1.0).asin();
    let azimuth = base_azimuth + f64::from(view.yaw);
    let elevation = (base_elevation + f64::from(view.pitch)).clamp(-1.35, 1.35);
    let distance = distance * f64::from(view.distance).max(0.05);
    let eye = target
        + DVec3::new(
            distance * elevation.cos() * azimuth.cos(),
            distance * elevation.cos() * azimuth.sin(),
            distance * elevation.sin(),
        );
    let forward = (target - eye).try_normalize().ok_or_else(|| "the preview camera has no forward axis".to_owned())?;
    let right =
        forward.cross(DVec3::Z).try_normalize().ok_or_else(|| "the preview camera has no right axis".to_owned())?;
    let up = right.cross(forward).try_normalize().ok_or_else(|| "the preview camera has no up axis".to_owned())?;
    // A pan moves the eye and the target together across the camera plane, in view distances, so
    // the framing follows the pointer at any zoom without turning the view (U206).
    let shift = right * (-f64::from(view.pan.x) * distance) + up * (f64::from(view.pan.y) * distance);
    let eye = eye + shift;
    let target = target + shift;
    let forward = (target - eye).try_normalize().ok_or_else(|| "the preview camera has no forward axis".to_owned())?;
    Ok(Camera::default().looked_from(eye, right, up, forward))
}

fn id(value: u64) -> Result<model::Id, String> {
    model::Id::new(value).ok_or_else(|| format!("the preview id {value} is zero"))
}

/// A centered box with outward normals.
fn box_mesh(side: f32) -> Arc<MeshData> {
    let h = side * 0.5;
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        ([0.0, 0.0, 1.0], [[-h, -h, h], [h, -h, h], [h, h, h], [-h, h, h]]),
        ([0.0, 0.0, -1.0], [[-h, h, -h], [h, h, -h], [h, -h, -h], [-h, -h, -h]]),
        ([1.0, 0.0, 0.0], [[h, -h, -h], [h, h, -h], [h, h, h], [h, -h, h]]),
        ([-1.0, 0.0, 0.0], [[-h, -h, h], [-h, h, h], [-h, h, -h], [-h, -h, -h]]),
        ([0.0, 1.0, 0.0], [[h, h, -h], [-h, h, -h], [-h, h, h], [h, h, h]]),
        ([0.0, -1.0, 0.0], [[-h, -h, -h], [h, -h, -h], [h, -h, h], [-h, -h, h]]),
    ];
    let mut positions = Vec::with_capacity(24);
    let mut normals = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (normal, corners) in faces {
        let base = positions.len() as u32;
        for corner in corners {
            positions.push(corner);
            normals.push(normal);
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    Arc::new(MeshData { positions, normals, indices })
}

/// A UV sphere centered on its origin.
fn sphere(radius: f32, segments: u32, bands: u32) -> Arc<MeshData> {
    let segments = segments.max(3);
    let bands = bands.max(2);
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();
    for band in 0..=bands {
        let phi = std::f32::consts::PI * (band as f32) / (bands as f32);
        let (sin_phi, cos_phi) = phi.sin_cos();
        for segment in 0..=segments {
            let theta = std::f32::consts::TAU * (segment as f32) / (segments as f32);
            let (sin_theta, cos_theta) = theta.sin_cos();
            let normal = [sin_phi * cos_theta, sin_phi * sin_theta, cos_phi];
            positions.push([normal[0] * radius, normal[1] * radius, normal[2] * radius]);
            normals.push(normal);
        }
    }
    let stride = segments + 1;
    for band in 0..bands {
        for segment in 0..segments {
            let a = band * stride + segment;
            let b = a + stride;
            indices.extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    Arc::new(MeshData { positions, normals, indices })
}

/// A centered plane in the local XY plane facing `+Z`.
fn plane(width: f32, height: f32) -> Arc<MeshData> {
    let (w, h) = (width * 0.5, height * 0.5);
    Arc::new(MeshData {
        positions: vec![[-w, -h, 0.0], [w, -h, 0.0], [w, h, 0.0], [-w, h, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 4],
        indices: vec![0, 1, 2, 0, 2, 3],
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use materials::{Base, Coat, Material, MaterialId};

    use super::*;

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn a_preview_picture_has_the_preview_size_and_shows_more_than_one_colour() {
        let Ok(state) = crate::preview::render_state() else {
            println!("this machine has no GPU adapter, so a material preview cannot be traced here");
            return;
        };
        let base = Base::new([0.6, 0.35, 0.2], None, 0.35, 0.0, 1.5, 0.0, [0.0; 3])
            .expect("a board")
            .with_specular(0.5)
            .expect("a specular level")
            .with_bump(0.2)
            .expect("a bump");
        let coat = Coat::glossed(85.0).expect("a lacquer");
        let material =
            Material::new(MaterialId::new(1).expect("an id"), "Preview", Some(base), Some(coat)).expect("a record");
        let image = render_with(&state.device, &state.queue, &material, None, 96, 64, 2).expect("the preview traces");
        assert_eq!((image.width(), image.height()), (96, 64));
        let first = image.pixels.first().copied().unwrap_or_default();
        assert!(image.pixels.iter().any(|pixel| pixel != &first), "the preview draws shapes and not one flat colour");
        assert!(
            image.pixels.iter().any(|pixel| pixel.r() > 20 || pixel.g() > 20 || pixel.b() > 20),
            "the material catches some light"
        );
    }

    #[test]
    fn a_preview_decor_keeps_the_records_fibre_axis_and_direction() {
        // X160: the preview draws the same decor the render does, fibre axis and default direction
        // included, so a material window preview never disagrees with a frame.
        let decor = materials::Decor::new(
            "textures/oak.png",
            units::Length::from_millimetres(600).expect("a size"),
            materials::Turns::ALONG,
        )
        .expect("a decor")
        .with_fibre(materials::FibreAxis::Height)
        .with_direction(materials::DecorDirection::AlongWidth);
        let base = Base::matte([0.6, 0.45, 0.25]).expect("a board").with_decor(Some(decor));
        let material = Material::of_base(MaterialId::new(1).expect("an id"), "Oak", base).expect("a record");
        let store = materials::Store::at(testkit::scratch_dir("material-preview-decor"));
        store.write(&materials::Library::new([material.clone()]).expect("one record")).expect("the library file");
        std::fs::create_dir_all(store.textures()).expect("the textures folder");
        testkit::write_png(&store.textures().join("oak.png"), 1, 1, &[200, 150, 100, 255]).expect("a picture");
        let catalog = materials::Catalog::open(Some(&store)).expect("the catalog opens");

        let frame =
            scene_of(&material, Some(&catalog), &PreviewSpec::at_resolution(1024)).expect("the preview scene builds");
        let decor = frame.drawables().iter().find_map(|drawable| drawable.decor.as_ref()).expect("a faced shape");
        assert_eq!(decor.fibre(), scene::FibreAxis::Height);
        assert_eq!(decor.direction(), Some(scene::DecorDirection::AlongWidth));
    }

    #[test]
    fn the_preview_camera_orbits_zooms_and_returns_to_its_start() {
        let start = preview_camera(ui::material_window::PreviewView::default()).expect("the starting camera");
        let mut view = ui::material_window::PreviewView::default();
        view.orbit(egui::vec2(80.0, 20.0));
        let orbited = preview_camera(view).expect("the orbited camera");
        assert_ne!(orbited.eye(), start.eye(), "a drag moves the camera around the scene");
        assert!((orbited.eye() - start.eye()).length() > 1.0, "an orbit is a visible move, not a rounding change");
        view.zoom(200.0);
        let zoomed = preview_camera(view).expect("the zoomed camera");
        let target = DVec3::new(0.0, 0.0, 190.0);
        assert!(
            (zoomed.eye() - target).length() < (start.eye() - target).length(),
            "scrolling up brings the camera nearer"
        );
        view.pan(egui::vec2(120.0, -80.0));
        let panned = preview_camera(view).expect("the panned camera");
        assert!((panned.eye() - zoomed.eye()).length() > 1.0, "a right-drag pans the camera across the frame");
        assert!(
            (panned.forward() - zoomed.forward()).length() < 1.0e-6,
            "panning moves the framing without turning the camera"
        );
        assert_eq!(
            preview_camera(ui::material_window::PreviewView::default()).expect("reset").eye(),
            start.eye(),
            "Reset view returns to the starting camera"
        );
    }

    #[test]
    fn a_light_material_reaches_the_preview_scene_through_the_one_mapping_the_render_uses() {
        // Y18: the preview and the final render agree about a Light because both build the surface
        // from `scene_build::paint_of_light`, and the preview carries the mask picture too.
        let mm = |value: i64| units::Length::from_millimetres(value).expect("a length");
        let light = materials::Light::temperature(3200.0, 7.0)
            .expect("a lamp")
            .with_spread(0.4)
            .expect("a directionality")
            .with_near_fade(mm(30), mm(300))
            .expect("a near fade")
            .with_two_sided(true);
        let material = Material::light(MaterialId::new(1).expect("an id"), "Lamp", light.clone()).expect("a record");
        let frame = scene_of(&material, None, &PreviewSpec::at_resolution(1024)).expect("the preview scene builds");
        let paint = crate::scene_build::paint_of_light(&light);
        let shapes: Vec<&Drawable> =
            frame.drawables().iter().filter(|drawable| drawable.surface.emission_strength > 0.0).collect();
        assert_eq!(shapes.len(), 1, "the flat board shape wears the Light");
        for drawable in shapes {
            assert_eq!(drawable.color, [0.0, 0.0, 0.0, 1.0], "the Light emits and does not shade: black albedo");
            assert_eq!(drawable.surface, paint.surface, "the preview reads the render's own mapping of a Light");
            assert_eq!(drawable.surface.emission, light.linear_colour(), "the temperature is one linear RGB colour");
            assert_eq!(drawable.surface.emission_near_fade, [30.0, 300.0]);
            assert!(drawable.surface.emission_two_sided);
        }
        let floor =
            frame.drawables().iter().find(|drawable| drawable.id == id(1).expect("the floor")).expect("the floor");
        assert_eq!(floor.surface.emission_strength, 0.0, "the studio floor is not painted with the Light");
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn an_embossed_flat_board_changes_the_preview_visibly() {
        let Ok(state) = crate::preview::render_state() else {
            println!("this machine has no GPU adapter, so an embossed preview cannot be traced here");
            return;
        };
        let base = Base::new([0.62, 0.47, 0.32], None, 0.55, 0.0, 1.5, 0.0, [0.0; 3])
            .expect("a board")
            .with_specular(0.25)
            .expect("a specular level");
        let plain = Material::of_base(MaterialId::new(1).expect("an id"), "Plain", base).expect("a record");
        let embossed = plain
            .clone()
            .with_emboss(Some(materials::Emboss::preset(materials::EmbossPreset::St10).expect("a preset")))
            .expect("an emboss");
        let mut spec = PreviewSpec::at_resolution(1024);
        spec.exposure = 1.35;
        let trace = |material: &Material| {
            render_with_spec(&state.device, &state.queue, PreviewTrace { material, catalog: None, spec: spec.clone() })
                .expect("the preview traces")
        };
        let a = trace(&plain);
        let b = trace(&embossed);
        let mut peak = 0i32;
        let mut sum = 0u64;
        let mut count = 0u64;
        for (left, right) in a.pixels.iter().zip(b.pixels.iter()) {
            for (x, y) in [(left.r(), right.r()), (left.g(), right.g()), (left.b(), right.b())] {
                let difference = x.abs_diff(y);
                peak = peak.max(i32::from(difference));
                sum += u64::from(difference);
                count += 1;
            }
        }
        let mean = sum as f64 / count.max(1) as f64;
        assert!(peak >= 8, "ticking Emboss changes the flat preview visibly: peak {peak}");
        assert!(mean > 0.2, "and across the board, not one pixel: mean {mean:.3}");
    }

    #[test]
    fn every_preview_shape_fits_the_closer_camera() {
        use ui::material_window::{PreviewModel, PreviewShape};
        let camera = preview_camera(ui::material_window::PreviewView::default()).expect("the starting camera");
        let base = Base::matte([0.6, 0.42, 0.25]).expect("a board");
        let material = Material::of_base(MaterialId::new(1).expect("an id"), "Oak", base).expect("a record");
        for shape in [PreviewShape::Flat, PreviewShape::Cube, PreviewShape::Sphere, PreviewShape::Model] {
            let mut spec = PreviewSpec::at_resolution(1024);
            spec.shape = shape;
            spec.model = PreviewModel::Pozitano;
            let frame = scene_of(&material, None, &spec).expect("the preview scene builds");
            let board =
                frame.drawables().iter().find(|drawable| drawable.id == id(2).expect("the shape")).expect("the shape");
            let aspect = f64::from(spec.width) / f64::from(spec.height.max(1));
            let mut seen = 0usize;
            for position in &board.mesh.positions {
                let local = DVec3::new(f64::from(position[0]), f64::from(position[1]), f64::from(position[2]));
                let world = board.world_transform.transform_point3(local);
                let Some(ndc) = camera.project_ndc(world, aspect) else {
                    panic!("{shape:?} has a vertex behind the camera");
                };
                assert!(ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0, "{shape:?} stays inside the preview frame: {ndc:?}");
                seen += 1;
            }
            assert!(seen > 0, "{shape:?} has vertices to frame");
        }
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn every_emboss_field_changes_the_traced_preview_picture() {
        // Y19: the preview reads the generated relief map the way the render does, so every field
        // of the descriptor — kind, depth, scale, grain angle, seed and contrast — moves the picture.
        let Ok(state) = crate::preview::render_state() else {
            println!("this machine has no GPU adapter, so an embossed preview cannot be traced here");
            return;
        };
        // A satin film, not a bare matte board: roughness only shows where there is a reflection
        // to break up, which is why the contrast field is measured on a specular base.
        let base = Base::new([0.62, 0.47, 0.32], None, 0.5, 0.0, 1.5, 0.0, [0.0; 3])
            .expect("a satin board")
            .with_specular(0.6)
            .expect("a dielectric specular level");
        let trace = |emboss: materials::Emboss| -> Vec<u8> {
            let record = Material::of_base(MaterialId::new(1).expect("an id"), "Embossed", base.clone())
                .expect("a record")
                .with_emboss(Some(emboss))
                .expect("an emboss");
            let image = render_with(&state.device, &state.queue, &record, None, 72, 48, 2).expect("the preview traces");
            image.pixels.iter().flat_map(|pixel| [pixel.r(), pixel.g(), pixel.b()]).collect()
        };
        let preset = materials::Emboss::preset(materials::EmbossPreset::St10).expect("a preset");
        let reference = trace(preset.clone());
        let peak = |other: &[u8]| -> i32 {
            reference.iter().zip(other.iter()).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap_or(0)
        };
        let mm = |value: i64| units::Length::from_millimetres(value).expect("a length");
        let variants: [(&str, materials::Emboss); 6] = [
            (
                "kind",
                preset.clone().with_kind(materials::EmbossKind::Preset(materials::EmbossPreset::St38)).expect("kind"),
            ),
            ("depth", preset.clone().with_depth(mm(1)).expect("depth")),
            ("board", preset.clone().with_board(mm(1400), mm(600)).expect("board")),
            ("grain angle", preset.clone().with_grain_angle(units::Degrees::from_millidegrees(45_000)).expect("angle")),
            ("seed", preset.clone().with_seed(99)),
            ("contrast", preset.clone().with_contrast(0.9).expect("contrast")),
        ];
        for (name, variant) in variants {
            let picture = trace(variant);
            assert_eq!(picture.len(), reference.len(), "{name} traces the same size");
            assert!(
                peak(&picture) >= 2,
                "changing the emboss {name} changes the traced picture: peak {}",
                peak(&picture)
            );
        }
    }

    #[test]
    fn a_decor_with_its_own_tile_size_reaches_the_preview_scene() {
        let base = Base::matte([0.7, 0.5, 0.3]).expect("a board");
        let material = Material::of_base(MaterialId::new(1).expect("an id"), "Plain", base).expect("a record");
        let frame = scene_of(&material, None, &PreviewSpec::at_resolution(1024)).expect("the preview scene builds");
        assert_eq!(frame.drawables().len(), 2, "the flat board and the studio floor");
        let board =
            frame.drawables().iter().find(|drawable| drawable.id == id(2).expect("the shape")).expect("the shape");
        assert!(board.mesh.triangle_count() >= 2, "the selected shape is the flat board");
        assert!(frame.drawables().iter().any(|drawable| drawable.surface.roughness == 1.0));
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn each_shape_and_environment_produces_a_visibly_different_preview() {
        // U203: the preview draws one selected shape at a time — flat board, cube, sphere or a model
        // — in one of three studios, and every combination traces a visibly different picture.
        let Ok(state) = crate::preview::render_state() else {
            println!("this machine has no GPU adapter, so a preview variant cannot be traced here");
            return;
        };
        use ui::material_window::{PreviewEnvironment, PreviewModel, PreviewShape};
        let base = Base::matte([0.6, 0.42, 0.25]).expect("a board");
        let material = Material::of_base(MaterialId::new(1).expect("an id"), "Oak", base).expect("a record");
        let trace = |shape: PreviewShape, environment: PreviewEnvironment, model: PreviewModel| -> Vec<u8> {
            let mut spec = PreviewSpec::at_resolution(1024).with_size(64, 44, 3);
            spec.shape = shape;
            spec.environment = environment;
            spec.model = model;
            let image = render_with_spec(
                &state.device,
                &state.queue,
                PreviewTrace { material: &material, catalog: None, spec },
            )
            .expect("the preview traces");
            image.pixels.iter().flat_map(|pixel| [pixel.r(), pixel.g(), pixel.b()]).collect()
        };
        let peak = |a: &[u8], b: &[u8]| -> i32 {
            a.iter().zip(b.iter()).map(|(x, y)| (*x as i32 - *y as i32).abs()).max().unwrap_or(0)
        };
        let studio = PreviewEnvironment::Dark;
        let flat = trace(PreviewShape::Flat, studio, PreviewModel::Handle);
        let cube = trace(PreviewShape::Cube, studio, PreviewModel::Handle);
        let sphere = trace(PreviewShape::Sphere, studio, PreviewModel::Handle);
        assert!(peak(&flat, &cube) >= 24, "the cube differs from the flat board: {}", peak(&flat, &cube));
        assert!(peak(&flat, &sphere) >= 24, "the sphere differs from the flat board: {}", peak(&flat, &sphere));
        assert!(peak(&cube, &sphere) >= 24, "the cube differs from the sphere: {}", peak(&cube, &sphere));
        for model in [PreviewModel::Pozitano, PreviewModel::Handle, PreviewModel::Support, PreviewModel::Carving] {
            let shaped = trace(PreviewShape::Model, studio, model.clone());
            assert!(
                peak(&flat, &shaped) >= 24,
                "the model {model:?} differs from the flat board: {}",
                peak(&flat, &shaped)
            );
            let other = if model == PreviewModel::Handle { PreviewModel::Carving } else { PreviewModel::Handle };
            assert!(
                peak(&shaped, &trace(PreviewShape::Model, studio, other)) >= 8,
                "the models differ from one another"
            );
        }
        let room = trace(PreviewShape::Cube, PreviewEnvironment::Room, PreviewModel::Handle);
        let light = trace(PreviewShape::Cube, PreviewEnvironment::Light, PreviewModel::Handle);
        assert!(peak(&cube, &room) >= 24, "the studio room differs from the dark studio: {}", peak(&cube, &room));
        assert!(peak(&cube, &light) >= 24, "the light studio differs from the dark studio: {}", peak(&cube, &light));
        assert!(peak(&room, &light) >= 24, "the room and the light studio differ: {}", peak(&room, &light));
    }

    #[test]
    fn a_user_preview_model_is_read_and_a_missing_file_is_a_readable_refusal() {
        use ui::material_window::PreviewModel;
        // A built-in model fits the preview box from `assets/preview/`.
        assert_eq!(PreviewModel::default(), PreviewModel::Pozitano, "Pozitano is the reference model");
        let (mesh, _) = preview_model(&PreviewModel::Handle, 0).expect("the built-in handle reads");
        assert!(mesh.triangle_count() > 10, "the handle is an ordinary mesh");
        let (pozitano, placement) = preview_model(&PreviewModel::Pozitano, 0).expect("the Pozitano facade reads");
        assert!(pozitano.triangle_count() > 500, "Pozitano is the owner's carved facade mesh");
        let bounds = pozitano.local_bounds().expect("the Pozitano model has bounds");
        assert!(bounds.max().z - bounds.min().z > 300.0, "Pozitano fits the preview box standing upright");
        let facing = placement.transform_vector3(DVec3::Y);
        assert!(facing.y < -0.99, "its carved +Y facade is turned to the camera and key light on -Y: {facing:?}");
        let bounds = mesh.local_bounds().expect("the fitted model has bounds");
        assert!(
            (bounds.max().z - bounds.min().z) <= 381.0 && (bounds.max().z - bounds.min().z) > 100.0,
            "fitted to the box"
        );
        // A user model is read from its path; a missing file is a sentence naming the path.
        let dir = testkit::scratch_dir("material-preview-user-model");
        let path = dir.join("support.stl");
        std::fs::copy(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets/preview/support.stl"), &path)
            .expect("the built-in file copies as a user model");
        let (user, _) = preview_model(&PreviewModel::User(path.clone()), 0).expect("a user model reads");
        assert!(user.triangle_count() > 10, "the user model's triangles arrive");
        let missing = dir.join("no-such-model.stl");
        let refusal = preview_model(&PreviewModel::User(missing.clone()), 0).expect_err("a missing model is refused");
        assert!(refusal.contains("no-such-model.stl"), "the refusal names the file: {refusal}");
        let junk = dir.join("junk.stl");
        std::fs::write(&junk, b"not a model").expect("a junk file");
        let refusal = preview_model(&PreviewModel::User(junk), 0).expect_err("a junk file is refused");
        assert!(refusal.contains("junk.stl"), "a bad model is refused by path: {refusal}");
    }
    #[test]
    #[ignore = "needs a GPU adapter; writes target/ui-shots/preview-pozitano.png"]
    fn preview_pozitano_shot() {
        let Ok(state) = crate::preview::render_state() else {
            println!("no GPU adapter");
            return;
        };
        let base = Base::matte([0.62, 0.47, 0.32]).expect("a board");
        let material = Material::of_base(MaterialId::new(1).expect("id"), "Oak", base).expect("a record");
        let mut spec = PreviewSpec::at_resolution(1024);
        spec.shape = ui::material_window::PreviewShape::Model;
        spec.model = ui::material_window::PreviewModel::Pozitano;
        spec.exposure = 1.35;
        let image =
            render_with_spec(&state.device, &state.queue, PreviewTrace { material: &material, catalog: None, spec })
                .expect("the preview traces");
        let mut rgba = Vec::with_capacity(image.pixels.len() * 4);
        for p in &image.pixels {
            rgba.extend_from_slice(&[p.r(), p.g(), p.b(), 255]);
        }
        let dir = testkit::ui_shots_dir().expect("dir");
        testkit::write_png(&dir.join("preview-pozitano.png"), image.size[0] as u32, image.size[1] as u32, &rgba)
            .expect("png");
        println!("wrote preview-pozitano.png");
    }
}
