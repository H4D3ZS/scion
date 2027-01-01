//! What is wrong with the records of a project. The rule behind all of these: a record that claims more than there is behind it is
//! an error, and work that is not finished is not.
//!
//! No record says that a test passed. That is a receipt, sealed on the computer that ran it, and it is of one criterion as it
//! is worded, one test and one source. On another computer the criterion is *not executed* until somebody runs it there.

use std::collections::BTreeSet;
use std::path::Path;

use super::chain::{self, Chain, Word};
use super::text::{Keys, list, text};
use super::{Kind, Methodology, Record, Records, SDLC_DIR, Settings, number, source};
use crate::go::sha256_hex;
use crate::knowledge::TestIndex;
use crate::receipts::{Outcome, Receipt, ReceiptStore, git, named_test};

/// What can come out for a criterion. There is no seventh, and only the first is a pass.
const STATES: [&str; 6] = ["passed", "failed", "unsupported", "not executed", "blocked", "inconclusive"];
const PASSED: usize = 0;
const NOT_EXECUTED: usize = 3;

/// Something wrong with a record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// Whether it is about who approved what, and not about the records themselves.
    pub is_approval: bool,
    /// The file, from the root of the project.
    pub file: String,
    /// What is wrong, and how to put it right.
    pub message: String,
}

/// What one of the two lines of the receipt says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// All of it was looked at.
    Ran(String),
    /// Something it needs is not on this computer.
    NotRun(String),
    /// There is nothing of the kind yet.
    Nothing(String),
    /// It waits for a person.
    Open(String),
}

/// The records of a project, judged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Judgement {
    /// Every claim that does not hold.
    pub findings: Vec<Finding>,
    /// What the records say altogether.
    pub records: Line,
    /// Who has approved, and what is open.
    pub approvals: Line,
    /// The one thing to do now, as a sentence. None while something is wrong: that comes first.
    pub next: Option<String>,
    /// The stories that are in progress, each with what it still lacks.
    pub working: Vec<String>,
    /// What a build for a store waits for. None in a project where nobody signs a release.
    pub release: Option<Release>,
}

/// The release that the source as it is now belongs to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Release {
    /// Its version, if there is one.
    pub version: Option<String>,
    /// What it lacks, each with how to put it right.
    pub missing: Vec<String>,
}

/// Judges the records of the project at `root`, with the receipts in `store`. `None` for a project that has
/// neither the setting nor a record: nothing of this applies to it.
#[must_use]
pub fn judge(root: &Path, store: &ReceiptStore) -> Option<Judgement> {
    let records = Records::read(root);
    let settings = match Settings::read(root) {
        Ok(Some(settings)) => settings,
        // Without a record there is no sign that this project keeps any, and others say that its settings cannot be read.
        Ok(None) | Err(_) if records.all.is_empty() && Settings::is_set(root) != Some(true) && !root.join(chain::DIR).is_dir() => return None,
        Ok(None) => {
            let message = format!("{SDLC_DIR} has records, and scion.toml does not say how the project works: add `[sdlc]` and `methodology = \"agile\"`");
            return Some(unjudged(vec![message]));
        }
        Err(wrong) => return Some(unjudged(wrong)),
    };
    let receipts = store.of_criteria();
    let mut judge = Judge {
        root,
        records: &records,
        settings: &settings,
        chain: Chain::read(root),
        // Reading every file for nothing would be slow.
        source: if receipts.is_empty() { Err("nothing was run on this computer".to_string()) } else { source(root) },
        receipts,
        tests: None,
        findings: Vec::new(),
    };
    for (file, why) in &records.broken {
        judge.findings.push(Finding { is_approval: false, file: file.clone(), message: why.clone() });
    }
    judge.records();
    let stands = judge.criteria();
    judge.stories();
    judge.iterations();
    let open = judge.open();
    let mut findings = std::mem::take(&mut judge.findings);
    findings.extend(std::mem::take(&mut judge.chain.findings));
    findings.sort_by(|a, b| (a.is_approval, &a.file, &a.message).cmp(&(b.is_approval, &b.file, &b.message)));
    let next = if findings.is_empty() { judge.next(&stands) } else { None };
    let mut release = judge.release(&stands);
    if let (Some(release), false) = (&mut release, findings.is_empty()) {
        release.missing.push(format!("the records do not hold, {} thing(s) are wrong: `scion check` names them", findings.len()));
    }
    Some(Judgement {
        records: judge.records_line(&stands, next.as_deref()),
        approvals: judge.approvals_line(&open),
        working: judge.working(&stands),
        release,
        next,
        findings,
    })
}

