//! Background tasks: registered once, finished once. The registry is one per process, so this is one test.

use std::sync::{Arc, Mutex};

use scion_core::LaunchReason;
use scion_core::background::{self, BackgroundError, BackgroundTask, Expiry, Said, TaskKind};

/// Runs `id` as a host does and returns what it was told, once per time it was told.
fn run(id: &str) -> Vec<bool> {
    let told = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&told);
    background::run(id, |_| {}, move |ok| log.lock().unwrap().push(ok));
    told.lock().unwrap().clone()
}

#[test]
fn a_task_is_registered_once_before_the_launch_and_finished_exactly_once() {
    let held: Arc<Mutex<Option<BackgroundTask>>> = Arc::default();
    let keep = Arc::clone(&held);

    assert_eq!(background::handle("good", TaskKind::Refresh, |task| task.finish(true)), Ok(()));
    assert_eq!(background::handle("good", TaskKind::Refresh, |_| {}), Err(BackgroundError::Duplicate));
    background::handle("early", TaskKind::Refresh, drop).unwrap();
    background::handle("long", TaskKind::Processing, move |task| *keep.lock().unwrap() = Some(task)).unwrap();
    background::handle("panics", TaskKind::Processing, |_task| panic!("a bug in the app")).unwrap();

    // What a build without a scheduler says, instead of a promise nobody keeps.
    assert_eq!(background::request("good", 60), Err(BackgroundError::Unsupported));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&asked);
    background::install_scheduler(move |id, kind, after| {
        log.lock().unwrap().push((id.to_owned(), kind, after));
        if kind == TaskKind::Processing { Err("not permitted".into()) } else { Ok(()) }
    });
    assert_eq!(background::request("good", 60), Ok(()));
    assert_eq!(background::request("long", 0), Err(BackgroundError::Refused("not permitted".into())));
    assert_eq!(background::request("unknown", 60), Err(BackgroundError::NoHandler));
    assert_eq!(asked.lock().unwrap().len(), 2, "an unknown task never reaches the system");

    let ids: Vec<String> = background::seal().into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids, ["good", "early", "long", "panics"]);
    assert_eq!(background::seal(), [], "iOS ends an app that registers a task twice");
    assert_eq!(background::handle("late", TaskKind::Refresh, |_| {}), Err(BackgroundError::TooLate));

    assert_eq!(run("good"), [true]);
    assert_eq!(run("early"), [false], "a handler that returns early has not done the work");
    assert_eq!(run("unknown"), [false]);
    let panicked = std::panic::catch_unwind(|| run("panics"));
    assert!(panicked.is_err());

    // A long task whose time runs out while it works.
    let told = Arc::new(Mutex::new(Vec::new()));
    let (log, mut expiry) = (Arc::clone(&told), None::<Expiry>);
    background::run("long", |e| expiry = Some(e), move |ok| log.lock().unwrap().push(ok));
    let task = held.lock().unwrap().take().expect("still running");
    assert_eq!(task.reason(), &LaunchReason::BackgroundTask { identifier: "long".into() });
    assert!(!task.is_expired());
    assert!(told.lock().unwrap().is_empty());
    expiry.expect("given before the handler ran").expire();
    assert!(task.is_expired());
    task.finish(true);
    assert_eq!(*told.lock().unwrap(), [false], "the late answer is not sent");
}

/// Work that goes on after the user left says how far it is, ends once, and hears that its time is up. It shares the
/// registry with the test above, and no part of it that the other one reads.
#[test]
fn work_that_carries_on_reports_and_ends_once() {
    assert_eq!(background::carry_on("export", "Exporting", "", |_| {}), Err(BackgroundError::Unsupported));
    let said = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&said);
    background::install_carrier(move |work| {
        if work.identifier == "refused" {
            return Err("not permitted".into());
        }
        let (tell, end) = (Arc::clone(&log), Arc::clone(&log));
        tell.lock().unwrap().push(format!("{} {} {}", work.identifier, work.title, work.subtitle));
        let expiry = Arc::new(Mutex::new(None::<Expiry>));
        let (keep, stop) = (Arc::clone(&expiry), Arc::clone(&expiry));
        work.run(
            move |what| {
                tell.lock().unwrap().push(format!("{what:?}"));
                // The user stops it at the second step.
                if matches!(what, Said::Progress { done: 2, .. }) {
                    stop.lock().unwrap().take().unwrap().expire();
                }
            },
            move |given| *keep.lock().unwrap() = Some(given),
            move |ok| end.lock().unwrap().push(format!("ended {ok}")),
        );
        Ok(())
    });
    let steps = |task: BackgroundTask| {
        task.describe("Exporting", "January");
        for step in 1..=3 {
            if task.is_expired() {
                return;
            }
            task.progress(step, 3);
        }
        task.finish(true);
    };
    assert_eq!(background::carry_on("export", "Exporting", "2026", steps), Ok(()));
    assert_eq!(
        *said.lock().unwrap(),
        [
            "export Exporting 2026",
            "Words { title: \"Exporting\", subtitle: \"January\" }",
            "Progress { done: 1, total: 3 }",
            "Progress { done: 2, total: 3 }",
            "ended false",
        ]
    );
    let never = background::carry_on("refused", "", "", |_| panic!("it was refused"));
    assert_eq!(never, Err(BackgroundError::Refused("not permitted".into())));
}
