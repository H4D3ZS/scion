//! SCION026 and SCION027 inside a crate, where Cargo has no edge to show: the modules of a crate that have
//! a layer, and the disk and the network of `std`. And the limits a project sets for itself: SCION029 for
//! modules that use each other in a circle, SCION030 for long files.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::modules::{ROOT, Source, circles, read_source};
use super::{Edge, edges, outside, relative, way_out, why_outside};
use crate::check::{CheckDiagnostic, GateCheck, Severity, Skip};
use crate::context_layers::{Layer, MODULES_KEY, module_layer};
use crate::plugin::parse_toml_scalar;
use crate::project_docs::{CrateNode, manifest_settings};

/// Where the root manifest sets the limits: of the workspace, or of an app that is one crate.
const LIMITS_KEYS: [&str; 2] = ["workspace.metadata.scion.limits.", "package.metadata.scion.limits."];

/// What reaches the system a program runs on. Cargo does not see `std`.
const SYSTEM: &[&str] = &[
    "std::fs", "std::net", "std::process", "std::env", "tokio::fs", "tokio::net", "tokio::process",
];

/// The parts of the framework that do the work of an infra crate.
const FRAMEWORK_DATA: &[&str] = &["scion::net", "scion::storage", "scion_net", "scion_platform::storage"];

/// What a widget is while it is built. Whoever has one draws.
const WIDGET: &str = "NodeBuilder";

/// What the manifest at the root allows. A limit that is not there is not checked.
#[derive(Default)]
struct Limits {
    file_lines: Option<usize>,
    module_cycles: Option<usize>,
    unread: Vec<String>,
}

impl Limits {
    fn read(root: &Path) -> Self {
        let mut limits = Self::default();
        let manifest = fs::read_to_string(root.join("Cargo.toml")).unwrap_or_default();
        for (path, value) in manifest_settings(&manifest) {
            let Some(key) = LIMITS_KEYS.iter().find_map(|table| path.strip_prefix(table)) else { continue };
            let limit = match key {
                "file_lines" => &mut limits.file_lines,
                "module_cycles" => &mut limits.module_cycles,
                _ => {
                    limits.unread.push(format!("`{path}` is no limit; there are file_lines and module_cycles"));
                    continue;
                }
            };
            match value.replace('_', "").parse() {
                Ok(number) => *limit = Some(number),
                Err(_) => limits.unread.push(format!("`{path}` is not a number: {value}")),
            }
        }
        limits
    }

    fn are_set(&self) -> bool {
        self.file_lines.is_some() || self.module_cycles.is_some() || !self.unread.is_empty()
    }
}

/// The crates of a project, for the rules about what is in them.
pub(super) struct Project<'a> {
    pub(super) root: &'a Path,
    pub(super) graph: &'a BTreeMap<String, CrateNode>,
    /// The crates that have a layer.
    pub(super) layers: &'a BTreeMap<&'a str, Layer>,
    /// Whether infrastructure has crates of its own here, so that no other should do its work.
    pub(super) apart: bool,
}

