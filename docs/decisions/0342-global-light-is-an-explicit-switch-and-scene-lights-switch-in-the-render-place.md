# 0342. Global light is an explicit switch, and the render place lists the scene's lights

- Status: Accepted; follows the owner's report that a default light kept rendering after every authored light was hidden
- Date: 2026-12-19

## Context

A hidden light contributes nothing to the frame, so hiding every authored light leaves
`SceneFrame::lighting` at its default: a built-in key sun and the draft's 30 % studio environment.
The final render took that default key as the scene's key and the page's studio as the environment,
so a scene with all its lamps switched off still came out lit by a light nobody authored. The
same ambient fill is a low-frequency source that a low-sample path trace and a spatial denoiser
turn into blotches, and the owner asked for the built-in light to stay out of the render and for
one switch per scene light beside the picture.

## Decision

- **Global light is the built-in default key plus the studio environment.** `scene::Lighting`
  carries `key_is_default`, true for the built-in key and false when an authored sun is the key.
  There is no extra field on a point or area lamp: a lamp is a scene light, never global light.
- **The switch is explicit and off at start.** `final::Settings::global_light` is off by default in
  the render place and the command line (`--global-light` opts in); the low-level `Settings` crate
  keeps it on so a crate caller that built `Lighting` itself still gets what it built. When off,
  `job::run` clears the built-in key (only while `key_is_default`) and the environment; an authored
  sun, point light or area light is untouched. A scene whose lights are all hidden and whose global
  light is off renders black, or only what emitting surfaces give.
- **The render place lists the scene's lights.** A `Scene lights` card after the Light card holds
  the `Global light` checkbox and every light node in tree order, each with its own checkbox. The
  checkbox is the session's existing visibility flag (`Document::set_light_visible` writes
  `Editor::set_hidden` and rebuilds the frame), so the render place switch and the tree's eye are
  one fact, cost no document revision, no undo entry, and never enter the scene file. A light
  hidden by an ancestor is drawn unchecked and disabled, with the reason on hover. The card says
  when the scene has no lights.
- **The studio rows stay where they were and follow the switch.** Atmosphere presets and the
  Studio field are disabled while global light is off; they keep their values and apply as soon as
  the switch is on. Changing a light's checkbox affects the next run; it does not start one.

## Consequences

- A scene with authored lights now renders with those lights alone by default. An existing picture
  that relied on the soft studio can be reproduced by ticking `Global light` (or passing
  `--global-light` on the command line), so the old look stays one press away.
- A hidden light and its parent stay session view state; switching a light on the render page does
  not dirty the document or add an undo step.
- The render place now has one more card than the previous Frame/Save/Materials/Light/Look order;
  the rail already scrolls, so no stage changes size and the Render button stays fixed.
