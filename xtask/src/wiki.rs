//! `wiki`: the two books — one for the developer, one for the user — as checked Markdown, rendered
//! into a static HTML book with no JavaScript in it.
//!
//! A book is a directory under `docs/wiki`. `_book.md` names it and states what it is for; every
//! other `*.md` file is one chapter, and the chapter's frontmatter says where it reads (`order`,
//! `part`), what it explains (`files`), what it stands on (`requires`) and whether it is finished
//! (`status`). Chapters are written in any order and read in `order`, so a session can write the
//! chapter it has the material for and still leave the book in one sequence (P35).
//!
//! The gate refuses what would make the book lie: a chapter with no place in the order, two chapters
//! fighting for one slot, a `⏎` cross-reference to a chapter that does not exist, a `files:` path
//! that is not in the tree, and — the rule that keeps the promise — a ready chapter whose
//! prerequisite is still a draft. `check` reports and fails; `index` regenerates each book's
//! `README.md` from the frontmatter; `build` writes the HTML book into `target/wiki`, one page per
//! chapter, a sidebar of the reading order, a pager and an index of terms.
//!
//! The HTML is the reading surface, not the source of truth: a chapter lives in the repository as
//! Markdown and the book is a build product, so a reader sees the same words the tree holds.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use pulldown_cmark::{CowStr, Event, HeadingLevel, Options, Parser, Tag, TagEnd, html};
use state_contract::Global;

/// Where the books live, relative to the checkout.
const ROOT: &str = "docs/wiki";

/// The file that names a book; it is not a chapter.
const BOOK_FILE: &str = "_book.md";

/// The book's generated table of contents, in reading order.
const GENERATED: &str = "README.md";

/// The frontmatter keys a chapter may carry, and the ones it must.
const CHAPTER_KEYS: [&str; 7] = ["order", "part", "title", "status", "files", "requires", "tags"];

/// One book's keys, in the order a chapter may use them.
const BOOK_KEYS: [&str; 2] = ["title", "lead"];

/// The longest chapter the gate accepts, in lines.
///
/// A chapter longer than this is two chapters: the reading order is the unit a reader navigates by,
/// and a wall of text is where a newcomer stops.
const MAX_CHAPTER_LINES: usize = 700;

/// The book's stylesheet, shipped whole: the build writes it beside every page.
const STYLE: &str = include_str!("wiki/style.css");

const USAGE: &str = "usage: cargo xtask wiki <check|build|index|new> …\n\
     check                          validate both books: frontmatter, order, prerequisites, links\n\
     build [<book>] [--out <dir>]   render the HTML book into target/wiki/<book>\n\
     index                          rewrite each book's README.md in reading order\n\
     new <book> <slug> \"<title>\" --part \"<n. title>\" --order <n> [--files a,b] [--requires x,y]";

/// `wiki`: check both books, or build the HTML one.
pub fn run(global: &Global, args: &[String]) -> Result<(), String> {
    let root = &global.root;
    match args.first().map(String::as_str) {
        Some("check") => check(root),
        Some("build") => build(root, &args[1..]),
        Some("index") => index(root),
        Some("new") => new_chapter(root, &args[1..]),
        _ => Err(USAGE.to_owned()),
    }
}

/// Whether a chapter is finished: `ready` is one a reader can trust, `draft` one that says so.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Draft,
    Ready,
}

impl Status {
    fn parse(word: &str) -> Option<Self> {
        match word {
            "draft" => Some(Self::Draft),
            "ready" => Some(Self::Ready),
            _ => None,
        }
    }

    /// The word the book prints beside the chapter: a reader knows what they are reading.
    fn word(self) -> &'static str {
        match self {
            Self::Draft => "черновик",
            Self::Ready => "готова",
        }
    }

    fn class(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Ready => "ready",
        }
    }
}

/// One heading of a chapter, with the anchor its id is built from.
struct Heading {
    level: u8,
    text: String,
    id: String,
}

/// One chapter: its place in the book, the paths it explains and its source text.
struct Chapter {
    slug: String,
    order: i64,
    part_no: i64,
    part_title: String,
    title: String,
    status: Status,
    files: Vec<String>,
    requires: Vec<String>,
    tags: Vec<String>,
    body: String,
    headings: Vec<Heading>,
}

/// One book: its name and its chapters in reading order.
struct Book {
    key: String,
    title: String,
    lead: String,
    chapters: Vec<Chapter>,
}

/// A frontmatter value: one line, or the list a block of dashes spells.
#[derive(Debug)]
enum Value {
    One(String),
    Many(Vec<String>),
}

// ---------------------------------------------------------------------------
// reading the source
// ---------------------------------------------------------------------------

/// The books under `docs/wiki`, by directory name, in a stable order.
fn book_keys(root: &Path) -> Result<Vec<String>, String> {
    let dir = root.join(ROOT);
    let entries = fs::read_dir(&dir).map_err(|error| format!("{ROOT}: cannot read the books: {error}"))?;
    let mut keys = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| format!("{ROOT}: cannot read the books: {error}"))?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        keys.push(name.to_owned());
    }
    keys.sort();
    Ok(keys)
}

/// One book read from its directory, or the sentence that says why it cannot be read.
fn read_book(root: &Path, key: &str) -> Result<Book, String> {
    let dir = root.join(ROOT).join(key);
    let label = format!("{ROOT}/{key}");
    let text = fs::read_to_string(dir.join(BOOK_FILE))
        .map_err(|error| format!("{label}/{BOOK_FILE}: a book is its frontmatter first: {error}"))?;
    let (fields, _) = front_matter(&text, &format!("{label}/{BOOK_FILE}"))?;
    known_keys(&fields, &BOOK_KEYS, &label)?;
    let title = required_one(&fields, "title", &label)?;
    let lead = optional_one(&fields, "lead").unwrap_or_default();

    let mut paths = Vec::new();
    let entries = fs::read_dir(&dir).map_err(|error| format!("{label}: cannot be read: {error}"))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("{label}: cannot be read: {error}"))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !name.ends_with(".md") || name.starts_with('_') || name == GENERATED {
            continue;
        }
        paths.push(path);
    }
    paths.sort();

    let mut chapters = Vec::new();
    for path in &paths {
        chapters.push(read_chapter(path, &label)?);
    }
    // The reading order is the book's, not the file system's: a chapter written tomorrow lands where
    // its `order` says, not at the end of the directory.
    chapters.sort_by_key(|chapter| (chapter.part_no, chapter.order));
    Ok(Book { key: key.to_owned(), title, lead, chapters })
}

