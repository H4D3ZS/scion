//! Which layer a crate or file belongs to and what it may depend on, for the `scion_layer` tool.
//!
//! The rules are [`crate::context_layers`]; the dependencies are read from the project's manifests each
//! time, so the answer covers what was edited a moment ago.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::api_index::is_framework_checkout;
use crate::context_layers::{FrameworkLayer, LAYER_KEY, Layer, framework_layer_of, layer_of};
use crate::project_docs::{CrateNode, crate_graph, manifest_string};
use crate::workspace::Workspace;

/// How a crate says its layer when its name does not.
const DECLARE: &str = "none; name one in Cargo.toml: [package.metadata.scion] layer = \"domain|ports|app|state|contract|infra|ui|shell|backend\"";

/// The same for a crate of the framework.
const UNLISTED: &str = "none; add the crate to framework_layer_of in crates/scion-cli/src/context_layers.rs";

/// Crates an answer lists as allowed. More than this is no longer a choice, and the layers say it.
const MAX_ALLOWED: usize = 16;

/// A layer of either scheme.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum AnyLayer {
    Project(Layer),
    Framework(FrameworkLayer),
}

impl AnyLayer {
    fn name(self) -> &'static str {
        match self {
            Self::Project(layer) => layer.name(),
            Self::Framework(layer) => layer.name(),
        }
    }

    fn rule(self) -> &'static str {
        match self {
            Self::Project(layer) => layer.role(),
            Self::Framework(layer) => layer.rule(),
        }
    }

    fn may_use(self) -> Vec<Self> {
        match self {
            Self::Project(layer) => layer.may_use().iter().copied().map(Self::Project).collect(),
            Self::Framework(layer) => layer.may_use().iter().copied().map(Self::Framework).collect(),
        }
    }
}

struct Crate {
    /// Relative to the root; empty for a package at the root.
    dir: String,
    layer: Option<AnyLayer>,
    node: CrateNode,
}

/// The crates of a project and their layers.
struct Scope {
    framework: bool,
    crates: BTreeMap<String, Crate>,
    /// Manifests that name a layer that does not exist.
    unknown: Vec<String>,
}

impl Scope {
    fn load(root: &Path) -> Result<Self, String> {
        let framework = is_framework_checkout(root);
        let real = root.canonicalize().map_err(|e| format!("cannot read {}: {e}", root.display()))?;
        let mut scope = Self { framework, crates: BTreeMap::new(), unknown: Vec::new() };
        for (name, node) in crate_graph(root)? {
            let dir = node.dir.canonicalize().unwrap_or_else(|_| node.dir.clone());
            let dir = dir.strip_prefix(&real).unwrap_or(&dir).to_string_lossy().replace('\\', "/");
            let layer = if framework {
                framework_layer_of(&name, &dir).map(AnyLayer::Framework)
            } else {
                let manifest = std::fs::read_to_string(node.dir.join("Cargo.toml")).unwrap_or_default();
                let declared = manifest_string(&manifest, LAYER_KEY);
                match layer_of(&name, &dir, declared.as_deref()) {
                    Ok(layer) => layer.map(AnyLayer::Project),
                    Err(why) => {
                        scope.unknown.push(format!("{name}: {why}"));
                        None
                    }
                }
            };
            scope.crates.insert(name, Crate { dir, layer, node });
        }
        Ok(scope)
    }

    /// The crates of the project that `name` builds against.
    fn uses(&self, name: &str) -> Vec<&str> {
        let packages = self.crates.get(name).into_iter().flat_map(|krate| &krate.node.dependencies);
        packages.filter(|dep| self.crates.contains_key(*dep)).map(String::as_str).collect()
    }

    fn used_by(&self, name: &str) -> Vec<&str> {
        self.crates.iter().filter(|(_, krate)| krate.node.dependencies.contains(name)).map(|(user, _)| user.as_str()).collect()
    }

    /// Everything that builds against `name`, directly or not: it may use none of them.
    fn above(&self, name: &str) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut queue = vec![name.to_string()];
        while let Some(next) = queue.pop() {
            queue.extend(self.used_by(&next).into_iter().map(str::to_string).filter(|user| found.insert(user.clone())));
        }
        found
    }

    /// The dependencies of `name` that its layer does not allow.
    fn broken(&self, name: &str) -> Vec<String> {
        let Some(krate) = self.crates.get(name) else { return Vec::new() };
        let Some(layer) = krate.layer else { return Vec::new() };
        let allowed = layer.may_use();
        let mut found: Vec<String> = self
            .uses(name)
            .into_iter()
            .filter_map(|dep| self.crates[dep].layer.filter(|used| !allowed.contains(used)).map(|used| (dep, used)))
            .map(|(dep, used)| format!("{name} ({}) -> {dep} ({})", layer.name(), used.name()))
            .collect();
        if matches!(layer, AnyLayer::Project(layer) if !layer.may_use_framework()) {
            let framework = krate.node.dependencies.iter().filter(|dep| is_framework(dep));
            found.extend(framework.map(|dep| format!("{name} ({}) -> {dep} (the framework)", layer.name())));
        }
        found
    }

    /// The crate called `query`, or the one that holds the path `query`.
    fn find(&self, query: &str) -> Option<&str> {
        if let Some((name, _)) = self.crates.get_key_value(query) {
            return Some(name);
        }
        let path = query.trim_start_matches("./").trim_end_matches('/');
        let holds = |dir: &str| dir.is_empty() || path.strip_prefix(dir).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
        let holding = self.crates.iter().filter(|(_, krate)| holds(&krate.dir));
        holding.max_by_key(|(_, krate)| krate.dir.len()).map(|(name, _)| name.as_str())
    }
}

