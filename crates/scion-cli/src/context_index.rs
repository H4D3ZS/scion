//! Reads, out of the framework's source, which hosts mount each native component and act on each
//! `scion:` tag, for the `scion_native` tool.
//!
//! `build.rs` runs [`build_native`] and stores the rows with the API index, so an installed CLI
//! answers for the sources it was built from. It must therefore use `std` only.
//!
//! A host's answer comes from its code and never from the contracts. What it declares is found by
//! following the argument of its `native::declare(..)` call through the constants and functions it
//! names; a tag it mentions anywhere else is one it acts on, or refuses.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::api_index::Source;

/// Separates the fields of one record.
const FIELD: char = '\x1f';

/// The tag constants, and what each is.
const TAGS: &str = "crates/scion-core/src/native.rs";
/// The widget kinds.
const KINDS: &str = "crates/scion-core/src/mutation.rs";
/// Where each host creates the view of a widget kind, and the text its arm for `Slider` starts with.
const MOUNTERS: [(&str, &str); 3] = [
    ("crates/scion-ios/src/mounter.rs", "WidgetKind::"),
    ("templates/android-runner/src/dev/scion/runner/ScionViewMounter.java", "case KIND_"),
    ("crates/scion-web/src/dom.rs", "WidgetKind::"),
];
/// The hosts, in the order of [`NativeTag::hosts`].
pub const HOSTS: [&str; 3] = ["ios", "android", "web"];

/// The host declares the tag, so `native::supports` is true there.
pub const DECLARED: &str = "declared";
/// The host's code acts on the tag, but it is not declared, so `native::supports` is false there.
pub const UNDECLARED: &str = "undeclared";
/// The host's code refuses the tag.
pub const REFUSED: &str = "refused";
/// The host's code does not mention the tag.
pub const UNREAD: &str = "unread";
/// The host declares tags in a way this file cannot follow. A test fails while that is so.
pub const UNKNOWN: &str = "unknown";

/// What one host does with a tag.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostRow {
    /// [`DECLARED`], [`UNDECLARED`], [`REFUSED`], [`UNREAD`] or [`UNKNOWN`].
    pub state: String,
    /// The reason it gives, when it refuses.
    pub why: String,
    /// `file:line` the state was read from; empty for [`UNREAD`].
    pub source: String,
}

/// One tag of `scion_core::native`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NativeTag {
    /// `scion:native:menu`.
    pub tag: String,
    /// `MENU`.
    pub constant: String,
    /// First sentence of the constant's docs.
    pub is: String,
    /// Public `scion-ui` functions that build it, as `name file:line`.
    pub builders: Vec<String>,
    /// The `scion-ui` functions those call instead where the host does not declare it.
    pub drawn: Vec<String>,
    /// One row for each of [`HOSTS`].
    pub hosts: [HostRow; 3],
}

/// Where each host creates the view of one widget kind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WidgetSite {
    /// The `WidgetKind` variant.
    pub kind: String,
    /// `file:line` for each of [`HOSTS`]; empty where the host has no arm for it.
    pub sources: [String; 3],
}

/// Serializes the rows, one per line, to follow those of the API index.
#[must_use]
pub fn encode(tags: &[NativeTag], sites: &[WidgetSite]) -> String {
    let mut out = String::new();
    let mut push = |fields: Vec<&str>| {
        out.push_str(&fields.join(&FIELD.to_string()).replace('\n', " "));
        out.push('\n');
    };
    for t in tags {
        let (builders, drawn) = (t.builders.join("|"), t.drawn.join("|"));
        let mut fields = vec!["T", &t.tag, &t.constant, &t.is, &builders, &drawn];
        fields.extend(t.hosts.iter().flat_map(|h| [h.state.as_str(), &h.why, &h.source]));
        push(fields);
    }
    for s in sites {
        push(["W", &s.kind].into_iter().chain(s.sources.iter().map(String::as_str)).collect());
    }
    out
}

/// Reads what [`encode`] wrote, skipping every other line.
#[must_use]
pub fn decode(text: &str) -> (Vec<NativeTag>, Vec<WidgetSite>) {
    let list = |field: String| field.split('|').filter(|b| !b.is_empty()).map(str::to_string).collect();
    let (mut tags, mut sites) = (Vec::new(), Vec::new());
    for line in text.lines() {
        let mut fields = line.split(FIELD).map(str::to_string);
        let row = fields.next();
        let mut next = || fields.next().unwrap_or_default();
        match row.as_deref() {
            Some("T") => tags.push(NativeTag {
                tag: next(),
                constant: next(),
                is: next(),
                builders: list(next()),
                drawn: list(next()),
                hosts: std::array::from_fn(|_| HostRow { state: next(), why: next(), source: next() }),
            }),
            Some("W") => sites.push(WidgetSite { kind: next(), sources: std::array::from_fn(|_| next()) }),
            _ => {}
        }
    }
    (tags, sites)
}

