# 0332. The inspector follows the asset type, and an Emboss card edits the descriptor

- Status: Accepted; implements ADR 0319's type-aware inspector for U201
- Date: 2026-12-18

## Context

ADR 0319 and ADR 0328 made Surface and Light immutable asset types with their own fields, ADR 0320
and ADR 0324 gave a Surface a procedural emboss, and U198–U202 built the window's layout, the
rendered-parameter audit and the preview. The inspector still showed a Light as colour + strength
only — no temperature mode, mask, directionality, near fade or two-sided switch — and no Surface
card edited its emboss. The Light's fields were carried through the draft but had no control.

## Decision

- **The inspector is drawn from the asset type and never offers a type switch.** A Light's whole
  inspector is its Emission card: a temperature-mode switch that replaces the colour row with a
  kelvin field (one colour field at a time, 1700–25000 K), intensity `0..=1000`, directionality
  `0..=1`, near fade start and end in millimetres (`0..=10 m`), a two-sided switch and the
  emission mask map slot (a compact slot with its picture, ellipsis picker and trash icon, like the
  decor and normal-map slots). A Light shows none of the Surface's cards (Base, Decor, Normal map,
  Coat, Emboss). A Surface shows its own cards only and no Light control.
- **A Surface's Emboss card edits the whole descriptor.** An `Emboss` checkbox turns the relief on
  (a new one starts from the `ST10` preset) or off; the card shows the pattern picker (Custom
  first, then the sixteen built-in preset codes), and — while emboss is on — depth (0–2 mm), tile
  size (10–2000 mm), grain angle (0–359.9°), seed, ridge roughness and valley contrast, each through
  the shared scrubbing field. Choosing a preset brings its default depth, roughness, contrast, seed
  and pattern; choosing Custom keeps the current row so the card then exposes the raw generator
  settings — micro, film, pebble, bands, fine lines, warp, band and fine weights, breaks, band
  shape, valleys, fibre weight/stretch/warp/shape, pores count/length/width/depth/jitter/shape,
  cracks count/length/width/depth and the roughness-noise weight. Knot positions stay the
  pattern's own (no list editor in this card). Every control maps to a validated record field; a
  refused value is a sentence in the card and nothing is written until Save.
- **Save and Reset keep their single meaning.** Save files the draft; Reset discards it, or for a
  standard record removes the workspace override and brings the embedded record back — the new
  Light and Emboss fields round-trip through the draft like every other field, so an override that
  changed them is restored by the same Reset.
- **A picked mask picture is a shell act.** `Act::PickMask(MaterialId)` opens the same picture
  picker the decor and normal map use; the shell copies the picture into `textures/` and hands the
  path back, and the list chips decode a Light's mask picture the way they decode a decor.

## Consequences

- `materials::Emboss::replacing_kind` lets the editor rebuild a descriptor with its pattern
  replaced without resetting the user's tile/depth/angle/seed/roughness/contrast.
- The Light's `Editing` fields, round-tripped since Y18, now have their controls; the Emboss
  card and the mask slot are the last of the renderer's fields the window did not expose, so the
  parameter audit ("everything shown is rendered") holds for both types.

## Related

- [0319](0319-render-assets-have-an-immutable-type-and-the-material-window-is-an-asset-editor.md) —
  the immutable type and the inspector rules.
- [0328](0328-a-light-asset-carries-its-emission-controls-and-an-emitting-face-is-a-light-source.md) —
  the Light controls.
- [0329](0329-a-procedural-emboss-generates-its-normal-and-roughness-map-from-the-record.md) —
  the emboss descriptor.
