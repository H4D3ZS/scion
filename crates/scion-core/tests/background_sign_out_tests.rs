//! Mia exports her orders and signs out. The registry is one per process, so this is one test in a file of its own.

use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use scion_core::background;
use scion_core::signed_out;

type Later = Box<dyn FnOnce() + Send>;

#[test]
fn a_sign_out_stops_what_carries_on_also_before_it_has_begun() {
    let ends = Arc::new(Mutex::new(Vec::new()));
    let later: Arc<Mutex<Option<Later>>> = Arc::default();
    let (told, keep) = (Arc::clone(&ends), Arc::clone(&later));
    let (returns, has_returned) = mpsc::channel();
    background::install_carrier(move |work| {
        let (told, name) = (Arc::clone(&told), work.identifier.clone());
        let is_later = name == "later";
        let (returns, moves) = (returns.clone(), name == "moved");
        let run: Later = Box::new(move || work.run(|_| {}, drop, move |ok| told.lock().unwrap().push(format!("{name} {ok}"))));
        if is_later {
            *keep.lock().unwrap() = Some(run);
        } else {
            std::thread::spawn(move || {
                run();
                if moves {
                    let _ = returns.send(());
                }
            });
        }
        Ok(())
    });
    assert!(signed_out().left.iter().all(|part| !part.what.contains("goes on")), "nothing was started");

    let (began, has_begun) = mpsc::channel();
    let (left, has_left) = mpsc::channel();
    let (ends_now, may_end) = mpsc::channel::<()>();
    background::carry_on("export", "Exporting Mia's orders", "", move |task| {
        began.send(()).unwrap();
        while !task.is_expired() {
            std::thread::yield_now();
        }
        // It has heard it and has said how it went, and still writes the line that it was at.
        task.finish(false);
        left.send(()).unwrap();
        may_end.recv_timeout(Duration::from_secs(30)).unwrap();
    })
    .unwrap();
    background::carry_on("later", "Mia's photos", "", |_| panic!("it had not begun")).unwrap();
    let wait = Duration::from_secs(5);
    has_begun.recv_timeout(wait).unwrap();

    let still = signed_out().left;
    let work = still.iter().find(|part| part.what.contains("goes on")).expect("nobody knows when a thread ends");
    assert!(work.why.message().contains("Exporting Mia's orders"));
    assert!(!work.why.message().contains("Mia's photos"), "it has not begun, and will not: it can write nothing");
    has_left.recv_timeout(wait).expect("the work hears it");
    assert_eq!(*ends.lock().unwrap(), ["export false"], "and the system takes it from its own display");
    let run = later.lock().unwrap().take().unwrap();
    run();
    assert_eq!(*ends.lock().unwrap(), ["export false", "later false"]);
    // An app that tries again, as it is told to, hears of the one that still writes, and not of the other.
    let still = signed_out().left;
    let work = still.iter().find(|part| part.what.contains("goes on")).expect("its thread has not ended");
    assert!(work.why.message().contains("Exporting Mia's orders") && !work.why.message().contains("Mia's photos"));
    // Work that took its task along to another thread has returned, and is not over.
    let (moves_on, may_move_on) = mpsc::channel::<()>();
    let (moved, has_moved) = mpsc::channel();
    background::carry_on("moved", "Mia's letters", "", move |task| {
        std::thread::spawn(move || {
            moved.send(()).unwrap();
            may_move_on.recv_timeout(Duration::from_secs(30)).unwrap();
            drop(task);
        });
    })
    .unwrap();
    has_moved.recv_timeout(wait).unwrap();
    // Not a span of time: as long as its handler is at work it is named for that, and nothing would be shown here.
    has_returned.recv_timeout(wait).expect("its handler has returned");
    let still = signed_out().left;
    let work = still.iter().find(|part| part.what.contains("goes on")).expect("both still write");
    assert!(work.why.message().contains("Mia's letters"), "{}", work.why.message());
    moves_on.send(()).unwrap();
    ends_now.send(()).unwrap();
    let until = std::time::Instant::now() + wait;
    while signed_out().left.iter().any(|part| part.what.contains("goes on")) {
        assert!(std::time::Instant::now() < until, "its thread has ended, and it is still named");
        std::thread::yield_now();
    }
    assert!(signed_out().left.iter().all(|part| !part.what.contains("goes on")), "nothing is left of it");
}
