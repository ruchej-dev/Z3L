//! Plinth construction as K3-Mebel builds it (N43, ADR 0355).
//!
//! A plinth is the long member along the lower edges of a case: either a **panel** of K3's three
//! heights (100, 120 or 150 mm) or a **profile** — a furniture profile (`Geometry::Profile`, N44)
//! whose section is the chosen plastic plinth section. It is built along the contact line of
//! selected facade lower edges, automatically along every floor-standing product, or freely between
//! two world points, optionally bent around a corner with a radius. Adjacent straight runs that lie
//! on one line join into a single plinth. One build is one revision and one undo entry.
//!
//! The run is measured in the plinth's own frame: origin at the start on the floor, local `Z` along
//! the first straight run, local `Y` world up and local `X = Y × Z` to the side of travel. A bent
//! run is K3's quarter turn: a first straight run, an arc of the signed radius turning toward local
//! `+X` when positive, then the second straight run along the end tangent.
//!
//! Changes when: the plinth's kinds, its measured run, the joining rule or the contact-line rule
//! changes.

use geom::{DMat3, DQuat, DVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use units::{Degrees, Length};

use crate::{
    BendAxis, BentForm, BentPanel, ClassCode, Id, ItemId, Mount, Node, Opening, Panel, PanelNominalSize, Path,
    Placement, ProfileEnds, ProfileGuide, ProfileMember, Project, PropertyValue, SYSTEM_CLASS, SectionPlacement,
};

/// The class code every plinth carries: `20.02`, K3's plinth.
pub const PLINTH_CLASS: &str = "20.02";

/// The three panel-plinth heights K3 builds, in whole millimetres: 100, 120 and 150.
pub const PLINTH_HEIGHTS_MM: [i64; 3] = [100, 120, 150];

/// Thickness a panel-type plinth takes when the board names none, in whole millimetres.
pub const DEFAULT_PLINTH_THICKNESS_MM: i64 = 18;

/// How close two facade lower edges must be to join into one plinth run, in millimetres.
pub const PLINTH_JOIN_TOLERANCE_MM: f64 = 1.0;

/// Width of the default plastic plinth's section when no catalogue profile is chosen, in whole
/// millimetres.
pub const DEFAULT_PLINTH_SECTION_WIDTH_MM: i64 = 40;

/// Height of the default plastic plinth's section, in whole millimetres.
pub const DEFAULT_PLINTH_SECTION_HEIGHT_MM: i64 = 20;

/// The plinth class `20.02`, when the registry knows it.
pub fn plinth_class() -> Option<ClassCode> {
    PLINTH_CLASS.parse::<ClassCode>().ok()
}

/// What kind of long member a plinth is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PlinthKind {
    /// A panel standing on the floor along the run, one of K3's three heights.
    Panel {
        /// The panel's height, 100, 120 or 150 mm.
        height: Length,
    },
    /// A furniture profile along the run, its section a plastic plinth's contour.
    Profile {
        /// The catalogue profile record whose section the plinth uses, when one was chosen.
        #[serde(default)]
        record: Option<ItemId>,
    },
}

/// Where a plinth's run comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PlinthSource {
    /// Along the lower edges of these facade panels (the contact line).
    Facades {
        /// The facade panels whose lower edges the plinth follows.
        panels: Vec<Id>,
    },
    /// Along the lower edges of every floor-standing product in the scene.
    Automatic,
    /// Freely between two world points, straight or bent around a corner.
    Free {
        /// Start of the run, in world millimetres in micrometres.
        start: [Length; 3],
        /// End of the run, in world millimetres in micrometres.
        end: [Length; 3],
        /// The quarter-turn bend radius; absent for a straight run.
        #[serde(default)]
        bend_radius: Option<Length>,
    },
}

/// One bent run: two straight runs joined by a quarter arc of a signed radius.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlinthBend {
    /// Length of the first straight run along the run's local `Z`.
    pub first_run: Length,
    /// Length of the second straight run along the end tangent.
    pub second_run: Length,
    /// Signed radius of the quarter arc: positive turns toward the frame's local `+X`.
    pub radius: Length,
}

