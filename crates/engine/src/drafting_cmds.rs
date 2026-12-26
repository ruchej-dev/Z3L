//! Commands that author and edit the document's dimension and annotation records.
//!
//! Both records are project-level and not nodes, so commands are their only doors. Each command
//! validates the record, resolves its anchors in the current document and lands in one revision, so
//! one dispatch is one undo entry.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use text::Message;

use crate::commands::{CommandError, CommandOutcome, CommandSpec, Deps};
use crate::node_cmds::parse;
use crate::session::Session;
use model::{
    Anchor, AnnotationDraft, AnnotationKind, AnnotationStyle, DimensionDraft, DimensionKind, DimensionMeasurement,
    DimensionPlacement, DimensionStyle, Id, Project, ProjectError,
};

/// Stable id of the command that creates a dimension.
pub const DIMENSION_CREATE_ID: &str = "dimension.create";
/// User-facing label of `dimension.create`.
pub const DIMENSION_CREATE_LABEL: Message = Message::CmdCreateDimension;
/// Stable id of the command that edits a dimension.
pub const DIMENSION_SET_ID: &str = "dimension.set";
/// User-facing label of `dimension.set`.
pub const DIMENSION_SET_LABEL: Message = Message::CmdSetDimension;
/// Stable id of the command that removes a dimension.
pub const DIMENSION_REMOVE_ID: &str = "dimension.remove";
/// User-facing label of `dimension.remove`.
pub const DIMENSION_REMOVE_LABEL: Message = Message::CmdRemoveDimension;
/// Stable id of the command that converts a dimension kind.
pub const DIMENSION_CONVERT_ID: &str = "dimension.convert";
/// User-facing label of `dimension.convert`.
pub const DIMENSION_CONVERT_LABEL: Message = Message::CmdConvertDimension;
/// Stable id of the command that creates an annotation.
pub const ANNOTATION_CREATE_ID: &str = "annotation.create";
/// User-facing label of `annotation.create`.
pub const ANNOTATION_CREATE_LABEL: Message = Message::CmdCreateAnnotation;
/// Stable id of the command that edits an annotation.
pub const ANNOTATION_SET_ID: &str = "annotation.set";
/// User-facing label of `annotation.set`.
pub const ANNOTATION_SET_LABEL: Message = Message::CmdSetAnnotation;
/// Stable id of the command that removes an annotation.
pub const ANNOTATION_REMOVE_ID: &str = "annotation.remove";
/// User-facing label of `annotation.remove`.
pub const ANNOTATION_REMOVE_LABEL: Message = Message::CmdRemoveAnnotation;
/// Stable id of the command that converts an annotation kind.
pub const ANNOTATION_CONVERT_ID: &str = "annotation.convert";
/// User-facing label of `annotation.convert`.
pub const ANNOTATION_CONVERT_LABEL: Message = Message::CmdConvertAnnotation;

/// Parameters for `dimension.create`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DimensionCreate {
    /// The dimension kind.
    pub kind: DimensionKind,
    /// The geometry anchors, in order.
    pub anchors: Vec<Anchor>,
    /// The value and line style.
    #[serde(default)]
    pub style: DimensionStyle,
    /// The line placement.
    #[serde(default)]
    pub placement: DimensionPlacement,
    /// Optional typed value override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_override: Option<DimensionMeasurement>,
}

impl DimensionCreate {
    fn draft(&self) -> DimensionDraft {
        DimensionDraft {
            kind: self.kind,
            anchors: self.anchors.clone(),
            style: self.style.clone(),
            placement: self.placement.clone(),
            value_override: self.value_override.clone(),
        }
    }
}

/// The `dimension.create` command.
pub(crate) const DIMENSION_CREATE: CommandSpec = CommandSpec::new::<DimensionCreate>(
    DIMENSION_CREATE_ID,
    DIMENSION_CREATE_LABEL,
    dimension_create_enabled,
    dimension_create_run,
);

fn dimension_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<DimensionCreate>(params, DIMENSION_CREATE_ID) else {
        return false;
    };
    let draft = params.draft();
    let candidate = model::Dimension::new(
        session.project().next_id(),
        draft.kind,
        draft.anchors.clone(),
        draft.style,
        draft.placement,
        draft.value_override,
    );
    candidate.validate().is_ok() && draft.anchors.iter().all(|anchor| session.project().resolve_anchor(anchor).is_ok())
}

