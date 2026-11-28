//! `k3`: K3-Mebel's documentation, searched from the command line.
//!
//! K3-Mebel is the program whose behaviour our domain follows, and its wiki answers questions the
//! tree cannot: what a groove is at a workshop, which of a panel's operations stores a tool, what an
//! end treatment's numbers mean. The corpus is the JSONL file the K3Wiki project writes (one page
//! per line: `title`, `url`, `text`), and it lives **outside** this repository: `AGENTS.md` §4.6
//! lets us study another program's behaviour and look, never to bundle its text, so the tool reads a
//! path and the tree commits citations, not pages.
//!
//! A few megabytes of text needs no vectors and no model: every search here is a substring walk over
//! the corpus, which answers in milliseconds and shows the passage the answer came from.

use std::path::{Path, PathBuf};

use state_contract::Global;

/// The name the K3Wiki project gives its cache, looked for beside the checkouts.
const CORPUS_NAME: &str = "k3_wiki_cache.jsonl";

/// How much text one passage shows on either side of the term.
const CONTEXT_CHARS: usize = 420;

/// How many passages one search prints before it asks for a narrower question.
const MAX_PASSAGES: usize = 8;

/// How far up from the checkout the corpus is looked for.
///
/// A stream worktree sits two folders below the primary one, and the K3Wiki project sits beside the
/// folder that holds them, so the walk reaches a sibling of the projects folder without a setting.
const SEARCH_DEPTH: usize = 6;

/// One page of the corpus.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Page {
    title: String,
    url: String,
    text: String,
}

/// Runs `cargo xtask k3`, which takes the corpus from `K3_WIKI_PATH` or from beside the checkouts.
pub fn run(global: &Global, args: &[String]) -> Result<(), String> {
    let (path, rest) = corpus_argument(global, args)?;
    let path = match path {
        Some(path) => path,
        None => find_corpus(&global.root).ok_or_else(missing_corpus)?,
    };
    let pages = read_pages(&path)?;
    if rest.iter().any(|word| word == "--titles") {
        let filter = rest.iter().find(|word| !word.starts_with("--")).map(|word| word.to_lowercase());
        print_titles(&pages, filter.as_deref(), &path);
        return Ok(());
    }
    if let Some(index) = rest.iter().position(|word| word == "--page") {
        let title = rest.get(index + 1).ok_or("`--page` needs the page's title")?.clone();
        return print_page(&pages, &title);
    }
    let terms: Vec<String> =
        rest.into_iter().filter(|word| !word.starts_with("--")).map(|word| word.to_lowercase()).collect();
    if terms.is_empty() {
        return Err("k3 needs the words to look for, `--titles` or `--page <title>`".to_owned());
    }
    print_passages(&pages, &terms, &path);
    Ok(())
}

/// The corpus path the caller named, and the words after it.
fn corpus_argument(_global: &Global, args: &[String]) -> Result<(Option<PathBuf>, Vec<String>), String> {
    let mut rest = Vec::new();
    let mut named: Option<PathBuf> = None;
    let mut index = 0;
    while let Some(word) = args.get(index) {
        if word == "--path" {
            let value = args.get(index + 1).ok_or("`--path` needs a file name")?;
            named = Some(PathBuf::from(value));
            index += 2;
            continue;
        }
        rest.push(word.clone());
        index += 1;
    }
    if let Some(path) = named {
        return Ok((Some(path), rest));
    }
    Ok((std::env::var_os("K3_WIKI_PATH").map(PathBuf::from), rest))
}

/// The sentence a missing corpus earns: the variable to set, and what the tool looked for.
fn missing_corpus() -> String {
    format!("k3: no `{CORPUS_NAME}` beside this checkout; point `K3_WIKI_PATH` at the corpus, or pass `--path <file>`")
}

