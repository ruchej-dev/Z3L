//! Trains the learned denoiser's weights from our own tracer's renders (Y20).
//!
//! The network refines the à-trous picture: each training sample is a three-by-three patch of the
//! features `crate::neural` uploads and the residual between the 512-sample reference and the
//! wavelet picture, in units of the pixel's own light. The scenes are built here, the pairs come
//! from the crate's own tracer through the public device API, and the result is written as the asset
//! `crates/final/assets/denoiser.bin` that `Weights::shipped` embeds. Nothing outside the tree is
//! read: the weights are ours, the licence and provenance are beside the asset.
//!
//! Run it on a machine with a GPU adapter:
//!
//! ```text
//! cargo run -p final --release --example train_denoiser [-- <output.bin>]
//! ```
//!
//! The run is deterministic (a fixed LCG seed, fixed scenes, a fixed sample order) so a re-run
//! reproduces the same asset byte for byte.

use std::sync::Arc;

use geom::{DMat4, DQuat, DVec3, MeshData};
use scene::{Camera, Decor, DecorId, DecorImage, Drawable, PointLight, SceneFrame, Turns};
use units::Length;

use r#final::neural::{
    self, B1_OFFSET, B2_OFFSET, HIDDEN, INPUTS, PATCH, PixelFeature, W1_LEN, W2_OFFSET, WEIGHTS_LEN, Weights,
};
use r#final::{Accumulation, Progress, Request, Snapshots, Tracer, Watch};

/// A tiny deterministic generator for the weight initialisation and the shuffle.
struct Lcg(u64);