fn dimension_create_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<DimensionCreate>(params, DIMENSION_CREATE_ID)?;
    let id = project.add_dimension(params.draft())?;
    Ok(CommandOutcome::created(id))
}

/// Parameters for `dimension.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DimensionSet {
    /// The dimension to replace.
    pub dimension: Id,
    /// The dimension kind.
    pub kind: DimensionKind,
    /// The geometry anchors, in order.
    pub anchors: Vec<Anchor>,
    /// The value and line style.
    #[serde(default)]
    pub style: DimensionStyle,
    /// The line placement.
    #[serde(default)]
    pub placement: DimensionPlacement,
    /// Optional typed value override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_override: Option<DimensionMeasurement>,
}

/// The `dimension.set` command.
pub(crate) const DIMENSION_SET: CommandSpec =
    CommandSpec::new::<DimensionSet>(DIMENSION_SET_ID, DIMENSION_SET_LABEL, dimension_set_enabled, dimension_set_run);

fn dimension_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<DimensionSet>(params, DIMENSION_SET_ID) else {
        return false;
    };
    session.project().dimension(params.dimension).is_some()
        && params.anchors.iter().all(|anchor| session.project().resolve_anchor(anchor).is_ok())
}

fn dimension_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<DimensionSet>(params, DIMENSION_SET_ID)?;
    project.set_dimension(
        params.dimension,
        DimensionDraft {
            kind: params.kind,
            anchors: params.anchors,
            style: params.style,
            placement: params.placement,
            value_override: params.value_override,
        },
    )?;
    Ok(CommandOutcome::changed())
}

/// Parameters for `dimension.remove`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DimensionRemove {
    /// The dimension to remove.
    pub dimension: Id,
}

/// The `dimension.remove` command.
pub(crate) const DIMENSION_REMOVE: CommandSpec = CommandSpec::new::<DimensionRemove>(
    DIMENSION_REMOVE_ID,
    DIMENSION_REMOVE_LABEL,
    dimension_remove_enabled,
    dimension_remove_run,
);

fn dimension_remove_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<DimensionRemove>(params, DIMENSION_REMOVE_ID) else {
        return false;
    };
    session.project().dimension(params.dimension).is_some()
}

fn dimension_remove_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<DimensionRemove>(params, DIMENSION_REMOVE_ID)?;
    project.remove_dimension(params.dimension)?;
    Ok(CommandOutcome::changed())
}

/// Parameters for `dimension.convert`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DimensionConvert {
    /// The dimension to convert.
    pub dimension: Id,
    /// The new dimension kind.
    pub kind: DimensionKind,
}

/// The `dimension.convert` command.
pub(crate) const DIMENSION_CONVERT: CommandSpec = CommandSpec::new::<DimensionConvert>(
    DIMENSION_CONVERT_ID,
    DIMENSION_CONVERT_LABEL,
    dimension_convert_enabled,
    dimension_convert_run,
);

fn dimension_convert_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<DimensionConvert>(params, DIMENSION_CONVERT_ID) else {
        return false;
    };
    let Some(existing) = session.project().dimension(params.dimension) else {
        return false;
    };
    let candidate = model::Dimension::new(
        params.dimension,
        params.kind,
        existing.anchors().to_vec(),
        existing.style().clone(),
        existing.placement().clone(),
        None,
    );
    candidate.validate().is_ok()
}

fn dimension_convert_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<DimensionConvert>(params, DIMENSION_CONVERT_ID)?;
    project.convert_dimension(params.dimension, params.kind)?;
    Ok(CommandOutcome::changed())
}

/// Parameters for `annotation.create`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnnotationCreate {
    /// The annotation kind and text.
    pub kind: AnnotationKind,
    /// The presentation style.
    #[serde(default)]
    pub style: AnnotationStyle,
    /// The text anchor position in the document frame, in micrometres.
    pub position: [units::Length; 3],
}

impl AnnotationCreate {
    fn draft(&self) -> AnnotationDraft {
        AnnotationDraft { kind: self.kind.clone(), style: self.style.clone(), position: self.position }
    }
}

/// The `annotation.create` command.
pub(crate) const ANNOTATION_CREATE: CommandSpec = CommandSpec::new::<AnnotationCreate>(
    ANNOTATION_CREATE_ID,
    ANNOTATION_CREATE_LABEL,
    annotation_create_enabled,
    annotation_create_run,
);

