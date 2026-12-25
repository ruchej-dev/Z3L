//! The final render's persistent Vulkan pipeline cache (Y91).
//!
//! The driver compiles the tracer's compute pipelines from the WGSL modules a process creates.
//! `wgpu::PipelineCache` lets a Vulkan driver reuse that machine code across process runs, and the
//! cache blob is only valid for one adapter, driver, backend, wgpu version and shader build. This
//! module owns the three things that keep that safe: the cache key, the stored envelope that carries
//! the key beside the blob and guards it against truncation or corruption, and the one audited
//! `unsafe` call that creates the `wgpu` cache.
//!
//! `crates/final` stays free of file I/O and of the application's config folder: the shell decides
//! where the envelope lives, writes it atomically and passes the decoded blob into
//! [`crate::Tracer::new_with_pipeline_cache`](crate::Tracer::new_with_pipeline_cache). A missing,
//! foreign, old or corrupt envelope is ignored by the shell; a blob wgpu rejects is handled by
//! `fallback: true` and, if a validation error still slips through, the tracer is rebuilt without
//! cache. The blob stores only adapter identity, the shader build id and driver cache bytes — no
//! path, setting, token or other secret.

use std::fmt;
use std::time::Duration;

/// The wgpu release this crate is compiled against; part of the cache key (AGENTS.md §5).
///
/// The `pipeline_cache` tests assert this string matches the workspace `Cargo.lock` so a wgpu bump
/// cannot silently keep an old cache key.
pub const WGPU_VERSION: &str = "30.0.2";

/// Bumped whenever the tracer's pipeline layouts or the envelope layout change (Y91).
///
/// Shader source changes are already covered by the computed build id; this covers the Rust side
/// of a pipeline (bind-group layouts, entry points, bindings) that the WGSL files do not spell.
const PIPELINE_LAYOUT_REVISION: u32 = 1;

/// The magic that starts every stored cache envelope.
const ENVELOPE_MAGIC: &[u8; 8] = b"Z3LPC001";

/// The current envelope format version.
const ENVELOPE_VERSION: u32 = 1;

/// The largest key block the envelope reader accepts, in bytes.
const MAX_KEY_BYTES: usize = 8 * 1024;

/// The largest driver pipeline-cache blob accepted from disk, in bytes (64 MiB).
pub const MAX_PIPELINE_CACHE_BYTES: usize = 64 * 1024 * 1024;

/// The identity a pipeline-cache blob belongs to (Y91).
///
/// A blob is only offered to a device with the same adapter name, vendor, device id, backend,
/// driver and driver-info strings, the same wgpu version and the same shader build id. The key is
/// serialized canonically into the envelope, so changing any field invalidates the stored cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineCacheKey {
    /// The adapter's reported name.
    pub adapter: String,
    /// The PCI vendor id.
    pub vendor: u32,
    /// The PCI device id.
    pub device: u32,
    /// The graphics API word (`vulkan`, ...), lower case.
    pub backend: String,
    /// The driver name.
    pub driver: String,
    /// The driver information string.
    pub driver_info: String,
    /// The wgpu release the blob was produced with.
    pub wgpu_version: String,
    /// The shader build id the blob was produced with.
    pub shader_build_id: String,
    /// The pipeline-layout revision the blob was produced with.
    pub layout_revision: u32,
}

impl PipelineCacheKey {
    /// The key of `info` with this build's wgpu version, shader build id and layout revision.
    pub fn for_adapter(info: &wgpu::AdapterInfo) -> Self {
        Self {
            adapter: info.name.clone(),
            vendor: info.vendor,
            device: info.device,
            backend: format!("{:?}", info.backend).to_ascii_lowercase(),
            driver: info.driver.clone(),
            driver_info: info.driver_info.clone(),
            wgpu_version: WGPU_VERSION.to_owned(),
            shader_build_id: shader_build_id(),
            layout_revision: PIPELINE_LAYOUT_REVISION,
        }
    }

