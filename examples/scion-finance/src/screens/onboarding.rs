//! Screens 1–5: the introduction, the two setup steps, the lock itself, and the passcode screen
//! that settings opens.

use scion::prelude::*;

use crate::data::{Appearance, Category, Day};
use crate::domain::budget::Standing;
use crate::domain::passcode::{DIGITS, Refusal, Request};
use crate::routes::Route;
use crate::security;
use crate::ui::{App, budget_bar, card, category_badge, section_heading, tile_colours};
use crate::unlock;

/// The three panels the introduction pages through: what it claims, and the line under it.
const SLIDES: [(&str, &str); 3] = [
    ("Every account, one number", "Balances, cards and cash add up to a net worth that moves as you spend."),
    ("Budgets that keep pace", "A budget knows how far into the month it is, so you see trouble before the month ends."),
    ("Stays on this phone", "The ledger is written to this device only. No sign-in, no server, nothing to leak."),
];

/// The currencies the setup step offers, in the order the picker lists them.
const CURRENCIES: [&str; 5] = ["USD", "EUR", "GBP", "JPY", "AUD"];

/// 1 — the paged introduction a first launch opens on. Each panel shows a piece of the application itself, not a symbol for it.
pub fn welcome(cx: &mut UiContext<'_>, app: App) {
    let (theme, router) = (app.theme, app.router);
    let active = cx.create_signal(0usize);
    let viewport = cx.viewport();
    let width = viewport.usable_width();
    let fit = Fit::of(viewport);
    // What the words and the button need comes first, and the picture takes what is left of the window.
    let words = SLIDES.iter().map(|(title, line)| {
        fit.height(title, TextStyle::display(theme).weight(800), 4) + fit.height(line, TextStyle::body(theme).line_height(1.4), 6)
    });
    let words = words.fold(0.0, f32::max) + theme.xl + theme.l;
    let stage = (viewport.usable_height() - words - 170.0).clamp(0.0, 380.0);
    // A picture that is squeezed says nothing. Large type gets the whole panel.
    let stage = if stage < 260.0 { 0.0 } else { stage };
    cx.screen(move |cx| {
        cx.vstack(move |cx| {
            cx.view(|_| {}).tag(SAFE_TOP_TAG);
            cx.scroll_view(ScrollAxis::Vertical, move |cx| {
                Carousel::new(SLIDES.len(), stage + words, theme).gap(0.0).mount(cx, active, move |cx| {
                    for (index, (title, line)) in SLIDES.into_iter().enumerate() {
                        cx.vstack(move |cx| {
                            if stage > 0.0 {
                                cx.zstack(move |cx| match index {
                                    0 => slide_worth(cx, theme),
                                    1 => slide_budgets(cx, theme),
                                    _ => slide_lock(cx, theme),
                                })
                                .a11y_hidden(true)
                                .align_items(Align::Center)
                                .justify_content(Justify::Center)
                                .width(Dimension::Percent(100.0))
                                .height(Dimension::Px(stage));
                            }
                            cx.text(title)
                                .text_style(title_that_fits(viewport, TextStyle::display(theme).weight(800), title))
                                .text_align(TextAlign::Center)
                                .a11y_role(A11yRole::Header);
                            cx.text(line)
                                .text_style(TextStyle::body(theme).color(theme.ink_secondary).line_height(1.4))
                                .text_align(TextAlign::Center);
                        })
                        .gap(theme.m)
                        .align_items(Align::Center)
                        .width(Dimension::Px(width))
                        .flex_shrink(0.0)
                        .padding(Theme::inset_vh(theme.s, fit.margin() + theme.xs))
                        .a11y_group()
                        .a11y_label(format!("{title}. {line}"));
                    }
                });
            })
            .flex_grow(1.0)
            .min_height(Dimension::Px(0.0))
            .width(Dimension::Percent(100.0));
            cx.vstack(move |cx| {
                button(cx, "Get started", ButtonVariant::Primary, theme)
                    .width(Dimension::Percent(100.0))
                    .max_width(Dimension::Px(420.0))
                    .haptic(HapticStyle::Medium)
                    .on_tap(move || router.push(Route::ProfileSetup));
            })
            .align_items(Align::Center)
            .padding(Insets { top: theme.s, bottom: theme.l, left: fit.margin(), right: fit.margin() })
            .width(Dimension::Percent(100.0));
            cx.view(|_| {}).tag(SAFE_BOTTOM_TAG);
        })
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
    })
    .tag(SAFE_SIDES_TAG)
    .background(theme.surface)
    .width(Dimension::Percent(100.0))
    .height(Dimension::Percent(100.0));
}

