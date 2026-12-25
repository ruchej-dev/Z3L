//! The command line: `z3l export` writes an order package without a window, `z3l run` dispatches a
//! recipe, `z3l query` answers a question about the scene, `z3l mcp serve` serves the tools over the
//! standard streams, `z3l --version` names the build this is, `z3l <scene>` opens one.
//!
//! A package is useless if producing it needs a window and a person, so the subcommand is read and
//! performed in [`main`](crate::main) before eframe creates a surface: a headless job over saved
//! files gets the same writer the editor will use, with no GPU, no UI and no second binary. A scene
//! named on the line is the editor's own Open, so a double click in a file manager and a script that
//! hands the program a saved file need no click through Home.
//!
//! The three headless surfaces all reach the document through the one door: [`recipe`] dispatches
//! `engine` commands into one session and one undo entry, [`query`] reads the document and the
//! catalogue without mutating either, and [`commands`] lists what this build can dispatch. Nothing
//! here writes a scene except through [`project::SceneFile`], so a script cannot bypass the
//! validation a command performs (ADR 0028, `docs/domain/prototypes.md` §8).
//!
//! The parsing, the export and the error are one value each, so the test drives the whole job and
//! no window is ever constructed: [`parse`] turns the argument list into one [`Command`], [`export`]
//! writes the package and returns what to print, and [`CliError`] carries a sentence the user can
//! read. [`run`] writes the report and returns the exit code. Nothing here panics: a closed pipe is
//! a failed write like any other, and the only exit is the caller's `std::process::exit`.

mod assets;
mod assistant;
mod catalogue;
mod commands;
mod guide;
mod inspect;
mod knowledge;
mod material;
mod mesh_export;
mod query;
mod recipe;
pub(crate) mod render;
mod served;
mod validate;
mod viewport;

pub use query::Ask;

use std::io::Write as _;
use std::path::PathBuf;

use engine::{BoundsFilter, CommandError, MaterialLibrary, NearFilter, NodeFilter};
use export::{DocumentMeta, ExportError, ExportOptions, OrderPackage, now_timestamp};
use r#final::{Curve, Look};
use model::{CameraSize, GeometryKind, Id, StructuralKind};
use project::{SceneFile, SceneFileError};

use crate::build_info;

/// The exit code of a command that did its job.
pub const EXIT_OK: i32 = 0;

/// The exit code of a command that could not do its job.
pub const EXIT_FAILED: i32 = 1;

/// The exit code of an argument list that names no command.
pub const EXIT_USAGE: i32 = 2;

/// The help text, printed by `z3l --help` and `z3l export --help`.
pub const USAGE: &str = "\
usage: z3l                 open the editor
       z3l <scene.z3l>     open the editor on that scene
       z3l catalogue [<folder>]  open the catalogue application
       z3l catalogue list [--root <folder>] [--kind <slug>] [--name <text>] [--archived]
       z3l catalogue read <id> [--root <folder>]
       z3l catalogue create --kind <slug> --name <text> [--package <name>] [--slug <text>]
                    [--thickness <mm>] [--width <mm>] [--decor <text>]
                    [--render-material <id>] [--render-finish <id>] [--folder <slug>] [--root <folder>]
       z3l catalogue edit <id> [--root <folder>] [--name <text>] [--slug <text>]
                    [--thickness <mm>] [--width <mm>] [--decor <text>]
                    [--render-material <id>] [--render-finish <id>] [--clear-finish]
                    [--clear-appearance] [--folder <slug>] [--archived true|false]
       z3l --help          print this text
       z3l --version       print the version, the commit and the file format this build reads
       z3l export <scene.z3l> --out <path> [--format bundle|single] [--no-timestamp]
                    [--price-max-age <days>]
       z3l export-mesh <scene.z3l> --out <path> [--format glb|stl]
                    [--selection <id>[,<id>...]] [--force]
       z3l render <scene.z3l> --out <path> [--size <w>x<h>] [--samples <n>] [--exposure <stops>]
                    [--studio <percent>] [--global-light] [--camera scene|fit] [--backend auto|cpu|gpu-software|gpu-rt] [--no-denoise] [--no-retire]
                    [--bounces <n>] [--diffuse-bounces <n>] [--glossy-bounces <n>]
                    [--transmission-bounces <n>] [--clamp <radiance>] [--indirect-clamp <radiance>]
                    [--denoise-strength <percent>]
                    [--denoise-levels <0..3>] [--aov <names>]
                    [--photon-map] [--photon-count <n>] [--photon-resolution <cells>]
                    [--reservoir] [--reservoir-lights <n>] [--spectral]
                    [--format png|png16|tiff16]
                    [--only <node>] [--hide <node>]...
                    [--crop x,y,w,h | --region <node>]
       z3l render-info <picture>  print the render metadata embedded in a PNG or TIFF
       z3l render-batch <scene.z3l> --out <dir> [--sweep <key>=<v1>,<v2>...]... [--manifest <json>]
                    [--size <w>x<h>] [--samples <n>] [--exposure <stops>] [--studio <percent>]
                    [--global-light] [--camera scene|fit] [--no-denoise] [--no-retire]
                    [--bounces <n>] [--diffuse-bounces <n>] [--glossy-bounces <n>]
                    [--transmission-bounces <n>] [--clamp <radiance>] [--indirect-clamp <radiance>]
                    [--denoise-strength <percent>]
                    [--photon-map] [--photon-count <n>] [--photon-resolution <cells>]
                    [--reservoir] [--reservoir-lights <n>]
                    [--only <node>] [--hide <node>]... [--crop x,y,w,h | --region <node>]
       z3l viewport <scene.z3l> --out <path> [--size <w>x<h>]
       z3l guide           print the domain guide a caller reads before it builds
       z3l knowledge [<topic>]  print the Furniture Knowledge Base index or one topic card
       z3l commands [--json] [--examples]
       z3l command <id> [--example]
       z3l run <scene.z3l> --commands <recipe.jsonl> [--out <scene>] [--product <node>] [--dry-run]
                    [--no-check]
       z3l validate <scene.z3l> [--json]    (also: z3l eval <scene.z3l>)
       z3l mcp serve [<scene.z3l>] [--product <node>] [--attach]
       z3l mcp bridge    carry this process's standard streams into the open window's channel
       z3l inspect <scene.z3l> [--product <node>] [--geometry]
       z3l query --resources
       z3l query <scene.z3l> tree|nodes|node|box|bounds|parts|diagnostics|niche|materials|render_materials
                    [--id <node>] [--at <x,y,z>] [--kind <kind>] [--geometry <kind>]
                    [--group <node>] [--under <node>] [--in-bounds x0,y0,z0,x1,y1,z1]
                    [--near x,y,z,r] [--missing-material] [--name <text>] [--limit <n>]
                    [--full] [--jsonl] [--fields a,b,...] [--compact]
       z3l query <scene.z3l> z3l://scene/tree|box|parts|diagnostics
       z3l assistant sessions list [--search <text>] [--pinned] [--json]
       z3l assistant sessions show <id> [--json]
       z3l assistant sessions export <id> [--format jsonl|markdown] [--out <path>]
       z3l scene info <scene.z3l> [--compact]
       z3l scene diff <a.z3l> <b.z3l> [--compact]
       z3l assets list [--folder <slug>]
       z3l assets promote <asset-id> [--item <item-id>] [--package <name> --kind <slug> --name <text> --slug <code>]
       z3l assets save <scene.z3l> --node <id>[,<id>...] --name <text> --folder <slug>
       z3l materials [--library standard|workspace|external|scene] [--name <text>] [--id <n>] [--short]
       z3l materials --upgrade
       z3l materials set <id> [--roughness <f>] [--coat <f>] [--finish <f>] [--fibre-axis width|height]
                    [--colour r,g,b] [--metallic <f>] [--ior <f>] [--specular <f>] [--bump <f>]
                    [--subsurface <f>] [--subsurface-radius-mm <f>] [--anisotropy <f>]
                    [--dispersion <f>] [--coat-ior <f>] [--coat-tint r,g,b] [--coat-anisotropy <f>]
                    [--name <text>] [--dry-run]
       z3l materials preview <id> --out <path> [--size <w>x<h>] [--samples <n>]
       z3l materials list [--library <origin>] [--name <text>] [--group <text>] [--id <n>]
       z3l materials libraries
       z3l materials textures [--library <origin>] [--name <text>]
       z3l materials read <id>
       z3l materials create --kind surface|light --name <text> [--id <n>] [--group <text>] [channels] [--dry-run]
       z3l materials edit <id> [channels] [--dry-run]
       z3l materials rename <id> <name> [--dry-run]
       z3l materials duplicate <id> [--new-id <n>] [--name <text>] [--dry-run]
       z3l materials delete <id> [--dry-run]
       z3l materials override <id> [--dry-run]
       z3l materials reset <id> [--dry-run]
       z3l materials folder create <path> [--dry-run]
       z3l materials folder rename <from> <to> [--dry-run]
       z3l materials texture import <file> [--as <path>] [--dry-run]
       z3l materials texture replace <path> <file> [--dry-run]
       z3l materials texture rename <path> <new-name|folder/name.png> [--dry-run]
       z3l materials texture duplicate <path> [--dry-run]
       z3l materials texture delete <path> [--dry-run]
       z3l materials texture generate --family <family> [--as <path>] [--width <px>] [--height <px>]
                    [--tile-width-mm <f>] [--tile-height-mm <f>] [--repeat <n>] [--seed <n>]
                    [--palette <c;c>] [--knot-frequency <n>] [--knot-scatter <f>] [--knot-size-mm <f>]
                    [--plank-angle <deg>] [--plank-width-mm <f>] [--plank-length-mm <f>] [--grout-mm <f>]
                    [--material <id>] [--direction <deg>] [--replace] [--dry-run]
       z3l materials library connect <folder> [--name <text>] [--dry-run]
       z3l materials library disconnect <path|name> [--dry-run]
       z3l materials library rename <path|name> <name> [--dry-run]
       z3l materials package save <folder> [--dry-run]
       z3l materials package export <archive.zip> [--dry-run]
       z3l materials package import <archive.zip> [--name <text>] [--dry-run]
       z3l materials package connect <folder> [--name <text>] [--dry-run]
       z3l materials upgrade [--dry-run]

catalogue opens the workshop's catalogue window, or without a window lists, reads, creates or edits
records through the same validated writer the window card uses. Lengths are millimetres on the line
and stored as micrometres; render materials are library ids:
  --root <folder>    the catalogue directory; the workshop's own when absent
  list               print matching records as JSON; --kind <slug>, --name <text>, --archived
  read <id>          print one record as JSON
  create             --package <name> --kind <slug> --name <text> [--slug <text>]
                     [--thickness <mm>] [--width <mm>] [--decor <text>] [--folder <slug>]
  edit <id>          change one record; --name, --slug, --thickness, --width, --decor, --folder,
                     --archived true|false, --render-material/--render-finish, --clear-finish,
                     --clear-appearance

export writes an order package from a saved scene without opening a window:
  --out <path>       the package directory for `bundle`, the package file for `single`
  --format <form>    `bundle` (the default) writes the manifest plus one JSON Lines file and a CSV
                     copy per table; `single` writes the manifest and every table into one JSON file
  --price-max-age <days>
                     flag a material's price older than this many days, judged against the export
  --no-timestamp     leave the export time out of the manifest, so a package can be compared

export-mesh writes evaluated triangle geometry as GLB or binary STL without opening a window:
  --out <path>       where the mesh goes; .glb or .stl names the format when `--format` is absent
  --format <form>    `glb` (glTF 2.0, metres, Y-up, node names and basic PBR colours) or `stl`
                     (binary STL, millimetres, Z-up); an explicit format must agree with the suffix
  --selection <ids>  export only these node ids (comma-separated) and their descendants;
                     `--selected` is the same option; absent exports the whole scene
  --force            replace an existing output file; `--overwrite` is the same option; absent
                     refuses an existing file instead of overwriting it

render draws the final image of a saved scene and writes it as a PNG, with no window:
  --out <path>       where the PNG goes
  --size <w>x<h>     the image size in pixels; 1920x1080 by default
  --samples <n>      the samples per pixel; 4 is a draft, 256 is a catalogue plate
  --exposure <stops> the exposure applied before the filmic curve; one stop by default
  --studio <percent> the studio behind the scene, as a percentage of a white room; 30 by default,
                     which is the black background a render has always had
  --camera <scene|fit>
                     `scene` (the default) is the active authored camera, which is the view the
                     viewport shows; `fit` is the framing the viewport opens a scene with, which
                     is what a scene without a camera, or one whose camera looks elsewhere, needs
  --backend <auto|cpu|gpu-software|gpu-rt>
                     which tracing backend runs the render: `auto` (the default) chooses hardware
                     ray query or the GPU software BVH from the device; `cpu` is the standalone CPU
                     path tracer that opens no GPU device; `gpu-software` and `gpu-rt` pin the two
                     GPU paths for comparison
  --no-denoise       write the samples' own average and no filter over it: the picture is grainier
                     and a board's own texture stays as sharp as the sample count allows
  --no-retire        trace every pixel to the full --samples count instead of letting a pixel stop
                     when its error bar converges; off by default, a diagnostic switch for
                     experiments
  --bounces <n>      the most light bounces a path takes, 1 to 2048; 12 by default (Y88)
  --diffuse-bounces <n>
                     the most diffuse bounces one path takes, 1 to 2048; 6 by default
  --glossy-bounces <n>
                     the most glossy bounces one path takes, 1 to 2048; 8 by default
  --transmission-bounces <n>
                     the most transmission bounces one path takes, 1 to 2048; 12 by default
  --clamp <radiance> ceiling on one sample's total linear radiance, 0 (off) to 1000000; 0 by default
  --indirect-clamp <radiance>
                     ceiling on one sample's indirect linear radiance, 0 (off) to 1000000; 10 by
                     default, matching the reference firefly clamp while leaving direct light whole
  --photon-map       trace a photon pass before the image and gather its diffuse estimate, so glass
                     caustics and glossy paths are carried by photons instead of rare path draws;
                     off by default, which is the tracer of before byte for byte
  --photon-count <n> photons the pass emits, 1024 to 1048576; 131072 by default
  --photon-resolution <cells>
                     cells along the frame's longest side of the normal-aware photon hash grid, 4 to
                     32; 16 by default, which bounds the grid at about 10 MiB at the cap
  --reservoir        reuse direct-light samples across neighbour pixels in a weighted reservoir over
                     point and rectangular lights; off by default, which is the tracer of before
                     byte for byte
  --reservoir-lights <n>
                     fresh light samples one reservoir vertex draws per sample, 1 to 16; 1 by default
  --spectral         sample one wavelength per path, convert through CIE XYZ to linear sRGB, and
                     evaluate glass absorption and dispersion at that wavelength; off by default,
                     which keeps the RGB tracer byte for byte
  --format <form>    output file: `png` (the default), `png16` (sixteen-bit RGBA PNG) or `tiff16`
                     (sixteen-bit RGB TIFF); the sixteen-bit forms carry the same toned picture
  --neural-denoise   refine the filtered picture with the learned network (off by default; keeps the
                     wavelet filter as the fallback)
  --time-budget <seconds>
                     spend samples until this many seconds have passed, then finish on the samples
                     taken; 0 (the default) is no limit, and a budget run filters the direct and
                     diffuse indirect light apart
  --denoise-strength <percent>
                     how much of the filter's picture is blended into the samples, 0 to 100; 100 by
                     default, 0 is the samples as they are even with the filter on
  --denoise-levels <n>
                     how many à-trous filter levels the denoise runs, 0 to 3; 2 by default (the
                     measured level, Y41), and 0 writes the samples' own average unchanged (Y40)
  --aov <names>      write one linear diagnostic picture per comma-separated channel beside --out
                     as <stem>.<name>.png: raw, direct, indirect, albedo, normal, distance, variance,
                     visibility, or `all`. They are eight-bit linear PNGs with fixed scales: radiance
                     and albedo use 1.0 = code 255 (clipped), normal maps 0.5 + 0.5 n, distance maps
                     10 000 mm = code 255, variance maps 1/256 = code 255, visibility is 0..1; no
                     exposure, look or transfer curve is applied
  --look-curve <filmic|agx>
                     the filmic curve; `filmic` is the ACES fit the crate has always used
  --temperature <kelvin>
                     white balance from 2000 to 12000 K, 6500 by default (neutral)
  --tint <percent>   green-magenta trim from -100 to 100, 0 by default (neutral)
  --glare <percent>  soft glare strength from 0 to 100, 0 by default (off)
  --glare-threshold <x>
                     linear radiance above which a pixel glows, 0 to 16, 1 by default
  --glare-radius <px>  glare reach from 1 to 64 pixels, 16 by default
  --contrast <percent> display contrast trim from 50 to 150, 100 by default
  --saturation <percent>  display saturation trim from 0 to 200, 100 by default
  --vignette <percent>    corner darkening from 0 to 100, 0 by default
  --aberration <percent>  chromatic fringing from 0 to 100, 0 by default
  --only <node>      draw only this node and its descendants, framed on its world bounds
  --hide <node>      omit this node and its descendants; may be repeated
  --crop x,y,w,h     trace only this rectangle of the full frame and write it as the image: the
                     rectangle is in pixels of --size from its top-left corner, and its width and
                     height are the output's, so the picture matches the full render's pixels there
  --region <node>    trace only the screen rectangle that frames this node's world bounds under the
                     chosen camera, with the full frame at --size; the output is that rectangle
  The document is read and never written.
  Every picture `render` and `render-batch` write — png, png16 or tiff16 — embeds one deterministic
  `z3l:render` metadata block recording the size, samples, bounces (total and per lobe), clamps, denoiser, spectral mode,
  environment, exposure, look, area, camera and lens, the build that wrote it, and the tracing
  backend (`cpu`, `gpu-software` or `gpu-rt`) with its adapter and ray-query feature facts; no
  timestamp or wall time is recorded, so the same render writes byte-identical files. Runtime
  timings are printed by `render`/`render-batch` and recorded in `render-batch`'s `metadata.json`
  instead. `z3l render-info <picture>` prints the block.

render-info prints the render metadata embedded in a PNG or TIFF picture, one key=value line per
field; a file without a Z3L record is refused with a sentence naming the file.

render-batch renders several variants of one scene into numbered PNGs, a contact sheet and a JSON
metadata file, with the scene read once and the frame evaluated once. Each variant's entry in
metadata.json carries a `timing` record (wall, process CPU on Linux, GPU batch total, sample rate
and build/trace/denoise phases in milliseconds), and the same numbers print as one line per render;
`z3l render` prints its own timing line after the picture size:
  --out <dir>        the output folder: variant-001.png, variant-002.png, ...,
                     contact-sheet.png and metadata.json
  --sweep <key>=<v1>,<v2>,...
                     repeat for each swept key; the variants are the cartesian product of the
                     lists. Keys: size (w x h), samples, studio, exposure, camera (scene|fit).
                     A bad key or value is refused by name before any image is traced.
  --manifest <json>  a JSON manifest: either an array of variant override objects, or an object
                     with optional `base`, `sweeps` and `variants` fields; an override names any
                     of size, samples, studio, exposure, camera, no_denoise, only, hide, crop or
                     region, and an unknown parameter is refused by name
  The other flags are the same as `render` and set the base every variant starts from.
  At most 64 variants are accepted; a geometry failure in any variant stops the batch with a
  nonzero exit and a sentence naming the variant.

viewport draws what the viewport shows of a saved scene and writes it as a PNG, with no window:
  --out <path>       where the PNG goes
  --size <w>x<h>     the picture size in pixels; the active authored camera's frame when the scene has
                     one, 1920x1080 otherwise
  The document is read and never written: the picture is the viewport's own look, drawn from the
  active authored camera when the scene has one and fitted to the scene otherwise.

guide prints the domain this build works in as one JSON value: the two worlds of the program,
the order of a build from scratch, the shapes a product frame takes, the three stances of a
panel, the semantic classes with the words a person types for them, the units, the sides, and
the one aiming convention of cameras and lights along local -Z.
A caller reads it before it composes anything; the same value travels in the tool server's
`command_list` answer.

knowledge prints the Furniture Knowledge Base: with no topic the bounded index of construction
and verification topics plus the on-demand render/material skills, with a topic id one compact
card of rules, class codes, command ids, guide keys, workshop-profile fields and source citations.
It is read-only and answers the same value as the assistant's `knowledge` tool.

commands lists what this build can dispatch: one id, its label and what it creates.
  --json             print one JSON array instead of one line per command; each row carries the
                     JSON Schema of the parameters the command takes
  --examples         print one JSON array of the worked examples: a minimal parameter object, the
                     unit names of its physical fields and a sentence naming the unit rule

command prints one command's row, or with `--example` its worked minimal parameter object with
unit names and a sentence — the shape a recipe can copy, with ids from the sample scene.
  --example          print the curated example instead of the command's schema row

run dispatches a recipe -- one JSON object per line, `{\"command\": <id>, \"params\": {...}}` --
into one session. The whole file is one undo entry's worth of work: the scene is read once, the
commands run in order, and the result is written once, at the end -- or not at all if a line fails.
  --commands <path>  the recipe file, one command per line; a blank line is skipped
  --out <scene>      write the result here instead of over the scene the line read
  --product <node>   the product the recipe works in; a scene with exactly one product opens it
                     by itself, and a part can only be created inside an open one
  --dry-run          dispatch every command and write nothing, so the recipe can be checked first

mcp serve speaks the Model Context Protocol over standard input and output, so a client we do not
ship can list the commands and dispatch them. It binds no port and prints no report: those streams
are the protocol's. A scene named on the line is written back when a batch lands; without one the
document lives in memory and every answer says nothing was written.
  --product <node>   the product the tools work in; a scene with exactly one product opens it
  --attach           serve the local control channel instead of the standard streams: 127.0.0.1 on
                     an ephemeral port, a token minted for this run and written into the settings
                     folder, and `ui_inspect` beside the five tools. The channel stops when standard
                     input closes, and that is how a parent ends it.

mcp bridge carries this process's standard input and output into the control channel the open
window published, and back. It is the command an agent process is handed as one of its MCP servers:
the program speaks the protocol on its own stdio, the bridge presents the run token from the settings
folder and copies bytes, and every call still lands in the window at a frame boundary. It prints
nothing on standard output, because that stream is the protocol's, and it stops when either side
closes. The token is never in the bridge's own arguments.

query reads the scene and prints one JSON answer; it never writes:
  tree         every node with its id, kind, name and children
  nodes        one row per node below the root: its geometry kind, vertex and face counts, local
               and world bounds, material and render material, and the import leftover it is;
               `total` counts every match and `leftovers` counts the garbage classes, while the
               rows stop at `--limit` (100 by default, at most 1000)
  node         one node in detail; `--id <node>` names it and `--full` adds its placement, world
               matrix, properties, materials and, for a panel, its outline segments with local and
               world coordinates, banding, bevels, end profiles and machining (U191)
  box          the box a product reserves, in its own frame and in world millimetres
  bounds       the box a node occupies, in its own frame and in the world: `--id <node>` of a
               panel, a body, a product or a container with a part in it
  parts        the cut list -- the published `parts` table of the order package
  diagnostics  every panel problem the catalogue resolves, with a stable code
  niche        the empty space around a point: `--at <x,y,z>` in world millimetres, or `--id`
               of a node for the space at its origin
  render_materials  every render material of the merged library: global id, name, library origin,
               read-only flag, base channels and compact decor and roughness summaries
  --id <node>  the node a report is about, where the report takes one
  --at <x,y,z> the point `niche` measures, in world millimetres
  --kind <kind>       `nodes` only: panel, container, object, camera, light, instance or drilling
  --geometry <kind>   `nodes` only: path, asset, feature or primitive
  --group <node>      `nodes` only: the container whose subtree the rows cover
  --under <node>      `nodes` only: keep the named node and everything below it in the tree
  --in-bounds x0,y0,z0,x1,y1,z1
                      `nodes` only: keep rows whose world bounds overlap this world box, in mm
  --near x,y,z,r      `nodes` only: keep rows whose world bounds lie within r mm of the point
  --missing-material  `nodes` only: keep the panels and objects with no render material
  --name <text>       `nodes` only: keep rows whose node name contains the text, without case
  --limit <n>         `nodes` only: how many rows to print, 1 to 1000
  --full              `node` only: include the node's full detail
  --jsonl             `nodes` and `node` only: one compact JSON object per line, no envelope
  --fields a,b,...    `nodes` and `node` only: keep only these top-level fields on each row
  --compact           print the JSON answer on one line instead of pretty-printed
  --resources  list the questions a client may read by URI instead of calling, and the media
               type of their answers; the reserved boxes, the tree, the cut list and the issues
               are stable, so a resource is read at z3l://scene/<name> and cached by the
               revision the answer carries

scene reads one or two saved scenes without opening a window and prints one JSON summary:
  info <scene.z3l>      node counts by kind, geometry references, world bounds and material counts
  diff <a.z3l> <b.z3l>  nodes added, removed or changed between the two files, with the fields
                        that differ; node ids are the document's own ids
  --compact             print the summary on one line instead of pretty-printed

inspect runs the rules over a saved scene and prints one JSON list of what they prove:
  --product <node>   the product the rules start from; a scene with one product is read without it
  --geometry         also evaluate every panel, object and instance through the geometry kernel and
                     add the same checked count and failure list validate prints
  Every finding carries its stable code, its severity, the document ids it blames, one sentence and
  the commands a fix would dispatch; nothing is written and the file is never changed.

materials lists the workshop's render material library as one JSON object; it never writes:
  --library <origin> keep only one library: standard, workspace or external
  --name <text>      keep only names containing the text, without case
  --id <n>           keep only the record with this global id
  --short            print one line per record with id, name, origin and read-only state
  It reads the embedded standard set and the workshop's library beside settings.json; a library
  that cannot be read is reported as a sentence naming the file.
  --upgrade          rewrite the workshop's own library.json in the schema this build reads,
                     keeping the old file beside it as a backup; an older file the current reader
                     still accepts is validated first, and a current, newer or unconvertible file
                     is refused with a sentence and written nowhere (ADR 0306)

materials set edits one record of the workshop's own library and prints the record it wrote back:
  --roughness <f>    the base's microfacet roughness, 0 to 1
  --colour r,g,b     the base's linear RGB albedo, 0 to 1 per channel
  --metallic <f>     the base's metallic level, 0 to 1
  --ior <f>          the base's index of refraction, 1 to 4
  --specular <f>     the base's dielectric specular level, 0 to 1
  --bump <f>         the base's bump strength, 0 to 1
  --subsurface <f>   the base's subsurface scattering weight, 0 to 1
  --subsurface-radius-mm <f>  the base's subsurface mean penetration depth, 0 to 100 mm
  --anisotropy <f>   the base's GGX metal anisotropy along the grain, 0 to 1
  --dispersion <f>   the base's glass per-channel index offset, 0 to 0.5
  --coat-anisotropy <f>  the coat's GGX anisotropy along the grain, 0 to 1
  --coat <f>         the coat's weight, 0 to 1; a record without a coat gains one at full weight
  --finish <f>       the coat's gloss in percent, 0 to 100; a record without a coat gains one
  --coat-ior <f>     the coat's own index of refraction, 1 to 4
  --coat-tint r,g,b  the coat's linear RGB tint, 0 to 1 per channel
  --fibre-axis width|height
                     which axis of the decor picture the board's fibre runs along
  --name <text>      a new name for the record
  --dry-run          validate the edit and print the record it would write; write nothing
  Before the new library is written atomically the old file is copied byte for byte into the first
  free sibling library.json.bak, library.json.2.bak and so on, and the backup is named in the
  report. The embedded standard set and a connected external library are read-only: a record of
  theirs is refused with the library or the file it belongs to and written nowhere. A value out of
  range is refused with the field and the range it crossed.

