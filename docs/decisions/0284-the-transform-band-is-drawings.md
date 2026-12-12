# 0284. The transform band is drawings, and the key is in the hover

- Status: Accepted; supersedes the keyed cell face of
  [0281](0281-the-transform-modes-are-the-bottom-bars-and-wear-their-keys.md)
- Date: 2026-12-12
- Governs `crates/ui/src/transform.rs`, `assets/icons/transform/*.svg`, `app/src/frame_tests.rs`

## Context

The owner, 2026-12-12: *remove the labels and the letters; and make the plain turn's icon at least like
Blender's.*

ADR 0281 made the key the face of a transform cell — `Q`, `W`, `Shift+W`, `E`, `Shift+E` beside a
glyph where one existed — because a key reads at any width and in either language, and because at that
moment four of the five glyphs were placeholders. U154 drew all five, and the key stayed beside them
without the question being asked again. A cell that holds a drawing *and* a letter gives the letter the
width a cell of the band could spend on the drawing, and the band reads as a keyboard with pictures
attached rather than as five gestures.

The same day the owner sent three icon samples. Two became the body-and-mark pair of T18. The third —
an open hand — replaces the outline hand of U154, and the plain turn's single-arc ring, which reads as a
broken circle at 22 pt, becomes the two-arc arrow every 3D editor draws.

## Decision

**A transform cell is its glyph and nothing else.** `TransformMode::cell` draws
`icons::tool_button_labelled` — the mode's icon, the mode's name only if the artwork is missing — and
prints no key and no word.

**The key is not lost: it is the first thing the hover says.** The tooltip and the accessible name are
the gesture's sentence with the key beside it (`Move freely … (W)`), the Shortcuts page lists the pair,
and the node menu keeps its gesture rows, so a person learns the key exactly as before — from the
control, not from a letter printed on it.

**The band's two measured cells keep distinguishing themselves by their drawings.** The free move and
the free turn wear a mark, and their measured twins wear the same mark around the body (T18, ADR 0282),
so removing the letters does not make a pair ambiguous: `Object` is the cross *and a body*,
`ObjectRotate` is the ring *and a body*.

**The pan is the sample's open hand.** It is a solid silhouette in the `view` ink — the sample's own
shape — because an outline cannot carry that hand's 1.6-unit finger mouths at 1.5 stroke: the fingers
close into a mitten. It measures 38.3 % of the working area, inside the ceiling.

## Consequences

- The band reads as five drawings. Its cells lose the ~20 pt each key took, so the upper row is
  narrower than ADR 0281's measurement and the row that holds the tools and the picker has room again.
- A person who does not know a key reads it in the hover, which is one hover away and always was for
  the sentence that tells a free gesture from its measured twin.
- The hand is the one solid glyph of the navigation row; beside the outlined orbit and zoom it reads as
  a cursor, which is what it is.
- A placeholder in the band now draws the mode's name alone — a cell whose drawing has not arrived is a
  word, not an empty square.

## Related

- [0281](0281-the-transform-modes-are-the-bottom-bars-and-wear-their-keys.md) — the placement and the
  keyed face this record replaces.
- [0282](0282-a-display-setting-is-one-cell-and-a-list.md) — the body-and-mark grammar the band's two
  measured cells follow.
- Plan: U153 (the band and its keyed face), U154 (the five drawings), T18, T19.
