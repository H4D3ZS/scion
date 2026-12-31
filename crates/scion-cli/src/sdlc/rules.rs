//! What is wrong with the records of a project. The rule behind all of these: a record that claims more than there
//! is behind it is an error, and work that is not finished is not.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use super::approvals::{self, Approvals};
use super::{APPROVERS, HOW_TO_SIGN, Keys, Kind, Methodology, Record, Records, SDLC_DIR, Settings, list, text};
use crate::go::sha256_hex;
use crate::knowledge::TestIndex;
use crate::receipts::{Outcome, ReceiptStore, Standing, git, test_items};

/// What can come out for a criterion. There is no seventh, and only the first is a pass.
pub(super) const STATES: [&str; 6] = ["passed", "failed", "unsupported", "not-executed", "blocked", "inconclusive"];
const PASSED: usize = 0;
const NOT_EXECUTED: usize = 3;
const INCONCLUSIVE: usize = 5;

/// How far a result is from a phone in somebody's hand.
const TIERS: [&str; 7] = ["code-read", "compiled", "headless", "catalyst", "simulator", "emulator", "phone"];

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
}

/// Judges the records of the project at `root`, with the receipts in `store`. `None` for a project that has
/// neither the setting nor a record: nothing of this applies to it.
#[must_use]
pub fn judge(root: &Path, store: &ReceiptStore) -> Option<Judgement> {
    let records = Records::read(root);
    let settings = match Settings::read(root) {
        Ok(Some(settings)) => settings,
        Ok(None) if records.is_empty() => return None,
        Ok(None) => {
            let message = format!("{SDLC_DIR} has records, and scion.toml does not say what holds for them: add `[sdlc]` and `methodology = \"agile\"`");
            return Some(unjudged(vec![message]));
        }
        // Without a record there is no sign that this project keeps any, and others say that its settings cannot be read.
        Err(_) if records.is_empty() && fs::read_to_string(root.join("scion.toml")).is_err() => return None,
        Err(wrong) => return Some(unjudged(wrong)),
    };
    let history = History::new(root);
    let mut findings: Vec<Finding> = records
        .broken
        .iter()
        .map(|(file, why)| Finding { is_approval: false, file: file.clone(), message: why.clone() })
        .collect();
    let approvals = approvals::read(root, &records, &history);
    let mut judge = Judge {
        root,
        store,
        records: &records,
        settings: &settings,
        history: &history,
        approvals: &approvals,
        superseded: records.all.iter().flat_map(|record| record.list("supersedes")).collect(),
        exempt: BTreeSet::new(),
        results: BTreeMap::new(),
        tests: None,
        elsewhere: 0,
        findings: Vec::new(),
    };
    judge.exempt = judge.done_before_a_switch();
    judge.shapes();
    judge.references();
    let stands = judge.criteria();
    judge.stories();
    judge.iterations();
    judge.releases();
    if settings.requires(Kind::Change) {
        judge.changes();
    }
    let open = judge.open();
    let elsewhere = judge.elsewhere;
    findings.append(&mut judge.findings);
    findings.extend(approvals.findings.iter().cloned());
    findings.sort_by(|a, b| (a.is_approval, &a.file, &a.message).cmp(&(b.is_approval, &b.file, &b.message)));
    Some(Judgement { findings, records: records_line(&settings, &records, &history, &stands, elsewhere), approvals: approvals.line(open) })
}

/// The settings say nothing, so neither can this.
fn unjudged(wrong: Vec<String>) -> Judgement {
    let findings = wrong.into_iter().map(|message| Finding { is_approval: false, file: "scion.toml".to_string(), message }).collect();
    let line = || Line::NotRun("[sdlc] in scion.toml does not say how this project works".to_string());
    Judgement { findings, records: line(), approvals: line() }
}

