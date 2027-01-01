//! A sign-out in a process that had built no screen is finished by the next one that does. It happens once in a process, so
//! this file has one test.

use std::cell::RefCell;
use std::rc::Rc;

use scion_core::{Failure, Runtime, SCREENS, Signal, finish_sign_out, signed_out, take_rebuild_request};

type Ran = Rc<RefCell<Vec<&'static str>>>;

/// An app that names three parts. The badge cannot be cleared.
fn app(rt: &mut Runtime, ran: &Ran) -> Signal<String> {
    let (draft, badge, search) = (Rc::clone(ran), Rc::clone(ran), Rc::clone(ran));
    let letter = rt.build(|cx| {
        cx.forgets("the draft", move || {
            draft.borrow_mut().push("the draft");
            Ok(())
        });
        cx.forgets("the badge", move || {
            badge.borrow_mut().push("the badge");
            Err(Failure::Blocked("the system did not answer".into()))
        });
        cx.forgets("the searches", move || {
            search.borrow_mut().push("the searches");
            Ok(())
        });
        // Read from what "the draft" deletes, before anybody could delete it.
        let letter = cx.use_state("dear doctor".to_owned());
        cx.restores(letter);
        cx.text_input(letter);
        letter
    });
    rt.flush_mutations();
    letter
}

#[test]
fn what_is_owed_is_cleared_once_and_the_app_starts_over_once() {
    // A push has started the process, and nothing is built: this is what the host notes, and it uses nothing up.
    assert!(signed_out().left.iter().any(|left| left.what == SCREENS));
    assert!(finish_sign_out().is_none(), "there is no app yet");

    let ran = Ran::default();
    let mut rt = Runtime::new();
    let letter = app(&mut rt, &ran);
    letter.set("dear doctor, it hurts".into());
    rt.flush_mutations();
    assert!(!take_rebuild_request());

    let left = finish_sign_out().expect("it was not done yet").left;
    assert_eq!(*ran.borrow(), ["the draft", "the badge", "the searches"], "each once");
    assert!(matches!(&left[..], [badge] if badge.what == "the badge" && matches!(badge.why, Failure::Blocked(_))), "{left:?}");

    // What the builder had read is on the screen of nobody any more, and not written down.
    assert!(take_rebuild_request(), "the app starts over");
    assert!(rt.snapshot_state(|_| None).is_empty());

    // The next person is there. Whoever asks again, in this process, clears nothing of theirs.
    let mut next = rt.successor();
    drop(rt);
    app(&mut next, &ran).set("dear Ben".into());
    assert!(finish_sign_out().is_none());
    assert_eq!(ran.borrow().len(), 3);
    assert!(!take_rebuild_request(), "the app would be built for ever");
    assert!(!next.snapshot_state(|_| None).is_empty(), "what the next person typed");
}