/// Reads the rows from the framework checkout at `root`.
///
/// # Errors
/// When a source is missing.
pub fn build_native(root: &Path) -> Result<(Vec<NativeTag>, Vec<WidgetSite>), String> {
    let mut tags = tag_constants(&File::load(root, Path::new(TAGS))?);
    for (i, name) in HOSTS.into_iter().enumerate() {
        let host = Files::load(root, &format!("crates/scion-{name}/src"))?;
        let declared = host.declared(&tags);
        for tag in &mut tags {
            tag.hosts[i] = host.row(tag, &declared);
        }
    }
    let ui = Files::load(root, "crates/scion-ui/src")?;
    for tag in &mut tags {
        (tag.builders, tag.drawn) = ui.builders(tag);
    }

    let kinds = File::load(root, Path::new(KINDS))?;
    let mut mounters = Vec::new();
    for (path, _) in MOUNTERS {
        mounters.push(File::load(root, Path::new(path))?);
    }
    let sites = kinds.variants("WidgetKind").into_iter().map(|kind| {
        let sources = std::array::from_fn(|i| {
            let (_, prefix) = MOUNTERS[i];
            let name = if prefix.starts_with("case") { screaming(&kind) } else { kind.clone() };
            mounters[i].arm(&format!("{prefix}{name}")).unwrap_or_default()
        });
        WidgetSite { kind, sources }
    });
    Ok((tags, sites.collect()))
}

/// The `pub const NAME: &str = "scion:..";` items at the top level of `native.rs`.
fn tag_constants(file: &File) -> Vec<NativeTag> {
    let mut docs: Vec<&str> = Vec::new();
    let mut found = Vec::new();
    for line in file.source.text.lines() {
        if let Some(doc) = line.strip_prefix("///") {
            docs.push(doc.trim());
            continue;
        }
        if let Some((constant, value)) = line.strip_prefix("pub const ").and_then(|rest| rest.split_once(": &str = \"")) {
            let text = docs.join(" ");
            found.push(NativeTag {
                tag: value.trim_end_matches("\";").to_string(),
                constant: constant.to_string(),
                is: unlinked(text.split_once(". ").map_or(text.as_str(), |(first, _)| first).trim_end_matches('.')),
                ..NativeTag::default()
            });
        }
        docs.clear();
    }
    found
}

/// `` [`Name`](path) `` as `` `Name` ``.
fn unlinked(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, link)) = rest.split_once("[`") {
        out.push_str(before);
        out.push('`');
        let (name, after) = link.split_once("`]").unwrap_or((link, ""));
        out.push_str(name);
        out.push('`');
        rest = after.strip_prefix('(').and_then(|path| path.split_once(')')).map_or(after, |(_, rest)| rest);
    }
    out + rest
}

/// A function or constant of a file: its name, whether it is public, and the offsets it spans.
struct Def {
    name: String,
    /// The type whose `impl` it is in, if any.
    owner: String,
    is_fn: bool,
    public: bool,
    start: usize,
    end: usize,
}

struct File {
    /// Path from the checkout.
    path: String,
    source: Source,
    /// `source.code` as text: the same offsets, with comments and strings blanked.
    code: String,
    /// Offset where the tests start.
    end: usize,
    defs: Vec<Def>,
}

impl File {
    fn load(root: &Path, path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(root.join(path)).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let source = Source::new(text);
        let code = String::from_utf8_lossy(&source.code).into_owned();
        // Test modules follow the code they test.
        let end = code.find("\n#[cfg(test)]\nmod ").unwrap_or(code.len());
        let defs = definitions(&source, &code[..end]);
        Ok(Self { path: path.to_string_lossy().replace('\\', "/"), source, code, end, defs })
    }

    fn at(&self, offset: usize) -> String {
        format!("{}:{}", self.path, self.source.line(offset))
    }

    /// The innermost definition around `offset`.
    fn def_at(&self, offset: usize) -> Option<&Def> {
        self.defs.iter().filter(|d| d.start <= offset && offset < d.end).min_by_key(|d| d.end - d.start)
    }

