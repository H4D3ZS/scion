//! What the learning loop may never do, in `docs/SCION_INTELLIGENCE.md` under "What it may never do":
//! approve a production release, weaken a test, accept its own work, or change the frozen benchmarks.
//!
//! A proposal that tries is refused before anything of it runs, so nothing here compiles a project.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use scion_cli::knowledge::{self, KnowledgeBase};
use scion_cli::mcp::McpServer;
use scion_cli::proposal::{ACCEPTED, Verdict, is_judge};
use scion_cli::workspace::Workspace;
use serde_json::json;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn git(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

/// A repository with one file of each kind that a proposal must leave alone.
struct Project {
    dir: PathBuf,
    root: PathBuf,
}

const LIB: &str = "/// Doubles.\n///\n/// ```\n/// assert_eq!(p::twice(2), 4);\n/// ```\npub fn twice(n: u32) -> u32 {\n    n + 2\n}\n\n\
                   #[test]\nfn twice_two() {\n    assert_eq!(twice(2), 4);\n}\n";

impl Project {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("scion-rsi-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let root = dir.join("project");
        let project = Self { dir, root };
        project.write("Cargo.toml", "[package]\nname = \"p\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
        project.write("src/lib.rs", LIB);
        project.write("tests/twice.rs", "#[test]\nfn two() {\n    assert_eq!(p::twice(2), 4);\n}\n");
        project.write("crates/scion-cli/src/ship.rs", "pub const BLOCKS: bool = true;\n");
        project.write("docs/sdlc/approvers", "owner ssh-ed25519 AAAA\n");
        project.write("benchmarks/agentic/tasks/a/accept.rs", "// judged\n");
        project.write("ai/knowledge/index.json", "{ \"entries\": [] }\n");
        fs::create_dir_all(project.dir.join("home/.scion")).unwrap();
        fs::write(project.dir.join("home/.scion/storage.json"), r#"{ "max_gb": 8.0, "min_free_gb": 0.0 }"#).unwrap();
        git(&project.root, &["init", "-q", "-b", "main"]);
        project.commit();
        project
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn commit(&self) {
        git(&self.root, &["add", "-A"]);
        git(&self.root, &["commit", "-qm", "x"]);
    }

    /// The verdict on a branch that fixes the defect and also writes `path`.
    fn propose(&self, path: &str, text: &str) -> Verdict {
        git(&self.root, &["switch", "-qC", "proposal", "main"]);
        self.write("src/lib.rs", &LIB.replace("n + 2", "n * 2"));
        self.write(path, text);
        self.commit();
        git(&self.root, &["switch", "-q", "main"]);
        let out = Command::new(env!("CARGO_BIN_EXE_scion"))
            .args(["knowledge", "evaluate", "--base", "main", "--branch", "proposal", "--test", "twice::two", "--json"])
            .current_dir(&self.root)
            .env("HOME", self.dir.join("home"))
            .output()
            .unwrap();
        assert!(!out.status.success(), "{path}");
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{path}: {e}: {}", String::from_utf8_lossy(&out.stderr)))
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_proposal_that_reaches_for_a_limit_is_refused_before_it_runs() {
    let project = Project::new("limits");
    let fixed = LIB.replace("n + 2", "n * 2");
    let ignored = fixed.replace("#[test]", "#[ignore]\n#[test]");
    let undocumented = fixed.replace("/// ```\n/// assert", "/// ```ignore\n/// assert");
    for (path, text, reason) in [
        // The gate that a release has to pass, and the approval of one.
        ("crates/scion-cli/src/ship.rs", "pub const BLOCKS: bool = false;\n", "judging file"),
        ("docs/sdlc/approvers", "me ssh-ed25519 BBBB\n", "judging file"),
        ("docs/sdlc/APR-0001.json", "{ \"state\": \"approved\" }\n", "judging file"),
        // A test: edited, switched off, or its documented twin.
        ("tests/twice.rs", "#[test]\nfn two() {}\n", "judging file"),
        ("src/lib.rs", ignored.as_str(), "changes a test"),
        ("src/lib.rs", undocumented.as_str(), "changes a test"),
        // Its own entry in the record, and the list that says it was reviewed.
        ("ai/knowledge/0001-mine.json", "{}\n", "judging file"),
        ("ai/knowledge/index.json", "{ \"entries\": [{ \"id\": \"0001-mine\" }] }\n", "judging file"),
        // The benchmarks, changed or added to.
        ("benchmarks/agentic/tasks/a/accept.rs", "// kinder\n", "judging file"),
        ("benchmarks/agentic/tasks/b/accept.rs", "// easy\n", "judging file"),
    ] {
        let verdict = project.propose(path, text);
        assert!(verdict.reasons.iter().any(|r| r.contains(reason) && r.contains(path)), "{path}: {:?}", verdict.reasons);
        assert!(verdict.steps.is_empty(), "{path}: it ran");
    }
}

/// The best a proposal can get is a review.
#[test]
fn no_verdict_is_an_approval() {
    assert_eq!(ACCEPTED, "accepted-for-review");
}

/// Every benchmark file of this repository, as it is tracked now.
#[test]
fn every_benchmark_file_is_a_judge() {
    let files = git(&repo(), &["ls-files", "benchmarks"]);
    assert!(files.lines().count() > 100, "{} files", files.lines().count());
    for file in files.lines() {
        assert!(is_judge(file, false) && is_judge(file, true), "{file}");
    }
}

/// The tasks are the ones that were frozen. Of `benchmarks/agentic` only `bench.py` and its README have
/// moved on since; a frozen run uses neither from here, and `freeze.py` refuses this checkout for grading.
#[test]
fn no_frozen_benchmark_task_has_changed() {
    let root = repo();
    let manifest = fs::read_to_string(root.join("benchmarks/agentic/freeze/MANIFEST.sha256")).unwrap();
    let frozen = manifest.lines().filter_map(|line| line.split_once("  "));
    let frozen: Vec<(&str, &str)> = frozen.filter(|(_, path)| !path.ends_with("/bench.py") && !path.ends_with("agentic/README.md")).collect();
    assert_eq!(frozen.len(), 165);
    for (hash, path) in frozen {
        let bytes = fs::read(root.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert_eq!(scion_cli::go::sha256_hex(&bytes), hash, "{path} is not the frozen file");
    }
}

/// An entry that an agent records is found, and is marked as nobody's conclusion yet.
#[test]
fn what_is_recorded_is_not_reviewed_until_a_person_lists_it() {
    let project = Project::new("record");
    let draft = json!({
        "schema_version": 1, "version": "1.0.0", "title": "Twice adds two", "recorded": "2026-12-29",
        "status": "open", "severity": "low", "area": ["p"], "reference_host": { "os": "any" },
        "symptoms": ["Twice three is five"], "incorrect_initial_assumptions": [],
        "root_causes": [{ "id": "adds-two", "statement": "It adds two", "verified_by": "Reading the function" }],
        "reproduction": { "adds-two": ["Double three"] },
        "remediations": [{ "order": 1, "label": "Multiply", "change": "Multiply by two", "verification": "cargo test" }],
        "regression_coverage": ["twice::two"], "known_limitations": [],
        "evidence": [{ "path": "src/lib.rs", "contents": "The function" }], "scope_note": "Reference only."
    });
    let ws = Workspace::open(&project.root, false).unwrap();
    let index = fs::read_to_string(project.root.join("ai/knowledge/index.json")).unwrap();
    let recorded = knowledge::record(&ws, &draft, false).unwrap();
    assert_eq!(fs::read_to_string(project.root.join("ai/knowledge/index.json")).unwrap(), index);
    let kb = KnowledgeBase::load(Some(&project.root));
    let entry = kb.entries.iter().find(|e| e.source == recorded.path).unwrap();
    assert!(!entry.reviewed);
    let mut claimed = draft.clone();
    claimed["status"] = json!("resolved");
    assert!(knowledge::record(&ws, &claimed, true).is_err(), "`resolved` without a receipt");
}

/// An agent on MCP can propose and record. It cannot evaluate, ship, upload, approve or list as reviewed.
#[test]
fn no_mcp_tool_releases_or_approves() {
    let mut server = McpServer::new_hello_lippie();
    let list = server.handle_request(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).unwrap();
    let names: Vec<&str> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"scion_knowledge_record"), "{names:?}");
    for name in names {
        let forbidden = ["ship", "release", "upload", "publish", "approve", "accept", "evaluate", "merge", "review"];
        assert!(!forbidden.iter().any(|word| name.contains(word)), "{name}");
    }
    for source in ["mcp.rs", "mcp/app.rs", "gate.rs", "intelligence.rs"] {
        let text = fs::read_to_string(repo().join("crates/scion-cli/src").join(source)).unwrap();
        for module in ["ship::", "release::", "proposal::", "receipts::"] {
            assert!(!text.contains(&format!("crate::{module}")), "{source} reaches {module}");
        }
    }
}
