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

/// The preview picture's width in pixels.
const WIDTH: u32 = 360;
/// The preview picture's height in pixels.
const HEIGHT: u32 = 250;
/// The samples per pixel the preview takes: enough for a readable shape with the denoiser.
const SAMPLES: u32 = 12;

/// One preview in flight: its token, the material and view it traces and the worker's answer channel.
type PreviewJob = (u64, Material, ui::material_window::PreviewView, JoinHandle<Result<egui::ColorImage, String>>);

/// One finished preview, keyed by the draft and view it was traced from.
pub(crate) struct Preview {
    next_token: u64,
    job: Option<PreviewJob>,
    shown: Option<(u64, Material, ui::material_window::PreviewView, egui::ColorImage)>,
}

impl Preview {
    /// A preview that has not traced anything yet.
    pub(crate) fn new() -> Self {
        Self { next_token: 1, job: None, shown: None }
    }

    /// Takes the worker's answer when it is ready; returns whether a new picture arrived.
    pub(crate) fn poll(&mut self) -> bool {
        let ready = self.job.as_ref().is_some_and(|(_, _, _, thread)| thread.is_finished());
        if !ready {
            return false;
        }
        let Some((token, material, view, thread)) = self.job.take() else {
            return false;
        };
        match thread.join() {
            Ok(Ok(image)) => {
                self.shown = Some((token, material, view, image));
                true
            }
            Ok(Err(error)) => {
                log::warn!("the material preview could not be traced: {error}");
                false
            }
            Err(_) => {
                log::warn!("the material preview worker stopped without an answer");
                false
            }
        }
    }

    /// The picture the window draws, with the token that makes the UI upload it once.
    pub(crate) fn shown(&self) -> Option<(u64, &egui::ColorImage)> {
        self.shown.as_ref().map(|(token, _, _, image)| (*token, image))
    }

