//! Commands that add and edit the camera and light objects the user authors.

use crate::camera::valid_lens as lens_is_valid;
use crate::light::{valid_light_color, valid_light_intensity, valid_light_size};
use crate::*;

impl Project {
    /// Replaces the scene's lighting environment and bumps the revision once.
    ///
    /// The record is validated before anything changes; the environment is one scene-wide choice,
    /// an HDRI picture or a physical sky or none, so there is no id to name (Y32).
    pub fn set_environment(&mut self, environment: Environment) -> Result<Revision, ProjectError> {
        environment.validate()?;
        let next_revision = self.next_revision()?;
        self.environment = environment;
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Replaces a light's photometric IES profile, or clears it, and bumps the revision once.
    ///
    /// The profile is validated before anything changes; an id that is not a light is
    /// [`ProjectError::LightNotFound`].
    pub fn set_light_ies(&mut self, id: Id, ies: Option<IesProfile>) -> Result<Revision, ProjectError> {
        if let Some(profile) = &ies {
            profile.validate()?;
        }
        let next_revision = self.next_revision()?;
        let Some(light) = self.node_mut(id).and_then(Node::as_light_mut) else {
            return Err(ProjectError::LightNotFound { id });
        };
        light.set_ies(ies)?;
        self.revision = next_revision;
        Ok(next_revision)
    }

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

    /// Replaces or clears a camera's physical look profile and bumps the revision once.
    ///
    /// The look is validated before anything changes; an id that is not a camera is
    /// [`ProjectError::CameraNotFound`].
    pub fn set_camera_look(&mut self, id: Id, look: Option<CameraLook>) -> Result<Revision, ProjectError> {
        if let Some(look) = &look {
            look.validate()?;
        }
        let next_revision = self.next_revision()?;
        let Some(camera) = self.node_mut(id).and_then(Node::as_camera_mut) else {
            return Err(ProjectError::CameraNotFound { id });
        };
        camera.set_look(look)?;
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

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn light_project() -> (Project, Id) {
        let mut project = crate::fixtures::sample_project();
        let root = project.root().id();
        let light =
            project.add_light(root, "Lamp", Placement::IDENTITY, LightSpec::point([1.0; 3], 100.0)).expect("a lamp");
        (project, light)
    }

    fn profile() -> IesProfile {
        IesProfile::new(vec![0.0, 90.0], vec![0.0], vec![100.0, 0.0]).expect("a profile")
    }

    #[test]
    fn the_environment_and_a_lights_ies_round_trip_through_a_document() {
        let (mut project, light) = light_project();
        let environment = Environment::sky(
            units::Degrees::from_millidegrees(35_000),
            units::Degrees::from_millidegrees(120_000),
            2.5,
            1.2,
        )
        .expect("a sky");
        let revision = project.set_environment(environment.clone()).expect("set environment");
        assert_eq!(project.environment(), &environment);
        assert_eq!(revision.get(), project.revision().get());
        project.set_light_ies(light, Some(profile())).expect("set profile");
        assert_eq!(project.light(light).and_then(LightNode::ies), Some(&profile()));

        let text = serde_json::to_string(&project).expect("serialize");
        assert!(text.contains("\"kind\":\"sky\""), "the environment is in the wire: {text}");
        assert!(text.contains("\"vertical_angles\""), "the profile is in the wire: {text}");
        let back = Project::from_value(serde_json::from_str(&text).expect("json")).expect("load");
        assert_eq!(back.environment(), &environment);
        assert_eq!(back.light(light).and_then(LightNode::ies), Some(&profile()));

        // A file that names a hostile environment is refused with its sentence, not loaded.
        let mut value: serde_json::Value = serde_json::from_str(&text).expect("json");
        value["environment"]["intensity"] = serde_json::json!(-1.0);
        let error = Project::from_value(value).expect_err("a negative intensity is refused");
        assert!(error.to_string().contains("intensity"), "{error}");
    }

    #[test]
    fn a_malformed_profile_is_refused_before_anything_changes() {
        let (mut project, light) = light_project();
        let bad = IesProfile::new(vec![0.0], vec![0.0], vec![-1.0]).expect_err("negative candela");
        let revision = project.revision();
        let mut parsed = serde_json::to_value(profile()).expect("profile json");
        parsed["candela"][0] = serde_json::json!(-5.0);
        let profile: IesProfile = serde_json::from_value(parsed).expect("the shape parses");
        assert_eq!(profile.validate(), Err(bad));
        let error = project.set_light_ies(light, Some(profile)).expect_err("the document refuses it");
        assert!(error.to_string().contains("candela"), "{error}");
        assert_eq!(project.revision(), revision, "a refusal moves no revision");
        assert!(project.light(light).and_then(LightNode::ies).is_none());
    }

    #[test]
    fn an_environment_none_and_an_absent_field_are_the_same_document() {
        let (project, _) = light_project();
        let text = serde_json::to_string(&project).expect("serialize");
        assert!(!text.contains("environment"), "an empty environment writes no section: {text}");
        let back = Project::from_value(serde_json::from_str(&text).expect("json")).expect("load");
        assert_eq!(back.environment(), &Environment::None);
        let mut value: serde_json::Value = serde_json::from_str(&text).expect("json");
        value["environment"] = serde_json::json!({"kind": "none"});
        let explicit = Project::from_value(value).expect("the explicit none loads");
        assert_eq!(explicit.environment(), &Environment::None);
        assert!(explicit.same_content(&back));
    }
}
