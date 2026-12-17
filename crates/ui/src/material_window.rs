//! The material window: the workshop's render materials, and the one record being edited.
//!
//! A material editor is a tool a person keeps open beside the picture, not a page of the workspace
//! settings: the window is opened from the render place or the Render menu, it floats over the work,
//! and it can be moved out of the way of the model a decor is chosen for (ADR 0251). The material
//! editors of the renderers a shop knows set the bar — the materials listed on the left, the chosen
//! record's channels on the right, a 3D preview traced with the draft — and nothing of their look is
//! copied (`AGENTS.md` §4.6).
//!
//! The window is a view of one library and a draft of one record. It writes no file and mutates no
//! document: pressing Save or Reset returns one [`Act`] the shell performs — the atomic write of
//! `library.json` through the library's own store (keeping the previous file as a backup), and the
//! snapshot every open tab then derives its frame from (`app/src/materials_watch.rs`). A standard
//! record is edited as a workspace override under the standard id, and Reset removes that override
//! to bring the embedded record back. The numbers are the crate's own: `Scrub` offers the
//! ranges `materials` validates, so the page cannot build a record the crate refuses except by the
//! one rule a pair of switches states — a record with neither a base nor a coat is no surface at all.

use std::collections::{BTreeMap, HashMap};
use std::ops::RangeInclusive;
use std::path::PathBuf;

use egui::{Align2, Color32, Context, FontId, Id, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextureHandle};
use egui::{Ui, Window, pos2};
use materials::{
    Base, Catalog, Coat, Decor, DecorDirection, DecorProjection, FibreAxis, LibraryKind, MAX_ABSORPTION,
    MAX_EMISSION_STRENGTH, MAX_IOR, MAX_NORMAL_STRENGTH, Material, MaterialError, MaterialId, RoughnessPattern, Turns,
};
use text::{Lang, Message};
use units::Length;

use crate::scrub::Scrub;
use crate::theme;

/// The window's first width in points: the list, the preview and room for the fields.
pub const WIDTH: f32 = 920.0;

/// The window's first height in points.
pub const HEIGHT: f32 = 760.0;

/// The narrowest the window may be dragged, so a field keeps its unit beside it.
pub const MIN_WIDTH: f32 = 720.0;

/// The list column's width, in points: a name and the record's number.
const LIST_WIDTH: f32 = 210.0;

/// One row of the list, in points.
const ROW_HEIGHT: f32 = 24.0;

/// The preview's size in points, where the draft material is seen on its 3D scene.
const SWATCH: egui::Vec2 = egui::vec2(360.0, 250.0);

/// How many millimetres of board the fallback swatch shows, so a decor's coverage has a scale.
const SWATCH_MM: f32 = 300.0;

/// The smallest tile side a decor may name, in millimetres.
pub const MIN_COVERS_MM: u32 = 1;

/// The largest tile side a decor may name, in millimetres.
pub const MAX_COVERS_MM: u32 = 100_000;

/// The tile side a record starts from, in millimetres.
pub const DEFAULT_COVERS_MM: u32 = 600;

/// The one number field's width inside the window, in points.
const FIELD_WIDTH: f32 = 58.0;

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
}

impl Default for PreviewView {
    fn default() -> Self {
        Self { yaw: 0.0, pitch: 0.0, distance: 1.0 }
    }
}

impl PreviewView {
    /// The largest pitch a person may orbit to, keeping the camera above the floor.
    const MAX_PITCH: f32 = 1.1;
    /// The nearest and farthest distance multiplier.
    const MIN_DISTANCE: f32 = 0.45;
    const MAX_DISTANCE: f32 = 2.6;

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
}

/// What the open documents say about the library: who names each record, and which ids they name
/// that the library no longer holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Use {
    /// The node names that carry each record, in tree order, tab by tab.
    pub named: BTreeMap<MaterialId, Vec<String>>,
    /// The ids a document names that the library does not hold.
    pub missing: Vec<MaterialId>,
}

impl Use {
    /// The nodes that name `material`, or an empty list.
    fn of(&self, material: MaterialId) -> &[String] {
        self.named.get(&material).map(Vec::as_slice).unwrap_or_default()
    }
}

/// The window itself: whether it is up, the record in the fields and the sentence it shows.
#[derive(Default)]
pub struct MaterialWindow {
    open: bool,
    /// The record the fields hold; `None` while the list has nothing chosen.
    editing: Option<Editing>,
    /// The last refusal, or what the shell said a delete did.
    notice: Option<String>,
    /// The sentence of a refused workshop library that an explicit upgrade can bring back, shown
    /// with the two buttons that ask for it or keep the standard set; `None` when no offer stands
    /// (ADR 0306).
    upgrade: Option<String>,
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
    /// The 3D preview's camera view state.
    view: PreviewView,
    /// The text the library list is narrowed by.
    filter: String,
}

impl MaterialWindow {
    /// A window that is not up.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the window is up.
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Opens the window, keeping the record it was last left on.
    pub fn open(&mut self) {
        self.open = true;
        self.filter.clear();
    }

    /// Closes the window.
    pub fn close(&mut self) {
        self.open = false;
        self.filter.clear();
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
    }

