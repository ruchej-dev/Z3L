# 0273. A bought system is one record, and its articles and prices are a matrix

- Status: Accepted; governs `crates/catalog` (the record envelope, `overlay`, `wire`, `view`, the
  import path), the part document's parameters, and the order package's article and price columns
- Date: 2026-12-08

## Context

The owner asked how a workshop actually buys an assembly unit, and answered it himself with a drawer:
the runners, the rails and the fixings are one article; the drawer has nominal lengths; the colour is
another axis; and **every combination has its own price**. A Blum box is 3 heights × 7 lengths × 4
designs, and the supplier publishes an article and a price for each cell. He said plainly that this is
the complexity he wanted out of the catalogue: he does not want to author an assembly unit of that
kind.

The tree cannot express it today, in three separate places:

- `NomenclatureItem` holds **one** price (`crate::price::Price`), so a record is one article at one
  amount (`crates/catalog/src/item.rs`).
- An overlay names **only** an item: `StockOverlay` is a `BTreeMap<ItemId, u64>` and a quote is one
  number per source (`crates/catalog/src/overlay.rs`), so the volatile half of the answer is keyed by
  exactly the thing a drawer system does not have — a single identity.
- The `assembly` kind is `Piece + Shop + PricePiece` with the `price` and `purchase` sets and nothing
  else (`crates/catalog/src/starter.rs:811`): a shop-made piece with no composition and no axes.

The prior art settled the shape by failing at it. K3-Mebel holds its assembly units in `NGoods`: 599
records, of which **347 carry a `.k3` model file and only 27 carry a size property**, because the size
went into the name — «Корзина 3-х уровн. для белья 360 мм» beside «…500 мм», «Сечение 16x100»,
«Толщина 22 мм». The parts bin became a cache of the generator's output, and it dragged two taxonomy
translation tables, a `(property, dictionary code) → (good, file)` join and a table of "virtual" forms
behind it (`docs/research/k3/NOMENCLATURE_DB.md` §5). The same company got it right where it mattered
commercially: their sales catalogue is a prototype plus a frozen parameter set plus an article, a price
and a file (`TCatalogModels`, 1030 rows over 148 prototypes) — a matrix of variants as a table beside
the definition, and not as records.

## Decision

**A bought system is one record; its axes are data; its articles, prices and stock live in a variant
matrix imported from the supplier; and a combination the matrix lacks is a sentence.**

- **One record per system.** «Blum TANDEMBOX antaro» is one item of a kind that carries `Piece` and
  `Bought`, whose properties are the system's own facts (box heights offered, load class, opening
  technology, front thickness range, minimum cabinet width, the purchase norm — a pair, a set) and
  whose part document is **one** model parameterised by the nominal length. A drawer at 270 and at
  500 is one document and two values, never two files.
- **Axes are declared, not implied.** A package declares the axes a kind may have
  (`nominal-length`, `box-height`, `design`), each with its ordered values; a record declares which
  axes it uses. An axis value is one of the property types we already have (an ordered `Enum`, a
  `Length`, a `Count`), so an axis list is data a workshop edits and never a code change.
- **The matrix is an overlay keyed by the variant.** A row is
  `(item, axis values) → article, price, currency, date, source, on hand`. It is written by importing
  the supplier's price list, whole, as one revision — the mechanism `§11` already describes for a
  price list, extended by a key. The record keeps no second copy of any cell.
- **A record with a matrix carries no `article` and no `price`.** Two articles on one record is a
  contradiction no reader can resolve, so the loader refuses a record that declares axes and also
  carries either reserved property, naming both. A record without axes keeps both, exactly as today —
  this is what a board decor, an edge band and a hinge cup are.
- **A missing combination is a refusal with a sentence**, naming the item, every axis value and the
  source: «TANDEMBOX antaro, terra, NL 500: no article in the price list». Never a zero, never the
  nearest cell, never a fallback to the record's own price — the shop would buy the wrong thing
  quietly, which is the one outcome a catalogue exists to prevent.
- **No bill of materials.** What is inside the supplier's box is the supplier's business and the price
  covers it. What the shop makes itself beside the bought set — the bottom and the back panel of a
  drawer — is a panel of the part document, cut to the size the same axes give it. A composition field
  on the record would be a second, worse part document.
- **Axes degrade to nothing.** A workshop with no price list types one row and is done; a system with
  a single length declares no `nominal-length` axis. The mechanism is optional in both directions, so
  nobody is made to keep a matrix to sell one drawer.

## Consequences

- `overlay.rs` stops being keyed by an item: a variant key becomes the row key of both the stock and
  the quote overlay, and a record with no axes is the degenerate key. The wire grows it, and the
  overlay file's `version` moves — before `1.0` the old files are not read (§4.5), which is the right
  price for the shape while no workshop holds one.
- `Catalogue::price`, `quotes` and `on_hand` gain the axis values they are asked about, and a card
  shows the cell it resolved and *which* axis has no row rather than an empty amount.
- The import path is the existing one — a row is matched by the record's external key and the axis
  values, applied as one overlay and one revision, and a refused row is reported on its own line.
- The instance in the scene stores the record and the chosen axis values as document data, never the
  article and never the price: a price list that moves must not move a saved scene, and a scene must
  not go stale when a supplier renumbers a cell.
- The order package's `materials`/`parts` rows carry the article of the chosen cell and the currency
  the matrix names, so the `article` column stops being empty for these records (§ of
  `docs/domain/order-export.md` that says "empty until the catalogue carries articles" becomes false
  for a system and stays true for a record without one).
- Selection (§10) gains one step for a slot that names a system: the axes are resolved with the same
  compatibility order, and a miss names the axis. This is the shape the hinge task needs — a cup, a
  plate and a cap chosen by facade thickness, overlay and opening angle are a system with axes, not
  three records that multiply.
- The starter package does not ship a system with axes: it ships the kind, so a package can, and a
  test builds a two-axis matrix in code the way it builds a board.
- What we do **not** build, and this decision is the place to say so: a record per size, a bill of
  materials for a bought set, "virtual" records that exist only to be generated, or a table
  translating between two taxonomies of one thing.

## Related

- [0256](0256-a-price-and-a-stock-count-arrive-from-a-named-source.md) — the overlay a matrix extends,
  and why a price has a source and a date.
- [0267](0267-a-record-carries-the-class-of-the-thing-it-is.md) — the record's class, and its last
  consequence: a hinge is a system chosen by four numbers, which is the same mechanism.
- [0149](0149-a-record-carries-its-part-document.md) — the one part document a system is
  parameterised by.
- [0120](0120-sheets-and-money-are-additive-in-the-package.md) — the currency and the money unit the
  matrix's cells are written in.
- [0271](0271-the-prior-art-corpus-is-checked-in-and-never-shipped.md) — the rule that governs what
  may leave the corpus this decision was reasoned from.
