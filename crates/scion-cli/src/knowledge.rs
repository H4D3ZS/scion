//! `scion knowledge` — deterministic retrieval over the versioned engineering knowledge entries in
//! `ai/knowledge/` (`search`, `show`, `list`, `validate`, `record`).
//!
//! Entries are bundled into the CLI, so an app developer outside the framework checkout has them
//! too; a project with its own `ai/knowledge/` directory adds to the bundled set and
//! cannot replace an entry of it.
//! Ranking is a weighted token count with a fixed tie-break: no embeddings, no network, and the
//! same query always returns the same list with the reason for every hit.
//!
//! An entry, or one of its root causes, can name what replaced it (`superseded_by`) and what speaks
//! against it (`contradicted_by`). The old text stays, search puts the replacement first.
//!
//! `record` writes exactly one new, reviewable file under `ai/knowledge/`. It never overwrites, and
//! never touches framework code, tests, gates or the index. See `docs/SCION_INTELLIGENCE.md`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::fmt::Write as _;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Value, json};

use crate::diagnose::{mask_secrets, names_a_secret};
use crate::incidents::secret_in_value;
use crate::receipts::{ReceiptStore, cited_path};
use crate::workspace::Workspace;

const USAGE: &str = "usage: scion knowledge search <symptom text> [--area <area>] [--diagnostic <id>] [--limit N] [--json]
       scion knowledge show <id | NNNN> [--json]
       scion knowledge list [--json]
       scion knowledge validate [<entry.json>...] [--json]
       scion knowledge record --template
       scion knowledge record --from <draft.json> [--dry-run]
       scion knowledge receipt \"<module::test_name>\"...        run tests and keep machine-made proof
       scion knowledge receipt STORY-0001 | REL-0001            the same for every criterion of a story or a release
       scion knowledge approval <REQ-0001|..|approvers>         write what a person signs, see docs/PROCESS.md
       scion knowledge incidents | draft <fingerprint>          what `scion diagnose --save` kept
       scion knowledge evaluate --help | proposals              judge a proposed fix in its own worktree
Every subcommand takes --root <dir> (default: the current directory).";

/// Schema version this build reads and writes.
pub const SCHEMA_VERSION: u64 = 1;

/// Directory, relative to a project root, that holds knowledge entries.
pub const KNOWLEDGE_DIR: &str = "ai/knowledge";

/// Top-level keys every entry must carry.
pub const REQUIRED_KEYS: &[&str] = &[
    "schema_version",
    "id",
    "version",
    "title",
    "recorded",
    "status",
    "severity",
    "area",
    "reference_host",
    "symptoms",
    "incorrect_initial_assumptions",
    "root_causes",
    "reproduction",
    "remediations",
    "regression_coverage",
    "known_limitations",
    "evidence",
    "scope_note",
];

/// Top-level keys an entry may carry.
pub const OPTIONAL_KEYS: &[&str] = &[
    "measurements",
    "benchmark_methodology",
    "negative_results",
    "diagnostics",
    "superseded_by",
    "supersedes",
    "contradicted_by",
    "incidents",
    "test_receipts",
];

/// Words that make a `verified_by` an inference, not a verification. Checked as whole words.
const HEDGES: &[&str] =
    &["probably", "likely", "presumably", "assumed", "assume", "inferred", "inference", "guess", "guessed", "seems", "apparently", "unverified"];

const STATUSES: &[&str] = &["resolved", "resolved-with-known-limitations", "open"];
const SEVERITIES: &[&str] = &["low", "medium", "high", "critical"];

/// Every entry listed in `ai/knowledge/index.json`, embedded at build time.
const BUNDLED: &[(&str, &str)] = &[
    (
        "0001-build-artifact-lifecycle.json",
        include_str!("../bundled/knowledge/0001-build-artifact-lifecycle.json"),
    ),
    (
        "0002-cross-platform-motion-runtime.json",
        include_str!("../bundled/knowledge/0002-cross-platform-motion-runtime.json"),
    ),
    (
        "0003-atomic-build-coordination.json",
        include_str!("../bundled/knowledge/0003-atomic-build-coordination.json"),
    ),
    (
        "0004-toolchain-portability.json",
        include_str!("../bundled/knowledge/0004-toolchain-portability.json"),
    ),
    (
        "0005-exit-transitions.json",
        include_str!("../bundled/knowledge/0005-exit-transitions.json"),
    ),
    (
        "0006-motion-frame-allocations.json",
        include_str!("../bundled/knowledge/0006-motion-frame-allocations.json"),
    ),
    (
        "0007-agent-workflow.json",
        include_str!("../bundled/knowledge/0007-agent-workflow.json"),
    ),
    (
        "0008-gesture-edges-on-suspend.json",
        include_str!("../bundled/knowledge/0008-gesture-edges-on-suspend.json"),
    ),
    (
        "0009-first-ios-acceptance-run.json",
        include_str!("../bundled/knowledge/0009-first-ios-acceptance-run.json"),
    ),
    (
        "0010-motion-resting-pose.json",
        include_str!("../bundled/knowledge/0010-motion-resting-pose.json"),
    ),
    (
        "0011-release-evidence-names-its-binary.json",
        include_str!("../bundled/knowledge/0011-release-evidence-names-its-binary.json"),
    ),
    (
        "0012-acceptance-judged-hidden-text.json",
        include_str!("../bundled/knowledge/0012-acceptance-judged-hidden-text.json"),
    ),
    (
        "0013-scale-change-invalidation.json",
        include_str!("../bundled/knowledge/0013-scale-change-invalidation.json"),
    ),
    (
        "0014-touch-ownership-per-touch.json",
        include_str!("../bundled/knowledge/0014-touch-ownership-per-touch.json"),
    ),
    (
        "0015-stale-artifacts-after-a-failed-build.json",
        include_str!("../bundled/knowledge/0015-stale-artifacts-after-a-failed-build.json"),
    ),
    (
        "0016-rebuild-lost-the-tap.json",
        include_str!("../bundled/knowledge/0016-rebuild-lost-the-tap.json"),
    ),
    (
        "0017-scrolled-content-drawn-outside.json",
        include_str!("../bundled/knowledge/0017-scrolled-content-drawn-outside.json"),
    ),
    (
        "0018-advisory-exemptions.json",
        include_str!("../bundled/knowledge/0018-advisory-exemptions.json"),
    ),
    (
        "0019-agent-token-cost.json",
        include_str!("../bundled/knowledge/0019-agent-token-cost.json"),
    ),
    (
        "0020-jdk-that-does-not-start.json",
        include_str!("../bundled/knowledge/0020-jdk-that-does-not-start.json"),
    ),
    (
        "0021-ota-power-cut.json",
        include_str!("../bundled/knowledge/0021-ota-power-cut.json"),
    ),
    (
        "0022-ignored-files-in-a-worktree.json",
        include_str!("../bundled/knowledge/0022-ignored-files-in-a-worktree.json"),
    ),
    (
        "0023-security-controls-without-a-test.json",
        include_str!("../bundled/knowledge/0023-security-controls-without-a-test.json"),
    ),
    (
        "0024-signing-recorder-never-ran.json",
        include_str!("../bundled/knowledge/0024-signing-recorder-never-ran.json"),
    ),
    (
        "0025-benchmark-refused-correct-apps.json",
        include_str!("../bundled/knowledge/0025-benchmark-refused-correct-apps.json"),
    ),
    (
        "0026-units-of-earlier-sources.json",
        include_str!("../bundled/knowledge/0026-units-of-earlier-sources.json"),
    ),
    (
        "0027-layout-engine-in-every-program.json",
        include_str!("../bundled/knowledge/0027-layout-engine-in-every-program.json"),
    ),
    (
        "0028-ios-dark-mode-missed-during-flush.json",
        include_str!("../bundled/knowledge/0028-ios-dark-mode-missed-during-flush.json"),
    ),
    (
        "0029-input-inside-a-flush.json",
        include_str!("../bundled/knowledge/0029-input-inside-a-flush.json"),
    ),
    (
        "0030-ios-scroll-from-code-unreported.json",
        include_str!("../bundled/knowledge/0030-ios-scroll-from-code-unreported.json"),
    ),
    (
        "0031-one-ingress-for-native-callbacks.json",
        include_str!("../bundled/knowledge/0031-one-ingress-for-native-callbacks.json"),
    ),
    (
        "0032-dangling-cfg-dropped-a-jni-export.json",
        include_str!("../bundled/knowledge/0032-dangling-cfg-dropped-a-jni-export.json"),
    ),
    (
        "0033-scion-dev-without-a-network.json",
        include_str!("../bundled/knowledge/0033-scion-dev-without-a-network.json"),
    ),
    (
        "0034-local-model-failure-mechanisms.json",
        include_str!("../bundled/knowledge/0034-local-model-failure-mechanisms.json"),
    ),
    (
        "0035-doctest-out-dir-missing.json",
        include_str!("../bundled/knowledge/0035-doctest-out-dir-missing.json"),
    ),
    (
        "0036-benchmark-closure-two-models.json",
        include_str!("../bundled/knowledge/0036-benchmark-closure-two-models.json"),
    ),
    (
        "0037-typed-plans-that-did-not-compile.json",
        include_str!("../bundled/knowledge/0037-typed-plans-that-did-not-compile.json"),
    ),
    (
        "0038-typed-plans-checked-by-an-oracle.json",
        include_str!("../bundled/knowledge/0038-typed-plans-checked-by-an-oracle.json"),
    ),
    (
        "0039-storage-exhausted-by-changed-builds.json",
        include_str!("../bundled/knowledge/0039-storage-exhausted-by-changed-builds.json"),
    ),
    (
        "0040-typed-plans-against-a-written-contract.json",
        include_str!("../bundled/knowledge/0040-typed-plans-against-a-written-contract.json"),
    ),
];