fn annotation_create_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<AnnotationCreate>(params, ANNOTATION_CREATE_ID) else {
        return false;
    };
    let draft = params.draft();
    let candidate =
        model::Annotation::new(session.project().next_id(), draft.kind.clone(), draft.style, draft.position);
    candidate.validate().is_ok()
        && match &draft.kind {
            AnnotationKind::LeaderNote { anchor, .. } => session.project().resolve_anchor(anchor).is_ok(),
            AnnotationKind::Text { .. } => true,
        }
}

fn annotation_create_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<AnnotationCreate>(params, ANNOTATION_CREATE_ID)?;
    let id = project.add_annotation(params.draft())?;
    Ok(CommandOutcome::created(id))
}

/// Parameters for `annotation.set`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnnotationSet {
    /// The annotation to replace.
    pub annotation: Id,
    /// The annotation kind and text.
    pub kind: AnnotationKind,
    /// The presentation style.
    #[serde(default)]
    pub style: AnnotationStyle,
    /// The text anchor position in the document frame, in micrometres.
    pub position: [units::Length; 3],
}

/// The `annotation.set` command.
pub(crate) const ANNOTATION_SET: CommandSpec = CommandSpec::new::<AnnotationSet>(
    ANNOTATION_SET_ID,
    ANNOTATION_SET_LABEL,
    annotation_set_enabled,
    annotation_set_run,
);

fn annotation_set_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<AnnotationSet>(params, ANNOTATION_SET_ID) else {
        return false;
    };
    session.project().annotation(params.annotation).is_some()
        && match &params.kind {
            AnnotationKind::LeaderNote { anchor, .. } => session.project().resolve_anchor(anchor).is_ok(),
            AnnotationKind::Text { .. } => true,
        }
}

fn annotation_set_run(project: &mut Project, _deps: &Deps<'_>, params: &Value) -> Result<CommandOutcome, CommandError> {
    let params = parse::<AnnotationSet>(params, ANNOTATION_SET_ID)?;
    project.set_annotation(
        params.annotation,
        AnnotationDraft { kind: params.kind, style: params.style, position: params.position },
    )?;
    Ok(CommandOutcome::changed())
}

/// Parameters for `annotation.remove`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnnotationRemove {
    /// The annotation to remove.
    pub annotation: Id,
}

/// The `annotation.remove` command.
pub(crate) const ANNOTATION_REMOVE: CommandSpec = CommandSpec::new::<AnnotationRemove>(
    ANNOTATION_REMOVE_ID,
    ANNOTATION_REMOVE_LABEL,
    annotation_remove_enabled,
    annotation_remove_run,
);

fn annotation_remove_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<AnnotationRemove>(params, ANNOTATION_REMOVE_ID) else {
        return false;
    };
    session.project().annotation(params.annotation).is_some()
}

fn annotation_remove_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<AnnotationRemove>(params, ANNOTATION_REMOVE_ID)?;
    project.remove_annotation(params.annotation)?;
    Ok(CommandOutcome::changed())
}

/// Parameters for `annotation.convert`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnnotationConvert {
    /// The annotation to convert.
    pub annotation: Id,
    /// The new annotation kind; a leader note carries its anchor here.
    pub kind: AnnotationKind,
}

/// The `annotation.convert` command.
pub(crate) const ANNOTATION_CONVERT: CommandSpec = CommandSpec::new::<AnnotationConvert>(
    ANNOTATION_CONVERT_ID,
    ANNOTATION_CONVERT_LABEL,
    annotation_convert_enabled,
    annotation_convert_run,
);

fn annotation_convert_enabled(session: &Session, params: &Value) -> bool {
    let Ok(params) = parse::<AnnotationConvert>(params, ANNOTATION_CONVERT_ID) else {
        return false;
    };
    session.project().annotation(params.annotation).is_some()
        && match &params.kind {
            AnnotationKind::LeaderNote { anchor, .. } => session.project().resolve_anchor(anchor).is_ok(),
            AnnotationKind::Text { .. } => true,
        }
}

fn annotation_convert_run(
    project: &mut Project,
    _deps: &Deps<'_>,
    params: &Value,
) -> Result<CommandOutcome, CommandError> {
    let params = parse::<AnnotationConvert>(params, ANNOTATION_CONVERT_ID)?;
    project.convert_annotation(params.annotation, params.kind)?;
    Ok(CommandOutcome::changed())
}

