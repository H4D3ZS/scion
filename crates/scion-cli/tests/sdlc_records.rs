//! The records in `docs/sdlc/`: every rule refuses a planted fault and lets its nearest neighbour through. Who may approve and
//! what somebody has approved is attacked in `sdlc_approvals.rs`.

mod sdlc_project;

use std::fs;

use scion_cli::check::{CheckOutcome, CheckReport, Skip, run_check};
use scion_cli::receipts::ReceiptStore;
use scion_cli::sdlc::{Line, Methodology, judge};
use sdlc_project::{Home, REQUIREMENT, STORY, TESTED, said};

fn lines(report: &CheckReport) -> Vec<(&str, CheckOutcome, Option<Skip>, &str)> {
    let ours = report.receipt.checks.iter().filter(|check| check.name.starts_with("sdlc_"));
    ours.map(|check| (check.name, check.outcome, check.skip, check.detail.as_str())).collect()
}

#[test]
fn a_project_that_picks_nothing_hears_nothing_of_it() {
    let home = Home::new("");
    let hears = |home: &Home| lines(&run_check(&home.root(), false)).len();
    assert!(judge(&home.root(), &home.store()).is_none());
    // Nor of a directory that happens to have that name, nor when its settings cannot be read.
    home.write("docs/sdlc/README.md", "# How we work\n");
    home.write("docs/sdlc/diagram.json", "{}");
    home.write("docs/sdlc/notes.toml", "a = 1\n");
    assert_eq!(hears(&home), 0);
    fs::write(home.root().join("scion.toml"), [0xff, 0xfe]).unwrap();
    assert_eq!(hears(&home), 0);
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
        ("methodology = \"agile\"\nrequire = [\"story\"]", "no setting `require`"),
        ("methodology = \"agile\"\nsigned = [\"release\", \"tests\"]", "signed is a list of some of"),
        ("methodology = \"agile\"\nsigned = \"release\"", "signed is a list of some of"),
        ("methodology = \"agile\"\nwip = \"many\"", "`wip = 3`"),
        ("methodology = \"kanban\"", "say how many stories"),
        ("methodology = \"devops\"", "say how many stories"),
    ] {
        Home::new(sdlc).refuses("scion.toml", why);
    }
    for methodology in Methodology::ALL {
        let home = Home::new(&format!("methodology = \"{}\"\nwip = 3\nsigned = []", methodology.name()));
        home.accepts();
        let judged = home.judge();
        assert!(matches!(&judged.records, Line::Nothing(said) if said.ends_with("Next: write docs/sdlc/stories/STORY-0001.toml")), "{judged:?}");
        assert!(matches!(judged.approvals, Line::Nothing(_)) && judged.release.is_none(), "{judged:?}");
    }
}

#[test]
fn a_record_that_is_not_understood_is_not_passed_over() {
    let home = Home::new("methodology = \"agile\"");
    let title = "title = \"It adds\"\n";
    let draft = format!("{title}state = \"draft\"\n");
    for (text, why) in [
        ("title = It adds\nstate = \"draft\"\n".to_string(), "line 1: `title` needs a value"),
        ("state = \"draft\"\n".to_string(), "needs `title = ...`"),
        (format!("{title}state = \"open\"\n"), "`open` is not a state of a story; there are draft, ready"),
        (format!("{title}state = \"accepted\"\n"), "`accepted` is not written, it is signed"),
        (format!("{draft}estimate = 3\n"), "has no key `estimate`"),
        (format!("{draft}[[tests]]\n"), "a story has no [[tests]]"),
        (format!("{draft}{TESTED}{TESTED}"), "criterion `C1`"),
        (format!("{draft}{}", TESTED.replace("\"lib::adds\"", "[\"lib::adds\"]")), "`test` is one text and not a list"),
        (format!("{draft}{}", TESTED.replace("lib::adds", "")), "`test` is empty"),
        (format!("{draft}{}", TESTED.replace("lib::", "main::")), "`adds` exists, but in src/lib.rs"),
        (format!("{draft}{}seen = \"x\"\nblocked = \"y\"\n", TESTED.replace("test = \"lib::adds\"\n", "")), "it was `seen`, or it is `blocked`"),
        (format!("{title}state = \"ready\"\n"), "`ready` needs a [[criteria]]"),
        (format!("{title}state = \"dropped\"\n"), "`dropped` needs a `reason`"),
        (format!("{draft}requirement = \"REQ-0009\"\n"), "there is no such record"),
        (format!("{draft}requirement = \"STORY-0001\"\n"), "not the id of a requirement"),
    ] {
        home.write(STORY, &text);
        home.refuses(STORY, why);
    }
    home.story("draft", "");
    home.accepts();
    for (file, why) in [
        ("docs/sdlc/stories/STORY-2.toml", "four digits"),
        ("docs/sdlc/storys/STORY-0002.toml", "this belongs in docs/sdlc/stories/"),
        ("docs/sdlc/STORY-0002.toml", "this belongs in docs/sdlc/stories/"),
    ] {
        home.write(file, "title = \"x\"\nstate = \"draft\"\n");
        home.refuses(file, why);
        home.remove(file);
    }
}

