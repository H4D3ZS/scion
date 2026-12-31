//! The records of a project's process: what has to be true, who works on it, what a run of a test said, and
//! what a person has signed. They are short text files in `docs/sdlc/`, in the syntax of `scion.toml`.
//!
//! Nothing here applies to a project that has no `[sdlc]` table. One that has it says how it works:
//!
//! ```toml
//! [sdlc]
//! methodology = "agile"
//! ```
//!
//! and has one file for each thing it keeps. `docs/sdlc/stories/STORY-0001.toml`:
//!
//! ```toml
//! title = "Tapping the button on Home counts"
//! state = "done"
//!
//! [[criteria]]
//! id = "C1"
//! text = "One tap adds one"
//! test = "app::the_home_counter_counts"
//! ```
//!
//! The name of the file is the id, and Git knows who wrote it and when, so neither is typed. This module reads the
//! files. `rules` says what is wrong with them, `approvals` what the signatures are worth. No file of
//! `docs/sdlc/` is compiled or packaged, so none reaches an app.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write as _;
use std::path::Path;

use crate::go::sha256_hex;
use crate::plugin::{parse_toml_scalar, parse_toml_string_array, strip_toml_comment, table_header};
use crate::receipts::{Outcome, Receipt, ReceiptStore, Standing};
use crate::scion_toml::ScionToml;

mod approvals;
mod rules;

pub use rules::{Finding, Judgement, Line, judge};

/// Where the records are, from the root of the project.
pub const SDLC_DIR: &str = "docs/sdlc";

/// The people who may approve, as an OpenSSH allowed-signers file.
pub const APPROVERS: &str = "docs/sdlc/approvers";

const HOW_TO_SIGN: &str = "write docs/sdlc/approvals/APR-0001.toml with the `sha256` of the file, and let somebody of \
    docs/sdlc/approvers sign it with `ssh-keygen -Y sign -n scion-approval -f <key> <file>`";

/// How a project works. It decides which records it cannot do without and in what order they come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Methodology {
    /// Phases in an order, each approved before the next begins.
    Waterfall,
    /// Stories with criteria, and a result for each.
    Agile,
    /// And one sprint at a time.
    Scrum,
    /// And no more at once than the limit.
    Kanban,
    /// Requirements a person approves, and free iteration below them.
    Hybrid,
    /// Kanban, and releases that say how to go back.
    Devops,
}

impl Methodology {
    /// Every one.
    pub const ALL: [Self; 6] = [Self::Waterfall, Self::Agile, Self::Scrum, Self::Kanban, Self::Hybrid, Self::Devops];

    /// The name in `scion.toml`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Waterfall => "waterfall",
            Self::Agile => "agile",
            Self::Scrum => "scrum",
            Self::Kanban => "kanban",
            Self::Hybrid => "hybrid",
            Self::Devops => "devops",
        }
    }

    /// The one called `name`.
    ///
    /// # Errors
    /// When there is none, with the names there are.
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::ALL.into_iter().find(|known| known.name() == name).ok_or_else(|| {
            format!("`{name}` is not a methodology; there are {}", Self::ALL.map(Self::name).join(", "))
        })
    }

    /// The kinds a project cannot do without when it does not say itself which.
    #[must_use]
    pub const fn requires(self) -> &'static [Kind] {
        use Kind::{Acceptance, Approval, Change, Decision, Iteration, Release, Requirement, Story};
        match self {
            Self::Waterfall => &[Requirement, Decision, Story, Iteration, Acceptance, Change, Release, Approval],
            Self::Agile | Self::Kanban => &[Story, Acceptance, Approval],
            Self::Scrum => &[Story, Iteration, Acceptance, Approval],
            Self::Hybrid => &[Requirement, Story, Acceptance, Change, Release, Approval],
            Self::Devops => &[Story, Acceptance, Change, Release, Approval],
        }
    }

    /// Whether a person signs a record of this kind before it counts. A release needs it everywhere.
    const fn approves(self, kind: Kind) -> bool {
        match kind {
            Kind::Release => true,
            Kind::Requirement => matches!(self, Self::Waterfall | Self::Hybrid),
            Kind::Change => matches!(self, Self::Waterfall | Self::Hybrid | Self::Devops),
            Kind::Decision | Kind::Iteration => matches!(self, Self::Waterfall),
            _ => false,
        }
    }
}