/// One chapter read from its file, or the sentence that says why it cannot be read.
fn read_chapter(path: &Path, book: &str) -> Result<Chapter, String> {
    let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
        return Err(format!("{book}: a chapter file has no name"));
    };
    let label = format!("{book}/{stem}.md");
    if !is_slug(stem) {
        return Err(format!("{label}: a chapter's file name is its id: lower case ASCII letters, digits and dashes"));
    }
    let text = fs::read_to_string(path).map_err(|error| format!("{label}: cannot be read: {error}"))?;
    let lines = text.lines().count();
    if lines > MAX_CHAPTER_LINES {
        return Err(format!("{label}: {lines} lines, and a chapter stops at {MAX_CHAPTER_LINES}"));
    }
    let (fields, body) = front_matter(&text, &label)?;
    known_keys(&fields, &CHAPTER_KEYS, &label)?;
    let order = parse_int(&required_one(&fields, "order", &label)?, "order", &label)?;
    let (part_no, part_title) = parse_part(&required_one(&fields, "part", &label)?, &label)?;
    let title = required_one(&fields, "title", &label)?;
    let status_word = required_one(&fields, "status", &label)?;
    let status = Status::parse(&status_word)
        .ok_or_else(|| format!("{label}: status is `draft` or `ready`, not `{status_word}`"))?;
    // The page prints the chapter's title as its `<h1>`, so a body that opens with the same heading
    // would say it twice. The line is dropped only when the two agree: a title a chapter disagrees
    // with is the author's to see and fix.
    let body = without_title(body, &title);
    let headings = headings(&body);
    Ok(Chapter {
        slug: stem.to_owned(),
        order,
        part_no,
        part_title,
        title,
        status,
        files: list(&fields, "files"),
        requires: list(&fields, "requires"),
        tags: list(&fields, "tags"),
        body,
        headings,
    })
}

/// The chapter's text without the heading it repeats, which the page already prints as its title.
fn without_title(body: &str, title: &str) -> String {
    let mut lines = body.lines();
    let mut opening = String::new();
    for line in lines.by_ref() {
        if line.trim().is_empty() {
            continue;
        }
        opening.push_str(line);
        break;
    }
    match opening.strip_prefix("# ") {
        Some(heading) if heading.trim() == title.trim() => {
            let rest: Vec<&str> = lines.collect();
            let mut text = rest.join("\n");
            if !text.is_empty() {
                text.push('\n');
            }
            text
        }
        _ => body.to_owned(),
    }
}

/// The chapter's source between its frontmatter and its end, with the fields the frontmatter states.
fn front_matter<'a>(text: &'a str, label: &str) -> Result<(BTreeMap<String, Value>, &'a str), String> {
    let Some(after) = text.strip_prefix("---\n") else {
        return Err(format!("{label}: the file opens with `---` and its frontmatter, not with prose"));
    };
    let (block, body) = if let Some((block, body)) = after.split_once("\n---\n") {
        (block, body)
    } else if let Some(block) = after.strip_suffix("\n---") {
        (block, "")
    } else {
        return Err(format!("{label}: the frontmatter never closes with `---`"));
    };
    let mut fields: BTreeMap<String, Value> = BTreeMap::new();
    let mut last: Option<String> = None;
    for line in block.lines() {
        let trimmed = line.trim_end();
        if trimmed.trim().is_empty() {
            continue;
        }
        if let Some(item) = trimmed.strip_prefix("  - ").or_else(|| trimmed.strip_prefix("- ")) {
            let Some(key) = last.as_ref() else {
                return Err(format!("{label}: a list item stands before any key"));
            };
            match fields.get_mut(key) {
                Some(Value::Many(items)) => items.push(unquote(item.trim())),
                Some(Value::One(value)) => {
                    let first = std::mem::take(value);
                    fields.insert(key.clone(), Value::Many(vec![first, unquote(item.trim())]));
                }
                None => return Err(format!("{label}: `{key}` has no frontmatter line")),
            }
            continue;
        }
        if trimmed.starts_with(' ') || trimmed.starts_with('\t') {
            return Err(format!("{label}: `{}` is indented without a list", trimmed.trim()));
        }
        let Some((key, value)) = trimmed.split_once(':') else {
            return Err(format!("{label}: `{trimmed}` is not a `key: value` line"));
        };
        let key = key.trim().to_owned();
        if fields.contains_key(&key) {
            return Err(format!("{label}: `{key}` is stated twice"));
        }
        let value = value.trim();
        if value.is_empty() {
            fields.insert(key.clone(), Value::Many(Vec::new()));
        } else if let Some(inner) = value.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            fields.insert(key.clone(), Value::Many(items(inner)));
        } else {
            fields.insert(key.clone(), Value::One(unquote(value)));
        }
        last = Some(key);
    }
    Ok((fields, body))
}

/// The items of an inline list, `[a, b]`.
fn items(text: &str) -> Vec<String> {
    text.split(',').map(str::trim).filter(|item| !item.is_empty()).map(unquote).collect()
}

/// A frontmatter value without the quotes a text value may carry.
fn unquote(text: &str) -> String {
    let text = text.trim();
    let quoted = text
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .or_else(|| text.strip_prefix('\'').and_then(|rest| rest.strip_suffix('\'')));
    quoted.unwrap_or(text).to_owned()
}

/// Refuses a frontmatter key the format does not have: a typo is a field that would silently vanish.
fn known_keys(fields: &BTreeMap<String, Value>, allowed: &[&str], label: &str) -> Result<(), String> {
    for key in fields.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(format!(
                "{label}: `{key}` is not a frontmatter key; the known ones are {}",
                allowed.join(", ")
            ));
        }
    }
    Ok(())
}

fn required_one(fields: &BTreeMap<String, Value>, key: &str, label: &str) -> Result<String, String> {
    match fields.get(key) {
        Some(Value::One(value)) if !value.is_empty() => Ok(value.clone()),
        Some(Value::Many(items)) if items.len() == 1 => {
            items.first().cloned().ok_or_else(|| format!("{label}: `{key}` is empty"))
        }
        Some(_) => Err(format!("{label}: `{key}` takes one value")),
        None => Err(format!("{label}: `{key}` is required")),
    }
}

