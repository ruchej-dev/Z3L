# 0401. The Render screen separates pre-render Setup from post-render Adjust with one preset system

- Status: Accepted
- Date: 2026-12-23

## Context

The Y50–Y68 Render place put pre-render and post-render controls in one long scrolling rail:
Output repeated the same work presets as both cards and a combo, engineering numbers sat in the
main flow beside frequent quality choices, Save was buried mid-scroll, HDRI maps were a text-only
combo with a colour chip, and pre-render changes marked the picture out of date only in a status
sentence while the live pane painted a different badge. The live render pane scrubbed Samples
freely although its compact bar is meant for preview-essential choices only. Y60 was filed
spec-first from `.pi/skills/ui-design/references/render-screen.md` and approved after the owner
answered six ADR questions.

## Decision

1. **Two tabs in the existing 320 pt rail.** `Setup` holds every pre-render choice in the maker's
   order — `Shot` (camera, one size selector, exact width/height, area), `Light` (global light,
   atmosphere/studio, environment picker, scene-light visibility, Multilight), `Quality` and
   `Materials`. `Adjust` holds exposure, curve, temperature, tint, contrast, saturation, Denoise and
   strength, the kept per-light mix when the picture kept it, collapsed Effects (glare, vignette,
   aberration), Reset adjustments and Save options. Adjust is always visible but disabled with the
   localized `Render first` reason until a finished kept picture exists. The active tab is view
   state in `render_page::Settings::tab`; switching tabs changes no render value and Ctrl+Z is not
   spent on it.
2. **One size selector and one quality preset system.** The duplicate Draft/Preview/Final cards
   are removed; `Shot` has one `Preset::ALL` size selector plus exact width/height fields, and
   size presets never change quality. `Quality` is a three-way segmented `Draft | Good | Final`
   preset (`Draft` 8 samples/8 bounces, `Good` default 32/24, `Final` 512/24; budget 0, clamp 0 and
   learned denoise off) with `Custom` shown whenever any Advanced number differs. Advanced is
   collapsed by default and holds Samples, Time budget, Bounces, Sample clamp, Learned denoise and
   the Y68 Performance mode (workspace preview policy, excluded from Custom matching).
3. **Pre-render changes mark the picture Out of date; Adjust changes it live.** `paint_picture`
   paints one `Out of date` badge in the picture room for both the full place and live pane, and
   the status row keeps the explanatory `RenderPictureOlder` sentence. Anything in `RenderInputs`
   marks the picture old; exposure/look/Denoise/kept light-mix edits re-tone, re-blend or
   recombine without tracing and never mark it old. Reverting inputs clears the badge.
4. **Denoise is honest about the kept pair.** Denoise and strength live in Adjust and re-blend the
   kept filtered pair live. A render traced with Denoise off has no filtered copy: the strength row
   is disabled with `RenderDenoiseNeedsRender` ("Render again to apply Denoise"), enabling Denoise
   marks the picture Out of date, and no silent fallback substitutes the raw samples. Setup's
   Learned denoise is disabled with a reason pointing to Adjust while Denoise is off.
5. **Save is always reachable.** The fixed bottom action row on both tabs carries secondary
   `Save…` and primary `Render` (which becomes `Cancel` while running); it never scrolls. Save
   options — format PNG8/PNG16/TIFF16, file path + Browse/Copy, Open folder and last result — live
   at the end of Adjust, not in the middle of the scrolling rail. The duplicate Cancel in the
   status strip is removed.
6. **HDRI is a picker with previews.** Environment retains None/HDRI/Sky segments; HDRI uses a
   picker field with a 56 × 28 preview swatch and a grouped popup listing all fourteen bundled maps
   with 64 × 32 equirect thumbnails (`assets/hdr/previews/*.rgba`, derived from the bundled maps)
   plus Custom file. Built-in/Sky picks keep the current commit-on-pick behavior (one undo entry
   through `scene.environment.set`), a custom path commits on Apply; inactive mode rows stay
   disabled with their existing reasons.
7. **Live pane keeps one compact Quality preset.** The pane bar keeps camera and one size preset,
   replaces the `Samples` scrub with one compact `Quality` preset combo (`Draft | Good | Final |
   Custom`), and keeps Scene view, Settings and Render/Stop. Exact numbers remain in the full
   place's Advanced group; the pane shares the same `Settings` and Y64–Y68 preview/Final policy.
8. **Words and bounds.** Every label and hint is an `EN`/`RU` `Message` table row; the rail stays
   320 pt from 640 × 480 to 1280 × 840, and the layout uses shared `Scrub`, ComboBox/segmented
   controls, theme tokens and existing hosts only. No document field, command, icon or context-menu
   row is added; environment/camera edits stay existing document commands.

## Consequences

- `crates/ui/src/render_page.rs`: `RenderTab`, `QualityPreset`, `Settings::tab`, `apply_quality`,
  `reset_adjustments`, new `shot_card`, `quality_card`, `environment_card`, split
  `light_card`/`scene_lights_card` + Adjust cards, fixed `run_row`, `pane_quality_control` and
  unified `OutOfDate` badge; `Action::ResetAdjustments` resets kept mix via the shell.
- `app/src/render_place.rs`: `Kept::filtered_available`, `denoise_available()` and
  `reset_adjustments(render_state)`; `app/src/main.rs` handles the reset action on both full page
  and live pane; `app/src/document.rs` passes `denoise_available`.
- `crates/text/src/messages.rs`, `assets/hdr/previews/` + `assets/hdr/README.md`/`ATTRIBUTION.md`,
  `surfaces-render.md`, `render-screen.md` (now approved/current), headless tests, UI audit and
  offscreen shots `render-setup-*`, `render-adjust-*`, `render-out-of-date-*`,
  `render-hdri-picker-*` and `render-live-pane-quality-*`.
