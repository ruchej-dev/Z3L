//! The dimension tool's arm: the live draft and the selected dimension card.
//!
//! Starting a dimension tool leaves every other pointer mode and clears the object selection, so
//! the next clicks belong to the dimension. After a commit the tool stays armed for the next
//! dimension; Escape leaves the tool and drops the draft without writing anything.

use model::{Id, Project};

use crate::dimension::{DimensionDraft, DimensionEvent, DimensionTool};

use super::Editor;

impl Editor {
    /// The live dimension draft while a tool owns the pointer.
    pub fn dimension(&self) -> Option<&DimensionDraft> {
        self.dimension.as_ref()
    }

    /// The live dimension draft, mutably.
    pub fn dimension_mut(&mut self) -> Option<&mut DimensionDraft> {
        self.dimension.as_mut()
    }

    /// The armed dimension tool, if any.
    pub fn dimension_tool(&self) -> Option<DimensionTool> {
        self.dimension.as_ref().map(DimensionDraft::tool)
    }

    /// Whether a dimension tool currently owns the pointer.
    pub fn dimension_armed(&self) -> bool {
        self.dimension.is_some()
    }

    /// Arms one dimension tool, dropping every other pointer mode and the object selection.
    ///
    /// A second press on the tool already armed leaves it, like the ruler and the niche: the mode
    /// owns the next clicks until the person leaves it.
    pub fn start_dimension_tool(&mut self, tool: DimensionTool) {
        if self.dimension.as_ref().is_some_and(|draft| draft.tool() == tool) {
            self.cancel_dimension();
            return;
        }
        self.leave_pointer_modes();
        self.clear_selection_for_fresh_tool();
        self.dimension = Some(DimensionDraft::new(tool));
    }

    /// Leaves the dimension tool and drops the live draft; nothing was written.
    pub fn cancel_dimension(&mut self) {
        self.dimension = None;
    }

    /// Drops the finished draft's points and keeps the tool armed for the next dimension.
    pub fn dimension_finished(&mut self) {
        if let Some(draft) = self.dimension.as_mut() {
            draft.reset();
        }
    }

    /// Feeds the pointer point to the live draft.
    pub fn dimension_cursor(&mut self, project: &Project, point: [units::Length; 3]) {
        if let Some(draft) = self.dimension.as_mut() {
            draft.cursor(project, point);
        }
    }

    /// Places a clicked point in the live draft.
    pub fn dimension_click(&mut self, project: &Project, point: [units::Length; 3]) -> Option<DimensionEvent> {
        self.dimension.as_mut().map(|draft| draft.click_point(project, point))
    }

    /// Picks a curve for the live radial or arc-length tool.
    pub fn dimension_curve(&mut self, project: &Project, node: Id, curve: u32) -> Option<DimensionEvent> {
        self.dimension.as_mut().map(|draft| draft.click_curve(project, node, curve))
    }

    /// Handles Enter in the live draft.
    pub fn dimension_enter(&self, project: &Project) -> Option<DimensionEvent> {
        self.dimension.as_ref().map(|draft| draft.enter(project))
    }

    /// The selected dimension record whose card the inspector shows, if any.
    pub fn selected_dimension(&self) -> Option<Id> {
        self.selected_dimension
    }

    /// Selects one dimension record for its card, or clears it; node selection is cleared when a
    /// dimension is selected so the two cards never compete.
    pub fn select_dimension(&mut self, id: Option<Id>) {
        self.selected_dimension = id;
        if id.is_some() {
            self.selection.clear();
            self.array = None;
        }
        self.initialized = true;
    }
}
