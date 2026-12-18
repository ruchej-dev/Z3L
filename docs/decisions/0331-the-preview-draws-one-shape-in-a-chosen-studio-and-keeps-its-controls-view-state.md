# 0331. The preview draws one shape in a chosen studio, and its controls are view state

- Status: Accepted; implements ADR 0322's preview scenes and swatch controls for U203
- Date: 2026-12-18

## Context

ADR 0322 decided that a preview model is an ordinary mesh bundled with the program, that the
swatch offers three studios and a model picker, and that live/pause, render once, resolution and
pinning the selected asset are view state. The preview of U198 drew one fixed scene of three
shapes in one studio, ignored the shape, environment, resolution, live and pin controls the pane
already drew, and surfaced a tracing refusal only in the log.

## Decision

- **The preview draws one shape at a time, in the environment chosen.** `PreviewSpec` gathers the
  window's view state — camera `PreviewView`, `PreviewShape` (flat board, cube, sphere, model),
  `PreviewEnvironment` (dark studio, studio room, light studio), the `PreviewModel`, the output
  size and samples — and `material_preview::scene_of` builds one `SceneFrame` for it: the selected
  shape wearing the draft material, standing in the studio's geometry and lights (the room adds a
  back wall and two rectangular softboxes as `Lighting::areas`; the uniform environment radiance
  is the final render's own `Settings::with_environment` level per studio).
- **Built-in preview models are ordinary meshes in `assets/preview/`, embedded in the binary.**
  Three binary STL models of our own geometry — handle, support, carving — are `include_bytes!`
  into the shell; they carry no texture or material because the draft material under edit is what
  the model wears. A person's own model is picked from the Model shape's `Choose model…` button
  (`PickMode::PreviewModel`), read with the project's own import reader (STL or binary glTF),
  fitted into the preview box in the mesh's own coordinates (never a scaled placement), and never
  enters a document or a library.
- **A missing or unreadable model is a readable refusal.** The preview worker keeps the sentence
  and the shell passes it to the material window's notice; the message names the path and the
  reader's reason. A missing built-in would be named by its resource path the same way. A missing
  texture keeps the existing rule: the material draws its flat colour and the refusal is logged.
- **Every swatch control is view state and reaches the worker as one request.**
  - Resolution (512, 1024, 2048 px) sets the traced size (`PreviewSpec::at_resolution`: 256×178,
    360×250, 512×356 at 12 samples per pixel).
  - Live/Paused: paused stops requesting new traces; `Render once` traces one frame with the
    current draft and settings even when paused (`force`).
  - Pin: while pinned, the shell keeps requesting the material the picture on screen shows rather
    than the newly selected draft, so a comparison does not lose the pinned asset.
  - Reset camera is the existing `PreviewView::default()` button; orbit and zoom stay view state.
  Each still goes through `final::run` — the same tracer that draws the picture.
- **The shape, environment, model and camera pickers are the pane's icon buttons and small
  selectable rows** in the preview column: the Model shape adds the built-in model row and
  `Choose model…`, naming a chosen user model under it.

## Consequences

- `render_with` (the CLI `z3l materials preview` and the tests) draws the flat board in the dark
  studio at the window's middle resolution unless a spec says otherwise.
- Built-in models are ours and regenerable; the owner's proper models replace the files in
  `assets/preview/` without a code change.
- The preview stays out of the document, the library and undo: every control is a field of the
  window or of `PreviewSpec`.

## Related

- [0322](0322-preview-models-are-bundled-textured-meshes-and-the-swatch-has-render-controls.md) —
  preview models and the swatch controls.
- [0319](0319-render-assets-have-an-immutable-type-and-the-material-window-is-an-asset-editor.md) —
  the window layout.
- [0208](0208-a-renders-ranges-are-handed-in-as-bounds.md) — the trace settings the preview shares.
