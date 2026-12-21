//! Plinth construction at the document layer: building the long members along a contact line and
//! swapping a plinth's kind between a panel and a profile in place (N43, ADR 0355).

use crate::plinth::{
    PlinthError, PlinthKind, PlinthRun, PlinthSource, build_plinth_panel, build_plinth_profile, default_plinth_section,
    is_plinth, run_of_bent_panel, run_of_panel, run_of_profile,
};
use crate::*;

impl Project {
    /// The kind a stored plinth carries, or `None` when the node is not a plinth.
    pub fn plinth_kind(&self, id: Id) -> Option<PlinthKind> {
        if !is_plinth(self, id) {
            return None;
        }
        match self.node(id)? {
            Node::Panel(panel) => Some(PlinthKind::Panel { height: panel.nominal_size().width() }),
            Node::BentPanel(panel) => Some(PlinthKind::Panel { height: panel.nominal_size().width() }),
            Node::Object(object) => {
                object.geometry().as_profile().map(|member| PlinthKind::Profile { record: member.record() })
            }
            _ => None,
        }
    }

    /// The run a stored plinth stands on, decoded from its entity, in its parent's frame.
    pub fn plinth_run(&self, id: Id) -> Result<PlinthRun, ProjectError> {
        if !is_plinth(self, id) {
            return Err(PlinthError::NotAPlinth { id }.into());
        }
        match self.node(id) {
            Some(Node::Panel(panel)) => Ok(run_of_panel(panel)?),
            Some(Node::BentPanel(panel)) => Ok(run_of_bent_panel(panel)?),
            Some(Node::Object(object)) => match object.geometry().as_profile() {
                Some(member) => Ok(run_of_profile(object.placement(), member)?),
                None => Err(PlinthError::UnsupportedEntity { id }.into()),
            },
            _ => Err(PlinthError::NotAPlinth { id }.into()),
        }
    }

    /// Adds one plinth per joined run the source names under `parent`, in one revision.
    ///
    /// A radius-shaped panel dangles its thickness away from the run line; a profile's section is
    /// `section`, or the default plastic plinth section when absent. Every node carries class
    /// `20.02` and unique sibling names; a refused run leaves the document untouched.
    #[allow(clippy::too_many_arguments)]
    pub fn add_plinths(
        &mut self,
        parent: Id,
        name: &str,
        source: &PlinthSource,
        kind: &PlinthKind,
        section: Option<Path>,
        panel_material: Option<ItemId>,
        panel_thickness: Length,
    ) -> Result<Vec<Id>, ProjectError> {
        if !self.is_container(parent) {
            return Err(ProjectError::ContainerNotFound { id: parent });
        }
        let runs = plinth_runs(self, source)?;
        let class = plinth_class().ok_or(PlinthError::UnsupportedEntity { id: parent })?;
        // Every run is expressed in the parent's frame before it is probed or built.
        let mut local_runs = Vec::with_capacity(runs.len());
        for run in &runs {
            local_runs.push(run_in_parent(self, parent, run)?);
        }
        // Validate every run's entity before the tree or the revision moves.
        for run in &local_runs {
            probe_plinth(run, kind, section.as_ref())?;
        }
        let next_revision = self.next_revision()?;
        let mut created = Vec::with_capacity(local_runs.len());
        for run in &local_runs {
            let id = self.allocate_id()?;
            let node_name = self.unique_child_name(parent, name);
            let node = match kind {
                PlinthKind::Panel { height } => {
                    build_plinth_panel(run, id, node_name, *height, panel_material, panel_thickness)?
                }
                PlinthKind::Profile { record } => {
                    let section =
                        section.clone().or_else(default_plinth_section).ok_or(PlinthError::UnsupportedEntity { id })?;
                    let member = build_plinth_profile(run, section, *record)?;
                    let mut object = Object::new(id, node_name, run.frame, Geometry::Profile(member));
                    object.set_property(SYSTEM_CLASS, PropertyValue::class(class))?;
                    Node::Object(object)
                }
            };
            if self.attach(parent, None, node).is_none() {
                return Err(ProjectError::ContainerNotFound { id: parent });
            }
            created.push(id);
        }
        self.revision = next_revision;
        Ok(created)
    }

