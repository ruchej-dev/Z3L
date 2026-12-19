//! Commands that create and edit a profile linear member: a section swept along a straight or
//! bent guide (N42, ADR 0349).
//!
//! Four commands, each one revision and one undo entry: `object.profile.create` builds the object
//! from an inline closed contour or a catalogue profile record's rectangular section, and
//! `object.profile.guide.set`, `object.profile.section.set` and `object.profile.ends.set` replace
//! one part of the record. The section geometry is validated before the document changes, so a
//! contour that cannot sweep is a named refusal and never a body that evaluates to nothing.

use catalog::Catalogue;
use model::{
    Geometry, Id, ItemId, Path, Placement, ProfileEnds, ProfileGuide, ProfileMember, Project, ProjectError,
    SectionPlacement,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use units::{Degrees, Length};

use crate::commands::{CommandError, CommandOutcome, CommandSpec, Deps};
use crate::node_cmds::{parse, validate_name};
use crate::session::Session;
use text::Message;

/// Stable id of the profile creation command.
pub const OBJECT_PROFILE_CREATE_ID: &str = "object.profile.create";

/// User-facing label of the profile creation command.
pub const OBJECT_PROFILE_CREATE_LABEL: Message = Message::CmdCreateProfile;

/// Stable id of the guide replacement command.
pub const OBJECT_PROFILE_GUIDE_SET_ID: &str = "object.profile.guide.set";

/// User-facing label of the guide replacement command.
pub const OBJECT_PROFILE_GUIDE_SET_LABEL: Message = Message::CmdSetProfileGuide;

/// Stable id of the section placement replacement command.
pub const OBJECT_PROFILE_SECTION_SET_ID: &str = "object.profile.section.set";

/// User-facing label of the section placement replacement command.
pub const OBJECT_PROFILE_SECTION_SET_LABEL: Message = Message::CmdSetProfileSection;

/// Stable id of the section contour replacement command.
pub const OBJECT_PROFILE_CONTOUR_SET_ID: &str = "object.profile.contour.set";

/// User-facing label of the section contour replacement command.
pub const OBJECT_PROFILE_CONTOUR_SET_LABEL: Message = Message::CmdSetProfileContour;

/// Stable id of the end treatment replacement command.
pub const OBJECT_PROFILE_ENDS_SET_ID: &str = "object.profile.ends.set";

/// Stable id of the tangent orientation replacement command.
pub const OBJECT_PROFILE_ORIENTATION_SET_ID: &str = "object.profile.orientation.set";

/// User-facing label of the tangent orientation replacement command.
pub const OBJECT_PROFILE_ORIENTATION_SET_LABEL: Message = Message::CmdSetProfileOrientation;

/// User-facing label of the end treatment replacement command.
pub const OBJECT_PROFILE_ENDS_SET_LABEL: Message = Message::CmdSetProfileEnds;

/// Parameters for `object.profile.create`.
///
/// The section comes either as an inline closed `Path` or as a catalogue profile record; exactly
/// one of the two must be given. A record's rectangular section is width × depth from the
/// catalogue snapshot and the record id is kept beside the contour for the order package.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectProfileCreate {
    /// Id of the container that receives the new object.
    pub parent: Id,
    /// User-visible name; it must contain a non-whitespace character.
    pub name: String,
    /// Placement of the profile's local frame: its origin sits at the start of the guide.
    pub placement: Placement,
    /// Closed section contour in the profile's local `XY` plane, before the section placement.
    #[serde(default)]
    pub section: Option<Path>,
    /// Catalogue profile record whose section rectangle builds the contour.
    #[serde(default)]
    pub record: Option<ItemId>,
    /// The straight or bent guide the section is swept along.
    pub guide: ProfileGuide,
    /// Where the section stands in its own plane; mirrors, turn and offset all zero when absent.
    #[serde(default)]
    pub section_placement: SectionPlacement,
    /// Fixed angle of the section plane to the guide tangent; perpendicular when absent.
    #[serde(default)]
    pub orientation: Degrees,
    /// Trims and end cuts; both ends square and untrimmed when absent.
    #[serde(default)]
    pub ends: ProfileEnds,
}

