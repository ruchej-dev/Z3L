//! Programmatic Furniture Blueprint validation and read-only comparison with the scene (J53).
//!
//! The assistant's image-to-furniture workflow produces two intermediate JSON documents, an
//! Observation Sheet (`z3l.observation/1`) and a Furniture Blueprint (`z3l.furniture-blueprint/1`).
//! Neither is document data: both live in the conversation. This module is the program's own check
//! over them: typed `serde`/`JsonSchema` models with unknown keys refused, deterministic
//! `validate_blueprint`/`validate_observation` rules, and a read-only `verify` that compares a
//! Blueprint with the actual `Session` through the existing read model, inspector and project
//! queries. It adds no command, no class, no document field and no dependency, and every function
//! here reads only.

use std::collections::{BTreeMap, HashMap, HashSet};

use engine::inspect::{MaterialSheet, material_sheet, part_fits_sheet};
use engine::{Query, Session};
use model::{ClassCode, Id, ItemId, Project, Sheet};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use units::Length;

/// The schema tag of a Furniture Blueprint.
pub const BLUEPRINT_SCHEMA: &str = "z3l.furniture-blueprint/1";
/// The schema tag of an Observation Sheet.
pub const OBSERVATION_SCHEMA: &str = "z3l.observation/1";
/// The tolerance of a dimension chain and of a coordinate comparison, in millimetres.
pub const TOLERANCE_MM: f64 = 0.5;
/// The largest number of issues one answer carries, so a hostile document cannot fill an answer.
pub const MAX_ISSUES: usize = 512;

/// The source-independence state of one Blueprint or Observation fact (J51 TZ-3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub enum Status {
    /// Read from the source or stated by the person.
    #[serde(rename = "CONFIRMED")]
    Confirmed,
    /// Deduced from visible context, never silently promoted.
    #[serde(rename = "INFERRED")]
    Inferred,
    /// Not determinable yet; needs a blocking question.
    #[serde(rename = "UNKNOWN")]
    #[default]
    Unknown,
    /// Assumed so work can continue; needs confirmation.
    #[serde(rename = "ASSUMED")]
    Assumed,
    /// The person has been asked and the answer is pending or recorded.
    #[serde(rename = "ASKED")]
    Asked,
}

impl Status {
    /// Whether the state is confirmed from its source.
    pub const fn is_confirmed(self) -> bool {
        matches!(self, Self::Confirmed)
    }

    /// Whether a filler may be placed in this state: only confirmed or asked.
    pub const fn allows_filler(self) -> bool {
        matches!(self, Self::Confirmed | Self::Asked)
    }

    /// Whether the state still carries an open uncertainty.
    pub const fn is_open(self) -> bool {
        matches!(self, Self::Inferred | Self::Unknown | Self::Assumed)
    }

    /// The wire word, for issue sentences.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Confirmed => "CONFIRMED",
            Self::Inferred => "INFERRED",
            Self::Unknown => "UNKNOWN",
            Self::Assumed => "ASSUMED",
            Self::Asked => "ASKED",
        }
    }
}

/// One validation finding: a stable code, the JSON path, the named node and a readable sentence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BlueprintIssue {
    /// The stable issue code.
    pub code: String,
    /// The JSON path inside the Blueprint or Observation.
    pub path: String,
    /// The id of the named product, part, component or question, when there is one.
    pub node_id: Option<String>,
    /// One English sentence a model or a person can act on.
    pub text: String,
}

fn issue(
    issues: &mut Vec<BlueprintIssue>,
    code: &str,
    path: impl Into<String>,
    node_id: Option<&str>,
    text: impl Into<String>,
) {
    if issues.len() >= MAX_ISSUES {
        return;
    }
    issues.push(BlueprintIssue {
        code: code.to_owned(),
        path: path.into(),
        node_id: node_id.map(str::to_owned),
        text: text.into(),
    });
}

/// The box a product reserves, as the Blueprint states it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EnvelopeSpec {
    /// Width along the product frame X, in millimetres.
    pub x: f64,
    /// Depth along the product frame Y, in millimetres.
    pub y: f64,
    /// Height along the product frame Z, in millimetres.
    pub z: f64,
    /// The source state of these numbers.
    pub status: Status,
}

/// Construction facts a Blueprint records beside the envelope.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Construction {
    /// `hinged`, `sliding`, `lift-up`, `open`, `mixed` or a similar sheet word.
    #[serde(default)]
    pub door_type: String,
    /// The gaps the sheet states, in millimetres.
    #[serde(default)]
    pub gaps: Vec<f64>,
    /// Whether the carcass is finished on both sides.
    #[serde(default)]
    pub two_sided: bool,
    /// The source state of these construction facts.
    pub status: Status,
}

/// One product the Blueprint describes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Product {
    /// Stable Blueprint product id (for example `P1`).
    pub id: String,
    /// The name a person or the drawing gives it.
    #[serde(default)]
    pub name: String,
    /// The Z3L semantic class code (`10.01.03`, `10.01.02`, `70.01`...).
    #[serde(default)]
    pub class: String,
    /// The authored envelope.
    pub envelope: EnvelopeSpec,
    /// Optional construction ledger.
    #[serde(default)]
    pub construction: Option<Construction>,
}

/// A vertical or horizontal section of one product.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Section {
    /// Stable section id.
    pub id: String,
    /// The product this section belongs to.
    #[serde(default)]
    pub product: Option<String>,
    /// The left bound along the product X axis, in millimetres.
    #[serde(default)]
    pub x0: f64,
    /// The right bound along the product X axis, in millimetres.
    #[serde(default)]
    pub x1: f64,
    /// The source state of the bounds.
    pub status: Status,
}

/// A volume inside a section: a mezzanine, an opening, or a free space that must stay empty.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Space {
    /// Stable space id.
    pub id: String,
    /// The section this space belongs to.
    #[serde(default)]
    pub section: Option<String>,
    /// `mezzanine`, `opening`, `free`, `free_space`, `empty`, `void` or `niche`.
    #[serde(default)]
    pub kind: String,
    /// Optional lower X bound, in millimetres.
    #[serde(default)]
    pub x0: Option<f64>,
    /// Optional upper X bound, in millimetres.
    #[serde(default)]
    pub x1: Option<f64>,
    /// Lower Z bound, in millimetres.
    #[serde(default)]
    pub z0: Option<f64>,
    /// Upper Z bound, in millimetres.
    #[serde(default)]
    pub z1: Option<f64>,
    /// The part id of the mezzanine's own bottom.
    #[serde(default)]
    pub bottom_part: Option<String>,
    /// The part id of the mezzanine's own top/roof.
    #[serde(default)]
    pub top_part: Option<String>,
    /// The source state of this space.
    pub status: Status,
}

/// One composite component: a drawer, a mezzanine, a carcass or another assembly.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Component {
    /// Stable component id.
    pub id: String,
    /// `drawer` or `mezzanine` are the two the gate checks.
    #[serde(default)]
    pub kind: String,
    /// The space or section the component lives in.
    #[serde(default)]
    pub space: Option<String>,
    /// The component's class code (`10.30`, `10.31` for a drawer).
    #[serde(default)]
    pub class: String,
    /// The front class of a drawer (`10.26` or `10.27`).
    #[serde(default)]
    pub front_class: Option<String>,
    /// The part ids that make the component complete.
    #[serde(default)]
    pub parts: Vec<String>,
    /// The drawer's height, when the sheet states it.
    #[serde(default)]
    pub height_mm: Option<f64>,
    /// The source state of this component.
    pub status: Status,
    /// Open blockers that forbid promoting this component to CONFIRMED.
    #[serde(default)]
    pub blockers: Vec<String>,
    /// Whether a mezzanine has its own bottom.
    #[serde(default)]
    pub has_bottom: Option<bool>,
    /// Whether a mezzanine has its own top/roof.
    #[serde(default)]
    pub has_top: Option<bool>,
    /// The part id of a mezzanine's own bottom when it is not only listed in `parts`.
    #[serde(default)]
    pub bottom_part: Option<String>,
    /// The part id of a mezzanine's own top when it is not only listed in `parts`.
    #[serde(default)]
    pub top_part: Option<String>,
    /// The material the component is made of.
    #[serde(default)]
    pub material: Option<String>,
    /// The board thickness in millimetres.
    #[serde(default)]
    pub thickness_mm: Option<f64>,
    /// The state the component's derivation came from; cannot be silently raised to CONFIRMED.
    #[serde(default)]
    pub source_status: Option<Status>,
}

/// One measured or stated number in the Blueprint.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Dimension {
    /// Stable dimension id.
    pub id: String,
    /// The numeric value.
    #[serde(default)]
    pub value: f64,
    /// The unit, normally `mm`; never silently assumed.
    #[serde(default)]
    pub unit: String,
    /// What the number measures (`overall width`, `bay`, `height`, ...).
    #[serde(default)]
    pub measures: String,
    /// The view the number was read from (`front`, `side`, `top`, ...).
    #[serde(default)]
    pub view: Option<String>,
    /// The source state of the number.
    pub status: Status,
    /// Evidence for the number (the chain, table row or answer).
    #[serde(default)]
    pub evidence: Option<String>,
    /// The product the number belongs to, when one is named.
    #[serde(default)]
    pub product: Option<String>,
    /// The source or sheet the number came from.
    #[serde(default)]
    pub source: Option<String>,
}

/// One part in the single coordinate table.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Part {
    /// Stable part id, or the document node id as a string.
    pub id: String,
    /// The semantic role (`upright`, `shelf`, `drawer_front`, `bottom`, `back`, `filler`, ...).
    #[serde(default)]
    pub role: String,
    /// The Z3L class code (`10.10`, `10.11`, `10.12`, `10.13`, `10.20`...).
    #[serde(default)]
    pub class: String,
    /// The Blueprint product id this part belongs to.
    #[serde(default)]
    pub product: Option<String>,
    /// The group or assembly the part is placed in.
    #[serde(default)]
    pub group: Option<String>,
    /// The material name or catalogue record.
    #[serde(default)]
    pub material: Option<String>,
    /// The board thickness in millimetres.
    #[serde(default)]
    pub thickness_mm: Option<f64>,
    /// The part length in millimetres.
    #[serde(default)]
    pub length_mm: Option<f64>,
    /// The part width in millimetres.
    #[serde(default)]
    pub width_mm: Option<f64>,
    /// The minimum corner in world millimetres.
    #[serde(default)]
    pub at_mm: Option<[f64; 3]>,
    /// The stance word (`post`, `shelf`, `wall`, ...).
    #[serde(default)]
    pub stance: Option<String>,
    /// The banded edges.
    #[serde(default)]
    pub edge_band: Vec<String>,
    /// The source state of this part.
    pub status: Status,
    /// The space id this part occupies, when one is named.
    #[serde(default)]
    pub space: Option<String>,
    /// The image geometry region this part was read from.
    #[serde(default)]
    pub geometry: Option<String>,
    /// The source the part came from.
    #[serde(default)]
    pub source: Option<String>,
    /// The state the part's derivation came from; cannot be silently raised to CONFIRMED.
    #[serde(default)]
    pub source_status: Option<Status>,
    /// The explicit document node id when it differs from `id`.
    #[serde(default)]
    pub node_id: Option<u64>,
    /// Evidence or the person's confirmation.
    #[serde(default)]
    pub confirmed_by: Option<String>,
}

/// One dimension-chain check the Blueprint carries.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Check {
    /// Stable check name (`width_chain`, `height_chain`, `section_chain`, ...).
    pub name: String,
    /// The expression, as written on the sheet.
    #[serde(default)]
    pub expression: String,
    /// The calculated result in millimetres.
    #[serde(default)]
    pub result: f64,
    /// The expected total in millimetres.
    #[serde(default)]
    pub expected: f64,
    /// Whether the Blueprint claimed the chain closed.
    #[serde(default)]
    pub ok: bool,
    /// The source state of this check.
    pub status: Status,
}

/// One assumption with the flag that requires confirmation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Assumption {
    /// Stable assumption id.
    pub id: String,
    /// The value assumed.
    #[serde(default)]
    pub value: String,
    /// The human-readable text.
    #[serde(default)]
    pub text: String,
    /// Whether the person must confirm it before building.
    #[serde(default)]
    pub requires_confirm: bool,
    /// The state of the assumption, when recorded.
    #[serde(default)]
    pub status: Option<Status>,
    /// Whether the person confirmed it.
    #[serde(default)]
    pub confirmed: Option<bool>,
}

/// One question the Blueprint blocks on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Question {
    /// Stable question id.
    #[serde(default)]
    pub id: String,
    /// Whether the question blocks construction.
    #[serde(default)]
    pub blocking: bool,
    /// The question text.
    #[serde(default)]
    pub text: String,
    /// The person's answer, when it has arrived.
    #[serde(default)]
    pub answer: Option<String>,
    /// Explicit answered flag from the person or the model.
    #[serde(default)]
    pub answered: Option<bool>,
}

impl Question {
    /// Whether the question is answered.
    pub fn is_answered(&self) -> bool {
        self.answered == Some(true) || self.answer.as_ref().is_some_and(|answer| !answer.trim().is_empty())
    }
}

