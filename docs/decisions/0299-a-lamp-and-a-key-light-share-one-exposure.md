# ADR 0299 — A lamp and a key light share one exposure, and a rectangle is transparent from behind

Status: Accepted (2026-12-15)

The world is millimetres and a lamp is specified in watts, while the key light is a multiplier with
no physical unit. The viewport converted a distance as if it were metres and the final render did
not convert at all, so the same thousand-watt light read as a millionth of the key in one and as a
rival of the sun in the other. The sentinel in the viewport even promised "1000 W at one metre is
about half" while evaluating it a million times too small. A rectangle drawn from behind was a black
obstacle in the tracer, because a path that met its back stopped there; the owner reported both.

One calibration governs lighting in both renderers, written once in `scene::LIGHT_EXPOSURE` and
retyped in each shader with a test that fails on drift:

- distances become metres before the inverse-square law, and the exposure that maps watts to the
  key light's units is `0.006` in both shaders;
- a thousand-watt point light one metre from a surface gives about `0.48` of a key light of intensity
  one; a rectangular face converts its watts to radiance once (`AreaLight::radiance`) and the same
  exposure brings that radiance to the key's units;
- switching a light's kind converts its number both ways — a sun of one is a thousand-watt lamp and
  a thousand-watt lamp is a sun of one — so a switched light is the light it was;
- a rectangle emits from one side only (ADR 0247), and the other side is not geometry: a camera ray
  that meets its back passes through in the tracer, and the viewport discards the back fragment. The
  rectangle's outline still says where the light is.

Consequences: the viewport shader converts its squared distance to metres; the tracer multiplies a
point light's irradiance and a rectangle's radiance by the one exposure; `intersect_area` refuses the
face's back, which also keeps a back face out of the denoiser's guide; the light card converts both
ways. A lamp's numbers are now the same picture through either door.
