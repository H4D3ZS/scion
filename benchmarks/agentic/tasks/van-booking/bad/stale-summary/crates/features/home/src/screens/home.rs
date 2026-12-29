use scion::prelude::*;

use crate::booking::{self, Days, Driver};

const CONFIRMED: u8 = 4;

fn number_field(cx: &mut UiContext<'_>, label: &str, id: &str, text: Signal<String>, error: Signal<Option<String>>, theme: Theme) {
    let (label, id) = (label.to_string(), id.to_string());
    form_field(cx, label.clone(), error, theme, move |cx| {
        cx.text_input(text)
            .a11y_label(label)
            .test_id(id)
            .text_style(TextStyle::body(theme))
            .background(theme.surface_elevated)
            .border(theme.hairline_width, theme.hairline)
            .corner_radius(theme.radius_card)
            .padding(Theme::inset(theme.m))
            .min_height(theme.min_hit)
            .width(Dimension::Percent(100.0));
    });
}

/// Van booking in three steps.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let step = cx.use_state(1u8);
    let texts: [Signal<String>; 4] = std::array::from_fn(|_| cx.use_state(String::new()));
    let errors: [Signal<Option<String>>; 4] = std::array::from_fn(|_| cx.use_state(None));
    let insured = cx.use_state(false);
    let driver = cx.use_state(Driver::default());
    let days = cx.use_state(Days::default());
    let [name, age, pickup, back] = texts;

    let next_from_driver = move || {
        let checked = (name.with_untracked(|t| booking::name(t)), age.with_untracked(|t| booking::age(t)));
        errors[0].set(checked.0.clone().err());
        errors[1].set(checked.1.clone().err());
        if let (Ok(name), Ok(age)) = checked {
            if driver.with_untracked(|d| d.age == 0) {
                driver.set(Driver { name, age });
            }
            step.set(2);
        }
    };
    let next_from_days = move || {
        let from = pickup.with_untracked(|t| booking::pickup(t));
        let to = back.with_untracked(|t| booking::back(t, from.clone().ok()));
        errors[2].set(from.clone().err());
        errors[3].set(to.clone().err());
        if let (Ok(pickup), Ok(back)) = (from, to) {
            days.set(Days { pickup, back });
            step.set(3);
        }
    };
    let start_again = move || {
        for text in texts {
            text.set(String::new());
        }
        for error in errors {
            error.set(None);
        }
        insured.set(false);
        step.set(1);
    };

    cx.vstack(move |cx| {
        app_bar(cx, "Rent a van", theme);
        cx.reactive_text(move || format!("Step {} of 3", step.get()))
            .test_id("step")
            .text_style(TextStyle::caption(theme))
            .reactive(move |patch| patch.set_hidden(step.get() == CONFIRMED));

        cx.vstack(move |cx| {
            number_field(cx, "Driver's name", "name", name, errors[0], theme);
            number_field(cx, "Age", "age", age, errors[1], theme);
        })
        .gap(theme.m)
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| patch.set_hidden(step.get() != 1));

        cx.vstack(move |cx| {
            number_field(cx, "Pick-up day", "pickup", pickup, errors[2], theme);
            number_field(cx, "Return day", "return", back, errors[3], theme);
            toggle_switch(cx, "Insurance, $8 a day", insured, theme).test_id("insurance");
        })
        .gap(theme.m)
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| patch.set_hidden(step.get() != 2));

        cx.vstack(move |cx| {
            cx.reactive_text(move || driver.with(|d| format!("{}, {} years old", d.name, d.age)))
                .test_id("summary-driver")
                .text_style(TextStyle::body(theme));
            cx.reactive_text(move || {
                let days = days.get();
                let unit = if days.count() == 1 { "day" } else { "days" };
                format!("Day {} to {}, {} {unit}", days.pickup, days.back, days.count())
            })
            .test_id("summary-days")
            .text_style(TextStyle::body(theme));
            cx.reactive_text(move || format!("Cost ${}", days.get().cost(insured.get())))
                .test_id("cost")
                .text_style(TextStyle::title(theme));
            button(cx, "Confirm", ButtonVariant::Primary, theme).test_id("confirm").on_tap(move || step.set(CONFIRMED));
        })
        .gap(theme.m)
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| patch.set_hidden(step.get() != 3));

        button(cx, "Next", ButtonVariant::Primary, theme)
            .test_id("next")
            .reactive(move |patch| patch.set_hidden(step.get() > 2))
            .on_tap(move || if step.get_untracked() == 1 { next_from_driver() } else { next_from_days() });
        button(cx, "Back", ButtonVariant::Secondary, theme)
            .test_id("back")
            .reactive(move |patch| patch.set_hidden(!(2..=3).contains(&step.get())))
            .on_tap(move || step.update(|s| *s -= 1));

        cx.vstack(move |cx| {
            cx.reactive_text(move || driver.with(|d| format!("Booked for {}", d.name))).text_style(TextStyle::title(theme));
            button(cx, "New booking", ButtonVariant::Secondary, theme).test_id("new-booking").on_tap(start_again);
        })
        .gap(theme.m)
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| patch.set_hidden(step.get() != CONFIRMED));
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
