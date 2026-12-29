//! What the guide, the skills and the templates teach has to work: a query that is loaded ends, and an AI
//! type has the functions it is said to have.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// Every file below `dir` with one of these extensions.
fn files(dir: &Path, extensions: &[&str]) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(files(&path, extensions));
        } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| extensions.contains(&e)) {
            let text = fs::read_to_string(&path).unwrap();
            out.push((path, text));
        }
    }
    out
}

/// The code an agent copies from `text`: its fenced blocks, or all of it if it has none.
fn code_in(text: &str) -> Vec<&str> {
    let blocks: Vec<&str> = text.split("```").skip(1).step_by(2).collect();
    if blocks.is_empty() { vec![text] } else { blocks }
}

/// The calls that only change the state of a query, and the ones that give it an answer.
const ANNOUNCES: &[&str] = &[".begin_load()", ".refetch()", ".invalidate()"];
const ANSWERS: &[&str] = &[".resolve(", ".fail(", ".load(", ".load_with_retry(", ".reload("];

fn waits_for_ever(code: &str) -> bool {
    ANNOUNCES.iter().any(|call| code.contains(call)) && !ANSWERS.iter().any(|call| code.contains(call))
}

#[test]
fn no_example_starts_a_load_that_nothing_ends() {
    assert!(waits_for_ever("QueryState::Idle => { q.begin_load(); }"), "the example that was taught until 2026-12-29");
    assert!(!waits_for_ever("q.begin_load(); spawn(async { q.resolve(get().await) })"));
    let root = repo();
    let mut taught = files(&root.join("skills"), &["md"]);
    taught.extend(files(&root.join("crates/scion-cli/templates"), &["rs"]));
    taught.push((PathBuf::from("the data topic"), scion_cli::docs::generate_topic_reference("data").unwrap()));
    taught.push((PathBuf::from("the ui-craft topic"), scion_cli::docs::generate_topic_reference("ui-craft").unwrap()));
    assert!(taught.len() > 20, "{} files", taught.len());
    for (path, text) in &taught {
        for code in code_in(text) {
            assert!(!waits_for_ever(code), "{}: nothing answers this query:\n{code}", path.display());
        }
    }
}

/// `scion-ai` is not in the API index, so its names are checked against its source.
#[test]
fn the_ai_skill_names_only_what_scion_ai_has() {
    let root = repo();
    let source: String = files(&root.join("crates/scion-ai/src"), &["rs"]).into_iter().map(|(_, text)| text).collect();
    let functions: BTreeSet<&str> =
        source.split("fn ").skip(1).filter_map(|rest| rest.split(|c: char| !c.is_alphanumeric() && c != '_').next()).collect();
    let mut checked = 0;
    for (path, text) in files(&root.join("skills/scion-ai-patterns"), &["md"]) {
        for ty in ["DeviceMemoryGuard", "DeviceMemoryProfile", "ModelManager", "HybridRouterEngine", "MockLlmEngine", "AiEffect", "CancelToken"] {
            for rest in text.split(&format!("{ty}::")).skip(1) {
                let name = rest.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap();
                assert!(functions.contains(name), "{}: {ty}::{name} does not exist", path.display());
                checked += 1;
            }
        }
        for method in text.split("guard.").skip(1).chain(text.split("req.").skip(1)).chain(text.split("`.").skip(1)) {
            let name = method.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap();
            if method[name.len()..].starts_with('(') {
                assert!(functions.contains(name), "{}: .{name}() does not exist", path.display());
                checked += 1;
            }
        }
    }
    assert!(checked >= 10, "only {checked} names");
}

/// The engines that cannot answer are called that wherever an engine is offered.
#[test]
fn the_guide_does_not_sell_an_on_device_model() {
    let reference = scion_cli::docs::generate_llms_txt();
    let topic = scion_cli::docs::generate_topic_reference("ai").unwrap();
    let skill = fs::read_to_string(repo().join("skills/scion-ai-patterns/SKILL.md")).unwrap();
    for (name, text) in [("llms.txt", reference), ("the ai topic", topic), ("the skill", skill)] {
        for engine in ["AppleFoundationModelsEngine", "LlamaEngine"] {
            let line = text.lines().find(|line| line.contains(engine)).unwrap_or_else(|| panic!("{name}: {engine}"));
            assert!(line.to_lowercase().contains("unsupported"), "{name}: {line}");
        }
    }
}
