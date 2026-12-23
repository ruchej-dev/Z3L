# Session

```text
task: U240
goal: Viewport depth-of-field/focus preview for the camera view (spec-first, ADR and frame-cost measurements before code)

steps:
  [ ] starting the task

now: implemented, measured 136us added DoF pass, ci --changed green; closing
blocked: nothing
run: cargo xtask task U240
resume: commit change, then task close U240 --commit <hash>, commit close marker
```