/// The first corpus beside the checkout, up to [`SEARCH_DEPTH`] folders above it.
fn find_corpus(root: &Path) -> Option<PathBuf> {
    let mut base = Some(root);
    for _ in 0..=SEARCH_DEPTH {
        let folder = base?;
        for candidate in [folder.join(CORPUS_NAME), folder.join("k3Wiki").join(CORPUS_NAME)] {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        base = folder.parent();
    }
    None
}

/// Reads the corpus: one JSON object per line, the manifest line skipped.
fn read_pages(path: &Path) -> Result<Vec<Page>, String> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        format!(
            "k3: `{}` is not readable ({error}); point `K3_WIKI_PATH` or `--path` at the corpus `{CORPUS_NAME}`",
            path.display()
        )
    })?;
    let mut pages = Vec::new();
    for (line_number, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let value: serde_json::Value = serde_json::from_str(line)
            .map_err(|error| format!("k3: `{}` line {}: {error}", path.display(), line_number + 1))?;
        let Some(title) = value.get("title").and_then(|title| title.as_str()) else {
            continue;
        };
        pages.push(Page {
            title: title.to_owned(),
            url: value.get("url").and_then(|url| url.as_str()).unwrap_or_default().to_owned(),
            text: value.get("text").and_then(|text| text.as_str()).unwrap_or_default().to_owned(),
        });
    }
    if pages.is_empty() {
        return Err(format!("k3: `{}` carries no page", path.display()));
    }
    Ok(pages)
}

/// Prints the pages whose title holds `filter`, or every title when it is `None`.
fn print_titles(pages: &[Page], filter: Option<&str>, path: &Path) {
    let mut listed = 0;
    for page in pages {
        if filter.is_some_and(|filter| !page.title.to_lowercase().contains(filter)) {
            continue;
        }
        println!("{}", page.title);
        listed += 1;
    }
    println!("\n{} title(s) from `{}`", listed, path.display());
}

/// Prints one page, found by an exact title or by a prefix of it.
fn print_page(pages: &[Page], wanted: &str) -> Result<(), String> {
    let wanted = wanted.to_lowercase();
    let exact = pages.iter().find(|page| page.title.to_lowercase() == wanted);
    let matches: Vec<&Page> = match exact {
        Some(page) => vec![page],
        None => pages.iter().filter(|page| page.title.to_lowercase().contains(&wanted)).collect(),
    };
    let page = match matches.as_slice() {
        [only] => *only,
        [] => return Err(format!("k3: no page is called `{wanted}`")),
        several => {
            let titles: Vec<&str> = several.iter().take(12).map(|page| page.title.as_str()).collect();
            return Err(format!("k3: `{wanted}` names {} pages: {}", several.len(), titles.join(", ")));
        }
    };
    println!("{} · {}", page.title, page.url);
    println!();
    println!("{}", page.text);
    Ok(())
}

/// Prints the passages holding every term, in corpus order.
fn print_passages(pages: &[Page], terms: &[String], path: &Path) {
    let mut found = 0;
    let mut matched_pages = 0;
    for page in pages {
        let Some(at) = first_hit(page, terms) else {
            continue;
        };
        matched_pages += 1;
        if found >= MAX_PASSAGES {
            continue;
        }
        found += 1;
        println!("— {} · {}", page.title, page.url);
        println!("  {}", passage(&page.text, at));
        println!();
    }
    println!("{matched_pages} page(s) hold `{}`; {found} shown, from `{}`", terms.join(" "), path.display());
}

/// The byte offset of the earliest term occurrence, when the page holds every term.
///
/// The search runs on the page's own text, not on a lowered copy: a lowered string's offsets do not
/// belong to the original one, and a passage cut at a foreign offset splits a Cyrillic letter.
fn first_hit(page: &Page, terms: &[String]) -> Option<usize> {
    let mut earliest: Option<usize> = None;
    for term in terms {
        let at = find_ignoring_case(&page.text, term)?;
        earliest = Some(earliest.map_or(at, |earliest: usize| earliest.min(at)));
    }
    earliest
}

