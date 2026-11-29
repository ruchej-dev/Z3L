# 0267. A record carries the class of the thing it is, and its model may be absent

- Status: Accepted; governs `crates/catalog/src/item.rs`, `catalogue.insert`, the starter package and
  the order package's `fittings`/`parts` rows
- Date: 2026-11-29

## Context

O17 asks that a bought thing be a record a build can name and get counted and priced — a leg and a
hanging rail are the worked examples. Measuring the tree on `9e0f6f2` found the class missing from
the record altogether:

- `NomenclatureItem` held an id, a kind, a folder, a name, a slug, an archived flag, typed
  properties, a unit, external keys, a family, a render material and a part reference. No class.
- `catalogue.insert`'s own doc said "the level is the record's class, read by whoever offers the
  insertion", and `Project::add_instance` wrote none, so every inserted record became
  `ClassCode::UNCLASSIFIED` and could never reach the export's `fittings` table.
- `docs/domain/nomenclature.md` §8 puts classes in the *part document*, where they belong to the
  objects inside it — an anchor, a hole, a fastener point. That sentence says nothing about the
  record, and the owner's answer settles the difference: the class is the **entity** of the record.

The owner also settled three facts that decide what the record has to carry: a hardware model lives
in the user's catalogue library and a record may have none; the record's size is length, width and
depth (legs are not always round); and a workshop keeps its own numbers — a markup and a waste
coefficient, and a cut multiple for linear stock, because a workshop sells 0.6 m of a bar it buys in
whole metres.

## Decision

**The class is the record's own entity; the model is a document of the user's library, optional; and
the record carries the numbers a workshop prices and orders by.**

- **`class` is an optional field of the record.** `NomenclatureItem::class` holds a
  `model::ClassCode`, written beside `kind` and absent from the file when the package classes the
  record not at all. `classed_as` sets it and `class` reads it.
- **An unknown class is refused at load, by name.** A code this build's registry does not assign is
  `CatalogError::UnknownClass`, naming the record and the code — never a silent
  `UNCLASSIFIED`. The node rule is the opposite on purpose (a scene keeps an unknown class so a file
  from a newer build still opens, ADR 0094); a package is authored, so an unknown meaning in it is a
  mistake the workshop can fix.
- **The model may be absent, and its absence has two answers.** `part` stays optional: a record whose
  model the library does not hold is a warning and a refusal at the moment it is inserted, or a
  *phantom* drawn from the record's own dimensions — the choice is the caller's, because a recipe
  that prices a wardrobe must still run and a person placing a hinge must be told.
- **The size of a bought thing is length × width × depth.** A leg is not a cylinder with a diameter
  and a height: it may lean, and a bracket has its own three numbers. `diameter` stays a tool's and a
  bar's property.
- **A workshop's numbers are record properties.** The markup and the waste coefficient are the kinds'
  own rows like a thickness, and the cut multiple of a linear record
  (`docs/domain/nomenclature.md` §11) is one too, so the order package reads them from the recorded
  value and never from a constant of ours.
- **Where a fitting is mounted is the class's rule, and it is a later decision.** A support sticks
  along a panel's face and never to its edge, while an inset foot goes on the edge; a rail clings to
  the niche's side walls and a pull-out hanger to a panel's underside. The registry has `host` (what a
  thing belongs to) and nothing for the surface it attaches to, so the mounting trait and the
  insertion gesture that reads it are filed as their own task rather than half-built here.

## Consequences

- A record without a class stays valid: it is counted and priced, and every surface that needs to
  reason about it says so in words instead of guessing.
- The class travels in the record's own file, so a package made by a workshop needs no part document
  to be classed, and a record's file needs no version bump: the field is optional and absent when
  unset.
- The starter package is built in code and has no folder, so its records carry classes and no models;
  that is now a normal state rather than a hole, because the models are the user's library.
- O17's export rows follow from the class: a fitting is counted and priced per piece, a linear part
  is cut to length and priced per metre with its cut multiple.
- A hinge is not one record but a system — a cup, a mounting plate and a cap chosen by facade
  thickness, overlay, opening angle and cup mounting. That selection is a mechanism of its own and is
  filed as a task; this decision only gives it the field it will read.

## Related

- [0094](0094-a-class-registry-gives-the-machine-its-semantics.md) — the registry, and why a class is
  a meaning rather than a name.
- [0149](0149-a-record-carries-its-part-document.md) — the part document a record points at.
- [0255](0255-a-kind-composes-property-sets-and-a-record-is-filed-in-a-folder.md) — the kind a record
  is written against, and the sets it composes.
- [0256](0256-a-price-and-a-stock-count-arrive-from-a-named-source.md) — where a price comes from.
