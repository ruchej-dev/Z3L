# Exposure, studio and noise

The render command exposes four controls that shape the picture alongside the lights: `--exposure`,
`--studio`, `--samples` and `--no-denoise`. Treat them as a photographic exposure triangle for the
look, and change one at a time.

## The flags

```sh
target/debug/z3l render <scene.z3l> --out <png> \
  --size 1600x1200 --samples 1024 --studio 9 --exposure 0.94 --camera scene
```

- `--size <w>x<h>` — pixels; default `1920x1080`. Draft at `800x550` or `480x360`, final at
  `1600x1200` or larger.
- `--samples <n>` — samples per pixel; default `4` is a draft, `256` is a catalogue plate, the
  kitchen final used `1024`.
- `--exposure <stops>` — exposure applied before the filmic curve; default `1.0` (one stop).
  Lower values darken; raise for a bright airy interior.
- `--studio <percent>` — the studio behind the scene as a percentage of a white room; `0..100`,
  default `30` (the near-black background renders have always had). Higher values lift shadows and
  the background, lower values deepen contrast.
- `--no-denoise` — write the samples' own average with no filter; grainier, but a board's texture
  stays as sharp as the sample count allows.
- `--camera scene|fit` — see `references/camera-lens.md`.
- `--only <node>` / `--hide <node>` — isolate or omit a subtree; diagnostic only, not a
  verification of the whole scene.

## Balancing the picture

- **Studio versus lights**: the studio is an ambient white-room contribution behind the scene. If
  the interior is too dark, raise exposure or light power first and only then the studio; a high
  studio flattens contrast and washes the key out.
- **Exposure versus highlights**: the filmic curve rolls off highlights, but a white board at high
  exposure loses its grain. Check the brightest board and the darkest shadow; the kitchen settled
  at `--studio 9 --exposure 0.94` against a strong window/sun rig.
- **Warm/cool**: practicals are warm (`[1, 0.88, 0.72]`), window is cool (`[0.95, 0.97, 1.0]`), key
  sun slightly warm. Do not fix a colour cast with exposure — fix the light colour.
- **Denoise and samples**: default denoise hides sample noise at low counts but can smear fine
  decor grain. Judge the final at high samples with default denoise; when a texture looks flat,
  render a crop or the same small frame with `--samples 256 --no-denoise` to see whether the grain is
  in the tracer or in the denoiser.

## Order of work

1. Compose with `--size 800x550 --samples 8`; adjust camera and lights until the silhouette and
   shadow direction are right.
2. Sweep `--exposure` and `--studio` in a few small renders (one change per file); pick the pair
   that keeps both board grain and shadow detail.
3. Re-render the chosen look at `--samples 256` to inspect noise and `--no-denoise` if grain is
   suspect.
4. Only then render the final at the target size and high `--samples`; keep the exact command line
   and the scene file that produced it.

Noise in a render is not automatically a sampler problem: coplanar faces make large black noisy
patches, dense normal maps make salt-and-pepper speckle. Diagnose those with
`.pi/skills/visual-render-check/SKILL.md` before raising samples.

## Checklist

- [ ] Draft renders used a small size and few samples.
- [ ] The final command names `--camera scene`, the size, samples, studio and exposure explicitly.
- [ ] The final PNG was opened and looked at, not only checked for exit code zero.
- [ ] The exact final command, scene path and PNG path are recorded in the session note.
