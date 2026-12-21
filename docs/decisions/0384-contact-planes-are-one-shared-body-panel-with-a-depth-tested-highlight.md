# 0384. Contact planes are one shared body panel with a depth-tested highlight

- Status: Accepted
- Date: 2026-12-21

## Context

U214 moved contact authoring from the placement card to the ribbon, and U215 made a body's contact
plane a validated set (`ContactPlanes`). The inspector still had no common surface for the set: a
panel, object, group, instance, primitive, mesh and product all needed the same list, plane choice,
mate/detach target and highlight switch, and the only contact feedback was the armed preview's
bright face paint. The owner asked for one shared panel rather than a model-card section, and for a
quiet depth-tested plane highlight that never sits on top of the model.

## Decision

- **One shared panel.** `crates/ui/src/contact_card.rs` owns `ContactCard` and `ContactAction`.
  `Editor::show_card` draws it once through the common inspector shell for every eligible non-root
  body or container (panel, object, instance, group/component/product), above the kind card and
  outside every panel category, so class and tab never hide it. It lists the body's planes with
  stable `Plane N` labels, selects one row for *Set primary* / *Remove plane*, offers *Add from
  face*, *Move to…* and *Detach* on a bound target, and shows the target as body plus plane label.
- **View-state highlight.** `ContactCard` keeps the `Highlight contact plane` switch (default on)
  and the selected/hovered plane id. Neither moves the document revision nor adds an undo entry;
  the ribbon group `furniture.contact` and the inventory rows drive the same commands and the same
  selected-plane state. `node.contact_plane.add`, `.remove` and `.primary` become `Place::Card`
  places; `node.contact.place` and `node.contact.detach` also appear on the card.
- **Quiet depth-tested geometry.** The selected body's planes are drawn by `app/src/contact_gizmo.rs`
  (`plane_overlay`) as source drawables (`FaceShading::Source`): a low-alpha quad, outline and short
  normal arrow offset by `PLANE_BIAS_MM`, using `theme::contact_plane_ink`. The existing source pass
  blends them, tests depth and writes no depth, casts no shadow and is ignored by picking, so a
  plane behind a body stays hidden and never becomes an always-on-top overlay. Ordinary planes use
  the secondary text ink muted; the selected, hovered or active target plane uses the accent more
  strongly. `ViewportRenderer::upload_planes` uploads the overlay separately from the scene, so the
  switch costs no scene rebuild.
- **Occluded names.** `Document::occluded_contact_planes` casts a ray from the active camera to each
  plane origin through the last uploaded frame; the status bar names the planes hidden behind
  geometry in both languages.
- **Plain wording.** Every user-facing contact string drops `host`: *Move to…*, *Target plane*,
  *Click to mate, Tab changes plane, Esc cancels*, *Detach*, and their Russian counterparts. While
  the target pick is armed, Tab cycles the host planes that lie on the picked face; the reserved
  `contact.host` / `contact.planes` / `contact.cutout` keys are no longer printed by the generic
  properties card.

## Consequences

- One component serves every body and container card; a new kind card gets the panel by being
  eligible, not by copying rows.
- The plane highlight is view state: toggling it changes no document revision, undo entry or scene
  rebuild, only the plane overlay buffers.
- Contact planes read as geometry in the scene, so depth occlusion and the status bar agree; a
  plane hidden by the body that owns it is named rather than drawn through.
- `node.contact_plane.add`, `.remove` and `.primary` are no longer API-only; the inventory test
  records the ribbon/card split.
