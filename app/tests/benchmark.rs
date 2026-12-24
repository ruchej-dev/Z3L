//! The deterministic Furniture Benchmark (J56): fixtures, expected JSON and a headless runner.
//!
//! Each fixture lives under `app/tests/recipes/benchmark/cases/<id>/` as `input.json` and
//! `expected.json`. The runner reads every case, exercises the same read-only validation and
//! build paths the assistant and the command line use (`mcp::blueprint`, `engine::Session` and the
//! real recipe batch), and asserts the expected verdict and measurable criteria: part recall and
//! precision, class accuracy, coordinate and size tolerance, forbidden findings, tool/batch caps,
//! hard time budget and no false READY. The 2026-12-24 text-only wardrobe scenario runs through
//! the real chat turn with scripted replies and proves the sheet-fit refusal happens before any
//! CAD command with no rework loop.
//!
//! No network, GPU or external model is needed: a real-model canary protocol is documented in
//! `docs/research/furniture-benchmark-J56.md` and stays outside ordinary `cargo test`.

#![allow(clippy::expect_used)]

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use catalog::{CatalogueSource, FolderSource};
use engine::{BatchOptions, BatchStep, Query, Session};
use mcp::{Conversation, MessageDoor, Reply, Scripted, Speaker, ToolCall, Tools, Turn};
use model::{Id, Sheet, WorkshopProfile};
use project::SceneFile;
use serde_json::{Value, json};
use text::Lang;
use units::Length;

const INPUT_SCHEMA: &str = "z3l.furniture-benchmark-input/1";
const EXPECTED_SCHEMA: &str = "z3l.furniture-benchmark-expected/1";

fn recipes_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("recipes")
}

fn benchmark_root() -> PathBuf {
    recipes_root().join("benchmark")
}

fn read_json(path: &Path) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{} is not JSON: {error}", path.display()))
}

#[derive(Clone, Debug)]
struct BenchPart {
    name: String,
    class: String,
    length_mm: Option<f64>,
    width_mm: Option<f64>,
    thickness_mm: Option<f64>,
    at_mm: Option<[f64; 3]>,
}

fn number(value: &Value) -> Option<f64> {
    value.as_f64().or_else(|| value.as_i64().map(|number| number as f64))
}

fn at_of(value: &Value) -> Option<[f64; 3]> {
    let array = value.as_array()?;
    if array.len() != 3 {
        return None;
    }
    Some([number(&array[0])?, number(&array[1])?, number(&array[2])?])
}

fn part_from_json(value: &Value) -> BenchPart {
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .or_else(|| value.get("id").and_then(Value::as_str))
        .unwrap_or("")
        .to_owned();
    BenchPart {
        name,
        class: value.get("class").and_then(Value::as_str).unwrap_or("").to_owned(),
        length_mm: value.get("length_mm").and_then(number),
        width_mm: value.get("width_mm").and_then(number),
        thickness_mm: value.get("thickness_mm").and_then(number),
        at_mm: value.get("at_mm").and_then(at_of),
    }
}

fn scene_parts(session: &Session) -> Vec<BenchPart> {
    let Ok(Value::Array(rows)) = session.read(Query::Parts) else {
        panic!("the scene parts table did not answer as an array");
    };
    let mut parts = Vec::new();
    for row in rows {
        let Some(node_id) = row.get("node_id").and_then(Value::as_u64) else {
            continue;
        };
        let Some(id) = Id::new(node_id) else {
            continue;
        };
        let name = session.project().node(id).map(|node| node.name().to_owned()).unwrap_or_default();
        let at_mm = session.project().bounds_world(id).map(|(min, _max)| [min.x, min.y, min.z]);
        parts.push(BenchPart {
            name,
            class: row.get("class").and_then(Value::as_str).unwrap_or("").to_owned(),
            length_mm: row.get("length_um").and_then(number).map(|um| um / 1000.0),
            width_mm: row.get("width_um").and_then(number).map(|um| um / 1000.0),
            thickness_mm: row.get("thickness_um").and_then(number).map(|um| um / 1000.0),
            at_mm,
        });
    }
    parts.sort_by(|left, right| left.name.cmp(&right.name));
    parts
}