/// What the first version had and somebody could make a claim with: a record that replaces itself, a result written by hand, a
/// text beside the record, an excuse for a story, a waiver. None of it is read as anything now, and each is refused by name.
#[test]
fn what_could_be_claimed_by_hand_is_no_longer_a_record() {
    let home = Home::new("methodology = \"agile\"");
    for line in ["supersedes = [\"STORY-0001\"]", "body = \"docs/spec.md\"", "accepted = \"yes\"", "exempt = \"true\""] {
        home.story("done", &format!("{line}\n"));
        home.refuses(STORY, "has no key");
    }
    for key in ["observe = \"/nodes\"", "control = \"without\"", "of = 26", "of_from = \"lib::adds\"", "tier = \"phone\"", "receipt = \"aa\""] {
        home.write(STORY, &format!("title = \"x\"\nstate = \"draft\"\n{TESTED}{key}\n"));
        home.refuses(STORY, "criterion C1: has no key");
    }
    home.story("draft", "");
    for (file, text) in [
        ("docs/sdlc/acceptance/ACC-0001.toml", "criterion = \"STORY-0001/C1\"\nstate = \"passed\"\n"),
        ("docs/sdlc/changes/CHG-0001.toml", "affects = [\"sdlc\", \"STORY-0001\"]\n"),
        ("docs/sdlc/decisions/ADR-0001.toml", "title = \"x\"\n"),
    ] {
        home.write(file, text);
        home.refuses(file, "this is no record: there are");
        home.remove(file);
    }
    home.write("docs/sdlc/approvals/APR-0001.toml", "waives = [\"STORY-0001/C1\"]\nbecause = \"x\"\nexpires = \"2999-01-31\"\n");
    home.refuses("docs/sdlc/approvals/APR-0001.toml", "written by `scion knowledge approval` and not by hand");
}

/// A story can say which test it wants before somebody writes it. It cannot be done with one that is not there.
#[test]
fn a_test_that_is_not_written_yet_is_work_and_not_a_fault() {
    let home = Home::new("methodology = \"agile\"");
    let wants = |state: &str| home.write(STORY, &format!("title = \"x\"\nstate = \"{state}\"\n{}", TESTED.replace("adds", "subtracts")));
    wants("in-progress");
    home.accepts();
    assert!(home.next().starts_with("write the test `lib::subtracts` that STORY-0001/C1 names"), "{}", home.next());
    wants("done");
    home.refuses(STORY, "`lib::subtracts` does not exist");
    home.write(STORY, "title = \"x\"\nstate = \"done\"\n\n[[criteria]]\nid = \"C1\"\ntext = \"y\"\n");
    home.refuses(STORY, "nothing shows C1");
}

/// The whole way once with the real harness: a pass is of one criterion in its words, one test and one source.
#[test]
fn a_pass_is_of_these_words_this_test_and_this_source() {
    let home = Home::new("methodology = \"agile\"");
    home.story("in-progress", "");
    let states = |state: &str| {
        let judged = home.judge();
        assert!(said(&judged.records).contains(&format!("1 {state}")), "wanted {state}: {judged:#?}");
    };
    states("not executed");
    assert_eq!(home.next(), "run the test of STORY-0001/C1: `scion knowledge receipt STORY-0001/C1`");
    // Nobody has to commit first.
    home.write("src/more.rs", "");
    let (ok, out) = home.receipt("STORY-0001/C1");
    assert!(ok && out.contains("STORY-0001/C1  lib::adds  passed"), "{out}");
    states("passed");
    assert!(home.next().starts_with("set `state = \"done\"`"), "{}", home.next());
    home.story("done", "");
    home.accepts();
    // The same files are the same source, committed or not, and whatever was written into the records.
    home.commit();
    states("passed");
    home.git(&["commit", "--quiet", "--amend", "-m", "squashed"]);
    states("passed");

    // Other words are another criterion.
    let story = home.read(STORY);
    home.write(STORY, &story.replace("One and one is two", "Works offline, in all 40 languages, on a phone"));
    states("not executed");
    home.write(STORY, &story);
    states("passed");
    // A change of the source ends it, before anybody commits it.
    let source = home.read("src/lib.rs");
    home.write("src/lib.rs", &source.replace("assert_eq!(1 + 1, 2);", "panic!();"));
    states("not executed");
    assert!(!home.receipt("STORY-0001").0);
    states("failed");
    home.refuses(STORY, "C1 failed on this source");
    home.write("src/lib.rs", &source);
    states("passed");
    home.accepts();

    // Nor has another project with a story of the same words, which keeps its receipts in the same place.
    let other = Home::new("methodology = \"agile\"");
    other.write("src/other.rs", "");
    other.story("in-progress", "");
    let beside = judge(&other.root(), &home.store()).unwrap();
    assert!(said(&beside.records).contains("0 passed"), "{beside:?}");
    // Another computer has not run it, whatever this one says.
    let elsewhere = judge(&home.root(), &ReceiptStore::at(home.0.join("elsewhere"))).unwrap();
    assert!(said(&elsewhere.records).contains("0 passed") && said(&elsewhere.records).contains("1 not executed"), "{elsewhere:?}");
    // A receipt that somebody wrote is none.
    let receipts = home.0.join(".scion/receipts");
    for file in fs::read_dir(&receipts).unwrap().flatten().map(|file| file.path()).filter(|file| file.extension().is_some_and(|x| x == "json")) {
        let text = fs::read_to_string(&file).unwrap().replace("\"passed\": 1", "\"passed\": 2");
        fs::write(file, text).unwrap();
    }
    states("not executed");
}

