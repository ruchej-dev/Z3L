# 0420 — Lobe bounce budgets and an indirect clamp match the reference profile

Date: 2026-12-25
Status: Accepted; amends 0344 (default depth and clamp)

## Context

The Y82 parity profile compared Z3L's single 24-bounce limit and optional total sample clamp with
the reference Cycles setup: 12 max / 6 diffuse / 8 glossy / 12 transmission bounces and clamp
indirect 10. The shader had one total counter and one ceiling on the total, direct and indirect
sums. The reference clamp is an indirect-light firefly guard: it must cut rare indirect spikes
without clipping a genuine direct highlight or lowering sub-threshold energy and colour.

## Decision

- **Four bounce budgets travel in one uniform word.** `final::Settings` holds total, diffuse,
  glossy and transmission bounces (defaults 12, 6, 8 and 12: `DEFAULT_BOUNCES`,
  `DEFAULT_DIFFUSE_BOUNCES`, `DEFAULT_GLOSSY_BOUNCES`, `DEFAULT_TRANSMISSION_BOUNCES`), exposed as
  `with_bounces` and the three lobe setters, CLI flags `--bounces`, `--diffuse-bounces`,
  `--glossy-bounces`, `--transmission-bounces` and sweep/manifest keys. The shader classifies each
  scatter's lobe (`Scatter::lobe`: 0 diffuse, 1 glossy, 2 transmission, with sheen/subsurface on the
  diffuse side and coat/completion/dielectric on the glossy side) and ends a path when any budget
  reaches its limit. `Quality` packs them into `Uniform::budget.xyz`.
- **The indirect clamp is a separate ceiling, default 10 linear.** `Settings::with_indirect_clamp`
  accepts 0 (off) to `MAX_SAMPLE_CLAMP` (default `DEFAULT_INDIRECT_CLAMP = 10`), carried in
  `Uniform::budget.w`; the shader clamps the indirect sum only, leaves the direct sum whole, and
  commits `radiance = clamp(direct + clamped indirect, total ceiling)`. The existing total sample
  clamp (`with_sample_clamp`, default off) and the tracer's own 1e6 overflow ceiling stay.
- **Metadata version 5 records the new parameters.** The canonical saved-picture block adds
  `diffuse_bounces`, `glossy_bounces`, `transmission_bounces` and `indirect_clamp` after `bounces`;
  version-4 records are refused by name under the pre-1.0 format rule (ADR 0096).
- **Defaults move to the reference profile.** `DEFAULT_BOUNCES` is 12 (was 24), the render place's
  Good/Final presets and initial bounce count follow it, and the parity manifest states the split
  and indirect clamp explicitly. Default `sample_clamp` stays 0; indirect clamp defaults to 10.

## Consequences

- Paths in a white-room interior lose the >6-diffuse tail: the 1920×1080 etalon parity frame at 16
  spp reads 78.31 mean 8-bit luminance against 85.85 before the change, a 9 % drop that is the
  bounce budget moving to the reference profile; the indirect clamp changes that mean by 0.002
  (none at this sample count). A below-threshold diffuse plate under a uniform environment keeps
  albedo × environment in all channels; a 100-linear environment is cut to 10 by the default clamp.
- The default 12/6/8/12 path is about half the trace time of the old 24/24/24/24 path on the same
  RTX 5060 Ti RT benchmark (32 spp 1920×1080 trace 7.19 s vs 14.78 s; wall 7.82 s vs 15.38 s).
- On the etalon parity frame at 32 spp with denoise, the bright-speck count moved 372→395 and the
  640×360 raw frame 2191→1906; the dedicated indirect-clamp test proves the ceiling suppresses a
  sample above 10 while the scene itself is mostly below it.

## Ruled out

- Reusing the total sample clamp as the indirect clamp: it would clip direct highlights and alter
  the ADR 0344 control's meaning.
- Clamping per feature channel or per bounce inside the loop: the reference clamps the indirect
  sample radiance, and per-bounce clamping would need a different unbiasedness argument.
- Keeping the old Watch defaults while changing only job defaults: GPU probes and tests construct
  `Watch::new` directly and would measure a path different from the shipped default.
