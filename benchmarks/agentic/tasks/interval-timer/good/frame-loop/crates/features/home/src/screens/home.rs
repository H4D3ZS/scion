use scion::prelude::*;

/// Name, round and end of each phase, in milliseconds since the start.
const PLAN: [(&str, u8, u64); 5] =
    [("Work", 1, 20_000), ("Rest", 1, 30_000), ("Work", 2, 50_000), ("Rest", 2, 60_000), ("Work", 3, 80_000)];

/// Interval timer: everything follows from the time spent, measured once per frame. Start and pause
/// take each other's place.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let spent = cx.use_state(0u64);
    let started = cx.use_state(false);
    let run = cx.use_state(None::<u64>);
    let runs = cx.use_state(0u64);
    let now = move || PLAN.iter().find(|(_, _, end)| spent.get() < *end).copied();
    let start = move || {
        if run.get_untracked().is_some() || spent.get_untracked() >= 80_000 {
            return;
        }
        started.set(true);
        runs.update(|n| *n += 1);
        let this = Some(runs.get_untracked());
        run.set(this);
        let mut last = None;
        frame_loop(move |ms| {
            if run.get_untracked() != this {
                return false;
            }
            let step = ms - last.replace(ms).unwrap_or(ms);
            spent.update(|s| *s += step);
            let going = spent.get_untracked() < 80_000;
            if !going {
                run.set(None);
            }
            going
        });
    };
    cx.vstack(move |cx| {
        app_bar(cx, "Intervals", theme);
        cx.reactive_text(move || match now() {
            _ if !started.get() => "Ready".to_string(),
            Some((name, _, _)) => name.to_string(),
            None => "Done".to_string(),
        })
        .test_id("phase")
        .text_style(TextStyle::title(theme));
        cx.reactive_text(move || {
            let left = now().map_or(0, |(_, _, end)| end - spent.get()).div_ceil(1000);
            format!("0:{left:02}")
        })
        .test_id("remaining")
        .text_style(TextStyle::title(theme));
        cx.reactive_text(move || format!("Round {} of 3", now().map_or(3, |(_, round, _)| round)))
            .test_id("round")
            .text_style(TextStyle::body(theme));
        button(cx, "Start", ButtonVariant::Primary, theme)
            .test_id("start")
            .reactive(move |patch| patch.set_hidden(run.get().is_some()))
            .on_tap(start);
        button(cx, "Pause", ButtonVariant::Primary, theme)
            .test_id("pause")
            .reactive(move |patch| patch.set_hidden(run.get().is_none()))
            .on_tap(move || run.set(None));
        button(cx, "Reset", ButtonVariant::Secondary, theme).test_id("reset").on_tap(move || {
            run.set(None);
            started.set(false);
            spent.set(0);
        });
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