/// What a record is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// What must be true.
    Requirement,
    /// A decision about the architecture, and what was not chosen.
    Decision,
    /// A piece of work with its criteria.
    Story,
    /// A sprint or a phase.
    Iteration,
    /// What came out for one criterion on one commit.
    Acceptance,
    /// A change to something approved, or to a test that evidence rests on.
    Change,
    /// A commit that is to go out.
    Release,
    /// What a person decided, with the signature beside it.
    Approval,
}

/// What a file of one kind can hold.
struct Schema {
    must: &'static [&'static str],
    may: &'static [&'static str],
    /// Its `[[tables]]`: the name, the keys each must have, and those it can have.
    tables: &'static [(&'static str, &'static [&'static str], &'static [&'static str])],
    /// What `state` can be.
    states: &'static [&'static str],
}

/// Keys that a record of any kind can have.
const ANYWHERE: &[&str] = &["body", "external", "owner", "supersedes"];

/// Keys that can hold several things. Any other holds one text.
const LISTS: &[&str] = &[
    "affects", "commits", "consequences", "covered", "external", "gates", "impact", "known_limitations", "lost", "not_covered",
    "observe", "rejected", "scope", "supersedes", "tasks", "waives", "watch",
];

/// States that follow from a signature or from a result. A file that claims one claims it for itself.
const COMPUTED: &[&str] = &["accepted", "applied", "approved", "rejected", "released"];

const CRITERIA: (&str, &[&str], &[&str]) =
    ("criteria", &["id", "text"], &["control", "observe", "of", "of_from", "scope", "test", "tier"]);

impl Kind {
    /// Every kind.
    pub const ALL: [Self; 8] = [
        Self::Requirement,
        Self::Decision,
        Self::Story,
        Self::Iteration,
        Self::Acceptance,
        Self::Change,
        Self::Release,
        Self::Approval,
    ];

    /// What ids of it begin with, the directory of its files, and its name in `require`.
    const fn names(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Requirement => ("REQ", "requirements", "requirement"),
            Self::Decision => ("ADR", "decisions", "decision"),
            Self::Story => ("STORY", "stories", "story"),
            Self::Iteration => ("ITER", "iterations", "iteration"),
            Self::Acceptance => ("ACC", "acceptance", "acceptance"),
            Self::Change => ("CHG", "changes", "change"),
            Self::Release => ("REL", "releases", "release"),
            Self::Approval => ("APR", "approvals", "approval"),
        }
    }

    /// The name in `require`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        self.names().2
    }

    /// The directory of its files in [`SDLC_DIR`].
    #[must_use]
    pub const fn directory(self) -> &'static str {
        self.names().1
    }

    /// The kind that `id` is of, if it is an id: `STORY-0012`.
    #[must_use]
    pub fn of(id: &str) -> Option<Self> {
        let (prefix, number) = id.split_once('-')?;
        let is_number = number.len() >= 4 && number.bytes().all(|b| b.is_ascii_digit());
        Self::ALL.into_iter().find(|kind| is_number && kind.names().0 == prefix)
    }

    const fn schema(self) -> Schema {
        match self {
            Self::Requirement => Schema {
                must: &["title"],
                may: &["source", "state", "statement"],
                tables: &[CRITERIA],
                states: &["draft", "withdrawn"],
            },
            Self::Decision => Schema {
                must: &["title", "decision"],
                may: &["consequences", "context", "rejected", "requirement"],
                tables: &[],
                states: &[],
            },
            Self::Story => Schema {
                must: &["title", "state"],
                may: &["iteration", "rank", "reason", "requirement", "tasks", "type"],
                tables: &[CRITERIA],
                states: &["draft", "ready", "in-progress", "done", "dropped"],
            },
            Self::Iteration => Schema {
                must: &["title", "state", "order"],
                may: &["ends", "starts"],
                tables: &[("returned", &["story", "reason"], &[])],
                states: &["planned", "open", "closed"],
            },
            Self::Acceptance => Schema {
                must: &["criterion", "state", "commit", "tier"],
                may: &["command", "covered", "not_covered", "reason", "receipt", "test_sha256"],
                tables: &[("evidence", &["path", "sha256"], &["role"])],
                states: &rules::STATES,
            },
            Self::Change => Schema {
                must: &["title", "why", "affects"],
                may: &["commits", "impact", "state"],
                tables: &[("tests", &["test", "now", "lost"], &[])],
                states: &["proposed"],
            },
            Self::Release => Schema {
                must: &["version", "state"],
                may: &["candidate", "gates", "known_limitations", "rollback", "scope", "supported_until", "title", "watch"],
                tables: &[],
                states: &["draft", "candidate"],
            },
            Self::Approval => Schema {
                must: &["decision", "approver", "because"],
                may: &["expires", "waives"],
                tables: &[("subjects", &["id", "sha256"], &[])],
                states: &[],
            },
        }
    }
}