/// The settings say nothing, so neither can this.
fn unjudged(wrong: Vec<String>) -> Judgement {
    let why = "[sdlc] in scion.toml does not say how this project works".to_string();
    Judgement {
        findings: wrong.into_iter().map(|message| Finding { is_approval: false, file: "scion.toml".to_string(), message }).collect(),
        records: Line::NotRun(why.clone()),
        approvals: Line::NotRun(why.clone()),
        next: None,
        working: Vec::new(),
        release: Some(Release { version: None, missing: vec![why] }),
    }
}

/// What a receipt of `criterion` of the story `id` is bound to: its words and its test.
pub(super) fn criterion_hash(id: &str, criterion: &Keys) -> String {
    let part = |key: &str| text(criterion, key).unwrap_or_default();
    sha256_hex(format!("{id}/{}\n{}\n{}", part("id"), part("text"), part("test")).as_bytes())
}

/// Where one criterion stands.
struct Stand {
    story: String,
    /// `C1`.
    id: String,
    /// Its place in [`STATES`].
    state: usize,
    /// Somebody says to have seen it, and where that is asked for has signed it. It is counted apart from what a test showed.
    is_seen: bool,
}

impl Stand {
    fn holds(&self) -> bool {
        self.state == PASSED || self.is_seen
    }

    fn said(&self) -> &'static str {
        if self.is_seen { "seen" } else { STATES[self.state] }
    }
}

struct Judge<'a> {
    root: &'a Path,
    records: &'a Records,
    settings: &'a Settings,
    chain: Chain,
    source: Result<Vec<String>, String>,
    receipts: Vec<Receipt>,
    tests: Option<TestIndex>,
    findings: Vec<Finding>,
}

impl<'a> Judge<'a> {
    fn add(&mut self, record: &Record, message: impl Into<String>) {
        self.findings.push(Finding { is_approval: false, file: record.file.clone(), message: message.into() });
    }