    /// Changes a stored plinth's kind in place, keeping its id, name, placement frame, class and
    /// properties, and bumps the revision once.
    #[allow(clippy::too_many_arguments)]
    pub fn set_plinth_kind(
        &mut self,
        id: Id,
        kind: &PlinthKind,
        section: Option<Path>,
        panel_material: Option<ItemId>,
        panel_thickness: Length,
    ) -> Result<Revision, ProjectError> {
        if !is_plinth(self, id) {
            return Err(PlinthError::NotAPlinth { id }.into());
        }
        let parent = self.parent_of(id).ok_or(ProjectError::NodeNotFound { id })?;
        // `plinth_run` answers in the node's own parent's frame already.
        let run = self.plinth_run(id)?;
        probe_plinth(&run, kind, section.as_ref())?;
        let name = self.node(id).map(|node| node.name().to_owned()).unwrap_or_default();
        let properties = self.node(id).map(|node| node.properties().clone()).unwrap_or_default();
        let appearance = match self.node(id) {
            Some(Node::Panel(panel)) => panel.render_appearance(),
            Some(Node::BentPanel(panel)) => panel.render_appearance(),
            Some(Node::Object(object)) => object.render_appearance(),
            _ => None,
        };
        let next_revision = self.next_revision()?;
        let node = match kind {
            PlinthKind::Panel { height } => {
                let mut node = build_plinth_panel(&run, id, name, *height, panel_material, panel_thickness)?;
                match &mut node {
                    Node::Panel(panel) => {
                        apply_properties(panel.properties_mut(), &properties);
                        panel.set_render_material(appearance);
                    }
                    Node::BentPanel(panel) => {
                        apply_properties(panel.properties_mut(), &properties);
                        panel.set_render_material(appearance);
                    }
                    _ => {}
                }
                node
            }
            PlinthKind::Profile { record } => {
                let section =
                    section.clone().or_else(default_plinth_section).ok_or(PlinthError::UnsupportedEntity { id })?;
                let member = build_plinth_profile(&run, section, *record)?;
                let placement =
                    self.placement_in_parent(parent, run.frame).map_err(|_| PlinthError::UnsupportedEntity { id })?;
                let mut object = Object::new(id, name, placement, Geometry::Profile(member));
                apply_properties(object.properties_mut(), &properties);
                object.set_render_material(appearance);
                Node::Object(object)
            }
        };
        if !self.replace_contents(id, node) {
            return Err(ProjectError::NodeNotFound { id });
        }
        let _ = parent;
        self.revision = next_revision;
        Ok(next_revision)
    }
}

/// One world run expressed in `parent`'s frame.
fn run_in_parent(project: &Project, parent: Id, run: &PlinthRun) -> Result<PlinthRun, ProjectError> {
    let frame =
        project.placement_in_parent(parent, run.frame).map_err(|_| PlinthError::UnsupportedEntity { id: parent })?;
    Ok(PlinthRun { frame, ..*run })
}

/// Copies every stored property onto a freshly built node, the plinth class included.
fn apply_properties(target: &mut Properties, source: &Properties) {
    for (key, value) in source.iter() {
        let _ = target.insert(key, value.clone());
    }
}

/// Checks that one run builds the requested entity before anything is written.
fn probe_plinth(run: &PlinthRun, kind: &PlinthKind, section: Option<&Path>) -> Result<(), PlinthError> {
    let Some(probe) = Id::new(1) else {
        return Err(PlinthError::FreeTooShort);
    };
    match kind {
        PlinthKind::Panel { height } => build_plinth_panel(
            run,
            probe,
            "probe",
            *height,
            None,
            Length::from_micrometres(crate::DEFAULT_PLINTH_THICKNESS_MM.saturating_mul(1_000)),
        )
        .map(|_| ()),
        PlinthKind::Profile { record } => {
            let section = section
                .cloned()
                .or_else(default_plinth_section)
                .ok_or(PlinthError::BendDoesNotFit { radius: Length::ZERO, leg: "second" })?;
            build_plinth_profile(run, section, *record).map(|_| ())
        }
    }
}
