//! What the user left on a screen is there again in the next process, and nothing else is: no secret, nothing the app
//! computes, and nothing in a place that is no longer the same one.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use scion_core::{ContainerKind, LeftOut, NodeId, Runtime, ScrollAxis, Signal, StateSnapshot, TextContent, Viewport};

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
    first.code.set("code-4711".into());
    first.card.set("card-4242".into());
    first.news.set(true);
    first.volume.set(0.8);
    first.computed.set(0.9);
    first.chosen.set(Some(7));
    let saved = String::from_utf8_lossy(&rt.snapshot_state(|_| None).to_bytes()).into_owned();
    for secret in ["hunter2", "code-4711", "card-4242"] {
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

/// The notes that were built, by the number of their row.
type Notes = RefCell<Vec<(u32, Signal<String>)>>;

/// Rows by number, each with a note, in the order `rows` gives.
fn notes(rt: &mut Runtime, rows: &[u32]) -> (Signal<Vec<u32>>, Rc<Notes>) {
    let made = Rc::<Notes>::default();
    let out = Rc::clone(&made);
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
    let texts = |made: &Notes| {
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

/// The reader's case: a switch that was turned on elsewhere puts a field in front of the others. The amount went into the
/// voucher, and the recipient into the amount.
#[test]
fn a_field_in_front_moves_no_value_to_another_one() {
    let app = |rt: &mut Runtime, with_voucher: bool| {
        let made = rt.build(|cx| {
            let voucher = with_voucher.then(|| cx.use_state(String::new()));
            let amount = cx.use_state(String::new());
            let to = cx.use_state(String::new());
            cx.screen(|cx| {
                for field in voucher.into_iter().chain([amount, to]) {
                    cx.text_input(field);
                }
            });
            (voucher, amount, to)
        });
        rt.flush_mutations();
        made
    };
    let mut rt = Runtime::new();
    let (_, amount, to) = app(&mut rt, false);
    amount.set("50".into());
    to.set("DE89 ADA".into());
    let mut rt = killed(rt);
    let (voucher, amount, to) = app(&mut rt, true);
    let texts = [voucher.unwrap(), amount, to].map(Signal::get_untracked);
    assert_eq!(texts, ["", "50", "DE89 ADA"]);
}

/// An amount for each person, made in a loop, and a note. One person went and another came.
#[test]
fn a_loop_gives_nothing_back_and_the_screen_starts_afresh() {
    let app = |rt: &mut Runtime, people: &[&str]| {
        let made = rt.build(|cx| {
            let amounts: Vec<_> = people.iter().map(|_| cx.use_state(String::new())).collect();
            let note = cx.use_state(String::new());
            let rows = amounts.clone();
            cx.screen(move |cx| {
                for amount in rows {
                    cx.text_input(amount);
                }
                cx.text_input(note);
            });
            (amounts, note)
        });
        rt.flush_mutations();
        made
    };
    // From three to three, and from one to three: the second time the loop shows only when it is built again.
    for before in [&["Ada", "Bob", "Cy"][..], &["Ada"]] {
        let mut rt = Runtime::new();
        let (amounts, note) = app(&mut rt, before);
        amounts[0].set("500".into());
        note.set("for the trip".into());
        let mut rt = killed(rt);
        let (amounts, note) = app(&mut rt, &["Bob", "Cy", "Dan"]);
        assert!(amounts.iter().all(|amount| amount.get_untracked().is_empty()), "Ada's money is somebody else's");
        assert_eq!(note.get_untracked(), "", "half of the form came back");
        assert!(rt.started_afresh(), "and nobody was told");
    }
    // Rows that nobody touched cost nothing.
    let mut rt = Runtime::new();
    app(&mut rt, &["Ada", "Bob"]).1.set("for the trip".into());
    let mut rt = killed(rt);
    assert_eq!(app(&mut rt, &["Ada", "Bob"]).1.get_untracked(), "for the trip");
    assert!(!rt.started_afresh());
}

/// What a screen was built with: its two fields, and whether it said that it starts afresh.
type Built = Rc<RefCell<Vec<(u32, Signal<String>, Signal<String>, bool)>>>;

/// Screens as a router makes them: a merchant, and in a part of its own a date that starts as `today`.
fn screens(rt: &mut Runtime, open: &[u32], today: &str) -> (Signal<Vec<u32>>, Built) {
    let built = Built::default();
    let (out, today) = (Rc::clone(&built), today.to_owned());
    let open = rt.build(|cx| {
        let open = cx.use_state(open.to_vec());
        cx.keyed(ContainerKind::ZStack, move || open.get(), move |cx, id: &u32| {
            cx.restore_screen(format!("0.{id}"), || true);
            let afresh = cx.started_afresh();
            let merchant = cx.use_state(String::new());
            let (out, today, id) = (Rc::clone(&out), today.clone(), *id);
            cx.vstack(move |cx| {
                cx.text_input(merchant);
                cx.dynamic(ContainerKind::VStack, || 0_u32, move |cx, _| {
                    let date = cx.use_state(today.clone());
                    out.borrow_mut().push((id, merchant, date, afresh));
                    cx.text_input(date)
                });
            })
        });
        open
    });
    rt.flush_mutations();
    (open, built)
}

/// The date was chosen before midnight, and starts from another day now. Merchant and amount came back, and today's date.
#[test]
fn a_screen_comes_back_whole_or_not_at_all_and_says_so() {
    let mut rt = Runtime::new();
    let (_, built) = screens(&mut rt, &[1, 2], "12 December");
    for (id, merchant, date, _) in &*built.borrow() {
        merchant.set(format!("Blue Bottle {id}"));
        if *id == 1 {
            date.set("2 January".into());
        }
    }
    let saved = rt.snapshot_state(|_| None);
    drop(rt);
    let last = |built: &Built, id: u32| {
        let built = built.borrow();
        let (_, merchant, date, afresh) = built.iter().rev().find(|screen| screen.0 == id).unwrap();
        (merchant.get_untracked(), date.get_untracked(), *afresh)
    };

    let mut rt = Runtime::new();
    rt.restore_state(&saved);
    let (_, built) = screens(&mut rt, &[1, 2], "12 December");
    assert_eq!(last(&built, 1), ("Blue Bottle 1".into(), "2 January".into(), false));
    drop(rt);

    let mut rt = Runtime::new();
    rt.restore_state(&saved);
    let (open, built) = screens(&mut rt, &[1], "13 December");
    assert_eq!(last(&built, 1), (String::new(), "13 December".into(), true));
    let fields = rt.nodes().filter(|(_, node)| node.kind == scion_core::WidgetKind::TextInput).count();
    assert_eq!(fields, 2, "the first try is still there");
    // Nobody had touched the date of the other one. It is another one now all the same, and what is typed beside it may
    // have been typed because of it.
    open.set(vec![1, 2]);
    rt.flush_mutations();
    assert_eq!(last(&built, 2), (String::new(), "13 December".into(), true));
    drop(rt);

    let mut rt = Runtime::new();
    rt.restore_state(&saved);
    let (open, built) = screens(&mut rt, &[1], "12 December");
    open.set(vec![1, 2]);
    rt.flush_mutations();
    assert_eq!(last(&built, 2), ("Blue Bottle 2".into(), "12 December".into(), false), "opened later, over the same start");
}

/// Off at first, turned on and stored. A refresh in the background stored off again.
#[test]
fn a_setting_the_app_stores_is_what_is_stored() {
    let stored = Rc::new(Cell::new(false));
    let app = |rt: &mut Runtime| {
        let (start, write) = (stored.get(), Rc::clone(&stored));
        let on = rt.build(|cx| {
            let on = cx.use_state(start);
            cx.never_restores(on);
            cx.switch(on);
            cx.use_effect(move || write.set(on.get()));
            on
        });
        rt.flush_mutations();
        on
    };
    let mut rt = Runtime::new();
    let on = app(&mut rt);
    on.set(true);
    rt.flush_mutations();
    assert!(stored.get());
    let mut rt = killed(rt);
    stored.set(false);
    assert!(!app(&mut rt).get_untracked() && !stored.get(), "the old one was put over it, and stored");
}

struct Cart;
impl scion_core::Bloc for Cart {
    type State = String;
    type Event = ();
    fn reduce(_: &mut String, (): ()) -> scion_core::Effect<()> {
        scion_core::Effect::none()
    }
}

/// Android ends an app that hands over more than a megabyte, whatever part of it is large.
#[test]
fn too_much_of_one_thing_costs_that_thing_and_the_app_hears_of_it() {
    let app = |rt: &mut Runtime, text: usize| {
        let cart = rt.create_store::<Cart>("x".repeat(text));
        rt.persist_store("cart", cart, String::clone, |saved| Some(saved.to_owned()));
        notes(rt, &[1, 2]).1
    };
    let mut rt = Runtime::new();
    let made = app(&mut rt, 2_000_000);
    made.borrow()[0].1.set("short".into());
    let size = rt.snapshot_state(|_| None).to_bytes().len();
    assert!(size < 1000, "{size} bytes");
    let mut rt = killed(rt);
    assert_eq!(rt.left_out(), [LeftOut::Store("cart".into())]);
    assert_eq!(app(&mut rt, 1).borrow()[0].1.get_untracked(), "short");
}

/// A field and rows with a note each, all of them typed in. On a screen as a router makes it, or without one.
fn sheet(rt: &mut Runtime, rows: u32, is_routed: bool) -> (Signal<String>, Rc<Notes>, Rc<Cell<bool>>) {
    let (made, field, afresh) = (Rc::<Notes>::default(), Rc::new(Cell::new(None)), Rc::new(Cell::new(false)));
    let (out, field_out, afresh_out) = (Rc::clone(&made), Rc::clone(&field), Rc::clone(&afresh));
    rt.build(move |cx| {
        cx.keyed(ContainerKind::ZStack, || vec![0_u32], move |cx, _| {
            if is_routed {
                cx.restore_screen("0.sheet".into(), || true);
            }
            afresh_out.set(cx.started_afresh());
            out.borrow_mut().clear();
            let title = cx.use_state(String::new());
            field_out.set(Some(title));
            let out = Rc::clone(&out);
            cx.vstack(move |cx| {
                cx.text_input(title);
                cx.keyed(ContainerKind::VStack, move || (0..rows).collect(), move |cx, id: &u32| {
                    let note = cx.use_state(String::new());
                    out.borrow_mut().push((*id, note));
                    cx.text_input(note)
                });
            })
        });
    });
    rt.flush_mutations();
    (field.get().unwrap(), made, afresh)
}

/// The last number of typed rows that there is room for comes back whole. With one more nothing of that screen does, and
/// the app hears of it.
#[test]
fn at_the_limit_a_screen_comes_back_whole_and_one_row_later_not_at_all() {
    for is_routed in [true, false] {
        let next = |rows: u32| {
            let mut rt = Runtime::new();
            let (title, notes, _) = sheet(&mut rt, rows, is_routed);
            title.set("Groceries".into());
            notes.borrow().iter().for_each(|(id, note)| note.set(format!("typed {id:04}")));
            killed(rt)
        };
        let (mut fits, mut is_too_much) = (1, 4000);
        assert!(!next(is_too_much).left_out().is_empty(), "there is no limit");
        while is_too_much - fits > 1 {
            let rows = u32::midpoint(fits, is_too_much);
            if next(rows).left_out().is_empty() { fits = rows } else { is_too_much = rows }
        }
        println!("{fits} typed rows fit, with a router: {is_routed}");
        assert!(fits >= 1300, "only {fits} rows fit");

        let mut rt = next(fits);
        let (title, notes, afresh) = sheet(&mut rt, fits, is_routed);
        assert_eq!(title.get_untracked(), "Groceries");
        assert!(notes.borrow().iter().all(|(id, note)| note.get_untracked() == format!("typed {id:04}")));
        assert_eq!(notes.borrow().len(), fits as usize);
        assert!(!afresh.get() && !rt.started_afresh());

        let mut rt = next(fits + 1);
        assert_eq!(rt.left_out(), [LeftOut::Screen(is_routed.then(|| "0.sheet".into()))]);
        let (title, notes, afresh) = sheet(&mut rt, fits + 1, is_routed);
        assert_eq!(title.get_untracked(), "", "half of it came back");
        assert!(notes.borrow().iter().all(|(_, note)| note.get_untracked().is_empty()), "half of it came back");
        assert!(afresh.get(), "the screen was not told");
    }
}

/// The name of a screen, what it holds, and whether it said that it starts afresh.
type Named = Rc<RefCell<Vec<(String, Signal<String>, bool)>>>;

/// Screens as a router makes them, by their names.
fn named(rt: &mut Runtime, open: &[&str]) -> Named {
    let built = Named::default();
    let (out, open) = (Rc::clone(&built), open.iter().map(|name| (*name).to_owned()).collect::<Vec<String>>());
    rt.build(move |cx| {
        cx.keyed(ContainerKind::ZStack, move || open.clone(), move |cx, name: &String| {
            cx.restore_screen(name.clone(), || true);
            let note = cx.use_state(String::new());
            out.borrow_mut().push((name.clone(), note, cx.started_afresh()));
            cx.text_input(note)
        });
    });
    rt.flush_mutations();
    built
}

/// The names of the screens alone are too much, so nothing of any screen is kept. One that comes back empty must not deny it,
/// also when it is opened only after the process has ended once more. One that held nothing says nothing.
#[test]
fn each_screen_says_it_when_no_screen_could_be_kept() {
    let long = "n".repeat(210_000);
    let all = ["0.form", &*long, "0.untouched"];
    let mut rt = Runtime::new();
    for (name, note, _) in &*named(&mut rt, &all).borrow() {
        if name != "0.untouched" {
            note.set("typed".into());
        }
    }
    let mut rt = killed(rt);
    assert_eq!(rt.left_out(), [LeftOut::Screen(None)]);
    let told = |rt: &mut Runtime, open: &[&str]| -> Vec<bool> {
        named(rt, open).borrow().iter().inspect(|(_, note, _)| assert_eq!(note.get_untracked(), "")).map(|(_, _, told)| *told).collect()
    };
    assert_eq!(told(&mut rt, &["0.untouched"]), [false]);
    // The others wait, such as in a tab that is not open, and the process ends again.
    let mut rt = killed(rt);
    assert_eq!(told(&mut rt, &all), [true, true, false]);
    let mut rt = killed(rt);
    assert_eq!(told(&mut rt, &all), [false; 3], "once: nothing was typed since");
}

/// The same for what another build of the app has left.
#[test]
fn a_screen_of_another_build_says_it_after_a_second_end_too() {
    let mut rt = Runtime::new();
    named(&mut rt, &["0.form", "0.home"]).borrow()[0].1.set("typed".into());
    let mut saved = rt.snapshot_state(|_| None);
    saved.insert("scion:build", "another");
    let mut rt = Runtime::new();
    rt.restore_state(&saved);
    named(&mut rt, &["0.home"]);
    let mut rt = killed(rt);
    assert_eq!(named(&mut rt, &["0.home", "0.form"]).borrow().iter().map(|screen| screen.2).collect::<Vec<_>>(), [false, true]);
}

/// The app is built again for the dark. What the last process could not keep is still true.
#[test]
fn what_was_left_out_is_still_known_after_the_switch_to_dark() {
    let app = |rt: &mut Runtime, text: usize| {
        let cart = rt.create_store::<Cart>("x".repeat(text));
        rt.persist_store("cart", cart, String::clone, |saved| Some(saved.to_owned()));
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.text("Cart");
            });
        });
        rt.flush_mutations();
    };
    let mut rt = Runtime::new();
    app(&mut rt, 2_000_000);
    let mut rt = killed(rt);
    app(&mut rt, 1);
    assert_eq!(rt.left_out(), [LeftOut::Store("cart".into())]);
    rt.set_viewport(Viewport { dark_mode: true, ..rt.viewport() });
    assert!(rt.needs_restyle());
    assert_eq!(rt.successor().left_out(), [LeftOut::Store("cart".into())]);
}

