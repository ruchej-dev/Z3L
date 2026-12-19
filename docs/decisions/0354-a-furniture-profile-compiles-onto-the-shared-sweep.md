# 0354. A furniture profile compiles onto the shared sweep

- Status: Accepted
- Date: 2026-12-19

## Context

N42 introduced `Geometry::Profile(ProfileMember)` with its own quarter-arc guide and its own mesh
builder (ADR 0349), before a general sweep existed. F1 then added `Feature::Sweep`: a closed section
carried along an ordered 3D guide with per-station scale and twist, one fixed tangent orientation, a
rotation-minimising frame and the one shell `kernel::sweep_mesh` that the viewport and the solid
share (ADR 0353). The owner ruled that the furniture profile (мебельный профиль) is the K3 linear
profile — one entity serving plinths, cornices, edge profiles, fillers, rails and sliding-door
profiles — and must build on that shared sweep with no second geometry implementation (N44).

## Decision

- **One sweep.** `model::placed_section_mm` is the placed section ring in millimetres (mirror X/Y,
  turn, offset, in that order) and `model::member_frames` the sampled frames of the trimmed guide
  with the tangent orientation and each end's cut applied: a straight guide is two stations, the
  bent guide is the straight run, the quarter arc through its 45° point and the second run. `param`
  builds the member's mesh by handing that ring and those frames to `kernel::sweep_mesh`; the old
  guide formula and mesh builder are gone. The measured box reads the same frames and ring.
- **Tangent orientation.** `ProfileMember` stores `orientation: Degrees`, the one fixed angle of
  the section plane to the guide tangent: `0°` is perpendicular and the default, the frame rule
  tilts the section plane about the frame's own `x` axis, and an angle at or past ±89° is
  `MemberError::OrientationOutOfRange`. The command `object.profile.orientation.set` replaces it in
  one revision and one undo entry; `object.profile.create` takes it too.
- **End treatments stay document data.** A trim is the sweep's `span` along the developed length
  (outside the guide the sweep continues straight along the end tangent, as before), and an end cut
  shears that end frame along its normal: `Width` moves the frame's `y` by `z·tan(angle)`, `Height`
  moves its `x` by `−z·tan(angle)`, which is the same tilt the end cap had.
- **Class purpose through the class row.** The profile card does not carry a profile-type switch:
  the purpose comes from the node's class row (the properties card's class picker), and the
  registry gains `20.08` `sliding-door-profile` beside the existing plinth, cornice, edge profile,
  rail and filler, so every K3 linear purpose is a class of this one entity. The profile card shows
  K3's three tabs as its groups: Parameters (section chooser with its preview and size, then the
  guide), Generatrix and end treatment (placement, tangent angle, trims and cuts), Finishes (the
  class purpose and the render material record).
- **Display and export.** The profile member's render mesh takes the same per-corner smoothing a
  primitive gets, so a bent guide or a round section draws round while a rectangular section keeps
  its corners; the order package's linear row reads the sweep-derived developed length and the
  section's narrowest side.
- **Schema.** `ProfileMemberWire` gains the `orientation` field, so the scene schema moves 57 → 58
  and the older loader and golden file are gone (ADR 0096).

## Consequences

- N43's plinth builds a panel-type plinth as a panel and a profile-type plinth as this profile.
- An arbitrary drawn guide (a list of sweep stations rather than K3's straight-or-bent form) is a
  later extension of `ProfileMember::guide`; the sweep it compiles onto already accepts one.
