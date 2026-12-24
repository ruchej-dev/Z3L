---
name: furniture-validation
description: "Verify the Blueprint before building and the actual Z3L document after building: completeness, query/inspect evidence, coordinate comparison and visual reverse check. Never treat a clean inspector as proof the piece matches the drawing."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: furniture-validation
---

# Validate completeness and the real result

Read the rules by topic id instead of repeating them here:

- `verification.inspect` — what `inspect` codes and `query diagnostics` prove, and why zero findings
  do not prove the drawing was built.
- `verification.pre-build` — the 12 checks before the first CAD command and `blueprint_check`.
- `verification.post-build` — the post-build query/inspect comparison, PASS/FAIL/UNKNOWN rows,
  `blueprint_verify`, check-fix cycles, visual reverse check and the final verdict.
- `semantics.status-ledger` — status meanings, contradictions and blocking questions.

## A. Pre-build gate

Run every check of `verification.pre-build`; if any fails, stop and ask. Validate the Blueprint
with `blueprint_check` before building.

## B. Post-build document check

Follow `verification.post-build` after every batch: read `query` `tree`, `nodes`, `parts`, `node`
(`full`) or `bounds`, `diagnostics`, and `inspect`; compare with the Blueprint, call
`blueprint_verify`, and report `PASS|FAIL|UNKNOWN` rows with tolerance 0.5 mm. A missing or extra
part is `FAIL` even when `inspect` reports nothing. Fix one named cause in a new batch, at most 3
cycles, then stop with the exact failed rows. Never claim the build is done or `READY` until
`blueprint_verify` returns `verdict: PASS` on the current scene.

## C. Visual reverse comparison

With a picture tool call `render_preview` and compare regions with the source image; with no
device state `visual_check: UNAVAILABLE`. Never claim visual verification without a picture.

## Verdict

Return `checks_passed/total`, `findings` (code + node ids), `missing`, `extra`,
`coordinate_deltas`, `visual_check` (`PASS|FAIL|UNAVAILABLE`), and `verdict`
(`READY|PARTIAL|BLOCKED`). `READY` only when the pre-build gate passed, post-build checks pass, no
errors remain, and the answer names built vs unknown/omitted.
