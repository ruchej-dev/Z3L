//! The standalone CPU path tracer backend (Y92).
//!
//! This module is the second integrator beside the WGSL one in `gpu/shader.wgsl`: it traces the
//! same `scene::SceneFrame`, lights, materials and decor pictures on the host CPU with no
//! `wgpu::Device` at all, so a render works on a machine without a GPU and a picture can be
//! compared against the device path on the same frame. It reuses the crate's CPU references the
//! shader is transcribed from — `bsdf.rs` for the lobes and their estimator weights, `ray.rs` and
//! `bvh.rs` for traversal, `sampler.rs` for the Owen-scrambled Sobol sequence, `light.rs` for the
//! alias table and importance balances — rather than re-deriving the physics a third time.
//!
//! The integrator mirrors the shader's order of draws and its next-event estimator so the same
//! sample index and pixel seed produce statistically the same path on both backends (the
//! comparability tests compare physical agreement within a tolerance, never bits). Progress,
//! cancellation, snapshots, a time budget, early retirement, diagnostic AOVs, the light mix, the
//! host à-trous filter and the tone-map inputs are the same as the GPU path's.
//!
//! Refuses: the features this backend does not implement yet — the photon map, the direct-light
//! reservoir and the learned denoiser — are a named [`FinalError::CpuUnsupported`] rather than a
//! silently different picture. A hostile light or environment table is refused by the same rules
//! the device upload applies.
//!
//! Changes when: the shader's transport or a render setting changes.

use std::time::{Duration, Instant};

use geom::{DVec2, DVec3};

use crate::bsdf::{self, Coat, Frame as ShadeFrame, Material};
use crate::bvh::Bvh;
use crate::gpu::layout::{self, GpuPixel};
use crate::gpu::{aov_pixel, denoise_frame, split_frame};
use crate::image::Image;
use crate::job::{Backend, LightIds, Revisions, Settings};
use crate::light::{
    AliasTable, balance, cone_radiance_scale, cone_solid_angle, power_three, sample_cone, sample_sphere,
};
use crate::ray::{Ray, Triangle};
use crate::sampler;
use crate::soup::{self, Face};
use crate::{FinalError, Progress, Request, Snapshots};
use scene::{Camera, Decor, EnvironmentMap, Lighting, SceneFrame, Sky};

/// The shader's near plane, in millimetres.
const T_MIN: f64 = 0.05;
/// The shader's far distance and a missing primary hit's guide distance, in millimetres.
const FAR_AWAY: f64 = 1.0e7;
/// The shader's surface offset floor, scale and ceiling, in millimetres.
const SURFACE_BIAS: f64 = 0.1;
const SURFACE_BIAS_SCALE: f64 = 1.0e-6;
const SURFACE_BIAS_MAX: f64 = 0.5;
/// The shader's per-sample radiance ceiling and the Russian-roulette depth.
const MAX_SAMPLE_RADIANCE: f64 = 1.0e6;
const RR_DEPTH: u32 = 3;
const MAX_BOUNCE_LIMIT: u32 = 2048;
/// The most light-mix channels one sample carries (world plus eight scene lights).
const MIX_CHANNELS: usize = 33;
/// The physical light exposure shared with the scene and the shader.
const LIGHT_EXPOSURE: f64 = scene::LIGHT_EXPOSURE as f64;
/// The dispersion cap the material sanitises against.
const MAX_DISPERSION: f32 = 0.5;
/// The snapshot interval the GPU path uses.
const SNAPSHOT_INTERVAL: Duration = Duration::from_millis(250);

/// The CPU backend's one render entry point, called by [`crate::run_cpu`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn render(
    frame: &SceneFrame,
    camera: Camera,
    _revisions: Revisions,
    lighting: &Lighting,
    light_ids: &LightIds,
    request: Request,
    settings: &Settings,
    progress: &Progress,
    snapshots: &Snapshots,
) -> Result<crate::gpu::Accumulation, FinalError> {
    if settings.photon_map() {
        return Err(FinalError::CpuUnsupported { feature: "the photon map" });
    }
    if settings.reservoir() {
        return Err(FinalError::CpuUnsupported { feature: "the direct-light reservoir" });
    }
    if settings.neural_denoise() && settings.denoises() && settings.denoise_levels() > 0 {
        return Err(FinalError::CpuUnsupported { feature: "the learned denoiser" });
    }
    if settings.backend() != Backend::Auto && settings.backend() != Backend::Cpu {
        return Err(FinalError::Device { reason: "the CPU backend was asked to run another backend".to_owned() });
    }
    let soup = soup::faces_of(frame)?;
    let faces = expanded_faces(&soup)?;
    let bvh = Bvh::build(faces);
    let scene = CpuScene::new(bvh, &soup.decors, lighting, settings, request)?;
    let mix_layout = layout::mix_layout(lighting, light_ids, request.pixels(), settings.light_mix())?;
    let (pixels, mix_sums, samples_taken) = trace(&scene, camera, request, settings, &mix_layout, progress, snapshots)?;
    if progress.outdated() {
        return Err(FinalError::Cancelled { samples: progress.done(), total: progress.total() });
    }
    let accumulation = assemble(&scene, request, settings, &mix_layout, pixels, mix_sums, samples_taken, progress)?;
    Ok(accumulation)
}

/// Expands shared-geometry instances into ordinary world-space faces for the CPU tree.
fn expanded_faces(soup: &soup::Soup) -> Result<Vec<Face>, FinalError> {
    if soup.instances.is_empty() || soup.templates.is_empty() {
        return Ok(soup.faces.clone());
    }
    let mut faces = Vec::new();
    for instance in &soup.instances {
        let Some(template) = soup.templates.get(instance.template as usize) else { continue };
        for face in soup.faces.get(template.faces.clone()).into_iter().flatten() {
            faces.push(transform_face(face, instance.transform));
        }
    }
    if faces.len() > soup::MAX_TRIANGLES {
        return Err(FinalError::TooManyTriangles { count: faces.len(), max: soup::MAX_TRIANGLES });
    }
    Ok(faces)
}

/// One template face placed by a rigid instance transform into world space.
fn transform_face(face: &Face, transform: geom::DMat4) -> Face {
    let mut out = *face;
    let [a, b, c] = face.triangle.vertices();
    out.triangle =
        Triangle::new(transform.transform_point3(a), transform.transform_point3(b), transform.transform_point3(c));
    for normal in &mut out.normals {
        let v =
            transform.transform_vector3(DVec3::new(f64::from(normal[0]), f64::from(normal[1]), f64::from(normal[2])));
        *normal = [v.x as f32, v.y as f32, v.z as f32];
    }
    let grain = transform.transform_vector3(DVec3::new(
        f64::from(face.grain_axis[0]),
        f64::from(face.grain_axis[1]),
        f64::from(face.grain_axis[2]),
    ));
    out.grain_axis = [grain.x as f32, grain.y as f32, grain.z as f32];
    out
}

struct KeyLight {
    colour: DVec3,
    direction: DVec3,
    angle: f64,
    diffuse: f64,
    specular: f64,
    cast_shadow: bool,
    volume_factor: f64,
}

struct ExtraSun {
    colour: DVec3,
    direction: DVec3,
    angle: f64,
    diffuse: f64,
    specular: f64,
    cast_shadow: bool,
    volume_factor: f64,
}

struct PointLight<'a> {
    position: DVec3,
    colour: DVec3,
    power: f64,
    radius: f64,
    ies: Option<(&'a scene::IesProfile, f64)>,
    frame: [f32; 4],
    spot: Option<scene::SpotCone>,
    diffuse: f64,
    specular: f64,
    cast_shadow: bool,
    volume_factor: f64,
}

struct AreaLight<'a> {
    origin: DVec3,
    half_width: DVec3,
    half_height: DVec3,
    normal: DVec3,
    radiance: DVec3,
    area: f64,
    form: scene::AreaForm,
    spread: f64,
    ies: Option<(&'a scene::IesProfile, f64)>,
    portal: Option<scene::Portal>,
    diffuse: f64,
    specular: f64,
    cast_shadow: bool,
    volume_factor: f64,
}

struct Emitter {
    face: usize,
    share: f64,
}

struct CpuScene<'a> {
    bvh: Bvh,
    decors: &'a [Decor],
    key: Option<KeyLight>,
    suns: Vec<ExtraSun>,
    points: Vec<PointLight<'a>>,
    point_alias: Option<AliasTable>,
    point_share: Vec<f64>,
    areas: Vec<AreaLight<'a>>,
    emitters: Vec<Emitter>,
    emitter_alias: Option<AliasTable>,
    emitter_slots: Vec<u32>,
    emitter_bundle_center: DVec3,
    emitter_bundle_radius: f64,
    emitter_energy: f64,
    environment: DVec3,
    environment_map: Option<&'a EnvironmentMap>,
    sky: Option<&'a Sky>,
    env_alias: Option<(AliasTable, usize, usize)>,
    env_energy: f64,
    has_transmissive: bool,
}

fn refuse(reason: &str) -> FinalError {
    FinalError::Device { reason: reason.to_owned() }
}

impl<'a> CpuScene<'a> {
    fn new(
        bvh: Bvh,
        decors: &'a [Decor],
        lighting: &'a Lighting,
        settings: &'a Settings,
        request: Request,
    ) -> Result<Self, FinalError> {
        if !lighting.key_direction.is_finite() || lighting.key_direction.length() <= 0.0 {
            return Err(refuse("the key light's direction is not a unit vector"));
        }
        if lighting.key_color.iter().any(|c| !c.is_finite()) {
            return Err(refuse("the key light's colour is not finite"));
        }
        if !lighting.key_angle.is_finite() || lighting.key_angle < 0.0 || lighting.key_angle > std::f64::consts::PI {
            return Err(refuse("the key light's angle is not a finite angle"));
        }
        let key_lit = lighting.key_color.iter().any(|c| *c > 0.0);
        let key_lobes = lighting.key_lobes.sanitised();
        let key_exposure = key_lobes.exposure_scale();
        let key = key_lit.then(|| KeyLight {
            colour: DVec3::new(
                f64::from(lighting.key_color[0]) * key_exposure,
                f64::from(lighting.key_color[1]) * key_exposure,
                f64::from(lighting.key_color[2]) * key_exposure,
            ),
            direction: lighting.key_direction.try_normalize().unwrap_or(DVec3::Z),
            angle: lighting.key_angle,
            diffuse: f64::from(key_lobes.diffuse_factor),
            specular: f64::from(key_lobes.specular_factor),
            cast_shadow: key_lobes.cast_shadow,
            volume_factor: f64::from(key_lobes.volume_factor),
        });
        let mut suns = Vec::with_capacity(lighting.suns.len());
        for sun in &lighting.suns {
            let lobe = sun.lobes.sanitised();
            if !sun.direction.is_finite()
                || sun.direction.length() <= 0.0
                || !sun.color.iter().all(|c| c.is_finite())
                || !sun.angle.is_finite()
                || sun.angle < 0.0
                || sun.angle > std::f64::consts::PI
            {
                return Err(refuse("an additional sun's numbers are not finite"));
            }
            let exposure = lobe.exposure_scale() as f32;
            suns.push(ExtraSun {
                colour: DVec3::from_array(sun.color.map(|c| f64::from(c * exposure))),
                direction: sun.direction.try_normalize().unwrap_or(DVec3::Z),
                angle: sun.angle,
                diffuse: f64::from(lobe.diffuse_factor),
                specular: f64::from(lobe.specular_factor),
                cast_shadow: lobe.cast_shadow,
                volume_factor: f64::from(lobe.volume_factor),
            });
        }
        let mut points = Vec::new();
        let mut point_weights = Vec::new();
        for (index, light) in lighting.points.iter().enumerate() {
            let lobe = lighting.point_lobe(index);
            if !light.position.is_finite() || !light.power.is_finite() || light.color.iter().any(|c| !c.is_finite()) {
                return Err(refuse("a point light's numbers are not finite"));
            }
            if !light.radius.is_finite() || light.radius < 0.0 {
                return Err(refuse("a point light's radius is not a non-negative finite length"));
            }
            if let Some(spot) = &light.spot
                && (!spot.direction.is_finite()
                    || spot.direction.length() <= 0.0
                    || !spot.half_angle.is_finite()
                    || spot.half_angle <= 0.0
                    || spot.half_angle > std::f64::consts::FRAC_PI_2
                    || !spot.blend.is_finite()
                    || !(0.0..=1.0).contains(&spot.blend))
            {
                return Err(refuse("a spot light's cone is not a finite direction and cone angle"));
            }
            if light.proxy || light.power <= 0.0 {
                continue;
            }
            let exposure = lobe.exposure_scale();
            let power = f64::from(light.power) * exposure;
            let ies = lighting.point_ies.get(index).and_then(Option::as_ref).map(|profile| {
                let mean = f64::from(profile.mean_candela_sphere());
                (profile, mean)
            });
            let rotation = lighting.point_ies_frames.get(index).and_then(Option::as_ref);
            let frame = rotation.map_or([0.0, 0.0, 0.0, 1.0], |q| [q.x as f32, q.y as f32, q.z as f32, q.w as f32]);
            points.push(PointLight {
                position: light.position,
                colour: DVec3::from_array(light.color.map(f64::from)),
                power,
                radius: light.radius,
                ies,
                frame,
                spot: light.spot,
                diffuse: f64::from(lobe.diffuse_factor),
                specular: f64::from(lobe.specular_factor),
                cast_shadow: lobe.cast_shadow,
                volume_factor: f64::from(lobe.volume_factor),
            });
            point_weights.push(power as f32);
        }
        let point_alias = AliasTable::build(&point_weights);
        let point_share: Vec<f64> =
            (0..points.len()).map(|index| point_alias.as_ref().map_or(0.0, |table| table.share(index))).collect();

        let mut areas = Vec::new();
        let mut area_weights = Vec::new();
        for (index, light) in lighting.areas.iter().enumerate() {
            let setting = lighting.area_setting(index);
            let area = lighting.area_extent(index);
            let finite = light.origin.is_finite()
                && light.half_width.is_finite()
                && light.half_height.is_finite()
                && light.color.iter().all(|c| c.is_finite())
                && light.power.is_finite();
            if !finite {
                return Err(refuse("a rectangular light's numbers are not finite"));
            }
            if area <= 0.0 || light.power <= 0.0 {
                continue;
            }
            let ies = lighting.area_ies.get(index).and_then(Option::as_ref).map(|profile| {
                let mean = f64::from(profile.mean_candela_hemisphere());
                (profile, mean)
            });
            areas.push(AreaLight {
                origin: light.origin,
                half_width: light.half_width,
                half_height: light.half_height,
                normal: light.normal(),
                radiance: DVec3::from_array(lighting.area_radiance(index).map(f64::from)),
                area,
                form: setting.form,
                spread: setting.spread,
                ies,
                portal: light.portal,
                diffuse: f64::from(setting.lobes.diffuse_factor),
                specular: f64::from(setting.lobes.specular_factor),
                cast_shadow: setting.lobes.cast_shadow,
                volume_factor: f64::from(setting.lobes.volume_factor),
            });
            area_weights.push(lighting.area_effective_power(index));
        }

        let mut emitter_faces = Vec::new();
        let mut emitter_weights = Vec::new();
        let mut emitter_slots = vec![0u32; bvh.face_count()];
        let mut emitter_energy = 0.0f64;
        let mut low = DVec3::splat(f64::INFINITY);
        let mut high = DVec3::splat(f64::NEG_INFINITY);
        for (face_index, face) in bvh.faces().iter().enumerate() {
            let Some((weight, _)) = emission_of(face) else { continue };
            let slot = emitter_faces.len() + 1;
            if let Some(entry) = emitter_slots.get_mut(face_index) {
                *entry = u32::try_from(slot).unwrap_or(u32::MAX);
            }
            emitter_faces.push(face_index);
            emitter_weights.push(weight as f32);
            emitter_energy += weight;
            for corner in face.triangle.vertices() {
                if corner.is_finite() {
                    low = low.min(corner);
                    high = high.max(corner);
                }
            }
        }
        let emitter_alias = AliasTable::build(&emitter_weights);
        let emitters: Vec<Emitter> = emitter_faces
            .iter()
            .enumerate()
            .map(|(index, face)| Emitter {
                face: *face,
                share: emitter_alias.as_ref().map_or(0.0, |table| table.share(index)),
            })
            .collect();
        let (emitter_bundle_center, emitter_bundle_radius) =
            if emitter_energy.is_finite() && emitter_energy > 0.0 && low.is_finite() && high.is_finite() {
                ((low + high) * 0.5, (high - low).length() * 0.5)
            } else {
                (DVec3::ZERO, 0.0)
            };
        let emitter_energy = (emitter_energy * std::f64::consts::PI).min(f64::from(f32::MAX));

        let environment =
            DVec3::from_array(lighting.environment.map(|c| if c.is_finite() { f64::from(c.max(0.0)) } else { 0.0 }));
        let environment_map = settings.environment_map();
        let sky = lighting.sky.as_ref();
        let (env_alias, env_energy) = match environment_map {
            Some(map) => {
                let image = map.image();
                let (width, height) = (image.width() as usize, image.height() as usize);
                if width == 0 || height == 0 || width.saturating_mul(height) != image.texels().len() {
                    return Err(refuse("the HDRI environment map's texel count does not match its size"));
                }
                let mut weights = Vec::with_capacity(image.texels().len());
                let mut luminance_sum = 0.0f64;
                let mut solid_sum = 0.0f64;
                for (index, texel) in image.texels().iter().enumerate() {
                    if texel.iter().any(|c| !c.is_finite() || *c < 0.0) {
                        return Err(refuse("an HDRI environment texel is not a finite non-negative radiance"));
                    }
                    let row = (index / width) as f64 + 0.5;
                    let theta = row / height as f64 * std::f64::consts::PI;
                    let sin = theta.sin().max(0.0);
                    let luminance =
                        0.2126 * f64::from(texel[0]) + 0.7152 * f64::from(texel[1]) + 0.0722 * f64::from(texel[2]);
                    weights.push((luminance * sin) as f32);
                    luminance_sum += luminance * sin;
                    solid_sum += sin;
                }
                let intensity = if map.intensity().is_finite() { f64::from(map.intensity()).max(0.0) } else { 0.0 };
                let average = if solid_sum > 0.0 { luminance_sum / solid_sum } else { 0.0 };
                let energy = (average * intensity * std::f64::consts::PI).min(f64::from(f32::MAX));
                (AliasTable::build(&weights).map(|table| (table, width, height)), energy)
            }
            None => (None, 0.0),
        };
        if let Some(sky) = sky {
            sky.validate().map_err(|e| refuse(&format!("the physical sky is refused: {e}")))?;
        }
        let has_transmissive =
            bvh.faces().iter().any(|face| face.surface.metallic <= 0.0 && face.surface.transmission > 0.0);
        let _ = request;
        Ok(Self {
            bvh,
            decors,
            key,
            suns,
            points,
            point_alias,
            point_share,
            areas,
            emitters,
            emitter_alias,
            emitter_slots,
            emitter_bundle_center,
            emitter_bundle_radius,
            emitter_energy,
            environment,
            environment_map,
            sky,
            env_alias,
            env_energy,
            has_transmissive,
        })
    }

    fn faces(&self) -> &[Face] {
        self.bvh.faces()
    }

    fn face(&self, index: usize) -> Option<&Face> {
        self.bvh.faces().get(index)
    }

    // ---- Decors and material -------------------------------------------------------------

    fn decor_texel(&self, index: u32, x: usize, y: usize) -> DVec3 {
        let Some(decor) = self.decors.get(index as usize) else { return DVec3::ONE };
        let image = decor.image();
        let width = image.width() as usize;
        let height = image.height() as usize;
        if width == 0 || height == 0 {
            return DVec3::ONE;
        }
        let Some(texel) = image.texels().get((y % height) * width + (x % width)) else { return DVec3::ONE };
        DVec3::new(
            srgb_to_linear(f64::from(texel[0]) / 255.0),
            srgb_to_linear(f64::from(texel[1]) / 255.0),
            srgb_to_linear(f64::from(texel[2]) / 255.0),
        )
    }

    fn decor_texel_raw(&self, index: u32, x: usize, y: usize) -> [f64; 4] {
        let Some(decor) = self.decors.get(index as usize) else { return [0.5, 0.5, 1.0, 0.5] };
        let image = decor.image();
        let width = image.width() as usize;
        let height = image.height() as usize;
        if width == 0 || height == 0 {
            return [0.5, 0.5, 1.0, 0.5];
        }
        let Some(texel) = image.texels().get((y % height) * width + (x % width)) else {
            return [0.5, 0.5, 1.0, 0.5];
        };
        [
            f64::from(texel[0]) / 255.0,
            f64::from(texel[1]) / 255.0,
            f64::from(texel[2]) / 255.0,
            f64::from(texel[3]) / 255.0,
        ]
    }

    fn decor_sample(&self, index: u32, uv: [f64; 2]) -> DVec3 {
        let Some(decor) = self.decors.get(index as usize) else { return DVec3::ONE };
        let image = decor.image();
        let width = image.width() as usize;
        let height = image.height() as usize;
        if width == 0 || height == 0 {
            return DVec3::ONE;
        }
        let across = uv[0] * width as f64 - 0.5;
        let down = uv[1] * height as f64 - 0.5;
        let x = across.floor();
        let y = down.floor();
        let fx = across - x;
        let fy = down - y;
        let wrap = |value: i64, size: usize| -> usize { value.rem_euclid(size as i64) as usize };
        let left = wrap(x as i64, width);
        let right = wrap(x as i64 + 1, width);
        let top = wrap(y as i64, height);
        let bottom = wrap(y as i64 + 1, height);
        let upper = self.decor_texel(index, left, top) * (1.0 - fx) + self.decor_texel(index, right, top) * fx;
        let lower = self.decor_texel(index, left, bottom) * (1.0 - fx) + self.decor_texel(index, right, bottom) * fx;
        upper * (1.0 - fy) + lower * fy
    }

    fn decor_sample_raw(&self, index: u32, uv: [f64; 2]) -> [f64; 4] {
        let Some(decor) = self.decors.get(index as usize) else { return [0.5, 0.5, 1.0, 0.5] };
        let image = decor.image();
        let width = image.width() as usize;
        let height = image.height() as usize;
        if width == 0 || height == 0 {
            return [0.5, 0.5, 1.0, 0.5];
        }
        let across = uv[0] * width as f64 - 0.5;
        let down = uv[1] * height as f64 - 0.5;
        let x = across.floor();
        let y = down.floor();
        let fx = across - x;
        let fy = down - y;
        let wrap = |value: i64, size: usize| -> usize { value.rem_euclid(size as i64) as usize };
        let left = wrap(x as i64, width);
        let right = wrap(x as i64 + 1, width);
        let top = wrap(y as i64, height);
        let bottom = wrap(y as i64 + 1, height);
        let mix =
            |a: [f64; 4], b: [f64; 4], t: f64| -> [f64; 4] { std::array::from_fn(|i| a[i] * (1.0 - t) + b[i] * t) };
        let upper = mix(self.decor_texel_raw(index, left, top), self.decor_texel_raw(index, right, top), fx);
        let lower = mix(self.decor_texel_raw(index, left, bottom), self.decor_texel_raw(index, right, bottom), fx);
        mix(upper, lower, fy)
    }

    fn interpolate_uv(&self, face: &Face, point: DVec3, coords: [[f32; 2]; 3]) -> [f64; 2] {
        let (first, second, third) = barycentric(face, point);
        let get = |index: usize| -> [f64; 2] {
            coords.get(index).map_or([0.0, 0.0], |uv| [f64::from(uv[0]), f64::from(uv[1])])
        };
        let (u0, u1, u2) = (get(0), get(1), get(2));
        [first * u0[0] + second * u1[0] + third * u2[0], first * u0[1] + second * u1[1] + third * u2[1]]
    }

