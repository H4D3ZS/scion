//! The queue of changes that wait for a server, with the faults that lose data: a crash in the middle, an
//! answer that never comes, somebody else's change, and an entry nobody can read.

use std::collections::BTreeMap;

use scion_core::Failure;
use scion_platform::storage::sync::{Change, Entry, Held, MAX_REFUSALS, Replica, Reply, Resolution, Settled};
use scion_platform::storage::{Loaded, SaveFile, kv_at};
use serde::{Deserialize, Serialize};

const NOW: u64 = 1_767_000_000_000;

/// A row of a ledger.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Row {
    amount: i64,
    note: String,
}

fn row(amount: i64, note: &str) -> Row {
    Row { amount, note: note.into() }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Edit {
    Amount { id: u32, amount: i64 },
    Note { id: u32, note: String },
    /// A suggestion of the app's, which gives way.
    AutoNote { id: u32, note: String },
}

impl Edit {
    fn id(&self) -> u32 {
        match self {
            Self::Amount { id, .. } | Self::Note { id, .. } | Self::AutoNote { id, .. } => *id,
        }
    }
}

impl Change for Edit {
    type State = BTreeMap<u32, Row>;
    type Record = Row;

    fn record(&self) -> String {
        format!("row/{}", self.id())
    }

    fn apply(&self, rows: &mut Self::State) {
        let row = rows.entry(self.id()).or_insert_with(|| row(0, ""));
        match self {
            Self::Amount { amount, .. } => row.amount = *amount,
            Self::Note { note, .. } | Self::AutoNote { note, .. } => row.note.clone_from(note),
        }
    }

    fn adopt(&self, theirs: &Row, rows: &mut Self::State) {
        rows.insert(self.id(), theirs.clone());
    }

    fn on_conflict(&self, _theirs: &Row) -> Resolution<Self> {
        match self {
            // Money is never merged by a program.
            Self::Amount { .. } => Resolution::Ask,
            Self::Note { .. } => Resolution::Send(self.clone()),
            Self::AutoNote { .. } => Resolution::TakeTheirs,
        }
    }
}

/// A server that versions its rows and remembers the keys it has seen.
#[derive(Default)]
struct Server {
    rows: BTreeMap<u32, (Row, u32)>,
    answered: BTreeMap<String, u32>,
    applied: u32,
}

impl Server {
    fn put(&mut self, id: u32, value: Row) {
        let version = self.rows.get(&id).map_or(1, |(_, version)| version + 1);
        self.rows.insert(id, (value, version));
    }

    fn take(&mut self, entry: &Entry<Edit>) -> Result<Reply<Row>, Failure> {
        if let Some(version) = self.answered.get(&entry.key) {
            return Ok(Reply::Done { version: Some(version.to_string()) });
        }
        let id = entry.change.id();
        let now = self.rows.get(&id).map(|(_, version)| version.to_string());
        if now != entry.based_on
            && let Some((theirs, _)) = self.rows.get(&id)
        {
            return Ok(Reply::Conflict { theirs: theirs.clone(), version: now });
        }
        let mut rows: BTreeMap<u32, Row> = self.rows.iter().map(|(id, (row, _))| (*id, row.clone())).collect();
        entry.change.apply(&mut rows);
        self.applied += 1;
        self.put(id, rows[&id].clone());
        let version = self.rows[&id].1;
        self.answered.insert(entry.key.clone(), version);
        Ok(Reply::Done { version: Some(version.to_string()) })
    }

    fn state(&self) -> (BTreeMap<u32, Row>, BTreeMap<String, String>) {
        let rows = self.rows.iter().map(|(id, (row, _))| (*id, row.clone())).collect();
        let versions = self.rows.iter().map(|(id, (_, version))| (format!("row/{id}"), version.to_string())).collect();
        (rows, versions)
    }
}

/// A server with one row, and a replica that has seen it.
fn pair() -> (Server, Replica<Edit>) {
    let mut server = Server::default();
    server.put(1, row(100, "rent"));
    let mut replica = Replica::new("phone", BTreeMap::new());
    refresh(&server, &mut replica);
    (server, replica)
}

fn refresh(server: &Server, replica: &mut Replica<Edit>) {
    let ticket = replica.ask();
    let (rows, versions) = server.state();
    assert!(replica.refresh(ticket, rows, versions));
}

/// One pass over the queue.
fn sync(server: &mut Server, replica: &mut Replica<Edit>) -> Vec<Settled> {
    let run = replica.begin_run();
    let mut settled = Vec::new();
    while let Some(entry) = replica.next(run) {
        assert!(settled.len() < 50, "the run does not end");
        let answer = server.take(&entry);
        settled.push(replica.settle(run, &entry, answer));
    }
    settled
}

fn entry(replica: &Replica<Edit>, number: u64) -> Entry<Edit> {
    replica.entries().find(|entry| entry.number == number).expect("it waits").clone()
}

/// What is left after the process was killed.
fn killed(replica: Replica<Edit>) -> Replica<Edit> {
    serde_json::from_slice(&serde_json::to_vec(&replica).unwrap()).unwrap()
}

#[test]
fn a_change_is_shown_at_once_and_survives_a_refresh() {
    let (mut server, mut replica) = pair();
    replica.change(Edit::Amount { id: 1, amount: 250 }, NOW);
    assert_eq!(replica.view()[&1].amount, 250);

    server.put(2, row(5, "coffee"));
    refresh(&server, &mut replica);
    assert_eq!(replica.view()[&1].amount, 250, "the refresh took away what was typed");
    assert_eq!(replica.view()[&2].note, "coffee");

    assert_eq!(sync(&mut server, &mut replica), [Settled::Synced]);
    assert_eq!((replica.waiting(), server.rows[&1].0.amount, replica.view()[&1].amount), (0, 250, 250));
}

#[test]
fn a_sync_that_dies_in_the_middle_makes_every_change_once() {
    let (mut server, mut replica) = pair();
    for (id, amount) in [(1, 10), (2, 20), (3, 30)] {
        replica.change(Edit::Amount { id, amount }, NOW);
    }
    let run = replica.begin_run();
    let first = replica.next(run).unwrap();
    let answer = server.take(&first);
    replica.settle(run, &first, answer);
    // The second reaches the server. Its answer does not reach us, and the app is gone.
    let second = replica.next(run).unwrap();
    server.take(&second).unwrap();
    let mut replica = killed(replica);

    assert_eq!(replica.waiting(), 2);
    assert_eq!(replica.view()[&2].amount, 20, "still shown");
    assert_eq!(sync(&mut server, &mut replica), [Settled::Synced, Settled::Synced]);
    assert_eq!(server.applied, 3, "a change was made twice");
    assert_eq!(server.state().0, replica.view());
}

#[test]
fn two_changes_to_one_record_go_out_in_order_and_do_not_conflict_with_each_other() {
    let (mut server, mut replica) = pair();
    replica.change(Edit::Amount { id: 1, amount: 7 }, NOW);
    replica.change(Edit::Note { id: 1, note: "seven".into() }, NOW);
    assert_eq!(sync(&mut server, &mut replica), [Settled::Synced, Settled::Synced]);
    assert_eq!(server.rows[&1].0, row(7, "seven"));
}

#[test]
fn each_type_of_change_meets_a_conflict_in_its_own_way() {
    let (mut server, mut replica) = pair();
    replica.change(Edit::Note { id: 1, note: "mine".into() }, NOW);
    server.put(1, row(100, "theirs"));
    assert_eq!(sync(&mut server, &mut replica), [Settled::Resolved, Settled::Synced]);
    assert_eq!(server.rows[&1].0.note, "mine");

    replica.change(Edit::AutoNote { id: 1, note: "a guess".into() }, NOW);
    server.put(1, row(100, "typed"));
    assert_eq!(sync(&mut server, &mut replica), [Settled::Dropped]);
    assert_eq!((replica.waiting(), replica.view()[&1].note.as_str()), (0, "typed"), "theirs is shown without a refresh");

    let number = replica.change(Edit::Amount { id: 1, amount: 1 }, NOW);
    server.put(1, row(999, "typed"));
    assert_eq!(sync(&mut server, &mut replica), [Settled::Held(Held::Conflict)]);
    assert_eq!(server.rows[&1].0.amount, 999, "nothing was written over");
    assert_eq!(replica.held().count(), 1);
    assert!(sync(&mut server, &mut killed(replica.clone())).is_empty(), "the question is asked again after a restart");

    assert!(replica.retry(number));
    assert_eq!(sync(&mut server, &mut replica), [Settled::Synced]);
    assert_eq!(server.rows[&1].0.amount, 1);
}

#[test]
fn resolving_one_conflict_does_not_decide_the_next() {
    let (mut server, mut replica) = pair();
    replica.change(Edit::Note { id: 1, note: "mine".into() }, NOW);
    replica.change(Edit::Amount { id: 1, amount: 1 }, NOW);
    server.put(1, row(999, "theirs"));
    let settled = sync(&mut server, &mut replica);
    assert_eq!(settled, [Settled::Resolved, Settled::Synced, Settled::Held(Held::Conflict)]);
    assert_eq!(server.rows[&1].0, row(999, "mine"), "their amount was written over and nobody was asked");
}

#[test]
fn an_entry_that_cannot_be_read_is_kept_and_holds_back_only_its_record() {
    let (mut server, mut replica) = pair();
    replica.change(Edit::Amount { id: 1, amount: 10 }, NOW);
    replica.change(Edit::Amount { id: 2, amount: 20 }, NOW);
    replica.change(Edit::Note { id: 1, note: "after".into() }, NOW);
    // As a later version of the app would have written it.
    let mut saved = serde_json::to_value(&replica).unwrap();
    saved["queue"][0]["change"] = serde_json::json!({ "Split": { "id": 1, "parts": [4, 6] } });
    let before = saved["queue"][0].clone();
    let mut replica: Replica<Edit> = serde_json::from_value(saved).unwrap();

    assert_eq!(sync(&mut server, &mut replica), [Settled::Synced], "row 2 has nothing to do with it");
    assert_eq!(server.rows[&1].0, row(100, "rent"), "a later change went out before the one it was made after");
    assert_eq!(replica.waiting(), 2);

    let mut replica = killed(replica);
    assert_eq!(replica.damaged().collect::<Vec<_>>(), [&before], "it is not what it was");
    assert_eq!(replica.take_damaged(), [before]);
    assert_eq!(sync(&mut server, &mut replica), [Settled::Synced]);
}

#[test]
fn no_network_stops_the_run_and_costs_nothing() {
    let (mut server, mut replica) = pair();
    replica.change(Edit::Amount { id: 1, amount: 10 }, NOW);
    replica.change(Edit::Amount { id: 2, amount: 20 }, NOW);
    let failures = [
        Failure::NotExecuted("offline".into()),
        Failure::Blocked("sign in".into()),
        Failure::Inconclusive("no answer".into()),
    ];
    for failure in failures.iter().cycle().take(10 * MAX_REFUSALS as usize) {
        let run = replica.begin_run();
        let entry = replica.next(run).unwrap();
        assert_eq!(replica.settle(run, &entry, Err(failure.clone())), Settled::Waiting(failure.clone()));
        assert!(replica.next(run).is_none(), "{failure:?} is no different for the next one");
    }
    assert_eq!(sync(&mut server, &mut replica).len(), 2, "a week without a network lost a change");
}

#[test]
fn one_that_never_gets_through_does_not_stop_the_others() {
    let (_, mut replica) = pair();
    let bad = replica.change(Edit::Amount { id: 1, amount: 10 }, NOW);
    let good = replica.change(Edit::Amount { id: 2, amount: 20 }, NOW);

    let run = replica.begin_run();
    assert_eq!(replica.next(run).unwrap().number, bad);
    replica.settle(run, &entry(&replica, bad), Err(Failure::Inconclusive("no answer".into())));
    let run = replica.begin_run();
    assert_eq!(replica.next(run).unwrap().number, good, "the one without an answer goes first every time");

    replica.settle(run, &entry(&replica, good), Ok(Reply::Done { version: None }));
    for _ in 1..MAX_REFUSALS {
        let run = replica.begin_run();
        assert!(matches!(replica.settle(run, &entry(&replica, bad), Err(Failure::Failed("500".into()))), Settled::Waiting(_)));
        assert!(replica.next(run).is_none(), "it is tried once in a run");
    }
    let run = replica.begin_run();
    let settled = replica.settle(run, &entry(&replica, bad), Err(Failure::Failed("500".into())));
    assert_eq!(settled, Settled::Held(Held::GaveUp("500".into())));
    assert!(replica.discard(bad));
    assert_eq!((replica.waiting(), replica.view()[&1].amount), (0, 100), "what the server has is back");
}

#[test]
fn an_old_refresh_does_not_undo_a_new_one_or_a_change() {
    let (mut server, mut replica) = pair();
    let (early, late) = (replica.ask(), replica.ask());
    let (old, old_versions) = server.state();
    server.put(1, row(200, "rent"));
    let (new, new_versions) = server.state();
    assert!(replica.refresh(late, new, new_versions));
    assert!(!replica.refresh(early, old.clone(), old_versions.clone()));
    assert_eq!(replica.view()[&1].amount, 200);

    let before_the_change = replica.ask();
    replica.change(Edit::Amount { id: 1, amount: 300 }, NOW);
    sync(&mut server, &mut replica);
    assert!(!replica.refresh(before_the_change, old, old_versions));
    assert_eq!(replica.view()[&1].amount, 300, "sent, confirmed, and gone from the screen");
}

#[test]
fn another_content_has_another_key_and_a_restored_queue_does_too() {
    let (_, mut replica) = pair();
    let number = replica.change(Edit::Amount { id: 1, amount: 1 }, NOW);
    let key = |replica: &Replica<Edit>| replica.entries().last().unwrap().key.clone();
    let first = key(&replica);
    assert_eq!(key(&killed(replica.clone())), first, "the same content after a crash");
    assert!(replica.amend(number, Edit::Amount { id: 1, amount: 2 }));
    assert_ne!(key(&replica), first);

    // Restored on a new phone, while the old one is still in use.
    let mut restored = killed(replica.clone());
    replica.change(Edit::Amount { id: 1, amount: 3 }, NOW + 1);
    restored.change(Edit::Amount { id: 1, amount: 4 }, NOW + 2);
    assert_ne!(key(&replica), key(&restored), "the server would take one phone's change for the other's");
}

#[test]
fn the_queue_is_in_the_document_it_belongs_to() {
    #[derive(Serialize, Deserialize)]
    struct Ledger {
        owner: String,
        rows: Replica<Edit>,
    }
    let dir = std::env::temp_dir().join(format!("scion-a9-sync-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let open = || SaveFile::new(&dir, "ledger", "ledger.version", 1);
    let (_, mut rows) = pair();
    rows.change(Edit::Amount { id: 1, amount: 42 }, NOW);
    open().save(&Ledger { owner: "Ada".into(), rows }).unwrap();

    let Loaded::Found(ledger) = open().load::<Ledger>() else { panic!("the ledger is gone") };
    assert_eq!((ledger.owner.as_str(), ledger.rows.waiting(), ledger.rows.view()[&1].amount), ("Ada", 1, 42));
    assert!(kv_at(&dir).contains("ledger").unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 20 is on its way, the user corrects it to 99, and the answer for 20 comes.
#[test]
fn an_answer_to_what_was_corrected_since_does_not_take_the_correction_along() {
    let (mut server, mut replica) = pair();
    let number = replica.change(Edit::Amount { id: 1, amount: 20 }, NOW);
    let run = replica.begin_run();
    let sent = replica.next(run).unwrap();
    let answer = server.take(&sent);
    assert!(replica.amend(number, Edit::Amount { id: 1, amount: 99 }));
    assert_eq!(replica.settle(run, &sent, answer), Settled::Corrected);
    assert_eq!((replica.waiting(), replica.view()[&1].amount), (1, 99));

    // It goes out on top of the 20, in the same run and without a question about our own change.
    let entry = replica.next(run).expect("the correction");
    assert_eq!(entry.based_on.as_deref(), Some("2"));
    let answer = server.take(&entry);
    assert_eq!(replica.settle(run, &entry, answer), Settled::Synced);
    assert_eq!((server.rows[&1].0.amount, replica.waiting()), (99, 0));

    // What the server refused is not what the user wants any more.
    let number = replica.change(Edit::Amount { id: 1, amount: -1 }, NOW);
    let run = replica.begin_run();
    let sent = replica.next(run).unwrap();
    assert!(replica.amend(number, Edit::Amount { id: 1, amount: 5 }));
    assert_eq!(replica.settle(run, &sent, Ok(Reply::Refused("less than nothing".into()))), Settled::Corrected);
    assert_eq!(replica.held().count(), 0);
}

#[test]
fn nobody_is_asked_about_their_own_change() {
    let (mut server, mut replica) = pair();
    let first = replica.change(Edit::Amount { id: 1, amount: 20 }, NOW);
    replica.change(Edit::Amount { id: 1, amount: 30 }, NOW);
    server.put(1, row(77, "rent"));
    assert_eq!(sync(&mut server, &mut replica), [Settled::Held(Held::Conflict)]);
    assert!(replica.retry(first), "mine");
    assert_eq!(sync(&mut server, &mut replica), [Settled::Synced, Settled::Synced]);
    assert_eq!(server.rows[&1].0.amount, 30);

    // The other change is about something else. Whoever kept their note was not asked about the amount.
    let note = |replica: &mut Replica<Edit>| replica.change(Edit::Amount { id: 1, amount: 1 }, NOW);
    let first = note(&mut replica);
    replica.change(Edit::AutoNote { id: 1, note: "a guess".into() }, NOW);
    server.put(1, row(500, "typed by hand"));
    assert_eq!(sync(&mut server, &mut replica), [Settled::Held(Held::Conflict)]);
    assert!(replica.retry(first));
    assert_eq!(sync(&mut server, &mut replica), [Settled::Synced, Settled::Dropped]);
    assert_eq!(server.rows[&1].0, row(1, "typed by hand"));
}

/// The change arrived and its answer was lost. Another phone wrote 77 since, and a refresh showed it.
#[test]
fn a_repeated_answer_does_not_take_the_screen_back() {
    let (mut server, mut replica) = pair();
    replica.change(Edit::Amount { id: 1, amount: 20 }, NOW);
    let run = replica.begin_run();
    let sent = replica.next(run).unwrap();
    server.take(&sent).unwrap();
    replica.settle(run, &sent, Err(Failure::Inconclusive("lost".into())));
    server.put(1, row(77, "rent"));
    refresh(&server, &mut replica);
    assert_eq!(sync(&mut server, &mut replica), [Settled::Synced]);
    assert_eq!((replica.waiting(), replica.view()[&1].amount), (0, 77), "20 is older than what the refresh brought");
}

/// A server of payments gives no versions. 20 was paid and the answer was lost; the user makes it 25.
#[test]
fn a_payment_that_was_made_is_not_made_again_for_a_correction() {
    let mut replica = Replica::<Edit>::new("phone", BTreeMap::new());
    let mut paid = BTreeMap::<String, i64>::new();
    let mut pay = |entry: &Entry<Edit>| {
        let Edit::Amount { amount, .. } = entry.change else { panic!("no payment") };
        paid.entry(entry.key.clone()).or_insert(amount);
        Ok(Reply::Done { version: None })
    };
    let amount = |amount| Edit::Amount { id: 9, amount };
    let number = replica.change(amount(20), NOW);
    let run = replica.begin_run();
    let sent = replica.next(run).unwrap();
    let _lost = pay(&sent);
    replica.settle(run, &sent, Err(Failure::Inconclusive("no answer".into())));
    assert!(replica.amend(number, amount(25)));

    // It goes out once more as it was, with the key that the server knows, and the correction waits for the user.
    let run = replica.begin_run();
    let again = replica.next(run).unwrap();
    assert_eq!((&again.key, &again.change), (&sent.key, &amount(20)));
    let answer = pay(&again);
    assert_eq!(replica.settle(run, &again, answer), Settled::Held(Held::Made));
    assert!(replica.next(run).is_none());
    let held = replica.held().next().expect("it waits for the user").clone();
    assert_eq!((held.held, held.made, held.change), (Some(Held::Made), Some(amount(20)), amount(25)), "both halves can be said");

    // Only the user can say that it is to be paid on top.
    assert!(replica.retry(number));
    let run = replica.begin_run();
    let on_top = replica.next(run).unwrap();
    assert!(on_top.made.is_none() && on_top.key != sent.key);
    let answer = pay(&on_top);
    assert_eq!(replica.settle(run, &on_top, answer), Settled::Synced);
    assert_eq!(paid.into_values().sum::<i64>(), 45);
}

/// The app is ended after it has sent, and before it has an answer. What it saved before it sent says so.
#[test]
fn a_change_that_went_out_before_a_crash_is_known_to_have_gone_out() {
    let (mut server, mut replica) = pair();
    let number = replica.change(Edit::Amount { id: 1, amount: 20 }, NOW);
    let run = replica.begin_run();
    let sent = replica.next(run).unwrap();
    let mut replica = killed(replica);
    let _lost = server.take(&sent);
    assert!(replica.amend(number, Edit::Amount { id: 1, amount: 99 }));
    assert_eq!(sync(&mut server, &mut replica), [Settled::Corrected, Settled::Synced]);
    assert_eq!(server.rows[&1].0.amount, 99);
}

#[test]
fn a_correction_may_be_about_another_record() {
    let (mut server, mut replica) = pair();
    server.put(2, row(5, "food"));
    server.put(2, row(6, "food"));
    refresh(&server, &mut replica);
    let number = replica.change(Edit::Amount { id: 1, amount: 20 }, NOW);
    assert!(replica.amend(number, Edit::Amount { id: 2, amount: 20 }));
    assert_eq!(sync(&mut server, &mut replica), [Settled::Synced]);
    assert_eq!((server.rows[&1].0.amount, server.rows[&2].0.amount), (100, 20));
}
