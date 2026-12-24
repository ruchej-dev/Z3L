//! The door a chat turn is: one message's edit scope, and the reads a model may make.
//!
//! A turn in the window is not a second way into the document. Its batch is
//! [`Session::agent_batch_in`] inside the one edit scope of the message (ADR 0187), and its reads
//! are [`listing`], [`asking`] and [`findings`] — the same functions the tool server answers a
//! foreign client with, so a model in the panel and a model over MCP read one answer and cannot be
//! told two different things about one build (ADR 0185, ADR 0191).
//!
//! The reads a model may make are the tool server's own three: `command_list` (the ids and the
//! schema of one), `query` (the tree, the node rows, a box, the parts, the diagnostics, a niche, the
//! materials) and `inspect` (the
//! rules' findings). A name that is none of them is answered with the sentence that says so,
//! because a model learns from a refusal and a turn that ends on an unknown tool teaches nothing.
//!
//! Changes when: the read tools change, or the shell stops owning the session a turn edits.

use engine::{BatchOptions, BatchReport, BatchStep, EditScope, Session};
use materials::{MaterialRequest, Workshop};

use crate::attachment::ChatImage;
use crate::blueprint::{
    check_answer_for_session, parse_check_arguments, parse_verify_arguments, schema_refusal, verify_answer,
};
use crate::chat::{BATCH_TOOL, CHECKLIST_TOOL, ToolCall, Tools};
use crate::server::{asking, calculate_answer, findings, listing, material_request};
use crate::tools::{
    Answer, CalculateRequest, CommandListRequest, CropRequest, FindingsRequest, InspectRequest, KnowledgeRequest,
    NO_CHAT_IMAGES, NO_WINDOW_ACTION, NO_WINDOW_INSPECT, NO_WINDOW_OPEN, OpenRequest, PreviewRequest, ScratchpadCall,
    Surface, TOOL_ACTION, TOOL_BLUEPRINT_CHECK, TOOL_BLUEPRINT_VERIFY, TOOL_CALCULATE, TOOL_CROP, TOOL_FINDINGS,
    TOOL_INSPECT, TOOL_KNOWLEDGE, TOOL_LIST, TOOL_MATERIALS, TOOL_OPEN, TOOL_PREVIEW, TOOL_QUERY, TOOL_SCRATCHPAD,
    UiRequest,
};

/// The door one chat message is: the session it edits, the scope every batch of it lands in, and
/// the reads the model may ask for between the batches.
#[derive(Debug)]
pub struct MessageDoor<'a> {
    session: &'a mut Session,
    scope: EditScope,
    /// The workshop material library when the shell hands one in; `None` is a headless door.
    workshop: Option<&'a Workshop>,
    /// Where a view operation queues the surfaces the host window should open; `None` is headless.
    surfaces: Option<&'a mut Vec<Surface>>,
    /// Where a view action queues the window operations the host should perform (J37); `None` is
    /// headless.
    actions: Option<&'a mut Vec<UiRequest>>,
    /// The running window's last reported state and bounded target snapshot, when the host has one
    /// (J44). A headless door (`z3l assistant` tests, the headless server) has none and refuses
    /// `ui_inspect` in one sentence instead of guessing a window.
    window: Option<&'a crate::inspect::Window>,
    /// The shell's picture port for `render_preview`; `None` answers the no-device sentence (J54).
    previewer: Option<&'a dyn crate::Previewer>,
    /// The chat's image history for `image_crop`; `None` is a door with no conversation (J58).
    images: Option<&'a [ChatImage]>,
}

impl<'a> MessageDoor<'a> {
    /// The door over `session`, whose every batch lands inside `scope`.
    pub const fn new(session: &'a mut Session, scope: EditScope) -> Self {
        Self {
            session,
            scope,
            workshop: None,
            surfaces: None,
            actions: None,
            window: None,
            previewer: None,
            images: None,
        }
    }

    /// The same door over the workshop material library the window and the CLI read (J36).
    pub const fn with_workshop(mut self, workshop: &'a Workshop) -> Self {
        self.workshop = Some(workshop);
        self
    }

    /// The same door with a place to queue the surfaces a `ui_open` call asks the window to open.
    pub fn with_surfaces(mut self, surfaces: &'a mut Vec<Surface>) -> Self {
        self.surfaces = Some(surfaces);
        self
    }

    /// The same door with a place to queue the view actions a `ui_action` call asks the window to
    /// perform (J37).
    pub fn with_actions(mut self, actions: &'a mut Vec<UiRequest>) -> Self {
        self.actions = Some(actions);
        self
    }

    /// The same door with the window's last reported state and UI target snapshot (J44), so
    /// `ui_inspect` answers the model from the same bounded snapshot an attached client reads.
    pub fn with_window(mut self, window: &'a crate::inspect::Window) -> Self {
        self.window = Some(window);
        self
    }

    /// The same door with the shell's picture port, so `render_preview` draws the scene (J54).
    pub fn with_previewer(mut self, previewer: &'a dyn crate::Previewer) -> Self {
        self.previewer = Some(previewer);
        self
    }

    /// The same door with the conversation's image history, so `image_crop` reads its attachments
    /// (J58).
    pub fn with_images(mut self, images: &'a [ChatImage]) -> Self {
        self.images = Some(images);
        self
    }
}

impl Tools for MessageDoor<'_> {
    fn dispatch(&mut self, steps: &[BatchStep]) -> BatchReport {
        self.session.agent_batch_in(self.scope, steps, BatchOptions::ALL_OR_NOTHING)
    }

    fn read(&mut self, call: &ToolCall) -> Answer {
        crate::chat::bound_answer(self.read_unbounded(call))
    }
}