materials preview traces one record to a PNG with the material window's own preview scene:
  --out <path>       where the PNG goes
  --size <w>x<h>     the image size in pixels; 360x250 by default
  --samples <n>      the samples per pixel; 12 by default
  The record may come from any library the workspace reads: standard, workspace, external or the
  scene's own overrides (U194).

materials create, edit, rename, duplicate, delete, override, reset, folder, texture, library,
package and upgrade perform the same operations the material window and the MCP `materials` tool
perform (J34), through one shared layer: every write validates the whole library before touching a
file, keeps the replaced file byte for byte as a backup, logs the write and prints the same JSON
report the MCP tool answers with. Every mutating command takes `--dry-run` and writes nothing.
The channel flags of `create` and `edit` are below. Every colour flag is linear RGB in 0 to 1 per
channel; every `--...-mm` flag is in millimetres, while the JSON wire of the MCP `materials` tool
takes a Length as an integer count of micrometres (`scale: 400` is 0.4 mm):
  --name <text>      a new name
  --group <text>     the folder path; an empty string clears it
  --colour r,g,b     the base's linear RGB albedo, 0 to 1 per channel
  --roughness <f>    the base's microfacet roughness, 0 to 1
  --metallic <f>     the base's metallic level, 0 to 1
  --ior <f>          the base's index of refraction, 1 to 4
  --transmission <f> the base's transmission share, 0 to 1
  --absorption r,g,b the base's absorption per millimetre, linear RGB
  --specular <f>     the base's dielectric specular level, 0 to 1
  --emission r,g,b   the base's emission colour (for a Light: its emission colour)
  --emission-strength <f> the base's emission multiplier (for a Light: its intensity), 0 to 1000
  --sheen <f>        the base's sheen weight, 0 to 1
  --sheen-roughness <f> the base's sheen roughness, 0 to 1
  --sheen-tint r,g,b the base's sheen tint, linear RGB
  --bump <f>         the base's bump strength, 0 to 1
  --subsurface <f>   the base's subsurface scattering weight, 0 to 1
  --subsurface-radius-mm <f>  the base's subsurface mean penetration depth, 0 to 100 mm
  --anisotropy <f>   the base's GGX metal anisotropy along the grain, 0 to 1
  --dispersion <f>   the base's glass per-channel index offset, 0 to 0.5
  --coat <f>         the coat's weight, 0 to 1; a record without a coat gains one
  --finish <f>       the coat's gloss percent, 0 to 100; a record without a coat gains one
  --coat-ior <f>     the coat's own index of refraction, 1 to 4
  --coat-tint r,g,b  the coat's linear RGB tint
  --coat-anisotropy <f>  the coat's GGX anisotropy along the grain, 0 to 1
  --clear-coat       remove the coat
  --fibre-axis width|height  (alias --decor-fibre) which axis of the decor picture the grain runs along
  --decor-picture <path>  set the decor picture (`textures/...`)
  --decor-width-mm <f> -decor-height-mm <f>  one tile's width and height in millimetres
  --decor-offset-mm x,y  shift the picture along the surface in millimetres
  --decor-angle <deg>    the continuous grain direction in degrees, 0 to under 360
  --decor-projection planar|box
  --clear-decor      remove the decor
  --normal-picture <path> -normal-strength <f>  set the tangent-space normal map and its strength
  --clear-normal     remove the normal map
  --roughness-noise-pattern fine|brushed|grain|pores|cloud
  --roughness-noise-strength <f>   share of the base roughness, 0 to 1
  --roughness-noise-scale-mm <f>   cell size in millimetres, 1 to 10,000 mm (1000..=10,000,000 um)
  --clear-roughness-noise  remove the procedural roughness noise
  --emboss <preset>  set a built-in EGGER-like emboss preset (pg, hg, pm, sm, st2, st15, st9,
                     st10, st12, st22, st28, st29, st38, st37, st33, st36)
  --emboss-custom <json|file>  set a custom row of raw generator settings (JSON object or file path)
  --emboss-copy-to-custom  turn an existing preset's own settings into a custom row
  --emboss-length-mm <f> --emboss-width-mm <f> --emboss-depth-mm <f> --emboss-grain-angle <deg> --emboss-seed <n>
  --emboss-roughness <f> -emboss-contrast <f>
  --clear-emboss     remove the emboss
  --light-colour r,g,b  -light-temperature <K>  a Light's colour or blackbody temperature, one at a time
  --light-intensity <f>  a Light's radiance multiplier, 0 to 1000
  --light-mask <path>    a Light's emission mask picture
  --light-spread <f>     a Light's directionality, 0 to 1
  --light-near-start-mm <f> -light-near-end-mm <f>  a Light's near fade in millimetres
  --light-two-sided true|false  whether a Light emits from both faces
A standard record is edited by saving a workspace override under its id; `materials override`
copies a standard record into the workspace explicitly and `materials reset` removes that override.
An external library is read-only. `materials texture` operates on the workspace `textures/` folder
(import, replace, rename, duplicate, delete, list, generate); `materials texture generate` draws a
tileable procedural decor (wood, parquet, laminate, marble, ceramic or fruit) from physical numbers
and a seed, writes it as a PNG and can attach it to a Surface record as its decor; `materials library` manages external
connections; `materials package` saves a folder package, exports an archive, imports/connects one;
`materials upgrade` rewrites an older workshop library schema keeping the old bytes as a backup.
";

/// What one run of the program does.
///
/// The comparison is partial, because a query may name a world point and a point is a float.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Arguments name no command: open the editor, which is what a double click does.
    Window,
    /// Open the editor on a scene: the same tab the File menu's *Open* makes.
    ///
    /// Whether the file exists is the opener's business, so a mistyped name reaches the status bar
    /// as a sentence instead of ending the process with a usage code.
    Scene(PathBuf),
    /// Open the catalogue application: the window that edits the workshop's catalogue.
    ///
    /// The folder is the one the editor watches unless the line names another, so a workshop can hold
    /// two packages side by side and edit one of them.
    Catalogue(Option<PathBuf>),
    /// List, read, create or edit catalogue records without a window (O46).
    CatalogueRecord(CatalogueArgs),
    /// Print this text and exit.
    Help(&'static str),
    /// Print the line this build names itself with and exit: the version, the commit it was compiled
    /// from and the file format it reads (K6).
    Version,
    /// Write an order package and exit.
    Export(ExportArgs),
    /// Write evaluated triangle geometry as GLB or binary STL and exit (K33).
    ExportMesh(ExportMeshArgs),
    /// Draw the final image of a saved scene and exit.
    Render(RenderArgs),
    /// Draw a swept batch of images, a contact sheet and metadata and exit.
    RenderBatch(RenderBatchArgs),
    /// Print the render metadata embedded in a PNG or TIFF picture (Y47).
    RenderInfo(PathBuf),
    /// Draw the viewport picture of a saved scene and write it as one PNG (U180).
    Viewport(ViewportArgs),
    /// Print the domain guide a caller reads before it builds and exit.
    Guide,
    /// Print the Furniture Knowledge Base index or one topic card and exit (J55).
    Knowledge {
        /// The stable topic id; absent prints the bounded index.
        topic: Option<String>,
    },
    /// List the commands this build can dispatch and exit.
    Commands {
        /// Print one JSON array instead of one line per command.
        json: bool,
        /// Print the curated worked examples instead of the command list (U193).
        examples: bool,
    },
    /// Print one command's row or its worked example (U193).
    One {
        /// The stable command id.
        id: String,
        /// Whether to print the worked example instead of the schema row.
        example: bool,
    },
    /// Dispatch a recipe into one session and save the result once.
    Run(RunArgs),
    /// Build every panel, object and instance through the geometry kernel and report failures (U190).
    Validate(ValidateArgs),
    /// Serve the tools over the standard streams and exit when the client closes them.
    Mcp(McpArgs),
    /// Carry this process's standard streams into the open window's control channel and back.
    ///
    /// It is the MCP server an agent process is handed: the process speaks the protocol on its own
    /// stdio, and the door it reaches is the one window a person is looking at (ADR 0188, ADR 0230).
    McpBridge,
    /// Read the scene and print one JSON report.
    Query(QueryArgs),
    /// Inspect or export saved local assistant chat sessions (J47).
    Assistant(AssistantArgs),
    /// Print a summary of one saved scene (U191).
    SceneInfo(SceneInfoArgs),
    /// Compare two saved scenes and print what changed (U191).
    SceneDiff(SceneDiffArgs),
    /// List the workshop's render material library and exit (U178).
    Materials(MaterialsArgs),
    /// Inspect or edit the workspace's interior asset library without a window (N45).
    Assets(AssetsArgs),
    /// Edit one record of the workshop's own render-material library (U194).
    MaterialSet(MaterialSetArgs),
    /// Trace one render material record to a PNG, with no window (U194).
    MaterialPreview(MaterialPreviewArgs),
    /// One shared material-library operation (J34), performed by the same layer the window and
    /// the MCP tool use.
    MaterialOp(materials::MaterialRequest),
    /// Run the inspector's rules over a saved scene and print what they prove.
    Inspect(InspectArgs),
}

/// One `assets` request, already checked (N45).
#[derive(Clone, Debug, PartialEq)]
pub struct AssetsArgs {
    /// The action the line names.
    pub action: AssetsAction,
}

/// What one `z3l assets` line does.
#[derive(Clone, Debug, PartialEq)]
pub enum AssetsAction {
    /// List the semantic folders and assets, optionally under one folder.
    List {
        /// The folder slug to filter by.
        folder: Option<String>,
    },
    /// Promote an asset to a new nomenclature item or link it to an existing one.
    Promote {
        /// The asset to promote.
        asset: model::ItemId,
        /// An existing item to link to instead of creating one.
        item: Option<model::ItemId>,
        /// The workshop package folder a new item lands in.
        package: Option<String>,
        /// The kind slug of a new item.
        kind: Option<String>,
        /// The name of a new item.
        name: Option<String>,
        /// The slug of a new item.
        slug: Option<String>,
    },
    /// Save nodes of a saved scene as one origin-zero asset.
    Save {
        /// The scene to read.
        scene: PathBuf,
        /// The node ids to save.
        nodes: Vec<model::Id>,
        /// The asset's name.
        name: String,
        /// The semantic folder slug.
        folder: String,
    },
}

/// One headless `z3l catalogue` request (O46).
#[derive(Clone, Debug, PartialEq)]
pub struct CatalogueArgs {
    /// The catalogue folder, or the workshop's own when absent.
    pub root: Option<PathBuf>,
    /// What the verb asks the directory to do.
    pub action: CatalogueAction,
}

/// What one headless `z3l catalogue` line does (O46).
#[derive(Clone, Debug, PartialEq)]
pub enum CatalogueAction {
    /// List matching records.
    List {
        /// The kind slug to narrow to.
        kind: Option<String>,
        /// Text matched against the name, slug and external keys.
        name: Option<String>,
        /// Whether retired records are listed beside live ones.
        archived: bool,
    },
    /// Read one record by id.
    Read {
        /// The record to read.
        id: model::ItemId,
    },
    /// Create one record in a package.
    Create {
        /// The package folder name; the only connected package when absent.
        package: Option<String>,
        /// The kind slug.
        kind: String,
        /// The name a person reads.
        name: String,
        /// The slug inside the kind; derived from the name when absent.
        slug: Option<String>,
        /// The thickness in millimetres.
        thickness: Option<units::Length>,
        /// The width in millimetres.
        width: Option<units::Length>,
        /// The decor text.
        decor: Option<String>,
        /// The render material named as the base.
        material: Option<model::MaterialRef>,
        /// The render material named over the base.
        finish: Option<model::MaterialRef>,
        /// The folder slug the record is filed in.
        folder: Option<String>,
    },
    /// Edit one record.
    Edit {
        /// The record to edit.
        id: model::ItemId,
        /// A new name.
        name: Option<String>,
        /// A new slug.
        slug: Option<String>,
        /// A new thickness in millimetres.
        thickness: Option<units::Length>,
        /// A new width in millimetres.
        width: Option<units::Length>,
        /// New decor text.
        decor: Option<String>,
        /// A new render base.
        material: Option<model::MaterialRef>,
        /// A new render finish.
        finish: Option<model::MaterialRef>,
        /// Whether to clear the finish while keeping the base.
        clear_finish: bool,
        /// Whether to clear the whole render appearance.
        clear_appearance: bool,
        /// The folder slug the record is filed in.
        folder: Option<String>,
        /// Whether the record is retired from production.
        archived: Option<bool>,
    },
}

/// One `run` request, already checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunArgs {
    /// The saved scene to read.
    pub scene: PathBuf,
    /// The recipe file: one command per line.
    pub commands: PathBuf,
    /// Where the result is written; the scene read when it is absent.
    pub out: Option<PathBuf>,
    /// The product the run works in; the document's only product when it is absent.
    pub product: Option<Id>,
    /// Whether the recipe runs without writing anything.
    pub dry_run: bool,
    /// Whether the resulting scene is checked through the geometry kernel before writing.
    pub check_geometry: bool,
}

/// One `validate` request, already checked (U190).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidateArgs {
    /// The saved scene to check.
    pub scene: PathBuf,
    /// Whether the answer is one JSON object instead of human lines.
    pub json: bool,
}

/// One `z3l assistant sessions` request (J47).
#[derive(Clone, Debug, PartialEq)]
pub struct AssistantArgs {
    /// The session verb and its options.
    pub action: AssistantAction,
}

/// What one `z3l assistant sessions` line does (J47).
#[derive(Clone, Debug, PartialEq)]
pub enum AssistantAction {
    /// List or search saved sessions.
    List {
        /// Optional text matched against names, projects, models and transcript words.
        search: Option<String>,
        /// Keep only pinned sessions.
        pinned: bool,
        /// Print JSON instead of tab-separated rows.
        json: bool,
    },
    /// Show one session's metadata, signals and transcript.
    Show {
        /// The session id.
        id: String,
        /// Print the complete record list as JSON.
        json: bool,
    },
    /// Export one session as JSONL or Markdown.
    Export {
        /// The session id.
        id: String,
        /// The requested format; absent means `jsonl`.
        format: Option<String>,
        /// A file to write; absent prints to standard output.
        out: Option<PathBuf>,
    },
}

/// One `mcp serve` request, already checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpArgs {
    /// The saved scene to serve; absent serves a new document that is never written.
    pub scene: Option<PathBuf>,
    /// The product the tools work in; the document's only product when it is absent.
    pub product: Option<Id>,
    /// Whether to serve the local control channel instead of the standard streams.
    pub attach: bool,
}

/// One `query` request, already checked.
#[derive(Clone, Debug, PartialEq)]
pub struct QueryArgs {
    /// The saved scene to read; absent lists the resources instead.
    pub scene: Option<PathBuf>,
    /// The question, or the table of resources to print.
    pub ask: Ask,
    /// The node the question is about, where the question takes one.
    pub id: Option<Id>,
    /// The point `niche` measures, in world millimetres.
    pub at: Option<[f64; 3]>,
    /// The filter of the `nodes` report; empty for every other report.
    pub filter: NodeFilter,
    /// Whether `node` includes its full detail (U191).
    pub full: bool,
    /// Whether rows are printed one compact JSON object per line (U191).
    pub jsonl: bool,
    /// The top-level row fields to keep, when the line names them (U191).
    pub fields: Option<Vec<String>>,
    /// Whether the JSON answer is printed on one line (U191).
    pub compact: bool,
}

/// One `scene info` request, already checked (U191).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneInfoArgs {
    /// The saved scene to summarise.
    pub scene: PathBuf,
    /// Whether the JSON is printed on one line.
    pub compact: bool,
}

/// One `scene diff` request, already checked (U191).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneDiffArgs {
    /// The scene before.
    pub first: PathBuf,
    /// The scene after.
    pub second: PathBuf,
    /// Whether the JSON is printed on one line.
    pub compact: bool,
}

/// One `materials` request, already read from the line (U178).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MaterialsArgs {
    /// Keep only records of this library origin.
    pub library: Option<MaterialLibrary>,
    /// Keep only names containing this text, without case.
    pub name: Option<String>,
    /// Keep only the record with this global id.
    pub id: Option<u32>,
    /// Print one line per record instead of JSON.
    pub short: bool,
    /// Rewrite the workshop's own library file in the schema this build reads, keeping a backup.
    pub upgrade: bool,
}

/// One `materials set` request, already read from the line (U194).
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialSetArgs {
    /// The global id of the record to edit.
    pub id: u32,
    /// The channels the edit changes.
    pub edit: materials::MaterialEdit,
    /// Validate and print the record without writing the library.
    pub dry_run: bool,
}

/// One `materials preview` request, already read from the line (U194).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialPreviewArgs {
    /// The global id of the record to trace.
    pub id: u32,
    /// Where the PNG goes.
    pub out: PathBuf,
    /// The picture width in pixels.
    pub width: u32,
    /// The picture height in pixels.
    pub height: u32,
    /// The samples per pixel.
    pub samples: u32,
}

/// One `inspect` request, already checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InspectArgs {
    /// The saved scene to read.
    pub scene: PathBuf,
    /// The product the rules start from; the document's only product when it is absent.
    pub product: Option<Id>,
    /// Whether to evaluate the scene's geometry and include the validation list (U190).
    pub geometry: bool,
}

/// One `export` request, already checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportArgs {
    /// The saved scene to read.
    pub scene: PathBuf,
    /// The package directory (`bundle`) or package file (`single`).
    pub out: PathBuf,
    /// Which of the two package forms to write.
    pub format: Format,
    /// Whether the manifest carries the export time.
    pub timestamp: bool,
    /// The age past which a price is flagged stale, in days; absent makes no verdict.
    pub price_max_age_days: Option<u32>,
}

/// One `export-mesh` request, already checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportMeshArgs {
    /// The saved scene to read.
    pub scene: PathBuf,
    /// Where the mesh is written.
    pub out: PathBuf,
    /// The format written: from the flag or the output suffix.
    pub format: export::MeshFormat,
    /// Selected roots limiting the export, or `None` for the whole scene.
    pub selection: Option<Vec<Id>>,
    /// Whether an existing output file may be replaced.
    pub overwrite: bool,
}

/// One `render` request, already read from the line.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderArgs {
    /// The saved scene to read.
    pub scene: PathBuf,
    /// Where the PNG goes.
    pub out: PathBuf,
    /// The image width in pixels.
    pub width: u32,
    /// The image height in pixels.
    pub height: u32,
    /// The samples taken per pixel.
    pub samples: u32,
    /// The exposure stops applied before the filmic curve.
    pub exposure: f32,
    /// The studio behind the scene, in percent of a white room.
    pub studio: f32,
    /// Whether the built-in key and studio environment are in the render; off, only scene lights are.
    pub global_light: bool,
    /// Which camera the image is drawn from.
    pub camera: CameraChoice,
    /// Which tracing backend renders the image (Y92); auto is the default.
    pub backend: r#final::Backend,
    /// Whether the finished image is left unfiltered, which keeps a board's own texture sharp.
    pub no_denoise: bool,
    /// Whether early pixel retirement is off, tracing every pixel to the full request (Y39).
    pub no_retire: bool,
    /// How much of the filter's picture is blended in, in percent of 100 (Y23).
    pub denoise_strength: f32,
    /// How many à-trous filter levels run, 0 to 3 (Y40).
    pub denoise_levels: u32,
    /// Diagnostic linear AOV channels written beside --out (Y40).
    pub aovs: Vec<r#final::Aov>,
    /// Whether the learned pass refines the filtered picture (Y20).
    pub neural_denoise: bool,
    /// The time budget in seconds (Y21): zero is no limit.
    pub time_budget: f32,
    /// The most light bounces one path takes.
    pub bounces: u32,
    /// The most diffuse bounces one path takes.
    pub diffuse_bounces: u32,
    /// The most glossy bounces one path takes.
    pub glossy_bounces: u32,
    /// The most transmission bounces one path takes.
    pub transmission_bounces: u32,
    /// Ceiling on one sample's linear radiance; zero is off.
    pub clamp: f32,
    /// Ceiling on one sample's indirect linear radiance; zero is off.
    pub indirect_clamp: f32,
    /// Whether the photon pass runs and the diffuse gather replaces the diffuse continuation (Y26).
    pub photon_map: bool,
    /// How many photons the pass emits when the map is on.
    pub photon_count: u32,
    /// How many cells the photon grid has along the frame's longest side.
    pub photon_resolution: u32,
    /// Whether direct light reuses weighted reservoirs across neighbour pixels (Y29).
    pub reservoir: bool,
    /// How many fresh light candidates one reservoir vertex draws per sample (Y29).
    pub reservoir_lights: u32,
    /// Whether the transport samples one wavelength per path (Y35).
    pub spectral: bool,
    /// The file format the finished image is written in (Y35).
    pub format: r#final::Format,
    /// The look the finished picture is toned with (Y22).
    pub look: Look,
    /// Show only this node and its descendants, framing its bounds (U179).
    pub only: Option<Id>,
    /// Omit these nodes and their descendants (U179).
    pub hide: Vec<Id>,
    /// Trace only this rectangle of the full frame (U192).
    pub crop: Option<CropRect>,
    /// Trace only the rectangle framing this node's world bounds (U192).
    pub region: Option<Id>,
}

pub(crate) use crate::render_plan::CropRect;

/// One swept key and its list of values, in the order the line wrote them (U192).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SweepSpec {
    /// The key: size, samples, studio, exposure or camera.
    pub key: String,
    /// The values, each parsed by the key's own rule.
    pub values: Vec<String>,
}

/// One `render-batch` request, already read from the line (U192).
#[derive(Clone, Debug, PartialEq)]
pub struct RenderBatchArgs {
    /// The saved scene to read.
    pub scene: PathBuf,
    /// The output folder.
    pub out: PathBuf,
    /// An optional JSON manifest of base values, sweeps or explicit variants.
    pub manifest: Option<PathBuf>,
    /// The repeated `--sweep key=v1,v2` lists.
    pub sweeps: Vec<SweepSpec>,
    /// The image width in pixels for the base variant.
    pub width: u32,
    /// The image height in pixels for the base variant.
    pub height: u32,
    /// The samples taken per pixel for the base variant.
    pub samples: u32,
    /// The exposure stops for the base variant.
    pub exposure: f32,
    /// The studio behind the scene for the base variant, in percent.
    pub studio: f32,
    /// Whether the built-in key and studio environment are in the base variant.
    pub global_light: bool,
    /// Which camera the base variant is drawn from.
    pub camera: CameraChoice,
    /// Which tracing backend renders the batch (Y92); auto is the default.
    pub backend: r#final::Backend,
    /// Whether the base variant is left unfiltered.
    pub no_denoise: bool,
    /// Whether early pixel retirement is off for the base variant (Y39).
    pub no_retire: bool,
    /// How much of the filter's picture is blended in for the base variant, in percent of 100 (Y23).
    pub denoise_strength: f32,
    /// Whether the learned pass refines the filtered picture for the base variant (Y20).
    pub neural_denoise: bool,
    /// The time budget in seconds for the base variant (Y21): zero is no limit.
    pub time_budget: f32,
    /// The most light bounces one path takes for the base variant.
    pub bounces: u32,
    /// The most diffuse bounces one path takes for the base variant.
    pub diffuse_bounces: u32,
    /// The most glossy bounces one path takes for the base variant.
    pub glossy_bounces: u32,
    /// The most transmission bounces one path takes for the base variant.
    pub transmission_bounces: u32,
    /// Ceiling on one sample's linear radiance for the base variant; zero is off.
    pub clamp: f32,
    /// Ceiling on one sample's indirect linear radiance for the base variant; zero is off.
    pub indirect_clamp: f32,
    /// Whether the photon pass runs for the base variant (Y26).
    pub photon_map: bool,
    /// How many photons the pass emits for the base variant.
    pub photon_count: u32,
    /// How many cells the photon grid has along the frame's longest side for the base variant.
    pub photon_resolution: u32,
    /// Whether direct light reuses weighted reservoirs across neighbour pixels for the base variant.
    pub reservoir: bool,
    /// How many fresh light candidates one reservoir vertex draws per sample for the base variant.
    pub reservoir_lights: u32,
    /// The look the finished picture is toned with (Y22).
    pub look: Look,
    /// Show only this node and its descendants for every variant.
    pub only: Option<Id>,
    /// Omit these nodes and their descendants for every variant.
    pub hide: Vec<Id>,
    /// Trace only this rectangle of the full frame for every variant.
    pub crop: Option<CropRect>,
    /// Trace only the rectangle framing this node for every variant.
    pub region: Option<Id>,
}

/// One `viewport` request, already read from the line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewportArgs {
    /// The saved scene to read.
    pub scene: PathBuf,
    /// Where the PNG goes.
    pub out: PathBuf,
    /// The picture size, or the active authored camera's frame when the line names none (U180).
    pub size: Option<CameraSize>,
}

/// The two cameras a headless render can draw from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraChoice {
    /// The scene's active authored camera: the view the viewport shows.
    Scene,
    /// The framing the viewport opens a scene with, fitted to its bounds.
    Fit,
}

impl CameraChoice {
    /// Reads `scene` or `fit`, refusing anything else rather than guessing.
    fn parse(word: &str) -> Result<Self, CliError> {
        match word {
            "scene" => Ok(Self::Scene),
            "fit" => Ok(Self::Fit),
            other => Err(CliError::Usage(format!("`{other}` is not a camera; name `scene` or `fit`"))),
        }
    }
}

/// The two forms the writer produces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// A directory: the manifest, one JSON Lines file per table and a CSV copy of each.
    Bundle,
    /// One JSON file carrying the manifest and every table.
    Single,
}

impl Format {
    /// The flag's value, or a sentence naming the two forms.
    fn parse(word: &str) -> Result<Self, CliError> {
        match word {
            "bundle" => Ok(Self::Bundle),
            "single" => Ok(Self::Single),
            other => Err(CliError::Usage(format!("`{other}` is not a package format; name `bundle` or `single`"))),
        }
    }
}

/// Why a run stopped: every variant prints one sentence the user can act on.
#[derive(Debug)]
pub enum CliError {
    /// The argument list names no command or misses a value.
    Usage(String),
    /// The scene file a headless command read or wrote cannot be parsed.
    Scene(SceneFileError),
    /// The catalogue directory, or the default catalogue a new session starts from, cannot be read.
    Catalog(String),
    /// The package cannot be built or written.
    Export(ExportError),
    /// A mesh export was refused: no geometry, an invalid mesh or an existing file.
    Mesh(String),
    /// The recipe file cannot be read, or one of its lines is not a step.
    Recipe(String),
    /// One recipe line dispatched a command that failed, so nothing was written.
    Dispatch {
        /// The line of the recipe file, counting from one.
        line: usize,
        /// The command id the line named.
        command: String,
        /// Why the command refused.
        error: CommandError,
    },
    /// A query cannot answer what it was asked.
    Query(String),
    /// A final render cannot be made: no device, or a request its own ranges refuse.
    Render(String),
    /// A viewport picture cannot be made: no device, or a size its own bounds refuse (U180).
    Viewport(String),
    /// The tool server cannot start, or stopped with a failure.
    Mcp(String),
    /// A geometry check refused, naming the nodes that could not build (U190).
    Geometry(String),
    /// A command report cannot be serialized (U193).
    Report(String),
    /// A render material library or a material preview cannot be edited, read or traced (U194).
    Material(String),
    /// The interior asset library refused a request (N45).
    Asset(String),
    /// Saved assistant sessions could not be read or exported (J47).
    Assistant(String),
    /// The Furniture Knowledge Base refused a topic or could not be printed (J55).
    Knowledge(String),
}

