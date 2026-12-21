//! A child of a container: a nested container, a panel, a geometry object, a camera or a light.
//!
//! The enum is the only place that decides what a node kind is, and it is stored as one externally
//! tagged object — `{"panel": …}`, `{"container": …}` — with exactly one kind per node.

use serde::{Deserialize, Serialize};

use crate::{
    BentPanel, CameraNode, Container, DrillingSegment, Id, Instance, LightNode, Object, Panel, Placement, Properties,
};

/// A child of a container.
///
/// A container is a group or a furniture component; a panel is an atomic leaf.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)] // a panel is inline in the node tree on purpose (D9)
pub enum Node {
    /// A group or furniture component with children.
    Container(Container),
    /// A straight panel.
    Panel(Panel),
    /// A bent panel: its own entity with its own form record and class (ADR 0386).
    BentPanel(BentPanel),
    /// A free-form geometry object.
    Object(Object),
    /// An authored camera.
    Camera(CameraNode),
    /// An authored light.
    Light(LightNode),
    /// An instance of a catalogue item: contents derived, placement owned (ADR 0149).
    Instance(Instance),
    /// A drilling segment: a placed axis and the bores it drills, with no hole stored (ADR 0272).
    Drilling(DrillingSegment),
}

impl From<Container> for Node {
    fn from(container: Container) -> Self {
        Self::Container(container)
    }
}

impl From<Panel> for Node {
    fn from(panel: Panel) -> Self {
        Self::Panel(panel)
    }
}

impl From<BentPanel> for Node {
    fn from(panel: BentPanel) -> Self {
        Self::BentPanel(panel)
    }
}

impl From<Object> for Node {
    fn from(object: Object) -> Self {
        Self::Object(object)
    }
}

impl From<CameraNode> for Node {
    fn from(camera: CameraNode) -> Self {
        Self::Camera(camera)
    }
}

impl From<LightNode> for Node {
    fn from(light: LightNode) -> Self {
        Self::Light(light)
    }
}

impl From<Instance> for Node {
    fn from(instance: Instance) -> Self {
        Self::Instance(instance)
    }
}

impl From<DrillingSegment> for Node {
    fn from(drilling: DrillingSegment) -> Self {
        Self::Drilling(drilling)
    }
}

impl Node {
    /// The stable node id, shared by every node kind.
    pub const fn id(&self) -> Id {
        match self {
            Self::Container(container) => container.id(),
            Self::Panel(panel) => panel.id(),
            Self::BentPanel(panel) => panel.id(),
            Self::Object(object) => object.id(),
            Self::Camera(camera) => camera.id(),
            Self::Light(light) => light.id(),
            Self::Instance(instance) => instance.id(),
            Self::Drilling(drilling) => drilling.id(),
        }
    }

    /// The user-visible node name.
    pub fn name(&self) -> &str {
        match self {
            Self::Container(container) => container.name(),
            Self::Panel(panel) => panel.name(),
            Self::BentPanel(panel) => panel.name(),
            Self::Object(object) => object.name(),
            Self::Camera(camera) => camera.name(),
            Self::Light(light) => light.name(),
            Self::Instance(instance) => instance.name(),
            Self::Drilling(drilling) => drilling.name(),
        }
    }

    /// The placement relative to the parent container.
    pub const fn placement(&self) -> Placement {
        match self {
            Self::Container(container) => container.placement(),
            Self::Panel(panel) => panel.placement(),
            Self::BentPanel(panel) => panel.placement(),
            Self::Object(object) => object.placement(),
            Self::Camera(camera) => camera.placement(),
            Self::Light(light) => light.placement(),
            Self::Instance(instance) => instance.placement(),
            Self::Drilling(drilling) => drilling.placement(),
        }
    }

    /// The children of a container, or `None` for a leaf.
    pub fn children(&self) -> Option<&[Node]> {
        match self {
            Self::Container(container) => Some(container.children()),
            Self::Panel(_)
            | Self::BentPanel(_)
            | Self::Object(_)
            | Self::Camera(_)
            | Self::Light(_)
            | Self::Instance(_)
            | Self::Drilling(_) => None,
        }
    }

    pub(crate) fn children_mut(&mut self) -> Option<&mut Vec<Node>> {
        match self {
            Self::Container(container) => Some(container.children_mut()),
            Self::Panel(_)
            | Self::BentPanel(_)
            | Self::Object(_)
            | Self::Camera(_)
            | Self::Light(_)
            | Self::Instance(_)
            | Self::Drilling(_) => None,
        }
    }

    /// The nested container, or `None` for a leaf.
    pub const fn as_container(&self) -> Option<&Container> {
        match self {
            Self::Container(container) => Some(container),
            Self::Panel(_)
            | Self::BentPanel(_)
            | Self::Object(_)
            | Self::Camera(_)
            | Self::Light(_)
            | Self::Instance(_)
            | Self::Drilling(_) => None,
        }
    }

