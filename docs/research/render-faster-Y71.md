# Faster final-render research (Y71)

Research only, 2026-12-23. No renderer default, shader, setting or UI changed. This document records
the current tracer shape, the measured baseline, the candidate unbiased accelerations, the separate
opt-in approximate modes (including temporal/spatial reprojection and world-space caches), a
repeatable benchmark plan and a prioritized roadmap with ADR recommendations.

## 1. What the current final renderer does

Read from `crates/final/src/gpu/shader.wgsl`, `gpu/mod.rs`, `gpu/layout.rs`, `job.rs`,
`denoise.rs`, `neural.rs`, `bvh.rs`, `soup.rs`; numbers from `docs/performance.md` and
`plan/notes/Y26.md`, `Y29.md`, `Y35.md`, `Y39.md`, `Y41.md`, `Y48.md`, `Y64.md`–`Y70.md`.

- **Execution shape**: one WGSL megakernel (`main`, 8x8 workgroup) runs the whole path per pixel.
  The host loops samples 0..N, and within each sample submits tiles of a band one at a time
  (`trace_batches`, one in-flight submit, `wait_tile` polls in 8 ms slices for cancellation).
  Tile side is adapted once per sample from the slowest tile (Y65/Y70). Accumulators stay on the
  device; a checkpoint reduces a 2048-px snapshot and copies only that picture back.
- **Sampler**: 8-dimensional Sobol sequence (`sampler.rs`, uploaded direction numbers), scrambled by
  a per-pixel constant hash seed; per-bounce seeds are hashed. Path dimensions are reused per bounce
  with derived seeds, not a high-dimensional Sobol stream.
- **Integrator**: path tracing with next-event estimation at every vertex: sun/key (delta), point
  lights by emitted-power alias table, rectangular lights by emitted-power alias + uniform area
  sample, emitting faces by emitted-power alias + uniform triangle sample, environment map by alias
  table (texel importance table) or sky dome by cosine sampling + sun. MIS is the power heuristic
  (`balance`, `power_three`), including portal sampling (Y24/Y42). BSDF samples support diffuse,
  coat, sheen, anisotropic metal, bounded-diffusion subsurface, dielectric/glass transmission with
  Fresnel/Beer-Lambert/dispersion; Russian roulette starts after 3 bounces with throughput clamped
  at 0.05; default 24 bounces; one sample radiance clamp.
- **Shadow visibility**: `visibility` traverses the BVH with closest-hit `trace`; a pane multiplies
  Fresnel transmission and medium absorption and the ray continues (up to 32 pane interfaces), an
  opaque face returns zero. There is no any-hit shadow traversal.
- **Guide and denoise**: sample 0 traces one extra centre ray for the guide (albedo, shading and
  geometric normals, distance, roughness, material id, primary shadow visibility). `GpuPixel` is
  176 B (11 `vec4`). The host applies a split direct/indirect edge-avoiding à-trous filter
  (2 levels default, Y41) and an optional 14 KB WGSL residual network (3x3 patch, 16 features,
  48 hidden, Y20). Early retirement (Y39) stops a pixel after `MIN_SAMPLES = 32` when the 1.5-sigma
  error bar is under 1%.
- **Existing opt-in machinery**: direct-light reservoirs Y29 (weighted source-sample pool over 8
  neighbour pixels, re-evaluated per candidate with shadow rays, biased-free source pooling, two
  vertex depths, up to 5 stored samples/pixel); photon map Y26 (dense world grid ≤32³, fixed-point
  atomics, diffuse indirect gather); spectral transport Y35 (one wavelength per path, CIE XYZ);
  light mix Y27 (per-light channels, incompatible with reservoir/photon/neural); portal aperture
  Y24/Y42; instanced shared geometry Y48; GPU scene cache by independent geometry/material/light/
  camera revisions Y67.
