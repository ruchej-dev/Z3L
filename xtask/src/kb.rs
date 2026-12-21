//! `kb`: the generated project knowledge base and its deterministic lookup.
//!
//! The repository already holds the facts in several registers — the command registry, the class
//! registry document, `plan/map.md`, the decision records, the domain chapters and the skills — and
//! no single place made them findable. This module generates one checked-in index over all of them
//! with stable anchors (`command:`, `class:`, `map:`, `adr:`, `domain:`, `skill:`), checks that the
//! index still names every current entry, and searches it lexically. The search is std-only and
//! deterministic: it walks the entries, reads each entry's own source lines, and prints citations
//! and paths. No embedding service, network call or external index is involved.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use proc_macro2::{Delimiter, TokenTree};
use state_contract::Global;
use syn::Item;

use crate::inventory;

/// Where the generated index lives in the repository.
pub const INDEX_PATH: &str = "docs/knowledge/index.md";

/// The six source families the index covers, in the order the document prints them.
const KINDS: [&str; 6] = ["command", "class", "map", "adr", "domain", "skill"];

/// The largest number of hits one lookup prints by default.
pub const DEFAULT_LIMIT: usize = 10;

/// Words too common in a question to identify a capability; they are dropped when other terms exist.
const STOP_WORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "by", "for", "from", "how", "in", "is", "it", "of", "on", "or", "the", "to",
    "what", "where", "which", "with",
];

/// One generated index entry with a stable anchor and a source citation.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Entry {
    /// The kind of the entry: a command, class row, map row, ADR, domain section or skill file.
    pub kind: &'static str,
    /// The stable anchor, unique in the index.
    pub anchor: String,
    /// The human title the surfaces and documents give the entry.
    pub title: String,
    /// The repository-relative path where the entry lives.
    pub source: String,
}

/// One lookup answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// The matched index entry.
    pub entry: Entry,
    /// The ranking score; higher is a better match.
    pub score: usize,
    /// A short excerpt around the first matched term.
    pub snippet: String,
    /// The source and the other paths the entry cites.
    pub citations: Vec<String>,
}

/// `cargo xtask kb <query…> | kb --write | kb --check`.
pub fn run(global: &Global, args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("--write") => {
            let count = write(&global.root)?;
            println!("kb: {count} entries written to `{INDEX_PATH}`");
            Ok(())
        }
        Some("--check") => match check(&global.root) {
            Ok(count) => {
                println!("kb: {count} entries checked");
                println!("kb: ok");
                Ok(())
            }
            Err(violations) => {
                for violation in &violations {
                    eprintln!("error: {violation}");
                }
                Err(format!("kb: FAILED ({} violation(s))", violations.len()))
            }
        },
        None => Err("usage: cargo xtask kb <query…> | kb --write | kb --check".to_owned()),
        _ => {
            let query = args.join(" ");
            let hits = lookup(&global.root, &query, DEFAULT_LIMIT)?;
            if hits.is_empty() {
                println!("kb: no entry matches `{query}`");
                return Ok(());
            }
            for (rank, hit) in hits.iter().enumerate() {
                println!("{}. [{}] {} — {}", rank.saturating_add(1), hit.entry.kind, hit.entry.anchor, hit.entry.title);
                println!("   path: {}", hit.entry.source);
                if !hit.citations.is_empty() {
                    println!("   cites: {}", hit.citations.join(", "));
                }
                if !hit.snippet.is_empty() {
                    println!("   {}", hit.snippet);
                }
            }
            Ok(())
        }
    }
}

/// Writes the generated index into `docs/knowledge/index.md`; returns the entry count.
pub fn write(root: &Path) -> Result<usize, String> {
    let entries = generate(root)?;
    let text = render(&entries);
    let path = root.join(INDEX_PATH);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("cannot create `{}`: {error}", parent.display()))?;
    }
    std::fs::write(&path, text).map_err(|error| format!("cannot write `{INDEX_PATH}`: {error}"))?;
    Ok(entries.len())
}

