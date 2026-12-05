//! The commit this binary is compiled from, for the line the log and `z3l --version` print (K6).
//!
//! `git describe --always --dirty --abbrev=8` answers with the nearest tag of a released tree and
//! with a short hash otherwise, which is the only identity a development build has: the workspace
//! version is `0.1.0` for every build until the owner calls one a release (ADR 0258), so the number
//! alone cannot tell two of them apart in a bug report.
//!
//! The answer is empty when git cannot give one — no repository, no git binary, a source tarball —
//! because a build without a stamp is still a build, and the line falls back to the version and the
//! file format. No `rerun-if-changed` is emitted, so cargo re-runs this script whenever a file of the
//! package changes, which is as fresh as the stamp can be without asking git on the frame path.

fn main() {
    // The value travels as one line of `cargo:rustc-env`, so anything that is not a word is dropped
    // rather than written into the environment the crate reads.
    println!("cargo:rustc-env=Z3L_COMMIT={}", commit());
}

/// The commit `git describe` names for this tree, or nothing when it cannot answer.
fn commit() -> String {
    let answer = std::process::Command::new("git")
        .args(["describe", "--always", "--dirty", "--abbrev=8"])
        .output()
        .ok()
        .filter(|output| output.status.success());
    let Some(stdout) = answer.map(|output| output.stdout) else { return String::new() };
    let Ok(text) = String::from_utf8(stdout) else { return String::new() };
    let text = text.trim().to_owned();
    if text.chars().all(|character| character.is_ascii_graphic()) { text } else { String::new() }
}