    /// The sentence the window shows, for a shell test that reads what the person reads.
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// Offers the explicit upgrade of a refused workshop library, with the sentence that names the
    /// file, both schemas and the backup path (ADR 0306).
    pub fn offer_upgrade(&mut self, sentence: impl Into<String>) {
        self.upgrade = Some(sentence.into());
    }

    /// The sentence the upgrade offer shows, for a shell test that reads what the person reads.
    pub fn upgrade_notice(&self) -> Option<&str> {
        self.upgrade.as_deref()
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

    /// Selects a record in the window, after a copy or a new file landed.
    pub fn select(&mut self, record: &Material) {
        self.editing = Some(Editing::of(record, true));
        self.notice = None;
        self.dirty = false;
    }

    /// Removes a record deleted elsewhere, so the fields stop showing it.
    pub fn forget(&mut self, material: MaterialId) {
        if self.editing.as_ref().is_some_and(|editing| editing.id == material) {
            self.editing = None;
            self.dirty = false;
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

    /// The 3D preview's current view, so the shell traces the same camera the window draws.
    pub fn preview_view(&self) -> PreviewView {
        self.view
    }

    /// Offers one small decor picture for the list chip, uploaded lazily when drawn.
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

    /// The changes the fields made this frame, applied to the window once the record is put back.
    fn absorbed(&mut self, flags: Flags) {
        self.dirty |= flags.dirty;
        if flags.dirty {
            self.notice = None;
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
) -> Option<Act> {
    if !window.open {
        return None;
    }
    let lang = crate::language(ctx);
    if let Some(editing) = window.editing.as_ref()
        && !editing.fresh
        && library.get(editing.id).is_none()
    {
        window.editing = None;
    }
    let mut open = true;
    let mut act = None;
    Window::new(Message::MaterialsTitle.text(lang))
        .id(Id::unique("material_window"))
        .open(&mut open)
        .default_size(egui::vec2(WIDTH, HEIGHT))
        .min_width(MIN_WIDTH)
        .resizable(true)
        .show(ctx, |ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(LIST_WIDTH);
                    list(ui, window, library, used, &mut act);
                });
                ui.separator();
                ui.vertical(|ui| {
                    editor(ui, window, library, used, preview, &mut act);
                });
            });
        });
    window.open = open;
    if !window.open {
        window.textures.clear();
        window.render_texture = None;
        return None;
    }
    act
}

