//! SCION026 and SCION027: which crate depends on which, read from the manifests. What the modules of a
//! crate use, and the limits a project sets itself, is in [`inside`].
//!
//! What a layer is and what it may use is defined in [`crate::context_layers`]. A crate without a
//! layer does not hide what is behind it: its dependencies count as those of the crate that uses it.
//! Dev-dependencies and build-dependencies are left out, because neither is in the app.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::Path;

use super::{CheckDiagnostic, GateCheck, Severity, Skip};
use crate::context_layers::{LAYER_KEY, Layer, framework_layer_of, layer_of};
use crate::project_docs::{CrateNode, Crates, manifest_string, read_crates};

mod inside;
mod modules;

/// The crates of the framework. An app can have a `scion-something` of its own.
const FRAMEWORK: &[&str] = &[
    "scion", "scion-agent-cockpit", "scion-agent-protocol", "scion-ai", "scion-android", "scion-cli", "scion-codesign",
    "scion-core", "scion-framework", "scion-ios", "scion-ios-deploy", "scion-layout", "scion-net", "scion-ota",
    "scion-platform", "scion-plugin", "scion-router", "scion-ui", "scion-wasm-abi", "scion-web",
];

/// Bindings to UIKit, Android and the browser. A name also stands for the crates that extend it:
/// `objc2` for `objc2-ui-kit`.
const NATIVE: &[&str] = &[
    "objc", "objc2", "block2", "jni", "ndk", "android-activity", "web-sys", "js-sys", "wasm-bindgen", "cocoa",
    "core-foundation", "core-graphics", "uikit-sys", "icrate", "security-framework", "android-logger",
];
const PLATFORM: &str = "a binding to the platform's own API";
const FRAMEWORK_PART: &str = "part of the Scion framework";
const NETWORK: &str = "an HTTP library";
const DATA: &str = "a database library";
const INTERFACE: &str = "a user interface library";

/// HTTP clients and servers.
const HTTP: &[&str] = &[
    "reqwest", "ureq", "hyper", "isahc", "surf", "attohttpc", "minreq", "curl", "awc", "h2", "h3", "quinn",
    "tungstenite", "tokio-tungstenite", "tonic", "graphql-client", "axum", "actix-web", "warp", "rocket", "tide",
    "poem", "salvo", "tiny-http", "ehttp", "gloo-net", "async-tungstenite", "wreq", "octocrab", "cynic", "oauth2",
    "aws-config", "aws-sdk", "pingora", "async-graphql",
];

/// Database drivers, embedded stores and the layers over them.
const DATABASE: &[&str] = &[
    "rusqlite", "libsqlite3-sys", "sqlite", "sqlx", "diesel", "sea-orm", "libsql", "turso", "postgres",
    "tokio-postgres", "mysql", "mysql-async", "mongodb", "redis", "surrealdb", "duckdb", "scylla", "elasticsearch",
    "sled", "redb", "rocksdb", "heed", "fjall", "native-db", "lmdb", "gluesql", "limbo", "persy",
    "polodb", "cozo", "bonsaidb", "firestore", "deadpool", "bb8", "r2d2", "object-store", "keyring",
];

/// Other user interfaces.
const SCREENS: &[&str] = &[
    "egui", "eframe", "iced", "dioxus", "slint", "leptos", "yew", "sycamore", "tauri", "gtk", "gtk4", "gpui", "xilem",
    "makepad-widgets", "ratatui", "crossterm", "winit", "wgpu",
];

/// What `package` is, if a crate of `layer` may not use it. A project that has no infra crate has not asked
/// for its infrastructure to be kept `apart`, and a screen may fetch what it shows. For a server, see [`built_into`].
fn outside(layer: Layer, apart: bool, package: &str) -> Option<&'static str> {
    let what = outside_domain(package)?;
    let is_barred = match layer {
        Layer::Domain | Layer::Ports | Layer::Contract => true,
        Layer::App | Layer::State | Layer::Ui => apart && (what == NETWORK || what == DATA),
        Layer::Infra | Layer::Shell | Layer::Backend => false,
    };
    is_barred.then_some(what)
}

/// Why, and what to do about it.
const fn why_outside(layer: Layer) -> &'static str {
    match layer {
        Layer::Ports => "a port says what is needed, not how it is done: move that code to the infra crate behind it",
        Layer::Contract => {
            "a server in another language has the contract and none of this: move that code to the side that needs it"
        }
        Layer::App | Layer::State | Layer::Ui => {
            "this project has infra crates for that: move that code to one, behind a port"
        }
        _ => {
            "the rules must build and be tested without it: move that code to an infra crate, or to the screen \
             that uses it"
        }
    }
}

