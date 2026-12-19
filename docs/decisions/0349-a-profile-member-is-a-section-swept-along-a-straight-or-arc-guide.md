# 0349. A profile member is a section swept along a straight or arc guide

- Status: Accepted
- Date: 2026-12-19

## Context

K3-Mebel's «Профили» defines a profile as a part given by a section contour and a length; it may
be bent and its ends cut at angles. «Параметры профиля» gives the section placement (mirror X/Y,
turn around zero, offset X/Y) and the end treatment (trim and a cut by width around local X or by
height around local Y), and «Параметры гнутого длинномера» gives K3's bent guide: a length X, a
length Y (0 for straight) and a signed bend radius (`cargo xtask k3 --page "Параметры профиля"`,
`--page "Параметры гнутого длинномера"`). Our domain has the linear classes `20.02`, `20.03`,
`20.05`, `20.06` and `20.07`, but no profile body: they are panels or instances, the kernel port
only extrudes, and `crates/model/src/profile.rs` is the workshop profile of standards, not a part
(owner decision, 2026-12-19, N42).

## Decision

- **Record.** `ProfileMember` lives in `crates/model/src/profile_member.rs` and is a new
  `Geometry::Profile(ProfileMember)` payload (wire `kind: "profile"`, scene schema 54). It stores a
  closed section `Path` (the inline 2D contour, with an optional catalogue `ItemId` it came from),
  a `ProfileGuide`, a `SectionPlacement`, and `ProfileEnds`. The local frame is K3's LSK: its
  origin sits at the beginning of the guide, the section lies in local `XY`, and the guide starts
  along local `+Z`.
- **Guide.** `Straight { length }` runs from the origin along `+Z`. `Bent { length_x, length_y,
  radius }` is K3's bent long member: a straight run of `length_x` along `+Z`, a quarter-circle
  arc of the signed `radius` whose centre lies at `(+sign(radius)·|radius|, 0, length_x)` (a
  positive radius turns toward `+X`, a negative one toward `-X`), then a straight run of
  `length_y` along the end tangent. The bend axis stays parallel to local `Y`, so the section
  turns about that axis and never twists. A straight guide stores no second run; a bent guide
  refuses a zero radius, a non-positive `length_x` or a negative `length_y`.
- **Section placement.** Applied to the sampled section points in one order: mirror in `X`,
  mirror in `Y`, turn counter-clockwise by `turn` (`units::Degrees`), offset by `(x, y)`
  (`units::Length`). All four are document data and one command replaces them.
- **End treatment.** Each end carries a `trim` and an `EndCut`: the trim is the amount the body is
  shortened (positive) or lengthened (negative) at that end, read as a station along the guide's
  developed length — the start station is `trim_start`, the end station is `total − trim_end`, and
  a station outside the guide continues straight along the end tangent. The LSK stays at station
  zero, so a trim changes the length without moving the start frame. `EndCut::Width { angle }`
  cuts the end by the section plane rotated around local `X`; `EndCut::Height { angle }` rotates
  it around local `Y`. The cut plane passes through the station's frame origin; an angle at or
  past ±89° is refused because the plane becomes unbounded.
- **Geometry.** `param::build_profile_member_mesh` samples the contour, applies the placement,
  stations the guide at no more than 5° of arc, sweeps the section rings and caps both ends with
  the cut planes (the cap vertices are the section points slid along the end tangent onto the
  cut plane). It is the one definition of the shape: the viewport draws it, the mesh cache keys
  the whole member payload, and `object.collapse` would bake the same mesh. The solid is handed
  to the geometry kernel as a closed `MeshBody` when the kernel needs it. A section that is open,
  has zero area, samples too finely or leaves the document's coordinate range is a typed
  `MemberError`, never a silent empty body.
- **Commands and card.** `object.profile.create` creates the object from an inline contour or a
  catalogue profile record's rectangular section (width × depth) and records the item id;
  `object.profile.guide.set`, `object.profile.section.set` and `object.profile.ends.set` each
  replace one part of the record in one revision and one undo entry. The object card gains a
  Profile section with K3's three tabs as one reading order: the guide form and its numbers, the
  section placement, and the two end treatments. The order package writes a linear part row for
  a profile member from its measured length and section.
- **Query.** `GeometryKind` gains the `profile` word so `nodes` reports it and its filter selects
  it; the existing `node` query reports its geometry kind and measured bounds.

## Consequences

- A plinth, cornice or edge profile is buildable from a section without any code change (N43 and
  K3 import can then build on it).
- The sweep is our own analytic mesh around a single bend axis; an arbitrary 3D path with twist
  is F1's task and a loft is F2's, not a hidden second mode here.
- A bent guide is one quarter turn; K3's arbitrary angle bent members and accessories are not
  part of this entity yet.
- A scene file written before schema 54 no longer opens directly, as ADR 0096 requires.
