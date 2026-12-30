//! Screens 1–5: the introduction, the two setup steps, the lock itself, and the passcode screen
//! that settings opens.

use scion::prelude::*;

use crate::data::Appearance;
use crate::domain::passcode::{DIGITS, Refusal, Request};
use crate::routes::Route;
use crate::ui::App;
use crate::unlock;

/// The three panels the introduction pages through.
const SLIDES: [(&str, &str, &str); 3] = [
    (
        "chart.pie.fill",
        "Every account, one number",
        "Balances, cards and cash add up to a net worth that moves as you spend.",
    ),
    (
        "target",
        "Budgets that keep pace",
        "A budget knows how far into the month it is, so you see trouble before the month ends.",
    ),
    (
        "lock.shield.fill",
        "Stays on this phone",
        "The ledger is written to this device only. No sign-in, no server, nothing to leak.",
    ),
];

/// The currencies the setup step offers, in the order the picker lists them.
const CURRENCIES: [&str; 5] = ["USD", "EUR", "GBP", "JPY", "AUD"];

/// 1 — the paged introduction a first launch opens on.
pub fn welcome(cx: &mut UiContext<'_>, app: App) {
    let theme = app.theme;
    let router = app.router;
    let active = cx.create_signal(0usize);
    // A slide is the full content column: the scaffold's gutters are already off the viewport.
    let slide_width = (cx.viewport().width - 40.0).max(240.0);
    PageScaffold::new(theme).scrollable(false).mount_with_footer(
        cx,
        move |cx| {
            cx.view(|_| {}).height(Dimension::Px(theme.l));
            carousel(cx, SLIDES.len(), 420.0, active, theme, move |cx| {
                for (symbol, title, body) in SLIDES {
                    cx.vstack(move |cx| {
                        cx.zstack(move |cx| {
                            Icon::system(symbol, 56.0, theme.accent).mount(cx);
                        })
                        .width(Dimension::Px(120.0))
                        .height(Dimension::Px(120.0))
                        .justify_content(Justify::Center)
                        .align_items(Align::Center)
                        .corner_radius(36.0)
                        .background(theme.accent_soft);
                        cx.text(title)
                            .text_style(TextStyle::display(theme).weight(800))
                            .text_align(TextAlign::Center)
                            .a11y_role(A11yRole::Header);
                        cx.text(body)
                            .text_style(TextStyle::body(theme).color(theme.ink_secondary).line_height(1.4))
                            .text_align(TextAlign::Center);
                    })
                    .gap(theme.l)
                    .align_items(Align::Center)
                    .justify_content(Justify::Center)
                    .width(Dimension::Px(slide_width))
                    .height(Dimension::Percent(100.0))
                    .padding(Theme::inset_vh(theme.xl, theme.m))
                    .a11y_group()
                    .a11y_label(format!("{title}. {body}"));
                }
            });
        },
        move |cx| {
            sticky_bar(cx, theme, move |cx| {
                button(cx, "Get started", ButtonVariant::Primary, theme)
                    .width(Dimension::Percent(100.0))
                    .haptic(HapticStyle::Light)
                    .on_tap(move || router.push(Route::ProfileSetup));
            });
        },
    );
}

/// 2 — name, email and the currency every amount is then written in.
pub fn profile_setup(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let saved = store.profile();
    let name = Field::new(
        cx,
        saved.name.clone(),
        vec![Rule::required("We need something to call you"), Rule::min_len(2, "That is too short to be a name")],
    );
    let email = Field::new(
        cx,
        saved.email.clone(),
        vec![Rule::required("An address, so a statement has somewhere to go"), Rule::email("That is not an email address")],
    );
    let form = Form::new(cx, vec![name, email]);
    let currency = cx.create_signal(CURRENCIES.iter().position(|c| *c == saved.currency).unwrap_or(0));

    super::pushed(cx, app, "About you", move |cx| {
        cx.text("Two details and a currency. Everything else the app works out for itself.")
            .text_style(TextStyle::body(theme).color(theme.ink_secondary).line_height(1.4));
        card(cx, theme, move |cx| {
            name.mount(cx, "Name", "Alex Mercer", theme);
            email.mount(cx, "Email", "alex@example.com", theme);
            select_picker(cx, "Currency", &CURRENCIES, currency, theme);
        })
        .gap(theme.m);
        button(cx, "Continue", ButtonVariant::Primary, theme)
            .width(Dimension::Percent(100.0))
            .haptic(HapticStyle::Light)
            .on_tap(move || {
                if !form.submit() {
                    return;
                }
                let (full_name, address) = (name.value.get(), email.value.get());
                let picked = CURRENCIES[currency.get().min(CURRENCIES.len() - 1)].to_string();
                store.update_profile(move |p| {
                    p.name = full_name;
                    p.email = address;
                    p.currency = picked;
                });
                router.push(Route::SecuritySetup);
            });
    });
}

