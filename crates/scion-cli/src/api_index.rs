//! Reads the framework's Rust source and lists the public API an app can name, for `scion api`.
//!
//! `build.rs` includes this file and runs [`build_index`] over the sibling crates, so an installed
//! CLI carries the API of the sources it was built from. It must therefore use `std` only.
//!
//! Every module is scanned, then paths are resolved from the `scion` facade through `pub mod`,
//! `pub use`, aliases and globs. An item no app can reach is not listed.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

/// Separates the fields of one record.
const FIELD: char = '\x1f';
/// Stands for a newline inside a field.
const NEWLINE: char = '\x1e';
/// Longest signature kept, in bytes. Longer ones are large enums, whose variants are items too.
const MAX_SIGNATURE: usize = 600;

/// One public API item.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApiItem {
    /// The shortest path an app can write (`scion::prelude::NodeBuilder::on_tap`).
    pub path: String,
    /// `struct`, `enum`, `trait`, `fn`, `method`, `field`, `variant`, `const`, `type`, `macro` or
    /// `module`.
    pub kind: String,
    /// The declaration, without its body.
    pub signature: String,
    /// Doc comment, without its code examples.
    pub docs: String,
    /// Source file, relative to the framework checkout.
    pub file: String,
    /// 1-based line of the declaration.
    pub line: usize,
    /// Cargo features and `cfg`s that must hold and are not on by default.
    pub requires: String,
    /// `EventKind` variants the body binds, for looking up which hosts deliver them.
    pub events: String,
    /// For a trait, the framework types that implement it: their values have its methods.
    pub implementors: String,
    /// A compiled example that uses the item.
    pub snippet: String,
    /// Where `snippet` comes from.
    pub snippet_source: String,
}

impl ApiItem {
    /// The last path segment.
    #[must_use]
    pub fn name(&self) -> &str {
        self.path.rsplit("::").next().unwrap_or(&self.path)
    }

    /// `Parent::name` for a method, field or variant; the name alone otherwise.
    #[must_use]
    pub fn short_name(&self) -> &str {
        if !matches!(self.kind.as_str(), "method" | "field" | "variant") {
            return self.name();
        }
        let mut cuts = self.path.rmatch_indices("::");
        cuts.next();
        cuts.next().map_or(self.path.as_str(), |(at, _)| &self.path[at + 2..])
    }
}

/// Which hosts implement one capability, read from the host's own source.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Capability {
    /// `sdk`, `event`, `op`, `motion` or `motion-verified`.
    pub area: String,
    /// Module, event, op or table row.
    pub name: String,
    /// iOS state.
    pub ios: String,
    /// Android state.
    pub android: String,
    /// Web state.
    pub web: String,
    /// Files the states were read from.
    pub source: String,
}

/// Serializes the index: one record per line, `A` for API items and `C` for capabilities.
#[must_use]
pub fn encode(items: &[ApiItem], capabilities: &[Capability]) -> String {
    let mut out = String::new();
    let mut push = |fields: &[&str]| {
        for (i, field) in fields.iter().enumerate() {
            if i > 0 {
                out.push(FIELD);
            }
            out.extend(field.chars().map(|c| if c == '\n' { NEWLINE } else { c }));
        }
        out.push('\n');
    };
    for i in items {
        push(&[
            "A", &i.path, &i.kind, &i.signature, &i.docs, &i.file, &i.line.to_string(), &i.requires,
            &i.events, &i.implementors, &i.snippet, &i.snippet_source,
        ]);
    }
    for c in capabilities {
        push(&["C", &c.area, &c.name, &c.ios, &c.android, &c.web, &c.source]);
    }
    out
}

/// Reads what [`encode`] wrote.
#[must_use]
pub fn decode(text: &str) -> (Vec<ApiItem>, Vec<Capability>) {
    let (mut items, mut capabilities) = (Vec::new(), Vec::new());
    for line in text.lines() {
        let mut fields = line.split(FIELD).map(|f| f.replace(NEWLINE, "\n"));
        let tag = fields.next();
        let mut next = || fields.next().unwrap_or_default();
        match tag.as_deref() {
            Some("A") => items.push(ApiItem {
                path: next(),
                kind: next(),
                signature: next(),
                docs: next(),
                file: next(),
                line: next().parse().unwrap_or_default(),
                requires: next(),
                events: next(),
                implementors: next(),
                snippet: next(),
                snippet_source: next(),
            }),
            Some("C") => capabilities.push(Capability {
                area: next(),
                name: next(),
                ios: next(),
                android: next(),
                web: next(),
                source: next(),
            }),
            _ => {}
        }
    }
    (items, capabilities)
}

/// Whether `root` is a framework checkout whose sources can be indexed.
#[must_use]
pub fn is_framework_checkout(root: &Path) -> bool {
    root.join("crates/scion/src/lib.rs").is_file() && root.join("crates/scion-core/src/lib.rs").is_file()
}

