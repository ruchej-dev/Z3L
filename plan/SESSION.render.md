# Session

```text
task: Y83
goal: Capability probe ray query и fallback в устройстве Z3L

steps:
  [x] adapter feature probe and one-triangle ray-query verification in final
  [x] software-BVH fallback on unsupported, refused or failing devices
  [x] CLI, window and preview device paths request the feature when offered
  [x] opt-in GPU smoke and fallback tests pass on RTX 5060 Ti; changed gate green

now: commit Y83 code, ADR and note
blocked: nothing
run: cargo xtask ci --changed
resume: commit and close Y83, then the integration session merges stream/render
```
