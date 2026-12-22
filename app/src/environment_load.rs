//! Loads the document's HDRI environment map from the bundle or the scene's folder (Y32, Y53).
//!
//! The document stores the path, the rotation and the intensity; the shell decodes the Radiance
//! picture once per render and hands the map to the tracer. A `builtin:` path names one of the
//! bundled standard maps embedded in the binary, so it reloads whatever folder the scene lives in.
//! An ordinary relative path is resolved from the scene file's own folder; a file that cannot be
//! read or decoded is a readable sentence naming the path, never a black picture.

use std::path::Path;

use model::{BuiltinHdri, Environment};
use scene::EnvironmentMap;

/// The embedded bytes of one bundled standard HDRI map (Y53).
fn builtin_bytes(map: BuiltinHdri) -> &'static [u8] {
    match map {
        BuiltinHdri::BrightDaylight => include_bytes!("../../assets/hdr/01_bright_daylight.hdr"),
        BuiltinHdri::OvercastSoft => include_bytes!("../../assets/hdr/02_overcast_soft.hdr"),
        BuiltinHdri::WarmSunrise => include_bytes!("../../assets/hdr/03_warm_sunrise.hdr"),
        BuiltinHdri::BlueHour => include_bytes!("../../assets/hdr/04_blue_hour.hdr"),
        BuiltinHdri::DarkStudioSoftboxes => include_bytes!("../../assets/hdr/05_dark_studio_softboxes.hdr"),
        BuiltinHdri::HighKeyStudio => include_bytes!("../../assets/hdr/06_high_key_studio.hdr"),
        BuiltinHdri::GoldenWindowLight => include_bytes!("../../assets/hdr/07_golden_window_light.hdr"),
        BuiltinHdri::RainyCoolDay => include_bytes!("../../assets/hdr/08_rainy_cool_day.hdr"),
        BuiltinHdri::VerticalStripReflections => include_bytes!("../../assets/hdr/09_vertical_strip_reflections.hdr"),
        BuiltinHdri::HorizontalStripReflections => {
            include_bytes!("../../assets/hdr/10_horizontal_strip_reflections.hdr")
        }
        BuiltinHdri::OverheadSoftboxAndSides => include_bytes!("../../assets/hdr/11_overhead_softbox_and_sides.hdr"),
        BuiltinHdri::FourCornerReflectionStudio => {
            include_bytes!("../../assets/hdr/12_four_corner_reflection_studio.hdr")
        }
        BuiltinHdri::WarmCoolSplitStudio => include_bytes!("../../assets/hdr/13_warm_cool_split_studio.hdr"),
        BuiltinHdri::SatinMaterialStudio => include_bytes!("../../assets/hdr/14_satin_material_studio.hdr"),
    }
}