impl std::fmt::Display for CliError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Usage(message) => formatter.write_str(message),
            Self::Scene(error) => error.fmt(formatter),
            Self::Catalog(message) => formatter.write_str(message),
            Self::Export(error) => error.fmt(formatter),
            Self::Mesh(message) => formatter.write_str(message),
            Self::Recipe(message) => formatter.write_str(message),
            Self::Dispatch { line, command, error } => write!(formatter, "line {line} `{command}`: {error}"),
            Self::Query(message) => formatter.write_str(message),
            Self::Render(message) => formatter.write_str(message),
            Self::Viewport(message) => formatter.write_str(message),
            Self::Mcp(message) => formatter.write_str(message),
            Self::Geometry(message) => formatter.write_str(message),
            Self::Report(message) => formatter.write_str(message),
            Self::Material(message) => formatter.write_str(message),
            Self::Asset(message) => formatter.write_str(message),
            Self::Assistant(message) => formatter.write_str(message),
            Self::Knowledge(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for CliError {}

/// Reads the argument list, without the program name.
///
/// A macOS launch from Finder carries the process serial number as an argument; it asks for the
/// window like an empty list does, because it is the platform talking, not a person.
pub fn parse(args: &[String]) -> Result<Command, CliError> {
    match args.first().map(String::as_str) {
        None => Ok(Command::Window),
        Some("-h" | "--help" | "help") => Ok(Command::Help(USAGE)),
        Some("-V" | "--version" | "version") => Ok(Command::Version),
        Some("export") => export_args(&args[1..]),
        Some("export-mesh") => export_mesh_args(&args[1..]),
        Some("guide") => guide_args(&args[1..]),
        Some("knowledge") => knowledge_args(&args[1..]),
        Some("commands") => commands_args(&args[1..]),
        Some("command") => command_args(&args[1..]),
        Some("run") => run_args(&args[1..]),
        Some("mcp") => mcp_args(&args[1..]),
        Some("assistant") => assistant_args(&args[1..]),
        Some("query") => query_args(&args[1..]),
        Some("scene") => scene_query_args(&args[1..]),
        Some("materials") => materials_args(&args[1..]),
        Some("assets") => assets_args(&args[1..]),
        Some("validate" | "eval") => validate_args(&args[1..]),
        Some("inspect") => inspect_args(&args[1..]),
        Some("render") => render_args(&args[1..]),
        Some("render-batch") => render_batch_args(&args[1..]),
        Some("render-info") => render_info_args(&args[1..]),
        Some("viewport") => viewport_args(&args[1..]),
        Some("catalogue") => catalogue_args(&args[1..]),
        Some(other) if other.starts_with("-psn_") => Ok(Command::Window),
        // One scene path opens the editor on it; the extension is the claim, because a path that
        // does not read yet is the opener's error and not a command-line one.
        Some(other) if is_scene_path(other) => scene_path(args),
        Some(other) => Err(CliError::Usage(format!("`{other}` is not a command; run `z3l --help`"))),
    }
}

/// Whether a word names a scene file.
fn is_scene_path(word: &str) -> bool {
    std::path::Path::new(word).extension().is_some_and(|extension| extension.eq_ignore_ascii_case("z3l"))
}

/// Reads the words after `assets`: list, promote or save (N45).
fn assets_args(args: &[String]) -> Result<Command, CliError> {
    let mut words = args.iter();
    let Some(verb) = words.next() else {
        return Err(CliError::Usage("assets needs an action: list, promote or save".to_owned()));
    };
    match verb.as_str() {
        "-h" | "--help" => Ok(Command::Help(USAGE)),
        "list" => {
            let mut folder = None;
            while let Some(word) = words.next() {
                match word.as_str() {
                    "--folder" => folder = Some(value(&mut words, "--folder")?.to_owned()),
                    other => {
                        return Err(CliError::Usage(format!("`{other}` is not an assets list option")));
                    }
                }
            }
            Ok(Command::Assets(AssetsArgs { action: AssetsAction::List { folder } }))
        }
        "promote" => {
            let asset_text = value(&mut words, "<asset-id>")?;
            let asset = asset_text
                .parse::<model::ItemId>()
                .map_err(|error| CliError::Usage(format!("`{asset_text}` is not an asset id: {error}")))?;
            let mut item = None;
            let mut package = None;
            let mut kind = None;
            let mut name = None;
            let mut slug = None;
            while let Some(word) = words.next() {
                match word.as_str() {
                    "--item" => {
                        let text = value(&mut words, "--item")?;
                        item = Some(
                            text.parse::<model::ItemId>()
                                .map_err(|error| CliError::Usage(format!("`{text}` is not an item id: {error}")))?,
                        );
                    }
                    "--package" => package = Some(value(&mut words, "--package")?.to_owned()),
                    "--kind" => kind = Some(value(&mut words, "--kind")?.to_owned()),
                    "--name" => name = Some(value(&mut words, "--name")?.to_owned()),
                    "--slug" => slug = Some(value(&mut words, "--slug")?.to_owned()),
                    other => {
                        return Err(CliError::Usage(format!("`{other}` is not an assets promote option")));
                    }
                }
            }
            Ok(Command::Assets(AssetsArgs { action: AssetsAction::Promote { asset, item, package, kind, name, slug } }))
        }
        "save" => {
            let scene = PathBuf::from(value(&mut words, "<scene.z3l>")?);
            let mut nodes = Vec::new();
            let mut name = None;
            let mut folder = None;
            while let Some(word) = words.next() {
                match word.as_str() {
                    "--node" => {
                        for part in value(&mut words, "--node")?.split(',').filter(|part| !part.is_empty()) {
                            let id = part
                                .parse::<u64>()
                                .ok()
                                .and_then(model::Id::new)
                                .ok_or_else(|| CliError::Usage(format!("`{part}` is not a node id")))?;
                            nodes.push(id);
                        }
                    }
                    "--name" => name = Some(value(&mut words, "--name")?.to_owned()),
                    "--folder" => folder = Some(value(&mut words, "--folder")?.to_owned()),
                    other => {
                        return Err(CliError::Usage(format!("`{other}` is not an assets save option")));
                    }
                }
            }
            let name = name.ok_or_else(|| CliError::Usage("assets save needs `--name <text>`".to_owned()))?;
            let folder = folder.ok_or_else(|| CliError::Usage("assets save needs `--folder <slug>`".to_owned()))?;
            if nodes.is_empty() {
                return Err(CliError::Usage("assets save needs at least one `--node <id>`".to_owned()));
            }
            Ok(Command::Assets(AssetsArgs { action: AssetsAction::Save { scene, nodes, name, folder } }))
        }
        other => Err(CliError::Usage(format!("`{other}` is not an assets action; name list, promote or save"))),
    }
}

/// Reads the words after `catalogue`: the window over one folder, or a headless verb (O46).
fn catalogue_args(args: &[String]) -> Result<Command, CliError> {
    let Some(first) = args.first().map(String::as_str) else { return Ok(Command::Catalogue(None)) };
    match first {
        "-h" | "--help" => Ok(Command::Help(USAGE)),
        "list" | "read" | "create" | "edit" => Ok(Command::CatalogueRecord(catalogue_record_args(first, &args[1..])?)),
        folder if folder.starts_with('-') => {
            Err(CliError::Usage(format!("`{folder}` is not a catalogue option; run `z3l --help`")))
        }
        folder => {
            if let Some(extra) = args.get(1) {
                return Err(CliError::Usage(format!(
                    "the catalogue application opens one folder, so `{extra}` has no place"
                )));
            }
            Ok(Command::Catalogue(Some(PathBuf::from(folder))))
        }
    }
}

/// Parses one headless `z3l catalogue list|read|create|edit` line (O46).
fn catalogue_record_args(verb: &str, args: &[String]) -> Result<CatalogueArgs, CliError> {
    let mut words = Words::new(args);
    let mut root = None;
    let mut kind = None;
    let mut name = None;
    let mut slug = None;
    let mut text = None;
    let mut archived_flag = false;
    let mut archived = None;
    let mut thickness = None;
    let mut width = None;
    let mut decor = None;
    let mut material = None;
    let mut finish = None;
    let mut clear_finish = false;
    let mut clear_appearance = false;
    let mut folder = None;
    let mut package = None;
    let mut id: Option<model::ItemId> = None;
    if matches!(verb, "read" | "edit") {
        let raw = words.positional("catalogue", "a record id")?;
        id = Some(
            raw.parse::<model::ItemId>()
                .map_err(|error| CliError::Usage(format!("`{raw}` is not a record id: {error}")))?,
        );
    }
    while let Some(word) = words.next() {
        match word {
            "--root" => root = Some(PathBuf::from(words.value("--root")?)),
            "--kind" if verb == "list" || verb == "create" => {
                kind = Some(words.value("--kind")?.to_owned());
            }
            "--name" if verb == "list" || verb == "create" || verb == "edit" => {
                name = Some(words.value("--name")?.to_owned());
            }
            "--slug" if verb == "create" || verb == "edit" => slug = Some(words.value("--slug")?.to_owned()),
            "--text" if verb == "list" => text = Some(words.value("--text")?.to_owned()),
            "--archived" if verb == "list" => archived_flag = true,
            "--archived" if verb == "edit" => {
                archived = Some(parse_bool(words.value("--archived")?, "--archived")?);
            }
            "--thickness" if verb == "create" || verb == "edit" => {
                thickness = Some(parse_millimetres(words.value("--thickness")?, "--thickness")?);
            }
            "--width" if verb == "create" || verb == "edit" => {
                width = Some(parse_millimetres(words.value("--width")?, "--width")?);
            }
            "--decor" if verb == "create" || verb == "edit" => decor = Some(words.value("--decor")?.to_owned()),
            "--material" | "--render-material" if verb == "create" || verb == "edit" => {
                let flag = word;
                material = Some(parse_render_material(words.value(flag)?, flag)?);
            }
            "--finish" | "--render-finish" if verb == "create" || verb == "edit" => {
                let flag = word;
                finish = Some(parse_render_material(words.value(flag)?, flag)?);
            }
            "--clear-finish" if verb == "edit" => clear_finish = true,
            "--clear-appearance" if verb == "edit" => clear_appearance = true,
            "--folder" if verb == "create" || verb == "edit" => folder = Some(words.value("--folder")?.to_owned()),
            "--package" if verb == "create" => package = Some(words.value("--package")?.to_owned()),
            other => {
                return Err(CliError::Usage(format!("`{other}` is not a `catalogue {verb}` option; run `z3l --help`")));
            }
        }
    }
    let action = match verb {
        "list" => CatalogueAction::List { kind, name: name.or(text), archived: archived_flag },
        "read" => CatalogueAction::Read {
            id: id.ok_or_else(|| CliError::Usage("`catalogue read` needs a record id".to_owned()))?,
        },
        "create" => {
            let kind = kind.ok_or_else(|| CliError::Usage("`catalogue create` needs `--kind <slug>`".to_owned()))?;
            let name = name.ok_or_else(|| CliError::Usage("`catalogue create` needs `--name <text>`".to_owned()))?;
            CatalogueAction::Create { package, kind, name, slug, thickness, width, decor, material, finish, folder }
        }
        "edit" => {
            if clear_appearance && (material.is_some() || finish.is_some() || clear_finish) {
                return Err(CliError::Usage(
                    "`--clear-appearance` cannot be combined with a render material or `--clear-finish`".to_owned(),
                ));
            }
            if clear_finish && finish.is_some() {
                return Err(CliError::Usage("`--clear-finish` and `--finish` name two finishes".to_owned()));
            }
            CatalogueAction::Edit {
                id: id.ok_or_else(|| CliError::Usage("`catalogue edit` needs a record id".to_owned()))?,
                name,
                slug,
                thickness,
                width,
                decor,
                material,
                finish,
                clear_finish,
                clear_appearance,
                folder,
                archived,
            }
        }
        other => return Err(CliError::Usage(format!("`catalogue {other}` is not a catalogue verb"))),
    };
    Ok(CatalogueArgs { root, action })
}

/// Reads one non-zero render material id a catalogue flag names.
fn parse_render_material(text: &str, flag: &str) -> Result<model::MaterialRef, CliError> {
    let id = text
        .parse::<u32>()
        .map_err(|_| CliError::Usage(format!("`{flag}` takes a whole material id, and `{text}` is not one")))?;
    model::MaterialRef::new(id).ok_or_else(|| CliError::Usage(format!("`{flag}` takes a non-zero material id")))
}

/// Reads the whole line of a window run: exactly one scene path and nothing else.
fn scene_path(args: &[String]) -> Result<Command, CliError> {
    let mut words = args.iter();
    let Some(scene) = words.next().map(PathBuf::from) else {
        return Err(CliError::Usage("the window opens one scene".to_owned()));
    };
    if let Some(extra) = words.next() {
        return Err(CliError::Usage(format!("the window opens one scene, so `{extra}` has no place")));
    }
    Ok(Command::Scene(scene))
}

/// Reads the words after `export`.
fn export_args(args: &[String]) -> Result<Command, CliError> {
    let mut scene: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut format = Format::Bundle;
    let mut timestamp = true;
    let mut price_max_age_days = None;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            "--out" => out = Some(PathBuf::from(value(&mut words, "--out")?)),
            "--format" => format = Format::parse(value(&mut words, "--format")?)?,
            "--no-timestamp" => timestamp = false,
            "--price-max-age" => price_max_age_days = Some(days(value(&mut words, "--price-max-age")?)?),
            other if other.starts_with('-') => {
                return Err(CliError::Usage(format!("`{other}` is not an export option; run `z3l export --help`")));
            }
            other if scene.is_some() => {
                return Err(CliError::Usage(format!("export reads one scene, so `{other}` has no place")));
            }
            other => scene = Some(PathBuf::from(other)),
        }
    }
    let scene = scene
        .ok_or_else(|| CliError::Usage("export needs a scene: `z3l export <scene.z3l> --out <path>`".to_owned()))?;
    let out = out.ok_or_else(|| CliError::Usage("export needs `--out <path>` to know where to write".to_owned()))?;
    Ok(Command::Export(ExportArgs { scene, out, format, timestamp, price_max_age_days }))
}

/// Reads the words after `export-mesh`.
fn export_mesh_args(args: &[String]) -> Result<Command, CliError> {
    let mut scene: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut format: Option<export::MeshFormat> = None;
    let mut selection: Vec<Id> = Vec::new();
    let mut selection_given = false;
    let mut overwrite = false;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            "--out" => out = Some(PathBuf::from(value(&mut words, "--out")?)),
            "--format" => format = Some(mesh_format(value(&mut words, "--format")?)?),
            "--selection" | "--selected" => {
                selection_given = true;
                let text = value(&mut words, word)?;
                selection.extend(mesh_selection(text)?);
            }
            "--force" | "--overwrite" => overwrite = true,
            other if other.starts_with('-') => {
                return Err(CliError::Usage(format!(
                    "`{other}` is not an export-mesh option; run `z3l export-mesh --help`"
                )));
            }
            other if scene.is_some() => {
                return Err(CliError::Usage(format!("export-mesh reads one scene, so `{other}` has no place")));
            }
            other => scene = Some(PathBuf::from(other)),
        }
    }
    let scene = scene.ok_or_else(|| {
        CliError::Usage("export-mesh needs a scene: `z3l export-mesh <scene.z3l> --out <path>`".to_owned())
    })?;
    let out =
        out.ok_or_else(|| CliError::Usage("export-mesh needs `--out <path>` to know where to write".to_owned()))?;
    let format = match (format, export::MeshFormat::from_path(&out)) {
        (Some(chosen), Some(suffix)) if chosen != suffix => {
            return Err(CliError::Usage(format!(
                "`--format {}` disagrees with the `{}` suffix of {}; name one format",
                mesh_format_word(chosen),
                export::MeshFormat::extension(suffix),
                out.display()
            )));
        }
        (Some(chosen), _) => chosen,
        (None, Some(suffix)) => suffix,
        (None, None) => {
            return Err(CliError::Usage(format!(
                "{} has no mesh format suffix; use .glb or .stl or pass `--format glb|stl`",
                out.display()
            )));
        }
    };
    Ok(Command::ExportMesh(ExportMeshArgs {
        scene,
        out,
        format,
        selection: selection_given.then_some(selection),
        overwrite,
    }))
}

/// One mesh format a flag names.
fn mesh_format(word: &str) -> Result<export::MeshFormat, CliError> {
    if word.eq_ignore_ascii_case("glb") {
        Ok(export::MeshFormat::Glb)
    } else if word.eq_ignore_ascii_case("stl") {
        Ok(export::MeshFormat::Stl)
    } else {
        Err(CliError::Usage(format!("`{word}` is not a mesh format; name `glb` or `stl`")))
    }
}

/// The spelling a refusal prints for a chosen format.
const fn mesh_format_word(format: export::MeshFormat) -> &'static str {
    match format {
        export::MeshFormat::Glb => "glb",
        export::MeshFormat::Stl => "stl",
    }
}

/// Reads one comma-separated list of node ids for `export-mesh --selection`.
fn mesh_selection(text: &str) -> Result<Vec<Id>, CliError> {
    let mut ids = Vec::new();
    for word in text.split(',') {
        let word = word.trim();
        if word.is_empty() {
            return Err(CliError::Usage(format!("`{text}` names an empty node id")));
        }
        let value = word.parse::<u64>().map_err(|_| CliError::Usage(format!("`{word}` is not a node id")))?;
        let id =
            Id::new(value).ok_or_else(|| CliError::Usage(format!("node ids start at one, and `{word}` is not one")))?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.is_empty() {
        return Err(CliError::Usage("`--selection` names no node id".to_owned()));
    }
    Ok(ids)
}

/// Reads one look flag into `look`, refusing a value outside its bound by name (Y22).
fn look_flag(look: &mut Look, flag: &str, value: &str) -> Result<(), CliError> {
    let number = |what: &str| -> Result<f32, CliError> {
        value.parse::<f32>().map_err(|_| CliError::Usage(format!("`{value}` is not {what} for `{flag}`")))
    };
    let refuse = |error: r#final::FinalError| CliError::Usage(error.to_string());
    *look = match flag {
        "--look-curve" => {
            let curve = Curve::parse(value)
                .ok_or_else(|| CliError::Usage(format!("`{value}` is not a curve; name `filmic` or `agx`")))?;
            look.with_curve(curve)
        }
        "--temperature" => look.with_temperature(number("a temperature in kelvin")?).map_err(refuse)?,
        "--tint" => look.with_tint(number("a tint in percent")?).map_err(refuse)?,
        "--glare" => look.with_bloom(number("a glare strength in percent")?).map_err(refuse)?,
        "--glare-threshold" => look.with_bloom_threshold(number("a glare threshold")?).map_err(refuse)?,
        "--glare-radius" => look.with_bloom_radius(number("a glare radius in pixels")?).map_err(refuse)?,
        "--contrast" => look.with_contrast(number("a contrast in percent")?).map_err(refuse)?,
        "--saturation" => look.with_saturation(number("a saturation in percent")?).map_err(refuse)?,
        "--vignette" => look.with_vignette(number("a vignette in percent")?).map_err(refuse)?,
        "--aberration" => look.with_aberration(number("an aberration in percent")?).map_err(refuse)?,
        other => return Err(CliError::Usage(format!("`{other}` is not a look flag"))),
    };
    Ok(())
}

/// The look flags both `render` and `render-batch` accept.
const LOOK_FLAGS: [&str; 10] = [
    "--look-curve",
    "--temperature",
    "--tint",
    "--glare",
    "--glare-threshold",
    "--glare-radius",
    "--contrast",
    "--saturation",
    "--vignette",
    "--aberration",
];

/// Reads the words after `render`: a scene, `--out`, and the numbers a render takes.
fn render_args(args: &[String]) -> Result<Command, CliError> {
    let mut scene: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let (mut width, mut height) = render::DEFAULT_SIZE;
    let mut samples = render::DEFAULT_SAMPLES;
    let mut exposure = 1.0f32;
    let mut studio = 30.0f32;
    let mut global_light = false;
    let mut camera = CameraChoice::Scene;
    let mut backend = r#final::Backend::Auto;
    let mut no_denoise = false;
    let mut no_retire = false;
    let mut denoise_strength = 100.0f32;
    let mut denoise_levels = r#final::denoise::LEVELS;
    let mut aovs: Vec<r#final::Aov> = Vec::new();
    let mut neural_denoise = false;
    let mut time_budget = 0.0f32;
    let mut bounces = r#final::DEFAULT_BOUNCES;
    let mut diffuse_bounces = r#final::DEFAULT_DIFFUSE_BOUNCES;
    let mut glossy_bounces = r#final::DEFAULT_GLOSSY_BOUNCES;
    let mut transmission_bounces = r#final::DEFAULT_TRANSMISSION_BOUNCES;
    let mut clamp = 0.0f32;
    let mut indirect_clamp = r#final::DEFAULT_INDIRECT_CLAMP;
    let mut photon_map = false;
    let mut photon_count = r#final::DEFAULT_PHOTON_COUNT;
    let mut photon_resolution = r#final::DEFAULT_PHOTON_RESOLUTION;
    let mut reservoir = false;
    let mut reservoir_lights = r#final::DEFAULT_RESERVOIR_LIGHTS;
    let mut spectral = false;
    let mut format = r#final::Format::Png8;
    let mut look = Look::new();
    let mut only = None;
    let mut hide = Vec::new();
    let mut crop = None;
    let mut region = None;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            flag if LOOK_FLAGS.contains(&flag) => {
                let value = value(&mut words, flag)?;
                look_flag(&mut look, flag, value)?;
            }
            "--out" => out = Some(PathBuf::from(value(&mut words, "--out")?)),
            "--size" => (width, height) = render::parse_size(value(&mut words, "--size")?)?,
            "--samples" => samples = count(value(&mut words, "--samples")?, "--samples")?,
            "--exposure" => exposure = stops(value(&mut words, "--exposure")?)?,
            "--studio" => studio = percent(value(&mut words, "--studio")?)?,
            "--global-light" => global_light = true,
            "--camera" => camera = CameraChoice::parse(value(&mut words, "--camera")?)?,
            "--backend" => {
                let text = value(&mut words, "--backend")?;
                backend = r#final::Backend::parse(text).ok_or_else(|| {
                    CliError::Usage(format!(
                        "`{text}` is not a render backend; name `auto`, `cpu`, `gpu-software` or `gpu-rt`"
                    ))
                })?;
            }
            "--no-denoise" => no_denoise = true,
            "--no-retire" => no_retire = true,
            "--neural-denoise" => neural_denoise = true,
            "--time-budget" => time_budget = parse_time_budget(value(&mut words, "--time-budget")?)?,
            "--bounces" => bounces = render::parse_bounces(value(&mut words, "--bounces")?)?,
            "--diffuse-bounces" => diffuse_bounces = render::parse_bounces(value(&mut words, "--diffuse-bounces")?)?,
            "--glossy-bounces" => glossy_bounces = render::parse_bounces(value(&mut words, "--glossy-bounces")?)?,
            "--transmission-bounces" => {
                transmission_bounces = render::parse_bounces(value(&mut words, "--transmission-bounces")?)?;
            }
            "--clamp" => clamp = render::parse_sample_clamp(value(&mut words, "--clamp")?)?,
            "--indirect-clamp" => {
                indirect_clamp = render::parse_indirect_clamp(value(&mut words, "--indirect-clamp")?)?
            }
            "--photon-map" => photon_map = true,
            "--photon-count" => photon_count = parse_photon_count(value(&mut words, "--photon-count")?)?,
            "--photon-resolution" => {
                photon_resolution = parse_photon_resolution(value(&mut words, "--photon-resolution")?)?;
            }
            "--reservoir" => reservoir = true,
            "--reservoir-lights" => {
                reservoir_lights = parse_reservoir_lights(value(&mut words, "--reservoir-lights")?)?;
            }
            "--spectral" => spectral = true,
            "--format" => {
                format = r#final::Format::parse(value(&mut words, "--format")?)
                    .map_err(|error| CliError::Usage(error.to_string()))?;
            }
            "--denoise-strength" => {
                denoise_strength = denoise_percent(value(&mut words, "--denoise-strength")?)?;
            }
            "--denoise-levels" => {
                denoise_levels = render::parse_denoise_levels(value(&mut words, "--denoise-levels")?)?;
            }
            "--aov" => {
                let names = value(&mut words, "--aov")?;
                let parsed = r#final::Aov::parse_list(names).map_err(|error| CliError::Usage(error.to_string()))?;
                for aov in parsed {
                    if !aovs.contains(&aov) {
                        aovs.push(aov);
                    }
                }
            }
            "--only" => only = Some(node_id(value(&mut words, "--only")?)?),
            "--hide" => hide.push(node_id(value(&mut words, "--hide")?)?),
            "--crop" => crop = Some(render::parse_crop(value(&mut words, "--crop")?)?),
            "--region" => region = Some(node_id(value(&mut words, "--region")?)?),
            other if other.starts_with('-') => {
                return Err(CliError::Usage(format!("`{other}` is not a render option; run `z3l render --help`")));
            }
            other if scene.is_some() => {
                return Err(CliError::Usage(format!("render reads one scene, so `{other}` has no place")));
            }
            other => scene = Some(PathBuf::from(other)),
        }
    }
    let scene = scene
        .ok_or_else(|| CliError::Usage("render needs a scene: `z3l render <scene.z3l> --out <path>`".to_owned()))?;
    let out = out.ok_or_else(|| CliError::Usage("render needs `--out <path>` to know where to write".to_owned()))?;
    if crop.is_some() && region.is_some() {
        return Err(CliError::Usage("`--crop` and `--region` both name the frame; name one".to_owned()));
    }
    Ok(Command::Render(RenderArgs {
        scene,
        out,
        width,
        height,
        samples,
        exposure,
        studio,
        global_light,
        camera,
        backend,
        no_denoise,
        no_retire,
        denoise_strength,
        denoise_levels,
        aovs,
        neural_denoise,
        time_budget,
        bounces,
        diffuse_bounces,
        glossy_bounces,
        transmission_bounces,
        clamp,
        indirect_clamp,
        photon_map,
        photon_count,
        photon_resolution,
        reservoir,
        reservoir_lights,
        spectral,
        format,
        look,
        only,
        hide,
        crop,
        region,
    }))
}

/// Reads the words after `render-info`: one picture path and nothing else (Y47).
fn render_info_args(args: &[String]) -> Result<Command, CliError> {
    let mut picture: Option<PathBuf> = None;
    for word in args {
        match word.as_str() {
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            other if other.starts_with('-') => {
                return Err(CliError::Usage(format!(
                    "`{other}` is not a render-info option; run `z3l render-info <picture>`"
                )));
            }
            other if picture.is_some() => {
                return Err(CliError::Usage(format!("render-info reads one picture, so `{other}` has no place")));
            }
            other => picture = Some(PathBuf::from(other)),
        }
    }
    let picture = picture
        .ok_or_else(|| CliError::Usage("render-info needs a picture: `z3l render-info <picture>`".to_owned()))?;
    Ok(Command::RenderInfo(picture))
}

