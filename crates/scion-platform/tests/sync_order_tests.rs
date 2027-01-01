//! Every order in which a queue of changes can meet a lost network, an answer that never comes, a killed process,
//! another writer, an old refresh, a server that fails or refuses, and a user who corrects, keeps or gives up a change.
//! `sync_tests.rs` tells the single stories; this one leaves none out up to a length, and asks the same six things:
//!
//! 1. The server made no change twice, and none that nobody made.
//! 2. No change is gone without a word: it is on the server, or it was held, dropped or corrected and the app was told.
//! 3. What the screen shows is what the server has, once everything is through.
//! 4. The user's changes to one record reach the server in the order they were made.
//! 5. At no moment does the app go back to an older version of a record than it knew. The end would not show it: the
//!    next refresh repairs it, after the user has seen their change vanish.
//! 6. Nobody is asked about a conflict with their own change.

use std::collections::{BTreeMap, BTreeSet};

use scion_core::Failure;
use scion_platform::storage::sync::{Change, Entry, Held, Replica, Reply, Resolution, Run, Settled, Ticket};
use serde::{Deserialize, Serialize};

/// Puts `mark` on a record. Each mark is made once, so the server's history says what arrived, and when.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Mark {
    record: u8,
    mark: u32,
}

type Marks = BTreeMap<u8, u32>;

impl Change for Mark {
    type State = Marks;
    type Record = u32;

    fn record(&self) -> String {
        self.record.to_string()
    }
    fn apply(&self, state: &mut Marks) {
        state.insert(self.record, self.mark);
    }
    fn adopt(&self, theirs: &u32, state: &mut Marks) {
        state.insert(self.record, *theirs);
    }
    /// One record of each kind, so that each way is walked.
    fn on_conflict(&self, _: &u32) -> Resolution<Self> {
        match self.record {
            0 => Resolution::Send(self.clone()),
            1 => Resolution::Ask,
            _ => Resolution::TakeTheirs,
        }
    }
}

#[derive(Clone, Default)]
struct Server {
    records: BTreeMap<u8, (u32, u32)>,
    answered: BTreeMap<String, u32>,
    /// The marks of our user, as they arrived.
    history: Vec<(u8, u32)>,
}

impl Server {
    fn take(&mut self, entry: &Entry<Mark>) -> Reply<u32> {
        if let Some(version) = self.answered.get(&entry.key) {
            return Reply::Done { version: Some(version.to_string()) };
        }
        let Mark { record, mark } = entry.change;
        let (theirs, version) = self.records.get(&record).copied().unwrap_or_default();
        if version > 0 && entry.based_on != Some(version.to_string()) {
            return Reply::Conflict { theirs, version: Some(version.to_string()) };
        }
        self.records.insert(record, (mark, version + 1));
        self.answered.insert(entry.key.clone(), version + 1);
        self.history.push((record, mark));
        Reply::Done { version: Some((version + 1).to_string()) }
    }

    fn snapshot(&self) -> (Marks, BTreeMap<String, String>) {
        let marks = self.records.iter().map(|(id, (mark, _))| (*id, *mark)).collect();
        let versions = self.records.iter().map(|(id, (_, version))| (id.to_string(), version.to_string())).collect();
        (marks, versions)
    }
}

/// What can happen next.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Event {
    /// The user changes a record. The app saves in the same step.
    Edit(u8),
    /// A change goes out and is answered, and the app saves.
    Sent,
    /// The server makes the change and the answer is lost on the way.
    AnswerLost,
    /// The answer is taken, and the process is killed before the app has saved it.
    KilledBeforeSaving,
    /// There is no connection.
    Offline,
    /// The process is killed.
    Killed,
    /// Somebody else changes a record.
    Other(u8),
    /// A refresh is sent. Its answer is made now, and comes at the next `Refreshed`.
    AskRefresh,
    Refreshed,
    /// The user corrects a change that is on its way, and then its answer comes.
    Corrected,
    /// The user corrects the first change that waits, whatever became of it: also one that was sent and never answered.
    Amended,
    /// The server makes the change and answers that it is broken.
    FailedAfterAll,
    /// The server will not have the change.
    Refused,
    /// The server is broken.
    Failed,
    /// The user keeps the first change that waits for them, or gives it up.
    Keep,
    GiveUp,
}

const EVENTS: [Event; 20] = [
    Event::Edit(0),
    Event::Edit(1),
    Event::Edit(2),
    Event::Sent,
    Event::AnswerLost,
    Event::KilledBeforeSaving,
    Event::Offline,
    Event::Killed,
    Event::Other(0),
    Event::Other(1),
    Event::Other(2),
    Event::AskRefresh,
    Event::Refreshed,
    Event::Corrected,
    Event::Amended,
    Event::Refused,
    Event::Failed,
    Event::FailedAfterAll,
    Event::Keep,
    Event::GiveUp,
];