/// What `[sdlc]` says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// How the project works.
    pub methodology: Methodology,
    /// The kinds it cannot do without.
    pub require: Vec<Kind>,
    /// How many stories may be in progress at once.
    pub wip: Option<usize>,
}

impl Settings {
    /// Reads the table from the `scion.toml` of the project at `root`. `Ok(None)` when it has none.
    ///
    /// # Errors
    /// One message for each thing in it that means nothing: the reader of `scion.toml` passes over what it does
    /// not know, and a rule that is switched off by a typing error has to be said.
    pub fn read(root: &Path) -> Result<Option<Self>, Vec<String>> {
        let text = match fs::read_to_string(root.join("scion.toml")) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(vec![format!("scion.toml: {e}")]),
        };
        if !text.lines().any(|line| table_header(line) == Some("sdlc")) {
            return Ok(None);
        }
        let config = ScionToml::parse(&text);
        let mut wrong = Vec::new();
        for key in config.keys("sdlc") {
            if !["methodology", "require", "schema", "wip"].contains(&key) {
                wrong.push(format!("[sdlc] has no setting `{key}`; there are methodology, require and wip"));
            }
        }
        if config.get("sdlc.schema").is_some_and(|schema| schema != "1") {
            wrong.push("[sdlc] schema: this scion knows version 1 only; a newer one is needed".to_string());
        }
        let methodology = config.get("sdlc.methodology").ok_or_else(|| {
            format!("say how you work: `methodology = \"agile\"`, or one of {}", Methodology::ALL.map(Methodology::name).join(", "))
        });
        let methodology = methodology.and_then(|name| Methodology::parse(&name)).map_err(|e| wrong.push(format!("[sdlc] {e}"))).ok();
        let mut require = methodology.map(|chosen| chosen.requires().to_vec()).unwrap_or_default();
        if config.keys("sdlc").any(|key| key == "require") {
            let named = config.list("sdlc.require");
            require = named.iter().filter_map(|name| Kind::ALL.into_iter().find(|kind| kind.name() == name)).collect();
            if require.is_empty() || require.len() != named.len() {
                let known = Kind::ALL.map(Kind::name).join("\", \"");
                wrong.push(format!("[sdlc] require is a list of some of [\"{known}\"]"));
            }
        }
        let wip = config.keys("sdlc").any(|key| key == "wip").then(|| config.get("sdlc.wip").and_then(|wip| wip.parse().ok()));
        if wip == Some(None) {
            wrong.push("[sdlc] wip is the number of stories that may be in progress at once: `wip = 3`".to_string());
        }
        match methodology {
            Some(methodology) if wrong.is_empty() => Ok(Some(Self { methodology, require, wip: wip.flatten() })),
            _ => Err(wrong),
        }
    }

    fn requires(&self, kind: Kind) -> bool {
        self.require.contains(&kind)
    }
}

/// The value of a key.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Value {
    Text(String),
    List(Vec<String>),
}

/// The keys of a file or of one of its `[[tables]]`.
type Keys = BTreeMap<String, Value>;

