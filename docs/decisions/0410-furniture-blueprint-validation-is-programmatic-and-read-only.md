# 0410. Furniture Blueprint validation and verification are programmatic and read-only

- Status: Accepted
- Date: 2026-12-24

## Context

The assistant's image-to-furniture workflow (`image-brief`, `furniture-blueprint`,
`furniture-components`, `furniture-validation`, `cad-execution`) asks a model to produce an
Observation Sheet and a Furniture Blueprint before any CAD command, and to compare the built
document with that Blueprint afterwards (J51 TZ-3/TZ-4). A model can forget a drawer part, close a
dimension chain with an invented filler or call `inspect: 0 findings` proof that the drawing was
built. Those checks are deterministic facts over two JSON documents and the session's existing
read model, so they belong to code rather than prompt instructions.

## Decision

- **Typed, strict Blueprint and Observation models.** `crates/mcp/src/blueprint.rs` holds the
  `serde`/`JsonSchema` types for `z3l.furniture-blueprint/1` and `z3l.observation/1` with
  `deny_unknown_fields` on every record. They are conversation data only: no field enters the
  document, the `.z3l` schema, `model::registry()` or the command registry.
- **Deterministic validation.** `validate_blueprint` checks the schema tag and units, duplicate ids
  within each collection, registered/assignable Z3L classes, statuses
  `CONFIRMED/INFERRED/UNKNOWN/ASSUMED/ASKED`, no silent promotion of `INFERRED` (blockers or an
  open source state cannot be `CONFIRMED`, and a confirmed component cannot reference an
  unconfirmed part), chains closing within `0.5 mm`, drawer completeness (front + two sides +
  bottom + back), mezzanine own bottom and top, fillers only `CONFIRMED` or `ASKED`, no part in
  free space, and a blocking question for every open `UNKNOWN`/`ASSUMED` item or unclosed chain.
  `validate_observation` checks the Observation Sheet's layers, units, duplicate ids and
  questions the same way.
- **Two read-only tools on both doors.** `blueprint_check` and `blueprint_verify` are exposed on
  the MCP server, the attached/chat read door and the OpenAI wire. They are reads in Plan and Build
  alike: they call only `Session::read`, `Session::inspect` and `Project` queries, never write the
  document, never move a revision and never create an undo entry.
- **Verification is more than `inspect`.** `blueprint_verify` compares the Blueprint with the
  session's actual product envelope, node classes, order-package parts table (missing/extra
  parts), world bounds for every part's `at_mm`, stated sizes/thicknesses, panel diagnostics and
  `Session::inspect` findings, returning PASS/FAIL/UNKNOWN rows and an overall verdict. A missing
  part, an extra part or a wrong coordinate is `FAIL` even when the inspector reports nothing.

## Consequences

- The MCP/channel/chat tool lists gain two read-only names and the OpenAI wire exposes them with
  their schemas; the existing tool order and names stay unchanged.
- Blueprint fixtures F1–F8 are deterministic Rust tests with no network or GPU.
- No CAD command, class, document field, scene format or dependency is added; `blueprint.rs` lives
  in `crates/mcp` beside the tool adapter and depends only on existing `engine`/`model` APIs.
