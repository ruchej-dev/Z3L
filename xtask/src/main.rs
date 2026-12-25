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
use std::fs::{File, OpenOptions, TryLockError};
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

/// Root/global files whose change makes the task-scoped gate fall back to full workspace coverage.
const GLOBAL_FILES: &[&str] = &["Cargo.toml", "Cargo.lock", "rust-toolchain", "rust-toolchain.toml"];
const GLOBAL_PREFIXES: &[&str] = &[".cargo/", "vendor/"];

/// Foundation crates whose change affects nearly every consumer and therefore runs the full gate.
const FOUNDATION_CRATES: &[&str] = &["units", "geom", "kernel", "model", "param", "mesh", "engine", "project"];

/// Owner decision 2026-12-25: every GPU test is paused while parallel foundation work runs.
/// Flipping this to `false` restores the conditional GPU step in `ci` and `test-gpu`; the
/// selection code stays intact below.
const GPU_TESTS_PAUSED: bool = true;

/// The machine-wide lock file that serializes heavy `cargo xtask ci` runs across worktrees.
const CI_LOCK_FILE: &str = "z3l-ci.lock";

/// The opt-in GPU suites: every test in them that opens a device is `#[ignore]`, so ordinary
/// tests and the CPU `ci` steps never create a GPU context (I12).
struct GpuSuite {
    name: &'static str,
    package: &'static str,
    args: &'static [&'static str],
}

const GPU_SUITES: &[GpuSuite] = &[
    GpuSuite { name: "final", package: "final", args: &["test", "-p", "final", "--lib", "--", "--ignored"] },
    GpuSuite { name: "render", package: "render", args: &["test", "-p", "render", "--lib", "--", "--ignored"] },
    GpuSuite { name: "app", package: "app", args: &["test", "-p", "app", "--bin", "z3l", "--", "--ignored"] },
];

/// The meta gates that do not compile product code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum MetaGate {
    Layers,
    UiRules,
    Plan,
    Docs,
    Wiki,
    Skills,
    Kb,
}

const ALL_META: &[MetaGate] = &[
    MetaGate::Layers,
    MetaGate::UiRules,
    MetaGate::Plan,
    MetaGate::Docs,
    MetaGate::Wiki,
    MetaGate::Skills,
    MetaGate::Kb,
];

impl MetaGate {
    fn name(self) -> &'static str {
        match self {
            MetaGate::Layers => "layers",
            MetaGate::UiRules => "ui-rules",
            MetaGate::Plan => "plan",
            MetaGate::Docs => "docs",
            MetaGate::Wiki => "wiki",
            MetaGate::Skills => "skills",
            MetaGate::Kb => "kb",
        }
    }
}

/// One workspace package and the workspace packages it depends on (dev dependencies included).
#[derive(Clone, Debug)]
struct PackageInfo {
    name: String,
    dir: String,
    deps: Vec<String>,
}

/// The workspace's package/path graph from `cargo metadata`.
#[derive(Clone, Debug)]
struct Workspace {
    packages: Vec<PackageInfo>,
}

impl Workspace {
    fn load(root: &Path) -> Result<Self, String> {
        let value = metadata(root, &["--no-deps"])?;
        let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        Self::from_metadata(&root, &value)
    }

