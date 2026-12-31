//! What people have approved: `docs/sdlc/approvals/`, a chain of signed entries that only grows.
//!
//! An entry says what it is about, the hash of that text with everything it refers to, and the hashes of the entries that whoever
//! signed it had before them. **What decides is in the signed text.** The name of a file, its number and the order of the directory
//! decide nothing, so a copied, renamed or replayed entry is the entry it was. The list of who may approve is an entry as well, so
//! each approval has the list of its own time: nobody's approvals end when they leave, and no earlier list comes back.
//!
//! Two people can sign on two branches. The chain then has two ends, and the next entry names both. Neither end knows of the
//! other, so an entry counts only if every list beside it has its signer too, and of two lists side by side only who is in both may
//! approve. Somebody who was taken off cannot go on from before that. They can sign a list from before that without the others, and then
//! nobody may approve until it is taken out of the history: a former approver who can still push can block, and cannot approve.
//!
//! What is not in the chain is that an entry is missing from its end. Git has that: no signature it ever had may be gone.
//! Scion makes no signature, asks for no private key and holds none. All this shows that something was changed. It does not
//! stop somebody who can rewrite the history, or who has a shell on this computer.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::rules::Finding;
use super::{Settings, list, misuses, parse, read_text, text};
use crate::go::sha256_hex;
use crate::receipts::git;

/// Where the entries are.
pub(super) const DIR: &str = "docs/sdlc/approvals";

/// What a signature is for, so that one made for a commit or a login cannot be used here.
pub(super) const NAMESPACE: &str = "scion-approval";

/// What an entry with a list of approvers is about.
pub(super) const APPROVERS: &str = "approvers";

/// People who may approve, each as `<name> <type of key> <key>`.
pub(super) type People = BTreeSet<String>;

/// One entry.
#[derive(Clone, Debug, Default)]
pub(super) struct Entry {
    /// Of its text. This is what later entries name.
    pub(super) hash: String,
    pub(super) file: String,
    /// The id of a record, or [`APPROVERS`].
    pub(super) about: String,
    pub(super) is_approval: bool,
    pub(super) by: String,
    /// The hash of the record, see `Records::digest`.
    pub(super) record: String,
    /// The source that a release is of, see `source`.
    pub(super) source: Vec<String>,
    after: Vec<String>,
    people: People,
    pub(super) is_signed: bool,
}

/// What the entries say of one record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Word {
    /// Somebody who may has approved it as it is.
    Approved,
    /// Nobody has, and this is what there is.
    Open(String),
}

/// The entries of a project, verified.
#[derive(Default)]
pub(super) struct Chain {
    /// Those with a signature, each after all that it names.
    entries: Vec<Entry>,
    /// For each of `entries`, the places of all before it.
    before: Vec<BTreeSet<usize>>,
    counts: Vec<bool>,
    /// Written and not signed yet.
    pub(super) drafts: Vec<Entry>,
    /// Who may approve now.
    pub(super) people: People,
    /// Why nothing could be verified here.
    pub(super) trouble: Option<String>,
    pub(super) findings: Vec<Finding>,
}

