//! Commands that build a plinth as K3-Mebel builds it (N43, ADR 0355).
//!
//! `object.plinth.create` measures one run per joined line of contact — along selected facade lower
//! edges, automatically across every floor-standing product, or freely between two points, bent
//! around a corner with a radius when asked — and writes one plinth per run: a panel of K3's three
//! heights or a furniture profile whose section is the chosen plastic plinth. `object.plinth.type.set`
//! swaps a stored plinth's entity in place between the two kinds. Each command is one revision and
//! one undo entry.

use catalog::Catalogue;
use model::{Id, ItemId, Path, PlinthKind, PlinthSource, Project, ProjectError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use units::Length;

use crate::commands::{CommandError, CommandOutcome, CommandSpec, Deps};
use crate::node_cmds::{parse, validate_name};
use crate::session::Session;
use text::Message;

/// Stable id of the plinth creation command.
pub const OBJECT_PLINTH_CREATE_ID: &str = "object.plinth.create";

/// User-facing label of the plinth creation command.
pub const OBJECT_PLINTH_CREATE_LABEL: Message = Message::CmdCreatePlinth;

/// Stable id of the plinth kind change command.
pub const OBJECT_PLINTH_TYPE_SET_ID: &str = "object.plinth.type.set";

/// User-facing label of the plinth kind change command.
pub const OBJECT_PLINTH_TYPE_SET_LABEL: Message = Message::CmdSetPlinthType;

/// Parameters for `object.plinth.create`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectPlinthCreate {
    /// Id of the container that receives the plinth (or plinths, one per joined run).
    pub parent: Id,
    /// Base name; a second run takes the next free name beside it.
    pub name: String,
    /// Where the run comes from: selected facade lower edges, every floor-standing product, or two
    /// free points.
    pub source: PlinthSource,
    /// The kind of long member: a panel of K3's heights or a furniture profile.
    pub kind: PlinthKind,
    /// Section contour for a profile plinth, when no catalogue record is named.
    #[serde(default)]
    pub section: Option<Path>,
    /// Panel-body catalogue material for a panel plinth; its record carries the thickness.
    #[serde(default)]
    pub material: Option<ItemId>,
    /// Panel thickness when no material is named, or an explicit panel body thickness.
    #[serde(default)]
    pub thickness: Option<Length>,
}

/// The `object.plinth.create` command.
pub(crate) const OBJECT_PLINTH_CREATE: CommandSpec = CommandSpec::new::<ObjectPlinthCreate>(
    OBJECT_PLINTH_CREATE_ID,
    OBJECT_PLINTH_CREATE_LABEL,
    object_plinth_create_enabled,
    object_plinth_create_run,
);

/// Parameters for `object.plinth.type.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectPlinthTypeSet {
    /// The plinth node whose kind changes.
    pub object: Id,
    /// The new kind.
    pub kind: PlinthKind,
    /// Section contour for a profile kind, when no catalogue record is named.
    #[serde(default)]
    pub section: Option<Path>,
    /// Panel-body catalogue material for a panel kind.
    #[serde(default)]
    pub material: Option<ItemId>,
    /// Panel thickness when no material is named.
    #[serde(default)]
    pub thickness: Option<Length>,
}

/// The `object.plinth.type.set` command.
pub(crate) const OBJECT_PLINTH_TYPE_SET: CommandSpec = CommandSpec::new::<ObjectPlinthTypeSet>(
    OBJECT_PLINTH_TYPE_SET_ID,
    OBJECT_PLINTH_TYPE_SET_LABEL,
    object_plinth_type_set_enabled,
    object_plinth_type_set_run,
);

/// The resolved section and panel body one plinth request names.
struct PlinthParts {
    section: Option<Path>,
    material: Option<ItemId>,
    thickness: Length,
}