/// The Furniture Blueprint (`z3l.furniture-blueprint/1`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Blueprint {
    /// The schema tag; must be [`BLUEPRINT_SCHEMA`].
    #[serde(default)]
    pub schema: String,
    /// The unit of the numbers; must be `mm`.
    #[serde(default)]
    pub units: String,
    /// The products described.
    #[serde(default)]
    pub products: Vec<Product>,
    /// The sections of the products.
    #[serde(default)]
    pub sections: Vec<Section>,
    /// The spaces, mezzanines and free openings.
    #[serde(default)]
    pub spaces: Vec<Space>,
    /// The composite components.
    #[serde(default)]
    pub components: Vec<Component>,
    /// The dimensions ledger.
    #[serde(default)]
    pub dimensions: Vec<Dimension>,
    /// The coordinate parts table.
    #[serde(default)]
    pub parts: Vec<Part>,
    /// The dimension-chain checks.
    #[serde(default)]
    pub checks: Vec<Check>,
    /// The assumptions ledger.
    #[serde(default)]
    pub assumptions: Vec<Assumption>,
    /// The questions, blocking and non-blocking.
    #[serde(default)]
    pub questions: Vec<Question>,
    /// The next workflow step (`furniture-validation`).
    #[serde(default)]
    pub next: Option<String>,
}

/// One image of an Observation Sheet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObservationImage {
    /// The image's source label (`1`, a file name or a conversation attachment id).
    pub source: String,
    /// `photo`, `sketch`, `drawing`, `measure`, `spec`, `cut` or `notes`.
    #[serde(default)]
    pub kind: String,
    /// The unit the sheet states, or `UNKNOWN` when none is readable.
    #[serde(default)]
    pub unit: Option<String>,
    /// The language on the sheet.
    #[serde(default)]
    pub language: Option<String>,
    /// Whether the image holds furniture or something else.
    #[serde(default)]
    pub relevance: Option<String>,
    /// The views the image carries.
    #[serde(default)]
    pub views: Vec<String>,
}

/// One view of a product in the Observation Sheet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ViewRef {
    /// The source image label.
    pub source: String,
    /// The view word (`front`, `side`, `top`, `back`, `section`, `detail`, `perspective`, `plan`).
    pub view: String,
}

/// One product in an Observation Sheet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObservationProduct {
    /// Stable product id.
    pub id: String,
    /// The name the sheet gives it.
    #[serde(default)]
    pub name: String,
    /// The views grouped into this product.
    #[serde(default)]
    pub views: Vec<ViewRef>,
}

/// The layers an image was separated into.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObservationLayer {
    /// The source image label.
    pub source: String,
    /// Geometry regions.
    #[serde(default)]
    pub geometry: Vec<String>,
    /// Background regions (grid, hatching, wall, floor, shadow).
    #[serde(default)]
    pub background: Vec<String>,
    /// Free-space regions (openings that are never parts).
    #[serde(default)]
    pub free_space: Vec<String>,
}

/// One dimension read from an image.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObservationDimension {
    /// Stable dimension id.
    pub id: String,
    /// The value, when readable.
    #[serde(default)]
    pub value: Option<f64>,
    /// The unit, when readable; absent means `UNKNOWN`.
    #[serde(default)]
    pub unit: Option<String>,
    /// What the number measures.
    #[serde(default)]
    pub measures: String,
    /// The view it was read from.
    #[serde(default)]
    pub view: Option<String>,
    /// The source image.
    #[serde(default)]
    pub source: Option<String>,
    /// The source state.
    pub status: Status,
    /// Evidence for the reading.
    #[serde(default)]
    pub evidence: Option<String>,
}

/// One inspected crop and what it confirmed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObservationCrop {
    /// The pixel region `[x0,y0,x1,y1]`.
    #[serde(default)]
    pub region: String,
    /// What the crop confirmed.
    #[serde(default)]
    pub found: String,
}

/// One symbol read from an image (a drawer front, a hinge, a rail).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObservationSymbol {
    /// The symbol kind.
    #[serde(default)]
    pub kind: String,
    /// Where it sits.
    #[serde(default, rename = "where")]
    pub where_: String,
    /// The source state.
    pub status: Status,
}

/// One contradiction between a chain and an overall dimension.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObservationContradiction {
    /// The chain expression.
    #[serde(default)]
    pub chain: String,
    /// The overall number.
    #[serde(default)]
    pub overall: f64,
    /// The difference (`overall - chain`).
    #[serde(default)]
    pub delta: f64,
    /// The source state.
    pub status: Status,
}

/// One unknown the Observation Sheet records.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObservationUnknown {
    /// What is unknown.
    #[serde(default)]
    pub what: String,
    /// The source state.
    pub status: Status,
}

/// One question in an Observation Sheet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObservationQuestion {
    /// Whether the question blocks the hand-off.
    #[serde(default)]
    pub blocking: bool,
    /// The question text.
    #[serde(default)]
    pub text: String,
    /// The person's answer, when it arrived.
    #[serde(default)]
    pub answer: Option<String>,
    /// Explicit answered flag.
    #[serde(default)]
    pub answered: Option<bool>,
}

/// The Observation Sheet (`z3l.observation/1`) of the image-brief skill.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    /// The schema tag; must be [`OBSERVATION_SCHEMA`].
    #[serde(default)]
    pub schema: String,
    /// The images read.
    #[serde(default)]
    pub images: Vec<ObservationImage>,
    /// The products grouped across views.
    #[serde(default)]
    pub products: Vec<ObservationProduct>,
    /// The separated layers per source.
    #[serde(default)]
    pub layers: Vec<ObservationLayer>,
    /// The dimensions read.
    #[serde(default)]
    pub dimensions: Vec<ObservationDimension>,
    /// The crops inspected.
    #[serde(default)]
    pub crops: Vec<ObservationCrop>,
    /// The symbols read.
    #[serde(default)]
    pub symbols: Vec<ObservationSymbol>,
    /// The contradictions found.
    #[serde(default)]
    pub contradictions: Vec<ObservationContradiction>,
    /// The unknowns recorded.
    #[serde(default)]
    pub unknowns: Vec<ObservationUnknown>,
    /// The questions.
    #[serde(default)]
    pub questions: Vec<ObservationQuestion>,
    /// The next workflow step (`furniture-blueprint`).
    #[serde(default)]
    pub next: Option<String>,
}

/// The arguments of `blueprint_check`: one Blueprint to validate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BlueprintCheckRequest {
    /// The Blueprint document.
    pub blueprint: Blueprint,
}

/// The arguments of `blueprint_verify`: one Blueprint and an optional document product id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BlueprintVerifyRequest {
    /// The Blueprint to compare with the document.
    pub blueprint: Blueprint,
    /// The document product id to check; absent matches by name or the only product.
    #[serde(default, alias = "product_id")]
    pub product: Option<Id>,
}

/// One row of the verify table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VerifyRow {
    /// The check name (`blueprint`, `product`, `envelope`, `classes`, `parts`, `coordinates`, `diagnostics`, `inspect`).
    pub name: String,
    /// `PASS`, `FAIL` or `UNKNOWN`.
    pub status: String,
    /// One sentence naming what was compared.
    pub detail: String,
}

fn verify_row(rows: &mut Vec<VerifyRow>, name: &str, status: &str, detail: impl Into<String>) {
    rows.push(VerifyRow { name: name.to_owned(), status: status.to_owned(), detail: detail.into() });
}

fn finish_verdict(rows: &[VerifyRow]) -> &'static str {
    if rows.iter().any(|row| row.status == "FAIL") {
        "FAIL"
    } else if rows.iter().any(|row| row.status == "UNKNOWN") {
        "UNKNOWN"
    } else {
        "PASS"
    }
}

fn class_is_known(code: &str) -> bool {
    let Ok(parsed) = code.parse::<ClassCode>() else {
        return false;
    };
    parsed.is_assignable() && !parsed.is_unclassified()
}

fn class_known_nonempty(code: &str) -> Option<ClassCode> {
    let parsed = code.parse::<ClassCode>().ok()?;
    (parsed.is_assignable() && !parsed.is_unclassified()).then_some(parsed)
}

fn finite(value: f64) -> bool {
    value.is_finite()
}

fn free_space_kind(kind: &str) -> bool {
    matches!(kind.trim().to_ascii_lowercase().as_str(), "free" | "free_space" | "open" | "empty" | "void" | "niche")
}

fn background_role(role: &str) -> bool {
    let lower = role.trim().to_ascii_lowercase();
    lower.contains("background") || lower == "grid" || lower.contains("paper")
}

fn filler_like(part: &Part) -> bool {
    let role = part.role.trim().to_ascii_lowercase();
    role.contains("filler")
        || role.contains("добор")
        || class_known_nonempty(&part.class).is_some_and(|class| class.to_string() == "20.07")
}

fn duplicate_issue(
    issues: &mut Vec<BlueprintIssue>,
    seen: &mut HashSet<String>,
    id: &str,
    path: &str,
    node_id: Option<&str>,
) {
    if id.trim().is_empty() {
        issue(issues, "MISSING_ID", path, node_id, "an id is empty; every record needs a stable id");
        return;
    }
    if !seen.insert(id.to_owned()) {
        issue(issues, "DUPLICATE_ID", path, Some(id), format!("id `{id}` is used more than once in this collection"));
    }
}