/// 3 — offer the lock, and take the PIN if it is accepted.
pub fn security_setup(cx: &mut UiContext<'_>, app: App) {
    let (theme, router) = (app.theme, app.router);
    let wants_lock = cx.create_signal(true);
    let pin = cx.create_signal(String::new());
    let toasts = app.toasts;

    super::pushed(cx, app, "Security", move |cx| {
        cx.text("A four-digit passcode is asked for every time the app is opened cold. It never leaves the phone and it is not a password for anything else.")
            .text_style(TextStyle::body(theme).color(theme.ink_secondary).line_height(1.4));
        card(cx, theme, move |cx| {
            toggle_switch(cx, "Require a passcode", wants_lock, theme);
            cx.vstack(move |cx| {
                cx.text("Choose four digits")
                    .text_style(TextStyle::label(theme).color(theme.ink_secondary));
                otp_pin_input(cx, pin, DIGITS, theme);
            })
            .gap(theme.s)
            .align_items(Align::Center)
            .width(Dimension::Percent(100.0))
            .reactive(move |patch| patch.set_hidden(!wants_lock.get()));
        })
        .gap(theme.m);
        button(cx, "Finish setup", ButtonVariant::Primary, theme)
            .width(Dimension::Percent(100.0))
            .haptic(HapticStyle::Medium)
            .on_tap(move || {
                let request = Request { current: String::new(), lock: wants_lock.get(), fresh: pin.get() };
                if let Err(refusal) = app.store.change_lock(&request) {
                    toasts.show(StatusKind::Danger, refusal.message());
                    return;
                }
                app.warn_if_unsaved();
                unlock();
                router.refresh_gate();
                router.pop_to_root(false);
            });
    });
}

/// 4 — the lock, shown over every tab while the gate is closed.
pub fn lock_screen(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let pin = cx.create_signal(String::new());
    let refused = cx.create_signal(None::<Refusal>);
    let confirm_reset = cx.create_signal(false);
    let profile = store.profile();
    let greeting = match profile.name.split(' ').next().filter(|name| !name.is_empty()) {
        Some(name) => format!("Hello, {name}"),
        None => "Hello".to_string(),
    };

    PageScaffold::new(theme).scrollable(false).mount(cx, move |cx| {
        cx.vstack(move |cx| {
            cx.zstack(move |cx| {
                Icon::system("lock.fill", 34.0, theme.accent).mount(cx);
            })
            .width(Dimension::Px(84.0))
            .height(Dimension::Px(84.0))
            .justify_content(Justify::Center)
            .align_items(Align::Center)
            .corner_radius(28.0)
            .background(theme.accent_soft);
            cx.text(greeting)
                .text_style(TextStyle::title(theme).weight(800))
                .a11y_role(A11yRole::Header);
            cx.reactive_text(move || {
                match refused.get() {
                    None => "Enter your passcode".to_string(),
                    Some(Refusal::Wrong) => "That is not the passcode".into(),
                    Some(other) => other.message().into(),
                }
            })
            .reactive(move |patch| {
                patch.set_text_color(if refused.get().is_some() { theme.danger } else { theme.ink_secondary });
            })
            .text_style(TextStyle::body(theme).color(theme.ink_secondary));
            let entry = otp_pin_input(cx, pin, DIGITS, theme).id();
            cx.view(|_| {}).height(Dimension::Px(theme.s));
            button(cx, "Unlock", ButtonVariant::Primary, theme)
                .width(Dimension::Percent(100.0))
                .max_width(Dimension::Px(320.0))
                .haptic(HapticStyle::Light)
                .on_tap(move || {
                    match store.opens_to(&pin.get()) {
                        Ok(()) => {
                            refused.set(None);
                            unlock();
                            router.refresh_gate();
                        }
                        Err(refusal) => {
                            refused.set(Some(refusal));
                            pin.set(String::new());
                            shake_motion(entry).play();
                        }
                    }
                });
            // A ledger restored to another phone says it is locked, and the passcode stayed behind.
            // Nothing opens that one, so the way out is the way that shows nothing: a new ledger.
            button(cx, "Start over", ButtonVariant::Destructive, theme)
                .width(Dimension::Percent(100.0))
                .max_width(Dimension::Px(320.0))
                .reactive(move |patch| patch.set_hidden(refused.get() != Some(Refusal::Unreadable)))
                .on_tap(move || confirm_reset.set(true));
        })
        .gap(theme.m)
        .align_items(Align::Center)
        .justify_content(Justify::Center)
        .flex_grow(1.0)
        .width(Dimension::Percent(100.0));
        alert_dialog(
            cx,
            "Start over?",
            "Everything in the locked ledger is erased and a new one is made. Nothing can be recovered.",
            "Start over",
            confirm_reset,
            theme,
            move || {
                store.erase();
                if !app.warn_if_unsaved() {
                    request_rebuild();
                }
            },
        );
    });
}