    /// The panel, or `None` for another node kind.
    ///
    /// A bent panel answers its developed flat body, so every reader that treats a panel's
    /// material, banding or machining sees both panel entities the same way.
    pub fn as_panel(&self) -> Option<&Panel> {
        match self {
            Self::Panel(panel) => Some(panel),
            Self::BentPanel(panel) => Some(panel.panel()),
            Self::Container(_)
            | Self::Object(_)
            | Self::Camera(_)
            | Self::Light(_)
            | Self::Instance(_)
            | Self::Drilling(_) => None,
        }
    }

    /// The panel for mutation, or `None` for another node kind.
    ///
    /// A bent panel answers its developed flat body; shape commands that would change the developed
    /// size guard against the bent entity themselves.
    pub fn as_panel_mut(&mut self) -> Option<&mut Panel> {
        match self {
            Self::Panel(panel) => Some(panel),
            Self::BentPanel(panel) => Some(panel.panel_mut()),
            Self::Container(_)
            | Self::Object(_)
            | Self::Camera(_)
            | Self::Light(_)
            | Self::Instance(_)
            | Self::Drilling(_) => None,
        }
    }

    /// The bent panel, or `None` for another node kind.
    pub const fn as_bent_panel(&self) -> Option<&BentPanel> {
        match self {
            Self::BentPanel(panel) => Some(panel),
            Self::Panel(_)
            | Self::Container(_)
            | Self::Object(_)
            | Self::Camera(_)
            | Self::Light(_)
            | Self::Instance(_)
            | Self::Drilling(_) => None,
        }
    }

    /// The bent panel for mutation, or `None` for another node kind.
    pub(crate) const fn as_bent_panel_mut(&mut self) -> Option<&mut BentPanel> {
        match self {
            Self::BentPanel(panel) => Some(panel),
            Self::Panel(_)
            | Self::Container(_)
            | Self::Object(_)
            | Self::Camera(_)
            | Self::Light(_)
            | Self::Instance(_)
            | Self::Drilling(_) => None,
        }
    }

    /// The geometry object, or `None` for another node kind.
    pub const fn as_object(&self) -> Option<&Object> {
        match self {
            Self::Object(object) => Some(object),
            Self::Container(_)
            | Self::Panel(_)
            | Self::BentPanel(_)
            | Self::Camera(_)
            | Self::Light(_)
            | Self::Instance(_)
            | Self::Drilling(_) => None,
        }
    }

    /// The geometry object for mutation, or `None` for another node kind.
    pub const fn as_object_mut(&mut self) -> Option<&mut Object> {
        match self {
            Self::Object(object) => Some(object),
            Self::Container(_)
            | Self::Panel(_)
            | Self::BentPanel(_)
            | Self::Camera(_)
            | Self::Light(_)
            | Self::Instance(_)
            | Self::Drilling(_) => None,
        }
    }

    /// The authored camera, or `None` for another node kind.
    pub const fn as_camera(&self) -> Option<&CameraNode> {
        match self {
            Self::Camera(camera) => Some(camera),
            Self::Container(_)
            | Self::Panel(_)
            | Self::BentPanel(_)
            | Self::Object(_)
            | Self::Light(_)
            | Self::Instance(_)
            | Self::Drilling(_) => None,
        }
    }

    /// The authored camera for mutation, or `None` for another node kind.
    pub const fn as_camera_mut(&mut self) -> Option<&mut CameraNode> {
        match self {
            Self::Camera(camera) => Some(camera),
            Self::Container(_)
            | Self::Panel(_)
            | Self::BentPanel(_)
            | Self::Object(_)
            | Self::Light(_)
            | Self::Instance(_)
            | Self::Drilling(_) => None,
        }
    }

    /// The authored light for mutation, or `None` for another node kind.
    pub const fn as_light_mut(&mut self) -> Option<&mut LightNode> {
        match self {
            Self::Light(light) => Some(light),
            Self::Container(_)
            | Self::Panel(_)
            | Self::BentPanel(_)
            | Self::Object(_)
            | Self::Camera(_)
            | Self::Instance(_)
            | Self::Drilling(_) => None,
        }
    }

    /// The authored light, or `None` for another node kind.
    pub const fn as_light(&self) -> Option<&LightNode> {
        match self {
            Self::Light(light) => Some(light),
            Self::Container(_)
            | Self::Panel(_)
            | Self::BentPanel(_)
            | Self::Object(_)
            | Self::Camera(_)
            | Self::Instance(_)
            | Self::Drilling(_) => None,
        }
    }

