//! What `ui_inspect` answers: the window's own state, as data a client can read.
//!
//! The value is the shell's, not the engine's: the document is `query`'s, and this is the one thing
//! a headless session cannot tell a client — which scenes are open, which one is in front, what the
//! person has selected and which gesture is armed. Every field is plain data, so the shell fills the
//! struct and the protocol serialises it without `mcp` learning what a tab is (ADR 0186, ADR 0188).
//!
//! Changes when: the window has a piece of state an agent must know to work in it — a new mode, a
//! new per-tab fact — never when the document gains a field (that is `query`'s table).

use serde::{Deserialize, Serialize};

/// One open scene, as the tab row draws it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tab {
    /// The name the tab draws, in the wire's own language.
    pub title: String,
    /// The file the scene was opened from or saved to; `None` for a scene never written.
    pub path: Option<String>,
    /// Whether the document holds changes the file does not.
    pub dirty: bool,
    /// The document's revision, so a client can tell whether its own write landed.
    pub revision: u64,
    /// The open product, if the scene has one open.
    pub product: Option<u64>,
}

/// The material selected in the Materials window, as a person sees it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectedMaterial {
    /// The record's stable id.
    pub id: u32,
    /// The record's exact name.
    pub name: String,
}

/// One material row currently listed on the Materials window's Materials tab.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisibleMaterialRow {
    /// The record's stable id.
    pub id: u32,
    /// The record's exact name.
    pub name: String,
    /// The folder path the tree groups it under, if any.
    pub folder: Option<String>,
}

/// The Materials window's view state, as `ui_inspect` reports it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaterialsState {
    /// Whether the Materials window is up.
    pub open: bool,
    /// The active tab: `materials`, `textures` or `procedural`.
    pub tab: String,
    /// The selected material record, if a material row is selected.
    pub selected: Option<SelectedMaterial>,
    /// The material rows the tree lists, in drawing order after its filter and folded nodes.
    pub visible_rows: Vec<VisibleMaterialRow>,
}

/// One registered UI target, as `ui_inspect` reports it (U245).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiTarget {
    /// The stable id an action names.
    pub id: String,
    /// The human label the surface prints.
    pub label: String,
    /// The kind: `surface`, `panel`, `tab`, `section`, `control`, `field`, `row`, `item`, `dialog`,
    /// `popover`.
    pub kind: String,
    /// The current value, when the target carries one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Whether the target can be acted on now.
    pub enabled: bool,
    /// Whether the target is drawn now.
    pub visible: bool,
    /// The hover sentence, when the surface has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
    /// The drawn rectangle in screen points, when it drew this frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rect: Option<TargetRect>,
    /// The document command a command-backed control would dispatch; a generalized `ui_action`
    /// refuses such a target and names this id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}

/// A target's rectangle on screen, in points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TargetRect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

/// The window a person is looking at.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Window {
    /// Every open scene, in the order the tab row draws them.
    pub tabs: Vec<Tab>,
    /// The index of the active tab in [`Self::tabs`].
    pub active: usize,
    /// The armed transform gesture, by its inventory id, or `select` when none is armed.
    pub mode: String,
    /// The selected node ids, oldest first; the last one is the primary.
    pub selection: Vec<u64>,
    /// Whether a gesture holds the window, so a command would land in the middle of it.
    pub busy: bool,
    /// The sentence the status bar shows, if it shows one.
    pub status: Option<String>,
    /// The Materials window's view state.
    pub materials: MaterialsState,
    /// The bounded page of registered UI targets matching the inspect request (U245).
    #[serde(default)]
    pub targets: Vec<UiTarget>,
    /// How many targets matched before the page was cut to `targets`.
    #[serde(default)]
    pub target_total: usize,
    /// The zero-based offset of the first returned target.
    #[serde(default)]
    pub target_offset: usize,
    /// Whether more matching targets exist after this page.
    #[serde(default)]
    pub target_truncated: bool,
}

impl Window {
    /// The tab the person is looking at, if the window has one.
    pub fn active_tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }
}

