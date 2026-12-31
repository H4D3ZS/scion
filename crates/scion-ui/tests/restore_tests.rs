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
    let ways: [fn(&mut UiContext<'_>) -> Field; 4] = [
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