/// The HDRI map the document asks for, or `None` for no environment or a physical sky.
pub(crate) fn load_environment_map(
    scene_path: Option<&Path>,
    environment: &Environment,
) -> Result<Option<EnvironmentMap>, String> {
    let Environment::Hdri(hdri) = environment else {
        return Ok(None);
    };
    let builtin = BuiltinHdri::from_path(hdri.path());
    let (bytes, name): (std::borrow::Cow<'_, [u8]>, String) = match builtin {
        Some(map) => {
            (std::borrow::Cow::Borrowed(builtin_bytes(map)), format!("the built-in environment map `{}`", map.path()))
        }
        None => {
            let path = Path::new(hdri.path());
            let resolved = if path.is_absolute() {
                path.to_path_buf()
            } else {
                scene_path.and_then(Path::parent).unwrap_or_else(|| Path::new(".")).join(path)
            };
            let bytes = std::fs::read(&resolved)
                .map_err(|error| format!("the environment map `{}` could not be read: {error}", resolved.display()))?;
            (std::borrow::Cow::Owned(bytes), format!("the environment map `{}`", resolved.display()))
        }
    };
    let image = scene::parse_hdr(&bytes).map_err(|error| format!("{name} is refused: {error}"))?;
    let rotation = (hdri.rotation().millidegrees() as f64 * std::f64::consts::PI / 180_000.0) as f32;
    EnvironmentMap::new(image, rotation, hdri.intensity())
        .map(Some)
        .map_err(|error| format!("{name} is refused: {error}"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use units::Degrees;

    #[test]
    fn a_map_resolves_against_the_scene_folder_and_a_hostile_file_is_a_named_refusal() {
        let directory = testkit::scratch_dir("environment-load");
        let scene = directory.join("room.z3l");
        let hdr = directory.join("studio.hdr");
        let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
        bytes.extend_from_slice(&[128, 0, 0, 129, 0, 128, 0, 128]);
        std::fs::write(&hdr, &bytes).expect("write a small HDRI");
        let environment = Environment::hdri("studio.hdr", Degrees::from_millidegrees(90_000), 2.0).expect("a map");
        let map = load_environment_map(Some(&scene), &environment).expect("the relative path resolves").expect("a map");
        assert_eq!((map.image().width(), map.image().height()), (2, 1));
        assert!((map.rotation() - std::f32::consts::FRAC_PI_2).abs() < 1.0e-6);
        assert_eq!(map.intensity(), 2.0);

        let missing = Environment::hdri("gone.hdr", Degrees::ZERO, 1.0).expect("a path");
        let error = load_environment_map(Some(&scene), &missing).expect_err("the file is missing");
        assert!(error.contains("could not be read") && error.contains("gone.hdr"), "{error}");
        let bad = directory.join("bad.hdr");
        std::fs::write(&bad, b"not radiance").expect("write a bad picture");
        let bad = Environment::hdri("bad.hdr", Degrees::ZERO, 1.0).expect("a path");
        let error = load_environment_map(Some(&scene), &bad).expect_err("the picture is refused");
        assert!(error.contains("is refused"), "{error}");
        let sky = Environment::sky(Degrees::from_millidegrees(30_000), Degrees::ZERO, 2.0, 1.0).expect("sky");
        assert!(load_environment_map(Some(&scene), &sky).expect("sky needs no file").is_none());
    }

    #[test]
    fn every_bundled_standard_map_decodes_from_the_binary_and_survives_scene_save_and_load() {
        let directory = testkit::scratch_dir("environment-builtin");
        let scene = directory.join("room.z3l");
        for map in BuiltinHdri::ALL {
            let environment =
                Environment::builtin(map, Degrees::from_millidegrees(45_000), 1.5).expect("a bundled map");
            let loaded = load_environment_map(Some(&scene), &environment)
                .unwrap_or_else(|error| panic!("{} must decode from the bundle: {error}", map.file_name()))
                .expect("a map");
            assert_eq!(
                (loaded.image().width(), loaded.image().height()),
                (2048, 1024),
                "{} is an equirectangular 2048 x 1024 picture",
                map.file_name()
            );
            assert_eq!(loaded.intensity(), 1.5);
            assert!((loaded.rotation() - std::f32::consts::FRAC_PI_4).abs() < 1.0e-6);

            // A saved scene keeps the stable built-in path and reloads it with no asset folder beside it.
            let mut project = testkit::sample_project();
            project.set_environment(environment.clone()).expect("set environment");
            let bytes = project::SceneFile::new(project).to_bytes().expect("scene bytes");
            let reopened = project::SceneFile::parse(&bytes).expect("scene reads").into_document();
            assert_eq!(reopened.environment(), &environment, "{} round-trips through the scene file", map.file_name());
            let reloaded = load_environment_map(None, reopened.environment())
                .expect("built-in reloads without the scene folder")
                .expect("a map");
            assert_eq!((reloaded.image().width(), reloaded.image().height()), (2048, 1024));
        }
        assert_eq!(BuiltinHdri::ALL.len(), 14);
    }
}
