//! What becomes of a request: it ends, the last one counts, and the reason stays.

use std::cell::{Cell, RefCell};
use std::future::poll_fn;
use std::rc::Rc;
use std::task::{Poll, Waker};

use scion_core::{ContainerKind, Failure, QUERY_DEADLINE_MS, Query, QueryState, Runtime, UiContext, sleep_ms};

/// A server that answers when the test says so, and knows whether anyone still waits.
#[derive(Clone, Default)]
struct Server(Rc<Line>);

#[derive(Default)]
struct Line {
    answer: RefCell<Option<Result<u32, Failure>>>,
    waker: RefCell<Option<Waker>>,
    waiting: Cell<bool>,
}

struct Waiting(Rc<Line>);

impl Drop for Waiting {
    fn drop(&mut self) {
        self.0.waiting.set(false);
    }
}

impl Server {
    fn ask(&self) -> impl Future<Output = Result<u32, Failure>> + use<> {
        let line = Rc::clone(&self.0);
        async move {
            line.waiting.set(true);
            let caller = Waiting(line);
            poll_fn(|cx| match caller.0.answer.take() {
                Some(answer) => Poll::Ready(answer),
                None => {
                    caller.0.waker.replace(Some(cx.waker().clone()));
                    Poll::Pending
                }
            })
            .await
        }
    }

    fn answer(&self, answer: Result<u32, Failure>) {
        self.0.answer.replace(Some(answer));
        if let Some(waker) = self.0.waker.take() {
            waker.wake();
        }
    }

    fn is_waited_for(&self) -> bool {
        self.0.waiting.get()
    }
}

fn query(rt: &mut Runtime) -> Query<u32> {
    rt.build(|cx| cx.use_query::<u32>())
}

fn ask(query: Query<u32>, server: &Server) {
    let server = server.clone();
    query.reload(move || server.ask());
}

#[test]
fn the_answer_to_an_older_request_is_dropped() {
    let mut rt = Runtime::new();
    let query = query(&mut rt);
    let (shoes, socks) = (Server::default(), Server::default());
    // The user types "shoes", then "socks" before the first answer is there.
    ask(query, &shoes);
    rt.flush_mutations();
    assert!(shoes.is_waited_for());
    ask(query, &socks);
    rt.flush_mutations();
    assert!(!shoes.is_waited_for(), "the request itself is dropped, not only its answer");
    socks.answer(Ok(2));
    rt.flush_mutations();
    shoes.answer(Ok(1));
    rt.flush_mutations();
    assert_eq!(query.state_untracked(), QueryState::Ready(2));
    assert_eq!(rt.live_tasks(), 0);
}

#[test]
fn the_same_holds_for_loads_from_a_build() {
    let mut rt = Runtime::new();
    let (slow, fast) = (Server::default(), Server::default());
    let (first, second) = (slow.clone(), fast.clone());
    let query = rt.build(|cx| {
        let query = cx.use_query::<u32>();
        query.load(cx, move || first.ask());
        query.load(cx, move || second.ask());
        query
    });
    rt.flush_mutations();
    fast.answer(Ok(2));
    rt.flush_mutations();
    slow.answer(Ok(1));
    rt.flush_mutations();
    assert_eq!(query.state_untracked(), QueryState::Ready(2));
}

#[test]
fn a_request_nobody_answers_is_over_after_its_deadline() {
    let mut rt = Runtime::new();
    let query = query(&mut rt);
    let server = Server::default();
    ask(query, &server);
    rt.flush_mutations();
    rt.advance_clock(QUERY_DEADLINE_MS - 1);
    rt.flush_mutations();
    assert_eq!(query.state_untracked(), QueryState::Loading);
    rt.advance_clock(1);
    rt.flush_mutations();
    assert!(matches!(query.state_untracked(), QueryState::Error(_)), "the spinner is gone");
    assert!(matches!(query.failure(), Some(Failure::Inconclusive(_))), "and nothing says that it failed: {:?}", query.failure());
    assert!(!server.is_waited_for());
    server.answer(Ok(1));
    rt.flush_mutations();
    assert!(matches!(query.state_untracked(), QueryState::Error(_)));
}

#[test]
fn a_load_that_is_only_announced_ends_too() {
    let mut rt = Runtime::new();
    let query = query(&mut rt);
    query.begin_load();
    rt.advance_clock(QUERY_DEADLINE_MS);
    assert!(matches!(query.failure(), Some(Failure::Inconclusive(_))));
}