impl<'a> MessageDoor<'a> {
    fn read_unbounded(&mut self, call: &ToolCall) -> Answer {
        if call.name == TOOL_FINDINGS {
            self.session.resolve_instances();
        }
        match call.name.as_str() {
            TOOL_MATERIALS => {
                let request = match serde_json::from_value::<MaterialRequest>(call.arguments.clone()) {
                    Ok(request) => request,
                    Err(error) => {
                        return Answer::refused(format!("`{}` cannot read its arguments: {error}", call.name));
                    }
                };
                match self.workshop {
                    Some(workshop) => material_request(&request, workshop, self.previewer),
                    None => Answer::refused(
                        "this door has no workshop material library: use `z3l materials`, the material window \
                         or the MCP `materials` tool, and read channels with `query` (`render_materials`)",
                    ),
                }
            }
            TOOL_INSPECT => {
                let request = match serde_json::from_value::<InspectRequest>(call.arguments.clone()) {
                    Ok(request) => request,
                    Err(error) => {
                        return Answer::refused(format!("`{}` cannot read its arguments: {error}", call.name));
                    }
                };
                let Some(window) = self.window else {
                    return Answer::refused(NO_WINDOW_INSPECT);
                };
                match crate::inspect::select_targets(window.clone(), &request) {
                    Ok(window) => match serde_json::to_value(window) {
                        Ok(value) => Answer::ok(value),
                        Err(error) => Answer::refused(format!("the window cannot be reported: {error}")),
                    },
                    Err(sentence) => Answer::refused(sentence),
                }
            }
            TOOL_OPEN => {
                let request = match serde_json::from_value::<OpenRequest>(call.arguments.clone()) {
                    Ok(request) => request,
                    Err(error) => {
                        return Answer::refused(format!("`{}` cannot read its arguments: {error}", call.name));
                    }
                };
                match self.surfaces.as_mut() {
                    Some(surfaces) => {
                        surfaces.push(request.surface);
                        Answer::ok(serde_json::json!({
                            "surface": request.surface.word(),
                            "open": true,
                            "view_state": true,
                            "revision_moved": false,
                        }))
                    }
                    None => Answer::refused(NO_WINDOW_OPEN),
                }
            }
            TOOL_ACTION => {
                let request = match serde_json::from_value::<UiRequest>(call.arguments.clone()) {
                    Ok(request) => request,
                    Err(error) => {
                        return Answer::refused(format!("`{}` cannot read its arguments: {error}", call.name));
                    }
                };
                match self.actions.as_mut() {
                    Some(actions) => {
                        let action = match &request {
                            UiRequest::Open { surface } => format!("open {}", surface.word()),
                            UiRequest::Close { surface } => format!("close {}", surface.word()),
                            UiRequest::SwitchTab { index } => format!("switch to tab {index}"),
                            UiRequest::Panel { panel, state } => format!("{} panel {}", state.word(), panel.word()),
                            UiRequest::Select { nodes } => format!("select {} node(s)", nodes.len()),
                            UiRequest::FindInTree { .. } => "find in tree".to_owned(),
                            UiRequest::Focus { field } => format!("focus {}", field.word()),
                            UiRequest::Type { field, .. } => format!("type into {}", field.word()),
                            UiRequest::Click { control } => format!("click {}", control.word()),
                            UiRequest::ShowMaterial { id, name, materials_tab } => match (id, name) {
                                (Some(id), _) => format!("show material {id}"),
                                (None, Some(name)) => format!("show material {name}"),
                                (None, None) => match materials_tab {
                                    Some(tab) => format!("show materials {}", tab.word()),
                                    None => "show materials".to_owned(),
                                },
                            },
                            UiRequest::OpenTarget { id } => format!("open target {id}"),
                            UiRequest::Press { id } => format!("press {id}"),
                            UiRequest::FocusTarget { id } => format!("focus target {id}"),
                            UiRequest::TypeTarget { id, .. } => format!("type into target {id}"),
                            UiRequest::SelectTarget { id } => format!("select target {id}"),
                            UiRequest::Reveal { id } => format!("reveal {id}"),
                            UiRequest::Highlight { id } => format!("highlight {id}"),
                        };
                        actions.push(request);
                        Answer::ok(serde_json::json!({
                            "action": action,
                            "view_state": true,
                            "revision_moved": false,
                            "queued": true,
                        }))
                    }
                    None => Answer::refused(NO_WINDOW_ACTION),
                }
            }
            TOOL_PREVIEW => {
                let request = match serde_json::from_value::<PreviewRequest>(call.arguments.clone()) {
                    Ok(request) => request,
                    Err(error) => {
                        return Answer::refused(format!("`{}` cannot read its arguments: {error}", call.name));
                    }
                };
                crate::server::preview(self.session, &request, self.previewer)
            }
            TOOL_CROP => {
                let request = match serde_json::from_value::<CropRequest>(call.arguments.clone()) {
                    Ok(request) => request,
                    Err(error) => {
                        return Answer::refused(format!("`{}` cannot read its arguments: {error}", call.name));
                    }
                };
                match self.images {
                    Some(images) => image_crop(images, &request),
                    None => Answer::refused(NO_CHAT_IMAGES),
                }
            }
            TOOL_SCRATCHPAD => match serde_json::from_value::<ScratchpadCall>(call.arguments.clone()) {
                Ok(scratchpad) => Answer::ok(serde_json::json!({
                    "ok": true,
                    "state": scratchpad.state,
                    "next": scratchpad.next,
                })),
                Err(error) => Answer::refused(format!("`{}` cannot read its arguments: {error}", call.name)),
            },
            _ => answer(self.session, call),
        }
    }
}