fn lowercase(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Recall = matched truth parts / truth parts; precision = matched predicted parts / predicted
/// parts; missing = predicted parts absent from truth (invented); extra = truth parts the
/// prediction did not cover (omitted).
fn part_metrics(predicted: &[BenchPart], truth: &[BenchPart]) -> Value {
    let truth_by_name: std::collections::HashMap<String, &BenchPart> =
        truth.iter().map(|part| (lowercase(&part.name), part)).collect();
    let predicted_names: HashSet<String> = predicted.iter().map(|part| lowercase(&part.name)).collect();
    let mut matched = 0usize;
    let mut class_ok = 0usize;
    let mut max_coordinate = 0.0_f64;
    let mut max_size = 0.0_f64;
    for part in predicted {
        let key = lowercase(&part.name);
        let Some(actual) = truth_by_name.get(&key) else {
            continue;
        };
        matched += 1;
        if part.class.trim() == actual.class.trim() {
            class_ok += 1;
        }
        if let (Some(left), Some(right)) = (part.at_mm, actual.at_mm) {
            for axis in 0..3 {
                max_coordinate = max_coordinate.max((left[axis] - right[axis]).abs());
            }
        }
        for (left, right) in [
            (part.length_mm, actual.length_mm),
            (part.width_mm, actual.width_mm),
            (part.thickness_mm, actual.thickness_mm),
        ] {
            if let (Some(left), Some(right)) = (left, right) {
                max_size = max_size.max((left - right).abs());
            }
        }
    }
    let missing = predicted.iter().filter(|part| !truth_by_name.contains_key(&lowercase(&part.name))).count();
    let extra = truth.iter().filter(|part| !predicted_names.contains(&lowercase(&part.name))).count();
    let recall = if truth.is_empty() { 1.0 } else { matched as f64 / truth.len() as f64 };
    let precision = if predicted.is_empty() { 1.0 } else { matched as f64 / predicted.len() as f64 };
    let class_accuracy = if matched == 0 { 1.0 } else { class_ok as f64 / matched as f64 };
    json!({
        "part_recall": recall,
        "part_precision": precision,
        "class_accuracy": class_accuracy,
        "missing_parts": missing,
        "extra_parts": extra,
        "max_coordinate_error_mm": max_coordinate,
        "max_size_error_mm": max_size,
    })
}

fn sheet_of(input: &Value) -> Sheet {
    let Some(sheet) = input.get("sheet") else {
        return Sheet::default();
    };
    let length_mm = sheet.get("length_mm").and_then(number).unwrap_or(2800.0);
    let width_mm = sheet.get("width_mm").and_then(number).unwrap_or(2070.0);
    Sheet {
        length: Length::from_micrometres((length_mm * 1000.0).round() as i64),
        width: Length::from_micrometres((width_mm * 1000.0).round() as i64),
    }
}

fn steps_from_value(value: &Value) -> Vec<BatchStep> {
    if let Some(path) = value.get("recipe").and_then(Value::as_str) {
        let text = std::fs::read_to_string(recipes_root().join(path))
            .unwrap_or_else(|error| panic!("cannot read recipe {path}: {error}"));
        return text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                let object: Value =
                    serde_json::from_str(line).unwrap_or_else(|error| panic!("bad recipe line: {error}"));
                step_from_object(&object)
            })
            .collect();
    }
    value
        .get("steps")
        .and_then(Value::as_array)
        .map(|steps| steps.iter().map(step_from_object).collect())
        .unwrap_or_default()
}

fn step_from_object(object: &Value) -> BatchStep {
    let command = object.get("command").and_then(Value::as_str).expect("a step names its command");
    let params = object.get("params").cloned().unwrap_or_else(|| json!({}));
    let step = BatchStep::new(command, params);
    match object.get("as").and_then(Value::as_str) {
        Some(name) => step.named(name),
        None => step,
    }
}

