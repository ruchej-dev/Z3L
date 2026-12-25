//! The cutter configuration of the shared item picker (U260).
//!
//! A milling follows the panel's outline with one router bit from the park, so its cutter row opens
//! the one catalogue browser of [`crate::item_picker`] narrowed to [`catalog::ToolClass::Router`]:
//! the class family on the left, search and the diameter/cutting-length filters in the middle with
//! the park's bits under them, and the highlighted bit's class, diameter and cutting length on the
//! right. This module keeps the panel and the milling record the browser chooses for; it writes
//! nothing itself. The panel card turns the picked bit into `panel.machining.update` keeping the
//! record's depth and offset, and Escape closes the browser with no revision moved (ADR 0419).

use catalog::{Catalogue, ToolClass};
use egui::{Context, Rect};
use model::{Id, ItemId, MachiningId};

use crate::item_picker::{ItemPicker, ToolSource};
#[cfg(test)]
use crate::item_picker::{PickerRow, ToolFilter};

/// The open milling row the cutter browser chooses for, taken from the machining section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CutterOpen {
    /// The panel whose milling record takes the picked cutter.
    pub panel: Id,
    /// The milling record the picked cutter replaces.
    pub machining: MachiningId,
    /// The cutter the record carries now.
    pub current: ItemId,
}

/// The cutter picker's view state: the shared picker plus the milling record it chooses for. It
/// lives in the panel card and never in the session or the document.
#[derive(Debug, Default)]
pub(crate) struct CutterPicker {
    picker: ItemPicker,
    source: ToolSource,
    panel: Option<Id>,
    machining: Option<MachiningId>,
}

impl CutterPicker {
    /// Opens the browser for `panel`'s `machining` record, starting on `current`.
    pub(crate) fn open(&mut self, panel: Id, machining: MachiningId, current: ItemId) {
        self.picker.open(Some(current));
        self.source = ToolSource::of_class(ToolClass::Router);
        self.panel = Some(panel);
        self.machining = Some(machining);
    }

    /// Sets the name the title names while the browser is open.
    pub(crate) fn set_target(&mut self, target: Option<String>) {
        self.picker.set_target(target);
    }

    /// Closes the browser without choosing anything.
    pub(crate) fn close(&mut self) {
        self.picker.close();
        self.source = ToolSource::of_class(ToolClass::Router);
        self.panel = None;
        self.machining = None;
    }

    /// Whether the browser is up.
    pub(crate) const fn is_open(&self) -> bool {
        self.picker.is_open()
    }

    /// The panel the browser chooses for, while it is up.
    pub(crate) const fn panel(&self) -> Option<Id> {
        self.panel
    }

    /// The milling record the browser chooses for, while it is up.
    pub(crate) const fn machining(&self) -> Option<MachiningId> {
        self.machining
    }

    /// The rectangle the browser covered on the last frame it drew, for `Chrome::covers`.
    pub(crate) const fn rect(&self) -> Option<Rect> {
        self.picker.rect()
    }

    /// The rows the last rebuild produced, for a test that reads what search and filters left.
    #[cfg(test)]
    pub(crate) fn rows(&self) -> &[PickerRow] {
        self.picker.rows()
    }

    /// Edits the diameter and cutting-length bounds and marks the rows stale, for a test that
    /// drives the filter without a typed pointer path.
    #[cfg(test)]
    pub(crate) fn set_filters(&mut self, update: impl FnOnce(&mut ToolFilter)) {
        update(&mut self.source.filters);
        self.picker.refresh();
    }

    /// Draws the cutter browser over `scene` and answers the panel, record and bit a person picked
    /// this frame.
    pub(crate) fn show(
        &mut self,
        ctx: &Context,
        catalogue: &Catalogue,
        scene: Rect,
    ) -> Option<(Id, MachiningId, ItemId)> {
        let chosen = self.picker.show(ctx, catalogue, scene, &mut self.source)?;
        let panel = self.panel?;
        let machining = self.machining?;
        Some((panel, machining, chosen))
    }
}
