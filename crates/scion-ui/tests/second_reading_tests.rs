//! What a reader of the guide expected, who did not know how it is built. Each of these failed once: a PIN in clear in
//! another field, a payment from an account nobody chose, a number on the disk that the app had marked private.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use scion_ui::prelude::*;
use scion_core::{ContainerKind, EventKind, NodeId, StateSnapshot, TextContent, WidgetKind, signed_out, after_ms};
use scion_ui::router_host::RouterHost;

fn killed(rt: Runtime) -> Runtime {
    let saved = rt.snapshot_state(|_| None);
    drop(rt);
    let mut next = Runtime::new();
    next.restore_state(&StateSnapshot::from_bytes(&saved.to_bytes()).unwrap());
    next
}
fn written(rt: &Runtime) -> String {
    String::from_utf8_lossy(&rt.snapshot_state(|_| None).to_bytes()).into_owned()
}
fn dark(rt: &mut Runtime) -> Runtime {
    rt.set_viewport(Viewport { dark_mode: !rt.viewport().dark_mode, ..rt.viewport() });
    assert!(rt.needs_restyle());
    rt.successor()
}

/// Nobody touched the account. The amount was typed for "Everyday".
#[test]
fn an_account_nobody_touched_stays_the_account() {
    let app = |rt: &mut Runtime, names: &[&str]| {
        let made = rt.build(|cx| {
            let (from, amount) = (cx.use_state(0_usize), cx.use_state(String::new()));
            cx.vstack(|cx| {
                select_picker(cx, "From", names, from, Theme::light());
                cx.text_input(amount);
            });
            (from, amount)
        });
        rt.flush_mutations();
        made
    };
    let mut rt = Runtime::new();
    app(&mut rt, &["Everyday", "Savings"]).1.set("50".into());
    let mut rt = killed(rt);
    let names = ["Business", "Everyday", "Savings"];
    let (from, amount) = app(&mut rt, &names);
    let shown = (names[from.get_untracked()], amount.get_untracked(), rt.started_afresh());
    assert!(shown.0 == "Everyday" || shown.1.is_empty(), "{shown:?}");
}

/// The switch of the voucher is turned on while the app runs; then the phone goes dark.
#[test]
fn going_dark_moves_no_value_to_another_field() {
    let app = |rt: &mut Runtime, with_voucher: bool| {
        let made = rt.build(|cx| {
            let voucher = with_voucher.then(|| cx.use_state(String::new()));
            let amount = cx.use_state(String::new());
            let to = cx.use_state(String::new());
            let pin = cx.use_state(String::new());
            cx.screen(|cx| {
                for field in voucher.into_iter().chain([amount, to]) {
                    cx.text_input(field);
                }
                cx.text_input(pin).font_family("scion:secure");
            });
            (voucher, amount, to, pin)
        });
        rt.flush_mutations();
        made
    };
    let mut rt = Runtime::new();
    let (_, amount, to, pin) = app(&mut rt, false);
    amount.set("50".into());
    to.set("DE89".into());
    pin.set("1234".into());
    rt.flush_mutations();
    let mut next = dark(&mut rt);
    let (voucher, amount, to, pin) = app(&mut next, true);
    let now = [voucher.unwrap(), amount, to, pin].map(Signal::get_untracked);
    let mut again = killed(next);
    let (voucher, amount, to, pin) = app(&mut again, true);
    let after = [voucher.unwrap(), amount, to, pin].map(Signal::get_untracked);
    assert_eq!(now, ["", "50", "DE89", "1234"]);
    // The end of the process after it: the PIN is masked, so it was never on the disk.
    assert_eq!(after, ["", "50", "DE89", ""]);
}

