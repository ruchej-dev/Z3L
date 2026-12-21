# 0307. A panel's texture direction is document data: along its length, along its width or at an angle

- Status: Accepted; scene schema moves to 51 and the material library schema to 4
- Date: 2026-12-16

## Context

K3-Mebel's parameter cards state a texture direction for non-isotropic textures: along one end of
the panel, along the other end, or by an angle, with an ignored state (the wiki pages
"Параметры ящиков", "Распашные двери", "Системы дверей (8.0)" and "Параметры группы ящиков (8.0)").
Z3L had a decor turn count and a per-node mapping — a scale, an offset and quarter turns — but no
way to state a direction along the panel's length or width or at an angle, so grain direction could
not be authored the way a workshop expects (U183).

## Decision

- **A typed direction on the panel.** `model::DecorDirection` is `AlongLength`, `AlongWidth` or
  `Angle(Degrees)`. Length is the panel's local `+X` and width its local `+Y`; an angle is measured
  anticlockwise from the length and accepted in `0°..360°` (0 to 359 999 millidegrees). An angle
  outside that range is refused by a sentence naming the value and the range.
- **It is panel data beside the material slot and mapping.** `Panel::decor_direction` is optional
  and written only when present: absent means the material record's default direction, and when the
  record names none the quarter-turn mapping as before. Along K3's `B` end is `AlongLength`, along
  its `D` end is `AlongWidth` and by angle is `Angle`; the edge letters are K3's and are not ours.
  The scene schema moves to 51 (ADR 0096: the old loader is deleted and the golden and recipe
  scenes are regenerated).
- **The material record may name a default direction.** `materials::Decor` gains an optional
  `direction` field for an anisotropic decor, written as `"along_length"`, `"along_width"` or
  `{"angle": <millidegrees>}`. The library schema moves to 4; schema 2 and 3 still read field for
  field under the current reader, so `UPGRADABLE` lists both and the U181 upgrade path upgrades them
  (ADR 0306). The standard library is rewritten at schema 4.
- **One composition of the decor coordinate.** The projection produces `(u, v)` in millimetres of
  the node's own frame; the node mapping's offset is subtracted along the node's own axes; the
  coordinate is rotated once — by the panel's direction when it names one, otherwise by the
  record's direction when it names one, otherwise by the record's quarter turns plus the mapping's
  quarter turns; the result is divided by the tile width and height. `0°` (along the length) leaves
  the picture's U along local `+X`; `90°` (along the width) turns it so U runs along local `+Y`;
  an angle rotates it anticlockwise by that angle. Clearing the panel's direction returns to the
  record's default direction and then to the quarter turns.
- **One command, one card row.** `node.decor_direction.set` `{ node, direction }` writes or clears
  the panel's direction in one revision and one undo entry, refusing a non-panel or the root by
  name; the panel card's Surface section draws `Default`, `Along length`, `Along width` and `Angle`
  (with a degree field) beside the render material slot where the material is chosen, the inventory
  row is `Card`.
- **The guide and the wiki state the K3 behaviour.** `engine::guide()` gains `texture_direction`
  with the three choices, the angle range and the command; the developer wiki's opening chapter
  notes the K3 behaviour in the reader's language.

## Consequences

- A maker authors grain direction where the material is chosen; the viewport and the final tracer
  read the same rotated coordinate and therefore show the same stripes.
- Scene schema 51 and library schema 4: old scene files stop opening (ADR 0096) and the checked-in
  scene and catalogue fixtures are regenerated; a workshop library of schema 2 or 3 upgrades through
  `z3l materials --upgrade` or the material window with its old file kept as the backup.
- A record's direction and a panel's direction compose by replacement, not by addition: a panel
  that names a direction overrides the record's default; the quarter turns remain the fallback when
  neither names a direction.

## Related

- [0306](0306-a-workshop-material-library-upgrades-explicitly.md) — the explicit library upgrade
  that carries schema 3 to 4 with its backup.
- [0216](0216-a-decor-is-the-boards-picture-its-size-and-its-grain.md) — the decor tile size and
  the grain the direction turns.
- [0252](0252-a-nodes-decor-placement-is-its-own.md) — the per-node scale, offset and quarter turn
  the direction sits beside and overrides.
- [0096](0096-before-the-first-release-the-format-has-no-past.md) — why the schema bumps drop the
  old loaders.