/// Checks the checked-in index against a fresh generation from the tree.
///
/// Returns the number of entries when it is current; a missing or stale index is a violation naming
/// `cargo xtask kb --write` and, when entries moved, the missing and extra anchors.
pub fn check(root: &Path) -> Result<usize, Vec<String>> {
    let entries = generate(root).map_err(|error| vec![error])?;
    let path = root.join(INDEX_PATH);
    let actual = match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(vec![format!("cannot read `{INDEX_PATH}`: {error}")]),
    };
    check_text(&entries, actual.as_deref())
}

/// Compares entries with the text the checked-in index carries, or its absence.
fn check_text(entries: &[Entry], actual: Option<&str>) -> Result<usize, Vec<String>> {
    let expected = render(entries);
    let Some(actual) = actual else {
        return Err(vec![format!("`{INDEX_PATH}` is missing; run `cargo xtask kb --write`")]);
    };
    if actual == expected {
        return Ok(entries.len());
    }
    let current: BTreeSet<String> = parse_index(actual).into_iter().map(|entry| entry.anchor).collect();
    let expected_anchors: BTreeSet<String> = entries.iter().map(|entry| entry.anchor.clone()).collect();
    let missing: Vec<&String> = expected_anchors.difference(&current).collect();
    let extra: Vec<&String> = current.difference(&expected_anchors).collect();
    if missing.is_empty() && extra.is_empty() {
        return Err(vec![format!(
            "`{INDEX_PATH}` is stale (a title, source or order changed); run `cargo xtask kb --write`"
        )]);
    }
    let mut message = format!("`{INDEX_PATH}` is stale; run `cargo xtask kb --write`");
    if !missing.is_empty() {
        message.push_str(&format!("; missing anchors: {}", anchors(&missing)));
    }
    if !extra.is_empty() {
        message.push_str(&format!("; unknown anchors: {}", anchors(&extra)));
    }
    Err(vec![message])
}

/// Formats a list of at most twelve anchors for a gate sentence.
fn anchors(values: &[&String]) -> String {
    let shown: Vec<&str> = values.iter().take(12).map(|value| value.as_str()).collect();
    let mut text = shown.join(", ");
    if values.len() > 12 {
        text.push_str(&format!(" (+{} more)", values.len().saturating_sub(12)));
    }
    text
}

/// Renders entries as the checked-in Markdown index.
pub fn render(entries: &[Entry]) -> String {
    let mut out = String::new();
    out.push_str("# Z3L knowledge index\n\n");
    out.push_str("Generated by `cargo xtask kb --write` from the engine command registry, `docs/domain/classes.md`,\n");
    out.push_str("`plan/map.md`, `docs/decisions/`, `docs/domain/` and `.pi/skills/`. `cargo xtask kb --check`\n");
    out.push_str("(part of `cargo xtask ci`) fails when an entry is missing or stale. Do not edit this file by\n");
    out.push_str("hand: run `cargo xtask kb --write` after adding a command, a class row, a map row, an ADR,\n");
    out.push_str("a domain section or a skill, and `cargo xtask kb <words>` to search it.\n\n");
    out.push_str("| Anchor | Kind | Title | Source |\n|---|---|---|---|\n");
    for entry in entries {
        let title = escape_cell(&entry.title);
        let source = escape_cell(&entry.source);
        out.push_str(&format!("| `{}` | {} | {} | `{}` |\n", entry.anchor, entry.kind, title, source));
    }
    out
}

