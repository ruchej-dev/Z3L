# The render screen: target design

**Status: UNAPPROVED PROPOSAL (Y60), not the current program or a mandatory UI rule.** It was written from the description in
`surfaces-render.md`, entries "Render place" and "Live render pane", without seeing the screen. Before using
it: read `app/src/render_place.rs` and `crates/ui/src/render_page.rs`, take screenshots, list the
differences, and get the owner's approval. Moving or regrouping controls is a rework of a screen.

Until the owner explicitly approves Y60, use the live implementation and surfaces-render entries for ordinary fixes. Do not implement this layout, regroup controls or add render features merely because this file describes them.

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
3. **Quality.** Presets Draft / Good / Final. Editing any advanced value shows "Custom".
   Advanced: samples, time budget, bounces, sample clamp, neural denoise.
4. **Materials.** One button "Materials…" opening the material window. No material editing here.

## Tab Adjust

Disabled with "Render first" while there is no picture.

1. **Brightness and colour:** exposure, curve, temperature, tint, contrast, saturation.
2. **Noise:** denoise switch and strength.
3. **Light mix** (when the picture kept it): each light on/off, strength, colour.
4. **Effects** (collapsed): glare, vignette, aberration.
5. "Reset adjustments".

## Save

Always reachable once a picture exists: a "Save…" button next to the picture or at the end of
Adjust. Format (PNG, PNG16, TIFF16), the system file dialog, then "Saved to …" with
"Open folder" and "Copy".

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