type Answer = (Ticket, Marks, BTreeMap<String, String>);

#[derive(Clone)]
struct World {
    server: Server,
    app: Replica<Mark>,
    disk: Vec<u8>,
    run: Option<Run>,
    refresh: Option<Answer>,
    marks: u32,
    /// The user's changes and the entry each is in.
    made: Vec<(u32, u64)>,
    /// The ones the app was told are gone.
    told: BTreeSet<u32>,
    /// What happened so far, for the message.
    past: Vec<Event>,
}

impl World {
    fn new() -> Self {
        let app = Replica::new("phone", Marks::new());
        Self {
            server: Server::default(),
            disk: serde_json::to_vec(&app).unwrap(),
            app,
            run: None,
            refresh: None,
            marks: 0,
            made: Vec::new(),
            told: BTreeSet::new(),
            past: Vec::new(),
        }
    }

    fn save(&mut self) {
        self.disk = serde_json::to_vec(&self.app).unwrap();
    }

    /// The version the app has of each record, as it would save them.
    fn versions(&self) -> BTreeMap<String, u32> {
        let saved = serde_json::to_value(&self.app).unwrap();
        let versions = saved["versions"].as_object().expect("the replica saves its versions");
        versions.iter().map(|(record, version)| (record.clone(), version.as_str().unwrap().parse().unwrap())).collect()
    }

    fn kill(&mut self) {
        self.app = serde_json::from_slice(&self.disk).unwrap();
        self.run = None;
        self.refresh = None;
    }

    /// The next change to go out, in the run there is or in a new one.
    fn next(&mut self) -> Option<(Run, Entry<Mark>)> {
        // Saved before it is sent, as the guide says: after a crash only the disk knows that it went out.
        if let Some(run) = self.run
            && let Some(entry) = self.app.next(run)
        {
            self.save();
            return Some((run, entry));
        }
        let run = self.app.begin_run();
        self.run = Some(run);
        let entry = self.app.next(run)?;
        self.save();
        Some((run, entry))
    }

    /// The user puts another mark in the place of the one in entry `number`.
    fn amend(&mut self, number: u64, record: u8, was: u32) {
        self.marks += 1;
        assert!(self.app.amend(number, Mark { mark: self.marks, record }));
        self.made.push((self.marks, number));
        self.told.insert(was);
        self.save();
    }

    /// `false` when it cannot happen here, which ends this order.
    fn step(&mut self, event: Event) -> bool {
        self.past.push(event);
        let known = self.versions();
        let happened = self.happens(event);
        // A killed process knows what was saved.
        if !matches!(event, Event::Killed | Event::KilledBeforeSaving) {
            let now = self.versions();
            for (record, version) in known {
                assert!(now.get(&record) >= Some(&version), "{:?}: record {record} went back from version {version}", self.past);
            }
        }
        happened
    }