/// One loaded knowledge entry.
#[derive(Clone, Debug)]
pub struct Entry {
    /// `NNNN-slug` identifier.
    pub id: String,
    /// Where it came from: `bundled`, or the root-relative path of a project entry.
    pub source: String,
    /// Whether it was reviewed: bundled entries are, a project entry is once the project's
    /// `index.json` lists this version of it.
    pub reviewed: bool,
    /// The entry exactly as recorded.
    pub value: Value,
}

impl Entry {
    fn text(&self, key: &str) -> &str {
        self.value.get(key).and_then(Value::as_str).unwrap_or_default()
    }

    fn strings(&self, key: &str) -> Vec<&str> {
        string_items(self.value.get(key))
    }

    /// Strings at `list[*].field` for each of `fields`.
    fn nested(&self, list: &str, fields: &[&str]) -> Vec<&str> {
        let items = self.value.get(list).and_then(Value::as_array);
        items
            .into_iter()
            .flatten()
            .flat_map(|item| fields.iter().filter_map(|f| item.get(*f).and_then(Value::as_str)))
            .collect()
    }

    fn causes(&self) -> impl Iterator<Item = &Value> {
        self.value.get("root_causes").and_then(Value::as_array).into_iter().flatten()
    }

    /// What replaced this entry or parts of it, one line each. The whole entry comes first.
    fn superseded(&self) -> Vec<String> {
        let whole = replacement(&self.value).map(|by| format!("the whole entry by {by}"));
        let causes = self.causes().filter_map(|c| Some(format!("root cause `{}` by {}", c.get("id")?.as_str()?, replacement(c)?)));
        whole.into_iter().chain(causes).collect()
    }

    /// Sources of evidence against this entry or one of its root causes.
    fn contradicted(&self) -> Vec<String> {
        let lists = std::iter::once(&self.value).chain(self.causes()).filter_map(|v| v.get("contradicted_by")?.as_array());
        lists.flatten().filter_map(|c| c.get("source")?.as_str()).map(str::to_string).collect()
    }

    /// The entry that replaces what `tokens` found here: the whole entry, or the root cause that
    /// matches best.
    fn replaced_by(&self, tokens: &BTreeSet<String>) -> Option<&str> {
        let shared = |cause: &Value| {
            let texts = ["id", "statement", "trigger", "signature"].iter().filter_map(|f| cause.get(*f)?.as_str());
            let words: BTreeSet<String> = texts.flat_map(tokenize).collect();
            tokens.intersection(&words).count()
        };
        replacement(&self.value).or_else(|| {
            // `rev`, because `max_by_key` keeps the last of equals and the first should win.
            let causes: Vec<&Value> = self.causes().collect();
            let best = causes.into_iter().rev().max_by_key(|c| shared(c)).filter(|c| shared(c) > 0)?;
            replacement(best)
        })
    }
}

/// The entry id in `superseded_by`.
fn replacement(value: &Value) -> Option<&str> {
    value.get("superseded_by")?.get("entry")?.as_str()
}

fn string_items(value: Option<&Value>) -> Vec<&str> {
    value.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect()
}

/// The set of entries visible to a command, ordered by id.
#[derive(Clone, Debug, Default)]
pub struct KnowledgeBase {
    /// Loaded entries.
    pub entries: Vec<Entry>,
    /// Project files that could not be used, with the reason. They are reported, never guessed at.
    pub problems: Vec<String>,
}

impl KnowledgeBase {
    /// Loads the bundled entries, then adds `<root>/ai/knowledge/*.json` when it exists. A project
    /// file that differs from the bundled entry of the same id is a problem, not a replacement.
    pub fn load(root: Option<&Path>) -> Self {
        let mut problems = Vec::new();
        let mut by_id: BTreeMap<String, Entry> = BTreeMap::new();
        for (file, text) in BUNDLED {
            match parse_entry(text, "bundled", true) {
                Ok(entry) => {
                    by_id.insert(entry.id.clone(), entry);
                }
                Err(e) => problems.push(format!("bundled {file}: {e}")),
            }
        }
        let listed = root.map(indexed_versions).unwrap_or_default();
        for (rel, text) in root.map(project_files).unwrap_or_default() {
            let parsed = text.and_then(|t| parse_entry(&t, &rel, false)).map(|mut entry| {
                entry.reviewed = listed.contains(&(entry.id.clone(), entry.text("version").to_string()));
                entry
            });
            match parsed {
                Ok(entry)
                    if by_id
                        .get(&entry.id)
                        .is_some_and(|known| known.source == "bundled") =>
                {
                    if by_id[&entry.id].value != entry.value {
                        problems.push(format!(
                            "{rel}: `{}` is a bundled entry, which is kept",
                            entry.id
                        ));
                    }
                }
                Ok(entry) => {
                    by_id.insert(entry.id.clone(), entry);
                }
                Err(e) => problems.push(format!("{rel}: {e}")),
            }
        }
        Self { entries: by_id.into_values().collect(), problems }
    }

    /// Finds an entry by full id or by its four-digit number, a bundled one first.
    pub fn find(&self, id: &str) -> Option<&Entry> {
        let mut matching = self
            .entries
            .iter()
            .filter(|e| e.id == id || e.id.split('-').next() == Some(id));
        matching
            .clone()
            .find(|e| e.source == "bundled")
            .or_else(|| matching.next())
    }

    /// Ids of entries that declare `diagnostic` in their `diagnostics` list.
    pub fn declaring(&self, diagnostic: &str) -> Vec<String> {
        self.entries
            .iter()
            .filter(|e| e.strings("diagnostics").contains(&diagnostic))
            .map(|e| e.id.clone())
            .collect()
    }

    /// Ids of entries recorded from the saved incident `fingerprint`.
    pub fn with_incident(&self, fingerprint: &str) -> Vec<String> {
        self.entries.iter().filter(|e| e.strings("incidents").contains(&fingerprint)).map(|e| e.id.clone()).collect()
    }

    /// Ranks entries against `query`. Highest score first; equal scores order by id. What replaced a
    /// match ranks above it, also when its own text does not match.
    pub fn search(&self, query: &Query) -> Vec<Hit> {
        let tokens: BTreeSet<String> = tokenize(&query.text).into_iter().collect();
        let mut hits: Vec<Hit> = self
            .entries
            .iter()
            .filter(|e| {
                query.area.as_deref().is_none_or(|a| e.strings("area").iter().any(|x| x.eq_ignore_ascii_case(a)))
            })
            .filter_map(|e| score_entry(e, &tokens, query))
            .collect();
        let replaced = self.lift_replacements(&mut hits, &tokens);
        hits.sort_by(|a, b| {
            let old = |hit: &Hit| replaced.contains(&hit.id);
            b.score.cmp(&a.score).then_with(|| old(a).cmp(&old(b))).then_with(|| a.id.cmp(&b.id))
        });
        hits.truncate(query.limit.max(1));
        hits
    }

    /// Gives each replacement at least the score of what it replaces and returns the ids of the
    /// replaced hits. Only the old entry can name its replacement, so a project file cannot demote a
    /// bundled entry.
    fn lift_replacements(&self, hits: &mut Vec<Hit>, tokens: &BTreeSet<String>) -> BTreeSet<String> {
        let mut replaced = BTreeSet::new();
        // Scores only rise and the hits are finite, so this also ends for a cycle in a project file.
        let mut at = 0;
        while at < hits.len() {
            let (old, score) = (hits[at].id.clone(), hits[at].score);
            at += 1;
            let entry = self.entries.iter().find(|e| e.id == old);
            let new = entry.and_then(|e| e.replaced_by(tokens)).and_then(|id| self.entries.iter().find(|e| e.id == id));
            let Some(new) = new.filter(|e| e.id != old) else { continue };
            replaced.insert(old.clone());
            let why = Why { section: "supersedes", terms: vec![old.clone()], excerpt: format!("replaces what matched in {old}") };
            match hits.iter().position(|h| h.id == new.id) {
                Some(known) if hits[known].score >= score => {}
                Some(known) => {
                    hits[known].score = score;
                    hits[known].why.insert(0, why);
                    at = at.min(known);
                }
                None => hits.push(new_hit(new, score, tokens.iter().cloned().collect(), vec![why])),
            }
        }
        replaced
    }
}

