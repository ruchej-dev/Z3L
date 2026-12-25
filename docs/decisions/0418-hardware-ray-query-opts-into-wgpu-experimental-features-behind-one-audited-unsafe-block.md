# 0418. Hardware ray query opts into wgpu experimental features behind one audited unsafe block

- Status: Accepted
- Date: 2026-12-25

## Context

`wgpu` 30 offers hardware ray query behind `Features::EXPERIMENTAL_RAY_QUERY` and the WGSL
`enable wgpu_ray_query;` extension. The standalone smoke test on the RTX 5060 Ti / Vulkan / NVIDIA
620.85.02 passed with one triangle (`hit=1 t=1 primitive=0 custom=7`), but the API has two hard
edges for this tree:

- `ExperimentalFeatures::enabled()` is `unsafe fn`; the safe constructor is only `disabled()`, and
  `request_device` refuses an experimental feature unless the token is enabled.
- `AGENTS.md` §4.4 and the workspace lint set `unsafe_code = "forbid"` in every crate.

The ray-query path also cannot be assumed available on every adapter or driver, and candidate
intersections do not give hits for non-opaque geometry in `wgpu-types` 30.0.2, so glass stays on the
existing software visibility loop and every BLAS geometry is `OPAQUE`. Y83 is only the capability
probe and fallback; the RT scene builder and ray-query integrator follow in Y84/Y85.

## Decision

- **Runtime feature check, never a vendor check.** `final::gpu::device::ray_query_supported` reads
  the adapter's `Features` bit. `with_ray_query` adds `EXPERIMENTAL_RAY_QUERY`, the
  `ExperimentalFeatures::enabled()` token and
  `Limits::using_minimum_supported_acceleration_structure_values()` to the device descriptor only
  when that bit is set; an adapter without it gets the unchanged software-BVH descriptor.
- **The opt-in is one audited `unsafe` block.** `final` changes its package lint from `forbid` to
  `deny` by spelling out the workspace's lints, keeps `#![deny(unsafe_code)]`, and places
  `#[allow(unsafe_code)]` on `experimental_features()` in `crates/final/src/gpu/device.rs` only.
  Its safety comment states the feature check and the probe that guard the call. Every other crate
  keeps the workspace `forbid`.
- **Probe, verify, then fall back.** `open_device` requests the ray-query device, checks that the
  device actually enabled the feature, and runs a one-triangle BLAS/TLAS compute probe with
  `ray_query` (`smoke_ray_query`, `ray_query_smoke.wgsl`) reading back `t`, `primitive_index`,
  `instance_custom_data` and the hit flag. A refused device request, a disabled feature, a failed
  shader compile, a failed acceleration-structure build or a failed read-back drops the device,
  logs the reason and opens a plain software-BVH device instead; the caller receives a
  `DeviceProbe` naming the adapter, backend, support and fallback reason.
- **Logging names adapter, backend and feature.** The CLI render device logs the probe's sentence
  (`adapter name`, `backend`, driver, `ray query supported` and the chosen path with any fallback
  reason) on target `z3l::render` (the shell's `z3l` sink keeps it); the window/headless preview
  device callback in `app` logs the same facts when it configures `WgpuConfiguration` and
  `final` does not add a logging dependency of its own.
- **The software BVH remains the integrator until Y85.** `Tracer::new` reads the device feature bit
  and exposes `Tracer::ray_query_enabled`; the existing software shader stays the actual path so
  pictures do not change before the ray-query shader lands. The CLI render device, the shared GPU
  test device, the window setup callback and the headless preview setup use the same descriptor
  helper.
- **A separate test-only switch exercises the fallback.** `open_device_with(adapter, false)` opens
  the software path on a capable adapter; an opt-in `#[ignore]` GPU test checks both the enabled
  smoke (`hit`, `t = 1`, `primitive_index = 0`, custom data `7`) and the software fallback, while a
  non-GPU test checks that feature bits alone select the backend.

## Consequences

- On an adapter that advertises ray query the final-render device opens with the acceleration
  structure limits and the feature enabled, verified by a real triangle before Y84/Y85 use it; on
  an unsupported or failing adapter the render still runs the software BVH and reports why.
- The tree has one unsafe block again, documented and mechanically limited to `final`'s device
  opt-in. When `wgpu` exposes a safe constructor for the token, delete that block and restore
  `unsafe_code = "forbid"` in `crates/final/Cargo.toml`.
- The window's egui-wgpu setup callback cannot retry a refused device request; it only requests the
  feature when the adapter advertises it. The CLI, shared test device and headless probe use the
  fallback path; the window fallback lands with the RT integrator selection in Y85 if a driver
  advertises and refuses it.
- Y84/Y85 must keep the probe honest: every BLAS geometry stays `OPAQUE`, glass uses repeated
  closest-hit queries, and any RT pipeline compile failure falls back to the software shader.

## Related

- `AGENTS.md` §4.4 (no panic, no unsafe without owner approval) and §4.8 (dependency budget).
- `plan/notes/Y83.md`, `docs/research` smoke evidence in the task's verification note.
- `crates/final/src/gpu/device.rs`, `crates/final/src/gpu/ray_query_smoke.wgsl`,
  `crates/final/src/device_tests.rs`, `app/src/cli/render.rs`, `app/src/preview.rs`.
- [0399](0399-task-scoped-changed-gate-and-opt-in-gpu-tests.md) and
  [0417](0417-gpu-tests-paused-and-heavy-ci-serialized-by-a-lock-file.md) for the opt-in GPU gates.
