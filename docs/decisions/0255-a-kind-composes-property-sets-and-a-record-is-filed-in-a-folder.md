# 0255. A kind composes property sets and a record is filed in a folder, instead of inheriting from a parent kind

- Status: Accepted; answers the owner's taxonomy and shapes O20–O25
- Date: 2026-11-27

## Context

The owner described the shop's directory the way a shop speaks it: a sheet material; the kinds under
it (chipboard, MDF, HDF, glass); a maker's line at a thickness (`Egger 16 mm`); and the sheets of that
line by decor. He asked for the types to own their properties, so an entity in the program can hang
off them, and for standard and custom property sets beside a registry of units.

The directory today is one envelope with flat kinds, a closed trait vocabulary and one property
registry (ADR 0148, `nomenclature.md`). Those four levels can already be *records*, but they cannot be
*types*: a kind repeats every property row it shares with its neighbours, and a workshop cannot file a
record the way it looks for it.

Reading the four levels as four kinds does not work. Thickness and decor are a value with a range and
a list, not a type; a kind per thickness is a combinatorial table no consumer reads, because a
consumer asks `Trait::Sheet` and the reserved slugs and never the kind (ADR 0094). Inheritance of
kinds would also make a change to a parent silently reshape every child's card, add a load order
between packages, and put a cycle and a depth guard where none is needed today.

A comparable program's directory, as the owner described it, keeps a folder tree beside its records, a
value-set layer, and a system→user fallback for files. The first and the third belong here. The
value-set layer is that program's way around a relational store, and this directory is not relational.

## Decision

- **A kind's schema is composed, not inherited.** `Kind` gains `sets`; its accepted and required
  properties are the expansion of the sets it cites plus its own rows, computed once at load. Every
  consumer that asks `kind.accepts()` keeps its answer, so nothing downstream changes.
- **A property set is a registry row**: `code`, `slug`, `label`, and entries of `{ property, required,
  default }`. The starter package ships the standard sets (`sheet`, `sheet-material`, `linear`,
  `banding`, `price`, `purchase`); a workshop's set is a row in its own package.
- **A default is copied, never resolved.** When a record is created from a kind, its fields start at
  the set's default and are stored as the record's own. No read walks a parent: `board()`, `price()`
  and `select()` answer from the one record, exactly as they do now.
- **A folder is a registry row, and filing is not typing.** `Folder { code, slug, label, parent }`, one
  tree over the items; a record names one folder or none. A kind says what a thing **is**; a folder
  says where the shop **looks for it** — by application, by series, by supplier. No `param`, `mesh`,
  `engine` or `export` path reads a folder, so a workshop reorganises its tree without moving a single
  derived value.
- **A unit is a registry row; a quantity is not.** `Unit { code, slug, label, quantity, scale,
  decimals }`, where `quantity` (length, area, volume, mass, density, angle, count, time) is a closed
  enum in code and the units themselves are data. A value is always stored in the quantity's base
  integer — micrometres, square millimetres, grams per cubic metre, millidegrees, a count — and the
  unit only scales what a person reads and types. A record's unit must agree with its kind's
  `PriceUnit` trait, and a disagreement is a load refusal rather than two truths.
- **A length is typed in millimetres.** The card shows and accepts millimetres; the file keeps
  micrometres. A drag resolves to 0.1 mm, the resolution a shop works to, and the field carries the
  stored value whole and commits only text a person typed, so a value an import placed off the grid is
  not rounded by opening and saving the card. No float reaches the file.
- **The value vocabulary grows by what the shop measures**: `Bool`, `Number { unit, min, max }`, an
  ordered `Enum`, a `Set` mode (a list of values of the property's own type, ordered and without
  repeats) and `Asset { path, hash }`. There are no tuple tables: a named combination of values is a
  **record**, chosen through a `Ref`, and a list is a `Set` property.
- **An asset is a file inside a package**, named by a path relative to the package's root and a
  content hash. Reading an asset searches the workshop's own packages first and the package that
  declared the record second — the system→user fallback, and it applies to **files only**. Two records
  claiming one id is still a refusal (ADR 0148): a record overridden silently would change what a
  panel is made of.
- **The article is a reserved property slug**, not a field: the maker's own code, `article`, searched
  and matched by an importer, never an id.
- **A package may be read-only.** The directory's own list marks it; the window refuses a save into it
  and says so, and a record the shop wants to change is copied into the shop's own package, taking an
  id from that package's block (`nomenclature.md` §18.1).

## Consequences

- The registry file gains the sets a kind cites and the set, unit and folder registries; the item gains
  `folder` and `unit`. The schema bumps and the old loader leaves in the same change (ADR 0096).
- The starter package ships the standard kinds, sets, units and folders, and the sections the owner
  listed: materials, profiles and cutters, banding, components, assemblies.
- The catalogue window gains a folder tree beside the kind grouping, and its registry view becomes
  editable: kinds, sets, properties, units, folders. No other surface ever sees a folder.
- Nothing on the reading side moves: `board`, `banding`, `tool`, `material`, `price` and `select` keep
  their signatures and their rules.
- `docs/domain/nomenclature.md` §1, §3, §4.1, §4.2, §5.1–§5.6, §12, §14, §16–§18 carry the shape; the
  `plan/map.md` row is added when the code lands (O20–O23).
