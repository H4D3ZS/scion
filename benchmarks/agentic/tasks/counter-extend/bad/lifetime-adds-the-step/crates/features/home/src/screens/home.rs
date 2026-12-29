use scion::prelude::*;

const STEPS: [i32; 3] = [1, 5, 10];
const KEPT: usize = 5;

/// The Home tab: a status banner, a responsive stat grid and a counter card. Returns the
/// screen's root so the shell can show or hide it. `lifetime` counts the taps on Increment.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme, lifetime: Signal<u32>) -> NodeBuilder<'a> {
    let count = cx.use_state(0i32);
    let selected = cx.use_state(0usize);
    let history = cx.use_state(Vec::<i32>::new());
    let step = move || STEPS.get(selected.get()).copied().unwrap_or(1);
    let change = move |value: i32| {
        count.set(value);
        history.update(|values| {
            values.push(value);
            if values.len() > KEPT {
                values.remove(0);
            }
        });
    };
    cx.vstack(move |cx| {
        app_bar(cx, "app", theme);

        StatusBanner::info("Running on authentic OS primitives via scion-ui.", theme)
            .title("Ready")
            .mount(cx);

        ResponsiveGrid::columns(1, 2, 3).gap(theme.m).mount_items(
            cx,
            &[
                ("Status", "Online", "Healthy"),
                ("Layout", cx.responsive("Compact", "Medium", "Expanded"), "Responsive"),
            ],
            |cx, _, (label, value, caption)| {
                StatTile::new(*label, *value, theme)
                    .caption(*caption)
                    .mount(cx);
            },
        );

        card(cx, theme, move |cx| {
            cx.reactive_text(move || format!("Taps: {}", count.get()))
                .tag("counter")
                .text_style(TextStyle::title(theme).tabular());

            segmented_control(cx, &["+1", "+5", "+10"], selected, theme);

            cx.hstack(move |cx| {
                button(cx, "Increment (+1)", ButtonVariant::Primary, theme)
                    .tag("increment")
                    .width(Dimension::Auto)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0))
                    .reactive(move |patch| patch.set_text(format!("Increment (+{})", step())))
                    .on_tap(move || {
                        change(count.get_untracked() + step());
                        lifetime.update(|n| *n += step().unsigned_abs());
                    });

                button(cx, "Reset", ButtonVariant::Secondary, theme)
                    .width(Dimension::Auto)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0))
                    .on_tap(move || {
                        if count.get_untracked() != 0 {
                            change(0);
                        }
                    });
            })
            .gap(theme.s)
            .width(Dimension::Percent(100.0));

            cx.reactive_text(move || {
                let values: Vec<String> = history.get().iter().map(i32::to_string).collect();
                if values.is_empty() { "No history yet".to_string() } else { format!("History: {}", values.join(", ")) }
            })
            .test_id("history")
            .text_style(TextStyle::caption(theme));
        });
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
