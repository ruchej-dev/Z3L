# 0324. Procedural emboss presets are built in and calibrated on the owner's references

- Status: Accepted; records the owner's answer of 2026-12-18 about EGGER-like emboss presets
- Date: 2026-12-18

## Context

The owner supplied five reference images (ST10, ST28, ST29, ST38, ST36) and asked whether the
generator can produce a comparable wood figure rather than strokes. The earlier draft generated
line patterns; the refined prototype now builds a stream-function grain, pores aligned to local
grain, cracks and knots. The owner wants EGGER-like structures as built-in presets and the
generator settings exposed so a custom pattern can be created manually.

## Decision

- **The public EGGER structure classes are built-in presets** of the emboss generator: `PG`, `HG`,
  `PM`, `SM`, `ST2`, `ST15`, `ST9`, `ST10`, `ST12`, `ST22`, `ST28`, `ST29`, `ST38`, `ST37`, `ST33`,
  `ST36` (plus custom settings). Presets choose starting depth, anisotropy, band/fine frequencies,
  pore/crack/knot density and roughness contrast; the raw generator settings (`SKU`/kind, scale,
  depth, grain angle, seed, band/fine counts, warp, break amount, pores, cracks, knots, roughness
  contrast) remain editable so a workshop can author its own structure.
- **Height is the source and normal/roughness are derived** as ADR 0320 records; bump, normal and
  roughness stay consistent. Generated maps are cached by material revision and are not copied
  supplier assets.
- **Initial calibration is against the owner's reference images** (public structure examples for
  ST10/ST28/ST29/ST38/ST36) and the public descriptions; the owner will review the previews and
  finish tuning the presets together. Parameter values are not claimed to be exact EGGER data.
- **No supplier pixels, images, normal maps, text or code enter the tree or product.** Only our
  synthesis formulas and public class descriptions are used; any calibration sample the owner
  supplies later is used as evidence for numbers, not copied as an asset.

## Consequences

- Y19 ports the generator to Rust with the built-in presets and the editable descriptor; the
  preview contact sheet is the review artifact.
- The emboss card exposes preset and custom generator settings; every setting changes the
  rendered height/normal/roughness.
- Calibration is a continuing joint activity, not a one-time undocumented guess.

## Related

- [0320](0320-a-procedural-emboss-derives-height-normal-and-roughness.md) — algorithm decision.
- [0319](0319-render-assets-have-an-immutable-type-and-the-material-window-is-an-asset-editor.md) —
  the material editor.
- `docs/design/emboss.md` — algorithm and preset table.