/// Indexes the public API of the framework checkout at `root`.
pub fn build_index(root: &Path) -> Result<Vec<ApiItem>, String> {
    let mut world = World::default();
    for (name, dir) in library_crates(root)? {
        let lib = dir.join("src/lib.rs");
        world.crates.insert(name.clone());
        world.load_module(root, &name, &lib, &dir.join("src"))?;
    }
    if !world.crates.contains("scion") {
        return Err(format!("no `scion` facade crate under {}", root.display()));
    }
    let features = default_features(&read(&root.join("crates/scion/Cargo.toml"))?);
    world.prune(&features);
    let mut items = world.exported(&features);
    for item in items.iter_mut().filter(|i| i.kind == "trait") {
        let name = item.name();
        let types: BTreeSet<&str> = world
            .modules
            .values()
            .flat_map(|m| &m.trait_impls)
            .filter(|(implemented, _)| implemented == name)
            .map(|(_, target)| target.as_str())
            .collect();
        item.implementors = types.into_iter().collect::<Vec<_>>().join(" ");
    }
    attach_contracts(&mut items, root);
    attach_snippets(&mut items, &snippet_blocks(root));
    Ok(items)
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

/// Library name and directory of every crate under `crates/`.
fn library_crates(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let dir = root.join("crates");
    let mut found = Vec::new();
    for entry in fs::read_dir(&dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?.flatten() {
        let dir = entry.path();
        if !dir.join("src/lib.rs").is_file() {
            continue;
        }
        let manifest = read(&dir.join("Cargo.toml"))?;
        // `[lib] name` wins over the package name: `scion-framework` is imported as `scion`.
        let name = manifest_name(&manifest, "[lib]").or_else(|| manifest_name(&manifest, "[package]"));
        if let Some(name) = name {
            found.push((name.replace('-', "_"), dir));
        }
    }
    found.sort();
    Ok(found)
}

fn manifest_name(manifest: &str, wanted: &str) -> Option<String> {
    let mut section = "";
    manifest.lines().map(str::trim).find_map(|line| {
        if line.starts_with('[') {
            section = line;
        }
        let (key, value) = line.split_once('=')?;
        (section == wanted && key.trim() == "name").then(|| value.trim().trim_matches('"').to_string())
    })
}

/// Features on by default in the facade, following each one to what it turns on. A `crate/feature`
/// entry also counts as the feature's own name, which is what the other crate's `cfg` tests.
fn default_features(manifest: &str) -> BTreeSet<String> {
    let section = manifest.split_once("\n[features]").map_or("", |(_, rest)| rest);
    let section = section.split_once("\n[").map_or(section, |(section, _)| section);
    let code: String = section.lines().map(|l| l.split('#').next().unwrap_or_default()).collect::<Vec<_>>().join(" ");
    let mut table = BTreeMap::new();
    let mut rest = code.as_str();
    while let Some((key, tail)) = rest.split_once('=') {
        let Some((list, tail)) = tail.split_once('[').and_then(|(_, t)| t.split_once(']')) else { break };
        let values: Vec<String> = list.split('"').skip(1).step_by(2).map(str::to_string).collect();
        table.insert(key.trim().to_string(), values);
        rest = tail;
    }
    let mut on = BTreeSet::new();
    let mut queue = VecDeque::from([String::from("default")]);
    while let Some(feature) = queue.pop_front() {
        if on.insert(feature.clone()) {
            queue.extend(table.get(&feature).into_iter().flatten().cloned());
            if let Some((_, name)) = feature.split_once('/') {
                on.insert(name.to_string());
            }
        }
    }
    on
}

// --- Source text -----------------------------------------------------------------------------

/// A source file with its comments, and in `code` also its strings, blanked to spaces. Offsets and
/// line breaks match the original.
pub(crate) struct Source {
    pub(crate) text: String,
    /// Comments blanked.
    pub(crate) uncommented: String,
    /// Comments and string contents blanked, so every brace is a real one.
    pub(crate) code: Vec<u8>,
}

impl Source {
    pub(crate) fn new(text: String) -> Self {
        let bytes = text.as_bytes();
        let (mut uncommented, mut code) = (bytes.to_vec(), bytes.to_vec());
        let blank = |buffer: &mut [u8], from: usize, to: usize| {
            for b in &mut buffer[from..to] {
                if *b != b'\n' {
                    *b = b' ';
                }
            }
        };
        let mut i = 0;
        while i < bytes.len() {
            let start = i;
            match bytes[i] {
                b'/' if bytes.get(i + 1) == Some(&b'/') => {
                    while i < bytes.len() && bytes[i] != b'\n' {
                        i += 1;
                    }
                    blank(&mut uncommented, start, i);
                    blank(&mut code, start, i);
                }
                b'/' if bytes.get(i + 1) == Some(&b'*') => {
                    let mut depth = 0;
                    while i < bytes.len() {
                        if bytes[i..].starts_with(b"/*") {
                            depth += 1;
                            i += 2;
                        } else if bytes[i..].starts_with(b"*/") {
                            depth -= 1;
                            i += 2;
                            if depth == 0 {
                                break;
                            }
                        } else {
                            i += 1;
                        }
                    }
                    i = i.min(bytes.len());
                    blank(&mut uncommented, start, i);
                    blank(&mut code, start, i);
                }
                b'"' => {
                    i += 1;
                    while i < bytes.len() && bytes[i] != b'"' {
                        i += if bytes[i] == b'\\' { 2 } else { 1 };
                    }
                    i = (i + 1).min(bytes.len());
                    blank(&mut code, start, i);
                }
                b'r' if (i == 0 || !is_word(bytes[i - 1]) || bytes[i - 1] == b'b') && raw_hashes(&bytes[i..]).is_some() => {
                    let hashes = raw_hashes(&bytes[i..]).unwrap_or_default();
                    let close = [&b"\""[..], &b"#".repeat(hashes)].concat();
                    i += hashes + 2;
                    while i < bytes.len() && !bytes[i..].starts_with(&close) {
                        i += 1;
                    }
                    i = (i + close.len()).min(bytes.len());
                    blank(&mut code, start, i);
                }
                // A char literal, as opposed to a lifetime.
                b'\'' => {
                    let escaped = bytes.get(i + 1) == Some(&b'\\');
                    let width = text[i + 1..].chars().next().map_or(1, char::len_utf8);
                    if escaped {
                        i += 3;
                        while i < bytes.len() && bytes[i] != b'\'' {
                            i += 1;
                        }
                        i = (i + 1).min(bytes.len());
                        blank(&mut code, start, i);
                    } else if bytes.get(i + 1 + width) == Some(&b'\'') {
                        i += width + 2;
                        blank(&mut code, start, i);
                    } else {
                        i += 1;
                    }
                }
                _ => i += 1,
            }
        }
        let uncommented = String::from_utf8_lossy(&uncommented).into_owned();
        Self { text, uncommented, code }
    }

    pub(crate) fn line(&self, at: usize) -> usize {
        self.text.as_bytes()[..at].iter().filter(|b| **b == b'\n').count() + 1
    }

    /// Code between two offsets with whitespace collapsed.
    fn squeeze(&self, from: usize, to: usize) -> String {
        let text = self.uncommented.get(from..to).unwrap_or_default();
        text.split_whitespace().collect::<Vec<_>>().join(" ").replace("( ", "(").replace(", )", ")").replace(" )", ")")
    }

    fn skip_space(&self, mut at: usize, end: usize) -> usize {
        while at < end && self.code[at].is_ascii_whitespace() {
            at += 1;
        }
        at
    }

    fn word(&self, at: usize, end: usize) -> &str {
        let mut to = at;
        while to < end && is_word(self.code[to]) {
            to += 1;
        }
        self.uncommented.get(at..to).unwrap_or_default()
    }

    /// Offset just past the bracket that closes the one at `open`.
    pub(crate) fn close(&self, open: usize, end: usize) -> usize {
        let mut depth = 0i32;
        for at in open..end {
            match self.code[at] {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return at + 1;
                    }
                }
                _ => {}
            }
        }
        end
    }

    /// First of `wanted` outside parentheses, square brackets and (unless wanted) braces.
    pub(crate) fn find(&self, mut at: usize, end: usize, wanted: &[u8]) -> usize {
        while at < end {
            let b = self.code[at];
            if wanted.contains(&b) {
                return at;
            }
            at = if matches!(b, b'(' | b'[' | b'{') { self.close(at, end) } else { at + 1 };
        }
        end
    }

    /// Splits a field or variant list at its top-level commas, ignoring those inside generics.
    fn split_commas(&self, from: usize, to: usize) -> Vec<(usize, usize)> {
        let (mut parts, mut start, mut at, mut angle) = (Vec::new(), from, from, 0i32);
        while at < to {
            match self.code[at] {
                b'(' | b'[' | b'{' => {
                    at = self.close(at, to);
                    continue;
                }
                b'<' => angle += 1,
                b'>' if at > 0 && self.code[at - 1] != b'-' && self.code[at - 1] != b'=' => angle -= 1,
                b',' if angle <= 0 => {
                    parts.push((start, at));
                    start = at + 1;
                }
                _ => {}
            }
            at += 1;
        }
        parts.push((start, to));
        parts
    }
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The number of `#`s if a raw string starts here (`r"`, `r#"`).
fn raw_hashes(bytes: &[u8]) -> Option<usize> {
    let hashes = bytes[1..].iter().take_while(|b| **b == b'#').count();
    (bytes.get(1 + hashes) == Some(&b'"')).then_some(hashes)
}

// --- Modules ---------------------------------------------------------------------------------

/// What precedes a declaration: docs and the attributes that matter here.
#[derive(Clone, Default)]
struct Meta {
    docs: String,
    cfgs: Vec<String>,
    hidden: bool,
    test: bool,
    exported_macro: bool,
}

#[derive(Clone)]
struct Raw {
    name: String,
    kind: &'static str,
    public: bool,
    signature: String,
    meta: Meta,
    file: String,
    line: usize,
    events: String,
    /// Methods, fields and variants.
    members: Vec<Raw>,
}

struct Import {
    path: Vec<String>,
    /// `None` for a glob.
    name: Option<String>,
    public: bool,
    cfgs: Vec<String>,
}

#[derive(Default)]
struct Module {
    items: Vec<Raw>,
    imports: Vec<Import>,
    /// Name, visibility, docs and `cfg`s.
    children: Vec<(String, bool, Meta, usize)>,
    /// Type name and its inherent methods.
    impls: Vec<(String, Vec<Raw>)>,
    /// Trait name and the type it is implemented for.
    trait_impls: Vec<(String, String)>,
    file: String,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Target {
    Module(String),
    Item(String, usize),
}

#[derive(Default)]
struct World {
    crates: BTreeSet<String>,
    modules: BTreeMap<String, Module>,
}

impl World {
    fn load_module(&mut self, root: &Path, path: &str, file: &Path, children_dir: &Path) -> Result<(), String> {
        let source = Source::new(read(file)?);
        let relative = file.strip_prefix(root).unwrap_or(file).to_string_lossy().replace('\\', "/");
        let end = source.code.len();
        self.scan(root, &source, &relative, path, children_dir, (0, end))
    }

    fn scan(
        &mut self,
        root: &Path,
        source: &Source,
        file: &str,
        path: &str,
        children_dir: &Path,
        (mut at, end): (usize, usize),
    ) -> Result<(), String> {
        let mut module = Module { file: file.to_string(), ..Module::default() };
        while at < end {
            let (meta, start) = meta(source, at, end);
            if start >= end {
                break;
            }
            let (public, head) = visibility(source, start, end);
            let keyword = keyword(source, head, end);
            let stop = source.find(head, end, b";{");
            let line = source.line(start);
            let skip = meta.test || meta.hidden;
            match keyword.0 {
                "mod" => {
                    let name = source.word(keyword.1, end).to_string();
                    let child = format!("{path}::{name}");
                    let dir = children_dir.join(&name);
                    if source.code.get(stop) == Some(&b'{') {
                        let close = source.close(stop, end);
                        if !skip {
                            self.scan(root, source, file, &child, &dir, (stop + 1, close - 1))?;
                        }
                        at = close;
                    } else {
                        let candidates = [children_dir.join(format!("{name}.rs")), dir.join("mod.rs")];
                        if !skip && let Some(found) = candidates.iter().find(|p| p.is_file()) {
                            self.load_module(root, &child, found, &dir)?;
                        }
                        at = stop + 1;
                    }
                    if !skip {
                        module.children.push((name, public, meta, line));
                    }
                }
                "use" => {
                    let end_of_use = source.find_semicolon(head, end);
                    let tree = source.squeeze(keyword.1, end_of_use);
                    if !skip {
                        expand_use(&tree, &mut Vec::new(), &mut |path, name| {
                            module.imports.push(Import { path, name, public, cfgs: meta.cfgs.clone() });
                        });
                    }
                    at = end_of_use + 1;
                }
                "impl" => {
                    let close = if source.code.get(stop) == Some(&b'{') { source.close(stop, end) } else { stop + 1 };
                    let header = source.squeeze(keyword.1, stop);
                    if !skip && let Some(target) = inherent_impl_target(&header) {
                        let mut methods = members(source, file, stop + 1, close - 1, false);
                        for method in &mut methods {
                            method.meta.cfgs.extend(meta.cfgs.iter().cloned());
                        }
                        module.impls.push((target, methods));
                    }
                    if !skip && let Some(pair) = trait_impl(&header) {
                        module.trait_impls.push(pair);
                    }
                    at = close;
                }
                "macro_rules" => {
                    let name_at = source.skip_space(keyword.1 + 1, end);
                    let name = source.word(name_at, end).to_string();
                    let close = source.close(source.find(name_at, end, b"{("), end);
                    if meta.exported_macro && !skip {
                        let raw = Raw {
                            signature: format!("macro_rules! {name}"),
                            name,
                            kind: "macro",
                            public: true,
                            meta,
                            file: file.to_string(),
                            line,
                            events: String::new(),
                            members: Vec::new(),
                        };
                        let krate = path.split("::").next().unwrap_or(path).to_string();
                        if krate == path {
                            module.items.push(raw);
                        } else {
                            // `#[macro_export]` puts the macro at the crate root.
                            self.modules.entry(krate).or_default().items.push(raw);
                        }
                    }
                    at = close;
                }
                "" => {
                    // An item-position macro call such as `new_key_type! { pub struct NodeId; }`:
                    // the public items written inside it are API.
                    let open = source.find(head, end, b"{(;");
                    let is_call = source.code[head..open].contains(&b'!');
                    let close = if source.code.get(open) == Some(&b';') { open + 1 } else { source.close(open, end) };
                    if is_call && !skip && source.code.get(open) == Some(&b'{') {
                        let mut inner = open + 1;
                        while inner < close - 1 {
                            let (meta, start) = self::meta(source, inner, close - 1);
                            let (public, head) = visibility(source, start, close - 1);
                            let next = declaration_end(source, head, close - 1);
                            if public && let Some(raw) = item(source, file, start, head, next, meta) {
                                module.items.push(raw);
                            }
                            inner = next.max(inner + 1);
                        }
                    }
                    at = close.max(at + 1);
                }
                _ => {
                    let next = declaration_end(source, head, end);
                    if !skip && let Some(mut raw) = item(source, file, start, head, next, meta) {
                        raw.public = public;
                        module.items.push(raw);
                    }
                    at = next.max(at + 1);
                }
            }
        }
        let slot = self.modules.entry(path.to_string()).or_default();
        // Macros exported by child modules may already be here.
        module.items.append(&mut slot.items);
        *slot = module;
        Ok(())
    }

    /// Drops what the default features compile out, such as the facade's `not(feature = "ui")`
    /// prelude, whose names would otherwise compete with the real ones.
    fn prune(&mut self, features: &BTreeSet<String>) {
        let kept = |cfgs: &[String]| !cfgs.iter().any(|cfg| simplify(cfg, features) == Ok(false));
        for module in self.modules.values_mut() {
            module.items.retain(|item| kept(&item.meta.cfgs));
            module.imports.retain(|import| kept(&import.cfgs));
            module.children.retain(|(_, _, meta, _)| kept(&meta.cfgs));
        }
    }

    /// Everything `name` can mean in `module`. Explicit names beat globs, as in the language.
    fn lookup(&self, module: &str, name: &str, public_only: bool, visited: &mut BTreeSet<(String, String)>) -> Vec<(Target, Vec<String>)> {
        if !visited.insert((module.to_string(), name.to_string())) {
            return Vec::new();
        }
        let Some(m) = self.modules.get(module) else { return Vec::new() };
        let mut found = Vec::new();
        for (index, item) in m.items.iter().enumerate() {
            if item.name == name && (item.public || !public_only) {
                found.push((Target::Item(module.to_string(), index), Vec::new()));
            }
        }
        for (child, public, meta, _) in &m.children {
            if child == name && (*public || !public_only) {
                found.push((Target::Module(format!("{module}::{child}")), meta.cfgs.clone()));
            }
        }
        for import in &m.imports {
            if import.name.as_deref() == Some(name) && (import.public || !public_only) {
                for (target, mut cfgs) in self.resolve(module, &import.path, visited) {
                    cfgs.extend(import.cfgs.iter().cloned());
                    found.push((target, cfgs));
                }
            }
        }
        if found.is_empty() {
            for import in m.imports.iter().filter(|i| i.name.is_none() && (i.public || !public_only)) {
                for (target, mut via) in self.resolve(module, &import.path, visited) {
                    if let Target::Module(target) = target {
                        via.extend(import.cfgs.iter().cloned());
                        for (hit, mut cfgs) in self.lookup(&target, name, true, visited) {
                            cfgs.extend(via.iter().cloned());
                            found.push((hit, cfgs));
                        }
                    }
                }
            }
        }
        visited.remove(&(module.to_string(), name.to_string()));
        found
    }

    fn resolve(&self, from: &str, path: &[String], visited: &mut BTreeSet<(String, String)>) -> Vec<(Target, Vec<String>)> {
        let krate = from.split("::").next().unwrap_or(from);
        let mut current: Vec<(Target, Vec<String>)> = Vec::new();
        for (index, segment) in path.iter().enumerate() {
            if index == 0 {
                current = match segment.as_str() {
                    "crate" => vec![(Target::Module(krate.to_string()), Vec::new())],
                    "self" => vec![(Target::Module(from.to_string()), Vec::new())],
                    "super" => {
                        let parent = from.rsplit_once("::").map_or(from, |(parent, _)| parent);
                        vec![(Target::Module(parent.to_string()), Vec::new())]
                    }
                    name => {
                        let local = self.lookup(from, name, false, visited);
                        if local.is_empty() && self.crates.contains(name) {
                            vec![(Target::Module(name.to_string()), Vec::new())]
                        } else {
                            local
                        }
                    }
                };
                continue;
            }
            let mut next = Vec::new();
            for (target, via) in &current {
                if let Target::Module(module) = target {
                    if segment == "super" {
                        let parent = module.rsplit_once("::").map_or(module.as_str(), |(parent, _)| parent);
                        next.push((Target::Module(parent.to_string()), via.clone()));
                        continue;
                    }
                    for (hit, mut cfgs) in self.lookup(module, segment, false, visited) {
                        cfgs.extend(via.iter().cloned());
                        next.push((hit, cfgs));
                    }
                }
            }
            current = next;
        }
        current
    }

    /// Names a module exports.
    fn exported_names(&self, module: &str, visited: &mut BTreeSet<String>) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        if !visited.insert(module.to_string()) {
            return names;
        }
        let Some(m) = self.modules.get(module) else { return names };
        names.extend(m.items.iter().filter(|i| i.public).map(|i| i.name.clone()));
        names.extend(m.children.iter().filter(|c| c.1).map(|c| c.0.clone()));
        for import in m.imports.iter().filter(|i| i.public) {
            match &import.name {
                Some(name) => {
                    names.insert(name.clone());
                }
                None => {
                    for (target, _) in self.resolve(module, &import.path, &mut BTreeSet::new()) {
                        if let Target::Module(target) = target {
                            names.extend(self.exported_names(&target, visited));
                        }
                    }
                }
            }
        }
        names
    }

    /// Walks every path from the facade and keeps the best one for each item.
    fn exported(&self, features: &BTreeSet<String>) -> Vec<ApiItem> {
        let mut best: BTreeMap<Target, (String, Vec<String>)> = BTreeMap::new();
        let mut queue = VecDeque::from([(String::from("scion"), String::from("scion"), Vec::<String>::new())]);
        let mut entered: BTreeMap<String, String> = BTreeMap::new();
        while let Some((path, module, cfgs)) = queue.pop_front() {
            if entered.get(&module).is_some_and(|seen| rank(seen) <= rank(&path)) {
                continue;
            }
            entered.insert(module.clone(), path.clone());
            for name in self.exported_names(&module, &mut BTreeSet::new()) {
                for (target, via) in self.lookup(&module, &name, true, &mut BTreeSet::new()) {
                    let candidate = format!("{path}::{name}");
                    let mut all = cfgs.clone();
                    all.extend(via);
                    if let Target::Module(inner) = &target {
                        queue.push_back((candidate.clone(), inner.clone(), all.clone()));
                    }
                    let better = best.get(&target).is_none_or(|(old, _)| rank(&candidate) < rank(old));
                    if better {
                        best.insert(target, (candidate, all));
                    }
                }
            }
        }
        let mut out: BTreeMap<(String, String), ApiItem> = BTreeMap::new();
        let mut add = |item: ApiItem| {
            use std::collections::btree_map::Entry;
            match out.entry((item.path.clone(), item.kind.clone())) {
                Entry::Vacant(slot) => {
                    slot.insert(item);
                }
                // The same name under two `cfg`s: available either way.
                Entry::Occupied(mut slot) => {
                    let old = slot.get_mut();
                    if !old.requires.is_empty() && old.requires != item.requires {
                        old.requires = if item.requires.is_empty() {
                            String::new()
                        } else {
                            format!("{} or {}", old.requires, item.requires)
                        };
                    }
                }
            }
        };
        let methods = self.methods();
        for (target, (path, cfgs)) in &best {
            match target {
                Target::Module(module) => {
                    let parent = module.rsplit_once("::");
                    let declared = parent.and_then(|(parent, name)| {
                        let parent = self.modules.get(parent)?;
                        let child = parent.children.iter().find(|c| c.0 == name)?;
                        Some((parent.file.clone(), child.3, child.2.clone()))
                    });
                    // A crate re-exported whole (`scion::scion_core`) is a route, not an item.
                    if let Some((file, line, meta)) = declared {
                        add(ApiItem {
                            path: path.clone(),
                            kind: "module".into(),
                            signature: format!("mod {}", path.rsplit("::").next().unwrap_or(path)),
                            docs: strip_examples(&meta.docs),
                            file,
                            line,
                            requires: requirements(cfgs, features),
                            ..ApiItem::default()
                        });
                    }
                }
                Target::Item(module, index) => {
                    let Some(raw) = self.modules.get(module).and_then(|m| m.items.get(*index)) else { continue };
                    let empty = Vec::new();
                    let inherent = methods.get(target).unwrap_or(&empty);
                    let mut cfgs = cfgs.clone();
                    cfgs.extend(raw.meta.cfgs.iter().cloned());
                    add(api_item(path.clone(), raw, &cfgs, features));
                    for member in raw.members.iter().chain(inherent) {
                        let mut cfgs = cfgs.clone();
                        cfgs.extend(member.meta.cfgs.iter().cloned());
                        add(api_item(format!("{path}::{}", member.name), member, &cfgs, features));
                    }
                }
            }
        }
        out.into_values().collect()
    }

    /// Inherent methods by the type they belong to, wherever the `impl` is written.
    fn methods(&self) -> BTreeMap<Target, Vec<Raw>> {
        let mut methods: BTreeMap<Target, Vec<Raw>> = BTreeMap::new();
        for (path, module) in &self.modules {
            for (name, found) in &module.impls {
                let segments: Vec<String> = name.split("::").map(str::to_string).collect();
                for (target, _) in self.resolve(path, &segments, &mut BTreeSet::new()) {
                    methods.entry(target).or_default().extend(found.iter().cloned());
                }
            }
        }
        methods
    }
}

fn api_item(path: String, raw: &Raw, cfgs: &[String], features: &BTreeSet<String>) -> ApiItem {
    let (snippet, snippet_source) = doc_example(&raw.meta.docs)
        .map_or((String::new(), String::new()), |code| (code, format!("{}:{} (doc example)", raw.file, raw.line)));
    ApiItem {
        path,
        kind: raw.kind.into(),
        signature: raw.signature.clone(),
        docs: strip_examples(&raw.meta.docs),
        file: raw.file.clone(),
        line: raw.line,
        requires: requirements(cfgs, features),
        events: raw.events.clone(),
        implementors: String::new(),
        snippet,
        snippet_source,
    }
}

/// Orders paths by how an app would write them: the prelude, then short facade paths, then the
/// re-exported crates.
fn rank(path: &str) -> (usize, usize, usize) {
    let prelude = path.starts_with("scion::prelude::") && path.matches("::").count() == 2;
    let raw_crate = path.starts_with("scion::scion_");
    (if prelude { 0 } else { 1 + usize::from(raw_crate) }, path.matches("::").count(), path.len())
}

// --- Declarations ----------------------------------------------------------------------------

impl Source {
    /// The `;` that ends a `use`, whose braces are part of it.
    fn find_semicolon(&self, from: usize, end: usize) -> usize {
        (from..end).find(|at| self.code[*at] == b';').unwrap_or(end)
    }
}

/// Reads the docs and attributes at `at`, returning the offset of the declaration they belong to.
fn meta(source: &Source, mut at: usize, end: usize) -> (Meta, usize) {
    let mut meta = Meta::default();
    let from = at;
    loop {
        at = source.skip_space(at, end);
        if at >= end || source.code[at] != b'#' {
            break;
        }
        let open = source.find(at, end, b"[");
        let close = source.close(open, end);
        let attribute = source.squeeze(open + 1, close.saturating_sub(1));
        if source.code.get(at + 1) != Some(&b'!') {
            if let Some(cfg) = attribute.strip_prefix("cfg(").and_then(|c| c.strip_suffix(')')) {
                meta.test |= cfg == "test" || cfg.starts_with("all(test");
                meta.cfgs.push(cfg.to_string());
            }
            meta.test |= attribute == "test";
            meta.hidden |= attribute.starts_with("doc(hidden");
            meta.exported_macro |= attribute.starts_with("macro_export");
        }
        at = close;
    }
    let docs: Vec<&str> = source.text[from..at]
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("///"))
        .map(|line| line.strip_prefix(' ').unwrap_or(line))
        .collect();
    meta.docs = docs.join("\n").trim().to_string();
    (meta, at)
}