/// Reads the words after `render-batch`: a scene, an output folder, sweeps and the same base flags
/// a single render takes (U192).
fn render_batch_args(args: &[String]) -> Result<Command, CliError> {
    let mut scene: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut manifest = None;
    let mut sweeps: Vec<SweepSpec> = Vec::new();
    let (mut width, mut height) = render::DEFAULT_SIZE;
    let mut samples = render::DEFAULT_SAMPLES;
    let mut exposure = 1.0f32;
    let mut studio = 30.0f32;
    let mut global_light = false;
    let mut camera = CameraChoice::Scene;
    let mut backend = r#final::Backend::Auto;
    let mut no_denoise = false;
    let mut no_retire = false;
    let mut denoise_strength = 100.0f32;
    let mut neural_denoise = false;
    let mut time_budget = 0.0f32;
    let mut bounces = r#final::DEFAULT_BOUNCES;
    let mut diffuse_bounces = r#final::DEFAULT_DIFFUSE_BOUNCES;
    let mut glossy_bounces = r#final::DEFAULT_GLOSSY_BOUNCES;
    let mut transmission_bounces = r#final::DEFAULT_TRANSMISSION_BOUNCES;
    let mut clamp = 0.0f32;
    let mut indirect_clamp = r#final::DEFAULT_INDIRECT_CLAMP;
    let mut photon_map = false;
    let mut photon_count = r#final::DEFAULT_PHOTON_COUNT;
    let mut photon_resolution = r#final::DEFAULT_PHOTON_RESOLUTION;
    let mut reservoir = false;
    let mut reservoir_lights = r#final::DEFAULT_RESERVOIR_LIGHTS;
    let mut look = Look::new();
    let mut only = None;
    let mut hide = Vec::new();
    let mut crop = None;
    let mut region = None;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            flag if LOOK_FLAGS.contains(&flag) => {
                let value = value(&mut words, flag)?;
                look_flag(&mut look, flag, value)?;
            }
            "--out" => out = Some(PathBuf::from(value(&mut words, "--out")?)),
            "--manifest" => manifest = Some(PathBuf::from(value(&mut words, "--manifest")?)),
            "--sweep" => {
                let spec = sweep_spec(value(&mut words, "--sweep")?)?;
                if sweeps.iter().any(|known| known.key == spec.key) {
                    return Err(CliError::Usage(format!("`--sweep {}` is named twice; name it once", spec.key)));
                }
                sweeps.push(spec);
            }
            "--size" => (width, height) = render::parse_size(value(&mut words, "--size")?)?,
            "--samples" => samples = count(value(&mut words, "--samples")?, "--samples")?,
            "--exposure" => exposure = stops(value(&mut words, "--exposure")?)?,
            "--studio" => studio = percent(value(&mut words, "--studio")?)?,
            "--global-light" => global_light = true,
            "--camera" => camera = CameraChoice::parse(value(&mut words, "--camera")?)?,
            "--backend" => {
                let text = value(&mut words, "--backend")?;
                backend = r#final::Backend::parse(text).ok_or_else(|| {
                    CliError::Usage(format!(
                        "`{text}` is not a render backend; name `auto`, `cpu`, `gpu-software` or `gpu-rt`"
                    ))
                })?;
            }
            "--no-denoise" => no_denoise = true,
            "--no-retire" => no_retire = true,
            "--neural-denoise" => neural_denoise = true,
            "--time-budget" => time_budget = parse_time_budget(value(&mut words, "--time-budget")?)?,
            "--bounces" => bounces = render::parse_bounces(value(&mut words, "--bounces")?)?,
            "--diffuse-bounces" => diffuse_bounces = render::parse_bounces(value(&mut words, "--diffuse-bounces")?)?,
            "--glossy-bounces" => glossy_bounces = render::parse_bounces(value(&mut words, "--glossy-bounces")?)?,
            "--transmission-bounces" => {
                transmission_bounces = render::parse_bounces(value(&mut words, "--transmission-bounces")?)?;
            }
            "--clamp" => clamp = render::parse_sample_clamp(value(&mut words, "--clamp")?)?,
            "--indirect-clamp" => {
                indirect_clamp = render::parse_indirect_clamp(value(&mut words, "--indirect-clamp")?)?
            }
            "--photon-map" => photon_map = true,
            "--photon-count" => photon_count = parse_photon_count(value(&mut words, "--photon-count")?)?,
            "--photon-resolution" => {
                photon_resolution = parse_photon_resolution(value(&mut words, "--photon-resolution")?)?;
            }
            "--reservoir" => reservoir = true,
            "--reservoir-lights" => {
                reservoir_lights = parse_reservoir_lights(value(&mut words, "--reservoir-lights")?)?;
            }
            "--denoise-strength" => {
                denoise_strength = denoise_percent(value(&mut words, "--denoise-strength")?)?;
            }
            "--only" => only = Some(node_id(value(&mut words, "--only")?)?),
            "--hide" => hide.push(node_id(value(&mut words, "--hide")?)?),
            "--crop" => crop = Some(render::parse_crop(value(&mut words, "--crop")?)?),
            "--region" => region = Some(node_id(value(&mut words, "--region")?)?),
            other if other.starts_with('-') => {
                return Err(CliError::Usage(format!(
                    "`{other}` is not a render-batch option; run `z3l render-batch --help`"
                )));
            }
            other if scene.is_some() => {
                return Err(CliError::Usage(format!("render-batch reads one scene, so `{other}` has no place")));
            }
            other => scene = Some(PathBuf::from(other)),
        }
    }
    let scene = scene.ok_or_else(|| {
        CliError::Usage("render-batch needs a scene: `z3l render-batch <scene.z3l> --out <dir>`".to_owned())
    })?;
    let out = out.ok_or_else(|| CliError::Usage("render-batch needs `--out <dir>`".to_owned()))?;
    if crop.is_some() && region.is_some() {
        return Err(CliError::Usage("`--crop` and `--region` both name the frame; name one".to_owned()));
    }
    if manifest.is_none() && sweeps.is_empty() {
        return Err(CliError::Usage(
            "render-batch needs at least one `--sweep key=v1,v2` or a `--manifest` that names variants".to_owned(),
        ));
    }
    Ok(Command::RenderBatch(RenderBatchArgs {
        scene,
        out,
        manifest,
        sweeps,
        width,
        height,
        samples,
        exposure,
        studio,
        global_light,
        camera,
        backend,
        no_denoise,
        no_retire,
        denoise_strength,
        neural_denoise,
        time_budget,
        bounces,
        diffuse_bounces,
        glossy_bounces,
        transmission_bounces,
        clamp,
        indirect_clamp,
        photon_map,
        photon_count,
        photon_resolution,
        reservoir,
        reservoir_lights,
        look,
        only,
        hide,
        crop,
        region,
    }))
}

/// Reads one `--sweep key=v1,v2` argument, checking the key and every value by name.
fn sweep_spec(text: &str) -> Result<SweepSpec, CliError> {
    let Some((key, values)) = text.split_once('=') else {
        return Err(CliError::Usage(format!("`{text}` is not a sweep; write `key=v1,v2`")));
    };
    let key = key.trim();
    if !render::SWEEP_KEYS.contains(&key) {
        return Err(CliError::Usage(format!("sweep key `{key}` is not one of {}", render::SWEEP_KEYS.join(", "))));
    }
    let values: Vec<String> = values.split(',').map(|value| value.trim().to_owned()).collect();
    if values.is_empty() || values.iter().any(String::is_empty) {
        return Err(CliError::Usage(format!("`{text}` names no value; write `{key}=v1,v2`")));
    }
    for value in &values {
        render::check_sweep_value(key, value)?;
    }
    Ok(SweepSpec { key: key.to_owned(), values })
}

/// Reads the words after `viewport`: one scene, `--out` and an optional picture size.
fn viewport_args(args: &[String]) -> Result<Command, CliError> {
    let mut scene: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut size: Option<CameraSize> = None;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            "--out" => out = Some(PathBuf::from(value(&mut words, "--out")?)),
            "--size" => {
                let text = value(&mut words, "--size")?;
                let (width, height) = render::parse_size(text)?;
                size = Some(CameraSize::new(width, height).map_err(|_| {
                    CliError::Usage(format!(
                        "`{text}` is not a picture size: a side is 16 to 8192 pixels and the frame at most 16 megapixels"
                    ))
                })?);
            }
            other if other.starts_with('-') => {
                return Err(CliError::Usage(format!("`{other}` is not a viewport option; run `z3l viewport --help`")));
            }
            other if scene.is_some() => {
                return Err(CliError::Usage(format!("viewport reads one scene, so `{other}` has no place")));
            }
            other => scene = Some(PathBuf::from(other)),
        }
    }
    let scene = scene
        .ok_or_else(|| CliError::Usage("viewport needs a scene: `z3l viewport <scene.z3l> --out <path>`".to_owned()))?;
    let out = out.ok_or_else(|| CliError::Usage("viewport needs `--out <path>` to know where to write".to_owned()))?;
    Ok(Command::Viewport(ViewportArgs { scene, out, size }))
}

/// A whole number a flag carries, refusing one that is not a number.
fn count(text: &str, flag: &str) -> Result<u32, CliError> {
    text.parse::<u32>().map_err(|_| CliError::Usage(format!("`{text}` is not a number of `{flag}` units")))
}

/// An exposure a flag carries, refusing one that is not a number.
fn stops(text: &str) -> Result<f32, CliError> {
    text.parse::<f32>().map_err(|_| CliError::Usage(format!("`{text}` is not an exposure in stops")))
}

/// A studio the flag carries, as a percentage of a white room.
fn percent(text: &str) -> Result<f32, CliError> {
    let value: f32 =
        text.parse().map_err(|_| CliError::Usage(format!("`{text}` is not a studio in percent of a white room")))?;
    if !value.is_finite() || !(0.0..=100.0).contains(&value) {
        return Err(CliError::Usage(format!("`{text}` is not a studio between 0 and 100 percent")));
    }
    Ok(value)
}

/// A denoise strength the flag carries, in percent of the filter's picture, 0 to 100.
fn denoise_percent(text: &str) -> Result<f32, CliError> {
    let value: f32 =
        text.parse().map_err(|_| CliError::Usage(format!("`{text}` is not a denoise strength in percent")))?;
    if !value.is_finite() || !(0.0..=100.0).contains(&value) {
        return Err(CliError::Usage(format!("`{text}` is not a denoise strength between 0 and 100 percent")));
    }
    Ok(value)
}

/// A render time budget the flag carries, in seconds from zero to the tracer's cap.
pub(crate) fn parse_time_budget(text: &str) -> Result<f32, CliError> {
    let value: f32 = text.parse().map_err(|_| CliError::Usage(format!("`{text}` is not a time budget in seconds")))?;
    if !value.is_finite() || !(0.0..=r#final::MAX_TIME_BUDGET_SECONDS).contains(&value) {
        return Err(CliError::Usage(format!(
            "`{text}` is not a time budget between 0 and {} seconds",
            r#final::MAX_TIME_BUDGET_SECONDS
        )));
    }
    Ok(value)
}

/// A photon count the flag carries, in the tracer's own range (Y26).
pub(crate) fn parse_photon_count(text: &str) -> Result<u32, CliError> {
    let value: u32 = text.parse().map_err(|_| CliError::Usage(format!("`{text}` is not a whole number of photons")))?;
    if !(r#final::MIN_PHOTON_COUNT..=r#final::MAX_PHOTON_COUNT).contains(&value) {
        return Err(CliError::Usage(format!(
            "`{text}` is not between {} and {} photons",
            r#final::MIN_PHOTON_COUNT,
            r#final::MAX_PHOTON_COUNT
        )));
    }
    Ok(value)
}

/// A photon grid resolution the flag carries, in cells along the frame's longest side.
pub(crate) fn parse_photon_resolution(text: &str) -> Result<u32, CliError> {
    let value: u32 =
        text.parse().map_err(|_| CliError::Usage(format!("`{text}` is not a whole number of photon grid cells")))?;
    if !(r#final::MIN_PHOTON_RESOLUTION..=r#final::MAX_PHOTON_RESOLUTION).contains(&value) {
        return Err(CliError::Usage(format!(
            "`{text}` is not between {} and {} photon grid cells",
            r#final::MIN_PHOTON_RESOLUTION,
            r#final::MAX_PHOTON_RESOLUTION
        )));
    }
    Ok(value)
}

/// A reservoir's fresh-candidate count the flag carries, refused outside its bounds.
pub(crate) fn parse_reservoir_lights(text: &str) -> Result<u32, CliError> {
    let value: u32 =
        text.parse().map_err(|_| CliError::Usage(format!("`{text}` is not a whole number of light samples")))?;
    if !(r#final::MIN_RESERVOIR_LIGHTS..=r#final::MAX_RESERVOIR_LIGHTS).contains(&value) {
        return Err(CliError::Usage(format!(
            "`{text}` is not between {} and {} light samples per reservoir vertex",
            r#final::MIN_RESERVOIR_LIGHTS,
            r#final::MAX_RESERVOIR_LIGHTS
        )));
    }
    Ok(value)
}

/// A count of days a flag carries, refusing one that is not a number.
fn days(text: &str) -> Result<u32, CliError> {
    text.parse::<u32>().map_err(|_| CliError::Usage(format!("`{text}` is not a number of days")))
}

/// The value that follows a flag.
fn value<'a>(words: &mut std::slice::Iter<'a, String>, flag: &str) -> Result<&'a str, CliError> {
    words.next().map(String::as_str).ok_or_else(|| CliError::Usage(format!("`{flag}` needs a value")))
}

/// One argument list the new material subcommands advance through.
struct Words<'a> {
    items: &'a [String],
    at: usize,
}

impl<'a> Words<'a> {
    fn new(items: &'a [String]) -> Self {
        Self { items, at: 0 }
    }

    fn peek(&self) -> Option<&'a str> {
        self.items.get(self.at).map(String::as_str)
    }

    fn next(&mut self) -> Option<&'a str> {
        let word = self.peek()?;
        self.at = self.at.saturating_add(1);
        Some(word)
    }

    fn value(&mut self, flag: &str) -> Result<&'a str, CliError> {
        self.next().ok_or_else(|| CliError::Usage(format!("`{flag}` needs a value")))
    }

    fn positional(&mut self, command: &str, what: &str) -> Result<&'a str, CliError> {
        match self.next() {
            Some(word) if !word.starts_with('-') => Ok(word),
            _ => Err(CliError::Usage(format!("`{command}` needs {what}"))),
        }
    }
}

fn parse_material_id(text: &str, command: &str) -> Result<u32, CliError> {
    text.parse::<u32>()
        .map_err(|_| CliError::Usage(format!("`{command}` takes a whole material id, and `{text}` is not one")))
}

fn parse_millimetres(text: &str, flag: &str) -> Result<units::Length, CliError> {
    let value = text
        .parse::<f64>()
        .map_err(|_| CliError::Usage(format!("`{flag}` takes a number of millimetres, and `{text}` is not one")))?;
    if !value.is_finite() || value.abs() > 1_000_000_000.0 {
        return Err(CliError::Usage(format!("`{flag}` takes a finite millimetre length")));
    }
    Ok(units::Length::from_micrometres((value * 1_000.0).round() as i64))
}

fn parse_degrees(text: &str, flag: &str) -> Result<units::Degrees, CliError> {
    let value = text
        .parse::<f64>()
        .map_err(|_| CliError::Usage(format!("`{flag}` takes a number of degrees, and `{text}` is not one")))?;
    if !value.is_finite() || value.abs() > 1_000_000.0 {
        return Err(CliError::Usage(format!("`{flag}` takes a finite degree angle")));
    }
    Ok(units::Degrees::from_millidegrees((value * 1_000.0).round() as i64))
}

fn parse_fibre(text: &str) -> Result<materials::FibreAxis, CliError> {
    if text.eq_ignore_ascii_case("width") {
        Ok(materials::FibreAxis::Width)
    } else if text.eq_ignore_ascii_case("height") {
        Ok(materials::FibreAxis::Height)
    } else {
        Err(CliError::Usage(format!("`{text}` is not a fibre axis; name `width` or `height`")))
    }
}

fn parse_bool(text: &str, flag: &str) -> Result<bool, CliError> {
    match text.to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Ok(true),
        "false" | "no" | "off" | "0" => Ok(false),
        _ => Err(CliError::Usage(format!("`{flag}` takes true or false, and `{text}` is not one"))),
    }
}

fn parse_preset(text: &str) -> Result<materials::EmbossPreset, CliError> {
    materials::EmbossPreset::from_code(text).ok_or_else(|| {
        CliError::Usage(format!(
            "`{text}` is not an emboss preset code; the built-in codes are pg, hg, pm, sm, st2, st15, st9, st10, st12, st22, st28, st29, st38, st37, st33 and st36"
        ))
    })
}

fn parse_emboss_settings(text: &str) -> Result<materials::EmbossSettings, CliError> {
    let trimmed = text.trim();
    let body = if trimmed.starts_with('{') {
        trimmed.to_owned()
    } else {
        std::fs::read_to_string(trimmed)
            .map_err(|error| CliError::Usage(format!("`--emboss-custom` cannot read `{trimmed}`: {error}")))?
    };
    serde_json::from_str(&body)
        .map_err(|error| CliError::Usage(format!("`--emboss-custom` is not an emboss settings JSON row: {error}")))
}

fn parse_pattern(text: &str) -> Result<materials::RoughnessPattern, CliError> {
    match text.to_ascii_lowercase().as_str() {
        "fine" => Ok(materials::RoughnessPattern::Fine),
        "brushed" => Ok(materials::RoughnessPattern::Brushed),
        "grain" => Ok(materials::RoughnessPattern::Grain),
        "pores" => Ok(materials::RoughnessPattern::Pores),
        "cloud" => Ok(materials::RoughnessPattern::Cloud),
        _ => Err(CliError::Usage(format!(
            "`{text}` is not a roughness noise pattern; name fine, brushed, grain, pores or cloud"
        ))),
    }
}

/// Parses one channel flag of a material edit; `Ok(false)` means the word is not an edit flag.
fn edit_flag(word: &str, words: &mut Words<'_>, edit: &mut materials::MaterialEdit) -> Result<bool, CliError> {
    match word {
        "--name" => edit.name = Some(words.value("--name")?.to_owned()),
        "--group" => edit.group = Some(words.value("--group")?.to_owned()),
        "--colour" => edit.colour = Some(set_colour(words, "--colour")?),
        "--roughness" => edit.roughness = Some(set_number(words, "--roughness")?),
        "--metallic" => edit.metallic = Some(set_number(words, "--metallic")?),
        "--ior" => edit.ior = Some(set_number(words, "--ior")?),
        "--transmission" => edit.transmission = Some(set_number(words, "--transmission")?),
        "--absorption" => edit.absorption = Some(set_colour(words, "--absorption")?),
        "--specular" => edit.specular = Some(set_number(words, "--specular")?),
        "--emission" => edit.emission = Some(set_colour(words, "--emission")?),
        "--emission-strength" => edit.emission_strength = Some(set_number(words, "--emission-strength")?),
        "--sheen" => edit.sheen = Some(set_number(words, "--sheen")?),
        "--sheen-roughness" => edit.sheen_roughness = Some(set_number(words, "--sheen-roughness")?),
        "--sheen-tint" => edit.sheen_tint = Some(set_colour(words, "--sheen-tint")?),
        "--bump" => edit.bump = Some(set_number(words, "--bump")?),
        "--subsurface" => edit.subsurface = Some(set_number(words, "--subsurface")?),
        "--subsurface-radius-mm" => {
            edit.subsurface_radius =
                Some(parse_millimetres(words.value("--subsurface-radius-mm")?, "--subsurface-radius-mm")?);
        }
        "--anisotropy" => edit.anisotropy = Some(set_number(words, "--anisotropy")?),
        "--dispersion" => edit.dispersion = Some(set_number(words, "--dispersion")?),
        "--coat-anisotropy" => edit.coat_anisotropy = Some(set_number(words, "--coat-anisotropy")?),
        "--coat" => edit.coat_weight = Some(set_number(words, "--coat")?),
        "--finish" => edit.coat_gloss = Some(set_number(words, "--finish")?),
        "--coat-ior" => edit.coat_ior = Some(set_number(words, "--coat-ior")?),
        "--coat-tint" => edit.coat_tint = Some(set_colour(words, "--coat-tint")?),
        "--clear-coat" => edit.clear_coat = true,
        "--fibre-axis" | "--decor-fibre" => edit.fibre_axis = Some(parse_fibre(words.value(word)?)?),
        "--decor-picture" => {
            edit.decor.get_or_insert_with(Default::default).picture = Some(words.value("--decor-picture")?.to_owned());
        }
        "--decor-width-mm" => {
            edit.decor.get_or_insert_with(Default::default).width =
                Some(parse_millimetres(words.value("--decor-width-mm")?, "--decor-width-mm")?);
        }
        "--decor-height-mm" => {
            edit.decor.get_or_insert_with(Default::default).height =
                Some(parse_millimetres(words.value("--decor-height-mm")?, "--decor-height-mm")?);
        }
        "--decor-offset-mm" => {
            let text = words.value("--decor-offset-mm")?;
            let parts: Vec<&str> = text.split(',').map(str::trim).collect();
            if parts.len() != 2 {
                return Err(CliError::Usage(format!(
                    "`--decor-offset-mm` takes two numbers x,y, and `{text}` is not two"
                )));
            }
            let x = parse_millimetres(parts[0], "--decor-offset-mm")?;
            let y = parse_millimetres(parts[1], "--decor-offset-mm")?;
            edit.decor.get_or_insert_with(Default::default).offset = Some([x, y]);
        }
        "--decor-angle" => {
            let degrees = parse_degrees(words.value("--decor-angle")?, "--decor-angle")?;
            let direction = materials::DecorDirection::angle(degrees)
                .map_err(|error| CliError::Usage(format!("`--decor-angle`: {error}")))?;
            edit.decor.get_or_insert_with(Default::default).direction = Some(direction);
        }
        "--decor-projection" => {
            let text = words.value("--decor-projection")?;
            let projection = match text.to_ascii_lowercase().as_str() {
                "planar" => materials::DecorProjection::Planar,
                "box" => materials::DecorProjection::Box,
                _ => {
                    return Err(CliError::Usage(format!("`{text}` is not a decor projection; name `planar` or `box`")));
                }
            };
            edit.decor.get_or_insert_with(Default::default).projection = Some(projection);
        }
        "--clear-decor" => edit.clear_decor = true,
        "--normal-picture" => {
            edit.normal.get_or_insert_with(Default::default).picture =
                Some(words.value("--normal-picture")?.to_owned());
        }
        "--normal-strength" => {
            edit.normal.get_or_insert_with(Default::default).strength = Some(set_number(words, "--normal-strength")?);
        }
        "--clear-normal" => edit.clear_normal = true,
        "--roughness-noise-pattern" => {
            let pattern = parse_pattern(words.value("--roughness-noise-pattern")?)?;
            edit.roughness_noise.get_or_insert_with(Default::default).pattern = Some(pattern);
        }
        "--roughness-noise-strength" => {
            edit.roughness_noise.get_or_insert_with(Default::default).strength =
                Some(set_number(words, "--roughness-noise-strength")?);
        }
        "--roughness-noise-scale-mm" => {
            edit.roughness_noise.get_or_insert_with(Default::default).scale =
                Some(parse_millimetres(words.value("--roughness-noise-scale-mm")?, "--roughness-noise-scale-mm")?);
        }
        "--clear-roughness-noise" => edit.clear_roughness_noise = true,
        "--emboss" => {
            edit.emboss.get_or_insert_with(Default::default).preset = Some(parse_preset(words.value("--emboss")?)?);
        }
        "--emboss-custom" => {
            edit.emboss.get_or_insert_with(Default::default).custom =
                Some(parse_emboss_settings(words.value("--emboss-custom")?)?);
        }
        "--emboss-copy-to-custom" => edit.emboss.get_or_insert_with(Default::default).copy_to_custom = true,
        "--emboss-length-mm" => {
            edit.emboss.get_or_insert_with(Default::default).length =
                Some(parse_millimetres(words.value("--emboss-length-mm")?, "--emboss-length-mm")?);
        }
        "--emboss-width-mm" => {
            edit.emboss.get_or_insert_with(Default::default).width =
                Some(parse_millimetres(words.value("--emboss-width-mm")?, "--emboss-width-mm")?);
        }
        "--emboss-depth-mm" => {
            edit.emboss.get_or_insert_with(Default::default).depth =
                Some(parse_millimetres(words.value("--emboss-depth-mm")?, "--emboss-depth-mm")?);
        }
        "--emboss-grain-angle" => {
            edit.emboss.get_or_insert_with(Default::default).grain_angle =
                Some(parse_degrees(words.value("--emboss-grain-angle")?, "--emboss-grain-angle")?);
        }
        "--emboss-seed" => {
            let text = words.value("--emboss-seed")?;
            let seed = text.parse::<u32>().map_err(|_| {
                CliError::Usage(format!("`--emboss-seed` takes a whole number, and `{text}` is not one"))
            })?;
            edit.emboss.get_or_insert_with(Default::default).seed = Some(seed);
        }
        "--emboss-roughness" => {
            edit.emboss.get_or_insert_with(Default::default).roughness = Some(set_number(words, "--emboss-roughness")?);
        }
        "--emboss-contrast" => {
            edit.emboss.get_or_insert_with(Default::default).contrast = Some(set_number(words, "--emboss-contrast")?);
        }
        "--clear-emboss" => edit.clear_emboss = true,
        "--light-colour" => {
            edit.light.get_or_insert_with(Default::default).colour = Some(set_colour(words, "--light-colour")?);
        }
        "--light-temperature" => {
            edit.light.get_or_insert_with(Default::default).temperature =
                Some(set_number(words, "--light-temperature")?);
        }
        "--light-intensity" => {
            edit.light.get_or_insert_with(Default::default).intensity = Some(set_number(words, "--light-intensity")?);
        }
        "--light-mask" => {
            edit.light.get_or_insert_with(Default::default).mask = Some(words.value("--light-mask")?.to_owned());
        }
        "--light-spread" => {
            edit.light.get_or_insert_with(Default::default).spread = Some(set_number(words, "--light-spread")?);
        }
        "--light-near-start-mm" => {
            let start = parse_millimetres(words.value("--light-near-start-mm")?, "--light-near-start-mm")?;
            let light = edit.light.get_or_insert_with(Default::default);
            let end = light.near_fade.map(|fade| fade[1]).unwrap_or(units::Length::ZERO);
            light.near_fade = Some([start, end]);
        }
        "--light-near-end-mm" => {
            let end = parse_millimetres(words.value("--light-near-end-mm")?, "--light-near-end-mm")?;
            let light = edit.light.get_or_insert_with(Default::default);
            let start = light.near_fade.map(|fade| fade[0]).unwrap_or(units::Length::ZERO);
            light.near_fade = Some([start, end]);
        }
        "--light-two-sided" => {
            edit.light.get_or_insert_with(Default::default).two_sided =
                Some(parse_bool(words.value("--light-two-sided")?, "--light-two-sided")?);
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn parse_kind(text: &str) -> Result<materials::MaterialKind, CliError> {
    match text.to_ascii_lowercase().as_str() {
        "surface" => Ok(materials::MaterialKind::Surface),
        "light" => Ok(materials::MaterialKind::Light),
        _ => Err(CliError::Usage(format!("`{text}` is not an asset kind; name `surface` or `light`"))),
    }
}

/// Reads the words after `materials`: the subcommands first, otherwise the list and upgrade flags.
fn materials_args(args: &[String]) -> Result<Command, CliError> {
    match args.first().map(String::as_str) {
        Some("set" | "edit") => return materials_set_args(&args[1..]),
        Some("preview") => return materials_preview_args(&args[1..]),
        Some("create") => return materials_create_args(&args[1..]),
        Some("rename") => return materials_rename_args(&args[1..]),
        Some("duplicate") => return materials_duplicate_args(&args[1..]),
        Some("delete") => return materials_delete_args(&args[1..]),
        Some("override") => return materials_override_args(&args[1..]),
        Some("reset") => return materials_reset_args(&args[1..]),
        Some("list") => return materials_list_args(&args[1..]),
        Some("libraries") => return materials_libraries_args(&args[1..]),
        Some("textures") => return materials_textures_args(&args[1..]),
        Some("read" | "show") => return materials_read_args(&args[1..]),
        Some("folder" | "create-folder" | "rename-folder") => return materials_folder_args(args),
        Some("texture") => return materials_texture_args(&args[1..]),
        Some("library") => return materials_library_args(&args[1..]),
        Some("package") => return materials_package_args(&args[1..]),
        Some("archive") => return materials_archive_args(&args[1..]),
        Some("upgrade") => return materials_upgrade_args(&args[1..]),
        _ => {}
    }
    let mut request = MaterialsArgs::default();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            "--library" => {
                let text = value(&mut words, "--library")?;
                let library = MaterialLibrary::parse(text).ok_or_else(|| {
                    CliError::Usage(format!(
                        "`{text}` is not a material library; name standard, workspace, external or scene"
                    ))
                })?;
                request.library = Some(library);
            }
            "--name" => request.name = Some(value(&mut words, "--name")?.to_owned()),
            "--id" => {
                let text = value(&mut words, "--id")?;
                request.id =
                    Some(text.parse::<u32>().map_err(|_| {
                        CliError::Usage(format!("`{text}` is not a material id; it is one whole number"))
                    })?);
            }
            "--short" => request.short = true,
            "--upgrade" => request.upgrade = true,
            other => {
                return Err(CliError::Usage(format!("`{other}` is not a materials option; run `z3l --help`")));
            }
        }
    }
    if request.upgrade && (request.library.is_some() || request.name.is_some() || request.id.is_some() || request.short)
    {
        return Err(CliError::Usage(
            "`--upgrade` writes the library, so it cannot be combined with `--library`, `--name`, `--id` or `--short`"
                .to_owned(),
        ));
    }
    Ok(Command::Materials(request))
}

/// One float a `materials set` flag names.
fn set_number(words: &mut Words<'_>, flag: &str) -> Result<f32, CliError> {
    let text = words.value(flag)?;
    text.parse::<f32>().map_err(|_| CliError::Usage(format!("`{flag}` takes a number, and `{text}` is not one")))
}

/// Three comma-separated floats `r,g,b` one `materials set` flag names.
fn set_colour(words: &mut Words<'_>, flag: &str) -> Result<[f32; 3], CliError> {
    let text = words.value(flag)?;
    let parts: Vec<&str> = text.split(',').map(str::trim).collect();
    let numbers: Vec<f32> = parts.iter().filter_map(|part| part.parse::<f32>().ok()).collect();
    if parts.len() != 3 || numbers.len() != 3 {
        return Err(CliError::Usage(format!("`{flag}` takes three numbers r,g,b, and `{text}` is not three")));
    }
    Ok([numbers[0], numbers[1], numbers[2]])
}

/// A semicolon-separated list of linear RGB colours (`r,g,b;r,g,b`) for a generated palette.
fn parse_palette(text: &str) -> Result<Vec<[f32; 3]>, CliError> {
    let mut palette = Vec::new();
    for part in text.split(';') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            return Err(CliError::Usage(format!(
                "`--palette` takes colours `r,g,b` separated by `;`, and `{text}` has an empty colour"
            )));
        }
        let channels: Vec<&str> = trimmed.split(',').map(str::trim).collect();
        let numbers: Vec<f32> = channels.iter().filter_map(|channel| channel.parse::<f32>().ok()).collect();
        if channels.len() != 3 || numbers.len() != 3 {
            return Err(CliError::Usage(format!(
                "`--palette` takes colours `r,g,b`, and `{trimmed}` is not three numbers"
            )));
        }
        palette.push([numbers[0], numbers[1], numbers[2]]);
    }
    Ok(palette)
}