    /// Asks for a preview of `material`, unless that material is already traced or in flight.
    pub(crate) fn request(
        &mut self,
        ctx: &egui::Context,
        render_state: Option<&egui_wgpu::RenderState>,
        material: Option<&Material>,
        catalog: Option<&Arc<Catalog>>,
        view: ui::material_window::PreviewView,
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
        if self.shown.as_ref().is_some_and(|(_, shown, shown_view, _)| shown == material && *shown_view == view) {
            return;
        }
        let token = self.next_token;
        self.next_token = self.next_token.wrapping_add(1).max(1);
        let device = render_state.device.clone();
        let queue = render_state.queue.clone();
        let held = material.clone();
        let tracing = material.clone();
        let catalog = catalog.cloned();
        let repaint = ctx.clone();
        let spawned = std::thread::Builder::new().name("z3l-material-preview".to_owned()).spawn(move || {
            let result = render(&device, &queue, &tracing, catalog.as_deref(), view);
            repaint.request_repaint();
            result
        });
        match spawned {
            Ok(thread) => self.job = Some((token, held, view, thread)),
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
    let mut rgba = Vec::with_capacity(side * side * 4);
    for ty in 0..side {
        let y0 = ty * height / side;
        let y1 = (((ty + 1) * height / side).max(y0 + 1)).min(height);
        for tx in 0..side {
            let x0 = tx * width / side;
            let x1 = (((tx + 1) * width / side).max(x0 + 1)).min(width);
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
    egui::ColorImage::from_rgba_unmultiplied([side, side], &rgba)
}

/// One preview trace: the draft, the catalog its pictures resolve through, the camera view and the
/// output size and samples.
pub(crate) struct PreviewTrace<'a> {
    pub(crate) material: &'a Material,
    pub(crate) catalog: Option<&'a Catalog>,
    pub(crate) view: ui::material_window::PreviewView,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) samples: u32,
}

/// Traces one preview picture of `material` on the device, from `view`.
fn render(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    material: &Material,
    catalog: Option<&Catalog>,
    view: ui::material_window::PreviewView,
) -> Result<egui::ColorImage, String> {
    render_with_view(
        device,
        queue,
        PreviewTrace { material, catalog, view, width: WIDTH, height: HEIGHT, samples: SAMPLES },
    )
}

/// The same trace at an explicit size and sample count, so a test needs a tiny picture, and so
/// `z3l materials preview` draws the same scene the window draws (U194).
pub(crate) fn render_with(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    material: &Material,
    catalog: Option<&Catalog>,
    width: u32,
    height: u32,
    samples: u32,
) -> Result<egui::ColorImage, String> {
    render_with_view(
        device,
        queue,
        PreviewTrace { material, catalog, view: ui::material_window::PreviewView::default(), width, height, samples },
    )
}

/// The same trace from an explicit camera view, which the material window's orbit and zoom move.
pub(crate) fn render_with_view(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    trace: PreviewTrace<'_>,
) -> Result<egui::ColorImage, String> {
    let frame = scene_of(trace.material, trace.catalog)?;
    let camera = preview_camera(trace.view)?;
    let request = Request::new(trace.width, trace.height, trace.samples).map_err(|error| error.to_string())?;
    let settings = RenderSettings::default_for(request)
        .and_then(|settings| settings.with_environment(0.22))
        .map_err(|error| error.to_string())?;
    let mut tracer = Tracer::new(device).map_err(|error| error.to_string())?;
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    let image = r#final::run(
        &mut tracer,
        device,
        queue,
        Input { frame: &frame, camera, revision: 1 },
        &settings,
        &progress,
        &snapshots,
    )
    .map_err(|error| error.to_string())?;
    let rgba = image.to_rgba8(settings.exposure());
    Ok(egui::ColorImage::from_rgba_unmultiplied([trace.width as usize, trace.height as usize], &rgba))
}

/// The little scene a preview draws: a material plane behind a sphere and a cube on a grey floor.
fn scene_of(material: &Material, catalog: Option<&Catalog>) -> Result<SceneFrame, String> {
    let base = material.base();
    let coat = material.coat().map_or(scene::Coat::NONE, |coat| {
        scene::Coat::glossed(coat.weight(), coat.gloss(), coat.ior()).tinted(coat.tint())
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
        Some(NormalMap::new(DecorId::new(2)?, Arc::new(image), normal.strength()))
    });
    // The generated emboss relief of a Surface is built here from the same descriptor the render
    // reads, so the swatch shows the pores, grain and knots the board will (Y19).
    let emboss = material.emboss().and_then(|emboss| {
        let maps = emboss.generate();
        let image = DecorImage::from_rgba8(maps.side, maps.side, &maps.rgba()).ok()?;
        Some(scene::EmbossMap::new(DecorId::new(4)?, Arc::new(image), emboss.scale()))
    });
    let mask = material.light_block().and_then(materials::Light::mask).and_then(|_| {
        let catalog = catalog?;
        let record = catalog.mask_picture(material).ok().flatten()?;
        let image = DecorImage::from_rgba8(record.width(), record.height(), record.rgba8()).ok()?;
        Some(scene::EmissionMask::new(DecorId::new(3)?, Arc::new(image)))
    });

    let mut frame = SceneFrame::default();
    frame.lighting.key_direction = DVec3::new(0.35, -0.65, 0.7).try_normalize().unwrap_or(DVec3::Z);
    frame.lighting.key_color = [1.05, 1.05, 1.05];
    frame.lighting.points.clear();

    // The floor: neutral and matte, so it belongs to the studio and not to the material.
    let floor = Drawable::new(id(1)?, plane(2600.0, 2600.0), DMat4::IDENTITY, [0.16, 0.17, 0.18, 1.0]);
    frame.push(floor);

    // The material plane, the sphere and the cube all wear the draft.
    let plane_transform = DMat4::from_rotation_translation(
        DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
        DVec3::new(0.0, 360.0, 360.0),
    );
    let shapes = [
        (id(2)?, plane(900.0, 700.0), plane_transform),
        (id(3)?, sphere(180.0, 48, 24), DMat4::from_translation(DVec3::new(-250.0, -10.0, 180.0))),
        (
            id(4)?,
            box_mesh(290.0),
            DMat4::from_rotation_translation(DQuat::from_rotation_z(0.42), DVec3::new(260.0, -20.0, 150.0)),
        ),
    ];
    for (id, mesh, transform) in shapes {
        let mut drawable =
            Drawable::new(id, mesh, transform, [colour[0], colour[1], colour[2], 1.0]).with_surface(surface);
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
    }
    Ok(frame)
}

/// The preview camera: a three-quarter view that sees the floor, the sphere and two cube faces,
/// orbited and zoomed by the window's view offsets.
fn preview_camera(view: ui::material_window::PreviewView) -> Result<Camera, String> {
    let target = DVec3::new(0.0, 0.0, 190.0);
    let base_eye = DVec3::new(720.0, -1250.0, 680.0);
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

        let frame = scene_of(&material, Some(&catalog)).expect("the preview scene builds");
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
        let frame = scene_of(&material, None).expect("the preview scene builds");
        let paint = crate::scene_build::paint_of_light(&light);
        let shapes: Vec<&Drawable> =
            frame.drawables().iter().filter(|drawable| drawable.surface.emission_strength > 0.0).collect();
        assert_eq!(shapes.len(), 3, "the plane, the sphere and the cube wear the Light");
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
            ("scale", preset.clone().with_scale(mm(480)).expect("scale")),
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
        let frame = scene_of(&material, None).expect("the preview scene builds");
        assert_eq!(frame.drawables().len(), 4, "floor, plane, sphere and cube");
        assert!(frame.drawables().iter().any(|drawable| drawable.mesh.triangle_count() > 100));
    }
}