/// The left column: the library groups, their records, the missing ids and the buttons that act.
fn list(ui: &mut Ui, window: &mut MaterialWindow, library: &Catalog, used: &Use, act: &mut Option<Act>) {
    let lang = crate::language(ui.ctx());
    if let Some(sentence) = window.upgrade.clone() {
        ui.add(egui::Label::new(RichText::new(sentence).small().color(theme::danger(ui))).wrap());
        ui.horizontal(|ui| {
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
            }
        });
        ui.add_space(theme::STEP);
    }
    ui.horizontal(|ui| {
        if ui.button(Message::MaterialNew.text(lang)).clicked() {
            match library.next_id() {
                Some(id) => {
                    window.editing = Some(Editing::new(id, lang));
                    window.dirty = true;
                    window.notice = None;
                }
                None => window.refused(Message::MaterialNoFreeId.text(lang)),
            }
        }
        let can_delete = window.editing.as_ref().is_some_and(|editing| {
            editing.editable
                && (editing.fresh
                    || library.source_of(editing.id).is_some_and(|info| info.kind() == &LibraryKind::Workspace))
        });
        let delete = ui.add_enabled(can_delete, egui::Button::new(Message::MaterialDelete.text(lang)));
        let delete_hint = if can_delete { Message::MaterialDeleteHint } else { Message::RefusalMaterialReadOnly };
        let delete = crate::icons::hinted(delete, delete_hint.text(lang), can_delete);
        if delete.clicked()
            && let Some(editing) = window.editing.take()
        {
            *act = Some(Act::Remove(editing.id));
            window.dirty = false;
        }
    });
    let connect = ui
        .button(Message::MaterialsConnectLibrary.text(lang))
        .on_hover_text(Message::MaterialsConnectLibraryHint.text(lang));
    if connect.clicked() {
        *act = Some(Act::ConnectLibrary);
    }
    ui.add_space(theme::STEP);
    ui.add(
        egui::TextEdit::singleline(&mut window.filter)
            .hint_text(Message::MaterialSearch.text(lang))
            .desired_width(f32::INFINITY),
    );
    let needle = window.filter.trim().to_lowercase();
    let matching = library.records().filter(|record| matches_record(record, &needle)).count();
    ui.label(
        RichText::new(Message::MaterialPickerCount.with(lang, [matching.to_string()]))
            .small()
            .color(theme::text_dim(ui)),
    );
    if library.is_empty() {
        ui.label(RichText::new(Message::MaterialsEmpty.text(lang)).color(theme::text_dim(ui)));
    }
    let room = (ui.available_height() - ROW_HEIGHT).max(ROW_HEIGHT);
    egui::ScrollArea::vertical().id_salt("material.list").max_height(room).show(ui, |ui| {
        for &missing in &used.missing {
            if library.get(missing).is_some() {
                continue;
            }
            let sentence = Message::MaterialMissing.with(lang, [missing.get()]);
            let button = ui.add(egui::Button::new(RichText::new(sentence).color(theme::danger(ui))));
            if button.on_hover_text(Message::MaterialMissingCreate.text(lang)).clicked() {
                window.editing = Some(Editing::new(missing, lang));
                window.dirty = true;
                window.notice = None;
            }
        }
        for info in library.sources() {
            let records: Vec<&Material> =
                library.records_of(info.index()).filter(|record| matches_record(record, &needle)).collect();
            if !needle.is_empty() && records.is_empty() {
                continue;
            }
            let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
                ui.ctx(),
                ui.make_persistent_id(("material-library", info.index())),
                true,
            );
            if !needle.is_empty() {
                state.set_open(true);
            }
            let mut toggle_library = false;
            let header = state.show_header(ui, |ui| {
                let title = match info.kind() {
                    LibraryKind::Standard => Message::MaterialsLibraryStandard.text(lang).to_owned(),
                    LibraryKind::Workspace => Message::MaterialsLibraryWorkspace.text(lang).to_owned(),
                    LibraryKind::Scene => Message::MaterialsLibraryScene.text(lang).to_owned(),
                    LibraryKind::External { .. } => info.name().to_owned(),
                };
                let label = ui.add(
                    egui::Button::new(
                        RichText::new(format!("{title} ({})", records.len()))
                            .strong()
                            .small()
                            .color(theme::text_dim(ui)),
                    )
                    .frame(false),
                );
                if label.on_hover_text(Message::MaterialFoldLibraryHint.text(lang)).clicked() {
                    toggle_library = true;
                }
                if let LibraryKind::External { path } = info.kind()
                    && ui
                        .small_button(Message::MaterialsDisconnect.text(lang))
                        .on_hover_text(path.display().to_string())
                        .clicked()
                {
                    *act = Some(Act::Disconnect(path.clone()));
                }
            });
            let mut header = header;
            if toggle_library {
                header.toggle();
            }
            header.body(|ui| {
                let mut groups: Vec<(String, Vec<&Material>)> = Vec::new();
                for record in records {
                    let group = record.group().unwrap_or("").to_owned();
                    if let Some((_, rows)) = groups.iter_mut().find(|(name, _)| *name == group) {
                        rows.push(record);
                    } else {
                        groups.push((group, vec![record]));
                    }
                }
                for (group, rows) in groups {
                    let mut folder = egui::collapsing_header::CollapsingState::load_with_default_open(
                        ui.ctx(),
                        ui.make_persistent_id(("material-folder", info.index(), group.as_str())),
                        true,
                    );
                    if !needle.is_empty() {
                        folder.set_open(true);
                    }
                    let folder_name =
                        if group.is_empty() { Message::MaterialUngrouped.text(lang).to_owned() } else { group.clone() };
                    let mut toggle_folder = false;
                    let header = folder.show_header(ui, |ui| {
                        let label = ui.add(
                            egui::Button::new(
                                RichText::new(format!("{folder_name} ({})", rows.len()))
                                    .small()
                                    .color(theme::text_dim(ui)),
                            )
                            .frame(false),
                        );
                        if label.on_hover_text(Message::MaterialFoldFolderHint.text(lang)).clicked() {
                            toggle_folder = true;
                        }
                    });
                    let mut header = header;
                    if toggle_folder {
                        header.toggle();
                    }
                    header.body(|ui| {
                        for record in rows {
                            row(ui, window, library, record, used);
                        }
                    });
                }
            });
        }
    });
}

/// Whether a record matches the list's search text: its name, its number or its folder.
fn matches_record(record: &Material, needle: &str) -> bool {
    needle.is_empty()
        || record.name().to_lowercase().contains(needle)
        || record.id().get().to_string().contains(needle)
        || record.group().is_some_and(|group| group.to_lowercase().contains(needle))
}

/// One record of the list: its colour or decor chip, its name, its number and the nodes that name it.
fn row(ui: &mut Ui, window: &mut MaterialWindow, library: &Catalog, record: &Material, used: &Use) {
    let lang = crate::language(ui.ctx());
    let selected = window.editing.as_ref().is_some_and(|editing| editing.id == record.id());
    // The chip follows the draft while this record is open, so a changed colour, decor or picture
    // shows in the list before the record is saved.
    let (colour, picture) = if selected
        && let Some(editing) = window.editing.as_ref()
        && editing.id == record.id()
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
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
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
    painter.text(
        pos2(chip.right() + 6.0, rect.center().y),
        Align2::LEFT_CENTER,
        record.name(),
        FontId::proportional(12.0),
        theme::text(ui),
    );
    let modified = library.overridden(record.id());
    let number = if modified {
        format!("{} *", Message::MaterialId.with(lang, [record.id().get()]))
    } else {
        Message::MaterialId.with(lang, [record.id().get()])
    };
    painter.text(
        pos2(rect.right() - 4.0, rect.center().y),
        Align2::RIGHT_CENTER,
        number,
        FontId::proportional(10.5),
        if modified { theme::accent(ui) } else { theme::text_dim(ui) },
    );
    let mut hint: String = match used.of(record.id()) {
        [] => Message::MaterialNamedByNone.text(lang).to_owned(),
        names => Message::MaterialNamedBy.with(lang, [names.join(", ")]),
    };
    if modified {
        hint.push_str(" · ");
        hint.push_str(Message::MaterialModified.text(lang));
    }
    if response.on_hover_text(hint).clicked() && !selected {
        if window.dirty {
            window.notice = Some(Message::MaterialUnsaved.text(lang).to_owned());
        } else {
            window.editing = Some(Editing::of(record, library.is_editable(record.id())));
            window.notice = None;
            window.dirty = false;
        }
    }
}

