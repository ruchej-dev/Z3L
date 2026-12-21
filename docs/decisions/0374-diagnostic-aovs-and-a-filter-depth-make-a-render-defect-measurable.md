# 0374 — Diagnostic AOVs and a filter depth make a render defect measurable

Date: 2026-12-21
Status: Accepted

## Context

The blotches in a final render looked alike whether they were raw Monte Carlo noise or a filter
smudge: a run returned only the finished tone-mapped image, kept no per-channel picture of the
guide or the direct/indirect split, and always ran the fixed three-level à-trous filter. Every
hypothesis therefore cost a render and a guess, and the reports disagreed because one person saw
samples and another saw the filter. Y40 asks for diagnostic linear pictures and an explicit filter
depth, as files rather than a document type or an interface surface.

## Decision

- **Eight named diagnostic AOVs.** `final::Aov` names `raw`, `direct`, `indirect`, `albedo`,
  `normal`, `distance`, `variance`, `visibility`, with `Aov::parse_list` accepting a
  comma-separated list or `all`; `Settings::with_aovs`/`with_aov` deduplicates in first-seen
  order. `Watch::aovs` asks `Tracer::render` to keep one `Image` per channel beside the finished
  picture, and `Pictures::aov(s)` hands them back (cropped with the window). The source is the
  existing pixel accumulator: total mean, direct mean, indirect mean, guide albedo and unit normal,
  distance in millimetres, `variance_of_mean`, and a new `GpuPixel.visibility` column.
- **Visibility is the primary-vertex shadow term.** `Pixel` gains `visibility: vec4<f32>` (144
  bytes per pixel, bands still inside the 128 MB binding at 500 000 pixels). During bounce zero's
  next-event estimation the shader records the luminance of each traced shadow ray's transmittance
  (`note_visibility` inside `visibility()`), and each sample adds its sum and count to the pixel.
  The AOV is zero where no shadow ray was traced (background) and averages zero blocked to one
  clear, with glass transmittance in between. This gives the Y41 filter a shadow guide to test
  against without adding a second visibility transport.
- **Diagnostic files, not a format.** `Aov::beside` writes `<stem>.<name>.png`; `save_aov` encodes
  eight-bit linear RGBA with no exposure, look or sRGB transfer. The scales are stated in the help
  and in `Aov::unit_value`: radiance and albedo 1.0 = code 255 (clipped), normal `0.5 + 0.5 n`,
  distance 10 000 mm = code 255, variance × 256 at full scale, visibility 0..1. `Image::from_signed`
  keeps the signed normal components until encoding; sixteen-bit display output stays with Y35.
- **Filter depth.** `Settings::with_denoise_levels(0..=3)` (default `LEVELS = 3`, refused by name
  outside range) travels through `Watch::denoise_levels` into every filter call in the tracer. Zero
  short-circuits `Frame::filtered_with` and `Frame::denoise_with` to the finite sample mean, so
  `--denoise-levels 0` is the raw samples unchanged (the firefly median does not run either) and
  the learned pass is skipped at zero.
- **CLI.** `z3l render` accepts `--aov <names>` and `--denoise-levels <0..3>`, names both in
  `--help`, prints one line per written AOV and leaves `render-batch` unchanged. No panel, card,
  menu, command id or document field is added.

## Consequences

- A defect can be measured from a linear raw/direct/indirect/variance/visibility picture set and
  the filter depth can be varied from 0 to 3; the default render path is unchanged when the new
  options are absent (only the shader's additional visibility bookkeeping and accumulator column
  cost a few operations).
- The primary checkout folds this record's row, the `plan/map.md` anchor and the `CHANGELOG.md`
  line after the merge; the matrix command and its pictures are recorded in `plan/notes/Y40.md`.
