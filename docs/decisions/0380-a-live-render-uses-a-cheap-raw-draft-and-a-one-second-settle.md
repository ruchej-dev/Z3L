# 0380. A live render uses a cheap raw draft, a one-second settle, and a warmed tracer

- Status: Accepted; checkpoint pitch, draft hold and 300 ms settle superseded by 0394; extends [0250](0250-the-render-place-is-a-picture-with-a-rail.md) and [0357](0357-the-render-place-exposes-a-crop-rectangle-and-a-framed-region-on-one-shared-window-plan.md)
- Date: 2026-12-21

## Context

The Render place's Camera mode is the live rendered viewport: a camera gesture starts a small
path-traced draft and releasing the hand redraws the full picture. Measured on this machine in the
development profile, that loop was not interactive:

- the 480-pixel, 8-sample draft ran the split direct/indirect à-trous filter over the host picture,
  which cost about 150 ms per pointer move by itself — the 2-sample 320-pixel draft with the same
  filter still cost 170 ms;
- the full redraw started immediately on release (`Duration::ZERO`) and 250 ms after a wheel pause,
  so a hand that kept moving kept bouncing a full run while each draft was still expensive;
- the first render compiled the tracer's pipelines (about 450 ms) and then paid about another
  1.1 s on the first dispatch, so its first picture took seconds;
- a camera move during a full run cancelled the run but started the draft before the cancelled
  worker returned the one cached tracer, compiling a second pipeline at exactly the wrong moment;
- a cancel that arrived during the host filter waited for the filter to finish (several hundred ms)
  and a cancel in the final sample still paid the checkpoint's reduce and read-back;
- `Document::render_frame` re-evaluated the scene for every draft start and the HDRI map was read
  and decoded from disk on every draft start.

## Decision

- **The interactive pass is raw samples at 480 pixels, four samples.** `RenderPlace::draft_settings`
  turns the filter off (`Settings::without_denoise`), and `final::job::run` passes zero filter levels
  whenever the filter is off, so the host split filter does no work for a raw render. The draft
  stays a path-traced picture of the same camera, at the same exposure and studio; it drops only
  the final filter, the learned pass and the time budget. This measured 27–55 ms per draft instead
  of 150–260 ms.
- **The full-quality redraw waits one second (`FULL_REDRAW_DELAY`).** A settled drag and a paused
  wheel both schedule the full run after 1000 ms; every further camera move clears that pending
  redraw and starts or marks the cheap draft. The interactive picture stays on screen until the
  settled full run replaces it.
- **One tracer travels between workers.** Drafts that fall due while a full run or a draft still
  holds the tracer wait for its worker to finish and hand it back; the draft is not started
  without the cached tracer. A full redraw due during a draft cancels the draft and waits for it
  before starting. The first tracer is compiled — and made to execute one 16 × 16 sample on an
  empty frame, which forces the driver's first-use shader compilation — on a background warm thread
  started at document open and collected by `poll`; the worker joins an in-flight warm-up instead
  of compiling a second pipeline, and dropping the place joins a warm-up still running.
- **The tracer's first sample publishes at once and cancels stop at the next row.** `Checkpoints`
  publishes sample 1 before its interval or block, so a first render shows a picture as soon as one
  sample exists. Cancellation is checked after each sample before any checkpoint, between bands,
  and inside the à-trous filter per row and between levels; a cancelled run leaves the host filter
  without finishing the picture nobody will see.
- **The render frame and the HDRI map are cached by their inputs.** `Document::render_frame`
  returns an `Arc<SceneFrame>` and reuses it while the document revision, visibility revision,
  active product, directory, materials and interior versions stay the same; the Render place's
  `prepare_environment` reads and decodes the HDRI only when the scene path or the environment
  setting changes. `RenderPlace::set_mode` drops a region drag as before; closing the Render place
  clears the render frame cache so a scene being edited does not keep a second copy of its
  geometry.
- **The first render still uses the same final path.** No document field, revision or command is
  added: the live viewport and its debounce are Render place view state (ADR 0250, 0357).

## Consequences

- `app/src/render_place.rs`: `warm`, `warming`, `Drop`, `prepare_environment`, the environment key,
  `FULL_REDRAW_DELAY = 1000 ms`, `DRAFT_LONG_SIDE = 480`, `DRAFT_SAMPLES = 4`, tracer handoff in
  `take_due_draft` / `take_due_re_render`, and cancellation-aware filters in the final crate.
- `app/src/document.rs`: the `RenderFrameKey` cache and `forget_render_frame`; `render_frame`
  returns `Arc<SceneFrame>`, `app/src/main.rs` asks for the render frame once per start and calls
  `prepare_environment` instead of decoding the map itself.
- `crates/final/src/{job.rs,denoise.rs,gpu/mod.rs}`: raw runs skip the host filter, `Checkpoints`
  publishes the first sample, `Progress` cancellation is checked before checkpoints and inside the
  à-trous rows/levels.
- Measured with `cargo test -p app --bin z3l interactive_and_first_render_timings_meet_the_budget
  -- --ignored --nocapture` on the demonstration kitchen in the development profile (budgets in
  parentheses): background warm-up 1.5–1.7 s; first 880 × 600 render picture **45–113 ms** after
  start (≤ 150 ms), including the warm tracer; interactive draft **27–65 ms** (≤ 100 ms); a camera
  move during a running 64-sample render gives a preview in **48–195 ms** (≤ 250 ms) after cancelling
  the run at its next sample; worst headless UI frame **0.4–11 ms** (≤ 33 ms) during a draft and
  during a full run.
- Two offscreen shots per theme (`render-live-draft.png` / `render-live-draft-light.png`,
  `render-live-settled.png` / `render-live-settled-light.png`) show the grittier raw draft while
  Camera mode is active and the sharp settled 640 × 400 picture after the debounce; the settled
  picture replaces the draft.