/// The `object.profile.create` command.
pub(crate) const OBJECT_PROFILE_CREATE: CommandSpec = CommandSpec::new::<ObjectProfileCreate>(
    OBJECT_PROFILE_CREATE_ID,
    OBJECT_PROFILE_CREATE_LABEL,
    object_profile_create_enabled,
    object_profile_create_run,
);

/// Resolves the section a create request names, or the sentence naming what is missing.
fn resolve_section(
    section: Option<&Path>,
    record: Option<ItemId>,
    catalogue: &Catalogue,
) -> Result<(Path, Option<ItemId>), String> {
    match (section, record) {
        (Some(path), None) => Ok((path.clone(), None)),
        (None, Some(item)) => {
            let profile = catalogue
                .profile(item)
                .ok_or_else(|| format!("catalogue record {item} is not a profile with a section"))?;
            let depth = profile.thickness.ok_or_else(|| format!("profile record {item} states no section depth"))?;
            if !profile.width.is_positive() || !depth.is_positive() {
                return Err(format!("profile record {item} states a non-positive section"));
            }
            let path = Path::rectangle([Length::ZERO, Length::ZERO], [profile.width, depth])
                .map_err(|error| format!("profile record {item} has no usable section: {error}"))?;
            Ok((path, Some(item)))
        }
        (Some(_), Some(_)) => Err("name either a section contour or a profile record, not both".into()),
        (None, None) => Err("a profile member needs a section contour or a catalogue profile record".into()),
    }
}

fn object_profile_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectProfileCreate>(params, OBJECT_PROFILE_CREATE_ID) else {
        return false;
    };
    if params.name.trim().is_empty() || !session.project().is_container(params.parent) {
        return false;
    }
    let Ok((section, record)) = resolve_section(params.section.as_ref(), params.record, session.catalogue()) else {
        return false;
    };
    build_member(section, record, &params).is_ok()
}

/// Builds the member a create request describes, validating the orientation with the rest.
fn build_member(
    section: Path,
    record: Option<ItemId>,
    params: &ObjectProfileCreate,
) -> Result<ProfileMember, crate::CommandError> {
    let mut member =
        ProfileMember::new(section, record, params.guide, params.section_placement, params.ends).map_err(|error| {
            crate::CommandError::InvalidParams { command: OBJECT_PROFILE_CREATE_ID, message: error.to_string() }
        })?;
    member.set_orientation(params.orientation).map_err(|error| crate::CommandError::InvalidParams {
        command: OBJECT_PROFILE_CREATE_ID,
        message: error.to_string(),
    })?;
    Ok(member)
}

fn object_profile_create_run(
    project: &mut Project,
    deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectProfileCreate>(params, OBJECT_PROFILE_CREATE_ID)?;
    validate_name(&params.name, OBJECT_PROFILE_CREATE_ID)?;
    if !project.is_container(params.parent) {
        return Err(ProjectError::ContainerNotFound { id: params.parent }.into());
    }
    let invalid = |message: String| CommandError::InvalidParams { command: OBJECT_PROFILE_CREATE_ID, message };
    let (section, record) = resolve_section(params.section.as_ref(), params.record, deps.catalogue).map_err(invalid)?;
    let member = build_member(section, record, &params)?;
    let id = project.add_object(params.parent, params.name, params.placement, Geometry::Profile(member))?;
    Ok(CommandOutcome::created(id))
}

/// Parameters for `object.profile.guide.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectProfileGuideSet {
    /// The profile member whose guide changes.
    pub object: Id,
    /// The straight or bent guide to store.
    pub guide: ProfileGuide,
}

/// The `object.profile.guide.set` command.
pub(crate) const OBJECT_PROFILE_GUIDE_SET: CommandSpec = CommandSpec::new::<ObjectProfileGuideSet>(
    OBJECT_PROFILE_GUIDE_SET_ID,
    OBJECT_PROFILE_GUIDE_SET_LABEL,
    object_profile_guide_set_enabled,
    object_profile_guide_set_run,
);

