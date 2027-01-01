//! A value comes back only where it is certain whose it is. Everywhere else the screen starts afresh and says so: an empty
//! form is never wrong, and somebody else's number in a field can cost a person their money.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use scion_core::{
    ContainerKind, NodeId, Runtime, Signal, StateSnapshot, TextContent, UiContext, Viewport, after_ms, signed_out,
    take_rebuild_request,
};

fn ended(rt: Runtime) -> Runtime {
    let saved = rt.snapshot_state(|_| None).to_bytes();
    drop(rt);
    let mut next = Runtime::new();
    next.restore_state(&StateSnapshot::from_bytes(&saved).unwrap());
    next
}

fn dark(mut rt: Runtime) -> Runtime {
    rt.set_viewport(Viewport { dark_mode: !rt.viewport().dark_mode, ..rt.viewport() });
    rt.successor()
}

fn written(rt: &Runtime) -> String {
    String::from_utf8_lossy(&rt.snapshot_state(|_| None).to_bytes()).into_owned()
}

/// What a form is made of today.
#[derive(Clone, Copy, Debug)]
struct Shape {
    /// Fields that a switch of the server adds and takes away.
    has: [bool; 5],
    /// Fields that one line makes, as a helper does that is called for each.
    rows: usize,
    /// A box that is marked private, and whether its field is there.
    asks_tax: bool,
}

struct Form {
    fields: [Option<Signal<String>>; 5],
    rows: Vec<Signal<String>>,
    tax: Rc<Cell<Option<Signal<String>>>>,
    asks_tax: Signal<bool>,
}

fn row(cx: &mut UiContext<'_>) -> Signal<String> {
    cx.use_state(String::new())
}

fn form(rt: &mut Runtime, shape: Shape) -> Form {
    let form = rt.build(|cx| {
        let fields = [
            shape.has[0].then(|| cx.use_state(String::new())),
            shape.has[1].then(|| cx.use_state(String::new())),
            shape.has[2].then(|| cx.use_state(String::new())),
            shape.has[3].then(|| cx.use_state(String::new())),
            shape.has[4].then(|| cx.use_state(String::new())),
        ];
        let rows: Vec<_> = (0..shape.rows).map(|_| row(cx)).collect();
        let asks_tax = cx.use_state(shape.asks_tax);
        cx.never_restores(asks_tax);
        let tax = Rc::new(Cell::new(None));
        let (out, shown) = (Rc::clone(&tax), rows.clone());
        cx.vstack(move |cx| {
            for (n, field) in fields.into_iter().enumerate() {
                let Some(field) = field else { continue };
                // The last one is a passcode.
                if n == 4 { cx.text_input(field).content_type(TextContent::OneTimeCode); } else { cx.text_input(field); }
            }
            for row in shown {
                cx.text_input(row);
            }
            cx.vstack(move |cx| {
                cx.dynamic(ContainerKind::VStack, move || asks_tax.get(), move |cx, asks| {
                    if !*asks {
                        return cx.text("Nothing to declare");
                    }
                    let tax = cx.use_state(String::new());
                    out.set(Some(tax));
                    cx.text_input(tax)
                });
            })
            .private();
        });
        Form { fields, rows, tax, asks_tax }
    });
    rt.flush_mutations();
    form
}

/// The same sequence on every machine.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % sides) as usize
    }
}

/// One life of a form whose fields come and go. Everything typed names the field it was typed for. Answers how often
/// something came back, and how often a form started afresh.
fn live(seed: u64) -> (u32, u32) {
    let mut dice = Dice(seed);
    let mut shape = Shape { has: [true; 5], rows: 2, asks_tax: false };
    let mut rt = Runtime::new();
    let mut app = form(&mut rt, shape);
    let (mut kept, mut afresh, mut lived) = (0, 0, Vec::new());
    for step in 0..30 {
        let what = dice.roll(10);
        lived.push(what);
        match what {
            0..=2 => {
                let n = dice.roll(5);
                if let Some(field) = app.fields[n] {
                    field.set(format!("{}{n}:{step}", if n == 4 { "s3cret" } else { "field" }));
                }
            }
            3 => {
                let n = dice.roll(app.rows.len().max(1) as u64);
                if let Some(row) = app.rows.get(n) {
                    row.set(format!("row{n}:{step}"));
                }
            }
            4 => {
                shape.asks_tax = !shape.asks_tax;
                app.asks_tax.set(shape.asks_tax);
                rt.flush_mutations();
                if let Some(tax) = app.tax.get().filter(|_| shape.asks_tax) {
                    tax.set(format!("s3cret-tax:{step}"));
                }
            }
            // The data has changed: seen the next time the form is built.
            5 => shape.has[dice.roll(5)] ^= true,
            6 => shape.rows = dice.roll(4),
            _ => {
                let held = |app: &Form| {
                    let all = app.fields.iter().flatten().chain(&app.rows);
                    all.map(|field| field.get_untracked()).collect::<Vec<_>>()
                };
                let before = held(&app);
                rt = if what == 7 { ended(rt) } else { dark(rt) };
                app = form(&mut rt, shape);
                let now = held(&app);
                let came = now.iter().filter(|text| !text.is_empty()).count();
                let had = before.iter().filter(|text| !text.is_empty() && !text.starts_with("s3cret")).count();
                kept += came as u32;
                // Whole or not at all. That it started afresh is said until the screen is closed, so it says nothing
                // about this time when it was true before.
                assert!(came == 0 || came >= had, "life {seed}, {lived:?}: half a form: {before:?} -> {now:?}");
                if came < had {
                    afresh += 1;
                    assert!(rt.started_afresh(), "life {seed}, {lived:?}: lost without a word: {before:?} -> {now:?}");
                }
            }
        }
        rt.flush_mutations();
        for (n, field) in app.fields.iter().enumerate() {
            let text = field.map(Signal::get_untracked).unwrap_or_default();
            let own = if n == 4 { "s3cret4:" } else { ["field0:", "field1:", "field2:", "field3:"][n] };
            assert!(text.is_empty() || text.starts_with(own), "life {seed}, {lived:?}: field {n} holds {text}");
        }
        for (n, row) in app.rows.iter().enumerate() {
            let text = row.get_untracked();
            assert!(text.is_empty() || text.starts_with(&format!("row{n}:")), "life {seed}, {lived:?}: row {n} holds {text}");
        }
        assert!(!written(&rt).contains("s3cret"), "life {seed}, {lived:?}: a secret is written down");
    }
    (kept, afresh)
}