#[test]
fn an_answer_leaves_no_timer_behind() {
    let mut rt = Runtime::new();
    let query = query(&mut rt);
    let server = Server::default();
    ask(query, &server);
    rt.flush_mutations();
    assert_eq!(rt.clock().pending_count(), 1);
    server.answer(Ok(1));
    rt.flush_mutations();
    assert_eq!(rt.clock().pending_count(), 0, "the display can sleep");

    let task = rt.spawn_local(async { sleep_ms(5_000).await });
    rt.flush_mutations();
    assert_eq!(rt.clock().pending_count(), 1);
    assert!(rt.cancel_task(task));
    assert_eq!(rt.clock().pending_count(), 0, "nor does a wait that was given up");
}

#[test]
fn a_failed_refresh_keeps_the_value_and_says_why() {
    let mut rt = Runtime::new();
    let query = query(&mut rt);
    query.resolve(1);
    let server = Server::default();
    ask(query, &server);
    rt.flush_mutations();
    assert_eq!((query.state_untracked(), query.failure()), (QueryState::Stale(1), None));
    server.answer(Err(Failure::Blocked("Sign in first".into())));
    rt.flush_mutations();
    assert_eq!(query.state_untracked(), QueryState::Ready(1));
    assert_eq!(query.failure(), Some(Failure::Blocked("Sign in first".into())));

    query.resolve(2);
    assert_eq!(query.failure(), None, "until one passes");
}

#[test]
fn cancelling_says_whether_the_request_was_sent() {
    let mut rt = Runtime::new();
    let query = query(&mut rt);
    let server = Server::default();
    ask(query, &server);
    query.cancel();
    assert!(matches!(query.failure(), Some(Failure::NotExecuted(_))), "{:?}", query.failure());
    rt.flush_mutations();
    assert!(!server.is_waited_for());

    ask(query, &server);
    rt.flush_mutations();
    query.cancel();
    assert!(matches!(query.failure(), Some(Failure::Inconclusive(_))), "{:?}", query.failure());
    rt.flush_mutations();
    assert_eq!((server.is_waited_for(), rt.live_tasks()), (false, 0));

    query.resolve(3);
    query.cancel();
    assert_eq!((query.state_untracked(), query.failure()), (QueryState::Ready(3), None), "nothing was out");
}

/// The list belongs to the app and the panel that loads it is closed.
#[test]
fn a_query_does_not_wait_for_a_task_that_is_gone() {
    let mut rt = Runtime::new();
    let server = Server::default();
    let asked = server.clone();
    let (query, open) = rt.build(|cx: &mut UiContext<'_>| {
        let query = cx.use_query::<u32>();
        let open = cx.use_state(vec![()]);
        cx.keyed(ContainerKind::VStack, move || open.get(), move |cx, ()| {
            let server = asked.clone();
            query.load(cx, move || server.ask());
            cx.text("panel")
        });
        (query, open)
    });
    rt.flush_mutations();
    assert!(server.is_waited_for());
    // A task is dropped in whatever runtime is active then. This one has a signal with the same id.
    let other = Runtime::new();
    let bystander = other.create_signal(7u8);
    rt.set_signal(open, Vec::new());
    rt.flush_mutations();
    rt.enter(|| {
        assert!(!query.state_untracked().is_fetching());
        assert!(matches!(query.failure(), Some(Failure::Inconclusive(_))));
    });
    assert_eq!(other.enter(|| bystander.get_untracked()), 7);
}

#[test]
fn a_task_dropped_under_another_runtime_writes_to_its_own() {
    let mut rt = Runtime::new();
    let server = Server::default();
    let asked = server.clone();
    let (query, task) = rt.build(|cx| {
        let query = cx.use_query::<u32>();
        (query, query.load(cx, move || asked.ask()))
    });
    rt.flush_mutations();
    let other = Runtime::new();
    let theirs = [other.create_signal(7u8), other.create_signal(8u8), other.create_signal(9u8)];
    // `cancel_task` enters no runtime, and the active one is `other` now.
    assert!(rt.cancel_task(task));
    assert_eq!(theirs.map(|signal| other.enter(|| signal.get_untracked())), [7, 8, 9]);
    assert!(rt.enter(|| matches!(query.failure(), Some(Failure::Inconclusive(_)))));
}

#[test]
fn only_a_clear_no_is_asked_again() {
    for (why, asked) in [
        (Failure::Failed("503".into()), 4),
        (Failure::Unsupported("no camera".into()), 1),
        (Failure::inconclusive("the line went dead"), 1),
    ] {
        let mut rt = Runtime::new();
        let attempts = Rc::new(Cell::new(0));
        let (counted, answer) = (Rc::clone(&attempts), why.clone());
        let query = rt.build(|cx| {
            let query = cx.use_query::<u32>();
            query.load_with_retry(cx, 3, 100, move || {
                counted.set(counted.get() + 1);
                let answer = answer.clone();
                async move { Err::<u32, _>(answer) }
            });
            query
        });
        rt.flush_mutations();
        for _ in 0..4 {
            rt.advance_clock(1_000);
            rt.flush_mutations();
        }
        assert_eq!(attempts.get(), asked, "{why:?}");
        assert_eq!(query.failure(), Some(why));
    }
}

