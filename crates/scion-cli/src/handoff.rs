//! `scion handoff`: a compact record for the next agent or session.
//!
//! Several agents on one project repeat each other's investigations because what they get is a
//! transcript, or nothing. The record here is small and made from things that are already true on
//! disk: the branch and commit, the commits since the base, the knowledge entries and incidents
//! recorded on the branch (with their withdrawn assumptions and negative results, so a failed
//! approach is not tried again), the open entries, and the one next action the writer names. It
//! never carries a conversation.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::incidents::IncidentStore;
use crate::knowledge::{KNOWLEDGE_DIR, KnowledgeBase};
use crate::receipts::git;

const USAGE: &str = "usage: scion handoff [--base <ref>] [--objective <text>] [--next <text>] [--root <dir>] [--out <file>] [--json]
A compact record for the next session: branch and commit, commits since --base (default: the upstream,
else origin/main), knowledge recorded on the branch with its withdrawn assumptions and negative results,
open entries, local incidents, and the next executable action. No conversation is copied.";

/// Most commits listed.
const MAX_COMMITS: usize = 40;
/// Most incidents listed.
const MAX_INCIDENTS: usize = 8;
/// Most knowledge entries given with their findings, the newest. The ones before them are listed by title.
const MAX_ENTRIES_IN_FULL: usize = 5;

/// The record.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Handoff {
    /// Format version.
    pub schema_version: u32,
    /// What the work is for, as given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub objective: Option<String>,
    /// Branch name, or `detached`.
    pub branch: String,
    /// HEAD commit.
    pub commit: String,
    /// Whether the working tree had uncommitted changes.
    pub dirty: bool,
    /// The base the commits are counted from.
    pub base: String,
    /// How many commits there are since the base.
    pub commit_count: usize,
    /// `<short sha> <subject>` of the newest of them, newest first.
    pub commits: Vec<String>,
    /// Knowledge entries added or changed on the branch.
    pub knowledge: Vec<KnowledgeNote>,
    /// Entries with status `open`, anywhere in the store.
    pub open_entries: Vec<String>,
    /// Local unverified incidents, most recent first.
    pub incidents: Vec<String>,
    /// The stories in progress and what comes next, in a project that keeps records of them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stories: Vec<String>,
    /// The one thing to do next, as given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// One knowledge entry, reduced to what the next session must not re-derive.
#[derive(Clone, Debug, Default, Serialize)]
pub struct KnowledgeNote {
    /// Entry id.
    pub id: String,
    /// Title.
    pub title: String,
    /// Status.
    pub status: String,
    /// Root-cause statements (verified findings).
    pub findings: Vec<String>,
    /// Assumptions that turned out wrong, and negative results: approaches not to repeat.
    pub do_not_repeat: Vec<String>,
    /// Known limitations: outstanding defects or gaps.
    pub outstanding: Vec<String>,
    /// Whether the three lists were left out to keep the record small. Empty lists do not say that.
    pub title_only: bool,
}

fn text(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or_default().trim().to_string()
}

fn items<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value.get(key).and_then(Value::as_array).into_iter().flatten()
}

/// Reduces an entry.
#[must_use]
pub fn note(value: &Value) -> KnowledgeNote {
    let mut do_not_repeat: Vec<String> = items(value, "incorrect_initial_assumptions")
        .map(|a| format!("{} -> {}", text(a, "assumption"), text(a, "correction")))
        .collect();
    do_not_repeat.extend(items(value, "negative_results").map(|n| format!("{}: {}", text(n, "subject"), text(n, "finding"))));
    KnowledgeNote {
        id: text(value, "id"),
        title: text(value, "title"),
        status: text(value, "status"),
        findings: cap(items(value, "root_causes").map(|c| format!("{}: {}", text(c, "id"), text(c, "statement"))).collect(), MAX_LINES),
        do_not_repeat: cap(do_not_repeat, MAX_LINES),
        outstanding: cap(items(value, "known_limitations").filter_map(Value::as_str).map(str::to_string).collect(), MAX_LINES),
        title_only: false,
    }
}

/// Most lines of one kind per entry; the entry itself holds the rest.
const MAX_LINES: usize = 6;

fn cap(mut lines: Vec<String>, max: usize) -> Vec<String> {
    if lines.len() > max {
        let more = lines.len() - max;
        lines.truncate(max);
        lines.push(format!("(+{more} more in the entry)"));
    }
    lines
}

/// The default base: the upstream branch, else `origin/main`, else the root commit.
fn default_base(root: &Path) -> String {
    if let Ok(up) = git(root, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"]) {
        return up.trim().to_string();
    }
    if git(root, &["rev-parse", "--verify", "origin/main^{commit}"]).is_ok() {
        return "origin/main".to_string();
    }
    git(root, &["rev-list", "--max-parents=0", "HEAD"]).map(|s| s.lines().next().unwrap_or_default().to_string()).unwrap_or_default()
}