/// One measured plinth run: where it stands and how long it is along its developed line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlinthRun {
    /// The run's frame in its parent's frame: origin at the start on the floor, local `Z` along
    /// the first straight run, local `Y` world up, local `X = Y × Z`.
    pub frame: Placement,
    /// Developed length of the run: the straight length, or both runs and the quarter arc.
    pub length: Length,
    /// The bend, when the run turns around a corner.
    pub bend: Option<PlinthBend>,
}

/// Why a plinth cannot be measured, built or changed.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum PlinthError {
    /// A named node does not exist.
    #[error("node {id} was not found")]
    NodeNotFound {
        /// The missing node.
        id: Id,
    },
    /// A named node is not a panel, so it has no lower edge.
    #[error("node {id} is not a panel and has no lower edge")]
    NotAPanel {
        /// The rejected node.
        id: Id,
    },
    /// A named panel's class does not close an opening, so it is no facade.
    #[error("panel {id} is not a facade: its class does not close an opening")]
    NotAFacade {
        /// The rejected panel.
        id: Id,
    },
    /// A facade has no positive length to run along.
    #[error("facade {id} has no lower edge: its length is not positive")]
    DegenerateFacade {
        /// The rejected panel.
        id: Id,
    },
    /// A facade's lower edge is not horizontal, so no plinth can run along it.
    #[error("facade {id}'s lower edge is not horizontal")]
    SlantedFacade {
        /// The rejected panel.
        id: Id,
    },
    /// No facade lower edge was found to build a plinth along.
    #[error("no facade lower edge was found to build a plinth along")]
    NoFacades,
    /// A panel plinth's height is not one of K3's three.
    #[error("a panel plinth's height must be 100, 120 or 150 mm, got {height}")]
    InvalidHeight {
        /// The rejected height.
        height: Length,
    },
    /// A free run's two points are not on one horizontal line.
    #[error("a free plinth must run horizontally: its points stand {difference} apart in height")]
    FreeNotHorizontal {
        /// The height difference between the two points.
        difference: Length,
    },
    /// A free run has no length, or a bend radius that is not positive.
    #[error("a free plinth must run between two different points")]
    FreeTooShort,
    /// A bent plinth's radius is not positive.
    #[error("a bent plinth needs a positive bend radius, got {radius}")]
    BendRadiusNotPositive {
        /// The rejected radius.
        radius: Length,
    },
    /// The bend radius leaves no straight run on one of the legs.
    #[error("a bend radius of {radius} leaves no straight run on the {leg} leg of the run")]
    BendDoesNotFit {
        /// The rejected radius.
        radius: Length,
        /// The leg that ran out: "first" or "second".
        leg: &'static str,
    },
    /// The node is not a plinth: it is neither a panel nor a profile, or it carries no plinth class.
    #[error("node {id} is not a plinth")]
    NotAPlinth {
        /// The rejected node.
        id: Id,
    },
    /// A stored plinth carries a payload or guide a plinth never has.
    #[error("plinth {id} carries a shape a plinth does not have")]
    UnsupportedEntity {
        /// The rejected node.
        id: Id,
    },
}

/// A world point from document millimetres.
fn world_point(point: [Length; 3]) -> DVec3 {
    DVec3::new(point[0].millimetres_f64(), point[1].millimetres_f64(), point[2].millimetres_f64())
}

/// A document length from millimetres, refusing a value the document cannot hold.
fn length_of(millimetres: f64) -> Result<Length, PlinthError> {
    Length::from_millimetres_f64(millimetres).ok_or(PlinthError::FreeTooShort)
}

/// The rotation whose local `Z` is the unit horizontal `direction` and whose local `Y` is world up,
/// with local `X = Y × Z`.
fn run_rotation(direction: DVec3) -> Option<DQuat> {
    let z = direction.try_normalize()?;
    let y = DVec3::Z;
    let x = y.cross(z).try_normalize()?;
    let matrix = DMat3::from_cols(x, y, z);
    Some(DQuat::from_mat3(&matrix).normalize())
}