/// The reference is gone from the form of today.
#[test]
fn a_field_that_is_gone_costs_the_form_or_is_told() {
    let app = |rt: &mut Runtime, with_reference: bool| {
        let made = rt.build(|cx| {
            let amount = cx.use_state(String::new());
            let reference = with_reference.then(|| cx.use_state(String::new()));
            cx.screen(|cx| {
                for field in std::iter::once(amount).chain(reference) {
                    cx.text_input(field);
                }
            });
            (amount, reference)
        });
        rt.flush_mutations();
        made
    };
    let mut rt = Runtime::new();
    let (amount, reference) = app(&mut rt, true);
    amount.set("50".into());
    reference.unwrap().set("INVOICE 7".into());
    let mut rt = killed(rt);
    let (amount, _) = app(&mut rt, false);
    assert!(amount.get_untracked().is_empty() || rt.started_afresh());
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Step { Name, Address }

/// Two steps of a form, by an enum. The street is typed, and so is a note around the steps.
#[test]
fn what_is_under_an_enum_comes_back_or_the_screen_says_so() {
    let app = |rt: &mut Runtime| {
        let street = Rc::new(Cell::new(None));
        let out = Rc::clone(&street);
        let note = rt.build(|cx| {
            let (step, note) = (cx.use_state(Step::Name), cx.use_state(String::new()));
            cx.restores_as(step, |step| format!("{step:?}"), |saved| match saved {
                "Name" => Some(Step::Name),
                "Address" => Some(Step::Address),
                _ => None,
            });
            cx.vstack(|cx| {
                cx.text_input(note);
                cx.dynamic(ContainerKind::VStack, move || step.get(), move |cx, _| {
                    let typed = cx.use_state(String::new());
                    out.set(Some(typed));
                    cx.text_input(typed)
                });
            });
            (note, step)
        });
        rt.flush_mutations();
        (note.0, note.1, street)
    };
    let mut rt = Runtime::new();
    let (note, step, street) = app(&mut rt);
    note.set("ring twice".into());
    step.set(Step::Address);
    rt.flush_mutations();
    street.get().unwrap().set("Main St 5".into());
    let mut rt = killed(rt);
    let (note, step, street) = app(&mut rt);
    let shown = (note.get_untracked(), step.get_untracked(), street.get().unwrap().get_untracked(), rt.started_afresh());
    assert!(shown.2 == "Main St 5" || shown.3);
}

/// On the 12th the 13th is picked. The app is ended, opened on the 13th, ended again, and opened on the 14th.
#[test]
fn a_day_that_was_picked_outlives_two_ends() {
    let app = |rt: &mut Runtime, today: u32| {
        let made = rt.build(|cx| {
            let (day, note) = (cx.use_state(today), cx.use_state(String::new()));
            cx.restores_over(day);
            cx.text_input(note);
            (day, note)
        });
        rt.flush_mutations();
        made
    };
    let mut rt = Runtime::new();
    let (day, note) = app(&mut rt, 12);
    day.set(13);
    note.set("dinner".into());
    let mut rt = killed(rt);
    assert_eq!(app(&mut rt, 13).0.get_untracked(), 13);
    let mut rt = killed(rt);
    let (day, note) = app(&mut rt, 14);
    assert_eq!((day.get_untracked(), note.get_untracked().as_str()), (13, "dinner"));
}

/// The same with the phone going dark after midnight, in a process that goes on.
#[test]
fn a_day_nobody_picked_is_todays_after_a_switch_to_dark() {
    let app = |rt: &mut Runtime, today: u32| {
        let made = rt.build(|cx| {
            let (day, note) = (cx.use_state(today), cx.use_state(String::new()));
            cx.restores_over(day);
            cx.text_input(note);
            (day, note)
        });
        rt.flush_mutations();
        made
    };
    let mut rt = Runtime::new();
    app(&mut rt, 12).1.set("dinner".into());
    let mut next = dark(&mut rt);
    app(&mut next, 13);
    let mut rt = killed(next);
    let day = app(&mut rt, 14).0.get_untracked();
    assert_eq!(day, 14);
}

/// Eight seats were allowed, and five are now. A date of a range that has moved on.
#[test]
fn what_the_control_does_not_allow_does_not_come_back() {
    let day = |day: u8| CalendarDate::new(2026, 12, day);
    let app = |rt: &mut Runtime, most: u8, first: CalendarDate| {
        let made = rt.build(|cx| {
            let (seats, on) = (cx.use_state(1_u8), cx.use_state(day(1)));
            cx.vstack(|cx| {
                stepper(cx, seats, 1, most, Theme::light());
                native_date_picker(cx, "On", on, first..=day(31), Theme::light());
            });
            (seats, on)
        });
        rt.flush_mutations();
        made
    };
    let mut rt = Runtime::new();
    let (seats, on) = app(&mut rt, 8, day(1));
    seats.set(8);
    on.set(day(5));
    let mut rt = killed(rt);
    let (seats, on) = app(&mut rt, 5, day(20));
    assert!(seats.get_untracked() <= 5 && on.get_untracked() >= day(20) || rt.started_afresh());
}

#[test]
fn an_update_of_the_app_is_told() {
    let app = |rt: &mut Runtime| {
        let made = rt.build(|cx| {
            let note = cx.use_state(String::new());
            cx.text_input(note);
            note
        });
        rt.flush_mutations();
        made
    };
    let mut rt = Runtime::new();
    app(&mut rt).set("typed".into());
    let mut saved = rt.snapshot_state(|_| None);
    saved.insert("scion:build", "another");
    let mut rt = Runtime::new();
    rt.restore_state(&saved);
    let note = app(&mut rt);
    assert_eq!(note.get_untracked(), "", "a line of another build");
    assert!(rt.started_afresh());
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Page { Home, Settings, Pay(u32), Item(u32) }
impl Route for Page {
    fn route_id(&self) -> String {
        match self { Self::Home => "home".into(), Self::Settings => "settings".into(), Self::Pay(n) => format!("pay/{n}"), Self::Item(n) => format!("item/{n}") }
    }
    fn from_route_id(id: &str) -> Option<Self> {
        match id {
            "home" => Some(Self::Home),
            "settings" => Some(Self::Settings),
            _ => id.strip_prefix("item/").and_then(|n| n.parse().ok()).map(Self::Item)
                .or_else(|| id.strip_prefix("pay/").and_then(|n| n.parse().ok()).map(Self::Pay)),
        }
    }
    fn comes_back(&self) -> bool { !matches!(self, Self::Pay(_)) }
}

#[test]
fn a_sheet_goes_with_the_screen_it_was_open_over() {
    let rt = Runtime::new();
    let router = Router::with_tabs(&rt, vec![Page::Home, Page::Settings]);
    router.push(Page::Pay(7));
    router.present_sheet("confirm-payment", vec![0.5]);
    let saved = rt.snapshot_state(|_| None);
    drop(rt);
    let mut rt = Runtime::new();
    rt.restore_state(&saved);
    let router = Router::with_tabs(&rt, vec![Page::Home, Page::Settings]);
    let (top, sheet) = router.store().with_state(|s| (s.current().clone(), s.active_sheet().map(|s| s.id.clone())));
    assert_eq!((top, sheet), (Page::Home, None));
}

/// Mia signs out, and what she left to happen later happens to Ben.
#[test]
fn nothing_of_mia_runs_in_the_app_of_ben() {
    let app = |rt: &mut Runtime| {
        let made = rt.build(|cx| {
            let draft = cx.use_state(String::new());
            let mut button = None;
            cx.vstack(|cx| {
                cx.text_input(draft);
                button = Some(cx.button("Sign out").on_tap(move || {
                    after_ms(300, move || draft.set("a line of Mia's".into()));
                    let _ = signed_out();
                }).id());
            });
            (draft, button.unwrap())
        });
        rt.flush_mutations();
        made
    };
    let mut rt = Runtime::new();
    let (_, button) = app(&mut rt);
    assert!(rt.tap(button));
    assert!(scion_core::take_rebuild_request());
    let mut next = rt.successor();
    let (draft, _) = app(&mut next);
    assert!(!next.adopt_mounted_from(&rt));
    drop(rt);
    next.flush_mutations();
    next.advance_clock(1_000);
    next.flush_mutations();
    assert_eq!(draft.get_untracked(), "");
}

/// The same with a sign-in screen for Ben whose first signal is of another kind.
#[test]
fn the_app_of_ben_does_not_end_itself_over_it() {
    let mut rt = Runtime::new();
    let button = rt.build(|cx| {
        let draft = cx.use_state(String::new());
        let mut button = None;
        cx.vstack(|cx| {
            button = Some(cx.button("Sign out").on_tap(move || {
                after_ms(300, move || draft.set("a line of Mia's".into()));
                let _ = signed_out();
            }).id());
        });
        button.unwrap()
    });
    rt.flush_mutations();
    assert!(rt.tap(button));
    let _ = scion_core::take_rebuild_request();
    let mut next = rt.successor();
    next.build(|cx| {
        let tries = cx.use_state(0_u32);
        cx.reactive_text(move || format!("{} tries", tries.get()));
    });
    drop(rt);
    next.flush_mutations();
    next.advance_clock(1_000);
    let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| next.flush_mutations())).is_err();
    assert!(!ended, "the app of Ben ended itself");
}