    fn from_metadata(root: &Path, value: &serde_json::Value) -> Result<Self, String> {
        let packages = array(value, "packages")?
            .iter()
            .map(|package| {
                let name = string(package, "name")?.to_owned();
                let manifest = Path::new(string(package, "manifest_path")?);
                let dir = manifest
                    .parent()
                    .and_then(|dir| dir.strip_prefix(root).ok())
                    .map(|dir| dir.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                let deps = array(package, "dependencies")?
                    .iter()
                    .filter_map(|dependency| dependency.get("name").and_then(serde_json::Value::as_str))
                    .map(str::to_owned)
                    .collect();
                Ok(PackageInfo { name, dir, deps })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Self { packages })
    }

    fn has(&self, name: &str) -> bool {
        self.packages.iter().any(|package| package.name == name)
    }

    fn names(&self) -> BTreeSet<String> {
        self.packages.iter().map(|package| package.name.clone()).collect()
    }

    fn package_for_path(&self, path: &str) -> Option<&str> {
        self.packages
            .iter()
            .filter(|package| {
                !package.dir.is_empty() && (path == package.dir || path.starts_with(&format!("{}/", package.dir)))
            })
            .max_by_key(|package| package.dir.len())
            .map(|package| package.name.as_str())
    }

    /// Changed packages plus every workspace package that depends on them, transitively.
    fn reverse_closure(&self, seeds: &BTreeSet<String>) -> BTreeSet<String> {
        let mut affected = seeds.clone();
        loop {
            let mut changed = false;
            for package in &self.packages {
                if !affected.contains(&package.name)
                    && package.deps.iter().any(|dependency| affected.contains(dependency))
                {
                    affected.insert(package.name.clone());
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        affected
    }
}

/// What the task-scoped gate decided to run and why.
#[derive(Clone, Debug)]
struct GatePlan {
    full: bool,
    full_reason: Option<String>,
    files: Vec<String>,
    changed_packages: BTreeSet<String>,
    affected: BTreeSet<String>,
    meta: BTreeSet<MetaGate>,
    render_graphics: bool,
    gpu_suites: Vec<&'static str>,
    gpu_note: String,
}

impl GatePlan {
    fn fallback(workspace: &Workspace, files: Vec<String>, force_gpu: bool, reason: String) -> Self {
        let all = workspace.names();
        let (gpu_suites, gpu_note) = if GPU_TESTS_PAUSED {
            (Vec::new(), "paused".to_owned())
        } else {
            (
                GPU_SUITES.iter().map(|suite| suite.name).collect(),
                if force_gpu { "forced by --gpu".to_owned() } else { "full fallback".to_owned() },
            )
        };
        Self {
            full: true,
            full_reason: Some(reason),
            files,
            changed_packages: all.clone(),
            affected: all,
            meta: ALL_META.iter().copied().collect(),
            render_graphics: true,
            gpu_suites,
            gpu_note,
        }
    }
}

fn is_full_trigger_path(path: &str) -> bool {
    GLOBAL_FILES.contains(&path) || GLOBAL_PREFIXES.iter().any(|prefix| path.starts_with(prefix))
}

fn is_foundation_package(name: &str) -> bool {
    FOUNDATION_CRATES.contains(&name)
}

/// Render/graphics paths whose change opts the dedicated GPU test step in.
fn is_render_graphics(path: &str) -> bool {
    if path.ends_with(".wgsl") {
        return true;
    }
    if ["crates/final/", "crates/render/", "crates/scene/", "crates/materials/"]
        .iter()
        .any(|prefix| path.starts_with(prefix))
    {
        return true;
    }
    let file = path.rsplit('/').next().unwrap_or(path);
    if path.starts_with("app/src/") {
        return file.starts_with("render")
            || file.ends_with("_gizmo.rs")
            || matches!(
                file,
                "preview.rs"
                    | "scene_build.rs"
                    | "ui_shots.rs"
                    | "material_preview.rs"
                    | "scene_gizmo.rs"
                    | "focus_gizmo.rs"
                    | "render_menu.rs"
            );
    }
    if path.starts_with("crates/ui/src/") {
        return matches!(file, "render_page.rs" | "camera_card.rs" | "light_card.rs" | "material_window.rs");
    }
    false
}

/// Explicit package coupling of a path beyond the changed crate (task spec mappings).
fn hinted_packages(path: &str) -> &'static [&'static str] {
    if path.starts_with("crates/catalog/") || path.starts_with("app/src/catalogue") {
        &["catalog", "ui", "app"]
    } else if path.starts_with("crates/mcp/")
        || path.starts_with("app/src/chat")
        || path.starts_with("app/src/assistant")
    {
        &["mcp", "ui", "app"]
    } else if path.starts_with("crates/text/") {
        &["text", "ui", "mcp", "app"]
    } else if path.starts_with("assets/icons/") {
        &["ui", "app"]
    } else if path.starts_with("assets/preview/") {
        &["app"]
    } else {
        &[]
    }
}

/// Records the meta gates a path requires and returns whether the path is a known meta path.
fn meta_gates_for_path(path: &str, gates: &mut BTreeSet<MetaGate>) -> bool {
    if path.starts_with("plan/") {
        gates.insert(MetaGate::Plan);
        gates.insert(MetaGate::Kb);
        true
    } else if path.starts_with("docs/decisions/") {
        gates.insert(MetaGate::Docs);
        gates.insert(MetaGate::Kb);
        true
    } else if path.starts_with("docs/wiki/") {
        gates.insert(MetaGate::Wiki);
        true
    } else if path.starts_with("docs/") {
        gates.insert(MetaGate::Docs);
        gates.insert(MetaGate::Kb);
        true
    } else if path.starts_with(".pi/skills/") || path.starts_with(".pi/prompts/") {
        gates.insert(MetaGate::Skills);
        gates.insert(MetaGate::Kb);
        true
    } else if path.starts_with(".pi/") {
        gates.insert(MetaGate::Skills);
        true
    } else if path == "AGENTS.md" {
        gates.insert(MetaGate::Plan);
        gates.insert(MetaGate::Skills);
        gates.insert(MetaGate::Kb);
        true
    } else if matches!(path, "README.md" | "PROJECT.md" | "BRIEF.md" | "ATTRIBUTION.md" | "CHANGELOG.md")
        || path.starts_with("k3Wiki/")
    {
        gates.insert(MetaGate::Docs);
        true
    } else {
        false
    }
}

fn plan_changed(workspace: &Workspace, files: &[String], force_gpu: bool) -> GatePlan {
    let mut full_reason: Option<String> = None;
    let mut changed_packages = BTreeSet::new();
    let mut meta = BTreeSet::new();
    let mut render_graphics = false;

    for raw in files {
        let path = raw.trim_start_matches("./");
        if is_full_trigger_path(path) {
            full_reason.get_or_insert_with(|| format!("global path `{path}` changed"));
            continue;
        }
        if is_render_graphics(path) {
            render_graphics = true;
        }
        let mut known = false;
        if let Some(package) = workspace.package_for_path(path) {
            changed_packages.insert(package.to_owned());
            known = true;
            if is_foundation_package(package) {
                full_reason.get_or_insert_with(|| format!("foundation crate `{package}` changed"));
            }
        }
        for hint in hinted_packages(path) {
            if workspace.has(hint) {
                changed_packages.insert((*hint).to_owned());
                known = true;
            }
        }
        if meta_gates_for_path(path, &mut meta) {
            known = true;
        }
        if !known {
            full_reason.get_or_insert_with(|| format!("unmapped path `{path}`"));
        }
    }

    let mut affected = workspace.reverse_closure(&changed_packages);
    if full_reason.is_none()
        && !workspace.packages.is_empty()
        && affected.len().saturating_mul(5) >= workspace.packages.len().saturating_mul(3)
    {
        full_reason =
            Some(format!("{} of {} workspace packages affected (>60%)", affected.len(), workspace.packages.len()));
    }

    let full = full_reason.is_some();
    if full {
        changed_packages = workspace.names();
        affected = workspace.names();
        meta = ALL_META.iter().copied().collect();
    } else {
        if !changed_packages.is_empty() {
            meta.insert(MetaGate::Layers);
        }
        if files.iter().any(|path| path.starts_with("crates/ui/") || path.starts_with("app/")) {
            meta.insert(MetaGate::UiRules);
        }
    }

    let all_suites = || GPU_SUITES.iter().map(|suite| suite.name).collect::<Vec<_>>();
    let broad_fallback = full_reason.as_deref().is_some_and(|reason| reason.contains("affected (>60%)"));
    let (gpu_suites, gpu_note) = if GPU_TESTS_PAUSED {
        (Vec::new(), "paused".to_owned())
    } else if force_gpu {
        (all_suites(), "forced by --gpu".to_owned())
    } else if full && !broad_fallback {
        (all_suites(), format!("full fallback ({})", full_reason.as_deref().unwrap_or("coverage")))
    } else if render_graphics {
        let mut selected = Vec::new();
        for suite in GPU_SUITES {
            if affected.contains(suite.package) {
                selected.push(suite.name);
            }
        }
        if selected.is_empty() {
            selected = all_suites();
        }
        (selected, "render/graphics paths changed".to_owned())
    } else {
        (Vec::new(), "no render/graphics changes".to_owned())
    };

    GatePlan {
        full,
        full_reason,
        files: files.to_vec(),
        changed_packages,
        affected,
        meta,
        render_graphics,
        gpu_suites,
        gpu_note,
    }
}

fn git_output(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|error| format!("cannot run `git {}`: {error}", args.join(" ")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("`git {}` failed: {}", args.join(" "), stderr.trim()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Reads the `base=` commit from the plan's single `STATE:` line.
fn plan_base(root: &Path) -> Option<String> {
    let text = std::fs::read_to_string(root.join("plan/STATUS.md")).ok()?;
    let line = text.lines().find(|line| line.starts_with("STATE:"))?;
    line.split_whitespace()
        .find_map(|field| field.strip_prefix("base="))
        .filter(|base| !base.is_empty())
        .map(str::to_owned)
}

/// Changed files versus the checkout's base/merge-base, plus untracked files.
fn changed_files(root: &Path) -> Result<(String, Vec<String>), String> {
    let branch = git_output(root, &["symbolic-ref", "--quiet", "--short", "HEAD"]).unwrap_or_default();
    let (label, base) = if branch.starts_with("stream/") {
        let base = git_output(root, &["merge-base", "HEAD", "dev"])
            .or_else(|_| git_output(root, &["merge-base", "HEAD", "origin/dev"]))
            .or_else(|_| git_output(root, &["merge-base", "HEAD", "main"]))?;
        ("merge-base(HEAD, dev)".to_owned(), base)
    } else if let Some(base) = plan_base(root) {
        ("plan base".to_owned(), base)
    } else {
        let base = git_output(root, &["merge-base", "HEAD", "main"])
            .or_else(|_| git_output(root, &["merge-base", "HEAD", "origin/main"]))?;
        ("merge-base(HEAD, main)".to_owned(), base)
    };
    let base = git_output(root, &["rev-parse", "--verify", &format!("{base}^{{commit}}")])?;
    let mut files = BTreeSet::new();
    for line in git_output(root, &["diff", "--name-only", "--no-renames", &base])?.lines() {
        let path = line.trim();
        if !path.is_empty() {
            files.insert(path.to_owned());
        }
    }
    for line in git_output(root, &["ls-files", "--others", "--exclude-standard"])?.lines() {
        let path = line.trim();
        if !path.is_empty() {
            files.insert(path.to_owned());
        }
    }
    let short: String = base.chars().take(7).collect();
    Ok((format!("{label} {short}"), files.into_iter().collect()))
}

fn print_plan(desc: &str, plan: &GatePlan) {
    println!("ci: changed files: {} vs {desc}", plan.files.len());
    if !plan.changed_packages.is_empty() {
        println!("ci: changed packages: {}", plan.changed_packages.iter().cloned().collect::<Vec<_>>().join(", "));
    }
    if !plan.affected.is_empty() {
        println!("ci: affected packages: {}", plan.affected.iter().cloned().collect::<Vec<_>>().join(", "));
    }
    if !plan.meta.is_empty() {
        println!(
            "ci: meta gates: {}",
            ALL_META
                .iter()
                .filter(|gate| plan.meta.contains(gate))
                .map(|gate| gate.name())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    if let Some(reason) = &plan.full_reason {
        println!("ci: full fallback: {reason}");
    }
    if plan.render_graphics {
        println!("ci: render/graphics paths changed: yes");
    }
}

fn run_cargo(root: &Path, label: &str, args: &[String]) -> Result<(), String> {
    println!("ci: {label}: cargo {}", args.join(" "));
    let status = Command::new(env!("CARGO"))
        .args(args)
        .current_dir(root)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .map_err(|error| format!("ci: FAILED at {label}: cannot run cargo: {error}"))?;
    if !status.success() {
        return Err(format!("ci: FAILED at {label}"));
    }
    Ok(())
}

fn run_step(root: &Path, label: &str, args: &[&str]) -> Result<(), String> {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    run_cargo(root, label, &args)
}

fn run_meta(global: &Global, config: &Config, gate: MetaGate) -> Result<(), String> {
    match gate {
        MetaGate::Layers => run_layers(global),
        MetaGate::UiRules => run_ui_rules(global),
        MetaGate::Plan => match state_contract::check(&global.root) {
            Ok(summary) => {
                println!("plan: {} tasks, state {}", summary.tasks.len(), summary.state.status);
                println!("plan: ok");
                Ok(())
            }
            Err(violations) => {
                for violation in &violations {
                    eprintln!("error: {violation}");
                }
                Err(format!("plan: FAILED ({} violation(s))", violations.len()))
            }
        },
        MetaGate::Docs => {
            state_contract::cli::run_docs(global, config).map_err(|message| format!("docs: FAILED: {message}"))
        }
        MetaGate::Wiki => wiki::run(global, &["check".to_owned()]),
        MetaGate::Skills => run_skills(global),
        MetaGate::Kb => run_kb(global),
    }
}

fn gpu_status_line(suites: &[&str], note: &str) -> String {
    if suites.is_empty() {
        format!("GPU tests: skipped ({note})")
    } else {
        format!("GPU tests: running ({}) — {note}", suites.join(", "))
    }
}

fn run_gpu_suites(root: &Path, suites: &[&'static str], note: &str) -> Result<(), String> {
    if GPU_TESTS_PAUSED {
        println!("ci: {}", gpu_status_line(&[], "paused"));
        return Ok(());
    }
    println!("ci: {}", gpu_status_line(suites, note));
    if suites.is_empty() {
        return Ok(());
    }
    for name in suites {
        let Some(suite) = GPU_SUITES.iter().find(|suite| suite.name == *name) else {
            return Err(format!("ci: unknown GPU suite `{name}`"));
        };
        run_step(root, &format!("gpu-{}", suite.name), suite.args)?;
    }
    Ok(())
}

fn full_ci_cpu_steps(root: &Path) -> Result<(), String> {
    for (name, args) in CI_STEPS {
        run_step(root, name, args)?;
    }
    Ok(())
}

/// Path of the machine-wide lock that serializes heavy `cargo xtask ci` runs across worktrees.
fn ci_lock_path() -> PathBuf {
    std::env::temp_dir().join(CI_LOCK_FILE)
}

/// Opens `path` and takes an exclusive lock for the lifetime of the returned [`File`].
///
/// Contention prints one sentence naming the lock and then blocks until the holder exits or drops
/// it; the operating system releases the lock on process exit or unwind. The `ci` command holds
/// one such file for the whole run, and `--dry-run` never takes it.
fn acquire_ci_lock(path: &Path) -> Result<File, String> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .map_err(|error| format!("cannot open the CI lock {}: {error}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => {
            println!("ci: another worktree is running the gate; waiting for {}", path.display());
            file.lock().map_err(|error| format!("cannot lock the CI lock {}: {error}", path.display()))?;
            Ok(file)
        }
        Err(TryLockError::Error(error)) => Err(format!("cannot lock the CI lock {}: {error}", path.display())),
    }
}

fn full_gpu_selection(root: &Path, force_gpu: bool) -> (Vec<&'static str>, String) {
    if GPU_TESTS_PAUSED {
        return (Vec::new(), "paused".to_owned());
    }
    if force_gpu {
        return (GPU_SUITES.iter().map(|suite| suite.name).collect(), "forced by --gpu".to_owned());
    }
    match (Workspace::load(root), changed_files(root)) {
        (Ok(workspace), Ok((desc, files))) => {
            let plan = plan_changed(&workspace, &files, false);
            (plan.gpu_suites, format!("{} ({desc})", plan.gpu_note))
        }
        _ => (Vec::new(), "changed files unavailable; use --gpu".to_owned()),
    }
}

fn run_ci_full(global: &Global, config: &Config, force_gpu: bool) -> Result<(), String> {
    full_ci_cpu_steps(&global.root)?;
    for gate in ALL_META {
        run_meta(global, config, *gate)?;
    }
    let (suites, note) = full_gpu_selection(&global.root, force_gpu);
    run_gpu_suites(&global.root, &suites, &note)?;
    println!("ci: ok");
    Ok(())
}

fn run_ci_changed(global: &Global, config: &Config, force_gpu: bool, dry_run: bool) -> Result<(), String> {
    let workspace = Workspace::load(&global.root)?;
    let (desc, plan) = match changed_files(&global.root) {
        Ok((desc, files)) => {
            let plan = plan_changed(&workspace, &files, force_gpu);
            (desc, plan)
        }
        Err(error) => {
            println!("ci: changed files unavailable ({error}); running full coverage");
            let plan =
                GatePlan::fallback(&workspace, Vec::new(), force_gpu, format!("changed files unavailable: {error}"));
            ("unavailable".to_owned(), plan)
        }
    };
    println!("ci: changed gate against {desc}");
    print_plan(&desc, &plan);
    if dry_run {
        if plan.full {
            println!("ci: would run full CPU steps and all meta gates");
        } else {
            if plan.affected.is_empty() {
                println!("ci: would skip clippy and test: no workspace package affected");
            } else {
                println!(
                    "ci: would run clippy and test for: {}",
                    plan.affected.iter().cloned().collect::<Vec<_>>().join(", ")
                );
            }
            println!(
                "ci: would run meta gates: {}",
                ALL_META
                    .iter()
                    .filter(|gate| plan.meta.contains(gate))
                    .map(|gate| gate.name())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        println!("ci: {}", gpu_status_line(&plan.gpu_suites, &plan.gpu_note));
        println!("ci: ok");
        return Ok(());
    }

    if plan.full {
        return run_ci_full_with_plan(global, config, &plan);
    }

    run_step(&global.root, "fmt", CI_STEPS[0].1)?;
    if plan.affected.is_empty() {
        println!("ci: skip clippy: no workspace package changed");
        println!("ci: skip test: no workspace package changed");
    } else {
        let packages: Vec<String> = plan.affected.iter().cloned().collect();
        let mut clippy = vec!["clippy".to_owned()];
        for package in &packages {
            clippy.push("-p".to_owned());
            clippy.push(package.clone());
        }
        clippy.extend(["--all-targets".to_owned(), "--".to_owned(), "-D".to_owned(), "warnings".to_owned()]);
        run_cargo(&global.root, "clippy", &clippy)?;
        let test = changed_test_args(&packages);
        run_cargo(&global.root, "test", &test)?;
    }
    if plan.affected.contains("state-contract") {
        run_step(&global.root, "doc", CI_STEPS[3].1)?;
    } else {
        println!("ci: skip doc: state-contract not affected");
    }
    for gate in ALL_META {
        if plan.meta.contains(gate) {
            run_meta(global, config, *gate)?;
        } else {
            println!("ci: skip {}: no matching paths changed", gate.name());
        }
    }
    run_gpu_suites(&global.root, &plan.gpu_suites, &plan.gpu_note)?;
    println!("ci: ok");
    Ok(())
}

/// The changed gate's test command for the affected packages.
///
/// `--tests` selects every lib, bin and integration test target and no doctest target; adding
/// `--lib` makes Cargo reject a binary-only package such as `app` with "no library targets found".
fn changed_test_args(packages: &[String]) -> Vec<String> {
    let mut test = vec!["test".to_owned()];
    for package in packages {
        test.push("-p".to_owned());
        test.push(package.clone());
    }
    test.push("--tests".to_owned());
    test
}

fn run_ci_full_with_plan(global: &Global, config: &Config, plan: &GatePlan) -> Result<(), String> {
    full_ci_cpu_steps(&global.root)?;
    for gate in ALL_META {
        run_meta(global, config, *gate)?;
    }
    run_gpu_suites(&global.root, &plan.gpu_suites, &plan.gpu_note)?;
    println!("ci: ok");
    Ok(())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CiOptions {
    changed: bool,
    force_gpu: bool,
    dry_run: bool,
}

fn parse_ci_args(args: &[String]) -> Result<CiOptions, String> {
    let mut options = CiOptions::default();
    for arg in args {
        match arg.as_str() {
            "--changed" => options.changed = true,
            "--gpu" => options.force_gpu = true,
            "--dry-run" => options.dry_run = true,
            other => {
                return Err(format!("unknown `ci` option `{other}`; usage: ci [--changed] [--gpu] [--dry-run]"));
            }
        }
    }
    Ok(options)
}

fn run_ci_command(global: &Global, config: &Config, args: &[String]) -> Result<(), String> {
    let options = parse_ci_args(args)?;
    let force_gpu = options.force_gpu;
    let dry_run = options.dry_run;
    let _ci_lock = if dry_run { None } else { Some(acquire_ci_lock(&ci_lock_path())?) };
    if options.changed {
        run_ci_changed(global, config, force_gpu, dry_run)
    } else if dry_run {
        let workspace = Workspace::load(&global.root)?;
        let (desc, files) =
            changed_files(&global.root).unwrap_or_else(|error| (format!("unavailable: {error}"), Vec::new()));
        let plan = plan_changed(&workspace, &files, force_gpu);
        println!("ci: full gate against {desc}");
        print_plan(&desc, &plan);
        let (suites, note) = full_gpu_selection(&global.root, force_gpu);
        println!("ci: {}", gpu_status_line(&suites, &note));
        println!("ci: ok");
        Ok(())
    } else {
        run_ci_full(global, config, force_gpu)
    }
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
        usage: "ci [--changed] [--gpu] [--dry-run]",
        summary: "run the task-scoped changed gate or the full gate: fmt, clippy, tests, meta gates, and opt-in GPU suites when render/graphics paths changed",
        run: |global, config, args| run_ci_command(global, config, args),
    },
    PlanCommand {
        name: "check-changed",
        usage: "check-changed [--gpu] [--dry-run]",
        summary: "alias for `cargo xtask ci --changed`: map changed paths to affected packages/tests, meta gates and opt-in GPU suites",
        run: |global, config, args| {
            let mut forwarded = vec!["--changed".to_owned()];
            forwarded.extend(args.iter().cloned());
            run_ci_command(global, config, &forwarded)
        },
    },
    PlanCommand {
        name: "test-gpu",
        usage: "test-gpu",
        summary: "run every opt-in GPU test suite explicitly (ignored GPU tests in final, render and app)",
        run: |global, _, args| {
            if let Some(other) = args.first() {
                return Err(format!("unknown `test-gpu` option `{other}`; usage: test-gpu"));
            }
            if GPU_TESTS_PAUSED {
                println!("GPU tests: skipped (paused)");
                return Ok(());
            }
            let suites: Vec<&'static str> = GPU_SUITES.iter().map(|suite| suite.name).collect();
            run_gpu_suites(&global.root, &suites, "manual test-gpu")?;
            println!("ci: ok");
            Ok(())
        },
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
    fn the_changed_gate_runs_library_and_binary_tests_without_requiring_a_library() {
        let app = vec!["app".to_owned()];
        assert_eq!(changed_test_args(&app), ["test", "-p", "app", "--tests"]);
        assert!(!changed_test_args(&app).contains(&"--lib".to_owned()));
        assert!(!changed_test_args(&app).contains(&"--doc".to_owned()));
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
    fn test_workspace() -> Workspace {
        let info = |name: &str, dir: &str, deps: &[&str]| PackageInfo {
            name: name.to_owned(),
            dir: dir.to_owned(),
            deps: deps.iter().map(|dep| (*dep).to_owned()).collect(),
        };
        Workspace {
            packages: vec![
                info("scene", "crates/scene", &[]),
                info("materials", "crates/materials", &[]),
                info("final", "crates/final", &["scene"]),
                info("render", "crates/render", &["scene"]),
                info("text", "crates/text", &[]),
                info("catalog", "crates/catalog", &[]),
                info("ui", "crates/ui", &["text", "catalog"]),
                info("mcp", "crates/mcp", &["text"]),
                info("app", "app", &["final", "render", "ui", "mcp", "catalog", "text"]),
                info("model", "crates/model", &[]),
                info("xtask", "xtask", &[]),
            ],
        }
    }

    fn paths(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    #[test]
    fn changed_render_paths_select_the_matching_gpu_suites() {
        let workspace = test_workspace();
        let render = plan_changed(&workspace, &paths(&["crates/render/src/lib.rs"]), false);
        assert!(!render.full);
        assert!(render.render_graphics, "the render crate is a graphics path");
        assert!(render.affected.contains("render") && render.affected.contains("app"));
        assert_eq!(render.changed_packages, ["render"].into_iter().map(str::to_owned).collect());

        let final_plan = plan_changed(&workspace, &paths(&["crates/final/src/gpu/denoise.rs"]), false);
        assert!(final_plan.render_graphics);
        assert!(final_plan.affected.contains("final") && final_plan.affected.contains("app"));

        let app_render = plan_changed(&workspace, &paths(&["app/src/render_place.rs"]), false);
        if GPU_TESTS_PAUSED {
            for plan in [&render, &final_plan, &app_render] {
                assert!(plan.gpu_suites.is_empty(), "paused GPU tests are never selected");
                assert_eq!(plan.gpu_note, "paused");
            }
        } else {
            assert_eq!(render.gpu_suites, ["render", "app"], "render plus its consumer app, not final");
            assert_eq!(final_plan.gpu_suites, ["final", "app"], "final plus app, not render");
            assert_eq!(app_render.gpu_suites, ["app"], "an app render path opts only the app GPU suite in");
        }
    }

    #[test]
    fn assistant_text_and_catalogue_paths_reach_their_mapped_packages() {
        let workspace = test_workspace();
        let mcp = plan_changed(&workspace, &paths(&["crates/mcp/src/lib.rs"]), false);
        for package in ["mcp", "ui", "app"] {
            assert!(mcp.affected.contains(package), "{package} is in mcp's affected closure: {:?}", mcp.affected);
        }
        assert!(mcp.gpu_suites.is_empty(), "no GPU suite for an assistant path");

        let chat = plan_changed(&workspace, &paths(&["app/src/chat.rs"]), false);
        for package in ["mcp", "ui", "app"] {
            assert!(chat.affected.contains(package), "chat reaches {package}: {:?}", chat.affected);
        }

        let text = plan_changed(&workspace, &paths(&["crates/text/src/messages.rs"]), false);
        for package in ["text", "ui", "mcp", "app"] {
            assert!(text.affected.contains(package), "text reaches {package}: {:?}", text.affected);
        }

        let catalog = plan_changed(&workspace, &paths(&["crates/catalog/src/lib.rs"]), false);
        for package in ["catalog", "ui", "app"] {
            assert!(catalog.affected.contains(package), "catalog reaches {package}: {:?}", catalog.affected);
        }
    }

    #[test]
    fn meta_only_paths_run_only_meta_gates() {
        let workspace = test_workspace();
        let note = plan_changed(&workspace, &paths(&["plan/notes/I12.md"]), false);
        assert!(!note.full);
        assert!(note.affected.is_empty(), "a note touches no package: {:?}", note.affected);
        assert!(note.meta.contains(&MetaGate::Plan) && note.meta.contains(&MetaGate::Kb));
        assert!(!note.meta.contains(&MetaGate::Docs), "a plan note does not run docs");
        assert!(note.gpu_suites.is_empty());
        if GPU_TESTS_PAUSED {
            assert_eq!(note.gpu_note, "paused");
        } else {
            assert_eq!(note.gpu_note, "no render/graphics changes");
        }

        let skill = plan_changed(&workspace, &paths(&[".pi/skills/test-strategy/SKILL.md"]), false);
        assert!(skill.affected.is_empty());
        assert!(skill.meta.contains(&MetaGate::Skills));
        assert!(skill.meta.contains(&MetaGate::Kb));
        assert!(!skill.meta.contains(&MetaGate::Plan));

        let wiki = plan_changed(&workspace, &paths(&["docs/wiki/dev/01-start.md"]), false);
        assert!(wiki.meta.contains(&MetaGate::Wiki));
        assert!(!wiki.meta.contains(&MetaGate::UiRules));

        let decisions = plan_changed(&workspace, &paths(&["docs/decisions/0399-gate.md"]), false);
        assert!(decisions.meta.contains(&MetaGate::Docs) && decisions.meta.contains(&MetaGate::Kb));

        let agents = plan_changed(&workspace, &paths(&["AGENTS.md"]), false);
        assert!(agents.meta.contains(&MetaGate::Skills) && agents.meta.contains(&MetaGate::Kb));
    }

    #[test]
    fn foundation_and_global_manifests_fall_back_to_full_coverage() {
        let workspace = test_workspace();
        for file in ["Cargo.toml", "Cargo.lock", "crates/model/src/lib.rs"] {
            let plan = plan_changed(&workspace, &paths(&[file]), false);
            assert!(plan.full, "`{file}` triggers full fallback");
            assert!(plan.meta.len() == ALL_META.len(), "full fallback runs every meta gate");
            if GPU_TESTS_PAUSED {
                assert!(plan.gpu_suites.is_empty(), "paused GPU tests are never selected even on full fallback");
                assert_eq!(plan.gpu_note, "paused");
            } else {
                assert_eq!(plan.gpu_suites.len(), GPU_SUITES.len(), "full fallback includes every GPU suite");
            }
        }
    }

    #[test]
    fn more_than_sixty_percent_of_the_workspace_falls_back_to_full() {
        let workspace = test_workspace();
        let broad = paths(&["crates/scene/src/lib.rs", "crates/materials/src/lib.rs", "crates/text/src/messages.rs"]);
        let plan = plan_changed(&workspace, &broad, false);
        assert!(plan.full, "the broad closure falls back to full coverage");
        assert!(plan.full_reason.as_deref().is_some_and(|reason| reason.contains("affected (>60%)")));
    }

    #[test]
    fn gpu_status_lines_name_skipped_and_running_clearly() {
        assert_eq!(
            gpu_status_line(&[], "no render/graphics changes"),
            "GPU tests: skipped (no render/graphics changes)"
        );
        assert_eq!(
            gpu_status_line(&["final", "app"], "render/graphics paths changed"),
            "GPU tests: running (final, app) — render/graphics paths changed"
        );
    }

    #[test]
    fn forced_gpu_and_dry_run_args_are_accepted() {
        let options = parse_ci_args(&paths(&["--changed", "--gpu", "--dry-run"])).expect("known options parse");
        assert!(options.changed && options.force_gpu && options.dry_run);
        assert!(parse_ci_args(&paths(&["--bogus"])).is_err(), "an unknown option is refused");
    }

    #[test]
    fn the_ci_lock_waits_for_its_holder_and_is_released_when_dropped() {
        use std::sync::mpsc;
        use std::time::Duration;

        let path = std::env::temp_dir().join(format!("z3l-ci-lock-test-{}.lock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let holder = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .expect("the temporary lock file opens");
        holder.try_lock().expect("the holder takes the lock");
        let (started, start_rx) = mpsc::channel();
        let (done, done_rx) = mpsc::channel();
        let waiter_path = path.clone();
        let waiter = std::thread::spawn(move || {
            started.send(()).expect("the waiter announces itself");
            let lock = acquire_ci_lock(&waiter_path).expect("the waiter acquires the lock after release");
            done.send(lock).expect("the waiter hands the lock back");
        });
        start_rx.recv_timeout(Duration::from_secs(2)).expect("the waiter thread started");
        std::thread::sleep(Duration::from_millis(50));
        assert!(
            matches!(done_rx.recv_timeout(Duration::from_millis(50)), Err(mpsc::RecvTimeoutError::Timeout)),
            "the waiter blocks while the holder keeps the lock"
        );
        holder.unlock().expect("the holder releases the lock");
        let acquired = done_rx.recv_timeout(Duration::from_secs(5)).expect("the waiter acquires after release");
        waiter.join().expect("the waiter thread joins");
        drop(acquired);
        let probe =
            OpenOptions::new().read(true).write(true).open(&path).expect("the lock file opens for the release probe");
        probe.try_lock().expect("dropping the acquired file releases the ci lock");
        probe.unlock().expect("the probe releases its own check lock");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_ci_run_serializes_on_a_global_lock_and_every_test_gpu_device_creator_takes_the_gpu_lock() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the workspace root above xtask");
        let source = |relative: &str| std::fs::read_to_string(root.join(relative)).expect("the source file reads");
        fn body<'a>(text: &'a str, needle: &str) -> &'a str {
            let after = text.split_once(needle).map(|(_, rest)| rest).unwrap_or_else(|| panic!("{needle} exists"));
            after.split_once("\n}").map(|(body, _)| body).unwrap_or_else(|| panic!("{needle} has a body"))
        }
        let xtask = source("xtask/src/main.rs");
        let production =
            xtask.split_once("#[cfg(test)]\nmod tests").map(|(production, _)| production).unwrap_or(&xtask);
        assert!(production.contains("z3l-ci.lock"), "heavy ci runs take the machine-wide lock (ADR 0417)");
        assert!(production.contains("acquire_ci_lock"), "the ci lock helper exists");
        assert!(production.contains("CI_LOCK_FILE"), "the ci lock constant exists");
        assert!(production.contains("GPU_TESTS_PAUSED"), "GPU tests have an explicit pause switch");
        assert!(production.contains("name: \"test-gpu\""), "an explicit manual GPU suite command exists");
        assert!(production.contains("name: \"check-changed\""), "the changed-gate alias exists");
        assert!(
            CI_STEPS.iter().all(|(_, args)| !args.contains(&"--ignored")),
            "ordinary ci steps never run ignored GPU tests"
        );
        for suite in GPU_SUITES {
            assert!(suite.args.contains(&"--ignored"), "GPU suite `{}` runs only opt-in ignored tests", suite.name);
        }
        let full = body(&xtask, "fn run_ci_full(");
        assert!(full.contains("full_gpu_selection"), "full ci computes the conditional GPU selection");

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
