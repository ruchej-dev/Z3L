# 0281. The transform modes are the bottom bar's, and a cell wears the key that arms it

- Status: Accepted; moves the band ADR 0113 and U115 put in the header, and gives the picker of
  ADR 0280 its place beside it. The keyed cell face is superseded by
  [0284](0284-the-transform-band-is-drawings.md): the cell is its glyph alone and the key is the
  first thing the hover says
- Date: 2026-12-12
- Governs `crates/ui/src/transform.rs`, `crates/ui/src/inventory.rs`, `app/src/header.rs`,
  `app/src/view_cluster.rs`, `app/src/document.rs`, `app/src/frame_tests.rs`

## Context

The owner, 2026-12-11: *the tools a maker reaches for with the hand are at the top of the screen while
the scene and the view controls are at the bottom; the bottom toolbar is where a 3D editor keeps its
transform tools, and the axis picker belongs beside them rather than in a corner of its own.*

The five mode cells were words in the header's right cluster (U115), where they already filled the
narrowest window the shell opens: 290.5 pt of the 300 the band was allowed in Russian, which is why
the cells printed their words alone and kept the key in the hover. ADR 0280 added the axes switch to
the viewport cluster's row and recorded that it would move with the five modes when they did.

Measured before the first edit (`plan/notes/U153.md`):

1. The row that holds the modes, the picker and the view's controls needs **860 pt** of one line,
   and the narrowest window is 640 pt wide: 616 pt of row after the cluster's own offsets.
2. A row cannot fold instead. `egui`'s wrapped layout wraps between *widgets*, and the two bands in
   this row — the modes and the display styles — are surfaces, so a wrapped row laid itself out
   767 pt wide over a 640 pt window and hung 32 pt off its left edge.
3. The cluster's two lines fit: **485 pt** at 640, in both languages, with the picker on the upper
   line and the view's own controls on the lower one.

## Decision

**The five modes are the bottom bar's, they read as one band, and each cell wears its key.**

- `TransformMode::cell` draws the cell: the gesture's glyph once its artwork exists and its key
  beside it. The words are in the hover — the sentence that separates the free gesture from its
  measured twin (`Move` and `Object` are one word for two rules, ADR 0147) — and in the node menu and
  on the Settings page, which print the mode's name. The accessible name is that same hover, because
  a screen reader reading `Shift+W` names a keymap and not a gesture.
- **The key is the face because the bottom bar has room for it and the header did not.** The key
  reads at any width and in either language, which is what lets five cells sit beside the picker.
  U154 replaces the four placeholder faces with glyphs; the key stays beside the glyph.
- **The tool band is its own line.** The cluster is two lines: the transform tools above — the axes
  picker of ADR 0280, drawn only for the two free gestures, and the five mode cells — and the view's
  own controls below, in the order they already had. One line measured 860 pt of the 616 the
  narrowest window allows, and the row cannot fold a band (measured above).
- The press asks the shell for the mode (`ClusterAction::SetMode`); the mode stays the window's view
  state, so no command, no revision and no undo entry is involved (ADR 0113).
- The header keeps its tabs and its right-hand actions; it loses the band, its group name and the
  width the band asked for.

## Consequences

- The gesture is one press away at the model rather than at the top of the screen, and the picker is
  next to the handles it changes instead of in a corner of its own.
- The bar is ~64 pt tall instead of ~34 and covers that much more of the scene's bottom edge: a
  headless frame test that dragged a frame's far corner had to wind the view two notches back, and a
  maker loses the bottom centre of the viewport to chrome. U155 (the shading band becomes one cell) is
  what gives the bar room back.
- The row is no longer as wide as the window when the picker comes and goes; it re-centres, because a
  floating surface is anchored to the bottom centre. The tools line is the narrower of the two, so the
  bar's width and height do not move with the mode — only the upper line shifts within it.
- A band of keys is read with the pointer at first: the words are in the hover, the node menu and the
  Settings page. The four cells without artwork draw their keys alone until U154 draws them.

## Related

- [0113](0113-the-transform-mode-is-a-window-value.md) — the mode is the window's view state.
- [0147](0147-the-two-move-tools-are-two-tools.md) — the free gesture and its measured twin are two
  tools, which is why the cells keep a sentence in the hover.
- [0280](0280-the-free-gizmos-answer-in-the-pieces-own-axes.md) — the axes switch the picker draws.
- [0119](0119-the-armed-tools-card-follows-the-pointer.md) — the tool card the cluster shares the
  bottom of the screen with.
- Plan: U115 (the band in the header), U152 (the picker), U153, U154, U155.
