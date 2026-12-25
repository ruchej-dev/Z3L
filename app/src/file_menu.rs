//! The File menu and the destructive question a close or a delete asks.
//!
//! The menu is a view over one piece of the document's shell state — the path the scene came from —
//! plus the pick it asks the shell for. It never touches the document or the filesystem itself; it
//! returns a [`FileAction`] and the application performs it through the scene store. A path is never
//! typed: *Open* and *Save as* return the [`Order`] the shell hands the system's own file manager
//! (ADR 0182), and the header, the Home surface and `Ctrl+S` all reach it through the same command.
//!
//! Opening and *New* both mean "a new tab" (U45), so the menu never discards a scene and never has
//! to ask: the questions left are a tab close with unsaved changes, a quit with them, and a Delete
//! over more than one node, which [`Confirm`] draws for the shell because all three belong to the
//! window and not to one document (ADR 0112).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use eframe::egui;
use eframe::egui::{Id, Modal, Ui};
use export::MeshFormat;
use project::EXTENSION;
use text::{Lang, Message};

use crate::file_picker::{Order, PickMode, folder_of};

/// One file operation the user asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FileAction {
    /// Open a new, empty scene in a new tab.
    New,
    /// Read the scene at this path.
    Open(PathBuf),
    /// Read a supplier's model into the active scene, as mesh objects.
    Import(PathBuf),
    /// Read a K3-Mebel project into the active scene, as the project's own objects.
    ImportProject(PathBuf),
    /// Read a Basis-Mebelshchik document — a product, a fitting or a fragment — the same way.
    ImportBasis(PathBuf),
    /// Write the current scene to this path.
    Save(PathBuf),
    /// Open the mesh-export dialog for the active scene (K33).
    ExportMesh,
    /// Ask the system file manager for a path (ADR 0182).
    Pick(Order),
    /// Close the active tab, asking first when its scene has unsaved changes.
    Close,
    /// Quit the application, asking once when any open scene has unsaved changes.
    Quit,
}

/// What a File menu entry means before it becomes an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuCommand {
    New,
    Open,
    /// Read a supplier's model into the scene in front of the person.
    ImportModel,
    /// Read a K3-Mebel project into the scene in front of the person.
    ImportProject,
    /// Read a Basis-Mebelshchik document — a product, a fitting or a fragment — the same way.
    ImportBasis,
    Save,
    SaveAs,
    /// Write what the viewport draws as a PNG beside the scene's other files.
    SaveViewportPicture,
    /// Open the mesh-export dialog.
    ExportMesh,
    Close,
    Quit,
}

/// What a destructive question was answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    /// Perform the gesture the question names.
    Proceed,
    /// Leave everything as it is.
    Cancel,
}

/// Which geometry a mesh export writes (owner answer, K32 note).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MeshScope {
    /// Every solid body of the active scene.
    Scene,
    /// Only the current selection's nodes and their subtrees.
    Selection,
}

/// The scope and format options chosen in the mesh-export dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MeshExportChoice {
    /// What geometry is exported.
    pub scope: MeshScope,
    /// Which container is written.
    pub format: MeshFormat,
}

/// What the mesh-export dialog did this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MeshDialogOutcome {
    /// The dialog is still open.
    Open,
    /// The person cancelled or pressed Escape.
    Closed,
    /// The person asked to export with these choices.
    Export(MeshExportChoice),
}

/// The open mesh-export dialog: its tab, scope and format choices, never document data.
#[derive(Clone, Debug)]
pub(crate) struct MeshExportDialog {
    /// The scene the dialog was opened over.
    pub(crate) tab: crate::tabs::TabId,
    /// The chosen scope, initially Selection when the scene has a selection.
    pub(crate) scope: MeshScope,
    /// The chosen container, initially GLB.
    pub(crate) format: MeshFormat,
}

