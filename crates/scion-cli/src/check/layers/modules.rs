//! What is inside a crate: its modules, what each of them uses, and how long its files are.
//!
//! The modules are found as the compiler finds them, from the crate root along `mod x;`, so a file that is
//! never compiled is not here. What only a test build has is left out. Names are followed through `use`,
//! globs and the re-exports of the crate root. **What a macro writes is not seen.**

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

use crate::check::{code_only, includes, literal_at, path_attributes, words};
use crate::project_docs::{manifest_settings, manifest_string};

/// The name of the crate root among the modules.
pub(super) const ROOT: &str = "";

/// How often a name is followed from one `use` to the next. Rust refuses a circle of them.
const MOST_HOPS: usize = 16;

/// A module, with what is written in it and not in the modules below it.
#[derive(Debug, Default)]
pub(super) struct Module {
    /// Where it is written; for one that is in several files, one of them.
    pub(super) file: PathBuf,
    /// The modules of the crate it names something of.
    pub(super) uses: BTreeSet<String>,
    /// What it names from outside of the crate, as far as two parts: `std::fs`.
    pub(super) outside: BTreeSet<String>,
    /// Every word that is no field or method.
    pub(super) words: BTreeSet<String>,
}

/// The source of a crate.
#[derive(Debug, Default)]
pub(super) struct Source {
    /// By path from the crate root, `store::saved`. The root is [`ROOT`].
    pub(super) modules: BTreeMap<String, Module>,
    /// The number of lines of each file.
    pub(super) files: BTreeMap<PathBuf, usize>,
    /// What could not be read, so that a module or a use may be missing.
    pub(super) unread: Vec<String>,
}

/// A `use`: `path` under the name `name`, or all there is in `path`.
#[derive(Clone, Debug)]
struct Import {
    path: Vec<String>,
    /// None for a glob.
    name: Option<String>,
}

/// A module as it is written, before the names in it are followed.
#[derive(Default)]
struct Written {
    file: PathBuf,
    imports: Vec<Import>,
    paths: BTreeSet<Vec<String>>,
    words: BTreeSet<String>,
    /// Those of `words` that no path leads to: the names a glob can have brought.
    bare: BTreeSet<String>,
    /// The names of its items.
    items: BTreeSet<String>,
}

type Modules = BTreeMap<String, Written>;

/// Reads the crate in `dir`, whose `Cargo.toml` is `manifest`.
pub(super) fn read_source(dir: &Path, manifest: &str) -> Source {
    let mut source = Source::default();
    let mut written = Modules::new();
    let mut pending: Vec<File> = roots(dir, manifest)
        .into_iter()
        .map(|path| File { module: ROOT.to_string(), below: path.parent().unwrap_or(dir).to_path_buf(), path })
        .collect();
    if pending.is_empty() {
        source.unread.push(format!("{} has no source file that is its root", dir.display()));
    }
    let mut seen = BTreeSet::new();
    while let Some(file) = pending.pop() {
        let real = file.path.canonicalize().unwrap_or_else(|_| file.path.clone());
        if !seen.insert((file.module.clone(), real.clone())) {
            continue;
        }
        match fs::read_to_string(&real) {
            Ok(text) => {
                source.files.insert(real, text.lines().count());
                read_file(&file, &text, &mut written, &mut pending, &mut source.unread);
            }
            Err(e) => source.unread.push(format!("cannot read {}: {e}", file.path.display())),
        }
    }
    source.modules = written.keys().map(|name| (name.clone(), follow(&written, name))).collect();
    source
}

/// Where the compiler starts: the library and the programs of the crate.
fn roots(dir: &Path, manifest: &str) -> Vec<PathBuf> {
    let mut roots = vec![dir.join(manifest_string(manifest, "lib.path").unwrap_or_else(|| "src/lib.rs".to_string()))];
    roots.push(dir.join("src/main.rs"));
    let programs = manifest_settings(manifest).into_iter().filter(|(path, _)| path == "[bin].path");
    roots.extend(programs.map(|(_, path)| dir.join(path.trim_matches(['"', '\'']))));
    for entry in fs::read_dir(dir.join("src/bin")).into_iter().flatten().flatten() {
        let path = entry.path();
        roots.push(if path.is_dir() { path.join("main.rs") } else { path });
    }
    roots.retain(|path| path.is_file() && path.extension().is_some_and(|ext| ext == "rs"));
    roots
}

/// A file to read as (a part of) `module`, whose own modules are files in `below`.
struct File {
    module: String,
    path: PathBuf,
    below: PathBuf,
}