/// One file.
#[derive(Clone, Debug)]
struct Record {
    /// `STORY-0001`.
    id: String,
    kind: Kind,
    /// Its path from the root of the project.
    file: String,
    /// Of its bytes. This is what a signature is about.
    sha256: String,
    keys: Keys,
    tables: Vec<(String, Keys)>,
}

fn text<'a>(keys: &'a Keys, key: &str) -> Option<&'a str> {
    match keys.get(key)? {
        Value::Text(text) => Some(text.as_str()).filter(|text| !text.trim().is_empty()),
        Value::List(_) => None,
    }
}

/// What is at `key`: the entries of a list, or the one text.
fn list<'a>(keys: &'a Keys, key: &str) -> Vec<&'a str> {
    match keys.get(key) {
        Some(Value::List(list)) => list.iter().map(String::as_str).collect(),
        Some(Value::Text(text)) => vec![text],
        None => Vec::new(),
    }
}

impl Record {
    fn text(&self, key: &str) -> Option<&str> {
        text(&self.keys, key)
    }

    fn list(&self, key: &str) -> Vec<&str> {
        list(&self.keys, key)
    }

    fn state(&self) -> &str {
        self.text("state").unwrap_or_default()
    }

    fn tables<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Keys> {
        self.tables.iter().filter(move |(table, _)| table == name).map(|(_, keys)| keys)
    }

    /// What it is not allowed to say, whatever else there is.
    fn misuses(&self) -> Vec<String> {
        let schema = self.kind.schema();
        let mut wrong = Vec::new();
        let mut hold = |place: &str, keys: &Keys, must: &[&str], may: &[&[&str]]| {
            // An empty list is an answer: nothing is no longer tested.
            for key in must.iter().filter(|key| text(keys, key).is_none() && !matches!(keys.get(**key), Some(Value::List(_)))) {
                wrong.push(format!("{place}needs `{key} = ...`"));
            }
            for key in keys.keys().filter(|key| !must.contains(&key.as_str()) && !may.iter().any(|may| may.contains(&key.as_str()))) {
                let known: Vec<&str> = must.iter().chain(may.iter().copied().flatten()).copied().collect();
                wrong.push(format!("{place}has no key `{key}`; there are {}", known.join(", ")));
            }
            // Read as if it were not there, either would switch off the rule it is for.
            for (key, value) in keys {
                match value {
                    Value::List(_) if !LISTS.contains(&key.as_str()) => wrong.push(format!("{place}`{key}` is one text and not a list")),
                    Value::Text(text) if text.trim().is_empty() && !must.contains(&key.as_str()) => {
                        wrong.push(format!("{place}`{key}` is empty: fill it in, or take the line out"));
                    }
                    _ => {}
                }
            }
        };
        hold("", &self.keys, schema.must, &[schema.may, ANYWHERE]);
        for (name, keys) in &self.tables {
            if let Some((_, must, may)) = schema.tables.iter().find(|(known, ..)| known == name) {
                hold(&format!("[[{name}]] "), keys, must, &[may]);
            }
        }
        let unknown = self.tables.iter().filter(|(name, _)| !schema.tables.iter().any(|(known, ..)| known == name));
        wrong.extend(unknown.map(|(name, _)| format!("a {} has no [[{name}]]", self.kind.name())));
        if let Some(state) = self.text("state").filter(|state| !schema.states.contains(state)) {
            wrong.push(match state {
                "released" => "`released` is not written: a result says it, with the SHA-256 of the package".to_string(),
                computed if COMPUTED.contains(&computed) => format!("`{computed}` is not written, it is signed: {HOW_TO_SIGN}"),
                _ if schema.states.is_empty() => format!("a {} has no state", self.kind.name()),
                _ => format!("`{state}` is not a state of a {}; there are {}", self.kind.name(), schema.states.join(", ")),
            });
        }
        let mut seen = BTreeSet::new();
        for id in self.tables("criteria").filter_map(|keys| text(keys, "id")) {
            let is_id = id.strip_prefix('C').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
            if !is_id || !seen.insert(id) {
                wrong.push(format!("criterion `{id}`: ids are C1, C2 and so on, and each is there once"));
            }
        }
        wrong
    }
}

