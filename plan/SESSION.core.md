# Session

```text
task: X172
goal: A picked focus ring in the camera view stays dead: hover and drag hit-test the axis centre instead of the drawn ring

steps:
  [ ] starting the task

now: raising the moved focus ring hit-test and running the task gate
blocked: nothing
run: cargo xtask task X172
resume: cargo xtask ci --changed, then commit and close X172
```
