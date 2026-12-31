//! After a sign-out the next person finds nothing of the last one, and the app hears of what could not be cleared.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard, PoisonError};

use scion_core::{SCREENS_OF_THE_SYSTEM, 
    ContainerKind, Failure, LaunchReason, Query, Runtime, Signal, StateSnapshot, Viewport, forgets, signed_out,
    take_rebuild_request,
};

/// The parts of the process are one list, and each sign-out asks all of them, so these tests take turns.
fn alone() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    // What a platform brings.
    forgets(SCREENS_OF_THE_SYSTEM, || Ok(()));
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The notes that were built, by the number of their tab.
type Notes = RefCell<Vec<(u32, Signal<String>)>>;

/// Tabs with a note each, built when they are opened, and what each one holds.
type Tabs = (Signal<Vec<u32>>, Rc<Notes>, Query<String>);

fn app(rt: &mut Runtime, open: Vec<u32>) -> Tabs {
    let made = Rc::<Notes>::default();
    let out = Rc::clone(&made);
    let (tabs, inbox) = rt.build(|cx| {
        let (tabs, inbox) = (cx.use_state(open), cx.use_query::<String>());
        cx.keyed(ContainerKind::VStack, move || tabs.get(), move |cx, id: &u32| {
            let note = cx.use_state(String::new());
            out.borrow_mut().push((*id, note));
            cx.text_input(note)
        });
        (tabs, inbox)
    });
    rt.flush_mutations();
    (tabs, made, inbox)
}

fn bytes(rt: &Runtime) -> String {
    String::from_utf8_lossy(&rt.snapshot_state(|_| None).to_bytes()).into_owned()
}

/// The reader's case: Ada typed in a tab, the system ended the app, it came back on another tab, and she signs out.
#[test]
fn what_waits_for_a_screen_nobody_opened_goes_with_its_person() {
    let _turn = alone();
    let mut rt = Runtime::new();
    let (_, made, _) = app(&mut rt, vec![1, 2]);
    made.borrow()[1].1.set("dear doctor".into());
    let left = rt.snapshot_state(|_| None);
    drop(rt);

    for goes_dark in [false, true] {
        let mut rt = Runtime::new();
        rt.restore_state(&StateSnapshot::from_bytes(&left.to_bytes()).unwrap());
        let (_, _, inbox) = app(&mut rt, vec![1]);
        inbox.resolve("a letter to Ada".into());
        assert!(bytes(&rt).contains("dear doctor"), "it waits");
        let _ = signed_out();
        assert!(!bytes(&rt).contains("dear doctor"), "written down for the next one");
        assert!(take_rebuild_request(), "the host starts the app over");
        // In the same moment the phone goes dark, which hands the state over at any other time.
        if goes_dark {
            rt.set_viewport(Viewport { dark_mode: true, ..rt.viewport() });
        }
        let mut next = rt.successor();
        let (tabs, made, inbox) = app(&mut next, vec![1]);
        assert!(!next.adopt_mounted_from(&rt), "the native fields of the last one stay, with their undo");
        drop(rt);
        tabs.set(vec![1, 2]);
        next.flush_mutations();
        assert_eq!(made.borrow().last().unwrap().1.get_untracked(), "", "goes_dark={goes_dark}");
        assert_eq!(inbox.state_untracked(), scion_core::QueryState::Idle);
        assert!(!bytes(&next).contains("dear doctor"));
    }
}

#[test]
fn every_part_is_asked_and_what_stays_is_named() {
    let _turn = alone();
    static ASKED: Mutex<Vec<&str>> = Mutex::new(Vec::new());
    forgets("reminders", || panic!("named again below"));
    forgets("reminders", || {
        ASKED.lock().unwrap().push("reminders");
        Ok(())
    });
    forgets("shared items", || Err(Failure::Blocked("the folder is locked".into())));

    let mut rt = Runtime::new();
    rt.set_launch_reason(LaunchReason::Link { url: "app://order/17".into() });
    let draft = Rc::new(Cell::new(true));
    let closed = Rc::new(Cell::new(false));
    let open = rt.build(|cx| {
        let open = cx.use_state(vec![1_u32]);
        let (draft, closed) = (Rc::clone(&draft), Rc::clone(&closed));
        cx.forgets("a part that breaks", || panic!("broken"));
        cx.forgets("the draft", move || {
            draft.set(false);
            Ok(())
        });
        cx.keyed(ContainerKind::VStack, move || open.get(), move |cx, _: &u32| {
            let closed = Rc::clone(&closed);
            cx.forgets("of a screen", move || {
                closed.set(true);
                Ok(())
            });
            cx.text("a screen")
        });
        open
    });
    rt.flush_mutations();
    open.set(Vec::new());
    rt.flush_mutations();

    let left = signed_out().left;
    let names: Vec<_> = left.iter().map(|left| left.what.as_str()).collect();
    assert_eq!(names, ["shared items", "a part that breaks"]);
    assert_eq!(left[0].why, Failure::Blocked("the folder is locked".into()));
    assert!(matches!(left[1].why, Failure::Inconclusive(_)));
    assert!(!draft.get(), "one that breaks kept the next from running");
    assert!(!closed.get(), "a closed screen has nothing left to forget");
    assert_eq!(*ASKED.lock().unwrap(), ["reminders"]);
    assert_eq!(*rt.successor().launch_reason(), LaunchReason::User, "a link that was for the last one");
    forgets("shared items", || Ok(()));
}

#[test]
fn a_sign_out_without_an_app_is_no_success() {
    let _turn = alone();
    std::thread::spawn(|| {
        let left = signed_out().left;
        assert!(left.iter().any(|left| left.what == "the screens" && matches!(left.why, Failure::NotExecuted(_))));
    })
    .join()
    .unwrap();
}