- **GPU limits and geometry layout**: the compute stage already uses all 8 default storage bindings.
  `GpuFace` is 352 B (22 `vec4`), `GpuNode` is 48 B (3 `vec4`), `GpuPixel` is 176 B. The shader
  carries all feature branches (spectral, reservoir, photon, light mix, instancing, neural is
  separate) as runtime checks. No `shader-f16`, subgroup or hardware ray-tracing feature is enabled;
  the BVH is traversed in compute with a fixed 64-entry stack.
- **Denoise/readback**: the wavelet filter runs on the host CPU per band after readback; previews
  skip the host filter, final renders pay it once; learned pass runs on the GPU in 256-px tiles.
- **Batch/throughput tradeoff (Y70)**: one tile must occupy enough warps to fill the GPU. On the
  heavy `etalon-scene.z3l` (1568x863, 6 samples, 24 bounces, no denoise, dev profile, RTX 5060 Ti)
  single-tile-per-band is 1.41 Msample-px/s; final target 256 ms is 1.37 (97%); Balanced 16 ms is
  0.89 (p95 14.31 ms); interactive 8 ms is 0.47 (p95 10.08 ms); final-target cancel is 11.48 ms.
  This occupancy loss is physical for interactive batches, not a pause problem.

## 2. Measured baseline for Y71

Same machine (RTX 5060 Ti, dev profile, clean GPU, 2026-12-23):

- Reference bench, 4 fixtures at 32x24, 64 spp, stored references (command:
  `cargo test -p final --lib the_reference_bench_prints_per_fixture_error -- --ignored --nocapture`):
  `interior-daylight-glass` RMSE 0.295177 / PSNR 33.36 dB (limit 0.45);
  `glossy-metal-lacquer` 0.070889 / 31.55 dB (limit 0.12);
  `caustic-through-pane` 0.007123 / 37.44 dB (limit 0.03);
  `wood-and-parquet` 0.001441 / 38.41 dB (limit 0.01).
- Fresh in-process scheduler probe on the in-tree `studio-still-life` recipe at 1568x863, 6 samples,
  24 bounces, no denoise, no retire (`Z3L_SCENE=... cargo test -p app --bin z3l
  the_adaptive_batch_scheduler_measures_p50_p95_p99_and_throughput_for_4_8_16_32_ms -- --ignored --nocapture`):
  8 ms target 11.09 Msample-px/s (1152 batches, p50/p95/p99/max 0.16/1.72/2.37/3.42 ms, wall
  0.73 s); 16 ms 15.13 Msample-px/s (619 batches, 0.22/1.91/3.03/4.67 ms, 0.54 s); 256 ms
  20.81 Msample-px/s (66 batches, 1.72/8.69/12.64/12.64 ms, 0.39 s); cancel after one sample
  14.88 ms. This fixture is light/simple, so it measures scheduler overhead rather than heavy-scene
  absolute throughput and must be reported beside the etalon numbers, not instead of them.
- Existing UI/preview baseline to preserve: Y70 first 880x600 picture 55.5 ms, done 642.0 ms,
  interactive draft 44.1 ms, preview during full render 21.8 ms, worst UI frame 9.6/0.4 ms; Y68
  progressive 320x180 16 samples 1777.4 ms; Y69 overlay first picture 32.8 ms, done 861.2 ms,
  cancel/clear control 0.02 ms, worst UI frame 14.90 ms.
- Single CLI invocations in the dev profile are not throughput baselines: a fresh process pays
  scene load and pipeline compilation (observed ~6 s fixed overhead at 320x180; first cold process
  ~60 s). Benchmarks must run in-process or separate prepare from trace.

## 3. Unbiased / exact acceleration candidates (result-preserving)

These may change sample variance or speed while converging to the same integral. Any change to the
existing default path must be byte-identical or shown equal by reference tests before becoming a
default; none is adopted by this note.

### 3.1 Sampling and estimator variance

1. **Higher-dimensional / decorrelated QMC** (low complexity, medium expected gain at 4–32 spp).
   Extend Sobol dimensions beyond 8 and assign disjoint dimensions per bounce/strategy instead of
   reusing 0..3 with hashed seeds; keep per-pixel scramble. This is still unbiased (any randomized
   QMC is), loses no stratification across bounces, and can lower noise at low sample counts. Tests:
   raw RMSE at 4/16/32 spp on the 4 bench fixtures, byte-identical at 1 spp only if sequence kept.