/// Generates every entry from the current tree, in kind order then anchor order.
pub fn generate(root: &Path) -> Result<Vec<Entry>, String> {
    let messages = message_table(root)?;
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();
    let mut push = |entry: Entry| -> Result<(), String> {
        if !seen.insert(entry.anchor.clone()) {
            return Err(format!("the knowledge index has two entries with the anchor `{}`", entry.anchor));
        }
        entries.push(entry);
        Ok(())
    };

    for (id, command) in inventory::registered(root)? {
        let variant = command.label.rsplit("::").next().unwrap_or(command.label.as_str());
        let title = match messages.get(variant) {
            Some([en, ru]) => format!("{en} / {ru} — {id}"),
            None => format!("{variant} — {id}"),
        };
        push(Entry { kind: "command", anchor: format!("command:{id}"), title, source: command.file })?;
    }

    for (code, line) in class_rows(root)? {
        let cells = split_row(&line);
        let label = cells.get(1).map(|cell| cell.trim().to_owned()).unwrap_or_default();
        let slug = cells.get(2).map(|cell| cell.trim().trim_matches('`').to_owned()).unwrap_or_default();
        let title = if label.is_empty() { format!("class {code}") } else { format!("{label} — {slug}") };
        push(Entry {
            kind: "class",
            anchor: format!("class:{code}"),
            title,
            source: "docs/domain/classes.md".to_owned(),
        })?;
    }

    for (slug, feature, _line) in map_rows(root)? {
        push(Entry { kind: "map", anchor: format!("map:{slug}"), title: feature, source: "plan/map.md".to_owned() })?;
    }

    for file in markdown_files(&root.join("docs/decisions"), 1)? {
        let relative = relative_path(root, &file);
        let stem = file.file_stem().and_then(|stem| stem.to_str()).unwrap_or("decision");
        if stem == "README" {
            continue;
        }
        let number = stem.split('-').next().filter(|part| part.len() == 4 && part.chars().all(|c| c.is_ascii_digit()));
        let anchor_id = number.unwrap_or(stem);
        let text = std::fs::read_to_string(&file).map_err(|error| format!("cannot read `{relative}`: {error}"))?;
        let title = first_heading(&text).unwrap_or_else(|| stem.to_owned());
        push(Entry { kind: "adr", anchor: format!("adr:{anchor_id}"), title, source: relative })?;
    }

    for file in markdown_files(&root.join("docs/domain"), 1)? {
        let relative = relative_path(root, &file);
        let stem = file.file_stem().and_then(|stem| stem.to_str()).unwrap_or("chapter");
        let text = std::fs::read_to_string(&file).map_err(|error| format!("cannot read `{relative}`: {error}"))?;
        let chapter_title = first_heading(&text).unwrap_or_else(|| stem.to_owned());
        push(Entry {
            kind: "domain",
            anchor: format!("domain:{stem}"),
            title: chapter_title,
            source: relative.clone(),
        })?;
        for heading in headings(&text) {
            if heading.level < 2 {
                continue;
            }
            let slug = slugify(&heading.title);
            push(Entry {
                kind: "domain",
                anchor: format!("domain:{stem}#{slug}"),
                title: heading.title,
                source: relative.clone(),
            })?;
        }
    }

    for file in markdown_files(&root.join(".pi/skills"), 4)? {
        let relative = relative_path(root, &file);
        let skill_relative = file.strip_prefix(root.join(".pi/skills")).unwrap_or(&file);
        let skill_name = skill_relative.to_string_lossy().replace('\\', "/");
        let text = std::fs::read_to_string(&file).map_err(|error| format!("cannot read `{relative}`: {error}"))?;
        let title = first_heading(&text).unwrap_or_else(|| skill_name.clone());
        push(Entry { kind: "skill", anchor: format!("skill:{skill_name}"), title, source: relative })?;
    }

    entries.sort_by(|left, right| {
        (kind_rank(left.kind), left.anchor.as_str()).cmp(&(kind_rank(right.kind), right.anchor.as_str()))
    });
    Ok(entries)
}

fn kind_rank(kind: &str) -> usize {
    KINDS.iter().position(|known| *known == kind).unwrap_or(KINDS.len())
}

fn escape_cell(text: &str) -> String {
    text.replace('\\', "\\\\").replace('|', "\\|").replace(['\n', '\r'], " ")
}

fn unescape_cell(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('|') => out.push('|'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Splits a Markdown table row into its unescaped, trimmed cells.
fn split_row(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let inner = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut chars = inner.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.peek().copied() {
                Some('|') | Some('\\') => {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                }
                _ => current.push(ch),
            }
        } else if ch == '|' {
            cells.push(current.trim().to_owned());
            current.clear();
        } else {
            current.push(ch);
        }
    }
    cells.push(current.trim().to_owned());
    cells
}