/// Builds the record for the repository at `root`.
///
/// # Errors
/// When `root` is not a git repository.
pub fn build(root: &Path, base: Option<&str>, objective: Option<&str>, next: Option<&str>) -> Result<Handoff, String> {
    let commit = git(root, &["rev-parse", "--short", "HEAD"])?.trim().to_string();
    let branch = git(root, &["rev-parse", "--abbrev-ref", "HEAD"])?.trim().to_string();
    let branch = if branch == "HEAD" { "detached".to_string() } else { branch };
    let dirty = !git(root, &["status", "--porcelain", "--untracked-files=no"])?.trim().is_empty();
    let base = base.map_or_else(|| default_base(root), str::to_string);
    let range = format!("{base}..HEAD");
    let log = git(root, &["log", "--format=%h %s", &range]).unwrap_or_default();
    let commit_count = log.lines().count();
    let commits: Vec<String> = log.lines().take(MAX_COMMITS).map(str::to_string).collect();
    let changed: BTreeSet<String> = git(root, &["diff", "--name-only", &range, "--", KNOWLEDGE_DIR])
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.rsplit('/').next())
        .filter(|f| f.ends_with(".json") && *f != "index.json")
        .map(str::to_string)
        .collect();
    let kb = KnowledgeBase::load(Some(root));
    let mut knowledge = Vec::new();
    for file in &changed {
        let path = root.join(KNOWLEDGE_DIR).join(file);
        let Ok(text) = fs::read_to_string(&path) else { continue };
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            knowledge.push(note(&value));
        }
    }
    // The files are in the order of their numbers, so the newest are last.
    let earlier = knowledge.len().saturating_sub(MAX_ENTRIES_IN_FULL);
    for entry in &mut knowledge[..earlier] {
        *entry = KnowledgeNote {
            id: std::mem::take(&mut entry.id),
            title: std::mem::take(&mut entry.title),
            status: std::mem::take(&mut entry.status),
            title_only: true,
            ..KnowledgeNote::default()
        };
    }
    let open_entries: Vec<String> = kb
        .entries
        .iter()
        .filter(|e| e.value.get("status").and_then(Value::as_str) == Some("open"))
        .map(|e| format!("{}: {}", e.id, text(&e.value, "title")))
        .collect();
    let incidents: Vec<String> = IncidentStore::default()
        .list()
        .into_iter()
        .take(MAX_INCIDENTS)
        .map(|i| format!("{} {} x{}: {}", i.fingerprint, i.diagnostic, i.count, i.evidence.first().map(String::as_str).unwrap_or_default()))
        .collect();
    Ok(Handoff {
        schema_version: 1,
        objective: objective.map(str::to_string),
        branch,
        commit,
        dirty,
        base,
        commit_count,
        commits,
        knowledge,
        open_entries,
        incidents,
        stories: crate::sdlc::brief(root),
        next: next.map(str::to_string),
    })
}

/// The record as Markdown.
#[must_use]
pub fn render(h: &Handoff) -> String {
    let mut out = String::from("# Handoff\n\n");
    if let Some(objective) = &h.objective {
        let _ = writeln!(out, "Objective: {objective}\n");
    }
    let _ = writeln!(out, "Branch `{}` at `{}`{}; base `{}`.", h.branch, h.commit, if h.dirty { " (uncommitted changes)" } else { "" }, h.base);
    if !h.commits.is_empty() {
        let shown = if h.commits.len() < h.commit_count { format!(", the newest {} listed", h.commits.len()) } else { String::new() };
        let _ = writeln!(out, "\n## Done ({} commits{shown})", h.commit_count);
        for c in &h.commits {
            let _ = writeln!(out, "- {c}");
        }
    }
    if !h.knowledge.is_empty() {
        out.push_str("\n## Verified on this branch\n");
        for k in &h.knowledge {
            let rest = if k.title_only { " (title only)" } else { "" };
            let _ = writeln!(out, "- **{}** ({}): {}{rest}", k.id, k.status, k.title);
            for f in &k.findings {
                let _ = writeln!(out, "  - finding: {f}");
            }
            for d in &k.do_not_repeat {
                let _ = writeln!(out, "  - do not repeat: {d}");
            }
            for o in &k.outstanding {
                let _ = writeln!(out, "  - outstanding: {o}");
            }
        }
    }
    if !h.open_entries.is_empty() {
        out.push_str("\n## Open\n");
        for o in &h.open_entries {
            let _ = writeln!(out, "- {o}");
        }
    }
    if !h.stories.is_empty() {
        out.push_str("\n## Stories in progress (docs/sdlc)\n");
        for story in &h.stories {
            let _ = writeln!(out, "- {story}");
        }
    }
    if !h.incidents.is_empty() {
        out.push_str("\n## Incidents (unverified, this machine)\n");
        for i in &h.incidents {
            let _ = writeln!(out, "- {i}");
        }
    }
    if let Some(next) = &h.next {
        let _ = writeln!(out, "\n## Next\n{next}");
    }
    out.push_str("\nRead: `scion knowledge show <id>` for an entry, `git show <sha>` for a commit. Nothing here is a transcript.\n");
    out
}