/// A run frame at `origin` heading along the unit horizontal `direction`.
fn run_frame(origin: DVec3, direction: DVec3) -> Result<Placement, PlinthError> {
    let rotation = run_rotation(direction).ok_or(PlinthError::FreeTooShort)?;
    Placement::new(origin, rotation).map_err(|_| PlinthError::FreeTooShort)
}

/// The raw lower edge of one facade panel in world space: its two endpoints and the panel's id.
fn facade_edge(project: &Project, id: Id) -> Result<(DVec3, DVec3), PlinthError> {
    let Some(panel) = project.panel(id) else {
        if project.node(id).is_none() {
            return Err(PlinthError::NodeNotFound { id });
        }
        return Err(PlinthError::NotAPanel { id });
    };
    let is_facade =
        project.class(id).and_then(ClassCode::traits).and_then(|traits| traits.opening()) == Some(Opening::Closes);
    if !is_facade {
        return Err(PlinthError::NotAFacade { id });
    }
    let length = panel.nominal_size().length();
    let width = panel.nominal_size().width();
    let thickness = panel.last_known_thickness();
    if !length.is_positive() || !width.is_positive() {
        return Err(PlinthError::DegenerateFacade { id });
    }
    let Some(world) = project.world_placement(id) else {
        return Err(PlinthError::NodeNotFound { id });
    };
    // The lower edge is the length-axis edge at the lower of the panel's two world heights, through
    // the middle of its thickness.
    let mid = thickness.millimetres_f64() / 2.0;
    let edge_at = |y: f64| -> (DVec3, DVec3) {
        (
            world.transform_point(DVec3::new(0.0, y, mid)),
            world.transform_point(DVec3::new(length.millimetres_f64(), y, mid)),
        )
    };
    let low = edge_at(0.0);
    let high = edge_at(width.millimetres_f64());
    let low_z = (low.0.z + low.1.z) / 2.0;
    let high_z = (high.0.z + high.1.z) / 2.0;
    let (a, b) = if low_z <= high_z { low } else { high };
    if (a.z - b.z).abs() > PLINTH_JOIN_TOLERANCE_MM || !(a.x - b.x).is_finite() || !(a.y - b.y).is_finite() {
        return Err(PlinthError::SlantedFacade { id });
    }
    Ok((a, b))
}

/// A raw run before runs are joined: a horizontal line segment at one height.
#[derive(Clone, Copy, Debug)]
struct RawRun {
    start: DVec3,
    direction: DVec3,
    length: f64,
    height: f64,
}

impl RawRun {
    /// A raw run, its direction made canonical so runs on one line point the same way.
    fn canonical(mut a: DVec3, mut b: DVec3) -> Option<Self> {
        let mut delta = b - a;
        delta.z = 0.0;
        let length = delta.length();
        if !length.is_finite() || length <= PLINTH_JOIN_TOLERANCE_MM {
            return None;
        }
        let mut direction = delta / length;
        let flip = if direction.x.abs() >= direction.y.abs() { direction.x < 0.0 } else { direction.y < 0.0 };
        if flip {
            direction = -direction;
            std::mem::swap(&mut a, &mut b);
        }
        let start = DVec3::new(a.x, a.y, a.z);
        let height = a.z;
        let _ = b;
        Some(Self { start, direction, length, height })
    }

    /// Whether `other` lies on this run's line: same direction, perpendicular offset within the
    /// join tolerance and the same height.
    fn same_line(&self, other: &Self) -> bool {
        if self.direction.dot(other.direction) < 0.999_999 {
            return false;
        }
        if (self.height - other.height).abs() > PLINTH_JOIN_TOLERANCE_MM {
            return false;
        }
        let offset = other.start - self.start;
        let along = offset.dot(self.direction);
        let perpendicular = offset - self.direction * along;
        perpendicular.length() <= PLINTH_JOIN_TOLERANCE_MM
    }