fn records_line(settings: &Settings, records: &Records, history: &History, stands: &[Stand], elsewhere: usize) -> Line {
    let name = settings.methodology.name();
    if records.is_empty() {
        return Line::Nothing(format!("{name}, and {SDLC_DIR} has no record yet"));
    }
    if records.of(Kind::Acceptance).next().is_some() && let Some(why) = history.trouble() {
        return Line::NotRun(format!("{name}: whether the results are for this source cannot be told: {why}"));
    }
    let of = |kind: Kind, one: &str, many: &str| match records.of(kind).count() {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {many}")),
    };
    let kinds = [
        of(Kind::Requirement, "requirement", "requirements"),
        of(Kind::Decision, "decision", "decisions"),
        of(Kind::Story, "story", "stories"),
        of(Kind::Release, "release", "releases"),
    ];
    let mut said = kinds.into_iter().flatten().collect::<Vec<_>>();
    // All six, so that nobody reads the `pass` in front of it as "everything passed".
    let count = |state: usize| stands.iter().filter(|stand| stand.state == state).count();
    let counts: Vec<String> = STATES.iter().enumerate().map(|(at, state)| format!("{} {}", count(at), state.replace('-', " "))).collect();
    let criteria = if stands.len() == 1 { "criterion" } else { "criteria" };
    said.push(format!("{} {criteria} ({})", stands.len(), counts.join(", ")));
    let mut line = format!("{name}: {}", said.join(", "));
    let old = stands.iter().filter(|stand| stand.state == PASSED && !stand.is_current).count();
    if old > 0 {
        line += &format!("; {old} passed on an earlier source, not on this one");
    }
    if elsewhere > 0 {
        line += &format!("; {elsewhere} rest on a test run on another computer, which nothing here proves");
    }
    Line::Ran(line)
}

/// Where a criterion stands: its place in [`STATES`], and whether that was found out on this source.
#[derive(Clone, Copy)]
struct Stand {
    state: usize,
    is_current: bool,
}

struct Judge<'a> {
    root: &'a Path,
    store: &'a ReceiptStore,
    records: &'a Records,
    settings: &'a Settings,
    history: &'a History<'a>,
    approvals: &'a Approvals,
    superseded: BTreeSet<&'a str>,
    /// Stories that were done before the project worked this way, as a change record lists them.
    exempt: BTreeSet<&'a str>,
    /// The results of each criterion, oldest first.
    results: BTreeMap<&'a str, Vec<&'a Record>>,
    tests: Option<TestIndex>,
    elsewhere: usize,
    findings: Vec<Finding>,
}

impl<'a> Judge<'a> {
    fn add(&mut self, record: &Record, message: impl Into<String>) {
        self.findings.push(Finding { is_approval: false, file: record.file.clone(), message: message.into() });
    }