/// The right column: the record's name, its 3D preview and every channel, base and coat.
fn editor(
    ui: &mut Ui,
    window: &mut MaterialWindow,
    library: &Catalog,
    used: &Use,
    preview: Option<Preview<'_>>,
    act: &mut Option<Act>,
) {
    let lang = crate::language(ui.ctx());
    if window.editing.is_none() && !library.is_empty() {
        let chosen =
            library.records().find(|record| library.is_editable(record.id())).or_else(|| library.records().next());
        window.editing = chosen.map(|record| Editing::of(record, library.is_editable(record.id())));
    }
    let Some(mut editing) = window.editing.take() else {
        ui.label(RichText::new(Message::MaterialsEmpty.text(lang)).color(theme::text_dim(ui)));
        return;
    };
    let texture = window.texture(ui.ctx(), preview);
    let render_texture = window.render_texture(ui.ctx(), preview);
    let mut flags = Flags::default();
    ui.horizontal(|ui| {
        ui.label(Message::MaterialName.text(lang));
        let name = ui.add_enabled(editing.editable, egui::TextEdit::singleline(&mut editing.name).desired_width(220.0));
        let name =
            if editing.editable { name } else { name.on_disabled_hover_text(Message::MaterialsReadOnly.text(lang)) };
        if name.changed() {
            flags.typed(ui);
        }
    });
    ui.horizontal(|ui| {
        ui.label(Message::MaterialGroup.text(lang)).on_hover_text(Message::MaterialGroupHint.text(lang));
        let group =
            ui.add_enabled(editing.editable, egui::TextEdit::singleline(&mut editing.group).desired_width(220.0));
        if group.changed() {
            flags.typed(ui);
        }
    });
    ui.label(RichText::new(Message::MaterialId.with(lang, [editing.id.get()])).small().color(theme::text_dim(ui)));
    ui.add_space(theme::STEP);
    preview_caption(ui, lang, window);
    swatch(ui, window, &editing, render_texture.as_ref(), texture.as_ref());
    if !used.of(editing.id).is_empty() {
        let names = used.of(editing.id).join(", ");
        ui.label(RichText::new(Message::MaterialNamedBy.with(lang, [names])).small().color(theme::text_dim(ui)));
    }
    let is_standard = library.is_standard(editing.id);
    let overridden = library.overridden(editing.id);
    let mut reset_to: Option<Editing> = None;
    let mut discard_new = false;
    ui.horizontal(|ui| {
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
    });
    if discard_new {
        window.editing = None;
        window.dirty = false;
        window.notice = None;
        return;
    }
    if let Some(fresh_editing) = reset_to {
        editing = fresh_editing;
    }
    ui.add_space(theme::STEP);
    if !editing.editable {
        ui.horizontal(|ui| {
            ui.label(RichText::new(Message::MaterialsReadOnly.text(lang)).color(theme::text_dim(ui)));
            if ui.button(Message::MaterialsDuplicate.text(lang)).clicked() {
                *act = Some(Act::Duplicate(editing.id));
            }
        });
    } else if !editing.fresh
        && !library.source_of(editing.id).is_some_and(|info| info.kind() == &LibraryKind::Workspace)
        && ui.button(Message::MaterialsDuplicate.text(lang)).clicked()
    {
        *act = Some(Act::Duplicate(editing.id));
    }
    ui.add_enabled_ui(editing.editable, |ui| {
        egui::ScrollArea::vertical().id_salt("material.fields").auto_shrink([false, false]).show(ui, |ui| {
            if ui.checkbox(&mut editing.base, Message::MaterialBase.text(lang)).changed() {
                flags.switched(ui);
            }
            if editing.base {
                egui::Grid::new("material.base").num_columns(2).spacing([theme::STEP * 3.0, theme::STEP]).show(
                    ui,
                    |ui| {
                        ui.label(Message::MaterialColour.text(lang));
                        ui.horizontal(|ui| {
                            for channel in &mut editing.colour {
                                if number(ui, channel, 0.0..=1.0, "").changed() {
                                    flags.typed(ui);
                                }
                            }
                        });
                        ui.end_row();
                        field_row(
                            ui,
                            &mut flags,
                            lang,
                            Message::MaterialRoughness,
                            &mut editing.roughness,
                            0.0..=1.0,
                            "",
                        );
                        ui.label(Message::MaterialRoughnessNoise.text(lang));
                        if ui.checkbox(&mut editing.roughness_noise, "").changed() {
                            flags.switched(ui);
                        }
                        ui.end_row();
                        if editing.roughness_noise {
                            ui.label(Message::MaterialRoughnessPattern.text(lang));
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
                                &mut flags,
                                lang,
                                Message::MaterialRoughness,
                                &mut editing.roughness_strength,
                                0.0..=1.0,
                                "",
                            );
                            length_row(
                                ui,
                                &mut flags,
                                lang,
                                Message::MaterialNoiseScale,
                                &mut editing.roughness_scale_mm,
                                1.0..=10_000.0,
                            );
                        }
                        field_row(
                            ui,
                            &mut flags,
                            lang,
                            Message::MaterialMetallic,
                            &mut editing.metallic,
                            0.0..=1.0,
                            "",
                        );
                        field_row(ui, &mut flags, lang, Message::MaterialIor, &mut editing.ior, 1.0..=MAX_IOR, "");
                        field_row(
                            ui,
                            &mut flags,
                            lang,
                            Message::MaterialTransmission,
                            &mut editing.transmission,
                            0.0..=1.0,
                            "",
                        );
                        field_row(
                            ui,
                            &mut flags,
                            lang,
                            Message::MaterialSpecular,
                            &mut editing.specular,
                            0.0..=1.0,
                            "",
                        );
                        field_row(ui, &mut flags, lang, Message::MaterialBump, &mut editing.bump, 0.0..=1.0, "");
                        ui.label(Message::MaterialAbsorption.text(lang));
                        ui.horizontal(|ui| {
                            for channel in &mut editing.absorption {
                                if number(ui, channel, 0.0..=MAX_ABSORPTION, "").changed() {
                                    flags.typed(ui);
                                }
                            }
                        });
                        ui.end_row();
                        ui.label(Message::MaterialEmissionColour.text(lang));
                        ui.horizontal(|ui| {
                            for channel in &mut editing.emission {
                                if number(ui, channel, 0.0..=1.0, "").changed() {
                                    flags.typed(ui);
                                }
                            }
                        });
                        ui.end_row();
                        field_row(
                            ui,
                            &mut flags,
                            lang,
                            Message::MaterialEmissionStrength,
                            &mut editing.emission_strength,
                            0.0..=MAX_EMISSION_STRENGTH,
                            "",
                        );
                        field_row(ui, &mut flags, lang, Message::MaterialSheen, &mut editing.sheen, 0.0..=1.0, "");
                        field_row(
                            ui,
                            &mut flags,
                            lang,
                            Message::MaterialSheenRoughness,
                            &mut editing.sheen_roughness,
                            0.0..=1.0,
                            "",
                        );
                        ui.label(Message::MaterialSheenTint.text(lang));
                        ui.horizontal(|ui| {
                            for channel in &mut editing.sheen_tint {
                                if number(ui, channel, 0.0..=1.0, "").changed() {
                                    flags.typed(ui);
                                }
                            }
                        });
                        ui.end_row();
                    },
                );
                ui.add_space(theme::STEP);
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut editing.decor, Message::MaterialDecor.text(lang)).changed() {
                        flags.switched(ui);
                    }
                    let picture = ui.add_enabled(editing.decor, egui::Button::new(Message::MaterialPicture.text(lang)));
                    let picture =
                        crate::icons::hinted(picture, Message::RefusalMaterialDecorOff.text(lang), editing.decor);
                    if picture.clicked() {
                        *act = Some(Act::Pick(editing.id));
                    }
                    if editing.decor && editing.picture.trim().is_empty() {
                        ui.label(RichText::new(Message::MaterialPictureNone.text(lang)).color(theme::text_dim(ui)));
                    } else if editing.decor {
                        ui.label(RichText::new(editing.picture.as_str()).color(theme::text_dim(ui)));
                    }
                });
                decor_fields(ui, &mut flags, lang, &mut editing);
                ui.add_space(theme::STEP);
                ui.horizontal(|ui| {
                    ui.label(Message::MaterialNormalMap.text(lang));
                    if ui.button(Message::MaterialNormalPicture.text(lang)).clicked() {
                        *act = Some(Act::PickNormal(editing.id));
                    }
                    if !editing.normal_picture.trim().is_empty()
                        && ui.button(Message::MaterialNormalClear.text(lang)).clicked()
                    {
                        editing.normal_picture.clear();
                        flags.switched(ui);
                    }
                    if editing.normal_picture.trim().is_empty() {
                        ui.label(RichText::new(Message::MaterialNormalNone.text(lang)).color(theme::text_dim(ui)));
                    } else {
                        ui.label(RichText::new(editing.normal_picture.as_str()).color(theme::text_dim(ui)));
                    }
                });
                if !editing.normal_picture.trim().is_empty() {
                    egui::Grid::new("material.normal").num_columns(2).spacing([theme::STEP * 3.0, theme::STEP]).show(
                        ui,
                        |ui| {
                            field_row(
                                ui,
                                &mut flags,
                                lang,
                                Message::MaterialNormalStrength,
                                &mut editing.normal_strength,
                                0.0..=MAX_NORMAL_STRENGTH,
                                "",
                            );
                        },
                    );
                }
            }
            ui.add_space(theme::STEP);
            if ui.checkbox(&mut editing.coat, Message::MaterialCoat.text(lang)).changed() {
                flags.switched(ui);
            }
            if editing.coat {
                egui::Grid::new("material.coat").num_columns(2).spacing([theme::STEP * 3.0, theme::STEP]).show(
                    ui,
                    |ui| {
                        field_row(ui, &mut flags, lang, Message::MaterialWeight, &mut editing.weight, 0.0..=1.0, "");
                        field_row(ui, &mut flags, lang, Message::MaterialGloss, &mut editing.gloss, 0.0..=100.0, "%");
                        field_row(
                            ui,
                            &mut flags,
                            lang,
                            Message::MaterialCoatIor,
                            &mut editing.coat_ior,
                            1.0..=MAX_IOR,
                            "",
                        );
                        ui.label(Message::MaterialCoatTint.text(lang));
                        ui.horizontal(|ui| {
                            for channel in &mut editing.coat_tint {
                                if number(ui, channel, 0.0..=1.0, "").changed() {
                                    flags.typed(ui);
                                }
                            }
                        });
                        ui.end_row();
                    },
                );
            }
            if let Some(notice) = window.notice.as_deref() {
                ui.add_space(theme::STEP);
                ui.label(RichText::new(notice).color(theme::danger(ui)));
            }
        });
    });
    window.absorbed(flags);
    window.editing = Some(editing);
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
    ui.label(name.text(lang));
    ui.horizontal(|ui| {
        if number(ui, value, range, unit).changed() {
            flags.typed(ui);
        }
    });
    ui.end_row();
}