#[test]
fn no_life_of_a_form_gives_a_value_to_another_field_or_half_of_it_back() {
    let (mut kept, mut afresh) = (0, 0);
    for seed in 1..=1_500 {
        let (back, refused) = live(seed);
        (kept, afresh) = (kept + back, afresh + refused);
    }
    assert!(kept > 2_000 && afresh > 500, "{kept} values came back and {afresh} forms started afresh: this shows little");
}

/// Two rows that a helper makes are certain as long as it makes two. A form must not empty itself at sunset.
#[test]
fn a_helper_that_is_called_twice_keeps_its_rows_in_the_dark() {
    let shape = Shape { has: [true, true, false, false, true], rows: 2, asks_tax: false };
    let mut rt = Runtime::new();
    let app = form(&mut rt, shape);
    app.fields[4].unwrap().set("1234".into());
    app.rows[1].set("second".into());
    let mut rt = dark(rt);
    let app = form(&mut rt, shape);
    assert_eq!(app.fields[4].unwrap().get_untracked(), "1234", "the passcode is still in its own field");
    assert_eq!(app.rows.iter().map(|row| row.get_untracked()).collect::<Vec<_>>(), ["", "second"]);
    assert!(!rt.started_afresh());
    // One more row, and nobody knows which is which.
    let mut rt = dark(rt);
    let app = form(&mut rt, Shape { rows: 3, ..shape });
    assert!(rt.started_afresh() && app.rows.iter().all(|row| row.get_untracked().is_empty()));
    assert_eq!(app.fields[4].unwrap().get_untracked(), "", "whole or not at all");
}

/// The refusal comes in the middle of the build. What is built after it has nothing to give back either.
#[test]
fn a_form_that_is_refused_half_way_is_empty_to_its_end() {
    thread_local! {
        /// A signal can be written while there is an app.
        static IS_OPEN: Cell<bool> = const { Cell::new(true) };
    }
    struct Noisy(Signal<u32>);
    impl Drop for Noisy {
        fn drop(&mut self) {
            if IS_OPEN.get() {
                self.0.update(|times| *times += 1);
            }
        }
    }
    let app = |rt: &mut Runtime, most: f32| {
        let made = rt.build(|cx| {
            let gone = cx.use_state(0_u32);
            let volume = cx.use_state(0.0_f32);
            // Taken back while the store is busy: what it holds writes a signal when it goes.
            let noisy = cx.use_state(Some(Rc::new(Noisy(gone))));
            let after = cx.use_state(String::new());
            cx.vstack(|cx| {
                cx.slider(volume, 0.0..=most);
                cx.text_input(after);
            });
            let last = cx.use_state(String::from("start"));
            (volume, noisy, after, last)
        });
        rt.flush_mutations();
        made
    };
    let mut rt = Runtime::new();
    let (volume, noisy, after, last) = app(&mut rt, 10.0);
    volume.set(8.0);
    after.set("typed".into());
    last.set("written by the app".into());
    noisy.with_untracked(|held| assert!(held.is_some()));
    let mut rt = dark(rt);
    let (volume, _, after, last) = app(&mut rt, 5.0);
    let now = (volume.get_untracked(), after.get_untracked(), last.get_untracked());
    // Before anything can fail: a second panic on the way out would end the process, and nobody would read which test it was.
    IS_OPEN.set(false);
    assert!(rt.started_afresh());
    assert_eq!(now, (0.0, String::new(), "start".into()));
}