/// Reads the words after `materials set`: one id and the channels to change (U194).
fn materials_set_args(args: &[String]) -> Result<Command, CliError> {
    let mut words = Words::new(args);
    let first = words.next().ok_or_else(|| {
        CliError::Usage("`materials set` needs a material id: `z3l materials set <id> --roughness 0.35`".to_owned())
    })?;
    if matches!(first, "-h" | "--help") {
        return Ok(Command::Help(USAGE));
    }
    let id = first
        .parse::<u32>()
        .map_err(|_| CliError::Usage(format!("`{first}` is not a material id; it is one whole number")))?;
    let mut edit = materials::MaterialEdit::default();
    let mut dry_run = false;
    while let Some(word) = words.next() {
        match word {
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            "--dry-run" => dry_run = true,
            other => {
                if !edit_flag(other, &mut words, &mut edit)? {
                    return Err(CliError::Usage(format!(
                        "`{other}` is not an option of `materials set`; run `z3l --help`"
                    )));
                }
            }
        }
    }
    if edit.is_empty() {
        return Err(CliError::Usage(
            "`materials set` needs at least one channel: name `--roughness`, `--coat`, `--finish`, \
             `--fibre-axis` or another channel"
                .to_owned(),
        ));
    }
    Ok(Command::MaterialSet(MaterialSetArgs { id, edit, dry_run }))
}

/// Reads `materials create`: an explicit kind and name, an optional id and group, and channels.
fn materials_create_args(args: &[String]) -> Result<Command, CliError> {
    let mut words = Words::new(args);
    let mut id = None;
    let mut name = None;
    let mut kind = None;
    let mut group = None;
    let mut edit = materials::MaterialEdit::default();
    let mut dry_run = false;
    // The two-word positional form (`materials create surface Oak`) is a convenience beside flags.
    if let Some(first) = words.peek()
        && !first.starts_with('-')
        && matches!(first.to_ascii_lowercase().as_str(), "surface" | "light")
    {
        let value = words.next().unwrap_or_default();
        kind = Some(parse_kind(value)?);
        if let Some(second) = words.peek()
            && !second.starts_with('-')
        {
            name = Some(words.next().unwrap_or_default().to_owned());
        }
    }
    while let Some(word) = words.next() {
        match word {
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            "--dry-run" => dry_run = true,
            "--kind" => kind = Some(parse_kind(words.value("--kind")?)?),
            "--name" => name = Some(words.value("--name")?.to_owned()),
            "--id" => id = Some(parse_material_id(words.value("--id")?, "materials create")?),
            "--group" => group = Some(words.value("--group")?.to_owned()),
            other => {
                if !edit_flag(other, &mut words, &mut edit)? {
                    return Err(CliError::Usage(format!(
                        "`{other}` is not an option of `materials create`; run `z3l --help`"
                    )));
                }
            }
        }
    }
    let kind = kind.ok_or_else(|| CliError::Usage("`materials create` needs `--kind surface|light`".to_owned()))?;
    let name = name.ok_or_else(|| CliError::Usage("`materials create` needs `--name <text>`".to_owned()))?;
    Ok(Command::MaterialOp(materials::MaterialRequest::Create { id, name, kind, group, edit, dry_run }))
}

fn materials_rename_args(args: &[String]) -> Result<Command, CliError> {
    let mut words = Words::new(args);
    let id = parse_material_id(words.positional("materials rename", "a material id")?, "materials rename")?;
    let name = words.positional("materials rename", "a new name")?.to_owned();
    let dry_run = parse_tail_flag(&mut words, "materials rename")?;
    Ok(Command::MaterialOp(materials::MaterialRequest::Rename { id, name, dry_run }))
}

fn materials_duplicate_args(args: &[String]) -> Result<Command, CliError> {
    let mut words = Words::new(args);
    let id = parse_material_id(words.positional("materials duplicate", "a material id")?, "materials duplicate")?;
    let mut new_id = None;
    let mut name = None;
    let mut dry_run = false;
    while let Some(word) = words.next() {
        match word {
            "--dry-run" => dry_run = true,
            "--new-id" | "--id" => new_id = Some(parse_material_id(words.value(word)?, "materials duplicate")?),
            "--name" => name = Some(words.value("--name")?.to_owned()),
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            other => {
                return Err(CliError::Usage(format!(
                    "`{other}` is not an option of `materials duplicate`; run `z3l --help`"
                )));
            }
        }
    }
    Ok(Command::MaterialOp(materials::MaterialRequest::Duplicate { id, new_id, name, dry_run }))
}

fn parse_tail_flag(words: &mut Words<'_>, command: &str) -> Result<bool, CliError> {
    let mut dry_run = false;
    while let Some(word) = words.next() {
        match word {
            "--dry-run" => dry_run = true,
            other => {
                return Err(CliError::Usage(format!("`{other}` is not an option of `{command}`; run `z3l --help`")));
            }
        }
    }
    Ok(dry_run)
}

fn materials_delete_args(args: &[String]) -> Result<Command, CliError> {
    let mut words = Words::new(args);
    let id = parse_material_id(words.positional("materials delete", "a material id")?, "materials delete")?;
    let dry_run = parse_tail_flag(&mut words, "materials delete")?;
    Ok(Command::MaterialOp(materials::MaterialRequest::Delete { id, dry_run }))
}

fn materials_override_args(args: &[String]) -> Result<Command, CliError> {
    let mut words = Words::new(args);
    let id = parse_material_id(words.positional("materials override", "a material id")?, "materials override")?;
    let dry_run = parse_tail_flag(&mut words, "materials override")?;
    Ok(Command::MaterialOp(materials::MaterialRequest::OverrideStandard { id, dry_run }))
}

fn materials_reset_args(args: &[String]) -> Result<Command, CliError> {
    let mut words = Words::new(args);
    let id = parse_material_id(words.positional("materials reset", "a material id")?, "materials reset")?;
    let dry_run = parse_tail_flag(&mut words, "materials reset")?;
    Ok(Command::MaterialOp(materials::MaterialRequest::ResetStandard { id, dry_run }))
}

fn materials_list_args(args: &[String]) -> Result<Command, CliError> {
    let mut words = Words::new(args);
    let mut library = None;
    let mut name = None;
    let mut group = None;
    let mut id = None;
    while let Some(word) = words.next() {
        match word {
            "--library" => library = Some(words.value("--library")?.to_owned()),
            "--name" => name = Some(words.value("--name")?.to_owned()),
            "--group" => group = Some(words.value("--group")?.to_owned()),
            "--id" => id = Some(parse_material_id(words.value("--id")?, "materials list")?),
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            other => {
                return Err(CliError::Usage(format!(
                    "`{other}` is not an option of `materials list`; run `z3l --help`"
                )));
            }
        }
    }
    Ok(Command::MaterialOp(materials::MaterialRequest::List { library, name, group, id }))
}

fn materials_libraries_args(args: &[String]) -> Result<Command, CliError> {
    let mut words = Words::new(args);
    if let Some(word) = words.next() {
        return Err(CliError::Usage(format!("`materials libraries` takes no argument, not `{word}`")));
    }
    Ok(Command::MaterialOp(materials::MaterialRequest::Libraries))
}

fn materials_textures_args(args: &[String]) -> Result<Command, CliError> {
    let mut words = Words::new(args);
    let mut library = None;
    let mut name = None;
    while let Some(word) = words.next() {
        match word {
            "--library" => library = Some(words.value("--library")?.to_owned()),
            "--name" => name = Some(words.value("--name")?.to_owned()),
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            other => {
                return Err(CliError::Usage(format!(
                    "`{other}` is not an option of `materials textures`; run `z3l --help`"
                )));
            }
        }
    }
    Ok(Command::MaterialOp(materials::MaterialRequest::Textures { library, name }))
}

fn materials_read_args(args: &[String]) -> Result<Command, CliError> {
    let mut words = Words::new(args);
    let id = parse_material_id(words.positional("materials read", "a material id")?, "materials read")?;
    if words.peek().is_some() {
        return Err(CliError::Usage("`materials read` takes one material id".to_owned()));
    }
    Ok(Command::MaterialOp(materials::MaterialRequest::Read { id }))
}

fn materials_folder_args(args: &[String]) -> Result<Command, CliError> {
    let Some(first) = args.first().map(String::as_str) else {
        return Err(CliError::Usage("`materials folder` needs `create` or `rename`".to_owned()));
    };
    let rest = &args[1..];
    match first {
        "create" => materials_folder_create_args(rest),
        "rename" => materials_folder_rename_args(rest),
        "create-folder" => materials_folder_create_args(rest),
        "rename-folder" => materials_folder_rename_args(rest),
        other => {
            Err(CliError::Usage(format!("`materials folder {other}` is not a folder command; name create or rename")))
        }
    }
}

fn materials_folder_create_args(args: &[String]) -> Result<Command, CliError> {
    let mut words = Words::new(args);
    let path = words.positional("materials folder create", "a folder path")?.to_owned();
    let dry_run = parse_tail_flag(&mut words, "materials folder create")?;
    Ok(Command::MaterialOp(materials::MaterialRequest::FolderCreate { path, dry_run }))
}

fn materials_folder_rename_args(args: &[String]) -> Result<Command, CliError> {
    let mut words = Words::new(args);
    let from = words.positional("materials folder rename", "the old folder path")?.to_owned();
    let to = words.positional("materials folder rename", "the new folder path")?.to_owned();
    let dry_run = parse_tail_flag(&mut words, "materials folder rename")?;
    Ok(Command::MaterialOp(materials::MaterialRequest::FolderRename { from, to, dry_run }))
}

fn materials_texture_args(args: &[String]) -> Result<Command, CliError> {
    let Some(first) = args.first().map(String::as_str) else {
        return Err(CliError::Usage(
            "`materials texture` needs import, replace, rename, duplicate, delete or list".to_owned(),
        ));
    };
    let rest = &args[1..];
    let mut words = Words::new(rest);
    match first {
        "import" | "create" => {
            let from = words.positional("materials texture import", "a source PNG file")?.to_owned();
            let mut target = None;
            let mut dry_run = false;
            while let Some(word) = words.next() {
                match word {
                    "--as" | "--target" => target = Some(words.value(word)?.to_owned()),
                    "--dry-run" => dry_run = true,
                    "-h" | "--help" => return Ok(Command::Help(USAGE)),
                    other => {
                        return Err(CliError::Usage(format!(
                            "`{other}` is not an option of `materials texture import`; run `z3l --help`"
                        )));
                    }
                }
            }
            Ok(Command::MaterialOp(materials::MaterialRequest::TextureImport { from, target, dry_run }))
        }
        "replace" => {
            let path = words.positional("materials texture replace", "a texture path")?.to_owned();
            let from = words.positional("materials texture replace", "a PNG file")?.to_owned();
            let dry_run = parse_tail_flag(&mut words, "materials texture replace")?;
            Ok(Command::MaterialOp(materials::MaterialRequest::TextureReplace { path, from, dry_run }))
        }
        "rename" | "move" => {
            let path = words.positional("materials texture rename", "a texture path")?.to_owned();
            let target = words.positional("materials texture rename", "a new name or folder/name.png")?.to_owned();
            let dry_run = parse_tail_flag(&mut words, "materials texture rename")?;
            Ok(Command::MaterialOp(materials::MaterialRequest::TextureRename { path, target, dry_run }))
        }
        "duplicate" => {
            let path = words.positional("materials texture duplicate", "a texture path")?.to_owned();
            let dry_run = parse_tail_flag(&mut words, "materials texture duplicate")?;
            Ok(Command::MaterialOp(materials::MaterialRequest::TextureDuplicate { path, dry_run }))
        }
        "delete" => {
            let path = words.positional("materials texture delete", "a texture path")?.to_owned();
            let dry_run = parse_tail_flag(&mut words, "materials texture delete")?;
            Ok(Command::MaterialOp(materials::MaterialRequest::TextureDelete { path, dry_run }))
        }
        "list" => materials_textures_args(rest),
        "generate" => {
            let mut family = None;
            let mut settings = materials::TextureSettings::default();
            let mut target = None;
            let mut material = None;
            let mut direction = None;
            let mut replace = false;
            let mut dry_run = false;
            while let Some(word) = words.next() {
                match word {
                    "--family" => {
                        let text = words.value("--family")?;
                        family = Some(materials::TextureFamily::from_word(text).ok_or_else(|| {
                            CliError::Usage(format!(
                                "`{text}` is not a texture family; name wood, parquet, laminate, marble, ceramic or fruit"
                            ))
                        })?);
                    }
                    "--as" | "--target" => target = Some(words.value(word)?.to_owned()),
                    "--width" => {
                        let text = words.value("--width")?;
                        settings.width = text.parse::<u32>().map_err(|_| {
                            CliError::Usage(format!(
                                "`--width` takes a whole number of pixels, and `{text}` is not one"
                            ))
                        })?;
                    }
                    "--height" => {
                        let text = words.value("--height")?;
                        settings.height = text.parse::<u32>().map_err(|_| {
                            CliError::Usage(format!(
                                "`--height` takes a whole number of pixels, and `{text}` is not one"
                            ))
                        })?;
                    }
                    "--tile-width-mm" => {
                        settings.tile_width = parse_millimetres(words.value("--tile-width-mm")?, "--tile-width-mm")?;
                    }
                    "--tile-height-mm" => {
                        settings.tile_height = parse_millimetres(words.value("--tile-height-mm")?, "--tile-height-mm")?;
                    }
                    "--repeat" => {
                        let text = words.value("--repeat")?;
                        settings.repeat = text.parse::<u32>().map_err(|_| {
                            CliError::Usage(format!("`--repeat` takes a whole number, and `{text}` is not one"))
                        })?;
                    }
                    "--seed" => {
                        let text = words.value("--seed")?;
                        settings.seed = text.parse::<u64>().map_err(|_| {
                            CliError::Usage(format!("`--seed` takes a whole number, and `{text}` is not one"))
                        })?;
                    }
                    "--palette" => settings.palette = Some(parse_palette(words.value("--palette")?)?),
                    "--knot-frequency" | "--knots" => {
                        let text = words.value(word)?;
                        settings.knot_frequency = text.parse::<u32>().map_err(|_| {
                            CliError::Usage(format!("`{word}` takes a whole number of knots, and `{text}` is not one"))
                        })?;
                    }
                    "--knot-scatter" => {
                        let text = words.value("--knot-scatter")?;
                        settings.knot_scatter = text.parse::<f32>().map_err(|_| {
                            CliError::Usage(format!(
                                "`--knot-scatter` takes a number between 0 and 1, and `{text}` is not one"
                            ))
                        })?;
                    }
                    "--knot-size-mm" => {
                        settings.knot_size = parse_millimetres(words.value("--knot-size-mm")?, "--knot-size-mm")?;
                    }
                    "--plank-angle" => {
                        settings.plank_angle = parse_degrees(words.value("--plank-angle")?, "--plank-angle")?;
                    }
                    "--plank-width-mm" => {
                        settings.plank_width = parse_millimetres(words.value("--plank-width-mm")?, "--plank-width-mm")?;
                    }
                    "--plank-length-mm" => {
                        settings.plank_length =
                            parse_millimetres(words.value("--plank-length-mm")?, "--plank-length-mm")?;
                    }
                    "--grout-mm" => {
                        settings.grout = parse_millimetres(words.value("--grout-mm")?, "--grout-mm")?;
                    }
                    "--material" => {
                        let text = words.value("--material")?;
                        material = Some(text.parse::<u32>().map_err(|_| {
                            CliError::Usage(format!("`--material` takes a material id, and `{text}` is not one"))
                        })?);
                    }
                    "--direction" => {
                        direction = Some(parse_degrees(words.value("--direction")?, "--direction")?);
                    }
                    "--replace" => replace = true,
                    "--dry-run" => dry_run = true,
                    "-h" | "--help" => return Ok(Command::Help(USAGE)),
                    other => {
                        return Err(CliError::Usage(format!(
                            "`{other}` is not an option of `materials texture generate`; run `z3l --help`"
                        )));
                    }
                }
            }
            let family = family.ok_or_else(|| {
                CliError::Usage(
                    "`materials texture generate` needs `--family wood|parquet|laminate|marble|ceramic|fruit`"
                        .to_owned(),
                )
            })?;
            settings.family = family;
            Ok(Command::MaterialOp(materials::MaterialRequest::TextureGenerate {
                target,
                settings,
                material,
                direction,
                replace,
                dry_run,
            }))
        }
        other => Err(CliError::Usage(format!(
            "`materials texture {other}` is not a texture command; name import, replace, rename, duplicate, delete, list or generate"
        ))),
    }
}

fn materials_library_args(args: &[String]) -> Result<Command, CliError> {
    let Some(first) = args.first().map(String::as_str) else {
        return Err(CliError::Usage("`materials library` needs connect, disconnect, rename or list".to_owned()));
    };
    let rest = &args[1..];
    let mut words = Words::new(rest);
    match first {
        "connect" | "import" => {
            let path = words.positional("materials library connect", "a library folder")?.to_owned();
            let mut name = None;
            let mut dry_run = false;
            while let Some(word) = words.next() {
                match word {
                    "--name" => name = Some(words.value("--name")?.to_owned()),
                    "--dry-run" => dry_run = true,
                    "-h" | "--help" => return Ok(Command::Help(USAGE)),
                    other => {
                        return Err(CliError::Usage(format!(
                            "`{other}` is not an option of `materials library connect`; run `z3l --help`"
                        )));
                    }
                }
            }
            Ok(Command::MaterialOp(materials::MaterialRequest::LibraryConnect { path, name, dry_run }))
        }
        "disconnect" => {
            let path = words.positional("materials library disconnect", "a connected library path or name")?.to_owned();
            let dry_run = parse_tail_flag(&mut words, "materials library disconnect")?;
            Ok(Command::MaterialOp(materials::MaterialRequest::LibraryDisconnect { path, dry_run }))
        }
        "rename" => {
            let path = words.positional("materials library rename", "a connected library path or name")?.to_owned();
            let name = words.positional("materials library rename", "a new display name")?.to_owned();
            let dry_run = parse_tail_flag(&mut words, "materials library rename")?;
            Ok(Command::MaterialOp(materials::MaterialRequest::LibraryRename { path, name, dry_run }))
        }
        "list" => materials_libraries_args(rest),
        other => Err(CliError::Usage(format!(
            "`materials library {other}` is not a library command; name connect, disconnect, rename or list"
        ))),
    }
}

fn materials_package_args(args: &[String]) -> Result<Command, CliError> {
    let Some(first) = args.first().map(String::as_str) else {
        return Err(CliError::Usage("`materials package` needs save, export, import or connect".to_owned()));
    };
    let mut words = Words::new(&args[1..]);
    let mut dry_run = false;
    let mut name = None;
    match first {
        "save" => {
            let target = words.positional("materials package save", "a target folder")?.to_owned();
            while let Some(word) = words.next() {
                match word {
                    "--dry-run" => dry_run = true,
                    "-h" | "--help" => return Ok(Command::Help(USAGE)),
                    other => {
                        return Err(CliError::Usage(format!(
                            "`{other}` is not an option of `materials package save`; run `z3l --help`"
                        )));
                    }
                }
            }
            Ok(Command::MaterialOp(materials::MaterialRequest::PackageSave { target, dry_run }))
        }
        "export" => {
            let target = words.positional("materials package export", "an archive path")?.to_owned();
            while let Some(word) = words.next() {
                match word {
                    "--dry-run" => dry_run = true,
                    "-h" | "--help" => return Ok(Command::Help(USAGE)),
                    other => {
                        return Err(CliError::Usage(format!(
                            "`{other}` is not an option of `materials package export`; run `z3l --help`"
                        )));
                    }
                }
            }
            Ok(Command::MaterialOp(materials::MaterialRequest::ArchiveExport { target, dry_run }))
        }
        "import" => {
            let archive = words.positional("materials package import", "an archive path")?.to_owned();
            while let Some(word) = words.next() {
                match word {
                    "--dry-run" => dry_run = true,
                    "--name" => name = Some(words.value("--name")?.to_owned()),
                    "-h" | "--help" => return Ok(Command::Help(USAGE)),
                    other => {
                        return Err(CliError::Usage(format!(
                            "`{other}` is not an option of `materials package import`; run `z3l --help`"
                        )));
                    }
                }
            }
            Ok(Command::MaterialOp(materials::MaterialRequest::ArchiveImport { archive, name, dry_run }))
        }
        "connect" => {
            let folder = words.positional("materials package connect", "a library folder")?.to_owned();
            while let Some(word) = words.next() {
                match word {
                    "--dry-run" => dry_run = true,
                    "--name" => name = Some(words.value("--name")?.to_owned()),
                    "-h" | "--help" => return Ok(Command::Help(USAGE)),
                    other => {
                        return Err(CliError::Usage(format!(
                            "`{other}` is not an option of `materials package connect`; run `z3l --help`"
                        )));
                    }
                }
            }
            Ok(Command::MaterialOp(materials::MaterialRequest::PackageImport { folder, name, dry_run }))
        }
        other => Err(CliError::Usage(format!(
            "`materials package {other}` is not a package command; name save, export, import or connect"
        ))),
    }
}

fn materials_archive_args(args: &[String]) -> Result<Command, CliError> {
    let Some(first) = args.first().map(String::as_str) else {
        return Err(CliError::Usage("`materials archive` needs export or import".to_owned()));
    };
    let rest = &args[1..];
    match first {
        "export" => {
            let mut words = Words::new(rest);
            let target = words.positional("materials archive export", "an archive path")?.to_owned();
            let dry_run = parse_tail_flag(&mut words, "materials archive export")?;
            Ok(Command::MaterialOp(materials::MaterialRequest::ArchiveExport { target, dry_run }))
        }
        "import" => {
            let mut words = Words::new(rest);
            let archive = words.positional("materials archive import", "an archive path")?.to_owned();
            let mut name = None;
            let mut dry_run = false;
            while let Some(word) = words.next() {
                match word {
                    "--dry-run" => dry_run = true,
                    "--name" => name = Some(words.value("--name")?.to_owned()),
                    other => {
                        return Err(CliError::Usage(format!(
                            "`{other}` is not an option of `materials archive import`; run `z3l --help`"
                        )));
                    }
                }
            }
            Ok(Command::MaterialOp(materials::MaterialRequest::ArchiveImport { archive, name, dry_run }))
        }
        other => Err(CliError::Usage(format!(
            "`materials archive {other}` is not an archive command; name export or import"
        ))),
    }
}

fn materials_upgrade_args(args: &[String]) -> Result<Command, CliError> {
    let mut words = Words::new(args);
    let dry_run = parse_tail_flag(&mut words, "materials upgrade")?;
    Ok(Command::MaterialOp(materials::MaterialRequest::Upgrade { dry_run }))
}

