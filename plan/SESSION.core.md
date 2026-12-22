# Session

```text
task: U242
goal: Show the camera target cube/focus marker only when that camera is selected, in look-through and free views; no overlay or hit without selection

steps:
  [ ] starting the task

now: implemented selection-only gating and updated tests/docs; running focused tests
blocked: nothing
run: cargo xtask task U242
resume: cargo test -p app focus -- --nocapture
```