2. **MIS heuristic A/B: power vs balance** (low complexity, small gain). Both are unbiased with
   correct support; power currently favours the likely strategy. Measure raw RMSE at fixed spp on
   caustic/glossy/interior before changing any constant.
3. **Light sampling improvements** (low-medium complexity, medium gain in multi-light/emitter
   scenes). Keep power alias for points/areas/emitters; consider solid-angle rectangle sampling for
   large near lights (currently uniform over area then converted by `area_pdf`), and area/emission
   table entries weighted by projected flux rather than raw power where emitter directionality is
   steep. Both unbiased if density and MIS partner are exact.
4. **NEE Russian roulette at weak/deep vertices** (low-medium complexity, medium gain on 24-bounce
   scenes). Every vertex currently attempts key/point/area/emitter/environment shadow terms even
   when throughput is tiny. Unbiased stochastic omission (do NEE with probability q proportional to
   an upper bound on contribution, divide by q) or earlier throughput-based RR (RR itself is
   unbiased) saves shadow rays; validate with a high-sample reference and tail/firefly statistics.
   Simply dropping deep-bounce NEE is biased and is not an unbiased option.
5. **BSDF lobe sampling** (low-medium complexity, small-medium gain). VNDF sampling is already
   used; verify that lobe probabilities in `probabilities_of` match exact lobe weights after coat
   transmittance and sheen; evaluate whether sampling coat and base as a two-sample mixture improves
   variance on lacquered wood, and whether glass Fresnel/transmission MIS can avoid tracing
   negligible branches. Any change must preserve the BSDF/pdf pair and tests.
6. **Conservative adaptive sampling / sample ordering** (low complexity for ordering, medium risk
   for early stop). Per-pixel retirement already exists at ≥32 samples. For preview/final at higher
   sample counts, reorder work by variance map (cheap tiles first, stop converged tiles) changes
   nothing in the image if only order changes. Stopping on a data-dependent bound uses the sample
   mean and is statistically approximate (optional stopping); if strict unbiasedness is required,
   keep fixed requested samples or split samples into an adaptive planning half and an independent
   reporting half. This distinction belongs in the ADR.

### 3.2 Path reuse, reservoirs and guiding

7. **True weighted reservoir resampling (ReSTIR DI/GI)** (medium-high complexity, high potential
   on many lights / partially occluded windows). The current Y29 path is a **source-sample pool**
   (up to 5 stored samples x 8 neighbours + fresh = up to 40 target evaluations and shadow rays per
   vertex), not classical ReSTIR resampling; it was chosen to avoid the visibility-bias and
   fireflies of resampled reuse. A proper ReSTIR implementation needs canonical random numbers,
   target/source weights, Jacobian for spatial/temporal reuse, and exact MIS; practical clamps and
   visibility-reuse approximations make it biased. For a final render, propose a spike that is
   unbiased in expectation (no clamp/visibility shortcut) and compares 32-spp raw error, time per
   sample, memory (reservoir buffer) and firefly tails against baseline and Y29. Keep it opt-in
   until proven; do not reuse the Y29 buffer layout without checking the 8-binding budget.
8. **Path guiding** (high complexity, medium payoff on diffuse-indirect interiors, low payoff on
   direct-lit furniture). A learned/adaptive directional distribution can be unbiased if the full
   pdf is tractable and mixed with BSDF/light via MIS; common implementations use adaptive trees or
   neural fits whose normalisation and update bias are easy to get wrong. WGSL storage is already
   tight (8 bindings exhausted), so it needs a buffer merge or a larger binding layout rework.
   Keep as opt-in research after structural work; the existing photon map already covers diffuse
   indirect/caustics at low resolution.
9. **Better photon map / light cache** (medium complexity, opt-in). Replace the dense ≤32³ grid and
   coarse normal bins with a hash grid or surfel cache, improve emitter/environment coverage and
   normal restriction, and separate diffuse indirect from caustics. It is an approximate/biased
   estimator at finite resolution and stays opt-in; compare against converged reference and the
   existing photon-map reference fixtures.

