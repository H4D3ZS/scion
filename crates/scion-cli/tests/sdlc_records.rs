//! The records in `docs/sdlc/`: every rule refuses a planted fault and lets its nearest neighbour through. The keys that
//! sign here are made for one test, in its own temporary folder, and are gone with it.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use scion_cli::check::{CheckOutcome, CheckReport, GateStatus, Skip, run_check};
use scion_cli::receipts::ReceiptStore;
use scion_cli::sdlc::{Judgement, Line, Methodology, judge};

/// `project/` is an app with one test, in Git. The keys and the receipts are beside it.
struct Home(PathBuf);

const STORY: &str = "docs/sdlc/stories/STORY-0001.toml";
const RESULT: &str = "docs/sdlc/acceptance/ACC-0001.toml";
const REQUIREMENT: &str = "docs/sdlc/requirements/REQ-0001.toml";
const CHANGE: &str = "docs/sdlc/changes/CHG-0001.toml";
const APPROVAL: &str = "docs/sdlc/approvals/APR-0001.toml";
const APPROVERS: &str = "docs/sdlc/approvers";

/// A criterion that the test of the app shows.
const TESTED: &str = "\n[[criteria]]\nid = \"C1\"\ntext = \"One and one is two\"\ntest = \"lib::adds\"\n";

impl Home {
    /// An app that works as `sdlc` says: the lines below `[sdlc]`.
    fn new(sdlc: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("scion-sdlc-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        let home = Self(dir);
        fs::create_dir_all(home.root()).unwrap();
        home.git(&["init", "--quiet"]);
        home.write("Cargo.toml", "[package]\nname = \"adder\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n");
        home.write("src/lib.rs", "#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert_eq!(1 + 1, 2);\n    }\n}\n");
        home.write(".gitignore", "/target\n/Cargo.lock\n");
        if !sdlc.is_empty() {
            home.write("scion.toml", &format!("[app]\nname = \"Adder\"\n\n[sdlc]\n{sdlc}\n"));
        }
        home.commit();
        home
    }

    fn root(&self) -> PathBuf {
        self.0.join("project")
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.root().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.root().join(file)).unwrap()
    }

