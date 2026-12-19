# 0306. A workshop's material library upgrades explicitly, and the old file is kept

- Status: Accepted; amends ADR 0096 for one file — the workshop's own `library.json` — and only by
  an explicit upgrade that keeps the old bytes beside it
- Date: 2026-12-16

## Context

U170 moved the render material library from schema 2 to 3 by adding one optional field
(`roughness_noise`). Under ADR 0096 a schema bump deletes the old loader, so when the owner opened
the editor with the workshop's `library.json` still declaring schema 2, the program refused the
whole file and drew the standard set while the six EGGER records stayed on disk unreachable until
the version number was edited by hand. The owner asked for a way forward inside the program rather
than a JSON edit (U181).

The schema-2 layout is not lost: the only field schema 3 added is optional in the current layout, so
the current reader accepts a schema-2 file field for field, and converting it is a version rewrite,
not a migration pass with old types. The shape that costs the least is a narrow exception to 0096
for the workshop's own library file, decided by the owner on 2026-12-16.

## Decision

- **Only the workshop's own `library.json` may be upgraded, and only by an explicit act.** Scene
  files, catalogue packages, settings and connected external libraries stay under ADR 0096: this
  build offers no conversion for them and never writes a file it was not asked to write.
- **Declining writes nothing.** The reader still refuses any schema other than the one this build
  reads, with the file, both schema numbers and — when the file can be upgraded — the backup sibling
  the old bytes would be kept as. Nothing upgrades on startup, on a reload, or by opening the
  window.
- **The upgrade is an operation of `materials::Store`.** It probes the declared schema first and
  refuses a file already current, a file newer than this build (never downgraded) and an older
  schema whose layout the current reader no longer accepts. A schema the current reader accepts
  (schema 2 → 3) is validated as one whole library with every picture checked; the old bytes are
  copied atomically to the first free sibling named `library.json.v<schema>.bak` (then `.2.bak`, …,
  so an earlier backup is never overwritten); the validated records are written in the current
  schema through the ordinary `Store::write`.
- **Two doors, both explicit.** `z3l materials --upgrade` on the command line and the material
  window's *Upgrade library* button, shown beside the refusal sentence with a *Keep the standard
  set* button that dismisses the offer and leaves the file alone. A refused upgrade leaves the
  sentence in the window and writes nothing.

## Consequences

- A shop whose library file was written by an older build keeps its records by one explicit act;
  the old file stays beside the new one as the backup that act names.
- The exception does not reopen a general migration policy: `UPGRADABLE` in `wire.rs` lists the
  older schemas whose layout the current reader still accepts — schema 2 and schema 3 under schema
  4, whose only addition is an optional decor direction (ADR 0307) — and every other version stays
  a refusal naming both numbers. The day a schema no longer reads an older layout, that schema
  drops out of the list and the refusal stands.
- An external library folder is never offered the upgrade even when it declares schema 2: the file
  belongs to whoever owns the folder, and `Catalog::open` strips the offer from an external
  library's version refusal.
- `z3l materials --upgrade` cannot be combined with the listing flags: it writes the library, the
  listing reads it.

## Related

- [0096](0096-before-the-first-release-the-format-has-no-past.md) — the rule this record amends,
  for one file and only through an act that keeps the old bytes.
- [0305](0305-the-standard-material-library-is-embedded-and-procedural-roughness-is-noise.md) — the
  schema 3 bump and the standard and external libraries this record distinguishes the workshop's
  own file from.
- [0251](0251-a-material-is-edited-in-a-window-of-its-own.md) — the material window that carries
  the upgrade button.