/// Validates one Furniture Blueprint against the pre-build gate and returns every issue.
pub fn validate_blueprint(blueprint: &Blueprint) -> Vec<BlueprintIssue> {
    let mut issues = Vec::new();
    if blueprint.schema != BLUEPRINT_SCHEMA {
        issue(
            &mut issues,
            "SCHEMA_MISMATCH",
            "schema",
            None,
            format!("blueprint schema is `{}`, expected `{BLUEPRINT_SCHEMA}`", blueprint.schema),
        );
    }
    if blueprint.units != "mm" {
        issue(
            &mut issues,
            "UNITS_INVALID",
            "units",
            None,
            format!("blueprint units are `{}`, expected `mm`; no unit is silently assumed", blueprint.units),
        );
    }

    let mut product_ids = HashSet::new();
    for (index, product) in blueprint.products.iter().enumerate() {
        let path = format!("products[{index}]");
        duplicate_issue(&mut issues, &mut product_ids, &product.id, &format!("{path}.id"), Some(&product.id));
        if product.class.trim().is_empty() {
            issue(&mut issues, "UNKNOWN_CLASS", format!("{path}.class"), Some(&product.id), "product has no class");
        } else if !class_is_known(&product.class) {
            issue(
                &mut issues,
                "UNKNOWN_CLASS",
                format!("{path}.class"),
                Some(&product.id),
                format!("product class `{}` is not a registered assignable Z3L class", product.class),
            );
        }
        let envelope = &product.envelope;
        if !(finite(envelope.x) && finite(envelope.y) && finite(envelope.z))
            || envelope.x <= 0.0
            || envelope.y <= 0.0
            || envelope.z <= 0.0
        {
            issue(
                &mut issues,
                "INVALID_ENVELOPE",
                format!("{path}.envelope"),
                Some(&product.id),
                "product envelope sides must be positive finite millimetres",
            );
        }
        if matches!(envelope.status, Status::Unknown | Status::Assumed) {
            issue(
                &mut issues,
                "UNRESOLVED_UNKNOWN",
                format!("{path}.envelope.status"),
                Some(&product.id),
                format!("envelope is {} and not confirmed", envelope.status.word()),
            );
        }
        if let Some(construction) = &product.construction
            && matches!(construction.status, Status::Unknown | Status::Assumed)
        {
            issue(
                &mut issues,
                "UNRESOLVED_UNKNOWN",
                format!("{path}.construction.status"),
                Some(&product.id),
                format!("construction is {} and not confirmed", construction.status.word()),
            );
        }
    }

    let mut section_ids = HashSet::new();
    let mut product_map: HashMap<&str, &Product> = HashMap::new();
    for product in &blueprint.products {
        product_map.insert(product.id.as_str(), product);
    }
    for (index, section) in blueprint.sections.iter().enumerate() {
        let path = format!("sections[{index}]");
        duplicate_issue(&mut issues, &mut section_ids, &section.id, &format!("{path}.id"), Some(&section.id));
        if let Some(product) = section.product.as_deref() {
            if let Some(found) = product_map.get(product) {
                if finite(section.x0) && finite(section.x1) {
                    if section.x1 <= section.x0 {
                        issue(
                            &mut issues,
                            "CHAIN_MISMATCH",
                            format!("{path}.x1"),
                            Some(&section.id),
                            format!("section {} has x1 {} at or below x0 {}", section.id, section.x1, section.x0),
                        );
                    }
                    if section.x1 - found.envelope.x > TOLERANCE_MM || section.x0 < -TOLERANCE_MM {
                        issue(
                            &mut issues,
                            "CHAIN_MISMATCH",
                            format!("{path}.x"),
                            Some(&section.id),
                            format!(
                                "section {} spans [{}..{}] mm and leaves product {}'s envelope width {}",
                                section.id, section.x0, section.x1, found.id, found.envelope.x
                            ),
                        );
                    }
                }
            } else {
                issue(
                    &mut issues,
                    "UNKNOWN_REFERENCE",
                    format!("{path}.product"),
                    Some(&section.id),
                    format!("section references missing product `{product}`"),
                );
            }
        }
        if !finite(section.x0) || !finite(section.x1) {
            issue(
                &mut issues,
                "INVALID_NUMBER",
                format!("{path}.x"),
                Some(&section.id),
                "section bounds must be finite millimetres",
            );
        }
        if matches!(section.status, Status::Unknown | Status::Assumed) {
            issue(
                &mut issues,
                "UNRESOLVED_UNKNOWN",
                format!("{path}.status"),
                Some(&section.id),
                format!("section is {} and not confirmed", section.status.word()),
            );
        }
    }

    let part_map: HashMap<&str, &Part> = blueprint.parts.iter().map(|part| (part.id.as_str(), part)).collect();
    let mut free_spaces = HashSet::new();
    let mut space_ids = HashSet::new();
    for (index, space) in blueprint.spaces.iter().enumerate() {
        let path = format!("spaces[{index}]");
        duplicate_issue(&mut issues, &mut space_ids, &space.id, &format!("{path}.id"), Some(&space.id));
        if let Some(section) = space.section.as_deref()
            && !section_ids.contains(section)
        {
            issue(
                &mut issues,
                "UNKNOWN_REFERENCE",
                format!("{path}.section"),
                Some(&space.id),
                format!("space references missing section `{section}`"),
            );
        }
        if free_space_kind(&space.kind) {
            free_spaces.insert(space.id.as_str());
        }
        if space.kind.eq_ignore_ascii_case("mezzanine") {
            let bottom = space.bottom_part.as_deref().unwrap_or("").trim();
            let top = space.top_part.as_deref().unwrap_or("").trim();
            if bottom.is_empty() || top.is_empty() {
                issue(
                    &mut issues,
                    "MEZZANINE_INCOMPLETE",
                    path.clone(),
                    Some(&space.id),
                    "mezzanine needs its own bottom_part and top_part",
                );
            } else {
                if !part_map.contains_key(bottom) {
                    issue(
                        &mut issues,
                        "MEZZANINE_INCOMPLETE",
                        format!("{path}.bottom_part"),
                        Some(&space.id),
                        format!("mezzanine bottom part `{bottom}` is not in the parts table"),
                    );
                }
                if !part_map.contains_key(top) {
                    issue(
                        &mut issues,
                        "MEZZANINE_INCOMPLETE",
                        format!("{path}.top_part"),
                        Some(&space.id),
                        format!("mezzanine top part `{top}` is not in the parts table"),
                    );
                }
                if bottom == top {
                    issue(
                        &mut issues,
                        "MEZZANINE_INCOMPLETE",
                        path.clone(),
                        Some(&space.id),
                        "a mezzanine's own bottom and top must be two distinct parts",
                    );
                }
            }
        }
        if let (Some(z0), Some(z1)) = (space.z0, space.z1)
            && (!finite(z0) || !finite(z1) || z1 < z0)
        {
            issue(
                &mut issues,
                "INVALID_NUMBER",
                format!("{path}.z"),
                Some(&space.id),
                "space z bounds must be finite and ordered",
            );
        }
        if matches!(space.status, Status::Unknown | Status::Assumed) {
            issue(
                &mut issues,
                "UNRESOLVED_UNKNOWN",
                format!("{path}.status"),
                Some(&space.id),
                format!("space is {} and not confirmed", space.status.word()),
            );
        }
    }

    let mut component_ids = HashSet::new();
    for (index, component) in blueprint.components.iter().enumerate() {
        let path = format!("components[{index}]");
        duplicate_issue(&mut issues, &mut component_ids, &component.id, &format!("{path}.id"), Some(&component.id));
        if let Some(space) = component.space.as_deref()
            && free_spaces.contains(space)
        {
            issue(
                &mut issues,
                "FREE_SPACE_PART",
                format!("{path}.space"),
                Some(&component.id),
                format!("component `{}` is placed in free space `{space}`", component.id),
            );
        }
        if !component.class.trim().is_empty() && !class_is_known(&component.class) {
            issue(
                &mut issues,
                "UNKNOWN_CLASS",
                format!("{path}.class"),
                Some(&component.id),
                format!("component class `{}` is not a registered assignable Z3L class", component.class),
            );
        }
        if let Some(front) = component.front_class.as_deref()
            && !front.trim().is_empty()
            && !class_is_known(front)
        {
            issue(
                &mut issues,
                "UNKNOWN_CLASS",
                format!("{path}.front_class"),
                Some(&component.id),
                format!("front class `{front}` is not a registered assignable Z3L class"),
            );
        }
        if component.status.is_confirmed()
            && (!component.blockers.is_empty() || component.source_status.is_some_and(Status::is_open))
        {
            issue(
                &mut issues,
                "INFERRED_PROMOTED",
                format!("{path}.status"),
                Some(&component.id),
                "component is CONFIRMED while its blockers or inferred source remain open; INFERRED cannot be promoted silently",
            );
        }
        if component.status.is_confirmed() {
            for part_id in &component.parts {
                if let Some(part) = part_map.get(part_id.as_str())
                    && !part.status.is_confirmed()
                {
                    issue(
                        &mut issues,
                        "INFERRED_PROMOTED",
                        format!("{path}.status"),
                        Some(&component.id),
                        format!("component is CONFIRMED while referenced part `{part_id}` is {}", part.status.word()),
                    );
                }
            }
        }
        let kind = component.kind.trim().to_ascii_lowercase();
        if kind == "drawer" {
            let mut fronts = 0usize;
            let mut sides = 0usize;
            let mut bottoms = 0usize;
            let mut backs = 0usize;
            for part_id in &component.parts {
                let Some(part) = part_map.get(part_id.as_str()) else {
                    issue(
                        &mut issues,
                        "UNKNOWN_REFERENCE",
                        format!("{path}.parts"),
                        Some(&component.id),
                        format!("drawer references missing part `{part_id}`"),
                    );
                    continue;
                };
                let role = part.role.trim().to_ascii_lowercase();
                let id = part.id.to_ascii_lowercase();
                let class = class_known_nonempty(&part.class).map(|code| code.to_string()).unwrap_or_default();
                let role_has = |words: &[&str]| words.iter().any(|word| role.contains(word) || id.contains(word));
                if role_has(&["front", "facade", "фасад"]) || matches!(class.as_str(), "10.26" | "10.27") {
                    fronts = fronts.saturating_add(1);
                } else if role_has(&["side", "бок"]) {
                    sides = sides.saturating_add(1);
                } else if role_has(&["bottom", "дно"]) {
                    bottoms = bottoms.saturating_add(1);
                } else if role_has(&["back", "rear", "зад"]) {
                    backs = backs.saturating_add(1);
                }
            }
            if fronts < 1 || sides < 2 || bottoms < 1 || backs < 1 {
                issue(
                    &mut issues,
                    "DRAWER_INCOMPLETE",
                    format!("{path}.parts"),
                    Some(&component.id),
                    format!(
                        "drawer `{}` needs front + 2 sides + bottom + back; found front {fronts}, sides {sides}, bottom {bottoms}, back {backs}",
                        component.id
                    ),
                );
            }
        }
        if kind == "mezzanine" {
            let mut own_bottom = component.bottom_part.clone();
            let mut own_top = component.top_part.clone();
            if own_bottom.is_none() || own_top.is_none() {
                for part_id in &component.parts {
                    if let Some(part) = part_map.get(part_id.as_str()) {
                        let role = part.role.trim().to_ascii_lowercase();
                        let id = part.id.to_ascii_lowercase();
                        if own_bottom.is_none()
                            && (role.contains("bottom") || role.contains("дно") || id.contains("bottom"))
                        {
                            own_bottom = Some(part.id.clone());
                        }
                        if own_top.is_none()
                            && (role.contains("top")
                                || role.contains("roof")
                                || role.contains("верх")
                                || id.contains("top")
                                || id.contains("roof"))
                        {
                            own_top = Some(part.id.clone());
                        }
                    }
                }
            }
            if component.has_bottom != Some(true) || component.has_top != Some(true) {
                issue(
                    &mut issues,
                    "MEZZANINE_INCOMPLETE",
                    path.clone(),
                    Some(&component.id),
                    "mezzanine needs has_bottom=true and has_top=true",
                );
            }
            if own_bottom.as_deref().is_none_or(|id| !part_map.contains_key(id)) {
                issue(
                    &mut issues,
                    "MEZZANINE_INCOMPLETE",
                    format!("{path}.bottom_part"),
                    Some(&component.id),
                    "mezzanine needs its own bottom part that exists in the parts table",
                );
            }
            if own_top.as_deref().is_none_or(|id| !part_map.contains_key(id)) {
                issue(
                    &mut issues,
                    "MEZZANINE_INCOMPLETE",
                    format!("{path}.top_part"),
                    Some(&component.id),
                    "mezzanine needs its own top part that exists in the parts table",
                );
            }
            if own_bottom.is_some() && own_bottom == own_top {
                issue(
                    &mut issues,
                    "MEZZANINE_INCOMPLETE",
                    format!("{path}.parts"),
                    Some(&component.id),
                    "mezzanine's bottom and top must be two distinct parts",
                );
            }
        }
        if matches!(component.status, Status::Unknown | Status::Assumed) {
            issue(
                &mut issues,
                "UNRESOLVED_UNKNOWN",
                format!("{path}.status"),
                Some(&component.id),
                format!("component is {} and not confirmed", component.status.word()),
            );
        }
    }

    let mut dimension_ids = HashSet::new();
    for (index, dimension) in blueprint.dimensions.iter().enumerate() {
        let path = format!("dimensions[{index}]");
        duplicate_issue(&mut issues, &mut dimension_ids, &dimension.id, &format!("{path}.id"), Some(&dimension.id));
        if !finite(dimension.value) {
            issue(
                &mut issues,
                "INVALID_NUMBER",
                format!("{path}.value"),
                Some(&dimension.id),
                "dimension value is not finite",
            );
        }
        if dimension.unit.trim() != "mm" {
            issue(
                &mut issues,
                "UNIT_UNKNOWN",
                format!("{path}.unit"),
                Some(&dimension.id),
                format!(
                    "dimension unit is `{}`; a value without a readable millimetre unit is UNKNOWN",
                    dimension.unit
                ),
            );
        }
        if dimension.status.is_confirmed() {
            if dimension.value <= 0.0 {
                issue(
                    &mut issues,
                    "INVALID_NUMBER",
                    format!("{path}.value"),
                    Some(&dimension.id),
                    "a confirmed dimension must be positive",
                );
            }
            let measures = dimension.measures.to_ascii_lowercase();
            if let Some(product) = dimension.product.as_deref().and_then(|id| product_map.get(id)) {
                let expected = if measures.contains("width") || measures.contains("ширин") {
                    Some(product.envelope.x)
                } else if measures.contains("height") || measures.contains("высот") {
                    Some(product.envelope.z)
                } else if measures.contains("depth") || measures.contains("глубин") {
                    Some(product.envelope.y)
                } else {
                    None
                };
                if let Some(expected) = expected
                    && measures.contains("overall")
                    && (dimension.value - expected).abs() > TOLERANCE_MM
                {
                    issue(
                        &mut issues,
                        "DIMENSION_MISMATCH",
                        format!("{path}.value"),
                        Some(&dimension.id),
                        format!(
                            "dimension {} states {} mm for `{}` while product {} envelope states {expected} mm",
                            dimension.id, dimension.value, dimension.measures, product.id
                        ),
                    );
                }
            }
        }
        if matches!(dimension.status, Status::Unknown | Status::Assumed) {
            issue(
                &mut issues,
                "UNRESOLVED_UNKNOWN",
                format!("{path}.status"),
                Some(&dimension.id),
                format!("dimension is {} and not confirmed", dimension.status.word()),
            );
        }
    }
    // Views of one product must agree on a shared confirmed measurement (F6).
    let mut seen_measures: BTreeMap<(String, String), f64> = BTreeMap::new();
    for (index, dimension) in blueprint.dimensions.iter().enumerate() {
        if !dimension.status.is_confirmed() || dimension.value <= 0.0 || !finite(dimension.value) {
            continue;
        }
        let measures = dimension.measures.trim().to_ascii_lowercase();
        if measures.is_empty() {
            continue;
        }
        let key = (dimension.product.clone().unwrap_or_default(), measures);
        if let Some(previous) = seen_measures.get(&key) {
            if (previous - dimension.value).abs() > TOLERANCE_MM {
                issue(
                    &mut issues,
                    "DIMENSION_CONFLICT",
                    format!("dimensions[{index}].value"),
                    Some(&dimension.id),
                    format!(
                        "confirmed readings of `{}` disagree: {} mm versus {} mm; reconcile them and ask a blocking question",
                        key.1, previous, dimension.value
                    ),
                );
            }
        } else {
            seen_measures.insert(key, dimension.value);
        }
    }

    let mut part_ids = HashSet::new();
    for (index, part) in blueprint.parts.iter().enumerate() {
        let path = format!("parts[{index}]");
        duplicate_issue(&mut issues, &mut part_ids, &part.id, &format!("{path}.id"), Some(&part.id));
        if background_role(&part.role) {
            issue(
                &mut issues,
                "BACKGROUND_PART",
                format!("{path}.role"),
                Some(&part.id),
                "background grid, hatching or paper is context, never a part",
            );
        }
        if part.class.trim().is_empty() {
            issue(
                &mut issues,
                "UNKNOWN_CLASS",
                format!("{path}.class"),
                Some(&part.id),
                format!("part `{}` has no class", part.id),
            );
        } else if !class_is_known(&part.class) {
            issue(
                &mut issues,
                "UNKNOWN_CLASS",
                format!("{path}.class"),
                Some(&part.id),
                format!("part class `{}` is not a registered assignable Z3L class", part.class),
            );
        }
        if filler_like(part) && !part.status.allows_filler() {
            issue(
                &mut issues,
                "FILLER_UNCONFIRMED",
                format!("{path}.status"),
                Some(&part.id),
                format!(
                    "filler `{}` is {}; a filler is placed only when CONFIRMED or ASKED",
                    part.id,
                    part.status.word()
                ),
            );
        }
        if let Some(space) = part.space.as_deref()
            && free_spaces.contains(space)
        {
            issue(
                &mut issues,
                "FREE_SPACE_PART",
                format!("{path}.space"),
                Some(&part.id),
                format!("part `{}` is placed in free space `{space}`", part.id),
            );
        }
        if part.role.trim().eq_ignore_ascii_case("free_space") || part.role.trim().eq_ignore_ascii_case("void") {
            issue(
                &mut issues,
                "FREE_SPACE_PART",
                format!("{path}.role"),
                Some(&part.id),
                "a free opening is a void, not a part",
            );
        }
        if part.status.is_confirmed() && part.source_status.is_some_and(Status::is_open) {
            issue(
                &mut issues,
                "INFERRED_PROMOTED",
                format!("{path}.status"),
                Some(&part.id),
                format!(
                    "part `{}` is CONFIRMED while its source is {}; INFERRED cannot be promoted silently",
                    part.id,
                    part.source_status.map(Status::word).unwrap_or("UNKNOWN")
                ),
            );
        }
        if let Some(at) = part.at_mm
            && !(finite(at[0]) && finite(at[1]) && finite(at[2]))
        {
            issue(
                &mut issues,
                "INVALID_NUMBER",
                format!("{path}.at_mm"),
                Some(&part.id),
                "part coordinate must be three finite millimetres",
            );
        }
        for (field, value) in
            [("thickness_mm", part.thickness_mm), ("length_mm", part.length_mm), ("width_mm", part.width_mm)]
        {
            if let Some(value) = value
                && (!finite(value) || value <= 0.0)
            {
                issue(
                    &mut issues,
                    "INVALID_NUMBER",
                    format!("{path}.{field}"),
                    Some(&part.id),
                    format!("part {field} must be a positive finite millimetre number"),
                );
            }
        }
        if matches!(part.status, Status::Unknown | Status::Assumed) {
            issue(
                &mut issues,
                "UNRESOLVED_UNKNOWN",
                format!("{path}.status"),
                Some(&part.id),
                format!("part is {} and not confirmed", part.status.word()),
            );
        }
    }

    let mut check_names = HashSet::new();
    let mut chain_open = false;
    for (index, check) in blueprint.checks.iter().enumerate() {
        let path = format!("checks[{index}]");
        duplicate_issue(&mut issues, &mut check_names, &check.name, &format!("{path}.name"), Some(&check.name));
        if !finite(check.result) || !finite(check.expected) {
            issue(
                &mut issues,
                "INVALID_NUMBER",
                path.clone(),
                Some(&check.name),
                "chain result and expected must be finite millimetres",
            );
            chain_open = true;
            continue;
        }
        let delta = (check.result - check.expected).abs();
        let closes = delta <= TOLERANCE_MM;
        if !closes || !check.ok {
            chain_open = true;
            issue(
                &mut issues,
                "CHAIN_MISMATCH",
                path.clone(),
                Some(&check.name),
                format!(
                    "chain `{}` ({}): result {} mm vs expected {} mm is out by {:.3} mm (tolerance {} mm) and is not closed",
                    check.name, check.expression, check.result, check.expected, delta, TOLERANCE_MM
                ),
            );
        }
        if check.status.is_confirmed() && !closes {
            issue(
                &mut issues,
                "INFERRED_PROMOTED",
                format!("{path}.status"),
                Some(&check.name),
                "a chain that does not close cannot be CONFIRMED",
            );
        }
        if matches!(check.status, Status::Unknown | Status::Assumed) {
            issue(
                &mut issues,
                "UNRESOLVED_UNKNOWN",
                format!("{path}.status"),
                Some(&check.name),
                format!("check is {} and not confirmed", check.status.word()),
            );
        }
    }

    let mut assumption_ids = HashSet::new();
    for (index, assumption) in blueprint.assumptions.iter().enumerate() {
        let path = format!("assumptions[{index}]");
        duplicate_issue(&mut issues, &mut assumption_ids, &assumption.id, &format!("{path}.id"), Some(&assumption.id));
        if assumption.requires_confirm
            && assumption.confirmed != Some(true)
            && assumption.status != Some(Status::Confirmed)
        {
            issue(
                &mut issues,
                "ASSUMPTION_UNCONFIRMED",
                format!("{path}.requires_confirm"),
                Some(&assumption.id),
                format!("assumption `{}` requires confirmation and is not confirmed", assumption.id),
            );
        }
    }

    let mut question_ids = HashSet::new();
    let mut has_blocking_question = false;
    for (index, question) in blueprint.questions.iter().enumerate() {
        let path = format!("questions[{index}]");
        if !question.id.trim().is_empty() {
            duplicate_issue(&mut issues, &mut question_ids, &question.id, &format!("{path}.id"), Some(&question.id));
        }
        if question.blocking {
            has_blocking_question = true;
            if !question.is_answered() {
                issue(
                    &mut issues,
                    "QUESTION_UNANSWERED",
                    path.clone(),
                    (!question.id.is_empty()).then_some(question.id.as_str()),
                    "a blocking question is still unanswered; no CAD action may run before the person answers",
                );
            }
        }
    }

    let has_unknown = blueprint
        .products
        .iter()
        .any(|product| matches!(product.envelope.status, Status::Unknown | Status::Assumed))
        || blueprint.sections.iter().any(|section| matches!(section.status, Status::Unknown | Status::Assumed))
        || blueprint.spaces.iter().any(|space| matches!(space.status, Status::Unknown | Status::Assumed))
        || blueprint.components.iter().any(|component| matches!(component.status, Status::Unknown | Status::Assumed))
        || blueprint.dimensions.iter().any(|dimension| matches!(dimension.status, Status::Unknown | Status::Assumed))
        || blueprint.parts.iter().any(|part| matches!(part.status, Status::Unknown | Status::Assumed))
        || blueprint.checks.iter().any(|check| matches!(check.status, Status::Unknown | Status::Assumed));
    if has_unknown && !has_blocking_question {
        issue(
            &mut issues,
            "QUESTION_REQUIRED",
            "questions",
            None,
            "an UNKNOWN or ASSUMED item requires at least one blocking question before building",
        );
    }
    if chain_open && !has_blocking_question {
        issue(
            &mut issues,
            "QUESTION_REQUIRED",
            "questions",
            None,
            "an unclosed dimension chain requires a blocking question for the remainder; never fill it with an invented part",
        );
    }
    issues
}

