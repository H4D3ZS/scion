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
use crate::plugin::parse_toml_scalar;
use crate::project_docs::{CrateNode, Crates, manifest_settings, manifest_string, read_crates};

mod inside;
mod modules;
mod packages;

use packages::{Barred, CONNECTIONS, FRAMEWORK_PART, INTERFACE, PLAIN_KEY, Packages, Reach, built_for, is_barred, outside_domain, resolved, said};

/// What the package called `package` is, if a crate of `layer` may not use it.
fn outside(layer: Layer, apart: bool, package: &str) -> Option<&'static str> {
    outside_domain(package).filter(|what| is_barred(layer, apart, what))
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

/// How to do without a dependency of a crate or module of `from` on one of `to`, which its layer may not have.
const fn way_out(from: Layer, to: Layer) -> &'static str {
    match (from, to) {
        (Layer::Contract, _) => "the contract is plain data: let the side that receives it turn it into its own types",
        (_, Layer::Backend) => "share the rules (`domain`) or what goes over the network (`contract`), and leave the server out",
        (_, Layer::Shell) => "the shell only starts the app and puts it together: move what is needed out of it, inwards",
        (_, Layer::Contract) => "let an infra crate turn what comes over the network into domain types",
        (Layer::Backend, _) => "move what both need to `domain`",
        (_, Layer::Infra) => "say what is needed as a trait (a port), and let the shell hand over what implements it",
        (_, Layer::Ui | Layer::State) => "move what both need inwards, to `app` or `domain`, and let the screen use it from there",
        _ => "move the part that is needed to `domain`, or do this step in an `app` crate",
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
    // Asked once, and only when a crate with something to keep out uses a package from outside.
    let mut categories: Option<Option<BTreeMap<_, _>>> = None;
    let mut own: BTreeMap<&str, Option<Packages>> = BTreeMap::new();
    for Edge { from, layer, to, used, through } in edges(graph, &layers) {
        if let Some(used) = used.filter(|used| !layer.may_depend_on(*used)) {
            let allowed: Vec<&str> = layer.may_use().iter().map(|layer| layer.name()).collect();
            add(Severity::Error, "SCION027", from, format!(
                "`{from}` ({}) depends on `{to}` ({}){through}; a crate of this layer may use only: {}; {}",
                layer.name(), used.name(), allowed.join(", "), way_out(layer, used)
            ));
            continue;
        }
        if let Some(what) = outside(layer, apart, to) {
            add(Severity::Error, "SCION026", from, format!(
                "{} crate `{from}` depends on `{to}`{through}, {what}; {}", layer.name(), why_outside(layer)
            ));
            continue;
        }
        if graph.contains_key(to) || !is_barred(layer, apart, packages::NETWORK) {
            continue;
        }
        let asked = may_ask.then(|| categories.get_or_insert_with(|| said(root)).as_ref()).flatten();
        let (none, plain) = (BTreeMap::new(), plain_packages(&graph[from]));
        let reach = Reach { layer, apart, said: asked.unwrap_or(&none), plain: &plain };
        if reach.ends_at(to) {
            continue;
        }
        if !resolved.contains_key(to) || (may_ask && asked.is_none()) {
            unseen.insert(format!("`{to}` of `{from}`"));
        }
        if let Some(Barred { what, category: Some(category) }) = reach.barred(to) {
            add(Severity::Error, "SCION026", from, format!(
                "{} crate `{from}` depends on `{to}`{through}, {what}; {}{}",
                layer.name(), why_outside(layer), by_category(to, category)
            ));
            continue;
        }
        let Some((way, Barred { what, .. })) = reach.hidden_in(&resolved, to) else { continue };
        let known = own.entry(from).or_insert_with(|| if may_ask { built_for(root, from, &resolved) } else { None });
        let behind = |way: &[String]| format!("`{}`", way.join("` -> `"));
        if let Some(built) = known {
            let Some((way, Barred { what, category })) = reach.hidden_in(built, to) else { continue };
            let last = &way[way.len() - 1];
            let or = match category {
                Some(category) => by_category(last, category),
                None if what == CONNECTIONS => format!("; or ask for `{to}` without the feature that brings `{last}`"),
                None => String::new(),
            };
            add(Severity::Error, "SCION026", from, format!(
                "{} crate `{from}` depends on `{to}`{through}, which is built against {what}: {}; {}{or}",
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
        let why = format!("what {unseen} builds against is not in Cargo.lock, or not all downloaded: run `cargo fetch` once, and check again");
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
        // An exception that nobody is told of is a rule that is not there.
        let plain = |name: &&str| plain_packages(&graph[*name]).into_iter().map(|package| format!("`{package}` of `{name}`")).collect::<Vec<_>>();
        let plain: Vec<String> = layers.keys().flat_map(plain).collect();
        let plain = if plain.is_empty() { String::new() } else { format!("; called plain in Cargo.toml: {}", plain.join(", ")) };
        let detail = format!("the dependencies of {checked} crates with a layer (SCION026, SCION027){plain}");
        GateCheck::ran("layers", ok, detail)
    };
    let judged = judged.unless_unread(&crates.unread, diagnostics);
    let [modules, limits] = inside::check_inside(&inside::Project { root, graph, layers: &layers, apart }, diagnostics);
    [judged, read, modules, limits]
}

/// The packages that the manifest of `node` calls plain, each with a reason.
fn plain_packages(node: &CrateNode) -> BTreeSet<String> {
    let manifest = fs::read_to_string(node.dir.join("Cargo.toml")).unwrap_or_default();
    let settings = manifest_settings(&manifest).into_iter();
    settings
        .filter_map(|(path, reason)| Some((path.strip_prefix(PLAIN_KEY)?.to_string(), parse_toml_scalar(&reason).ok()?)))
        .filter(|(_, reason)| !reason.trim().is_empty())
        .map(|(package, _)| package)
        .collect()
}

/// Why a package nobody knows by name was taken for something, and what to do if it is not that.
fn by_category(package: &str, category: &str) -> String {
    let table = PLAIN_KEY.trim_end_matches('.');
    format!(
        ". `{package}` puts itself in the category `{category}`; if it does no such work, say so in this Cargo.toml: \
         [{table}] {package} = \"why it is harmless\""
    )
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