/// The `image_crop` answer: one bounded PNG of the requested region, or the sentence that says why
/// none (J58).
///
/// The attachment number is 1-based in the chat's image order, so the same call finds the same
/// image after a saved session is restored from its `image_url` parts.
pub fn image_crop(images: &[ChatImage], request: &CropRequest) -> Answer {
    let Some(index) = request.attachment.checked_sub(1).map(|index| index as usize) else {
        return Answer::refused(format!("an attachment is numbered from 1; this chat holds {} image(s)", images.len()));
    };
    let Some(chat) = images.get(index) else {
        return Answer::refused(format!(
            "there is no image attachment {} in this chat: it holds {} image(s)",
            request.attachment,
            images.len()
        ));
    };
    let image = match chat.attachment() {
        Ok(image) => image,
        Err(sentence) => return Answer::refused(sentence.to_owned()),
    };
    match image.crop(request.rect, request.normalized, request.zoom) {
        Ok(result) => {
            let bytes = result.png.len();
            Answer::ok(serde_json::json!({
                "attachment": request.attachment,
                "name": chat.name(),
                "source_width": result.source_width,
                "source_height": result.source_height,
                "rect": result.rect,
                "width": result.width,
                "height": result.height,
                "zoom": result.zoom,
                "bytes": bytes,
                "mime_type": "image/png",
            }))
            .with_image(result.png)
        }
        Err(error) => Answer::refused(error.to_string()),
    }
}

/// One read tool answered, as the tool server answers it.
///
/// The arguments are parsed from the call as it arrived, so a call the model mistyped is refused in
/// the model's own words and the turn goes on: the parser is the tool's, and the tool's own sentence
/// is what it can act on.
pub fn answer(session: &Session, call: &ToolCall) -> Answer {
    crate::chat::bound_answer(answer_unbounded(session, call))
}

