# 0395. Camera moves coalesce into one pending draft instead of cancelling the running draft

- Status: Accepted
- Date: 2026-12-22
- Supersedes: 0394 in part (the stale-draft cancellation on every camera move)

## Context

Y57's owner report: after Y54 the live render's wheel no longer responded, orbiting or panning
felt sluggish and the scene did not visibly move in the render, and intermediate draft frames
appeared only after the hand let go. The cause was the Y54 rule in `RenderPlace::request_draft`:
every orbit, pan or wheel event cancelled the draft in flight at its next sample and set
`draft_pending`. A continuous gesture therefore cancelled each draft before it could publish its
first checkpoint; `take_running_snapshots` ignores cancelled drafts, and the single tracer could
not start the next draft until the cancelled worker returned, so the stream starved the picture
until motion stopped. Each wheel notch also cancelled a full run in flight and reset the settle
timer, making the wheel feel dead.

## Decision

- **A camera move never cancels the draft in flight.** `request_draft` leaves the running draft
  tracing and coalesces any number of moves into the single `draft_pending` flag. The draft keeps
  publishing its checkpoints into the preview, and when its worker returns the tracer the next
  draft starts from the latest camera; there is never a queue of draft jobs.
- **Explicit actions still cancel.** Choosing another camera, resetting the free camera, leaving
  Camera mode, starting a full run, and the settled full redraw becoming due cancel the draft as
  before. A camera move still cancels a running full run, since a full plate of the old camera is
  not worth finishing.
- **The frame loop repaints at draft cadence.** `poll` asks for an immediate repaint when a draft
  is due now and polls at 16 ms while a draft or a pending draft exists (30 ms for a full run), so
  successive drafts and wheel notches reach the picture without waiting on a slower timer.
- **The wheel keeps its Camera-mode gesture path.** A wheel notch is the same `zoom` plus
  `settle_zoom` action as before; with drafts no longer cancelled per event, every notch moves the
  free camera and the coalesced drafts show the movement while the notches run. The settle debounce
  stays `FULL_REDRAW_DELAY = 300 ms`.

## Consequences

- `app/src/render_place.rs`: `request_draft` coalesces instead of cancelling; `poll` requests an
  immediate repaint for a due draft and a 16 ms cadence while drafting; the non-GPU burst test
  `a_camera_burst_coalesces_into_one_pending_draft_without_cancelling_the_running_one` and the GPU
  continuous test `a_continuous_orbit_and_wheel_burst_publishes_drafts_during_motion` replace the
  Y54 cancellation test.
- ADR 0394's checkpoint pitch, draft retention and 300 ms settle stand; its per-event draft
  cancellation is superseded here.
- `docs/performance.md` §1.9 records the Y57 measurements; no document field, command, UI control,
  schema or dependency changes.