### 3.3 Intersection, layout and shader execution

10. **Any-hit shadow traversal** (low-medium complexity, likely medium-high gain). Shadow rays
    currently call closest-hit `trace` and walk until the nearest opaque/pane hit is proven. An
    any-hit traversal that stops on the first opaque face and only continues through transmissive
    panes (with the same Fresnel/Beer pricing) removes ordering/traversal work for every shadow ray
    in scenes without glass, and still preserves the pane semantics. Must be tested against the
    grazing-pane, two-sided emitter, and visible-shadow AOV tests; keep the current trace for camera
    and BSDF rays.
11. **Face/node memory layout** (medium complexity, likely medium-high gain). `GpuFace` is 352 B
    and is fetched whole on every hit; most rays need geometry (3 vertices, 3 normals) first and
    material/optics/UV only after shading. Split into compact geometry and deferred material
    records indexed by face, or pack normals/UVs into smaller representations; keep positions f32
    (furniture coordinates span kilometres in mm and half precision risks bias/self-intersection).
    `GpuNode` 48 B could become a wider/compressed BVH (BVH4/8 or quantized AABBs) only after a CPU
    traversal benchmark shows the build/layout trade is positive; wider nodes cut node loads and
    improve cache but increase leaf tests and build cost.
12. **Feature-specialized shader / pipeline-overridable constants** (medium complexity, medium
    gain and compile-time gain). The default RGB path currently carries spectral, reservoir, photon,
    light-mix and instancing branches. WGSL pipeline-overridable constants or separate entry points
    (e.g. default RGB, with reservoir, with photon, spectral) let the compiler dead-code-eliminate
    unused state and reduce register pressure, while keeping one source of truth. Require a
    byte-identical picture for the default path and measure shader compile/pipeline time; the shader
    is 5k lines and cold compile is visible in the CLI baseline.
13. **Sample-in-shader batching / persistent work** (medium complexity, medium potential for final).
    For the 256 ms final target, submitting one tile per sample and writing/reading the 176 B
    accumulator every sample has fixed per-sample overhead. A shader loop over k samples in one
    dispatch (keeping the pixel accumulator in registers, still deterministic per sample index)
    could cut uniform/submit/accumulator traffic; progress and cancellation would advance in
    k-sample steps, which is acceptable at final target but needs a cancellation/budget contract.
    Test separately from tile scheduler before changing defaults.
14. **Occupancy and persistent threads** (low-medium complexity, uncertain gain). 8x8 vs 1D
    workgroup, register capping, and tile shape/size are cheap A/B experiments in the existing
    scheduler. Persistent threads across tiles require a work queue and conflict with the
    one-submit-per-tile cancellation model; only test if GPU timestamp profiling shows tail
    imbalance. Multi-inflight submissions were already measured and rejected for the single queue
    (Y70).
15. **Half precision / subgroups / hardware ray tracing** (mostly reject for now). `shader-f16`,
    subgroup ops and experimental ray-tracing APIs are optional device features with fallback
    maintenance cost; f16 accumulation is unsafe and f16 positions risk precision. Only normals/UV/
    colour packing is worth a later A/B. Hardware ray tracing is not a portable cross-platform wgpu
    default and would fork the backend; keep compute BVH. No C/C++/vendor SDKs are allowed.

### 3.4 Denoiser and output

16. **OIDN / vendor denoisers** are ruled out: OIDN is a C++ library with a native build step and
    third-party weights, forbidden by `AGENTS.md` §2/§4.8 and clean-room provenance rules; OptiX/DLSS
    are vendor/native SDKs, also out. The existing pure-Rust/WGSL learned residual (14 KB, own MIT
    weights, own trainer) is the sanctioned direction. A GPU wavelet filter (moving the Y41 host
    à-trous pass to WGSL while keeping the Rust specification/tests) is a legitimate optimization
    for large final plates and avoids host filter/readback cost; measure host filter time first.
