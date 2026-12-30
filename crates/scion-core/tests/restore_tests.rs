//! What the user left on a screen is there again in the next process, and nothing else is: no secret, nothing the app
//! computes, and nothing in a place that is no longer the same one.

use std::cell::Cell;

use scion_core::{ContainerKind, NodeId, Runtime, ScrollAxis, Signal, StateSnapshot, TextContent, Viewport};

/// Saves `rt`, ends it and tells a new process, as a host does.
fn killed(rt: Runtime) -> Runtime {
    killed_with(rt, |_| None)
}

fn killed_with(rt: Runtime, scrolled: impl Fn(NodeId) -> Option<(f32, f32)>) -> Runtime {
    let saved = rt.snapshot_state(scrolled).to_bytes();
    drop(rt);
    let mut next = Runtime::new();
    next.restore_state(&StateSnapshot::from_bytes(&saved).unwrap());
    next
}

struct Form {
    name: Signal<String>,
    password: Signal<String>,
    code: Signal<String>,
    card: Signal<String>,
    news: Signal<bool>,
    volume: Signal<f32>,
    computed: Signal<f32>,
    chosen: Signal<Option<u32>>,
}

fn form(rt: &mut Runtime) -> Form {
    let form = rt.build(|cx| {
        let form = Form {
            name: cx.use_state("Ada".into()),
            password: cx.use_state(String::new()),
            code: cx.use_state(String::new()),
            card: cx.use_state(String::new()),
            news: cx.use_state(false),
            volume: cx.use_state(0.5),
            computed: cx.use_state(0.0),
            chosen: cx.use_state(None),
        };
        cx.restores(form.chosen);
        cx.screen(|cx| {
            cx.text_input(form.name);
            cx.text_input(form.password).font_family("scion:secure");
            // Boxes for a passcode show the digits, so nothing is masked here.
            cx.text_input(form.code).content_type(TextContent::OneTimeCode);
            cx.text_input(form.card).private();
            cx.switch(form.news);
            cx.slider(form.volume, 0.0..=1.0);
        });
        form
    });
    rt.flush_mutations();
    form
}

#[test]
fn a_half_filled_form_comes_back_without_its_secrets() {
    let mut rt = Runtime::new();
    let first = form(&mut rt);
    first.name.set("Grace".into());
    first.password.set("hunter2".into());
    first.code.set("4711".into());
    first.card.set("4242".into());
    first.news.set(true);
    first.volume.set(0.8);
    first.computed.set(0.9);
    first.chosen.set(Some(7));
    let saved = String::from_utf8_lossy(&rt.snapshot_state(|_| None).to_bytes()).into_owned();
    for secret in ["hunter2", "4711", "4242"] {
        assert!(!saved.contains(secret), "{secret} is on the disk");
    }

    let mut rt = killed(rt);
    let next = form(&mut rt);
    assert_eq!(next.name.get_untracked(), "Grace");
    assert!(next.news.get_untracked());
    assert_eq!(next.volume.get_untracked(), 0.8);
    assert_eq!(next.chosen.get_untracked(), Some(7));
    for secret in [next.password, next.code, next.card] {
        assert_eq!(secret.get_untracked(), "");
    }
    assert_eq!(next.computed.get_untracked(), 0.0, "what the app worked out, it works out again");
    assert!(rt.nodes().any(|(_, node)| node.text.as_deref() == Some("Grace")), "and it is on the screen");
}

/// The field is gone and its signal is not: a step of a sign-up that is over.
#[test]
fn a_secret_whose_field_has_closed_is_still_one() {
    let mut rt = Runtime::new();
    let (step, password) = rt.build(|cx| {
        let (step, password) = (cx.use_state(0_u32), cx.use_state(String::new()));
        cx.dynamic(ContainerKind::VStack, move || step.get(), move |cx, step| {
            if *step == 0 { cx.text_input(password).font_family("scion:secure") } else { cx.text("Done") }
        });
        (step, password)
    });
    rt.flush_mutations();
    password.set("hunter2".into());
    step.set(1);
    rt.flush_mutations();
    let saved = rt.snapshot_state(|_| None).to_bytes();
    assert!(!String::from_utf8_lossy(&saved).contains("hunter2"));
}

/// Rows by number, each with a note, in the order `rows` gives.
fn notes(rt: &mut Runtime, rows: &[u32]) -> (Signal<Vec<u32>>, std::rc::Rc<std::cell::RefCell<Vec<(u32, Signal<String>)>>>) {
    let made = std::rc::Rc::default();
    let out: std::rc::Rc<std::cell::RefCell<Vec<(u32, Signal<String>)>>> = std::rc::Rc::clone(&made);
    let rows = rt.build(|cx| {
        let open = cx.use_state(rows.to_vec());
        cx.keyed(ContainerKind::VStack, move || open.get(), move |cx, id: &u32| {
            let note = cx.use_state(String::new());
            out.borrow_mut().push((*id, note));
            cx.text_input(note)
        });
        open
    });
    rt.flush_mutations();
    (rows, made)
}