fn optional_one(fields: &BTreeMap<String, Value>, key: &str) -> Option<String> {
    match fields.get(key) {
        Some(Value::One(value)) => Some(value.clone()),
        Some(Value::Many(items)) => items.first().cloned(),
        None => None,
    }
}

fn list(fields: &BTreeMap<String, Value>, key: &str) -> Vec<String> {
    match fields.get(key) {
        Some(Value::One(value)) if !value.is_empty() => vec![value.clone()],
        Some(Value::Many(items)) => items.clone(),
        _ => Vec::new(),
    }
}

fn parse_int(text: &str, key: &str, label: &str) -> Result<i64, String> {
    text.trim().parse::<i64>().map_err(|_| format!("{label}: `{key}` is a whole number, not `{text}`"))
}

/// `3. Пространство вокруг` — the part's number and its name.
fn parse_part(text: &str, label: &str) -> Result<(i64, String), String> {
    let text = text.trim();
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 {
        return Err(format!("{label}: `part` starts with its number, as in `3. Пространство вокруг`"));
    }
    let number = parse_int(&text[..digits], "part", label)?;
    let rest = text[digits..].trim_start();
    let rest = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')')).unwrap_or(rest).trim();
    if rest.is_empty() {
        return Err(format!("{label}: `part` names the part after its number"));
    }
    Ok((number, rest.to_owned()))
}

/// A chapter id: the file name a link and a `requires:` entry are written with.
fn is_slug(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 64
        && text.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !text.starts_with('-')
        && !text.ends_with('-')
}

// ---------------------------------------------------------------------------
// the gate
// ---------------------------------------------------------------------------

/// `wiki check`: both books, read whole, against the tree they describe.
fn check(root: &Path) -> Result<(), String> {
    let keys = book_keys(root)?;
    if keys.is_empty() {
        return Err(format!("{ROOT}: no book is here; a book is a directory with a `{BOOK_FILE}`"));
    }
    let mut violations = Vec::new();
    let mut chapters = 0;
    for key in &keys {
        match read_book(root, key) {
            Ok(book) => {
                chapters += book.chapters.len();
                validate(root, &book, &mut violations);
            }
            Err(message) => violations.push(message),
        }
    }
    if violations.is_empty() {
        println!("wiki: {chapters} chapters in {} books", keys.len());
        println!("wiki: ok");
        return Ok(());
    }
    for violation in &violations {
        eprintln!("error: {violation}");
    }
    Err(format!("wiki: FAILED ({} violation(s))", violations.len()))
}

/// Everything the gate knows about one book, appended to `violations` in the sentence a reader can act on.
fn validate(root: &Path, book: &Book, violations: &mut Vec<String>) {
    let label = format!("{ROOT}/{}", book.key);
    let mut orders: BTreeMap<i64, &str> = BTreeMap::new();
    let mut parts: BTreeMap<i64, &str> = BTreeMap::new();
    for chapter in &book.chapters {
        if let Some(owner) = orders.insert(chapter.order, &chapter.slug) {
            violations
                .push(format!("{label}: `{}` and `{}` both read at order {}", owner, chapter.slug, chapter.order));
        }
        match parts.insert(chapter.part_no, &chapter.part_title) {
            Some(title) if title != chapter.part_title => violations.push(format!(
                "{label}: part {} is `{title}` in one chapter and `{}` in `{}`",
                chapter.part_no, chapter.part_title, chapter.slug
            )),
            _ => {}
        }
        for path in &chapter.files {
            if !root.join(path).exists() {
                violations.push(format!("{label}/{}: `files:` names `{path}`, which is not in the tree", chapter.slug));
            }
        }
        for requires in &chapter.requires {
            if requires == &chapter.slug {
                violations.push(format!("{label}/{}: `requires:` names the chapter itself", chapter.slug));
            }
        }
        links(chapter, book, root, &label, violations);
    }
    let slugs: BTreeSet<&str> = book.chapters.iter().map(|chapter| chapter.slug.as_str()).collect();
    for chapter in &book.chapters {
        for requires in &chapter.requires {
            if !slugs.contains(requires.as_str()) {
                violations.push(format!(
                    "{label}/{}: `requires:` names `{requires}`, and no chapter has that id",
                    chapter.slug
                ));
                continue;
            }
            // The book's promise: a chapter a reader can trust does not stand on one still being written.
            let ready = book.chapters.iter().any(|other| other.slug == *requires && other.status == Status::Ready);
            if chapter.status == Status::Ready && !ready {
                let found = book
                    .chapters
                    .iter()
                    .find(|other| other.slug == *requires)
                    .map(|other| other.status.word())
                    .unwrap_or("missing");
                violations.push(format!(
                    "{label}/{}: it is `ready` and stands on `{requires}`, which is a {found}",
                    chapter.slug
                ));
            }
        }
    }
    if let Some((from, to)) = cycle(book) {
        violations.push(format!(
            "{label}: `requires:` runs in a circle: `{}` → `{to}`",
            book.chapters.get(from).map(|chapter| chapter.slug.as_str()).unwrap_or("?")
        ));
    }
    let expected = nav_markdown(book);
    let path = root.join(ROOT).join(&book.key).join(GENERATED);
    match fs::read_to_string(&path) {
        Ok(current) if current == expected => {}
        Ok(_) => violations.push(format!(
            "{label}/{GENERATED}: it is not the reading order of the frontmatter; run `cargo xtask wiki index`"
        )),
        Err(_) => {
            violations.push(format!("{label}/{GENERATED}: it is generated and missing; run `cargo xtask wiki index`"))
        }
    }
}

/// Every link and image a chapter states, resolved against the book and the tree.
fn links(chapter: &Chapter, book: &Book, root: &Path, label: &str, violations: &mut Vec<String>) {
    let book_dir = root.join(ROOT).join(&book.key);
    for event in Parser::new_ext(&chapter.body, options()) {
        let destination = match &event {
            Event::Start(Tag::Link { dest_url, .. }) | Event::Start(Tag::Image { dest_url, .. }) => dest_url,
            _ => continue,
        };
        if destination.starts_with("http://")
            || destination.starts_with("https://")
            || destination.starts_with("mailto:")
        {
            continue;
        }
        let text = destination.as_ref();
        let refuse = |violations: &mut Vec<String>, why: String| {
            violations.push(format!("{label}/{}: `{text}` {why}", chapter.slug));
        };
        if let Some(anchor) = text.strip_prefix('#') {
            if !chapter.headings.iter().any(|heading| heading.id == anchor) {
                refuse(violations, format!("names no heading: this chapter has no anchor `{anchor}`"));
            }
            continue;
        }
        let (path, anchor) = match text.split_once('#') {
            Some((path, anchor)) => (path, Some(anchor)),
            None => (text, None),
        };
        if let Some(target) = path.strip_suffix(".md") {
            let Some(target) = book.chapters.iter().find(|other| other.slug == target) else {
                refuse(violations, "names no chapter of this book".to_owned());
                continue;
            };
            if let Some(anchor) = anchor
                && !target.headings.iter().any(|heading| heading.id == anchor)
            {
                refuse(violations, format!("names no anchor `{anchor}` in `{}`", target.slug));
            }
            continue;
        }
        if !book_dir.join(path).exists() {
            refuse(violations, "names a file the book does not carry".to_owned());
        }
    }
}

