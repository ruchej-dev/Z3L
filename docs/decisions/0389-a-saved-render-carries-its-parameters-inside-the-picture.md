# 0389 — A saved render carries its parameters inside the picture

Date: 2026-12-21
Status: Accepted

## Context

A rendered PNG or TIFF saved from `z3l render`, `render-batch` or the Render place carried only the
pixels. Two plates could be compared or reproduced only if the person remembered or re-typed the
resolution, samples, bounces, clamp, denoise level and strength, spectral switch, camera and lens,
HDRI or sky environment, exposure, look, crop or region, and the build that wrote the file. The
task Y47 asks for a compact deterministic record embedded in every render format, readable back
from a small API and from the command line, with no new dependency and no timestamp that would
break byte-identical renders.

## Decision

- **One canonical block, three carriers.** `final::RenderMetadata` is the record. Its canonical
  text is a fixed-order sequence of ASCII `key=value` lines, versioned by `z3l_render=1` and
  ending in a newline. String values are percent-escaped UTF-8 bytes so a path, commit or product
  version stays on one line in a Latin-1 PNG text chunk. The block records the application version
  and commit, format, output and full-frame size, samples taken and requested, scene revision,
  exposure, studio, global-light switch, the scene environment (`none`, `hdri`, or `sky` with its
  parameters), bounces, sample clamp, denoise switch/levels/strength, learned denoise, retirement,
  spectral, photon-map controls, reservoir controls, light mix, time budget, the whole look,
  area/crop/region, and the camera projection, eye, target, up, focal length/orthographic height,
  aperture and focus.
- **PNG 8-bit and 16-bit** carry the block as a `tEXt` chunk keyed `z3l:render`, beside two
  human-readable keys (`Software` and `Description`) and no other metadata. **TIFF 16-bit** carries
  the same block as tag 270 (`ImageDescription`, ASCII, NUL-terminated) in its baseline IFD. The
  older no-metadata encoders remain for viewport previews and diagnostic AOV pictures, which are not
  renders; `encode_with_metadata`, `save_with_metadata` and `save_with_format_metadata` are the
  render writers.
- **Determinism.** No wall-clock time, random seed or host name is stored. The tracer is
  deterministic and has no seed setting; the only time value is the configured `time_budget`.
  Re-encoding the same record is byte-identical and the same render writes byte-identical files.
- **Reader and command line.** `read_image_metadata(path)` dispatches on the PNG or TIFF signature,
  returns `Ok(None)` for a picture without the record, parses the canonical block strictly (missing,
  reordered, duplicate or unknown lines, a bad version or an unparseable value is a
  `FinalError::Metadata` sentence), and `z3l render-info <picture>` prints the block one key per
  line. `z3l render --help` explains the record.
- **Surface parity.** `z3l render` and `render-batch` build the record from the settings, the plan,
  the actual camera, the scene environment and the revision and write it through
  `save_with_format_metadata`. The Render place keeps the record of its run in `Kept` and, at save
  time, replaces exposure, look, denoise switch/strength, samples and output size with what that
  save actually writes, so a look or exposure change between run and save is described truthfully.
  Cropped and region pictures record the full frame and the saved rectangle, not the padded tracer
  window.

## Measurement

- `metadata::tests::a_metadata_block_round_trips_every_field_in_canonical_order` checks every field,
  ASCII-only encoding, deterministic re-encoding and escaping of a path with spaces and `%`.
- `metadata::tests::a_hostile_or_reordered_metadata_block_is_named_and_refused` rejects a missing
  line, a reordered pair, a bad boolean, a bad number, another format version and an extra line.
- `image::tests::every_render_format_embeds_one_deterministic_metadata_block_that_reads_back`
  writes PNG 8-bit, PNG 16-bit and TIFF 16-bit through `save_with_format_metadata`, checks the file
  equals the encoder's bytes, checks a second encode is byte-identical, reads each file back to the
  same record and confirms a plain preview PNG is `Ok(None)`. A mismatched format is refused by name.
- `cli::render::tests::render_info_prints_the_embedded_record_for_every_format_and_refuses_a_plain_picture`
  drives `z3l render-info` over all three formats and a plain PNG.
- `cli::render::tests::the_render_record_takes_the_plan_size_environment_and_camera_without_a_device`
  checks a padded crop records the saved rectangle and full frame, and checks HDRI and sky mapping.
- The ignored GPU tests check a real `z3l render` in all three formats, the crop/region records and
  the `render-batch` records; the Render place tests read the saved file back and check the record
  after exposure, look and denoise changes.

## Consequences

- A saved render is self-describing and can be compared or re-rendered from the record; a picture
  without the block (older files, viewport previews, AOV plates, other tools' PNG/TIFF) reads as
  `None` and is refused by `render-info` with a sentence naming the file.
- The record is textual and uncompressed in a `tEXt` chunk or TIFF description; it is a few kilobytes
  and does not change the compressed pixel data. TIFF files carry the same description in addition
  to the pixels.
- The key order and version are a file contract: adding a setting means adding a key and bumping
  `METADATA_VERSION`; `parse` intentionally refuses a newer version rather than ignoring fields.
- The primary checkout adds this ADR's row in `docs/decisions/README.md`, the `plan/map.md` anchors
  and the `CHANGELOG.md` line after the stream merge.