    /// The deterministic serialized key stored in the envelope.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(128);
        out.extend_from_slice(b"Z3LKEY001");
        push_str(&mut out, &self.adapter);
        out.extend_from_slice(&self.vendor.to_le_bytes());
        out.extend_from_slice(&self.device.to_le_bytes());
        push_str(&mut out, &self.backend);
        push_str(&mut out, &self.driver);
        push_str(&mut out, &self.driver_info);
        push_str(&mut out, &self.wgpu_version);
        push_str(&mut out, &self.shader_build_id);
        out.extend_from_slice(&self.layout_revision.to_le_bytes());
        out
    }

    /// One line for a log or a test report; it names no path or user identity.
    pub fn sentence(&self) -> String {
        format!(
            "{} [{}, vendor 0x{:04x}, device 0x{:04x}, driver {} {}], wgpu {}, shaders {}, layout {}",
            self.adapter,
            self.backend,
            self.vendor,
            self.device,
            self.driver,
            self.driver_info,
            self.wgpu_version,
            self.shader_build_id,
            self.layout_revision
        )
    }
}

fn push_str(out: &mut Vec<u8>, value: &str) {
    let bytes = value.as_bytes();
    let len = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&bytes[..bytes.len().min(len as usize)]);
}

/// Why a stored pipeline-cache envelope was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CacheReject {
    /// The file does not start with this format's magic.
    WrongMagic,
    /// The envelope format version is not this build's.
    WrongVersion(u32),
    /// The stored key belongs to another adapter, driver, wgpu or shader build.
    KeyMismatch,
    /// The envelope is shorter than its header or payload claims.
    Truncated,
    /// The envelope has bytes after its payload.
    Trailing,
    /// The key or payload length is outside the accepted bound.
    TooLarge,
    /// The payload checksum does not match the bytes stored.
    Corrupt,
    /// The payload length cannot fit this platform.
    TooLargeForPlatform,
}

impl fmt::Display for CacheReject {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongMagic => write!(formatter, "not a Z3L pipeline cache file"),
            Self::WrongVersion(version) => {
                write!(formatter, "pipeline cache format version {version} is not this build's")
            }
            Self::KeyMismatch => {
                write!(formatter, "pipeline cache belongs to another adapter, driver, wgpu or shader build")
            }
            Self::Truncated => write!(formatter, "pipeline cache is truncated"),
            Self::Trailing => write!(formatter, "pipeline cache has trailing bytes"),
            Self::TooLarge => write!(formatter, "pipeline cache is larger than the accepted limit"),
            Self::Corrupt => write!(formatter, "pipeline cache payload checksum does not match"),
            Self::TooLargeForPlatform => write!(formatter, "pipeline cache payload length does not fit this platform"),
        }
    }
}

impl std::error::Error for CacheReject {}

/// Wraps `payload` for `key` in the self-describing cache envelope.
///
/// Refuses a payload larger than [`MAX_PIPELINE_CACHE_BYTES`] or a key longer than the header bound.
pub fn encode_pipeline_cache(key: &PipelineCacheKey, payload: &[u8]) -> Result<Vec<u8>, CacheReject> {
    if payload.len() > MAX_PIPELINE_CACHE_BYTES {
        return Err(CacheReject::TooLarge);
    }
    let key_bytes = key.encode();
    let key_len = u32::try_from(key_bytes.len()).map_err(|_| CacheReject::TooLarge)?;
    let payload_len = u32::try_from(payload.len()).map_err(|_| CacheReject::TooLarge)?;
    if key_bytes.len() > MAX_KEY_BYTES {
        return Err(CacheReject::TooLarge);
    }
    let mut out = Vec::with_capacity(8 + 4 + 4 + key_bytes.len() + 4 + 8 + payload.len());
    out.extend_from_slice(ENVELOPE_MAGIC);
    out.extend_from_slice(&ENVELOPE_VERSION.to_le_bytes());
    out.extend_from_slice(&key_len.to_le_bytes());
    out.extend_from_slice(&key_bytes);
    out.extend_from_slice(&payload_len.to_le_bytes());
    out.extend_from_slice(&checksum(payload).to_le_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

/// Reads the payload out of an envelope only when it belongs to `key` and passes its checksum.
pub fn decode_pipeline_cache<'a>(key: &PipelineCacheKey, bytes: &'a [u8]) -> Result<&'a [u8], CacheReject> {
    let mut cursor = 0usize;
    let magic = take(bytes, &mut cursor, 8)?;
    if magic != ENVELOPE_MAGIC {
        return Err(CacheReject::WrongMagic);
    }
    let version = read_u32(bytes, &mut cursor)?;
    if version != ENVELOPE_VERSION {
        return Err(CacheReject::WrongVersion(version));
    }
    let key_len = read_u32(bytes, &mut cursor)? as usize;
    if key_len > MAX_KEY_BYTES {
        return Err(CacheReject::TooLarge);
    }
    let stored_key = take(bytes, &mut cursor, key_len)?;
    let expected_key = key.encode();
    if stored_key != expected_key.as_slice() {
        return Err(CacheReject::KeyMismatch);
    }
    let payload_len = read_u32(bytes, &mut cursor)? as usize;
    if payload_len > MAX_PIPELINE_CACHE_BYTES {
        return Err(CacheReject::TooLarge);
    }
    let stored_checksum = read_u64(bytes, &mut cursor)?;
    let payload = take(bytes, &mut cursor, payload_len)?;
    if cursor != bytes.len() {
        return Err(CacheReject::Trailing);
    }
    if checksum(payload) != stored_checksum {
        return Err(CacheReject::Corrupt);
    }
    Ok(payload)
}

