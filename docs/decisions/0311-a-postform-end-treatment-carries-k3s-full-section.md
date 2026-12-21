# 0311. A postform end treatment carries K3's full section

- Status: Accepted; amends 0308 and 0310; scene schema 52
- Date: 2026-12-16

## Context

ADR 0308/0310 shipped a single-radius face-`A` roundover on a rectangle edge. K3-Mebel's
«Торцевые обработки» and macro operation 25 store a roundover with a top radius at face `A`, a
bottom radius at face `B`, a thickness-shift coefficient, an offset and a length along the end, a
finish section and a target contour (main, insert/cutout, outgrowth). The owner asked N39 for that
full section. The ten K3 projects in the corpus carry no end-treatment record, so operation 25 is
the documented macro input array and not a measured container grammar; a reader for that array maps
its fields to the record without inventing a file layout.

## Decision

- **The record.** `EdgeProfile` carries `ProfileTarget` (`Edge { source }`, `WholeContour` or
  `Cutout { machining }`), `EdgeProfileKind::Roundover { top_radius, bottom_radius }`,
  `ThicknessShift` (ten-thousandths, 0..=10 000), signed `offset` and `length`, and
  `Option<FinishSection>` (K3 sections 1..=12). The record is optional on the panel and the scene
  schema moves to 52; a file with another schema is refused (ADR 0096).
- **The section.** The band's height is `top_radius + bottom_radius` and must fit the resolved
  panel thickness. `shift` slides the band from face `A` at 0 to face `B` at 1; a face-`A` roundover
  is shift 0 with a zero bottom radius, which is the record `EdgeProfile::roundover` makes. The top
  arc rounds the band's upper corner and the bottom arc its lower corner; a band that does not touch
  a face has a horizontal shelf at each end.
- **The span.** A zero length reaches the end of the edge; a negative offset or length measures from
  the end. A partial span splits the boundary into unprofiled, profiled and unprofiled pieces and
  closes the ends with vertical connector walls. A whole-contour target cannot be partial.
- **Evaluation.** `param::build_profile_body` builds a stacked cross-section mesh for any main
  contour: each boundary piece is offset by its profile's inset at each sampled height, line-line
  joints mitre, arcs are sampled with sixteen chords per quarter turn, and the caps are triangulated
  with every boundary vertex kept. A cutout/insert target is stored, validated against its cutout
  record and exported; the evaluator refuses it by name (`ProfileTargetUnsupported`) until cutting
  an insert contour is its own mesh task.
- **Bands and commands.** `panel.edge_profile.set` trims the band covered by the profile in the same
  revision (an edge, a ring segment or every band for the whole contour); the command takes the
  target, kind, shift, offset, length and finish, and `panel.edge_profile.clear` takes the target.
- **Order package.** A `profiles` table carries one row per panel profile: `node_id`, `seq`,
  `target` JSON, `kind`, `top_radius_um`, `bottom_radius_um`, `shift`, `offset_um`, `length_um`,
  `finish`. The table is additive to version 1.

## Consequences

- A worktop or profiled door can carry K3's two-radius section with a shifted band and a partial
  span; the card edits the fields and the order package carries the record to a shop's reader.
- The K3 operation-25 parser maps the documented input array to the record; a K3 project file reader
  still waits for a measured sample that states a treatment in the container.
- Contour-ring evaluation, curved plan edges and the decor mapping along them remain N40; the card's
  refusal explanations and clear-band action remain U189.

## Related

- [0308](0308-an-end-profile-is-a-face-a-roundover-on-a-rectangular-panel.md) — the first record.
- [0310](0310-a-roundover-is-an-analytic-arc-whose-profile-trims-the-band.md) — the analytic arc and band trim.
