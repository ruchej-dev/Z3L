# Session

```text
task: X173
goal: Look-through camera view has no focus marker unless the camera is selected in the tree: show the viewed camera marker regardless of selection

steps:
  [ ] starting the task

now: look-through focus marker shown and editable without selection; docs, skills and shots updated
blocked: nothing
run: cargo xtask task X173
resume: cargo xtask ci --changed, then commit and close X173
```
