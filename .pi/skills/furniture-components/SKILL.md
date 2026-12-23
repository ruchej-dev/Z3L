---
name: furniture-components
description: "Compose drawers, mezzanines, carcasses, fronts, shelves, rails and plinths from real Z3L classes and commands, and report limitations instead of inventing parts. Use when planning or executing a furniture component recipe."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: furniture-components
---

# Compose components from real parts

**Real capability:** `product.create`, `panel.create`/`panel.create.standard`/`panel.fill`,
`assembly.create`, `panel.edge_banding.set`/`...set_many`/`panel.trim.set`,
`panel.machining.add`/`panel.cutout.cut`, `catalogue.insert`, `connection.create`/`connection.join`/
`drilling.create`, `object.plinth.create`, `node.*`. Classes: `10.10`
upright, `10.11` horizontal, `10.12` back, `10.13` drawer box part, `10.20/10.22` made
hinged/sliding front, `10.21/10.23` bought front, `10.26/10.27` drawer front, `10.30/10.31`
made/bought drawer, `20.02` plinth, `20.06` hanging rail, `20.07` filler. There is **no**
`drawer.create`, `mezzanine.create` or fitting-creation command, and the prototype
expander/card/library is not built (`docs/domain/prototypes.md` §1.3). Never invent commands,
class codes or fake parts.

## Drawer (`10.30` made / `10.31` bought)

One `assembly.create` group inside the product:

```text
Drawer
├── front      10.26/10.27 - size from opening; gap from setting/sheet/question
├── left side  10.13 upright box part
├── right side 10.13 upright box part
├── bottom     10.13 horizontal box part
└── back       10.13 back box part
```

Runners (`50.03`) are hardware: use `catalogue.insert` only when a placed model exists; otherwise
record `fitting_not_modelled` with class `50.03` and reason. Never replace a drawer with an opening,
a shelf or a front alone. A bought drawer (`10.31`) uses `catalogue.insert` when a record exists;
else ask. Box size fits opening minus runner clearance from setting/sheet or question; use
`calculate`.

## Mezzanine (антресоль)

An upper compartment/assembly with its **own bottom** and own top/roof - not the main shelf and not
automatically the piece roof. Use an `assembly.create` group with uprights `10.10` where shown,
bottom `10.11` at its own height, top/roof `10.11` where shown, back `10.12` if implied/confirmed,
fronts `10.20`-`10.25` if closed. Record `has_bottom=true`, `has_top=true` in the Blueprint. If
unclear whether the piece roof is its top, mark `UNKNOWN` and ask; never substitute a main shelf.

## Carcass, shelves, fronts, plinth, rail

- Carcass: uprights `10.10`, bottom/top/shelves `10.11`, back `10.12`, from one coordinate table.
  Shelves use clear openings; the remainder cell is ordinary.
- Fronts: `10.20/10.21` hinged, `10.22/10.23` sliding, `10.24/10.25` lift-up; gap/overlay from
  setting/sheet or blocking question; never guess sliding-system clearances.
- Plinth: plain board `20.02`, or `object.plinth.create` for a joined run where schema and guide
  apply; if neither fits, ask; never create a filler as a plinth.
- Rail `20.06`: no fitting command; model as geometry body only if explicitly asked with known
  placement, else record `fitting_not_modelled`.
- Filler `20.07`: only `CONFIRMED` or explicitly requested; never closes an arithmetic remainder.

## Component gate

Before construction verify every component has class, parent, material, thickness, required
children, Blueprint coordinates and source status; list omitted items as limitations. If a
component cannot be represented, stop and ask: model as panels, use catalogue item, or omit with
limitation. Convert every dimension with `calculate`; never encode an unconfirmed default.