impl MeshExportDialog {
    /// Opens the dialog with the owner's defaults: Selection when something is selected, else Scene,
    /// and GLB as the container.
    pub(crate) fn new(tab: crate::tabs::TabId, has_selection: bool) -> Self {
        Self {
            tab,
            scope: if has_selection { MeshScope::Selection } else { MeshScope::Scene },
            format: MeshFormat::Glb,
        }
    }

    /// Draws the modal and returns what the person chose this frame.
    pub(crate) fn show(&mut self, ctx: &egui::Context, has_selection: bool) -> MeshDialogOutcome {
        let lang = ui::language(ctx);
        if !has_selection && self.scope == MeshScope::Selection {
            self.scope = MeshScope::Scene;
        }
        let mut outcome = None;
        let shown = Modal::new(Id::unique("mesh-export-dialog")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading(Message::ExportMeshTitle.text(lang));
            ui.label(Message::ExportMeshScope.text(lang));
            ui.radio_value(&mut self.scope, MeshScope::Scene, Message::ExportMeshScopeScene.text(lang));
            let selection = ui.add_enabled(
                has_selection,
                egui::RadioButton::new(
                    self.scope == MeshScope::Selection,
                    Message::ExportMeshScopeSelection.text(lang),
                ),
            );
            if selection.clicked() {
                self.scope = MeshScope::Selection;
            }
            if !has_selection {
                ui.label(Message::ExportMeshScopeSelectionHint.text(lang));
            }
            ui.add_space(6.0);
            ui.label(Message::ExportMeshFormat.text(lang));
            ui.radio_value(&mut self.format, MeshFormat::Glb, Message::ExportMeshFormatGlb.text(lang));
            ui.radio_value(&mut self.format, MeshFormat::Stl, Message::ExportMeshFormatStl.text(lang));
            ui.separator();
            ui.horizontal(|ui| {
                let cancel = ui.button(Message::Cancel.text(lang));
                ui::targets::register(
                    ctx,
                    ui::Target::new(
                        "ui.dialog.export_mesh.cancel",
                        Message::Cancel.text(lang),
                        ui::TargetKind::Control,
                    )
                    .rect(cancel.rect.is_positive().then_some(cancel.rect)),
                );
                if cancel.clicked() {
                    outcome = Some(MeshDialogOutcome::Closed);
                }
                let export = ui.button(Message::ExportMeshAction.text(lang));
                ui::targets::register(
                    ctx,
                    ui::Target::new(
                        "ui.dialog.export_mesh.export",
                        Message::ExportMeshAction.text(lang),
                        ui::TargetKind::Control,
                    )
                    .rect(export.rect.is_positive().then_some(export.rect)),
                );
                if export.clicked() {
                    outcome =
                        Some(MeshDialogOutcome::Export(MeshExportChoice { scope: self.scope, format: self.format }));
                }
            });
        });
        let rect = shown.response.rect;
        ui::targets::register(
            ctx,
            ui::Target::new("ui.dialog.export_mesh", Message::ExportMeshTitle.text(lang), ui::TargetKind::Dialog)
                .rect(rect.is_positive().then_some(rect)),
        );
        if outcome.is_none() && ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            outcome = Some(MeshDialogOutcome::Closed);
        }
        outcome.unwrap_or(MeshDialogOutcome::Open)
    }
}

/// A destructive gesture waiting for the user to confirm it.
///
/// The shell owns one of these while the question is up: it names a tab, the window or a selection,
/// so it outlives the document it names, and switching tabs must not lose it. The three gestures
/// that lose work ask through it — closing a tab, quitting the window and deleting more than one
/// node (ADR 0112) — so the window draws one question and not three.
#[derive(Clone, Debug)]
pub(crate) struct Confirm {
    /// The question, already built from what it is about.
    title: String,
    /// One sentence naming what is lost.
    body: String,
    /// The label of the button that performs the gesture.
    proceed: String,
}

impl Confirm {
    /// Asks about the scene `title` names, the way the tab row shows it.
    pub(crate) fn tab(title: impl Into<String>, lang: Lang) -> Self {
        Self {
            title: Message::CloseTitle.with(lang, [title.into()]),
            body: Message::CloseBody.text(lang).to_owned(),
            proceed: Message::DiscardAndClose.text(lang).to_owned(),
        }
    }

