---
name: workshop-output
description: "Check or export a Z3L workshop order package: cut-list parts, banding, stock sheets, grain, fittings, joints and machining, or change the exporter contract with golden tests. Use when asked for manufacturing data, cutting lists, order prices, nesting inputs or CNC export; distinguish the implemented order package from unimplemented layouts and toolpaths."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: export
---

# Deliver verified workshop data, not invented production instructions

## 1. Choose the output

| Requested job | Current route |
|---|---|
| Parts, edge banding, fittings, joints, machining, stock and costs | Read/export the order package |
| Drawing/views/dimensions | drafting; model remains authoritative |
| Actual sheet layout, sheet count, CNC toolpaths/postprocessor | Not produced by the order-package contract. Explain the missing step and ask for the target system/format; do not generate fake NC/DXF or estimate sheet count as a fact. |
| Fix panel geometry, mating or hardware record | panel-geometry-feature, interior-placement, material-library/catalogue as appropriate; fix the source then export again |

Read AGENTS.md §§1, 4 and 8, `docs/domain/order-export.md` and the Order package row of
`plan/map.md`. The current contract is the manifest/table source, not a customer's spreadsheet.
For a command or class, consult project-knowledge before creating a new exporter path.

## 2. Inspect the saved scene before exporting

1. Confirm the saved revision, intended products, catalogue/workspace and whether prices are requested.
   Use a copy; do not edit the owner's file or catalogue to make missing rows appear.
2. Run read-only checks on the same saved scene with the same binary and workshop catalogue:

```sh
z3l --version
z3l validate cabinet.z3l --json
z3l query cabinet.z3l parts
z3l query cabinet.z3l diagnostics
z3l query cabinet.z3l materials
z3l inspect cabinet.z3l --geometry
```

For a multi-product scene, run inspect for each intended product with `--product <id>` (discover ids from the tree); an unopened-product report is not complete.

3. Stop manufacturing release on a geometry failure, unresolved material/operation or unexplained
   missing part/fitting. Report the node id, issue, and whether the package can still be exported
   for review. A successful export alone does not certify constructability.
4. Distinguish catalogue ItemId (composite string) from scene node id and render material id.
   A render colour never supplies a stock record, board thickness, price or edge band.

## 3. Export through the implemented CLI

Choose a fresh output directory or filename. The directory writer is not atomic; it can leave
earlier files on disk after a failure, and it can overwrite existing table files. Use scratch
and publish the *complete* verified package only (see `crates/export/src/write.rs`).

```sh
z3l export cabinet.z3l --out work/cabinet.fcpkg
z3l export cabinet.z3l --out work/cabinet.json --format single
# Deterministic regression output (no clock-dependent price verdict):
z3l export cabinet.z3l --out work/cabinet-test.fcpkg --no-timestamp
```

For a price review, an owner-approved age limit can be passed as `--price-max-age <days>`,
with timestamp enabled; absent price, currency or stock is a gap, not zero-cost stock.
Record exit code, stdout/stderr and the actual written paths; do not report a partial directory as valid.
The parser and dispatch live in `app/src/cli.rs` (export_args, export). The headless export
opens the same default catalogue as the editor; it does not accept a guessed order id or CNC flag.

## 4. Read the manifest first and validate its tables

- Check format furniture.order, major version, document revision, units, rules, table names,
  keys, counts and columns. Directory form has JSONL + CSV; single form embeds the same manifest
  and tables. Read JSONL as contract, CSV only as presentation.
- Lengths are integer µm; angles mdeg; areas mm²; money minor units of manifest currency.
  Convert for people only, retain raw values for checks. Do not copy a static table list: use
  `crates/export/src/table.rs` (TABLES) and the emitted manifest.
- Reconcile parts with products, nominal vs measured cut sizes, core area, grain and nesting.
  Use the exported resolved values; never re-derive dimensions from triangle bounds.
- Reconcile banding by actual edge/corner/segment and catalogue id, length and included_in_size.
  Check contours, machining and profiles in panel-local coordinates. Missing/unsupported machining
  is not permission to invent a cut or a tool.
- Fittings and joints are separate purchases, with counts derived from their own layout rules;
  pure interior assets are not commodity lines. Missing quantity or price must remain a gap.
- Sheets list usable stock dimensions after trim, grouped by material; no geometric nesting or
  sheet count. Do not divide part area by sheet area and claim a saw-ready layout.
- Read price_date/price_stale, money and timestamp together. No timestamp means no clock-based
  stale verdict. Inspect unpriced plain boards and missing stock; never label zero as free.
- Verify every declared file exists, JSONL row count matches manifest, key uniqueness and column
  shape match table declarations, referenced ids resolve where required by the contract. Compare
  two no-timestamp exports from the same scene/catalogue when determinism matters.

## 5. When changing the exporter itself

1. Trace field in document/model → resolver → table row → manifest → writers. Read
   `crates/export/src/lib.rs`, `crates/export/src/rows.rs`, `crates/export/src/table.rs`,
   `crates/export/src/manifest.rs`, `crates/export/src/write.rs`.
2. Keep the table declaration and row in sync. An appended column is compatible; renaming,
   removing or re-uniting a column is a major version decision: ask the owner, record the ADR
   before editing. A reader must ignore unknown added columns/tables.
3. Prove with fixture and tests in `crates/export/src/tests.rs`: expected row, absent/unpriced
   record, deterministic ordering, JSONL/CSV/single parity, golden. Do not regenerate a golden
   just to make a regression pass. Explain the changed field and unit first.
4. Run narrow gates:

```sh
cargo clippy -p export --all-targets
cargo test -p export --lib
cargo test -p export --lib the_package_matches_the_golden
cargo test -p export --lib two_exports_of_one_revision_are_identical
cargo xtask ci
```

Update domain contract and map if shape changes; regenerate knowledge index when entries change.
Keep plan/state changes in the task tool and log a changelog line only for visible behavior.

## Done report

Record binary version, scene path/revision, catalogue context, package path, table counts,
unresolved diagnostics and absent price/stock, checks actually run, and manufacturing exclusions.
Only deliver the order package for its declared use. If no real checkout/binary/stock is available,
say what is unverified and what the owner must provide.