    /// The interval of this run along its own origin, `(0, length)`.
    fn interval(&self) -> (f64, f64) {
        (0.0, self.length)
    }

    /// This run projected onto `basis`'s origin and direction: `(start, end)` parameters.
    fn projected_on(&self, basis: &Self) -> (f64, f64) {
        let a = (self.start - basis.start).dot(basis.direction);
        (a, a + self.length)
    }

    /// Joins `other` into this run when they share a line and touch or overlap within the join
    /// tolerance; answers whether it joined.
    fn join(&mut self, other: &Self) -> bool {
        if !self.same_line(other) {
            return false;
        }
        let (low, high) = self.interval();
        let (start, end) = other.projected_on(self);
        let (other_low, other_high) = if start <= end { (start, end) } else { (end, start) };
        let gap = low.max(other_low) - high.min(other_high);
        if gap > PLINTH_JOIN_TOLERANCE_MM {
            return false;
        }
        let new_low = low.min(other_low);
        let new_high = high.max(other_high);
        let shift = new_low - low;
        self.start += self.direction * shift;
        self.length = new_high - new_low;
        true
    }
}

/// Joins the raw runs on one line into single runs.
fn join_runs(raw: Vec<RawRun>) -> Vec<RawRun> {
    let mut joined: Vec<RawRun> = Vec::with_capacity(raw.len());
    for run in raw {
        let mut run = run;
        let mut merged = true;
        while merged {
            merged = false;
            let mut index = 0;
            while index < joined.len() {
                let candidate = joined[index];
                if run.join(&candidate) {
                    joined.remove(index);
                    merged = true;
                } else if candidate.same_line(&run) {
                    let mut candidate = candidate;
                    if candidate.join(&run) {
                        run = candidate;
                        joined.remove(index);
                        merged = true;
                        continue;
                    }
                    index += 1;
                } else {
                    index += 1;
                }
            }
        }
        joined.push(run);
    }
    joined
}

/// Turns a joined raw run into a `PlinthRun` in world space with rounding to the micrometre.
fn straight_run(raw: &RawRun) -> Result<PlinthRun, PlinthError> {
    let start = DVec3::new(
        length_of(raw.start.x)?.millimetres_f64(),
        length_of(raw.start.y)?.millimetres_f64(),
        length_of(raw.height)?.millimetres_f64(),
    );
    let frame = run_frame(start, raw.direction)?;
    Ok(PlinthRun { frame, length: length_of(raw.length)?, bend: None })
}

/// The lower edges of the facade panels of `product`'s subtree.
fn facade_edges_of(
    project: &Project,
    container: Id,
    out: &mut Vec<(DVec3, DVec3)>,
    depth: u32,
) -> Result<(), PlinthError> {
    if depth > Project::MAX_ASSEMBLY_DEPTH {
        return Ok(());
    }
    let Some(node) = project.container(container) else {
        return Ok(());
    };
    for child in node.children() {
        match child {
            Node::Container(inner) => facade_edges_of(project, inner.id(), out, depth.saturating_add(1))?,
            Node::Panel(panel) => {
                let id = panel.id();
                let is_facade = project.class(id).and_then(ClassCode::traits).and_then(|traits| traits.opening())
                    == Some(Opening::Closes);
                if is_facade {
                    out.push(facade_edge(project, id)?);
                }
            }
            Node::BentPanel(panel) => {
                let id = panel.id();
                let is_facade = project.class(id).and_then(ClassCode::traits).and_then(|traits| traits.opening())
                    == Some(Opening::Closes);
                if is_facade {
                    out.push(facade_edge(project, id)?);
                }
            }
            Node::Object(_) | Node::Camera(_) | Node::Light(_) | Node::Instance(_) | Node::Drilling(_) => {}
        }
    }
    Ok(())
}

