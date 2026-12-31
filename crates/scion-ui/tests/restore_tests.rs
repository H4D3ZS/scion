//! What the framework's own components give back after the system ended the app, and what they never write down.

use scion_ui::prelude::*;

fn killed(rt: Runtime) -> Runtime {
    let saved = rt.snapshot_state(|_| None);
    drop(rt);
    let mut next = Runtime::new();
    next.restore_state(&saved);
    next
}

fn written(rt: &Runtime) -> String {
    String::from_utf8_lossy(&rt.snapshot_state(|_| None).to_bytes()).into_owned()
}

/// "Savings" is chosen, and the server adds "Business" in front. The number of it is "Everyday" now.
#[test]
fn a_choice_is_what_was_chosen_and_not_its_number() {
    type Control = fn(&mut UiContext<'_>, &[&str], Signal<usize>);
    let controls: [Control; 3] = [
        |cx, names, chosen| { select_picker(cx, "From", names, chosen, Theme::light()); },
        |cx, names, chosen| { radio_group(cx, names, chosen, Theme::light()); },
        |cx, names, chosen| { segmented_control(cx, names, chosen, Theme::light()); },
    ];
    for control in controls {
        let app = |rt: &mut Runtime, names: &[&str]| {
            rt.build(|cx| {
                let from = cx.use_state(0_usize);
                cx.vstack(|cx| control(cx, names, from));
                from
            })
        };
        let left = || {
            let mut rt = Runtime::new();
            app(&mut rt, &["Everyday", "Savings", "Cash"]).set(1);
            rt
        };
        // The list has another order behind the first one, and the choice moves with it.
        let mut rt = killed(left());
        assert_eq!(app(&mut rt, &["Everyday", "Cash", "Savings"]).get_untracked(), 2);
        // Another one is first now, which is what the control starts from. Nothing is chosen for the user.
        for names in [&["Business", "Everyday", "Savings"][..], &["Everyday", "Cash"], &["Everyday", "Savings", "Savings"]] {
            let mut rt = killed(left());
            assert_eq!(app(&mut rt, names).get_untracked(), 0, "{names:?}");
            assert!(rt.started_afresh(), "{names:?}");
        }
    }
}

#[test]
fn the_number_of_a_card_is_never_written_down() {
    let number = "4242424242424242";
    // A label over the field, and `.private()` on what `mount` gives back: that marked the box around it.
    let ways: [fn(&mut UiContext<'_>) -> Field; 5] = [
        |cx| {
            let field = Field::plain(cx, "");
            field.mount(cx, "Card", "", Theme::light()).private();
            field
        },
        |cx| {
            let field = Field::private(cx, Vec::new());
            field.mount(cx, "Card", "", Theme::light());
            field
        },
        // Filled by a scan, on a step before the one that shows it.
        |cx| Field::private(cx, Vec::new()),
        |cx| {
            let field = Field::plain(cx, "");
            field.mount_for(cx, TextContent::CardNumber, "Card", "", Theme::light());
            field
        },
        |cx| {
            let field = Field::plain(cx, "");
            field.mount_for(cx, TextContent::CardSecurityCode, "Code", "", Theme::light());
            field
        },
    ];
    for (n, way) in ways.into_iter().enumerate() {
        let mut rt = Runtime::new();
        let field = rt.build(|cx| {
            let mut field = None;
            cx.vstack(|cx| field = Some(way(cx)));
            field.unwrap()
        });
        field.value.set(number.into());
        rt.flush_mutations();
        assert!(!written(&rt).contains(number), "way {n}");
        assert!(rt.nodes().all(|(_, node)| node.shown_text() != Some(number)), "way {n}: a tool repeats it");
    }
}

/// Two dates, picked in the evening for a form that is opened again on the next day. A calendar that was turned to another
/// month is nobody's loss, and must not cost the form.
#[test]
fn two_calendars_on_one_form_come_back_with_it() {
    let day = |day: u8| CalendarDate::new(2026, 12, day);
    let app = |rt: &mut Runtime, today: CalendarDate| {
        let form = rt.build(|cx| {
            let note = Field::plain(cx, "");
            let (from, to) = (cx.use_state(today), cx.use_state(today));
            cx.restores_over(from, today);
            cx.restores_over(to, today);
            cx.vstack(|cx| {
                note.mount(cx, "Note", "", Theme::light());
                for (name, on) in [("From", from), ("To", to)] {
                    native_date_picker(cx, name, on, CalendarDate::new(2026, 1, 1)..=CalendarDate::new(2027, 12, 31), Theme::light());
                }
            });
            (note.value, from, to)
        });
        rt.flush_mutations();
        form
    };
    let mut rt = Runtime::new();
    let (note, from, _) = app(&mut rt, day(12));
    note.set("two nights".into());
    from.set(day(20));
    rt.flush_mutations();
    let turns: Vec<NodeId> =
        rt.nodes().filter(|(_, node)| node.a11y_label.as_deref() == Some("Next month")).map(|(id, _)| id).collect();
    assert_eq!(turns.len(), 2);
    for button in turns {
        assert!(rt.tap(button));
    }
    let mut rt = killed(rt);
    let (note, from, to) = app(&mut rt, day(13));
    assert_eq!(note.get_untracked(), "two nights");
    assert_eq!((from.get_untracked(), to.get_untracked()), (day(20), day(13)), "one was picked, and the other is today's");
    assert!(!rt.started_afresh());
}