/// Checks what is in the crates, and gives the lines `modules` and `limits` of the receipt.
pub(super) fn check_inside(project: &Project, diagnostics: &mut Vec<CheckDiagnostic>) -> [GateCheck; 2] {
    let limits = Limits::read(project.root);
    let (mut found, mut over) = (Vec::new(), Vec::new());
    let (mut unread, mut unread_for_limits) = (Vec::new(), limits.unread.clone());
    let (mut judged, mut files, mut around) = (0usize, 0usize, Vec::new());
    for (name, node) in project.graph {
        let manifest = fs::read_to_string(node.dir.join("Cargo.toml")).unwrap_or_default();
        let settings = manifest_settings(&manifest).into_iter();
        let declared: Vec<(String, String)> = settings
            .filter_map(|(path, value)| {
                let module = path.strip_prefix(MODULES_KEY)?.strip_prefix('.')?.to_string();
                Some((module, parse_toml_scalar(&value).unwrap_or(value)))
            })
            .collect();
        let has_layers = project.layers.contains_key(name.as_str()) || !declared.is_empty();
        if !has_layers && !limits.are_set() {
            continue;
        }
        let source = read_source(&node.dir, &manifest);
        if has_layers {
            judged += 1;
            unread.extend(source.unread.iter().cloned());
            check_modules(project, name, &declared, &source, &mut found);
        }
        if limits.are_set() {
            files += source.files.len();
            unread_for_limits.extend(source.unread.iter().cloned());
            for (file, lines) in &source.files {
                if let Some(most) = limits.file_lines.filter(|most| lines > most) {
                    let message = format!("{lines} lines, and Cargo.toml allows {most} (file_lines): split it by what its parts are for");
                    over.push(finding("SCION030", project.root, file, message));
                }
            }
            around.extend(circles(&source.modules).into_iter().map(|circle| (name, source.modules[&circle[0]].file.clone(), circle)));
        }
    }
    let circles = around.len();
    if let Some(most) = limits.module_cycles.filter(|most| circles > *most) {
        over.extend(around.iter().map(|(name, file, circle)| {
            finding("SCION029", project.root, file, format!(
                "modules of `{name}` use each other in a circle: `{}`. The project has {circles} such, and Cargo.toml \
                 allows {most} (module_cycles): move what both need into a module of its own",
                circle.join("` -> `")
            ))
        }));
    }

    let modules = if judged == 0 {
        GateCheck::skipped("modules", Skip::NothingToCheck, "no crate has a layer, and none declares one for a module (SCION026, SCION027)")
    } else {
        let detail = format!("the modules of {judged} crates with a layer, and what they use of `std` (SCION026, SCION027)");
        GateCheck::ran("modules", found.is_empty(), detail)
    };
    let kept = if limits.are_set() {
        let said = |limit: Option<usize>| limit.map_or("no limit".to_string(), |most| format!("at most {most}"));
        GateCheck::ran("limits", over.is_empty(), format!(
            "{files} files, lines: {} (SCION030); {circles} circles of modules, allowed: {} (SCION029)",
            said(limits.file_lines), said(limits.module_cycles)
        ))
    } else {
        let why = "Cargo.toml has no [workspace.metadata.scion.limits] (SCION029, SCION030)";
        GateCheck::skipped("limits", Skip::NothingToCheck, why)
    };
    diagnostics.extend(found);
    diagnostics.extend(over);
    [modules.unless_unread(&unread, diagnostics), kept.unless_unread(&unread_for_limits, diagnostics)]
}

fn finding(code: &str, root: &Path, file: &Path, message: String) -> CheckDiagnostic {
    CheckDiagnostic { severity: Severity::Error, code: code.to_string(), file: relative(root, file), message }
}