fn new_hit(entry: &Entry, score: u32, unmatched: Vec<String>, why: Vec<Why>) -> Hit {
    Hit {
        id: entry.id.clone(),
        source: entry.source.clone(),
        reviewed: entry.reviewed,
        title: entry.text("title").to_string(),
        status: entry.text("status").to_string(),
        superseded: entry.superseded(),
        contradicted_by: entry.contradicted(),
        score,
        unmatched,
        why,
    }
}

/// `(id, version)` of each row in the project's `index.json`.
fn indexed_versions(root: &Path) -> BTreeSet<(String, String)> {
    let text = root.join(KNOWLEDGE_DIR).join("index.json").canonicalize().ok().and_then(|path| {
        let inside = root.canonicalize().is_ok_and(|root| path.starts_with(root));
        inside.then(|| fs::read_to_string(path).ok()).flatten()
    });
    let index: Value = text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let rows = index.get("entries").and_then(Value::as_array).into_iter().flatten();
    rows.filter_map(|r| Some((r.get("id")?.as_str()?.to_string(), r.get("version")?.as_str()?.to_string()))).collect()
}

/// `(root-relative path, contents)` of each project entry, in name order. A symlink that leaves
/// the root is refused, so an MCP client cannot read outside `--root` through one.
fn project_files(root: &Path) -> Vec<(String, Result<String, String>)> {
    let Ok(real_root) = root.canonicalize() else { return Vec::new() };
    let Ok(dir) = fs::read_dir(real_root.join(KNOWLEDGE_DIR)) else { return Vec::new() };
    let mut names: Vec<String> = dir
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".json") && n != "index.json")
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|name| {
            let rel = format!("{KNOWLEDGE_DIR}/{name}");
            let text = match real_root.join(&rel).canonicalize() {
                Ok(real) if real.starts_with(&real_root) => {
                    fs::read_to_string(&real).map_err(|e| e.to_string())
                }
                Ok(_) => Err("symlink leaves the project root".to_string()),
                Err(e) => Err(e.to_string()),
            };
            (rel, text)
        })
        .collect()
}

fn parse_entry(text: &str, source: &str, reviewed: bool) -> Result<Entry, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    let id = value.get("id").and_then(Value::as_str).ok_or("missing string `id`")?.to_string();
    let schema = value.get("schema_version").and_then(Value::as_u64);
    if schema != Some(SCHEMA_VERSION) {
        return Err(format!("unsupported schema_version (this CLI reads {SCHEMA_VERSION})"));
    }
    Ok(Entry { id, source: source.to_string(), reviewed, value })
}

/// A knowledge search.
#[derive(Clone, Debug)]
pub struct Query {
    /// Symptom text; may be empty when `area` or `diagnostic` is set.
    pub text: String,
    /// Keep only entries in this area.
    pub area: Option<String>,
    /// A diagnostic id from `scion diagnose`, matched against its linked entries.
    pub diagnostic: Option<String>,
    /// Maximum hits returned (at least one).
    pub limit: usize,
}

impl Default for Query {
    fn default() -> Self {
        Self { text: String::new(), area: None, diagnostic: None, limit: 3 }
    }
}

/// Why an entry matched, for one section of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Why {
    /// Section that matched.
    pub section: &'static str,
    /// Query terms found there.
    pub terms: Vec<String>,
    /// The best matching text in that section, shortened.
    pub excerpt: String,
}

/// One ranked search hit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Hit {
    /// Entry id.
    pub id: String,
    /// Where the entry came from: `bundled`, or the root-relative path of a project entry.
    pub source: String,
    /// See [`Entry::reviewed`].
    pub reviewed: bool,
    /// Entry title.
    pub title: String,
    /// Recorded status.
    pub status: String,
    /// Parts of the entry that newer knowledge replaced.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub superseded: Vec<String>,
    /// Sources of evidence against the entry.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub contradicted_by: Vec<String>,
    /// Rank score: the sum over query terms of the heaviest section each appears in.
    pub score: u32,
    /// Query terms found nowhere in the entry.
    pub unmatched: Vec<String>,
    /// The reasons for the match, heaviest section first.
    pub why: Vec<Why>,
}

const SCORE_DIAGNOSTIC: u32 = 100;
const SCORE_AREA_FILTER: u32 = 1;

/// Words that appear in nearly every failure report and so say nothing about which one it is.
const STOPWORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "by", "can", "could", "did", "do", "does", "error", "fail", "failed", "for",
    "from", "has", "i", "in", "is", "it", "its", "my", "never", "no", "not", "of", "on", "or", "so", "that", "the", "this", "to",
    "was", "when", "why", "with",
];

fn tokenize(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|t| t.len() > 1 && !STOPWORDS.contains(t))
        .map(|t| match t.strip_suffix('s') {
            Some(stem) if stem.len() > 3 && !stem.ends_with('s') => stem.to_string(),
            _ => t.to_string(),
        })
        .collect()
}

