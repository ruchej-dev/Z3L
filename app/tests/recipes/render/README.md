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