/// The first circle in `requires`, as the positions of the two chapters that close it.
fn cycle(book: &Book) -> Option<(usize, usize)> {
    let index: BTreeMap<&str, usize> =
        book.chapters.iter().enumerate().map(|(position, chapter)| (chapter.slug.as_str(), position)).collect();
    let edges: Vec<Vec<usize>> = book
        .chapters
        .iter()
        .map(|chapter| chapter.requires.iter().filter_map(|slug| index.get(slug.as_str()).copied()).collect())
        .collect();
    let mut state = vec![0u8; book.chapters.len()];
    for start in 0..book.chapters.len() {
        if state.get(start).copied().unwrap_or(2) == 0
            && let Some(back) = walk(start, &edges, &mut state, 0)
        {
            return Some((start, back));
        }
    }
    None
}

/// Depth-first search of `requires`, `1` marking the path currently open.
fn walk(node: usize, edges: &[Vec<usize>], state: &mut [u8], depth: usize) -> Option<usize> {
    if depth > 64 {
        return None;
    }
    let slot = state.get_mut(node)?;
    *slot = 1;
    for next in edges.get(node).map(Vec::as_slice).unwrap_or(&[]) {
        match state.get(*next).copied().unwrap_or(2) {
            0 => {
                if let Some(back) = walk(*next, edges, state, depth + 1) {
                    return Some(back);
                }
            }
            1 => return Some(*next),
            _ => {}
        }
    }
    let slot = state.get_mut(node)?;
    *slot = 2;
    None
}

// ---------------------------------------------------------------------------
// the table of contents
// ---------------------------------------------------------------------------

/// The chapters of one part, in reading order, as the book groups them.
fn parts(chapters: &[Chapter]) -> Vec<(i64, String, Vec<&Chapter>)> {
    let mut groups: Vec<(i64, String, Vec<&Chapter>)> = Vec::new();
    for chapter in chapters {
        match groups.last_mut() {
            Some((number, _, members)) if *number == chapter.part_no => members.push(chapter),
            _ => groups.push((chapter.part_no, chapter.part_title.clone(), vec![chapter])),
        }
    }
    groups
}

/// The book's `README.md`, generated in reading order: what the repository shows first.
fn nav_markdown(book: &Book) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "<!-- Generated by `cargo xtask wiki index` from the chapter frontmatter: edit a chapter, not this file. -->"
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "# {}", book.title);
    let _ = writeln!(out);
    if !book.lead.is_empty() {
        let _ = writeln!(out, "{}", book.lead);
        let _ = writeln!(out);
    }
    if book.chapters.is_empty() {
        let _ = writeln!(
            out,
            "A chapter is one `*.md` file beside this one, with its frontmatter: `order`, `part`, `title`, `status`, and — as it grows — `files:` and `requires:`. Copy `_TEMPLATE.md` and change the six lines."
        );
        let _ = writeln!(out);
        return out;
    }
    for (number, title, members) in parts(&book.chapters) {
        let _ = writeln!(out, "## {number}. {title}");
        let _ = writeln!(out);
        for (position, chapter) in members.iter().enumerate() {
            let _ = writeln!(
                out,
                "{number}.{} [{}]({}.md) — {}",
                position + 1,
                chapter.title,
                chapter.slug,
                chapter.status.word()
            );
        }
        let _ = writeln!(out);
    }
    out
}

