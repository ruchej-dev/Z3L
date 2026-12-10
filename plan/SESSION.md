# Session

```text
task: K20
goal: a K3 node is named by the index the file states, not by a size match

steps:
  [ ] starting the task

now: corrected: the name comes from the node's own attribute prefix (CommonPos), which is undecoded; size matching is out (plan/notes/K20.md)
blocked: nothing
run: cargo xtask task K20
resume: dump the node prefix bytes of the node whose CommonPos is 755 and find the field
```
