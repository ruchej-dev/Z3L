# 0346. A bent panel is the finished flat body deformed along a bend record

- Status: Superseded by 0386
- Date: 2026-12-19

## Context

K3-Mebel builds two bent panels: «Гнутая стенка», two straight runs joined by an arc of a stated
radius, and «Стенка-дуга», one arc over the whole chord with a sagitta (`cargo xtask k3 "гнутые
панели"`). The owner asked for the same two shapes in Z3L (D9, 2026-12-19). Our panel otherwise
has no bend field and no post/deform stage; a bend must keep the developed flat length, the
machining (cutouts, grooves, mills, fasteners), the banding and the end profiles, all of which are
authored in the flat panel-local frame.

## Decision

- **Record.** `Panel` carries an optional `PanelBend`, serialized in the panel wire as `bend`
  (schema 53). Its frame is the panel's own: developed length along local `X`, the bend axis
  parallel to local `Y` (the panel's width), thickness along local `Z`. Two tagged kinds:
  `Wall { start, angle, radius }` (the first straight run ends at `start` along the developed
  length, an arc of positive `radius` turns through the signed `angle`, the second straight run
  fills the rest of the nominal length) and `Arc { sagitta }` (one symmetric circular arc over the
  whole developed length with a signed sagitta). A positive angle or sagitta bulges toward local
  `+Z` (face `A`); a negative one toward `-Z`. Lengths are `units::Length` micrometres and angles
  are `units::Degrees` millidegrees, as everywhere in the model.
- **Developed size is preserved.** The panel's nominal length and width, its geometry and its
  cut list stay the developed flat numbers. `Arc` derives its radius and half-angle from the
  developed length and the sagitta; `Wall`'s straight runs follow from the panel's nominal length.
- **Validation.** `Wall` refuses a non-positive radius, a zero or full-turn angle, a non-positive
  first run, or an arc that leaves no positive second run. `Arc` refuses a zero sagitta and a
  sagitta that no arc of the developed length reaches (half-angle at or past 180°, i.e.
  `|sagitta| >= length / π`). Both are typed `BendError`s naming the number and the limit.
- **Post-deform stage.** The flat finished body — core, machining, bevels, profiles and banding —
  is still built exactly as today by `param` and the kernel. After tessellation the mesh passes
  one deformation: a flat point `(x, y, z)` maps to `c(x) + n(x) · (z − t/2) + y · Ŷ`, where
  `c(x)` is the developed mid-surface path in the `X–Z` plane and `n(x)` its normal in that plane.
  The path is straight-arc-straight (`Wall`) or one symmetric arc (`Arc`). Normals rotate with the
  local frame, bands get the same map with the panel's thickness and the mesh cache keys the bend
  so a changed radius or sagitta rebuilds only that panel. To make the curvature real, triangles
  crossing the curved region are clipped at stations of at most about 5° of arc before the map;
  the station count is capped so a hostile angle cannot allocate without bound.
- **Commands and card.** `panel.bend.set` creates or replaces the record and `panel.bend.clear`
  removes it, each one revision and one undo entry. The panel card gets a Bend section with the
  kind and the K3 parameters (`start`, `angle`, `radius` for a wall; `sagitta` for an arc) in the
  maker's units, previewing through the same dispatch.

## Consequences

- A bent panel deforms its cutouts and bands with it; the flat outline, the developed dimensions
  and the panel-local coordinates of machining are unchanged.
- The bend is a mesh-level deformation: the kernel keeps building flat solids, so a kernel boolean
  that later needs the bent body would have to read the deformed mesh or extend the port. Derived
  drilling holes stay flat-panel holes and do not follow the bend yet (they are not part of the
  drawn body either).
- A scene file written before schema 53 no longer opens directly, as ADR 0096 requires.