/// Whether the item is `pub`, and the offset after its visibility.
fn visibility(source: &Source, at: usize, end: usize) -> (bool, usize) {
    if source.word(at, end) != "pub" {
        return (false, at);
    }
    let next = source.skip_space(at + 3, end);
    if source.code.get(next) == Some(&b'(') {
        return (false, source.skip_space(source.close(next, end), end));
    }
    (true, next)
}

/// The item keyword after any qualifiers, and the offset after it. Empty when there is none.
fn keyword(source: &Source, mut at: usize, end: usize) -> (&'static str, usize) {
    const KEYWORDS: [&str; 12] =
        ["fn", "struct", "enum", "trait", "type", "static", "use", "mod", "impl", "macro_rules", "union", "const"];
    loop {
        at = source.skip_space(at, end);
        let word = source.word(at, end);
        let after = source.skip_space(at + word.len(), end);
        let qualifies = matches!(word, "async" | "unsafe" | "extern" | "default")
            || (word == "const" && matches!(source.word(after, end), "fn" | "unsafe" | "async" | "extern"));
        if qualifies {
            at = after;
            // `extern "C"`: the ABI string is blanked in `code`.
            continue;
        }
        return KEYWORDS.iter().find(|k| **k == word).map_or(("", at), |k| (*k, after));
    }
}