/// Resolves a plinth request against the catalogue: a profile record's rectangular section, a
/// panel board's thickness, or the defaults (a 40 × 20 mm plastic plinth section, an 18 mm panel).
fn resolve_parts(
    kind: &PlinthKind,
    section: Option<&Path>,
    material: Option<ItemId>,
    thickness: Option<Length>,
    catalogue: &Catalogue,
) -> Result<PlinthParts, String> {
    match kind {
        PlinthKind::Panel { .. } => {
            if section.is_some() {
                return Err("a panel plinth takes no section contour".into());
            }
            let (resolved_material, resolved_thickness) = match material {
                Some(item) => {
                    let board = catalogue
                        .board(item)
                        .ok_or_else(|| format!("catalogue record {item} is not a board with a thickness"))?;
                    (Some(item), board.thickness)
                }
                None => {
                    let thickness = thickness
                        .unwrap_or(Length::from_micrometres(model::DEFAULT_PLINTH_THICKNESS_MM.saturating_mul(1_000)));
                    if !thickness.is_positive() || thickness.micrometres() > model::Panel::MAX_THICKNESS.micrometres() {
                        return Err(format!(
                            "a panel plinth's thickness must be positive and at most one metre, got {thickness}"
                        ));
                    }
                    (None, thickness)
                }
            };
            Ok(PlinthParts { section: None, material: resolved_material, thickness: resolved_thickness })
        }
        PlinthKind::Profile { record } => {
            if material.is_some() || thickness.is_some() {
                return Err("a profile plinth takes a section and a catalogue record, not a panel material".into());
            }
            match (section, record) {
                (Some(path), None) => {
                    Ok(PlinthParts { section: Some(path.clone()), material: None, thickness: Length::ZERO })
                }
                (None, Some(item)) => {
                    let profile = catalogue
                        .profile(*item)
                        .ok_or_else(|| format!("catalogue record {item} is not a profile with a section"))?;
                    let depth =
                        profile.thickness.ok_or_else(|| format!("profile record {item} states no section depth"))?;
                    if !profile.width.is_positive() || !depth.is_positive() {
                        return Err(format!("profile record {item} states a non-positive section"));
                    }
                    let path = Path::rectangle([Length::ZERO, Length::ZERO], [profile.width, depth])
                        .map_err(|error| format!("profile record {item} has no usable section: {error}"))?;
                    Ok(PlinthParts { section: Some(path), material: None, thickness: Length::ZERO })
                }
                (Some(_), Some(_)) => {
                    Err("name either a section contour or a catalogue profile record, not both".into())
                }
                (None, None) => {
                    let path = model::default_plinth_section()
                        .ok_or_else(|| "the default plinth section could not be built".to_owned())?;
                    Ok(PlinthParts { section: Some(path), material: None, thickness: Length::ZERO })
                }
            }
        }
    }
}

/// Whether the requested kind is one a plinth may take: a profile, or a panel of K3's three
/// heights.
fn kind_is_valid(kind: &PlinthKind) -> bool {
    match kind {
        PlinthKind::Panel { height } => {
            model::PLINTH_HEIGHTS_MM.iter().any(|&mm| *height == Length::from_micrometres(mm.saturating_mul(1_000)))
        }
        PlinthKind::Profile { .. } => true,
    }
}

fn object_plinth_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectPlinthCreate>(params, OBJECT_PLINTH_CREATE_ID) else {
        return false;
    };
    if params.name.trim().is_empty() || !session.project().is_container(params.parent) || !kind_is_valid(&params.kind) {
        return false;
    }
    if resolve_parts(&params.kind, params.section.as_ref(), params.material, params.thickness, session.catalogue())
        .is_err()
    {
        return false;
    }
    model::plinth_runs(session.project(), &params.source).is_ok()
}

fn object_plinth_create_run(
    project: &mut Project,
    deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectPlinthCreate>(params, OBJECT_PLINTH_CREATE_ID)?;
    validate_name(&params.name, OBJECT_PLINTH_CREATE_ID)?;
    if !project.is_container(params.parent) {
        return Err(ProjectError::ContainerNotFound { id: params.parent }.into());
    }
    let invalid = |message: String| CommandError::InvalidParams { command: OBJECT_PLINTH_CREATE_ID, message };
    let parts = resolve_parts(&params.kind, params.section.as_ref(), params.material, params.thickness, deps.catalogue)
        .map_err(invalid)?;
    let ids = project
        .add_plinths(
            params.parent,
            &params.name,
            &params.source,
            &params.kind,
            parts.section,
            parts.material,
            parts.thickness,
        )
        .map_err(|error| match error {
            ProjectError::InvalidPlinth(error) => invalid(error.to_string()),
            other => CommandError::from(other),
        })?;
    ids.first().copied().map(CommandOutcome::created).ok_or_else(|| invalid("the source measured no plinth run".into()))
}