/// 5 — change the passcode, or turn the lock off.
pub fn pin_management(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router, toasts) = (app.theme, app.store, app.router, app.toasts);
    let current = cx.create_signal(String::new());
    let fresh = cx.create_signal(String::new());
    // Whether a passcode is set *now*, which decides whether one has to be proved. It cannot
    // change while this screen is up: saving pops it.
    let already_locked = store.profile().lock;
    let on = cx.create_signal(already_locked);

    super::pushed(cx, app, "Passcode", move |cx| {
        card(cx, theme, move |cx| {
            toggle_switch(cx, "Require a passcode", on, theme);
            cx.text("Turning this off clears the stored digits.")
                .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
        })
        .gap(theme.s);
        // The passcode already set is asked for whichever way the toggle is left: the
        // specification requires it both to change the passcode and to turn the lock off, and
        // turning it off is the half that clears the stored digits. So this card stays up even
        // when the toggle is off — otherwise there would be nowhere to prove it.
        if already_locked {
            cx.vstack(move |cx| {
                crate::ui::section_heading(cx, "CONFIRM IT", theme, None);
                card(cx, theme, move |cx| {
                    cx.text("Current passcode")
                        .text_style(TextStyle::label(theme).color(theme.ink_secondary));
                    otp_pin_input(cx, current, DIGITS, theme);
                })
                .gap(theme.s);
            })
            .gap(theme.s)
            .width(Dimension::Percent(100.0));
        }
        cx.vstack(move |cx| {
            crate::ui::section_heading(cx, "CHANGE IT", theme, None);
            card(cx, theme, move |cx| {
                cx.text("New passcode").text_style(TextStyle::label(theme).color(theme.ink_secondary));
                otp_pin_input(cx, fresh, DIGITS, theme);
            })
            .gap(theme.s);
        })
        .gap(theme.s)
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| patch.set_hidden(!on.get()));
        button(cx, "Save", ButtonVariant::Primary, theme)
            .width(Dimension::Percent(100.0))
            .on_tap(move || {
                let request = Request { current: current.get(), lock: on.get(), fresh: fresh.get() };
                match app.store.change_lock(&request) {
                    Ok(locked) => {
                        app.confirm(if locked { "Passcode saved" } else { "Passcode turned off" });
                        router.pop();
                    }
                    Err(refusal) => toasts.show(StatusKind::Danger, refusal.message()),
                }
            });
    });
}

/// The appearance row the settings screen shows, kept here beside the rest of the owner's
/// preferences so both screens read the same list.
#[must_use]
pub fn appearance_index(appearance: Appearance) -> usize {
    Appearance::ALL.iter().position(|a| *a == appearance).unwrap_or(0)
}