/// Reads the syntax of `scion.toml`, and refuses every line it does not understand: a record that is half read
/// would be half checked. `Err` names the line.
fn parse(source: &str) -> Result<(Keys, Vec<(String, Keys)>), String> {
    let (mut keys, mut tables) = (Keys::new(), Vec::<(String, Keys)>::new());
    let mut lines = source.lines().enumerate();
    while let Some((at, line)) = lines.next() {
        let wrong = |why: &str| format!("line {}: {why}", at + 1);
        let bare = strip_toml_comment(line).trim();
        if bare.is_empty() {
            continue;
        }
        if let Some(header) = table_header(line) {
            let name = header.strip_prefix('[').and_then(|name| name.strip_suffix(']'));
            let name = name.ok_or_else(|| wrong(&format!("write [[{header}]], with two brackets: there can be several")))?;
            tables.push((name.trim().to_string(), Keys::new()));
            continue;
        }
        let (key, value) = bare.split_once('=').ok_or_else(|| wrong("neither `key = value` nor [[table]]"))?;
        let (key, mut raw) = (key.trim().to_string(), value.trim().to_string());
        if key.is_empty() || !key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') {
            return Err(wrong(&format!("`{key}` is not a key")));
        }
        let value = if let Some(first) = line.split_once("\"\"\"").map(|(_, first)| first).filter(|_| raw.starts_with("\"\"\"")) {
            let mut text = first.trim_start().to_string();
            while !text.contains("\"\"\"") {
                let (_, next) = lines.next().ok_or_else(|| wrong("the text never ends: close it with \"\"\""))?;
                text.push('\n');
                text.push_str(next);
            }
            let (text, rest) = text.split_once("\"\"\"").unwrap_or((&text, ""));
            if !strip_toml_comment(rest).trim().is_empty() {
                return Err(wrong("there is something after the text"));
            }
            Value::Text(text.trim().to_string())
        } else if raw.starts_with('[') {
            while !raw.ends_with(']') {
                let (_, next) = lines.next().ok_or_else(|| wrong("the list never ends: close it with ]"))?;
                raw.push(' ');
                raw.push_str(strip_toml_comment(next).trim());
            }
            Value::List(parse_toml_string_array(&raw).map_err(|e| wrong(&e))?)
        } else {
            let is_one = !raw.starts_with('"') || ends_where_it_closes(&raw);
            let scalar = parse_toml_scalar(&raw).ok().filter(|_| is_one && !raw.is_empty());
            Value::Text(scalar.ok_or_else(|| wrong(&format!("`{key}` needs a value like \"text\", 3 or [\"a\", \"b\"]")))?)
        };
        let into = tables.last_mut().map_or(&mut keys, |(_, keys)| keys);
        if into.insert(key.clone(), value).is_some() {
            return Err(wrong(&format!("`{key}` is there twice")));
        }
    }
    Ok((keys, tables))
}

/// Whether the quote that ends `raw` is the one that closes the quote it starts with.
fn ends_where_it_closes(raw: &str) -> bool {
    let mut escaped = false;
    for (at, c) in raw.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => return at + 1 == raw.len(),
            _ => {}
        }
    }
    false
}

/// Every record of a project.
#[derive(Debug, Default)]
struct Records {
    all: Vec<Record>,
    /// File and what is wrong with it, for those that could not be read as a record.
    broken: Vec<(String, String)>,
}

