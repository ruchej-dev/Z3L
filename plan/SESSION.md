# Session

```text
task: U131
goal: a drilling line is a segment with main and response bores, it draws and picks, and its machining is applied or removed

steps:
  [ ] starting the task

now: the line stores a length and a drilled flag, the card names the bores by role, and the overlay picks it
blocked: nothing
run: the two ribbon cells for drilling.apply and drilling.remove, then the ADR that reopens 0272
resume: crates/ui/src/toolbars/spec.rs: a cell each beside the drill, with the drill icon and a struck one
```