/// Reads the words after `materials preview`: one id, an output path, and optional size and samples.
fn materials_preview_args(args: &[String]) -> Result<Command, CliError> {
    let mut words = args.iter();
    let first = words.next().ok_or_else(|| {
        CliError::Usage("`materials preview` needs a material id: `z3l materials preview <id> --out <path>`".to_owned())
    })?;
    if matches!(first.as_str(), "-h" | "--help") {
        return Ok(Command::Help(USAGE));
    }
    let id = first
        .parse::<u32>()
        .map_err(|_| CliError::Usage(format!("`{first}` is not a material id; it is one whole number")))?;
    let mut out = None;
    let (mut width, mut height) = material::PREVIEW_SIZE;
    let mut samples = material::PREVIEW_SAMPLES;
    while let Some(word) = words.next() {
        match word.as_str() {
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            "--out" => out = Some(PathBuf::from(value(&mut words, "--out")?)),
            "--size" => (width, height) = render::parse_size(value(&mut words, "--size")?)?,
            "--samples" => {
                let text = value(&mut words, "--samples")?;
                samples = text
                    .parse::<u32>()
                    .map_err(|_| CliError::Usage(format!("`{text}` is not a sample count; it is one whole number")))?;
            }
            other => {
                return Err(CliError::Usage(format!(
                    "`{other}` is not an option of `materials preview`; run `z3l --help`"
                )));
            }
        }
    }
    let out = out
        .ok_or_else(|| CliError::Usage("`materials preview` needs `--out <path>` to know where to write".to_owned()))?;
    Ok(Command::MaterialPreview(MaterialPreviewArgs { id, out, width, height, samples }))
}

/// Reads the words after `guide`: nothing but the help flag.
fn guide_args(args: &[String]) -> Result<Command, CliError> {
    match args.first().map(String::as_str) {
        None => Ok(Command::Guide),
        Some("-h" | "--help") => Ok(Command::Help(USAGE)),
        Some(other) => Err(CliError::Usage(format!("`{other}` is not an option of `guide`; run `z3l --help`"))),
    }
}

/// Reads the words after `knowledge`: nothing or one stable topic id.
fn knowledge_args(args: &[String]) -> Result<Command, CliError> {
    match args.first().map(String::as_str) {
        None => Ok(Command::Knowledge { topic: None }),
        Some("-h" | "--help") => Ok(Command::Help(USAGE)),
        Some(topic) if args.len() == 1 && !topic.starts_with('-') => {
            Ok(Command::Knowledge { topic: Some(topic.to_owned()) })
        }
        Some(other) => Err(CliError::Usage(format!(
            "`{other}` is not an option of `knowledge`; pass one topic id or nothing, and run `z3l --help`"
        ))),
    }
}

/// Reads the words after `commands`: nothing, `--json` or `--examples`.
fn commands_args(args: &[String]) -> Result<Command, CliError> {
    let mut json = false;
    let mut examples = false;
    for word in args {
        match word.as_str() {
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            "--json" => json = true,
            "--examples" => examples = true,
            other => {
                return Err(CliError::Usage(format!("`{other}` is not an option of `commands`; run `z3l --help`")));
            }
        }
    }
    Ok(Command::Commands { json, examples })
}

/// Reads the words after `command`: one command id, and whether its worked example is asked for.
fn command_args(args: &[String]) -> Result<Command, CliError> {
    let mut example = false;
    let mut id: Option<String> = None;
    for word in args {
        match word.as_str() {
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            "--example" => example = true,
            other if other.starts_with('-') => {
                return Err(CliError::Usage(format!("`{other}` is not an option of `command`; run `z3l --help`")));
            }
            other => {
                if id.is_some() {
                    return Err(CliError::Usage(format!("`command` reads one command id, so `{other}` has no place")));
                }
                id = Some(other.to_owned());
            }
        }
    }
    let id = id.ok_or_else(|| CliError::Usage("command needs an id: `z3l command <id> --example`".to_owned()))?;
    Ok(Command::One { id, example })
}

/// Reads the words after `run`: one scene, one recipe, an optional output and the dry-run flag.
fn run_args(args: &[String]) -> Result<Command, CliError> {
    let mut scene: Option<PathBuf> = None;
    let mut commands: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut product: Option<Id> = None;
    let mut dry_run = false;
    let mut check_geometry = true;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            "--commands" => commands = Some(PathBuf::from(value(&mut words, "--commands")?)),
            "--out" => out = Some(PathBuf::from(value(&mut words, "--out")?)),
            "--product" => product = Some(node_id(value(&mut words, "--product")?)?),
            "--dry-run" => dry_run = true,
            "--check-geometry" => check_geometry = true,
            "--no-check" => check_geometry = false,
            other if other.starts_with('-') => {
                return Err(CliError::Usage(format!("`{other}` is not a run option; run `z3l --help`")));
            }
            other if scene.is_some() => {
                return Err(CliError::Usage(format!("run reads one scene, so `{other}` has no place")));
            }
            other => scene = Some(PathBuf::from(other)),
        }
    }
    let scene = scene
        .ok_or_else(|| CliError::Usage("run needs a scene: `z3l run <scene.z3l> --commands <recipe>`".to_owned()))?;
    let commands =
        commands.ok_or_else(|| CliError::Usage("run needs `--commands <path>` to know what to dispatch".to_owned()))?;
    Ok(Command::Run(RunArgs { scene, commands, out, product, dry_run, check_geometry }))
}

/// Reads the words after `assistant`: one `sessions` verb — list, show or export (J47).
#[allow(clippy::while_let_on_iterator)]
fn assistant_args(args: &[String]) -> Result<Command, CliError> {
    let mut words = args.iter();
    match words.next().map(String::as_str) {
        Some("-h" | "--help") => return Ok(Command::Help(USAGE)),
        Some("sessions") => {}
        Some(other) => {
            return Err(CliError::Usage(format!(
                "`assistant {other}` is not a subcommand; run `z3l assistant sessions list|show|export`"
            )));
        }
        None => return Err(CliError::Usage("`assistant` needs `sessions list|show|export`".to_owned())),
    }
    let verb = words
        .next()
        .ok_or_else(|| CliError::Usage("`assistant sessions` needs `list`, `show` or `export`".to_owned()))?;
    match verb.as_str() {
        "-h" | "--help" => Ok(Command::Help(USAGE)),
        "list" => {
            let mut search = None;
            let mut pinned = false;
            let mut json = false;
            while let Some(word) = words.next() {
                match word.as_str() {
                    "--search" => search = Some(value(&mut words, "--search")?.to_owned()),
                    "--pinned" => pinned = true,
                    "--json" => json = true,
                    "-h" | "--help" => return Ok(Command::Help(USAGE)),
                    other => {
                        return Err(CliError::Usage(format!("`{other}` is not an `assistant sessions list` option")));
                    }
                }
            }
            Ok(Command::Assistant(AssistantArgs { action: AssistantAction::List { search, pinned, json } }))
        }
        "show" => {
            let id = value(&mut words, "<id>")?.to_owned();
            let mut json = false;
            while let Some(word) = words.next() {
                match word.as_str() {
                    "--json" => json = true,
                    "-h" | "--help" => return Ok(Command::Help(USAGE)),
                    other => {
                        return Err(CliError::Usage(format!("`{other}` is not an `assistant sessions show` option")));
                    }
                }
            }
            Ok(Command::Assistant(AssistantArgs { action: AssistantAction::Show { id, json } }))
        }
        "export" => {
            let id = value(&mut words, "<id>")?.to_owned();
            let mut format = None;
            let mut out = None;
            while let Some(word) = words.next() {
                match word.as_str() {
                    "--format" => format = Some(value(&mut words, "--format")?.to_owned()),
                    "--out" => out = Some(PathBuf::from(value(&mut words, "--out")?)),
                    "-h" | "--help" => return Ok(Command::Help(USAGE)),
                    other => {
                        return Err(CliError::Usage(format!("`{other}` is not an `assistant sessions export` option")));
                    }
                }
            }
            Ok(Command::Assistant(AssistantArgs { action: AssistantAction::Export { id, format, out } }))
        }
        other => {
            Err(CliError::Usage(format!("`assistant sessions {other}` is not a verb; name `list`, `show` or `export`")))
        }
    }
}

/// Reads the words after `mcp`: the two subcommands `serve` and `bridge`, and `serve`'s own scene,
/// product and channel switch.
///
/// Every subcommand is spelled out rather than implied so a later verb cannot silently change what
/// a line does.
///
/// `bridge` takes no argument at all: it finds the window through the file the window published in
/// the settings folder, so the token never travels in an agent's command line or environment.
fn mcp_args(args: &[String]) -> Result<Command, CliError> {
    let mut words = args.iter();
    match words.next().map(String::as_str) {
        Some("-h" | "--help") => return Ok(Command::Help(USAGE)),
        Some("bridge") => return bridge_args(words),
        Some("serve") => {}
        Some(other) => {
            return Err(CliError::Usage(format!(
                "`mcp {other}` is not a subcommand; run `z3l mcp serve [<scene.z3l>]` or `z3l mcp bridge`"
            )));
        }
        None => {
            return Err(CliError::Usage(
                "`mcp` needs a subcommand: `z3l mcp serve [<scene.z3l>]` or `z3l mcp bridge`".to_owned(),
            ));
        }
    }
    let mut scene: Option<PathBuf> = None;
    let mut product: Option<Id> = None;
    let mut attach = false;
    while let Some(word) = words.next() {
        match word.as_str() {
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            "--product" => product = Some(node_id(value(&mut words, "--product")?)?),
            "--attach" => attach = true,
            other if other.starts_with('-') => {
                return Err(CliError::Usage(format!("`{other}` is not an option of `mcp serve`; run `z3l --help`")));
            }
            other if scene.is_some() => {
                return Err(CliError::Usage(format!("`mcp serve` reads one scene, so `{other}` has no place")));
            }
            other => scene = Some(PathBuf::from(other)),
        }
    }
    Ok(Command::Mcp(McpArgs { scene, product, attach }))
}

/// Reads the words after `mcp bridge`: nothing, because the window is found in the settings folder.
fn bridge_args(mut words: std::slice::Iter<'_, String>) -> Result<Command, CliError> {
    match words.next().map(String::as_str) {
        None => Ok(Command::McpBridge),
        Some("-h" | "--help") => Ok(Command::Help(USAGE)),
        Some(other) => Err(CliError::Usage(format!(
            "`mcp bridge` takes no argument, and `{other}` is one; it finds the window in the settings folder"
        ))),
    }
}

/// Reads the words after `validate` / `eval`: one scene and an optional `--json`.
fn validate_args(args: &[String]) -> Result<Command, CliError> {
    let mut scene: Option<PathBuf> = None;
    let mut json = false;
    for word in args {
        match word.as_str() {
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            "--json" => json = true,
            other if other.starts_with('-') => {
                return Err(CliError::Usage(format!("`{other}` is not a validate option; run `z3l --help`")));
            }
            other if scene.is_some() => {
                return Err(CliError::Usage(format!("validate reads one scene, so `{other}` has no place")));
            }
            other => scene = Some(PathBuf::from(other)),
        }
    }
    let scene =
        scene.ok_or_else(|| CliError::Usage("validate needs a scene: `z3l validate <scene.z3l>`".to_owned()))?;
    Ok(Command::Validate(ValidateArgs { scene, json }))
}

/// Reads the words after `inspect`: one scene and an optional product.
fn inspect_args(args: &[String]) -> Result<Command, CliError> {
    let mut scene: Option<PathBuf> = None;
    let mut product: Option<Id> = None;
    let mut geometry = false;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            "--product" => product = Some(node_id(value(&mut words, "--product")?)?),
            "--geometry" => geometry = true,
            other if other.starts_with('-') => {
                return Err(CliError::Usage(format!("`{other}` is not an inspect option; run `z3l --help`")));
            }
            other if scene.is_some() => {
                return Err(CliError::Usage(format!("inspect reads one scene, so `{other}` has no place")));
            }
            other => scene = Some(PathBuf::from(other)),
        }
    }
    let scene = scene.ok_or_else(|| CliError::Usage("inspect needs a scene: `z3l inspect <scene.z3l>`".to_owned()))?;
    Ok(Command::Inspect(InspectArgs { scene, product, geometry }))
}

/// Reads the words after `query`: the resource table, or one scene and one report.
///
/// `--resources` names a table that needs no scene, so the first two words a line writes are read
/// together: `--resources` or a scene, and then the report. A flag combination the chosen report does
/// not read is refused here, before any file is opened.
fn query_args(args: &[String]) -> Result<Command, CliError> {
    let mut scene: Option<PathBuf> = None;
    let mut report: Option<Ask> = None;
    let mut resources = false;
    let mut id: Option<Id> = None;
    let mut at: Option<[f64; 3]> = None;
    let mut filter = NodeFilter::default();
    let mut full = false;
    let mut jsonl = false;
    let mut fields: Option<Vec<String>> = None;
    let mut compact = false;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            "--resources" => resources = true,
            "--id" => id = Some(node_id(value(&mut words, "--id")?)?),
            "--at" => at = Some(point(value(&mut words, "--at")?)?),
            "--kind" => filter.kind = Some(structural_kind(value(&mut words, "--kind")?)?),
            "--geometry" => filter.geometry = Some(geometry_kind(value(&mut words, "--geometry")?)?),
            "--group" => filter.group = Some(node_id(value(&mut words, "--group")?)?),
            "--under" => filter.under = Some(node_id(value(&mut words, "--under")?)?),
            "--in-bounds" => filter.in_bounds = Some(bounds_filter(value(&mut words, "--in-bounds")?)?),
            "--near" => filter.near = Some(near_filter(value(&mut words, "--near")?)?),
            "--missing-material" => filter.missing_material = Some(true),
            "--name" => filter.name = Some(value(&mut words, "--name")?.to_owned()),
            "--limit" => filter.limit = Some(row_limit(value(&mut words, "--limit")?)?),
            "--full" => full = true,
            "--jsonl" => jsonl = true,
            "--fields" => fields = Some(field_list(value(&mut words, "--fields")?)?),
            "--compact" => compact = true,
            other if other.starts_with('-') => {
                return Err(CliError::Usage(format!("`{other}` is not a query option; run `z3l --help`")));
            }
            other if scene.is_none() && report.is_none() && !resources => scene = Some(PathBuf::from(other)),
            other if report.is_none() => report = Some(Ask::parse(other)?),
            other => {
                return Err(CliError::Usage(format!(
                    "a query reads one scene and one report, so `{other}` has no place"
                )));
            }
        }
    }
    if resources && report.is_some() {
        return Err(CliError::Usage(format!(
            "`--resources` lists every resource, so `{}` has no place",
            match report {
                Some(Ask::Question(name)) => name.to_owned(),
                Some(Ask::Resource(resource)) => resource.uri.to_owned(),
                _ => "--resources".to_owned(),
            }
        )));
    }
    let ask = if resources {
        Ask::Resources
    } else {
        report.ok_or_else(|| CliError::Usage(format!("query needs a report: {}", Ask::names())))?
    };
    let args = QueryArgs { scene, ask, id, at, filter, full, jsonl, fields, compact };
    query::check(&args)?;
    Ok(Command::Query(args))
}

/// Reads the words after `scene`: `info <scene.z3l>` or `diff <a.z3l> <b.z3l>`, with `--compact`.
fn scene_query_args(args: &[String]) -> Result<Command, CliError> {
    let mut words = args.iter();
    let Some(first) = words.next() else {
        return Err(CliError::Usage("`scene` needs `info <scene.z3l>` or `diff <a.z3l> <b.z3l>`".to_owned()));
    };
    if matches!(first.as_str(), "-h" | "--help") {
        return Ok(Command::Help(USAGE));
    }
    let mut compact = false;
    let mut paths: Vec<PathBuf> = Vec::new();
    for word in words {
        match word.as_str() {
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            "--compact" => compact = true,
            other if other.starts_with('-') => {
                return Err(CliError::Usage(format!("`{other}` is not a scene option; run `z3l --help`")));
            }
            other => paths.push(PathBuf::from(other)),
        }
    }
    match first.as_str() {
        "info" => match paths.as_slice() {
            [scene] => Ok(Command::SceneInfo(SceneInfoArgs { scene: scene.clone(), compact })),
            [] => Err(CliError::Usage("`scene info` needs a scene: `z3l scene info <scene.z3l>`".to_owned())),
            _ => Err(CliError::Usage("`scene info` reads one scene".to_owned())),
        },
        "diff" => match paths.as_slice() {
            [first, second] => {
                Ok(Command::SceneDiff(SceneDiffArgs { first: first.clone(), second: second.clone(), compact }))
            }
            _ => Err(CliError::Usage("`scene diff` needs two scenes: `z3l scene diff <a.z3l> <b.z3l>`".to_owned())),
        },
        other => Err(CliError::Usage(format!(
            "`{other}` is not a scene report; name `scene info <scene.z3l>` or `scene diff <a.z3l> <b.z3l>`"
        ))),
    }
}

/// Reads one structural kind word: a node kind of the `nodes` report filter.
fn structural_kind(text: &str) -> Result<StructuralKind, CliError> {
    StructuralKind::parse(text).ok_or_else(|| {
        let words: Vec<&str> = StructuralKind::ALL.iter().map(|kind| kind.word()).collect();
        CliError::Usage(format!("`{text}` is not a node kind; name {}", words.join(", ")))
    })
}

/// Reads one geometry kind word: an object geometry kind of the `nodes` report filter.
fn geometry_kind(text: &str) -> Result<GeometryKind, CliError> {
    GeometryKind::parse(text).ok_or_else(|| {
        let words: Vec<&str> = GeometryKind::ALL.iter().map(|kind| kind.word()).collect();
        CliError::Usage(format!("`{text}` is not a geometry kind; name {}", words.join(", ")))
    })
}

/// Reads a row count for `--limit`.
fn row_limit(text: &str) -> Result<u32, CliError> {
    text.parse::<u32>().map_err(|_| CliError::Usage(format!("`{text}` is not a row limit; it is a whole number")))
}

/// Reads a node id: a non-zero whole number, because zero is the document's "no entity".
fn node_id(text: &str) -> Result<Id, CliError> {
    text.parse::<u64>()
        .ok()
        .and_then(Id::new)
        .ok_or_else(|| CliError::Usage(format!("`{text}` is not a node id; it is one whole number, and zero is no id")))
}

/// Reads a point: three world millimetres, comma separated.
fn point(text: &str) -> Result<[f64; 3], CliError> {
    let mut axes = [0.0; 3];
    let mut count = 0_usize;
    for word in text.split(',') {
        let axis = word.trim().parse::<f64>().ok().filter(|value| value.is_finite()).ok_or_else(|| {
            CliError::Usage(format!("`{word}` is not a coordinate; write `--at x,y,z` in millimetres"))
        })?;
        let Some(slot) = axes.get_mut(count) else {
            return Err(CliError::Usage(format!("`{text}` has more than three coordinates")));
        };
        *slot = axis;
        count = count.saturating_add(1);
    }
    if count != 3 {
        return Err(CliError::Usage(format!("`{text}` needs three coordinates, not {count}")));
    }
    Ok(axes)
}

/// Reads six world millimetres separated by commas: `x0,y0,z0,x1,y1,z1`.
fn bounds_filter(text: &str) -> Result<BoundsFilter, CliError> {
    let values = coordinates(text, 6, "--in-bounds x0,y0,z0,x1,y1,z1")?;
    let Some(min) = values.get(0..3).and_then(|values| <[f64; 3]>::try_from(values).ok()) else {
        return Err(CliError::Usage(format!("`{text}` needs six coordinates")));
    };
    let Some(max) = values.get(3..6).and_then(|values| <[f64; 3]>::try_from(values).ok()) else {
        return Err(CliError::Usage(format!("`{text}` needs six coordinates")));
    };
    if (0..3).any(|axis| min[axis] > max[axis]) {
        return Err(CliError::Usage(format!(
            "`{text}` is not a box: each minimum corner must be at or below its maximum"
        )));
    }
    Ok(BoundsFilter { min, max })
}

/// Reads a point and a radius in world millimetres: `x,y,z,r`.
fn near_filter(text: &str) -> Result<NearFilter, CliError> {
    let values = coordinates(text, 4, "--near x,y,z,r")?;
    let Some(at) = values.get(0..3).and_then(|values| <[f64; 3]>::try_from(values).ok()) else {
        return Err(CliError::Usage(format!("`{text}` needs three coordinates and a radius")));
    };
    let Some(radius) = values.get(3).copied() else {
        return Err(CliError::Usage(format!("`{text}` needs three coordinates and a radius")));
    };
    if radius < 0.0 {
        return Err(CliError::Usage(format!("`{text}` has a negative radius; a radius is zero or more")));
    }
    Ok(NearFilter { at, radius })
}

/// Reads a comma-separated list of finite coordinates.
fn coordinates(text: &str, count: usize, form: &str) -> Result<Vec<f64>, CliError> {
    let mut values = Vec::new();
    for word in text.split(',') {
        let value =
            word.trim().parse::<f64>().ok().filter(|value| value.is_finite()).ok_or_else(|| {
                CliError::Usage(format!("`{word}` is not a coordinate; write `{form}` in millimetres"))
            })?;
        values.push(value);
    }
    if values.len() != count {
        return Err(CliError::Usage(format!("`{text}` needs {count} coordinates, not {}", values.len())));
    }
    Ok(values)
}

/// Reads a comma-separated list of row field names for `--fields`.
fn field_list(text: &str) -> Result<Vec<String>, CliError> {
    let mut fields: Vec<String> = Vec::new();
    for word in text.split(',') {
        let field = word.trim();
        if field.is_empty() {
            return Err(CliError::Usage(format!("`{text}` has an empty field name")));
        }
        if !fields.iter().any(|known| known == field) {
            fields.push(field.to_owned());
        }
    }
    if fields.is_empty() {
        return Err(CliError::Usage("`--fields` names at least one field".to_owned()));
    }
    Ok(fields)
}

/// Reads the scene and writes the package, returning one line per written table.
///
/// The catalogue is the one a new session starts from: the scene file does not carry it
/// (`docs/domain/scene-file.md`), and the package embeds the materials the order refers to, so a
/// headless run must open the same default catalogue the editor would. The scene file's own name and
/// revision are recorded in the manifest, which is how a reader ties a package to its document.
pub fn export(args: &ExportArgs) -> Result<Vec<String>, CliError> {
    let scene = SceneFile::read(&args.scene).map_err(CliError::Scene)?;
    let catalog = crate::scene_build::default_catalog().map_err(CliError::Catalog)?;
    let timestamp = if args.timestamp { Some(now_timestamp().map_err(CliError::Export)?) } else { None };
    let options = ExportOptions {
        timestamp,
        price_max_age_days: args.price_max_age_days,
        document: DocumentMeta {
            file: args.scene.file_name().map(|name| name.to_string_lossy().into_owned()),
            revision: scene.document().revision().get(),
            hash: None,
        },
        order: None,
    };
    let package = OrderPackage::build(scene.document(), &catalog, options).map_err(CliError::Export)?;
    let mut lines = Vec::new();
    match args.format {
        Format::Bundle => {
            package.write_dir(&args.out).map_err(CliError::Export)?;
            lines.push(format!("wrote {}/manifest.json", args.out.display()));
            for table in package.tables() {
                lines.push(format!("{:<11} {:>4} rows  {}", table.spec().name, table.rows().len(), table.spec().file));
            }
        }
        Format::Single => {
            package.write_single(&args.out).map_err(CliError::Export)?;
            lines.push(format!("wrote {}", args.out.display()));
            for table in package.tables() {
                lines.push(format!("{:<11} {:>4} rows", table.spec().name, table.rows().len()));
            }
        }
    }
    Ok(lines)
}

