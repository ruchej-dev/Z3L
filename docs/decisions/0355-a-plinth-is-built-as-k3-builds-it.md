# 0355. A plinth is built as K3 builds it

- Status: Accepted
- Date: 2026-12-19

## Context

K3-Mebel builds a plinth (цоколь) along the lower edges of a case's facades: the member is
*panel* type when the chosen height is 100, 120 or 150 mm and *profile* type when a plastic plinth
profile is chosen; it is built along selected facade lower edges in the by-objects mode, generated
automatically for every floor-standing product, or placed freely between two points, with a bent
mode that takes a bend radius (`cargo xtask k3 --page "Построение цоколя"`). Our class `20.02`
knew only a linear panel; there was no plinth construction, no profile variant and no bent plinth
(owner decision, 2026-12-19, N43). N44 has since made the furniture profile `Geometry::Profile`
compile onto F1's shared sweep.

## Decision

- **One construction, two entities.** `object.plinth.create` measures one run per joined line of
  contact and writes one node per run under the chosen parent, each with class `20.02` in the same
  revision and undo entry. A `PlinthKind::Panel { height }` is a `Panel` of one of the three K3
  heights (100, 120 or 150 mm; anything else is refused); a `PlinthKind::Profile { record }` is a
  furniture profile (`Geometry::Profile`) whose section is the chosen catalogue profile record's
  rectangle, an inline contour, or the default 40 × 20 mm plastic plinth section.
- **Runs.** `model::plinth_runs` measures the source: `Facades { panels }` takes each named
  panel's lower edge (the panel must be a facade — its class's `opening` is `Closes` — and its
  lower edge horizontal, else a named refusal); `Automatic` takes the lower edge of every facade
  panel below every product whose class carries `Mount::Floor`; `Free { start, end, bend_radius }`
  runs between two world points on one horizontal line, straight or bent. Two runs on one line
  within 1 mm join into one plinth, so adjacent facades of one case or of two cabinets side by
  side give one plinth. A source that finds no facade edge is `NoFacades`.
- **Frame and bend.** A run's frame sits on the floor at its start, local `Z` along the first
  straight run, local `Y` world up, local `X = Y × Z`. A bent run is K3's quarter turn: a first
  straight run, an arc of the signed radius turning toward local `+X` when positive, then the
  second straight run; the free bent source derives the two legs from the dominant world axes of
  the two points and refuses a radius that leaves no straight run. A panel plinth takes
  `PanelBend::Wall { start: first_run, angle: ∓90°, radius }` (the panel's positive bend turns
  toward `+Z`, the run's `−X`, so the angle carries the opposite sign) and a profile plinth takes
  `ProfileGuide::Bent { length_x, length_y, radius }`, so both follow the arc with the existing
  bent panel and bent profile geometry.
- **Type switch.** `object.plinth.type.set` swaps a stored plinth's entity in place under the same
  id, name, parent, class and properties: it decodes the run from the panel's size/bend/placement
  or the profile's guide/placement and builds the other kind on it, one revision and one undo
  entry. A node that is not a plinth or carries no plinth class is `NotAPlinth`.
- **Interface.** The Furniture ribbon's Panels group gains a Plinth cell that runs the automatic
  100 mm panel plinth in the first catalogue board, the palette answers `object.plinth.create` with
  the same request, and both the panel card (Dimensions) and the profile card (Finishes) show the
  Type row — Panel 100/120/150 mm or Profile — when the node is classed `20.02`, so the card
  changes with the type as K3's does: a panel plinth shows the panel card, a profile plinth shows
  the profile card's K3 groups. The purpose stays the class row.

## Consequences

- A plinth of either type is an ordinary panel or furniture profile after creation: every edit,
  banding, machining, material and export path applies unchanged, and the order package's linear
  row reads it as before.
- The bent panel plinth's developed size and the bent profile plinth's guide follow their existing
  records; an arbitrary drawn guide for a plinth is the same later extension N44 named.
