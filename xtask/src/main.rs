//! Z3L workspace tasks.
//!
//! Usage: `cargo xtask <layers|ui-rules|wiki|skills|plan|status|task|next|dashboard|ci|k3>`
//!
//! The crate rules below are the source of truth for architectural layering.
//! They mirror `PROJECT.md`; a new crate must be registered in both places in
//! the same change.

#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use state_contract::{Command as PlanCommand, Config, Global};

mod inventory;
mod k3;
mod kb;
mod skills;
mod ui_rules;
mod wiki;

/// Dependencies that the domain side of the workspace must never pull in.
const UI_GPU_DEPS: &[&str] = &["egui", "eframe", "egui-wgpu", "wgpu", "winit"];

/// Crates that may only be reached through a dev-dependency.
const DEV_ONLY: &[&str] = &["testkit"];

/// The third-party geometry kernel is an implementation detail of its adapter.
const TRUCK_PREFIX: &str = "truck-";
const TRUCK_ADAPTER: &str = "kernel-truck";

/// The third-party collision engine is an implementation detail of its adapter, exactly as the
/// geometry kernel is (ADR 0001, ADR 0179).
const PARRY_PREFIX: &str = "parry";
const CONTACT_ADAPTER: &str = "contact-parry";

/// Crates that only the composition root may wire in as normal dependencies.
const COMPOSITION_ONLY: &[&str] = &[TRUCK_ADAPTER, CONTACT_ADAPTER];

/// The protocol adapter is the one home of the MCP crate and of the runtime it needs, exactly as the
/// adapters above own their third-party engines (ADR 0186).
const MCP_CRATE: &str = "mcp";
const PROTOCOL_PREFIXES: &[&str] = &["rmcp", "tokio"];

/// Crates that compile or vendor C/C++ sources. OS bindings that only load a
/// platform library through Rust FFI are not listed here: the rule is about
/// native code shipped and built with Z3L, not about the operating system.
const C_VENDORING_CRATES: &[&str] =
    &["bindgen", "bzip2-sys", "cmake", "libz-sys", "lzma-sys", "vtkio", "xz2", "zstd-sys"];

/// The one crate the C-vendoring rule allows, and the feature that would make it a real breach.
///
/// `openssl-sys` binds the operating system's OpenSSL, which Linux needs for the assistant's
/// transport, and it is allowed while — and only while — the resolved graph leaves `vendored` off:
/// that feature builds OpenSSL from C sources shipped inside the crate, which is exactly what the
/// rule forbids (ADR 0189, `AGENTS.md` §2). The proof is the resolved feature set and not a comment
/// in a manifest, so a workspace that turns it on fails the gate (see
/// [`counted_exception_violations`]).
const COUNTED_EXCEPTION: &str = "openssl-sys";

/// The feature that turns the counted exception into a breach of the rule.
const COUNTED_EXCEPTION_VENDORED: &str = "vendored";

/// The gate, in order. Each step must pass before the next one starts.
/// `layers` is not a cargo command and runs in-process after these.
///
/// `--lib --tests` leaves doctests out on purpose: a doctest target links a crate's whole
/// dependency graph to run an example, and the workspace's doc comments are `text` blocks and
/// numbers — 21 crates have no Rust example at all and one, `state-contract`, has the example in its
/// `lib.rs`. That one has the `doc` step, so a crate that gains a Rust doctest names itself there.
const CI_STEPS: &[(&str, &[&str])] = &[
    ("fmt", &["fmt", "--all", "--check"]),
    ("clippy", &["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"]),
    ("test", &["test", "--workspace", "--lib", "--tests"]),
    ("doc", &["test", "-p", "state-contract", "--doc"]),
];

/// The shared inter-process lock file that serializes whole `cargo xtask ci` runs (I10).
///
/// It is separate from the GPU lock `testkit`/the shell use: a `ci` run spawns test processes that
/// themselves take the GPU lock, and sharing one file would deadlock the gate against its own tests.
const CI_LOCK_FILE: &str = "z3l-ci.lock";

/// One workspace crate: its layer and the dependencies it must never have.
///
/// A crate may depend only on crates in lower layers; `forbidden` covers edges
/// that the layer rule cannot express: external crates, and lower-layer crates
/// that are still the wrong dependency.
struct CrateRule {
    name: &'static str,
    layer: u8,
    forbidden: &'static [&'static str],
}