/// Offset just past a declaration, including its body.
fn declaration_end(source: &Source, head: usize, end: usize) -> usize {
    let (kind, _) = keyword(source, head, end);
    if matches!(kind, "const" | "static" | "type") {
        return (source.find(head, end, b";") + 1).min(end);
    }
    let stop = source.find(head, end, b";{");
    if source.code.get(stop) == Some(&b'{') { source.close(stop, end) } else { (stop + 1).min(end) }
}

fn item(source: &Source, file: &str, start: usize, head: usize, end: usize, meta: Meta) -> Option<Raw> {
    let (kind, name_at) = keyword(source, head, end);
    if !matches!(kind, "fn" | "struct" | "enum" | "trait" | "type" | "const" | "static") {
        return None;
    }
    let name = source.word(name_at, end).to_string();
    let body = source.find(head, end, b"{");
    let has_body = body < end && source.code[body] == b'{';
    let stop = match kind {
        "const" | "static" => source.find(head, end, b"=;"),
        "type" => source.find(head, end, b";"),
        "fn" => source.find(head, end, b"{;"),
        _ if has_body => body,
        _ => source.find(head, end, b";"),
    };
    let mut signature = source.squeeze(start, stop);
    let mut list = Vec::new();
    if has_body {
        let inside = (body + 1, end.saturating_sub(1));
        match kind {
            "struct" => list = fields(source, file, inside, false),
            "enum" => {
                list = fields(source, file, inside, true);
                let names: Vec<&str> = list.iter().map(|v| v.name.as_str()).collect();
                signature = format!("{signature} {{ {} }}", names.join(", "));
            }
            "trait" => list = members(source, file, inside.0, inside.1, true),
            _ => {}
        }
    }
    (!name.is_empty() && name != "_").then(|| Raw {
        name,
        kind,
        public: true,
        signature: shorten(signature),
        meta,
        file: file.to_string(),
        line: source.line(start),
        events: if kind == "fn" { event_names(source, stop, end) } else { String::new() },
        members: list,
    })
}