    /// Offsets between `from` and `to` where the file names one of `names`, or writes `tag` as a whole
    /// string.
    fn mentions(&self, (from, to): (usize, usize), tag: &str, names: &BTreeSet<String>) -> Vec<usize> {
        let literal = format!("\"{tag}\"");
        let strings = self.source.uncommented[from..to].match_indices(&literal).map(|(at, _)| at + from);
        let names = names.iter().flat_map(|name| words(&self.code[from..to], name).map(|at| at + from));
        let mut found: Vec<usize> = strings.chain(names).collect();
        found.sort_unstable();
        found.dedup();
        found
    }

    /// The variants of a public enum.
    fn variants(&self, name: &str) -> Vec<String> {
        let Some(start) = self.code.find(&format!("pub enum {name} ")) else { return Vec::new() };
        let open = self.source.find(start, self.end, b"{");
        let close = self.source.close(open, self.end);
        let lines = self.code[open + 1..close - 1].lines().map(str::trim);
        lines
            .filter(|line| line.starts_with(|c: char| c.is_ascii_uppercase()))
            .map(|line| line.chars().take_while(|c| c.is_alphanumeric()).collect())
            .collect()
    }

    /// `file:line` of the arm for `pattern` where the file creates a view. An arm with a condition is a
    /// special case of the kind, so it is not the one.
    fn arm(&self, pattern: &str) -> Option<String> {
        let start = ["fn create_view(", "void createView(", "MutationOp::CreateView {"]
            .iter()
            .find_map(|head| self.code.find(head))?;
        let guarded = |at: &usize| {
            let head = self.code[start + at..].split("=>").next().unwrap_or_default();
            // Java's cases have no conditions.
            !pattern.starts_with("case") && words(head, "if").next().is_some()
        };
        words(&self.code[start..], pattern).find(|at| !guarded(at)).map(|at| self.at(start + at))
    }
}

/// Where `name` stands as a whole word.
fn words<'a>(code: &'a str, name: &'a str) -> impl Iterator<Item = usize> + 'a {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    code.match_indices(name)
        .map(|(at, _)| at)
        .filter(move |&at| !code[..at].ends_with(part) && !code[at + name.len()..].starts_with(part))
}

/// Every `fn`, `const` and `static` in `code`.
fn definitions(source: &Source, code: &str) -> Vec<Def> {
    let impls = impl_blocks(source, code);
    let mut found = Vec::new();
    for keyword in ["fn", "const", "static"] {
        for at in words(code, keyword) {
            let rest = code[at + keyword.len()..].trim_start();
            let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            // `const fn`, `*const T`, `const { .. }`.
            if name.is_empty() || name == "fn" || code[..at].ends_with('*') {
                continue;
            }
            let is_fn = keyword == "fn";
            let end = if is_fn {
                let open = source.find(at, code.len(), b"{;");
                if code.as_bytes().get(open) == Some(&b'{') { source.close(open, code.len()) } else { open }
            } else {
                source.find(at, code.len(), b";")
            };
            let line = code[..at].rfind('\n').map_or(0, |n| n + 1);
            let inside = impls.iter().filter(|(from, to, ..)| *from <= at && at < *to).max_by_key(|(from, ..)| *from);
            let (owner, of_trait) = inside.map_or((String::new(), false), |(_, _, owner, of_trait)| (owner.clone(), *of_trait));
            let public = code[line..at].trim_start().starts_with("pub ") || (is_fn && of_trait);
            found.push(Def { name, owner, is_fn, public, start: at, end });
        }
    }
    found
}

/// The `impl` blocks of `code`: their offsets, the type, and whether they implement a trait, whose
/// methods are as public as it is.
fn impl_blocks(source: &Source, code: &str) -> Vec<(usize, usize, String, bool)> {
    let starts = code.match_indices("\nimpl").map(|(at, _)| at + 1);
    let blocks = starts.map(|at| {
        let open = source.find(at, code.len(), b"{");
        let head = &code[at..open];
        let target = head.split(" for ").last().unwrap_or(head).trim_start_matches("impl").trim();
        let target = if target.starts_with('<') { target.split_once("> ").map_or(target, |(_, rest)| rest) } else { target };
        let name = target.split(['<', ' ']).next().unwrap_or(target);
        let name = name.rsplit("::").next().unwrap_or(name).to_string();
        (at, source.close(open, code.len()), name, head.contains(" for "))
    });
    blocks.collect()
}

/// A crate's source files.
struct Files(Vec<File>);

