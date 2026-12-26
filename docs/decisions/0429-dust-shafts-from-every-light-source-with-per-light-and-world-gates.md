# 0429. Dust shafts come from every light source, with per-light and world gates and persisted volume settings

- Status: Accepted; supersedes the extension-point clause of [0412](0412-dust-light-shafts-replace-the-global-fog-veil.md)
- Date: 2026-12-26

## Context

Y76/ADR 0412 made the dust medium realistic but deliberately limited its direct-light sources to
the key/sun, the physical-sky sun and point lamps. The owner's 2026-12-25 report asked for shafts
from a window like `sun_windows.jpg`, and for a Blender-Cycles-like per-light Volume Scatter switch
so a light can illuminate surfaces without spending rays in dust. The Render place's volume
controls also lived only in the live place and vanished on restart, and the dust was OFF by
default with no world switch for emitting faces or environments.

## Decision

- **Every light class scatters single light into dust.** Besides the key/sun, additional suns, the
  sky sun and point/spot lamps, both CPU and GPU final tracers now evaluate rectangular area
  lights/windows, emissive faces (`Light` materials), the physical sky dome, HDRI environment maps
  and the uniform studio environment, all through the existing glass-aware `visibility` traversal
  so walls block and glass tints the shaft. The sky sun and sky dome are separate terms and an
  environment map replaces the analytic sky; no source is counted twice.
- **Sampling mirrors between CPU and GPU.** Area lights draw one active rectangle uniformly and
  sample its face (solid-angle density); emitting faces draw one face by emitted-power alias and
  sample its triangle (the surface `emitter_pdf` density); the sky dome draws a cosine-weighted
  upper-hemisphere direction; an HDRI uses the existing equirectangular alias table; the uniform
  environment draws one uniform-sphere direction. Each uses dedicated Sobol pairs derived from the
  volume seed so both backends share the same sequence.
- **Per-light gate.** `LightNode`/`LightSpec` gain `volume_scatter: bool` (default `true`, wire
  default `true`), edited by the existing `light.create`/`light.params.set` commands and the light
  card's *Volume scatter* / *Лучи в пыли* checkbox in one undo entry. The scene builder maps
  `volume_scatter = false` to a zero `volume_factor` in `scene::Lighting`, so surface lighting is
  untouched while every dust path skips the light.
- **World gates.** `final::Volume` carries `emitters` and `environment` booleans (default `true`)
  packed into the previously unused `w` lanes of `volume_color` and `volume_shape`; the Render
  place's Volume section exposes them as *Emitting faces in dust* and *Environment in dust*.
- **Persisted volume settings.** The Render place's volume fields (enabled, density, colour,
  brightness, anisotropy, noise scale, band depth, falloff, emitter gate, environment gate) live
  in workspace settings as `RenderVolumeSettings`; the shell copies them into new places/panes and
  writes changes back atomically, so they survive restarts and apply across scenes.
- **Schema 67.** Adding `volume_scatter` to a light bumps `Project::CURRENT_SCHEMA_VERSION` to 67
  under ADR 0096; the single golden scene, recipe scenes, part documents, studio still life and
  light-parity fixture are regenerated for schema 67 with no old loader.
- **OFF and zero density remain byte-identical**, and a volume whose every source is gated off is
  byte-identical to volume off. Spectral transport still refuses a volume by name.

## Consequences

- A window, a light material, an HDRI or a studio environment now produces dust shafts when the
  volume is on; a maker can turn one authored light's contribution off without dimming its surface
  light.
- A scene with no area/emitter/environment pays only the cheap branch predicates; the previous
  key/sun/point volume path is unchanged. Each active new source adds one sampled shadow
  evaluation per camera sample.
- CPU tests cover all new source classes, their gates and off identity; the opt-in GPU test
  compares CPU and GPU dust sources and gates. The light-parity fixture's picture is unchanged
  because its volume stays off.
- Finite-size volume sampling (sun cone, lamp sphere), portals in volume, multiple scattering and
  volume denoising remain open debt.
