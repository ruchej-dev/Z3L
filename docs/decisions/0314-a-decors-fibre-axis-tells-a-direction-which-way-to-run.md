# 0314. A decor's fibre axis tells a texture direction which way the grain runs

- Status: Accepted; amends 0306 and 0307 — the material library schema moves to 5
- Date: 2026-12-17

## Context

U183 gave a panel a texture direction (`AlongLength`, `AlongWidth` or `Angle`) and a material record a
default direction, but the composition rotated the picture's width (`U`) as if every scan's grain ran
along `U`. The workshop's six EGGER pictures are portrait (951 × 2048) with the fibre along the
picture's height (`V`), so a panel with no direction drew horizontal grain on an upright door and the
workaround was to set `along_width` on every board (U185). A square wood scan and the striped
wallpaper have their fibre along `U`, so the fix cannot be a global turn: the record must say which
picture axis its fibre runs along.

## Decision

- **The decor record names its fibre axis.** `materials::Decor` gains `fibre: FibreAxis` —
  `Width` (the picture's `U`, the default) or `Height` (its `V`). The wire spells it `"fibre":
  "width" | "height"`, defaulting to `width` when absent; the material library schema moves to 5 and
  `UPGRADABLE` lists 2, 3 and 4 so the explicit upgrade path keeps the old bytes
  (`library.json.v<schema>.bak`) as ADR 0306 requires. The standard library is rewritten at schema 5
  with `width` on every square picture; the workshop's EGGER records are set to `height` after each
  picture's own gradient check (`h1189-st10` was set by its visual grain, not its mean gradient).
- **One composition, `scene::Decor::uv3_with`.** The fibre axis pre-turns the picture's frame by a
  quarter turn when the grain is along `V`, and then one rotation places it: a panel or record
  direction of `0°` (`AlongLength`) puts the fibre along local `+X`, `AlongWidth` along `+Y`, and an
  angle anticlockwise from the length. With no direction a `Width` fibre keeps the quarter-turn
  mapping it always had, while a `Height` fibre is turned a quarter turn so its default grain runs
  along the length; clearing the panel's direction returns to the record's default direction. Both
  the viewport and the tracer read the same coordinate.
- **The window and the panel card author it.** The material window's decor section draws the fibre
  axis beside the turns and projection; the panel card's direction row already draws the panel
  direction, and a panel that names one overrides the record. The Basis importer reads a panel's
  `TexDir` (1 along the length, 2 along the width) and non-zero `TexAngle` radians as its
  `decor_direction`; the field names are measured, and the axis names follow that common default.
- **The order package's grain column follows the panel's own direction.** `AlongLength` writes
  `length`, `AlongWidth` writes `width`, and a panel with no direction or an angle writes `none`
  because the version-1 cutting-list contract carries those three values and no angle.

## Consequences

- A workshop whose library declares schema 2, 3 or 4 upgrades explicitly to schema 5, and its
  records written before the field keep their fibre along the picture's width.
- A portrait scan marked `height` shows grain along the length of a door with no panel direction, and
  a panel direction turns it outright; a square scan and the wallpaper keep their old coordinate.
- The Basis import carries the panel's stated direction onto the imported board; the importer's
  axis reading is recorded here so a contrary sample changes one small function.

## Related

- [0307](0307-a-panels-texture-direction-is-document-data.md) — the panel direction this fibre axis
  composes with.
- [0306](0306-a-workshop-material-library-upgrades-explicitly.md) — the explicit upgrade path the
  schema-5 bump uses.
- [0216](0216-a-decor-is-the-boards-picture-its-size-and-its-grain.md) — the decor record and its
  grain.
