# Surfaces — current render place and live pane

Current ownership, not a proposal. Search headings and read only the matching entry.
Capability placement is owned by `crates/ui/src/inventory.rs` (ADR 0117).

## Render place (a mode of the scene tab, opened from the Render menu and F12)

**Owner:** `app/src/render_menu.rs` (`show`, `RenderMenuAction` ), `app/src/header.rs` (`HeaderAction::Render`), `app/src/main.rs` (`render_open`, `design_area` ,
`render_page` , `render_scene_now` , `start_render` , `start_draft` , `ask_for_image` , `render_camera_base` ), `app/src/render_place.rs` (`RenderPlace`,
`Job` , `Shown` , `poll` , `retone` , `show_preview` , `show` , the worker, `set_mode` , `set_camera_choice` , `use_camera_size` , `draft_size` ),
`crates/ui/src/render_page.rs` (`show`, `Settings` , `Stage` , `Run` , `Picture` , `Bounds` , `PictureMode` , `PictureView` , `CameraChoice` ,
`CameraOption` , `Preset` , `picture_toolbar` , `frame_card` , `light_card` , `save_card` , `materials_card` , `picture_navigation` , `picture_room` ,
`toolbar_rect` , `status_rect` , `fitted` , `native_window` ), `app/src/file_picker.rs` (`PickMode::Image`)

**Decisions:** ADR 0211 (a place, not a dialog: the workspace is replaced, nothing floats over it, the frame is the viewport's taken once, the run is a thread whose
`Progress` the page reads and stops), 0250 and 0304 (the picture is the surface — fitted and letterboxed, never stretched — above a toolbar and beside a
320-point rail of clipped cards with one fixed primary Render/Cancel action; the picture pans and zooms by default with Fit and 1:1, Camera mode is the
extra mode whose drag turns the render's camera with a 480-pixel denoised draft preview until release redraws the full plate; the camera selector chooses
any scene camera by id without changing the document's active camera, the size selector holds the window draft, four screens, A5/A4 at 300 dpi and two
photos, and a camera's own frame size resets the picture size), 0208 (the tracer's own ranges are handed in as `Bounds` , because `ui` never sees `wgpu` ),
0182 (the destination is chosen in the system file manager), 0092 (the numbers are the one field, a unit outside the box), 0096 (the camera frame is
document data under schema 50); Y23 makes the Denoise tick and its strength live controls of the finished picture: `crates/final` keeps both linear pictures
of one accumulation (`Pictures`, `blend` , `Settings::with_denoise_strength` , `--denoise-strength` in percent beside `--no-denoise` ) and the shell keeps
the full-resolution pair, so ticking Denoise or moving its strength re-blends the shown picture and the next Save with the current exposure and traces no
sample; the Light card holds one `Denoise strength` `Scrub` row (0..=100 %, live commit) that stays in place and is disabled with a reason while Denoise is
off; Y22 adds the Look card after Save (curve selector `Filmic` /`AgX`, temperature K 2000..=12000, tint -100..=100 %, glare 0..=100 % with threshold 0..=16
and radius 1..=64 px, contrast 50..=150 %, saturation 0..=200 %, vignette 0..=100 %, aberration 0..=100 %) whose neutral defaults reproduce today's picture
and whose changes re-tone the kept snapshot and the saved PNG through `crates/final::Look` without tracing again
(`docs/decisions/0334-the-look-is-a-curve-glare-and-lens-on-the-kept-radiance.md`); Y20 adds the `Learned denoise` checkbox row (Ru `Нейрофильтр` , with a
dim `next render` note in its row because the pass needs the linear samples and applies on the next render, not live) under Denoise in the Light card, off
by default and disabled with `RenderNeuralOff` while Denoise is off, backed by the WGSL residual pass on the variance-guided three-level prior and the
shipped `crates/final/assets/denoiser.bin` weights (`--neural-denoise`, ADR 0335); a camera draft preview never runs the learned pass or the time budget, so
turning the render camera stays a quick 480-pixel wavelet draft; Y21 adds the `Time budget` `Scrub` row in the Frame card beside Samples (unit `s` ,
0..=3600, default 0 = no limit; `--time-budget` on `render` /`render-batch`), a budget run ending cleanly on the samples it has with the taken count in the
status row, and the split direct/indirect transport with demodulated diffuse indirect filtering
(`docs/decisions/0336-a-time-budget-splits-direct-and-indirect-light-and-stops-on-its-limit.md`); ADR 0342 adds the `Global light` switch (off at start;
built-in key and studio environment excluded while scene lights stay) in a `Scene lights` card listing every light node with its session visibility
checkbox, a disabled blocked row with a tooltip when an ancestor hides it, and the Studio/Atmosphere controls disabled with the off sentence; ADR 0343 fixes
the light path and keeps Denoise raw below 32 samples; ADR 0344 adds the Frame card `Bounces` (1..=2048, default 24) and `Sample clamp` (0=off..1e6, default
0) rows and the CLI `--bounces` /`--clamp`; Y27 adds the Light mix switch (off at start, the next render keeps one channel per scene light) and, while a
mixed picture is kept, the Scene lights rows edit the kept mix — the row switch, a shared Scrub strength 0..=400 % and a linear RGB colour well —
recomposing and re-filtering the kept linear pictures without a trace and leaving the document and session visibility untouched (ADR 0356); Y28 adds the
Frame card area selector (Whole frame / Crop rectangle / Around node) with four integer crop fields and a scene-node picker, always the same rows in every
mode (inactive fields disabled with a reason), a sentence for a crop outside the frame or a missing node that disables Render, and the Render place renders
the same padded plan as the CLI and outputs the rectangle, keeping the crop across a light-mix recombination (ADR 0357); U219 adds the header and
collapsible Output/Quality(+Advanced)/Save/Light & environment/Materials/Look hierarchy, framed plate on a gradient backdrop, status strip with progress and
Cancel, Draft/Rendering/Settled badges, empty-state card, PNG/PNG16/TIFF16 Save section with path Browse/Open folder/Copy/Save as…, the HDRI draft `dirty`
guard, and the live render pane (`pane_show`) as a leaf content mode switched from the view cluster layout popover (`LeafContent`, `PaneKey` ,
`Document::render_panes` ); ADR 0387.

