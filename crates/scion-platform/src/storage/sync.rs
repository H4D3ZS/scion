//! Data that works without a network: shown and changed at once, sent when there is a connection.
//!
//! A [`Replica`] holds what the server had when it was last asked, and the changes made here since. What a
//! screen shows is the one with the others on top, so a refresh never takes away what somebody has just
//! typed. It reads nothing and sends nothing. The app does both:
//!
//! - **Save it in the app's own document**, in the write that saves everything else ([`SaveFile`]). The change
//!   and the note that it has to be sent then reach the disk together or not at all, and both are
//!   there after a crash.
//! - **Send with a loop**, when the app opens, after a change, when the network is back, and from a background
//!   task. Save **before you send** and after the answer: a change that went out and was never answered may have been
//!   made, and only what is on the disk remembers it after a crash.
//!
//! ```
//! # use scion_core::Failure;
//! # use scion_platform::storage::sync::{Change, Replica, Reply, Resolution};
//! # use serde::{Deserialize, Serialize};
//! #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
//! struct Rename { list: u32, to: String }
//!
//! impl Change for Rename {
//!     type State = std::collections::BTreeMap<u32, String>;
//!     type Record = String;
//!     fn record(&self) -> String { format!("list/{}", self.list) }
//!     fn apply(&self, lists: &mut Self::State) { lists.insert(self.list, self.to.clone()); }
//!     fn adopt(&self, theirs: &String, lists: &mut Self::State) { lists.insert(self.list, theirs.clone()); }
//!     // Two people renamed the list. Neither name is right without asking.
//!     fn on_conflict(&self, _theirs: &String) -> Resolution<Self> { Resolution::Ask }
//! }
//!
//! # fn send(_: &scion_platform::storage::sync::Entry<Rename>) -> Result<Reply<String>, Failure> {
//! #     Ok(Reply::Done { version: Some("2".into()) })
//! # }
//! let mut lists = Replica::<Rename>::new("this-phone", Default::default());
//! lists.change(Rename { list: 1, to: "Lisbon".into() }, 1_767_000_000_000);
//! assert_eq!(lists.view()[&1], "Lisbon", "shown at once");
//!
//! let run = lists.begin_run();
//! while let Some(entry) = lists.next(run) {
//!     // save the document here
//!     let answer = send(&entry); // POST with `Idempotency-Key: entry.key`
//!     lists.settle(run, &entry, answer);
//!     // and here
//! }
//! assert_eq!(lists.waiting(), 0);
//! ```
//!
//! [`SaveFile`]: super::SaveFile

use std::collections::{BTreeMap, BTreeSet};

use scion_core::Failure;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How often a server may turn a change down before the app is asked what to do. A change that got no answer
/// does not count: a week without a network is no reason to give up.
pub const MAX_REFUSALS: u32 = 8;

/// A change to one record of a server, made here first.
///
/// `apply` sets values and does not add to them. It is replayed over every answer of the server, and one of
/// those may have the change already: adding 5 to a balance twice is wrong, putting transaction 17 in the list
/// twice is not.
pub trait Change: Clone + Serialize + DeserializeOwned {
    /// Everything a refresh brings.
    type State: Clone + Serialize + DeserializeOwned;
    /// One record, as the server returns it with a conflict.
    type Record;

    /// Which record it changes. Changes to one record are sent in order, and one that is stuck holds back the
    /// later ones of its own record and nothing else.
    fn record(&self) -> String;

    /// Makes the change in `state`.
    fn apply(&self, state: &mut Self::State);

    /// Puts the server's record into `state`, over ours.
    fn adopt(&self, theirs: &Self::Record, state: &mut Self::State);

    /// The record was changed on the server since the user saw it. There is no default, because every answer
    /// loses something: decide it for each type.
    fn on_conflict(&self, theirs: &Self::Record) -> Resolution<Self>;
}