/// A long text that was made short: what it started as does not count, and costs its neighbour nothing.
#[test]
fn what_a_long_text_started_as_is_not_written() {
    let app = |rt: &mut Runtime| {
        rt.build(|cx| {
            let novel = cx.use_state("n".repeat(300_000));
            let name = cx.use_state(String::new());
            cx.screen(|cx| {
                cx.rich_text_input(novel);
                cx.text_input(name);
            });
            (novel, name)
        })
    };
    let mut rt = Runtime::new();
    let (novel, name) = app(&mut rt);
    novel.set("short".into());
    name.set("Ada".into());
    let mut rt = killed(rt);
    let (novel, name) = app(&mut rt);
    assert_eq!((novel.get_untracked(), name.get_untracked()), ("short".into(), "Ada".into()));
}

/// A builder computes from what it has just made: a calendar opens at the month of the day that is chosen.
#[test]
fn what_is_computed_right_after_is_computed_from_what_came_back() {
    let app = |rt: &mut Runtime| {
        rt.build(|cx| {
            let step = cx.use_state(0_u32);
            cx.restores(step);
            let doubled = cx.use_state(step.get_untracked() * 2);
            let built = Rc::new(RefCell::new(Vec::new()));
            let steps = Rc::clone(&built);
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
            let scrollers = Rc::new(Cell::new(NodeId::default()));
            let out = Rc::clone(&scrollers);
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

#[test]
fn what_was_chosen_over_a_suggestion_outlives_the_suggestion() {
    let app = |rt: &mut Runtime, today: u32| {
        rt.build(|cx| {
            let (day, note) = (cx.use_state(today), cx.use_state(String::new()));
            cx.restores_over(day);
            cx.text_input(note);
            (day, note)
        })
    };
    let evening = |day: Option<u32>| {
        let mut rt = Runtime::new();
        let (picked, note) = app(&mut rt, 12);
        note.set("lunch".into());
        if let Some(day) = day {
            picked.set(day);
        }
        // The phone goes dark in between, and the tree is built over what was chosen.
        rt.set_viewport(Viewport { dark_mode: true, ..rt.viewport() });
        let mut rt = rt.successor();
        app(&mut rt, 12);
        let mut rt = killed(rt);
        let (day, note) = app(&mut rt, 13);
        (day.get_untracked(), note.get_untracked())
    };
    assert_eq!(evening(None), (13, "lunch".into()), "nobody chose a day, so it is today's");
    assert_eq!(evening(Some(3)), (3, "lunch".into()));
}

/// Which one is chosen, and a panel over all screens that is open while one is. The app keeps no screen with anything in
/// it, and what is around the screens is still no form.
#[test]
fn what_is_around_the_screens_stands_for_itself() {
    let app = |rt: &mut Runtime| {
        rt.build(|cx| {
            let (chosen, open) = (cx.use_state(None::<u32>), cx.use_state(false));
            cx.restores(chosen);
            if chosen.get_untracked().is_some() {
                open.set(true);
            }
            cx.restores(open);
            cx.keyed(ContainerKind::VStack, || vec![1_u32], |cx, _| {
                cx.restore_screen("home".into(), || true);
                cx.text("Home")
            });
            (chosen, open)
        })
    };
    let mut rt = Runtime::new();
    let (chosen, open) = app(&mut rt);
    rt.flush_mutations();
    chosen.set(Some(2));
    open.set(true);
    let mut rt = killed(rt);
    let (chosen, open) = app(&mut rt);
    assert_eq!((chosen.get_untracked(), open.get_untracked()), (Some(2), true));
}
