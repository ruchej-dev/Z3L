# The built-in standard material library

This folder is one ordinary material library — `library.json` in the same schema every workshop
library uses, with its PNG decors under `textures/` — and it is compiled into the program by
`crates/materials/src/standard.rs`. It is the same shape as an external library a person connects
from the material window, only read-only and with its own reserved id range.

Every picture under `textures/` was generated procedurally for Z3L (tileable noise, grain and
patterns written for this set), so there is no third-party asset to attribute. The maps are original
and permissively ours; replace a file or add a material by editing this folder's JSON and rebuilding.

The set covers metals, glass (clear, frosted, mirror, brown and yellow tinted, a few RAL tints),
wood (pine, oak, ash, mahogany), plastics, laminate flooring, wall paints and a small RAL paint
set, wallpaper, a matte ceiling finish, and two coat-only lacquer finishes. Every base material
carries a procedural roughness variation; the decors are the albedo patterns. Each record names
its folder (`group`), so the material window lists the set under Metal, Glass, Wood, Plastic,
Laminate, Paint, Wallpaper and Lacquer; a workshop edits a standard record as a workspace override
under the same id and Reset removes the override.
