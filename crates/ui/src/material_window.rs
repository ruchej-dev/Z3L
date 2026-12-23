//! The render-asset window: the library tree, the selected asset's settings and its preview.
//!
//! A render asset is a thing a person keeps open beside the picture: the window floats over the work,
//! opened from the render place or the Render menu, so a decor can be chosen against the model it is
//! for (ADR 0251). The draft follows the asset-editor shape ADR 0319 records: a library tree on the
//! left, the selected record's settings (or a folder's contents) in the dominant centre pane, and the
//! preview on the right. Clicking a tree node selects it; only the chevron folds a node.
//!
//! Creation is typed: one `Create asset` menu offers Surface and Light on the Materials tab (Texture
//! on the Textures tab), and folder creation is a separate action scoped to the selected tree node
//! and naming its target. The type is chosen once at creation and never switched in an inspector.
//!
//! The window writes no file and mutates no document: pressing Save or Reset returns one [`Act`] the
//! shell performs — the atomic write of `library.json` through the library's own store (keeping the
//! previous file as a backup), and the snapshot every open tab derives its frame from
//! (`app/src/materials_watch.rs`). A standard record is edited as a workspace override under the
//! standard id, and Reset removes that override to bring the embedded record back. The numbers are
//! the crate's own: `Scrub` offers the ranges `materials` validates.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::RangeInclusive;
use std::path::PathBuf;

use egui::{
    Align2, Color32, Context, FontId, Id, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextureHandle, Ui,
    Window, pos2,
};
use materials::{
    Base, Catalog, Coat, Decor, DecorDirection, DecorProjection, Emboss, EmbossKind, EmbossPreset, FibreAxis,
    LibraryKind, MAX_ABSORPTION, MAX_DISPERSION, MAX_EMISSION_STRENGTH, MAX_IOR, MAX_NEAR_FADE, MAX_NORMAL_STRENGTH,
    MAX_SUBSURFACE_RADIUS, MAX_TEMPERATURE, MIN_TEMPERATURE, Material, MaterialError, MaterialId, MaterialKind,
    NormalMap, RoughnessPattern, TextureAsset, TextureFamily, TextureSettings, TextureSlot,
};
use text::{Lang, Message};
use units::{Degrees, Length};

use crate::scrub::Scrub;
use crate::theme;

/// The window's first width in points: the tree, the centre settings and the preview.
///
/// 1216 × 752 is the golden ratio, wide enough for the two-column cards the draft shows while the
/// floating window still leaves the scene visible around it.
pub const WIDTH: f32 = 1216.0;

/// The window's first height in points.
pub const HEIGHT: f32 = 752.0;

/// The narrowest the window may be dragged, so a field keeps its unit beside it.
pub const MIN_WIDTH: f32 = 1000.0;

/// The shortest the window may be dragged: the preview, the actions and a few field rows fit.
pub const MIN_HEIGHT: f32 = 620.0;

/// The library tree column's width, in points.
const TREE_WIDTH: f32 = 248.0;

/// The preview column's width, in points.
const PREVIEW_WIDTH: f32 = 320.0;

/// The narrowest the centre settings column shrinks to, in points.
const CENTRE_MIN: f32 = 360.0;

/// The gap between the three panes, in points.
const GAP: f32 = 8.0;

/// One row of the tree, in points.
const ROW_HEIGHT: f32 = 24.0;

/// The preview stage's width-to-height ratio, matching the 360 × 250 preview picture.
const PREVIEW_STAGE_RATIO: f32 = 360.0 / 250.0;

/// The preview resolutions offered as three buttons (U205).
const PREVIEW_RESOLUTIONS: [u32; 3] = [512, 1024, 2048];

/// The preview sample counts offered as three buttons (U205).
const PREVIEW_SAMPLE_CHOICES: [u32; 3] = [4, 12, 32];

/// How bright the preview starts, as a multiplier before the filmic curve (U205).
const PREVIEW_DEFAULT_EXPOSURE: f32 = 1.35;

/// The exposure range the preview accepts, a multiplier of the traced radiance.
const PREVIEW_EXPOSURE_RANGE: std::ops::RangeInclusive<f32> = 0.25..=4.0;

/// How many millimetres of board the fallback swatch shows, so a decor's coverage has a scale.
const SWATCH_MM: f32 = 300.0;

/// The smallest tile side a decor may name, in millimetres.
pub const MIN_COVERS_MM: u32 = 1;

/// The largest tile side a decor may name, in millimetres.
pub const MAX_COVERS_MM: u32 = 100_000;

/// The tile side a record starts from, in millimetres.
pub const DEFAULT_COVERS_MM: u32 = 600;

/// The one number field's width inside the window, in points.
const FIELD_WIDTH: f32 = 60.0;
/// The narrower field width three linear RGB channels take side by side in a two-column card.
const TRIPLE_FIELD_WIDTH: f32 = 48.0;
/// The label column width of a card grid, in points; a longer word truncates with its full text
/// in the tooltip so a row never widens the window (U204).
const LABEL_WIDTH: f32 = 112.0;

/// A compact icon cell's size, in points.
const ICON_CELL: f32 = 24.0;

/// A map slot thumbnail's side, in points.
const SLOT_THUMB: f32 = 24.0;

/// The label column of a header form row (name, folder), in points (U205).
const FORM_LABEL_WIDTH: f32 = 72.0;

/// The share of the centre body the settings column takes in two-column Surface mode (U205).
const SETTINGS_COLUMN_FRACTION: f32 = 0.64;

/// Which surface card the centre is showing in two-column mode, for the preview column.
const SURFACE_CARD_GAP: f32 = 8.0;

/// The emboss card's relief preview side, in points (U205).
const EMBOSS_PREVIEW_SIDE: f32 = 148.0;

/// The preview column of the centre body must be at least this wide to show its tile (U205).
const TWO_COLUMN_CENTRE_MIN: f32 = 560.0;

/// The visual seed variations offered by the Emboss card (U205).
const EMBOSS_VARIATIONS: [u32; 4] = [1, 7, 13, 29];

/// One texture card in the Textures tab grid: width, height and thumbnail band height, in points.
const TEXTURE_CARD_WIDTH: f32 = 156.0;
const TEXTURE_CARD_HEIGHT: f32 = 152.0;
const TEXTURE_CARD_THUMB: f32 = 88.0;
/// The largest side the shell scales a texture thumbnail to before the window uploads it.
pub const TEXTURE_THUMBNAIL_SIDE: usize = 192;

/// The picture side the material window's channel preview tiles and map slots upload, in texels
/// (U207): large enough for the 170 pt tiles at a 2x display without upscaling visible pixels.
pub const PICTURE_PREVIEW_SIDE: usize = 512;

/// What the window asks the shell to do, once per act.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// File this record: the one its id names, or a new one carrying a free id.
    Set(Box<Material>),
    /// Remove the record; the documents that name it keep the reference (ADR 0251).
    Remove(MaterialId),
    /// Ask the person for a decor picture; the shell copies it beside the library and answers with
    /// the path a record carries.
    Pick(MaterialId),
    /// Ask the person for a normal map picture, copied into the same library folder.
    PickNormal(MaterialId),
    /// Ask the person for an emission mask picture for a Light record (U201).
    PickMask(MaterialId),
    /// Ask the person for an external library folder to connect.
    ConnectLibrary,
    /// Disconnect the external library in this folder.
    Disconnect(PathBuf),
    /// Copy a read-only record into the workspace as a new record.
    Duplicate(MaterialId),
    /// Remove the workspace override of a standard record, restoring the embedded record.
    ResetStandard(MaterialId),
    /// Rewrite the workshop's own library file in the current schema after backing up the old
    /// bytes (ADR 0306).
    UpgradeLibrary,
    /// List a new folder path under `parent` (a `/`-separated path, empty for the library root) in
    /// the workspace library.
    CreateFolder {
        /// The already validated parent folder path, empty at the library root.
        parent: String,
        /// The new folder's own name.
        name: String,
    },
    /// Import a picture file into the workspace library's `textures/` folder as a texture asset.
    ImportTexture,
    /// Generate a tileable procedural decor into `textures/`, optionally attaching it to a Surface (Y30).
    GenerateTexture {
        /// The destination under `textures/`.
        target: String,
        /// The family and its physical numbers.
        settings: TextureSettings,
        /// The Surface record that takes the picture as its decor, when attaching.
        material: Option<MaterialId>,
        /// The decor grain direction when attaching.
        direction: Option<Degrees>,
    },
    /// Replace one workspace texture's picture bytes in place, keeping the old picture as a backup.
    ReplaceTexture {
        /// The texture's path relative to its library, `textures/…`.
        path: String,
    },
    /// Copy one workspace texture under a new free name in its own folder.
    DuplicateTexture {
        /// The texture's path relative to its library, `textures/…`.
        path: String,
    },
    /// Delete one unreferenced workspace texture, keeping its bytes as a backup.
    DeleteTexture {
        /// The texture's path relative to its library, `textures/…`.
        path: String,
    },
    /// Ask the person for a model file (STL or binary glTF) to show on the Model preview shape (U203).
    PickPreviewModel,
    /// Dismiss the standing upgrade offer, keeping the standard set and writing nothing.
    KeepStandard,
    /// Move or rename a folder path in the workspace library.
    RenameFolder {
        /// Source index in the catalog (must be the workspace library).
        library: usize,
        /// The old `/`-separated path.
        from: String,
        /// The new `/`-separated path from the library root.
        to: String,
    },
    /// Rename a connected external library in `libraries.json`.
    RenameLibrary {
        /// The connected folder path.
        path: PathBuf,
        /// The new display name.
        name: String,
    },
    /// Rename a workspace material record.
    RenameMaterial {
        /// The record to rename.
        id: MaterialId,
        /// The new name.
        name: String,
    },
    /// Rename or move a picture under the workspace `textures/` folder, rewriting its records.
    RenameTexture {
        /// The old relative path (`textures/...`).
        from: String,
        /// The new bare file name, or a `folder/name.png` path under `textures/` to move it there.
        name: String,
    },
    /// Write the workspace library as a self-contained folder package after a folder pick.
    SaveLibraryAs,
    /// Export the workspace library as one stored ZIP archive after a save pick.
    ExportArchive,
    /// Import and connect a library archive after a file pick.
    ImportArchive,
    /// Save one named procedural relief map in the workspace library (U205).
    SaveProceduralMap {
        /// The name the procedural gallery lists it under.
        name: String,
        /// The validated descriptor to store.
        emboss: materials::Emboss,
    },
    /// Delete one named procedural relief map from the workspace library (U205).
    DeleteProceduralMap {
        /// The map's name in the procedural gallery.
        name: String,
    },
    /// Move one workspace record into a folder through the shared library edit (U205).
    MoveMaterial {
        /// The record's id.
        id: MaterialId,
        /// The destination folder, empty for the library root.
        folder: String,
    },
}

/// One refused workshop library an explicit upgrade can convert (ADR 0306, ADR 0317).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpgradeOffer {
    /// The workshop's `library.json`.
    pub path: PathBuf,
    /// The schema the file declares.
    pub found: u32,
    /// The schema this build reads and writes.
    pub expected: u32,
    /// The sibling the old bytes will be kept as.
    pub backup: PathBuf,
}

impl UpgradeOffer {
    /// The sentence the upgrade banner shows in `lang`.
    pub fn sentence(&self, lang: Lang) -> String {
        Message::MaterialsUpgradeOffer.with(
            lang,
            [
                self.path.display().to_string(),
                self.found.to_string(),
                self.expected.to_string(),
                self.backup.display().to_string(),
            ],
        )
    }
}

/// The picture the record being edited is faced with, as the shell decoded it.
#[derive(Clone, Copy)]
pub struct Preview<'a> {
    /// The record the picture belongs to.
    pub material: MaterialId,
    /// The decor's path, so a scan a person replaced is a new picture rather than a cached one.
    pub picture: &'a str,
    /// The texels, row-major from the top, eight-bit RGBA, when the record has a decor picture.
    pub image: Option<&'a egui::ColorImage>,
    /// The 3D preview the shell traced with the draft material, when one is ready.
    pub render: Option<PreviewRender<'a>>,
}

/// The selected texture asset's decoded picture, as the shell read it (U202).
#[derive(Clone, Copy)]
pub struct TexturePreview<'a> {
    /// The texture's path relative to its library, `textures/…`.
    pub path: &'a str,
    /// Changes when the picture or its library revision moved, so the UI uploads it once.
    pub token: u64,
    /// The decoded picture, row-major RGBA8 — raw file bytes, before any slot decides its colour
    /// space (the decor and mask slots read sRGB colour, the normal-map slot reads linear data).
    pub image: &'a egui::ColorImage,
}

/// One finished 3D preview: the token that says which draft it was traced from and the pixels.
#[derive(Clone, Copy)]
pub struct PreviewRender<'a> {
    /// Changes when the draft or the render changed, so the UI uploads a new texture once.
    pub token: u64,
    /// The traced picture, row-major RGBA8.
    pub image: &'a egui::ColorImage,
}

/// The 3D preview's camera offsets: orbit angles in radians and a zoom multiplier.
///
/// This is view state beside the window's draft, never document data: zero angles and a distance of
/// one are the starting three-quarter view, Reset view sets it back, and nothing here is written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreviewView {
    /// Orbit around the vertical axis, in radians.
    pub yaw: f32,
    /// Orbit above the horizon, in radians.
    pub pitch: f32,
    /// Distance multiplier over the starting view.
    pub distance: f32,
    /// Pan across the camera plane, in multiples of the view distance: `x` follows a rightward
    /// drag and `y` a downward one (U206).
    pub pan: egui::Vec2,
}

impl Default for PreviewView {
    fn default() -> Self {
        Self { yaw: 0.0, pitch: 0.0, distance: 1.0, pan: egui::Vec2::ZERO }
    }
}

impl PreviewView {
    /// The largest pitch a person may orbit to, keeping the camera above the floor.
    const MAX_PITCH: f32 = 1.1;
    /// The nearest and farthest distance multiplier.
    const MIN_DISTANCE: f32 = 0.12;
    const MAX_DISTANCE: f32 = 2.6;
    /// How far a pan may move the camera across the frame, in view distances.
    const MAX_PAN: f32 = 2.0;

    /// Whether the view is still the starting one.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Orbits by a pointer drag in points.
    pub fn orbit(&mut self, delta: egui::Vec2) {
        self.yaw = (self.yaw - delta.x * 0.012).clamp(-std::f32::consts::TAU, std::f32::consts::TAU);
        self.pitch = (self.pitch + delta.y * 0.012).clamp(-Self::MAX_PITCH, Self::MAX_PITCH);
    }

    /// Zooms by a wheel delta: up brings the camera nearer.
    pub fn zoom(&mut self, scroll: f32) {
        let factor = (-scroll * 0.0015).exp();
        self.distance = (self.distance * factor).clamp(Self::MIN_DISTANCE, Self::MAX_DISTANCE);
    }

    /// Pans the camera by a pointer drag in points (U206).
    pub fn pan(&mut self, delta: egui::Vec2) {
        self.pan.x = (self.pan.x + delta.x * 0.002).clamp(-Self::MAX_PAN, Self::MAX_PAN);
        self.pan.y = (self.pan.y + delta.y * 0.002).clamp(-Self::MAX_PAN, Self::MAX_PAN);
    }
}

/// The window's two tabs: the material library and the texture assets (ADR 0319).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    /// Materials, folders and their settings.
    #[default]
    Materials,
    /// The library's texture assets.
    Textures,
    /// The built-in and workspace procedural relief maps (U205).
    Procedural,
}

impl Tab {
    /// All tabs, in the order the header draws them.
    pub const ALL: [Self; 3] = [Self::Materials, Self::Textures, Self::Procedural];

    /// The tab's stable wire word for `ui_inspect`.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Materials => "materials",
            Self::Textures => "textures",
            Self::Procedural => "procedural",
        }
    }

    /// The tab's caption.
    pub fn label(self, lang: Lang) -> String {
        match self {
            Self::Materials => Message::MaterialsTabMaterials.text(lang).to_owned(),
            Self::Textures => Message::MaterialsTabTextures.text(lang).to_owned(),
            Self::Procedural => Message::MaterialsTabProcedural.text(lang).to_owned(),
        }
    }
}

/// Which texture role the Textures gallery is filtered to (U205).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextureRole {
    /// Every texture asset.
    #[default]
    All,
    /// A texture named as a base/decor picture, or not named yet.
    Base,
    /// A texture named as a normal map.
    Normal,
    /// A texture named as an emission mask.
    Mask,
    /// A texture no material names.
    Unused,
}

impl TextureRole {
    /// Every role chip, in order.
    pub const ALL: [Self; 5] = [Self::All, Self::Base, Self::Normal, Self::Mask, Self::Unused];

    /// The chip caption.
    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::All => Message::MaterialsTextureRoleAll.text(lang),
            Self::Base => Message::MaterialsTextureRoleBase.text(lang),
            Self::Normal => Message::MaterialsTextureRoleNormal.text(lang),
            Self::Mask => Message::MaterialsTextureRoleMask.text(lang),
            Self::Unused => Message::MaterialsTextureRoleUnused.text(lang),
        }
    }

    /// Whether `asset` belongs to this role.
    pub fn matches(self, asset: &TextureAsset) -> bool {
        let any = |want: TextureSlot| asset.links().iter().any(|link| link.slot == want);
        match self {
            Self::All => true,
            Self::Base => any(TextureSlot::Decor) || asset.links().is_empty(),
            Self::Normal => any(TextureSlot::Normal),
            Self::Mask => any(TextureSlot::Mask),
            Self::Unused => asset.links().is_empty(),
        }
    }
}

/// Which preview shape the right pane shows: view state only (ADR 0319).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PreviewShape {
    /// A flat board: grain and tiling at their scale.
    #[default]
    Flat,
    /// A cube: projection on every face.
    Cube,
    /// A sphere: highlights and roughness.
    Sphere,
    /// A model preset or a custom part.
    Model,
}

impl PreviewShape {
    /// Every shape, in the order the right pane draws its icon buttons.
    pub const ALL: [Self; 4] = [Self::Flat, Self::Cube, Self::Sphere, Self::Model];

    /// The icon and hover sentence of one shape.
    fn icon(self) -> (crate::icons::Icon, Message) {
        match self {
            Self::Flat => (crate::icons::scene::BOARD, Message::MaterialPreviewShapeFlat),
            Self::Cube => (crate::icons::primitives::CUBOID, Message::MaterialPreviewShapeCube),
            Self::Sphere => (crate::icons::primitives::SPHERE, Message::MaterialPreviewShapeSphere),
            Self::Model => (crate::icons::scene::OBJECT, Message::MaterialPreviewShapeModel),
        }
    }
}

/// Which preview environment the right pane shows: view state only (ADR 0319).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PreviewEnvironment {
    /// A dark studio: low key, highlights and emission.
    #[default]
    Dark,
    /// A studio room: softboxes, wall and floor.
    Room,
    /// A light studio: for checking dark materials.
    Light,
}

impl PreviewEnvironment {
    /// Every environment, in the order the right pane draws its icon buttons.
    pub const ALL: [Self; 3] = [Self::Dark, Self::Room, Self::Light];

    /// The icon and hover sentence of one environment.
    fn icon(self) -> (crate::icons::Icon, Message) {
        match self {
            Self::Dark => (crate::icons::view::SHADED, Message::MaterialPreviewEnvDark),
            Self::Room => (crate::icons::scene::WALL, Message::MaterialPreviewEnvRoom),
            Self::Light => (crate::icons::view::SHADOWS, Message::MaterialPreviewEnvLight),
        }
    }
}

/// Which preview model the Model shape shows: a built-in one shipped with the program, or a model
/// file the person chose (U203, ADR 0322). View state only; it never enters the document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PreviewModel {
    /// The owner's Pozitano carved facade, the reference model (U205).
    #[default]
    Pozitano,
    /// The built-in handle.
    Handle,
    /// The built-in support bracket.
    Support,
    /// The built-in carved overlay.
    Carving,
    /// A model file the person chose, by path.
    User(PathBuf),
}

impl PreviewModel {
    /// The built-in models, in the order the picker lists them.
    pub const BUILTINS: [Self; 4] = [Self::Pozitano, Self::Handle, Self::Support, Self::Carving];

    /// The caption of a built-in model, or `None` for a user model.
    pub fn builtin_label(&self, lang: Lang) -> Option<&'static str> {
        match self {
            Self::Pozitano => Some(Message::MaterialPreviewModelPozitano.text(lang)),
            Self::Handle => Some(Message::MaterialPreviewModelHandle.text(lang)),
            Self::Support => Some(Message::MaterialPreviewModelSupport.text(lang)),
            Self::Carving => Some(Message::MaterialPreviewModelCarving.text(lang)),
            Self::User(_) => None,
        }
    }

    /// The user model's path, when this is one.
    pub fn user_path(&self) -> Option<&std::path::Path> {
        match self {
            Self::User(path) => Some(path.as_path()),
            _ => None,
        }
    }
}

/// The tree node selected last: view state only, and the scope of the creation actions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Node {
    /// Nothing selected yet.
    #[default]
    None,
    /// A whole library.
    Library(usize),
    /// One folder path of a library.
    Folder {
        /// The source index in the catalog.
        library: usize,
        /// The `/`-separated folder path.
        path: String,
    },
    /// One record.
    Material(MaterialId),
}

/// What the open documents say about the library: who names each record, and which ids they name
/// that the library no longer holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Use {
    /// The node names that carry each record, in tree order, tab by tab.
    pub named: BTreeMap<MaterialId, Vec<String>>,
    /// The ids a document names that the library does not hold.
    pub missing: Vec<MaterialId>,
    /// The records the active scene uses: its panels/objects' bases and finishes and its resolved
    /// catalogue instances' materials, for the Scene materials filter (U230).
    pub scene: BTreeSet<MaterialId>,
}

impl Use {
    /// The nodes that name `material`, or an empty list.
    fn of(&self, material: MaterialId) -> &[String] {
        self.named.get(&material).map(Vec::as_slice).unwrap_or_default()
    }
}

/// One material row currently listed in the Materials tree, for `ui_inspect` (U244).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialRow {
    /// The record's stable id.
    pub id: MaterialId,
    /// The record's exact name.
    pub name: String,
    /// The folder path the tree groups it under, if any.
    pub folder: Option<String>,
}

/// Why `MaterialWindow::reveal_material` could not select a material (U244).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RevealError {
    /// Neither an id nor a name was given.
    NoSelector,
    /// No record has this stable id.
    MissingId(MaterialId),
    /// No record has this exact name.
    MissingName(String),
    /// More than one record has this exact name; the caller should use the id.
    AmbiguousName {
        /// The name that matched several records.
        name: String,
        /// The matching ids, sorted.
        ids: Vec<MaterialId>,
    },
    /// The open draft holds unsaved edits, which a selection change must not discard.
    Unsaved,
}

impl RevealError {
    /// The readable sentence a person reads, in the current interface language.
    pub fn sentence(&self, lang: Lang) -> String {
        match self {
            Self::NoSelector => Message::MaterialShowNoSelector.text(lang).to_owned(),
            Self::MissingId(id) => Message::MaterialShowMissingId.with(lang, [id.get().to_string()]),
            Self::MissingName(name) => Message::MaterialShowMissingName.with(lang, [name.clone()]),
            Self::AmbiguousName { name, ids } => {
                let ids = ids.iter().map(|id| id.get().to_string()).collect::<Vec<_>>().join(", ");
                Message::MaterialShowAmbiguousName.with(lang, [name.clone(), ids])
            }
            Self::Unsaved => Message::MaterialUnsaved.text(lang).to_owned(),
        }
    }
}

/// The generator form's draft on the Textures tab: the family, physical numbers, palette wells and
/// the optional decor attachment (Y30).
#[derive(Clone, Debug)]
pub(crate) struct TextureGeneratorDraft {
    family: TextureFamily,
    target: String,
    width_px: f64,
    height_px: f64,
    tile_width_mm: f64,
    tile_height_mm: f64,
    repeat: f64,
    seed_text: String,
    palette_base: [f32; 3],
    palette_accent: [f32; 3],
    knot_frequency: f64,
    knot_scatter_percent: f64,
    knot_size_mm: f64,
    plank_angle_deg: f64,
    plank_width_mm: f64,
    plank_length_mm: f64,
    grout_mm: f64,
    attach: bool,
    direction_deg: f64,
}

impl Default for TextureGeneratorDraft {
    fn default() -> Self {
        let palette = TextureFamily::Wood.default_palette();
        Self {
            family: TextureFamily::Wood,
            target: "wood.png".to_owned(),
            width_px: f64::from(materials::DEFAULT_TEXTURE_SIDE),
            height_px: f64::from(materials::DEFAULT_TEXTURE_SIDE),
            tile_width_mm: materials::DEFAULT_TILE.millimetres_f64(),
            tile_height_mm: materials::DEFAULT_TILE.millimetres_f64(),
            repeat: f64::from(materials::DEFAULT_REPEAT),
            seed_text: "1".to_owned(),
            palette_base: palette[0],
            palette_accent: palette[palette.len() - 1],
            knot_frequency: f64::from(materials::DEFAULT_KNOT_FREQUENCY),
            knot_scatter_percent: 50.0,
            knot_size_mm: materials::DEFAULT_KNOT_SIZE.millimetres_f64(),
            plank_angle_deg: 0.0,
            plank_width_mm: materials::DEFAULT_PLANK_WIDTH.millimetres_f64(),
            plank_length_mm: materials::DEFAULT_PLANK_LENGTH.millimetres_f64(),
            grout_mm: materials::DEFAULT_GROUT.millimetres_f64(),
            attach: false,
            direction_deg: 0.0,
        }
    }
}

/// The window itself: whether it is up, the node selected, the draft record and the preview state.
#[derive(Default)]
pub struct MaterialWindow {
    open: bool,
    /// The tab in front.
    tab: Tab,
    /// The node selected in the tree; a folder or library shows its contents in the centre.
    selection: Node,
    /// The record the fields hold; `None` while the list has nothing chosen.
    editing: Option<Editing>,
    /// The tree nodes a person folded, keyed by library and folder path. A click on a node selects
    /// it; only the disclosure chevron changes this set.
    folded: HashSet<String>,
    /// Whether the inline folder-name row is open.
    folder_naming: bool,
    /// The folder name being typed in that row.
    folder_name: String,
    /// Whether the Create asset popup menu is open.
    create_open: bool,
    /// The last refusal, or what the shell said a delete did.
    notice: Option<String>,
    /// The refused workshop library an explicit upgrade can bring back, shown with the two buttons
    /// that ask for it or keep the standard set; `None` when no offer stands (ADR 0306).
    upgrade: Option<UpgradeOffer>,
    /// Whether the fields hold an edit that has not been written yet.
    dirty: bool,
    /// The pictures uploaded for the fallback swatch, keyed by the record and the path.
    textures: HashMap<(u32, String), TextureHandle>,
    /// The texture of the last 3D preview the shell handed over.
    render_texture: Option<(u64, TextureHandle)>,
    /// The small decor pictures the shell decoded for the list chips, keyed by record and path.
    thumbnails: HashMap<(u32, String), egui::ColorImage>,
    /// The uploaded chip textures, keyed the same way.
    thumbnail_textures: HashMap<(u32, String), TextureHandle>,
    /// The larger pictures the shell decoded for the channel preview tiles and map slots, keyed
    /// by record and path (U207).
    preview_pictures: HashMap<(u32, String), egui::ColorImage>,
    /// The uploaded preview-tile textures, keyed the same way.
    preview_picture_textures: HashMap<(u32, String), TextureHandle>,
    /// The small pictures of texture assets the shell decoded for the Textures tab gallery.
    texture_thumbnails: HashMap<(usize, String), egui::ColorImage>,
    /// The uploaded gallery pictures, keyed by library source and texture path.
    texture_thumb_textures: HashMap<(usize, String), TextureHandle>,
    /// The 3D preview's camera view state.
    view: PreviewView,
    /// The preview shape: view state only.
    shape: PreviewShape,
    /// The preview environment: view state only.
    environment: PreviewEnvironment,
    /// The preview model the Model shape shows: view state only (U203).
    model: PreviewModel,
    /// Whether the preview follows the draft live.
    live: bool,
    /// Whether the preview is pinned to the selected asset while another is chosen.
    pinned: bool,
    /// The preview resolution in pixels, one of 512, 1024 or 2048.
    resolution: u32,
    /// The preview's samples per pixel, one of 4, 12 or 32 (U205).
    samples: u32,
    /// The preview's exposure multiplier before the filmic curve (U205).
    exposure: f32,
    /// Quarter turns the person added to the Model shape's mesh (U205).
    model_turn: u8,
    /// Whether a single preview frame was requested by the toolbar (U203 reads it).
    render_once: bool,
    /// The text the library tree is narrowed by.
    filter: String,
    /// The texture asset selected on the Textures tab.
    texture_selected: Option<String>,
    /// The uploaded preview picture of the selected texture: path, token, colour-or-linear, handle.
    texture_picture: Option<(String, u64, bool, TextureHandle)>,
    /// Whether the inline rename row is open and which node it was opened for.
    rename_open: bool,
    rename_target: Option<Node>,
    /// The name or path being typed in that row.
    rename_text: String,
    /// Whether the reopen rename field should take keyboard focus on the next draw.
    rename_focus: bool,
    /// Whether the inline texture rename row is open on the Textures tab.
    texture_rename_open: bool,
    texture_rename_text: String,
    /// Whether the texture rename field should take keyboard focus on the next draw.
    texture_rename_focus: bool,
    /// The texture role filter selected on the Textures tab (U205).
    texture_role: TextureRole,
    /// Whether the procedural texture generator form is open in the Textures inspector (Y30).
    generator_open: bool,
    /// The generator form's draft (Y30).
    generator: TextureGeneratorDraft,
    /// The selected procedural map key (`preset:<code>` or `saved:<name>`) (U205).
    procedural_selected: Option<String>,
    /// Which procedural gallery scope the left tree shows: 0 all, 1 built-in, 2 workspace (U205).
    procedural_scope: u8,
    /// Whether the record header's folder picker popup is open (U205).
    folder_open: bool,
    /// Whether the picker's new-folder name row is open (U205).
    folder_new_open: bool,
    /// The new folder name being typed in the picker (U205).
    folder_new_name: String,
    /// Whether the Emboss visual variation popup is open (U205).
    emboss_variation_open: bool,
    /// Whether the Emboss card's Save-as-map name row is open (U205).
    emboss_naming: bool,
    /// The name being typed for a saved procedural map (U205).
    emboss_name: String,
    /// Cached generated relief previews, keyed by a stable label (U205).
    emboss_previews: HashMap<String, (materials::Emboss, TextureHandle)>,
    /// The row to scroll into view on the next tree pass after a keyboard move (U205).
    tree_scroll_to: Option<Node>,
    /// Whether the tree's secondary library-actions popup menu is open.
    library_menu_open: bool,
    /// Non-refusal feedback naming the target node a library operation landed on.
    status: Option<String>,
    /// The material whose viewport pick is armed, while the window is hidden for the pick (U229).
    assign_pick: Option<MaterialId>,
    /// Whether the Materials tree shows only records used in the active scene (U230).
    scene_only: bool,
    /// The rectangle the window drew last frame, so the shell can highlight it (J37).
    last_rect: Option<egui::Rect>,
    /// The selected material's tree row rectangle this frame, when drawn.
    last_row_rect: Option<egui::Rect>,
    /// The selected material's centre card rectangle this frame, when drawn.
    last_card_rect: Option<egui::Rect>,
    /// The preview pane rectangle this frame, when drawn.
    last_preview_rect: Option<egui::Rect>,
}

impl MaterialWindow {
    /// A window that is not up.
    pub fn new() -> Self {
        Self {
            tab: Tab::Materials,
            live: true,
            resolution: 1024,
            samples: 12,
            exposure: PREVIEW_DEFAULT_EXPOSURE,
            ..Self::default()
        }
    }

    /// Whether the window is up.
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// The rectangle the window drew last frame, when it was open (J37).
    pub const fn last_rect(&self) -> Option<egui::Rect> {
        self.last_rect
    }

    /// The tab in front.
    pub const fn tab(&self) -> Tab {
        self.tab
    }

    /// Opens the window on `tab`, clearing transient inline rows and the tree search (U244).
    pub fn show_tab(&mut self, tab: Tab) {
        self.open();
        self.switch_tab(tab);
    }

    /// Switches the visible tab without reopening the window (the header's own tab click).
    fn switch_tab(&mut self, tab: Tab) {
        if self.tab == tab {
            return;
        }
        self.tab = tab;
        self.create_open = false;
        if tab == Tab::Textures {
            self.selection = Node::None;
            self.texture_selected = None;
            self.texture_rename_open = false;
            self.texture_rename_text.clear();
        }
        self.notice = None;
    }

    /// The material selected in the tree, if a material row is selected (U244).
    pub fn selected_material(&self) -> Option<MaterialId> {
        match self.selection {
            Node::Material(id) => Some(id),
            _ => None,
        }
    }

    /// The material rows the tree lists now, in drawing order after its search, scene filter and
    /// folded nodes (U244). Other tabs list no material rows.
    pub fn visible_rows(&self, library: &Catalog, used: &Use) -> Vec<MaterialRow> {
        if !self.open || self.tab != Tab::Materials {
            return Vec::new();
        }
        let needle = self.filter.trim().to_lowercase();
        flatten_material_tree(self, library, &needle, used)
            .into_iter()
            .filter_map(|node| match node {
                Node::Material(id) => library.get(id).map(|record| MaterialRow {
                    id,
                    name: record.name().to_owned(),
                    folder: record.group().map(str::to_owned),
                }),
                _ => None,
            })
            .collect()
    }

    /// The best rectangle for highlighting the selected material: its visible tree row, else its
    /// centre card, else the preview pane (U244).
    pub fn material_rect(&self) -> Option<egui::Rect> {
        if !self.open {
            return None;
        }
        self.last_row_rect.or(self.last_card_rect).or(self.last_preview_rect)
    }

    /// Opens the Materials tab on `id` or the exact `name`, unfolds the library and the folder that
    /// hold it, selects the record (standard, workspace or read-only), and queues its row to scroll
    /// into view. A missing or ambiguous selector returns a readable refusal and changes nothing
    /// (U244).
    pub fn reveal_material(
        &mut self,
        library: &Catalog,
        id: Option<MaterialId>,
        name: Option<&str>,
    ) -> Result<MaterialId, RevealError> {
        let record = match (id, name) {
            (Some(id), _) => library.get(id).ok_or(RevealError::MissingId(id))?.clone(),
            (None, Some(name)) => {
                let mut matching: Vec<&Material> = library.records().filter(|record| record.name() == name).collect();
                if matching.is_empty() {
                    return Err(RevealError::MissingName(name.to_owned()));
                }
                if matching.len() > 1 {
                    let mut ids: Vec<MaterialId> = matching.iter().map(|record| record.id()).collect();
                    ids.sort();
                    return Err(RevealError::AmbiguousName { name: name.to_owned(), ids });
                }
                matching.remove(0).clone()
            }
            (None, None) => return Err(RevealError::NoSelector),
        };
        let target = record.id();
        if self.dirty && self.selection != Node::Material(target) {
            return Err(RevealError::Unsaved);
        }
        self.show_tab(Tab::Materials);
        let source = library.source_of(target).map(materials::LibraryInfo::index);
        if let Some(index) = source {
            self.folded.remove(&format!("lib:{index}"));
            if let Some(group) = record.group() {
                let mut prefix = String::new();
                for part in group.split('/') {
                    if part.is_empty() {
                        continue;
                    }
                    if !prefix.is_empty() {
                        prefix.push('/');
                    }
                    prefix.push_str(part);
                    self.folded.remove(&format!("folder:{index}:{prefix}"));
                }
            }
        }
        let same_draft = self.selection == Node::Material(target) && self.dirty;
        if !same_draft {
            self.editing = Some(Editing::of(&record, library.is_editable(target)));
            self.dirty = false;
        }
        self.selection = Node::Material(target);
        self.assign_pick = None;
        self.notice = None;
        self.status = None;
        self.rename_open = false;
        self.rename_target = None;
        self.rename_text.clear();
        self.folder_naming = false;
        self.tree_scroll_to = Some(Node::Material(target));
        Ok(target)
    }

    /// Opens the window, keeping the record it was last left on.
    pub fn open(&mut self) {
        self.open = true;
        self.filter.clear();
        self.folder_naming = false;
        self.folder_name.clear();
        self.rename_open = false;
        self.rename_target = None;
        self.rename_text.clear();
        self.status = None;
        self.folder_open = false;
        self.folder_new_open = false;
        self.folder_new_name.clear();
        self.emboss_variation_open = false;
        self.emboss_naming = false;
        self.emboss_name.clear();
        self.generator_open = false;
        self.assign_pick = None;
        self.scene_only = false;
        if let Some(editing) = self.editing.as_ref()
            && self.selection == Node::None
        {
            self.selection = Node::Material(editing.id);
        }
    }

    /// Closes the window.
    pub fn close(&mut self) {
        self.open = false;
        self.filter.clear();
        self.folder_naming = false;
        self.folder_name.clear();
        self.create_open = false;
        self.rename_open = false;
        self.rename_target = None;
        self.rename_text.clear();
        self.texture_rename_open = false;
        self.texture_rename_text.clear();
        self.library_menu_open = false;
        self.status = None;
        self.texture_picture = None;
        self.folder_open = false;
        self.folder_new_open = false;
        self.folder_new_name.clear();
        self.emboss_variation_open = false;
        self.emboss_naming = false;
        self.emboss_name.clear();
        self.generator_open = false;
        self.assign_pick = None;
        self.scene_only = false;
    }

    /// Whether the library search field holds text.
    pub fn has_filter(&self) -> bool {
        !self.filter.trim().is_empty()
    }

    /// Clears the library search without closing the window.
    pub fn clear_filter(&mut self) {
        self.filter.clear();
    }

    /// The sentence the shell shows under the fields: a write that refused, or a library that did.
    pub fn refused(&mut self, sentence: impl Into<String>) {
        self.notice = Some(sentence.into());
        self.status = None;
    }

    /// The sentence the window shows, for a shell test that reads what the person reads.
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// Reports a library operation that landed, naming the target node (view feedback, no document).
    pub fn informed(&mut self, sentence: impl Into<String>) {
        self.status = Some(sentence.into());
        self.notice = None;
    }

    /// The last non-refusal sentence the tree action block drew, for a shell test.
    pub fn status(&self) -> Option<&str> {
        self.status.as_deref()
    }

    /// Moves the selection with a renamed folder and closes inline rows that named the old path.
    pub fn folder_renamed(&mut self, index: usize, from: &str, to: &str) {
        if let Node::Folder { library, path } = &mut self.selection
            && *library == index
        {
            if path == from {
                *path = to.to_owned();
            } else if let Some(rest) = path.strip_prefix(&format!("{from}/")) {
                *path = format!("{to}/{rest}");
            }
        }
        self.rename_open = false;
        self.rename_target = None;
        self.rename_text.clear();
    }

    /// Updates the open draft's folder after a tree drag-and-drop move landed on the library (U205).
    pub fn material_moved(&mut self, material: MaterialId, folder: &str) {
        if let Some(editing) = self.editing.as_mut()
            && editing.id == material
        {
            editing.group = folder.to_owned();
        }
    }

    /// Updates the open draft's name after a material rename landed on the library.
    pub fn material_renamed(&mut self, record: &Material) {
        if let Some(editing) = self.editing.as_mut()
            && editing.id == record.id()
        {
            editing.name = record.name().to_owned();
        }
        self.rename_open = false;
        self.rename_target = None;
        self.rename_text.clear();
    }

    /// Closes the texture rename row after a rename or a selection change.
    pub fn texture_renamed(&mut self, path: &str) {
        self.texture_selected = Some(path.to_owned());
        self.texture_rename_open = false;
        self.texture_rename_text.clear();
    }

    /// Offers the explicit upgrade of a refused workshop library, with the file, both schemas and
    /// the backup path the old bytes will be kept as (ADR 0306).
    pub fn offer_upgrade(&mut self, offer: UpgradeOffer) {
        self.upgrade = Some(offer);
    }

    /// The upgrade offer standing in the window, for a shell test that reads what the person reads.
    pub fn upgrade_offer(&self) -> Option<&UpgradeOffer> {
        self.upgrade.as_ref()
    }

    /// The sentence the upgrade banner shows, for a shell test that reads what the person reads.
    pub fn upgrade_notice(&self, lang: Lang) -> Option<String> {
        self.upgrade.as_ref().map(|offer| offer.sentence(lang))
    }

    /// A library loaded again: an offer for the older file no longer stands.
    pub fn library_loaded(&mut self) {
        self.upgrade = None;
        self.notice = None;
    }

    /// The record landed in the library: the draft is no longer a record being made.
    pub fn filed(&mut self, material: MaterialId) {
        self.notice = None;
        if let Some(editing) = self.editing.as_mut()
            && editing.id == material
        {
            editing.fresh = false;
        }
        self.dirty = false;
    }

    /// The picture the shell copied into the library's folder, named as the record carries it.
    pub fn picture(&mut self, path: impl Into<String>) {
        let Some(editing) = self.editing.as_mut() else {
            return;
        };
        editing.picture = path.into();
        editing.decor = true;
        self.dirty = true;
    }

    /// The normal map picture the shell copied into the library's folder.
    pub fn normal_picture(&mut self, path: impl Into<String>) {
        let Some(editing) = self.editing.as_mut() else {
            return;
        };
        editing.normal_picture = path.into();
        self.dirty = true;
    }

    /// The emission mask picture the shell copied into the library's folder (U201).
    pub fn mask_picture(&mut self, path: impl Into<String>) {
        let Some(editing) = self.editing.as_mut() else {
            return;
        };
        editing.light_mask = path.into();
        self.dirty = true;
    }

    /// A texture file imported into (or copied inside) the workspace library, selected on the
    /// Textures tab; the catalog's own listing finds the file, so nothing is remembered here (U202).
    pub fn texture_added(&mut self, path: impl Into<String>) {
        self.texture_selected = Some(path.into());
        self.notice = None;
        self.texture_rename_open = false;
        self.texture_rename_text.clear();
        self.generator_open = false;
    }

    /// Refreshes the editing draft when a generated picture was attached to that record (Y30).
    pub fn record_attached(&mut self, record: &Material) {
        if self.editing.as_ref().is_some_and(|editing| editing.id == record.id()) {
            self.editing = Some(Editing::of(record, true));
            self.dirty = false;
        }
    }

    /// Whether the generator form is open, for a shell test that reads the surface.
    pub fn generator_open(&self) -> bool {
        self.generator_open
    }

    /// The texture asset selected on the Textures tab, for a shell test and the preview image.
    pub fn texture_selected(&self) -> Option<&str> {
        self.texture_selected.as_deref()
    }

    /// A texture file was deleted: the selection leaves it and the rename row closes (U202).
    pub fn texture_removed(&mut self, path: &str) {
        if self.texture_selected.as_deref() == Some(path) {
            self.texture_selected = None;
            self.texture_picture = None;
        }
        self.texture_rename_open = false;
        self.texture_rename_text.clear();
    }

    /// The selected procedural map key, for a shell test or the procedural inspector (U205).
    pub fn procedural_selected(&self) -> Option<&str> {
        self.procedural_selected.as_deref()
    }

    /// Marks a just-saved procedural map selected in the gallery (U205).
    pub fn procedural_saved(&mut self, name: &str) {
        self.procedural_selected = Some(format!("saved:{}", name.trim()));
        self.procedural_scope = 0;
        self.notice = None;
    }

    /// Removes a deleted procedural map from the selection when it named it (U205).
    pub fn procedural_removed(&mut self, name: &str) {
        if self.procedural_selected.as_deref() == Some(format!("saved:{}", name.trim()).as_str()) {
            self.procedural_selected = None;
        }
    }

    /// The uploaded preview picture of the selected texture, re-uploaded only when the shell hands a
    /// new picture token or the paint's colour space changed (U202).
    fn texture_picture_texture(&mut self, ctx: &Context, texture: TexturePreview<'_>, colour: bool) -> TextureHandle {
        let fresh = self
            .texture_picture
            .as_ref()
            .is_some_and(|(path, token, held, _)| path == texture.path && *token == texture.token && *held == colour);
        if !fresh {
            let slot = if colour { TextureSlot::Decor } else { TextureSlot::Normal };
            let image = texture_display(texture.image, slot);
            let handle = ctx.load_texture(
                format!("texture-preview:{}:{}:{}", texture.path, texture.token, colour),
                image,
                egui::TextureOptions::LINEAR,
            );
            self.texture_picture = Some((texture.path.to_owned(), texture.token, colour, handle));
        }
        match self.texture_picture.as_ref() {
            Some((_, _, _, handle)) => handle.clone(),
            None => {
                ctx.load_texture("texture-preview:empty", egui::ColorImage::default(), egui::TextureOptions::LINEAR)
            }
        }
    }

    /// Selects a record in the window, after a copy or a new file landed.
    pub fn select(&mut self, record: &Material) {
        self.assign_pick = None;
        self.editing = Some(Editing::of(record, true));
        self.selection = Node::Material(record.id());
        self.notice = None;
        self.status = None;
        self.rename_open = false;
        self.rename_target = None;
        self.dirty = false;
    }

    /// Removes a record deleted elsewhere, so the fields stop showing it.
    pub fn forget(&mut self, material: MaterialId) {
        if self.assign_pick == Some(material) {
            self.assign_pick = None;
        }
        if self.editing.as_ref().is_some_and(|editing| editing.id == material) {
            self.editing = None;
            self.dirty = false;
        }
        if self.selection == Node::Material(material) {
            self.selection = Node::None;
        }
    }

    /// The record the fields hold, if any, so a shell test can name what is on screen.
    pub fn editing(&self) -> Option<MaterialId> {
        self.editing.as_ref().map(|editing| editing.id)
    }

    /// Whether the fields hold edits that have not been saved yet, for a shell test.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// The material whose viewport pick is armed, or `None` while the window is shown normally (U229).
    pub fn assign_armed(&self) -> Option<MaterialId> {
        self.assign_pick
    }

    /// Whether the Materials tree is filtered to the active scene's used records (U230).
    pub const fn scene_only(&self) -> bool {
        self.scene_only
    }

    /// The material id the shell may arm in the active viewport: only a saved, clean library record.
    pub fn assign_material(&self, library: &Catalog) -> Option<MaterialId> {
        let id = self.assign_pick?;
        if self.dirty || library.get(id).is_none() {
            return None;
        }
        let editing = self.editing.as_ref()?;
        (editing.id == id && !editing.fresh).then_some(id)
    }

    /// Cancels the armed viewport pick without touching the library or the document (U229).
    pub fn cancel_assign(&mut self) {
        self.assign_pick = None;
    }

    /// A successful viewport pick: the arm ends and the window names the node it landed on (U229).
    pub fn assigned(&mut self, material_name: &str, node_name: &str, lang: Lang) {
        self.assign_pick = None;
        self.informed(Message::MaterialAssignDone.with(lang, [material_name, node_name]));
    }

    /// The 3D preview's current view, so the shell traces the same camera the window draws.
    pub fn preview_view(&self) -> PreviewView {
        self.view
    }

    /// The preview shape selected in the right pane: view state only.
    pub const fn preview_shape(&self) -> PreviewShape {
        self.shape
    }

    /// The preview environment selected in the right pane: view state only.
    pub const fn preview_environment(&self) -> PreviewEnvironment {
        self.environment
    }

    /// The preview model the Model shape shows: view state only (U203).
    pub fn preview_model(&self) -> &PreviewModel {
        &self.model
    }

    /// The preview picture's resolution in pixels: view state only (U203).
    pub const fn preview_resolution(&self) -> u32 {
        self.resolution
    }

    /// The preview's samples per pixel: view state only (U205).
    pub const fn preview_samples(&self) -> u32 {
        self.samples
    }

    /// The preview's exposure multiplier: view state only (U205).
    pub const fn preview_exposure(&self) -> f32 {
        self.exposure
    }

    /// Quarter turns added to the Model mesh: view state only (U205).
    pub const fn preview_model_turn(&self) -> u8 {
        self.model_turn
    }

    /// Whether the preview follows the draft live, view state only (U203).
    pub const fn preview_live(&self) -> bool {
        self.live
    }

    /// Whether the preview stays pinned to the asset it showed, view state only (U203).
    pub const fn preview_pinned(&self) -> bool {
        self.pinned
    }

    /// A model file the shell's picker answered: shown on the Model shape from now on (U203).
    pub fn preview_model_picked(&mut self, path: PathBuf) {
        self.model = PreviewModel::User(path);
        self.shape = PreviewShape::Model;
        self.notice = None;
    }

    /// Takes a single preview-frame request made by the toolbar (U203 reads it).
    pub fn take_render_once(&mut self) -> bool {
        std::mem::take(&mut self.render_once)
    }

    /// Offers one small decor picture for the tree chip, uploaded lazily when drawn.
    pub fn thumbnail(&mut self, material: MaterialId, path: &str, image: egui::ColorImage) {
        self.thumbnails.entry((material.get(), path.to_owned())).or_insert(image);
    }

    /// The uploaded chip texture for a record and picture path, if the shell offered one.
    fn thumbnail_texture(&mut self, ctx: &Context, material: MaterialId, path: &str) -> Option<TextureHandle> {
        let key = (material.get(), path.to_owned());
        if let Some(texture) = self.thumbnail_textures.get(&key) {
            return Some(texture.clone());
        }
        let image = self.thumbnails.get(&key)?;
        let texture =
            ctx.load_texture(format!("material-chip-{}-{}", key.0, path), image.clone(), egui::TextureOptions::LINEAR);
        self.thumbnail_textures.insert(key, texture.clone());
        Some(texture)
    }

    /// Offers one larger picture for the material window's channel preview tiles and map slots,
    /// beside the small list chip (U207).
    pub fn preview_picture(&mut self, material: MaterialId, path: &str, image: egui::ColorImage) {
        let key = (material.get(), path.to_owned());
        self.preview_picture_textures.remove(&key);
        self.preview_pictures.insert(key, image);
    }

    /// The uploaded preview-tile texture for a record and picture path, if the shell offered one.
    fn preview_picture_texture(&mut self, ctx: &Context, material: MaterialId, path: &str) -> Option<TextureHandle> {
        let key = (material.get(), path.to_owned());
        if let Some(texture) = self.preview_picture_textures.get(&key) {
            return Some(texture.clone());
        }
        let image = self.preview_pictures.get(&key)?.clone();
        let texture =
            ctx.load_texture(format!("material-picture-{}-{}", key.0, path), image, egui::TextureOptions::LINEAR);
        self.preview_picture_textures.insert(key, texture.clone());
        Some(texture)
    }

    /// Offers one small picture of a texture asset for the Textures tab gallery (U204).
    ///
    /// The shell decodes the asset once and hands the thumbnail over; the window uploads it when the
    /// card is first drawn, like a material chip. Replacing the picture under the same path drops
    /// the uploaded handle so the next frame uploads the new texels.
    pub fn texture_thumbnail(&mut self, source: usize, path: &str, image: egui::ColorImage) {
        let key = (source, path.to_owned());
        self.texture_thumb_textures.remove(&key);
        self.texture_thumbnails.insert(key, image);
    }

    /// Forgets every texture thumbnail when the catalog snapshot is swapped, so a replaced picture
    /// is decoded and uploaded again (U204).
    pub fn clear_texture_thumbnails(&mut self) {
        self.texture_thumbnails.clear();
        self.texture_thumb_textures.clear();
    }

    /// The uploaded gallery thumbnail for one texture asset, when the shell offered one.
    fn texture_thumbnail_texture(&mut self, ctx: &Context, source: usize, path: &str) -> Option<TextureHandle> {
        let key = (source, path.to_owned());
        if let Some(texture) = self.texture_thumb_textures.get(&key) {
            return Some(texture.clone());
        }
        let image = self.texture_thumbnails.get(&key)?.clone();
        let texture = ctx.load_texture(format!("texture-card-{source}-{path}"), image, egui::TextureOptions::LINEAR);
        self.texture_thumb_textures.insert(key, texture.clone());
        Some(texture)
    }

    /// The draft record the fields currently describe, for the shell's 3D preview and for tests.
    pub fn draft(&self) -> Option<Material> {
        self.editing.as_ref().and_then(|editing| editing.record().ok())
    }

    /// The texture the fallback swatch draws, uploading the picture the first time it is shown.
    fn texture(&mut self, ctx: &Context, preview: Option<Preview<'_>>) -> Option<TextureHandle> {
        let preview = preview?;
        let key = (preview.material.get(), preview.picture.to_owned());
        if let Some(texture) = self.textures.get(&key) {
            return Some(texture.clone());
        }
        let image = preview.image?;
        let texture = ctx.load_texture(
            format!("decor-{}-{}", preview.material.get(), preview.picture),
            image.clone(),
            egui::TextureOptions::LINEAR_REPEAT,
        );
        self.textures.insert(key, texture.clone());
        Some(texture)
    }

    /// The texture of the 3D preview the shell handed over, uploaded once per token.
    fn render_texture(&mut self, ctx: &Context, preview: Option<Preview<'_>>) -> Option<TextureHandle> {
        let render = preview?.render?;
        if let Some((token, texture)) = self.render_texture.as_ref()
            && *token == render.token
        {
            return Some(texture.clone());
        }
        let texture = ctx.load_texture(
            format!("material-preview-{}", render.token),
            render.image.clone(),
            egui::TextureOptions::LINEAR,
        );
        self.render_texture = Some((render.token, texture.clone()));
        Some(texture)
    }

    /// Clears the uploaded chip and preview-tile textures after a catalog revision or a picture
    /// replacement (U205, U207).
    pub fn clear_material_thumbnails(&mut self) {
        self.thumbnails.clear();
        self.thumbnail_textures.clear();
        self.preview_pictures.clear();
        self.preview_picture_textures.clear();
    }

    /// The generated relief preview for `key`, regenerating the texture only when the emboss
    /// descriptor changed (U205).
    fn emboss_texture(&mut self, ctx: &Context, key: &str, emboss: &Emboss) -> TextureHandle {
        if let Some((held, texture)) = self.emboss_previews.get(key)
            && held == emboss
        {
            return texture.clone();
        }
        let image = emboss_preview_image(emboss);
        let texture = ctx.load_texture(format!("material-emboss:{key}"), image, egui::TextureOptions::LINEAR);
        self.emboss_previews.insert(key.to_owned(), (emboss.clone(), texture.clone()));
        texture
    }

    /// The changes the fields made this frame, applied to the window once the record is put back.
    fn absorbed(&mut self, flags: Flags) {
        self.dirty |= flags.dirty;
        if flags.dirty {
            self.notice = None;
            self.status = None;
            self.assign_pick = None;
        }
    }
}

/// What the fields asked for this frame, kept out of the window while the record is borrowed.
#[derive(Clone, Copy, Debug, Default)]
struct Flags {
    /// A number or a name moved.
    dirty: bool,
}

impl Flags {
    /// A typed or dragged value moved.
    fn typed(&mut self, _ui: &Ui) {
        self.dirty = true;
    }

    /// A switch was pressed: the same draft, saved by the button.
    fn switched(&mut self, ui: &Ui) {
        self.typed(ui);
    }
}

/// Draws the window and returns the one act it is due, if any.
pub fn show(
    ctx: &Context,
    window: &mut MaterialWindow,
    library: &Catalog,
    used: &Use,
    preview: Option<Preview<'_>>,
    texture: Option<TexturePreview<'_>>,
) -> Option<Act> {
    if !window.open {
        return None;
    }
    window.last_row_rect = None;
    window.last_card_rect = None;
    window.last_preview_rect = None;
    let lang = crate::language(ctx);
    if let Some(editing) = window.editing.as_ref()
        && !editing.fresh
        && library.get(editing.id).is_none()
    {
        window.editing = None;
    }
    if let Some(id) = window.assign_pick {
        let valid = window.assign_material(library).is_some();
        if !valid {
            window.assign_pick = None;
        } else {
            let name = window
                .editing
                .as_ref()
                .filter(|editing| editing.id == id)
                .map(|editing| editing.name.clone())
                .or_else(|| library.get(id).map(|record| record.name().to_owned()))
                .unwrap_or_default();
            let mut cancel = false;
            egui::Area::new(Id::unique("material.assign_hint"))
                .order(egui::Order::Foreground)
                .anchor(Align2::CENTER_TOP, egui::vec2(0.0, 72.0))
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(theme::panel(ui))
                        .stroke(Stroke::new(1.0, theme::line(ui)))
                        .corner_radius(egui::CornerRadius::same(theme::RADIUS))
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(Message::MaterialAssignArmed.with(lang, [name])).strong());
                                if ui
                                    .button(Message::Cancel.text(lang))
                                    .on_hover_text(Message::MaterialAssignCancelHint.text(lang))
                                    .clicked()
                                {
                                    cancel = true;
                                }
                            });
                        });
                });
            if cancel {
                window.assign_pick = None;
            }
            return None;
        }
    }
    if let Node::Material(id) = window.selection
        && window.editing.as_ref().is_none_or(|editing| editing.id != id)
        && library.get(id).is_none()
    {
        window.selection = Node::None;
    }
    let mut open = true;
    let mut act = None;
    let shown = Window::new(Message::MaterialsTitle.text(lang))
        .id(Id::unique("material_window"))
        .order(egui::Order::Foreground)
        .open(&mut open)
        .default_size(egui::vec2(WIDTH, HEIGHT))
        .min_width(MIN_WIDTH)
        .min_height(MIN_HEIGHT)
        .resizable(true)
        .show(ctx, |ui| {
            if window.upgrade.is_some() {
                upgrade_banner(ui, window, lang, &mut act);
                ui.add_space(theme::STEP);
                ui.separator();
            }
            ui.horizontal(|ui| {
                for tab in Tab::ALL {
                    let selected = window.tab == tab;
                    let response = ui.selectable_label(selected, tab.label(lang));
                    crate::targets::register(
                        ui.ctx(),
                        crate::targets::Target::new(
                            format!("ui.materials.tab.{}", tab.word()),
                            tab.label(lang),
                            crate::targets::TargetKind::Tab,
                        )
                        .value(if selected { "active" } else { "inactive" })
                        .rect(response.rect.is_positive().then_some(response.rect)),
                    );
                    if response.clicked() && !selected {
                        window.switch_tab(tab);
                    }
                }
            });
            ui.separator();
            // A resizable egui window follows its content (`desired_size.max(last_content_size)`),
            // so the three columns are measured from constants and the centre takes the remainder
            // once; no column asks for the available height or adds its siblings back into a
            // minimum (X164). The bounded ScrollAreas below fill their own columns.
            let available = ui.available_width();
            // Leave the scroll gutter out of the computed centre so a scrollbar that appears on a
            // later frame cannot raise the content minimum by its own width (X164).
            let slack = ui.spacing().scroll.bar_width;
            let centre = (available - TREE_WIDTH - PREVIEW_WIDTH - 2.0 * GAP - slack).max(CENTRE_MIN);
            // The three columns share one measured body height, so each bounded ScrollArea fills a
            // known column instead of asking the window for its own height (X164).
            let body = (ui.available_height() - 2.0).max(200.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.allocate_ui_with_layout(
                    egui::vec2(TREE_WIDTH, body),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.set_width(TREE_WIDTH);
                        tree_pane(ui, window, library, used, &mut act);
                    },
                );
                ui.add_space(GAP);
                ui.allocate_ui_with_layout(egui::vec2(centre, body), egui::Layout::top_down(egui::Align::LEFT), |ui| {
                    ui.set_width(centre);
                    centre_pane(ui, window, library, used, &mut act);
                });
                ui.add_space(GAP);
                ui.allocate_ui_with_layout(
                    egui::vec2(PREVIEW_WIDTH, body),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.set_width(PREVIEW_WIDTH);
                        preview_pane(ui, window, library, preview, texture, &mut act);
                    },
                );
            });
        });
    window.last_rect = shown.as_ref().map(|shown| shown.response.rect);
    if let Some(rect) = window.last_rect {
        crate::targets::register(
            ctx,
            crate::targets::Target::new(
                crate::targets::ids::SURFACE_MATERIALS,
                Message::MaterialsTitle.text(lang),
                crate::targets::TargetKind::Surface,
            )
            .value(format!("tab={}", window.tab.word()))
            .rect(rect.is_positive().then_some(rect)),
        );
    }
    window.open = open;
    if !window.open {
        window.textures.clear();
        window.render_texture = None;
        return None;
    }
    act
}

/// The upgrade offer across the top of the window: the reason, the file and the two explicit acts.
fn upgrade_banner(ui: &mut Ui, window: &mut MaterialWindow, lang: Lang, act: &mut Option<Act>) {
    let Some(offer) = window.upgrade.clone() else {
        return;
    };
    egui::Frame::new()
        .fill(theme::panel(ui))
        .stroke(Stroke::new(1.0, theme::line(ui)))
        .corner_radius(egui::CornerRadius::same(theme::RADIUS))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.label(RichText::new(Message::MaterialsUpgradeHeading.text(lang)).strong().color(theme::warn(ui)));
            ui.add(egui::Label::new(RichText::new(offer.sentence(lang)).small().color(theme::text_dim(ui))).wrap());
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(Message::MaterialsUpgradeLibrary.text(lang))
                    .on_hover_text(Message::MaterialsUpgradeLibraryHint.text(lang))
                    .clicked()
                {
                    *act = Some(Act::UpgradeLibrary);
                }
                if ui
                    .button(Message::MaterialsKeepStandard.text(lang))
                    .on_hover_text(Message::MaterialsKeepStandardHint.text(lang))
                    .clicked()
                {
                    window.upgrade = None;
                    *act = Some(Act::KeepStandard);
                }
            });
        });
}

/// The display name of one library in the current language.
fn library_name(info: &materials::LibraryInfo, lang: Lang) -> String {
    match info.kind() {
        LibraryKind::Standard => Message::MaterialsLibraryStandard.text(lang).to_owned(),
        LibraryKind::Workspace => Message::MaterialsLibraryWorkspace.text(lang).to_owned(),
        LibraryKind::Scene => Message::MaterialsLibraryScene.text(lang).to_owned(),
        LibraryKind::External { .. } => info.name().to_owned(),
    }
}

/// The library source at `index`, when the catalog holds it.
fn info_at(library: &Catalog, index: usize) -> Option<&materials::LibraryInfo> {
    library.sources().find(|info| info.index() == index)
}

/// The source a creation targets when no node names one: the workspace, else the first library.
fn default_source(library: &Catalog) -> Option<usize> {
    library
        .sources()
        .find(|info| *info.kind() == LibraryKind::Workspace)
        .or_else(|| library.sources().next())
        .map(materials::LibraryInfo::index)
}

/// The tree node the creation and folder actions target, as (library source, folder path, display).
fn creation_target(window: &MaterialWindow, library: &Catalog, lang: Lang) -> (Option<usize>, String, String) {
    let (index, path) = match &window.selection {
        Node::Library(index) => (Some(*index), String::new()),
        Node::Folder { library, path } => (Some(*library), path.clone()),
        Node::Material(id) => {
            let index = library.source_of(*id).map(materials::LibraryInfo::index).or_else(|| default_source(library));
            let path = library.get(*id).and_then(Material::group).unwrap_or("").to_owned();
            (index, path)
        }
        Node::None => (default_source(library), String::new()),
    };
    let display = match index.and_then(|index| info_at(library, index)) {
        Some(info) => {
            let name = library_name(info, lang);
            if path.is_empty() { name } else { format!("{name} / {}", path.replace('/', " / ")) }
        }
        None => String::new(),
    };
    (index, path, display)
}

/// One tree row's disclosure chevron: an arrow that folds the node, separate from its label.
fn chevron(ui: &mut Ui, open: bool, hint: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(14.0, ROW_HEIGHT), Sense::click());
    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.painter().rect_filled(rect, theme::RADIUS, theme::control_hover(ui));
        }
        let centre = rect.center();
        let ink = if response.hovered() { theme::text(ui) } else { theme::text_dim(ui) };
        let points = if open {
            vec![
                pos2(centre.x - 3.5, centre.y - 2.0),
                pos2(centre.x + 3.5, centre.y - 2.0),
                pos2(centre.x, centre.y + 2.6),
            ]
        } else {
            vec![
                pos2(centre.x - 2.0, centre.y - 3.5),
                pos2(centre.x + 2.6, centre.y),
                pos2(centre.x - 2.0, centre.y + 3.5),
            ]
        };
        ui.painter().add(egui::Shape::convex_polygon(points, ink, Stroke::NONE));
    }
    response.on_hover_text(hint).clicked()
}

/// The left column: search, typed creation and folder actions, then one bounded tree scroll.
fn tree_pane(ui: &mut Ui, window: &mut MaterialWindow, library: &Catalog, used: &Use, act: &mut Option<Act>) {
    let lang = crate::language(ui.ctx());
    let search_hint = match window.tab {
        Tab::Materials => Message::MaterialSearch.text(lang),
        Tab::Textures => Message::MaterialsTexturesSearch.text(lang),
        Tab::Procedural => Message::MaterialsProceduralSearch.text(lang),
    };
    ui.add(egui::TextEdit::singleline(&mut window.filter).hint_text(search_hint).desired_width(f32::INFINITY));
    if window.tab == Tab::Materials {
        let toggle = ui
            .add(
                egui::Button::new(RichText::new(Message::MaterialsSceneFilter.text(lang)).small())
                    .selected(window.scene_only)
                    .min_size(egui::vec2(ui.available_width(), ROW_HEIGHT)),
            )
            .on_hover_text(Message::MaterialsSceneFilterHint.text(lang));
        if toggle.clicked() {
            window.scene_only = !window.scene_only;
            window.notice = None;
        }
    }
    let needle = window.filter.trim().to_lowercase();
    let matching = match window.tab {
        Tab::Materials => library
            .records()
            .filter(|record| {
                matches_record(record, &needle) && (!window.scene_only || used.scene.contains(&record.id()))
            })
            .count(),
        Tab::Textures => library.texture_assets().iter().filter(|asset| texture_matches(asset, &needle)).count(),
        Tab::Procedural => {
            procedural_entries(library, lang).iter().filter(|entry| procedural_matches(entry, &needle)).count()
        }
    };
    let count_line = match window.tab {
        Tab::Materials => plural_count(matching, Message::MaterialPickerCountOne, Message::MaterialPickerCount, lang),
        Tab::Textures => textures_count(matching, lang),
        Tab::Procedural => {
            plural_count(matching, Message::MaterialsProceduralCountOne, Message::MaterialsProceduralCount, lang)
        }
    };
    ui.label(RichText::new(count_line).small().color(theme::text_dim(ui)));
    if library.is_empty() && window.tab == Tab::Materials {
        ui.label(RichText::new(Message::MaterialsEmpty.text(lang)).color(theme::text_dim(ui)));
    } else if window.tab == Tab::Materials && window.scene_only && used.scene.is_empty() {
        ui.label(RichText::new(Message::MaterialsSceneEmpty.text(lang)).small().color(theme::text_dim(ui)));
    } else if matching == 0 {
        let empty = if window.tab == Tab::Materials && window.scene_only {
            Message::MaterialsSceneNoMatch
        } else {
            Message::MaterialPickerNoMatch
        };
        ui.label(RichText::new(empty.text(lang)).small().color(theme::text_dim(ui)));
    }
    if window.tab == Tab::Procedural {
        let entries = procedural_entries(library, lang);
        egui::ScrollArea::vertical().id_salt("material.procedural_tree").auto_shrink([false, false]).show(ui, |ui| {
            let rows = [
                (0u8, Message::MaterialsTextureRoleAll, entries.len()),
                (1, Message::MaterialsProceduralBuiltin, EmbossPreset::ALL.len()),
                (2, Message::MaterialsProceduralWorkspace, entries.iter().filter(|entry| !entry.builtin).count()),
            ];
            for (scope, label, count) in rows {
                let text = format!("{} ({count})", label.text(lang));
                let selected = window.procedural_scope == scope;
                let hint = label.text(lang).to_owned();
                if selectable_row(ui, ui.available_width(), selected, &text, &hint).clicked() {
                    window.procedural_scope = scope;
                    window.notice = None;
                }
            }
        });
        return;
    }
    creation_controls(ui, window, library, lang, act);
    if window.tab == Tab::Materials
        && !ui.ctx().text_edit_focused()
        && !window.folder_open
        && !window.rename_open
        && !window.folder_naming
    {
        let mut direction = 0isize;
        ui.input_mut(|input| {
            if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                direction = 1;
            }
            if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                direction = -1;
            }
        });
        if direction != 0 {
            let nodes = flatten_material_tree(window, library, &needle, used);
            if !nodes.is_empty() {
                let current = nodes.iter().position(|node| *node == window.selection);
                let index = match current {
                    Some(index) => (index as isize + direction).rem_euclid(nodes.len() as isize) as usize,
                    None if direction > 0 => 0,
                    None => nodes.len() - 1,
                };
                let target = nodes[index].clone();
                match target.clone() {
                    Node::Material(id) => {
                        if let Some(record) = library.get(id).cloned() {
                            open_record(window, library, &record, lang);
                        }
                    }
                    other => select_node(window, other, lang),
                }
                if window.selection == target {
                    window.tree_scroll_to = Some(target);
                }
            }
        }
    }
    ui.add_space(theme::STEP);
    egui::ScrollArea::vertical().id_salt("material.tree").auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        if window.tab == Tab::Textures {
            let assets = library.texture_assets();
            texture_tree(ui, window, library, &assets, &needle, lang);
            return;
        }
        if window.tab == Tab::Materials {
            for &missing in &used.missing {
                if library.get(missing).is_some() {
                    continue;
                }
                let sentence = Message::MaterialMissing.with(lang, [missing.get()]);
                let button =
                    ui.add(egui::Button::new(RichText::new(sentence).color(theme::danger(ui))).frame(false).truncate());
                if button.on_hover_text(Message::MaterialMissingCreate.text(lang)).clicked() {
                    open_fresh(window, library, missing, lang, MaterialKind::Surface, "");
                }
            }
        }
        let tree_needle = if window.tab == Tab::Materials { needle.as_str() } else { "" };
        for info in library.sources() {
            let index = info.index();
            let records: Vec<&Material> = library
                .records_of(index)
                .filter(|record| {
                    (tree_needle.is_empty() || matches_record(record, tree_needle))
                        && (!window.scene_only || used.scene.contains(&record.id()))
                })
                .collect();
            let folders = folders_of(library, index, &records, !window.scene_only);
            if (!tree_needle.is_empty() || window.scene_only) && records.is_empty() && folders.is_empty() {
                continue;
            }
            library_node(ui, window, library, info, &records, &folders, tree_needle, used, lang, act);
        }
    });
}

/// The payload of one material-tree drag: the workspace record being moved (U205).
#[derive(Clone, Copy, Debug)]
struct MaterialDrag {
    id: MaterialId,
}

/// The visible tree rows in drawing order, used by the keyboard arrows (U205).
fn flatten_material_tree(window: &MaterialWindow, library: &Catalog, needle: &str, used: &Use) -> Vec<Node> {
    fn push_folder(
        out: &mut Vec<Node>,
        window: &MaterialWindow,
        library: usize,
        path: &str,
        folders: &[String],
        records: &[&Material],
        needle: &str,
    ) {
        out.push(Node::Folder { library, path: path.to_owned() });
        let key = format!("folder:{library}:{path}");
        let open = !needle.is_empty() || !window.folded.contains(&key);
        if !open {
            return;
        }
        for child in folders.iter().filter(|folder| child_name(folder, path).is_some()) {
            push_folder(out, window, library, child, folders, records, needle);
        }
        for record in records.iter().filter(|record| record.group() == Some(path)) {
            out.push(Node::Material(record.id()));
        }
    }

    let mut out = Vec::new();
    let tree_needle = needle;
    for info in library.sources() {
        let index = info.index();
        let records: Vec<&Material> = library
            .records_of(index)
            .filter(|record| {
                (tree_needle.is_empty() || matches_record(record, tree_needle))
                    && (!window.scene_only || used.scene.contains(&record.id()))
            })
            .collect();
        let folders = folders_of(library, index, &records, !window.scene_only);
        if (!tree_needle.is_empty() || window.scene_only) && records.is_empty() && folders.is_empty() {
            continue;
        }
        out.push(Node::Library(index));
        let key = format!("lib:{index}");
        let open = !tree_needle.is_empty() || !window.folded.contains(&key);
        if !open {
            continue;
        }
        for folder in folders.iter().filter(|folder| child_name(folder, "").is_some()) {
            push_folder(&mut out, window, index, folder, &folders, &records, tree_needle);
        }
        for record in records.iter().filter(|record| record.group().is_none_or(str::is_empty)) {
            out.push(Node::Material(record.id()));
        }
    }
    out
}

/// Whether a workspace record may be moved to a folder by drag or picker (U205).
fn material_movable(library: &Catalog, id: MaterialId) -> bool {
    library.source_of(id).is_some_and(|info| *info.kind() == LibraryKind::Workspace)
        || (library.is_standard(id) && library.overridden(id))
}

/// Handles a material drop on a library or folder row bound to `folder` (empty for library root).
fn accept_material_drop(
    window: &mut MaterialWindow,
    library: &Catalog,
    lang: Lang,
    row: &Response,
    target_workspace: bool,
    folder: &str,
    act: &mut Option<Act>,
) {
    if !target_workspace {
        return;
    }
    if let Some(drag) = row.dnd_release_payload::<MaterialDrag>() {
        let Some(record) = library.get(drag.id) else { return };
        let current = record.group().unwrap_or("");
        if current == folder {
            return;
        }
        if window.dirty && window.editing.as_ref().is_some_and(|editing| editing.id == drag.id) {
            window.notice = Some(Message::MaterialUnsaved.text(lang).to_owned());
            return;
        }
        *act = Some(Act::MoveMaterial { id: drag.id, folder: folder.to_owned() });
        window.notice = None;
    }
}

/// What the tree's inline rename row acts on, resolved from the selected node.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RenameTarget {
    /// A folder path in the workspace library.
    Folder { library: usize, from: String, initial: String, display: String },
    /// A connected external library's display name.
    Library { path: PathBuf, initial: String, display: String },
    /// A workspace material record.
    Material { id: MaterialId, initial: String, display: String },
}

/// Resolves the selected node into a rename target, or `None` when it is read-only here.
fn rename_target_for(window: &MaterialWindow, library: &Catalog, lang: Lang) -> Option<RenameTarget> {
    match &window.selection {
        Node::Folder { library: index, path } => {
            let info = info_at(library, *index)?;
            if *info.kind() != LibraryKind::Workspace {
                return None;
            }
            let source = library_name(info, lang);
            Some(RenameTarget::Folder {
                library: *index,
                from: path.clone(),
                initial: path.clone(),
                display: format!("{source} / {}", path.replace('/', " / ")),
            })
        }
        Node::Library(index) => {
            let info = info_at(library, *index)?;
            let LibraryKind::External { path } = info.kind() else {
                return None;
            };
            let name = info.name().to_owned();
            Some(RenameTarget::Library { path: path.clone(), initial: name.clone(), display: name })
        }
        Node::Material(id) => {
            let info = library.source_of(*id)?;
            if info.kind() != &LibraryKind::Workspace {
                return None;
            }
            let record = library.get(*id)?;
            Some(RenameTarget::Material {
                id: *id,
                initial: record.name().to_owned(),
                display: format!("{} ({})", record.name(), Message::MaterialId.with(lang, [id.get()])),
            })
        }
        Node::None => None,
    }
}

/// The creation and library actions above the tree: the target node, one typed Create asset menu
/// and a compact row of icon actions (folder, rename, save-as, library menu) so the tree keeps its
/// height (ADR 0319, U204).
fn creation_controls(ui: &mut Ui, window: &mut MaterialWindow, library: &Catalog, lang: Lang, act: &mut Option<Act>) {
    let (target_index, target_path, target_display) = creation_target(window, library, lang);
    if !target_display.is_empty() {
        let label = Message::MaterialsCreateIn.with(lang, [target_display.clone()]);
        ui.add(egui::Label::new(RichText::new(label).small().color(theme::text_dim(ui))).truncate())
            .on_hover_text(target_display.clone());
    }
    // One typed creation menu, separate from folder creation (ADR 0319).
    let menu_label = format!("{} ▾", Message::MaterialsCreateAsset.text(lang));
    let anchor =
        ui.add_sized(egui::vec2(ui.available_width().max(0.0), ROW_HEIGHT), egui::Button::new(menu_label).truncate());
    if anchor.clicked() {
        window.create_open = !window.create_open;
    }
    let mut open = window.create_open;
    let mut chosen: Option<MaterialKind> = None;
    let mut import_texture = false;
    let mut generate_texture = false;
    egui::Popup::from_response(&anchor)
        .id(Id::unique("material.create_menu"))
        .open_bool(&mut open)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .align(egui::RectAlign::BOTTOM_START)
        .gap(2.0)
        .show(|ui| match window.tab {
            Tab::Materials => {
                let has_id = library.next_id().is_some();
                let reason = Message::MaterialNoFreeId.text(lang);
                for (kind, label, hint) in [
                    (
                        MaterialKind::Surface,
                        Message::SectionSurface.text(lang),
                        Message::MaterialsCreateSurfaceHint.text(lang),
                    ),
                    (
                        MaterialKind::Light,
                        Message::SectionLight.text(lang),
                        Message::MaterialsCreateLightHint.text(lang),
                    ),
                ] {
                    let button = ui.add_enabled(has_id, egui::Button::new(label));
                    if crate::icons::hinted(button, if has_id { hint } else { reason }, has_id).clicked() {
                        chosen = Some(kind);
                    }
                }
            }
            Tab::Textures => {
                let button = ui.button(Message::MaterialsCreateTexture.text(lang));
                if button.on_hover_text(Message::MaterialsCreateTextureHint.text(lang)).clicked() {
                    import_texture = true;
                }
                let generate = ui.button(Message::MaterialsGenerateTexture.text(lang));
                if generate.on_hover_text(Message::MaterialsGenerateTextureHint.text(lang)).clicked() {
                    generate_texture = true;
                }
            }
            Tab::Procedural => {}
        });
    window.create_open = open && chosen.is_none() && !import_texture && !generate_texture;
    if let Some(kind) = chosen {
        window.create_open = false;
        let Some(id) = library.next_id() else {
            window.refused(Message::MaterialNoFreeId.text(lang));
            return;
        };
        let group = if target_index
            .and_then(|index| info_at(library, index))
            .is_some_and(|info| *info.kind() == LibraryKind::Workspace)
        {
            target_path.as_str()
        } else {
            ""
        };
        open_fresh(window, library, id, lang, kind, group);
    }
    if import_texture {
        window.create_open = false;
        *act = Some(Act::ImportTexture);
    }
    if generate_texture {
        window.create_open = false;
        window.generator_open = true;
        window.texture_rename_open = false;
        if window.generator.target.trim().is_empty() {
            window.generator.target = format!("{}.png", window.generator.family.default_name());
        }
    }

    let selected = window.selection.clone();
    let candidate = if window.tab == Tab::Materials { rename_target_for(window, library, lang) } else { None };
    let can_folder = window.tab == Tab::Materials
        && target_index
            .and_then(|index| info_at(library, index))
            .is_some_and(|info| *info.kind() == LibraryKind::Workspace);
    let folder_label =
        if can_folder { Message::MaterialsNewFolder.text(lang) } else { Message::MaterialsReadOnly.text(lang) };
    let unavailable = if window.dirty {
        Message::MaterialUnsaved.text(lang).to_owned()
    } else {
        Message::MaterialsRenameUnavailable.text(lang).to_owned()
    };
    let can_rename = candidate.is_some() && !window.dirty;
    let rename_label = if can_rename { Message::MaterialsRenameNode.text(lang) } else { unavailable.as_str() };
    let mut folder_clicked = false;
    let mut rename_clicked = false;
    let mut save_as_clicked = false;
    let mut menu_anchor: Option<Response> = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        if window.tab == Tab::Materials {
            let folder = crate::icons::icon_button_sized(
                ui,
                crate::icons::actions::ADD,
                ICON_CELL,
                14.0,
                folder_label,
                can_folder,
                window.folder_naming,
            );
            if folder.clicked() {
                folder_clicked = true;
            }
            let rename = crate::icons::icon_button_sized(
                ui,
                crate::icons::actions::RENAME,
                ICON_CELL,
                14.0,
                rename_label,
                can_rename,
                window.rename_open && candidate.is_some(),
            );
            if rename.clicked() {
                rename_clicked = true;
            }
        }
        let save_as = crate::icons::icon_button_sized(
            ui,
            crate::icons::actions::FILE_SAVE,
            ICON_CELL,
            14.0,
            Message::MaterialsSaveLibraryAs.text(lang),
            true,
            false,
        );
        if save_as.clicked() {
            save_as_clicked = true;
        }
        let menu_label = Message::MaterialsLibraryMenu.text(lang).trim_end_matches(" ▾").trim();
        let menu = crate::icons::icon_button_sized(
            ui,
            crate::icons::actions::MORE,
            ICON_CELL,
            14.0,
            menu_label,
            true,
            window.library_menu_open,
        );
        if menu.clicked() {
            window.library_menu_open = !window.library_menu_open;
        }
        menu_anchor = Some(menu);
    });
    if save_as_clicked {
        *act = Some(Act::SaveLibraryAs);
    }

    if folder_clicked {
        window.folder_naming = true;
        window.folder_name.clear();
    }
    if window.tab == Tab::Materials && window.folder_naming {
        ui.add(
            egui::TextEdit::singleline(&mut window.folder_name)
                .hint_text(Message::MaterialsFolderName.text(lang))
                .desired_width(f32::INFINITY),
        );
        ui.horizontal(|ui| {
            let name = window.folder_name.trim().to_owned();
            let create = ui.add_enabled(!name.is_empty(), egui::Button::new(Message::MaterialsCreateFolder.text(lang)));
            if create.clicked() {
                let path = if target_path.is_empty() { name.clone() } else { format!("{target_path}/{name}") };
                let exists =
                    target_index.is_some_and(|index| library.folders_of(index).iter().any(|folder| folder == &path));
                if exists {
                    window.refused(Message::MaterialsFolderExists.with(lang, [path]));
                } else {
                    *act = Some(Act::CreateFolder { parent: target_path.clone(), name });
                    if let Some(library) = target_index {
                        window.selection = Node::Folder { library, path };
                    }
                    window.folder_naming = false;
                    window.folder_name.clear();
                }
            }
            if ui.button(Message::Cancel.text(lang)).clicked() {
                window.folder_naming = false;
                window.folder_name.clear();
            }
        });
    }

    if rename_clicked && let Some(target) = candidate.clone() {
        window.rename_open = true;
        window.rename_target = Some(selected.clone());
        window.rename_focus = true;
        window.rename_text = match &target {
            RenameTarget::Folder { initial, .. }
            | RenameTarget::Library { initial, .. }
            | RenameTarget::Material { initial, .. } => initial.clone(),
        };
        window.folder_naming = false;
        window.notice = None;
    }
    if window.tab == Tab::Materials && window.rename_open && window.rename_target.as_ref() == Some(&selected) {
        let display = match &candidate {
            Some(RenameTarget::Folder { display, .. })
            | Some(RenameTarget::Library { display, .. })
            | Some(RenameTarget::Material { display, .. }) => Some(display.clone()),
            None => None,
        };
        if let Some(display) = display {
            let label = Message::MaterialsRenameIn.with(lang, [display.clone()]);
            ui.add(egui::Label::new(RichText::new(label).small().color(theme::text_dim(ui))).truncate())
                .on_hover_text(display);
            let rename_field = ui.add(
                egui::TextEdit::singleline(&mut window.rename_text)
                    .hint_text(Message::MaterialsRenameField.text(lang))
                    .desired_width(f32::INFINITY),
            );
            if window.rename_focus {
                rename_field.request_focus();
                window.rename_focus = false;
            }
            ui.horizontal(|ui| {
                let typed = window.rename_text.trim().to_owned();
                let confirm =
                    ui.add_enabled(!typed.is_empty(), egui::Button::new(Message::MaterialsRenameConfirm.text(lang)));
                if confirm.clicked() {
                    match &candidate {
                        Some(RenameTarget::Folder { library: index, from, .. }) => {
                            let to = if typed.contains('/') {
                                typed.trim_matches('/').to_owned()
                            } else if let Some((parent, _)) = from.rsplit_once('/') {
                                format!("{parent}/{typed}")
                            } else {
                                typed.clone()
                            };
                            *act = Some(Act::RenameFolder { library: *index, from: from.clone(), to });
                            window.rename_open = false;
                            window.rename_target = None;
                            window.rename_text.clear();
                        }
                        Some(RenameTarget::Library { path, .. }) => {
                            *act = Some(Act::RenameLibrary { path: path.clone(), name: typed.clone() });
                            window.rename_open = false;
                            window.rename_target = None;
                            window.rename_text.clear();
                        }
                        Some(RenameTarget::Material { id, .. }) => {
                            *act = Some(Act::RenameMaterial { id: *id, name: typed.clone() });
                            window.rename_open = false;
                            window.rename_target = None;
                            window.rename_text.clear();
                        }
                        None => {}
                    }
                }
                if ui.button(Message::Cancel.text(lang)).clicked() {
                    window.rename_open = false;
                    window.rename_target = None;
                    window.rename_text.clear();
                }
            });
        }
    }

    if let Some(anchor) = menu_anchor {
        let mut menu_open = window.library_menu_open;
        let mut menu_act: Option<Act> = None;
        egui::Popup::from_response(&anchor)
            .id(Id::unique("material.library_menu"))
            .open_bool(&mut menu_open)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .align(egui::RectAlign::BOTTOM_START)
            .gap(2.0)
            .show(|ui| {
                for (label, hint, chosen) in [
                    (
                        Message::MaterialsExportArchive.text(lang),
                        Message::MaterialsExportArchiveHint.text(lang),
                        Act::ExportArchive,
                    ),
                    (
                        Message::MaterialsImportArchive.text(lang),
                        Message::MaterialsImportArchiveHint.text(lang),
                        Act::ImportArchive,
                    ),
                    (
                        Message::MaterialsConnectLibrary.text(lang),
                        Message::MaterialsConnectLibraryHint.text(lang),
                        Act::ConnectLibrary,
                    ),
                ] {
                    if ui.button(label).on_hover_text(hint).clicked() {
                        menu_act = Some(chosen);
                    }
                }
            });
        window.library_menu_open = menu_open && menu_act.is_none();
        if let Some(chosen) = menu_act {
            window.library_menu_open = false;
            *act = Some(chosen);
        }
    }
    if let Some(status) = window.status.clone() {
        ui.add(egui::Label::new(RichText::new(status).small().color(theme::text_dim(ui))).wrap());
    }
    if let Some(notice) = window.notice.clone() {
        ui.add(egui::Label::new(RichText::new(notice).small().color(theme::danger(ui))).wrap());
    }
}

/// Starts a new draft record of `kind` under `id`, filing it in `group`.
fn open_fresh(
    window: &mut MaterialWindow,
    library: &Catalog,
    id: MaterialId,
    lang: Lang,
    kind: MaterialKind,
    group: &str,
) {
    let _ = library;
    let mut editing = Editing::new_of_kind(id, lang, kind);
    editing.group = group.to_owned();
    window.editing = Some(editing);
    window.selection = Node::Material(id);
    window.dirty = true;
    window.notice = None;
    window.status = None;
    window.rename_open = false;
    window.rename_target = None;
    window.folder_naming = false;
}

/// Whether a record matches the tree's search text: its name, its number or its folder.
fn matches_record(record: &Material, needle: &str) -> bool {
    needle.is_empty()
        || record.name().to_lowercase().contains(needle)
        || record.id().get().to_string().contains(needle)
        || record.group().is_some_and(|group| group.to_lowercase().contains(needle))
}

/// Every folder path of one source: the library's own list, each record's group and the parents.
fn folders_of(library: &Catalog, index: usize, records: &[&Material], include_empty: bool) -> Vec<String> {
    let mut set: BTreeSet<String> = BTreeSet::new();
    let mut insert = |folder: &str| {
        let mut prefix = String::new();
        for part in folder.split('/') {
            if part.is_empty() {
                continue;
            }
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            set.insert(prefix.clone());
        }
    };
    if include_empty {
        for folder in library.folders_of(index) {
            insert(folder);
        }
    }
    for record in records {
        if let Some(group) = record.group() {
            insert(group);
        }
    }
    set.into_iter().collect()
}

/// Whether a folder path is directly inside `parent`; its own name is the path's last segment.
fn child_name<'a>(path: &'a str, parent: &str) -> Option<&'a str> {
    if parent.is_empty() {
        (!path.contains('/')).then_some(path)
    } else {
        path.strip_prefix(parent).and_then(|rest| rest.strip_prefix('/')).filter(|rest| !rest.contains('/'))
    }
}

/// One selectable tree row whose label is left-aligned and truncated with a tooltip.
fn selectable_row(ui: &mut Ui, width: f32, selected: bool, text: &str, hint: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width.max(0.0), ROW_HEIGHT), Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter_at(rect);
        if selected {
            painter.rect_filled(rect, theme::RADIUS, theme::accent_fill(ui));
            painter.rect_filled(Rect::from_min_size(rect.min, egui::vec2(2.0, rect.height())), 1, theme::accent(ui));
        } else if response.hovered() {
            painter.rect_filled(rect, theme::RADIUS, theme::control_hover(ui));
        }
        let colour = theme::text_dim(ui);
        let galley = egui::WidgetText::from(RichText::new(text).strong().small().color(colour)).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            (rect.width() - 8.0).max(0.0),
            egui::TextStyle::Body,
        );
        painter.galley(pos2(rect.left() + 4.0, rect.center().y - 0.5 * galley.size().y), galley, colour);
    }
    response.on_hover_text(hint)
}

/// One library node of the tree: its header row and, unless folded, its folders and records.
#[allow(clippy::too_many_arguments)]
fn library_node(
    ui: &mut Ui,
    window: &mut MaterialWindow,
    library: &Catalog,
    info: &materials::LibraryInfo,
    records: &[&Material],
    folders: &[String],
    needle: &str,
    used: &Use,
    lang: Lang,
    act: &mut Option<Act>,
) {
    let index = info.index();
    let key = format!("lib:{index}");
    let mut open = !needle.is_empty() || !window.folded.contains(&key);
    let selected = window.selection == Node::Library(index);
    let mut toggle = false;
    let mut disconnected: Option<PathBuf> = None;
    let external_path = match info.kind() {
        LibraryKind::External { path } => Some(path.clone()),
        _ => None,
    };
    let disconnect_text = Message::MaterialsDisconnect.text(lang);
    let disconnect_width = if external_path.is_some() {
        let galley =
            ui.painter().layout_no_wrap(disconnect_text.to_owned(), FontId::proportional(11.0), theme::text_dim(ui));
        (galley.size().x + ui.spacing().button_padding.x * 2.0 + 6.0).min(ui.available_width() * 0.45)
    } else {
        0.0
    };
    let total = ui.available_width().max(0.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if chevron(ui, open, Message::MaterialFoldLibraryHint.text(lang)) {
            toggle = true;
        }
        ui.add_space(2.0);
        let external = if external_path.is_some() { disconnect_width + 2.0 } else { 0.0 };
        let label_width = (total - 16.0 - external).max(0.0);
        let title = library_name(info, lang);
        let hint = format!("{title}\n{}", Message::MaterialFoldLibraryHint.text(lang));
        let text = format!("{title} ({})", records.len());
        let row = selectable_row(ui, label_width, selected, &text, &hint);
        let node = Node::Library(index);
        if window.tree_scroll_to.as_ref() == Some(&node) {
            row.scroll_to_me(Some(egui::Align::Center));
            window.tree_scroll_to = None;
        }
        let target_workspace = *info.kind() == LibraryKind::Workspace;
        accept_material_drop(window, library, lang, &row, target_workspace, "", act);
        if target_workspace && row.dnd_hover_payload::<MaterialDrag>().is_some() {
            let rect = row.rect.shrink(1.0);
            ui.painter_at(rect).rect_stroke(
                rect,
                theme::RADIUS,
                Stroke::new(1.0, theme::accent(ui)),
                StrokeKind::Inside,
            );
        }
        if row.clicked() {
            select_node(window, node, lang);
        }
        if let Some(path) = external_path {
            ui.add_space(2.0);
            let button = ui.add_sized(
                egui::vec2(disconnect_width, ROW_HEIGHT),
                egui::Button::new(RichText::new(disconnect_text).small()).frame(false).truncate(),
            );
            if button.on_hover_text(path.display().to_string()).clicked() {
                disconnected = Some(path);
            }
        }
    });
    if toggle {
        if window.folded.remove(&key) {
            open = true;
        } else {
            window.folded.insert(key);
            return;
        }
    }
    if let Some(path) = disconnected {
        *act = Some(Act::Disconnect(path));
    }
    if !open {
        return;
    }
    for folder in folders.iter().filter(|folder| !folder.contains('/')) {
        folder_node(ui, window, library, index, folder, 1, records, folders, needle, used, lang, act);
    }
    for record in records.iter().filter(|record| record.group().unwrap_or("").is_empty()) {
        record_row(ui, window, library, record, 1, used, lang);
    }
}

/// One folder node of the tree: its header row, nested folders and its own records.
#[allow(clippy::too_many_arguments)]
fn folder_node(
    ui: &mut Ui,
    window: &mut MaterialWindow,
    library: &Catalog,
    index: usize,
    path: &str,
    depth: usize,
    records: &[&Material],
    folders: &[String],
    needle: &str,
    used: &Use,
    lang: Lang,
    act: &mut Option<Act>,
) {
    let key = format!("folder:{index}:{path}");
    let mut open = !needle.is_empty() || !window.folded.contains(&key);
    let selected = window.selection == Node::Folder { library: index, path: path.to_owned() };
    let name = path.rsplit('/').next().unwrap_or(path);
    let own = records.iter().filter(|record| record.group() == Some(path)).count();
    let children: Vec<&String> = folders.iter().filter(|folder| child_name(folder, path).is_some()).collect();
    let mut toggle = false;
    let total = ui.available_width().max(0.0);
    let indent = (depth.saturating_sub(1) as f32) * 10.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(indent);
        if chevron(ui, open, Message::MaterialFoldFolderHint.text(lang)) {
            toggle = true;
        }
        ui.add_space(2.0);
        let width = (total - indent - 16.0).max(0.0);
        let hint = format!("{path}\n{}", Message::MaterialFoldFolderHint.text(lang));
        let text = format!("{name} ({own})");
        let row = selectable_row(ui, width, selected, &text, &hint);
        let node = Node::Folder { library: index, path: path.to_owned() };
        if window.tree_scroll_to.as_ref() == Some(&node) {
            row.scroll_to_me(Some(egui::Align::Center));
            window.tree_scroll_to = None;
        }
        let target_workspace = info_at(library, index).is_some_and(|info| *info.kind() == LibraryKind::Workspace);
        accept_material_drop(window, library, lang, &row, target_workspace, path, act);
        if target_workspace && row.dnd_hover_payload::<MaterialDrag>().is_some() {
            let rect = row.rect.shrink(1.0);
            ui.painter_at(rect).rect_stroke(
                rect,
                theme::RADIUS,
                Stroke::new(1.0, theme::accent(ui)),
                StrokeKind::Inside,
            );
        }
        if row.clicked() {
            select_node(window, node, lang);
        }
    });
    if toggle {
        if window.folded.remove(&key) {
            open = true;
        } else {
            window.folded.insert(key);
            return;
        }
    }
    if !open {
        return;
    }
    for child in children {
        folder_node(ui, window, library, index, child, depth + 1, records, folders, needle, used, lang, act);
    }
    for record in records.iter().filter(|record| record.group() == Some(path)) {
        record_row(ui, window, library, record, depth + 1, used, lang);
    }
}

/// Selects a tree node; a dirty draft refuses to be left behind with a readable sentence.
fn select_node(window: &mut MaterialWindow, node: Node, lang: Lang) {
    if window.selection == node {
        return;
    }
    window.assign_pick = None;
    if window.dirty {
        window.notice = Some(Message::MaterialUnsaved.text(lang).to_owned());
        return;
    }
    window.selection = node;
    window.notice = None;
    window.rename_open = false;
    window.rename_target = None;
    window.folder_naming = false;
    window.texture_rename_open = false;
}

/// Opens a record in the draft, guarding an unsaved one and refusing a dirty switch with a sentence.
fn open_record(window: &mut MaterialWindow, library: &Catalog, record: &Material, lang: Lang) {
    let id = record.id();
    if window.selection == Node::Material(id) {
        return;
    }
    window.assign_pick = None;
    if window.dirty {
        window.notice = Some(Message::MaterialUnsaved.text(lang).to_owned());
        return;
    }
    window.editing = Some(Editing::of(record, library.is_editable(id)));
    window.selection = Node::Material(id);
    window.notice = None;
    window.rename_open = false;
    window.rename_target = None;
    window.folder_naming = false;
    window.dirty = false;
}

/// One record of the tree: its colour or decor chip, its name, its number and its selection ink.
fn record_row(
    ui: &mut Ui,
    window: &mut MaterialWindow,
    library: &Catalog,
    record: &Material,
    depth: usize,
    used: &Use,
    lang: Lang,
) {
    let selected = window.selection == Node::Material(record.id());
    let (colour, picture) = if let Some(editing) = window.editing.as_ref()
        && editing.id == record.id()
        && selected
    {
        let picture =
            (editing.base && editing.decor && !editing.picture.trim().is_empty()).then(|| editing.picture.clone());
        let colour = if editing.base { editing.colour } else { record.base().map_or([0.6, 0.6, 0.6], Base::colour) };
        (colour, picture)
    } else {
        let base = record.base();
        let picture = base.and_then(Base::decor).map(|decor| decor.picture().to_owned());
        (base.map_or([0.6, 0.6, 0.6], Base::colour), picture)
    };
    let chip_texture = picture
        .as_deref()
        .filter(|path| !path.trim().is_empty())
        .and_then(|path| window.thumbnail_texture(ui.ctx(), record.id(), path));
    let indent = (depth.saturating_sub(1) as f32) * 10.0;
    let width = (ui.available_width() - indent).max(0.0);
    let (rect, response) = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(indent);
            ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), Sense::click_and_drag())
        })
        .inner;
    if window.tree_scroll_to.as_ref() == Some(&Node::Material(record.id())) {
        ui.scroll_to_rect(rect, Some(egui::Align::Center));
        window.tree_scroll_to = None;
    }
    if !ui.is_rect_visible(rect) {
        return;
    }
    crate::targets::register(
        ui.ctx(),
        crate::targets::Target::new(
            format!("ui.materials.row.{}", record.id().get()),
            record.name(),
            crate::targets::TargetKind::Row,
        )
        .value(if selected { "selected" } else { "listed" })
        .rect(rect.is_positive().then_some(rect)),
    );
    if selected {
        window.last_row_rect = Some(rect);
        crate::targets::register(
            ui.ctx(),
            crate::targets::Target::new(
                crate::targets::ids::MATERIAL_ROW,
                record.name(),
                crate::targets::TargetKind::Row,
            )
            .value(record.id().get().to_string())
            .rect(rect.is_positive().then_some(rect)),
        );
    }
    let painter = ui.painter_at(rect);
    if selected {
        painter.rect_filled(rect, theme::RADIUS, theme::accent_fill(ui));
        painter.rect_filled(Rect::from_min_size(rect.min, egui::vec2(2.0, rect.height())), 1, theme::accent(ui));
    } else if response.hovered() {
        painter.rect_filled(rect, theme::RADIUS, theme::control_hover(ui));
    }
    let chip = Rect::from_min_size(rect.min + egui::vec2(3.0, 4.0), egui::vec2(12.0, 12.0));
    if let Some(texture) = chip_texture {
        painter.image(texture.id(), chip, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), ink(colour));
    } else {
        painter.rect_filled(chip, 2, ink(colour));
    }
    painter.rect_stroke(chip, 2, Stroke::new(1.0, theme::line(ui)), StrokeKind::Inside);
    let modified = library.overridden(record.id());
    let number = if modified {
        format!("{} *", Message::MaterialNumber.with(lang, [record.id().get()]))
    } else {
        Message::MaterialNumber.with(lang, [record.id().get()])
    };
    let number_colour = if modified { theme::accent(ui) } else { theme::text_dim(ui) };
    let number_galley = painter.layout_no_wrap(number, FontId::proportional(10.5), number_colour);
    let number_x = rect.right() - 4.0 - number_galley.size().x;
    let name_left = chip.right() + 6.0;
    let name_width = (number_x - 6.0 - name_left).max(0.0);
    let name_colour = theme::text(ui);
    let name_galley = egui::WidgetText::from(RichText::new(record.name()).size(12.0).color(name_colour)).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        name_width,
        egui::TextStyle::Body,
    );
    let elided = name_galley.elided;
    painter.galley(pos2(name_left, rect.center().y - 0.5 * name_galley.size().y), name_galley, name_colour);
    painter.galley(pos2(number_x, rect.center().y - 0.5 * number_galley.size().y), number_galley, number_colour);
    let mut hint: String = match used.of(record.id()) {
        [] => Message::MaterialNamedByNone.text(lang).to_owned(),
        names => Message::MaterialNamedBy.with(lang, [names.join(", ")]),
    };
    if modified {
        hint.push_str(" · ");
        hint.push_str(Message::MaterialModified.text(lang));
    }
    if material_movable(library, record.id()) {
        hint.push_str(" · ");
        hint.push_str(Message::MaterialDragHint.text(lang));
        response.dnd_set_drag_payload(MaterialDrag { id: record.id() });
    }
    if elided {
        hint = format!("{}\n{hint}", record.name());
    }
    if response.on_hover_text(hint).clicked() {
        open_record(window, library, record, lang);
    }
}

/// The centre pane: the selected record's settings, a folder's contents or the textures list.
fn centre_pane(ui: &mut Ui, window: &mut MaterialWindow, library: &Catalog, used: &Use, act: &mut Option<Act>) {
    let lang = crate::language(ui.ctx());
    if window.tab == Tab::Textures {
        textures_centre(ui, window, library, act, lang);
        return;
    }
    if window.tab == Tab::Procedural {
        procedural_centre(ui, window, library, lang);
        return;
    }
    if matches!(window.selection, Node::Material(_)) {
        window.last_card_rect = Some(ui.max_rect());
    }
    if window.selection == Node::None {
        if let Some(editing) = window.editing.as_ref() {
            window.selection = Node::Material(editing.id);
        } else if let Some(record) =
            library.records().find(|record| library.is_editable(record.id())).or_else(|| library.records().next())
        {
            window.editing = Some(Editing::of(record, library.is_editable(record.id())));
            window.selection = Node::Material(record.id());
        }
    }
    match window.selection.clone() {
        Node::Folder { library: index, path } => {
            folder_view(ui, window, library, index, Some(&path), lang);
        }
        Node::Library(index) => {
            folder_view(ui, window, library, index, None, lang);
        }
        Node::Material(id) => {
            let has = window.editing.as_ref().is_some_and(|editing| editing.id == id);
            if !has {
                let record = library.get(id).cloned();
                if let Some(record) = record {
                    window.editing = Some(Editing::of(&record, library.is_editable(id)));
                } else {
                    ui.label(RichText::new(Message::MaterialsEmpty.text(lang)).color(theme::text_dim(ui)));
                    return;
                }
            }
            let Some(mut editing) = window.editing.take() else {
                return;
            };
            let mut flags = Flags::default();
            record_settings(ui, window, library, used, &mut editing, &mut flags, act, lang);
            if window.editing.is_none() && window.selection == Node::None {
                // Deleting or discarding the draft cleared the selection; nothing is left to keep.
                return;
            }
            window.absorbed(flags);
            if window.editing.as_ref().is_none_or(|held| held.id != editing.id) {
                window.editing = Some(editing);
            } else if let Some(held) = window.editing.as_mut() {
                *held = editing;
            }
        }
        Node::None => {
            ui.label(RichText::new(Message::MaterialsEmpty.text(lang)).color(theme::text_dim(ui)));
        }
    }
}

/// A folder or library selection's contents in the centre: name, count and one row per record.
fn folder_view(
    ui: &mut Ui,
    window: &mut MaterialWindow,
    library: &Catalog,
    index: usize,
    folder: Option<&str>,
    lang: Lang,
) {
    let Some(info) = info_at(library, index) else {
        return;
    };
    let source = library_name(info, lang);
    let title = match folder {
        Some(path) => path.rsplit('/').next().unwrap_or(path).to_owned(),
        None => source.clone(),
    };
    let breadcrumb = match folder {
        Some(path) => format!("{source} / {}", path.replace('/', " / ")),
        None => source,
    };
    ui.add(egui::Label::new(RichText::new(title).strong()).truncate());
    ui.add(egui::Label::new(RichText::new(breadcrumb).small().color(theme::text_dim(ui))).truncate());
    let records: Vec<&Material> = library
        .records_of(index)
        .filter(|record| match folder {
            Some(path) => {
                let group = record.group().unwrap_or("");
                group == path || group.starts_with(&format!("{path}/"))
            }
            None => true,
        })
        .collect();
    ui.label(
        RichText::new(plural_count(
            records.len(),
            Message::MaterialsFolderCountOne,
            Message::MaterialsFolderCount,
            lang,
        ))
        .small()
        .color(theme::text_dim(ui)),
    );
    ui.separator();
    if records.is_empty() {
        ui.label(RichText::new(Message::MaterialsFolderEmpty.text(lang)).color(theme::text_dim(ui)));
        return;
    }
    egui::ScrollArea::vertical().id_salt("material.folder").auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for record in records {
            contents_row(ui, window, library, record, lang);
        }
    });
}

/// One record of a folder contents table: chip, name, type and id; a click opens the settings.
fn contents_row(ui: &mut Ui, window: &mut MaterialWindow, library: &Catalog, record: &Material, lang: Lang) {
    let selected = window.selection == Node::Material(record.id());
    let base = record.base();
    let colour = base.map_or([0.6, 0.6, 0.6], Base::colour);
    let width = ui.available_width().max(0.0);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), Sense::click());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter_at(rect);
    if selected {
        painter.rect_filled(rect, theme::RADIUS, theme::accent_fill(ui));
        painter.rect_filled(Rect::from_min_size(rect.min, egui::vec2(340.0, rect.height())), 1, theme::accent(ui));
    } else if response.hovered() {
        painter.rect_filled(rect, theme::RADIUS, theme::control_hover(ui));
    }
    let chip = Rect::from_min_size(rect.min + egui::vec2(3.0, 4.72), egui::vec2(12.0, 12.0));
    painter.rect_filled(chip, 2, ink(colour));
    painter.rect_stroke(chip, 2, Stroke::new(1.0, theme::line(ui)), StrokeKind::Inside);
    let kind = match record.kind() {
        MaterialKind::Surface => Message::SectionSurface,
        MaterialKind::Light => Message::SectionLight,
    };
    let kind_text = kind.text(lang);
    let id_text = Message::MaterialId.with(lang, [record.id().get()]);
    let kind_galley = painter.layout_no_wrap(kind_text.to_owned(), FontId::proportional(10.5), theme::text_dim(ui));
    let id_galley = painter.layout_no_wrap(id_text, FontId::proportional(10.5), theme::text_dim(ui));
    let id_x = rect.right() - 4.0 - id_galley.size().x;
    let kind_x = id_x - 8.0 - kind_galley.size().x;
    painter.galley(pos2(kind_x, rect.center().y - 0.5 * kind_galley.size().y), kind_galley, theme::text_dim(ui));
    painter.galley(pos2(id_x, rect.center().y - 0.5 * id_galley.size().y), id_galley, theme::text_dim(ui));
    let name_left = chip.right() + 6.0;
    let name_width = (kind_x - 6.0 - name_left).max(0.0);
    let name_galley = egui::WidgetText::from(RichText::new(record.name()).size(12.0).color(theme::text(ui)))
        .into_galley(ui, Some(egui::TextWrapMode::Truncate), name_width, egui::TextStyle::Body);
    painter.galley(pos2(name_left, rect.center().y - 0.5 * name_galley.size().y), name_galley, theme::text(ui));
    if response.on_hover_text(record.name()).clicked() {
        open_record(window, library, record, lang);
    }
}

/// The texture folders of one source's matching assets, every parent path included, sorted.
fn texture_folders(assets: &[&TextureAsset]) -> Vec<String> {
    let mut folders = BTreeSet::new();
    for asset in assets {
        let folder = asset.folder();
        if folder.is_empty() {
            continue;
        }
        let mut prefix = String::new();
        for part in folder.split('/') {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            folders.insert(prefix.clone());
        }
    }
    folders.into_iter().collect()
}

/// Whether a texture asset matches the search text: its path, its library or a material naming it.
fn texture_matches(asset: &TextureAsset, needle: &str) -> bool {
    needle.is_empty()
        || asset.path().to_lowercase().contains(needle)
        || asset.library().to_lowercase().contains(needle)
        || asset.links().iter().any(|link| link.name.to_lowercase().contains(needle))
}

/// Whether a texture asset lies under the selected tree node on the Textures tab.
fn texture_in_node(asset: &TextureAsset, node: &Node) -> bool {
    match node {
        Node::Library(index) => asset.source() == *index,
        Node::Folder { library, path } => {
            asset.source() == *library && (asset.folder() == path || asset.folder().starts_with(&format!("{path}/")))
        }
        _ => true,
    }
}

/// The Textures tab's own tree: each library that holds texture assets and its `textures/` folders.
fn texture_tree(
    ui: &mut Ui,
    window: &mut MaterialWindow,
    library: &Catalog,
    assets: &[TextureAsset],
    needle: &str,
    lang: Lang,
) {
    for info in library.sources() {
        if matches!(info.kind(), LibraryKind::Scene) {
            continue;
        }
        let index = info.index();
        let source: Vec<&TextureAsset> =
            assets.iter().filter(|asset| asset.source() == index && texture_matches(asset, needle)).collect();
        if !needle.is_empty() && source.is_empty() {
            continue;
        }
        let key = format!("texlib:{index}");
        let mut open = !needle.is_empty() || !window.folded.contains(&key);
        let selected = window.selection == Node::Library(index);
        let title = library_name(info, lang);
        let hint = format!("{title}\n{}", Message::MaterialFoldLibraryHint.text(lang));
        let text = format!("{title} ({})", source.len());
        let total = ui.available_width().max(0.0);
        let mut toggle = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if chevron(ui, open, Message::MaterialFoldLibraryHint.text(lang)) {
                toggle = true;
            }
            ui.add_space(2.0);
            let label_width = (total - 16.0).max(0.0);
            if selectable_row(ui, label_width, selected, &text, &hint).clicked() {
                window.selection = Node::Library(index);
                window.texture_selected = None;
                window.notice = None;
                window.texture_rename_open = false;
                window.texture_rename_text.clear();
            }
        });
        if toggle {
            if window.folded.remove(&key) {
                open = true;
            } else {
                window.folded.insert(key);
                continue;
            }
        }
        if !open {
            continue;
        }
        let folders = texture_folders(&source);
        for folder in folders.iter().filter(|folder| !folder.contains('/')) {
            texture_folder_node(ui, window, index, folder, 1, &source, &folders, lang);
        }
    }
}

/// One `textures/` folder node of the Textures tab's tree: its chevron, its label and its children.
#[allow(clippy::too_many_arguments)]
fn texture_folder_node(
    ui: &mut Ui,
    window: &mut MaterialWindow,
    index: usize,
    path: &str,
    depth: usize,
    assets: &[&TextureAsset],
    folders: &[String],
    lang: Lang,
) {
    let key = format!("texfolder:{index}:{path}");
    let needle = window.filter.trim().to_lowercase();
    let mut open = !needle.is_empty() || !window.folded.contains(&key);
    let selected = window.selection == Node::Folder { library: index, path: path.to_owned() };
    let name = path.rsplit('/').next().unwrap_or(path);
    let own = assets.iter().filter(|asset| asset.folder() == path).count();
    let children: Vec<&String> = folders.iter().filter(|folder| child_name(folder, path).is_some()).collect();
    let mut toggle = false;
    let total = ui.available_width().max(0.0);
    let indent = (depth.saturating_sub(1) as f32) * 10.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(indent);
        if chevron(ui, open, Message::MaterialFoldFolderHint.text(lang)) {
            toggle = true;
        }
        ui.add_space(2.0);
        let width = (total - indent - 16.0).max(0.0);
        let hint = format!("{path}\n{}", Message::MaterialFoldFolderHint.text(lang));
        let text = format!("{name} ({own})");
        if selectable_row(ui, width, selected, &text, &hint).clicked() {
            window.selection = Node::Folder { library: index, path: path.to_owned() };
            window.texture_selected = None;
            window.notice = None;
            window.texture_rename_open = false;
            window.texture_rename_text.clear();
        }
    });
    if toggle {
        if window.folded.remove(&key) {
            open = true;
        } else {
            window.folded.insert(key);
            return;
        }
    }
    if !open {
        return;
    }
    for child in children {
        texture_folder_node(ui, window, index, child, depth + 1, assets, folders, lang);
    }
}

/// One procedural relief map in the Procedural tab: built-in preset or saved workspace map (U205).
#[derive(Clone)]
struct ProceduralEntry {
    key: String,
    name: String,
    emboss: Emboss,
    builtin: bool,
}

/// Every procedural map in the gallery order: built-ins first, then saved workspace maps.
fn procedural_entries(library: &Catalog, lang: Lang) -> Vec<ProceduralEntry> {
    let mut entries: Vec<ProceduralEntry> = EmbossPreset::ALL
        .iter()
        .filter_map(|preset| {
            let code = preset.code().to_ascii_uppercase();
            Some(ProceduralEntry {
                key: format!("preset:{code}"),
                name: format!("{} · {}", code, emboss_preset_title(*preset, lang)),
                emboss: Emboss::preset(*preset).ok()?,
                builtin: true,
            })
        })
        .collect();
    for map in library.procedural() {
        entries.push(ProceduralEntry {
            key: format!("saved:{}", map.name()),
            name: map.name().to_owned(),
            emboss: map.emboss().clone(),
            builtin: false,
        });
    }
    entries
}

/// Whether one procedural map matches the current search text.
fn procedural_matches(entry: &ProceduralEntry, needle: &str) -> bool {
    needle.is_empty() || entry.name.to_lowercase().contains(needle)
}

/// Paints one procedural gallery card with its real relief preview (U205).
fn procedural_card(ui: &mut Ui, window: &mut MaterialWindow, entry: &ProceduralEntry, lang: Lang) {
    let selected = window.procedural_selected.as_deref() == Some(entry.key.as_str());
    let texture = window.emboss_texture(ui.ctx(), &entry.key, &entry.emboss);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(TEXTURE_CARD_WIDTH, TEXTURE_CARD_HEIGHT), Sense::click());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter_at(rect);
    let fill = if selected {
        theme::accent_fill(ui)
    } else if response.hovered() {
        theme::control_hover(ui)
    } else {
        theme::panel(ui)
    };
    painter.rect_filled(rect, theme::RADIUS, fill);
    let border = if selected { theme::accent(ui) } else { theme::line(ui) };
    painter.rect_stroke(rect, theme::RADIUS, Stroke::new(1.0, border), StrokeKind::Inside);
    if selected {
        painter.rect_filled(Rect::from_min_size(rect.min, egui::vec2(2.0, rect.height())), 1, theme::accent(ui));
    }
    let thumb =
        Rect::from_min_size(rect.min + egui::vec2(4.0, 4.0), egui::vec2(TEXTURE_CARD_WIDTH - 8.0, TEXTURE_CARD_THUMB));
    painter.rect_filled(thumb, 3, theme::control(ui));
    paint_relief_cover(&painter, &texture, thumb.shrink(1.0), theme::picture(ui));
    let left = rect.left() + 8.0;
    let max_width = (rect.width() - 16.0).max(10.0);
    let title = egui::WidgetText::from(RichText::new(entry.name.as_str()).size(12.0).strong().color(theme::text(ui)))
        .into_galley(ui, Some(egui::TextWrapMode::Truncate), max_width, egui::TextStyle::Body);
    let title_y = thumb.bottom() + 5.0;
    painter.galley(pos2(left, title_y), title, theme::text(ui));
    let kind = if entry.builtin {
        format!(
            "{} · {}",
            Message::MaterialsProceduralBuiltin.text(lang),
            entry.key.strip_prefix("preset:").unwrap_or("")
        )
    } else {
        Message::MaterialsProceduralWorkspace.text(lang).to_owned()
    };
    let kind_y = title_y + 19.0;
    let kind_galley = egui::WidgetText::from(RichText::new(kind.as_str()).size(10.5).color(theme::text_dim(ui)))
        .into_galley(ui, Some(egui::TextWrapMode::Truncate), max_width, egui::TextStyle::Small);
    painter.galley(pos2(left, kind_y), kind_galley, theme::text_dim(ui));
    let params = format!(
        "{:.0} × {:.0} mm · {:.1} mm",
        entry.emboss.length().millimetres_f64(),
        entry.emboss.width().millimetres_f64(),
        entry.emboss.depth().millimetres_f64()
    );
    let params_galley = egui::WidgetText::from(RichText::new(params).size(10.5).color(theme::text_dim(ui)))
        .into_galley(ui, Some(egui::TextWrapMode::Truncate), max_width, egui::TextStyle::Small);
    painter.galley(pos2(left, title_y + 34.0), params_galley, theme::text_dim(ui));
    if response.clicked() {
        window.procedural_selected = Some(entry.key.clone());
        window.notice = None;
    }
}

/// The Procedural tab's centre: the built-in and workspace relief maps as a card gallery (U205).
fn procedural_centre(ui: &mut Ui, window: &mut MaterialWindow, library: &Catalog, lang: Lang) {
    let needle = window.filter.trim().to_lowercase();
    let all = procedural_entries(library, lang);
    let listed: Vec<ProceduralEntry> = all
        .iter()
        .filter(|entry| procedural_matches(entry, &needle))
        .filter(|entry| match window.procedural_scope {
            1 => entry.builtin,
            2 => !entry.builtin,
            _ => true,
        })
        .cloned()
        .collect();
    if window.procedural_selected.as_ref().is_none_or(|key| !all.iter().any(|entry| &entry.key == key)) {
        window.procedural_selected = all.first().map(|entry| entry.key.clone());
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new(Message::MaterialsTabProcedural.text(lang)).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(format!("{}", listed.len())).small().color(theme::text_dim(ui)));
        });
    });
    ui.separator();
    if listed.is_empty() {
        ui.add(
            egui::Label::new(RichText::new(Message::MaterialsProceduralEmpty.text(lang)).color(theme::text_dim(ui)))
                .wrap(),
        );
        return;
    }
    let gap = theme::STEP * 2.0;
    let width = ui.available_width().max(TEXTURE_CARD_WIDTH);
    let columns = (((width + gap) / (TEXTURE_CARD_WIDTH + gap)).floor() as usize).max(1);
    egui::ScrollArea::vertical().id_salt("material.procedural_gallery").auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
        for row in listed.chunks(columns) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for entry in row {
                    procedural_card(ui, window, entry, lang);
                }
            });
        }
    });
}

/// The Procedural tab's right inspector: the selected relief, its parameters, and the act to load
/// it into the selected material's Emboss draft (U205).
fn procedural_preview(ui: &mut Ui, window: &mut MaterialWindow, library: &Catalog, act: &mut Option<Act>, lang: Lang) {
    let all = procedural_entries(library, lang);
    let entry =
        match window.procedural_selected.as_ref().and_then(|key| all.iter().find(|entry| &entry.key == key)).cloned() {
            Some(entry) => entry,
            None => {
                ui.add(
                    egui::Label::new(
                        RichText::new(Message::MaterialsProceduralEmpty.text(lang)).color(theme::text_dim(ui)),
                    )
                    .wrap(),
                );
                return;
            }
        };
    let texture = window.emboss_texture(ui.ctx(), &entry.key, &entry.emboss);
    ui.add(egui::Label::new(RichText::new(entry.name.as_str()).strong()).truncate());
    ui.label(
        RichText::new(if entry.builtin {
            Message::MaterialsProceduralBuiltin.text(lang)
        } else {
            Message::MaterialsProceduralWorkspace.text(lang)
        })
        .small()
        .color(theme::text_dim(ui)),
    );
    let side = ui.available_width().clamp(96.0, 256.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), side), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, theme::RADIUS, theme::control(ui));
        let square = Rect::from_center_size(rect.center(), egui::vec2(side, side));
        paint_relief_cover(&painter, &texture, square.shrink(2.0), theme::picture(ui));
        painter.rect_stroke(rect, theme::RADIUS, Stroke::new(1.0, theme::line(ui)), StrokeKind::Inside);
    }
    ui.add_space(theme::STEP);
    let rows = [
        (Message::MaterialEmbossDepth, format!("{:.2} mm", entry.emboss.depth().millimetres_f64())),
        (Message::MaterialEmbossLength, format!("{:.0} mm", entry.emboss.length().millimetres_f64())),
        (Message::MaterialEmbossWidth, format!("{:.0} mm", entry.emboss.width().millimetres_f64())),
        (
            Message::MaterialEmbossGrainAngle,
            format!("{:.0}°", entry.emboss.grain_angle().millidegrees() as f64 / 1000.0),
        ),
        (Message::MaterialEmbossRoughness, format!("{:.2}", entry.emboss.roughness())),
        (Message::MaterialEmbossContrast, format!("{:.2}", entry.emboss.contrast())),
    ];
    for (label, value) in rows {
        ui.horizontal(|ui| {
            row_label(ui, lang, label);
            ui.label(RichText::new(value).small().color(theme::text_dim(ui)));
        });
    }
    ui.add_space(theme::STEP);
    let material_name = window.editing.as_ref().filter(|editing| editing.editable).map(|editing| editing.name.clone());
    let use_button =
        ui.add_enabled(material_name.is_some(), egui::Button::new(Message::MaterialsProceduralUse.text(lang)));
    if use_button
        .on_hover_text(if material_name.is_some() {
            Message::MaterialsProceduralUseHint.text(lang)
        } else {
            Message::MaterialsProceduralNoMaterial.text(lang)
        })
        .clicked()
        && let Some(editing) = window.editing.as_mut()
    {
        editing.emboss = Some(entry.emboss.clone());
        window.tab = Tab::Materials;
        window.dirty = true;
        window.notice = None;
        if let Some(id) = window.editing.as_ref().map(|editing| editing.id) {
            window.selection = Node::Material(id);
        }
    }
    if !entry.builtin {
        let delete = ui
            .button(Message::MaterialsProceduralDelete.text(lang))
            .on_hover_text(Message::MaterialsProceduralDeleteHint.text(lang));
        if delete.clicked() {
            *act = Some(Act::DeleteProceduralMap { name: entry.name.clone() });
        }
    }
}

/// The Textures tab's centre: a bounded card gallery of the asset pictures under the selected node
/// (U202, U204). A click selects a card; the right pane shows its picture and inspector.
fn textures_centre(ui: &mut Ui, window: &mut MaterialWindow, library: &Catalog, _act: &mut Option<Act>, lang: Lang) {
    // Opening the tab lands on the workshop's own textures, the gallery the person edits (U202).
    if window.selection == Node::None
        && let Some(index) =
            library.sources().find(|info| *info.kind() == LibraryKind::Workspace).map(materials::LibraryInfo::index)
    {
        window.selection = Node::Library(index);
    }
    let needle = window.filter.trim().to_lowercase();
    let assets = library.texture_assets();
    let listed: Vec<&TextureAsset> = assets
        .iter()
        .filter(|asset| {
            texture_in_node(asset, &window.selection)
                && texture_matches(asset, &needle)
                && window.texture_role.matches(asset)
        })
        .collect();
    ui.horizontal(|ui| {
        ui.label(RichText::new(Message::MaterialsTexturesHeading.text(lang)).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(textures_count(listed.len(), lang)).small().color(theme::text_dim(ui)));
        });
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for role in TextureRole::ALL {
            if ui.selectable_label(window.texture_role == role, role.label(lang)).clicked() {
                window.texture_role = role;
                window.notice = None;
            }
        }
    });
    ui.separator();
    if listed.is_empty() {
        let message = if assets.is_empty() { Message::MaterialsTexturesEmpty } else { Message::MaterialPickerNoMatch };
        ui.label(RichText::new(message.text(lang)).color(theme::text_dim(ui)));
        return;
    }
    let gap = theme::STEP * 2.0;
    let width = ui.available_width().max(TEXTURE_CARD_WIDTH);
    let columns = (((width + gap) / (TEXTURE_CARD_WIDTH + gap)).floor() as usize).max(1);
    egui::ScrollArea::vertical().id_salt("material.textures").auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
        for row in listed.chunks(columns) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for texture in row {
                    texture_card(ui, window, texture, lang);
                }
            });
        }
    });
}

/// A count sentence with an English singular when the number is one.
fn plural_count(count: usize, one: Message, many: Message, lang: Lang) -> String {
    let n = count.to_string();
    if count == 1 { one.with(lang, [n]) } else { many.with(lang, [n]) }
}

/// The count of texture assets in the gallery, singular in English for one.
fn textures_count(count: usize, lang: Lang) -> String {
    let n = count.to_string();
    if count == 1 {
        Message::MaterialsTexturesCountOne.with(lang, [n])
    } else {
        Message::MaterialsTexturesCount.with(lang, [n])
    }
}

/// The "used by" sentence of one texture asset, singular in English for one user.
fn texture_used_by(count: usize, lang: Lang) -> String {
    let n = count.to_string();
    if count == 1 {
        Message::MaterialsTextureUsedByOne.with(lang, [n])
    } else {
        Message::MaterialsTextureUsedBy.with(lang, [n])
    }
}

/// One card of the Textures tab gallery: the asset's real picture, its name, library and user
/// count. The picture is a shell-decoded thumbnail; without one (a headless test) a quiet
/// placeholder keeps the card's size and name readable (U204).
fn texture_card(ui: &mut Ui, window: &mut MaterialWindow, asset: &TextureAsset, lang: Lang) {
    let path = asset.path().to_owned();
    let title = if asset.folder().is_empty() {
        asset.name().to_owned()
    } else {
        format!("{}/{}", asset.folder(), asset.name())
    };
    let selected = window.texture_selected.as_deref() == Some(path.as_str());
    let hover = format!(
        "{}\n{}\n{}",
        path,
        Message::MaterialsTextureLibrary.with(lang, [asset.library().to_owned()]),
        texture_used_by(asset.links().len(), lang)
    );
    let (rect, response) = ui.allocate_exact_size(egui::vec2(TEXTURE_CARD_WIDTH, TEXTURE_CARD_HEIGHT), Sense::click());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let texture = window.texture_thumbnail_texture(ui.ctx(), asset.source(), &path);
    let painter = ui.painter_at(rect);
    let fill = if selected {
        theme::accent_fill(ui)
    } else if response.hovered() {
        theme::control_hover(ui)
    } else {
        theme::panel(ui)
    };
    painter.rect_filled(rect, theme::RADIUS, fill);
    let border = if selected { theme::accent(ui) } else { theme::line(ui) };
    painter.rect_stroke(rect, theme::RADIUS, Stroke::new(1.0, border), StrokeKind::Inside);
    if selected {
        painter.rect_filled(Rect::from_min_size(rect.min, egui::vec2(2.0, rect.height())), 1, theme::accent(ui));
    }
    let thumb =
        Rect::from_min_size(rect.min + egui::vec2(4.0, 4.0), egui::vec2(TEXTURE_CARD_WIDTH - 8.0, TEXTURE_CARD_THUMB));
    painter.rect_filled(thumb, 3, theme::control(ui));
    match texture {
        Some(handle) => paint_texture_cover(&painter, &handle, thumb, theme::picture(ui)),
        None => {
            let icon_rect = Rect::from_center_size(thumb.center(), egui::vec2(24.0, 24.0));
            crate::icons::paint_icon(ui, crate::icons::actions::MATERIAL, icon_rect, 20.0, theme::text_dim(ui));
        }
    }
    painter.rect_stroke(thumb, 3, Stroke::new(1.0, theme::line(ui)), StrokeKind::Inside);
    let left = rect.left() + 8.0;
    let max_width = (rect.width() - 16.0).max(10.0);
    let title_galley = egui::WidgetText::from(RichText::new(title.as_str()).size(12.0).strong().color(theme::text(ui)))
        .into_galley(ui, Some(egui::TextWrapMode::Truncate), max_width, egui::TextStyle::Body);
    let title_y = thumb.bottom() + 5.0;
    painter.galley(pos2(left, title_y), title_galley, theme::text(ui));
    let library_galley = egui::WidgetText::from(RichText::new(asset.library()).size(10.5).color(theme::text_dim(ui)))
        .into_galley(ui, Some(egui::TextWrapMode::Truncate), max_width, egui::TextStyle::Small);
    painter.galley(pos2(left, title_y + 19.0), library_galley, theme::text_dim(ui));
    let used = texture_used_by(asset.links().len(), lang);
    let used_galley =
        egui::WidgetText::from(RichText::new(used.as_str()).size(10.5).color(if asset.links().is_empty() {
            theme::text_dim(ui)
        } else {
            theme::text(ui)
        }))
        .into_galley(ui, Some(egui::TextWrapMode::Truncate), max_width, egui::TextStyle::Small);
    painter.galley(pos2(left, title_y + 35.0), used_galley, theme::text(ui));
    if response.on_hover_text(hover).clicked() {
        window.texture_selected = Some(path);
        window.texture_rename_open = false;
        window.texture_rename_text.clear();
        window.notice = None;
    }
}

/// Paints an image into `rect` as a cover crop, so a scan keeps its own aspect ratio in a gallery
/// card while the whole card stays filled (U204).
fn paint_texture_cover(painter: &egui::Painter, handle: &TextureHandle, rect: Rect, tint: Color32) {
    let size = handle.size_vec2();
    if size.x <= 0.0 || size.y <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let image_aspect = size.x / size.y;
    let rect_aspect = rect.width() / rect.height();
    let uv = if image_aspect > rect_aspect {
        let fraction = rect_aspect / image_aspect;
        Rect::from_min_max(pos2((1.0 - fraction) * 0.5, 0.0), pos2((1.0 + fraction) * 0.5, 1.0))
    } else {
        let fraction = image_aspect / rect_aspect;
        Rect::from_min_max(pos2(0.0, (1.0 - fraction) * 0.5), pos2(1.0, (1.0 + fraction) * 0.5))
    };
    painter.image(handle.id(), rect, uv, tint);
}

/// A card caption with its optional `?` help button: the explanation lives in the tooltip, never as
/// an inline paragraph (ADR 0319).
fn card_caption(ui: &mut Ui, lang: Lang, caption: Message, help: Option<Message>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.label(RichText::new(caption.text(lang)).strong().small());
        if let Some(help) = help {
            help_button(ui, lang, help);
        }
    });
}

/// The small `?` help button: hover shows the sentence and a click opens the same explanation in a
/// readable popup (U205), so it is never a dead target.
fn help_button(ui: &mut Ui, lang: Lang, help: Message) -> Response {
    let text = help.text(lang);
    let response = crate::icons::icon_button_sized(ui, crate::icons::actions::HELP, 20.0, 12.0, text, true, false);
    let key = response.id.with("material_help_open");
    let mut open = ui.data(|data| data.get_temp::<bool>(key).unwrap_or(false));
    if response.clicked() {
        open = !open;
    }
    egui::Popup::from_response(&response)
        .id(response.id.with("material_help_popup"))
        .open_bool(&mut open)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .gap(2.0)
        .show(|ui| {
            ui.set_max_width(280.0);
            ui.add(egui::Label::new(RichText::new(text).small()).wrap());
        });
    ui.data_mut(|data| data.insert_temp(key, open));
    response
}

/// What a compact map slot asked for this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotAction {
    /// Nothing changed.
    None,
    /// Pick another picture.
    Pick,
    /// Remove the picture.
    Clear,
}

/// One compact map slot: a thumbnail, the picture's name and the ellipsis picker and trash icons.
#[allow(clippy::too_many_arguments)]
fn map_slot(
    ui: &mut Ui,
    lang: Lang,
    picture: &str,
    none_message: Message,
    thumb: Option<&TextureHandle>,
    editable: bool,
    reason: Message,
) -> SlotAction {
    let mut action = SlotAction::None;
    let empty = picture.trim().is_empty();
    let picture_wire = picture.trim();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let (rect, response) = ui.allocate_exact_size(egui::vec2(SLOT_THUMB, SLOT_THUMB), Sense::hover());
        if ui.is_rect_visible(rect) {
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 3, theme::control(ui));
            if let Some(texture) = thumb {
                let inner = rect.shrink(2.0);
                painter.image(
                    texture.id(),
                    inner,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    theme::picture(ui),
                );
            }
            painter.rect_stroke(rect, 3, Stroke::new(1.0, theme::line(ui)), StrokeKind::Inside);
        }
        let _ = if empty { response } else { response.on_hover_text(picture_wire.to_owned()) };
        let gap = ui.spacing().item_spacing.x;
        let button_width = 2.0 * ICON_CELL + gap;
        // The row is the thumbnail, its gap, the label, and the pick/clear pair with their own gaps.
        let label_width = (ui.available_width() - SLOT_THUMB - button_width - 2.0 * gap).max(20.0);
        let text = if empty { none_message.text(lang).to_owned() } else { picture_wire.to_owned() };
        let colour = if empty { theme::text_dim(ui) } else { theme::text(ui) };
        let label = ui.add_sized(
            egui::vec2(label_width, SLOT_THUMB),
            egui::Label::new(RichText::new(text).small().color(colour)).truncate().show_tooltip_when_elided(false),
        );
        if !empty {
            let _ = label.on_hover_text(picture_wire.to_owned());
        }
        let pick_hint = if editable {
            if empty { Message::MaterialSlotChoose } else { Message::MaterialSlotReplace }
        } else {
            reason
        };
        let pick = crate::icons::icon_button_sized(
            ui,
            crate::icons::actions::MORE,
            ICON_CELL,
            12.0,
            pick_hint.text(lang),
            editable,
            false,
        );
        if pick.clicked() {
            action = SlotAction::Pick;
        }
        let can_clear = editable && !empty;
        let clear_hint = if editable { Message::MaterialSlotRemove } else { reason };
        let clear = crate::icons::icon_button_sized(
            ui,
            crate::icons::actions::REMOVE,
            ICON_CELL,
            12.0,
            clear_hint.text(lang),
            can_clear,
            false,
        );
        if clear.clicked() {
            action = SlotAction::Clear;
        }
    });
    action
}

/// Shade one generated emboss tile into a readable relief preview: the stored normals under a
/// raking light, with a little roughness modulation, row-major RGBA (U205).
fn emboss_preview_image(emboss: &Emboss) -> egui::ColorImage {
    let maps = emboss.generate();
    let width = maps.width.max(1) as usize;
    let height = maps.height.max(1) as usize;
    let light = [-0.45f32, -0.55, 0.70];
    let length = (light[0] * light[0] + light[1] * light[1] + light[2] * light[2]).sqrt().max(1.0e-6);
    let light = [light[0] / length, light[1] / length, light[2] / length];
    let mut rgba = Vec::with_capacity(width.saturating_mul(height).saturating_mul(4));
    for texel in &maps.texels {
        let normal =
            [f32::from(texel[0]) / 127.5 - 1.0, f32::from(texel[1]) / 127.5 - 1.0, f32::from(texel[2]) / 127.5 - 1.0];
        let lit = (normal[0] * light[0] + normal[1] * light[1] + normal[2] * light[2]).max(0.0);
        let rough = f32::from(texel[3]) / 255.0;
        let value = ((0.22 + 0.78 * lit) * (0.82 - 0.22 * rough)).clamp(0.0, 1.0);
        let byte = (value * 255.0).round() as u8;
        rgba.extend_from_slice(&[byte, byte, byte, 255]);
    }
    egui::ColorImage::from_rgba_unmultiplied([width, height], &rgba)
}

/// Paints a generated relief texture into `rect` as a cover crop (U205).
fn paint_relief_cover(painter: &egui::Painter, handle: &TextureHandle, rect: Rect, tint: Color32) {
    let side = handle.size_vec2();
    if side.x <= 0.0 || side.y <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let image_aspect = side.x / side.y;
    let rect_aspect = rect.width() / rect.height();
    let uv = if image_aspect > rect_aspect {
        let fraction = rect_aspect / image_aspect;
        Rect::from_min_max(pos2((1.0 - fraction) * 0.5, 0.0), pos2((1.0 + fraction) * 0.5, 1.0))
    } else {
        let fraction = image_aspect / rect_aspect;
        Rect::from_min_max(pos2(0.0, (1.0 - fraction) * 0.5), pos2(1.0, (1.0 + fraction) * 0.5))
    };
    painter.image(handle.id(), rect, uv, tint);
}

/// One framed preview tile beside a card in the centre's right column, same height as its card
/// so no dead half-column is left behind (U205).
fn preview_tile(ui: &mut Ui, lang: Lang, caption: Message, height: f32, paint: impl FnOnce(&egui::Painter, Rect)) {
    let width = ui.available_width().max(0.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height.max(72.0)), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, theme::RADIUS, theme::panel(ui));
    painter.rect_stroke(rect, theme::RADIUS, Stroke::new(1.0, theme::line(ui)), StrokeKind::Inside);
    let title = painter.layout_no_wrap(caption.text(lang).to_owned(), FontId::proportional(11.0), theme::text_dim(ui));
    painter.galley(pos2(rect.left() + 8.0, rect.top() + 6.0), title, theme::text_dim(ui));
    let stage = Rect::from_min_max(
        pos2(rect.left() + 8.0, rect.top() + 24.0),
        pos2((rect.right() - 8.0).max(rect.left() + 12.0), (rect.bottom() - 8.0).max(rect.top() + 32.0)),
    );
    painter.rect_filled(stage, 3, theme::control(ui));
    paint(&painter, stage);
    painter.rect_stroke(stage, 3, Stroke::new(1.0, theme::line(ui)), StrokeKind::Inside);
}

/// One row of the centre's two-column Surface body: the settings card on the left and a preview
/// tile on the right, both top-aligned, the tile following the card's measured height (U205).
fn settings_with_preview(
    ui: &mut Ui,
    left_width: f32,
    right_width: f32,
    add_left: impl FnOnce(&mut Ui),
    add_right: impl FnOnce(&mut Ui, f32),
) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = SURFACE_CARD_GAP;
        let left =
            ui.allocate_ui_with_layout(egui::vec2(left_width, 0.0), egui::Layout::top_down(egui::Align::LEFT), |ui| {
                ui.set_width(left_width);
                add_left(ui);
            });
        let height = left.response.rect.height().max(72.0);
        ui.allocate_ui_with_layout(egui::vec2(right_width, height), egui::Layout::top_down(egui::Align::LEFT), |ui| {
            ui.set_width(right_width);
            add_right(ui, height);
        });
    });
}

/// A settings card: one quiet framed group with its caption and its rows (U204).
fn material_card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let inner = (ui.available_width() - 18.0).max(0.0);
    egui::Frame::new()
        .fill(theme::panel(ui))
        .stroke(Stroke::new(1.0, theme::line(ui)))
        .corner_radius(egui::CornerRadius::same(theme::RADIUS))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_min_width(inner);
            add(ui);
        });
}

/// A card caption that is also an on/off switch (Base, Decor, Coat, Emboss, Roughness variation).
fn card_switch(
    ui: &mut Ui,
    flags: &mut Flags,
    lang: Lang,
    value: &mut bool,
    caption: Message,
    help: Option<Message>,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        if ui.checkbox(value, caption.text(lang)).changed() {
            changed = true;
            flags.switched(ui);
        }
        if let Some(help) = help {
            help_button(ui, lang, help);
        }
    });
    changed
}

/// The centre pane's record view: name, type badge, folder, actions and the channel cards.
#[allow(clippy::too_many_arguments)]
fn record_settings(
    ui: &mut Ui,
    window: &mut MaterialWindow,
    library: &Catalog,
    used: &Use,
    editing: &mut Editing,
    flags: &mut Flags,
    act: &mut Option<Act>,
    lang: Lang,
) {
    let field_width = (ui.available_width() - FORM_LABEL_WIDTH - theme::STEP * 2.0).max(80.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::STEP * 2.0;
        form_label(ui, lang, Message::MaterialName, FORM_LABEL_WIDTH, None);
        let name =
            ui.add_enabled(editing.editable, egui::TextEdit::singleline(&mut editing.name).desired_width(field_width));
        let name =
            if editing.editable { name } else { name.on_disabled_hover_text(Message::MaterialsReadOnly.text(lang)) };
        if name.changed() {
            flags.typed(ui);
        }
    });
    let workspace_index =
        library.sources().find(|info| *info.kind() == LibraryKind::Workspace).map(materials::LibraryInfo::index);
    let folders: Vec<String> = workspace_index.map(|index| library.folders_of(index).to_vec()).unwrap_or_default();
    let folder_label = if editing.group.trim().is_empty() {
        Message::MaterialFolderNone.text(lang).to_owned()
    } else {
        editing.group.clone()
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::STEP * 2.0;
        form_label(ui, lang, Message::MaterialGroup, FORM_LABEL_WIDTH, Some(Message::MaterialGroupHint));
        let anchor = ui
            .add_enabled(
                editing.editable,
                egui::Button::new(RichText::new(folder_label.as_str()).small())
                    .truncate()
                    .min_size(egui::vec2(field_width, ROW_HEIGHT)),
            )
            .on_hover_text(Message::MaterialFolderPicker.text(lang));
        if anchor.clicked() {
            window.folder_open = !window.folder_open;
            window.folder_naming = false;
        }
        let mut open = window.folder_open;
        let mut chosen: Option<String> = None;
        let mut new_open = window.folder_new_open;
        let mut new_name = window.folder_new_name.clone();
        let current_group = editing.group.clone();
        let mut invalid_new = false;
        egui::Popup::from_response(&anchor)
            .id(Id::unique("material.folder_picker"))
            .open_bool(&mut open)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .align(egui::RectAlign::BOTTOM_START)
            .gap(2.0)
            .show(|ui| {
                ui.set_min_width(220.0);
                if ui.selectable_label(current_group.is_empty(), Message::MaterialFolderNone.text(lang)).clicked() {
                    chosen = Some(String::new());
                }
                for folder in &folders {
                    if ui.selectable_label(current_group == *folder, folder.as_str()).clicked() {
                        chosen = Some(folder.clone());
                    }
                }
                ui.separator();
                if !new_open {
                    if ui
                        .button(Message::MaterialFolderNew.text(lang))
                        .on_hover_text(Message::MaterialFolderPicker.text(lang))
                        .clicked()
                    {
                        new_open = true;
                        new_name.clear();
                    }
                } else {
                    ui.add(
                        egui::TextEdit::singleline(&mut new_name)
                            .hint_text(Message::MaterialsFolderName.text(lang))
                            .desired_width(f32::INFINITY),
                    );
                    ui.horizontal(|ui| {
                        let typed = new_name.trim().to_owned();
                        let create = ui.add_enabled(
                            !typed.is_empty(),
                            egui::Button::new(Message::MaterialsCreateFolder.text(lang)),
                        );
                        if create.clicked() {
                            if valid_folder_path(&typed) {
                                chosen = Some(typed);
                                new_open = false;
                            } else {
                                invalid_new = true;
                            }
                        }
                        if ui.button(Message::Cancel.text(lang)).clicked() {
                            new_open = false;
                            new_name.clear();
                        }
                    });
                    if invalid_new {
                        ui.label(
                            RichText::new(Message::MaterialFolderInvalid.text(lang)).small().color(theme::danger(ui)),
                        );
                    }
                }
            });
        window.folder_open = open && chosen.is_none();
        window.folder_new_open = new_open;
        window.folder_new_name = new_name;
        if let Some(folder) = chosen {
            editing.group = folder;
            flags.typed(ui);
            window.folder_open = false;
            window.folder_new_open = false;
            window.folder_new_name.clear();
            window.notice = None;
        }
    });
    let is_standard = library.is_standard(editing.id);
    let overridden = library.overridden(editing.id);
    let can_delete = editing.editable
        && (editing.fresh || library.source_of(editing.id).is_some_and(|info| info.kind() == &LibraryKind::Workspace));
    let can_duplicate = !editing.fresh
        && (!editing.editable
            || !library.source_of(editing.id).is_some_and(|info| info.kind() == &LibraryKind::Workspace));
    let mut reset_to: Option<Editing> = None;
    let mut discard_new = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::STEP * 2.0;
        let can_save = editing.editable && (window.dirty || flags.dirty);
        let save = ui.add_enabled(can_save, egui::Button::new(Message::MaterialSave.text(lang)));
        let save = crate::icons::hinted(save, Message::MaterialSaveHint.text(lang), can_save);
        if save.clicked() {
            match editing.record() {
                Ok(material) => {
                    *act = Some(Act::Set(Box::new(material)));
                    window.notice = None;
                }
                Err(refusal) => window.notice = Some(refusal.to_string()),
            }
        }
        let can_reset = (window.dirty || flags.dirty) || (is_standard && overridden) || editing.fresh;
        let reset_hint = if is_standard && overridden {
            Message::MaterialResetStandardHint
        } else {
            Message::MaterialResetDiscardHint
        };
        let reset = ui.add_enabled(can_reset, egui::Button::new(Message::MaterialReset.text(lang)));
        let reset = crate::icons::hinted(reset, reset_hint.text(lang), can_reset);
        if reset.clicked() {
            if is_standard && overridden {
                *act = Some(Act::ResetStandard(editing.id));
            } else if editing.fresh {
                discard_new = true;
            } else if let Some(saved) = library.get(editing.id).cloned() {
                reset_to = Some(Editing::of(&saved, editing.editable));
                window.dirty = false;
                window.notice = None;
            }
        }
        let can_assign = !window.dirty && !flags.dirty && !editing.fresh && library.get(editing.id).is_some();
        let assigning = window.assign_pick == Some(editing.id);
        let assign_hint = if !can_assign {
            Message::MaterialUnsaved
        } else if assigning {
            Message::MaterialAssignCancelHint
        } else {
            Message::MaterialAssignHint
        };
        let assign =
            ui.add_enabled(can_assign, egui::Button::new(Message::MaterialAssign.text(lang)).selected(assigning));
        let assign = crate::icons::hinted(assign, assign_hint.text(lang), can_assign);
        if assign.clicked() {
            window.assign_pick = if assigning { None } else { Some(editing.id) };
            window.notice = None;
            window.status = None;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = theme::STEP * 2.0;
            let delete_hint = if can_delete { Message::MaterialDeleteHint } else { Message::RefusalMaterialReadOnly };
            let delete_label = if can_delete { Message::MaterialDelete.text(lang) } else { delete_hint.text(lang) };
            let delete = crate::icons::icon_button_sized(
                ui,
                crate::icons::actions::DELETE,
                ICON_CELL,
                14.0,
                delete_label,
                can_delete,
                false,
            );
            if delete.clicked() {
                *act = Some(Act::Remove(editing.id));
                window.editing = None;
                window.selection = Node::None;
                window.dirty = false;
            }
            if can_duplicate {
                let duplicate = crate::icons::icon_button_sized(
                    ui,
                    crate::icons::actions::DUPLICATE,
                    ICON_CELL,
                    14.0,
                    Message::MaterialsDuplicate.text(lang),
                    true,
                    false,
                );
                if duplicate.clicked() {
                    *act = Some(Act::Duplicate(editing.id));
                }
            }
        });
    });
    if discard_new {
        window.editing = None;
        window.selection = Node::None;
        window.dirty = false;
        window.notice = None;
        return;
    }
    if let Some(fresh_editing) = reset_to {
        *editing = fresh_editing;
    }
    if overridden && !editing.fresh {
        ui.add(egui::Label::new(
            RichText::new(format!("* {}", Message::MaterialsStatusModified.text(lang)))
                .small()
                .color(theme::accent(ui)),
        ))
        .on_hover_text(Message::MaterialModified.text(lang));
    }
    if !editing.editable {
        ui.add(
            egui::Label::new(RichText::new(Message::MaterialsReadOnly.text(lang)).color(theme::text_dim(ui))).wrap(),
        );
    }
    if !used.of(editing.id).is_empty() {
        let names = used.of(editing.id).join(", ");
        let sentence = Message::MaterialNamedBy.with(lang, [names]);
        let label = ui.add(
            egui::Label::new(RichText::new(sentence.as_str()).small().color(theme::text_dim(ui)))
                .truncate()
                .show_tooltip_when_elided(false),
        );
        let _ = label.on_hover_text(sentence);
    }
    let id = editing.id;
    let picture = editing.picture.clone();
    let normal_picture = editing.normal_picture.clone();
    let thumb = (!picture.trim().is_empty()).then(|| window.preview_picture_texture(ui.ctx(), id, &picture)).flatten();
    let normal_thumb = (!normal_picture.trim().is_empty())
        .then(|| window.preview_picture_texture(ui.ctx(), id, &normal_picture))
        .flatten();
    let preview = SurfacePreview::of(editing);
    let picture_ink = theme::picture(ui);
    let text_ink = theme::text(ui);
    let control_ink = theme::control(ui);
    // The fields have a scroll of their own: the header and Save/Reset stay put above it and the
    // tree's scroll is an independent one in the left column.
    egui::ScrollArea::vertical().id_salt("material.fields").auto_shrink([false, false]).show(ui, |ui| {
        ui.add_enabled_ui(editing.editable, |ui| {
            if editing.kind == MaterialKind::Light {
                let two_columns = ui.available_width() >= TWO_COLUMN_CENTRE_MIN;
                if two_columns {
                    let gap = SURFACE_CARD_GAP;
                    let total = ui.available_width();
                    let left_w = ((total - gap) * 0.62).max(0.0);
                    let right_w = (total - gap - left_w).max(0.0);
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        ui.allocate_ui_with_layout(
                            egui::vec2(left_w, 0.0),
                            egui::Layout::top_down(egui::Align::LEFT),
                            |ui| {
                                ui.set_width(left_w);
                                light_emission_card(ui, flags, lang, editing);
                            },
                        );
                        ui.allocate_ui_with_layout(
                            egui::vec2(right_w, 0.0),
                            egui::Layout::top_down(egui::Align::LEFT),
                            |ui| {
                                ui.set_width(right_w);
                                light_mask_card(ui, window, flags, lang, editing, act, id);
                            },
                        );
                    });
                } else {
                    light_emission_card(ui, flags, lang, editing);
                    ui.add_space(SURFACE_CARD_GAP);
                    light_mask_card(ui, window, flags, lang, editing, act, id);
                }
            } else {
                let total = ui.available_width();
                let two_columns = total >= TWO_COLUMN_CENTRE_MIN;
                if two_columns {
                    let left_w = ((total - SURFACE_CARD_GAP) * SETTINGS_COLUMN_FRACTION).max(300.0);
                    let right_w = (total - SURFACE_CARD_GAP - left_w).max(120.0);

                    let p = preview.clone();
                    let t = thumb.clone();
                    settings_with_preview(
                        ui,
                        left_w,
                        right_w,
                        |ui| surface_base_card(ui, flags, lang, editing),
                        |ui, height| {
                            preview_tile(ui, lang, Message::MaterialBase, height, |painter, rect| {
                                paint_base_preview(painter, rect, &p, t.as_ref(), text_ink, control_ink, picture_ink)
                            });
                        },
                    );
                    ui.add_space(SURFACE_CARD_GAP);

                    let p = preview.clone();
                    let t = thumb.clone();
                    settings_with_preview(
                        ui,
                        left_w,
                        right_w,
                        |ui| surface_decor_card(ui, flags, lang, editing, act, id, &picture, thumb.as_ref()),
                        |ui, height| {
                            preview_tile(ui, lang, Message::MaterialDecor, height, |painter, rect| {
                                paint_decor_preview(painter, rect, &p, t.as_ref(), picture_ink)
                            });
                        },
                    );
                    ui.add_space(SURFACE_CARD_GAP);

                    let p = preview.clone();
                    let t = normal_thumb.clone();
                    settings_with_preview(
                        ui,
                        left_w,
                        right_w,
                        |ui| {
                            surface_normal_card(
                                ui,
                                flags,
                                lang,
                                editing,
                                act,
                                id,
                                &normal_picture,
                                normal_thumb.as_ref(),
                            )
                        },
                        |ui, height| {
                            preview_tile(ui, lang, Message::MaterialNormalMap, height, |painter, rect| {
                                paint_normal_preview(
                                    painter,
                                    rect,
                                    &p,
                                    t.as_ref(),
                                    lang,
                                    text_ink,
                                    control_ink,
                                    picture_ink,
                                )
                            });
                        },
                    );
                    ui.add_space(SURFACE_CARD_GAP);

                    let p = preview.clone();
                    settings_with_preview(
                        ui,
                        left_w,
                        right_w,
                        |ui| surface_coat_card(ui, flags, lang, editing),
                        |ui, height| {
                            preview_tile(ui, lang, Message::MaterialCoat, height, |painter, rect| {
                                paint_coat_preview(painter, rect, &p, lang, text_ink, control_ink)
                            });
                        },
                    );
                    ui.add_space(SURFACE_CARD_GAP);

                    let p = preview.clone();
                    settings_with_preview(
                        ui,
                        left_w,
                        right_w,
                        |ui| surface_noise_card(ui, flags, lang, editing),
                        |ui, height| {
                            preview_tile(ui, lang, Message::MaterialRoughnessNoise, height, |painter, rect| {
                                paint_noise_preview(painter, rect, &p, text_ink, control_ink)
                            });
                        },
                    );
                    ui.add_space(SURFACE_CARD_GAP);
                } else {
                    surface_base_card(ui, flags, lang, editing);
                    ui.add_space(SURFACE_CARD_GAP);
                    surface_decor_card(ui, flags, lang, editing, act, id, &picture, thumb.as_ref());
                    ui.add_space(SURFACE_CARD_GAP);
                    surface_normal_card(ui, flags, lang, editing, act, id, &normal_picture, normal_thumb.as_ref());
                    ui.add_space(SURFACE_CARD_GAP);
                    surface_coat_card(ui, flags, lang, editing);
                    ui.add_space(SURFACE_CARD_GAP);
                    surface_noise_card(ui, flags, lang, editing);
                    ui.add_space(SURFACE_CARD_GAP);
                }
                emboss_card(ui, window, flags, lang, editing, act);
            }
        });
    });
}

/// A snapshot of the Surface channels the right-hand preview tiles paint, taken before the
/// settings cards take `editing` mutably (U205).
#[derive(Clone)]
struct SurfacePreview {
    colour: [f32; 3],
    metallic: f32,
    roughness: f32,
    decor: bool,
    decor_picture: String,
    tile_width_mm: f64,
    tile_height_mm: f64,
    offset_x_mm: f64,
    offset_y_mm: f64,
    direction: DecorDirection,
    fibre: FibreAxis,
    projection: DecorProjection,
    normal_picture: String,
    coat: bool,
    weight: f32,
    gloss: f32,
    coat_tint: [f32; 3],
    noise: bool,
    noise_pattern: RoughnessPattern,
    noise_strength: f32,
    noise_scale_mm: f64,
}

impl SurfacePreview {
    fn of(editing: &Editing) -> Self {
        Self {
            colour: editing.colour,
            metallic: editing.metallic,
            roughness: editing.roughness,
            decor: editing.decor,
            decor_picture: editing.picture.clone(),
            tile_width_mm: editing.tile_width_mm,
            tile_height_mm: editing.tile_height_mm,
            offset_x_mm: editing.offset_x_mm,
            offset_y_mm: editing.offset_y_mm,
            direction: editing.direction,
            fibre: editing.fibre,
            projection: editing.projection,
            normal_picture: editing.normal_picture.clone(),
            coat: editing.coat,
            weight: editing.weight,
            gloss: editing.gloss,
            coat_tint: editing.coat_tint,
            noise: editing.roughness_noise,
            noise_pattern: editing.roughness_pattern,
            noise_strength: editing.roughness_strength,
            noise_scale_mm: editing.roughness_scale_mm,
        }
    }
}

/// Paints the Base tile: the colour or its decor picture, with a metal/roughness hint (U205).
fn paint_base_preview(
    painter: &egui::Painter,
    rect: Rect,
    preview: &SurfacePreview,
    thumb: Option<&TextureHandle>,
    text: Color32,
    control: Color32,
    picture_ink: Color32,
) {
    let base = ink(preview.colour);
    painter.rect_filled(rect, 3, base);
    if preview.decor && !preview.decor_picture.trim().is_empty() {
        if let Some(texture) = thumb {
            paint_texture_cover(painter, texture, rect.shrink(1.0), picture_ink);
        }
    } else {
        let sheen = theme::mix(base, text, (preview.roughness * 16.0) as u32);
        let radius = rect.width().min(rect.height()) * 0.24;
        painter.circle_filled(
            rect.center() - egui::vec2(rect.width() * 0.16, rect.height() * 0.16),
            radius,
            theme::mix(base, sheen, 120),
        );
    }
    if preview.metallic > 0.01 {
        let band = Rect::from_min_max(
            pos2(rect.left(), rect.top()),
            pos2(rect.right(), rect.top() + rect.height() * 0.22 * preview.metallic.min(1.0)),
        );
        painter.rect_filled(band, 2, theme::mix(control, text, 110));
    }
}

/// Paints the Decor tile: the draft picture, or a quiet placeholder when none is chosen (U205).
fn paint_decor_preview(
    painter: &egui::Painter,
    rect: Rect,
    preview: &SurfacePreview,
    thumb: Option<&TextureHandle>,
    picture_ink: Color32,
) {
    if preview.decor
        && !preview.decor_picture.trim().is_empty()
        && let Some(texture) = thumb
    {
        paint_texture_cover(painter, texture, rect.shrink(1.0), picture_ink);
        let _ = (preview.tile_width_mm, preview.tile_height_mm, preview.offset_x_mm, preview.offset_y_mm);
        let _ = (preview.direction, preview.fibre, preview.projection);
    }
}

/// Paints the Normal-map tile: the map itself when loaded, otherwise a quiet truthful caption
/// instead of a drawn bump sketch (U205, U206).
#[allow(clippy::too_many_arguments)]
fn paint_normal_preview(
    painter: &egui::Painter,
    rect: Rect,
    preview: &SurfacePreview,
    thumb: Option<&TextureHandle>,
    lang: Lang,
    text: Color32,
    control: Color32,
    picture_ink: Color32,
) {
    painter.rect_filled(rect, 3, control);
    if preview.normal_picture.trim().is_empty() {
        let label = Message::MaterialNormalNone.text(lang);
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(11.0),
            theme::mix(control, text, 100),
        );
    } else if let Some(texture) = thumb {
        paint_texture_cover(painter, texture, rect.shrink(1.0), picture_ink);
    } else {
        let name = preview.normal_picture.rsplit(['/', '\\']).next().unwrap_or(preview.normal_picture.as_str());
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            name,
            FontId::proportional(11.0),
            theme::mix(control, text, 100),
        );
    }
}

/// Paints the Coat tile as a readable cutaway: the base slab labelled below, and a tinted coat
/// film above whose thickness follows the weight and whose top highlight sharpens with the gloss
/// (U205, U206).
fn paint_coat_preview(
    painter: &egui::Painter,
    rect: Rect,
    preview: &SurfacePreview,
    lang: Lang,
    text: Color32,
    control: Color32,
) {
    painter.rect_filled(rect, 3, control);
    let stage = rect.shrink(8.0);
    if stage.width() <= 12.0 || stage.height() <= 24.0 {
        return;
    }
    let base = ink(preview.colour);
    let base_band = if preview.coat {
        Rect::from_min_max(pos2(stage.left(), stage.top() + stage.height() * 0.42), stage.max)
    } else {
        stage
    };
    painter.rect_filled(base_band, 3, base);
    painter.rect_stroke(base_band, 3, Stroke::new(1.0, theme::mix(base, control, 180)), StrokeKind::Inside);
    let pill = |at: egui::Pos2, label: &str| {
        let galley = painter.layout_no_wrap(label.to_owned(), FontId::proportional(10.0), text);
        let size = galley.size() + egui::vec2(6.0, 2.0);
        let pill = Rect::from_min_size(at, size);
        painter.rect_filled(pill, 2, control);
        painter.galley(at + egui::vec2(3.0, 1.0), galley, text);
    };
    if preview.coat {
        let weight = preview.weight.clamp(0.0, 1.0);
        let gloss = preview.gloss.clamp(0.0, 100.0) / 100.0;
        let thickness = stage.height() * (0.10 + 0.30 * weight);
        let coat_band =
            Rect::from_min_max(pos2(stage.left(), base_band.top() - thickness), pos2(stage.right(), base_band.top()));
        let film = theme::mix(base, ink(preview.coat_tint), 35);
        painter.rect_filled(coat_band, 3, film);
        painter.rect_stroke(coat_band, 3, Stroke::new(1.0, theme::mix(film, text, 120)), StrokeKind::Inside);
        // A broad dim sheen for a soft lacquer, a narrow bright band for a high gloss.
        let sheen_width = stage.width() * (0.46 - 0.24 * gloss);
        let sheen_height = (coat_band.height() * 0.55).max(2.0);
        let sheen = Rect::from_center_size(
            pos2(coat_band.left() + stage.width() * 0.34, coat_band.top() + sheen_height * 0.5 + 1.0),
            egui::vec2(sheen_width, sheen_height),
        );
        let strength = (0.35 + 0.65 * weight) * 100.0;
        painter.rect_filled(sheen, 2, theme::mix(film, text, (strength * (0.25 + 0.25 * gloss)) as u32));
        let core_width = stage.width() * (0.22 - 0.12 * gloss);
        let core = Rect::from_center_size(pos2(sheen.center().x, coat_band.top() + 2.0), egui::vec2(core_width, 2.0));
        painter.rect_filled(core, 1, theme::mix(film, text, (strength * (0.35 + 0.35 * gloss)) as u32));
        pill(pos2(coat_band.left() + 4.0, coat_band.top() + 4.0), Message::MaterialCoat.text(lang));
        pill(pos2(base_band.left() + 4.0, base_band.top() + 4.0), Message::MaterialBase.text(lang));
    } else {
        pill(pos2(base_band.left() + 4.0, base_band.top() + 4.0), Message::MaterialBase.text(lang));
    }
}

/// A cheap deterministic value noise for the roughness preview tile, matching the shader's
/// family of patterns in a smooth continuous field (U206).
fn preview_noise_hash(x: i32, y: i32) -> f32 {
    let mut value = (x as u32).wrapping_mul(374_761_393).wrapping_add((y as u32).wrapping_mul(668_265_263));
    value = (value ^ (value >> 13)).wrapping_mul(1_274_126_177);
    ((value ^ (value >> 16)) & 0x00ff_ffff) as f32 / 16_777_215.0
}

/// Smooth two-dimensional value noise in `0..=1` at fractional lattice coordinates.
fn preview_value_noise(x: f32, y: f32) -> f32 {
    let x0 = x.floor();
    let y0 = y.floor();
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    let sx = smooth(x - x0);
    let sy = smooth(y - y0);
    let ix = x0 as i32;
    let iy = y0 as i32;
    let a = preview_noise_hash(ix, iy);
    let b = preview_noise_hash(ix + 1, iy);
    let c = preview_noise_hash(ix, iy + 1);
    let d = preview_noise_hash(ix + 1, iy + 1);
    let top = a + (b - a) * sx;
    let bottom = c + (d - c) * sx;
    (top + (bottom - top) * sy).clamp(0.0, 1.0)
}

/// The roughness pattern sampled in tile units, mirroring `roughness_noise_value` in WGSL (U206).
fn preview_roughness_value(pattern: RoughnessPattern, x: f32, y: f32) -> f32 {
    match pattern {
        RoughnessPattern::Fine => {
            0.7 * preview_value_noise(x * 18.0, y * 18.0) + 0.3 * preview_value_noise(x * 9.0 + 5.0, y * 9.0)
        }
        RoughnessPattern::Brushed => {
            0.7 * preview_value_noise(x * 0.5, y * 12.0) + 0.3 * preview_value_noise(x * 5.0, y * 9.0)
        }
        RoughnessPattern::Grain => {
            0.65 * preview_value_noise(x * 0.7, y * 9.0) + 0.35 * preview_value_noise(x * 3.0, y * 4.0)
        }
        RoughnessPattern::Pores => {
            0.65 * preview_value_noise(x * 18.0, y * 18.0) + 0.35 * preview_value_noise(x * 7.0, y * 7.0)
        }
        RoughnessPattern::Cloud => {
            0.55 * preview_value_noise(x * 1.5, y * 1.5)
                + 0.3 * preview_value_noise(x * 3.1 + 7.0, y * 3.1)
                + 0.15 * preview_value_noise(x * 7.0, y * 7.0)
        }
    }
}

/// Paints the Roughness-variation tile as a smooth continuous field of the selected pattern, so
/// the pattern and its scale read without blocky cells (U205, U206).
fn paint_noise_preview(painter: &egui::Painter, rect: Rect, preview: &SurfacePreview, text: Color32, control: Color32) {
    painter.rect_filled(rect, 3, control);
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let columns = 48usize;
    let rows = (columns as f32 * rect.height() / rect.width()).round().clamp(8.0, 48.0) as usize;
    // The tile repeats less as its physical cell grows; the clamp keeps the preview a readable
    // pattern rather than aliasing above the mesh's sampling density (U206).
    let repeats = (10.0 / preview.noise_scale_mm.max(1.0)).clamp(0.08, 1.5) as f32;
    let strength = if preview.noise { preview.noise_strength.clamp(0.0, 1.0) } else { 0.18 };
    let mut mesh = egui::Mesh::default();
    for iy in 0..=rows {
        let v = iy as f32 / rows as f32;
        for ix in 0..=columns {
            let u = ix as f32 / columns as f32;
            let value = preview_roughness_value(preview.noise_pattern, u * repeats, v * repeats);
            let shade = (value * strength * 100.0).clamp(0.0, 100.0) as u32;
            mesh.vertices.push(egui::epaint::Vertex {
                pos: pos2(rect.left() + u * rect.width(), rect.top() + v * rect.height()),
                uv: egui::epaint::WHITE_UV,
                color: theme::mix(control, text, shade),
            });
        }
    }
    let stride = columns + 1;
    for iy in 0..rows {
        for ix in 0..columns {
            let top_left = (iy * stride + ix) as u32;
            let top_right = top_left + 1;
            let bottom_left = top_left + stride as u32;
            let bottom_right = bottom_left + 1;
            mesh.indices.extend_from_slice(&[top_left, top_right, bottom_right, top_left, bottom_right, bottom_left]);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// The Decor card: the map slot and the fields, always in the same place; when Decor is off the
/// fields are disabled rather than removed (U205).
#[allow(clippy::too_many_arguments)]
fn surface_decor_card(
    ui: &mut Ui,
    flags: &mut Flags,
    lang: Lang,
    editing: &mut Editing,
    act: &mut Option<Act>,
    id: MaterialId,
    picture: &str,
    thumb: Option<&TextureHandle>,
) {
    material_card(ui, |ui| {
        card_switch(ui, flags, lang, &mut editing.decor, Message::MaterialDecor, Some(Message::MaterialHelpDecor));
        let slot = map_slot(
            ui,
            lang,
            picture,
            Message::MaterialPictureNone,
            thumb,
            editing.editable,
            Message::MaterialsReadOnly,
        );
        match slot {
            SlotAction::Pick => *act = Some(Act::Pick(id)),
            SlotAction::Clear => {
                editing.picture.clear();
                flags.switched(ui);
            }
            SlotAction::None => {}
        }
        decor_fields(ui, flags, lang, editing);
    });
}

/// The Normal-map card: the slot and its own placement fields (U205).
#[allow(clippy::too_many_arguments)]
fn surface_normal_card(
    ui: &mut Ui,
    flags: &mut Flags,
    lang: Lang,
    editing: &mut Editing,
    act: &mut Option<Act>,
    id: MaterialId,
    normal_picture: &str,
    normal_thumb: Option<&TextureHandle>,
) {
    material_card(ui, |ui| {
        card_caption(ui, lang, Message::MaterialNormalMap, Some(Message::MaterialHelpRelief));
        let slot = map_slot(
            ui,
            lang,
            normal_picture,
            Message::MaterialNormalNone,
            normal_thumb,
            editing.editable,
            Message::MaterialsReadOnly,
        );
        match slot {
            SlotAction::Pick => *act = Some(Act::PickNormal(id)),
            SlotAction::Clear => {
                editing.normal_picture.clear();
                flags.switched(ui);
            }
            SlotAction::None => {}
        }
        normal_fields(ui, flags, lang, editing);
    });
}

/// The Light's emission-mask card: one compact map slot (U201).
#[allow(clippy::too_many_arguments)]
fn light_mask_card(
    ui: &mut Ui,
    window: &mut MaterialWindow,
    flags: &mut Flags,
    lang: Lang,
    editing: &mut Editing,
    act: &mut Option<Act>,
    id: MaterialId,
) {
    material_card(ui, |ui| {
        card_caption(ui, lang, Message::MaterialEmissionMask, None);
        let mask = editing.light_mask.clone();
        let mask_thumb =
            (!mask.trim().is_empty()).then(|| window.preview_picture_texture(ui.ctx(), id, &mask)).flatten();
        let slot = map_slot(
            ui,
            lang,
            &mask,
            Message::MaterialEmissionMaskNone,
            mask_thumb.as_ref(),
            editing.editable,
            Message::MaterialsReadOnly,
        );
        match slot {
            SlotAction::Pick => *act = Some(Act::PickMask(id)),
            SlotAction::Clear => {
                editing.light_mask.clear();
                flags.switched(ui);
            }
            SlotAction::None => {}
        }
    });
}

/// The Light's emission card: colour or temperature, intensity, directionality, near fade and
/// two-sided emission (U201, ADR 0319).
fn light_emission_card(ui: &mut Ui, flags: &mut Flags, lang: Lang, editing: &mut Editing) {
    material_card(ui, |ui| {
        card_caption(ui, lang, Message::MaterialEmission, Some(Message::MaterialHelpEmissionControls));
        if ui.checkbox(&mut editing.light_temperature, Message::MaterialEmissionTemperatureMode.text(lang)).changed() {
            flags.switched(ui);
        }
        egui::Grid::new("material.light").num_columns(2).spacing([theme::STEP * 2.0, theme::STEP]).show(ui, |ui| {
            if editing.light_temperature {
                field_row(
                    ui,
                    flags,
                    lang,
                    Message::MaterialEmissionKelvin,
                    &mut editing.light_kelvin,
                    MIN_TEMPERATURE..=MAX_TEMPERATURE,
                    "K",
                );
            } else {
                row_label(ui, lang, Message::MaterialEmissionColour);
                ui.horizontal(|ui| colour_row(ui, flags, lang, &mut editing.emission, 0.0..=1.0, true));
                ui.end_row();
            }
            field_row(
                ui,
                flags,
                lang,
                Message::MaterialEmissionStrength,
                &mut editing.emission_strength,
                0.0..=MAX_EMISSION_STRENGTH,
                "",
            );
            field_row(
                ui,
                flags,
                lang,
                Message::MaterialEmissionDirectionality,
                &mut editing.light_spread,
                0.0..=1.0,
                "",
            );
            let near_max = MAX_NEAR_FADE.millimetres_f64();
            length_row(
                ui,
                flags,
                lang,
                Message::MaterialEmissionNearStart,
                &mut editing.light_near_start_mm,
                0.0..=near_max,
            );
            length_row(
                ui,
                flags,
                lang,
                Message::MaterialEmissionNearEnd,
                &mut editing.light_near_end_mm,
                0.0..=near_max,
            );
        });
        if ui.checkbox(&mut editing.light_two_sided, Message::MaterialEmissionTwoSided.text(lang)).changed() {
            flags.switched(ui);
        }
    });
}

/// The Surface base card: colour, roughness, metallic, IOR, transmission, absorption, specular,
/// bump and sheen. Absorption is disabled until transmission is above zero, with the reason shown
/// on the label, while the stored value survives (U204).
fn surface_base_card(ui: &mut Ui, flags: &mut Flags, lang: Lang, editing: &mut Editing) {
    material_card(ui, |ui| {
        card_switch(ui, flags, lang, &mut editing.base, Message::MaterialBase, Some(Message::MaterialHelpBase));
        let enabled = editing.base;
        ui.add_enabled_ui(enabled, |ui| {
            egui::Grid::new("material.base").num_columns(2).spacing([theme::STEP * 2.0, theme::STEP]).show(ui, |ui| {
                row_label(ui, lang, Message::MaterialColour);
                ui.horizontal(|ui| colour_row(ui, flags, lang, &mut editing.colour, 0.0..=1.0, enabled));
                ui.end_row();
                field_row(ui, flags, lang, Message::MaterialRoughness, &mut editing.roughness, 0.0..=1.0, "");
                field_row(ui, flags, lang, Message::MaterialMetallic, &mut editing.metallic, 0.0..=1.0, "");
                field_row(ui, flags, lang, Message::MaterialIor, &mut editing.ior, 1.0..=MAX_IOR, "");
                field_row(ui, flags, lang, Message::MaterialTransmission, &mut editing.transmission, 0.0..=1.0, "");
                let can_absorb = enabled && editing.transmission > 0.0;
                if can_absorb {
                    row_label(ui, lang, Message::MaterialAbsorption);
                } else {
                    row_label_hint(ui, lang, Message::MaterialAbsorption, Message::MaterialAbsorptionHint);
                }
                ui.horizontal(|ui| {
                    colour_row(ui, flags, lang, &mut editing.absorption, 0.0..=MAX_ABSORPTION, can_absorb);
                    ui.label(
                        RichText::new(Message::MaterialAbsorptionUnit.text(lang)).small().color(theme::text_dim(ui)),
                    );
                });
                ui.end_row();
                let can_disperse = enabled && editing.transmission > 0.0;
                if can_disperse {
                    row_label(ui, lang, Message::MaterialDispersion);
                } else {
                    row_label_hint(ui, lang, Message::MaterialDispersion, Message::MaterialDispersionHint);
                }
                ui.horizontal(|ui| {
                    let response = number_enabled(
                        ui,
                        &mut editing.dispersion,
                        0.0..=MAX_DISPERSION,
                        Message::MaterialDispersionUnit.text(lang),
                        can_disperse,
                    );
                    if response.changed() {
                        flags.typed(ui);
                    }
                });
                ui.end_row();
                field_row(ui, flags, lang, Message::MaterialAnisotropy, &mut editing.anisotropy, 0.0..=1.0, "");
                field_row(ui, flags, lang, Message::MaterialSpecular, &mut editing.specular, 0.0..=1.0, "");
                field_row(ui, flags, lang, Message::MaterialBump, &mut editing.bump, 0.0..=1.0, "");
                field_row(ui, flags, lang, Message::MaterialSheen, &mut editing.sheen, 0.0..=1.0, "");
                field_row(
                    ui,
                    flags,
                    lang,
                    Message::MaterialSheenRoughness,
                    &mut editing.sheen_roughness,
                    0.0..=1.0,
                    "",
                );
                row_label(ui, lang, Message::MaterialSheenTint);
                ui.horizontal(|ui| colour_row(ui, flags, lang, &mut editing.sheen_tint, 0.0..=1.0, enabled));
                ui.end_row();
                let can_scatter = enabled && editing.subsurface > 0.0;
                field_row(ui, flags, lang, Message::MaterialSubsurface, &mut editing.subsurface, 0.0..=1.0, "");
                if can_scatter {
                    row_label(ui, lang, Message::MaterialSubsurfaceRadius);
                } else {
                    row_label_hint(ui, lang, Message::MaterialSubsurfaceRadius, Message::MaterialSubsurfaceRadiusHint);
                }
                ui.horizontal(|ui| {
                    let field = Scrub::new(&mut editing.subsurface_radius_mm)
                        .decimals(1)
                        .speed(1.0)
                        .range(0.0..=MAX_SUBSURFACE_RADIUS.millimetres_f64())
                        .width(FIELD_WIDTH)
                        .unit("mm");
                    let response = ui.add_enabled(can_scatter, field);
                    if response.changed() {
                        flags.typed(ui);
                    }
                });
                ui.end_row();
            });
        });
    });
}

/// The Surface roughness-variation card; its strength now names strength, not roughness again.
fn surface_noise_card(ui: &mut Ui, flags: &mut Flags, lang: Lang, editing: &mut Editing) {
    material_card(ui, |ui| {
        card_switch(
            ui,
            flags,
            lang,
            &mut editing.roughness_noise,
            Message::MaterialRoughnessNoise,
            Some(Message::MaterialHelpRoughnessNoise),
        );
        let enabled = editing.roughness_noise;
        ui.add_enabled_ui(enabled, |ui| {
            egui::Grid::new("material.noise").num_columns(2).spacing([theme::STEP * 2.0, theme::STEP]).show(ui, |ui| {
                row_label(ui, lang, Message::MaterialRoughnessPattern);
                egui::ComboBox::from_id_salt("material.roughness_pattern")
                    .selected_text(noise_pattern_name(editing.roughness_pattern, lang))
                    .show_ui(ui, |ui| {
                        for pattern in [
                            RoughnessPattern::Fine,
                            RoughnessPattern::Brushed,
                            RoughnessPattern::Grain,
                            RoughnessPattern::Pores,
                            RoughnessPattern::Cloud,
                        ] {
                            if ui
                                .selectable_value(
                                    &mut editing.roughness_pattern,
                                    pattern,
                                    noise_pattern_name(pattern, lang),
                                )
                                .changed()
                            {
                                flags.typed(ui);
                            }
                        }
                    });
                ui.end_row();
                field_row(
                    ui,
                    flags,
                    lang,
                    Message::MaterialNoiseStrength,
                    &mut editing.roughness_strength,
                    0.0..=1.0,
                    "",
                );
                length_row(
                    ui,
                    flags,
                    lang,
                    Message::MaterialNoiseScale,
                    &mut editing.roughness_scale_mm,
                    1.0..=10_000.0,
                );
            });
        });
    });
}

/// The Surface coat card: one transparent layer with weight, gloss, IOR and tint.
fn surface_coat_card(ui: &mut Ui, flags: &mut Flags, lang: Lang, editing: &mut Editing) {
    material_card(ui, |ui| {
        card_switch(ui, flags, lang, &mut editing.coat, Message::MaterialCoat, Some(Message::MaterialHelpCoat));
        let enabled = editing.coat;
        ui.add_enabled_ui(enabled, |ui| {
            egui::Grid::new("material.coat").num_columns(2).spacing([theme::STEP * 2.0, theme::STEP]).show(ui, |ui| {
                field_row(ui, flags, lang, Message::MaterialWeight, &mut editing.weight, 0.0..=1.0, "");
                field_row(ui, flags, lang, Message::MaterialGloss, &mut editing.gloss, 0.0..=100.0, "%");
                field_row(ui, flags, lang, Message::MaterialCoatIor, &mut editing.coat_ior, 1.0..=MAX_IOR, "");
                row_label(ui, lang, Message::MaterialCoatTint);
                ui.horizontal(|ui| colour_row(ui, flags, lang, &mut editing.coat_tint, 0.0..=1.0, enabled));
                ui.end_row();
                row_label_hint(ui, lang, Message::MaterialCoatAnisotropy, Message::MaterialCoatAnisotropyHint);
                ui.horizontal(|ui| {
                    let response = number_enabled(ui, &mut editing.coat_anisotropy, 0.0..=1.0, "", enabled);
                    if response.changed() {
                        flags.typed(ui);
                    }
                });
                ui.end_row();
            });
        });
    });
}

/// The Surface's Emboss card: the switch, the descriptor's fields, the visual variation picker,
/// the live relief preview and the saved-map action (U201, Y19, U205).
fn emboss_card(
    ui: &mut Ui,
    window: &mut MaterialWindow,
    flags: &mut Flags,
    lang: Lang,
    editing: &mut Editing,
    act: &mut Option<Act>,
) {
    material_card(ui, |ui| emboss_card_body(ui, window, flags, lang, editing, act));
}

/// The body of the Surface Emboss card.
fn emboss_card_body(
    ui: &mut Ui,
    window: &mut MaterialWindow,
    flags: &mut Flags,
    lang: Lang,
    editing: &mut Editing,
    act: &mut Option<Act>,
) {
    let mut emboss = editing.emboss.clone();
    let mut on = emboss.is_some();
    let mut save_clicked = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        if ui.checkbox(&mut on, Message::MaterialEmboss.text(lang)).changed() {
            flags.switched(ui);
            emboss = if on { Emboss::preset(EmbossPreset::St10).ok() } else { None };
            editing.emboss = emboss.clone();
            window.emboss_naming = false;
            window.emboss_variation_open = false;
        }
        help_button(ui, lang, Message::MaterialHelpEmboss);
        if emboss.is_some() {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let save = ui
                    .button(Message::MaterialEmbossSave.text(lang))
                    .on_hover_text(Message::MaterialEmbossSaveHint.text(lang));
                if save.clicked() {
                    save_clicked = true;
                }
            });
        }
    });
    if save_clicked {
        window.emboss_naming = !window.emboss_naming;
        window.emboss_name.clear();
        window.emboss_variation_open = false;
    }
    if window.emboss_naming {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::STEP * 2.0;
            form_label(ui, lang, Message::MaterialEmbossMapName, FORM_LABEL_WIDTH, None);
            let width = (ui.available_width() - 150.0).max(80.0);
            let field = ui.add(
                egui::TextEdit::singleline(&mut window.emboss_name)
                    .hint_text(Message::MaterialEmbossMapNameHint.text(lang))
                    .desired_width(width),
            );
            let _ = field;
            let typed = window.emboss_name.trim().to_owned();
            let confirm =
                ui.add_enabled(!typed.is_empty(), egui::Button::new(Message::MaterialEmbossSaveConfirm.text(lang)));
            if confirm.clicked()
                && let Some(current) = emboss.clone()
            {
                *act = Some(Act::SaveProceduralMap { name: typed, emboss: current });
                window.emboss_naming = false;
                window.emboss_name.clear();
            }
            if ui.button(Message::Cancel.text(lang)).clicked() {
                window.emboss_naming = false;
                window.emboss_name.clear();
            }
        });
    }
    let Some(current) = emboss.clone() else {
        return;
    };
    let mut preset = current.kind().preset();
    let selected_label = match preset {
        Some(found) => emboss_preset_choice(found, lang),
        None => Message::MaterialEmbossCustom.text(lang).to_owned(),
    };
    let mut length_mm = current.length().millimetres_f64();
    let mut width_mm = current.width().millimetres_f64();
    let mut depth_mm = current.depth().millimetres_f64();
    let mut angle = current.grain_angle().millidegrees() as f64 / 1000.0;
    let current_seed = current.seed();
    let mut roughness = current.roughness();
    let mut contrast = current.contrast();
    let mut settings = current.kind().settings();
    let mut chosen: Option<EmbossKind> = None;
    let mut chosen_seed: Option<u32> = None;
    let mut any_edit = false;
    let mut stretch_edited = false;
    let avail = ui.available_width();
    let preview_side = if avail >= 420.0 {
        EMBOSS_PREVIEW_SIDE
    } else if avail >= 260.0 {
        104.0
    } else {
        0.0
    };
    let left_w = if preview_side > 0.0 { (avail - preview_side - SURFACE_CARD_GAP).max(180.0) } else { avail };
    let relief = window.emboss_texture(ui.ctx(), "active-emboss", &current);
    let variation_open = window.emboss_variation_open;
    let variation_previews: Vec<(usize, u32, TextureHandle)> = if variation_open {
        EMBOSS_VARIATIONS
            .iter()
            .enumerate()
            .map(|(index, seed)| {
                let emboss = current.clone().with_seed(*seed);
                let texture = window.emboss_texture(ui.ctx(), &format!("variation-{index}"), &emboss);
                (index, *seed, texture)
            })
            .collect()
    } else {
        Vec::new()
    };
    let mut variation_anchor: Option<Response> = None;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = SURFACE_CARD_GAP;
        let left =
            ui.allocate_ui_with_layout(egui::vec2(left_w, 0.0), egui::Layout::top_down(egui::Align::LEFT), |ui| {
                ui.set_width(left_w);
                egui::Grid::new("material.emboss").num_columns(2).spacing([theme::STEP * 2.0, theme::STEP]).show(
                    ui,
                    |ui| {
                        row_label(ui, lang, Message::MaterialEmbossPattern);
                        egui::ComboBox::from_id_salt("material.emboss_pattern").selected_text(selected_label).show_ui(
                            ui,
                            |ui| {
                                if ui
                                    .selectable_label(preset.is_none(), Message::MaterialEmbossCustom.text(lang))
                                    .clicked()
                                    && preset.is_some()
                                {
                                    preset = None;
                                    chosen = Some(EmbossKind::Custom(Box::new(settings.clone())));
                                }
                                for option in EmbossPreset::ALL {
                                    if ui
                                        .selectable_label(preset == Some(option), emboss_preset_choice(option, lang))
                                        .clicked()
                                        && preset != Some(option)
                                    {
                                        preset = Some(option);
                                        chosen = Some(EmbossKind::Preset(option));
                                    }
                                }
                            },
                        );
                        ui.end_row();
                        length_row(ui, flags, lang, Message::MaterialEmbossDepth, &mut depth_mm, 0.0..=2.0);
                        length_row(ui, flags, lang, Message::MaterialEmbossLength, &mut length_mm, 10.0..=6000.0);
                        length_row(ui, flags, lang, Message::MaterialEmbossWidth, &mut width_mm, 10.0..=6000.0);
                        row_label(ui, lang, Message::MaterialEmbossGrainAngle);
                        ui.horizontal(|ui| {
                            let field = Scrub::new(&mut angle)
                                .decimals(1)
                                .speed(1.0)
                                .range(0.0..=359.9)
                                .width(FIELD_WIDTH)
                                .unit("°");
                            if ui.add(field).changed() {
                                any_edit = true;
                            }
                        });
                        ui.end_row();
                        row_label(ui, lang, Message::MaterialEmbossFibreStretch);
                        ui.horizontal(|ui| {
                            let field = Scrub::new(&mut settings.fibre_stretch)
                                .decimals(1)
                                .speed(0.1)
                                .range(1.0..=64.0)
                                .width(FIELD_WIDTH);
                            if ui.add(field).changed() {
                                stretch_edited = true;
                            }
                        });
                        ui.end_row();
                        row_label_hint(
                            ui,
                            lang,
                            Message::MaterialEmbossVariation,
                            Message::MaterialEmbossVariationsHint,
                        );
                        let selected_index =
                            EMBOSS_VARIATIONS.iter().position(|seed| *seed == current_seed).unwrap_or(0);
                        let variation_label =
                            Message::MaterialEmbossVariationOption.with(lang, [(selected_index + 1).to_string()]);
                        let button = ui
                            .add(egui::Button::new(variation_label).small())
                            .on_hover_text(Message::MaterialEmbossVariationsHint.text(lang));
                        if button.clicked() {
                            window.emboss_variation_open = !window.emboss_variation_open;
                        }
                        variation_anchor = Some(button);
                        ui.end_row();
                        field_row(ui, flags, lang, Message::MaterialEmbossRoughness, &mut roughness, 0.0..=1.0, "");
                        field_row(ui, flags, lang, Message::MaterialEmbossContrast, &mut contrast, 0.0..=1.0, "");
                    },
                );
                if preset.is_none() {
                    egui::CollapsingHeader::new(
                        RichText::new(Message::MaterialEmbossSettings.text(lang)).small().color(theme::text_dim(ui)),
                    )
                    .default_open(false)
                    .show(ui, |ui| {
                        let mut edits = false;
                        egui::Grid::new("material.emboss_settings")
                            .num_columns(2)
                            .spacing([theme::STEP * 2.0, theme::STEP])
                            .show(ui, |ui| {
                                emboss_row(
                                    ui,
                                    lang,
                                    Message::MaterialEmbossMicro,
                                    &mut settings.micro,
                                    0.0..=4.0,
                                    &mut edits,
                                );
                                emboss_row(
                                    ui,
                                    lang,
                                    Message::MaterialEmbossFilm,
                                    &mut settings.film,
                                    0.0..=4.0,
                                    &mut edits,
                                );
                                emboss_row(
                                    ui,
                                    lang,
                                    Message::MaterialEmbossPebble,
                                    &mut settings.pebble,
                                    0.0..=4.0,
                                    &mut edits,
                                );
                                count_row(
                                    ui,
                                    lang,
                                    Message::MaterialEmbossBands,
                                    &mut settings.bands,
                                    0.0..=512.0,
                                    &mut edits,
                                );
                                count_row(
                                    ui,
                                    lang,
                                    Message::MaterialEmbossFineLines,
                                    &mut settings.fine,
                                    0.0..=512.0,
                                    &mut edits,
                                );
                                emboss_row(
                                    ui,
                                    lang,
                                    Message::MaterialEmbossWarp,
                                    &mut settings.warp,
                                    0.0..=4.0,
                                    &mut edits,
                                );
                                emboss_row(
                                    ui,
                                    lang,
                                    Message::MaterialEmbossBandWeight,
                                    &mut settings.band,
                                    0.0..=4.0,
                                    &mut edits,
                                );
                                emboss_row(
                                    ui,
                                    lang,
                                    Message::MaterialEmbossFineWeight,
                                    &mut settings.fine_weight,
                                    0.0..=4.0,
                                    &mut edits,
                                );
                                emboss_row(
                                    ui,
                                    lang,
                                    Message::MaterialEmbossBreaks,
                                    &mut settings.breaks,
                                    0.0..=1.0,
                                    &mut edits,
                                );
                                emboss_row(
                                    ui,
                                    lang,
                                    Message::MaterialEmbossBandShape,
                                    &mut settings.band_shape,
                                    0.2..=4.0,
                                    &mut edits,
                                );
                                emboss_row(
                                    ui,
                                    lang,
                                    Message::MaterialEmbossValley,
                                    &mut settings.valley,
                                    0.0..=4.0,
                                    &mut edits,
                                );
                                emboss_row(
                                    ui,
                                    lang,
                                    Message::MaterialEmbossFibre,
                                    &mut settings.fibre,
                                    0.0..=4.0,
                                    &mut edits,
                                );
                                emboss_row(
                                    ui,
                                    lang,
                                    Message::MaterialEmbossFibreWarp,
                                    &mut settings.fibre_warp,
                                    0.0..=64.0,
                                    &mut edits,
                                );
                                emboss_row(
                                    ui,
                                    lang,
                                    Message::MaterialEmbossFibreShape,
                                    &mut settings.fibre_shape,
                                    1.0..=3.0,
                                    &mut edits,
                                );
                                count_row(
                                    ui,
                                    lang,
                                    Message::MaterialEmbossPores,
                                    &mut settings.pores,
                                    0.0..=4096.0,
                                    &mut edits,
                                );
                                let mut pore_length = settings.pore_length.millimetres_f64();
                                let mut pore_width = settings.pore_width.millimetres_f64();
                                let mut crack_length = settings.crack_length.millimetres_f64();
                                let mut crack_width = settings.crack_width.millimetres_f64();
                                length_row(
                                    ui,
                                    flags,
                                    lang,
                                    Message::MaterialEmbossPoreLength,
                                    &mut pore_length,
                                    0.1..=60.0,
                                );
                                length_row(
                                    ui,
                                    flags,
                                    lang,
                                    Message::MaterialEmbossPoreWidth,
                                    &mut pore_width,
                                    0.05..=30.0,
                                );
                                settings.pore_length = mm_length(pore_length);
                                settings.pore_width = mm_length(pore_width);
                                emboss_row(
                                    ui,
                                    lang,
                                    Message::MaterialEmbossPoreDepth,
                                    &mut settings.pore_depth,
                                    0.0..=4.0,
                                    &mut edits,
                                );
                                emboss_row(
                                    ui,
                                    lang,
                                    Message::MaterialEmbossPoreJitter,
                                    &mut settings.pore_jitter,
                                    0.0..=1.5,
                                    &mut edits,
                                );
                                emboss_row(
                                    ui,
                                    lang,
                                    Message::MaterialEmbossPoreShape,
                                    &mut settings.pore_shape,
                                    1.0..=6.0,
                                    &mut edits,
                                );
                                count_row(
                                    ui,
                                    lang,
                                    Message::MaterialEmbossCracks,
                                    &mut settings.cracks,
                                    0.0..=4096.0,
                                    &mut edits,
                                );
                                length_row(
                                    ui,
                                    flags,
                                    lang,
                                    Message::MaterialEmbossCrackLength,
                                    &mut crack_length,
                                    0.5..=120.0,
                                );
                                length_row(
                                    ui,
                                    flags,
                                    lang,
                                    Message::MaterialEmbossCrackWidth,
                                    &mut crack_width,
                                    0.05..=30.0,
                                );
                                settings.crack_length = mm_length(crack_length);
                                settings.crack_width = mm_length(crack_width);
                                emboss_row(
                                    ui,
                                    lang,
                                    Message::MaterialEmbossCrackDepth,
                                    &mut settings.crack_depth,
                                    0.0..=4.0,
                                    &mut edits,
                                );
                                emboss_row(
                                    ui,
                                    lang,
                                    Message::MaterialEmbossRoughNoise,
                                    &mut settings.rough_micro,
                                    0.0..=1.0,
                                    &mut edits,
                                );
                            });
                        any_edit |= edits;
                    });
                }
            });
        let left_response = left.response;
        let left_height = left_response.rect.height().max(120.0);
        if preview_side > 0.0 {
            ui.allocate_ui_with_layout(
                egui::vec2(preview_side, left_height),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_width(preview_side);
                    let picture_ink = theme::picture(ui);
                    preview_tile(ui, lang, Message::MaterialEmbossPreview, left_height, |painter, rect| {
                        let square = rect.width().min(rect.height());
                        let square = Rect::from_center_size(rect.center(), egui::vec2(square, square));
                        paint_relief_cover(painter, &relief, square.shrink(2.0), picture_ink);
                    });
                },
            );
        }
    });
    if let Some(anchor) = variation_anchor {
        let mut open = window.emboss_variation_open;
        let mut selected: Option<u32> = None;
        let selected_index = EMBOSS_VARIATIONS.iter().position(|seed| *seed == current_seed).unwrap_or(0);
        egui::Popup::from_response(&anchor)
            .id(Id::unique("material.emboss_variation"))
            .open_bool(&mut open)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .align(egui::RectAlign::BOTTOM_START)
            .gap(2.0)
            .show(|ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if variation_previews.is_empty() {
                        ui.label(RichText::new(Message::MaterialEmbossVariationsHint.text(lang)).small());
                    }
                    for (index, seed, texture) in &variation_previews {
                        let label = Message::MaterialEmbossVariationOption.with(lang, [(index + 1).to_string()]);
                        let (rect, response) = ui.allocate_exact_size(egui::vec2(64.0, 78.0), Sense::click());
                        if ui.is_rect_visible(rect) {
                            let painter = ui.painter_at(rect);
                            let image = Rect::from_min_size(rect.min, egui::vec2(rect.width(), 58.0));
                            painter.rect_filled(image, 3, theme::control(ui));
                            paint_relief_cover(&painter, texture, image.shrink(1.0), theme::picture(ui));
                            let border = if *index == selected_index { theme::accent(ui) } else { theme::line(ui) };
                            painter.rect_stroke(image, 3, Stroke::new(1.0, border), StrokeKind::Inside);
                            let text =
                                painter.layout_no_wrap(label.clone(), FontId::proportional(11.0), theme::text(ui));
                            painter.galley(
                                pos2(rect.center().x - text.size().x * 0.5, image.bottom() + 5.0),
                                text,
                                theme::text(ui),
                            );
                        }
                        let accessible = label.clone();
                        response.widget_info(move || {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, accessible.clone())
                        });
                        if response.clicked() {
                            selected = Some(*seed);
                        }
                    }
                });
            });
        window.emboss_variation_open = open && selected.is_none();
        if let Some(seed) = selected {
            chosen_seed = Some(seed);
            window.emboss_variation_open = false;
        }
    }
    if let Some(seed) = chosen_seed {
        any_edit = true;
        let next = current.clone().with_seed(seed);
        editing.emboss = Some(next);
        if any_edit {
            flags.typed(ui);
        }
        return;
    }
    if stretch_edited {
        any_edit = true;
        preset = None;
        chosen = Some(EmbossKind::Custom(Box::new(settings.clone())));
    }
    let rebuilt = match chosen {
        Some(kind) => current.clone().with_kind(kind),
        None => {
            let kind = match preset {
                Some(found) => EmbossKind::Preset(found),
                None => EmbossKind::Custom(Box::new(settings)),
            };
            current
                .clone()
                .replacing_kind(kind)
                .and_then(|emboss| emboss.with_length(mm_length(length_mm)))
                .and_then(|emboss| emboss.with_width(mm_length(width_mm)))
                .and_then(|emboss| emboss.with_depth(mm_length(depth_mm)))
                .and_then(|emboss| {
                    emboss.with_grain_angle(units::Degrees::from_millidegrees((angle * 1000.0).round() as i64))
                })
                .and_then(|emboss| emboss.with_roughness(roughness))
                .and_then(|emboss| emboss.with_contrast(contrast))
        }
    };
    match rebuilt {
        Ok(next) if next != current => {
            editing.emboss = Some(next);
            if any_edit {
                flags.typed(ui);
            }
        }
        Ok(_) => {}
        Err(refusal) => {
            editing.emboss = Some(current);
            ui.label(RichText::new(refusal.to_string()).small().color(theme::danger(ui)));
        }
    }
}

/// One real-valued generator setting of a custom emboss row (U201).
fn emboss_row(ui: &mut Ui, lang: Lang, label: Message, value: &mut f32, range: RangeInclusive<f32>, edited: &mut bool) {
    row_label(ui, lang, label);
    if number(ui, value, range, "").changed() {
        *edited = true;
    }
    ui.end_row();
}

/// A whole-number generator setting through the one scrubbing field (U201).
fn count_row(ui: &mut Ui, lang: Lang, label: Message, value: &mut u32, range: RangeInclusive<f32>, edited: &mut bool) {
    row_label(ui, lang, label);
    let mut number_value = *value as f32;
    if number(ui, &mut number_value, range, "").changed() {
        *value = number_value.round().clamp(0.0, u32::MAX as f32) as u32;
        *edited = true;
    }
    ui.end_row();
}

/// A length from millimetres, rounded to the micrometre a record stores.
fn mm_length(millimetres: f64) -> Length {
    if !millimetres.is_finite() {
        return Length::ZERO;
    }
    Length::from_micrometres((millimetres * 1000.0).round() as i64)
}

/// The label of a built-in emboss preset: its stable structure code, which a workshop reads as
/// the class name (PG, HG, ST10, ST28 …).
fn emboss_preset_name(preset: EmbossPreset) -> String {
    preset.code().to_ascii_uppercase()
}

/// A readable name for one built-in emboss preset, so the code is not the only thing a maker sees.
fn emboss_preset_title(preset: EmbossPreset, lang: Lang) -> &'static str {
    match preset {
        EmbossPreset::Pg => Message::MaterialEmbossPresetPg.text(lang),
        EmbossPreset::Hg => Message::MaterialEmbossPresetHg.text(lang),
        EmbossPreset::Pm => Message::MaterialEmbossPresetPm.text(lang),
        EmbossPreset::Sm => Message::MaterialEmbossPresetSm.text(lang),
        EmbossPreset::St2 => Message::MaterialEmbossPresetSt2.text(lang),
        EmbossPreset::St15 => Message::MaterialEmbossPresetSt15.text(lang),
        EmbossPreset::St9 => Message::MaterialEmbossPresetSt9.text(lang),
        EmbossPreset::St10 => Message::MaterialEmbossPresetSt10.text(lang),
        EmbossPreset::St12 => Message::MaterialEmbossPresetSt12.text(lang),
        EmbossPreset::St22 => Message::MaterialEmbossPresetSt22.text(lang),
        EmbossPreset::St28 => Message::MaterialEmbossPresetSt28.text(lang),
        EmbossPreset::St29 => Message::MaterialEmbossPresetSt29.text(lang),
        EmbossPreset::St38 => Message::MaterialEmbossPresetSt38.text(lang),
        EmbossPreset::St37 => Message::MaterialEmbossPresetSt37.text(lang),
        EmbossPreset::St33 => Message::MaterialEmbossPresetSt33.text(lang),
        EmbossPreset::St36 => Message::MaterialEmbossPresetSt36.text(lang),
    }
}

/// "CODE — readable name" for one built-in preset in a picker.
fn emboss_preset_choice(preset: EmbossPreset, lang: Lang) -> String {
    format!("{} — {}", emboss_preset_name(preset), emboss_preset_title(preset, lang))
}

/// The right column: the preview header, shape and environment icons, the swatch and its toolbar.
fn preview_pane(
    ui: &mut Ui,
    window: &mut MaterialWindow,
    library: &Catalog,
    preview: Option<Preview<'_>>,
    texture: Option<TexturePreview<'_>>,
    act: &mut Option<Act>,
) {
    let lang = crate::language(ui.ctx());
    if window.tab == Tab::Materials {
        window.last_preview_rect = Some(ui.max_rect());
    }
    let textures_tab = window.tab == Tab::Textures;
    let procedural_tab = window.tab == Tab::Procedural;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let heading = if textures_tab {
            Message::MaterialsTexturePreview
        } else if procedural_tab {
            Message::MaterialsTabProcedural
        } else {
            Message::MaterialsPreview
        };
        ui.add(egui::Label::new(RichText::new(heading.text(lang)).strong().small()).truncate());
        if !textures_tab && !procedural_tab {
            help_button(ui, lang, Message::MaterialHelpPreview);
        }
        if !textures_tab && !procedural_tab {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let pin = crate::icons::icon_button_sized(
                    ui,
                    crate::icons::actions::PIN,
                    ICON_CELL,
                    12.0,
                    Message::MaterialPreviewPinHint.text(lang),
                    true,
                    window.pinned,
                );
                if pin.clicked() {
                    window.pinned = !window.pinned;
                    if !window.pinned {
                        window.notice = None;
                    }
                }
                if let Some(editing) = window.editing.as_ref() {
                    let badge = match editing.kind {
                        MaterialKind::Surface => Message::SectionSurface,
                        MaterialKind::Light => Message::SectionLight,
                    };
                    ui.label(RichText::new(badge.text(lang)).small().color(theme::accent(ui)));
                }
            });
        }
    });
    if textures_tab {
        egui::ScrollArea::vertical().id_salt("material.texture_inspector").auto_shrink([false, false]).show(ui, |ui| {
            if window.generator_open {
                texture_generator_form(ui, window, library, act, lang);
            } else {
                texture_preview(ui, window, library, texture, act, lang);
            }
        });
        return;
    }
    if procedural_tab {
        egui::ScrollArea::vertical().id_salt("material.procedural_inspector").auto_shrink([false, false]).show(
            ui,
            |ui| {
                procedural_preview(ui, window, library, act, lang);
            },
        );
        return;
    }
    // One row for every view-state icon: shape, studio, reset (U205).
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for shape in PreviewShape::ALL {
            let (icon, hint) = shape.icon();
            let response = crate::icons::icon_button_sized(
                ui,
                icon,
                ICON_CELL,
                14.0,
                hint.text(lang),
                true,
                window.shape == shape,
            );
            if response.clicked() {
                window.shape = shape;
            }
        }
        ui.add_space(6.0);
        for environment in PreviewEnvironment::ALL {
            let (icon, hint) = environment.icon();
            let response = crate::icons::icon_button_sized(
                ui,
                icon,
                ICON_CELL,
                14.0,
                hint.text(lang),
                true,
                window.environment == environment,
            );
            if response.clicked() {
                window.environment = environment;
            }
        }
        ui.add_space(6.0);
        let can_reset = !window.view.is_default();
        let reset = crate::icons::icon_button_sized(
            ui,
            crate::icons::view::RESTORE,
            ICON_CELL,
            14.0,
            Message::MaterialPreviewResetViewHint.text(lang),
            can_reset,
            false,
        );
        if reset.clicked() {
            window.view = PreviewView::default();
        }
    });
    if window.shape == PreviewShape::Model {
        // The Model shape picks a built-in preview model or a model file of the person's own (U203,
        // U205), and turns a user model a quarter at a time.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for model in PreviewModel::BUILTINS {
                let label = model.builtin_label(lang).unwrap_or_default();
                if ui.selectable_label(window.model == model, label).clicked() {
                    window.model = model;
                }
            }
            let choose = ui.button(Message::MaterialPreviewModelChoose.text(lang));
            if crate::icons::hinted(choose, Message::MaterialPreviewModelChooseHint.text(lang), true).clicked() {
                *act = Some(Act::PickPreviewModel);
            }
            let turn = crate::icons::icon_button_sized(
                ui,
                crate::icons::transform::ROTATE,
                ICON_CELL,
                14.0,
                Message::MaterialPreviewTurnHint.text(lang),
                true,
                false,
            );
            if turn.clicked() {
                window.model_turn = window.model_turn.wrapping_add(1) % 4;
            }
        });
        if let Some(path) = window.model.user_path() {
            let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            let label = Message::MaterialPreviewModelUser.with(lang, [name]);
            ui.add(egui::Label::new(RichText::new(label).small().color(theme::text_dim(ui))).truncate())
                .on_hover_text(path.display().to_string());
        }
    }
    let showing_material = matches!(window.selection, Node::Material(_))
        && window.editing.as_ref().is_some_and(|editing| window.selection == Node::Material(editing.id));
    if showing_material {
        let Some(editing) = window.editing.take() else {
            return;
        };
        let texture = window.texture(ui.ctx(), preview);
        let render_texture = window.render_texture(ui.ctx(), preview);
        swatch(ui, window, &editing, render_texture.as_ref(), texture.as_ref());
        window.editing = Some(editing);
    } else {
        let (_, _, display) = creation_target(window, library, lang);
        egui::Frame::new()
            .fill(theme::panel(ui))
            .stroke(Stroke::new(1.0, theme::line(ui)))
            .corner_radius(egui::CornerRadius::same(theme::RADIUS))
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(display).strong().small()).truncate());
                ui.add(
                    egui::Label::new(
                        RichText::new(Message::MaterialsFolderContents.text(lang)).small().color(theme::text_dim(ui)),
                    )
                    .truncate(),
                );
            });
    }
    ui.add_space(theme::STEP);
    let row_gap = theme::STEP;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = row_gap;
        let width = ((ui.available_width() - row_gap) * 0.5).max(40.0);
        let live_label = if window.live { Message::MaterialPreviewLive } else { Message::MaterialPreviewPaused };
        let live = ui.add_sized(
            egui::vec2(width, ROW_HEIGHT),
            egui::Button::new(RichText::new(live_label.text(lang)).small()).selected(window.live),
        );
        if live.on_hover_text(Message::MaterialPreviewLiveHint.text(lang)).clicked() {
            window.live = !window.live;
        }
        let once = ui.add_sized(
            egui::vec2(width, ROW_HEIGHT),
            egui::Button::new(RichText::new(Message::MaterialPreviewRenderOnce.text(lang)).small()).truncate(),
        );
        if once.on_hover_text(Message::MaterialPreviewRenderOnceHint.text(lang)).clicked() {
            window.render_once = true;
        }
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let gap = 2.0;
        let width = ((ui.available_width() - 2.0 * gap) / 3.0).max(32.0);
        for value in PREVIEW_RESOLUTIONS {
            let label = Message::MaterialPreviewPixels.with(lang, [value.to_string()]);
            let button = ui
                .add_sized(
                    egui::vec2(width, ROW_HEIGHT),
                    egui::Button::new(RichText::new(label).small()).selected(window.resolution == value),
                )
                .on_hover_text(Message::MaterialPreviewResolution.text(lang));
            if button.clicked() {
                window.resolution = value;
            }
        }
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.label(RichText::new(Message::RenderSamples.text(lang)).small().color(theme::text_dim(ui)));
        let gap = 2.0;
        let width = ((ui.available_width() - 2.0 * gap) / 3.0).max(32.0);
        for value in PREVIEW_SAMPLE_CHOICES {
            let label = format!("{value}");
            let button = ui
                .add_sized(
                    egui::vec2(width, ROW_HEIGHT),
                    egui::Button::new(RichText::new(label).small()).selected(window.samples == value),
                )
                .on_hover_text(Message::MaterialPreviewSamplesHint.text(lang));
            if button.clicked() {
                window.samples = value;
            }
        }
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::STEP * 2.0;
        ui.label(RichText::new(Message::RenderExposure.text(lang)).small().color(theme::text_dim(ui)));
        let field_width = (ui.available_width() - 18.0).clamp(48.0, 110.0);
        let mut exposure = window.exposure;
        let field = Scrub::new(&mut exposure)
            .decimals(2)
            .speed(0.02)
            .range(PREVIEW_EXPOSURE_RANGE)
            .width(field_width)
            .unit("×");
        if ui.add(field).changed() {
            window.exposure = exposure;
        }
    });
}

/// The readable label of one procedural texture family.
fn texture_family_label(family: TextureFamily, lang: Lang) -> &'static str {
    match family {
        TextureFamily::Wood => Message::MaterialsGenerateFamilyWood.text(lang),
        TextureFamily::Parquet => Message::MaterialsGenerateFamilyParquet.text(lang),
        TextureFamily::Laminate => Message::MaterialsGenerateFamilyLaminate.text(lang),
        TextureFamily::Marble => Message::MaterialsGenerateFamilyMarble.text(lang),
        TextureFamily::Ceramic => Message::MaterialsGenerateFamilyCeramic.text(lang),
        TextureFamily::Fruit => Message::MaterialsGenerateFamilyFruit.text(lang),
    }
}

/// The procedural texture generator form in the Textures inspector (Y30): one primary Generate
/// action, Cancel, and the family-dependent rows disabled in place with their reason.
fn texture_generator_form(
    ui: &mut Ui,
    window: &mut MaterialWindow,
    library: &Catalog,
    act: &mut Option<Act>,
    lang: Lang,
) {
    let mut draft = window.generator.clone();
    let attach_target = window
        .editing
        .as_ref()
        .filter(|editing| editing.kind == MaterialKind::Surface && editing.editable && !editing.fresh)
        .map(|editing| (editing.id, editing.name.clone()));
    let attachable = attach_target.is_some() && !window.dirty;
    let attach_reason =
        if attach_target.is_none() { Message::MaterialsGenerateAttachReason } else { Message::MaterialUnsaved };
    if !attachable {
        draft.attach = false;
    }
    let has_workspace = library.sources().any(|info| *info.kind() == LibraryKind::Workspace);
    let mut cancel_clicked = false;
    ui.horizontal(|ui| {
        ui.add(egui::Label::new(RichText::new(Message::MaterialsGenerateHeading.text(lang)).strong()).truncate());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(Message::Cancel.text(lang)).clicked() {
                cancel_clicked = true;
            }
        });
    });
    if cancel_clicked {
        window.generator_open = false;
        return;
    }
    let field_width = 176.0;
    let numeric_width = 60.0;
    let wood = draft.family == TextureFamily::Wood;
    let boards = matches!(draft.family, TextureFamily::Parquet | TextureFamily::Laminate);
    let ceramic = draft.family == TextureFamily::Ceramic;
    egui::Grid::new("material.generator").num_columns(2).spacing([theme::STEP * 2.0, theme::STEP]).show(ui, |ui| {
        row_label(ui, lang, Message::MaterialsGenerateFamily);
        let mut chosen_family = None;
        egui::ComboBox::from_id_salt("material.generator_family")
            .selected_text(texture_family_label(draft.family, lang))
            .width(field_width)
            .show_ui(ui, |ui| {
                for family in TextureFamily::ALL {
                    if ui.selectable_label(draft.family == family, texture_family_label(family, lang)).clicked()
                        && draft.family != family
                    {
                        chosen_family = Some(family);
                    }
                }
            });
        if let Some(family) = chosen_family {
            let previous_stem = format!("{}.png", draft.family.default_name());
            let palette = family.default_palette();
            draft.family = family;
            draft.palette_base = palette[0];
            draft.palette_accent = palette[palette.len() - 1];
            if draft.target.trim().is_empty() || draft.target.trim() == previous_stem {
                draft.target = format!("{}.png", family.default_name());
            }
        }
        ui.end_row();

        row_label(ui, lang, Message::MaterialsGenerateName);
        ui.add(
            egui::TextEdit::singleline(&mut draft.target)
                .hint_text(Message::MaterialsGenerateNameHint.text(lang))
                .desired_width(field_width),
        );
        ui.end_row();

        row_label(ui, lang, Message::MaterialsGenerateWidth);
        ui.horizontal(|ui| {
            let field = Scrub::new(&mut draft.width_px)
                .decimals(0)
                .speed(1.0)
                .range(f64::from(materials::MIN_TEXTURE_SIDE)..=f64::from(materials::MAX_TEXTURE_SIDE))
                .width(numeric_width)
                .unit("px");
            ui.add(field);
        });
        ui.end_row();

        row_label(ui, lang, Message::MaterialsGenerateHeight);
        ui.horizontal(|ui| {
            let field = Scrub::new(&mut draft.height_px)
                .decimals(0)
                .speed(1.0)
                .range(f64::from(materials::MIN_TEXTURE_SIDE)..=f64::from(materials::MAX_TEXTURE_SIDE))
                .width(numeric_width)
                .unit("px");
            ui.add(field);
        });
        ui.end_row();

        row_label(ui, lang, Message::MaterialsGenerateTileWidth);
        ui.horizontal(|ui| {
            let field = Scrub::new(&mut draft.tile_width_mm)
                .decimals(1)
                .speed(1.0)
                .range(10.0..=6000.0)
                .width(numeric_width)
                .unit("mm");
            ui.add(field);
        });
        ui.end_row();

        row_label(ui, lang, Message::MaterialsGenerateTileHeight);
        ui.horizontal(|ui| {
            let field = Scrub::new(&mut draft.tile_height_mm)
                .decimals(1)
                .speed(1.0)
                .range(10.0..=6000.0)
                .width(numeric_width)
                .unit("mm");
            ui.add(field);
        });
        ui.end_row();

        row_label(ui, lang, Message::MaterialsGenerateRepeat);
        ui.horizontal(|ui| {
            let field = Scrub::new(&mut draft.repeat)
                .decimals(0)
                .speed(0.1)
                .range(f64::from(materials::MIN_REPEAT)..=f64::from(materials::MAX_REPEAT))
                .width(numeric_width);
            ui.add(field);
        });
        ui.end_row();

        row_label(ui, lang, Message::MaterialsGenerateSeed);
        let seed_field = ui
            .add(
                egui::TextEdit::singleline(&mut draft.seed_text)
                    .hint_text(Message::MaterialsGenerateSeedHint.text(lang))
                    .desired_width(field_width),
            )
            .on_hover_text(Message::MaterialsGenerateSeedHint.text(lang));
        let _ = seed_field;
        ui.end_row();

        row_label(ui, lang, Message::MaterialsGenerateColour);
        let base_response = ui.add(ColorPickerButton { rgb: &mut draft.palette_base });
        let _ = base_response.on_hover_text(Message::MaterialColorPicker.text(lang));
        ui.end_row();

        row_label(ui, lang, Message::MaterialsGenerateAccent);
        let accent_response = ui.add(ColorPickerButton { rgb: &mut draft.palette_accent });
        let _ = accent_response.on_hover_text(Message::MaterialColorPicker.text(lang));
        ui.end_row();

        let wood_reason = Message::MaterialsGenerateWoodOnly.text(lang);
        row_label(ui, lang, Message::MaterialsGenerateKnots);
        ui.horizontal(|ui| {
            let field = Scrub::new(&mut draft.knot_frequency)
                .decimals(0)
                .speed(1.0)
                .range(0.0..=f64::from(materials::MAX_KNOT_FREQUENCY))
                .width(numeric_width);
            let response = ui.add_enabled(wood, field);
            if !wood {
                response.on_disabled_hover_text(wood_reason);
            }
        });
        ui.end_row();

        row_label(ui, lang, Message::MaterialsGenerateKnotScatter);
        ui.horizontal(|ui| {
            let field = Scrub::new(&mut draft.knot_scatter_percent)
                .decimals(0)
                .speed(1.0)
                .range(0.0..=100.0)
                .width(numeric_width)
                .unit("%");
            let response = ui.add_enabled(wood, field);
            if !wood {
                response.on_disabled_hover_text(wood_reason);
            }
        });
        ui.end_row();

        row_label(ui, lang, Message::MaterialsGenerateKnotSize);
        ui.horizontal(|ui| {
            let field = Scrub::new(&mut draft.knot_size_mm)
                .decimals(1)
                .speed(1.0)
                .range(2.0..=500.0)
                .width(numeric_width)
                .unit("mm");
            let response = ui.add_enabled(wood, field);
            if !wood {
                response.on_disabled_hover_text(wood_reason);
            }
        });
        ui.end_row();

        let boards_reason = Message::MaterialsGenerateBoardsOnly.text(lang);
        row_label(ui, lang, Message::MaterialsGeneratePlankAngle);
        ui.horizontal(|ui| {
            let field = Scrub::new(&mut draft.plank_angle_deg)
                .decimals(1)
                .speed(1.0)
                .range(0.0..=359.9)
                .width(numeric_width)
                .unit("°");
            let response = ui.add_enabled(boards, field);
            if !boards {
                response.on_disabled_hover_text(boards_reason);
            }
        });
        ui.end_row();

        row_label(ui, lang, Message::MaterialsGeneratePlankWidth);
        ui.horizontal(|ui| {
            let field = Scrub::new(&mut draft.plank_width_mm)
                .decimals(1)
                .speed(1.0)
                .range(10.0..=1000.0)
                .width(numeric_width)
                .unit("mm");
            let response = ui.add_enabled(boards, field);
            if !boards {
                response.on_disabled_hover_text(boards_reason);
            }
        });
        ui.end_row();

        row_label(ui, lang, Message::MaterialsGeneratePlankLength);
        ui.horizontal(|ui| {
            let field = Scrub::new(&mut draft.plank_length_mm)
                .decimals(1)
                .speed(1.0)
                .range(50.0..=6000.0)
                .width(numeric_width)
                .unit("mm");
            let response = ui.add_enabled(boards, field);
            if !boards {
                response.on_disabled_hover_text(boards_reason);
            }
        });
        ui.end_row();

        let ceramic_reason = Message::MaterialsGenerateCeramicOnly.text(lang);
        row_label(ui, lang, Message::MaterialsGenerateGrout);
        ui.horizontal(|ui| {
            let field = Scrub::new(&mut draft.grout_mm)
                .decimals(1)
                .speed(0.1)
                .range(0.5..=20.0)
                .width(numeric_width)
                .unit("mm");
            let response = ui.add_enabled(ceramic, field);
            if !ceramic {
                response.on_disabled_hover_text(ceramic_reason);
            }
        });
        ui.end_row();

        row_label(ui, lang, Message::MaterialsGenerateAttach);
        let attach = ui.add_enabled(
            attachable,
            egui::Checkbox::new(&mut draft.attach, Message::MaterialsGenerateAttach.text(lang)),
        );
        let attach = if attachable {
            attach.on_hover_text(Message::MaterialsGenerateAttachHint.text(lang))
        } else {
            attach.on_disabled_hover_text(attach_reason.text(lang))
        };
        let _ = attach;
        ui.end_row();

        row_label(ui, lang, Message::MaterialsGenerateDirection);
        ui.horizontal(|ui| {
            let field = Scrub::new(&mut draft.direction_deg)
                .decimals(1)
                .speed(1.0)
                .range(0.0..=359.9)
                .width(numeric_width)
                .unit("°");
            let enabled = attachable && draft.attach;
            let response = ui.add_enabled(enabled, field);
            if !enabled {
                let reason = if attachable { Message::MaterialsGenerateAttachReason } else { attach_reason };
                response.on_disabled_hover_text(reason.text(lang));
            }
        });
        ui.end_row();
    });
    ui.add_space(theme::STEP);
    let name_ready = !draft.target.trim().is_empty();
    let can_generate = name_ready && has_workspace;
    let disabled_reason = if !name_ready {
        Some(Message::MaterialsGenerateNameReason)
    } else if !has_workspace {
        Some(Message::MaterialsGenerateNoWorkshop)
    } else {
        None
    };
    let mut generate_clicked = false;
    ui.horizontal(|ui| {
        let button = ui.add_enabled(can_generate, egui::Button::new(Message::MaterialsGenerateConfirm.text(lang)));
        let button = match disabled_reason {
            Some(reason) => button.on_disabled_hover_text(reason.text(lang)),
            None => button,
        };
        if button.clicked() {
            generate_clicked = true;
        }
        if ui.button(Message::Cancel.text(lang)).clicked() {
            cancel_clicked = true;
        }
    });
    if cancel_clicked {
        window.generator_open = false;
        return;
    }
    if generate_clicked {
        match draft.seed_text.trim().parse::<u64>() {
            Ok(seed) => {
                let settings = TextureSettings {
                    family: draft.family,
                    width: draft.width_px.round().clamp(0.0, f64::from(u32::MAX)) as u32,
                    height: draft.height_px.round().clamp(0.0, f64::from(u32::MAX)) as u32,
                    tile_width: mm_length(draft.tile_width_mm),
                    tile_height: mm_length(draft.tile_height_mm),
                    repeat: draft.repeat.round().clamp(0.0, f64::from(u32::MAX)) as u32,
                    seed,
                    palette: Some(vec![draft.palette_base, draft.palette_accent]),
                    knot_frequency: draft.knot_frequency.round().clamp(0.0, f64::from(u32::MAX)) as u32,
                    knot_scatter: (draft.knot_scatter_percent / 100.0).clamp(0.0, 1.0) as f32,
                    knot_size: mm_length(draft.knot_size_mm),
                    plank_angle: Degrees::from_millidegrees((draft.plank_angle_deg * 1000.0).round() as i64),
                    plank_width: mm_length(draft.plank_width_mm),
                    plank_length: mm_length(draft.plank_length_mm),
                    grout: mm_length(draft.grout_mm),
                };
                let material = if draft.attach { attach_target.as_ref().map(|(id, _)| *id) } else { None };
                let direction = if draft.attach {
                    Some(Degrees::from_millidegrees((draft.direction_deg * 1000.0).round() as i64))
                } else {
                    None
                };
                *act = Some(Act::GenerateTexture {
                    target: draft.target.trim().to_owned(),
                    settings,
                    material,
                    direction,
                });
                window.generator_open = false;
            }
            Err(_) => {
                window.refused(Message::MaterialsGenerateSeedInvalid.text(lang));
            }
        }
    }
    window.generator = draft;
}

/// The Textures tab's inspector: the selected texture's picture in the colour space its slot
/// decides, its file facts, linked materials and compact icon actions (U202, U204).
fn texture_preview(
    ui: &mut Ui,
    window: &mut MaterialWindow,
    library: &Catalog,
    texture_preview: Option<TexturePreview<'_>>,
    act: &mut Option<Act>,
    lang: Lang,
) {
    let Some(path) = window.texture_selected.clone() else {
        ui.add(
            egui::Label::new(
                RichText::new(Message::MaterialsTextureSelect.text(lang)).small().color(theme::text_dim(ui)),
            )
            .wrap(),
        );
        return;
    };
    let assets = library.texture_assets();
    let Some(asset) = assets.iter().find(|asset| asset.path() == path) else {
        return;
    };
    // The slot decides the decoding: a decor or mask picture is sRGB colour, a normal map is linear
    // data, and a picture nobody names yet is shown as the colour it is (U202).
    let slot = texture_paint_slot(asset);
    ui.add(egui::Label::new(RichText::new(asset.name()).strong()).truncate());
    ui.add(
        egui::Label::new(RichText::new(path.clone()).small().color(theme::text_dim(ui)))
            .truncate()
            .show_tooltip_when_elided(false),
    )
    .on_hover_text(path.clone());
    ui.label(
        RichText::new(Message::MaterialsTextureLibrary.with(lang, [asset.library().to_owned()]))
            .small()
            .color(theme::text_dim(ui)),
    );
    if !asset.editable() {
        ui.add(
            egui::Label::new(RichText::new(Message::MaterialsReadOnly.text(lang)).small().color(theme::text_dim(ui)))
                .wrap(),
        );
    }
    let stage_width = ui.available_width().max(0.0);
    let stage = egui::vec2(stage_width, (stage_width / PREVIEW_STAGE_RATIO).max(160.0));
    let (rect, _) = ui.allocate_exact_size(stage, Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, theme::RADIUS, theme::control(ui));
    if let Some(texture) = texture_preview
        && texture.path == path
    {
        let handle = window.texture_picture_texture(ui.ctx(), texture, slot.is_colour());
        let size = handle.size_vec2();
        if size.x > 0.0 && size.y > 0.0 {
            let scale = (rect.width() / size.x).min(rect.height() / size.y);
            let target = Rect::from_center_size(rect.center(), size * scale);
            painter.image(handle.id(), target, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), theme::picture(ui));
        }
    }
    painter.rect_stroke(rect, theme::RADIUS, Stroke::new(1.0, theme::line(ui)), StrokeKind::Inside);
    ui.add_space(theme::STEP);
    ui.label(RichText::new(texture_used_by(asset.links().len(), lang)).small().color(theme::text_dim(ui)));
    if asset.links().is_empty() {
        ui.label(RichText::new(Message::MaterialsTextureUnused.text(lang)).small().color(theme::text_dim(ui)));
    } else {
        for link in asset.links() {
            let slot = match link.slot {
                TextureSlot::Decor => Message::MaterialDecor.text(lang),
                TextureSlot::Normal => Message::MaterialNormalMap.text(lang),
                TextureSlot::Mask => Message::MaterialsTextureSlotMask.text(lang),
            };
            let label = format!("{} · {slot}", link.name);
            let row = ui
                .add(egui::Button::new(RichText::new(label).small()).frame(false).truncate())
                .on_hover_text(Message::MaterialNamedBy.with(lang, [link.name.clone()]));
            if row.clicked()
                && let Some(record) = library.get(link.material)
            {
                window.tab = Tab::Materials;
                open_record(window, library, record, lang);
            }
        }
    }
    if !asset.editable() {
        return;
    }
    ui.add_space(theme::STEP);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let rename = crate::icons::icon_button_sized(
            ui,
            crate::icons::actions::RENAME,
            ICON_CELL,
            14.0,
            Message::MaterialsTextureRename.text(lang),
            true,
            window.texture_rename_open,
        );
        if rename.clicked() {
            window.texture_rename_open = true;
            window.texture_rename_focus = true;
            window.texture_rename_text = path.strip_prefix("textures/").unwrap_or(&path).to_owned();
            window.notice = None;
        }
        let replace = crate::icons::icon_button_sized(
            ui,
            crate::icons::actions::FILE_OPEN,
            ICON_CELL,
            14.0,
            Message::MaterialsTextureReplace.text(lang),
            true,
            false,
        );
        if replace.clicked() {
            *act = Some(Act::ReplaceTexture { path: path.clone() });
        }
        let duplicate = crate::icons::icon_button_sized(
            ui,
            crate::icons::actions::DUPLICATE,
            ICON_CELL,
            14.0,
            Message::MaterialsTextureDuplicate.text(lang),
            true,
            false,
        );
        if duplicate.clicked() {
            *act = Some(Act::DuplicateTexture { path: path.clone() });
        }
        let linked = !asset.links().is_empty();
        let delete_label = if linked { Message::MaterialsTextureDeleteInUse } else { Message::MaterialsTextureDelete };
        let delete = crate::icons::icon_button_sized(
            ui,
            crate::icons::actions::DELETE,
            ICON_CELL,
            14.0,
            delete_label.text(lang),
            !linked,
            false,
        );
        if delete.clicked() {
            *act = Some(Act::DeleteTexture { path: path.clone() });
        }
    });
    if window.texture_rename_open {
        let label = Message::MaterialsTextureRenameIn.with(lang, [path.clone()]);
        ui.add(egui::Label::new(RichText::new(label).small().color(theme::text_dim(ui))).truncate())
            .on_hover_text(Message::MaterialsTextureRenameHint.text(lang));
        let field = ui.add(
            egui::TextEdit::singleline(&mut window.texture_rename_text)
                .hint_text(Message::MaterialsTextureRenameField.text(lang))
                .desired_width(f32::INFINITY),
        );
        if window.texture_rename_focus {
            field.request_focus();
            window.texture_rename_focus = false;
        }
        ui.horizontal(|ui| {
            let typed = window.texture_rename_text.trim().to_owned();
            let confirm =
                ui.add_enabled(!typed.is_empty(), egui::Button::new(Message::MaterialsRenameConfirm.text(lang)));
            if confirm.clicked() {
                *act = Some(Act::RenameTexture { from: path.clone(), name: typed });
                window.texture_rename_open = false;
                window.texture_rename_text.clear();
            }
            if ui.button(Message::Cancel.text(lang)).clicked() {
                window.texture_rename_open = false;
                window.texture_rename_text.clear();
            }
        });
    }
}

/// The slot a texture's picture is painted in: colour (sRGB) when a decor or a mask names it or
/// nobody does, linear data when only a normal-map slot names it (U202).
fn texture_paint_slot(asset: &TextureAsset) -> TextureSlot {
    if asset.links().iter().any(|link| link.slot.is_colour()) || asset.links().is_empty() {
        TextureSlot::Decor
    } else {
        TextureSlot::Normal
    }
}

/// One display channel: a linear value shown through the sRGB encode the screen expects.
fn encode_srgb(linear: f32) -> u8 {
    let value = linear.clamp(0.0, 1.0);
    let encoded = if value <= 0.003_130_8 { 12.92 * value } else { 1.055 * value.powf(1.0 / 2.4) - 0.055 };
    (encoded * 255.0).round().clamp(0.0, 255.0) as u8
}

/// The picture as the preview shows it in `slot`: a colour slot's bytes are sRGB as they are; a
/// normal-map slot's bytes are linear data, so each channel is encoded to sRGB for display (U202).
fn texture_display(image: &egui::ColorImage, slot: TextureSlot) -> egui::ColorImage {
    if slot.is_colour() {
        return image.clone();
    }
    let bytes: Vec<u8> = image
        .pixels
        .iter()
        .flat_map(|pixel| {
            let [red, green, blue, alpha] = pixel.to_array();
            [
                encode_srgb(f32::from(red) / 255.0),
                encode_srgb(f32::from(green) / 255.0),
                encode_srgb(f32::from(blue) / 255.0),
                alpha,
            ]
        })
        .collect();
    egui::ColorImage::from_rgba_unmultiplied(image.size, &bytes)
}

/// One label cell of a two-column card grid: a fixed column so no translated word can widen it.
/// Whether a folder path is non-blank segments separated by `/`, within the record's limit.
fn valid_folder_path(folder: &str) -> bool {
    let trimmed = folder.trim();
    !trimmed.is_empty()
        && trimmed.chars().count() <= 60
        && trimmed.split('/').all(|part| !part.trim().is_empty() && part == part.trim())
}

/// One form label cell, always left-aligned at the same edge and truncated with one tooltip.
fn form_label(ui: &mut Ui, lang: Lang, name: Message, width: f32, hint: Option<Message>) -> Response {
    let text = name.text(lang);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), Sense::hover());
    if ui.is_rect_visible(rect) {
        let galley = egui::WidgetText::from(RichText::new(text).size(12.0).color(theme::text(ui))).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            width,
            egui::TextStyle::Body,
        );
        ui.painter().galley(pos2(rect.left(), rect.center().y - 0.5 * galley.size().y), galley, theme::text(ui));
    }
    response.on_hover_text(hint.map_or(text, |message| message.text(lang)))
}

/// A card-row label: the one measured label column (U205).
fn row_label(ui: &mut Ui, lang: Lang, name: Message) -> Response {
    form_label(ui, lang, name, LABEL_WIDTH, None)
}

/// The same label with an explicit explanatory tooltip.
fn row_label_hint(ui: &mut Ui, lang: Lang, name: Message, hint: Message) -> Response {
    form_label(ui, lang, name, LABEL_WIDTH, Some(hint))
}

/// One labelled number row in a two-column grid.
fn field_row(
    ui: &mut Ui,
    flags: &mut Flags,
    lang: Lang,
    name: Message,
    value: &mut f32,
    range: RangeInclusive<f32>,
    unit: &str,
) {
    row_label(ui, lang, name);
    ui.horizontal(|ui| {
        if number(ui, value, range, unit).changed() {
            flags.typed(ui);
        }
    });
    ui.end_row();
}

/// One labelled physical-size row in millimetres, with a fractional part allowed.
fn length_row(ui: &mut Ui, flags: &mut Flags, lang: Lang, name: Message, value: &mut f64, range: RangeInclusive<f64>) {
    row_label(ui, lang, name);
    ui.horizontal(|ui| {
        let field = Scrub::new(value).decimals(1).speed(1.0).range(range).width(FIELD_WIDTH).unit("mm");
        if ui.add(field).changed() {
            flags.typed(ui);
        }
    });
    ui.end_row();
}

/// One number of the record: the one scrubbing field, with its unit outside the box.
fn number(ui: &mut Ui, value: &mut f32, range: RangeInclusive<f32>, unit: &str) -> Response {
    number_enabled(ui, value, range, unit, true)
}

/// One number row of the record, enabled or disabled without wrapping the field in a child layout
/// that would claim the whole row's width (U204).
fn number_enabled(ui: &mut Ui, value: &mut f32, range: RangeInclusive<f32>, unit: &str, enabled: bool) -> Response {
    let mut field = Scrub::new(value).decimals(2).speed(0.01).range(range).width(FIELD_WIDTH);
    if !unit.is_empty() {
        field = field.unit(unit);
    }
    ui.add_enabled(enabled, field)
}

/// One of three linear RGB channels side by side, narrower so a triple fits a two-column card.
fn triple_number(ui: &mut Ui, value: &mut f32, range: RangeInclusive<f32>, enabled: bool) -> Response {
    let field = Scrub::new(value).decimals(2).speed(0.01).range(range).width(TRIPLE_FIELD_WIDTH);
    ui.add_enabled(enabled, field)
}

/// A linear RGB colour row: three channel fields and a colour-well picker (U205).
fn colour_row(
    ui: &mut Ui,
    flags: &mut Flags,
    lang: Lang,
    channels: &mut [f32; 3],
    range: RangeInclusive<f32>,
    enabled: bool,
) {
    ui.spacing_mut().item_spacing.x = 2.0;
    for channel in channels.iter_mut() {
        if triple_number(ui, channel, range.clone(), enabled).changed() {
            flags.typed(ui);
        }
    }
    let mut rgb = *channels;
    ui.scope(|ui| {
        ui.spacing_mut().interact_size = egui::vec2(ICON_CELL, ROW_HEIGHT);
        let response = ui
            .add_enabled(enabled, ColorPickerButton { rgb: &mut rgb })
            .on_hover_text(Message::MaterialColorPicker.text(lang));
        if response.changed() {
            *channels = rgb;
            flags.typed(ui);
        }
    });
}

/// A small adapter around egui's colour well so it can be disabled with its row.
struct ColorPickerButton<'a> {
    rgb: &'a mut [f32; 3],
}

impl egui::Widget for ColorPickerButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let label = Message::MaterialColorPicker.text(crate::language(ui.ctx())).to_owned();
        let enabled = ui.is_enabled();
        let response = ui.color_edit_button_rgb(self.rgb);
        response.widget_info(move || egui::WidgetInfo::labeled(egui::Role::ColorWell, enabled, label.clone()));
        response
    }
}

/// A two-or-three choice segmented row of equal-width buttons, so a click sets a visible value
/// instead of cycling an unknown state (U205). Returns the chosen index when one was clicked.
fn segmented(ui: &mut Ui, width: f32, labels: &[String], selected: usize, enabled: bool) -> Option<usize> {
    let mut chosen = None;
    let count = labels.len().max(1) as f32;
    let gap = 2.0;
    let cell = ((width - gap * (count - 1.0)) / count).max(24.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (index, label) in labels.iter().enumerate() {
            let button = ui.add_enabled(
                enabled,
                egui::Button::new(RichText::new(label.as_str()).small())
                    .selected(index == selected)
                    .min_size(egui::vec2(cell, ROW_HEIGHT)),
            );
            if button.clicked() {
                chosen = Some(index);
            }
        }
    });
    chosen
}

/// The preview: the shell's 3D trace when one is ready, else the flat swatch fallback.
fn swatch(
    ui: &mut Ui,
    window: &mut MaterialWindow,
    editing: &Editing,
    render: Option<&TextureHandle>,
    texture: Option<&TextureHandle>,
) {
    let lang = crate::language(ui.ctx());
    let stage_width = ui.available_width().max(0.0);
    let stage = egui::vec2(stage_width, (stage_width / PREVIEW_STAGE_RATIO).max(160.0));
    let (rect, response) = ui.allocate_exact_size(stage, Sense::click_and_drag());
    if render.is_some() {
        if response.dragged() {
            if response.dragged_by(egui::PointerButton::Secondary) || response.dragged_by(egui::PointerButton::Middle) {
                window.view.pan(response.drag_delta());
            } else {
                window.view.orbit(response.drag_delta());
            }
        }
        if response.hovered() {
            let scroll = ui.input(|input| input.smooth_scroll_delta.y);
            if scroll != 0.0 {
                window.view.zoom(scroll);
            }
        }
    }
    let response = response.on_hover_text(Message::MaterialPreviewControls.text(lang));
    let _ = response;
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, theme::RADIUS, theme::control(ui));
    let outline = Stroke::new(1.0, theme::line(ui));
    if let Some(render) = render {
        let size = render.size_vec2();
        if size.x > 0.0 && size.y > 0.0 {
            let scale = (rect.width() / size.x).min(rect.height() / size.y);
            let target = Rect::from_center_size(rect.center(), size * scale);
            painter.image(render.id(), target, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), theme::picture(ui));
        }
        painter.rect_stroke(rect, theme::RADIUS, outline, StrokeKind::Inside);
        return;
    }
    painter.rect_filled(rect, theme::RADIUS, ink(editing.colour));
    painter.rect_stroke(rect, 0, outline, StrokeKind::Inside);
    let picture = match (texture, editing.decor) {
        (Some(texture), true) if !editing.picture.trim().is_empty() => texture,
        _ => return,
    };
    let corners = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
    // The fallback swatch follows the same continuous grain angle and fibre axis the 3D frame
    // reads, so dragging the angle turns the picture before the 3D preview arrives (U200).
    let mut radians = editing.direction.grain().radians_f64();
    if editing.fibre == FibreAxis::Height {
        radians -= std::f64::consts::FRAC_PI_2;
    }
    let (sin, cos) = radians.sin_cos();
    let millimetres_per_point = f64::from(SWATCH_MM) / f64::from(rect.width().max(1.0));
    let tile_width = editing.tile_width_mm.max(1.0);
    let tile_height = editing.tile_height_mm.max(1.0);
    let mut mesh = egui::Mesh::with_texture(picture.id());
    for corner in corners {
        let x = f64::from(corner.x - rect.left()) * millimetres_per_point - editing.offset_x_mm;
        let y = f64::from(corner.y - rect.top()) * millimetres_per_point - editing.offset_y_mm;
        let turned_x = x * cos + y * sin;
        let turned_y = -x * sin + y * cos;
        mesh.vertices.push(egui::epaint::Vertex {
            pos: corner,
            uv: pos2((turned_x / tile_width) as f32, (turned_y / tile_height) as f32),
            color: theme::picture(ui),
        });
    }
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(egui::Shape::mesh(mesh));
    painter.rect_stroke(rect, 0, outline, StrokeKind::Inside);
}

/// The name a person reads for one roughness pattern.
fn noise_pattern_name(pattern: RoughnessPattern, lang: Lang) -> &'static str {
    match pattern {
        RoughnessPattern::Fine => Message::MaterialNoiseFine.text(lang),
        RoughnessPattern::Brushed => Message::MaterialNoiseBrushed.text(lang),
        RoughnessPattern::Grain => Message::MaterialNoiseGrain.text(lang),
        RoughnessPattern::Pores => Message::MaterialNoisePores.text(lang),
        RoughnessPattern::Cloud => Message::MaterialNoiseCloud.text(lang),
    }
}

/// A linear-RGB albedo as the eight-bit ink the chrome draws.
fn ink(colour: [f32; 3]) -> Color32 {
    let channel = |value: f32| {
        let clamped = value.clamp(0.0, 1.0);
        let encoded = if clamped <= 0.003_130_8 { clamped * 12.92 } else { 1.055 * clamped.powf(1.0 / 2.4) - 0.055 };
        (encoded * 255.0).round().clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(channel(colour[0]), channel(colour[1]), channel(colour[2]))
}

/// Convert a millimetres field into a length, rounded to the micrometre the file stores.
fn length_of_millimetres(value: f64) -> Option<Length> {
    if !value.is_finite() || value.abs() > 1_000_000.0 {
        return None;
    }
    Some(Length::from_micrometres((value * 1_000.0).round() as i64))
}

/// The record as the fields hold it, before the crate validates it.
#[derive(Clone, Debug)]
struct Editing {
    id: MaterialId,
    fresh: bool,
    editable: bool,
    kind: MaterialKind,
    name: String,
    group: String,
    base: bool,
    colour: [f32; 3],
    roughness: f32,
    roughness_noise: bool,
    roughness_pattern: RoughnessPattern,
    roughness_strength: f32,
    roughness_scale_mm: f64,
    metallic: f32,
    ior: f32,
    transmission: f32,
    absorption: [f32; 3],
    specular: f32,
    emission: [f32; 3],
    emission_strength: f32,
    /// A Light's own controls (Y18): round-tripped here and edited by the Light inspector (U201).
    light_mask: String,
    light_spread: f32,
    light_near_start_mm: f64,
    light_near_end_mm: f64,
    light_two_sided: bool,
    /// A Light in temperature mode keeps its kelvin and shows the converted colour.
    light_temperature: bool,
    light_kelvin: f32,
    /// The record's procedural emboss, round-tripped here and edited by the Emboss card (U201, Y19).
    emboss: Option<materials::Emboss>,
    sheen: f32,
    sheen_roughness: f32,
    sheen_tint: [f32; 3],
    bump: f32,
    subsurface: f32,
    subsurface_radius_mm: f64,
    anisotropy: f32,
    dispersion: f32,
    decor: bool,
    picture: String,
    tile_width_mm: f64,
    tile_height_mm: f64,
    offset_x_mm: f64,
    offset_y_mm: f64,
    /// The one continuous grain direction, in degrees 0..<360 (U200).
    direction: DecorDirection,
    projection: DecorProjection,
    fibre: FibreAxis,
    normal_picture: String,
    normal_strength: f32,
    normal_tile_width_mm: f64,
    normal_tile_height_mm: f64,
    normal_offset_x_mm: f64,
    normal_offset_y_mm: f64,
    normal_direction: DecorDirection,
    normal_projection: DecorProjection,
    coat: bool,
    weight: f32,
    gloss: f32,
    coat_ior: f32,
    coat_tint: [f32; 3],
    coat_anisotropy: f32,
}

impl Editing {
    #[cfg(test)]
    fn new(id: MaterialId, lang: Lang) -> Self {
        Self::new_of_kind(id, lang, MaterialKind::Surface)
    }

    fn new_of_kind(id: MaterialId, lang: Lang, kind: MaterialKind) -> Self {
        let light = kind == MaterialKind::Light;
        Self {
            id,
            fresh: true,
            editable: true,
            kind,
            name: Message::MaterialDefaultName.with(lang, [id.get()]),
            group: String::new(),
            base: true,
            colour: if light { [0.0; 3] } else { [0.6, 0.6, 0.6] },
            roughness: 1.0,
            roughness_noise: false,
            roughness_pattern: RoughnessPattern::Fine,
            roughness_strength: 0.15,
            roughness_scale_mm: 10.0,
            metallic: 0.0,
            ior: 1.5,
            transmission: 0.0,
            absorption: [0.0; 3],
            specular: 0.0,
            emission: if light { [1.0, 0.9, 0.75] } else { [0.0; 3] },
            emission_strength: if light { materials::DEFAULT_INTENSITY } else { 0.0 },
            light_mask: String::new(),
            light_spread: 0.0,
            light_near_start_mm: 0.0,
            light_near_end_mm: 0.0,
            light_two_sided: false,
            light_temperature: false,
            light_kelvin: 6500.0,
            emboss: None,
            sheen: 0.0,
            sheen_roughness: 0.5,
            sheen_tint: [1.0; 3],
            bump: 0.0,
            subsurface: 0.0,
            subsurface_radius_mm: 1.0,
            anisotropy: 0.0,
            dispersion: 0.0,
            decor: false,
            picture: String::new(),
            tile_width_mm: f64::from(DEFAULT_COVERS_MM),
            tile_height_mm: f64::from(DEFAULT_COVERS_MM),
            offset_x_mm: 0.0,
            offset_y_mm: 0.0,
            direction: DecorDirection::AlongLength,
            projection: DecorProjection::Planar,
            fibre: FibreAxis::Width,
            normal_picture: String::new(),
            normal_strength: 1.0,
            normal_tile_width_mm: 600.0,
            normal_tile_height_mm: 600.0,
            normal_offset_x_mm: 0.0,
            normal_offset_y_mm: 0.0,
            normal_direction: DecorDirection::AlongLength,
            normal_projection: DecorProjection::Planar,
            coat: false,
            weight: 1.0,
            gloss: 70.0,
            coat_ior: Coat::IOR,
            coat_tint: [1.0; 3],
            coat_anisotropy: 0.0,
        }
    }

    fn of(record: &Material, editable: bool) -> Self {
        let base = record.base();
        let decor = base.and_then(Base::decor);
        let normal = base.and_then(Base::normal_map);
        let noise = base.and_then(Base::roughness_noise);
        let coat = record.coat();
        let light = record.light_block();
        let mm = |length: Length| length.millimetres_f64();
        Self {
            id: record.id(),
            fresh: false,
            editable,
            kind: record.kind(),
            name: record.name().to_owned(),
            group: record.group().unwrap_or_default().to_owned(),
            base: base.is_some(),
            colour: base.map_or([0.6, 0.6, 0.6], Base::colour),
            roughness: base.map_or(1.0, Base::roughness),
            roughness_noise: noise.is_some(),
            roughness_pattern: noise.map_or(RoughnessPattern::Fine, |noise| noise.pattern()),
            roughness_strength: noise.map_or(0.15, |noise| noise.strength()),
            roughness_scale_mm: noise.map_or(10.0, |noise| noise.scale().millimetres_f64()),
            metallic: base.map_or(0.0, Base::metallic),
            ior: base.map_or(1.5, Base::ior),
            transmission: base.map_or(0.0, Base::transmission),
            absorption: base.map_or([0.0; 3], Base::absorption),
            specular: base.map_or(0.0, Base::specular),
            emission: light.map_or_else(|| base.map_or([0.0; 3], Base::emission), materials::Light::linear_colour),
            emission_strength: light
                .map_or_else(|| base.map_or(0.0, Base::emission_strength), materials::Light::intensity),
            light_mask: light.and_then(materials::Light::mask).unwrap_or_default().to_owned(),
            light_spread: light.map_or(0.0, materials::Light::spread),
            light_near_start_mm: light.map_or(0.0, |light| mm(light.near_fade()[0])),
            light_near_end_mm: light.map_or(0.0, |light| mm(light.near_fade()[1])),
            light_two_sided: light.is_some_and(materials::Light::two_sided),
            light_temperature: light.is_some_and(|light| light.colour_mode().is_temperature()),
            light_kelvin: light.and_then(|light| light.colour_mode().kelvin()).unwrap_or(6500.0),
            emboss: record.emboss().cloned(),
            sheen: base.map_or(0.0, Base::sheen),
            sheen_roughness: base.map_or(0.5, Base::sheen_roughness),
            sheen_tint: base.map_or([1.0; 3], Base::sheen_tint),
            bump: base.map_or(0.0, Base::bump),
            subsurface: base.map_or(0.0, Base::subsurface),
            subsurface_radius_mm: base
                .map_or(materials::DEFAULT_SUBSURFACE_RADIUS, Base::subsurface_radius)
                .millimetres_f64(),
            anisotropy: base.map_or(0.0, Base::anisotropy),
            dispersion: base.map_or(0.0, Base::dispersion),
            decor: decor.is_some(),
            picture: decor.map_or_else(String::new, |decor| decor.picture().to_owned()),
            tile_width_mm: decor.map_or(f64::from(DEFAULT_COVERS_MM), |decor| mm(decor.width())),
            tile_height_mm: decor.map_or(f64::from(DEFAULT_COVERS_MM), |decor| mm(decor.height())),
            offset_x_mm: decor.map_or(0.0, |decor| mm(decor.offset()[0])),
            offset_y_mm: decor.map_or(0.0, |decor| mm(decor.offset()[1])),
            direction: decor.map_or(DecorDirection::AlongLength, Decor::direction),
            projection: decor.map_or(DecorProjection::Planar, Decor::projection),
            fibre: decor.map_or(FibreAxis::Width, Decor::fibre),
            normal_picture: normal.map_or_else(String::new, |normal| normal.picture().to_owned()),
            normal_strength: normal.map_or(1.0, |normal| normal.strength()),
            normal_tile_width_mm: normal
                .map_or_else(|| decor.map_or(600.0, |decor| mm(decor.width())), |normal| mm(normal.width())),
            normal_tile_height_mm: normal
                .map_or_else(|| decor.map_or(600.0, |decor| mm(decor.height())), |normal| mm(normal.height())),
            normal_offset_x_mm: normal
                .map_or_else(|| decor.map_or(0.0, |decor| mm(decor.offset()[0])), |normal| mm(normal.offset()[0])),
            normal_offset_y_mm: normal
                .map_or_else(|| decor.map_or(0.0, |decor| mm(decor.offset()[1])), |normal| mm(normal.offset()[1])),
            normal_direction: normal
                .map_or_else(|| decor.map_or(DecorDirection::AlongLength, Decor::direction), NormalMap::direction),
            normal_projection: normal
                .map_or_else(|| decor.map_or(DecorProjection::Planar, Decor::projection), NormalMap::projection),
            coat: coat.is_some(),
            weight: coat.map_or(1.0, Coat::weight),
            gloss: coat.map_or(70.0, Coat::gloss),
            coat_ior: coat.map_or(Coat::IOR, Coat::ior),
            coat_tint: coat.map_or([1.0; 3], Coat::tint),
            coat_anisotropy: coat.map_or(0.0, Coat::anisotropy),
        }
    }

    fn record(&self) -> Result<Material, MaterialError> {
        let base = if self.base {
            let decor = match (self.decor, self.picture.trim()) {
                (true, picture) if !picture.is_empty() => {
                    let width = length_of_millimetres(self.tile_width_mm)
                        .ok_or(MaterialError::Covers { covers: Length::ZERO })?;
                    let height = length_of_millimetres(self.tile_height_mm)
                        .ok_or(MaterialError::Covers { covers: Length::ZERO })?;
                    let offset = [
                        length_of_millimetres(self.offset_x_mm)
                            .ok_or(MaterialError::Covers { covers: Length::ZERO })?,
                        length_of_millimetres(self.offset_y_mm)
                            .ok_or(MaterialError::Covers { covers: Length::ZERO })?,
                    ];
                    let decor = Decor::directed(picture, width, height, offset, self.direction, self.projection)?
                        .with_fibre(self.fibre);
                    Some(decor)
                }
                _ => None,
            };
            let mut built = Base::new(
                self.colour,
                decor,
                self.roughness,
                self.metallic,
                self.ior,
                self.transmission,
                self.absorption,
            )?
            .with_specular(self.specular)?
            .with_emission(self.emission, self.emission_strength)?
            .with_sheen(self.sheen, self.sheen_roughness, self.sheen_tint)?
            .with_bump(self.bump)?
            .with_subsurface(self.subsurface)?
            .with_anisotropy(self.anisotropy)?
            .with_dispersion(self.dispersion)?;
            let radius = length_of_millimetres(self.subsurface_radius_mm).ok_or(MaterialError::LengthField {
                field: "base subsurface radius",
                value: (self.subsurface_radius_mm * 1_000.0).round().clamp(0.0, f64::from(i32::MAX)) as i64,
                min: 0,
                max: MAX_SUBSURFACE_RADIUS.micrometres(),
            })?;
            built = built.with_subsurface_radius(radius)?;
            if self.roughness_noise {
                let scale = length_of_millimetres(self.roughness_scale_mm)
                    .ok_or(MaterialError::Covers { covers: Length::ZERO })?;
                built = built.with_roughness_noise(self.roughness_pattern, self.roughness_strength, scale)?;
            }
            if !self.normal_picture.trim().is_empty() {
                let width = length_of_millimetres(self.normal_tile_width_mm)
                    .ok_or(MaterialError::Covers { covers: Length::ZERO })?;
                let height = length_of_millimetres(self.normal_tile_height_mm)
                    .ok_or(MaterialError::Covers { covers: Length::ZERO })?;
                let offset = [
                    length_of_millimetres(self.normal_offset_x_mm)
                        .ok_or(MaterialError::Covers { covers: Length::ZERO })?,
                    length_of_millimetres(self.normal_offset_y_mm)
                        .ok_or(MaterialError::Covers { covers: Length::ZERO })?,
                ];
                let normal = NormalMap::mapped(
                    self.normal_picture.clone(),
                    self.normal_strength,
                    width,
                    height,
                    offset,
                    self.normal_direction,
                    self.normal_projection,
                )?;
                built = built.with_normal(normal);
            }
            Some(built)
        } else {
            None
        };
        let coat = if self.coat {
            Some(
                Coat::new(self.weight, self.gloss, self.coat_ior)?
                    .with_tint(self.coat_tint)?
                    .with_anisotropy(self.coat_anisotropy)?,
            )
        } else {
            None
        };
        if self.kind == MaterialKind::Light {
            let mut light = if self.light_temperature {
                materials::Light::temperature(self.light_kelvin, self.emission_strength)?
            } else {
                materials::Light::colour(self.emission, self.emission_strength)?
            };
            let mask = self.light_mask.trim();
            if !mask.is_empty() {
                light = light.with_mask(Some(mask))?;
            }
            let start = length_of_millimetres(self.light_near_start_mm)
                .ok_or(MaterialError::NearFade { start: Length::ZERO, end: Length::ZERO })?;
            let end = length_of_millimetres(self.light_near_end_mm)
                .ok_or(MaterialError::NearFade { start: Length::ZERO, end: Length::ZERO })?;
            light =
                light.with_spread(self.light_spread)?.with_near_fade(start, end)?.with_two_sided(self.light_two_sided);
            let material = Material::light(self.id, self.name.clone(), light)?;
            return material.with_group(self.group.clone());
        }
        let material = Material::new(self.id, self.name.clone(), base, coat)?
            .with_kind(self.kind)?
            .with_emboss(self.emboss.clone())?;
        material.with_group(self.group.clone())
    }
}

/// The decor section's tile, offset, projection, turn and fibre fields.
fn decor_fields(ui: &mut Ui, flags: &mut Flags, lang: Lang, editing: &mut Editing) {
    let enabled = editing.decor;
    ui.add_enabled_ui(enabled, |ui| {
        egui::Grid::new("material.decor").num_columns(2).spacing([theme::STEP * 2.0, theme::STEP]).show(ui, |ui| {
            length_row(ui, flags, lang, Message::MaterialCovers, &mut editing.tile_width_mm, 1.0..=10_000.0);
            length_row(ui, flags, lang, Message::MaterialTileHeight, &mut editing.tile_height_mm, 1.0..=10_000.0);
            length_row(ui, flags, lang, Message::MaterialOffsetX, &mut editing.offset_x_mm, -10_000.0..=10_000.0);
            length_row(ui, flags, lang, Message::MaterialOffsetY, &mut editing.offset_y_mm, -10_000.0..=10_000.0);
            row_label(ui, lang, Message::MaterialProjection);
            let width = FIELD_WIDTH * 2.0 + 2.0;
            let labels = [
                Message::MaterialProjectionPlanar.text(lang).to_owned(),
                Message::MaterialProjectionBox.text(lang).to_owned(),
            ];
            let selected = usize::from(editing.projection == DecorProjection::Box);
            if let Some(index) = segmented(ui, width, &labels, selected, enabled) {
                editing.projection = if index == 0 { DecorProjection::Planar } else { DecorProjection::Box };
                flags.switched(ui);
            }
            ui.end_row();
            row_label_hint(ui, lang, Message::MaterialGrainAngle, Message::MaterialGrainAngleHint);
            ui.horizontal(|ui| {
                let mut degrees = editing.direction.grain().millidegrees() as f64 / 1_000.0;
                let field =
                    Scrub::new(&mut degrees).decimals(1).speed(1.0).range(0.0..=359.9).width(FIELD_WIDTH).unit("°");
                if ui.add(field).changed() {
                    let millidegrees = (degrees * 1_000.0).round() as i64;
                    if let Ok(direction) = DecorDirection::angle(units::Degrees::from_millidegrees(millidegrees)) {
                        editing.direction = direction;
                        flags.typed(ui);
                    }
                }
            });
            ui.end_row();
            row_label_hint(ui, lang, Message::MaterialFibre, Message::MaterialFibreHint);
            let labels =
                [Message::MaterialFibreWidth.text(lang).to_owned(), Message::MaterialFibreHeight.text(lang).to_owned()];
            let selected = usize::from(editing.fibre == FibreAxis::Height);
            if let Some(index) = segmented(ui, width, &labels, selected, enabled) {
                editing.fibre = if index == 0 { FibreAxis::Width } else { FibreAxis::Height };
                flags.switched(ui);
            }
            ui.end_row();
        });
    });
}

/// The normal map's own placement fields (U205), laid out like the decor's but always visible so
/// a map can be positioned before or after a picture is chosen.
fn normal_fields(ui: &mut Ui, flags: &mut Flags, lang: Lang, editing: &mut Editing) {
    let enabled = editing.editable;
    ui.add_enabled_ui(enabled, |ui| {
        egui::Grid::new("material.normal_fields").num_columns(2).spacing([theme::STEP * 2.0, theme::STEP]).show(
            ui,
            |ui| {
                field_row(
                    ui,
                    flags,
                    lang,
                    Message::MaterialNormalStrength,
                    &mut editing.normal_strength,
                    0.0..=MAX_NORMAL_STRENGTH,
                    "",
                );
                length_row(
                    ui,
                    flags,
                    lang,
                    Message::MaterialNormalWidth,
                    &mut editing.normal_tile_width_mm,
                    1.0..=10_000.0,
                );
                length_row(
                    ui,
                    flags,
                    lang,
                    Message::MaterialNormalHeight,
                    &mut editing.normal_tile_height_mm,
                    1.0..=10_000.0,
                );
                length_row(
                    ui,
                    flags,
                    lang,
                    Message::MaterialOffsetX,
                    &mut editing.normal_offset_x_mm,
                    -10_000.0..=10_000.0,
                );
                length_row(
                    ui,
                    flags,
                    lang,
                    Message::MaterialOffsetY,
                    &mut editing.normal_offset_y_mm,
                    -10_000.0..=10_000.0,
                );
                row_label(ui, lang, Message::MaterialProjection);
                let width = FIELD_WIDTH * 2.0 + 2.0;
                let labels = [
                    Message::MaterialProjectionPlanar.text(lang).to_owned(),
                    Message::MaterialProjectionBox.text(lang).to_owned(),
                ];
                let selected = usize::from(editing.normal_projection == DecorProjection::Box);
                if let Some(index) = segmented(ui, width, &labels, selected, enabled) {
                    editing.normal_projection = if index == 0 { DecorProjection::Planar } else { DecorProjection::Box };
                    flags.switched(ui);
                }
                ui.end_row();
                row_label_hint(ui, lang, Message::MaterialGrainAngle, Message::MaterialGrainAngleHint);
                ui.horizontal(|ui| {
                    let mut degrees = editing.normal_direction.grain().millidegrees() as f64 / 1_000.0;
                    let field =
                        Scrub::new(&mut degrees).decimals(1).speed(1.0).range(0.0..=359.9).width(FIELD_WIDTH).unit("°");
                    if ui.add(field).changed() {
                        let millidegrees = (degrees * 1_000.0).round() as i64;
                        if let Ok(direction) = DecorDirection::angle(units::Degrees::from_millidegrees(millidegrees)) {
                            editing.normal_direction = direction;
                            flags.typed(ui);
                        }
                    }
                });
                ui.end_row();
            },
        );
    });
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use materials::{Library, Turns};

    use super::*;

    fn id(value: u32) -> MaterialId {
        MaterialId::new(value).expect("a non-zero id")
    }

    fn editing() -> Editing {
        Editing::new(id(1), Lang::En)
    }

    /// The record an act files, so a test reads the fields rather than the enum.
    fn record_of(act: Act) -> Material {
        match act {
            Act::Set(material) => *material,
            other => panic!("not a record: {other:?}"),
        }
    }

    #[test]
    fn a_fresh_record_is_a_board_the_crate_accepts() {
        let record = editing().record().expect("a matte board is a record");
        assert_eq!(record.id(), id(1));
        assert_eq!(record.name(), "Material 1", "a made record is named after its number");
        let base = record.base().expect("a base");
        assert_eq!((base.roughness(), base.ior()), (1.0, 1.5));
        assert!(base.decor().is_none() && record.coat().is_none(), "no picture and no coat until asked for");
    }

    #[test]
    fn a_record_with_neither_a_base_nor_a_coat_is_refused_and_says_why() {
        let mut fields = editing();
        fields.base = false;
        let error = fields.record().expect_err("no surface at all");
        assert_eq!(error, MaterialError::NoSurface, "the crate's own sentence names the missing pair");
        fields.coat = true;
        assert!(fields.record().is_ok(), "a coat alone is a lacquer");
    }

    #[test]
    fn a_hostile_channel_is_refused_by_the_record_and_names_the_field() {
        let mut fields = editing();
        fields.ior = 0.5;
        let error = fields.record().expect_err("an index below one is not glass");
        assert!(matches!(error, MaterialError::Field { field: "base ior", .. }), "{error:?}");
        assert!(error.to_string().contains("base ior"), "the sentence names the channel: {error}");
        fields.ior = MAX_IOR;
        fields.roughness = -0.2;
        assert!(matches!(fields.record(), Err(MaterialError::Field { field: "base roughness", .. })));
        fields.roughness = 1.0;
        fields.decor = true;
        fields.picture = "textures/oak.png".to_owned();
        fields.tile_width_mm = 0.0;
        assert!(matches!(fields.record(), Err(MaterialError::Covers { .. })), "a decor covering nothing");
    }

    #[test]
    fn a_picture_the_person_chose_switches_the_decor_on_and_is_saved_by_the_button() {
        let mut window = MaterialWindow::new();
        window.open();
        window.editing = Some(editing());
        window.picture("textures/oak.png");
        let record = window.draft().expect("a draft with a decor");
        let decor = record.base().and_then(Base::decor).expect("a decor");
        assert_eq!(decor.picture(), "textures/oak.png");
        assert_eq!(decor.covers(), Length::from_millimetres(600).expect("a length"));
        assert!(window.is_dirty(), "a chosen picture is a draft until Save");

        let library = Catalog::from(Library::default());
        let act = click_window_text(&egui::Context::default(), &mut window, &library, "Save");
        let record = record_of(act.expect("Save returns the record"));
        assert_eq!(record.base().and_then(Base::decor).map(Decor::picture), Some("textures/oak.png"));
        window.filed(record.id());
        assert!(!window.is_dirty(), "a filed record is no longer dirty");
    }

    #[test]
    fn a_typed_edit_stays_a_draft_until_the_save_button() {
        let mut window = MaterialWindow::new();
        window.open();
        window.editing = Some(editing());
        window.dirty = true;
        let library = Catalog::from(Library::default());
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1200.0, 900.0));
        for _ in 0..2 {
            let output = context.run_pass(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
                assert!(
                    show(ctx, &mut window, &library, &Use::default(), None, None).is_none(),
                    "drawing the draft writes nothing on its own"
                );
            });
            output.drop_without_applying_deltas();
        }
        assert!(window.is_dirty(), "the edit is still a draft with no timer to write it");
    }

    #[test]
    fn a_reset_returns_the_fields_to_the_saved_record() {
        let mut window = MaterialWindow::new();
        let saved = material_with_group();
        window.open();
        window.editing = Some(Editing::of(&saved, true));
        if let Some(editing) = window.editing.as_mut() {
            editing.roughness = 0.25;
            editing.group = "Metal".to_owned();
        }
        window.dirty = true;
        let library = Catalog::from(Library::new([saved.clone()]).expect("one record"));
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        // Clicking Reset settles the fields without an act: the saved record is still the library's.
        let act = click_window_text(&context, &mut window, &library, "Reset");
        assert!(act.is_none(), "Reset of a workspace record discards the draft and writes nothing");
        assert!(!window.is_dirty());
        let draft = window.draft().expect("the saved record is back in the fields");
        assert!((draft.base().expect("a base").roughness() - 0.8).abs() < 1e-6);
        assert_eq!(draft.group(), Some("Wood"));
    }

    fn material_with_group() -> Material {
        let base = Base::new([0.6, 0.45, 0.25], None, 0.8, 0.0, 1.5, 0.0, [0.0; 3]).expect("a board");
        Material::of_base(id(1), "Oak", base).expect("a record").with_group("Wood").expect("a group")
    }

    /// The centre of a drawn text in the last frame, so a headless test presses a button by its label.
    fn click_window_text(
        context: &egui::Context,
        window: &mut MaterialWindow,
        library: &Catalog,
        needle: &str,
    ) -> Option<Act> {
        crate::set_language(context, Lang::En);
        context.all_styles_mut(|style| style.animation_time = 0.0);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1200.0, 900.0));
        let mut point = None;
        for _ in 0..2 {
            let output = context.run_pass(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
                let _ = show(ctx, window, library, &Use::default(), None, None);
            });
            point = drawn_text_pos(&output.shapes, needle);
            output.drop_without_applying_deltas();
        }
        let point = point.unwrap_or_else(|| panic!("the text `{needle}` was not drawn"));
        let press = context.run_pass(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::default(),
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                let _ = show(ctx, window, library, &Use::default(), None, None);
            },
        );
        press.drop_without_applying_deltas();
        let mut act = None;
        let release = context.run_pass(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::default(),
                }],
                ..Default::default()
            },
            |ctx| {
                act = show(ctx, window, library, &Use::default(), None, None);
            },
        );
        release.drop_without_applying_deltas();
        act
    }

    fn drawn_text_pos(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<egui::Pos2> {
        for clipped in shapes {
            if let Some(point) = shape_text_pos(&clipped.shape, needle) {
                return Some(point);
            }
        }
        None
    }

    fn shape_text_pos(shape: &egui::Shape, needle: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == needle => {
                let rect = text.galley.rect;
                Some(text.pos + rect.center().to_vec2())
            }
            egui::Shape::Vec(inner) => inner.iter().find_map(|shape| shape_text_pos(shape, needle)),
            _ => None,
        }
    }

    #[test]
    fn a_record_reads_back_as_the_fields_it_was_made_of() {
        let decor = Decor::new("textures/oak.png", Length::from_millimetres(900).expect("a length"), Turns::ACROSS)
            .expect("a decor")
            .with_fibre(FibreAxis::Height)
            .with_direction(DecorDirection::AlongWidth);
        let base = Base::new([0.62, 0.42, 0.22], Some(decor), 0.7, 0.0, 1.9, 0.3, [0.5, 1.5, 2.5]).expect("a board");
        let coat = Coat::new(0.75, 70.0, 1.62).expect("a coat");
        let record = Material::new(id(7), "Oak", Some(base), Some(coat)).expect("a record");
        let fields = Editing::of(&record, true);
        assert_eq!(fields.tile_width_mm, 900.0);
        assert_eq!(fields.direction, DecorDirection::AlongWidth);
        assert_eq!(fields.fibre, FibreAxis::Height);
        let rebuilt = fields.record().expect("the fields describe the record they came from");
        assert_eq!(rebuilt, record, "a record the window opened and wrote back is the same record");
    }

    #[test]
    fn the_finish_channels_round_trip_and_draw_in_the_surface_and_coat_cards() {
        let mut fields = editing();
        fields.subsurface = 0.4;
        fields.subsurface_radius_mm = 3.5;
        fields.anisotropy = 0.6;
        fields.transmission = 0.8;
        fields.dispersion = 0.05;
        fields.coat = true;
        fields.coat_anisotropy = 0.3;
        let record = fields.record().expect("the finish channels make a valid record");
        let base = record.base().expect("a base");
        assert_eq!(base.subsurface(), 0.4);
        assert_eq!(base.subsurface_radius().micrometres(), 3_500);
        assert_eq!(base.anisotropy(), 0.6);
        assert_eq!(base.dispersion(), 0.05);
        assert_eq!(record.coat().map(Coat::anisotropy), Some(0.3));
        let rebuilt = Editing::of(&record, true);
        assert_eq!(rebuilt.subsurface, 0.4);
        assert!((rebuilt.subsurface_radius_mm - 3.5).abs() < 1.0e-9);
        assert_eq!(rebuilt.anisotropy, 0.6);
        assert_eq!(rebuilt.dispersion, 0.05);
        assert_eq!(rebuilt.coat_anisotropy, 0.3);
        assert_eq!(rebuilt.record().expect("the rebuilt fields save the same record"), record);

        let mut fields = rebuilt;
        fields.transmission = 0.0;
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(700.0, 700.0));
        let mut texts = Vec::new();
        for _ in 0..2 {
            let output = context.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let mut flags = Flags::default();
                    surface_base_card(ui, &mut flags, Lang::En, &mut fields);
                    surface_coat_card(ui, &mut flags, Lang::En, &mut fields);
                });
            });
            texts = drawn_texts(&output.shapes);
            output.drop_without_applying_deltas();
        }
        for label in [
            Message::MaterialSubsurface.text(Lang::En),
            Message::MaterialSubsurfaceRadius.text(Lang::En),
            Message::MaterialAnisotropy.text(Lang::En),
            Message::MaterialDispersion.text(Lang::En),
            Message::MaterialCoatAnisotropy.text(Lang::En),
        ] {
            assert!(texts.iter().any(|text| text == label), "`{label}` is drawn: {texts:?}");
        }
    }

    #[test]
    fn a_fractional_tile_size_and_coat_ior_survive_the_fields() {
        // A board is measured in fractions of a millimetre: the tile fields must not truncate at a
        // whole millimetre, and the coat's index must keep its fractional part.
        let mut fields = editing();
        fields.decor = true;
        fields.picture = "textures/oak.png".to_owned();
        fields.tile_width_mm = 599.5;
        fields.tile_height_mm = 2799.25;
        fields.offset_x_mm = -12.25;
        fields.offset_y_mm = 7.5;
        fields.direction = DecorDirection::angle(units::Degrees::from_millidegrees(37_500)).expect("37.5 degrees");
        fields.projection = DecorProjection::Box;
        fields.fibre = FibreAxis::Height;
        fields.coat = true;
        fields.weight = 0.75;
        fields.gloss = 82.5;
        fields.coat_ior = 1.62;
        fields.coat_tint = [0.9, 0.8, 0.7];
        fields.normal_picture = "textures/normal.png".to_owned();
        fields.normal_strength = 0.85;
        fields.bump = 0.4;
        fields.sheen = 0.3;
        fields.sheen_tint = [0.9, 0.85, 0.8];
        let record = fields.record().expect("the fields describe a valid record");
        let base = record.base().expect("a base");
        let decor = base.decor().expect("a decor");
        assert_eq!(decor.width().micrometres(), 599_500);
        assert_eq!(decor.height().micrometres(), 2_799_250);
        assert_eq!(decor.offset()[0].micrometres(), -12_250);
        assert_eq!(decor.offset()[1].micrometres(), 7_500);
        assert_eq!(decor.projection(), DecorProjection::Box);
        assert_eq!(decor.direction(), DecorDirection::Angle(units::Degrees::from_millidegrees(37_500)));
        assert_eq!(decor.fibre(), FibreAxis::Height);
        let coat = record.coat().expect("a coat");
        assert!((coat.ior() - 1.62).abs() < 1.0e-6, "the coat keeps its fraction: {}", coat.ior());
        assert_eq!(coat.tint(), [0.9, 0.8, 0.7]);
        let normal = base.normal_map().expect("a normal map");
        assert_eq!(normal.picture(), "textures/normal.png");
        assert!((normal.strength() - 0.85).abs() < 1.0e-6);
        let rebuilt = Editing::of(&record, true);
        assert_eq!(rebuilt.direction, DecorDirection::Angle(units::Degrees::from_millidegrees(37_500)));
        assert!((rebuilt.tile_width_mm - 599.5).abs() < 1.0e-9);
        assert!((rebuilt.tile_height_mm - 2799.25).abs() < 1.0e-9);
        assert!((rebuilt.coat_ior - 1.62).abs() < 1.0e-6);
    }

    /// The text shapes a frame drew, nested vectors included.
    fn drawn_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        let mut out = Vec::new();
        for clipped in shapes {
            collect_texts(&clipped.shape, &mut out);
        }
        out
    }

    fn collect_texts(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
            egui::Shape::Vec(inner) => {
                for shape in inner {
                    collect_texts(shape, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn a_coat_draws_its_unit_beside_the_field_inside_the_grid() {
        // X139: the gloss field carries `%`, and the field asks the layout for the air before its
        // unit (`crate::scrub`). A grid refuses air, so the window panicked on the frame an editor
        // opened on a record with a coat. The unit belongs to the same cell as its field.
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let coat = Coat::new(0.75, 70.0, Coat::IOR).expect("a coat");
        let record = Material::new(id(1), "Lacquer", None, Some(coat)).expect("a record");
        let mut editing = Editing::of(&record, true);
        let mut flags = Flags::default();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(700.0, 700.0));
        let mut texts = Vec::new();
        for _ in 0..2 {
            let output = context.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    surface_coat_card(ui, &mut flags, Lang::En, &mut editing);
                });
            });
            texts = drawn_texts(&output.shapes);
            output.drop_without_applying_deltas();
        }
        assert!(texts.iter().any(|text| text == "70"), "the gloss number is drawn: {texts:?}");
        assert!(texts.iter().any(|text| text == "%"), "and its unit stands beside it: {texts:?}");
    }

    #[test]
    fn a_decor_draws_its_fibre_axis_choices() {
        // U185: the decor section names the fibre axis so a portrait scan can be marked as grain
        // along the picture's height.
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let decor = Decor::new("textures/oak.png", Length::from_millimetres(600).expect("a length"), Turns::ALONG)
            .expect("a decor")
            .with_fibre(FibreAxis::Height);
        let base = Base::new([0.6, 0.45, 0.25], Some(decor), 1.0, 0.0, 1.5, 0.0, [0.0; 3]).expect("a board");
        let record = Material::of_base(id(2), "Oak", base).expect("a record");
        let mut editing = Editing::of(&record, true);
        let mut flags = Flags::default();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(900.0, 900.0));
        let mut texts = Vec::new();
        for _ in 0..2 {
            let output = context.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    decor_fields(ui, &mut flags, Lang::En, &mut editing);
                });
            });
            texts = drawn_texts(&output.shapes);
            output.drop_without_applying_deltas();
        }
        assert_eq!(editing.fibre, FibreAxis::Height, "the field opens on the record's fibre axis");
        assert!(texts.iter().any(|text| text == "Fibre axis"), "the row is drawn: {texts:?}");
        assert!(texts.iter().any(|text| text == "Width"), "{texts:?}");
        assert!(texts.iter().any(|text| text == "Height"), "{texts:?}");
    }

    #[test]
    fn a_standard_record_is_read_only_without_a_workspace_and_its_group_is_drawn() {
        let catalog = Catalog::standard().expect("the built-in standard library");
        let gold = catalog.records().find(|record| record.name() == "Gold").expect("the standard set holds gold");
        let fields = Editing::of(gold, false);
        assert!(!fields.editable, "a standard record alone is read-only");
        assert_eq!(fields.group, "Metal", "the standard record carries its folder");
        assert!(fields.roughness_noise, "it carries the procedural roughness the set names");
        assert!(!catalog.is_editable(gold.id()), "the catalog says which library it belongs to");
        assert_eq!(
            catalog.sources().filter(|source| matches!(source.kind(), LibraryKind::Standard)).count(),
            1,
            "the standard library is one of the window's sources"
        );
    }

    #[test]
    fn preview_view_orbits_zooms_and_resets() {
        let mut view = PreviewView::default();
        assert!(view.is_default());
        view.orbit(egui::vec2(60.0, 30.0));
        assert!(!view.is_default());
        assert!(view.yaw != 0.0 && view.pitch > 0.0);
        let before = view.distance;
        view.zoom(200.0);
        assert!(view.distance < before, "scrolling up brings the preview nearer");
        view.zoom(-400.0);
        assert!(view.distance > before, "scrolling down moves it away");
        view.zoom(100_000.0);
        assert_eq!(view.distance, PreviewView::MIN_DISTANCE, "zooming in stops at the close limit");
        view.pan(egui::vec2(120.0, -80.0));
        assert!(view.pan.x > 0.0 && view.pan.y < 0.0, "a right-drag pans the camera across its frame");
        view.pan(egui::vec2(100_000.0, 100_000.0));
        assert_eq!(view.pan.x, PreviewView::MAX_PAN, "panning stops at the reach limit");
        assert_eq!(PreviewView::default().distance, 1.0);
        assert!(PreviewView::default().is_default());
    }

    #[test]
    fn the_coat_tile_labels_both_layers_and_the_empty_normal_tile_has_no_sketch() {
        let mut fields = Editing::new(id(1), Lang::En);
        fields.colour = [0.2, 0.25, 0.5];
        fields.coat = true;
        fields.weight = 0.8;
        fields.gloss = 90.0;
        fields.normal_picture.clear();
        let preview = SurfacePreview::of(&fields);
        let context = egui::Context::default();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(400.0, 400.0));
        let output = context.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            let rect = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(160.0, 140.0));
            paint_coat_preview(
                ui.painter(),
                rect,
                &preview,
                Lang::En,
                crate::theme::text(ui),
                crate::theme::control(ui),
            );
            paint_normal_preview(
                ui.painter(),
                rect,
                &preview,
                None,
                Lang::En,
                crate::theme::text(ui),
                crate::theme::control(ui),
                crate::theme::picture(ui),
            );
        });
        let texts = visible_text_rects(&output.shapes);
        output.drop_without_applying_deltas();
        assert!(texts.iter().any(|(_, text)| text == "Coat"), "the coat layer is named: {texts:?}");
        assert!(texts.iter().any(|(_, text)| text == "Base"), "the base layer is named: {texts:?}");
        assert!(
            texts.iter().any(|(_, text)| text == "No normal map"),
            "an empty normal slot says so instead of drawing circles: {texts:?}"
        );
    }

    #[test]
    fn ticking_emboss_turns_it_on_in_the_draft_and_draws_the_relief_preview() {
        let context = test_context(Lang::En);
        let base = Base::matte([0.6, 0.45, 0.25]).expect("a board");
        let record = Material::of_base(id(1), "Oak", base).expect("a record");
        let library = Catalog::from(Library::new([record.clone()]).expect("one record"));
        let mut window = MaterialWindow::new();
        window.open();
        window.select(&record);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1200.0, 900.0));
        let mut shot = Shot { act: None, texts: Vec::new() };
        for _ in 0..2 {
            shot = show_frame(&context, &mut window, &library, screen, Vec::new());
        }
        let point = shot.rect("Roughness").expect("a field in the centre scroll").center();
        for _ in 0..80 {
            if shot.drew(Message::MaterialEmboss.text(Lang::En)) {
                break;
            }
            shot = show_frame(
                &context,
                &mut window,
                &library,
                screen,
                vec![egui::Event::PointerMoved(point), wheel(-60.0)],
            );
        }
        assert!(shot.drew(Message::MaterialEmboss.text(Lang::En)), "the Emboss card scrolled into view");
        assert!(window.draft().expect("a draft").emboss().is_none(), "the record starts without emboss");
        let act = click_window_text(&context, &mut window, &library, Message::MaterialEmboss.text(Lang::En));
        assert!(act.is_none(), "ticking Emboss edits the draft and writes nothing");
        let draft = window.draft().expect("the draft is valid");
        assert_eq!(
            draft.emboss().and_then(|emboss| emboss.kind().preset()),
            Some(EmbossPreset::St10),
            "the checkbox turns on the default ST10 emboss"
        );
        let after = show_frame(&context, &mut window, &library, screen, Vec::new());
        assert!(
            after.drew(Message::MaterialEmbossPreview.text(Lang::En)),
            "the relief preview appears once Emboss is on: {:?}",
            after.texts
        );
    }

    #[test]
    fn the_roughness_preview_is_a_smooth_patterned_field() {
        for pattern in [
            RoughnessPattern::Fine,
            RoughnessPattern::Brushed,
            RoughnessPattern::Grain,
            RoughnessPattern::Pores,
            RoughnessPattern::Cloud,
        ] {
            let values: Vec<f32> =
                (0..40).map(|step| preview_roughness_value(pattern, step as f32 * 0.05, step as f32 * 0.03)).collect();
            assert!(values.iter().all(|value| (0.0..=1.0).contains(value) && value.is_finite()));
        }
        assert_ne!(
            preview_roughness_value(RoughnessPattern::Brushed, 1.0, 1.0),
            preview_roughness_value(RoughnessPattern::Cloud, 1.0, 1.0),
            "the pattern changes the tile"
        );
    }

    #[test]
    fn the_tree_groups_records_by_folder_and_only_the_chevron_folds_them() {
        let context = test_context(Lang::En);
        let oak = material_with_group();
        let gold = Material::of_base(id(2), "Gold", Base::matte([1.0, 0.766, 0.336]).expect("a metal"))
            .expect("a record")
            .with_group("Metal")
            .expect("a group");
        let library = Catalog::from(Library::new([oak, gold]).expect("two records"));
        let mut window = MaterialWindow::new();
        window.open();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1200.0, 900.0));
        let mut shot = Shot { act: None, texts: Vec::new() };
        for _ in 0..2 {
            shot = show_frame(&context, &mut window, &library, screen, Vec::new());
        }
        assert!(shot.drew("Wood (1)"), "the Wood folder is drawn: {:?}", shot.texts);
        assert!(shot.drew("Metal (1)"), "the Metal folder is drawn");
        assert!(shot.drew("Oak") && shot.drew("Gold"));

        // A click on the folder label selects the folder and shows its contents in the centre; it
        // never folds the tree (ADR 0319).
        let header = shot.rect("Wood (1)").expect("the Wood folder header");
        let selected = click_at(&context, &mut window, &library, screen, header.center());
        assert!(selected.act.is_none(), "selecting a folder writes nothing");
        assert!(selected.drew("Oak"), "the selected folder keeps the tree open");
        assert!(selected.drew("Wood"), "the centre names the selected folder");
        assert!(selected.drew("1 material"), "the folder view reports its contents");

        // Only the chevron folds the folder. The selected folder's contents stay in the centre, so
        // the tree row is the one occurrence of Oak that disappears.
        let oaks = |shot: &Shot| shot.texts.iter().filter(|(_, text)| text == "Oak").count();
        assert_eq!(oaks(&selected), 2, "the tree row and the folder contents row both name Oak");
        let chevron_at = egui::pos2(header.left() - 13.0, header.center().y);
        let folded = click_at(&context, &mut window, &library, screen, chevron_at);
        assert!(folded.act.is_none(), "folding a folder writes nothing");
        assert_eq!(oaks(&folded), 1, "the folded Wood folder hides its tree row: {:?}", folded.texts);
        assert!(folded.drew("Gold"), "the other folder stays open");
        let _ = show_frame(&context, &mut window, &library, screen, Vec::new());
        let unfolded = click_at(&context, &mut window, &library, screen, chevron_at);
        assert_eq!(oaks(&unfolded), 2, "the chevron unfolds the folder again");
    }

    /// What one window frame drew: the act it returned and the text the person can see.
    struct Shot {
        act: Option<Act>,
        texts: Vec<(Rect, String)>,
    }

    impl Shot {
        /// The first visible text rectangle whose whole text equals `needle`.
        fn rect(&self, needle: &str) -> Option<Rect> {
            self.texts.iter().find(|(_, text)| text == needle).map(|(rect, _)| *rect)
        }

        /// Whether `needle` was drawn visibly this frame.
        fn drew(&self, needle: &str) -> bool {
            self.rect(needle).is_some()
        }
    }

    /// Runs one real window frame with `events` and returns what it drew.
    fn show_frame(
        context: &egui::Context,
        window: &mut MaterialWindow,
        library: &Catalog,
        screen: Rect,
        events: Vec<egui::Event>,
    ) -> Shot {
        let mut act = None;
        let output =
            context.run_pass(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ctx| {
                act = show(ctx, window, library, &Use::default(), None, None);
            });
        let texts = visible_text_rects(&output.shapes);
        output.drop_without_applying_deltas();
        Shot { act, texts }
    }

    /// Every text shape whose clip rectangle is positive and meets the text it carries.
    fn visible_text_rects(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Rect, String)> {
        fn walk(shape: &egui::Shape, clip: Rect, out: &mut Vec<(Rect, String)>) {
            match shape {
                egui::Shape::Text(text) => {
                    let rect = Rect::from_min_size(text.pos, text.galley.size());
                    let visible = clip.intersect(rect);
                    if visible.is_positive() {
                        out.push((visible, text.galley.text().to_owned()));
                    }
                }
                egui::Shape::Vec(inner) => {
                    for shape in inner {
                        walk(shape, clip, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for clipped in shapes {
            if clipped.clip_rect.is_positive() {
                walk(&clipped.shape, clipped.clip_rect, &mut out);
            }
        }
        out
    }

    fn wheel(points: f32) -> egui::Event {
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, points),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        }
    }

    /// Presses and releases the primary button at `point`, returning the release frame's shot.
    fn click_at(
        context: &egui::Context,
        window: &mut MaterialWindow,
        library: &Catalog,
        screen: Rect,
        point: egui::Pos2,
    ) -> Shot {
        let press = show_frame(
            context,
            window,
            library,
            screen,
            vec![
                egui::Event::PointerMoved(point),
                egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                },
            ],
        );
        let _ = press;
        show_frame(
            context,
            window,
            library,
            screen,
            vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::default(),
            }],
        )
    }

    fn test_context(lang: Lang) -> egui::Context {
        let context = egui::Context::default();
        crate::set_language(&context, lang);
        context.all_styles_mut(|style| style.animation_time = 0.0);
        context
    }

    #[test]
    fn every_standard_record_scrolls_into_view_and_the_last_is_selected() {
        // X163/U198: the tree is one bounded scroll over all 54 standard records, grouped into
        // folders; the maker scrolls from the top folder to the last record, sees every record on
        // the way, selects the last one and keeps the tree's position while the selection redraws.
        let context = test_context(Lang::En);
        let library = Catalog::standard().expect("the standard library");
        let names: std::collections::BTreeSet<String> =
            library.records().map(|record| record.name().to_owned()).collect();
        assert_eq!(names.len(), 54, "the standard set holds 54 records");
        let mut ordered: Vec<&materials::Material> = library.records().collect();
        ordered.sort_by(|a, b| (a.group(), a.id()).cmp(&(b.group(), b.id())));
        let last = *ordered.last().expect("a last record");
        let mut window = MaterialWindow::new();
        window.open();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1200.0, 900.0));
        for _ in 0..3 {
            let _ = show_frame(&context, &mut window, &library, screen, Vec::new());
        }
        let mut shot = show_frame(&context, &mut window, &library, screen, Vec::new());
        assert!(shot.drew("Glass (9)"), "the first standard folder is visible at the top");
        assert!(!shot.drew(last.name()), "the last record waits below the scroll: {:?}", last.name());
        let point = shot.rect("Glass (9)").expect("the first folder has text").center();
        let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        let mut collect = |shot: &Shot| {
            for (_, text) in &shot.texts {
                if names.contains(text) {
                    seen.insert(text.clone());
                }
            }
        };
        collect(&shot);
        for _ in 0..80 {
            shot = show_frame(
                &context,
                &mut window,
                &library,
                screen,
                vec![egui::Event::PointerMoved(point), wheel(-50.0)],
            );
            collect(&shot);
            if shot.drew(last.name()) {
                break;
            }
        }
        assert!(shot.drew(last.name()), "the wheel reaches the last standard record");
        assert_eq!(seen, names, "every standard record is visible while scrolling to the end");

        let last_point = shot.rect(last.name()).expect("the last row is visible").center();
        let clicked = click_at(&context, &mut window, &library, screen, last_point);
        assert!(clicked.act.is_none(), "selecting a record writes nothing");
        assert_eq!(window.editing(), Some(last.id()), "the last standard record is selected");
        for _ in 0..3 {
            shot = show_frame(&context, &mut window, &library, screen, Vec::new());
        }
        assert!(shot.drew(last.name()), "the tree keeps its position after the selection");
        assert!(!shot.drew("Glass (9)"), "the top folder stays scrolled off");
    }

    #[test]
    fn the_list_and_the_field_column_scroll_independently() {
        // X163: one bounded list scroll and one bounded field scroll. Scrolling the fields to the
        // lower channels leaves the list at the last standard record.
        let context = test_context(Lang::En);
        let library = Catalog::standard().expect("the standard library");
        let mut window = MaterialWindow::new();
        window.open();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1200.0, 900.0));
        for _ in 0..3 {
            let _ = show_frame(&context, &mut window, &library, screen, Vec::new());
        }
        let mut shot = show_frame(&context, &mut window, &library, screen, Vec::new());
        let point = shot.rect("Gold").expect("the first row").center();
        for _ in 0..80 {
            shot = show_frame(
                &context,
                &mut window,
                &library,
                screen,
                vec![egui::Event::PointerMoved(point), wheel(-50.0)],
            );
            if shot.drew("Lacquer satin 40") {
                break;
            }
        }
        assert!(shot.drew("Lacquer satin 40"), "the list scroll reached its last record");
        let field_point = shot.rect("Roughness").expect("a field label is visible").center();
        for _ in 0..40 {
            shot = show_frame(
                &context,
                &mut window,
                &library,
                screen,
                vec![egui::Event::PointerMoved(field_point), wheel(-60.0)],
            );
            if shot.drew("Sheen tint") {
                break;
            }
        }
        assert!(shot.drew("Sheen tint"), "the field scroll reaches the lower channels");
        assert!(shot.drew("Lacquer satin 40"), "the list keeps its own position while the fields scroll");
    }

    #[test]
    fn the_window_never_grows_by_itself_on_a_large_screen() {
        // X164: an egui window follows `desired_size.max(last_content_size)`, so a frame caused by
        // pointer motion must not raise the content minimum by even one point. The screen leaves
        // room around the default 920 × 760 window so both width and height can be seen to drift.
        let id = Id::unique("material_window");
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1400.0, 1000.0));
        for lang in Lang::ALL {
            for banner in [false, true] {
                let context = test_context(lang);
                let library = Catalog::standard().expect("the standard library");
                let mut window = MaterialWindow::new();
                window.open();
                if banner {
                    window.offer_upgrade(UpgradeOffer {
                        path: PathBuf::from("/tmp/library.json"),
                        found: 5,
                        expected: 6,
                        backup: PathBuf::from("/tmp/library.json.v5.bak"),
                    });
                }
                let _ = show_frame(&context, &mut window, &library, screen, Vec::new());
                let opened = context.memory(|memory| memory.area_rect(id)).expect("the window drew");
                assert!(
                    opened.width() < screen.width() - 100.0 && opened.height() < screen.height() - 100.0,
                    "{lang:?}, banner={banner}: the window has room to grow around it: {opened:?}"
                );
                for frame in 0..100 {
                    let phase = frame as f32 * 0.13;
                    let at = opened.min
                        + egui::vec2(
                            opened.width() * (0.5 + 0.42 * phase.sin()),
                            opened.height() * (0.5 + 0.42 * (phase * 1.7).cos()),
                        );
                    let _ = show_frame(&context, &mut window, &library, screen, vec![egui::Event::PointerMoved(at)]);
                    let rect = context.memory(|memory| memory.area_rect(id)).expect("the window drew");
                    assert_eq!(
                        rect, opened,
                        "{lang:?}, banner={banner}, frame {frame}: the window keeps the rect it opened at"
                    );
                }
            }
        }
    }

    #[test]
    fn the_window_fits_its_minimum_size_with_the_longest_name_and_folder() {
        // X163: at the minimum window size — with the longest real record name and a 60-character
        // folder — the preview, Save/Reset, the first field row and the truncated rows fit in both
        // languages, no text leaves the window and the row name never overlaps its number.
        let folder = "Wallpaper studio collection custom roll pattern 60 chars!!";
        assert!(folder.chars().count() <= materials::MAX_GROUP_CHARS);
        let long_name = "White melamine chipboard 18 mm EGGER H1277 ST9 Light Oak";
        let base = Base::matte([0.62, 0.42, 0.22]).expect("a board");
        let record = Material::of_base(id(1), long_name, base).expect("a record").with_group(folder).expect("a folder");
        let store = materials::Store::at(testkit::scratch_dir("material-window-min"));
        store.write(&materials::Library::new([record]).expect("one record")).expect("the library writes");
        let library = Catalog::open(Some(&store)).expect("the workspace catalog opens");
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(MIN_WIDTH, MIN_HEIGHT));
        for lang in Lang::ALL {
            let context = test_context(lang);
            let mut window = MaterialWindow::new();
            window.open();
            window.filter = "White melamine".to_owned();
            for _ in 0..3 {
                let _ = show_frame(&context, &mut window, &library, screen, Vec::new());
            }
            let shot = show_frame(&context, &mut window, &library, screen, Vec::new());
            for text in [
                Message::MaterialSave.text(lang),
                Message::MaterialReset.text(lang),
                Message::MaterialsPreview.text(lang),
                Message::MaterialBase.text(lang),
                Message::MaterialName.text(lang),
                Message::MaterialGroup.text(lang),
                Message::MaterialsTabMaterials.text(lang),
                Message::MaterialsTabTextures.text(lang),
            ] {
                assert!(shot.drew(text), "the minimum window draws `{text}` in {lang:?}");
            }
            assert!(
                shot.texts.iter().any(|(_, text)| text.starts_with(Message::MaterialsCreateAsset.text(lang))),
                "the minimum window draws the Create asset menu in {lang:?}"
            );
            let number = Message::MaterialNumber.with(lang, [1]);
            let number_rect = shot.rect(&number).unwrap_or_else(|| panic!("the id `{number}` is drawn"));
            let name_rect = shot
                .texts
                .iter()
                .find(|(rect, text)| {
                    text.starts_with("White melamine")
                        && rect.min.y <= number_rect.center().y
                        && number_rect.min.y <= rect.max.y
                })
                .map(|(rect, _)| *rect)
                .expect("the long row name is drawn");
            assert!(
                name_rect.right() <= number_rect.left() + 0.5,
                "the long name does not overlap its number: name {name_rect:?}, number {number_rect:?}"
            );
            let folder_rect = shot
                .texts
                .iter()
                .find(|(_, text)| text.starts_with("Wallpaper studio"))
                .map(|(rect, _)| *rect)
                .expect("the long folder header is drawn");
            assert!(
                folder_rect.right() <= number_rect.right() + 4.5,
                "the long folder stays inside the list column: folder {folder_rect:?}, number {number_rect:?}"
            );
            for (rect, text) in &shot.texts {
                assert!(
                    rect.min.x >= screen.left() - 0.5
                        && rect.max.x <= screen.right() + 0.5
                        && rect.min.y >= screen.top() - 0.5
                        && rect.max.y <= screen.bottom() + 0.5,
                    "the text `{text}` fits inside the minimum window: {rect:?} outside {screen:?}"
                );
            }
            window.filter = "no such material".to_owned();
            let empty = show_frame(&context, &mut window, &library, screen, Vec::new());
            assert!(
                empty.drew(Message::MaterialPickerNoMatch.text(lang)),
                "an empty search says nothing matches in {lang:?}"
            );
        }
    }

    /// A one-texel PNG of the workshop's own, 200 × 150 × 100, for texture-tab tests (U202).
    const TEST_PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 31, 21,
        196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 56, 49, 45, 229, 63, 0, 6, 174, 2, 194, 55, 155, 109, 13,
        0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    /// A workspace library with `textures/oak.png` named as decor by "Oak board" and a loose
    /// `textures/veneer/rift.png` no record names, for the Textures tab tests (U202).
    fn texture_library(name: &str) -> (materials::Store, Catalog) {
        let store = materials::Store::at(testkit::scratch_dir(name));
        std::fs::create_dir_all(store.textures().join("veneer")).expect("the textures folder");
        std::fs::write(store.textures().join("oak.png"), TEST_PNG).expect("oak.png");
        std::fs::write(store.textures().join("veneer/rift.png"), TEST_PNG).expect("rift.png");
        let decor = Decor::new("textures/oak.png", Length::from_millimetres(600).expect("a length"), Turns::ALONG)
            .expect("a decor");
        let base = Base::matte([0.6, 0.45, 0.25]).expect("a board").with_decor(Some(decor));
        let record = Material::of_base(id(1), "Oak board", base).expect("a record");
        store.write(&Library::new([record]).expect("one record")).expect("the library writes");
        let library = Catalog::open(Some(&store)).expect("the catalog opens");
        (store, library)
    }

    #[test]
    fn every_light_and_emboss_control_round_trips_through_the_draft_record() {
        // U201: every visible control maps to a record field and back — a Light's colour or
        // temperature, intensity, mask, directionality, near fade and two-sided switch; a Surface's
        // emboss preset, depth, scale, grain angle, seed, ridge roughness, valley contrast and a
        // custom row's raw generator settings.
        let mm = |value: i64| Length::from_millimetres(value).expect("a length");
        let light = materials::Light::temperature(3000.0, 7.0)
            .expect("a lamp")
            .with_mask(Some("textures/emblem.png"))
            .expect("a mask")
            .with_spread(0.4)
            .expect("a directionality")
            .with_near_fade(mm(30), mm(300))
            .expect("a near fade")
            .with_two_sided(true);
        let lamp = Material::light(id(1), "Warm lamp", light.clone()).expect("a Light record");
        let editing = Editing::of(&lamp, true);
        assert_eq!(editing.record().expect("a record"), lamp, "a Light's fields round-trip");
        assert!(editing.light_temperature && editing.light_kelvin == 3000.0);
        assert_eq!((editing.light_spread, editing.light_near_start_mm, editing.light_near_end_mm), (0.4, 30.0, 300.0));
        assert!(editing.light_two_sided);
        assert_eq!(editing.light_mask, "textures/emblem.png");
        let colour_lamp =
            Material::light(id(1), "Plain lamp", materials::Light::colour([0.9, 0.8, 0.6], 2.0).expect("a light"))
                .expect("a Light record");
        assert_eq!(Editing::of(&colour_lamp, true).record().expect("a record"), colour_lamp);

        let base = Base::matte([0.6, 0.45, 0.25]).expect("a board");
        for preset in EmbossPreset::ALL {
            let emboss = Emboss::preset(preset)
                .expect("a preset")
                .with_board(mm(900), mm(600))
                .expect("a board")
                .with_depth(mm(1))
                .expect("a depth")
                .with_grain_angle(units::Degrees::from_millidegrees(37_500))
                .expect("an angle")
                .with_seed(4242)
                .with_roughness(0.61)
                .expect("a roughness")
                .with_contrast(0.33)
                .expect("a contrast");
            let record = Material::of_base(id(2), "Embossed", base.clone())
                .expect("a record")
                .with_emboss(Some(emboss.clone()))
                .expect("an emboss");
            let editing = Editing::of(&record, true);
            assert_eq!(editing.record().expect("a record"), record, "the {preset:?} emboss round-trips");
            assert_eq!(editing.record().expect("a record").emboss(), Some(&emboss));
        }
        // A custom row's every scalar setting is an editable field and survives the draft.
        let mut settings = EmbossPreset::St28.settings();
        settings.micro = 0.31;
        settings.micro_size = 1.25;
        settings.film = 0.42;
        settings.pebble = 0.17;
        settings.bands = 27;
        settings.fine = 63;
        settings.warp = 0.44;
        settings.band = 0.51;
        settings.fine_weight = 0.22;
        settings.breaks = 0.61;
        settings.band_shape = 1.4;
        settings.valley = 0.12;
        settings.fibre = 0.35;
        settings.fibre_stretch = 12.0;
        settings.fibre_warp = 15.0;
        settings.fibre_shape = 1.7;
        settings.pores = 77;
        settings.pore_length = mm(11);
        settings.pore_width = mm(2);
        settings.pore_depth = 0.29;
        settings.pore_jitter = 0.33;
        settings.pore_shape = 2.6;
        settings.cracks = 18;
        settings.crack_length = mm(40);
        settings.crack_width = mm(2);
        settings.crack_depth = 0.47;
        settings.rough_micro = 0.14;
        let custom = Emboss::custom(settings.clone()).expect("a custom emboss");
        let record = Material::of_base(id(3), "Custom", base)
            .expect("a record")
            .with_emboss(Some(custom.clone()))
            .expect("an emboss");
        let editing = Editing::of(&record, true);
        let back = editing.record().expect("a record");
        assert_eq!(back, record, "a custom emboss row round-trips through the draft");
        assert_eq!(back.emboss().expect("an emboss").kind().settings(), settings);
    }

    #[test]
    fn the_light_inspector_shows_only_its_controls_and_the_surface_its_emboss_card() {
        // U201: a Light's inspector shows emission controls only (colour or temperature, intensity,
        // mask, directionality, near fade, two-sided) with no type switch and none of a Surface's
        // cards; a Surface shows its base, decor, relief, coat and the Emboss card, and the Emboss
        // pattern picker switches to a custom row's generator settings.
        let mm = |value: i64| Length::from_millimetres(value).expect("a length");
        let light = materials::Light::colour([1.0, 0.9, 0.75], 5.0)
            .expect("a lamp")
            .with_spread(0.3)
            .expect("a directionality")
            .with_near_fade(mm(20), mm(200))
            .expect("a near fade");
        let lamp = Material::light(id(1), "Lamp", light).expect("a Light record");
        let base = Base::matte([0.6, 0.45, 0.25]).expect("a board");
        let embossed = Material::of_base(id(2), "Embossed", base)
            .expect("a record")
            .with_emboss(Some(Emboss::preset(EmbossPreset::St10).expect("a preset")))
            .expect("an emboss");
        let library = Catalog::from(Library::new([lamp.clone(), embossed.clone()]).expect("two records"));
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(MIN_WIDTH, MIN_HEIGHT));
        for lang in Lang::ALL {
            let context = test_context(lang);
            let mut window = MaterialWindow::new();
            window.open();
            window.select(&lamp);
            for _ in 0..2 {
                let _ = show_frame(&context, &mut window, &library, screen, Vec::new());
            }
            let shot = show_frame(&context, &mut window, &library, screen, Vec::new());
            for wanted in [
                Message::MaterialEmission.text(lang),
                Message::MaterialEmissionTemperatureMode.text(lang),
                Message::MaterialEmissionColour.text(lang),
                Message::MaterialEmissionStrength.text(lang),
                Message::MaterialEmissionDirectionality.text(lang),
                Message::MaterialEmissionNearStart.text(lang),
                Message::MaterialEmissionNearEnd.text(lang),
                Message::MaterialEmissionTwoSided.text(lang),
                Message::MaterialEmissionMask.text(lang),
            ] {
                assert!(shot.drew(wanted), "the Light inspector draws `{wanted}` in {lang:?}");
            }
            for absent in [
                Message::MaterialBase.text(lang),
                Message::MaterialCoat.text(lang),
                Message::MaterialDecor.text(lang),
                Message::MaterialEmboss.text(lang),
                Message::SectionSurface.text(lang),
            ] {
                assert!(
                    !shot.drew(absent),
                    "the Light inspector does not draw `{absent}` in {lang:?}: {:?}",
                    shot.texts
                );
            }
            for (rect, text) in &shot.texts {
                assert!(
                    rect.max.x <= screen.right() + 0.5 && rect.max.y <= screen.bottom() + 0.5,
                    "the Light inspector text `{text}` fits the minimum window in {lang:?}: {rect:?}"
                );
            }
            // Switching the mode to temperature shows the kelvin field instead of the colour row.
            if let Some(editing) = window.editing.as_mut() {
                editing.light_temperature = true;
                editing.light_kelvin = 3200.0;
            }
            let warm = show_frame(&context, &mut window, &library, screen, Vec::new());
            assert!(warm.drew(Message::MaterialEmissionKelvin.text(lang)), "temperature mode shows kelvin in {lang:?}");
            assert!(!warm.drew(Message::MaterialEmissionColour.text(lang)), "one colour field at a time");
            assert_eq!(
                window.draft().and_then(|draft| draft.light_block().map(|block| block.colour_mode().kelvin())),
                Some(Some(3200.0)),
                "the draft carries the temperature mode"
            );
        }
        // A Surface with an emboss preset shows the Emboss card and its descriptor fields.
        let context = test_context(Lang::En);
        let mut window = MaterialWindow::new();
        window.open();
        window.select(&embossed);
        // Hide the base block and keep a coat so the Emboss card is inside the minimum-height
        // field scroll without dragging it (the draft is still a valid coat-only record).
        if let Some(editing) = window.editing.as_mut() {
            editing.base = false;
            editing.coat = true;
        }
        for _ in 0..2 {
            let _ = show_frame(&context, &mut window, &library, screen, Vec::new());
        }
        let mut shot = show_frame(&context, &mut window, &library, screen, Vec::new());
        assert!(shot.drew(Message::MaterialBase.text(Lang::En)), "the Base card is at the top of the scroll");
        let field_point = shot.rect("Roughness").expect("a visible field in the scroll").center();
        for _ in 0..80 {
            if shot.drew(Message::MaterialEmbossContrast.text(Lang::En)) {
                break;
            }
            shot = show_frame(
                &context,
                &mut window,
                &library,
                screen,
                vec![egui::Event::PointerMoved(field_point), wheel(-60.0)],
            );
        }
        for wanted in [
            Message::MaterialEmboss.text(Lang::En),
            Message::MaterialEmbossPattern.text(Lang::En),
            Message::MaterialEmbossDepth.text(Lang::En),
            Message::MaterialEmbossLength.text(Lang::En),
            Message::MaterialEmbossWidth.text(Lang::En),
            Message::MaterialEmbossGrainAngle.text(Lang::En),
            Message::MaterialEmbossFibreStretch.text(Lang::En),
            Message::MaterialEmbossVariation.text(Lang::En),
            Message::MaterialEmbossRoughness.text(Lang::En),
            Message::MaterialEmbossContrast.text(Lang::En),
            "ST10 — Rough deep pores",
        ] {
            assert!(shot.drew(wanted), "the surface Emboss card draws `{wanted}`: {:?}", shot.texts);
        }
        for absent in [
            Message::MaterialEmission.text(Lang::En),
            Message::MaterialEmissionDirectionality.text(Lang::En),
            Message::MaterialEmbossBands.text(Lang::En),
        ] {
            assert!(!shot.drew(absent), "the surface inspector does not draw `{absent}`: {:?}", shot.texts);
        }
        // Picking Custom from the pattern list switches the card to the collapsed generator settings.
        assert!(click_window_text(&context, &mut window, &library, "ST10 — Rough deep pores").is_none());
        let custom = click_window_text(&context, &mut window, &library, Message::MaterialEmbossCustom.text(Lang::En));
        assert!(custom.is_none(), "choosing Custom is an edit of the draft, not a shell act");
        let draft = window.draft().expect("the draft is valid");
        assert_eq!(draft.emboss().map(|emboss| emboss.kind().preset()), Some(None), "the draft is a custom row");
        let mut custom_shot = show_frame(&context, &mut window, &library, screen, Vec::new());
        assert!(
            custom_shot.drew(Message::MaterialEmbossSettings.text(Lang::En)),
            "the custom row offers its generator settings: {:?}",
            custom_shot.texts
        );
        let settings_click =
            click_window_text(&context, &mut window, &library, Message::MaterialEmbossSettings.text(Lang::En));
        assert!(settings_click.is_none(), "opening generator settings is a view fold");
        for _ in 0..80 {
            if custom_shot.drew(Message::MaterialEmbossPebble.text(Lang::En)) {
                break;
            }
            custom_shot = show_frame(
                &context,
                &mut window,
                &library,
                screen,
                vec![egui::Event::PointerMoved(field_point), wheel(-60.0)],
            );
        }
        for wanted in [
            Message::MaterialEmbossSettings.text(Lang::En),
            Message::MaterialEmbossMicro.text(Lang::En),
            Message::MaterialEmbossFilm.text(Lang::En),
            Message::MaterialEmbossPebble.text(Lang::En),
        ] {
            assert!(
                custom_shot.drew(wanted),
                "the custom row draws its generator setting `{wanted}`: {:?}",
                custom_shot.texts
            );
        }
        let settings = draft.emboss().expect("an emboss").kind().settings();
        assert_eq!(
            settings.bands,
            EmbossPreset::St10.settings().bands,
            "the custom row starts from the preset's settings"
        );
    }

    #[test]
    fn the_model_shape_picks_a_built_in_model_or_a_file_of_the_persons_own() {
        // U203: the Model shape lists the built-in preview models and asks the shell for a file;
        // the choice is view state and never touches the record.
        let base = Base::matte([0.6, 0.45, 0.25]).expect("a board");
        let record = Material::of_base(id(1), "Oak", base).expect("a record");
        let library = Catalog::from(Library::new([record.clone()]).expect("one record"));
        let context = test_context(Lang::En);
        let mut window = MaterialWindow::new();
        window.open();
        window.select(&record);
        window.shape = PreviewShape::Model;
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1000.0, 760.0));
        for _ in 0..2 {
            let _ = show_frame(&context, &mut window, &library, screen, Vec::new());
        }
        let shot = show_frame(&context, &mut window, &library, screen, Vec::new());
        assert_eq!(PreviewModel::default(), PreviewModel::Pozitano, "the Pozitano facade is the reference model");
        for label in [
            Message::MaterialPreviewModelPozitano.text(Lang::En),
            Message::MaterialPreviewModelHandle.text(Lang::En),
            Message::MaterialPreviewModelSupport.text(Lang::En),
            Message::MaterialPreviewModelCarving.text(Lang::En),
            Message::MaterialPreviewModelChoose.text(Lang::En),
        ] {
            assert!(shot.drew(label), "the model picker draws `{label}`: {:?}", shot.texts);
        }
        assert_eq!(window.preview_model(), &PreviewModel::Pozitano, "the Model shape opens on Pozitano");
        assert!(
            click_window_text(&context, &mut window, &library, Message::MaterialPreviewModelSupport.text(Lang::En))
                .is_none()
        );
        assert_eq!(window.preview_model(), &PreviewModel::Support, "a built-in model is chosen in place");
        assert_eq!(
            click_window_text(&context, &mut window, &library, Message::MaterialPreviewModelChoose.text(Lang::En)),
            Some(Act::PickPreviewModel),
            "choosing a model asks the shell for a file"
        );
        window.preview_model_picked(PathBuf::from("/tmp/handle-of-mine.stl"));
        assert_eq!(window.preview_model(), &PreviewModel::User(PathBuf::from("/tmp/handle-of-mine.stl")));
        assert_eq!(window.preview_shape(), PreviewShape::Model, "and puts the picker on the Model shape");
        let shown = show_frame(&context, &mut window, &library, screen, Vec::new());
        assert!(
            shown.drew(&Message::MaterialPreviewModelUser.with(Lang::En, ["handle-of-mine.stl".to_owned()])),
            "the chosen model is named in the preview pane: {:?}",
            shown.texts
        );
    }

    #[test]
    fn the_textures_tab_trees_folders_searches_and_previews_in_both_languages() {
        let (_store, library) = texture_library("material-window-textures");
        for lang in Lang::ALL {
            let context = test_context(lang);
            let mut window = MaterialWindow::new();
            window.open();
            window.tab = Tab::Textures;
            // The narrowest window the window may be dragged to, in both languages (X164, U202).
            let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(MIN_WIDTH, MIN_HEIGHT));
            for _ in 0..2 {
                let _ = show_frame(&context, &mut window, &library, screen, Vec::new());
            }
            let shot = show_frame(&context, &mut window, &library, screen, Vec::new());
            for (rect, text) in &shot.texts {
                assert!(
                    rect.min.x >= screen.left() - 0.5
                        && rect.max.x <= screen.right() + 0.5
                        && rect.min.y >= screen.top() - 0.5
                        && rect.max.y <= screen.bottom() + 0.5,
                    "the texture text `{text}` fits the minimum window in {lang:?}: {rect:?}"
                );
            }
            assert!(shot.drew(Message::MaterialsTexturesHeading.text(lang)), "the tab names its list");
            assert!(shot.drew("veneer (1)"), "the texture folder tree shows the subfolder with its count");
            assert!(shot.drew("oak.png"), "a top-level texture is listed");
            assert!(shot.drew("veneer/rift.png"), "and one in a subfolder names its folder");
            assert!(shot.drew(Message::MaterialsTextureSelect.text(lang)), "nothing selected yet");
            // Selecting the texture shows its path, the material naming it and the actions.
            let selected =
                click_at(&context, &mut window, &library, screen, shot.rect("oak.png").expect("row").center());
            assert_eq!(window.texture_selected(), Some("textures/oak.png"));
            assert!(selected.drew("textures/oak.png"), "the details name the path");
            assert!(selected.drew(&Message::MaterialsTextureUsedByOne.with(lang, ["1".to_owned()])), "one user");
            let link = format!("Oak board · {}", Message::MaterialDecor.text(lang));
            assert!(selected.drew(&link), "the link names the material and its slot: {:?}", selected.texts);
            context.enable_accesskit();
            let (_, _, controls) = show_accessible(&context, &mut window, &library, screen, Vec::new());
            let names: Vec<&str> = controls.iter().map(|(label, _)| label.as_str()).collect();
            assert!(names.contains(&Message::MaterialsTextureRename.text(lang)), "the rename icon: {names:?}");
            assert!(names.contains(&Message::MaterialsTextureReplace.text(lang)), "the replace icon");
            assert!(names.contains(&Message::MaterialsTextureDuplicate.text(lang)), "the duplicate icon");
            assert!(
                names.contains(&Message::MaterialsTextureDeleteInUse.text(lang)),
                "the delete icon is disabled with the reason"
            );
            // Search narrows to the matching file, and an empty search says so.
            window.texture_selected = None;
            window.filter = "rift".to_owned();
            let narrowed = show_frame(&context, &mut window, &library, screen, Vec::new());
            assert!(narrowed.drew("veneer/rift.png"), "the search keeps the match");
            assert!(!narrowed.drew("oak.png"), "and hides the rest");
            window.filter = "no such texture".to_owned();
            let empty = show_frame(&context, &mut window, &library, screen, Vec::new());
            assert!(empty.drew(Message::MaterialPickerNoMatch.text(lang)), "an empty search says so in {lang:?}");
        }
    }

    #[test]
    fn the_texture_details_emit_the_actions_and_a_linked_texture_cannot_be_deleted() {
        let (_store, library) = texture_library("material-window-texture-actions");
        let context = test_context(Lang::En);
        let mut window = MaterialWindow::new();
        window.open();
        window.tab = Tab::Textures;
        window.texture_selected = Some("textures/oak.png".to_owned());
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1000.0, 760.0));
        for _ in 0..2 {
            let _ = show_frame(&context, &mut window, &library, screen, Vec::new());
        }
        assert_eq!(
            click_control_at(&context, &mut window, &library, screen, Message::MaterialsTextureReplace.text(Lang::En))
                .0,
            Some(Act::ReplaceTexture { path: "textures/oak.png".to_owned() })
        );
        assert_eq!(
            click_control_at(
                &context,
                &mut window,
                &library,
                screen,
                Message::MaterialsTextureDuplicate.text(Lang::En)
            )
            .0,
            Some(Act::DuplicateTexture { path: "textures/oak.png".to_owned() })
        );
        // A linked texture's delete is disabled: the click emits nothing.
        assert_eq!(
            click_control_at(
                &context,
                &mut window,
                &library,
                screen,
                Message::MaterialsTextureDeleteInUse.text(Lang::En)
            )
            .0,
            None,
            "a texture a material names is not deleted from here"
        );
        // An unreferenced texture can be deleted, and a rename or move sends the new target path.
        window.texture_selected = Some("textures/veneer/rift.png".to_owned());
        let deleted =
            click_control_at(&context, &mut window, &library, screen, Message::MaterialsTextureDelete.text(Lang::En)).0;
        assert_eq!(deleted, Some(Act::DeleteTexture { path: "textures/veneer/rift.png".to_owned() }));
        assert_eq!(
            click_control_at(&context, &mut window, &library, screen, Message::MaterialsTextureRename.text(Lang::En)).0,
            None,
            "the rename button opens the inline row"
        );
        assert!(window.texture_rename_open, "the row is open, prefilled with the path under textures/");
        assert_eq!(window.texture_rename_text, "veneer/rift.png");
        window.texture_rename_text = "veneer/rift-deep.png".to_owned();
        let renamed =
            click_window_text(&context, &mut window, &library, Message::MaterialsRenameConfirm.text(Lang::En));
        assert_eq!(
            renamed,
            Some(Act::RenameTexture {
                from: "textures/veneer/rift.png".to_owned(),
                name: "veneer/rift-deep.png".to_owned()
            }),
            "a path under textures/ moves the file, a bare name renames it in place"
        );
    }

    #[test]
    fn a_read_only_library_texture_offers_no_editing_action() {
        // The embedded standard pictures are listed on the tree, and their details are read-only;
        // a node of the tree selects the library and lists its textures (U202).
        let library = Catalog::standard().expect("the embedded library opens");
        let context = test_context(Lang::En);
        let mut window = MaterialWindow::new();
        window.open();
        window.tab = Tab::Textures;
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1000.0, 760.0));
        for _ in 0..2 {
            let _ = show_frame(&context, &mut window, &library, screen, Vec::new());
        }
        let shot = show_frame(&context, &mut window, &library, screen, Vec::new());
        assert!(shot.drew("laminate_oak.png"), "an embedded standard texture is listed: {:?}", shot.texts);
        window.texture_selected = Some("textures/laminate_oak.png".to_owned());
        for _ in 0..2 {
            let _ = show_frame(&context, &mut window, &library, screen, Vec::new());
        }
        context.enable_accesskit();
        let (_, details, controls) = show_accessible(&context, &mut window, &library, screen, Vec::new());
        assert!(
            details.iter().any(|(_, text)| text == Message::MaterialsReadOnly.text(Lang::En)),
            "the standard texture is read-only"
        );
        let names: Vec<&str> = controls.iter().map(|(label, _)| label.as_str()).collect();
        assert!(!names.contains(&Message::MaterialsTextureReplace.text(Lang::En)), "and offers no replace action");
        assert!(!names.contains(&Message::MaterialsTextureRename.text(Lang::En)), "and no rename action");
    }

    #[test]
    fn the_texture_preview_paints_decor_as_colour_and_a_normal_map_as_linear_data() {
        // U202: the asset carries no colour space; the slot decides. The same eight-bit 128 is
        // shown unchanged as sRGB colour and sRGB-encoded from linear data in a normal-map slot.
        let bytes = [128u8, 128, 128, 255];
        let image = egui::ColorImage::from_rgba_unmultiplied([1, 1], &bytes);
        let colour = texture_display(&image, TextureSlot::Decor);
        let linear = texture_display(&image, TextureSlot::Normal);
        assert_eq!(colour.pixels[0].to_array()[0], 128, "a decor slot paints its sRGB bytes as they are");
        let encoded = linear.pixels[0].to_array()[0];
        assert!(
            (184..=190).contains(&encoded),
            "a normal-map slot reads linear 0.502 and displays sRGB ~187: {encoded}"
        );
        assert_eq!(encode_srgb(0.215_86), 128, "linear 0.216 is the middle of the eight-bit sRGB scale");
        // The slot a texture's picture is painted in comes from its links, never the file.
        let decor_link = materials::TextureLink {
            material: id(1),
            name: "Oak".to_owned(),
            slot: TextureSlot::Decor,
            library: "Workspace".to_owned(),
        };
        let normal_link = materials::TextureLink { slot: TextureSlot::Normal, ..decor_link.clone() };
        let store = materials::Store::at(testkit::scratch_dir("material-window-paint-slot"));
        std::fs::create_dir_all(store.textures()).expect("textures");
        std::fs::write(store.textures().join("grey.png"), TEST_PNG).expect("a picture");
        let normal_base = Base::matte([0.5, 0.5, 0.5])
            .expect("a board")
            .with_normal_map("textures/grey.png", 1.0)
            .expect("a normal map");
        store
            .write(&Library::new([Material::of_base(id(1), "N", normal_base).expect("a record")]).expect("a library"))
            .expect("the library writes");
        let catalog = Catalog::open(Some(&store)).expect("the catalog opens");
        let asset =
            catalog.texture_assets().into_iter().find(|asset| asset.path() == "textures/grey.png").expect("grey.png");
        assert_eq!(texture_paint_slot(&asset), TextureSlot::Normal, "only a normal-map slot names it: linear data");
        assert!(decor_link.slot.is_colour(), "a decor slot is colour");
        assert!(!normal_link.slot.is_colour());
    }

    #[test]
    fn a_decor_chip_uses_the_offered_picture_and_follows_the_draft_colour() {
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let base = Base::matte([1.0, 1.0, 1.0]).expect("a white board");
        let decor = Decor::new("textures/oak.png", Length::from_millimetres(600).expect("a length"), Turns::ALONG)
            .expect("a decor");
        let base = base.with_decor(Some(decor));
        let record =
            Material::of_base(id(1), "EGGER H1277", base).expect("a record").with_group("Wood").expect("group");
        let library = Catalog::from(Library::new([record.clone()]).expect("one record"));
        let mut window = MaterialWindow::new();
        window.open();
        window.select(&record);
        window.thumbnail(
            record.id(),
            "textures/oak.png",
            egui::ColorImage::filled([2, 2], Color32::from_rgb(180, 130, 80)),
        );
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1200.0, 900.0));
        for _ in 0..2 {
            let output = context.run_pass(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
                let _ = show(ctx, &mut window, &library, &Use::default(), None, None);
            });
            output.drop_without_applying_deltas();
        }
        assert!(
            window.thumbnail_textures.contains_key(&(record.id().get(), "textures/oak.png".to_owned())),
            "the list uploaded the offered decor picture for its chip"
        );
    }

    #[test]
    fn the_channel_preview_uploads_the_large_picture_not_the_list_chip() {
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let base = Base::matte([1.0, 1.0, 1.0]).expect("a white board");
        let decor = Decor::new("textures/oak.png", Length::from_millimetres(600).expect("a length"), Turns::ALONG)
            .expect("a decor");
        let base = base.with_decor(Some(decor));
        let record = Material::of_base(id(1), "EGGER H1277", base).expect("a record");
        let library = Catalog::from(Library::new([record.clone()]).expect("one record"));
        let mut window = MaterialWindow::new();
        window.open();
        window.select(&record);
        window.thumbnail(record.id(), "textures/oak.png", egui::ColorImage::filled([2, 2], Color32::WHITE));
        window.preview_picture(
            record.id(),
            "textures/oak.png",
            egui::ColorImage::filled([PICTURE_PREVIEW_SIDE, PICTURE_PREVIEW_SIDE], Color32::from_rgb(180, 130, 80)),
        );
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1200.0, 900.0));
        for _ in 0..2 {
            let output = context.run_pass(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
                let _ = show(ctx, &mut window, &library, &Use::default(), None, None);
            });
            output.drop_without_applying_deltas();
        }
        let key = (record.id().get(), "textures/oak.png".to_owned());
        let chip = window.thumbnail_textures.get(&key).expect("the list uploaded its small chip");
        let preview = window.preview_picture_textures.get(&key).expect("the channel tile uploaded the large picture");
        assert!((chip.size_vec2().x - 2.0).abs() < 0.5, "the chip stays small: {:?}", chip.size_vec2());
        assert!(
            preview.size_vec2().x >= PICTURE_PREVIEW_SIDE as f32 - 0.5,
            "the channel preview keeps the sharp picture: {:?}",
            preview.size_vec2()
        );
    }

    #[test]
    fn the_swatch_shows_a_linear_albedo_in_the_gamma_space_the_chrome_paints() {
        assert_eq!(ink([0.0, 0.0, 0.0]), Color32::BLACK);
        assert_eq!(ink([1.0, 1.0, 1.0]), Color32::WHITE);
        let mid = ink([0.215_86, 0.215_86, 0.215_86]);
        assert_eq!(mid.r(), 128, "linear 0.216 is the middle of the eight-bit scale, not 55");
    }

    /// The accessible names and rectangles of one frame's published controls.
    fn published_controls(output: &egui::FullOutput) -> Vec<(String, Rect)> {
        let Some(update) = output.platform_output.accesskit_update.as_ref() else {
            return Vec::new();
        };
        update
            .nodes
            .iter()
            .filter_map(|(_, node)| {
                let label = node.label()?.to_owned();
                let bounds = node.bounds()?;
                let rect = Rect::from_min_max(
                    pos2(bounds.x0 as f32, bounds.y0 as f32),
                    pos2(bounds.x1 as f32, bounds.y1 as f32),
                );
                Some((label, rect))
            })
            .collect()
    }

    /// One accessible frame: its act, its visible texts and its published controls.
    type AccessibleFrame = (Option<Act>, Vec<(Rect, String)>, Vec<(String, Rect)>);

    /// One direct-card test frame: visible texts, accessible controls and its act.
    type CardFrame = (Vec<(Rect, String)>, Vec<(String, Rect)>, Option<Act>);

    /// Runs one frame with accesskit on, returning its act, texts and published controls.
    fn show_accessible(
        context: &egui::Context,
        window: &mut MaterialWindow,
        library: &Catalog,
        screen: Rect,
        events: Vec<egui::Event>,
    ) -> AccessibleFrame {
        let mut act = None;
        let output =
            context.run_pass(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ctx| {
                act = show(ctx, window, library, &Use::default(), None, None);
            });
        let texts = visible_text_rects(&output.shapes);
        let controls = published_controls(&output);
        output.drop_without_applying_deltas();
        (act, texts, controls)
    }

    /// Presses the accessible control named `needle` and returns the release frame's view.
    fn click_control_at(
        context: &egui::Context,
        window: &mut MaterialWindow,
        library: &Catalog,
        screen: Rect,
        needle: &str,
    ) -> AccessibleFrame {
        context.enable_accesskit();
        context.all_styles_mut(|style| style.animation_time = 0.0);
        for _ in 0..2 {
            let _ = show_accessible(context, window, library, screen, Vec::new());
        }
        let (_, _, controls) = show_accessible(context, window, library, screen, Vec::new());
        let point =
            controls.iter().find(|(label, _)| label == needle).map(|(_, rect)| rect.center()).unwrap_or_else(|| {
                panic!("no accessible control `{needle}`: {:?}", controls.iter().map(|(l, _)| l).collect::<Vec<_>>())
            });
        let _ = show_accessible(
            context,
            window,
            library,
            screen,
            vec![
                egui::Event::PointerMoved(point),
                egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                },
            ],
        );
        show_accessible(
            context,
            window,
            library,
            screen,
            vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::default(),
            }],
        )
    }

    #[test]
    fn the_create_asset_menu_offers_surface_and_light_and_texture_on_the_textures_tab() {
        let context = test_context(Lang::En);
        let library = Catalog::standard().expect("the standard library");
        let mut window = MaterialWindow::new();
        window.open();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1000.0, 760.0));
        for _ in 0..2 {
            let _ = show_frame(&context, &mut window, &library, screen, Vec::new());
        }
        let shot = show_frame(&context, &mut window, &library, screen, Vec::new());
        let create = shot
            .texts
            .iter()
            .find(|(_, text)| text.starts_with("Create asset"))
            .map(|(rect, _)| rect.center())
            .expect("the Create asset button is drawn");
        let _ = click_at(&context, &mut window, &library, screen, create);
        let menu = show_frame(&context, &mut window, &library, screen, Vec::new());
        assert!(menu.drew("Surface"), "the Materials menu offers Surface: {:?}", menu.texts);
        assert!(menu.drew("Light"), "the Materials menu offers Light");
        assert!(!menu.drew("Texture"), "the Materials menu does not offer a Texture asset");

        // Switching to the Textures tab changes the same menu in place.
        let textures_tab = menu.rect(Message::MaterialsTabTextures.text(Lang::En)).expect("the Textures tab");
        let tab = click_at(&context, &mut window, &library, screen, textures_tab.center());
        assert_eq!(window.tab(), Tab::Textures, "the tab switches to Textures");
        let _ = tab;
        let shot = show_frame(&context, &mut window, &library, screen, Vec::new());
        let create = shot
            .texts
            .iter()
            .find(|(_, text)| text.starts_with("Create asset"))
            .map(|(rect, _)| rect.center())
            .expect("the Create asset button is still drawn");
        let _ = click_at(&context, &mut window, &library, screen, create);
        let menu = show_frame(&context, &mut window, &library, screen, Vec::new());
        assert!(menu.drew("Texture"), "the Textures menu offers Texture: {:?}", menu.texts);
        assert!(!menu.drew("Surface"), "the Textures menu does not offer a Surface asset");
    }

    #[test]
    fn folder_creation_names_its_target_node_and_emits_the_folder_act() {
        let context = test_context(Lang::En);
        let oak = material_with_group();
        let library = Catalog::from(Library::new([oak]).expect("one record"));
        let mut window = MaterialWindow::new();
        window.open();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1000.0, 760.0));
        for _ in 0..2 {
            let _ = show_frame(&context, &mut window, &library, screen, Vec::new());
        }
        let shot = show_frame(&context, &mut window, &library, screen, Vec::new());
        let wood = shot.rect("Wood (1)").expect("the Wood folder").center();
        let selected = click_at(&context, &mut window, &library, screen, wood);
        assert!(
            selected.texts.iter().any(|(_, text)| text == "Create in: Workspace library / Wood"),
            "the creation target names the selected folder node: {:?}",
            selected.texts
        );
        let naming =
            click_control_at(&context, &mut window, &library, screen, Message::MaterialsNewFolder.text(Lang::En));
        assert!(
            naming.1.iter().any(|(_, text)| text == Message::MaterialsCreateFolder.text(Lang::En)),
            "the inline row opens"
        );
        assert!(
            naming.1.iter().any(|(_, text)| text.contains("Workspace library / Wood")),
            "the folder row still names its target node"
        );
        window.folder_name = "Veneer".to_owned();
        let _ = show_frame(&context, &mut window, &library, screen, Vec::new());
        let create = naming
            .1
            .iter()
            .find(|(_, text)| text == Message::MaterialsCreateFolder.text(Lang::En))
            .map(|(rect, _)| rect.center())
            .expect("the Create folder button");
        let created = click_at(&context, &mut window, &library, screen, create);
        assert_eq!(
            created.act,
            Some(Act::CreateFolder { parent: "Wood".to_owned(), name: "Veneer".to_owned() }),
            "Create folder asks the shell for a folder under the selected node"
        );
    }

    #[test]
    fn a_light_draft_shows_only_the_emission_card_and_saves_a_light_record() {
        let context = test_context(Lang::En);
        let library = Catalog::from(Library::default());
        let mut window = MaterialWindow::new();
        window.open();
        window.editing = Some(Editing::new_of_kind(id(1), Lang::En, MaterialKind::Light));
        window.selection = Node::Material(id(1));
        window.dirty = true;
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1000.0, 760.0));
        let mut shot = Shot { act: None, texts: Vec::new() };
        for _ in 0..2 {
            shot = show_frame(&context, &mut window, &library, screen, Vec::new());
        }
        assert!(shot.drew(Message::MaterialEmission.text(Lang::En)), "Light shows the Emission card");
        assert!(shot.drew(Message::SectionLight.text(Lang::En)), "the type badge names Light");
        assert!(!shot.drew(Message::MaterialBase.text(Lang::En)), "Light has no Base card");
        assert!(!shot.drew(Message::MaterialCoat.text(Lang::En)), "Light has no Coat card");
        assert!(!shot.drew(Message::MaterialDecor.text(Lang::En)), "Light has no Decor card");
        let draft = window.draft().expect("a Light draft is a valid record");
        assert_eq!(draft.kind(), MaterialKind::Light);
        assert!(draft.base().is_none(), "a Light is emission-only and carries no base");
        let light = draft.light_block().expect("a Light has its light block");
        assert!(light.intensity() > 0.0, "the new Light starts at its warm default intensity");
        assert_eq!(light.linear_colour(), [1.0, 0.9, 0.75], "and its warm white colour");
        let saved = click_window_text(&context, &mut window, &library, Message::MaterialSave.text(Lang::En))
            .expect("Save returns the record");
        assert_eq!(record_of(saved).kind(), MaterialKind::Light, "the saved record keeps its type");
    }

    #[test]
    fn compact_map_slots_have_ellipsis_and_trash_icons_and_help_buttons_carry_the_explanations() {
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        context.enable_accesskit();
        context.all_styles_mut(|style| {
            style.animation_time = 0.0;
            style.interaction.tooltip_delay = 0.0;
            style.interaction.show_tooltips_only_when_still = false;
        });
        let decor = Decor::new("textures/oak.png", Length::from_millimetres(600).expect("a length"), Turns::ALONG)
            .expect("a decor");
        let base = Base::matte([0.62, 0.42, 0.22])
            .expect("a board")
            .with_decor(Some(decor))
            .with_normal_map("textures/oak-normal.png", 0.8)
            .expect("a normal map");
        let record = Material::of_base(id(1), "Oak", base).expect("a record");
        let library = Catalog::from(Library::new([record.clone()]).expect("one record"));
        let mut window = MaterialWindow::new();
        window.open();
        window.select(&record);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1000.0, 760.0));
        for _ in 0..2 {
            let _ = show_accessible(&context, &mut window, &library, screen, Vec::new());
        }
        let (_, texts, controls) = show_accessible(&context, &mut window, &library, screen, Vec::new());
        let names: Vec<&str> = controls.iter().map(|(label, _)| label.as_str()).collect();
        assert!(names.contains(&Message::MaterialSlotReplace.text(Lang::En)), "map slot picker: {names:?}");
        assert!(names.contains(&Message::MaterialSlotRemove.text(Lang::En)), "map slot trash: {names:?}");
        for help in [
            Message::MaterialHelpBase,
            Message::MaterialHelpDecor,
            Message::MaterialHelpRelief,
            Message::MaterialHelpCoat,
            Message::MaterialHelpPreview,
        ] {
            assert!(names.contains(&help.text(Lang::En)), "the ? help button carries `{:?}`: {names:?}", help);
        }
        for shape in PreviewShape::ALL {
            assert!(names.contains(&shape.icon().1.text(Lang::En)), "preview shape icon `{shape:?}`");
        }
        for environment in PreviewEnvironment::ALL {
            assert!(names.contains(&environment.icon().1.text(Lang::En)), "preview environment `{environment:?}`");
        }
        assert!(names.contains(&Message::MaterialPreviewResetViewHint.text(Lang::En)), "reset-camera icon");
        // The old text map-slot buttons are gone.
        let drawn: Vec<&str> = texts.iter().map(|(_, text)| text.as_str()).collect();
        assert!(!drawn.contains(&Message::MaterialPicture.text(Lang::En)), "no text Picture button: {drawn:?}");
        assert!(!drawn.contains(&Message::MaterialNormalPicture.text(Lang::En)), "no text normal-map button");
        assert!(!drawn.contains(&Message::MaterialNormalClear.text(Lang::En)), "no text Clear button");

        // The ellipsis picker and the trash icon act on the slot. The first matching control in
        // reading order (the lowest y) is the decor slot above the scroll fold.
        let first_slot = |needle: &str| {
            controls
                .iter()
                .filter(|(label, _)| label == needle)
                .min_by(|(_, a), (_, b)| a.min.y.total_cmp(&b.min.y))
                .map(|(_, rect)| rect.center())
                .unwrap_or_else(|| panic!("no control `{needle}`"))
        };
        let pick = first_slot(Message::MaterialSlotReplace.text(Lang::En));
        let (act, _, _) = show_accessible(
            &context,
            &mut window,
            &library,
            screen,
            vec![
                egui::Event::PointerMoved(pick),
                egui::Event::PointerButton {
                    pos: pick,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                },
            ],
        );
        let _ = act;
        let (picked, _, _) = show_accessible(
            &context,
            &mut window,
            &library,
            screen,
            vec![egui::Event::PointerButton {
                pos: pick,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::default(),
            }],
        );
        assert_eq!(picked, Some(Act::Pick(id(1))), "the ellipsis icon asks for a new picture");
        let trash = first_slot(Message::MaterialSlotRemove.text(Lang::En));
        let _ = show_accessible(
            &context,
            &mut window,
            &library,
            screen,
            vec![
                egui::Event::PointerMoved(trash),
                egui::Event::PointerButton {
                    pos: trash,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                },
            ],
        );
        let _ = show_accessible(
            &context,
            &mut window,
            &library,
            screen,
            vec![egui::Event::PointerButton {
                pos: trash,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::default(),
            }],
        );
        assert!(
            window.editing.as_ref().is_some_and(|editing| editing.picture.is_empty()),
            "the trash icon removes the decor picture"
        );
    }

    #[test]
    fn a_surface_shows_the_grain_angle_number_and_no_emission_controls() {
        let context = test_context(Lang::En);
        let decor = Decor::new("textures/oak.png", Length::from_millimetres(600).expect("a length"), Turns::ALONG)
            .expect("a decor")
            .with_direction(DecorDirection::angle(units::Degrees::from_millidegrees(37_500)).expect("37.5°"));
        let base = Base::matte([0.62, 0.42, 0.22]).expect("a board").with_decor(Some(decor));
        let record = Material::of_base(id(1), "Oak", base).expect("a record");
        let library = Catalog::from(Library::new([record.clone()]).expect("one record"));
        let mut window = MaterialWindow::new();
        window.open();
        window.select(&record);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1200.0, 900.0));
        let mut shot = Shot { act: None, texts: Vec::new() };
        for _ in 0..2 {
            shot = show_frame(&context, &mut window, &library, screen, Vec::new());
        }
        let field_point = shot.rect("Roughness").expect("a field label in the scroll").center();
        for _ in 0..60 {
            shot = show_frame(
                &context,
                &mut window,
                &library,
                screen,
                vec![egui::Event::PointerMoved(field_point), wheel(-60.0)],
            );
            if shot.drew(Message::MaterialGrainAngle.text(Lang::En)) {
                break;
            }
        }
        assert!(shot.drew(Message::MaterialGrainAngle.text(Lang::En)), "the one grain angle row is drawn");
        assert!(shot.drew("37.5"), "the continuous angle is shown as a number: {:?}", shot.texts);
        assert!(!shot.drew(Message::MaterialTurns.text(Lang::En)), "no quarter-turn radio group remains");
        assert!(!shot.drew("90°"), "no fixed quarter-turn choices remain");
        assert!(!shot.drew(Message::MaterialEmissionColour.text(Lang::En)), "Surface no longer shows emission");
        assert!(!shot.drew(Message::MaterialEmissionStrength.text(Lang::En)), "Surface owns no emission controls");
        // The draft preserves any emission value already in the record even while hidden.
        let draft = window.draft().expect("the draft is valid");
        assert_eq!(draft.base().expect("a base").emission(), [0.0; 3]);
        // A hostile continuous angle is refused by DecorDirection with the field named.
        let bad = DecorDirection::angle(units::Degrees::from_millidegrees(360_000)).expect_err("360 is outside");
        assert!(matches!(bad, MaterialError::Direction { millidegrees: 360_000 }), "{bad}");
    }
    #[test]
    fn the_folder_picker_moves_a_record_and_offers_a_new_folder() {
        // U205: the free-text Folder trap is gone; choosing an existing folder is a pick and a new
        // folder is created in the same popup, with the draft still committed by Save.
        let context = test_context(Lang::En);
        context.enable_accesskit();
        let base = Base::matte([0.6, 0.45, 0.25]).expect("a board");
        let record = Material::of_base(id(1), "Oak", base).expect("a record");
        let library =
            Catalog::from(Library::new([record.clone()]).expect("one record").with_folder("Paint2").expect("a folder"));
        let mut window = MaterialWindow::new();
        window.open();
        window.select(&record);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1200.0, 900.0));
        let _ = click_control_at(&context, &mut window, &library, screen, Message::MaterialFolderNone.text(Lang::En));
        let menu = show_frame(&context, &mut window, &library, screen, Vec::new());
        assert!(menu.drew("Paint2"), "the picker lists the workspace folders: {:?}", menu.texts);
        assert!(menu.drew(Message::MaterialFolderNew.text(Lang::En)), "and offers a new folder");
        let act = click_window_text(&context, &mut window, &library, "Paint2");
        assert!(act.is_none(), "picking a folder edits the draft, not the library");
        assert_eq!(window.editing.as_ref().map(|editing| editing.group.as_str()), Some("Paint2"));
        assert!(window.dirty, "the draft is dirty until Save");
        let saved = click_window_text(&context, &mut window, &library, Message::MaterialSave.text(Lang::En));
        let material = record_of(saved.expect("Save emits the record"));
        assert_eq!(material.group(), Some("Paint2"), "Save files it under the chosen folder");
        // The same picker creates a new folder name when asked, without a free-text field on the head.
        window.open();
        window.select(&record);
        let _ = click_control_at(&context, &mut window, &library, screen, Message::MaterialFolderNone.text(Lang::En));
        let _ = click_window_text(&context, &mut window, &library, Message::MaterialFolderNew.text(Lang::En));
        window.folder_new_name = "NewPaint".to_owned();
        let _ = click_window_text(&context, &mut window, &library, Message::MaterialsCreateFolder.text(Lang::En));
        assert_eq!(window.editing.as_ref().map(|editing| editing.group.as_str()), Some("NewPaint"));
    }

    #[test]
    fn colour_rows_expose_a_colour_picker() {
        let context = test_context(Lang::En);
        context.enable_accesskit();
        let base = Base::matte([0.62, 0.42, 0.22]).expect("a board");
        let record = Material::of_base(id(1), "Oak", base).expect("a record");
        let library = Catalog::from(Library::new([record.clone()]).expect("one record"));
        let mut window = MaterialWindow::new();
        window.open();
        window.select(&record);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1200.0, 1000.0));
        for _ in 0..2 {
            let _ = show_accessible(&context, &mut window, &library, screen, Vec::new());
        }
        let (_, _, controls) = show_accessible(&context, &mut window, &library, screen, Vec::new());
        let pickers = controls.iter().filter(|(label, _)| label == Message::MaterialColorPicker.text(Lang::En)).count();
        assert!(pickers >= 2, "the base colour and sheen tint offer colour-well pickers: {controls:?}");
    }

    #[test]
    fn the_help_button_opens_its_explanation_on_click() {
        let context = test_context(Lang::En);
        context.enable_accesskit();
        let base = Base::matte([0.62, 0.42, 0.22]).expect("a board");
        let record = Material::of_base(id(1), "Oak", base).expect("a record");
        let library = Catalog::from(Library::new([record.clone()]).expect("one record"));
        let mut window = MaterialWindow::new();
        window.open();
        window.select(&record);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1200.0, 1000.0));
        let _ = click_control_at(&context, &mut window, &library, screen, Message::MaterialHelpBase.text(Lang::En));
        for _ in 0..2 {
            let _ = show_accessible(&context, &mut window, &library, screen, Vec::new());
        }
        let (_, texts, _) =
            show_accessible(&context, &mut window, &library, screen, vec![egui::Event::PointerMoved(pos2(5.0, 5.0))]);
        assert!(
            texts.iter().any(|(_, text)| text.contains("Colour and surface response")),
            "clicking ? opens the explanation after the pointer leaves: {texts:?}"
        );
    }

    #[test]
    fn the_emboss_variation_picker_chooses_a_picture_and_save_map_names_the_recipe() {
        // U205: the seed is not a raw code; four picture choices pick it, and Save as map emits the
        // recipe to the shared library layer.
        let context = test_context(Lang::En);
        context.enable_accesskit();
        let base = Base::matte([0.62, 0.42, 0.22]).expect("a board");
        let record = Material::of_base(id(1), "Oak", base)
            .expect("a record")
            .with_emboss(Some(Emboss::preset(EmbossPreset::St10).expect("a preset")))
            .expect("an emboss");
        let mut editing = Editing::of(&record, true);
        let mut window = MaterialWindow::new();
        let mut flags = Flags::default();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(900.0, 800.0));
        let run = |editing: &mut Editing,
                   window: &mut MaterialWindow,
                   flags: &mut Flags,
                   events: Vec<egui::Event>|
         -> CardFrame {
            let mut act: Option<Act> = None;
            let output =
                context.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        emboss_card(ui, window, flags, Lang::En, editing, &mut act);
                    });
                });
            let texts = visible_text_rects(&output.shapes);
            let controls = published_controls(&output);
            output.drop_without_applying_deltas();
            (texts, controls, act)
        };
        let _ = run(&mut editing, &mut window, &mut flags, Vec::new());
        let _ = run(&mut editing, &mut window, &mut flags, Vec::new());
        let (_, controls, _) = run(&mut editing, &mut window, &mut flags, Vec::new());
        let variation = controls
            .iter()
            .find(|(label, _)| label == &Message::MaterialEmbossVariationOption.with(Lang::En, ["1".to_owned()]))
            .map(|(_, rect)| rect.center())
            .expect("the variation button is published");
        let _ = run(
            &mut editing,
            &mut window,
            &mut flags,
            vec![
                egui::Event::PointerMoved(variation),
                egui::Event::PointerButton {
                    pos: variation,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                },
            ],
        );
        let _ = run(
            &mut editing,
            &mut window,
            &mut flags,
            vec![egui::Event::PointerButton {
                pos: variation,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::default(),
            }],
        );
        let (_, controls, _) = run(&mut editing, &mut window, &mut flags, Vec::new());
        let options: Vec<String> = (1..=EMBOSS_VARIATIONS.len())
            .map(|index| Message::MaterialEmbossVariationOption.with(Lang::En, [index.to_string()]))
            .collect();
        for option in &options {
            assert!(
                controls.iter().any(|(label, _)| label == option),
                "the variation popup offers `{option}` with a picture: {controls:?}"
            );
        }
        let second = controls
            .iter()
            .find(|(label, _)| label == &options[1])
            .map(|(_, rect)| rect.center())
            .expect("the second variation is published");
        let _ = run(
            &mut editing,
            &mut window,
            &mut flags,
            vec![
                egui::Event::PointerMoved(second),
                egui::Event::PointerButton {
                    pos: second,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                },
            ],
        );
        let _ = run(
            &mut editing,
            &mut window,
            &mut flags,
            vec![egui::Event::PointerButton {
                pos: second,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::default(),
            }],
        );
        assert_eq!(
            editing.emboss.as_ref().map(|emboss| emboss.seed()),
            Some(EMBOSS_VARIATIONS[1]),
            "choosing a picture sets the variation"
        );
        window.emboss_naming = true;
        window.emboss_name = "Shop relief".to_owned();
        let (_, controls, _) = run(&mut editing, &mut window, &mut flags, Vec::new());
        let save = controls
            .iter()
            .find(|(label, _)| label == Message::MaterialEmbossSaveConfirm.text(Lang::En))
            .map(|(_, rect)| rect.center())
            .expect("the save-map button is published");
        let _ = run(
            &mut editing,
            &mut window,
            &mut flags,
            vec![
                egui::Event::PointerMoved(save),
                egui::Event::PointerButton {
                    pos: save,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                },
            ],
        );
        let (_, _, frame_act) = run(
            &mut editing,
            &mut window,
            &mut flags,
            vec![egui::Event::PointerButton {
                pos: save,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::default(),
            }],
        );
        match frame_act {
            Some(Act::SaveProceduralMap { name, emboss }) => {
                assert_eq!(name, "Shop relief");
                assert_eq!(emboss.seed(), EMBOSS_VARIATIONS[1]);
            }
            other => panic!("Save map emits the recipe: {other:?}"),
        }
    }

    #[test]
    fn the_procedural_gallery_shows_saved_maps_and_loads_one_into_the_draft() {
        let context = test_context(Lang::En);
        context.enable_accesskit();
        let base = Base::matte([0.62, 0.42, 0.22]).expect("a board");
        let record = Material::of_base(id(1), "Oak", base).expect("a record");
        let library = Library::new([record.clone()])
            .expect("one record")
            .with_procedural("Shop relief", Emboss::preset(EmbossPreset::St28).expect("a preset"))
            .expect("a saved map");
        let library = Catalog::from(library);
        let mut window = MaterialWindow::new();
        window.open();
        window.select(&record);
        window.tab = Tab::Procedural;
        window.procedural_selected = Some("saved:Shop relief".to_owned());
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1200.0, 900.0));
        for _ in 0..2 {
            let _ = show_accessible(&context, &mut window, &library, screen, Vec::new());
        }
        let (_, texts, controls) = show_accessible(&context, &mut window, &library, screen, Vec::new());
        assert!(
            texts.iter().any(|(_, text)| text.contains("Shop relief")),
            "the saved map is listed in the gallery and inspector: {texts:?}"
        );
        let use_at = controls
            .iter()
            .find(|(label, _)| label == Message::MaterialsProceduralUse.text(Lang::En))
            .map(|(_, rect)| rect.center())
            .expect("Use on material is offered");
        let _ = show_accessible(
            &context,
            &mut window,
            &library,
            screen,
            vec![
                egui::Event::PointerMoved(use_at),
                egui::Event::PointerButton {
                    pos: use_at,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                },
            ],
        );
        let _ = show_accessible(
            &context,
            &mut window,
            &library,
            screen,
            vec![egui::Event::PointerButton {
                pos: use_at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::default(),
            }],
        );
        assert_eq!(window.tab, Tab::Materials, "applying returns to the material editor");
        assert_eq!(
            window.editing.as_ref().and_then(|editing| editing.emboss.as_ref()).map(|emboss| emboss.kind().preset()),
            Some(Some(EmbossPreset::St28)),
            "the saved map becomes the draft emboss"
        );
        assert!(window.dirty, "Use loads the draft and waits for Save");
    }

    #[test]
    fn the_texture_role_chips_filter_the_gallery() {
        let context = test_context(Lang::En);
        let oak = Material::of_base(
            id(1),
            "Oak",
            Base::matte([0.6, 0.4, 0.2]).expect("a board").with_decor(Some(
                Decor::new("textures/oak.png", Length::from_millimetres(600).expect("a length"), Turns::ALONG)
                    .expect("a decor"),
            )),
        )
        .expect("a record");
        let store = materials::Store::at(testkit::scratch_dir("material-window-role-filter"));
        store.write(&Library::new([oak]).expect("one record")).expect("the library writes");
        std::fs::create_dir_all(store.textures()).expect("the textures folder");
        testkit::write_png(&store.textures().join("oak.png"), 1, 1, &[180, 130, 80, 255]).expect("a picture");
        testkit::write_png(&store.textures().join("spare.png"), 1, 1, &[20, 30, 40, 255]).expect("a picture");
        let library = Catalog::open(Some(&store)).expect("the catalog opens");
        let mut window = MaterialWindow::new();
        window.open();
        window.tab = Tab::Textures;
        window.selection = Node::Library(
            library
                .sources()
                .find(|info| *info.kind() == LibraryKind::Workspace)
                .map(|info| info.index())
                .expect("workspace"),
        );
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1200.0, 900.0));
        let _ = show_frame(&context, &mut window, &library, screen, Vec::new());
        let _ = click_window_text(&context, &mut window, &library, Message::MaterialsTextureRoleUnused.text(Lang::En));
        let unused = show_frame(&context, &mut window, &library, screen, Vec::new());
        assert!(unused.drew("spare.png"), "Unused shows an unlinked texture: {:?}", unused.texts);
        assert!(!unused.drew("oak.png"), "and hides the linked decor");
        let _ = click_window_text(&context, &mut window, &library, Message::MaterialsTextureRoleNormal.text(Lang::En));
        let normal = show_frame(&context, &mut window, &library, screen, Vec::new());
        assert!(!normal.drew("spare.png") && !normal.drew("oak.png"), "Normal maps keeps only linked normal maps");
    }

    #[test]
    fn the_material_tree_moves_with_arrow_keys_and_drags_a_record_to_a_folder() {
        let context = test_context(Lang::En);
        let first = Material::of_base(id(1), "Oak", Base::matte([0.6, 0.4, 0.2]).expect("a board")).expect("a record");
        let second = Material::of_base(id(2), "Ash", Base::matte([0.7, 0.6, 0.4]).expect("a board")).expect("a record");
        let library = Catalog::from(
            Library::new([first.clone(), second.clone()])
                .expect("two records")
                .with_folder("Paint2")
                .expect("a folder"),
        );
        let mut window = MaterialWindow::new();
        window.open();
        window.select(&first);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1400.0, 1000.0));
        for _ in 0..2 {
            let _ = show_frame(&context, &mut window, &library, screen, Vec::new());
        }
        let down = vec![
            egui::Event::Key {
                key: egui::Key::ArrowDown,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::Key {
                key: egui::Key::ArrowDown,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = show_frame(&context, &mut window, &library, screen, down);
        assert_eq!(window.editing(), Some(id(2)), "ArrowDown selects the next visible row");
        let up = vec![
            egui::Event::Key {
                key: egui::Key::ArrowUp,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::Key {
                key: egui::Key::ArrowUp,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = show_frame(&context, &mut window, &library, screen, up);
        assert_eq!(window.editing(), Some(id(1)), "ArrowUp returns to the previous record");

        // Drag Oak onto the workspace folder Paint2; the drop emits one MoveMaterial act.
        let shot = show_frame(&context, &mut window, &library, screen, Vec::new());
        let from = shot.rect("Oak").expect("the Oak row is drawn").center();
        let target = shot.rect("Paint2 (0)").expect("the folder row is drawn").center();
        let _ = show_frame(&context, &mut window, &library, screen, vec![egui::Event::PointerMoved(from)]);
        let _ = show_frame(
            &context,
            &mut window,
            &library,
            screen,
            vec![egui::Event::PointerButton {
                pos: from,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::default(),
            }],
        );
        let mid = from + (target - from) * 0.5;
        let _ = show_frame(&context, &mut window, &library, screen, vec![egui::Event::PointerMoved(mid)]);
        let _ = show_frame(&context, &mut window, &library, screen, vec![egui::Event::PointerMoved(target)]);
        let dropped = show_frame(
            &context,
            &mut window,
            &library,
            screen,
            vec![egui::Event::PointerButton {
                pos: target,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::default(),
            }],
        );
        assert!(
            matches!(&dropped.act, Some(Act::MoveMaterial { id: dragged, folder }) if *dragged == id(1) && folder == "Paint2"),
            "dropping Oak on Paint2 emits the move: {:?}",
            dropped.act
        );
    }

    #[test]
    fn the_generator_form_opens_from_the_textures_menu_switches_family_and_emits_generate() {
        let (store, library) = texture_library("material-window-generator");
        let record = library.get(id(1)).cloned().expect("the Oak board record");
        let mut window = MaterialWindow::new();
        window.open();
        window.tab = Tab::Textures;
        window.select(&record);
        let context = test_context(Lang::En);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1200.0, 900.0));
        for _ in 0..2 {
            let _ = show_frame(&context, &mut window, &library, screen, Vec::new());
        }
        let shot = show_frame(&context, &mut window, &library, screen, Vec::new());
        let create = shot
            .texts
            .iter()
            .find(|(_, text)| text.starts_with("Create asset"))
            .map(|(rect, _)| rect.center())
            .expect("the Create asset button is drawn");
        let _ = click_at(&context, &mut window, &library, screen, create);
        let menu = show_frame(&context, &mut window, &library, screen, Vec::new());
        let generate = menu
            .rect(Message::MaterialsGenerateTexture.text(Lang::En))
            .expect("the Textures menu offers Generate texture…")
            .center();
        let opened = click_at(&context, &mut window, &library, screen, generate);
        assert!(window.generator_open(), "the generator form opens in the inspector");
        assert!(opened.drew(Message::MaterialsGenerateHeading.text(Lang::En)));
        assert!(opened.drew(Message::MaterialsGenerateFamily.text(Lang::En)));
        assert!(opened.drew(Message::MaterialsGenerateKnots.text(Lang::En)));
        assert!(opened.drew(Message::MaterialsGeneratePlankAngle.text(Lang::En)));
        assert!(opened.drew(Message::MaterialsGenerateGrout.text(Lang::En)));

        // The form fits the narrowest window in both languages without drawing outside it.
        for lang in Lang::ALL {
            let context = test_context(lang);
            let mut narrow = MaterialWindow::new();
            narrow.open();
            narrow.tab = Tab::Textures;
            narrow.generator_open = true;
            narrow.select(&record);
            let small = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(MIN_WIDTH, MIN_HEIGHT));
            for _ in 0..2 {
                let _ = show_frame(&context, &mut narrow, &library, small, Vec::new());
            }
            let shot = show_frame(&context, &mut narrow, &library, small, Vec::new());
            assert!(shot.drew(Message::MaterialsGenerateHeading.text(lang)), "the form draws in {lang:?}");
            for (rect, text) in &shot.texts {
                assert!(
                    rect.min.x >= small.left() - 0.5
                        && rect.max.x <= small.right() + 0.5
                        && rect.min.y >= small.top() - 0.5
                        && rect.max.y <= small.bottom() + 0.5,
                    "generator text `{text}` fits the minimum window in {lang:?}: {rect:?}"
                );
            }
        }
        // Switching the family to Ceramic updates the palette and default name in place.
        let _ = show_frame(&context, &mut window, &library, screen, Vec::new());
        let form_shot = show_frame(&context, &mut window, &library, screen, Vec::new());
        let wood = form_shot
            .rect(Message::MaterialsGenerateFamilyWood.text(Lang::En))
            .unwrap_or_else(|| panic!("the family picker shows Wood: {:?}", form_shot.texts))
            .center();
        let _ = click_at(&context, &mut window, &library, screen, wood);
        let opened = show_frame(&context, &mut window, &library, screen, Vec::new());
        let ceramic = opened
            .rect(Message::MaterialsGenerateFamilyCeramic.text(Lang::En))
            .expect("the picker lists Ceramic")
            .center();
        let after = click_at(&context, &mut window, &library, screen, ceramic);
        assert!(window.generator.family == TextureFamily::Ceramic, "the family changes in place");
        assert_eq!(window.generator.target, "ceramic.png", "the default name follows the family");
        assert!(after.drew(Message::MaterialsGenerateGrout.text(Lang::En)));

        // Generate emits the shared operation request with the form's numbers.
        let act = click_window_text(&context, &mut window, &library, Message::MaterialsGenerateConfirm.text(Lang::En));
        let Some(Act::GenerateTexture { target, settings, material, direction }) = act else {
            panic!("Generate emits one GenerateTexture act: {act:?}");
        };
        assert_eq!(target, "ceramic.png");
        assert_eq!(settings.family, TextureFamily::Ceramic);
        assert_eq!((settings.width, settings.height), (512, 512));
        assert_eq!(settings.tile_width, Length::from_millimetres(600).expect("a length"));
        assert_eq!(settings.repeat, 1);
        assert_eq!(settings.seed, 1);
        assert_eq!(settings.palette.as_ref().map(Vec::len), Some(2), "the two colour wells travel as the palette");
        assert_eq!((material, direction), (None, None), "attach starts off");
        assert!(!window.generator_open(), "the form closes after Generate");

        // With a Surface selected, ticking Attach as decor sends its id and the grain direction.
        window.generator_open = true;
        window.generator.family = TextureFamily::Wood;
        window.generator.attach = true;
        window.generator.direction_deg = 45.0;
        let act = click_window_text(&context, &mut window, &library, Message::MaterialsGenerateConfirm.text(Lang::En));
        let Some(Act::GenerateTexture { material, direction, settings, .. }) = act else {
            panic!("Generate with attach emits the act: {act:?}");
        };
        assert_eq!(material, Some(id(1)));
        assert_eq!(direction, Some(units::Degrees::from_millidegrees(45_000)));
        assert_eq!(settings.family, TextureFamily::Wood);
        let _ = store;
    }

    #[test]
    fn assigning_a_material_arms_hides_the_window_and_cancels_without_a_write() {
        let context = test_context(Lang::En);
        let oak = material_with_group();
        let library = Catalog::from(Library::new([oak]).expect("one record"));
        let mut window = MaterialWindow::new();
        window.open();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1200.0, 900.0));
        for _ in 0..2 {
            let _ = show_frame(&context, &mut window, &library, screen, Vec::new());
        }
        let id = window.editing().expect("a record is open");
        let shot = show_frame(&context, &mut window, &library, screen, Vec::new());
        assert!(shot.drew(Message::MaterialAssign.text(Lang::En)), "the action row offers Assign to object");

        let _ = click_control_at(&context, &mut window, &library, screen, Message::MaterialAssign.text(Lang::En));
        assert_eq!(window.assign_armed(), Some(id), "the press arms the pick for the open record");
        assert_eq!(window.assign_material(&library), Some(id), "the shell may arm the record in the viewport");
        let _ = show_frame(&context, &mut window, &library, screen, Vec::new());
        let hint = show_frame(&context, &mut window, &library, screen, Vec::new());
        assert!(
            hint.drew(&Message::MaterialAssignArmed.with(Lang::En, ["Oak"])),
            "the hidden window shows the pick hint: {:?}",
            hint.texts
        );
        assert!(
            !hint.drew(Message::MaterialAssign.text(Lang::En)),
            "the material window itself is hidden while picking"
        );

        let _ = click_control_at(&context, &mut window, &library, screen, Message::Cancel.text(Lang::En));
        assert_eq!(window.assign_armed(), None, "Cancel disarms the pick");
        let back = show_frame(&context, &mut window, &library, screen, Vec::new());
        assert!(back.drew(Message::MaterialAssign.text(Lang::En)), "the material window is back");

        // A dirty draft cannot arm: the saved record would not be the one on screen.
        window.dirty = true;
        assert_eq!(window.assign_material(&library), None);
        let dirty = show_frame(&context, &mut window, &library, screen, Vec::new());
        assert!(dirty.drew(Message::MaterialAssign.text(Lang::En)), "the disabled button is still drawn");
        assert_eq!(window.assign_armed(), None);
        window.dirty = false;

        // A standard or external record is read-only in the editor but assignable by id.
        let standard = Catalog::standard().expect("the standard library");
        let standard_id = standard.records().next().expect("a standard record").id();
        window.select(standard.records().next().expect("a standard record"));
        window.assign_pick = Some(standard_id);
        assert_eq!(window.assign_material(&standard), Some(standard_id), "read-only records assign by id");
    }

    #[test]
    fn scene_materials_filter_combines_with_search_and_explains_both_empty_cases() {
        let context = test_context(Lang::En);
        let oak = material_with_group();
        let gold = Material::of_base(id(2), "Gold", Base::matte([1.0, 0.766, 0.336]).expect("a metal"))
            .expect("a record")
            .with_group("Metal")
            .expect("a group");
        let library = Catalog::from(Library::new([oak, gold]).expect("two records"));
        let oak_id = id(1);
        let gold_id = id(2);
        let used = Use { scene: BTreeSet::from([oak_id]), ..Use::default() };
        let mut window = MaterialWindow::new();
        window.open();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1200.0, 900.0));

        let frame = |context: &egui::Context, window: &mut MaterialWindow, events: Vec<egui::Event>| {
            let mut act = None;
            let output =
                context.run_pass(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ctx| {
                    act = show(ctx, window, &library, &used, None, None);
                });
            let texts = visible_text_rects(&output.shapes);
            output.drop_without_applying_deltas();
            (act, Shot { act: None, texts })
        };
        for _ in 0..2 {
            let _ = frame(&context, &mut window, Vec::new());
        }
        let before = frame(&context, &mut window, Vec::new()).1;
        assert!(before.drew("Oak") && before.drew("Gold"), "the unfiltered tree lists both: {:?}", before.texts);
        assert!(before.drew("Wood (1)") && before.drew("Metal (1)"), "both folders are listed");

        // Toggle the filter: only the scene's Oak remains, and the Metal folder is hidden.
        let toggle = before
            .rect(Message::MaterialsSceneFilter.text(Lang::En))
            .expect("the tree offers the Scene materials filter")
            .center();
        for events in [
            vec![egui::Event::PointerMoved(toggle)],
            vec![egui::Event::PointerButton {
                pos: toggle,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            vec![egui::Event::PointerButton {
                pos: toggle,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ] {
            let _ = frame(&context, &mut window, events);
        }
        assert!(window.scene_only(), "the button toggles the scene filter");
        let filtered = frame(&context, &mut window, Vec::new()).1;
        assert!(filtered.drew("Oak"), "the scene's material is listed: {:?}", filtered.texts);
        assert!(!filtered.drew("Gold"), "a record the scene does not use is hidden");
        assert!(filtered.drew("Wood (1)"), "a folder with a used record stays");
        assert!(!filtered.drew("Metal (1)"), "a folder with no used record is hidden");
        assert!(filtered.drew("1 material"), "the count follows the filter: {:?}", filtered.texts);

        // Search combines with the filter: a scene record matches, another record does not.
        window.filter = "oak".to_owned();
        let matched = frame(&context, &mut window, Vec::new()).1;
        assert!(matched.drew("Oak"), "search and scene filter agree on Oak");
        window.filter = "gold".to_owned();
        let none = frame(&context, &mut window, Vec::new()).1;
        assert!(!none.drew("Gold"), "Gold is outside the scene filter: {:?}", none.texts);
        assert!(none.drew("0 materials"), "the filtered count is zero: {:?}", none.texts);
        assert!(
            none.drew(Message::MaterialsSceneNoMatch.text(Lang::En)),
            "a search matching no scene record says so: {:?}",
            none.texts
        );

        // An active scene that uses no material has its own sentence.
        window.filter.clear();
        window.scene_only = true;
        let empty_used = Use::default();
        let output = context.run_pass(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
            let _ = show(ctx, &mut window, &library, &empty_used, None, None);
        });
        let texts = visible_text_rects(&output.shapes);
        output.drop_without_applying_deltas();
        assert!(
            texts.iter().any(|(_, text)| text == Message::MaterialsSceneEmpty.text(Lang::En)),
            "an empty scene explains the filter: {:?}",
            texts.iter().map(|(_, text)| text).collect::<Vec<_>>()
        );
        let _ = (oak_id, gold_id);
    }

    #[test]
    fn the_view_state_api_reveals_a_standard_record_by_id_and_name_read_only() {
        // U244: the agent's view-state API opens on a chosen tab and selects a standard (read-only)
        // record by stable id or exact name, unfolding folders, clearing the search and scrolling
        // the row into view without touching the library.
        let context = test_context(Lang::En);
        let library = Catalog::standard().expect("the standard library");
        let mut ordered: Vec<&Material> = library.records().collect();
        ordered.sort_by(|a, b| (a.group(), a.id()).cmp(&(b.group(), b.id())));
        let last = *ordered.last().expect("a last record");
        let gold = library.records().find(|record| record.name() == "Gold").expect("the standard set holds gold");
        let mut window = MaterialWindow::new();
        window.show_tab(Tab::Textures);
        assert!(window.is_open());
        assert_eq!(window.tab(), Tab::Textures);
        assert!(window.visible_rows(&library, &Use::default()).is_empty(), "textures list no material rows");
        assert_eq!(window.selected_material(), None);

        // By exact name, with a search filter and folded tree that would hide the row.
        window.show_tab(Tab::Materials);
        window.filter = "nomatch".to_owned();
        window.folded.insert("lib:0".to_owned());
        window.folded.insert("folder:0:Metal".to_owned());
        let by_name = window.reveal_material(&library, None, Some("Gold"));
        assert_eq!(by_name, Ok(gold.id()));
        assert_eq!(window.selected_material(), Some(gold.id()));
        assert_eq!(window.tab(), Tab::Materials);
        assert!(!window.has_filter(), "the reveal clears the search that would hide the row");
        assert!(!window.folded.contains("lib:0") && !window.folded.contains("folder:0:Metal"));
        let fields = window.editing.as_ref().expect("the record is in the fields");
        assert!(!fields.editable, "a standard record without a workspace is read-only");
        assert_eq!(fields.name, "Gold");
        assert_eq!(window.draft().map(|record| record.id()), Some(gold.id()));
        let rows = window.visible_rows(&library, &Use::default());
        assert!(
            rows.iter().any(|row| row.id == gold.id() && row.name == "Gold" && row.folder.as_deref() == Some("Metal"))
        );

        // The last record is below the fold; reveal scrolls it into view and draws its row.
        let by_id = window.reveal_material(&library, Some(last.id()), None);
        assert_eq!(by_id, Ok(last.id()));
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1200.0, 900.0));
        for _ in 0..4 {
            let shot = show_frame(&context, &mut window, &library, screen, Vec::new());
            if shot.drew(last.name()) {
                break;
            }
        }
        let shot = show_frame(&context, &mut window, &library, screen, Vec::new());
        assert!(shot.drew(last.name()), "reveal scrolls the selected row into view: {:?}", shot.texts);
        assert!(window.material_rect().is_some_and(|rect| rect.is_positive()), "the selected row has a highlight rect");
        assert!(shot.act.is_none(), "revealing writes nothing");
    }

    #[test]
    fn the_view_state_api_reveals_a_workspace_record_and_refuses_missing_or_ambiguous() {
        // U244: workspace records in nested folders unfold, select and report visible rows; missing
        // ids/names and duplicate names return readable EN/RU refusals without changing state.
        let context = test_context(Lang::En);
        let oak = Material::of_base(id(43), "Procedural Oak Demo", Base::matte([0.62, 0.42, 0.22]).expect("a board"))
            .expect("a record")
            .with_group("Wood/Veneer")
            .expect("a folder");
        let other = Material::of_base(id(44), "Gold", Base::matte([0.9, 0.7, 0.2]).expect("a board"))
            .expect("a record")
            .with_group("Wood")
            .expect("a folder");
        let store = materials::Store::at(testkit::scratch_dir("material-window-reveal-ambiguous"));
        store
            .write(
                &Library::new([oak.clone(), other.clone()])
                    .expect("two records")
                    .with_folder("Wood/Veneer/Unused")
                    .expect("an empty nested folder"),
            )
            .expect("the workspace library writes");
        let library = Catalog::open(Some(&store)).expect("standard and workspace catalogs merge");
        let standard_gold = Catalog::standard()
            .expect("the standard library")
            .records()
            .find(|record| record.name() == "Gold")
            .expect("the standard set holds gold")
            .id();
        let mut window = MaterialWindow::new();
        window.open();
        window.filter = "nothing".to_owned();
        window.scene_only = true;
        let workspace = library
            .sources()
            .find(|info| *info.kind() == LibraryKind::Workspace)
            .map(materials::LibraryInfo::index)
            .expect("a workspace source");
        window.folded.insert(format!("lib:{workspace}"));
        window.folded.insert(format!("folder:{workspace}:Wood"));
        window.folded.insert(format!("folder:{workspace}:Wood/Veneer"));
        let reveal = window.reveal_material(&library, Some(oak.id()), None);
        assert_eq!(reveal, Ok(oak.id()));
        assert_eq!(window.selected_material(), Some(oak.id()));
        assert_eq!(window.editing.as_ref().map(|editing| editing.name.as_str()), Some("Procedural Oak Demo"));
        assert!(window.editing.as_ref().is_some_and(|editing| editing.editable), "workspace records are editable");
        assert!(!window.has_filter() && !window.scene_only(), "both filters are cleared for the reveal");
        assert!(window.folded.is_empty(), "library and ancestor folders are unfolded");
        let rows = window.visible_rows(&library, &Use::default());
        assert!(rows.iter().any(|row| row.id == oak.id() && row.folder.as_deref() == Some("Wood/Veneer")));

        // The exact name resolves the same workspace record.
        let mut by_name = MaterialWindow::new();
        assert_eq!(by_name.reveal_material(&library, None, Some("Procedural Oak Demo")), Ok(oak.id()));

        // Missing id/name and ambiguous exact name are readable refusals in both languages.
        assert_eq!(window.reveal_material(&library, Some(id(999)), None), Err(RevealError::MissingId(id(999))));
        assert_eq!(
            window.reveal_material(&library, None, Some("No Such Oak")),
            Err(RevealError::MissingName("No Such Oak".to_owned()))
        );
        let ambiguous =
            window.reveal_material(&library, None, Some("Gold")).expect_err("standard and workspace share the name");
        let mut ids = vec![standard_gold, other.id()];
        ids.sort();
        assert_eq!(ambiguous, RevealError::AmbiguousName { name: "Gold".to_owned(), ids });
        assert_eq!(window.selected_material(), Some(oak.id()), "a refused reveal leaves the selection alone");
        for lang in Lang::ALL {
            let missing_id = RevealError::MissingId(id(7)).sentence(lang);
            let missing_name = RevealError::MissingName("Oak".to_owned()).sentence(lang);
            let ambiguous = ambiguous.sentence(lang);
            if lang == Lang::En {
                assert!(missing_id.contains("No material with id 7"), "{missing_id}");
                assert!(missing_name.contains("No material is named \"Oak\""), "{missing_name}");
                assert!(
                    ambiguous.contains("More than one material is named \"Gold\"") && ambiguous.contains("44, "),
                    "{ambiguous}"
                );
            } else {
                assert!(missing_id.contains("нет материала с номером 7"), "{missing_id}");
                assert!(missing_name.contains("нет материала с именем «Oak»"), "{missing_name}");
                assert!(ambiguous.contains("Несколько материалов") && ambiguous.contains("44, "), "{ambiguous}");
            }
        }

        // A dirty draft refuses a switch to another material with the existing unsaved sentence.
        let mut dirty = MaterialWindow::new();
        dirty.open();
        dirty.reveal_material(&library, Some(oak.id()), None).expect("first reveal");
        dirty.dirty = true;
        assert_eq!(dirty.reveal_material(&library, Some(other.id()), None), Err(RevealError::Unsaved));
        assert_eq!(dirty.selected_material(), Some(oak.id()));

        // show_tab switches all three tabs and opens a closed window on the chosen one.
        for (tab, word) in [(Tab::Materials, "materials"), (Tab::Textures, "textures"), (Tab::Procedural, "procedural")]
        {
            let mut fresh = MaterialWindow::new();
            fresh.show_tab(tab);
            assert_eq!(fresh.tab().word(), word);
            assert!(fresh.is_open());
        }
        // The library records are untouched by every view-state call.
        let _ = context;
        assert_eq!(
            library.get(oak.id()).map(|record| record.name().to_owned()),
            Some("Procedural Oak Demo".to_owned())
        );
        assert_eq!(library.get(other.id()).map(|record| record.name().to_owned()), Some("Gold".to_owned()));
    }
}
