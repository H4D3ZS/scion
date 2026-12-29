//! Why the app was opened, and what a screen leaves behind when it is closed.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use scion_core::{
    Arrivals, Bloc, ContainerKind, Effect, LaunchReason, LifecycleEvent, PlayId, Runtime, Signal, Viewport, after_ms,
    frame_loop, on_play_end, sleep_ms,
};

fn tap(id: &str, link: Option<&str>) -> LaunchReason {
    LaunchReason::Notification {
        id: id.into(),
        action: None,
        link: link.map(Into::into),
        payload_json: "{}".into(),
    }
}

#[test]
fn a_tap_waits_for_the_runtime_and_counts_once_however_often_it_is_reported() {
    let mut arrivals = Arrivals::new();
    // iOS reports a cold tap to the notification delegate and to the scene.
    assert!(arrivals.arrive(tap("7", Some("app://order/7")), Some("7@100.0")));
    assert!(!arrivals.arrive(tap("7", Some("app://order/7")), Some("7@100.0")));
    assert_eq!(arrivals.first(), Some(&tap("7", Some("app://order/7"))));
    assert_eq!(arrivals.take().len(), 1);
    // Reported once more after it was delivered.
    assert!(!arrivals.arrive(tap("7", None), Some("7@100.0")));
    // The same reminder the next day is another tap, and so is a link opened twice.
    assert!(arrivals.arrive(tap("7", None), Some("7@200.0")));
    let link = LaunchReason::Link { url: "app://home".into() };
    assert!(arrivals.arrive(link.clone(), None));
    assert!(arrivals.arrive(link.clone(), None));
    assert_eq!(arrivals.take(), [tap("7", None), link.clone(), link]);
    assert_eq!(arrivals.first(), None);
}

#[test]
fn openings_nobody_takes_do_not_pile_up() {
    let mut arrivals = Arrivals::new();
    for n in 0..Arrivals::KEPT + 3 {
        assert!(arrivals.arrive(tap(&n.to_string(), None), Some(&n.to_string())));
    }
    let waiting = arrivals.take();
    assert_eq!(waiting.len(), Arrivals::KEPT);
    assert_eq!(waiting.last(), Some(&tap(&(Arrivals::KEPT + 2).to_string(), None)), "the newest is kept");
}

#[test]
fn an_opening_held_for_the_next_runtime_is_not_given_to_this_one() {
    let mut arrivals = Arrivals::new();
    let link = LaunchReason::Link { url: "app://order/1".into() };
    // Android creates the new activity, with its link, before it destroys the old one.
    arrivals.hold(true);
    assert!(arrivals.arrive(link.clone(), None));
    assert_eq!(arrivals.take(), []);
    // The new runtime is built for it, and then it is delivered.
    arrivals.hold(false);
    assert_eq!(arrivals.first(), Some(&link));
    assert_eq!(arrivals.take(), [link]);
}

#[test]
fn only_a_link_that_says_something_goes_to_the_router() {
    assert_eq!(LaunchReason::Link { url: "app://a".into() }.link(), Some("app://a"));
    assert_eq!(tap("1", Some("app://b")).link(), Some("app://b"));
    assert_eq!(tap("1", Some("")).link(), None);
    assert_eq!(tap("1", None).link(), None);
    assert_eq!(LaunchReason::User.link(), None);
    assert_eq!(LaunchReason::Restored.link(), None);
    assert_eq!(LaunchReason::BackgroundTask { identifier: "app://c".into() }.link(), None);
}

#[test]
fn the_tree_can_read_what_it_was_opened_for_and_hears_of_every_later_opening() {
    let mut rt = Runtime::new();
    let link = LaunchReason::Link { url: "app://order/1".into() };
    rt.set_launch_reason(link.clone());
    let heard = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&heard);
    let opened: Signal<u32> = rt.build(|cx| {
        assert_eq!(cx.launch_reason(), &LaunchReason::Link { url: "app://order/1".into() });
        let opened = cx.use_state(0);
        cx.on_launch(move |reason| {
            opened.update(|n| *n += 1);
            log.borrow_mut().push(reason.clone());
        });
        cx.reactive_text(move || opened.get().to_string());
        opened
    });
    assert!(heard.borrow().is_empty(), "recording a reason tells nobody");

    assert!(rt.dispatch_launch(link.clone()));
    // A lifecycle event that repeats is dropped. An opening is not.
    assert!(rt.dispatch_launch(link.clone()));
    assert_eq!(*heard.borrow(), [link.clone(), link.clone()]);
    assert_eq!(opened.get_untracked(), 2);
    assert_eq!(rt.launch_reason(), &link);
    assert!(!Runtime::new().dispatch_launch(link), "nobody listens, so nothing to flush");
}

#[test]
fn a_runtime_that_takes_over_knows_what_the_platform_said() {
    // The app asks to start over, or the appearance switched.
    for switched in [false, true] {
        let mut old = Runtime::new();
        old.build(|cx| cx.text("home").id());
        old.dispatch_lifecycle(LifecycleEvent::Foreground);
        old.dispatch_launch(tap("3", None));
        old.set_viewport(Viewport { dark_mode: switched, ..old.viewport() });
        assert_eq!(old.needs_restyle(), switched);
        let mut fresh = old.successor();
        assert_eq!(fresh.lifecycle_state(), Some(LifecycleEvent::Foreground));
        assert_eq!(fresh.launch_reason(), &tap("3", None));
        assert!(!fresh.dispatch_lifecycle(LifecycleEvent::Foreground), "it is in the foreground already");
    }
}

