# 0394. Live render checkpoints read the accumulator pitch and the draft holds until a clean frame

- Status: Accepted; camera-move draft cancellation superseded by 0395
- Date: 2026-12-22
- Supersedes: 0380 in part

## Context

Y54's owner report: orbiting the Render place's live camera broke the picture up into regular
yellow-dot or striped frames (owner screenshots), and letting go of the hand blanked the picture
until the final render completed. Two defects combined:

- `gpu/reduce.wgsl` read `sums[(y * width + x) * 4u]` for a checkpoint, assuming a four-`vec4`
  accumulator pixel, while `layout::GpuPixel` grew to eleven `vec4`s with the split light, guide
  and visibility fields (Y21, Y40, Y41, ADR 0376). The device reduce pass therefore read the wrong
  pixel words for every intermediate checkpoint; only the final CPU `Snapshot::of` path and fast
  runs that finished before a poll showed a correct picture.
- The reduce pass dispatched whole 8-row workgroups per band without bounding `id.y` to the band's
  own snapshot rows, so trailing threads wrote zero into the next band's leading rows.

The shell also hid the draft as soon as a full run started (`preview_active = false`), leaving
nothing on screen if no earlier finished plate existed, and waited 1000 ms after the hand settled.

## Decision

- **The checkpoint reduce reads the accumulator's real pitch and stays inside its band.**
  `reduce.wgsl` names `PIXEL_VEC4 = 11u` (tied to `size_of::<GpuPixel>() / 16` by a unit test),
  indexes each pixel at that pitch and returns when `id.y` is past `band.rows` rounded up to the
  snapshot block. A device test checks intermediate checkpoints across two bands and a downscaled
  stride-2 frame for a lit panel and a dark background corner.
- **A camera move cancels the stale draft and keeps the last preview.** `request_draft` cancels a
  running draft at its next sample and marks the next draft due when the worker returns the one
  tracer, instead of finishing a picture of the old camera first. The previous preview stays on
  screen across cancelled drafts and new draft starts.
- **A full run keeps the draft or finished plate until its first clean checkpoint replaces it.**
  `start` keeps `preview_active` while a preview exists, `take_running_snapshots` shows the full
  run's checkpoints and clears `preview_active` when the first one is painted, and a finished,
  failed or cancelled full run never leaves the page empty while a previous picture exists.
- **The settle debounce is 300 ms (`FULL_REDRAW_DELAY`).** The hand stops, one last draft may land,
  and the full render starts quickly instead of a second later, while the draft remains visible
  during the run's first samples. The draft size, sample count, raw (unfiltered) settings and warmed
  tracer stay as Y43 measured; no document field, command, control or key is added.

## Consequences

- `crates/final/src/gpu/reduce.wgsl`, `crates/final/src/gpu/mod.rs` and
  `crates/final/src/device_tests.rs`: correct `PIXEL_VEC4` pitch, band-bounded dispatch, shader
  parse/validate/pitch test and multi-band/stride-2 checkpoint content test.
- `app/src/render_place.rs`: stale-draft cancellation in `request_draft`, draft retention in
  `start` and `take_running_snapshots`, `FULL_REDRAW_DELAY = 300 ms`, and tests for cancellation
  scheduling and continuous picture across an orbit and the settled full run.
- No UI surface or document schema changes; the ignored live-render offscreen shot is re-run in
  both themes, and the Y54 note records the measurements and visual check.