17. **Spectral transport** is already opt-in, one wavelength/path; it is slower by design and not a
    default acceleration target. Keep RGB default.

## 4. Opt-in approximate modes (image-changing, never the default)

These change the image or its statistics and can only live behind an explicit preview/draft/opt-in
mode, checked against a converged reference. They are separated from §3.

| Mode | Mechanism | Speed/quality tradeoff | Complexity / Rust+wgpu feasibility | Recommendation |
|---|---|---|---|---|
| Stronger denoise / levels / learned residual | Existing à-trous levels 1–3, strength, learned pass; larger own WGSL network later | Big noise reduction at low spp; blur/over-smoothing, loss of grain and fine shadow edges; larger network needs training data/asset | Low for existing knobs; medium-high for larger model (own trainer, weights provenance) | Keep existing opt-in learned pass; expand only with PSNR/SSIM and edge-preservation gates |
| Resolution scaling + spatial upscale | Render 0.5–0.75x resolution, edge-aware spatial upscale (G-buffer guided) or simple bilinear/bicubic | ~2–4x pixel speed; aliasing/thin geometry/text shimmer, edge halos | Low-medium: pure WGSL compute plus G-buffer; preview already scales resolution (Y68) | Best near-term preview win; opt-in, never final |
| Temporal reprojection (moving camera) | G-buffer with world position/depth/geometric+shading normal/material id/roughness/motion vector/split diffuse-specular-indirect; warp diffuse/irradiance history; retrace disocclusion, edges, specular/glass/transparent; blend with fast trace | Large preview speedup/quality while moving; ghosting, disocclusion holes, history bias, flicker on thin geometry; old pixels cannot be raw radiance (view-dependent outgoing radiance, changed visibility/geometry; diffuse demodulation + world reprojection needed) | Medium-high: history buffers, G-buffer pass/AOV extension, motion vectors, rejection/clamp heuristics, separate from final accumulation; pure WGSL possible | Explicit workstream for opt-in preview/overlay; prototype after benchmark harness and structural wins |
| World-space irradiance/radiance cache | Hash grid/surfel/probe cache keyed by surface patch, position+normal (+roughness), spherical harmonics for irradiance; radiance requires directional cache | Reuse across camera moves/static views; bias, leaks across thin panels, seams, stale entries after scene edits; radiance cache much harder than irradiance | Medium-high: world-space updates, invalidation tied to Y67 geometry/material/light revisions, memory budget; pure WGSL/Rust possible | Evaluate separately as opt-in preview; irradiance first, radiance later |
| Screen-space GI/SSR/SSAO | Screen-space approximations | Cheap but misses offscreen/occluded light, screen-edge artifacts, wrong for final furniture | Low-medium | Reject for final; not a priority given viewport renderer already exists |
| Aggressive adaptive resolution/sample/denoise (existing Y68) | Adaptive 320–960 px previews, 1/16 samples, query modes | Already shipped as preview policy; image changes with resolution/samples | Existing | Keep; benchmark any new policy against Y68/Y69 |
| Path guiding / better photon map | Learned directional PDFs or finer photon gather | Variance reduction on diffuse indirect/caustics; biased if fit/normalisation wrong | High in WGSL with binding pressure | Opt-in research only (§3.2) |
| Bounce/depth truncation, RR shortcuts, shadow-only modes | Fewer bounces/cheaper shadows | Fast previews; darkening/energy loss, missing caustics | Low | Only preview/draft as an explicit “fast” mode; never final |
| Neural radiance cache / NeRF | Trained radiance field | Potentially large reuse across cameras; needs training, weights, scene edits, view-dependent quality | Very high; own trainer/assets; not close to current product needs | Defer/reject near term |
| Vendor upscalers (DLSS/FSR) / OIDN | Native SDKs / C++ | Speed or denoise | Forbidden by pure-Rust/no-C/C++ constraints | Reject |

### Temporal/spatial reprojection details

