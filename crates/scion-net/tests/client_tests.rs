//! What a request costs and how it ends: cancelled, late, repeated, asked for twice.

use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use scion_core::{Runtime, Signal, TaskId};
use scion_net::{Client, Failure, Method, NetError, Request, Response, Retry, fetch, ws};

mod common;
use common::{Incoming, Seen, json, run_until, serve};

type Outcome = Signal<Vec<Result<u16, Failure>>>;

fn client(port: u16, retry: Retry) -> Client {
    Client::with(format!("http://127.0.0.1:{port}"), retry, Duration::from_secs(45))
}

/// Sends each request in a task of its own and collects how they ended.
fn start(rt: &mut Runtime, client: &Client, requests: Vec<Request>) -> (Outcome, Vec<TaskId>) {
    let out = rt.create_signal(Vec::new());
    let sent: Vec<_> = requests.into_iter().map(|request| client.send(request)).collect();
    let tasks = sent
        .into_iter()
        .map(|sent| {
            rt.spawn_local(async move {
                let status = sent.await.map(|answer| answer.response.status);
                out.update(|v| v.push(status));
            })
        })
        .collect();
    rt.flush_mutations();
    (out, tasks)
}

/// Flushes, and lets the app's clock run past every pause.
fn run_with_clock(rt: &mut Runtime, out: Outcome, n: usize) {
    for _ in 0..2_000 {
        if out.with_untracked(Vec::len) >= n {
            return;
        }
        rt.advance_clock(20);
        rt.flush_mutations();
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("no answer: {:?}", out.get_untracked());
}

fn wait_for_requests(seen: &Seen, n: usize) {
    for _ in 0..1_000 {
        if seen.requests() >= n {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("{} of {n} requests arrived", seen.requests());
}

#[test]
fn a_cancelled_request_closes_its_socket() {
    let (port, seen) = serve(|_| None);
    let pending = fetch(Request::get(format!("http://127.0.0.1:{port}/")));
    wait_for_requests(&seen, 1);
    assert!(!seen.sees_closed(1), "it is closed before anybody cancelled");
    drop(pending);
    assert!(seen.sees_closed(1), "the server still holds a connection nobody waits for");
}

#[test]
fn a_websocket_closed_while_it_opens_closes_its_socket() {
    let (port, seen) = serve(|_| None);
    let socket = ws::connect(&format!("ws://127.0.0.1:{port}/")).unwrap();
    wait_for_requests(&seen, 1);
    drop(socket);
    assert!(seen.sees_closed(1), "the handshake is still waited for");
}

#[test]
fn a_request_still_out_at_the_deadline_is_inconclusive_and_over() {
    let (port, seen) = serve(|_| None);
    let mut rt = Runtime::new();
    let (out, _) = start(&mut rt, &client(port, Retry::default()), vec![Request::get(format!("http://127.0.0.1:{port}/"))]);
    wait_for_requests(&seen, 1);
    rt.advance_clock(44_999);
    rt.flush_mutations();
    assert!(out.get_untracked().is_empty());
    rt.advance_clock(1);
    rt.flush_mutations();
    assert!(matches!(out.get_untracked()[..], [Err(Failure::Inconclusive(_))]), "{:?}", out.get_untracked());
    assert!(seen.sees_closed(1), "the app has gone on and the connection has not");
}

#[test]
fn identical_reads_are_one_request() {
    let (port, seen) = serve(|request: Incoming| {
        std::thread::sleep(Duration::from_millis(50));
        Some(json(200, &format!("{:?}", request.path)))
    });
    let mut rt = Runtime::new();
    let api = client(port, Retry::NEVER);
    let mut requests = vec![api.get("/a"), api.get("/a"), api.get("/b")];
    // Another user's answer is another answer, and a write is never the same as the one before.
    api.set_header("Authorization", Some("Bearer other"));
    requests.extend([api.get("/a"), api.post("/a"), api.post("/a")]);
    let (out, _) = start(&mut rt, &api, requests);
    run_until(&mut rt, || out.with_untracked(Vec::len) == 6);
    assert_eq!(out.get_untracked(), vec![Ok(200); 6]);
    assert_eq!(seen.requests(), 5);

    // The answer is not kept: this is no cache.
    let (out, _) = start(&mut rt, &api, vec![api.get("/a")]);
    run_until(&mut rt, || out.with_untracked(Vec::len) == 1);
    assert_eq!(seen.requests(), 6);
}

#[test]
fn whoever_is_left_still_gets_the_answer_and_the_last_one_cancels() {
    let gate = std::sync::Arc::new(std::sync::Mutex::new(()));
    let held = gate.lock().unwrap();
    let opens = std::sync::Arc::clone(&gate);
    let (port, seen) = serve(move |_| {
        drop(opens.lock());
        Some(json(200, "1"))
    });
    let mut rt = Runtime::new();
    let api = client(port, Retry::NEVER);
    let (out, tasks) = start(&mut rt, &api, vec![api.get("/"), api.get("/")]);
    wait_for_requests(&seen, 1);
    // The first one was polled first and is what the connection woke.
    assert!(rt.cancel_task(tasks[0]));
    drop(held);
    run_until(&mut rt, || out.with_untracked(Vec::len) == 1);
    assert_eq!((out.get_untracked(), seen.requests()), (vec![Ok(200)], 1));

    let (port, seen) = serve(|_| None);
    let api = client(port, Retry::NEVER);
    let (_, tasks) = start(&mut rt, &api, vec![api.get("/"), api.get("/")]);
    wait_for_requests(&seen, 1);
    assert!(rt.cancel_task(tasks[0]));
    assert!(!seen.sees_closed(1), "the second one is still waiting");
    assert!(rt.cancel_task(tasks[1]));
    assert!(seen.sees_closed(1));
}

/// A server that is busy `times` times.
fn busy(times: usize) -> (u16, std::sync::Arc<Seen>, std::sync::mpsc::Receiver<Option<String>>) {
    let (keys, sent) = std::sync::mpsc::channel();
    let mut left = times;
    let (port, seen) = serve(move |request: Incoming| {
        let _ = keys.send(request.header("Idempotency-Key").map(str::to_owned));
        let status = if left > 0 { 503 } else { 200 };
        left = left.saturating_sub(1);
        Some(json(status, "1"))
    });
    (port, seen, sent)
}

#[test]
fn a_busy_server_is_asked_again_where_that_does_no_harm() {
    let mut rt = Runtime::new();
    let mut ask = |busy_for, make: fn(&Client) -> Request| {
        let (port, seen, keys) = busy(busy_for);
        let api = client(port, Retry::default());
        let request = make(&api);
        let (out, _) = start(&mut rt, &api, vec![request]);
        run_with_clock(&mut rt, out, 1);
        (out.get_untracked().remove(0), seen.requests(), keys.try_iter().collect::<Vec<_>>())
    };
    assert!(matches!(ask(2, |api| api.get("/")), (Ok(200), 3, _)));
    assert!(matches!(ask(9, |api| api.get("/")), (Err(Failure::Failed(_)), 3, _)), "there is a last time");
    assert!(matches!(ask(2, |api| api.post("/")), (Err(Failure::Failed(_)), 1, _)), "it may have charged a card");
    let (outcome, sent, keys) = ask(2, |api| api.post("/").idempotency_key("k1"));
    assert_eq!((outcome, sent), (Ok(200), 3));
    assert_eq!(keys, vec![Some("k1".to_owned()); 3], "the server cannot tell that it is the same one");
}

#[test]
fn a_request_that_lost_its_connection_is_inconclusive_and_never_sent_again() {
    // Reads the request and hangs up.
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let arrived = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&arrived);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = std::io::Read::read(&mut stream, &mut [0; 1024]);
            count.fetch_add(1, Ordering::SeqCst);
        }
    });
    let mut rt = Runtime::new();
    let api = client(port, Retry::default());
    // A key makes it harmless to send it again. It is still not ours to decide.
    let requests = vec![api.post("/pay").idempotency_key("k1"), api.get("/balance"), api.put("/name")];
    let (out, _) = start(&mut rt, &api, requests);
    run_with_clock(&mut rt, out, 3);
    let outcomes = out.get_untracked();
    assert!(outcomes.iter().all(|o| matches!(o, Err(Failure::Inconclusive(_)))), "{outcomes:?}");
    assert_eq!(arrived.load(Ordering::SeqCst), 3);
}

