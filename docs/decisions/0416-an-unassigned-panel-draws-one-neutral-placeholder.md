# 0416. An unassigned panel draws one neutral placeholder, not an id palette

- Status: Accepted; supersedes the fallback-tone clause of [0391](0391-panel-factory-defaults-live-in-the-scene-and-fallback-tones-follow-the-node-id.md)
- Date: 2026-12-24

## Context

ADR 0391 removed a tree-order palette counter from the panel fallback tone and made the tone a
function of `panel.id()` over three colours: two warm orange-brown tones and one neutral grey. That
kept an unrelated panel from changing colour when an array inserted nodes, but it made freshly built
panels look random: any new board with no render material landed on orange or near-white grey by its
id. The owner reported the result on 2026-12-24 as newly built panels coloured randomly orange or
white, which reads like a selection or placeholder fault.

The factory finish in `PanelMaterialDefaults` was already the way a scene chose the appearance of new
panels. The reported fault is the fallback when the scene has no finish or the finish record is gone.

## Decision

**A panel with no render material draws one neutral placeholder.** `PANEL_PLACEHOLDER_COLOR` is the
single linear RGB tone `[0.45, 0.47, 0.50, 1.0]`, the same neutral grey the unresolved-instance box
uses. No id, tree order, selection or theme chooses another fallback tone.

**Real materials and configured defaults are unchanged.** A panel's `finish` from the scene's
`PanelMaterialDefaults`, an explicit `panel.material.set` / `node.material.set`, and the selection
outline ink keep their own colours. Only the missing-material placeholder loses its variation.

## Consequences

- Two newly built panels with the same configuration draw the same tone, in both themes, regardless
  of their ids; id 2, 3 and 4 no longer land on three different fallback colours.
- Arraying, deleting or reordering a panel still cannot repaint an unrelated panel, because the
  placeholder is constant rather than derived from either tree order or id.
- The two orange fallback tones are gone from the shell; a neutral grey board is the readable default
  until a render material or factory finish is assigned.
- ADR 0391's factory-default decision stands; only its id-hashed fallback-tone clause is superseded.
