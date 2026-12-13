//! What a folder of Basis documents becomes under this reader, as one page of numbers.
//!
//! The downloaded sets are the largest corpus the importer has — 6 810 hardware documents and
//! fragments — and a session needs to know what an import of them makes before it changes a rule:
//! how many documents frame, how many nodes each plans, and everything the plan leaves behind, by
//! the words it counts under. The samples are the owner's and gitignored (`local/basis/sets`), so
//! nothing here is a test: it reads the folder it is pointed at and says nothing on a machine
//! without it.
//!
//! ```text
//! cargo run -p import --example sets -- local/basis/sets
//! ```

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn collect(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, out);
        } else if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| matches!(extension.to_ascii_lowercase().as_str(), "fr3d" | "f3d"))
        {
            out.push(path);
        }
    }
}

fn main() {
    let root = std::env::args().nth(1).unwrap_or_else(|| "local/basis/sets".to_owned());
    let mut paths = Vec::new();
    collect(Path::new(&root), &mut paths);
    paths.sort();
    let mut planned = 0usize;
    let mut refused = Vec::new();
    let mut nodes = Vec::new();
    let mut empty = Vec::new();
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut sentences: BTreeMap<String, usize> = BTreeMap::new();
    let mut named_with_code = 0usize;
    let mut why_empty: BTreeMap<String, usize> = BTreeMap::new();
    for path in &paths {
        let Ok(bytes) = std::fs::read(path) else { continue };
        let plan = match import::basis::read(&bytes).and_then(|document| document.plan()) {
            Ok(plan) => plan,
            Err(error) => {
                refused.push(format!("{}: {error}", path.display()));
                continue;
            }
        };
        planned = planned.saturating_add(1);
        nodes.push(plan.nodes().len());
        for node in plan.nodes() {
            if node.name.as_deref().is_some_and(|name| name.contains('\r')) {
                named_with_code = named_with_code.saturating_add(1);
            }
        }
        for (name, count) in plan.kinds() {
            *kinds.entry(name.clone()).or_default() += *count;
        }
        for sentence in plan.refused() {
            let head = sentence.split(" `").next().unwrap_or(sentence).to_owned();
            *sentences.entry(head).or_default() += 1;
        }
        if plan.nodes().is_empty() {
            let head = plan.refused().first().map_or_else(
                || "no sentence".to_owned(),
                |sentence| sentence.split(" `").next().unwrap_or(sentence).to_owned(),
            );
            *why_empty.entry(head).or_default() += 1;
            let counted: Vec<String> = plan.kinds().iter().map(|(name, count)| format!("{name} × {count}")).collect();
            empty.push(format!("{}: {}; refused: {}", path.display(), counted.join(", "), plan.refused().join("; ")));
        }
    }
    nodes.sort_unstable();
    let total: usize = nodes.iter().sum();
    println!("files {}", paths.len());
    println!("planned {planned}, refused at the file level {}", refused.len());
    for line in refused.iter().take(10) {
        println!("  refused: {line}");
    }
    println!(
        "nodes: {total} in all, per file min {:?} median {:?} max {:?}; {} files plan none",
        nodes.first(),
        nodes.get(nodes.len() / 2),
        nodes.last(),
        empty.len()
    );
    println!("nodes whose name states an article code (`name\\rcode`): {named_with_code}");
    println!("files that plan no node, and what each says instead:");
    for line in empty.iter().filter(|line| line.contains("refused: ;") || line.ends_with("refused: ")).take(15) {
        println!("  {line}");
    }
    println!("why those files plan nothing:");
    let mut why_empty: Vec<(String, usize)> = why_empty.into_iter().collect();
    why_empty.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    for (head, count) in &why_empty {
        println!("  {count:>6} {head}");
    }
    println!("objects named and not created, by what they are:");
    let mut sentences: Vec<(String, usize)> = sentences.into_iter().collect();
    sentences.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    for (sentence, count) in &sentences {
        println!("  {count:>6} {sentence}");
    }
    println!("kinds left out, by count:");
    let mut kinds: Vec<(String, usize)> = kinds.into_iter().collect();
    kinds.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    for (name, count) in kinds.iter().take(24) {
        println!("  {count:>6} {name}");
    }
}