/// The crate map. Keep in sync with `PROJECT.md` › Crate map.
const CRATES: &[CrateRule] = &[
    CrateRule { name: "text", layer: 0, forbidden: UI_GPU_DEPS },
    CrateRule { name: "units", layer: 0, forbidden: UI_GPU_DEPS },
    CrateRule { name: "geom", layer: 0, forbidden: UI_GPU_DEPS },
    // The geometry port. It must not know the third-party engine: the global
    // `TRUCK_PREFIX` rule below keeps truck out of every crate but the adapter.
    CrateRule { name: "kernel", layer: 1, forbidden: UI_GPU_DEPS },
    CrateRule { name: "model", layer: 1, forbidden: UI_GPU_DEPS },
    CrateRule { name: "catalog", layer: 2, forbidden: UI_GPU_DEPS },
    // The render's own material base, beside the catalogue: a portable file and its pictures that
    // a renderer can carry into another project (Y8). It knows no document and no scene.
    CrateRule { name: "materials", layer: 2, forbidden: UI_GPU_DEPS },
    // The only crate allowed to depend on truck.
    CrateRule { name: TRUCK_ADAPTER, layer: 2, forbidden: UI_GPU_DEPS },
    // The only crate allowed to depend on parry: the contact port's implementation (ADR 0179).
    CrateRule { name: CONTACT_ADAPTER, layer: 2, forbidden: UI_GPU_DEPS },
    CrateRule { name: "param", layer: 2, forbidden: UI_GPU_DEPS },
    CrateRule { name: "project", layer: 2, forbidden: UI_GPU_DEPS },
    CrateRule { name: "export", layer: 3, forbidden: UI_GPU_DEPS },
    // The model reader beside the exporter: a foreign file becomes a `model::Mesh` and never a
    // document, a kernel body or a window (H1).
    CrateRule { name: "import", layer: 3, forbidden: UI_GPU_DEPS },
    CrateRule { name: "mesh", layer: 3, forbidden: UI_GPU_DEPS },
    CrateRule { name: "scene", layer: 4, forbidden: UI_GPU_DEPS },
    // The final render borrows the shell's device and draws the frame the viewport shows. It sits
    // beside `render` rather than above it: the tracer owns its own pipelines, and a sibling edge
    // is what the layer rule refuses.
    CrateRule { name: "final", layer: 5, forbidden: &["egui", "eframe", "egui-wgpu", "winit", "model"] },
    // The renderer draws the scene; it must stay egui-free (the app owns the
    // paint callback) and must not reach into the document.
    CrateRule { name: "render", layer: 5, forbidden: &["egui", "eframe", "egui-wgpu", "winit", "model"] },
    CrateRule { name: "engine", layer: 6, forbidden: UI_GPU_DEPS },
    // The UI owns egui but never the GPU: the shell wires the renderer in.
    CrateRule { name: "ui", layer: 7, forbidden: &["wgpu", "egui-wgpu", "winit"] },
    // The MCP server sits beside the UI and reaches the document only through the engine. It is the
    // one crate allowed to depend on the protocol and its runtime (ADR 0186), and it is forbidden the
    // interface and the GPU the way the engine is.
    CrateRule { name: MCP_CRATE, layer: 7, forbidden: UI_GPU_DEPS },
    // The native shell is the composition root; layers alone constrain it.
    CrateRule { name: "app", layer: 8, forbidden: &[] },
    // Development-only helpers may use anything; product crates may only reach
    // them through a dev-dependency (see `DEV_ONLY`).
    CrateRule { name: "testkit", layer: 9, forbidden: &[] },
    // The plan gate is a generic tool: at L0 it can depend on no product crate
    // at all, which is exactly the rule the extracted crate must keep.
    CrateRule { name: "state-contract", layer: 0, forbidden: UI_GPU_DEPS },
];

/// The workspace root of the checkout the command runs in: the nearest directory above the working
/// directory that holds both `plan/STATUS.md` and `Cargo.toml`.
///
/// It is resolved when the command runs, never baked in when the tool is built. Two checkouts often
/// share one build directory, and a tool built in the primary checkout that then writes the primary's
/// plan from a stream worktree is exactly the dependency a worktree must not have (`plan/`'s one
/// writer is a rule about *who* writes, not about where the binary was compiled, AGENTS §6.2).
fn workspace_root() -> PathBuf {
    let start = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    root_of(&start).unwrap_or(start)
}

/// The root a directory belongs to, or `None` when no directory above it is one.
///
/// The marker is a plan *and* a manifest: a `plan/` alone is some project's copy of the tool, and a
/// `Cargo.toml` alone is a crate inside this one.
fn root_of(from: &Path) -> Option<PathBuf> {
    from.ancestors()
        .find(|candidate| candidate.join("plan/STATUS.md").is_file() && candidate.join("Cargo.toml").is_file())
        .map(Path::to_path_buf)
}

fn check_layers(root: &Path) -> Result<usize, Vec<String>> {
    let metadata = cargo_metadata(root).map_err(|error| vec![error])?;
    let packages = array(&metadata, "packages").map_err(|error| vec![error])?;
    let (checked, mut violations) = collect_violations(CRATES, packages).map_err(|error| vec![error])?;
    // The two vendoring rules read the whole graph, dependencies included: a workspace member is
    // never one of those crates, so asking the members alone would be a check that cannot fail.
    let graph = cargo_graph(root).map_err(|error| vec![error])?;
    let graph_packages = array(&graph, "packages").map_err(|error| vec![error])?;
    violations.extend(c_vendoring_violations(graph_packages));
    violations.extend(counted_exception_violations(&graph).map_err(|error| vec![error])?);
    violations.extend(shadow_violations(packages).map_err(|error| vec![error])?);

    if violations.is_empty() { Ok(checked) } else { Err(violations) }
}

/// Rejects dependencies that build or ship native C/C++ code.
fn c_vendoring_violations(packages: &[serde_json::Value]) -> Vec<String> {
    packages
        .iter()
        .filter_map(|package| {
            let name = package.get("name")?.as_str()?;
            C_VENDORING_CRATES
                .contains(&name)
                .then(|| format!("`{name}` compiles or vendors C/C++ code; Z3L dependencies must be pure Rust"))
        })
        .collect()
}

