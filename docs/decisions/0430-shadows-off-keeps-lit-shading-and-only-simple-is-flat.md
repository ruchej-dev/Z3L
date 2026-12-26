# 0430. Shadows off keeps lit shading; only the Simple style is flat

- Status: Accepted
- Date: 2026-12-26

## Context
Y93 made `ViewSpec::flat()` true for `ShadingStyle::Simple` **or** a view whose Shadows switch was
off, and the face shader took one flat branch on that flag. Turning Shadows off therefore dropped
key diffuse, specular, point/area lights, ambient and the ACES/AgX tone curve, leaving a shaded
viewport without volume or form, and it also skipped the shared shadow map, ground mask and AO for
that view. Shadows off is meant to disable cast shadows and AO, not lighting; the explicit Simple
style is the flat colour view.

## Decision
- **`ViewSpec::flat()` is the Simple style alone.** `ShadingStyle::Simple` draws faces with
  `flat_encode(albedo + emission)`, no lighting, specular, shadow sampling, AO or tone curve,
  whatever the Shadows switch says.
- **Shadows is a separate per-view gate.** `ViewSpec::shadows_enabled()` is `!flat() &&
  shadows.visible`. A shaded style with Shadows off keeps the full lit path (`shade_surface` and
  `display_encode`); the camera uniform carries flat = 0 and zero shadow strength from the switch,
  so `shade_surface` reads occlusion as one without taking the flat branch. The shared shadow-map
  and ground-mask rebuild happens only when some view has `shadows_enabled()`, and only those views
  enter the AO pass list. `Simple` always zeroes the ground-shadow strength even with Shadows on.
- **View state only.** No document field, command, undo entry or final-render change follows; split
  leaves resolve their own style and shadow switch into their own `ViewSpec`.

## Consequences
A shaded viewport with Shadows off keeps lighting and form without cast, ground or contact shadows
or AO, and turning Shadows back on restores shadows and AO unchanged. The Simple style stays the
explicit flat view. `plan/map.md` and the Y93 note describe the old single flat flag and are
amended by this record; the renderer, shader comments, tests and `app/src/document.rs` view-spec
comments follow the split contract.