/// Validates one Observation Sheet: schema, duplicate ids, units and unresolved questions.
pub fn validate_observation(observation: &Observation) -> Vec<BlueprintIssue> {
    let mut issues = Vec::new();
    if observation.schema != OBSERVATION_SCHEMA {
        issue(
            &mut issues,
            "SCHEMA_MISMATCH",
            "schema",
            None,
            format!("observation schema is `{}`, expected `{OBSERVATION_SCHEMA}`", observation.schema),
        );
    }
    let mut source_ids = HashSet::new();
    for (index, image) in observation.images.iter().enumerate() {
        let path = format!("images[{index}]");
        duplicate_issue(&mut issues, &mut source_ids, &image.source, &format!("{path}.source"), Some(&image.source));
        if image.unit.as_deref().is_none_or(|unit| unit.trim().is_empty() || unit.eq_ignore_ascii_case("unknown")) {
            issue(
                &mut issues,
                "UNIT_UNKNOWN",
                format!("{path}.unit"),
                Some(&image.source),
                "the image states no readable unit; record UNKNOWN and ask before using millimetres",
            );
        }
    }
    let mut product_ids = HashSet::new();
    for (index, product) in observation.products.iter().enumerate() {
        duplicate_issue(
            &mut issues,
            &mut product_ids,
            &product.id,
            &format!("products[{index}].id"),
            Some(&product.id),
        );
    }
    let mut dimension_ids = HashSet::new();
    let mut has_open_dimension = false;
    for (index, dimension) in observation.dimensions.iter().enumerate() {
        let path = format!("dimensions[{index}]");
        duplicate_issue(&mut issues, &mut dimension_ids, &dimension.id, &format!("{path}.id"), Some(&dimension.id));
        if dimension.unit.as_deref().is_none_or(|unit| unit.trim().is_empty() || unit.eq_ignore_ascii_case("unknown")) {
            has_open_dimension = true;
            if dimension.status.is_confirmed() {
                issue(
                    &mut issues,
                    "UNIT_UNKNOWN",
                    format!("{path}.unit"),
                    Some(&dimension.id),
                    "a CONFIRMED dimension needs a readable unit; no unit is silently assumed",
                );
            }
        }
        if matches!(dimension.status, Status::Unknown | Status::Inferred | Status::Assumed) {
            has_open_dimension = true;
        }
        if dimension.status.is_confirmed() && dimension.value.is_none() {
            issue(
                &mut issues,
                "MISSING_VALUE",
                format!("{path}.value"),
                Some(&dimension.id),
                "a CONFIRMED dimension needs a value",
            );
        }
    }
    for (index, contradiction) in observation.contradictions.iter().enumerate() {
        let path = format!("contradictions[{index}]");
        if !finite(contradiction.overall) || !finite(contradiction.delta) {
            issue(&mut issues, "INVALID_NUMBER", path.clone(), None, "contradiction numbers must be finite");
        }
        if contradiction.status.is_confirmed() {
            issue(
                &mut issues,
                "INFERRED_PROMOTED",
                format!("{path}.status"),
                None,
                "a recorded contradiction stays UNKNOWN until the person resolves it",
            );
        }
        has_open_dimension = true;
    }
    for (index, unknown) in observation.unknowns.iter().enumerate() {
        if matches!(unknown.status, Status::Unknown | Status::Inferred | Status::Assumed) {
            has_open_dimension = true;
        }
        if unknown.what.trim().is_empty() {
            issue(
                &mut issues,
                "EMPTY_UNKNOWN",
                format!("unknowns[{index}].what"),
                None,
                "an unknown record needs what it names",
            );
        }
    }
    let mut has_blocking = false;
    for question in &observation.questions {
        if question.blocking {
            has_blocking = true;
            let answered = question.answered == Some(true)
                || question.answer.as_ref().is_some_and(|answer| !answer.trim().is_empty());
            if !answered {
                issue(&mut issues, "QUESTION_UNANSWERED", "questions", None, "a blocking question is still unanswered");
            }
        }
    }
    if has_open_dimension && !has_blocking {
        issue(
            &mut issues,
            "QUESTION_REQUIRED",
            "questions",
            None,
            "an UNKNOWN, inferred or unaudited reading requires a blocking question before hand-off",
        );
    }
    if observation
        .layers
        .iter()
        .any(|layer| layer.free_space.iter().any(|region| layer.geometry.iter().any(|g| g == region)))
    {
        issue(
            &mut issues,
            "FREE_SPACE_PART",
            "layers.free_space",
            None,
            "a region recorded as free space cannot also be a geometry region",
        );
    }
    issues
}

/// What the read-only verification found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VerifyReport {
    /// The overall word: `PASS`, `FAIL` or `UNKNOWN`.
    pub verdict: String,
    /// The table of compared rows.
    pub rows: Vec<VerifyRow>,
    /// The Blueprint validation issues.
    pub issues: Vec<BlueprintIssue>,
    /// The revision read, unchanged by this call.
    pub revision: u64,
    /// Whether a write happened: always `false`.
    pub revision_moved: bool,
}

fn find_node(project: &Project, id: Id) -> bool {
    project.contains_node(id)
}

fn parse_id(text: &str) -> Option<Id> {
    text.trim().parse::<u64>().ok().and_then(Id::new)
}

fn part_node_in_product(project: &Project, product: Id, part: &Part, used: &HashSet<Id>) -> Option<Id> {
    let in_product = |id: Id| project.is_in_subtree(id, product) && id != product;
    if let Some(node_id) = part.node_id.and_then(Id::new)
        && in_product(node_id)
        && !used.contains(&node_id)
        && find_node(project, node_id)
    {
        return Some(node_id);
    }
    if let Some(id) = parse_id(&part.id)
        && in_product(id)
        && !used.contains(&id)
        && find_node(project, id)
    {
        return Some(id);
    }
    let wanted = part.id.trim().to_ascii_lowercase();
    let role = part.role.trim().to_ascii_lowercase();
    let mut fallback = None;
    for entry in project.node_entries() {
        if !in_product(entry.id) || used.contains(&entry.id) {
            continue;
        }
        let Some(node) = project.node(entry.id) else {
            continue;
        };
        let name = node.name().trim().to_ascii_lowercase();
        if !wanted.is_empty() && name == wanted {
            return Some(entry.id);
        }
        if !role.is_empty() && name == role && fallback.is_none() {
            fallback = Some(entry.id);
        }
    }
    fallback
}