- **G-buffer**: world position, view depth, geometric normal, shading normal, material id, roughness,
  albedo, motion vector (camera + object; document scene is mostly static but objects can move),
  split direct/diffuse-indirect/specular/transmission, primary visibility. The current sampler
  already produces most guide fields; an opt-in preview path can write a history buffer without
  touching the default accumulator layout (or reuse guide channels only in preview mode).
- **Warp**: reproject the diffuse/irradiance part through world position (or depth + previous
  view-projection), not by 2D screen shift alone; demodulate by primary albedo before blending and
  multiply by the new albedo. Keep specular/glass/transparent pixels retraced every frame because
  outgoing radiance is view- and direction-dependent; use material id and normals to reject
  disocclusions/edges; clamp history to the current frame's neighbourhood to avoid ghost trails.
- **Why old pixels are not radiance**: a previous pixel holds outgoing radiance in the old view
  direction, integrated with the old visibility and hit; it is not the incoming radiance at the new
  hit, and for specular/glass it can be arbitrarily different. A newly exposed surface has no
  history; a moved occluder changes light transport behind it. Direct radiance reuse causes ghosting
  and energy error; only diffuse irradiance can be approximately reprojected, and even that needs
  validation against a converged reference for PSNR/SSIM, seams, temporal flicker and disocclusion.
- **World-space cache**: a hash grid of probes/surfels keyed by quantised position, normal and
  material, storing irradiance (SH) or directional radiance; update from traced samples, invalidate
  by Y67 geometry/material/light revisions, bound memory and rebuild cost. It is approximate at
  finite resolution (light leaks across thin boards, missing occlusion, directional error for glossy),
  and should be evaluated as its own opt-in preview mode, not mixed into the unbiased final path.

## 5. Benchmark plan and contract

Repeatable baseline procedure for every candidate; store results in `docs/performance.md` and the
task note, keep the reference defaults untouched:

- **Fixtures and scenes**:
  1. The four reference-bench fixtures (32x24, 64 spp, stored 512/4096 references): quality gate for
     interior/daylight/glass, glossy metal/lacquer, caustic through pane, wood/parquet.
  2. Heavy scene `etalon-scene.z3l` (1568x863, 6 spp, 24 bounces, no denoise; S3 owner kitchen when
     it loads) for scheduler/throughput/cancel; record scene hash and camera.
  3. In-tree `app/tests/recipes/studio/studio-still-life.z3l` and `/tmp` copies for cheap
     in-process smoke/perf and option A/B; no CLI-process timing as throughput.
  4. Synthetic stress fixtures: 8 point lights + 4 partially hidden windows (reservoir), glass
     caustic + metal (photon), large instanced array (Y48), 1/2/4/8/24 bounces, no-pane vs
     many-pane shadow tests.
- **Settings matrix**: resolutions 320x180, 960x540, 1568x863, 1920x1080; samples 1, 4, 16, 32,
  64, 128; bounces 1, 4, 8, 24; batch targets 8/16/256 ms; denoise off / split / learned; opt-in
  options (reservoir, photon, spectral) only where relevant and always compared with off.
- **Seeds and environment**: fixed seeds/scramble; dev and release profiles reported separately
  (release for throughput, dev for parity with existing probes); same GPU, driver and clean GPU
  (no concurrent tests); 3 runs, report median and spread; include first-run cold compile separately
  from warmed tracer.
- **Metrics**:
  - Time/throughput: prepare/BVH/shader compile ms, first-frame latency, wall per run, samples/s,
    Msample-px/s (W*H*samples/wall), per-batch batches/p50/p95/p99/max, per-sample median/p95,
    cancel latency after one sample, host filter/readback/neural ms, UI frame p95.
  - Memory: uploaded bytes and rebuild counters (Y67), face/node/accumulator/reservoir/photon/neural
    buffer bytes, estimated peak VRAM, per-pixel bytes.
  - Quality: linear and display PSNR/SSIM/RMSE against converged reference at 1/4/16/32/64 spp;
    mean/energy bias (firefly/clamp), noise vs spp slope; tiled-seam and sample-count invariants;
    for approximate temporal/spatial modes add temporal flicker/ghosting, disocclusion error, seam
    and motion-sequence PSNR/SSIM against per-frame converged references.
