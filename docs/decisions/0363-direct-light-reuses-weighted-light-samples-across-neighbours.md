# 0363. Direct light reuses weighted light samples across neighbour pixels

- Status: Accepted; follows [0250](0250-the-render-place-is-a-picture-with-a-rail.md), [0345](0345-a-portal-is-an-aperture-that-samples-a-window-light.md), [0348](0348-a-photon-map-gathers-diffuse-indirect-light.md)
- Date: 2026-12-19

## Context

A vertex's direct light is one point light and one rectangular light per sample, so a pixel draws a
single light per sample: several lamps and a partly hidden window stay noisy at 32 samples, and the
denoiser only hides it. ReSTIR-style reservoir reuse (Talbot 2005, Bitterli 2020) shares light
samples across neighbour pixels to lower the variance without post-filtering. The tracer's compute
stage already spends the WebGPU default of eight storage buffers per stage (six in the frame group,
two in the image group), so a reservoir has no new binding to live in.

## Decision

- **The reuse is opt-in per render, off by default.** `Settings::with_reservoir(bool)` (off),
  `with_reservoir_lights(u32)` (1..=16 fresh candidates per vertex per sample, default 1) and the
  CLI flags `--reservoir` and `--reservoir-lights <n>` on `render` and `render-batch`, plus the
  batch manifest / sweep keys. Hostile counts are named `FinalError::ReservoirLights`; the per-pixel
  storage is capped at 1.5 GiB (`MAX_RESERVOIR_BYTES`, `FinalError::ReservoirMemory`, counted
  `pixels × 128`), checked before any buffer is allocated. A light mix cannot share the run
  (`FinalError::ReservoirIncompatible`) because its per-light channels have no reservoir lane.
- **The two reservoir vertices are the primary and the first secondary vertex** (`bounce = 0` and
  `1`). Deeper vertices keep the tracer's old independent light draws. At a reservoir vertex the
  point and rectangular light terms of `direct_light` are skipped and the reservoir's direct term
  replaces them; the key light, emitting faces and environment keep their own terms.
- **The reservoir is a pool of weighted light samples.** Every candidate is drawn from one
  pixel-independent light distribution: a class (point or rectangular) by the class share of its
  emitted power, a light inside the class by the existing alias table, and for a rectangle a uniform
  point on its face. Rectangles are sampled uniformly over their face when the reservoir is on, not
  through a portal; the BSDF-hit MIS branch uses the same class-scaled area density for the previous
  reservoir vertex. A vertex's pool holds its own fresh candidates (`reservoir_lights`) plus the
  eight neighbour pixels' stored source samples from the previous sample. Every candidate is
  evaluated at the current vertex — direction, BSDF, occlusion retraced, source weight — and the
  reservoir's result is the mean of their target/source contributions. Carrying **source samples**
  rather than the resampled choice keeps the reuse unbiased where visibility changes: a neighbour's
  chosen sample has no support on a light occluded at the neighbour's vertex and cannot estimate it
  at the current one.
- **MIS stays the source-pdf partition.** The target of a rectangular light is its contribution
  times `balance(p_source, p_bsdf)`, where `p_source` is the class share times the light's share
  times the area density; a BSDF ray that hits a rectangular light at a reservoir vertex is weighed
  with `balance(p_bsdf, p_source)`. The two sum to one pointwise. A point light is a delta and keeps
  weight one; a diffuse surface under the photon map ends on the vertex (`direct_only`) and keeps
  weight one too.
- **Storage and determinism.** The reservoir records share the existing `light_mix` buffer (group 1,
  binding 1) after the light-mix prefix: per pixel, two halves (double buffered by `sample & 1`) and
  four `vec4` words carrying up to five source samples (light word + face uv), 128 bytes per pixel.
  A dispatch reads only the previous sample's half. Fresh draws take the Sobol dimensions for the
  first candidate and hashed seeds for the extra ones, the neighbour order is fixed, and the seeds
  come from the full-frame pixel, sample and bounce, so output is deterministic. A record starts
  zeroed and word zero means "no sample" (a point light carries its index plus one), so an empty
  buffer contributes nothing.
- **No window control yet**, following the photon map's prototype precedent (Y26): the switch is in
  `final::Settings` and the CLI. The Render place passes its settings with the reservoir off.

## Measurement

- **In-tree device fixture** (`crates/final/src/device_tests.rs`
  `a_reservoir_cleans_many_lights_and_a_partly_hidden_window_at_thirty_two_samples`: a broad matte
  floor, eight ceiling lamps and four ceiling windows each half hidden by a board, 48×36, 24
  bounces): against a 512-sample reference the raw relative error at 32 samples falls from 0.09167
  with the switch off to 0.06127 with the default settings (one fresh candidate plus the eight
  neighbours' source samples), 33 % lower; the mean luminance is 0.03963 against the reference
  0.03967. A second render with the same settings is bit-for-bit equal.
- **Switch off and caps:** the off picture is unchanged by the light-count settings and is
  byte-identical to the tracer without the feature; a dark frame with the switch on equals the
  switch-off picture; hostile light counts (0, 17, `u32::MAX`) and a 16-megapixel request are named
  refusals; a light mix with a reservoir is refused by name.

## Limits recorded

- Rectangles are sampled uniformly over their face when the reservoir is on, no portal strategy;
  a portal still improves the switch-off path and an occluded window keeps some variance through the
  spatial pool.
- The record carries up to five source samples per pixel and half; `reservoir_lights` above five
  still evaluates the extra fresh candidates at the current vertex but does not share them with
  neighbours.
- Reservoir vertices cost up to `reservoir_lights + 8 × min(reservoir_lights, 5)` candidate
  evaluations (one shadow ray each) at each of the two depths; the default is nine per vertex.
- The window has no switch yet (CLI and `Settings` only); the primary checkout records that debt
  after merge.
