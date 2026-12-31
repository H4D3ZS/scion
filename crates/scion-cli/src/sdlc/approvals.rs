//! What the signatures are worth. An approval is a record with a detached OpenSSH signature beside it, made by a
//! person with `ssh-keygen -Y sign`. Scion makes none, asks for no key and holds none: it verifies.
//!
//! This shows that something was changed. It does not stop somebody with a shell on this computer.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::rules::{Finding, History, Line};
use super::{APPROVERS, Kind, Record, Records, text};
use crate::go::sha256_hex;

/// What a signature is for, so that one made for a commit or a login cannot be used here.
const NAMESPACE: &str = "scion-approval";

/// An approval that was signed by somebody who may.
struct Signed {
    number: u64,
    decision: String,
    /// The day after which it no longer holds.
    expires: Option<String>,
    /// The hash of what was signed.
    sha256: String,
}

/// Every approval of a project, verified.
pub(super) struct Approvals {
    /// What was signed for each id, oldest first.
    signed: BTreeMap<String, Vec<Signed>>,
    verified: usize,
    /// The approvals that nobody has signed yet, with who is asked to.
    waiting: Vec<String>,
    approvers: usize,
    /// Why nothing could be verified.
    trouble: Option<String>,
    pub(super) findings: Vec<Finding>,
}

impl Approvals {
    /// Whether a person has approved `record` as it is now, and nothing that was signed later says otherwise.
    pub(super) fn has_approved(&self, record: &Record) -> bool {
        // A waiver excuses a criterion, and is no word on the record.
        let last = self.signed.get(&record.id).and_then(|all| all.iter().rfind(|one| one.decision != "waive"));
        last.is_some_and(|last| {
            last.decision == "approve" && last.sha256 == record.sha256 && last.expires.as_ref().is_none_or(|day| *day >= crate::ship::today_utc())
        })
    }

    /// Whether `record` was approved in other words than it has now.
    pub(super) fn was_rewritten(&self, record: &Record) -> bool {
        self.signed.get(&record.id).is_some_and(|all| all.iter().any(|one| one.decision == "approve" && one.sha256 != record.sha256))
    }

    /// The line of the receipt. `open` is what still waits for a signature. While anything does, the line is no
    /// pass.
    pub(super) fn line(&self, open: Vec<String>) -> Line {
        if let Some(why) = &self.trouble {
            return Line::NotRun(format!("no signature was verified: {why}"));
        }
        let verified = match self.verified {
            0 => "nothing is signed".to_string(),
            1 => "1 approval verified".to_string(),
            n => format!("{n} approvals verified"),
        };
        let alone = if self.verified > 0 && self.approvers == 1 { "; 1 approver: work and approval are not separated" } else { "" };
        let open: Vec<String> = open.into_iter().chain(self.waiting.iter().cloned()).collect();
        if !open.is_empty() {
            let more = if open.len() > 5 { format!(" and {} more", open.len() - 5) } else { String::new() };
            return Line::Open(format!("{} open: {}{more}; {verified}{alone}", open.len(), open[..open.len().min(5)].join(", ")));
        }
        if self.verified == 0 {
            return Line::Nothing("nothing waits for an approval, and none is there".to_string());
        }
        Line::Ran(format!("{verified}{alone}"))
    }
}

