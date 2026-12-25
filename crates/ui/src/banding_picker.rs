//! The banding configuration of the shared item picker (U258).
//!
//! A panel's edge band row and the Add banding block choose their record in the one catalogue
//! browser of [`crate::item_picker`]: the banding families on the left, the thickness/width/colour
//! filters and search in the middle with the directory's banding rows under them, and the record's
//! facts on the right. This module keeps the panel, the target segment (or a pending Add) and the
//! BandingView source the browser reads; it writes nothing itself. The panel card turns the picked
//! record into the row's existing `panel.edge_banding.set` / `panel.corner_banding.set` /
//! `panel.ring_banding.set` command, or holds it for Add banding, and Escape closes the browser
//! with no revision moved (ADR 0419).

use catalog::Catalogue;
use egui::{Context, Rect};
use model::{ContourSegmentId, EdgeId, Id, ItemId, VertexId};

#[cfg(test)]
use crate::item_picker::PickerRow;
use crate::item_picker::{BandingSource, ItemPicker};

/// What a chosen banding record applies to: one existing band row or the pending new band.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BandingTarget {
    /// The rectangle panel's edge band.
    Edge(EdgeId),
    /// The corner's band.
    Corner(VertexId),
    /// The contour ring segment's band.
    Ring(ContourSegmentId),
    /// Add banding: the chosen record waits until a free segment is pressed.
    Add,
}

/// The banding picker's view state: the shared picker plus what it chooses for. It lives in the
/// panel card and never in the session or the document.
#[derive(Debug, Default)]
pub(crate) struct BandingPicker {
    picker: ItemPicker,
    source: BandingSource,
    panel: Option<Id>,
    target: Option<BandingTarget>,
}

impl BandingPicker {
    /// Opens the picker for `panel` and `target`, starting on the current record when there is one.
    pub(crate) fn open(&mut self, panel: Id, target: BandingTarget, current: Option<ItemId>) {
        self.picker.open(current);
        self.source = BandingSource::default();
        self.panel = Some(panel);
        self.target = Some(target);
    }

    /// Sets the name the title names while the picker is open.
    pub(crate) fn set_target(&mut self, target: Option<String>) {
        self.picker.set_target(target);
    }

    /// Closes the picker without choosing anything.
    pub(crate) fn close(&mut self) {
        self.picker.close();
        self.source = BandingSource::default();
        self.panel = None;
        self.target = None;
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

    /// The rows the last rebuild produced, for a test that reads what search and filters left.
    #[cfg(test)]
    pub(crate) fn rows(&self) -> &[PickerRow] {
        self.picker.rows()
    }

    /// Draws the banding picker over `scene` and answers the panel, target and record a person
    /// picked this frame.
    pub(crate) fn show(
        &mut self,
        ctx: &Context,
        catalogue: &Catalogue,
        scene: Rect,
    ) -> Option<(Id, BandingTarget, ItemId)> {
        let chosen = self.picker.show(ctx, catalogue, scene, &mut self.source)?;
        let panel = self.panel?;
        let target = self.target?;
        Some((panel, target, chosen))
    }
}