#[test]
fn a_request_that_timed_out_is_never_sent_again() {
    let (port, seen) = serve(|_| None);
    let mut rt = Runtime::new();
    let api = client(port, Retry::default());
    let (out, _) = start(&mut rt, &api, vec![api.get("/").timeout(Duration::from_millis(50))]);
    run_with_clock(&mut rt, out, 1);
    assert!(matches!(out.get_untracked()[..], [Err(Failure::Inconclusive(_))]), "{:?}", out.get_untracked());
    assert_eq!(seen.requests(), 1);
}

#[test]
fn a_server_that_was_never_reached_got_nothing_and_is_asked_again() {
    // Nobody listens there yet.
    let port = TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
    let refused = fetch(Request::post(format!("http://127.0.0.1:{port}/pay"))).wait(Duration::from_secs(5));
    assert!(matches!(refused, Err(NetError::Unreachable(_))), "{refused:?}");

    let mut rt = Runtime::new();
    let api = client(port, Retry::default());
    let (out, _) = start(&mut rt, &api, vec![api.post("/pay")]);
    run_with_clock(&mut rt, out, 1);
    assert!(matches!(out.get_untracked()[..], [Err(Failure::Blocked(_))]), "{:?}", out.get_untracked());

    let started = rt.clock().now_ms();
    let (out, _) = start(&mut rt, &api, vec![api.get("/")]);
    run_with_clock(&mut rt, out, 1);
    assert!(matches!(out.get_untracked()[..], [Err(Failure::Blocked(_))]), "{:?}", out.get_untracked());
    assert!(rt.clock().now_ms() > started, "it was given up without a second try");
}