impl Chain {
    /// Reads and verifies the chain of the project at `root`.
    pub(super) fn read(root: &Path) -> Self {
        let mut chain = Self::default();
        let (mut waiting, mut files): (Vec<Entry>, Vec<PathBuf>) = (Vec::new(), Vec::new());
        files.extend(fs::read_dir(root.join(DIR)).into_iter().flatten().flatten().map(|entry| entry.path()));
        files.sort();
        for path in files.iter().filter(|path| path.extension().is_some_and(|x| x == "toml")) {
            match Entry::read(path) {
                // A copy says what the entry says.
                Ok(entry) if entry.is_signed && waiting.iter().any(|other| other.hash == entry.hash) => {}
                Ok(entry) if entry.is_signed => waiting.push(entry),
                Ok(entry) => chain.drafts.push(entry),
                Err(why) => chain.wrong(&name(path), why),
            }
        }
        for signature in files.iter().filter(|path| path.extension().is_some_and(|x| x == "sig") && !path.with_extension("").exists()) {
            chain.wrong(&name(signature), "this signs an entry that is not there: an entry is never taken away, bring it back from Git".to_string());
        }
        match gone(root) {
            Ok(gone) => gone.into_iter().for_each(|file| {
                chain.wrong(&file, format!("Git had this signature and it is gone: an entry is never taken away. Bring it back: `git log --full-history -- {file}`"));
            }),
            Err(why) => chain.trouble = Some(why),
        }
        // Each entry after all that it names.
        while let Some(at) = waiting.iter().position(|entry| entry.after.iter().all(|hash| chain.at(hash).is_some())) {
            let entry = waiting.remove(at);
            let mut before: BTreeSet<usize> = entry.after.iter().filter_map(|hash| chain.at(hash)).collect();
            for parent in before.clone() {
                before.extend(&chain.before[parent]);
            }
            chain.entries.push(entry);
            chain.before.push(before);
        }
        for entry in waiting {
            let missing: Vec<&str> = entry.after.iter().filter(|hash| chain.at(hash).is_none()).filter_map(|hash| hash.get(..12)).collect();
            chain.wrong(&entry.file, format!("this comes after {}, which is not here or lacks one before it: bring it back from Git", missing.join(" and ")));
        }
        if let Err(why) = chain.verify(root) {
            chain.trouble.get_or_insert(why);
        }
        chain
    }

    fn at(&self, hash: &str) -> Option<usize> {
        self.entries.iter().position(|entry| entry.hash == hash)
    }

    fn wrong(&mut self, file: &str, message: String) {
        self.findings.push(Finding { is_approval: true, file: file.to_string(), message });
    }

    /// The hashes of the entries that no other names: what the next one comes after.
    pub(super) fn ends(&self) -> Vec<String> {
        let named: BTreeSet<&String> = self.entries.iter().flat_map(|entry| &entry.after).collect();
        self.entries.iter().map(|entry| &entry.hash).filter(|hash| !named.contains(hash)).cloned().collect()
    }

    /// Those of `among` that no other of them comes after.
    fn last(&self, among: &[usize]) -> Vec<usize> {
        among.iter().copied().filter(|at| !among.iter().any(|other| self.before[*other].contains(at))).collect()
    }

    /// Who may approve by all the latest lists in `among`.
    fn people_of(&self, among: &[usize]) -> People {
        let mut lists = self.last(among).into_iter().map(|at| self.entries[at].people.clone());
        let first = lists.next().unwrap_or_default();
        lists.fold(first, |all, list| all.intersection(&list).cloned().collect())
    }