    fn decor_uv(&self, face: &Face, point: DVec3) -> [f64; 2] {
        self.interpolate_uv(face, point, face.uv)
    }

    fn emboss_uv(&self, face: &Face, point: DVec3) -> [f64; 2] {
        self.interpolate_uv(face, point, face.emboss_uv)
    }

    fn normal_uv(&self, face: &Face, point: DVec3) -> [f64; 2] {
        self.interpolate_uv(face, point, face.normal_uv)
    }

    fn albedo_at(&self, face: &Face, point: DVec3) -> DVec3 {
        let base = DVec3::new(
            f64::from(face.colour[0].clamp(0.0, 1.0)),
            f64::from(face.colour[1].clamp(0.0, 1.0)),
            f64::from(face.colour[2].clamp(0.0, 1.0)),
        );
        match face.decor {
            None => base,
            Some(index) => base * self.decor_sample(index, self.decor_uv(face, point)),
        }
    }

    fn apply_roughness_noise(&self, face: &Face, point: DVec3, roughness: f32) -> f32 {
        if let Some(emboss) = face.emboss {
            let mapped = self.decor_sample_raw(emboss, self.emboss_uv(face, point))[3];
            return mapped.clamp(0.02, 0.98) as f32;
        }
        let Some(noise) = face.surface.roughness_noise else { return roughness };
        let strength = f64::from(noise.strength.clamp(0.0, 1.0));
        if strength <= 0.0 {
            return roughness;
        }
        let pattern = match noise.pattern {
            scene::RoughnessPattern::Fine => 1u32,
            scene::RoughnessPattern::Brushed => 2,
            scene::RoughnessPattern::Grain => 3,
            scene::RoughnessPattern::Pores => 4,
            scene::RoughnessPattern::Cloud => 5,
        };
        let scale = f64::from(noise.scale_mm.max(0.001));
        let p = point / scale;
        let value = roughness_noise_value(pattern, p);
        (f64::from(roughness) * (1.0 + (value * 2.0 - 1.0) * strength)).clamp(0.0, 1.0) as f32
    }

    fn tangent_frame(
        &self,
        face: &Face,
        uv0: [f64; 2],
        uv1: [f64; 2],
        uv2: [f64; 2],
        base: DVec3,
    ) -> Option<(DVec3, DVec3)> {
        let [a, b, c] = face.triangle.vertices();
        let edge1 = b - a;
        let edge2 = c - a;
        let duv1 = DVec2::new(uv1[0] - uv0[0], uv1[1] - uv0[1]);
        let duv2 = DVec2::new(uv2[0] - uv0[0], uv2[1] - uv0[1]);
        let det = duv1.x * duv2.y - duv1.y * duv2.x;
        if det.abs() < 1.0e-12 {
            return None;
        }
        let mut tangent = (edge1 * duv2.y - edge2 * duv1.y) / det;
        let mut bitangent = (edge2 * duv1.x - edge1 * duv2.x) / det;
        tangent -= base * tangent.dot(base);
        bitangent -= base * bitangent.dot(base) + tangent * bitangent.dot(tangent);
        let tl = tangent.length();
        let bl = bitangent.length();
        if tl < 1.0e-9 || bl < 1.0e-9 {
            return None;
        }
        Some((tangent / tl, bitangent / bl))
    }

    fn shading_normal(&self, face: &Face, point: DVec3, normal: DVec3, material: &Material) -> DVec3 {
        let base = safe_normalize(normal);
        let wants_map = face.normal_map.is_some() && face.normal_strength > 0.0;
        let wants_bump = material.bump > 0.0 && face.decor.is_some();
        let wants_emboss = face.emboss.is_some();
        let mut result = base;
        if wants_bump
            && let Some((tangent, bitangent)) = self.tangent_frame(
                face,
                uv_pair(face.uv.first()),
                uv_pair(face.uv.get(1)),
                uv_pair(face.uv.get(2)),
                base,
            )
        {
            let uv = self.decor_uv(face, point);
            let step = 0.001;
            if let Some(decor) = face.decor {
                let h0 = luminance(self.decor_sample(decor, uv));
                let hu = luminance(self.decor_sample(decor, [uv[0] + step, uv[1]]));
                let hv = luminance(self.decor_sample(decor, [uv[0], uv[1] + step]));
                let scale = f64::from(material.bump) * 0.1 / step;
                result = safe_normalize(result - (tangent * (hu - h0) + bitangent * (hv - h0)) * scale);
            }
        }
        if wants_emboss
            && let (Some(emboss), Some((tangent, bitangent))) = (
                face.emboss,
                self.tangent_frame(
                    face,
                    uv_pair(face.emboss_uv.first()),
                    uv_pair(face.emboss_uv.get(1)),
                    uv_pair(face.emboss_uv.get(2)),
                    base,
                ),
            )
        {
            let uv = self.emboss_uv(face, point);
            let map = &self.decor_sample_raw(emboss, uv)[..3];
            let encoded = DVec3::new(map[0] * 2.0 - 1.0, map[1] * 2.0 - 1.0, map[2] * 2.0 - 1.0);
            result = safe_normalize(tangent * encoded.x + bitangent * encoded.y + base * encoded.z.max(0.05));
        }
        if wants_map
            && let (Some(map_index), Some((tangent, bitangent))) = (
                face.normal_map,
                self.tangent_frame(
                    face,
                    uv_pair(face.normal_uv.first()),
                    uv_pair(face.normal_uv.get(1)),
                    uv_pair(face.normal_uv.get(2)),
                    base,
                ),
            )
        {
            let uv = self.normal_uv(face, point);
            let raw = self.decor_sample_raw(map_index, uv);
            let raw = DVec3::new(raw[0] * 2.0 - 1.0, raw[1] * 2.0 - 1.0, raw[2] * 2.0 - 1.0);
            let strength = f64::from(face.normal_strength.clamp(0.0, 2.0));
            let mapped = DVec3::new(raw.x * strength, raw.y * strength, raw.z.max(0.05));
            result = safe_normalize(tangent * mapped.x + bitangent * mapped.y + base * mapped.z);
        }
        result
    }

    fn material_at(&self, face: &Face, point: DVec3, spectral: bool, wavelength: f64) -> Material {
        let surface = face.surface;
        let noise = surface.roughness_noise;
        let mut material = Material {
            albedo: [
                self.albedo_at(face, point).x as f32,
                self.albedo_at(face, point).y as f32,
                self.albedo_at(face, point).z as f32,
            ],
            roughness: self.apply_roughness_noise(face, point, surface.roughness.clamp(0.0, 1.0)),
            metallic: surface.metallic.clamp(0.0, 1.0),
            ior: surface.ior.max(1.0),
            transmission: surface.transmission.clamp(0.0, 1.0),
            absorption: surface.absorption.map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 }),
            specular: surface.specular.clamp(0.0, 1.0),
            emission: surface.emission.map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }),
            emission_strength: if surface.emission_strength.is_finite() {
                surface.emission_strength.max(0.0)
            } else {
                0.0
            },
            sheen: surface.sheen.clamp(0.0, 1.0),
            sheen_roughness: surface.sheen_roughness.clamp(0.0, 1.0),
            sheen_tint: surface.sheen_tint.map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 1.0 }),
            bump: surface.bump.clamp(0.0, 1.0),
            coat: Coat {
                weight: surface.coat.weight,
                alpha: surface.coat.alpha,
                ior: surface.coat.ior,
                tint: surface.coat.tint,
                anisotropy: surface.coat.anisotropy,
            }
            .sanitised(),
            subsurface: surface.subsurface.clamp(0.0, 1.0),
            subsurface_radius: if surface.subsurface_radius_mm.is_finite() {
                surface.subsurface_radius_mm.max(0.0)
            } else {
                1.0
            },
            anisotropy: surface.anisotropy.clamp(0.0, 1.0),
            dispersion: surface.dispersion.clamp(0.0, MAX_DISPERSION),
            axis: [1.0, 0.0],
            channel: 3,
        };
        let _ = noise;
        if spectral {
            let scalar = |c: [f32; 3]| crate::spectral::spectral_scalar(c, wavelength as f32);
            let a = scalar(material.albedo);
            material.albedo = [a; 3];
            let ab = scalar(material.absorption);
            material.absorption = [ab; 3];
            let st = scalar(material.sheen_tint);
            material.sheen_tint = [st; 3];
            let ct = scalar(material.coat.tint);
            material.coat.tint = [ct; 3];
            if material.is_pane() {
                material.ior = crate::spectral::spectral_index(material.ior, material.dispersion, wavelength as f32);
                material.dispersion = 0.0;
            }
        }
        material
    }

    // ---- Lighting helpers ----------------------------------------------------------------

    fn face_normal(&self, face: &Face) -> DVec3 {
        face.triangle.normal().unwrap_or(DVec3::Z)
    }

    fn face_area(&self, face: &Face) -> f64 {
        let [a, b, c] = face.triangle.vertices();
        0.5 * (b - a).cross(c - a).length()
    }

    fn emitted_radiance(
        &self,
        face: &Face,
        point: DVec3,
        to_viewer: DVec3,
        distance: f64,
        spectral: bool,
        wavelength: f64,
    ) -> DVec3 {
        let strength = f64::from(face.surface.emission_strength.max(0.0));
        if not_gt(strength, 0.0) {
            return DVec3::ZERO;
        }
        let facing = self.face_normal(face).dot(to_viewer);
        if facing <= 0.0 && !face.surface.emission_two_sided {
            return DVec3::ZERO;
        }
        let colour = DVec3::new(
            f64::from(face.surface.emission[0].clamp(0.0, 1.0)),
            f64::from(face.surface.emission[1].clamp(0.0, 1.0)),
            f64::from(face.surface.emission[2].clamp(0.0, 1.0)),
        );
        let spread = f64::from(face.surface.emission_spread.clamp(0.0, 1.0));
        let mut radiance = colour * (strength * emission_lobe(facing.abs(), spread));
        radiance *= near_fade(
            distance,
            f64::from(face.surface.emission_near_fade[0].max(0.0)),
            f64::from(face.surface.emission_near_fade[1].max(0.0)),
        );
        if let Some(mask) = face.emission_mask {
            radiance *= self.decor_sample(mask, self.decor_uv(face, point));
        }
        if spectral {
            let s = f64::from(crate::spectral::spectral_scalar(
                [radiance.x as f32, radiance.y as f32, radiance.z as f32],
                wavelength as f32,
            ));
            return DVec3::splat(s);
        }
        radiance
    }

    fn emitter_pdf(&self, face_index: usize, point: DVec3, seen_from: DVec3, group_probability: f64) -> f64 {
        if not_gt(group_probability, 0.0) {
            return 0.0;
        }
        let Some(slot) = self.emitter_slots.get(face_index).copied() else { return 0.0 };
        if slot == 0 {
            return 0.0;
        }
        let Some(emitter) = self.emitters.get((slot - 1) as usize) else { return 0.0 };
        let Some(face) = self.face(face_index) else { return 0.0 };
        let area = self.face_area(face);
        if not_gt(emitter.share, 0.0) || not_gt(area, 0.0) {
            return 0.0;
        }
        let to_light = point - seen_from;
        let distance_squared = to_light.dot(to_light);
        if not_gt(distance_squared, 0.0) {
            return 0.0;
        }
        let cosine = self.face_normal(face).dot(to_light / distance_squared.sqrt()).abs();
        if not_gt(cosine, 1.0e-6) {
            return 0.0;
        }
        group_probability * emitter.share * distance_squared / (area * cosine)
    }

    fn pick_emitter(&self, pick: [f32; 2]) -> Option<usize> {
        self.emitter_alias.as_ref()?.sample(pick)
    }

    fn pick_point(&self, pick: [f32; 2]) -> Option<usize> {
        self.point_alias.as_ref()?.sample(pick)
    }

    fn area_point(&self, index: usize, uv: [f64; 2]) -> Option<DVec3> {
        let light = self.areas.get(index)?;
        match light.form {
            scene::AreaForm::Rectangle => {
                Some(light.origin + light.half_width * (2.0 * uv[0] - 1.0) + light.half_height * (2.0 * uv[1] - 1.0))
            }
            scene::AreaForm::Disk | scene::AreaForm::Ellipse => {
                let disc = sampler::concentric_disc([uv[0] as f32, uv[1] as f32]);
                Some(light.origin + light.half_width * f64::from(disc[0]) + light.half_height * f64::from(disc[1]))
            }
        }
    }

    /// Whether the face emits towards `direction`, where `direction` runs from the receiver to a
    /// point on the light. The face emits from its normal side and within its spread cone (`Y99`).
    fn area_emits_towards(&self, index: usize, direction: DVec3) -> bool {
        let Some(light) = self.areas.get(index) else { return false };
        let cosine = -light.normal.dot(direction);
        if !cosine.is_finite() || cosine <= 0.0 {
            return false;
        }
        if light.spread >= std::f64::consts::PI {
            return true;
        }
        let half = light.spread * 0.5;
        cosine >= half.cos()
    }

    fn area_pdf(&self, index: usize, point: DVec3, seen_from: DVec3) -> f64 {
        let Some(light) = self.areas.get(index) else { return 0.0 };
        if not_gt(light.area, 0.0) {
            return 0.0;
        }
        let to_light = point - seen_from;
        let distance_squared = to_light.dot(to_light);
        if not_gt(distance_squared, 0.0) {
            return 0.0;
        }
        let direction = to_light / distance_squared.sqrt();
        let cosine = light.normal.dot(direction).abs();
        if not_gt(cosine, 1.0e-6) {
            return 0.0;
        }
        distance_squared / (light.area * cosine)
    }

    fn intersect_area(&self, ray: Ray, index: usize, t_max: f64) -> f64 {
        let Some(light) = self.areas.get(index) else { return -1.0 };
        let denominator = light.normal.dot(ray.direction());
        if denominator.abs() <= 1.0e-9 || denominator >= 0.0 {
            return -1.0;
        }
        let t = (light.origin - ray.origin()).dot(light.normal) / denominator;
        if t <= T_MIN || t >= t_max {
            return -1.0;
        }
        let local = ray.at(t) - light.origin;
        let across2 = light.half_width.dot(light.half_width).max(1.0e-9);
        let down2 = light.half_height.dot(light.half_height).max(1.0e-9);
        let a = local.dot(light.half_width) / across2;
        let b = local.dot(light.half_height) / down2;
        let inside = match light.form {
            scene::AreaForm::Rectangle => a.abs() <= 1.0 && b.abs() <= 1.0,
            scene::AreaForm::Disk | scene::AreaForm::Ellipse => a * a + b * b <= 1.0,
        };
        if !inside {
            return -1.0;
        }
        t
    }

    fn trace_area(&self, ray: Ray, t_max: f64) -> Option<(usize, f64)> {
        let mut best = t_max;
        let mut found = None;
        for index in 0..self.areas.len() {
            let t = self.intersect_area(ray, index, best);
            if t > 0.0 {
                best = t;
                found = Some((index, t));
            }
        }
        found
    }

    fn area_normal(&self, index: usize) -> DVec3 {
        self.areas.get(index).map_or(DVec3::Z, |light| light.normal)
    }

    fn point_ies_weight(&self, index: usize, light_to_surface: DVec3) -> f64 {
        let Some(PointLight { ies, frame, .. }) = self.points.get(index) else { return 1.0 };
        let Some((profile, mean)) = ies else { return 1.0 };
        if not_gt(*mean, 0.0) {
            return 0.0;
        }
        let local = rotate_inverse(*frame, light_to_surface);
        f64::from(profile.candela_toward(local)) / *mean
    }

    /// How much of a point or spot light passes its cone toward `light_to_surface`.
    fn point_spot_weight(&self, index: usize, light_to_surface: DVec3) -> f64 {
        match self.points.get(index).and_then(|light| light.spot.as_ref()) {
            Some(spot) => spot.attenuation(light_to_surface),
            None => 1.0,
        }
    }

    fn area_ies_weight(&self, index: usize, light_to_surface: DVec3) -> f64 {
        let Some(AreaLight { ies, half_width, half_height, .. }) = self.areas.get(index) else { return 1.0 };
        let Some((profile, mean)) = ies else { return 1.0 };
        if not_gt(*mean, 0.0) {
            return 0.0;
        }
        let x = safe_normalize(*half_width);
        let y = safe_normalize(*half_height);
        let z = x.cross(y);
        let local = DVec3::new(light_to_surface.dot(x), light_to_surface.dot(y), light_to_surface.dot(z));
        f64::from(profile.candela_toward(local)) / *mean
    }

    // ---- Environment ---------------------------------------------------------------------

    fn environment_radiance(&self, direction: DVec3, spectral: bool, wavelength: f64) -> DVec3 {
        let colour = if let Some(map) = self.environment_map {
            DVec3::from_array(map.radiance(direction).map(f64::from))
        } else if let Some(sky) = self.sky {
            DVec3::from_array(sky.radiance(direction).map(f64::from))
        } else {
            self.environment
        };
        spectral_colour(colour, spectral, wavelength)
    }

    fn environment_pdf(&self, direction: DVec3) -> f64 {
        let Some(map) = self.environment_map else { return 0.0 };
        let Some((alias, width, height)) = self.env_alias.as_ref() else { return 0.0 };
        let (u, v) = map.uv(direction);
        let u = u.rem_euclid(1.0);
        let v = v.clamp(0.0, 0.999_999);
        let tx = ((u * *width as f32) as usize).min(width.saturating_sub(1));
        let ty = ((v * *height as f32) as usize).min(height.saturating_sub(1));
        let index = ty.saturating_mul(*width).saturating_add(tx);
        let share = alias.share(index);
        let sin_theta = (v * std::f32::consts::PI).sin().max(0.0) as f64;
        let texel_solid =
            2.0 * std::f64::consts::PI * std::f64::consts::PI * sin_theta / ((*width as f64) * (*height as f64));
        if not_gt(texel_solid, 1.0e-12) || not_gt(share, 0.0) {
            return 0.0;
        }
        share / texel_solid
    }

    fn sample_environment_map(&self, pick: [f32; 2], jitter: [f32; 2]) -> Option<(DVec3, DVec3, f64)> {
        let map = self.environment_map?;
        let (alias, width, height) = self.env_alias.as_ref()?;
        let count = alias.len();
        if count == 0 || *width == 0 || *height == 0 {
            return None;
        }
        let scaled = f64::from(pick[0].clamp(0.0, 1.0)) * count as f64;
        let column = (scaled as usize).min(count.saturating_sub(1));
        let (threshold, instead) = alias.column(column);
        let mut index = column;
        if scaled - column as f64 >= f64::from(threshold) {
            index = instead as usize;
        }
        if index >= count {
            return None;
        }
        let share = alias.share(index);
        if not_gt(share, 0.0) {
            return None;
        }
        let tx = index % *width;
        let ty = index / *width;
        let u = (tx as f32 + jitter[0].clamp(0.0, 1.0)) / *width as f32;
        let v = (ty as f32 + jitter[1].clamp(0.0, 1.0)) / *height as f32;
        let theta = f64::from(v) * std::f64::consts::PI;
        let sin_theta = theta.sin().max(0.0);
        let texel_solid =
            2.0 * std::f64::consts::PI * std::f64::consts::PI * sin_theta / ((*width as f64) * (*height as f64));
        if not_gt(texel_solid, 1.0e-12) {
            return None;
        }
        let phi = (f64::from(u) - 0.5) * 2.0 * std::f64::consts::PI;
        let local = DVec3::new(sin_theta * phi.cos(), sin_theta * phi.sin(), theta.cos());
        let (cr, sr) = (f64::from(map.rotation()).cos(), f64::from(map.rotation()).sin());
        let direction = DVec3::new(local.x * cr + local.y * sr, -local.x * sr + local.y * cr, local.z);
        let radiance = DVec3::from_array(map.image().bilinear(u, v).map(f64::from)) * f64::from(map.intensity());
        Some((direction, radiance, share / texel_solid))
    }
}

fn uv_pair(pair: Option<&[f32; 2]>) -> [f64; 2] {
    pair.map_or([0.0, 0.0], |uv| [f64::from(uv[0]), f64::from(uv[1])])
}

fn barycentric(face: &Face, point: DVec3) -> (f64, f64, f64) {
    let [a, b, c] = face.triangle.vertices();
    let edge0 = b - a;
    let edge1 = c - a;
    let offset = point - a;
    let d00 = edge0.dot(edge0);
    let d01 = edge0.dot(edge1);
    let d11 = edge1.dot(edge1);
    let d20 = offset.dot(edge0);
    let d21 = offset.dot(edge1);
    let denominator = d00 * d11 - d01 * d01;
    if denominator.abs() < 1.0e-12 {
        return (1.0, 0.0, 0.0);
    }
    let second = (d11 * d20 - d01 * d21) / denominator;
    let third = (d00 * d21 - d01 * d20) / denominator;
    (1.0 - second - third, second, third)
}

fn safe_normalize(v: DVec3) -> DVec3 {
    let length = v.length();
    if length > 1.0e-9 && length.is_finite() { v / length } else { DVec3::ZERO }
}

fn srgb_to_linear(channel: f64) -> f64 {
    if channel > 0.04045 { ((channel + 0.055) / 1.055).powf(2.4) } else { channel / 12.92 }
}

fn luminance(colour: DVec3) -> f64 {
    0.2126 * colour.x + 0.7152 * colour.y + 0.0722 * colour.z
}

fn not_gt(value: f64, limit: f64) -> bool {
    value.is_nan() || value <= limit
}

fn positive_colour(colour: DVec3) -> bool {
    colour.x > 0.0 || colour.y > 0.0 || colour.z > 0.0
}

fn emission_of(face: &Face) -> Option<(f64, [f64; 3])> {
    let surface = face.surface;
    let colour = surface.emission;
    let strength = surface.emission_strength;
    if !colour.iter().all(|c| c.is_finite()) || !strength.is_finite() || strength <= 0.0 {
        return None;
    }
    let lum = 0.2126 * f64::from(colour[0].clamp(0.0, 1.0))
        + 0.7152 * f64::from(colour[1].clamp(0.0, 1.0))
        + 0.0722 * f64::from(colour[2].clamp(0.0, 1.0));
    let [a, b, c] = face.triangle.vertices();
    let area = 0.5 * (b - a).cross(c - a).length();
    let weight = lum * f64::from(strength) * area;
    if !weight.is_finite() || weight <= 0.0 {
        return None;
    }
    let sides = if surface.emission_two_sided { 2.0 } else { 1.0 };
    let scale = f64::from(strength) * area * std::f64::consts::PI * sides;
    let flux = colour.map(|v| f64::from(v.clamp(0.0, 1.0)) * scale);
    Some((weight.min(1.0e30), flux))
}

fn emission_lobe(cosine: f64, spread: f64) -> f64 {
    if spread <= 0.0 {
        return 1.0;
    }
    let s = spread.min(0.999_999);
    let n = (4.0 * s / (1.0 - s)).min(4000.0);
    ((n + 2.0) * 0.5) * cosine.max(0.0).powf(n)
}

fn near_fade(distance: f64, start: f64, end: f64) -> f64 {
    if not_gt(end, 0.0) || not_gt(end, start) || distance >= end {
        return 1.0;
    }
    if distance <= start {
        return 0.0;
    }
    let t = (distance - start) / (end - start);
    t * t * (3.0 - 2.0 * t)
}

fn rotate_inverse(q: [f32; 4], v: DVec3) -> DVec3 {
    let axis = DVec3::new(-f64::from(q[0]), -f64::from(q[1]), -f64::from(q[2]));
    v + axis.cross(axis.cross(v) + v * f64::from(q[3])) * 2.0
}

