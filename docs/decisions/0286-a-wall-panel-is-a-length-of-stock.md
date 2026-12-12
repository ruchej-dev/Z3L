# 0286. A wall panel is a length of stock, not a sheet

- Status: Accepted; changes the `20.04` row of the class registry, which 0094 requires a record for
- Date: 2026-12-12
- Governs `crates/model/src/class.rs`, `docs/domain/classes.md` §7.2

## Context

`20.04` wall panel was written as `sheet / area / member / free`: a board nested from a sheet, which
is what the class table said since it was written. U158 needed the container's question — what makes
a part a *length of stock* — and the answer in that row disagreed with the shop's own classifier.

Prior art, studied as behaviour only (`k3Wiki/`, ADR 0271): K3-Mebel classifies a furniture element
with a six-digit `FurnType`, whose base `03` is «Длинномер кухонный» — a kitchen length of stock —
with a type per kind: `03.01` worktop, `03.02` cornice, `03.03` **wall panel**, `03.04` splashback,
`03.06` bottom profile, `03.08` plinth. Its page on lengths of stock names them outright —
worktops, wall panels, splashbacks, cornices, plinths — and splits them into *panel-section* ones
(worktop, cornice, wall panel, with a card almost like a panel's) and *profile-section* ones
(plinth, splashback, cornice profile, bottom profile, balustrade). The panel-section card reads its
width and thickness off the section and the material, calls the blank's stock length «Максимальная
длина», and lets the maker edit the **length** alone. Its export keeps one `TLongs` table for every
length of stock and a panel-section one's data in the panels' own table: a panel by its body, a
length of stock by what it is bought as.

So the thing is a panel in geometry and a length of stock in commerce — the same split ADR 0094
already draws for the worktop, which is why `20.01` was right and `20.04` was not.

## Decision

**`20.04` wall panel becomes `linear / length / never / length`**, beside the worktop, the cornice
and the plinth. Its operations stay (`C X E`: it is cut to a contour, takes socket cutouts and takes
an edge band). Its host set stays empty: it hangs on no cabinet, it stands against a wall.

## Consequences

- A wall panel's report line is metres, it leaves the nesting plan, and its gizmo resizes the length
  only — a width or a thickness is the blank's, not the maker's.
- `Supply::MadeFromLinear` stays the one machine answer to "is this a length of stock", so a surface
  that groups or filters by that question needs no second copy of the classifier. K3's six digits
  remain the importer's mapping (`crates/import/src/k3/class.rs`) and are not put back into the
  registry, which ADR 0094 emptied of them.
- The class table's family `20` now has one supply throughout, and
  `docs/domain/classes.md` §7.2 says so; the test that derives measure and nesting from supply
  needed no exception for this row.
- A document written before this change keeps its class code: the code is unchanged and only its
  traits moved, so a saved wall panel opens as a length of stock and needs no migration (ADR 0096).

## Related

- [0094](0094-a-class-registry-gives-the-machine-its-semantics.md) — the trait set this row reads,
  and the rule that a trait change is a recorded behaviour change.
- [0217](0217-supply-names-four-sources.md) — `supply` names where a thing comes from;
  `MadeFromLinear` means cut to length.
- [0271](0271-the-prior-art-corpus-is-checked-in.md) — the checked-in documentation this reads for
  behaviour and cites, never copies.