fn shorten(mut text: String) -> String {
    if text.len() > MAX_SIGNATURE {
        let mut cut = MAX_SIGNATURE;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str(" …");
    }
    text
}

/// `EventKind` variants a function body names.
fn event_names(source: &Source, from: usize, to: usize) -> String {
    let body = String::from_utf8_lossy(&source.code[from.min(to)..to]);
    let names: BTreeSet<String> = body
        .split("EventKind::")
        .skip(1)
        .map(|rest| rest.chars().take_while(|c| c.is_alphanumeric()).collect())
        .collect();
    names.into_iter().collect::<Vec<_>>().join(" ")
}

/// Public functions and constants in an `impl`, or all of them in a `trait`.
fn members(source: &Source, file: &str, mut at: usize, end: usize, all: bool) -> Vec<Raw> {
    let mut found = Vec::new();
    while at < end {
        let (meta, start) = meta(source, at, end);
        if start >= end {
            break;
        }
        let (public, head) = visibility(source, start, end);
        let next = declaration_end(source, head, end);
        if (public || all) && !meta.hidden && !meta.test
            && let Some(mut raw) = item(source, file, start, head, next, meta)
        {
            if raw.kind == "fn" {
                raw.kind = "method";
            }
            found.push(raw);
        }
        at = next.max(at + 1);
    }
    found
}