    /// Records of `kind` that still count.
    fn active(&self, kind: Kind) -> Vec<&'a Record> {
        let records: &'a Records = self.records;
        records.of(kind).filter(|record| !self.superseded.contains(record.id.as_str())).collect()
    }

    fn done_before_a_switch(&self) -> BTreeSet<&'a str> {
        let switches = self.active(Kind::Change).into_iter().map(|change| change.list("affects"));
        switches.filter(|affects| affects.contains(&"sdlc")).flatten().filter(|id| Kind::of(id) == Some(Kind::Story)).collect()
    }

    fn shapes(&mut self) {
        let records: &'a Records = self.records;
        for record in &records.all {
            for wrong in record.misuses() {
                self.add(record, wrong);
            }
        }
    }

    /// The file that has `test`, or why there is none.
    fn test(&mut self, test: &str) -> Result<String, String> {
        let root = self.root;
        let found = self.tests.get_or_insert_with(|| TestIndex::scan(root)).resolve(test, root);
        found.map_err(|why| why.replacen("regression test ", "", 1)).and_then(|file| {
            if test.contains("::") { Ok(file) } else { Err(format!("`{test}` names a file: write `module::test_name`")) }
        })
    }

    /// Every id, file, commit and test that a record names has to be there.
    fn references(&mut self) {
        let records: &'a Records = self.records;
        for record in &records.all {
            let mut missing = Vec::new();
            let mut needs = |key: &str, id: &str, kinds: &[Kind]| {
                let kind = Kind::of(id);
                if !kind.is_some_and(|kind| kinds.contains(&kind)) {
                    let known: Vec<&str> = kinds.iter().map(|kind| kind.name()).collect();
                    missing.push(format!("`{key}` names `{id}`, which is not the id of a {}", known.join(" or a ")));
                } else if records.find(id).is_none() {
                    missing.push(format!("`{key}` names {id}, and there is no such record"));
                }
            };
            for (key, kinds) in [
                ("requirement", &[Kind::Requirement][..]),
                ("iteration", &[Kind::Iteration]),
                ("supersedes", &[record.kind]),
                ("scope", &[Kind::Requirement, Kind::Story]),
            ] {
                record.list(key).into_iter().for_each(|id| needs(key, id, kinds));
            }
            record.list("affects").into_iter().filter(|id| *id != "sdlc").for_each(|id| needs("affects", id, &Kind::ALL));
            record.tables("returned").filter_map(|keys| text(keys, "story")).for_each(|id| needs("story", id, &[Kind::Story]));
            record.tables("subjects").filter_map(|keys| text(keys, "id")).filter(|id| *id != "approvers").for_each(|id| needs("id", id, &Kind::ALL));
            for key in ["criterion", "gates", "waives"] {
                for id in record.list(key).into_iter().filter(|id| records.criterion(id).is_none()) {
                    missing.push(format!("`{key}` names {id}, and there is no such criterion"));
                }
            }
            for path in record.text("body").into_iter().filter(|path| !self.is_file(path)) {
                missing.push(format!("`body` names {path}, and there is no such file in the project"));
            }
            for keys in record.tables("criteria") {
                let id = text(keys, "id").unwrap_or_default();
                for key in ["test", "of_from"] {
                    if let Some(Err(why)) = text(keys, key).map(|test| self.test(test)) {
                        missing.push(format!("criterion {id}: {why}"));
                    }
                }
                if text(keys, "tier").is_some_and(|tier| !TIERS.contains(&tier)) {
                    missing.push(format!("criterion {id}: `tier` is one of {}", TIERS.join(", ")));
                }
                if !list(keys, "observe").is_empty() && text(keys, "control").is_none() {
                    missing.push(format!("criterion {id}: `observe` needs `control`: the run in which the same value has to be another one"));
                }
            }
            for why in missing {
                self.add(record, why);
            }
        }
    }

    fn is_file(&self, path: &str) -> bool {
        !path.starts_with('/') && !path.split('/').any(|part| part == "..") && self.root.join(path).is_file()
    }

    /// Judges every result, and says where each criterion stands that still counts.
    fn criteria(&mut self) -> Vec<Stand> {
        for result in self.active(Kind::Acceptance) {
            self.results.entry(result.text("criterion").unwrap_or_default()).or_default().push(result);
            self.result(result);
        }
        let holders = [self.active(Kind::Requirement), self.active(Kind::Story)].concat();
        let mut stands = Vec::new();
        for holder in holders.into_iter().filter(|holder| !["withdrawn", "dropped"].contains(&holder.state())) {
            for criterion in holder.tables("criteria") {
                let id = format!("{}/{}", holder.id, text(criterion, "id").unwrap_or_default());
                stands.push(self.stand(&id, criterion));
            }
        }
        stands
    }

    /// What holds for a result whatever came later.
    fn result(&mut self, result: &'a Record) {
        let state = result.state();
        if STATES.contains(&state) && state != "passed" && result.text("reason").is_none() {
            self.add(result, format!("`{state}` needs a `reason`: what came out, or what is missing"));
        }
        if result.text("tier").is_some_and(|tier| !TIERS.contains(&tier)) {
            self.add(result, format!("`tier` is one of {}", TIERS.join(", ")));
        }
        for keys in result.tables("evidence") {
            let (Some(path), Some(hash)) = (text(keys, "path"), text(keys, "sha256")) else { continue };
            let is = fs::read(self.root.join(path)).ok().filter(|_| self.is_file(path)).map(|bytes| sha256_hex(&bytes));
            match is {
                None => self.add(result, format!("evidence `{path}` is not a file of this project")),
                Some(is) if is != hash => self.add(result, format!("evidence `{path}` is not the file that was recorded: it has sha256 = \"{is}\" now")),
                Some(_) => {}
            }
        }
    }

    /// Where one criterion stands: its newest result, if that is worth what it says.
    fn stand(&mut self, id: &str, criterion: &'a Keys) -> Stand {
        let nothing = Stand { state: NOT_EXECUTED, is_current: false };
        let results = self.results.get(id).cloned().unwrap_or_default();
        let Some(&newest) = results.last() else { return nothing };
        let commit = newest.text("commit").unwrap_or_default();
        let Some(state) = STATES.iter().position(|state| *state == newest.state()) else { return nothing };
        match self.history.commit(commit) {
            // A result for a source that this history does not have says nothing of the one it has. That is no
            // false claim: a squashed branch leaves its results like that.
            Commit::Unknown => return nothing,
            Commit::Unclear => {
                self.add(newest, format!("`commit` is the whole id of a commit, and `{commit}` is not: `git rev-parse HEAD`"));
                return nothing;
            }
            Commit::Known => {}
        }
        // Two runs that disagree settle nothing, whichever came last.
        let same: Vec<&str> = results.iter().filter(|other| other.text("commit") == Some(commit)).map(|other| other.state()).collect();
        if same.contains(&"passed") && same.contains(&"failed") {
            if state == PASSED {
                self.add(newest, format!("{id} passed and failed on the same commit, so it did not pass: record it as `inconclusive`, find out why, and run it on the commit that fixes it"));
            }
            return Stand { state: INCONCLUSIVE, is_current: self.history.is_current(commit) };
        }
        if state == PASSED && !self.has_passed(id, criterion, newest, commit) {
            return nothing;
        }
        Stand { state, is_current: self.history.is_current(commit) }
    }

    /// Whether `result` may say `passed`.
    fn has_passed(&mut self, id: &str, criterion: &Keys, result: &'a Record, commit: &str) -> bool {
        let before = self.findings.len();
        if let Some(test) = text(criterion, "test") {
            let how = format!("run `scion knowledge receipt {id}` on a clean commit, which writes the record");
            let seen = result.text("receipt").and_then(|seal| self.store.by_seal(seal));
            match (result.text("receipt").zip(result.text("test_sha256")), seen) {
                (None, _) => self.add(result, format!("nothing shows that `{test}` ran: {how}")),
                (_, Some(seen)) if seen.test != test || seen.commit != commit || seen.outcome != Outcome::Passed || seen.dirty => {
                    self.add(result, format!("the receipt is not of a pass of `{test}` on that commit: {how}"));
                }
                (_, Some(_)) => {}
                (_, None) => self.elsewhere += 1,
            }
            if matches!(self.store.standing(test, commit), Standing::Failed(_) | Standing::Inconclusive { .. }) {
                self.add(result, format!("`{test}` also failed on that commit on this computer, so it did not pass: record it as `inconclusive`, and find out why"));
            }
        } else if !list(criterion, "observe").is_empty() {
            if let Err(why) = self.observed(criterion, result) {
                self.add(result, why);
            }
        } else if result.tables("evidence").next().is_none() && result.text("reason").is_none() {
            self.add(result, "nobody can tell why this passed: name the `[[evidence]]`, or say in `reason` who looked at what");
        }
        if let Some(of) = text(criterion, "of") {
            let covered = result.list("covered").into_iter().collect::<BTreeSet<_>>().len();
            if of.parse() != Ok(covered) {
                let unit = text(criterion, "scope").unwrap_or("item");
                self.add(result, format!("{id} is about {of} of `{unit}`, and `covered` lists {covered}: that is `not-executed`, with the others in `not_covered`"));
            }
        }
        if let (Some(needed), Some(tier)) = (text(criterion, "tier"), result.text("tier"))
            && !reaches(tier, needed)
        {
            self.add(result, format!("{id} asks for `{needed}`, and this was seen on `{tier}`: record it as `not-executed` until it is"));
        }
        self.findings.len() == before
    }

    /// A value that is the same with and without the thing it is about shows nothing about it.
    fn observed(&self, criterion: &Keys, result: &Record) -> Result<(), String> {
        let report = |role: &str| {
            let keys = result.tables("evidence").find(|keys| text(keys, "role") == Some(role));
            let path = keys.and_then(|keys| text(keys, "path")).ok_or_else(|| format!("name the report in [[evidence]] with `role = \"{role}\"`"))?;
            let bytes = fs::read(self.root.join(path)).map_err(|e| format!("{path}: {e}"))?;
            serde_json::from_slice::<serde_json::Value>(&bytes).map_err(|e| format!("{path} is not JSON: {e}"))
        };
        let (subject, control) = (report("subject")?, report("control")?);
        let command = result.text("command").unwrap_or_default();
        let mut why = String::new();
        for pointer in list(criterion, "observe") {
            let Some(value) = subject.pointer(pointer) else { return Err(format!("the report has nothing at `{pointer}`")) };
            let shown = value.as_str().map_or_else(|| value.to_string(), str::to_string);
            if Some(value) == control.pointer(pointer) {
                why = format!("`{pointer}` is {shown} with and without it, so this shows nothing: what was asked for changed nothing");
            } else if command.split([' ', '=']).any(|word| word == shown) {
                why = format!("`{pointer}` is only the word `{shown}` of the command again: observe something that the program found out");
            } else {
                return Ok(());
            }
        }
        Err(why)
    }

    /// Whether this record still waits for the signature it needs. Without `approval` in `require` that is said
    /// and not held against it.
    fn is_held_up(&self, record: &Record) -> bool {
        let settings = self.settings;
        settings.requires(Kind::Approval) && settings.methodology.approves(record.kind) && !self.approvals.has_approved(record)
    }

    fn stories(&mut self) {
        let stories = self.active(Kind::Story);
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
            let state = story.state();
            if state == "dropped" && story.text("reason").is_none() {
                self.add(story, "`dropped` needs a `reason`");
            }
            if !["ready", "in-progress", "done"].contains(&state) {
                continue;
            }
            if story.tables("criteria").next().is_none() {
                self.add(story, format!("`{state}` needs a [[criteria]]: how will somebody see that this is done?"));
            }
            if state == "ready" || self.exempt.contains(story.id.as_str()) {
                continue;
            }
            for (kind, key) in [(Kind::Requirement, "requirement"), (Kind::Iteration, "iteration")] {
                if self.settings.requires(kind) && story.text(key).is_none() {
                    self.add(story, format!("work on this has begun, and it does not say for which {key}: add `{key} = \"{}-0001\"`", kind.names().0));
                }
            }
            let records: &'a Records = self.records;
            if let Some(needed) = story.text("requirement").and_then(|id| records.find(id)) {
                if needed.state() == "withdrawn" {
                    self.add(story, format!("{} is withdrawn: drop this story, or name another requirement", needed.id));
                } else if self.is_held_up(needed) {
                    self.add(story, format!("work on this has begun, and {} is not approved: {HOW_TO_SIGN}, or put this back to `ready`", needed.id));
                }
            }
            if state == "done" {
                self.done(story);
            }
        }
    }

    /// `done` says that every criterion has a result, whatever it is.
    fn done(&mut self, story: &'a Record) {
        for criterion in story.tables("criteria") {
            let id = format!("{}/{}", story.id, text(criterion, "id").unwrap_or_default());
            if self.results.contains_key(id.as_str()) {
                continue;
            }
            match (self.settings.requires(Kind::Acceptance), text(criterion, "test")) {
                (true, Some(_)) => self.add(story, format!("this is done, and {id} has no result: run `scion knowledge receipt {id}`")),
                (true, None) => self.add(story, format!("this is done, and {id} has no result: add one to {SDLC_DIR}/acceptance, also if it is `not-executed`")),
                (false, None) => self.add(story, format!("this is done, and nothing shows {id}: name the test in it, `test = \"module::test_name\"`")),
                // That the test is there was looked at with the other references.
                (false, Some(_)) => {}
            }
        }
    }

    fn iterations(&mut self) {
        let iterations = self.active(Kind::Iteration);
        let stories = self.active(Kind::Story);
        let order = |iteration: &Record| iteration.text("order").and_then(|order| order.parse::<u64>().ok());
        for iteration in iterations.iter().filter(|iteration| iteration.text("order").is_some() && order(iteration).is_none()) {
            self.add(iteration, "`order` is a number: 1 for the first");
        }
        let is_open = |id: Option<&str>| iterations.iter().any(|other| Some(other.id.as_str()) == id && other.state() == "open");
        if self.settings.methodology == Methodology::Scrum {
            let open: Vec<&&Record> = iterations.iter().filter(|iteration| iteration.state() == "open").collect();
            if let [first, _, ..] = open[..] {
                let all: Vec<&str> = open.iter().map(|iteration| iteration.id.as_str()).collect();
                self.add(first, format!("one sprint is open at a time, and these are: {}. Close the others", all.join(", ")));
            }
            for story in stories.iter().filter(|story| story.state() == "in-progress" && story.text("iteration").is_some()) {
                if !is_open(story.text("iteration")) {
                    self.add(story, "this is in progress, and its sprint is not open: name the open one");
                }
            }
        }
        for iteration in iterations.iter().filter(|iteration| iteration.state() == "closed") {
            let returned: BTreeSet<&str> = iteration.tables("returned").filter_map(|keys| text(keys, "story")).collect();
            for story in stories.iter().filter(|story| story.text("iteration") == Some(iteration.id.as_str())) {
                if !["done", "dropped"].contains(&story.state()) && !returned.contains(story.id.as_str()) {
                    self.add(iteration, format!("this is closed, and {} in it is not done: list it under [[returned]] with a `reason`", story.id));
                }
            }
        }
        if self.settings.methodology == Methodology::Waterfall {
            for story in stories.iter().filter(|story| ["in-progress", "done"].contains(&story.state())) {
                let Some(phase) = iterations.iter().find(|phase| Some(phase.id.as_str()) == story.text("iteration")) else { continue };
                let earlier = iterations.iter().filter(|other| order(other) < order(phase));
                let earlier: Vec<&&Record> = earlier.collect();
                for before in earlier {
                    if before.state() != "closed" {
                        self.add(story, format!("work on this has begun, and {} before its phase is not closed", before.id));
                    } else if self.is_held_up(before) {
                        self.add(story, format!("work on this has begun, and {} before its phase is not approved: {HOW_TO_SIGN}", before.id));
                    }
                }
            }
        }
    }

    fn releases(&mut self) {
        for release in self.active(Kind::Release).into_iter().filter(|release| release.state() == "candidate") {
            for key in ["candidate", "scope", "rollback"] {
                if release.list(key).is_empty() {
                    self.add(release, format!("a candidate needs `{key} = ...`"));
                }
            }
            if self.settings.methodology == Methodology::Devops && release.list("watch").is_empty() {
                self.add(release, "a release says what will be watched once it is out: `watch = [\"crashes\"]`");
            }
            let Some(candidate) = release.text("candidate") else { continue };
            match self.history.commit(candidate) {
                Commit::Known => {}
                Commit::Unclear => {
                    self.add(release, format!("`candidate` is the whole id of a commit, and `{candidate}` is not: `git rev-parse HEAD`"));
                    continue;
                }
                Commit::Unknown => {
                    if self.history.trouble().is_none() {
                        self.add(release, format!("this history has no commit {candidate}"));
                    }
                    continue;
                }
            }
            for gate in release.list("gates") {
                let passed = |result: &&&Record| result.state() == "passed";
                let results = self.results.get(gate).cloned().unwrap_or_default();
                let there: Vec<_> = results.iter().filter(|result| self.history.is_same(result.text("commit").unwrap_or_default(), candidate)).collect();
                if there.last().is_none_or(|newest| newest.state() != "passed") {
                    let state = there.last().map_or("not executed", |newest| newest.state());
                    let last = results.iter().rev().find(passed).and_then(|result| result.text("commit"));
                    let last = last.map_or("it never passed".to_string(), |commit| format!("it last passed at {}", short(commit)));
                    self.add(release, format!("{gate} is {state} at the candidate {}, and {last}: run it there, or name a commit where it passed", short(candidate)));
                }
            }
        }
    }

    /// What was approved, and the tests that results rest on, do not change without a word.
    fn changes(&mut self) {
        let changes = self.active(Kind::Change);
        for record in self.active(Kind::Requirement) {
            if self.approvals.was_rewritten(record) && !changes.iter().any(|change| change.list("affects").contains(&record.id.as_str())) {
                self.add(record, format!("this was approved and then changed: say why in {SDLC_DIR}/changes, with `affects = [\"{}\"]`", record.id));
            }
        }
        let said: BTreeSet<(&str, &str)> = changes
            .iter()
            .flat_map(|change| change.tables("tests"))
            .filter_map(|keys| Some((text(keys, "test")?, text(keys, "now")?)))
            .collect();
        for (id, results) in self.results.clone() {
            let Some(test) = self.records.criterion(id).and_then(|criterion| text(criterion, "test")) else { continue };
            let passed: Vec<&Record> = results.into_iter().filter(|result| result.state() == "passed" && result.text("test_sha256").is_some()).collect();
            let Some(&last) = passed.last() else { continue };
            let Ok(file) = self.test(test) else { continue };
            let now = test_sha256(&fs::read_to_string(self.root.join(file)).unwrap_or_default(), test).unwrap_or_default();
            let mut texts: Vec<(&Record, String)> =
                passed.iter().map(|result| (*result, result.text("test_sha256").unwrap_or_default().to_string())).collect();
            texts.push((last, now));
            for pair in texts.windows(2) {
                let ((_, before), (at, after)) = (&pair[0], &pair[1]);
                if before != after && !said.contains(&(test, after.as_str())) {
                    self.add(at, format!(
                        "`{test}` was changed after it was accepted here. Say what it no longer tests in {SDLC_DIR}/changes: \
                         [[tests]] test = \"{test}\", now = \"{after}\", lost = []"
                    ));
                }
            }
        }
    }

    /// What waits for a signature. Work that has not begun does not.
    fn open(&self) -> Vec<String> {
        let begun: BTreeSet<&str> = self
            .active(Kind::Story)
            .into_iter()
            .filter(|story| ["in-progress", "done"].contains(&story.state()))
            .filter_map(|story| story.text("requirement"))
            .collect();
        let waits = |record: &&Record| match record.kind {
            Kind::Requirement => begun.contains(record.id.as_str()) && record.state() != "withdrawn",
            Kind::Iteration => record.state() == "closed",
            Kind::Release => record.state() == "candidate",
            _ => true,
        };
        let needed = Kind::ALL.into_iter().filter(|kind| self.settings.methodology.approves(*kind)).flat_map(|kind| self.active(kind));
        needed.filter(waits).filter(|record| !self.approvals.has_approved(record)).map(|record| record.id.clone()).collect()
    }
}