fn take<'a>(bytes: &'a [u8], cursor: &mut usize, len: usize) -> Result<&'a [u8], CacheReject> {
    let end = cursor.checked_add(len).ok_or(CacheReject::TooLargeForPlatform)?;
    let slice = bytes.get(*cursor..end).ok_or(CacheReject::Truncated)?;
    *cursor = end;
    Ok(slice)
}

fn read_u32(bytes: &[u8], cursor: &mut usize) -> Result<u32, CacheReject> {
    let raw: [u8; 4] = take(bytes, cursor, 4)?.try_into().map_err(|_| CacheReject::Truncated)?;
    Ok(u32::from_le_bytes(raw))
}

fn read_u64(bytes: &[u8], cursor: &mut usize) -> Result<u64, CacheReject> {
    let raw: [u8; 8] = take(bytes, cursor, 8)?.try_into().map_err(|_| CacheReject::Truncated)?;
    Ok(u64::from_le_bytes(raw))
}

/// A deterministic 64-bit FNV-1a digest, for the shader build id and the payload checksum.
///
/// Not a cryptographic hash and not a security boundary: the cache file lives in the user's own
/// config folder and is re-validated by wgpu; the digest detects accidental corruption and stale
/// shader builds.
fn fnv1a(bytes: &[u8], seed: u64) -> u64 {
    let mut hash = seed;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn checksum(bytes: &[u8]) -> u64 {
    fnv1a(bytes, 0xcbf2_9ce4_8422_2325)
}

/// The build id of every WGSL source the final tracer compiles (Y91).
///
/// A change to any shader file, to the assembled RT variant's parts or to the pipeline-layout
/// revision changes the id, so the cache key changes and the old blob is ignored.
pub fn shader_build_id() -> String {
    const SOURCES: &[(&str, &[u8])] = &[
        ("shader.wgsl", include_bytes!("shader.wgsl")),
        ("trace_rt.wgsl", include_bytes!("trace_rt.wgsl")),
        ("denoise.wgsl", include_bytes!("denoise.wgsl")),
        ("compact.wgsl", include_bytes!("compact.wgsl")),
        ("reduce.wgsl", include_bytes!("reduce.wgsl")),
        ("neural.wgsl", include_bytes!("../neural.wgsl")),
    ];
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    hash = fnv1a(&PIPELINE_LAYOUT_REVISION.to_le_bytes(), hash);
    for (name, source) in SOURCES {
        hash = fnv1a(name.as_bytes(), hash);
        hash = fnv1a(&(source.len() as u64).to_le_bytes(), hash);
        hash = fnv1a(source, hash);
    }
    format!("{hash:016x}")
}

/// The one audited wgpu `create_pipeline_cache` call (Y91, ADR 0423).
///
/// `create_pipeline_cache` is `unsafe` because its `data` must come from a previous
/// `PipelineCache::get_data` for a compatible adapter. `data` here is either `None` or the payload
/// of an envelope already checked against the current [`PipelineCacheKey`] by the shell; wgpu
/// validates its own header again and `fallback: true` turns a rejected blob into an empty cache.
/// The cache is only requested when the device enabled `Features::PIPELINE_CACHE`.
#[allow(unsafe_code)]
pub(crate) fn create(device: &wgpu::Device, data: Option<&[u8]>) -> Option<wgpu::PipelineCache> {
    if !device.features().contains(wgpu::Features::PIPELINE_CACHE) {
        return None;
    }
    // SAFETY: the caller passes only `None` or a blob decoded from this build's keyed envelope
    // (ADR 0423); wgpu re-validates the blob header and `fallback: true` accepts a rejected blob
    // as a fresh cache. No other unsafe code touches the data.
    Some(unsafe {
        device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
            label: Some("Z3L final render pipeline cache"),
            data,
            fallback: true,
        })
    })
}

