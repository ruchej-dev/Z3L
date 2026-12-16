//! Commands that add and edit the camera and light objects the user authors.

use crate::camera::valid_lens as lens_is_valid;
use crate::light::{valid_light_color, valid_light_intensity, valid_light_size};
use crate::*;

impl Project {
    /// Adds an authored camera to an existing container and bumps the revision once.
    ///
    /// The projection is validated by [`CameraNode::new`]; nothing changes when it is refused.
    pub fn add_camera(
        &mut self,
        parent: Id,
        name: impl Into<String>,
        placement: Placement,
        projection: CameraProjection,
    ) -> Result<Id, ProjectError> {
        if !self.is_container(parent) {
            return Err(ProjectError::ContainerNotFound { id: parent });
        }
        let next_revision = self.next_revision()?;
        let id = self.allocate_id()?;
        let camera = CameraNode::new(id, name, placement, projection)?;
        if self.attach(parent, None, Node::Camera(camera)).is_none() {
            return Err(ProjectError::ContainerNotFound { id: parent });
        }
        self.revision = next_revision;
        Ok(id)
    }

    /// Adds an authored light to an existing container and bumps the revision once.
    pub fn add_light(
        &mut self,
        parent: Id,
        name: impl Into<String>,
        placement: Placement,
        spec: LightSpec,
    ) -> Result<Id, ProjectError> {
        if !self.is_container(parent) {
            return Err(ProjectError::ContainerNotFound { id: parent });
        }
        let next_revision = self.next_revision()?;
        let id = self.allocate_id()?;
        let light = LightNode::new(id, name, placement, spec)?;
        if self.attach(parent, None, Node::Light(light)).is_none() {
            return Err(ProjectError::ContainerNotFound { id: parent });
        }
        self.revision = next_revision;
        Ok(id)
    }

    /// Adds several lights under `parent` in one revision (U177).
    ///
    /// Every draft is validated before an id is allocated or the tree moves, so a refused rig
    /// leaves the document, its revision and the id counter as they were. Returns the new ids in
    /// draft order.
    pub fn add_lights(&mut self, parent: Id, drafts: &[LightDraft]) -> Result<Vec<Id>, ProjectError> {
        if drafts.is_empty() {
            return Ok(Vec::new());
        }
        let Some((depth, _)) = self.container_with_depth(parent) else {
            return Err(ProjectError::ContainerNotFound { id: parent });
        };
        if depth >= Self::MAX_ASSEMBLY_DEPTH {
            return Err(ProjectError::TooDeep { max: Self::MAX_ASSEMBLY_DEPTH });
        }
        let probe = Id::new(1).ok_or(ProjectError::IdSpaceExhausted)?;
        for draft in drafts {
            LightNode::new(probe, draft.name.clone(), draft.placement, draft.spec)?;
        }
        let next_revision = self.next_revision()?;
        let count = u64::try_from(drafts.len()).map_err(|_| ProjectError::IdSpaceExhausted)?;
        let ids = self.allocate_ids(count)?;
        for (id, draft) in ids.iter().copied().zip(drafts) {
            let light = LightNode::new(id, draft.name.clone(), draft.placement, draft.spec)?;
            if self.attach(parent, None, Node::Light(light)).is_none() {
                return Err(ProjectError::ContainerNotFound { id: parent });
            }
        }
        self.revision = next_revision;
        Ok(ids)
    }

    /// Replaces a camera's projection and bumps the revision once.
    ///
    /// The projection is validated before anything changes; an id that is not a camera is
    /// [`ProjectError::CameraNotFound`].
    pub fn set_camera_projection(&mut self, id: Id, projection: CameraProjection) -> Result<Revision, ProjectError> {
        if !projection.is_valid() {
            return Err(CameraError::InvalidProjection.into());
        }
        let next_revision = self.next_revision()?;
        let Some(camera) = self.node_mut(id).and_then(Node::as_camera_mut) else {
            return Err(ProjectError::CameraNotFound { id });
        };
        camera.set_projection(projection)?;
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Replaces a camera's lens and bumps the revision once.
    ///
    /// The lens is validated by [`CameraLens::new`] and again here, before anything changes; an id that
    /// is not a camera is [`ProjectError::CameraNotFound`].
    pub fn set_camera_lens(&mut self, id: Id, lens: CameraLens) -> Result<Revision, ProjectError> {
        if !lens_is_valid(lens) {
            return Err(CameraError::InvalidLens.into());
        }
        let next_revision = self.next_revision()?;
        let Some(camera) = self.node_mut(id).and_then(Node::as_camera_mut) else {
            return Err(ProjectError::CameraNotFound { id });
        };
        camera.set_lens(lens)?;
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Replaces a camera's frame size and bumps the revision once.
    ///
    /// The size is validated before anything changes; an id that is not a camera is
    /// [`ProjectError::CameraNotFound`].
    pub fn set_camera_size(&mut self, id: Id, size: CameraSize) -> Result<Revision, ProjectError> {
        if !size.is_valid() {
            return Err(CameraError::InvalidSize.into());
        }
        let next_revision = self.next_revision()?;
        let Some(camera) = self.node_mut(id).and_then(Node::as_camera_mut) else {
            return Err(ProjectError::CameraNotFound { id });
        };
        camera.set_size(size)?;
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Replaces a light's kind, colour, intensity and size, and bumps the revision once.
    ///
    /// The values are validated before anything changes; an id that is not a light is
    /// [`ProjectError::LightNotFound`].
    pub fn set_light_params(&mut self, id: Id, spec: LightSpec) -> Result<Revision, ProjectError> {
        if !valid_light_color(spec.color) {
            return Err(LightError::InvalidColor.into());
        }
        if !valid_light_intensity(spec.intensity) {
            return Err(LightError::InvalidIntensity.into());
        }
        if !valid_light_size(spec.size) {
            return Err(LightError::InvalidSize.into());
        }
        let next_revision = self.next_revision()?;
        let Some(light) = self.node_mut(id).and_then(Node::as_light_mut) else {
            return Err(ProjectError::LightNotFound { id });
        };
        light.set_params(spec)?;
        self.revision = next_revision;
        Ok(next_revision)
    }
}