/// Public fields of a struct, or variants of an enum.
fn fields(source: &Source, file: &str, (from, to): (usize, usize), variants: bool) -> Vec<Raw> {
    let mut found = Vec::new();
    for (from, to) in source.split_commas(from, to) {
        let (meta, start) = meta(source, from, to);
        let (public, head) = visibility(source, start, to);
        let name = source.word(head, to).to_string();
        if name.is_empty() || meta.hidden || !(public || variants) {
            continue;
        }
        found.push(Raw {
            name,
            kind: if variants { "variant" } else { "field" },
            public: true,
            signature: shorten(source.squeeze(start, to)),
            meta,
            file: file.to_string(),
            line: source.line(start),
            events: String::new(),
            members: Vec::new(),
        });
    }
    found
}

/// An `impl` header without its own generic parameters.
fn after_generics(header: &str) -> Option<&str> {
    let rest = header.trim();
    if !rest.starts_with('<') {
        return Some(rest);
    }
    let mut depth = 0;
    let end = rest.char_indices().find_map(|(i, c)| {
        depth += i32::from(c == '<') - i32::from(c == '>' && !rest[..i].ends_with('-'));
        (depth == 0).then_some(i)
    })?;
    Some(rest[end + 1..].trim())
}

/// The last path segments of `Trait` and `Type` in an `impl Trait for Type` header.
fn trait_impl(header: &str) -> Option<(String, String)> {
    let header = after_generics(header)?.split(" where ").next()?;
    let (implemented, target) = header.rsplit_once(" for ")?;
    let last = |path: &str| {
        let path = path.split('<').next().unwrap_or(path);
        path.rsplit("::").next().unwrap_or(path).trim().to_string()
    };
    let (implemented, target) = (last(implemented.trim()), last(target.trim().trim_start_matches('&')));
    (!implemented.is_empty() && !target.is_empty()).then_some((implemented, target))
}

/// The type an inherent `impl` header names; `None` for a trait impl.
fn inherent_impl_target(header: &str) -> Option<String> {
    let rest = after_generics(header)?;
    let rest = rest.split(" where ").next().unwrap_or(rest);
    if rest.contains(" for ") {
        return None;
    }
    let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == ':').collect();
    (!name.is_empty()).then_some(name)
}

/// Expands a `use` tree into the paths and names it brings in.
fn expand_use(tree: &str, prefix: &mut Vec<String>, add: &mut impl FnMut(Vec<String>, Option<String>)) {
    let tree = tree.trim().trim_start_matches("::");
    if tree.is_empty() {
        return;
    }
    if let Some(open) = tree.find('{') {
        let head = tree[..open].trim_end_matches("::");
        let depth = prefix.len();
        prefix.extend(head.split("::").filter(|s| !s.is_empty()).map(|s| s.trim().to_string()));
        let inside = &tree[open + 1..tree.rfind('}').unwrap_or(tree.len())];
        let (mut level, mut start) = (0, 0);
        for (i, c) in inside.char_indices() {
            match c {
                '{' => level += 1,
                '}' => level -= 1,
                ',' if level == 0 => {
                    expand_use(&inside[start..i], prefix, add);
                    start = i + 1;
                }
                _ => {}
            }
        }
        expand_use(&inside[start..], prefix, add);
        prefix.truncate(depth);
        return;
    }
    let (path, alias) = tree.split_once(" as ").map_or((tree, None), |(p, a)| (p, Some(a.trim().to_string())));
    let mut path: Vec<String> = prefix.iter().cloned().chain(path.split("::").map(|s| s.trim().to_string())).collect();
    match path.last().map(String::as_str) {
        Some("*") => {
            path.pop();
            add(path, None);
        }
        Some("self") if path.len() > 1 => {
            path.pop();
            let name = alias.or_else(|| path.last().cloned());
            add(path, name);
        }
        Some(last) => {
            let name = alias.unwrap_or_else(|| last.to_string());
            add(path, Some(name));
        }
        None => {}
    }
}

// --- `cfg` -----------------------------------------------------------------------------------

/// The `cfg`s left once the default features hold, deduplicated and readable.
fn requirements(cfgs: &[String], features: &BTreeSet<String>) -> String {
    let left: BTreeSet<String> = cfgs.iter().filter_map(|cfg| simplify(cfg, features).err()).collect();
    // `any(feature A, feature B)` on a parent module says nothing once a child names its feature.
    let implied = |cfg: &String| {
        cfg.starts_with("any(") && left.iter().any(|other| other != cfg && !other.starts_with("not(") && cfg.contains(other.as_str()))
    };
    left.iter().filter(|cfg| !implied(cfg)).cloned().collect::<Vec<_>>().join(", ")
}

