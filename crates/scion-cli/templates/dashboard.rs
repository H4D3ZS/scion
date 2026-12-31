use scion::prelude::*;

/// Navigation destinations: `(symbol, label)`.
const TABS: [(&str, &str); 4] = [
    ("chart.bar.fill", "Overview"),
    ("list.bullet.rectangle", "Activity"),
    ("creditcard.fill", "Accounts"),
    ("gearshape.fill", "Settings"),
];

/// Constructs `__SCION_APP_NAME__`: a fintech / SaaS dashboard on Scion's first-party
/// dashboard blocks, with adaptive navigation (bottom glass dock on phones, side rail on tablets).
///
/// **`scion verify` looks at the first tab and at no other.** A signal chooses the tab here, and only the routes of a router can be
/// opened one by one. To have every screen looked at, make them routes and list them in `Route::every_route`, as an app from
/// `scion new` without `--template` does.
pub fn build_app(rt: &mut Runtime) {
    let theme = Theme::preset(Preset::Fintech, rt.viewport().dark_mode);
    let tab = rt.create_signal(0usize);
    rt.build(move |cx| {
        cx.screen(move |cx| {
            adaptive_nav(
                cx,
                "__SCION_APP_NAME__",
                &TABS,
                theme,
                move |i| tab.get() == i,
                move |i| tab.set(i),
                move |cx| {
                    page(cx, 0, tab, theme, move |cx| overview(cx, theme));
                    page(cx, 1, tab, theme, move |cx| activity(cx, theme));
                    page(cx, 2, tab, theme, move |cx| accounts(cx, theme));
                    page(cx, 3, tab, theme, move |cx| settings(cx, theme));
                },
            );
        })
        .background(theme.surface)
        .avoid_keyboard(KeyboardBehavior::PadBottom);
    });
}

/// A tab page: a responsive `PageScaffold` shown while its tab is active.
fn page(
    cx: &mut UiContext<'_>,
    index: usize,
    tab: Signal<usize>,
    theme: Theme,
    body: impl FnOnce(&mut UiContext<'_>),
) {
    PageScaffold::new(theme)
        .gap(theme.l)
        .mount(cx, body)
        .ignore_safe_area()
        .reactive(move |patch| patch.set_hidden(tab.get() != index));
}

fn ledger(cx: &mut UiContext<'_>, theme: Theme) {
    for item in [
        LedgerItem {
            symbol: "cup.and.saucer.fill".into(),
            title: "Coffee".into(),
            subtitle: "Food & drink".into(),
            status: ("Pending".into(), Tone::Warning),
            amount: "-$4.50".into(),
            incoming: false,
        },
        LedgerItem {
            symbol: "building.columns.fill".into(),
            title: "Payroll".into(),
            subtitle: "Income".into(),
            status: ("Cleared".into(), Tone::Success),
            amount: "+$3,200.00".into(),
            incoming: true,
        },
    ] {
        activity_ledger_row(cx, &item, theme).on_tap(|| {});
    }
}

fn overview(cx: &mut UiContext<'_>, theme: Theme) {
    styled_text(cx, "Overview", TextStyle::display(theme));
    cx.vstack(|cx| {
        for m in [
            Metric::new("Balance", "$12,480", "+4.2%", Trend::Up, &[8.0, 9.0, 9.5, 10.0, 11.0, 12.5]),
            Metric::new("Spend", "$2,140", "-6.0%", Trend::Down, &[3.0, 2.8, 2.6, 2.5, 2.2, 2.1]).lower_is_better(),
        ] {
            metric_card(cx, &m, theme);
        }
    })
    .tag(GridColumns::new(1, 2, 2).tag())
    .gap(theme.m)
    .width(Dimension::Percent(100.0));
    data_list_card(cx, "Recent activity", Some("See all"), theme, || {}, |cx| ledger(cx, theme));
}

fn activity(cx: &mut UiContext<'_>, theme: Theme) {
    styled_text(cx, "Activity", TextStyle::display(theme));
    let range = cx.create_signal(0usize);
    segmented_control(cx, &["Week", "Month", "Year"], range, theme);
    data_list_card(cx, "Transactions", None, theme, || {}, |cx| ledger(cx, theme));
}

fn accounts(cx: &mut UiContext<'_>, theme: Theme) {
    styled_text(cx, "Accounts", TextStyle::display(theme));
    let goal = cx.create_signal(0.64f32);
    card(cx, theme, move |cx| {
        cx.hstack(move |cx| {
            progress_ring(cx, goal, 88.0, "Goal", theme);
            cx.vstack(|cx| {
                key_value_row(cx, "Saved", "$6,400", true, theme);
                key_value_row(cx, "Target", "$10,000", true, theme);
            })
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0));
        })
        .align_items(Align::Center)
        .gap(theme.l)
        .width(Dimension::Percent(100.0));
    });
}

fn settings(cx: &mut UiContext<'_>, theme: Theme) {
    styled_text(cx, "Settings", TextStyle::display(theme));
    let alerts = cx.create_signal(true);
    let biometrics = cx.create_signal(false);
    toggle_switch(cx, "Spending alerts", alerts, theme);
    toggle_switch(cx, "Unlock with Face ID", biometrics, theme);
    list_row(cx, "lock.shield", "Security", theme).on_tap(|| {});
}