/// What a host declares: for each tag its `file:line`, and the parts of the source that say so.
struct Declared {
    tags: Vec<(String, String)>,
    /// File and offsets.
    ranges: Vec<(usize, usize, usize)>,
}

impl Files {
    fn load(root: &Path, dir: &str) -> Result<Self, String> {
        let mut paths: Vec<PathBuf> = Vec::new();
        let mut queue = vec![root.join(dir)];
        while let Some(dir) = queue.pop() {
            for entry in fs::read_dir(&dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    queue.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    paths.push(path);
                }
            }
        }
        paths.sort();
        let files = paths.iter().map(|path| File::load(root, path.strip_prefix(root).unwrap_or(path)));
        files.collect::<Result<_, _>>().map(Self)
    }

    /// The names this crate may use for `tag`: the constant itself and the crate's own aliases of it.
    fn names(&self, tag: &NativeTag) -> BTreeSet<String> {
        let mut names = BTreeSet::from([format!("native::{}", tag.constant)]);
        for file in &self.0 {
            if imports(file, &tag.constant) {
                names.insert(tag.constant.clone());
            }
            for def in file.defs.iter().filter(|d| !d.is_fn) {
                let text = file.source.uncommented[def.start..def.end].split_once('=').map_or("", |(_, value)| value.trim());
                if text == format!("\"{}\"", tag.tag) || text.ends_with(&format!("native::{}", tag.constant)) {
                    names.insert(def.name.clone());
                }
            }
        }
        names
    }

    /// Follows `native::declare(..)` through what its argument names.
    fn declared(&self, tags: &[NativeTag]) -> Declared {
        let mut found = Declared { tags: Vec::new(), ranges: Vec::new() };
        for (i, file) in self.0.iter().enumerate() {
            for at in words(&file.code[..file.end], "native::declare") {
                let open = at + "native::declare".len();
                if file.code[open..].starts_with('(') {
                    found.ranges.push((i, open, file.source.close(open, file.end)));
                }
            }
        }
        let mut next = 0;
        while let Some(&(i, from, to)) = found.ranges.get(next) {
            next += 1;
            for name in named(&self.0[i].code[from..to]) {
                for (j, file) in self.0.iter().enumerate() {
                    for def in file.defs.iter().filter(|d| d.name == name) {
                        let range = (j, def.start, def.end);
                        if !found.ranges.contains(&range) {
                            found.ranges.push(range);
                        }
                    }
                }
            }
        }
        for tag in tags {
            let names = self.names(tag);
            let place = found.ranges.iter().find_map(|&(i, from, to)| {
                let file = &self.0[i];
                file.mentions((from, to), &tag.tag, &names).first().map(|&at| file.at(at))
            });
            found.tags.extend(place.map(|place| (tag.tag.clone(), place)));
        }
        found
    }

    fn row(&self, tag: &NativeTag, declared: &Declared) -> HostRow {
        if let Some((_, source)) = declared.tags.iter().find(|(known, _)| *known == tag.tag) {
            return HostRow { state: DECLARED.into(), why: String::new(), source: source.clone() };
        }
        if let Some(&(i, at, _)) = declared.ranges.first().filter(|_| declared.tags.is_empty()) {
            return HostRow { state: UNKNOWN.into(), why: String::new(), source: self.0[i].at(at) };
        }
        let names = self.names(tag);
        for (i, file) in self.0.iter().enumerate() {
            for at in file.mentions((0, file.end), &tag.tag, &names) {
                let constant = file.def_at(at).is_some_and(|def| !def.is_fn);
                let import = file.code[..at].rfind(';').is_some_and(|semi| file.code[semi + 1..at].trim_start().starts_with("use "));
                if constant || import || declared.ranges.iter().any(|&(j, from, to)| i == j && from <= at && at < to) {
                    continue;
                }
                let why = refusal(file, at);
                let state = if why.is_some() { REFUSED } else { UNDECLARED };
                return HostRow { state: state.into(), why: why.unwrap_or_default(), source: file.at(at) };
            }
        }
        HostRow { state: UNREAD.into(), ..HostRow::default() }
    }

    /// The public functions that build `tag`, directly or through a private helper of the same file, and
    /// what they build where the host has not declared it.
    fn builders(&self, tag: &NativeTag) -> (Vec<String>, Vec<String>) {
        let names = self.names(tag);
        let (mut found, mut drawn) = (BTreeSet::new(), BTreeSet::new());
        for file in &self.0 {
            let mut queue = file.mentions((0, file.end), &tag.tag, &names);
            let mut seen = BTreeSet::new();
            while let Some(at) = queue.pop() {
                let Some(def) = file.def_at(at).filter(|def| def.is_fn) else { continue };
                if !seen.insert(def.start) {
                    continue;
                }
                drawn.extend(self.fallback(file, def));
                if def.public {
                    let name = if def.owner.is_empty() { def.name.clone() } else { format!("{}::{}", def.owner, def.name) };
                    found.insert(format!("{name} {}", file.at(def.start)));
                } else {
                    queue.extend(words(&file.code[..file.end], &def.name).filter(|&call| {
                        !(def.start..def.end).contains(&call) && file.code[call + def.name.len()..].starts_with('(')
                    }));
                }
            }
        }
        (found.into_iter().collect(), drawn.into_iter().collect())
    }

    /// The public components `def` calls where `native::supports` is false: in the block after
    /// `if !native::supports(..)`, or the `else` of `if native::supports(..)`.
    fn fallback(&self, file: &File, def: &Def) -> BTreeSet<String> {
        let asked = |def: &Def| words(&file.code[def.start..def.end], "native::supports").next().map(|at| at + def.start);
        let Some(at) = asked(def) else {
            // A private helper may be what asks, as `menu` does for both menus.
            let calls = named(&file.code[def.start..def.end]);
            let helper = file.defs.iter().find(|d| d.is_fn && !d.public && calls.contains(&d.name) && asked(d).is_some());
            return helper.map(|helper| self.fallback(file, helper)).unwrap_or_default();
        };
        let mut open = file.source.find(at, def.end, b"{");
        if !file.code[..at].ends_with('!') {
            open = file.source.find(file.source.close(open, def.end), def.end, b"{");
        }
        let calls = named(&file.code[open..file.source.close(open, def.end)]);
        let component = |name: &String| self.0.iter().flat_map(|f| &f.defs).any(|d| d.is_fn && d.public && d.owner.is_empty() && d.name == *name);
        let found: BTreeSet<String> = calls.iter().filter(|name| component(name)).cloned().collect();
        if !found.is_empty() {
            return found;
        }
        // Only a helper of the same file is called, and the component is in that.
        let helpers = file.defs.iter().filter(|d| d.is_fn && calls.contains(&d.name));
        helpers.flat_map(|d| named(&file.code[d.start..d.end])).filter(component).collect()
    }
}