/// `wiki index`: writes each book's generated table of contents.
fn index(root: &Path) -> Result<(), String> {
    let keys = book_keys(root)?;
    for key in &keys {
        let book = read_book(root, key)?;
        let path = root.join(ROOT).join(key).join(GENERATED);
        fs::write(&path, nav_markdown(&book))
            .map_err(|error| format!("{ROOT}/{key}/{GENERATED}: cannot be written: {error}"))?;
        println!("wiki: {ROOT}/{key}/{GENERATED} written, {} chapters", book.chapters.len());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// the book
// ---------------------------------------------------------------------------

/// `wiki build`: the HTML book, one page per chapter, into `target/wiki/<book>`.
fn build(root: &Path, args: &[String]) -> Result<(), String> {
    let mut wanted: Option<String> = None;
    let mut out = root.join("target").join("wiki");
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        match arg.as_str() {
            "--out" => {
                index += 1;
                let value = args.get(index).ok_or_else(|| "`--out` needs a directory".to_owned())?;
                out = PathBuf::from(value);
            }
            other if other.starts_with('-') => return Err(format!("`{other}` is not an option of `wiki build`")),
            other => wanted = Some(other.to_owned()),
        }
        index += 1;
    }
    let keys = match &wanted {
        Some(key) => vec![key.clone()],
        None => book_keys(root)?,
    };
    for key in &keys {
        let book = read_book(root, key)?;
        let dir = out.join(key);
        fs::create_dir_all(&dir).map_err(|error| format!("{}: cannot be created: {error}", dir.display()))?;
        fs::write(dir.join("style.css"), STYLE)
            .map_err(|error| format!("{}: cannot be written: {error}", dir.join("style.css").display()))?;
        copy_assets(root, key, &dir)?;
        let cover = cover_page(&book);
        write_page(&dir, "index.html", &page(&book, &book.title, None, &cover, None, None))?;
        for (position, chapter) in book.chapters.iter().enumerate() {
            let previous = position.checked_sub(1).and_then(|at| book.chapters.get(at));
            let following = book.chapters.get(position + 1);
            let content = chapter_page(&book, chapter);
            let html = page(&book, &chapter.title, Some(&chapter.slug), &content, previous, following);
            write_page(&dir, &format!("{}.html", chapter.slug), &html)?;
        }
        write_page(&dir, "terms.html", &page(&book, "Указатель", Some("terms"), &terms_page(&book), None, None))?;
        println!("wiki: {ROOT}/{key} → {} ({} chapters)", dir.display(), book.chapters.len());
    }
    Ok(())
}

/// Writes the book's own files — pictures and diagrams — beside the pages that name them.
fn copy_assets(root: &Path, key: &str, dir: &Path) -> Result<(), String> {
    let source = root.join(ROOT).join(key).join("img");
    if !source.is_dir() {
        return Ok(());
    }
    let target = dir.join("img");
    fs::create_dir_all(&target).map_err(|error| format!("{}: cannot be created: {error}", target.display()))?;
    for entry in fs::read_dir(&source).map_err(|error| format!("{}: cannot be read: {error}", source.display()))? {
        let entry = entry.map_err(|error| format!("{}: cannot be read: {error}", source.display()))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name() else { continue };
        fs::copy(&path, target.join(name)).map_err(|error| format!("{}: cannot be copied: {error}", path.display()))?;
    }
    Ok(())
}

fn write_page(dir: &Path, name: &str, html: &str) -> Result<(), String> {
    let path = dir.join(name);
    fs::write(&path, html).map_err(|error| format!("{}: cannot be written: {error}", path.display()))
}

/// The cover: what the book is, who it is for, and the reading order in one screen.
fn cover_page(book: &Book) -> String {
    let mut out = String::new();
    let _ = write!(out, "<p class=\"kicker\">Z3L · документация</p>");
    let _ = write!(out, "<h1>{}</h1>", escape(&book.title));
    if !book.lead.is_empty() {
        let _ = write!(out, "<p class=\"lead\">{}</p>", escape(&book.lead));
    }
    let _ = write!(
        out,
        "<div class=\"cards\"><div class=\"card\"><h3>Читать подряд</h3><p>Порядок глав — это порядок чтения: каждая опирается на предыдущие, и это записано в её `requires:`.</p></div>\
         <div class=\"card\"><h3>Искать</h3><p><code>Ctrl+F</code> ищет по странице; <a href=\"terms.html\">указатель</a> собирает заголовки и имена из кода.</p></div>\
         <div class=\"card\"><h3>Править</h3><p>Глава — это <code>docs/wiki/{key}/&lt;id&gt;.md</code>. Правьте Markdown, затем <code>cargo xtask wiki build</code>.</p></div></div>",
        key = escape(&book.key)
    );
    if book.chapters.is_empty() {
        let _ = write!(out, "<p>Книга ещё не начата.</p>");
        return out;
    }
    let drafts: Vec<&Chapter> = book.chapters.iter().filter(|chapter| chapter.status == Status::Draft).collect();
    if !drafts.is_empty() {
        let names: Vec<String> =
            drafts.iter().map(|chapter| format!("{} {}", chapter.order, escape(&chapter.title))).collect();
        let _ = write!(
            out,
            "<blockquote>Черновики: {}. В них есть материал, но чтение до них ещё не выстроено.</blockquote>",
            names.join(", ")
        );
    }
    out
}

/// One chapter as the page shows it: its place, its state, the paths it explains and its text.
fn chapter_page(book: &Book, chapter: &Chapter) -> String {
    let mut out = String::new();
    let position = book
        .chapters
        .iter()
        .position(|other| other.slug == chapter.slug)
        .map(|at| at + 1 - part_start(book, chapter))
        .unwrap_or(0);
    let _ = write!(out, "<p class=\"kicker\">{} · {}.{position}</p>", escape(&chapter.part_title), chapter.part_no);
    let _ = write!(out, "<h1>{}</h1>", escape(&chapter.title));
    let _ = write!(out, "<p class=\"badge {}\">{}</p>", chapter.status.class(), chapter.status.word());
    let mut about = Vec::new();
    if !chapter.files.is_empty() {
        let paths: Vec<String> = chapter.files.iter().map(|path| format!("<code>{}</code>", escape(path))).collect();
        about.push(format!("Объясняет: {}", paths.join(", ")));
    }
    if !chapter.requires.is_empty() {
        let links: Vec<String> = chapter
            .requires
            .iter()
            .map(|slug| match book.chapters.iter().find(|other| other.slug == *slug) {
                Some(target) => format!("<a href=\"{}.html\">{}</a>", target.slug, escape(&target.title)),
                None => format!("<code>{}</code>", escape(slug)),
            })
            .collect();
        about.push(format!("Опирается на: {}", links.join(", ")));
    }
    if !chapter.tags.is_empty() {
        about.push(format!("Метки: {}", chapter.tags.iter().map(|tag| escape(tag)).collect::<Vec<_>>().join(", ")));
    }
    if !about.is_empty() {
        let _ = write!(out, "<p class=\"about\">{}</p>", about.join(" · "));
    }
    let _ = write!(out, "{}", render(&chapter.body));
    out
}

/// How many chapters of the book stand before the chapter's own part.
fn part_start(book: &Book, chapter: &Chapter) -> usize {
    book.chapters.iter().take_while(|other| other.part_no != chapter.part_no).count()
}

/// The index of terms: every heading and every identifier the chapters name, in one alphabet.
///
/// The book is Russian and its code is Latin, so the order is the Russian alphabet first — by the
/// transliteration the anchors already use — and the Latin identifiers after it.
fn terms_page(book: &Book) -> String {
    let mut places: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for chapter in &book.chapters {
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for heading in &chapter.headings {
            if !(2..=4).contains(&heading.level) || heading.text.trim().is_empty() {
                continue;
            }
            let term = heading.text.trim().to_owned();
            if seen.insert(term.clone()) {
                places
                    .entry(term)
                    .or_default()
                    .push((chapter.title.clone(), format!("{}.html#{}", chapter.slug, heading.id)));
            }
        }
        for term in code_terms(&chapter.body) {
            if seen.insert(term.clone()) {
                places.entry(term).or_default().push((chapter.title.clone(), format!("{}.html", chapter.slug)));
            }
        }
    }
    let mut out = String::new();
    let _ = write!(out, "<p class=\"kicker\">Указатель</p><h1>Указатель</h1>");
    let _ = write!(
        out,
        "<p>Заголовки глав и имена из кода, по алфавиту. То же ищет <code>Ctrl+F</code> на странице главы.</p>"
    );
    if places.is_empty() {
        return out;
    }
    let mut ordered: Vec<(String, char, String)> = places
        .keys()
        .map(|term| {
            let first = term.chars().next().unwrap_or(' ');
            (sort_key(first), first, term.clone())
        })
        .collect();
    ordered.sort();
    let mut letters = String::new();
    let mut spelled: BTreeSet<String> = BTreeSet::new();
    for (key, letter, _) in &ordered {
        if spelled.insert(key.clone()) {
            let _ = write!(
                letters,
                "<a href=\"#letter-{}\">{}</a>",
                escape(key),
                escape(&letter.to_uppercase().to_string())
            );
        }
    }
    let _ = write!(out, "<div class=\"letters\">{letters}</div>");
    let mut current = String::new();
    for (key, letter, term) in &ordered {
        if *key != current {
            if !current.is_empty() {
                let _ = write!(out, "</dl>");
            }
            let _ = write!(
                out,
                "<h2 id=\"letter-{}\">{}</h2><dl class=\"terms\">",
                escape(key),
                escape(&letter.to_uppercase().to_string())
            );
            current.clone_from(key);
        }
        let links: Vec<String> = places
            .get(term)
            .map(|placed| {
                placed.iter().map(|(title, href)| format!("<a href=\"{href}\">{}</a>", escape(title))).collect()
            })
            .unwrap_or_default();
        let _ = write!(out, "<dt>{}</dt><dd>{}</dd>", escape(term), links.join(" · "));
    }
    if !current.is_empty() {
        let _ = write!(out, "</dl>");
    }
    out
}

/// The letter a term sorts under: the anchor's transliteration, so Cyrillic and Latin never collide.
fn sort_key(first: char) -> String {
    let lower = first.to_lowercase().next().unwrap_or(first);
    match translit(lower) {
        Some(latin) if !latin.is_empty() => format!("0{latin}"),
        _ => format!("1{lower}"),
    }
}

/// Inline code names, which are the book's vocabulary of functions, types and files.
fn code_terms(source: &str) -> Vec<String> {
    let mut terms = Vec::new();
    for event in Parser::new_ext(source, options()) {
        if let Event::Code(text) = event {
            let term = text.trim();
            if term.len() >= 3 && term.len() <= 64 && !term.chars().any(char::is_whitespace) {
                terms.push(term.to_owned());
            }
        }
    }
    terms
}

/// One page of the book: the sidebar of the reading order, the content and the pager.
fn page(
    book: &Book,
    title: &str,
    current: Option<&str>,
    content: &str,
    previous: Option<&Chapter>,
    next: Option<&Chapter>,
) -> String {
    let mut html = String::new();
    let _ = write!(
        html,
        "<!doctype html>\n<html lang=\"ru\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{} — {}</title>\n<link rel=\"stylesheet\" href=\"style.css\">\n</head>\n<body>\n",
        escape(title),
        escape(&book.title)
    );
    let _ = writeln!(html, "<input type=\"checkbox\" id=\"nav-toggle\" class=\"toggle\">");
    let _ = writeln!(
        html,
        "<header class=\"bar\"><label for=\"nav-toggle\">☰ Оглавление</label><span>{}</span></header>",
        escape(&book.title)
    );
    let _ = writeln!(html, "<nav class=\"book\">\n<a class=\"brand\" href=\"index.html\">{}</a>", escape(&book.title));
    if !book.lead.is_empty() {
        let _ = write!(html, "<p class=\"lead\">{}</p>", escape(&book.lead));
    }
    let _ = writeln!(html, "<ol>");
    for (number, part, members) in parts(&book.chapters) {
        let _ = writeln!(html, "<li class=\"part\">{number}. {}</li>", escape(&part));
        for (position, chapter) in members.iter().enumerate() {
            let mut state = String::from("leaf");
            if chapter.status == Status::Draft {
                state.push_str(" draft");
            }
            if current == Some(chapter.slug.as_str()) {
                state.push_str(" current");
            }
            let _ = writeln!(
                html,
                "<li class=\"{state}\"><span class=\"num\">{number}.{index}</span><a href=\"{slug}.html\">{title}</a></li>",
                index = position + 1,
                slug = chapter.slug,
                title = escape(&chapter.title)
            );
        }
    }
    let _ = write!(
        html,
        "<li class=\"part\">Справочник</li>\n<li class=\"leaf\"><a href=\"terms.html\">Указатель</a></li>\n</ol>\n</nav>\n"
    );

    let _ = writeln!(html, "<main><article>\n{content}\n</article>");
    let _ = write!(html, "<div class=\"pager\">");
    match previous {
        Some(chapter) => {
            let _ = write!(html, "<a href=\"{}.html\">← {}</a>", chapter.slug, escape(&chapter.title));
        }
        None => {
            let _ = write!(html, "<span class=\"none\">← начало книги</span>");
        }
    }
    match next {
        Some(chapter) => {
            let _ = write!(html, "<a class=\"next\" href=\"{}.html\">{} →</a>", chapter.slug, escape(&chapter.title));
        }
        None => {
            let _ = write!(html, "<span class=\"next none\">конец книги →</span>");
        }
    }
    let _ = writeln!(html, "</div>\n</main>\n</body>\n</html>");
    html
}

// ---------------------------------------------------------------------------
// Markdown
// ---------------------------------------------------------------------------

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

/// The chapter's headings, with the anchor each one answers at.
fn headings(source: &str) -> Vec<Heading> {
    let mut seen: HashMap<String, u32> = HashMap::new();
    let mut open: Option<(HeadingLevel, String)> = None;
    let mut out = Vec::new();
    for event in Parser::new_ext(source, options()) {
        match event {
            Event::Start(Tag::Heading { level, .. }) => open = Some((level, String::new())),
            Event::End(TagEnd::Heading(_)) => {
                if let Some((level, text)) = open.take() {
                    let id = unique_slug(&text, &mut seen);
                    out.push(Heading { level: level_number(level), text, id });
                }
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some((_, buffer)) = open.as_mut() {
                    buffer.push_str(&text);
                }
            }
            _ => {}
        }
    }
    out
}

fn level_number(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// The chapter's text as HTML, with a stable id and a copyable link on every heading.
fn render(source: &str) -> String {
    let mut ids = headings(source).into_iter().map(|heading| heading.id);
    let mut open: Option<(HeadingLevel, Vec<Event>)> = None;
    let mut events: Vec<Event> = Vec::new();
    for event in Parser::new_ext(source, options()) {
        // A chapter links to another chapter by its id — `niche-fill.md` — because that is what the
        // repository and the gate read; the page it becomes is `niche-fill.html`, so the link is
        // rewritten here and nowhere else.
        let event = match event {
            Event::Start(Tag::Link { link_type, dest_url, title, id }) => {
                Event::Start(Tag::Link { link_type, dest_url: CowStr::from(page_link(&dest_url)), title, id })
            }
            other => other,
        };
        match event {
            Event::Start(Tag::Heading { level, .. }) => open = Some((level, Vec::new())),
            Event::End(TagEnd::Heading(_)) => {
                let Some((level, inner)) = open.take() else {
                    continue;
                };
                let id = ids.next().unwrap_or_default();
                events.push(Event::Start(Tag::Heading {
                    level,
                    id: Some(CowStr::from(id.clone())),
                    classes: Vec::new(),
                    attrs: Vec::new(),
                }));
                events.extend(inner);
                events.push(Event::Html(CowStr::from(format!(
                    "<a class=\"self\" href=\"#{id}\" aria-label=\"ссылка на этот раздел\">#</a>"
                ))));
                events.push(Event::End(TagEnd::Heading(level)));
            }
            other => match open.as_mut() {
                Some((_, inner)) => inner.push(other),
                None => events.push(other),
            },
        }
    }
    let mut html = String::new();
    html::push_html(&mut html, events.into_iter());
    html
}

/// The address a link takes in the book: another chapter is a page, and everything else stands.
fn page_link(destination: &str) -> String {
    if destination.starts_with("http://")
        || destination.starts_with("https://")
        || destination.starts_with("mailto:")
        || destination.starts_with('#')
    {
        return destination.to_owned();
    }
    let (path, anchor) = match destination.split_once('#') {
        Some((path, anchor)) => (path, Some(anchor)),
        None => (destination, None),
    };
    let Some(page) = path.strip_suffix(".md") else {
        return destination.to_owned();
    };
    match anchor {
        Some(anchor) => format!("{page}.html#{anchor}"),
        None => format!("{page}.html"),
    }
}

/// A unique anchor for a heading: lower-case, Latin, dashes.
fn unique_slug(text: &str, seen: &mut HashMap<String, u32>) -> String {
    let base = slug(text);
    let count = seen.entry(base.clone()).or_insert(0);
    *count += 1;
    if *count == 1 { base } else { format!("{base}-{count}") }
}

/// A heading's text as an anchor: Cyrillic is transliterated so a link is ASCII and copyable.
fn slug(text: &str) -> String {
    let mut out = String::new();
    for character in text.chars() {
        let lower = character.to_lowercase().next().unwrap_or(character);
        if let Some(latin) = translit(lower) {
            out.push_str(latin);
        } else if lower.is_ascii_alphanumeric() {
            out.push(lower);
        } else if matches!(lower, ' ' | '-' | '_' | '.' | ':' | '/' | '(' | ')' | ',' | '?') && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_owned()
}

/// The Latin spelling of one Cyrillic letter, or nothing for a letter no anchor carries.
fn translit(character: char) -> Option<&'static str> {
    Some(match character {
        'а' => "a",
        'б' => "b",
        'в' => "v",
        'г' => "g",
        'д' => "d",
        'е' => "e",
        'ё' => "e",
        'ж' => "zh",
        'з' => "z",
        'и' => "i",
        'й' => "i",
        'к' => "k",
        'л' => "l",
        'м' => "m",
        'н' => "n",
        'о' => "o",
        'п' => "p",
        'р' => "r",
        'с' => "s",
        'т' => "t",
        'у' => "u",
        'ф' => "f",
        'х' => "kh",
        'ц' => "ts",
        'ч' => "ch",
        'ш' => "sh",
        'щ' => "shch",
        'ъ' => "",
        'ы' => "y",
        'ь' => "",
        'э' => "e",
        'ю' => "iu",
        'я' => "ia",
        _ => return None,
    })
}

/// Text as HTML text: the book renders its own words and never trusts a chapter to escape them.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// a new chapter
// ---------------------------------------------------------------------------

/// `wiki new`: a chapter file with its frontmatter filled in, ready to be written.
fn new_chapter(root: &Path, args: &[String]) -> Result<(), String> {
    let mut positional = Vec::new();
    let mut part = None;
    let mut order = None;
    let mut files = Vec::new();
    let mut requires = Vec::new();
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        match arg.as_str() {
            "--part" | "--order" | "--files" | "--requires" => {
                index += 1;
                let value = args.get(index).ok_or_else(|| format!("`{arg}` needs a value"))?.clone();
                match arg.as_str() {
                    "--part" => part = Some(value),
                    "--order" => order = Some(value),
                    "--files" => files = items(&value),
                    _ => requires = items(&value),
                }
            }
            other => positional.push(other.to_owned()),
        }
        index += 1;
    }
    let (Some(book), Some(slug), Some(title)) = (positional.first(), positional.get(1), positional.get(2)) else {
        return Err(USAGE.to_owned());
    };
    if !is_slug(slug) {
        return Err("a chapter id is lower-case ASCII letters, digits and dashes".to_owned());
    }
    let part =
        part.ok_or_else(|| "`--part` says where the chapter reads, as in `3. Пространство вокруг`".to_owned())?;
    let (part_no, part_title) = parse_part(&part, "--part")?;
    let order = order.ok_or_else(|| "`--order` places the chapter inside its part".to_owned())?;
    let order = parse_int(&order, "--order", "--order")?;
    let dir = root.join(ROOT).join(book);
    if !dir.is_dir() {
        return Err(format!("{ROOT}/{book}: no such book"));
    }
    let path = dir.join(format!("{slug}.md"));
    if path.exists() {
        return Err(format!("{ROOT}/{book}/{slug}.md already exists"));
    }
    let mut text = String::new();
    let _ = writeln!(text, "---");
    let _ = writeln!(text, "order: {order}");
    let _ = writeln!(text, "part: {part_no}. {part_title}");
    let _ = writeln!(text, "title: {title}");
    let _ = writeln!(text, "status: draft");
    if files.is_empty() {
        let _ = writeln!(text, "files:");
    } else {
        let _ = writeln!(text, "files:");
        for file in &files {
            let _ = writeln!(text, "  - {file}");
        }
    }
    if requires.is_empty() {
        let _ = writeln!(text, "requires: []");
    } else {
        let _ = writeln!(text, "requires: [{}]", requires.join(", "));
    }
    let _ = writeln!(text, "---");
    let _ = writeln!(text);
    let _ = writeln!(text, "# {title}");
    let _ = writeln!(text);
    let _ = writeln!(text, "<!-- Что читатель делает в программе, что он видит и что из этого следует. -->");
    let _ = writeln!(text);
    fs::write(&path, text).map_err(|error| format!("{}: cannot be written: {error}", path.display()))?;
    println!("wiki: {} written; write it, then `cargo xtask wiki index` and `cargo xtask wiki check`", path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter(slug: &str, order: i64, part: i64, status: Status, requires: &[&str]) -> Chapter {
        Chapter {
            slug: slug.to_owned(),
            order,
            part_no: part,
            part_title: "Часть".to_owned(),
            title: slug.to_owned(),
            status,
            files: Vec::new(),
            requires: requires.iter().map(|slug| (*slug).to_owned()).collect(),
            tags: Vec::new(),
            body: String::new(),
            headings: Vec::new(),
        }
    }

    fn book(chapters: Vec<Chapter>) -> Book {
        Book { key: "dev".to_owned(), title: "Вики".to_owned(), lead: String::new(), chapters }
    }

    #[test]
    fn a_heading_becomes_an_ascii_anchor() {
        assert_eq!(slug("Ниша как измерение"), "nisha-kak-izmerenie");
        assert_eq!(slug("`Project::niche`"), "project-niche");
        assert_eq!(slug("3. Пространство"), "3-prostranstvo");
    }

    #[test]
    fn two_headings_with_one_title_get_two_anchors() {
        let mut seen = HashMap::new();
        assert_eq!(unique_slug("Шаг", &mut seen), "shag");
        assert_eq!(unique_slug("Шаг", &mut seen), "shag-2");
    }

    #[test]
    fn the_frontmatter_reads_a_value_a_list_and_a_block() {
        let text = "---\norder: 30\npart: 3. Мир\ntitle: \"Ниша\"\nstatus: draft\nfiles:\n  - crates/model/src/project/niche.rs\nrequires: [world]\n---\nbody\n";
        let (fields, body) = front_matter(text, "test").expect("the frontmatter parses");
        assert_eq!(body, "body\n");
        assert_eq!(required_one(&fields, "title", "test").expect("a title"), "Ниша");
        assert_eq!(
            parse_int(&required_one(&fields, "order", "test").expect("an order"), "order", "test").expect("a number"),
            30
        );
        assert_eq!(list(&fields, "files"), ["crates/model/src/project/niche.rs"]);
        assert_eq!(list(&fields, "requires"), ["world"]);
        let (number, title) = parse_part("3. Пространство вокруг", "test").expect("a part");
        assert_eq!((number, title.as_str()), (3, "Пространство вокруг"));
    }

    #[test]
    fn a_misspelled_frontmatter_key_is_refused() {
        let text = "---\norder: 1\npart: 1. Мир\ntitel: Ниша\nstatus: draft\n---\n";
        let (fields, _) = front_matter(text, "test").expect("the frontmatter parses");
        let refused = known_keys(&fields, &CHAPTER_KEYS, "test").expect_err("`titel` is not a key");
        assert!(refused.contains("titel"), "{refused}");
    }

    #[test]
    fn a_missing_frontmatter_is_a_sentence() {
        let refused = front_matter("# Prose first\n", "test").expect_err("no frontmatter");
        assert!(refused.contains("frontmatter"), "{refused}");
    }

    #[test]
    fn a_ready_chapter_that_stands_on_a_draft_is_a_violation() {
        let book =
            book(vec![chapter("intro", 10, 1, Status::Draft, &[]), chapter("niche", 20, 2, Status::Ready, &["intro"])]);
        let mut violations = Vec::new();
        let root = std::env::temp_dir();
        validate(&root, &book, &mut violations);
        assert!(
            violations.iter().any(|violation| violation.contains("stands on")),
            "the promise is checked: {violations:?}"
        );
    }

    #[test]
    fn two_chapters_cannot_read_at_one_order() {
        let book = book(vec![chapter("one", 10, 1, Status::Draft, &[]), chapter("two", 10, 2, Status::Draft, &[])]);
        let mut violations = Vec::new();
        validate(&std::env::temp_dir(), &book, &mut violations);
        assert!(violations.iter().any(|violation| violation.contains("both read at order 10")), "{violations:?}");
    }

    #[test]
    fn a_require_that_runs_in_a_circle_is_caught() {
        let book =
            book(vec![chapter("one", 10, 1, Status::Draft, &["two"]), chapter("two", 20, 1, Status::Draft, &["one"])]);
        let (from, to) = cycle(&book).expect("a circle");
        assert_eq!((from, to), (0, 0), "the path leaves `one` and comes back to it");
    }

    #[test]
    fn the_table_of_contents_keeps_the_reading_order_and_marks_a_draft() {
        let mut first = chapter("intro", 10, 1, Status::Ready, &[]);
        first.title = "Обзор".to_owned();
        let mut second = chapter("niche", 20, 2, Status::Draft, &[]);
        second.title = "Ниша".to_owned();
        second.part_no = 2;
        second.part_title = "Пространство".to_owned();
        let nav = nav_markdown(&book(vec![second, first]));
        assert!(nav.contains("1.1 [Обзор](intro.md) — готова"), "{nav}");
        assert!(nav.contains("2.1 [Ниша](niche.md) — черновик"), "{nav}");
    }

    #[test]
    fn a_link_to_a_chapter_becomes_a_link_to_its_page() {
        let html = render("see [the niche](niche-fill.md#nisha) and ![the scheme](img/flow.svg)\n");
        assert!(html.contains("href=\"niche-fill.html#nisha\""), "{html}");
        assert!(!html.contains("niche-fill.md"), "the page links to a page: {html}");
        assert!(html.contains("src=\"img/flow.svg\""), "a picture is not a chapter: {html}");
        assert_eq!(page_link("https://example.org/a.md"), "https://example.org/a.md", "an outside address stands");
        assert_eq!(page_link("#local"), "#local", "an anchor into this page stands");
    }

    #[test]
    fn a_heading_renders_with_its_anchor_and_a_copyable_link() {
        let html = render("## Ниша\n\ntext\n");
        assert!(html.contains("<h2 id=\"nisha\">"), "{html}");
        assert!(html.contains("href=\"#nisha\""), "{html}");
        assert!(!html.contains("<table>"), "a paragraph is a paragraph");
    }
}