#[test]
fn two_runs_that_disagree_settle_nothing() {
    let home = Home::new("methodology = \"agile\"");
    home.write("src/lib.rs", "#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert!(std::env::var_os(\"ADDS\").is_some());\n    }\n}\n");
    home.story("in-progress", "");
    assert!(!home.receipt("STORY-0001").0);
    let (ok, out) = home.receipt_with("STORY-0001", &[("ADDS", "1")]);
    assert!(!ok && out.contains("inconclusive: it passed and it failed on this source"), "{out}");
    assert!(said(&home.judge().records).contains("1 inconclusive"), "{:?}", home.judge());
    home.story("done", "");
    home.refuses(STORY, "C1 inconclusive on this source");
}

/// The criterion names a test that is not compiled here, and another module has one of that name.
#[test]
fn the_pass_of_a_namesake_is_not_the_pass_of_the_test() {
    let home = Home::new("methodology = \"agile\"");
    let module = |file: &str| home.write(file, "#[test]\nfn adds() {}\n");
    home.write("src/lib.rs", "#[cfg(target_os = \"android\")]\nmod cart;\n#[cfg(test)]\nmod prices;\n#[cfg(test)]\nmod shop;\n");
    ["src/cart.rs", "src/prices.rs", "src/shop/mod.rs", "src/shop/cart.rs"].into_iter().for_each(module);
    home.write("src/shop/mod.rs", "mod cart;\n");
    let names = |test: &str| home.write(STORY, &format!("title = \"x\"\nstate = \"in-progress\"\n{}", TESTED.replace("lib::adds", test)));
    names("src/cart.rs::adds");
    let (ok, out) = home.receipt("STORY-0001");
    assert!(!ok && out.contains("not executed: the harness left it out"), "{out}");
    names("prices::adds");
    let (ok, out) = home.receipt("STORY-0001");
    assert!(ok, "{out}");
    // Also when the namesake is the only one that ran.
    let is_left_out = |home: &Home, why: &str| {
        let (ok, out) = home.receipt("STORY-0001");
        assert!(!ok && out.contains("not executed: the harness left it out"), "{why}: {out}");
    };
    home.write("src/lib.rs", "#[cfg(target_os = \"android\")]\nmod cart;\n#[cfg(test)]\nmod prices;\n");
    names("src/cart.rs::adds");
    is_left_out(&home, "one namesake");
    // A test in the root of the crate counts beside a namesake, and not for it.
    let root = |cfg: &str| format!("#[cfg(test)]\nmod prices;\n#[cfg({cfg})]\nmod tests {{\n    #[test]\n    fn adds() {{}}\n}}\n");
    names("lib::adds");
    home.write("src/lib.rs", &root("test"));
    let (ok, out) = home.receipt("STORY-0001");
    assert!(ok, "{out}");
    home.write("src/lib.rs", &root("target_os = \"android\""));
    is_left_out(&home, "the one in the root is not compiled");
}