/// The message table from `crates/text/src/messages.rs`, keyed by variant name.
fn message_table(root: &Path) -> Result<BTreeMap<String, [String; 2]>, String> {
    let path = root.join("crates/text/src/messages.rs");
    let source = std::fs::read_to_string(&path)
        .map_err(|error| format!("cannot read `crates/text/src/messages.rs`: {error}"))?;
    let file =
        syn::parse_file(&source).map_err(|error| format!("`crates/text/src/messages.rs` does not parse: {error}"))?;
    let Some(mac) = file.items.iter().find_map(|item| match item {
        Item::Macro(item) if item.mac.path.is_ident("messages") => Some(&item.mac),
        _ => None,
    }) else {
        return Err("`crates/text/src/messages.rs` has no `messages!` table".to_owned());
    };
    let tokens: Vec<TokenTree> = mac.tokens.clone().into_iter().collect();
    let mut table = BTreeMap::new();
    let mut index = 0usize;
    while let Some(token) = tokens.get(index) {
        if let TokenTree::Ident(name) = token
            && matches!(tokens.get(index.saturating_add(1)), Some(TokenTree::Punct(punct)) if punct.as_char() == '=')
            && let Some(TokenTree::Group(group)) = tokens.get(index.saturating_add(2))
            && group.delimiter() == Delimiter::Bracket
        {
            let mut strings = Vec::new();
            for inner in group.stream() {
                if let TokenTree::Literal(literal) = inner
                    && let Ok(value) = syn::parse_str::<syn::LitStr>(&literal.to_string())
                {
                    strings.push(value.value());
                }
            }
            if let (Some(en), Some(ru)) = (strings.first(), strings.get(1)) {
                table.insert(name.to_string(), [en.clone(), ru.clone()]);
            }
            index = index.saturating_add(3);
            continue;
        }
        index = index.saturating_add(1);
    }
    Ok(table)
}

/// Every Markdown file under `directory`, sorted by path, to `depth` levels.
fn markdown_files(directory: &Path, depth: usize) -> Result<Vec<PathBuf>, String> {
    fn walk(directory: &Path, depth: usize, files: &mut Vec<PathBuf>) -> Result<(), String> {
        if depth == 0 {
            return Ok(());
        }
        let entries =
            std::fs::read_dir(directory).map_err(|error| format!("cannot read `{}`: {error}", directory.display()))?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, depth.saturating_sub(1), files)?;
            } else if path.extension().and_then(|extension| extension.to_str()) == Some("md") {
                files.push(path);
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    walk(directory, depth, &mut files)?;
    files.sort();
    Ok(files)
}

fn relative_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/")
}

/// The class rows of `docs/domain/classes.md`: the table's code and the whole row line.
fn class_rows(root: &Path) -> Result<Vec<(String, String)>, String> {
    let path = root.join("docs/domain/classes.md");
    let text =
        std::fs::read_to_string(&path).map_err(|error| format!("cannot read `docs/domain/classes.md`: {error}"))?;
    let mut rows = Vec::new();
    for line in text.lines() {
        if !line.starts_with('|') {
            continue;
        }
        let cells = split_row(line);
        let Some(first) = cells.first() else { continue };
        let code = first.trim().trim_matches('`');
        if code.is_empty() || !code.contains('.') || !code.chars().all(|ch| ch.is_ascii_digit() || ch == '.') {
            continue;
        }
        rows.push((code.to_owned(), line.to_owned()));
    }
    Ok(rows)
}

/// The map rows of `plan/map.md`: slug, feature title and the whole line.
fn map_rows(root: &Path) -> Result<Vec<(String, String, String)>, String> {
    let path = root.join("plan/map.md");
    let text = std::fs::read_to_string(&path).map_err(|error| format!("cannot read `plan/map.md`: {error}"))?;
    let mut rows = Vec::new();
    for line in text.lines() {
        if !line.starts_with('|') {
            continue;
        }
        let cells = split_row(line);
        if cells.len() < 3 {
            continue;
        }
        let feature = cells[0].trim();
        if feature.is_empty() || feature == "Feature" || feature.chars().all(|ch| ch == '-' || ch == ':') {
            continue;
        }
        rows.push((slugify(feature), feature.to_owned(), line.to_owned()));
    }
    Ok(rows)
}

/// One Markdown heading with its level, title and line index.
#[derive(Clone, Debug)]
struct Heading {
    level: usize,
    title: String,
    line: usize,
}