/// The rules about the crate `name`, whose manifest gives the modules in `declared` a layer.
fn check_modules(
    project: &Project,
    name: &str,
    declared: &[(String, String)],
    source: &Source,
    found: &mut Vec<CheckDiagnostic>,
) {
    let own = project.layers.get(name).copied();
    let manifest = project.graph[name].dir.join("Cargo.toml");
    let mut named: BTreeMap<&str, Layer> = BTreeMap::new();
    for (module, layer) in declared {
        let problem = match Layer::parse(layer) {
            None => format!("`{layer}` is not a layer; the layers are {}", Layer::ALL.map(Layer::name).join(", ")),
            Some(_) if module == ROOT || !source.modules.contains_key(module) => {
                format!("`{name}` has no module `{module}`, so nothing would be held to that layer")
            }
            Some(layer) => {
                named.insert(module, layer);
                continue;
            }
        };
        found.push(finding("SCION027", project.root, &manifest, format!("[{MODULES_KEY}] {module}: {problem}")));
    }
    // The nearest name in the manifest, or else what the name of the outermost module says.
    let layer_of = |module: &str| {
        let mut at = module;
        loop {
            if let Some(layer) = named.get(at) {
                return Some(*layer);
            }
            match at.rsplit_once("::") {
                Some((parent, _)) => at = parent,
                None => return module_layer(own?, at),
            }
        }
    };
    let layers: BTreeMap<&str, Layer> =
        source.modules.keys().filter_map(|module| Some((module.as_str(), layer_of(module)?))).collect();

    // The root names every module, so it hides none, and what is behind it is not what its user depends on.
    let graph: BTreeMap<String, CrateNode> = source
        .modules
        .iter()
        .filter(|(module, _)| *module != ROOT || layers.contains_key(ROOT))
        .map(|(module, inside)| (module.clone(), CrateNode { dir: inside.file.clone(), dependencies: inside.uses.clone() }))
        .collect();
    let shown = |module: &str| if module == ROOT { "the crate root".to_string() } else { format!("`{module}`") };
    for Edge { from, layer, to, used, through } in edges(&graph, &layers) {
        let Some(used) = used.filter(|used| !layer.may_depend_on(*used)) else { continue };
        let allowed: Vec<&str> = layer.may_use().iter().map(|layer| layer.name()).collect();
        found.push(finding("SCION027", project.root, &graph[from].dir, format!(
            "{} ({}) of `{name}` uses {} ({}){through}; a module of this layer may use only: {}; {}",
            shown(from), layer.name(), shown(to), used.name(), allowed.join(", "), way_out(layer, used)
        )));
    }

    for (module, inside) in &source.modules {
        let of_module = layers.get(module.as_str()).copied();
        let Some(layer) = of_module.or(own) else { continue };
        if layer == Layer::State && inside.words.contains(WIDGET) {
            found.push(finding("SCION027", project.root, &inside.file, format!(
                "{} (state) of `{name}` has a `{WIDGET}`, so it draws: say what is shown here, and how in a screen",
                shown(module)
            )));
        }
        for path in &inside.outside {
            let Some(what) = barred(layer, of_module != own, project.apart, path) else { continue };
            found.push(finding("SCION026", project.root, &inside.file, format!(
                "{} ({}) of `{name}` uses `{path}`, {what}; {}", shown(module), layer.name(), why_outside(layer)
            )));
        }
    }

    // `#[path]` and `include!` can compile a file of another crate, and no manifest says so.
    for file in source.files.keys() {
        let crates = project.graph.iter().filter_map(|(name, node)| Some((name.as_str(), node.dir.canonicalize().ok()?)));
        let holding = crates.filter(|(_, dir): &(&str, PathBuf)| file.starts_with(dir));
        let Some((owner, _)) = holding.max_by_key(|(_, dir)| dir.components().count()) else { continue };
        let (Some(layer), Some(used)) = (own, project.layers.get(owner).copied()) else { continue };
        if owner != name && !layer.may_depend_on(used) {
            found.push(finding("SCION027", project.root, file, format!(
                "`{name}` ({}) compiles this file of `{owner}` ({}) as its own, against the layers", layer.name(), used.name()
            )));
        }
    }
}

/// What `path` is, if code of `layer` may not use it. `crates_too` when no manifest is held to that layer.
fn barred(layer: Layer, crates_too: bool, apart: bool, path: &str) -> Option<&'static str> {
    let is_one_of = |names: &[&str]| {
        names.iter().any(|name| path.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with("::")))
    };
    let is_inner = matches!(layer, Layer::Domain | Layer::Ports | Layer::Contract);
    let is_middle = matches!(layer, Layer::App | Layer::State | Layer::Ui);
    if is_one_of(SYSTEM) && (is_inner || (is_middle && apart)) {
        return Some("the disk, the network or the system itself");
    }
    if is_one_of(FRAMEWORK_DATA) && is_middle && apart {
        return Some("the framework's network or storage");
    }
    let package = path.split("::").next().unwrap_or(path);
    if crates_too { outside(layer, apart, package) } else { None }
}
