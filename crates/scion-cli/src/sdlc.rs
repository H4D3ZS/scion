//! The records of a project's process: what has to be true, who works on it, and what a person has signed. They are short text
//! files in `docs/sdlc/`, in the syntax of `scion.toml`.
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
//! The name of the file is the id, and Git knows who wrote it and when. Two things are never written down by a person, because
//! whoever writes them could make them up: that a test passed is a sealed receipt of the computer that ran it ([`rules`]), and that
//! something is approved is a signature ([`chain`]). Scion packages no file of `docs/sdlc/`. A program can include one all the same, and
//! then it is not seen as a part of the source: see the note at the top of `docs/PROCESS.md`.

use std::fs;
use std::path::Path;

use crate::go::sha256_hex;
use crate::plugin::table_header;
use crate::scion_toml::ScionToml;

mod chain;
mod command;
mod rules;
mod source;
mod start;
mod status;
mod text;

pub use command::approval;
pub(crate) use command::{is_record, tests_of};
pub use rules::{Finding, Judgement, Line, Release, judge};
pub(crate) use source::source;
pub use start::begin;
pub(crate) use status::page;
pub use status::{STATUS_FILE, brief};
use text::{Keys, list, misuses, parse, text};

/// Where the records are, from the root of the project.
pub const SDLC_DIR: &str = "docs/sdlc";

/// How a project works.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Methodology {
    /// Phases in an order, each closed and approved before the next begins.
    Waterfall,
    /// Stories with criteria.
    Agile,
    /// And one sprint at a time.
    Scrum,
    /// And no more at once than the limit.
    Kanban,
    /// Requirements a person approves, and free iteration below them.
    Hybrid,
    /// Kanban, and releases that say how to go back and what to watch.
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
        let found = Self::ALL.into_iter().find(|known| known.name() == name);
        found.ok_or_else(|| format!("`{name}` is not a methodology; there are {}", Self::ALL.map(Self::name).join(", ")))
    }

    /// Whether a story names what it is for before work on it begins.
    const fn needs(self, kind: Kind) -> bool {
        match kind {
            Kind::Requirement => matches!(self, Self::Waterfall | Self::Hybrid),
            Kind::Iteration => matches!(self, Self::Waterfall | Self::Scrum),
            _ => false,
        }
    }

    /// The kinds that a person signs, when the project does not say itself which.
    const fn signs(self) -> &'static [Kind] {
        match self {
            Self::Waterfall => &[Kind::Requirement, Kind::Iteration, Kind::Release],
            Self::Hybrid => &[Kind::Requirement, Kind::Release],
            Self::Devops => &[Kind::Release],
            Self::Agile | Self::Scrum | Self::Kanban => &[],
        }
    }
}

/// What a record is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// What must be true.
    Requirement,
    /// A sprint or a phase.
    Iteration,
    /// A piece of work, and how somebody will see that it is done.
    Story,
    /// What goes out, and how to go back.
    Release,
}

/// Keys that hold several things. Any other holds one text.
const LISTS: &[&str] = &["scope", "watch"];

impl Kind {
    /// Every kind.
    pub const ALL: [Self; 4] = [Self::Requirement, Self::Iteration, Self::Story, Self::Release];

    /// What ids of it begin with, the directory of its files, and its name.
    const fn names(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Requirement => ("REQ", "requirements", "requirement"),
            Self::Iteration => ("ITER", "iterations", "iteration"),
            Self::Story => ("STORY", "stories", "story"),
            Self::Release => ("REL", "releases", "release"),
        }
    }

    /// The kind that `id` is of, if it is an id: `STORY-0012`.
    #[must_use]
    pub fn of(id: &str) -> Option<Self> {
        let (prefix, number) = id.split_once('-')?;
        let is_number = number.len() >= 4 && number.bytes().all(|b| b.is_ascii_digit());
        Self::ALL.into_iter().find(|kind| is_number && kind.names().0 == prefix)
    }

    /// The keys a file must have and can have, and what `state` can be.
    const fn keys(self) -> (&'static [&'static str], &'static [&'static str], &'static [&'static str]) {
        match self {
            Self::Requirement => (&["title"], &["text", "owner", "state"], &["withdrawn"]),
            Self::Iteration => (&["title", "state", "order"], &["text", "owner"], &["planned", "open", "closed"]),
            Self::Story => (
                &["title", "state"],
                &["text", "owner", "requirement", "iteration", "rank", "reason"],
                &["draft", "ready", "in-progress", "done", "dropped"],
            ),
            Self::Release => (&["version", "scope"], &["text", "owner", "rollback", "watch"], &[]),
        }
    }
}

