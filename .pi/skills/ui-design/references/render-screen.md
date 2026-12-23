# The render screen: target design

**Status: APPROVED and CURRENT (Y60, ADR 0401).** The owner approved this render screen and the six
specification questions on 2026-12-23; the implementation lives in `crates/ui/src/render_page.rs`
and `app/src/render_place.rs`, with the live ownership map in `surfaces-render.md`. Subsequent
changes to the Render place or live pane start from this screen and the live code.

## The maker's task

"Get a good picture of my cabinet for the client, fast." Order of thought:

```text
view -> frame -> light -> try -> final render -> adjust colour -> save
```

## The main idea: two kinds of settings

| Kind | Examples | Effect | Where |
|---|---|---|---|
| **Before render** | camera, size, area, lights, environment, quality | needs a new render | tab **Setup** |
| **After render** | exposure, look (temperature, contrast, glare…), denoise and strength, light mix | changes the kept picture at once | tab **Adjust** |

The maker must see the difference without reading: change in Setup marks the picture "Out of date";
change in Adjust changes the picture immediately. Check in the code which group each control really
belongs to (does it trace again?) and put it there.

## Layout

```text
+-------------------------------------------------+-------------------------+
| [Fit] [1:1] [Pan | Turn camera]        badge    | [ Setup ] [ Adjust ]    |
|                                                 |-------------------------|
|                                                 | SHOT                    |
|                 the picture                     |  Camera     [..     v]  |
|          (largest area, never stretched)        |  Size       [..     v]  |
|                                                 |  Area       [Whole  v]  |
|                                                 | LIGHT                   |
|                                                 |  Environment [..][...]  |
|                                                 |  Scene lights (3)    >  |
|                                                 | QUALITY                 |
|                                                 |  [Draft|Good|Final]     |
|                                                 |  > Advanced             |
|-------------------------------------------------|-------------------------|
| status: ready · samples · time · [progress]     | [       Render       ]  |
+-------------------------------------------------+-------------------------+
```

The rail scrolls; the primary button does not. During a render the same button reads Cancel.

## Tab Setup

1. **Shot.** Camera (scene cameras; "Current view" if supported), frame size presets, area
   (whole / rectangle / around object). Crop fields appear disabled with a reason when not used.
2. **Light.** Environment picker with a thumbnail; scene lights as rows with a visibility switch;
   "Global light" switch with a short explanation of what turns off.
3. **Quality.** Presets Draft / Good / Final (8/8, 32/24 default, 512/24; budget 0, clamp 0, neural off).
   Editing any advanced value shows "Custom". Advanced is collapsed by default: samples, time
   budget, bounces, sample clamp, learned denoise and Performance. Size presets never change quality.
4. **Materials.** One button "Materials…" opening the material window. No material editing here.

## Tab Adjust

Disabled with "Render first" while there is no picture.

1. **Brightness and colour:** exposure, curve, temperature, tint, contrast, saturation.
2. **Noise:** denoise switch and strength.
3. **Light mix** (when the picture kept it): each light on/off, strength, colour.
4. **Effects** (collapsed): glare, vignette, aberration.
5. "Reset adjustments".

## Save

Always reachable once a picture exists: a `Save…` sits in the fixed bottom action row beside `Render/Cancel`, always visible on both tabs;
Save options (format PNG/PNG16/TIFF16, path, Browse/Copy, Open folder, last result) live at the end
of Adjust, never in the middle of the scroll. A render with Denoise off has no filtered copy, so
Adjust's strength is disabled with "Render again to apply Denoise" instead of a silent fallback.

## States

| State | Picture area | Button |
|---|---|---|
| No picture | live draft, or a card saying what Render will do | Render |
| Turning camera | low-resolution draft, badge "Draft" | Render |
| Rendering | progressive picture, progress, elapsed time | Cancel |
| Done | picture, badge "Ready" | Render |
| Setup changed | old picture, badge "Out of date" | Render again |
| Failed | reason in one sentence, settings kept | Render |

## Acceptance

- A first picture takes one click with no setting touched.
- Frequent changes (camera, size, quality, exposure) are visible without unfolding anything.
- Nothing jumps when a tab, preset or switch changes.
- Leaving and returning keeps the picture and settings.
- Narrowest window: the button and the tabs stay visible.