    /// Asks about the whole window, when `unsaved` open scenes would go with it.
    pub(crate) fn quit(unsaved: usize, lang: Lang) -> Self {
        let body = if unsaved == 1 {
            Message::QuitOneBody.text(lang).to_owned()
        } else {
            Message::counted(unsaved, Message::QuitManyOne, Message::QuitManyFew, Message::QuitManyMany).text(lang)
        };
        Self {
            title: Message::QuitTitle.with(lang, [crate::theme::PRODUCT_NAME]),
            body,
            proceed: Message::DiscardAndQuit.text(lang).to_owned(),
        }
    }

    /// Asks before removing `count` selected nodes in one step.
    ///
    /// The count is the question's subject, so the answer cannot be mistaken for a single row: the
    /// body says that undo is one step too (ADR 0112).
    pub(crate) fn delete(count: usize, lang: Lang) -> Self {
        Self {
            title: Message::counted(
                count,
                Message::DeleteNodesTitleOne,
                Message::DeleteNodesTitleFew,
                Message::DeleteNodesTitleMany,
            )
            .text(lang),
            body: Message::DeleteNodesBody.text(lang).to_owned(),
            proceed: Message::CmdDelete.text(lang).to_owned(),
        }
    }

    /// Asks before replacing an existing export file at `path`.
    pub(crate) fn overwrite(path: &Path, lang: Lang) -> Self {
        Self {
            title: Message::ExportMeshOverwriteTitle.text(lang).to_owned(),
            body: Message::ExportMeshOverwriteBody.with(lang, [path.display()]),
            proceed: Message::ExportMeshOverwriteProceed.text(lang).to_owned(),
        }
    }

    /// Draws the question and returns the answer the user picked, if any.
    ///
    /// Escape is the second *Cancel*: a question that owns the keys for the frame it is up has to
    /// answer the way out, or a person who pressed a destructive key feels trapped (ADR 0112).
    pub(crate) fn show(&self, ctx: &egui::Context) -> Option<Answer> {
        let lang = ui::language(ctx);
        let mut answer = None;
        let shown = Modal::new(Id::unique("scene-confirm")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading(&self.title);
            ui.label(&self.body);
            ui.separator();
            ui.horizontal(|ui| {
                let proceed = ui.button(&self.proceed);
                ui::targets::register(
                    ctx,
                    ui::Target::new("ui.dialog.confirm.proceed", &self.proceed, ui::TargetKind::Control)
                        .command("ui.confirm.proceed")
                        .rect(proceed.rect.is_positive().then_some(proceed.rect)),
                );
                if proceed.clicked() {
                    answer = Some(Answer::Proceed);
                }
                let cancel = ui.button(Message::Cancel.text(lang));
                ui::targets::register(
                    ctx,
                    ui::Target::new("ui.dialog.confirm.cancel", Message::Cancel.text(lang), ui::TargetKind::Control)
                        .rect(cancel.rect.is_positive().then_some(cancel.rect)),
                );
                if cancel.clicked() {
                    answer = Some(Answer::Cancel);
                }
            });
        });
        let rect = shown.response.rect;
        ui::targets::register(
            ctx,
            ui::Target::new(
                "ui.dialog.confirm",
                Message::UiSurfaceDialog.text(ui::language(ctx)),
                ui::TargetKind::Dialog,
            )
            .value(&self.title)
            .rect(rect.is_positive().then_some(rect)),
        );
        if answer.is_none() && ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            answer = Some(Answer::Cancel);
        }
        answer
    }
}

/// The File menu and the file the scene came from.
#[derive(Debug, Default)]
pub(crate) struct FileMenu {
    current: Option<PathBuf>,
}

impl FileMenu {
    /// Creates a menu with no current file.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Records the file the scene was last opened from or saved to.
    pub(crate) fn set_path(&mut self, path: Option<PathBuf>) {
        self.current = path;
    }

