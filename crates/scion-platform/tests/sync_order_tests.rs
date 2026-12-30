//! Every order in which a queue of changes can meet a lost network, an answer that never comes, a killed process,
//! another writer and an old refresh. `sync_tests.rs` tells the single stories; this one leaves none out up to a
//! length, and asks the same five things:
//!
//! 1. The server made no change twice, and none that nobody made.
//! 2. No change is gone without a word: it is on the server, or it was held or dropped and the app was told.
//! 3. What the screen shows is what the server has, once everything is through.
//! 4. The user's changes to one record reach the server in the order they were made.
//! 5. At no moment does the app go back to an older version of a record than it knew. The end would not show it: the
//!    next refresh repairs it, after the user has seen their change vanish.

use std::collections::{BTreeMap, BTreeSet};

use scion_core::Failure;
use scion_platform::storage::sync::{Change, Entry, Replica, Reply, Resolution, Run, Settled, Ticket};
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
    /// One record of each kind, so that both ways are walked.
    fn on_conflict(&self, _: &u32) -> Resolution<Self> {
        if self.record == 0 { Resolution::Send(self.clone()) } else { Resolution::TakeTheirs }
    }
}

#[derive(Clone, Default)]
struct Server {
    records: BTreeMap<u8, (u32, u32)>,
    answered: BTreeMap<String, u32>,
    /// The marks of our user, as they were made.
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
    /// Somebody else changes record 0 or 1.
    Other(u8),
    /// A refresh is sent. Its answer is made now, and comes at the next `Refreshed`.
    AskRefresh,
    Refreshed,
}

const EVENTS: [Event; 11] = [
    Event::Edit(0),
    Event::Edit(1),
    Event::Sent,
    Event::AnswerLost,
    Event::KilledBeforeSaving,
    Event::Offline,
    Event::Killed,
    Event::Other(0),
    Event::Other(1),
    Event::AskRefresh,
    Event::Refreshed,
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
    /// The user's changes, in the order they were made.
    made: Vec<(u8, u32)>,
    /// The ones the app was told are gone.
    told: BTreeSet<u32>,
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
        if let Some(run) = self.run
            && let Some(entry) = self.app.next(run)
        {
            return Some((run, entry));
        }
        let run = self.app.begin_run();
        self.run = Some(run);
        Some((run, self.app.next(run)?))
    }

    /// `false` when it cannot happen here, which ends this order.
    fn step(&mut self, event: Event) -> bool {
        match event {
            Event::Edit(record) => {
                self.marks += 1;
                self.made.push((record, self.marks));
                self.app.change(Mark { record, mark: self.marks }, 1);
                self.save();
            }
            Event::Other(record) => {
                self.marks += 1;
                let version = self.server.records.get(&record).map_or(0, |(_, version)| *version);
                self.server.records.insert(record, (self.marks, version + 1));
            }
            Event::Sent | Event::KilledBeforeSaving => {
                let Some((run, entry)) = self.next() else { return false };
                let answer = self.server.take(&entry);
                let settled = self.app.settle(run, entry.number, Ok(answer));
                if event == Event::KilledBeforeSaving {
                    self.kill();
                } else {
                    if settled == Settled::Dropped {
                        self.told.insert(entry.change.mark);
                    }
                    self.save();
                }
            }
            Event::AnswerLost | Event::Offline => {
                let Some((run, entry)) = self.next() else { return false };
                let failure = if event == Event::Offline {
                    Failure::Blocked("offline".into())
                } else {
                    let _lost = self.server.take(&entry);
                    Failure::Inconclusive("no answer".into())
                };
                let settled = self.app.settle(run, entry.number, Err(failure));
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
                let known = self.versions();
                if self.app.refresh(ticket, marks, versions) {
                    let now = self.versions();
                    for (record, version) in known {
                        assert!(now.get(&record) >= Some(&version), "record {record} went back from version {version}");
                    }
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
            assert!(self.step(Event::Sent), "{order:?}: {} changes wait and none goes out", self.app.waiting());
        }
        assert_eq!(self.app.waiting(), 0, "{order:?}: the queue does not empty");

        let arrived: BTreeSet<u32> = self.server.history.iter().map(|(_, mark)| *mark).collect();
        assert_eq!(arrived.len(), self.server.history.len(), "{order:?}: a change was made twice");
        for (_, mark) in &self.made {
            assert!(arrived.contains(mark) || self.told.contains(mark), "{order:?}: change {mark} is gone without a word");
        }
        for record in [0, 1] {
            let marks: Vec<u32> = self.server.history.iter().filter(|(r, _)| *r == record).map(|(_, m)| *m).collect();
            assert!(marks.is_sorted(), "{order:?}: record {record} got its changes out of order: {marks:?}");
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
    walk(&World::new(), &mut Vec::new(), 5, &mut count);
    assert!(count > 20_000, "only {count} orders were walked");
}

/// Two steps longer: 40 times as many orders, for the gate and for whoever changes `sync.rs`.
#[test]
#[ignore = "takes a minute or more"]
fn no_longer_order_of_events_loses_or_repeats_a_change() {
    let mut count = 0;
    walk(&World::new(), &mut Vec::new(), 7, &mut count);
    eprintln!("{count} orders");
}