fn score_entry(entry: &Entry, tokens: &BTreeSet<String>, query: &Query) -> Option<Hit> {
    let sections: [(&'static str, u32, Vec<&str>); 8] = [
        ("symptoms", 6, entry.strings("symptoms")),
        ("root_causes", 5, entry.nested("root_causes", &["id", "statement", "trigger", "signature"])),
        ("title", 4, vec![entry.text("id"), entry.text("title")]),
        ("area", 4, entry.strings("area")),
        ("remediations", 2, entry.nested("remediations", &["label", "change", "observation", "cause"])),
        (
            "incorrect_initial_assumptions",
            2,
            entry.nested("incorrect_initial_assumptions", &["assumption", "correction"]),
        ),
        ("negative_results", 2, entry.nested("negative_results", &["subject", "finding", "why"])),
        ("known_limitations", 1, entry.strings("known_limitations")),
    ];

    let mut unmatched = tokens.clone();
    let mut score = 0;
    let mut why = Vec::new();
    for (section, weight, texts) in sections {
        // The text sharing the most terms is quoted; the first such text wins a tie.
        let mut best: Option<(usize, &str)> = None;
        let mut found = BTreeSet::new();
        for text in texts {
            let words: BTreeSet<String> = tokenize(text).into_iter().collect();
            let shared: Vec<&String> = tokens.intersection(&words).collect();
            if shared.len() > best.map_or(0, |(n, _)| n) {
                best = Some((shared.len(), text));
            }
            found.extend(shared.into_iter().cloned());
        }
        if let Some((_, text)) = best {
            let fresh = found.iter().filter(|t| unmatched.remove(*t)).count();
            score += weight * u32::try_from(fresh).unwrap_or(u32::MAX / 8);
            why.push(Why { section, terms: found.into_iter().collect(), excerpt: shorten(text, 160) });
        }
    }

    // One shared word out of a whole sentence is coincidence, not a match.
    let matched = tokens.len() - unmatched.len();
    if matched * 3 < tokens.len() || (tokens.len() > 2 && matched < 2) {
        score = 0;
        why.clear();
    }
    if let Some(diagnostic) = &query.diagnostic {
        let linked = crate::diagnose::knowledge_for(diagnostic).contains(&entry.id.as_str())
            || entry.strings("diagnostics").contains(&diagnostic.as_str());
        if linked {
            score += SCORE_DIAGNOSTIC;
            why.insert(
                0,
                Why {
                    section: "diagnostics",
                    terms: vec![diagnostic.clone()],
                    excerpt: "linked to this diagnostic id".to_string(),
                },
            );
        }
    }
    if tokens.is_empty() && query.diagnostic.is_none() && query.area.is_some() {
        score += SCORE_AREA_FILTER;
        why.push(Why {
            section: "area",
            terms: query.area.iter().cloned().collect(),
            excerpt: entry.strings("area").join(", "),
        });
    }
    (score > 0).then(|| new_hit(entry, score, unmatched.into_iter().collect(), why))
}

/// Shortens `text` to `max` characters on one line.
pub(crate) fn shorten(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let mut out: String = flat.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Outcome of validating one entry or a whole knowledge directory.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Validation {
    /// Defects that make the entry unacceptable.
    pub errors: Vec<String>,
    /// Things a reviewer should know that are not defects.
    pub warnings: Vec<String>,
}

impl Validation {
    fn absorb(&mut self, label: &str, other: Self) {
        self.errors.extend(other.errors.into_iter().map(|e| format!("{label}: {e}")));
        self.warnings.extend(other.warnings.into_iter().map(|w| format!("{label}: {w}")));
    }
}

/// Checks an entry's structure against the schema, without touching the filesystem.
pub fn validate_structure(entry: &Value) -> Validation {
    let mut v = Validation::default();
    let Some(map) = entry.as_object() else {
        v.errors.push("entry is not a JSON object".to_string());
        return v;
    };
    for key in REQUIRED_KEYS {
        if !map.contains_key(*key) {
            v.errors.push(format!("missing required key `{key}`"));
        }
    }
    for key in map.keys() {
        if !REQUIRED_KEYS.contains(&key.as_str()) && !OPTIONAL_KEYS.contains(&key.as_str()) {
            v.warnings.push(format!("unknown key `{key}` (kept, not searched)"));
        }
    }

    if map.get("schema_version").is_some_and(|s| s.as_u64() != Some(SCHEMA_VERSION)) {
        v.errors.push(format!("`schema_version` must be {SCHEMA_VERSION}"));
    }
    let text = |key: &str| map.get(key).and_then(Value::as_str).map(str::trim);
    for key in ["id", "version", "title", "recorded", "status", "severity", "scope_note"] {
        if map.contains_key(key) && text(key).is_none_or(str::is_empty) {
            v.errors.push(format!("`{key}` must be a non-empty string"));
        }
    }
    let mut shape = |key: &str, ok: &dyn Fn(&str) -> bool, want: &str| {
        if let Some(value) = text(key).filter(|t| !t.is_empty())
            && !ok(value)
        {
            v.errors.push(format!("`{key}` is `{value}`; expected {want}"));
        }
    };
    shape("id", &is_entry_id, "`NNNN-lower-case-slug`");
    shape("version", &|s| is_dotted(s, '.', &[0, 0, 0]), "`major.minor.patch`");
    shape("recorded", &|s| is_dotted(s, '-', &[4, 2, 2]), "`YYYY-MM-DD`");
    shape("status", &|s| STATUSES.contains(&s), &STATUSES.join(" | "));
    shape("severity", &|s| SEVERITIES.contains(&s), &SEVERITIES.join(" | "));

    if map.get("reference_host").is_some_and(|h| h.as_object().is_none_or(serde_json::Map::is_empty)) {
        v.errors.push("`reference_host` must be a non-empty object describing the environment".to_string());
    }
    for (key, may_be_empty) in
        [("area", false), ("symptoms", false), ("regression_coverage", false), ("known_limitations", true)]
    {
        if let Some(value) = map.get(key) {
            check_strings(key, value, may_be_empty, &mut v.errors);
        }
    }
    if let Some(value) = map.get("diagnostics") {
        check_strings("diagnostics", value, true, &mut v.errors);
    }
    check_objects(map, "incorrect_initial_assumptions", &["assumption", "correction"], true, &mut v.errors);
    check_objects(map, "root_causes", &["id", "statement", "verified_by"], false, &mut v.errors);
    check_objects(map, "evidence", &["path", "contents"], false, &mut v.errors);
    check_objects(map, "remediations", &["label"], false, &mut v.errors);
    check_objects(map, "negative_results", &["subject", "finding"], true, &mut v.errors);
    check_remediations(map, &mut v.errors);
    check_reproduction(map, &mut v.errors);
    if let Some(value) = map.get("incidents") {
        check_strings("incidents", value, true, &mut v.errors);
    }
    check_superseding(map, &mut v.errors);
    check_receipts(map, &mut v.errors);
    check_provenance(map, &mut v);
    // `record` masks what it knows. An entry written by hand has only this.
    if let Some(kind) = secret_in_value(entry) {
        v.errors.push(format!("it still contains {kind}; remove it"));
    }
    v
}

/// A root cause is a verified fact: `verified_by` must say what was run or observed, and a cause
/// with evidence against it must be superseded or the entry must say why it still stands.
fn check_provenance(map: &serde_json::Map<String, Value>, v: &mut Validation) {
    let causes = map.get("root_causes").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object);
    for cause in causes {
        let id = cause.get("id").and_then(Value::as_str).unwrap_or_default();
        let verified = cause.get("verified_by").and_then(Value::as_str).unwrap_or_default();
        let words: Vec<String> = verified.split(|c: char| !c.is_alphabetic()).map(str::to_lowercase).collect();
        if let Some(hedge) = HEDGES.iter().find(|h| words.iter().any(|w| w == *h)) {
            v.errors.push(format!(
                "root cause `{id}`: `verified_by` says `{hedge}`; an inference is recorded as an assumption or a negative result, not as a verified fact"
            ));
        }
        let contradicted = cause.get("contradicted_by").and_then(Value::as_array).is_some_and(|c| !c.is_empty());
        if contradicted && !cause.contains_key("superseded_by") {
            v.warnings.push(format!("root cause `{id}` has evidence against it and is still active (no `superseded_by`)"));
        }
    }
    let contradicted = map.get("contradicted_by").and_then(Value::as_array).is_some_and(|c| !c.is_empty());
    if contradicted && !map.contains_key("superseded_by") {
        v.warnings.push("the entry has evidence against it and is still active (no `superseded_by`)".to_string());
    }
}

fn check_superseding(map: &serde_json::Map<String, Value>, errors: &mut Vec<String>) {
    let causes = map.get("root_causes").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object);
    for part in std::iter::once(map).chain(causes) {
        if let Some(by) = part.get("superseded_by") {
            let text = |key: &str| by.get(key).and_then(Value::as_str).map(str::trim).unwrap_or_default();
            if !is_entry_id(text("entry")) || text("reason").is_empty() {
                errors.push("`superseded_by` needs an `entry` id and a `reason`".to_string());
            }
        }
        check_objects(part, "contradicted_by", &["source", "finding"], false, errors);
    }
    check_objects(map, "supersedes", &["entry", "reason"], false, errors);
    for item in map.get("supersedes").and_then(Value::as_array).into_iter().flatten() {
        let entry = item.get("entry").and_then(Value::as_str).unwrap_or_default().trim();
        if !is_entry_id(entry) {
            errors.push(format!("`supersedes` names `{entry}`, which is not an entry id"));
        }
        if item.get("root_cause").is_some_and(|c| c.as_str().is_none_or(|c| c.trim().is_empty())) {
            errors.push(format!("`supersedes` of `{entry}` has a `root_cause` that is not a non-empty string"));
        }
    }
}

/// A receipt summary must describe a passing run of a test the entry cites.
fn check_receipts(map: &serde_json::Map<String, Value>, errors: &mut Vec<String>) {
    check_objects(map, "test_receipts", &["test", "commit", "command", "seal"], false, errors);
    let cited: Vec<&str> = string_items(map.get("regression_coverage")).into_iter().map(cited_path).collect();
    for receipt in map.get("test_receipts").and_then(Value::as_array).into_iter().flatten() {
        let test = receipt.get("test").and_then(Value::as_str).unwrap_or_default();
        let number = |key: &str| receipt.get(key).and_then(Value::as_i64);
        if !cited.contains(&test) {
            errors.push(format!("`test_receipts` names `{test}`, which `regression_coverage` does not"));
        }
        if number("exit_code") != Some(0) || number("passed").is_none_or(|n| n < 1) {
            errors.push(format!("the receipt for `{test}` does not show a passing test"));
        }
    }
}

/// Checks that what `entry` names as its replacement exists, and that following replacements ends.
fn check_replacements<'a>(entry: &'a Value, find: &dyn Fn(&str) -> Option<&'a Value>) -> Vec<String> {
    let id = entry.get("id").and_then(Value::as_str).unwrap_or_default();
    let causes = |v: &'a Value| v.get("root_causes").and_then(Value::as_array).into_iter().flatten();
    let mut errors = Vec::new();
    for part in std::iter::once(entry).chain(causes(entry)) {
        let Some(by) = replacement(part) else { continue };
        let Some(target) = find(by).filter(|_| by != id) else {
            errors.push(format!("`superseded_by` names `{by}`, which is not another entry"));
            continue;
        };
        let cause = part.get("superseded_by").and_then(|s| s.get("root_cause")).and_then(Value::as_str);
        if let Some(cause) = cause.filter(|c| !causes(target).any(|t| t.get("id").and_then(Value::as_str) == Some(c))) {
            errors.push(format!("`superseded_by` names root cause `{cause}`, which {by} does not have"));
        }
    }
    let (mut seen, mut next) = (BTreeSet::from([id]), replacement(entry));
    while let Some(by) = next {
        if !seen.insert(by) {
            errors.push(format!("`superseded_by` leads back to {by}"));
            break;
        }
        next = find(by).and_then(replacement);
    }
    errors.extend(check_supersession_links(entry, find));
    errors
}

/// The items of `supersedes`: `(entry, root_cause)`.
fn supersedes(value: &Value) -> impl Iterator<Item = (&str, Option<&str>)> {
    value.get("supersedes").and_then(Value::as_array).into_iter().flatten().filter_map(|item| {
        Some((item.get("entry")?.as_str()?, item.get("root_cause").and_then(Value::as_str)))
    })
}

