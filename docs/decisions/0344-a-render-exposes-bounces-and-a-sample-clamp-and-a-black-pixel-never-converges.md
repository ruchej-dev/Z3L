# 0344 — A render exposes bounces and a sample clamp, a selection hides its light, and a black pixel is never converged

Date: 2026-12-19
Status: Accepted

## Context

The owner tested one window light moved behind its wall opening and reported a very dirty picture at
128 samples; the same scene with the light moved into the opening (`x ≈ +300 mm`) was four times
brighter and its noise four times lower. A single window rectangle behind a wall opening is a
partially occluded emitter: the area light sampling in `crates/final/src/gpu/shader.wgsl` is correct
(`area_pdf` is uniform over the full rectangle and the shadow ray rejects samples behind the wall),
but most samples land on the hidden part, so the surviving fraction carries a huge weight and the
variance is much higher than a visible light of the same power. The viewport/portal way to place a
window light is in the opening plane; a portal is a separate feature, not a change to the rectangle's
sampling.

The owner also asked for renderer controls like V-Ray/Maxwell (bounce depth among them) and for the
darkening they saw with Denoise: a 128-sample dim kitchen was dark grey with Denoise on and bright
without it. Two defects caused that. `FIREFLY_RATIO = 4` compared every pixel to its 3×3 median in
dim rooms where the median is near zero, so 15 % of pixels were "fireflies" and crushed to the
median — the old guard threw away 26 % of the linear mean. And `relative_error` treated a pixel
whose samples all came back black (mean and variance zero) as converged: the shader let it retire at
32 samples and the host's blend kept its raw zero instead of lifting it from its neighbours, freezing
black holes and dark blotches into the filtered picture.

The V-Ray article (`render.ru/ru/3dyuriki/post/11183`) makes the same trade the other way: reflection
glossiness noise needs subdivision samples and a depth/cutoff budget, and an interpolation cache
trades detail for smoothness. We keep the samples and expose the budget instead of hiding it.

## Decision

- **Path depth is a render setting.** `final::Settings::with_bounces` accepts 1..=2048 and defaults to
  24, the depth earlier builds traced; the shader reads it from `camera.frame.z` and stops a path at
  that count. The Frame card gains a `Bounces` `Scrub` row (1..=2048, default 24) and the CLI gains
  `--bounces`, a `bounces` sweep key and manifest field. `final::MAX_BOUNCES` is 2048.
- **One sample's radiance has an explicit optional ceiling.** `Settings::with_sample_clamp` accepts
  0 (off, the tracer's own 1e6) or 1..=1e6 linear radiance; the shader reads the effective ceiling
  from `camera.frame.w` and clamps the total, direct and indirect sample sums. The Frame card gains a
  `Sample clamp` `Scrub` row (0..=1 000 000, default 0) and the CLI gains `--clamp`, a `clamp` sweep
  key and manifest field. A lower ceiling is the maker's own firefly trade.
- **A headless selection hides its lights.** `filter_frame` rebuilds `frame.lighting` through the
  same authored-light rule with the selection's `only`/`hide` filter, so `z3l render --hide <lamp>`
  (and a preview selection) can no longer be lit by a lamp the picture omits.
- **The median guard is for true fireflies only.** `FIREFLY_RATIO` is 32 (with the 0.02 linear
  floor), leaving every ordinary fluctuating dark pixel alone while still clamping an outlier orders
  of magnitude brighter than its neighbours.
- **A black pixel is unknown, not converged.** When mean luminance is at or below `LIGHT_FLOOR` and
  the variance is zero, `relative_error` returns infinity; `retires` returns false (host and shader
  transcription), and `blend_weight` takes the filter's neighbour average (`weight = 1`) so a dark
  pixel is lifted from its surface rather than frozen black. The black-pixel retirement test is
  inverted to assert that it never retires.
- **Denoise stays guided and strength-controlled.** The à-trous kernel still stops on albedo,
  normal, depth plane, brightness and variance; the Fix removes the darkening, not the edge stops.
  The `Denoise strength` row remains the way to keep more raw grain and detail.

## Consequences

- Default `bounces = 24` and `clamp = 0` reproduce previous renders byte for byte (the uniform's
  frame channels carry 24 and 1e6 when unchanged). Raising depth costs time without changing the
  control flow; lowering it trades deep indirect light for clean, fast previews.
- A window light behind an aperture still converges slowly: R2 notes for the owner are to place the
  rectangle in the opening or use more samples/Denoise; a portal is future work.
- A render is still one combined accumulation; relighting from per-light buffers (Maxwell
  Multilight) would need separate accumulators and is not part of this decision.

## UI audit (`.pi/skills/ui-design`)

- **Pre-flight inventory.** The Frame card already holds Preset, camera-size, Width, Height,
  Samples and Time budget; Light holds Global light, Studio, Exposure, Denoise, Denoise strength and
  Learned denoise; the new path-quality facts belong beside Samples in Frame, not in Light or Look.
  Subject: the current render's settings, no document selection and no undo entry (they are view
  settings of the place and CLI arguments). Path: the two shared `Scrub` rows, typed/scrubbed with
  range clamps; the CLI flags and batch sweep keys are the headless path.
- **Control inventory.** `Bounces | path depth | Scrub 1..=2048, default 24 | always enabled |
  none | hover hint | Frame card`; `Sample clamp | per-sample radiance ceiling | Scrub
  0..=1 000 000, default 0 off | always enabled | none | hover hint | Frame card`.
- **Options.** (1) One Bounces row in Frame; (2) per-type diffuse/glossy/transmission depths (three
  rows, more shader state, not requested yet); (3) an advanced disclosure (hides the controls the
  owner asked to test). Chosen (1) against the rubric: dense, typed, one label column, same rows in
  every state.
- **Post-flight.** `cargo test -p ui --lib render_page` passes 25 tests, including
  `the_bounces_and_clamp_rows_are_in_the_frame_card_and_clamp_their_ranges` and the existing
  `the_rail_never_draws_past_the_right_edge_at_the_narrowest_window`; the rows use the shared
  `Scrub`, theme metrics and `text` messages (En/Ru). The headless test was the verification; no
  live pixel screenshot was taken in this checkout. `surfaces.md` and `plan/map.md` updated.