/// Compares a Blueprint with the session's actual project, parts, diagnostics and inspector,
/// writing nothing and moving no revision.
pub fn verify_blueprint(session: &Session, request: &BlueprintVerifyRequest) -> VerifyReport {
    let blueprint = &request.blueprint;
    let project = session.project();
    let revision = project.revision().get();
    let issues = validate_blueprint_for_session(blueprint, session);
    let mut rows = Vec::new();

    if issues.is_empty() {
        verify_row(&mut rows, "blueprint", "PASS", "the Blueprint passes the pre-build validation");
    } else {
        verify_row(
            &mut rows,
            "blueprint",
            "FAIL",
            format!(
                "the Blueprint has {} validation issue(s); first: {}",
                issues.len(),
                issues.first().map(|issue| issue.text.as_str()).unwrap_or("none")
            ),
        );
    }

    let product = if request.product.is_some() {
        request.product.filter(|id| project.container(*id).is_some_and(|container| container.is_product()))
    } else {
        let products = project.products();
        if blueprint.products.len() == 1 {
            let name =
                blueprint.products.first().map(|product| product.name.trim().to_ascii_lowercase()).unwrap_or_default();
            let by_name = products.iter().copied().find(|id| {
                project.container(*id).is_some_and(|container| container.name().trim().to_ascii_lowercase() == name)
            });
            by_name.or_else(|| products.first().copied())
        } else {
            products.iter().copied().find(|id| {
                let actual = project
                    .container(*id)
                    .map(|container| container.name().trim().to_ascii_lowercase())
                    .unwrap_or_default();
                blueprint.products.iter().any(|product| product.name.trim().to_ascii_lowercase() == actual)
            })
        }
    };
    let Some(product) = product.filter(|id| project.container(*id).is_some_and(|container| container.is_product()))
    else {
        let status = if request.product.is_some() { "FAIL" } else { "UNKNOWN" };
        verify_row(&mut rows, "product", status, "no document product matches the Blueprint product");
        let mut report_rows = rows;
        if report_rows.iter().all(|row| row.name != "product") {
            verify_row(&mut report_rows, "product", "FAIL", "selected id is not a product container");
        }
        return VerifyReport {
            verdict: finish_verdict(&report_rows).to_owned(),
            rows: report_rows,
            issues,
            revision,
            revision_moved: false,
        };
    };

    // Envelope: the blueprint product against the product container's authored envelope.
    if let Some(spec) = blueprint
        .products
        .iter()
        .find(|candidate| {
            let actual = project
                .container(product)
                .map(|container| container.name().trim().to_ascii_lowercase())
                .unwrap_or_default();
            candidate.name.trim().to_ascii_lowercase() == actual
        })
        .or_else(|| blueprint.products.first())
        && let Some(envelope) = project.container(product).and_then(|container| container.envelope())
    {
        let actual = [envelope.x().millimetres_f64(), envelope.y().millimetres_f64(), envelope.z().millimetres_f64()];
        let expected = [spec.envelope.x, spec.envelope.y, spec.envelope.z];
        let delta = (0..3).map(|axis| (actual[axis] - expected[axis]).abs()).fold(0.0_f64, f64::max);
        if delta <= TOLERANCE_MM {
            verify_row(
                &mut rows,
                "envelope",
                "PASS",
                format!(
                    "product envelope matches within {delta:.3} mm ({:.1} x {:.1} x {:.1} mm)",
                    actual[0], actual[1], actual[2]
                ),
            );
        } else {
            verify_row(
                &mut rows,
                "envelope",
                "FAIL",
                format!(
                    "product envelope differs by {delta:.1} mm: blueprint {:.1} x {:.1} x {:.1} mm, document {:.1} x {:.1} x {:.1} mm",
                    expected[0], expected[1], expected[2], actual[0], actual[1], actual[2]
                ),
            );
        }
    } else if !blueprint.products.is_empty() {
        verify_row(&mut rows, "envelope", "FAIL", "the document product has no authored envelope to compare");
    }

    // Map each blueprint part to an actual node in the product subtree.
    let mut used = HashSet::new();
    let mut matched: Vec<(&Part, Option<Id>)> = Vec::new();
    for part in &blueprint.parts {
        let found = part_node_in_product(project, product, part, &used);
        if let Some(id) = found {
            used.insert(id);
        }
        matched.push((part, found));
    }

    let mut class_failures = Vec::new();
    for (part, found) in &matched {
        let Some(node) = found else {
            continue;
        };
        let expected = class_known_nonempty(&part.class).map(|code| code.to_string());
        let actual = project.class(*node).map(|code| code.to_string());
        if expected.is_some() && expected != actual {
            class_failures.push(format!(
                "part `{}` class: blueprint `{}`, document `{}`",
                part.id,
                part.class,
                actual.as_deref().unwrap_or("none")
            ));
        }
    }
    if class_failures.is_empty() {
        verify_row(&mut rows, "classes", "PASS", "every matched part carries its Blueprint class");
    } else {
        verify_row(&mut rows, "classes", "FAIL", class_failures.join("; "));
    }

    // Parts: read the order package's own parts table and compare presence and extras.
    let parts_table = session.read(Query::Parts);
    let actual_rows: Vec<Value> = match &parts_table {
        Ok(Value::Array(rows)) => rows.clone(),
        Ok(_) => Vec::new(),
        Err(error) => {
            verify_row(&mut rows, "parts", "UNKNOWN", format!("the parts table cannot be read: {error}"));
            Vec::new()
        }
    };
    if !parts_table.as_ref().is_ok_and(Value::is_array) {
        // The row is already recorded as UNKNOWN.
    } else {
        let actual_ids: HashSet<u64> =
            actual_rows.iter().filter_map(|row| row.get("node_id").and_then(Value::as_u64)).collect();
        let mut missing = Vec::new();
        for (part, found) in &matched {
            match found {
                Some(id) if actual_ids.contains(&id.get()) => {}
                Some(id) => {
                    // A non-panel body (rail, plinth or fitting) can be a node without a parts row.
                    if project.object(*id).is_some() || project.instance(*id).is_some() {
                        continue;
                    }
                    missing.push(format!("{} (node {})", part.id, id.get()));
                }
                None => missing.push(format!("{} (not found in product)", part.id)),
            }
        }
        let matched_ids: HashSet<u64> = matched.iter().filter_map(|(_, found)| found.map(Id::get)).collect();
        let mut extra = Vec::new();
        for row in &actual_rows {
            let Some(node_id) = row.get("node_id").and_then(Value::as_u64) else {
                continue;
            };
            let Some(id) = Id::new(node_id) else {
                continue;
            };
            if !project.is_in_subtree(id, product) || id == product {
                continue;
            }
            if matched_ids.contains(&node_id) {
                continue;
            }
            // A node the blueprint did not name is an extra part even when inspect reports nothing.
            let name = project.node(id).map(|node| node.name().to_owned()).unwrap_or_default();
            extra.push(format!("{name} ({node_id})"));
        }
        if missing.is_empty() && extra.is_empty() {
            verify_row(
                &mut rows,
                "parts",
                "PASS",
                format!("{} Blueprint part(s) match the document parts table with no extras", blueprint.parts.len()),
            );
        } else {
            let mut details = Vec::new();
            if !missing.is_empty() {
                details.push(format!("missing: {}", missing.join(", ")));
            }
            if !extra.is_empty() {
                details.push(format!("extra: {}", extra.join(", ")));
            }
            verify_row(&mut rows, "parts", "FAIL", details.join("; "));
        }
    }

    // Coordinates: each Blueprint part's at_mm against the node's world minimum corner.
    let mut coordinate_failures = Vec::new();
    for (part, found) in &matched {
        let Some(expected) = part.at_mm else {
            coordinate_failures.push(format!("part `{}` has no at_mm coordinate", part.id));
            continue;
        };
        let Some(id) = found else {
            coordinate_failures.push(format!("part `{}` is missing, so its coordinate cannot be checked", part.id));
            continue;
        };
        let Some((min, _max)) = project.bounds_world(*id) else {
            coordinate_failures.push(format!("part `{}` has no measurable bounds", part.id));
            continue;
        };
        let actual = [min.x, min.y, min.z];
        let delta = (0..3).map(|axis| (actual[axis] - expected[axis]).abs()).fold(0.0_f64, f64::max);
        if !finite(delta) || delta > TOLERANCE_MM {
            coordinate_failures.push(format!(
                "part `{}` at {:?} mm is actually at [{:.1}, {:.1}, {:.1}] mm (off by {delta:.1} mm)",
                part.id, expected, actual[0], actual[1], actual[2]
            ));
        }
    }
    if blueprint.parts.is_empty() {
        verify_row(&mut rows, "coordinates", "UNKNOWN", "the Blueprint lists no parts to check coordinates against");
    } else if coordinate_failures.is_empty() {
        verify_row(
            &mut rows,
            "coordinates",
            "PASS",
            format!("{} part coordinate(s) match within {TOLERANCE_MM} mm", blueprint.parts.len()),
        );
    } else {
        verify_row(&mut rows, "coordinates", "FAIL", coordinate_failures.join("; "));
    }

    // Dimensions and thicknesses when the Blueprint states them, against the parts table rows.
    let mut size_failures = Vec::new();
    if let Ok(table) = parts_table.as_ref() {
        for (part, found) in &matched {
            let Some(id) = found else { continue };
            let Some(row) = table
                .as_array()
                .and_then(|rows| rows.iter().find(|row| row.get("node_id").and_then(Value::as_u64) == Some(id.get())))
            else {
                continue;
            };
            if let Some(thickness) = part.thickness_mm {
                let actual = row.get("thickness_um").and_then(Value::as_i64).map(|um| um as f64 / 1000.0);
                if let Some(actual) = actual
                    && (actual - thickness).abs() > TOLERANCE_MM
                {
                    size_failures
                        .push(format!("part `{}` thickness: blueprint {thickness} mm, document {actual} mm", part.id));
                }
            }
            if let (Some(length), Some(width)) = (part.length_mm, part.width_mm) {
                let actual_length = row.get("length_um").and_then(Value::as_i64).map(|um| um as f64 / 1000.0);
                let actual_width = row.get("width_um").and_then(Value::as_i64).map(|um| um as f64 / 1000.0);
                if let (Some(actual_length), Some(actual_width)) = (actual_length, actual_width) {
                    let direct =
                        (actual_length - length).abs() <= TOLERANCE_MM && (actual_width - width).abs() <= TOLERANCE_MM;
                    let swapped =
                        (actual_length - width).abs() <= TOLERANCE_MM && (actual_width - length).abs() <= TOLERANCE_MM;
                    if !direct && !swapped {
                        size_failures.push(format!(
                            "part `{}` size: blueprint {length} x {width} mm, document {actual_length} x {actual_width} mm",
                            part.id
                        ));
                    }
                }
            }
        }
    }
    if size_failures.is_empty() {
        verify_row(&mut rows, "sizes", "PASS", "Blueprint part thickness and size agree with the parts table");
    } else {
        verify_row(&mut rows, "sizes", "FAIL", size_failures.join("; "));
    }

    // Panel diagnostics: an unresolved panel diagnosis is a failure, not a pass.
    match session.read(Query::Diagnostics) {
        Ok(Value::Array(diagnostic_rows)) => {
            let mut diagnosed = Vec::new();
            for row in &diagnostic_rows {
                let count = row.get("issues").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
                if count > 0 {
                    let id = row.get("node_id").and_then(Value::as_u64).unwrap_or(0);
                    let name = row.get("name").and_then(Value::as_str).unwrap_or("");
                    diagnosed.push(format!("{name} ({id}): {count}"));
                }
            }
            if diagnosed.is_empty() {
                verify_row(&mut rows, "diagnostics", "PASS", "no panel diagnostics are reported");
            } else {
                verify_row(
                    &mut rows,
                    "diagnostics",
                    "FAIL",
                    format!("panel diagnostics exist: {}", diagnosed.join("; ")),
                );
            }
        }
        Ok(_) => verify_row(&mut rows, "diagnostics", "UNKNOWN", "diagnostics answered in an unexpected shape"),
        Err(error) => verify_row(&mut rows, "diagnostics", "UNKNOWN", format!("diagnostics cannot be read: {error}")),
    }

    // Inspector findings: reuse Session::inspect; never duplicate its rules.
    let findings = session.inspect();
    let errors: Vec<&engine::Finding> =
        findings.iter().filter(|finding| finding.severity == engine::inspect::Severity::Error).collect();
    if errors.is_empty() {
        if findings.is_empty() {
            verify_row(&mut rows, "inspect", "PASS", "the inspector reports no finding");
        } else {
            verify_row(
                &mut rows,
                "inspect",
                "UNKNOWN",
                format!("{} non-error finding(s) remain for review", findings.len()),
            );
        }
    } else {
        let codes: Vec<&str> = errors.iter().map(|finding| finding.code.id()).collect();
        verify_row(
            &mut rows,
            "inspect",
            "FAIL",
            format!("{} inspector error finding(s): {}", errors.len(), codes.join(", ")),
        );
    }

    let verdict = finish_verdict(&rows).to_owned();
    VerifyReport { verdict, rows, issues, revision, revision_moved: false }
}