/// Supersession is recorded on both sides. The old entry names its replacement in `superseded_by`;
/// the replacement names what it supersedes in `supersedes`, so a reader of the new entry learns
/// which conclusion it withdrew, and so a superseded entry cannot be removed unnoticed.
fn check_supersession_links<'a>(entry: &'a Value, find: &dyn Fn(&str) -> Option<&'a Value>) -> Vec<String> {
    let id = entry.get("id").and_then(Value::as_str).unwrap_or_default();
    let causes = |v: &'a Value| v.get("root_causes").and_then(Value::as_array).into_iter().flatten();
    let cause_id = |c: &'a Value| c.get("id").and_then(Value::as_str);
    let mut errors = Vec::new();
    // Forward: what this entry says is replaced must be acknowledged by the replacement.
    let whole = replacement(entry).map(|by| (by, None));
    let parts = causes(entry).filter_map(|c| Some((replacement(c)?, cause_id(c))));
    for (by, cause) in whole.into_iter().chain(parts) {
        let Some(target) = find(by).filter(|_| by != id) else { continue };
        if !supersedes(target).any(|(old, c)| old == id && c == cause) {
            let what = cause.map_or("the whole entry".to_string(), |c| format!("root cause `{c}`"));
            errors.push(format!("{by} replaces {what} of {id}, but its `supersedes` does not say so"));
        }
    }
    // Backward: what this entry claims to supersede must exist and must point back.
    for (old, cause) in supersedes(entry) {
        if old == id {
            errors.push("`supersedes` names the entry itself".to_string());
            continue;
        }
        let Some(target) = find(old) else {
            errors.push(format!(
                "`supersedes` names `{old}`, which does not exist; a superseded entry is kept with `superseded_by`, never removed"
            ));
            continue;
        };
        let points_back = match cause {
            None => replacement(target) == Some(id),
            Some(c) => causes(target).any(|t| cause_id(t) == Some(c) && replacement(t) == Some(id)),
        };
        if !points_back {
            let what = cause.map_or("the whole entry".to_string(), |c| format!("root cause `{c}`"));
            errors.push(format!("`supersedes` names {what} of {old}, but {old} does not name {id} in `superseded_by`"));
        }
    }
    // A chain of `supersedes` must end.
    let mut seen = BTreeSet::from([id]);
    let mut stack: Vec<&str> = supersedes(entry).map(|(old, _)| old).collect();
    while let Some(next) = stack.pop() {
        if next == id {
            errors.push(format!("`supersedes` leads back to {id}"));
            break;
        }
        if seen.insert(next) {
            stack.extend(find(next).into_iter().flat_map(|v| supersedes(v).map(|(old, _)| old)));
        }
    }
    errors
}

fn is_entry_id(id: &str) -> bool {
    id.split_once('-').is_some_and(|(number, slug)| {
        number.len() == 4
            && number.bytes().all(|b| b.is_ascii_digit())
            && slug.split('-').all(|part| {
                !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            })
    })
}

/// Digits separated by `sep`, one group per width (`0` accepts any width).
fn is_dotted(text: &str, sep: char, widths: &[usize]) -> bool {
    let parts: Vec<&str> = text.split(sep).collect();
    parts.len() == widths.len()
        && parts.iter().zip(widths).all(|(p, w)| {
            !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && (*w == 0 || p.len() == *w)
        })
}

fn check_strings(key: &str, value: &Value, may_be_empty: bool, errors: &mut Vec<String>) {
    match value.as_array() {
        Some(items) if items.iter().all(|i| i.as_str().is_some_and(|s| !s.trim().is_empty())) => {
            if items.is_empty() && !may_be_empty {
                errors.push(format!("`{key}` must not be empty"));
            }
        }
        _ => errors.push(format!("`{key}` must be an array of non-empty strings")),
    }
}

fn check_objects(
    map: &serde_json::Map<String, Value>,
    key: &str,
    fields: &[&str],
    may_be_empty: bool,
    errors: &mut Vec<String>,
) {
    let Some(value) = map.get(key) else { return };
    let Some(items) = value.as_array() else {
        errors.push(format!("`{key}` must be an array of objects"));
        return;
    };
    if items.is_empty() && !may_be_empty {
        errors.push(format!("`{key}` must not be empty"));
    }
    for (i, item) in items.iter().enumerate() {
        for field in fields {
            if item.get(*field).and_then(Value::as_str).is_none_or(|s| s.trim().is_empty()) {
                errors.push(format!("`{key}[{i}].{field}` must be a non-empty string"));
            }
        }
    }
}

fn check_remediations(map: &serde_json::Map<String, Value>, errors: &mut Vec<String>) {
    let Some(items) = map.get("remediations").and_then(Value::as_array) else { return };
    let has = |item: &Value, key: &str| item.get(key).and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty());
    for (i, item) in items.iter().enumerate() {
        if item.get("order").and_then(Value::as_u64).is_none() {
            errors.push(format!("`remediations[{i}].order` must be a positive integer"));
        }
        if !has(item, "change") && !has(item, "observation") {
            errors.push(format!("`remediations[{i}]` needs a `change` or an `observation`"));
        }
    }
    let resolved = map.get("status").and_then(Value::as_str).is_some_and(|s| s.starts_with("resolved"));
    if resolved && !items.iter().any(|i| has(i, "change") && has(i, "verification")) {
        errors.push("a resolved entry needs a remediation with both `change` and `verification`".to_string());
    }
}

fn check_reproduction(map: &serde_json::Map<String, Value>, errors: &mut Vec<String>) {
    let Some(value) = map.get("reproduction") else { return };
    let Some(steps) = value.as_object().filter(|m| !m.is_empty()) else {
        errors.push("`reproduction` must map at least one root-cause id to its steps".to_string());
        return;
    };
    let causes: Vec<&str> = map
        .get("root_causes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| c.get("id").and_then(Value::as_str))
        .collect();
    for (cause, list) in steps {
        if !causes.contains(&cause.as_str()) {
            errors.push(format!("`reproduction.{cause}` names no entry in `root_causes`"));
        }
        check_strings(&format!("reproduction.{cause}"), list, false, errors);
    }
}

/// Checks that the files and regression tests an entry cites exist under `root`.
///
/// Evidence outside the repository (`~/…`) is reported as a warning because another machine
/// cannot check it.
pub fn validate_references(entry: &Value, root: &Path, sources: &TestIndex) -> Validation {
    let mut v = Validation::default();
    let paths = entry.get("evidence").and_then(Value::as_array).into_iter().flatten();
    for path in paths.filter_map(|e| e.get("path").and_then(Value::as_str)) {
        if path.starts_with("~/") || Path::new(path).is_absolute() {
            v.warnings.push(format!("evidence `{path}` is outside the repository and was not checked"));
        } else if path.split('/').any(|c| c == "..") || !root.join(path).exists() {
            v.errors.push(format!("evidence `{path}` does not exist"));
        }
    }
    for cited in string_items(entry.get("regression_coverage")) {
        if let Err(e) = sources.resolve(cited, root) {
            v.errors.push(e);
        }
    }
    v
}

/// The `#[test]` functions under a root, by name, for resolving regression citations.
#[derive(Clone, Debug, Default)]
pub struct TestIndex {
    tests: BTreeMap<String, Vec<String>>,
}

impl TestIndex {
    /// Indexes every `#[test]` function in the `.rs` files under `root`.
    pub fn scan(root: &Path) -> Self {
        let mut index = Self::default();
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let Ok(kind) = entry.file_type() else { continue };
                if kind.is_dir() {
                    if !name.starts_with('.') && name != "target" && name != "node_modules" {
                        stack.push(entry.path());
                    }
                } else if kind.is_file() && name.ends_with(".rs") {
                    let path = entry.path();
                    let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                    index.add_file(&rel, &fs::read_to_string(&path).unwrap_or_default());
                }
            }
        }
        index
    }

    fn add_file(&mut self, rel: &str, text: &str) {
        let mut armed = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with("#[test]") || line.starts_with("#[tokio::test") {
                armed = true;
            } else if armed && let Some(name) = function_name(line) {
                self.tests.entry(name.to_string()).or_default().push(rel.to_string());
                armed = false;
            }
        }
    }

    /// Every file that has the test `cited`, by the first part of its name. A citation that means one test finds one.
    pub(crate) fn files_of(&self, cited: &str) -> BTreeSet<&str> {
        let (scope, name) = cited.rsplit_once("::").unwrap_or_default();
        self.tests.get(name).into_iter().flatten().filter(|file| is_module_of(scope, file)).map(String::as_str).collect()
    }

    /// Resolves a citation such as `storage::tests::name — why`, `web_tests::name`,
    /// `crates/x/tests/y.rs::name` or the path of a source file or script that tests.
    ///
    /// # Errors
    /// When no such test (or file) exists.
    pub fn resolve(&self, cited: &str, root: &Path) -> Result<String, String> {
        let path = cited.split_whitespace().next().unwrap_or_default().trim_matches('`').trim_end_matches([',', ';', '.']);
        let Some((scope, name)) = path.rsplit_once("::") else {
            let runs = [".rs", ".py", ".sh"].iter().any(|ext| path.ends_with(ext));
            let file = runs && path.contains('/') && !path.split('/').any(|c| c == "..") && root.join(path).is_file();
            return if file {
                Ok(path.to_string())
            } else {
                Err(format!("regression test `{path}` is neither `module::test_name` nor an existing .rs, .py or .sh file"))
            };
        };
        let files = self.tests.get(name).map(Vec::as_slice).unwrap_or_default();
        let hit = files.iter().find(|file| is_module_of(scope, file));
        match (hit, files.first()) {
            (Some(file), _) => Ok(file.clone()),
            (None, Some(other)) => Err(format!("regression test `{path}`: `{name}` exists, but in {other}")),
            (None, None) => Err(format!("regression test `{path}` does not exist")),
        }
    }
}

