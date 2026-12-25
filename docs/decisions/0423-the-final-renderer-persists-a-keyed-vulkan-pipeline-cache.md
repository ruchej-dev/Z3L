# 0423. The final renderer persists a keyed Vulkan pipeline cache behind a second audited unsafe call

- Status: Accepted
- Date: 2026-12-25

## Context

The first `z3l render` process after a driver shader-cache change spent 90 s of CPU on the RTX
5060 Ti (Vulkan, NVIDIA 620.85.02) creating the tracer's compute pipelines; the earlier RADV
baseline was 143 s. `wgpu` 30 exposes a Vulkan pipeline cache that lets the driver reuse compiled
machine code across processes, but `Device::create_pipeline_cache` is `unsafe`: its `data` field
must have come from a previous `PipelineCache::get_data` for a compatible adapter. ADR 0418
narrowed `final`'s `unsafe_code` lint to `deny` with one audited `#[allow(unsafe_code)]` block for
the experimental ray-query token; this decision adds the second and only other one.

The shader modules still pass through Naga every process; the cache can only save driver pipeline
compilation, not WGSL parsing or validation. A stale or foreign blob must never block or change a
render, and the stored file must carry no secret.

## Decision

- **One key, one envelope.** `final::gpu::pipeline_cache::PipelineCacheKey` names the adapter name,
  vendor and device ids, backend word, driver name and driver info, the wgpu version constant
  (`WGPU_VERSION`, asserted against `Cargo.lock` by a test), a computed shader build id over every
  WGSL source the tracer compiles (software, RT fragment, denoise, compact, reduce, neural) plus a
  pipeline-layout revision. The shell stores the driver blob in a `Z3LPC001` envelope carrying the
  serialized key, a payload length cap (64 MiB) and an FNV-1a checksum; `decode_pipeline_cache`
  returns the payload only when the magic, version, key, length and checksum all match.
- **The shell owns the file; `final` owns no path.** `app/src/pipeline_cache.rs` reads and writes
  `<config>/render-pipeline-cache.bin` atomically through the settings store's writer, logs and
  ignores a missing/foreign/corrupt envelope, and hands only the decoded payload to
  `Tracer::new_with_pipeline_cache`. The CLI render/render-batch paths and the window's render
  warm-up/persistent worker use the store; unit tests get no workspace store so a test render
  never writes the developer's config folder.
- **Second audited `unsafe` block.** `pipeline_cache::create` checks
  `Features::PIPELINE_CACHE`, then calls `create_pipeline_cache` with `fallback: true` and either
  `None` or a payload already checked against the current key. Its `#[allow(unsafe_code)]` plus
  `#![deny(unsafe_code)]` keep the rest of `final` safe; the safety comment states the envelope
  check, wgpu's own re-validation and the fallback contract. The feature is requested beside the
  ray-query capability whenever the adapter advertises it.
- **Every tracer compute pipeline receives the cache.** The software integrator, photon, reduce,
  GPU denoise/compaction, RT integrator/photon and the learned denoiser pipelines all pass the
  cache object. A driver or validation error during cache creation drops the cache and retries as
  a fresh one; a pipeline validation error with a cached blob rebuilds the tracer without the blob
  and records the fallback reason. A device without `PIPELINE_CACHE` builds exactly as before.
- **Measurement is part of the result.** `Tracer::pipeline_timing()` reports shader-module time
  (Naga parse/validation/translation inside wgpu), pipeline time (wgpu validation + driver
  compilation), total construction, bytes offered and cache/fallback status; the CLI prints the
  sentence after the render. The opt-in GPU probe also times Naga parse/validate separately and
  the first render/submit after a cached tracer.
- **No secrets, no document state.** The envelope holds adapter/driver identity, the shader build
  id and opaque driver bytes only — no path, setting, token or user identity.

## Consequences

- A repeat `z3l render` process on the same adapter/driver/wgpu/shader build reuses the driver
  pipeline cache: measured here 90.826 s wall / 90.150 s CPU on the cold run against 2.986 s /
  2.940 s on the next run (pipeline creation 89.365 s → 1.575 s, blob 2 013 904 bytes). The driver
  still owns its own shader cache, so the exact gain is driver-dependent (the fast in-process probe
  showed only 1.76 s → 1.48 s because that driver cache was warm); RADV was not present on this
  machine for a direct re-measure of the 143 s original baseline.
- Changing the adapter, driver, backend, wgpu version, any WGSL source or the pipeline-layout
  revision invalidates the file by key; corrupt, truncated, trailing or oversized files are
  ignored; a blob wgpu still refuses falls back to a fresh cache and then to no cached blob.
- `final` now has two documented `unsafe` blocks (ADR 0418 and this one), both `#[allow(unsafe_code)]`
  inside a crate that otherwise denies unsafe. When wgpu offers a safe constructor for pipeline
  caches, delete the second block and update the crate lint comment.
- The cache does not shorten Naga's ~50 ms shader-module phase; a future Naga/IR cache would be a
  separate decision.

## Related

- `AGENTS.md` §4.4 (no unsafe without an audited decision), §4.8 (dependency budget).
- ADR 0417 (GPU tests opt-in), ADR 0418 (first audited unsafe block).
- `crates/final/src/gpu/pipeline_cache.rs`, `crates/final/src/gpu/mod.rs`,
  `crates/final/src/gpu/device.rs`, `app/src/pipeline_cache.rs`, `app/src/cli/render.rs`,
  `app/src/render_place.rs`, `crates/final/src/device_tests.rs`, `docs/performance.md` §1.35.