    /// Draws the File menu button on an existing row.
    ///
    /// The button is a plain menu: the header decides where it sits and draws its own dividers, so
    /// this function creates no panel of its own. *New* and *Open* open a tab, so neither of them
    /// discards the scene in front of the user and neither has to ask.
    pub(crate) fn show(&mut self, ui: &mut Ui) -> Option<FileAction> {
        let lang = ui::language(ui.ctx());
        let mut action = None;
        let button = egui::Button::new(Message::File.text(lang))
            .min_size(egui::vec2(crate::theme::HEADER_TEXT_WIDTH, crate::theme::HEADER_CONTROL_HEIGHT));
        egui::containers::menu::MenuButton::from_button(button).ui(ui, |ui| {
            if ui.button(Message::MenuNew.text(lang)).clicked() {
                ui.close();
                action = self.command(MenuCommand::New, lang);
            }
            if ui.button(Message::MenuOpen.text(lang)).clicked() {
                ui.close();
                action = self.command(MenuCommand::Open, lang);
            }
            // Import is split by what a file is: a 3D model is a supplier's part, a K3 project and a
            // Basis document are a whole product from the shop's other programs, and the three
            // readers answer different things. One row that guessed the kind from the bytes would
            // hide which one happened.
            ui.menu_button(Message::MenuImport.text(lang), |ui| {
                if ui.button(Message::MenuImportModel.text(lang)).clicked() {
                    ui.close();
                    action = self.command(MenuCommand::ImportModel, lang);
                }
                if ui.button(Message::MenuImportProject.text(lang)).clicked() {
                    ui.close();
                    action = self.command(MenuCommand::ImportProject, lang);
                }
                if ui.button(Message::MenuImportBasis.text(lang)).clicked() {
                    ui.close();
                    action = self.command(MenuCommand::ImportBasis, lang);
                }
            });
            ui.separator();
            if ui.button(Message::MenuSave.text(lang)).clicked() {
                ui.close();
                action = self.command(MenuCommand::Save, lang);
            }
            if ui.button(Message::MenuSaveAs.text(lang)).clicked() {
                ui.close();
                action = self.command(MenuCommand::SaveAs, lang);
            }
            if ui.button(Message::MenuSaveViewportPicture.text(lang)).clicked() {
                ui.close();
                action = self.command(MenuCommand::SaveViewportPicture, lang);
            }
            ui.menu_button(Message::MenuExport.text(lang), |ui| {
                if ui.button(Message::MenuExportMesh.text(lang)).clicked() {
                    ui.close();
                    action = self.command(MenuCommand::ExportMesh, lang);
                }
            });
            ui.separator();
            if ui.button(Message::MenuCloseTab.text(lang)).clicked() {
                ui.close();
                action = self.command(MenuCommand::Close, lang);
            }
            if ui.button(Message::MenuExit.text(lang)).clicked() {
                ui.close();
                action = self.command(MenuCommand::Quit, lang);
            }
        });
        action
    }

    /// The Save path of the header's save button.
    ///
    /// The header calls the same [`MenuCommand::Save`] the File menu does, so the two cannot drift
    /// into one saving silently and the other opening a picker.
    pub(crate) fn save(&mut self, lang: Lang) -> Option<FileAction> {
        self.command(MenuCommand::Save, lang)
    }

    /// Asks for the pick the Home surface's *Open* entry wants.
    ///
    /// Home has no menu of its own, so it asks for the same order the File menu builds.
    pub(crate) fn request_open(&mut self, lang: Lang) -> Option<FileAction> {
        self.command(MenuCommand::Open, lang)
    }

    /// The file the scene came from, if it has one.
    pub(crate) fn path(&self) -> Option<&Path> {
        self.current.as_deref()
    }

