# 0347 — The viewport shades with the final render's light scale and film curve

Date: 2026-12-19
Status: Accepted

## Context

The owner reported the `kitchen-photo` scene washed out in the viewport (`render_preview`,
`z3l viewport` and the live window) while `z3l render` showed its materials and light correctly
(X165). Two measurements found the causes:

- **The offscreen preview dropped every decor picture.** `app/src/preview.rs::draw` called
  `scene_build::evaluate`, whose `FrameMaterials` carried no `PictureSource`, while the window
  and the final render pass the session's library as one. The six EGGER records and the marble and
  tile records have a white base colour and their whole look in the decor, so the preview drew
  them white; the kitchen picture was 64 % clipped pixels before the fix.
- **The viewport was about PI times brighter than the final render.** `crates/render/src/scene.wgsl`
  multiplied albedo by the key irradiance and by each lamp's irradiance directly, while the
  final tracer evaluates the Lambertian lobe as `albedo / PI`; it also encoded linear light with
  `pow(1/2.2)` instead of the final image's ACES filmic fit and sRGB transfer, and a rectangular
  light's centre proxy ignored the face's cosine and one-sidedness.

## Decision

- The offscreen preview evaluates through `evaluate_with` and `FrameMaterials` with the session's
  material library as its `PictureSource`, exactly as the viewport and `z3l render` do.
- The viewport shader uses the same light scale as the final tracer: key and point diffuse light is
  divided by PI, point falloff uses `scene::LIGHT_EXPOSURE`, and a rectangular emitter is shaded
  from the centre of its face with its own normal and one-sided cosine (`CameraUniform` carries the
  frame's first four `Lighting::areas`; the centre proxy point is flagged and skipped).
- Shaded surfaces and source panes pass through the final image's Narkowicz ACES fit and sRGB
  transfer at exposure one, so one linear radiance gives one display value in both paths. The
  existing `Lighting::ambient` stays the viewport's uniform fill — a 32 % white-room environment's
  radiance, standing in for the room's indirect light that a raster viewport cannot trace.
- A headless parity test in `app/src/preview.rs` draws one matte board through the preview path and
  the final tracer with the same camera, sun, environment and size and requires the middle patch
  to agree within 14 of 255 levels per channel; a second test proves a decor picture colours the
  preview picture.

## Consequences

- The kitchen preview's clipped-pixel share falls from 64 % to 0 %, its mean sRGB value from 0.79
  to 0.68; the final render is byte-for-byte unchanged, and with `--global-light --studio 32` its
  mean is 0.664 against the preview's 0.676. The model preview, board swatches and interface shots
  that read the viewport shader change tone once, as the film curve now matches the plate.
- The viewport remains a raster approximation: the ambient fill is not path-traced indirect light,
  and a rectangular light is a centre sample rather than an area sample, so a scene with no global
  light can still read slightly brighter in the viewport than in a plate.