fn object_profile_guide_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectProfileGuideSet>(params, OBJECT_PROFILE_GUIDE_SET_ID) else {
        return false;
    };
    session.project().object_profile(params.object).is_ok_and(|member| {
        let mut updated = member.clone();
        updated.set_guide(params.guide).is_ok()
    })
}

fn object_profile_guide_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectProfileGuideSet>(params, OBJECT_PROFILE_GUIDE_SET_ID)?;
    project.set_object_profile_guide(params.object, params.guide)?;
    Ok(CommandOutcome::changed())
}

/// Parameters for `object.profile.section.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectProfileSectionSet {
    /// The profile member whose section placement changes.
    pub object: Id,
    /// Mirrors, turn and offset of the section in its own plane.
    pub placement: SectionPlacement,
}

/// The `object.profile.section.set` command.
pub(crate) const OBJECT_PROFILE_SECTION_SET: CommandSpec = CommandSpec::new::<ObjectProfileSectionSet>(
    OBJECT_PROFILE_SECTION_SET_ID,
    OBJECT_PROFILE_SECTION_SET_LABEL,
    object_profile_section_set_enabled,
    object_profile_section_set_run,
);

fn object_profile_section_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectProfileSectionSet>(params, OBJECT_PROFILE_SECTION_SET_ID) else {
        return false;
    };
    session.project().object_profile(params.object).is_ok_and(|member| {
        let mut updated = member.clone();
        updated.set_placement(params.placement).is_ok()
    })
}

fn object_profile_section_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectProfileSectionSet>(params, OBJECT_PROFILE_SECTION_SET_ID)?;
    project.set_object_profile_section(params.object, params.placement)?;
    Ok(CommandOutcome::changed())
}

/// Parameters for `object.profile.contour.set`.
///
/// The new section comes as an inline closed contour or a catalogue profile record, exactly one of
/// the two, as at creation. Replacing the section keeps the guide, the section placement and the
/// ends of the member.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectProfileContourSet {
    /// The profile member whose section contour changes.
    pub object: Id,
    /// Closed section contour in the profile's local `XY` plane, before the section placement.
    #[serde(default)]
    pub section: Option<Path>,
    /// Catalogue profile record whose section rectangle builds the contour.
    #[serde(default)]
    pub record: Option<ItemId>,
}

/// The `object.profile.contour.set` command.
pub(crate) const OBJECT_PROFILE_CONTOUR_SET: CommandSpec = CommandSpec::new::<ObjectProfileContourSet>(
    OBJECT_PROFILE_CONTOUR_SET_ID,
    OBJECT_PROFILE_CONTOUR_SET_LABEL,
    object_profile_contour_set_enabled,
    object_profile_contour_set_run,
);

fn object_profile_contour_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectProfileContourSet>(params, OBJECT_PROFILE_CONTOUR_SET_ID) else {
        return false;
    };
    let Ok((section, record)) = resolve_section(params.section.as_ref(), params.record, session.catalogue()) else {
        return false;
    };
    session.project().object_profile(params.object).is_ok_and(|member| {
        let mut updated = member.clone();
        updated.set_section(section, record).is_ok()
    })
}

fn object_profile_contour_set_run(
    project: &mut Project,
    deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectProfileContourSet>(params, OBJECT_PROFILE_CONTOUR_SET_ID)?;
    let invalid = |message: String| CommandError::InvalidParams { command: OBJECT_PROFILE_CONTOUR_SET_ID, message };
    let (section, record) = resolve_section(params.section.as_ref(), params.record, deps.catalogue).map_err(invalid)?;
    project.set_object_profile_contour(params.object, section, record)?;
    Ok(CommandOutcome::changed())
}

/// Parameters for `object.profile.orientation.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectProfileOrientationSet {
    /// The profile member whose tangent orientation changes.
    pub object: Id,
    /// Fixed angle of the section plane to the guide tangent, within ±89°.
    pub orientation: Degrees,
}

