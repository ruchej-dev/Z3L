# 0330. A texture asset has no role, and the slot decides its colour space

- Status: Accepted; implements ADR 0319's Textures tab and ADR 0321's shared `textures/` folder for U202
- Date: 2026-12-18

## Context

ADR 0319 and U198/U199 left the Textures tab as a flat list of the paths records happened to name
plus the files imported in the window's memory; a texture was shown with a "role" (`Decor` or
`Normal map`) derived from usage counts, a rename could only replace a bare file name, and nothing
listed a picture of the library that no record named yet, moved a picture into a folder, replaced
its bytes or deleted it. A workshop's `textures/` folder is shared by decor slots (sRGB colour),
normal-map slots (linear data) and now Light emission masks, so one file can be used in two
colour spaces at once.

## Decision

- **The texture asset is the file, not a role.** `materials::TextureAsset` is one `.png` under a
  library's `textures/` folder — the embedded standard set, the workspace's folder and every
  connected external library's, walked recursively — carrying its path, name, folder, owning
  library and the links that name it. A link (`TextureLink`) names the material, its name and the
  slot (`Decor`, `Normal`, `Mask`). `TextureSlot::is_colour` says whether that slot reads sRGB
  colour (decor, mask) or linear data (normal map); the asset itself has neither role nor colour
  space, so the same picture is colour in one record and data in another.
- **The catalog lists them; the store edits them.** `Catalog::texture_assets` indexes every
  source's files (a bounded recursive walk, `.png` only, sorted) with their links across the
  catalog, and `Catalog::texture_picture` decodes one from its owning library.
  `Store::rename_texture` accepts a bare file name (rename in place) or a relative
  `folder/name.png` under `textures/` (move, creating the folder) and rewrites every record path
  that named the old one atomically with the library's byte-for-byte backup;
  `Store::replace_texture` writes the new bytes atomically at the same path (every link stays
  readable) and keeps the old picture beside it as `<name>.png.bak`, then `.2.bak` …;
  `Store::duplicate_texture` copies under the next free `<stem>-copy.png` name;
  `Store::delete_texture` refuses a texture any record of the library names (naming the record) and
  otherwise moves the file to the same sibling backup name, which takes it out of the listing
  (only `.png` files are listed) while keeping the bytes.
- **Only the workspace's own textures are editable.** A standard or external library's texture is
  listed and previewed read-only: no rename, replace, duplicate or delete action is offered and the
  shell refuses a rename of a path named outside the workspace library.
- **The slot decides the preview's colour space.** The window previews the selected texture's raw
  bytes and paints them through `texture_display`: an sRGB-colour slot as they are, a normal-map
  slot by encoding each linear channel to sRGB for the screen. The tracer reads the same bytes the
  same way by slot — `decor_sample` decodes sRGB colour for a decor, `decor_sample_raw` reads a
  normal map's channels as linear data (`final` device test `a_picture_is_srgb_colour_in_a_decor_slot_and_linear_data_in_a_normal_map_slot`).
- **The Textures tab is its own asset view.** The left tree lists each library's `textures/`
  folders (foldable, with counts) under the same search field (path, library or a naming material);
  the centre is a bounded list of the selected node's textures and, under it, the selected
  texture's details: path, library, `Used by N materials` with each link's material and slot
  (clicking a link opens that material), and the actions `Rename or move…` (inline field prefilled
  with the path under `textures/`), `Replace file…`, `Duplicate` and `Delete texture` (last,
  disabled with a reason while a material names the texture). The right pane keeps the same shape,
  environment and reset-camera icon rows as the Materials tab and shows the picture under them.

## Consequences

- The window's `extra_textures` list is gone: a created or copied texture is listed the moment the
  store writes it, indexed from the folder itself.
- Library schema stays 10 (no record field changed); `library.json` is rewritten only by a rename
  or move (with its backup), never by replace, duplicate or delete.
- The inspector's role words per asset are gone; the slot is read where a link is, in the details
  list and by the tracer.

## Related

- [0319](0319-render-assets-have-an-immutable-type-and-the-material-window-is-an-asset-editor.md) —
  the asset editor and the Textures tab.
- [0321](0321-a-material-library-is-a-portable-folder-package.md) — the `library.json` +
  `textures/` layout and relative paths.
- [0328](0328-a-light-asset-carries-its-emission-controls-and-an-emitting-face-is-a-light-source.md) —
  the emission mask slot.