    /// The system-picker order for a mesh export of this scene's file name in `format`.
    ///
    /// The dialog starts where the document lives and offers the scene's stem with the chosen
    /// format's extension, or `scene` with it for a scene that was never saved.
    pub(crate) fn mesh_order(&self, format: MeshFormat, lang: Lang) -> Order {
        let current = self.current.as_deref();
        let name = match current.and_then(Path::file_stem) {
            Some(stem) => format!("{}.{}", stem.to_string_lossy(), format.extension()),
            None => format!("scene.{}", format.extension()),
        };
        Order {
            mode: match format {
                MeshFormat::Glb => PickMode::MeshGlb,
                MeshFormat::Stl => PickMode::MeshStl,
            },
            folder: folder_of(current),
            name: Some(name),
            lang,
        }
    }

    /// The bare file name the header's tab draws; the dirty marker is its own glyph there.
    pub(crate) fn file_name(&self, lang: Lang) -> String {
        self.current
            .as_deref()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .unwrap_or(Message::Untitled.text(lang))
            .to_owned()
    }

    /// Turns a menu entry into the action the shell performs.
    fn command(&mut self, command: MenuCommand, lang: Lang) -> Option<FileAction> {
        match command {
            MenuCommand::New => Some(FileAction::New),
            MenuCommand::Open => Some(FileAction::Pick(self.order(PickMode::Open, lang))),
            MenuCommand::ImportModel => Some(FileAction::Pick(self.order(PickMode::Model, lang))),
            MenuCommand::ImportProject => Some(FileAction::Pick(self.order(PickMode::Project, lang))),
            MenuCommand::ImportBasis => Some(FileAction::Pick(self.order(PickMode::Basis, lang))),
            // Saving over the file the scene came from is not a pick: the person already chose it.
            MenuCommand::Save => match &self.current {
                Some(path) => Some(FileAction::Save(path.clone())),
                None => Some(FileAction::Pick(self.order(PickMode::Save, lang))),
            },
            MenuCommand::SaveAs => Some(FileAction::Pick(self.order(PickMode::Save, lang))),
            MenuCommand::SaveViewportPicture => Some(FileAction::Pick(self.order(PickMode::ViewportImage, lang))),
            MenuCommand::ExportMesh => Some(FileAction::ExportMesh),
            // Both are window operations, not file operations: the shell closes the tab or the
            // window, and the unsaved-changes question belongs there because it names a tab.
            MenuCommand::Close => Some(FileAction::Close),
            MenuCommand::Quit => Some(FileAction::Quit),
        }
    }

    /// The order a pick gives the file manager: where it opens and what name it offers.
    ///
    /// A pick starts where the document lives, and a save offers the file's own name, so saving a
    /// scene as another keeps its spelling; a scene that was never saved offers `scene.z3l`.
    fn order(&self, mode: PickMode, lang: Lang) -> Order {
        let current = self.current.as_deref();
        let name = current.and_then(Path::file_name).map(|name| name.to_string_lossy().into_owned());
        Order {
            mode,
            folder: folder_of(current),
            name: match mode {
                PickMode::Open
                | PickMode::Prices
                | PickMode::Picture
                | PickMode::Model
                | PickMode::PreviewModel
                | PickMode::ChatImage
                | PickMode::CatalogueModel
                | PickMode::CatalogueSet
                | PickMode::MaterialLibrary
                | PickMode::MaterialPackageFolder
                | PickMode::MaterialArchiveSave
                | PickMode::MaterialArchiveImport
                | PickMode::Project
                | PickMode::Basis
                | PickMode::MeshGlb
                | PickMode::MeshStl => None,
                // The render place builds its own order: the image's name comes from the scene's.
                PickMode::Image | PickMode::ImagePath => {
                    Some(format!("render.{}", crate::file_picker::IMAGE_EXTENSION))
                }
                PickMode::Environment => None,
                // The viewport picture sits beside the scene that drew it, its own name so it does
                // not collide with the render place's picture of the same scene.
                PickMode::ViewportImage => Some(match current.and_then(Path::file_stem) {
                    Some(stem) => {
                        format!("{}-viewport.{}", stem.to_string_lossy(), crate::file_picker::IMAGE_EXTENSION)
                    }
                    None => format!("viewport.{}", crate::file_picker::IMAGE_EXTENSION),
                }),
                PickMode::Save => Some(name.unwrap_or_else(|| format!("scene.{EXTENSION}"))),
            },
            lang,
        }
    }
}