/// Runs `scion handoff`.
///
/// # Errors
/// On bad usage or outside a git repository.
pub fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let (mut base, mut objective, mut next, mut root, mut out, mut json) = (None, None, None, PathBuf::from("."), None, false);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--base" => base = Some(it.next().ok_or_else(|| format!("--base needs a ref\n{USAGE}"))?.clone()),
            "--objective" => objective = Some(it.next().ok_or_else(|| format!("--objective needs text\n{USAGE}"))?.clone()),
            "--next" => next = Some(it.next().ok_or_else(|| format!("--next needs text\n{USAGE}"))?.clone()),
            "--root" => root = PathBuf::from(it.next().ok_or_else(|| format!("--root needs a directory\n{USAGE}"))?),
            "--out" => out = Some(PathBuf::from(it.next().ok_or_else(|| format!("--out needs a file\n{USAGE}"))?)),
            "--json" => json = true,
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            other => return Err(format!("unexpected argument `{other}`\n{USAGE}").into()),
        }
    }
    let h = build(&root, base.as_deref(), objective.as_deref(), next.as_deref())?;
    let text = if json { serde_json::to_string_pretty(&h)? + "\n" } else { render(&h) };
    match out {
        Some(path) => {
            fs::write(&path, &text).map_err(|e| format!("write {}: {e}", path.display()))?;
            eprintln!("wrote {} ({} bytes, ~{} tokens)", path.display(), text.len(), text.len() * 10 / 24);
        }
        None => print!("{text}"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_entry_is_reduced_to_findings_and_what_not_to_repeat() {
        let value = json!({
            "id": "0034-x", "title": "T", "status": "resolved-with-known-limitations",
            "root_causes": [{ "id": "c", "statement": "S" }],
            "incorrect_initial_assumptions": [{ "assumption": "A", "correction": "C" }],
            "negative_results": [{ "subject": "N", "finding": "F" }],
            "known_limitations": ["L"]
        });
        let n = note(&value);
        assert_eq!((n.id.as_str(), n.status.as_str()), ("0034-x", "resolved-with-known-limitations"));
        assert_eq!(n.findings, ["c: S"]);
        assert_eq!(n.do_not_repeat, ["A -> C", "N: F"]);
        assert_eq!(n.outstanding, ["L"]);
        let text = render(&Handoff { knowledge: vec![n], next: Some("run x".into()), ..Handoff::default() });
        assert!(text.contains("do not repeat: A -> C") && text.contains("## Next\nrun x"), "{text}");
    }

    /// A branch can change every entry in one commit, as the first public one of this repository did.
    #[test]
    fn the_record_of_a_large_branch_is_small_and_says_what_it_left_out() {
        let dir = crate::ship::TempDirGuard::new("handoff").unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            let who = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"];
            let out = std::process::Command::new("git").arg("-C").arg(root).args(who).args(args).output().unwrap();
            assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        };
        git(&["init", "-q"]);
        git(&["commit", "-q", "--allow-empty", "-m", "base"]);
        git(&["tag", "base"]);
        fs::create_dir_all(root.join(KNOWLEDGE_DIR)).unwrap();
        for n in 1..=60 {
            let lines: Vec<Value> = (0..6).map(|i| json!(format!("{i} {}", "a limitation ".repeat(15)))).collect();
            let entry = json!({ "id": format!("{n:04}-entry"), "title": "T", "status": "resolved", "known_limitations": lines });
            fs::write(root.join(KNOWLEDGE_DIR).join(format!("{n:04}-entry.json")), entry.to_string()).unwrap();
        }
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "every entry at once"]);
        for n in 0..MAX_COMMITS {
            git(&["commit", "-q", "--allow-empty", "-m", &format!("change {n}")]);
        }

        let h = build(root, Some("base"), None, None).unwrap();
        let text = render(&h);
        assert!(text.len() < 20_000, "{} bytes", text.len());
        assert_eq!((h.commit_count, h.commits.len()), (MAX_COMMITS + 1, MAX_COMMITS));
        assert!(text.contains(&format!("## Done ({} commits, the newest {MAX_COMMITS} listed)", MAX_COMMITS + 1)), "{text}");
        assert_eq!(h.knowledge.len(), 60, "every entry is named");
        let (titles, full) = h.knowledge.split_at(60 - MAX_ENTRIES_IN_FULL);
        assert!(titles.iter().all(|k| k.title_only) && full.iter().all(|k| !k.title_only && k.outstanding.len() == 6));
        assert!(text.contains("- **0001-entry** (resolved): T (title only)"), "{text}");
    }

    #[test]
    fn the_record_of_this_repository_is_small_and_names_its_commit() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let h = build(&root, Some("HEAD~1"), Some("o"), None).unwrap();
        assert!(!h.commit.is_empty() && h.commits.len() == 1, "{h:?}");
        let text = render(&h);
        assert!(text.len() < 20_000, "{} bytes", text.len());
        assert!(text.contains(&h.commit));
    }
}
