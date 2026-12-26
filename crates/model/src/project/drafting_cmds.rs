//! Commands and lookups over the document's drafting records: dimensions and annotations.
//!
//! Both families are project-level records sharing the document's id space with nodes, joints and
//! machining. Every write validates the record, resolves its anchors against the current document
//! (a newly created dimension must not start stale) and bumps the revision once.

use crate::*;

impl Project {
    /// Every dimension in the document, in the order it was authored.
    pub fn dimensions(&self) -> &[Dimension] {
        &self.dimensions
    }

    /// One dimension by its stable id.
    pub fn dimension(&self, id: Id) -> Option<&Dimension> {
        self.dimensions.iter().find(|dimension| dimension.id() == id)
    }

    /// Every annotation in the document, in the order it was authored.
    pub fn annotations(&self) -> &[Annotation] {
        &self.annotations
    }

    /// One annotation by its stable id.
    pub fn annotation(&self, id: Id) -> Option<&Annotation> {
        self.annotations.iter().find(|annotation| annotation.id() == id)
    }

    fn check_dimension_draft(&self, draft: &DimensionDraft) -> Result<(), ProjectError> {
        let candidate = Dimension::new(
            self.next_id,
            draft.kind,
            draft.anchors.clone(),
            draft.style.clone(),
            draft.placement.clone(),
            draft.value_override.clone(),
        );
        candidate.validate().map_err(ProjectError::from)?;
        for anchor in &draft.anchors {
            self.resolve_anchor(anchor).map_err(ProjectError::from)?;
        }
        Ok(())
    }

    fn check_annotation_draft(&self, draft: &AnnotationDraft) -> Result<(), ProjectError> {
        let candidate = Annotation::new(self.next_id, draft.kind.clone(), draft.style.clone(), draft.position);
        candidate.validate().map_err(ProjectError::from)?;
        if let AnnotationKind::LeaderNote { anchor, .. } = &draft.kind {
            self.resolve_anchor(anchor).map_err(ProjectError::from)?;
        }
        Ok(())
    }

    /// Adds a dimension and bumps the revision once.
    pub fn add_dimension(&mut self, draft: DimensionDraft) -> Result<Id, ProjectError> {
        let next_revision = self.next_revision()?;
        self.check_dimension_draft(&draft)?;
        let dimension =
            Dimension::new(self.next_id, draft.kind, draft.anchors, draft.style, draft.placement, draft.value_override);
        let id = self.allocate_id()?;
        self.dimensions.push(dimension);
        self.revision = next_revision;
        Ok(id)
    }

    /// Replaces every editable field of an existing dimension, keeping its id.
    pub fn set_dimension(&mut self, id: Id, draft: DimensionDraft) -> Result<Revision, ProjectError> {
        let next_revision = self.next_revision()?;
        let index = self
            .dimensions
            .iter()
            .position(|dimension| dimension.id() == id)
            .ok_or(ProjectError::Drafting(DraftingError::DimensionNotFound(id)))?;
        let candidate = Dimension::new(
            id,
            draft.kind,
            draft.anchors.clone(),
            draft.style.clone(),
            draft.placement.clone(),
            draft.value_override.clone(),
        );
        candidate.validate().map_err(ProjectError::from)?;
        for anchor in &draft.anchors {
            self.resolve_anchor(anchor).map_err(ProjectError::from)?;
        }
        if let Some(slot) = self.dimensions.get_mut(index) {
            *slot = candidate;
        }
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Removes one dimension and bumps the revision once.
    pub fn remove_dimension(&mut self, id: Id) -> Result<Revision, ProjectError> {
        let next_revision = self.next_revision()?;
        let index = self
            .dimensions
            .iter()
            .position(|dimension| dimension.id() == id)
            .ok_or(ProjectError::Drafting(DraftingError::DimensionNotFound(id)))?;
        self.dimensions.remove(index);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Converts a dimension to another kind in place, refusing an anchor list that does not fit.
    pub fn convert_dimension(&mut self, id: Id, kind: DimensionKind) -> Result<Revision, ProjectError> {
        let Some(existing) = self.dimension(id).cloned() else {
            return Err(ProjectError::Drafting(DraftingError::DimensionNotFound(id)));
        };
        self.set_dimension(
            id,
            DimensionDraft {
                kind,
                anchors: existing.anchors().to_vec(),
                style: existing.style().clone(),
                placement: existing.placement().clone(),
                value_override: None,
            },
        )
    }

    /// Adds an annotation and bumps the revision once.
    pub fn add_annotation(&mut self, draft: AnnotationDraft) -> Result<Id, ProjectError> {
        let next_revision = self.next_revision()?;
        self.check_annotation_draft(&draft)?;
        let annotation = Annotation::new(self.next_id, draft.kind, draft.style, draft.position);
        let id = self.allocate_id()?;
        self.annotations.push(annotation);
        self.revision = next_revision;
        Ok(id)
    }

    /// Replaces every editable field of an existing annotation, keeping its id.
    pub fn set_annotation(&mut self, id: Id, draft: AnnotationDraft) -> Result<Revision, ProjectError> {
        let next_revision = self.next_revision()?;
        let index = self
            .annotations
            .iter()
            .position(|annotation| annotation.id() == id)
            .ok_or(ProjectError::Drafting(DraftingError::AnnotationNotFound(id)))?;
        let candidate = Annotation::new(id, draft.kind.clone(), draft.style.clone(), draft.position);
        candidate.validate().map_err(ProjectError::from)?;
        if let AnnotationKind::LeaderNote { anchor, .. } = &draft.kind {
            self.resolve_anchor(anchor).map_err(ProjectError::from)?;
        }
        if let Some(slot) = self.annotations.get_mut(index) {
            *slot = candidate;
        }
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Removes one annotation and bumps the revision once.
    pub fn remove_annotation(&mut self, id: Id) -> Result<Revision, ProjectError> {
        let next_revision = self.next_revision()?;
        let index = self
            .annotations
            .iter()
            .position(|annotation| annotation.id() == id)
            .ok_or(ProjectError::Drafting(DraftingError::AnnotationNotFound(id)))?;
        self.annotations.remove(index);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Converts an annotation between text and leader note, keeping style and position.
    ///
    /// A leader note carries its anchor in the new kind; a text conversion discards it.
    pub fn convert_annotation(&mut self, id: Id, kind: AnnotationKind) -> Result<Revision, ProjectError> {
        let Some(existing) = self.annotation(id).cloned() else {
            return Err(ProjectError::Drafting(DraftingError::AnnotationNotFound(id)));
        };
        self.set_annotation(
            id,
            AnnotationDraft { kind, style: existing.style().clone(), position: existing.position() },
        )
    }
}
