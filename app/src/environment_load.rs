//! Loads the document's HDRI environment map from the scene's folder for one render (Y32).
//!
//! The document stores the path, the rotation and the intensity; the shell decodes the Radiance
//! picture once per render and hands the map to the tracer. A relative path is resolved from the
//! scene file's own folder; a file that cannot be read or decoded is a readable sentence naming the
//! path, never a black picture.

use std::path::Path;

use model::Environment;
use scene::EnvironmentMap;

/// The HDRI map the document asks for, or `None` for no environment or a physical sky.
pub(crate) fn load_environment_map(
    scene_path: Option<&Path>,
    environment: &Environment,
) -> Result<Option<EnvironmentMap>, String> {
    let Environment::Hdri(hdri) = environment else {
        return Ok(None);
    };
    let path = Path::new(hdri.path());
    let resolved = if path.is_absolute() {
        path.to_path_buf()
    } else {
        scene_path.and_then(Path::parent).unwrap_or_else(|| Path::new(".")).join(path)
    };
    let bytes = std::fs::read(&resolved)
        .map_err(|error| format!("the environment map `{}` could not be read: {error}", resolved.display()))?;
    let image = scene::parse_hdr(&bytes)
        .map_err(|error| format!("the environment map `{}` is refused: {error}", resolved.display()))?;
    let rotation = (hdri.rotation().millidegrees() as f64 * std::f64::consts::PI / 180_000.0) as f32;
    EnvironmentMap::new(image, rotation, hdri.intensity())
        .map(Some)
        .map_err(|error| format!("the environment map `{}` is refused: {error}", resolved.display()))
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
}