fn headings(text: &str) -> Vec<Heading> {
    let mut out = Vec::new();
    for (line, raw) in text.lines().enumerate() {
        let trimmed = raw.trim_start();
        if !trimmed.starts_with('#') {
            continue;
        }
        let level = trimmed.chars().take_while(|ch| *ch == '#').count();
        if level == 0 || level > 6 {
            continue;
        }
        let rest = trimmed.get(level..).unwrap_or_default();
        if !rest.starts_with(' ') {
            continue;
        }
        let title = rest.trim().trim_end_matches('#').trim().to_owned();
        if !title.is_empty() {
            out.push(Heading { level, title, line });
        }
    }
    out
}

fn first_heading(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let trimmed = line.trim();
        let rest = trimmed.strip_prefix('#')?.trim_start();
        let title = rest.trim_end_matches('#').trim();
        (!title.is_empty()).then(|| title.to_owned())
    })
}

/// The lowercase hyphen slug used in map rows, domain headings and anchors.
fn slugify(text: &str) -> String {
    let mut slug = String::new();
    let mut gap = false;
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            if gap && !slug.is_empty() {
                slug.push('-');
            }
            for lower in ch.to_lowercase() {
                slug.push(lower);
            }
            gap = false;
        } else {
            gap = true;
        }
    }
    slug
}

/// Reads the checked-in index back into entries.
fn parse_index(text: &str) -> Vec<Entry> {
    let mut entries = Vec::new();
    for line in text.lines() {
        if !line.starts_with("| `") {
            continue;
        }
        let cells = split_row(line);
        if cells.len() < 4 {
            continue;
        }
        let anchor = cells[0].trim().trim_matches('`').to_owned();
        let kind = cells[1].trim();
        let Some(kind) = KINDS.iter().copied().find(|known| *known == kind) else { continue };
        let title = unescape_cell(cells[2].trim());
        let source = unescape_cell(cells[3].trim().trim_matches('`'));
        entries.push(Entry { kind, anchor, title, source });
    }
    entries
}

/// Searches the checked-in index and returns ranked hits with citations.
///
/// The index supplies the stable anchors and paths; each entry's own source (a map row, class row,
/// decision, domain section or skill file) supplies the words around the match, so a query finds
/// the mechanism even when its title is a different word.
pub fn lookup(root: &Path, query: &str, limit: usize) -> Result<Vec<Hit>, String> {
    let path = root.join(INDEX_PATH);
    let index_text = std::fs::read_to_string(&path)
        .map_err(|error| format!("cannot read `{INDEX_PATH}` ({error}); run `cargo xtask kb --write`"))?;
    let entries = parse_index(&index_text);
    if entries.is_empty() {
        return Err(format!("`{INDEX_PATH}` holds no entries; run `cargo xtask kb --write`"));
    }
    let terms = query_terms(query);
    if terms.is_empty() {
        return Ok(Vec::new());
    }
    let query_lower = query.trim().to_lowercase();
    let map = map_rows(root).unwrap_or_default();
    let classes = class_rows(root).unwrap_or_default();
    let commands = inventory::registered(root).unwrap_or_default();
    let mut cache: BTreeMap<String, String> = BTreeMap::new();
    let mut hits = Vec::new();
    for entry in entries {
        let (context, mut citations) = entry_context(root, &entry, &map, &classes, &commands, &mut cache);
        let haystack = format!("{} {} {} {}", entry.anchor, entry.title, entry.source, context).to_lowercase();
        let mut score = 0usize;
        let mut matched = 0usize;
        for term in &terms {
            let count = haystack.matches(term.as_str()).count();
            if count == 0 {
                continue;
            }
            matched = matched.saturating_add(1);
            score = score.saturating_add(count.min(5).saturating_mul(3));
            if entry.anchor.to_lowercase().contains(term.as_str()) {
                score = score.saturating_add(12);
            }
            if entry.title.to_lowercase().contains(term.as_str()) {
                score = score.saturating_add(10);
            }
        }
        if matched == 0 {
            continue;
        }
        score = score.saturating_add(matched.saturating_mul(25));
        if !query_lower.is_empty() && haystack.contains(&query_lower) {
            score = score.saturating_add(30);
        }
        score = score.saturating_add(match entry.kind {
            "command" => 12,
            "class" | "map" => 10,
            "domain" | "skill" => 8,
            "adr" => 4,
            _ => 0,
        });
        let snippet = snippet_of(&context, &terms);
        if citations.is_empty() {
            citations.push(entry.source.clone());
        }
        hits.push(Hit { entry, score, snippet, citations });
    }
    hits.sort_by(|left, right| {
        right
            .score
            .cmp(&left.score)
            .then_with(|| kind_rank(left.entry.kind).cmp(&kind_rank(right.entry.kind)))
            .then_with(|| left.entry.anchor.cmp(&right.entry.anchor))
    });
    if limit > 0 {
        hits.truncate(limit);
    }
    Ok(hits)
}