/// One labelled physical-size row in millimetres, with a fractional part allowed.
fn length_row(ui: &mut Ui, flags: &mut Flags, lang: Lang, name: Message, value: &mut f64, range: RangeInclusive<f64>) {
    ui.label(name.text(lang));
    ui.horizontal(|ui| {
        let field = Scrub::new(value).decimals(1).speed(1.0).range(range).width(FIELD_WIDTH).unit("mm");
        if ui.add(field).changed() {
            flags.typed(ui);
        }
    });
    ui.end_row();
}

/// The caption over the preview and its Reset view button.
fn preview_caption(ui: &mut Ui, lang: Lang, window: &mut MaterialWindow) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(Message::MaterialsPreview.text(lang)).small().color(theme::text_dim(ui)))
            .on_hover_text(Message::MaterialsPreviewHint.text(lang));
        let can_reset = !window.view.is_default();
        let reset = ui.add_enabled(can_reset, egui::Button::new(Message::MaterialPreviewResetView.text(lang)));
        let reset = crate::icons::hinted(reset, Message::MaterialPreviewResetViewHint.text(lang), can_reset);
        if reset.clicked() {
            window.view = PreviewView::default();
        }
    });
}

/// One number of the record: the one scrubbing field, with its unit outside the box.
fn number(ui: &mut Ui, value: &mut f32, range: RangeInclusive<f32>, unit: &str) -> Response {
    let mut field = Scrub::new(value).decimals(2).speed(0.01).range(range).width(FIELD_WIDTH);
    if !unit.is_empty() {
        field = field.unit(unit);
    }
    ui.add(field)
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
    let (rect, response) = ui.allocate_exact_size(SWATCH, Sense::click_and_drag());
    if render.is_some() {
        if response.dragged() {
            window.view.orbit(response.drag_delta());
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
    let across = SWATCH_MM / (editing.tile_width_mm as f32).max(1.0);
    let down = SWATCH_MM * SWATCH.y / SWATCH.x / (editing.tile_height_mm as f32).max(1.0);
    let corners = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
    let tile = [pos2(0.0, 0.0), pos2(across, 0.0), pos2(across, down), pos2(0.0, down)];
    let start = usize::from((4 - editing.turns % 4) % 4);
    let mut mesh = egui::Mesh::with_texture(picture.id());
    for (index, corner) in corners.into_iter().enumerate() {
        mesh.vertices.push(egui::epaint::Vertex {
            pos: corner,
            uv: tile[(index + start) % 4],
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
    sheen: f32,
    sheen_roughness: f32,
    sheen_tint: [f32; 3],
    bump: f32,
    decor: bool,
    picture: String,
    tile_width_mm: f64,
    tile_height_mm: f64,
    offset_x_mm: f64,
    offset_y_mm: f64,
    turns: u8,
    projection: DecorProjection,
    fibre: FibreAxis,
    /// The record's default texture direction, kept through an edit though the window draws no
    /// field for it yet, so an edit of another channel never erases it (X160).
    direction: Option<DecorDirection>,
    normal_picture: String,
    normal_strength: f32,
    coat: bool,
    weight: f32,
    gloss: f32,
    coat_ior: f32,
    coat_tint: [f32; 3],
}

impl Editing {
    fn new(id: MaterialId, lang: Lang) -> Self {
        Self {
            id,
            fresh: true,
            editable: true,
            name: Message::MaterialDefaultName.with(lang, [id.get()]),
            group: String::new(),
            base: true,
            colour: [0.6, 0.6, 0.6],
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
            emission: [0.0; 3],
            emission_strength: 0.0,
            sheen: 0.0,
            sheen_roughness: 0.5,
            sheen_tint: [1.0; 3],
            bump: 0.0,
            decor: false,
            picture: String::new(),
            tile_width_mm: f64::from(DEFAULT_COVERS_MM),
            tile_height_mm: f64::from(DEFAULT_COVERS_MM),
            offset_x_mm: 0.0,
            offset_y_mm: 0.0,
            turns: 0,
            projection: DecorProjection::Planar,
            fibre: FibreAxis::Width,
            direction: None,
            normal_picture: String::new(),
            normal_strength: 1.0,
            coat: false,
            weight: 1.0,
            gloss: 70.0,
            coat_ior: Coat::IOR,
            coat_tint: [1.0; 3],
        }
    }

    fn of(record: &Material, editable: bool) -> Self {
        let base = record.base();
        let decor = base.and_then(Base::decor);
        let normal = base.and_then(Base::normal_map);
        let noise = base.and_then(Base::roughness_noise);
        let coat = record.coat();
        let mm = |length: Length| length.millimetres_f64();
        Self {
            id: record.id(),
            fresh: false,
            editable,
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
            emission: base.map_or([0.0; 3], Base::emission),
            emission_strength: base.map_or(0.0, Base::emission_strength),
            sheen: base.map_or(0.0, Base::sheen),
            sheen_roughness: base.map_or(0.5, Base::sheen_roughness),
            sheen_tint: base.map_or([1.0; 3], Base::sheen_tint),
            bump: base.map_or(0.0, Base::bump),
            decor: decor.is_some(),
            picture: decor.map_or_else(String::new, |decor| decor.picture().to_owned()),
            tile_width_mm: decor.map_or(f64::from(DEFAULT_COVERS_MM), |decor| mm(decor.width())),
            tile_height_mm: decor.map_or(f64::from(DEFAULT_COVERS_MM), |decor| mm(decor.height())),
            offset_x_mm: decor.map_or(0.0, |decor| mm(decor.offset()[0])),
            offset_y_mm: decor.map_or(0.0, |decor| mm(decor.offset()[1])),
            turns: decor.map_or(0, |decor| decor.turns().get()),
            projection: decor.map_or(DecorProjection::Planar, Decor::projection),
            fibre: decor.map_or(FibreAxis::Width, Decor::fibre),
            direction: decor.and_then(Decor::direction),
            normal_picture: normal.map_or_else(String::new, |normal| normal.picture().to_owned()),
            normal_strength: normal.map_or(1.0, |normal| normal.strength()),
            coat: coat.is_some(),
            weight: coat.map_or(1.0, Coat::weight),
            gloss: coat.map_or(70.0, Coat::gloss),
            coat_ior: coat.map_or(Coat::IOR, Coat::ior),
            coat_tint: coat.map_or([1.0; 3], Coat::tint),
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
                    let turns = Turns::new(self.turns).ok_or(MaterialError::Turns { turns: self.turns })?;
                    let decor =
                        Decor::mapped(picture, width, height, offset, turns, self.projection)?.with_fibre(self.fibre);
                    Some(match self.direction {
                        Some(direction) => decor.with_direction(direction),
                        None => decor,
                    })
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
            .with_bump(self.bump)?;
            if self.roughness_noise {
                let scale = length_of_millimetres(self.roughness_scale_mm)
                    .ok_or(MaterialError::Covers { covers: Length::ZERO })?;
                built = built.with_roughness_noise(self.roughness_pattern, self.roughness_strength, scale)?;
            }
            if !self.normal_picture.trim().is_empty() {
                built = built.with_normal_map(self.normal_picture.clone(), self.normal_strength)?;
            }
            Some(built)
        } else {
            None
        };
        let coat = if self.coat {
            Some(Coat::new(self.weight, self.gloss, self.coat_ior)?.with_tint(self.coat_tint)?)
        } else {
            None
        };
        let material = Material::new(self.id, self.name.clone(), base, coat)?;
        material.with_group(self.group.clone())
    }
}

/// The decor section's tile, offset, projection, turn and fibre fields.
fn decor_fields(ui: &mut Ui, flags: &mut Flags, lang: Lang, editing: &mut Editing) {
    egui::Grid::new("material.decor").num_columns(2).spacing([theme::STEP * 3.0, theme::STEP]).show(ui, |ui| {
        length_row(ui, flags, lang, Message::MaterialCovers, &mut editing.tile_width_mm, 1.0..=10_000.0);
        length_row(ui, flags, lang, Message::MaterialTileHeight, &mut editing.tile_height_mm, 1.0..=10_000.0);
        length_row(ui, flags, lang, Message::MaterialOffsetX, &mut editing.offset_x_mm, -10_000.0..=10_000.0);
        length_row(ui, flags, lang, Message::MaterialOffsetY, &mut editing.offset_y_mm, -10_000.0..=10_000.0);
        ui.label(Message::MaterialProjection.text(lang));
        ui.horizontal(|ui| {
            for (label, projection) in [
                (Message::MaterialProjectionPlanar, DecorProjection::Planar),
                (Message::MaterialProjectionBox, DecorProjection::Box),
            ] {
                if ui.selectable_label(editing.projection == projection, label.text(lang)).clicked() {
                    editing.projection = projection;
                    flags.switched(ui);
                }
            }
        });
        ui.end_row();
        ui.label(Message::MaterialTurns.text(lang));
        ui.horizontal(|ui| {
            for quarter in 0..4u8 {
                let label = Message::MaterialTurn.with(lang, [u32::from(quarter) * 90]);
                if ui.radio_value(&mut editing.turns, quarter, label).changed() {
                    flags.switched(ui);
                }
            }
        });
        ui.end_row();
        ui.label(Message::MaterialFibre.text(lang)).on_hover_text(Message::MaterialFibreHint.text(lang));
        ui.horizontal(|ui| {
            for (label, fibre) in
                [(Message::MaterialFibreWidth, FibreAxis::Width), (Message::MaterialFibreHeight, FibreAxis::Height)]
            {
                if ui.selectable_label(editing.fibre == fibre, label.text(lang)).clicked() {
                    editing.fibre = fibre;
                    flags.switched(ui);
                }
            }
        });
        ui.end_row();
    });
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use materials::Library;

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
                    show(ctx, &mut window, &library, &Use::default(), None).is_none(),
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
                let _ = show(ctx, window, library, &Use::default(), None);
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
                let _ = show(ctx, window, library, &Use::default(), None);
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
                act = show(ctx, window, library, &Use::default(), None);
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
        assert_eq!(fields.turns, Turns::ACROSS.get());
        assert_eq!(fields.fibre, FibreAxis::Height);
        let rebuilt = fields.record().expect("the fields describe the record they came from");
        assert_eq!(rebuilt, record, "a record the window opened and wrote back is the same record");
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
        fields.turns = 1;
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
        assert_eq!(decor.turns(), Turns::ACROSS);
        assert_eq!(decor.fibre(), FibreAxis::Height);
        let coat = record.coat().expect("a coat");
        assert!((coat.ior() - 1.62).abs() < 1.0e-6, "the coat keeps its fraction: {}", coat.ior());
        assert_eq!(coat.tint(), [0.9, 0.8, 0.7]);
        let normal = base.normal_map().expect("a normal map");
        assert_eq!(normal.picture(), "textures/normal.png");
        assert!((normal.strength() - 0.85).abs() < 1.0e-6);
        let rebuilt = Editing::of(&record, true);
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
        let library = Catalog::from(Library::new([record]).expect("one record"));
        let mut window = MaterialWindow::new();
        window.open();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(900.0, 700.0));
        let mut texts = Vec::new();
        for _ in 0..2 {
            let output = context.run_pass(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
                assert!(
                    show(ctx, &mut window, &library, &Use::default(), None).is_none(),
                    "a fresh draw writes nothing"
                );
            });
            texts = drawn_texts(&output.shapes);
            output.drop_without_applying_deltas();
        }
        assert_eq!(window.editing(), Some(id(1)), "the window opens on the library's record");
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
        assert!(texts.iter().any(|text| text == "Along picture width"), "{texts:?}");
        assert!(texts.iter().any(|text| text == "Along picture height"), "{texts:?}");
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
        assert_eq!(PreviewView::default().distance, 1.0);
        assert!(PreviewView::default().is_default());
    }

    #[test]
    fn the_list_groups_records_by_folder_and_folds_them() {
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        context.all_styles_mut(|style| style.animation_time = 0.0);
        let oak = material_with_group();
        let gold = Material::of_base(id(2), "Gold", Base::matte([1.0, 0.766, 0.336]).expect("a metal"))
            .expect("a record")
            .with_group("Metal")
            .expect("a group");
        let library = Catalog::from(Library::new([oak, gold]).expect("two records"));
        let mut window = MaterialWindow::new();
        window.open();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1200.0, 900.0));
        let mut texts = Vec::new();
        for _ in 0..2 {
            let output = context.run_pass(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
                let _ = show(ctx, &mut window, &library, &Use::default(), None);
            });
            texts = drawn_texts(&output.shapes);
            output.drop_without_applying_deltas();
        }
        assert!(texts.iter().any(|text| text.contains("Wood")), "the Wood folder is drawn: {texts:?}");
        assert!(texts.iter().any(|text| text.contains("Metal")), "the Metal folder is drawn: {texts:?}");
        assert!(texts.iter().any(|text| text == "Oak") && texts.iter().any(|text| text == "Gold"));

        assert!(click_window_text(&context, &mut window, &library, "Gold").is_none(), "picking a row writes nothing");
        let header = texts.iter().find(|text| text.as_str() == "Wood (1)").cloned().expect("the Wood folder header");
        let act = click_window_text(&context, &mut window, &library, &header);
        assert!(act.is_none(), "folding a folder writes nothing");
        for _ in 0..2 {
            let output = context.run_pass(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
                let _ = show(ctx, &mut window, &library, &Use::default(), None);
            });
            texts = drawn_texts(&output.shapes);
            output.drop_without_applying_deltas();
        }
        assert!(!texts.iter().any(|text| text == "Oak"), "the folded Wood folder hides its record: {texts:?}");
        assert!(texts.iter().any(|text| text == "Gold"), "the other folder stays open");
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
                let _ = show(ctx, &mut window, &library, &Use::default(), None);
            });
            output.drop_without_applying_deltas();
        }
        assert!(
            window.thumbnail_textures.contains_key(&(record.id().get(), "textures/oak.png".to_owned())),
            "the list uploaded the offered decor picture for its chip"
        );
    }

    #[test]
    fn the_swatch_shows_a_linear_albedo_in_the_gamma_space_the_chrome_paints() {
        assert_eq!(ink([0.0, 0.0, 0.0]), Color32::BLACK);
        assert_eq!(ink([1.0, 1.0, 1.0]), Color32::WHITE);
        let mid = ink([0.215_86, 0.215_86, 0.215_86]);
        assert_eq!(mid.r(), 128, "linear 0.216 is the middle of the eight-bit scale, not 55");
    }
}