    fn remove(&self, file: &str) {
        fs::remove_file(self.root().join(file)).unwrap();
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"])
            .args(args)
            .current_dir(self.root())
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// Commits everything, and gives the commit.
    fn commit(&self) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "--quiet", "--allow-empty", "-m", "x"]);
        self.git(&["rev-parse", "HEAD"])
    }

    /// A story in `state`, with `more` lines and the criterion that has a test.
    fn story(&self, state: &str, more: &str) {
        self.write(STORY, &format!("title = \"It adds\"\nstate = \"{state}\"\n{more}{TESTED}"));
    }

    /// A result of STORY-0001/C1 on `commit`, made on another computer.
    fn result(&self, file: &str, state: &str, commit: &str, more: &str) {
        let shown = format!("receipt = \"{}\"\ntest_sha256 = \"{}\"\n", "a".repeat(64), "b".repeat(64));
        let more = if more.is_empty() { shown.as_str() } else { more };
        self.write(file, &format!("criterion = \"STORY-0001/C1\"\nstate = \"{state}\"\ncommit = \"{commit}\"\ntier = \"headless\"\nreason = \"seen\"\n{more}"));
    }

    fn judge(&self) -> Judgement {
        judge(&self.root(), &ReceiptStore::at(self.0.join("receipts"))).expect("records")
    }

    fn findings(&self) -> Vec<String> {
        self.judge().findings.into_iter().map(|found| format!("{}: {}", found.file, found.message)).collect()
    }

    /// Exactly one thing is wrong: in `file`, and `why` is in the message.
    #[track_caller]
    fn refuses(&self, file: &str, why: &str) {
        let found = self.findings();
        assert!(found.len() == 1 && found[0].starts_with(&format!("{file}: ")) && found[0].contains(why), "wanted {file}: {why}\n{found:#?}");
    }

    #[track_caller]
    fn accepts(&self) {
        assert_eq!(self.findings(), Vec::<String>::new());
    }

    /// Makes a key for `who`, and gives its line for the list of approvers.
    fn key(&self, who: &str) -> String {
        let key = self.0.join(who);
        let made = Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-C", who, "-f"]).arg(&key).status().unwrap();
        assert!(made.success());
        let public = fs::read_to_string(key.with_extension("pub")).unwrap();
        format!("{who} {}", public.split(' ').take(2).collect::<Vec<_>>().join(" ") + "\n")
    }

    /// Signs `file` with the key of `who`, for `what`.
    fn sign_for(&self, what: &str, file: &str, who: &str) {
        let path = self.root().join(file);
        let _ = fs::remove_file(self.root().join(format!("{file}.sig")));
        let out = Command::new("ssh-keygen").args(["-Y", "sign", "-n", what, "-f"]).arg(self.0.join(who)).arg(path).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }

    fn sign(&self, file: &str, who: &str) {
        self.sign_for("scion-approval", file, who);
    }

    /// An approval of the file `subject` as it is, by `who`. It is not signed yet.
    fn approval(&self, file: &str, subject: &str, who: &str) {
        let id = subject.rsplit('/').next().unwrap().trim_end_matches(".toml");
        let sha256 = scion_cli::go::sha256_hex(&fs::read(self.root().join(subject)).unwrap());
        self.write(file, &format!("decision = \"approve\"\napprover = \"{who}\"\nbecause = \"read it\"\n\n[[subjects]]\nid = \"{id}\"\nsha256 = \"{sha256}\"\n"));
    }

    fn scion(&self, args: &[&str]) -> Output {
        let real = PathBuf::from(std::env::var_os("HOME").unwrap());
        let keep = |name: &str, dir: &str| std::env::var_os(name).unwrap_or_else(|| real.join(dir).into());
        Command::new(env!("CARGO_BIN_EXE_scion"))
            .args(args)
            .current_dir(self.root())
            .env("CARGO_HOME", keep("CARGO_HOME", ".cargo"))
            .env("RUSTUP_HOME", keep("RUSTUP_HOME", ".rustup"))
            .env("CARGO_TARGET_DIR", self.0.join("target"))
            .env("HOME", &self.0)
            .output()
            .unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn said(line: &Line) -> &str {
    let (Line::Ran(said) | Line::NotRun(said) | Line::Nothing(said) | Line::Open(said)) = line;
    said
}

fn lines(report: &CheckReport) -> Vec<(&str, CheckOutcome, Option<Skip>, &str)> {
    let ours = report.receipt.checks.iter().filter(|check| check.name.starts_with("sdlc_"));
    ours.map(|check| (check.name, check.outcome, check.skip, check.detail.as_str())).collect()
}

#[test]
fn a_project_that_picks_nothing_hears_nothing_of_it() {
    let home = Home::new("");
    assert!(judge(&home.root(), &ReceiptStore::at(home.0.join("receipts"))).is_none());
    assert_eq!(lines(&run_check(&home.root(), false)), []);
    // Prose about the process is no record.
    home.write("docs/sdlc/README.md", "# How we work\n");
    assert_eq!(lines(&run_check(&home.root(), false)), []);
    // Nor when its settings cannot be read, until there is a record that they are about.
    fs::write(home.root().join("scion.toml"), [0xff, 0xfe]).unwrap();
    assert_eq!(lines(&run_check(&home.root(), false)), []);
    home.story("draft", "");
    home.refuses("scion.toml", "UTF-8");
    home.remove("scion.toml");
    // A record without the setting is held to nothing, and that has to be said.
    home.story("draft", "");
    home.refuses("scion.toml", "add `[sdlc]`");
    let report = run_check(&home.root(), false);
    assert!(!report.passed && lines(&report)[0].1 == CheckOutcome::Fail, "{:?}", lines(&report));
}

#[test]
fn the_setting_means_something_or_is_refused() {
    for (sdlc, why) in [
        (" ", "say how you work"),
        ("methodology = \"agil\"", "`agil` is not a methodology; there are waterfall, agile"),
        ("methodology = \"agile\"\nmethod = \"x\"", "no setting `method`"),
        ("methodology = \"agile\"\nrequire = [\"story\", \"tests\"]", "require is a list of some of"),
        ("methodology = \"agile\"\nrequire = []", "require is a list of some of"),
        ("methodology = \"agile\"\nwip = \"many\"", "`wip = 3`"),
        ("methodology = \"agile\"\nschema = 2", "version 1 only"),
        ("methodology = \"kanban\"", "say how many stories"),
        ("methodology = \"devops\"", "say how many stories"),
    ] {
        Home::new(sdlc).refuses("scion.toml", why);
    }
    for methodology in Methodology::ALL {
        let home = Home::new(&format!("methodology = \"{}\"\nwip = 3", methodology.name()));
        home.accepts();
        let judged = home.judge();
        assert!(matches!(&judged.records, Line::Nothing(said) if said.contains("no record yet")), "{judged:?}");
        assert!(matches!(judged.approvals, Line::Nothing(_)), "{judged:?}");
    }
}

/// What one story costs in the smallest project: one file, and nothing about approvals or results.
#[test]
fn a_small_app_has_one_file_for_a_story() {
    let home = Home::new("methodology = \"agile\"\nrequire = [\"story\"]");
    home.story("done", "");
    home.accepts();
    let report = run_check(&home.root(), false);
    let lines = lines(&report);
    assert_eq!((lines[0].0, lines[0].1), ("sdlc_records", CheckOutcome::Pass), "{lines:?}");
    // It passes, and does not claim that the test ran.
    assert_eq!(
        lines[0].3,
        "agile: 1 story, 1 criterion (0 passed, 0 failed, 0 unsupported, 1 not executed, 0 blocked, 0 inconclusive)"
    );
    assert_eq!((lines[1].0, lines[1].2), ("sdlc_approvals", Some(Skip::NothingToCheck)), "{lines:?}");
    home.write(STORY, "title = \"It adds\"\nstate = \"done\"\n\n[[criteria]]\nid = \"C1\"\ntext = \"x\"\n");
    home.refuses(STORY, "nothing shows STORY-0001/C1");
}

#[test]
fn a_record_that_is_not_understood_is_not_passed_over() {
    let home = Home::new("methodology = \"agile\"");
    let title = "title = \"It adds\"\n";
    for (text, why) in [
        ("title = It adds\nstate = \"draft\"\n".to_string(), "line 1: `title` needs a value"),
        ("state = \"draft\"\n".to_string(), "needs `title = ...`"),
        (format!("{title}state = \"open\"\n"), "`open` is not a state of a story; there are draft, ready"),
        (format!("{title}state = \"draft\"\nestimate = 3\n"), "has no key `estimate`"),
        (format!("{title}state = \"draft\"\n[[tests]]\n"), "a story has no [[tests]]"),
        (format!("{title}state = \"accepted\"\n"), "`accepted` is not written, it is signed"),
        (format!("{title}state = \"draft\"\n{TESTED}{TESTED}"), "criterion `C1`"),
        (format!("{title}state = \"ready\"\n"), "`ready` needs a [[criteria]]"),
        (format!("{title}state = \"draft\"\n{}", TESTED.replace("\"lib::adds\"", "[\"lib::adds\"]")), "`test` is one text and not a list"),
        (format!("{title}state = \"draft\"\n{}", TESTED.replace("lib::adds", "")), "`test` is empty"),
        (format!("{title}state = \"dropped\"\n"), "`dropped` needs a `reason`"),
        (format!("{title}state = \"draft\"\nbody = \"docs/gone.md\"\n"), "no such file"),
        (format!("{title}state = \"draft\"\nrequirement = \"REQ-0009\"\n"), "there is no such record"),
        (format!("{title}state = \"draft\"\nrequirement = \"ADR-0001\"\n"), "not the id of a requirement"),
        (format!("{title}state = \"draft\"\n{}", TESTED.replace("adds", "subtracts")), "`lib::subtracts` does not exist"),
    ] {
        home.write(STORY, &text);
        home.refuses(STORY, why);
    }
    home.story("draft", "");
    home.accepts();
    for (file, why) in [
        ("docs/sdlc/stories/STORY-2.toml", "four digits"),
        ("docs/sdlc/stories/0002-add.toml", "four digits"),
        ("docs/sdlc/storys/STORY-0002.toml", "this belongs in docs/sdlc/stories/"),
        ("docs/sdlc/STORY-0002.toml", "this belongs in docs/sdlc/stories/"),
        ("docs/sdlc/stories/STORY-0002.json", "records are .toml files"),
    ] {
        home.write(file, "title = \"x\"\nstate = \"draft\"\n");
        home.refuses(file, why);
        home.remove(file);
    }
    // Evidence can be anything.
    home.write("docs/sdlc/evidence/report.json", "{}");
    home.accepts();
}

#[test]
fn done_needs_a_result_whatever_it_is() {
    let home = Home::new("methodology = \"agile\"");
    home.story("in-progress", "");
    home.accepts();
    home.story("done", "");
    home.refuses(STORY, "run `scion knowledge receipt STORY-0001/C1`");
    let commit = home.commit();
    for state in ["failed", "unsupported", "not-executed", "blocked", "inconclusive"] {
        home.result(RESULT, state, &commit, "");
        home.accepts();
        let judged = home.judge();
        let counted = format!("1 {}", state.replace('-', " "));
        assert!(said(&judged.records).contains("0 passed") && said(&judged.records).contains(&counted), "{judged:?}");
        home.write(RESULT, &home.read(RESULT).replace("reason = \"seen\"\n", ""));
        home.refuses(RESULT, "needs a `reason`");
    }
    home.result(RESULT, "green", &commit, "");
    home.refuses(RESULT, "`green` is not a state");
}

#[test]
fn passed_is_refused_without_what_is_behind_it() {
    let home = Home::new("methodology = \"agile\"");
    home.story("done", "");
    let commit = home.commit();
    home.result(RESULT, "passed", &commit, "");
    home.accepts();
    // A receipt of another computer proves nothing here, and the line says so.
    assert!(said(&home.judge().records).contains("1 passed") && said(&home.judge().records).contains("another computer"));
    home.result(RESULT, "passed", &commit, "command = \"cargo test\"\n");
    home.refuses(RESULT, "nothing shows that `lib::adds` ran");
    home.result(RESULT, "passed", "HEAD", "");
    home.refuses(RESULT, "whole id of a commit");
    // Another commit for the same source, as after a rebase: no false claim, and no pass either.
    home.result(RESULT, "passed", &"0".repeat(40), "");
    home.accepts();
    assert!(said(&home.judge().records).contains("0 passed") && said(&home.judge().records).contains("1 not executed"));

    // Two runs that disagree on one commit are neither.
    home.result(RESULT, "failed", &commit, "");
    let second = "docs/sdlc/acceptance/ACC-0002.toml";
    home.result(second, "passed", &commit, "");
    home.refuses(second, "passed and failed on the same commit");
    assert!(said(&home.judge().records).contains("0 passed") && said(&home.judge().records).contains("1 inconclusive"));
    let third = "docs/sdlc/acceptance/ACC-0003.toml";
    home.result(third, "inconclusive", &commit, "");
    home.accepts();
    home.write("src/lib.rs", &home.read("src/lib.rs").replace("fn adds", "// the fix\n    fn adds"));
    let fixed = home.commit();
    home.result(third, "passed", &fixed, "");
    home.accepts();
    assert!(said(&home.judge().records).contains("1 passed"));
}

#[test]
fn a_result_is_for_the_source_it_was_made_on() {
    let home = Home::new("methodology = \"agile\"");
    home.story("done", "");
    let commit = home.commit();
    home.result(RESULT, "passed", &commit, "");
    home.commit();
    assert!(!said(&home.judge().records).contains("earlier source"), "only a record was added");
    home.write("src/more.rs", "");
    home.commit();
    home.accepts();
    assert!(said(&home.judge().records).contains("1 passed on an earlier source"), "{:?}", home.judge().records);

    // Where Git has not all of it, nobody can say.
    let clone = home.0.join("clone");
    let from = format!("file://{}", home.root().display());
    home.git(&["clone", "--quiet", "--depth=1", &from, clone.to_str().unwrap()]);
    let judged = judge(&clone, &ReceiptStore::at(home.0.join("receipts"))).unwrap();
    assert!(matches!(&judged.records, Line::NotRun(why) if why.contains("--unshallow")), "{judged:?}");
    assert_ne!(run_check(&clone, false).status, GateStatus::Pass);
}

/// One route of three is not "every route".
#[test]
fn a_part_does_not_pass_for_the_whole_nor_one_device_for_another() {
    let home = Home::new("methodology = \"agile\"");
    let criterion = |more: &str| {
        home.write(STORY, &format!("title = \"x\"\nstate = \"done\"\n\n[[criteria]]\nid = \"C1\"\ntext = \"Every route\"\n{more}"));
    };
    criterion("scope = \"route\"\nof = 3\n");
    let commit = home.commit();
    home.result(RESULT, "passed", &commit, "covered = [\"home\"]\n");
    home.refuses(RESULT, "about 3 of `route`, and `covered` lists 1");
    home.result(RESULT, "passed", &commit, "covered = [\"home\", \"home\", \"lock\"]\n");
    home.refuses(RESULT, "`covered` lists 2");
    home.result(RESULT, "passed", &commit, "covered = [\"home\", \"cards\", \"lock\"]\n");
    home.accepts();
    criterion("tier = \"phone\"\n");
    home.refuses(RESULT, "asks for `phone`, and this was seen on `headless`");
    criterion("tier = \"compiled\"\n");
    home.accepts();
    home.write(RESULT, &home.read(RESULT).replace("reason = \"seen\"\n", ""));
    home.refuses(RESULT, "nobody can tell why this passed");
}

/// `scion verify --screen` did nothing for twenty days, and its test was green.
#[test]
fn a_value_that_would_be_the_same_without_it_shows_nothing() {
    let home = Home::new("methodology = \"agile\"");
    let story = |pointers: &str| {
        home.write(STORY, &format!(
            "title = \"x\"\nstate = \"done\"\n\n[[criteria]]\nid = \"C1\"\ntext = \"It audits that screen\"\nobserve = {pointers}\ncontrol = \"without --screen\"\n"
        ));
    };
    story("\"/nodes\"");
    let commit = home.commit();
    let reports = |subject: &str, control: &str| {
        let mut evidence = String::from("command = \"scion verify --screen checkout\"\n");
        for (role, text) in [("subject", subject), ("control", control)] {
            let path = format!("docs/sdlc/evidence/{role}.json");
            home.write(&path, text);
            let sha256 = scion_cli::go::sha256_hex(text.as_bytes());
            evidence += &format!("\n[[evidence]]\npath = \"{path}\"\nsha256 = \"{sha256}\"\nrole = \"{role}\"\n");
        }
        home.result(RESULT, "passed", &commit, &evidence);
    };
    let (checkout, launch) = ("{\"nodes\": 113, \"booted\": \"checkout\"}", "{\"nodes\": 77}");
    reports(checkout, launch);
    home.accepts();
    reports("{\"nodes\": 77, \"booted\": \"checkout\"}", launch);
    home.refuses(RESULT, "with and without it, so this shows nothing");
    // The name it was given comes back. That is an echo.
    story("[\"/nodes\", \"/booted\"]");
    home.refuses(RESULT, "only the word `checkout` of the command again");
    reports(checkout, launch);
    home.accepts();
    home.write("docs/sdlc/evidence/subject.json", "{\"nodes\": 114}");
    home.refuses(RESULT, "is not the file that was recorded");
}

#[test]
fn a_sprint_a_limit_and_a_phase_hold() {
    let iteration = |home: &Home, number: usize, state: &str, more: &str| {
        let text = format!("title = \"x\"\nstate = \"{state}\"\norder = {number}\n{more}");
        home.write(&format!("docs/sdlc/iterations/ITER-000{number}.toml"), &text);
    };
    let home = Home::new("methodology = \"scrum\"");
    let first = "docs/sdlc/iterations/ITER-0001.toml";
    iteration(&home, 1, "open", "");
    home.story("in-progress", "");
    home.refuses(STORY, "add `iteration = \"ITER-0001\"`");
    home.story("in-progress", "iteration = \"ITER-0001\"\n");
    home.accepts();
    iteration(&home, 2, "open", "");
    home.refuses(first, "one sprint is open at a time");
    iteration(&home, 1, "closed", "");
    iteration(&home, 2, "planned", "");
    home.story("ready", "iteration = \"ITER-0001\"\n");
    home.refuses(first, "STORY-0001 in it is not done");
    iteration(&home, 1, "closed", "\n[[returned]]\nstory = \"STORY-0001\"\nreason = \"too large\"\n");
    home.accepts();
    home.story("in-progress", "iteration = \"ITER-0001\"\n");
    home.refuses(STORY, "its sprint is not open");

    let home = Home::new("methodology = \"kanban\"\nwip = 1");
    home.story("in-progress", "");
    home.accepts();
    home.write("docs/sdlc/stories/STORY-0002.toml", &home.read(STORY));
    home.refuses(STORY, "2 stories are in progress and `wip` allows 1");

    let home = Home::new("methodology = \"waterfall\"\nrequire = [\"story\", \"iteration\"]");
    iteration(&home, 1, "open", "");
    iteration(&home, 2, "open", "");
    home.story("in-progress", "iteration = \"ITER-0002\"\n");
    home.refuses(STORY, "ITER-0001 before its phase is not closed");
    iteration(&home, 1, "closed", "");
    home.accepts();
    // Nobody signed it. Here that is said, and with `approval` in the list it is held against the work.
    assert!(matches!(&home.judge().approvals, Line::Open(said) if said.contains("1 open: ITER-0001; nothing is signed")), "{:?}", home.judge());
    home.write("scion.toml", "[sdlc]\nmethodology = \"waterfall\"\nrequire = [\"story\", \"iteration\", \"approval\"]\n");
    home.refuses(STORY, "ITER-0001 before its phase is not approved");
}

#[test]
fn a_candidate_is_a_commit_that_passed() {
    let home = Home::new("methodology = \"agile\"");
    home.story("done", "");
    let green = home.commit();
    home.result(RESULT, "passed", &green, "");
    let release = "docs/sdlc/releases/REL-0001.toml";
    let candidate = |commit: &str| {
        home.write(release, &format!(
            "version = \"1.0\"\nstate = \"candidate\"\ncandidate = \"{commit}\"\nscope = [\"STORY-0001\"]\ngates = [\"STORY-0001/C1\"]\nrollback = \"0.9\"\n"
        ));
    };
    // The commit that only adds the record is the same source.
    candidate(&home.commit());
    home.accepts();
    assert!(matches!(&home.judge().approvals, Line::Open(said) if said.contains("REL-0001")));
    home.write("src/more.rs", "");
    candidate(&home.commit());
    home.refuses(release, &format!("STORY-0001/C1 is not executed at the candidate {}, and it last passed at {}", &home.git(&["rev-parse", "HEAD"])[..12], &green[..12]));
    candidate(&"0".repeat(40));
    home.refuses(release, "this history has no commit");
    home.write(release, "version = \"1.0\"\nstate = \"candidate\"\ncandidate = \"x\"\nscope = [\"STORY-0001\"]\n");
    assert!(home.findings().iter().any(|found| found.contains("a candidate needs `rollback = ...`")));
    home.write(release, "version = \"1.0\"\nstate = \"approved\"\n");
    home.refuses(release, "not written, it is signed");
}

#[test]
fn a_signature_counts_when_a_listed_person_made_it_for_this_text() {
    let home = Home::new("methodology = \"hybrid\"\nrequire = [\"requirement\", \"story\", \"approval\"]");
    let (owner, other) = (home.key("owner"), home.key("other"));
    home.write(REQUIREMENT, "title = \"It adds\"\n");
    home.story("ready", "requirement = \"REQ-0001\"\n");
    home.accepts();
    home.story("in-progress", "");
    home.refuses(STORY, "add `requirement = \"REQ-0001\"`");
    home.story("in-progress", "requirement = \"REQ-0001\"\n");
    home.refuses(STORY, "REQ-0001 is not approved");
    home.approval(APPROVAL, REQUIREMENT, "owner");
    home.refuses(STORY, "REQ-0001 is not approved");
    assert!(matches!(&home.judge().approvals, Line::Open(said) if said.contains("APR-0001 (waits for owner)")));
    home.sign(APPROVAL, "owner");
    assert!(home.findings().iter().any(|found| found.contains("there is no docs/sdlc/approvers")), "{:?}", home.findings());
    home.write(APPROVERS, &owner);
    home.accepts();
    assert_eq!(home.judge().approvals, Line::Ran("1 approval verified; 1 approver: work and approval are not separated".to_string()));

    let is_refused = |why: &str| {
        let found = home.findings();
        assert!(found.iter().any(|f| f.starts_with(APPROVAL) && f.contains("the signature is not one of")), "{why}: {found:?}");
        assert!(found.iter().any(|f| f.starts_with(STORY) && f.contains("not approved")), "{why}: {found:?}");
    };
    let (signed, signature) = (home.read(APPROVAL), home.read(&format!("{APPROVAL}.sig")));
    home.write(APPROVAL, &signed.replace("read it", "read all of it"));
    is_refused("the approval was edited");
    home.write(APPROVAL, &signed.replace('\n', "\r\n"));
    is_refused("its line ends were changed");
    home.write(APPROVAL, &signed);
    home.sign(APPROVAL, "other");
    is_refused("somebody who is not in the list");
    home.sign_for("git", APPROVAL, "owner");
    is_refused("a signature for something else");
    home.write(&format!("{APPROVAL}.sig"), "");
    is_refused("an empty signature");
    home.write(APPROVERS, &format!("{owner}{other}"));
    home.sign(APPROVAL, "other");
    is_refused("a listed person, and not the one it names");
    home.write(&format!("{APPROVAL}.sig"), &signature);
    home.accepts();
    assert_eq!(said(&home.judge().approvals), "1 approval verified");

    // Nobody approves their own work where there is a second person.
    home.write(REQUIREMENT, "title = \"It adds\"\nowner = \"owner\"\n");
    home.approval(APPROVAL, REQUIREMENT, "owner");
    home.sign(APPROVAL, "owner");
    home.refuses(APPROVAL, "is the work of its approver");
    home.approval(APPROVAL, REQUIREMENT, "other");
    home.sign(APPROVAL, "other");
    home.accepts();

    // An edit after the signature takes it away.
    home.write(REQUIREMENT, "title = \"It adds and subtracts\"\nowner = \"owner\"\n");
    let found = home.findings();
    assert!(found.iter().any(|f| f.starts_with(REQUIREMENT) && f.contains("changed after APR-0001 was signed")), "{found:?}");
    assert!(found.iter().any(|f| f.starts_with(STORY)), "{found:?}");
    let second = "docs/sdlc/approvals/APR-0002.toml";
    home.approval(second, REQUIREMENT, "other");
    home.sign(second, "other");
    home.accepts();
    // And a person can take it back.
    let third = "docs/sdlc/approvals/APR-0003.toml";
    home.approval(third, REQUIREMENT, "other");
    home.write(third, &home.read(third).replace("\"approve\"", "\"reject\""));
    home.sign(third, "other");
    home.refuses(STORY, "REQ-0001 is not approved");
}

/// Whoever can write to the repository can add a key to the list. Approving with it takes more.
#[test]
fn a_key_is_added_by_somebody_who_was_there_before() {
    let home = Home::new("methodology = \"hybrid\"\nrequire = [\"story\"]");
    let (owner, intruder) = (home.key("owner"), home.key("intruder"));
    home.write(APPROVERS, &owner);
    home.accepts();
    home.commit();
    home.write(APPROVERS, &format!("{owner}{intruder}"));
    home.refuses(APPROVERS, "nobody who was in it before has signed that");
    home.approval(APPROVAL, APPROVERS, "intruder");
    home.sign(APPROVAL, "intruder");
    home.refuses(APPROVERS, "nobody who was in it before has signed that");
    home.commit();
    home.refuses(APPROVERS, "nobody who was in it before has signed that");
    // Nor by taking the list away first.
    home.remove(APPROVERS);
    home.commit();
    home.write(APPROVERS, &intruder);
    home.commit();
    assert!(home.findings().iter().any(|found| found.starts_with(APPROVERS)), "{:?}", home.findings());

    home.write(APPROVERS, &format!("{owner}{intruder}"));
    home.approval(APPROVAL, APPROVERS, "owner");
    home.sign(APPROVAL, "owner");
    home.git(&["reset", "--quiet", "--soft", "HEAD~3"]);
    home.commit();
    home.accepts();
}

#[test]
fn what_was_approved_and_the_tests_of_it_do_not_change_without_a_word() {
    let home = Home::new("methodology = \"hybrid\"\nrequire = [\"story\", \"change\"]");
    home.write(APPROVERS, &home.key("owner"));
    home.write(REQUIREMENT, "title = \"It adds\"\n");
    home.approval(APPROVAL, REQUIREMENT, "owner");
    home.sign(APPROVAL, "owner");
    home.accepts();
    home.write(REQUIREMENT, "title = \"It adds two numbers\"\n");
    let second = "docs/sdlc/approvals/APR-0002.toml";
    home.approval(second, REQUIREMENT, "owner");
    home.sign(second, "owner");
    home.refuses(REQUIREMENT, "say why in docs/sdlc/changes, with `affects = [\"REQ-0001\"]`");
    let change = "title = \"Two\"\nwhy = \"Three was never asked for\"\naffects = [\"REQ-0001\"]\n";
    home.write(CHANGE, change);
    home.accepts();
    assert!(matches!(&home.judge().approvals, Line::Open(said) if said.contains("CHG-0001")));
    home.write(CHANGE, &format!("{change}state = \"approved\"\n"));
    home.refuses(CHANGE, "not written, it is signed");
}

#[test]
fn moving_to_another_way_of_working_loses_nothing() {
    let home = Home::new("methodology = \"agile\"\nrequire = [\"story\"]");
    home.story("done", "");
    home.accepts();
    home.write("scion.toml", "[sdlc]\nmethodology = \"hybrid\"\nrequire = [\"requirement\", \"story\", \"acceptance\", \"change\"]\n");
    assert_eq!(home.findings().len(), 2, "{:?}", home.findings());
    // The stories that were done before are listed by name, so that this is no general excuse.
    home.write(CHANGE, "title = \"Hybrid from now on\"\nwhy = \"Two teams\"\naffects = [\"sdlc\", \"STORY-0001\"]\n");
    home.accepts();
    home.write("docs/sdlc/stories/STORY-0002.toml", &home.read(STORY));
    assert_eq!(home.findings().len(), 2, "{:?}", home.findings());
}

/// The whole way once, with the command: the test runs, the record is written by the machine, and it holds.
#[test]
fn a_result_is_written_by_the_run_that_it_is_of() {
    let home = Home::new("methodology = \"hybrid\"\nrequire = [\"story\", \"acceptance\", \"change\"]");
    let store = ReceiptStore::at(home.0.join(".scion/receipts"));
    let findings = || judge(&home.root(), &store).unwrap().findings.into_iter().map(|found| found.message).collect::<Vec<_>>();
    home.story("done", "");
    let run = || home.scion(&["knowledge", "receipt", "STORY-0001/C1"]);
    let out = run();
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("commit first"), "{out:?}");
    assert!(!home.root().join(RESULT).exists());

    // What was not built is no result of the test, and whoever asked is told what Cargo said.
    home.commit();
    let out = run();
    let why = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(!out.status.success() && why.contains("`lib::adds` was not built") && why.contains("--locked"), "{why}");
    assert!(!home.root().join(RESULT).exists());
    home.write(".gitignore", "/target\n");
    home.write("Cargo.lock", "version = 4\n\n[[package]]\nname = \"adder\"\nversion = \"0.1.0\"\n");

    let commit = home.commit();
    let out = run();
    assert!(out.status.success() && String::from_utf8_lossy(&out.stderr).contains(RESULT), "{out:?}");
    let written = home.read(RESULT);
    assert!(written.contains("state = \"passed\"") && written.contains(&commit), "{written}");
    assert_eq!(findings(), Vec::<String>::new());
    let judged = judge(&home.root(), &store).unwrap();
    assert!(said(&judged.records).contains("1 passed") && !said(&judged.records).contains("another computer"), "{judged:?}");

    // The receipt is of that commit, and of no other.
    let next = home.commit();
    home.write(RESULT, &written.replace(&commit, &next));
    assert!(findings()[0].contains("the receipt is not of a pass of `lib::adds` on that commit"), "{:?}", findings());
    home.write(RESULT, &written);

    // The test asserts less now. A new pass does not make that good, a change record does.
    home.write("src/lib.rs", &home.read("src/lib.rs").replace("assert_eq!(1 + 1, 2);", ""));
    let found = findings();
    assert!(found.len() == 1 && found[0].contains("was changed after it was accepted"), "{found:?}");
    home.commit();
    assert!(run().status.success());
    assert_eq!(findings().len(), 1, "{:?}", findings());
    let now = found[0].split("now = \"").nth(1).unwrap().split('"').next().unwrap();
    home.write(CHANGE, &format!(
        "title = \"x\"\nwhy = \"y\"\naffects = [\"STORY-0001\"]\n\n[[tests]]\ntest = \"lib::adds\"\nnow = \"{now}\"\nlost = [\"that one and one is two\"]\n"
    ));
    assert_eq!(findings(), Vec::<String>::new());

    // A test that fails is recorded as that, and a later pass on the same commit is no pass.
    home.write("src/lib.rs", &home.read("src/lib.rs").replace("fn adds() {", "fn adds() {\n        assert!(std::env::var_os(\"ADDS\").is_some());"));
    home.commit();
    assert!(!run().status.success());
    let third = home.read("docs/sdlc/acceptance/ACC-0003.toml");
    assert!(third.contains("state = \"failed\"") && third.contains("reason = "), "{third}");
    assert!(!home.scion(&["knowledge", "receipt", "STORY-0009"]).status.success());
}

