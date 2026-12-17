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

mod commands;
mod guide;
mod inspect;
mod material;
mod query;
mod recipe;
mod render;
mod served;
mod validate;
mod viewport;

pub use query::Ask;

use std::io::Write as _;
use std::path::PathBuf;

use engine::{BoundsFilter, CommandError, MaterialLibrary, NearFilter, NodeFilter};
use export::{DocumentMeta, ExportError, ExportOptions, OrderPackage, now_timestamp};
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
       z3l --help          print this text
       z3l --version       print the version, the commit and the file format this build reads
       z3l export <scene.z3l> --out <path> [--format bundle|single] [--no-timestamp]
                    [--price-max-age <days>]
       z3l render <scene.z3l> --out <path> [--size <w>x<h>] [--samples <n>] [--exposure <stops>]
                    [--studio <percent>] [--camera scene|fit] [--no-denoise]
                    [--only <node>] [--hide <node>]... [--crop x,y,w,h | --region <node>]
       z3l render-batch <scene.z3l> --out <dir> [--sweep <key>=<v1>,<v2>...]... [--manifest <json>]
                    [--size <w>x<h>] [--samples <n>] [--exposure <stops>] [--studio <percent>]
                    [--camera scene|fit] [--no-denoise] [--only <node>] [--hide <node>]...
                    [--crop x,y,w,h | --region <node>]
       z3l viewport <scene.z3l> --out <path> [--size <w>x<h>]
       z3l guide           print the domain guide a caller reads before it builds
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
       z3l scene info <scene.z3l> [--compact]
       z3l scene diff <a.z3l> <b.z3l> [--compact]
       z3l materials [--library standard|workspace|external|scene] [--name <text>] [--id <n>] [--short]
       z3l materials --upgrade
       z3l materials set <id> [--roughness <f>] [--coat <f>] [--finish <f>] [--fibre-axis width|height]
                    [--colour r,g,b] [--metallic <f>] [--ior <f>] [--specular <f>] [--bump <f>]
                    [--coat-ior <f>] [--coat-tint r,g,b] [--name <text>] [--dry-run]
       z3l materials preview <id> --out <path> [--size <w>x<h>] [--samples <n>]

export writes an order package from a saved scene without opening a window:
  --out <path>       the package directory for `bundle`, the package file for `single`
  --format <form>    `bundle` (the default) writes the manifest plus one JSON Lines file and a CSV
                     copy per table; `single` writes the manifest and every table into one JSON file
  --price-max-age <days>
                     flag a material's price older than this many days, judged against the export
  --no-timestamp     leave the export time out of the manifest, so a package can be compared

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
  --no-denoise       write the samples' own average and no filter over it: the picture is grainier
                     and a board's own texture stays as sharp as the sample count allows
  --only <node>      draw only this node and its descendants, framed on its world bounds
  --hide <node>      omit this node and its descendants; may be repeated
  --crop x,y,w,h     trace only this rectangle of the full frame and write it as the image: the
                     rectangle is in pixels of --size from its top-left corner, and its width and
                     height are the output's, so the picture matches the full render's pixels there
  --region <node>    trace only the screen rectangle that frames this node's world bounds under the
                     chosen camera, with the full frame at --size; the output is that rectangle
  The document is read and never written.

render-batch renders several variants of one scene into numbered PNGs, a contact sheet and a JSON
metadata file, with the scene read once and the frame evaluated once:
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
    /// Print this text and exit.
    Help(&'static str),
    /// Print the line this build names itself with and exit: the version, the commit it was compiled
    /// from and the file format it reads (K6).
    Version,
    /// Write an order package and exit.
    Export(ExportArgs),
    /// Draw the final image of a saved scene and exit.
    Render(RenderArgs),
    /// Draw a swept batch of images, a contact sheet and metadata and exit.
    RenderBatch(RenderBatchArgs),
    /// Draw the viewport picture of a saved scene and write it as one PNG (U180).
    Viewport(ViewportArgs),
    /// Print the domain guide a caller reads before it builds and exit.
    Guide,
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
    /// Print a summary of one saved scene (U191).
    SceneInfo(SceneInfoArgs),
    /// Compare two saved scenes and print what changed (U191).
    SceneDiff(SceneDiffArgs),
    /// List the workshop's render material library and exit (U178).
    Materials(MaterialsArgs),
    /// Edit one record of the workshop's own render-material library (U194).
    MaterialSet(MaterialSetArgs),
    /// Trace one render material record to a PNG, with no window (U194).
    MaterialPreview(MaterialPreviewArgs),
    /// Run the inspector's rules over a saved scene and print what they prove.
    Inspect(InspectArgs),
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
    /// Which camera the image is drawn from.
    pub camera: CameraChoice,
    /// Whether the finished image is left unfiltered, which keeps a board's own texture sharp.
    pub no_denoise: bool,
    /// Show only this node and its descendants, framing its bounds (U179).
    pub only: Option<Id>,
    /// Omit these nodes and their descendants (U179).
    pub hide: Vec<Id>,
    /// Trace only this rectangle of the full frame (U192).
    pub crop: Option<CropRect>,
    /// Trace only the rectangle framing this node's world bounds (U192).
    pub region: Option<Id>,
}