## Live render pane (a viewport leaf showing the final render)

**Owner:** `app/src/view_layout.rs` (`LeafContent`, `Leaf::content` , `PaneKey` , `Layout::active_content` ), `app/src/view_cluster.rs` (`ClusterAction::SetContent`,
`layout_popover` , `render_switcher` , `RenderSwitcherView` ), `app/src/document.rs` (`render_panes`, `render_slot_mut` , `render_pane_slots` ,
`paint_render_panes` , `start_render_on` , `start_draft_on` , `handle_render_pane_actions` ), `crates/ui/src/render_page.rs` (`pane_show`, `pane_layout` ),
`app/src/main.rs` (`handle_render_pane_actions`), `app/src/file_picker.rs` (`PickMode::ImagePath`, `Environment` )

**Decisions:** U219, ADR 0387: the active leaf switches between Scene and Render in the cluster layout popover; a Render leaf keeps its own `RenderPlace` keyed by layout
and leaf, renders its first picture once, drafts while navigating and settles, shows region frame/badges/progress and compact
camera/preset/samples/Render/Scene-view controls, while every other leaf stays an interactive scene viewport; content, place and layout are view state,
never document data. U233 adds the compact view switcher band above each render pane bar — Scene/Render plus the shared Layout/View preset/View content menu
— reserved by `pane_layout` so it stays clear of the picture and live controls.

Y64 removes the Advanced Quality *GPU load* row and its messages (the legacy final metadata value
defaults to 100% and never pauses a render); the live render pane opens on a light draft, runs a heavy
full render only from its Render control, coalesces camera moves without heavy settles, and shows the
existing `RenderPictureOlder` warning badge when its frozen result is out of date.

Y68 replaces that removed GPU-load control with one **Performance** combo row in Quality ▸ Advanced
(`PerformanceMode`: Interactive / Balanced / Maximum, default Balanced), stored as workspace view
state `render_performance` and mirrored to every render place and live pane without a document edit.
The mode selects preview policy only: 8 ms interactive/progressive batches in Interactive mode,
8 ms interactive and 16 ms progressive batches in Balanced, 256 ms preview batches in Maximum; the
adaptive preview stays 320–480 px and one sample for Interactive and 480–960 px with bounded sample
accumulation/time budget for Progressive. Final Render keeps the full requested resolution, samples,
quality and 256 ms final target under every mode; Y70's batch targets and Y66's Interactive →
Progressive → explicit Final states remain. The row fits the 320-point rail in EN/RU in dark and
light themes (`target/ui-shots/render-performance-*.png`).