/// A purchase, as the app sees it: the store may say no, and it may say nothing.
#[test]
fn an_outcome_nobody_knows_is_not_reported_as_failed() {
    #[derive(Debug)]
    struct DeadlinePassed;
    impl std::fmt::Display for DeadlinePassed {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("no answer in time")
        }
    }
    async fn buy(reply: Result<Option<Result<u32, String>>, DeadlinePassed>) -> Result<u32, Failure> {
        let reply = reply.map_err(Failure::inconclusive)?;
        Ok(reply.ok_or_else(|| Failure::inconclusive("returned without a result"))??)
    }
    let mut rt = Runtime::new();
    let query = query(&mut rt);
    for (reply, outcome) in [
        (Err(DeadlinePassed), Failure::Inconclusive("no answer in time".into())),
        (Ok(None), Failure::Inconclusive("returned without a result".into())),
        (Ok(Some(Err("card declined".into()))), Failure::Failed("card declined".into())),
    ] {
        query.reload(move || buy(reply));
        rt.flush_mutations();
        assert_eq!(query.failure(), Some(outcome));
    }
}

#[test]
fn every_attempt_has_the_whole_deadline() {
    let mut rt = Runtime::new();
    let servers = [Server::default(), Server::default()];
    let mut line = servers.clone().into_iter();
    let query = rt.build(|cx| {
        let query = cx.use_query::<u32>();
        query.load_with_retry(cx, 1, 1_000, move || line.next().expect("two attempts").ask());
        query
    });
    rt.flush_mutations();
    rt.advance_clock(QUERY_DEADLINE_MS - 1);
    servers[0].answer(Err(Failure::Failed("503".into())));
    rt.flush_mutations();
    rt.advance_clock(1_000);
    rt.flush_mutations();
    assert!(servers[1].is_waited_for());
    rt.advance_clock(QUERY_DEADLINE_MS - 1);
    rt.flush_mutations();
    assert_eq!(query.state_untracked(), QueryState::Loading);
    servers[1].answer(Ok(5));
    rt.flush_mutations();
    assert_eq!(query.state_untracked(), QueryState::Ready(5));
}

#[test]
fn a_change_shows_at_once_and_goes_back_when_it_is_refused() {
    let mut rt = Runtime::new();
    let query = query(&mut rt);
    assert!(matches!(query.change(|n| *n += 1, || async { Ok::<_, String>(0) }), Err(Failure::NotExecuted(_))), "no value yet");
    query.resolve(41);

    let server = Server::default();
    let asked = server.clone();
    query.change(|n| *n += 1, move || asked.ask()).unwrap();
    assert_eq!(query.state_untracked(), QueryState::Stale(42));
    rt.flush_mutations();

    // While it is out: no second one, and no load that would bring the old value back.
    assert!(matches!(query.change(|n| *n += 1, || async { Ok::<_, String>(0) }), Err(Failure::NotExecuted(_))));
    query.reload(|| async { Ok::<_, String>(41) });
    rt.flush_mutations();
    assert_eq!(query.state_untracked(), QueryState::Stale(42));
    assert!(server.is_waited_for(), "the change is still on its way");

    server.answer(Err(Failure::Failed("409".into())));
    rt.flush_mutations();
    assert_eq!((query.state_untracked(), query.failure()), (QueryState::Ready(41), Some(Failure::Failed("409".into()))));

    let asked = server.clone();
    query.change(|n| *n += 1, move || asked.ask()).unwrap();
    rt.flush_mutations();
    server.answer(Ok(45));
    rt.flush_mutations();
    assert_eq!((query.state_untracked(), query.failure()), (QueryState::Ready(45), None), "what the server says counts");
}

#[test]
fn a_change_without_an_answer_goes_back_and_does_not_say_it_failed() {
    let mut rt = Runtime::new();
    let query = query(&mut rt);
    query.resolve(1);
    let server = Server::default();
    query.change(|n| *n = 2, move || server.ask()).unwrap();
    rt.flush_mutations();
    rt.advance_clock(QUERY_DEADLINE_MS);
    assert_eq!(query.state_untracked(), QueryState::Ready(1));
    assert!(matches!(query.failure(), Some(Failure::Inconclusive(_))));
}
