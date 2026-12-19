# 0325. The material window opens only when asked

- Status: Accepted; supersedes 0318's auto-open clause and keeps its bounded-scroll and minimum-size rules
- Date: 2026-12-18

## Context

ADR 0318 opened the material window automatically at the start when the workshop library on disk
declared an older schema, so the upgrade offer met the person without a raw status-bar sentence.
The owner's report after the asset-editor layout (U198): the window must not open on its own at
launch; opening it unasked interrupts the work and hides the scene, and a schema bump makes every
existing workshop library look like a startup event.

## Decision

- **The material window opens only on an explicit act**: the Render place's Materials row, the
  Render menu's Materials entry, or a test/automation call. A refused older workshop library never
  opens it at start or on a watcher reload.
- **An upgradable workshop refusal keeps its offer on the window, and the status bar names the
  condition in a short sentence** (`MaterialsUpgradeNeedsAct`): the file is left byte for byte as it
  was, nothing upgrades, and opening the window later shows the same explicit Upgrade library /
  Keep the standard set banner with the file, both schema numbers and the backup sibling.
- **The banner's Keep the standard set answer clears the status-bar sentence** through
  `Act::KeepStandard`; Upgrade library clears it after the explicit rewrite and reload.
- ADR 0318's bounded list scroll, independent field scroll, truncation rules and 720 × 640 minimum
  stay in force.

## Consequences

- A workshop with an older library starts on the scene with a readable status-bar sentence and no
  window; pressing Render > Materials or the Render place's row opens the window on the upgrade
  banner. Declining keeps the file and no backup is written.
- At rest no `library.json` schema change can pop a window over the scene.
- The material library schema bump to 7 (asset kind and folder list) follows ADR 0096's explicit
  upgrade path with a kept backup; a schema-6 file is offered the upgrade, not rewritten at start.

## Related

- [0318](0318-an-upgradable-workshop-library-opens-the-materials-window-at-start.md) — superseded in
  its auto-open clause; its scroll and minimum-size rules remain.
- [0319](0319-render-assets-have-an-immutable-type-and-the-material-window-is-an-asset-editor.md) —
  the three-pane asset editor this change accompanies.
- [0306](0306-a-workshop-material-library-upgrades-explicitly.md) — the explicit upgrade and kept
  backup.