    /// Finds out which entries count.
    ///
    /// # Errors
    /// When there is no `ssh-keygen` to ask.
    fn verify(&mut self, root: &Path) -> Result<(), String> {
        self.counts = vec![false; self.entries.len()];
        let is_list = |entry: &Entry| entry.about == APPROVERS && entry.is_approval;
        let apart = |chain: &Self, one: usize, other: usize| one != other && !chain.before[one].contains(&other) && !chain.before[other].contains(&one);
        // First the lists, by those before them. The first list is signed by somebody in it.
        let (mut signers, mut lists): (BTreeSet<usize>, Vec<usize>) = (BTreeSet::new(), Vec::new());
        for at in (0..self.entries.len()).filter(|at| is_list(&self.entries[*at])) {
            let earlier: Vec<usize> = lists.iter().copied().filter(|list| self.before[at].contains(list)).collect();
            let may = if self.before[at].is_empty() { self.entries[at].people.clone() } else { self.people_of(&earlier) };
            if self.entries[at].signer(root, &may)?.is_some() {
                signers.insert(at);
                lists.push(at);
            }
        }
        for at in 0..self.entries.len() {
            let entry = self.entries[at].clone();
            if !is_list(&entry) {
                let earlier: Vec<usize> = lists.iter().copied().filter(|list| self.before[at].contains(list)).collect();
                if let Some(signer) = entry.signer(root, &self.people_of(&earlier))? {
                    // A list that this does not know of has to have the signer too: whoever is taken off cannot go on from before that.
                    // A rejection counts all the same, until somebody signs after it.
                    self.counts[at] = !entry.is_approval || lists.iter().all(|list| !apart(self, at, *list) || self.entries[*list].people.contains(&signer));
                    signers.insert(at);
                }
            } else {
                self.counts[at] = signers.contains(&at);
            }
            if !signers.contains(&at) {
                self.wrong(&entry.file, format!(
                    "this is not signed by `{}` as somebody who could approve then: it was changed after it was signed, or another key was used. \
                     Bring it back from Git, or have it signed again",
                    entry.by
                ));
            }
        }
        // Of two lists side by side, whoever is in both. Two that take each other's people off leave nobody.
        self.people = self.people_of(&lists);
        if !lists.is_empty() && self.people.is_empty() {
            let files: Vec<&str> = lists.iter().map(|at| self.entries[*at].file.as_str()).collect();
            let message = format!("these lists of approvers exclude each other, so nobody may approve: {}. The one that does not belong there has to be taken out of the history", files.join(", "));
            self.wrong(DIR, message);
        }
        Ok(())
    }

    /// The entries about `id` that count and that no later one replaces.
    fn latest(&self, id: &str) -> Vec<&Entry> {
        let about: Vec<usize> = (0..self.entries.len()).filter(|at| self.counts[*at] && self.entries[*at].about == id).collect();
        self.last(&about).into_iter().map(|at| &self.entries[at]).collect()
    }

    /// What was said last of the record `id`, whose hash is `digest` and whose work is that of `owner`.
    pub(super) fn word(&self, id: &str, digest: &str, owner: Option<&str>) -> Word {
        let latest = self.latest(id);
        let open = |why: String| Word::Open(format!("{id} ({why})"));
        let who = |entry: &Entry| format!("{} {}", entry.by, if entry.is_approval { "approved" } else { "rejected" });
        match latest[..] {
            [] => match self.drafts.iter().find(|draft| draft.about == id && draft.record == digest) {
                Some(draft) => open(format!("waits for the signature of {}", draft.by)),
                None => open("nobody has signed it".to_string()),
            },
            [one] if !one.is_approval => open(format!("{} it", who(one))),
            _ if latest.iter().all(|entry| entry.is_approval && entry.record == digest) => {
                // Where there is somebody else, nobody approves their own work.
                match owner.filter(|owner| self.people.len() > 1 && latest.iter().all(|entry| entry.by == *owner)) {
                    Some(owner) => open(format!("it is the work of {owner}, who approved it: another one has to")),
                    None => Word::Approved,
                }
            }
            [_] => open("changed since it was approved".to_string()),
            _ => {
                let said: Vec<String> = latest.iter().map(|entry| who(entry)).collect();
                open(format!("{}, and neither had seen the other: one of them has to sign again", said.join(", ")))
            }
        }
    }

    /// The sources that the release `id` was last approved with: two, if two people approved it side by side.
    pub(super) fn sources_of(&self, id: &str) -> Vec<&[String]> {
        self.latest(id).into_iter().map(|entry| entry.source.as_slice()).collect()
    }

    /// How many entries count.
    pub(super) fn verified(&self) -> usize {
        self.counts.iter().filter(|counts| **counts).count()
    }
}

impl Entry {
    fn read(path: &Path) -> Result<Self, String> {
        let source = read_text(path)?;
        let mut entry = Self::parse(&source)?;
        entry.file = name(path);
        entry.is_signed = path.with_extension("toml.sig").exists();
        Ok(entry)
    }