/// Performs a parsed command, writes its report and returns the exit code the process leaves with.
///
/// `None` means the command asks for the editor: the caller opens the window. A write that fails —
/// a closed pipe under `| head` — is a failed run, never a panic.
pub fn run(command: &Command) -> Option<i32> {
    match command {
        Command::Window => None,
        Command::Scene(_) => None,
        Command::Catalogue(_) => None,
        Command::CatalogueRecord(args) => Some(match catalogue::perform(args) {
            Ok(report) => print_stdout(&(report + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::Help(text) => Some(print_stdout(text)),
        Command::Version => Some(print_stdout(&(build_info::line() + "\n"))),
        Command::Export(args) => Some(match export(args) {
            Ok(lines) => print_stdout(&(lines.join("\n") + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::ExportMesh(args) => Some(match mesh_export::perform(args) {
            Ok(lines) => print_stdout(&(lines.join("\n") + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::Guide => Some(print_stdout(&(guide::report() + "\n"))),
        Command::Knowledge { topic } => Some(match knowledge::report(topic.as_deref()) {
            Ok(report) => print_stdout(&(report + "\n")),
            Err(sentence) => fail(&CliError::Knowledge(sentence), EXIT_FAILED),
        }),
        Command::Commands { json, examples } => Some(print_stdout(&(commands::report(*json, *examples) + "\n"))),
        Command::One { id, example } => Some(match commands::one(id, *example) {
            Ok(report) => print_stdout(&(report + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::Run(args) => Some(match recipe::perform(args) {
            Ok(lines) => print_stdout(&(lines.join("\n") + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::Validate(args) => Some(match validate::perform(args) {
            Ok(outcome) => {
                let code = if outcome.failed { EXIT_FAILED } else { EXIT_OK };
                let written = if outcome.failed && !outcome.json {
                    print_stderr(&outcome.text)
                } else {
                    print_stdout(&(outcome.text + "\n"))
                };
                if written == EXIT_OK { code } else { written }
            }
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::Render(args) => Some(match render::perform(args) {
            Ok(lines) => print_stdout(&(lines.join("\n") + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::RenderBatch(args) => Some(match render::perform_batch(args) {
            Ok(lines) => print_stdout(&(lines.join("\n") + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::RenderInfo(path) => Some(match render::info(path) {
            Ok(lines) => print_stdout(&(lines.join("\n") + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::Viewport(args) => Some(match viewport::perform(args) {
            Ok(lines) => print_stdout(&(lines.join("\n") + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::Query(args) => Some(match query::report(args) {
            Ok(report) => print_stdout(&(report + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::SceneInfo(args) => Some(match query::scene_info(args) {
            Ok(report) => print_stdout(&(report + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::SceneDiff(args) => Some(match query::scene_diff(args) {
            Ok(report) => print_stdout(&(report + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::Materials(args) => Some(match query::materials(args) {
            Ok(report) => print_stdout(&(report + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::Assets(args) => Some(match assets::perform(args) {
            Ok(report) => print_stdout(&(report + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::MaterialSet(args) => Some(match material::set(args) {
            Ok(report) => print_stdout(&(report + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::MaterialPreview(args) => Some(match material::preview(args) {
            Ok(report) => print_stdout(&(report + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::MaterialOp(request) => Some(match material::operate(request) {
            Ok(report) => print_stdout(&(report + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::Inspect(args) => Some(match inspect::report(args) {
            Ok(report) => print_stdout(&(report + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::Assistant(args) => Some(match assistant::perform(args) {
            Ok(report) => print_stdout(&(report + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::Mcp(args) => Some(match served::perform(args) {
            Ok(()) => EXIT_OK,
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::McpBridge => Some(match served::bridge() {
            Ok(()) => EXIT_OK,
            Err(error) => fail(&error, EXIT_FAILED),
        }),
    }
}

/// Prints one sentence about a failed run and returns the code to leave with.
pub fn fail(error: &CliError, code: i32) -> i32 {
    let mut stream = std::io::stderr().lock();
    let _ = writeln!(stream, "z3l: {error}");
    code
}

/// Writes a report and returns the exit code the write earned.
fn print_stdout(text: &str) -> i32 {
    let mut stream = std::io::stdout().lock();
    match stream.write_all(text.as_bytes()).and_then(|()| stream.flush()) {
        Ok(()) => EXIT_OK,
        Err(_) => EXIT_FAILED,
    }
}

/// Writes a failure report to standard error and returns the exit code the write earned.
fn print_stderr(text: &str) -> i32 {
    let mut stream = std::io::stderr().lock();
    match stream.write_all(text.as_bytes()).and_then(|()| stream.write_all(b"\n")).and_then(|()| stream.flush()) {
        Ok(()) => EXIT_OK,
        Err(_) => EXIT_FAILED,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::path::Path;

    use model::{PanelNominalSize, Placement, Project};
    use serde_json::{Value, json};
    use testkit::{millimetres, sample_material_id, sample_product_project, scratch_dir};

    use super::*;

    /// The words a test passes, without the program name.
    fn words(line: &[&str]) -> Vec<String> {
        line.iter().map(|word| (*word).to_owned()).collect()
    }

    /// Writes the fixture scene and returns its path inside a fresh scratch directory.
    fn saved_scene(directory: &Path) -> PathBuf {
        let (mut project, product) = sample_product_project();
        add_side(&mut project, product);
        let path = directory.join("cabinet.z3l");
        SceneFile::new(project).write(&path).expect("the fixture scene is saved");
        path
    }

    /// The revision the scene file holds, read the way the door reads it.
    fn args_product_revision(path: &Path) -> u64 {
        SceneFile::read(path).expect("the saved scene reads").into_document().revision().get()
    }

    /// One panel under the product, so at least one table has a record that came from the document.
    fn add_side(project: &mut Project, product: model::Id) {
        let size = PanelNominalSize::new(millimetres(700), millimetres(500)).expect("a valid size");
        project
            .add_panel(product, "Side", size, Some(sample_material_id()), millimetres(18), Placement::IDENTITY)
            .expect("the side is added");
    }

    #[test]
    fn an_inspect_line_prints_what_the_rules_prove() {
        let directory = scratch_dir("j9-inspect");
        let scene = saved_scene(&directory);
        let command = parse(&words(&["inspect", &scene.display().to_string()])).expect("the line parses");
        let Command::Inspect(args) = command else {
            panic!("the line names an inspection");
        };
        let report: Value =
            serde_json::from_str(&inspect::report(&args).expect("the rules run")).expect("one JSON value");
        let findings = report["findings"].as_array().expect("the report holds a list");
        assert!(
            findings.iter().any(|finding| finding["code"] == json!("envelope_out")),
            "the fixture's 700 mm panel leaves the 600 mm envelope: {report}"
        );
        assert!(findings.iter().all(|finding| finding["nodes"].as_array().is_some_and(|nodes| !nodes.is_empty())));
        assert_eq!(
            report["document"]["revision"],
            json!(args_product_revision(&scene)),
            "the report names the revision it read"
        );
    }

    #[test]
    fn a_bundle_is_written_from_a_saved_scene_without_a_window() {
        let directory = scratch_dir("k3-bundle");
        let scene = saved_scene(&directory);
        let out = directory.join("package");
        let command = parse(&words(&[
            "export",
            &scene.display().to_string(),
            "--out",
            &out.display().to_string(),
            "--format",
            "bundle",
            "--no-timestamp",
        ]))
        .expect("the line parses");
        let Command::Export(args) = command else {
            panic!("the line names an export");
        };
        let lines = export(&args).expect("the package is written");

        let manifest = read_json(&out.join("manifest.json"));
        assert_eq!(manifest["format"], "furniture.order");
        assert_eq!(manifest["document"]["file"], "cabinet.z3l");
        assert!(manifest["exported_at"].is_null(), "`--no-timestamp` leaves the export time out");
        let tables = manifest["tables"].as_array().expect("the manifest declares its tables");
        assert_eq!(lines.len(), tables.len() + 1, "one line names the package, one per table");

        let parts = manifest["counts"]["parts"].as_u64().expect("parts are counted");
        assert_eq!(parts, 3, "the sample's shelf and front plus the panel the fixture added are three parts");
        let rows = read_text(&out.join("parts.jsonl"));
        assert_eq!(rows.lines().count() as u64, parts, "the table holds one record per count");
        assert!(rows.contains("\"length_um\":700000"), "the part carries its measured size: {rows}");
    }

    #[test]
    fn the_single_form_is_one_file_that_names_every_table() {
        let directory = scratch_dir("k3-single");
        let scene = saved_scene(&directory);
        let out = directory.join("package.json");
        let command = parse(&words(&[
            "export",
            &scene.display().to_string(),
            "--out",
            &out.display().to_string(),
            "--format",
            "single",
            "--no-timestamp",
        ]))
        .expect("the line parses");
        let Command::Export(args) = command else {
            panic!("the line names an export");
        };
        let lines = export(&args).expect("the package is written");
        let package = read_json(&out);
        assert_eq!(package["manifest"]["format"], "furniture.order");
        assert!(lines.iter().any(|line| line.starts_with("parts")), "a line per table: {lines:?}");
        let tables = package["tables"].as_object().expect("the single file carries every table");
        assert_eq!(tables.len(), package["manifest"]["tables"].as_array().expect("declared").len());
        assert_eq!(lines.len(), tables.len() + 1);
    }

    #[test]
    fn the_export_time_is_written_unless_it_is_refused() {
        let directory = scratch_dir("k3-clock");
        let scene = saved_scene(&directory);
        let command = parse(&words(&[
            "export",
            &scene.display().to_string(),
            "--out",
            &directory.join("package").display().to_string(),
        ]))
        .expect("the line parses");
        let Command::Export(args) = command else {
            panic!("the line names an export");
        };
        export(&args).expect("the package is written");
        let manifest = read_json(&directory.join("package/manifest.json"));
        let exported_at = manifest["exported_at"].as_str().expect("the default manifest carries its time");
        assert!(exported_at.ends_with('Z') && exported_at.contains('T'), "the time is RFC 3339: {exported_at}");
    }

    #[test]
    fn a_price_age_flag_is_days_and_a_name_that_is_not_one_is_refused() {
        // O8: the age past which a price is stale is data a caller supplies, never a number in the
        // export itself; the package then judges every price against its own export time.
        let command =
            parse(&words(&["export", "scene.z3l", "--out", "out", "--price-max-age", "180"])).expect("the line parses");
        let Command::Export(args) = command else {
            panic!("the line names an export");
        };
        assert_eq!(args.price_max_age_days, Some(180));
        let error =
            parse(&words(&["export", "scene.z3l", "--out", "out", "--price-max-age", "half"])).expect_err("not days");
        assert!(error.to_string().contains("not a number of days"), "{error}");
    }

    #[test]
    fn the_catalogue_application_takes_one_folder_or_the_one_the_editor_watches() {
        // O6: the window that edits a package is a mode of this binary, and the folder is its one
        // argument — no folder means the catalogue the editor itself reads.
        assert_eq!(parse(&words(&["catalogue"])).expect("no folder"), Command::Catalogue(None));
        let named = parse(&words(&["catalogue", "/tmp/workshop"])).expect("a folder");
        assert_eq!(named, Command::Catalogue(Some(PathBuf::from("/tmp/workshop"))));
        let error = parse(&words(&["catalogue", "one", "two"])).expect_err("one folder at a time");
        assert!(error.to_string().contains("one folder"), "{error}");
        assert!(run(&named).is_none(), "the command asks for a window, so nothing is printed");
    }

    #[test]
    fn an_unknown_format_is_refused_by_name() {
        let error =
            parse(&words(&["export", "scene.z3l", "--out", "out", "--format", "csv"])).expect_err("csv is not a form");
        let message = error.to_string();
        assert!(message.contains("csv"), "the message quotes the value: {message}");
        assert!(message.contains("bundle") && message.contains("single"), "and names both forms: {message}");
    }

    #[test]
    fn a_missing_scene_or_out_is_a_sentence_not_a_guess() {
        for line in [&["export"][..], &["export", "scene.z3l"][..]] {
            let error = parse(&words(line)).expect_err("the line is incomplete");
            assert!(error.to_string().starts_with("export needs"), "{error}");
        }
        let error = parse(&words(&["export", "scene.z3l", "--out"])).expect_err("`--out` has no value");
        assert!(error.to_string().contains("needs a value"), "{error}");
    }

    #[test]
    fn an_unreadable_scene_and_an_unknown_command_are_readable_errors() {
        let directory = scratch_dir("k3-errors");
        let command = parse(&words(&[
            "export",
            &directory.join("absent.z3l").display().to_string(),
            "--out",
            &directory.join("out").display().to_string(),
        ]))
        .expect("the line parses");
        let Command::Export(args) = command else {
            panic!("the line names an export");
        };
        let message = export(&args).expect_err("the scene does not exist").to_string();
        assert!(message.contains("cannot read"), "the scene error says what failed: {message}");
        assert!(message.contains("absent.z3l"), "and which file: {message}");

        let message = parse(&words(&["expotr"])).expect_err("a typo is not a command").to_string();
        assert!(message.contains("expotr") && message.contains("--help"), "{message}");
    }

    #[test]
    fn no_words_asks_for_the_window_and_help_prints_the_flags() {
        assert_eq!(parse(&[]).expect("an empty list asks for the window"), Command::Window);
        assert_eq!(parse(&words(&["-psn_0_12345"])).expect("a Finder launch asks for the window"), Command::Window);
        assert_eq!(parse(&words(&["--help"])).expect("help is a command"), Command::Help(USAGE));
        assert_eq!(parse(&words(&["export", "--help"])).expect("the subcommand has help"), Command::Help(USAGE));
        for flag in [
            "--out",
            "--format",
            "--no-timestamp",
            "bundle|single",
            "--json",
            "--commands",
            "--product",
            "--dry-run",
            "--id",
            "--at",
            "--resources",
            "--kind",
            "--geometry",
            "--group",
            "--missing-material",
            "--limit",
            "--under",
            "--in-bounds",
            "--near",
            "--full",
            "--jsonl",
            "--fields",
            "--compact",
            "--library",
            "--name",
            "--short",
            "--upgrade",
            "materials [--library",
            "--only",
            "--hide",
            "--crop",
            "--region",
            "--sweep",
            "--manifest",
            "render-batch",
            "render-info",
            "tree|nodes|node|box|bounds|parts|diagnostics|niche|materials|render_materials",
            "scene info",
            "scene diff",
            "--version",
        ] {
            assert!(USAGE.contains(flag), "the help names `{flag}`: {USAGE}");
        }
        assert_eq!(run(&Command::Window), None, "only the window command asks the caller to open one");
    }

    #[test]
    fn render_info_reads_one_picture_and_refuses_another_word_or_a_flag() {
        assert_eq!(
            parse(&words(&["render-info", "plate.png"])).expect("render-info parses"),
            Command::RenderInfo(PathBuf::from("plate.png"))
        );
        assert_eq!(parse(&words(&["render-info", "--help"])).expect("help"), Command::Help(USAGE));
        for line in [
            &["render-info"][..],
            &["render-info", "a.png", "b.png"][..],
            &["render-info", "a.png", "--out", "b.png"][..],
        ] {
            let error = parse(&words(line)).expect_err("a bad render-info line is refused by name");
            assert!(
                error.to_string().contains("render-info") || error.to_string().starts_with("`--out`"),
                "{line:?}: {error}"
            );
        }
    }

    #[test]
    fn the_build_names_itself_on_request() {
        for flag in ["-V", "--version", "version"] {
            assert_eq!(parse(&words(&[flag])).expect("the build names itself"), Command::Version, "`{flag}`");
        }
        assert_eq!(run(&Command::Version), Some(EXIT_OK), "naming the build is a command that did its job");
    }

    #[test]
    fn validate_eval_and_the_geometry_flags_parse() {
        assert_eq!(
            parse(&words(&["validate", "scene.z3l", "--json"])).expect("validate parses"),
            Command::Validate(ValidateArgs { scene: PathBuf::from("scene.z3l"), json: true })
        );
        assert_eq!(
            parse(&words(&["eval", "scene.z3l"])).expect("eval is the same command"),
            Command::Validate(ValidateArgs { scene: PathBuf::from("scene.z3l"), json: false })
        );
        let run = parse(&words(&["run", "scene.z3l", "--commands", "recipe.jsonl", "--no-check"])).expect("run parses");
        let Command::Run(args) = run else { panic!("the line names a run") };
        assert!(!args.check_geometry, "--no-check switches the geometry check off");
        let by_default =
            parse(&words(&["run", "scene.z3l", "--commands", "recipe.jsonl"])).expect("run parses without flags");
        let Command::Run(args) = by_default else { panic!("the line names a run") };
        assert!(args.check_geometry, "run checks geometry by default");
        let inspect = parse(&words(&["inspect", "scene.z3l", "--geometry"])).expect("inspect --geometry parses");
        let Command::Inspect(args) = inspect else { panic!("the line names an inspect") };
        assert!(args.geometry);
        let error = parse(&words(&["validate"])).expect_err("validate needs a scene");
        assert!(error.to_string().contains("scene.z3l"), "{error}");
    }

    #[test]
    fn the_headless_commands_read_their_own_flags() {
        assert_eq!(parse(&words(&["commands"])).expect("no flag"), Command::Commands { json: false, examples: false });
        assert_eq!(
            parse(&words(&["commands", "--json"])).expect("`--json`"),
            Command::Commands { json: true, examples: false }
        );
        assert_eq!(
            parse(&words(&["commands", "--examples"])).expect("`--examples`"),
            Command::Commands { json: false, examples: true }
        );
        assert_eq!(
            parse(&words(&["command", "node.placement.set", "--example"])).expect("one command's example"),
            Command::One { id: "node.placement.set".to_owned(), example: true }
        );
        assert_eq!(
            parse(&words(&["command", "node.placement.set"])).expect("one command's schema"),
            Command::One { id: "node.placement.set".to_owned(), example: false }
        );
        for (line, expected) in [
            (vec!["command"], "command needs an id"),
            (vec!["command", "a", "b"], "reads one command id"),
            (vec!["command", "a", "--bogus"], "not an option of `command`"),
        ] {
            let error = parse(&words(&line)).expect_err("a broken command line is refused");
            assert!(error.to_string().contains(expected), "`{expected}` is missing from: {error}");
        }
        let error = parse(&words(&["commands", "--yaml"])).expect_err("there is no such flag");
        assert!(error.to_string().contains("--yaml"), "{error}");

        let run = parse(&words(&[
            "run",
            "scene.z3l",
            "--commands",
            "recipe.jsonl",
            "--out",
            "built.z3l",
            "--product",
            "5",
            "--dry-run",
        ]))
        .expect("every run flag at once");
        assert_eq!(
            run,
            Command::Run(RunArgs {
                scene: PathBuf::from("scene.z3l"),
                commands: PathBuf::from("recipe.jsonl"),
                out: Some(PathBuf::from("built.z3l")),
                product: model::Id::new(5),
                dry_run: true,
                check_geometry: true,
            })
        );

        let query = parse(&words(&["query", "scene.z3l", "niche", "--at", "1.5,-2,3"])).expect("a niche");
        assert_eq!(
            query,
            Command::Query(QueryArgs {
                scene: Some(PathBuf::from("scene.z3l")),
                ask: Ask::Question("niche"),
                id: None,
                at: Some([1.5, -2.0, 3.0]),
                filter: NodeFilter::default(),
                full: false,
                jsonl: false,
                fields: None,
                compact: false,
            })
        );
        assert_eq!(
            parse(&words(&["query", "--resources"])).expect("the resource table"),
            Command::Query(QueryArgs {
                scene: None,
                ask: Ask::Resources,
                id: None,
                at: None,
                filter: NodeFilter::default(),
                full: false,
                jsonl: false,
                fields: None,
                compact: false,
            })
        );

        let materials =
            parse(&words(&["materials", "--library", "workspace", "--name", "oak", "--id", "7", "--short"]))
                .expect("the materials flags");
        assert_eq!(
            materials,
            Command::Materials(MaterialsArgs {
                library: Some(MaterialLibrary::Workspace),
                name: Some("oak".to_owned()),
                id: Some(7),
                short: true,
                upgrade: false,
            })
        );
        assert_eq!(
            parse(&words(&["materials", "--upgrade"])).expect("the upgrade flag"),
            Command::Materials(MaterialsArgs { upgrade: true, ..MaterialsArgs::default() })
        );
        let error = parse(&words(&["materials", "--upgrade", "--short"])).expect_err("--upgrade writes the file");
        assert!(error.to_string().contains("--upgrade"), "{error}");
        assert_eq!(parse(&words(&["materials"])).expect("no flag"), Command::Materials(MaterialsArgs::default()));
        for (line, expected) in [
            (vec!["materials", "--library", "nowhere"], "not a material library"),
            (vec!["materials", "--id", "many"], "not a material id"),
            (vec!["materials", "--bogus"], "not a materials option"),
        ] {
            let error = parse(&words(&line)).expect_err("the flag is refused");
            assert!(error.to_string().contains(expected), "`{expected}` is missing from: {error}");
        }
    }

    #[test]
    fn materials_set_and_preview_read_their_ids_channels_and_output() {
        let set = parse(&words(&[
            "materials",
            "set",
            "7",
            "--roughness",
            "0.35",
            "--coat",
            "0.8",
            "--finish",
            "50",
            "--fibre-axis",
            "height",
            "--colour",
            "0.5,0.4,0.3",
            "--dry-run",
        ]))
        .expect("the set line parses");
        let Command::MaterialSet(args) = set else { panic!("the line names a material set") };
        assert_eq!(args.id, 7);
        assert!(args.dry_run);
        assert_eq!(args.edit.roughness, Some(0.35));
        assert_eq!(args.edit.coat_weight, Some(0.8));
        assert_eq!(args.edit.coat_gloss, Some(50.0));
        assert_eq!(args.edit.colour, Some([0.5, 0.4, 0.3]));
        assert_eq!(args.edit.fibre_axis, Some(materials::FibreAxis::Height));

        let preview =
            parse(&words(&["materials", "preview", "7", "--out", "look.png", "--size", "120x90", "--samples", "4"]))
                .expect("the preview line parses");
        assert_eq!(
            preview,
            Command::MaterialPreview(MaterialPreviewArgs {
                id: 7,
                out: PathBuf::from("look.png"),
                width: 120,
                height: 90,
                samples: 4,
            })
        );
        let defaults =
            parse(&words(&["materials", "preview", "7", "--out", "look.png"])).expect("the preview defaults parse");
        let Command::MaterialPreview(defaults) = defaults else { panic!("the line names a material preview") };
        assert_eq!((defaults.width, defaults.height), material::PREVIEW_SIZE);
        assert_eq!(defaults.samples, material::PREVIEW_SAMPLES);
        for (line, expected) in [
            (vec!["materials", "set"], "needs a material id"),
            (vec!["materials", "set", "7"], "at least one channel"),
            (vec!["materials", "set", "many", "--roughness", "0.5"], "not a material id"),
            (vec!["materials", "set", "7", "--roughness", "dark"], "takes a number"),
            (vec!["materials", "set", "7", "--colour", "1,2"], "three numbers"),
            (vec!["materials", "set", "7", "--fibre-axis", "diagonal"], "fibre axis"),
            (vec!["materials", "set", "7", "--bogus"], "not an option of `materials set`"),
            (vec!["materials", "preview", "7"], "needs `--out"),
            (vec!["materials", "preview", "many", "--out", "x.png"], "not a material id"),
            (vec!["materials", "preview", "7", "--out", "x.png", "--samples", "many"], "sample count"),
        ] {
            let error = parse(&words(&line)).expect_err("the line is refused");
            assert!(error.to_string().contains(expected), "`{expected}` is missing from: {error}");
        }
    }

    #[test]
    fn query_reads_the_new_row_and_filter_flags() {
        let command = parse(&words(&[
            "query",
            "scene.z3l",
            "nodes",
            "--under",
            "5",
            "--in-bounds",
            "0,0,0,10,20,30",
            "--near",
            "1,2,3,4",
            "--jsonl",
            "--fields",
            "id,name",
            "--compact",
        ]))
        .expect("the new query flags parse");
        let Command::Query(args) = command else { panic!("the line names a query") };
        assert_eq!(args.filter.under, model::Id::new(5));
        assert_eq!(args.filter.in_bounds.expect("a box").max, [10.0, 20.0, 30.0]);
        assert_eq!(args.filter.near.expect("a point").radius, 4.0);
        assert!(args.jsonl && args.compact);
        assert_eq!(args.fields.as_deref(), Some(&["id".to_owned(), "name".to_owned()][..]));
        let node = parse(&words(&["query", "scene.z3l", "node", "--id", "5", "--full", "--fields", "id,name"]))
            .expect("the node line parses");
        let Command::Query(args) = node else { panic!("the line names a query") };
        assert!(args.full);
        assert_eq!(args.fields.as_deref(), Some(&["id".to_owned(), "name".to_owned()][..]));
        for (line, expected) in [
            (vec!["query", "scene.z3l", "nodes", "--under", "many"], "not a node id"),
            (vec!["query", "scene.z3l", "nodes", "--in-bounds", "1,2,3,4,5"], "needs 6 coordinates"),
            (vec!["query", "scene.z3l", "nodes", "--in-bounds", "0,0,0,1,1,1,1"], "needs 6 coordinates"),
            (vec!["query", "scene.z3l", "nodes", "--near", "1,2,3"], "needs 4 coordinates"),
            (vec!["query", "scene.z3l", "nodes", "--near", "1,2,3,-1"], "negative radius"),
            (vec!["query", "scene.z3l", "nodes", "--fields", "id,"], "empty field name"),
            (vec!["query", "scene.z3l", "nodes", "--fields", "id", "--id", "2"], "takes a filter"),
        ] {
            let error = parse(&words(&line)).expect_err("the flag is refused");
            assert!(error.to_string().contains(expected), "`{expected}` is missing from: {error}");
        }
    }

    #[test]
    fn scene_info_and_diff_read_their_scenes_and_refuse_bad_lines() {
        assert_eq!(
            parse(&words(&["scene", "info", "a.z3l"])).expect("scene info parses"),
            Command::SceneInfo(SceneInfoArgs { scene: PathBuf::from("a.z3l"), compact: false })
        );
        assert_eq!(
            parse(&words(&["scene", "info", "a.z3l", "--compact"])).expect("scene info --compact parses"),
            Command::SceneInfo(SceneInfoArgs { scene: PathBuf::from("a.z3l"), compact: true })
        );
        assert_eq!(
            parse(&words(&["scene", "diff", "a.z3l", "b.z3l"])).expect("scene diff parses"),
            Command::SceneDiff(SceneDiffArgs {
                first: PathBuf::from("a.z3l"),
                second: PathBuf::from("b.z3l"),
                compact: false,
            })
        );
        for (line, expected) in [
            (vec!["scene"], "info <scene.z3l>"),
            (vec!["scene", "info"], "needs a scene"),
            (vec!["scene", "info", "a.z3l", "b.z3l"], "reads one scene"),
            (vec!["scene", "diff", "a.z3l"], "needs two scenes"),
            (vec!["scene", "report", "a.z3l"], "not a scene report"),
            (vec!["scene", "info", "a.z3l", "--x"], "not a scene option"),
        ] {
            let error = parse(&words(&line)).expect_err("the line is refused");
            assert!(error.to_string().contains(expected), "`{expected}` is missing from: {error}");
        }
    }

    #[test]
    fn a_look_is_read_from_the_render_flags_and_refused_by_name() {
        // Y22: every look number has a flag, the defaults are neutral and a value outside its bound
        // is refused by name before any scene is read.
        let defaults = parse(&words(&["render", "scene.z3l", "--out", "plate.png"])).expect("a render");
        let Command::Render(defaults) = defaults else { panic!("a render") };
        assert!(!defaults.neural_denoise, "the learned filter starts off");
        let learned = parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--neural-denoise"]))
            .expect("a render with the learned filter");
        let Command::Render(learned) = learned else { panic!("a render") };
        assert!(learned.neural_denoise, "the flag turns the learned filter on");
        assert_eq!(defaults.look, Look::new(), "a render with no look named keeps today's picture");
        let graded = parse(&words(&[
            "render",
            "scene.z3l",
            "--out",
            "plate.png",
            "--look-curve",
            "agx",
            "--temperature",
            "9000",
            "--tint",
            "20",
            "--glare",
            "35",
            "--glare-threshold",
            "2.5",
            "--glare-radius",
            "24",
            "--contrast",
            "120",
            "--saturation",
            "140",
            "--vignette",
            "30",
            "--aberration",
            "15",
        ]))
        .expect("every look flag at once");
        let Command::Render(graded) = graded else { panic!("a render") };
        assert_eq!(graded.look.curve(), r#final::Curve::Agx);
        assert_eq!(graded.look.temperature(), 9000.0);
        assert_eq!(graded.look.tint(), 20.0);
        assert_eq!(graded.look.bloom(), 35.0);
        assert_eq!(graded.look.bloom_threshold(), 2.5);
        assert_eq!(graded.look.bloom_radius(), 24.0);
        assert_eq!(graded.look.contrast(), 120.0);
        assert_eq!(graded.look.saturation(), 140.0);
        assert_eq!(graded.look.vignette(), 30.0);
        assert_eq!(graded.look.aberration(), 15.0);
        for (flag, hostile, field) in [
            ("--temperature", "100", "temperature"),
            ("--tint", "500", "tint"),
            ("--glare", "101", "bloom"),
            ("--glare-radius", "0", "bloom radius"),
            ("--contrast", "500", "contrast"),
            ("--saturation", "-1", "saturation"),
            ("--vignette", "101", "vignette"),
            ("--aberration", "101", "aberration"),
        ] {
            let error = parse(&words(&["render", "scene.z3l", "--out", "plate.png", flag, hostile]))
                .expect_err("a hostile look number is refused");
            assert!(error.to_string().contains(field), "{flag} {hostile}: {error}");
        }
        let curve = parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--look-curve", "raw"]))
            .expect_err("an unknown curve is refused");
        assert!(curve.to_string().contains("filmic"), "{curve}");
        // render-batch reads the same flags into its base variant.
        let batch = parse(&words(&[
            "render-batch",
            "scene.z3l",
            "--out",
            "out",
            "--sweep",
            "samples=1,2",
            "--look-curve",
            "agx",
            "--vignette",
            "40",
        ]))
        .expect("a batch");
        let Command::RenderBatch(batch) = batch else { panic!("a batch") };
        assert_eq!(batch.look.curve(), r#final::Curve::Agx);
        assert_eq!(batch.look.vignette(), 40.0);
    }

    #[test]
    fn the_photon_map_switch_count_and_resolution_are_read_and_bounded() {
        let defaults = parse(&words(&["render", "scene.z3l", "--out", "plate.png"])).expect("a render");
        let Command::Render(defaults) = defaults else { panic!("a render") };
        assert!(!defaults.photon_map, "the photon map starts off");
        assert_eq!(defaults.photon_count, r#final::DEFAULT_PHOTON_COUNT);
        assert_eq!(defaults.photon_resolution, r#final::DEFAULT_PHOTON_RESOLUTION);
        let named = parse(&words(&[
            "render",
            "scene.z3l",
            "--out",
            "plate.png",
            "--photon-map",
            "--photon-count",
            "65536",
            "--photon-resolution",
            "24",
        ]))
        .expect("a named render");
        let Command::Render(named) = named else { panic!("a render") };
        assert!(named.photon_map);
        assert_eq!(named.photon_count, 65_536);
        assert_eq!(named.photon_resolution, 24);
        let batch = parse(&words(&[
            "render-batch",
            "scene.z3l",
            "--out",
            "out",
            "--sweep",
            "samples=1,2",
            "--photon-map",
            "--photon-count",
            "4096",
            "--photon-resolution",
            "8",
        ]))
        .expect("a batch");
        let Command::RenderBatch(batch) = batch else { panic!("a batch") };
        assert!(batch.photon_map);
        assert_eq!(batch.photon_count, 4096);
        assert_eq!(batch.photon_resolution, 8);
        for hostile in ["0", "1023", "1048577", "many"] {
            let error = parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--photon-count", hostile]))
                .expect_err("a photon count out of range is refused");
            assert!(error.to_string().contains("photon"), "{hostile}: {error}");
        }
        for hostile in ["0", "3", "33", "many"] {
            let error = parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--photon-resolution", hostile]))
                .expect_err("a photon resolution out of range is refused");
            assert!(error.to_string().contains("photon"), "{hostile}: {error}");
        }
    }

    #[test]
    fn the_reservoir_switch_and_light_count_are_read_and_bounded() {
        let defaults = parse(&words(&["render", "scene.z3l", "--out", "plate.png"])).expect("a render");
        let Command::Render(defaults) = defaults else { panic!("a render") };
        assert!(!defaults.reservoir, "the reservoir starts off");
        assert_eq!(defaults.reservoir_lights, r#final::DEFAULT_RESERVOIR_LIGHTS);
        let named =
            parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--reservoir", "--reservoir-lights", "4"]))
                .expect("a named render");
        let Command::Render(named) = named else { panic!("a render") };
        assert!(named.reservoir);
        assert_eq!(named.reservoir_lights, 4);
        let batch = parse(&words(&[
            "render-batch",
            "scene.z3l",
            "--out",
            "out",
            "--sweep",
            "samples=1,2",
            "--reservoir",
            "--reservoir-lights",
            "2",
        ]))
        .expect("a batch");
        let Command::RenderBatch(batch) = batch else { panic!("a batch") };
        assert!(batch.reservoir);
        assert_eq!(batch.reservoir_lights, 2);
        for hostile in ["0", "17", "many"] {
            let error = parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--reservoir-lights", hostile]))
                .expect_err("a hostile light count is refused");
            assert!(error.to_string().contains("light"), "{hostile}: {error}");
        }
    }

    #[test]
    fn bounces_and_a_sample_clamp_are_read_and_refused_out_of_range() {
        let defaults = parse(&words(&["render", "scene.z3l", "--out", "plate.png"])).expect("a render");
        let Command::Render(defaults) = defaults else { panic!("a render") };
        assert_eq!(defaults.bounces, r#final::DEFAULT_BOUNCES);
        assert_eq!(defaults.diffuse_bounces, r#final::DEFAULT_DIFFUSE_BOUNCES);
        assert_eq!(defaults.glossy_bounces, r#final::DEFAULT_GLOSSY_BOUNCES);
        assert_eq!(defaults.transmission_bounces, r#final::DEFAULT_TRANSMISSION_BOUNCES);
        assert_eq!(defaults.clamp, 0.0);
        assert_eq!(defaults.indirect_clamp, r#final::DEFAULT_INDIRECT_CLAMP);
        let named = parse(&words(&[
            "render",
            "scene.z3l",
            "--out",
            "plate.png",
            "--bounces",
            "7",
            "--diffuse-bounces",
            "4",
            "--glossy-bounces",
            "6",
            "--transmission-bounces",
            "9",
            "--clamp",
            "12.5",
            "--indirect-clamp",
            "8",
        ]))
        .expect("a named render");
        let Command::Render(named) = named else { panic!("a render") };
        assert_eq!(named.bounces, 7);
        assert_eq!(named.diffuse_bounces, 4);
        assert_eq!(named.glossy_bounces, 6);
        assert_eq!(named.transmission_bounces, 9);
        assert_eq!(named.clamp, 12.5);
        assert_eq!(named.indirect_clamp, 8.0);
        let batch =
            parse(&words(&["render-batch", "scene.z3l", "--out", "out", "--sweep", "bounces=4,8", "--clamp", "25"]))
                .expect("a batch");
        let Command::RenderBatch(batch) = batch else { panic!("a batch") };
        assert_eq!(batch.bounces, r#final::DEFAULT_BOUNCES);
        assert_eq!(batch.clamp, 25.0);
        assert_eq!(batch.indirect_clamp, r#final::DEFAULT_INDIRECT_CLAMP);
        assert_eq!(batch.sweeps[0].key, "bounces");
        for hostile in ["0", "2049", "many"] {
            let error = parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--bounces", hostile]))
                .expect_err("a bounce count out of range is refused");
            assert!(error.to_string().contains("bounce"), "{hostile}: {error}");
        }
        for hostile in ["-1", "1000001", "many", "NaN"] {
            let error = parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--clamp", hostile]))
                .expect_err("a sample clamp out of range is refused");
            assert!(error.to_string().contains("clamp"), "{hostile}: {error}");
            let error = parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--indirect-clamp", hostile]))
                .expect_err("an indirect clamp out of range is refused");
            assert!(error.to_string().contains("indirect clamp"), "{hostile}: {error}");
        }
    }

    #[test]
    fn a_time_budget_is_read_in_seconds_and_refused_out_of_range() {
        // Y21: zero by default, a bounded number of seconds from the line, and the same flag on
        // render-batch; a hostile value is refused by name before any scene is read.
        let defaults = parse(&words(&["render", "scene.z3l", "--out", "plate.png"])).expect("a render");
        let Command::Render(defaults) = defaults else { panic!("a render") };
        assert_eq!(defaults.time_budget, 0.0, "a render starts with no time limit");
        let timed = parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--time-budget", "12.5"]))
            .expect("a timed render");
        let Command::Render(timed) = timed else { panic!("a render") };
        assert_eq!(timed.time_budget, 12.5);
        for hostile in ["-1", "3601", "nan", "abc", "inf"] {
            let error = parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--time-budget", hostile]))
                .expect_err("a hostile budget is refused");
            assert!(error.to_string().contains("budget"), "{hostile}: {error}");
        }
        let batch = parse(&words(&[
            "render-batch",
            "scene.z3l",
            "--out",
            "out",
            "--sweep",
            "samples=1,2",
            "--time-budget",
            "7",
        ]))
        .expect("a batch");
        let Command::RenderBatch(batch) = batch else { panic!("a batch") };
        assert_eq!(batch.time_budget, 7.0);
    }

    #[test]
    fn render_and_batch_read_no_retire_and_the_help_names_the_flag() {
        assert!(USAGE.contains("--no-retire"), "the command help names the diagnostic switch");
        let defaults = parse(&words(&["render", "scene.z3l", "--out", "plate.png"])).expect("a render");
        let Command::Render(defaults) = defaults else { panic!("a render") };
        assert!(!defaults.no_retire, "early retirement stays on by default");
        let full = parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--no-retire"])).expect("a full render");
        let Command::Render(full) = full else { panic!("a render") };
        assert!(full.no_retire, "--no-retire turns early retirement off");
        let batch =
            parse(&words(&["render-batch", "scene.z3l", "--out", "out", "--sweep", "samples=1,2", "--no-retire"]))
                .expect("a batch");
        let Command::RenderBatch(batch) = batch else { panic!("a batch") };
        assert!(batch.no_retire, "and render-batch carries the same switch for its base variant");
    }

    #[test]
    fn render_reads_denoise_levels_and_aov_channels_and_the_help_names_them() {
        assert!(USAGE.contains("--aov"), "the render usage names --aov");
        assert!(USAGE.contains("--denoise-levels"), "the render usage names --denoise-levels");
        let defaults = parse(&words(&["render", "scene.z3l", "--out", "plate.png"])).expect("a render");
        let Command::Render(defaults) = defaults else { panic!("a render") };
        assert_eq!(defaults.denoise_levels, r#final::denoise::LEVELS);
        assert!(defaults.aovs.is_empty(), "no diagnostic picture by default");
        let chosen = parse(&words(&[
            "render",
            "scene.z3l",
            "--out",
            "plate.png",
            "--denoise-levels",
            "0",
            "--aov",
            "raw,direct",
            "--aov",
            "normal,raw",
        ]))
        .expect("levels and AOV names");
        let Command::Render(chosen) = chosen else { panic!("a render") };
        assert_eq!(chosen.denoise_levels, 0);
        assert_eq!(chosen.aovs, vec![r#final::Aov::Raw, r#final::Aov::Direct, r#final::Aov::Normal]);
        let all =
            parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--aov", "all"])).expect("all AOV channels");
        let Command::Render(all) = all else { panic!("a render") };
        assert_eq!(all.aovs, r#final::Aov::ALL.to_vec());
        for hostile in ["4", "9", "x", "-1"] {
            let error = parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--denoise-levels", hostile]))
                .expect_err("a hostile level count is refused");
            assert!(error.to_string().contains("denoise") || error.to_string().contains(hostile), "{error}");
        }
        for hostile in ["depth", "raw,", "RAW", ""] {
            let error = parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--aov", hostile]))
                .expect_err("a hostile AOV name is refused");
            assert!(error.to_string().contains("AOV") || error.to_string().contains(hostile), "{error}");
        }
    }

    #[test]
    fn render_reads_the_backend_choice_and_refuses_an_unknown_one() {
        let defaults = parse(&words(&["render", "scene.z3l", "--out", "plate.png"])).expect("a render");
        let Command::Render(defaults) = defaults else { panic!("a render") };
        assert_eq!(defaults.backend, r#final::Backend::Auto);
        for (word, backend) in [
            ("auto", r#final::Backend::Auto),
            ("cpu", r#final::Backend::Cpu),
            ("gpu-software", r#final::Backend::GpuSoftware),
            ("gpu-rt", r#final::Backend::GpuRt),
        ] {
            let parsed = parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--backend", word]))
                .expect("a known backend");
            let Command::Render(parsed) = parsed else { panic!("a render") };
            assert_eq!(parsed.backend, backend);
            let batch = parse(&words(&[
                "render-batch",
                "scene.z3l",
                "--out",
                "out",
                "--sweep",
                "samples=1,2",
                "--backend",
                word,
            ]))
            .expect("a batch with a backend");
            let Command::RenderBatch(batch) = batch else { panic!("a batch") };
            assert_eq!(batch.backend, backend);
        }
        let error = parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--backend", "metal"]))
            .expect_err("an unknown backend is refused");
        assert!(error.to_string().contains("metal") && error.to_string().contains("cpu"), "{error}");
    }

    #[test]
    fn render_reads_spectral_and_an_output_format_and_refuses_a_hostile_format() {
        let defaults = parse(&words(&["render", "scene.z3l", "--out", "plate.png"])).expect("a render");
        let Command::Render(defaults) = defaults else { panic!("a render") };
        assert!(!defaults.spectral, "the RGB tracer is the default");
        assert_eq!(defaults.format, r#final::Format::Png8);

        let chosen = parse(&words(&["render", "scene.z3l", "--out", "plate.tiff", "--spectral", "--format", "tiff16"]))
            .expect("spectral and a sixteen-bit TIFF");
        let Command::Render(chosen) = chosen else { panic!("a render") };
        assert!(chosen.spectral, "--spectral turns the spectral transport on");
        assert_eq!(chosen.format, r#final::Format::Tiff16);
        let png16 = parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--format", "png16"]))
            .expect("a sixteen-bit PNG");
        let Command::Render(png16) = png16 else { panic!("a render") };
        assert_eq!(png16.format, r#final::Format::Png16);

        for hostile in ["exr", "jpg", "PNG", "tiff32"] {
            let error = parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--format", hostile]))
                .expect_err("a hostile format is refused");
            assert!(error.to_string().contains(hostile), "the refusal names the word: {error}");
            assert!(error.to_string().contains("png16") && error.to_string().contains("tiff16"), "{error}");
        }
    }

    #[test]
    fn render_reads_a_size_a_count_a_stop_and_a_camera_or_the_defaults() {
        let defaults = parse(&words(&["render", "scene.z3l", "--out", "plate.png"])).expect("a render");
        assert_eq!(
            defaults,
            Command::Render(RenderArgs {
                scene: PathBuf::from("scene.z3l"),
                out: PathBuf::from("plate.png"),
                width: render::DEFAULT_SIZE.0,
                height: render::DEFAULT_SIZE.1,
                samples: render::DEFAULT_SAMPLES,
                exposure: 1.0,
                studio: 30.0,
                global_light: false,
                camera: CameraChoice::Scene,
                backend: r#final::Backend::Auto,
                no_denoise: false,
                no_retire: false,
                denoise_strength: 100.0,
                denoise_levels: r#final::denoise::LEVELS,
                aovs: Vec::new(),
                neural_denoise: false,
                time_budget: 0.0,
                bounces: r#final::DEFAULT_BOUNCES,
                clamp: 0.0,
                diffuse_bounces: r#final::DEFAULT_DIFFUSE_BOUNCES,
                glossy_bounces: r#final::DEFAULT_GLOSSY_BOUNCES,
                transmission_bounces: r#final::DEFAULT_TRANSMISSION_BOUNCES,
                indirect_clamp: r#final::DEFAULT_INDIRECT_CLAMP,
                photon_map: false,
                photon_count: r#final::DEFAULT_PHOTON_COUNT,
                photon_resolution: r#final::DEFAULT_PHOTON_RESOLUTION,
                reservoir: false,
                reservoir_lights: r#final::DEFAULT_RESERVOIR_LIGHTS,
                look: r#final::Look::new(),
                spectral: false,
                format: r#final::Format::Png8,
                only: None,
                hide: Vec::new(),
                crop: None,
                region: None,
            })
        );
        let named = parse(&words(&[
            "render",
            "scene.z3l",
            "--out",
            "plate.png",
            "--size",
            "2480x3508",
            "--samples",
            "512",
            "--exposure",
            "1.5",
            "--studio",
            "40",
            "--global-light",
            "--camera",
            "fit",
            "--no-denoise",
        ]))
        .expect("every render flag at once");
        assert_eq!(
            named,
            Command::Render(RenderArgs {
                scene: PathBuf::from("scene.z3l"),
                out: PathBuf::from("plate.png"),
                width: 2480,
                height: 3508,
                samples: 512,
                exposure: 1.5,
                studio: 40.0,
                global_light: true,
                camera: CameraChoice::Fit,
                backend: r#final::Backend::Auto,
                no_denoise: true,
                no_retire: false,
                denoise_strength: 100.0,
                denoise_levels: r#final::denoise::LEVELS,
                aovs: Vec::new(),
                neural_denoise: false,
                time_budget: 0.0,
                bounces: r#final::DEFAULT_BOUNCES,
                clamp: 0.0,
                diffuse_bounces: r#final::DEFAULT_DIFFUSE_BOUNCES,
                glossy_bounces: r#final::DEFAULT_GLOSSY_BOUNCES,
                transmission_bounces: r#final::DEFAULT_TRANSMISSION_BOUNCES,
                indirect_clamp: r#final::DEFAULT_INDIRECT_CLAMP,
                photon_map: false,
                photon_count: r#final::DEFAULT_PHOTON_COUNT,
                photon_resolution: r#final::DEFAULT_PHOTON_RESOLUTION,
                reservoir: false,
                reservoir_lights: r#final::DEFAULT_RESERVOIR_LIGHTS,
                look: r#final::Look::new(),
                spectral: false,
                format: r#final::Format::Png8,
                only: None,
                hide: Vec::new(),
                crop: None,
                region: None,
            })
        );
        let narrowed =
            parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--only", "5", "--hide", "7", "--hide", "8"]))
                .expect("the selector flags parse");
        assert_eq!(
            narrowed,
            Command::Render(RenderArgs {
                scene: PathBuf::from("scene.z3l"),
                out: PathBuf::from("plate.png"),
                width: render::DEFAULT_SIZE.0,
                height: render::DEFAULT_SIZE.1,
                samples: render::DEFAULT_SAMPLES,
                exposure: 1.0,
                studio: 30.0,
                global_light: false,
                camera: CameraChoice::Scene,
                backend: r#final::Backend::Auto,
                no_denoise: false,
                no_retire: false,
                denoise_strength: 100.0,
                denoise_levels: r#final::denoise::LEVELS,
                aovs: Vec::new(),
                neural_denoise: false,
                time_budget: 0.0,
                bounces: r#final::DEFAULT_BOUNCES,
                clamp: 0.0,
                diffuse_bounces: r#final::DEFAULT_DIFFUSE_BOUNCES,
                glossy_bounces: r#final::DEFAULT_GLOSSY_BOUNCES,
                transmission_bounces: r#final::DEFAULT_TRANSMISSION_BOUNCES,
                indirect_clamp: r#final::DEFAULT_INDIRECT_CLAMP,
                photon_map: false,
                photon_count: r#final::DEFAULT_PHOTON_COUNT,
                photon_resolution: r#final::DEFAULT_PHOTON_RESOLUTION,
                reservoir: false,
                reservoir_lights: r#final::DEFAULT_RESERVOIR_LIGHTS,
                spectral: false,
                format: r#final::Format::Png8,
                look: r#final::Look::new(),
                only: Some(Id::new(5).expect("an id")),
                hide: vec![Id::new(7).expect("an id"), Id::new(8).expect("an id")],
                crop: None,
                region: None,
            })
        );
    }

    #[test]
    fn a_denoise_strength_is_read_in_percent_and_refused_out_of_range() {
        let defaults = parse(&words(&["render", "scene.z3l", "--out", "plate.png"])).expect("a render");
        let Command::Render(defaults) = defaults else { panic!("a render command") };
        assert_eq!(defaults.denoise_strength, 100.0, "the default asks for the whole filter");
        let named = parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--denoise-strength", "40"]))
            .expect("a strength");
        let Command::Render(named) = named else { panic!("a render command") };
        assert_eq!(named.denoise_strength, 40.0);
        let batch = parse(&words(&[
            "render-batch",
            "scene.z3l",
            "--out",
            "dir",
            "--sweep",
            "samples=1,2",
            "--denoise-strength",
            "25",
        ]))
        .expect("a batch strength");
        let Command::RenderBatch(batch) = batch else { panic!("a batch command") };
        assert_eq!(batch.denoise_strength, 25.0);
        for hostile in ["101", "-5", "abc", "NaN"] {
            let error = parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--denoise-strength", hostile]))
                .expect_err("a hostile strength is refused");
            assert!(error.to_string().contains("denoise"), "`{hostile}` refusal names the field: {error}");
        }
    }

    #[test]
    fn a_render_reads_crop_and_region_and_render_batch_reads_sweeps_and_manifest() {
        let cropped = parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--crop", "10,20,300,200"]))
            .expect("a crop parses");
        let Command::Render(args) = cropped else { panic!("the line names a render") };
        assert_eq!(args.crop, Some(CropRect { x: 10, y: 20, width: 300, height: 200 }));
        assert_eq!(args.region, None);
        let regioned =
            parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--region", "5"])).expect("a region parses");
        let Command::Render(args) = regioned else { panic!("the line names a render") };
        assert_eq!(args.region, Some(Id::new(5).expect("an id")));
        assert_eq!(args.crop, None);
        let both =
            parse(&words(&["render", "scene.z3l", "--out", "plate.png", "--crop", "1,2,30,40", "--region", "5"]))
                .expect_err("crop and region name one frame");
        assert!(both.to_string().contains("--crop") && both.to_string().contains("--region"), "{both}");

        let batch = parse(&words(&[
            "render-batch",
            "scene.z3l",
            "--out",
            "shots",
            "--samples",
            "4",
            "--sweep",
            "samples=1,2",
            "--sweep",
            "camera=scene,fit",
        ]))
        .expect("a batch parses");
        let Command::RenderBatch(args) = batch else { panic!("the line names a batch") };
        assert_eq!(args.out, PathBuf::from("shots"));
        assert_eq!(args.samples, 4, "the base flag still sets the default");
        assert_eq!(args.sweeps.len(), 2);
        assert_eq!(args.sweeps[0].key, "samples");
        assert_eq!(args.sweeps[0].values, vec!["1".to_owned(), "2".to_owned()]);
        assert_eq!(args.sweeps[1].values, vec!["scene".to_owned(), "fit".to_owned()]);
        let manifest = parse(&words(&[
            "render-batch",
            "scene.z3l",
            "--out",
            "shots",
            "--manifest",
            "batch.json",
            "--sweep",
            "studio=10,30",
        ]))
        .expect("a manifest batch parses");
        let Command::RenderBatch(args) = manifest else { panic!("the line names a batch") };
        assert_eq!(args.manifest, Some(PathBuf::from("batch.json")));
        assert_eq!(args.sweeps.len(), 1);

        for (line, expected) in [
            (vec!["render", "scene.z3l", "--out", "plate.png", "--crop", "1,2,3"], "x,y,w,h"),
            (vec!["render", "scene.z3l", "--out", "plate.png", "--region", "zero"], "not a node id"),
            (vec!["render-batch", "scene.z3l", "--out", "shots"], "at least one `--sweep"),
            (vec!["render-batch", "scene.z3l", "--out", "shots", "--sweep", "blur=1,2"], "blur"),
            (vec!["render-batch", "scene.z3l", "--out", "shots", "--sweep", "samples=many"], "samples=many"),
            (
                vec!["render-batch", "scene.z3l", "--out", "shots", "--sweep", "samples=1,2", "--sweep", "samples=4"],
                "named twice",
            ),
            (vec!["render-batch", "scene.z3l", "--out", "shots", "--sweep", "size=320x240,wide"], "wide"),
            (vec!["render-batch", "scene.z3l", "--out", "shots", "--sweep", "exposure=0,1"], "exposure=0"),
            (vec!["render-batch", "scene.z3l", "--out", "shots", "--sweep", "camera=sideways"], "sideways"),
        ] {
            let error = parse(&words(&line)).expect_err("the line is refused by name");
            assert!(error.to_string().contains(expected), "`{expected}` is missing from: {error}");
        }
    }

    #[test]
    fn a_render_refuses_a_missing_scene_a_missing_out_and_a_broken_number() {
        let error = parse(&words(&["render", "--out", "plate.png"])).expect_err("a render needs a scene");
        assert!(error.to_string().contains("scene.z3l"), "{error}");
        let error = parse(&words(&["render", "scene.z3l"])).expect_err("a render needs a destination");
        assert!(error.to_string().contains("--out"), "{error}");
        for (flag, value) in [
            ("--size", "a4"),
            ("--samples", "many"),
            ("--exposure", "dark"),
            ("--studio", "bright"),
            ("--camera", "sideways"),
        ] {
            let error = parse(&words(&["render", "scene.z3l", "--out", "plate.png", flag, value]))
                .expect_err("a broken value is a sentence");
            assert!(error.to_string().contains(value), "{flag}: {error}");
        }
        let error = parse(&words(&["render", "one.z3l", "two.z3l", "--out", "plate.png"]))
            .expect_err("one render reads one scene");
        assert!(error.to_string().contains("two.z3l"), "{error}");
        let error = parse(&words(&["render", "scene.z3l", "--out"])).expect_err("a flag without a value");
        assert!(error.to_string().contains("--out"), "{error}");
    }

    #[test]
    fn viewport_reads_one_scene_an_out_and_an_optional_size() {
        let plain = parse(&words(&["viewport", "scene.z3l", "--out", "view.png"])).expect("a viewport picture");
        assert_eq!(
            plain,
            Command::Viewport(ViewportArgs {
                scene: PathBuf::from("scene.z3l"),
                out: PathBuf::from("view.png"),
                size: None,
            })
        );
        let sized = parse(&words(&["viewport", "scene.z3l", "--out", "view.png", "--size", "320x200"]))
            .expect("a sized viewport picture");
        assert_eq!(
            sized,
            Command::Viewport(ViewportArgs {
                scene: PathBuf::from("scene.z3l"),
                out: PathBuf::from("view.png"),
                size: Some(CameraSize::new(320, 200).expect("a frame")),
            })
        );
        let error = parse(&words(&["viewport", "--out", "view.png"])).expect_err("a viewport picture needs a scene");
        assert!(error.to_string().contains("scene.z3l"), "{error}");
        let error = parse(&words(&["viewport", "scene.z3l"])).expect_err("a viewport picture needs a destination");
        assert!(error.to_string().contains("--out"), "{error}");
        for broken in ["a4", "8x8"] {
            let error = parse(&words(&["viewport", "scene.z3l", "--out", "view.png", "--size", broken]))
                .expect_err("a broken size is refused");
            assert!(error.to_string().contains(broken), "{broken}: {error}");
        }
        let error =
            parse(&words(&["viewport", "one.z3l", "two.z3l", "--out", "view.png"])).expect_err("one scene is read");
        assert!(error.to_string().contains("two.z3l"), "{error}");
    }

    #[test]
    fn one_scene_path_asks_for_the_window_on_that_scene() {
        // A double click in a file manager and a script hand the window one saved file: the
        // extension is the claim, so a path that does not exist yet still reaches the opener, which
        // is the surface that can say why it did not open.
        let scene = PathBuf::from("/tmp/cabinet.z3l");
        assert_eq!(parse(&words(&[&scene.display().to_string()])).expect("one path opens it"), Command::Scene(scene));
        assert_eq!(
            parse(&words(&["/tmp/absent.z3l"])).expect("a missing scene is the opener's error"),
            Command::Scene(PathBuf::from("/tmp/absent.z3l"))
        );
        assert_eq!(
            parse(&words(&["CABINET.Z3L"])).expect("the extension is not case sensitive"),
            Command::Scene(PathBuf::from("CABINET.Z3L"))
        );
        assert_eq!(run(&parse(&words(&["/tmp/cabinet.z3l"])).expect("one path")), None, "the window opens it");

        let error = parse(&words(&["a.z3l", "b.z3l"])).expect_err("the window holds one scene");
        assert!(error.to_string().contains("b.z3l"), "the extra word is named: {error}");
        let error = parse(&words(&["cabinet.obj"])).expect_err("another format is not a command");
        assert!(error.to_string().contains("--help"), "{error}");
    }

    #[test]
    fn assistant_sessions_parse_list_show_and_export() {
        assert_eq!(
            parse(&words(&["assistant", "sessions", "list", "--search", "shelf", "--pinned", "--json"])).expect("list"),
            Command::Assistant(AssistantArgs {
                action: AssistantAction::List { search: Some("shelf".into()), pinned: true, json: true }
            })
        );
        assert_eq!(
            parse(&words(&["assistant", "sessions", "show", "chat-1", "--json"])).expect("show"),
            Command::Assistant(AssistantArgs { action: AssistantAction::Show { id: "chat-1".into(), json: true } })
        );
        assert_eq!(
            parse(&words(&["assistant", "sessions", "export", "chat-1", "--format", "markdown", "--out", "out.md"]))
                .expect("export"),
            Command::Assistant(AssistantArgs {
                action: AssistantAction::Export {
                    id: "chat-1".into(),
                    format: Some("markdown".into()),
                    out: Some(PathBuf::from("out.md"))
                }
            })
        );
        assert!(parse(&words(&["assistant", "bogus"])).is_err());
        assert!(parse(&words(&["assistant", "sessions", "delete", "x"])).is_err());
        assert!(USAGE.contains("assistant sessions export"));
    }

    fn read_text(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
    }

    fn read_json(path: &Path) -> Value {
        serde_json::from_str(&read_text(path)).unwrap_or_else(|error| panic!("{} is not JSON: {error}", path.display()))
    }
}