impl Records {
    /// Reads `docs/sdlc/` below `root`.
    fn read(root: &Path) -> Self {
        let mut records = Self::default();
        let mut pending = vec![root.join(SDLC_DIR)];
        while let Some(dir) = pending.pop() {
            let entries = match fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => {
                    records.broken.push((below(root, &dir), e.to_string()));
                    continue;
                }
            };
            for path in entries.flatten().map(|entry| entry.path()) {
                let file = below(root, &path);
                if path.is_dir() {
                    // Reports and pictures, which can be anything.
                    if file != format!("{SDLC_DIR}/evidence") {
                        pending.push(path);
                    }
                } else if path.extension().is_some_and(|x| x == "toml" || x == "json") {
                    match read_record(&path, &file) {
                        Ok(record) => records.all.push(record),
                        Err(why) => records.broken.push((file, why)),
                    }
                }
            }
        }
        // By kind, and the number as a number: STORY-10000 comes after STORY-9999.
        records.all.sort_by_key(|record| (record.kind, number(&record.id)));
        records.broken.sort();
        records
    }

    fn is_empty(&self) -> bool {
        self.all.is_empty() && self.broken.is_empty()
    }

    fn find(&self, id: &str) -> Option<&Record> {
        self.all.iter().find(|record| record.id == id)
    }

    fn of(&self, kind: Kind) -> impl DoubleEndedIterator<Item = &Record> {
        self.all.iter().filter(move |record| record.kind == kind)
    }

    /// The criterion `STORY-0001/C1`.
    fn criterion(&self, id: &str) -> Option<&Keys> {
        let (record, criterion) = id.split_once('/')?;
        self.find(record)?.tables("criteria").find(|keys| text(keys, "id") == Some(criterion))
    }
}

fn number(id: &str) -> u64 {
    id.split_once('-').and_then(|(_, number)| number.parse().ok()).unwrap_or(0)
}

fn below(root: &Path, path: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/")
}

