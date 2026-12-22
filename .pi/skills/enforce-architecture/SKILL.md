---
name: enforce-architecture
description: "Audit Z3L's architectural boundaries: crate layering, forbidden UI/GPU dependencies, dependency hygiene and the checks that enforce them. Use when adding or moving code, adding a crate or dependency, reviewing a change, or before finishing a task that touches the workspace."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: architecture
---

# Enforce Z3L's architecture

## 1. Before editing

1. Read AGENTS.md §§2–3, PROJECT.md › Crate map, and `xtask/src/main.rs` (`CRATES`, `DEV_ONLY`, composition/protocol/C-vendoring rules).
2. Run `cargo xtask layers`; record the baseline, including existing debt. Read the actual crate manifest and source imports of the proposed edge.
3. Identify the owner of the data and the direction of every new dependency (normal/dev/build). Settle the type boundary before updating callers. Ask the owner before changing any constitutional rule.
4. Implement the smallest legal edge, run the focused crate gate, then propagate. Never weaken the checker to make a task pass.

## 2. Current layer map (locate, do not treat as a dependency allowlist)

| Layer | Crates | Job |
|---|---|---|
| L0 | text, units, geom, state-contract | messages, typed physical units, math; reusable plan tool |
| L1 | model, kernel | document data/invariants; geometry port |
| L2 | catalog, materials, param, project, kernel-truck, contact-parry | directory/library, kernel-backed evaluation, scene I/O, adapters |
| L3 | export, import, mesh | order tables, foreign data, evaluated cache |
| L4 | scene | renderer-facing frame data |
| L5 | render, final | viewport, final tracer; siblings |
| L6 | engine | session, commands, history |
| L7 | ui, mcp | shell UI, protocol adapter; siblings |
| L8 | app | composition root |
| dev only | testkit (L9 in checker) | test fixtures |
| tool | xtask | host gates, no product logic |

Normal workspace edges must point to a strictly lower layer AND satisfy per-crate forbidden edges.
A lower layer is not automatic permission: see the policy checks below.
Use the actual manifests to check exact imports, not a remembered list of dependencies.

## 3. Check these rules in order

- **Pure domain:** `model` may use `geom`, `units`, `text`; no file/network/process I/O, window, GPU or third-party kernel. File I/O is `project`. `param` compiles model features through `kernel` and produces geometry; it does not depend on `mesh`.
- **Adapters:** only kernel-truck sees truck; only contact-parry sees parry. Only app may wire those adapters as normal dependencies. Inject ports into callers. Do not copy the kernel or query the GPU from the engine.
- **Renderer independence (ADR 0351):** do not add dependencies from scene/render/final/materials on model/project/catalog/engine/ui/mcp/app. The existing scene-to-model id leak is debt, not precedent. Render/final must not depend on each other or the egui/window crates. Keep document-to-frame conversion outside the renderer core.
- **Engine/UI:** no UI/GPU dependency in engine; ui owns egui, not wgpu; ui dispatches commands, never writes document fields. The ui manifest already uses scene; engine currently does not. Do not prohibit an existing legal edge or add one without confirming its responsibility.
- **Protocol:** rmcp/tokio belong only to mcp; mcp has no UI/GPU dependency and no ui sibling edge. The app supplies composition, not domain algorithms.
- **Dependencies:** testkit is dev-only. Check direct and resolved features for native-code vendors, forbidden libraries, and the counted openssl-sys exception (no vendored feature). No JS/TS, WebView, second GUI/GPU runtime, C/C++ sources or native build step. OS bindings allowed only as AGENTS.md §2 specifies.
- **Licences:** MIT, Apache-2.0, BSD-2/3, ISC, Zlib, Unicode-3.0, MPL-2.0; stop and ask for anything outside the allowed policy. Justify any new external crate in one sentence, add to workspace.dependencies, and reference with workspace = true.
- **New crate:** register it in `CRATES` and PROJECT.md with its crate-level doc comment; check name/module shadowing. Do not pre-create proposed future layers.

## 4. Evidence and limits

```sh
cargo xtask layers
cargo tree -p engine -e normal
cargo tree -p ui -e normal
cargo tree -p final -e normal
cargo tree -p mcp -e normal
```

Read each command's exit status and the offending edge. A transitive name in cargo tree is a clue;
verify the direct edge and resolved feature before calling it a violation.
The layer gate checks normal dependency edges, registered crates, forbidden dependencies,
testkit, adapter/protocol uniqueness, C-vendoring policy, and crate-name/module shadowing.
It cannot prove source-level document immutability, file I/O, domain code ownership, or licences.
Check those explicitly in the changed files. Unsuccessful cargo tree or an empty grep is not a pass.

## 5. Fix or stop

1. Move a shared data type down to its true owner, not the code that happens to use it.
2. Invert the edge with a data-in/data-out port; leave adapters in app.
3. Move UI/GPU composition up; move pure domain logic down.
4. Remove unnecessary dependencies. If the policy itself is the obstacle, ask the owner; do not add a waiver or feature to conceal an edge.
5. Run narrow clippy/tests and the layer gate again, then `cargo xtask ci` once when done. Report verified gates separately from source review and untested gaps.