/// What `[sdlc]` says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// How the project works.
    pub methodology: Methodology,
    /// The kinds that count once a person has signed them.
    pub signed: Vec<Kind>,
    /// How many stories may be in progress at once.
    pub wip: Option<usize>,
}

impl Settings {
    /// Whether the project has the table. None when its settings cannot be read.
    fn is_set(root: &Path) -> Option<bool> {
        let text = fs::read_to_string(root.join("scion.toml")).ok()?;
        Some(text.lines().any(|line| table_header(line) == Some("sdlc")))
    }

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
        if Self::is_set(root) != Some(true) {
            return Ok(None);
        }
        let config = ScionToml::parse(&text);
        let has = |name: &str| config.keys("sdlc").any(|key| key == name);
        let unknown = config.keys("sdlc").filter(|key| !["methodology", "signed", "wip"].contains(key));
        let mut wrong: Vec<String> =
            unknown.map(|key| format!("[sdlc] has no setting `{key}`; there are methodology, signed and wip")).collect();
        let methodology = config.get("sdlc.methodology").ok_or_else(|| {
            format!("say how you work: `methodology = \"agile\"`, or one of {}", Methodology::ALL.map(Methodology::name).join(", "))
        });
        let methodology = methodology.and_then(|name| Methodology::parse(&name)).map_err(|e| wrong.push(format!("[sdlc] {e}"))).ok();
        let named = config.list("sdlc.signed");
        let can_sign = [Kind::Requirement, Kind::Iteration, Kind::Release];
        let signed: Vec<Kind> = named.iter().filter_map(|name| can_sign.into_iter().find(|kind| kind.names().2 == name)).collect();
        if signed.len() != named.len() || (has("signed") && named.is_empty() && !config.settings().any(|line| line == "sdlc.signed = []")) {
            wrong.push("[sdlc] signed is a list of some of [\"requirement\", \"iteration\", \"release\"]".to_string());
        }
        let wip = config.get("sdlc.wip").and_then(|wip| wip.parse().ok());
        if has("wip") && wip.is_none() {
            wrong.push("[sdlc] wip is the number of stories that may be in progress at once: `wip = 3`".to_string());
        }
        match methodology {
            Some(methodology) if wrong.is_empty() => {
                let signed = if has("signed") { signed } else { methodology.signs().to_vec() };
                Ok(Some(Self { methodology, signed, wip }))
            }
            _ => Err(wrong),
        }
    }
}

/// One file. It is complete in itself: what it refers to is another record, and never a text beside it.
#[derive(Clone, Debug)]
struct Record {
    /// `STORY-0001`.
    id: String,
    kind: Kind,
    /// Its path from the root of the project.
    file: String,
    /// What it says, with the line ends of Git on every computer.
    source: String,
    keys: Keys,
    criteria: Vec<Keys>,
}

impl Record {
    fn read(path: &Path, file: &str) -> Result<Self, String> {
        let name = file.rsplit('/').next().unwrap_or(file);
        let id = name.strip_suffix(".toml").unwrap_or(name);
        let known = "requirements/REQ-0001.toml, iterations/ITER-0001.toml, stories/STORY-0001.toml and releases/REL-0001.toml";
        let kind = Kind::of(id).ok_or_else(|| format!("this is no record: there are {known}, with four digits or more"))?;
        if file != format!("{SDLC_DIR}/{}/{name}", kind.names().1) {
            return Err(format!("this belongs in {SDLC_DIR}/{}/", kind.names().1));
        }
        let source = read_text(path)?;
        let (keys, tables) = parse(&source)?;
        if let Some((name, _)) = tables.iter().find(|(name, _)| kind != Kind::Story || name != "criteria") {
            return Err(format!("a {} has no [[{name}]]", kind.names().2));
        }
        let criteria = tables.into_iter().map(|(_, keys)| keys).collect();
        Ok(Self { id: id.to_string(), kind, file: file.to_string(), source, keys, criteria })
    }

    fn text(&self, key: &str) -> Option<&str> {
        text(&self.keys, key)
    }

    fn state(&self) -> &str {
        self.text("state").unwrap_or_default()
    }

    /// Whether work on this story has begun.
    fn is_begun(&self) -> bool {
        ["in-progress", "done"].contains(&self.state())
    }