/// Measures the plinth runs a source names, joined along one line of contact.
pub fn plinth_runs(project: &Project, source: &PlinthSource) -> Result<Vec<PlinthRun>, PlinthError> {
    match source {
        PlinthSource::Facades { panels } => {
            if panels.is_empty() {
                return Err(PlinthError::NoFacades);
            }
            let mut raw: Vec<RawRun> = Vec::with_capacity(panels.len());
            for &id in panels {
                let (a, b) = facade_edge(project, id)?;
                let run = RawRun::canonical(a, b).ok_or(PlinthError::DegenerateFacade { id })?;
                raw.push(run);
            }
            join_runs(raw).iter().map(straight_run).collect()
        }
        PlinthSource::Automatic => {
            let mut raw: Vec<RawRun> = Vec::new();
            for product in project.products() {
                let floor = project.class(product).and_then(ClassCode::traits).and_then(|traits| traits.mount())
                    == Some(Mount::Floor);
                if !floor {
                    continue;
                }
                let mut edges = Vec::new();
                facade_edges_of(project, product, &mut edges, 0)?;
                for (a, b) in edges {
                    if let Some(run) = RawRun::canonical(a, b) {
                        raw.push(run);
                    }
                }
            }
            if raw.is_empty() {
                return Err(PlinthError::NoFacades);
            }
            join_runs(raw).iter().map(straight_run).collect()
        }
        PlinthSource::Free { start, end, bend_radius } => {
            let start = world_point(*start);
            let end = world_point(*end);
            let delta = end - start;
            if delta.z.abs() > PLINTH_JOIN_TOLERANCE_MM {
                return Err(PlinthError::FreeNotHorizontal { difference: length_of(delta.z.abs())? });
            }
            let horizontal = DVec3::new(delta.x, delta.y, 0.0);
            if horizontal.length() <= PLINTH_JOIN_TOLERANCE_MM {
                return Err(PlinthError::FreeTooShort);
            }
            match bend_radius {
                None => {
                    let frame = run_frame(start, horizontal)?;
                    Ok(vec![PlinthRun { frame, length: length_of(horizontal.length())?, bend: None }])
                }
                Some(radius) => {
                    if !radius.is_positive() {
                        return Err(PlinthError::BendRadiusNotPositive { radius: *radius });
                    }
                    let r = radius.millimetres_f64();
                    // The first leg follows the dominant world axis of the free run, the second
                    // the other one: the bend turns the corner between them.
                    let (first_axis, second_axis) = if horizontal.x.abs() >= horizontal.y.abs() {
                        (DVec3::X, DVec3::Y)
                    } else {
                        (DVec3::Y, DVec3::X)
                    };
                    let along = horizontal.dot(first_axis);
                    let across = horizontal.dot(second_axis);
                    let dir1 = if along >= 0.0 { first_axis } else { -first_axis };
                    let dir2 = if across >= 0.0 { second_axis } else { -second_axis };
                    let first = along.abs() - r;
                    let second = across.abs() - r;
                    if first <= 0.0 {
                        return Err(PlinthError::BendDoesNotFit { radius: *radius, leg: "first" });
                    }
                    if second <= 0.0 {
                        return Err(PlinthError::BendDoesNotFit { radius: *radius, leg: "second" });
                    }
                    // The arc turns from `dir1` toward the side `dir2` lies on: positive radius turns
                    // toward the frame's local `+X = Y × Z`, so take the sign from `dir2`.
                    let side = DVec3::Z.cross(dir1);
                    let sign: i64 = if side.dot(dir2) >= 0.0 { 1 } else { -1 };
                    let arc = std::f64::consts::FRAC_PI_2 * r;
                    let frame = run_frame(start, dir1)?;
                    let length = length_of(first + second + arc)?;
                    let bend = PlinthBend {
                        first_run: length_of(first)?,
                        second_run: length_of(second)?,
                        radius: Length::from_micrometres(sign.saturating_mul(radius.micrometres())),
                    };
                    Ok(vec![PlinthRun { frame, length, bend: Some(bend) }])
                }
            }
        }
    }
}