/// Mia's request is answered in the frame in which she signs out.
#[test]
fn a_request_that_is_out_ends_at_the_sign_out() {
    let wrote = Rc::new(Cell::new(false));
    let mut rt = Runtime::new();
    let out = Rc::clone(&wrote);
    rt.build(|cx| {
        cx.vstack(|cx| {
            cx.text("Home");
        });
        cx.spawn(async { let _ = signed_out(); });
        cx.spawn(async move { out.set(true); });
    });
    rt.flush_mutations();
    let _ = scion_core::take_rebuild_request();
    assert!(!wrote.get());
}

/// A box marked private, whose field is built when a switch is turned.
#[test]
fn a_box_marked_private_covers_what_is_built_in_it_later() {
    let mut rt = Runtime::new();
    let field = Rc::new(Cell::new(None));
    let out = Rc::clone(&field);
    let more = rt.build(|cx| {
        let more = cx.use_state(false);
        cx.vstack(|cx| {
            cx.dynamic(ContainerKind::VStack, move || more.get(), move |cx, more| {
                if !*more { return cx.text("none") }
                let tax = cx.use_state(String::new());
                out.set(Some(tax));
                cx.text_input(tax)
            }).private();
        });
        more
    });
    rt.flush_mutations();
    more.set(true);
    rt.flush_mutations();
    field.get().unwrap().set("12/345/67890".into());
    rt.flush_mutations();
    assert!(!written(&rt).contains("12/345/67890"));
}

