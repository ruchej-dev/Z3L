//! `z3l assistant sessions list|show|export`: local, read-only access to saved assistant chats
//! (J47). Nothing here writes a sidecar or touches a document, and nothing is sent anywhere.

use std::io::Write as _;
use std::path::PathBuf;

use super::{AssistantAction, AssistantArgs, CliError};
use mcp::{ExportFormat, SessionStore};

/// The default store under the OS data directory; `Z3L_ASSISTANT_SESSIONS` overrides it for a
/// portable or test run.
pub(crate) fn store() -> SessionStore {
    match std::env::var_os("Z3L_ASSISTANT_SESSIONS") {
        Some(root) if !root.is_empty() => SessionStore::at(PathBuf::from(root)),
        _ => SessionStore::discover(),
    }
}

/// Performs one parsed assistant-session command.
pub(crate) fn perform(args: &AssistantArgs) -> Result<String, CliError> {
    perform_in(&store(), args)
}

/// The same over an explicit store, for tests that must not read a developer's home.
pub(crate) fn perform_in(store: &SessionStore, args: &AssistantArgs) -> Result<String, CliError> {
    match &args.action {
        AssistantAction::List { search, pinned, json } => {
            let rows = if let Some(query) = search {
                store.search(query, *pinned, 10_000)
            } else {
                store.list().map(|rows| rows.into_iter().filter(|row| !*pinned || row.pinned).collect())
            }
            .map_err(|error| CliError::Assistant(error.to_string()))?;
            if *json {
                return serde_json::to_string_pretty(&rows).map_err(|error| CliError::Assistant(error.to_string()));
            }
            let mut lines = Vec::new();
            for row in rows {
                lines.push(format!(
                    "{}\t{}\t{}\t{}\t{}\t{}",
                    row.id,
                    row.display_name,
                    if row.pinned { "pinned" } else { "-" },
                    mcp::sessions::timestamp_of(row.last_activity_at),
                    if row.model.is_empty() { "-" } else { &row.model },
                    row.turns
                ));
            }
            if lines.is_empty() {
                lines.push("no saved assistant sessions".to_owned());
            }
            Ok(lines.join("\n"))
        }
        AssistantAction::Show { id, json } => {
            let loaded = store.load(id).map_err(|error| CliError::Assistant(error.to_string()))?;
            if *json {
                return serde_json::to_string_pretty(&serde_json::json!({
                    "session": loaded.meta,
                    "signals": mcp::signals(&loaded),
                    "records": loaded.records,
                    "recovered_tail": loaded.recovered_tail,
                }))
                .map_err(|error| CliError::Assistant(error.to_string()));
            }
            let mut text = format!(
                "{}\n  id: {}\n  project: {}\n  model: {} ({})\n  turns: {}\n  pinned: {}\n  last activity: {}\n  records: {}{}\n  signals: {}",
                loaded.meta.display_name(),
                loaded.meta.id,
                loaded.meta.project.name.as_deref().unwrap_or("—"),
                if loaded.meta.backend.model.is_empty() { "—" } else { &loaded.meta.backend.model },
                if loaded.meta.backend.kind.is_empty() { "—" } else { &loaded.meta.backend.kind },
                loaded.meta.turns,
                if loaded.meta.pinned { "yes" } else { "no" },
                mcp::sessions::timestamp_of(loaded.meta.last_activity_at),
                loaded.records.len(),
                if loaded.recovered_tail { " (truncated tail recovered)" } else { "" },
                serde_json::to_string(&mcp::signals(&loaded)).unwrap_or_default(),
            );
            text.push_str("\n\nTranscript:\n");
            for line in mcp::display_lines(&loaded.records) {
                let who = match line.speaker {
                    mcp::StoredSpeaker::Person => "You",
                    mcp::StoredSpeaker::Agent => "Agent",
                    mcp::StoredSpeaker::Tool => "Tool",
                    mcp::StoredSpeaker::Note => "Note",
                    mcp::StoredSpeaker::Error => "Error",
                    mcp::StoredSpeaker::Reasoning => "Reasoning",
                };
                text.push_str(&format!("[{who} @ {}] {}\n", mcp::sessions::timestamp_of(line.at), line.text));
            }
            Ok(text)
        }
        AssistantAction::Export { id, format, out } => {
            let format = match format.as_deref().map(ExportFormat::parse) {
                None => ExportFormat::Jsonl,
                Some(Some(format)) => format,
                Some(None) => return Err(CliError::Usage("`--format` is `jsonl` or `markdown`".to_owned())),
            };
            let content = store.export(id, format).map_err(|error| CliError::Assistant(error.to_string()))?;
            if let Some(out) = out {
                if let Some(parent) = out.parent().filter(|parent| !parent.as_os_str().is_empty()) {
                    std::fs::create_dir_all(parent).map_err(|error| CliError::Assistant(error.to_string()))?;
                }
                let mut file = std::fs::File::create(out)
                    .map_err(|error| CliError::Assistant(format!("{}: {error}", out.display())))?;
                file.write_all(content.as_bytes())
                    .map_err(|error| CliError::Assistant(format!("{}: {error}", out.display())))?;
                Ok(format!("wrote {} bytes to {}", content.len(), out.display()))
            } else {
                Ok(content)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use mcp::{BackendInfo, ProjectBinding, SessionMeta, SessionStore, StoredUsage};

    fn fixture(name: &str) -> (SessionStore, String) {
        let root = testkit::scratch_dir(name).join("sessions");
        let store = SessionStore::at(&root);
        let now = mcp::now_millis();
        let meta = SessionMeta::new(
            "chat-cli",
            "Build a shelf",
            ProjectBinding::from_path(Some(std::path::Path::new("/tmp/Cabinet.z3l"))),
            BackendInfo::endpoint("https://example.test/v1", "model-x"),
            now,
        );
        let mut writer = store.create(meta, vec!["sk-cli-secret-123".to_owned()]).expect("create");
        writer
            .turn_start(
                1,
                now,
                mcp::TurnStart {
                    text: "Build a shelf with sk-cli-secret-123".into(),
                    attachments: Vec::new(),
                    backend: BackendInfo::endpoint("https://example.test/v1", "model-x"),
                    project: ProjectBinding::from_path(Some(std::path::Path::new("/tmp/Cabinet.z3l"))),
                    revision: Some(2),
                },
            )
            .expect("start");
        writer.turn_end(1, now + 5, "done", 5, 0, StoredUsage::default()).expect("end");
        (store, "chat-cli".to_owned())
    }

    #[test]
    fn list_show_and_export_answer_without_mutating_the_sidecar() {
        let (store, id) = fixture("cli-assistant");
        let list = perform_in(
            &store,
            &AssistantArgs {
                action: AssistantAction::List { search: Some("Cabinet".into()), pinned: false, json: true },
            },
        )
        .expect("list");
        assert!(list.contains(&id) && list.contains("Cabinet"), "{list}");
        let search = perform_in(
            &store,
            &AssistantArgs {
                action: AssistantAction::List { search: Some("shelf".into()), pinned: false, json: false },
            },
        )
        .expect("search");
        assert!(search.contains(&id));
        let shown = perform_in(&store, &AssistantArgs { action: AssistantAction::Show { id: id.clone(), json: true } })
            .expect("show");
        assert!(shown.contains("\"records\"") && !shown.contains("sk-cli-secret-123"), "{shown}");
        let out = testkit::scratch_dir("cli-assistant-export").join("chat.md");
        let message = perform_in(
            &store,
            &AssistantArgs {
                action: AssistantAction::Export {
                    id: id.clone(),
                    format: Some("markdown".into()),
                    out: Some(out.clone()),
                },
            },
        )
        .expect("export");
        assert!(message.contains("wrote"), "{message}");
        let markdown = std::fs::read_to_string(&out).expect("export file");
        assert!(markdown.contains("## Transcript") && !markdown.contains("sk-cli-secret-123"));
        let bad =
            perform_in(&store, &AssistantArgs { action: AssistantAction::Show { id: "missing".into(), json: false } });
        assert!(bad.is_err(), "an unknown id is a readable error");
    }
}