/// The `object.profile.orientation.set` command.
pub(crate) const OBJECT_PROFILE_ORIENTATION_SET: CommandSpec = CommandSpec::new::<ObjectProfileOrientationSet>(
    OBJECT_PROFILE_ORIENTATION_SET_ID,
    OBJECT_PROFILE_ORIENTATION_SET_LABEL,
    object_profile_orientation_set_enabled,
    object_profile_orientation_set_run,
);

fn object_profile_orientation_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectProfileOrientationSet>(params, OBJECT_PROFILE_ORIENTATION_SET_ID) else {
        return false;
    };
    session.project().object_profile(params.object).is_ok_and(|member| {
        let mut updated = member.clone();
        updated.set_orientation(params.orientation).is_ok()
    })
}

fn object_profile_orientation_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectProfileOrientationSet>(params, OBJECT_PROFILE_ORIENTATION_SET_ID)?;
    project.set_object_profile_orientation(params.object, params.orientation)?;
    Ok(CommandOutcome::changed())
}

/// Parameters for `object.profile.ends.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectProfileEndsSet {
    /// The profile member whose ends change.
    pub object: Id,
    /// Trims and end cuts for the two ends.
    pub ends: ProfileEnds,
}

/// The `object.profile.ends.set` command.
pub(crate) const OBJECT_PROFILE_ENDS_SET: CommandSpec = CommandSpec::new::<ObjectProfileEndsSet>(
    OBJECT_PROFILE_ENDS_SET_ID,
    OBJECT_PROFILE_ENDS_SET_LABEL,
    object_profile_ends_set_enabled,
    object_profile_ends_set_run,
);

fn object_profile_ends_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<ObjectProfileEndsSet>(params, OBJECT_PROFILE_ENDS_SET_ID) else {
        return false;
    };
    session.project().object_profile(params.object).is_ok_and(|member| {
        let mut updated = member.clone();
        updated.set_ends(params.ends).is_ok()
    })
}

