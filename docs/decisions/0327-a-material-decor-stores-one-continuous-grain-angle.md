# 0327. A material decor stores one continuous grain angle

- Status: Accepted; implements ADR 0319's continuous grain direction and U200
- Date: 2026-12-18

## Context

A decor record carried two overlapping rotations: a quarter-turn count `turns` `0..=3` and an
optional symbolic `direction` (`along_length`, `along_width`, or an angle). The inspector showed
four fixed quarter-turn buttons, and old files kept both fields. The renderer already supports a
continuous angle, so the editor and the file disagreed about what a grain direction is (ADR 0319).

## Decision

- **The material decor has one direction field, `direction`, holding a continuous angle `0..<360°`.**
  `Decor` in `materials` stores `DecorDirection` only; the symbolic `AlongLength` (0°) and
  `AlongWidth` (90°) remain readable aliases, and `DecorDirection::Angle(degrees)` covers every other
  value. `Decor::directed` constructs a decor with the direction stated; the older `Decor::new` /
  `Decor::mapped` constructors with a `Turns` parameter remain as conversion helpers only (0→along
  length, 1→along width, 2→180°, 3→270°).
- **Library schema 8 writes `direction` and never writes `turns`.** The wire struct keeps an optional
  read-only `turns` field so an explicit upgrade of a schema-7 or older library converts the count
  to the direction field and keeps the old `library.json` byte for byte as
  `library.json.v<old>.bak` (ADR 0306, ADR 0321); schema 8 files carry no quarter-turn field. A
  `direction` that is present wins over a legacy count, as before, and an invalid angle or a turn
  outside `0..=3` is refused by field.
- **The Surface inspector shows one numeric grain angle, `0..359.9°`.** The four quarter-turn radio
  buttons are gone; the shared `Scrub` field edits `DecorDirection` continuously and the flat
  fallback swatch rotates its tile by the same angle and fibre axis the 3D frame reads. The Surface
  inspector no longer shows emission controls — emission belongs to the Light asset type
  (ADR 0319) — while the record keeps any stored emission value unchanged through edits of other
  fields.

## Consequences

- A `library.json` declaring schema 7 or older does not open directly; the material window's
  Upgrade library (or `z3l materials --upgrade`) converts it explicitly and keeps the backup.
- Every scene/preview path receives the same `DecorDirection`: `Materials::Decor::direction()` maps
  to `scene::DecorDirection`, and the tracer's scene decor already rotates continuous angles.
- The material query report exposes `decor.direction` instead of `decor.turns`.

## Related

- [0319](0319-render-assets-have-an-immutable-type-and-the-material-window-is-an-asset-editor.md) —
  continuous grain direction and emission moved to Light.
- [0307](0307-a-panels-texture-direction-is-document-data.md) — the panel's own direction overrides
  the record's direction.
- [0321](0321-a-material-library-is-a-portable-folder-package.md) — explicit older-schema upgrade
  with a kept backup.