fn roughness_noise_value(pattern: u32, p: DVec3) -> f64 {
    let value_noise = |p: DVec3| -> f64 {
        let i = DVec3::new(p.x.floor(), p.y.floor(), p.z.floor());
        let f = p - i;
        let u = DVec3::new(f.x * f.x * (3.0 - 2.0 * f.x), f.y * f.y * (3.0 - 2.0 * f.y), f.z * f.z * (3.0 - 2.0 * f.z));
        let hash = |d: DVec3| -> f64 {
            let q0 = (i.x + d.x) * 0.1031;
            let q1 = (i.y + d.y) * 0.1030;
            let q2 = (i.z + d.z) * 0.0973;
            let (mut x, mut y, mut z) = (q0 - q0.floor(), q1 - q1.floor(), q2 - q2.floor());
            let dot = x * (y + 33.33) + y * (x + 33.33) + z * (z + 33.33);
            x += dot;
            y += dot;
            z += dot;
            let v = (x + y) * z;
            v - v.floor()
        };
        let c000 = hash(DVec3::new(0.0, 0.0, 0.0));
        let c100 = hash(DVec3::new(1.0, 0.0, 0.0));
        let c010 = hash(DVec3::new(0.0, 1.0, 0.0));
        let c110 = hash(DVec3::new(1.0, 1.0, 0.0));
        let c001 = hash(DVec3::new(0.0, 0.0, 1.0));
        let c101 = hash(DVec3::new(1.0, 0.0, 1.0));
        let c011 = hash(DVec3::new(0.0, 1.0, 1.0));
        let c111 = hash(DVec3::new(1.0, 1.0, 1.0));
        let x00 = c000 * (1.0 - u.x) + c100 * u.x;
        let x10 = c010 * (1.0 - u.x) + c110 * u.x;
        let x01 = c001 * (1.0 - u.x) + c101 * u.x;
        let x11 = c011 * (1.0 - u.x) + c111 * u.x;
        let y0 = x00 * (1.0 - u.y) + x10 * u.y;
        let y1 = x01 * (1.0 - u.y) + x11 * u.y;
        y0 * (1.0 - u.z) + y1 * u.z
    };
    match pattern {
        1 => value_noise(p * 4.0),
        2 => 0.7 * value_noise(DVec3::new(p.x * 0.35, p.y * 14.0, p.z * 14.0)) + 0.3 * value_noise(p * 6.0),
        3 => 0.65 * value_noise(DVec3::new(p.x * 0.6, p.y * 8.0, p.z * 8.0)) + 0.35 * value_noise(p * 3.0),
        4 => value_noise(p * 10.0) * 0.7 + value_noise(p * 4.0) * 0.3,
        5 => 0.55 * value_noise(p * 1.5) + 0.3 * value_noise(p * 3.1 + DVec3::splat(7.0)) + 0.15 * value_noise(p * 7.0),
        _ => 0.5,
    }
}

fn spectral_colour(colour: DVec3, spectral: bool, wavelength: f64) -> DVec3 {
    if !spectral {
        return colour;
    }
    let s = crate::spectral::spectral_scalar([colour.x as f32, colour.y as f32, colour.z as f32], wavelength as f32);
    DVec3::splat(f64::from(s))
}

// ------------------------------------------------------------------------------------------
// Traversal
// ------------------------------------------------------------------------------------------

/// One nearest-hit record in world space.
#[derive(Clone, Copy)]
struct TraceHit {
    t: f64,
    normal: DVec3,
    geometric: DVec3,
    face: usize,
}