/// `scion`, `scion-ui` and the other crates of the framework, as an app depends on them.
fn is_framework(package: &str) -> bool {
    package == "scion" || package.starts_with("scion-")
}

/// The answer about `query`: a crate of the project, or a path in it, which need not exist yet.
/// Without one, every layer and its crates.
///
/// # Errors
/// When the project cannot be read, `query` leaves it, or no crate holds it.
pub fn report(ws: &Workspace, query: Option<&str>) -> Result<Value, String> {
    let scope = Scope::load(ws.root())?;
    let Some(query) = query.map(str::trim).filter(|q| !q.is_empty()) else { return Ok(overview(&scope)) };
    if !scope.crates.contains_key(query) {
        ws.resolve(query)?;
    }
    let Some(name) = scope.find(query) else {
        let names: Vec<&str> = scope.crates.keys().map(String::as_str).collect();
        return Err(format!("no crate is called `{query}` or holds it; the crates are {}", names.join(" ")));
    };
    let krate = &scope.crates[name];
    let mut out = Map::new();
    out.insert("crate".into(), json!(name));
    if !krate.dir.is_empty() {
        out.insert("dir".into(), json!(krate.dir));
    }
    let undeclared = if scope.framework { UNLISTED } else { DECLARE };
    out.insert("layer".into(), json!(krate.layer.map_or(undeclared, AnyLayer::name)));
    if let Some(layer) = krate.layer {
        out.insert("rule".into(), json!(layer.rule()));
        let allowed = layer.may_use();
        let above = scope.above(name);
        // One that builds against this crate would close a cycle, whatever its layer.
        let crates = scope.crates.iter().filter(|(other, krate)| {
            *other != name && !above.contains(*other) && krate.layer.is_some_and(|layer| allowed.contains(&layer))
        });
        let crates: Vec<&String> = crates.map(|(other, _)| other).collect();
        let mut may = json!({ "layers": allowed.iter().map(|layer| layer.name()).collect::<Vec<_>>() });
        if crates.len() <= MAX_ALLOWED {
            may["crates"] = json!(crates);
        }
        if let AnyLayer::Project(layer) = layer {
            may["scion"] = json!(layer.may_use_framework());
        }
        out.insert("may_depend_on".into(), may);
    }
    out.insert("depends_on".into(), json!(scope.uses(name)));
    out.insert("used_by".into(), json!(scope.used_by(name)));
    let broken = scope.broken(name);
    if !broken.is_empty() {
        out.insert("against_the_rule".into(), json!(broken));
    }
    // An app in one crate keeps its rules in a directory.
    let inside = query.trim_start_matches("./").strip_prefix(&krate.dir).unwrap_or_default();
    if inside.split('/').rev().skip(1).any(|part| part == "domain") {
        out.insert("directory".into(), json!(format!("domain: {}", Layer::Domain.role())));
    }
    Ok(Value::Object(out))
}

/// `crates`, with the plugins as one line when there are many. Each still answers for itself by name.
fn plugins_as_one(crates: &[&str]) -> Vec<String> {
    let is_plugin = |name: &&&str| name.starts_with("scion-plugin-");
    let plugins = crates.iter().filter(is_plugin).count();
    if plugins <= 3 {
        return crates.iter().map(ToString::to_string).collect();
    }
    let others = crates.iter().filter(|name| !is_plugin(name)).map(ToString::to_string);
    others.chain([format!("scion-plugin-* ({plugins})")]).collect()
}

fn overview(scope: &Scope) -> Value {
    let mut layers: BTreeMap<AnyLayer, Vec<&str>> = BTreeMap::new();
    let mut unlayered: Vec<&str> = Vec::new();
    for (name, krate) in &scope.crates {
        match krate.layer {
            Some(layer) => layers.entry(layer).or_default().push(name),
            None => unlayered.push(name),
        }
    }
    let row = |(layer, crates): (AnyLayer, Vec<&str>)| {
        let may: Vec<&str> = layer.may_use().into_iter().map(AnyLayer::name).collect();
        json!({ "layer": layer.name(), "crates": plugins_as_one(&crates).join(" "), "may_depend_on": may.join(" "), "rule": layer.rule() })
    };
    let mut out = json!({ "layers": layers.into_iter().map(row).collect::<Vec<_>>() });
    if !unlayered.is_empty() {
        out["no_layer"] = json!(plugins_as_one(&unlayered));
    }
    let broken: Vec<String> = scope.crates.keys().flat_map(|name| scope.broken(name)).chain(scope.unknown.iter().cloned()).collect();
    out["against_the_rule"] = json!(broken);
    out
}