/// Whether the first part of `scope` is `file`, or the name of it, of a directory it is in or of its crate.
fn is_module_of(scope: &str, file: &str) -> bool {
    let module = scope.split("::").next().unwrap_or_default();
    if module.contains('/') {
        return file == module;
    }
    let wanted = module.replace('_', "-");
    file.split('/').any(|part| part.trim_end_matches(".rs").replace('_', "-") == wanted)
}

pub(crate) fn function_name(line: &str) -> Option<&str> {
    let rest = line.split_once("fn ").filter(|(before, _)| {
        before.split_whitespace().all(|w| matches!(w, "async") || w.starts_with("pub"))
    })?;
    rest.1.split(['(', '<']).next().map(str::trim)
}

/// Validates `<root>/ai/knowledge`: every entry, its references, and the index.
///
/// An entry the index does not list yet is a warning (it is waiting for review); an index row that
/// disagrees with its entry is an error.
///
/// # Errors
/// When the directory or its index cannot be read.
pub fn validate_directory(root: &Path) -> Result<Validation, String> {
    let index_path = root.join(KNOWLEDGE_DIR).join("index.json");
    let index_text = match fs::read_to_string(&index_path) {
        // A project has no index before its first entry is reviewed. This repository always has one.
        Err(e)
            if e.kind() == std::io::ErrorKind::NotFound
                && !crate::api_index::is_framework_checkout(root)
                && !project_files(root).is_empty() =>
        {
            "{}".to_string()
        }
        read => read.map_err(|e| format!("read {}: {e}", index_path.display()))?,
    };
    let index: Value = serde_json::from_str(&index_text).map_err(|e| format!("index.json: {e}"))?;
    let tests = TestIndex::scan(root);
    let mut v = Validation::default();
    let mut entries: BTreeMap<String, Value> = BTreeMap::new();
    let mut numbers: BTreeMap<String, String> = BTreeMap::new();

    for (rel, text) in project_files(root) {
        let file = rel.rsplit('/').next().unwrap_or(&rel).to_string();
        let parsed = text.and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string()));
        let value = match parsed {
            Ok(value) => value,
            Err(e) => {
                v.errors.push(format!("{file}: {e}"));
                continue;
            }
        };
        v.absorb(&file, validate_structure(&value));
        v.absorb(&file, validate_references(&value, root, &tests));
        if value.get("id").and_then(Value::as_str) != file.strip_suffix(".json") {
            v.errors.push(format!("{file}: `id` must equal the file name without `.json`"));
        }
        let number = file.split('-').next().unwrap_or_default().to_string();
        if let Some(other) = numbers.insert(number.clone(), file.clone()) {
            v.errors.push(format!("{file}: number {number} is already used by {other}"));
        }
        entries.insert(file, value);
    }

    let bundled = KnowledgeBase::load(None);
    let by_id = |id: &str| entries.get(&format!("{id}.json")).or_else(|| bundled.find(id).map(|e| &e.value));
    for (file, value) in &entries {
        v.errors.extend(check_replacements(value, &by_id).into_iter().map(|e| format!("{file}: {e}")));
    }
    v.errors.extend(check_active_conclusions(entries.values()));

    let mut listed = BTreeSet::new();
    for row in index.get("entries").and_then(Value::as_array).into_iter().flatten() {
        let file = row.get("file").and_then(Value::as_str).unwrap_or_default();
        if !listed.insert(file.to_string()) {
            v.errors.push(format!("index.json lists {file} twice"));
        }
        let Some(entry) = entries.get(file) else {
            v.errors.push(format!("index.json lists `{file}`, which is missing or unreadable"));
            continue;
        };
        for key in ["id", "version", "recorded", "status", "area"] {
            if row.get(key) != entry.get(key) {
                v.errors.push(format!("index.json `{key}` for {file} disagrees with the entry"));
            }
        }
        if row.get("summary").and_then(Value::as_str).is_none_or(|s| s.trim().is_empty()) {
            v.errors.push(format!("index.json has no summary for {file}"));
        }
    }
    for file in entries.keys().filter(|f| !listed.contains(*f)) {
        v.warnings.push(format!("{file} is not in index.json yet"));
    }
    Ok(v)
}

/// Two active entries must not conclude the same root cause: the later one supersedes the earlier,
/// or it is one conclusion recorded twice. A cause that is superseded, or belongs to a superseded
/// entry, is history and does not count.
fn check_active_conclusions<'a>(entries: impl Iterator<Item = &'a Value>) -> Vec<String> {
    let mut active: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for entry in entries {
        if replacement(entry).is_some() {
            continue;
        }
        let id = entry.get("id").and_then(Value::as_str).unwrap_or_default();
        let causes = entry.get("root_causes").and_then(Value::as_array).into_iter().flatten();
        for cause in causes.filter(|c| replacement(c).is_none()) {
            if let Some(cause_id) = cause.get("id").and_then(Value::as_str) {
                active.entry(cause_id).or_default().push(id);
            }
        }
    }
    active
        .into_iter()
        .filter(|(_, ids)| ids.len() > 1)
        .map(|(cause, ids)| {
            format!(
                "root cause `{cause}` is an active conclusion of {}; one must supersede the other",
                ids.join(" and ")
            )
        })
        .collect()
}

/// A blank entry to fill in. It deliberately fails validation until every section is real.
pub fn template() -> Value {
    json!({
        "schema_version": SCHEMA_VERSION,
        "version": "1.0.0",
        "title": "",
        "recorded": "",
        "status": "resolved",
        "severity": "",
        "area": [],
        "reference_host": {},
        "symptoms": [],
        "incorrect_initial_assumptions": [],
        "root_causes": [{ "id": "", "statement": "", "verified_by": "" }],
        "reproduction": {},
        "remediations": [{ "order": 1, "label": "", "change": "", "verification": "" }],
        "measurements": { "before": {}, "after": {} },
        "negative_results": [],
        "diagnostics": [],
        "regression_coverage": [],
        "known_limitations": [],
        "evidence": [{ "path": "", "contents": "" }],
        "scope_note": "A durable record for agents and humans to read. It confers no authority to modify the framework autonomously."
    })
}

/// What `record` wrote, or would write.
#[derive(Clone, Debug, Serialize)]
pub struct Recorded {
    /// Root-relative path of the new entry.
    pub path: String,
    /// `false` for a dry run.
    pub written: bool,
    /// Reviewer notes from validation.
    pub warnings: Vec<String>,
    /// The row a reviewer may add to `index.json`. `record` never edits the index.
    pub proposed_index_entry: Value,
}

/// Masks credentials in every string of a draft, which may quote a log.
fn mask_strings(value: &mut Value) {
    match value {
        Value::String(text) => *text = mask_secrets(text),
        Value::Array(items) => items.iter_mut().for_each(mask_strings),
        Value::Object(map) => {
            for (key, item) in map.iter_mut() {
                match item {
                    Value::String(text) if names_a_secret(key) => {
                        *text = "*".repeat(text.chars().count())
                    }
                    other => mask_strings(other),
                }
            }
        }
        _ => {}
    }
}

/// Validates `draft` and writes it as one new file under `ai/knowledge/`, credentials masked.
///
/// The draft must carry a reproduction, evidence that exists in the project and a regression test
/// that exists in the project. A `resolved` status also needs a passing receipt for every cited test on
/// the current commit (see [`crate::receipts`]); `open` needs none. A missing `id` is assigned as the next free number plus a slug of
/// the title. An existing file is never overwritten.
///
/// # Errors
/// When the workspace is read-only, the draft is incomplete, or the file cannot be created.
pub fn record(ws: &Workspace, draft: &Value, dry_run: bool) -> Result<Recorded, String> {
    record_with(ws, draft, dry_run, &ReceiptStore::default())
}