/// Rejects the counted exception when the graph turns on the feature that rebuilds it from C.
///
/// [`COUNTED_EXCEPTION`] passes the rule while the resolver leaves `vendored` off, and the resolved
/// feature set is the only proof of that: `cargo metadata` reports the features cargo will actually
/// build, so a dependency that asked for the vendored build fails the gate with the sentence that
/// names the feature to turn off (ADR 0189).
fn counted_exception_violations(graph: &serde_json::Value) -> Result<Vec<String>, String> {
    let resolve = graph
        .get("resolve")
        .filter(|value| !value.is_null())
        .ok_or("`cargo metadata` resolved no graph, so the C-vendoring exception cannot be checked")?;
    let mut violations = Vec::new();
    for node in array(resolve, "nodes")? {
        let id = string(node, "id")?;
        if package_name(id) != COUNTED_EXCEPTION {
            continue;
        }
        let enabled = node.get("features").and_then(serde_json::Value::as_array).is_some_and(|features| {
            features.iter().any(|feature| feature.as_str() == Some(COUNTED_EXCEPTION_VENDORED))
        });
        if enabled {
            violations.push(format!(
                "`{COUNTED_EXCEPTION}` is the one counted exception to the C-vendoring rule, and the resolved \
                 graph enables its `{COUNTED_EXCEPTION_VENDORED}` feature: it would build OpenSSL from the C \
                 sources inside the crate. Turn that feature off, or the tree no longer builds pure Rust \
                 (ADR 0189)"
            ));
        }
    }
    Ok(violations)
}

/// The package name of a resolved id, which reads `registry+https://…#name@version`.
fn package_name(id: &str) -> &str {
    let after_hash = id.rsplit('#').next().unwrap_or(id);
    after_hash.split('@').next().unwrap_or(after_hash)
}

/// Rejects a crate whose module name hides a crate it depends on.
///
/// Crate names carry no prefix (ADR 0135), so a name can collide with a module: a crate that
/// declares `mod scene;` and depends on the crate `scene` loses the crate. Inside it, `scene::…`
/// resolves to the module, and the compiler reports `E0425` at a line that does not name the cause
/// (`plan/rename.md` §6). The hazard is live only for a name at the declaring crate's own layer or
/// below, because a crate may depend on nothing above it — `model`'s `mod mesh;` and `mod project;`
/// are safe for exactly that reason. A prefix would move the collision to a less likely name instead
/// of removing it, so the gate names it and the crates keep their bare names.
fn shadow_violations(packages: &[serde_json::Value]) -> Result<Vec<String>, String> {
    let mut violations = Vec::new();
    for package in packages {
        let name = string(package, "name")?;
        let dependencies: BTreeSet<String> = array(package, "dependencies")?
            .iter()
            .filter(|dependency| dependency.get("kind").and_then(serde_json::Value::as_str) != Some("build"))
            .filter_map(|dependency| {
                // The name a `use` sees is the rename when there is one, the package name otherwise;
                // `cargo metadata` writes `"rename": null` for a dependency without one.
                dependency
                    .get("rename")
                    .and_then(serde_json::Value::as_str)
                    .or_else(|| dependency.get("name").and_then(serde_json::Value::as_str))
            })
            .map(str::to_owned)
            .collect();
        if dependencies.is_empty() {
            continue;
        }
        let manifest = Path::new(string(package, "manifest_path")?);
        let Some(directory) = manifest.parent() else { continue };
        for module in shadowed(&declared_modules(directory)?, &dependencies) {
            violations.push(format!(
                "`{name}` declares `mod {module};` and depends on the crate `{module}`: `{module}::…` resolves \
                 to the module, not to the crate. Rename the module (`mod {module}_value;`) or write the \
                 crate path as `::{module}::…`"
            ));
        }
    }
    Ok(violations)
}

/// The modules a crate declares, read from its crate root — `src/lib.rs` or `src/main.rs` — with
/// `syn`, so a `mod` in a comment is not a module and an inline `mod x { … }` is one.
fn declared_modules(directory: &Path) -> Result<BTreeSet<String>, String> {
    let mut modules = BTreeSet::new();
    for root in ["src/lib.rs", "src/main.rs"] {
        let path = directory.join(root);
        let Ok(source) = std::fs::read_to_string(&path) else { continue };
        let names = module_names(&source).map_err(|error| format!("cannot parse `{}`: {error}", path.display()))?;
        modules.extend(names);
    }
    Ok(modules)
}

/// Every name a crate root declares as a module, inline or external.
fn module_names(source: &str) -> syn::Result<BTreeSet<String>> {
    let file = syn::parse_file(source)?;
    let names = file
        .items
        .iter()
        .filter_map(|item| match item {
            syn::Item::Mod(module) => Some(module.ident.to_string()),
            _ => None,
        })
        .collect();
    Ok(names)
}

/// The declared modules that collide with a crate the package depends on.
fn shadowed(modules: &BTreeSet<String>, dependencies: &BTreeSet<String>) -> Vec<String> {
    modules.intersection(dependencies).cloned().collect()
}