/// What becomes of a change that met a newer record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution<C> {
    /// Send this, which was made with their record in hand: both edits merged, or the change as it is where
    /// ours is meant to win.
    Send(C),
    /// Theirs wins and the change is gone. [`Replica::settle`] answers [`Settled::Dropped`], for the app to say.
    TakeTheirs,
    /// Hold it until the user has decided. See [`Replica::held`].
    Ask,
}

/// The server's answer to one change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply<R> {
    /// It has the change, now or from an earlier try with the same key.
    Done {
        /// The record's version from now on, if it has versions (`ETag`).
        version: Option<String>,
    },
    /// The record is not the one the change was made to, and nothing was changed.
    Conflict {
        /// The record as it is.
        theirs: R,
        /// Its version.
        version: Option<String>,
    },
    /// It will never take this change: the values are wrong, or the user may not make it.
    Refused(String),
}

/// Why a change waits for the user and not for the network.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Held {
    /// The server refused it.
    Refused(String),
    /// Somebody else changed the record, and [`Change::on_conflict`] said to ask.
    Conflict,
    /// The server failed on it [`MAX_REFUSALS`] times; the text is from the last time.
    GaveUp(String),
    /// **It was done, as it was first sent**, and the user has corrected it since. This is no [`Self::Conflict`]: nobody
    /// else was there, and something has happened. The server gives no versions, so it cannot be told that the correction
    /// is the same change: a payment that is sent again is paid again. Say both halves, from [`Entry::made`] and
    /// [`Entry::change`]: "20 was paid. Your change to 25 was not made." [`Replica::retry`] sends the correction on top,
    /// [`Replica::discard`] leaves it at what was done.
    Made,
}

/// One change on its way to the server.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry<C> {
    /// Names the entry in this replica.
    pub number: u64,
    /// Send it as `Idempotency-Key`. It is the same for every try, so a server that remembers it makes the
    /// change once however often the answer is lost. Another content has another key.
    pub key: String,
    /// The record it changes.
    pub record: String,
    /// The change.
    pub change: C,
    /// The version of the record the user was looking at. Send it as `If-Match`.
    pub based_on: Option<String>,
    /// When it was made, for "waiting since".
    pub made_at_ms: u64,
    /// Why it waits for the user, if it does.
    pub held: Option<Held>,
    /// What the server has already done, while it is held as [`Held::Made`].
    pub made: Option<C>,
    revision: u32,
    tries: u32,
    refusals: u32,
    /// What went out and has no certain answer yet.
    sent: Option<Sent<C>>,
    /// The run that has tried it already.
    #[serde(skip)]
    tried_in: u64,
}

/// A change as it went out. The server may have made it, so whatever the user makes of it since, this goes out first, with
/// the same key, until there is an answer: then it was made once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Sent<C> {
    key: String,
    record: String,
    change: C,
    based_on: Option<String>,
    /// It went out before this try, and nobody knows what came of that.
    is_unsure: bool,
}

/// What [`Replica::settle`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Settled {
    /// The server has it.
    Synced,
    /// The user corrected it while it was on its way. What was sent is dealt with, and the correction goes out next.
    Corrected,
    /// It met a conflict and goes out again as [`Resolution::Send`] said.
    Resolved,
    /// It met a conflict and theirs was taken. The user's change is gone, so tell them.
    Dropped,
    /// It waits for the user.
    Held(Held),
    /// It is still queued, and the next run tries again.
    Waiting(Failure),
    /// There is no such entry: an earlier answer had settled it.
    Unknown,
}

/// A refresh that was asked for. See [`Replica::ask`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket(u64);

/// One pass over the queue. See [`Replica::begin_run`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run(u64);

/// An entry, or something in its place that this version cannot read. That is kept as it is: a later version
/// may know it, and dropping it would lose a change without a word.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum Slot<C> {
    Entry(Entry<C>),
    Damaged(Value),
}

impl<C> Slot<C> {
    /// The records it is about: its own, and the one it was sent for before the user corrected that.
    fn records(&self) -> Vec<&str> {
        match self {
            Self::Entry(entry) => {
                let sent = entry.sent.as_ref().map(|sent| sent.record.as_str());
                sent.into_iter().filter(|record| *record != entry.record).chain([entry.record.as_str()]).collect()
            }
            Self::Damaged(value) => value.get("record").and_then(Value::as_str).into_iter().collect(),
        }
    }
}

