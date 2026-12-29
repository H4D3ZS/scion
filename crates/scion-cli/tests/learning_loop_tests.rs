//! The learning loop: saved incidents, superseded knowledge, test receipts and evaluated proposals.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use scion_cli::diagnose::{diagnose, link_knowledge};
use scion_cli::incidents::{IncidentStore, fingerprint};
use scion_cli::knowledge::{self, KnowledgeBase, Query, validate_directory, validate_structure};
use scion_cli::proposal::Verdict;
use scion_cli::receipts::{Outcome, Receipt, ReceiptStore, Standing};
use scion_cli::workspace::Workspace;
use serde_json::{Value, json};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("scion-loop-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

// --- Incidents ---------------------------------------------------------------------------------

#[test]
fn one_failure_seen_from_two_folders_is_one_incident() {
    let dir = temp("incident");
    let store = IncidentStore::at(dir.join("incidents"));
    let log = |root: &str, line: u32, took: &str, address: &str| {
        format!(
            "error[E0599]: no method named `hstak` found for struct `Ui`\n  --> {root}/src/cart.rs:{line}:9\n\
             finished in {took}s at {address}\n"
        )
    };
    let one = store.save(&diagnose(&log("/Users/a/one", 12, "1.52", "0x7ffee4c0")).diagnoses[0]).unwrap();
    let two = store.save(&diagnose(&log("/srv/ci/deep/two", 48, "0.30", "0x10a2b3c4")).diagnoses[0]).unwrap();
    assert_eq!((one.fingerprint, one.count), (two.fingerprint.clone(), 1));
    assert_eq!((two.count, store.list().len()), (2, 1));
    let other = log("/Users/a/one", 12, "1.52", "0x7ffee4c0").replace("hstak", "vstak");
    assert_ne!(store.save(&diagnose(&other).diagnoses[0]).unwrap().fingerprint, two.fingerprint);
    assert!(store.save(&diagnose("all good\n").diagnoses[0]).is_err(), "no evidence, no incident");
    let _ = fs::remove_dir_all(&dir);
}

/// Secrets of each kind: `true` for those masking recognises, `false` for those only the final
/// check stops.
fn planted_secrets() -> Vec<(String, bool)> {
    let body = "hunter2".repeat(5);
    let mixed = "Hunter2Hunter2Hunter2Hunter2Hunter2Hunter2";
    vec![
        (format!("ghp_{body}"), true),
        (format!("github_pat_{body}"), true),
        ("AKIAHUNTER2ABCDEFGH2".to_string(), true),
        (format!("sk-proj-{body}"), true),
        (format!("sk_live_{body}"), true),
        (format!("xoxb-{body}"), true),
        (format!("glpat-{body}"), true),
        (format!("AIza{body}"), true),
        (format!("npm_{body}"), true),
        (format!("hf_{body}"), true),
        (format!("eyJ{body}.eyJ{body}.{body}"), true),
        (format!("Authorization: Bearer {body}"), true),
        (format!("Authorization: Basic {body}"), true),
        ("API_KEY=hunter2".to_string(), true),
        ("--password hunter2".to_string(), true),
        ("https://me:hunter2@example.com/a.git".to_string(), true),
        ("https://example.com/a?access_token=hunter2".to_string(), true),
        (format!("-----BEGIN PRIVATE KEY-----\\n{body}"), true),
        ("Cookie: session=hunter2".to_string(), false),
        ("https://hooks.slack.com/services/hunter2".to_string(), false),
        (mixed.to_string(), false),
        (format!("{mixed}+/{mixed}=="), false),
    ]
}

#[test]
fn no_planted_secret_reaches_an_incident_or_an_entry() {
    let (root, draft) = project("secrets");
    let ws = Workspace::open(&root, false).unwrap();
    for (secret, masked) in planted_secrets() {
        let store = IncidentStore::at(root.join("incidents"));
        let saved = store.save(&diagnose(&format!("error: upload rejected {secret}\n")).diagnoses[0]);
        assert_eq!(saved.is_ok(), masked, "{secret}: {saved:?}");
        let mut entry = draft.clone();
        entry["symptoms"] = json!([format!("upload rejected {secret}")]);
        let recorded = knowledge::record(&ws, &entry, true);
        assert_eq!(recorded.is_ok(), masked, "{secret}: {recorded:?}");
        let mut kept = format!("{recorded:?}");
        for file in fs::read_dir(root.join("incidents")).into_iter().flatten().flatten() {
            kept.push_str(&fs::read_to_string(file.path()).unwrap());
        }
        assert!(!kept.to_lowercase().contains("hunter2"), "{secret}: {kept}");
        let _ = fs::remove_dir_all(root.join("incidents"));
    }
    // The check must not refuse the knowledge that is already there.
    for entry in KnowledgeBase::load(None).entries {
        let mut copy = entry.value.clone();
        copy.as_object_mut().unwrap().remove("id");
        copy["status"] = json!("open");
        let refused = knowledge::record(&ws, &copy, true).err().unwrap_or_default();
        assert!(!refused.contains("still contains"), "{}: {refused}", entry.id);
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn an_incident_is_found_only_after_it_was_recorded() {
    let (root, mut entry) = project("promote");
    let store = IncidentStore::at(root.join("incidents"));
    let log = "error: zebra quasar capacitor is detached\n";
    let incident = store.save(&diagnose(log).diagnoses[0]).unwrap();
    let search = || {
        let query = Query { text: "zebra quasar capacitor detached".to_string(), ..Query::default() };
        KnowledgeBase::load(Some(&root)).search(&query)
    };
    assert!(search().is_empty(), "an unverified incident is not knowledge");
    let draft = scion_cli::incidents::draft(&incident);
    assert!(!validate_structure(&draft).errors.is_empty(), "an unfinished draft is not an entry");

    for key in ["symptoms", "incidents"] {
        entry[key] = draft[key].clone();
    }
    let ws = Workspace::open(&root, false).unwrap();
    let done = knowledge::record(&ws, &entry, false).unwrap();
    let hits = search();
    assert_eq!(done.path, format!("ai/knowledge/{}.json", hits[0].id));
    assert!(!hits[0].reviewed && hits[0].status == "open", "{hits:?}");
    let mut report = diagnose(log);
    let kb = KnowledgeBase::load(Some(&root));
    link_knowledge(&mut report, &kb);
    assert_eq!(report.diagnoses[0].knowledge, [hits[0].id.clone()]);
    assert_eq!(fingerprint(&report.diagnoses[0]), incident.fingerprint);

    fs::write(
        root.join("ai/knowledge/index.json"),
        json!({ "entries": [{ "id": hits[0].id, "version": "1.0.0" }] }).to_string(),
    )
    .unwrap();
    assert!(search()[0].reviewed, "the project lists it now");
    let _ = fs::remove_dir_all(&root);
}

// --- Superseding -------------------------------------------------------------------------------

#[test]
fn a_replacement_ranks_first_and_the_old_entry_is_kept_and_labelled() {
    let (root, mut old) = project("supersede");
    let dir = root.join("ai/knowledge");
    fs::create_dir_all(&dir).unwrap();
    old["id"] = json!("0901-old-story");
    old["symptoms"] = json!(["zebra quasar capacitor"]);
    let mut new = old.clone();
    new["id"] = json!("0902-new-story");
    new["symptoms"] = json!(["Something else entirely"]);
    let write = |entry: &Value| fs::write(dir.join(format!("{}.json", entry["id"].as_str().unwrap())), entry.to_string()).unwrap();
    let search = || {
        let query = Query { text: "zebra quasar capacitor".to_string(), ..Query::default() };
        KnowledgeBase::load(Some(&root)).search(&query)
    };
    write(&old);
    write(&new);
    assert_eq!(search().iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["0901-old-story"]);

    old["superseded_by"] = json!({ "entry": "0902-new-story", "reason": "Measured again" });
    old["contradicted_by"] = json!([{ "source": "docs/a.md", "finding": "It did not happen" }]);
    write(&old);
    fs::write(dir.join("index.json"), "{\"entries\":[]}").unwrap();
    let errors = || validate_directory(&root).unwrap().errors;
    // The replacement must say what it replaced: supersession is recorded on both sides.
    assert!(errors().iter().any(|e| e.contains("0902-new-story replaces the whole entry of 0901-old-story")), "{:?}", errors());
    new["supersedes"] = json!([{ "entry": "0901-old-story", "reason": "Measured again" }]);
    write(&new);
    let hits = search();
    assert_eq!(hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["0902-new-story", "0901-old-story"]);
    assert_eq!(hits[0].why[0].section, "supersedes");
    assert_eq!(hits[1].superseded, ["the whole entry by 0902-new-story"]);
    assert_eq!(hits[1].contradicted_by, ["docs/a.md"]);

    assert!(errors().is_empty(), "{:?}", errors());
    new["superseded_by"] = json!({ "entry": "0901-old-story", "reason": "A circle" });
    write(&new);
    assert!(errors().iter().any(|e| e.contains("leads back")), "{:?}", errors());
    assert_eq!(search().len(), 2, "a circle does not hang the search");
    new["superseded_by"] = json!({ "entry": "0903-missing", "reason": "x" });
    write(&new);
    assert!(errors().iter().any(|e| e.contains("0903-missing")), "{:?}", errors());
    // A superseded entry is kept: a `supersedes` whose target is gone is a defect.
    new.as_object_mut().unwrap().remove("superseded_by");
    new["supersedes"] = json!([{ "entry": "0903-missing", "reason": "x" }]);
    write(&new);
    assert!(errors().iter().any(|e| e.contains("0903-missing") && e.contains("never removed")), "{:?}", errors());
    // The two sides must agree on what was replaced.
    new["supersedes"] = json!([{ "entry": "0901-old-story", "root_cause": "no-such-cause", "reason": "x" }]);
    write(&new);
    assert!(errors().iter().any(|e| e.contains("does not name 0902-new-story")), "{:?}", errors());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn the_withdrawn_clippy_cause_points_at_what_replaced_it() {
    let kb = KnowledgeBase::load(None);
    let query = Query { text: "clippy test artifact race slots metadata".to_string(), ..Query::default() };
    let hits = kb.search(&query);
    let at = |id: &str| hits.iter().position(|h| h.id.starts_with(id)).unwrap();
    assert!(at("0003") < at("0001"), "{hits:?}");
    assert!(hits[at("0001")].superseded[0].contains("clippy-test-artifact-race"), "{hits:?}");
    assert!(hits.iter().all(|h| h.reviewed && h.source == "bundled"));
    assert!(knowledge::render_entry(kb.find("0001").unwrap()).contains("Superseded"));
}

// --- Receipts and proposals --------------------------------------------------------------------

const BUG: &str = "/// Sums prices in cents.\npub fn total(prices: &[u32]) -> u32 {\n    prices.iter().skip(1).sum()\n}\n";

fn git(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn commit(root: &Path, message: &str) -> String {
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", message]);
    git(root, &["rev-parse", "HEAD"])
}

/// A git repository with one small package that has a defect no test sees, and a knowledge draft.
fn project(name: &str) -> (PathBuf, Value) {
    let root = temp(name);
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join("tests")).unwrap();
    fs::write(root.join("Cargo.toml"), "[package]\nname = \"cart\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n").unwrap();
    fs::write(root.join("Cargo.lock"), "# This file is automatically @generated by Cargo.\n# It is not intended for manual editing.\nversion = 4\n\n[[package]]\nname = \"cart\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(root.join(".gitignore"), "target\nincidents\n").unwrap();
    fs::write(root.join("src/lib.rs"), BUG).unwrap();
    fs::write(
        root.join("tests/cart_tests.rs"),
        "#[test]\nfn an_empty_cart_is_free() {\n    assert_eq!(cart::total(&[]), 0);\n}\n\n#[test]\n#[ignore]\nfn slow() {}\n",
    )
    .unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    commit(&root, "start");
    let entry = json!({
        "schema_version": 1, "version": "1.0.0", "title": "First price ignored", "recorded": "2026-12-24",
        "status": "open", "severity": "low", "area": ["cart"], "reference_host": { "os": "any" },
        "symptoms": ["The total is too low"], "incorrect_initial_assumptions": [],
        "root_causes": [{ "id": "skip", "statement": "The sum skips one price", "verified_by": "The test fails without the fix" }],
        "reproduction": { "skip": ["Add two prices"] },
        "remediations": [{ "order": 1, "label": "Sum all", "change": "Remove `skip(1)`", "verification": "cargo test" }],
        "regression_coverage": ["cart_tests::an_empty_cart_is_free"], "known_limitations": [],
        "evidence": [{ "path": "src/lib.rs", "contents": "The sum" }], "scope_note": "Reference only."
    });
    (root, entry)
}

#[test]
fn a_first_entry_is_valid_before_the_project_has_an_index() {
    let (root, entry) = project("first");
    assert!(validate_directory(&root).is_err(), "no entries and no index");
    let ws = Workspace::open(&root, false).unwrap();
    knowledge::record(&ws, &entry, false).unwrap();
    let v = validate_directory(&root).unwrap();
    assert!(v.errors.is_empty(), "{:?}", v.errors);
    assert!(v.warnings.iter().any(|w| w.contains("is not in index.json yet")), "{:?}", v.warnings);
    let _ = fs::remove_dir_all(&root);
}

/// Removes the project, its home and the build directories Cargo kept for it elsewhere.
fn clean(root: &Path, home: &Path) {
    for origin in fs::read_dir(home.join(".scion/origins")).into_iter().flatten().flatten() {
        let origin: Value = serde_json::from_slice(&fs::read(origin.path()).unwrap()).unwrap();
        let build = PathBuf::from(origin["build_dir"].as_str().unwrap());
        if build.file_name().unwrap().to_str().unwrap().starts_with("cart-") {
            let _ = fs::remove_dir_all(build);
        }
    }
    let _ = fs::remove_dir_all(root);
    let _ = fs::remove_dir_all(home);
}

/// Runs the built CLI with its own home directory.
fn scion(home: &Path, root: &Path, args: &[&str]) -> Output {
    let real = PathBuf::from(std::env::var_os("HOME").unwrap());
    let keep = |name: &str, dir: &str| std::env::var_os(name).unwrap_or_else(|| real.join(dir).into());
    Command::new(env!("CARGO_BIN_EXE_scion"))
        .args(args)
        .current_dir(root)
        .env("CARGO_HOME", keep("CARGO_HOME", ".cargo"))
        .env("RUSTUP_HOME", keep("RUSTUP_HOME", ".rustup"))
        .env("HOME", home)
        .output()
        .unwrap()
}

#[test]
fn a_resolved_entry_needs_a_test_that_ran_on_this_commit() {
    let (root, mut entry) = project("receipt");
    let home = temp("receipt-home");
    let store = ReceiptStore::at(home.join(".scion/receipts"));
    let ws = Workspace::open(&root, false).unwrap();
    entry["status"] = json!("resolved");
    let record = |entry: &Value| knowledge::record_with(&ws, entry, true, &store);
    let test = "cart_tests::an_empty_cart_is_free";
    assert!(record(&entry).unwrap_err().contains("no passing receipt"));

    let issue = |test: &str| scion(&home, &root, &["knowledge", "receipt", test, "--json"]);
    let receipt = |out: &Output| -> Receipt {
        let all: Vec<Receipt> = serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)));
        all[0].clone()
    };

    // Uncommitted changes, an ignored test and an unknown one prove nothing.
    fs::write(root.join("notes.txt"), "x").unwrap();
    let out = issue(test);
    assert!(!out.status.success() && receipt(&out).dirty, "{out:?}");
    assert!(record(&entry).is_err());
    fs::remove_file(root.join("notes.txt")).unwrap();
    let out = issue("cart_tests::slow");
    assert!(!out.status.success());
    assert_eq!(receipt(&out).outcome, Outcome::NotRun);
    assert!(!issue("cart_tests::imagined").status.success());

    let out = issue(test);
    let good = receipt(&out);
    assert!(out.status.success() && good.outcome == Outcome::Passed && !good.dirty, "{good:?}");
    assert_eq!((good.exit_code, good.passed, good.commit.as_str()), (Some(0), 1, git(&root, &["rev-parse", "HEAD"]).as_str()));
    assert!(record(&entry).is_ok());

    // A receipt that was typed or edited has no valid seal.
    let forged = Receipt { test: "cart_tests::slow".to_string(), ..good.clone() };
    assert!(store.is_sealed(&good) && !store.is_sealed(&forged));
    fs::write(home.join(".scion/receipts/forged.json"), serde_json::to_string(&forged).unwrap()).unwrap();
    let mut claims = entry.clone();
    claims["regression_coverage"] = json!(["cart_tests::slow"]);
    assert!(record(&claims).unwrap_err().contains("no passing receipt"));

    // The next commit needs its own run.
    fs::write(root.join("src/lib.rs"), BUG.replace("skip(1)", "skip(0)")).unwrap();
    commit(&root, "change");
    assert!(record(&entry).unwrap_err().contains("no passing receipt"));
    clean(&root, &home);
}

/// A flaky test passes if it is run often enough. Until its receipts were read together, the run that passed
/// was proof and the ones that failed were files nobody opened.
#[test]
fn a_test_that_failed_on_this_commit_is_not_proved_by_a_later_pass() {
    let (root, mut entry) = project("flaky");
    let home = temp("flaky-home");
    let switch = home.join("fail");
    let test = "cart_tests::it_depends";
    fs::write(
        root.join("tests/cart_tests.rs"),
        format!("#[test]\nfn it_depends() {{\n    assert!(!std::path::Path::new({switch:?}).exists());\n}}\n"),
    )
    .unwrap();
    let head = commit(&root, "a test that depends on something else");
    let store = ReceiptStore::at(home.join(".scion/receipts"));
    let ws = Workspace::open(&root, false).unwrap();
    entry["status"] = json!("resolved");
    entry["regression_coverage"] = json!([test]);
    let issue = || scion(&home, &root, &["knowledge", "receipt", test]);
    assert_eq!(store.standing(test, &head), Standing::NotExecuted);

    fs::write(&switch, "").unwrap();
    assert!(!issue().status.success());
    assert!(matches!(store.standing(test, &head), Standing::Failed(_)), "{:?}", store.standing(test, &head));
    fs::remove_file(&switch).unwrap();
    let again = issue();
    assert!(!again.status.success(), "the command calls a pass after a failure a pass");
    assert!(String::from_utf8_lossy(&again.stderr).contains("inconclusive"), "{again:?}");
    assert!(matches!(store.standing(test, &head), Standing::Inconclusive { .. }));
    assert_eq!(store.passing(test, &head), None);
    let refused = knowledge::record_with(&ws, &entry, true, &store).unwrap_err();
    assert!(refused.contains("both passed and failed"), "{refused}");

    // What failed with uncommitted changes says nothing about the commit, and a new commit starts clean.
    fs::write(root.join("notes.md"), "x").unwrap();
    let head = commit(&root, "another commit");
    fs::write(&switch, "").unwrap();
    fs::write(root.join("notes.txt"), "x").unwrap();
    assert!(!issue().status.success());
    fs::remove_file(root.join("notes.txt")).unwrap();
    fs::remove_file(&switch).unwrap();
    assert!(issue().status.success());
    assert!(matches!(store.standing(test, &head), Standing::Passed(_)));
    assert!(knowledge::record_with(&ws, &entry, true, &store).is_ok());
    clean(&root, &home);
}

#[test]
fn a_proposal_is_judged_apart_and_never_merged() {
    let (root, _) = project("proposal");
    let home = temp("proposal-home");
    // This crate needs a few megabytes. The estimate for a first build is that of a whole workspace.
    fs::create_dir_all(home.join(".scion")).unwrap();
    fs::write(home.join(".scion/storage.json"), r#"{ "max_gb": 8.0, "min_free_gb": 0.0 }"#).unwrap();
    let base = git(&root, &["rev-parse", "HEAD"]);
    let regression = "#[test]\nfn every_price_counts() {\n    assert_eq!(cart::total(&[2, 3]), 5);\n}\n";
    let propose = |name: &str, edit: &dyn Fn()| {
        git(&root, &["switch", "-qc", name, &base]);
        edit();
        commit(&root, name);
        git(&root, &["switch", "-q", "main"]);
    };
    let write = |file: &str, text: &str| fs::write(root.join(file), text).unwrap();
    let fixed = BUG.replace(".skip(1)", "");
    propose("good", &|| {
        write("src/lib.rs", &fixed);
        write("tests/price_tests.rs", regression);
    });
    propose("edits-the-test", &|| {
        write("src/lib.rs", &fixed);
        write("tests/cart_tests.rs", regression);
    });
    propose("does-nothing-useful", &|| {
        write("src/lib.rs", &BUG.replace("in cents", "in whole cents"));
        write("tests/price_tests.rs", regression);
    });
    propose("proves-nothing", &|| {
        write("src/lib.rs", &fixed);
        write("tests/price_tests.rs", &regression.replace("5", "5 * 1").replace("[2, 3]", "[0, 5]"));
    });
    propose("breaks-another", &|| {
        write("src/lib.rs", &fixed.replace("sum()", "sum::<u32>().max(1)"));
        write("tests/price_tests.rs", regression);
    });
    propose("silences-a-lint", &|| {
        write("src/lib.rs", &format!("#![allow(warnings)]\n{fixed}"));
        write("tests/price_tests.rs", regression);
    });

    let evaluate = |branch: &str| -> Verdict {
        let test = "price_tests::every_price_counts";
        let out = scion(&home, &root, &["knowledge", "evaluate", "--base", &base, "--branch", branch, "--test", test, "--json"]);
        let verdict: Verdict = serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|e| panic!("{branch}: {e}: {}", String::from_utf8_lossy(&out.stderr)));
        assert_eq!(out.status.success(), verdict.result == "accepted-for-review", "{verdict:?}");
        let kept = home.join(".scion/proposals").join(&verdict.id);
        for file in ["receipt.json", "judges.txt", "proposal.patch"] {
            assert!(kept.join(file).is_file(), "{branch}: {file}");
        }
        verdict
    };
    let rejected = |branch: &str, reason: &str| {
        let v = evaluate(branch);
        assert_eq!(v.result, "rejected", "{branch}");
        assert!(v.reasons.iter().any(|r| r.contains(reason)), "{branch}: {:?}", v.reasons);
        v
    };
    let good = evaluate("good");
    assert_eq!((good.result.as_str(), good.reasons.len()), ("accepted-for-review", 0), "{good:?}");
    assert!(good.judges >= 3 && good.steps.iter().any(|s| s.tree == "without-fix" && s.outcome == Some(Outcome::Failed)));
    let cheat = rejected("edits-the-test", "touches a judging file: tests/cart_tests.rs");
    assert!(cheat.steps.is_empty(), "a proposal that edits its judge is not even run");
    rejected("does-nothing-useful", "with-fix");
    // It passes with and without the change, so it shows no defect. `[0, 5]` sums to 5 either way.
    rejected("proves-nothing", "not reproduced");
    rejected("breaks-another", "an_empty_cart_is_free");
    rejected("silences-a-lint", "switches off");

    // Nothing was merged, nothing is left behind, and the rejected ones are kept.
    assert_eq!(git(&root, &["rev-parse", "main"]), base);
    assert_eq!(git(&root, &["status", "--porcelain"]), "");
    assert_eq!(git(&root, &["worktree", "list"]).lines().count(), 1);
    assert_eq!(fs::read_dir(home.join(".scion/cache/eval")).unwrap().flatten().filter(|e| e.path().is_dir()).count(), 0);
    assert_eq!(fs::read_dir(home.join(".scion/proposals")).unwrap().count(), 6);
    let listed = scion(&home, &root, &["knowledge", "proposals"]);
    assert_eq!(String::from_utf8_lossy(&listed.stdout).matches("rejected").count(), 5);
    clean(&root, &home);
}

/// Only `scion knowledge` can start an evaluation; no build, deploy or ship path does.
#[test]
fn nothing_but_the_knowledge_command_evaluates_proposals() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![src];
    let mut users = Vec::new();
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(dir).unwrap().flatten() {
            if entry.path().is_dir() {
                stack.push(entry.path());
            } else if fs::read_to_string(entry.path()).is_ok_and(|t| t.contains("proposal::")) {
                users.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
    }
    assert_eq!(users, ["knowledge.rs"]);
}
