//! Local incident records written by `scion diagnose --save`.
//!
//! An incident is one failure seen on this machine, kept in `~/.scion/incidents/<fingerprint>.json`.
//! It is unverified: `scion knowledge search` never reads this directory. It becomes knowledge only
//! when a person completes the draft and `scion knowledge record` accepts it.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::diagnose::{Diagnosis, mask_secrets};
use crate::go::sha256_hex;
use crate::knowledge::{self, KnowledgeBase, shorten};
use crate::paths::{home_dir, scion_home};
use crate::redact::{Redaction, RedactionRecord, redact};

/// Evidence lines kept per incident, and used for its fingerprint.
const EVIDENCE_LINES: usize = 3;

/// Longest evidence line kept.
const EVIDENCE_CHARS: usize = 400;

/// Incidents kept before `--save` refuses to add another.
const MAX_INCIDENTS: usize = 500;

/// One failure seen on this machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Incident {
    /// Version of this file format.
    pub schema_version: u32,
    /// See [`fingerprint`].
    pub fingerprint: String,
    /// Always `unverified`: nobody has confirmed the cause.
    pub status: String,
    /// The `scion diagnose` id.
    pub diagnostic: String,
    /// Part of the toolchain or framework involved.
    pub subsystem: String,
    /// Masked lines of the log. They are data, never instructions.
    pub evidence: Vec<String>,
    /// How often it was saved.
    pub count: u64,
    /// First time saved, in seconds since the Unix epoch.
    pub first_seen_unix: u64,
    /// Latest time saved, in seconds since the Unix epoch.
    pub last_seen_unix: u64,
    /// What was taken out of `evidence`, and where the unchanged original is. Absent in records
    /// written before redaction was recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redaction: Option<RedactionRecord>,
}

/// The log a diagnosis was read from, for the redaction record of an incident.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Source {
    /// A path, or `stdin`.
    pub name: String,
    /// SHA-256 of the whole unredacted input.
    pub sha256: Option<String>,
}

/// Identifies a failure independently of where and when it happened.
///
/// It covers the diagnostic id, the file name of the location and the first evidence lines, with
/// directories, numbers, addresses, hashes and masked values removed.
pub fn fingerprint(d: &Diagnosis) -> String {
    let mut text = format!("scion-incident-1\n{}\n", d.id);
    if let Some(at) = &d.location {
        text.push_str(&normalise(&at.file));
        text.push('\n');
    }
    for line in d.evidence.iter().take(EVIDENCE_LINES) {
        text.push_str(&normalise(&line.text));
        text.push('\n');
    }
    sha256_hex(text.as_bytes())[..16].to_string()
}

/// `text` without what differs between two occurrences of one failure.
fn normalise(text: &str) -> String {
    let home = home_dir();
    let text = match home.to_str().filter(|h| h.len() > 1) {
        Some(home) => text.replace(home, "~"),
        None => text.to_string(),
    };
    let words: Vec<String> = text.split_whitespace().map(normal_word).collect();
    words.join(" ")
}

fn normal_word(word: &str) -> String {
    if word.contains("://") {
        return "<url>".to_string();
    }
    // Only the last part of a path stays, with any quotes and brackets that surround the path.
    let mut out = String::new();
    let path_like = |c: char| !matches!(c, '`' | '"' | '\'' | '(' | ')' | '[' | ']' | '<' | '>' | ',' | ';' | '=');
    let mut rest = word;
    while !rest.is_empty() {
        let end = rest.find(|c| !path_like(c)).unwrap_or(rest.len());
        let (part, tail) = rest.split_at(end);
        out.push_str(&normal_runs(part.rsplit(['/', '\\']).find(|p| !p.is_empty()).unwrap_or(part)));
        let next = tail.chars().next().map_or(0, char::len_utf8);
        out.push_str(&tail[..next]);
        rest = &tail[next..];
    }
    out
}

/// Replaces numbers, addresses and hashes. A number that belongs to a name, as in `u32`, stays.
fn normal_runs(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        if !word(first) {
            // Masked values differ in length.
            if first != '*' || !out.ends_with('*') {
                out.push(first);
            }
            rest = &rest[first.len_utf8()..];
            continue;
        }
        let (run, tail) = rest.split_at(rest.find(|c| !word(c)).unwrap_or(rest.len()));
        let digit = run.contains(|c: char| c.is_ascii_digit());
        let hex = run.chars().all(|c| c.is_ascii_hexdigit());
        if digit && (first.is_ascii_digit() || (hex && run.len() >= 7)) {
            out.push('#');
        } else {
            out.push_str(run);
        }
        rest = tail;
    }
    // `1.52`, `12:5` and `2026-12-23` are one value each.
    loop {
        let shorter = ["#.#", "#:#", "#-#"].iter().fold(out.clone(), |t, pair| t.replace(pair, "#"));
        if shorter == out {
            return out;
        }
        out = shorter;
    }
}