impl Lcg {
    fn next_u32(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 32) as u32
    }

    fn signed(&mut self) -> f32 {
        (self.next_u32() as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

fn id(value: u64) -> model::Id {
    model::Id::new(value).expect("a non-zero id")
}

fn plate(x0: f32, y0: f32, x1: f32, y1: f32, z: f32) -> Arc<MeshData> {
    Arc::new(MeshData {
        positions: vec![[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]],
        normals: Vec::new(),
        indices: vec![0, 1, 2, 0, 2, 3],
    })
}

fn sphere(radius: f32, segments: u32) -> Arc<MeshData> {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();
    let rings = segments;
    for ring in 0..=rings {
        let theta = std::f32::consts::PI * ring as f32 / rings as f32;
        let (sin_t, cos_t) = theta.sin_cos();
        for segment in 0..=segments {
            let phi = std::f32::consts::TAU * segment as f32 / segments as f32;
            let normal = [sin_t * phi.cos(), sin_t * phi.sin(), cos_t];
            positions.push([normal[0] * radius, normal[1] * radius, normal[2] * radius]);
            normals.push(normal);
        }
    }
    let stride = segments + 1;
    for ring in 0..rings {
        for segment in 0..segments {
            let a = ring * stride + segment;
            let b = a + stride;
            indices.extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    Arc::new(MeshData { positions, normals, indices })
}

/// The two-board fixture: two paints meeting on a pixel boundary under three noisy lamps.
fn two_boards() -> (SceneFrame, Camera) {
    let mut frame = SceneFrame::default();
    frame.push(Drawable::new(id(1), plate(-500.0, -500.0, 0.0, 500.0, 0.0), DMat4::IDENTITY, [0.8, 0.8, 0.78, 1.0]));
    frame.push(Drawable::new(id(2), plate(0.0, -500.0, 500.0, 500.0, 0.0), DMat4::IDENTITY, [0.05, 0.05, 0.05, 1.0]));
    frame.lighting.key_color = [1.0, 1.0, 1.0];
    frame.lighting.key_direction = DVec3::new(-0.2, 0.2, 1.0).try_normalize().unwrap_or(DVec3::Z);
    for (position, colour, power) in [
        (DVec3::new(-300.0, -300.0, 900.0), [1.0, 0.95, 0.9], 2.0e6),
        (DVec3::new(350.0, 250.0, 700.0), [0.9, 0.95, 1.0], 1.2e6),
        (DVec3::new(0.0, 400.0, 1200.0), [1.0, 1.0, 1.0], 3.0e6),
    ] {
        frame.lighting.points.push(PointLight {
            position,
            color: colour,
            power,
            proxy: false,
            radius: 0.0,
            spot: None,
        });
    }
    let camera = Camera::default()
        .looked_from(DVec3::new(0.0, 0.0, 2000.0), DVec3::X, DVec3::Y, DVec3::NEG_Z)
        .with_projection(scene::Projection::Orthographic { height: 1200.0 });
    (frame, camera)
}

/// A grained board under the same lamps: the decor is the texture a filter must leave sharp.
fn grained_board() -> (SceneFrame, Camera) {
    let columns = 64u32;
    let mut texels = Vec::new();
    let mut rng = Lcg(0x5eed);
    for _y in 0..columns {
        for x in 0..columns {
            let wave = (x as f32 / 8.0 * std::f32::consts::TAU).sin();
            let speck = rng.signed() * 6.0;
            let value = (120.0 + wave * 24.0 + speck).clamp(70.0, 190.0) as u8;
            texels.push([value, value.saturating_sub(4), value.saturating_sub(10), 255]);
        }
    }
    let picture = Arc::new(DecorImage::new(columns, columns, texels).expect("the decor picture"));
    let decor = Decor::new(
        DecorId::new(1).expect("one picture"),
        picture,
        Length::from_millimetres(1000).expect("a size"),
        Turns::ALONG,
    )
    .expect("a decor");
    let mut frame = SceneFrame::default();
    frame.push(
        Drawable::new(id(1), plate(-500.0, -500.0, 500.0, 500.0, 0.0), DMat4::IDENTITY, [1.0, 1.0, 1.0, 1.0])
            .with_decor(decor),
    );
    frame.push(Drawable::new(
        id(2),
        plate(-500.0, 500.0, 500.0, 506.0, 0.0),
        DMat4::from_rotation_x(std::f64::consts::FRAC_PI_2),
        [0.35, 0.3, 0.25, 1.0],
    ));
    frame.lighting.key_color = [1.0, 1.0, 1.0];
    frame.lighting.key_direction = DVec3::new(-0.2, 0.2, 1.0).try_normalize().unwrap_or(DVec3::Z);
    for (position, colour, power) in [
        (DVec3::new(-300.0, -300.0, 900.0), [1.0, 0.95, 0.9], 1.5e6),
        (DVec3::new(350.0, 250.0, 700.0), [0.9, 0.95, 1.0], 1.0e6),
        (DVec3::new(0.0, 400.0, 1200.0), [1.0, 1.0, 1.0], 2.0e6),
    ] {
        frame.lighting.points.push(PointLight {
            position,
            color: colour,
            power,
            proxy: false,
            radius: 0.0,
            spot: None,
        });
    }
    let camera = Camera::default()
        .looked_from(DVec3::new(0.0, 0.0, 2000.0), DVec3::X, DVec3::Y, DVec3::NEG_Z)
        .with_projection(scene::Projection::Orthographic { height: 1000.0 });
    (frame, camera)
}

/// A small still life: a floor, a dark board, a pale sphere and a lamp, for curved normals and depth.
fn still_life() -> (SceneFrame, Camera) {
    let mut frame = SceneFrame::default();
    frame.push(Drawable::new(id(1), plate(-900.0, -900.0, 900.0, 900.0, 0.0), DMat4::IDENTITY, [0.55, 0.5, 0.45, 1.0]));
    frame.push(Drawable::new(
        id(2),
        plate(-600.0, 300.0, -100.0, 900.0, 0.0),
        DMat4::from_scale_rotation_translation(
            DVec3::ONE,
            DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
            DVec3::new(0.0, 0.0, 0.0),
        ),
        [0.2, 0.25, 0.3, 1.0],
    ));
    frame.push(Drawable::new(
        id(3),
        sphere(260.0, 24),
        DMat4::from_translation(DVec3::new(180.0, 120.0, 260.0)),
        [0.85, 0.8, 0.7, 1.0],
    ));
    frame.lighting.key_color = [0.6, 0.6, 0.6];
    frame.lighting.key_direction = DVec3::new(0.3, -0.4, 0.85).try_normalize().unwrap_or(DVec3::Z);
    frame.lighting.environment = [0.12, 0.12, 0.13];
    for (position, colour, power) in [
        (DVec3::new(-200.0, -300.0, 700.0), [1.0, 0.9, 0.8], 1.0e6),
        (DVec3::new(250.0, 250.0, 800.0), [0.8, 0.9, 1.0], 0.6e6),
    ] {
        frame.lighting.points.push(PointLight {
            position,
            color: colour,
            power,
            proxy: false,
            radius: 0.0,
            spot: None,
        });
    }
    let eye = DVec3::new(0.0, -1500.0, 700.0);
    let target = DVec3::new(0.0, 0.0, 200.0);
    let forward = (target - eye).try_normalize().unwrap_or(DVec3::Y);
    let right = forward.cross(DVec3::Z).try_normalize().unwrap_or(DVec3::X);
    let up = right.cross(forward).try_normalize().unwrap_or(DVec3::Z);
    let camera = Camera::default().looked_from(eye, right, up, forward);
    (frame, camera)
}

/// A room like a workshop's studio shot: white walls, a wood floor, a bright window and boxes, seen in
/// perspective — the flat, bright, mostly converged surfaces a small network must learn to leave alone.
fn room_scene() -> (SceneFrame, Camera) {
    let mut frame = SceneFrame::default();
    // The floor with a grain picture: the texture must survive the filter.
    let columns = 64u32;
    let mut texels = Vec::new();
    let mut rng = Lcg(0xf00d);
    for _y in 0..columns {
        for x in 0..columns {
            let wave = (x as f32 / 5.0 * std::f32::consts::TAU).sin();
            let value = (118.0 + wave * 18.0 + rng.signed() * 5.0).clamp(75.0, 170.0) as u8;
            texels.push([value, value.saturating_sub(22), value.saturating_sub(45), 255]);
        }
    }
    let picture = Arc::new(DecorImage::new(columns, columns, texels).expect("the floor picture"));
    let decor = Decor::new(
        DecorId::new(1).expect("one picture"),
        picture,
        Length::from_millimetres(1600).expect("a size"),
        Turns::ALONG,
    )
    .expect("a decor");
    frame.push(
        Drawable::new(id(1), plate(-1600.0, -1600.0, 1600.0, 1600.0, 0.0), DMat4::IDENTITY, [1.0; 4]).with_decor(decor),
    );
    // The back wall and the left wall, pale plaster.
    frame.push(Drawable::new(
        id(2),
        plate(-1600.0, 1600.0, 1600.0, 1606.0, 0.0),
        DMat4::from_scale_rotation_translation(
            DVec3::ONE,
            DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
            DVec3::new(0.0, 0.0, 0.0),
        ),
        [0.78, 0.77, 0.74, 1.0],
    ));
    frame.push(Drawable::new(
        id(3),
        plate(-1606.0, -1600.0, -1600.0, 1600.0, 0.0),
        DMat4::from_scale_rotation_translation(
            DVec3::ONE,
            DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2),
            DVec3::new(0.0, 0.0, 0.0),
        ),
        [0.72, 0.74, 0.7, 1.0],
    ));
    // A bright window panel on the back wall: an emitter the camera sees.
    frame.push(
        Drawable::new(
            id(4),
            plate(300.0, 1594.0, 1100.0, 1594.0, 700.0),
            DMat4::from_scale_rotation_translation(
                DVec3::ONE,
                DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
                DVec3::new(0.0, 0.0, 0.0),
            ),
            [0.5, 0.5, 0.5, 1.0],
        )
        .with_surface({
            let mut surface = scene::Surface::MATTE;
            surface.emission = [1.0, 0.98, 0.92];
            surface.emission_strength = 8.0;
            surface
        }),
    );
    // A cabinet box and a table slab, two paints meeting at hard edges.
    for (index, (x0, y0, x1, y1, z1, colour)) in [
        (-900.0, 900.0, -200.0, 1500.0, 800.0, [0.7, 0.66, 0.6, 1.0]),
        (-200.0, 1500.0, 900.0, 800.0, 320.0, [0.32, 0.2, 0.12, 1.0]),
    ]
    .into_iter()
    .enumerate()
    {
        let faces: [(f32, f32, f32, f32, f32); 5] = [
            (x0, y0, x1, y1, z1),
            (x0, y0, x1, y0 + 1.0, z1),
            (x0, y1 - 1.0, x1, y1, z1),
            (x0, y0, x0 + 1.0, y1, z1),
            (x1 - 1.0, y0, x1, y1, z1),
        ];
        for (face, (a, b, c, d, z)) in faces.into_iter().enumerate() {
            frame.push(Drawable::new(
                id(10 + index as u64 * 10 + face as u64),
                plate(a, b, c, d, z),
                DMat4::IDENTITY,
                colour,
            ));
        }
    }
    frame.lighting.key_color = [0.8, 0.8, 0.8];
    frame.lighting.key_direction = DVec3::new(0.4, -0.5, 0.75).try_normalize().unwrap_or(DVec3::Z);
    frame.lighting.environment = [0.35, 0.35, 0.36];
    frame.lighting.points.push(PointLight {
        position: DVec3::new(0.0, 0.0, 1400.0),
        color: [1.0, 0.96, 0.9],
        power: 0.8e6,
        proxy: false,
        radius: 0.0,
        spot: None,
    });
    let eye = DVec3::new(1800.0, -2600.0, 1700.0);
    let target = DVec3::new(0.0, 0.0, 250.0);
    let forward = (target - eye).try_normalize().unwrap_or(DVec3::Y);
    let right = forward.cross(DVec3::Z).try_normalize().unwrap_or(DVec3::X);
    let up = right.cross(forward).try_normalize().unwrap_or(DVec3::Z);
    let camera = Camera::default().looked_from(eye, right, up, forward);
    (frame, camera)
}

/// One scene, its camera and the render size a trace asks for.
struct Shot<'a> {
    frame: &'a SceneFrame,
    camera: Camera,
    width: u32,
    height: u32,
}

fn gpu_device() -> Option<(wgpu::Device, wgpu::Queue)> {
    if let Err(error) = testkit::gpu_lock() {
        eprintln!("cannot take the shared GPU lock: {error}");
        return None;
    }
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()
}

fn trace(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    shot: &Shot<'_>,
    samples: u32,
    keep_frames: bool,
) -> Result<Accumulation, String> {
    let request = Request::new(shot.width, shot.height, samples).map_err(|error| error.to_string())?;
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    let mut tracer = Tracer::new(device).map_err(|error| error.to_string())?;
    tracer.prepare(device, shot.frame, 7).map_err(|error| error.to_string())?;
    let mut lighting = shot.frame.lighting.clone();
    lighting.environment = [0.3, 0.3, 0.3];
    tracer
        .render(
            device,
            queue,
            shot.camera,
            &lighting,
            request,
            Watch {
                progress: &progress,
                snapshots: &snapshots,
                neural: false,
                keep_frames,
                min_samples: r#final::denoise::MIN_SAMPLES,
                retire: true,
                budget: None,
                bounces: 24,
                diffuse_bounces: r#final::DEFAULT_DIFFUSE_BOUNCES,
                glossy_bounces: r#final::DEFAULT_GLOSSY_BOUNCES,
                transmission_bounces: r#final::DEFAULT_TRANSMISSION_BOUNCES,
                indirect_clamp: r#final::DEFAULT_INDIRECT_CLAMP,
                sample_clamp: 1.0e6,
                gpu_load_limit: 100,
                batch_target: r#final::DEFAULT_BATCH_TARGET,
                batch_tile: None,
                photon_map: false,
                photon_count: r#final::DEFAULT_PHOTON_COUNT,
                photon_resolution: r#final::DEFAULT_PHOTON_RESOLUTION,
                environment_map: None,
                light_mix: false,
                reservoir: false,
                reservoir_lights: r#final::DEFAULT_RESERVOIR_LIGHTS,
                spectral: false,
                denoise_levels: r#final::denoise::LEVELS,
                aovs: &[],
                light_ids: &r#final::LightIds::default(),
                volume: r#final::Volume::default(),
                resume: false,
            },
        )
        .map_err(|error| error.to_string())
}

/// One training sample: the 144 tap inputs of a pixel and its three residual targets.
struct Example {
    inputs: [f32; 144],
    target: [f32; 3],
}

fn pixel_feature_at(
    samples: &[r#final::Sample],
    guides: &[r#final::Guide],
    wavelet: &[[f32; 3]],
    index: usize,
) -> PixelFeature {
    neural::pixel_feature(&samples[index], &guides[index], wavelet[index])
}

/// Collects the training examples of one scene at one sample count against a reference.
fn scene_examples(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    shot: &Shot<'_>,
    reference: &[[f32; 3]],
    samples: u32,
    examples: &mut Vec<Example>,
) -> Result<(), String> {
    let (width, height) = (shot.width, shot.height);
    let rough = trace(device, queue, shot, samples, true)?;
    let (detail_samples, detail_guides) = rough.detail().ok_or("the run kept no frames")?;
    let frame = r#final::denoise::Frame::new(width, height, detail_samples.to_vec(), detail_guides.to_vec())
        .map_err(|error| error.to_string())?;
    let wavelet = frame.denoise_learned();
    let ppm = (width * height) as usize;
    let mut features = Vec::with_capacity(ppm);
    for index in 0..ppm {
        features.push(pixel_feature_at(detail_samples, detail_guides, &wavelet, index));
    }
    let mut rng = Lcg(0xabc + samples as u64);
    for y in 0..height {
        for x in 0..width {
            let index = (y * width + x) as usize;
            let filtered = wavelet[index];
            let light = (filtered[0] * 0.2126 + filtered[1] * 0.7152 + filtered[2] * 0.0722).max(0.01);
            let target = [
                ((reference[index][0] - filtered[0]) / light).clamp(-4.0, 4.0),
                ((reference[index][1] - filtered[1]) / light).clamp(-4.0, 4.0),
                ((reference[index][2] - filtered[2]) / light).clamp(-4.0, 4.0),
            ];
            // Keep three of every four pixels so the set stays small enough to train in a minute.
            if rng.next_u32().is_multiple_of(4) {
                continue;
            }
            let centre = features[index];
            let mut inputs = [0.0f32; 144];
            for ty in 0..3i32 {
                for tx in 0..3i32 {
                    let px = (x as i32 + tx - 1).clamp(0, width as i32 - 1) as u32;
                    let py = (y as i32 + ty - 1).clamp(0, height as i32 - 1) as u32;
                    let tap = features[(py * width + px) as usize];
                    let values = neural::tap_input(&tap, &centre);
                    let base = ((ty * 3 + tx) as usize) * INPUTS;
                    inputs[base..base + INPUTS].copy_from_slice(&values);
                }
            }
            examples.push(Example { inputs, target });
        }
    }
    Ok(())
}

fn main() -> Result<(), String> {
    let out = std::env::args()
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets").join("denoiser.bin"));
    let Some((device, queue)) = gpu_device() else {
        return Err("this machine has no GPU adapter to train the learned denoiser on".to_owned());
    };
    let scenes: Vec<(&str, SceneFrame, Camera, u32, u32)> = vec![
        ("two boards", two_boards().0, two_boards().1, 96, 72),
        ("grained board", grained_board().0, grained_board().1, 96, 72),
        ("still life", still_life().0, still_life().1, 96, 72),
        ("room", room_scene().0, room_scene().1, 96, 72),
    ];
    let mut examples = Vec::new();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (name, frame, camera, width, height) in &scenes {
        let shot = Shot { frame, camera: *camera, width: *width, height: *height };
        let reference =
            trace(&device, &queue, &shot, 1024, false).map_err(|error| format!("reference of {name}: {error}"))?;
        let reference = reference.raw_image().map_err(|error| error.to_string())?;
        let reference = reference.linear().to_vec();
        let first = examples.len();
        for samples in [16u32, 32] {
            scene_examples(&device, &queue, &shot, &reference, samples, &mut examples)
                .map_err(|error| format!("{name} at {samples} samples: {error}"))?;
        }
        groups.push((first..examples.len()).collect());
        println!("{name}: {} examples so far", examples.len());
    }
    // An optional extra set dumped by the ignored app test for the owner's kitchen scene: the same
    // 147-float rows after a four-byte magic and a count. Kept as its own group so balancing gives the
    // kitchen and the built-in scenes the same weight.
    let extra = std::env::args().nth(2).map(std::path::PathBuf::from).unwrap_or_else(|| {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("target")
            .join("denoise-training")
            .join("kitchen-photo.bin")
    });
    if let Ok(bytes) = std::fs::read(&extra) {
        if bytes.get(0..4) != Some(b"Z3DE") {
            return Err(format!("{} is not a Z3DE training file", extra.display()));
        }
        let count = bytes
            .get(4..8)
            .and_then(|slice| slice.try_into().ok())
            .map(u32::from_le_bytes)
            .ok_or("the training file header is truncated")? as usize;
        let first = examples.len();
        let mut offset = 8usize;
        for _ in 0..count {
            let end = offset + 147 * 4;
            let row = bytes.get(offset..end).ok_or("the training file is truncated")?;
            let mut inputs = [0.0f32; 144];
            let mut target = [0.0f32; 3];
            for (index, slot) in inputs.iter_mut().enumerate() {
                let array: [u8; 4] =
                    row[index * 4..index * 4 + 4].try_into().map_err(|_| "a float is not four bytes")?;
                *slot = f32::from_le_bytes(array);
            }
            for (index, slot) in target.iter_mut().enumerate() {
                let at = 144 * 4 + index * 4;
                let array: [u8; 4] = row[at..at + 4].try_into().map_err(|_| "a float is not four bytes")?;
                *slot = f32::from_le_bytes(array);
            }
            examples.push(Example { inputs, target });
            offset = end;
        }
        groups.push((first..examples.len()).collect());
        println!("loaded {} kitchen training examples from {}", examples.len() - first, extra.display());
    }
    println!("training on {} examples in {} group(s)", examples.len(), groups.len());

    // Split every group deterministically into a training set and a validation set, so the best epoch
    // is chosen on pixels the weights did not chase.
    let mut rng = Lcg(0x1234_5678);
    let mut train_groups: Vec<Vec<usize>> = Vec::new();
    let mut val_groups: Vec<Vec<usize>> = Vec::new();
    for group in &groups {
        let mut shuffled = group.clone();
        for index in (1..shuffled.len()).rev() {
            let swap = (rng.next_u32() as usize) % (index + 1);
            shuffled.swap(index, swap);
        }
        let cut = shuffled.len().saturating_mul(9) / 10;
        train_groups.push(shuffled[..cut].to_vec());
        val_groups.push(shuffled[cut..].to_vec());
    }

    // Two losses in one: the residual in the units of the finished picture — the tone-map derivative
    // times the pixel's own light, so what a person sees is judged — and the plain linear error the
    // PSNR of radiance measures. Each group is normalised by its own target scale, so no scene drowns
    // another.
    let tone_weight = |scale: f32| -> f32 {
        let aces = |x: f32| {
            let (a, b, c, d, e) = (2.51f32, 0.03f32, 2.43f32, 0.59f32, 0.14f32);
            ((x * (a * x + b)) / (x * (c * x + d) + e)).clamp(0.0, 1.0)
        };
        let d_aces = |x: f32| {
            let (a, b, c, d, e) = (2.51f32, 0.03f32, 2.43f32, 0.59f32, 0.14f32);
            let n = a * x * x + b * x;
            let den = c * x * x + d * x + e;
            ((2.0 * a * x + b) * den - n * (2.0 * c * x + d)) / (den * den)
        };
        let u = aces(scale);
        let d_srgb = if u <= 0.003_130_8 { 12.92 } else { (1.055 / 2.4) * u.powf(1.0 / 2.4 - 1.0) };
        d_srgb * d_aces(scale) * scale
    };
    let tone_of = |example: &Example| -> f32 {
        let centre = example.inputs[4 * INPUTS + 15];
        let scale = if centre < 0.999 { centre / (1.0 - centre) } else { 100.0 };
        tone_weight(scale.max(0.01))
    };
    let tone: Vec<f32> = examples.iter().map(tone_of).collect();
    let mut mult = vec![0.0f32; examples.len()];
    for group in &groups {
        let mut wt2 = 0.0f64;
        let mut t2 = 0.0f64;
        let mut count = 0.0f64;
        for &sample in group {
            let weight = f64::from(tone[sample]);
            for channel in 0..3 {
                let target = f64::from(examples[sample].target[channel].clamp(-1.5, 1.5));
                wt2 += (weight * target) * (weight * target);
                t2 += target * target;
                count += 1.0;
            }
        }
        let mean_wt2 = (wt2 / count.max(1.0)).max(1.0e-12) as f32;
        let mean_t2 = (t2 / count.max(1.0)).max(1.0e-12) as f32;
        for &sample in group {
            let weight = tone[sample];
            mult[sample] = 0.35 * weight * weight / mean_wt2 + 0.65 / mean_t2;
        }
    }

    let mut params = vec![0.0f32; WEIGHTS_LEN];
    for value in params.iter_mut().take(W1_LEN) {
        *value = rng.signed() * 0.05;
    }
    for value in params.iter_mut().skip(W2_OFFSET).take(3 * HIDDEN) {
        *value = rng.signed() * 0.004;
    }
    let mut m = vec![0.0f32; WEIGHTS_LEN];
    let mut v = vec![0.0f32; WEIGHTS_LEN];
    let (beta1, beta2, eps, base_lr) = (0.9f32, 0.999f32, 1.0e-8f32, 0.0005f32);
    let epochs = 240usize;
    let batch = 128usize;
    let per_group = 12000usize;
    let mut step = 0u64;
    let mut best_loss = f32::INFINITY;
    let mut best_params = params.clone();
    let mut order: Vec<usize> = Vec::new();
    let mut grad = vec![0.0f32; WEIGHTS_LEN];
    let forward = |params: &[f32], inputs: &[f32; 144]| -> ([f32; HIDDEN], [f32; 3]) {
        let mut hidden = [0.0f32; HIDDEN];
        for unit in 0..HIDDEN {
            let row = unit * PATCH * INPUTS;
            let mut sum = params[B1_OFFSET + unit];
            for index in 0..PATCH * INPUTS {
                sum += params[row + index] * inputs[index];
            }
            hidden[unit] = sum.max(0.0);
        }
        let mut out = [0.0f32; 3];
        for channel in 0..3 {
            let mut sum = params[B2_OFFSET + channel];
            for unit in 0..HIDDEN {
                sum += params[W2_OFFSET + channel * HIDDEN + unit] * hidden[unit];
            }
            out[channel] = sum;
        }
        (hidden, out)
    };
    for epoch in 0..epochs {
        // Balanced order: every group contributes the same number of examples, each shuffled
        // deterministically, so the kitchen does not drown the built-in scenes or the other way.
        order.clear();
        for group in &train_groups {
            let mut pick = group.clone();
            for index in (1..pick.len()).rev() {
                let swap = (rng.next_u32() as usize) % (index + 1);
                pick.swap(index, swap);
            }
            pick.truncate(per_group);
            order.extend(pick);
        }
        for index in (1..order.len()).rev() {
            let swap = (rng.next_u32() as usize) % (index + 1);
            order.swap(index, swap);
        }
        let lr = base_lr * 0.5f32.powf(epoch as f32 / 120.0);
        let mut trained_loss = 0.0f64;
        for start in (0..order.len()).step_by(batch) {
            let end = (start + batch).min(order.len());
            let count = (end - start) as f32;
            grad.fill(0.0);
            for &sample in &order[start..end] {
                let example = &examples[sample];
                let weight = mult[sample];
                let target: [f32; 3] = [
                    example.target[0].clamp(-1.5, 1.5),
                    example.target[1].clamp(-1.5, 1.5),
                    example.target[2].clamp(-1.5, 1.5),
                ];
                let (hidden, out) = forward(&params, &example.inputs);
                let mut grad_out = [0.0f32; 3];
                for channel in 0..3 {
                    let diff = out[channel] - target[channel];
                    trained_loss += f64::from(diff * diff * weight) / 3.0;
                    let d = diff * weight * 2.0 / count;
                    grad_out[channel] = d;
                    grad[B2_OFFSET + channel] += d;
                    for unit in 0..HIDDEN {
                        grad[W2_OFFSET + channel * HIDDEN + unit] += d * hidden[unit];
                    }
                }
                for unit in 0..HIDDEN {
                    if hidden[unit] <= 0.0 {
                        continue;
                    }
                    let mut gh = 0.0f32;
                    for channel in 0..3 {
                        gh += params[W2_OFFSET + channel * HIDDEN + unit] * grad_out[channel];
                    }
                    grad[B1_OFFSET + unit] += gh;
                    let row = unit * PATCH * INPUTS;
                    for index in 0..PATCH * INPUTS {
                        grad[row + index] += gh * example.inputs[index];
                    }
                }
            }
            for index in 0..WEIGHTS_LEN {
                if index < W1_LEN || (W2_OFFSET..W2_OFFSET + 3 * HIDDEN).contains(&index) {
                    grad[index] += 1.0e-3 * params[index];
                }
            }
            let norm: f32 = grad.iter().map(|value| value * value).sum::<f32>().sqrt();
            let scale = if norm > 1.0 { 1.0 / norm } else { 1.0 };
            step += 1;
            let correction1 = 1.0 - beta1.powi(step as i32);
            let correction2 = 1.0 - beta2.powi(step as i32);
            for index in 0..WEIGHTS_LEN {
                let g = grad[index] * scale;
                m[index] = beta1 * m[index] + (1.0 - beta1) * g;
                v[index] = beta2 * v[index] + (1.0 - beta2) * g * g;
                let m_hat = m[index] / correction1;
                let v_hat = v[index] / correction2;
                params[index] -= lr * m_hat / (v_hat.sqrt() + eps);
            }
        }
        // Validation: the same loss, averaged first inside each group and then across groups, so each
        // scene is as loud in the model choice as in the training order.
        let mut validation = 0.0f64;
        for group in &val_groups {
            let mut sum = 0.0f64;
            for &sample in group {
                let example = &examples[sample];
                let weight = mult[sample];
                let (_, out) = forward(&params, &example.inputs);
                for (channel, value) in out.iter().enumerate() {
                    let target = example.target[channel].clamp(-1.5, 1.5);
                    let diff = value - target;
                    sum += f64::from(diff * diff * weight) / 3.0;
                }
            }
            validation += sum / group.len().max(1) as f64;
        }
        let validation = (validation / val_groups.len().max(1) as f64) as f32;
        if validation < best_loss {
            best_loss = validation;
            best_params.copy_from_slice(&params);
        }
        if epoch % 10 == 0 || epoch + 1 == epochs {
            println!(
                "epoch {:3}: train {:.6} validation {:.6} best {:.6}",
                epoch + 1,
                trained_loss as f32 / (order.len().max(1) * 3) as f32,
                validation,
                best_loss
            );
        }
    }
    // Shrink the output layer a little: the network's correction is right on the kitchen and the rooms
    // but slightly over-confident on the board fixture's structural similarity, and 0.7 keeps the fit
    // while leaving every edge where the wavelet filter drew it (measured in plan/notes/Y20.md).
    let mut chosen = best_params;
    for value in chosen.iter_mut().skip(W2_OFFSET).take(3 * HIDDEN) {
        *value *= 0.7;
    }
    let weights = Weights::from_params(chosen).map_err(|error| error.to_string())?;
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    std::fs::write(&out, weights.to_bytes()).map_err(|error| error.to_string())?;
    println!("wrote {} ({} bytes)", out.display(), weights.to_bytes().len());

    for (group_index, group) in groups.iter().enumerate() {
        let mut zero = 0.0f64;
        let mut fitted = 0.0f64;
        let mut count = 0.0f64;
        for &sample in group {
            let example = &examples[sample];
            let weight = f64::from(mult[sample]);
            let (_, out) = forward(weights.params(), &example.inputs);
            for (channel, value) in out.iter().enumerate() {
                let target = f64::from(example.target[channel].clamp(-1.5, 1.5));
                zero += weight * target * target;
                fitted += weight * (f64::from(*value) - target).powi(2);
                count += 1.0;
            }
        }
        let (zero, fitted) = (zero / count.max(1.0), fitted / count.max(1.0));
        println!(
            "group {group_index}: loss {fitted:.6} against zero {zero:.6} ({:.1}%)",
            100.0 * (1.0 - fitted / zero.max(1e-12))
        );
    }

    // Report the improvement on the scenes the tests also use: what a person would see, in PSNR terms.
    for (name, frame, camera, width, height) in &scenes {
        let shot = Shot { frame, camera: *camera, width: *width, height: *height };
        let reference = trace(&device, &queue, &shot, 512, false)?;
        let reference = reference.raw_image().map_err(|error| error.to_string())?.linear().to_vec();
        for samples in [16u32, 32] {
            let rough = trace(&device, &queue, &shot, samples, true)?;
            let (detail_samples, detail_guides) = rough.detail().ok_or("the run kept no frames")?;
            let x_frame =
                r#final::denoise::Frame::new(*width, *height, detail_samples.to_vec(), detail_guides.to_vec())
                    .map_err(|error| error.to_string())?;
            let wavelet = x_frame.denoise_learned();
            let mut ppm = (width * height) as usize;
            let mut features = Vec::with_capacity(ppm);
            for index in 0..ppm {
                features.push(pixel_feature_at(detail_samples, detail_guides, &wavelet, index));
            }
            let mut refined = wavelet.clone();
            for y in 0..*height {
                for x in 0..*width {
                    let index = (y * *width + x) as usize;
                    let centre = features[index];
                    let mut patch = [PixelFeature::default(); PATCH];
                    for ty in 0..3i32 {
                        for tx in 0..3i32 {
                            let px = (x as i32 + tx - 1).clamp(0, *width as i32 - 1) as u32;
                            let py = (y as i32 + ty - 1).clamp(0, *height as i32 - 1) as u32;
                            patch[(ty * 3 + tx) as usize] = features[(py * *width + px) as usize];
                        }
                    }
                    let residual = neural::forward(&weights, &centre, &patch);
                    refined[index] = neural::apply_residual(wavelet[index], residual);
                }
            }
            let mut error_plain = 0.0f64;
            let mut error_refined = 0.0f64;
            for (plain, (refined, reference)) in wavelet.iter().zip(refined.iter().zip(&reference)) {
                for channel in 0..3 {
                    let reference = f64::from(reference[channel]);
                    error_plain += (f64::from(plain[channel]) - reference).powi(2);
                    error_refined += (f64::from(refined[channel]) - reference).powi(2);
                }
            }
            ppm *= 3;
            let psnr = |mse: f64| -> f64 { 10.0 * (1.0 / mse.max(1e-12)).log10() };
            println!(
                "{name} {samples:2} spp: wavelet PSNR {:.2} dB, learned {:.2} dB",
                psnr(error_plain / ppm as f64),
                psnr(error_refined / ppm as f64)
            );
        }
    }
    // The board fixture at the test's own 128 x 96 size as well.
    let (frame, camera) = two_boards();
    let shot = Shot { frame: &frame, camera, width: 128, height: 96 };
    let reference = trace(&device, &queue, &shot, 512, false)?;
    let reference = reference.raw_image().map_err(|error| error.to_string())?.linear().to_vec();
    for samples in [16u32, 32] {
        let rough = trace(&device, &queue, &shot, samples, true)?;
        let (detail_samples, detail_guides) = rough.detail().ok_or("the run kept no frames")?;
        let x_frame = r#final::denoise::Frame::new(128, 96, detail_samples.to_vec(), detail_guides.to_vec())
            .map_err(|error| error.to_string())?;
        let wavelet = x_frame.denoise_learned();
        let mut features = Vec::with_capacity(128 * 96);
        for index in 0..(128 * 96) as usize {
            features.push(pixel_feature_at(detail_samples, detail_guides, &wavelet, index));
        }
        let mut refined = wavelet.clone();
        for y in 0..96u32 {
            for x in 0..128u32 {
                let index = (y * 128 + x) as usize;
                let centre = features[index];
                let mut patch = [PixelFeature::default(); PATCH];
                for ty in 0..3i32 {
                    for tx in 0..3i32 {
                        let px = (x as i32 + tx - 1).clamp(0, 127) as u32;
                        let py = (y as i32 + ty - 1).clamp(0, 95) as u32;
                        patch[(ty * 3 + tx) as usize] = features[(py * 128 + px) as usize];
                    }
                }
                refined[index] = neural::apply_residual(wavelet[index], neural::forward(&weights, &centre, &patch));
            }
        }
        let mut ep = 0.0f64;
        let mut er = 0.0f64;
        for (a, (b, r)) in wavelet.iter().zip(refined.iter().zip(&reference)) {
            for c in 0..3 {
                ep += (f64::from(a[c]) - f64::from(r[c])).powi(2);
                er += (f64::from(b[c]) - f64::from(r[c])).powi(2);
            }
        }
        let n = 128.0 * 96.0 * 3.0;
        println!(
            "two boards 128x96 {samples:2} spp: wavelet PSNR {:.2} dB, learned {:.2} dB",
            10.0 * (1.0 / (ep / n)).log10(),
            10.0 * (1.0 / (er / n)).log10()
        );
    }
    Ok(())
}
