# 0387. The Render place is a hierarchy, and a viewport leaf can be a live render pane

Accepted 2026-12-21 (U219). Amends ADR 0250, 0304, 0357 and 0380 for the Render place's layout and
adds a viewport leaf content mode.

The owner audited the Render place: a black canvas with a small plate in a corner, a flat strip of
text chips, a rail of equal-weight cards with bare numbers, no empty state or progress, and no way
to edit the scene and watch a render at once. The UI design rules had no composition answer for a
surface this dense, so the place got a hierarchy, a compact status strip, collapsible sections with
real labels and units, and a live render mode for a viewport leaf. The owner's temporary audit brief
was read for understanding and is not part of the tree.

## The place's shell

- The page has a top header with **Back to the scene**, the **Render** title and the scene name, a
  Viewer/Camera/Region toolbar above the picture, a centred framed picture with padding on a quiet
  checker-free gradient backdrop, a status strip below the picture (resolution, samples, elapsed,
  a thin progress bar and **Cancel** while running), and a fixed primary **Render** action at the
  bottom of the rail. A picture is letterboxed through `native_window` as before.
- The empty state is a readable card naming the prompt, camera and output size/sample summary,
  not a black rectangle. Draft preview, Rendering and Settled badges say what the plate is.
- The inspector is a set of collapsible sections — Output (camera, size, Draft / Preview / Final
  cards and ready sizes, area/region), Quality (samples, time budget, bounces, Denoise pair and an
  Advanced group for sample clamp and the learned pass), Save (format, path, Browse, Open folder,
  Copy, Save as…), Light & environment (mode, swatch, path Browse/Apply, rows, studio/exposure and
  scene lights), Materials and Look. Section headers are drawn chevrons and strong small captions;
  cards are replaced by spacing and hairlines rather than nested boxes.
- **Environment draft:** `EnvironmentEdit` gains `dirty` and `touch()`. The document's sync leaves
  an edited draft alone until Apply commits it or the record changes; clicking HDRI with no path
  keeps HDRI selected instead of committing or reverting, and path edits persist until Apply.
- **Save:** `SaveFormat` names PNG 8-bit, PNG 16-bit and TIFF 16-bit; `Settings` stores the chosen
  format and `save_path`. `RenderPlace::save` writes through `final::save_with_format` with the
  extension the format expects, remembers the path, and the Save section offers Browse
  (`PickMode::ImagePath`), Open folder (system file manager on the saved/typed folder), Copy
  (clipboard with a visible confirmation) and Save as… (writes to the typed path or asks the file
  manager). The environment map picker uses its own `PickMode::Environment` reading `.hdr`.

## A viewport leaf can be a live render pane

- **Content is leaf view state:** `view_layout::Leaf` gains `content: LeafContent` (`Scene` or
  `Render`), default `Scene`. The active leaf's content is switched from the view cluster's layout
  popover — the active view row with **Scene** / **Render** segmented buttons, `ClusterAction::
  SetContent`, and `Document::set_active_content`. Switching back leaves the leaf's camera, preset,
  style, shadows and the layout/split untouched; each layout kind remembers its own contents.
- **One render place per pane:** `Document` keeps `render_panes: HashMap<PaneKey, RenderPlace>`
  keyed by `(LayoutKind, LeafId)`; a pane creates its place on first use in Camera mode, warms it
  lazily, and starts its first render once on the frame loop (`needs_first_render`). The full
  Render place keeps its own `RenderPlace`, so the two sets of numbers, pictures and stages do not
  share state. A pane's place is view state of the tab, never document data; rendering it moves no
  revision and leaves the document/undo untouched.
- **The pane draws the same pipeline:** `ui::render_page::pane_show` paints the fitted plate, region
  frame, draft/rendering/settled badge, empty/rendering state, progress and status, and compact
  controls (view/camera/region mode, camera selector, preset/quality selector, samples, Render/Stop,
  Scene view back to the leaf's scene camera). It uses the same `picture_navigation` gestures and
  accepts the same `RenderSlot` actions as the full place; `RenderPlace` drafts while a pane's
  camera drags and settles after the debounce as the full place does. `Document::start_render_on`/
  `start_draft_on` start the worker for either slot; the shell's frame loop polls every pane,
  starts its first render/due redraw/draft, and routes its actions through
  `handle_render_pane_actions` (including `LeavePane` back to Scene).
- **Other leaves stay interactive:** `Document::viewport` skips the scene pass/spec and overlays for
  leaves whose content is `Render`, disables scene pointer interaction while the active leaf is a
  render pane, and hides the corner widget/cluster for that leaf; every other leaf still draws and
  edits the scene in the same frame. The pane's picture and controls are clipped to its leaf rect.
- **Layout and split persist** in the tab's existing view state across content toggles and layout
  switches; the live pane's place/picture stays keyed by layout and leaf.

## Consequences

- No new engine command: content mode, pane places, layout and split are view state (AGENTS §4.2,
  §4.10). The render place's Save format/path and environment draft are view state of the shell.
- Tests cover the section/empty/badge/pane drawing, HDRI persistence, save path/format, view layout
  content persistence, cluster popover switching, document pane independence, a pane render and
  draft request, and offscreen shots in both themes (`render-place-evident...`).
- The old `Frame` card is reorganised into Output + Quality; the look, scene lights, materials and
  environment controls remain available under their own sections. Nothing is removed from the
  document or model schema.
