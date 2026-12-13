# 0294. The group takes the name of what it holds

- Status: Accepted; renames the heading of group `10` in [0145](0145-the-group-digits-follow-the-order-of-the-work.md) and corrects the "function family" wording of 0094's §2; no digit moves
- Date: 2026-12-13

## Context

Group `10` was called `storage` / «Хранение», and it holds the cabinet and its forms, the vertical,
horizontal and back panels, the drawer box parts, the tamburat and bent panels, every front and every
drawer. A furniture maker reading the class picker therefore meets a shelf and a hinged door under a
heading that names a *purpose*, and the honest question follows: a shelf is a detail of a case, and a
door closes one — why are they a kind of storage?

They are, and the digits are right: ADR 0097 took the *role* (product, component, part, fitting) out
of the code and into the `level` trait, and left the group digit to say where a thing belongs and
where it sits in the order of the work. What belongs to the case is the whole of group `10`, and that
is what its `host` column has said all along — `10.10`, `10.11`, `10.12`, `10.20` are all hosted in
`10.01`. Only the heading kept a label from the earlier reading of 0094, where the group was the
object's *function family*.

Every heading is a different kind of name, which is what exposes the misfit: `20` boards-trim names
the stock, `50` fittings the level, `30`/`40`/`80` the purpose of a product. Renaming one of them to
the thing it holds costs nothing and makes the heading true; renumbering the groups so that parts get
a family of their own would repeat `level` in the digits — the duplication 0097 removed — and rewrite
every `host` prefix in the registry.

## Decision

**A group heading is named after what it holds, and group `10` is the case.** The family row keeps
its code and its place; it takes the slug `case` and the labels `Case` / «Корпус». `storage` and
«Хранение» stay as search aliases, because the word a maker thinks in must still find the tree, and
an alias is what the registry already uses for a name that is not a class.

The document stops calling a group a *function family*: §2 of `docs/domain/classes.md` calls it the
section of the work, which is what ADR 0145 already made the digits say.

## Consequences

- No class code, no trait and no trait rule changes. A project file, a query, a report and a CNC
  rule read the same integers as before.
- The class picker draws `10   Корпус` where it drew `10   Хранение`, and typing either word still
  lists the case's classes.
- The order package's `classes` table carries the family row's slug and label, so a reader of a
  package built from this milestone meets `case` / `Case` where it met `storage` / `Storage`. It is a
  renamed value in a published table, not a schema change: the column set, the row set and the
  contract in `docs/domain/order-export.md` are untouched, and before `1.0` no release has promised
  the old word.
- Every later family takes its name from what it holds — the trim around a case, the surface a piece
  is used on — and not from an abstraction nobody can point at.
