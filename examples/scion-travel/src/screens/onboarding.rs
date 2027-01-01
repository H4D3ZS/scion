//! Screens 1–2: the introduction a first launch opens on, and what the traveller is after.

use scion::prelude::*;

use crate::begin;
use crate::data::{Pace, Region};
use crate::routes::Route;
use crate::media::picture;
use crate::ui::{
    App, InterestPicker, card, eyebrow, eyebrow_style, fills, headline_style, line_style, section_heading, stage, stage_height,
};

/// The three panels the introduction pages through: `(picture, eyebrow, claim, line)`.
const SLIDES: [(&str, &str, &str, &str); 3] = [
    ("c16", "Everywhere", "Pick a feeling, not a pin", "Twelve countries and twenty-four cities, each with the season it is worth seeing in."),
    ("a07", "Every day", "A trip you can walk", "Plan a day by the hour, move a stop with a tap, and see what it costs as you go."),
    ("a10", "Offline", "Yours, on this phone", "Saved places, lists and journeys are written here. No account, no server, nothing to leak."),
];

/// 1 — the introduction a first launch opens on: a photograph from edge to edge, and the claim on it.
pub fn welcome(cx: &mut UiContext<'_>, app: App) {
    let (theme, router) = (app.theme, app.router);
    let active = cx.create_signal(0usize);
    let never = cx.create_signal(false);
    super::clock_on_picture(cx, app, Route::Welcome, never);
    let viewport = cx.viewport();
    let width = viewport.width.max(280.0);
    let room = viewport.usable_width() - 2.0 * theme.l;
    // The button and the dots stand on the page, and the picture has the rest of the window.
    let foot = 44.0 + 150.0 * viewport.font_scale.clamp(1.0, 1.5) + viewport.safe_insets.bottom;
    let usual = (viewport.height - foot).max(320.0);
    let least = SLIDES.iter().map(|(_, brow, claim, line)| {
        stage_height(viewport, room, 260.0, &[(brow, eyebrow_style(theme), 1), (claim, headline_style(theme), 4), (line, line_style(theme), 6)])
    });
    let height = least.fold(usual, f32::max);

    cx.screen(move |cx| {
        cx.scroll_view(ScrollAxis::Vertical, move |cx| {
            Carousel::new(SLIDES.len(), height, theme).gap(0.0).mount(cx, active, move |cx| {
                for (key, brow, claim, line) in SLIDES {
                    cx.vstack(move |cx| {
                        stage(cx, picture(key), height, theme, move |cx| {
                            eyebrow(cx, brow, theme);
                            let style = fills(Fit::of(cx.viewport()).within(room), headline_style(theme), claim);
                            cx.text(claim).text_style(style).a11y_role(A11yRole::Header);
                            cx.text(line).text_style(line_style(theme)).margin(Insets { top: 4.0, ..Insets::ZERO });
                        });
                    })
                    .width(Dimension::Px(width))
                    .min_width(Dimension::Px(width))
                    .flex_shrink(0.0)
                    .a11y_group()
                    .a11y_label(format!("{claim}. {line}"));
                }
            });
            cx.vstack(move |cx| {
                button(cx, "Start exploring", ButtonVariant::Primary, theme)
                    .width(Dimension::Percent(100.0))
                    .max_width(Dimension::Px(420.0))
                    .haptic(HapticStyle::Medium)
                    .on_tap(move || router.push(Route::Taste));
                cx.text("You can change any of this later.")
                    .text_style(TextStyle::label(theme).weight(400).color(theme.ink_secondary))
                    .text_align(TextAlign::Center);
            })
            .gap(theme.s)
            .align_items(Align::Center)
            .padding(Insets { top: theme.xs, bottom: theme.l, left: theme.l, right: theme.l })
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
        super::say_what_was_lost(cx, theme, &[name]);
        crate::ui::prose(
            cx,
            "Three answers, and the places you see are the ones worth your time. Nothing here is sent anywhere.",
            theme,
        );
        card(cx, theme, move |cx| {
            name.mount(cx, "Name", "Alex Rivera", theme);
        });
        section_heading(cx, "What you are after", theme, None);
        picker.mount(cx, theme);
        section_heading(cx, "How fast you move", theme, None);
        card(cx, theme, move |cx| {
            SegmentedControl::new(&paces, theme).mount_native(cx, "Pace", pace);
            cx.reactive_text(move || {
                let p = Pace::ALL[pace.get().min(Pace::ALL.len() - 1)];
                format!("About {} stops a day.", p.stops_a_day())
            })
            .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
            divider(cx, theme);
            native_select_picker(cx, "Where you start from", &regions, home, theme);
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