/// The distinctive terms of a query, lowercased and deduplicated.
fn query_terms(query: &str) -> Vec<String> {
    let mut terms: Vec<String> = query
        .to_lowercase()
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|term| !term.is_empty())
        .map(str::to_owned)
        .collect();
    terms.sort();
    terms.dedup();
    let distinctive: Vec<String> = terms.iter().filter(|term| !STOP_WORDS.contains(&term.as_str())).cloned().collect();
    if distinctive.is_empty() { terms } else { distinctive }
}

fn cached_file(root: &Path, relative: &str, cache: &mut BTreeMap<String, String>) -> String {
    if let Some(text) = cache.get(relative) {
        return text.clone();
    }
    let text = std::fs::read_to_string(root.join(relative)).unwrap_or_default();
    cache.insert(relative.to_owned(), text.clone());
    text
}

/// The searchable text and citations of one entry, read from its own source.
fn entry_context(
    root: &Path,
    entry: &Entry,
    map: &[(String, String, String)],
    classes: &[(String, String)],
    commands: &BTreeMap<String, inventory::Command>,
    cache: &mut BTreeMap<String, String>,
) -> (String, Vec<String>) {
    match entry.kind {
        "command" => {
            let mut context = format!("{} {}", entry.title, entry.anchor);
            if let Some(id) = entry.anchor.strip_prefix("command:")
                && let Some(command) = commands.get(id)
            {
                context.push(' ');
                context.push_str(&command.what);
            }
            (context, vec![entry.source.clone(), "crates/engine/src/commands.rs".to_owned()])
        }
        "class" => {
            let code = entry.anchor.strip_prefix("class:").unwrap_or_default();
            let row = classes.iter().find(|(row_code, _)| row_code == code).map(|(_, line)| line.clone());
            let context = row.unwrap_or_else(|| entry.title.clone());
            (context, vec![entry.source.clone(), "crates/model/src/class.rs".to_owned()])
        }
        "map" => {
            let slug = entry.anchor.strip_prefix("map:").unwrap_or_default();
            let row = map.iter().find(|(row_slug, _, _)| row_slug == slug).map(|(_, _, line)| line.clone());
            let context = row.unwrap_or_else(|| entry.title.clone());
            let mut citations = vec![entry.source.clone()];
            citations.extend(citations_from(&context));
            dedup_keep(&mut citations);
            (context, citations)
        }
        "adr" | "skill" => {
            let text = cached_file(root, &entry.source, cache);
            let context = if text.is_empty() { entry.title.clone() } else { text };
            (context, vec![entry.source.clone()])
        }
        "domain" => {
            let text = cached_file(root, &entry.source, cache);
            let context = match entry.anchor.split_once('#') {
                Some((_, slug)) => section_text(&text, slug).unwrap_or_else(|| text.clone()),
                None => text.clone(),
            };
            let context = if context.is_empty() { entry.title.clone() } else { context };
            (context, vec![entry.source.clone()])
        }
        _ => (format!("{} {}", entry.title, entry.anchor), vec![entry.source.clone()]),
    }
}

fn dedup_keep(values: &mut Vec<String>) {
    let mut seen = BTreeSet::new();
    values.retain(|value| seen.insert(value.clone()));
}