/// [`record`] with receipts from `receipts` instead of `~/.scion/receipts`.
///
/// # Errors
/// As for [`record`].
pub fn record_with(ws: &Workspace, draft: &Value, dry_run: bool, receipts: &ReceiptStore) -> Result<Recorded, String> {
    if ws.is_read_only() && !dry_run {
        return Err("workspace is read-only: knowledge record is disabled".to_string());
    }
    let mut entry = draft.clone();
    mask_strings(&mut entry);
    let kb = KnowledgeBase::load(Some(ws.root()));
    if let Some(map) = entry.as_object_mut()
        && !map.contains_key("id")
    {
        let title = map.get("title").and_then(Value::as_str).unwrap_or_default();
        map.insert("id".to_string(), json!(format!("{:04}-{}", next_number(&kb, ws.root()), slug(title))));
    }
    let mut v = validate_structure(&entry);
    let refs = validate_references(&entry, ws.root(), &TestIndex::scan(ws.root()));
    v.errors.extend(refs.errors);
    v.warnings.extend(refs.warnings);
    let in_repo = entry.get("evidence").and_then(Value::as_array).into_iter().flatten().any(|e| {
        e.get("path").and_then(Value::as_str).is_some_and(|p| !p.starts_with("~/") && !Path::new(p).is_absolute())
    });
    if !in_repo {
        v.errors.push("at least one `evidence` path must be inside the project".to_string());
    }
    let id = entry.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    if entry.get("test_receipts").is_some() {
        v.errors.push("`test_receipts` is filled in from the stored receipts and cannot be given".to_string());
    }
    v.errors.extend(check_replacements(&entry, &|id| kb.entries.iter().find(|e| e.id == id).map(|e| &e.value)));
    if entry.get("status").and_then(Value::as_str).is_some_and(|s| s.starts_with("resolved")) {
        let cited = string_items(entry.get("regression_coverage"));
        for file in cited.iter().map(|c| cited_path(c)).filter(|c| !c.contains("::")) {
            v.warnings.push(format!("`{file}` is a file: nothing shows that it was run"));
        }
        match receipts.proofs(ws.root(), &cited) {
            Ok(proofs) => entry["test_receipts"] = Value::Array(proofs),
            Err(missing) => v.errors.extend(missing),
        }
    }
    if let Some(taken) = id.split('-').next().and_then(|n| kb.find(n)) {
        v.errors.push(format!("number already used by {}; omit `id` to get the next one", taken.id));
    }
    if !v.errors.is_empty() {
        return Err(format!("entry refused:\n  - {}", v.errors.join("\n  - ")));
    }

    let path = format!("{KNOWLEDGE_DIR}/{id}.json");
    if !dry_run {
        let target = ws.resolve(&path)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create {KNOWLEDGE_DIR}: {e}"))?;
        }
        let mut text = serde_json::to_string_pretty(&entry).map_err(|e| e.to_string())?;
        text.push('\n');
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(|e| format!("create {path}: {e}"))?;
        file.write_all(text.as_bytes()).map_err(|e| format!("write {path}: {e}"))?;
    }
    let field = |key: &str| entry.get(key).cloned().unwrap_or(Value::Null);
    let summary = string_items(entry.get("symptoms")).first().copied().unwrap_or_default().to_string();
    Ok(Recorded {
        proposed_index_entry: json!({
            "id": id,
            "file": format!("{id}.json"),
            "version": field("version"),
            "recorded": field("recorded"),
            "status": field("status"),
            "area": field("area"),
            "summary": summary,
        }),
        path,
        written: !dry_run,
        warnings: v.warnings,
    })
}

/// One past the highest number in use, counting project files that failed to load.
fn next_number(kb: &KnowledgeBase, root: &Path) -> u32 {
    let loaded = kb.entries.iter().map(|e| e.id.clone());
    let on_disk = project_files(root).into_iter().filter_map(|(rel, _)| rel.rsplit('/').next().map(str::to_string));
    loaded.chain(on_disk).filter_map(|n| n.split('-').next()?.parse::<u32>().ok()).max().unwrap_or(0) + 1
}

fn slug(title: &str) -> String {
    let words: Vec<String> = title
        .to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(6)
        .map(str::to_string)
        .collect();
    words.join("-")
}

/// Where an entry came from and whether it was reviewed.
fn source_label(source: &str, reviewed: bool) -> String {
    format!("{source}, {}", if reviewed { "reviewed" } else { "NOT REVIEWED" })
}

/// The entry as recorded, plus a `provenance` object with its source, review state and what was
/// superseded.
pub fn show_json(entry: &Entry) -> Value {
    let mut out = entry.value.clone();
    if let Some(map) = out.as_object_mut() {
        map.insert(
            "provenance".to_string(),
            json!({
                "source": entry.source, "reviewed": entry.reviewed,
                "superseded": entry.superseded(), "contradicted_by": entry.contradicted(),
            }),
        );
    }
    out
}

/// Compact plain-text view of an entry: what it looked like, why, what fixed it, what remains.
pub fn render_entry(entry: &Entry) -> String {
    let mut out = format!(
        "{}  [{}]  {}\n{}\n",
        entry.id,
        entry.text("status"),
        source_label(&entry.source, entry.reviewed),
        entry.text("title")
    );
    let mut section = |title: &str, lines: Vec<String>| {
        if !lines.is_empty() {
            out.push_str(&format!("\n{title}\n"));
            for line in lines {
                out.push_str(&format!("  - {line}\n"));
            }
        }
    };
    let owned = |items: Vec<&str>| items.into_iter().map(str::to_string).collect::<Vec<_>>();
    let pairs = |list: &str, a: &str, b: &str| -> Vec<String> {
        let items = entry.value.get(list).and_then(Value::as_array);
        items
            .into_iter()
            .flatten()
            .filter_map(|i| Some(format!("{}: {}", i.get(a)?.as_str()?, i.get(b)?.as_str()?)))
            .collect()
    };
    section("Superseded", entry.superseded());
    section("Evidence against it", entry.contradicted());
    section("Symptoms", owned(entry.strings("symptoms")));
    let open = entry.text("status") == "open";
    section(if open { "Proposed root causes, not verified" } else { "Verified root causes" }, pairs("root_causes", "id", "statement"));
    section("Corrections", pairs("remediations", "label", "change"));
    section("Regression tests", owned(entry.strings("regression_coverage")));
    let receipts = pairs("test_receipts", "test", "commit");
    if receipts.is_empty() && !open {
        section("Test receipts", vec!["none: recorded before receipts existed, so no run is tied to a commit".to_string()]);
    } else {
        section("Test receipts, by commit", receipts);
    }
    section("Remaining limitations", owned(entry.strings("known_limitations")));
    out
}

/// What a failure's knowledge entry gives an agent on the spot: the fix and how it was verified,
/// the tests, the receipts (or `none`), and the entry's standing. Built from the entry alone; a
/// fraction of `show`, and never a step that is applied.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Card {
    /// Entry id.
    pub id: String,
    /// The entry's own status word.
    pub status: String,
    /// `bundled`, or the project path.
    pub source: String,
    /// Listed by an index at this version.
    pub reviewed: bool,
    /// Title.
    pub title: String,
    /// What replaced this entry or a part of it, if anything.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub superseded: Vec<String>,
    /// Evidence against it that has not superseded it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub contradicted_by: Vec<String>,
    /// `label`, `change`, `verification` of each correction, shortened.
    pub fixes: Vec<CardFix>,
    /// Cited regression tests.
    pub regression_tests: Vec<String>,
    /// `test: commit` for each receipt; empty means none is recorded.
    pub receipts: Vec<String>,
    /// The command for the whole entry.
    pub show: String,
}

/// One correction on a card.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CardFix {
    /// Short name.
    pub label: String,
    /// What changed (or was observed), shortened.
    pub change: String,
    /// How it was verified, shortened; empty when the entry has none.
    pub verification: String,
}

/// The card of one entry.
#[must_use]
pub fn card(entry: &Entry) -> Card {
    let fixes = entry
        .value
        .get("remediations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|r| {
            let text = |k: &str| r.get(k).and_then(Value::as_str).unwrap_or_default();
            let change = if text("change").is_empty() { text("observation") } else { text("change") };
            CardFix { label: text("label").to_string(), change: shorten(change, 300), verification: shorten(text("verification"), 200) }
        })
        .collect();
    let receipts = entry
        .value
        .get("test_receipts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|r| Some(format!("{}: {}", r.get("test")?.as_str()?, r.get("commit")?.as_str()?)))
        .collect();
    Card {
        id: entry.id.clone(),
        status: entry.text("status").to_string(),
        source: entry.source.clone(),
        reviewed: entry.reviewed,
        title: entry.text("title").to_string(),
        superseded: entry.superseded(),
        contradicted_by: entry.contradicted(),
        fixes,
        regression_tests: entry.strings("regression_coverage").into_iter().map(|t| cited_path(t).to_string()).collect(),
        receipts,
        show: format!("scion knowledge show {}", entry.id),
    }
}

impl KnowledgeBase {
    /// Cards for the entries named, in order, each once. A wholly superseded entry brings the card
    /// of its replacement after its own, so the agent sees both the old conclusion and the new.
    #[must_use]
    pub fn cards_for(&self, ids: &[String]) -> Vec<Card> {
        let mut out: Vec<Card> = Vec::new();
        let mut want: Vec<String> = ids.to_vec();
        let mut at = 0;
        while at < want.len() {
            let id = want[at].clone();
            at += 1;
            let Some(entry) = self.find(&id) else { continue };
            if out.iter().any(|c| c.id == entry.id) {
                continue;
            }
            if let Some(by) = replacement(&entry.value)
                && !want.iter().any(|w| w == by)
            {
                want.push(by.to_string());
            }
            out.push(card(entry));
        }
        out
    }
}