/// Applies an `InspectRequest`'s bounds and filters to the window's target snapshot.
///
/// The wire is bounded in every dimension: the filter length, the page limit and the cursor are
/// validated with readable refusals instead of silently clamped; hidden targets are omitted unless
/// asked for, and the answer says how many matched and whether more remain.
pub fn select_targets(mut window: Window, request: &crate::tools::InspectRequest) -> Result<Window, String> {
    let filter = request.filter.as_deref().unwrap_or("");
    if filter.chars().count() > crate::tools::MAX_FILTER_CHARS {
        return Err(format!("the inspect filter is too long: at most {} characters", crate::tools::MAX_FILTER_CHARS));
    }
    let kind = match request.kind.as_deref() {
        Some(word) if !word.is_empty() => Some(
            crate::tools::target_kind(word)
                .ok_or_else(|| format!("`{word}` is not a target kind: use one of surface, panel, tab, section, control, field, row, item, dialog, popover"))?,
        ),
        _ => None,
    };
    let limit = request.limit.unwrap_or(crate::tools::DEFAULT_INSPECT_LIMIT as u32) as usize;
    if limit == 0 || limit > crate::tools::MAX_INSPECT_LIMIT {
        return Err(format!("the inspect limit must be between 1 and {}", crate::tools::MAX_INSPECT_LIMIT));
    }
    let needle = filter.trim().to_lowercase();
    let all = std::mem::take(&mut window.targets);
    let matching: Vec<UiTarget> = all
        .into_iter()
        .filter(|target| request.include_hidden || target.visible)
        .filter(|target| kind.is_none_or(|kind| target.kind == kind))
        .filter(|target| {
            needle.is_empty()
                || target.id.to_lowercase().contains(&needle)
                || target.label.to_lowercase().contains(&needle)
                || target.value.as_deref().is_some_and(|value| value.to_lowercase().contains(&needle))
                || target.tooltip.as_deref().is_some_and(|tooltip| tooltip.to_lowercase().contains(&needle))
        })
        .collect();
    let total = matching.len();
    let offset = request.cursor.unwrap_or(0) as usize;
    if offset > total {
        return Err(format!("the inspect cursor {offset} is beyond the {total} matching target(s)"));
    }
    let page: Vec<UiTarget> = matching.into_iter().skip(offset).take(limit).collect();
    window.target_total = total;
    window.target_offset = offset;
    window.target_truncated = offset + page.len() < total;
    window.targets = page;
    Ok(window)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn window() -> Window {
        Window {
            tabs: vec![
                Tab { title: "Cabinet".to_owned(), path: Some("/tmp/cabinet.z3l".to_owned()), ..Tab::default() },
                Tab { title: "Untitled".to_owned(), dirty: true, revision: 7, product: Some(3), ..Tab::default() },
            ],
            active: 1,
            mode: "transform.object".to_owned(),
            selection: vec![3, 4],
            busy: false,
            status: Some("Two bodies are through each other".to_owned()),
            materials: MaterialsState {
                open: true,
                tab: "materials".to_owned(),
                selected: Some(SelectedMaterial { id: 17, name: "Procedural Oak Demo".to_owned() }),
                visible_rows: vec![VisibleMaterialRow {
                    id: 17,
                    name: "Procedural Oak Demo".to_owned(),
                    folder: Some("Wood".to_owned()),
                }],
            },
            targets: Vec::new(),
            target_total: 0,
            target_offset: 0,
            target_truncated: false,
        }
    }

    #[test]
    fn the_answer_round_trips_and_names_the_active_tab() {
        let window = window();
        let written = serde_json::to_string(&window).expect("the window serialises");
        let value: serde_json::Value = serde_json::from_str(&written).expect("the report is JSON");
        assert_eq!(value["materials"]["open"], serde_json::json!(true));
        assert_eq!(value["materials"]["tab"], serde_json::json!("materials"));
        assert_eq!(value["materials"]["selected"], serde_json::json!({"id": 17, "name": "Procedural Oak Demo"}));
        assert_eq!(
            value["materials"]["visible_rows"],
            serde_json::json!([{"id": 17, "name": "Procedural Oak Demo", "folder": "Wood"}])
        );
        let read: Window = serde_json::from_str(&written).expect("and reads back");
        assert_eq!(read, window);
        assert_eq!(read.active_tab().map(|tab| tab.title.as_str()), Some("Untitled"));
        assert_eq!(read.tabs.first().and_then(|tab| tab.path.as_deref()), Some("/tmp/cabinet.z3l"));
    }

    #[test]
    fn the_target_snapshot_is_filterable_bounded_and_reports_a_bad_query() {
        use crate::tools::InspectRequest;
        let target = |id: &str, kind: &str, label: &str, visible: bool| UiTarget {
            id: id.to_owned(),
            label: label.to_owned(),
            kind: kind.to_owned(),
            value: Some("v".to_owned()),
            enabled: true,
            visible,
            tooltip: Some("tip".to_owned()),
            rect: None,
            command: None,
        };
        let mut window = Window {
            targets: vec![
                target("ui.header", "surface", "Window header", true),
                target("ui.header.assistant", "control", "Assistant", true),
                target("ui.tree.node.4", "row", "Side", true),
                target("ui.hidden", "control", "Hidden", false),
            ],
            ..Window::default()
        };
        let all = select_targets(window.clone(), &InspectRequest::default()).expect("the default page");
        assert_eq!(all.target_total, 3, "hidden targets are omitted by default");
        assert!(!all.target_truncated);
        assert_eq!(all.targets.len(), 3);

        let with_hidden =
            select_targets(window.clone(), &InspectRequest { include_hidden: true, ..InspectRequest::default() })
                .expect("hidden included");
        assert_eq!(with_hidden.target_total, 4);

        let filtered = select_targets(
            window.clone(),
            &InspectRequest { filter: Some("assistant".to_owned()), ..InspectRequest::default() },
        )
        .expect("the filter matches id, label, value and tooltip");
        assert_eq!(filtered.target_total, 1);
        assert_eq!(filtered.targets.first().map(|target| target.id.as_str()), Some("ui.header.assistant"));

        let kind = select_targets(
            window.clone(),
            &InspectRequest { kind: Some("row".to_owned()), ..InspectRequest::default() },
        )
        .expect("a known kind");
        assert_eq!(kind.targets.first().map(|target| target.id.as_str()), Some("ui.tree.node.4"));

        let page = select_targets(
            window.clone(),
            &InspectRequest { cursor: Some(1), limit: Some(1), ..InspectRequest::default() },
        )
        .expect("a bounded page");
        assert_eq!(page.targets.len(), 1);
        assert_eq!(page.target_offset, 1);
        assert!(page.target_truncated);
        assert_eq!(page.target_total, 3);

        assert!(
            select_targets(
                window.clone(),
                &InspectRequest { kind: Some("bogus".to_owned()), ..InspectRequest::default() }
            )
            .is_err()
        );
        assert!(
            select_targets(window.clone(), &InspectRequest { limit: Some(0), ..InspectRequest::default() }).is_err()
        );
        assert!(
            select_targets(window.clone(), &InspectRequest { limit: Some(201), ..InspectRequest::default() }).is_err()
        );
        assert!(
            select_targets(window.clone(), &InspectRequest { cursor: Some(9), ..InspectRequest::default() }).is_err()
        );
        assert!(
            select_targets(
                window.clone(),
                &InspectRequest { filter: Some("x".repeat(129)), ..InspectRequest::default() }
            )
            .is_err()
        );

        window.targets.clear();
        let empty = select_targets(window, &InspectRequest::default()).expect("an empty snapshot is still a window");
        assert!(empty.targets.is_empty());
        assert_eq!(empty.target_total, 0);
    }

    #[test]
    fn an_empty_window_names_no_tab() {
        let window = Window::default();
        assert!(window.active_tab().is_none(), "a window with no scene is not a tab called nothing");
        assert_eq!(window.active, 0);
    }
}