fn read_file(file: &File, text: &str, written: &mut Modules, pending: &mut Vec<File>, unread: &mut Vec<String>) {
    let code = without_tests(&code_only(text));
    let beside = file.path.parent().unwrap_or(Path::new("")).to_path_buf();
    // The module that each inline `mod x { .. }` opens, with the depth of its braces.
    let mut open = vec![(file.module.clone(), file.below.clone(), 0usize)];
    let mut depth = 0usize;
    written.entry(file.module.clone()).or_default().file.clone_from(&file.path);

    for at in includes(&code) {
        // What a build script writes is not of the project.
        if text[at..].trim_start().starts_with("concat!") {
            continue;
        }
        match literal_at(&code, text, at) {
            Some(name) => pending.push(File { module: file.module.clone(), path: beside.join(name), below: file.below.clone() }),
            None => unread.push(format!("an `include!` of {} does not say of what", file.path.display())),
        }
    }

    let tokens = tokens(&code);
    let word = |i: usize| tokens.get(i).map(|token| token.text).filter(|text| is_word(text));
    let is = |i: usize, text: &str| tokens.get(i).is_some_and(|token| token.text == text);
    let paths = path_attributes(&code);
    let mut i = 0;
    while i < tokens.len() {
        let here = open.last().expect("the module of the file is never closed").0.clone();
        let module = written.entry(here.clone()).or_default();
        if module.file.as_os_str().is_empty() {
            module.file.clone_from(&file.path);
        }
        match tokens[i].text {
            "{" => depth += 1,
            "}" => {
                depth = depth.saturating_sub(1);
                if open.len() > 1 && open.last().is_some_and(|(.., at)| *at > depth) {
                    open.pop();
                }
            }
            "mod" if word(i + 1).is_some() => {
                let name = tokens[i + 1].text;
                module.items.insert(name.to_string());
                let (_, below, _) = open.last().expect("as above");
                let child = join(&here, name);
                if is(i + 2, "{") {
                    depth += 1;
                    let below = below.join(name);
                    open.push((child, below, depth));
                } else if is(i + 2, ";") {
                    let start = tokens[i].at;
                    let named = paths.iter().filter(|at| **at < start && !code[**at..start].contains([';', '{', '}']));
                    let named: Vec<PathBuf> = named
                        .filter_map(|at| literal_at(&code, text, *at))
                        .map(|name| if open.len() == 1 { beside.join(name) } else { below.join(name) })
                        .collect();
                    match child_file(named, below, name) {
                        Some((path, below)) => pending.push(File { module: child, path, below }),
                        None => unread.push(format!("`mod {name};` of {} has no file", file.path.display())),
                    }
                }
                i += 3;
                continue;
            }
            // Not the `use<'a>` of a type.
            "use" if !is(i + 1, "<") => {
                i += 1;
                import(&tokens, &mut i, &[], &mut module.imports);
                continue;
            }
            text if is_word(text) => {
                let after = i.checked_sub(1).map(|before| tokens[before].text);
                // The rest of a path that began before, or a field or method.
                let begins = match after {
                    Some("::") => !i.checked_sub(2).is_some_and(|i| is_word(tokens[i].text) || tokens[i].text == ">"),
                    Some(".") => false,
                    _ => true,
                };
                if matches!(text, "fn" | "struct" | "enum" | "trait" | "const" | "static" | "type" | "union") {
                    module.items.extend(word(i + 1).map(str::to_string));
                } else if begins {
                    let mut path = vec![text.to_string()];
                    while is(i + 1, "::") && word(i + 2).is_some() {
                        i += 2;
                        path.push(tokens[i].text.to_string());
                    }
                    module.words.extend(path.iter().cloned());
                    module.bare.insert(path[0].clone());
                    if path.len() > 1 {
                        module.paths.insert(path);
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
}

/// The file of `mod name;`, and where the files of its own modules are. `named` are those its `#[path]` says.
fn child_file(named: Vec<PathBuf>, below: &Path, name: &str) -> Option<(PathBuf, PathBuf)> {
    if !named.is_empty() {
        let path = named.into_iter().find(|path| path.is_file())?;
        let below = path.parent()?.to_path_buf();
        return Some((path, below));
    }
    let files = [below.join(format!("{name}.rs")), below.join(name).join("mod.rs")];
    files.into_iter().find(|path| path.is_file()).map(|path| (path, below.join(name)))
}

fn join(module: &str, name: &str) -> String {
    if module == ROOT { name.to_string() } else { format!("{module}::{name}") }
}

fn parent(module: &str) -> &str {
    module.rsplit_once("::").map_or(ROOT, |(parent, _)| parent)
}

struct Token<'a> {
    text: &'a str,
    at: usize,
}

fn is_word(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
}

/// Words, `::` and single characters. `code` is what [`code_only`] leaves, so it has no other than ASCII.
fn tokens(code: &str) -> Vec<Token<'_>> {
    let bytes = code.as_bytes();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let part = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
        let len = if part(&bytes[at]) {
            bytes[at..].iter().take_while(|b| part(b)).count()
        } else if bytes[at..].starts_with(b"::") {
            2
        } else {
            1
        };
        if !bytes[at].is_ascii_whitespace() {
            tokens.push(Token { text: &code[at..at + len], at });
        }
        at += len;
    }
    tokens
}

/// Reads the tree of a `use` from `i` on, below `prefix`, and leaves `i` after it.
fn import(tokens: &[Token], i: &mut usize, prefix: &[String], found: &mut Vec<Import>) {
    let mut path = prefix.to_vec();
    let mut alias = None;
    while let Some(token) = tokens.get(*i) {
        match token.text {
            "::" => *i += 1,
            "{" => {
                *i += 1;
                while let Some(token) = tokens.get(*i) {
                    match token.text {
                        "}" => {
                            *i += 1;
                            return;
                        }
                        text if is_word(text) || matches!(text, "::" | "{" | "*") => import(tokens, i, &path, found),
                        _ => *i += 1,
                    }
                }
                return;
            }
            "*" => {
                *i += 1;
                found.push(Import { path, name: None });
                return;
            }
            "as" => {
                alias = tokens.get(*i + 1).map(|token| token.text.to_string());
                *i += 2;
            }
            text if is_word(text) => {
                path.push(text.to_string());
                *i += 1;
            }
            _ => break,
        }
    }
    if path.len() > 1 && path.last().is_some_and(|last| last == "self") {
        path.pop();
    }
    if let Some(name) = alias.or_else(|| path.last().cloned()) {
        found.push(Import { path, name: Some(name) });
    }
}

/// `code` with every item blanked that only a test build has.
fn without_tests(code: &str) -> String {
    let compact = |text: &str| text.split_whitespace().collect::<String>();
    let mut kept = code.to_string();
    for end in words(code, "cfg").collect::<Vec<_>>() {
        let before = compact(&code[code[..end].rfind('#').unwrap_or(end)..end]);
        let Some(condition) = code[end..].trim_start().strip_prefix('(').and_then(|rest| {
            let start = code.len() - rest.len();
            closing(code, start).map(|close| (compact(&code[start..close]), close))
        }) else {
            continue;
        };
        let (condition, close) = condition;
        let only_tests = condition == "test"
            || (condition.starts_with("all(") && words(&condition, "test").next().is_some() && !condition.contains("not("));
        if !only_tests {
            continue;
        }
        let (from, to) = match before.as_str() {
            "#![cfg" => (0, code.len()),
            "#[cfg" => {
                let from = close + 1 + code[close + 1..].find(']').map_or(0, |at| at + 1);
                (from, item_end(code, from))
            }
            _ => continue,
        };
        let blank: String = code[from..to].chars().map(|c| if c == '\n' { '\n' } else { ' ' }).collect();
        kept.replace_range(from..to, &blank);
    }
    kept
}

/// Where the bracket that is open at `start` closes.
fn closing(code: &str, start: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (at, c) in code[start..].char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth == 0 => return Some(start + at),
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Where the item, field or arm ends that starts at `from`, attributes of its own included.
fn item_end(code: &str, from: usize) -> usize {
    let head = &code[from..];
    let head = &head[..head.find(['{', ';']).unwrap_or(head.len())];
    let has = |names: &[&str]| names.iter().any(|name| words(head, name).next().is_some());
    let is_import = has(&["use"]) && !has(&["fn"]);
    let is_item = has(&["use", "fn", "mod", "struct", "enum", "trait", "impl", "const", "static", "type", "extern", "union"]);
    let mut depth = 0usize;
    for (at, c) in code[from..].char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth == 0 => return from + at,
            ')' | ']' | '}' => {
                depth -= 1;
                if c == '}' && depth == 0 && !is_import {
                    return from + at + 1;
                }
            }
            ';' if depth == 0 => return from + at + 1,
            ',' if depth == 0 && !is_item => return from + at + 1,
            _ => {}
        }
    }
    code.len()
}

/// Where a path leads.
enum Leads {
    /// To this module, or to an item in it.
    Inside(String),
    /// Out of the crate, as this path.
    Outside(Vec<String>),
}

fn follow(modules: &Modules, name: &str) -> Module {
    let written = &modules[name];
    let mut module = Module { file: written.file.clone(), words: written.words.clone(), ..Module::default() };
    let mut leads = |to: Option<Leads>| match to {
        Some(Leads::Inside(to)) if to != name => {
            module.uses.insert(to);
        }
        Some(Leads::Outside(path)) => {
            module.outside.insert(path.iter().take(2).cloned().collect::<Vec<_>>().join("::"));
        }
        _ => {}
    };
    for path in &written.paths {
        leads(lead(modules, name, path, 0));
    }
    for Import { path, .. } in &written.imports {
        leads(lead(modules, name, path, 0));
    }
    // Which names of a glob are used, the words of the module say.
    for from in globs(modules, name) {
        for word in &written.bare {
            if let Some(holder) = holder(modules, &from, word) {
                leads(within(modules, &holder, std::slice::from_ref(word), 0));
            }
        }
    }
    module
}

/// The modules of the crate that `module` imports all of.
fn globs(modules: &Modules, module: &str) -> Vec<String> {
    let base = |path: &Vec<String>| {
        let mut rest = path.as_slice();
        let mut base = module.to_string();
        while let Some((first, more)) = rest.split_first() {
            base = match first.as_str() {
                "crate" => ROOT.to_string(),
                "self" => base,
                "super" => parent(&base).to_string(),
                name => Some(join(&base, name)).filter(|child| modules.contains_key(child))?,
            };
            rest = more;
        }
        Some(base)
    };
    let imports = modules.get(module).into_iter().flat_map(|written| &written.imports);
    imports.filter(|import| import.name.is_none()).filter_map(|import| base(&import.path)).collect()
}

/// The module that `word` is a name in, when it is looked for in `module`: there, or in one it imports all of.
fn holder(modules: &Modules, module: &str, word: &str) -> Option<String> {
    let mut seen = BTreeSet::from([module.to_string()]);
    let mut pending = VecDeque::from([module.to_string()]);
    while let Some(module) = pending.pop_front() {
        let written = modules.get(&module)?;
        let has = written.items.contains(word)
            || modules.contains_key(&join(&module, word))
            || written.imports.iter().any(|import| import.name.as_deref() == Some(word));
        if has {
            return Some(module);
        }
        pending.extend(globs(modules, &module).into_iter().filter(|from| seen.insert(from.clone())));
    }
    None
}

/// Where `path` leads from inside `module`.
fn lead(modules: &Modules, module: &str, path: &[String], hops: usize) -> Option<Leads> {
    let (first, rest) = path.split_first()?;
    if hops > MOST_HOPS {
        return None;
    }
    match first.as_str() {
        "crate" => within(modules, ROOT, rest, hops),
        "self" => within(modules, module, rest, hops),
        "super" => {
            let (mut base, mut rest) = (parent(module), rest);
            while let Some(("super", more)) = rest.split_first().map(|(first, more)| (first.as_str(), more)) {
                (base, rest) = (parent(base), more);
            }
            within(modules, base, rest, hops)
        }
        "Self" => None,
        _ if modules.contains_key(&join(module, first)) => within(modules, module, path, hops),
        _ => {
            let written = modules.get(module)?;
            let named = |import: &&Import| import.name.as_deref() == Some(first) && import.path.first() != Some(first);
            if let Some(import) = written.imports.iter().find(named) {
                let path: Vec<String> = import.path.iter().chain(rest).cloned().collect();
                return lead(modules, module, &path, hops + 1);
            }
            if let Some(holder) = globs(modules, module).iter().find_map(|from| holder(modules, from, first)) {
                return within(modules, &holder, path, hops + 1);
            }
            // The type of an associated function, and no crate: `Vec::new`.
            let is_crate = first.starts_with(|c: char| c.is_ascii_lowercase()) && !written.items.contains(first);
            is_crate.then(|| Leads::Outside(path.to_vec()))
        }
    }
}

/// Where `path` leads from `base` down. A name that the crate root only passes on leads to where it is from.
fn within(modules: &Modules, base: &str, path: &[String], hops: usize) -> Option<Leads> {
    let (mut base, mut path) = (base.to_string(), path);
    while let Some((first, rest)) = path.split_first() {
        let child = join(&base, first);
        if !modules.contains_key(&child) {
            break;
        }
        (base, path) = (child, rest);
    }
    let Some(name) = path.first().filter(|_| base == ROOT) else { return Some(Leads::Inside(base)) };
    let root = modules.get(ROOT)?;
    if hops > MOST_HOPS {
        return None;
    }
    if let Some(import) = root.imports.iter().find(|import| import.name.as_ref() == Some(name)) {
        let path: Vec<String> = import.path.iter().chain(&path[1..]).cloned().collect();
        return lead(modules, ROOT, &path, hops + 1);
    }
    match holder(modules, ROOT, name) {
        Some(from) if from != ROOT => within(modules, &from, path, hops + 1),
        _ => Some(Leads::Inside(base)),
    }
}

/// The modules that use each other in a circle, each circle by the shortest way round. Only modules side by
/// side count: one and those inside it are a whole.
pub(super) fn circles(modules: &BTreeMap<String, Module>) -> Vec<Vec<String>> {
    let mut beside: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (from, module) in modules {
        for to in &module.uses {
            let (from, to): (Vec<&str>, Vec<&str>) = (from.split("::").collect(), to.split("::").collect());
            let shared = from.iter().zip(&to).take_while(|(from, to)| from == to).count();
            // One of them is inside the other, or is the root.
            if shared == from.len() || shared == to.len() || from == [ROOT] || to == [ROOT] {
                continue;
            }
            beside.entry(from[..=shared].join("::")).or_default().insert(to[..=shared].join("::"));
        }
    }
    let mut found: Vec<Vec<String>> = Vec::new();
    let mut known = BTreeSet::new();
    for start in beside.keys() {
        if known.contains(start) {
            continue;
        }
        let Some(circle) = way(&beside, start, start) else { continue };
        // All that are in one circle or another with it are one thing to untangle.
        known.extend(beside.keys().filter(|other| {
            *other == start || (way(&beside, start, other).is_some() && way(&beside, other, start).is_some())
        }).cloned());
        found.push(circle);
    }
    found
}

/// The shortest way of at least one step from `from` to `to`, both included.
fn way(beside: &BTreeMap<String, BTreeSet<String>>, from: &str, to: &str) -> Option<Vec<String>> {
    let mut seen = BTreeSet::new();
    let mut ways = VecDeque::from([vec![from.to_string()]]);
    while let Some(so_far) = ways.pop_front() {
        for next in beside.get(so_far.last()?).into_iter().flatten() {
            let longer: Vec<String> = so_far.iter().chain([next]).cloned().collect();
            if next == to {
                return Some(longer);
            }
            if seen.insert(next) {
                ways.push_back(longer);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The source of a crate with these files in `src`.
    fn source(name: &str, files: &[(&str, &str)]) -> Source {
        let dir = std::env::temp_dir().join(format!("scion-modules-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for (file, text) in files {
            let path = dir.join("src").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let source = read_source(&dir, "[package]\nname = \"x\"\n");
        fs::remove_dir_all(dir).unwrap();
        source
    }

    fn uses(source: &Source, module: &str) -> Vec<String> {
        source.modules[module].uses.iter().cloned().collect()
    }

    /// Each way to write the same dependency of `state` on `screens::home`.
    #[test]
    fn a_module_is_found_however_it_is_named() {
        for (way, lib, state) in [
            ("a path", "", "fn f() { crate::screens::home::draw(); }"),
            ("a use", "", "use crate::screens::home::draw;"),
            ("a group", "", "use crate::{other::X, screens::{home::{self, draw}}};"),
            ("super", "", "use super::screens::home;"),
            ("an alias", "", "use crate::screens as s; fn f() { s::home::draw(); }"),
            ("the crate under a name", "", "use crate as app; fn f() { app::screens::home::draw(); }"),
            ("a re-export", "pub use screens::home::draw;", "fn f() { crate::draw(); }"),
            ("a re-export under a name", "pub use screens::home::draw as paint;", "use crate::paint;"),
            ("a glob of the root", "", "use crate::*; fn f() { screens::home::draw(); }"),
            ("a re-export by glob", "pub use screens::home::*;", "use crate::draw;"),
            ("a glob of both", "pub use screens::home::*;", "use crate::*; fn f() { draw(); }"),
            ("a macro's argument", "", "fn f() { println!(\"{}\", crate::screens::home::draw()); }"),
        ] {
            let lib = format!("mod other;\nmod screens;\nmod state;\n{lib}\n");
            let source = source(
                "ways",
                &[
                    ("lib.rs", &lib),
                    ("other.rs", "pub struct X;"),
                    ("screens/mod.rs", "pub mod home;"),
                    ("screens/home.rs", "pub fn draw() {}"),
                    ("state.rs", state),
                ],
            );
            assert_eq!(source.unread, Vec::<String>::new(), "{way}");
            assert!(uses(&source, "state").contains(&"screens::home".to_string()), "{way}: {:?}", uses(&source, "state"));
        }
    }

    #[test]
    fn what_only_looks_like_a_use_is_none() {
        let state = "//! See [`crate::screens`].\n// crate::screens::home\nconst S: &str = \"crate::screens::home\";\n\
                     pub struct State { screens: u8 }\nimpl State { pub fn screens(&self) -> u8 { self.screens } }\n\
                     #[cfg(test)]\nuse crate::screens::home;\n#[cfg(all(test, unix))]\nfn t() { crate::screens::home(); }\n\
                     pub fn after() { let _ = std::mem::size_of::<u8>(); }\n#[cfg(test)]\nmod tests { use crate::screens::*; }\n";
        let source = source("none", &[("lib.rs", "mod screens; mod state;"), ("screens.rs", "pub fn home() {}"), ("state.rs", state)]);
        assert_eq!(uses(&source, "state"), Vec::<String>::new());
        // What follows an item of a test is read again.
        assert_eq!(source.modules["state"].outside.iter().collect::<Vec<_>>(), ["std::mem"]);
    }

    #[test]
    fn what_is_used_from_outside_is_named() {
        let lib = "use std::{fmt, fs::{self, File}};\nuse serde::Serialize as S;\nuse std as system;\n\
                   fn f() { let _: Vec<u8> = Vec::new(); system::net::x(); ::std::process::exit(1); }\n\
                   fn g(x: &str) -> impl Sized + use<'_> { let _ = x; tokio::fs::read(x) }";
        let source = source("outside", &[("lib.rs", lib)]);
        let outside: Vec<&str> = source.modules[ROOT].outside.iter().map(String::as_str).collect();
        assert_eq!(outside, ["serde::Serialize", "std", "std::fmt", "std::fs", "std::net", "std::process", "tokio::fs"]);
    }

    #[test]
    fn the_modules_are_those_the_compiler_reads() {
        let source = source(
            "tree",
            &[
                ("lib.rs", "pub mod a { pub mod b; }\n#[path = \"odd.rs\"]\nmod c;\nmod d;\ninclude!(\"more.rs\");\n"),
                ("a/b.rs", "pub fn f() {}\n\n"),
                ("odd.rs", ""),
                ("d.rs", "mod e;"),
                ("d/e.rs", ""),
                ("more.rs", "mod f { pub fn g() { crate::d::x(); } }"),
                ("never.rs", "use crate::d;"),
            ],
        );
        let modules: Vec<&str> = source.modules.keys().map(String::as_str).collect();
        assert_eq!(modules, ["", "a", "a::b", "c", "d", "d::e", "f"]);
        assert_eq!(uses(&source, "f"), ["d"]);
        assert_eq!(source.files.len(), 6);
        assert_eq!(source.files.iter().find(|(file, _)| file.ends_with("b.rs")).unwrap().1, &2);
        assert_eq!(source.unread, Vec::<String>::new());
    }

    #[test]
    fn what_is_not_there_is_said() {
        let source_of = |lib: &str| source("unread", &[("lib.rs", lib)]).unread;
        assert!(source_of("mod gone;")[0].contains("`mod gone;`"));
        assert!(source_of("include!(\"gone.rs\");")[0].contains("gone.rs"));
        assert!(source_of("#[cfg(test)]\nmod gone;").is_empty());
        assert!(read_source(Path::new("/nowhere"), "").unread[0].contains("no source file"));
    }

    #[test]
    fn a_circle_is_found_once_and_a_child_makes_none() {
        let files = |c: &'static str| {
            [
                ("lib.rs", "mod a; mod b; mod c; mod d;"),
                ("a.rs", "use crate::b::x; mod inner { use super::y; } use self::inner as i; pub fn y() {}"),
                ("b.rs", "pub mod x { use crate::c; }"),
                ("c.rs", c),
                ("d.rs", "use crate::a;"),
            ]
        };
        assert_eq!(circles(&source("line", &files("")).modules), Vec::<Vec<String>>::new());
        assert_eq!(circles(&source("circle", &files("use crate::a;")).modules), [["a", "b", "c", "a"]]);
    }
}