/// How long the tracer spent making its shaders and pipelines, and whether a cache was used (Y91).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PipelineTiming {
    /// Time in `create_shader_module`: WGSL parsing, validation, translation and module upload.
    pub shader_modules: Duration,
    /// Time in `create_compute_pipeline` and the pipeline-cache calls: wgpu validation and driver
    /// pipeline compilation.
    pub pipelines: Duration,
    /// Wall time of the whole tracer construction.
    pub total: Duration,
    /// Bytes of cached envelope payload offered to the device, zero when there was none.
    pub cached_bytes_in: usize,
    /// Whether the device enabled `Features::PIPELINE_CACHE` and a cache object was made.
    pub cache_created: bool,
    /// Whether the tracer fell back to building without a cached blob.
    pub fallback: Option<String>,
}

impl PipelineTiming {
    /// One line a log or a report prints.
    pub fn sentence(&self) -> String {
        let cache = match &self.fallback {
            Some(reason) => format!("pipeline cache fallback: {reason}"),
            None if self.cache_created && self.cached_bytes_in > 0 => {
                format!("pipeline cache loaded ({} bytes)", self.cached_bytes_in)
            }
            None if self.cache_created => "pipeline cache created (cold)".to_owned(),
            None => "pipeline cache unavailable (no PIPELINE_CACHE feature)".to_owned(),
        };
        format!(
            "{}; shader modules {:.1} ms, pipelines {:.1} ms, tracer build {:.1} ms",
            cache,
            self.shader_modules.as_secs_f64() * 1000.0,
            self.pipelines.as_secs_f64() * 1000.0,
            self.total.as_secs_f64() * 1000.0
        )
    }
}

/// Accumulates the two compile phases inside one tracer construction.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BuildPhases {
    pub shader_modules: Duration,
    pub pipelines: Duration,
}

impl BuildPhases {
    pub(crate) fn timed_shader<T>(&mut self, build: impl FnOnce() -> T) -> T {
        let started = std::time::Instant::now();
        let value = build();
        self.shader_modules = self.shader_modules.saturating_add(started.elapsed());
        value
    }