/// The server's data as last seen, and the changes made here since. See the [module](self).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(bound = "")]
pub struct Replica<C: Change> {
    device: String,
    base: C::State,
    versions: BTreeMap<String, String>,
    queue: Vec<Slot<C>>,
    last_number: u64,
    #[serde(skip)]
    asked: u64,
    /// Refreshes up to this one were asked for before something newer was known.
    #[serde(skip)]
    outdated: u64,
    #[serde(skip)]
    run: u64,
    /// The current run met something that stops every entry: no network, no session.
    #[serde(skip)]
    stopped: bool,
}

impl<C: Change> Replica<C> {
    /// A replica of `base` with nothing to send. `device` is part of every idempotency key: it has to differ
    /// between two installations of one user.
    #[must_use]
    pub fn new(device: impl Into<String>, base: C::State) -> Self {
        Self {
            device: device.into(),
            base,
            versions: BTreeMap::new(),
            queue: Vec::new(),
            last_number: 0,
            asked: 0,
            outdated: 0,
            run: 0,
            stopped: false,
        }
    }

    /// What to show: the server's data with every change made here on top, those that are held included.
    #[must_use]
    pub fn view(&self) -> C::State {
        let mut state = self.base.clone();
        for entry in self.entries() {
            entry.change.apply(&mut state);
        }
        state
    }

    /// Makes a change and queues it. `now_ms` is the time of day.
    pub fn change(&mut self, change: C, now_ms: u64) -> u64 {
        self.last_number += 1;
        let number = self.last_number;
        let record = change.record();
        self.queue.push(Slot::Entry(Entry {
            number,
            key: key(&self.device, number, now_ms, 0),
            based_on: self.versions.get(&record).cloned(),
            record,
            change,
            made_at_ms: now_ms,
            held: None,
            made: None,
            revision: 0,
            tries: 0,
            refusals: 0,
            sent: None,
            tried_in: 0,
        }));
        number
    }

    // -- reading from the server ---------------------------------------------------------------

    /// Call it when a refresh is sent, and give the ticket back with the answer.
    pub fn ask(&mut self) -> Ticket {
        self.asked += 1;
        Ticket(self.asked)
    }

    /// Takes the answer to a refresh: everything the server has, and the versions of its records. Changes that
    /// wait stay on top of it.
    ///
    /// `false`, with nothing changed, for an answer that is older than what is known: a later refresh was
    /// answered first, or a change arrived in the meantime and may be missing from it. Ask again.
    #[must_use]
    pub fn refresh(&mut self, ticket: Ticket, state: C::State, versions: BTreeMap<String, String>) -> bool {
        if ticket.0 <= self.outdated {
            return false;
        }
        self.outdated = ticket.0;
        self.base = state;
        self.versions = versions;
        true
    }

    // -- sending -------------------------------------------------------------------------------

    /// Starts a pass over the queue, in which every entry is tried once. An earlier run ends; an answer it
    /// still waits for is taken all the same.
    pub fn begin_run(&mut self) -> Run {
        self.run += 1;
        self.stopped = false;
        Run(self.run)
    }