/// Checks every workspace package against the crate rules.
///
/// Returns the number of crates that were checked and every violation found.
fn collect_violations(rules: &[CrateRule], packages: &[serde_json::Value]) -> Result<(usize, Vec<String>), String> {
    let layers: BTreeMap<&str, u8> = rules.iter().map(|rule| (rule.name, rule.layer)).collect();
    let mut checked = 0usize;
    let mut violations = Vec::new();

    for package in packages {
        let name = string(package, "name")?;

        let Some(rule) = rules.iter().find(|rule| rule.name == name) else {
            // The task runner itself is not part of the product layering.
            if name != "xtask" {
                violations.push(format!(
                    "`{name}` is not registered in the crate rules (`xtask/src/main.rs`); add it there and to `PROJECT.md`"
                ));
            }
            continue;
        };
        checked += 1;

        for dependency in array(package, "dependencies")? {
            let dependency_name = string(dependency, "name")?;
            let kind = dependency.get("kind").and_then(serde_json::Value::as_str);

            if DEV_ONLY.contains(&dependency_name) {
                if kind != Some("dev") {
                    violations.push(format!(
                        "`{dependency_name}` is development-only and must not be a {} dependency of `{name}`",
                        kind.unwrap_or("normal")
                    ));
                }
                continue;
            }

            // The third-party geometry engine is a detail of its adapter. No other
            // crate — not even in tests — may reach it directly.
            if dependency_name.starts_with(TRUCK_PREFIX) && name != TRUCK_ADAPTER {
                violations.push(format!(
                    "`{name}` must not depend on `{dependency_name}`: only `{TRUCK_ADAPTER}` may use the geometry engine"
                ));
            }

            if dependency_name.starts_with(PARRY_PREFIX) && name != CONTACT_ADAPTER {
                violations.push(format!(
                    "`{name}` must not depend on `{dependency_name}`: only `{CONTACT_ADAPTER}` may use the collision engine"
                ));
            }

            // The protocol and its runtime are a detail of the crate that serves the tools. No other
            // crate — not even in tests — may reach them: `engine` and the shell stay synchronous
            // (ADR 0186).
            if PROTOCOL_PREFIXES.iter().any(|prefix| dependency_name.starts_with(prefix)) && name != MCP_CRATE {
                violations.push(format!(
                    "`{name}` must not depend on `{dependency_name}`: only `{MCP_CRATE}` may use the MCP protocol and its runtime"
                ));
            }

            // The adapter is composed once, in the native shell; other crates may use it only
            // from tests as a real-kernel fixture.
            if COMPOSITION_ONLY.contains(&dependency_name) && name != "app" && kind != Some("dev") {
                violations.push(format!(
                    "`{name}` must not depend on `{dependency_name}`: only the app composes the kernel adapter"
                ));
            }

            // Dev- and build-dependencies may point anywhere else: they do not ship.
            if matches!(kind, Some("dev" | "build")) {
                continue;
            }

            if let Some(&dependency_layer) = layers.get(dependency_name)
                && dependency_layer >= rule.layer
            {
                violations.push(format!(
                    "`{name}` (L{}) depends on `{dependency_name}` (L{dependency_layer}): \
                     a crate may only depend on lower layers",
                    rule.layer
                ));
            }

            if rule.forbidden.contains(&dependency_name) {
                violations.push(format!(
                    "`{name}` must not depend on `{dependency_name}` \
                     (see `PROJECT.md` › Crate map and `AGENTS.md` §3)"
                ));
            }
        }
    }

    Ok((checked, violations))
}

fn cargo_metadata(root: &Path) -> Result<serde_json::Value, String> {
    metadata(root, &["--no-deps"])
}

/// The whole dependency graph, dependencies included, with the features cargo resolved for each.
///
/// [`cargo_metadata`] answers about the workspace members alone, which is what the layer and module
/// rules need; the C-vendoring rules read this one, because the crates they name are never members.
fn cargo_graph(root: &Path) -> Result<serde_json::Value, String> {
    metadata(root, &[])
}

/// `cargo metadata` with `extra` arguments, as one parsed value.
fn metadata(root: &Path, extra: &[&str]) -> Result<serde_json::Value, String> {
    let manifest_path = root.join("Cargo.toml");
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--format-version=1", "--manifest-path"])
        .arg(&manifest_path)
        .args(extra)
        .output()
        .map_err(|error| format!("cannot run `cargo metadata`: {error}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("`cargo metadata` failed:\n{stderr}"));
    }

    serde_json::from_slice(&output.stdout).map_err(|error| format!("cannot parse `cargo metadata` output: {error}"))
}

fn array<'a>(value: &'a serde_json::Value, key: &str) -> Result<&'a Vec<serde_json::Value>, String> {
    value.get(key).and_then(serde_json::Value::as_array).ok_or_else(|| format!("`cargo metadata` has no `{key}` array"))
}

fn string<'a>(value: &'a serde_json::Value, key: &str) -> Result<&'a str, String> {
    value
        .get(key)
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| format!("`cargo metadata` field `{key}` is not a string"))
}