/// DevTools, with a card that is not masked.
#[test]
fn a_dropped_frame_does_not_repeat_the_number_of_a_card() {
    use scion_core::devtools::{commit_vsync, jank_detail, record_ops};
    let mut rt = Runtime::new();
    let (card, tax) = rt.build(|cx| {
        let (card, tax) = (cx.use_state(String::new()), cx.use_state(String::new()));
        cx.vstack(|cx| {
            cx.text_input(card).content_type(TextContent::CardNumber);
            cx.text_input(tax).private();
        });
        (card, tax)
    });
    record_ops(&rt.flush_mutations(), 1);
    card.set("4242424242424242".into());
    tax.set("12/345/67890".into());
    record_ops(&rt.flush_mutations(), 1);
    let ops = jank_detail(commit_vsync(991, 8_333, 30_000, 0).frame).expect("captured").ops.join("\n");
    assert!(!ops.contains("4242424242424242") && !ops.contains("12/345/67890"), "{ops}");
}

/// A list in front of the section with the field.
#[test]
fn a_section_in_front_costs_the_form_or_is_told() {
    let app = |rt: &mut Runtime, with_offers: bool| {
        let inner = Rc::new(Cell::new(None));
        let out = Rc::clone(&inner);
        let note = rt.build(|cx| {
            let note = cx.use_state(String::new());
            cx.vstack(|cx| {
                cx.text_input(note);
                if with_offers {
                    cx.dynamic(ContainerKind::VStack, || 1_u32, |cx, _| cx.text("An offer"));
                }
                cx.dynamic(ContainerKind::VStack, || 1_u32, move |cx, _| {
                    let amount = cx.use_state(String::new());
                    out.set(Some(amount));
                    cx.text_input(amount)
                });
            });
            note
        });
        rt.flush_mutations();
        (note, inner.get().unwrap())
    };
    let mut rt = Runtime::new();
    let (note, amount) = app(&mut rt, false);
    note.set("rent".into());
    amount.set("500".into());
    let mut rt = killed(rt);
    let (note, amount) = app(&mut rt, true);
    assert!(amount.get_untracked() == "500" || note.get_untracked().is_empty() || rt.started_afresh());
}

/// Two lists of the same people, made by one helper, and a list in front.
#[test]
fn an_amount_stays_in_its_list() {
    type Made = Rc<RefCell<Vec<(String, Signal<String>)>>>;
    fn list(cx: &mut UiContext<'_>, name: &'static str, made: &Made) {
        let made = Rc::clone(made);
        cx.keyed(ContainerKind::VStack, || vec![7_u32], move |cx, _| {
            let amount = cx.use_state(String::new());
            made.borrow_mut().push((name.to_owned(), amount));
            cx.text_input(amount)
        });
    }
    let app = |rt: &mut Runtime, lists: &[&'static str]| {
        let made = Made::default();
        rt.build(|cx| { cx.vstack(|cx| for name in lists { list(cx, name, &made) }); });
        rt.flush_mutations();
        made
    };
    let mut rt = Runtime::new();
    let made = app(&mut rt, &["owes me", "I owe"]);
    made.borrow()[0].1.set("500".into());
    let mut rt = killed(rt);
    let made = app(&mut rt, &["paid", "owes me", "I owe"]);
    let shown: Vec<_> = made.borrow().iter().map(|(name, amount)| (name.clone(), amount.get_untracked())).collect();
    assert!(shown.iter().all(|(name, amount)| amount.is_empty() || name == "owes me"));
}