/// A rectangle of a full render frame, in pixels from its top-left corner (U192).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CropRect {
    /// The first column.
    pub x: u32,
    /// The first row.
    pub y: u32,
    /// The width, which is also the output image's width.
    pub width: u32,
    /// The height, which is also the output image's height.
    pub height: u32,
}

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
    /// Which camera the base variant is drawn from.
    pub camera: CameraChoice,
    /// Whether the base variant is left unfiltered.
    pub no_denoise: bool,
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
    /// The default catalogue a new session starts from cannot be built.
    Catalog(String),
    /// The package cannot be built or written.
    Export(ExportError),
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
}

impl std::fmt::Display for CliError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Usage(message) => formatter.write_str(message),
            Self::Scene(error) => error.fmt(formatter),
            Self::Catalog(message) => formatter.write_str(message),
            Self::Export(error) => error.fmt(formatter),
            Self::Recipe(message) => formatter.write_str(message),
            Self::Dispatch { line, command, error } => write!(formatter, "line {line} `{command}`: {error}"),
            Self::Query(message) => formatter.write_str(message),
            Self::Render(message) => formatter.write_str(message),
            Self::Viewport(message) => formatter.write_str(message),
            Self::Mcp(message) => formatter.write_str(message),
            Self::Geometry(message) => formatter.write_str(message),
            Self::Report(message) => formatter.write_str(message),
            Self::Material(message) => formatter.write_str(message),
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
        Some("guide") => guide_args(&args[1..]),
        Some("commands") => commands_args(&args[1..]),
        Some("command") => command_args(&args[1..]),
        Some("run") => run_args(&args[1..]),
        Some("mcp") => mcp_args(&args[1..]),
        Some("query") => query_args(&args[1..]),
        Some("scene") => scene_query_args(&args[1..]),
        Some("materials") => materials_args(&args[1..]),
        Some("validate" | "eval") => validate_args(&args[1..]),
        Some("inspect") => inspect_args(&args[1..]),
        Some("render") => render_args(&args[1..]),
        Some("render-batch") => render_batch_args(&args[1..]),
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

/// Reads the words after `catalogue`: no folder, or exactly one.
fn catalogue_args(args: &[String]) -> Result<Command, CliError> {
    let mut words = args.iter();
    let Some(folder) = words.next() else { return Ok(Command::Catalogue(None)) };
    if folder.starts_with('-') {
        return Err(CliError::Usage(format!("`{folder}` is not a catalogue option; run `z3l --help`")));
    }
    if let Some(extra) = words.next() {
        return Err(CliError::Usage(format!("the catalogue application opens one folder, so `{extra}` has no place")));
    }
    Ok(Command::Catalogue(Some(PathBuf::from(folder))))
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

/// Reads the words after `render`: a scene, `--out`, and the numbers a render takes.
fn render_args(args: &[String]) -> Result<Command, CliError> {
    let mut scene: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let (mut width, mut height) = render::DEFAULT_SIZE;
    let mut samples = render::DEFAULT_SAMPLES;
    let mut exposure = 1.0f32;
    let mut studio = 30.0f32;
    let mut camera = CameraChoice::Scene;
    let mut no_denoise = false;
    let mut only = None;
    let mut hide = Vec::new();
    let mut crop = None;
    let mut region = None;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            "--out" => out = Some(PathBuf::from(value(&mut words, "--out")?)),
            "--size" => (width, height) = render::parse_size(value(&mut words, "--size")?)?,
            "--samples" => samples = count(value(&mut words, "--samples")?, "--samples")?,
            "--exposure" => exposure = stops(value(&mut words, "--exposure")?)?,
            "--studio" => studio = percent(value(&mut words, "--studio")?)?,
            "--camera" => camera = CameraChoice::parse(value(&mut words, "--camera")?)?,
            "--no-denoise" => no_denoise = true,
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
        camera,
        no_denoise,
        only,
        hide,
        crop,
        region,
    }))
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
    let mut camera = CameraChoice::Scene;
    let mut no_denoise = false;
    let mut only = None;
    let mut hide = Vec::new();
    let mut crop = None;
    let mut region = None;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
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
            "--camera" => camera = CameraChoice::parse(value(&mut words, "--camera")?)?,
            "--no-denoise" => no_denoise = true,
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
        camera,
        no_denoise,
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

/// A count of days a flag carries, refusing one that is not a number.
fn days(text: &str) -> Result<u32, CliError> {
    text.parse::<u32>().map_err(|_| CliError::Usage(format!("`{text}` is not a number of days")))
}

/// The value that follows a flag.
fn value<'a>(words: &mut std::slice::Iter<'a, String>, flag: &str) -> Result<&'a str, CliError> {
    words.next().map(String::as_str).ok_or_else(|| CliError::Usage(format!("`{flag}` needs a value")))
}