/// The placement of a panel-type plinth's panel frame for `run`: the panel's own `X` along the
/// run, `Y` up and `Z` its thickness to the side of travel, its zero corner at the run's start.
pub fn panel_placement_of(run: &PlinthRun) -> Result<Placement, PlinthError> {
    let rotation = run.frame.rotation();
    let run_z = rotation * DVec3::Z;
    let up = rotation * DVec3::Y;
    let thickness = run_z.cross(up).try_normalize().ok_or(PlinthError::FreeTooShort)?;
    let matrix = DMat3::from_cols(run_z, up, thickness);
    let quat = DQuat::from_mat3(&matrix).normalize();
    Placement::new(run.frame.translation(), quat).map_err(|_| PlinthError::FreeTooShort)
}

/// The panel bend record a bent run gives a panel-type plinth, or `None` for a straight run.
///
/// K3's wall bend's positive angle turns toward the panel's local `+Z`, which is the run's local
/// `-X`; the run's positive radius turns toward `+X`, so the panel's angle carries the opposite sign.
pub fn panel_bend_of(run: &PlinthRun, height: Length) -> Option<BentForm> {
    let bend = run.bend?;
    let sign: i64 = if bend.radius.micrometres() < 0 { -1 } else { 1 };
    let positive = Length::from_micrometres(bend.radius.micrometres().saturating_abs());
    Some(BentForm::Wall {
        leg_a: bend.first_run,
        leg_b: bend.second_run,
        angle: Degrees::from_millidegrees(90_000),
        radius: positive,
        width: height,
        symmetric: false,
        axis: BendAxis::Y,
        // A positive run radius turns toward the run's +X, the panel's -Z thickness normal.
        concave: sign > 0,
    })
}

/// The guide a profile-type plinth sweeps along for `run`.
pub fn profile_guide_of(run: &PlinthRun) -> Result<ProfileGuide, PlinthError> {
    match run.bend {
        None => ProfileGuide::straight(run.length).map_err(|_| PlinthError::FreeTooShort),
        Some(bend) => ProfileGuide::bent(bend.first_run, bend.second_run, bend.radius)
            .map_err(|_| PlinthError::BendDoesNotFit { radius: bend.radius, leg: "first" }),
    }
}

/// The default plastic plinth section: a 40 × 20 mm rectangle at the local origin.
pub fn default_plinth_section() -> Option<Path> {
    Path::rectangle(
        [Length::ZERO, Length::ZERO],
        [
            Length::from_micrometres(DEFAULT_PLINTH_SECTION_WIDTH_MM.saturating_mul(1_000)),
            Length::from_micrometres(DEFAULT_PLINTH_SECTION_HEIGHT_MM.saturating_mul(1_000)),
        ],
    )
    .ok()
}

/// The run a stored panel-type plinth stands on, decoded from its placement and size.
pub fn run_of_panel(panel: &Panel) -> Result<PlinthRun, PlinthError> {
    let frame = panel_run_frame(panel.placement(), panel.id())?;
    Ok(PlinthRun { frame, length: panel.nominal_size().length(), bend: None })
}

/// The frame of a panel-type plinth's panel from its placement.
fn panel_run_frame(placement: Placement, id: Id) -> Result<Placement, PlinthError> {
    let rotation = placement.rotation();
    let x = rotation * DVec3::X;
    let y = rotation * DVec3::Y;
    let z_run = x.try_normalize().ok_or(PlinthError::UnsupportedEntity { id })?;
    let y_up = y.try_normalize().ok_or(PlinthError::UnsupportedEntity { id })?;
    let x_run = y_up.cross(z_run).try_normalize().ok_or(PlinthError::UnsupportedEntity { id })?;
    let rotation = DQuat::from_mat3(&DMat3::from_cols(x_run, y_up, z_run)).normalize();
    Placement::new(placement.translation(), rotation).map_err(|_| PlinthError::UnsupportedEntity { id })
}

