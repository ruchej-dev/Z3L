# 0329. A procedural emboss generates one normal-and-roughness map from the record

- Status: Accepted; implements ADR 0320 and ADR 0324 for Y19
- Date: 2026-12-18

## Context

ADR 0320 and ADR 0324 decided that a board's relief is procedural and shipped as built-in
EGGER-like presets with editable raw settings, and the Python prototype in `target/design/emboss/`
(`docs/design/emboss.md`) proved the algorithm. The material record had no emboss descriptor, and
the tracer read only a decor luminance bump, authoring normal-map pictures and five procedural
roughness-noise patterns.

## Decision

- **A Surface record carries an optional `emboss` descriptor.** `materials::Emboss` holds a `kind`
  (a built-in `EmbossPreset` — `pg`, `hg`, `pm`, `sm`, `st2`, `st15`, `st9`, `st10`, `st12`, `st22`,
  `st28`, `st29`, `st38`, `st37`, `st33`, `st36` — or a `Custom` row of raw generator settings), a
  tile `scale` (10 mm..2 m), a physical relief `depth` (0..2 mm), a `grain_angle` (`0..<360°`), a
  `seed`, a ridge `roughness` `0..1` and a ridge-to-valley `contrast` `0..1`. A Light refuses an
  emboss: it emits and does not shade.
- **The generator is our own pure function in `materials::emboss`.** It produces one square
  `MAP_SIDE` (256) tile: a periodic height field (spectral noise via a radix-2 FFT on white noise,
  stream-function wood figure with bands, fine lines, breaks, knots and valleys, brushed fibre,
  aligned pores, cracks, knot dents, micro grain and pebble), normalised to unit peak, rotated by
  `grain_angle`, and turned into an RGBA map — RGB the tangent-space normal encoded `0.5 + 0.5·n`
  with physical slope `depth / scale` and a 1.75 gain, A the roughness `roughness + contrast ·
  valley + noise`. It is deterministic from the descriptor and takes no file, clock or GPU.
- **The settings' lengths are measured on a 240 mm reference tile.** The generator is scale-free in
  tile units — a preset looks the same at any `scale` — and a feature's physical size is its
  setting times `scale / 240 mm`; the normal slope is `depth / scale`, so a deeper record tilts the
  normal more and a wider tile tilts it less.
- **The map reaches the tracer as a picture with its own tile coordinate.** `scene::EmbossMap`
  (`id`, `image`, `covers`) rides on the drawable next to the decor; the soup flattens its own UV
  coordinate per corner (`local planar/box projection / covers`); `GpuFace` gains the emboss
  coordinate (two `vec4`s, 288 → 320 bytes) and the map's picture index takes the spare `decor.w`.
  The shader builds a tangent frame from the emboss UVs, tilts the shading normal by the map's
  RGB, and replaces the scalar roughness with the map's alpha wherever the roughness is read.
- **The frame cache is per material revision.** `scene::Decors` caches one generated map per
  record and clears it when the library generation moves (`Decors::follow`), so a rebuild of the
  same library generates nothing and a material revision generates a new map. The preview
  (`app/src/material_preview.rs`) generates the same map from the same descriptor and attaches it
  to the swatch shapes.
- **Library schema 10** adds the optional `emboss` block to a record; an explicit upgrade of a
  schema-9 or older library keeps the old file byte for byte as `library.json.v<old>.bak` (ADR
  0306).

## Consequences

- Every descriptor field and every custom setting changes the generated map; the tests check each
  preset's class (a flat film's peel, a grain's elongation, sparse pores, cracks, a knot's local
  mark), tileability and determinism, and that kind, depth, scale, grain angle, seed and contrast
  move the traced preview picture.
- Built-in presets are the design table's initial calibration (`docs/design/emboss.md`); the owner
  reviews the previews and finishes the numbers together.
- The inspector's Emboss card (preset picker, depth, scale, angle, seed, roughness, contrast and
  the custom row's settings) is U201.

## Related

- [0320](0320-a-procedural-emboss-derives-height-normal-and-roughness.md) — the generator and
  normal/roughness derivation.
- [0324](0324-procedural-emboss-presets-are-built-in-and-calibrated-on-the-owners-references.md) —
  the built-in presets and calibration.
- [0306](0306-a-workshop-material-library-upgrades-explicitly.md) — explicit upgrades and backups.
- [0328](0328-a-light-asset-carries-its-emission-controls-and-an-emitting-face-is-a-light-source.md)
  — schema 9, the previous bump.