/// The cut list of one catalogue material, accumulated for the aggregate feasibility gate.
struct CutList {
    material: ItemId,
    sheet: Sheet,
    available: u64,
    area_mm2: f64,
    part_ids: Vec<String>,
}

fn validate_with_material_sheets<F>(blueprint: &Blueprint, mut resolve: F) -> Vec<BlueprintIssue>
where
    F: FnMut(&Part) -> MaterialSheet,
{
    let mut issues = validate_blueprint(blueprint);
    let mut lists: BTreeMap<ItemId, CutList> = BTreeMap::new();
    for (index, part) in blueprint.parts.iter().enumerate() {
        let (Some(length_mm), Some(width_mm)) = (part.length_mm, part.width_mm) else {
            continue;
        };
        if !finite(length_mm) || !finite(width_mm) || length_mm <= 0.0 || width_mm <= 0.0 {
            continue;
        }
        let (Some(length), Some(width)) =
            (Length::from_millimetres_f64(length_mm), Length::from_millimetres_f64(width_mm))
        else {
            continue;
        };
        let resolved = resolve(part);
        let sheet = resolved.sheet;
        if !part_fits_sheet(length, width, sheet) {
            issue(
                &mut issues,
                "SHEET_FIT",
                format!("parts[{index}]"),
                Some(&part.id),
                format!(
                    "part `{}` is {} x {} mm and leaves the sheet {} x {} mm in both turns; split or resize it before building",
                    part.id,
                    length.millimetres_f64(),
                    width.millimetres_f64(),
                    sheet.length.millimetres_f64(),
                    sheet.width.millimetres_f64()
                ),
            );
        }
        if let (Some(material), Some(available)) = (resolved.material, resolved.available) {
            let list = lists.entry(material).or_insert_with(|| CutList {
                material,
                sheet,
                available,
                area_mm2: 0.0,
                part_ids: Vec::new(),
            });
            list.available = list.available.min(available);
            list.area_mm2 += length_mm * width_mm;
            list.part_ids.push(part.id.clone());
        }
    }
    for list in lists.values() {
        let sheet_area = list.sheet.length.millimetres_f64() * list.sheet.width.millimetres_f64();
        if !finite(sheet_area) || sheet_area <= 0.0 || list.area_mm2 <= 0.0 {
            continue;
        }
        let needed = (list.area_mm2 / sheet_area).ceil().max(1.0) as u64;
        if needed > list.available {
            let names = if list.part_ids.len() <= 12 {
                list.part_ids.join(", ")
            } else {
                format!("{}, and {} more", list.part_ids[..12].join(", "), list.part_ids.len() - 12)
            };
            issue(
                &mut issues,
                "SHEET_FIT",
                "parts",
                Some(&list.material.to_string()),
                format!(
                    "cut list for material `{}` needs {needed} sheet(s) of {} x {} mm but the catalogue stocks {}; parts: {}",
                    list.material,
                    list.sheet.length.millimetres_f64(),
                    list.sheet.width.millimetres_f64(),
                    list.available,
                    names
                ),
            );
        }
    }
    issues
}

/// Validates a Blueprint and adds the pre-build sheet gate: every stated part size must fit the
/// workshop's sheet in one of the two turns a saw allows (`SHEET_FIT`), so an oversized bottom is
/// refused before a CAD command instead of only by `inspect` after the build.
pub fn validate_blueprint_with_sheet(blueprint: &Blueprint, sheet: Sheet) -> Vec<BlueprintIssue> {
    validate_with_material_sheets(blueprint, |_| MaterialSheet { material: None, sheet, available: None })
}

/// The same gate against the session's catalogue materials and workshop profile: each part reads
/// the sheet of the material it names, and a material with a stock overlay also checks the cut list
/// against the sheets on hand. Both checks share [`engine::inspect::part_fits_sheet`] with `inspect`.
pub fn validate_blueprint_for_session(blueprint: &Blueprint, session: &Session) -> Vec<BlueprintIssue> {
    validate_with_material_sheets(blueprint, |part| {
        material_sheet(session.catalogue(), part.material.as_deref(), session.profile())
    })
}

/// The JSON answer of `blueprint_check`: `{ok, issues:[{code,path,node_id,text}]}` against the
/// default workshop sheet.
pub fn check_answer(blueprint: &Blueprint) -> Value {
    check_answer_with_sheet(blueprint, Sheet::default())
}

/// The same answer against the session's workshop sheet.
pub fn check_answer_with_sheet(blueprint: &Blueprint, sheet: Sheet) -> Value {
    let issues = validate_blueprint_with_sheet(blueprint, sheet);
    json!({ "ok": issues.is_empty(), "issues": issues })
}

/// The answer against the session's catalogue sheets and workshop profile.
pub fn check_answer_for_session(session: &Session, blueprint: &Blueprint) -> Value {
    let issues = validate_blueprint_for_session(blueprint, session);
    json!({ "ok": issues.is_empty(), "issues": issues })
}

/// A field name quoted after `prefix` in a serde message, when the message has that shape.
fn quoted_field<'a>(message: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = message.strip_prefix(prefix)?.strip_prefix('`')?;
    let end = rest.find('`')?;
    Some(&rest[..end])
}