    /// The next change to send in `run`, or `None` when it is over. Those tried least often come first, so one
    /// that never gets an answer cannot keep the others from going out.
    ///
    /// **Save before you send it.** From here on it may have been made, and one that was corrected since goes out as it
    /// was first, until the server has said what became of that.
    #[must_use]
    pub fn next(&mut self, run: Run) -> Option<Entry<C>> {
        if run.0 != self.run || self.stopped {
            return None;
        }
        // Behind the first of its record, whatever is wrong with that one.
        let mut seen = BTreeSet::new();
        let first_of_record = |slot: &&Slot<C>| {
            let records = slot.records();
            let is_first = records.iter().all(|record| !seen.contains(*record));
            seen.extend(records.into_iter().map(str::to_owned));
            is_first
        };
        let number = self
            .queue
            .iter()
            .filter(first_of_record)
            .filter_map(|slot| match slot {
                Slot::Entry(entry) => (entry.held.is_none() && entry.tried_in != run.0).then_some(entry),
                Slot::Damaged(_) => None,
            })
            .min_by_key(|entry| (entry.tries, entry.number))?
            .number;
        let entry = self.queue.iter_mut().find_map(|slot| match slot {
            Slot::Entry(entry) if entry.number == number => Some(entry),
            _ => None,
        })?;
        let sent = match entry.sent.take() {
            // It went out before and has no answer.
            Some(sent) => Sent { is_unsure: true, ..sent },
            None => Sent {
                key: entry.key.clone(),
                record: entry.record.clone(),
                change: entry.change.clone(),
                based_on: entry.based_on.clone(),
                is_unsure: false,
            },
        };
        entry.sent = Some(sent.clone());
        let Sent { key, record, change, based_on, .. } = sent;
        Some(Entry { key, record, change, based_on, ..entry.clone() })
    }

    /// Takes the server's answer to `sent`, the entry as [`Self::next`] gave it. Save afterwards: until then a crash
    /// sends it again, which the key makes harmless.
    ///
    /// The user may have corrected the change while it was on its way ([`Self::amend`]). The answer is about what was
    /// sent: the server has that, and the correction still has to go.
    pub fn settle(&mut self, run: Run, sent: &Entry<C>, answer: Result<Reply<C::Record>, Failure>) -> Settled {
        let at = self.queue.iter().position(|slot| matches!(slot, Slot::Entry(entry) if entry.number == sent.number));
        let Some(at) = at else { return Settled::Unknown };
        let Slot::Entry(entry) = &mut self.queue[at] else { return Settled::Unknown };
        let is_corrected = entry.key != sent.key;
        if !is_corrected {
            entry.tried_in = entry.tried_in.max(run.0);
        }
        match answer {
            Ok(Reply::Done { version }) => {
                entry.sent = None;
                let record = sent.record.clone();
                // A refresh that came since the change was made has another version of the record. The server took the
                // change before that, and this is the answer it remembers: what the refresh brought is newer.
                let is_old_news = self.versions.get(&record) != sent.based_on.as_ref();
                if !is_old_news {
                    sent.change.apply(&mut self.base);
                }
                let is_same_record = entry.record == record;
                if !is_corrected {
                    self.queue.remove(at);
                } else if is_same_record {
                    entry.based_on.clone_from(&version);
                    if version.is_none() {
                        entry.held = Some(Held::Made);
                        entry.made = Some(sent.change.clone());
                    }
                }
                // What the user changed next, they changed on top of this. An entry based on anything else has
                // not seen the record as it is, and has to meet its own conflict.
                for slot in &mut self.queue {
                    if let Slot::Entry(later) = slot
                        && later.record == record
                        && later.number > sent.number
                        && later.based_on == sent.based_on
                    {
                        later.based_on.clone_from(&version);
                    }
                }
                let version_is_missing = version.is_none();
                if !is_old_news {
                    self.remember(record, version);
                }
                match (is_corrected, is_same_record && version_is_missing) {
                    (false, _) => Settled::Synced,
                    (true, true) => Settled::Held(Held::Made),
                    (true, false) => Settled::Corrected,
                }
            }
            // It was not made, so what the user made of it since is all there is to send.
            Ok(Reply::Conflict { theirs, version }) if entry.record != sent.record => {
                entry.sent = None;
                sent.change.adopt(&theirs, &mut self.base);
                self.remember(sent.record.clone(), version);
                Settled::Corrected
            }
            Ok(Reply::Conflict { theirs, version }) => {
                entry.sent = None;
                entry.change.adopt(&theirs, &mut self.base);
                let record = entry.record.clone();
                let settled = match entry.change.on_conflict(&theirs) {
                    Resolution::Send(change) => {
                        entry.based_on.clone_from(&version);
                        entry.replace(&self.device, change);
                        // It went out and came back, so it counts: two devices could do this for ever.
                        let held = entry.refused("the record keeps changing".to_owned());
                        if held.is_none() {
                            entry.tried_in = 0;
                        }
                        // The rule was asked with their record in hand, so its answer is about the later ones too.
                        self.carry_over(sent.number);
                        held.map_or(Settled::Resolved, Settled::Held)
                    }
                    Resolution::TakeTheirs => {
                        self.queue.remove(at);
                        Settled::Dropped
                    }
                    Resolution::Ask => {
                        entry.based_on.clone_from(&version);
                        entry.held = Some(Held::Conflict);
                        Settled::Held(Held::Conflict)
                    }
                };
                self.remember(record, version);
                settled
            }
            // What was refused is not what the user wants any more.
            Ok(Reply::Refused(_)) if is_corrected => {
                entry.sent = None;
                Settled::Corrected
            }
            Ok(Reply::Refused(why)) => {
                entry.sent = None;
                entry.held = Some(Held::Refused(why.clone()));
                Settled::Held(Held::Refused(why))
            }
            Err(failure) => {
                match &failure {
                    Failure::Failed(why) => {
                        entry.tries += 1;
                        entry.is_unsure();
                        if let Some(held) = entry.refused(why.clone()) {
                            return Settled::Held(held);
                        }
                    }
                    Failure::Unsupported(why) => {
                        entry.sent = None;
                        let held = Held::Refused(why.clone());
                        entry.held = Some(held.clone());
                        return Settled::Held(held);
                    }
                    // Nobody answered, or nobody will before something is done: the others would fare the same.
                    Failure::Inconclusive(_) => {
                        entry.tries += 1;
                        entry.is_unsure();
                        self.stopped |= run.0 == self.run;
                    }
                    // It did not go out this time.
                    Failure::NotExecuted(_) | Failure::Blocked(_) => {
                        entry.sent.take_if(|sent| !sent.is_unsure);
                        self.stopped |= run.0 == self.run;
                    }
                }
                Settled::Waiting(failure)
            }
        }
    }

