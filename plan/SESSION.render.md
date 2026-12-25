# Session

```text
task: Y84
goal: RT scene builder: BLAS на template, TLAS на instances, mapping primitive→face

steps:
  [x] starting the task

now: implementation and GPU probes done; running task-scoped gate
blocked: nothing
run: cargo xtask ci --changed
resume: run cargo xtask ci --changed, then commit and close Y84
```
