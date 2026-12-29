//! Screens 1–2: the introduction a first launch opens on, and what the traveller is after.

use scion::prelude::*;

use crate::begin;
use crate::data::{Pace, Region};
use crate::routes::Route;
use crate::ui::{App, InterestPicker, eyebrow, hero_meta, hero_title, on_media};

/// The three panels the introduction pages through: `(plate seed, eyebrow, claim, line)`.
const SLIDES: [(u32, &str, &str, &str); 3] = [
    (
        2,
        "Everywhere",
        "Pick a feeling, not a pin",
        "Twelve countries and twenty-four cities, each with the season it is worth seeing in.",
    ),
    (
        10,
        "Every day",
        "A trip you can actually walk",
        "Plan a day by the hour, move a stop with a tap, and see what it costs as you go.",
    ),
    (
        6,
        "Offline",
        "Yours, on this phone",
        "Saved places, lists and journeys are written here. No account, no server, nothing to leak.",
    ),
];

/// 1 — the full-bleed introduction a first launch opens on.
pub fn welcome(cx: &mut UiContext<'_>, app: App) {
    let (theme, router) = (app.theme, app.router);
    let active = cx.create_signal(0usize);
    let vp = cx.viewport();
    let slide_width = vp.width.max(280.0);
    let stage = (vp.height * 0.62).clamp(320.0, 560.0);
    let (dark, _) = on_media();

    cx.screen(move |cx| {
        cx.vstack(move |cx| {
            Carousel::new(SLIDES.len(), stage, theme).gap(0.0).mount(cx, active, move |cx| {
                for (seed, brow, claim, line) in SLIDES {
                    cx.zstack(move |cx| {
                        crate::ui::plate(cx, seed, claim, theme);
                        cx.vstack(move |cx| {
                            cx.view(|_| {})
                                .width(Dimension::Percent(100.0))
                                .height(Dimension::Px(120.0))
                                .gradient(Gradient::linear(90.0, [dark & 0xFFFF_FF00, dark]))
                                .a11y_hidden(true);
                            cx.vstack(move |cx| {
                                eyebrow(cx, brow, theme);
                                hero_title(cx, claim, theme);
                                hero_meta(cx, line, theme);
                            })
                            .gap(theme.xs)
                            .padding(Theme::inset_vh(theme.l, theme.l))
                            .width(Dimension::Percent(100.0))
                            .background(dark);
                        })
                        .align_self(Align::End)
                        .justify_content(Justify::End)
                        .width(Dimension::Percent(100.0));
                    })
                    .width(Dimension::Px(slide_width))
                    .min_width(Dimension::Px(slide_width))
                    .flex_shrink(0.0)
                    .height(Dimension::Percent(100.0))
                    .justify_content(Justify::End)
                    .a11y_group()
                    .a11y_label(format!("{claim}. {line}"));
                }
            });
            cx.vstack(move |cx| {
                button(cx, "Start exploring", ButtonVariant::Primary, theme)
                    .width(Dimension::Percent(100.0))
                    .haptic(HapticStyle::Medium)
                    .on_tap(move || router.push(Route::Taste));
                cx.text("You can change any of this later.")
                    .text_style(TextStyle::caption(theme).color(theme.ink_secondary))
                    .text_align(TextAlign::Center)
                    .width(Dimension::Percent(100.0));
            })
            .gap(theme.s)
            .flex_grow(1.0)
            .justify_content(Justify::Center)
            .padding(Theme::inset_vh(theme.l, theme.l))
            .width(Dimension::Percent(100.0));
            cx.view(|_| {}).tag(SAFE_BOTTOM_TAG).width(Dimension::Percent(100.0));
        })
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
    })
    .tag(SAFE_SIDES_TAG)
    .background(theme.surface)
    .width(Dimension::Percent(100.0))
    .height(Dimension::Percent(100.0));
}

/// 2 — what the traveller is there for, how fast they move, and where they start from.
pub fn taste(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let me = store.traveller();

    let name = Field::new(
        cx,
        me.name.clone(),
        vec![
            Rule::required("We need something to call you"),
            Rule::min_len(2, "That is too short to be a name"),
        ],
    );
    let picker = InterestPicker::new(cx, &me.interests);
    let form = Form::new(cx, vec![name, picker.answered]);
    let pace = cx.create_signal(Pace::ALL.iter().position(|p| *p == me.pace).unwrap_or(1));
    let home = cx.create_signal(Region::ALL.iter().position(|r| *r == me.home).unwrap_or(0));
    let regions: Vec<&str> = Region::ALL.iter().map(|r| r.label()).collect();
    let paces: Vec<&str> = Pace::ALL.iter().map(|p| p.label()).collect();

    super::pushed(cx, app, "What you are after", move |cx| {
        crate::ui::prose(
            cx,
            "Three answers, and the places you see are the ones worth your time. Nothing here is sent anywhere.",
            theme,
        );
        card(cx, theme, move |cx| {
            name.mount(cx, "Name", "Alex Rivera", theme);
        });
        card(cx, theme, move |cx| {
            crate::ui::section_heading(cx, "WHAT YOU ARE AFTER", theme, None);
            picker.mount(cx, theme);
        });
        card(cx, theme, move |cx| {
            crate::ui::section_heading(cx, "HOW FAST YOU MOVE", theme, None);
            segmented_control(cx, &paces, pace, theme);
            cx.reactive_text(move || {
                let p = Pace::ALL[pace.get().min(Pace::ALL.len() - 1)];
                format!("About {} stops a day.", p.stops_a_day())
            })
            .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
            divider(cx, theme);
            select_picker(cx, "Where you start from", &regions, home, theme);
        });
        button(cx, "Start exploring", ButtonVariant::Primary, theme)
            .width(Dimension::Percent(100.0))
            .haptic(HapticStyle::Medium)
            .on_tap(move || {
                if !form.submit() {
                    return;
                }
                let (full_name, interests) = (name.value.get(), picker.interests());
                let (p, r) = (
                    Pace::ALL[pace.get().min(Pace::ALL.len() - 1)],
                    Region::ALL[home.get().min(Region::ALL.len() - 1)],
                );
                store.update_traveller(move |me| {
                    me.name = full_name;
                    me.interests = interests;
                    me.pace = p;
                    me.home = r;
                    me.onboarded = true;
                });
                begin();
                router.refresh_gate();
                router.pop_to_root(false);
            });
    });
}