#[test]
fn a_child_is_found_by_its_key_and_one_that_opens_later_finds_its_state_then() {
    let mut rt = Runtime::new();
    let (_, made) = notes(&mut rt, &[1, 2, 3]);
    for (id, note) in &*made.borrow() {
        note.set(format!("note {id}"));
    }

    // Two of them, in another order. The third is not open, and the app is ended once more before it is.
    let mut rt = killed(rt);
    let (_, made) = notes(&mut rt, &[3, 1]);
    let texts = |made: &std::cell::RefCell<Vec<(u32, Signal<String>)>>| {
        made.borrow().iter().map(|(id, note)| (*id, note.get_untracked())).collect::<Vec<_>>()
    };
    assert_eq!(texts(&made), [(3, "note 3".into()), (1, "note 1".into())]);

    let mut rt = killed(rt);
    let (open, made) = notes(&mut rt, &[1]);
    open.set(vec![1, 2]);
    rt.flush_mutations();
    assert_eq!(texts(&made), [(1, "note 1".into()), (2, "note 2".into())]);

    // Closed and opened again, it is a new one.
    open.set(vec![1]);
    rt.flush_mutations();
    open.set(vec![1, 2]);
    rt.flush_mutations();
    // Only the last one is read: the ones before went with their children.
    let (id, note) = *made.borrow().last().unwrap();
    assert_eq!((id, note.get_untracked()), (2, String::new()), "what the user closed came back");
}

#[test]
fn a_place_that_is_not_the_same_one_keeps_what_the_app_gave_it() {
    let app = |rt: &mut Runtime, tasks: &[(&str, bool)], name: &str| {
        let tasks: Vec<_> = tasks.iter().map(|(_, done)| *done).collect();
        let made = rt.build(|cx| {
            let done: Vec<_> = tasks.into_iter().map(|done| cx.use_state(done)).collect();
            let name = cx.use_state(name.to_owned());
            cx.screen(|cx| {
                for done in &done {
                    cx.switch(*done);
                }
                cx.text_input(name);
            });
            (done, name)
        });
        rt.flush_mutations();
        made
    };
    let first = || {
        let mut rt = Runtime::new();
        let (done, name) = app(&mut rt, &[("a", false), ("b", false)], "Trip");
        done[1].set(true);
        name.set("Trip to Oslo".into());
        rt
    };
    let states = |(done, name): (Vec<Signal<bool>>, Signal<String>)| {
        (done.iter().map(|done| done.get_untracked()).collect::<Vec<_>>(), name.get_untracked())
    };

    let mut rt = killed(first());
    assert_eq!(states(app(&mut rt, &[("a", false), ("b", false)], "Trip")), (vec![false, true], "Trip to Oslo".into()));
    // A task was added in between, so what comes after the list is not where it was. (Rows in a loop are counted, as
    // hooks are. Give them a key, as `notes` does, when others can come between them.)
    let mut rt = killed(first());
    let (_, name) = app(&mut rt, &[("a", false), ("b", false), ("new", false)], "Trip");
    assert_eq!(name.get_untracked(), "Trip");
    // The second task was done on another phone, and undone here. It is done.
    let mut rt = killed(first());
    assert_eq!(states(app(&mut rt, &[("a", false), ("b", true)], "Trip")).0, [false, true]);
    // The trip was renamed on another phone. The form starts from what it is called now.
    let mut rt = killed(first());
    assert_eq!(states(app(&mut rt, &[("a", false), ("b", false)], "Norway")), (vec![false, true], "Norway".into()));
}

/// A builder computes from what it has just made: a calendar opens at the month of the day that is chosen.
#[test]
fn what_is_computed_right_after_is_computed_from_what_came_back() {
    let app = |rt: &mut Runtime| {
        rt.build(|cx| {
            let step = cx.use_state(0_u32);
            cx.restores(step);
            let doubled = cx.use_state(step.get_untracked() * 2);
            let built = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let steps = std::rc::Rc::clone(&built);
            cx.dynamic(ContainerKind::VStack, move || step.get(), move |cx, step| {
                steps.borrow_mut().push(*step);
                let answer = cx.use_state(String::new());
                cx.text_input(answer)
            });
            (step, doubled, built)
        })
    };
    let mut rt = Runtime::new();
    let (step, _, _) = app(&mut rt);
    rt.flush_mutations();
    step.set(3);
    rt.flush_mutations();
    let field = rt.nodes().find(|(_, node)| node.kind == scion_core::WidgetKind::TextInput).map(|(id, _)| id).unwrap();
    rt.enter_text(field, "blue");
    let mut rt = killed(rt);
    let (step, doubled, built) = app(&mut rt);
    rt.flush_mutations();
    assert_eq!((step.get_untracked(), doubled.get_untracked()), (3, 6));
    assert_eq!(*built.borrow(), [3], "the first step was not built on the way");
    assert!(rt.nodes().any(|(_, node)| node.text.as_deref() == Some("blue")), "the answer of the third step");
}

