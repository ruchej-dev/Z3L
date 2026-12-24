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

Consult the knowledge base by topic before composing; do not duplicate its rules in prose. Read
`capabilities.status` first for the real creation commands and the absent ones.

- Carcass and sections: `construction.carcass`; shelves: `construction.shelves`; back panels:
  `construction.back-panels`.
- Fronts: `construction.fronts`; drawers: `construction.drawers`; mezzanines:
  `construction.mezzanines`.
- Plinth: `construction.plinth`; rails: `construction.rails`; hardware: `construction.hardware`;
  joints: `construction.joins`.
- Gaps, workshop standards and profile fields: `construction.gaps-and-standards`; materials and
  catalogue: `construction.materials`; free geometry fallback: `geometry.bodies`.

## Component gate

Before construction verify every component has class, parent, material, thickness, required
children, Blueprint coordinates and source status; list omitted items as limitations. If a
component cannot be represented, stop and ask: model as panels, use a catalogue item, or omit with
a `fitting_not_modelled` limitation. Convert every dimension with `calculate`; never encode an
unconfirmed default or an invented class code or command.
