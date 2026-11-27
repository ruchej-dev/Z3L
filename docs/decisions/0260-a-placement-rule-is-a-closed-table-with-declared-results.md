# 0260. A placement rule is a closed table with declared results, checked when its package loads

- Status: Accepted
- Date: 2026-11-27

## Context

ADR [0150](0150-machining-is-derived-and-rules-are-tables.md) decided that a fastener pattern and a
supplier's hinge table are `RuleTable` records — typed axes, typed cells, no expressions — checked
for completeness and overlap when a package loads, and answered through an owner chain. It left the
shape of the table open: how a cell carries more than one value (a hinge answers a plate, a cup
distance and a setback), how a continuous axis is tiled, how the chain knows that two tables answer
the same rule, and where a written table lives in a package.

O11 measured that nothing of this existed: `crates/catalog` knew registries, records, sets, units,
folders and overlays, and no table.

## Decision

**A table is a file the manifest names.** A package carries `rules/<id>.json`, each with a version,
and its `manifest.json` lists every id under `rules`. A file the manifest does not list, and a
listed id without a file, are both refusals: a manifest that promises a table the folder does not
carry would leave a reader answering half of what the package says it has. The manifest schema moves
to 2 (ADR [0096](0096-before-the-first-release-the-format-has-no-past.md) — the old loader is deleted, not
migrated).

**A table declares what it answers, and each cell answers it.** A table has a `result`: a list of
fields, each with a slug, a type and whether every cell has to answer it. The types are closed — a
length, a number, a count, a slug of a declared closed list, a record, a set of positions — because a
consumer reads them and a new type is code, not data. A cell is a key per axis and a value per field
it answers. A hinge cell therefore answers `{plate, cup, setback}` and a System 32 cell answers
`{length, pattern}`; a single closed scalar per cell could not.

**An axis is a closed list, a grid or a range.** A closed list holds words or numbers, a grid is
`min`, `min + step`, … with both ends on it, and a range is continuous. A span on a list or a grid is
inclusive and ends on a value the axis holds; a span on a range is half-open, `from..to`, so
`[0, 6)`, `[6, 12)`, `[12, 18)`, `[18, 24)` tile `0..24` without a value claimed twice. A point is
not a key of a range: it would cover a single base unit of a continuous quantity.

**The chain matches a rule, not a name.** A table names the `rule` it answers (`side-panel-pattern`,
`cup-hinge`) beside its own `id`. The item's own table answers first, the prototype's next, the
workshop standard's last; two tables answering one rule for one owner are refused at load, because
the chain would otherwise be a coin toss. The prototype step answers nothing until the prototype
records land (Q1, Q2) — a table may name its prototype already.

**A fastener pattern describes its row instead of enumerating it.** It carries a pitch, an edge
setback, a least corner distance and either a fixed count or "as many as fit"; the positions follow
from the panel's span, so a table does not grow a row per panel length. A setback nearer the edge
than the corner distance it promises, a zero pitch and a counted row of no positions are refusals.

**Everything is checked at load, and the refusal names the axis and the value.** Completeness is
decided by cutting the axes' product at the cells' own boundaries, so a gap is reported with the
axis and the first value nothing answers, and an overlap with the axis and the value two cells claim.
A key off its axis, an omitted required result, a value of the wrong type, a slug outside its list
and a record the directory does not carry are each a sentence naming the table, the cell and the
field. Record references are checked in `Catalogue::with_rules`, the first point that holds a table
and the directory together; everything else is checked in `RuleTable::new`, which needs no
directory.

## Consequences

- A package that is incomplete fails when it loads, with the axis named, instead of drilling a hole
  in the wrong place — the property ADR 0150 asked for, now enforced by code.
- A consumer applies a table with a value per axis and gets a cell; it never interprets a rule, and
  it cannot see an unanswered combination.
- No expressions means a shop habit that needs arithmetic cannot be written until a result type or a
  template is added; the line is redrawn by a further ADR, as ADR 0150 already says.
- What a table's answer *does* — the hardware instances and the machining it causes as one undo
  entry — is not part of this record. It waits for the instance node (O13) and the designed
  operations (O14); until then a table answers positions and a cell, and nothing writes them into a
  document.
- The catalogue deliberately keeps no package name, so a card can say which *table* answered but not
  yet which package it came from; the loader's refusals do name the package and the file.
- The pattern carries pitch, setback, minimum corner distance and a count. Symmetry and a row per
  shelf are not expressible yet; the domain document lists them, and adding one is a field, not a
  new mechanism.

## References

- ADR [0096](0096-before-the-first-release-the-format-has-no-past.md),
  [0148](0148-a-nomenclature-directory-is-a-set-of-packages.md),
  [0150](0150-machining-is-derived-and-rules-are-tables.md).
- `docs/domain/technology.md` — §5, the families and the chain; §9, the acceptance tests.
- `crates/catalog/src/rule.rs` — the table, its checks and the pattern's positions;
  `crates/catalog/src/wire.rs` — the written form; `crates/catalog/src/source.rs` — the load.
- Plan: O11.