/// The first byte offset where `text` holds `needle`, comparing case without leaving `text`.
fn find_ignoring_case(text: &str, needle: &str) -> Option<usize> {
    let wanted: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    let first = *wanted.first()?;
    for (index, character) in text.char_indices() {
        // The gate keeps the window build off the letters the term cannot start with.
        if character.to_lowercase().next() != Some(first) {
            continue;
        }
        let window: Vec<char> = text[index..].chars().take(wanted.len()).flat_map(char::to_lowercase).collect();
        if window == wanted {
            return Some(index);
        }
    }
    None
}

/// The text around `at`, cut on character boundaries so Cyrillic never splits.
fn passage(text: &str, at: usize) -> String {
    let at = floor_char_boundary(text, at);
    let start = text[..at].char_indices().rev().nth(CONTEXT_CHARS).map_or(0, |(index, _)| index);
    let end = text[at..].char_indices().nth(CONTEXT_CHARS).map_or(text.len(), |(index, _)| at + index);
    let mut shown = String::new();
    if start > 0 {
        shown.push('…');
    }
    shown.push_str(text[start..end].trim());
    if end < text.len() {
        shown.push('…');
    }
    shown.replace('\n', " ")
}

/// The nearest character boundary at or below `at`, so a cut never lands inside a letter.
fn floor_char_boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while at > 0 && !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    const CORPUS: &str = r#"{"version": 5, "pages": 2}
{"title": "Торцевые обработки", "url": "https://example/end", "text": "Паз задаётся глубиной (d), шириной (w) и коэффициентом сдвига вдоль толщины панели."}
{"title": "Фрезеровка", "url": "https://example/mill", "text": "Фреза называется обязательно: её радиус и есть радиус скругления угла."}
"#;

    fn corpus() -> PathBuf {
        // A name per call, not per process: the tests run in parallel in one process.
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("z3l-k3-test-{}-{serial}.jsonl", std::process::id()));
        std::fs::write(&path, CORPUS).expect("a temporary corpus");
        path
    }

    #[test]
    fn the_corpus_is_read_and_its_manifest_line_is_skipped() {
        let pages = read_pages(&corpus()).expect("the corpus reads");
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].title, "Торцевые обработки");
        assert_eq!(pages[1].url, "https://example/mill");
    }

    #[test]
    fn a_search_needs_every_term_on_one_page() {
        let pages = read_pages(&corpus()).expect("the corpus reads");
        let both = vec!["паз".to_owned(), "ширин".to_owned()];
        assert!(first_hit(&pages[0], &both).is_some());
        let foreign = vec!["паз".to_owned(), "радиус".to_owned()];
        assert!(first_hit(&pages[0], &foreign).is_none(), "a term from another page does not match");
    }

    #[test]
    fn a_passage_is_cut_on_a_character_boundary() {
        let long = "Паз ".repeat(400);
        let middle = passage(&long, long.len() / 2);
        assert!(middle.starts_with('…') && middle.ends_with('…'), "{middle}");
        assert!(middle.contains("Паз"), "{middle}");
        // An offset inside a letter is snapped back, and the head of a page is not elided.
        let head = passage(&long, 3);
        assert!(head.starts_with("Паз"), "{head}");
        assert!(!head.starts_with('…'), "{head}");
    }

    #[test]
    fn a_missing_corpus_names_the_variable_that_points_at_one() {
        let error = read_pages(Path::new("/nowhere/k3_wiki_cache.jsonl")).expect_err("no corpus");
        assert!(error.contains("K3_WIKI_PATH"), "{error}");
        assert!(missing_corpus().contains("K3_WIKI_PATH"), "the walk says how to point at one");
    }

    #[test]
    fn a_page_is_found_by_a_prefix_of_its_title_and_an_unknown_one_is_a_sentence() {
        let pages = read_pages(&corpus()).expect("the corpus reads");
        assert!(print_page(&pages, "Торцевые").is_ok());
        let error = print_page(&pages, "нет такой").expect_err("no page");
        assert!(error.contains("no page"), "{error}");
    }
}
