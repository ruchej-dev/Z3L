//! The fastener configuration of the shared item picker (U259).
//!
//! A fastener line's parameter card chooses its record in the one catalogue browser of
//! [`crate::item_picker`]: the fastener kind on the left, search and the directory's fastener rows
//! in the middle, and the record's name, id, kind and properties on the right. This module keeps
//! the panel the browser chooses for and the `FastenerSource` it reads; it writes nothing itself.
//! The card updates its draft with the picked record and its existing Apply writes the one
//! command, so Escape closes the browser with no revision moved (ADR 0419).

use catalog::Catalogue;
use egui::{Context, Rect};
use model::{Id, ItemId};

#[cfg(test)]
use crate::item_picker::PickerRow;
use crate::item_picker::{FastenerSource, ItemPicker};

/// The fastener picker's view state: the shared picker plus the panel it chooses for. It lives in
/// the panel card and never in the session or the document.
#[derive(Debug, Default)]
pub(crate) struct FastenPicker {
    picker: ItemPicker,
    source: FastenerSource,
    panel: Option<Id>,
}

impl FastenPicker {
    /// Opens the picker for `panel`, starting on the current record when there is one.
    pub(crate) fn open(&mut self, panel: Id, current: Option<ItemId>) {
        self.picker.open(current);
        self.source = FastenerSource::default();
        self.panel = Some(panel);
    }

    /// Sets the name the title names while the picker is open.
    pub(crate) fn set_target(&mut self, target: Option<String>) {
        self.picker.set_target(target);
    }

    /// Closes the picker without choosing anything.
    pub(crate) fn close(&mut self) {
        self.picker.close();
        self.source = FastenerSource::default();
        self.panel = None;
    }

    /// Whether the picker is up.
    pub(crate) const fn is_open(&self) -> bool {
        self.picker.is_open()
    }

    /// The panel the picker chooses for, while it is up.
    pub(crate) const fn panel(&self) -> Option<Id> {
        self.panel
    }

    /// The rectangle the picker covered on the last frame it drew, for `Chrome::covers`.
    pub(crate) const fn rect(&self) -> Option<Rect> {
        self.picker.rect()
    }

    /// The rows the last rebuild produced, for a test that reads what search left.
    #[cfg(test)]
    pub(crate) fn rows(&self) -> &[PickerRow] {
        self.picker.rows()
    }

    /// Draws the fastener picker over `scene` and answers the panel and record a person picked.
    pub(crate) fn show(&mut self, ctx: &Context, catalogue: &Catalogue, scene: Rect) -> Option<(Id, ItemId)> {
        let chosen = self.picker.show(ctx, catalogue, scene, &mut self.source)?;
        let panel = self.panel?;
        Some((panel, chosen))
    }
}