/// The number of a card in a step that is over, and a hot reload.
#[test]
fn a_secret_is_one_after_a_hot_reload() {
    let app = |rt: &mut Runtime| {
        let made = rt.build(|cx| {
            let (step, card) = (cx.use_state(1_u32), Field::plain(cx, ""));
            cx.vstack(|cx| {
                cx.dynamic(ContainerKind::VStack, move || step.get(), move |cx, step| {
                    if *step == 1 { card.mount_for(cx, TextContent::CardNumber, "Card", "", Theme::light()) } else { cx.text("Thank you") }
                });
            });
            (step, card)
        });
        rt.flush_mutations();
        made
    };
    let mut rt = Runtime::new();
    let (step, card) = app(&mut rt);
    card.value.set("4242424242424242".into());
    step.set(2);
    rt.flush_mutations();
    assert!(!written(&rt).contains("4242424242424242"));
    let snapshot = rt.hot_snapshot();
    // As `scion dev` does it: a new tree that starts at the step the signal says.
    let mut next = Runtime::new();
    app(&mut next);
    let _ = next.hot_restore(&snapshot);
    next.flush_mutations();
    assert!(!written(&next).contains("4242424242424242"), "after a hot reload");
}

/// The city goes when another country is chosen.
#[test]
fn an_effect_that_clears_a_field_does_not_clear_what_came_back() {
    let app = |rt: &mut Runtime| {
        let made = rt.build(|cx| {
            let (country, city) = (cx.use_state(String::new()), cx.use_state(String::new()));
            cx.vstack(|cx| {
                cx.text_input(country);
                cx.text_input(city);
                cx.use_effect(move || { let _ = country.get(); city.set(String::new()); });
            });
            (country, city)
        });
        rt.flush_mutations();
        made
    };
    let mut rt = Runtime::new();
    let (country, city) = app(&mut rt);
    country.set("Portugal".into());
    rt.flush_mutations();
    city.set("Lisbon".into());
    rt.flush_mutations();
    let mut rt = killed(rt);
    let (country, city) = app(&mut rt);
    assert_eq!((country.get_untracked().as_str(), city.get_untracked().as_str()), ("Portugal", "Lisbon"));
}

struct Dice(u64);
impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % sides
    }
}

thread_local! {
    /// The same signals from the same lines, with plain fields: what is written down when nobody marks them.
    static UNMARKED: Cell<bool> = const { Cell::new(false) };
}