/// Reads and verifies the approvals in `records`.
pub(super) fn read(root: &Path, records: &Records, history: &History) -> Approvals {
    let mut found = Approvals {
        signed: BTreeMap::new(),
        verified: 0,
        waiting: Vec::new(),
        approvers: 0,
        trouble: None,
        findings: Vec::new(),
    };
    let mut wrong: Vec<(String, String)> = Vec::new();
    let signature = |record: &Record| root.join(format!("{}.sig", record.file));
    // Of the newest approval of each id, signed or not: the ones before it are history.
    let mut newest: BTreeMap<&str, &Record> = BTreeMap::new();
    for record in records.of(Kind::Approval) {
        newest.extend(record.tables("subjects").filter_map(|keys| Some((text(keys, "id")?, record))));
        let decision = record.text("decision").unwrap_or_default();
        if !["approve", "reject", "waive"].contains(&decision) {
            wrong.push((record.file.clone(), "`decision` is approve, reject or waive".to_string()));
        }
        if decision == "waive" && (record.text("expires").is_none() || record.list("waives").is_empty()) {
            wrong.push((record.file.clone(), "a waiver names what it is for in `waives`, and ends: `expires = \"2027-01-31\"`".to_string()));
        }
        if record.text("expires").is_some_and(|day| !is_day(day)) {
            wrong.push((record.file.clone(), "`expires` is a day, as 2027-01-31".to_string()));
        }
        if record.tables("subjects").next().is_none() {
            wrong.push((record.file.clone(), "an approval names what it is about: [[subjects]] with `id` and `sha256`".to_string()));
        }
        if !signature(record).exists() {
            let who = record.text("approver").unwrap_or("somebody");
            found.waiting.push(format!("{} (waits for {who})", record.id));
        }
    }

    let approvers = root.join(APPROVERS);
    let signed: Vec<&Record> = records.of(Kind::Approval).filter(|record| signature(record).exists()).collect();
    if signed.is_empty() && !approvers.exists() {
        found.findings = wrong.into_iter().map(finding).collect();
        return found;
    }
    let versions = match history.approvers() {
        Ok(versions) => versions,
        Err(why) => {
            found.trouble = Some(format!("whether the list of approvers was changed cannot be told: {why}"));
            found.findings = wrong.into_iter().map(finding).collect();
            return found;
        }
    };
    let names = versions.last().map(|list| people(list)).unwrap_or_default();
    found.approvers = names.len();
    if !approvers.exists() {
        for record in signed {
            wrong.push((record.file.clone(), format!("this is signed, and there is no {APPROVERS} that says who may")));
        }
        found.findings = wrong.into_iter().map(finding).collect();
        return found;
    }

    let mut good: Vec<&Record> = Vec::new();
    for record in &signed {
        let who = record.text("approver").unwrap_or_default();
        match verify(root, record, &approvers, who) {
            Err(why) => {
                found.trouble = Some(why);
                break;
            }
            Ok(true) => good.push(record),
            Ok(false) => wrong.push((
                record.file.clone(),
                format!("the signature is not one of `{who}` for this text: the file was changed after it was signed, or the key is not in {APPROVERS}"),
            )),
        }
    }
    found.verified = good.len();
    for record in &good {
        for keys in record.tables("subjects") {
            let (Some(id), Some(sha256)) = (text(keys, "id"), text(keys, "sha256")) else { continue };
            found.signed.entry(id.to_string()).or_default().push(Signed {
                number: super::number(&record.id),
                decision: record.text("decision").unwrap_or_default().to_string(),
                expires: record.text("expires").map(str::to_string),
                sha256: sha256.to_string(),
            });
            let Some(subject) = records.find(id) else { continue };
            let is_newest = newest.get(id).is_some_and(|last| last.id == record.id);
            if is_newest && subject.sha256 != sha256 {
                wrong.push((subject.file.clone(), format!(
                    "this was changed after {} was signed, so nobody has approved what it says now: undo the change, or have it signed again with sha256 = \"{}\"",
                    record.id, subject.sha256
                )));
            }
            if names.len() > 1 && subject.text("owner").is_some_and(|owner| Some(owner) == record.text("approver")) {
                wrong.push((record.file.clone(), format!("{id} is the work of its approver: let another one of the {} sign it", names.len())));
            }
        }
    }
    found.signed.values_mut().for_each(|all| all.sort_by_key(|one| one.number));

    // Whoever could add a key to the list could approve with it. So each list is approved by one in the list before.
    if found.trouble.is_none() {
        for pair in versions.windows(2) {
            let hash = sha256_hex(&pair[1]);
            let about = |record: &&&Record| record.tables("subjects").any(|keys| text(keys, "id") == Some("approvers") && text(keys, "sha256") == Some(&hash));
            let before = Scratch::new(&pair[0]);
            let is_approved = |record: &&Record| {
                record.text("decision") == Some("approve") && verify(root, record, &before.0, record.text("approver").unwrap_or_default()) == Ok(true)
            };
            if !signed.iter().filter(about).any(is_approved) {
                wrong.push((APPROVERS.to_string(), format!(
                    "this list was changed, and nobody who was in it before has signed that: approve the subject `approvers` with sha256 = \"{hash}\""
                )));
            }
        }
    }
    found.findings = wrong.into_iter().map(finding).collect();
    found
}

fn finding((file, message): (String, String)) -> Finding {
    Finding { is_approval: true, file, message }
}

/// The names in an allowed-signers file. One line can have several, for one key.
fn people(list: &[u8]) -> BTreeSet<String> {
    let list = String::from_utf8_lossy(list);
    let lines = list.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#'));
    lines.filter_map(|line| line.split_whitespace().next()).map(str::to_string).collect()
}

fn is_day(day: &str) -> bool {
    let parts: Vec<&str> = day.split('-').collect();
    parts.iter().map(|part| part.len()).eq([4, 2, 2]) && parts.concat().bytes().all(|b| b.is_ascii_digit())
}

/// Whether the signature beside `record` is one that `who`, of the list `approvers`, made for it as it is.
///
/// # Errors
/// When there is no `ssh-keygen` to ask.
fn verify(root: &Path, record: &Record, approvers: &Path, who: &str) -> Result<bool, String> {
    let file = root.join(&record.file);
    let bytes = fs::File::open(&file).map_err(|e| format!("{}: {e}", record.file))?;
    let mut signature = file.into_os_string();
    signature.push(".sig");
    let done = Command::new("ssh-keygen")
        .args(["-Y", "verify", "-n", NAMESPACE, "-I", who, "-f"])
        .arg(approvers)
        .arg("-s")
        .arg(PathBuf::from(signature))
        .stdin(Stdio::from(bytes))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    done.map(|status| status.success()).map_err(|e| format!("`ssh-keygen`, which comes with OpenSSH, cannot be run: {e}"))
}

/// An earlier list of approvers, on the disk for as long as `ssh-keygen` reads it.
struct Scratch(PathBuf);

impl Scratch {
    fn new(list: &[u8]) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("scion-approvers-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        // Without the file nothing verifies, which is the safe side.
        let file = fs::OpenOptions::new().write(true).create_new(true).open(&path);
        let _ = file.and_then(|mut file| file.write_all(list));
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
