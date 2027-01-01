//! A number that somebody typed is the same number after the region of the phone has changed, in the running app and in the
//! next one. The same text would be another: 1.800 is almost two where the point is the decimal sign, and a thousand eight
//! hundred where it stands between thousands.

use scion_core::StateSnapshot;
use scion_core::region::{Region, region, set_region};
use scion_ui::prelude::*;

fn boston() -> Region {
    Region::default()
}

fn vienna() -> Region {
    Region { decimal: ',', grouping: Some('.'), ..Region::default() }
}

#[derive(Clone, Copy, Debug)]
enum Made { ByItsRule, ByName, WithoutAField }

/// A note, and a number that starts empty or from an amount.
fn app(rt: &mut Runtime, made: Made, filled: Option<i64>) -> (Signal<String>, Signal<String>) {
    let signals = rt.build(|cx| {
        let note = cx.use_state(String::new());
        let initial = filled.map_or_else(String::new, |minor| region().plain_amount(minor, 2));
        let number = match made {
            Made::ByItsRule => Field::new(cx, initial, vec![Rule::number("A number, please")]).value,
            Made::ByName => {
                let is_amount = |typed: &str| region().read_amount(typed, 3).is_some();
                Field::for_number(cx, initial, vec![Rule::custom(is_amount, "An amount, please")]).value
            }
            Made::WithoutAField => {
                let number = cx.use_state(initial);
                cx.restores_number(number);
                number
            }
        };
        cx.screen(|cx| {
            cx.text_input(note);
            cx.text_input(number);
        });
        (note, number)
    });
    rt.flush_mutations();
    signals
}

/// The app that is built again, or the next process, in `there`.
fn goes_on(rt: &mut Runtime, is_new_process: bool, there: Region, build: impl FnOnce(&mut Runtime) -> (Signal<String>, Signal<String>)) -> (String, String) {
    let left = is_new_process.then(|| rt.snapshot_state(|_| None).to_bytes());
    set_region(there);
    let mut next = match left {
        Some(left) => {
            let mut next = Runtime::new();
            next.restore_state(&StateSnapshot::from_bytes(&left).expect("what was saved"));
            next
        }
        None => {
            rt.set_viewport(Viewport { dark_mode: !rt.viewport().dark_mode, ..rt.viewport() });
            rt.successor()
        }
    };
    let (note, number) = build(&mut next);
    (note.get_untracked(), number.get_untracked())
}

#[test]
fn a_number_stays_the_number_it_was() {
    for made in [Made::ByItsRule, Made::ByName, Made::WithoutAField] {
        for filled in [None, Some(1_250)] {
            for is_new_process in [false, true] {
                for (here, there, typed, expected) in [
                    (boston(), vienna(), "1.800", "1,800"),
                    (boston(), vienna(), "1,800", "1.800"),
                    (boston(), vienna(), "1,234.5", "1.234,5"),
                    (vienna(), boston(), "1.800", "1,800"),
                    (vienna(), boston(), "0,25", "0.25"),
                ] {
                    let what = format!("{made:?}, filled with {filled:?}, new process: {is_new_process}, {typed}");
                    set_region(here);
                    let mut rt = Runtime::new();
                    let (note, number) = app(&mut rt, made, filled);
                    note.set("dear Ada".into());
                    number.set(typed.into());
                    rt.flush_mutations();
                    let was = region().read_number(typed);
                    let after = goes_on(&mut rt, is_new_process, there, |rt| app(rt, made, filled));
                    assert_eq!(after, ("dear Ada".to_owned(), expected.to_owned()), "{what}");
                    assert!(was.is_some() && region().read_number(&after.1) == was, "{what}: {was:?}");
                }
            }
        }
    }
    set_region(boston());
}

/// Nobody typed in it: it shows the amount as it is written there, and the note beside it stays.
#[test]
fn an_amount_that_was_filled_in_costs_no_note() {
    for is_new_process in [false, true] {
        set_region(boston());
        let mut rt = Runtime::new();
        let (note, _) = app(&mut rt, Made::ByName, Some(1_250));
        note.set("dear Ada".into());
        rt.flush_mutations();
        let after = goes_on(&mut rt, is_new_process, vienna(), |rt| app(rt, Made::ByName, Some(1_250)));
        assert_eq!(after, ("dear Ada".to_owned(), "12,50".to_owned()), "new process: {is_new_process}");
    }
    set_region(boston());
}

/// Where the region is the same one, nothing that is typed is tidied: not half a number, and not what is none.
#[test]
fn in_the_same_region_the_text_is_as_it_was() {
    for here in [boston(), vienna()] {
        for is_new_process in [false, true] {
            for typed in ["7.", "7,", "1,800", "1.800", " 12 500 ", "1.2.3", "abc, d.", "-"] {
                set_region(here);
                let mut rt = Runtime::new();
                let (_, number) = app(&mut rt, Made::ByItsRule, None);
                number.set(typed.into());
                rt.flush_mutations();
                let after = goes_on(&mut rt, is_new_process, here, |rt| app(rt, Made::ByItsRule, None));
                assert_eq!(after.1, typed, "{here:?}, new process: {is_new_process}");
            }
        }
    }
    set_region(boston());
}