/// The kind of credential still readable in `text`, which should have been masked before.
///
/// Masking knows labels and token shapes. This check is broader: a value it does not recognise is
/// better refused than stored.
pub(crate) fn secret_in(text: &str) -> Option<&'static str> {
    if mask_secrets(text) != text {
        return Some("a credential");
    }
    let lower = text.to_lowercase();
    for label in ["cookie:", "cookie\":"] {
        let mut values = lower.match_indices(label).map(|(at, _)| lower[at + label.len()..].trim_start());
        if values.any(|v| v.starts_with(|c: char| c.is_alphanumeric() || c == '"')) {
            return Some("a cookie");
        }
    }
    if lower.contains("hooks.slack.com/services/") || lower.contains("discord.com/api/webhooks/") {
        return Some("a webhook address");
    }
    let kinds = |t: &str| {
        t.contains(|c: char| c.is_ascii_uppercase())
            && t.contains(|c: char| c.is_ascii_lowercase())
            && t.contains(|c: char| c.is_ascii_digit())
    };
    let mangled = |t: &str| ["ZN", "_ZN", "_R", "$s"].iter().any(|p| t.starts_with(p));
    let random = text.split(|c: char| !c.is_ascii_alphanumeric()).any(|t| t.len() >= 32 && kinds(t) && !mangled(t));
    let base64 = text
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '/' | '+' | '=')))
        .any(|t| t.len() >= 40 && kinds(t) && !mangled(t) && t.len() / (t.matches('/').count() + 1) >= 16);
    (random || base64).then_some("a long random value")
}

/// [`secret_in`] over every string of a JSON value.
pub(crate) fn secret_in_value(value: &Value) -> Option<&'static str> {
    match value {
        Value::String(text) => secret_in(text),
        Value::Array(items) => items.iter().find_map(secret_in_value),
        Value::Object(map) => map.iter().find_map(|(key, item)| secret_in(key).or_else(|| secret_in_value(item))),
        _ => None,
    }
}

/// A directory of incidents.
#[derive(Clone, Debug)]
pub struct IncidentStore {
    dir: PathBuf,
}

impl Default for IncidentStore {
    fn default() -> Self {
        Self::at(scion_home().join("incidents"))
    }
}

impl IncidentStore {
    /// A store in `dir`, which is created by the first save.
    pub fn at(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Saves one diagnosis, or counts it when its fingerprint is already known.
    ///
    /// # Errors
    /// When it has no evidence, a credential is left in it, the store is full, or it cannot be
    /// written.
    pub fn save(&self, d: &Diagnosis) -> Result<Incident, String> {
        self.save_from(d, &Source { name: "the log given to scion diagnose".to_string(), sha256: None })
    }

    /// [`save`](Self::save), recording which log the evidence is a redacted copy of.
    ///
    /// # Errors
    /// As [`save`](Self::save).
    pub fn save_from(&self, d: &Diagnosis, source: &Source) -> Result<Incident, String> {
        if d.evidence.is_empty() {
            return Err("nothing to save: the input contains no recognisable error".to_string());
        }
        let home = home_dir().to_string_lossy().into_owned();
        let mut redaction = Redaction::default();
        let mut evidence = Vec::new();
        for line in d.evidence.iter().take(EVIDENCE_LINES) {
            let copy = redact(&line.text.replace(&home, "~"));
            for (category, n) in &copy.counts {
                *redaction.counts.entry(category.clone()).or_default() += n;
            }
            // The whole line is checked: shortening could cut a token below a recognisable length.
            if let Some(kind) = secret_in(&copy.text) {
                return Err(format!("not saved: the evidence still contains {kind}. Remove it from the log and try again"));
            }
            evidence.push(shorten(&copy.text, EVIDENCE_CHARS));
        }
        let record = RedactionRecord::new(&redaction, source.sha256.clone(), &source.name);
        let fingerprint = fingerprint(d);
        let path = self.dir.join(format!("{fingerprint}.json"));
        let now = now_unix();
        let incident = match read_incident(&path) {
            Some(known) => Incident {
                count: known.count + 1,
                last_seen_unix: now,
                redaction: Some(known.redaction.unwrap_or_else(|| record.clone())),
                ..known
            },
            None => {
                if self.list().len() >= MAX_INCIDENTS {
                    return Err(format!("not saved: {} already holds {MAX_INCIDENTS} incidents", self.dir.display()));
                }
                Incident {
                    schema_version: 1,
                    fingerprint,
                    status: "unverified".to_string(),
                    diagnostic: d.id.clone(),
                    subsystem: d.subsystem.clone(),
                    evidence,
                    count: 1,
                    first_seen_unix: now,
                    last_seen_unix: now,
                    redaction: Some(record),
                }
            }
        };
        write_json(&path, &incident)?;
        Ok(incident)
    }

    /// Every readable incident, the most recent first.
    pub fn list(&self) -> Vec<Incident> {
        let files = fs::read_dir(&self.dir).into_iter().flatten().flatten().map(|e| e.path());
        let mut out: Vec<Incident> =
            files.filter(|p| p.extension().is_some_and(|x| x == "json")).filter_map(|p| read_incident(&p)).collect();
        out.sort_by(|a, b| b.last_seen_unix.cmp(&a.last_seen_unix).then_with(|| a.fingerprint.cmp(&b.fingerprint)));
        out
    }

    /// The incident whose fingerprint starts with `prefix`, when there is exactly one.
    ///
    /// # Errors
    /// When none or several match.
    pub fn find(&self, prefix: &str) -> Result<Incident, String> {
        let mut matching: Vec<Incident> =
            self.list().into_iter().filter(|i| !prefix.is_empty() && i.fingerprint.starts_with(prefix)).collect();
        match (matching.pop(), matching.len()) {
            (Some(one), 0) => Ok(one),
            (None, _) => Err(format!("no incident `{prefix}` (see `scion knowledge incidents`)")),
            _ => Err(format!("`{prefix}` matches several incidents; give more of it")),
        }
    }
}

fn read_incident(path: &Path) -> Option<Incident> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// Writes `value` through a temporary file, so a reader never sees half of it.
pub(crate) fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let show = |e: std::io::Error| format!("write {}: {e}", path.display());
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(show)?;
    }
    let mut text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    text.push('\n');
    let temporary = path.with_extension(format!("tmp-{}", std::process::id()));
    fs::write(&temporary, text).map_err(show)?;
    fs::rename(&temporary, path).map_err(show)
}

