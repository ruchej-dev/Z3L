# 0256. A price and a stock count arrive from a named source, and a record may have several

- Status: Accepted; revises `nomenclature.md` §11 and the one-overlay-per-record rule of ADR 0148
- Date: 2026-11-27

## Context

`§11` gave a price to the record and a stock count to an overlay, and `Catalogue::with_overlays`
refused two overlays that count one record. That held while a workshop had one supplier per material.
It does not hold for a board: one decor is bought from two or three dealers at once, each with its own
price list and its own stock, and the current rule cannot say so — it refuses the second list.

The two questions are separate, and both already arrive from outside. A **price list** moves slowly
and belongs to the supplier. **Stock** moves daily and belongs to one warehouse. Both are overlays;
what is missing is that an overlay may share a record with another overlay of a different source.

## Decision

- **The record keeps the shop's own price and nothing else.** The `price` property stays one value
  with provenance (`typed` or `imported`), and it is what an order package costs a part from.
- **A supplier's price is a quote in an overlay.** `source` names the system; the card shows the
  shop's price first and the quotes under it. `Catalogue::quotes(id)` answers every source's price;
  `Catalogue::price(id)` answers the record's own.
- **The preferred source is the workshop's setting, not the record's.** The shell supplies it; the
  catalogue holds no preference, exactly as it holds no clock and no language.
- **Stock is per source.** Two overlays count one record only when they name the **same** source, and
  that is refused naming both files. `Catalogue::on_hand(id, source)` answers one source, and the card
  sums the sources it chooses to sum — no total is stored and no query hides which counts it added.
- **An importer writes an overlay and never a record.** A supplier's price list is one overlay write
  and one revision, so importing a list never restamps the shop's own price.

## Consequences

- `overlay.rs` gains a price flavour beside stock; `with_overlays` narrows its uniqueness to the
  source; `import.rs`'s batch targets an overlay instead of a record's property.
- The order package keeps reading the record's own price; a quote never reaches an export.
- The card grows a *Where to buy* block: source, price, date and stock, with the preferred source
  marked, and the danger ink for source that a workshop's settings name and no overlay carries.
- `nomenclature.md` §11 is rewritten for the shape, and §14 gains the price overlay's file. O24
  carries the code.