/// Nobody touched the account, and the amount was typed for it. In the dark the app starts from another one.
#[test]
fn a_start_that_changed_in_the_dark_costs_what_was_typed_beside_it() {
    let app = |rt: &mut Runtime, account: &str| {
        let made = rt.build(|cx| {
            let (from, amount) = (cx.use_state(account.to_owned()), cx.use_state(String::new()));
            cx.restores(from);
            cx.text_input(amount);
            (from, amount)
        });
        rt.flush_mutations();
        made
    };
    let mut rt = Runtime::new();
    app(&mut rt, "Everyday").1.set("50".into());
    let mut rt = dark(rt);
    let (from, amount) = app(&mut rt, "Business");
    assert_eq!((from.get_untracked().as_str(), amount.get_untracked().as_str()), ("Business", ""));
    assert!(rt.started_afresh());
}

/// Two lists with the same keys and the same kind of row. The first was not there when something was typed in the second.
#[test]
fn what_was_typed_in_one_list_is_not_given_to_another() {
    let app = |rt: &mut Runtime, has_first: bool| {
        let made = Rc::new(RefCell::new(Vec::new()));
        let (first, second) = (Rc::clone(&made), Rc::clone(&made));
        rt.build(|cx| {
            cx.vstack(|cx| {
                if has_first {
                    cx.keyed(ContainerKind::VStack, || vec![7_u32], move |cx, _| {
                        let note = row(cx);
                        first.borrow_mut().push(("first", note));
                        cx.text_input(note)
                    });
                }
                cx.keyed(ContainerKind::VStack, || vec![7_u32], move |cx, _| {
                    let note = row(cx);
                    second.borrow_mut().push(("second", note));
                    cx.text_input(note)
                });
            });
        });
        rt.flush_mutations();
        made
    };
    for next in [ended, dark] {
        let mut rt = Runtime::new();
        app(&mut rt, false).borrow()[0].1.set("typed".into());
        let mut rt = next(rt);
        let now: Vec<_> = app(&mut rt, true).borrow().iter().map(|(list, note)| (*list, note.get_untracked())).collect();
        assert_eq!(now, [("first", String::new()), ("second", "typed".into())]);
    }
}

/// On the 12th the 13th was picked. On the 13th the screen would start from that day anyway, and it is a choice all the same:
/// an effect that runs for the first time does not write over it.
#[test]
fn a_choice_that_is_the_suggestion_of_today_by_now_is_still_a_choice() {
    let app = |rt: &mut Runtime, today: u32| {
        let day = rt.build(|cx| {
            let day = cx.use_state(today);
            cx.restores_over(day);
            cx.use_effect(move || day.set(0));
            day
        });
        rt.flush_mutations();
        day
    };
    let mut rt = Runtime::new();
    app(&mut rt, 12).set(13);
    rt.flush_mutations();
    let mut rt = ended(rt);
    assert_eq!(app(&mut rt, 13).get_untracked(), 13);
}

/// Everything in a box that is private is a secret: what is built later, what a switch or a slider is bound to, and a
/// control that is marked itself.
#[test]
fn a_private_box_covers_what_a_control_in_it_is_bound_to() {
    let mut rt = Runtime::new();
    let (dose, well, plain, own) = rt.build(|cx| {
        let (dose, well, plain) = (cx.use_state(0.0_f32), cx.use_state(false), cx.use_state(String::new()));
        let own = cx.use_state(0.0_f32);
        cx.vstack(|cx| {
            cx.vstack(|cx| {
                cx.slider(dose, 0.0..=100.0);
                cx.switch(well);
            })
            .private();
            cx.slider(own, 0.0..=100.0).private();
            cx.text_input(plain);
        });
        (dose, well, plain, own)
    });
    rt.flush_mutations();
    dose.set(37.25);
    own.set(41.75);
    well.set(true);
    plain.set("a note".into());
    let left = written(&rt);
    assert!(left.contains("a note") && !left.contains("37.25") && !left.contains("41.75"), "{left}");
    assert!(!left.contains("true"), "the switch is a secret as well: {left}");
}

/// A sign-out in a tap: what the tap asked for before and after it, and a task that was woken in the same frame.
#[test]
fn nothing_that_was_asked_for_in_the_frame_of_a_sign_out_happens_to_the_next_person() {
    let ran = Rc::new(RefCell::new(Vec::new()));
    let mut rt = Runtime::new();
    let out = Rc::clone(&ran);
    let button = rt.build(|cx| {
        let mut button = NodeId::default();
        cx.vstack(|cx| {
            let out = Rc::clone(&out);
            button = cx
                .button("Sign out")
                .on_tap(move || {
                    let (before, after) = (Rc::clone(&out), Rc::clone(&out));
                    after_ms(10, move || before.borrow_mut().push("asked before"));
                    let _ = signed_out();
                    after_ms(10, move || after.borrow_mut().push("asked after"));
                })
                .id();
        });
        button
    });
    rt.flush_mutations();
    assert!(rt.tap(button) && take_rebuild_request());
    let mut next = rt.successor();
    next.build(|cx| { cx.text("Sign in"); });
    drop(rt);
    for _ in 0..3 {
        next.flush_mutations();
        next.advance_clock(100);
    }
    assert!(ran.borrow().is_empty(), "{:?}", ran.borrow());
}