/// The path of the first object key named `key` in `value`, as a JSON-ish dotted path.
fn key_path(value: &Value, key: &str, prefix: &str) -> Option<String> {
    match value {
        Value::Object(map) => {
            for (name, child) in map {
                let path = if prefix.is_empty() { name.clone() } else { format!("{prefix}.{name}") };
                if name == key {
                    return Some(path);
                }
                if let Some(found) = key_path(child, key, &path) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                let path = format!("{prefix}[{index}]");
                if let Some(found) = key_path(child, key, &path) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

fn first_missing_status(root: &Value, prefix: &str) -> Option<String> {
    if let Some(items) = root.get("products").and_then(Value::as_array) {
        for (index, product) in items.iter().enumerate() {
            if let Some(envelope) = product.get("envelope")
                && envelope.is_object()
                && envelope.get("status").is_none()
            {
                return Some(format!("{prefix}products[{index}].envelope.status"));
            }
            if let Some(construction) = product.get("construction").filter(|value| value.is_object())
                && construction.get("status").is_none()
            {
                return Some(format!("{prefix}products[{index}].construction.status"));
            }
        }
    }
    for key in ["sections", "spaces", "components", "dimensions", "parts", "checks"] {
        if let Some(items) = root.get(key).and_then(Value::as_array) {
            for (index, item) in items.iter().enumerate() {
                if item.is_object() && item.get("status").is_none() {
                    return Some(format!("{prefix}{key}[{index}].status"));
                }
            }
        }
    }
    None
}

fn missing_field_path(value: &Value, field: &str) -> String {
    if field == "blueprint" {
        return "blueprint".to_owned();
    }
    let (root, prefix) = match value.get("blueprint") {
        Some(blueprint) => (blueprint, "blueprint.".to_owned()),
        None => (value, String::new()),
    };
    if field == "status"
        && let Some(path) = first_missing_status(root, &prefix)
    {
        return path;
    }
    if matches!(field, "x" | "y" | "z")
        && let Some(products) = root.get("products").and_then(Value::as_array)
    {
        for (index, product) in products.iter().enumerate() {
            if let Some(envelope) = product.get("envelope")
                && envelope.is_object()
                && envelope.get(field).is_none()
            {
                return format!("{prefix}products[{index}].envelope.{field}");
            }
        }
    }
    // A missing field names its record when the record is in a known collection.
    for key in
        ["products", "sections", "spaces", "components", "dimensions", "parts", "checks", "assumptions", "questions"]
    {
        if let Some(items) = root.get(key).and_then(Value::as_array) {
            for (index, item) in items.iter().enumerate() {
                if item.is_object() && item.get(field).is_none() && item.get("id").is_none() {
                    return format!("{prefix}{key}[{index}].{field}");
                }
            }
        }
    }
    let root_path = prefix.trim_end_matches('.');
    if root_path.is_empty() { format!("$.{field}") } else { format!("{root_path}.{field}") }
}

fn schema_issue(error: &serde_json::Error, arguments: &Value) -> BlueprintIssue {
    let raw = error.to_string();
    let (path, text) = if let Some(field) = quoted_field(&raw, "unknown field ") {
        let path = key_path(arguments, field, "").unwrap_or_else(|| field.to_owned());
        let text = format!(
            "schema error at `{path}`: unknown field `{field}`; the Blueprint schema refuses keys it does not name, so remove it or use a schema field"
        );
        (path, text)
    } else if let Some(field) = quoted_field(&raw, "missing field ") {
        let path = missing_field_path(arguments, field);
        let text = format!(
            "schema error at `{path}`: missing required field `{field}`; add it to the record before calling blueprint_check or blueprint_verify"
        );
        (path, text)
    } else {
        let path = "blueprint".to_owned();
        let short: String = raw.chars().take(240).collect();
        let text = format!("schema error at `{path}`: {short}");
        (path, text)
    };
    BlueprintIssue { code: "SCHEMA_INVALID".to_owned(), path, node_id: None, text }
}

/// Parses `blueprint_check` arguments, reporting a schema failure as a named, actionable issue.
pub fn parse_check_arguments(arguments: &Value) -> Result<BlueprintCheckRequest, BlueprintIssue> {
    serde_json::from_value(arguments.clone()).map_err(|error| schema_issue(&error, arguments))
}

/// Parses `blueprint_verify` arguments with the same readable schema failure.
pub fn parse_verify_arguments(arguments: &Value) -> Result<BlueprintVerifyRequest, BlueprintIssue> {
    serde_json::from_value(arguments.clone()).map_err(|error| schema_issue(&error, arguments))
}

/// The failed answer of a schema error: the error sentence plus the same `{ok, issues}` shape the
/// validation answer carries, so a caller can read either.
pub fn schema_refusal(issue: &BlueprintIssue) -> Value {
    json!({ "ok": false, "issues": [issue], "error": issue.text })
}

/// The JSON answer of `blueprint_verify`: the verdict, the table, issues and read-only facts.
pub fn verify_answer(session: &Session, request: &BlueprintVerifyRequest) -> Value {
    let report = verify_blueprint(session, request);
    json!({
        "ok": report.verdict == "PASS",
        "verdict": report.verdict,
        "rows": report.rows,
        "issues": report.issues,
        "revision": report.revision,
        "revision_moved": report.revision_moved,
        "wrote": false,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use testkit::{sample_catalog, sample_product_project};

    fn part(id: &str, role: &str, class: &str, status: Status) -> Part {
        Part {
            id: id.to_owned(),
            role: role.to_owned(),
            class: class.to_owned(),
            product: Some("P1".to_owned()),
            group: None,
            material: Some("board".to_owned()),
            thickness_mm: Some(16.0),
            length_mm: Some(720.0),
            width_mm: Some(560.0),
            at_mm: Some([0.0, 0.0, 0.0]),
            stance: Some("post".to_owned()),
            edge_band: Vec::new(),
            status,
            space: None,
            geometry: None,
            source: Some("sheet".to_owned()),
            source_status: None,
            node_id: None,
            confirmed_by: None,
        }
    }

    fn base_blueprint() -> Blueprint {
        Blueprint {
            schema: BLUEPRINT_SCHEMA.to_owned(),
            units: "mm".to_owned(),
            products: vec![Product {
                id: "P1".to_owned(),
                name: "wardrobe".to_owned(),
                class: "10.01.03".to_owned(),
                envelope: EnvelopeSpec { x: 2964.0, y: 600.0, z: 2932.0, status: Status::Confirmed },
                construction: Some(Construction {
                    door_type: "hinged".to_owned(),
                    gaps: Vec::new(),
                    two_sided: false,
                    status: Status::Confirmed,
                }),
            }],
            sections: vec![Section {
                id: "S1".to_owned(),
                product: Some("P1".to_owned()),
                x0: 0.0,
                x1: 1120.0,
                status: Status::Confirmed,
            }],
            spaces: Vec::new(),
            components: Vec::new(),
            dimensions: vec![Dimension {
                id: "D1".to_owned(),
                value: 2964.0,
                unit: "mm".to_owned(),
                measures: "overall width".to_owned(),
                view: Some("front".to_owned()),
                status: Status::Confirmed,
                evidence: Some("top chain".to_owned()),
                product: Some("P1".to_owned()),
                source: Some("sheet".to_owned()),
            }],
            parts: vec![part("p-left", "upright", "10.10", Status::Confirmed)],
            checks: vec![Check {
                name: "width_chain".to_owned(),
                expression: "1120+560+1120+4*16".to_owned(),
                result: 2864.0,
                expected: 2864.0,
                ok: true,
                status: Status::Confirmed,
            }],
            assumptions: Vec::new(),
            questions: Vec::new(),
            next: Some("furniture-validation".to_owned()),
        }
    }

    fn codes(issues: &[BlueprintIssue]) -> Vec<&str> {
        issues.iter().map(|issue| issue.code.as_str()).collect()
    }

    #[test]
    fn blueprint_example_json_parses_and_denies_unknown_fields() {
        let example = json!({
            "schema": "z3l.furniture-blueprint/1", "units": "mm",
            "products": [{"id":"P1","name":"wardrobe","class":"10.01.03",
              "envelope":{"x":2964,"y":600,"z":2932,"status":"CONFIRMED"},
              "construction":{"door_type":"hinged","gaps":[],"two_sided":false,"status":"CONFIRMED"}}],
            "sections": [{"id":"S1","product":"P1","x0":0,"x1":1120,"status":"CONFIRMED"}],
            "spaces": [{"id":"A1","section":"S1","kind":"mezzanine","z0":2500,"z1":2932,
              "bottom_part":"p-mez-bottom","top_part":"p-roof","status":"CONFIRMED"}],
            "components": [{"id":"D1","kind":"drawer","space":"S1-lower","class":"10.30","front_class":"10.26",
              "parts":["p-d1-front","p-d1-side-l","p-d1-side-r","p-d1-bottom","p-d1-back"],
              "height_mm":226,"status":"INFERRED","blockers":["confirm drawer construction"]}],
            "dimensions": [
              {"id":"D1","value":2964,"unit":"mm","measures":"overall width","view":"front","status":"CONFIRMED","evidence":"top chain"},
              {"id":"D2","value":100,"unit":"mm","measures":"unresolved remainder","status":"UNKNOWN","evidence":"2964-2864"}],
            "parts": [{"id":"p-left","role":"upright","class":"10.10","product":"P1","group":"carcass",
              "material":"board","thickness_mm":16,"length_mm":2000,"width_mm":600,"at_mm":[0,0,0],
              "stance":"post","edge_band":[],"status":"CONFIRMED"}],
            "checks": [{"name":"width_chain","expression":"1120+560+1120+4*16","result":2864,"expected":2964,"ok":false,"status":"UNKNOWN"}],
            "assumptions": [{"id":"S1","value":"...","text":"...","requires_confirm":true}],
            "questions": [{"id":"Q1","blocking":true,"text":"What occupies the remaining 100 mm?"}],
            "next": "furniture-validation"
        });
        let parsed: Blueprint = serde_json::from_value(example).expect("the documented schema parses");
        assert_eq!(parsed.schema, BLUEPRINT_SCHEMA);
        let mut bad = serde_json::to_value(&parsed).expect("writes");
        bad["unexpected_key"] = json!(1);
        assert!(serde_json::from_value::<Blueprint>(bad).is_err(), "an unknown field is refused");
        let mut bad_status = serde_json::to_value(base_blueprint()).expect("writes");
        bad_status["parts"][0]["status"] = json!("BOGUS");
        assert!(serde_json::from_value::<Blueprint>(bad_status).is_err(), "an unknown status is refused");
    }

    #[test]
    fn f1_grid_background_produces_no_part_and_background_roles_are_refused() {
        let blueprint = base_blueprint();
        assert!(validate_blueprint(&blueprint).is_empty(), "{:?}", validate_blueprint(&blueprint));
        let mut bad = blueprint.clone();
        bad.parts.push(part("p-grid", "background grid", "10.11", Status::Confirmed));
        let found = validate_blueprint(&bad);
        assert!(codes(&found).contains(&"BACKGROUND_PART"), "{found:?}");
    }

    #[test]
    fn f2_filler_requires_confirmed_or_asked_and_free_space_is_never_a_part() {
        let mut blueprint = base_blueprint();
        blueprint.spaces.push(Space {
            id: "S1-free".to_owned(),
            section: Some("S1".to_owned()),
            kind: "free_space".to_owned(),
            x0: Some(0.0),
            x1: Some(560.0),
            z0: Some(0.0),
            z1: Some(720.0),
            bottom_part: None,
            top_part: None,
            status: Status::Confirmed,
        });
        let mut filler = part("p-fill", "filler", "20.07", Status::Inferred);
        filler.space = Some("S1-free".to_owned());
        blueprint.parts.push(filler);
        let found = validate_blueprint(&blueprint);
        assert!(codes(&found).contains(&"FILLER_UNCONFIRMED"), "{found:?}");
        assert!(codes(&found).contains(&"FREE_SPACE_PART"), "{found:?}");
        let mut confirmed = blueprint.clone();
        if let Some(entry) = confirmed.parts.last_mut() {
            entry.status = Status::Confirmed;
            entry.space = None;
        }
        assert!(validate_blueprint(&confirmed).is_empty(), "{:?}", validate_blueprint(&confirmed));
        if let Some(entry) = confirmed.parts.last_mut() {
            entry.status = Status::Asked;
        }
        assert!(validate_blueprint(&confirmed).is_empty(), "ASKED filler is allowed");
    }

    #[test]
    fn f3_drawer_needs_front_two_sides_bottom_and_back() {
        let mut blueprint = base_blueprint();
        blueprint.parts.extend([
            part("p-d1-front", "drawer_front", "10.26", Status::Confirmed),
            part("p-d1-side-l", "side", "10.13", Status::Confirmed),
            part("p-d1-side-r", "side", "10.13", Status::Confirmed),
            part("p-d1-bottom", "bottom", "10.13", Status::Confirmed),
            part("p-d1-back", "back", "10.13", Status::Confirmed),
        ]);
        blueprint.components.push(Component {
            id: "D1".to_owned(),
            kind: "drawer".to_owned(),
            space: Some("S1".to_owned()),
            class: "10.30".to_owned(),
            front_class: Some("10.26".to_owned()),
            parts: vec![
                "p-d1-front".to_owned(),
                "p-d1-side-l".to_owned(),
                "p-d1-side-r".to_owned(),
                "p-d1-bottom".to_owned(),
                "p-d1-back".to_owned(),
            ],
            height_mm: Some(226.0),
            status: Status::Confirmed,
            blockers: Vec::new(),
            has_bottom: None,
            has_top: None,
            bottom_part: None,
            top_part: None,
            material: None,
            thickness_mm: None,
            source_status: None,
        });
        assert!(validate_blueprint(&blueprint).is_empty(), "{:?}", validate_blueprint(&blueprint));
        let mut incomplete = blueprint.clone();
        if let Some(component) = incomplete.components.first_mut() {
            component.parts.retain(|id| id != "p-d1-side-r");
        }
        let found = validate_blueprint(&incomplete);
        assert!(codes(&found).contains(&"DRAWER_INCOMPLETE"), "{found:?}");
    }

    #[test]
    fn f4_mezzanine_needs_its_own_bottom_and_top() {
        let mut blueprint = base_blueprint();
        blueprint.parts.extend([
            part("p-mez-bottom", "bottom", "10.11", Status::Confirmed),
            part("p-roof", "top", "10.11", Status::Confirmed),
        ]);
        blueprint.spaces.push(Space {
            id: "A1".to_owned(),
            section: Some("S1".to_owned()),
            kind: "mezzanine".to_owned(),
            x0: Some(0.0),
            x1: Some(1120.0),
            z0: Some(2500.0),
            z1: Some(2932.0),
            bottom_part: Some("p-mez-bottom".to_owned()),
            top_part: Some("p-roof".to_owned()),
            status: Status::Confirmed,
        });
        assert!(validate_blueprint(&blueprint).is_empty(), "{:?}", validate_blueprint(&blueprint));
        let mut missing_bottom = blueprint.clone();
        if let Some(space) = missing_bottom.spaces.first_mut() {
            space.bottom_part = None;
        }
        let found = validate_blueprint(&missing_bottom);
        assert!(codes(&found).contains(&"MEZZANINE_INCOMPLETE"), "{found:?}");

        blueprint.components.push(Component {
            id: "M1".to_owned(),
            kind: "mezzanine".to_owned(),
            space: Some("A1".to_owned()),
            class: "10.30".to_owned(),
            front_class: None,
            parts: vec!["p-mez-bottom".to_owned(), "p-roof".to_owned()],
            height_mm: None,
            status: Status::Confirmed,
            blockers: Vec::new(),
            has_bottom: Some(true),
            has_top: Some(true),
            bottom_part: Some("p-mez-bottom".to_owned()),
            top_part: Some("p-roof".to_owned()),
            material: None,
            thickness_mm: None,
            source_status: None,
        });
        assert!(validate_blueprint(&blueprint).is_empty(), "{:?}", validate_blueprint(&blueprint));
        let mut no_top = blueprint.clone();
        if let Some(component) = no_top.components.first_mut() {
            component.has_top = Some(false);
        }
        assert!(codes(&validate_blueprint(&no_top)).contains(&"MEZZANINE_INCOMPLETE"));
    }

    #[test]
    fn f5_mismatched_chain_fails_and_demands_unknown_remainder_and_question() {
        let mut blueprint = base_blueprint();
        blueprint.checks[0].result = 2864.0;
        blueprint.checks[0].expected = 2964.0;
        blueprint.checks[0].ok = false;
        blueprint.checks[0].status = Status::Unknown;
        blueprint.dimensions.push(Dimension {
            id: "D2".to_owned(),
            value: 100.0,
            unit: "mm".to_owned(),
            measures: "unresolved remainder".to_owned(),
            view: None,
            status: Status::Unknown,
            evidence: Some("2964-2864".to_owned()),
            product: Some("P1".to_owned()),
            source: Some("sheet".to_owned()),
        });
        let found = validate_blueprint(&blueprint);
        assert!(codes(&found).contains(&"CHAIN_MISMATCH"), "{found:?}");
        assert!(codes(&found).contains(&"QUESTION_REQUIRED"), "the remainder needs a blocking question: {found:?}");
        // Invented filler cannot close the chain.
        let mut invented = blueprint.clone();
        invented.parts.push(part("p-right-fill", "filler", "20.07", Status::Unknown));
        invented.questions.push(Question {
            id: "Q1".to_owned(),
            blocking: true,
            text: "What occupies the remaining 100 mm?".to_owned(),
            answer: None,
            answered: None,
        });
        let found = validate_blueprint(&invented);
        assert!(codes(&found).contains(&"FILLER_UNCONFIRMED"), "{found:?}");
        assert!(codes(&found).contains(&"QUESTION_UNANSWERED"), "{found:?}");
        assert!(codes(&found).contains(&"CHAIN_MISMATCH"), "{found:?}");
    }

    #[test]
    fn f6_views_of_one_product_must_agree_on_shared_dimensions() {
        let mut blueprint = base_blueprint();
        blueprint.dimensions.push(Dimension {
            id: "D2".to_owned(),
            value: 2964.0,
            unit: "mm".to_owned(),
            measures: "overall width".to_owned(),
            view: Some("top".to_owned()),
            status: Status::Confirmed,
            evidence: Some("top dimension".to_owned()),
            product: Some("P1".to_owned()),
            source: Some("sheet".to_owned()),
        });
        assert!(validate_blueprint(&blueprint).is_empty(), "{:?}", validate_blueprint(&blueprint));
        if let Some(second) = blueprint.dimensions.get_mut(1) {
            second.value = 2800.0;
        }
        let found = validate_blueprint(&blueprint);
        assert!(codes(&found).contains(&"DIMENSION_CONFLICT"), "{found:?}");
    }

    #[test]
    fn f7_inferred_cannot_be_silently_promoted_and_classes_must_exist() {
        let mut blueprint = base_blueprint();
        blueprint.components.push(Component {
            id: "C1".to_owned(),
            kind: "carcass".to_owned(),
            space: None,
            class: "10.30".to_owned(),
            front_class: None,
            parts: vec!["p-left".to_owned()],
            height_mm: None,
            status: Status::Inferred,
            blockers: vec!["confirm hidden rail".to_owned()],
            has_bottom: None,
            has_top: None,
            bottom_part: None,
            top_part: None,
            material: None,
            thickness_mm: None,
            source_status: None,
        });
        assert!(validate_blueprint(&blueprint).is_empty(), "{:?}", validate_blueprint(&blueprint));
        let mut promoted = blueprint.clone();
        if let Some(component) = promoted.components.first_mut() {
            component.status = Status::Confirmed;
        }
        assert!(codes(&validate_blueprint(&promoted)).contains(&"INFERRED_PROMOTED"));
        let mut bad_class = blueprint.clone();
        bad_class.parts.push(part("p-unknown", "shelf", "99.99.99", Status::Confirmed));
        assert!(codes(&validate_blueprint(&bad_class)).contains(&"UNKNOWN_CLASS"));
    }

    #[test]
    fn sheet_fit_refuses_an_oversized_part_before_building_and_allows_a_turned_fit() {
        let mut blueprint = base_blueprint();
        let mut bottom = part("p-bottom", "bottom", "10.11", Status::Confirmed);
        bottom.length_mm = Some(2864.0);
        bottom.width_mm = Some(600.0);
        blueprint.parts.push(bottom);
        let found = validate_blueprint_with_sheet(&blueprint, Sheet::default());
        assert!(codes(&found).contains(&"SHEET_FIT"), "{found:?}");
        assert_eq!(check_answer_with_sheet(&blueprint, Sheet::default())["ok"], json!(false));
        assert!(
            validate_blueprint(&blueprint).is_empty(),
            "the size rule is the sheet gate, not the pure schema check"
        );

        let mut turned = base_blueprint();
        let mut side = part("p-turned", "side", "10.10", Status::Confirmed);
        side.length_mm = Some(2000.0);
        side.width_mm = Some(2800.0);
        turned.parts.push(side);
        assert!(
            !codes(&validate_blueprint_with_sheet(&turned, Sheet::default())).contains(&"SHEET_FIT"),
            "a 2000 x 2800 part fits the 2800 x 2070 sheet turned"
        );
    }

    #[test]
    fn f8_ambiguous_reading_stays_unknown_and_requires_a_blocking_question() {
        let mut blueprint = base_blueprint();
        blueprint.dimensions[0].status = Status::Unknown;
        blueprint.dimensions[0].evidence = Some("label unreadable".to_owned());
        let found = validate_blueprint(&blueprint);
        assert!(codes(&found).contains(&"UNRESOLVED_UNKNOWN"), "{found:?}");
        assert!(codes(&found).contains(&"QUESTION_REQUIRED"), "{found:?}");
        let mut with_question = blueprint.clone();
        with_question.questions.push(Question {
            id: "Q1".to_owned(),
            blocking: true,
            text: "Is the overall width 2964 mm?".to_owned(),
            answer: None,
            answered: None,
        });
        let found = validate_blueprint(&with_question);
        assert!(codes(&found).contains(&"QUESTION_UNANSWERED"), "{found:?}");
        with_question.dimensions[0].status = Status::Confirmed;
        with_question.questions[0].answered = Some(true);
        with_question.questions[0].answer = Some("yes".to_owned());
        assert!(validate_blueprint(&with_question).is_empty(), "{:?}", validate_blueprint(&with_question));
    }

    #[test]
    fn observation_validates_layers_units_and_unknown_fields() {
        let observation: Observation = serde_json::from_value(json!({
            "schema": "z3l.observation/1",
            "images": [{"source": "1", "kind": "drawing", "unit": "mm", "views": ["front", "side"]}],
            "products": [{"id": "P1", "name": "wardrobe", "views": [{"source": "1", "view": "front"}]}],
            "layers": [{"source": "1", "geometry": ["[1,2,3,4]"], "background": ["grid"], "free_space": []}],
            "dimensions": [{"id": "D1", "value": 2964, "unit": "mm", "measures": "overall width", "status": "CONFIRMED"}],
            "questions": [],
            "next": "furniture-blueprint"
        }))
        .expect("the Observation Sheet schema parses");
        assert!(validate_observation(&observation).is_empty(), "{:?}", validate_observation(&observation));
        let mut bad_unit = observation.clone();
        bad_unit.images[0].unit = Some("UNKNOWN".to_owned());
        assert!(codes(&validate_observation(&bad_unit)).contains(&"UNIT_UNKNOWN"));
        let mut bad_field = serde_json::to_value(&observation).expect("writes");
        bad_field["extra"] = json!(true);
        assert!(serde_json::from_value::<Observation>(bad_field).is_err());
    }

    #[test]
    fn blueprint_verify_passes_a_reference_and_fails_missing_extra_or_wrong_coordinates_with_empty_inspect() {
        use model::{Container, Envelope, PanelNominalSize, Placement, Project, PropertyValue, SYSTEM_CLASS};
        use testkit::millimetres;

        let mut project =
            Project::new(Container::new(Id::new(1).expect("root id"), "Root", Placement::IDENTITY, Vec::new()))
                .expect("empty project");
        let root = project.root().id();
        let envelope = Envelope::new(millimetres(600), millimetres(560), millimetres(720)).expect("a valid envelope");
        let product = project
            .add_product(root, "Cabinet", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
            .expect("product");
        let size = PanelNominalSize::new(millimetres(600), millimetres(300)).expect("panel size");
        let shelf =
            project.add_panel(product, "p-shelf", size, None, millimetres(18), Placement::IDENTITY).expect("panel");
        let back = "10.12".parse::<ClassCode>().expect("registered class");
        project.set_property(shelf, SYSTEM_CLASS, PropertyValue::class(back)).expect("class property");
        let session = Session::with_directory(project.clone(), sample_catalog());
        assert!(session.inspect().is_empty(), "the reference fixture has a clean inspector");

        let mut blueprint = base_blueprint();
        blueprint.products[0].class = "70.01".to_owned();
        blueprint.products[0].name = "Cabinet".to_owned();
        blueprint.products[0].envelope = EnvelopeSpec { x: 600.0, y: 560.0, z: 720.0, status: Status::Confirmed };
        blueprint.sections[0].x1 = 600.0;
        blueprint.dimensions[0].value = 600.0;
        blueprint.checks[0].result = 600.0;
        blueprint.checks[0].expected = 600.0;
        let mut shelf_part = part("p-shelf", "back", "10.12", Status::Confirmed);
        shelf_part.thickness_mm = Some(18.0);
        shelf_part.length_mm = Some(600.0);
        shelf_part.width_mm = Some(300.0);
        shelf_part.at_mm = Some([0.0, 0.0, 0.0]);
        blueprint.parts = vec![shelf_part];
        let request = BlueprintVerifyRequest { blueprint: blueprint.clone(), product: Some(product) };
        let before = session.project().revision().get();
        let reference = verify_blueprint(&session, &request);
        assert_eq!(reference.verdict, "PASS", "{reference:?}");
        assert_eq!(session.project().revision().get(), before, "verify writes nothing");
        assert!(!session.can_undo(), "verify leaves no undo entry");
        assert_eq!(check_answer(&blueprint)["ok"], json!(true));
        assert_eq!(session.project().revision().get(), before, "check writes nothing");

        // Missing part: even with a clean inspector the verdict is FAIL.
        let mut missing = request.clone();
        let mut ghost = part("p-missing", "back", "10.12", Status::Confirmed);
        ghost.at_mm = Some([10.0, 10.0, 10.0]);
        missing.blueprint.parts.push(ghost);
        let report = verify_blueprint(&session, &missing);
        assert_eq!(report.verdict, "FAIL", "{report:?}");
        assert!(report.rows.iter().any(|row| row.name == "parts" && row.status == "FAIL"), "{report:?}");

        // Extra part: add a second panel to the document without naming it in the Blueprint.
        let extra_size = PanelNominalSize::new(millimetres(100), millimetres(100)).expect("extra size");
        let extra_placement: Placement = serde_json::from_value(json!({
            "translation": [0.0, 0.0, 400.0],
            "rotation": [0.0, 0.0, 0.0, 1.0]
        }))
        .expect("extra placement");
        let extra = project
            .add_panel(product, "p-extra", extra_size, None, millimetres(18), extra_placement)
            .expect("extra panel");
        project.set_property(extra, SYSTEM_CLASS, PropertyValue::class(back)).expect("extra class");
        let mut session = Session::with_directory(project, sample_catalog());
        assert!(session.inspect().is_empty(), "the extra fixture is still clean");
        let report = verify_blueprint(&session, &request);
        assert_eq!(report.verdict, "FAIL", "{report:?}");
        assert!(
            report.rows.iter().any(|row| row.name == "parts" && row.status == "FAIL" && row.detail.contains("extra")),
            "{report:?}"
        );

        // Wrong coordinate: the panel exists but its stated at_mm is wrong.
        let mut wrong = request.clone();
        wrong.blueprint.parts[0].at_mm = Some([10.0, 0.0, 0.0]);
        let report = verify_blueprint(&session, &wrong);
        assert_eq!(report.verdict, "FAIL", "{report:?}");
        assert!(report.rows.iter().any(|row| row.name == "coordinates" && row.status == "FAIL"), "{report:?}");

        // Plan mode answers the same read-only calls without moving the revision.
        let before = session.project().revision().get();
        session.set_agent_mode(engine::AgentMode::Plan);
        let plan = verify_answer(&session, &request);
        assert_eq!(plan["verdict"], json!("FAIL"), "the extra part still fails in Plan: {plan}");
        assert_eq!(plan["revision_moved"], json!(false));
        assert_eq!(session.project().revision().get(), before);
        assert!(!session.can_undo());
    }

    #[test]
    fn blueprint_verify_on_the_sample_product_fixture_fails_for_missing_parts() {
        let (project, product) = sample_product_project();
        let session = Session::with_directory(project, sample_catalog());
        let envelope = session
            .project()
            .container(product)
            .and_then(|container| container.envelope())
            .expect("the sample product has an envelope");
        let mut blueprint = base_blueprint();
        blueprint.products[0].class = "70.01".to_owned();
        blueprint.products[0].name =
            session.project().container(product).map(|container| container.name().to_owned()).unwrap_or_default();
        blueprint.products[0].envelope = EnvelopeSpec {
            x: envelope.x().millimetres_f64(),
            y: envelope.y().millimetres_f64(),
            z: envelope.z().millimetres_f64(),
            status: Status::Confirmed,
        };
        blueprint.dimensions[0].value = envelope.x().millimetres_f64();
        blueprint.checks[0].result = envelope.x().millimetres_f64();
        blueprint.checks[0].expected = envelope.x().millimetres_f64();
        let before = session.project().revision().get();
        let report = verify_blueprint(&session, &BlueprintVerifyRequest { blueprint, product: Some(product) });
        assert_eq!(report.verdict, "FAIL", "the empty sample product has no matching part: {report:?}");
        assert_eq!(session.project().revision().get(), before, "verify writes nothing");
        assert!(!session.can_undo());
    }

    #[test]
    fn sheet_gate_uses_catalogue_material_sheet_and_reports_named_parts() {
        let mut session = Session::with_directory(sample_product_project().0, sample_catalog());
        let mut profile = session.profile().clone();
        profile.sheet =
            Sheet { length: Length::from_micrometres(4_000_000), width: Length::from_micrometres(4_000_000) };
        session.set_profile(profile);
        let mut blueprint = base_blueprint();
        let mut bottom = part("p-bottom", "bottom", "10.11", Status::Confirmed);
        bottom.material = Some("chipboard".to_owned());
        bottom.length_mm = Some(2864.0);
        bottom.width_mm = Some(600.0);
        blueprint.parts = vec![bottom];
        let answer = check_answer_for_session(&session, &blueprint);
        assert_eq!(answer["ok"], json!(false), "{answer}");
        let issues = answer["issues"].as_array().cloned().unwrap_or_default();
        let issue = issues
            .iter()
            .find(|issue| issue["code"] == json!("SHEET_FIT"))
            .expect("the sheet gate names the oversized part");
        let text = issue["text"].as_str().unwrap_or_default();
        assert!(text.contains("p-bottom"), "names the part: {text}");
        assert!(
            text.contains("2800") && text.contains("2070"),
            "names the catalogue sheet, not the larger profile: {text}"
        );
        assert!(issue["path"].as_str().is_some_and(|path| path.contains("parts[0]")), "{issue}");
        let report =
            verify_blueprint(&session, &BlueprintVerifyRequest { blueprint: blueprint.clone(), product: None });
        assert_eq!(report.verdict, "FAIL", "{report:?}");
        assert!(report.issues.iter().any(|issue| issue.code == "SHEET_FIT"), "{report:?}");
    }

    #[test]
    fn split_1120_592_1120_bottom_fits_and_oversized_2864_fails() {
        let mut blueprint = base_blueprint();
        let mut split = Vec::new();
        for (id, length) in [("p-bottom-left", 1120.0), ("p-bottom-middle", 592.0), ("p-bottom-right", 1120.0)] {
            let mut piece = part(id, "bottom", "10.11", Status::Confirmed);
            piece.material = Some("board".to_owned());
            piece.length_mm = Some(length);
            piece.width_mm = Some(600.0);
            split.push(piece);
        }
        blueprint.parts = split;
        let answer = check_answer_with_sheet(&blueprint, Sheet::default());
        assert_eq!(answer["ok"], json!(true), "the split cut list fits 2800 x 2070: {answer}");

        let mut oversized = blueprint;
        oversized.parts[0].length_mm = Some(2864.0);
        let refused = check_answer_with_sheet(&oversized, Sheet::default());
        assert_eq!(refused["ok"], json!(false), "{refused}");
        let issue = refused["issues"]
            .as_array()
            .and_then(|issues| issues.iter().find(|issue| issue["code"] == json!("SHEET_FIT")))
            .expect("2864 x 600 is refused");
        let text = issue["text"].as_str().unwrap_or_default();
        assert!(text.contains("p-bottom-left") && text.contains("2864") && text.contains("2800"), "{text}");
    }

    #[test]
    fn schema_errors_name_unknown_parts_meta_and_missing_status_by_path() {
        let mut value = serde_json::to_value(base_blueprint()).expect("serializes");
        value["parts_meta"] = json!([{"foo": 1}]);
        let issue = parse_check_arguments(&json!({ "blueprint": value })).expect_err("unknown field refused");
        assert_eq!(issue.code, "SCHEMA_INVALID");
        assert!(issue.path.contains("parts_meta"), "{issue:?}");
        assert!(issue.text.contains("parts_meta") && issue.text.contains("unknown field"), "{issue:?}");

        let mut missing = serde_json::to_value(base_blueprint()).expect("serializes");
        missing["parts"][0].as_object_mut().expect("part object").remove("status");
        let issue = parse_check_arguments(&json!({ "blueprint": missing })).expect_err("missing status refused");
        assert_eq!(issue.code, "SCHEMA_INVALID");
        assert!(issue.path.contains("parts[0].status"), "{issue:?}");
        assert!(issue.text.contains("status") && issue.text.contains("missing"), "{issue:?}");
        assert!(!issue.text.contains("parts_meta"));
    }
}