/// The commands Z3L adds to the plan tool: its layer rules and the whole gate.
///
/// Everything else — `plan`, `status`, `task`, `next`, `dashboard`, `docs`, `state` — comes from
/// `state-contract`, so this file holds the product's rules and no plan logic at all.
static HOST: &[PlanCommand] = &[
    PlanCommand {
        name: "layers",
        usage: "layers",
        summary: "check crate rules: layering, forbidden/dev-only dependencies and no C/C++ sources",
        run: |global, _, _| run_layers(global),
    },
    PlanCommand {
        name: "ui-rules",
        usage: "ui-rules",
        summary: "check that the interface takes its colours from the theme and draws each overlay host in the module that owns it",
        run: |global, _, _| run_ui_rules(global),
    },
    PlanCommand {
        name: "wiki",
        usage: "wiki <check|build|index|new> …",
        summary: "check the developer and user books, or build the developer book into target/wiki as HTML",
        run: |global, _, args| wiki::run(global, args),
    },
    PlanCommand {
        name: "skills",
        usage: "skills",
        summary: "check that the skills and prompts name existing paths and commands and carry loadable frontmatter",
        run: |global, _, _| run_skills(global),
    },
    PlanCommand {
        name: "kb",
        usage: "kb <query…> | kb --write | kb --check",
        summary: "search or regenerate the generated project knowledge index over commands, classes, map rows, decisions, domain chapters and skills",
        run: |global, _, args| kb::run(global, args),
    },
    PlanCommand {
        name: "ci",
        usage: "ci",
        summary: "run the whole gate: fmt, clippy, tests, layers, ui-rules, plan, kb, docs, wiki, skills",
        run: |global, config, _| run_ci(global, config),
    },
    PlanCommand {
        name: "k3",
        usage: "k3 <words…> | k3 --titles [word] | k3 --page <title>",
        summary: "search K3-Mebel's documentation, the prior art of our domain, from a corpus outside the tree",
        run: |global, _, args| k3::run(global, args),
    },
];

/// The names of the commands this binary adds to the plan tool, in help order.
fn host_commands() -> Vec<&'static str> {
    HOST.iter().map(|command| command.name).collect()
}

fn main() {
    let config = Config { runner: "cargo xtask".to_owned(), name: "xtask".to_owned(), ..Config::default() };
    std::process::exit(state_contract::cli::run_main(&workspace_root(), HOST, config));
}

/// `layers`: the crate rules, printed the way the gate prints a plan failure.
fn run_layers(global: &Global) -> Result<(), String> {
    match check_layers(&global.root) {
        Ok(checked) => {
            println!("layers: {checked} crates checked");
            println!("layers: ok");
            Ok(())
        }
        Err(violations) => {
            for violation in &violations {
                eprintln!("error: {violation}");
            }
            Err(format!("layers: FAILED ({} violation(s))", violations.len()))
        }
    }
}

/// `ui-rules`: the colour, host and capability-inventory rules, read from the tree's own sources.
fn run_ui_rules(global: &Global) -> Result<(), String> {
    match ui_rules::check(&global.root) {
        Ok(count) => {
            println!("ui-rules: {count} files checked");
            println!("ui-rules: ok");
            Ok(())
        }
        Err(violations) => {
            for violation in &violations {
                eprintln!("error: {violation}");
            }
            Err(format!("ui-rules: FAILED ({} violation(s))", violations.len()))
        }
    }
}

/// `skills`: the skills, their references and the prompts, against the tree they describe.
fn run_skills(global: &Global) -> Result<(), String> {
    match skills::check(&global.root, &host_commands()) {
        Ok(count) => {
            println!("skills: {count} files checked");
            println!("skills: ok");
            Ok(())
        }
        Err(violations) => {
            for violation in &violations {
                eprintln!("error: {violation}");
            }
            Err(format!("skills: FAILED ({} violation(s))", violations.len()))
        }
    }
}

/// `kb --check`: the generated knowledge index covers every command, class row, map row, decision,
/// domain section and skill in the tree.
fn run_kb(global: &Global) -> Result<(), String> {
    match kb::check(&global.root) {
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
    }
}

/// Acquires an exclusive process-lifetime lock on `path`, reporting contention before blocking.
///
/// The returned [`File`](std::fs::File) owns the lock: dropping it on return or unwind, or the
/// process exiting, releases the operating-system lock, so a panic cannot strand the gate. The file
/// is opened read/write because Windows locking requires it.
fn acquire_lock_file(path: &Path, label: &str) -> Result<std::fs::File, String> {
    use std::fs::{OpenOptions, TryLockError};

    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .map_err(|error| format!("{label}: cannot open lock file {}: {error}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => {
            println!("{label}: waiting for another process to release {}", path.display());
            file.lock().map_err(|error| format!("{label}: cannot lock {}: {error}", path.display()))?;
            println!("{label}: acquired {}", path.display());
            Ok(file)
        }
        Err(TryLockError::Error(error)) => Err(format!("{label}: cannot lock {}: {error}", path.display())),
    }
}

/// Takes the shared `cargo xtask ci` lock for the whole gate run.
fn acquire_ci_lock() -> Result<std::fs::File, String> {
    acquire_lock_file(&std::env::temp_dir().join(CI_LOCK_FILE), "ci")
}