/// Re-exported error conversion helper used only by tests in this module.
#[allow(dead_code)]
fn project_error(error: ProjectError) -> CommandError {
    CommandError::from(error)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use model::{
        Anchor, AnnotationKind, AnnotationStyle, DimensionMeasurement, DimensionPlacement, DimensionStyle,
        DimensionUnit, Id, LinearArrangement, LinearOrientation, Path, Placement, Project, TextAlign,
    };
    use testkit::{millimetres, sample_catalog, sample_project};
    use units::Length;

    use super::*;
    use crate::session::Session;
    use crate::{OBJECT_PATH_CREATE_ID, Query};

    fn session() -> Session {
        Session::with_directory(sample_project(), sample_catalog())
    }

    fn free(x: i64, y: i64) -> Anchor {
        Anchor::Free { point: [millimetres(x), millimetres(y), Length::ZERO] }
    }

    fn linear(orientation: LinearOrientation, arrangement: LinearArrangement) -> DimensionKind {
        DimensionKind::Linear { orientation, arrangement }
    }

    fn create(session: &mut Session, kind: DimensionKind, anchors: Vec<Anchor>) -> Id {
        let params = serde_json::to_value(DimensionCreate {
            kind,
            anchors,
            style: DimensionStyle::default(),
            placement: DimensionPlacement::default(),
            value_override: None,
        })
        .expect("serialize parameters");
        session.dispatch(DIMENSION_CREATE_ID, &params).expect("create dimension").created_id().expect("an id")
    }

    fn value_of(session: &Session, id: Id) -> Value {
        let answer = session.read(Query::Dimensions { dimension: Some(id) }).expect("query dimension");
        answer["dimensions"][0]["value"].clone()
    }

    #[test]
    fn every_dimension_kind_is_created_measured_edited_removed_and_undone() {
        let mut session = session();
        let root = session.project().root().id();
        let circle = session
            .dispatch(
                OBJECT_PATH_CREATE_ID,
                &serde_json::to_value(crate::ObjectPathCreate {
                    parent: root,
                    name: "Circle".to_owned(),
                    path: Path::circle([Length::ZERO, Length::ZERO], millimetres(20)).expect("circle"),
                    placement: Placement::IDENTITY,
                })
                .expect("serialize path"),
            )
            .expect("create path")
            .created_id()
            .expect("a path id");

        let cases: Vec<(DimensionKind, Vec<Anchor>, DimensionMeasurement)> = vec![
            (
                linear(LinearOrientation::Horizontal, LinearArrangement::Single),
                vec![free(0, 0), free(120, 40)],
                DimensionMeasurement::Length { values: vec![millimetres(120)] },
            ),
            (
                linear(LinearOrientation::Vertical, LinearArrangement::Single),
                vec![free(0, 0), free(120, 40)],
                DimensionMeasurement::Length { values: vec![millimetres(40)] },
            ),
            (
                linear(LinearOrientation::Aligned, LinearArrangement::Single),
                vec![free(0, 0), free(30, 40)],
                DimensionMeasurement::Length { values: vec![millimetres(50)] },
            ),
            (
                linear(LinearOrientation::Horizontal, LinearArrangement::Baseline),
                vec![free(0, 0), free(100, 0), free(250, 0)],
                DimensionMeasurement::Length { values: vec![millimetres(100), millimetres(250)] },
            ),
            (
                linear(LinearOrientation::Horizontal, LinearArrangement::Chain),
                vec![free(0, 0), free(100, 0), free(250, 0)],
                DimensionMeasurement::Length { values: vec![millimetres(100), millimetres(150)] },
            ),
            (
                DimensionKind::Angular,
                vec![free(0, 0), free(100, 0), free(0, 100)],
                DimensionMeasurement::Degrees { value: units::Degrees::from_millidegrees(90_000) },
            ),
            (
                DimensionKind::Ordinate { orientation: LinearOrientation::Vertical },
                vec![free(0, 0), free(30, 75)],
                DimensionMeasurement::Length { values: vec![millimetres(75)] },
            ),
            (
                DimensionKind::Radius,
                vec![Anchor::NodeCurve { node: circle, curve: 0 }],
                DimensionMeasurement::Length { values: vec![millimetres(20)] },
            ),
            (
                DimensionKind::Diameter,
                vec![Anchor::NodeCurve { node: circle, curve: 0 }],
                DimensionMeasurement::Length { values: vec![millimetres(40)] },
            ),
            (
                DimensionKind::ArcLength,
                vec![Anchor::NodeCurve { node: circle, curve: 0 }],
                DimensionMeasurement::Length { values: vec![Length::from_micrometres(125_664)] },
            ),
        ];

        for (kind, anchors, expected) in cases {
            let id = create(&mut session, kind, anchors.clone());
            let stored = session.project().dimension(id).expect("the dimension is stored");
            let measured = session.project().measure_dimension(stored).expect("measured");
            assert_eq!(measured, expected, "kind {kind:?}");
            assert_eq!(value_of(&session, id), measurement_value(&expected), "query value for {kind:?}");

            let edited = DimensionSet {
                dimension: id,
                kind,
                anchors,
                style: DimensionStyle {
                    precision: 1,
                    unit: DimensionUnit::Millimetres,
                    reference: true,
                    ..DimensionStyle::default()
                },
                placement: DimensionPlacement::default(),
                value_override: Some(expected.clone()),
            };
            session
                .dispatch(DIMENSION_SET_ID, &serde_json::to_value(&edited).expect("serialize set"))
                .expect("edit dimension");
            let stored = session.project().dimension(id).expect("stored");
            assert_eq!(stored.style().precision, 1);
            assert_eq!(stored.value_override(), Some(&expected));
            assert_eq!(session.project().dimension_value(stored).expect("value"), expected);

            session
                .dispatch(
                    DIMENSION_REMOVE_ID,
                    &serde_json::to_value(DimensionRemove { dimension: id }).expect("serialize"),
                )
                .expect("remove");
            assert!(session.project().dimension(id).is_none());
            session.undo().expect("undo remove");
            assert!(session.project().dimension(id).is_some(), "undo restores the dimension");
            session.redo().expect("redo remove");
            assert!(session.project().dimension(id).is_none());
        }
    }

    fn measurement_value(expected: &DimensionMeasurement) -> Value {
        serde_json::to_value(expected).expect("measurement json")
    }

    #[test]
    fn dimension_convert_refuses_an_incompatible_anchor_shape_and_accepts_a_compatible_one() {
        let mut session = session();
        let id = create(
            &mut session,
            linear(LinearOrientation::Horizontal, LinearArrangement::Single),
            vec![free(0, 0), free(100, 0)],
        );
        let convert =
            serde_json::to_value(DimensionConvert { dimension: id, kind: DimensionKind::Angular }).expect("serialize");
        let error = session.dispatch(DIMENSION_CONVERT_ID, &convert).expect_err("angular needs three anchors");
        assert!(error.to_string().contains("three point anchors"), "error was {error}");
        assert!(session.project().dimension(id).is_some(), "a refused conversion keeps the record");
        let compatible = serde_json::to_value(DimensionConvert {
            dimension: id,
            kind: DimensionKind::Ordinate { orientation: LinearOrientation::Horizontal },
        })
        .expect("serialize");
        session.dispatch(DIMENSION_CONVERT_ID, &compatible).expect("convert to ordinate");
        assert_eq!(
            session.project().dimension(id).expect("stored").kind(),
            DimensionKind::Ordinate { orientation: LinearOrientation::Horizontal }
        );
    }

    #[test]
    fn annotations_create_edit_convert_remove_and_query_their_anchor() {
        let mut session = session();
        let shelf = Id::new(2).expect("the fixture's shelf");
        let anchor = Anchor::NodePoint { node: shelf, local: [Length::ZERO; 3] };
        let params = serde_json::to_value(AnnotationCreate {
            kind: AnnotationKind::Text { text: "Shelf note".to_owned(), multiline: false },
            style: AnnotationStyle { align: TextAlign::Center, ..AnnotationStyle::default() },
            position: [millimetres(10), millimetres(20), Length::ZERO],
        })
        .expect("serialize");
        let id =
            session.dispatch(ANNOTATION_CREATE_ID, &params).expect("create annotation").created_id().expect("an id");
        let answer = session.read(Query::Annotations { annotation: Some(id) }).expect("query annotation");
        assert_eq!(answer["annotations"][0]["text"], Value::from("Shelf note"));

        let set = serde_json::to_value(AnnotationSet {
            annotation: id,
            kind: AnnotationKind::LeaderNote { text: "Shelf edge".to_owned(), anchor: anchor.clone() },
            style: AnnotationStyle { align: TextAlign::Right, ..AnnotationStyle::default() },
            position: [millimetres(30), millimetres(40), Length::ZERO],
        })
        .expect("serialize");
        session.dispatch(ANNOTATION_SET_ID, &set).expect("set leader note");
        let answer = session.read(Query::Annotations { annotation: Some(id) }).expect("query annotation");
        assert_eq!(answer["annotations"][0]["kind_word"], Value::from("leader_note"));
        assert!(answer["annotations"][0]["anchor"]["world_mm"].is_array(), "the anchor resolves");

        let convert = serde_json::to_value(AnnotationConvert {
            annotation: id,
            kind: AnnotationKind::Text { text: "Shelf edge".to_owned(), multiline: true },
        })
        .expect("serialize");
        session.dispatch(ANNOTATION_CONVERT_ID, &convert).expect("convert to text");
        let stored = session.project().annotation(id).expect("stored");
        assert!(matches!(stored.kind(), AnnotationKind::Text { multiline: true, .. }));

        session
            .dispatch(
                ANNOTATION_REMOVE_ID,
                &serde_json::to_value(AnnotationRemove { annotation: id }).expect("serialize"),
            )
            .expect("remove");
        assert!(session.project().annotation(id).is_none());
        session.undo().expect("undo remove");
        assert!(session.project().annotation(id).is_some());
        session.redo().expect("redo remove");
        assert!(session.project().annotation(id).is_none());
    }

    #[test]
    fn a_missing_node_anchor_is_refused_at_creation_and_reported_stale_in_a_query() {
        let mut session = session();
        let missing = Id::new(999).expect("missing id");
        let params = serde_json::to_value(DimensionCreate {
            kind: linear(LinearOrientation::Horizontal, LinearArrangement::Single),
            anchors: vec![Anchor::NodeVertex { node: missing, vertex: 0 }, free(10, 0)],
            style: DimensionStyle::default(),
            placement: DimensionPlacement::default(),
            value_override: None,
        })
        .expect("serialize");
        assert!(session.dispatch(DIMENSION_CREATE_ID, &params).is_err(), "a missing node is refused");

        let id = create(
            &mut session,
            linear(LinearOrientation::Horizontal, LinearArrangement::Single),
            vec![Anchor::NodePoint { node: Id::new(2).expect("shelf"), local: [Length::ZERO; 3] }, free(100, 0)],
        );
        session.dispatch("node.delete", &serde_json::json!({ "node": 2 })).expect("delete shelf");
        let answer = session.read(Query::Dimensions { dimension: Some(id) }).expect("query");
        assert!(!answer["dimensions"][0]["stale"].as_array().expect("stale array").is_empty());
        assert!(answer["dimensions"][0]["derived_error"].is_string());
    }

    #[test]
    fn drafting_records_round_trip_through_the_document_json() {
        let mut session = session();
        let free_anchors = vec![free(0, 0), free(100, 50)];
        let linear_id =
            create(&mut session, linear(LinearOrientation::Aligned, LinearArrangement::Single), free_anchors);
        let angular_id = create(&mut session, DimensionKind::Angular, vec![free(0, 0), free(100, 0), free(0, 100)]);
        let annotation_id = session
            .dispatch(
                ANNOTATION_CREATE_ID,
                &serde_json::to_value(AnnotationCreate {
                    kind: AnnotationKind::Text { text: "Note".to_owned(), multiline: false },
                    style: AnnotationStyle::default(),
                    position: [Length::ZERO; 3],
                })
                .expect("serialize"),
            )
            .expect("annotation")
            .created_id()
            .expect("id");
        let text = serde_json::to_string(session.project()).expect("serialize project");
        let restored: Project = serde_json::from_str(&text).expect("restore project");
        assert_eq!(restored.dimensions(), session.project().dimensions());
        assert_eq!(restored.annotations(), session.project().annotations());
        assert!(restored.dimension(linear_id).is_some());
        assert!(restored.dimension(angular_id).is_some());
        assert!(restored.annotation(annotation_id).is_some());

        let mut corrupted: Value = serde_json::from_str(&text).expect("json");
        corrupted["dimensions"][0]["anchors"] = serde_json::json!([]);
        let error = serde_json::from_value::<Project>(corrupted).expect_err("an empty anchor list is refused on load");
        assert!(error.to_string().contains("needs"), "error was {error}");
    }

    #[test]
    fn presentation_of_the_scene_carries_drafting_lines_and_labels() {
        let mut session = session();
        let _ = create(
            &mut session,
            linear(LinearOrientation::Horizontal, LinearArrangement::Single),
            vec![free(0, 0), free(100, 0)],
        );
        let project = session.project();
        let dimension = project.dimensions().first().expect("dimension");
        let mark = project.dimension_presentation(dimension).expect("presentation");
        assert!(!mark.lines.is_empty());
        assert_eq!(mark.texts[0].text, "100");
    }
}