    /// The catalogue instance, or `None` for another node kind.
    pub const fn as_instance(&self) -> Option<&Instance> {
        match self {
            Self::Instance(instance) => Some(instance),
            Self::Container(_)
            | Self::Panel(_)
            | Self::BentPanel(_)
            | Self::Object(_)
            | Self::Camera(_)
            | Self::Light(_)
            | Self::Drilling(_) => None,
        }
    }

    /// The catalogue instance for mutation, or `None` for another node kind.
    pub const fn as_instance_mut(&mut self) -> Option<&mut Instance> {
        match self {
            Self::Instance(instance) => Some(instance),
            Self::Container(_)
            | Self::Panel(_)
            | Self::BentPanel(_)
            | Self::Object(_)
            | Self::Camera(_)
            | Self::Light(_)
            | Self::Drilling(_) => None,
        }
    }

    /// The drilling segment, or `None` for another node kind.
    pub const fn as_drilling(&self) -> Option<&DrillingSegment> {
        match self {
            Self::Drilling(drilling) => Some(drilling),
            Self::Container(_)
            | Self::Panel(_)
            | Self::BentPanel(_)
            | Self::Object(_)
            | Self::Camera(_)
            | Self::Light(_)
            | Self::Instance(_) => None,
        }
    }

    /// The drilling segment for mutation, or `None` for another node kind.
    pub const fn as_drilling_mut(&mut self) -> Option<&mut DrillingSegment> {
        match self {
            Self::Drilling(drilling) => Some(drilling),
            Self::Container(_)
            | Self::Panel(_)
            | Self::BentPanel(_)
            | Self::Object(_)
            | Self::Camera(_)
            | Self::Light(_)
            | Self::Instance(_) => None,
        }
    }

    /// The typed properties of the node.
    pub const fn properties(&self) -> &Properties {
        match self {
            Self::Container(container) => container.properties(),
            Self::Panel(panel) => panel.properties(),
            Self::BentPanel(panel) => panel.properties(),
            Self::Object(object) => object.properties(),
            Self::Camera(camera) => camera.properties(),
            Self::Light(light) => light.properties(),
            Self::Instance(instance) => instance.properties(),
            Self::Drilling(drilling) => drilling.properties(),
        }
    }

    /// The typed properties of the node for mutation inside the crate.
    pub(crate) fn properties_mut(&mut self) -> &mut Properties {
        match self {
            Self::Container(container) => container.properties_mut(),
            Self::Panel(panel) => panel.properties_mut(),
            Self::BentPanel(panel) => panel.properties_mut(),
            Self::Object(object) => object.properties_mut(),
            Self::Camera(camera) => camera.properties_mut(),
            Self::Light(light) => light.properties_mut(),
            Self::Instance(instance) => instance.properties_mut(),
            Self::Drilling(drilling) => drilling.properties_mut(),
        }
    }

    pub(crate) fn set_name(&mut self, name: String) {
        match self {
            Self::Container(container) => container.set_name(name),
            Self::Panel(panel) => panel.set_name(name),
            Self::BentPanel(panel) => panel.set_name(name),
            Self::Object(object) => object.set_name(name),
            Self::Camera(camera) => camera.set_name(name),
            Self::Light(light) => light.set_name(name),
            Self::Instance(instance) => instance.set_name(name),
            Self::Drilling(drilling) => drilling.set_name(name),
        }
    }

    pub(crate) fn set_placement(&mut self, placement: Placement) {
        match self {
            Self::Container(container) => container.set_placement(placement),
            Self::Panel(panel) => panel.set_placement(placement),
            Self::BentPanel(panel) => panel.set_placement(placement),
            Self::Object(object) => object.set_placement(placement),
            Self::Camera(camera) => camera.set_placement(placement),
            Self::Light(light) => light.set_placement(placement),
            Self::Instance(instance) => instance.set_placement(placement),
            Self::Drilling(drilling) => drilling.set_placement(placement),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::fixtures::*;
    use crate::*;

    #[test]
    fn contains_node_covers_every_node_kind() {
        let mut project = sample_project();
        let root = project.root().id();
        let camera =
            project.add_camera(root, "Camera", Placement::IDENTITY, CameraProjection::DEFAULT).expect("add camera");
        let light =
            project.add_light(root, "Key", Placement::IDENTITY, LightSpec::sun([1.0; 3], 1.0)).expect("add light");

        assert!(project.contains_node(root), "the root owns the document frame");
        assert!(project.contains_node(Id::new(2).expect("shelf")), "a panel");
        assert!(project.contains_node(Id::new(3).expect("drawer")), "a container");
        assert!(project.contains_node(camera), "a camera is a scene node");
        assert!(project.contains_node(light), "a light is a scene node");
        assert!(!project.contains_node(Id::new(999).expect("id")), "an unknown id is not a node");
    }
}