fn object_plinth_type_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectPlinthTypeSet>(params, OBJECT_PLINTH_TYPE_SET_ID) else {
        return false;
    };
    if !model::is_plinth(session.project(), params.object) || !kind_is_valid(&params.kind) {
        return false;
    }
    let Ok(section) =
        resolve_parts(&params.kind, params.section.as_ref(), params.material, params.thickness, session.catalogue())
    else {
        return false;
    };
    let _ = section;
    session.project().plinth_run(params.object).is_ok()
}

fn object_plinth_type_set_run(
    project: &mut Project,
    deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectPlinthTypeSet>(params, OBJECT_PLINTH_TYPE_SET_ID)?;
    let invalid = |message: String| CommandError::InvalidParams { command: OBJECT_PLINTH_TYPE_SET_ID, message };
    let parts = resolve_parts(&params.kind, params.section.as_ref(), params.material, params.thickness, deps.catalogue)
        .map_err(invalid)?;
    project.set_plinth_kind(params.object, &params.kind, parts.section, parts.material, parts.thickness).map_err(
        |error| match error {
            ProjectError::InvalidPlinth(error) => invalid(error.to_string()),
            other => CommandError::from(other),
        },
    )?;
    Ok(CommandOutcome::changed())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::commands::CommandRegistry;
    use geom::{DMat3, DQuat, DVec3};
    use model::{
        ClassCode, Container, Geometry, PanelNominalSize, PanelType, Placement, Project, PropertyValue, SYSTEM_CLASS,
    };
    use testkit::{millimetres, sample_catalog, sample_project};

    fn class(text: &str) -> ClassCode {
        text.parse().expect("a class code")
    }

    /// A panel standing upright on the floor: its length along world `X`, its width up and its
    /// thickness along world `-Y`.
    fn facade_placement(x: i64) -> Placement {
        let rotation = DMat3::from_cols(DVec3::X, DVec3::Z, DVec3::new(0.0, -1.0, 0.0));
        Placement::new(DVec3::new(x as f64, 0.0, 0.0), DQuat::from_mat3(&rotation)).expect("a placement")
    }

    /// A floor-standing product at `x` with one facade panel of `width` millimetres resting on the
    /// floor; answers the facade panel's id.
    fn floor_product(project: &mut Project, name: &str, x: i64, width: i64) -> Id {
        let root = project.root().id();
        let envelope =
            model::Envelope::new(millimetres(width), millimetres(500), millimetres(850)).expect("an envelope");
        let placement = Placement::new(DVec3::new(x as f64, 0.0, 0.0), DQuat::IDENTITY).expect("a product placement");
        let container =
            project.add_product(root, name, class("10.01"), envelope, placement).expect("a floor-standing cabinet");
        let facade = project
            .add_panel_of_kind(
                container,
                "Facade",
                PanelNominalSize::new(millimetres(width), millimetres(720)).expect("a facade size"),
                None,
                millimetres(18),
                facade_placement(0),
                PanelType::Shelf,
            )
            .expect("a facade panel");
        project.set_property(facade, SYSTEM_CLASS, PropertyValue::class(class("10.20"))).expect("the facade class");
        facade
    }

    fn create_params(parent: Id, source: PlinthSource, kind: PlinthKind) -> Value {
        serde_json::to_value(ObjectPlinthCreate {
            parent,
            name: "Plinth".to_owned(),
            source,
            kind,
            section: None,
            material: None,
            thickness: None,
        })
        .expect("params")
    }

    #[test]
    fn a_plinth_along_two_adjacent_facades_joins_into_one_panel_of_k3s_height() {
        let mut project = sample_project();
        let root = project.root().id();
        let a = floor_product(&mut project, "Base A", 0, 400);
        let b = floor_product(&mut project, "Base B", 400, 400);
        let mut session = Session::with_directory(project, sample_catalog());
        let before = session.project().revision();
        let params = create_params(
            root,
            PlinthSource::Facades { panels: vec![a, b] },
            PlinthKind::Panel { height: millimetres(100) },
        );
        let spec = CommandRegistry::new().get(OBJECT_PLINTH_CREATE_ID).expect("registered");
        assert!(spec.enabled(&session, &params));
        let id =
            session.dispatch(OBJECT_PLINTH_CREATE_ID, &params).expect("build the plinth").created_id().expect("id");
        assert_eq!(session.project().revision(), before.checked_next().expect("one revision"));
        let panel = session.project().panel(id).expect("a panel plinth");
        assert_eq!(panel.nominal_size().length(), millimetres(800), "the two runs joined end to end");
        assert_eq!(panel.nominal_size().width(), millimetres(100), "K3's 100 mm plinth height");
        assert_eq!(session.project().class(id), Some(class("20.02")), "the plinth class");
        session.undo().expect("one undo");
        assert!(session.project().panel(id).is_none(), "the plinth is gone");
    }

    #[test]
    fn an_automatic_plinth_joins_two_floor_standing_cabinets_and_a_free_bent_one_follows_its_arc() {
        let mut project = sample_project();
        let root = project.root().id();
        floor_product(&mut project, "Cabinet A", 0, 500);
        floor_product(&mut project, "Cabinet B", 500, 500);
        let mut session = Session::with_directory(project, sample_catalog());
        let params = create_params(root, PlinthSource::Automatic, PlinthKind::Panel { height: millimetres(120) });
        let id =
            session.dispatch(OBJECT_PLINTH_CREATE_ID, &params).expect("build automatically").created_id().expect("id");
        let panel = session.project().panel(id).expect("a panel plinth");
        assert_eq!(panel.nominal_size().length(), millimetres(1_000), "the two cabinets' plinths joined");
        assert_eq!(panel.nominal_size().width(), millimetres(120), "K3's 120 mm class");
        session.undo().expect("one undo takes the whole automatic build back");

        // A free bent profile plinth from two points around a corner with a radius follows the arc.
        let params = create_params(
            root,
            PlinthSource::Free {
                start: [millimetres(0), millimetres(0), Length::ZERO],
                end: [millimetres(600), millimetres(400), Length::ZERO],
                bend_radius: Some(millimetres(100)),
            },
            PlinthKind::Profile { record: None },
        );
        let id = session
            .dispatch(OBJECT_PLINTH_CREATE_ID, &params)
            .expect("build the bent plinth")
            .created_id()
            .expect("id");
        let object = session.project().object(id).expect("a profile plinth");
        let member = object.geometry().as_profile().expect("a furniture profile");
        match member.guide() {
            model::ProfileGuide::Bent { length_x, length_y, radius } => {
                assert_eq!(length_x, millimetres(500), "the first leg after the 100 mm radius");
                assert_eq!(length_y, millimetres(300), "the second leg after the 100 mm arc");
                assert_eq!(radius.micrometres().abs(), 100_000, "the quarter arc radius");
            }
            other => panic!("a bent run built a straight profile: {other:?}"),
        }
        let arc = 100.0 * std::f64::consts::FRAC_PI_2;
        let developed = member.developed_length().millimetres_f64();
        assert!((developed - (500.0 + 300.0 + arc)).abs() < 1.0, "developed length {developed}");
        // The body follows the arc: in the profile's own frame the arc swings the run to local x =
        // 400 mm and z = 600 mm, where a straight 1000 mm run would stay at x = 0.
        let mesh = mesh::evaluate_profile_member(member).expect("the bent body's mesh");
        let (_, max) = mesh.bounds_micrometres();
        assert!(max[0] >= 399_000 && max[2] >= 599_000, "the arc swings the run to (400, *, 600): {max:?}");
        assert_eq!(session.project().class(id), Some(class("20.02")));
    }

    #[test]
    fn changing_the_kind_swaps_the_entity_in_place_in_one_undo_entry() {
        let mut project = sample_project();
        let root = project.root().id();
        let facade = floor_product(&mut project, "Cabinet", 0, 600);
        let mut session = Session::with_directory(project, sample_catalog());
        let create = create_params(
            root,
            PlinthSource::Facades { panels: vec![facade] },
            PlinthKind::Panel { height: millimetres(150) },
        );
        let id = session.dispatch(OBJECT_PLINTH_CREATE_ID, &create).expect("a panel plinth").created_id().expect("id");
        let name = session.project().panel(id).expect("panel").name().to_owned();
        // Swap the panel for the furniture profile of the same run.
        let swap = serde_json::to_value(ObjectPlinthTypeSet {
            object: id,
            kind: PlinthKind::Profile { record: None },
            section: None,
            material: None,
            thickness: None,
        })
        .expect("params");
        let spec = CommandRegistry::new().get(OBJECT_PLINTH_TYPE_SET_ID).expect("registered");
        assert!(spec.enabled(&session, &swap));
        let before = session.project().revision();
        session.dispatch(OBJECT_PLINTH_TYPE_SET_ID, &swap).expect("swap to a profile");
        assert_eq!(session.project().revision(), before.checked_next().expect("one revision"));
        assert!(session.project().panel(id).is_none(), "the panel entity is gone");
        let object = session.project().object(id).expect("a profile plinth under the same id");
        assert_eq!(object.name(), name, "the node keeps its name");
        let member = object.geometry().as_profile().expect("a furniture profile");
        assert_eq!(member.developed_length(), millimetres(600), "the same run length");
        assert_eq!(session.project().class(id), Some(class("20.02")), "and its class");
        session.undo().expect("one undo brings the panel back");
        assert!(session.project().panel(id).is_some(), "the panel is back");
        assert!(session.project().object(id).is_none());
        // And back to a panel of another K3 height.
        session.dispatch(OBJECT_PLINTH_TYPE_SET_ID, &swap).expect("swap to the profile again");
        let back = serde_json::to_value(ObjectPlinthTypeSet {
            object: id,
            kind: PlinthKind::Panel { height: millimetres(100) },
            section: None,
            material: None,
            thickness: None,
        })
        .expect("params");
        session.dispatch(OBJECT_PLINTH_TYPE_SET_ID, &back).expect("swap back to a panel");
        let panel = session.project().panel(id).expect("a panel plinth again");
        assert_eq!(panel.nominal_size().width(), millimetres(100));
        assert_eq!(panel.nominal_size().length(), millimetres(600));
    }

    #[test]
    fn a_missing_or_unfilled_contact_edge_is_a_named_refusal() {
        let mut project = sample_project();
        let root = project.root().id();
        let facade = floor_product(&mut project, "Cabinet", 0, 600);
        // A panel that is no facade: the sample shelf carries no class.
        let shelf = project.root().children().iter().find_map(|node| match node {
            model::Node::Panel(panel) if panel.id() != facade => Some(panel.id()),
            _ => None,
        });
        let shelf = shelf.expect("the sample has a shelf");
        let mut session = Session::with_directory(project, sample_catalog());
        let spec = CommandRegistry::new().get(OBJECT_PLINTH_CREATE_ID).expect("registered");
        let no_facade = create_params(
            root,
            PlinthSource::Facades { panels: vec![shelf] },
            PlinthKind::Panel { height: millimetres(100) },
        );
        assert!(!spec.enabled(&session, &no_facade), "a panel that is no facade is refused");
        let revision = session.project().revision();
        let error = session.dispatch(OBJECT_PLINTH_CREATE_ID, &no_facade).expect_err("refused");
        assert!(error.to_string().contains("not a facade"), "{error}");
        assert_eq!(session.project().revision(), revision, "a refusal writes nothing");
        // No facades at all in an empty scene.
        let mut empty = Project::new(Container::new(root, "Root", Placement::IDENTITY, Vec::new())).expect("a root");
        let _ = &mut empty;
        let mut empty_session = Session::with_directory(empty, sample_catalog());
        let automatic = create_params(root, PlinthSource::Automatic, PlinthKind::Panel { height: millimetres(100) });
        assert!(!spec.enabled(&empty_session, &automatic), "no facade means no plinth");
        let error = empty_session.dispatch(OBJECT_PLINTH_CREATE_ID, &automatic).expect_err("refused");
        assert!(error.to_string().contains("no facade lower edge"), "{error}");
        // A height that is not one of K3's three.
        let bad_height = create_params(
            root,
            PlinthSource::Facades { panels: vec![facade] },
            PlinthKind::Panel { height: millimetres(90) },
        );
        assert!(!spec.enabled(&session, &bad_height), "only 100, 120 and 150 mm panels");
        // A bend radius that leaves no straight run.
        let bad_bend = create_params(
            root,
            PlinthSource::Free {
                start: [Length::ZERO, Length::ZERO, Length::ZERO],
                end: [millimetres(200), millimetres(100), Length::ZERO],
                bend_radius: Some(millimetres(150)),
            },
            PlinthKind::Profile { record: None },
        );
        assert!(!spec.enabled(&session, &bad_bend), "the radius does not fit the run");
        let _ = Geometry::Profile;
    }
}