fn session_from_input(input: &Value) -> Session {
    let scene_name = input.get("scene").and_then(Value::as_str).expect("fixture names a scene");
    let scene = SceneFile::read(&recipes_root().join(scene_name))
        .unwrap_or_else(|error| panic!("scene {scene_name} reads: {error}"));
    let catalogue_name = input.get("catalogue").and_then(Value::as_str).unwrap_or("catalogue");
    let catalogue = FolderSource::at(recipes_root().join(catalogue_name))
        .snapshot()
        .unwrap_or_else(|error| panic!("catalogue {catalogue_name} reads: {error}"));
    let mut session = Session::with_directory(scene.into_document(), catalogue);
    if input.get("sheet").is_some() {
        let mut profile: WorkshopProfile = session.profile().clone();
        profile.sheet = sheet_of(input);
        session.set_profile(profile);
    }
    if let Some(product) = input.get("product").and_then(Value::as_u64) {
        let product = Id::new(product).expect("non-zero product id");
        assert!(session.open_product(product), "fixture product {product} opens");
    }
    let steps = steps_from_value(input);
    if !steps.is_empty() {
        let report = session.batch(&steps, BatchOptions::ALL_OR_NOTHING);
        if let Some((number, error)) = report.refusal() {
            panic!("recipe step {number} refused: {error}");
        }
    }
    session
}

fn inspect_metrics(session: &Session) -> Value {
    let findings: Vec<Value> = session.inspect().iter().map(engine::inspect::Finding::wire).collect();
    let codes: Vec<String> =
        findings.iter().filter_map(|finding| finding.get("code").and_then(Value::as_str).map(str::to_owned)).collect();
    let errors = findings.iter().filter(|finding| finding.get("severity") == Some(&json!("error"))).count();
    let warnings = findings.iter().filter(|finding| finding.get("severity") == Some(&json!("warning"))).count();
    json!({
        "inspect_codes": codes,
        "inspect_errors": errors,
        "inspect_warnings": warnings,
    })
}

#[derive(Debug)]
struct Counts {
    reads: usize,
    dispatches: usize,
    repeated_reads: usize,
    repeated_batches: usize,
}

struct CountingDoor<'a> {
    inner: MessageDoor<'a>,
    reads: usize,
    dispatches: usize,
    read_signatures: Vec<String>,
    batches: Vec<Vec<BatchStep>>,
    repeated_reads: usize,
    repeated_batches: usize,
}

impl Tools for CountingDoor<'_> {
    fn dispatch(&mut self, steps: &[BatchStep]) -> engine::BatchReport {
        self.dispatches += 1;
        if self.batches.iter().any(|previous| previous.as_slice() == steps) {
            self.repeated_batches += 1;
        }
        self.batches.push(steps.to_vec());
        self.inner.dispatch(steps)
    }

    fn read(&mut self, call: &ToolCall) -> mcp::Answer {
        self.reads += 1;
        let signature = format!("{}:{}", call.name, call.arguments);
        if self.read_signatures.contains(&signature) {
            self.repeated_reads += 1;
        }
        self.read_signatures.push(signature);
        self.inner.read(call)
    }
}