/// How a project works is nothing its app has in it, and no reason to build or sign a shell again.
#[test]
fn nothing_of_it_is_in_the_shell_of_an_app() {
    let digest = |toml: &str| {
        let mut inputs = scion_cli::fingerprint::FingerprintInputs::default();
        inputs.add_settings(&scion_cli::scion_toml::ScionToml::parse(toml));
        inputs.digest()
    };
    let app = "[app]\nname = \"Adder\"\n";
    assert_eq!(digest(app), digest(&format!("{app}[sdlc]\nmethodology = \"hybrid\"\nrequire = [\"story\"]\nwip = 3\n")));
    assert_ne!(digest(app), digest(&format!("{app}[sdk]\nenabled = [\"haptics\"]\n")));
}

#[test]
fn a_tool_that_edits_files_does_not_write_an_approval() {
    let home = Home::new("methodology = \"hybrid\"");
    let workspace = scion_cli::workspace::Workspace::open(&home.root(), false).unwrap();
    let add = |file: &str| workspace.patch_apply(&format!("--- /dev/null\n+++ b/{file}\n@@ -0,0 +1,1 @@\n+title = \"x\"\n"));
    for file in [APPROVAL, APPROVERS, "docs/sdlc/approvals/APR-0001.toml.sig", "docs/SDLC/Approvers", "app/docs/sdlc/approvers"] {
        let refused = add(file);
        assert!(refused.as_ref().is_err_and(|why| why.contains("a person writes it")), "{file}: {refused:?}");
    }
    let story = add(STORY);
    assert!(story.is_ok() && home.root().join(STORY).exists(), "{story:?}");
}