/// Whether what was seen on `tier` counts where `needed` is asked for. A simulator does not stand for an emulator,
/// nor the other way round: they are of different phones.
fn reaches(tier: &str, needed: &str) -> bool {
    let rank = |tier: &str| TIERS.iter().position(|known| *known == tier);
    tier == needed || tier == "phone" || (rank(needed) <= Some(2) && rank(tier) >= rank(needed)) || (needed, tier) == ("catalyst", "simulator")
}

/// The SHA-256 of the test called `cited` in `source`, with the attributes above it.
pub(super) fn test_sha256(source: &str, cited: &str) -> Option<String> {
    let name = cited.rsplit("::").next()?;
    let has = |item: &String| item.lines().any(|line| line.contains(&format!("fn {name}(")));
    let mut item = test_items(source).into_iter().find(has)?;
    // A test module is one item. The test is one of those in it.
    while let Some(at) = item.lines().take_while(|line| line.trim_start().starts_with("#[")).position(|line| line.contains("cfg(test)")) {
        let inside: Vec<&str> = item.lines().skip(at + 1).collect();
        item = test_items(&inside.join("\n")).into_iter().find(has)?;
    }
    Some(sha256_hex(item.as_bytes()))
}

fn short(commit: &str) -> &str {
    commit.get(..12).unwrap_or(commit)
}