/// The body of the heading whose slug is `slug`, up to the next heading of the same or higher level.
fn section_text(text: &str, slug: &str) -> Option<String> {
    let list = headings(text);
    let index = list.iter().position(|heading| slugify(&heading.title) == slug)?;
    let heading = list.get(index)?;
    let end = list
        .iter()
        .skip(index.saturating_add(1))
        .find(|next| next.level <= heading.level)
        .map(|next| next.line)
        .unwrap_or_else(|| text.lines().count());
    let lines: Vec<&str> = text.lines().skip(heading.line).take(end.saturating_sub(heading.line)).collect();
    Some(lines.join("\n"))
}

/// Repository paths named in a text's inline code spans, with documents and skills before code.
fn citations_from(text: &str) -> Vec<String> {
    let mut docs = Vec::new();
    let mut code = Vec::new();
    let mut rest = text;
    while let Some(offset) = rest.find('`') {
        let after = rest.get(offset.saturating_add(1)..).unwrap_or_default();
        let Some(end) = after.find('`') else { break };
        let token = after.get(..end).unwrap_or_default().trim();
        if looks_like_path(token) {
            let cleaned = token.trim_end_matches([',', '.', ';', ':']).to_owned();
            if cleaned.ends_with(".md")
                || cleaned.starts_with("docs/")
                || cleaned.starts_with(".pi/")
                || cleaned.starts_with("plan/")
            {
                docs.push(cleaned);
            } else {
                code.push(cleaned);
            }
        }
        rest = after.get(end.saturating_add(1)..).unwrap_or_default();
    }
    docs.extend(code);
    docs.truncate(24);
    docs
}

fn looks_like_path(token: &str) -> bool {
    if token.is_empty() || token.len() > 200 || token.contains(char::is_whitespace) {
        return false;
    }
    if token.starts_with('/')
        || token.starts_with('-')
        || token.contains('<')
        || token.contains('>')
        || token.contains('*')
    {
        return false;
    }
    let roots = [
        "crates/",
        "app/",
        "docs/",
        "plan/",
        "assets/",
        ".pi/",
        "xtask/",
        "state-contract/",
        "PROJECT.md",
        "README.md",
        "AGENTS.md",
        "CHANGELOG.md",
        "ATTRIBUTION.md",
    ];
    roots.iter().any(|root| token.starts_with(root))
}

/// A short window around the first matching term in `text`, or its first line.
fn snippet_of(text: &str, terms: &[String]) -> String {
    let lower = text.to_lowercase();
    let position = terms.iter().filter_map(|term| lower.find(term.as_str())).min();
    let Some(position) = position else {
        return first_line_text(text);
    };
    let start =
        lower.get(..position).and_then(|before| before.rfind('\n')).map_or(0, |offset| offset.saturating_add(1));
    let line_end = lower
        .get(position..)
        .and_then(|after| after.find('\n'))
        .map_or(text.len(), |offset| position.saturating_add(offset));
    let line = text.get(start..line_end).unwrap_or_default();
    window_around(line, position.saturating_sub(start), 160)
}

fn first_line_text(text: &str) -> String {
    let line = text.lines().find(|line| !line.trim().is_empty()).unwrap_or_default().trim();
    if line.chars().count() <= 160 {
        line.to_owned()
    } else {
        let cut: String = line.chars().take(157).collect();
        format!("{cut}...")
    }
}