/// `Ok` with the value of a `cfg` the default features decide, or `Err` with what remains of it.
fn simplify(cfg: &str, features: &BTreeSet<String>) -> Result<bool, String> {
    let cfg = cfg.trim();
    let list = |prefix: &str| cfg.strip_prefix(prefix).and_then(|rest| rest.strip_suffix(')'));
    if let Some(name) = cfg.strip_prefix("feature = ") {
        let name = name.trim_matches('"');
        return if features.contains(name) { Ok(true) } else { Err(format!("feature `{name}`")) };
    }
    if let Some(inner) = list("not(") {
        return match simplify(inner, features) {
            Ok(value) => Ok(!value),
            // A feature that is off by default makes its negation hold.
            Err(rest) if rest.starts_with("feature ") => Ok(true),
            Err(rest) => Err(format!("not({rest})")),
        };
    }
    for (prefix, all) in [("all(", true), ("any(", false)] {
        if let Some(inner) = list(prefix) {
            let mut left = Vec::new();
            for part in split_top_level(inner) {
                match simplify(part, features) {
                    Ok(value) if value != all => return Ok(value),
                    Ok(_) => {}
                    Err(rest) => left.push(rest),
                }
            }
            return match left.len() {
                0 => Ok(all),
                1 => Err(left.remove(0)),
                _ => Err(format!("{prefix}{})", left.join(", "))),
            };
        }
    }
    Err(cfg.to_string())
}

fn split_top_level(list: &str) -> Vec<&str> {
    let (mut parts, mut depth, mut start) = (Vec::new(), 0, 0);
    for (i, c) in list.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&list[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&list[start..]);
    parts.into_iter().filter(|p| !p.trim().is_empty()).collect()
}

// --- Examples --------------------------------------------------------------------------------

/// Code blocks `rustdoc` compiles, with their hidden lines shown.
fn code_blocks(markdown: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut lines = markdown.lines();
    while let Some(line) = lines.next() {
        let Some(info) = line.trim_start().strip_prefix("```") else { continue };
        let compiled = info.split(',').all(|word| matches!(word.trim(), "" | "rust" | "no_run" | "should_panic"));
        let block: Vec<&str> = lines
            .by_ref()
            .take_while(|line| !line.trim_start().starts_with("```"))
            .map(|line| match line.trim_start() {
                "#" => "",
                hidden => hidden.strip_prefix("# ").unwrap_or(line),
            })
            .collect();
        if compiled && !block.is_empty() {
            blocks.push(block.join("\n").trim().to_string());
        }
    }
    blocks
}

fn doc_example(docs: &str) -> Option<String> {
    code_blocks(docs).into_iter().next()
}

/// Docs without fenced code and the headings that introduce it.
fn strip_examples(docs: &str) -> String {
    let mut inside = false;
    let kept: Vec<&str> = docs
        .lines()
        .filter(|line| {
            let fence = line.trim_start().starts_with("```");
            inside ^= fence;
            !(inside || fence || matches!(line.trim(), "# Example" | "# Examples"))
        })
        .collect();
    kept.join("\n").trim().to_string()
}

/// Documentation whose examples run as doctests of the facade crate.
fn snippet_blocks(root: &Path) -> Vec<(String, String)> {
    let mut blocks = Vec::new();
    for file in ["crates/scion/src/cookbook.rs", "ai/SKILL.md", "docs/MIGRATION.md"] {
        let Ok(text) = fs::read_to_string(root.join(file)) else { continue };
        let text = if file.ends_with(".rs") {
            let docs: Vec<&str> = text
                .lines()
                .filter_map(|line| line.strip_prefix("//!"))
                .map(|line| line.strip_prefix(' ').unwrap_or(line))
                .collect();
            docs.join("\n")
        } else {
            text
        };
        blocks.extend(code_blocks(&text).into_iter().map(|code| (code, file.to_string())));
    }
    // The shortest example that shows an item is the clearest one.
    blocks.sort_by_key(|(code, _)| code.len());
    blocks
}

/// The rows of the components, each with an example.
const CONTRACTS: &str = "crates/scion-ui/src/contracts.rs";

/// Gives each component the example of its row, before any other could be found for it. The rows name a function, `toast_host =
/// shows_toast_host`, and its body is what an app would write.
fn attach_contracts(items: &mut [ApiItem], root: &Path) {
    let Ok(text) = fs::read_to_string(root.join(CONTRACTS)) else { return };
    for line in text.lines() {
        let Some((name, rest)) = line.strip_prefix("    ").and_then(|line| line.split_once(" = shows_")) else { continue };
        let function: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        let Some((_, body)) = text.split_once(&format!("\nfn shows_{function}(")).and_then(|(_, rest)| rest.split_once("{\n")) else { continue };
        let Some((body, _)) = body.split_once("\n}") else { continue };
        let code: Vec<&str> = body.lines().map(|line| line.strip_prefix("    ").unwrap_or(line)).collect();
        for item in items.iter_mut().filter(|item| item.file.starts_with("crates/scion-ui/") && item.name() == name && matches!(item.kind.as_str(), "fn" | "struct")) {
            item.snippet = code.join("\n");
            item.snippet_source = CONTRACTS.to_string();
        }
    }
}

fn attach_snippets(items: &mut [ApiItem], blocks: &[(String, String)]) {
    for item in items.iter_mut().filter(|item| item.snippet.is_empty()) {
        if matches!(item.kind.as_str(), "module" | "field") {
            continue;
        }
        let name = item.name().to_string();
        let parent = item.short_name().split("::").next().unwrap_or_default().to_string();
        let shows = |code: &str| match item.kind.as_str() {
            "fn" => called(code, &name, |before| !before.ends_with(['.', ':'])),
            "macro" => mentions(code, &format!("{name}!")),
            "variant" => mentions(code, &format!("{parent}::{name}")),
            "method" => match parent.as_str() {
                "UiContext" => called(code, &name, |before| before.ends_with("cx.")),
                "NodeBuilder" => called(code, &name, |before| before.ends_with('.') && !before.ends_with("cx.")),
                _ => mentions(code, &format!("{parent}::{name}"))
                    || (mentions(code, &parent) && called(code, &name, |before| before.ends_with('.'))),
            },
            _ => mentions(code, &name),
        };
        if let Some((code, source)) = blocks.iter().find(|(code, _)| shows(code)) {
            item.snippet = code.clone();
            item.snippet_source = source.clone();
        }
    }
}

/// Whether `code` calls `name`, judging each call by the text before it.
fn called(code: &str, name: &str, before: impl Fn(&str) -> bool) -> bool {
    code.match_indices(name).any(|(at, _)| {
        let after = &code[at + name.len()..];
        let head = &code[..at];
        !head.ends_with(|c: char| c.is_alphanumeric() || c == '_')
            && (after.starts_with('(') || after.starts_with("::<"))
            && !head.ends_with("fn ")
            && before(head)
    })
}

fn mentions(code: &str, name: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    code.match_indices(name)
        .any(|(at, _)| !code[..at].ends_with(word) && !code[at + name.len()..].starts_with(word))
}

// --- Platform capabilities --------------------------------------------------------------------