/// Every field and picker there is, on the screens of a router with tabs, stacks and sheets. A secret one says SECRET in its name.
fn page(cx: &mut UiContext<'_>, route: &Page, router: Router<Page>) {
    let theme = Theme::light();
    let (a, b, c, d, e, f, g, h) = (cx.use_state(String::new()), cx.use_state(String::new()), cx.use_state(String::new()), cx.use_state(String::new()),
        cx.use_state(String::new()), cx.use_state(String::new()), cx.use_state(String::new()), cx.use_state(String::new()));
    let (new, card, code, tax, same) = (Field::plain(cx, ""), Field::plain(cx, ""), Field::plain(cx, ""), Field::private(cx, vec![Rule::required("needed")]), Field::plain(cx, ""));
    let (sheet, step, on, pick, when, at) = (cx.use_state(false), cx.use_state(0_u32), cx.use_state(false), cx.use_state(0_usize),
        cx.use_state(CalendarDate::new(2026, 12, 1)), cx.use_state(TimeOfDay::new(9, 0)));
    cx.restores(step);
    if UNMARKED.get() {
        cx.screen(move |cx| {
            for (name, signal) in [("a", b), ("One-time code", c), ("c", new.value), ("d", card.value), ("e", code.value), ("g", same.value),
                ("h", d), ("i", e), ("j", f), ("k", g), ("l", h)] {
                cx.text_input(signal).a11y_label(format!("SECRET {name}"));
            }
            text_field(cx, "plain", "", a, theme);
            cx.button("tab").on_tap(move || router.switch_tab(1 - router.store().with_state(|s| s.active_tab())));
        });
        return;
    }
    let route = route.clone();
    cx.screen(move |cx| {
        text_field(cx, "plain", "", a, theme);
        password_field(cx, "SECRET a", "", b, theme);
        otp_pin_input(cx, c, 6, theme);
        new.mount_for(cx, TextContent::NewPassword, "SECRET c", "", theme);
        card.mount_for(cx, TextContent::CardNumber, "SECRET d", "", theme);
        code.mount_for(cx, TextContent::CardSecurityCode, "SECRET e", "", theme);
        tax.mount(cx, "SECRET f", "", theme);
        same.mount_password(cx, "SECRET g", "", theme);
        text_area(cx, "SECRET h", "", d, theme).private();
        SearchBar::new("SECRET i", theme).mount(cx, e, || {}).private();
        cx.rich_text_input(f).a11y_label("SECRET j").private();
        cx.text_input(g).a11y_label("SECRET k").content_type(TextContent::OneTimeCode).font_family("Inter").keyboard(scion_core::Keyboard::Number);
        toggle_switch(cx, "a switch", on, theme);
        select_picker(cx, "a choice", &["One", "Two"], pick, theme);
        native_date_picker(cx, "a day", when, CalendarDate::new(2026, 1, 1)..=CalendarDate::new(2027, 1, 1), theme);
        native_time_picker(cx, "a time", at, theme);
        cx.dynamic(ContainerKind::VStack, move || step.get(), move |cx, step| {
            if step % 2 == 0 { cx.text_input(h).a11y_label("SECRET l").content_type(TextContent::Password) } else { cx.text("next") }
        });
        BottomSheet::new(theme).mount(cx, sheet, move |cx| {
            let inside = cx.create_signal(String::new());
            password_field(cx, "SECRET m", "", inside, theme);
        });
        cx.button("sheet").on_tap(move || sheet.update(|open| *open = !*open));
        cx.button("step").on_tap(move || step.update(|n| *n += 1));
        cx.button("push").on_tap(move || router.push_animated(Page::Item(match &route { Page::Item(n) => n + 1, _ => 1 }), false));
        cx.button("pop").on_tap(move || router.pop_animated(false));
        cx.button("tab").on_tap(move || router.switch_tab(1 - router.store().with_state(|s| s.active_tab())));
        cx.button("sign out").on_tap(|| { let _ = signed_out(); });
    });
}

fn whole(rt: &mut Runtime) {
    let router = Router::with_tabs(rt, vec![Page::Home, Page::Settings]);
    rt.build(|cx| {
        RouterHost::new(router).mount(cx, move |cx, route: &Page| page(cx, route, router));
    });
    rt.flush_mutations();
}