#[test]
fn a_background_task_waits_on_its_own_thread() {
    let (port, _) = serve(|_| Some(json(200, "1")));
    let answer = fetch(Request::get(format!("http://127.0.0.1:{port}/"))).wait(Duration::from_secs(5));
    assert_eq!(answer.map(|Response { status, .. }| status), Ok(200));

    let (port, seen) = serve(|_| None);
    let request = Request::new(Method::Get, format!("http://127.0.0.1:{port}/"));
    assert_eq!(fetch(request).wait(Duration::from_millis(50)), Err(NetError::Timeout));
    assert!(seen.sees_closed(1));
}

/// An app keeps its errors as `Failure` and takes a network error with `?`. The request whose deadline passed
/// must not arrive there as one that failed: that one `load_with_retry` sends again.
#[test]
fn a_network_error_keeps_its_state_through_a_question_mark() {
    fn through(error: NetError) -> Result<(), Failure> {
        let answer: Result<(), NetError> = Err(error);
        Ok(answer?)
    }
    for lost in [NetError::Timeout, NetError::Transport("reset".into()), NetError::Cancelled, NetError::Decode("cut off".into())] {
        let failure = through(lost.clone()).unwrap_err();
        assert!(matches!(failure, Failure::Inconclusive(_)) && !failure.may_retry(), "{lost:?}: {failure:?}");
    }
    assert_eq!(through(NetError::Unreachable("offline".into())), Err(Failure::Blocked("server not reached: offline".into())));
    assert_eq!(through(NetError::Unsupported("ftp".into())), Err(Failure::Unsupported("unsupported: ftp".into())));
    // Where the method is known, more can be said: an unreadable answer to a read may be asked for again.
    assert!(NetError::Decode("cut off".into()).outcome(Method::Get).may_retry());
    assert!(!NetError::Decode("cut off".into()).outcome(Method::Post).may_retry());
    assert_eq!(NetError::Timeout.text(), "timed out");
}