/// What each host has been seen running, per motion modifier.
pub const MOTION_DOC: &str = "docs/MOTION_PARITY.md";
const WEB_SHELL: &str = "crates/scion-web/src/shell.rs";
/// The Android host: which ops and events it handles.
pub const ANDROID_MOUNTER: &str = "templates/android-runner/src/dev/scion/runner/ScionViewMounter.java";
/// A host has code for the capability. It says nothing about having been seen working.
pub const WIRED: &str = "wired";
/// A host has no code for the capability.
pub const MISSING: &str = "unsupported";
/// A host drops the op. The effect may still be reached another way, so this is not `MISSING`.
pub const IGNORED: &str = "ignored";

/// Whether a host gives a backend with `call`, however long the path before it is. A host also has functions called
/// `install` of its own, which take nothing.
fn gives(host: &str, call: &str) -> bool {
    host.match_indices(call).any(|(at, _)| {
        let inside = host[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_');
        // `crate::transfers::install(env)` is one of those too.
        !inside && !host[..at].ends_with("crate::") && !host[at + call.len()..].trim_start().starts_with(')')
    })
}

/// Reads which host implements what from the hosts' own sources and the motion tables.
pub fn build_capabilities(root: &Path) -> Result<Vec<Capability>, String> {
    let ios = Host::load(&root.join("crates/scion-ios/src"))?;
    let android = Host::load(&root.join("crates/scion-android/src"))?;
    let java = String::from_utf8_lossy(&Source::new(read(&root.join(ANDROID_MOUNTER))?).code).into_owned();
    let web = read(&root.join(WEB_SHELL))?;
    let state = |found: bool| if found { WIRED } else { MISSING }.to_string();
    let mut out = Vec::new();

    let sdk = root.join("crates/scion-platform/src/sdk");
    let mut modules: Vec<PathBuf> = fs::read_dir(&sdk)
        .map_err(|e| format!("cannot read {}: {e}", sdk.display()))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "rs") && !path.ends_with("mod.rs"))
        .collect();
    modules.sort();
    let web_crate = Host::load(&root.join("crates/scion-web/src"))?;
    for path in modules {
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let code = String::from_utf8_lossy(&Source::new(read(&path)?).code).into_owned();
        // `secure_store` is served by the older `secure` storage backend.
        let install = if code.contains("fn install") {
            Some(format!("{name}::install("))
        } else if code.contains("crate::secure") {
            Some("scion_platform::secure::install(".to_string())
        } else if code.contains("scion_core::background") {
            // Its registry is in the core, and a host gives it the system's scheduler.
            Some("background::install_scheduler(".to_string())
        } else {
            None
        };
        let host = |host: &Host| match &install {
            Some(call) => state(gives(&host.code, call)),
            // No backend to install: the module is plain Rust.
            None => WIRED.to_string(),
        };
        let web = if install.is_none() { MISSING.to_string() } else { host(&web_crate) };
        out.push(Capability {
            area: "sdk".into(),
            ios: host(&ios),
            android: host(&android),
            web,
            source: format!("crates/scion-platform/src/sdk/{name}.rs, crates/scion-ios/src/sdk/mod.rs, crates/scion-android/src/sdk/mod.rs"),
            name,
        });
    }

    let mutation = Source::new(read(&root.join("crates/scion-core/src/mutation.rs"))?);
    let codes = Source::new(read(&root.join("crates/scion-wasm-abi/src/codec.rs"))?);
    let codes = String::from_utf8_lossy(&codes.code).into_owned();
    for event in variants_of(&mutation, "EventKind") {
        let constant = format!("EVENT_{}", screaming(&event));
        let wire = codes
            .split(&format!("EventKind::{event} => "))
            .nth(1)
            .map(|rest| rest.chars().take_while(char::is_ascii_digit).collect::<String>());
        out.push(Capability {
            area: "event".into(),
            ios: state(mentions(&ios.code, &format!("EventKind::{event}"))),
            // Declared once, then used where the listener is attached.
            android: state(java.matches(constant.as_str()).count() > 1),
            web: state(wire.is_some_and(|code| web.contains(&format!("op.event === {code})")))),
            source: format!("crates/scion-ios/src/mounter.rs, {ANDROID_MOUNTER}, {WEB_SHELL}"),
            name: event,
        });
    }
    let handled = |found: bool| if found { WIRED } else { IGNORED }.to_string();
    for op in variants_of(&mutation, "MutationOp") {
        out.push(Capability {
            area: "op".into(),
            ios: handled(ios.handles(&format!("MutationOp::{op}"))),
            android: handled(java.contains(&format!("case OP_{}", screaming(&op)))),
            web: handled(web.contains(&format!("op.op === \"{op}\""))),
            source: format!("crates/scion-ios/src/mounter.rs, {ANDROID_MOUNTER}, {WEB_SHELL}"),
            name: op,
        });
    }

    let doc = read(&root.join(MOTION_DOC))?;
    for (area, heading) in [("motion", "## Platform wiring"), ("motion-verified", "## Verification status")] {
        let section = doc.split_once(heading).map_or("", |(_, rest)| rest);
        let section = section.split_once("\n## ").map_or(section, |(section, _)| section);
        let rows = section.lines().filter(|line| line.starts_with('|')).skip(2);
        for row in rows {
            let cells: Vec<&str> = row.trim_matches('|').split('|').map(str::trim).collect();
            if let [name, ios, android, web] = cells[..] {
                out.push(Capability {
                    area: area.into(),
                    name: name.into(),
                    ios: ios.into(),
                    android: android.into(),
                    web: web.into(),
                    source: MOTION_DOC.into(),
                });
            }
        }
    }
    Ok(out)
}

/// A host crate's code, without comments or strings.
struct Host {
    code: String,
}

impl Host {
    fn load(dir: &Path) -> Result<Self, String> {
        let mut code = String::new();
        let mut queue = vec![dir.to_path_buf()];
        while let Some(dir) = queue.pop() {
            for entry in fs::read_dir(&dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    queue.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let source = Source::new(read(&path)?);
                    code.push_str(&String::from_utf8_lossy(&source.code));
                    code.push('\n');
                }
            }
        }
        Ok(Self { code })
    }

    /// Whether some match arm for `variant` does something.
    fn handles(&self, variant: &str) -> bool {
        self.code.match_indices(variant).any(|(at, _)| {
            let rest = &self.code[at + variant.len()..];
            if rest.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
                return false;
            }
            let Some((_, body)) = rest.split_once("=>") else { return false };
            let body: String = body.chars().filter(|c| !c.is_whitespace()).take(3).collect();
            !body.starts_with("{}") && !body.starts_with("()")
        })
    }
}

fn variants_of(source: &Source, name: &str) -> Vec<String> {
    let code = String::from_utf8_lossy(&source.code);
    let Some(at) = code.find(&format!("pub enum {name} ")) else { return Vec::new() };
    let open = source.find(at, source.code.len(), b"{");
    let close = source.close(open, source.code.len());
    fields(source, "", (open + 1, close - 1), true).into_iter().map(|v| v.name).collect()
}

/// `SetTextStyle` as `SET_TEXT_STYLE`.
fn screaming(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.char_indices() {
        if c.is_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_uppercase());
    }
    out
}