#[test]
fn no_life_writes_a_secret_down_or_gives_it_to_the_next_person() {
    use scion_core::devtools::{commit_vsync, inspect::tree_json, jank_detail, record_ops};
    let (mut plain, mut typed, mut told) = (0, 0, std::collections::BTreeSet::new());
    let mut frame = 1_u64 << 40;
    for seed in 1..=60_u64 {
        let mut dice = Dice(seed);
        let mut rt = Runtime::new();
        whole(&mut rt);
        let mut secrets = Vec::<(String, String)>::new();
        let mut of_the_last = Vec::<String>::new();
        let mut of_this = Vec::<String>::new();
        for step in 0..40 {
            match dice.roll(14) {
                0..=6 => {
                    let fields: Vec<(NodeId, String)> = rt.nodes()
                        .filter(|(_, n)| matches!(n.kind, WidgetKind::TextInput | WidgetKind::RichTextInput) && n.event_handlers.contains_key(&EventKind::TextChanged))
                        .map(|(id, n)| (id, n.a11y_label.clone().unwrap_or_default())).collect();
                    let (id, name) = fields[dice.roll(fields.len() as u64) as usize].clone();
                    let is_secret = name.contains("SECRET") || name.contains("One-time");
                    let what = format!("{}{seed}x{step}y", if is_secret { "s3cr" } else { "open" });
                    if rt.enter_text(id, &what) {
                        typed += 1;
                        of_this.push(what.clone());
                        if is_secret { secrets.push((name, what)); }
                    }
                }
                7..=9 => {
                    let buttons: Vec<NodeId> = rt.nodes().filter(|(_, n)| matches!(n.text.as_deref(), Some("sheet" | "step" | "push" | "pop" | "tab"))).map(|(id, _)| id).collect();
                    rt.tap(buttons[dice.roll(buttons.len() as u64) as usize]);
                }
                10 | 11 => {
                    let now = rt.viewport();
                    rt.set_viewport(if dice.roll(2) == 0 { Viewport { dark_mode: !now.dark_mode, ..now } } else { Viewport { font_scale: if now.font_scale > 1.0 { 1.0 } else { 2.0 }, ..now } });
                    let mut next = rt.successor();
                    whole(&mut next);
                    next.adopt_mounted_from(&rt);
                    rt = next;
                }
                12 => { rt = killed(rt); whole(&mut rt); }
                _ => {
                    let button = rt.nodes().find(|(_, n)| n.text.as_deref() == Some("sign out")).map(|(id, _)| id).unwrap();
                    rt.tap(button);
                    if scion_core::take_rebuild_request() {
                        if dice.roll(2) == 0 { rt.set_viewport(Viewport { dark_mode: !rt.viewport().dark_mode, ..rt.viewport() }); }
                        assert!(rt.snapshot_state(|_| None).is_empty());
                        if dice.roll(2) == 0 { rt = killed(rt); } else { rt = rt.successor(); }
                        whole(&mut rt);
                        of_the_last.append(&mut of_this);
                    }
                }
            }
            let ops = rt.flush_mutations();
            record_ops(&ops, 1);
            frame += 1;
            if let Some(detail) = jank_detail(commit_vsync(frame, 8_333, 30_000, 0).frame) {
                let ops = detail.ops.join("\n");
                for (name, secret) in &secrets { if ops.contains(secret) { told.insert(name.clone()); } }
            }
            let left = written(&rt);
            let tree = tree_json(&rt, 100_000);
            for (name, secret) in &secrets {
                assert!(!left.contains(secret), "life {seed}, step {step}: {name}");
                assert!(!tree.contains(secret), "life {seed}, step {step}: DevTools repeats {name}");
            }
            for text in &of_the_last {
                assert!(!left.contains(text) && !rt.nodes().any(|(_, n)| n.text.as_ref().is_some_and(|t| t.contains(text))), "life {seed}, step {step}: the next person has {text}");
            }
            plain += u32::from(left.contains("open"));
        }
    }
    assert!(typed > 300 && plain > 300, "{typed} typed and {plain} states with something in them: this shows little");
    assert!(told.is_empty(), "a dropped frame repeats {told:?}");
}

/// The step with the card is not the first one, so the new tree never builds its field before the values are put back.
#[test]
fn a_secret_of_a_later_step_is_one_after_a_hot_reload() {
    let app = |rt: &mut Runtime| {
        let made = rt.build(|cx| {
            let (step, card) = (cx.use_state(0_u32), Field::plain(cx, ""));
            cx.vstack(|cx| {
                cx.dynamic(ContainerKind::VStack, move || step.get(), move |cx, step| {
                    if *step == 1 { card.mount_for(cx, TextContent::CardNumber, "Card", "", Theme::light()) } else { cx.text("Text") }
                });
            });
            (step, card)
        });
        rt.flush_mutations();
        made
    };
    let mut rt = Runtime::new();
    let (step, card) = app(&mut rt);
    step.set(1);
    rt.flush_mutations();
    card.value.set("4242424242424242".into());
    step.set(2);
    rt.flush_mutations();
    assert!(!written(&rt).contains("4242424242424242"), "before");
    let snapshot = rt.hot_snapshot();
    let mut next = Runtime::new();
    app(&mut next);
    let _ = next.hot_restore(&snapshot);
    next.flush_mutations();
    assert!(!written(&next).contains("4242424242424242"), "after a hot reload");
}