/// Type in a picture of the application stays as it is: it is drawn, and nobody has to read it.
fn drawn(style: TextStyle) -> TextStyle {
    style.max_scale(1.0)
}

/// Three cards of a wallet, one behind the other.
fn slide_worth(cx: &mut UiContext<'_>, theme: Theme) {
    let cards = [(5u8, "Index Fund", "$31,408.00", 0.86), (1, "Pocket", "$124.00", 0.93), (0, "Everyday", "$4,283.55", 1.0)];
    for (index, (colour, name, held, scale)) in cards.into_iter().enumerate() {
        let (from, to) = tile_colours(colour);
        let ink = 0xFFFF_FFFF;
        cx.vstack(move |cx| {
            cx.text(name).text_style(drawn(TextStyle::label(theme).weight(600).color(ink)));
            Spacer::new(cx);
            cx.text(held).text_style(drawn(TextStyle::title(theme).size(28.0).weight(700).tabular().color(ink)));
        })
        .padding(Theme::inset(20.0))
        .width(Dimension::Px(280.0 * scale))
        .height(Dimension::Px(172.0))
        .margin(Insets { top: 96.0 * (index as f32 - 1.0), ..Insets::ZERO })
        .corner_radius(24.0)
        .background(to)
        .gradient(Gradient::linear(50.0, [from, to]))
        .shadow(Shadow::new(0x0B12_2040, 10.0, 28.0))
        .entrance_stagger(index, 90);
    }
}

/// Two budgets with where the month is.
fn slide_budgets(cx: &mut UiContext<'_>, theme: Theme) {
    cx.vstack(move |cx| {
        for (index, (category, spent, line)) in
            [(Category::Groceries, 0.42, "$348 left"), (Category::Dining, 0.78, "$66 left"), (Category::Transport, 1.0, "$12 over")]
                .into_iter()
                .enumerate()
        {
            cx.vstack(move |cx| {
                cx.hstack(move |cx| {
                    category_badge(cx, category, 36.0, theme);
                    cx.text(category.label()).text_style(drawn(TextStyle::body(theme).weight(600))).flex_grow(1.0);
                    cx.text(line).text_style(drawn(TextStyle::label(theme).weight(600).color(theme.ink_secondary).tabular()));
                })
                .gap(theme.m)
                .align_items(Align::Center)
                .width(Dimension::Percent(100.0));
                budget_bar(cx, Standing { expected: 0.6, ..Standing::of(100, (spent * 100.0 + if spent >= 1.0 { 1.0 } else { 0.0 }) as i64, Day::new(2027, 1, 15)) }, theme);
            })
            .gap(theme.s)
            .padding(Theme::inset(theme.l))
            .width(Dimension::Percent(100.0))
            .corner_radius(theme.radius_card)
            .background(theme.surface_elevated)
            .entrance_stagger(index, 90);
        }
    })
    .gap(theme.m)
    .width(Dimension::Px(292.0));
}

