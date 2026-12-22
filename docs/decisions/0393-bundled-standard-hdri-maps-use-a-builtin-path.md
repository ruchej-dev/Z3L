# 0393. Bundled standard HDRI maps use a `builtin:` path

- Status: Accepted; extends ADR 0352's HDRI record without a schema change
- Date: 2026-12-22

## Context

The owner placed fourteen standard equirectangular HDRI maps under `assets/hdr/` (eight basic
lighting, six reflection/material studio maps, 2048 × 1024 Radiance RGBE; names and provenance in
`assets/hdr/README.md`). The Render place's Environment card accepted only a typed or browsed file
path, so a maker had to find the assets on disk and a saved scene depended on that folder still
existing beside the scene or at the same absolute path. The document's HDRI record already stores a
path string of 1 to 1024 characters without control characters (ADR 0352).

## Decision

- **The document keeps its path string; a built-in map has a reserved path.** `builtin:<file>.hdr`
  names one of the bundled maps (for example `builtin:01_bright_daylight.hdr`). `model::BuiltinHdri`
  is the single ordered table: file name, stable path, set (lighting or studio) and the fourteen
  variants. `HdriEnvironment::validate` (and therefore the command and the scene loader) refuses a
  path that starts with `builtin:` but names no bundled map; every other non-empty, bounded,
  control-free path keeps its old file-path meaning, so existing scenes load unchanged. No document
  field, schema version, envelope key or golden file changes.
- **The bytes are embedded in the application.** `app/src/environment_load.rs::builtin_bytes` maps
  each `BuiltinHdri` to its `include_bytes!` payload under `assets/hdr/`, and
  `load_environment_map` decodes that payload with `scene::parse_hdr` before touching a filesystem
  path. A saved scene naming a built-in map therefore reloads from the binary regardless of the
  scene's folder, the program's working directory or whether `assets/hdr/` is present at run time.
  Custom relative paths still resolve against the scene file's folder and absolute paths stay
  absolute; read/decode refusals name the built-in id or the resolved path.
- **The Render place offers one labelled standard-map list.** The Environment card gains a
  `Standard map` combo above the existing `Map file` path row, with `Custom file` plus the two set
  groups and all fourteen human labels from `crates/text`; selecting a bundled map sets its stable
  path and commits `scene.environment.set` in one undo entry, preserving the draft's rotation and
  intensity. Choosing `Custom file` clears the built-in path and returns to the editable path row
  (Apply/browse unchanged). The row stays in place and disabled in None and Sky modes.

## Consequences

- `assets/hdr/` is compiled into the binary (about 23 MB of already-compressed HDR data); no new
  dependency, crate, command id, inventory row or icon is added.
- Tests cover the model's table and unknown-builtin refusal, decoding every one of the fourteen
  embedded maps, saving/reloading each built-in reference through `project::SceneFile` without a
  scene folder, custom file resolution/refusal, and the UI picker listing all fourteen maps,
  committing one action and clearing to a custom draft.
- `docs/domain/scene-file.md` names the environment record and its `builtin:` path rule; attribution
  stays in `ATTRIBUTION.md` and provenance in `assets/hdr/README.md`.