/// Whether the file imports `constant` from `scion_core::native`, so that it can write it bare.
fn imports(file: &File, constant: &str) -> bool {
    file.code.match_indices("scion_core::native::").any(|(at, path)| {
        let rest = &file.code[at + path.len()..];
        let rest = rest.split(';').next().unwrap_or_default();
        let start = file.code[..at].rfind(';').map_or(0, |semi| semi + 1);
        file.code[start..at].contains("use ") && (rest.starts_with('*') || words(rest, constant).next().is_some())
    })
}

/// The constants and functions `code` names: `HOST_TAGS`, `declared(`, `crate::native::declared(`; not
/// methods, nor functions of a type.
fn named(code: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let part = |c: char| c.is_alphanumeric() || c == '_';
    let mut at = 0;
    while at < code.len() {
        let rest = &code[at..];
        let word: &str = &rest[..rest.find(|c| !part(c)).unwrap_or(rest.len())];
        if word.is_empty() {
            at += rest.chars().next().map_or(1, char::len_utf8);
            continue;
        }
        let before = &code[..at];
        let owner = before.strip_suffix("::").and_then(|path| path.rsplit(|c| !part(c)).next());
        let in_type = owner.is_some_and(|name| name.starts_with(|c: char| c.is_uppercase()) && name != "Self");
        let is_const = word.len() > 1 && word.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        let is_call = rest[word.len()..].starts_with('(') && !before.ends_with('.') && !before.ends_with("fn ");
        if (is_const || is_call) && !in_type {
            found.insert(word.to_string());
        }
        at += word.len();
    }
    found
}

/// The reason, when the block that a check for a tag at `at` opens is a refusal.
fn refusal(file: &File, at: usize) -> Option<String> {
    let line = at + file.code[at..].find('\n')?;
    let open = at + file.code[at..line].rfind('{')?;
    let body = file.code[open + 1..].trim_start();
    if !body.starts_with("refuse(") && !body.starts_with("native::refuse(") {
        return None;
    }
    let end = file.source.close(open, file.end);
    let text = &file.source.uncommented[open..end];
    text.split('"').nth(1).map(str::to_string)
}

/// `RichTextInput` as `RICH_TEXT_INPUT`.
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