/// The cards as text, one block each.
#[must_use]
pub fn render_cards(cards: &[Card]) -> String {
    let mut out = String::new();
    for c in cards {
        let _ = writeln!(out, "knowledge: {}  [{}, {}{}]", c.id, c.status, c.source, if c.reviewed { ", reviewed" } else { ", unreviewed" });
        let _ = writeln!(out, "  {}", c.title);
        for s in &c.superseded {
            let _ = writeln!(out, "  superseded: {s}");
        }
        for s in &c.contradicted_by {
            let _ = writeln!(out, "  evidence against it: {s}");
        }
        for (i, f) in c.fixes.iter().enumerate() {
            let _ = writeln!(out, "  fix {} {}: {}", i + 1, f.label, f.change);
            if !f.verification.is_empty() {
                let _ = writeln!(out, "        verified: {}", f.verification);
            }
        }
        if !c.regression_tests.is_empty() {
            let _ = writeln!(out, "  tests: {}", c.regression_tests.join(", "));
        }
        if c.receipts.is_empty() {
            out.push_str("  receipts: none recorded; no run of these tests is tied to a commit
");
        } else {
            let _ = writeln!(out, "  receipts: {}", c.receipts.join("; "));
        }
        let _ = writeln!(out, "  more: {}", c.show);
    }
    out
}

/// JSON shape shared by the CLI and the MCP tool for a search.
pub fn search_json(kb: &KnowledgeBase, query: &Query) -> Value {
    json!({ "hits": kb.search(query), "searched": kb.entries.len(), "problems": kb.problems })
}

/// Parsed `scion knowledge` arguments: positional words plus the shared flags.
#[derive(Default)]
struct Args {
    words: Vec<String>,
    root: Option<PathBuf>,
    area: Option<String>,
    diagnostic: Option<String>,
    limit: Option<usize>,
    from: Option<String>,
    json: bool,
    template: bool,
    dry_run: bool,
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut out = Args::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{arg} needs a value\n{USAGE}"));
        match arg.as_str() {
            "--root" => out.root = Some(PathBuf::from(value()?)),
            "--area" => out.area = Some(value()?),
            "--diagnostic" => out.diagnostic = Some(value()?),
            "--from" => out.from = Some(value()?),
            "--limit" => {
                out.limit = Some(value()?.parse().map_err(|_| format!("--limit needs a number\n{USAGE}"))?);
            }
            "--json" => out.json = true,
            "--template" => out.template = true,
            "--dry-run" => out.dry_run = true,
            flag if flag.starts_with("--") => return Err(format!("unexpected argument `{flag}`\n{USAGE}")),
            word => out.words.push(word.to_string()),
        }
    }
    Ok(out)
}

/// Runs `scion knowledge <subcommand>`.
///
/// # Errors
/// On bad usage, an unknown entry, a failed validation, or a refused record.
pub fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let (sub, rest) = match args.split_first() {
        Some((first, rest)) => (first.as_str(), rest),
        None => ("help", args),
    };
    match sub {
        "receipt" => return crate::receipts::run(rest),
        "approval" => return crate::sdlc::approval(rest),
        "incidents" | "draft" => return crate::incidents::run(sub, rest),
        "evaluate" | "proposals" => return crate::proposal::run(sub, rest),
        _ => {}
    }
    let args = parse_args(rest)?;
    let root = args.root.clone().unwrap_or_else(|| PathBuf::from("."));
    match sub {
        "search" => run_search(&args, &root),
        "show" => run_show(&args, &root),
        "list" => run_list(&args, &root),
        "validate" => run_validate(&args, &root),
        "record" => run_record(&args, &root),
        "-h" | "--help" | "help" => {
            println!("{USAGE}");
            Ok(())
        }
        other => Err(format!("unknown subcommand `{other}`\n{USAGE}").into()),
    }
}

fn warn_problems(kb: &KnowledgeBase) {
    for problem in &kb.problems {
        eprintln!("skipped {problem}");
    }
}

fn run_search(args: &Args, root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let query = Query {
        text: args.words.join(" "),
        area: args.area.clone(),
        diagnostic: args.diagnostic.clone(),
        limit: args.limit.unwrap_or_else(|| Query::default().limit),
    };
    if query.text.trim().is_empty() && query.area.is_none() && query.diagnostic.is_none() {
        return Err(format!("nothing to search for\n{USAGE}").into());
    }
    let kb = KnowledgeBase::load(Some(root));
    if args.json {
        println!("{}", serde_json::to_string_pretty(&search_json(&kb, &query))?);
        return Ok(());
    }
    warn_problems(&kb);
    let hits = kb.search(&query);
    if hits.is_empty() {
        println!("no matching knowledge entry ({} searched)", kb.entries.len());
    }
    for hit in hits {
        println!(
            "{}  score {}  [{}]  {}",
            hit.id, hit.score, hit.status, source_label(&hit.source, hit.reviewed)
        );
        println!("  {}", hit.title);
        for part in &hit.superseded {
            println!("  SUPERSEDED: {part}");
        }
        if !hit.contradicted_by.is_empty() {
            println!("  CONTRADICTED by {}", hit.contradicted_by.join(", "));
        }
        for why in hit.why.iter().take(2) {
            println!("  matched {} on {}: {}", why.section, why.terms.join(", "), why.excerpt);
        }
    }
    Ok(())
}

fn run_show(args: &Args, root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let id = args.words.first().ok_or_else(|| format!("show needs an entry id\n{USAGE}"))?;
    let kb = KnowledgeBase::load(Some(root));
    warn_problems(&kb);
    let entry = kb.find(id).ok_or_else(|| format!("no knowledge entry `{id}` (see `scion knowledge list`)"))?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&show_json(entry))?);
    } else {
        print!("{}", render_entry(entry));
    }
    Ok(())
}

fn run_list(args: &Args, root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let kb = KnowledgeBase::load(Some(root));
    if args.json {
        println!("{}", serde_json::to_string_pretty(&list_json(&kb))?);
        return Ok(());
    }
    warn_problems(&kb);
    for entry in &kb.entries {
        let mark = if entry.reviewed { "" } else { "  NOT REVIEWED" };
        println!("{}  [{}]  {}{mark}", entry.id, entry.strings("area").join(", "), entry.text("title"));
    }
    Ok(())
}

/// Id, title, status, area and source of every entry.
pub fn list_json(kb: &KnowledgeBase) -> Value {
    let rows: Vec<Value> = kb
        .entries
        .iter()
        .map(|e| {
            json!({
                "id": e.id, "title": e.text("title"), "status": e.text("status"),
                "area": e.strings("area"), "source": e.source, "reviewed": e.reviewed, "superseded": e.superseded(),
            })
        })
        .collect();
    json!({ "entries": rows, "problems": kb.problems })
}

fn run_validate(args: &Args, root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut v = Validation::default();
    if args.words.is_empty() {
        v = validate_directory(root)?;
    } else {
        let tests = TestIndex::scan(root);
        for file in &args.words {
            let text = fs::read_to_string(file).map_err(|e| format!("read {file}: {e}"))?;
            let value: Value = serde_json::from_str(&text).map_err(|e| format!("{file}: {e}"))?;
            v.absorb(file, validate_structure(&value));
            v.absorb(file, validate_references(&value, root, &tests));
        }
    }
    if args.json {
        println!("{}", serde_json::to_string_pretty(&v)?);
    } else {
        for warning in &v.warnings {
            println!("note: {warning}");
        }
        for error in &v.errors {
            println!("invalid: {error}");
        }
    }
    if v.errors.is_empty() {
        if !args.json {
            println!("knowledge entries are valid");
        }
        Ok(())
    } else {
        Err(format!("{} knowledge defect(s)", v.errors.len()).into())
    }
}

fn run_record(args: &Args, root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    if args.template {
        println!("{}", serde_json::to_string_pretty(&template())?);
        return Ok(());
    }
    let from = args.from.as_ref().ok_or_else(|| format!("record needs --from <draft.json> or --template\n{USAGE}"))?;
    let text = fs::read_to_string(from).map_err(|e| format!("read {from}: {e}"))?;
    let draft: Value = serde_json::from_str(&text).map_err(|e| format!("{from}: {e}"))?;
    let ws = Workspace::open(root, false)?;
    let recorded = record(&ws, &draft, args.dry_run)?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&recorded)?);
        return Ok(());
    }
    for warning in &recorded.warnings {
        println!("note: {warning}");
    }
    println!("{} {}", if recorded.written { "wrote" } else { "would write" }, recorded.path);
    println!("review it, then add this row to {KNOWLEDGE_DIR}/index.json yourself:");
    println!("{}", serde_json::to_string_pretty(&recorded.proposed_index_entry)?);
    Ok(())
}