/// What of the app is built into the server `name`, however far down, with the crates that lead there. A
/// crate that may have no framework itself answers for that alone.
fn built_into(graph: &BTreeMap<String, CrateNode>, layers: &BTreeMap<&str, Layer>, name: &str) -> Option<(Vec<String>, &'static str)> {
    let mut seen = BTreeSet::from([name.to_string()]);
    let mut ways = VecDeque::from([vec![name.to_string()]]);
    while let Some(way) = ways.pop_front() {
        for to in graph.get(way.last()?).into_iter().flat_map(|node| &node.dependencies) {
            if !seen.insert(to.clone()) {
                continue;
            }
            let way: Vec<String> = way.iter().chain([to]).cloned().collect();
            match outside_domain(to).filter(|what| [FRAMEWORK_PART, INTERFACE].contains(what)) {
                Some(what) => return Some((way, what)),
                None if matches!(layers.get(to.as_str()), Some(Layer::Domain | Layer::Ports | Layer::Contract)) => {}
                None => ways.push_back(way),
            }
        }
    }
    None
}

/// What `package` is, if a domain crate may not use it.
fn outside_domain(package: &str) -> Option<&'static str> {
    let package = package.replace('_', "-");
    let is_one_of = |names: &[&str]| {
        names.iter().any(|name| package.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with('-')))
    };
    if FRAMEWORK.contains(&package.as_str()) {
        Some(FRAMEWORK_PART)
    } else if is_one_of(NATIVE) {
        Some(PLATFORM)
    } else if is_one_of(HTTP) {
        Some(NETWORK)
    } else if is_one_of(DATABASE) {
        Some(DATA)
    } else if is_one_of(SCREENS) {
        Some(INTERFACE)
    } else {
        None
    }
}

/// A dependency of a crate with a layer.
struct Edge<'a, L> {
    from: &'a str,
    layer: L,
    to: &'a str,
    /// The layer of `to`, if it has one.
    used: Option<L>,
    /// The crates without a layer that lead to `to`, as a remark.
    through: String,
}

/// What the crates in `layers` depend on. A crate without a layer is followed to its own dependencies.
fn edges<'a, L: Copy>(graph: &'a BTreeMap<String, CrateNode>, layers: &BTreeMap<&'a str, L>) -> Vec<Edge<'a, L>> {
    let mut found = Vec::new();
    for (&from, &layer) in layers {
        let mut seen = BTreeSet::from([from]);
        let mut pending = vec![(from, Vec::new())];
        while let Some((name, through)) = pending.pop() {
            for to in graph.get(name).into_iter().flat_map(|node| &node.dependencies).map(String::as_str) {
                if !seen.insert(to) {
                    continue;
                }
                let used = layers.get(to).copied();
                let remark = if through.is_empty() { String::new() } else { format!(" (through `{}`)", through.join("` and `")) };
                found.push(Edge { from, layer, to, used, through: remark });
                if used.is_none() {
                    pending.push((to, through.iter().copied().chain([to]).collect()));
                }
            }
        }
    }
    found
}

/// What packages build against, by name. Versions of one package are taken together.
type Packages = BTreeMap<String, BTreeSet<String>>;

/// The packages in the `Cargo.lock` of the workspace `root` is in; none when nothing was resolved yet. It
/// holds what any crate of the workspace asks for, so it says what a package may build against for one of them.
fn resolved(root: &Path) -> Packages {
    let mut packages = Packages::new();
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let lock = root.ancestors().find_map(|dir| fs::read_to_string(dir.join("Cargo.lock")).ok()).unwrap_or_default();
    for package in lock.split("[[package]]").skip(1) {
        // `name = "x"`, and ` "x",` or ` "x 1.0.0",` for each dependency.
        let quoted = |line: &str| line.split('"').nth(1).and_then(|text| text.split(' ').next()).map(str::to_string);
        let Some(name) = package.lines().find(|line| line.starts_with("name = ")).and_then(quoted) else { continue };
        packages.entry(name).or_default().extend(package.lines().filter(|line| line.starts_with(" \"")).filter_map(quoted));
    }
    packages
}

