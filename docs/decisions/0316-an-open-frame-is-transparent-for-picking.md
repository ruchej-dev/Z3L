# 0316. An open frame is transparent for picking, and its edges pick the frame alone

- Status: Accepted; amends 0100 (the frame picks) and 0137 (envelope shapes in a band)
- Date: 2026-12-18

## Context

The owner's report: clicking through the carcass selected everything inside. `SceneFrame::pick`
answered a click in the empty space of *any* product by its reserved volume, open or closed, and
selecting the product node highlighted every part below it. A maker working inside an open frame
therefore clicked empty space to clear the selection and got the whole cabinet highlighted instead;
the frame's own drawn lines were not the way to pick the frame.

## Decision

**An open frame is transparent for picking.** The product the session works in (`Open`) leaves the
volume test entirely: a click in its empty space is empty space and selects nothing (or whatever
lies behind the box). Only its **drawn lines** answer — the base outline ring, the top ring and the
corner verticals — within the same pick radius a line chain uses, after solids and chains, so a
part under the pointer still wins.

**Picking an open frame selects the frame alone.** The picked product's envelope takes the
selection ink and the screen-space selection outline; its descendants are not expanded into the
highlight, so no part is tinted or outlined with it. The frame's own node is what a move or a card
acts on.

**A closed frame still picks everything.** `ClosedEmpty` and `ClosedWithParts` keep ADR 0100's
rule: a click anywhere inside the reserved box (outline tested, not its bounding box) selects the
product as one object, the innermost volume wins among nested products, and every part below it is
highlighted with it. A closed piece with parts draws no lines and is still picked by its interior.

**A band over an open frame is transparent too.** `SceneFrame::band_hits` reports no shape for an
`Open` envelope, so a rectangle over the empty part of the open piece takes the parts inside it and
never the frame; a closed piece is still a shape a band can take whole.

## Consequences

- The pick keeps two paths for one node kind: closed by volume, open by edges (`ray_hit_product_envelope`
  and `ray_hit_product_envelope_edges` in `crates/scene/src/ray.rs`).
- Selecting a product by its edge or through the tree reads differently when it is open: only the
  envelope is highlighted, because the parts are selectable in their own right.
- ADR 0100's "a click inside the piece on empty space selects the frame" now holds for a closed
  piece alone; the open frame is picked by its edges, as a chain is.
- The envelope carries an optional pick ink (`ProductEnvelope::color`) that the renderer dashes its
  lines in and the shell repeats as the screen-space outline.

## Related

- [0100](0100-a-frame-is-created-opened-and-drawn.md) — the frame lifecycle this amends.
- [0137](0137-a-rubber-band-selects-by-the-direction-it-is-dragged.md) — the band, whose envelope
  shape is now closed-only.
- [`docs/domain/products.md`](../domain/products.md) — §9 states the same rule.