/// A char-boundary window of at most `radius` characters on either side of a byte offset.
fn window_around(line: &str, byte: usize, radius: usize) -> String {
    let mut start = 0usize;
    let mut behind = 0usize;
    for (index, _) in line.char_indices() {
        if index <= byte {
            if behind < radius {
                behind = behind.saturating_add(1);
            } else {
                start = index;
            }
        } else {
            break;
        }
    }
    let mut end = line.len();
    let mut ahead = 0usize;
    for (index, _) in line.char_indices().skip_while(|(index, _)| *index < byte) {
        if ahead >= radius {
            end = index;
            break;
        }
        ahead = ahead.saturating_add(1);
    }
    let body = line.get(start..end).unwrap_or_default().trim();
    let prefix = if start > 0 { "..." } else { "" };
    let suffix = if end < line.len() { "..." } else { "" };
    format!("{prefix}{body}{suffix}")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn workspace_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the xtask crate sits in the workspace").to_path_buf()
    }

    #[test]
    fn the_index_covers_every_family_and_its_anchors_are_stable() {
        let root = workspace_root();
        let entries = generate(&root).expect("the tree generates an index");
        let anchors: BTreeSet<&str> = entries.iter().map(|entry| entry.anchor.as_str()).collect();
        for anchor in [
            "command:scene.room.create",
            "command:node.array.create",
            "class:10.11",
            "map:room-shell",
            "adr:0381",
            "domain:document",
            "skill:ui-design/SKILL.md",
        ] {
            assert!(anchors.contains(anchor), "the index lacks `{anchor}`");
        }
        assert!(entries.iter().any(|entry| entry.kind == "domain" && entry.anchor.contains("document#2-2-geometry")));
        assert!(entries.len() > 600, "the index covers the whole tree: {}", entries.len());
        for id in inventory::registered(&root).expect("the commands parse").keys() {
            assert!(anchors.contains(format!("command:{id}").as_str()), "the command `{id}` has no entry");
        }
        for (code, _) in class_rows(&root).expect("the class rows parse") {
            assert!(anchors.contains(format!("class:{code}").as_str()), "the class `{code}` has no entry");
        }
        for (slug, _, _) in map_rows(&root).expect("the map rows parse") {
            assert!(anchors.contains(format!("map:{slug}").as_str()), "the map row `{slug}` has no entry");
        }
    }

    #[test]
    fn lookup_finds_the_named_mechanisms_with_file_and_doc_citations() {
        let root = workspace_root();
        for (query, expected) in [
            ("room shell", "command:scene.room.create"),
            ("room shell", "map:room-shell"),
            ("contact plane", "map:contact-plane-and-host-binding"),
            ("contact plane", "command:node.contact_plane.set"),
            ("primitive", "command:object.primitive.create"),
            ("primitive", "domain:geometry#5-primitive-payload"),
        ] {
            let hits = lookup(&root, query, 20).expect("the lookup runs");
            let found = hits.iter().any(|hit| hit.entry.anchor == expected);
            assert!(
                found,
                "`{query}` did not find `{expected}`: {:?}",
                hits.iter().map(|hit| &hit.entry.anchor).collect::<Vec<_>>()
            );
            let hit = hits.iter().find(|hit| hit.entry.anchor == expected).expect("the expected hit is present");
            assert!(!hit.citations.is_empty(), "`{expected}` has no citation");
            assert!(
                hit.citations.iter().any(|citation| citation.contains('/') || citation.ends_with(".md")),
                "`{expected}` cites no path: {:?}",
                hit.citations
            );
        }
    }

    #[test]
    fn a_missing_or_stale_index_is_refused() {
        let entries = vec![Entry {
            kind: "command",
            anchor: "command:test.one".to_owned(),
            title: "Test one".to_owned(),
            source: "crates/engine/src/test.rs".to_owned(),
        }];
        let expected = render(&entries);
        let missing = check_text(&entries, None);
        assert!(missing.is_err(), "a tree without the index fails the check");
        let message = missing.expect_err("a violation").join(" ");
        assert!(message.contains("kb --write"), "{message}");
        assert_eq!(check_text(&entries, Some(&expected)), Ok(1), "the rendered index passes");
        let stale = expected.replace("Test one", "Test one changed");
        let stale_error = check_text(&entries, Some(&stale)).expect_err("a stale index fails").join(" ");
        assert!(stale_error.contains("stale") && stale_error.contains("kb --write"), "{stale_error}");
        let missing_entry = check_text(&entries[..0], Some(&expected)).expect_err("a dropped entry fails").join(" ");
        assert!(
            missing_entry.contains("unknown anchors") && missing_entry.contains("command:test.one"),
            "{missing_entry}"
        );
        assert_eq!(parse_index(&expected), entries, "the index round-trips");
    }

    #[test]
    fn the_committed_index_matches_the_tree() {
        let root = workspace_root();
        let count = check(&root).expect("the checked-in index is current; run `cargo xtask kb --write`");
        assert!(count > 600, "the index has the whole tree: {count}");
    }
}
