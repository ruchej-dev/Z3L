# Session

```text
task: K19
goal: a selection of thousands costs a frame, and the document is walked to find one node

steps:
  [ ] starting the task

now: orientation: the walk is crates/model/src/tree.rs (find_node/find_parent/find_container/find_panel_with_depth), called from Project::node/parent_of/container/panel/world_placement; no code changed yet
blocked: nothing
run: cargo xtask task K19
resume: read crates/model/src/tree.rs and the Project struct, decide where the parent index lives without serialising derived data (AGENTS 4.2), then measure the frame with 7868 selected
```
