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
//! What is not in the chain is that an entry is missing from its end. Git has that: **every signed entry it ever had is read here and
//! counts here**, whatever its file was called, in whichever directory the chain was, and on whichever side of a merge. What cannot
//! be asked, because Git does not have all of it, is not verified.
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

/// How two projects get apart that went on with the same approvals. All of it: each step alone leaves one of them or both stuck.
const APART: &str = "In one commit, bring over to the original what the copy has signed since, each entry with its .sig, move the copy to another directory, \
                     and take `docs/sdlc/approvals` out of it there. Then it begins a list of its own";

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
    /// Further files with the same text.
    copies: Vec<String>,
    /// The id of a record, or [`APPROVERS`].
    pub(super) about: String,
    pub(super) is_approval: bool,
    pub(super) by: String,
    /// The hash of the record, see `Records::digest`.
    pub(super) record: String,
    /// The source that a release is of, see `source`.
    pub(super) source: Vec<String>,
    /// The stories of a release.
    stories: Vec<String>,
    because: String,
    /// What an approval says it knows of: each rejection of the same work under another number, in the words of [`Entry::said`].
    despite: Vec<String>,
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
    /// Other projects of the repository that have entries of this chain, while all of theirs are here. Each with whether it lacks one of these:
    /// then somebody has signed here alone, and it fails.
    twins: BTreeMap<String, bool>,
}

