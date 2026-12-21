# 0323. The assistant has every material act a person has

- Status: Accepted; records the owner's answer of 2026-12-18 about agent material capabilities
- Date: 2026-12-18

## Context

The owner requires the assistant to work with render materials and create them, with skills and
commands for MCP. The existing material CLI covers set/preview and the material-authoring skill
covers tuning an existing record; the assistant had no material creation/library surface, and the
assistant must use the same surface as the UI (AGENTS §4.11, ADR 0186).

## Decision

- **The assistant has every material act a person has in the material window.** This includes
  listing/searching materials and libraries, creating Surface or Light assets with an explicit
  immutable type, editing every rendered channel (including the emboss descriptor and Light mask/
  temperature/directionality/near fade/two-sided), creating/importing/replacing/renaming textures,
  duplicate/delete/standard override/reset, assigning materials to nodes, connecting/disconnecting
  external libraries, saving/importing a library package and using preview generation.
- **One surface, no private path.** Material operations are exposed through commands/CLI and the
  MCP tools (the command registry or a coarse material tool over the workspace library, decided in
  J34), with the same validation, backup, atomic write and refusal sentences as the window. The
  assistant never edits `library.json` or `textures/` directly; every write leaves the same
  byte-for-byte backup and an audit trail.
- **Skills teach the work.** `.pi/skills/material-authoring` (and a library/asset skill if needed)
  documents the workflows, parameter ranges, EGGER-like emboss presets and calibration, and safe
  recipes. A scripted assistant can run a whole material task in tests, and every action it can
  take is also reachable by a person through the CLI or UI (AGENTS §4.11).
- Destructive/international effects follow the same rule as a person: deleting a material leaves
  references and draws the default; connecting/disconnecting and library packages keep backups;
  irreversible external effects require the existing explicit confirmation and idempotency key.

## Consequences

- J34 adds the material commands/CLI/MCP surface and skill content; the material window and the
  assistant share one operation layer.
- The assistant can build and manage complete material libraries in a headless recipe; tests
  prove create/edit/assign/library/preview operations and refusal paths.

## Related

- [0186](0186-the-mcp-crate-sits-beside-the-ui.md) — the MCP crate and its tools.
- [0319](0319-render-assets-have-an-immutable-type-and-the-material-window-is-an-asset-editor.md) —
  asset editor and typed assets.
- [0321](0321-a-material-library-is-a-portable-folder-package.md) — library package and backups.
- [0324](0324-procedural-emboss-presets-are-built-in-and-calibrated-on-the-owners-references.md) —
  emboss presets the assistant can author.