/// The shortest way from the package `from`, which is not of the project, to one that a domain crate may
/// not use. Bindings to a platform do not count: a clock or a random number needs them on some target.
fn hidden_in(resolved: &Packages, from: &str) -> Option<(Vec<String>, &'static str)> {
    let mut seen = BTreeSet::from([from.to_string()]);
    let mut ways = VecDeque::from([vec![from.to_string()]]);
    while let Some(way) = ways.pop_front() {
        for to in resolved.get(way.last()?).into_iter().flatten() {
            if !seen.insert(to.clone()) {
                continue;
            }
            let way: Vec<String> = way.iter().chain([to]).cloned().collect();
            match outside_domain(to) {
                Some(what) if what != PLATFORM => return Some((way, what)),
                _ => ways.push_back(way),
            }
        }
    }
    None
}

/// The part of `resolved` that is built for the crate `name` alone, on some target. Another crate can turn on
/// a feature of a package they share, such as the database types of a decimal number. None when Cargo cannot say.
fn built_for(root: &Path, name: &str, resolved: &Packages) -> Option<Packages> {
    let out = std::process::Command::new("cargo")
        .args(["tree", "--package", name, "--edges", "normal", "--target", "all", "--prefix", "none", "--format", "{p}"])
        .args(["--offline", "--locked"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|out| out.status.success())?;
    let text = String::from_utf8_lossy(&out.stdout);
    let built: BTreeSet<&str> = text.lines().filter_map(|line| line.split(' ').next()).collect();
    let within = resolved.iter().filter(|(package, _)| built.contains(package.as_str()));
    let only = |used: &BTreeSet<String>| used.iter().filter(|to| built.contains(to.as_str())).cloned().collect();
    Some(within.map(|(package, used)| (package.clone(), only(used))).collect())
}

/// Checks the crates of the project at `root`, and says how much there was to check and whether that was all.
/// Cargo is asked which crates there are, unless `not_asked` says why it must not be. Then, and when it cannot
/// answer, the manifests are read here, and what cannot be read is reported beside what was found.
pub(super) fn check_layers(
    root: &Path,
    not_asked: Option<(Skip, &str)>,
    diagnostics: &mut Vec<CheckDiagnostic>,
) -> [GateCheck; 4] {
    let known = if not_asked.is_none() { cargo_graph(root) } else { None };
    let may_ask = known.is_some();
    let mut read = match (&known, not_asked) {
        (Some(graph), _) => {
            let detail = format!("`layers` saw all {} crates Cargo has here (SCION026, SCION027)", graph.len());
            GateCheck::ran("crates_read", true, detail)
        }
        (None, Some((skip, why))) => GateCheck::skipped("crates_read", skip, why),
        (None, None) => {
            let why = "`cargo metadata` failed, so nothing says how many crates there are (SCION026, SCION027)";
            GateCheck::skipped("crates_read", Skip::NotRun, why)
        }
    };
    let crates = match known.map_or_else(|| read_crates(root), |graph| Ok(Crates { graph, unread: Vec::new() })) {
        Ok(crates) => crates,
        Err(e) => {
            let none = GateCheck::ran("layers", true, "no crate was looked at (SCION026, SCION027)");
            let [modules, limits] =
                ["modules", "limits"].map(|name| GateCheck::skipped(name, Skip::NotRun, "no crate could be read"));
            return [none.unless_unread(&[e], diagnostics), read, modules, limits];
        }
    };
    let graph = &crates.graph;
    let before = diagnostics.len();
    let dirs: BTreeMap<&str, String> = graph.iter().map(|(name, node)| (name.as_str(), relative(root, &node.dir))).collect();
    let mut add = |severity, code: &str, name: &str, message: String| {
        let file = Path::new(&dirs[name]).join("Cargo.toml").to_string_lossy().replace('\\', "/");
        diagnostics.push(CheckDiagnostic { severity, code: code.to_string(), file, message });
    };
    let mut unseen = BTreeSet::new();

    let mut layers: BTreeMap<&str, Layer> = BTreeMap::new();
    for (&name, dir) in &dirs {
        let manifest = fs::read_to_string(graph[name].dir.join("Cargo.toml")).unwrap_or_default();
        match layer_of(name, dir, manifest_string(&manifest, LAYER_KEY).as_deref()) {
            Ok(layer) => layers.extend(layer.map(|layer| (name, layer))),
            Err(e) => add(Severity::Error, "SCION027", name, format!("[package.metadata.scion] layer: {e}")),
        }
    }
    let apart = layers.values().any(|layer| *layer == Layer::Infra);
    let resolved = resolved(root);
    let mut own: BTreeMap<&str, Option<Packages>> = BTreeMap::new();
    for Edge { from, layer, to, used, through } in edges(graph, &layers) {
        if let Some(used) = used.filter(|used| !layer.may_depend_on(*used)) {
            let allowed: Vec<&str> = layer.may_use().iter().map(|layer| layer.name()).collect();
            add(Severity::Error, "SCION027", from, format!(
                "`{from}` ({}) depends on `{to}` ({}){through}; a crate of this layer may use only: {}",
                layer.name(), used.name(), allowed.join(", ")
            ));
        } else if let Some(what) = outside(layer, apart, to) {
            add(Severity::Error, "SCION026", from, format!(
                "{} crate `{from}` depends on `{to}`{through}, {what}; {}", layer.name(), why_outside(layer)
            ));
        } else if matches!(layer, Layer::Domain | Layer::Ports | Layer::Contract) && !graph.contains_key(to) {
            if !resolved.contains_key(to) {
                unseen.insert(format!("`{to}` of `{from}`"));
            }
            let Some((way, what)) = hidden_in(&resolved, to) else { continue };
            let known = own.entry(from).or_insert_with(|| if may_ask { built_for(root, from, &resolved) } else { None });
            let behind = |way: &[String]| format!("`{}`", way.join("` -> `"));
            if let Some(built) = known {
                let Some((way, what)) = hidden_in(built, to) else { continue };
                add(Severity::Error, "SCION026", from, format!(
                    "{} crate `{from}` depends on `{to}`{through}, which is built against {what}: {}; {}",
                    layer.name(), behind(&way), why_outside(layer)
                ));
            } else {
                unseen.insert(format!("`{to}` of `{from}`"));
                add(Severity::Warning, "SCION026", from, format!(
                    "{} crate `{from}` depends on `{to}`{through}, which may be built against {what}: {}. Cargo.lock \
                     has it for some crate of the workspace; `cargo tree -p {from}` tells whether for this one",
                    layer.name(), behind(&way)
                ));
            }
        }
    }
    for (&name, _) in layers.iter().filter(|(_, layer)| **layer == Layer::Backend) {
        if let Some((way, what)) = built_into(graph, &layers, name) {
            add(Severity::Error, "SCION026", name, format!(
                "server `{name}` is built with `{}`, {what}: `{}`; it must build and be deployed without the app: give \
                 it infra crates of its own, and share `domain` and the contract",
                way[way.len() - 1], way.join("` -> `")
            ));
        }
    }
    if may_ask && !unseen.is_empty() {
        let unseen = unseen.into_iter().collect::<Vec<_>>().join(", ");
        let why = format!("what {unseen} builds against is not in Cargo.lock, or not downloaded: build once, and check again");
        read = GateCheck::skipped("crates_read", Skip::NotRun, format!("{why}. Otherwise {}", read.detail));
    }

    // The framework's own crates have layers of their own.
    let mut framework = BTreeMap::new();
    if root.join("crates/scion-core").is_dir() {
        for (&name, dir) in &dirs {
            match framework_layer_of(name, dir) {
                Some(layer) => {
                    framework.insert(name, layer);
                }
                None => add(Severity::Error, "SCION027", name, format!(
                    "`{name}` has no layer in the framework: give it one in crates/scion-cli/src/context_layers.rs"
                )),
            }
        }
    }
    for Edge { from, layer, to, used, through } in edges(graph, &framework) {
        if let Some(used) = used.filter(|used| !layer.may_use().contains(used)) {
            add(Severity::Error, "SCION027", from, format!(
                "`{from}` ({}) depends on `{to}` ({}){through}, against the framework's layers: {}",
                layer.name(), used.name(), layer.rule()
            ));
        }
    }

    let checked = layers.keys().chain(framework.keys()).collect::<BTreeSet<_>>().len();
    let ok = diagnostics[before..].iter().all(|found| found.severity != Severity::Error);
    let judged = if ok && checked == 0 {
        GateCheck::skipped("layers", Skip::NothingToCheck, "no crate has a layer (SCION026, SCION027)")
    } else {
        let detail = format!("the dependencies of {checked} crates with a layer (SCION026, SCION027)");
        GateCheck::ran("layers", ok, detail)
    };
    let judged = judged.unless_unread(&crates.unread, diagnostics);
    let [modules, limits] = inside::check_inside(&inside::Project { root, graph, layers: &layers, apart }, diagnostics);
    [judged, read, modules, limits]
}

/// The crates Cargo has at `root`, which can be part of a larger workspace. None when it cannot say.
fn cargo_graph(root: &Path) -> Option<BTreeMap<String, CrateNode>> {
    let (metadata, inside) = (crate::release_audit::cargo_metadata(root)?, root.canonicalize().ok()?);
    let mut graph = BTreeMap::new();
    for package in metadata["packages"].as_array()? {
        let dir = Path::new(package["manifest_path"].as_str()?).parent()?.canonicalize().ok()?;
        if !dir.starts_with(&inside) {
            continue;
        }
        let dependencies = package["dependencies"].as_array()?.iter();
        // Those of tests and of the build script have a kind.
        let dependencies = dependencies.filter(|dependency| dependency["kind"].is_null());
        let dependencies = dependencies.map(|dependency| dependency["name"].as_str().map(str::to_string));
        graph.insert(package["name"].as_str()?.to_string(), CrateNode { dir, dependencies: dependencies.collect::<Option<_>>()? });
    }
    (!graph.is_empty()).then_some(graph)
}

/// `dir` from `root`, with `/` on every system; empty for `root` itself.
fn relative(root: &Path, dir: &Path) -> String {
    let inside = |root: &Path, dir: &Path| dir.strip_prefix(root).ok().map(Path::to_path_buf);
    inside(root, dir)
        .or_else(|| inside(&root.canonicalize().ok()?, dir))
        .unwrap_or_else(|| dir.to_path_buf())
        .to_string_lossy()
        .replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_crate_of_the_framework_is_outside_the_domain() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for dir in fs::read_dir(crates).unwrap().flatten() {
            let Ok(manifest) = fs::read_to_string(dir.path().join("Cargo.toml")) else { continue };
            let name = manifest_string(&manifest, "package.name").unwrap();
            assert!(outside_domain(&name).is_some(), "{name} is missing from FRAMEWORK");
        }
    }

    #[test]
    fn a_name_that_only_looks_like_one_is_allowed() {
        for package in ["reqwest", "objc2-ui-kit", "sqlx-core", "tiny_http", "scion", "jni-sys"] {
            assert!(outside_domain(package).is_some(), "{package}");
        }
        for package in ["serde", "thiserror", "scion-cart-rules", "core", "ui", "net", "hyperloglog", "currency", "rust-decimal", ""] {
            assert_eq!(outside_domain(package), None, "{package}");
        }
    }

    #[test]
    fn a_package_from_outside_does_not_hide_what_it_builds_against() {
        let root = std::env::temp_dir().join(format!("scion-layers-lock-{}", std::process::id()));
        let write = |file: &str, text: &str| {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write("Cargo.toml", "[workspace]\nmembers = [\"crates/domain\"]\n");
        // A crate that Cargo would build: without a root its modules cannot be read, and that is no pass.
        write("crates/domain/src/lib.rs", "");
        write(
            "crates/domain/Cargo.toml",
            "[package]\nname = \"domain\"\n[dependencies]\nrates = \"1\"\nchrono = \"0.4\"\n[dev-dependencies]\nmock = \"1\"\n",
        );
        let package = |name: &str, used: &str| format!("[[package]]\nname = \"{name}\"\ndependencies = [\n{used}]\n\n");
        // As Cargo writes it, with the dev-dependencies of a member among the others.
        let harmless = package("domain", " \"chrono\",\n \"mock\",\n \"rates\",\n")
            + &package("chrono", " \"js-sys\",\n")
            + &package("mock", " \"axum\",\n");
        let hidden = package("rates", " \"client 0.3.1\",\n") + &package("client", " \"reqwest\",\n");
        let findings = |lock: &str| {
            write("Cargo.lock", lock);
            let mut found = Vec::new();
            check_layers(&root, Some((Skip::NotAskedFor, "a test")), &mut found);
            // Only Cargo could say whether it is so for this crate.
            assert!(found.iter().all(|d| d.severity == Severity::Warning), "{found:?}");
            found.into_iter().map(|d| d.message).collect::<Vec<_>>()
        };
        assert_eq!(findings(&harmless), Vec::<String>::new());
        let found = findings(&(harmless + &hidden));
        assert!(found.len() == 1 && found[0].contains("an HTTP library: `rates` -> `client` -> `reqwest`"), "{found:?}");
        let _ = fs::remove_dir_all(&root);
    }
}