/// The run a stored bent-panel plinth stands on, decoded from its placement and form.
pub fn run_of_bent_panel(panel: &BentPanel) -> Result<PlinthRun, PlinthError> {
    let frame = panel_run_frame(panel.placement(), panel.id())?;
    let length = panel.nominal_size().length();
    let bend = match panel.form() {
        BentForm::Wall { leg_a, leg_b, radius, axis: BendAxis::Y, concave, .. } => {
            let sign: i64 = if concave { 1 } else { -1 };
            Some(PlinthBend {
                first_run: leg_a,
                second_run: leg_b,
                radius: Length::from_micrometres(sign.saturating_mul(radius.micrometres())),
            })
        }
        _ => return Err(PlinthError::UnsupportedEntity { id: panel.id() }),
    };
    Ok(PlinthRun { frame, length, bend })
}

/// The run a stored profile-type plinth stands on, decoded from its placement and guide.
pub fn run_of_profile(placement: Placement, member: &ProfileMember) -> Result<PlinthRun, PlinthError> {
    let (length, bend) = match member.guide() {
        ProfileGuide::Straight { length } => (length, None),
        ProfileGuide::Bent { length_x, length_y, radius } => {
            let arc = length_of(radius.millimetres_f64().abs() * std::f64::consts::FRAC_PI_2)?;
            let total = length_x.micrometres().saturating_add(length_y.micrometres()).saturating_add(arc.micrometres());
            (Length::from_micrometres(total), Some(PlinthBend { first_run: length_x, second_run: length_y, radius }))
        }
    };
    Ok(PlinthRun { frame: placement, length, bend })
}

/// Whether a node id names a node carrying the plinth class.
pub fn is_plinth(project: &Project, id: Id) -> bool {
    plinth_class().is_some_and(|class| project.class(id) == Some(class))
}

/// Builds one panel-type plinth's panel with `id` and `name` from a run already expressed in the
/// panel's parent frame.
pub fn build_plinth_panel(
    run: &PlinthRun,
    id: Id,
    name: impl Into<String>,
    height: Length,
    material: Option<ItemId>,
    thickness: Length,
) -> Result<Node, PlinthError> {
    if !PLINTH_HEIGHTS_MM.iter().any(|&mm| height == Length::from_micrometres(mm.saturating_mul(1_000))) {
        return Err(PlinthError::InvalidHeight { height });
    }
    let placement = panel_placement_of(run)?;
    if let Some(form) = panel_bend_of(run, height) {
        if form.shape().is_err() {
            return Err(PlinthError::BendDoesNotFit {
                radius: run.bend.map_or(Length::ZERO, |bend| bend.radius),
                leg: "second",
            });
        }
        let mut panel = BentPanel::new(id, name, form, material, thickness, placement)
            .map_err(|_| PlinthError::UnsupportedEntity { id })?;
        if let Some(class) = plinth_class() {
            let _ = panel.panel_mut().set_property(SYSTEM_CLASS, PropertyValue::class(class));
        }
        return Ok(Node::BentPanel(panel));
    }
    let nominal = PanelNominalSize::new(run.length, height).map_err(|_| PlinthError::InvalidHeight { height })?;
    let mut panel = Panel::new(id, name, nominal, material, thickness, placement)
        .map_err(|_| PlinthError::UnsupportedEntity { id })?;
    if let Some(class) = plinth_class() {
        let _ = panel.set_property(SYSTEM_CLASS, PropertyValue::class(class));
    }
    Ok(Node::Panel(panel))
}

/// Builds one profile-type plinth's member for `run` from its section contour and record.
pub fn build_plinth_profile(
    run: &PlinthRun,
    section: Path,
    record: Option<ItemId>,
) -> Result<ProfileMember, PlinthError> {
    let guide = profile_guide_of(run)?;
    ProfileMember::new(section, record, guide, SectionPlacement::IDENTITY, ProfileEnds::NONE).map_err(|_| {
        PlinthError::BendDoesNotFit { radius: run.bend.map_or(Length::ZERO, |bend| bend.radius), leg: "second" }
    })
}
