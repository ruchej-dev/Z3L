# ADR 0305 — The standard material library is embedded, external libraries are connected folders, and roughness is procedural noise

- Status: Accepted; extends 0244 with the built-in set and external libraries, and adds a channel to
  the material record
- Date: 2026-12-16

## Context

The render had one workshop-only library (`library.json` beside `settings.json`, ADR 0244) with no
starter materials, and a material's roughness was one constant number. The owner asked for a
standard material set compiled into the program — metals, glass, wood, plastics, laminate, wall
paints and RAL colours, wallpaper and a ceiling — and for external material libraries a workshop can
connect like the material catalogs of other renderers. Roughness had to vary procedurally rather
than from another picture.

## Decision

- **The standard set is an ordinary library, embedded.** `crates/materials/assets/standard/` holds
  `library.json` in the same schema and PNG decors under `textures/`; `include_str!` and
  `include_bytes!` compile them into the binary. The standard library is read-only and owns the
  reserved id range around one million.
- **A `Catalog` merges libraries into one id space.** The workspace keeps its own `1..` ids,
  connected external folders start at a base stored in `libraries.json` (`2_000_000`, `3_000_000`,
  … by one million stride), and a collision is a refusal naming both libraries. A connection keeps
  its base when another library is added, so a scene's material references stay valid. The
  material window groups records by library, locks read-only sources, copies a record into the
  workspace to edit it, and connects or disconnects a folder.
- **Pictures are resolved through the library that owns the record** (`PictureSource`), so the
  embedded textures, the workspace `textures/` and an external folder's `textures/` are read by the
  same frame builder and the same 3D preview.
- **Roughness variation is a procedural channel** of the base record: a pattern (`fine`, `brushed`,
  `grain`, `pores`, `cloud`), a strength `0..=1` and a cell size in micrometres. It travels in the
  scene surface and in the spare channels of the tracer's 256-byte `Face`, where the WGSL shader
  evaluates a value noise from the world position. The library schema moves to version 3.
- **Not in scope:** a JPEG decoder, editing an embedded library in place, and a full asset browser
  with previews across libraries.

## Consequences

- A fresh workspace draws with the standard materials without writing any file, and a scene that
  names a standard id resolves on any machine with this build.
- An external library is a folder with `library.json` and `textures/`, validated as one snapshot;
  breaking one is a refusal keeping the records in use.
- A read-only record is edited by copying it to the workspace under a workspace id.
- The tracer pays one small value-noise evaluation per hit for a surface that names a pattern; a
  record with no noise costs nothing beyond the existing channel check.