    fn parse(source: &str) -> Result<Self, String> {
        let (keys, tables) = parse(source)?;
        let of = |key: &str| text(&keys, key).unwrap_or_default().to_string();
        let all = |key: &str| list(&keys, key).into_iter().map(str::to_string).collect::<Vec<_>>();
        let must: &[&str] = if of("about") == APPROVERS { &["about", "decision", "by", "after", APPROVERS] } else { &["about", "decision", "by", "after", "record"] };
        let mut wrong = misuses("", &keys, must, &["because", "source"], &["after", APPROVERS, "source"]);
        if !["approve", "reject"].contains(&of("decision").as_str()) {
            wrong.push("`decision` is approve or reject".to_string());
        }
        wrong.extend(all(APPROVERS).iter().filter(|person| !is_person(person)).map(|person| format!("`{person}` is not `<name> <type of key> <key>`")));
        if !tables.is_empty() || !wrong.is_empty() {
            return Err(format!("an entry is written by `scion knowledge approval` and not by hand: {}", wrong.join("; ")));
        }
        Ok(Self {
            hash: sha256_hex(source.as_bytes()),
            is_approval: of("decision") == "approve",
            about: of("about"),
            by: of("by"),
            record: of("record"),
            source: all("source"),
            after: all("after"),
            people: all(APPROVERS).into_iter().collect(),
            ..Self::default()
        })
    }

    /// The one of `people` who signed this. None when nobody did.
    ///
    /// # Errors
    /// When there is no `ssh-keygen` to ask.
    fn signer(&self, root: &Path, people: &People) -> Result<Option<String>, String> {
        // Git may have changed the line ends of both files since the signature was made.
        let path = root.join(&self.file);
        let (Ok(source), Ok(signature)) = (read_text(&path), read_text(&path.with_extension("toml.sig"))) else { return Ok(None) };
        self.signed_by(people, &source, &signature)
    }

    fn signed_by(&self, people: &People, source: &str, signature: &str) -> Result<Option<String>, String> {
        let (source, signature) = (Scratch::new(source), Scratch::new(signature));
        for person in people.iter().filter(|person| person.split(' ').next() == Some(self.by.as_str())) {
            let list = Scratch::new(&format!("{person}\n"));
            let entry = fs::File::open(&source.0).map_err(|e| e.to_string())?;
            let mut verify = Command::new("ssh-keygen");
            verify.args(["-Y", "verify", "-n", NAMESPACE, "-I", &self.by, "-f"]).arg(&list.0).arg("-s").arg(&signature.0);
            let done = verify.stdin(Stdio::from(entry)).stdout(Stdio::null()).stderr(Stdio::null()).status();
            if done.map_err(|e| format!("`ssh-keygen`, which comes with OpenSSH, cannot be run: {e}"))?.success() {
                return Ok(Some(person.clone()));
            }
        }
        Ok(None)
    }
}

/// Whether `person` is a name and one public key, and nothing that `ssh-keygen` would read as more: no pattern, no option, no
/// authority that vouches for others.
pub(super) fn is_person(person: &str) -> bool {
    let parts: Vec<&str> = person.split(' ').collect();
    let [name, kind, key] = parts[..] else { return false };
    let is_plain = |text: &str, more: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(c));
    is_plain(name, "._-@")
        && !name.starts_with('-')
        && is_plain(kind, "-@.")
        && ["ssh-", "ecdsa-", "sk-"].iter().any(|known| kind.starts_with(known))
        && !kind.contains("cert")
        && is_plain(key, "+/=")
}

fn name(path: &Path) -> String {
    format!("{DIR}/{}", path.file_name().unwrap_or_default().to_string_lossy())
}