    /// What it is not allowed to say, whatever else there is.
    fn wrong(&self) -> Vec<String> {
        let (must, may, states) = self.kind.keys();
        let mut wrong = misuses("", &self.keys, must, may, LISTS);
        if let Some(state) = self.text("state").filter(|state| !states.contains(state) && !states.is_empty()) {
            wrong.push(match state {
                "accepted" | "approved" | "rejected" => format!("`{state}` is not written, it is signed: `scion knowledge approval {}`", self.id),
                _ => format!("`{state}` is not a state of a {}; there are {}", self.kind.names().2, states.join(", ")),
            });
        }
        for (at, criterion) in self.criteria.iter().enumerate() {
            let id = text(criterion, "id").unwrap_or_default();
            wrong.extend(misuses(&format!("criterion {id}: "), criterion, &["id", "text"], &["test", "seen", "blocked", "unsupported"], &[]));
            let is_id = id.strip_prefix('C').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
            if !is_id || self.criteria[..at].iter().any(|other| text(other, "id") == Some(id)) {
                wrong.push(format!("criterion `{id}`: ids are C1, C2 and so on, and each is there once"));
            }
            if criterion.contains_key("seen") && criterion.contains_key("test") {
                wrong.push(format!("criterion {id}: a test shows it or somebody has seen it: make two criteria of it, or the word would hide what the test did"));
            }
            if ["seen", "blocked", "unsupported"].iter().filter(|key| criterion.contains_key(**key)).count() > 1 {
                wrong.push(format!("criterion {id}: it was `seen`, or it is `blocked`, or it is `unsupported`"));
            }
        }
        wrong
    }
}

/// The text of a file, with the line ends that Git has.
fn read_text(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let text = String::from_utf8(bytes).map_err(|_| "this is not UTF-8 text".to_string())?;
    Ok(text.replace("\r\n", "\n"))
}

/// Every record of a project.
#[derive(Debug, Default)]
struct Records {
    /// By kind and number.
    all: Vec<Record>,
    /// File and what is wrong with it, for those that could not be read as a record.
    broken: Vec<(String, String)>,
}

impl Records {
    /// Reads `docs/sdlc/` below `root`, without the chain of approvals.
    fn read(root: &Path) -> Self {
        let mut records = Self::default();
        let mut pending = vec![root.join(SDLC_DIR)];
        while let Some(dir) = pending.pop() {
            for path in fs::read_dir(&dir).into_iter().flatten().flatten().map(|entry| entry.path()) {
                let file = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                if path.is_dir() {
                    if file != chain::DIR {
                        pending.push(path);
                    }
                } else if path.extension().is_some_and(|x| x == "toml") {
                    match Record::read(&path, &file) {
                        Ok(record) => records.all.push(record),
                        Err(why) => records.broken.push((file, why)),
                    }
                }
            }
        }
        // The number as a number: STORY-10000 comes after STORY-9999.
        records.all.sort_by_key(|record| (record.kind, number(&record.id)));
        records.broken.sort();
        records
    }

    fn find(&self, id: &str) -> Option<&Record> {
        self.all.iter().find(|record| record.id == id)
    }

    fn of(&self, kind: Kind) -> impl DoubleEndedIterator<Item = &Record> {
        self.all.iter().filter(move |record| record.kind == kind)
    }

    /// The hash of `record` and of every record it refers to. This is what somebody approves: a release with the text of
    /// each story in it, and a phase too, and a story with the requirement it is for.
    fn digest(&self, record: &Record) -> String {
        // A release and a phase have stories in them, and a story is for a requirement, so this ends.
        let refers: Vec<&Record> = match record.kind {
            Kind::Release => list(&record.keys, "scope").into_iter().filter_map(|id| self.find(id)).filter(|other| other.kind == Kind::Story).collect(),
            Kind::Iteration => self.of(Kind::Story).filter(|story| story.text("iteration") == Some(&record.id)).collect(),
            Kind::Story => record.text("requirement").and_then(|id| self.find(id)).filter(|other| other.kind == Kind::Requirement).into_iter().collect(),
            Kind::Requirement => Vec::new(),
        };
        let below: String = refers.into_iter().map(|other| self.digest(other)).collect();
        sha256_hex(format!("{}\n{below}\n{}", record.id, record.source).as_bytes())
    }
}

fn number(id: &str) -> u64 {
    id.split_once('-').and_then(|(_, number)| number.parse().ok()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_a_kind_and_four_digits() {
        assert_eq!(Kind::of("STORY-0001"), Some(Kind::Story));
        assert_eq!(Kind::of("REL-12345"), Some(Kind::Release));
        for wrong in ["STORY-1", "story-0001", "STORY-00a1", "STORY", "ACC-0001", "STORY-0001-x", ""] {
            assert_eq!(Kind::of(wrong), None, "{wrong}");
        }
    }
}
