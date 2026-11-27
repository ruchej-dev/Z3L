# 0257. The catalogue window navigates: tabs, a folder tree, a virtualized table and a card

- Status: Accepted; shapes O26–O30 and the window's own section of `docs/domain/nomenclature.md`
- Date: 2026-11-27

## Context

The window today has two views behind a switch: a flat list of names grouped by kind, and a read-only
registry view. The list is built inside the frame — `catalogue.rs::tree` collects every record of
every kind into a fresh `Vec`, lowercases each name for the filter and sorts the result — and it draws
every row inside one `ScrollArea`. At the starter package's five records that is invisible; at a
supplier's ten thousand it is noticeable; at the million rows a chain imports it is the difference
between a window and a stall.

The scale is not hypothetical. One board maker's decor list is tens of thousands of rows, a series
catalogue is tens of thousands more, and a workshop that connects a supplier's package connects the
whole range at once. The person's question at that size is never "scroll to it": it is "find this
board" — by name, article, kind, supplier, folder.

What the window needs already exists as data. A folder is a registry row with a parent, a depth limit
of 16, and an *Unfiled* branch that must never hide a record (`nomenclature.md` §4.2). A kind composes
property sets (ADR 0255), so the table's columns are a query over the registries rather than a fixed
list in code. The crate answers `items_of_kind` and nothing paged.

Two costs are outside the window's reach and have to be named here because the layout depends on them:
the folder's revision is a hash over every file (`source.rs::revision`), and the watcher polls it
every 400 ms — at a million records the poll stops being cheap; and the load validates every record,
which is correct and is why it must stay off the frame path (ADR 0158, §13).

## Decision

**The window is one tab per surface, and its library tab is a navigator, a virtualized table and a
card.**

- **Tabs** replace the two-view switch: *Library*, *Registries*, *Packages*. A tab is a place, not a
  mode — the filter, the open folder, the sort and the selection survive a switch. A later surface
  (prices and stock, O24) takes a fourth tab rather than a corner of an existing one.
- **Navigator** (left): the folder tree as the registry rows author it, with subfolders to the depth
  limit, a count per branch, an *Unfiled* branch that is always drawn, and a switch between "by
  folder" and "by kind". The open branches and the switch are the window's view state, never a
  package's.
- **Table** (centre): the columns the record actually has — name, kind, decor, thickness, price,
  folder, archived — a sortable header, and only the rows inside the viewport are widgets
  (`egui_extras::TableBuilder`, already a dependency). The list stops being one widget per record.
- **Card** (right): the record's fields from its kind's sets, as O21 and O23 shape them, with the
  folder breadcrumb and the price's provenance above them.
- **Filter bar** above the table: one text field matched case-insensitively as containment over the
  name, the slug, the article and the external keys; a kind filter; a folder filter; an archived
  switch; and the count of what matched.
- **The query is a value and the frame draws its answer.** `catalog` answers `Query { kind, folder,
  text, archived, sort } -> Vec<ItemId>` in a stable order, plus the counts per scope, from an index
  built once per revision in `Catalogue::new`. The shell runs it on a worker — the pattern
  `catalogue_watch` already uses — holds one last answer and one pending answer, and the frame draws
  the visible slice of the last answer. A keystroke costs the worker; a frame costs its rows.
- **A frame never asks the crate for "everything".** The draw path calls the page and the counts and
  nothing else, and a test says so.
- **The window holds its view state**: tab, open branches, sort, filter, selection. None of it enters
  a package, exactly as a camera does not enter a document (§4.10's rule applied to this screen).

## Rejected

- **One tab per kind.** Kinds are registry rows: a workshop adds a fifth kind and the tab bar would be
  a second, hand-written list of them — ADR 0117's defect at a larger scale. Tabs name surfaces; the
  kind filter names kinds.
- **A long scroll of everything.** A million widgets in one frame is not a design. Virtualization is.
- **Fixed page boundaries with next/previous buttons.** A page that ends in the middle of a name makes
  "the next one" a button instead of a scroll; the id list plus a virtualized table keeps scrolling as
  the navigation, and the count line says how many matched.
- **A tree of kinds with folders under it.** Two trees fight: a kind says what a record *is*, a folder
  says where a workshop *looks for it* (§4.2). One tree, one switch.
- **A database or a server behind the window.** The directory is a folder a workshop copies and mails
  (ADR 0148, ADR 0158). The index is a projection of the files, not a second store.

## Consequences

- `catalog` grows the index, the query and the counts (O26); the window is rebuilt around them (O27);
  a folder is authored in the window and a record is filed by drag (O28); many records are selected
  and edited as one write (O29).
- The poll and the load are storage facts the window cannot hide: the revision must stop hashing every
  record file and a package must state its own stamp (O30). The load keeps validating every record
  once, off the frame path; if that proves too slow, an index-backed snapshot is the next decision and
  is filed in `plan/questions.md`.
- `docs/performance.md` gains the rows this task family measures: a query over a million records, a
  frame's draw cost, a load, and a poll.
- `.pi/skills/ui-design/references/surfaces.md` gains the catalogue window; if the tab bar becomes a
  floating host it needs its row in `HOST_OWNERS` (`xtask/src/ui_rules.rs`).
- The registry view keeps its home in a tab and becomes editable in O23; the folder tree it draws is
  the surface O28 makes writable.

## References

- ADR [0148](0148-a-nomenclature-directory-is-a-set-of-packages.md),
  [0158](0158-the-directory-is-edited-by-a-window-of-its-own.md),
  [0255](0255-a-kind-composes-property-sets-and-a-record-is-filed-in-a-folder.md),
  [0256](0256-a-price-and-a-stock-count-arrive-from-a-named-source.md), [0117](0117-the-inventory-is-the-one-table-of-capabilities.md).
- `docs/domain/nomenclature.md` §4.2 (folders), §12 (packages), §13 (revision and hot reload),
  §15 (queries consumers use).
- `crates/ui/src/catalogue.rs` — the window as it stands; `crates/catalog/src/catalogue.rs`,
  `crates/catalog/src/source.rs`, `crates/catalog/src/write.rs` — the data and its writer.