/// The lock, and the four digits that open it.
fn slide_lock(cx: &mut UiContext<'_>, theme: Theme) {
    cx.vstack(move |cx| {
        cx.zstack(move |cx| {
            Icon::system("lock.shield.fill", 72.0, theme.accent_ink).mount(cx);
        })
        .width(Dimension::Px(148.0))
        .height(Dimension::Px(148.0))
        .align_items(Align::Center)
        .justify_content(Justify::Center)
        .corner_radius(44.0)
        .background(theme.accent);
        cx.hstack(move |cx| {
            for index in 0..DIGITS {
                cx.view(|_| {})
                    .width(Dimension::Px(16.0))
                    .height(Dimension::Px(16.0))
                    .corner_radius(8.0)
                    .background(if index < 3 { theme.accent } else { theme.chip_bg })
                    .entrance_stagger(index, 90);
            }
        })
        .gap(theme.l);
    })
    .gap(theme.xxl)
    .align_items(Align::Center);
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
        vec![Rule::email("That is not an email address")],
    );
    let form = Form::new(cx, vec![name, email]);
    let begins = cx.create_signal(0usize);
    let currency = cx.create_signal(CURRENCIES.iter().position(|c| *c == saved.currency).unwrap_or(0));

    super::pushed(cx, app, "About you", move |cx| {
        super::say_what_was_lost(cx, theme, &[name, email]);
        cx.text("What to call you, and what your money is counted in. The email is only shown on your page, and can stay empty.")
            .text_style(TextStyle::body(theme).color(theme.ink_secondary).line_height(1.4));
        card(cx, theme, move |cx| {
            name.mount(cx, "Name", "Alex Mercer", theme);
            email.mount(cx, "Email, if you like", "alex@example.com", theme);
            native_select_picker(cx, "Currency", &CURRENCIES, currency, theme);
        })
        .gap(theme.m);
        section_heading(cx, "Begin with", theme, None);
        SegmentedControl::new(&["An example year", "Nothing"], theme).mount_native(cx, "Begin with", begins);
        cx.reactive_text(move || {
            if begins.get() == 0 {
                "Accounts, payments and goals that are made up, to look around in. You can empty it at any time.".to_string()
            } else {
                "An empty ledger. You add your first account next.".to_string()
            }
        })
        .text_style(TextStyle::label(theme).color(theme.ink_secondary).line_height(1.4));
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
                // Nobody has written anything down yet, so nothing is lost by going back and choosing again.
                if begins.get() == 1 {
                    store.reset_to_nothing();
                } else if store.with(|l| l.accounts.is_empty()) {
                    store.reset();
                }
                router.push(Route::SecuritySetup);
            });
    });
}

/// 3 — offer the lock, and take the PIN if it is accepted.
pub fn security_setup(cx: &mut UiContext<'_>, app: App) {
    let (theme, router) = (app.theme, app.router);
    let wants_lock = cx.create_signal(true);
    let wants_face = cx.create_signal(true);
    let sensor = security::recognises_by();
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
            if let Some(sensor) = sensor {
                toggle_switch(cx, format!("Open with {sensor}"), wants_face, theme)
                    .reactive(move |patch| patch.set_hidden(!wants_lock.get()));
            }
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
                app.store.update_profile(|p| p.recognise = sensor.is_some() && wants_lock.get() && wants_face.get());
                app.warn_if_unsaved();
                unlock();
                router.refresh_gate();
                router.pop_to_root(false);
            });
    });
}

/// How high the closed wallet on the lock is.
const CLOSED_WALLET: f32 = 152.0;