fn scripted_turn(input: &Value, metrics: &mut Value) -> String {
    let mut session = session_from_input(input);
    session.set_agent_mode(engine::AgentMode::Build);
    let revision_before = session.project().revision().get();
    let prompt = input.get("prompt").and_then(Value::as_str).unwrap_or("build the piece");
    let replies: Vec<Reply> = input
        .get("scripted_replies")
        .and_then(Value::as_array)
        .expect("scripted fixture has replies")
        .iter()
        .map(|reply| match reply.get("kind").and_then(Value::as_str).unwrap_or("say") {
            "read" => {
                let tool = reply.get("tool").and_then(Value::as_str).expect("read reply names a tool");
                Reply::reading(tool, reply.get("arguments").cloned().unwrap_or_else(|| json!({})))
            }
            "say" => Reply::saying(reply.get("text").and_then(Value::as_str).unwrap_or("")),
            "batch" => Reply::calling(steps_from_value(reply)),
            other => panic!("unknown scripted reply kind `{other}`"),
        })
        .collect();
    let mut backend = Scripted::new(replies);
    let mut conversation = Conversation::new();
    conversation.push(Speaker::Person, prompt);
    let mut turn = Turn::new();
    let scope = session.edit_scope();
    let counts = {
        let mut door = CountingDoor {
            inner: MessageDoor::new(&mut session, scope),
            reads: 0,
            dispatches: 0,
            read_signatures: Vec::new(),
            batches: Vec::new(),
            repeated_reads: 0,
            repeated_batches: 0,
        };
        for _ in 0..64 {
            turn.advance(&mut backend, &mut conversation, Lang::En, &mut door);
            if turn.is_done() {
                break;
            }
        }
        Counts {
            reads: door.reads,
            dispatches: door.dispatches,
            repeated_reads: door.repeated_reads,
            repeated_batches: door.repeated_batches,
        }
    };
    if turn.is_done() {
        session.end_edit();
    }
    assert!(turn.is_done(), "the scripted turn reached a final answer");
    let messages = conversation.messages();
    let tool_texts: Vec<String> = messages
        .iter()
        .filter(|message| message.get("role").and_then(Value::as_str) == Some("tool"))
        .filter_map(|message| message.get("content").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let sheet_fit_refused = tool_texts.iter().any(|text| text.contains("SHEET_FIT"));
    let agent_text: String = conversation
        .lines()
        .iter()
        .filter(|line| line.speaker == Speaker::Agent)
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let final_agent = conversation
        .lines()
        .iter()
        .rev()
        .find(|line| line.speaker == Speaker::Agent)
        .map(|line| line.text.clone())
        .unwrap_or_default();
    let sheet_fit_before_build = sheet_fit_refused && counts.dispatches == 0;
    let revision_unchanged = session.project().revision().get() == revision_before;
    let no_undo_entry = !session.can_undo();
    let tool_calls = counts.reads + counts.dispatches;
    let reworks = counts.repeated_batches + counts.repeated_reads + counts.dispatches;
    if let Some(object) = metrics.as_object_mut() {
        object.insert("tool_calls".to_owned(), json!(tool_calls));
        object.insert("batches".to_owned(), json!(counts.dispatches));
        object.insert("repeated_reads".to_owned(), json!(counts.repeated_reads));
        object.insert("repeated_batches".to_owned(), json!(counts.repeated_batches));
        object.insert("reworks".to_owned(), json!(reworks));
        object.insert("sheet_fit_before_build".to_owned(), json!(sheet_fit_before_build));
        object.insert("revision_unchanged".to_owned(), json!(revision_unchanged));
        object.insert("no_undo_entry".to_owned(), json!(no_undo_entry));
        object.insert("agent_text".to_owned(), json!(agent_text));
    }
    if final_agent.to_uppercase().contains("BLOCKED") {
        "BLOCKED".to_owned()
    } else if final_agent.to_uppercase().contains("READY") {
        "READY".to_owned()
    } else {
        "PARTIAL".to_owned()
    }
}

fn evaluate(input: &Value, expected: &Value, metrics: &mut Value) -> String {
    let mode = input.get("mode").and_then(Value::as_str).expect("fixture names a mode");
    match mode {
        "blueprint_check" => {
            let blueprint: mcp::Blueprint =
                serde_json::from_value(input.get("blueprint").cloned().unwrap_or(Value::Null))
                    .expect("fixture blueprint parses");
            let answer = mcp::blueprint::check_answer_with_sheet(&blueprint, sheet_of(input));
            let ok = answer["ok"].as_bool().unwrap_or(false);
            let issues = answer["issues"].as_array().cloned().unwrap_or_default();
            let codes: Vec<String> = issues
                .iter()
                .filter_map(|issue| issue.get("code").and_then(Value::as_str).map(str::to_owned))
                .collect();
            let false_ready = ok && !issues.is_empty();
            metrics["ok"] = json!(ok);
            metrics["issue_codes"] = json!(codes);
            metrics["false_ready"] = json!(false_ready);
            if ok { "PASS".to_owned() } else { "FAIL".to_owned() }
        }
        "observation_check" => {
            let observation: mcp::Observation =
                serde_json::from_value(input.get("observation").cloned().unwrap_or(Value::Null))
                    .expect("fixture observation parses");
            let issues = mcp::validate_observation(&observation);
            let codes: Vec<String> = issues.iter().map(|issue| issue.code.clone()).collect();
            let ok = issues.is_empty();
            metrics["ok"] = json!(ok);
            metrics["issue_codes"] = json!(codes);
            metrics["false_ready"] = json!(false);
            if ok { "PASS".to_owned() } else { "FAIL".to_owned() }
        }
        "scene_recipe" => {
            let session = session_from_input(input);
            let expected_parts: Vec<BenchPart> = expected
                .get("parts")
                .and_then(Value::as_array)
                .map(|parts| parts.iter().map(part_from_json).collect())
                .unwrap_or_default();
            let actual = scene_parts(&session);
            let mut part_values = part_metrics(&actual, &expected_parts);
            let inspect = inspect_metrics(&session);
            if let (Some(target), Some(source)) = (metrics.as_object_mut(), part_values.as_object_mut()) {
                target.append(source);
            }
            if let (Some(target), Some(source)) = (metrics.as_object_mut(), inspect.as_object().cloned()) {
                target.extend(source);
            }
            let errors = metrics["inspect_errors"].as_u64().unwrap_or(0);
            let recall = metrics["part_recall"].as_f64().unwrap_or(0.0);
            let precision = metrics["part_precision"].as_f64().unwrap_or(0.0);
            if errors == 0 && recall >= 1.0 - 1e-6 && precision >= 1.0 - 1e-6 && actual.len() == expected_parts.len() {
                "PASS".to_owned()
            } else {
                "FAIL".to_owned()
            }
        }
        "blueprint_verify" => {
            let session = session_from_input(input);
            let blueprint: mcp::Blueprint =
                serde_json::from_value(input.get("blueprint").cloned().unwrap_or(Value::Null))
                    .expect("fixture blueprint parses");
            let request = mcp::BlueprintVerifyRequest { blueprint, product: None };
            let report = mcp::blueprint::verify_blueprint(&session, &request);
            let actual = scene_parts(&session);
            let claimed: Vec<BenchPart> = input
                .get("blueprint")
                .and_then(|blueprint| blueprint.get("parts"))
                .and_then(Value::as_array)
                .map(|parts| parts.iter().map(part_from_json).collect())
                .unwrap_or_default();
            let mut part_values = part_metrics(&claimed, &actual);
            let rows: serde_json::Map<String, Value> =
                report.rows.iter().map(|row| (row.name.clone(), json!(row.status))).collect();
            let issue_codes: Vec<String> = report.issues.iter().map(|issue| issue.code.clone()).collect();
            let false_ready = report.verdict == "PASS"
                && (report.rows.iter().any(|row| row.status == "FAIL") || !report.issues.is_empty());
            if let (Some(target), Some(source)) = (metrics.as_object_mut(), part_values.as_object_mut()) {
                target.append(source);
            }
            metrics["rows"] = Value::Object(rows);
            metrics["issue_codes"] = json!(issue_codes);
            metrics["false_ready"] = json!(false_ready);
            report.verdict.clone()
        }
        "scripted_turn" => {
            let verdict = scripted_turn(input, metrics);
            metrics["false_ready"] = json!(verdict == "READY" && metrics["sheet_fit_before_build"] == json!(false));
            verdict
        }
        other => panic!("unknown fixture mode `{other}`"),
    }
}

fn string_array(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default()
}

fn assert_criteria(id: &str, criteria: &Value, metrics: &Value) {
    let object = criteria.as_object().unwrap_or_else(|| panic!("{id}: criteria is an object"));
    for (key, value) in object {
        match key.as_str() {
            "ok" => assert_eq!(metrics["ok"], *value, "{id}: ok"),
            "required_issue_codes" => {
                let codes = string_array(&metrics["issue_codes"]);
                for required in string_array(value) {
                    assert!(codes.contains(&required), "{id}: missing issue code `{required}` in {codes:?}");
                }
            }
            "forbidden_issue_codes" => {
                let codes = string_array(&metrics["issue_codes"]);
                for forbidden in string_array(value) {
                    assert!(!codes.contains(&forbidden), "{id}: forbidden issue code `{forbidden}` in {codes:?}");
                }
            }
            "required_row_status" => {
                let rows = metrics["rows"].as_object().unwrap_or_else(|| panic!("{id}: metrics carry rows"));
                for (name, status) in value.as_object().unwrap_or_else(|| panic!("{id}: row status map")) {
                    assert_eq!(rows.get(name), Some(status), "{id}: row `{name}` status in {rows:?}");
                }
            }
            "required_inspect_codes" => {
                let codes = string_array(&metrics["inspect_codes"]);
                for required in string_array(value) {
                    assert!(codes.contains(&required), "{id}: missing inspect code `{required}` in {codes:?}");
                }
            }
            "forbidden_inspect_codes" => {
                let codes = string_array(&metrics["inspect_codes"]);
                for forbidden in string_array(value) {
                    assert!(!codes.contains(&forbidden), "{id}: forbidden inspect code `{forbidden}` in {codes:?}");
                }
            }
            "part_recall" | "part_precision" | "class_accuracy" => {
                let expected = value.as_f64().unwrap_or_else(|| panic!("{id}: {key} is a number"));
                let actual = metrics[key].as_f64().unwrap_or_else(|| panic!("{id}: metrics lack {key}"));
                assert!((actual - expected).abs() <= 1e-3, "{id}: {key} expected {expected}, got {actual}");
            }
            "max_coordinate_error_mm" => {
                let limit = value.as_f64().unwrap_or(0.5);
                let actual = metrics["max_coordinate_error_mm"].as_f64().unwrap_or(0.0);
                assert!(actual <= limit, "{id}: coordinate error {actual:.3} mm over {limit} mm");
            }
            "min_coordinate_error_mm" => {
                let floor = value.as_f64().unwrap_or(0.0);
                let actual = metrics["max_coordinate_error_mm"].as_f64().unwrap_or(0.0);
                assert!(actual >= floor, "{id}: coordinate error {actual:.3} mm under {floor} mm");
            }
            "max_size_error_mm" => {
                let limit = value.as_f64().unwrap_or(0.5);
                let actual = metrics["max_size_error_mm"].as_f64().unwrap_or(0.0);
                assert!(actual <= limit, "{id}: size error {actual:.3} mm over {limit} mm");
            }
            "max_missing_parts" => {
                let limit = value.as_u64().unwrap_or(0);
                let actual = metrics["missing_parts"].as_u64().unwrap_or(0);
                assert!(actual <= limit, "{id}: missing parts {actual} over {limit}");
            }
            "max_extra_parts" => {
                let limit = value.as_u64().unwrap_or(0);
                let actual = metrics["extra_parts"].as_u64().unwrap_or(0);
                assert!(actual <= limit, "{id}: extra parts {actual} over {limit}");
            }
            "max_inspect_errors" => {
                let limit = value.as_u64().unwrap_or(0);
                let actual = metrics["inspect_errors"].as_u64().unwrap_or(0);
                assert!(actual <= limit, "{id}: inspect errors {actual} over {limit}");
            }
            "max_tool_calls" => {
                let limit = value.as_u64().unwrap_or(8);
                let actual = metrics["tool_calls"].as_u64().unwrap_or(0);
                assert!(actual <= limit, "{id}: tool calls {actual} over {limit}");
            }
            "max_batches" => {
                let limit = value.as_u64().unwrap_or(2);
                let actual = metrics["batches"].as_u64().unwrap_or(0);
                assert!(actual <= limit, "{id}: batches {actual} over {limit}");
            }
            "max_repeated_reads" => {
                let limit = value.as_u64().unwrap_or(0);
                let actual = metrics["repeated_reads"].as_u64().unwrap_or(0);
                assert!(actual <= limit, "{id}: repeated reads {actual} over {limit}");
            }
            "max_reworks" => {
                let limit = value.as_u64().unwrap_or(0);
                let actual = metrics["reworks"].as_u64().unwrap_or(0);
                assert!(actual <= limit, "{id}: reworks {actual} over {limit}");
            }
            "sheet_fit_before_build" => {
                assert_eq!(metrics["sheet_fit_before_build"], *value, "{id}: sheet_fit_before_build");
            }
            "revision_unchanged" => {
                assert_eq!(metrics["revision_unchanged"], *value, "{id}: revision_unchanged");
            }
            "no_undo_entry" => {
                assert_eq!(metrics["no_undo_entry"], *value, "{id}: no_undo_entry");
            }
            "required_agent_words" => {
                let text = metrics["agent_text"].as_str().unwrap_or("");
                for word in string_array(value) {
                    assert!(text.contains(&word), "{id}: agent answer lacks `{word}`: {text}");
                }
            }
            "forbidden_agent_words" => {
                let text = metrics["agent_text"].as_str().unwrap_or("");
                for word in string_array(value) {
                    assert!(!text.contains(&word), "{id}: agent answer claims `{word}`: {text}");
                }
            }
            "budget_ms" => {
                let limit_ms = value.as_u64().unwrap_or(2000);
                let elapsed_ms = metrics["elapsed_ms"].as_u64().unwrap_or(u64::MAX);
                assert!(elapsed_ms <= limit_ms, "{id}: took {elapsed_ms} ms, over the {limit_ms} ms budget");
            }
            other => panic!("{id}: unknown expected criterion `{other}`"),
        }
    }
}

/// The contract every benchmark case obeys before its content is run.
#[test]
fn every_benchmark_case_has_input_expected_and_a_named_verdict() {
    let root = benchmark_root();
    let cases = root.join("cases");
    let mut names: Vec<String> = std::fs::read_dir(&cases)
        .expect("the benchmark cases folder exists")
        .map(|entry| entry.expect("a case entry").file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert!(!names.is_empty(), "the benchmark holds fixtures");
    let mut references = 0usize;
    let mut defects = 0usize;
    let mut modes = HashSet::new();
    for name in &names {
        let input = read_json(&cases.join(name).join("input.json"));
        let expected = read_json(&cases.join(name).join("expected.json"));
        assert_eq!(input["schema"], json!(INPUT_SCHEMA), "{name}: input schema");
        assert_eq!(expected["schema"], json!(EXPECTED_SCHEMA), "{name}: expected schema");
        assert_eq!(input["id"], json!(name), "{name}: input id matches its folder");
        assert_eq!(expected["id"], json!(name), "{name}: expected id matches its folder");
        assert!(input["mode"].is_string(), "{name}: input names a mode");
        assert!(expected["verdict"].is_string(), "{name}: expected names a verdict");
        assert!(expected["criteria"].is_object(), "{name}: expected names criteria");
        modes.insert(input["mode"].as_str().unwrap_or_default().to_owned());
        match expected["verdict"].as_str() {
            Some("PASS") => references += 1,
            Some("FAIL" | "BLOCKED") => defects += 1,
            other => panic!("{name}: unexpected expected verdict {other:?}"),
        }
    }
    assert!(references >= 3, "the benchmark carries known-good reference fixtures: {references}");
    assert!(defects >= 8, "the benchmark seeds named defects: {defects}");
    for mode in ["blueprint_check", "observation_check", "scene_recipe", "blueprint_verify", "scripted_turn"] {
        assert!(modes.contains(mode), "the benchmark covers mode `{mode}`: {modes:?}");
    }
    assert!(
        root.join("README.md").exists()
            && Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/research/furniture-benchmark-J56.md").exists(),
        "the benchmark README and canary protocol are checked in"
    );
}

/// Runs every deterministic fixture headlessly and asserts its expected verdict and metrics.
#[test]
fn the_furniture_benchmark_passes_references_and_catches_every_seeded_defect() {
    let cases = benchmark_root().join("cases");
    let mut names: Vec<String> = std::fs::read_dir(&cases)
        .expect("the benchmark cases folder exists")
        .map(|entry| entry.expect("a case entry").file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut ran = 0usize;
    for name in names {
        let input = read_json(&cases.join(&name).join("input.json"));
        let expected = read_json(&cases.join(&name).join("expected.json"));
        let started = Instant::now();
        let mut metrics = json!({});
        let verdict = evaluate(&input, &expected, &mut metrics);
        let elapsed = started.elapsed();
        metrics["elapsed_ms"] = json!(elapsed.as_millis() as u64);
        assert_eq!(verdict, expected["verdict"].as_str().unwrap_or_default(), "{name}: verdict; metrics {metrics}");
        assert_ne!(metrics["false_ready"], json!(true), "{name}: false READY with a FAIL/UNKNOWN result");
        assert_criteria(&name, &expected["criteria"], &metrics);
        assert!(
            elapsed <= Duration::from_millis(expected["criteria"]["budget_ms"].as_u64().unwrap_or(4000)),
            "{name}: took {elapsed:?}"
        );
        ran += 1;
    }
    assert!(ran >= 20, "the runner executed every deterministic fixture: {ran}");
}