fn answer_unbounded(session: &Session, call: &ToolCall) -> Answer {
    match call.name.as_str() {
        TOOL_LIST => match serde_json::from_value::<CommandListRequest>(call.arguments.clone()) {
            Ok(request) => match request.command.as_deref() {
                Some(command) => listing(session, Some(command)),
                None => crate::server::chat_listing(session),
            },
            Err(error) => Answer::refused(format!("`{}` cannot read its arguments: {error}", call.name)),
        },
        TOOL_SCRATCHPAD => match serde_json::from_value::<ScratchpadCall>(call.arguments.clone()) {
            Ok(scratchpad) => Answer::ok(serde_json::json!({
                "ok": true,
                "state": scratchpad.state,
                "next": scratchpad.next,
            })),
            Err(error) => Answer::refused(format!("`{}` cannot read its arguments: {error}", call.name)),
        },
        TOOL_PREVIEW => match serde_json::from_value::<PreviewRequest>(call.arguments.clone()) {
            Ok(request) => crate::server::preview(session, &request, None),
            Err(error) => Answer::refused(format!("`{}` cannot read its arguments: {error}", call.name)),
        },
        TOOL_CROP => match serde_json::from_value::<CropRequest>(call.arguments.clone()) {
            Ok(_) => Answer::refused(NO_CHAT_IMAGES),
            Err(error) => Answer::refused(format!("`{}` cannot read its arguments: {error}", call.name)),
        },
        TOOL_QUERY => match serde_json::from_value(call.arguments.clone()) {
            Ok(query) => asking(session, query),
            Err(error) => Answer::refused(format!("`{}` cannot read its arguments: {error}", call.name)),
        },
        TOOL_FINDINGS => match serde_json::from_value::<FindingsRequest>(call.arguments.clone()) {
            Ok(_) => Answer::ok(findings(session)),
            Err(error) => Answer::refused(format!("`{}` cannot read its arguments: {error}", call.name)),
        },
        TOOL_CALCULATE => match serde_json::from_value::<CalculateRequest>(call.arguments.clone()) {
            Ok(request) => calculate_answer(&request),
            Err(error) => Answer::refused(format!("`{}` cannot read its arguments: {error}", call.name)),
        },
        TOOL_BLUEPRINT_CHECK => match parse_check_arguments(&call.arguments) {
            Ok(request) => Answer::ok(check_answer_for_session(session, &request.blueprint)),
            Err(issue) => Answer::fail(schema_refusal(&issue)),
        },
        TOOL_BLUEPRINT_VERIFY => match parse_verify_arguments(&call.arguments) {
            Ok(request) => Answer::ok(verify_answer(session, &request)),
            Err(issue) => Answer::fail(schema_refusal(&issue)),
        },
        TOOL_KNOWLEDGE => match serde_json::from_value::<KnowledgeRequest>(call.arguments.clone()) {
            Ok(request) => crate::knowledge::answer(&request),
            Err(error) => Answer::refused(format!("`{}` cannot read its arguments: {error}", call.name)),
        },
        BATCH_TOOL | CHECKLIST_TOOL => {
            Answer::refused(format!("`{}` is the turn's own call and is not read", call.name))
        }
        other => Answer::refused(format!(
            "`{other}` is not a read the assistant makes: it knows `{TOOL_LIST}`, `{TOOL_QUERY}`, \
             `{TOOL_FINDINGS}`, `{TOOL_CALCULATE}`, `{TOOL_PREVIEW}`, `{TOOL_SCRATCHPAD}`, \
             `{TOOL_BLUEPRINT_CHECK}`, `{TOOL_BLUEPRINT_VERIFY}`, `{TOOL_KNOWLEDGE}` and `{TOOL_CROP}`"
        )),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use serde_json::json;
    use testkit::{sample_catalog, sample_product_project};

    use super::*;

    fn session() -> Session {
        let (project, _product) = sample_product_project();
        Session::with_directory(project, sample_catalog())
    }

    #[test]
    fn a_read_is_answered_by_the_same_functions_the_tool_server_uses() {
        // The panel's model and a foreign client read one answer: `command_list` and `query` are
        // the server's own, and there is no second projection of the registry (ADR 0185).
        let session = session();
        let listed = answer(&session, &ToolCall::new("c1", TOOL_LIST, json!({ "command": "panel.create" })));
        assert!(!listed.failed(), "one command's row parses: {:?}", listed.body());
        assert_eq!(listed.body(), listing(&session, Some("panel.create")).body(), "the same answer, byte for byte");

        let asked = answer(&session, &ToolCall::new("c2", TOOL_QUERY, json!({ "kind": "tree" })));
        assert!(!asked.failed(), "the tree is a question the engine answers: {:?}", asked.body());
        assert_eq!(asked.body(), asking(&session, engine::Query::Tree { node: None }).body());

        let found = answer(&session, &ToolCall::new("c3", TOOL_FINDINGS, json!({})));
        assert_eq!(found.body(), &findings(&session));
    }

    #[test]
    fn command_list_reports_the_chat_mode_and_its_note() {
        // J50: the model checks the mode through `command_list`; plan answers carry `mode_note`,
        // build answers carry the mode alone.
        let mut session = session();
        let build = listing(&session, None);
        assert!(!build.failed(), "command_list lists the build session: {:?}", build.body());
        assert_eq!(build.body()["mode"], json!("build"));
        assert!(build.body().get("mode_note").is_none(), "build carries no plan note: {:?}", build.body());

        session.set_agent_mode(engine::AgentMode::Plan);
        let plan = listing(&session, None);
        assert!(!plan.failed(), "command_list lists the plan session: {:?}", plan.body());
        assert_eq!(plan.body()["mode"], json!("plan"));
        assert_eq!(plan.body()["mode_note"], json!(crate::report::PLAN_NOTE));
    }

    #[test]
    fn a_view_open_queues_the_surface_with_a_window_and_refuses_without_one() {
        let (project, _) = testkit::sample_product_project();
        let mut session = Session::with_directory(project, sample_catalog());
        let scope = session.edit_scope();
        let mut door = MessageDoor::new(&mut session, scope);
        let refused = door.read(&ToolCall::new("c1", TOOL_OPEN, json!({ "surface": "materials" })));
        assert!(refused.failed(), "a headless door has no window to open");
        let sentence = refused.body()["error"].as_str().unwrap_or_default();
        assert!(sentence.contains("without a window"), "the refusal says why: {sentence}");
        assert!(sentence.contains("ui_open"), "and names the call: {sentence}");

        let scope = session.edit_scope();
        let mut requested = Vec::new();
        let (opened, mistyped) = {
            let mut door = MessageDoor::new(&mut session, scope).with_surfaces(&mut requested);
            let opened = door.read(&ToolCall::new("c2", TOOL_OPEN, json!({ "surface": "materials" })));
            let mistyped = door.read(&ToolCall::new("c3", TOOL_OPEN, json!({ "surface": "not_a_window" })));
            (opened, mistyped)
        };
        assert!(!opened.failed(), "an attached door queues the surface: {:?}", opened.body());
        assert_eq!(opened.body()["surface"], "materials");
        assert_eq!(opened.body()["view_state"], true);
        assert_eq!(requested, vec![Surface::Materials], "the host opens what was queued");
        assert!(mistyped.failed(), "an unknown surface is refused, not guessed");
    }

    #[test]
    fn a_view_action_queues_with_a_window_and_refuses_without_one() {
        let (project, _) = testkit::sample_product_project();
        let mut session = Session::with_directory(project, sample_catalog());
        let scope = session.edit_scope();
        let mut door = MessageDoor::new(&mut session, scope);
        let refused = door.read(&ToolCall::new("c1", TOOL_ACTION, json!({"action": "switch_tab", "index": 0})));
        assert!(refused.failed(), "a headless door has no window to act on");
        let sentence = refused.body()["error"].as_str().unwrap_or_default();
        assert!(sentence.contains("without a window"), "the refusal says why: {sentence}");
        assert!(sentence.contains("ui_action"), "and names the call: {sentence}");

        let scope = session.edit_scope();
        let mut requested = Vec::new();
        let (accepted, mistyped) = {
            let mut door = MessageDoor::new(&mut session, scope).with_actions(&mut requested);
            let accepted =
                door.read(&ToolCall::new("c2", TOOL_ACTION, json!({"action": "focus", "field": "assistant_input"})));
            let mistyped = door.read(&ToolCall::new("c3", TOOL_ACTION, json!({"action": "focus", "field": "nowhere"})));
            (accepted, mistyped)
        };
        assert!(!accepted.failed(), "an attached door queues the action: {:?}", accepted.body());
        assert_eq!(accepted.body()["view_state"], true);
        assert_eq!(requested, vec![UiRequest::Focus { field: crate::tools::UiField::AssistantInput }]);
        assert!(mistyped.failed(), "an unknown field is refused, not guessed");
    }

    #[test]
    fn a_chat_door_reports_the_window_registry_and_validates_the_inspect_query() {
        // J44: the in-panel agent reads the same bounded target snapshot an attached client gets,
        // can filter/page it by kind and text, and gets a readable refusal when a bound is invalid
        // or no window state is attached; inspection queues no view action.
        let (project, _) = testkit::sample_product_project();
        let mut session = Session::with_directory(project, sample_catalog());
        let scope = session.edit_scope();
        let target = |id: &str, kind: &str| crate::inspect::UiTarget {
            id: id.to_owned(),
            label: "Label".to_owned(),
            kind: kind.to_owned(),
            value: Some("value".to_owned()),
            enabled: true,
            visible: true,
            tooltip: None,
            rect: None,
            command: None,
        };
        let window = crate::inspect::Window {
            targets: vec![
                target("ui.header", "surface"),
                target("ui.header.assistant", "control"),
                target("ui.tree.node.4", "row"),
            ],
            ..Default::default()
        };
        let mut requested = Vec::new();
        let mut door = MessageDoor::new(&mut session, scope).with_window(&window).with_actions(&mut requested);
        let all = door.read(&ToolCall::new("c1", TOOL_INSPECT, json!({})));
        assert!(!all.failed(), "the snapshot answers: {:?}", all.body());
        assert_eq!(all.body()["target_total"], json!(3));
        assert_eq!(all.body()["targets"].as_array().map(Vec::len), Some(3));
        let filtered = door.read(&ToolCall::new(
            "c2",
            TOOL_INSPECT,
            json!({"filter": "assistant", "kind": "control", "limit": 1}),
        ));
        assert!(!filtered.failed(), "filter and kind narrow the page: {:?}", filtered.body());
        assert_eq!(filtered.body()["target_total"], json!(1));
        assert_eq!(filtered.body()["targets"][0]["id"], json!("ui.header.assistant"));
        let paged = door.read(&ToolCall::new("c3", TOOL_INSPECT, json!({"cursor": 1, "limit": 1})));
        assert_eq!(paged.body()["target_offset"], json!(1));
        assert_eq!(paged.body()["target_truncated"], json!(true));
        for (id, arguments) in [
            ("c4", json!({"kind": "bogus"})),
            ("c5", json!({"limit": 0})),
            ("c6", json!({"limit": 201})),
            ("c7", json!({"filter": "x".repeat(crate::tools::MAX_FILTER_CHARS + 1)})),
            ("c8", json!({"cursor": 99})),
        ] {
            let refused = door.read(&ToolCall::new(id, TOOL_INSPECT, arguments));
            assert!(refused.failed(), "{id} is refused with a readable sentence: {:?}", refused.body());
        }
        assert!(requested.is_empty(), "inspection queues no view action");
        let scope = session.edit_scope();
        let mut headless = MessageDoor::new(&mut session, scope);
        let refused = headless.read(&ToolCall::new("c9", TOOL_INSPECT, json!({})));
        assert!(refused.failed(), "a door with no window refuses inspection");
        assert!(
            refused.body()["error"]
                .as_str()
                .is_some_and(|text| text.contains("without a window") || text.contains("no window attached")),
            "the refusal says why: {:?}",
            refused.body()
        );
    }

    #[test]
    fn a_chat_door_queues_show_material_by_id_or_name_and_refuses_a_mistyped_selector() {
        let (project, _) = testkit::sample_product_project();
        let mut session = Session::with_directory(project, sample_catalog());
        let scope = session.edit_scope();
        let mut requested = Vec::new();
        let (by_id, by_name, bare, refused) = {
            let mut door = MessageDoor::new(&mut session, scope).with_actions(&mut requested);
            let by_id = door.read(&ToolCall::new(
                "c1",
                TOOL_ACTION,
                json!({"action": "show_material", "id": 17, "materials_tab": "procedural"}),
            ));
            let by_name =
                door.read(&ToolCall::new("c2", TOOL_ACTION, json!({"action": "show_material", "name": "Oak"})));
            let bare = door.read(&ToolCall::new("c3", TOOL_ACTION, json!({"action": "show_material"})));
            let refused =
                door.read(&ToolCall::new("c4", TOOL_ACTION, json!({"action": "show_material", "future": true})));
            (by_id, by_name, bare, refused)
        };
        for (answer, action) in
            [(&by_id, "show material 17"), (&by_name, "show material Oak"), (&bare, "show materials")]
        {
            assert!(!answer.failed(), "the door queues the reveal: {:?}", answer.body());
            assert_eq!(answer.body()["action"], json!(action));
            assert_eq!(answer.body()["view_state"], json!(true));
            assert_eq!(answer.body()["queued"], json!(true));
        }
        assert!(refused.failed(), "an unknown key is refused by the door's parser");
        assert!(
            refused.body()["error"].as_str().is_some_and(|text| text.contains("future")),
            "the refusal names the key: {:?}",
            refused.body()
        );
        assert_eq!(
            requested,
            vec![
                UiRequest::ShowMaterial {
                    id: Some(17),
                    name: None,
                    materials_tab: Some(crate::tools::MaterialsTab::Procedural),
                },
                UiRequest::ShowMaterial { id: None, name: Some("Oak".to_owned()), materials_tab: None },
                UiRequest::ShowMaterial { id: None, name: None, materials_tab: None },
            ],
            "the host receives the exact view operations in order"
        );
    }

    #[test]
    fn the_materials_tool_reaches_the_workshop_layer_from_a_chat_door() {
        let folder = testkit::scratch_dir("reads-materials-tool");
        let store = materials::Store::at(folder);
        let workshop = materials::Workshop::new(Some(store.clone()));
        let (project, _) = testkit::sample_product_project();
        let mut session = Session::with_directory(project, sample_catalog());
        let scope = session.edit_scope();
        let mut door = MessageDoor::new(&mut session, scope).with_workshop(&workshop);
        let created = door.read(&ToolCall::new(
            "c1",
            TOOL_MATERIALS,
            json!({ "action": "create", "id": 7, "name": "Shop oak", "kind": "surface" }),
        ));
        assert!(!created.failed(), "the door creates the Surface: {:?}", created.body());
        let generated = door.read(&ToolCall::new(
            "c2",
            TOOL_MATERIALS,
            json!({
                "action": "texture_generate",
                "target": "procedural/oak.png",
                "settings": { "family": "wood", "width": 32, "height": 32, "seed": 5 },
                "material": 7,
            }),
        ));
        assert!(!generated.failed(), "the door generates and attaches the decor: {:?}", generated.body());
        let library = store.read().expect("the library reads");
        let id = materials::MaterialId::new(7).expect("a positive id");
        let record = library.get(id).expect("the created record");
        assert_eq!(
            record.base().and_then(materials::Base::decor).map(materials::Decor::picture),
            Some("textures/procedural/oak.png")
        );
        assert!(store.root().join("textures/procedural/oak.png").is_file(), "the generated picture landed");
    }

    #[test]
    fn a_tool_the_door_does_not_offer_is_a_sentence_and_not_the_end_of_a_turn() {
        // A model that invents a name is told which names exist, in the history it reads back.
        let refused = answer(&session(), &ToolCall::new("c1", "read_the_file", json!({ "path": "/etc/passwd" })));
        assert!(refused.failed());
        let sentence = refused.body().get("error").and_then(serde_json::Value::as_str).unwrap_or_default();
        assert!(sentence.contains(TOOL_LIST), "the refusal names what it may read: {sentence}");
        assert!(sentence.contains(TOOL_QUERY) && sentence.contains(TOOL_FINDINGS), "{sentence}");
        assert!(sentence.contains(TOOL_CALCULATE), "{sentence}");
        assert!(sentence.contains(TOOL_BLUEPRINT_CHECK) && sentence.contains(TOOL_BLUEPRINT_VERIFY), "{sentence}");

        let mistyped = answer(&session(), &ToolCall::new("c2", TOOL_QUERY, json!({ "kind": "everythin" })));
        assert!(mistyped.failed(), "a misspelt kind is refused instead of guessed");
    }

    #[test]
    fn blueprint_check_and_verify_answer_read_only_in_plan_and_build() {
        use crate::blueprint::{BLUEPRINT_SCHEMA, BlueprintCheckRequest, BlueprintVerifyRequest};
        let mut session = session();
        let blueprint = json!({
            "schema": BLUEPRINT_SCHEMA,
            "units": "mm",
            "products": [{
                "id": "P1", "name": "Cabinet", "class": "70.01",
                "envelope": {"x": 600, "y": 560, "z": 720, "status": "CONFIRMED"}
            }]
        });
        for mode in [engine::AgentMode::Build, engine::AgentMode::Plan] {
            session.set_agent_mode(mode);
            let before = session.project().revision().get();
            let checked =
                answer(&session, &ToolCall::new("c1", TOOL_BLUEPRINT_CHECK, json!({ "blueprint": blueprint })));
            assert!(!checked.failed(), "blueprint_check answers in {mode:?}: {:?}", checked.body());
            assert_eq!(checked.body()["ok"], json!(true));
            assert_eq!(checked.body()["issues"], json!([]));
            let verified =
                answer(&session, &ToolCall::new("c2", TOOL_BLUEPRINT_VERIFY, json!({ "blueprint": blueprint })));
            assert!(!verified.failed(), "blueprint_verify answers in {mode:?}: {:?}", verified.body());
            assert_eq!(verified.body()["revision_moved"], json!(false));
            assert!(verified.body().get("verdict").and_then(serde_json::Value::as_str).is_some());
            assert_eq!(session.project().revision().get(), before, "neither tool moves the revision in {mode:?}");
            assert!(!session.can_undo(), "neither tool creates an undo entry");
        }
        let stray = answer(
            &session,
            &ToolCall::new("c3", TOOL_BLUEPRINT_CHECK, json!({ "blueprint": blueprint, "extra": true })),
        );
        assert!(stray.failed(), "an unknown request field is refused");
        let mut bad = blueprint.clone();
        bad["parts"] = json!([{
            "id": "p1", "role": "shelf", "class": "10.11", "status": "CONFIRMED", "unexpected": 1
        }]);
        let bad_issue = answer(&session, &ToolCall::new("c4", TOOL_BLUEPRINT_CHECK, json!({ "blueprint": bad })));
        assert!(bad_issue.failed(), "an unknown Blueprint field is refused by the schema");
        let bad_text = bad_issue.body()["error"].as_str().unwrap_or_default();
        assert!(bad_text.contains("unexpected") && bad_text.contains("parts[0]"), "{bad_text}");
        let mut parts_meta = blueprint.clone();
        parts_meta["parts_meta"] = json!([]);
        let meta = answer(&session, &ToolCall::new("c4b", TOOL_BLUEPRINT_CHECK, json!({ "blueprint": parts_meta })));
        assert!(meta.failed(), "unknown parts_meta is refused");
        let meta_text = meta.body()["error"].as_str().unwrap_or_default();
        assert!(meta_text.contains("parts_meta") && meta_text.contains("unknown field"), "{meta_text}");
        let mut no_status = blueprint.clone();
        no_status["parts"] = json!([{ "id": "p1", "role": "shelf", "class": "10.11" }]);
        let status = answer(&session, &ToolCall::new("c4c", TOOL_BLUEPRINT_VERIFY, json!({ "blueprint": no_status })));
        assert!(status.failed(), "missing status is refused");
        let status_text = status.body()["error"].as_str().unwrap_or_default();
        assert!(status_text.contains("status") && status_text.contains("parts[0].status"), "{status_text}");
        // The session's workshop sheet is what the gate reads: a part over that sheet is refused
        // with SHEET_FIT before any CAD command (J56).
        let mut oversized = blueprint.clone();
        oversized["parts"] = json!([{
            "id": "p-bottom", "role": "bottom", "class": "10.11", "status": "CONFIRMED",
            "length_mm": 2864, "width_mm": 600
        }]);
        let checked = answer(&session, &ToolCall::new("c5", TOOL_BLUEPRINT_CHECK, json!({ "blueprint": oversized })));
        assert!(!checked.failed(), "the sheet check answers: {:?}", checked.body());
        assert_eq!(checked.body()["ok"], json!(false));
        assert!(
            checked.body()["issues"]
                .as_array()
                .is_some_and(|issues| issues.iter().any(|issue| issue["code"] == json!("SHEET_FIT"))),
            "the oversized part is refused before building: {:?}",
            checked.body()
        );
        let _: BlueprintCheckRequest = serde_json::from_value(json!({ "blueprint": blueprint })).expect("parses");
        let _: BlueprintVerifyRequest =
            serde_json::from_value(json!({ "blueprint": blueprint, "product_id": 1 })).expect("parses alias");
    }

    #[test]
    fn knowledge_answers_read_only_in_plan_and_build_without_moving_the_document() {
        let mut session = session();
        for mode in [engine::AgentMode::Build, engine::AgentMode::Plan] {
            session.set_agent_mode(mode);
            let before = session.project().revision().get();
            let index = answer(&session, &ToolCall::new("c1", TOOL_KNOWLEDGE, json!({})));
            assert!(!index.failed(), "the index answers in {mode:?}: {:?}", index.body());
            assert_eq!(index.body()["schema"], json!(engine::KNOWLEDGE_SCHEMA));
            assert!(index.body()["topics"].as_array().is_some_and(|topics| topics.len() >= 20));
            let card =
                answer(&session, &ToolCall::new("c2", TOOL_KNOWLEDGE, json!({ "topic": "construction.drawers" })));
            assert!(!card.failed(), "a topic answers in {mode:?}: {:?}", card.body());
            assert_eq!(card.body()["topic"], json!("construction.drawers"));
            let skill =
                answer(&session, &ToolCall::new("c3", TOOL_KNOWLEDGE, json!({ "topic": "skill.material-authoring" })));
            assert!(!skill.failed(), "an on-demand skill answers in {mode:?}: {:?}", skill.body());
            assert_eq!(skill.body()["kind"], json!("on_demand_skill"));
            let refused = answer(&session, &ToolCall::new("c4", TOOL_KNOWLEDGE, json!({ "topic": "no.such.topic" })));
            assert!(refused.failed(), "an unknown topic refuses in {mode:?}");
            assert!(
                refused.body()["error"].as_str().is_some_and(|text| text.contains("unknown knowledge topic")),
                "the refusal is readable: {:?}",
                refused.body()
            );
            let stray = answer(
                &session,
                &ToolCall::new("c5", TOOL_KNOWLEDGE, json!({ "topic": "construction.carcass", "extra": 1 })),
            );
            assert!(stray.failed(), "an unknown key is refused by the schema");
            assert_eq!(session.project().revision().get(), before, "knowledge moves no revision in {mode:?}");
            assert!(!session.can_undo(), "knowledge leaves no undo entry in {mode:?}");
        }
    }

    #[test]
    fn a_no_argument_command_list_is_a_compact_mode_report_not_the_guide_again() {
        let mut session = session();
        let build = answer(&session, &ToolCall::new("c1", TOOL_LIST, json!({})));
        assert!(!build.failed(), "the mode report answers: {:?}", build.body());
        assert_eq!(build.body()["mode"], json!("build"));
        assert!(build.body().get("domain").is_none(), "the guide already in the system message is not repeated");
        assert!(build.body().get("commands").is_none(), "nor are the command ids already in the system message");
        assert!(build.body()["note"].as_str().is_some_and(|text| text.contains("system message")));

        let full = answer(&session, &ToolCall::new("c2", TOOL_LIST, json!({ "command": "panel.create" })));
        assert!(!full.failed());
        assert_eq!(full.body()["commands"][0]["params"]["type"], json!("object"));

        session.set_agent_mode(engine::AgentMode::Plan);
        let plan = answer(&session, &ToolCall::new("c3", TOOL_LIST, json!({})));
        assert_eq!(plan.body()["mode"], json!("plan"));
        assert_eq!(plan.body()["mode_note"], json!(crate::report::PLAN_NOTE));
    }

    #[derive(Debug)]
    struct FixedPreview {
        png: Vec<u8>,
    }

    impl crate::Previewer for FixedPreview {
        fn preview(
            &self,
            _session: &Session,
            _size: crate::PreviewSize,
            _selection: &engine::FrameSelection,
        ) -> Result<Vec<u8>, String> {
            Ok(self.png.clone())
        }
    }

    fn sample_png() -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&64u32.to_be_bytes());
        bytes.extend_from_slice(&64u32.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
        bytes
    }

    fn crop_png() -> Vec<u8> {
        use image::ImageEncoder as _;
        use std::io::Cursor;
        let image = image::RgbaImage::from_fn(8, 8, |x, y| image::Rgba([(x * 20) as u8, (y * 30) as u8, 7, 255]));
        let mut png = Vec::new();
        let mut cursor = Cursor::new(&mut png);
        image::codecs::png::PngEncoder::new(&mut cursor)
            .write_image(image.as_raw(), 8, 8, image::ExtendedColorType::Rgba8)
            .expect("the test picture encodes");
        png
    }

    #[test]
    fn image_crop_returns_the_region_and_refuses_bad_rectangles_and_unknown_attachments() {
        let (project, _) = sample_product_project();
        let mut session = Session::with_directory(project, sample_catalog());
        let attachment = crate::ImageAttachment::from_bytes("sketch.png", crop_png()).expect("a PNG");
        let images = vec![crate::ChatImage::ready(attachment)];
        let before = session.project().revision().get();
        let scope = session.edit_scope();
        let mut door = MessageDoor::new(&mut session, scope).with_images(&images);
        let cropped =
            door.read(&ToolCall::new("c1", TOOL_CROP, json!({"attachment": 1, "rect": [2, 1, 6, 5], "zoom": 2})));
        assert!(!cropped.failed(), "the crop answers with a picture: {:?}", cropped.body());
        assert_eq!(cropped.body()["mime_type"], json!("image/png"));
        assert_eq!(cropped.body()["source_width"], json!(8));
        assert_eq!(cropped.body()["source_height"], json!(8));
        assert_eq!(cropped.body()["rect"], json!([2, 1, 6, 5]));
        assert_eq!(cropped.body()["width"], json!(8));
        assert_eq!(cropped.body()["height"], json!(8));
        let png = cropped.image().expect("the crop carries a PNG image");
        assert!(png.len() <= crate::MAX_CROP_BYTES);
        let decoded = image::load_from_memory(png).expect("a PNG").to_rgba8();
        assert_eq!(decoded.get_pixel(0, 0).0, [40, 30, 7, 255], "the crop starts where asked");
        assert_eq!(decoded.get_pixel(7, 7).0, [100, 120, 7, 255], "and ends where asked");

        let unknown = door.read(&ToolCall::new("c2", TOOL_CROP, json!({"attachment": 2, "rect": [0, 0, 4, 4]})));
        assert!(unknown.failed(), "a missing attachment refuses");
        let sentence = unknown.body()["error"].as_str().unwrap_or_default();
        assert!(sentence.contains("no image attachment 2") && sentence.contains("1 image"), "{sentence}");
        let degenerate = door.read(&ToolCall::new("c3", TOOL_CROP, json!({"attachment": 1, "rect": [4, 0, 4, 4]})));
        assert!(degenerate.failed());
        assert!(
            degenerate.body()["error"].as_str().is_some_and(|text| text.contains("degenerate")),
            "a degenerate rectangle refuses readably: {:?}",
            degenerate.body()
        );
        let mistyped =
            door.read(&ToolCall::new("c4", TOOL_CROP, json!({"attachment": 1, "rect": [0, 0, 4, 4], "extra": true})));
        assert!(mistyped.failed());
        assert!(mistyped.body()["error"].as_str().is_some_and(|text| text.contains("extra")));
        assert_eq!(session.project().revision().get(), before, "crop moves no revision");
        session.end_edit();

        let scope = session.edit_scope();
        let mut headless = MessageDoor::new(&mut session, scope);
        let refused = headless.read(&ToolCall::new("c5", TOOL_CROP, json!({"attachment": 1, "rect": [0, 0, 4, 4]})));
        assert!(refused.failed(), "a door with no chat history refuses");
        assert!(
            refused.body()["error"].as_str().is_some_and(|text| text.contains("no chat image attachments")),
            "the refusal names the missing history: {:?}",
            refused.body()
        );

        let broken = vec![crate::ChatImage::from_data_url(1, "data:image/gif;base64,R0lGODlhAQABAAAAACw=")];
        let scope = session.edit_scope();
        let mut door = MessageDoor::new(&mut session, scope).with_images(&broken);
        let refused = door.read(&ToolCall::new("c6", TOOL_CROP, json!({"attachment": 1, "rect": [0, 0, 4, 4]})));
        assert!(refused.failed(), "an unsupported restored attachment refuses");
        let sentence = refused.body()["error"].as_str().unwrap_or_default();
        assert!(sentence.contains("attachment 1") && sentence.contains("PNG, JPEG or WebP"), "{sentence}");
    }

    #[test]
    fn render_preview_answers_a_picture_in_chat_and_refuses_readably_without_a_device() {
        let (store, previewer) = {
            let (project, _) = sample_product_project();
            let mut session = Session::with_directory(project, sample_catalog());
            let png = sample_png();
            let previewer = FixedPreview { png: png.clone() };
            let scope = session.edit_scope();
            let mut door = MessageDoor::new(&mut session, scope).with_previewer(&previewer);
            let answer = door.read(&ToolCall::new("c1", TOOL_PREVIEW, json!({ "width": 64, "height": 64, "only": 1 })));
            assert!(!answer.failed(), "the preview draws with a previewer: {:?}", answer.body());
            assert_eq!(answer.body()["mime_type"], json!("image/png"));
            assert_eq!(answer.body()["width"], json!(64));
            assert_eq!(answer.image().map(<[u8]>::len), Some(png.len()));
            let refused = door.read(&ToolCall::new("c2", TOOL_PREVIEW, json!({ "width": 32, "height": 64 })));
            assert!(refused.failed(), "a size outside 64..1600 is refused");
            assert!(refused.body()["error"].as_str().is_some_and(|text| text.contains("64")));
            session.end_edit();
            ((), previewer)
        };
        let _ = (store, previewer);

        let (project, _) = sample_product_project();
        let session = Session::with_directory(project, sample_catalog());
        let no_device = answer(&session, &ToolCall::new("c1", TOOL_PREVIEW, json!({ "width": 64, "height": 64 })));
        assert!(no_device.failed(), "a headless door with no device refuses");
        let sentence = no_device.body()["error"].as_str().unwrap_or_default();
        assert!(sentence.contains("no device"), "the refusal names the missing device: {sentence}");
    }

    #[test]
    fn calculate_uses_the_shared_evaluator_in_a_chat_door_and_in_both_languages() {
        let session = session();
        let call = ToolCall::new(
            "c1",
            TOOL_CALCULATE,
            json!({ "expression": "a = 100; b = 2*a; b + 5", "variables": { "unused": 1 } }),
        );
        let step = answer(&session, &call);
        assert!(!step.failed(), "the shared evaluator answers: {:?}", step.body());
        assert_eq!(step.body()["result"]["formatted"], "205");
        assert_eq!(step.body()["steps"][0], "a = 100");
        assert_eq!(step.body()["variables"]["b"]["formatted"], "200");

        let units = answer(
            &session,
            &ToolCall::new("c2", TOOL_CALCULATE, json!({ "expression": "1 m + 500 mm to cm", "lang": "ru" })),
        );
        assert_eq!(units.body()["result"]["formatted"], "150 cm");

        let en = answer(&session, &ToolCall::new("c3", TOOL_CALCULATE, json!({ "expression": "3/0" })));
        let ru = answer(&session, &ToolCall::new("c4", TOOL_CALCULATE, json!({ "expression": "3/0", "lang": "ru" })));
        assert!(en.failed() && ru.failed());
        assert_eq!(en.body()["error"], text::Message::NumberDivideByZero.text(text::Lang::En));
        assert_eq!(ru.body()["error"], text::Message::NumberDivideByZero.text(text::Lang::Ru));
        assert_ne!(en.body()["error"], ru.body()["error"], "the Russian sentence differs");
        assert_eq!(en.body()["code"], "divide_by_zero");

        let unknown = answer(
            &session,
            &ToolCall::new("c5", TOOL_CALCULATE, json!({ "expression": "missing + 1", "lang": "ru" })),
        );
        assert_eq!(unknown.body()["error"], text::Message::ExpressionUnknownVariable.text(text::Lang::Ru));
        assert_eq!(unknown.body()["detail"], "missing");

        let values = answer(
            &session,
            &ToolCall::new(
                "c6",
                TOOL_CALCULATE,
                json!({ "expressions": ["w * d", "w * d * 2"], "variables": { "w": "1.2 m", "d": "600 mm" } }),
            ),
        );
        assert_eq!(values.body()["results"][0]["formatted"], "0.72 m²");
        assert_eq!(values.body()["result"]["formatted"], "1.44 m²");
    }
}