    fn happens(&mut self, event: Event) -> bool {
        match event {
            Event::Edit(record) => {
                self.marks += 1;
                let number = self.app.change(Mark { record, mark: self.marks }, 1);
                self.made.push((self.marks, number));
                self.save();
            }
            Event::Other(record) => {
                self.marks += 1;
                let version = self.server.records.get(&record).map_or(0, |(_, version)| *version);
                self.server.records.insert(record, (self.marks, version + 1));
            }
            Event::Sent | Event::KilledBeforeSaving | Event::Corrected => {
                let Some((run, entry)) = self.next() else { return false };
                let answer = self.server.take(&entry);
                if let Reply::Conflict { theirs, .. } = &answer {
                    assert!(!self.made.iter().any(|(mark, _)| mark == theirs), "{:?}: a conflict with their own change {theirs}", self.past);
                }
                if event == Event::Corrected {
                    let now = self.app.entries().find(|other| other.number == entry.number).expect("it waits").change.mark;
                    self.amend(entry.number, entry.change.record, now);
                }
                let settled = self.app.settle(run, &entry, Ok(answer));
                if event == Event::KilledBeforeSaving {
                    self.kill();
                } else {
                    if settled == Settled::Dropped {
                        // The app is told about the entry, and with it about all that the user had put into it.
                        self.told.extend(self.made.iter().filter(|(_, number)| *number == entry.number).map(|(mark, _)| *mark));
                    }
                    self.save();
                }
            }
            Event::Refused => {
                let Some((run, entry)) = self.next() else { return false };
                // One that arrived before is answered as it was then.
                if self.server.answered.contains_key(&entry.key) {
                    return false;
                }
                let now = self.app.entries().find(|other| other.number == entry.number).map(|other| other.key.clone());
                let settled = self.app.settle(run, &entry, Ok(Reply::Refused("no".into())));
                // What was refused may be what the user has corrected since: then the correction goes out next.
                let expected = if now.as_ref() == Some(&entry.key) { Settled::Held(Held::Refused("no".into())) } else { Settled::Corrected };
                assert_eq!(settled, expected);
                self.save();
            }
            Event::Keep => {
                let Some(number) = self.app.held().next().map(|entry| entry.number) else { return false };
                assert!(self.app.retry(number));
                self.save();
            }
            Event::GiveUp => {
                let Some((number, mark)) = self.app.held().next().map(|entry| (entry.number, entry.change.mark)) else {
                    return false;
                };
                assert!(self.app.discard(number));
                self.told.insert(mark);
                self.save();
            }
            Event::Amended => {
                let first = self.app.entries().next().map(|entry| (entry.number, entry.change.clone()));
                let Some((number, change)) = first else { return false };
                self.amend(number, change.record, change.mark);
            }
            Event::AnswerLost | Event::Offline | Event::Failed | Event::FailedAfterAll => {
                let Some((run, entry)) = self.next() else { return false };
                let failure = match event {
                    Event::Offline => Failure::Blocked("offline".into()),
                    Event::Failed => Failure::Failed("500".into()),
                    Event::FailedAfterAll => {
                        let _made = self.server.take(&entry);
                        Failure::Failed("500".into())
                    }
                    _ => {
                        let _lost = self.server.take(&entry);
                        Failure::Inconclusive("no answer".into())
                    }
                };
                let settled = self.app.settle(run, &entry, Err(failure));
                assert!(matches!(settled, Settled::Waiting(_)), "{settled:?}");
                self.save();
            }
            Event::Killed => self.kill(),
            Event::AskRefresh => {
                let (marks, versions) = self.server.snapshot();
                self.refresh = Some((self.app.ask(), marks, versions));
            }
            Event::Refreshed => {
                let Some((ticket, marks, versions)) = self.refresh.take() else { return false };
                if self.app.refresh(ticket, marks, versions) {
                    self.save();
                }
            }
        }
        true
    }

    /// The network is good from here on. Sends what waits, refreshes, and asks the four things.
    fn check(mut self, order: &[Event]) {
        for _ in 0..40 {
            if self.app.waiting() == 0 {
                break;
            }
            // The user keeps what waits for them.
            while self.step(Event::Keep) {}
            assert!(self.step(Event::Sent), "{order:?}: {} changes wait and none goes out", self.app.waiting());
        }
        assert_eq!(self.app.waiting(), 0, "{order:?}: the queue does not empty");

        let arrived: BTreeSet<u32> = self.server.history.iter().map(|(_, mark)| *mark).collect();
        assert_eq!(arrived.len(), self.server.history.len(), "{order:?}: a change was made twice");
        for (mark, _) in &self.made {
            assert!(arrived.contains(mark) || self.told.contains(mark), "{order:?}: change {mark} is gone without a word");
        }
        for record in [0, 1, 2] {
            let entry_of = |mark: &u32| self.made.iter().find(|(made, _)| made == mark).map(|(_, number)| *number);
            let of_record = self.server.history.iter().filter(|(r, _)| *r == record);
            let entries: Vec<_> = of_record.map(|(_, mark)| entry_of(mark).expect("nobody made it")).collect();
            assert!(entries.is_sorted(), "{order:?}: record {record} got its changes out of order: {entries:?}");
        }
        assert!(self.step(Event::AskRefresh) && self.step(Event::Refreshed));
        assert_eq!(self.app.view(), self.server.snapshot().0, "{order:?}: the screen does not show what the server has");
    }
}

fn walk(world: &World, order: &mut Vec<Event>, left: usize, count: &mut u32) {
    world.clone().check(order);
    *count += 1;
    if left == 0 {
        return;
    }
    for event in EVENTS {
        let mut next = world.clone();
        if next.step(event) {
            order.push(event);
            walk(&next, order, left - 1, count);
            order.pop();
        }
    }
}

#[test]
fn no_order_of_events_loses_or_repeats_a_change() {
    let mut count = 0;
    walk(&World::new(), &mut Vec::new(), 4, &mut count);
    assert!(count > 20_000, "only {count} orders were walked");
}

/// One step longer, and about ten times as many orders. The gate runs it. **Run it yourself after a change of `sync.rs`**:
/// `cargo test -p scion-platform --test sync_order_tests -- --ignored`.
#[test]
#[ignore = "takes a minute or more; the gate runs it by name"]
fn no_longer_order_of_events_loses_or_repeats_a_change() {
    let mut count = 0;
    walk(&World::new(), &mut Vec::new(), 5, &mut count);
    eprintln!("{count} orders");
    assert!(count > 200_000, "only {count} orders were walked");
}