/// What Git knows of a commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Commit {
    /// `HEAD` descends from it.
    Known,
    /// It does not, or there is no such commit here.
    Unknown,
    /// That is not a commit id, or not a whole one.
    Unclear,
}

/// Questions to Git about the project at `root`, each asked once.
pub(super) struct History<'a> {
    pub(super) root: &'a Path,
    trouble: Option<String>,
    commits: RefCell<BTreeMap<String, Commit>>,
    same: RefCell<BTreeMap<(String, String), bool>>,
}

impl<'a> History<'a> {
    fn new(root: &'a Path) -> Self {
        let trouble = match git(root, &["rev-parse", "--verify", "HEAD^{commit}"]) {
            Err(_) => Some("Git has no commit here".to_string()),
            Ok(_) => match git(root, &["rev-parse", "--is-shallow-repository"]) {
                Ok(shallow) if shallow.trim() == "true" => Some("this clone has only the newest commits: `git fetch --unshallow`".to_string()),
                Ok(_) => None,
                Err(e) => Some(e),
            },
        };
        Self { root, trouble, commits: RefCell::default(), same: RefCell::default() }
    }

    /// Why Git cannot answer for the whole history.
    pub(super) fn trouble(&self) -> Option<&str> {
        self.trouble.as_deref()
    }