/// The form is in a sheet that is built when it opens. The app is ended twice before that.
#[test]
fn what_nobody_asked_for_yet_is_still_there_the_next_time() {
    let app = |rt: &mut Runtime| {
        let made = rt.build(|cx| {
            let (open, note) = (cx.use_state(false), cx.use_state(String::new()));
            cx.dynamic(ContainerKind::VStack, move || open.get(), move |cx, open| {
                if *open { cx.text_input(note) } else { cx.text("closed") }
            });
            (open, note)
        });
        rt.flush_mutations();
        made
    };
    let mut rt = Runtime::new();
    let (open, note) = app(&mut rt);
    open.set(true);
    rt.flush_mutations();
    note.set("milk".into());
    let mut rt = killed(rt);
    app(&mut rt);
    let mut rt = killed(rt);
    let (open, note) = app(&mut rt);
    assert_eq!(note.get_untracked(), "");
    open.set(true);
    rt.flush_mutations();
    assert_eq!(note.get_untracked(), "milk");
}

/// A handler may make signals too. They are not among those the builder makes in the next process.
#[test]
fn what_a_handler_made_moves_nothing() {
    let mut rt = Runtime::new();
    let name = form(&mut rt).name;
    name.set("Grace".into());
    let late = rt.create_signal(String::new());
    late.set("late".into());
    let mut rt = killed(rt);
    assert_eq!(form(&mut rt).name.get_untracked(), "Grace");
}

/// The same signals, over a switch to dark and the end of the process after it.
#[test]
fn a_switch_to_dark_in_between_costs_nothing() {
    let mut rt = Runtime::new();
    form(&mut rt).name.set("Grace".into());
    rt.set_viewport(Viewport { dark_mode: true, ..rt.viewport() });
    let mut dark = rt.successor();
    assert_eq!(form(&mut dark).name.get_untracked(), "Grace");
    drop(rt);
    let mut rt = killed(dark);
    let next = form(&mut rt);
    assert_eq!(next.name.get_untracked(), "Grace");

    // And in the other order: brought back, switched before a screen was opened, and opened then.
    let mut rt = Runtime::new();
    let (_, made) = notes(&mut rt, &[1, 2]);
    made.borrow()[1].1.set("note 2".into());
    let mut rt = killed(rt);
    notes(&mut rt, &[1]);
    rt.set_viewport(Viewport { dark_mode: true, ..rt.viewport() });
    let mut dark = rt.successor();
    let (open, made) = notes(&mut dark, &[1]);
    open.set(vec![1, 2]);
    dark.flush_mutations();
    assert_eq!(made.borrow()[1].1.get_untracked(), "note 2");
}

#[test]
fn a_page_comes_back_scrolled_to_where_it_was() {
    let app = |rt: &mut Runtime| {
        let made = rt.build(|cx| {
            let screen = cx.use_state(1_u32);
            let scrollers = std::rc::Rc::new(Cell::new(NodeId::default()));
            let out = std::rc::Rc::clone(&scrollers);
            cx.keyed(ContainerKind::VStack, move || vec![screen.get()], move |cx, _: &u32| {
                cx.vstack(|cx| {
                    cx.scroll_view(ScrollAxis::Horizontal, |_| {});
                    out.set(cx.scroll_view(ScrollAxis::Vertical, |_| {}).id());
                })
            });
            scrollers
        });
        rt.flush_mutations();
        made.get()
    };
    let mut rt = Runtime::new();
    let page = app(&mut rt);
    let mut rt = killed_with(rt, |id| (id == page).then_some((0.0, 340.0)));
    let page = app(&mut rt);
    assert_eq!(rt.take_scroll_backs(), [(page, 0.0, 340.0)]);
    assert!(rt.take_scroll_backs().is_empty(), "once");
}

#[test]
fn text_from_another_build_or_from_nowhere_is_left_alone() {
    let mut rt = Runtime::new();
    form(&mut rt).name.set("Grace".into());
    let saved = rt.snapshot_state(|_| None);
    for (key, value) in [("scion:build", "another"), ("scion:build", ""), ("scion:screens", "4:oops")] {
        let mut other = saved.clone();
        other.insert(key, value);
        let mut rt = Runtime::new();
        rt.restore_state(&other);
        assert_eq!(form(&mut rt).name.get_untracked(), "Ada", "{key}={value}");
    }
}
