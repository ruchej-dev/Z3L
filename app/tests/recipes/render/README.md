# Final-render parity benchmark (Y82)

The measured comparison baseline is one scene and one settings profile, so a speed or quality
change names what moved. `etalon-parity.jsonl` derives the parity scene from the owner's kitchen
etalon by deleting `Sun key` (123) and `Ceiling fill` (125), mirroring the Blender copy whose live
scene also dropped them and whose world is black (so `global_light` is off and `studio` is 0):

```sh
cp <owner-etalon.z3l> work/etalon.z3l
target/debug/z3l run work/etalon.z3l --commands app/tests/recipes/render/etalon-parity.jsonl \
  --out work/etalon-parity.z3l --dry-run
target/debug/z3l run work/etalon.z3l --commands app/tests/recipes/render/etalon-parity.jsonl \
  --out work/etalon-parity.z3l
```

`parity.json` fixes the shared frame and settings: 1920x1080, 512 samples, 12 total / 6 diffuse /
8 glossy / 12 transmission bounces, indirect clamp 10, total sample clamp off, exposure 1.0, scene
camera, no global light or studio, denoise and retirement on. Pass the sample
list on the command line so the same profile can be swept for scaling:

```sh
target/debug/z3l render-batch work/etalon-parity.z3l --out work/bench \
  --manifest app/tests/recipes/render/parity.json --sweep samples=64,128
```

The Blender side of the comparison used 1920x1080, 512 max / 6 diffuse samples, clamp indirect 10,
ACES 1.3 and OIDN. Y88 lands the 12 max / 6 diffuse / 8 glossy / 12 transmission bounce split and
the default indirect clamp 10; the remaining look differences are Narkowicz ACES filmic and our own
denoiser. Each
`variant-NNN.png` carries its own render metadata, and each variant's `metadata.json` entry carries
a `timing` object (wall, process CPU on Linux, GPU batch total, samples/s, build/trace/denoise
phases and batch percentiles).

## Light-parity baseline and gate (Y95)

`light-parity.z3l` is the self-contained light-parity fixture: an interior room with a floor, four
wall segments around a window opening, a ceiling, a table, a pillar, a brass cylinder and a camera,
plus exactly three authored lights — a sun, one point lamp and one rectangular area window (a spot
joins later). `light-parity.jsonl` builds the scene from `../empty-scene.z3l` in one batch, so the
fixture's numbers and names are readable as steps:

```sh
XDG_CONFIG_HOME=$(mktemp -d) target/debug/z3l run app/tests/recipes/empty-scene.z3l \
  --commands app/tests/recipes/render/light-parity.jsonl \
  --out app/tests/recipes/render/light-parity.z3l
```

Running it under the shared parity profile and the frozen 512 samples is the T0 gate command:

```sh
XDG_CONFIG_HOME=$(mktemp -d) target/debug/z3l render-batch app/tests/recipes/render/light-parity.z3l \
  --out work/light-parity --manifest app/tests/recipes/render/parity.json --sweep samples=512
```

`light-parity-reference.png` is the frozen 1920x1080 512-sample picture of that command (the
converged reference of this profile); `light-parity-gate.json` stores the `rmse_limit` (0.002
normalised sRGB channel RMSE, 0.51 code value) and the frozen numbers measured 2026-12-26 on the
NVIDIA GeForce RTX 5060 Ti (Vulkan 620.85.02, dev profile, `gpu-rt` backend): trace throughput
30 890 330 samples/s, the 90 % floor 27 801 297 samples/s, wall rate 29 107 364 samples/s at
36.475 s wall, build 1371.7 ms, trace 34 369.4 ms and denoise 703.5 ms. The gate is also a runnable
check:

```sh
cargo test -p app --bin z3l the_light_parity_fixture_has_sun_point_area_and_the_frozen_gate
cargo test -p app --bin z3l the_light_parity_baseline_holds_its_quality_and_throughput -- --ignored --nocapture
```

The first test reads the fixture, profile, reference and gate record without opening a device; the
second (ignored, about 50 s on the frozen GPU) renders the fixture, asserts RMSE at or below the
stored limit and asserts the measured trace-phase rate is at least 90 % of the frozen trace rate.
The gate rule every later light task uses is: quality within the stored limits, throughput not
below 90 % of the frozen samples/s on the same fixture and profile, and byte-identical output for
fixtures that only use legacy settings (the byte-identity tests in `crates/final/src/device_tests.rs`).
`docs/performance.md` §1.37 holds the frozen numbers and the two-run repeatability measurement.