    fn commit(&self, id: &str) -> Commit {
        if !matches!(id.len(), 40 | 64) || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Commit::Unclear;
        }
        *self.commits.borrow_mut().entry(id.to_string()).or_insert_with(|| {
            // The nearest common ancestor of a commit and one of its descendants is the commit.
            match git(self.root, &["merge-base", id, "HEAD"]) {
                Ok(base) if base.trim() == id => Commit::Known,
                _ => Commit::Unknown,
            }
        })
    }

    /// Whether nothing but records changed between two commits.
    fn is_same(&self, one: &str, other: &str) -> bool {
        let ask = || {
            let records = format!(":(exclude){SDLC_DIR}");
            git(self.root, &["diff", "--name-only", "--no-ext-diff", one, other, "--", ".", &records]).is_ok_and(|changed| changed.trim().is_empty())
        };
        one == other || *self.same.borrow_mut().entry((one.to_string(), other.to_string())).or_insert_with(ask)
    }

    fn is_current(&self, commit: &str) -> bool {
        self.is_same(commit, "HEAD")
    }

    /// Every version that the list of approvers had, oldest first, the one in the directory last.
    pub(super) fn approvers(&self) -> Result<Vec<Vec<u8>>, String> {
        let mut versions: Vec<Vec<u8>> = Vec::new();
        if let Some(why) = self.trouble() {
            return Err(why.to_string());
        }
        let commits = git(self.root, &["log", "--reverse", "--format=%H", "--", APPROVERS])?;
        for commit in commits.lines() {
            // A commit that took the list away has none. Whoever brings another is held to the one before it.
            if let Ok(version) = git(self.root, &["show", &format!("{commit}:./{APPROVERS}")]) {
                versions.push(version.into_bytes());
            }
        }
        versions.extend(fs::read(self.root.join(APPROVERS)).ok());
        versions.dedup();
        Ok(versions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_simulator_is_no_emulator_and_neither_is_a_phone() {
        for (tier, needed, enough) in [
            ("phone", "simulator", true),
            ("simulator", "catalyst", true),
            ("emulator", "headless", true),
            ("headless", "headless", true),
            ("headless", "compiled", true),
            ("emulator", "simulator", false),
            ("simulator", "emulator", false),
            ("emulator", "catalyst", false),
            ("catalyst", "phone", false),
            ("headless", "phone", false),
            ("code-read", "headless", false),
        ] {
            assert_eq!(reaches(tier, needed), enough, "{tier} for {needed}");
        }
    }

    #[test]
    fn the_hash_of_a_test_is_of_that_test_and_of_what_switches_it_off() {
        let source = "fn f() {}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn one() {\n        assert!(true);\n    }\n\n    #[test]\n    fn two() {\n        assert!(true);\n    }\n}\n";
        let one = |source: &str| test_sha256(source, "tests::one");
        assert!(one(source).is_some());
        assert_eq!(one(source), one(&source.replace("fn f() {}", "fn f() { g() }").replace("fn two() {\n        assert!(true);", "fn two() {")));
        assert_ne!(one(source), one(&source.replacen("assert!(true);", "", 1)));
        assert_ne!(one(source), one(&source.replacen("    #[test]", "    #[ignore]\n    #[test]", 1)));
        assert_ne!(one(source), one(&source.replacen("    #[test]", "    #[test]\n    #[ignore]", 1)));
        assert_eq!(test_sha256(source, "tests::three"), None);
        assert!(test_sha256("#[test]\nfn alone() {\n}\n", "app::alone").is_some());
    }
}