/// Reads the words after `materials`: `set` and `preview` first, otherwise the list and upgrade flags.
fn materials_args(args: &[String]) -> Result<Command, CliError> {
    match args.first().map(String::as_str) {
        Some("set") => return materials_set_args(&args[1..]),
        Some("preview") => return materials_preview_args(&args[1..]),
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
fn set_number(words: &mut std::slice::Iter<'_, String>, flag: &str) -> Result<f32, CliError> {
    let text = value(words, flag)?;
    text.parse::<f32>().map_err(|_| CliError::Usage(format!("`{flag}` takes a number, and `{text}` is not one")))
}

/// Three comma-separated floats `r,g,b` one `materials set` flag names.
fn set_colour(words: &mut std::slice::Iter<'_, String>, flag: &str) -> Result<[f32; 3], CliError> {
    let text = value(words, flag)?;
    let parts: Vec<&str> = text.split(',').map(str::trim).collect();
    let numbers: Vec<f32> = parts.iter().filter_map(|part| part.parse::<f32>().ok()).collect();
    if parts.len() != 3 || numbers.len() != 3 {
        return Err(CliError::Usage(format!("`{flag}` takes three numbers r,g,b, and `{text}` is not three")));
    }
    Ok([numbers[0], numbers[1], numbers[2]])
}

/// Reads the words after `materials set`: one id and the channels to change (U194).
fn materials_set_args(args: &[String]) -> Result<Command, CliError> {
    let mut words = args.iter();
    let first = words.next().ok_or_else(|| {
        CliError::Usage("`materials set` needs a material id: `z3l materials set <id> --roughness 0.35`".to_owned())
    })?;
    if matches!(first.as_str(), "-h" | "--help") {
        return Ok(Command::Help(USAGE));
    }
    let id = first
        .parse::<u32>()
        .map_err(|_| CliError::Usage(format!("`{first}` is not a material id; it is one whole number")))?;
    let mut edit = materials::MaterialEdit::default();
    let mut dry_run = false;
    while let Some(word) = words.next() {
        match word.as_str() {
            "-h" | "--help" => return Ok(Command::Help(USAGE)),
            "--dry-run" => dry_run = true,
            "--name" => edit.name = Some(value(&mut words, "--name")?.to_owned()),
            "--colour" => edit.colour = Some(set_colour(&mut words, "--colour")?),
            "--roughness" => edit.roughness = Some(set_number(&mut words, "--roughness")?),
            "--metallic" => edit.metallic = Some(set_number(&mut words, "--metallic")?),
            "--ior" => edit.ior = Some(set_number(&mut words, "--ior")?),
            "--specular" => edit.specular = Some(set_number(&mut words, "--specular")?),
            "--bump" => edit.bump = Some(set_number(&mut words, "--bump")?),
            "--coat" => edit.coat_weight = Some(set_number(&mut words, "--coat")?),
            "--finish" => edit.coat_gloss = Some(set_number(&mut words, "--finish")?),
            "--coat-ior" => edit.coat_ior = Some(set_number(&mut words, "--coat-ior")?),
            "--coat-tint" => edit.coat_tint = Some(set_colour(&mut words, "--coat-tint")?),
            "--fibre-axis" => {
                let text = value(&mut words, "--fibre-axis")?;
                edit.fibre_axis = Some(if text.eq_ignore_ascii_case("width") {
                    materials::FibreAxis::Width
                } else if text.eq_ignore_ascii_case("height") {
                    materials::FibreAxis::Height
                } else {
                    return Err(CliError::Usage(format!("`{text}` is not a fibre axis; name `width` or `height`")));
                });
            }
            other => {
                return Err(CliError::Usage(format!(
                    "`{other}` is not an option of `materials set`; run `z3l --help`"
                )));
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
        Command::Help(text) => Some(print_stdout(text)),
        Command::Version => Some(print_stdout(&(build_info::line() + "\n"))),
        Command::Export(args) => Some(match export(args) {
            Ok(lines) => print_stdout(&(lines.join("\n") + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::Guide => Some(print_stdout(&(guide::report() + "\n"))),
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
        Command::MaterialSet(args) => Some(match material::set(args) {
            Ok(report) => print_stdout(&(report + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::MaterialPreview(args) => Some(match material::preview(args) {
            Ok(report) => print_stdout(&(report + "\n")),
            Err(error) => fail(&error, EXIT_FAILED),
        }),
        Command::Inspect(args) => Some(match inspect::report(args) {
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
                camera: CameraChoice::Scene,
                no_denoise: false,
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
                camera: CameraChoice::Fit,
                no_denoise: true,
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
                camera: CameraChoice::Scene,
                no_denoise: false,
                only: Some(Id::new(5).expect("an id")),
                hide: vec![Id::new(7).expect("an id"), Id::new(8).expect("an id")],
                crop: None,
                region: None,
            })
        );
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

    fn read_text(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
    }

    fn read_json(path: &Path) -> Value {
        serde_json::from_str(&read_text(path)).unwrap_or_else(|error| panic!("{} is not JSON: {error}", path.display()))
    }
}
