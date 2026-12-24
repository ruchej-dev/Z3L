//! Which build is running: the version, the commit and the file format, in one line (K6).
//!
//! The version is the one the workspace carries — `0.1.0` for every development build until the owner
//! calls one a release (ADR 0258) — and the file format is the `schema_version` a scene must carry; a
//! file with another number is refused, before `1.0` by design (ADR 0096, `AGENTS.md` §4.5). Neither
//! names a binary: every development build calls itself `0.1.0` and reads format 38, so a bug report
//! with neither of them says which of those builds ran. The commit comes from `build.rs`, which asks
//! git at compile time and leaves the field empty when there is no repository to ask.
//!
//! The sentence is written in one place because it is printed in two — the shell's first log line and
//! `z3l --version` — and a report is those two lines read together.

/// The version the workspace carries: `0.1.0` until a build is called a release (ADR 0258).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The commit this binary was compiled from, as `git describe` names it, or empty when git could not
/// answer at compile time.
pub const COMMIT: &str = env!("Z3L_COMMIT");

/// The file format this build reads: the `schema_version` a scene must carry (ADR 0096).
pub const FORMAT: u32 = model::Project::CURRENT_SCHEMA_VERSION;

/// The line this build prints about itself: `Z3L 0.1.0 (5574772, file format 38)`.
pub fn line() -> String {
    describe(VERSION, COMMIT, FORMAT)
}

/// The short form the window shows: `0.1.0 (5574772)`, or `0.1.0` when git could not stamp a commit.
pub fn short() -> String {
    describe_short(VERSION, COMMIT)
}

/// The short sentence for the numbers a caller names, so a test holds its shape without a repository.
fn describe_short(version: &str, commit: &str) -> String {
    if commit.is_empty() { version.to_owned() } else { format!("{version} ({commit})") }
}

/// The same sentence for the numbers a caller names, so a test holds its shape without a repository.
fn describe(version: &str, commit: &str, format: u32) -> String {
    let name = ui::theme::PRODUCT_NAME;
    if commit.is_empty() {
        format!("{name} {version} (file format {format})")
    } else {
        format!("{name} {version} ({commit}, file format {format})")
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn the_line_names_the_version_the_commit_and_the_format() {
        let expected = format!("{} 0.1.0 (5574772, file format 38)", ui::theme::PRODUCT_NAME);
        assert_eq!(describe("0.1.0", "5574772", 38), expected, "the commit tells two builds apart");
        let without = format!("{} 0.1.0 (file format 38)", ui::theme::PRODUCT_NAME);
        assert_eq!(describe("0.1.0", "", 38), without, "a build without git still names version and format");
    }

    #[test]
    fn the_short_form_keeps_the_version_and_the_dirty_commit() {
        assert_eq!(describe_short("0.1.0", "5574772"), "0.1.0 (5574772)", "the short marker names version and commit");
        assert_eq!(describe_short("0.1.0", "5574772-dirty"), "0.1.0 (5574772-dirty)", "dirty stays in the marker");
        assert_eq!(describe_short("0.1.0", ""), "0.1.0", "a build without git still names the version");
    }

    #[test]
    fn this_build_prints_its_own_numbers() {
        let line = line();
        assert!(line.starts_with(ui::theme::PRODUCT_NAME), "the line leads with the product name: {line}");
        assert!(line.contains(VERSION), "the workspace version is in it: {line}");
        assert!(line.contains(&FORMAT.to_string()), "and the format this build reads: {line}");
        let short = short();
        assert!(short.starts_with(VERSION), "the short marker names the version: {short}");
        if !COMMIT.is_empty() {
            assert!(line.contains(COMMIT), "the commit is in the full line: {line}");
            assert!(short.contains(COMMIT), "and in the short marker: {short}");
        }
        assert!(line.chars().all(|character| !character.is_control()), "one printable line: {line}");
        assert!(
            !COMMIT.contains(char::is_whitespace),
            "a commit is one word: `build.rs` drops anything else, so a space means the filter broke: {COMMIT:?}"
        );
    }
}