- **Failure criteria**: any regression in default rendered pixels at fixed seeds unless the
  estimator was intentionally changed and proven equal; bench RMSE above limits; PSNR/SSIM
  regression beyond agreed tolerance; Y70 p95 ≤16 ms at Balanced, cancel ≤50 ms, Y64 no pauses /
  no full-FPS repaint, Y66 latest-wins, Y67 cache counters, Y68/Y69 preview/overlay budgets and
  quality gates all preserved.

## 6. Prioritized roadmap

Priority order by (expected gain / risk / effort), with no default change without owner approval:

1. **Benchmark harness/contract (P0)**: codify the matrix above as ignored in-process probes that
   print machine-readable one-line records and reuse `BenchReport`/`BenchReference`; freeze baseline
   numbers before touching the shader. Exit: baseline recorded on etalon + 4 fixtures + studio.
2. **Default-path specialization (P0)**: pipeline-overridable constants or specialized entry points
   for default RGB (no spectral/reservoir/photon/light-mix branches); byte-identical output; measure
   compile time, register/spill proxy and throughput.
3. **Shadow any-hit + face/node layout (P0/P1)**: any-hit shadow traversal first (low risk, exact
   output), then split geometry/material `GpuFace` and test compressed/wider BVH node layouts on a
   CPU traversal benchmark before GPU work.
4. **Sampling A/B (P1)**: higher-dimensional Sobol, balance vs power MIS, deep-vertex NEE RR, lobe
   probabilities; each independently gated by reference RMSE at fixed spp and tail tests.
5. **Final-target batching / occupancy micro-optimizations (P1)**: sample-in-shader batch loop,
   workgroup shape, tile shape; compare against Y70 targets and cancellation contract.
6. **Denoiser/filter placement (P1)**: measure host à-trous share; optional WGSL filter for large
   plates; keep existing learned residual; any larger model is a separate asset/training task.
7. **Opt-in approximate preview program (P1/P2)**: resolution scaling + edge-aware upscale first,
   then G-buffer temporal reprojection (diffuse/irradiance only, retrace specular/glass/disocclusion),
   then world-space irradiance cache; each independent opt-in mode, never final default; verify
   PSNR/SSIM/time/artifacts/seams/motion.
8. **ReSTIR / path guiding / photon-map upgrade spikes (P2)**: true unbiased ReSTIR DI wedge first
   (32-spp error and cost vs Y29), then path guiding/SD-tree only if profiling shows indirect
   dominance; keep all opt-in until evidence.
9. **Defer/reject**: OIDN/vendor denoisers/upscalers, hardware RT, NeRF cache, f16 accumulation,
   screen-space GI for final.

## 7. ADR recommendations for the owner

Not written as ADR files in this research-only task; recommended decisions:

1. **Defaults stay the current reference path; faster modes are opt-in and benchmarked.** Any
   future optimization that changes the estimator must be proven equal on fixed-seed fixtures before
   becoming a default; approximate modes live only in preview/overlay/opt-in settings (extends the
   Y68/Y69 mode policy).
2. **Next technical investment is the unbiased single-kernel path, not a second backend yet.**
   Specialization, shadow any-hit, face/node layout and sampling A/B are lower risk and measurable;
   a wavefront backend needs a separate owner decision after profiling.
3. **Pure-Rust/WGSL denoising only; no OIDN/native/vendor denoiser or upscaler.** The shipped small
   learned residual and its own training/provenance remain the sanctioned path; larger models need
   their own weights/licence/bench gate.
4. **Temporal reprojection and world-space caches are opt-in preview features, never final.**
   Record the G-buffer contract, the rule that old pixels are not raw radiance, and the required
   PSNR/SSIM/seam/motion evidence plus revision invalidation (Y67) in the ADR that implements them.
5. **Benchmark contract as a gate.** Any future render acceleration lands with baseline/report in
   `docs/performance.md`, fixed fixtures/seeds, PSNR/SSIM/RMSE against converged references, and the
   Y70/Y66/Y68/Y69 budget checks.