impl Chain {
    /// Reads and verifies the chain of the project at `root`.
    pub(super) fn read(root: &Path) -> Self {
        let mut chain = Self::default();
        let root = &root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        if let Err((file, why)) = is_plain(root) {
            chain.wrong(&file, why);
        }
        let (mut waiting, mut files): (Vec<Entry>, Vec<PathBuf>) = (Vec::new(), Vec::new());
        files.extend(fs::read_dir(root.join(DIR)).into_iter().flatten().flatten().map(|entry| entry.path()));
        files.sort();
        for path in files.iter().filter(|path| path.extension().is_some_and(|x| x == "toml")) {
            match Entry::read(path) {
                Ok(entry) if entry.is_signed => match waiting.iter_mut().find(|other| other.hash == entry.hash) {
                    Some(same) => same.copies.push(entry.file),
                    None => waiting.push(entry),
                },
                Ok(entry) => chain.drafts.push(entry),
                Err(why) => chain.wrong(&name(path), why),
            }
        }
        for signature in files.iter().filter(|path| path.extension().is_some_and(|x| x == "sig") && !path.with_extension("").exists()) {
            chain.wrong(&name(signature), "this signs an entry that is not there: an entry is never taken away, bring it back from Git".to_string());
        }
        match gone(root, &waiting.iter().map(|entry| entry.hash.clone()).collect()) {
            Ok((gone, twins)) => {
                chain.twins = if gone.values().any(Option::is_some) { BTreeMap::new() } else { twins };
                for (file, other) in gone {
                    let how = other.map_or_else(
                        || format!("Bring both files back: `git log --full-history -- ':(top,icase){file}*'`"),
                        |other| format!(
                            "{other} has it: one of the two is a copy of the other, and both went on with the same approvals. {APART}"
                        ),
                    );
                    chain.wrong(&file, format!("Git had this entry with its signature and it is gone: an entry is never taken away. {how}"));
                }
            }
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

    /// The entry that was written to approve this text and is not signed yet, if it is one that somebody can sign here: after all
    /// that is here now and, for a release, of the source that is here. Whoever asks is told to sign it, so it has to be what they see.
    pub(super) fn draft(&self, id: &str, digest: &str, source: &[String]) -> Option<&Entry> {
        let ends: BTreeSet<String> = self.ends().into_iter().collect();
        let is_it = |draft: &&Entry| {
            let after: BTreeSet<String> = draft.after.iter().cloned().collect();
            draft.about == id && draft.record == digest && draft.is_approval && draft.source == source && after == ends
        };
        self.drafts.iter().find(is_it)
    }

    /// What was said last of the record `id`, whose hash is `digest` and whose work is that of `owner`.
    pub(super) fn word(&self, id: &str, digest: &str, owner: Option<&str>) -> Word {
        let latest = self.latest(id);
        let open = |why: String| Word::Open(format!("{id} ({why})"));
        let who = |entry: &Entry| format!("{} {}", entry.by, if entry.is_approval { "approved" } else { "rejected" });
        match latest[..] {
            [] => open("nobody has signed it".to_string()),
            [one] if !one.is_approval => open(format!("{} it", who(one))),
            _ if latest.iter().all(|entry| entry.is_approval && entry.record == digest) => {
                // Where there is somebody else, nobody approves their own work.
                match owner.filter(|owner| self.people.len() > 1 && latest.iter().all(|entry| entry.by.eq_ignore_ascii_case(owner.trim()))) {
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

    /// The rejections that stand and are of the same work as the release `id`, which has the `stories` and the `source`, under another number: among
    /// all that is here, or among what the approval `at` came after. Each in the words that an approval has to have.
    fn rejected(&self, id: &str, stories: &[String], source: &[String], at: Option<usize>) -> Vec<String> {
        let all = at.map_or_else(|| (0..self.entries.len()).collect(), |at| self.before[at].clone());
        let about = |at: usize, is_approval: bool| Some(&self.entries[at]).filter(|entry| self.counts[at] && entry.is_approval == is_approval);
        let is_same = |entry: &Entry| (!source.is_empty() && entry.source == source) || entry.stories.iter().any(|story| stories.contains(story));
        let standing = all.iter().filter_map(|at| Some((*at, about(*at, false)?))).filter(|(at, rejection)| {
            let is_undone = all.iter().any(|later| self.before[*later].contains(at) && about(*later, true).is_some_and(|later| later.about == rejection.about));
            rejection.about != id && is_same(rejection) && !is_undone
        });
        standing.map(|(_, rejection)| rejection.said()).collect()
    }

    /// See [`Chain::rejected`], for somebody who is about to approve.
    pub(super) fn rejected_before(&self, id: &str, stories: &[String], source: &[String]) -> Vec<String> {
        self.rejected(id, stories, source, None)
    }

    /// What the last approval of the release `id` does not say it knows of. Whoever signs need not be who wrote the entry, and need not have
    /// seen what a command said: so it has to be in the text that is signed.
    pub(super) fn unnamed(&self, id: &str) -> Vec<String> {
        let latest = self.latest(id);
        let approvals = latest.into_iter().filter(|entry| entry.is_approval).filter_map(|entry| Some((entry, self.at(&entry.hash)?)));
        approvals.flat_map(|(entry, at)| self.rejected(id, &entry.stories, &entry.source, Some(at)).into_iter().filter(|said| !entry.despite.contains(said))).collect()
    }

    /// Who of those who may approve has rejected the release `id` in a part of this chain that is on another branch or tag, with no approval after
    /// it: a commit from before the rejection does not know of it. Only what this clone has can be asked.
    ///
    /// # Errors
    /// When Git or `ssh-keygen` cannot say.
    pub(super) fn rejected_elsewhere(&self, root: &Path, id: &str) -> Result<Vec<String>, String> {
        let (had, texts) = history(root, "--all", &format!(":(top,glob,icase)**/{DIR}/*"))?;
        let mut all: BTreeMap<String, (Entry, String)> = BTreeMap::new();
        for (file, blobs) in &had {
            for blob in blobs {
                let Ok(entry) = Entry::parse(&texts[blob]) else { continue };
                let signatures = had.get(&format!("{file}.sig")).into_iter().flatten();
                let mut is_signed = self.at(&entry.hash).is_some();
                for signature in signatures {
                    is_signed = is_signed || entry.signed_by(&self.people, &texts[blob], &texts[signature])?.is_some();
                }
                if is_signed {
                    all.insert(entry.hash.clone(), (entry, blob.clone()));
                }
            }
        }
        let before = |entry: &Entry| {
            let (mut found, mut pending) = (BTreeSet::new(), entry.after.clone());
            while let Some(hash) = pending.pop() {
                pending.extend(all.get(&hash).filter(|_| !found.contains(&hash)).map(|(entry, _)| entry.after.clone()).unwrap_or_default());
                found.insert(hash);
            }
            found
        };
        let of_it = |is_approval: bool| all.values().filter(move |(entry, _)| entry.about == id && entry.is_approval == is_approval);
        let mut found = Vec::new();
        for (rejection, blob) in of_it(false).filter(|(entry, _)| self.at(&entry.hash).is_none()) {
            // Another project of the repository can have a release of the same number, and a chain of its own.
            let is_ours = before(rejection).iter().any(|hash| self.at(hash).is_some());
            if is_ours && !of_it(true).any(|(approval, _)| before(approval).contains(&rejection.hash)) {
                let commit = git(root, &["log", "--all", "-1", "--format=%H", &format!("--find-object={blob}")])?;
                let place = git(root, &["for-each-ref", "--count=1", "--format=%(refname:short)", "--contains", commit.trim()])?;
                found.push(format!("{}, on `{}`, which this commit does not have", rejection.said(), place.trim()));
            }
        }
        Ok(found)
    }

    /// What to do about a copy of the project, as long as nothing is missing here. Empty without one.
    pub(super) fn of_twins(&self) -> String {
        if self.twins.is_empty() {
            return String::new();
        }
        let twins = self.twins.keys().cloned().collect::<Vec<_>>().join(" and ");
        if self.twins.values().any(|lacks_one| *lacks_one) {
            return format!("{twins} has the same approvals up to a point, so one is a copy of the other, and what was signed here since makes the other fail. {APART}");
        }
        format!(
            "{twins} has the same approvals, so one is a copy of the other, and once either signs the other fails. Before that, take `{DIR}` out of the copy and let it begin a \
             list of its own. If the copy is committed already, move it to another directory as well"
        )
    }

    /// How many entries count.
    pub(super) fn verified(&self) -> usize {
        self.counts.iter().filter(|counts| **counts).count()
    }
}

impl Entry {
    /// What this says, in one line that means no other entry.
    fn said(&self) -> String {
        format!("{} was {} by {}: {} ({})", self.about, if self.is_approval { "approved" } else { "rejected" }, self.by, self.because, &self.hash[..16])
    }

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
        let mut wrong = misuses("", &keys, must, &["because", "source", "stories", "despite", "begins"], &["after", APPROVERS, "source", "stories", "despite"]);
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
            stories: all("stories"),
            because: of("because"),
            despite: all("despite"),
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
        for path in std::iter::once(&self.file).chain(&self.copies).map(|file| root.join(file)) {
            let (Ok(source), Ok(signature)) = (read_text(&path), read_text(&path.with_extension("toml.sig"))) else { continue };
            if let Some(signer) = self.signed_by(people, &source, &signature)? {
                return Ok(Some(signer));
            }
        }
        Ok(None)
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

/// The files of the chain below `root` that were read as an entry, from `root`, and whether it is signed.
pub(super) fn entry_files(root: &Path) -> Vec<(String, bool)> {
    let files = fs::read_dir(root.join(DIR)).into_iter().flatten().flatten().map(|entry| entry.path());
    files.filter(|path| path.extension().is_some_and(|x| x == "toml")).filter_map(|path| Some((name(&path), Entry::read(&path).ok()?.is_signed))).collect()
}

/// Whether the chain is a plain directory with its own name, here and in Git. Behind a link or in other letters Git would be asked about
/// a place where it has nothing.
fn is_plain(root: &Path) -> Result<(), (String, String)> {
    let mut at = root.to_path_buf();
    for part in DIR.split('/') {
        let names = fs::read_dir(&at).into_iter().flatten().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned());
        let names: Vec<String> = names.filter(|name| name.eq_ignore_ascii_case(part)).collect();
        let Some(name) = names.iter().find(|name| *name == part).or(names.first()) else { break };
        at.push(name);
        if name != part || fs::symlink_metadata(&at).is_ok_and(|kind| kind.is_symlink()) {
            return Err((DIR.to_string(), format!("`{}` has to be a directory of this name, and no link and not in other letters", at.display())));
        }
    }
    let listed = git(root, &["ls-files", "-z", "--", &format!(":(icase){DIR}")]).unwrap_or_default();
    match listed.split('\0').find(|file| !file.is_empty() && !file.starts_with(&format!("{DIR}/"))) {
        Some(other) => Err((other.to_string(), format!("Git has this in other letters than `{DIR}`, or as a link: `git mv` it"))),
        None => Ok(()),
    }
}

/// Files by their path in small letters, each with the blobs it ever had.
type Had = BTreeMap<String, BTreeSet<String>>;

/// Missing entries by file, each with the other project that has it now.
type Gone = BTreeMap<String, Option<String>>;

/// Every blob that the `files` ever had in the history of `from`, and the text of each. Each commit against each of its parents: without that,
/// Git leaves out the side of a merge that lost. With `-z`, or it writes `caf\303\251` for `café`.
///
/// # Errors
/// When Git does not have all of it.
fn history(root: &Path, from: &str, files: &str) -> Result<(Had, BTreeMap<String, String>), String> {
    let log = ["log", "--full-history", "-m", "--root", "--raw", "-z", "--no-abbrev", "--no-renames", "--format=", from, "--", files];
    let log = git(root, &log)?;
    let (mut had, mut texts) = (Had::new(), BTreeMap::new());
    let mut parts = log.split('\0').map(|part| part.trim_start_matches('\n'));
    while let Some(part) = parts.next() {
        // `:<mode> <mode> <blob> <blob> <letter>`, before and after, and then the path.
        if let Some(about) = part.strip_prefix(':') {
            let blobs = about.split(' ').skip(2).take(2).filter(|blob| blob.bytes().any(|b| b != b'0'));
            had.entry(parts.next().unwrap_or_default().to_lowercase()).or_default().extend(blobs.map(str::to_string));
        }
    }
    for blob in had.values().flatten() {
        let text = git(root, &["cat-file", "blob", blob]).map_err(|_| "this clone does not have every earlier file: `git fetch --refetch` from a full one".to_string())?;
        texts.insert(blob.clone(), text.replace("\r\n", "\n"));
    }
    Ok((had, texts))
}

/// The entries that Git ever had with a good signature, on any side of a merge, and that are not among `here`, by file. Of this project:
/// those of every directory that this chain ever was in, which is one that had an entry of it. And those of a directory that is no project
/// any more, or the chain could be left behind and another begun. With each goes the other project that has it now, if one does. It is missing
/// all the same: a copy from before a rejection would look approved.
///
/// The second answer is every other project that has an entry of this chain, and whether it lacks another one.
///
/// An entry with a signature that nobody in any list made was never one. It may go, or a wrong key could not be put right.
///
/// # Errors
/// When Git does not have all of it.
fn gone(root: &Path, here: &BTreeSet<String>) -> Result<(Gone, BTreeMap<String, bool>), String> {
    if git(root, &["rev-parse", "--git-dir"]).is_err() {
        let why = "this is no Git repository, and it is Git that knows whether an entry is missing";
        return if root.join(DIR).is_dir() { Err(why.to_string()) } else { Ok((Gone::new(), BTreeMap::new())) };
    }
    if git(root, &["rev-parse", "--verify", "HEAD^{commit}"]).is_err() {
        return Ok((Gone::new(), BTreeMap::new()));
    }
    if git(root, &["rev-parse", "--is-shallow-repository"])?.trim() == "true" {
        return Err("this clone has only the newest commits: `git fetch --unshallow`".to_string());
    }
    let (had, texts) = history(root, "HEAD", &format!(":(top,glob,icase)**/{DIR}/*"))?;
    let directory = |file: &str| file.rsplit_once('/').map_or(String::new(), |(directory, _)| directory.to_string());
    let mut own: BTreeSet<String> = history(root, "HEAD", &format!(":(glob,icase){DIR}/*"))?.0.keys().map(|file| directory(file)).collect();
    let of = |file: &str| had.get(file).into_iter().flatten().map(|blob| texts[blob].as_str());
    let everybody: People = texts.values().filter_map(|text| Entry::parse(text).ok()).flat_map(|entry| entry.people).collect();
    // The signed entries of each directory.
    let mut signed: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for file in had.keys().filter(|file| had.contains_key(&format!("{file}.sig"))) {
        for (text, entry) in of(file).filter_map(|text| Some((text, Entry::parse(text).ok()?))) {
            let mut is_signed = here.contains(&entry.hash);
            for signature in of(&format!("{file}.sig")) {
                is_signed = is_signed || entry.signed_by(&everybody, text, signature)?.is_some();
            }
            if is_signed {
                signed.entry(directory(file)).or_default().insert(entry.hash, file.clone());
            }
        }
    }
    // Where this chain was: here, and wherever one of its entries was.
    let mut ours: BTreeSet<String> = here.clone();
    loop {
        let joined = signed.iter().filter(|(place, entries)| own.contains(*place) || entries.keys().any(|hash| ours.contains(hash)));
        let (places, hashes): (Vec<String>, Vec<Vec<String>>) = joined.map(|(place, entries)| (place.clone(), entries.keys().cloned().collect())).unzip();
        let before = (own.len(), ours.len());
        own.extend(places);
        ours.extend(hashes.into_iter().flatten());
        if before == (own.len(), ours.len()) {
            break;
        }
    }
    let top = PathBuf::from(git(root, &["rev-parse", "--show-toplevel"])?.trim_end_matches('\n'));
    let listed = git(&top, &["ls-files", "-z", "--cached", "--others", "--", &format!(":(glob)**/{DIR}/*.toml")])?;
    // Where each signed entry of another project is.
    let mut elsewhere: BTreeMap<String, String> = BTreeMap::new();
    let mut theirs: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for file in listed.split('\0') {
        let Some((project, _)) = file.split_once(DIR).filter(|(project, _)| top.join(project) != root && Settings::is_set(&top.join(project)) == Some(true)) else { continue };
        if let Some(entry) = Entry::read(&top.join(file)).ok().filter(|entry| entry.is_signed) {
            let project = if project.is_empty() { "the project at the top of the repository".to_string() } else { format!("`{}`", project.trim_end_matches('/')) };
            theirs.entry(project.clone()).or_default().insert(entry.hash.clone());
            elsewhere.insert(entry.hash, project);
        }
    }
    let mut gone = Gone::new();
    for (place, entries) in &signed {
        let missing = entries.iter().filter(|(hash, _)| !here.contains(*hash) && (own.contains(place) || !elsewhere.contains_key(*hash)));
        gone.extend(missing.map(|(hash, file)| (file.clone(), elsewhere.get(hash).cloned())));
    }
    let twins = theirs.into_iter().filter(|(_, entries)| !entries.is_disjoint(here)).map(|(project, entries)| (project, !here.is_subset(&entries)));
    Ok((gone, twins.collect()))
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
