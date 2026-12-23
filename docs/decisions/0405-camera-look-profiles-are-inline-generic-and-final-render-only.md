# 0405. Camera look profiles are inline, generic and final-render-only

- Status: Accepted
- Date: 2026-12-23

## Context

The camera presets (`U228`) describe optical geometry only: sensor height, focal length, f-stop,
focus and frame size. Two cameras with the same optics therefore render identically, while a
photograph differs in the body/lens finishing character — colour matrix/CFA response, tone curve,
vignetting, lens transmission (T-stop) and grain. The owner asked for optional physical look
profiles separated from optics, without copying any manufacturer's data, and approved eight
decisions for `U241`: inline document values, built-in generic profiles only, final render plus
Render place Adjust re-tone, a camera-owned base layer that Reset adjustments never clears,
physical transmission ratio `tau`, deterministic display-referred grain, schema/metadata version
bumps and generic naming with clean-room provenance.

## Decision

- **Separate look layer.** `model::CameraLook` is an optional field on `CameraNode` beside the
  projection, lens and frame. It carries a linear 3×3 colour matrix (CFA/body bias), a five-point
  monotone tone curve, a radial vignette `{strength, radius, falloff}`, a transmission ratio `tau`
  in `(0, 1]` and deterministic grain `{luminance, chroma, size}`, plus an optional provenance
  label. `None` and the default identity are neutral: every stage is skipped and the render is
  byte-for-byte what it was before camera looks existed. T-stop is derived as `N / sqrt(tau)` and
  never changes the aperture radius or depth of field.
- **Inline and self-contained.** Applying a built-in or editing a look writes the channel values
  into the camera node; no profile id is stored as a lookup key. A saved scene renders its own
  look on any build, and any value that matches no built-in table row reads `Custom`.
- **Built-in clean-room generic profiles.** `model::LOOK_PRESETS` holds six generic looks
  (`natural`, `warm-print`, `cool-clear`, `high-contrast`, `muted-matte`, `monochrome`) with our
  own rounded values derived from public colour-science reasoning; no manufacturer matrix, DCP,
  ICC profile, LUT or film-stock table is copied. A user library is deferred to `plan/debt.md`.
- **Commands and UI.** `camera.look.set` and `camera.look.clear` validate the look, write one
  revision and one undo entry each; a hostile or non-monotone look is refused. The camera card
  gains one folded *Look* section with a single generic-profile combo (`Off` plus the six built-in
  profiles), a `Current:` readout, an optional T-stop line and a `Final render only` hint. The
  Render place Adjust tab shows a read-only camera-look label and `Reset adjustments` never
  touches the camera look.
- **Render order.** `final::Look` applies the camera look as a base layer before the user's
  Adjust trims: linear colour matrix and transmission exposure first, then white balance,
  exposure, glare and the filmic curve, the tone curve, user contrast/saturation, user vignette,
  the profile vignette, chromatic aberration and finally the deterministic grain in
  display-referred values after denoise. The realtime viewport stays linear and untouched.
- **Versioning.** The project schema moves to 63 (`ADR 0096`, golden regenerated) and
  `METADATA_VERSION` moves to 3 with canonical look-matrix, tone, vignette, transmission and grain
  keys recorded for every saved render. The CLI applies the active scene camera's look and the
  Render place re-tones its kept linear snapshot live when the look changes.

## Consequences

- A camera's look is saved with the camera and the scene, reaches the final render from the
  window, CLI and assistant alike, and identity remains the old picture byte for byte.
- The look never changes optical framing, f-stop or focus; T-stop is display/exposure information
  only. The viewport deliberately shows the optical scene, and the camera card says so.
- User look libraries, a viewport look preview and any licensed look data remain outside this
  record and would need their own decision.

## Related

- [0249](0249-a-cameras-lens-is-document-data.md) — camera lens values live on the node.
- [0096](0096-the-data-format-has-no-past.md) — schema bump and golden regeneration.
- [0389](0389-a-saved-render-carries-its-parameters-inside-the-picture.md) — render metadata record.