/// The signatures that Git ever had in a chain of this repository, on any side of a merge and in any directory, and that are gone.
/// By their contents, so that a project can be moved: one that was in this chain has to be in it, and any other in this one or in
/// that of another project. One that nobody in any list made was never an approval: it
/// may go, or a wrong key could not be put right.
///
/// # Errors
/// When Git does not have the whole history.
fn gone(root: &Path) -> Result<BTreeSet<String>, String> {
    let own = root.join(DIR);
    if git(root, &["rev-parse", "--git-dir"]).is_err() {
        let why = "this is no Git repository, and it is Git that knows whether an entry is missing";
        return if own.is_dir() { Err(why.to_string()) } else { Ok(BTreeSet::new()) };
    }
    if git(root, &["rev-parse", "--verify", "HEAD^{commit}"]).is_err() {
        return Ok(BTreeSet::new());
    }
    if git(root, &["rev-parse", "--is-shallow-repository"])?.trim() == "true" {
        return Err("this clone has only the newest commits: `git fetch --unshallow`".to_string());
    }
    let every = format!(":(top,glob)**/{DIR}/*");
    // Each commit against each of its parents: without that, Git leaves out the side of a merge that lost.
    let log = git(root, &["log", "--full-history", "-m", "--root", "--raw", "--no-abbrev", "--no-renames", "--format=", "HEAD", "--", &every])?;
    let mut had: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for line in log.lines().filter(|line| line.starts_with(':')) {
        // `:<mode> <mode> <blob> <blob> <letter>\t<path>`, before and after.
        let Some((about, path)) = line.split_once('\t') else { continue };
        had.entry(path).or_default().extend(about.split(' ').skip(2).take(2).filter(|blob| blob.bytes().any(|b| b != b'0')));
    }
    let blob = |blob: &&str| git(root, &["cat-file", "blob", blob]).map(|text| text.replace("\r\n", "\n")).unwrap_or_default();
    let top = PathBuf::from(git(root, &["rev-parse", "--show-toplevel"])?.trim_end());
    let listed = git(&top, &["ls-files", "-z", "--cached", "--others", "--", &every])?;
    let is_project = |file: &&str| file.split_once(DIR).is_some_and(|(project, _)| Settings::is_set(&top.join(project)) == Some(true));
    let there: BTreeSet<String> = listed.split('\0').filter(is_project).filter_map(|file| read_text(&top.join(file)).ok()).collect();
    let here: BTreeSet<String> = fs::read_dir(&own).into_iter().flatten().flatten().filter_map(|entry| read_text(&entry.path()).ok()).collect();
    let prefix = format!("{}{DIR}/", git(root, &["rev-parse", "--show-prefix"])?.trim_end());
    let was_here: BTreeSet<&str> = had.iter().filter(|(path, _)| path.starts_with(&prefix)).flat_map(|(_, blobs)| blobs.iter().copied()).collect();
    let mut gone = BTreeSet::new();
    let mut everybody: Option<People> = None;
    for (path, signatures) in had.iter().filter(|(path, _)| path.ends_with(".sig")) {
        for id in signatures {
            let signature = blob(id);
            if here.contains(&signature) || (!was_here.contains(id) && there.contains(&signature)) {
                continue;
            }
            let texts: Vec<String> = had.get(path.trim_end_matches(".sig")).into_iter().flatten().map(blob).collect();
            let everybody = everybody.get_or_insert_with(|| {
                let all = had.iter().filter(|(path, _)| path.ends_with(".toml")).flat_map(|(_, blobs)| blobs).map(blob);
                all.filter_map(|text| Entry::parse(&text).ok()).flat_map(|entry| entry.people).collect()
            });
            for text in texts {
                if let Ok(entry) = Entry::parse(&text)
                    && entry.signed_by(everybody, &text, &signature)?.is_some()
                {
                    gone.insert((*path).to_string());
                }
            }
        }
    }
    Ok(gone)
}

/// A text on the disk for as long as `ssh-keygen` reads it.
struct Scratch(PathBuf);

impl Scratch {
    fn new(text: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("scion-approval-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        // Without the file nothing verifies, which is the safe side.
        let file = fs::OpenOptions::new().write(true).create_new(true).open(&path);
        let _ = file.and_then(|mut file| std::io::Write::write_all(&mut file, text.as_bytes()));
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