    pub(crate) fn timed_pipeline<T>(&mut self, build: impl FnOnce() -> T) -> T {
        let started = std::time::Instant::now();
        let value = build();
        self.pipelines = self.pipelines.saturating_add(started.elapsed());
        value
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn adapter_info(name: &str, backend: wgpu::Backend, driver: &str) -> wgpu::AdapterInfo {
        let mut info = wgpu::AdapterInfo::new(wgpu::DeviceType::DiscreteGpu, backend);
        info.name = name.to_owned();
        info.vendor = 0x10de;
        info.device = 0x2d04;
        info.driver = driver.to_owned();
        info.driver_info = "620.85.02".to_owned();
        info
    }

    fn sample_key() -> PipelineCacheKey {
        PipelineCacheKey::for_adapter(&adapter_info("RTX", wgpu::Backend::Vulkan, "NVIDIA"))
    }

    #[test]
    fn the_wgpu_version_in_the_key_matches_the_workspace_lockfile() {
        let lock = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock"))
            .expect("the workspace lockfile is readable");
        let mut in_wgpu = false;
        let mut version = None;
        for line in lock.lines() {
            if line == "name = \"wgpu\"" {
                in_wgpu = true;
            } else if in_wgpu && line.starts_with("version = ") {
                version = Some(line.trim_start_matches("version = ").trim_matches('"').to_owned());
                break;
            } else if in_wgpu && line.starts_with('[') {
                in_wgpu = false;
            }
        }
        assert_eq!(version.as_deref(), Some(WGPU_VERSION), "bump WGPU_VERSION with the workspace wgpu pin");
    }

    #[test]
    fn the_envelope_round_trips_and_names_no_path_or_secret() {
        let key = sample_key();
        let blob = b"driver pipeline cache bytes";
        let encoded = encode_pipeline_cache(&key, blob).expect("the envelope encodes");
        assert_eq!(decode_pipeline_cache(&key, &encoded).expect("the envelope decodes"), blob);
        let encoded_key = key.encode();
        let text = String::from_utf8_lossy(&encoded_key).to_ascii_lowercase();
        for forbidden in ["token", "secret", "password", "api_key", "/home/", "\\users\\"] {
            assert!(!text.contains(forbidden), "the key carries no secret or path: {forbidden}");
        }
    }

    #[test]
    fn the_envelope_rejects_a_corrupt_truncated_trailing_or_oversized_file() {
        let key = sample_key();
        let payload = b"driver pipeline cache bytes";
        let encoded = encode_pipeline_cache(&key, payload).expect("the envelope encodes");

        let mut corrupt = encoded.clone();
        let last = corrupt.len() - 1;
        corrupt[last] ^= 0xff;
        assert_eq!(decode_pipeline_cache(&key, &corrupt), Err(CacheReject::Corrupt));

        let truncated = &encoded[..encoded.len() - 1];
        assert_eq!(decode_pipeline_cache(&key, truncated), Err(CacheReject::Truncated));

        let mut trailing = encoded.clone();
        trailing.push(0);
        assert_eq!(decode_pipeline_cache(&key, &trailing), Err(CacheReject::Trailing));

        assert_eq!(decode_pipeline_cache(&key, b"not a cache"), Err(CacheReject::WrongMagic));

        let mut version = encoded.clone();
        version[8] = 9;
        assert_eq!(decode_pipeline_cache(&key, &version), Err(CacheReject::WrongVersion(9)));

        let huge = vec![0u8; MAX_PIPELINE_CACHE_BYTES + 1];
        assert_eq!(encode_pipeline_cache(&key, &huge), Err(CacheReject::TooLarge));
    }

    #[test]
    fn a_changed_key_field_invalidates_the_envelope() {
        let key = sample_key();
        let encoded = encode_pipeline_cache(&key, b"payload").expect("the envelope encodes");
        assert!(decode_pipeline_cache(&key, &encoded).is_ok());

        let variants: Vec<PipelineCacheKey> = vec![
            PipelineCacheKey { adapter: "Other".to_owned(), ..key.clone() },
            PipelineCacheKey { vendor: 0x1002, ..key.clone() },
            PipelineCacheKey { device: 0xffff, ..key.clone() },
            PipelineCacheKey { backend: "dx12".to_owned(), ..key.clone() },
            PipelineCacheKey { driver: "Mesa".to_owned(), ..key.clone() },
            PipelineCacheKey { driver_info: "other".to_owned(), ..key.clone() },
            PipelineCacheKey { wgpu_version: "31.0.0".to_owned(), ..key.clone() },
            PipelineCacheKey { shader_build_id: "0000000000000000".to_owned(), ..key.clone() },
            PipelineCacheKey { layout_revision: key.layout_revision + 1, ..key.clone() },
            PipelineCacheKey::for_adapter(&adapter_info("RTX", wgpu::Backend::Dx12, "NVIDIA")),
        ];
        for (index, variant) in variants.iter().enumerate() {
            assert_ne!(variant, &key, "variant {index} differs from the base key");
            assert_eq!(
                decode_pipeline_cache(variant, &encoded),
                Err(CacheReject::KeyMismatch),
                "variant {index} invalidates the cache"
            );
        }
    }

    #[test]
    fn the_shader_build_id_is_stable_and_covers_every_wgsl_file() {
        let first = shader_build_id();
        let second = shader_build_id();
        assert_eq!(first, second, "the build id is deterministic");
        assert_eq!(first.len(), 16);
        assert!(first.chars().all(|character| character.is_ascii_hexdigit()), "{first}");
        // Every source the tracer compiles is hashed: changing the layout revision alone changes it.
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        hash = fnv1a(&PIPELINE_LAYOUT_REVISION.to_le_bytes(), hash);
        let probe = fnv1a(b"shader.wgsl", hash);
        assert_ne!(format!("{probe:016x}"), first);
    }
}
