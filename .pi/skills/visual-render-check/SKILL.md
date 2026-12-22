---
name: visual-render-check
description: "Render a Z3L scene headlessly and judge the resulting image, then open the scene in the editor and capture the real window. Use after editing a scene, changing materials or lights, before reporting a result, or when diagnosing black patches, speckle noise, framing problems or a viewport that looks different from the render."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: visual-render-check
---

# Look at the picture before calling it done

A render or a viewport disagreement is a defect no unit test catches. Use three levels of evidence:
the headless final render, a crop or high-sample re-render for suspected noise, and the real editor
window when the owner is to see it. Staging the look itself is `render-photo-staging`; recipe
mechanics are `headless-recipe-workflow`.

## Prove the scene is not broken first

A render can exit non-zero on a geometry failure now (U190), but old habits and `--only` can still
hide a missing panel. Validate before trusting any PNG:

```sh
target/debug/z3l validate <scene.z3l>
target/debug/z3l query <scene.z3l> diagnostics
target/debug/z3l query <scene.z3l> nodes --missing-material --jsonl
```

`validate` builds every panel, object and instance through the kernel and prints
`N node(s) checked, no geometry failures` on success; a failure names the node id and sentence and
exits nonzero. Fix the scene, not the check.

## Render a scene headlessly

Build the binary first if the source changed, then render the scene:

```sh
cargo build -p app --bin z3l
target/debug/z3l render <scene.z3l> --out <picture.png> --size 1200x825 --samples 64 --studio 35 --camera scene
```

`--camera scene` uses the active authored camera; `--camera fit` frames the whole document and is
the quick diagnostic view. Start at a small size and a few samples (for example 800x550 at 8), then
raise the samples for the final check. Read the PNG; do not assume the command's exit code is a
visual review.

## Exit code, stdout and stderr all count

Capture both streams and the status, and check the output file exists and is a real picture:

```sh
target/debug/z3l render <scene.z3l> --out out.png --size 1200x825 --samples 64 \
  > render.out 2> render.err
echo "exit=$?"
tail -20 render.out render.err
ls -l out.png
```

- A nonzero exit with a sentence on stderr is a failure even if a PNG from an earlier run is still
  on disk; delete stale outputs or write each run to a fresh name.
- Never take `--only <node>` as the sole verification: it frames one subtree's bounds and can show
  a clean picture while a panel elsewhere failed to build. Use `--only` only to inspect one detail
  after the whole-scene validate and render pass.
- `--hide`/`--only` also bypass hidden walls and diagnostic framing; a picture that looks fine
  under them says nothing about the saved scene.

## Read noise correctly

- **Large black/dark noisy patches on a surface**: usually two coplanar faces with opposite normals
  (an old wall panel on cabinet backs, a countertop face exactly on a cabinet top, a wall face on
  another wall). Compare world boxes of panels (`query nodes --jsonl` and `query bounds`) and look
  for a face coordinate shared within 0.05 mm with overlapping area. Remove the duplicate or offset
  the wall/floor/ceiling by about 1 mm.
- **Fine salt-and-pepper speckle on glossy or textured panels**: first raise samples and inspect a
  crop. If it persists, check for a dense normal map or high-frequency procedural roughness on a
  rough specular surface; reduce the variation or the normal strength rather than blaming the
  sampler. A texture's thin grain at a grazing angle is not noise until it changes per frame.
- **Smeared or flat board texture**: render at high samples (256+) with `--no-denoise` to see the
  raw samples; if the grain is wrong rather than noisy, check grain direction and fibre axis
  (`node.decor_direction.set`, material `fibre`).
- **Black line clutter in the viewport but not the final render**: path objects are polylines and do
  not enter the tracer's triangle soup; they still clutter the viewport and the tree, so remove them
  from the document.
- **A wall blocking the view**: visibility is editor state and is not saved; omit camera-side walls
  for a persistent cutaway or place the camera inside the room.
- **A picture with no subject**: `--camera fit` includes lights and every hidden-style helper; an
  authored camera sees what the scene camera sees. Check its eye/target and `fov_y`, and make sure
  `scene.active_camera.set` was dispatched.

## Viewport versus final render parity