    fn of(&self, kind: Kind) -> Vec<&'a Record> {
        let records: &'a Records = self.records;
        records.of(kind).collect()
    }

    fn word(&self, record: &Record) -> Word {
        let word = self.chain.word(&record.id, &self.records.digest(record), record.text("owner"));
        match self.chain.unnamed(&record.id).first() {
            Some(said) if word == Word::Approved => Word::Open(format!("{} (approved without a word about this: {said})", record.id)),
            _ => word,
        }
    }

    /// Whether work has to wait for the signature on `record`. While nobody may approve, and where nothing could be verified,
    /// that is said and holds nothing up.
    fn is_held_up(&self, record: &Record) -> bool {
        self.settings.signed.contains(&record.kind)
            && !self.chain.people.is_empty()
            && self.chain.trouble.is_none()
            && self.word(record) != Word::Approved
    }

    /// What to do for a signature on `record`: write the entry, or sign the one that is there.
    fn how_to_sign(&self, record: &Record) -> String {
        // An entry for another source than this one is somebody else's.
        let source = if record.kind == Kind::Release { source(self.root).unwrap_or_default() } else { Vec::new() };
        match self.chain.draft(&record.id, &self.records.digest(record), &source) {
            Some(draft) => format!("{} signs it with {}", draft.by, super::command::how_to_sign(&draft.file)),
            None => format!("`scion knowledge approval {}` writes what to sign", record.id),
        }
    }

    /// Whether somebody has signed the text of this story: by itself, or as a part of a release.
    fn is_vouched(&self, story: &Record) -> bool {
        let releases = self.records.of(Kind::Release).filter(|release| list(&release.keys, "scope").contains(&story.id.as_str()));
        std::iter::once(story).chain(releases).any(|record| self.word(record) == Word::Approved)
    }

    /// What is wrong with each record by itself, and what it names that is not there.
    fn records(&mut self) {
        let records: &'a Records = self.records;
        for record in &records.all {
            let mut wrong = record.wrong();
            for (key, kind) in [("requirement", Kind::Requirement), ("iteration", Kind::Iteration), ("scope", Kind::Story)] {
                for id in record.text(key).into_iter().chain(list(&record.keys, key)) {
                    if Kind::of(id) != Some(kind) {
                        wrong.push(format!("`{key}` names `{id}`, which is not the id of a {}", kind.names().2));
                    } else if records.find(id).is_none() {
                        wrong.push(format!("`{key}` names {id}, and there is no such record"));
                    }
                }
            }
            if record.kind == Kind::Release {
                if list(&record.keys, "scope").is_empty() {
                    wrong.push("a release has something in it: `scope = [\"STORY-0001\"]`".to_string());
                }
                if self.settings.methodology == Methodology::Devops {
                    let missing = ["rollback", "watch"].into_iter().filter(|key| !record.keys.contains_key(*key));
                    wrong.extend(missing.map(|key| format!("a release says how to go back and what will be watched: `{key} = ...`")));
                }
            }
            for why in wrong {
                self.add(record, why);
            }
        }
    }

    /// Whether `test` means one test, and there is one.
    fn test(&mut self, test: &str) -> Result<(), String> {
        let root = self.root;
        named_test(root, self.tests.get_or_insert_with(|| TestIndex::scan(root)), test).map(drop)
    }

    /// Where each criterion stands, of all stories that were not dropped.
    fn criteria(&mut self) -> Vec<Stand> {
        let wants_signature = !self.settings.signed.is_empty();
        let mut stands = Vec::new();
        for story in self.of(Kind::Story).into_iter().filter(|story| story.state() != "dropped") {
            for criterion in &story.criteria {
                let id = text(criterion, "id").unwrap_or_default().to_string();
                let is_seen = criterion.contains_key("seen") && (!wants_signature || self.is_vouched(story));
                let hash = criterion_hash(&story.id, criterion);
                let of_it: Vec<&Receipt> = self.receipts.iter().filter(|receipt| receipt.criterion.as_deref() == Some(&hash)).collect();
                let here = |receipt: &&Receipt| receipt.source.is_some() && receipt.source.as_ref() == self.source.as_ref().ok();
                let passed = of_it.iter().copied().filter(here).any(|receipt| receipt.outcome == Outcome::Passed);
                // A failure is of the test and the source. Other words for the criterion do not undo it.
                let ran: BTreeSet<&Option<String>> = of_it.iter().copied().filter(here).map(|receipt| &receipt.ran).collect();
                let failed = self.receipts.iter().filter(here).filter(|receipt| ran.contains(&receipt.ran)).any(|receipt| receipt.outcome == Outcome::Failed);
                let state = match (passed, failed) {
                    // Two runs that disagree settle nothing, whichever came last.
                    (true, true) => 5,
                    (false, true) => 1,
                    _ if criterion.contains_key("unsupported") => 2,
                    _ if criterion.contains_key("blocked") => 4,
                    (true, false) => PASSED,
                    (false, false) => NOT_EXECUTED,
                };
                stands.push(Stand { story: story.id.clone(), id: id.clone(), state, is_seen });
                self.criterion(story, criterion, &id, state);
            }
        }
        stands
    }

    fn criterion(&mut self, story: &Record, criterion: &Keys, id: &str, state: usize) {
        let is_done = story.state() == "done";
        if let Some(test) = text(criterion, "test") {
            match self.test(test) {
                // A story can say which test it wants before somebody writes it.
                Err(why) if is_done || !why.ends_with("does not exist") => self.add(story, format!("criterion {id}: {}", why.replacen("regression test ", "", 1))),
                _ => {}
            }
        }
        if is_done && [1, 5].contains(&state) {
            self.add(story, format!("this is `done`, and {id} {} on this source: mend it, or put this back to `in-progress`", STATES[state]));
        }
        if is_done && !["test", "seen", "blocked", "unsupported"].iter().any(|key| criterion.contains_key(*key)) {
            self.add(story, format!("this is `done`, and nothing shows {id}: name the test in it, `test = \"module::test_name\"`, or say who saw it, `seen = \"...\"`"));
        }
    }

    fn stories(&mut self) {
        let stories = self.of(Kind::Story);
        let working: Vec<&&Record> = stories.iter().filter(|story| story.state() == "in-progress").collect();
        if let (Some(&first), Some(most)) = (working.first(), self.settings.wip.filter(|most| working.len() > *most)) {
            let all: Vec<&str> = working.iter().map(|story| story.id.as_str()).collect();
            self.add(first, format!("{} stories are in progress and `wip` allows {most}: finish one, or put one back to `ready` ({})", all.len(), all.join(", ")));
        }
        if matches!(self.settings.methodology, Methodology::Kanban | Methodology::Devops) && self.settings.wip.is_none() {
            let message = format!("{} works with a limit: say how many stories may be in progress at once, `wip = 3`", self.settings.methodology.name());
            self.findings.push(Finding { is_approval: false, file: "scion.toml".to_string(), message });
        }
        for story in stories {
            if story.state() == "dropped" && story.text("reason").is_none() {
                self.add(story, "`dropped` needs a `reason`");
            }
            if (story.is_begun() || story.state() == "ready") && story.criteria.is_empty() {
                self.add(story, format!("`{}` needs a [[criteria]]: how will somebody see that this is done?", story.state()));
            }
            if !story.is_begun() {
                continue;
            }
            for kind in [Kind::Requirement, Kind::Iteration] {
                let (prefix, _, key) = kind.names();
                if self.settings.methodology.needs(kind) && story.text(key).is_none() {
                    self.add(story, format!("work on this has begun, and it does not say for which {key}: add `{key} = \"{prefix}-0001\"`"));
                }
            }
            let records: &'a Records = self.records;
            if let Some(needed) = story.text("requirement").and_then(|id| records.find(id)) {
                if needed.state() == "withdrawn" {
                    self.add(story, format!("{} is withdrawn: drop this story, or name another requirement", needed.id));
                } else if self.is_held_up(needed) {
                    self.add(story, format!("work on this has begun, and {} is not approved: {}. Or put this back to `ready`", needed.id, self.how_to_sign(needed)));
                }
            }
        }
    }

    fn iterations(&mut self) {
        let (iterations, stories) = (self.of(Kind::Iteration), self.of(Kind::Story));
        let order = |iteration: &Record| iteration.text("order").and_then(|order| order.parse::<u64>().ok());
        for iteration in iterations.iter().filter(|iteration| order(iteration).is_none()) {
            self.add(iteration, "`order` is a number: 1 for the first");
        }
        let open: Vec<&&Record> = iterations.iter().filter(|iteration| iteration.state() == "open").collect();
        if self.settings.methodology == Methodology::Scrum
            && let [first, _, ..] = open[..]
        {
            let all: Vec<&str> = open.iter().map(|iteration| iteration.id.as_str()).collect();
            self.add(first, format!("one sprint is open at a time, and these are: {}. Close the others", all.join(", ")));
        }
        for story in stories {
            let Some(own) = iterations.iter().find(|iteration| Some(iteration.id.as_str()) == story.text("iteration")) else { continue };
            if own.state() == "closed" && !["done", "dropped"].contains(&story.state()) {
                self.add(story, format!("{} is closed, and this is not done: name the iteration it goes on in", own.id));
            }
            if self.settings.methodology == Methodology::Scrum && story.state() == "in-progress" && own.state() == "planned" {
                self.add(story, format!("this is in progress, and {} is not open yet", own.id));
            }
            if self.settings.methodology != Methodology::Waterfall || !story.is_begun() {
                continue;
            }
            for before in iterations.iter().filter(|other| order(other) < order(own)) {
                if before.state() != "closed" {
                    self.add(story, format!("work on this has begun, and {} before its phase is not closed", before.id));
                } else if self.is_held_up(before) {
                    self.add(story, format!("work on this has begun, and {} before its phase is not approved: {}", before.id, self.how_to_sign(before)));
                }
            }
        }
    }

    /// The records that wait for a signature. Work that has not begun does not.
    fn waiting(&self) -> Vec<&'a Record> {
        let stories = self.of(Kind::Story);
        let waits = |record: &&Record| match record.kind {
            Kind::Requirement => record.state() != "withdrawn" && stories.iter().any(|story| story.is_begun() && story.text("requirement") == Some(&record.id)),
            Kind::Iteration => record.state() == "closed",
            Kind::Release => true,
            // Somebody's word counts once it is signed.
            Kind::Story => !self.settings.signed.is_empty() && record.state() == "done" && record.criteria.iter().any(|criterion| criterion.contains_key("seen")),
        };
        let asked = |record: &&Record| record.kind == Kind::Story || self.settings.signed.contains(&record.kind);
        let records: &'a Records = self.records;
        let is_signed = |record: &Record| if record.kind == Kind::Story { self.is_vouched(record) } else { self.word(record) == Word::Approved };
        records.all.iter().filter(asked).filter(waits).filter(|record| !is_signed(record)).collect()
    }

    fn open(&self) -> Vec<String> {
        let waiting = self.waiting().into_iter().filter_map(|record| match self.word(record) {
            Word::Open(why) => Some(why),
            Word::Approved => None,
        });
        waiting.collect()
    }

    /// The line of the approvals. While anything is open it is no pass.
    fn approvals_line(&self, open: &[String]) -> Line {
        if let Some(why) = &self.chain.trouble {
            return Line::NotRun(format!("no approval was verified: {why}"));
        }
        let verified = match self.chain.verified() {
            0 => "nothing is signed".to_string(),
            1 => "1 signature verified".to_string(),
            n => format!("{n} signatures verified"),
        };
        let people: Vec<&str> = self.chain.people.iter().filter_map(|person| person.split(' ').next()).collect();
        let who = match people[..] {
            [] if self.chain.verified() > 0 => "; nobody may approve".to_string(),
            [] => "; nobody may approve yet, so this holds nothing up: `scion knowledge approval approvers --add <name> --key <key.pub>`".to_string(),
            [one] => format!("; {one} alone may approve: work and approval are not separated"),
            _ => format!("; {} may approve", people.join(", ")),
        };
        let copy = self.chain.of_twins();
        let who = if copy.is_empty() { who } else { format!("{who}. {copy}") };
        if !open.is_empty() {
            let more = if open.len() > 5 { format!(" and {} more", open.len() - 5) } else { String::new() };
            return Line::Open(format!("{} open: {}{more}; {verified}{who}", open.len(), open[..open.len().min(5)].join(", ")));
        }
        if self.chain.verified() == 0 {
            return Line::Nothing("nothing waits for an approval, and none is there".to_string());
        }
        Line::Ran(format!("{verified}{who}"))
    }

    fn records_line(&self, stands: &[Stand], next: Option<&str>) -> Line {
        let name = self.settings.methodology.name();
        let next = next.map(|next| format!(". Next: {next}")).unwrap_or_default();
        if self.records.all.is_empty() && self.records.broken.is_empty() {
            return Line::Nothing(format!("{name}, and {SDLC_DIR} has no record yet{next}"));
        }
        let of = |kind: Kind, many: &str| match self.of(kind).len() {
            0 => None,
            1 => Some(format!("1 {}", kind.names().2)),
            n => Some(format!("{n} {many}")),
        };
        let kinds = [of(Kind::Requirement, "requirements"), of(Kind::Story, "stories"), of(Kind::Release, "releases")];
        let mut said: Vec<String> = kinds.into_iter().flatten().collect();
        // All six, so that nobody reads the `pass` in front of it as "everything passed".
        let count = |state: usize| stands.iter().filter(|stand| !stand.is_seen && stand.state == state).count();
        let counts: Vec<String> = STATES.iter().enumerate().map(|(at, state)| format!("{} {state}", count(at))).collect();
        said.push(format!("{} {} (on this source: {})", stands.len(), if stands.len() == 1 { "criterion" } else { "criteria" }, counts.join(", ")));
        let mut line = format!("{name}: {}", said.join(", "));
        let seen = stands.iter().filter(|stand| stand.is_seen).count();
        if seen > 0 {
            line += &format!("; {seen} rest on somebody's word");
        }
        if !self.receipts.is_empty() && let Err(why) = &self.source {
            line += &format!("; which source this is cannot be told: {why}");
        }
        Line::Ran(line + &next)
    }

    /// The one thing to do now.
    fn next(&mut self, stands: &[Stand]) -> Option<String> {
        let mut stories = self.of(Kind::Story);
        stories.sort_by_key(|story| story.text("rank").and_then(|rank| rank.parse::<u64>().ok()).unwrap_or(u64::MAX));
        let with = |state: &str| stories.iter().copied().find(|story| story.state() == state);
        if let Some(story) = with("in-progress") {
            return Some(self.next_in(story, stands));
        }
        for iteration in self.of(Kind::Iteration).into_iter().filter(|iteration| iteration.state() == "open") {
            let mut inside = stories.iter().filter(|story| story.text("iteration") == Some(iteration.id.as_str())).peekable();
            if inside.peek().is_some() && inside.all(|story| ["done", "dropped"].contains(&story.state())) {
                return Some(format!("everything in {} is done: set `state = \"closed\"` in {}", iteration.id, iteration.file));
            }
        }
        let may_sign = !self.chain.people.is_empty() && self.chain.trouble.is_none();
        let ready = with("ready");
        let needed = ready.and_then(|story| story.text("requirement")).and_then(|id| self.records.find(id)).filter(|needed| self.is_held_up(needed));
        if let Some(record) = needed.or_else(|| self.waiting().first().copied().filter(|_| may_sign)) {
            return Some(format!("have {} approved: {}", record.id, self.how_to_sign(record)));
        }
        if let Some(story) = ready {
            return Some(format!("begin {}: set `state = \"in-progress\"` in {}", story.id, story.file));
        }
        if let Some(story) = with("draft") {
            return Some(format!("say in a [[criteria]] of {} how somebody will see that it is done, and set `state = \"ready\"`", story.file));
        }
        let free = |kind: Kind| self.of(kind).last().map_or(0, |last| number(&last.id)) + 1;
        let release = if self.settings.signed.contains(&Kind::Release) && !stories.is_empty() {
            format!(", or {SDLC_DIR}/releases/REL-{:04}.toml if this goes out", free(Kind::Release))
        } else {
            String::new()
        };
        Some(format!("write {SDLC_DIR}/stories/STORY-{:04}.toml{release}", free(Kind::Story)))
    }

    /// The next thing to do for a story in progress.
    fn next_in(&mut self, story: &Record, stands: &[Stand]) -> String {
        for criterion in &story.criteria {
            let id = text(criterion, "id").unwrap_or_default();
            let named = format!("{}/{id}", story.id);
            let state = stands.iter().find(|stand| stand.story == story.id && stand.id == id).map_or(NOT_EXECUTED, |stand| stand.state);
            let Some(test) = text(criterion, "test") else {
                if ["seen", "blocked", "unsupported"].iter().any(|key| criterion.contains_key(*key)) {
                    continue;
                }
                return format!("name the test that shows {named}, `test = \"module::test_name\"`, or say in `seen` who saw it");
            };
            if self.test(test).is_err() {
                return format!("write the test `{test}` that {named} names; `scion docs --section test` shows how");
            }
            match STATES[state] {
                "not executed" => return format!("run the test of {named}: `scion knowledge receipt {named}`"),
                "failed" | "inconclusive" => return format!("{named} {}: mend it, and run it again, `scion knowledge receipt {named}`", STATES[state]),
                _ => {}
            }
        }
        format!("set `state = \"done\"` in {}, and commit", story.file)
    }

    fn working(&self, stands: &[Stand]) -> Vec<String> {
        let working = self.of(Kind::Story).into_iter().filter(|story| story.state() == "in-progress");
        let said = |story: &Record| {
            let of_it = stands.iter().filter(|stand| stand.story == story.id);
            of_it.map(|stand| format!("{} {}", stand.id, stand.said())).collect::<Vec<_>>().join(", ")
        };
        working.map(|story| format!("{}: {} ({})", story.id, story.text("title").unwrap_or_default(), said(story))).collect()
    }

    /// What the source as it is now lacks to go to a store.
    fn release(&self, stands: &[Stand]) -> Option<Release> {
        if !self.settings.signed.contains(&Kind::Release) {
            return None;
        }
        let mut found = Release::default();
        let changed = git(self.root, &["status", "--porcelain", "--", "."]);
        let now = match (&self.chain.trouble, &source(self.root), &changed) {
            (Some(why), ..) | (_, Err(why), _) | (.., Err(why)) => {
                found.missing.push(why.clone());
                return Some(found);
            }
            (None, Ok(now), Ok(changed)) => {
                if !changed.trim().is_empty() {
                    found.missing.push("there are uncommitted changes: commit them".to_string());
                }
                now.clone()
            }
        };
        let releases = self.of(Kind::Release);
        let of_this = |release: &&&Record| self.word(release) == Word::Approved && self.chain.sources_of(&release.id).contains(&now.as_slice());
        let Some(release) = releases.iter().rfind(of_this).or(releases.last()) else {
            found.missing.push(format!("write {SDLC_DIR}/releases/REL-0001.toml with `version` and `scope`, the stories in it, and have it approved"));
            return Some(found);
        };
        found.version = release.text("version").map(str::to_string);
        for id in list(&release.keys, "scope") {
            let Some(story) = self.records.find(id) else { continue };
            if story.state() != "done" {
                found.missing.push(format!("{id} in {} is `{}`: finish it, or take it out", release.id, story.state()));
            }
            for stand in stands.iter().filter(|stand| stand.story == id && !stand.holds()) {
                let how = if [2, 4].contains(&stand.state) {
                    "take the criterion out of the story, and say why in its `text`".to_string()
                } else {
                    format!("`scion knowledge receipt {}` runs every test of the release", release.id)
                };
                found.missing.push(format!("{id}/{} {} here: {how}", stand.id, stand.said()));
            }
        }
        let again = self.how_to_sign(release);
        let then = self.chain.sources_of(&release.id);
        match self.word(release) {
            Word::Open(why) => found.missing.push(format!("{why}: {again}")),
            Word::Approved if !then.contains(&now.as_slice()) => {
                let what = if then.iter().any(|then| then.first() == now.first()) { "a package beside the project" } else { "this project" };
                found.missing.push(format!("{} was approved for another source: {what} was changed since. {again}", release.id));
            }
            Word::Approved => {}
        }
        match self.chain.rejected_elsewhere(self.root, &release.id) {
            Ok(elsewhere) => found.missing.extend(elsewhere.into_iter().map(|said| format!("{said}. Merge it, and have {} approved again", release.id))),
            Err(why) => found.missing.push(why),
        }
        Some(found)
    }
}

/// The stories a record speaks of, for the commands: itself, or those in the scope of a release.
pub(super) fn stories_of<'a>(records: &'a Records, id: &str) -> Vec<&'a Record> {
    let Some(record) = records.find(id) else { return Vec::new() };
    let scope: BTreeSet<&str> = list(&record.keys, "scope").into_iter().collect();
    records.of(Kind::Story).filter(|story| story.id == id || scope.contains(story.id.as_str())).collect()
}