fn object_profile_ends_set_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<ObjectProfileEndsSet>(params, OBJECT_PROFILE_ENDS_SET_ID)?;
    project.set_object_profile_ends(params.object, params.ends)?;
    Ok(CommandOutcome::changed())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::commands::CommandRegistry;
    use catalog::{Currency, Starter};
    use model::{EndCut, EndTreatment, Path, ProfileEnds, ProfileGuide, SectionPlacement};
    use testkit::{millimetres, sample_catalog, sample_project};
    use units::Degrees;

    fn section() -> Path {
        Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(40), millimetres(20)]).expect("a section")
    }

    fn create_params(session: &Session, name: &str, guide: ProfileGuide) -> Value {
        serde_json::to_value(ObjectProfileCreate {
            parent: session.project().root().id(),
            name: name.to_owned(),
            placement: Placement::IDENTITY,
            section: Some(section()),
            record: None,
            guide,
            section_placement: SectionPlacement::IDENTITY,
            orientation: Degrees::ZERO,
            ends: ProfileEnds::NONE,
        })
        .expect("params serialize")
    }

    #[test]
    fn creating_a_profile_member_is_one_undo_entry_and_a_derived_body() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let guide = ProfileGuide::straight(millimetres(600)).expect("a straight guide");
        let params = create_params(&session, "Plinth run", guide);
        let spec = CommandRegistry::new().get(OBJECT_PROFILE_CREATE_ID).expect("registered");
        assert!(spec.enabled(&session, &params));
        let before = session.project().revision();
        let id = session
            .dispatch(OBJECT_PROFILE_CREATE_ID, &params)
            .expect("create the profile")
            .created_id()
            .expect("the created id");
        assert_eq!(session.project().revision(), before.checked_next().expect("one revision"));
        let stored = session.project().object_profile(id).expect("a profile member");
        assert_eq!(stored.guide(), guide);
        assert_eq!(stored.record(), None);
        assert_eq!(stored.developed_length(), millimetres(600));
        // The derived mesh is the one the viewport draws: 40 × 20 section over 600 mm.
        let mesh = mesh::evaluate_profile_member(stored).expect("the swept mesh");
        assert!(!mesh.faces().is_empty(), "the profile has a mesh");
        session.undo().expect("undo removes the object");
        assert!(session.project().object(id).is_none(), "the object is gone");
        session.redo().expect("redo brings it back");
        assert!(session.project().object_profile(id).is_ok(), "the profile is back");
    }

    #[test]
    fn a_catalogue_profile_record_supplies_the_rectangular_section() {
        let catalog = Starter::new()
            .profile(103, "Oak cornice", millimetres(2780), millimetres(40), millimetres(20))
            .currency(Currency::new("RUB", 100).ok())
            .catalogue()
            .expect("the package builds");
        let mut session = Session::with_directory(sample_project(), catalog);
        let item = ItemId::new(1, 103).expect("the profile record");
        assert!(session.catalogue().profile(item).is_some(), "the record is a profile");
        let params = serde_json::to_value(ObjectProfileCreate {
            parent: session.project().root().id(),
            name: "Cornice".to_owned(),
            placement: Placement::IDENTITY,
            section: None,
            record: Some(item),
            guide: ProfileGuide::straight(millimetres(300)).expect("a straight guide"),
            section_placement: SectionPlacement::IDENTITY,
            orientation: Degrees::ZERO,
            ends: ProfileEnds::NONE,
        })
        .expect("params serialize");
        let id = session.dispatch(OBJECT_PROFILE_CREATE_ID, &params).expect("create").created_id().expect("id");
        let stored = session.project().object_profile(id).expect("a profile member");
        assert_eq!(stored.record(), Some(item), "the record id is kept for the order package");
        let (min, max) = stored.section().bounds_micrometres();
        assert_eq!(max[0] - min[0], 40_000, "the record's section width");
        assert_eq!(max[1] - min[1], 20_000, "the record's section depth");
        // Both or neither is a named refusal, not a silent pick.
        let mut both = params.clone();
        both["section"] = serde_json::to_value(section()).expect("a section");
        let loose = CommandRegistry::new().get(OBJECT_PROFILE_CREATE_ID).expect("registered");
        assert!(!loose.enabled(&session, &both), "both a section and a record is refused");
        let mut neither = params.clone();
        neither["record"] = Value::Null;
        assert!(!loose.enabled(&session, &neither), "a profile needs a section or a record");
        assert!(session.dispatch(OBJECT_PROFILE_CREATE_ID, &neither).is_err());
    }

    #[test]
    fn each_profile_edit_is_one_undo_entry_and_refuses_what_cannot_sweep() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let straight = ProfileGuide::straight(millimetres(600)).expect("a straight guide");
        let id = session
            .dispatch(OBJECT_PROFILE_CREATE_ID, &create_params(&session, "Plinth run", straight))
            .expect("create")
            .created_id()
            .expect("id");
        let registry = CommandRegistry::new();
        let guide_spec = registry.get(OBJECT_PROFILE_GUIDE_SET_ID).expect("registered");
        let section_spec = registry.get(OBJECT_PROFILE_SECTION_SET_ID).expect("registered");
        let orientation_spec = registry.get(OBJECT_PROFILE_ORIENTATION_SET_ID).expect("registered");
        let orientation = Degrees::from_millidegrees(20_000);
        let orientation_params =
            serde_json::to_value(ObjectProfileOrientationSet { object: id, orientation }).expect("params");
        assert!(orientation_spec.enabled(&session, &orientation_params));
        let before_orientation = session.project().revision();
        session.dispatch(OBJECT_PROFILE_ORIENTATION_SET_ID, &orientation_params).expect("tilt the section plane");
        assert_eq!(session.project().revision(), before_orientation.checked_next().expect("one revision"));
        assert_eq!(session.project().object_profile(id).expect("profile").orientation(), orientation);
        session.undo().expect("one undo restores the perpendicular section");
        assert_eq!(session.project().object_profile(id).expect("profile").orientation(), Degrees::ZERO);
        let right_angle = serde_json::to_value(ObjectProfileOrientationSet {
            object: id,
            orientation: Degrees::from_millidegrees(90_000),
        })
        .expect("params");
        assert!(!orientation_spec.enabled(&session, &right_angle), "a right angle is refused");
        assert!(session.dispatch(OBJECT_PROFILE_ORIENTATION_SET_ID, &right_angle).is_err());

        let ends_spec = registry.get(OBJECT_PROFILE_ENDS_SET_ID).expect("registered");

        let bent = ProfileGuide::bent(millimetres(300), millimetres(100), Length::from_micrometres(-40_000))
            .expect("a bent guide");
        let guide_params = serde_json::to_value(ObjectProfileGuideSet { object: id, guide: bent }).expect("params");
        assert!(guide_spec.enabled(&session, &guide_params));
        let before = session.project().revision();
        session.dispatch(OBJECT_PROFILE_GUIDE_SET_ID, &guide_params).expect("set the bent guide");
        assert_eq!(session.project().revision(), before.checked_next().expect("one revision"));
        assert_eq!(session.project().object_profile(id).expect("profile").guide(), bent);
        session.undo().expect("one undo restores the straight guide");
        assert_eq!(session.project().object_profile(id).expect("profile").guide(), straight);

        let placement = SectionPlacement {
            mirror_x: true,
            mirror_y: false,
            turn: Degrees::from_millidegrees(90_000),
            offset_x: millimetres(5),
            offset_y: millimetres(-3),
        };
        let section_params = serde_json::to_value(ObjectProfileSectionSet { object: id, placement }).expect("params");
        assert!(section_spec.enabled(&session, &section_params));
        session.dispatch(OBJECT_PROFILE_SECTION_SET_ID, &section_params).expect("place the section");
        assert_eq!(session.project().object_profile(id).expect("profile").placement(), placement);
        session.undo().expect("undo the placement");
        assert_eq!(session.project().object_profile(id).expect("profile").placement(), SectionPlacement::IDENTITY);

        let ends = ProfileEnds {
            start: EndTreatment {
                trim: millimetres(20),
                cut: EndCut::Width { angle: Degrees::from_millidegrees(45_000) },
            },
            end: EndTreatment {
                trim: millimetres(10),
                cut: EndCut::Height { angle: Degrees::from_millidegrees(-30_000) },
            },
        };
        let end_params = serde_json::to_value(ObjectProfileEndsSet { object: id, ends }).expect("params");
        assert!(ends_spec.enabled(&session, &end_params));
        session.dispatch(OBJECT_PROFILE_ENDS_SET_ID, &end_params).expect("cut the ends");
        let stored = session.project().object_profile(id).expect("profile");
        assert_eq!(stored.ends(), ends);
        assert_eq!(stored.developed_length(), millimetres(570));
        session.undo().expect("undo the ends");
        assert_eq!(session.project().object_profile(id).expect("profile").ends(), ProfileEnds::NONE);

        let zero_radius =
            ProfileGuide::Bent { length_x: millimetres(300), length_y: Length::ZERO, radius: Length::ZERO };
        let bad_guide = serde_json::to_value(ObjectProfileGuideSet { object: id, guide: zero_radius }).expect("params");
        assert!(!guide_spec.enabled(&session, &bad_guide), "a bent guide needs a radius");
        assert!(session.dispatch(OBJECT_PROFILE_GUIDE_SET_ID, &bad_guide).is_err());
        assert_eq!(session.project().object_profile(id).expect("profile").guide(), straight, "nothing was written");
        let too_much = ProfileEnds {
            start: EndTreatment { trim: millimetres(400), cut: EndCut::None },
            end: EndTreatment { trim: millimetres(300), cut: EndCut::None },
        };
        let bad_ends = serde_json::to_value(ObjectProfileEndsSet { object: id, ends: too_much }).expect("params");
        assert!(!ends_spec.enabled(&session, &bad_ends), "the trims leave no length");
        assert!(session.dispatch(OBJECT_PROFILE_ENDS_SET_ID, &bad_ends).is_err());
        assert_eq!(session.project().object_profile(id).expect("profile").ends(), ProfileEnds::NONE);
    }

    #[test]
    fn a_non_profile_node_is_refused_by_the_profile_commands() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = session.project().root().children().iter().find_map(|node| match node {
            model::Node::Panel(panel) => Some(panel.id()),
            _ => None,
        });
        let panel = panel.expect("the sample scene has a shelf");
        let params = serde_json::to_value(ObjectProfileGuideSet {
            object: panel,
            guide: ProfileGuide::straight(millimetres(100)).expect("guide"),
        })
        .expect("params");
        let spec = CommandRegistry::new().get(OBJECT_PROFILE_GUIDE_SET_ID).expect("registered");
        assert!(!spec.enabled(&session, &params));
        assert!(session.dispatch(OBJECT_PROFILE_GUIDE_SET_ID, &params).is_err());
        assert!(session.project().object_profile(panel).is_err(), "a panel is not a profile member");
    }
    #[test]
    fn a_section_contour_is_replaced_from_a_scene_path_or_a_catalogue_record_in_one_undo_entry() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let id = session
            .dispatch(
                OBJECT_PROFILE_CREATE_ID,
                &create_params(&session, "Plinth run", ProfileGuide::straight(millimetres(600)).expect("guide")),
            )
            .expect("create")
            .created_id()
            .expect("id");
        let original = session.project().object_profile(id).expect("profile").section().clone();
        let spec = CommandRegistry::new().get(OBJECT_PROFILE_CONTOUR_SET_ID).expect("registered");
        let round = Path::circle([Length::ZERO, Length::ZERO], millimetres(15)).expect("a round section");
        let params =
            serde_json::to_value(ObjectProfileContourSet { object: id, section: Some(round.clone()), record: None })
                .expect("params");
        assert!(spec.enabled(&session, &params));
        let before = session.project().revision();
        session.dispatch(OBJECT_PROFILE_CONTOUR_SET_ID, &params).expect("replace the contour");
        assert_eq!(session.project().revision(), before.checked_next().expect("one revision"));
        assert_eq!(session.project().object_profile(id).expect("profile").section(), &round);
        session.undo().expect("one undo restores the section");
        assert_eq!(session.project().object_profile(id).expect("profile").section(), &original);

        let catalog = Starter::new()
            .profile(103, "Oak cornice", millimetres(2780), millimetres(40), millimetres(20))
            .currency(Currency::new("RUB", 100).ok())
            .catalogue()
            .expect("the package builds");
        let mut session = Session::with_directory(sample_project(), catalog);
        let item = ItemId::new(1, 103).expect("a record");
        let id = session
            .dispatch(
                OBJECT_PROFILE_CREATE_ID,
                &create_params(&session, "Plinth run", ProfileGuide::straight(millimetres(600)).expect("guide")),
            )
            .expect("create")
            .created_id()
            .expect("id");
        let record_params =
            serde_json::to_value(ObjectProfileContourSet { object: id, section: None, record: Some(item) })
                .expect("params");
        session.dispatch(OBJECT_PROFILE_CONTOUR_SET_ID, &record_params).expect("replace from the record");
        let stored = session.project().object_profile(id).expect("profile");
        assert_eq!(stored.record(), Some(item));
        let (min, max) = stored.section().bounds_micrometres();
        assert_eq!((max[0] - min[0], max[1] - min[1]), (40_000, 20_000));

        let open =
            Path::polyline(vec![[Length::ZERO, Length::ZERO], [millimetres(10), Length::ZERO]], false).expect("open");
        let bad = serde_json::to_value(ObjectProfileContourSet { object: id, section: Some(open), record: None })
            .expect("params");
        let spec = CommandRegistry::new().get(OBJECT_PROFILE_CONTOUR_SET_ID).expect("registered");
        assert!(!spec.enabled(&session, &bad), "an open section cannot sweep");
        assert!(session.dispatch(OBJECT_PROFILE_CONTOUR_SET_ID, &bad).is_err());
        assert_eq!(session.project().object_profile(id).expect("profile").record(), Some(item), "nothing written");
    }
}
