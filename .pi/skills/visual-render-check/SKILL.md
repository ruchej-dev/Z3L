---
name: visual-render-check
description: "Render a Z3L scene headlessly and judge the resulting image, then open the scene in the editor and capture the real window. Use after editing a scene, changing materials or lights, before reporting a result, or when diagnosing black patches, speckle noise, framing problems or a viewport that looks different from the render."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: visual-render-check
---

# Look at the picture before calling it done

A render or a viewport disagreement is a defect no unit test catches. Use three levels of evidence:
the headless final render, a crop or high-sample re-render for suspected noise, and the real editor
window when the owner is to see it.

## Render a scene headlessly

Build the binary first if the source changed, then render the scene:

```sh
cargo build -p app --bin z3l
target/debug/z3l render <scene.z3l> --out <picture.png> --size 1200x825 --samples 64 --studio 35 --camera scene
```

`--camera scene` uses the active authored camera; `--camera fit` frames the whole document and is
the quick diagnostic view. Start at a small size and a few samples (for example 800x550 at 8), then
raise the samples for the final check. Read the PNG; do not assume the command's exit code is a
visual review.

## Read noise correctly

- **Large black/dark noisy patches on a surface**: usually two coplanar faces with opposite normals
  (an old wall panel on cabinet backs, a countertop face exactly on a cabinet top, a wall face on
  another wall). Compare world boxes of panels and look for a face coordinate shared within 0.05 mm
  with overlapping area. Remove the duplicate or offset the wall/floor/ceiling by about 1 mm.
- **Fine salt-and-pepper speckle on glossy or textured panels**: first raise samples and inspect a
  crop. If it persists, check for a dense normal map or high-frequency procedural roughness on a
  rough specular surface; reduce the variation or the normal strength rather than blaming the
  sampler. A texture's thin grain at a grazing angle is not noise until it changes per frame.
- **Black line clutter in the viewport but not the final render**: path objects are polylines and do
  not enter the tracer's triangle soup; they still clutter the viewport and the tree, so remove them
  from the document.
- **A wall blocking the view**: visibility is editor state and is not saved; omit camera-side walls
  for a persistent cutaway or place the camera inside the room.
- **A picture with no subject**: `--camera fit` includes lights and every hidden-style helper; an
  authored camera sees what the scene camera sees. Check its eye/target and `fov_y`, and make sure
  `scene.active_camera.set` was dispatched.

## Inspect a suspect area without rewriting the scene

Do experiments on a scratch copy. To isolate one top-level group, delete the other root children with
one `node.delete.many` recipe and render the copy at small size with `--camera fit`. Combine several
isolated renders into a contact sheet offline to identify which group is the fridge, the chairs, the
sink, the garbage or the noise source. Never delete suspicious objects from the owner's file while
diagnosing.

## Open the real window and capture it

On a Wayland session use `grim <file>` after starting the editor on the scene; on X11 use
`screencapture`-free tools such as ImageMagick `import -window root`. Wait a few seconds for the
scene to build and the first frame to paint, then read the screenshot. Check the scene tree, the
viewport materials, the camera framing and the status bar, and leave the editor open on the scene
when the owner asked to see it.

Do not kill or cover another person's window; if the scene has a lot of nodes the first frame can take
a moment. A viewport that uses flat viewport shading can differ from the tracer's glossy result; say
which one you looked at.