fn read_record(path: &Path, file: &str) -> Result<Record, String> {
    let name = file.rsplit('/').next().unwrap_or(file);
    let id = name.strip_suffix(".toml").ok_or("records are .toml files, so this one is not read")?;
    let kind = Kind::of(id).ok_or("the name of a record is its id and four digits or more: STORY-0001.toml")?;
    if file != format!("{SDLC_DIR}/{}/{name}", kind.directory()) {
        return Err(format!("this belongs in {SDLC_DIR}/{}/", kind.directory()));
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let source = std::str::from_utf8(&bytes).map_err(|_| "this is not UTF-8 text".to_string())?;
    let (keys, tables) = parse(source)?;
    Ok(Record { id: id.to_string(), kind, file: file.to_string(), sha256: sha256_hex(&bytes), keys, tables })
}

/// The tests to run for `named`, a criterion or a record with criteria: which criterion, and its test.
///
/// # Errors
/// When there is no such record, or nothing in it names a test.
pub(crate) fn tests_of(root: &Path, named: &str) -> Result<Vec<(String, String)>, String> {
    let records = Records::read(root);
    let id = named.split('/').next().unwrap_or(named);
    let record = records.find(id).ok_or_else(|| {
        let why = records.broken.iter().find(|(file, _)| file.contains(id));
        why.map_or_else(|| format!("there is no {id} in {SDLC_DIR}"), |(file, why)| format!("{file}: {why}"))
    })?;
    let criteria = record.tables("criteria").filter_map(|keys| Some((format!("{id}/{}", text(keys, "id")?), text(keys, "test")?.to_string())));
    let found: Vec<(String, String)> = criteria.filter(|(criterion, _)| named == id || criterion == named).collect();
    if found.is_empty() {
        return Err(format!("{named} names no test: add `test = \"module::test_name\"` to its criterion in {}", record.file));
    }
    Ok(found)
}

/// Whether `named` is a criterion or a record that can have some.
pub(crate) fn has_criteria(named: &str) -> bool {
    let id = named.split('/').next().unwrap_or(named);
    matches!(Kind::of(id), Some(Kind::Requirement | Kind::Story))
}

/// Writes what `receipt` says of `criterion` as a new record, and gives its path. What the machine saw is written
/// by the machine: nobody has to copy a commit or a seal.
///
/// # Errors
/// When the receipt is of a tree with uncommitted changes, the test was not built, or the file cannot be written.
pub(crate) fn write_result(root: &Path, store: &ReceiptStore, criterion: &str, receipt: &Receipt) -> Result<String, String> {
    if receipt.dirty {
        return Err(format!("nothing is recorded for {criterion}: commit first, so that the result has a source to belong to"));
    }
    if let Some(why) = store.why_not_built(receipt) {
        return Err(format!("nothing is recorded for {criterion}: `{}` was not built\n{why}", receipt.test));
    }
    let both = matches!(store.standing(&receipt.test, &receipt.commit), Standing::Inconclusive { .. });
    let (state, reason) = match receipt.outcome {
        Outcome::Passed | Outcome::Failed if both => ("inconclusive", "the test passed and failed on this commit"),
        Outcome::Passed => ("passed", ""),
        Outcome::Failed => ("failed", "the test failed"),
        Outcome::NotRun => ("not-executed", "the test did not run: it is ignored, or was left out of this build"),
    };
    let quoted = |value: &str| format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""));
    let mut lines = vec![("criterion", quoted(criterion)), ("state", quoted(state))];
    if !reason.is_empty() {
        lines.push(("reason", quoted(reason)));
    }
    let source = fs::read_to_string(root.join(&receipt.file)).unwrap_or_default();
    let test = rules::test_sha256(&source, &receipt.test).ok_or_else(|| format!("{} no longer has {}", receipt.file, receipt.test))?;
    lines.extend([
        ("commit", quoted(&receipt.commit)),
        ("tier", quoted("headless")),
        ("command", quoted(&receipt.command.join(" "))),
        ("receipt", quoted(&receipt.seal)),
        ("test_sha256", quoted(&test)),
    ]);
    let contents: String = lines.into_iter().map(|(key, value)| format!("{key} = {value}\n")).collect();
    let dir = root.join(SDLC_DIR).join(Kind::Acceptance.directory());
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let taken = fs::read_dir(&dir).into_iter().flatten().flatten().map(|entry| number(entry.file_name().to_string_lossy().trim_end_matches(".toml")));
    let mut next = taken.max().unwrap_or(0) + 1;
    loop {
        let path = dir.join(format!("ACC-{next:04}.toml"));
        match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                file.write_all(contents.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
                return Ok(below(root, &path));
            }
            // Somebody else was faster.
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => next += 1,
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_that_is_not_understood_is_refused_and_named() {
        for (source, why) in [
            ("title: x", "line 1: neither"),
            ("\ntitle = x", "line 2: `title` needs a value"),
            ("title = \"a\" \"b\"", "line 1: `title` needs a value"),
            ("title = ", "line 1: `title` needs a value"),
            ("title = \"a\"\ntitle = \"b\"", "line 2: `title` is there twice"),
            ("[criteria]", "line 1: write [[criteria]]"),
            ("affects = [\"a\"", "line 1: the list never ends"),
            ("why = \"\"\"a\nb", "line 1: the text never ends"),
            ("Title = \"a\"", "line 1: `Title` is not a key"),
        ] {
            assert!(parse(source).unwrap_err().starts_with(why), "{source}: {:?}", parse(source));
        }
    }

    #[test]
    fn a_record_reads_as_it_was_written() {
        let source = "# why\ntitle = \"A \\\"b\\\" # c\" # d\nwhy = \"\"\"\nOne # two\nthree\"\"\"\norder = 3\naffects = [\n  \"a\", # x\n  \"b\",\n]\n\n\
                      [[criteria]]\nid = \"C1\"\n[[criteria]]\nid = 'C2'\n";
        let (keys, tables) = parse(source).unwrap();
        assert_eq!(text(&keys, "title"), Some("A \"b\" # c"));
        assert_eq!(text(&keys, "why"), Some("One # two\nthree"));
        assert_eq!((text(&keys, "order"), list(&keys, "affects")), (Some("3"), vec!["a", "b"]));
        assert_eq!(tables.iter().map(|(_, keys)| text(keys, "id").unwrap()).collect::<Vec<_>>(), ["C1", "C2"]);
    }

    #[test]
    fn an_id_is_a_kind_and_four_digits() {
        assert_eq!(Kind::of("STORY-0001"), Some(Kind::Story));
        assert_eq!(Kind::of("ADR-12345"), Some(Kind::Decision));
        for wrong in ["STORY-1", "story-0001", "STORY-00a1", "STORY", "BUG-0001", "STORY-0001-x", ""] {
            assert_eq!(Kind::of(wrong), None, "{wrong}");
        }
    }
}
