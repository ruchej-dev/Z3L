# 0373 — A retired pixel waits for a wider confidence bound, and no-retire is a switch

Date: 2026-12-21
Status: Accepted

## Context

The tracer lets a pixel stop before the requested sample count when its own estimated relative
error falls under one percent after 32 samples (`denoise::retires`, transcribed in
`crates/final/src/gpu/shader.wgsl`). That is one standard error estimated from the accumulator's
sum of squares: on a heavy-tailed pixel the sample variance is itself a noisy estimate and
underestimates the true spread at low counts, so a pixel can retire with a wrong mean and a higher
requested sample count never touches it. Nothing could turn the stop off: not `Settings`, not the
CLI, not the render batch, so the experiment could not be run. Y39 asks for both the diagnostic
switch and a revised policy after measuring the estimate.

## Decision

- **`--no-retire` is one boolean through the render dispatch.** `Settings::with_retire(bool)` /
  `Settings::retires()` defaults to true and carries the switch into `Watch::retire` and
  `Quality::retire`; `layout::Uniform.strip.z` carries it to the shader, where `retires` returns false
  when it is zero. `z3l render` and `z3l render-batch` accept `--no-retire`, and the batch manifest,
  variant override and metadata row carry the same key (`no_retire`). Off, every pixel takes every
  requested sample even when its error bar already converged; no other setting changes.
- **Retirement asks for a 1.5-sigma confidence bound.** `denoise::RETIRE_CONFIDENCE = 1.5` multiplies
  the estimated standard error before comparing it with `RETIRE_RELATIVE_ERROR = 0.01`, so the
  standard-error bar is `RETIRE_ERROR_BAR = RETIRE_RELATIVE_ERROR / RETIRE_CONFIDENCE` (about
  0.00667). Both the host's `retires` and the shader's `camera.denoise.w` receive that one constant
  from `denoise`; `MIN_SAMPLES` stays 32 and the filter's blend target is unchanged. A borderline
  pixel whose error falls as `1/sqrt(n)` therefore needs `1.5^2 = 2.25` times more samples.

## Measurement

- `denoise::tests::a_heavy_tail_pixel_retires_later_under_the_wider_bound_and_a_smooth_one_not_earlier`
  builds a synthetic heavy-tail pixel stream (32 samples alternating 0.478/0.522, spikes 2.0 at
  sample 33 and 1.5 at samples 70 and 120, then constant 0.5 to 1000 samples): the old one-sigma rule
  retires it at 32; the revised rule retires it at 612. A constant smooth pixel retires at 32 under
  both rules, so the bound never retires a smooth pixel earlier.
- `device_tests::a_no_retire_render_traces_every_pixel_to_the_full_requested_count` renders the
  deterministic white room at 32 x 32 and 256 samples: the default retires the centre pixel at the
  32-sample floor, while `Watch.retire = false` leaves every one of the 1024 pixels with 256 samples
  and the picture still the room.
- The full `final` suite (219 tests), the Y36 reference bench and its thresholds are green without a
  reference refresh; the bench's reference runs already disable retirement through `min_samples`.
- `app` CLI tests assert the flag's default, parse for `render` and `render-batch`, and that the
  command help names `--no-retire`.

## Consequences

- An experiment can compare a render with and without early retirement at one exact sample count;
  the default picture changes only where a pixel retired on an error bar between the old and new
  bounds, and borderline pixels take longer to retire.
- The switch is diagnostic and lives in `Settings`, not the document or the Render place: the
  render place's controls do not gain a fourth switch.
- The primary checkout adds this record's row, the `plan/map.md` anchor and the `CHANGELOG.md` line
  after the stream merge.