    /// What a change makes from now on is based on. A refresh that is out was asked for before this.
    fn remember(&mut self, record: String, version: Option<String>) {
        self.outdated = self.asked;
        match version {
            Some(version) => self.versions.insert(record, version),
            None => self.versions.remove(&record),
        };
    }

    // -- what the user has to know -------------------------------------------------------------

    /// How many changes the server does not have, damaged ones included.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.queue.len()
    }

    /// Every change the server does not have, in the order they were made.
    pub fn entries(&self) -> impl Iterator<Item = &Entry<C>> {
        self.queue.iter().filter_map(|slot| match slot {
            Slot::Entry(entry) => Some(entry),
            Slot::Damaged(_) => None,
        })
    }

    /// The changes that wait for the user. Each needs one of [`Self::retry`], [`Self::amend`] or
    /// [`Self::discard`].
    pub fn held(&self) -> impl Iterator<Item = &Entry<C>> {
        self.entries().filter(|entry| entry.held.is_some())
    }

    /// What is in the queue and cannot be read, as it was saved. It is never sent and never dropped on its own.
    pub fn damaged(&self) -> impl Iterator<Item = &Value> {
        self.queue.iter().filter_map(|slot| match slot {
            Slot::Entry(_) => None,
            Slot::Damaged(value) => Some(value),
        })
    }

    /// Takes the damaged entries out of the queue, once the user was told or they are kept elsewhere.
    pub fn take_damaged(&mut self) -> Vec<Value> {
        let (damaged, queue) =
            std::mem::take(&mut self.queue).into_iter().partition(|slot| matches!(slot, Slot::Damaged(_)));
        self.queue = queue;
        damaged
            .into_iter()
            .filter_map(|slot: Slot<C>| match slot {
                Slot::Damaged(value) => Some(value),
                Slot::Entry(_) => None,
            })
            .collect()
    }

    /// Sends a held change again as it is. After [`Held::Conflict`] that puts ours over theirs, and so does every later
    /// change to the same record that writes over the same: nobody is asked again about their own change.
    pub fn retry(&mut self, number: u64) -> bool {
        self.decided(number);
        self.with_entry(number, |entry, _| entry.release())
    }

    /// Sends `change` in the place of the one with this number, on whatever record it is about. When that one went out
    /// already and was not answered, it goes out once more as it was, so that it is made once, and this one after it.
    pub fn amend(&mut self, number: u64, change: C) -> bool {
        self.decided(number);
        let record = change.record();
        let version = self.versions.get(&record).cloned();
        self.with_entry(number, |entry, device| {
            if entry.record != record {
                (entry.record, entry.based_on) = (record, version);
            }
            entry.replace(device, change);
            entry.release();
        })
    }

    /// The user decided about the conflict that entry `number` met, with the server's record in front of them.
    fn decided(&mut self, number: u64) {
        if self.entries().any(|entry| entry.number == number && entry.held == Some(Held::Conflict)) {
            self.carry_over(number);
        }
    }

    /// Entry `number` met a conflict and goes over the server's record. A later change to it that leaves nothing of this
    /// one goes over it for the same reason. One that touches something else, which nobody was asked about, meets a
    /// conflict of its own.
    fn carry_over(&mut self, number: u64) {
        let Some(first) = self.entries().find(|entry| entry.number == number).cloned() else { return };
        let state_after = |changes: &[&C]| {
            let mut state = self.base.clone();
            changes.iter().for_each(|change| change.apply(&mut state));
            serde_json::to_value(state).ok()
        };
        let covers = |later: &Entry<C>| {
            let alone = state_after(&[&later.change]);
            alone.is_some() && alone == state_after(&[&first.change, &later.change])
        };
        let later = |entry: &&Entry<C>| entry.record == first.record && entry.number > number;
        let covered: Vec<u64> = self.entries().filter(later).filter(|entry| covers(entry)).map(|entry| entry.number).collect();
        for slot in &mut self.queue {
            if let Slot::Entry(entry) = slot
                && covered.contains(&entry.number)
            {
                entry.based_on.clone_from(&first.based_on);
            }
        }
    }

    /// Drops a change the user gave up. What the server has is shown again.
    ///
    /// One that was sent and never answered may have been made all the same. Refresh afterwards.
    pub fn discard(&mut self, number: u64) -> bool {
        let before = self.queue.len();
        self.queue.retain(|slot| !matches!(slot, Slot::Entry(entry) if entry.number == number));
        self.queue.len() != before
    }

    fn with_entry(&mut self, number: u64, change: impl FnOnce(&mut Entry<C>, &str)) -> bool {
        let entry = self.queue.iter_mut().find_map(|slot| match slot {
            Slot::Entry(entry) if entry.number == number => Some(entry),
            _ => None,
        });
        entry.map(|entry| change(entry, &self.device)).is_some()
    }
}

impl<C: Change> Entry<C> {
    /// Another content under the old key would get the old content's answer.
    fn replace(&mut self, device: &str, change: C) {
        self.revision += 1;
        self.key = key(device, self.number, self.made_at_ms, self.revision);
        self.change = change;
    }

    /// It went out, and nobody can say what came of it.
    fn is_unsure(&mut self) {
        if let Some(sent) = &mut self.sent {
            sent.is_unsure = true;
        }
    }

    fn release(&mut self) {
        self.held = None;
        self.made = None;
        self.refusals = 0;
        self.tried_in = 0;
    }

    /// Counts one more refusal, and holds the entry when that was the last.
    fn refused(&mut self, why: String) -> Option<Held> {
        self.refusals += 1;
        if self.refusals >= MAX_REFUSALS {
            self.held = Some(Held::GaveUp(why));
        }
        self.held.clone()
    }
}

/// Unique for a content. The time is in it because a queue can be copied: after a backup is restored, two phones
/// go on counting from the same number.
fn key(device: &str, number: u64, made_at_ms: u64, revision: u32) -> String {
    format!("{device}-{number}-{made_at_ms}-{revision}")
}