Y60 (ADR 0401) reworks the rail into two tabs in the same 320 pt column: **Setup** (`Shot`: camera,
single size-preset selector, Width/Height, area; `Light`: global light, atmosphere/studio, HDRI
picker with a preview swatch and grouped 64×32 thumbnails, scene-light visibility, Multilight;
`Quality`: one Draft/Good/Final/Custom preset system, Advanced collapsed with Samples, Time
budget, Bounces, Sample clamp, Learned denoise and Performance; `Materials…`) and **Adjust**
(exposure, curve, temperature, tint, contrast, saturation, Denoise+Strength, kept light mix when
the picture kept it, collapsed Effects, Reset adjustments, Save options), disabled with the
localized `Render first` until a kept picture exists. A fixed bottom action row carries always-
visible Save and Render/Cancel; Save options live at the end of Adjust. Pre-render changes paint a
single `Out of date` badge in the picture room for both the place and live pane and the status row
keeps the `RenderPictureOlder` sentence; Adjust re-tones/re-blends/recombines live without marking
the picture old. A raw render without a filtered copy disables Denoise strength with `Render again`
and points Setup's Learned denoise row to Adjust while Denoise is off. The live pane replaces the
Samples scrub with one compact Quality preset combo (`Draft | Good | Final | Custom`) and keeps its
camera/size presets, Scene view, Settings and Render/Stop. Evidence: `render-setup-*`,
`render-adjust-*`, `render-out-of-date-*`, `render-hdri-picker-*` and
`render-live-pane-quality-*` in `target/ui-shots/`.


## Fast render overlay (authored camera view, Y69)

**Owner:** `app/src/render_overlay.rs` (`RenderOverlay`, `OverlayTarget`, `OverlaySnapshot`, `OverlayAction`, `PlateBadge`, `paint_plate`, `show_strip`, `quick_render_badge`, `BadgeArea`, `BadgeOutcome`, `strip_button`), `app/src/render_place.rs` (`OverlayLimits`, `RenderPlace::overlay`, `prepare_overlay`, `start_overlay_draft`, `start_overlay_progressive`, `overlay_run`, `clear_overlay`), `app/src/document.rs` (`start_render_overlay`, `poll_render_overlay`, `sync_render_overlay`, `clear_render_overlay`, `render_overlay_rect`, `quick_render_rects`, `paint_render_overlay_plate`, `show_render_overlay_strip`, `paint_view_camera_modes`), `app/src/main.rs` (`handle_render_overlay_action`, frame polling/progressive, tab-switch and render-place clearing), `app/src/side_panels.rs` (`Chrome.overlay`, `Chrome.quick_render`), `crates/text/src/messages.rs` (`RenderOverlay*`), `assets/icons/actions/{quick-render,render-again,cancel-render}.svg`, `xtask/src/ui_rules.rs` (`HOST_OWNERS`)

**Decisions:** ADR 0404 (Y69, refined by Y73). One active overlay per tab, only in the active scene leaf while it looks through an authored camera (`CameraMode::Authored`/`Pinned`), selection independent; X173 shows the look-through camera's aim/focus marker regardless of selection while the free view keeps U242's selected-only rule. Y73 replaces the passive U184 camera chip with the top-centre 28 pt quick-render camera badge (`actions/quick-render.svg`: camera body, lens and shutter/flash; `actions/lock.svg` compact beside it when pinned), an accessible button named EN `Quick render` / RU `Быстрый рендер` with the Y69 hint and a disabled reason while a matching overlay target exists; idle draws no strip and no duplicate `Fast render` text. The strip inside the U213 frame top (centred, clear of side panels) is icon-only 28 pt cells in running/kept states — `Cancel` (`actions/cancel-render.svg` danger X), `Hide`/`Show` (`actions/hidden.svg` eye-slash / `actions/visible.svg` eye), `Render again` (`actions/render-again.svg` circular arrow) and `Clear render` (`actions/delete.svg` bin) — with tooltips and accessible names; only progress, `Draft preview`/`Ready`/`Out of date` badge and the failure sentence remain text (a refusal shows the sentence in an in-frame status strip below the enabled badge). The plate is painted fitted inside the U213 `camera_render_frame` rectangle under its dashed border, gizmos, aim/focus handles and selection overlays; the render uses the looked-through camera film aspect, area = Whole frame, the Render place's look/light/environment/quality read-only and the existing persistent worker/latest-wins/preview pipeline with its adaptive Y68/Y70 sides capped to the frame's physical long side, draft start and progressive accumulation to the chosen samples/time budget (2 s preview budget when chosen is 0), no learned pass/full grid and no write to the Render place kept picture/save/mix. Any view/camera/navigation/aim/focus/lens/size/tool/leaf/layout/tab or viewport pointer/wheel action clears and cancels; a document/visibility/material/environment/render-setting edit from another surface marks the kept plate `Out of date`; scene clicks do their normal action then clear; Escape cancels/clears when no tool, card, popup or field owns it; badge and strip are in the Tab order with Enter/Space and both their hit rects are `Chrome` so no press picks or clears through them. No command id, inventory row, shortcut, document field or workspace write is added. Shots: `target/ui-shots/camera-fast-render-{idle,done,hidden,outdated,clear,running}[-640x480|-scale200]-{dark,light}-{en,ru}.png`; U213/camera-focus/aim shots stay green.