struct Draft;
impl Bloc for Draft {
    type State = u32;
    type Event = u32;
    fn reduce(state: &mut u32, event: u32) -> Effect<u32> {
        *state += event;
        Effect::none()
    }
}

/// Counts its drops: what a subscription does when it ends.
struct Subscription(Rc<Cell<u32>>);
impl Drop for Subscription {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

#[test]
fn nothing_a_closed_screen_started_runs_again() {
    let mut rt = Runtime::new();
    let ran = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let dropped = Rc::new(Cell::new(0));
    let play = PlayId::next();
    let (log, ended) = (Rc::clone(&ran), Rc::clone(&dropped));
    let (open, tick) = rt.build(|cx| {
        let open = cx.use_state(vec![1]);
        let tick = cx.use_state(0);
        cx.keyed(ContainerKind::VStack, move || open.get(), move |cx, _: &i32| {
            let say = {
                let log = Rc::clone(&log);
                move |what: &'static str| log.borrow_mut().push(what)
            };
            cx.own(Subscription(Rc::clone(&ended)));
            cx.on_launch({
                let say = say.clone();
                move |_| say("launch")
            });
            cx.use_effect({
                let say = say.clone();
                move || {
                    let _ = tick.get();
                    say("effect");
                }
            });
            after_ms(100, {
                let say = say.clone();
                move || say("timer")
            });
            frame_loop({
                let say = say.clone();
                move |_| {
                    say("frame");
                    true
                }
            });
            on_play_end(play, {
                let say = say.clone();
                move |_| say("play")
            });
            cx.spawn({
                let say = say.clone();
                async move {
                    sleep_ms(100).await;
                    say("task");
                }
            });
            cx.vstack({
                let ended = Rc::clone(&ended);
                move |cx| cx.own(Subscription(ended))
            })
        });
        (open, tick)
    });
    rt.flush_mutations();
    tick.set(1);
    rt.flush_mutations();
    rt.advance_clock(16);
    // While it is open all of it works, or the silence below would prove nothing.
    assert_eq!(*ran.borrow(), ["effect", "effect", "frame"]);
    assert_eq!(dropped.get(), 0);
    ran.borrow_mut().clear();

    open.set(Vec::new());
    rt.flush_mutations();
    assert_eq!(dropped.get(), 2, "both subscriptions ended with the screen");
    assert_eq!(rt.live_tasks(), 0);
    tick.set(2);
    rt.flush_mutations();
    rt.dispatch_launch(LaunchReason::User);
    rt.end_plays(vec![(play, true)]);
    rt.advance_clock(16);
    assert_eq!(rt.clock().pending_count(), 0, "no timer of the screen keeps the display awake");
    rt.advance_clock(1_000);
    rt.flush_mutations();
    assert_eq!(*ran.borrow(), [""; 0]);
}

#[test]
fn a_screen_that_stays_keeps_its_timers_and_its_play_ends() {
    let mut rt = Runtime::new();
    let ran = Rc::new(Cell::new(0));
    let play = PlayId::next();
    let count = Rc::clone(&ran);
    rt.build(|cx| {
        cx.keyed(ContainerKind::VStack, || vec![1], move |cx, _: &i32| {
            for _ in 0..3 {
                let count = Rc::clone(&count);
                after_ms(10, move || count.set(count.get() + 1));
            }
            let count = Rc::clone(&count);
            on_play_end(play, move |finished| count.set(count.get() + if finished { 10 } else { 0 }));
            cx.text("screen")
        });
    });
    rt.flush_mutations();
    rt.advance_clock(20);
    assert_eq!(ran.get(), 3);
    assert!(rt.end_plays(vec![(play, true)]));
    assert_eq!(ran.get(), 13);
}

/// An app may persist the store of a screen, which goes when the screen is closed. The snapshot is
/// taken on the way to the home screen, and it must not ask for what is gone.
#[test]
fn a_snapshot_leaves_out_the_store_of_a_closed_screen() {
    let mut rt = Runtime::new();
    let app_store = rt.create_store::<Draft>(1);
    let saved = Rc::new(RefCell::new(None));
    let sink = Rc::clone(&saved);
    rt.set_snapshot_sink(move |snapshot| *sink.borrow_mut() = Some(snapshot));
    rt.persist_store("app", app_store, u32::to_string, |raw| raw.parse().ok());
    let made = Rc::new(Cell::new(None));
    let out = Rc::clone(&made);
    let open = rt.build(|cx| {
        let open = cx.use_state(vec![1]);
        cx.keyed(ContainerKind::VStack, move || open.get(), move |cx, _: &i32| {
            out.set(Some(cx.create_store::<Draft>(5)));
            cx.text("editor")
        });
        open
    });
    rt.persist_store("draft", made.get().expect("the editor was built"), u32::to_string, |raw| raw.parse().ok());
    rt.dispatch_lifecycle(LifecycleEvent::Background);
    let snapshot = saved.take().expect("a snapshot");
    assert_eq!((snapshot.get("app"), snapshot.get("draft")), (Some("1"), Some("5")));

    rt.dispatch_lifecycle(LifecycleEvent::Foreground);
    open.set(Vec::new());
    rt.flush_mutations();
    rt.dispatch_lifecycle(LifecycleEvent::Background);
    let snapshot = saved.take().expect("a snapshot");
    assert_eq!((snapshot.get("app"), snapshot.get("draft")), (Some("1"), None));
}