/// A note is typed over a payment of 100. The server says 250 by the time the app is opened again.
#[test]
fn a_record_that_changed_under_an_untouched_field_costs_the_form() {
    let app = |rt: &mut Runtime, amount: &str| {
        let made = rt.build(|cx| {
            let (amount, note) = (Field::plain(cx, amount), Field::plain(cx, ""));
            cx.vstack(|cx| {
                amount.mount(cx, "Amount", "", Theme::light());
                note.mount(cx, "Note", "", Theme::light());
            });
            (amount.value, note.value)
        });
        rt.flush_mutations();
        made
    };
    let mut rt = Runtime::new();
    app(&mut rt, "100").1.set("approved as shown".into());
    let mut rt = killed(rt);
    let (amount, note) = app(&mut rt, "250");
    let shown = (amount.get_untracked(), note.get_untracked(), rt.started_afresh());
    assert!(shown.1.is_empty() || shown.2);
}

/// What the system answers later, on the main thread, to a callback that holds a signal of Mia's.
#[test]
fn a_callback_that_comes_after_the_sign_out_writes_nothing() {
    let app = |rt: &mut Runtime| {
        let draft = rt.build(|cx| { let draft = cx.use_state(String::new()); cx.text_input(draft); draft });
        rt.flush_mutations();
        draft
    };
    let mut rt = Runtime::new();
    let of_mia = app(&mut rt);
    let _ = signed_out();
    let _ = scion_core::take_rebuild_request();
    let mut next = rt.successor();
    let of_ben = app(&mut next);
    drop(rt);
    of_mia.set("Mia's document.pdf".into());
    assert_eq!(of_ben.get_untracked(), "");
}

/// Types into every field of a tab, leaves for the other tab, and goes dark there, so the first tab is not built again.
/// Then the process ends twice. What was written down each time.
fn typed_and_left(is_dark: bool) -> (Vec<String>, Vec<String>) {
    let mut rt = Runtime::new();
    whole(&mut rt);
    let fields: Vec<(NodeId, String)> = rt.nodes().filter(|(_, n)| n.kind == WidgetKind::TextInput || n.kind == WidgetKind::RichTextInput)
        .map(|(id, n)| (id, n.a11y_label.clone().unwrap_or_default())).collect();
    let mut typed = Vec::new();
    for (n, (id, name)) in fields.into_iter().enumerate() {
        let what = format!("t{n}y {name};");
        if rt.enter_text(id, &what) { typed.push(what); }
    }
    rt.flush_mutations();
    let mut kept = vec![written(&rt)];
    let tab = rt.nodes().find(|(_, n)| n.text.as_deref() == Some("tab")).unwrap().0;
    rt.tap(tab);
    rt.flush_mutations();
    kept.push(written(&rt));
    if is_dark {
        let mut next = dark(&mut rt);
        whole(&mut next);
        kept.push(written(&next));
        rt = next;
    }
    for _ in 0..2 {
        rt = killed(rt);
        whole(&mut rt);
        kept.push(written(&rt));
    }
    (typed, kept)
}

#[test]
fn a_secret_in_a_tab_that_is_not_built_again_and_its_control() {
    for is_dark in [false, true] {
        UNMARKED.set(true);
        let (typed, kept) = typed_and_left(is_dark);
        UNMARKED.set(false);
        let all = kept.iter().all(|kept| typed.iter().all(|what| kept.contains(what.as_str())));
        assert!(all && typed.len() == 12, "the control does not write the same signals down");
        let (typed, kept) = typed_and_left(is_dark);
        let found: Vec<_> = typed.iter().filter(|what| kept.iter().any(|kept| kept.contains(what.as_str()))).collect();
        assert!(found.iter().all(|what| what.contains(" plain;")) && found.len() == 1, "{found:?}");
    }
}

/// Filled by the app before it is mounted, in a step that comes later, with the phone going dark in between.
#[test]
fn a_private_field_that_is_filled_and_not_mounted() {
    let app = |rt: &mut Runtime| {
        let made = rt.build(|cx| {
            let (tax, plain) = (Field::private(cx, Vec::new()), Field::plain(cx, ""));
            cx.vstack(|cx| { cx.text("The field comes in the next step"); });
            (tax, plain)
        });
        rt.flush_mutations();
        made
    };
    let mut rt = Runtime::new();
    let (tax, plain) = app(&mut rt);
    tax.value.set("12/345/67890".into());
    plain.value.set("a note".into());
    assert!(written(&rt).contains("a note") && !written(&rt).contains("12/345"));
    let mut next = dark(&mut rt);
    app(&mut next);
    assert!(written(&next).contains("a note") && !written(&next).contains("12/345"));
}

