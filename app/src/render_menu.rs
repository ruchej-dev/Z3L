//! The Render menu: the two doors to the render place beside the File menu.
//!
//! The shell's cluster once carried a permanent **Render** button at the far right of the window,
//! among the settings, assistant and panel switches. Those belong to the window; rendering belongs
//! to the scene in front, and a person looking for it looks with the other scene commands at the
//! top left — the place Blender's Render menu and 3ds Max's Rendering menu hold (U167). The menu
//! carries the one-key render and the plain way into the place without starting a run.
//!
//! It returns one [`RenderMenuAction`] and touches nothing: the shell opens the place, starts the
//! run and gives the keyboard the same act through [`ui::inventory::RENDER_IMAGE`].

use eframe::egui::{self, Ui};
use text::{Lang, Message};

/// What the Render menu asked the shell to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RenderMenuAction {
    /// Open the render place and render the scene in front at once (F12).
    Image,
    /// Open the render place without starting a run.
    Place,
    /// Open the material window: the records the render draws with.
    Materials,
}

/// Draws the Render menu button on the header row and returns what the person pressed.
pub(crate) fn show(ui: &mut Ui, lang: Lang) -> Option<RenderMenuAction> {
    let mut action = None;
    let button = egui::Button::new(Message::Render.text(lang))
        .min_size(egui::vec2(crate::theme::HEADER_TEXT_WIDTH, crate::theme::HEADER_CONTROL_HEIGHT));
    egui::containers::menu::MenuButton::from_button(button).ui(ui, |ui| {
        let image =
            ui.button(Message::RenderMenuImage.text(lang)).on_hover_text(Message::RenderMenuImageHint.text(lang));
        if image.clicked() {
            ui.close();
            action = Some(RenderMenuAction::Image);
        }
        let place =
            ui.button(Message::RenderMenuPlace.text(lang)).on_hover_text(Message::RenderMenuPlaceHint.text(lang));
        if place.clicked() {
            ui.close();
            action = Some(RenderMenuAction::Place);
        }
        ui.separator();
        let materials =
            ui.button(Message::MaterialsOpen.text(lang)).on_hover_text(Message::MaterialsOpenHint.text(lang));
        if materials.clicked() {
            ui.close();
            action = Some(RenderMenuAction::Materials);
        }
    });
    action
}
