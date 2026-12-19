# 0356. A light mix keeps one channel per scene light and recomposes without tracing

- Status: Accepted; follows [0250](0250-the-render-place-is-a-picture-with-a-rail.md), [0334](0334-the-look-is-a-curve-glare-and-lens-on-the-kept-radiance.md) and [0336](0336-a-time-budget-splits-direct-and-indirect-light-and-stops-on-its-limit.md)
- Date: 2026-12-19

## Context

The owner asked for Maxwell Multilight / Corona LightMix behaviour: once a render exists, the
maker switches which scene lights contribute and can change a light's strength and colour without
tracing again. The integrator summed every light into one pixel accumulator, so a light checkbox
meant a new render, and the scene's lights and their session visibility were the only switch the
Render place had.

The constraint that shapes this: the tracer's compute stage already spends all eight storage
buffers a default adapter allows (seven in the frame's group: faces, nodes, Sobol, energy, decor
data, photon grid, emitters; one accumulator in the second group), and the per-light picture must
stay linear and exact enough to recombine at interactive cost.

## Decision

- **The mix is opt-in per render, off by default.** `Settings::with_light_mix(bool)` and the
  `Light mix` tick in the Scene lights card mark the next run; with it off the shader takes the
  unchanged path and the picture is byte-identical. With it on, the run keeps channel zero as the
  world (the built-in key, studio, HDRI/sky, emitting faces and any unnamed light) and one channel
  per named live scene light: the authored key, live non-proxy point lights and live rectangles,
  in frame order (the shell maps lighting slots to node ids as plain `u64` in `final::LightIds`,
  so `final` still never depends on `model`).
- **Channels are per-sample contributions tagged by source.** The `DirectLight` struct keeps the
  key, point, area, emitting-face and environment terms apart in the same addition order, and
  every termination hit (area face, emitted face, environment) and the photon gather adds to its
  source's channel. The Sobol and energy tables merge into one static `tables` binding so the mix
  buffer has a slot; the mix buffer is one `vec4` per pixel per channel (`world + 1..K`).
- **Caps are named refusals before allocation.** At most `MAX_LIGHT_MIX_LIGHTS = 8` scene lights
  (`LightMixTooMany`) and at most `MAX_LIGHT_MIX_BYTES = 1.5 GiB` for the kept per-light pictures
  (`LightMixMemory`, `pixels × (channels × 28 + 44)`: device `vec4` plus host linear triple per
  channel, plus guide/variance/count). Photon map, a time budget and the learned denoiser have no
  per-light channel and are refused with `LightMixIncompatible` by name.
- **The shell recomputes; it never writes a light.** `final::Pictures::with_mix` takes absolute
  per-light linear factors (`MixFactor { id, scale }`), recomposes the raw linear picture and
  re-filters it with the run's kept guide and the kept variance scaled by the recombined mean's
  share per channel. The mean is exact; the variance is a documented approximation for the
  filter's blend and edge weights. `[1,1,1]` for every light returns the run's all-on pair byte
  for byte. A light's contribution is linear in its emitted radiance, so a factor is a strength
  multiplier times a per-channel colour ratio; a channel the lamp did not emit at all has no
  traced contribution to scale and needs a trace.
- **The Render place's Scene lights rows edit the kept mix.** Once a mixed picture is kept, a
  light row's switch toggles its channel and a shared `Scrub` (0..=400 %) plus a linear RGB well
  scale it; the changes go to the shell's `RenderPlace` state and call
  `Pictures::with_mix`, updating the shown and saved picture with no run, no worker thread and no
  new trace tree. The scene's lights, the session visibility flags and the document revision stay
  untouched; moving a light still re-renders because geometry and positions are traced. A new
  plain run clears the kept mix.

## Consequences

- A mixed 48 × 36 × 192-sample kitchen test measures the switched-off picture at 0.56 % raw /
  0.49 % filtered relative RMSE against a render with that light removed, and a strength/colour
  change at 0.69 % / 0.84 %; the Render place test measures 1.47 % at 96 samples. The mix-off and
  all-on pictures match the all-on render byte for byte.
- Memory is the cost: a 1080p picture with eight named lights plus the world is about 845 MB by
  the cap's arithmetic, which is why the mix is opt-in and refused past the cap. Re-filtering a
  full plate happens on the UI thread when a row changes.
- The interactive recomposition is exact only in the mean; colour and strength changes are
  unbiased with the old sampling distribution, so their noise differs from a fresh trace of the
  new light (measured within the tolerances above). A zero emission channel cannot be added
  without tracing.
- The CLI has no mix flag yet; the switch is the render request's, the Render place and the
  assistant can reach it through the same `Settings` and the `Pictures` API.