/// The cards of the wallet with nothing on them, and a lock on the one in front. Whoever holds the phone has not said yet who they
/// are, so there is no name, no amount, and no more or fewer cards than for anybody else.
fn closed_wallet(cx: &mut UiContext<'_>) {
    cx.zstack(move |cx| {
        for (index, (colour, scale)) in [(5u8, 0.84), (1, 0.92), (0, 1.0)].into_iter().enumerate() {
            let (from, to) = tile_colours(colour);
            cx.zstack(move |cx| {
                if index == 2 {
                    Icon::system("lock.fill", 34.0, 0xFFFF_FFFF).mount(cx);
                }
            })
            .align_items(Align::Center)
            .justify_content(Justify::Center)
            .width(Dimension::Px(196.0 * scale))
            .height(Dimension::Px(120.0))
            .margin(Insets { top: 32.0 * (index as f32 - 1.0), ..Insets::ZERO })
            .corner_radius(20.0)
            .background(to)
            .gradient(Gradient::linear(50.0, [from, to]))
            .shadow(Shadow::new(0x0B12_2033, 6.0, 18.0))
            .entrance_stagger(index, 70);
        }
    })
    .a11y_hidden(true)
    .align_items(Align::Center)
    .justify_content(Justify::Center)
    .width(Dimension::Percent(100.0))
    .height(Dimension::Px(CLOSED_WALLET));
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
    // The digits and the buttons stay above the keyboard, which takes two fifths of a phone. The cards take what that leaves.
    let (viewport, fit) = (cx.viewport(), Fit::of(cx.viewport()));
    let words = fit.height(&greeting, TextStyle::title(theme).weight(800), 2) + fit.height("Enter your passcode", TextStyle::body(theme), 2);
    let buttons = if security::recognises_by().is_some() { 2.0 } else { 1.0 };
    let needed = CLOSED_WALLET + words + 52.0 + buttons * (48.0 + theme.m) + 5.0 * theme.m;
    let has_room = viewport.height * 0.6 - viewport.safe_insets.top >= needed;

    PageScaffold::new(theme).scrollable(false).mount(cx, move |cx| {
        cx.vstack(move |cx| {
            if has_room {
                closed_wallet(cx);
            } else {
                cx.zstack(move |cx| {
                    Icon::system("lock.fill", 34.0, theme.accent).mount(cx);
                })
                .width(Dimension::Px(84.0))
                .height(Dimension::Px(84.0))
                .justify_content(Justify::Center)
                .align_items(Align::Center)
                .corner_radius(28.0)
                .background(theme.accent_soft);
            }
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
            .text_style(TextStyle::body(theme).color(theme.ink_secondary))
            .text_align(TextAlign::Center);
            let entry = otp_pin_input(cx, pin, DIGITS, theme).id();
            let attempt = move || match store.opens_to(&pin.get_untracked()) {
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
            };
            // The last digit opens it. It is seen for a moment first, or nobody knows whether it was taken.
            cx.use_effect(move || {
                if pin.with(|digits| digits.chars().count() == DIGITS) {
                    scion::scion_core::after_ms(150, move || {
                        if pin.with(|digits| digits.chars().count() == DIGITS) {
                            attempt();
                        }
                    });
                }
            });
            cx.view(|_| {}).height(Dimension::Px(theme.s));
            button(cx, "Unlock", ButtonVariant::Primary, theme)
                .width(Dimension::Percent(100.0))
                .max_width(Dimension::Px(320.0))
                .haptic(HapticStyle::Light)
                .on_tap(attempt);
            if let Some(sensor) = security::recognises_by().filter(|_| store.may_recognise()) {
                let recognised = cx.create_signal(false);
                let to_screen = cx.ui_poster();
                let look = move || {
                    let to_screen = to_screen.clone();
                    security::recognise(move || to_screen(Box::new(move || recognised.set(true))));
                };
                cx.use_effect(move || {
                    if recognised.get() {
                        scion::scion_core::after_ms(0, move || {
                            unlock();
                            router.refresh_gate();
                        });
                    }
                });
                // It looks by itself once the lock is there, and again when it is asked to.
                scion::scion_core::after_ms(400, look.clone());
                button(cx, format!("Use {sensor}"), ButtonVariant::Secondary, theme)
                    .width(Dimension::Percent(100.0))
                    .max_width(Dimension::Px(320.0))
                    .on_tap(look);
            }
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
        AlertDialog::new(
            "Start over?",
            "Everything in the locked ledger is erased and a new one is made. Nothing can be recovered.",
            theme,
        )
        .confirm_label("Start over")
        .cancel_label("Not now")
        .destructive(true)
        .mount_native(cx, confirm_reset, move || {
            store.erase();
            if !app.warn_if_unsaved() {
                crate::start_over();
            }
        });
    });
}

/// 5 — change the passcode, or turn the lock off.
pub fn pin_management(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, toasts) = (app.theme, app.store, app.toasts);
    let current = cx.create_signal(String::new());
    let fresh = cx.create_signal(String::new());
    // Whether a passcode is set *now*, which decides whether one has to be proved. It cannot
    // change while this screen is up: saving pops it.
    let already_locked = store.profile().lock;
    let on = cx.create_signal(already_locked);

    super::form(cx, app, "Passcode", Vec::new(), move |cx| {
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
                crate::ui::section_heading(cx, "Confirm it", theme, None);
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
            crate::ui::section_heading(cx, "Change it", theme, None);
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
                        super::close(app);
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
