# Session

```text
task: K20
goal: a K3 node is named by the index the file states, not by a size match

steps:
  [ ] starting the task

now: the lead is UnitPos (unit index) → CommonPos (element index) → ElemName[name,size]; recorded in the note
blocked: nothing
run: cargo xtask task K20
resume: print per framed node the u32 candidates for UnitPos (0..3516) and CommonPos (0..2860) and prove the pair on both files
```
