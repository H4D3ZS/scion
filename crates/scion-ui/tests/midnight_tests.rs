//! A form is open at midnight, or when the region changes. The app is built again by itself, and what stands in the form
//! starts from another day or is written in another way by then.

use scion_core::region::{CalendarDate, Region, region, set_region, set_today, today};
use scion_ui::prelude::*;

const EVENING: CalendarDate = CalendarDate { year: 2026, month: 12, day: 31 };
const CHOSEN: CalendarDate = CalendarDate { year: 2026, month: 12, day: 26 };

#[derive(Clone, Copy)]
struct Form {
    note: Signal<String>,
    date: Signal<CalendarDate>,
    amount: Signal<String>,
}

/// A note, a day that starts from today, and an amount that starts from 12.50 as it is written here.
fn form(rt: &mut Runtime, is_over_suggestion: bool) -> Form {
    let form = rt.build(|cx| {
        let note = cx.use_state(String::new());
        let date = cx.use_state(today());
        if is_over_suggestion {
            cx.restores_over(date);
        }
        let amount = cx.use_state(region().plain_amount(1_250, 2));
        cx.screen(|cx| {
            cx.text_input(note);
            cx.text_input(amount);
            calendar_picker(cx, date, today(), Theme::light());
        });
        Form { note, date, amount }
    });
    rt.flush_mutations();
    form
}

/// What is in a form once the app was built again: for the next day, or where the comma is the decimal sign. Somebody has
/// typed a note, and has chosen another day or not.
fn built_again(is_over_suggestion: bool, is_chosen: bool, is_midnight: bool) -> (String, CalendarDate, String) {
    set_today(Some(EVENING));
    set_region(Region::default());
    let mut rt = Runtime::new();
    let before = form(&mut rt, is_over_suggestion);
    before.note.set("dear Ada".into());
    if is_chosen {
        before.date.set(CHOSEN);
    }
    rt.flush_mutations();
    if is_midnight {
        set_today(Some(EVENING.add_days(1)));
    } else {
        set_region(Region { decimal: ',', grouping: Some('.'), ..Region::default() });
    }
    assert!(rt.needs_restyle());
    let mut next = rt.successor();
    let after = form(&mut next, is_over_suggestion);
    (after.note.get_untracked(), after.date.get_untracked(), after.amount.get_untracked())
}

#[test]
fn a_form_whose_day_is_a_suggestion_is_the_same_form_after_midnight() {
    let next_day = EVENING.add_days(1);
    assert_eq!(built_again(true, false, true), ("dear Ada".into(), next_day, "12.50".into()), "nobody chose, so it is the day it is now");
    assert_eq!(built_again(true, true, true), ("dear Ada".into(), CHOSEN, "12.50".into()));
}

/// Without [`UiContext::restores_over`] the form counts as one about another day. It starts afresh as a whole, and
/// never by halves.
#[test]
fn a_form_that_does_not_say_so_starts_afresh_as_a_whole() {
    for is_chosen in [false, true] {
        assert_eq!(built_again(false, is_chosen, true), (String::new(), EVENING.add_days(1), "12.50".into()), "chosen: {is_chosen}");
    }
}

/// The same text is another number in another region, so an amount that was filled in there is not kept.
#[test]
fn an_amount_that_was_filled_in_is_written_as_it_is_written_here() {
    for (is_over_suggestion, is_chosen) in [(false, false), (false, true), (true, false), (true, true)] {
        let what = format!("over a suggestion: {is_over_suggestion}, chosen: {is_chosen}");
        assert_eq!(built_again(is_over_suggestion, is_chosen, false), (String::new(), EVENING, "12,50".into()), "{what}");
    }
}