Since ADR 0347 the viewport and the final tracer share one light scale and film curve: Lambertian
diffuse is divided by PI, point/area falloff uses `scene::LIGHT_EXPOSURE`, a rectangular light is
shaded from its face with the cosine and one-sidedness, and shaded output passes through the same
ACES fit and sRGB transfer at exposure 1 (`crates/render/src/scene.wgsl`, `crates/scene/src/lib.rs`,
`app/src/scene_build.rs`). The viewport's ambient is still a fixed 32 % white-room fill and its
area lights are centre proxies, so it is an approximation of indirect light, not a path trace.

Run the headless parity probe whenever a change touches the viewport shader, frame lighting or
material composition, or when the owner reports a washed-out, flat or differently coloured viewport:

```sh
cargo test -p app --lib preview::tests::the_viewport_preview_and_the_final_render_agree_on_one_matte_board
cargo test -p app --lib preview::tests::a_materials_decor_picture_reaches_the_offscreen_preview
```

The first draws one matte board through the offscreen preview and the final tracer with the same
camera, sun and environment and requires the middle patch within 14 of 255 levels per channel; the
second proves a decor picture (white base, coloured scan) reaches the preview instead of drawing
white. Both print a skip sentence on a machine with no GPU adapter, so read the output — a skipped
test is not a pass. For a live comparison, render the same scene through both paths at one size
and camera (`z3l viewport <scene.z3l> --out view.png --size 800x550` and `z3l render <scene.z3l>
--out final.png --size 800x550 --samples 64 --camera scene`) and compare the same crop:

- A large global brightness difference means a light-scale or film-curve regression, not a
  material bug; check `crates/render/src/scene.wgsl` against `crates/final/src/bsdf.rs` and ADR 0347.
- A white or flat board in the viewport only is a missing decor source in `app/src/preview.rs`
  (`FrameMaterials` needs the session's `PictureSource`), not a broken scan.
- A difference only in open shadow or under an area light is the documented approximation: the
  viewport uses the 32 % ambient fill and area centre proxies; trust the final render for the look.
- A speckled or black patch present in both paths is geometry or material noise, not parity; follow
  the noise and coplanar checks above.

## Final-render GPU tests: fast gate and heavy opt-in

`crates/final/src/device_tests.rs` splits into two tiers (Y56). Fast correctness tests (small frames,
short sample counts) run in `cargo xtask ci` and `cargo test -p final --lib device_tests`. Heavy tests —
reference benches, converged 512/4096-sample checks, large frames, photon maps, reservoirs, spectral
and dispersion probes — are `#[ignore]`d and run only through the documented opt-in command:

```sh
cargo test -p final --lib -- --ignored --nocapture
```

Run the heavy tier when you touch the tracer, shader, photon map, reservoir, denoiser, spectral mode,
bench thresholds or before changing a stored reference; `docs/performance.md` §1.10 names every test
in both tiers and records the timings. A machine with no GPU adapter prints a skip sentence — read the
output, since a skipped test is not a pass.

## Inspect a suspect area without rewriting the scene

Crop and high-sample checks while the batch/crop render (U192) is not built: render a small
whole-scene frame, then crop the region offline (ImageMagick `convert out.png -crop WxH+X+Y
crop.png` or a scratch script) or re-render at 256–1024 samples for noise. Do experiments on a
scratch copy. To isolate one top-level group, delete the other root children with one
`node.delete.many` recipe and render the copy at small size with `--camera fit`. Combine several
isolated renders into a contact sheet offline to identify which group is the fridge, the chairs, the
sink, the garbage or the noise source. Never delete suspicious objects from the owner's file while
diagnosing.

## Open the real window and capture it

On a Wayland session use `grim <file>` after starting the editor on the scene; on X11 use
`screencapture`-free tools such as ImageMagick `import -window root`. Wait a few seconds for the
scene to build and the first frame to paint, then read the screenshot. Check the scene tree, the
viewport materials, the camera framing and the status bar, and leave the editor open on the scene
when the owner asked to see it.

Do not kill or cover another person's window; if the scene has a lot of nodes the first frame can
take a moment. A viewport that uses flat viewport shading can differ from the tracer's glossy
result; say which one you looked at.