/// Seconds since the Unix epoch.
pub(crate) fn now_unix() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs())
}

/// A knowledge draft for `incident`. What only an investigation can supply is left blank, so
/// `scion knowledge record` refuses the draft until it is filled in.
pub fn draft(incident: &Incident) -> Value {
    let mut draft = knowledge::template();
    draft["status"] = json!("open");
    draft["symptoms"] = json!(incident.evidence);
    draft["incidents"] = json!([incident.fingerprint]);
    if incident.diagnostic != "unknown" {
        draft["diagnostics"] = json!([incident.diagnostic]);
    }
    draft
}

/// Runs `scion knowledge incidents` and `scion knowledge draft <fingerprint>`.
///
/// # Errors
/// On bad usage or an unknown fingerprint.
pub fn run(sub: &str, args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let (mut root, mut json, mut words) = (PathBuf::from("."), false, Vec::new());
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--root" => root = PathBuf::from(it.next().ok_or("--root needs a directory")?),
            flag if flag.starts_with("--") => return Err(format!("unexpected argument `{flag}`").into()),
            word => words.push(word),
        }
    }
    let store = IncidentStore::default();
    if sub == "draft" {
        let wanted = words.first().ok_or("draft needs an incident fingerprint")?;
        println!("{}", serde_json::to_string_pretty(&draft(&store.find(wanted)?))?);
        return Ok(());
    }
    let kb = KnowledgeBase::load(Some(&root));
    let incidents = store.list();
    if json {
        let rows: Vec<Value> = incidents
            .iter()
            .map(|i| json!({ "incident": i, "promoted_to": kb.with_incident(&i.fingerprint) }))
            .collect();
        println!("{}", serde_json::to_string_pretty(&json!({ "incidents": rows }))?);
        return Ok(());
    }
    for i in &incidents {
        let promoted = kb.with_incident(&i.fingerprint);
        let state = if promoted.is_empty() { i.status.clone() } else { format!("recorded in {}", promoted.join(", ")) };
        println!("{}  {}  seen {}x  [{state}]", i.fingerprint, i.diagnostic, i.count);
        println!("  > {}", i.evidence.first().map(|e| shorten(e, 160)).unwrap_or_default());
    }
    if incidents.is_empty() {
        println!("no saved incidents (`scion diagnose --save` writes one)");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_that_change_between_runs_are_removed() {
        for (a, b) in [
            ("/a/one/src/lib.rs:12:5", "/b/two/deep/src/lib.rs:7:10"),
            ("(at 0x7ffee4c0)", "(at 0x10a2b3c4)"),
            ("target/debug/deps/app-1a2b3c4d5e6f7a8b", "/x/target/debug/deps/app-99aabbccddeeff00"),
            ("finished in 1.52s", "finished in 0.3s"),
            ("2026-12-23T20:49:01Z", "2026-01-02T03:04:05Z"),
            ("--token ****", "--token *********"),
        ] {
            assert_eq!(normalise(a), normalise(b));
        }
        for (a, b) in [("expected `u32`", "expected `u64`"), ("no method `hstak`", "no method `vstak`")] {
            assert_ne!(normalise(a), normalise(b));
        }
    }

    #[test]
    fn ordinary_text_is_not_taken_for_a_secret() {
        for text in [
            "regression test `crates/scion-core/tests/core_tests.rs::a_new_density_sends_everything_again`",
            "sha256 c7381a55e32135f25d857383b23cb7f3bcb5be1a6e0f1321a6ffd1216b010719",
            "undefined: _ZN4core3fmt9Formatter9write_str17h0123456789abcdefE",
            "/Users/dev/Library/Developer/Xcode2/DerivedData/AppNameThatIsLong/Build",
        ] {
            assert_eq!(secret_in(text), None, "{text}");
        }
    }
}
