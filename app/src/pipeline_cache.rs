//! Where the shell keeps the final renderer's Vulkan pipeline cache between processes (Y91).
//!
//! The renderer owns the key, the envelope and the audited `create_pipeline_cache` call; this
//! module owns only the file: one envelope under the application's config folder, written through
//! the settings store's atomic sibling-and-rename writer and ignored when it is missing, belongs to
//! another adapter/driver/wgpu/shader build, or is corrupt. The file carries no secret, path or
//! setting — only the keyed driver blob.

use std::path::PathBuf;

use r#final::{FinalError, PipelineCacheKey, Tracer};

/// The cache file beside the workspace settings.
const CACHE_FILE: &str = "render-pipeline-cache.bin";

/// A cache file bound to the adapter its key was built for.
#[derive(Clone, Debug)]
pub(crate) struct PipelineCacheStore {
    path: PathBuf,
    key: PipelineCacheKey,
}

impl PipelineCacheStore {
    /// The workspace cache for `info`, or `None` when there is no config folder.
    ///
    /// Unit tests get `None` so a test render never writes into the developer's real config folder;
    /// the file behaviour itself is tested through [`PipelineCacheStore::at`] in a scratch folder.
    pub(crate) fn for_adapter(info: &eframe::wgpu::AdapterInfo) -> Option<Self> {
        if cfg!(test) {
            return None;
        }
        let folder = crate::settings_store::config_dir()?;
        Some(Self::at(folder.join(CACHE_FILE), PipelineCacheKey::for_adapter(info)))
    }

    /// A store at an explicit path with an explicit key, for tests and measurement runs.
    #[cfg(test)]
    pub(crate) fn at(path: PathBuf, key: PipelineCacheKey) -> Self {
        Self { path, key }
    }

    #[cfg(not(test))]
    fn at(path: PathBuf, key: PipelineCacheKey) -> Self {
        Self { path, key }
    }

    /// Reads the cached blob when the envelope belongs to this store's key and is intact.
    pub(crate) fn load(&self) -> Option<Vec<u8>> {
        let bytes = std::fs::read(&self.path).ok()?;
        match r#final::decode_pipeline_cache(&self.key, &bytes) {
            Ok(payload) => Some(payload.to_vec()),
            Err(reason) => {
                log::info!(
                    target: "z3l::render",
                    "ignoring pipeline cache {}: {reason}",
                    self.path.display()
                );
                None
            }
        }
    }

    /// Saves the tracer's current pipeline-cache blob, if the driver produced one.
    ///
    /// An absent feature or empty blob is not an error; a write failure is a one-line warning the
    /// caller logs, never a failed render.
    pub(crate) fn save(&self, tracer: &Tracer) -> Result<(), String> {
        let Some(blob) = tracer.pipeline_cache_data() else {
            return Ok(());
        };
        self.save_blob(&blob)
    }

    /// Encodes `blob` for this store's key and writes it atomically.
    pub(crate) fn save_blob(&self, blob: &[u8]) -> Result<(), String> {
        let encoded = r#final::encode_pipeline_cache(&self.key, blob).map_err(|error| error.to_string())?;
        crate::settings_store::write_atomically(&self.path, &encoded)
            .map_err(|error| format!("cannot write {}: {error}", self.path.display()))
    }

    /// Builds the tracer with the stored blob when there is one, checking its key first.
    pub(crate) fn tracer(&self, device: &eframe::wgpu::Device) -> Result<Tracer, FinalError> {
        let cached = self.load();
        Tracer::new_with_pipeline_cache(device, cached.as_deref())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn key() -> PipelineCacheKey {
        let mut info =
            eframe::wgpu::AdapterInfo::new(eframe::wgpu::DeviceType::DiscreteGpu, eframe::wgpu::Backend::Vulkan);
        info.name = "Test GPU".to_owned();
        info.vendor = 0x10de;
        info.device = 0x2d04;
        info.driver = "NVIDIA".to_owned();
        info.driver_info = "620.85.02".to_owned();
        PipelineCacheKey::for_adapter(&info)
    }

    #[test]
    fn a_saved_blob_loads_for_its_key_and_a_foreign_or_corrupt_file_is_ignored() {
        let directory = testkit::scratch_dir("app-pipeline-cache");
        let path = directory.join("render-pipeline-cache.bin");
        let store = PipelineCacheStore::at(path.clone(), key());
        assert!(store.load().is_none(), "a missing cache is not an error");

        store.save_blob(b"driver bytes").expect("the cache writes");
        assert_eq!(store.load().as_deref(), Some(&b"driver bytes"[..]));

        let mut other_key = key();
        other_key.shader_build_id = "0000000000000000".to_owned();
        let other = PipelineCacheStore::at(path.clone(), other_key);
        assert!(other.load().is_none(), "another shader build ignores the old blob");

        std::fs::write(&path, b"not an envelope").expect("the corrupt file writes");
        assert!(store.load().is_none(), "a broken cache is ignored, not returned");
    }
}