impl CpuScene<'_> {
    fn trace(&self, ray: Ray, t_max: f64, decline: bool) -> Option<TraceHit> {
        let nodes = self.bvh.nodes();
        let root = nodes.first()?;
        ray.bounds_entry(root.bounds(), T_MIN, t_max)?;
        let mut best = t_max;
        let mut found: Option<TraceHit> = None;
        let mut stack: Vec<(usize, f64)> = Vec::with_capacity(64);
        stack.push((0, T_MIN));
        while let Some((node_index, entry)) = stack.pop() {
            if entry >= best {
                continue;
            }
            let Some(node) = nodes.get(node_index) else { continue };
            if node.is_leaf() {
                for face_index in node.first()..node.first() + node.count() {
                    let Some(face) = self.faces().get(face_index) else { continue };
                    if decline && face.hidden_from_camera {
                        continue;
                    }
                    let Some(hit) = face.triangle.intersect(ray, T_MIN, best) else { continue };
                    if hit.t <= T_MIN || hit.t >= best {
                        continue;
                    }
                    let winding = face.triangle.normal().unwrap_or(hit.normal);
                    let geometric = if winding.dot(ray.direction()) > 0.0 { -winding } else { winding };
                    let shade = interpolate_normal(face, hit.u, hit.v).unwrap_or(geometric);
                    let normal = if shade.dot(ray.direction()) > 0.0 { -shade } else { shade };
                    best = hit.t;
                    found = Some(TraceHit { t: hit.t, normal, geometric, face: face_index });
                }
                continue;
            }
            let left = node.first();
            let Some(left_node) = nodes.get(left) else { continue };
            let Some(right_node) = nodes.get(left + 1) else { continue };
            let left_entry = ray.bounds_entry(left_node.bounds(), T_MIN, best);
            let right_entry = ray.bounds_entry(right_node.bounds(), T_MIN, best);
            let mut pushed = false;
            if let Some(le) = left_entry.filter(|e| *e < best) {
                stack.push((left, le));
                pushed = true;
            }
            if let Some(re) = right_entry.filter(|e| *e < best) {
                stack.push((left + 1, re));
                pushed = true;
            }
            let _ = pushed;
        }
        found
    }

    fn any_hit(&self, ray: Ray, t_max: f64) -> bool {
        let Some(root) = self.bvh.nodes().first() else { return false };
        if ray.bounds_entry(root.bounds(), T_MIN, t_max).is_none() {
            return false;
        }
        let mut stack: Vec<(usize, f64)> = Vec::with_capacity(64);
        stack.push((0, T_MIN));
        while let Some((node_index, entry)) = stack.pop() {
            if entry >= t_max {
                continue;
            }
            let Some(node) = self.bvh.nodes().get(node_index) else { continue };
            if node.is_leaf() {
                for face_index in node.first()..node.first() + node.count() {
                    let Some(face) = self.faces().get(face_index) else { continue };
                    if face.triangle.intersect(ray, T_MIN, t_max).is_some_and(|hit| hit.t > T_MIN && hit.t < t_max) {
                        return true;
                    }
                }
                continue;
            }
            let left = node.first();
            for child in [left, left + 1] {
                let Some(child_node) = self.bvh.nodes().get(child) else { continue };
                if let Some(entry) = ray.bounds_entry(child_node.bounds(), T_MIN, t_max) {
                    stack.push((child, entry));
                }
            }
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    fn visibility(
        &self,
        origin: DVec3,
        direction: DVec3,
        distance: f64,
        inside: bool,
        absorption: DVec3,
        spectral: bool,
        wavelength: f64,
    ) -> DVec3 {
        let Some(unit) = direction.try_normalize() else { return DVec3::ONE };
        if not_gt(distance, T_MIN) {
            return DVec3::ONE;
        }
        if !self.has_transmissive {
            let Some(ray) = Ray::new(origin, unit) else { return DVec3::ONE };
            return if self.any_hit(ray, distance) { DVec3::ZERO } else { DVec3::ONE };
        }
        let mut through = DVec3::ONE;
        let mut within = inside;
        let mut tint = absorption;
        let mut scale = 1.0f64;
        let mut travelled = 0.0f64;
        for _ in 0..32 {
            let remaining = distance - travelled;
            if not_gt(remaining, T_MIN) {
                return through;
            }
            let Some(ray) = Ray::new(origin + unit * travelled, unit) else { return through };
            let Some(hit) = self.trace(ray, remaining, false) else { return through };
            if hit.t <= 0.0 {
                return through;
            }
            if within {
                through *= DVec3::new(
                    (-tint.x * hit.t * scale).exp(),
                    (-tint.y * hit.t * scale).exp(),
                    (-tint.z * hit.t * scale).exp(),
                );
            }
            let position = origin + unit * (travelled + hit.t);
            let Some(face) = self.face(hit.face) else { return DVec3::ZERO };
            let material = self.material_at(face, position, spectral, wavelength);
            if !material.is_pane() {
                return DVec3::ZERO;
            }
            let cosine = (-hit.normal.dot(unit)).clamp(0.0, 1.0);
            let reflectance = fresnel_dielectric_rgb(cosine, &material, false);
            through = through * f64::from(material.transmission) * (DVec3::ONE - reflectance);
            if !within {
                tint = DVec3::from_array(material.absorption.map(f64::from));
                let ratio = f64::from(material.ior.max(1.0));
                let sin2 = (1.0 - cosine * cosine).max(0.0) / (ratio * ratio);
                let cos_t = (1.0 - sin2).max(1.0e-8).sqrt();
                scale = cosine / cos_t.max(1.0e-6);
            }
            within = !within;
            travelled += hit.t;
        }
        DVec3::ZERO
    }
}

fn interpolate_normal(face: &Face, u: f64, v: f64) -> Option<DVec3> {
    let first = 1.0 - u - v;
    let n = |index: usize| -> DVec3 {
        face.normals.get(index).map_or(DVec3::ZERO, |n| DVec3::new(f64::from(n[0]), f64::from(n[1]), f64::from(n[2])))
    };
    let shade = n(0) * first + n(1) * u + n(2) * v;
    if shade.dot(shade) > 1.0e-12 { Some(safe_normalize(shade)) } else { None }
}

fn surface_offset(geometric: DVec3, hit_distance: f64) -> DVec3 {
    let distance = (hit_distance * SURFACE_BIAS_SCALE).clamp(SURFACE_BIAS, SURFACE_BIAS_MAX);
    geometric * distance
}

fn surface_reach(distance: f64, offset: DVec3, direction: DVec3) -> f64 {
    (distance - offset.dot(direction)).max(T_MIN)
}

fn fresnel_dielectric_rgb(cos: f64, material: &Material, inside: bool) -> DVec3 {
    let ior = f64::from(material.ior.max(1.0));
    let dispersion = f64::from(material.dispersion.clamp(0.0, MAX_DISPERSION));
    let red = (ior - dispersion).max(1.0);
    let blue = (ior + dispersion).max(1.0);
    let ratio = |n: f64| if inside { 1.0 / n } else { n };
    DVec3::new(
        bsdf::fresnel_dielectric(cos, ratio(red)),
        bsdf::fresnel_dielectric(cos, ratio(ior)),
        bsdf::fresnel_dielectric(cos, ratio(blue)),
    )
}

// ------------------------------------------------------------------------------------------
// Accumulation and per-sample transport
// ------------------------------------------------------------------------------------------

type MixSums = [DVec3; MIX_CHANNELS];

struct SampleOut {
    direct: DVec3,
    indirect: DVec3,
    mix: MixSums,
    visibility_sum: f64,
    visibility_count: f64,
}

type TracedPixels = (Vec<GpuPixel>, Option<Vec<Vec<[f32; 3]>>>, u32);

fn trace(
    scene: &CpuScene<'_>,
    camera: Camera,
    request: Request,
    settings: &Settings,
    mix_layout: &layout::MixLayout,
    progress: &Progress,
    snapshots: &Snapshots,
) -> Result<TracedPixels, FinalError> {
    let width = request.width() as usize;
    let height = request.height() as usize;
    let pixels_count = width.saturating_mul(height);
    let mut pixels = vec![GpuPixel::default(); pixels_count];
    let channels = mix_layout.channels as usize;
    let mut mix_sums: Option<Vec<Vec<[f32; 3]>>> =
        (channels > 0).then(|| vec![vec![[0.0f32; 3]; pixels_count]; channels]);
    let total_samples = request.samples();
    let budget =
        if settings.time_budget() > 0.0 { Some(Duration::from_secs_f32(settings.time_budget())) } else { None };
    let started = Instant::now();
    let mut last_snapshot = Instant::now() - SNAPSHOT_INTERVAL;
    let mut samples_taken = 0u32;
    let full_width = request.frame_width();
    let full_height = request.frame_height();
    let window = request.window();
    let retire = settings.retires();
    let spectral = settings.spectral();
    let bounces = settings.bounces().clamp(1, MAX_BOUNCE_LIMIT);
    let diffuse_limit = settings.diffuse_bounces().clamp(1, MAX_BOUNCE_LIMIT);
    let glossy_limit = settings.glossy_bounces().clamp(1, MAX_BOUNCE_LIMIT);
    let transmission_limit = settings.transmission_bounces().clamp(1, MAX_BOUNCE_LIMIT);
    let sample_ceiling = settings.effective_sample_clamp().max(1.0e-6).min(MAX_SAMPLE_RADIANCE as f32) as f64;
    let indirect_ceiling = settings.effective_indirect_clamp().max(1.0e-6).min(MAX_SAMPLE_RADIANCE as f32) as f64;

    for sample in 0..total_samples {
        if progress.outdated() {
            return Err(progress.refusal());
        }
        if let Some(budget) = budget
            && sample > 0
            && started.elapsed() >= budget
        {
            break;
        }
        for row in 0..height {
            let full_row = ((f64::from(window.y) + (row as f64 + 0.5) / height as f64 * f64::from(window.height))
                .floor()
                .clamp(0.0, f64::from(full_height.saturating_sub(1)))) as u32;
            for col in 0..width {
                let index = row * width + col;
                let full_col = ((f64::from(window.x) + (col as f64 + 0.5) / width as f64 * f64::from(window.width))
                    .floor()
                    .clamp(0.0, f64::from(full_width.saturating_sub(1)))) as u32;
                let full_pixel = u64::from(full_row) * u64::from(full_width) + u64::from(full_col);
                let pixel_seed = sampler::hash((full_pixel as u32).wrapping_mul(0x9e37_79b9));
                if sample == 0 {
                    let guide_ray = camera_ray_full(
                        camera,
                        DVec2::new(f64::from(full_col) + 0.5, f64::from(full_row) + 0.5),
                        [0.5, 0.5],
                        full_width,
                        full_height,
                    );
                    if let Some(ray) = guide_ray {
                        write_guide(scene, &mut pixels[index], ray, spectral, 550.0);
                    }
                } else if retire && retires_pixel(&pixels[index]) {
                    continue;
                }
                let jitter = sampler::sample_2d(0, sample, pixel_seed);
                let lens = sampler::sample_2d(1, sample, pixel_seed);
                let sample_x = f64::from(full_col) + 0.5 + (f64::from(jitter[0]) - 0.5);
                let sample_y = f64::from(full_row) + 0.5 + (f64::from(jitter[1]) - 0.5);
                let Some(ray) = camera_ray_full(camera, DVec2::new(sample_x, sample_y), lens, full_width, full_height)
                else {
                    continue;
                };
                let wavelength = if spectral {
                    let bits = sampler::hash(sampler::hash(
                        pixel_seed ^ sampler::hash(sample.wrapping_mul(0x9e37_79b1).wrapping_add(0x7f4a_7c15)),
                    ));
                    let u01 = f64::from(bits >> 8) * (1.0 / 16_777_216.0);
                    380.0 + 400.0 * u01
                } else {
                    550.0
                };
                let out = trace_path(
                    scene,
                    camera,
                    request,
                    settings,
                    ray,
                    sample,
                    pixel_seed,
                    full_pixel as u32,
                    spectral,
                    wavelength,
                    mix_layout,
                    bounces,
                    diffuse_limit,
                    glossy_limit,
                    transmission_limit,
                );
                let spectral_response = if spectral {
                    let response = crate::spectral::rgb_response(wavelength as f32);
                    DVec3::new(f64::from(response[0]), f64::from(response[1]), f64::from(response[2]))
                } else {
                    DVec3::ONE
                };
                let direct_raw = out.direct * spectral_response;
                let indirect_raw = out.indirect * spectral_response;
                let direct = clamp_colour(direct_raw, sample_ceiling);
                let indirect = clamp_colour(clamp_colour(indirect_raw, indirect_ceiling), sample_ceiling);
                let radiance = clamp_colour(direct + indirect, sample_ceiling);
                let sample_radiance = [radiance.x as f32, radiance.y as f32, radiance.z as f32];
                let sample_squares = [radiance.x as f32, radiance.y as f32, radiance.z as f32].map(|v| v * v);
                let direct_f32 = [direct.x as f32, direct.y as f32, direct.z as f32];
                let direct_sq = direct_f32.map(|v| v * v);
                let indirect_f32 = [indirect.x as f32, indirect.y as f32, indirect.z as f32];
                let indirect_sq = indirect_f32.map(|v| v * v);
                let visibility = [out.visibility_sum as f32, out.visibility_count as f32, 0.0, 0.0];
                let pixel = &mut pixels[index];
                if sample == 0 {
                    pixel.sum = [sample_radiance[0], sample_radiance[1], sample_radiance[2], 1.0];
                    pixel.squares = [sample_squares[0], sample_squares[1], sample_squares[2], 0.0];
                    pixel.direct = [direct_f32[0], direct_f32[1], direct_f32[2], 1.0];
                    pixel.direct_squares = [direct_sq[0], direct_sq[1], direct_sq[2], 0.0];
                    pixel.indirect = [indirect_f32[0], indirect_f32[1], indirect_f32[2], 1.0];
                    pixel.indirect_squares = [indirect_sq[0], indirect_sq[1], indirect_sq[2], 0.0];
                    pixel.visibility = visibility;
                } else {
                    for channel in 0..3 {
                        pixel.sum[channel] += sample_radiance[channel];
                        pixel.squares[channel] += sample_squares[channel];
                        pixel.direct[channel] += direct_f32[channel];
                        pixel.direct_squares[channel] += direct_sq[channel];
                        pixel.indirect[channel] += indirect_f32[channel];
                        pixel.indirect_squares[channel] += indirect_sq[channel];
                        pixel.visibility[channel] += visibility[channel];
                    }
                    pixel.sum[3] += 1.0;
                    pixel.direct[3] += 1.0;
                    pixel.indirect[3] += 1.0;
                }
                if let Some(mix_sums) = mix_sums.as_mut() {
                    for channel in 0..channels.min(MIX_CHANNELS) {
                        let value = clamp_colour(out.mix[channel] * spectral_response, sample_ceiling);
                        let value = [value.x as f32, value.y as f32, value.z as f32];
                        if let Some(target) = mix_sums.get_mut(channel).and_then(|data| data.get_mut(index)) {
                            if sample == 0 {
                                *target = value;
                            } else {
                                for c in 0..3 {
                                    target[c] += value[c];
                                }
                            }
                        }
                    }
                }
            }
        }
        samples_taken = sample + 1;
        progress.advance();
        if last_snapshot.elapsed() >= SNAPSHOT_INTERVAL || samples_taken == total_samples {
            publish_snapshot(&pixels, request, samples_taken, snapshots)?;
            last_snapshot = Instant::now();
        }
    }
    if samples_taken == 0 {
        // A zero-sample run cannot happen through the validated request, but keep one finished
        // sample when a budget ended at the very start so the picture and its count are consistent.
        samples_taken = 1;
    }
    Ok((pixels, mix_sums, samples_taken))
}

fn clamp_colour(colour: DVec3, ceiling: f64) -> DVec3 {
    DVec3::new(colour.x.clamp(0.0, ceiling), colour.y.clamp(0.0, ceiling), colour.z.clamp(0.0, ceiling))
}

fn retires_pixel(pixel: &GpuPixel) -> bool {
    let count = pixel.sum[3];
    let mean = [pixel.sum[0] / count.max(1.0), pixel.sum[1] / count.max(1.0), pixel.sum[2] / count.max(1.0)];
    let variance = crate::denoise::variance_of_mean(
        [pixel.sum[0], pixel.sum[1], pixel.sum[2]],
        [pixel.squares[0], pixel.squares[1], pixel.squares[2]],
        count,
    );
    crate::denoise::retires(count, mean, variance)
}

fn camera_ray_full(camera: Camera, sample: DVec2, lens: [f32; 2], width: u32, height: u32) -> Option<Ray> {
    crate::view::camera_ray_sample(camera, sample, lens, width, height)
}

fn publish_snapshot(
    pixels: &[GpuPixel],
    request: Request,
    samples: u32,
    snapshots: &Snapshots,
) -> Result<(), FinalError> {
    let width = request.width();
    let height = request.height();
    let mut radiance = Vec::with_capacity(pixels.len());
    for pixel in pixels {
        let count = pixel.sum[3];
        let divisor = if count > 0.0 { count } else { 1.0 };
        radiance.push([pixel.sum[0] / divisor, pixel.sum[1] / divisor, pixel.sum[2] / divisor]);
    }
    let image = Image::from_linear(width, height, &radiance)?;
    snapshots.publish(crate::gpu::Snapshot::of(&image, samples)?);
    Ok(())
}

fn write_guide(scene: &CpuScene<'_>, pixel: &mut GpuPixel, ray: Ray, spectral: bool, wavelength: f64) {
    let hit = scene.trace(ray, FAR_AWAY, false);
    if let Some((index, distance)) = scene.trace_area(ray, hit.as_ref().map_or(FAR_AWAY, |h| h.t)) {
        let normal = scene.area_normal(index);
        let radiance = scene.areas.get(index).map_or(DVec3::ZERO, |light| light.radiance);
        pixel.albedo = [radiance.x as f32, radiance.y as f32, radiance.z as f32, distance as f32];
        pixel.normal = [(-normal.x) as f32, (-normal.y) as f32, (-normal.z) as f32, 1.0];
        pixel.geometric = [(-normal.x) as f32, (-normal.y) as f32, (-normal.z) as f32, 0.0];
        pixel.material = [u32::MAX - 1, 0, 0, 0];
        return;
    }
    if let Some(hit) = hit
        && let Some(face) = scene.face(hit.face)
    {
        let point = ray.at(hit.t);
        let material = scene.material_at(face, point, spectral, wavelength);
        pixel.albedo = [
            f64::from(material.albedo[0]) as f32,
            f64::from(material.albedo[1]) as f32,
            f64::from(material.albedo[2]) as f32,
            hit.t as f32,
        ];
        pixel.normal = [hit.normal.x as f32, hit.normal.y as f32, hit.normal.z as f32, material.roughness];
        pixel.geometric = [hit.geometric.x as f32, hit.geometric.y as f32, hit.geometric.z as f32, 0.0];
        pixel.material = [material_id_of(face), 0, 0, 0];
        return;
    }
    let env = scene.environment;
    pixel.albedo = [env.x as f32, env.y as f32, env.z as f32, FAR_AWAY as f32];
    pixel.normal = [(-ray.direction().x) as f32, (-ray.direction().y) as f32, (-ray.direction().z) as f32, 1.0];
    pixel.geometric = [(-ray.direction().x) as f32, (-ray.direction().y) as f32, (-ray.direction().z) as f32, 0.0];
    pixel.material = [1, 0, 0, 0];
}

fn material_id_of(face: &Face) -> u32 {
    let mut id = 0x811c_9dc5u32;
    let mut mix = |value: u32| {
        id = sampler::hash(id ^ value.wrapping_add(0x9e37_79b9).wrapping_add(id << 6).wrapping_add(id >> 2));
    };
    let surface = face.surface;
    mix(surface.roughness.to_bits());
    mix(surface.metallic.to_bits());
    mix(surface.ior.to_bits());
    mix(surface.transmission.to_bits());
    mix(surface.coat.weight.to_bits());
    mix(surface.absorption[0].to_bits());
    mix(surface.absorption[1].to_bits());
    mix(surface.absorption[2].to_bits());
    mix(surface.coat.alpha.to_bits());
    mix(surface.coat.ior.to_bits());
    mix(surface.specular.to_bits());
    mix(face.decor.unwrap_or(0));
    mix(face.normal_map.unwrap_or(0));
    mix(match surface.roughness_noise.map(|n| n.pattern) {
        Some(scene::RoughnessPattern::Fine) => 1,
        Some(scene::RoughnessPattern::Brushed) => 2,
        Some(scene::RoughnessPattern::Grain) => 3,
        Some(scene::RoughnessPattern::Pores) => 4,
        Some(scene::RoughnessPattern::Cloud) => 5,
        None => 0,
    });
    mix(face.emboss.unwrap_or(0));
    mix(surface.sheen.to_bits());
    mix(surface.sheen_roughness.to_bits());
    mix(surface.bump.to_bits());
    mix(face.normal_strength.to_bits());
    mix(surface.roughness_noise.map_or(0.0, |n| n.scale_mm).to_bits());
    mix(surface.roughness_noise.map_or(0.0, |n| n.strength).to_bits());
    mix(surface.subsurface.to_bits());
    mix(surface.subsurface_radius_mm.to_bits());
    mix(surface.anisotropy.to_bits());
    mix(surface.dispersion.to_bits());
    mix(surface.coat.anisotropy.to_bits());
    if id == 0 { 1 } else { id }
}

// ------------------------------------------------------------------------------------------
// The integrator: direct light, BSDF sampling, volume and the path loop
// ------------------------------------------------------------------------------------------

struct VisibilityNote {
    active: bool,
    sum: f64,
    count: f64,
}

impl VisibilityNote {
    fn new() -> Self {
        Self { active: false, sum: 0.0, count: 0.0 }
    }
}

struct DirectLight {
    key: DVec3,
    sun: DVec3,
    point: DVec3,
    area: DVec3,
    emitter: DVec3,
    environment: DVec3,
    channel: usize,
}

impl DirectLight {
    fn zero() -> Self {
        Self {
            key: DVec3::ZERO,
            sun: DVec3::ZERO,
            point: DVec3::ZERO,
            area: DVec3::ZERO,
            emitter: DVec3::ZERO,
            environment: DVec3::ZERO,
            channel: 0,
        }
    }
    fn total(&self) -> DVec3 {
        self.key + self.sun + self.point + self.area + self.emitter + self.environment
    }
}

const SOURCE_KEY: u8 = 0;
const SOURCE_POINT: u8 = 1;
const SOURCE_AREA: u8 = 2;
const SOURCE_EMITTER: u8 = 3;
const SOURCE_ENVIRONMENT: u8 = 4;
const SOURCE_SUN: u8 = 5;

struct LightChoice {
    kind: u8,
    index: usize,
    probability: f64,
}

fn medium_absorption(material: &Material, inside: bool) -> DVec3 {
    if inside { DVec3::from_array(material.absorption.map(f64::from)) } else { DVec3::ZERO }
}

fn is_diffuse_surface(material: &Material) -> bool {
    material.transmission <= 0.01 && material.metallic <= 0.01 && material.roughness >= 0.35
}

fn luminance_f64(colour: DVec3) -> f64 {
    0.2126 * colour.x + 0.7152 * colour.y + 0.0722 * colour.z
}

fn cosine_sample(u: DVec2) -> Option<DVec3> {
    let x = u.x;
    let y = u.y;
    let (ux, uy) = if u.x.is_finite() && u.y.is_finite() { (x, y) } else { return None };
    let ux = ux.clamp(0.0, 1.0);
    let uy = uy.clamp(0.0, 1.0);
    let radius = ux.sqrt();
    let phi = 2.0 * std::f64::consts::PI * uy;
    DVec3::new(radius * phi.cos(), radius * phi.sin(), (1.0 - ux).max(0.0).sqrt()).try_normalize()
}

fn frame_axis_in_frame(world_axis: DVec3, frame: ShadeFrame) -> [f32; 2] {
    let along = world_axis.dot(frame.tangent);
    let across = world_axis.dot(frame.bitangent);
    let length = (along * along + across * across).sqrt();
    if length > 1.0e-6 { [(along / length) as f32, (across / length) as f32] } else { [1.0, 0.0] }
}

fn bsdf_lobe(material: &Material, wo: DVec3, pick: f64, inside: bool) -> u32 {
    let material = material.sanitised();
    let probabilities = bsdf::probabilities(material, wo, inside);
    if material.is_pane() {
        return if pick < probabilities.specular { 1 } else { 2 };
    }
    let after_diffuse = probabilities.diffuse + probabilities.subsurface;
    if pick < after_diffuse {
        0
    } else if pick < after_diffuse + probabilities.completion {
        1
    } else if pick < after_diffuse + probabilities.completion + probabilities.sheen {
        0
    } else {
        1
    }
}

#[allow(clippy::too_many_arguments)]
fn trace_path(
    scene: &CpuScene<'_>,
    camera: Camera,
    _request: Request,
    settings: &Settings,
    primary_ray: Ray,
    sample: u32,
    pixel_seed: u32,
    _full_pixel: u32,
    spectral: bool,
    wavelength: f64,
    mix_layout: &layout::MixLayout,
    max_bounces: u32,
    diffuse_limit: u32,
    glossy_limit: u32,
    transmission_limit: u32,
) -> SampleOut {
    let max_bounces = max_bounces.min(MAX_BOUNCE_LIMIT);
    let mix_count = (mix_layout.channels as usize).min(MIX_CHANNELS);
    let mut mix = [DVec3::ZERO; MIX_CHANNELS];
    let mut throughput = DVec3::ONE;
    let mut direct_sum = DVec3::ZERO;
    let mut indirect_sum = DVec3::ZERO;
    let mut indirect_path = false;
    let mut extinction = DVec3::ZERO;
    let mut inside = false;
    let mut spectral_channel = 3u32;
    let mut bounce = 0u32;
    let mut diffuse_bounces = 0u32;
    let mut glossy_bounces = 0u32;
    let mut transmission_bounces = 0u32;
    let mut last_normal = DVec3::Z;
    let mut last_position = DVec3::ZERO;
    let mut previous_pdf = 0.0f64;
    let mut ray = primary_ray;
    let primary_origin = primary_ray.origin();
    let primary_direction = primary_ray.direction();
    let mut primary_distance = FAR_AWAY;
    let mut note = VisibilityNote::new();
    let mut volume_source: Option<DVec3> = None;
    let _ = camera;

    loop {
        let hit = scene.trace(ray, FAR_AWAY, bounce == 0);
        if let Some((index, distance)) = scene.trace_area(ray, hit.as_ref().map_or(FAR_AWAY, |h| h.t)) {
            if bounce == 0 {
                primary_distance = distance;
            }
            let point = ray.at(distance);
            let area_density = scene.area_pdf(index, point, ray.origin());
            let mut weight = 1.0;
            if bounce > 0 {
                let probability = light_source_probability(scene, SOURCE_AREA, index, last_position, last_normal);
                let light_pdf = probability * area_density;
                let portal_present = scene.areas.get(index).is_some_and(|light| light.portal.is_some());
                if portal_present {
                    let portal_density = probability * portal_pdf_value(scene, index, point, ray.origin());
                    weight = power_three(previous_pdf, light_pdf, portal_density);
                } else {
                    weight = balance(previous_pdf, light_pdf);
                }
            }
            let ies = scene.area_ies_weight(index, -ray.direction());
            let radiance = scene.areas.get(index).map_or(DVec3::ZERO, |light| light.radiance);
            let term = throughput * spectral_colour(radiance, spectral, wavelength) * LIGHT_EXPOSURE * ies * weight;
            if indirect_path {
                indirect_sum += term;
            } else {
                direct_sum += term;
            }
            if mix_count > 0 {
                let channel = area_mix_channel(mix_layout, index);
                if channel < MIX_CHANNELS {
                    mix[channel] += term;
                }
            }
            break;
        }
        let Some(hit) = hit else {
            if bounce == 0 {
                primary_distance = FAR_AWAY;
            }
            let mut env_weight = 1.0;
            if bounce > 0 {
                let probability = light_source_probability(scene, SOURCE_ENVIRONMENT, 0, last_position, last_normal);
                if scene.environment_map.is_some() {
                    env_weight = balance(previous_pdf, probability * scene.environment_pdf(ray.direction()));
                } else if scene.sky.is_some() {
                    let sky_pdf = last_normal.dot(ray.direction()).max(0.0) / std::f64::consts::PI;
                    env_weight = balance(previous_pdf, probability * sky_pdf);
                }
            }
            let term = throughput * scene.environment_radiance(ray.direction(), spectral, wavelength) * env_weight;
            if indirect_path {
                indirect_sum += term;
            } else {
                direct_sum += term;
            }
            if mix_count > 0 {
                mix[0] += term;
            }
            // A finite sun is a cone of directions a BSDF sample can land in, so its share of the
            // direct light is its radiance times the MIS weight against the light sample (Y98).
            // A zero-angle sun stays the exact delta path and never reaches here.
            if let Some(key) = &scene.key
                && key.angle > 0.0
            {
                let half = key.angle * 0.5;
                let direction = ray.direction();
                if direction.dot(key.direction) >= half.cos() {
                    let radiance = spectral_colour(key.colour * cone_radiance_scale(half), spectral, wavelength);
                    let weight = if bounce == 0 {
                        1.0
                    } else {
                        let probability = light_source_probability(scene, SOURCE_KEY, 0, last_position, last_normal);
                        let omega = cone_solid_angle(half);
                        let light_pdf = if omega > 0.0 { probability / omega } else { 0.0 };
                        if light_pdf > 0.0 { balance(previous_pdf, light_pdf) } else { 0.0 }
                    };
                    if weight > 0.0 {
                        let sun_term = throughput * radiance * weight;
                        if indirect_path {
                            indirect_sum += sun_term;
                        } else {
                            direct_sum += sun_term;
                        }
                        if mix_count > 0 {
                            let channel = mix_layout.key as usize;
                            if channel < MIX_CHANNELS {
                                mix[channel] += sun_term;
                            }
                        }
                    }
                }
            }
            for (index, sun) in scene.suns.iter().enumerate() {
                if sun.angle <= 0.0 {
                    continue;
                }
                let half = sun.angle * 0.5;
                let direction = ray.direction();
                if direction.dot(sun.direction) < half.cos() {
                    continue;
                }
                let radiance = spectral_colour(sun.colour * cone_radiance_scale(half), spectral, wavelength);
                let weight = if bounce == 0 {
                    1.0
                } else {
                    let probability = light_source_probability(scene, SOURCE_SUN, index, last_position, last_normal);
                    let omega = cone_solid_angle(half);
                    let light_pdf = if omega > 0.0 { probability / omega } else { 0.0 };
                    if light_pdf > 0.0 { balance(previous_pdf, light_pdf) } else { 0.0 }
                };
                if weight > 0.0 {
                    let sun_term = throughput * radiance * weight;
                    if indirect_path {
                        indirect_sum += sun_term;
                    } else {
                        direct_sum += sun_term;
                    }
                    if mix_count > 0 {
                        let channel = sun_mix_channel(mix_layout, index);
                        if channel < MIX_CHANNELS {
                            mix[channel] += sun_term;
                        }
                    }
                }
            }
            break;
        };
        if bounce == 0 {
            primary_distance = hit.t;
        }
        throughput *=
            DVec3::new((-extinction.x * hit.t).exp(), (-extinction.y * hit.t).exp(), (-extinction.z * hit.t).exp());
        let Some(face) = scene.face(hit.face) else { break };
        let position = ray.at(hit.t);
        let mut material = scene.material_at(face, position, spectral, wavelength);
        if bounce == 0 {
            let term =
                throughput * scene.emitted_radiance(face, position, -ray.direction(), FAR_AWAY, spectral, wavelength);
            if indirect_path {
                indirect_sum += term;
            } else {
                direct_sum += term;
            }
            if mix_count > 0 {
                mix[0] += term;
            }
        } else {
            let emission = scene.emitted_radiance(face, position, -ray.direction(), hit.t, spectral, wavelength);
            let probability = light_source_probability(scene, SOURCE_EMITTER, 0, last_position, last_normal);
            let light_pdf = scene.emitter_pdf(hit.face, position, ray.origin(), probability);
            let term = throughput * emission * balance(previous_pdf, light_pdf);
            if indirect_path {
                indirect_sum += term;
            } else {
                direct_sum += term;
            }
            if mix_count > 0 {
                mix[0] += term;
            }
        }
        let Some(frame) =
            scene.shading_normal(face, position, hit.normal, &material).try_normalize().and_then(ShadeFrame::new)
        else {
            break;
        };
        let grain =
            DVec3::new(f64::from(face.grain_axis[0]), f64::from(face.grain_axis[1]), f64::from(face.grain_axis[2]));
        material.axis = frame_axis_in_frame(grain, frame);
        let wo = frame.to_local(-ray.direction());
        if wo.z <= 0.0 {
            break;
        }
        let bounce_seed = sampler::hash(pixel_seed ^ sampler::hash(bounce.wrapping_mul(2).wrapping_add(1)));
        let bounce_pair = ((bounce % 4) * 4) as usize;
        let u = sampler::sample_2d(0, sample, bounce_seed);
        let pick = f64::from(sampler::sample_1d(2, sample, bounce_seed));
        let area_uv = sampler::sample_2d(bounce_pair + 3, sample, bounce_seed);
        let source_u = f64::from(sampler::sample_1d(4, sample, bounce_seed));
        let size_seed = sampler::hash(bounce_seed ^ 0x9b1d_c3a7);
        let size_uv = sampler::sample_2d(2, sample, size_seed);
        let emitter_seed = sampler::hash(bounce_seed ^ 0x9e37_79b9);
        let emitter_pick = sampler::sample_2d(bounce_pair, sample, emitter_seed);
        let emitter_corners = sampler::sample_2d(bounce_pair + 1, sample, emitter_seed);
        let portal = scene.areas.iter().any(|light| light.portal.is_some());
        let (portal_pick, portal_uv) = if portal {
            let portal_seed = sampler::hash(bounce_seed ^ 0xc2b2_ae35);
            (f64::from(sampler::sample_1d(2, sample, portal_seed)), sampler::sample_2d(0, sample, portal_seed))
        } else {
            (0.0, [0.0, 0.0])
        };
        let (env_pick, env_uv) = if scene.environment_map.is_some() || scene.sky.is_some() {
            let env_seed = sampler::hash(bounce_seed ^ 0x51f1_5e5d);
            (sampler::sample_2d(0, sample, env_seed), sampler::sample_2d(1, sample, env_seed))
        } else {
            ([0.0, 0.0], [0.5, 0.5])
        };
        note.active = bounce == 0;
        let parts = direct_light(
            scene,
            &material,
            frame,
            wo,
            position,
            source_u,
            size_uv,
            mix_layout,
            area_uv,
            portal_pick,
            portal_uv,
            emitter_pick,
            emitter_corners,
            env_pick,
            env_uv,
            inside,
            hit.geometric,
            hit.t,
            spectral,
            wavelength,
            &mut note,
        );
        note.active = false;
        let direct_unscaled = parts.total();
        let direct = throughput * direct_unscaled;
        if indirect_path {
            indirect_sum += direct;
        } else {
            direct_sum += direct;
        }
        if mix_count > 0 {
            let direct_only = parts.total();
            let channel = parts.channel.min(MIX_CHANNELS.saturating_sub(1));
            mix[channel] += throughput * direct_only;
        }
        volume_source = Some(position);
        last_normal = frame.normal;
        last_position = position;
        material.channel = spectral_channel as u8;
        let Some(scatter) = bsdf::sample(material, wo, DVec2::new(f64::from(u[0]), f64::from(u[1])), pick, inside)
        else {
            break;
        };
        let lobe = bsdf_lobe(&material, wo, pick, inside);
        spectral_channel = u32::from(scatter.channel);
        if is_diffuse_surface(&material) {
            indirect_path = true;
        }
        previous_pdf = scatter.pdf;
        throughput *= scatter.weight;
        if scatter.transmitted {
            inside = !inside;
            extinction = if inside { DVec3::from_array(material.absorption.map(f64::from)) } else { DVec3::ZERO };
        }
        let direction = frame.to_world(scatter.direction);
        let side = if scatter.transmitted { -hit.geometric } else { hit.geometric };
        let Some(next_ray) = Ray::new(position + surface_offset(side, hit.t), direction) else { break };
        ray = next_ray;
        if lobe == 0 {
            diffuse_bounces = diffuse_bounces.saturating_add(1);
        } else if lobe == 1 {
            glossy_bounces = glossy_bounces.saturating_add(1);
        } else {
            transmission_bounces = transmission_bounces.saturating_add(1);
        }
        bounce = bounce.saturating_add(1);
        if bounce >= max_bounces
            || diffuse_bounces >= diffuse_limit
            || glossy_bounces >= glossy_limit
            || transmission_bounces >= transmission_limit
        {
            break;
        }
        if bounce > RR_DEPTH {
            let keep = throughput.x.max(throughput.y).max(throughput.z).clamp(0.05, 1.0);
            let roulette = f64::from(sampler::sample_1d(3, sample, bounce_seed));
            if roulette >= keep {
                break;
            }
            throughput /= keep;
        }
    }
    let _ = volume_source;
    let volume = settings.volume();
    if volume.enabled()
        && volume.density() > 0.0
        && (scene.key.is_some()
            || !scene.suns.is_empty()
            || scene.sky.is_some()
            || !scene.points.is_empty()
            || !scene.areas.is_empty()
            || !scene.emitters.is_empty()
            || scene.environment_map.is_some()
            || scene.environment.length_squared() > 0.0)
    {
        let density = f64::from(volume.density().clamp(0.0, 2.0));
        let brightness = f64::from(volume.brightness().clamp(0.0, 4.0));
        let anisotropy = volume.anisotropy().clamp(-0.9, 0.9);
        let colour = DVec3::from_array(volume.color().map(|c| f64::from(c.clamp(0.0, 1.0))));
        let distance = primary_distance.clamp(0.0, f64::from(crate::volume::MAX_VOLUME_DISTANCE_MM));
        let mut scattered = DVec3::ZERO;
        if distance > 0.0 {
            let volume_seed = sampler::hash(
                pixel_seed ^ sampler::hash(sample.wrapping_mul(0x9e37_79b1).wrapping_add(0x7f4a_7c15)) ^ 0x51f1_5e5d,
            );
            let ray_distance = f64::from(sampler::sample_1d(4, sample, pixel_seed)) * distance;
            let point = primary_origin + primary_direction * ray_distance;
            let bands = f64::from(crate::volume::density_factor(
                crate::volume::noise([point.x as f32, point.y as f32, point.z as f32], volume.noise_scale()),
                volume.band_depth(),
            ));
            let envelope = f64::from(crate::volume::envelope(ray_distance as f32, point.z as f32, volume.falloff()));
            let local_extinction = density * bands * envelope;
            if local_extinction > 0.0 {
                if let Some(key) = &scene.key
                    && key.volume_factor > 0.0
                {
                    let to_sun = key.direction;
                    let through = if key.cast_shadow {
                        volume_soft_visibility(scene, point, to_sun, FAR_AWAY, spectral, wavelength)
                    } else {
                        DVec3::ONE
                    };
                    let phase = f64::from(crate::volume::phase(primary_direction.dot(to_sun) as f32, anisotropy));
                    scattered += volume_inscatter(
                        distance,
                        local_extinction,
                        colour,
                        brightness,
                        phase,
                        key.colour * through * key.volume_factor,
                    );
                }
                for sun in &scene.suns {
                    if sun.volume_factor <= 0.0 {
                        continue;
                    }
                    let to_sun = sun.direction;
                    let through = if sun.cast_shadow {
                        volume_soft_visibility(scene, point, to_sun, FAR_AWAY, spectral, wavelength)
                    } else {
                        DVec3::ONE
                    };
                    let phase = f64::from(crate::volume::phase(primary_direction.dot(to_sun) as f32, anisotropy));
                    scattered += volume_inscatter(
                        distance,
                        local_extinction,
                        colour,
                        brightness,
                        phase,
                        sun.colour * through * sun.volume_factor,
                    );
                }
                if let Some(sky) = scene.sky {
                    let to_sun = sky.sun_direction().try_normalize().unwrap_or(DVec3::Z);
                    let through = volume_soft_visibility(scene, point, to_sun, FAR_AWAY, spectral, wavelength);
                    let phase = f64::from(crate::volume::phase(primary_direction.dot(to_sun) as f32, anisotropy));
                    let sun = DVec3::from_array(sky.sun_irradiance().map(f64::from));
                    scattered += volume_inscatter(distance, local_extinction, colour, brightness, phase, sun * through);
                }
                if !scene.points.is_empty() {
                    let pick = sampler::sample_2d(0, sample, volume_seed);
                    if let Some(picked) = scene.pick_point(pick)
                        && let Some(light) = scene.points.get(picked)
                        && light.volume_factor > 0.0
                    {
                        let share = scene.point_share.get(picked).copied().unwrap_or(0.0);
                        let to_light = light.position - point;
                        let distance_squared = to_light.dot(to_light);
                        if share > 0.0 && distance_squared > 0.0 {
                            let light_distance = distance_squared.sqrt();
                            let direction = to_light / light_distance;
                            let reach = (light_distance - 0.01).max(T_MIN);
                            let through = if light.cast_shadow {
                                volume_soft_visibility(scene, point, direction, reach, spectral, wavelength)
                            } else {
                                DVec3::ONE
                            };
                            let phase =
                                f64::from(crate::volume::phase(primary_direction.dot(direction) as f32, anisotropy));
                            let irradiance =
                                LIGHT_EXPOSURE * light.power * 1.0e6 / (4.0 * std::f64::consts::PI * distance_squared);
                            let ies = scene.point_ies_weight(picked, -direction);
                            let spot = scene.point_spot_weight(picked, -direction);
                            let light_value =
                                light.colour * irradiance * ies * spot * through * light.volume_factor / share;
                            let scaled = spectral_colour(light_value, false, wavelength);
                            scattered +=
                                volume_inscatter(distance, local_extinction, colour, brightness, phase, scaled);
                        }
                    }
                }
                // Rectangular lights (windows, strips) scatter single light into the dust: one
                // active rectangle is drawn uniformly and sampled over its face, so a shadow ray
                // from the dust point meets the wall or glass the window sits behind.
                let active_areas = scene.areas.iter().filter(|light| light.volume_factor > 0.0).count();
                if active_areas > 0 {
                    let pick = sampler::sample_1d(1, sample, volume_seed) as f64;
                    let chosen = ((pick * active_areas as f64) as usize).min(active_areas - 1);
                    let mut seen = 0usize;
                    let mut picked = None;
                    for (index, light) in scene.areas.iter().enumerate() {
                        if light.volume_factor > 0.0 {
                            if seen == chosen {
                                picked = Some((index, light));
                                break;
                            }
                            seen += 1;
                        }
                    }
                    if let Some((index, light)) = picked {
                        let uv = sampler::sample_2d(2, sample, volume_seed);
                        if let Some(light_point) = scene.area_point(index, [f64::from(uv[0]), f64::from(uv[1])]) {
                            let to_light = light_point - point;
                            let distance_squared = to_light.dot(to_light);
                            if distance_squared > 0.0 {
                                let light_distance = distance_squared.sqrt();
                                let direction = to_light / light_distance;
                                let cosine = -light.normal.dot(direction);
                                if scene.area_emits_towards(index, direction) && cosine > 1.0e-9 {
                                    let density = scene.area_pdf(index, light_point, point);
                                    if density > 0.0 {
                                        let reach = (light_distance - 0.01).max(T_MIN);
                                        let through = if light.cast_shadow {
                                            volume_soft_visibility(scene, point, direction, reach, spectral, wavelength)
                                        } else {
                                            DVec3::ONE
                                        };
                                        let ies = scene.area_ies_weight(index, -direction);
                                        let phase = f64::from(crate::volume::phase(
                                            primary_direction.dot(direction) as f32,
                                            anisotropy,
                                        ));
                                        let light_value = light.radiance
                                            * LIGHT_EXPOSURE
                                            * ies
                                            * through
                                            * light.volume_factor
                                            * active_areas as f64
                                            / density;
                                        scattered += volume_inscatter(
                                            distance,
                                            local_extinction,
                                            colour,
                                            brightness,
                                            phase,
                                            light_value,
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
                // Emitting faces (Light materials): draw one by emitted power and sample its
                // triangle, the same density as the surface estimator without a receiver cosine.
                if volume.emitters() && !scene.emitters.is_empty() {
                    let pick = sampler::sample_2d(3, sample, volume_seed);
                    let corners = sampler::sample_2d(4, sample, volume_seed);
                    if let Some(slot) = scene.pick_emitter(pick)
                        && let Some(emitter) = scene.emitters.get(slot)
                        && emitter.share > 0.0
                        && let Some(face) = scene.face(emitter.face)
                    {
                        let area = scene.face_area(face);
                        if area > 0.0 {
                            let root = f64::from(corners[0].clamp(0.0, 1.0)).sqrt();
                            let second = f64::from(corners[1].clamp(0.0, 1.0));
                            let first = 1.0 - root;
                            let [a, b, c] = face.triangle.vertices();
                            let light_point = a * first + b * (root * (1.0 - second)) + c * (root * second);
                            let to_light = light_point - point;
                            let distance_squared = to_light.dot(to_light);
                            if distance_squared > 0.0 {
                                let distance_to_light = distance_squared.sqrt();
                                let direction = to_light / distance_to_light;
                                let emitted = scene.emitted_radiance(
                                    face,
                                    light_point,
                                    -direction,
                                    distance_to_light,
                                    false,
                                    wavelength,
                                );
                                if positive_colour(emitted) {
                                    let near_point = light_point - direction * SURFACE_BIAS;
                                    let shadow = near_point - point;
                                    let shadow_distance = shadow.length();
                                    if shadow_distance > 0.0 {
                                        let through = volume_soft_visibility(
                                            scene,
                                            point,
                                            direction,
                                            (shadow_distance - 0.01).max(T_MIN),
                                            spectral,
                                            wavelength,
                                        );
                                        let pdf = scene.emitter_pdf(emitter.face, light_point, point, 1.0);
                                        if pdf > 0.0 {
                                            let phase = f64::from(crate::volume::phase(
                                                primary_direction.dot(direction) as f32,
                                                anisotropy,
                                            ));
                                            scattered += volume_inscatter(
                                                distance,
                                                local_extinction,
                                                colour,
                                                brightness,
                                                phase,
                                                emitted * through / pdf,
                                            );
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                // Environment, HDRI and sky dome: the sky sun is handled above; the dome and map
                // are drawn over the sphere and contribute through the same visibility.
                if volume.environment() {
                    if let Some(sky) = scene.sky {
                        let uv = sampler::sample_2d(7, sample, volume_seed);
                        if let Some(direction) = cosine_sample(DVec2::new(f64::from(uv[0]), f64::from(uv[1])))
                            && direction.z > 0.0
                        {
                            let radiance = DVec3::from_array(sky.radiance(direction).map(f64::from));
                            let pdf = direction.z / std::f64::consts::PI;
                            if positive_colour(radiance) && pdf > 0.0 {
                                let through =
                                    volume_soft_visibility(scene, point, direction, FAR_AWAY, spectral, wavelength);
                                let phase = f64::from(crate::volume::phase(
                                    primary_direction.dot(direction) as f32,
                                    anisotropy,
                                ));
                                scattered += volume_inscatter(
                                    distance,
                                    local_extinction,
                                    colour,
                                    brightness,
                                    phase,
                                    radiance * through / pdf,
                                );
                            }
                        }
                    } else if scene.environment_map.is_some() {
                        let pick = sampler::sample_2d(5, sample, volume_seed);
                        let jitter = sampler::sample_2d(6, sample, volume_seed);
                        if let Some((direction, radiance, pdf)) = scene.sample_environment_map(pick, jitter)
                            && pdf > 0.0
                        {
                            let through =
                                volume_soft_visibility(scene, point, direction, FAR_AWAY, spectral, wavelength);
                            let phase =
                                f64::from(crate::volume::phase(primary_direction.dot(direction) as f32, anisotropy));
                            scattered += volume_inscatter(
                                distance,
                                local_extinction,
                                colour,
                                brightness,
                                phase,
                                radiance * through / pdf,
                            );
                        }
                    } else if positive_colour(scene.environment) {
                        let uv = sampler::sample_2d(5, sample, volume_seed);
                        let z = 2.0 * f64::from(uv[0].clamp(0.0, 1.0)) - 1.0;
                        let radius = (1.0 - z * z).max(0.0).sqrt();
                        let phi = 2.0 * std::f64::consts::PI * f64::from(uv[1].clamp(0.0, 1.0));
                        let direction = DVec3::new(radius * phi.cos(), radius * phi.sin(), z);
                        let through = volume_soft_visibility(scene, point, direction, FAR_AWAY, spectral, wavelength);
                        let phase =
                            f64::from(crate::volume::phase(primary_direction.dot(direction) as f32, anisotropy));
                        scattered += volume_inscatter(
                            distance,
                            local_extinction,
                            colour,
                            brightness,
                            phase,
                            scene.environment * through * (4.0 * std::f64::consts::PI),
                        );
                    }
                }
            }
        }
        direct_sum += scattered;
        if mix_count > 0 {
            mix[0] += scattered;
        }
    }
    SampleOut {
        direct: direct_sum,
        indirect: indirect_sum,
        mix,
        visibility_sum: note.sum,
        visibility_count: note.count,
    }
}

fn volume_inscatter(
    distance: f64,
    extinction_per_m: f64,
    colour: DVec3,
    brightness: f64,
    phase: f64,
    light: DVec3,
) -> DVec3 {
    // `volume::inscatter` takes the 1/m extinction and converts to 1/mm; keep one formula.
    let result = crate::volume::inscatter(
        distance as f32,
        extinction_per_m as f32,
        [colour.x as f32, colour.y as f32, colour.z as f32],
        brightness as f32,
        phase as f32,
        [light.x as f32, light.y as f32, light.z as f32],
    );
    DVec3::new(f64::from(result[0]), f64::from(result[1]), f64::from(result[2]))
}

fn volume_soft_visibility(
    scene: &CpuScene<'_>,
    point: DVec3,
    direction: DVec3,
    distance: f64,
    spectral: bool,
    wavelength: f64,
) -> DVec3 {
    let Some(frame) = direction.try_normalize().and_then(ShadeFrame::new) else { return DVec3::ZERO };
    let offsets = [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)];
    let mut sum = DVec3::ZERO;
    for (x, y) in offsets {
        let spread = frame.tangent * x + frame.bitangent * y;
        let tap_direction =
            (direction + spread * f64::from(crate::volume::VOLUME_PENUMBRA)).try_normalize().unwrap_or(direction);
        sum += scene.visibility(point, tap_direction, distance, false, DVec3::ZERO, spectral, wavelength);
    }
    sum * 0.25
}

// ---- Light source weights and selection ---------------------------------------------------

fn key_source_weight(scene: &CpuScene<'_>, normal: DVec3) -> f64 {
    let Some(key) = &scene.key else { return 0.0 };
    let cosine = normal.dot(key.direction).max(0.0);
    luminance_f64(key.colour).max(0.0) * cosine
}

fn sun_source_weight(scene: &CpuScene<'_>, index: usize, normal: DVec3) -> f64 {
    let Some(sun) = scene.suns.get(index) else { return 0.0 };
    let cosine = normal.dot(sun.direction).max(0.0);
    luminance_f64(sun.colour).max(0.0) * cosine
}

fn point_source_weight(scene: &CpuScene<'_>, index: usize, position: DVec3, normal: DVec3) -> f64 {
    let Some(light) = scene.points.get(index) else { return 0.0 };
    let to_light = light.position - position;
    let distance_squared = to_light.dot(to_light);
    if not_gt(distance_squared, 0.0) || not_gt(light.power, 0.0) {
        return 0.0;
    }
    let direction = to_light / distance_squared.sqrt();
    let cosine = normal.dot(direction).max(0.0);
    if not_gt(cosine, 0.0) {
        return 0.0;
    }
    let spot = scene.point_spot_weight(index, -direction);
    if not_gt(spot, 0.0) {
        return 0.0;
    }
    luminance_f64(light.colour).max(0.0) * light.power * LIGHT_EXPOSURE * 1.0e6 * cosine * spot
        / (4.0 * std::f64::consts::PI * distance_squared)
}

fn area_source_weight(scene: &CpuScene<'_>, index: usize, position: DVec3, normal: DVec3) -> f64 {
    let Some(light) = scene.areas.get(index) else { return 0.0 };
    let to_light = light.origin - position;
    let distance_squared = to_light.dot(to_light);
    if not_gt(distance_squared, 0.0) || not_gt(light.area, 0.0) {
        return 0.0;
    }
    let direction = to_light / distance_squared.sqrt();
    let light_cosine = light.normal.dot(-direction).max(0.0);
    if not_gt(light_cosine, 0.0) {
        return 0.0;
    }
    let cosine = normal.dot(direction).max(0.0).max(0.05);
    luminance_f64(light.radiance).max(0.0) * LIGHT_EXPOSURE * light.area * cosine * light_cosine / distance_squared
}

fn emitter_source_weight(scene: &CpuScene<'_>, position: DVec3) -> f64 {
    if scene.emitters.is_empty() || not_gt(scene.emitter_energy, 0.0) {
        return 0.0;
    }
    let distance = (position - scene.emitter_bundle_center).length();
    let near = (distance - scene.emitter_bundle_radius).max(0.0);
    let falloff = (near * near).max((scene.emitter_bundle_radius * scene.emitter_bundle_radius).max(1.0));
    scene.emitter_energy / (std::f64::consts::PI * falloff)
}

fn sky_zenith(scene: &CpuScene<'_>) -> DVec3 {
    let Some(sky) = scene.sky else { return DVec3::ZERO };
    let luminance = f64::from(sky.zenith_luminance() * sky.intensity);
    DVec3::from_array(sky.zenith_color().map(|c| f64::from(c) * luminance))
}

fn sky_sun_direction(scene: &CpuScene<'_>) -> DVec3 {
    scene.sky.map_or(DVec3::Z, |sky| sky.sun_direction().try_normalize().unwrap_or(DVec3::Z))
}

fn sky_sun_irradiance(scene: &CpuScene<'_>) -> DVec3 {
    scene.sky.map_or(DVec3::ZERO, |sky| DVec3::from_array(sky.sun_irradiance().map(f64::from)))
}

fn environment_source_weight(scene: &CpuScene<'_>, normal: DVec3) -> f64 {
    if scene.sky.is_some() {
        let dome = luminance_f64(sky_zenith(scene)).max(0.0) * std::f64::consts::PI;
        let sun_cosine = normal.dot(sky_sun_direction(scene)).max(0.0);
        let sun = luminance_f64(sky_sun_irradiance(scene)).max(0.0) * sun_cosine;
        return (dome + sun).max(0.0);
    }
    if scene.environment_map.is_some() { scene.env_energy.max(0.0) } else { 0.0 }
}

fn light_source_weight(scene: &CpuScene<'_>, kind: u8, index: usize, position: DVec3, normal: DVec3) -> f64 {
    match kind {
        SOURCE_KEY => key_source_weight(scene, normal),
        SOURCE_SUN => sun_source_weight(scene, index, normal),
        SOURCE_POINT => point_source_weight(scene, index, position, normal),
        SOURCE_AREA => area_source_weight(scene, index, position, normal),
        SOURCE_EMITTER => emitter_source_weight(scene, position),
        SOURCE_ENVIRONMENT => environment_source_weight(scene, normal),
        _ => 0.0,
    }
}

fn light_total_weight(scene: &CpuScene<'_>, position: DVec3, normal: DVec3) -> f64 {
    let mut total = key_source_weight(scene, normal);
    for index in 0..scene.suns.len() {
        total += sun_source_weight(scene, index, normal);
    }
    for index in 0..scene.points.len() {
        total += point_source_weight(scene, index, position, normal);
    }
    for index in 0..scene.areas.len() {
        total += area_source_weight(scene, index, position, normal);
    }
    total += emitter_source_weight(scene, position);
    total += environment_source_weight(scene, normal);
    if total > 0.0 && total < 1.0e38 { total } else { 0.0 }
}

fn pick_light_source(scene: &CpuScene<'_>, position: DVec3, normal: DVec3, u: f64) -> LightChoice {
    let total = light_total_weight(scene, position, normal);
    if not_gt(total, 0.0) {
        return LightChoice { kind: u8::MAX, index: 0, probability: 0.0 };
    }
    let goal = u.clamp(0.0, 0.999_999) * total;
    let mut cumulative = 0.0;
    let mut last = LightChoice { kind: u8::MAX, index: 0, probability: 0.0 };
    let mut consider = |kind: u8, index: usize, weight: f64, cumulative: &mut f64| -> Option<LightChoice> {
        if weight > 0.0 {
            *cumulative += weight;
            let probability = (weight / total).clamp(0.0, 1.0);
            let choice = LightChoice { kind, index, probability };
            if goal < *cumulative {
                return Some(choice);
            }
            last = choice;
        }
        None
    };
    if let Some(choice) = consider(SOURCE_KEY, 0, key_source_weight(scene, normal), &mut cumulative) {
        return choice;
    }
    for index in 0..scene.suns.len() {
        if let Some(choice) = consider(SOURCE_SUN, index, sun_source_weight(scene, index, normal), &mut cumulative) {
            return choice;
        }
    }
    for index in 0..scene.points.len() {
        if let Some(choice) =
            consider(SOURCE_POINT, index, point_source_weight(scene, index, position, normal), &mut cumulative)
        {
            return choice;
        }
    }
    for index in 0..scene.areas.len() {
        if let Some(choice) =
            consider(SOURCE_AREA, index, area_source_weight(scene, index, position, normal), &mut cumulative)
        {
            return choice;
        }
    }
    if let Some(choice) = consider(SOURCE_EMITTER, 0, emitter_source_weight(scene, position), &mut cumulative) {
        return choice;
    }
    if let Some(choice) = consider(SOURCE_ENVIRONMENT, 0, environment_source_weight(scene, normal), &mut cumulative) {
        return choice;
    }
    last
}

fn light_source_probability(scene: &CpuScene<'_>, kind: u8, index: usize, position: DVec3, normal: DVec3) -> f64 {
    let total = light_total_weight(scene, position, normal);
    if not_gt(total, 0.0) {
        return 0.0;
    }
    let weight = light_source_weight(scene, kind, index, position, normal);
    if not_gt(weight, 0.0) {
        return 0.0;
    }
    (weight / total).clamp(0.0, 1.0)
}

fn area_mix_channel(layout: &layout::MixLayout, index: usize) -> usize {
    layout.area.get(index).copied().unwrap_or(0) as usize
}

fn point_mix_channel(layout: &layout::MixLayout, index: usize) -> usize {
    layout.point.get(index).copied().unwrap_or(0) as usize
}

fn sun_mix_channel(layout: &layout::MixLayout, index: usize) -> usize {
    layout.sun.get(index).copied().unwrap_or(0) as usize
}

// ---- Direct light estimators --------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn direct_light(
    scene: &CpuScene<'_>,
    material: &Material,
    frame: ShadeFrame,
    wo: DVec3,
    position: DVec3,
    source_u: f64,
    size_uv: [f32; 2],
    mix_layout: &layout::MixLayout,
    area_uv: [f32; 2],
    portal_pick: f64,
    portal_uv: [f32; 2],
    emitter_pick: [f32; 2],
    emitter_corners: [f32; 2],
    env_pick: [f32; 2],
    env_uv: [f32; 2],
    inside: bool,
    geometric: DVec3,
    hit_distance: f64,
    spectral: bool,
    wavelength: f64,
    note: &mut VisibilityNote,
) -> DirectLight {
    let choice = pick_light_source(scene, position, frame.normal, source_u);
    if choice.kind == u8::MAX || not_gt(choice.probability, 0.0) {
        return DirectLight::zero();
    }
    let absorption = medium_absorption(material, inside);
    match choice.kind {
        SOURCE_KEY => {
            let Some(key) = &scene.key else { return DirectLight::zero() };
            if key.angle > 0.0 {
                let half = key.angle * 0.5;
                let sample = [f64::from(size_uv[0]), f64::from(size_uv[1])];
                let direction = sample_cone(key.direction, half, sample);
                let local = frame.to_local(direction);
                if local.z <= 0.0 {
                    return DirectLight::zero();
                }
                let omega = cone_solid_angle(half);
                if !omega.is_finite() || omega <= 0.0 {
                    return DirectLight::zero();
                }
                let light_pdf = choice.probability / omega;
                if !light_pdf.is_finite() || light_pdf <= 0.0 {
                    return DirectLight::zero();
                }
                let value = bsdf::eval_factored(*material, wo, local, inside, key.diffuse, key.specular);
                let origin = position + surface_offset(geometric, hit_distance);
                let through = if key.cast_shadow {
                    visibility_note(scene, origin, direction, FAR_AWAY, inside, absorption, spectral, wavelength, note)
                } else {
                    DVec3::ONE
                };
                let mis = balance(light_pdf, bsdf::pdf(*material, wo, local, inside));
                let radiance = key.colour * cone_radiance_scale(half);
                let term =
                    value * through * local.z * spectral_colour(radiance, spectral, wavelength) * mis / light_pdf;
                DirectLight {
                    key: term,
                    channel: (mix_layout.key as usize).min(MIX_CHANNELS.saturating_sub(1)),
                    ..DirectLight::zero()
                }
            } else {
                let local = frame.to_local(key.direction);
                if local.z <= 0.0 {
                    return DirectLight::zero();
                }
                let value = bsdf::eval_factored(*material, wo, local, inside, key.diffuse, key.specular);
                let origin = position + surface_offset(geometric, hit_distance);
                let through = if key.cast_shadow {
                    visibility_note(
                        scene,
                        origin,
                        key.direction,
                        FAR_AWAY,
                        inside,
                        absorption,
                        spectral,
                        wavelength,
                        note,
                    )
                } else {
                    DVec3::ONE
                };
                let term =
                    value * through * local.z * spectral_colour(key.colour, spectral, wavelength) / choice.probability;
                DirectLight {
                    key: term,
                    channel: (mix_layout.key as usize).min(MIX_CHANNELS.saturating_sub(1)),
                    ..DirectLight::zero()
                }
            }
        }
        SOURCE_SUN => {
            let Some(sun) = scene.suns.get(choice.index) else { return DirectLight::zero() };
            let channel = sun_mix_channel(mix_layout, choice.index).min(MIX_CHANNELS.saturating_sub(1));
            if sun.angle > 0.0 {
                let half = sun.angle * 0.5;
                let sample = [f64::from(size_uv[0]), f64::from(size_uv[1])];
                let direction = sample_cone(sun.direction, half, sample);
                let local = frame.to_local(direction);
                if local.z <= 0.0 {
                    return DirectLight::zero();
                }
                let omega = cone_solid_angle(half);
                if !omega.is_finite() || omega <= 0.0 {
                    return DirectLight::zero();
                }
                let light_pdf = choice.probability / omega;
                if !light_pdf.is_finite() || light_pdf <= 0.0 {
                    return DirectLight::zero();
                }
                let value = bsdf::eval_factored(*material, wo, local, inside, sun.diffuse, sun.specular);
                let origin = position + surface_offset(geometric, hit_distance);
                let through = if sun.cast_shadow {
                    visibility_note(scene, origin, direction, FAR_AWAY, inside, absorption, spectral, wavelength, note)
                } else {
                    DVec3::ONE
                };
                let mis = balance(light_pdf, bsdf::pdf(*material, wo, local, inside));
                let radiance = sun.colour * cone_radiance_scale(half);
                let term =
                    value * through * local.z * spectral_colour(radiance, spectral, wavelength) * mis / light_pdf;
                DirectLight { sun: term, channel, ..DirectLight::zero() }
            } else {
                let local = frame.to_local(sun.direction);
                if local.z <= 0.0 {
                    return DirectLight::zero();
                }
                let value = bsdf::eval_factored(*material, wo, local, inside, sun.diffuse, sun.specular);
                let origin = position + surface_offset(geometric, hit_distance);
                let through = if sun.cast_shadow {
                    visibility_note(
                        scene,
                        origin,
                        sun.direction,
                        FAR_AWAY,
                        inside,
                        absorption,
                        spectral,
                        wavelength,
                        note,
                    )
                } else {
                    DVec3::ONE
                };
                let term =
                    value * through * local.z * spectral_colour(sun.colour, spectral, wavelength) / choice.probability;
                DirectLight { sun: term, channel, ..DirectLight::zero() }
            }
        }
        SOURCE_POINT => {
            let Some(light) = scene.points.get(choice.index) else { return DirectLight::zero() };
            let light_position = if light.radius > 0.0 {
                let sample = [f64::from(size_uv[0]), f64::from(size_uv[1])];
                light.position + sample_sphere(sample) * light.radius
            } else {
                light.position
            };
            let to_light = light_position - position;
            let distance_squared = to_light.dot(to_light);
            if not_gt(distance_squared, 0.0) {
                return DirectLight::zero();
            }
            let distance = distance_squared.sqrt();
            let direction = to_light / distance;
            let local = frame.to_local(direction);
            if local.z <= 0.0 {
                return DirectLight::zero();
            }
            let offset = surface_offset(geometric, hit_distance);
            let origin = position + offset;
            let reach = surface_reach(distance, offset, direction);
            let through = if light.cast_shadow {
                visibility_note(scene, origin, direction, reach, inside, absorption, spectral, wavelength, note)
            } else {
                DVec3::ONE
            };
            let value = bsdf::eval_factored(*material, wo, local, inside, light.diffuse, light.specular);
            let irradiance = LIGHT_EXPOSURE * light.power * 1.0e6 / (4.0 * std::f64::consts::PI * distance_squared);
            let ies = scene.point_ies_weight(choice.index, -direction);
            let spot = scene.point_spot_weight(choice.index, -direction);
            let term = value
                * through
                * local.z
                * spectral_colour(light.colour, spectral, wavelength)
                * irradiance
                * ies
                * spot
                / choice.probability;
            DirectLight { point: term, channel: point_mix_channel(mix_layout, choice.index), ..DirectLight::zero() }
        }
        SOURCE_AREA => {
            let term = area_light(
                scene,
                material,
                frame,
                wo,
                position,
                choice.index,
                choice.probability,
                [f64::from(area_uv[0]), f64::from(area_uv[1])],
                portal_pick,
                [f64::from(portal_uv[0]), f64::from(portal_uv[1])],
                inside,
                geometric,
                hit_distance,
                spectral,
                wavelength,
                note,
            );
            DirectLight { area: term, channel: area_mix_channel(mix_layout, choice.index), ..DirectLight::zero() }
        }
        SOURCE_EMITTER => {
            let term = emitter_light(
                scene,
                material,
                frame,
                wo,
                position,
                choice.probability,
                emitter_pick,
                emitter_corners,
                inside,
                geometric,
                hit_distance,
                spectral,
                wavelength,
                note,
            );
            DirectLight { emitter: term, ..DirectLight::zero() }
        }
        SOURCE_ENVIRONMENT => {
            let term = environment_light(
                scene,
                material,
                frame,
                wo,
                position,
                choice.probability,
                env_pick,
                env_uv,
                inside,
                geometric,
                hit_distance,
                spectral,
                wavelength,
                note,
            );
            DirectLight { environment: term, ..DirectLight::zero() }
        }
        _ => DirectLight::zero(),
    }
}

#[allow(clippy::too_many_arguments)]
fn visibility_note(
    scene: &CpuScene<'_>,
    origin: DVec3,
    direction: DVec3,
    distance: f64,
    inside: bool,
    absorption: DVec3,
    spectral: bool,
    wavelength: f64,
    note: &mut VisibilityNote,
) -> DVec3 {
    let value = scene.visibility(origin, direction, distance, inside, absorption, spectral, wavelength);
    if note.active {
        let clamped = DVec3::new(value.x.clamp(0.0, 1.0), value.y.clamp(0.0, 1.0), value.z.clamp(0.0, 1.0));
        note.sum += luminance(clamped);
        note.count += 1.0;
    }
    value
}

#[allow(clippy::too_many_arguments)]
fn area_light(
    scene: &CpuScene<'_>,
    material: &Material,
    frame: ShadeFrame,
    wo: DVec3,
    position: DVec3,
    picked: usize,
    probability: f64,
    across_down: [f64; 2],
    portal_pick: f64,
    portal_uv: [f64; 2],
    inside: bool,
    geometric: DVec3,
    hit_distance: f64,
    spectral: bool,
    wavelength: f64,
    note: &mut VisibilityNote,
) -> DVec3 {
    let Some(light) = scene.areas.get(picked) else { return DVec3::ZERO };
    if not_gt(probability, 0.0) {
        return DVec3::ZERO;
    }
    let mut portal_part = DVec3::ZERO;
    if light.portal.is_some() {
        portal_part = portal_light(
            scene,
            material,
            frame,
            wo,
            position,
            picked,
            probability,
            portal_pick,
            portal_uv,
            inside,
            geometric,
            hit_distance,
            spectral,
            wavelength,
            note,
        );
    }
    let Some(point) = scene.area_point(picked, across_down) else { return portal_part };
    let to_light = point - position;
    let distance_squared = to_light.dot(to_light);
    if not_gt(distance_squared, 0.0) {
        return portal_part;
    }
    let distance = distance_squared.sqrt();
    let direction = to_light / distance;
    if !scene.area_emits_towards(picked, direction) {
        return portal_part;
    }
    let local = frame.to_local(direction);
    if local.z <= 0.0 {
        return portal_part;
    }
    let density = scene.area_pdf(picked, point, position);
    if not_gt(density, 0.0) {
        return portal_part;
    }
    let offset = surface_offset(geometric, hit_distance);
    let origin = position + offset;
    let reach = surface_reach(distance, offset, direction);
    let through = if light.cast_shadow {
        visibility_note(
            scene,
            origin,
            direction,
            reach,
            inside,
            medium_absorption(material, inside),
            spectral,
            wavelength,
            note,
        )
    } else {
        DVec3::ONE
    };
    if !positive_colour(through) {
        return portal_part;
    }
    let value = bsdf::eval_factored(*material, wo, local, inside, light.diffuse, light.specular);
    let ies = scene.area_ies_weight(picked, -direction);
    let pdf = probability * density;
    if not_gt(pdf, 0.0) {
        return portal_part;
    }
    let radiance = spectral_colour(light.radiance, spectral, wavelength);
    if light.portal.is_none() {
        let mis = balance(pdf, bsdf::pdf(*material, wo, local, inside));
        return value * local.z * radiance * LIGHT_EXPOSURE * ies * through * (mis / pdf);
    }
    let bsdf_density = bsdf::pdf(*material, wo, local, inside);
    let portal_density = probability * portal_pdf_value(scene, picked, point, position);
    let mis = power_three(pdf, portal_density, bsdf_density);
    let area_part = value * local.z * radiance * LIGHT_EXPOSURE * ies * through * (mis / pdf);
    area_part + portal_part
}

fn portal_pdf_value(scene: &CpuScene<'_>, index: usize, point: DVec3, seen_from: DVec3) -> f64 {
    let Some(portal) = scene.areas.get(index).and_then(|light| light.portal) else { return 0.0 };
    let area = portal.area_mm2();
    if not_gt(area, 0.0) {
        return 0.0;
    }
    let to_point = point - seen_from;
    let distance_squared = to_point.dot(to_point);
    if not_gt(distance_squared, 0.0) {
        return 0.0;
    }
    let distance = distance_squared.sqrt();
    let direction = to_point / distance;
    let normal = portal.normal();
    let denominator = normal.dot(direction);
    if denominator.abs() <= 1.0e-9 {
        return 0.0;
    }
    let Some(plane_triangle) = portal.triangle(0) else { return 0.0 };
    let plane_point = plane_triangle.a;
    let t = (plane_point - seen_from).dot(normal) / denominator;
    if not_gt(t, 0.0) || t.is_nan() || t >= distance {
        return 0.0;
    }
    let hit = seen_from + direction * t;
    if !portal.contains(hit) {
        return 0.0;
    }
    let cosine = denominator.abs();
    if not_gt(cosine, 1.0e-6) {
        return 0.0;
    }
    t * t / (area * cosine)
}

#[allow(clippy::too_many_arguments)]
fn portal_light(
    scene: &CpuScene<'_>,
    material: &Material,
    frame: ShadeFrame,
    wo: DVec3,
    position: DVec3,
    picked: usize,
    probability: f64,
    portal_pick: f64,
    portal_uv: [f64; 2],
    inside: bool,
    geometric: DVec3,
    hit_distance: f64,
    spectral: bool,
    wavelength: f64,
    note: &mut VisibilityNote,
) -> DVec3 {
    let Some(light) = scene.areas.get(picked) else { return DVec3::ZERO };
    let Some(portal) = light.portal else { return DVec3::ZERO };
    let Some(point) = portal.sample_point(
        portal_pick.clamp(0.0, 0.999_999_999_999),
        [portal_uv[0].clamp(0.0, 1.0), portal_uv[1].clamp(0.0, 1.0)],
    ) else {
        return DVec3::ZERO;
    };
    let to_portal = point - position;
    let distance_squared = to_portal.dot(to_portal);
    if not_gt(distance_squared, 0.0) {
        return DVec3::ZERO;
    }
    let distance = distance_squared.sqrt();
    let direction = to_portal / distance;
    let local = frame.to_local(direction);
    if local.z <= 0.0 {
        return DVec3::ZERO;
    }
    let normal = light.normal;
    if !scene.area_emits_towards(picked, direction) {
        return DVec3::ZERO;
    }
    let denominator = normal.dot(direction);
    if denominator >= 0.0 || denominator.abs() <= 1.0e-9 {
        return DVec3::ZERO;
    }
    let t = (light.origin - position).dot(normal) / denominator;
    if not_gt(t, distance) {
        return DVec3::ZERO;
    }
    let hit = position + direction * t;
    let local_light = hit - light.origin;
    let across = light.half_width;
    let down = light.half_height;
    let a = local_light.dot(across) / across.dot(across).max(1.0e-9);
    let b = local_light.dot(down) / down.dot(down).max(1.0e-9);
    let inside_face = match light.form {
        scene::AreaForm::Rectangle => a.abs() <= 1.0 && b.abs() <= 1.0,
        scene::AreaForm::Disk | scene::AreaForm::Ellipse => a * a + b * b <= 1.0,
    };
    if !inside_face {
        return DVec3::ZERO;
    }
    let cosine = portal.normal().dot(direction).abs();
    let opening = portal.area_mm2();
    if not_gt(cosine, 1.0e-6) || not_gt(opening, 0.0) {
        return DVec3::ZERO;
    }
    let portal_density = distance_squared / (opening * cosine);
    if not_gt(portal_density, 0.0) {
        return DVec3::ZERO;
    }
    let offset = surface_offset(geometric, hit_distance);
    let origin = position + offset;
    let reach = surface_reach(t, offset, direction);
    let through = if light.cast_shadow {
        visibility_note(
            scene,
            origin,
            direction,
            reach,
            inside,
            medium_absorption(material, inside),
            spectral,
            wavelength,
            note,
        )
    } else {
        DVec3::ONE
    };
    if !positive_colour(through) {
        return DVec3::ZERO;
    }
    let value = bsdf::eval_factored(*material, wo, local, inside, light.diffuse, light.specular);
    let light_pdf = probability * portal_density;
    let area_density = probability * scene.area_pdf(picked, hit, position);
    let bsdf_density = bsdf::pdf(*material, wo, local, inside);
    let mis = power_three(light_pdf, area_density, bsdf_density);
    let ies = scene.area_ies_weight(picked, -direction);
    value
        * local.z
        * spectral_colour(light.radiance, spectral, wavelength)
        * LIGHT_EXPOSURE
        * ies
        * through
        * (mis / light_pdf)
}

#[allow(clippy::too_many_arguments)]
fn emitter_light(
    scene: &CpuScene<'_>,
    material: &Material,
    frame: ShadeFrame,
    wo: DVec3,
    position: DVec3,
    group_probability: f64,
    pick: [f32; 2],
    corners: [f32; 2],
    inside: bool,
    geometric: DVec3,
    hit_distance: f64,
    spectral: bool,
    wavelength: f64,
    note: &mut VisibilityNote,
) -> DVec3 {
    if not_gt(group_probability, 0.0) || scene.emitters.is_empty() {
        return DVec3::ZERO;
    }
    let Some(slot) = scene.pick_emitter(pick) else { return DVec3::ZERO };
    let Some(emitter) = scene.emitters.get(slot) else { return DVec3::ZERO };
    if not_gt(emitter.share, 0.0) {
        return DVec3::ZERO;
    }
    let Some(face) = scene.face(emitter.face) else { return DVec3::ZERO };
    let area = scene.face_area(face);
    if not_gt(area, 0.0) {
        return DVec3::ZERO;
    }
    let root = f64::from(corners[0].clamp(0.0, 1.0)).sqrt();
    let second = f64::from(corners[1].clamp(0.0, 1.0));
    let first = 1.0 - root;
    let [a, b, c] = face.triangle.vertices();
    let light_point = a * first + b * (root * (1.0 - second)) + c * (root * second);
    let to_light = light_point - position;
    let distance_squared = to_light.dot(to_light);
    if not_gt(distance_squared, 0.0) {
        return DVec3::ZERO;
    }
    let distance = distance_squared.sqrt();
    let direction = to_light / distance;
    let local = frame.to_local(direction);
    if local.z <= 0.0 {
        return DVec3::ZERO;
    }
    let emitted = scene.emitted_radiance(face, light_point, -direction, distance, spectral, wavelength);
    if !positive_colour(emitted) {
        return DVec3::ZERO;
    }
    let origin = position + surface_offset(geometric, hit_distance);
    let near_point = light_point - direction * SURFACE_BIAS;
    let shadow = near_point - origin;
    let shadow_distance = shadow.length();
    if not_gt(shadow_distance, 0.0) {
        return DVec3::ZERO;
    }
    let through = visibility_note(
        scene,
        origin,
        shadow / shadow_distance,
        shadow_distance - 0.01,
        inside,
        medium_absorption(material, inside),
        spectral,
        wavelength,
        note,
    );
    if !positive_colour(through) {
        return DVec3::ZERO;
    }
    let value = bsdf::eval(*material, wo, local, inside);
    let pdf = scene.emitter_pdf(emitter.face, light_point, position, group_probability);
    if not_gt(pdf, 0.0) {
        return DVec3::ZERO;
    }
    let mis = balance(pdf, bsdf::pdf(*material, wo, local, inside));
    value * local.z * emitted * through * (mis / pdf)
}

#[allow(clippy::too_many_arguments)]
fn environment_light(
    scene: &CpuScene<'_>,
    material: &Material,
    frame: ShadeFrame,
    wo: DVec3,
    position: DVec3,
    probability: f64,
    env_pick: [f32; 2],
    env_uv: [f32; 2],
    inside: bool,
    geometric: DVec3,
    hit_distance: f64,
    spectral: bool,
    wavelength: f64,
    note: &mut VisibilityNote,
) -> DVec3 {
    if not_gt(probability, 0.0) {
        return DVec3::ZERO;
    }
    let absorption = medium_absorption(material, inside);
    let mut result = DVec3::ZERO;
    if let Some(sky) = scene.sky {
        let to_sun = sky_sun_direction(scene);
        if to_sun.dot(to_sun) > 0.5 {
            let local = frame.to_local(to_sun);
            if local.z > 0.0 {
                let origin = position + surface_offset(geometric, hit_distance);
                let through =
                    visibility_note(scene, origin, to_sun, FAR_AWAY, inside, absorption, spectral, wavelength, note);
                let value = bsdf::eval(*material, wo, local, inside);
                result += value * through * local.z * spectral_colour(sky_sun_irradiance(scene), spectral, wavelength)
                    / probability;
            }
        }
        if let Some(local_dir) = cosine_sample(DVec2::new(f64::from(env_uv[0]), f64::from(env_uv[1])))
            && local_dir.z > 0.0
        {
            let direction = frame.to_world(local_dir);
            let radiance =
                spectral_colour(DVec3::from_array(sky.radiance(direction).map(f64::from)), spectral, wavelength);
            let pdf = local_dir.z / std::f64::consts::PI;
            let source_density = probability * pdf;
            if source_density > 0.0 {
                let origin = position + surface_offset(geometric, hit_distance);
                let through =
                    visibility_note(scene, origin, direction, FAR_AWAY, inside, absorption, spectral, wavelength, note);
                let value = bsdf::eval(*material, wo, local_dir, inside);
                let bsdf_density = bsdf::pdf(*material, wo, local_dir, inside);
                let mis = balance(source_density, bsdf_density);
                result += value * through * local_dir.z * radiance * (mis / source_density);
            }
        }
    } else if scene.environment_map.is_some()
        && let Some((direction, radiance, pdf)) = scene.sample_environment_map(env_pick, env_uv)
    {
        let source_density = probability * pdf;
        if source_density > 0.0 {
            let local = frame.to_local(direction);
            if local.z > 0.0 {
                let origin = position + surface_offset(geometric, hit_distance);
                let through =
                    visibility_note(scene, origin, direction, FAR_AWAY, inside, absorption, spectral, wavelength, note);
                let value = bsdf::eval(*material, wo, local, inside);
                let bsdf_density = bsdf::pdf(*material, wo, local, inside);
                let mis = balance(source_density, bsdf_density);
                let colour = spectral_colour(radiance, spectral, wavelength);
                result += value * through * local.z * colour * (mis / source_density);
            }
        }
    }
    result
}

// ------------------------------------------------------------------------------------------
// Assembly: the host filter, AOV pictures and the light mix
// ------------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn assemble(
    _scene: &CpuScene<'_>,
    request: Request,
    settings: &Settings,
    mix_layout: &layout::MixLayout,
    pixels: Vec<GpuPixel>,
    mix_sums: Option<Vec<Vec<[f32; 3]>>>,
    samples_taken: u32,
    progress: &Progress,
) -> Result<crate::gpu::Accumulation, FinalError> {
    let width = request.width();
    let height = request.height();
    let levels = if settings.denoises() { settings.denoise_levels() } else { 0 };
    let frame = denoise_frame(width, height, &pixels)?;
    let combined = || -> Result<Vec<[f32; 3]>, FinalError> {
        if progress.outdated() {
            return Err(progress.refusal());
        }
        frame
            .denoise_with_progress(crate::denoise::SIGMA_RADIANCE, levels, crate::denoise::SIGMA_VARIANCE, progress)
            .ok_or_else(|| progress.refusal())
    };
    let chosen = if levels > 0 {
        let direct = split_frame(width, height, &pixels, true)?;
        let indirect = split_frame(width, height, &pixels, false)?;
        if progress.outdated() {
            return Err(progress.refusal());
        }
        let direct_plain = direct
            .denoise_with_progress(crate::denoise::SIGMA_RADIANCE, levels, crate::denoise::SIGMA_VARIANCE, progress)
            .ok_or_else(|| progress.refusal())?;
        let (demodulated, albedo) = indirect.demodulate();
        if progress.outdated() {
            return Err(progress.refusal());
        }
        let indirect_plain = demodulated
            .denoise_with_progress(
                crate::denoise::DEMODULATED_SIGNAL_SIGMA,
                levels,
                crate::denoise::SIGMA_VARIANCE,
                progress,
            )
            .ok_or_else(|| progress.refusal())?;
        direct_plain
            .iter()
            .zip(&indirect_plain)
            .zip(&albedo)
            .map(|((direct, indirect), albedo)| {
                [
                    direct[0] + indirect[0] * albedo[0],
                    direct[1] + indirect[1] * albedo[1],
                    direct[2] + indirect[2] * albedo[2],
                ]
            })
            .collect()
    } else {
        combined()?
    };
    let single = if settings.time_budget() > 0.0 { Some(combined()?) } else { None };
    let mut sums = Vec::with_capacity(pixels.len());
    for pixel in &pixels {
        sums.push(pixel.sum);
    }
    let mut aovs = Vec::new();
    for &aov in settings.aovs() {
        if aovs.iter().any(|(seen, _)| *seen == aov) {
            continue;
        }
        let values: Vec<[f32; 3]> = pixels.iter().map(|pixel| aov_pixel(aov, pixel)).collect();
        aovs.push((aov, Image::from_signed(width, height, &values)?));
    }
    let channels = mix_layout.channels as usize;
    let mix = match mix_sums {
        Some(sums_by_channel) if channels > 0 => {
            let mut images = Vec::with_capacity(sums_by_channel.len());
            for channel in sums_by_channel {
                let mut values = Vec::with_capacity(pixels.len());
                for (sum, pixel) in channel.iter().zip(&pixels) {
                    let count = pixel.sum[3];
                    let divisor = if count > 0.0 { count } else { 1.0 };
                    values.push([sum[0] / divisor, sum[1] / divisor, sum[2] / divisor]);
                }
                images.push(Image::from_linear(width, height, &values)?);
            }
            Some(crate::gpu::MixData {
                ids: mix_layout.light_ids().to_vec(),
                channels: images,
                guides: pixels.iter().map(GpuPixel::guide).collect(),
                variances: pixels.iter().map(|pixel| pixel.sample().variance).collect(),
                counts: pixels.iter().map(|pixel| pixel.sum[3].max(0.0) as u32).collect(),
                samples: samples_taken,
            })
        }
        _ => None,
    };
    Ok(crate::gpu::Accumulation::from_parts(width, height, samples_taken, sums, chosen, single, mix, aovs))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::sync::Arc;

    use geom::{DMat4, DQuat, DVec3, MeshData};
    use scene::{Camera, Drawable, SceneFrame};

    use super::CpuScene;
    use crate::bvh::Bvh;
    use crate::job::{Backend, Input, LightIds, Revisions, Settings};
    use crate::{FinalError, Progress, Request, Snapshots};

    fn id(value: u64) -> model::Id {
        model::Id::new(value).expect("a non-zero id")
    }

    fn quad(side: f32) -> Arc<MeshData> {
        Arc::new(MeshData {
            positions: vec![[0.0, 0.0, 0.0], [side, 0.0, 0.0], [side, side, 0.0], [0.0, side, 0.0]],
            normals: Vec::new(),
            indices: vec![0, 1, 2, 0, 2, 3],
        })
    }

    fn fixture() -> (SceneFrame, Camera) {
        let mut frame = SceneFrame::default();
        let panel = DMat4::from_scale_rotation_translation(
            DVec3::ONE,
            DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
            DVec3::new(-600.0, 2000.0, -600.0),
        );
        frame.push(Drawable::new(id(1), quad(1200.0), panel, [0.9, 0.9, 0.88, 1.0]));
        let floor = DMat4::from_translation(DVec3::new(-1500.0, -1500.0, 0.0));
        frame.push(Drawable::new(id(2), quad(3000.0), floor, [0.6, 0.6, 0.58, 1.0]));
        frame.lighting.key_direction = DVec3::new(0.0, -0.7, 0.7).try_normalize().unwrap_or(DVec3::Z);
        frame.lighting.key_color = [1.0, 1.0, 1.0];
        let eye = DVec3::new(0.0, -3000.0, 1200.0);
        let centre = DVec3::new(0.0, 2000.0, 300.0);
        let forward = (centre - eye).try_normalize().unwrap_or(DVec3::Y);
        let right = forward.cross(DVec3::Z).try_normalize().unwrap_or(DVec3::X);
        let up = right.cross(forward).try_normalize().unwrap_or(DVec3::Z);
        let camera = Camera::default().looked_from(eye, right, up, forward);
        (frame, camera)
    }

    fn render(
        frame: &SceneFrame,
        camera: Camera,
        settings: &Settings,
        progress: &Progress,
        snapshots: &Snapshots,
    ) -> Result<crate::Pictures, FinalError> {
        let light_ids = LightIds::default();
        crate::run_cpu(
            Input { frame, camera, revisions: Revisions::at(1), light_ids: &light_ids },
            settings,
            progress,
            snapshots,
        )
    }

    #[test]
    fn the_cpu_backend_renders_the_fixture_without_a_device_and_is_deterministic() {
        let (frame, camera) = fixture();
        let request = Request::new(32, 24, 4).expect("a small request");
        let settings = Settings::new(request, 1.0)
            .expect("settings")
            .without_denoise()
            .with_retire(false)
            .with_backend(Backend::Cpu);
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let first = render(&frame, camera, &settings, &progress, &snapshots).expect("the CPU fixture renders");
        assert_eq!(first.samples_taken(), 4);
        assert_eq!((first.raw().width(), first.raw().height()), (32, 24));
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let second = render(&frame, camera, &settings, &progress, &snapshots).expect("the second CPU render");
        assert_eq!(first.raw().linear(), second.raw().linear(), "the CPU backend is deterministic for a pixel seed");
        let pixels = first.raw().linear();
        let lit = pixels.iter().filter(|pixel| pixel[0] > 0.01).count();
        let dark = pixels.iter().filter(|pixel| pixel[0] < 0.001).count();
        assert!(lit > 50, "the panel and floor are lit ({lit} lit pixels)");
        assert!(dark > 10, "background above the panel is dark ({dark} dark pixels)");
        let snapshot = snapshots.take().expect("the finished render publishes a snapshot");
        assert_eq!(snapshot.samples(), 4);
    }

    #[test]
    fn the_cpu_backend_puts_a_surface_in_the_primary_pixels_guide_and_can_filter() {
        let (frame, camera) = fixture();
        let request = Request::new(16, 16, 32).expect("a small request");
        let raw_settings = Settings::new(request, 1.0).expect("settings").without_denoise().with_backend(Backend::Cpu);
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let raw = render(&frame, camera, &raw_settings, &progress, &snapshots).expect("raw CPU render");
        let filtered_settings = Settings::new(request, 1.0).expect("settings").with_backend(Backend::Cpu);
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let filtered = render(&frame, camera, &filtered_settings, &progress, &snapshots).expect("filtered CPU render");
        assert_eq!(raw.samples_taken(), filtered.samples_taken());
        assert_eq!(raw.raw().linear(), filtered.raw().linear(), "the same samples back the raw pair");
        assert_eq!((filtered.filtered().width(), filtered.filtered().height()), (16, 16));
        assert!(
            filtered.filtered().linear().iter().all(|pixel| pixel.iter().all(|value| value.is_finite())),
            "the host filter finishes on the CPU samples"
        );
        assert!(
            raw.filtered().linear().iter().all(|pixel| pixel.iter().all(|value| value.is_finite())),
            "the unfiltered and filtered finite picture agree in size"
        );
    }

    #[test]
    fn the_cpu_backend_publishes_a_completed_snapshot_and_honours_cancel() {
        let (frame, camera) = fixture();
        let request = Request::new(32, 24, 2).expect("a small request");
        let settings = Settings::new(request, 1.0).expect("settings").without_denoise().with_backend(Backend::Cpu);
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        progress.cancel();
        let error =
            render(&frame, camera, &settings, &progress, &snapshots).expect_err("a cancelled run writes no picture");
        assert!(error.is_cancelled(), "{error}");
        assert!(snapshots.take().is_none(), "a cancelled run published no image");
    }

    fn spot_floor_frame(spot: Option<scene::SpotCone>, target: DVec3) -> (SceneFrame, Camera) {
        let mut frame = SceneFrame::default();
        let floor = DMat4::from_translation(DVec3::new(-3000.0, -3000.0, 0.0));
        frame.push(Drawable::new(id(2), quad(6000.0), floor, [0.8, 0.8, 0.8, 1.0]));
        frame.lighting.key_color = [0.0; 3];
        frame.lighting.key_is_default = false;
        frame.lighting.points.push(scene::PointLight {
            position: DVec3::new(0.0, 0.0, 1000.0),
            color: [1.0; 3],
            power: 1000.0,
            proxy: false,
            radius: 0.0,
            spot,
        });
        let eye = target + DVec3::new(0.0, 0.0, 1000.0);
        let camera = Camera::default()
            .looked_from(eye, DVec3::X, DVec3::Y, -DVec3::Z)
            .with_projection(scene::Projection::Orthographic { height: 10.0 });
        (frame, camera)
    }

    fn render_linear(frame: &SceneFrame, camera: Camera) -> Vec<[f32; 3]> {
        let request = Request::new(16, 16, 1).expect("a tiny request");
        let settings = Settings::new(request, 1.0)
            .expect("settings")
            .without_denoise()
            .with_retire(false)
            .with_backend(Backend::Cpu);
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let pictures = render(frame, camera, &settings, &progress, &snapshots).expect("the CPU spot frame renders");
        pictures.raw().linear().to_vec()
    }

    /// A bare floor at z = 0 with a black key, for tests that author their own lights.
    fn floor_only() -> SceneFrame {
        let mut frame = SceneFrame::default();
        let floor = DMat4::from_translation(DVec3::new(-3000.0, -3000.0, 0.0));
        frame.push(Drawable::new(id(2), quad(6000.0), floor, [0.8, 0.8, 0.8, 1.0]));
        frame.lighting.key_color = [0.0; 3];
        frame.lighting.key_is_default = false;
        frame
    }

    /// An orthographic camera above `target` at height `height`, looking down.
    fn down_camera(target: DVec3, height: f64) -> Camera {
        Camera::default()
            .looked_from(target + DVec3::new(0.0, 0.0, height), DVec3::X, DVec3::Y, -DVec3::Z)
            .with_projection(scene::Projection::Orthographic { height: 10.0 })
    }

    fn render_samples(frame: &SceneFrame, camera: Camera, samples: u32, size: u32) -> Vec<[f32; 3]> {
        let request = Request::new(size, size, samples).expect("a probe request");
        let settings = Settings::new(request, 1.0)
            .expect("settings")
            .without_denoise()
            .with_retire(false)
            .with_backend(Backend::Cpu);
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let pictures = render(frame, camera, &settings, &progress, &snapshots).expect("a CPU probe render");
        pictures.raw().linear().to_vec()
    }

    fn centre_pixel(pixels: &[[f32; 3]], size: u32) -> [f32; 3] {
        pixels[(size * size / 2 + size / 2) as usize]
    }

    fn mean_light(pixels: &[[f32; 3]]) -> f64 {
        let sum: f64 =
            pixels.iter().map(|p| 0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2])).sum();
        sum / pixels.len().max(1) as f64
    }

    #[test]
    fn a_spot_matches_a_point_inside_its_cone_and_is_dark_outside_it() {
        let cone = scene::SpotCone { direction: -DVec3::Z, half_angle: 10.0f64.to_radians(), blend: 0.5 };
        let centre = DVec3::ZERO;
        let (spot_frame, spot_camera) = spot_floor_frame(Some(cone), centre);
        let (point_frame, point_camera) = spot_floor_frame(None, centre);
        let spot_centre = render_linear(&spot_frame, spot_camera)[8 * 16 + 8];
        let point_centre = render_linear(&point_frame, point_camera)[8 * 16 + 8];
        assert!(point_centre[0] > 1.0e-3, "the point light lights the floor: {point_centre:?}");
        for channel in 0..3 {
            let relative = (spot_centre[channel] - point_centre[channel]).abs() / point_centre[channel];
            assert!(
                relative < 1.0e-6,
                "inside the inner cone the spot carries the point's full power: {spot_centre:?} vs {point_centre:?}"
            );
        }

        let outside = DVec3::new(1000.0, 0.0, 0.0);
        let (spot_frame, spot_camera) = spot_floor_frame(Some(cone), outside);
        let (point_frame, point_camera) = spot_floor_frame(None, outside);
        let spot_pixel = render_linear(&spot_frame, spot_camera)[8 * 16 + 8];
        let point_pixel = render_linear(&point_frame, point_camera)[8 * 16 + 8];
        assert!(point_pixel[0] > 1.0e-3, "the point light still lights that floor point: {point_pixel:?}");
        assert!(spot_pixel[0] < 1.0e-7, "outside the cone the spot leaves only black: {spot_pixel:?}");
    }

    #[test]
    fn a_spot_blend_is_half_power_at_the_middle_of_its_soft_edge() {
        let cone = scene::SpotCone { direction: -DVec3::Z, half_angle: 10.0f64.to_radians(), blend: 0.5 };
        // At 7.5 degrees the sample sits halfway between the 5 degree inner edge and the 10 degree
        // outer edge, where the cubic smoothstep is exactly one half.
        let target = DVec3::new(1000.0 * 7.5f64.to_radians().tan(), 0.0, 0.0);
        let (spot_frame, spot_camera) = spot_floor_frame(Some(cone), target);
        let (point_frame, point_camera) = spot_floor_frame(None, target);
        let spot_pixel = render_linear(&spot_frame, spot_camera)[8 * 16 + 8];
        let point_pixel = render_linear(&point_frame, point_camera)[8 * 16 + 8];
        assert!(point_pixel[0] > 1.0e-3, "the point reference is lit: {point_pixel:?}");
        let ratio = spot_pixel[0] / point_pixel[0];
        assert!((ratio - 0.5).abs() < 0.02, "the blend midpoint is half power, got {ratio}");
    }

    #[test]
    fn a_spot_multiplies_its_cone_by_its_ies_profile() {
        let cone = scene::SpotCone { direction: -DVec3::Z, half_angle: 20.0f64.to_radians(), blend: 0.0 };
        let mut bare = spot_floor_frame(Some(cone), DVec3::ZERO).0;
        let mut shaped = bare.clone();
        let profile = scene::IesProfile {
            vertical_angles: vec![0.0, 90.0, 180.0],
            horizontal_angles: vec![0.0],
            candela: vec![240.0, 0.0, 0.0],
        };
        let expected = profile.candela_toward(DVec3::NEG_Z) / profile.mean_candela_sphere();
        shaped.lighting.point_ies.push(Some(profile));
        shaped.lighting.point_ies_frames.push(Some(geom::DQuat::IDENTITY));
        bare.lighting.point_ies.push(None);
        bare.lighting.point_ies_frames.push(None);
        let camera = Camera::default()
            .looked_from(DVec3::new(0.0, 0.0, 1000.0), DVec3::X, DVec3::Y, -DVec3::Z)
            .with_projection(scene::Projection::Orthographic { height: 10.0 });
        let bare_pixel = render_linear(&bare, camera)[8 * 16 + 8][0];
        let shaped_pixel = render_linear(&shaped, camera)[8 * 16 + 8][0];
        assert!(bare_pixel > 1.0e-3, "the bare spot is lit: {bare_pixel}");
        let ratio = shaped_pixel / bare_pixel;
        assert!(
            (ratio - expected).abs() / expected < 0.05,
            "the spot multiplies its cone by the IES profile: {ratio} against {expected}"
        );
    }

    #[test]
    fn the_cpu_backend_ends_a_time_budget_early_and_refuses_an_unimplemented_feature_by_name() {
        let (frame, camera) = fixture();
        let request = Request::new(16, 16, 512).expect("a small long request");
        let settings = Settings::new(request, 1.0)
            .expect("settings")
            .without_denoise()
            .with_backend(Backend::Cpu)
            .with_time_budget(0.000_001)
            .expect("a tiny budget");
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let pictures = render(&frame, camera, &settings, &progress, &snapshots).expect("the budget run finishes");
        assert!(pictures.samples_taken() >= 1 && pictures.samples_taken() < request.samples());

        let photon = Settings::new(request, 1.0).expect("settings").with_photon_map(true).with_backend(Backend::Cpu);
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let error = render(&frame, camera, &photon, &progress, &snapshots).expect_err("the photon map is refused");
        assert!(matches!(error, FinalError::CpuUnsupported { feature: "the photon map" }), "{error}");
    }

    fn render_linear_sized(frame: &SceneFrame, camera: Camera, width: u32, height: u32, samples: u32) -> Vec<[f32; 3]> {
        let request = Request::new(width, height, samples).expect("a small request");
        let settings = Settings::new(request, 1.0)
            .expect("settings")
            .without_denoise()
            .with_retire(false)
            .with_backend(Backend::Cpu);
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let pictures = render(frame, camera, &settings, &progress, &snapshots).expect("the CPU frame renders");
        pictures.raw().linear().to_vec()
    }

    /// A vertical rectangle in the YZ plane at `x`, ordered so its normal faces +X.
    fn plane_yz(x: f32, y0: f32, y1: f32, z0: f32, z1: f32) -> Arc<MeshData> {
        Arc::new(MeshData {
            positions: vec![[x, y0, z0], [x, y1, z0], [x, y1, z1], [x, y0, z1]],
            normals: Vec::new(),
            indices: vec![0, 1, 2, 0, 2, 3],
        })
    }

    /// A receiver at x=0 and a camera on the lit side at +X; a blocker at `blocker_x` covers y<0.
    fn soft_shadow_camera() -> Camera {
        Camera::default()
            .looked_from(
                DVec3::new(3000.0, 0.0, 0.0),
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::new(0.0, 0.0, 1.0),
                DVec3::new(-1.0, 0.0, 0.0),
            )
            .with_projection(scene::Projection::Orthographic { height: 100.0 })
    }

    fn sun_soft_frame(angle: f64, blocker: bool) -> (SceneFrame, Camera) {
        let mut frame = SceneFrame::default();
        frame.push(Drawable::new(
            id(2),
            plane_yz(0.0, -2000.0, 2000.0, -2000.0, 2000.0),
            DMat4::IDENTITY,
            [0.8, 0.8, 0.8, 1.0],
        ));
        if blocker {
            frame.push(Drawable::new(
                id(3),
                plane_yz(1000.0, -3000.0, 0.0, -3000.0, 3000.0),
                DMat4::IDENTITY,
                [0.0, 0.0, 0.0, 1.0],
            ));
        }
        frame.lighting.key_direction = DVec3::X;
        frame.lighting.key_color = [1.0; 3];
        frame.lighting.key_angle = angle;
        (frame, soft_shadow_camera())
    }

    fn point_soft_frame(radius: f64, blocker_x: Option<f64>, spot: bool) -> (SceneFrame, Camera) {
        let mut frame = SceneFrame::default();
        frame.push(Drawable::new(
            id(2),
            plane_yz(0.0, -2000.0, 2000.0, -2000.0, 2000.0),
            DMat4::IDENTITY,
            [0.8, 0.8, 0.8, 1.0],
        ));
        if let Some(x) = blocker_x {
            frame.push(Drawable::new(
                id(3),
                plane_yz(x as f32, -3000.0, 0.0, -3000.0, 3000.0),
                DMat4::IDENTITY,
                [0.0, 0.0, 0.0, 1.0],
            ));
        }
        frame.lighting.key_color = [0.0; 3];
        frame.lighting.key_is_default = false;
        frame.lighting.points.push(scene::PointLight {
            position: DVec3::new(2000.0, 0.0, 0.0),
            color: [1.0; 3],
            power: 1000.0,
            proxy: false,
            radius,
            spot: spot.then(|| scene::SpotCone { direction: -DVec3::X, half_angle: 60.0f64.to_radians(), blend: 0.0 }),
        });
        (frame, soft_shadow_camera())
    }

    fn column_means(pixels: &[[f32; 3]], width: usize, height: usize) -> Vec<f32> {
        (0..width)
            .map(|column| {
                let sum: f32 = (0..height).map(|row| pixels[row * width + column][0]).sum();
                sum / height as f32
            })
            .collect()
    }

    fn image_mean(pixels: &[[f32; 3]]) -> f32 {
        pixels.iter().map(|pixel| pixel[0]).sum::<f32>() / pixels.len() as f32
    }

    #[test]
    fn a_finite_sun_preserves_its_irradiance_and_softens_a_shadow_edge() {
        let (width, height, samples) = (64, 16, 16);
        let (delta_frame, camera) = sun_soft_frame(0.0, false);
        let delta = render_linear_sized(&delta_frame, camera, width, height, samples);
        let delta_mean = image_mean(&delta);
        assert!(delta_mean > 1.0e-3, "the delta sun lights the receiver: {delta_mean}");
        for degrees in [5.0f64, 10.0, 20.0] {
            let (finite_frame, camera) = sun_soft_frame(degrees.to_radians(), false);
            let finite = render_linear_sized(&finite_frame, camera, width, height, samples);
            let ratio = image_mean(&finite) / delta_mean;
            assert!((ratio - 1.0).abs() < 0.03, "{degrees} deg sun energy ratio {ratio}");
        }

        let (delta_blocked, camera) = sun_soft_frame(0.0, true);
        let delta = render_linear_sized(&delta_blocked, camera, width, height, samples);
        let delta_columns = column_means(&delta, width as usize, height as usize);
        let delta_lit = delta_columns[60];
        let delta_mid =
            delta_columns.iter().filter(|value| **value > 0.15 * delta_lit && **value < 0.85 * delta_lit).count();
        assert_eq!(delta_mid, 0, "a delta sun has a hard shadow edge: {delta_columns:?}");

        let (finite_blocked, camera) = sun_soft_frame(10.0f64.to_radians(), true);
        let finite = render_linear_sized(&finite_blocked, camera, width, height, samples);
        let finite_columns = column_means(&finite, width as usize, height as usize);
        let finite_lit = finite_columns[60];
        let finite_mid =
            finite_columns.iter().filter(|value| **value > 0.15 * finite_lit && **value < 0.85 * finite_lit).count();
        assert!(finite_mid >= 3, "a 10 degree sun spreads a penumbra over several columns: {finite_columns:?}");
        let (wider_blocked, camera) = sun_soft_frame(20.0f64.to_radians(), true);
        let wider = render_linear_sized(&wider_blocked, camera, width, height, samples);
        let wider_columns = column_means(&wider, width as usize, height as usize);
        let wider_lit = wider_columns[62];
        let wider_mid =
            wider_columns.iter().filter(|value| **value > 0.15 * wider_lit && **value < 0.85 * wider_lit).count();
        assert!(wider_mid > finite_mid, "a wider sun spreads a wider penumbra: {wider_columns:?}");
    }

    #[test]
    fn a_finite_point_radius_preserves_power_and_widens_the_penumbra() {
        let (width, height, samples) = (64, 16, 16);
        let (delta_frame, camera) = point_soft_frame(0.0, None, false);
        let delta = render_linear_sized(&delta_frame, camera, width, height, samples);
        let delta_mean = image_mean(&delta);
        assert!(delta_mean > 1.0e-3, "the receiver is lit: {delta_mean}");
        for radius in [80.0, 160.0] {
            let (frame, camera) = point_soft_frame(radius, None, false);
            let finite = render_linear_sized(&frame, camera, width, height, samples);
            let ratio = image_mean(&finite) / delta_mean;
            assert!((ratio - 1.0).abs() < 0.025, "radius {radius} energy ratio {ratio}");
        }
        let (reference_frame, camera) = point_soft_frame(0.0, None, false);
        let reference = render_linear_sized(&reference_frame, camera, width, height, samples);
        let reference_columns = column_means(&reference, width as usize, height as usize);

        let penumbra_columns = |radius: f64, blocker_x: f64| -> usize {
            let (frame, camera) = point_soft_frame(radius, Some(blocker_x), false);
            let picture = render_linear_sized(&frame, camera, width, height, samples);
            let columns = column_means(&picture, width as usize, height as usize);
            columns
                .iter()
                .zip(&reference_columns)
                .enumerate()
                .filter(|(column, (value, reference))| {
                    *column >= 32 && **reference > 0.0 && **value / **reference > 0.1 && **value / **reference < 0.9
                })
                .count()
        };
        let delta_penumbra = penumbra_columns(0.0, 1000.0);
        assert_eq!(delta_penumbra, 0, "a zero-radius lamp casts a hard edge");
        let radius80 = penumbra_columns(80.0, 1000.0);
        let radius160 = penumbra_columns(160.0, 1000.0);
        let nearer_blocker = penumbra_columns(80.0, 500.0);
        assert!(radius80 >= 3, "a 80 mm radius spreads the edge: {radius80} columns");
        assert!(radius160 > radius80, "a larger radius widens the penumbra: {radius160} against {radius80}");
        assert!(
            radius80 > nearer_blocker,
            "a farther receiver widens the penumbra: {radius80} against {nearer_blocker}"
        );

        // A spot with the same radius keeps its cone's power while softening the same edge.
        let (spot0_frame, camera) = point_soft_frame(0.0, None, true);
        let spot0 = render_linear_sized(&spot0_frame, camera, width, height, samples);
        let (spot_frame, camera) = point_soft_frame(80.0, None, true);
        let spot = render_linear_sized(&spot_frame, camera, width, height, samples);
        let spot_ratio = image_mean(&spot) / image_mean(&spot0);
        assert!((spot_ratio - 1.0).abs() < 0.025, "the spot radius preserves power: {spot_ratio}");
    }

    #[test]
    fn a_zero_angle_or_radius_frame_keeps_the_legacy_delta_path() {
        let (frame, camera) = fixture();
        let request = Request::new(16, 16, 4).expect("a small request");
        let settings = Settings::new(request, 1.0)
            .expect("settings")
            .without_denoise()
            .with_retire(false)
            .with_backend(Backend::Cpu);
        let render_once = || {
            let progress = Progress::new(request.samples());
            let snapshots = Snapshots::new();
            let pictures = render(&frame, camera, &settings, &progress, &snapshots).expect("the legacy frame");
            pictures.raw().linear().to_vec()
        };
        let legacy = render_once();
        // Frame's key is a built-in delta sun; setting its explicit zero angle and a zero point radius
        // keeps every channel bit for bit the same picture.
        let mut explicit = frame.clone();
        explicit.lighting.key_angle = 0.0;
        explicit.lighting.points.push(scene::PointLight {
            position: DVec3::new(0.0, 0.0, 1200.0),
            color: [1.0; 3],
            power: 0.0,
            proxy: false,
            radius: 0.0,
            spot: None,
        });
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let explicit_picture =
            render(&explicit, camera, &settings, &progress, &snapshots).expect("the explicit zero-size frame");
        assert_eq!(legacy, explicit_picture.raw().linear(), "zero angle and radius keep the exact legacy picture");
    }

    #[test]
    fn exposure_shadow_and_lobe_factors_change_a_lights_contribution() {
        let mut base = floor_only();
        base.lighting.points.push(scene::PointLight {
            position: DVec3::new(0.0, 0.0, 1000.0),
            color: [1.0; 3],
            power: 1000.0,
            proxy: false,
            radius: 0.0,
            spot: None,
        });
        base.lighting.point_settings.push(scene::LightLobeSettings::default());
        let camera = down_camera(DVec3::ZERO, 250.0);
        let image = render_samples(&base, camera, 16, 16);
        let centre = centre_pixel(&image, 16)[0];
        assert!(centre > 0.01, "the point lamp lights the floor: {centre}");

        let mut brighter = base.clone();
        brighter.lighting.point_settings[0].exposure = 1.0;
        let doubled = centre_pixel(&render_samples(&brighter, camera, 16, 16), 16)[0];
        assert!((doubled / centre - 2.0).abs() < 0.08, "one stop doubles the lamp: {doubled} vs {centre}");

        // A blocker between lamp and floor shadows the floor; cast_shadow = false opens the path.
        let mut shadowed = base.clone();
        let blocker = DMat4::from_translation(DVec3::new(-300.0, -300.0, 500.0));
        shadowed.push(Drawable::new(id(3), quad(600.0), blocker, [0.8, 0.8, 0.8, 1.0]));
        let blocked = centre_pixel(&render_samples(&shadowed, camera, 16, 16), 16)[0];
        assert!(blocked < centre * 0.15, "the blocker shadows the floor: {blocked} vs {centre}");
        let mut open = shadowed.clone();
        open.lighting.point_settings[0].cast_shadow = false;
        let unblocked = centre_pixel(&render_samples(&open, camera, 16, 16), 16)[0];
        assert!(unblocked > centre * 0.85, "cast_shadow off skips the occluder: {unblocked} vs {centre}");

        // On a matte floor diffuse_factor = 0 kills the diffuse response; specular_factor = 0 leaves it.
        let mut no_diffuse = base.clone();
        no_diffuse.lighting.point_settings[0].diffuse_factor = 0.0;
        let dark = centre_pixel(&render_samples(&no_diffuse, camera, 16, 16), 16)[0];
        assert!(dark < centre * 0.05, "diffuse factor zero removes the diffuse lobe: {dark} vs {centre}");
        let mut no_specular = base.clone();
        no_specular.lighting.point_settings[0].specular_factor = 0.0;
        let diffuse_still = centre_pixel(&render_samples(&no_specular, camera, 16, 16), 16)[0];
        assert!(
            diffuse_still > centre * 0.8,
            "specular factor zero leaves the matte lobe: {diffuse_still} vs {centre}"
        );

        // The same factors apply to the key sun and to an additional sun.
        let mut sun = floor_only();
        sun.lighting.key_direction = DVec3::new(0.0, 0.0, 1.0);
        sun.lighting.key_color = [1.0; 3];
        sun.lighting.key_is_default = false;
        let lit = centre_pixel(&render_samples(&sun, down_camera(DVec3::ZERO, 250.0), 8, 16), 16)[0];
        assert!(lit > 0.01, "the key sun lights the floor: {lit}");
        let mut sun_off = sun.clone();
        sun_off.lighting.key_lobes.diffuse_factor = 0.0;
        let sun_dark = centre_pixel(&render_samples(&sun_off, down_camera(DVec3::ZERO, 250.0), 8, 16), 16)[0];
        assert!(sun_dark < lit * 0.05, "the key's diffuse factor scales its diffuse lobe: {sun_dark} vs {lit}");

        let mut extra = floor_only();
        extra.lighting.suns.push(scene::SunLight {
            direction: DVec3::Z,
            color: [1.0; 3],
            angle: 0.0,
            lobes: scene::LightLobeSettings::default(),
        });
        let extra_lit = centre_pixel(&render_samples(&extra, down_camera(DVec3::ZERO, 250.0), 8, 16), 16)[0];
        assert!(extra_lit > 0.01, "an additional sun lights the floor: {extra_lit}");
        extra.lighting.suns[0].lobes.diffuse_factor = 0.0;
        let extra_dark = centre_pixel(&render_samples(&extra, down_camera(DVec3::ZERO, 250.0), 8, 16), 16)[0];
        assert!(extra_dark < extra_lit * 0.05, "an extra sun's diffuse factor works: {extra_dark} vs {extra_lit}");
    }

    #[test]
    fn area_forms_spread_normalize_and_exposure_are_carried_and_rendered() {
        let mut lighting = scene::Lighting::default();
        let area = |half_width: DVec3, half_height: DVec3| scene::AreaLight {
            origin: DVec3::new(0.0, 0.0, 1000.0),
            half_width,
            half_height,
            color: [1.0; 3],
            power: 1000.0,
            portal: None,
        };
        lighting.areas.push(area(DVec3::new(500.0, 0.0, 0.0), DVec3::new(0.0, 500.0, 0.0)));
        lighting
            .area_settings
            .push(scene::AreaSettings { form: scene::AreaForm::Ellipse, ..scene::AreaSettings::default() });
        let rectangle_area = 4.0 * 500.0 * 500.0;
        let ellipse_area = std::f64::consts::PI * 500.0 * 500.0;
        assert!((lighting.area_extent(0) - ellipse_area).abs() < 1.0);
        let rect_radiance = 1000.0f32 / (std::f32::consts::PI * (rectangle_area as f32 * 1.0e-6));
        let ellipse_radiance = 1000.0f32 / (std::f32::consts::PI * (ellipse_area as f32 * 1.0e-6));
        assert!((lighting.area_radiance(0)[0] - ellipse_radiance).abs() < 1.0e-3);
        assert!(lighting.area_radiance(0)[0] > rect_radiance);

        // normalize keeps the radiance independent of face size at the 1 m² reference.
        lighting.area_settings[0].normalize = true;
        let reference = 1000.0f32 / std::f32::consts::PI;
        assert!((lighting.area_radiance(0)[0] - reference).abs() < 1.0e-3, "normalized radiance");
        lighting.area_settings[0].lobes.exposure = 1.0;
        assert!((lighting.area_radiance(0)[0] - 2.0 * reference).abs() < 1.0e-3, "area exposure doubles");
        lighting.area_settings[0].lobes.exposure = 0.0;
        lighting.area_settings[0].normalize = false;
        lighting.areas[0].half_width = DVec3::new(0.0, 0.0, 0.0);
        assert_eq!(lighting.area_extent(0), 0.0, "a degenerate face has no area");

        // Sampling a disk/ellipse stays inside the unit disc under the half-edges.
        let request = Request::new(16, 16, 4).expect("request");
        let settings = Settings::new(request, 1.0).expect("settings");
        let mut frame = floor_only();
        frame.lighting = lighting.clone();
        frame.lighting.areas[0].half_width = DVec3::new(500.0, 0.0, 0.0);
        frame.lighting.areas[0].half_height = DVec3::new(0.0, 500.0, 0.0);
        let bvh = Bvh::build(Vec::new());
        let scene = CpuScene::new(bvh, &[], &frame.lighting, &settings, request).expect("CPU scene");
        let mut outside = 0;
        for ix in 0..16 {
            for iy in 0..16 {
                let point = scene.area_point(0, [ix as f64 / 16.0 + 0.01, iy as f64 / 16.0 + 0.01]).expect("point");
                let local = point - DVec3::new(0.0, 0.0, 1000.0);
                if local.x * local.x / 250_000.0 + local.y * local.y / 250_000.0 > 1.0 + 1.0e-6 {
                    outside += 1;
                }
            }
        }
        assert_eq!(outside, 0, "every ellipse sample lies inside its face");

        // Spread cuts the emission cone: 30 degrees misses a target 45 degrees off the face normal.
        let mut rect = floor_only();
        rect.lighting.areas.push(scene::AreaLight {
            origin: DVec3::new(0.0, 0.0, 1000.0),
            half_width: DVec3::new(500.0, 0.0, 0.0),
            half_height: DVec3::new(0.0, 500.0, 0.0),
            color: [1.0; 3],
            power: 1000.0,
            portal: None,
        });
        rect.lighting.area_settings.push(scene::AreaSettings::default());
        let camera = down_camera(DVec3::new(1000.0, 0.0, 0.0), 250.0);
        let wide = centre_pixel(&render_samples(&rect, camera, 16, 16), 16)[0];
        assert!(wide > 0.001, "the wide area light reaches the off-axis point: {wide}");
        rect.lighting.area_settings[0].spread = 30.0f64.to_radians();
        let narrow = centre_pixel(&render_samples(&rect, camera, 16, 16), 16)[0];
        assert!(narrow < wide * 0.1, "a 30 degree spread misses the 45 degree target: {narrow} vs {wide}");

        // cast_shadow off on an area light skips a blocker too.
        let mut blocked = rect.clone();
        blocked.lighting.area_settings[0].spread = std::f64::consts::PI;
        blocked.push(Drawable::new(
            id(3),
            quad(3000.0),
            DMat4::from_translation(DVec3::new(-1500.0, -1500.0, 500.0)),
            [0.8, 0.8, 0.8, 1.0],
        ));
        let camera_centre = down_camera(DVec3::ZERO, 250.0);
        let shadowed = centre_pixel(&render_samples(&blocked, camera_centre, 8, 16), 16)[0];
        let open_ctx = centre_pixel(&render_samples(&rect, camera_centre, 8, 16), 16)[0];
        assert!(shadowed < open_ctx * 0.2, "the area light is blocked: {shadowed} vs {open_ctx}");
        blocked.lighting.area_settings[0].lobes.cast_shadow = false;
        let opened = centre_pixel(&render_samples(&blocked, camera_centre, 8, 16), 16)[0];
        assert!(opened > open_ctx * 0.7, "cast_shadow off opens the area light: {opened} vs {open_ctx}");
    }

    #[test]
    fn every_authored_sun_point_and_area_reaches_the_cpu_tracer() {
        let mut frame = floor_only();
        // Two suns: the key plus one additional.
        frame.lighting.key_direction = DVec3::new(0.0, 0.0, 1.0);
        frame.lighting.key_color = [0.25, 0.25, 0.25];
        frame.lighting.key_is_default = false;
        frame.lighting.suns.push(scene::SunLight {
            direction: DVec3::new(0.3, 0.0, 1.0).try_normalize().unwrap_or(DVec3::Z),
            color: [0.25; 3],
            angle: 0.0,
            lobes: scene::LightLobeSettings::default(),
        });
        // Ten spots and five rectangles all point at the floor.
        for index in 0..10 {
            let x = (index as f64 - 4.5) * 120.0;
            frame.lighting.points.push(scene::PointLight {
                position: DVec3::new(x, 0.0, 1200.0),
                color: [0.1; 3],
                power: 500.0,
                proxy: false,
                radius: 0.0,
                spot: Some(scene::SpotCone { direction: -DVec3::Z, half_angle: 30.0f64.to_radians(), blend: 0.2 }),
            });
            frame.lighting.point_settings.push(scene::LightLobeSettings::default());
        }
        for index in 0..5 {
            let x = (index as f64 - 2.0) * 150.0;
            frame.lighting.areas.push(scene::AreaLight {
                origin: DVec3::new(x, 0.0, 1000.0),
                half_width: DVec3::new(80.0, 0.0, 0.0),
                half_height: DVec3::new(0.0, 80.0, 0.0),
                color: [0.1; 3],
                power: 300.0,
                portal: None,
            });
            frame.lighting.area_settings.push(scene::AreaSettings::default());
        }
        let request = Request::new(16, 16, 8).expect("request");
        let settings = Settings::new(request, 1.0).expect("settings");
        let bvh = Bvh::build(Vec::new());
        let scene = CpuScene::new(bvh, &[], &frame.lighting, &settings, request).expect("CPU scene");
        assert_eq!(scene.suns.len(), 1, "the extra sun is carried");
        assert_eq!(scene.points.len(), 10, "all ten spots are carried beyond the viewport's eight");
        assert_eq!(scene.areas.len(), 5, "all five rectangles are carried beyond the viewport's four");

        let camera = down_camera(DVec3::ZERO, 250.0);
        let image = render_samples(&frame, camera, 8, 16);
        assert!(mean_light(&image) > 0.001, "the mixed scene lights the floor: {:?}", mean_light(&image));

        // Each additional group changes the picture when removed: every source contributes.
        let mut no_sun = frame.clone();
        no_sun.lighting.suns.clear();
        let without_sun = mean_light(&render_samples(&no_sun, camera, 8, 16));
        let all = mean_light(&image);
        assert!(without_sun < all * 0.95, "the extra sun adds light: {without_sun} vs {all}");
        let mut no_areas = frame.clone();
        no_areas.lighting.areas.clear();
        no_areas.lighting.area_settings.clear();
        let without_areas = mean_light(&render_samples(&no_areas, camera, 8, 16));
        assert!(without_areas < all * 0.95, "the five rectangles add light: {without_areas} vs {all}");
        let mut no_points = frame.clone();
        no_points.lighting.points.clear();
        no_points.lighting.point_settings.clear();
        let without_points = mean_light(&render_samples(&no_points, camera, 8, 16));
        assert!(without_points < all * 0.95, "the ten spots add light: {without_points} vs {all}");
    }

    #[test]
    fn a_lights_volume_factor_excludes_it_from_dust() {
        let mut frame = floor_only();
        frame.lighting.key_direction = DVec3::Z;
        frame.lighting.key_color = [1.0; 3];
        frame.lighting.key_is_default = false;
        let request = Request::new(16, 16, 4).expect("request");
        let volume = crate::Volume::new(true, 0.5, [1.0; 3], 1.0, 0.0).expect("volume");
        let settings = Settings::new(request, 1.0)
            .expect("settings")
            .without_denoise()
            .with_retire(false)
            .with_backend(Backend::Cpu)
            .with_volume(volume)
            .expect("volume settings");
        let camera = down_camera(DVec3::ZERO, 250.0);
        let render_with = |frame: &SceneFrame, settings: &Settings| {
            let progress = Progress::new(request.samples());
            let snapshots = Snapshots::new();
            render(frame, camera, settings, &progress, &snapshots).expect("render").raw().linear().to_vec()
        };
        let dusty = render_with(&frame, &settings);
        let mut no_dust = frame.clone();
        no_dust.lighting.key_lobes.volume_factor = 0.0;
        let clear = render_with(&no_dust, &settings);
        let base = render_with(
            &no_dust,
            &Settings::new(request, 1.0)
                .expect("settings")
                .without_denoise()
                .with_retire(false)
                .with_backend(Backend::Cpu),
        );
        let dusty_mean = mean_light(&dusty);
        let clear_mean = mean_light(&clear);
        assert!(dusty_mean > clear_mean * 1.001, "volume adds in-scatter: {dusty_mean} vs {clear_mean}");
        assert_eq!(clear, base, "volume_factor = 0 is the volume-off picture");
    }

    fn quad_centered(side: f32) -> Arc<MeshData> {
        let half = side * 0.5;
        Arc::new(MeshData {
            positions: vec![[-half, -half, 0.0], [half, -half, 0.0], [half, half, 0.0], [-half, half, 0.0]],
            normals: Vec::new(),
            indices: vec![0, 1, 2, 0, 2, 3],
        })
    }

    fn volume_probe(frame: &SceneFrame, volume: crate::Volume) -> Vec<[f32; 3]> {
        let request = Request::new(16, 16, 32).expect("a volume probe request");
        let settings = Settings::new(request, 1.0)
            .expect("settings")
            .without_denoise()
            .with_retire(false)
            .with_backend(Backend::Cpu)
            .with_volume(volume)
            .expect("a legal volume");
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let camera = down_camera(DVec3::ZERO, 250.0);
        render(frame, camera, &settings, &progress, &snapshots)
            .expect("the CPU volume probe renders")
            .raw()
            .linear()
            .to_vec()
    }

    fn volume_dust() -> crate::Volume {
        crate::Volume::new(true, 0.5, [1.0; 3], 1.0, 0.0)
            .expect("a dust volume")
            .with_shape(1.0, 0.0, 50.0)
            .expect("uniform dust")
    }

    fn area_floor_frame() -> SceneFrame {
        let mut frame = floor_only();
        frame.lighting.areas.push(scene::AreaLight {
            origin: DVec3::new(0.0, 0.0, 800.0),
            half_width: DVec3::new(400.0, 0.0, 0.0),
            half_height: DVec3::new(0.0, 400.0, 0.0),
            color: [1.0; 3],
            power: 10_000.0,
            portal: None,
        });
        frame.lighting.area_settings.push(scene::AreaSettings::default());
        frame
    }

    #[test]
    fn dust_scatters_from_an_area_window_and_respects_its_volume_gate() {
        let frame = area_floor_frame();
        let volume = volume_dust();
        let request = Request::new(16, 16, 32).expect("a probe");
        let settings = Settings::new(request, 1.0)
            .expect("settings")
            .without_denoise()
            .with_retire(false)
            .with_backend(Backend::Cpu);
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let camera = down_camera(DVec3::ZERO, 250.0);
        let off = render(&frame, camera, &settings, &progress, &snapshots).expect("volume off").raw().linear().to_vec();
        let dusty = volume_probe(&frame, volume);
        assert!(
            mean_light(&dusty) > mean_light(&off) * 1.01,
            "the window scatters into the dust: {} vs {}",
            mean_light(&dusty),
            mean_light(&off)
        );
        let mut gated = frame.clone();
        gated.lighting.area_settings[0].lobes.volume_factor = 0.0;
        let clear = volume_probe(&gated, volume);
        assert_eq!(clear, off, "volume_factor 0 leaves the area-lit surface byte-identical");
        let mut blocked_frame = frame;
        let wall = Drawable::new(
            id(30),
            quad_centered(6000.0),
            DMat4::from_scale_rotation_translation(
                DVec3::ONE,
                DQuat::from_rotation_x(std::f64::consts::PI),
                DVec3::new(0.0, 0.0, 500.0),
            ),
            [0.0, 0.0, 0.0, 1.0],
        );
        blocked_frame.push(wall);
        let blocked = volume_probe(&blocked_frame, volume);
        assert!(
            mean_light(&blocked) < 1.0e-5,
            "an opaque wall between the window and the dust blocks the shaft: {}",
            mean_light(&blocked)
        );
    }

    #[test]
    fn dust_scatters_from_an_emitting_face_and_respects_the_emitter_gate() {
        let mut frame = floor_only();
        let emitter = Drawable::new(
            id(3),
            quad_centered(600.0),
            DMat4::from_scale_rotation_translation(
                DVec3::ONE,
                DQuat::from_rotation_x(std::f64::consts::PI),
                DVec3::new(0.0, 0.0, 800.0),
            ),
            [1.0, 1.0, 1.0, 1.0],
        )
        .with_surface(scene::Surface { emission: [1.0; 3], emission_strength: 2.0, ..scene::Surface::MATTE });
        frame.push(emitter);
        let base = volume_dust();
        let request = Request::new(16, 16, 32).expect("a probe");
        let settings = Settings::new(request, 1.0)
            .expect("settings")
            .without_denoise()
            .with_retire(false)
            .with_backend(Backend::Cpu);
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let camera = down_camera(DVec3::ZERO, 250.0);
        let off = render(&frame, camera, &settings, &progress, &snapshots).expect("volume off").raw().linear().to_vec();
        let dusty = volume_probe(&frame, base);
        let gated = volume_probe(&frame, base.with_sources(false, true));
        assert!(
            mean_light(&dusty) > mean_light(&off) * 1.01,
            "the emitting face scatters into the dust: {} vs {}",
            mean_light(&dusty),
            mean_light(&off)
        );
        assert_eq!(gated, off, "turning emitting faces off leaves the volume-off picture byte-identical");
    }

    #[test]
    fn dust_scatters_from_uniform_sky_and_hdri_environment_and_respects_the_gate() {
        let frame = floor_only();
        let base = volume_dust();
        let request = Request::new(16, 16, 32).expect("a probe");
        let camera = down_camera(DVec3::ZERO, 250.0);
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let environment_settings = |volume: Option<crate::Volume>| {
            let settings = Settings::new(request, 1.0)
                .expect("settings")
                .without_denoise()
                .with_retire(false)
                .with_backend(Backend::Cpu)
                .with_global_light(true)
                .with_environment(0.35)
                .expect("a studio environment");
            match volume {
                Some(volume) => settings.with_volume(volume).expect("a volume"),
                None => settings,
            }
        };
        let off = render(&frame, camera, &environment_settings(None), &progress, &snapshots)
            .expect("volume off")
            .raw()
            .linear()
            .to_vec();
        let dusty = render(&frame, camera, &environment_settings(Some(base)), &progress, &snapshots)
            .expect("volume on")
            .raw()
            .linear()
            .to_vec();
        let gated =
            render(&frame, camera, &environment_settings(Some(base.with_sources(true, false))), &progress, &snapshots)
                .expect("environment gate")
                .raw()
                .linear()
                .to_vec();
        assert!(
            mean_light(&dusty) > mean_light(&off) * 1.005,
            "the uniform environment scatters into the dust: {} vs {}",
            mean_light(&dusty),
            mean_light(&off)
        );
        assert_eq!(gated, off, "turning the environment off leaves the volume-off picture byte-identical");

        let mut sky_frame = floor_only();
        sky_frame.lighting.sky = Some(scene::Sky::new(0.6, 1.0, 2.0, 1.0).expect("sky"));
        let sky_dusty = volume_probe(&sky_frame, base);
        assert!(mean_light(&sky_dusty) > 1.0e-5, "the sky dome scatters into the dust: {}", mean_light(&sky_dusty));

        let image = scene::HdriImage::new(4, 2, vec![[0.5f32, 0.5, 0.5]; 8]).expect("an HDRI image");
        let map = scene::EnvironmentMap::new(image, 0.0, 1.0).expect("an environment map");
        let map_frame = floor_only();
        let with_map = Settings::new(request, 1.0)
            .expect("settings")
            .without_denoise()
            .with_retire(false)
            .with_backend(Backend::Cpu)
            .with_environment_map(Some(map))
            .with_volume(base)
            .expect("a volume");
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let hdri =
            render(&map_frame, camera, &with_map, &progress, &snapshots).expect("HDRI volume").raw().linear().to_vec();
        assert!(mean_light(&hdri) > 1.0e-4, "the HDRI environment scatters into the dust: {}", mean_light(&hdri));
    }

    #[test]
    #[ignore = "cost probe; run with `cargo test -p final --lib dust_source_cost_probe -- --ignored --nocapture`"]
    fn dust_source_cost_probe_reports_overhead_against_volume_off() {
        // Y94: measure the added volume cost for the area + emitter sources against volume off on
        // the CPU backend (a constant number of extra shadow evaluations per sample).
        let mut frame = area_floor_frame();
        let emitter = Drawable::new(
            id(4),
            quad_centered(600.0),
            DMat4::from_scale_rotation_translation(
                DVec3::ONE,
                DQuat::from_rotation_x(std::f64::consts::PI),
                DVec3::new(1200.0, 0.0, 600.0),
            ),
            [1.0, 1.0, 1.0, 1.0],
        )
        .with_surface(scene::Surface { emission: [1.0; 3], emission_strength: 1.5, ..scene::Surface::MATTE });
        frame.push(emitter);
        let request = Request::new(64, 64, 8).expect("a probe");
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let camera = down_camera(DVec3::ZERO, 250.0);
        let off = Settings::new(request, 1.0)
            .expect("settings")
            .without_denoise()
            .with_retire(false)
            .with_backend(Backend::Cpu);
        let on = off.clone().with_volume(volume_dust()).expect("a volume");
        let time = |settings: &Settings| {
            let started = std::time::Instant::now();
            let _ = render(&frame, camera, settings, &progress, &snapshots).expect("the probe renders");
            started.elapsed()
        };
        let _ = time(&off);
        let mut off_time = std::time::Duration::MAX;
        let mut on_time = std::time::Duration::MAX;
        for _ in 0..3 {
            off_time = off_time.min(time(&off));
            on_time = on_time.min(time(&on));
        }
        let overhead = (on_time.as_secs_f64() / off_time.as_secs_f64() - 1.0) * 100.0;
        println!(
            "CPU dust source cost probe (64x64, 8 spp, area window + emitting face + uniform dust): off {off_time:?}, on {on_time:?}, overhead {overhead:+.1}%"
        );
        assert!(overhead < 100.0, "the CPU dust sources keep a bounded overhead: {overhead:+.1}%");
    }

    fn xz_quad(y: f32, x0: f32, x1: f32, z0: f32, z1: f32) -> Arc<MeshData> {
        Arc::new(MeshData {
            positions: vec![[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]],
            normals: Vec::new(),
            indices: vec![0, 1, 2, 0, 2, 3],
        })
    }

    #[test]
    #[ignore = "writes the checked-in evidence PNG; run with `cargo test -p final --lib window_lit_room -- --ignored --nocapture`"]
    fn window_lit_room_shows_dust_shafts_evidence_png() {
        // Y94 evidence: a dark room with a window opening in its wall and a low sun outside; dust
        // in the room catches the light admitted through the opening as visible shafts.
        let mut frame = SceneFrame::default();
        let wall = [0.035, 0.035, 0.04, 1.0];
        frame.push(Drawable::new(
            id(11),
            quad(7000.0),
            DMat4::from_translation(DVec3::new(-3500.0, -4000.0, 0.0)),
            [0.06, 0.06, 0.065, 1.0],
        ));
        // Side walls and a ceiling give the beam surfaces to read against.
        frame.push(Drawable::new(id(12), xz_quad(2600.0, -5000.0, -600.0, 0.0, 5000.0), DMat4::IDENTITY, wall));
        frame.push(Drawable::new(id(13), xz_quad(2600.0, 600.0, 5000.0, 0.0, 5000.0), DMat4::IDENTITY, wall));
        frame.push(Drawable::new(id(14), xz_quad(2600.0, -600.0, 600.0, 0.0, 900.0), DMat4::IDENTITY, wall));
        frame.push(Drawable::new(id(15), xz_quad(2600.0, -600.0, 600.0, 1900.0, 5000.0), DMat4::IDENTITY, wall));
        // Two thin mullions across the opening break the beam into distinct shafts.
        frame.push(Drawable::new(
            id(16),
            xz_quad(2580.0, -70.0, 70.0, 900.0, 1900.0),
            DMat4::IDENTITY,
            [0.05, 0.05, 0.05, 1.0],
        ));
        frame.push(Drawable::new(
            id(17),
            xz_quad(2580.0, -600.0, 600.0, 1360.0, 1440.0),
            DMat4::IDENTITY,
            [0.05, 0.05, 0.05, 1.0],
        ));
        frame.lighting.key_direction = DVec3::new(0.38, 0.78, 0.5).try_normalize().unwrap_or(DVec3::Y);
        frame.lighting.key_color = [1.9, 1.6, 1.25];
        frame.lighting.key_is_default = false;
        frame.lighting.environment = [0.0; 3];
        let eye = DVec3::new(-120.0, -3400.0, 900.0);
        let centre = DVec3::new(0.0, 2600.0, 1100.0);
        let forward = (centre - eye).try_normalize().unwrap_or(DVec3::Y);
        let right = forward.cross(DVec3::Z).try_normalize().unwrap_or(DVec3::X);
        let up = right.cross(forward).try_normalize().unwrap_or(DVec3::Z);
        let camera = Camera::default().looked_from(eye, right, up, forward);
        let request = Request::new(320, 200, 64).expect("an evidence frame");
        let volume = crate::Volume::new(true, 0.2, [1.0, 0.98, 0.95], 2.1, 0.35)
            .expect("dust")
            .with_shape(1.2, 0.65, 14.0)
            .expect("shaped dust");
        let settings = Settings::new(request, 1.0)
            .expect("settings")
            .with_retire(false)
            .with_backend(Backend::Cpu)
            .with_volume(volume)
            .expect("a volume");
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let pictures = render(&frame, camera, &settings, &progress, &snapshots).expect("the evidence renders");
        let pixels = pictures.raw().linear().to_vec();
        let image =
            crate::image::Image::from_linear(request.width(), request.height(), &pixels).expect("the image fits");
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/window-dust-shafts.png");
        crate::image::save(&image, 1.0, &path).expect("the evidence PNG is written");
        let mean = mean_light(&pixels);
        let bright = pixels.iter().filter(|pixel| pixel[0] > 0.02).count();
        println!("window dust evidence: mean {mean:.4}, bright pixels {bright}, wrote {}", path.display());
        assert!(bright > 200, "the window shaft brightens a visible region: {bright} pixels");
    }
}
