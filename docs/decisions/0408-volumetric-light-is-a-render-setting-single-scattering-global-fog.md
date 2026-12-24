# 0408. Volumetric light is a render setting: single-scattering global fog

- Status: Superseded by [0412](0412-dust-light-shafts-replace-the-global-fog-veil.md)
- Date: 2026-12-23

## Context

The final render is a path tracer with glass Fresnel/absorption (Y37) and no participating medium,
so a maker cannot see light shafts through a window or a lamp glow in haze. The owner approved a
first version that is simple and cheap in render time but structured to grow: one global fog/haze
volume, single scattering from the sun/key and point lamps, a fixed cheap deterministic sample
along the camera ray, no heavy multi-scattering, and Render page controls off by default. The
owner also fixed eight decisions: render setting only (no `.z3l` schema change), global homogeneous
medium capped at 100 m, defaults density 0.05 1/m, white colour, brightness 1, anisotropy 0, four
steps and off by default, sun/key plus point lamps only, refuse spectral with a readable message,
cost budget ≤25 % final / ≤20 % preview/overlay, Setup-only controls, and an ADR with the change.

## Decision

- **Render setting only.** `final::volume::Volume` lives beside the render's other look switches
  (`final::job::Settings`, `Settings::with_volume`, validation by `FinalError::Volume`), and the
  Render place holds the page fields. It is not document data, adds no schema bump, no command and
  no undo entry; the default is OFF and an off volume is byte-for-byte the old picture.
- **Simple global model.** Extinction `density` in `1/m`, linear RGB scattering albedo `color`,
  artistic in-scatter `brightness` multiplier and Henyey–Greenstein `anisotropy` in `-0.9..=0.9`.
  The medium is homogeneous and infinite, integrating only the first `100 000 mm` (100 m) of the
  camera ray; single scattering only, no height falloff, bounded box, multiple scattering or
  volume denoise in this version. **Units (Y75):** the setting, validation ranges and uniform keep
  extinction in `1/m`, while all path lengths are millimetres; the shader volume block and the CPU
  helpers in `crates/final/src/volume.rs` convert extinction once to `1/mm` before multiplying by a
  millimetre distance. At the default `0.05 1/m` over a 3000 mm room the optical depth is 0.15,
  transmittance is `exp(-0.15) ≈ 0.8607` and single scattering contributes about 14 % — a light
  haze, not an opaque wall.
- **Lights.** Direct light comes from the key/sun (and physical-sky sun when active) and point
  lamps, with inverse-square falloff, IES and `LIGHT_EXPOSURE` matching surface light. Shadow
  transmittance reuses the existing glass-aware `visibility` traversal, so Fresnel and
  Beer–Lambert absorption through a tinted pane attenuate the shaft and an opaque wall blocks it.
  Area/rectangular emitters, emitting faces and the environment/sky dome are extension points for
  a later task.
- **Cheap deterministic sampling.** Four fixed stratified steps per camera sample, analytic
  homogeneous transmittance weight over each step, jitter from the existing scrambled sampler on
  dedicated seeds, one sampled point light per step by the existing alias table, and the existing
  sample ceiling as the only clamp. No new storage binding: two `vec4` words in the uniform
  (`volume`, `volume_color`) reach the WGSL integrator; the shader branch is skipped when the
  volume is off or there is no sun/sky/point light.
- **Compatibility.** `spectral` + volume is refused by name as `SpectralIncompatible` because the
  volume MVP is RGB; light mix puts volume radiance in the world channel; Y64–Y73 scheduling,
  persistent worker, Y67 scene cache, adaptive preview, fast overlay and UI behaviour stay as they
  were. The render page shows a collapsible **Volume** section at the end of Setup's Light card
  (EN/RU, default OFF, fields hidden until on, anisotropy under collapsed Advanced), uses the
  shared scrub/colour widgets and marks kept pictures Out of date through `RenderInputs`.
- **Cost and tests.** CPU math tests cover validation, Beer–Lambert/step-weight identity, HG
  normalization, an analytic slab, room-scale millimetre maths with extinction in `1/m`
  (0.05 `1/m` over 3000 mm → transmittance ≈ 0.8607 and ~14 % single scattering) and off/zero
  identity; GPU opt-in tests cover off/zero-density identity, glass attenuation, opaque blocking,
  point-lamp glow, anisotropy and a cost probe with the budget assertions. Measured on the dev
  profile (RTX 5060 Ti, interior + sun + point, 4 spp): preview 140.8 → 156.1 ms (+10.9 %) and
  final 960×540 469.8 → 526.7 ms (+12.1 %), recorded in
  `docs/performance.md` §1.20. UI shots render both themes and languages.

## Consequences

- A maker can enable haze and light shafts from Render Setup without changing the scene file; the
  setting is session/render state and resets with the place, as approved.
- The volume module documents the future seams (height falloff, bounded volume box, multiple
  scattering, denoise) without dead fields; `plan/debt.md` records the unimplemented light sources
  and extensions.
- A spectral volume, local/bounded volumes and a saved per-scene fog remain future decisions.

## Related

- [0401](0401-the-render-screen-separates-setup-from-adjust-with-one-preset-system.md) — Setup/Adjust split.
- [0396](0396-render-batch-targets-follow-the-mode-and-tiles-partition-each-band-evenly.md) — preview/final batch targets.
- [0399](0399-task-scoped-changed-gate-and-opt-in-gpu-tests.md) — opt-in GPU tests and changed gate.