/// Top-level sections of a loaded scene that this build does not understand.
pub(crate) type PreservedSections = BTreeMap<String, serde_json::Value>;

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn the_import_row_asks_for_a_model_and_offers_no_name() {
        // H1: the row reads a supplier's model into the scene in front, so the dialog it raises is
        // the model one — its own title, its own filter and the two extensions a supplier ships.
        let mut menu = FileMenu::new();
        let asked = menu.command(MenuCommand::ImportModel, Lang::En).expect("the row asks for a path");
        let expected = Order { mode: PickMode::Model, folder: None, name: None, lang: Lang::En };
        assert_eq!(asked, FileAction::Pick(expected));
        let FileAction::Pick(order) = asked else {
            panic!("the row is a pick");
        };
        assert_eq!(order.extensions(), import::EXTENSIONS, "an STL and a binary glTF are both offered");
        assert_eq!(order.title(), Message::ImportModelTitle.text(Lang::En));
    }

    #[test]
    fn the_viewport_picture_row_asks_for_a_png_beside_the_scene() {
        // U180: the File menu's save row writes what the viewport shows as a PNG, named beside the
        // scene that drew it and never colliding with the render place's own picture.
        let mut menu = FileMenu::new();
        let unsaved = menu.command(MenuCommand::SaveViewportPicture, Lang::En).expect("the row asks for a path");
        let FileAction::Pick(order) = unsaved else {
            panic!("the row is a pick");
        };
        assert_eq!(order.mode, PickMode::ViewportImage);
        assert_eq!(order.name.as_deref(), Some("viewport.png"));
        assert_eq!(order.title(), Message::SaveImageAsTitle.text(Lang::En));
        assert_eq!(order.extensions(), &[crate::file_picker::IMAGE_EXTENSION]);

        menu.set_path(Some(PathBuf::from("/tmp/kitchen.z3l")));
        let FileAction::Pick(order) = menu.command(MenuCommand::SaveViewportPicture, Lang::En).expect("a path") else {
            panic!("the row is a pick");
        };
        assert_eq!(order.name.as_deref(), Some("kitchen-viewport.png"));
        assert_eq!(order.folder, Some(PathBuf::from("/tmp")));
    }

    #[test]
    fn the_project_row_asks_for_a_k3_project_and_offers_only_that_kind() {
        // The import is split by what a file is: a K3 project is a whole cabinet from the shop's
        // other program, so its dialog filters by that one extension and never offers a model.
        let mut menu = FileMenu::new();
        let asked = menu.command(MenuCommand::ImportProject, Lang::En).expect("the row asks for a path");
        let FileAction::Pick(order) = asked else {
            panic!("the row is a pick");
        };
        assert_eq!(order.mode, PickMode::Project);
        assert_eq!(order.extensions(), import::k3::EXTENSIONS);
        assert_eq!(order.title(), Message::ImportProjectTitle.text(Lang::En));
        assert_eq!(order.filter(), Message::ProjectFiles.text(Lang::En));
        assert_eq!(order.name, None, "a project is picked, never named by the editor");
    }

    #[test]
    fn the_basis_row_asks_for_a_basis_document_and_offers_its_three_kinds() {
        // A Basis document is a product, a fitting or a fragment, and the program writes all three in
        // one container: the row offers the three extensions together, because which one a file is
        // comes from what it holds and never from the name on disk (I3).
        let mut menu = FileMenu::new();
        let asked = menu.command(MenuCommand::ImportBasis, Lang::En).expect("the row asks for a path");
        let FileAction::Pick(order) = asked else {
            panic!("the row is a pick");
        };
        assert_eq!(order.mode, PickMode::Basis);
        assert_eq!(order.extensions(), import::basis::EXTENSIONS);
        assert_eq!(order.extensions(), &["b3d", "f3d", "fr3d"]);
        assert_eq!(order.title(), Message::ImportBasisTitle.text(Lang::En));
        assert_eq!(order.filter(), Message::BasisFiles.text(Lang::En));
        assert_eq!(order.name, None, "a document is picked, never named by the editor");
    }

    #[test]
    fn save_without_a_path_asks_the_file_manager_for_a_name() {
        // The scene was never saved, so the picker offers `scene.z3l` and there is no folder to
        // start in: the file manager's own last folder stands in (ADR 0182).
        let mut menu = FileMenu::new();
        let expected = Order { mode: PickMode::Save, folder: None, name: Some("scene.z3l".to_owned()), lang: Lang::En };
        assert_eq!(menu.command(MenuCommand::Save, Lang::En), Some(FileAction::Pick(expected)));
    }

    #[test]
    fn save_with_a_path_returns_it() {
        // Saving over the file the scene came from is no pick at all: the person already chose it.
        let mut menu = FileMenu::new();
        let path = PathBuf::from("/tmp/scene.z3l");
        menu.set_path(Some(path.clone()));
        assert_eq!(menu.command(MenuCommand::Save, Lang::En), Some(FileAction::Save(path)));
    }

    #[test]
    fn open_and_save_as_start_where_the_document_lives() {
        let mut menu = FileMenu::new();
        menu.set_path(Some(PathBuf::from("/tmp/scenes/cabinet.z3l")));
        let opened = menu.command(MenuCommand::Open, Lang::En).expect("the open order");
        assert_eq!(
            opened,
            FileAction::Pick(Order {
                mode: PickMode::Open,
                folder: Some(PathBuf::from("/tmp/scenes")),
                name: None,
                lang: Lang::En,
            }),
            "an open pick offers no name: the person picks an existing file"
        );
        let saved = menu.command(MenuCommand::SaveAs, Lang::En).expect("the save order");
        assert_eq!(
            saved,
            FileAction::Pick(Order {
                mode: PickMode::Save,
                folder: Some(PathBuf::from("/tmp/scenes")),
                name: Some("cabinet.z3l".to_owned()),
                lang: Lang::En,
            }),
            "save as starts in the document's folder and keeps its name"
        );
    }

    #[test]
    fn a_new_scene_opens_a_tab_without_asking() {
        // Opening a tab discards nothing, so neither New nor Open has a question to ask (U45); the
        // one question left is a tab close, which the shell draws through `Confirm`.
        let mut menu = FileMenu::new();
        menu.set_path(Some(PathBuf::from("/tmp/cabinet.z3l")));
        assert_eq!(menu.command(MenuCommand::New, Lang::En), Some(FileAction::New));
        assert_eq!(menu.save(Lang::En), Some(FileAction::Save(PathBuf::from("/tmp/cabinet.z3l"))));
    }

    #[test]
    fn the_close_question_names_the_tab_and_offers_both_answers() {
        // The question belongs to the shell, so this test only proves it is the document's name it
        // asks about and that both answers exist; the modal itself needs an egui pass.
        let question = Confirm::tab("cabinet.z3l", Lang::En);
        assert_eq!(question.title, "Close \u{201c}cabinet.z3l\u{201d}?");
        assert!(question.body.contains("unsaved changes"));
        assert_ne!(Answer::Proceed, Answer::Cancel, "cancel and confirm are different answers");
    }

    #[test]
    fn the_delete_question_counts_the_selection_and_names_undo() {
        // ADR 0112: the question is about the whole selection at once, so it says how many nodes go
        // and that one undo brings them back.
        let two = Confirm::delete(2, Lang::En);
        assert_eq!(two.title, "Delete 2 objects?");
        assert!(two.body.contains("Undo (Ctrl+Z)"), "the body says undo is one step: {}", two.body);
        assert_eq!(two.proceed, Message::CmdDelete.text(Lang::En), "the answer is the command's own word");
        assert_eq!(Confirm::delete(5, Lang::Ru).title, "Удалить 5 объектов?", "the Russian plural applies");
        assert_eq!(Confirm::delete(3, Lang::Ru).title, "Удалить 3 объекта?");
    }

    #[test]
    fn the_quit_question_counts_the_unsaved_scenes() {
        let one = Confirm::quit(1, Lang::En);
        assert_eq!(one.title, format!("Quit {}?", crate::theme::PRODUCT_NAME));
        assert!(one.body.contains("One open scene"), "one scene reads as a sentence, not as `1 scenes`: {}", one.body);
        let many = Confirm::quit(3, Lang::En);
        assert!(many.body.contains("3 open scenes"), "and a count reads as one: {}", many.body);
        assert_eq!(many.proceed, "Discard and quit");
    }

    #[test]
    fn the_menu_names_close_and_exit_after_the_file_entries() {
        // *Close tab* and *Exit* are window operations, so the menu reports them as actions the
        // shell performs rather than opening a dialog of its own (X32).
        let mut menu = FileMenu::new();
        assert_eq!(menu.command(MenuCommand::Close, Lang::En), Some(FileAction::Close));
        assert_eq!(menu.command(MenuCommand::Quit, Lang::En), Some(FileAction::Quit));
    }

    #[test]
    fn the_file_name_and_the_path_come_from_the_open_file() {
        let mut menu = FileMenu::new();
        assert_eq!(menu.file_name(Lang::En), "Untitled");
        assert_eq!(menu.path(), None);
        menu.set_path(Some(PathBuf::from("/tmp/cabinet.z3l")));
        assert_eq!(menu.file_name(Lang::En), "cabinet.z3l");
        assert_eq!(menu.path(), Some(Path::new("/tmp/cabinet.z3l")), "the path names the tab for a re-open");
        menu.set_path(None);
        assert_eq!(menu.file_name(Lang::En), "Untitled", "a new scene has no file to overwrite");
    }
    #[test]
    fn the_export_mesh_row_returns_the_dialog_action_and_mesh_order_offers_the_chosen_format() {
        // K33: File > Export > Mesh… is a shell action like Save viewport picture; the dialog is
        // opened by the shell, and its picker offers the document's stem with the chosen suffix.
        let mut menu = FileMenu::new();
        assert_eq!(menu.command(MenuCommand::ExportMesh, Lang::En), Some(FileAction::ExportMesh));

        let unsaved_glb = menu.mesh_order(MeshFormat::Glb, Lang::En);
        assert_eq!(unsaved_glb.mode, PickMode::MeshGlb);
        assert_eq!(unsaved_glb.name.as_deref(), Some("scene.glb"));
        assert_eq!(unsaved_glb.folder, None);

        menu.set_path(Some(PathBuf::from("/tmp/kitchen/cabinet.z3l")));
        let stl = menu.mesh_order(MeshFormat::Stl, Lang::Ru);
        assert_eq!(stl.mode, PickMode::MeshStl);
        assert_eq!(stl.name.as_deref(), Some("cabinet.stl"));
        assert_eq!(stl.folder, Some(PathBuf::from("/tmp/kitchen")));
        assert_eq!(stl.lang, Lang::Ru);
    }

    #[test]
    fn the_overwrite_question_names_the_file_and_offers_replace() {
        let question = Confirm::overwrite(Path::new("/tmp/kitchen/cabinet.glb"), Lang::En);
        assert_eq!(question.title, "Replace existing file?");
        assert!(question.body.contains("/tmp/kitchen/cabinet.glb"), "{}", question.body);
        assert!(question.body.contains("overwrites"), "{}", question.body);
        assert_eq!(question.proceed, "Replace");
        let ru = Confirm::overwrite(Path::new("/tmp/a.stl"), Lang::Ru);
        assert_eq!(ru.proceed, "Заменить");
    }
}