/// What a project builds against is a part of what was tested, wherever it is.
#[test]
fn a_package_beside_the_project_is_a_part_of_its_source() {
    let home = Home::new("methodology = \"agile\"");
    let beside = |dir: &str, text: &str| {
        fs::create_dir_all(home.0.join(dir).join("src")).unwrap();
        let name = dir.rsplit('/').next().unwrap();
        fs::write(home.0.join(dir).join("Cargo.toml"), format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n")).unwrap();
        fs::write(home.0.join(dir).join("src/lib.rs"), text).unwrap();
    };
    beside("two", "pub const TWO: i32 = 2;\n");
    home.git_in(&home.0.join("two"), &["init", "--quiet"]);
    let manifest = home.read("Cargo.toml");
    home.write("Cargo.toml", &manifest.replace("\n[workspace]", "\n[dependencies]\ntwo = { path = \"../two\" }\n\n[workspace]"));
    home.write("Cargo.lock", "version = 4\n\n[[package]]\nname = \"adder\"\nversion = \"0.1.0\"\ndependencies = [\n \"two\",\n]\n\n[[package]]\nname = \"two\"\nversion = \"0.1.0\"\n");
    home.write("src/lib.rs", "#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert_eq!(1 + 1, two::TWO);\n    }\n}\n");
    home.story("in-progress", "");
    let (ok, out) = home.receipt("STORY-0001");
    assert!(ok, "{out}");
    assert!(said(&home.judge().records).contains("1 passed"));
    beside("two", "pub const TWO: i32 = 3;\n");
    assert!(said(&home.judge().records).contains("0 passed"), "{:?}", home.judge().records);
    beside("two", "pub const TWO: i32 = 2;\n");
    assert!(said(&home.judge().records).contains("1 passed"));
    // Cargo can be told of it in its settings too.
    beside("three", "");
    home.git_in(&home.0.join("three"), &["init", "--quiet"]);
    home.write(".cargo/config.toml", "[env]\nTHREE = { value = \"../three\", relative = true }\n");
    let (ok, out) = home.receipt("STORY-0001");
    assert!(ok, "{out}");
    let passed = |home: &Home| said(&home.judge().records).contains("1 passed");
    assert!(passed(&home), "{:?}", home.judge().records);
    beside("three", "pub fn more() {}\n");
    assert!(!passed(&home), "a package that .cargo/config.toml names");
    beside("three", "");
    assert!(passed(&home));
    // Code beside the records is code.
    home.write("docs/sdlc/more.rs", "pub fn more() {}\n");
    assert!(said(&home.judge().records).contains("0 passed"), "{:?}", home.judge().records);
}

/// What was not built is no result, and whoever asked is told what Cargo said.
#[test]
fn a_test_that_was_not_built_or_is_ignored_was_not_executed() {
    let home = Home::new("methodology = \"agile\"");
    home.story("in-progress", "");
    let source = home.read("src/lib.rs");
    home.write("src/lib.rs", &source.replace("fn adds() {", "fn adds() {\n        nothing();"));
    let (ok, out) = home.receipt("STORY-0001");
    assert!(!ok && out.contains("not executed: it was not built") && out.contains("error[E0425]"), "{out}");
    home.write("src/lib.rs", &source.replace("#[test]", "#[test]\n    #[ignore]"));
    let (ok, out) = home.receipt("STORY-0001");
    assert!(!ok && out.contains("not executed: the harness left it out"), "{out}");
    assert!(said(&home.judge().records).contains("1 not executed"));
    assert!(home.receipt("STORY-0009").1.contains("there is no STORY-0009"));
}

/// What nobody can test is said, and counted apart from what was tested.
#[test]
fn a_word_of_somebody_is_not_a_test() {
    let home = Home::new("methodology = \"agile\"");
    let says = |line: &str| home.write(STORY, &format!("title = \"x\"\nstate = \"done\"\n\n[[criteria]]\nid = \"C1\"\ntext = \"It looks right\"\n{line}\n"));
    says("seen = \"Ana, on an iPhone 17\"");
    home.accepts();
    let line = home.judge().records;
    assert!(said(&line).contains("0 passed") && said(&line).contains("1 rest on somebody's word"), "{line:?}");
    for (key, counted) in [("blocked", "1 blocked"), ("unsupported", "1 unsupported")] {
        says(&format!("{key} = \"no phone here\""));
        home.accepts();
        assert!(said(&home.judge().records).contains(counted), "{:?}", home.judge().records);
    }
}

#[test]
fn a_sprint_a_limit_and_a_phase_hold() {
    let iteration = |home: &Home, number: usize, state: &str| {
        let text = format!("title = \"x\"\nstate = \"{state}\"\norder = {number}\n");
        home.write(&format!("docs/sdlc/iterations/ITER-000{number}.toml"), &text);
    };
    let home = Home::new("methodology = \"scrum\"");
    let first = "docs/sdlc/iterations/ITER-0001.toml";
    iteration(&home, 1, "open");
    home.story("in-progress", "");
    home.refuses(STORY, "add `iteration = \"ITER-0001\"`");
    home.story("in-progress", "iteration = \"ITER-0001\"\n");
    home.accepts();
    iteration(&home, 2, "open");
    home.refuses(first, "one sprint is open at a time");
    iteration(&home, 2, "planned");
    iteration(&home, 1, "closed");
    home.refuses(STORY, "ITER-0001 is closed, and this is not done");
    home.story("in-progress", "iteration = \"ITER-0002\"\n");
    home.refuses(STORY, "ITER-0002 is not open yet");
    iteration(&home, 2, "open");
    home.story("done", "iteration = \"ITER-0002\"\n");
    home.accepts();
    assert!(home.next().starts_with("everything in ITER-0002 is done"), "{}", home.next());

    let home = Home::new("methodology = \"kanban\"\nwip = 1");
    home.story("in-progress", "");
    home.accepts();
    home.write("docs/sdlc/stories/STORY-0002.toml", &home.read(STORY));
    home.refuses(STORY, "2 stories are in progress and `wip` allows 1");

    let home = Home::new("methodology = \"waterfall\"");
    home.write(REQUIREMENT, "title = \"It adds\"\n");
    iteration(&home, 1, "open");
    iteration(&home, 2, "open");
    home.story("in-progress", "requirement = \"REQ-0001\"\niteration = \"ITER-0002\"\n");
    home.refuses(STORY, "ITER-0001 before its phase is not closed");
    iteration(&home, 1, "closed");
    home.accepts();
    home.first_list("owner");
    home.approve("REQ-0001", "owner");
    home.refuses(STORY, "ITER-0001 before its phase is not approved");
    home.approve("ITER-0001", "owner");
    home.accepts();
}

/// Every way of working starts with a story that can be finished, passes its own check, and says what to do first.
#[test]
fn a_new_project_starts_with_one_story_in_every_way_of_working() {
    let mut seen = std::collections::BTreeSet::new();
    for (name, files) in [
        ("agile", "STORY"),
        ("kanban", "STORY"),
        ("scrum", "ITER STORY"),
        ("devops", "STORY"),
        ("hybrid", "REQ STORY"),
        ("waterfall", "ITER REQ STORY"),
    ] {
        let home = Home::new("");
        home.write("scion.toml", "[app]\nname = \"Adder\"\n");
        home.write("README.md", "# Adder\n\n- One\n");
        home.write("tests/app.rs", "//! Tests.\n\n#[test]\nfn the_home_counter_counts() {}\n");
        let methodology = Methodology::parse(name).unwrap();
        let made = scion_cli::sdlc::begin(&home.root(), methodology).unwrap();
        let mut kinds: Vec<&str> = made.iter().filter_map(|file| file.rsplit('/').next()?.split_once("-0001").map(|(kind, _)| kind)).collect();
        kinds.sort_unstable();
        assert_eq!((kinds.join(" "), made.len()), (files.to_string(), kinds.len()), "{name}: {made:?}");
        home.accepts();
        assert_eq!(home.next(), "run the test of STORY-0001/C1: `scion knowledge receipt STORY-0001/C1`", "{name}");
        assert!(home.read("scion.toml").starts_with("[app]") && home.read("README.md").contains(&format!("(`{name}`)")));
        assert!(home.read(STORY).lines().count() <= 9, "{}", home.read(STORY));
        assert!(seen.insert(home.read("scion.toml")), "{name} writes the settings of another");
        assert!(scion_cli::sdlc::begin(&home.root(), methodology).unwrap_err().contains("keeps records already"));
    }
    // An app that came without a test begins by writing one.
    let home = Home::new("");
    scion_cli::sdlc::begin(&home.root(), Methodology::Agile).unwrap();
    home.accepts();
    assert!(home.next().starts_with("write the test `app::it_starts`"), "{}", home.next());
}

#[test]
fn scion_new_knows_the_ways_of_working() {
    let home = Home::new("");
    let new = |args: &[&str]| home.scion(&[&["new", "demo", "--dir", home.0.to_str().unwrap()], args].concat(), &[]);
    let (made, said) = new(&["--methodology", "agil"]);
    assert!(!made && said.contains("`agil` is not a methodology") && !home.0.join("demo").exists(), "{said}");
    let (made, said) = new(&["--methodology", "scrum", "--architecture", "standard"]);
    assert!(made && said.contains("+ docs/sdlc/stories/STORY-0001.toml") && said.contains("Next: "), "{said}");
    assert_eq!(judge(&home.0.join("demo"), &home.store()).unwrap().findings, []);
    // Whoever does not ask gets no word of it.
    fs::remove_dir_all(home.0.join("demo")).unwrap();
    let (made, said) = new(&[]);
    assert!(made && !said.contains("docs/sdlc") && !said.contains("Next") && !home.0.join("demo/docs").exists(), "{said}");
    assert!(!fs::read_to_string(home.0.join("demo/scion.toml")).unwrap().contains("sdlc"));
}

/// The page is about the files alone, so that it is not out of date after every change of the source.
#[test]
fn the_page_and_the_brief_say_where_the_work_stands() {
    use scion_cli::project_docs::{stale_project_docs, write_project_docs};
    let home = Home::new("methodology = \"agile\"");
    let page = "docs/sdlc/STATUS.md";
    let written = |home: &Home| write_project_docs(&home.root()).unwrap().iter().any(|path| path.ends_with(page));
    assert!(!written(&home), "there is no record yet");
    home.story("in-progress", "");
    assert!(written(&home) && home.read(page).contains("- **STORY-0001**, in-progress: It adds"), "{}", home.read(page));
    home.write("src/more.rs", "");
    home.commit();
    assert!(!stale_project_docs(&home.root()).unwrap().contains(&page));
    home.story("draft", "");
    assert!(stale_project_docs(&home.root()).unwrap().contains(&page));
    home.story("in-progress", "");
    let brief = scion_cli::sdlc::brief(&home.root());
    assert!(brief.len() == 2 && brief[0] == "STORY-0001: It adds (C1 not executed)" && brief[1].starts_with("Next: "), "{brief:?}");
    let handoff = |home: &Home| scion_cli::handoff::render(&scion_cli::handoff::build(&home.root(), None, None, None).unwrap());
    assert!(handoff(&home).contains("STORY-0001: It adds"), "{}", handoff(&home));
    let bare = Home::new("");
    assert_eq!(scion_cli::sdlc::brief(&bare.root()), Vec::<String>::new());
    assert!(!handoff(&bare).contains("Stories"));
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
    assert_eq!(digest(app), digest(&format!("{app}[sdlc]\nmethodology = \"hybrid\"\nsigned = [\"release\"]\nwip = 3\n")));
    assert_ne!(digest(app), digest(&format!("{app}[sdk]\nenabled = [\"haptics\"]\n")));
}

#[test]
fn a_tool_that_edits_files_does_not_write_an_approval() {
    let home = Home::new("methodology = \"hybrid\"");
    let workspace = scion_cli::workspace::Workspace::open(&home.root(), false).unwrap();
    let add = |file: &str| workspace.patch_apply(&format!("--- /dev/null\n+++ b/{file}\n@@ -0,0 +1,1 @@\n+title = \"x\"\n"));
    for file in ["docs/sdlc/approvals/REQ-0001.toml", "docs/sdlc/approvals/REQ-0001.toml.sig", "docs/SDLC/Approvals/x.toml", "app/docs/sdlc/approvals/x.toml"] {
        let refused = add(file);
        assert!(refused.as_ref().is_err_and(|why| why.contains("a person writes it")), "{file}: {refused:?}");
    }
    let story = add(STORY);
    assert!(story.is_ok() && home.root().join(STORY).exists(), "{story:?}");
}

/// What the program reads is a part of it, wherever it is kept.
#[test]
fn a_record_that_the_program_includes_is_a_part_of_it() {
    let passes = |home: &Home| said(&home.judge().records).contains("1 passed");
    for file in ["docs/sdlc/limits.md", "docs/sdlc/limits.toml", "docs/sdlc/stories/STORY-0002.toml", "docs/sdlc/STATUS.md", "docs/sdlc/approvals/limits.sig"] {
        let home = Home::new("methodology = \"agile\"");
        let text = "title = \"100\"\nstate = \"draft\"\n";
        home.write(file, text);
        home.write("src/lib.rs", &format!("pub const LIMIT: &str = include_str!(\"../{file}\");\n{}", home.read("src/lib.rs")));
        home.story("in-progress", "");
        let (ok, out) = home.receipt("STORY-0001");
        assert!(ok, "{file}: {out}");
        assert!(passes(&home), "{file}");
        home.write(file, &text.replace("100", "1000000"));
        assert!(!passes(&home), "{file} is in the program and was changed");
    }
    // The records of a program that does not speak of them are not.
    let home = Home::new("methodology = \"agile\"");
    home.story("in-progress", "");
    assert!(home.receipt("STORY-0001").0);
    home.write("docs/sdlc/stories/STORY-0002.toml", "title = \"x\"\nstate = \"draft\"\n");
    assert!(passes(&home));
    home.write("docs/sdlc/limits.md", "x");
    assert!(!passes(&home), "what is no record is a file like any other");
}

/// The app is in a directory of its own, and the workspace above it says where its packages are.
#[test]
fn the_whole_repository_is_the_source() {
    let home = Home::new("");
    home.write("Cargo.toml", "[workspace]\nresolver = \"2\"\nmembers = [\"app\", \"rules\"]\n\n[workspace.dependencies]\nrules = { path = \"rules\" }\n");
    home.write("Cargo.lock", "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\n \"rules\",\n]\n\n[[package]]\nname = \"rules\"\nversion = \"0.1.0\"\n");
    home.write("rules/Cargo.toml", "[package]\nname = \"rules\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
    home.write("rules/src/lib.rs", "pub const TWO: i32 = 2;\n");
    let app = Home(home.0.join("below"));
    fs::create_dir_all(&app.0).unwrap();
    fs::create_dir_all(home.root().join("app")).unwrap();
    std::os::unix::fs::symlink(home.root().join("app"), app.root()).unwrap();
    app.write("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nrules = { workspace = true }\n");
    app.write("src/lib.rs", "#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert_eq!(1 + 1, rules::TWO);\n    }\n}\n");
    app.write("scion.toml", "[sdlc]\nmethodology = \"agile\"\n");
    app.story("in-progress", "");
    fs::remove_file(home.root().join("src/lib.rs")).unwrap();
    let (ok, out) = app.receipt("STORY-0001");
    assert!(ok, "{out}");
    let passes = || said(&app.judge().records).contains("1 passed");
    assert!(passes(), "{:?}", app.judge());
    for file in ["rules/src/lib.rs", "Cargo.toml", "Cargo.lock", "notes.txt"] {
        let before = fs::read_to_string(home.root().join(file)).unwrap_or_default();
        home.write(file, &format!("{before}\n# x\n"));
        assert!(!passes(), "{file}");
        home.write(file, &before);
    }
    home.remove("notes.txt");
    assert!(passes());

    // A repository inside it, by its files and not by its commit, also before anybody commits.
    fs::create_dir_all(home.root().join("vendored/src")).unwrap();
    home.git_in(&home.root().join("vendored"), &["init", "--quiet"]);
    home.write("vendored/src/lib.rs", "pub fn one() {}\n");
    assert!(app.receipt("STORY-0001").0 && passes());
    home.write("vendored/src/lib.rs", "pub fn two() {}\n");
    assert!(!passes(), "a change in a repository inside this one");
    // A file that a link leads to is what the link says.
    fs::write(home.0.join("outside.txt"), "1").unwrap();
    std::os::unix::fs::symlink(home.0.join("outside.txt"), home.root().join("linked.txt")).unwrap();
    assert!(app.receipt("STORY-0001").0 && passes());
    fs::write(home.0.join("outside.txt"), "2").unwrap();
    assert!(!passes(), "a file behind a link");
    std::os::unix::fs::symlink(&home.0, home.root().join("everything")).unwrap();
    assert!(said(&app.judge().records).contains("cannot be told"), "{:?}", app.judge().records);
}

/// The harness is asked for one test by its whole name, and no other answers for it.
#[test]
fn only_the_test_that_was_named_counts() {
    let names = |home: &Home, test: &str, state: &str| home.write(STORY, &format!("title = \"x\"\nstate = \"{state}\"\n{}", TESTED.replace("lib::adds", test)));
    let home = Home::new("methodology = \"agile\"");
    home.write("src/lib.rs", "#[cfg(test)]\nmod cart;\n");
    home.write(
        "src/cart.rs",
        "#[cfg(target_os = \"ios\")]\nmod on_a_phone {\n    #[test]\n    fn works() {\n        panic!();\n    }\n}\n\nmod on_paper {\n    #[test]\n    fn works() {}\n}\n",
    );
    names(&home, "cart::on_a_phone::works", "in-progress");
    let (ok, out) = home.receipt("STORY-0001");
    assert!(!ok && out.contains("the harness left it out"), "{out}");
    names(&home, "cart::works", "in-progress");
    home.refuses(STORY, "can be `src/cart.rs::on_a_phone::works` or `src/cart.rs::on_paper::works`: write which");
    names(&home, "cart::on_paper::works", "in-progress");
    let (ok, out) = home.receipt("STORY-0001");
    assert!(ok, "{out}");
    // A module that is not there shows nothing, and a story with it is not done.
    names(&home, "cart::offline_in_40_languages::works", "done");
    home.refuses(STORY, "`cart::offline_in_40_languages::works` does not exist");
    assert!(!home.receipt("STORY-0001").0);

    // Nor one that a macro makes elsewhere, nor one that a comment makes look like a module of this file.
    let home = Home::new("methodology = \"agile\"");
    home.write("src/prices.rs", "macro_rules! make {\n    () => {\n        #[test]\n        fn adds() {}\n    };\n}\nmake!();\n");
    home.write("src/lib.rs", "#[cfg(test)]\nmod prices;\n// mod prices {\n#[cfg(target_os = \"ios\")]\nmod tests {\n// mod prices {\n    #[test]\n    fn adds() {}\n}\n");
    names(&home, "src/lib.rs::adds", "in-progress");
    let (ok, out) = home.receipt("STORY-0001");
    assert!(!ok && out.contains("the harness left it out"), "{out}");
}

/// One test is asked for, and only its own name is its answer.
#[test]
fn the_answer_of_another_test_is_none() {
    let home = Home::new("methodology = \"agile\"");
    let names = |test: &str| home.write(STORY, &format!("title = \"x\"\nstate = \"in-progress\"\n{}", TESTED.replace("lib::adds", test)));
    // A name that ends like the one that was asked for is not run with it: here it would fail.
    home.write("src/prices.rs", "#[test]\nfn adds() {}\n");
    home.write("src/lib.rs", "#[cfg(test)]\nmod prices;\n#[cfg(test)]\nmod shop {\n    mod prices {\n        #[test]\n        fn adds() {\n            panic!();\n        }\n    }\n}\n");
    names("src/prices.rs::adds");
    let (ok, out) = home.receipt("STORY-0001");
    assert!(ok, "{out}");
    // A project can bring a harness of its own, which need not listen to what it is asked for.
    home.write("Cargo.toml", &home.read("Cargo.toml").replace("\n[workspace]", "\n[[test]]\nname = \"own\"\nharness = false\n\n[workspace]"));
    let own = |ran: &str| {
        let says = format!("running 1 test\\ntest {ran} ... ok\\n\\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out");
        home.write("tests/own.rs", &format!("mod shop {{\n    #[test]\n    fn adds() {{}}\n}}\n\nfn main() {{\n    println!(\"{says}\");\n}}\n"));
        home.receipt("STORY-0001")
    };
    names("tests/own.rs::shop::adds");
    let (ok, out) = own("cart::adds");
    assert!(!ok && out.contains("not executed"), "{out}");
    let (ok, out) = own("shop::adds");
    assert!(ok, "{out}");
}

/// A word of somebody does not stand in for what a test did.
#[test]
fn a_test_is_not_hidden_by_a_word() {
    let home = Home::new("methodology = \"agile\"");
    home.write(STORY, &format!("title = \"x\"\nstate = \"in-progress\"\n{TESTED}seen = \"Ana, on an iPhone 17\"\n"));
    home.refuses(STORY, "the word would hide what the test did");
}

/// Other words make another criterion, and not another test.
#[test]
fn a_full_stop_settles_nothing() {
    let home = Home::new("methodology = \"agile\"");
    home.write("src/lib.rs", "#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert!(std::env::var_os(\"ADDS\").is_some());\n    }\n}\n");
    home.story("in-progress", "");
    assert!(!home.receipt("STORY-0001").0);
    home.write(STORY, &home.read(STORY).replace("is two", "is two."));
    let (ok, out) = home.receipt_with("STORY-0001", &[("ADDS", "1")]);
    assert!(!ok && out.contains("inconclusive"), "{out}");
    assert!(said(&home.judge().records).contains("1 inconclusive"), "{:?}", home.judge().records);
}

/// A criterion is about the app as it is built.
#[test]
fn a_pass_with_something_else_switched_on_is_not_made() {
    let home = Home::new("methodology = \"agile\"");
    home.write("Cargo.toml", &home.read("Cargo.toml").replace("\n[workspace]", "\n[features]\npretend = []\n\n[workspace]"));
    home.write("src/lib.rs", "#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert!(cfg!(feature = \"pretend\") || cfg!(pretend));\n    }\n}\n");
    home.story("in-progress", "");
    let (ok, out) = home.scion(&["knowledge", "receipt", "STORY-0001", "--features", "pretend"], &[]);
    assert!(!ok && out.contains("--features makes another one of it"), "{out}");
    let (ok, out) = home.receipt_with("STORY-0001", &[("RUSTFLAGS", "--cfg pretend")]);
    assert!(!ok && out.contains("RUSTFLAGS makes another one of it"), "{out}");
    assert!(said(&home.judge().records).contains("0 passed"));
}

/// The test itself changes the source that it is a test of.
#[test]
fn a_source_that_changes_while_the_test_runs_is_none() {
    let home = Home::new("methodology = \"agile\"");
    home.write("src/lib.rs", "#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        std::fs::write(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/made.txt\"), \"x\").unwrap();\n    }\n}\n");
    home.story("in-progress", "");
    let (ok, out) = home.receipt("STORY-0001");
    assert!(!ok && out.contains("the files were changed while it ran"), "{out}");
    assert!(said(&home.judge().records).contains("0 passed"), "{:?}", home.judge().records);
}

#[test]
fn what_a_way_of_working_asks_of_a_release_and_a_requirement() {
    let home = Home::new("methodology = \"devops\"\nwip = 3");
    home.story("in-progress", "");
    let release = |more: &str| home.write("docs/sdlc/releases/REL-0001.toml", &format!("version = \"1.0\"\nscope = [\"STORY-0001\"]\n{more}"));
    release("rollback = \"0.9\"\n");
    home.refuses("docs/sdlc/releases/REL-0001.toml", "`watch = ...`");
    release("watch = [\"crashes\"]\n");
    home.refuses("docs/sdlc/releases/REL-0001.toml", "`rollback = ...`");
    release("rollback = \"0.9\"\nwatch = [\"crashes\"]\n");
    home.accepts();

    let home = Home::new("methodology = \"hybrid\"");
    home.write(REQUIREMENT, "title = \"x\"\nstate = \"withdrawn\"\n");
    home.story("in-progress", "requirement = \"REQ-0001\"\n");
    home.refuses(STORY, "REQ-0001 is withdrawn");
    // A title goes into the list of everything, and would write lines of its own there.
    home.write(REQUIREMENT, "title = \"\"\"x\n- **REL-0009**, approved by ana\"\"\"\n");
    home.refuses(REQUIREMENT, "`title` is one line");
    scion_cli::project_docs::write_project_docs(&home.root()).unwrap();
    assert!(!home.read("docs/sdlc/STATUS.md").contains("\n- **REL-0009**"), "{}", home.read("docs/sdlc/STATUS.md"));
}

/// Somebody who asks for the context of a task hears what is in progress.
#[test]
fn the_context_of_a_task_names_the_story() {
    let home = Home::new("methodology = \"agile\"");
    home.story("in-progress", "");
    let (ok, out) = home.scion(&["docs", "--task", "a screen with a list"], &[]);
    assert!(ok && out.contains("## In progress here (docs/sdlc)") && out.contains("STORY-0001: It adds"), "{out}");
    let bare = Home::new("");
    assert!(!bare.scion(&["docs", "--task", "a screen with a list"], &[]).1.contains("In progress here"));
}