/// `ci`: the cargo steps, then the checks that are not cargo commands.
fn run_ci(global: &Global, config: &Config) -> Result<(), String> {
    let _ci_lock = acquire_ci_lock()?;
    for (name, args) in CI_STEPS {
        println!("ci: {name}");
        let status = Command::new(env!("CARGO"))
            .args(*args)
            .current_dir(&global.root)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .status()
            .map_err(|error| format!("ci: FAILED at {name}: cannot run cargo: {error}"))?;
        if !status.success() {
            return Err(format!("ci: FAILED at {name}"));
        }
    }
    run_layers(global)?;
    run_ui_rules(global)?;
    match state_contract::check(&global.root) {
        Ok(summary) => {
            println!("plan: {} tasks, state {}", summary.tasks.len(), summary.state.status);
            println!("plan: ok");
        }
        Err(violations) => {
            for violation in &violations {
                eprintln!("error: {violation}");
            }
            return Err(format!("plan: FAILED ({} violation(s))", violations.len()));
        }
    }
    run_kb(global)?;
    state_contract::cli::run_docs(global, config).map_err(|message| format!("docs: FAILED: {message}"))?;
    wiki::run(global, &["check".to_owned()])?;
    run_skills(global)?;
    println!("ci: ok");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_root_is_the_checkout_the_command_runs_in_and_not_the_one_it_was_built_in() {
        // A worktree that shares a build directory with the primary checkout must still write its own
        // plan: the root is the nearest directory above the working one that holds a plan and a
        // manifest, and never the path the binary was compiled at.
        let base = std::env::temp_dir().join(format!("z3l-root-{}", std::process::id()));
        let root = base.join("checkout");
        let nested = root.join("crates").join("ui").join("src");
        std::fs::create_dir_all(&nested).expect("a temporary checkout");
        std::fs::create_dir_all(root.join("plan")).expect("its plan");
        std::fs::write(root.join("plan").join("STATUS.md"), "STATE: idle\n").expect("its state");
        std::fs::write(root.join("Cargo.toml"), "[workspace]\n").expect("its manifest");
        assert_eq!(root_of(&nested).as_deref(), Some(root.as_path()), "a crate's directory belongs to its checkout");
        assert_eq!(root_of(&root).as_deref(), Some(root.as_path()), "the root belongs to itself");
        // A `plan/` without a manifest is some other project's copy, and a manifest without a plan is
        // a crate inside this one: neither answers the question.
        let half = base.join("half");
        std::fs::create_dir_all(half.join("plan")).expect("a plan alone");
        std::fs::write(half.join("plan").join("STATUS.md"), "STATE: idle\n").expect("a state");
        assert_eq!(root_of(&half), None, "a plan without a manifest is not a root");
        std::fs::remove_dir_all(&base).expect("the temporary checkout goes");
    }

    #[test]
    fn a_module_that_shadows_a_dependency_is_a_violation() {
        let modules = module_names("mod mesh;\nmod project;\n\nfn f() {}").expect("a crate root parses");
        let dependencies: BTreeSet<String> = ["mesh".to_owned()].into_iter().collect();
        assert_eq!(shadowed(&modules, &dependencies), ["mesh"], "the module hides the crate: {modules:?}");
    }

    #[test]
    fn a_module_named_only_in_a_comment_is_not_a_module() {
        let modules = module_names("// mod fake;\n/* mod also_fake; */\nmod real;").expect("a crate root parses");
        assert!(modules.contains("real"));
        assert!(!modules.contains("fake"), "a line comment is not a module: {modules:?}");
        assert!(!modules.contains("also_fake"), "a block comment is not a module: {modules:?}");
    }
    use serde_json::json;

    fn package(name: &str, dependencies: &[(&str, Option<&str>)]) -> serde_json::Value {
        let dependencies: Vec<serde_json::Value> =
            dependencies.iter().map(|(name, kind)| json!({ "name": name, "kind": kind })).collect();
        json!({ "name": name, "dependencies": dependencies })
    }

    fn collect(packages: &[serde_json::Value]) -> Vec<String> {
        let (_, violations) = collect_violations(CRATES, packages).expect("synthetic metadata is valid");
        violations
    }

    #[test]
    fn the_skill_check_is_a_command_of_the_tool() {
        assert!(host_commands().contains(&"skills"), "`cargo xtask skills` must be dispatchable on its own");
        assert!(host_commands().contains(&"layers"));
        assert!(host_commands().contains(&"ui-rules"), "`cargo xtask ui-rules` must run on its own");
    }

    #[test]
    fn the_gate_keeps_every_step() {
        let names: Vec<&str> = CI_STEPS.iter().map(|(name, _)| *name).collect();
        assert_eq!(names, ["fmt", "clippy", "test", "doc"]);
        assert!(CI_STEPS[1].1.ends_with(&["-D", "warnings"]));
        // The test step runs the libraries and the binaries and no doctest target, and the one crate
        // with a Rust example is the next step, so no example goes unchecked and no empty target is
        // linked.
        assert!(CI_STEPS[2].1.contains(&"--tests"), "the gate runs every test target");
        assert!(!CI_STEPS[2].1.contains(&"--doc"), "the gate does not link a doctest target per crate");
        assert_eq!(CI_STEPS[3].1, ["test", "-p", "state-contract", "--doc"]);
    }

    #[test]
    fn fmt_is_checked_not_rewritten() {
        assert!(CI_STEPS[0].1.contains(&"--check"));
    }

    #[test]
    fn renderer_must_not_depend_on_egui() {
        let violations = collect(&[package("render", &[("egui", None), ("wgpu", None)])]);
        assert!(
            violations.iter().any(|violation| violation.contains("`render` must not depend on `egui`")),
            "{violations:?}"
        );
    }

    #[test]
    fn ui_must_not_depend_on_wgpu() {
        let violations = collect(&[package("ui", &[("wgpu", None)])]);
        assert!(
            violations.iter().any(|violation| violation.contains("`ui` must not depend on `wgpu`")),
            "{violations:?}"
        );
    }

    #[test]
    fn domain_crates_must_not_depend_on_ui_or_gpu() {
        let violations = collect(&[package("model", &[("wgpu", None)])]);
        assert!(
            violations.iter().any(|violation| violation.contains("`model` must not depend on `wgpu`")),
            "{violations:?}"
        );
    }

    #[test]
    fn crates_may_not_depend_on_their_own_layer_or_above() {
        let violations = collect(&[package("engine", &[("ui", None)])]);
        assert!(
            violations.iter().any(|violation| violation.contains("a crate may only depend on lower layers")),
            "{violations:?}"
        );
    }

    #[test]
    fn testkit_is_dev_only() {
        let normal = collect(&[package("model", &[("testkit", None)])]);
        assert!(normal.iter().any(|violation| violation.contains("development-only")), "{normal:?}");

        let dev = collect(&[package("model", &[("testkit", Some("dev"))])]);
        assert!(dev.is_empty(), "{dev:?}");
    }

    #[test]
    fn only_the_protocol_crate_may_use_the_protocol_and_its_runtime() {
        let leaked = collect(&[package("engine", &[("rmcp", None)])]);
        assert!(leaked.iter().any(|violation| violation.contains("only `mcp` may use")), "{leaked:?}");

        let runtime = collect(&[package("app", &[("tokio", None)])]);
        assert!(runtime.iter().any(|violation| violation.contains("only `mcp` may use")), "{runtime:?}");

        let allowed = collect(&[package("mcp", &[("rmcp", None), ("tokio", None), ("engine", None)])]);
        assert!(allowed.is_empty(), "{allowed:?}");
    }

    #[test]
    fn the_protocol_crate_must_not_depend_on_the_interface_or_the_gpu() {
        for forbidden in ["egui", "wgpu"] {
            let violations = collect(&[package("mcp", &[(forbidden, None)])]);
            assert!(
                violations
                    .iter()
                    .any(|violation| violation.contains(&format!("`mcp` must not depend on `{forbidden}`"))),
                "{violations:?}"
            );
        }
    }

    #[test]
    fn the_protocol_crate_sits_beside_the_ui_and_not_above_it() {
        let violations = collect(&[package("mcp", &[("ui", None)])]);
        assert!(
            violations.iter().any(|violation| violation.contains("a crate may only depend on lower layers")),
            "{violations:?}"
        );
    }

    #[test]
    fn only_the_adapter_may_use_truck() {
        let leaked = collect(&[package("model", &[("truck-modeling", None)])]);
        assert!(leaked.iter().any(|violation| violation.contains("only `kernel-truck` may use")), "{leaked:?}");

        let adapter = collect(&[package("kernel-truck", &[("truck-modeling", None)])]);
        assert!(adapter.is_empty(), "{adapter:?}");
    }

    #[test]
    fn only_the_app_composes_the_adapter() {
        let leaked = collect(&[package("engine", &[("kernel-truck", None)])]);
        assert!(leaked.iter().any(|violation| violation.contains("only the app composes")), "{leaked:?}");

        let app = collect(&[package("app", &[("kernel-truck", None)])]);
        assert!(app.is_empty(), "{app:?}");

        let dev = collect(&[package("mesh", &[("kernel-truck", Some("dev"))])]);
        assert!(dev.is_empty(), "{dev:?}");
    }

    #[test]
    fn c_vendoring_dependency_is_rejected() {
        let packages = [serde_json::json!({ "name": "lzma-sys" })];
        let violations = c_vendoring_violations(&packages);
        assert!(violations.iter().any(|violation| violation.contains("must be pure Rust")), "{violations:?}");

        let packages = [serde_json::json!({ "name": "serde" })];
        assert!(c_vendoring_violations(&packages).is_empty());
    }

    #[test]
    fn unregistered_crate_fails() {
        let violations = collect(&[package("nonsense", &[])]);
        assert!(
            violations.iter().any(|violation| violation.contains("is not registered in the crate rules")),
            "{violations:?}"
        );
    }

    #[test]
    fn the_plan_gate_crate_must_not_depend_on_the_product() {
        let violations = collect(&[package("state-contract", &[("model", None)])]);
        assert!(
            violations.iter().any(|violation| violation.contains("a crate may only depend on lower layers")),
            "{violations:?}"
        );

        let clean = collect(&[package("state-contract", &[])]);
        assert!(clean.is_empty(), "{clean:?}");
    }

    #[test]
    fn clean_workspace_passes() {
        let packages = [
            package("units", &[("serde", None)]),
            package("model", &[("units", None), ("serde", None)]),
            package("render", &[("wgpu", None), ("scene", None)]),
            package("testkit", &[("model", None), ("egui", None)]),
            package("xtask", &[("serde_json", None)]),
        ];
        let (checked, violations) = collect_violations(CRATES, &packages).expect("synthetic metadata is valid");
        assert_eq!(checked, 4, "xtask is not part of the crate rules");
        assert!(violations.is_empty(), "{violations:?}");
    }
    /// The child branch of the cross-process CI lock test: take the lock, announce it, wait to exit.
    const CI_LOCK_CHILD: &str = "Z3L_CI_LOCK_TEST_CHILD";

    #[test]
    fn the_ci_lock_serializes_two_processes_and_is_released_when_the_holder_exits() {
        use std::io::{BufRead, BufReader, Write};

        let path = std::env::var_os("Z3L_CI_LOCK_TEST_PATH").map(std::path::PathBuf::from);
        if std::env::var_os(CI_LOCK_CHILD).is_some() {
            let path = path.expect("the parent names the test lock file");
            let _lock = acquire_lock_file(&path, "ci-test").expect("the child acquires the CI lock");
            println!("ci-lock-child: locked");
            let _ = std::io::stdout().flush();
            let mut line = String::new();
            let _ = std::io::stdin().read_line(&mut line);
            return;
        }

        let base = std::env::temp_dir().join(format!("z3l-ci-lock-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).expect("the test directory");
        let lock_path = base.join("ci.lock");
        let exe = std::env::current_exe().expect("the test binary path");
        let mut child = std::process::Command::new(exe)
            .args([
                "--exact",
                "tests::the_ci_lock_serializes_two_processes_and_is_released_when_the_holder_exits",
                "--nocapture",
            ])
            .env(CI_LOCK_CHILD, "1")
            .env("Z3L_CI_LOCK_TEST_PATH", &lock_path)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::inherit())
            .spawn()
            .expect("the child test process starts");
        let stdout = child.stdout.take().expect("the child stdout pipe");
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        loop {
            line.clear();
            let read = reader.read_line(&mut line).expect("the child writes its lines");
            assert!(read > 0, "the child exited before acquiring the CI lock");
            if line.contains("ci-lock-child: locked") {
                break;
            }
        }

        let probe = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lock_path)
            .expect("the lock file exists after the child acquired it");
        assert!(
            matches!(probe.try_lock(), Err(std::fs::TryLockError::WouldBlock)),
            "while the child holds the CI lock another process cannot take it"
        );

        let mut stdin = child.stdin.take().expect("the child stdin pipe");
        stdin.write_all(b"done\n").expect("the parent releases the child");
        let status = child.wait().expect("the child exits");
        assert!(status.success(), "the child test passes: {status:?}");

        probe.try_lock().expect("the CI lock is released when the holding process exits");
        probe.unlock().expect("the probe releases its own check lock");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_ci_run_takes_the_ci_lock_and_every_test_gpu_device_creator_takes_the_gpu_lock() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the workspace root above xtask");
        let source = |relative: &str| std::fs::read_to_string(root.join(relative)).expect("the source file reads");
        fn body<'a>(text: &'a str, needle: &str) -> &'a str {
            let after = text.split_once(needle).map(|(_, rest)| rest).unwrap_or_else(|| panic!("{needle} exists"));
            after.split_once("\n}").map(|(body, _)| body).unwrap_or_else(|| panic!("{needle} has a body"))
        }
        let xtask = source("xtask/src/main.rs");
        let run_ci = xtask.split_once("fn run_ci(").map(|(_, rest)| rest).expect("the ci command exists");
        assert!(run_ci.contains("acquire_ci_lock()"), "the whole ci run holds the shared CI lock");
        assert_eq!(CI_LOCK_FILE, "z3l-ci.lock", "the ci lock has its own file, not the GPU lock");

        for (path, needle) in [
            ("crates/final/src/device_tests.rs", "testkit::gpu_lock()"),
            ("crates/final/examples/train_denoiser.rs", "testkit::gpu_lock()"),
            ("crates/render/src/lib.rs", "testkit::gpu_lock()"),
            ("app/src/ui_shots.rs", "crate::gpu_lock::gpu_lock()"),
        ] {
            assert!(source(path).contains(needle), "{path} must call the shared GPU lock (`{needle}`)");
        }

        // I11: the product binary and its ordinary paths never take the test lock; only test
        // builds of the preview and CLI renderer do, while the interactive windows take none.
        let main = source("app/src/main.rs");
        assert!(!main.contains("acquire_gpu_lock"), "ordinary window startup must never take the test GPU lock");
        assert!(
            main.contains("#[cfg(test)]\nmod gpu_lock;"),
            "the shell's GPU lock helper is compiled only in a test build"
        );
        assert_eq!(
            main.matches("gpu_lock::gpu_lock()").count(),
            0,
            "the window and catalogue startup paths never call the test GPU lock"
        );
        let helper = source("app/src/gpu_lock.rs");
        assert!(helper.contains("#[cfg(test)]\npub(crate) fn gpu_lock()"), "the shell helper is test-only");
        assert!(!helper.contains("#[cfg(not(test))]"), "no non-test shell helper remains in the product binary");

        let preview = source("app/src/preview.rs");
        let create = body(&preview, "fn create_render_state()");
        assert!(!create.contains("gpu_lock"), "the product preview device creator must not take the test GPU lock");
        let product_preview = body(&preview, "#[cfg(not(test))]\npub(crate) fn render_state()");
        assert!(!product_preview.contains("gpu_lock"), "the product preview path must not take the test GPU lock");
        let test_preview = body(&preview, "#[cfg(test)]\npub(crate) fn render_state()");
        assert!(
            test_preview.contains("crate::gpu_lock::gpu_lock()"),
            "the test preview device creator must take the shared GPU lock"
        );

        let cli_render = source("app/src/cli/render.rs");
        let device = body(&cli_render, "fn device()");
        assert!(
            device.contains("#[cfg(test)]\n    crate::gpu_lock::gpu_lock()"),
            "only a test build of the CLI render device creator takes the shared GPU lock"
        );
        assert_eq!(
            cli_render.matches("gpu_lock::gpu_lock()").count(),
            1,
            "the CLI renderer takes the GPU lock only in its cfg(test) device path"
        );
    }
}
